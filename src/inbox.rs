//! Files in the inbox folder are only read: never deleted, moved or changed.
mod songs;

use crate::db::{Db, Song};
use crate::library::Library;
use crate::operator::Operator;
use crate::{bible, songfile, songimport};
use anyhow::{Context as _, Result};
use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

/// The most files remembered that are no longer in the folder.
const KEEP_SEEN: usize = 500;
const EVERY: Duration = Duration::from_secs(120);
/// A file that stayed as it is for this long is whole, not still being written.
const SETTLE: Duration = Duration::from_secs(1);
/// The most changes of one file that are followed this closely.
const QUICK: u32 = 10;
/// Reads of a file that can't be read, at least `RETRY` apart, before it is the operator's.
const TRIES: u32 = 3;
const RETRY: Duration = Duration::from_secs(60);

/// What only a Bible is taken from, besides `.xml` and files with no extension.
const BIBLES: [&str; 5] = ["zip", "gz", "osis", "usfx", "xmm"];

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Seen {
    pub name: String,
    pub size: u64,
    /// Milliseconds since 1970.
    pub modified: u64,
}

impl Seen {
    fn of(path: &Path) -> Option<Seen> {
        let meta = std::fs::metadata(path).ok().filter(|meta| meta.is_file())?;
        let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64;
        Some(Seen { name: path.file_name()?.to_string_lossy().into_owned(), size: meta.len(), modified })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Package,
    Song,
    Bible,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    pub seen: Seen,
    pub kind: Kind,
}

impl Found {
    /// A service is opened by whoever needs it, and a Word or PowerPoint file may be a sermon.
    fn comes_by_itself(&self) -> bool {
        self.kind != Kind::Package && !["docx", "pptx"].contains(&extension(&self.path).as_str())
    }
}

#[derive(Default)]
struct Look {
    there: HashSet<Seen>,
    /// Those not remembered, newest first.
    fresh: Vec<Found>,
}

fn extension(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Read once while its size and date stay: a read can make a sync app download a file it keeps only in the cloud.
fn is_bible(path: &Path, seen: &Seen) -> bool {
    static SNIFFED: LazyLock<Mutex<HashMap<(PathBuf, Seen), bool>>> = LazyLock::new(Default::default);
    let key = (path.to_path_buf(), seen.clone());
    if let Some(&known) = SNIFFED.lock().ok().as_ref().and_then(|sniffed| sniffed.get(&key)) {
        return known;
    }
    let head = bible::read_head(path);
    let found = bible::has_root(&head) || bible::is_usfx(path);
    if !head.is_empty()
        && let Ok(mut sniffed) = SNIFFED.lock()
    {
        if sniffed.len() >= 10_000 {
            sniffed.clear();
        }
        sniffed.insert(key, found);
    }
    found
}

fn scan(dir: &Path, seen: &HashSet<Seen>) -> Result<Look> {
    let entries = std::fs::read_dir(dir).with_context(|| format!("can't open the inbox folder {}", dir.display()))?;
    let hidden = |p: &Path| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
    let ours = |p: &PathBuf| !hidden(p) && (crate::package::is_package(p) || BIBLES.contains(&extension(p).as_str()));
    let mut paths: BTreeSet<PathBuf> = entries.flatten().map(|e| e.path()).filter(ours).collect();
    paths.extend(songimport::expand(&[dir.to_path_buf()]));
    let mut look = Look::default();
    for path in paths {
        let Some(file) = Seen::of(&path) else { continue };
        look.there.insert(file.clone());
        if seen.contains(&file) {
            continue;
        }
        let ext = extension(&path);
        let kind = match ext.as_str() {
            _ if crate::package::is_package(&path) => Kind::Package,
            ext if (BIBLES.contains(&ext) || matches!(ext, "xml" | "")) && is_bible(&path, &file) => Kind::Bible,
            ext if BIBLES.contains(&ext) => continue,
            _ => Kind::Song,
        };
        look.fresh.push(Found { path, seen: file, kind });
    }
    look.fresh.sort_by_key(|f| std::cmp::Reverse(f.seen.modified));
    Ok(look)
}

/// `files` with the older ones: all those still in the folder, or they would come again, and the latest of the others.
fn remembered(mut seen: Vec<Seen>, files: &[Seen], there: &HashSet<Seen>) -> Vec<Seen> {
    seen.retain(|s| !files.contains(s));
    seen.extend_from_slice(files);
    let mut drop = seen.iter().filter(|s| !there.contains(s)).count().saturating_sub(KEEP_SEEN);
    seen.retain(|s| {
        let old = drop > 0 && !there.contains(s);
        drop -= usize::from(old);
        !old
    });
    seen
}

const SEEN: &str = "inbox_seen";
/// Files that don't come by themselves: those that were there first, and those left for the operator to decide on.
const LEFT: &str = "inbox_left";

fn load_files(db: &Db, key: &str) -> Vec<Seen> {
    db.setting(key).ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn add_files(key: &str, files: &[Seen], cx: &mut App) -> Result<()> {
    let db = cx.global::<Library>().db.clone();
    let list = remembered(load_files(&db, key), files, &cx.default_global::<Inbox>().there);
    db.set_setting(key, &serde_json::to_string(&list)?)
}

fn folder(db: &Db) -> Option<PathBuf> {
    db.setting("inbox_dir").ok().flatten().filter(|d| !d.is_empty()).map(PathBuf::from)
}

/// `inbox_auto`: whether files are imported by themselves.
#[derive(Clone, Copy, PartialEq)]
enum Auto {
    Off,
    /// "new": turned on, or for another folder, and what waits there isn't noted yet.
    New,
    On,
}

fn auto(db: &Db) -> Auto {
    match db.setting("inbox_auto").ok().flatten().as_deref() {
        Some("on") => Auto::On,
        Some("new") => Auto::New,
        _ => Auto::Off,
    }
}

pub fn is_auto(db: &Db) -> bool {
    auto(db) != Auto::Off
}

pub fn set_auto(db: &Db, on: bool) -> Result<()> {
    db.set_setting("inbox_auto", if on { "new" } else { "off" })
}

/// Empty: off.
pub fn set_folder(db: &Db, dir: &str) -> Result<()> {
    if is_auto(db) {
        set_auto(db, true)?;
    }
    db.set_setting("inbox_dir", dir)
}

/// The files that come by themselves, from the first look that finds them until they are in or left.
#[derive(Default)]
struct Arrivals {
    /// From when on each may be read.
    ready: HashMap<Seen, Instant>,
    /// Reads that failed; 0 for one that has to wait for the operator.
    tries: HashMap<Seen, u32>,
    /// How often each file, by name, was found changed.
    changes: HashMap<String, u32>,
    /// One is still being written: another look is due after `SETTLE`.
    soon: bool,
}

impl Arrivals {
    /// The files to import now, oldest first, and those the menu shows: not one that is about to come in.
    fn sort(&mut self, files: Vec<Found>, left: &HashSet<Seen>, now: Instant) -> (Vec<Found>, Vec<Found>) {
        let comes = |f: &&Found| f.comes_by_itself() && !left.contains(&f.seen);
        let coming: HashSet<Seen> = files.iter().filter(comes).map(|f| f.seen.clone()).collect();
        self.ready.retain(|file, _| coming.contains(file));
        self.tries.retain(|file, _| coming.contains(file));
        self.changes.retain(|name, _| coming.iter().any(|file| file.name == *name));
        for file in &coming {
            if !self.ready.contains_key(file) {
                self.ready.insert(file.clone(), now + SETTLE);
                *self.changes.entry(file.name.clone()).or_insert(0) += 1;
            }
        }
        let ready = |f: &&Found| self.ready.get(&f.seen).is_some_and(|&at| at <= now);
        let import: Vec<Found> = files.iter().rev().filter(ready).cloned().collect();
        let follow = |file: &Seen| {
            self.ready.get(file).is_some_and(|&at| at > now) && !self.tries.contains_key(file) && self.changes[&file.name] <= QUICK
        };
        self.soon = coming.iter().any(follow);
        let hidden = |f: &Found| follow(&f.seen) || (import.contains(f) && !self.tries.contains_key(&f.seen));
        let shown = files.into_iter().filter(|f| !hidden(f)).collect();
        (import, shown)
    }

    /// True when it was tried often enough.
    fn failed(&mut self, file: &Seen, now: Instant) -> bool {
        let tries = self.tries.entry(file.clone()).or_insert(0);
        *tries += 1;
        self.ready.insert(file.clone(), now + RETRY);
        *tries >= TRIES
    }
}

#[derive(Default)]
pub struct Inbox {
    /// None = off.
    pub dir: Option<PathBuf>,
    pub files: Vec<Found>,
    there: HashSet<Seen>,
    arrivals: Arrivals,
    checking: bool,
    /// Asked to check while a check was running.
    again: bool,
    /// A look at files still being written is due.
    due: bool,
    warned: bool,
    window: Option<AnyWindowHandle>,
    operator: Option<WeakEntity<Operator>>,
    /// Starts empty, as the first frame draws it.
    drawn: (bool, Vec<Found>),
}

impl Global for Inbox {}

pub fn start(window: AnyWindowHandle, operator: WeakEntity<Operator>, cx: &mut App) {
    let inbox = cx.default_global::<Inbox>();
    (inbox.window, inbox.operator) = (Some(window), Some(operator));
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

/// Any web page can ask for it (`worshipbadi://inbox`).
pub fn check(cx: &mut App) {
    let dir = folder(&cx.global::<Library>().db);
    let inbox = cx.default_global::<Inbox>();
    inbox.dir.clone_from(&dir);
    let Some(dir) = dir else {
        inbox.files.clear();
        return refresh(cx);
    };
    if std::mem::replace(&mut inbox.checking, true) {
        inbox.again = true;
        return;
    }
    let seen = load_files(&cx.global::<Library>().db, SEEN).into_iter().collect();
    cx.spawn(async move |cx| {
        let scanned = dir.clone();
        let look = cx.background_spawn(async move { scan(&scanned, &seen) }).await;
        let files = cx.update(|cx| looked(&dir, look, cx));
        import(&dir, files, cx).await;
        cx.update(|cx| {
            let inbox = cx.global_mut::<Inbox>();
            inbox.checking = false;
            if std::mem::take(&mut inbox.again) {
                return check(cx);
            }
            if inbox.arrivals.soon && !std::mem::replace(&mut inbox.due, true) {
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(SETTLE).await;
                    cx.update(|cx| {
                        cx.global_mut::<Inbox>().due = false;
                        check(cx);
                    });
                })
                .detach();
            }
        });
    })
    .detach();
}

/// Returns the files to import by themselves.
fn looked(dir: &Path, look: Result<Look>, cx: &mut App) -> Vec<Found> {
    let db = cx.global::<Library>().db.clone();
    let inbox = cx.global_mut::<Inbox>();
    // The folder changed while this one was read: its check follows.
    if inbox.dir.as_deref() != Some(dir) {
        inbox.again = true;
        return vec![];
    }
    let mut import = vec![];
    match look {
        Ok(look) => {
            inbox.there = look.there;
            // One may have been imported or dismissed while the folder was read.
            let seen: HashSet<Seen> = load_files(&db, SEEN).into_iter().collect();
            let files: Vec<Found> = look.fresh.into_iter().filter(|f| !seen.contains(&f.seen)).collect();
            if auto(&db) == Auto::New {
                let waiting: Vec<Seen> = files.iter().map(|f| f.seen.clone()).collect();
                let noted = add_files(LEFT, &waiting, cx).and_then(|()| db.set_setting("inbox_auto", "on"));
                _ = noted.inspect_err(|e| log::error!("inbox: {e:#}"));
            }
            let inbox = cx.global_mut::<Inbox>();
            if auto(&db) == Auto::On {
                let left = load_files(&db, LEFT).into_iter().collect();
                (import, inbox.files) = inbox.arrivals.sort(files, &left, Instant::now());
            } else {
                (inbox.arrivals, inbox.files) = (Arrivals::default(), files);
            }
        }
        Err(e) => {
            inbox.files.clear();
            if !std::mem::replace(&mut inbox.warned, true) {
                log::error!("inbox: {e:#}");
                let message = t!("%{error}. Check the inbox folder in Settings → Library.", error = format!("{e:#}"));
                notify(Notification::warning(message.into_owned()), cx);
            }
        }
    }
    refresh(cx);
    import
}

fn notify(note: Notification, cx: &mut App) {
    if let Some(window) = cx.global::<Inbox>().window {
        _ = window.update(cx, |_, window, cx| window.push_notification(note, cx));
    }
}

/// How the import of one file ended.
#[derive(Debug, PartialEq)]
enum Outcome {
    Songs(songs::Came),
    /// Its id.
    Bible(i64, String),
    /// Here already.
    Same,
    Left,
    Unreadable,
    /// It changed while it was read, or its song is open in the editor.
    Later,
}

/// Off the main thread, through a connection of its own.
fn import_file(library: &Path, file: &Found, names: &HashSet<String>, editing: Option<i64>) -> Result<Outcome> {
    let whole = || Seen::of(&file.path).as_ref() == Some(&file.seen);
    if file.kind == Kind::Bible {
        let bible = match bible::read_bible(&file.path) {
            Ok(_) if !whole() => return Ok(Outcome::Later),
            Ok(bible) => bible,
            Err(e) => {
                log::error!("inbox: can't import {}: {e:#}", file.path.display());
                return Ok(Outcome::Unreadable);
            }
        };
        let db = Db::open(library)?;
        return Ok(match db.same_bible(&bible)? {
            Some(true) => Outcome::Same,
            Some(false) => Outcome::Left,
            None => match db.add_bible(&bible)? {
                (id, true) => Outcome::Bible(id, bible.name),
                (_, false) => Outcome::Left,
            },
        });
    }
    let (songs, failed) = songfile::read_all(std::slice::from_ref(&file.path));
    if !whole() {
        return Ok(Outcome::Later);
    }
    if songs.is_empty() || !failed.is_empty() {
        return Ok(Outcome::Unreadable);
    }
    Ok(songs::take(&Db::open(library)?, &file.seen.name, names, &songs, editing)?.map_or(Outcome::Later, Outcome::Songs))
}

#[derive(Default)]
struct News {
    added: Vec<String>,
    changed: Vec<String>,
}

/// One file after the other: a Bible takes some memory while it is read.
async fn import(dir: &Path, files: Vec<Found>, cx: &mut AsyncApp) {
    let Some(library) = cx.update(|cx| cx.global::<Library>().db.file()) else { return };
    let mut news = News::default();
    for file in files {
        let ready = cx.update(|cx| {
            let on = auto(&cx.global::<Library>().db) == Auto::On;
            let inbox = cx.global::<Inbox>();
            let names: HashSet<String> = inbox.there.iter().map(|f| f.name.clone()).collect();
            let editing = inbox.operator.as_ref().and_then(|op| op.read_with(cx, |op, _| op.song_in_editor()).ok()?);
            (on && inbox.dir.as_deref() == Some(dir)).then_some((names, editing))
        });
        let Some((names, editing)) = ready else { break };
        let (library, read) = (library.clone(), file.clone());
        // Low priority: slides may be changing, and video decoding.
        let done = cx.background_executor().spawn_with_priority(Priority::Low, async move {
            import_file(&library, &read, &names, editing)
        });
        let done = done.await;
        cx.update(|cx| imported(&file, done, &mut news, cx));
    }
    cx.update(|cx| tell(news, cx));
    let names = cx.update(|cx| {
        let inbox = cx.global::<Inbox>();
        let on = auto(&cx.global::<Library>().db) == Auto::On && inbox.arrivals.ready.is_empty();
        on.then(|| inbox.there.iter().map(|f| f.name.clone()).collect::<HashSet<_>>())
    });
    if let Some(names) = names {
        let forgot = cx.background_spawn(async move { songs::forget_gone(&Db::open(&library)?, &names) }).await;
        _ = forgot.inspect_err(|e| log::error!("inbox: {e:#}"));
    }
}

fn imported(file: &Found, done: Result<Outcome>, news: &mut News, cx: &mut App) {
    let done = done.unwrap_or_else(|e| {
        log::error!("inbox: can't import {}: {e:#}", file.path.display());
        Outcome::Unreadable
    });
    let mut left = false;
    match done {
        Outcome::Songs(came) => {
            left = came.left;
            news.added.extend(came.added);
            if !came.changed.is_empty() {
                let (ids, titles): (Vec<i64>, Vec<String>) = came.changed.into_iter().unzip();
                news.changed.extend(titles);
                // At once: until then the editor could open the older words.
                crate::settings::wrote_songs(ids, cx);
            }
        }
        Outcome::Bible(id, name) => {
            news.added.push(name);
            let inbox = cx.global::<Inbox>();
            if let (Some(window), Some(operator)) = (inbox.window, inbox.operator.clone()) {
                _ = window.update(cx, |_, window, cx| operator.update(cx, |op, cx| op.bible_came(id, window, cx)));
            }
        }
        Outcome::Same => {}
        Outcome::Left => left = true,
        Outcome::Unreadable => {
            left = cx.global_mut::<Inbox>().arrivals.failed(&file.seen, Instant::now());
            if !left {
                return show(file, cx);
            }
        }
        Outcome::Later => {
            cx.global_mut::<Inbox>().arrivals.tries.entry(file.seen.clone()).or_insert(0);
            return show(file, cx);
        }
    }
    let arrivals = &mut cx.global_mut::<Inbox>().arrivals;
    arrivals.ready.remove(&file.seen);
    arrivals.tries.remove(&file.seen);
    if left {
        show(file, cx);
    }
    let noted = if left { add_files(LEFT, std::slice::from_ref(&file.seen), cx) } else { remember(file, cx) };
    _ = noted.inspect_err(|e| log::error!("inbox: {e:#}"));
}

/// In the menu, until it is in or dismissed.
fn show(file: &Found, cx: &mut App) {
    let files = &mut cx.global_mut::<Inbox>().files;
    if !files.contains(file) {
        files.push(file.clone());
        files.sort_by_key(|f| std::cmp::Reverse(f.seen.modified));
    }
    refresh(cx);
}

fn tell(news: News, cx: &mut App) {
    if !news.added.is_empty() {
        crate::settings::wrote_songs(vec![], cx);
    }
    let added = (!news.added.is_empty()).then(|| t!("From the Inbox: %{names}", names = songfile::some_names(&news.added)));
    let changed = (!news.changed.is_empty())
        .then(|| t!("New words from the Inbox: %{songs}", songs = songfile::some_names(&news.changed)));
    let lines: Vec<_> = added.into_iter().chain(changed).collect();
    if !lines.is_empty() {
        notify(Notification::success(lines.join("\n")), cx);
    }
}

/// The operator imported the file: its songs may get its newer words by themselves from now on.
pub fn note_songs(file: &Found, songs: Vec<Song>, cx: &mut App) {
    let (library, name) = (cx.global::<Library>().db.file(), file.seen.name.clone());
    cx.background_spawn(async move {
        let Some(library) = library else { return };
        let noted = Db::open(&library).and_then(|db| songs::note(&db, &name, &songs));
        _ = noted.inspect_err(|e| log::error!("inbox: {e:#}"));
    })
    .detach();
}

pub fn changed(cx: &mut App) {
    cx.default_global::<Inbox>().warned = false;
    check(cx);
}

pub fn remember(file: &Found, cx: &mut App) -> Result<()> {
    add_files(SEEN, std::slice::from_ref(&file.seen), cx)?;
    cx.default_global::<Inbox>().files.retain(|f| f != file);
    refresh(cx);
    Ok(())
}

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
    use super::{Arrivals, Found, KEEP_SEEN, Kind, Outcome, QUICK, RETRY, SETTLE, Seen, TRIES, import_file, remembered, scan, songs};
    use crate::db::Db;
    use crate::package::TempDir;
    use std::collections::HashSet;
    use std::path::{Path, PathBuf};
    use std::time::Instant;

    fn found(name: &str, size: u64, modified: u64) -> Found {
        let kind = if name.ends_with(".wbservice") { Kind::Package } else { Kind::Song };
        Found { path: PathBuf::from("/inbox").join(name), seen: Seen { name: name.into(), size, modified }, kind }
    }

    fn names(files: &[Found]) -> Vec<&str> {
        files.iter().map(|f| f.seen.name.as_str()).collect()
    }

    #[test]
    fn remembers_what_is_there_and_the_latest_of_the_rest() {
        let file = |n: u64| found("a.txt", n, n).seen;
        let there = HashSet::from([file(0), file(3)]);
        let mut seen = vec![];
        for n in 0..KEEP_SEEN as u64 + 5 {
            seen = remembered(seen, &[file(n)], &there);
        }
        assert_eq!(seen.len(), KEEP_SEEN + 2);
        assert_eq!(seen[..3], [file(0), file(3), file(5)]);
        seen = remembered(seen, &[file(5)], &there);
        assert_eq!((seen.len(), seen.last()), (KEEP_SEEN + 2, Some(&file(5))));
        assert_eq!(serde_json::from_str::<Vec<Seen>>(&serde_json::to_string(&seen).unwrap()).unwrap(), seen);
    }

    const BIBLE: &str = r#"<?xml version="1.0"?><!-- a note --><XMLBIBLE biblename="QAV"><BIBLEBOOK bnumber="1" bname="Genesis">
        <CHAPTER cnumber="1"><VERS vnumber="1">In the beginning</VERS></CHAPTER></BIBLEBOOK></XMLBIBLE>"#;

    #[test]
    fn scans_packages_songs_and_bibles_at_the_top_of_the_folder() {
        let dir = TempDir::new("inbox").unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for name in ["Sunday.wbservice", "Amazing Grace.txt", "Grace.xml", "photo.jpg", "photos.zip", ".hidden.wbservice", "sub/Other.wbservice"] {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        for name in ["QAV.xml", "QAV.osis", ".part.xml"] {
            std::fs::write(dir.join(name), BIBLE).unwrap();
        }
        std::fs::create_dir(dir.join("Folder.wbservice")).unwrap();
        let look = scan(&dir, &HashSet::new()).unwrap();
        let mut kinds: Vec<(&str, Kind)> = look.fresh.iter().map(|f| (f.seen.name.as_str(), f.kind)).collect();
        kinds.sort_by_key(|k| k.0);
        let (song, bible) = (Kind::Song, Kind::Bible);
        assert_eq!(kinds, [("Amazing Grace.txt", song), ("Grace.xml", song), ("QAV.osis", bible), ("QAV.xml", bible), ("Sunday.wbservice", Kind::Package)]);
        let seen = look.fresh.iter().filter(|f| f.kind != song).map(|f| f.seen.clone()).collect();
        assert_eq!(scan(&dir, &seen).unwrap().fresh.len(), 2, "not those imported or dismissed");
        std::fs::write(dir.join("Sunday.wbservice"), "longer").unwrap();
        assert_eq!(scan(&dir, &seen).unwrap().fresh.len(), 3, "a changed file is a new one");
        std::fs::remove_dir_all(&*dir).unwrap();
        assert!(scan(&dir, &seen).is_err());
    }

    #[test]
    fn a_file_comes_once_it_stays_as_it_is() {
        let (mut arrivals, start, left) = (Arrivals::default(), Instant::now(), HashSet::new());
        let (one, two) = (found("a.txt", 1, 1), found("b.txt", 1, 2));
        let (import, shown) = arrivals.sort(vec![two.clone(), one.clone()], &left, start);
        assert!(import.is_empty() && shown.is_empty() && arrivals.soon);
        let (grown, later) = (found("b.txt", 2, 3), start + SETTLE);
        let (import, shown) = arrivals.sort(vec![grown.clone(), one.clone()], &left, later);
        assert_eq!((import, shown.len()), (vec![one], 0));
        let (import, _) = arrivals.sort(vec![grown.clone()], &left, later + SETTLE);
        assert_eq!((import, arrivals.soon), (vec![grown], false));
        // One that never stops growing: in the menu after a while, and no more looked at every second.
        for n in 0..=QUICK {
            let now = later + SETTLE * (n + 2);
            let (import, shown) = arrivals.sort(vec![found("c.txt", u64::from(n), 9)], &left, now);
            assert!(import.is_empty());
            assert_eq!((shown.len() == 1, arrivals.soon), (n == QUICK, n < QUICK));
        }
        // Many, one after the other: each is followed.
        let mut files = vec![];
        for n in 0..=2 * QUICK {
            files.push(found(&format!("{n}.txt"), 1, 1));
            assert!(arrivals.sort(files.clone(), &left, later + SETTLE * 30).1.is_empty() && arrivals.soon);
        }
    }

    #[test]
    fn packages_documents_and_what_was_left_are_only_offered() {
        let (mut arrivals, now) = (Arrivals::default(), Instant::now());
        let files = vec![found("Sunday.wbservice", 1, 4), found("Sermon.docx", 1, 3), found("old.txt", 1, 2), found("new.txt", 1, 1)];
        let left = HashSet::from([files[2].seen.clone()]);
        arrivals.sort(files.clone(), &left, now);
        let (import, shown) = arrivals.sort(files, &left, now + SETTLE);
        assert_eq!(names(&import), ["new.txt"]);
        assert_eq!(names(&shown), ["Sunday.wbservice", "Sermon.docx", "old.txt"]);
    }

    #[test]
    fn an_unreadable_file_is_tried_again_now_and_then_and_shown_meanwhile() {
        let (mut arrivals, mut now, left) = (Arrivals::default(), Instant::now(), HashSet::new());
        let file = found("a.xml", 1, 1);
        arrivals.sort(vec![file.clone()], &left, now);
        now += SETTLE;
        for n in 1..=TRIES {
            assert_eq!(arrivals.sort(vec![file.clone()], &left, now).0.len(), 1);
            assert_eq!(arrivals.failed(&file.seen, now), n == TRIES);
            let (import, shown) = arrivals.sort(vec![file.clone()], &left, now + SETTLE);
            assert_eq!((import.len(), shown.len(), arrivals.soon), (0, 1, false));
            now += RETRY;
        }
    }

    fn import(library: &Path, path: PathBuf, kind: Kind) -> Outcome {
        let file = Found { seen: Seen::of(&path).unwrap(), path, kind };
        import_file(library, &file, &HashSet::from([file.seen.name.clone()]), None).unwrap()
    }

    #[test]
    fn a_bible_comes_once_and_never_over_another() {
        let dir = TempDir::new("inbox-bible").unwrap();
        let (library, file) = (dir.join("library.db"), dir.join("QAV.xml"));
        std::fs::write(&file, BIBLE).unwrap();
        assert!(matches!(import(&library, file.clone(), Kind::Bible), Outcome::Bible(_, name) if name == "QAV"));
        assert_eq!(import(&library, file.clone(), Kind::Bible), Outcome::Same);
        for other in [BIBLE.replace("beginning", "start"), BIBLE.replace("Genesis", "Gen"), BIBLE.replace("</CHAPTER>", "<VERS vnumber=\"2\">And</VERS></CHAPTER>")] {
            std::fs::write(&file, other).unwrap();
            assert_eq!(import(&library, file.clone(), Kind::Bible), Outcome::Left);
        }
        std::fs::write(&file, &BIBLE[..BIBLE.len() / 2]).unwrap();
        assert_eq!(import(&library, file.clone(), Kind::Bible), Outcome::Unreadable);
        let db = Db::open(&library).unwrap();
        let bibles = db.bibles().unwrap();
        assert_eq!((bibles.len(), db.verses(bibles[0].0, 1, 1).unwrap()[0].text.as_str()), (1, "In the beginning"));
    }

    #[test]
    fn a_song_file_that_changes_or_is_cut_short_is_not_taken() {
        let dir = TempDir::new("inbox-song").unwrap();
        let (library, file) = (dir.join("library.db"), dir.join("Grace.xml"));
        std::fs::write(&file, "<song><properties>").unwrap();
        assert_eq!(import(&library, file.clone(), Kind::Song), Outcome::Unreadable);
        let song = crate::db::Song { title: "Grace".into(), lyrics: "Amazing grace".into(), ..Default::default() };
        std::fs::write(&file, crate::songfile::to_openlyrics(&song)).unwrap();
        let before = Found { path: file.clone(), seen: Seen { size: 1, ..Seen::of(&file).unwrap() }, kind: Kind::Song };
        assert_eq!(import_file(&library, &before, &HashSet::new(), None).unwrap(), Outcome::Later);
        let came = songs::Came { added: vec!["Grace".into()], ..Default::default() };
        assert_eq!(import(&library, file, Kind::Song), Outcome::Songs(came));
    }
}
