//! VideoPsalm songbooks: many songs in one `.json`, or that file zipped as `.vpc`. The text is JSON
//! with bare keys and raw line breaks inside strings, so `repair` makes it JSON first.
use super::{slide_lines, token};
use crate::chords::{is_chord, is_section};
use crate::db::Song;
use crate::songfile::{Refused, decode, tidy};
use anyhow::{Context, Result, bail};
use serde::de::{Deserialize, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read as _};
use std::marker::PhantomData;
use zip::ZipArchive;

/// Section names by their letter in `Sequence` ("V1 C1 V2 C1"), as FreeShow's importer reads them.
const SECTIONS: [(char, &str); 10] = [
    ('V', "Verse"), ('S', "Verse"), ('C', "Chorus"), ('R', "Chorus"), ('P', "Pre-Chorus"), ('B', "Bridge"), ('T', "Tag"),
    ('I', "Intro"), ('O', "Outro"), ('N', "Interlude"),
];

/// Most entries a `.vpc` may have.
const MAX_ENTRIES: usize = 10_000;

/// The songbook text zipped in a `.vpc`, at most `max` bytes of it.
pub fn unzip(bytes: &[u8], max: u64) -> Result<Vec<u8>> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).context("not a readable zip file")?;
    // Names, links, entry count and declared size, as for every zip; media beside the text may be larger than it.
    crate::backup::checked(&mut zip, 1 << 30, MAX_ENTRIES)?;
    let songbook = |n: &std::borrow::Cow<str>| n.to_lowercase().ends_with(".json") && !n.starts_with("__MACOSX/");
    let name = zip.file_names().flatten().find(songbook).context("no songbook in the zip")?.into_owned();
    let mut text = Vec::new();
    zip.by_name(&name)?.take(max + 1).read_to_end(&mut text)?;
    if text.len() as u64 > max {
        bail!(Refused(tk!("too big for a song file")));
    }
    Ok(text)
}

/// The songs of a songbook; None if the file isn't one.
pub fn songs(bytes: &[u8]) -> Option<Vec<Song>> {
    let text = decode(bytes);
    // Most files aren't: look before reading one whole.
    if !text.trim_start().starts_with('{') || !text.contains("Songs") {
        return None;
    }
    let Read(book) = serde_json::from_str::<Read<RawBook>>(&repair(&text)).ok()?;
    let (mut songs, name) = (book.songs.0?, one_line(&book.name));
    songs.iter_mut().for_each(|s| s.songbook = name.clone());
    Some(songs)
}

/// The parts of a songbook the import uses, read without keeping the rest: a tree of every value took 2.7 GB for a
/// 32 MB file of small ones.
#[derive(Default)]
struct RawBook {
    name: String,
    songs: RawSongs,
}

/// The songs that have words, each made as it is read; None when `Songs` isn't a list.
#[derive(Default)]
struct RawSongs(Option<Vec<Song>>);

/// A song's text fields by name, and its verses' texts.
#[derive(Default)]
struct RawSong {
    fields: HashMap<&'static str, String>,
    verses: Vec<RawVerse>,
}

#[derive(Default)]
struct RawVerse(String);

const FIELDS: [&str; 12] =
    ["Text", "Alias", "Author", "Composer", "Copyright", "CCLI", "Theme", "ID", "Sequence", "Memo1", "Memo2", "Memo3"];

/// What a value gives, by its kind. A kind that isn't expected gives what a missing value does, so one odd field
/// never costs the songbook.
trait Kept: Default {
    /// A string, or a number as text.
    fn text(_: String) -> Self {
        Self::default()
    }
    /// The next value of a list; false at its end.
    fn element<'de, A: SeqAccess<'de>>(&mut self, list: &mut A) -> Result<bool, A::Error> {
        Ok(list.next_element::<IgnoredAny>()?.is_some())
    }
    /// The value of an object's `key`.
    fn entry<'de, A: MapAccess<'de>>(&mut self, _key: &str, object: &mut A) -> Result<(), A::Error> {
        object.next_value::<IgnoredAny>().map(drop)
    }
}

impl Kept for String {
    fn text(text: String) -> Self {
        text
    }
}

impl Kept for RawBook {
    fn entry<'de, A: MapAccess<'de>>(&mut self, key: &str, object: &mut A) -> Result<(), A::Error> {
        match key {
            "Text" => self.name = object.next_value::<Read<_>>()?.0,
            "Songs" => self.songs = object.next_value::<Read<_>>()?.0,
            _ => drop(object.next_value::<IgnoredAny>()?),
        }
        Ok(())
    }
}

impl Kept for RawSongs {
    fn element<'de, A: SeqAccess<'de>>(&mut self, list: &mut A) -> Result<bool, A::Error> {
        let songs = self.0.get_or_insert_default();
        let Some(Read(raw)) = list.next_element::<Read<RawSong>>()? else { return Ok(false) };
        songs.extend(Some(song(&raw)).filter(|s| !s.lyrics.is_empty()));
        Ok(true)
    }
}

impl Kept for RawSong {
    fn entry<'de, A: MapAccess<'de>>(&mut self, key: &str, object: &mut A) -> Result<(), A::Error> {
        if key == "Verses" {
            self.verses = object.next_value::<Read<_>>()?.0;
        } else if let Some(name) = FIELDS.iter().find(|f| **f == key) {
            self.fields.insert(name, object.next_value::<Read<_>>()?.0);
        } else {
            object.next_value::<IgnoredAny>()?;
        }
        Ok(())
    }
}

impl Kept for Vec<RawVerse> {
    fn element<'de, A: SeqAccess<'de>>(&mut self, list: &mut A) -> Result<bool, A::Error> {
        let verse = list.next_element::<Read<RawVerse>>()?;
        let more = verse.is_some();
        self.extend(verse.map(|v| v.0));
        Ok(more)
    }
}

impl Kept for RawVerse {
    fn entry<'de, A: MapAccess<'de>>(&mut self, key: &str, object: &mut A) -> Result<(), A::Error> {
        match key {
            "Text" => self.0 = object.next_value::<Read<_>>()?.0,
            _ => drop(object.next_value::<IgnoredAny>()?),
        }
        Ok(())
    }
}

/// Any JSON value, read as a `T`.
struct Read<T>(T);

impl<'de, T: Kept> Deserialize<'de> for Read<T> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Any<T>(PhantomData<T>);
        impl<'de, T: Kept> Visitor<'de> for Any<T> {
            type Value = Read<T>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("any value")
            }
            fn visit_unit<E>(self) -> Result<Read<T>, E> {
                Ok(Read(T::default()))
            }
            fn visit_bool<E>(self, _: bool) -> Result<Read<T>, E> {
                Ok(Read(T::default()))
            }
            fn visit_i64<E>(self, n: i64) -> Result<Read<T>, E> {
                Ok(Read(T::text(n.to_string())))
            }
            fn visit_u64<E>(self, n: u64) -> Result<Read<T>, E> {
                Ok(Read(T::text(n.to_string())))
            }
            fn visit_f64<E>(self, n: f64) -> Result<Read<T>, E> {
                Ok(Read(T::text(n.to_string())))
            }
            fn visit_str<E>(self, text: &str) -> Result<Read<T>, E> {
                Ok(Read(T::text(text.to_string())))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Read<T>, A::Error> {
                let mut kept = T::default();
                while kept.element(&mut list)? {}
                Ok(Read(kept))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut object: A) -> Result<Read<T>, A::Error> {
                let mut kept = T::default();
                while let Some(key) = object.next_key::<String>()? {
                    kept.entry(&key, &mut object)?;
                }
                Ok(Read(kept))
            }
        }
        from.deserialize_any(Any(PhantomData))
    }
}

fn song(song: &RawSong) -> Song {
    let raw = |key: &str| song.fields.get(key).map_or("", String::as_str);
    let field = |key: &str| one_line(raw(key));
    let (labels, arrangement) = sections(&field("Sequence"), song.verses.len());
    let mut lines = Vec::new();
    for (RawVerse(verse), label) in song.verses.iter().zip(&labels) {
        let words = words(verse);
        if !words.trim().is_empty() {
            lines.push(format!("[{label}]"));
            lines.extend(words.lines().map(|l| l.trim().to_string()));
        }
    }
    let lyrics = tidy(lines);
    let mut title = field("Text");
    if title.is_empty() {
        title = lyrics.lines().find(|l| !is_section(l)).map(|l| crate::chords::strip(l).into_owned()).unwrap_or_default();
    }
    let mut authors = [field("Author"), field("Composer")].to_vec();
    authors.dedup();
    authors.retain(|a| !a.is_empty());
    let lines_of = |key: &str, sep: &str| slide_lines(raw(key)).collect::<Vec<_>>().join(sep);
    let mut notes = ["Memo1", "Memo2", "Memo3"].map(|key| lines_of(key, "\n")).to_vec();
    notes.retain(|n| !n.is_empty());
    Song {
        title,
        alt_title: field("Alias"),
        author: authors.join(", "),
        copyright: field("Copyright"),
        ccli: field("CCLI"),
        tags: lines_of("Theme", ", "),
        songbook_number: field("ID"),
        notes: notes.join("\n\n"),
        arrangement,
        lyrics,
        ..Song::default()
    }
}

/// A label for each of `count` verses, and the arrangement. `Sequence` names the sections in the
/// order they are sung, and the verses are stored in the order it first names them. When the two
/// don't add up the verses are only numbered.
fn sections(sequence: &str, count: usize) -> (Vec<String>, String) {
    let named: Option<Vec<String>> = sequence
        .split_whitespace()
        .map(|code| {
            let letter = code.chars().next()?.to_ascii_uppercase();
            let (_, name) = SECTIONS.iter().find(|(l, _)| *l == letter)?;
            let number = &code[letter.len_utf8()..];
            number.bytes().all(|b| b.is_ascii_digit()).then(|| format!("{name} {number}").trim_end().to_string())
        })
        .collect();
    let order = named.unwrap_or_default();
    let mut seen = HashSet::new();
    let labels: Vec<String> = order.iter().filter(|l| seen.insert(*l)).cloned().collect();
    if labels.len() != count {
        return ((1..=count).map(|n| format!("Verse {n}")).collect(), String::new());
    }
    let arrangement = if order == labels { String::new() } else { order.iter().map(|l| token(l)).collect::<Vec<_>>().join(" ") };
    (labels, arrangement)
}

/// A verse's words: `[G]` chords stay, other bracketed text goes in parentheses (alone on a line it
/// would read as a section), and font tags (`<b>`, `</f>`) go.
fn words(verse: &str) -> String {
    let mut out = Vec::new();
    for mut rest in verse.lines() {
        let mut line = String::new();
        while let Some(i) = rest.find(['[', '<']) {
            let (before, from) = rest.split_at(i);
            line += before;
            let tag = from.starts_with('<');
            let close = if tag { '>' } else { ']' };
            // Only near by: an unclosed bracket must not cost a search of everything after it, each time.
            let end = from.char_indices().take(64).find(|(_, c)| *c == close);
            rest = match end.map(|(end, _)| (&from[1..end], &from[end + 1..])) {
                Some((chord, after)) if !tag => {
                    line += &if is_chord(chord) { format!("[{chord}]") } else { format!("({chord})") };
                    after
                }
                Some((name, after)) if name.starts_with(|c: char| c == '/' || c.is_ascii_alphabetic()) => after,
                _ => {
                    line += &from[..1];
                    &from[1..]
                }
            };
        }
        line += rest;
        // A line left with one chord alone would read as a section too.
        if !is_section(&line) {
            out.push(line);
        }
    }
    out.join("\n")
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// VideoPsalm's text as JSON: bare words quoted, raw line breaks and tabs in strings escaped.
fn repair(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            out.push(c);
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => match chars.next() {
                        Some(next) if "\"\\/bfnrtu".contains(next) => out.extend([c, next]),
                        Some(next) => out.extend([c, c, next]),
                        None => {}
                    },
                    '\n' => out += "\\n",
                    '\t' => out += "\\t",
                    c if c.is_control() => {}
                    c => out.push(c),
                }
            }
            out.push('"');
        } else if c.is_alphanumeric() || matches!(c, '_' | '-') {
            let mut word = String::from(c);
            while let Some(c) = chars.next_if(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '+' | '.')) {
                word.push(c);
            }
            // A key, unless it is a number, true, false or null.
            if serde_json::from_str::<Value>(&word).is_ok() { out += &word } else { out += &format!("\"{word}\"") }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::songfile::read_all;
    use std::io::Write as _;

    /// A songbook of two songs, in VideoPsalm's own spelling of JSON.
    const BOOK: &str = "\u{feff}{Abbreviation:\"TB\",Songs:[{ID:3,Composer:\"Ana Cruz\",Author:\"Ana Cruz\",Capo:-1,Copyright:\"Public\r\nDomain\",\
        Theme:\"grace\r\nhope\",CCLI:\"12345\",Alias:\"Morning\",Memo1:\"Slow\r\nstart\r\n\",Memo2:\"\",Sequence:\"V1 C1 V2 C1\",Verses:[{\r\n\
        Text:\"New [G]every <b>morning</b>,\r\nSongs: \\\"rise\\\" \\\\ [x2]\r\n\r\nsecond slide\"},{ID:2,Tag:1,\r\nText:\"Sing, {we} sing\r\n[C]\"},{ID:3,\r\n\
        Text:\"Dusk \\wakes\tso 3 < 4\"}],IsAudioFileEnabled:1,Scale:0.75,\r\nText:\"Every Morning\"},\
        {Sequence:\"V1 C1\",Verses:[{Text:\"One\"},{Text:\"Two\"},{ID:3},{Text:\"Four\"}]},{Text:\"No verses\"}],\r\nText:\"Test Book\"}\r\n";

    #[test]
    fn a_songbook_gives_all_its_songs() {
        let songs = songs(BOOK.as_bytes()).unwrap();
        assert_eq!(songs.len(), 2, "the song with no verses is left out");
        let s = &songs[0];
        assert_eq!((s.title.as_str(), s.alt_title.as_str(), s.author.as_str()), ("Every Morning", "Morning", "Ana Cruz"));
        assert_eq!((s.copyright.as_str(), s.ccli.as_str(), s.tags.as_str()), ("Public Domain", "12345", "grace, hope"));
        assert_eq!((s.songbook.as_str(), s.songbook_number.as_str(), s.notes.as_str()), ("Test Book", "3", "Slow\nstart"));
        assert_eq!(
            s.lyrics,
            "[Verse 1]\nNew [G]every morning,\nSongs: \"rise\" \\ (x2)\n\nsecond slide\n\n[Chorus 1]\nSing, {we} sing\n\n\
             [Verse 2]\nDusk \\wakes\tso 3 < 4"
        );
        let order: Vec<String> = crate::song::parse_slides(&s.lyrics, &s.arrangement, 0).into_iter().map(|s| s.label).collect();
        assert_eq!(order, ["Verse 1", "Verse 1", "Chorus 1", "Verse 2", "Chorus 1"]);
        // A sequence that doesn't fit the verses: numbered, in their order. No title: the first line.
        let s = &songs[1];
        assert_eq!((s.title.as_str(), s.arrangement.as_str()), ("One", ""));
        assert_eq!(s.lyrics, "[Verse 1]\nOne\n\n[Verse 2]\nTwo\n\n[Verse 4]\nFour");
    }

    #[test]
    fn songbook_files_and_zips() -> Result<()> {
        let dir = super::super::temp_dir("videopsalm")?;
        std::fs::write(dir.join("a.json"), BOOK)?;
        let mut zip = zip::ZipWriter::new(std::fs::File::create(dir.join("b.vpc"))?);
        zip.start_file("Book.json", zip::write::SimpleFileOptions::default())?;
        zip.write_all(BOOK.as_bytes())?;
        zip.finish()?;
        std::fs::write(dir.join("c.json"), r#"{"window": {"width": 100}}"#)?;
        std::fs::write(dir.join("d.json"), "{Songs:[{Text:\"Cut sho")?;
        std::fs::write(dir.join("e.json"), "{Songs:[],Text:\"Empty\"}")?;
        std::fs::write(dir.join("f.vpc"), "PK\u{3}\u{4} not a zip")?;
        let (songs, failed) = read_all(&[dir.to_path_buf()]);
        assert_eq!(songs.len(), 4);
        assert_eq!(songs[..2], songs[2..]);
        let damaged = "(damaged, or not a song file)";
        let expected = [format!("c.json {damaged}"), format!("d.json {damaged}"), "e.json (no lyrics found)".into(), format!("f.vpc {damaged}")];
        assert_eq!(failed, expected);
        // The size in a zip's header is never trusted, and no text past the cap is read.
        let zip = std::fs::read(dir.join("b.vpc"))?;
        assert_eq!(unzip(&zip, BOOK.len() as u64)?, BOOK.as_bytes());
        assert!(unzip(&zip, BOOK.len() as u64 - 1).is_err());
        Ok(())
    }

    /// Fields of the wrong kind count as missing, unused ones are passed over, and a list of nothing gives nothing.
    #[test]
    fn odd_fields_are_tolerated() {
        let book = "{Songs:[1,\"x\",null,[2],{Text:[3],ID:{a:1},CCLI:12345,Author:true,Composer:\"Ana\",Verses:[{Text:\"One\",Text:\"Two\"},5,\
            {Text:{b:[]}},{Other:[[{c:1}]],Text:\"Three\"}]},{Verses:3},{Verses:[{a:0},{a:0}]}],Text:7}";
        let songs = songs(book.as_bytes()).unwrap();
        assert_eq!(songs.len(), 1);
        let s = &songs[0];
        assert_eq!((s.title.as_str(), s.author.as_str(), s.ccli.as_str(), s.songbook.as_str()), ("Two", "Ana", "12345", "7"));
        assert_eq!((s.songbook_number.as_str(), s.lyrics.as_str()), ("", "[Verse 1]\nTwo\n\n[Verse 4]\nThree"));
    }

    #[test]
    fn a_songbook_past_the_cap_is_refused() -> Result<()> {
        let dir = super::super::temp_dir("videopsalm-cap")?;
        let mut text = String::from("{Songs:[{Verses:[{Text:\"One\"}]},");
        while text.len() <= 16 << 20 {
            text += "{a:0},";
        }
        text += "{a:0}]}";
        std::fs::write(dir.join("a.json"), &text)?;
        let mut zip = zip::ZipWriter::new(std::fs::File::create(dir.join("b.vpc"))?);
        zip.start_file("Book.json", zip::write::SimpleFileOptions::default())?;
        zip.write_all(text.as_bytes())?;
        zip.finish()?;
        let (songs, failed) = read_all(&[dir.to_path_buf()]);
        assert_eq!((songs.len(), failed), (0, vec!["a.json (too big for a song file)".into(), "b.vpc (too big for a song file)".into()]));
        Ok(())
    }

    #[test]
    fn broken_text_is_never_a_panic() {
        for end in 0..BOOK.trim_end().len() {
            assert!(songs(&BOOK.as_bytes()[..end]).is_none(), "cut at {end}");
        }
        for text in ["{Songs:[1,\"x\",{Verses:3},{Verses:[4,{Text:5}]}]}", "{Songs:{}}", "{Songs:[{Sequence:\"é1 V\",Verses:[{Text:\"[ <\"}]}]}"] {
            _ = songs(text.as_bytes());
        }
        assert!(songs(format!("{{Songs:{}", "[".repeat(100_000)).as_bytes()).is_none());
        // A long line of unclosed brackets is read in one pass.
        let started = std::time::Instant::now();
        let long = format!("{{Songs:[{{Verses:[{{Text:\"{}\"}}]}}]}}", "[<".repeat(50_000));
        assert_eq!(songs(long.as_bytes()).unwrap().len(), 1);
        assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
    }
}
