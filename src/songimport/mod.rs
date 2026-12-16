//! Songs from other presentation apps: OpenLP and EasyWorship databases, ProPresenter 6 and 7,
//! FreeShow, VideoPsalm songbooks, PowerPoint and Word. Each importer writes the app's lyrics format with `songfile`'s
//! helpers. `songfile::parse` sends files here first; `songfile::read_all` folders and databases.
mod databases;
mod freeshow;
mod office;
mod propresenter;
mod rtf;
mod videopsalm;

use crate::db::Song;
use crate::songfile::Refused;
use anyhow::{Context, Result, anyhow, bail};
use quick_xml::XmlVersion;
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesRef, BytesStart};
use std::path::{Path, PathBuf};

pub use databases::read_database;

/// Word and PowerPoint files may hold pictures, and a zipped songbook other media.
const MAX_LARGE: u64 = 64 << 20;
/// A songbook holds only text: thousands of songs are a few megabytes.
const MAX_SONGBOOK: u64 = 16 << 20;

/// Text of notes, in bytes: a sermon is 30 thousand, and a book would hold up the editor.
const MAX_NOTES: usize = 200_000;

/// What a folder import picks up besides song databases and files with no extension (OpenSong).
const EXTENSIONS: [&str; 14] =
    ["txt", "usr", "xml", "cho", "chordpro", "chopro", "onsong", "pro", "pro6", "show", "json", "vpc", "pptx", "docx"];

/// Reads a VideoPsalm songbook, a file of many songs; None if it isn't one.
pub fn songbook(name: &str, bytes: &[u8]) -> Option<Result<Vec<Song>>> {
    let songs = match extension(name).as_str() {
        "json" => Ok(videopsalm::songs(bytes)?),
        "vpc" => videopsalm::unzip(bytes, MAX_SONGBOOK).and_then(|t| videopsalm::songs(&t).context("not a songbook")),
        _ => return None,
    };
    Some(songs.and_then(|songs| if songs.is_empty() { bail!(Refused(tk!("no lyrics found"))) } else { Ok(songs) }))
}

/// Reads another app's song file: PowerPoint or Word (zip), ProPresenter 7 (`.pro`, binary;
/// a text `.pro` is ChordPro), ProPresenter 6 or FreeShow. None for the formats `songfile` reads.
pub fn parse(name: &str, bytes: &[u8]) -> Option<Result<Song>> {
    let ext = extension(name);
    let head = bytes.trim_ascii_start();
    let pro6 = head.starts_with(b"<") && contains(&head[..head.len().min(4096)], b"<RVPresentationDocument");
    let song = if bytes.starts_with(b"PK\x03\x04") {
        office::parse(name, bytes)
    } else if ext == "pro" {
        match propresenter::pro7(bytes) {
            Err(_) if !bytes.contains(&0) => return None,
            song => song,
        }
    } else if ext == "pro6" || pro6 {
        propresenter::pro6(bytes)
    } else if let Some(show) = freeshow::show(head) {
        freeshow::song(&show)
    } else if matches!(ext.as_str(), "show" | "json") {
        Err(anyhow!("not a FreeShow show or a VideoPsalm songbook"))
    } else {
        return None;
    };
    Some(song.and_then(|song| finish(name, song)))
}

/// The files to import for picked or dropped paths: each file, and the song files and song
/// databases directly inside each folder, in name order.
pub fn expand(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for path in paths {
        let Ok(dir) = std::fs::read_dir(path) else {
            out.push(path.clone());
            continue;
        };
        let mut found: Vec<PathBuf> = dir.flatten().map(|e| e.path()).filter(|p| wanted(p)).collect();
        found.sort();
        out.extend(found);
    }
    out
}

/// A song file by its extension, never opened; any other file may be a song database under any
/// name, which is sniffed once per run while its size and date stay (the inbox asks every two
/// minutes, and a read can make a sync app download a file it keeps only in the cloud).
fn wanted(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
    let Ok(meta) = std::fs::metadata(path) else { return false };
    if name.starts_with('.') || !meta.is_file() {
        return false;
    }
    let ext = extension(&name);
    EXTENSIONS.contains(&ext.as_str()) || databases::kind_of_file(path, &meta).map_or(ext.is_empty(), databases::Kind::has_songs)
}

/// A dropped path for the song import that isn't text: a folder, an SQLite file (a song database,
/// or one whose problem the import explains) or a ProPresenter 7, PowerPoint, Word or zipped VideoPsalm file.
pub fn takes(path: &Path) -> bool {
    let ext = extension(&path.to_string_lossy());
    matches!(ext.as_str(), "pro" | "pptx" | "docx" | "vpc") || path.is_dir() || databases::kind(path).is_some()
}

/// A Word document or a PowerPoint presentation, which may be a song or a sermon's notes.
pub fn is_office(path: &Path) -> bool {
    matches!(extension(&path.to_string_lossy()).as_str(), "pptx" | "docx") && path.is_file()
}

pub fn is_presentation(path: &Path) -> bool {
    extension(&path.to_string_lossy()) == "pptx"
}

/// The words of a Word or PowerPoint file (`office::text`), as notes to edit.
pub fn notes(path: &Path) -> Result<String> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).context(Refused(tk!("can't be opened")))?;
    file.take(MAX_LARGE + 1).read_to_end(&mut bytes).context(Refused(tk!("can't be opened")))?;
    if bytes.len() as u64 > MAX_LARGE {
        bail!(Refused(tk!("too big for notes")));
    }
    let text = office::text(&bytes)?;
    match text.trim().len() {
        0 => bail!(Refused(tk!("no words found"))),
        1..=MAX_NOTES => Ok(text),
        _ => bail!(Refused(tk!("too big for notes"))),
    }
}

/// The most a file of this name may hold, when that is more than other song files.
pub fn max_size(name: &str) -> Option<u64> {
    match extension(name).as_str() {
        "pptx" | "docx" | "vpc" => Some(MAX_LARGE),
        "json" => Some(MAX_SONGBOOK),
        _ => None,
    }
}

fn extension(name: &str) -> String {
    Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// The file name's stem as the title when the file has none; no lyrics is an error.
fn finish(name: &str, mut song: Song) -> Result<Song> {
    if song.title.trim().is_empty() {
        song.title = Path::new(name).file_stem().map(|s| s.to_string_lossy().trim().to_string()).unwrap_or_default();
    }
    if song.lyrics.trim().is_empty() {
        bail!(Refused(tk!("no lyrics found")));
    }
    Ok(song)
}

/// One slide's lines: trimmed, blank ones dropped so the slide stays one slide.
fn slide_lines(text: &str) -> impl Iterator<Item = String> + '_ {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from)
}

/// A section label as an arrangement token: "Verse 1" -> "Verse1", which matches it exactly.
fn token(label: &str) -> String {
    label.chars().filter(|c| !c.is_whitespace() && *c != ',').collect()
}

/// An attribute's value by its full name (`r:id` in PowerPoint); empty if missing.
fn attr(e: &BytesStart, key: &str) -> String {
    let a = e.attributes().flatten().find(|a| a.key.as_ref() == key);
    a.and_then(|a| Some(a.normalized_value(XmlVersion::Implicit1_0).ok()?.trim().to_string())).unwrap_or_default()
}

/// The text of an `&amp;` or `&#233;` reference.
fn reference(r: &BytesRef) -> String {
    match r.resolve_char_ref() {
        Ok(Some(c)) => c.to_string(),
        _ => resolve_predefined_entity(r).unwrap_or(" ").to_string(),
    }
}

/// A fresh empty folder in the system temp folder, deleted when dropped.
#[cfg(test)]
fn temp_dir(tag: &str) -> Result<crate::package::TempDir> {
    crate::package::TempDir::new(tag)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn folders_pick_song_files_and_song_databases() -> Result<()> {
        let dir = temp_dir("expand")?;
        for name in ["b.txt", "a.pro6", "OpenSong Song", ".hidden.txt", "photo.jpg"] {
            std::fs::write(dir.join(name), "Title\n\nline")?;
        }
        std::fs::create_dir(dir.join("sub.txt"))?;
        databases::tests::easyworship(&dir, true)?;
        Connection::open(dir.join("other.db"))?.execute_batch("CREATE TABLE t (x);")?;
        let found: Vec<String> =
            expand(&[dir.to_path_buf()]).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(found, ["OpenSong Song", "Songs.db", "a.pro6", "b.txt"]);
        // A file is taken as it is.
        assert_eq!(expand(&[dir.join("photo.jpg")]), [dir.join("photo.jpg")]);
        // Dropped: folders and databases go to the import; text files are told apart by the drop's own check.
        assert!(takes(&dir) && takes(&dir.join("Songs.db")) && takes(&dir.join("SongWords.db")));
        assert!(!takes(&dir.join("photo.jpg")) && !takes(&dir.join("b.txt")));
        Ok(())
    }

    #[test]
    fn a_file_is_sniffed_once_while_its_size_and_date_stay() -> Result<()> {
        let dir = temp_dir("sniff")?;
        let db = dir.join("library.bak");
        databases::tests::easyworship(&dir, true)?;
        std::fs::rename(dir.join("Songs.db"), &db)?;
        assert!(wanted(&db), "a song database under any name");
        // The same size and date but other bytes: still the answer remembered, so the file wasn't opened.
        let (len, modified) = (std::fs::metadata(&db)?.len(), std::fs::metadata(&db)?.modified()?);
        std::fs::write(&db, vec![b'x'; len as usize])?;
        std::fs::File::options().write(true).open(&db)?.set_modified(modified)?;
        assert!(wanted(&db));
        // A new date: sniffed again.
        std::fs::File::options().write(true).open(&db)?.set_modified(modified + std::time::Duration::from_secs(1))?;
        assert!(!wanted(&db));
        // Song files go by their extension.
        std::fs::write(dir.join("song.txt"), "Title\n\nline")?;
        assert!(wanted(&dir.join("song.txt")) && !wanted(&dir.join("missing.txt")));
        Ok(())
    }

    #[test]
    fn read_all_takes_databases_and_names_their_problem() -> Result<()> {
        let dir = temp_dir("read-all")?;
        databases::tests::easyworship(&dir, false)?;
        std::fs::write(dir.join("song.txt"), "Title\n\nline")?;
        let (songs, failed) = crate::songfile::read_all(&[dir.to_path_buf()]);
        assert_eq!(songs.len(), 1);
        assert_eq!(failed.len(), 1);
        assert!(failed[0].starts_with("Songs.db (") && failed[0].contains("SongWords.db"), "{failed:?}");
        databases::tests::easyworship(&dir, true)?;
        let (songs, failed) = crate::songfile::read_all(&[dir.join("Songs.db")]);
        assert_eq!((songs.len(), failed.len()), (2, 0));
        Ok(())
    }

    #[test]
    fn text_pro_files_stay_chordpro() {
        let s = crate::songfile::parse("grace.pro", b"{title: Grace}\n[G]Amazing grace\n").unwrap();
        assert_eq!((s.title.as_str(), s.lyrics.as_str()), ("Grace", "[Verse 1]\n[G]Amazing grace"));
        assert!(crate::songfile::parse("x.pro", b"\x0a\x00\xff").is_err());
        assert!(crate::songfile::parse("x.show", b"not json").is_err());
    }

    #[test]
    fn notes_of_untrusted_files_are_refused_with_a_reason() -> Result<()> {
        let dir = temp_dir("notes")?;
        let document = |name: &str, text: &str| -> Result<PathBuf> {
            let src = dir.join(format!("{name}-src"));
            std::fs::create_dir_all(src.join("word"))?;
            std::fs::write(src.join("word/document.xml"), format!("<w:document><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:document>"))?;
            let file = dir.join(format!("{name}.docx"));
            crate::backup::zip_dir(&src, false, &file)?;
            Ok(file)
        };
        let good = document("good", "Grace and peace")?;
        assert!(is_office(&good) && !is_presentation(&good) && !is_office(&dir));
        assert_eq!(notes(&good)?.trim(), "Grace and peace");
        let why = |path: &Path| notes(path).unwrap_err().downcast_ref::<Refused>().map(|refused| refused.0);
        assert_eq!(why(&document("empty", " ")?), Some("no words found"));
        assert_eq!(why(&document("book", &"word ".repeat(MAX_NOTES / 5 + 1))?), Some("too big for notes"));
        assert_eq!(why(&dir.join("gone.docx")), Some("can't be opened"));
        std::fs::write(dir.join("broken.docx"), b"PK\x03\x04 not a zip")?;
        assert_eq!(why(&dir.join("broken.docx")), None);
        std::fs::File::create(dir.join("huge.docx"))?.set_len(MAX_LARGE + 1)?;
        assert_eq!(why(&dir.join("huge.docx")), Some("too big for notes"));
        Ok(())
    }
}
