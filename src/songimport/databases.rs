//! Song databases: OpenLP's `songs.sqlite`, and EasyWorship 6 and 7's `Songs.db` with the
//! `SongWords.db` beside it. Both are opened read-only.
use super::{attr, reference, rtf, slide_lines};
use crate::db::Song;
use crate::songfile::{Refused, long_label, lyrics, order_token, tidy};
use anyhow::{Result, bail};
use quick_xml::Reader;
use quick_xml::events::Event;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, Row};
use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    OpenLp,
    EasyWorship,
    /// EasyWorship's SongWords.db, read through Songs.db.
    EasyWorshipWords,
    Other,
}

impl Kind {
    pub fn has_songs(self) -> bool {
        matches!(self, Kind::OpenLp | Kind::EasyWorship)
    }
}

/// What an SQLite file holds, by its tables; None if `path` isn't an SQLite file.
pub fn kind(path: &Path) -> Option<Kind> {
    is_sqlite(path).then(|| open(path).map_or(Kind::Other, |c| kind_of(&c)))
}

/// `kind` for the file `path` with metadata `meta`, remembered while its size and modification
/// time stay the same.
pub fn kind_of_file(path: &Path, meta: &std::fs::Metadata) -> Option<Kind> {
    type Sniffed = HashMap<(PathBuf, u64, SystemTime), Option<Kind>>;
    static SNIFFED: LazyLock<Mutex<Sniffed>> = LazyLock::new(Default::default);
    let Ok(modified) = meta.modified() else { return kind(path) };
    let key = (path.to_path_buf(), meta.len(), modified);
    if let Some(&kind) = SNIFFED.lock().ok().as_ref().and_then(|seen| seen.get(&key)) {
        return kind;
    }
    let found = kind(path);
    if let Ok(mut seen) = SNIFFED.lock() {
        // shortcut: forgets everything past 10,000 files; an LRU if someone imports from bigger folders often.
        if seen.len() >= 10_000 {
            seen.clear();
        }
        seen.insert(key, found);
    }
    found
}

/// All the songs in an OpenLP or EasyWorship database, songs with no title or lyrics left out;
/// None if `path` isn't an SQLite file. Errors are worded for the user.
pub fn read_database(path: &Path) -> Option<Result<Vec<Song>>> {
    // A file a folder import just sniffed isn't opened again.
    std::fs::metadata(path).ok().and_then(|meta| kind_of_file(path, &meta))?;
    let songs = open(path).map_err(anyhow::Error::from).and_then(|conn| match kind_of(&conn) {
        Kind::OpenLp => openlp(&conn),
        Kind::EasyWorship => {
            let words = path.with_file_name("SongWords.db");
            if !words.is_file() {
                bail!(Refused(tk!("EasyWorship's SongWords.db must be in the same folder")));
            }
            easyworship(&conn, &open(&words)?)
        }
        Kind::EasyWorshipWords => bail!(Refused(tk!("pick Songs.db instead; SongWords.db is read from beside it"))),
        Kind::Other => bail!(Refused(tk!("not an OpenLP or EasyWorship song database"))),
    });
    Some(songs.map(|songs| songs.into_iter().filter(|s| !s.title.is_empty() && !s.lyrics.is_empty()).collect()))
}

fn is_sqlite(path: &Path) -> bool {
    let mut header = [0; 16];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut header)).is_ok() && &header == b"SQLite format 3\0"
}

fn open(path: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
}

fn kind_of(conn: &Connection) -> Kind {
    let has = |table: &str| {
        conn.query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1", [table], |_| Ok(())).is_ok()
    };
    if has("songs") && has("authors_songs") {
        Kind::OpenLp
    } else if has("song") {
        Kind::EasyWorship
    } else if has("word") {
        Kind::EasyWorshipWords
    } else {
        Kind::Other
    }
}

/// A column as text whatever its type; empty for NULL and 0.
fn cell(row: &Row, i: usize) -> rusqlite::Result<String> {
    Ok(match row.get_ref(i)? {
        ValueRef::Text(t) | ValueRef::Blob(t) => String::from_utf8_lossy(t).trim().to_string(),
        ValueRef::Integer(n) if n != 0 => n.to_string(),
        _ => String::new(),
    })
}

/// OpenLP 2 and 3: `songs` (id, title, lyrics, verse_order, copyright, ccli_number) and the
/// writers through `authors_songs` (song_id, author_id) to `authors` (id, display_name).
fn openlp(conn: &Connection) -> Result<Vec<Song>> {
    let mut authors = conn.prepare(
        "SELECT a.display_name FROM authors_songs s JOIN authors a ON a.id = s.author_id \
         WHERE s.song_id = ?1 ORDER BY s.rowid",
    )?;
    let mut stmt = conn.prepare("SELECT id, title, lyrics, verse_order, copyright, ccli_number FROM songs ORDER BY id")?;
    let rows =
        stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, cell(r, 1)?, cell(r, 2)?, cell(r, 3)?, cell(r, 4)?, cell(r, 5)?)))?;
    let mut songs = Vec::new();
    for row in rows {
        let (id, title, xml, order, copyright, ccli) = row?;
        // A writer of both words and music is listed twice.
        let mut names: Vec<String> = Vec::new();
        for name in authors.query_map([id], |r| cell(r, 0))? {
            let name = name?;
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
        let arrangement = order.split_whitespace().filter_map(order_token).collect::<Vec<_>>().join(" ");
        let (author, lyrics) = (names.join(", "), openlp_lyrics(&xml));
        songs.push(Song { title, author, copyright, ccli, arrangement, lyrics, ..Song::default() });
    }
    Ok(songs)
}

/// OpenLP's lyrics XML: a `<verse type="v" label="1">` per section, its text in CDATA, with
/// `[---]` between slides. Lyrics that aren't XML (OpenLP 1) are read like a text file.
fn openlp_lyrics(xml: &str) -> String {
    if !xml.starts_with('<') {
        return lyrics(xml.lines());
    }
    let mut reader = Reader::from_str(xml);
    let (mut lines, mut label, mut text) = (Vec::new(), None::<String>, String::new());
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(e) if e.local_name().as_ref() == "verse" => {
                let letter = attr(&e, "type").chars().next().map_or('o', |c| c.to_ascii_lowercase());
                label = Some(long_label(&format!("{letter}{}", attr(&e, "label"))));
                text.clear();
            }
            Event::Text(t) if label.is_some() => text += &t.into_inner(),
            Event::CData(t) if label.is_some() => text += &t.into_inner(),
            Event::GeneralRef(r) if label.is_some() => text += &reference(&r),
            Event::End(e) if e.local_name().as_ref() == "verse" => {
                let label = label.take().unwrap_or_default();
                // Unlabelled text only stays apart from the section above it at the very top.
                let label = if label.is_empty() && !lines.is_empty() { "Other".into() } else { label };
                if !label.is_empty() {
                    lines.push(format!("[{label}]"));
                }
                for slide in text.replace("[--}{--]", "[---]").split("[---]") {
                    lines.extend(slide_lines(&openlp_text(slide)));
                    lines.push(String::new());
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    tidy(lines)
}

/// OpenLP slide text: `{br}` breaks the line; formatting tags (`{r}`…`{/r}`) and other bracketed
/// text go; `[G]` chords stay. A line left with one chord alone would read as a section, so it goes.
fn openlp_text(text: &str) -> String {
    let (mut out, mut close, mut bracket) = (String::new(), None, String::new());
    for c in text.replace("{br}", "\n").chars() {
        match (close, c) {
            // A bracket left open ends with its line.
            (_, '\n') => {
                close = None;
                out.push('\n');
            }
            (None, '{') => close = Some('}'),
            (None, '[') => {
                close = Some(']');
                bracket.clear();
            }
            (None, c) => out.push(c),
            (Some(']'), ']') if crate::chords::is_chord(&bracket) => {
                close = None;
                out += &format!("[{bracket}]");
            }
            (Some(end), c) if c == end => close = None,
            (Some(_), c) => bracket.push(c),
        }
    }
    let lone_chord = |l: &&str| crate::chords::strip(l).trim().is_empty() && !crate::chords::is_chord_line(l);
    out.split('\n').filter(|l| !lone_chord(l) || l.trim().is_empty()).collect::<Vec<_>>().join("\n")
}

/// EasyWorship 6 and 7: `song` (rowid, title, author, copyright, and the CCLI number in
/// reference_number or else vendor_id) in Songs.db and `word` (song_id, words in RTF) in
/// SongWords.db. Headings in the words ("Verse 1", "Chorus") start sections, as in a text file,
/// and so do the labels the RTF marks (`rtf::text`).
fn easyworship(songs: &Connection, words: &Connection) -> Result<Vec<Song>> {
    let mut by_song: HashMap<i64, String> = HashMap::new();
    let mut stmt = words.prepare("SELECT song_id, words FROM word ORDER BY rowid")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, cell(r, 1)?)))? {
        let (id, text) = row?;
        by_song.entry(id).or_insert(text);
    }
    // The song number's column differs between versions and libraries, so a missing one reads as empty.
    let column = |name: &'static str| if songs.prepare(&format!("SELECT {name} FROM song")).is_ok() { name } else { "''" };
    let (number, vendor) = (column("reference_number"), column("vendor_id"));
    let mut stmt =
        songs.prepare(&format!("SELECT rowid, title, author, copyright, {number}, {vendor} FROM song ORDER BY rowid"))?;
    let rows =
        stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, cell(r, 1)?, cell(r, 2)?, cell(r, 3)?, cell(r, 4)?, cell(r, 5)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (id, title, author, copyright, number, vendor) = row?;
        // reference_number also holds other notes ("Hymnal 12"), and vendor_id says 1 in songs with no CCLI number.
        let is_number = |s: &String| s.bytes().all(|b| b.is_ascii_digit()) && !matches!(s.as_str(), "" | "0" | "1");
        let ccli = [number, vendor].into_iter().find(is_number).unwrap_or_default();
        let text = by_song.get(&id).map_or("", String::as_str);
        let text = if text.starts_with("{\\rtf") { rtf::text(text) } else { text.to_string() };
        out.push(Song { title, author, copyright, ccli, lyrics: lyrics(text.lines()), ..Song::default() });
    }
    Ok(out)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::songimport::temp_dir;

    /// Songs.db, and SongWords.db if `words`, with two songs, in `dir`.
    pub(in crate::songimport) fn easyworship(dir: &Path, words: bool) -> Result<()> {
        for name in ["Songs.db", "SongWords.db"] {
            _ = std::fs::remove_file(dir.join(name));
        }
        Connection::open(dir.join("Songs.db"))?.execute_batch(
            "CREATE TABLE song (rowid INTEGER PRIMARY KEY, song_uid TEXT, title TEXT, author TEXT, copyright TEXT, vendor_id INTEGER);
             INSERT INTO song VALUES (1, 'x', 'Amazing Grace', 'John Newton', 'Public Domain', 22025);
             INSERT INTO song VALUES (2, 'y', 'Plain', NULL, NULL, 0);
             INSERT INTO song VALUES (3, 'z', 'No words', NULL, NULL, NULL);",
        )?;
        if words {
            let rtf = "{\\rtf1\\ansi\\deff0\\sdeasyworship2\r\n{\\fonttbl{\\f0 Tahoma;}}\r\n{\\colortbl ;}\r\n\
                       {\\pard\\sdlistlevel0\\qc\\qdef\\sdewparatemplatestyle101{\\*\\sdfsreal 42.5}{\\*\\sdfsdef 42.5}\\sdfsauto Verse 1\\par}\r\n\
                       {\\pard\\qc\\sdfsauto Amazing grace\\par}\r\n{\\pard\\qc\\sdfsauto how sweet\\par}\r\n{\\pard\\qc\\sdfsauto\\par}\r\n\
                       {\\pard\\qc\\sdfsauto Chorus\\par}\r\n{\\pard\\qc\\sdfsauto My chains are gone\\par}\r\n\
                       {\\pard\\qc\\sdfsauto I\\'92ve been set free \\u8212?\\par}\r\n}";
            let conn = Connection::open(dir.join("SongWords.db"))?;
            conn.execute_batch("CREATE TABLE word (rowid INTEGER PRIMARY KEY, song_id INTEGER, words TEXT);")?;
            conn.execute("INSERT INTO word (song_id, words) VALUES (1, ?1), (2, 'Line one\nLine two'), (1, 'later copy')", [rtf])?;
        }
        Ok(())
    }

    #[test]
    fn easyworship_songs() -> Result<()> {
        let dir = temp_dir("easyworship")?;
        easyworship(&dir, true)?;
        let songs = read_database(&dir.join("Songs.db")).unwrap()?;
        assert_eq!(songs.len(), 2, "the song with no words is left out");
        assert_eq!((songs[0].title.as_str(), songs[0].author.as_str()), ("Amazing Grace", "John Newton"));
        assert_eq!((songs[0].copyright.as_str(), songs[0].ccli.as_str()), ("Public Domain", "22025"));
        assert_eq!(songs[0].lyrics, "[Verse 1]\nAmazing grace\nhow sweet\n\n[Chorus]\nMy chains are gone\nI’ve been set free —");
        assert_eq!((songs[1].author.as_str(), songs[1].ccli.as_str(), songs[1].lyrics.as_str()), ("", "", "Line one\nLine two"));
        let err = read_database(&dir.join("SongWords.db")).unwrap().unwrap_err();
        assert!(err.to_string().contains("pick Songs.db"), "{err}");
        assert!(read_database(&dir.join("missing.db")).is_none());
        Ok(())
    }

    #[test]
    fn easyworship_song_numbers() -> Result<()> {
        let words = Connection::open_in_memory()?;
        words.execute_batch("CREATE TABLE word (song_id, words); INSERT INTO word VALUES (1, 'la'), (2, 'la'), (3, 'la'), (4, 'la');")?;
        let numbers = |columns: &str, values: [&str; 4]| -> Result<Vec<String>> {
            let songs = Connection::open_in_memory()?;
            songs.execute_batch(&format!("CREATE TABLE song (rowid INTEGER PRIMARY KEY, title, author, copyright{columns});"))?;
            for value in values {
                songs.execute_batch(&format!("INSERT INTO song VALUES (NULL, 'Song', '', ''{value});"))?;
            }
            Ok(super::easyworship(&songs, &words)?.into_iter().map(|s| s.ccli).collect())
        };
        let both = [", '22025', 1", ", '', 4639462", ", 'Hymnal 12', 1", ", ' ', 0"];
        assert_eq!(numbers(", reference_number, vendor_id", both)?, ["22025", "4639462", "", ""]);
        assert_eq!(numbers(", vendor_id", [", 22025", ", 1", ", 0", ", NULL"])?, ["22025", "", "", ""]);
        assert_eq!(numbers(", reference_number", [", 22025", ", ''", ", '0'", ", NULL"])?, ["22025", "", "", ""]);
        assert_eq!(numbers("", [""; 4])?, [""; 4]);
        Ok(())
    }

    #[test]
    fn openlp_songs() -> Result<()> {
        let dir = temp_dir("openlp")?;
        let xml = "<?xml version='1.0' encoding='UTF-8'?>\n<song version=\"1.0\"><lyrics>\
                   <verse type=\"v\" label=\"1\"><![CDATA[Amazing {r}grace{/r} how sweet\nthe sound[---]That saved a [G]wretch{br}like [x]me{br}[D]{br}[G] [C]]]></verse>\
                   <verse type=\"c\" label=\"1\"><![CDATA[My chains are gone]]></verse>\
                   <verse type=\"b\" label=\"1\">Bridge &amp; more</verse><verse type=\"o\" label=\"\"><![CDATA[odd]]></verse></lyrics></song>";
        let conn = Connection::open(dir.join("songs.sqlite"))?;
        conn.execute_batch(
            "CREATE TABLE songs (id INTEGER PRIMARY KEY, title TEXT, lyrics TEXT, verse_order TEXT, copyright TEXT, ccli_number TEXT);
             CREATE TABLE authors (id INTEGER PRIMARY KEY, display_name TEXT);
             CREATE TABLE authors_songs (author_id INTEGER, song_id INTEGER, author_type TEXT);
             INSERT INTO authors VALUES (1, 'John Newton'), (2, 'Edwin Excell');
             INSERT INTO authors_songs VALUES (1, 1, 'words'), (2, 1, 'music'), (1, 1, 'music');
             INSERT INTO songs VALUES (2, 'Old', 'Verse 1\nold line', '', NULL, NULL);
             INSERT INTO songs VALUES (3, 'Empty', '', '', NULL, NULL);",
        )?;
        conn.execute("INSERT INTO songs VALUES (1, 'Amazing Grace', ?1, 'v1 c1 v1 c1 b1', 'Public Domain', '22025')", [xml])?;
        drop(conn);
        let songs = read_database(&dir.join("songs.sqlite")).unwrap()?;
        assert_eq!(songs.len(), 2);
        let s = &songs[0];
        assert_eq!((s.title.as_str(), s.author.as_str()), ("Amazing Grace", "John Newton, Edwin Excell"));
        assert_eq!((s.copyright.as_str(), s.ccli.as_str(), s.arrangement.as_str()), ("Public Domain", "22025", "V1 C1 V1 C1 B1"));
        assert_eq!(
            s.lyrics,
            "[Verse 1]\nAmazing grace how sweet\nthe sound\n\nThat saved a [G]wretch\nlike me\n[G] [C]\n\n[Chorus 1]\nMy chains are gone\n\n\
             [Bridge 1]\nBridge & more\n\n[Other]\nodd"
        );
        let order: Vec<String> = crate::song::parse_slides(&s.lyrics, &s.arrangement, 0).into_iter().map(|s| s.label).collect();
        assert_eq!(order, ["Verse 1", "Verse 1", "Chorus 1", "Verse 1", "Verse 1", "Chorus 1", "Bridge 1"]);
        assert_eq!(songs[1].lyrics, "[Verse 1]\nold line");
        // Any other SQLite file is refused.
        Connection::open(dir.join("other.db"))?.execute_batch("CREATE TABLE t (x);")?;
        assert!(read_database(&dir.join("other.db")).unwrap().is_err());
        Ok(())
    }
}
