//! Song files: plain text, CCLI SongSelect (.txt and .usr), OpenLyrics, ChordPro, OnSong and OpenSong
//! in; OpenLyrics and ChordPro out. Conversions are pure text <-> `Song`; only `read_all` and `export_all`
//! touch the disk.
use crate::db::Song;
use crate::duplicates::fold;
use crate::{chords, song};
use anyhow::{Context, Error, Result, anyhow, bail};
use quick_xml::escape::{escape, resolve_predefined_entity};
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// ChordPro file extensions; ChordPro without one is recognised by its `{directives}`.
const CHORDPRO: [&str; 4] = ["cho", "chordpro", "chopro", "pro"];

/// OpenLyrics (and OpenSong) one-letter section names and the labels they stand for.
const NAMES: [(char, &str); 7] =
    [('v', "Verse"), ('c', "Chorus"), ('b', "Bridge"), ('p', "Pre-Chorus"), ('i', "Intro"), ('e', "Ending"), ('o', "Other")];

/// Words that make a line of their own a section heading ("Verse 1", "CHORUS:", "Pre-Chorus 2").
const HEADINGS: [&str; 39] = [
    "verse", "chorus", "refrain", "prechorus", "bridge", "tag", "intro", "ending", "outro", "interlude", "instrumental",
    "vamp", "coda", "misc", "turnaround",
    // Spanish, Portuguese, Korean, Indonesian and Filipino, without their accents.
    "verso", "estrofa", "coro", "estribillo", "precoro", "puente", "final", "estrofe", "refrao", "prerefrao", "ponte", "절",
    "후렴", "프리코러스", "브릿지", "브리지", "간주", "bait", "reff", "prareff", "jembatan", "berso", "koro", "tulay",
];

/// Deepest an XML song file may nest: far more than any does, and reading a tree goes down by calls.
const MAX_DEPTH: usize = 200;

/// Anything bigger is not a song file (a video picked by mistake, say).
const MAX_FILE: u64 = 1 << 20;

/// The files named after an import; the rest are counted.
const NAMED: usize = 5;

/// Why a file gave no songs, as a translation key (marked with `tk!`): the log keeps the English, `reason` shows it
/// translated.
#[derive(Debug)]
pub struct Refused(pub &'static str);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Refused {}

/// What the user reads about a file that failed: the reason, when it is one they can act on.
fn reason(e: &Error) -> String {
    let key = match e.downcast_ref::<Refused>() {
        Some(refused) => refused.0,
        None if e.is::<std::io::Error>() => tk!("can't be opened"),
        None => tk!("damaged, or not a song file"),
    };
    t!(key).into_owned()
}

/// Reads a song file in any supported format, told apart by its content, then its extension.
/// `name` is the file name: the extension is a hint and the stem the title if the file has none.
pub fn parse(name: &str, bytes: &[u8]) -> Result<Song> {
    // Other presentation apps' files: ProPresenter, FreeShow, PowerPoint and Word.
    if let Some(song) = crate::songimport::parse(name, bytes) {
        return song;
    }
    let text = decode(bytes);
    // One copy, and only of a file with carriage returns.
    let text = if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text };
    if text.contains('\0') {
        bail!("not a text file");
    }
    let path = Path::new(name);
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let head = text.trim_start();
    let mut song = if head.starts_with('<') {
        let root = xml_tree(&text)?;
        if root.child("properties").is_some() {
            openlyrics(&root)
        } else if root.name.eq_ignore_ascii_case("song") && root.child("lyrics").is_some() {
            opensong(&root)
        } else {
            bail!("not an OpenLyrics or OpenSong song");
        }
    } else if ext == "usr" || head.starts_with("[File]") {
        usr(&text)
    } else if CHORDPRO.contains(&ext.as_str()) || text.lines().any(|l| is_directive(l.trim())) {
        chordpro(&text)
    } else if ext == "onsong" {
        onsong(&text)
    } else if let Some(song) = songselect(&text) {
        song
    } else {
        plain(&text)
    };
    if song.title.trim().is_empty() {
        song.title = path.file_stem().map(|s| s.to_string_lossy().trim().to_string()).unwrap_or_default();
    }
    if song.lyrics.trim().is_empty() {
        bail!(Refused(tk!("no lyrics found")));
    }
    Ok(song)
}

/// Reads and parses each file, and each song file directly inside a folder; a song database
/// (OpenLP, EasyWorship) or songbook (VideoPsalm) gives all its songs. Returns the songs and the files that failed, in the
/// order given, as "name (reason)"; the error log has the details.
pub fn read_all(paths: &[PathBuf]) -> (Vec<Song>, Vec<String>) {
    // A few files at a time: a folder on a network share or a cloud drive waits on each file in turn otherwise.
    read_in(paths, std::thread::available_parallelism().map_or(1, |n| n.get()).min(8))
}

/// `read_all` on `threads` threads.
fn read_in(paths: &[PathBuf], threads: usize) -> (Vec<Song>, Vec<String>) {
    let paths = crate::songimport::expand(paths);
    let read: Vec<_> = std::thread::scope(|scope| {
        let parts: Vec<_> = paths
            .chunks(paths.len().div_ceil(threads).max(1))
            .map(|part| scope.spawn(move || part.iter().map(|path| read_one(path)).collect::<Vec<_>>()))
            .collect();
        parts.into_iter().flat_map(|part| part.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))).collect()
    });
    let (mut songs, mut failed) = (Vec::new(), Vec::new());
    for (path, name, song) in read {
        match song {
            Ok(found) => songs.extend(found),
            Err(e) => {
                log::error!("can't import {}: {e:#}", path.display());
                failed.push(format!("{name} ({})", reason(&e)));
            }
        }
    }
    (songs, failed)
}

/// One file's songs, opened once: its first bytes tell a song database from a song file. With its path and name.
fn read_one(path: &Path) -> (&Path, String, Result<Vec<Song>>) {
    use std::io::Read as _;
    let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
    let mut bytes = Vec::new();
    let file = match std::fs::File::open(path).and_then(|f| (&f).take(16).read_to_end(&mut bytes).map(|_| f)) {
        Ok(file) => file,
        Err(e) => return (path, name, Err(e.into())),
    };
    if bytes == b"SQLite format 3\0"
        && let Some(songs) = crate::songimport::read_database(path)
    {
        return (path, name, songs);
    }
    let max = crate::songimport::max_size(&name).unwrap_or(MAX_FILE);
    let songs = match (&file).take(max + 1 - bytes.len() as u64).read_to_end(&mut bytes) {
        Err(e) => Err(e.into()),
        Ok(_) if bytes.len() as u64 > max => Err(Refused(tk!("too big for a song file")).into()),
        Ok(_) => crate::songimport::songbook(&name, &bytes).unwrap_or_else(|| parse(&name, &bytes).map(|song| vec![song])),
    };
    (path, name, songs)
}

/// What an import did, as counts of songs.
#[derive(Clone, Copy, Default)]
pub struct Imported {
    pub added: usize,
    /// Songs here that got the import's words, and that stayed as they were with other words.
    pub changed: usize,
    pub kept: usize,
    pub duplicates: usize,
}

/// "Imported 42 songs, skipped 3 duplicates, 2 files couldn't be read: a.txt (no lyrics found), b.xml (…)".
pub fn import_summary(Imported { added, changed, kept, duplicates }: Imported, failed: &[String]) -> String {
    let mut parts = vec![if added == 1 { t!("Imported 1 song") } else { t!("Imported %{count} songs", count = added) }];
    if changed > 0 {
        parts.push(match changed {
            1 => t!("new words for 1 song"),
            n => t!("new words for %{count} songs", count = n),
        });
    }
    if kept > 0 {
        parts.push(match kept {
            1 => t!("kept 1 song as it was"),
            n => t!("kept %{count} songs as they were", count = n),
        });
    }
    if duplicates > 0 {
        parts.push(match duplicates {
            1 => t!("skipped 1 duplicate"),
            n => t!("skipped %{count} duplicates", count = n),
        });
    }
    if !failed.is_empty() {
        let files = some_names(failed);
        parts.push(match failed.len() {
            1 => t!("1 file couldn't be read: %{files}", files = files),
            n => t!("%{count} files couldn't be read: %{files}", count = n, files = files),
        });
    }
    parts.join(", ")
}

/// "a, b and 3 more": the first `NAMED` of `names`.
pub fn some_names<S: AsRef<str>>(names: &[S]) -> String {
    let first = names.iter().take(NAMED).map(AsRef::as_ref).collect::<Vec<_>>().join(", ");
    match names.len().saturating_sub(NAMED) {
        0 => first,
        more => t!("%{name} and %{count} more", name = first, count = more).into_owned(),
    }
}

/// Writes each song into `dir` as `<title>.xml` (OpenLyrics). Never replaces a file: a taken name
/// gets " (2)", " (3)"… Returns how many were written.
pub fn export_all(songs: &[Song], dir: &Path) -> Result<usize> {
    for song in songs {
        write_new(dir, &file_stem(&song.title), "xml", to_openlyrics(song).as_bytes())?;
    }
    Ok(songs.len())
}

/// The same as `export_all`, as ChordPro: `<title>.cho`, chords kept for the band.
pub fn export_chordpro(songs: &[Song], dir: &Path) -> Result<usize> {
    for song in songs {
        write_new(dir, &file_stem(&song.title), "cho", to_chordpro(song).as_bytes())?;
    }
    Ok(songs.len())
}

fn write_new(dir: &Path, stem: &str, ext: &str, bytes: &[u8]) -> Result<PathBuf> {
    use std::io::ErrorKind;
    for n in 1.. {
        let path = dir.join(if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") });
        // create_new claims the name atomically, so nothing already there is overwritten.
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                f.write_all(bytes).with_context(|| format!("can't write {}", path.display()))?;
                return Ok(path);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e).with_context(|| format!("can't write {}", path.display())),
        }
    }
    unreachable!()
}

/// `text` as part of a file name on any system, as these files travel between computers: slashes, colons and control
/// characters become "-", and the rest Windows refuses goes ("Is He Worthy?").
pub fn for_file_name(text: &str) -> String {
    let text = text.trim().replace(['*', '?', '"', '<', '>', '|'], "");
    text.chars().map(|c| if c.is_control() || matches!(c, '/' | ':' | '\\') { '-' } else { c }).collect()
}

/// A song title as a file name (`for_file_name`), at most 100 characters.
fn file_stem(title: &str) -> String {
    let s: String = for_file_name(title).chars().take(100).collect();
    let s = s.trim().trim_start_matches('.');
    if s.is_empty() { "Song".into() } else { s.to_string() }
}

/// The song as an OpenLyrics 0.9 document; `parse` reads it back to the same title, alternate
/// title, writers, copyright, CCLI number, tempo, key, order, song book, tags, notes, lyrics and
/// translation (verses with a `lang`, after the lyrics' own).
pub fn to_openlyrics(song: &Song) -> String {
    let x = |s: &str| escape(s.trim()).into_owned();
    let doc = song::parse_document(&song.lyrics);
    let order: Vec<String> = if song.arrangement.trim().is_empty() {
        vec![]
    } else {
        song::resolve(&doc, &song.arrangement).into_iter().filter_map(|(_, s)| Some(ol_name(&s?[0].label))).collect()
    };
    let version = env!("CARGO_PKG_VERSION");
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    _ = writeln!(
        out,
        "<song xmlns=\"http://openlyrics.info/namespace/2009/song\" version=\"0.9\" \
         createdIn=\"Worship Badi {version}\" modifiedIn=\"Worship Badi {version}\">"
    );
    _ = writeln!(out, "  <properties>\n    <titles>\n      <title>{}</title>", x(&song.title));
    if !song.alt_title.trim().is_empty() {
        _ = writeln!(out, "      <title>{}</title>", x(&song.alt_title));
    }
    out += "    </titles>\n";
    // One <author> with every writer, so the field comes back exactly as typed.
    if !song.author.trim().is_empty() {
        _ = writeln!(out, "    <authors>\n      <author>{}</author>\n    </authors>", x(&song.author));
    }
    if !song.copyright.trim().is_empty() {
        _ = writeln!(out, "    <copyright>{}</copyright>", x(&song.copyright));
    }
    if !song.ccli.trim().is_empty() {
        _ = writeln!(out, "    <ccliNo>{}</ccliNo>", x(&song.ccli));
    }
    if song.tempo > 0 {
        _ = writeln!(out, "    <tempo type=\"bpm\">{}</tempo>", song.tempo);
    }
    if !song.key.trim().is_empty() {
        _ = writeln!(out, "    <key>{}</key>", x(&song.key));
    }
    if !order.is_empty() {
        _ = writeln!(out, "    <verseOrder>{}</verseOrder>", x(&order.join(" ")));
    }
    if !song.songbook.trim().is_empty() || !song.songbook_number.trim().is_empty() {
        let (name, entry) = (x(&song.songbook), x(&song.songbook_number));
        let entry = if entry.is_empty() { String::new() } else { format!(" entry=\"{entry}\"") };
        _ = writeln!(out, "    <songbooks>\n      <songbook name=\"{name}\"{entry}/>\n    </songbooks>");
    }
    if song.tag_list().next().is_some() {
        out += "    <themes>\n";
        for tag in song.tag_list() {
            _ = writeln!(out, "      <theme>{}</theme>", x(tag));
        }
        out += "    </themes>\n";
    }
    if !song.notes.trim().is_empty() {
        _ = writeln!(out, "    <comments>\n      <comment>{}</comment>\n    </comments>", x(&song.notes));
    }
    out += "  </properties>\n  <lyrics>\n";
    // shortcut: songs don't record their languages, so the translation's verses say "und"
    // (undetermined, BCP 47) and the lyrics' none; store language codes if another app needs them.
    let translation = song::parse_document(&song.translation);
    for (doc, lang) in [(&doc, ""), (&translation, " lang=\"und\"")] {
        for section in doc.chunk_by(|a, b| a.label == b.label) {
            _ = writeln!(out, "    <verse name=\"{}\"{lang}>", x(&ol_name(&section[0].label)));
            for slide in section {
                let lines: Vec<String> = slide.chords.lines().map(ol_line).collect();
                _ = writeln!(out, "      <lines>{}</lines>", lines.join("<br/>"));
            }
            out += "    </verse>\n";
        }
    }
    out += "  </lyrics>\n</song>\n";
    out
}

/// The song as ChordPro: title, artist, key, tempo, copyright and CCLI directives, chords inline,
/// choruses inside `{start_of_chorus}`…`{end_of_chorus}` and other sections named by a
/// `{comment: Verse 1}`. `parse` reads it back; the order, tags and the rest have no directive.
pub fn to_chordpro(song: &Song) -> String {
    let mut out = String::new();
    let tempo = if song.tempo > 0 { song.tempo.to_string() } else { String::new() };
    let fields = [
        ("title", song.title.trim()),
        ("artist", song.author.trim()),
        ("key", song.key.trim()),
        ("tempo", &tempo),
        ("copyright", song.copyright.trim()),
        ("ccli", song.ccli.trim()),
    ];
    for (name, value) in fields.into_iter().filter(|(_, v)| !v.is_empty()) {
        _ = writeln!(out, "{{{name}: {value}}}");
    }
    for section in song::parse_document(&song.lyrics).chunk_by(|a, b| a.label == b.label) {
        let label = &section[0].label;
        let chorus = song::section_kind(label).0 == song::SectionKind::Chorus;
        out.push('\n');
        match label.as_str() {
            "Chorus" => out += "{start_of_chorus}\n",
            _ if chorus => _ = writeln!(out, "{{start_of_chorus: {label}}}"),
            "" => {}
            _ => _ = writeln!(out, "{{comment: {label}}}"),
        }
        let slides: Vec<&str> = section.iter().map(|s| s.chords.as_str()).collect();
        out += &slides.join("\n\n");
        out.push('\n');
        if chorus {
            out += "{end_of_chorus}\n";
        }
    }
    out
}

/// A lyric line in OpenLyrics: each chord as `<chord name="G"/>` where it starts.
fn ol_line(line: &str) -> String {
    let mut out = String::new();
    for (chord, text) in chords::segments(line) {
        if !chord.is_empty() {
            _ = write!(out, "<chord name=\"{}\"/>", escape(chord));
        }
        out += &escape(text);
    }
    out
}

/// An OpenLyrics `<chord>` as our chord: `name="Am7"` (0.8), or `root`, `structure` and `bass`
/// (0.9, "min7" written "m7", "dom7" "7"); None if it doesn't read as a chord.
fn ol_chord(el: &El) -> Option<String> {
    if let Some(name) = el.attr("name") {
        return chords::is_chord(name.trim()).then(|| name.trim().to_string());
    }
    let structure = el.attr("structure").unwrap_or("").trim();
    let quality = match structure {
        "" | "maj" | "major" => String::new(),
        s => s.replacen("minor", "m", 1).replacen("min", "m", 1).replacen("dom", "", 1),
    };
    let bass = el.attr("bass").map(|b| format!("/{}", b.trim())).unwrap_or_default();
    let root = el.attr("root")?.trim();
    // An unknown structure still gives the band the root.
    let tries = [format!("{root}{quality}{bass}"), format!("{root}{bass}"), root.to_string()];
    tries.into_iter().find(|c| chords::is_chord(c))
}

// ---- text ----------------------------------------------------------------------------------

/// UTF-8, UTF-16 with a byte order mark, an XML file's declared encoding, or else Latin-1.
pub(crate) fn decode(bytes: &[u8]) -> String {
    let utf16 = |unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().map(|&c| unit(c)).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, ..] => utf16(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => utf16(u16::from_be_bytes),
        _ => match std::str::from_utf8(bytes) {
            Ok(s) => s.trim_start_matches('\u{feff}').to_string(),
            Err(_) if bytes.trim_ascii_start().starts_with(b"<") => crate::bible::decode(bytes).into_owned(),
            // shortcut: Latin-1 gets © right but not the curly quotes of Windows-1252; decode 1252 if older exports come out garbled.
            Err(_) => bytes.iter().map(|&b| b as char).collect(),
        },
    }
}

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_marker(line: &str) -> bool {
    chords::is_section(line)
}

fn is_directive(line: &str) -> bool {
    line.starts_with('{') && line.ends_with('}')
}

// shortcut: the spellings SongSelect's languages are likely to use, not seen in real files; add one when a footer line is left in a song.
/// How words for a licence start, in lower case.
const LICENCE: [&str; 4] = ["licen", "lizenz", "lisens", "라이선스"];
/// How words for a song start, in lower case.
const SONG: [&str; 11] = ["song", "lied", "canci", "canç", "música", "chant", "sang", "sång", "laulu", "lagu", "곡"];

/// SongSelect's own line for the song number, whatever else it holds.
fn is_song_line(line: &str) -> bool {
    line.starts_with("CCLI Song")
}

/// The song number in a footer line of any language ("CCLI Song # 1", "CCLI-Liednummer 1"): the first number after
/// "CCLI" and before any word for a licence. The word beside "CCLI" says it is the song's; a bare "CCLI # 1", which is
/// how churches print their licence too, counts only with `bare` (`bare_is_song`). © and web address lines have none.
fn ccli_number(line: &str, bare: bool) -> Option<String> {
    let line = line.trim();
    let lower = line.to_lowercase();
    let licence = LICENCE.iter().filter_map(|w| lower.find(w)).min().unwrap_or(lower.len());
    let (before, after) = lower[..licence].split_once("ccli")?;
    let words = |s| str::split(s, |c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    let named = [words(before).next_back(), words(after).next()].into_iter().flatten().any(|w| SONG.iter().any(|s| w.starts_with(s)));
    let other = is_copyright_line(line) || line.contains("ccli.com") || !(named || bare);
    let number = after.split(|c: char| !c.is_ascii_digit()).find(|n| !n.is_empty())?;
    (is_song_line(line) || !other).then(|| number.to_string())
}

/// Whether a bare "CCLI # 1" among `lines` is the song's number: they give the licence, or SongSelect's terms, on a
/// line of its own, and no other song number.
fn bare_is_song(lines: &[&str]) -> bool {
    lines.iter().any(|l| is_licence_line(l.trim()) || l.contains("ccli.com")) && !lines.iter().any(|l| ccli_number(l, false).is_some())
}

/// The church's own licence number, or the terms of use ("CCLI License # 1", "Licencia CCLI 1").
fn is_licence_line(line: &str) -> bool {
    let l = line.to_lowercase();
    l.starts_with("for use solely") || (l.contains("ccli") && LICENCE.iter().any(|w| l.contains(w)))
}

fn is_copyright_line(line: &str) -> bool {
    line.starts_with('©') || line.starts_with("Copyright")
}

/// Lines in the app's lyrics format: trailing spaces trimmed, a blank line before each
/// `[Section]` and none right after it, never two in a row, none at either end.
pub(crate) fn tidy(lines: impl IntoIterator<Item = String>) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in lines {
        let line = line.trim_end();
        let last = out.last().map(String::as_str);
        if line.is_empty() {
            if last.is_some_and(|l| !l.is_empty() && !is_marker(l)) {
                out.push(String::new());
            }
            continue;
        }
        if is_marker(line) && last.is_some_and(|l| !l.is_empty()) {
            out.push(String::new());
        }
        out.push(line.to_string());
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out.join("\n")
}

/// A line that is only a section heading ("Verse 1", "CHORUS:", "Pre Chorus 2", "[Bridge]"), as
/// a label.
fn heading(line: &str) -> Option<String> {
    let t = line.trim();
    if let Some(inner) = t.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return Some(inner.trim().to_string());
    }
    let t = t.strip_suffix(':').unwrap_or(t).trim_end();
    // "Chorus (x2)"
    let times = |n: &str| n.trim_matches(['x', 'X', '×', ')']).parse::<u8>().is_ok();
    let words = t.split_once(" (").filter(|(_, n)| times(n)).map_or(t, |(words, _)| words);
    let words = words.trim_end_matches(|c: char| c.is_ascii_digit() || c.is_whitespace());
    let key: String = words.chars().filter(|c| c.is_alphabetic()).flat_map(char::to_lowercase).map(fold).collect();
    (t.len() <= 24 && HEADINGS.contains(&key.as_str())).then(|| t.to_string())
}

/// Lyrics lines with bare headings turned into `[Verse 1]` markers, and chord lines above the
/// words moved inline when there are at least two of them (one could be a lyric that looks like one).
pub(crate) fn lyrics<'a>(lines: impl IntoIterator<Item = &'a str>) -> String {
    let marked: Vec<String> =
        lines.into_iter().map(|l| heading(l).map_or_else(|| l.to_string(), |h| format!("[{h}]"))).collect();
    let (inlined, moved) = chords::inline_chord_lines(&marked);
    tidy(if moved >= 2 { inlined } else { marked })
}

/// The first non-empty line is the title (unless it is a heading), the rest the lyrics.
fn plain(text: &str) -> Song {
    let lines: Vec<&str> = text.lines().collect();
    let first = lines.iter().position(|l| !l.trim().is_empty()).unwrap_or(lines.len());
    let (title, rest) = match lines.get(first) {
        Some(l) if heading(l).is_none() => (l.trim(), &lines[first + 1..]),
        _ => ("", &lines[first..]),
    };
    Song { title: title.into(), lyrics: lyrics(rest.iter().copied()), ..Song::default() }
}

/// "A | B" -> "A, B" (with `sep` ", ").
fn rejoin(line: &str, sep: &str) -> String {
    line.split('|').map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(sep)
}

/// A line only a CCLI or copyright footer has. `bare`: `bare_is_song`.
fn is_footer_line(line: &str, bare: bool) -> bool {
    let l = line.trim();
    ccli_number(l, bare).is_some() || is_song_line(l) || is_licence_line(l) || l.contains("ccli.com") || is_copyright_line(l)
}

/// Where a trailing CCLI / copyright footer starts: the last blocks of lines that each have a
/// footer line. In its first block one line (the writers) may come before them; with more, the
/// lines above the first footer line are lyrics.
fn footer_start(lines: &[&str]) -> Option<usize> {
    let (mut start, mut end, bare) = (None, lines.len(), bare_is_song(lines));
    loop {
        end = lines[..end].iter().rposition(|l| !l.trim().is_empty())? + 1;
        let from = lines[..end].iter().rposition(|l| l.trim().is_empty()).map_or(0, |i| i + 1);
        let Some(first) = lines[from..end].iter().position(|l| is_footer_line(l, bare)) else { return start };
        if first > 1 {
            return Some(from + first);
        }
        start = Some(from);
        end = from;
    }
}

/// A footer's CCLI number, writers and copyright into `song`: the first other line is the writers
/// (`|` between them), later ones (publishers under the © line, "Public Domain") the copyright.
fn read_footer(lines: &[&str], song: &mut Song) {
    let (mut copyright, bare) = (Vec::<&str>::new(), bare_is_song(lines));
    for line in lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
        if let Some(number) = ccli_number(line, bare) {
            song.ccli = number;
        } else if is_song_line(line) || is_licence_line(line) || line.contains("ccli.com") {
        } else if let Some(c) = line.strip_prefix("Copyright").or_else(|| line.strip_prefix('©')) {
            copyright.push(c.trim().trim_start_matches('©').trim());
        } else if song.author.is_empty() && copyright.is_empty() {
            song.author = rejoin(line, ", ");
        } else {
            copyright.push(line);
        }
    }
    song.copyright = copyright.join("; ");
}

/// SongSelect lyrics: title, sections, then a footer with "CCLI Song #", the writers, the © lines
/// and the licence lines. None unless the text ends in such a footer, with a line for the song number.
fn songselect(text: &str) -> Option<Song> {
    let lines: Vec<&str> = text.lines().collect();
    let start = footer_start(&lines)?;
    let bare = bare_is_song(&lines[start..]);
    if !lines[start..].iter().any(|l| is_song_line(l.trim()) || ccli_number(l, bare).is_some()) {
        return None;
    }
    let mut song = plain(&lines[..start].join("\n"));
    read_footer(&lines[start..], &mut song);
    Some(song)
}

/// What *Clean up* made of the lyrics box: the lyrics, the footer's fields (empty when it had
/// none) and what changed, for the operator.
#[derive(Debug, Default, PartialEq)]
pub struct Cleaned {
    pub lyrics: String,
    pub author: String,
    pub copyright: String,
    pub ccli: String,
    /// Headings that became `[Section]` markers or changed spelling.
    pub headings: usize,
    /// Chord lines moved into the words or made chord-only lines.
    pub chord_lines: usize,
}

/// Pasted lyrics in the app's syntax: headings ("VERSE 1:", "Pre-Chorus", "[Chorus]") as markers
/// (all-capitals ones in title case), chord lines above the words moved inline, a trailing CCLI or
/// copyright footer taken out for the song's fields, trailing spaces and repeated blank lines gone.
pub fn clean_up(text: &str) -> Cleaned {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<&str> = text.lines().collect();
    let mut footer = Song::default();
    if let Some(start) = footer_start(&lines) {
        read_footer(&lines[start..], &mut footer);
        lines.truncate(start);
    }
    let mut headings = 0;
    let marked: Vec<String> = lines
        .iter()
        .map(|&line| match heading(line).filter(|_| !chords::has_chords(line)) {
            Some(label) => {
                let marker = format!("[{}]", title_case(&label));
                headings += usize::from(marker != line.trim());
                marker
            }
            None => line.to_string(),
        })
        .collect();
    let (inlined, chord_lines) = chords::inline_chord_lines(&marked);
    Cleaned {
        lyrics: tidy(inlined),
        author: footer.author,
        copyright: footer.copyright,
        ccli: footer.ccli,
        headings,
        chord_lines,
    }
}

/// "PRE-CHORUS 2" -> "Pre-Chorus 2"; a label with any lower-case letter is kept as it is.
fn title_case(label: &str) -> String {
    if label.chars().any(char::is_lowercase) {
        return label.to_string();
    }
    let (mut out, mut in_word) = (String::new(), false);
    for c in label.chars() {
        if in_word { out.extend(c.to_lowercase()) } else { out.push(c) }
        in_word = c.is_alphabetic();
    }
    out
}

/// SongSelect .usr: `Key=Value` lines. `Fields` names the sections and `Words` holds them, both
/// split by "/t", with "/n" between lines. The CCLI number is in the `[S A1234567]` header.
fn usr(text: &str) -> Song {
    let mut song = Song::default();
    let (mut fields, mut words, mut admin) = ("", "", "");
    for line in text.lines().map(str::trim) {
        if let Some(id) = line.strip_prefix("[S ") {
            song.ccli = id.chars().filter(char::is_ascii_digit).collect();
        } else if let Some((key, value)) = line.split_once('=') {
            match key.trim().to_ascii_lowercase().as_str() {
                "title" => song.title = value.trim().into(),
                "author" => song.author = rejoin(value, ", "),
                "copyright" => song.copyright = rejoin(value, "; "),
                "admin" => admin = value.trim(),
                // Several keys or themes are separated by "/t" like the sections.
                "keys" => song.key = value.split("/t").map(str::trim).find(|k| !k.is_empty()).unwrap_or("").into(),
                "themes" => {
                    song.tags = value.split("/t").map(str::trim).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ")
                }
                "fields" => fields = value,
                "words" => words = value,
                _ => {}
            }
        }
    }
    if !admin.is_empty() {
        song.copyright = format!("{} (Admin. by {admin})", song.copyright).trim_start().into();
    }
    let labels: Vec<&str> = fields.split("/t").map(str::trim).collect();
    let mut lines = Vec::new();
    for (i, body) in words.split("/t").enumerate() {
        if let Some(label) = labels.get(i).filter(|l| !l.is_empty()) {
            lines.push(format!("[{label}]"));
        }
        lines.extend(body.split("/n").map(String::from));
        lines.push(String::new());
    }
    song.lyrics = tidy(lines);
    song
}

/// A ChordPro line with its chords kept and other bracketed text (annotations like `[*Riff]`)
/// dropped: "[G]Amazing [*x]grace" -> "[G]Amazing grace".
fn without_annotations(line: &str) -> String {
    let (mut out, mut rest) = (String::new(), line);
    while let Some(open) = rest.find('[') {
        out += &rest[..open];
        let Some(close) = rest[open..].find(']').map(|i| open + i) else {
            rest = "";
            break;
        };
        if chords::is_chord(&rest[open + 1..close]) {
            out += &rest[open..=close];
        }
        rest = &rest[close + 1..];
    }
    collapse(&(out + rest))
}

/// ChordPro: `{title: …}`-style directives, `[G]` chords inline (kept), `{soc}`…`{eoc}` choruses.
/// Lyrics outside any section, before or between them, become "Verse 1", "Verse 2"… `{transpose: 2}` moves the chords
/// after it and adds to the ones before it; without a number it takes the last one back.
fn chordpro(text: &str) -> Song {
    let mut song = Song::default();
    let (mut lines, mut authors) = (Vec::new(), Vec::<String>::new());
    // `open`: the lines so far belong to a labelled section that hasn't ended.
    let (mut verses, mut open, mut in_tab) = (0, false, false);
    // `shifts`: the line each `{transpose}` starts at, and the semitones from there.
    let (mut shifts, mut earlier, mut by) = (Vec::new(), Vec::new(), 0);
    for raw in text.lines() {
        let line = raw.trim();
        let Some(inner) = line.strip_prefix('{').and_then(|l| l.strip_suffix('}')) else {
            let kept = without_annotations(raw);
            let words = chords::strip(&kept).into_owned();
            let chord_line = chords::is_chord_line(&kept);
            if in_tab || line.starts_with('#') || (!line.is_empty() && words.is_empty() && !chord_line) {
                // Tabs, comments, and a lone chord, which would read as a section.
            } else if let Some(h) = heading(&words) {
                lines.push(format!("[{h}]"));
                open = true;
            } else {
                if !open && !kept.is_empty() {
                    verses += 1;
                    lines.push(format!("[Verse {verses}]"));
                    open = true;
                }
                lines.push(kept);
            }
            continue;
        };
        let (name, value) = inner.split_once(|c: char| c == ':' || c.is_whitespace()).unwrap_or((inner, ""));
        let value = value.trim();
        // A section's own label, as in `{soc: Chorus 2}` or `{start_of_chorus: label="Chorus 2"}`.
        let named = |default: &str| {
            let own = value.trim_start_matches("label=").trim_matches('"').trim();
            if own.is_empty() { default.to_string() } else { own.to_string() }
        };
        let mut start = |label: String| {
            lines.push(format!("[{label}]"));
            open = true;
        };
        match name.trim().to_ascii_lowercase().as_str() {
            "title" | "t" => song.title = value.into(),
            "artist" | "composer" | "lyricist" | "author" => {
                if !value.is_empty() && !authors.iter().any(|a| a == value) {
                    authors.push(value.into());
                }
            }
            "copyright" => song.copyright = value.into(),
            "ccli" => song.ccli = value.into(),
            "key" => song.key = value.into(),
            "tempo" => song.tempo = value.parse().unwrap_or(0),
            "capo" if !value.is_empty() => song.notes = format!("Capo {value}"),
            "transpose" => {
                // "2f" and "2s" pick flats or sharps, which the key decides here.
                match value.trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse::<i32>() {
                    Ok(n) => {
                        earlier.push(by);
                        by = (by + n % 12) % 12;
                    }
                    Err(_) if value.is_empty() => by = earlier.pop().unwrap_or(0),
                    Err(_) => continue,
                }
                shifts.push((lines.len(), by));
            }
            "soc" | "start_of_chorus" => start(named("Chorus")),
            "sob" | "start_of_bridge" => start(named("Bridge")),
            "sov" | "start_of_verse" => {
                verses += 1;
                start(named(&format!("Verse {verses}")));
            }
            "c" | "comment" | "ci" | "comment_italic" | "cb" | "comment_box" => {
                if let Some(h) = heading(value) {
                    start(h);
                }
            }
            "sot" | "start_of_tab" | "sog" | "start_of_grid" => in_tab = true,
            "eot" | "end_of_tab" | "eog" | "end_of_grid" => in_tab = false,
            n if n.starts_with("eo") || n.starts_with("end_of_") => {
                lines.push(String::new());
                open = false;
            }
            _ => {}
        }
    }
    song.author = authors.join(", ");
    let key = song.key.clone();
    let first = lines.iter().position(|l| chords::has_chords(l));
    for (i, &(from, by)) in shifts.iter().enumerate() {
        let to = shifts.get(i + 1).map_or(lines.len(), |next| next.0);
        let flats = chords::flats_after(&key, &lines[from..to].join("\n"), by);
        for line in &mut lines[from..to] {
            *line = chords::transpose_line(line, by, flats);
        }
        // The song's key is the one its first chords are in.
        if first.is_some_and(|first| (from..to).contains(&first)) {
            song.key = chords::transpose_key(&key, by).unwrap_or_else(|| key.clone());
        }
    }
    song.lyrics = tidy(lines);
    song
}

/// OnSong: the title line, the artist line and "Key: G" lines up to the first blank line, then
/// lyrics like a text file's, whose sections may have any name ("Refrein 2:").
fn onsong(text: &str) -> Song {
    let mut song = Song::default();
    let (mut artist, mut at, mut by_place) = (String::new(), 0, false);
    let lines: Vec<&str> = text.trim_start().lines().map(str::trim_end).collect();
    while let Some(line) = lines.get(at).filter(|l| !l.is_empty() && heading(l).is_none()) {
        let (name, value) = line.split_once(':').unwrap_or_default();
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "title" => song.title = value.into(),
            "artist" => artist = value.into(),
            "author" => song.author = value.into(),
            "key" => song.key = value.trim_matches(['[', ']']).into(),
            "tempo" => song.tempo = value.parse().unwrap_or(0),
            "capo" if !value.is_empty() => song.notes = format!("Capo {value}"),
            "ccli" => song.ccli = value.into(),
            "copyright" | "footer" | "f" => song.copyright = value.into(),
            "book" => song.songbook = value.into(),
            "number" => song.songbook_number = value.into(),
            "keywords" | "topic" => song.tags = value.into(),
            "capo" | "transposedkey" | "in" | "time" | "duration" | "flow" | "midi" | "midi-index" | "restrictions" | "pitch"
            | "subdivision" | "beat" | "transpose" | "tuning" | "scene" => {}
            // Any other line by its place: the title, the artist (unless it has chords or names a section), and a
            // third one starts the lyrics.
            _ if at == 0 => song.title = line.trim().into(),
            _ if at == 1 && !chords::has_chords(line) && !line.ends_with(':') => (artist, by_place) = (line.trim().into(), true),
            _ => {
                // Right under the second, and no chords to tell the two apart: the second is sung as well. Better an
                // artist among the lyrics than a line of them lost.
                if at == 2 && by_place && !chords::has_chords(line) {
                    artist.clear();
                    at = 1;
                }
                break;
            }
        }
        at += 1;
    }
    // Their author is whoever made the chart, so the artist comes first.
    if !artist.is_empty() {
        song.author = artist.split(';').map(str::trim).filter(|a| !a.is_empty()).collect::<Vec<_>>().join(", ");
    }
    let body = &lines[at..];
    let marked: Vec<String> = (0..body.len())
        .filter_map(|i| match body[i].trim().strip_suffix(':') {
            Some(label) if !label.is_empty() && label.len() <= 40 && (i == 0 || body[i - 1].trim().is_empty()) => {
                // "C:" is the chorus, not a chord.
                let long = long_label(label);
                Some(format!("[{}]", if long.is_empty() { label } else { &long }))
            }
            // A lone chord would read as a section.
            _ => (!chords::is_section(body[i]) || !chords::strip(body[i]).is_empty()).then(|| body[i].to_string()),
        })
        .collect();
    song.lyrics = lyrics(marked.iter().map(String::as_str));
    song
}

// ---- XML formats -------------------------------------------------------------------------

/// "v1" -> ('v', "Verse", "1", ""); "c" -> ('c', "Chorus", "", ""); "v2a" -> ('v', "Verse", "2", "a").
/// None for names that aren't a known letter, digits and at most one more letter.
fn split_code(name: &str) -> Option<(char, &'static str, &str, &str)> {
    let mut chars = name.chars();
    let letter = chars.next()?.to_ascii_lowercase();
    let rest = chars.as_str();
    let digits = rest.trim_end_matches(|c: char| c.is_ascii_lowercase());
    let suffix = &rest[digits.len()..];
    let &(_, word) = NAMES.iter().find(|(c, _)| *c == letter)?;
    let ok = digits.bytes().all(|b| b.is_ascii_digit()) && (suffix.is_empty() || (suffix.len() == 1 && !digits.is_empty()));
    ok.then_some((letter, word, digits, suffix))
}

/// An OpenLyrics or OpenSong section name as a label: "v1" -> "Verse 1", "c" -> "Chorus"; other
/// names stay as they are; "o" (other) -> no label.
pub(crate) fn long_label(name: &str) -> String {
    let name = name.trim();
    if name.eq_ignore_ascii_case("o") {
        return String::new();
    }
    match split_code(name) {
        Some((_, word, "", _)) => word.to_string(),
        Some((_, word, digits, suffix)) => format!("{word} {digits}{suffix}"),
        None => name.to_string(),
    }
}

/// The inverse of `long_label`: "Verse 1" -> "v1", "Chorus" -> "c", no label -> "o"; other labels
/// are kept, minus spaces (verseOrder is space separated).
fn ol_name(label: &str) -> String {
    if label.is_empty() {
        return "o".into();
    }
    for (code, word) in NAMES {
        if let Some(rest) = label.strip_prefix(word) {
            // "Other" alone would read back as no label.
            if rest.is_empty() && code != 'o' {
                return code.to_string();
            }
            if let Some(n) = rest.strip_prefix(' ')
                && !n.is_empty()
                && n.bytes().all(|b| b.is_ascii_digit())
            {
                return format!("{code}{n}");
            }
        }
    }
    label.split_whitespace().collect()
}

/// A verseOrder name as an arrangement token: "v1" -> "V1", "c" -> "C"; other names by their
/// label without spaces ("o1" -> "Other1"), which matches it exactly. None for "o": it has no
/// label to name.
pub(crate) fn order_token(name: &str) -> Option<String> {
    match split_code(name) {
        _ if name.eq_ignore_ascii_case("o") => None,
        Some((letter, _, digits, "")) if letter != 'o' => Some(format!("{}{digits}", letter.to_ascii_uppercase())),
        _ => Some(long_label(name).split_whitespace().collect()),
    }
}

/// An element with its attributes, child elements and text: enough of a tree for song files.
#[derive(Debug, Default)]
struct El {
    name: String,
    attrs: Vec<(String, String)>,
    kids: Vec<Node>,
}

#[derive(Debug)]
enum Node {
    El(El),
    Text(String),
}

impl El {
    /// Child elements called `name` (local name, any case).
    fn children<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a El> + 'a {
        self.kids.iter().filter_map(move |k| match k {
            Node::El(e) if e.name.eq_ignore_ascii_case(name) => Some(e),
            _ => None,
        })
    }

    fn child<'a>(&'a self, name: &'a str) -> Option<&'a El> {
        self.children(name).next()
    }

    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// All the text inside, tags dropped.
    fn text(&self) -> String {
        self.kids.iter().fold(String::new(), |mut s, k| {
            match k {
                Node::Text(t) => s.push_str(t),
                Node::El(e) => s.push_str(&e.text()),
            }
            s
        })
    }

    /// The text of child `name` on one line; empty if there is none.
    fn field(&self, name: &str) -> String {
        self.child(name).map(|e| collapse(&e.text())).unwrap_or_default()
    }
}

fn element(e: &BytesStart) -> El {
    let name = e.local_name().as_ref().to_string();
    let attrs = e
        .attributes()
        .flatten()
        .filter_map(|a| {
            let value = a.normalized_value(XmlVersion::Implicit1_0).ok()?.into_owned();
            Some((a.key.local_name().as_ref().to_string(), value))
        })
        .collect();
    El { name, attrs, kids: vec![] }
}

/// The document's root element.
fn xml_tree(text: &str) -> Result<El> {
    let mut reader = Reader::from_str(text);
    reader.config_mut().check_end_names = false;
    let mut stack = vec![El::default()];
    let close = |stack: &mut Vec<El>| {
        if stack.len() > 1 {
            let done = stack.pop().expect("more than one");
            stack.last_mut().expect("the document").kids.push(Node::El(done));
        }
    };
    loop {
        let event = reader.read_event().map_err(|e| anyhow!("invalid XML at byte {}: {e}", reader.error_position()))?;
        let text = match event {
            Event::Start(_) if stack.len() > MAX_DEPTH => bail!("its XML is nested too deep"),
            Event::Start(e) => {
                stack.push(element(&e));
                continue;
            }
            Event::Empty(e) => {
                stack.push(element(&e));
                close(&mut stack);
                continue;
            }
            Event::End(_) => {
                close(&mut stack);
                continue;
            }
            Event::Text(t) => t.into_inner().into_owned(),
            Event::CData(t) => t.into_inner().into_owned(),
            Event::GeneralRef(r) => match r.resolve_char_ref() {
                Ok(Some(c)) => c.to_string(),
                _ => resolve_predefined_entity(&r).unwrap_or(" ").to_string(),
            },
            Event::Eof => break,
            _ => continue,
        };
        stack.last_mut().expect("the document").kids.push(Node::Text(text));
    }
    // Elements left open at the end still count.
    while stack.len() > 1 {
        close(&mut stack);
    }
    let doc = stack.pop().expect("the document");
    doc.kids.into_iter().find_map(|k| if let Node::El(e) = k { Some(e) } else { None }).context("no XML elements")
}

/// A `<lines>` element's lines: `<br/>` breaks them, chords become `[G]` where they start, tags
/// count by their text, comments are skipped.
fn slide_lines(lines: &El) -> Vec<String> {
    fn walk(el: &El, out: &mut String) {
        for kid in &el.kids {
            match kid {
                // Line breaks in the source are only formatting.
                Node::Text(t) => out.push_str(&t.replace(['\n', '\t'], " ")),
                Node::El(e) if e.name.eq_ignore_ascii_case("br") => out.push('\n'),
                Node::El(e) if e.name.eq_ignore_ascii_case("comment") => {}
                Node::El(e) if e.name.eq_ignore_ascii_case("chord") => {
                    if let Some(chord) = ol_chord(e) {
                        _ = write!(out, "[{chord}]");
                    }
                    // 0.9 chords may hold the text they're played over.
                    walk(e, out);
                }
                Node::El(e) => walk(e, out),
            }
        }
    }
    let mut text = String::new();
    walk(lines, &mut text);
    // A line of one chord alone would read as a section marker.
    let lone_chord = |l: &String| chords::strip(l).is_empty() && !chords::is_chord_line(l);
    text.lines().map(collapse).filter(|l| !l.is_empty() && !lone_chord(l)).collect()
}

/// OpenLyrics: `<properties>` for the titles (the first is the title, the rest the alternate
/// title), authors, copyright, CCLI number, tempo in BPM, key, verseOrder, the first song book,
/// themes (tags) and comments (notes); a `<verse name="v1">` per section with a `<lines>` per slide.
/// Verses in the first verse's language (`lang` and `translit`) are the lyrics, those in the next
/// language met the translation; any further language is left out.
fn openlyrics(root: &El) -> Song {
    let props = root.child("properties");
    let field = |name: &str| props.map(|p| p.field(name)).unwrap_or_default();
    // The text of each `<item>` in `<list>`, e.g. each <theme> in <themes>.
    let items = |list: &str, item: &str| -> Vec<String> {
        props.and_then(|p| p.child(list)).into_iter().flat_map(|l| l.children(item)).map(El::text).collect()
    };
    // The same on one line each, without empty ones.
    let one_line = |list: &str, item: &str| -> Vec<String> {
        items(list, item).iter().map(|t| collapse(t)).filter(|t| !t.is_empty()).collect()
    };
    let titles = one_line("titles", "title");
    let title = titles.first().cloned().unwrap_or_default();
    let bpm = |t: &&El| t.attr("type").is_none_or(|k| k.eq_ignore_ascii_case("bpm"));
    let tempo = props.and_then(|p| p.child("tempo")).filter(bpm);
    let notes: Vec<String> =
        items("comments", "comment").iter().map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect();
    let songbook = props.and_then(|p| p.child("songbooks")).and_then(|b| b.child("songbook"));
    let book_attr = |name: &str| songbook.and_then(|b| b.attr(name)).map(collapse).unwrap_or_default();
    let authors: Vec<String> = props
        .and_then(|p| p.child("authors"))
        .into_iter()
        .flat_map(|a| a.children("author"))
        .map(|a| collapse(&a.text()))
        .filter(|a| !a.is_empty())
        .collect();
    let order: Vec<String> = field("verseOrder").split_whitespace().filter_map(order_token).collect();
    let verses: Vec<&El> = root.child("lyrics").into_iter().flat_map(|l| l.children("verse")).collect();
    let lang = |v: &El| (v.attr("lang").map(str::to_string), v.attr("translit").map(str::to_string));
    let first = verses.first().map(|v| lang(v));
    let second = verses.iter().map(|v| lang(v)).find(|l| Some(l) != first.as_ref());
    let text = |want: Option<_>| {
        let mut lines = Vec::new();
        for verse in verses.iter().filter(|v| want.as_ref() == Some(&lang(v))) {
            let label = long_label(verse.attr("name").unwrap_or("o"));
            // Unlabelled text only stays apart from the section above it at the very top.
            let label = if label.is_empty() && !lines.is_empty() { "Other".into() } else { label };
            if !label.is_empty() {
                lines.push(format!("[{label}]"));
            }
            for slide in verse.children("lines") {
                lines.extend(slide_lines(slide));
                lines.push(String::new());
            }
        }
        tidy(lines)
    };
    Song {
        title,
        author: authors.join(", "),
        copyright: field("copyright"),
        ccli: field("ccliNo"),
        arrangement: order.join(" "),
        lyrics: text(first),
        translation: text(second),
        alt_title: titles.get(1..).unwrap_or_default().join("; "),
        key: field("key"),
        tempo: tempo.and_then(|t| collapse(&t.text()).parse().ok()).unwrap_or(0),
        songbook: book_attr("name"),
        songbook_number: book_attr("entry"),
        tags: one_line("themes", "theme").join(", "),
        notes: notes.join("\n"),
        ..Song::default()
    }
}

/// OpenSong: `<lyrics>` text with `[V1]` headings, `.` chord lines, `;` comments, `|` line and
/// `||` slide breaks, and lines numbered "1…", "2…" for verses that share a heading.
/// `<presentation>` is the order.
fn opensong(root: &El) -> Song {
    /// Writes out a section: its plain lines, then each numbered verse under its own heading.
    fn flush(label: &str, plain: &mut Vec<String>, numbered: &mut BTreeMap<char, Vec<String>>, out: &mut Vec<String>) {
        if !plain.is_empty() {
            if !label.is_empty() {
                out.push(format!("[{label}]"));
            }
            out.append(plain);
            out.push(String::new());
        }
        let base = if label.is_empty() { "Verse" } else { label };
        for (n, lines) in std::mem::take(numbered) {
            out.push(format!("[{base} {n}]"));
            out.extend(lines);
            out.push(String::new());
        }
    }
    let (mut out, mut label) = (Vec::new(), String::new());
    let (mut plain, mut numbered) = (Vec::new(), BTreeMap::<char, Vec<String>>::new());
    for raw in root.child("lyrics").map(El::text).unwrap_or_default().lines() {
        if raw.starts_with(['.', ';']) {
            continue;
        }
        if let Some(name) = raw.trim().strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            flush(&label, &mut plain, &mut numbered, &mut out);
            label = long_label(name);
            continue;
        }
        let (target, text) = match raw.chars().next() {
            Some(n @ '1'..='9') => (numbered.entry(n).or_default(), &raw[1..]),
            _ => (&mut plain, raw),
        };
        target.extend(text.replace("||", "\n\n").split(['|', '\n']).map(|l| l.trim().to_string()));
    }
    flush(&label, &mut plain, &mut numbered, &mut out);
    Song {
        title: root.field("title"),
        author: root.field("author"),
        copyright: root.field("copyright"),
        ccli: root.field("ccli"),
        arrangement: root.field("presentation"),
        lyrics: tidy(out),
        ..Song::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(name: &str, text: &str) -> Song {
        parse(name, text.as_bytes()).unwrap_or_else(|e| panic!("{name}: {e:#}"))
    }

    #[test]
    fn xml_nested_without_end_is_refused() {
        let nested = |deep: usize| format!("<song><lyrics>{}x{}</lyrics></song>", "<a>".repeat(deep), "</a>".repeat(deep));
        assert!(parse("a.xml", nested(20).as_bytes()).is_ok());
        assert!(parse("a.xml", nested(20_000).as_bytes()).is_err());
    }

    #[test]
    fn plain_text_with_bare_headings() {
        let s = song(
            "grace.txt",
            "\n  Amazing Grace  \n\nVerse 1\nAmazing grace how sweet the sound\nThat saved a wretch like me\n\
             CHORUS:\nMy chains are gone\n\n\n\nI've been set free\nPre Chorus 2\nx\n[Bridge]\nb\n\nJust a line\n",
        );
        assert_eq!(s.title, "Amazing Grace");
        assert_eq!(
            s.lyrics,
            "[Verse 1]\nAmazing grace how sweet the sound\nThat saved a wretch like me\n\n[CHORUS]\nMy chains are gone\n\n\
             I've been set free\n\n[Pre Chorus 2]\nx\n\n[Bridge]\nb\n\nJust a line"
        );
        assert_eq!((s.author, s.ccli, s.arrangement), (String::new(), String::new(), String::new()));
        // A file that starts with a heading has no title line: the file name is the title.
        let s = song("Oceans.txt", "Verse 1\nYou call me out\n");
        assert_eq!((s.title.as_str(), s.lyrics.as_str()), ("Oceans", "[Verse 1]\nYou call me out"));
        // As SongSelect names them in its other languages.
        let s = song("a.txt", "Grande\n\nVerso 1\na\n\nPré-Refrão\nb\n\n후렴\nc\n\n2절\nd\n\nCoro (x2)\ne\n");
        assert_eq!(s.lyrics, "[Verso 1]\na\n\n[Pré-Refrão]\nb\n\n[후렴]\nc\n\n[2절]\nd\n\n[Coro (x2)]\ne");
        // Windows line endings, a UTF-8 BOM and UTF-16 all read.
        assert_eq!(song("a.txt", "\u{feff}Title\r\n\r\nline one\r\nline two\r\n").lyrics, "line one\nline two");
        let utf16: Vec<u8> = [0xFF, 0xFE].into_iter().chain("Título\nlínea".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        let s = parse("b.txt", &utf16).unwrap();
        assert_eq!((s.title.as_str(), s.lyrics.as_str()), ("Título", "línea"));
        // Latin-1 bytes that aren't UTF-8.
        assert_eq!(parse("c.txt", b"Caf\xe9\nl\xe0").unwrap().title, "Café");
    }

    #[test]
    fn unreadable_files() {
        assert!(parse("x.txt", b"").is_err());
        assert!(parse("x.txt", b"Only a title\n").is_err());
        assert!(parse("x.docx", b"PK\x03\x04\0\0binary").is_err());
        assert!(parse("x.xml", b"<html><body>hi</body></html>").is_err());
        assert!(parse("x.xml", b"<song><lyrics>").is_err(), "no lyrics");
        assert!(parse("x.xml", b"<<<").is_err());
    }

    const SONGSELECT: &str = "Amazing Grace (My Chains Are Gone)

Verse 1
Amazing grace how sweet the sound
That saved a wretch like me

Chorus
My chains are gone
I've been set free

CCLI Song # 4768151
Chris Tomlin | John Newton | Louie Giglio
© 2006 sixsteps Music (Admin. by Capitol CMG Publishing)
worshiptogether.com songs (Admin. by Capitol CMG Publishing)
For use solely with the SongSelect® Terms of Use. All rights reserved. www.ccli.com
CCLI License # 1234567
";

    #[test]
    fn songselect_text() {
        let s = song("AmazingGrace.txt", SONGSELECT);
        assert_eq!(s.title, "Amazing Grace (My Chains Are Gone)");
        assert_eq!(
            s.lyrics,
            "[Verse 1]\nAmazing grace how sweet the sound\nThat saved a wretch like me\n\n[Chorus]\nMy chains are gone\nI've been set free"
        );
        assert_eq!(s.ccli, "4768151");
        assert_eq!(s.author, "Chris Tomlin, John Newton, Louie Giglio");
        assert_eq!(
            s.copyright,
            "2006 sixsteps Music (Admin. by Capitol CMG Publishing); worshiptogether.com songs (Admin. by Capitol CMG Publishing)"
        );
        // The older layout: writers and © above the song number.
        let old = "Title\n\nVerse 1\nline\n\nJohn Newton\n© Public Domain\nCCLI Song No. 22025\nCCLI License # 1\n";
        let s = song("old.txt", old);
        assert_eq!((s.author.as_str(), s.copyright.as_str(), s.ccli.as_str()), ("John Newton", "Public Domain", "22025"));
        assert_eq!(s.lyrics, "[Verse 1]\nline");
    }

    #[test]
    fn songselect_usr() {
        let usr = "[File]\nType=SongSelect Import File\nVersion=3.0\n[S A4768151]\nTitle=Amazing Grace\n\
                   Author=Chris Tomlin | John Newton\nCopyright=2006 sixsteps Music | Vamos Publishing\n\
                   Admin=Capitol CMG Publishing\nKeys=G\nFields=Verse 1/tChorus\n\
                   Words=Amazing grace/nhow sweet/n/nthe sound/tMy chains/nare gone\n";
        let s = song("song.usr", usr);
        assert_eq!(s.title, "Amazing Grace");
        assert_eq!(s.ccli, "4768151");
        assert_eq!(s.author, "Chris Tomlin, John Newton");
        assert_eq!(s.copyright, "2006 sixsteps Music; Vamos Publishing (Admin. by Capitol CMG Publishing)");
        assert_eq!(s.lyrics, "[Verse 1]\nAmazing grace\nhow sweet\n\nthe sound\n\n[Chorus]\nMy chains\nare gone");
        // Recognised by content without the extension.
        assert_eq!(song("download", usr).ccli, "4768151");
    }

    #[test]
    fn songselect_usr_records_and_rough_files() {
        let usr = "\u{feff}[File]\r\nType=SongSelect Import File\r\nVersion=3.0\r\n[S A22025]\r\nTitle=Amazing Grace\r\n\
                   Author=John Newton\r\nCopyright=Public Domain\r\nThemes=Grace/tSalvation/t Hope \r\nKeys=G/tA\r\n\
                   Fields=Verse 1/tChorus\r\nWords=Amazing grace/nhow sweet/tMy chains\r\n";
        let s = song("grace.usr", usr);
        assert_eq!((s.title.as_str(), s.ccli.as_str(), s.copyright.as_str()), ("Amazing Grace", "22025", "Public Domain"));
        assert_eq!((s.key.as_str(), s.tags.as_str()), ("G", "Grace, Salvation, Hope"));
        assert_eq!(s.lyrics, "[Verse 1]\nAmazing grace\nhow sweet\n\n[Chorus]\nMy chains");
        // Missing fields: no title (the file name), no sections, no number; Latin-1 bytes.
        let s = parse("Caf\u{e9}.usr", b"[File]\nType=SongSelect Import File\n[S]\nWords=Caf\xe9 au lait/nline 2\n").unwrap();
        assert_eq!((s.title.as_str(), s.lyrics.as_str(), s.ccli.as_str()), ("Caf\u{e9}", "Caf\u{e9} au lait\nline 2", ""));
        assert!(parse("empty.usr", b"[File]\nType=SongSelect Import File\nTitle=x\n").is_err());
    }

    #[test]
    fn songselect_text_is_told_by_its_footer() {
        // CRLF, Latin-1 (\xa9 is ©, \xae is ®) and a blank line inside the footer.
        let latin1 = b"Title\r\n\r\nChorus\r\nline\r\n\r\nCCLI Song # 22025\r\nJohn Newton\r\nPublic Domain\r\n\
                       For use solely with the SongSelect\xae Terms of Use. All rights reserved. www.ccli.com\r\n\r\nCCLI License # 1\r\n";
        let s = parse("t.txt", latin1).unwrap();
        assert_eq!((s.title.as_str(), s.lyrics.as_str()), ("Title", "[Chorus]\nline"));
        assert_eq!((s.author.as_str(), s.copyright.as_str(), s.ccli.as_str()), ("John Newton", "Public Domain", "22025"));
        let s = parse("u.txt", b"T\n\nVerse 1\nline\n\nCCLI Song # 1\nA | B\n\xa9 2001 Pub\n").unwrap();
        assert_eq!((s.author.as_str(), s.copyright.as_str()), ("A, B", "2001 Pub"));
        // A CCLI line that isn't a trailing footer leaves the text plain: every line stays in the lyrics.
        let s = song("plain.txt", "Title\n\nCCLI Song # 123\nline\n\nmore lines\n");
        assert_eq!((s.ccli.as_str(), s.lyrics.as_str()), ("", "CCLI Song # 123\nline\n\nmore lines"));
        // Lyrics right above the footer in the same block stay lyrics.
        let s = song("tight.txt", "Title\n\nline one\nline two\nCCLI Song # 9\nWriter\n");
        assert_eq!((s.lyrics.as_str(), s.ccli.as_str(), s.author.as_str()), ("line one\nline two", "9", "Writer"));
    }

    #[test]
    fn chordpro_transpose_and_capo() {
        let s = song("t.cho", "{title: T}\n{key: G}\n{capo: 2}\n{transpose: 2}\n[G]One [D/F#]two\n[C] [G]\n\
                               {soc}\n{transpose: +1}\n[G]Three\n{transpose}\n[G]Four\n{eoc}\n{transpose}\n[G]Five\n");
        assert_eq!((s.key.as_str(), s.notes.as_str()), ("A", "Capo 2"));
        assert_eq!(s.lyrics, "[Verse 1]\n[A]One [E/G#]two\n[D] [A]\n\n[Chorus]\n[Bb]Three\n[A]Four\n\n[Verse 2]\n[G]Five");
        // Down to a flat key, the number with a letter, and no key given.
        let s = song("t.cho", "{transpose: -2s}\n[C]One [F]two\n");
        assert_eq!((s.key.as_str(), s.lyrics.as_str()), ("", "[Verse 1]\n[Bb]One [Eb]two"));
        // Nonsense, and numbers no music needs, move nothing and never overflow.
        let s = song("t.cho", "{key: G}\n{transpose: up}\n{transpose: 2147483640}\n{transpose: 4}\n{transpose}\n{capo}\n{transpose}\n{transpose}\n[G]One\n");
        assert_eq!((s.key.as_str(), s.lyrics.as_str(), s.notes.as_str()), ("G", "[Verse 1]\n[G]One", ""));
    }

    #[test]
    fn onsong_files() {
        let text = "Morning Song\r\nAna Cruz; Ben Diaz\r\nKey: [Bb]\r\nTempo: 76\r\nTime: 4/4\r\nCapo: 3\r\nCCLI: 12345\r\n\
                    Copyright: 2026 Nobody\r\nKeywords: grace, hope\r\nBook: Hymns\r\nNumber: 7\r\nFlow: V1, C\r\n\r\n\
                    Verse 1:\r\nNew [Bb]every morning\r\n\r\n[Eb]second slide\r\n\r\nRefrein 2:\r\nSing, he said:\r\n\
                    sing\r\n[F]\r\n[F] [Bb]\r\n";
        let s = song("x.onsong", text);
        assert_eq!((s.title.as_str(), s.author.as_str(), s.key.as_str()), ("Morning Song", "Ana Cruz, Ben Diaz", "Bb"));
        assert_eq!((s.tempo, s.notes.as_str(), s.ccli.as_str()), (76, "Capo 3", "12345"));
        assert_eq!((s.copyright.as_str(), s.tags.as_str()), ("2026 Nobody", "grace, hope"));
        assert_eq!((s.songbook.as_str(), s.songbook_number.as_str()), ("Hymns", "7"));
        assert_eq!(
            s.lyrics,
            "[Verse 1]\nNew [Bb]every morning\n\n[Eb]second slide\n\n[Refrein 2]\nSing, he said:\nsing\n[F] [Bb]"
        );
        // Tags first, a title with a colon, and lyrics right under the tags.
        let s = song("x.onsong", "Title: Psalm 23: Rest\nAuthor: Ana\nHe leads me\nLord: hear\n");
        assert_eq!((s.title.as_str(), s.author.as_str(), s.lyrics.as_str()), ("Psalm 23: Rest", "Ana", "He leads me\nLord: hear"));
        let s = song("x.onsong", "Psalm 23: Rest\n\nVerse 1\nla\n");
        assert_eq!((s.title.as_str(), s.author.as_str(), s.lyrics.as_str()), ("Psalm 23: Rest", "", "[Verse 1]\nla"));
        // A section named by its letter, which is a chord's too.
        let s = song("x.onsong", "Title\nAna Cruz\n\nV1:\nfirst\n\nC:\n[G]chorus\n\n[C]\n\nA:\nodd\n\nO:\nother\n");
        assert_eq!(s.lyrics, "[Verse 1]\nfirst\n\n[Chorus]\n[G]chorus\n\n[A]\nodd\n\n[O]\nother");
        // No artist line: the words right under the title are words, not the author.
        for (text, author, lyrics) in [
            ("Title\n[G]One line\n[C]Two lines\n", "", "[G]One line\n[C]Two lines"),
            ("Title\nOne line\nTwo lines\n\nmore\n", "", "One line\nTwo lines\n\nmore"),
            ("Title\nC:\nOne line\n", "", "[Chorus]\nOne line"),
            ("Title\nAna Cruz\n[G]One line\n", "Ana Cruz", "[G]One line"),
            ("Title\nAna Cruz\nKey: G\nOne line\n", "Ana Cruz", "One line"),
        ] {
            let s = song("x.onsong", text);
            assert_eq!((s.title.as_str(), s.author.as_str(), s.lyrics.as_str()), ("Title", author, lyrics));
        }
        // OnSong reads ChordPro too, told by its directives.
        assert_eq!(song("x.onsong", "{title: T}\n[G]la\n").title, "T");
        assert!(parse("x.onsong", b"Title\nArtist\nKey: G\n").is_err());
    }

    #[test]
    fn footers_in_other_languages() {
        let footers = [
            "CCLI-Liednummer 4768151\nAna Cruz\n© 2006 Verlag\nCCLI-Lizenznummer 99",
            "Canción CCLI # 4768151\nAna Cruz\n© 2006 Verlag\nLicencia CCLI # 99",
            "Música CCLI nº 4768151\nAna Cruz\n© 2006 Verlag\nNúmero da Licença CCLI 99",
            "CCLI 곡 번호 4768151\nAna Cruz\n© 2006 Verlag\nCCLI 라이선스 번호 99",
            "Lagu CCLI # 4768151\nAna Cruz\n© 2006 Verlag\nLisensi CCLI # 99",
        ];
        for footer in footers {
            let s = song("t.txt", &format!("Titel\n\nVerse 1\nline 99\n\n{footer}\nwww.ccli.com\n"));
            assert_eq!((s.ccli.as_str(), s.author.as_str(), s.copyright.as_str()), ("4768151", "Ana Cruz", "2006 Verlag"), "{footer}");
            assert_eq!(s.lyrics, "[Verse 1]\nline 99", "{footer}");
        }
        // A licence number alone, a © line naming CCLI, and lyrics about licences or numbers are no song number.
        for text in ["CCLI-Lizenznummer 99", "© 2006 Verlag, CCLI 99", "la licencia 99", "die Lizenz 99"] {
            let s = song("t.txt", &format!("Titel\n\nline\n\n{text}\n"));
            assert_eq!((s.ccli.as_str(), s.lyrics.as_str()), ("", format!("line\n\n{text}").as_str()));
        }
    }

    /// Footers the importer has always read, whatever else stands on the line of the song's number.
    #[test]
    fn a_ccli_song_line_is_always_a_footer() {
        let lines = [
            ("CCLI Song # 4768151 CCLI License # 99", "4768151"),
            ("CCLI Song # 4768151 (licensed)", "4768151"),
            ("CCLI Song # 4768151 www.ccli.com", "4768151"),
            ("CCLI Song No. 4768151 / 2006", "4768151"),
            ("CCLI Song #", ""),
            ("CCLI Song # CCLI License # 99", ""),
            ("CCLI SongSelect License 99", ""),
        ];
        for (line, number) in lines {
            let text = format!("Title\n\nVerse 1\nline\n\n{line}\nAna Cruz\n© 2006 Pub\n");
            let s = song("t.txt", &text);
            assert_eq!((s.lyrics.as_str(), s.ccli.as_str(), s.author.as_str()), ("[Verse 1]\nline", number, "Ana Cruz"), "{line}");
            let c = clean_up(&text);
            assert_eq!((c.ccli.as_str(), c.copyright.as_str()), (number, "2006 Pub"), "{line}");
        }
    }

    /// "CCLI" and a number is the song's only when the line or the footer says so: churches print their licence so too.
    #[test]
    fn a_bare_ccli_number_is_not_the_songs() {
        for line in ["Used by permission. CCLI #123456", "All songs used by permission. CCLI #123456", "CCLI 123456"] {
            let text = format!("Title\n\nline one\nline two\n\nAna Cruz\n© 2006 Pub\n{line}\n");
            assert_eq!(song("t.txt", &text).ccli, "", "{line}");
            assert_eq!(clean_up(&text).ccli, "", "{line}");
            // Under the words it doesn't make them a footer.
            let text = format!("line one\n{line}");
            assert_eq!(clean_up(&text).lyrics, text);
        }
        // In a SongSelect footer, beside the licence's own line, it is; and only its first number.
        for line in ["CCLI-nr 4768151 / 2006", "CCLI # 4768151", "Song CCLI: 4768151 (2006)"] {
            let s = song("t.txt", &format!("Title\n\nline\n\n{line}\nAna Cruz\n© 2006 Pub\nCCLI License # 99\n"));
            assert_eq!((s.ccli.as_str(), s.author.as_str(), s.lyrics.as_str()), ("4768151", "Ana Cruz", "line"), "{line}");
        }
    }

    #[test]
    fn plain_text_chord_sheets() {
        let sheet = "Grace\n\nVerse 1\nG       C\nAmazing grace\n    D         G\nhow sweet the sound\n";
        assert_eq!(song("g.txt", sheet).lyrics, "[Verse 1]\n[G]Amazing [C]grace\nhow [D]sweet the [G]sound");
        // One chord-looking line could be a lyric: left alone.
        assert_eq!(song("h.txt", "Song\n\nG  C\nwords\nmore").lyrics, "G  C\nwords\nmore");
    }

    #[test]
    fn clean_up_pasted_lyrics() {
        let pasted = "VERSE 1:\r\nG       C   \r\nAmazing grace\r\n\r\n\r\n\r\nchorus 2\r\nMy chains\r\n\
                      Pre-Chorus\r\nx\r\n[BRIDGE]\r\nG  C  D\r\n\r\nTag\r\nEnding:\r\nIntro\r\n\
                      [Chorus]\r\n[G]already [C]inline\r\n\r\n\
                      CCLI Song # 4768151\r\nChris Tomlin | John Newton\r\n\u{a9} 2006 sixsteps Music\r\n\
                      For use solely with the SongSelect\u{ae} Terms of Use. All rights reserved. www.ccli.com\r\nCCLI License # 1\r\n";
        let c = clean_up(pasted);
        assert_eq!(
            c.lyrics,
            "[Verse 1]\n[G]Amazing [C]grace\n\n[chorus 2]\nMy chains\n\n[Pre-Chorus]\nx\n\n[Bridge]\n[G] [C] [D]\n\n\
             [Tag]\n\n[Ending]\n\n[Intro]\n\n[Chorus]\n[G]already [C]inline"
        );
        assert_eq!((c.ccli.as_str(), c.author.as_str(), c.copyright.as_str()), ("4768151", "Chris Tomlin, John Newton", "2006 sixsteps Music"));
        // VERSE 1:, chorus 2, Pre-Chorus, [BRIDGE], Tag, Ending:, Intro; [Chorus] was already a marker.
        assert_eq!((c.headings, c.chord_lines), (7, 2));
        // A © line alone is a footer too; tidy lyrics with no footer come back unchanged.
        let c = clean_up("[Verse 1]\nline\n\n\u{a9} 1779 John Newton");
        assert_eq!((c.lyrics.as_str(), c.copyright.as_str(), c.author.as_str()), ("[Verse 1]\nline", "1779 John Newton", ""));
        let tidy = "[Verse 1]\n[G]Amazing grace\n[G] [C]\n\n[Chorus]\nline";
        assert_eq!(clean_up(tidy), Cleaned { lyrics: tidy.into(), ..Cleaned::default() });
        // Chords in a bracketed line keep their case.
        assert_eq!(clean_up("[F#M7] [C]\nx").lyrics, "[F#M7] [C]\nx");
        assert_eq!(title_case("PRE-CHORUS 2"), "Pre-Chorus 2");
    }

    const OPENLYRICS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<song xmlns="http://openlyrics.info/namespace/2009/song" version="0.8" createdIn="OpenLP 2.4">
  <properties>
    <titles><title>Amazing Grace</title><title lang="es">Sublime Gracia</title></titles>
    <authors><author type="words">John Newton</author><author>Edwin Excell</author></authors>
    <copyright>Public Domain</copyright>
    <ccliNo>22025</ccliNo>
    <tempo type="text">moderate</tempo>
    <key>G</key>
    <verseOrder>v1 c v2 c o1</verseOrder>
    <songbooks><songbook name="Hymns" entry="48"/><songbook name="Other" entry="9"/></songbooks>
    <themes><theme>Grace</theme><theme lang="en-US"> Hope </theme></themes>
    <comments><comment>Capo 2</comment><comment>Slow last verse</comment></comments>
  </properties>
  <lyrics>
    <verse name="v1">
      <lines>Amazing <chord name="G"/>grace how sweet<br/>
        the sound &amp; more</lines>
      <lines><comment>softly</comment>that saved a wretch</lines>
    </verse>
    <verse name="c"><lines>Chorus line</lines></verse>
    <verse name="v2"><lines>Twas grace</lines></verse>
    <verse name="o1"><lines>Other bit</lines></verse>
    <verse name="Tag"><lines>Tag line</lines></verse>
  </lyrics>
</song>"#;

    #[test]
    fn openlyrics_import() {
        let s = song("Amazing Grace.xml", OPENLYRICS);
        assert_eq!(s.title, "Amazing Grace");
        assert_eq!(s.author, "John Newton, Edwin Excell");
        assert_eq!((s.copyright.as_str(), s.ccli.as_str()), ("Public Domain", "22025"));
        assert_eq!(s.arrangement, "V1 C V2 C Other1");
        assert_eq!((s.alt_title.as_str(), s.key.as_str(), s.tempo), ("Sublime Gracia", "G", 0));
        assert_eq!((s.songbook.as_str(), s.songbook_number.as_str()), ("Hymns", "48"));
        assert_eq!((s.tags.as_str(), s.notes.as_str()), ("Grace, Hope", "Capo 2\nSlow last verse"));
        assert_eq!(
            s.lyrics,
            "[Verse 1]\nAmazing [G]grace how sweet\nthe sound & more\n\nthat saved a wretch\n\n[Chorus]\nChorus line\n\n\
             [Verse 2]\nTwas grace\n\n[Other 1]\nOther bit\n\n[Tag]\nTag line"
        );
        // The order finds every section it names.
        let order: Vec<String> = song::parse_slides(&s.lyrics, &s.arrangement, 0).into_iter().map(|s| s.label).collect();
        assert_eq!(order, ["Verse 1", "Verse 1", "Chorus", "Verse 2", "Chorus", "Other 1"]);
    }

    #[test]
    fn openlyrics_languages() {
        let xml = r#"<song xmlns="http://openlyrics.info/namespace/2009/song" version="0.9"><properties><titles>
            <title>Grace</title></titles></properties><lyrics>
            <verse name="v1" lang="en"><lines>Amazing grace</lines></verse>
            <verse name="v1" lang="es"><lines>Sublime gracia</lines></verse>
            <verse name="c" lang="en"><lines>My chains</lines></verse>
            <verse name="c" lang="es"><lines>Mis <chord name="G"/>cadenas</lines></verse>
            <verse name="v1" lang="de"><lines>Erstaunliche Gnade</lines></verse>
            </lyrics></song>"#;
        let s = song("grace.xml", xml);
        assert_eq!(s.lyrics, "[Verse 1]\nAmazing grace\n\n[Chorus]\nMy chains");
        // The second language is the translation; a third is left out.
        assert_eq!(s.translation, "[Verse 1]\nSublime gracia\n\n[Chorus]\nMis [G]cadenas");
        // One language, with or without `lang`: no translation.
        let unmarked = ["en", "es", "de"].iter().fold(xml.to_string(), |x, l| x.replace(&format!(" lang=\"{l}\""), ""));
        assert_eq!(song("one.xml", &unmarked).translation, "");
    }

    #[test]
    fn chordpro_import() {
        let cho = "{title: Amazing Grace}\n{artist: John Newton}\n{composer: John Newton}\n{copyright: Public Domain}\n\
                   # a comment\n[G]Amazing [C] grace how [G]sweet the sound\nThat [D]saved a wretch like me\n[G] [C] [D]\n\n\
                   {soc}\n[C]My chains are [G]gone\n{eoc}\n\nTwas grace\n{c: Bridge}\nBridge line\n\
                   {start_of_chorus: Chorus 2}\nsecond\n{end_of_chorus}\n{sot}\ne|---3---|\n{eot}\n";
        let s = song("grace.cho", cho);
        assert_eq!(s.title, "Amazing Grace");
        assert_eq!(s.author, "John Newton");
        assert_eq!(s.copyright, "Public Domain");
        // Chords stay inline, chord-only lines stay; the audience sees the same words as before.
        assert_eq!(
            s.lyrics,
            "[Verse 1]\n[G]Amazing [C] grace how [G]sweet the sound\nThat [D]saved a wretch like me\n[G] [C] [D]\n\n\
             [Chorus]\n[C]My chains are [G]gone\n\n[Verse 2]\nTwas grace\n\n[Bridge]\nBridge line\n\n[Chorus 2]\nsecond"
        );
        let words: Vec<String> = song::parse_slides(&s.lyrics, "", 0).into_iter().map(|s| s.text).collect();
        assert_eq!(
            words,
            ["Amazing grace how sweet the sound\nThat saved a wretch like me", "My chains are gone", "Twas grace", "Bridge line", "second"]
        );
        // Annotations and a lone chord go; intro chords start a verse.
        let s = song("x.cho", "[G] [D]\n[*Riff] [G]la [x]la\n[C]\n{key: Bb}\n{tempo: 72}\n");
        assert_eq!((s.lyrics.as_str(), s.key.as_str(), s.tempo), ("[Verse 1]\n[G] [D]\n[G]la la", "Bb", 72));
        // Recognised by its directives whatever the extension; no title falls back to the name.
        let s = song("Untitled.txt", "{soc}\nla la\n{eoc}\n");
        assert_eq!((s.title.as_str(), s.lyrics.as_str()), ("Untitled", "[Chorus]\nla la"));
    }

    #[test]
    fn opensong_import() {
        let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<song>\n  <title>Amazing Grace</title>\n  \
                   <author>John Newton</author>\n  <copyright>Public Domain</copyright>\n  <ccli>22025</ccli>\n  \
                   <presentation>V1 V2 C</presentation>\n  <lyrics>[V]\n.G       C\n1 Amazing grace\n2 Twas grace\n\
                   1 how sweet\n2 that taught\n;comment\n[C]\n Chorus a|Chorus b||Chorus c\n</lyrics>\n</song>";
        let s = song("Amazing Grace", xml);
        assert_eq!((s.title.as_str(), s.author.as_str()), ("Amazing Grace", "John Newton"));
        assert_eq!((s.copyright.as_str(), s.ccli.as_str(), s.arrangement.as_str()), ("Public Domain", "22025", "V1 V2 C"));
        assert_eq!(
            s.lyrics,
            "[Verse 1]\nAmazing grace\nhow sweet\n\n[Verse 2]\nTwas grace\nthat taught\n\n[Chorus]\nChorus a\nChorus b\n\nChorus c"
        );
        let order: Vec<String> = song::parse_slides(&s.lyrics, &s.arrangement, 0).into_iter().map(|s| s.text).collect();
        assert_eq!(order, ["Amazing grace\nhow sweet", "Twas grace\nthat taught", "Chorus a\nChorus b", "Chorus c"]);
    }

    #[test]
    fn openlyrics_round_trip() {
        let original = Song {
            id: 7,
            title: "Holy & \"Free\" <Live>".into(),
            author: "Chris Tomlin, John Newton".into(),
            copyright: "2006 sixsteps Music".into(),
            ccli: "4768151".into(),
            arrangement: "V1 C V2 C P2 B Tag C".into(),
            lyrics: "Intro words\n\n[Verse 1]\nAmazing grace\nhow sweet\n\nthe sound\n\n[Chorus]\nMy chains\n\n\
                     [Verse 2]\nTwas grace\n\n[Pre-Chorus 2]\npre\n\n[Bridge]\nbridge\n\n[Tag]\ntag line"
                .into(),
            theme_id: Some(3),
            key: "Bb".into(),
            tempo: 72,
            tags: "Grace, Hope & Joy".into(),
            songbook: "Hymns \"Old\"".into(),
            songbook_number: "48a".into(),
            alt_title: "Chains <Gone>".into(),
            notes: "Capo 1\nSoftly on the bridge".into(),
            max_lines: Some(2),
            arrangements: vec![("Short".into(), "V1 C".into())],
            translation: "[Verse 1]\nSublime gracia\n\n[Chorus]\nMis cadenas".into(),
            track_id: Some(1),
        };
        let xml = to_openlyrics(&original);
        assert!(xml.contains("<verse name=\"v1\" lang=\"und\">\n      <lines>Sublime gracia</lines>"), "{xml}");
        assert!(xml.contains("<verseOrder>v1 c v2 c p2 b Tag c</verseOrder>"), "{xml}");
        assert!(xml.contains("<tempo type=\"bpm\">72</tempo>") && xml.contains("<key>Bb</key>"), "{xml}");
        assert!(xml.contains("<songbook name=\"Hymns &quot;Old&quot;\" entry=\"48a\"/>"), "{xml}");
        assert!(xml.contains("<verse name=\"o\">") && xml.contains("<lines>Amazing grace<br/>how sweet</lines>"), "{xml}");
        let back = song("x.xml", &xml);
        // Lines per slide is ours alone; OpenLyrics has no field for it, and one verseOrder for
        // the default order only, so named arrangements stay behind too, and the backing track with its file.
        let left = Song { id: 0, theme_id: None, max_lines: None, arrangements: vec![], track_id: None, ..original.clone() };
        assert_eq!(back, left);
        // A song without the optional fields round-trips too.
        let bare = Song { title: "Bare".into(), lyrics: "just words".into(), ..Song::default() };
        assert_eq!(song("bare.xml", &to_openlyrics(&bare)), bare);
    }

    #[test]
    fn openlyrics_chords() {
        let xml = r#"<song xmlns="http://openlyrics.info/namespace/2009/song" version="0.9"><properties><titles>
            <title>C</title></titles></properties><lyrics><verse name="v1"><lines><chord root="G"/>Amazing <chord
            root="D" structure="dom7" bass="F#">gra</chord>ce<br/><chord root="E" structure="min7"/>glo<chord
            root="C" structure="weird"/>ry<br/><chord name="G"/><br/><chord name="H"/>la</lines></verse></lyrics></song>"#;
        assert_eq!(song("c.xml", xml).lyrics, "[Verse 1]\n[G]Amazing [D7/F#]grace\n[Em7]glo[C]ry\nla");
        let chorded = Song {
            title: "Chorded".into(),
            lyrics: "[Verse 1]\n[G] [C]\n[G]Amazing glo[D/F#]ry & more\n\nplain\n\n[Chorus]\n[C]Sing".into(),
            ..Song::default()
        };
        let xml = to_openlyrics(&chorded);
        assert!(xml.contains("<lines><chord name=\"G\"/> <chord name=\"C\"/><br/><chord name=\"G\"/>Amazing glo<chord name=\"D/F#\"/>ry &amp; more</lines>"), "{xml}");
        assert_eq!(song("x.xml", &xml), chorded);
    }

    #[test]
    fn chordpro_round_trip() {
        let original = Song {
            title: "Holy Ground".into(),
            author: "Me, You".into(),
            key: "G".into(),
            tempo: 70,
            copyright: "2026 Us".into(),
            ccli: "123".into(),
            lyrics: "[Verse 1]\n[G] [C]\n[G]We are stand[D]ing\non holy ground\n\nsecond slide\n\n[Chorus]\n[C]Holy\n\n\
                     [Bridge]\n[Am]Bridge line\n\n[Chorus 2]\nagain"
                .into(),
            ..Song::default()
        };
        let cho = to_chordpro(&original);
        assert!(cho.starts_with("{title: Holy Ground}\n{artist: Me, You}\n{key: G}\n{tempo: 70}\n"), "{cho}");
        assert!(cho.contains("\n{start_of_chorus}\n[C]Holy\n{end_of_chorus}\n") && cho.contains("{comment: Bridge}"), "{cho}");
        assert!(cho.contains("{start_of_chorus: Chorus 2}"), "{cho}");
        assert_eq!(song("x.cho", &cho), original);
    }

    #[test]
    fn section_names() {
        for (name, label) in [("v1", "Verse 1"), ("V2", "Verse 2"), ("c", "Chorus"), ("p", "Pre-Chorus"), ("v1a", "Verse 1a"), ("o", ""), ("o2", "Other 2"), ("Tag", "Tag"), ("vamp", "vamp")] {
            assert_eq!(long_label(name), label, "{name}");
        }
        for label in ["Verse 1", "Chorus", "Chorus 2", "Bridge", "Pre-Chorus", "Intro", "Ending 3", "Other 1", "", "Tag", "Other"] {
            assert_eq!(long_label(&ol_name(label)), label, "{label:?}");
        }
        assert_eq!(ol_name("Misc Part"), "MiscPart");
    }

    #[test]
    fn summary_and_file_names() {
        assert_eq!(import_summary(Imported { added: 1, duplicates: 0, ..Imported::default() }, &[]), "Imported 1 song");
        assert_eq!(
            import_summary(Imported { added: 42, duplicates: 3, ..Imported::default() }, &["a.txt".into(), "b.xml".into()]),
            "Imported 42 songs, skipped 3 duplicates, 2 files couldn't be read: a.txt, b.xml"
        );
        assert_eq!(import_summary(Imported { added: 0, duplicates: 1, ..Imported::default() }, &["c".into()]), "Imported 0 songs, skipped 1 duplicate, 1 file couldn't be read: c");
        let many: Vec<String> = (1..=8).map(|n| format!("{n}.txt")).collect();
        let summary = import_summary(Imported { added: 0, duplicates: 0, ..Imported::default() }, &many);
        assert!(summary.ends_with("8 files couldn't be read: 1.txt, 2.txt, 3.txt, 4.txt, 5.txt and 3 more"), "{summary}");
        assert_eq!(file_stem("AC/DC: Live\n"), "AC-DC- Live");
        assert_eq!(file_stem(" ..hidden"), "hidden");
        assert_eq!(file_stem("  "), "Song");
        assert_eq!([file_stem("Is He Worthy?"), file_stem(r#"<"Holy" | a\b*>"#)], ["Is He Worthy", "Holy  a-b"]);
        assert_eq!(file_stem("???"), "Song");
    }

    #[test]
    fn export_never_overwrites() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("worship-badi-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("Oceans.xml"), "mine")?;
        let s = Song { title: "Oceans".into(), lyrics: "[Verse 1]\nYou call me".into(), ..Song::default() };
        assert_eq!(export_chordpro(std::slice::from_ref(&s), &dir)?, 1);
        assert!(std::fs::read_to_string(dir.join("Oceans.cho"))?.contains("{comment: Verse 1}"));
        assert_eq!(export_all(&[s.clone(), s.clone()], &dir)?, 2);
        assert_eq!(std::fs::read_to_string(dir.join("Oceans.xml"))?, "mine");
        let (songs, failed) = read_all(&[dir.join("Oceans (2).xml"), dir.join("Oceans (3).xml"), dir.join("missing.txt")]);
        assert_eq!(songs, [s.clone(), s]);
        assert_eq!(failed, ["missing.txt (can't be opened)"]);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn files_that_fail_say_why_in_plain_words() -> Result<()> {
        let dir = crate::package::TempDir::new("import-reasons")?;
        let files: [(&str, &[u8], &str); 7] = [
            ("empty.txt", b"Only a title", "no lyrics found"),
            ("empty.show", br#"{"name":"A","slides":{},"layouts":{}}"#, "no lyrics found"),
            ("broken.xml", b"<song><lyrics", "damaged, or not a song file"),
            ("broken.pptx", b"PK\x03\x04 not a zip", "damaged, or not a song file"),
            ("broken.pro", b"\x0a\x00\xff", "damaged, or not a song file"),
            ("broken.db", b"SQLite format 3\0 and nothing else", "not an OpenLP or EasyWorship song database"),
            ("video.txt", &[b'x'; MAX_FILE as usize + 1], "too big for a song file"),
        ];
        for (name, bytes, why) in files {
            std::fs::write(dir.join(name), bytes)?;
            let (songs, failed) = read_all(&[dir.join(name)]);
            assert!(songs.is_empty(), "{name}");
            assert_eq!(failed, [format!("{name} ({why})")]);
        }
        Ok(())
    }

    #[test]
    fn a_folder_reads_in_name_order_whatever_the_threads() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("worship-badi-read-all-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        for n in 0..50 {
            let text = if n % 7 == 3 { String::new() } else { format!("Song {n:02}\r\n\r\nWords {n}\r\n") };
            std::fs::write(dir.join(format!("{n:02}.txt")), text)?;
        }
        std::fs::write(dir.join("big.txt"), vec![b'a'; MAX_FILE as usize + 1])?;
        let titles: Vec<String> = (0..50).filter(|n| n % 7 != 3).map(|n| format!("Song {n:02}")).collect();
        let empty: Vec<String> = (0..50).filter(|n| n % 7 == 3).map(|n| format!("{n:02}.txt (no lyrics found)")).collect();
        // More threads than files too: the chunks must still come back in order.
        for threads in [1, 2, 3, 8, 64] {
            let (songs, failed) = read_in(std::slice::from_ref(&dir), threads);
            assert_eq!(songs.iter().map(|s| s.title.clone()).collect::<Vec<_>>(), titles, "{threads} threads");
            assert_eq!(songs[0].lyrics, "Words 0");
            assert_eq!(failed, [empty.clone(), vec!["big.txt (too big for a song file)".to_string()]].concat(), "{threads} threads");
        }
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
