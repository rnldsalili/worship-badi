//! The whole library (database and media folder) to one .zip and back. A restore is unpacked and
//! checked next to the library, then swapped in at the next start before the database opens, so
//! no file is ever replaced under an open connection. `zip_to` and `unzip` here make and read
//! every zip the app handles (backups, service packages, Word and PowerPoint files) with the same
//! code on every OS, and read zips made by macOS's `ditto` (earlier versions used it).
use crate::db::Db;
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{BufReader, BufWriter, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// The database's name inside a backup, and the folder holding it and `media/`.
const DB_NAME: &str = "library.db";
const TOP: &str = "Worship Badi backup";
/// In the library folder: a checked restore, waiting for the next start.
const STAGED: &str = "restore-staged";
/// In the library folder: a backup being unpacked and checked.
const UNPACKED: &str = "restore-unpacked";
/// Most a backup may unpack to, and most entries: far beyond a church's media bin, short of
/// what a forged zip could claim.
const MAX_BACKUP_BYTES: u64 = 1 << 40;
const MAX_BACKUP_ENTRIES: usize = 200_000;

/// "Worship Badi backup 2026-12-12.zip", dated today.
pub fn default_name() -> String {
    format!("Worship Badi backup {}.zip", local_time("%Y-%m-%d"))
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
    let stamp = name.strip_prefix(AUTO_PREFIX)?.strip_suffix(".zip")?;
    let pattern = b"0000-00-00 0000";
    let fits = stamp.len() == pattern.len()
        && stamp.bytes().zip(pattern).all(|(c, &p)| if p == b'0' { c.is_ascii_digit() } else { c == p });
    fits.then_some(stamp)
}

/// Whether an automatic backup is due: none of `names` is one made after `since`, the stamp of
/// 24 hours ago. Stamps sort as text.
fn auto_due(names: &[String], since: &str) -> bool {
    !names.iter().filter_map(|n| auto_stamp(n)).any(|stamp| stamp > since)
}

/// The automatic backups among `names` beyond the newest `keep` (at least one), oldest first.
fn auto_prune(names: &[String], keep: usize) -> Vec<&str> {
    let mut auto: Vec<&str> = names.iter().map(String::as_str).filter(|n| auto_stamp(n).is_some()).collect();
    auto.sort_unstable();
    auto.truncate(auto.len().saturating_sub(keep.max(1)));
    auto
}

fn file_names(dir: &Path) -> Result<Vec<String>> {
    let entries = std::fs::read_dir(dir).with_context(|| format!("can't open the backup folder {}", dir.display()))?;
    Ok(entries.flatten().filter_map(|e| e.file_name().into_string().ok()).collect())
}

/// Whether the folder `dir` has no automatic backup from the last 24 hours. An error if the
/// folder can't be read, e.g. a disconnected drive.
pub fn auto_backup_due(dir: &Path) -> Result<bool> {
    Ok(auto_due(&file_names(dir)?, &local_time_at(AUTO_STAMP, "-1 day")))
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
/// is compressed already (`STORED`), else deflated at level 1: zip's default 6 took 3.5 times as long on the
/// benchmark's library.db (221 against 63 ms) for a file 30% smaller (8.4 against 12.0 MB).
pub(crate) fn add_file(writer: &mut ZipOut, mut file: File, path: &Path, name: &str) -> Result<()> {
    if name.contains('\\') {
        bail!("{} has a backslash in its name; rename it and try again", path.display());
    }
    let ext = Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let options = match STORED.contains(&ext.as_str()) {
        true => SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        // zip refuses a level on a stored entry.
        false => SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).compression_level(Some(1)),
    };
    let len = file.metadata()?.len();
    writer.start_file(name, options.large_file(len >= u64::from(u32::MAX)))?;
    copy(&mut file, writer, len).with_context(|| format!("can't read {}", path.display()))?;
    Ok(())
}

/// Everything in the folder `dir`, each name after `prefix`, sorted, every folder with its entry.
pub(crate) fn add_dir(writer: &mut ZipOut, dir: &Path, prefix: &str) -> Result<()> {
    let mut entries = std::fs::read_dir(dir)
        .with_context(|| format!("can't read {}", dir.display()))?
        .collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let (path, name) = (entry.path(), format!("{prefix}{}", entry.file_name().to_string_lossy()));
        if name.contains('\\') {
            bail!("{} has a backslash in its name; rename it and try again", path.display());
        }
        if path.is_dir() {
            add_folder(writer, &name)?;
            add_dir(writer, &path, &format!("{name}/"))?;
            continue;
        }
        let file = File::open(&path).with_context(|| format!("can't read {}", path.display()))?;
        add_file(writer, file, &path, &name)?;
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
/// error for a name that is absolute, has a drive letter, a backslash or a `.`/`..` part.
fn entry_parts(name: &str) -> Result<Option<Vec<&str>>> {
    let parts: Vec<&str> = name.strip_suffix('/').unwrap_or(name).split('/').collect();
    let first = parts[0].as_bytes();
    let drive = first.len() >= 2 && first[0].is_ascii_alphabetic() && first[1] == b':';
    if drive || name.contains('\\') || parts.iter().any(|p| p.is_empty() || *p == "." || *p == "..") {
        return Err(refused(name));
    }
    let last = parts[parts.len() - 1];
    let mac = parts[0] == "__MACOSX" || last == ".DS_Store" || last.starts_with("._");
    Ok((!mac).then_some(parts))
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

/// A consistent copy of the database in a new temp folder; `write_zip` finishes the backup on any
/// thread. The temp folder goes when this is dropped.
pub struct Snapshot {
    tmp: PathBuf,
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
    pub fn take_file(library: &Path, media: PathBuf) -> Result<Snapshot> {
        let conn = Connection::open_with_flags(library, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .with_context(|| format!("can't open {}", library.display()))?;
        Snapshot::new(media, |into| crate::db::vacuum_into(&conn, into))
    }

    fn new(media: PathBuf, copy: impl FnOnce(&Path) -> Result<()>) -> Result<Snapshot> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let tmp = std::env::temp_dir().join(format!("worship-badi-backup-{}-{n}", std::process::id()));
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
        let partial = zip.with_extension("zip.partial");
        let zipped = zip_to(&partial, |writer| {
            add_folder(writer, TOP)?;
            add_dir(writer, &self.tmp, &format!("{TOP}/"))?;
            if self.media.is_dir() {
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

    /// Writes an automatic backup into the folder `dir`, then deletes its automatic backups beyond
    /// the newest `keep`. Returns the new file.
    pub fn write_auto(self, dir: &Path, keep: usize) -> Result<PathBuf> {
        let zip = dir.join(format!("{AUTO_PREFIX}{}.zip", local_time(AUTO_STAMP)));
        self.write_zip(&zip)?;
        for name in auto_prune(&file_names(dir)?, keep) {
            if let Err(e) = std::fs::remove_file(dir.join(name)) {
                log::warn!("automatic backup: can't delete the old backup {name}: {e}");
            }
        }
        Ok(zip)
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.tmp);
    }
}

/// A backup unpacked into the library folder and checked, waiting for the user to confirm.
/// Dropping it deletes the unpacked copy.
pub struct Unpacked {
    dir: PathBuf,
    /// The folder in `dir` holding library.db.
    root: PathBuf,
    /// Songs in the backup.
    pub songs: i64,
}

/// Unpacks `zip` into the library folder `library_dir` and checks it holds a library this
/// version can open: one with a songs table and schema version `max_version` or older.
pub fn unpack(zip: &Path, library_dir: &Path, max_version: i32) -> Result<Unpacked> {
    let dir = library_dir.join(UNPACKED);
    _ = std::fs::remove_dir_all(&dir);
    let mut unpacked = Unpacked { root: dir.clone(), dir, songs: 0 };
    unzip(zip, &unpacked.dir, MAX_BACKUP_BYTES, MAX_BACKUP_ENTRIES)
        .with_context(|| format!("can't open {} as a zip file", zip.display()))?;
    unpacked.root = find_db(&unpacked.dir).context("This isn't a Worship Badi backup: there's no library.db in it.")?;
    unpacked.songs = check(&unpacked.root.join(DB_NAME), max_version)?;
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
/// `before-restore-<date time>` folder beside it, then the backup moves into place. If a move
/// fails, everything moved so far goes back. Returns the folder holding the old library.
pub fn apply_staged(db: &Path) -> Result<Option<PathBuf>> {
    let dir = db.parent().unwrap_or(Path::new(""));
    // Left by a restore that was never confirmed.
    _ = std::fs::remove_dir_all(dir.join(UNPACKED));
    let staged = dir.join(STAGED);
    if !staged.join(DB_NAME).is_file() {
        return Ok(None);
    }
    let name = db.file_name().context("the library path has no file name")?.to_string_lossy();
    let aside = new_dir(dir, &format!("before-restore-{}", local_time("%Y-%m-%d %H.%M.%S")))?;
    let mut moves: Vec<(PathBuf, PathBuf)> = [name.to_string(), format!("{name}-wal"), format!("{name}-shm"), "media".into()]
        .into_iter()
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
    use std::fs;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("worship-badi-backup-test-{}-{name}", std::process::id()));
        _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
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
        assert!(backup.is_file() && !base.join("backup.zip.partial").exists());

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
        fs::remove_dir_all(base)?;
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
        fs::remove_dir_all(base)?;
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
        fs::remove_dir_all(base)?;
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
        fs::remove_dir_all(base)?;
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
        fs::remove_dir_all(base)?;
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
        fs::remove_dir_all(base)?;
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
        fs::remove_dir_all(base)?;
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
        for name in ["../evil.txt", "a/../../evil.txt", "/etc/evil", "C:/evil.txt", "c:evil.txt", "a\\..\\evil.txt", "a//b", "./a"] {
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
        fs::remove_dir_all(base).unwrap();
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
        fs::remove_dir_all(base).unwrap();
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
        assert!(auto_due(&all, "2026-12-11 1000"), "only manual backups and other files");
        all.extend(names(&["Worship Badi backup 2026-12-10 0800.zip", "Worship Badi backup 2026-12-11 1200.zip"]));
        assert!(!auto_due(&all, "2026-12-11 1000"), "one from 22 hours ago");
        assert!(auto_due(&all, "2026-12-11 1200"), "the newest is exactly 24 hours old");
        assert!(auto_due(&all, "2026-12-13 0900"));

        all.extend(names(&["Worship Badi backup 2026-12-12 0930.zip", "Worship Badi backup 2025-01-31 2359.zip"]));
        assert_eq!(auto_prune(&all, 2), ["Worship Badi backup 2025-01-31 2359.zip", "Worship Badi backup 2026-12-10 0800.zip"]);
        assert_eq!(auto_prune(&all, 10), Vec::<&str>::new());
        // Never the newest one, even with keep 0.
        assert_eq!(auto_prune(&all, 0).len(), 3);
        assert!(!auto_prune(&all, 0).contains(&"Worship Badi backup 2026-12-12 0930.zip"));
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
        let zip = Snapshot::take_file(&db.file().expect("a file"), db.media_dir())?.write_auto(&folder, 2)?;
        assert!(auto_stamp(&zip.file_name().unwrap().to_string_lossy()).is_some(), "{}", zip.display());
        assert!(!auto_backup_due(&folder)?);
        let mut left = file_names(&folder)?;
        left.sort();
        let mut want = names(&kept);
        want.extend([old[1].to_string(), zip.file_name().unwrap().to_string_lossy().into_owned()]);
        want.sort();
        assert_eq!(left, want);
        assert_eq!(unpack(&zip, &base, db.schema_version()?)?.songs, 0);
        drop(db);
        fs::remove_dir_all(base)?;
        Ok(())
    }

    /// A library folder with an old database, -wal file and media, and a staged restore.
    fn library_with_staged_restore(name: &str) -> PathBuf {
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
        fs::remove_dir_all(dir)?;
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
        let leftovers: Vec<_> = fs::read_dir(&dir)?.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("before-restore")).collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
