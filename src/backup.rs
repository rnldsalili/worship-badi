//! A restore is swapped in at the next start, before the database opens, so no file is ever replaced under an open
//! connection, whose stale -wal would corrupt the restored database.
use crate::db::{Db, SCHEMA_VERSION};
use anyhow::{Context, Result};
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

const DB_NAME: &str = "library.db";
const TOP: &str = "Worship Badi backup";
const STAGED: &str = "restore-staged";
const UNPACKED: &str = "restore-unpacked";
const SWAP: &str = "restore-swap.json";
/// Far beyond a church's media bin, short of what a forged zip could claim.
const MAX_BACKUP_BYTES: u64 = 1 << 40;
const MAX_BACKUP_ENTRIES: usize = 200_000;

const OWN_FOLDER: &str = "backups";
const UPDATE_PREFIX: &str = "Worship Badi before update ";
const KEEP_UPDATES: usize = 3;

const SNAPSHOT_PREFIX: &str = "worship-badi-backup-";

pub fn default_name() -> String {
    format!("Worship Badi backup {}.zip", today())
}

pub fn today() -> String {
    local_time("%Y-%m-%d")
}

/// Through SQLite's strftime, which knows the time zone.
pub(crate) fn local_time(format: &str) -> String {
    local_time_at(format, "+0 days")
}

fn local_time_at(format: &str, shift: &str) -> String {
    Connection::open_in_memory()
        .and_then(|c| c.query_row("SELECT strftime(?1, 'now', 'localtime', ?2)", [format, shift], |r| r.get(0)))
        .unwrap_or_default()
}

/// Pruning only ever deletes files named exactly `AUTO_PREFIX` + `AUTO_STAMP` + ".zip".
const AUTO_PREFIX: &str = "Worship Badi backup ";
const AUTO_STAMP: &str = "%Y-%m-%d %H%M";

/// None for a backup made with Back Up… ("Worship Badi backup 2026-12-12.zip"), which shares the prefix.
fn auto_stamp(name: &str) -> Option<&str> {
    stamp(AUTO_PREFIX, name)
}

fn stamp<'a>(prefix: &str, name: &'a str) -> Option<&'a str> {
    let stamp = name.strip_prefix(prefix)?.strip_suffix(".zip")?;
    let pattern = b"0000-00-00 0000";
    let fits = stamp.len() == pattern.len()
        && stamp.bytes().zip(pattern).all(|(c, &p)| if p == b'0' { c.is_ascii_digit() } else { c == p });
    fits.then_some(stamp)
}

/// One stamped after `now` doesn't count: from a day when the clock was ahead, it would stop backups until that date.
/// Stamps sort as text.
fn auto_due(names: &[String], since: &str, now: &str) -> bool {
    !names.iter().filter_map(|n| auto_stamp(n)).any(|stamp| stamp > since && stamp <= now)
}

/// Those stamped later than `now` (the clock was ahead) are left out: counted as the newest they would push out the
/// real ones.
fn old_zips<'a>(names: &'a [String], prefix: &str, keep: usize, now: &str) -> Vec<&'a str> {
    let mut zips: Vec<&str> =
        names.iter().map(String::as_str).filter(|n| stamp(prefix, n).is_some_and(|s| s <= now)).collect();
    zips.sort_unstable();
    zips.truncate(zips.len().saturating_sub(keep.max(1)));
    zips
}

/// Never `written`: after the clock was set back it sorts among the oldest.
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

/// Only once older than `MIRROR_GRACE`: a newer one may still be being written, by another computer too.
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

fn past_grace(meta: std::io::Result<std::fs::Metadata>) -> bool {
    meta.and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|age| age >= MIRROR_GRACE))
}

/// An error if any name can't be read (a share or a drive failing mid-listing): a partial listing would make pruning
/// delete what a backup not listed still needs.
fn file_names(dir: &Path) -> Result<Vec<String>> {
    let entries = std::fs::read_dir(dir).and_then(|e| e.collect::<std::io::Result<Vec<_>>>());
    let entries = entries.with_context(|| format!("can't open the backup folder {}", dir.display()))?;
    Ok(entries.into_iter().filter_map(|e| e.file_name().into_string().ok()).collect())
}

pub fn auto_backup_due(dir: &Path) -> Result<bool> {
    Ok(auto_due(&file_names(dir)?, &local_time_at(AUTO_STAMP, "-1 day"), &local_time(AUTO_STAMP)))
}

/// Always there to write to, with no permission to ask for.
pub fn own_folder(library: &Path) -> PathBuf {
    library.with_file_name(OWN_FOLDER)
}

pub fn own_backups(library: &Path) -> Option<PathBuf> {
    let dir = own_folder(library);
    file_names(&dir).is_ok_and(|names| names.iter().any(|n| n.ends_with(".zip"))).then_some(dir)
}

/// Only this folder is ever made: a folder the user chose may be on an unplugged drive.
pub fn make_own_folder(library: &Path) -> Result<PathBuf> {
    let dir = own_folder(library);
    match std::fs::create_dir(&dir) {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => Err(e).with_context(|| format!("can't create {}", dir.display())),
        _ => Ok(dir),
    }
}

fn version_of(library: &Path) -> Result<i32> {
    let conn = Connection::open_with_flags(library, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    Ok(conn.pragma_query_value(None, "user_version", |r| r.get(0))?)
}

/// `before_update` runs here, not in `Db::open`, which import threads call too. A failed copy is only logged: the
/// update is one transaction, and a service must not wait for a backup. A `restored` library is not copied again: a
/// few restores of old backups would push out the copy made before the real update.
pub fn open_library(library: &Path, restored: bool) -> Result<Db> {
    if emptied(library) {
        return Err(Emptied.into());
    }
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

/// SQLite's own word that a file's contents are wrong.
fn is_corrupt(e: &rusqlite::Error) -> bool {
    use rusqlite::ffi::{SQLITE_CORRUPT, SQLITE_NOTADB};
    e.sqlite_extended_error_code().is_some_and(|code| [SQLITE_CORRUPT, SQLITE_NOTADB].contains(&(code & 0xff)))
}

pub fn is_damage(e: &anyhow::Error) -> bool {
    e.chain().filter_map(|cause| cause.downcast_ref()).any(is_corrupt)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    Healthy,
    Damaged,
    /// It couldn't be checked, which says nothing about it.
    Unknown,
}

/// Whether SQLite finds the file consistent. A changed letter in a lyric it can't see.
fn health(conn: &Connection) -> Health {
    let found = conn.prepare("PRAGMA integrity_check(20)").and_then(|mut check| {
        let line = |r: &rusqlite::Row| Ok(String::from_utf8_lossy(r.get_ref(0)?.as_bytes()?).into_owned());
        check.query_map([], line)?.collect::<rusqlite::Result<Vec<_>>>()
    });
    match found {
        Ok(found) if found == ["ok"] => Health::Healthy,
        // FTS5's words for a check that failed for a reason other than damage, such as a lock.
        Ok(found) if found.iter().all(|line| line.starts_with("unable to validate")) => {
            log::warn!("can't check a library: {found:?}");
            Health::Unknown
        }
        Ok(found) => {
            log::error!("a library is damaged: {}", found[0]);
            Health::Damaged
        }
        Err(e) => {
            log::error!("the check of a library failed: {e}");
            // The general error is what a broken or missing search table gives the check.
            let broken = is_corrupt(&e) || e.sqlite_extended_error_code() == Some(rusqlite::ffi::SQLITE_ERROR);
            if broken { Health::Damaged } else { Health::Unknown }
        }
    }
}

/// A library file of no bytes where there was a library: SQLite would take it for a new one and delete its -wal.
#[derive(Debug)]
struct Emptied;

impl std::fmt::Display for Emptied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the library file is empty (0 bytes)")
    }
}

impl std::error::Error for Emptied {}

fn emptied(library: &Path) -> bool {
    let len = |path: &Path| std::fs::metadata(path).ok().filter(|m| m.is_file()).map(|m| m.len());
    let mut wal = library.as_os_str().to_owned();
    wal.push("-wal");
    len(library) == Some(0) && (own_backups(library).is_some() || len(Path::new(&wal)).is_some_and(|len| len > 0))
}

/// Whether a backup in the library's place could help when opening it gave `e`: not when the file is fine but newer,
/// in use, out of reach or on a full disk.
pub fn restore_helps(e: &anyhow::Error) -> bool {
    use rusqlite::{ErrorCode::*, ffi};
    if e.is::<HalfRestored>() || e.chain().any(|cause| cause.is::<crate::db::NewerLibrary>() || cause.is::<std::io::Error>()) {
        return false;
    }
    let Some(e) = e.chain().find_map(|cause| cause.downcast_ref::<rusqlite::Error>()?.sqlite_error()) else { return true };
    match e.code {
        DatabaseBusy | DatabaseLocked | FileLockingProtocolFailed | PermissionDenied | ReadOnly | CannotOpen | DiskFull
        | OutOfMemory | NoLargeFileSupport | AuthorizationForStatementDenied | OperationInterrupted => false,
        // A bad sector.
        SystemIoFailure => [ffi::SQLITE_IOERR_READ, ffi::SQLITE_IOERR_SHORT_READ, ffi::SQLITE_IOERR_CORRUPTFS].contains(&e.extended_code.get()),
        _ => true,
    }
}

fn disk_full(e: &anyhow::Error) -> bool {
    use rusqlite::{Error::SqliteFailure, ErrorCode};
    matches!(e.downcast_ref(), Some(SqliteFailure(e, _)) if e.code == ErrorCode::DiskFull)
}

/// The database alone: no migration touches media.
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

pub fn library_dir(db: &Db) -> PathBuf {
    db.media_dir().parent().map(Path::to_path_buf).unwrap_or_default()
}

/// Compressed already, or PCM audio (`wav`, `aif`), on which deflate saves little.
const STORED: &[&str] =
    &["mp4", "m4v", "mov", "m4a", "mp3", "aac", "wav", "aif", "aiff", "jpg", "jpeg", "png", "gif", "heic", "webp", "pdf", "zip"];

/// Bytes moved at a time in and out of zips: `io::copy`'s 8 KiB made a syscall pair per 8 KiB of video.
const BUFFER: usize = 1 << 20;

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

pub(crate) type ZipOut = ZipWriter<BufWriter<File>>;

/// Straight from where the files are, never through a temp copy. Give every folder an entry, so empty ones come back.
// Entries carry no modification time (1980-01-01): dates need the zip crate's `time` feature.
pub(crate) fn zip_to(zip: &Path, fill: impl FnOnce(&mut ZipOut) -> Result<()>) -> Result<()> {
    let mut writer = ZipWriter::new(BufWriter::with_capacity(BUFFER, File::create(zip)?));
    fill(&mut writer)?;
    let file = writer.finish()?.into_inner().map_err(|e| e.into_error())?;
    // On disk before the caller renames it into place.
    file.sync_all()?;
    Ok(())
}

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

/// `name` without a `/` at the end.
pub(crate) fn add_folder(writer: &mut ZipOut, name: &str) -> Result<()> {
    Ok(writer.add_directory(name, SimpleFileOptions::default())?)
}

/// Deflate level 2: zip's default 6 took twice as long for a library.db 7% smaller; level 1 was 42% bigger.
pub(crate) fn add_file(writer: &mut ZipOut, mut file: File, path: &Path, name: &str) -> Result<()> {
    if name.contains('\\') {
        let file_name = path.file_name().map_or_else(|| name.to_string(), |n| n.to_string_lossy().into_owned());
        return Err(crate::diag::user_error(t!(
            "Can't back up \"%{name}\" because its file name has a backslash (\\). Rename it and try again.",
            name = file_name
        )));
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

pub(crate) fn add_dir(writer: &mut ZipOut, dir: &Path, prefix: &str) -> Result<()> {
    list_dir(dir, prefix, &mut |name, path| match path {
        None => add_folder(writer, &name),
        Some(path) => {
            let file = File::open(path).with_context(|| format!("can't read {}", path.display()))?;
            add_file(writer, file, path, &name)
        }
    })
}

/// Sorted, a folder (no path) before what is in it.
fn list_dir(dir: &Path, prefix: &str, each: &mut impl FnMut(String, Option<&Path>) -> Result<()>) -> Result<()> {
    let mut entries = std::fs::read_dir(dir)
        .with_context(|| format!("can't read {}", dir.display()))?
        .collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_cached_key(|e| e.file_name());
    for entry in entries {
        let (path, name) = (entry.path(), format!("{prefix}{}", entry.file_name().to_string_lossy()));
        if name.contains('\\') {
            let file_name = path.file_name().map_or_else(|| name.clone(), |n| n.to_string_lossy().into_owned());
            return Err(crate::diag::user_error(t!(
                "Can't back up \"%{name}\" because its file name has a backslash (\\). Rename it and try again.",
                name = file_name
            )));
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

/// The caller deletes `into` on an error. Names are read as UTF-8 first (ditto doesn't flag them), then CP437. The
/// zip may come from anyone: a name that could land outside `into`, a link, or more than the caps (declared or
/// actually written) refuses it.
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

/// None for macOS metadata to skip.
pub(crate) type Entry = Option<(Vec<String>, bool)>;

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
        let name = entry.name()?;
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
    crate::diag::user_error(t!(
        "This file is too large to open safely (over %{size} or %{count} files).",
        size = size,
        count = max_entries
    ))
}

fn refused(name: &str) -> anyhow::Error {
    crate::diag::user_error(t!(
        "This file couldn't be opened because it contains an unsafe file path (%{name}).",
        name = name
    ))
}

fn entry_parts(name: &str) -> Result<Option<Vec<&str>>> {
    let parts: Vec<&str> = name.strip_suffix('/').unwrap_or(name).split('/').collect();
    if name.contains('\\') || parts.iter().any(|&p| p.is_empty() || p == "." || p == ".." || replaces_folder(p)) {
        return Err(refused(name));
    }
    let last = parts[parts.len() - 1];
    let mac = parts[0] == "__MACOSX" || last == ".DS_Store" || last.starts_with("._");
    Ok((!mac).then_some(parts))
}

/// Elsewhere it is a file name: a Mac's "A/V loop" is "A:V loop" on disk.
fn windows_drive(part: &str) -> bool {
    part.len() >= 2 && part.as_bytes()[0].is_ascii_alphabetic() && part.as_bytes()[1] == b':'
}

fn replaces_folder(part: &str) -> bool {
    let windows = std::path::MAIN_SEPARATOR == '\\';
    (windows && windows_drive(part)) || matches!(Path::new(part).components().next(), Some(std::path::Component::Prefix(_)))
}

fn partial_name(zip: &Path) -> PathBuf {
    zip.with_extension(format!("zip.{}.partial", std::process::id()))
}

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

/// Each media file once, under a name of its own (`is_object`), shared by every automatic backup whose `MEDIA_LIST`
/// names it.
pub const MIRROR: &str = "Worship Badi backup media";
/// Beside library.db in place of `media/`.
const MEDIA_LIST: &str = "media.json";
/// Most a media list may be: 200,000 files at well under 300 bytes each.
const MAX_MEDIA_LIST: u64 = 64 << 20;
/// A mirrored file no zip in the folder lists is deleted only once this old: a backup still being
/// written may list it, or one a sync app hasn't brought yet from another computer using the folder.
const MIRROR_GRACE: Duration = Duration::from_secs(2 * 24 * 60 * 60);

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct MediaList {
    /// Relative to the media folder with `/`; a folder before what is in it.
    folders: Vec<String>,
    files: Vec<Mirrored>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Mirrored {
    path: String,
    /// Bytes copied.
    size: u64,
    /// ms since 1970: with the path and size, how the next backup knows it is the same file.
    modified: Option<u64>,
    /// Its name in `MIRROR`.
    object: String,
    /// None in older lists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    crc: Option<u32>,
}

struct Crc<R> {
    from: R,
    hasher: crc32fast::Hasher,
    /// A copy's error came from its source, not its destination.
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

/// Safe on any file system.
fn is_object(name: &str) -> bool {
    name.len() == 16 && name.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn read_list(from: impl Read) -> Result<MediaList> {
    let list: MediaList = serde_json::from_reader(BufReader::new(from.take(MAX_MEDIA_LIST))).context("its media list is damaged")?;
    if let Some(bad) = list.files.iter().find(|f| !is_object(&f.object)) {
        return Err(refused(&bad.object));
    }
    Ok(list)
}

/// None for a backup holding its media itself.
fn media_list(zip: &Path) -> Result<Option<MediaList>> {
    let mut archive = ZipArchive::new(BufReader::new(File::open(zip)?))?;
    match archive.by_name(&format!("{TOP}/{MEDIA_LIST}")) {
        Ok(entry) => read_list(entry).map(Some),
        Err(zip::result::ZipError::FileNotFound) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Whatever its name: a renamed or copied automatic backup needs its media as much. "._" files are left out: the
/// companions macOS writes on exFAT, FAT and some shares end in ".zip" too, and are no zips.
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

/// Dated now when whole: another computer sharing the folder may not have this backup's zip yet, and prunes what is
/// past its grace period.
fn reuse(object: &Path, len: u64) -> bool {
    let touched = File::options().write(true).open(object).and_then(|f| match f.metadata()?.len() == len {
        true => f.set_modified(std::time::SystemTime::now()).map(|()| true),
        false => Ok(false),
    });
    touched.unwrap_or(false)
}

/// Nothing goes if the folder can't be listed in full or a zip can't be read, as it may list any; that zip's name is
/// returned, as no media file goes until it is fixed or moved away.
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

/// The same names checked and skipped, and the same caps, as unzipping a full backup's `media/`. Returns the files
/// left out (missing, unreadable, or not the bytes listed): never restored wrong.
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

fn read_only(library: &Path) -> Result<Connection> {
    Connection::open_with_flags(library, OpenFlags::SQLITE_OPEN_READ_ONLY).with_context(|| format!("can't open {}", library.display()))
}

/// `write_zip` finishes the backup on any thread.
pub struct Snapshot {
    tmp: PathBuf,
    /// Empty = the database alone.
    media: PathBuf,
    /// Automatic backups older than the ones to keep go once it is written.
    prunes: bool,
}

impl Snapshot {
    /// Through the app's connection, so on the main thread: for a library in memory, which has no file.
    pub fn take(db: &Db) -> Result<Snapshot> {
        Snapshot::new(db.media_dir(), |into| db.vacuum_into(into))
    }

    /// On any thread: WAL lets it read beside the app's connection, and it sees every change committed before it starts.
    pub fn take_file(library: &Path, media: PathBuf) -> Result<Snapshot> {
        let conn = read_only(library)?;
        Snapshot::new(media, |into| crate::db::vacuum_into(&conn, into))
    }

    /// `take_file` for an automatic backup, and how the library is. Checked before the copy, which hides
    /// some damage: it makes the indexes anew.
    pub fn take_auto(library: &Path, media: PathBuf) -> (Health, Result<Snapshot>) {
        let conn = match read_only(library) {
            Ok(conn) => conn,
            Err(e) => return (if is_damage(&e) { Health::Damaged } else { Health::Unknown }, Err(e)),
        };
        let mut health = health(&conn);
        let snapshot = Snapshot::new(media, |into| crate::db::vacuum_into(&conn, into));
        if snapshot.as_ref().is_err_and(is_damage) {
            health = Health::Damaged;
        }
        (health, snapshot.map(|mut snapshot| {
            snapshot.prunes = health == Health::Healthy;
            snapshot
        }))
    }

    fn new(media: PathBuf, copy: impl FnOnce(&Path) -> Result<()>) -> Result<Snapshot> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let tmp = std::env::temp_dir().join(format!("{SNAPSHOT_PREFIX}{}-{n}", std::process::id()));
        _ = std::fs::remove_dir_all(&tmp);
        let snapshot = Snapshot { tmp, media, prunes: true };
        std::fs::create_dir_all(&snapshot.tmp).context("can't create a temporary folder")?;
        // Never a raw copy: the live database's latest changes may still be in its -wal file.
        copy(&snapshot.tmp.join(DB_NAME))?;
        Ok(snapshot)
    }

    /// All inside `TOP`, as ditto's `--keepParent` made it.
    pub fn write_zip(self, zip: &Path) -> Result<()> {
        self.zip_with(zip, None)
    }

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

    /// Unless the library was found healthy it deletes no older backup: one of them may be the last good one.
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
        if self.prunes {
            prune_zips(dir, AUTO_PREFIX, keep, &zip);
        }
        let unreadable = prune_mirror(dir);
        Ok(Written { zip, unreadable })
    }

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

pub struct Written {
    pub zip: PathBuf,
    pub unreadable: Option<String>,
}

#[derive(Default)]
pub struct Unpacked {
    dir: PathBuf,
    /// The folder in `dir` holding library.db.
    root: PathBuf,
    pub songs: i64,
    /// Readable, but SQLite finds it inconsistent.
    pub damaged: bool,
    pub missing: Vec<String>,
    /// Without one the library's own stays (`apply_staged`).
    pub media: bool,
}

pub fn unpack(zip: &Path, library_dir: &Path, max_version: i32) -> Result<Unpacked> {
    // A folder of its own ("restore-unpacked 2" while another is there): a cancelled restore's copy
    // is deleted on another thread, maybe after this one unpacked.
    let dir = new_dir(library_dir, UNPACKED)?;
    let mut unpacked = Unpacked { root: dir.clone(), dir, songs: 0, damaged: false, missing: vec![], media: false };
    let zip_name = zip.file_name().map_or_else(|| zip.display().to_string(), |n| n.to_string_lossy().into_owned());
    unzip(zip, &unpacked.dir, MAX_BACKUP_BYTES, MAX_BACKUP_ENTRIES)
        .with_context(|| crate::diag::UserError(t!("Couldn't open \"%{file}\" as a backup file.", file = zip_name).into_owned()))?;
    unpacked.root = find_db(&unpacked.dir)
        .ok_or_else(|| crate::diag::user_error(t!("This isn't a Worship Badi backup file.")))?;
    (unpacked.songs, unpacked.damaged) = check(&unpacked.root.join(DB_NAME), max_version)?;
    // An automatic backup: its media from the mirror beside it, after the check, as it can be big.
    let list_file = unpacked.root.join(MEDIA_LIST);
    if list_file.is_file() {
        let list = read_list(File::open(&list_file)?)
            .with_context(|| crate::diag::UserError(t!("This backup file is damaged.").into_owned()))?;
        let mirror = zip.parent().unwrap_or(Path::new("")).join(MIRROR);
        unpacked.missing = restore_media(&list, &mirror, &unpacked.root.join("media"))?;
        std::fs::remove_file(&list_file)?;
    }
    unpacked.media = unpacked.root.join("media").is_dir();
    Ok(unpacked)
}

impl Unpacked {
    pub fn stage(self) -> Result<()> {
        let staged = self.dir.with_file_name(STAGED);
        let db = self.root.join(DB_NAME);
        // On the disk before it can replace a library: a power cut would leave an empty file in its place.
        File::options().write(true).open(&db).and_then(|f| f.sync_all()).with_context(|| format!("can't write {}", db.display()))?;
        _ = std::fs::remove_dir_all(&staged);
        rename_patiently(&self.root, &staged).with_context(|| format!("can't move the backup to {}", staged.display()))?;
        // After the move: where the restore before can't be deleted, its note still keeps it out.
        Swap::forget(self.dir.parent().unwrap_or(Path::new(""))).context("can't forget the last restore")
    }
}

impl Drop for Unpacked {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn find_db(dir: &Path) -> Option<PathBuf> {
    if dir.join(DB_NAME).is_file() {
        return Some(dir.to_path_buf());
    }
    let mut entries = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path());
    entries.find(|p| p.join(DB_NAME).is_file() && p.file_name() != Some(OsStr::new("__MACOSX")))
}

/// How many songs it holds, and whether it is damaged: no reason to refuse it, as it may be the only backup.
fn check(path: &Path, max_version: i32) -> Result<(i64, bool)> {
    let not_library = || crate::diag::UserError(t!("This backup file is damaged or not a Worship Badi backup.").into_owned());
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE).with_context(not_library)?;
    let version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).with_context(not_library)?;
    if version > max_version {
        return Err(crate::diag::user_error(t!(
            "This backup was made by a newer version of Worship Badi. Update the app, then restore it."
        )));
    }
    let songs = conn.query_row("SELECT COUNT(*) FROM songs", [], |r| r.get(0)).with_context(not_library)?;
    let damaged = health(&conn) == Health::Damaged;
    // Folds any -wal file that came with it into library.db, the one file staging moves.
    conn.query_row("PRAGMA journal_mode = DELETE", [], |_| Ok(())).with_context(not_library)?;
    Ok((songs, damaged))
}

/// How far a swap came, beside the library. Written before the first move, so a start after a kill can go on.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum Swap {
    /// The folder the current library goes to, by name, and whether the backup brings a media folder.
    Moving { aside: String, media: bool },
    /// It failed and everything went back: what is staged must never go in later, over newer work.
    Cancelled,
}

impl Swap {
    fn read(dir: &Path) -> Option<Swap> {
        serde_json::from_slice(&std::fs::read(dir.join(SWAP)).ok()?).ok()
    }

    fn write(&self, dir: &Path) -> Result<()> {
        let partial = dir.join(format!("{SWAP}.partial"));
        let mut file = File::create(&partial)?;
        file.write_all(&serde_json::to_vec(self)?)?;
        file.sync_all()?;
        drop(file);
        rename_patiently(&partial, &dir.join(SWAP)).context("can't note how far the restore is")
    }

    fn forget(dir: &Path) -> std::io::Result<()> {
        match std::fs::remove_file(dir.join(SWAP)) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

/// A swap failed and couldn't be taken back: the library is in pieces, and nothing may open or create one.
#[derive(Debug)]
pub struct HalfRestored {
    pub aside: PathBuf,
}

impl std::fmt::Display for HalfRestored {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a restore stopped halfway, with the library's files in {}", self.aside.display())
    }
}

/// A few tries: on Windows a virus scanner may hold a file for a moment.
fn rename_patiently(from: &Path, to: &Path) -> std::io::Result<()> {
    for wait in [100, 200, 400, 800] {
        match std::fs::rename(from, to) {
            Err(_) => std::thread::sleep(Duration::from_millis(wait)),
            Ok(()) => return Ok(()),
        }
    }
    std::fs::rename(from, to)
}

type Rename<'a> = &'a mut dyn FnMut(&Path, &Path) -> std::io::Result<()>;

/// Before the library at `db` is opened: puts a staged backup in its place, and says where the library it replaced is.
/// An error of `HalfRestored`: the library must not be opened. Any other: the library is as it was, and the staged copy
/// is given up.
pub fn apply_staged(db: &Path) -> Result<Option<PathBuf>> {
    swap_in(db, &mut rename_patiently)
}

/// A share may report a rename that took effect as failed.
fn moved_by(renamed: std::io::Result<()>, from: &Path, to: &Path) -> std::io::Result<()> {
    renamed.or_else(|e| if !there(from) && there(to) { Ok(()) } else { Err(e) })
}

/// A link to a drive that is away counts too.
fn there(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn library_files(db: &Path) -> Result<[String; 4]> {
    let name = db.file_name().context("the library path has no file name")?.to_string_lossy();
    Ok(["", "-wal", "-shm", "-journal"].map(|end| format!("{name}{end}")))
}

/// The staged library.db goes in last: while it is staged the swap isn't done, a library in place is the old one, and a
/// media folder in place is the old one unless the staged one has gone. So whatever moved before a kill, going on is right.
fn swap_in(db: &Path, rename: Rename) -> Result<Option<PathBuf>> {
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
    let begun = Swap::read(dir);
    if begun == Some(Swap::Cancelled) {
        discard(dir);
        return Ok(None);
    }
    if !staged.join(DB_NAME).is_file() {
        let Some(Swap::Moving { aside, media }) = begun else { return Ok(None) };
        let aside = dir.join(aside);
        // Killed after the last move. Without a library in place the staged one was taken away by hand.
        if there(db) {
            discard(dir);
            return Ok(Some(aside));
        }
        return Err(take_back(db, &aside, media, rename, anyhow::anyhow!("the staged backup is gone")));
    }
    let files = library_files(db)?;
    let (aside, media) = match begun {
        // A name in both places: someone put a file back by hand. The next folder is for that one.
        Some(Swap::Moving { aside, media })
            if !files.iter().any(|name| there(&dir.join(name)) && there(&dir.join(&aside).join(name)))
                && !(there(&staged.join("media")) && there(&dir.join("media")) && there(&dir.join(&aside).join("media"))) =>
        {
            (aside, media)
        }
        _ => {
            let name = format!("before-restore-{}", local_time("%Y-%m-%d %H.%M.%S"));
            let mut names = (1..).map(|n| if n == 1 { name.clone() } else { format!("{name} {n}") });
            let aside = names.find(|name| !there(&dir.join(name))).unwrap_or(name.clone());
            let media = staged.join("media").is_dir();
            if let Err(e) = (Swap::Moving { aside: aside.clone(), media }).write(dir) {
                discard(dir);
                return Err(e);
            }
            (aside, media)
        }
    };
    let aside = dir.join(aside);
    let mut moves = vec![];
    if staged.join("media").is_dir() {
        moves.push((dir.join("media"), aside.join("media")));
        moves.push((staged.join("media"), dir.join("media")));
    }
    moves.extend(files.iter().map(|name| (dir.join(name), aside.join(name))));
    moves.push((staged.join(DB_NAME), db.to_path_buf()));
    let moved = std::fs::create_dir_all(&aside).with_context(|| format!("can't create {}", aside.display())).and_then(|()| {
        for (from, to) in moves.iter().filter(|(from, _)| there(from)) {
            moved_by(rename(from, to), from, to).with_context(|| format!("can't move {} to {}", from.display(), to.display()))?;
        }
        Ok(())
    });
    if let Err(e) = moved {
        return Err(take_back(db, &aside, media, rename, e));
    }
    discard(dir);
    Ok(Some(aside))
}

/// Everything a swap moved, whichever run did, goes back. The error to give for `why` it failed.
fn take_back(db: &Path, aside: &Path, media: bool, rename: Rename, why: anyhow::Error) -> anyhow::Error {
    let dir = db.parent().unwrap_or(Path::new(""));
    let staged = dir.join(STAGED);
    let mut back = || -> Result<()> {
        let mut moves = vec![];
        // Only with the old one still aside: else the one in place may be the old one, back already.
        if media && !there(&staged.join("media")) && there(&dir.join("media")) && there(&aside.join("media")) {
            std::fs::create_dir_all(&staged)?;
            moves.push((dir.join("media"), staged.join("media")));
        }
        // library.db last: in place with nothing staged, it says that the swap is over.
        let names = ["media".into()].into_iter().chain(library_files(db)?.into_iter().rev());
        moves.extend(names.map(|name| (aside.join(&name), dir.join(&name))));
        for (from, to) in moves.iter().filter(|(from, _)| there(from)) {
            anyhow::ensure!(!there(to), "{} is in the way", to.display());
            moved_by(rename(from, to), from, to).with_context(|| format!("can't move {} back to {}", from.display(), to.display()))?;
        }
        Ok(())
    };
    if let Err(e) = back() {
        log::error!("restore: {e:#}");
        return why.context(HalfRestored { aside: aside.to_path_buf() });
    }
    // Only if it is empty.
    _ = std::fs::remove_dir(aside);
    discard(dir);
    why
}

/// Of a swap that is over, done or taken back. The staged copy may be held open: then the note keeps it out until a
/// later start can delete it.
fn discard(dir: &Path) {
    let staged = dir.join(STAGED);
    if there(&staged.join(DB_NAME))
        && let Err(e) = Swap::Cancelled.write(dir)
    {
        log::error!("restore: can't note that it is given up: {e:#}");
    }
    match std::fs::remove_dir_all(&staged) {
        Err(e) if e.kind() != ErrorKind::NotFound => log::error!("restore: can't delete {}: {e}", staged.display()),
        _ => {}
    }
    if !there(&staged.join(DB_NAME))
        && let Err(e) = Swap::forget(dir)
    {
        log::error!("restore: can't delete {SWAP}: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Song;
    use crate::package::TempDir;
    use std::fs;

    fn temp(name: &str) -> TempDir {
        TempDir::new(&format!("backup-test-{name}")).unwrap()
    }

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
        let own = db.add_window_picture("Hills", b"a window's picture")?;
        db.set_setting("window_background", &format!("own:{own}"))?;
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
        assert_eq!(staged.window_picture(own)?.as_deref(), Some(&b"a window's picture"[..]));
        assert_eq!(staged.setting("window_background")?, Some(format!("own:{own}")));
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
        assert!(err.to_string().contains("isn't a Worship Badi backup"), "{err:#}");
        fs::write(folder.join(DB_NAME), "not sqlite")?;
        let err = unpack(&zip(&folder), &base, 4).err().expect("refused");
        assert!(err.to_string().contains("damaged or not a Worship Badi backup"), "{err:#}");
        fs::remove_file(folder.join(DB_NAME))?;
        Connection::open(folder.join(DB_NAME))?.execute_batch("CREATE TABLE other (x);")?;
        assert!(unpack(&zip(&folder), &base, 4).is_err());
        assert!(unpack(&folder.join("readme.txt"), &base, 4).is_err());
        assert!(!base.join(UNPACKED).exists());
        Ok(())
    }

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
        let archive = ZipArchive::new(File::open(&zip)?)?;
        let names = archive.file_names().collect::<std::result::Result<Vec<_>, _>>()?;
        assert!(names.iter().any(|n| n == "Worship Badi backup/media/찬양.mp4") && names.iter().any(|n| n == "Worship Badi backup/"), "{names:?}");
        unzip(&zip, &base.join("out"), 1 << 20, 100)?;
        assert_eq!(tree(&base.join("out/Worship Badi backup")), tree(&src));
        zip_dir(&src, false, &zip)?;
        unzip(&zip, &base.join("flat"), 1 << 20, 100)?;
        assert_eq!(tree(&base.join("flat")), tree(&src));
        Ok(())
    }

    fn layout(zip: &Path) -> Vec<(String, bool)> {
        let mut archive = ZipArchive::new(File::open(zip).unwrap()).unwrap();
        let mut layout = vec![];
        for i in 0..archive.len() {
            let entry = archive.by_index_raw(i).unwrap();
            layout.push((entry.name().unwrap().into_owned(), entry.compression() == CompressionMethod::Stored));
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
            assert!(e.to_string().contains("unsafe file path"), "{name}: {e:#}");
            assert!(!base.join("out").exists(), "{name}");
        }
        crafted(&zip, &[("ok.txt", Some(b"fine")), ("media/hosts.jpg", None)]);
        let e = unzip(&zip, &base.join("out"), 1 << 20, 100).unwrap_err();
        assert!(e.to_string().contains("unsafe file path"), "{e:#}");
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
            assert!(e.to_string().contains("too large to open safely"), "{e:#}");
            assert!(!out.exists());
        }
        unzip(&zip, &out, 1200, 2).unwrap();
        // A header that lies: the central directory says 1 byte, the data unpacks to 600: zip stops there.
        let mut bytes = fs::read(&zip).unwrap();
        let central = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        bytes[central + 24..central + 28].copy_from_slice(&1u32.to_le_bytes());
        fs::write(&zip, bytes).unwrap();
        fs::remove_dir_all(&out).unwrap();
        let e = unzip(&zip, &out, 1000, 10).unwrap_err();
        assert!(format!("{e:#}").contains("larger than its declared"), "{e:#}");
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
        assert_eq!(old_zips(0).len(), 3);
        assert!(!old_zips(0).contains(&"Worship Badi backup 2026-12-12 0930.zip"));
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

    fn auto_at(db: &Db, folder: &Path, stamp: &str) -> PathBuf {
        let zip = snapshot(db).write_auto(folder, 2).unwrap().zip;
        let named = folder.join(format!("{AUTO_PREFIX}{stamp}.zip"));
        fs::rename(&zip, &named).unwrap();
        named
    }

    fn mirrored(folder: &Path) -> Vec<String> {
        let mut names = file_names(&folder.join(MIRROR)).unwrap();
        names.sort();
        names
    }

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
        let full = base.join("full.zip");
        Snapshot::take(&db)?.write_zip(&full)?;
        assert!(layout(&full).iter().any(|(n, _)| n.ends_with("찬양.mp4")));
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
        let old = folder.join(format!("{AUTO_PREFIX}2020-01-01 0900.zip"));
        snapshot(&db).write_zip(&old)?;
        let new = snapshot(&db).write_auto(&folder, 10)?.zip;
        fs::remove_dir_all(folder.join(MIRROR))?;
        let unpacked = unpack(&old, &base, db.schema_version()?)?;
        assert_eq!(fs::read(unpacked.root.join("media/Dawn.JPG"))?, b"jpeg");
        drop(unpacked);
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
        fs::write(folder.join(MIRROR).join("notes.txt"), "mine")?;
        age_mirror(&folder);
        fs::write(folder.join(MIRROR).join("0123456789abcdef"), "a backup being written lists it")?;
        fs::write(folder.join(MIRROR).join("fedcba9876543210.partial"), "left by a crash")?;
        File::options().write(true).open(folder.join(MIRROR).join("fedcba9876543210.partial"))?
            .set_modified(std::time::SystemTime::now() - MIRROR_GRACE - Duration::from_secs(60))?;

        let first_bytes = fs::read(&first)?;
        fs::write(&first, "damaged")?;
        snapshot(&db).write_auto(&folder, 3)?;
        assert_eq!(mirrored(&folder).len(), with_dawn.len() + 4);
        fs::write(&first, first_bytes)?;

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
        fs::write(db.media_dir().join("a new one.jpg"), b"new")?;
        fs::write(db.media_dir().join("zz unreadable.jpg"), b"locked")?;
        fs::set_permissions(db.media_dir().join("zz unreadable.jpg"), fs::Permissions::from_mode(0o000))?;
        assert!(snapshot(&db).write_auto(&folder, 1).is_err());
        whole(&file_names(&folder)?);
        fs::set_permissions(db.media_dir().join("zz unreadable.jpg"), fs::Permissions::from_mode(0o644))?;

        // The zip can't be written: a folder where its .partial goes.
        let blocked: Vec<PathBuf> = ["+0 minutes", "+1 minute"].iter()
            .map(|m| partial_name(&folder.join(format!("{AUTO_PREFIX}{}.zip", local_time_at(AUTO_STAMP, m))))).collect();
        for dir in &blocked {
            fs::create_dir_all(dir)?;
        }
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
            assert!(format!("{e:#}").contains("unsafe file path"), "{path} {object}: {e:#}");
            assert!(!base.join(UNPACKED).exists());
        }
        drop(db);
        Ok(())
    }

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
        assert_eq!(apply_staged(&dir.join("library.db"))?, None);
        assert_eq!(fs::read_to_string(dir.join("library.db"))?, "new");
        Ok(())
    }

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
            let unpacked = unpack(&own_folder(&library).join(&names[0]), &base, SCHEMA_VERSION)?;
            assert_eq!((version_of(&unpacked.root.join(DB_NAME))?, unpacked.songs, unpacked.media), (version, 1, false));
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
        fs::write(own_folder(&library), "mine")?;
        assert!(before_update(&library).is_err());
        assert_eq!(open_library(&library, false)?.schema_version()?, SCHEMA_VERSION);
        assert_eq!(fs::read_to_string(own_folder(&library))?, "mine");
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
        // What couldn't be deleted then stays out, and goes at the next start.
        assert!(result.is_err_and(|e| !e.is::<HalfRestored>()) && dir.join("restore-staged/library.db").exists());
        fs::set_permissions(dir.join(STAGED), fs::Permissions::from_mode(0o755))?;
        assert_eq!(apply_staged(&dir.join("library.db"))?, None);
        assert!(!dir.join(STAGED).exists() && !dir.join(SWAP).exists());
        assert_eq!(fs::read_to_string(dir.join("library.db"))?, "old");
        assert_eq!(fs::read_to_string(dir.join("library.db-wal"))?, "old wal");
        assert_eq!(fs::read_to_string(dir.join("media/old.jpg"))?, "old");
        let leftovers: Vec<_> = fs::read_dir(&*dir)?.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("before-restore")).collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        Ok(())
    }

    /// Every file of the library and of what was put aside, without the staged copy.
    fn swapped_files(dir: &Path) -> Vec<(String, String)> {
        let mut files: Vec<_> = tree(dir)
            .into_iter()
            .filter_map(|(name, bytes)| Some((name, String::from_utf8(bytes?).unwrap())))
            .map(|(name, text)| match name.split_once('/') {
                Some((aside, rest)) if aside.starts_with("before-restore-") => (format!("aside/{rest}"), text),
                _ => (name, text),
            })
            .collect();
        files.sort();
        files
    }

    fn old_files(under: &str) -> Vec<(String, String)> {
        [("library.db", "old"), ("library.db-wal", "old wal"), ("media/old.jpg", "old")]
            .map(|(name, text)| (format!("{under}{name}"), text.to_owned()))
            .to_vec()
    }

    fn new_files() -> Vec<(String, String)> {
        let mut files = old_files("aside/");
        files.extend([("library.db", "new"), ("media/new.jpg", "new")].map(|(name, text)| (name.to_owned(), text.to_owned())));
        files.sort();
        files
    }

    /// The renames of a swap up to `kill`, after which the app is gone; those in `fail` don't work.
    fn swap_until(db: &Path, fail: std::ops::Range<usize>, kill: usize) -> Option<Result<Option<PathBuf>>> {
        let mut n = 0;
        let mut step = |from: &Path, to: &Path| {
            if n == kill {
                std::panic::resume_unwind(Box::new("killed"));
            }
            n += 1;
            if fail.contains(&(n - 1)) { Err(std::io::Error::other("held")) } else { fs::rename(from, to) }
        };
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| swap_in(db, &mut step))).ok()
    }

    /// library.db, its -wal and the media folder go aside; the new media folder and library.db come in.
    const MOVES: usize = 5;

    #[test]
    fn a_swap_goes_on_after_a_kill_at_any_move() {
        for first in 0..MOVES {
            for second in 0..=MOVES {
                let dir = library_with_staged_restore(&format!("kill-{first}-{second}"));
                let db = dir.join("library.db");
                assert!(swap_until(&db, 0..0, first).is_none(), "killed");
                let done = swap_until(&db, 0..0, second);
                assert_eq!(done.is_none(), first + second < MOVES);
                let aside = done.unwrap_or_else(|| apply_staged(&db)).unwrap().expect("swapped");
                assert_eq!(swapped_files(&dir), new_files(), "killed after {first}, then after {second}");
                assert!(aside.join("library.db").is_file());
                assert_eq!(apply_staged(&db).unwrap(), None);
            }
        }
        // Killed after the last move, before the tidying: the last changes to the library since stay.
        let dir = library_with_staged_restore("kill-tidying");
        let db = dir.join("library.db");
        let aside = apply_staged(&db).unwrap().unwrap();
        let name = aside.file_name().unwrap().to_string_lossy().into_owned();
        Swap::Moving { aside: name, media: true }.write(&dir).unwrap();
        fs::create_dir(dir.join(STAGED)).unwrap();
        assert_eq!(apply_staged(&db).unwrap(), Some(aside));
        assert_eq!(swapped_files(&dir), new_files());
    }

    #[test]
    fn a_failed_swap_is_taken_back_and_given_up() {
        for fail in 0..MOVES {
            let dir = library_with_staged_restore(&format!("fail-{fail}"));
            let db = dir.join("library.db");
            let error = swap_until(&db, fail..fail + 1, usize::MAX).unwrap().unwrap_err();
            assert!(!error.is::<HalfRestored>(), "{error:#}");
            assert_eq!(swapped_files(&dir), old_files(""), "move {fail}");
            fs::write(&db, "written since").unwrap();
            assert_eq!(apply_staged(&db).unwrap(), None);
            assert_eq!(fs::read_to_string(&db).unwrap(), "written since");
        }
    }

    #[test]
    fn a_swap_that_can_not_be_taken_back_keeps_everything_and_ends_later() {
        for fail in 1..MOVES {
            // The way back fails at its first move, or later.
            for back in 0..fail {
                let dir = library_with_staged_restore(&format!("stuck-{fail}-{back}"));
                let db = dir.join("library.db");
                let mut n = 0;
                let error = swap_in(&db, &mut |from, to| {
                    n += 1;
                    if n == fail + 1 || n >= fail + 2 + back { Err(std::io::Error::other("held")) } else { fs::rename(from, to) }
                });
                let error = error.unwrap_err();
                assert!(error.is::<HalfRestored>() && !restore_helps(&error), "{error:#}");
                let kept = tree(&dir).iter().filter(|(name, bytes)| name != SWAP && bytes.is_some()).count();
                assert_eq!(kept, 5, "nothing is lost");
                apply_staged(&db).unwrap().expect("swapped");
                assert_eq!(swapped_files(&dir), new_files(), "stuck at {fail}, back at {back}");
            }
        }
    }

    #[test]
    fn a_move_that_worked_but_reports_an_error_counts() {
        for lie in 0..MOVES {
            let dir = library_with_staged_restore(&format!("lie-{lie}"));
            let mut n = 0;
            let swapped = swap_in(&dir.join("library.db"), &mut |from, to| {
                n += 1;
                fs::rename(from, to).and(if n == lie + 1 { Err(std::io::Error::other("lost answer")) } else { Ok(()) })
            });
            assert!(swapped.unwrap().is_some());
            assert_eq!(swapped_files(&dir), new_files(), "move {lie}");
        }
    }

    #[test]
    fn a_library_is_taken_back_whole_when_the_staged_backup_vanishes() {
        // Three files to take back.
        for kill in 0..3 {
            let dir = library_with_staged_restore(&format!("vanished-{kill}"));
            let db = dir.join("library.db");
            // The old files are aside, nothing new is in.
            assert!(swap_until(&db, 0..0, 1).is_none());
            fs::remove_dir_all(dir.join(STAGED).join("media")).unwrap();
            assert!(swap_until(&db, 0..0, 2).is_none());
            fs::remove_dir_all(dir.join(STAGED)).unwrap();
            assert!(swap_until(&db, 0..0, kill).is_none(), "killed on the way back");
            assert!(!db.exists(), "library.db comes last");
            assert!(apply_staged(&db).is_err_and(|e| !e.is::<HalfRestored>()));
            assert_eq!(swapped_files(&dir), old_files(""), "killed after {kill}");
        }
    }

    #[test]
    fn a_restore_that_can_not_be_staged_leaves_the_given_up_one_out() -> Result<()> {
        let dir = temp("stage-blocked");
        Swap::Cancelled.write(&dir)?;
        // In the way as a folder held open would be.
        fs::write(dir.join(STAGED), "held")?;
        let mut unpacked = Unpacked::default();
        (unpacked.dir, unpacked.root) = (dir.join(UNPACKED), dir.join(UNPACKED));
        fs::create_dir(&unpacked.dir)?;
        fs::write(unpacked.root.join(DB_NAME), "new")?;
        assert!(unpacked.stage().is_err());
        assert_eq!(Swap::read(&dir), Some(Swap::Cancelled));
        Ok(())
    }

    #[test]
    fn an_emptied_library_is_not_a_new_one() -> Result<()> {
        // Nothing says there was a library: as for a file that isn't there.
        let base = temp("emptied-new");
        let library = base.join(DB_NAME);
        fs::write(&library, "")?;
        fs::write(base.join("library.db-wal"), "")?;
        assert_eq!(open_library(&library, false)?.search_songs("")?.len(), 0);
        // Its last changes are in the -wal, which SQLite would delete.
        let base = temp("emptied-wal");
        let library = base.join(DB_NAME);
        fs::write(&library, "")?;
        fs::write(base.join("library.db-wal"), "last changes")?;
        let error = open_library(&library, false).err().expect("emptied");
        assert!(restore_helps(&error), "{error:#}");
        assert_eq!(fs::read(base.join("library.db-wal"))?, b"last changes");
        // It has backups.
        fs::remove_file(base.join("library.db-wal"))?;
        fs::write(make_own_folder(&library)?.join(format!("{AUTO_PREFIX}2020-01-01 0900.zip")), "zip")?;
        assert!(open_library(&library, false).is_err());
        assert_eq!(fs::metadata(&library)?.len(), 0);
        // A missing file is no damage.
        fs::remove_file(&library)?;
        assert_eq!(open_library(&library, false)?.search_songs("")?.len(), 0);
        Ok(())
    }

    /// Closed, so all of it is in the one file, and big enough that every table has pages of its own.
    fn library_to_damage(base: &Path) -> PathBuf {
        let library = base.join("live/library.db");
        let db = Db::open(&library).unwrap();
        let songs: Vec<Song> = (0..300)
            .map(|n| Song { title: format!("Song {n:03}"), lyrics: format!("Line {n} of praise\n").repeat(20), ..Song::default() })
            .collect();
        db.add_songs(&songs).unwrap();
        drop(db);
        assert!(!base.join("live/library.db-wal").exists());
        library
    }

    fn wipe_page_of(library: &Path, name: &str) {
        let conn = Connection::open(library).unwrap();
        let page: i64 = conn.query_row("SELECT rootpage FROM sqlite_master WHERE name = ?1", [name], |r| r.get(0)).unwrap();
        let size: i64 = conn.query_row("PRAGMA page_size", [], |r| r.get(0)).unwrap();
        drop(conn);
        let mut bytes = fs::read(library).unwrap();
        bytes[((page - 1) * size) as usize..(page * size) as usize].fill(0);
        fs::write(library, bytes).unwrap();
    }

    fn garbage_header(library: &Path) {
        let mut bytes = fs::read(library).unwrap();
        bytes[..100].fill(b'?');
        fs::write(library, bytes).unwrap();
    }

    fn truncated(library: &Path) {
        let len = fs::metadata(library).unwrap().len();
        File::options().write(true).open(library).unwrap().set_len(len / 2).unwrap();
    }

    /// A song the index of titles doesn't know.
    fn index_behind(library: &Path) {
        let conn = Connection::open(library).unwrap();
        conn.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_DEFENSIVE, false).unwrap();
        conn.execute_batch(
            "PRAGMA writable_schema = ON;
             CREATE TABLE kept AS SELECT * FROM sqlite_master WHERE name = 'songs_by_title';
             DELETE FROM sqlite_master WHERE name = 'songs_by_title';",
        )
        .unwrap();
        drop(conn);
        let conn = Connection::open(library).unwrap();
        conn.execute_batch(
            "INSERT INTO songs (title, lyrics) VALUES ('Unindexed', 'x');
             PRAGMA writable_schema = ON;
             INSERT INTO sqlite_master SELECT * FROM kept;
             DROP TABLE kept;",
        )
        .unwrap();
    }

    fn damaged_search(library: &Path) {
        let conn = Connection::open(library).unwrap();
        // 1 and 10 are the index's own records; the rest are its words.
        let changed = conn.execute("UPDATE songs_fts_data SET block = zeroblob(length(block)) WHERE id > 10", []).unwrap();
        assert!(changed > 0);
    }

    fn search_settings_gone(library: &Path) {
        break_search(library, "DELETE FROM songs_fts_config");
    }

    fn search_table_gone(library: &Path) {
        break_search(library, "DROP TABLE songs_fts_config");
    }

    fn break_search(library: &Path, sql: &str) {
        let conn = Connection::open(library).unwrap();
        conn.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_DEFENSIVE, false).unwrap();
        conn.execute_batch(sql).unwrap();
    }

    fn check_of(library: &Path) -> Health {
        health(&read_only(library).unwrap())
    }

    #[test]
    fn damage_is_told_from_a_healthy_library() {
        type Damage = fn(&Path);
        // Whether SQLite can still copy it.
        let ways: [(&str, Damage, bool); 8] = [
            ("header", garbage_header, false),
            ("truncated", truncated, false),
            ("songs page", |l| wipe_page_of(l, "songs"), false),
            ("index page", |l| wipe_page_of(l, "songs_by_title"), false),
            ("index", index_behind, true),
            ("search", damaged_search, true),
            ("search settings", search_settings_gone, true),
            ("search table", search_table_gone, true),
        ];
        for (name, damage, copies) in ways {
            let base = temp(&format!("damage-{}", name.replace(' ', "-")));
            let library = library_to_damage(&base);
            assert_eq!(check_of(&library), Health::Healthy, "{name}: before");
            damage(&library);
            assert_eq!(check_of(&library), Health::Damaged, "{name}");
            let before = fs::read(&library).unwrap();
            let (health, snapshot) = Snapshot::take_auto(&library, PathBuf::new());
            assert_eq!((health, snapshot.is_ok()), (Health::Damaged, copies), "{name}: {:?}", snapshot.err());
            assert!(fs::read(&library).unwrap() == before, "{name}: only read");
        }
    }

    #[test]
    fn healthy_libraries_of_every_version_pass() -> Result<()> {
        for version in 1..=SCHEMA_VERSION {
            let base = temp(&format!("healthy-{version}"));
            let library = base.join("library.db");
            let db = Db::open_at_version(&library, version)?;
            db.conn().query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
            let song = |n: usize| Song { title: format!("Song {n}"), lyrics: "You call me".into(), ..Song::default() };
            db.add_songs_v1(&(0..50).map(song).collect::<Vec<_>>())?;
            assert_eq!(check_of(&library), Health::Healthy, "version {version}");
            let (health, snapshot) = Snapshot::take_auto(&library, PathBuf::new());
            assert_eq!((health, check_of(&snapshot?.tmp.join(DB_NAME))), (Health::Healthy, Health::Healthy), "version {version}: its copy");
            drop(db);
            // Its deleted and changed songs leave marks in the full-text index.
            let db = Db::open(&library)?;
            for song in db.search_songs("")?.into_iter().take(20) {
                db.delete_song(song.id)?;
            }
            assert_eq!(check_of(&library), Health::Healthy, "version {version}, updated and edited");
        }
        Ok(())
    }

    #[test]
    fn a_library_in_use_is_not_damaged() -> Result<()> {
        let base = temp("in-use");
        let library = library_to_damage(&base);
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        let file = library.clone();
        let writer = std::thread::spawn(move || {
            let db = Db::open(&file).unwrap();
            let mut n = 0;
            while stopped.try_recv().is_err() {
                db.save_song(&Song { title: format!("New {n}"), lyrics: "praise".into(), ..Song::default() }).unwrap();
                n += 1;
            }
            n
        });
        for _ in 0..10 {
            let (health, snapshot) = Snapshot::take_auto(&library, PathBuf::new());
            assert!(health == Health::Healthy && snapshot.is_ok());
        }
        stop.send(())?;
        assert!(writer.join().unwrap() > 0);
        // Locked whole, as by another program: it can't be looked at, which says nothing about it.
        let conn = Connection::open(&library)?;
        conn.query_row("PRAGMA journal_mode = DELETE", [], |_| Ok(()))?;
        conn.execute_batch("BEGIN EXCLUSIVE")?;
        let other = read_only(&library)?;
        other.busy_timeout(Duration::ZERO)?;
        assert_eq!(health(&other), Health::Unknown);
        let busy = version_of_now(&other).unwrap_err();
        assert!(!is_damage(&busy) && !restore_helps(&busy), "{busy:#}");
        Ok(())
    }

    fn version_of_now(conn: &Connection) -> Result<i32> {
        Ok(conn.pragma_query_value(None, "user_version", |r| r.get(0))?)
    }

    #[test]
    fn a_damaged_library_deletes_no_older_backup() -> Result<()> {
        let base = temp("damaged-prune");
        let library = library_to_damage(&base);
        let folder = make_own_folder(&library)?;
        for day in 1..=5 {
            fs::write(folder.join(format!("{AUTO_PREFIX}2020-01-0{day} 0900.zip")), "older")?;
        }
        // Not checked is not healthy.
        let mut unchecked = Snapshot::take_file(&library, PathBuf::new())?;
        unchecked.prunes = false;
        fs::remove_file(unchecked.write_auto(&folder, 2)?.zip)?;
        assert_eq!(own(&library).len(), 5);
        damaged_search(&library);
        let (health, snapshot) = Snapshot::take_auto(&library, PathBuf::new());
        let written = snapshot?.write_auto(&folder, 2)?;
        assert!(health == Health::Damaged && written.zip.is_file());
        assert_eq!(own(&library).len(), 6);
        // Damaged but readable: it restores, and says so.
        let unpacked = unpack(&written.zip, &base, SCHEMA_VERSION)?;
        assert_eq!((unpacked.songs, unpacked.damaged), (300, true));
        unpacked.stage()?;
        let restored = base.join(DB_NAME);
        assert_eq!(apply_staged(&restored)?.map(|_| ()), Some(()));
        assert_eq!(open_library(&restored, true)?.search_songs("")?.len(), 300);
        // Healthy again, the older ones go.
        fs::remove_file(&written.zip)?;
        let healthy = library_to_damage(&base.join("healthy"));
        let (health, snapshot) = Snapshot::take_auto(&healthy, PathBuf::new());
        let written = snapshot?.write_auto(&folder, 2)?;
        assert!(health == Health::Healthy && !unpack(&written.zip, &base, SCHEMA_VERSION)?.damaged);
        assert_eq!(own(&library).len(), 2);
        Ok(())
    }

    #[test]
    fn a_replaced_library_is_kept_byte_for_byte() -> Result<()> {
        type Damage = fn(&Path);
        let ways: [(&str, Damage); 4] = [
            ("garbage", garbage_header),
            ("truncated", truncated),
            ("empty", |l| fs::write(l, "").unwrap()),
            ("healthy", |_| {}),
        ];
        let source = temp("replaced-source");
        let good = library_to_damage(&source);
        let zip = source.join("good.zip");
        Snapshot::take_file(&good, PathBuf::new())?.write_zip(&zip)?;
        for (name, damage) in ways {
            let base = temp(&format!("replaced-{name}"));
            let library = library_to_damage(&base);
            damage(&library);
            for end in ["-wal", "-shm", "-journal"] {
                fs::write(base.join(format!("live/library.db{end}")), format!("stale {end}"))?;
            }
            let files = || -> Vec<_> { ["", "-wal", "-shm", "-journal"].iter().map(|end| format!("library.db{end}")).collect() };
            let before: Vec<Vec<u8>> = files().iter().map(|f| fs::read(base.join("live").join(f)).unwrap()).collect();
            unpack(&zip, &base.join("live"), SCHEMA_VERSION)?.stage()?;
            let aside = apply_staged(&library)?.expect("swapped");
            let kept: Vec<Vec<u8>> = files().iter().map(|f| fs::read(aside.join(f)).unwrap()).collect();
            assert!(before == kept, "{name}");
            assert_eq!(open_library(&library, true)?.search_songs("")?.len(), 300, "{name}");
        }
        Ok(())
    }

    #[test]
    fn a_library_that_does_not_open_keeps_its_last_changes_apart() -> Result<()> {
        let base = temp("failed-open");
        let library = library_to_damage(&base);
        let db = Db::open(&library)?;
        db.save_song(&Song { title: "Last".into(), lyrics: "x".into(), ..Song::default() })?;
        // As after a crash: the last changes are only in the -wal file.
        let crashed = base.join("crashed/library.db");
        fs::create_dir_all(base.join("crashed"))?;
        fs::copy(&library, &crashed)?;
        fs::copy(base.join("live/library.db-wal"), base.join("crashed/library.db-wal"))?;
        drop(db);
        garbage_header(&crashed);
        let files = || (fs::read(&crashed).unwrap(), fs::read(base.join("crashed/library.db-wal")).unwrap());
        let before = files();
        assert!(before.1.len() > 1000);
        let error = open_library(&crashed, false).err().expect("damaged");
        assert!(restore_helps(&error), "{error:#}");
        assert!(files() == before, "opening changed it");
        Ok(())
    }

    #[test]
    fn a_restore_is_offered_only_where_it_helps() -> Result<()> {
        let code = |code| anyhow::Error::new(rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None)).context("can't open it");
        use rusqlite::ffi::*;
        for helps in [SQLITE_CORRUPT, SQLITE_CORRUPT_VTAB, SQLITE_NOTADB, SQLITE_ERROR, SQLITE_IOERR_READ] {
            assert!(restore_helps(&code(helps)), "{helps}");
        }
        for not in [SQLITE_BUSY, SQLITE_BUSY_RECOVERY, SQLITE_LOCKED, SQLITE_PERM, SQLITE_READONLY, SQLITE_CANTOPEN, SQLITE_FULL, SQLITE_IOERR_WRITE] {
            assert!(!restore_helps(&code(not)), "{not}");
            assert!(!is_damage(&code(not)), "{not}");
        }
        assert!(!restore_helps(&crate::db::NewerLibrary(99).into()));
        assert!(!restore_helps(&std::io::Error::from(ErrorKind::PermissionDenied).into()));
        // A library of which a table is gone.
        let base = temp("no-table");
        let library = library_to_damage(&base);
        Connection::open(&library)?.execute_batch("DROP TABLE themes")?;
        let error = crate::library::Prefs::load(&Db::open(&library)?).err().expect("no themes");
        assert!(restore_helps(&error), "{error:#}");
        Ok(())
    }

    #[test]
    fn a_garbage_library_offers_a_restore() {
        let base = temp("garbage-open");
        let library = library_to_damage(&base);
        garbage_header(&library);
        let error = open_library(&library, false).err().expect("garbage");
        assert!(is_damage(&error) && restore_helps(&error), "{error:#}");
    }
}
