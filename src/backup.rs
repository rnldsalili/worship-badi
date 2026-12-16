//! The whole library (database and media folder) to one .zip and back. A restore is unpacked and
//! checked next to the library, then swapped in at the next start before the database opens, so
//! no file is ever replaced under an open connection. `zip_to` and `unzip` here make and read
//! every zip the app handles (backups, service packages, Word and PowerPoint files) with the same
//! code on every OS, and read zips made by macOS's `ditto` (earlier versions used it).
use crate::db::{Db, SCHEMA_VERSION};
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{BufReader, BufWriter, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// The database's name inside a backup, and the folder holding it and `media/`.
const DB_NAME: &str = "library.db";
const TOP: &str = "Worship Badi backup";
/// In the library folder: a checked restore, waiting for the next start.
const STAGED: &str = "restore-staged";
/// In the library folder: a backup being unpacked and checked, numbered ("restore-unpacked 2") beside another.
const UNPACKED: &str = "restore-unpacked";
/// Most a backup may unpack to, and most entries: far beyond a church's media bin, short of
/// what a forged zip could claim.
const MAX_BACKUP_BYTES: u64 = 1 << 40;
const MAX_BACKUP_ENTRIES: usize = 200_000;

/// In the library folder: the copies `before_update` makes, and automatic backups until the user chooses a folder.
const OWN_FOLDER: &str = "backups";
/// The copies made before an update are "Worship Badi before update 2026-12-16 0930.zip" (`AUTO_STAMP`); the
/// newest `KEEP_UPDATES` stay.
const UPDATE_PREFIX: &str = "Worship Badi before update ";
const KEEP_UPDATES: usize = 3;

/// The folder in the temporary folder that holds a `Snapshot`'s database: this, the process id, a count.
const SNAPSHOT_PREFIX: &str = "worship-badi-backup-";

/// "Worship Badi backup 2026-12-12.zip", dated today.
pub fn default_name() -> String {
    format!("Worship Badi backup {}.zip", today())
}

/// The local date, "2026-12-12".
pub fn today() -> String {
    local_time("%Y-%m-%d")
}

/// The local date and time through SQLite's strftime, which knows the time zone.
pub(crate) fn local_time(format: &str) -> String {
    local_time_at(format, "+0 days")
}

/// `local_time`, shifted by an SQLite date modifier such as "-1 day".
fn local_time_at(format: &str, shift: &str) -> String {
    Connection::open_in_memory()
        .and_then(|c| c.query_row("SELECT strftime(?1, 'now', 'localtime', ?2)", [format, shift], |r| r.get(0)))
        .unwrap_or_default()
}

/// Automatic backups are "Worship Badi backup 2026-12-12 0930.zip": this, a local date and time
/// (`AUTO_STAMP`), ".zip". Pruning only ever deletes files named exactly like that.
const AUTO_PREFIX: &str = "Worship Badi backup ";
const AUTO_STAMP: &str = "%Y-%m-%d %H%M";

/// "2026-12-12 0930" from an automatic backup's file name; None for any other file, including a
/// backup made with Back Up… ("Worship Badi backup 2026-12-12.zip").
fn auto_stamp(name: &str) -> Option<&str> {
    stamp(AUTO_PREFIX, name)
}

/// The date and time in the file name `prefix` + `AUTO_STAMP` + ".zip"; None for any other name.
fn stamp<'a>(prefix: &str, name: &'a str) -> Option<&'a str> {
    let stamp = name.strip_prefix(prefix)?.strip_suffix(".zip")?;
    let pattern = b"0000-00-00 0000";
    let fits = stamp.len() == pattern.len()
        && stamp.bytes().zip(pattern).all(|(c, &p)| if p == b'0' { c.is_ascii_digit() } else { c == p });
    fits.then_some(stamp)
}

/// Whether an automatic backup is due: none of `names` is one made after `since`, the stamp of
/// 24 hours ago, and by `now`: one from a day when the clock was ahead would stop backups until that date.
/// Stamps sort as text.
fn auto_due(names: &[String], since: &str, now: &str) -> bool {
    !names.iter().filter_map(|n| auto_stamp(n)).any(|stamp| stamp > since && stamp <= now)
}

/// The zips named with `prefix` and a stamp among `names` beyond the newest `keep` (at least one), oldest first.
/// Those stamped later than `now`, when the clock was ahead, are left out: counted as the newest they would push out
/// the real ones.
fn old_zips<'a>(names: &'a [String], prefix: &str, keep: usize, now: &str) -> Vec<&'a str> {
    let mut zips: Vec<&str> =
        names.iter().map(String::as_str).filter(|n| stamp(prefix, n).is_some_and(|s| s <= now)).collect();
    zips.sort_unstable();
    zips.truncate(zips.len().saturating_sub(keep.max(1)));
    zips
}

/// Deletes `dir`'s `old_zips`, but never `written`, the one just made: after the clock was set back it sorts among
/// the oldest.
fn prune_zips(dir: &Path, prefix: &str, keep: usize, written: &Path) {
    let names = match file_names(dir) {
        Ok(names) => names,
        Err(e) => return log::warn!("backup: {e:#}, so no old backup was deleted"),
    };
    for path in old_zips(&names, prefix, keep, &local_time(AUTO_STAMP)).into_iter().map(|name| dir.join(name)).filter(|path| path != written) {
        if let Err(e) = std::fs::remove_file(&path) {
            log::warn!("backup: can't delete the old backup {}: {e}", path.display());
        }
    }
}

/// Deletes the half-written automatic backups and copies before an update (`partial_name`) that a killed run left
/// in `dir`, and its `Snapshot`s in the temporary folder, once older than `MIRROR_GRACE`: a newer one may still be
/// being written, by another computer too.
fn clear_partials(dir: &Path) {
    let temp = std::env::temp_dir();
    for name in file_names(&temp).unwrap_or_default().into_iter().filter(|n| n.starts_with(SNAPSHOT_PREFIX)) {
        let path = temp.join(name);
        if past_grace(std::fs::metadata(&path)) {
            _ = std::fs::remove_dir_all(path);
        }
    }
    for name in file_names(dir).unwrap_or_default() {
        let Some(zip) = name.strip_suffix(".partial") else { continue };
        // Before the process id was in the name, ".zip.partial".
        let zip = zip.rsplit_once('.').filter(|(_, pid)| pid.parse::<u32>().is_ok()).map_or(zip, |(zip, _)| zip);
        let path = dir.join(&name);
        if (stamp(AUTO_PREFIX, zip).is_some() || stamp(UPDATE_PREFIX, zip).is_some())
            && past_grace(std::fs::metadata(&path))
            && let Err(e) = std::fs::remove_file(&path)
        {
            log::warn!("backup: can't delete the half-written {}: {e}", path.display());
        }
    }
}

/// Whether the file with this metadata was last written longer than `MIRROR_GRACE` ago; false if that can't be read.
fn past_grace(meta: std::io::Result<std::fs::Metadata>) -> bool {
    meta.and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|age| age >= MIRROR_GRACE))
}

/// The names in `dir`; an error if any can't be read (a share or a drive failing mid-listing), as a
/// partial listing would make pruning delete what a backup not listed still needs.
fn file_names(dir: &Path) -> Result<Vec<String>> {
    let entries = std::fs::read_dir(dir).and_then(|e| e.collect::<std::io::Result<Vec<_>>>());
    let entries = entries.with_context(|| format!("can't open the backup folder {}", dir.display()))?;
    Ok(entries.into_iter().filter_map(|e| e.file_name().into_string().ok()).collect())
}

/// Whether the folder `dir` has no automatic backup from the last 24 hours. An error if the
/// folder can't be read, e.g. a disconnected drive.
pub fn auto_backup_due(dir: &Path) -> Result<bool> {
    Ok(auto_due(&file_names(dir)?, &local_time_at(AUTO_STAMP, "-1 day"), &local_time(AUTO_STAMP)))
}

/// The app's own backup folder, `backups/` beside the library file `library`: always there to write to, and no
/// permission to ask for.
pub fn own_folder(library: &Path) -> PathBuf {
    library.with_file_name(OWN_FOLDER)
}

/// `own_folder` when it holds a backup, for the window that says the library can't be opened.
pub fn own_backups(library: &Path) -> Option<PathBuf> {
    let dir = own_folder(library);
    file_names(&dir).is_ok_and(|names| names.iter().any(|n| n.ends_with(".zip"))).then_some(dir)
}

/// Makes `own_folder`. Only this one is ever made: a folder the user chose may be on an unplugged drive.
pub fn make_own_folder(library: &Path) -> Result<PathBuf> {
    let dir = own_folder(library);
    match std::fs::create_dir(&dir) {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => Err(e).with_context(|| format!("can't create {}", dir.display())),
        _ => Ok(dir),
    }
}

/// The schema version of the library file `library`, read without writing to it.
fn version_of(library: &Path) -> Result<i32> {
    let conn = Connection::open_with_flags(library, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    Ok(conn.pragma_query_value(None, "user_version", |r| r.get(0))?)
}

/// Opens the library at startup, after `before_update`. A copy that fails is only logged: the update itself is one
/// transaction, and a service must not wait for a backup. A library just `restored` from a backup is not copied
/// again: a few restores of old backups would push out the copy made before the real update (`KEEP_UPDATES`).
pub fn open_library(library: &Path, restored: bool) -> Result<Db> {
    let copy = if restored { Ok(None) } else { before_update(library) };
    let copy = copy.unwrap_or_else(|e| {
        log::error!("can't copy the library before updating it, so it is updated without: {e:#}");
        None
    });
    let opened = Db::open(library);
    if let (Err(e), Some(copy)) = (&opened, copy)
        && disk_full(e)
    {
        // The copy may hold the very space the update needs, and the library is as it was.
        log::error!("the disk is full, so the library is updated without keeping a copy: {e:#}");
        std::fs::remove_file(copy)?;
        return Db::open(library);
    }
    opened
}

fn disk_full(e: &anyhow::Error) -> bool {
    use rusqlite::{Error::SqliteFailure, ErrorCode};
    matches!(e.downcast_ref(), Some(SqliteFailure(e, _)) if e.code == ErrorCode::DiskFull)
}

/// Before this version changes the schema of the library file `library` (`Db::open` runs the migrations): the
/// database as it is, zipped into `own_folder`, so the app's earlier version can be gone back to. No media, which no
/// migration touches. None when there is nothing to update.
pub(crate) fn before_update(library: &Path) -> Result<Option<PathBuf>> {
    let due = |version| (1..SCHEMA_VERSION).contains(&version);
    if !library.is_file() || !due(version_of(library)?) {
        return Ok(None);
    }
    let dir = make_own_folder(library)?;
    clear_partials(&dir);
    let snapshot = Snapshot::take_file(library, PathBuf::new())?;
    // Another copy of the app may have updated it meanwhile, and keeps the copy from before.
    if !due(version_of(&snapshot.tmp.join(DB_NAME))?) {
        return Ok(None);
    }
    let zip = dir.join(format!("{UPDATE_PREFIX}{}.zip", local_time(AUTO_STAMP)));
    snapshot.write_zip(&zip)?;
    prune_zips(&dir, UPDATE_PREFIX, KEEP_UPDATES, &zip);
    Ok(Some(zip))
}

/// The folder holding the library file (and `media/`, see `Db::open`).
pub fn library_dir(db: &Db) -> PathBuf {
    db.media_dir().parent().map(Path::to_path_buf).unwrap_or_default()
}

/// Extensions of files that are compressed already: stored as they are, which is faster.
/// PCM audio (`wav`, `aif`) is too: deflate saves little on it.
const STORED: &[&str] =
    &["mp4", "m4v", "mov", "m4a", "mp3", "aac", "wav", "aif", "aiff", "jpg", "jpeg", "png", "gif", "heic", "webp", "pdf", "zip"];

/// Bytes moved at a time in and out of zips: `io::copy`'s 8 KiB made a syscall pair per 8 KiB of video.
const BUFFER: usize = 1 << 20;

/// `io::copy` through a buffer of up to `BUFFER`, no bigger than `len` (the expected size) needs.
fn copy(from: &mut impl Read, to: &mut impl Write, len: u64) -> std::io::Result<u64> {
    let mut buf = vec![0; usize::try_from(len).unwrap_or(BUFFER).clamp(8 << 10, BUFFER)];
    let mut total = 0;
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => return Ok(total),
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        to.write_all(&buf[..n])?;
        total += n as u64;
    }
}

/// A zip being written by `zip_to`.
pub(crate) type ZipOut = ZipWriter<BufWriter<File>>;

/// Writes the new zip file `zip` with what `fill` puts in (`add_folder`, `add_file`, `add_dir`),
/// straight from where the files are, never copied to temp first. Names use `/` (UTF-8, flagged
/// when not ASCII); give every folder an entry, so empty ones come back.
// shortcut: entries carry no modification time (1980-01-01; dates need the zip crate's `time`
// feature); add one if people unzip backups by hand and miss the dates.
pub(crate) fn zip_to(zip: &Path, fill: impl FnOnce(&mut ZipOut) -> Result<()>) -> Result<()> {
    let mut writer = ZipWriter::new(BufWriter::with_capacity(BUFFER, File::create(zip)?));
    fill(&mut writer)?;
    let file = writer.finish()?.into_inner().map_err(|e| e.into_error())?;
    // On disk before the caller renames it into place.
    file.sync_all()?;
    Ok(())
}

/// Zips the folder `dir` into the new file `zip`: what is in `dir` at the top or, with
/// `keep_parent`, inside a folder named like `dir`. Tests make zips with it.
#[cfg(test)]
pub(crate) fn zip_dir(dir: &Path, keep_parent: bool, zip: &Path) -> Result<()> {
    zip_to(zip, |writer| {
        let mut prefix = String::new();
        if keep_parent {
            prefix = dir.file_name().context("the folder has no name")?.to_string_lossy().into_owned();
            add_folder(writer, &prefix)?;
            prefix.push('/');
        }
        add_dir(writer, dir, &prefix)
    })
}

/// The entry for the folder `name` (no `/` at the end).
pub(crate) fn add_folder(writer: &mut ZipOut, name: &str) -> Result<()> {
    Ok(writer.add_directory(name, SimpleFileOptions::default())?)
}

/// The open file `file`, read from `path`, as the entry `name`: stored when its extension says it
/// is compressed already (`STORED`), else deflated at level 2: on the benchmark's library.db, zip's default 6
/// took twice as long (219 against 106 ms) for a file 7% smaller (8.44 against 9.11 MB); level 1 was 65 ms
/// but 42% bigger.
pub(crate) fn add_file(writer: &mut ZipOut, mut file: File, path: &Path, name: &str) -> Result<()> {
    if name.contains('\\') {
        bail!("{} has a backslash in its name; rename it and try again", path.display());
    }
    let ext = Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let options = match STORED.contains(&ext.as_str()) {
        true => SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        // zip refuses a level on a stored entry.
        false => SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).compression_level(Some(2)),
    };
    let len = file.metadata()?.len();
    writer.start_file(name, options.large_file(len >= u64::from(u32::MAX)))?;
    copy(&mut file, writer, len).with_context(|| format!("can't read {}", path.display()))?;
    Ok(())
}

/// Everything in the folder `dir`, each name after `prefix`, sorted, every folder with its entry.
pub(crate) fn add_dir(writer: &mut ZipOut, dir: &Path, prefix: &str) -> Result<()> {
    list_dir(dir, prefix, &mut |name, path| match path {
        None => add_folder(writer, &name),
        Some(path) => {
            let file = File::open(path).with_context(|| format!("can't read {}", path.display()))?;
            add_file(writer, file, path, &name)
        }
    })
}

/// Hands `each` everything in the folder `dir` in the order `add_dir` zips it: names after `prefix`,
/// sorted, a folder (no path) before what is in it, a file with its path.
fn list_dir(dir: &Path, prefix: &str, each: &mut impl FnMut(String, Option<&Path>) -> Result<()>) -> Result<()> {
    let mut entries = std::fs::read_dir(dir)
        .with_context(|| format!("can't read {}", dir.display()))?
        .collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_cached_key(|e| e.file_name());
    for entry in entries {
        let (path, name) = (entry.path(), format!("{prefix}{}", entry.file_name().to_string_lossy()));
        if name.contains('\\') {
            bail!("{} has a backslash in its name; rename it and try again", path.display());
        }
        if path.is_dir() {
            each(name.clone(), None)?;
            list_dir(&path, &format!("{name}/"), each)?;
            continue;
        }
        each(name, Some(&path))?;
    }
    Ok(())
}

/// Unpacks the zip file `zip` into the folder `into`, made if missing; the caller deletes `into`
/// on an error. Names are read as UTF-8 first (ditto doesn't flag them), then as the zip
/// standard's CP437; macOS's `__MACOSX/`, `.DS_Store` and `._` files are skipped. The zip may come
/// from anyone: a name that could land outside `into` or a link refuses it, and so do more than
/// `max_entries` entries or `max_bytes` unpacked, declared or actually written.
pub(crate) fn unzip(zip: &Path, into: &Path, max_bytes: u64, max_entries: usize) -> Result<()> {
    let mut archive = ZipArchive::new(BufReader::new(File::open(zip)?))?;
    let paths: Vec<_> = checked(&mut archive, max_bytes, max_entries)?
        .into_iter()
        .map(|entry| entry.map(|(parts, is_dir)| (parts.iter().fold(into.to_path_buf(), |p, part| p.join(part)), is_dir)))
        .collect();
    std::fs::create_dir_all(into).with_context(|| format!("can't create {}", into.display()))?;
    let mut left = max_bytes;
    // The folder made last: folders have their own entries, so a file's is usually that one.
    let mut made = into.to_path_buf();
    for (i, path) in paths.into_iter().enumerate() {
        let Some((path, is_dir)) = path else { continue };
        if is_dir {
            std::fs::create_dir_all(&path).with_context(|| format!("can't create {}", path.display()))?;
            made = path;
            continue;
        }
        if let Some(parent) = path.parent().filter(|p| *p != made) {
            std::fs::create_dir_all(parent).with_context(|| format!("can't create {}", parent.display()))?;
            made = parent.to_path_buf();
        }
        let mut out = File::create(&path).with_context(|| format!("can't write {}", path.display()))?;
        let mut entry = archive.by_index(i)?;
        let size = entry.size();
        // A header can lie about the size: never write past what is left.
        let written = copy(&mut (&mut entry).take(left.saturating_add(1)), &mut out, size)
            .with_context(|| format!("can't write {}", path.display()))?;
        left = left.checked_sub(written).ok_or_else(|| too_big(max_bytes, max_entries))?;
    }
    Ok(())
}

/// A zip entry's folder and file names and whether it is a folder; None for macOS metadata to skip.
pub(crate) type Entry = Option<(Vec<String>, bool)>;

/// Every entry of `archive`, checked as `unzip` describes before anything is read.
pub(crate) fn checked<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    max_bytes: u64,
    max_entries: usize,
) -> Result<Vec<Entry>> {
    if archive.len() > max_entries {
        return Err(too_big(max_bytes, max_entries));
    }
    let mut declared = 0u64;
    let mut entries = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        let entry = archive.by_index_raw(i)?;
        let name = std::str::from_utf8(entry.name_raw()).map_or_else(|_| entry.name().to_owned(), str::to_owned);
        let parts = entry_parts(&name)?;
        if entry.is_symlink() {
            return Err(refused(&name));
        }
        declared = declared.saturating_add(entry.size());
        entries.push(parts.map(|parts| (parts.into_iter().map(str::to_owned).collect(), entry.is_dir())));
    }
    if declared > max_bytes {
        return Err(too_big(max_bytes, max_entries));
    }
    Ok(entries)
}

pub(crate) fn too_big(max_bytes: u64, max_entries: usize) -> anyhow::Error {
    let size = format!("{} GB", max_bytes.div_ceil(1 << 30));
    anyhow::anyhow!(t!("The file unpacks to more than %{size} or holds more than %{count} files, so it wasn't opened.",
        size = size, count = max_entries).into_owned())
}

fn refused(name: &str) -> anyhow::Error {
    anyhow::anyhow!(t!("The file holds %{name}, which is a link or leads outside it, so it wasn't opened.", name = name).into_owned())
}

/// The folder and file names of the zip entry `name`, or None for macOS metadata to skip. An
/// error for a name that is absolute, has a backslash, or a part that is `.`, `..` or, joined to a
/// folder on this OS, replaces it (`replaces_folder`).
fn entry_parts(name: &str) -> Result<Option<Vec<&str>>> {
    let parts: Vec<&str> = name.strip_suffix('/').unwrap_or(name).split('/').collect();
    if name.contains('\\') || parts.iter().any(|&p| p.is_empty() || p == "." || p == ".." || replaces_folder(p)) {
        return Err(refused(name));
    }
    let last = parts[parts.len() - 1];
    let mac = parts[0] == "__MACOSX" || last == ".DS_Store" || last.starts_with("._");
    Ok((!mac).then_some(parts))
}

/// Whether the name part `part` is a drive on Windows ("D:", "D:x"), where joining it to a folder
/// replaces the folder. Elsewhere it is a file name: a Mac's "A/V loop" is "A:V loop" on disk.
fn windows_drive(part: &str) -> bool {
    part.len() >= 2 && part.as_bytes()[0].is_ascii_alphabetic() && part.as_bytes()[1] == b':'
}

/// Whether joining `part` to a folder on this OS replaces the folder: a Windows drive there, and
/// whatever else this OS reads as a path prefix.
fn replaces_folder(part: &str) -> bool {
    let windows = std::path::MAIN_SEPARATOR == '\\';
    (windows && windows_drive(part)) || matches!(Path::new(part).components().next(), Some(std::path::Component::Prefix(_)))
}

/// Where the backup `zip` is written until it is whole.
fn partial_name(zip: &Path) -> PathBuf {
    zip.with_extension(format!("zip.{}.partial", std::process::id()))
}

/// Creates `parent/name`, or `name 2`, `name 3`… if taken.
fn new_dir(parent: &Path, name: &str) -> Result<PathBuf> {
    for n in 1.. {
        let path = parent.join(if n == 1 { name.to_string() } else { format!("{name} {n}") });
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e).with_context(|| format!("can't create {}", path.display())),
        }
    }
    unreachable!()
}

/// In an automatic backup's folder: each media file once, under a name of its own (`is_object`),
/// shared by every automatic backup whose `MEDIA_LIST` names it. Back Up… and automatic backups
/// before it hold their media themselves.
pub const MIRROR: &str = "Worship Badi backup media";
/// In an automatic backup, beside library.db in place of `media/`.
const MEDIA_LIST: &str = "media.json";
/// Most a media list may be: 200,000 files at well under 300 bytes each.
const MAX_MEDIA_LIST: u64 = 64 << 20;
/// A mirrored file no zip in the folder lists is deleted only once this old: a backup still being
/// written may list it, or one a sync app hasn't brought yet from another computer using the folder.
const MIRROR_GRACE: Duration = Duration::from_secs(2 * 24 * 60 * 60);

/// An automatic backup's media folder: what a full backup would hold in `media/`.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct MediaList {
    /// Relative to the media folder with `/`, as zip entries are named; a folder before what is in it.
    folders: Vec<String>,
    files: Vec<Mirrored>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Mirrored {
    path: String,
    /// Bytes copied.
    size: u64,
    /// The file's modification time when listed (ms since 1970): with the path and size, how the
    /// next backup knows it is the same file. None if the system has none.
    modified: Option<u64>,
    /// Its name in `MIRROR`.
    object: String,
    /// The CRC-32 of the bytes copied, as a zip keeps for each file; None in lists made before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    crc: Option<u32>,
}

/// Reads through `R`, keeping the CRC-32 of what passed.
struct Crc<R> {
    from: R,
    hasher: crc32fast::Hasher,
    /// Whether reading failed: a copy's error from its source, not its destination.
    failed: bool,
}

impl<R> Crc<R> {
    fn new(from: R) -> Crc<R> {
        Crc { from, hasher: crc32fast::Hasher::new(), failed: false }
    }
}

impl<R: Read> Read for Crc<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.from.read(buf).inspect_err(|e| self.failed |= e.kind() != ErrorKind::Interrupted)?;
        self.hasher.update(&buf[..n]);
        Ok(n)
    }
}

/// A name `mirror_file` gives: 16 lowercase hex digits, safe on any file system.
fn is_object(name: &str) -> bool {
    name.len() == 16 && name.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// The media list read from `from`, every name it gives a mirrored file checked.
fn read_list(from: impl Read) -> Result<MediaList> {
    let list: MediaList = serde_json::from_reader(BufReader::new(from.take(MAX_MEDIA_LIST))).context("its media list is damaged")?;
    if let Some(bad) = list.files.iter().find(|f| !is_object(&f.object)) {
        return Err(refused(&bad.object));
    }
    Ok(list)
}

/// The media list in the backup `zip`; None for a backup holding its media itself.
fn media_list(zip: &Path) -> Result<Option<MediaList>> {
    let mut archive = ZipArchive::new(BufReader::new(File::open(zip)?))?;
    match archive.by_name(&format!("{TOP}/{MEDIA_LIST}")) {
        Ok(entry) => read_list(entry).map(Some),
        Err(zip::result::ZipError::FileNotFound) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Every zip in `dir` and its media list, whatever its name: an automatic backup the operator renamed
/// to keep it, or a copy (" copy.zip", a sync app's conflict copy), needs its media as much. An
/// error unless the whole folder could be listed. "._" files are left out: the companions macOS
/// writes beside a file on exFAT, FAT and some shares end in ".zip" too, and are no zips.
fn zip_lists(dir: &Path) -> Result<Vec<(PathBuf, Result<Option<MediaList>>)>> {
    let entries = std::fs::read_dir(dir).and_then(|e| e.collect::<std::io::Result<Vec<_>>>());
    let entries = entries.with_context(|| format!("can't open the backup folder {}", dir.display()))?;
    let zip = |e: &std::fs::DirEntry| {
        let path = e.path();
        !e.file_name().to_string_lossy().starts_with("._") && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))
    };
    let zips = entries.into_iter().filter(zip).map(|e| e.path());
    Ok(zips.map(|zip| { let list = media_list(&zip); (zip, list) }).collect())
}

/// Copies the open file `file` (at `path`, `len` bytes when listed) into the folder `mirror` under
/// a new name, written in full and synced before it gets that name. Returns the name, the bytes
/// copied and their CRC-32.
fn mirror_file(file: &mut impl Read, path: &Path, mirror: &Path, len: u64) -> Result<(String, u64, u32)> {
    use std::hash::{BuildHasher, Hasher};
    let (object, partial, mut out) = loop {
        // 64 random bits: two computers sharing the folder never pick the same name.
        let object = format!("{:016x}", std::collections::hash_map::RandomState::new().build_hasher().finish());
        let partial = mirror.join(format!("{object}.partial"));
        if mirror.join(&object).exists() {
            continue;
        }
        match File::create_new(&partial) {
            Ok(out) => break (object, partial, out),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e).with_context(|| format!("can't write {}", partial.display())),
        }
    };
    let mut from = Crc::new(file);
    let copied = copy(&mut from, &mut out, len).and_then(|n| out.sync_all().map(|()| n));
    // Closed before the rename: some SMB servers refuse to rename a file that is open.
    drop(out);
    let copied = copied.and_then(|n| std::fs::rename(&partial, mirror.join(&object)).map(|()| n));
    if copied.is_err() {
        _ = std::fs::remove_file(&partial);
    }
    let size = copied.with_context(|| format!("can't copy {} to {}", path.display(), mirror.display()))?;
    Ok((object, size, from.hasher.finalize()))
}

/// Whether the mirrored file `object` is whole (`len` bytes), then dated now: another computer
/// sharing the folder may not have this backup's zip yet, and prunes what is past its grace period.
fn reuse(object: &Path, len: u64) -> bool {
    let touched = File::options().write(true).open(object).and_then(|f| match f.metadata()?.len() == len {
        true => f.set_modified(std::time::SystemTime::now()).map(|()| true),
        false => Ok(false),
    });
    touched.unwrap_or(false)
}

/// Deletes the files in `dir`'s `MIRROR` that no zip there lists, once they are older than
/// `MIRROR_GRACE`; nothing if the folder can't be listed in full or a zip can't be read, as it may
/// list any. Only ever deletes names `mirror_file` gives. Returns the name of a zip that couldn't
/// be read: the operator should know, as no media file goes until it is fixed or moved away.
fn prune_mirror(dir: &Path) -> Option<String> {
    // Backups of the database alone: no media to delete, so a damaged zip is nobody's business here.
    if !dir.join(MIRROR).is_dir() {
        return None;
    }
    let lists = match zip_lists(dir) {
        Ok(lists) => lists,
        Err(e) => {
            log::warn!("automatic backup: {e:#}, so no media file was deleted");
            return None;
        }
    };
    let mut listed = HashSet::new();
    for (zip, list) in lists {
        match list {
            Ok(list) => listed.extend(list.into_iter().flat_map(|l| l.files).map(|f| f.object)),
            Err(e) => {
                log::warn!("automatic backup: can't read {} ({e:#}), so no media file was deleted", zip.display());
                return Some(zip.file_name().unwrap_or_default().to_string_lossy().into_owned());
            }
        }
    }
    let Ok(entries) = std::fs::read_dir(dir.join(MIRROR)) else { return None };
    // An entry that can't be read is only not deleted; so is one whose age can't be read.
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !past_grace(entry.metadata()) || listed.contains(&name) || !is_object(name.strip_suffix(".partial").unwrap_or(&name)) {
            continue;
        }
        if let Err(e) = std::fs::remove_file(entry.path()) {
            log::warn!("automatic backup: can't delete the media file {name} no backup uses: {e}");
        }
    }    None
}

/// Fills the folder `into` from a media list, the files copied from `mirror`, so that it holds what
/// unzipping a full backup's `media/` would: the same names checked and skipped, the same caps.
/// Returns the files left out because their copy is missing, can't be read, or isn't the bytes
/// listed (never restored wrong): the operator sees them before confirming.
fn restore_media(list: &MediaList, mirror: &Path, into: &Path) -> Result<Vec<String>> {
    let total = list.files.iter().fold(0u64, |n, f| n.saturating_add(f.size));
    if list.folders.len() + list.files.len() > MAX_BACKUP_ENTRIES || total > MAX_BACKUP_BYTES {
        return Err(too_big(MAX_BACKUP_BYTES, MAX_BACKUP_ENTRIES));
    }
    // Every name checked before anything is written.
    let place = |rel: &str| -> Result<Option<PathBuf>> {
        let name = format!("{TOP}/media/{rel}");
        Ok(entry_parts(&name)?.map(|parts| parts[2..].iter().fold(into.to_path_buf(), |p, part| p.join(part))))
    };
    let folders = list.folders.iter().map(|f| place(f)).collect::<Result<Vec<_>>>()?;
    let files = list.files.iter().map(|f| Ok((place(&f.path)?, f))).collect::<Result<Vec<_>>>()?;
    std::fs::create_dir_all(into).with_context(|| format!("can't create {}", into.display()))?;
    for folder in folders.into_iter().flatten() {
        std::fs::create_dir_all(&folder).with_context(|| format!("can't create {}", folder.display()))?;
    }
    let mut lost = vec![];
    for (to, file) in files {
        let Some(to) = to else { continue };
        let Ok(from) = File::open(mirror.join(&file.object)) else {
            lost.push(file.path.clone());
            continue;
        };
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).with_context(|| format!("can't create {}", parent.display()))?;
        }
        let mut out = File::create(&to).with_context(|| format!("can't write {}", to.display()))?;
        let mut from = Crc::new(from.take(file.size.saturating_add(1)));
        let whole = match copy(&mut from, &mut out, file.size) {
            Ok(written) => written == file.size && file.crc.is_none_or(|crc| crc == from.hasher.clone().finalize()),
            Err(_) if from.failed => false,
            // Writing failed (a full disk): the restore as a whole did.
            Err(e) => return Err(e).with_context(|| format!("can't write {}", to.display())),
        };
        if !whole {
            drop(out);
            std::fs::remove_file(&to).with_context(|| format!("can't delete {}", to.display()))?;
            lost.push(file.path.clone());
        }
    }
    Ok(lost)
}

/// A consistent copy of the database in a new temp folder; `write_zip` finishes the backup on any
/// thread. The temp folder goes when this is dropped.
pub struct Snapshot {
    tmp: PathBuf,
    /// The media folder to back up with it; an empty path for the database alone.
    media: PathBuf,
}

impl Snapshot {
    /// Through the app's connection, so on the main thread: a library in memory, which has no file
    /// for `take_file`.
    pub fn take(db: &Db) -> Result<Snapshot> {
        Snapshot::new(db.media_dir(), |into| db.vacuum_into(into))
    }

    /// Through a short-lived read-only connection of its own to the library file `library`, so on
    /// any thread (automatic backups): WAL lets it read beside the app's connection, and it sees
    /// every change committed before it starts.
    /// An empty `media` backs up the database alone.
    pub fn take_file(library: &Path, media: PathBuf) -> Result<Snapshot> {
        let conn = Connection::open_with_flags(library, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .with_context(|| format!("can't open {}", library.display()))?;
        Snapshot::new(media, |into| crate::db::vacuum_into(&conn, into))
    }

    fn new(media: PathBuf, copy: impl FnOnce(&Path) -> Result<()>) -> Result<Snapshot> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let tmp = std::env::temp_dir().join(format!("{SNAPSHOT_PREFIX}{}-{n}", std::process::id()));
        _ = std::fs::remove_dir_all(&tmp);
        let snapshot = Snapshot { tmp, media };
        std::fs::create_dir_all(&snapshot.tmp).context("can't create a temporary folder")?;
        // Never a raw copy: the live database's latest changes may still be in its -wal file.
        copy(&snapshot.tmp.join(DB_NAME))?;
        Ok(snapshot)
    }

    /// Zips the database and the media folder into `zip`, which is only replaced once complete:
    /// all inside `TOP`, as ditto's `--keepParent` made it.
    pub fn write_zip(self, zip: &Path) -> Result<()> {
        self.zip_with(zip, None)
    }

    /// `write_zip`, or with `list` the media list in place of the media folder.
    fn zip_with(&self, zip: &Path, list: Option<&MediaList>) -> Result<()> {
        // Named after this process: two copies of the app may write the same backup in the same minute.
        let partial = partial_name(zip);
        let zipped = zip_to(&partial, |writer| {
            add_folder(writer, TOP)?;
            add_dir(writer, &self.tmp, &format!("{TOP}/"))?;
            if let Some(list) = list {
                let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
                writer.start_file(format!("{TOP}/{MEDIA_LIST}"), options.compression_level(Some(2)))?;
                writer.write_all(&serde_json::to_vec(list)?)?;
            } else if self.media.is_dir() {
                add_folder(writer, &format!("{TOP}/media"))?;
                add_dir(writer, &self.media, &format!("{TOP}/media/"))?;
            }
            Ok(())
        })
        .and_then(|()| std::fs::rename(&partial, zip).map_err(Into::into));
        if zipped.is_err() {
            _ = std::fs::remove_file(&partial);
        }
        zipped.with_context(|| format!("can't write {}", zip.display()))
    }

    /// Writes an automatic backup into the folder `dir`: the database and a list of the media
    /// folder, whose files are copied into `MIRROR` there unless an earlier backup copied them
    /// already. Then deletes its automatic backups beyond the newest `keep`, and the mirrored files
    /// no backup left lists.
    pub fn write_auto(self, dir: &Path, keep: usize) -> Result<Written> {
        // First too: what a run killed halfway copied (no backup lists it) goes once past its grace period.
        prune_mirror(dir);
        clear_partials(dir);
        let zip = dir.join(format!("{AUTO_PREFIX}{}.zip", local_time(AUTO_STAMP)));
        let mut created = vec![];
        let written = match self.media.is_dir() {
            true => self.mirror(dir, &mut created).map(Some),
            false => Ok(None),
        };
        if let Err(e) = written.and_then(|list| self.zip_with(&zip, list.as_ref())) {
            // No backup lists them, and the next try copies them again under new names: a full disk would fill up.
            // Unless the zip is there: a share may report a rename that took effect as failed.
            if !zip.exists() {
                for object in created {
                    _ = std::fs::remove_file(dir.join(MIRROR).join(object));
                }
            }
            return Err(e);
        }
        // The backup is written whatever happens from here.
        prune_zips(dir, AUTO_PREFIX, keep, &zip);
        let unreadable = prune_mirror(dir);
        Ok(Written { zip, unreadable })
    }

    /// The media folder listed, each file copied into `dir`'s `MIRROR` unless a backup there lists
    /// it with the same path, size and modification time and its copy is there.
    /// Each file copied is added to `created` as it is.
    fn mirror(&self, dir: &Path, created: &mut Vec<String>) -> Result<MediaList> {
        let mirror = dir.join(MIRROR);
        // Not create_dir_all: the backup folder on a drive that was unplugged isn't made again on the system disk.
        match std::fs::create_dir(&mirror) {
            Err(e) if e.kind() != ErrorKind::AlreadyExists => Err(e).with_context(|| format!("can't create {}", mirror.display()))?,
            _ => {}
        }
        let mut known = HashMap::new();
        // One that can't be read only means its files are copied again.
        for (_, list) in zip_lists(dir)? {
            for f in list.ok().flatten().map(|l| l.files).unwrap_or_default() {
                if let Some(modified) = f.modified {
                    known.insert((f.path, f.size, modified), (f.object, f.crc));
                }
            }
        }
        let mut list = MediaList::default();
        list_dir(&self.media, "", &mut |name, path| {
            let Some(path) = path else {
                list.folders.push(name);
                return Ok(());
            };
            let mut file = File::open(path).with_context(|| format!("can't read {}", path.display()))?;
            let meta = file.metadata()?;
            let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64);
            let copied = modified
                .and_then(|m| known.get(&(name.clone(), meta.len(), m)))
                .filter(|(object, _)| reuse(&mirror.join(object), meta.len()));
            // A reused one keeps the CRC the backup that copied it recorded.
            let (object, size, crc) = match copied {
                Some((object, crc)) => (object.clone(), meta.len(), *crc),
                None => {
                    let (object, size, crc) = mirror_file(&mut file, path, &mirror, meta.len())?;
                    created.push(object.clone());
                    (object, size, Some(crc))
                }
            };
            list.files.push(Mirrored { path: name, size, modified, object, crc });
            Ok(())
        })?;
        Ok(list)
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.tmp);
    }
}

/// An automatic backup written.
pub struct Written {
    pub zip: PathBuf,
    /// A zip in the folder that couldn't be read, so no media file there was deleted.
    pub unreadable: Option<String>,
}

/// A backup unpacked into the library folder and checked, waiting for the user to confirm.
/// Dropping it deletes the unpacked copy.
pub struct Unpacked {
    dir: PathBuf,
    /// The folder in `dir` holding library.db.
    root: PathBuf,
    /// Songs in the backup.
    pub songs: i64,
    /// An automatic backup's media files that are missing or damaged in its media folder, left out
    /// (`restore_media`); none for a full backup.
    pub missing: Vec<String>,
    /// Whether the backup brings a media folder; without one the library's own stays (`apply_staged`).
    pub media: bool,
}

/// Unpacks `zip` into the library folder `library_dir` and checks it holds a library this
/// version can open: one with a songs table and schema version `max_version` or older.
pub fn unpack(zip: &Path, library_dir: &Path, max_version: i32) -> Result<Unpacked> {
    // A folder of its own ("restore-unpacked 2" while another is there): a cancelled restore's copy
    // is deleted on another thread, maybe after this one unpacked.
    let dir = new_dir(library_dir, UNPACKED)?;
    let mut unpacked = Unpacked { root: dir.clone(), dir, songs: 0, missing: vec![], media: false };
    unzip(zip, &unpacked.dir, MAX_BACKUP_BYTES, MAX_BACKUP_ENTRIES)
        .with_context(|| format!("can't open {} as a zip file", zip.display()))?;
    unpacked.root = find_db(&unpacked.dir).context("This isn't a Worship Badi backup: there's no library.db in it.")?;
    unpacked.songs = check(&unpacked.root.join(DB_NAME), max_version)?;
    // An automatic backup: its media from the mirror beside it, after the check, as it can be big.
    let list_file = unpacked.root.join(MEDIA_LIST);
    if list_file.is_file() {
        let list = read_list(File::open(&list_file)?).context("This backup's media list is damaged.")?;
        let mirror = zip.parent().unwrap_or(Path::new("")).join(MIRROR);
        unpacked.missing = restore_media(&list, &mirror, &unpacked.root.join("media"))?;
        std::fs::remove_file(&list_file)?;
    }
    unpacked.media = unpacked.root.join("media").is_dir();
    Ok(unpacked)
}

impl Unpacked {
    /// Leaves the backup where the next start swaps it in (`apply_staged`), replacing any
    /// restore staged earlier.
    pub fn stage(self) -> Result<()> {
        let staged = self.dir.with_file_name(STAGED);
        _ = std::fs::remove_dir_all(&staged);
        std::fs::rename(&self.root, &staged).with_context(|| format!("can't move the backup to {}", staged.display()))
    }
}

impl Drop for Unpacked {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The folder holding library.db: `dir` itself or a folder directly in it.
fn find_db(dir: &Path) -> Option<PathBuf> {
    if dir.join(DB_NAME).is_file() {
        return Some(dir.to_path_buf());
    }
    let mut entries = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path());
    entries.find(|p| p.join(DB_NAME).is_file() && p.file_name() != Some(OsStr::new("__MACOSX")))
}

/// How many songs the library at `path` has, if it is one this version can open.
fn check(path: &Path, max_version: i32) -> Result<i64> {
    let not_library = "This backup's library.db isn't a Worship Badi library.";
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE).context(not_library)?;
    let version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).context(not_library)?;
    if version > max_version {
        bail!("This backup was made by a newer version of Worship Badi. Update the app, then restore it.");
    }
    let songs = conn.query_row("SELECT COUNT(*) FROM songs", [], |r| r.get(0)).context(not_library)?;
    // Folds any -wal file that came with it into library.db, the one file staging moves.
    conn.query_row("PRAGMA journal_mode = DELETE", [], |_| Ok(())).context(not_library)?;
    Ok(songs)
}

/// At startup, before the library at `db` is opened: swaps in a staged restore. The current
/// database, its -wal and -shm files and the media folder move to a new
/// `before-restore-<date time>` folder beside it, then the backup moves into place. A backup of the
/// database alone brings no media folder, and the current one stays: both libraries use it. If a move
/// fails, everything moved so far goes back. Returns the folder holding the old library.
pub fn apply_staged(db: &Path) -> Result<Option<PathBuf>> {
    let dir = db.parent().unwrap_or(Path::new(""));
    // Left by restores that were never confirmed.
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let numbered = name.strip_prefix(UNPACKED).and_then(|n| n.strip_prefix(' ')).is_some_and(|n| n.parse::<u32>().is_ok());
        if name == UNPACKED || numbered {
            _ = std::fs::remove_dir_all(entry.path());
        }
    }
    let staged = dir.join(STAGED);
    if !staged.join(DB_NAME).is_file() {
        return Ok(None);
    }
    let name = db.file_name().context("the library path has no file name")?.to_string_lossy();
    let aside = new_dir(dir, &format!("before-restore-{}", local_time("%Y-%m-%d %H.%M.%S")))?;
    let mut moves: Vec<(PathBuf, PathBuf)> = [name.to_string(), format!("{name}-wal"), format!("{name}-shm")]
        .into_iter()
        .chain(staged.join("media").is_dir().then(|| "media".into()))
        .map(|n| (dir.join(&n), aside.join(&n)))
        .collect();
    moves.push((staged.join(DB_NAME), db.to_path_buf()));
    moves.push((staged.join("media"), dir.join("media")));
    let mut done: Vec<(PathBuf, PathBuf)> = Vec::new();
    // Existence is checked as each move comes up: the old media folder must be gone first.
    for (from, to) in moves.into_iter().filter(|(from, _)| from.exists()) {
        if let Err(e) = std::fs::rename(&from, &to) {
            for (back_to, now_at) in done.iter().rev() {
                if let Err(e) = std::fs::rename(now_at, back_to) {
                    log::error!("restore: can't move {} back to {}: {e}", now_at.display(), back_to.display());
                }
            }
            // Only removed if empty, i.e. everything went back.
            _ = std::fs::remove_dir(&aside);
            return Err(e).with_context(|| format!("can't move {} to {}", from.display(), to.display()));
        }
        done.push((from, to));
    }
    _ = std::fs::remove_dir_all(&staged);
    Ok(Some(aside))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Song;
    use crate::package::TempDir;
    use std::fs;

    /// A new folder, deleted when the test ends, failed or not.
    fn temp(name: &str) -> TempDir {
        TempDir::new(&format!("backup-test-{name}")).unwrap()
    }

    /// Zips `folder` the way a backup is zipped.
    fn zip(folder: &Path) -> PathBuf {
        let zip = folder.with_extension("zip");
        zip_dir(folder, true, &zip).unwrap();
        zip
    }

    #[test]
    fn backup_then_restore() -> Result<()> {
        let base = temp("roundtrip");
        let db = Db::open(&base.join("live/library.db"))?;
        db.save_song(&Song { title: "Oceans".into(), lyrics: "You call me".into(), ..Song::default() })?;
        fs::write(base.join("sunrise.jpg"), b"pixels")?;
        crate::db::import_media(&db.media_dir(), &base.join("sunrise.jpg"))?;
        let backup = base.join("backup.zip");
        Snapshot::take(&db)?.write_zip(&backup)?;
        assert!(backup.is_file() && !partial_name(&backup).exists());

        let other = base.join("other");
        fs::create_dir_all(&other)?;
        let unpacked = unpack(&backup, &other, db.schema_version()?)?;
        assert_eq!(unpacked.songs, 1);
        unpacked.stage()?;
        assert!(!other.join(UNPACKED).exists());
        assert_eq!(fs::read(other.join("restore-staged/media/sunrise.jpg"))?, b"pixels");
        // The copy is a complete database on its own, not missing what was in the live -wal.
        let staged = Db::open(&other.join("restore-staged/library.db"))?;
        assert_eq!(staged.search_songs("")?.len(), 1);
        // Windows won't delete a file that is open.
        drop((db, staged));
        Ok(())
    }

    #[test]
    fn a_cancelled_restore_deleted_late_leaves_the_next_one_whole() -> Result<()> {
        let base = temp("twice");
        let db = library_with_media(&base)?;
        let backup = base.join("backup.zip");
        Snapshot::take(&db)?.write_zip(&backup)?;
        // Cancelled: its copy is deleted on another thread, after the next restore unpacked.
        let cancelled = unpack(&backup, &base, db.schema_version()?)?;
        let next = unpack(&backup, &base, db.schema_version()?)?;
        drop(cancelled);
        assert_eq!(fs::read(next.root.join("media/Dawn.JPG"))?, b"jpeg");
        next.stage()?;
        assert_eq!(fs::read(base.join("restore-staged/media/nested/notes.txt"))?, b"notes");
        // A restore never confirmed before a crash: cleared at the next start.
        fs::create_dir_all(base.join(format!("{UNPACKED} 3/x")))?;
        fs::create_dir_all(base.join(format!("{UNPACKED} notes")))?;
        apply_staged(&base.join(DB_NAME))?;
        assert!(!base.join(format!("{UNPACKED} 3")).exists() && base.join(format!("{UNPACKED} notes")).exists());
        drop(db);
        Ok(())
    }

    #[test]
    fn snapshot_through_its_own_connection_sees_the_apps_writes() -> Result<()> {
        let base = temp("ownconn");
        let db = Db::open(&base.join("live/library.db"))?;
        db.save_song(&Song { title: "Oceans".into(), lyrics: "You call me".into(), ..Song::default() })?;
        // Still only in the -wal file: the app's connection is open and hasn't checkpointed.
        assert!(fs::metadata(base.join("live/library.db-wal"))?.len() > 0);
        let (library, media, backup) = (db.file().expect("a file"), db.media_dir(), base.join("backup.zip"));
        let zip = backup.clone();
        std::thread::spawn(move || Snapshot::take_file(&library, media)?.write_zip(&zip)).join().expect("no panic")?;
        let unpacked = unpack(&backup, &base, db.schema_version()?)?;
        let copy = Db::open(&unpacked.root.join(DB_NAME))?;
        assert_eq!(copy.search_songs("oceans")?.len(), 1, "the song and its search index");
        // The app's connection still writes while another reads.
        db.save_song(&Song { title: "Another".into(), lyrics: "x".into(), ..Song::default() })?;
        drop((db, copy, unpacked));
        Ok(())
    }

    #[test]
    fn refuses_a_newer_library() -> Result<()> {
        let base = temp("newer");
        let folder = base.join("future");
        fs::create_dir_all(&folder)?;
        let conn = Connection::open(folder.join(DB_NAME))?;
        conn.execute_batch("CREATE TABLE songs (id INTEGER PRIMARY KEY); PRAGMA user_version = 99;")?;
        drop(conn);
        let err = unpack(&zip(&folder), &base, 4).err().expect("refused");
        assert!(err.to_string().contains("newer version"), "{err:#}");
        assert!(!base.join(UNPACKED).exists());
        // The same file is fine for a version that knows schema 99.
        assert_eq!(unpack(&zip(&folder), &base, 99)?.songs, 0);
        Ok(())
    }

    #[test]
    fn refuses_a_zip_without_a_library() -> Result<()> {
        let base = temp("nodb");
        let folder = base.join("photos");
        fs::create_dir_all(&folder)?;
        fs::write(folder.join("readme.txt"), "hi")?;
        let err = unpack(&zip(&folder), &base, 4).err().expect("refused");
        assert!(err.to_string().contains("no library.db"), "{err:#}");
        // A library.db that isn't a database, or has no songs.
        fs::write(folder.join(DB_NAME), "not sqlite")?;
        let err = unpack(&zip(&folder), &base, 4).err().expect("refused");
        assert!(err.to_string().contains("isn't a Worship Badi library"), "{err:#}");
        fs::remove_file(folder.join(DB_NAME))?;
        Connection::open(folder.join(DB_NAME))?.execute_batch("CREATE TABLE other (x);")?;
        assert!(unpack(&zip(&folder), &base, 4).is_err());
        // Not a zip at all.
        assert!(unpack(&folder.join("readme.txt"), &base, 4).is_err());
        assert!(!base.join(UNPACKED).exists());
        Ok(())
    }

    /// Every file and folder under `dir`, relative with `/`, and each file's bytes.
    fn tree(dir: &Path) -> Vec<(String, Option<Vec<u8>>)> {
        let mut out = vec![];
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.path().is_dir() {
                out.push((format!("{name}/"), None));
                out.extend(tree(&entry.path()).into_iter().map(|(n, b)| (format!("{name}/{n}"), b)));
            } else {
                out.push((name, Some(fs::read(entry.path()).unwrap())));
            }
        }
        out.sort();
        out
    }

    #[test]
    fn zip_round_trip_keeps_names_bytes_and_empty_folders() -> Result<()> {
        let base = temp("ziptrip");
        let src = base.join("Worship Badi backup");
        fs::create_dir_all(src.join("media/nested/deeper"))?;
        fs::create_dir_all(src.join("empty"))?;
        fs::write(src.join("library.db"), "db ".repeat(1000))?;
        fs::write(src.join("media/Café.jpg"), b"\xff\xd8 jpeg")?;
        fs::write(src.join("media/찬양.mp4"), vec![7u8; 100_000])?;
        fs::write(src.join("media/nested/deeper/notes.txt"), "deep")?;
        fs::write(src.join("media/nested/empty.txt"), "")?;
        let zip = base.join("out.zip");
        zip_dir(&src, true, &zip)?;
        // Flagged UTF-8: any reader gets the names back, not CP437.
        let archive = ZipArchive::new(File::open(&zip)?)?;
        let names: Vec<&str> = archive.file_names().collect();
        assert!(names.contains(&"Worship Badi backup/media/찬양.mp4") && names.contains(&"Worship Badi backup/"), "{names:?}");
        unzip(&zip, &base.join("out"), 1 << 20, 100)?;
        assert_eq!(tree(&base.join("out/Worship Badi backup")), tree(&src));
        // Without the parent folder, the contents are at the top.
        zip_dir(&src, false, &zip)?;
        unzip(&zip, &base.join("flat"), 1 << 20, 100)?;
        assert_eq!(tree(&base.join("flat")), tree(&src));
        Ok(())
    }

    /// Each entry's name and whether it is stored rather than deflated, in the zip's order.
    fn layout(zip: &Path) -> Vec<(String, bool)> {
        let mut archive = ZipArchive::new(File::open(zip).unwrap()).unwrap();
        let mut layout = vec![];
        for i in 0..archive.len() {
            let entry = archive.by_index_raw(i).unwrap();
            layout.push((entry.name().to_owned(), entry.compression() == CompressionMethod::Stored));
        }
        layout
    }

    #[test]
    fn a_backup_zip_keeps_its_layout() -> Result<()> {
        let base = temp("layout");
        let db = Db::open(&base.join("live/library.db"))?;
        let media = db.media_dir();
        fs::create_dir_all(media.join("nested/empty"))?;
        fs::write(media.join("Dawn.JPG"), b"jpeg")?;
        fs::write(media.join("nested/notes.txt"), "notes")?;
        fs::write(media.join("찬양.mp4"), b"mp4")?;
        let zip = base.join("backup.zip");
        Snapshot::take(&db)?.write_zip(&zip)?;
        // As every earlier version wrote it: the parent folder, then each folder's names sorted, a
        // folder's entry before its contents; already-compressed kinds stored, by extension.
        let want = [
            ("", true),
            ("library.db", false),
            ("media/", true),
            ("media/Dawn.JPG", true),
            ("media/nested/", true),
            ("media/nested/empty/", true),
            ("media/nested/notes.txt", false),
            ("media/찬양.mp4", true),
        ];
        let want: Vec<(String, bool)> = want.iter().map(|(n, s)| (format!("Worship Badi backup/{n}"), *s)).collect();
        assert_eq!(layout(&zip), want);
        drop(db);
        Ok(())
    }

    #[test]
    fn restores_a_backup_made_by_ditto() -> Result<()> {
        // `ditto -c -k --sequesterRsrc --keepParent`, as earlier versions wrote backups: names not
        // flagged UTF-8, `__MACOSX/` and `._` entries (an extended attribute), a .DS_Store.
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ditto-backup.zip");
        let base = temp("ditto");
        let unpacked = unpack(&fixture, &base, 1)?;
        assert_eq!(unpacked.songs, 1);
        let want = [
            ("library.db".to_string(), Some(fs::read(unpacked.root.join(DB_NAME))?)),
            ("media/".into(), None),
            ("media/Café.jpg".into(), Some(b"caf\xc3\xa9 bytes".to_vec())),
            ("media/nested/".into(), None),
            ("media/nested/deep.txt".into(), Some(b"deep bytes".to_vec())),
            ("media/찬양.png".into(), Some(b"korean bytes".to_vec())),
        ];
        assert_eq!(tree(&unpacked.root), want);
        assert_eq!(tree(&unpacked.dir).len(), want.len() + 1, "only the backup's folder at the top");
        drop(unpacked);
        Ok(())
    }

    /// A zip holding one entry per (name, contents); None contents makes a link to /etc/hosts.
    fn crafted(path: &Path, entries: &[(&str, Option<&[u8]>)]) {
        use std::io::Write;
        let mut writer = ZipWriter::new(File::create(path).unwrap());
        for (name, contents) in entries {
            match contents {
                Some(bytes) => {
                    writer.start_file(*name, SimpleFileOptions::default()).unwrap();
                    writer.write_all(bytes).unwrap();
                }
                None => writer.add_symlink(*name, "/etc/hosts", SimpleFileOptions::default()).unwrap(),
            }
        }
        writer.finish().unwrap();
    }

    #[test]
    fn unzip_refuses_unsafe_names_and_links() {
        let base = temp("unsafe");
        let zip = base.join("bad.zip");
        // On Windows, joining "D:" or "D:x" replaces the folder: refused there wherever it is in the
        // name. Elsewhere it is a file name (`a_name_with_a_colon_backs_up_and_restores_where_it_can_exist`).
        let windows = std::path::MAIN_SEPARATOR == '\\';
        for (part, name) in [("C:", "C:/evil.txt"), ("c:evil.txt", "c:evil.txt"), ("C:", "a/C:/evil.txt"), ("d:evil.txt", "a/d:evil.txt")] {
            assert!(windows_drive(part), "{part}");
            assert_eq!(entry_parts(name).is_err(), windows, "{name}");
        }
        assert!(!windows_drive("ab:c") && !windows_drive("1:x") && !windows_drive("c"));
        let names = ["../evil.txt", "a/../../evil.txt", "/etc/evil", "a\\..\\evil.txt", "a//b", "./a"];
        for name in names {
            assert!(entry_parts(name).is_err(), "{name}");
            crafted(&zip, &[("ok.txt", Some(b"fine")), (name, Some(b"evil"))]);
            let e = unzip(&zip, &base.join("out"), 1 << 20, 100).err().unwrap_or_else(|| panic!("{name} accepted"));
            assert!(e.to_string().contains("leads outside"), "{name}: {e:#}");
            // Checked before anything is written.
            assert!(!base.join("out").exists(), "{name}");
        }
        crafted(&zip, &[("ok.txt", Some(b"fine")), ("media/hosts.jpg", None)]);
        let e = unzip(&zip, &base.join("out"), 1 << 20, 100).unwrap_err();
        assert!(e.to_string().contains("is a link"), "{e:#}");
        // Names that only look odd are fine; Mac metadata is skipped.
        crafted(&zip, &[("a..b/c.txt", Some(b"1")), ("__MACOSX/._c.txt", Some(b"2")), ("a..b/.DS_Store", Some(b"3"))]);
        unzip(&zip, &base.join("out"), 1 << 20, 100).unwrap();
        assert_eq!(tree(&base.join("out")), [("a..b/".to_string(), None), ("a..b/c.txt".into(), Some(b"1".to_vec()))]);
    }

    #[test]
    fn unzip_caps_size_and_entries() {
        let base = temp("cap");
        let zip = base.join("big.zip");
        crafted(&zip, &[("a.txt", Some(&[0u8; 600])), ("b.txt", Some(&[0u8; 600]))]);
        let out = base.join("out");
        for (bytes, entries) in [(1000, 10), (2000, 1)] {
            let e = unzip(&zip, &out, bytes, entries).unwrap_err();
            assert!(e.to_string().contains("unpacks to more than"), "{e:#}");
            assert!(!out.exists());
        }
        unzip(&zip, &out, 1200, 2).unwrap();
        // A header that lies: the central directory says 1 byte, the data unpacks to 600.
        let mut bytes = fs::read(&zip).unwrap();
        let central = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        bytes[central + 24..central + 28].copy_from_slice(&1u32.to_le_bytes());
        fs::write(&zip, bytes).unwrap();
        fs::remove_dir_all(&out).unwrap();
        let e = unzip(&zip, &out, 1000, 10).unwrap_err();
        assert!(format!("{e:#}").contains("unpacks to more than"), "{e:#}");
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn automatic_backups_due_and_pruned_by_name() {
        let others = ["Worship Badi backup 2026-12-12.zip", "Worship Badi backup 2026-12-12 0930.zip.partial", "notes.txt",
            "Worship Badi backup 2026-1-2 0930.zip", "Worship Badi backup 2026-12-12 9:30.zip", "worship badi backup 2026-12-12 0930.zip"];
        assert!(others.iter().all(|n| auto_stamp(n).is_none()), "{others:?}");
        assert_eq!(auto_stamp("Worship Badi backup 2026-12-12 0930.zip"), Some("2026-12-12 0930"));

        let mut all = names(&others);
        let due = |names: &[String], since| auto_due(names, since, "2026-12-13 1000");
        assert!(due(&all, "2026-12-11 1000"), "only manual backups and other files");
        all.extend(names(&["Worship Badi backup 2026-12-10 0800.zip", "Worship Badi backup 2026-12-11 1200.zip"]));
        assert!(!due(&all, "2026-12-11 1000"), "one from 22 hours ago");
        assert!(due(&all, "2026-12-11 1200"), "the newest is exactly 24 hours old");
        assert!(due(&all, "2026-12-13 0900"));
        assert!(auto_due(&all, "2026-12-09 1000", "2026-12-10 0700"), "both from when the clock was ahead");

        all.extend(names(&["Worship Badi backup 2026-12-12 0930.zip", "Worship Badi backup 2025-01-31 2359.zip"]));
        let old_zips = |keep| old_zips(&all, AUTO_PREFIX, keep, "2026-12-12 0930");
        assert_eq!(old_zips(2), ["Worship Badi backup 2025-01-31 2359.zip", "Worship Badi backup 2026-12-10 0800.zip"]);
        assert_eq!(old_zips(10), Vec::<&str>::new());
        // Never the newest one, even with keep 0.
        assert_eq!(old_zips(0).len(), 3);
        assert!(!old_zips(0).contains(&"Worship Badi backup 2026-12-12 0930.zip"));
        // Those from when the clock was ahead neither go nor count.
        assert_eq!(super::old_zips(&all, AUTO_PREFIX, 1, "2026-12-11 1200"), ["Worship Badi backup 2025-01-31 2359.zip", "Worship Badi backup 2026-12-10 0800.zip"]);
    }

    #[test]
    fn automatic_backup_writes_and_prunes_only_its_own() -> Result<()> {
        let base = temp("auto");
        let db = Db::open(&base.join("live/library.db"))?;
        let folder = base.join("backups");
        assert!(auto_backup_due(&folder).is_err(), "missing folder");
        fs::create_dir_all(&folder)?;
        let kept = ["Worship Badi backup 2020-01-01.zip", "notes.txt", "Worship Badi backup 2020-01-02 0900.zip.partial"];
        let old = ["Worship Badi backup 2020-01-01 0900.zip", "Worship Badi backup 2020-01-02 0900.zip"];
        for name in kept.iter().chain(&old) {
            fs::write(folder.join(name), "x")?;
        }
        assert!(auto_backup_due(&folder)?);
        let zip = Snapshot::take_file(&db.file().expect("a file"), db.media_dir())?.write_auto(&folder, 2)?.zip;
        assert!(auto_stamp(&zip.file_name().unwrap().to_string_lossy()).is_some(), "{}", zip.display());
        assert!(!auto_backup_due(&folder)?);
        let mut left = file_names(&folder)?;
        left.sort();
        let mut want = names(&kept);
        want.extend([old[1].to_string(), zip.file_name().unwrap().to_string_lossy().into_owned(), MIRROR.into()]);
        want.sort();
        assert_eq!(left, want);
        assert_eq!(unpack(&zip, &base, db.schema_version()?)?.songs, 0);
        drop(db);
        Ok(())
    }

    /// A library with a song and media files in nested and empty folders, Korean and Mac metadata names.
    fn library_with_media(base: &Path) -> Result<Db> {
        let db = Db::open(&base.join("live/library.db"))?;
        db.save_song(&Song { title: "Oceans".into(), lyrics: "You call me".into(), ..Song::default() })?;
        let media = db.media_dir();
        fs::create_dir_all(media.join("nested/empty"))?;
        fs::write(media.join("Dawn.JPG"), b"jpeg")?;
        fs::write(media.join("nested/notes.txt"), "notes")?;
        fs::write(media.join("찬양.mp4"), vec![7u8; 100_000])?;
        fs::write(media.join(".DS_Store"), b"finder")?;
        Ok(db)
    }

    fn snapshot(db: &Db) -> Snapshot {
        Snapshot::take_file(&db.file().expect("a file"), db.media_dir()).unwrap()
    }

    /// Writes an automatic backup into `folder` and names it as made at `stamp`.
    fn auto_at(db: &Db, folder: &Path, stamp: &str) -> PathBuf {
        let zip = snapshot(db).write_auto(folder, 2).unwrap().zip;
        let named = folder.join(format!("{AUTO_PREFIX}{stamp}.zip"));
        fs::rename(&zip, &named).unwrap();
        named
    }

    /// The names in the backup folder's mirror, sorted.
    fn mirrored(folder: &Path) -> Vec<String> {
        let mut names = file_names(&folder.join(MIRROR)).unwrap();
        names.sort();
        names
    }

    /// Makes every file in the mirror older than `MIRROR_GRACE`.
    fn age_mirror(folder: &Path) {
        let old = std::time::SystemTime::now() - MIRROR_GRACE - Duration::from_secs(60);
        for name in file_names(&folder.join(MIRROR)).unwrap() {
            File::options().write(true).open(folder.join(MIRROR).join(name)).unwrap().set_modified(old).unwrap();
        }
    }

    #[test]
    fn an_automatic_backup_restores_what_a_full_one_does() -> Result<()> {
        let base = temp("mirror");
        let db = library_with_media(&base)?;
        let folder = base.join("backups");
        fs::create_dir_all(&folder)?;
        let auto = snapshot(&db).write_auto(&folder, 10)?.zip;
        // Back Up… stays one self-contained file.
        let full = base.join("full.zip");
        Snapshot::take(&db)?.write_zip(&full)?;
        assert!(layout(&full).iter().any(|(n, _)| n.ends_with("찬양.mp4")));
        // The automatic one holds the database and the list; the files are beside it, once.
        let names: Vec<String> = layout(&auto).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["Worship Badi backup/", "Worship Badi backup/library.db", "Worship Badi backup/media.json"]);
        assert_eq!(mirrored(&folder).len(), 4);

        let restored = |zip: &Path, into: &str| {
            fs::create_dir_all(base.join(into)).unwrap();
            let unpacked = unpack(zip, &base.join(into), db.schema_version().unwrap()).unwrap();
            assert_eq!(unpacked.songs, 1);
            (tree(&unpacked.root), unpacked)
        };
        let (from_full, _a) = restored(&full, "a");
        let (from_auto, _b) = restored(&auto, "b");
        assert!(from_full.iter().any(|(n, _)| n == "media/nested/empty/") && !from_full.iter().any(|(n, _)| n.ends_with(".DS_Store")));
        let media = |t: &[(String, Option<Vec<u8>>)]| t.iter().filter(|(n, _)| n.starts_with("media/")).cloned().collect::<Vec<_>>();
        assert_eq!(media(&from_auto), media(&from_full));
        assert_eq!(from_auto.iter().map(|(n, _)| n).collect::<Vec<_>>(), from_full.iter().map(|(n, _)| n).collect::<Vec<_>>());

        // The next day's backup copies nothing that is unchanged, only what is new.
        fs::rename(&auto, folder.join(format!("{AUTO_PREFIX}2020-01-01 0900.zip")))?;
        let before = mirrored(&folder);
        fs::write(db.media_dir().join("dusk.png"), b"png")?;
        snapshot(&db).write_auto(&folder, 10)?;
        let after = mirrored(&folder);
        assert!(before.iter().all(|n| after.contains(n)) && after.len() == before.len() + 1, "{before:?} {after:?}");
        drop(db);
        Ok(())
    }

    #[test]
    fn full_automatic_backups_from_before_still_restore() -> Result<()> {
        let base = temp("oldauto");
        let db = library_with_media(&base)?;
        let folder = base.join("backups");
        fs::create_dir_all(&folder)?;
        // As earlier versions wrote them.
        let old = folder.join(format!("{AUTO_PREFIX}2020-01-01 0900.zip"));
        snapshot(&db).write_zip(&old)?;
        let new = snapshot(&db).write_auto(&folder, 10)?.zip;
        fs::remove_dir_all(folder.join(MIRROR))?;
        let unpacked = unpack(&old, &base, db.schema_version()?)?;
        assert_eq!(fs::read(unpacked.root.join("media/Dawn.JPG"))?, b"jpeg");
        drop(unpacked);
        // A new one without its media folder: the database and folders, every file named as missing.
        let unpacked = unpack(&new, &base, db.schema_version()?)?;
        assert_eq!(unpacked.songs, 1);
        assert_eq!(unpacked.missing, ["Dawn.JPG", "nested/notes.txt", "찬양.mp4"]);
        let names: Vec<String> = tree(&unpacked.root).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["library.db", "media/", "media/nested/", "media/nested/empty/"]);
        drop((db, unpacked));
        Ok(())
    }

    #[test]
    fn a_mirrored_file_goes_only_when_no_kept_backup_lists_it() -> Result<()> {
        let base = temp("prune");
        let db = library_with_media(&base)?;
        let media = db.media_dir();
        let folder = base.join("backups");
        fs::create_dir_all(&folder)?;
        let first = auto_at(&db, &folder, "2020-01-01 0900");
        let with_dawn = mirrored(&folder);
        fs::remove_file(media.join("Dawn.JPG"))?;
        fs::write(media.join("Dusk.JPG"), b"jpeg 2")?;
        auto_at(&db, &folder, "2020-01-02 0900");
        let dusk: Vec<String> = mirrored(&folder).into_iter().filter(|n| !with_dawn.contains(n)).collect();
        assert_eq!(dusk.len(), 1);
        // Not ours, or too new to judge: never deleted.
        fs::write(folder.join(MIRROR).join("notes.txt"), "mine")?;
        age_mirror(&folder);
        fs::write(folder.join(MIRROR).join("0123456789abcdef"), "a backup being written lists it")?;
        fs::write(folder.join(MIRROR).join("fedcba9876543210.partial"), "left by a crash")?;
        File::options().write(true).open(folder.join(MIRROR).join("fedcba9876543210.partial"))?
            .set_modified(std::time::SystemTime::now() - MIRROR_GRACE - Duration::from_secs(60))?;

        // A kept backup that can't be read may list anything: nothing goes.
        let first_bytes = fs::read(&first)?;
        fs::write(&first, "damaged")?;
        snapshot(&db).write_auto(&folder, 3)?;
        assert_eq!(mirrored(&folder).len(), with_dawn.len() + 4);
        fs::write(&first, first_bytes)?;

        // Keep 2: the first backup goes, and with it Dawn, which only it listed.
        let third = snapshot(&db).write_auto(&folder, 2)?.zip;
        let mut want: Vec<String> = with_dawn.iter().filter(|n| media_list(&third).unwrap().unwrap().files.iter().any(|f| &f.object == *n)).cloned().collect();
        want.extend(dusk);
        want.extend(["0123456789abcdef".to_string(), "notes.txt".into()]);
        want.sort();
        assert_eq!(mirrored(&folder), want);
        let unpacked = unpack(&third, &base, db.schema_version()?)?;
        assert_eq!(fs::read(unpacked.root.join("media/Dusk.JPG"))?, b"jpeg 2");
        assert!(!unpacked.root.join("media/Dawn.JPG").exists());
        drop((db, unpacked));
        Ok(())
    }

    #[test]
    fn a_renamed_or_copied_automatic_backup_keeps_its_media() -> Result<()> {
        let base = temp("renamed");
        let db = library_with_media(&base)?;
        let folder = base.join("backups");
        fs::create_dir_all(&folder)?;
        // Kept by the operator under a name of their own, and a copy as Finder or a sync app names it.
        let kept = folder.join("Before Christmas.ZIP");
        fs::rename(auto_at(&db, &folder, "2020-01-01 0900"), &kept)?;
        fs::copy(&kept, folder.join(format!("{AUTO_PREFIX}2020-01-01 0900 copy.zip")))?;
        fs::remove_file(db.media_dir().join("Dawn.JPG"))?;
        auto_at(&db, &folder, "2020-01-02 0900");
        age_mirror(&folder);
        snapshot(&db).write_auto(&folder, 1)?;
        assert!(kept.is_file(), "retention deletes only automatic names");
        let unpacked = unpack(&kept, &base, db.schema_version()?)?;
        assert_eq!(fs::read(unpacked.root.join("media/Dawn.JPG"))?, b"jpeg");
        drop(unpacked);
        // Only the copy left: it still holds Dawn.
        fs::remove_file(&kept)?;
        age_mirror(&folder);
        snapshot(&db).write_auto(&folder, 1)?;
        let copy = folder.join(format!("{AUTO_PREFIX}2020-01-01 0900 copy.zip"));
        assert_eq!(fs::read(unpack(&copy, &base, db.schema_version()?)?.root.join("media/Dawn.JPG"))?, b"jpeg");
        drop(db);
        Ok(())
    }

    #[test]
    fn a_mirrored_file_restores_only_as_it_was_copied() -> Result<()> {
        let base = temp("versions");
        let db = library_with_media(&base)?;
        let media = db.media_dir();
        let folder = base.join("backups");
        fs::create_dir_all(&folder)?;
        let first = auto_at(&db, &folder, "2020-01-01 0900");
        // Changed at the same path: one bigger, one the same size.
        fs::write(media.join("Dawn.JPG"), b"jpeg, edited")?;
        fs::write(media.join("nested/notes.txt"), "NOTES")?;
        let later = std::time::SystemTime::now() + Duration::from_secs(60);
        File::options().write(true).open(media.join("nested/notes.txt"))?.set_modified(later)?;
        let second = auto_at(&db, &folder, "2020-01-02 0900");
        let restored = |zip: &Path| unpack(zip, &base, db.schema_version().unwrap());
        let read = |zip: &Path, name: &str| fs::read(restored(zip).unwrap().root.join("media").join(name)).unwrap();
        assert_eq!((read(&first, "Dawn.JPG"), read(&first, "nested/notes.txt")), (b"jpeg".to_vec(), b"notes".to_vec()));
        assert_eq!((read(&second, "Dawn.JPG"), read(&second, "nested/notes.txt")), (b"jpeg, edited".to_vec(), b"NOTES".to_vec()));

        let object = |zip: &Path, path: &str| {
            let list = media_list(zip).unwrap().unwrap();
            folder.join(MIRROR).join(&list.files.iter().find(|f| f.path == path).unwrap().object)
        };
        // Cut short, or the same size with other bytes: left out and named, never restored wrong;
        // the rest comes back.
        for (path, bytes) in [("Dawn.JPG", &b"jpeg, edi"[..]), ("nested/notes.txt", b"NOTEZ")] {
            let good = fs::read(object(&second, path))?;
            fs::write(object(&second, path), bytes)?;
            let unpacked = restored(&second)?;
            assert_eq!(unpacked.missing, [path]);
            assert!(!unpacked.root.join("media").join(path).exists(), "{path}");
            assert_eq!(fs::read(unpacked.root.join("media/찬양.mp4"))?, vec![7u8; 100_000]);
            drop(unpacked);
            fs::write(object(&second, path), good)?;
        }
        // One that can't be read (a folder in its place opens, then fails to read on a Mac).
        let (dawn, good) = (object(&second, "Dawn.JPG"), fs::read(object(&second, "Dawn.JPG"))?);
        fs::remove_file(&dawn)?;
        fs::create_dir(&dawn)?;
        assert_eq!(restored(&second)?.missing, ["Dawn.JPG"]);
        fs::remove_dir(&dawn)?;
        fs::write(&dawn, good)?;
        assert!(restored(&second)?.missing.is_empty());
        // A list from before checksums were kept is still restored.
        let mut list = media_list(&second)?.unwrap();
        assert!(list.files.iter().all(|f| f.crc.is_some()));
        list.files.iter_mut().for_each(|f| f.crc = None);
        snapshot(&db).zip_with(&second, Some(&list))?;
        assert_eq!(read(&second, "Dawn.JPG"), b"jpeg, edited");
        drop(db);
        Ok(())
    }

    #[test]
    fn a_name_with_a_colon_backs_up_and_restores_where_it_can_exist() -> Result<()> {
        let base = temp("colon");
        let db = library_with_media(&base)?;
        // "A/V loop.mp4" in the Mac's Finder is "A:V loop.mp4" on disk; Windows has no such file.
        if !matches!(Path::new("A:V loop.mp4").components().next(), Some(std::path::Component::Prefix(_))) {
            fs::write(db.media_dir().join("nested/A:V loop.mp4"), b"loop")?;
            fs::create_dir_all(db.media_dir().join("c:"))?;
        }
        let folder = base.join("backups");
        fs::create_dir_all(&folder)?;
        let (full, auto) = (base.join("full.zip"), snapshot(&db).write_auto(&folder, 2)?.zip);
        Snapshot::take(&db)?.write_zip(&full)?;
        let mut want = tree(&db.media_dir());
        want.retain(|(name, _)| name != ".DS_Store");
        for zip in [full, auto] {
            let unpacked = unpack(&zip, &base, db.schema_version()?)?;
            assert!(tree(&unpacked.root.join("media")) == want, "{}", zip.display());
        }
        drop(db);
        Ok(())
    }

    #[test]
    fn a_reused_copy_is_kept_while_its_new_backup_is_on_the_way() -> Result<()> {
        let base = temp("reused");
        let db = library_with_media(&base)?;
        let folder = base.join("backups");
        fs::create_dir_all(&folder)?;
        let old = auto_at(&db, &folder, "2020-01-01 0900");
        let before = mirrored(&folder);
        age_mirror(&folder);
        let new = snapshot(&db).write_auto(&folder, 2)?.zip;
        assert_eq!(mirrored(&folder), before, "nothing copied again");
        // Another computer sharing the folder sees the old backup gone and the new one not synced yet.
        let (old_bytes, new_bytes) = (fs::read(&old)?, fs::read(&new)?);
        fs::remove_file(&old)?;
        fs::remove_file(&new)?;
        prune_mirror(&folder);
        assert_eq!(mirrored(&folder), before, "reused just now, so still in its grace period");
        fs::write(&new, new_bytes)?;
        assert_eq!(fs::read(unpack(&new, &base, db.schema_version()?)?.root.join("media/Dawn.JPG"))?, b"jpeg");
        drop((db, old_bytes));
        Ok(())
    }

    #[test]
    fn a_backup_folder_that_went_away_is_not_made_again() -> Result<()> {
        let base = temp("gone");
        let db = library_with_media(&base)?;
        // A drive that was unplugged: making the folder again would back up to the system disk.
        let folder = base.join("Backup drive/backups");
        assert!(snapshot(&db).write_auto(&folder, 2).is_err());
        assert!(!base.join("Backup drive").exists());
        drop(db);
        Ok(())
    }

    #[test]
    fn a_mac_companion_file_doesnt_stop_pruning_and_a_damaged_zip_is_named() -> Result<()> {
        let base = temp("companion");
        let db = library_with_media(&base)?;
        let folder = base.join("backups");
        fs::create_dir_all(&folder)?;
        snapshot(&db).write_auto(&folder, 2)?;
        let left = || fs::write(folder.join(MIRROR).join("0123456789abcdef"), "no backup lists it");
        // What macOS writes beside a file on an exFAT drive or some shares: not a zip.
        fs::write(folder.join(format!("._{AUTO_PREFIX}2020-01-01 0900.zip")), b"\x00\x05\x16\x07AppleDouble")?;
        left()?;
        age_mirror(&folder);
        let written = snapshot(&db).write_auto(&folder, 2)?;
        assert!(!mirrored(&folder).contains(&"0123456789abcdef".to_string()));
        assert_eq!(written.unreadable, None);
        // Any other zip that can't be read (half synced, say) still stops it, and is named.
        fs::write(folder.join("Before Christmas.zip"), "half synced")?;
        left()?;
        age_mirror(&folder);
        let written = snapshot(&db).write_auto(&folder, 2)?;
        assert!(mirrored(&folder).contains(&"0123456789abcdef".to_string()));
        assert_eq!(written.unreadable.as_deref(), Some("Before Christmas.zip"));
        drop(db);
        Ok(())
    }

    #[test]
    fn a_failure_after_the_zip_is_in_place_keeps_the_copies_it_lists() -> Result<()> {
        let base = temp("rename");
        let db = library_with_media(&base)?;
        let folder = base.join("backups");
        fs::create_dir_all(&folder)?;
        // Something is at the zip's name when its rename reports an error: as when a share renamed it,
        // then reported a failure. A folder stands in for it here.
        for shift in ["+0 minutes", "+1 minute"] {
            fs::create_dir_all(folder.join(format!("{AUTO_PREFIX}{}.zip", local_time_at(AUTO_STAMP, shift))).join("x"))?;
        }
        assert!(snapshot(&db).write_auto(&folder, 2).is_err());
        assert_eq!(mirrored(&folder).len(), 4, "the copies stay; pruning clears them once nothing lists them");
        drop(db);
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn a_backup_written_is_reported_written_when_old_ones_cant_be_listed() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let base = temp("written");
        let db = library_with_media(&base)?;
        let folder = base.join("backups");
        fs::create_dir_all(&folder)?;
        // A folder this user may write into but not list; no media, so nothing needs listing first.
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o300))?;
        let written = Snapshot::take_file(&db.file().expect("a file"), base.join("no media"))?.write_auto(&folder, 2);
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755))?;
        assert!(written?.zip.is_file());
        drop(db);
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn a_backup_folder_that_cant_be_listed_loses_no_media() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let base = temp("unlisted");
        let db = library_with_media(&base)?;
        let folder = base.join("backups");
        fs::create_dir_all(&folder)?;
        auto_at(&db, &folder, "2020-01-01 0900");
        age_mirror(&folder);
        let before = mirrored(&folder);
        // Not readable, still passable: its mirror can be listed, the backups beside it can't.
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o300))?;
        prune_mirror(&folder);
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755))?;
        assert_eq!(mirrored(&folder), before);
        drop(db);
        Ok(())
    }

    /// Every object the zips in `folder` list, sorted.
    #[cfg(unix)]
    fn listed(folder: &Path) -> Vec<String> {
        let lists = zip_lists(folder).unwrap().into_iter().filter_map(|(_, l)| l.unwrap());
        let mut objects: Vec<String> = lists.flat_map(|l| l.files).map(|f| f.object).collect();
        objects.sort();
        objects.dedup();
        objects
    }

    #[test]
    #[cfg(unix)]
    fn an_interrupted_automatic_backup_leaves_the_last_one_whole() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let base = temp("interrupted");
        let db = library_with_media(&base)?;
        let folder = base.join("backups");
        fs::create_dir_all(&folder)?;
        let last = auto_at(&db, &folder, "2020-01-01 0900");
        let before = mirrored(&folder);
        let whole = |left: &[String]| {
            assert!(left.iter().all(|n| !n.ends_with(".partial")) && left.len() == 2, "{left:?}");
            assert_eq!(mirrored(&folder), before, "nothing copied is left behind");
            let unpacked = unpack(&last, &base, db.schema_version().unwrap()).unwrap();
            assert_eq!(fs::read(unpacked.root.join("media/찬양.mp4")).unwrap(), vec![7u8; 100_000]);
        };
        // A new file the backup can't read stops it halfway through the media folder, after
        // "a new one.jpg" was copied.
        fs::write(db.media_dir().join("a new one.jpg"), b"new")?;
        fs::write(db.media_dir().join("zz unreadable.jpg"), b"locked")?;
        fs::set_permissions(db.media_dir().join("zz unreadable.jpg"), fs::Permissions::from_mode(0o000))?;
        assert!(snapshot(&db).write_auto(&folder, 1).is_err());
        whole(&file_names(&folder)?);
        fs::set_permissions(db.media_dir().join("zz unreadable.jpg"), fs::Permissions::from_mode(0o644))?;

        // Every file copied, then the zip can't be written (a folder where its .partial goes).
        let blocked: Vec<PathBuf> = ["+0 minutes", "+1 minute"].iter()
            .map(|m| partial_name(&folder.join(format!("{AUTO_PREFIX}{}.zip", local_time_at(AUTO_STAMP, m))))).collect();
        for dir in &blocked {
            fs::create_dir_all(dir)?;
        }
        // And a run killed halfway long ago left a copy no backup lists, and a half-written one.
        for name in ["0123456789abcdef", "fedcba9876543210.partial"] {
            fs::write(folder.join(MIRROR).join(name), "killed")?;
            File::options().write(true).open(folder.join(MIRROR).join(name))?
                .set_modified(std::time::SystemTime::now() - MIRROR_GRACE - Duration::from_secs(60))?;
        }
        assert!(snapshot(&db).write_auto(&folder, 1).is_err());
        let left: Vec<String> = file_names(&folder)?.into_iter().filter(|n| !blocked.iter().any(|b| b.ends_with(n))).collect();
        whole(&left);
        for dir in &blocked {
            fs::remove_dir(dir)?;
        }

        // A copy that fails partway leaves no half file.
        struct Failing(usize);
        impl Read for Failing {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.0 == 0 {
                    return Err(std::io::Error::other("the drive went away"));
                }
                self.0 -= 1;
                buf[0] = 1;
                Ok(1)
            }
        }
        assert!(mirror_file(&mut Failing(1000), Path::new("x.mp4"), &folder.join(MIRROR), 2000).is_err());
        assert_eq!(mirrored(&folder), before);

        // The next run that works: the last one still restores, and only what a backup lists is kept.
        let next = snapshot(&db).write_auto(&folder, 2)?.zip;
        assert_eq!(fs::read(unpack(&next, &base, db.schema_version()?)?.root.join("media/a new one.jpg"))?, b"new");
        assert_eq!(fs::read(unpack(&last, &base, db.schema_version()?)?.root.join("media/Dawn.JPG"))?, b"jpeg");
        assert_eq!(mirrored(&folder), listed(&folder));
        assert_eq!(mirrored(&folder).len(), before.len() + 2);
        drop(db);
        Ok(())
    }

    #[test]
    fn a_media_list_that_leads_out_is_refused() -> Result<()> {
        let base = temp("badlist");
        let folder = base.join("backups");
        fs::create_dir_all(folder.join(MIRROR))?;
        fs::write(folder.join(MIRROR).join("0123456789abcdef"), "x")?;
        let db = Db::open(&base.join("live/library.db"))?;
        let mut bad = vec![("../evil.txt", "0123456789abcdef"), ("ok.txt", "../../etc/hosts"), ("ok.txt", "0123456789ABCDEF")];
        if std::path::MAIN_SEPARATOR == '\\' {
            bad.extend([("C:/evil.txt", "0123456789abcdef"), ("a/D:evil.txt", "0123456789abcdef")]);
        }
        for (path, object) in bad {
            let list = MediaList { folders: vec![], files: vec![Mirrored { path: path.into(), size: 1, modified: None, object: object.into(), crc: None }] };
            let zip = folder.join(format!("{AUTO_PREFIX}2020-01-01 0900.zip"));
            snapshot(&db).zip_with(&zip, Some(&list))?;
            let e = unpack(&zip, &base, db.schema_version()?).err().expect("refused");
            assert!(format!("{e:#}").contains("leads outside"), "{path} {object}: {e:#}");
            assert!(!base.join(UNPACKED).exists());
        }
        drop(db);
        Ok(())
    }

    /// A library folder with an old database, -wal file and media, and a staged restore.
    fn library_with_staged_restore(name: &str) -> TempDir {
        let dir = temp(name);
        fs::write(dir.join("library.db"), "old").unwrap();
        fs::write(dir.join("library.db-wal"), "old wal").unwrap();
        fs::create_dir_all(dir.join("media")).unwrap();
        fs::write(dir.join("media/old.jpg"), "old").unwrap();
        fs::create_dir_all(dir.join("restore-staged/media")).unwrap();
        fs::write(dir.join("restore-staged/library.db"), "new").unwrap();
        fs::write(dir.join("restore-staged/media/new.jpg"), "new").unwrap();
        fs::create_dir_all(dir.join(UNPACKED)).unwrap();
        dir
    }

    #[test]
    fn startup_swap() -> Result<()> {
        let dir = library_with_staged_restore("swap");
        let aside = apply_staged(&dir.join("library.db"))?.expect("swapped");
        assert_eq!(fs::read_to_string(dir.join("library.db"))?, "new");
        assert_eq!(fs::read_to_string(dir.join("media/new.jpg"))?, "new");
        assert!(!dir.join("library.db-wal").exists() && !dir.join("media/old.jpg").exists());
        assert!(aside.file_name().unwrap().to_string_lossy().starts_with("before-restore-"));
        assert_eq!(fs::read_to_string(aside.join("library.db"))?, "old");
        assert_eq!(fs::read_to_string(aside.join("library.db-wal"))?, "old wal");
        assert_eq!(fs::read_to_string(aside.join("media/old.jpg"))?, "old");
        assert!(!dir.join(STAGED).exists() && !dir.join(UNPACKED).exists());
        // Nothing staged: nothing happens.
        assert_eq!(apply_staged(&dir.join("library.db"))?, None);
        assert_eq!(fs::read_to_string(dir.join("library.db"))?, "new");
        Ok(())
    }

    /// A backup of the database alone (a copy before an update, an automatic one beside the library) must not cost
    /// the library its backgrounds.
    #[test]
    fn a_restore_without_media_leaves_the_media_folder() -> Result<()> {
        let base = temp("nomedia");
        let db = library_with_media(&base)?;
        let (live, media) = (db.file().expect("a file"), tree(&db.media_dir()));
        let zip = base.join("database only.zip");
        Snapshot::take_file(&live, PathBuf::new())?.write_zip(&zip)?;
        db.save_song(&Song { title: "Added later".into(), lyrics: "x".into(), ..Song::default() })?;
        let unpacked = unpack(&zip, &library_dir(&db), db.schema_version()?)?;
        assert!(!unpacked.media && unpacked.missing.is_empty());
        unpacked.stage()?;
        drop(db);
        let aside = apply_staged(&live)?.expect("swapped");
        assert!(aside.join(DB_NAME).is_file() && !aside.join("media").exists());
        let db = Db::open(&live)?;
        assert_eq!((db.search_songs("")?.len(), tree(&db.media_dir())), (1, media));
        drop(db);
        Ok(())
    }

    /// Automatic backups beside the library: the database alone, and a damaged zip there is no media's problem.
    #[test]
    fn an_automatic_backup_beside_the_library_holds_no_media() -> Result<()> {
        let base = temp("auto-own");
        let db = library_with_media(&base)?;
        let live = db.file().expect("a file");
        let folder = make_own_folder(&live)?;
        assert_eq!(make_own_folder(&live)?, folder, "there already");
        let update = format!("{UPDATE_PREFIX}2020-01-01 0900.zip");
        for name in [update.clone(), format!("{AUTO_PREFIX}2020-01-01 0900.zip"), format!("{AUTO_PREFIX}2020-01-02 0900.zip")] {
            fs::write(folder.join(name), "damaged")?;
        }
        let written = Snapshot::take_file(&live, PathBuf::new())?.write_auto(&folder, 2)?;
        assert_eq!(written.unreadable, None);
        let zip = written.zip.file_name().unwrap().to_string_lossy().into_owned();
        let mut want = vec![update, format!("{AUTO_PREFIX}2020-01-02 0900.zip"), zip];
        want.sort();
        assert_eq!(own(&live), want, "the copy before an update isn't counted, and no media folder is made");
        let unpacked = unpack(&written.zip, &base, SCHEMA_VERSION)?;
        assert_eq!((unpacked.songs, unpacked.media), (1, false));
        drop(db);
        Ok(())
    }

    /// The zips in the app's own backup folder, sorted.
    fn own(library: &Path) -> Vec<String> {
        let mut names = file_names(&own_folder(library)).unwrap_or_default();
        names.sort();
        names
    }

    #[test]
    fn a_library_is_copied_before_its_schema_changes() -> Result<()> {
        for version in 1..SCHEMA_VERSION {
            let base = temp(&format!("update-{version}"));
            let library = base.join("live/library.db");
            let old = Db::open_at_version(&library, version)?;
            old.conn().query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
            old.add_songs_v1(&[Song { title: "Oceans".into(), lyrics: "You call me".into(), ..Song::default() }])?;
            // As after a crash: what was written last is only in the -wal file.
            assert!(fs::metadata(base.join("live/library.db-wal"))?.len() > 0);
            let db = open_library(&library, false)?;
            assert_eq!(db.schema_version()?, SCHEMA_VERSION);
            assert_eq!(own_backups(&library), Some(own_folder(&library)));
            let names = own(&library);
            assert!(names.len() == 1 && stamp(UPDATE_PREFIX, &names[0]).is_some(), "{names:?}");
            // The copy is the library as it was, and this version restores it.
            let unpacked = unpack(&own_folder(&library).join(&names[0]), &base, SCHEMA_VERSION)?;
            assert_eq!((version_of(&unpacked.root.join(DB_NAME))?, unpacked.songs, unpacked.media), (version, 1, false));
            // Nothing left to update: no further copy.
            drop((old, db));
            assert!(before_update(&library)?.is_none());
            assert_eq!(own(&library), names);
        }
        Ok(())
    }

    #[test]
    fn a_new_or_newer_library_is_not_copied() -> Result<()> {
        let base = temp("no-update");
        let library = base.join("live/library.db");
        drop(open_library(&library, false)?);
        assert!(!own_folder(&library).exists(), "a new library");
        drop(open_library(&library, false)?);
        assert!(!own_folder(&library).exists(), "a library of this version");
        Connection::open(&library)?.pragma_update(None, "user_version", SCHEMA_VERSION + 1)?;
        assert!(open_library(&library, false).err().expect("refused").downcast_ref::<crate::db::NewerLibrary>().is_some());
        assert!(!own_folder(&library).exists(), "a newer library");
        // An old one that a restore just put in: the backup it came from is the copy.
        let library = base.join("restored/library.db");
        drop(Db::open_at_version(&library, 1)?);
        assert_eq!(open_library(&library, true)?.schema_version()?, SCHEMA_VERSION);
        assert!(!own_folder(&library).exists(), "a restored library");
        fs::create_dir(own_folder(&library))?;
        assert_eq!(own_backups(&library), None, "an empty folder");
        Ok(())
    }

    #[test]
    fn copies_before_updates_are_pruned_by_name() -> Result<()> {
        let base = temp("update-prune");
        let library = base.join("library.db");
        drop(Db::open_at_version(&library, 1)?);
        let folder = own_folder(&library);
        fs::create_dir_all(&folder)?;
        let at = |stamp: &str| format!("{UPDATE_PREFIX}{stamp}.zip");
        // The clock was ahead once: those copies don't count, so a real one stays beside the copy made now.
        let later = [at("2098-01-01 0900"), at("2098-01-02 0900"), at("2098-01-03 0900"), at("2020-01-03 0900"), at("2020-01-02 0900")];
        let others = ["Worship Badi before update 2020-01-01 0900 copy.zip", "Worship Badi before update.zip", "notes.txt",
            "Worship Badi backup 2020-01-01 0900.zip", "Worship Badi before update 2020-01-05 0900.zip.12.partial"].map(String::from);
        let killed = [at("2020-01-02 0900") + ".4242.partial", at("2020-01-02 0900") + ".partial",
            "Worship Badi backup 2020-01-01 0900.zip.7.partial".into()];
        let foreign = ["film.mp4.partial".to_string(), "Worship Badi before update.zip.1.partial".into()];
        for name in later.iter().chain(&others).chain(&killed).chain(&foreign).chain([&at("2020-01-01 0900")]) {
            fs::write(folder.join(name), "x")?;
        }
        for name in killed.iter().chain(&foreign) {
            let old = std::time::SystemTime::now() - MIRROR_GRACE - Duration::from_secs(60);
            File::options().write(true).open(folder.join(name))?.set_modified(old)?;
        }
        let made = before_update(&library)?.expect("a copy").file_name().unwrap().to_string_lossy().into_owned();
        let mut want: Vec<String> = later.iter().chain(&others).chain(&foreign).cloned().chain([made]).collect();
        want.sort();
        assert_eq!(own(&library), want);
        Ok(())
    }

    #[test]
    fn a_copy_that_fails_never_stops_the_update() -> Result<()> {
        let base = temp("update-fails");
        let library = base.join("library.db");
        drop(Db::open_at_version(&library, 1)?);
        // Nowhere to write: a file where the folder goes.
        fs::write(own_folder(&library), "mine")?;
        assert!(before_update(&library).is_err());
        assert_eq!(open_library(&library, false)?.schema_version()?, SCHEMA_VERSION);
        assert_eq!(fs::read_to_string(own_folder(&library))?, "mine");
        // The zip can't be written: nothing half-written stays.
        let library = base.join("second/library.db");
        drop(Db::open_at_version(&library, 1)?);
        for minute in ["+0 minutes", "+1 minute"] {
            let zip = own_folder(&library).join(format!("{UPDATE_PREFIX}{}.zip", local_time_at(AUTO_STAMP, minute)));
            fs::create_dir_all(zip.join("in the way"))?;
        }
        assert!(before_update(&library).is_err());
        assert!(own(&library).iter().all(|n| !n.ends_with(".partial")), "{:?}", own(&library));
        assert_eq!(open_library(&library, false)?.schema_version()?, SCHEMA_VERSION);
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn startup_swap_rolls_back() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let dir = library_with_staged_restore("rollback");
        // A read-only staging folder: the old library moves aside, then the new one can't move in.
        fs::set_permissions(dir.join(STAGED), fs::Permissions::from_mode(0o555))?;
        let result = apply_staged(&dir.join("library.db"));
        fs::set_permissions(dir.join(STAGED), fs::Permissions::from_mode(0o755))?;
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(dir.join("library.db"))?, "old");
        assert_eq!(fs::read_to_string(dir.join("library.db-wal"))?, "old wal");
        assert_eq!(fs::read_to_string(dir.join("media/old.jpg"))?, "old");
        assert_eq!(fs::read_to_string(dir.join("restore-staged/library.db"))?, "new");
        let leftovers: Vec<_> = fs::read_dir(&*dir)?.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("before-restore")).collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        Ok(())
    }
}
