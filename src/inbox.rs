//! The shared-folder inbox: service packages and song files that appear in a folder the user chose
//! (kept in step by iCloud Drive, Dropbox, Syncthing…) are offered in the operator's Inbox menu.
//! Files there are only read: never deleted, moved or changed. Settings: `inbox_dir` (empty or
//! missing = off) and `inbox_seen` (the files imported or dismissed, JSON).
use crate::db::Db;
use crate::library::Library;
use anyhow::{Context as _, Result};
use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

/// How many imported or dismissed files are remembered: the most recent.
const KEEP_SEEN: usize = 500;
/// How often the folder is checked while the app is open.
const EVERY: Duration = Duration::from_secs(120);

/// A file as the inbox remembers it: the same name, size and modification time is the same file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    pub name: String,
    pub size: u64,
    /// Milliseconds since 1970.
    pub modified: u64,
}

/// A file the inbox offers.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    pub seen: Seen,
}

impl Found {
    /// A service package; else a song file.
    pub fn is_package(&self) -> bool {
        crate::package::is_package(&self.path)
    }
}

/// The service packages and song files directly in `dir` (not in folders inside it; song files as
/// Settings → Library → Import picks them from a folder), newest first. An error when the folder
/// can't be read.
pub fn scan(dir: &Path) -> Result<Vec<Found>> {
    let entries = std::fs::read_dir(dir).with_context(|| format!("can't open the inbox folder {}", dir.display()))?;
    let hidden = |p: &Path| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
    let mut paths: Vec<PathBuf> =
        entries.flatten().map(|e| e.path()).filter(|p| crate::package::is_package(p) && !hidden(p) && p.is_file()).collect();
    paths.extend(crate::songimport::expand(&[dir.to_path_buf()]));
    let mut found: Vec<Found> = paths
        .into_iter()
        .filter_map(|path| {
            let meta = std::fs::metadata(&path).ok()?;
            let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64;
            let name = path.file_name()?.to_string_lossy().into_owned();
            Some(Found { seen: Seen { name, size: meta.len(), modified }, path })
        })
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.seen.modified));
    Ok(found)
}

/// The files of a folder listing that were never imported or dismissed.
pub fn fresh(listing: Vec<Found>, seen: &[Seen]) -> Vec<Found> {
    listing.into_iter().filter(|f| !seen.contains(&f.seen)).collect()
}

/// `seen` with `file` added as the most recent, keeping the newest `KEEP_SEEN`.
fn remembered(mut seen: Vec<Seen>, file: Seen) -> Vec<Seen> {
    seen.retain(|s| *s != file);
    seen.push(file);
    seen.drain(..seen.len().saturating_sub(KEEP_SEEN));
    seen
}

fn load_seen(db: &Db) -> Vec<Seen> {
    db.setting("inbox_seen").ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn folder(db: &Db) -> Option<PathBuf> {
    db.setting("inbox_dir").ok().flatten().filter(|d| !d.is_empty()).map(PathBuf::from)
}

/// The inbox this run: the folder, the files it offers, and whether a failure was shown.
#[derive(Default)]
pub struct Inbox {
    /// None = off.
    pub dir: Option<PathBuf>,
    pub files: Vec<Found>,
    checking: bool,
    warned: bool,
    /// The operator window: it shows the menu and the warning.
    window: Option<AnyWindowHandle>,
    /// What the window last drew: whether a folder is set, and the files (starts empty, as the first frame draws it).
    drawn: (bool, Vec<Found>),
}

impl Global for Inbox {}

/// Checks the inbox folder at launch and every 2 minutes while the app is open.
pub fn start(window: AnyWindowHandle, cx: &mut App) {
    cx.default_global::<Inbox>().window = Some(window);
    cx.spawn(async move |cx| {
        // A moment first, so the operator window and its notifications are up.
        let mut wait = Duration::from_secs(1);
        loop {
            cx.background_executor().timer(wait).await;
            cx.update(check);
            wait = EVERY;
        }
    })
    .detach();
}

/// Reads the folder in the background and redraws the Inbox menu if it changed. A missing or unreadable folder
/// (an unplugged drive, a sync app not running) is logged and shown once per run, never waited on.
pub fn check(cx: &mut App) {
    let dir = folder(&cx.global::<Library>().db);
    let inbox = cx.default_global::<Inbox>();
    inbox.dir.clone_from(&dir);
    let Some(dir) = dir else {
        inbox.files.clear();
        return refresh(cx);
    };
    if std::mem::replace(&mut inbox.checking, true) {
        return;
    }
    cx.spawn(async move |cx| {
        let scanned = dir.clone();
        let found = cx.background_spawn(async move { scan(&scanned) }).await;
        cx.update(|cx| {
            let seen = load_seen(&cx.global::<Library>().db);
            let inbox = cx.global_mut::<Inbox>();
            inbox.checking = false;
            // The folder changed while this one was read: its check follows.
            if inbox.dir.as_ref() != Some(&dir) {
                return check(cx);
            }
            match found {
                Ok(found) => inbox.files = fresh(found, &seen),
                Err(e) => {
                    inbox.files.clear();
                    if !std::mem::replace(&mut inbox.warned, true) {
                        log::error!("inbox: {e:#}");
                        let message = t!("%{error}. Check the inbox folder in Settings → Library.", error = format!("{e:#}"));
                        if let Some(window) = inbox.window {
                            _ = window.update(cx, |_, window, cx| window.push_notification(Notification::warning(message.into_owned()), cx));
                        }
                    }
                }
            }
            refresh(cx);
        });
    })
    .detach();
}

/// The folder setting changed: a failure may be shown again, and the folder is read now.
pub fn changed(cx: &mut App) {
    cx.default_global::<Inbox>().warned = false;
    check(cx);
}

/// Never offers `file` again (imported or dismissed).
pub fn remember(file: &Found, cx: &mut App) -> Result<()> {
    let db = cx.global::<Library>().db.clone();
    let seen = remembered(load_seen(&db), file.seen.clone());
    db.set_setting("inbox_seen", &serde_json::to_string(&seen)?)?;
    cx.default_global::<Inbox>().files.retain(|f| f != file);
    refresh(cx);
    Ok(())
}

/// Redraws the operator window when what its Inbox menu shows changed: most checks find nothing new.
fn refresh(cx: &mut App) {
    let inbox = cx.default_global::<Inbox>();
    let now = (inbox.dir.is_some(), inbox.files.clone());
    if inbox.drawn == now {
        return;
    }
    inbox.drawn = now;
    if let Some(window) = inbox.window {
        _ = window.update(cx, |_, window, _| window.refresh());
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's own `test` attribute would shadow the standard one.
    use super::{Found, KEEP_SEEN, Seen, fresh, remembered, scan};
    use std::path::PathBuf;

    fn found(name: &str, size: u64, modified: u64) -> Found {
        Found { path: PathBuf::from("/inbox").join(name), seen: Seen { name: name.into(), size, modified } }
    }

    #[test]
    fn offers_files_not_imported_or_dismissed() {
        let seen = vec![found("Sunday.wbservice", 10, 5).seen, found("Song.txt", 3, 1).seen];
        let listing = vec![
            found("Sunday.wbservice", 10, 5),
            // Saved again or changed: offered again.
            found("Song.txt", 4, 2),
            found("New.wbservice", 7, 9),
        ];
        let names: Vec<String> = fresh(listing, &seen).into_iter().map(|f| f.seen.name).collect();
        assert_eq!(names, ["Song.txt", "New.wbservice"]);
    }

    #[test]
    fn remembers_the_most_recent_files() {
        let mut seen = vec![];
        for n in 0..KEEP_SEEN as u64 + 5 {
            seen = remembered(seen, found("a.txt", n, n).seen);
        }
        assert_eq!(seen.len(), KEEP_SEEN);
        assert_eq!(seen[0].size, 5);
        // Remembering a file again moves it to the end instead of adding it twice.
        let first = seen[0].clone();
        seen = remembered(seen, first.clone());
        assert_eq!((seen.len(), seen.last()), (KEEP_SEEN, Some(&first)));
        assert_eq!(serde_json::from_str::<Vec<Seen>>(&serde_json::to_string(&seen).unwrap()).unwrap(), seen);
    }

    #[test]
    fn scans_packages_and_song_files_at_the_top_of_the_folder() {
        let dir = std::env::temp_dir().join(format!("worship-badi-inbox-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for name in ["Sunday.wbservice", "Amazing Grace.txt", "photo.jpg", ".hidden.wbservice", "sub/Other.wbservice"] {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        std::fs::create_dir(dir.join("Folder.wbservice")).unwrap();
        let mut names: Vec<String> = scan(&dir).unwrap().into_iter().map(|f| f.seen.name).collect();
        names.sort();
        assert_eq!(names, ["Amazing Grace.txt", "Sunday.wbservice"]);
        // Nothing in the folder was changed.
        assert_eq!(std::fs::read(dir.join("Sunday.wbservice")).unwrap(), b"x");
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(scan(&dir).is_err());
    }
}
