//! The whole library (database and media folder) to one .zip and back. A restore is unpacked and
//! checked next to the library, then swapped in at the next start before the database opens, so
//! no file is ever replaced under an open connection. Zips are made and read by macOS's `ditto`.
use crate::db::Db;
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags};
use std::ffi::OsStr;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The database's name inside a backup.
const DB_NAME: &str = "library.db";
/// In the library folder: a checked restore, waiting for the next start.
const STAGED: &str = "restore-staged";
/// In the library folder: a backup being unpacked and checked.
const UNPACKED: &str = "restore-unpacked";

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

pub(crate) fn ditto(args: &[&OsStr]) -> Result<()> {
    let out = Command::new("/usr/bin/ditto").args(args).output().context("can't run ditto")?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to).with_context(|| format!("can't create {}", to.display()))?;
    for entry in std::fs::read_dir(from).with_context(|| format!("can't read {}", from.display()))? {
        let entry = entry?;
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type()?.is_dir() {
            copy_dir(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst).with_context(|| format!("can't copy {}", src.display()))?;
        }
    }
    Ok(())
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

/// A consistent copy of the database in a new temp folder, taken on the main thread (the
/// connection lives there); `write_zip` finishes the backup on any thread. The temp folder goes
/// when this is dropped.
pub struct Snapshot {
    tmp: PathBuf,
    media: PathBuf,
}

impl Snapshot {
    pub fn take(db: &Db) -> Result<Snapshot> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let tmp = std::env::temp_dir().join(format!("worship-badi-backup-{}-{n}", std::process::id()));
        _ = std::fs::remove_dir_all(&tmp);
        let snapshot = Snapshot { tmp, media: db.media_dir() };
        std::fs::create_dir_all(snapshot.root()).context("can't create a temporary folder")?;
        // Never a raw copy: the live database's latest changes may still be in its -wal file.
        db.vacuum_into(&snapshot.root().join(DB_NAME))?;
        Ok(snapshot)
    }

    /// The folder that becomes the zip's top level.
    fn root(&self) -> PathBuf {
        self.tmp.join("Worship Badi backup")
    }

    /// Adds the media folder and zips it all into `zip`, which is only replaced once complete.
    pub fn write_zip(self, zip: &Path) -> Result<()> {
        if self.media.is_dir() {
            copy_dir(&self.media, &self.root().join("media"))?;
        }
        let (root, partial, os) = (self.root(), zip.with_extension("zip.partial"), OsStr::new);
        let zipped = ditto(&[os("-c"), os("-k"), os("--sequesterRsrc"), os("--keepParent"), root.as_os_str(), partial.as_os_str()])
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
    ditto(&[OsStr::new("-x"), OsStr::new("-k"), zip.as_os_str(), unpacked.dir.as_os_str()])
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
        let (zip, os) = (folder.with_extension("zip"), OsStr::new);
        ditto(&[os("-c"), os("-k"), os("--keepParent"), folder.as_os_str(), zip.as_os_str()]).unwrap();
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
        let zip = Snapshot::take(&db)?.write_auto(&folder, 2)?;
        assert!(auto_stamp(&zip.file_name().unwrap().to_string_lossy()).is_some(), "{}", zip.display());
        assert!(!auto_backup_due(&folder)?);
        let mut left = file_names(&folder)?;
        left.sort();
        let mut want = names(&kept);
        want.extend([old[1].to_string(), zip.file_name().unwrap().to_string_lossy().into_owned()]);
        want.sort();
        assert_eq!(left, want);
        assert_eq!(unpack(&zip, &base, db.schema_version()?)?.songs, 0);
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
