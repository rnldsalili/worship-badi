//! GStreamer is loaded at run time (`dlopen`), never linked: a system without it, or without the plugins a file needs,
//! still starts the app. Loading lowers every network source and streaming demuxer to rank none (`lock_out_network`),
//! and players are only given `file://` URIs.
//!
//! Looping is a segment seek that the bus's sync handler restarts without a flush, so passes follow without a gap. Not
//! playbin's `about-to-finish`: with a file that has both video and sound it deadlocks at the end with GStreamer 1.28.
//!
//! Threads: the appsink's callbacks and the bus's sync handler run on GStreamer's threads and only store the newest
//! sample, count it and `wake` the main thread. Everything else, reading the bus included, runs on GPUI's main thread;
//! `length_ms` runs on a background thread with a `GstDiscoverer` of its own.
//!
//! A library, plugin or tool used at run time needs its package in scripts/linux/package.sh and a check in install.sh.
//!
//! No `crate::` paths: `tests/video.rs` and `examples/video_demo.rs` include this file with `#[path]`.
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use gpui_kit::*;
use smol::channel::{Receiver, Sender};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[path = "video_frame.rs"]
mod frame;
pub use frame::{Clip, Progress};
use frame::{Closed, ClosedPlayers, Failed, Hold, Viewers, copy_size, pack_rows, refresh_every};

/// Also copies at a size nobody drew.
const IDLE: Duration = Duration::from_secs(3);
/// Sizes a player keeps copies at; drawing at a new one past this drops the one drawn longest ago.
const MAX_TARGETS: usize = 6;
/// For the views of a paused, ended or kept player, which no new frame redraws: without it the idle check would drop
/// the player and the next draw start it over.
const KEEP_ALIVE: Duration = Duration::from_secs(1);
const LOAD_TIMEOUT: Duration = Duration::from_secs(10);
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const NOT_MEDIA: &str = "it isn't a video or audio file this system can read";
const NO_DECODER: &str = "this system has no decoder for it";
const INSTALL: &str =
    "install GStreamer's good, bad and libav plugins; with those, convert it to an MP4 with H.264 video and AAC audio";

/// Whether a video can go under all that GPUI paints in an output's window: only on Windows.
pub fn goes_under(_video: Option<f32>, _window: &mut Window, _cx: &mut App) -> bool {
    false
}

pub fn video_plane(
    path: &Path,
    take: u64,
    repeat: bool,
    fit: ObjectFit,
    every: Duration,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    media_video(path, take, repeat, fit, every, window, cx)
}

/// Not known here: what waits for a video would wait for nothing.
pub fn ready(_path: &Path, _take: u64, _repeat: bool, _fit: ObjectFit, _window: &mut Window, _cx: &mut App) -> bool {
    true
}

pub fn video_layer(path: &Path, window: &mut Window, cx: &mut App) -> AnyElement {
    media_video(path, 0, true, ObjectFit::Cover, Duration::ZERO, window, cx)
}

/// `take` 0 is the shared, muted background player; a new take starts over. Muted unless `set_sound` names it. Small
/// copies already refresh at about 15 fps (`refresh_every`), so `_every` changes nothing here.
pub fn media_video(
    path: &Path,
    take: u64,
    repeat: bool,
    fit: ObjectFit,
    _every: Duration,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    let path = path.to_path_buf();
    // The frame is copied once layout knows the size it is drawn at.
    let picture = canvas(
        move |bounds, window, cx| current_frame(&path, take, repeat, bounds, fit, window, cx),
        |bounds, frame, window, _| {
            if let Some((image, at)) = frame
                && let Err(e) = window.paint_image(bounds, at, Corners::default(), image, 0, false)
            {
                log::error!("can't draw a video frame: {e:#}");
            }
        },
    );
    div().size_full().overflow_hidden().bg(black()).child(picture.size_full()).into_any_element()
}

/// Turned as the file says. A player of its own, never heard, opened paused on its first frame and closed on return.
/// Blocks while it decodes: run it off the main thread.
pub fn poster(path: &Path, fit: (u32, u32)) -> Result<image::RgbaImage> {
    let mut player = Player::open(path, false, false)?;
    player.pause();
    let opened = Instant::now();
    let size = loop {
        player.poll()?;
        if let Some(size) = player.video_size()? {
            break size;
        }
        ensure!(opened.elapsed() < LOAD_TIMEOUT, "no first frame within {} s", LOAD_TIMEOUT.as_secs());
        std::thread::sleep(Duration::from_millis(5));
    };
    let mut pixels = player.copy(size)?;
    pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|px| px.swap(0, 2));
    let still = image::RgbaImage::from_raw(size.0, size.1, pixels).context("a frame of the wrong size")?;
    Ok(if size.0 <= fit.0 && size.1 <= fit.1 { still } else { image::DynamicImage::from(still).thumbnail(fit.0, fit.1).into_rgba8() })
}

/// For a view that draws nothing of it now (Black covers it): its player plays on, so it is where it should be when
/// drawn again; a silent looping background (take 0) no view drew for `HOLD` pauses instead, and plays on from there
/// when one does.
pub fn keep(path: &Path, take: u64, repeat: bool, window: &mut Window, cx: &mut App) {
    let view = (window.window_handle().window_id(), window.current_view());
    let players = cx.default_global::<Players>();
    let key = players.key(path, take);
    let loud = players.sound.as_ref() == Some(&key);
    let entry = entry(&mut players.map, &players.clips, &mut players.closed, path, key, repeat);
    let Some(player) = &mut entry.player else { return };
    player.repeat = repeat;
    player.set_muted(!loud);
    // A silent looping background nobody draws (Black, a picture over it) pauses; drawn, it plays on.
    if entry.hold.kept(Instant::now(), take == 0 && repeat && !loud) {
        player.pause();
    }
    entry.viewers.keep(view, Instant::now());
    if !std::mem::replace(&mut players.ticking, true) {
        tick(cx);
    }
}

/// Plays from its first frame, where it was opened paused (cued for NEXT), or opened now.
pub fn start(path: &Path, take: u64, repeat: bool, cx: &mut App) {
    let players = cx.default_global::<Players>();
    let key = players.key(path, take);
    let entry = entry(&mut players.map, &players.clips, &mut players.closed, path, key, repeat);
    let Some(player) = &mut entry.player else { return };
    player.play();
    if !std::mem::replace(&mut players.ticking, true) {
        tick(cx);
    }
}

/// Every other player is muted at once.
pub fn set_sound(sound: Option<(&Path, u64)>, cx: &mut App) {
    let players = cx.default_global::<Players>();
    let sound = sound.map(|(path, take)| players.key(path, take));
    for (k, entry) in &mut players.map {
        if let Some(player) = &mut entry.player {
            player.set_muted(Some(k) != sound.as_ref());
        }
    }
    players.sound = sound;
}

/// Its volume in those open too, its start and end in those opened after this. A theme's background of the same file
/// stays silent and whole. Asks nothing of the disk.
pub fn set_clip(path: &Path, clip: Clip, cx: &mut App) {
    let players = cx.default_global::<Players>();
    // A file a player is open for has its canonical path remembered.
    if let Some(canonical) = players.canonical.get(path) {
        for ((_, take), entry) in players.map.iter().filter(|((p, _), _)| p == canonical) {
            if let Some(player) = entry.player.as_ref().filter(|_| *take != 0) {
                player.set_volume(clip.volume);
            }
        }
    }
    players.clips.insert(path.to_path_buf(), clip);
}

/// None until it has loaded, the first time.
pub fn progress(path: &Path, take: u64, cx: &App) -> Option<Progress> {
    let players = cx.try_global::<Players>()?;
    let path = players.canonical.get(path).cloned().unwrap_or_else(|| canonical(path));
    let key = (path, take);
    let Some(entry) = players.map.get(&key) else { return players.closed.get(&key).map(|closed| closed.progress(Instant::now())) };
    let player = entry.player.as_ref()?;
    let Some(length) = player.duration() else { return entry.from.map(|from| from.progress(Instant::now())) };
    Some(Progress { at: player.position(), length, paused: player.paused(), ended: player.ended() })
}

/// Whether its player is told to be heard; a closed one isn't.
pub fn heard(path: &Path, take: u64, cx: &App) -> bool {
    let Some(players) = cx.try_global::<Players>() else { return false };
    let path = players.canonical.get(path).cloned().unwrap_or_else(|| canonical(path));
    players.map.get(&(path, take)).and_then(|entry| entry.player.as_ref()).is_some_and(|player| !player.muted)
}

/// Whether it can't be played. Not so for one that was closed as nobody drew it: drawn again, it opens again.
pub fn failed(path: &Path, take: u64, cx: &App) -> bool {
    let Some(players) = cx.try_global::<Players>() else { return false };
    let path = players.canonical.get(path).cloned().unwrap_or_else(|| canonical(path));
    players.map.get(&(path, take)).is_some_and(|entry| entry.player.is_none())
}

/// Jumps to `to` seconds, for every view that draws it: a paused one stays paused, one that has ended plays on from there.
/// The views are to be redrawn.
pub fn seek(path: &Path, take: u64, to: f64, cx: &mut App) {
    with_player(path, take, cx, |closed| closed.seek(to, Instant::now()), |player| {
        let Some(length) = player.duration() else { return };
        let ended = player.ended();
        player.seek(frame::short_of_end(to, length));
        if ended {
            player.play();
        }
    });
}

/// Played after its end, it starts over. The views are to be redrawn.
pub fn set_paused(path: &Path, take: u64, paused: bool, cx: &mut App) {
    let change = |player: &mut Player| if paused { player.pause() } else { player.play() };
    with_player(path, take, cx, |closed| closed.set_paused(paused, Instant::now()), change);
}

/// Nothing without a player: one is only opened where it is drawn.
fn with_player(path: &Path, take: u64, cx: &mut App, closed: impl FnOnce(&mut Closed), change: impl FnOnce(&mut Player)) {
    let players = cx.default_global::<Players>();
    let key = players.key(path, take);
    if let Some(entry) = players.map.get_mut(&key) {
        let Some(player) = &mut entry.player else { return };
        match &mut entry.from {
            Some(from) if player.duration().is_none() => {
                closed(from);
                from.open(player);
            }
            _ => change(player),
        }
    } else if let Some(showing) = players.closed.get_mut(&key) {
        closed(showing);
    }
}

/// 0 when the file doesn't say. Errors when GStreamer is missing, can't read the file or has no decoder for part of it,
/// so the media bin refuses it at once. Blocks while it reads the file: run it off the main thread.
pub fn length_ms(path: &Path) -> Result<u64> {
    let gst = gst()?;
    let uri = file_uri(gst, path)?;
    let mut error = null_mut();
    // SAFETY: plain GStreamer calls with valid arguments; the discoverer and its result are unreffed
    // before returning, and the error is freed by `take_error`.
    unsafe {
        let discoverer = (gst.discoverer_new)(PROBE_TIMEOUT.as_nanos() as u64, &mut error);
        if discoverer.is_null() {
            bail!("GStreamer can't read files: {}", take_error(gst, error));
        }
        let info = (gst.discoverer_discover_uri)(discoverer, uri.as_ptr(), &mut error);
        (gst.object_unref)(discoverer);
        let kind = classify(gst, error);
        let reason = take_error(gst, error);
        if info.is_null() {
            bail!("GStreamer can't read the file: {reason}");
        }
        let result = (gst.discoverer_info_get_result)(info);
        let length = (gst.discoverer_info_get_duration)(info);
        let missing = c_strings((gst.discoverer_info_get_missing_elements_installer_details)(info))
            .iter()
            // "gstreamer|1.0|app|H.265 (Main Profile) decoder|decoder-video/x-h265, …": the 4th field.
            .filter_map(|detail| detail.split('|').nth(3).map(str::to_string))
            .collect::<Vec<_>>();
        (gst.object_unref)(info);
        match result {
            DISCOVERER_OK => Ok(if length == u64::MAX { 0 } else { length / 1_000_000 }),
            DISCOVERER_MISSING_PLUGINS => bail!("{NO_DECODER} ({}): {INSTALL}", missing.join(", ")),
            DISCOVERER_TIMEOUT => bail!("reading the file took too long"),
            _ if kind == Failure::NotFound || !path.exists() => bail!("the file is missing"),
            _ if kind == Failure::NotMedia => bail!("{NOT_MEDIA}"),
            _ => bail!("GStreamer can't read the file: {reason}"),
        }
    }
}

/// Whether GStreamer and its base plugins load here: false where `length_ms` and every player fail at
/// once. Loads them on the first call (tens of milliseconds; longer the first time GStreamer runs on
/// this system, while it builds its plugin registry), so call it from where a short wait is fine.
pub fn available() -> bool {
    gst().is_ok()
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// Opened if there is none. A background (take 0) that failed is tried again here; a media item is when it is shown the
/// next time, as a new take: opened again in this one, it would wait for a `start` that has already been.
fn entry<'a>(
    map: &'a mut HashMap<(PathBuf, u64), Entry>,
    clips: &HashMap<PathBuf, Clip>,
    closed: &mut ClosedPlayers,
    path: &Path,
    key: (PathBuf, u64),
    repeat: bool,
) -> &'a mut Entry {
    let (take, now) = (key.1, Instant::now());
    let entry = map.entry(key).or_insert_with_key(|key| {
        Entry::open(path, take, repeat, clips.get(path), Failed::default(), closed.remove(key))
    });
    if take == 0 && entry.player.is_none() && entry.failure.over(now) {
        *entry = Entry::open(path, take, repeat, clips.get(path), entry.failure, None);
    }
    entry.drawn = now;
    entry
}

fn current_frame(
    path: &Path,
    take: u64,
    repeat: bool,
    bounds: Bounds<Pixels>,
    fit: ObjectFit,
    window: &mut Window,
    cx: &mut App,
) -> Option<(Arc<RenderImage>, Bounds<Pixels>)> {
    let view = (window.window_handle().window_id(), window.current_view());
    let scale = window.scale_factor();
    let players = cx.default_global::<Players>();
    let key = players.key(path, take);
    let loud = players.sound.as_ref() == Some(&key);
    let entry = entry(&mut players.map, &players.clips, &mut players.closed, path, key, repeat);
    if entry.hold.drawn(entry.drawn)
        && let Some(player) = &mut entry.player
    {
        player.play();
    }
    let (mut freed, mut redraw) = (vec![], vec![]);
    let shown = entry.show(view, bounds, &fit, scale, repeat, loud, &mut freed).unwrap_or_else(|e| {
        let (images, views) = entry.fail(path, &e);
        freed.extend(images);
        redraw = views;
        None
    });
    let start = entry.player.is_some() && !std::mem::replace(&mut players.ticking, true);
    for image in freed {
        cx.drop_image(image, Some(window));
    }
    for view in redraw {
        cx.notify(view);
    }
    if start {
        tick(cx);
    }
    shown
}

fn tick(cx: &mut App) {
    cx.spawn(async move |cx| {
        loop {
            let timer = cx.background_executor().timer(KEEP_ALIVE / 2);
            smol::future::or(async { _ = WAKE.1.recv().await }, timer).await;
            let ticking = cx.update(|cx| {
                let players = cx.global_mut::<Players>();
                let (mut freed, mut redraw) = (vec![], vec![]);
                let closed = &mut players.closed;
                players.map.retain(|key, entry| {
                    // Failed entries stay, so each bad file is logged once (`Failed`).
                    if entry.player.is_some() && entry.drawn.elapsed() >= IDLE {
                        freed.extend(entry.targets.drain(..).filter_map(|t| t.image));
                        if let Some(showing) = entry.closed(key.1) {
                            closed.insert(key.clone(), showing);
                        }
                        return false;
                    }
                    entry.tick(&key.0, &mut freed, &mut redraw);
                    true
                });
                players.ticking = players.map.values().any(|e| e.player.is_some());
                let ticking = players.ticking;
                for image in freed {
                    cx.drop_image(image, None);
                }
                for view in redraw {
                    cx.notify(view);
                }
                ticking
            });
            if !ticking {
                break;
            }
        }
    })
    .detach();
}

/// Wakes the ticker. Holds one wake: those sent while it is pending fold into it, so a tick polls every player once.
static WAKE: LazyLock<(Sender<()>, Receiver<()>)> = LazyLock::new(|| smol::channel::bounded(1));

/// Any thread: a new frame, or a bus message `poll` reads.
fn wake() {
    _ = WAKE.0.try_send(());
}

fn log_error(path: &Path, e: &anyhow::Error) {
    log::error!("can't play video {}: {e:#}", path.display());
}

type ViewId = (WindowId, EntityId);

#[derive(Default)]
struct Players {
    /// 0 = backgrounds.
    map: HashMap<(PathBuf, u64), Entry>,
    sound: Option<(PathBuf, u64)>,
    ticking: bool,
    /// `set_clip`'s, by the path it was given: the media bin's, as its slides name it.
    clips: HashMap<PathBuf, Clip>,
    closed: ClosedPlayers,
    /// Each path asked for, canonical: views ask at the frame rate, and resolving a path reads the disk.
    canonical: HashMap<PathBuf, PathBuf>,
}

impl Global for Players {}

impl Players {
    /// By canonical path, so two spellings of one file share a player.
    fn key(&mut self, path: &Path, take: u64) -> (PathBuf, u64) {
        if let Some(canonical) = self.canonical.get(path) {
            return (canonical.clone(), take);
        }
        // Themes and the media bin name a handful of files: past that, start over rather than grow.
        if self.canonical.len() >= 64 {
            self.canonical.clear();
        }
        let resolved = canonical(path);
        self.canonical.insert(path.to_path_buf(), resolved.clone());
        (resolved, take)
    }
}

struct Entry {
    /// None: the file can't be played (already logged).
    player: Option<Player>,
    drawn: Instant,
    targets: Vec<Target>,
    viewers: Viewers<ViewId>,
    hold: Hold,
    failure: Failed,
    /// What its player started from, until that has loaded.
    from: Option<Closed>,
}

impl Default for Entry {
    fn default() -> Self {
        Entry {
            player: None,
            drawn: Instant::now(),
            targets: Vec::new(),
            viewers: Viewers::default(),
            hold: Hold::default(),
            failure: Failed::default(),
            from: None,
        }
    }
}

impl Closed {
    /// Its next player, before that has loaded, goes to where it would be by now.
    fn open(&self, player: &mut Player) {
        let (at, plays) = self.opens(Instant::now());
        player.start_at(at);
        if plays { player.play() } else { player.pause() }
    }
}

impl Entry {
    /// Take 0 (backgrounds, previews, thumbnails) is never heard, so it decodes no sound at all.
    fn open(path: &Path, take: u64, repeat: bool, clip: Option<&Clip>, failure: Failed, from: Option<Closed>) -> Self {
        let mut entry = Entry { failure, from, ..Entry::default() };
        match Player::open(path, repeat, take != 0) {
            Ok(player) => {
                let player = entry.player.insert(player);
                // A media take waits on its first frame (for NEXT) until `start`.
                if take != 0 {
                    player.pause();
                    let clip = clip.copied().unwrap_or_default();
                    player.set_clip(from.map_or(clip, |from| from.clip(clip.volume)));
                    if let Some(from) = from {
                        from.open(player);
                    }
                }
            }
            Err(e) => _ = entry.fail(path, &e),
        }
        entry
    }

    /// Images it replaces go to `freed`. None while the file loads.
    #[allow(clippy::too_many_arguments)]
    fn show(
        &mut self,
        view: ViewId,
        bounds: Bounds<Pixels>,
        fit: &ObjectFit,
        scale: f32,
        repeat: bool,
        loud: bool,
        freed: &mut Vec<Arc<RenderImage>>,
    ) -> Result<Option<(Arc<RenderImage>, Bounds<Pixels>)>> {
        let Some(player) = &mut self.player else { return Ok(None) };
        player.repeat = repeat;
        player.set_muted(!loud);
        let Some((width, height)) = player.video_size()? else {
            // Still loading: redrawn once the first frame is ready.
            self.viewers.drew(view, 0, Instant::now(), Duration::ZERO);
            return Ok(None);
        };
        if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
            return Ok(None);
        }
        let at = fit.get_bounds(bounds, size(DevicePixels(width as i32), DevicePixels(height as i32)));
        let copy = copy_size((width, height), (f32::from(at.size.width) * scale, f32::from(at.size.height) * scale));
        let ix = match self.targets.iter().position(|t| t.size == copy) {
            Some(ix) => ix,
            None => {
                if self.targets.len() >= MAX_TARGETS
                    && let Some(oldest) = (0..self.targets.len()).min_by_key(|&i| self.targets[i].drawn)
                {
                    freed.extend(self.targets.swap_remove(oldest).image);
                }
                self.targets.push(Target::new(copy));
                self.targets.len() - 1
            }
        };
        if let Some(biggest) = self.targets.iter().map(|t| t.size).max() {
            player.scale_to(biggest);
        }
        let target = &mut self.targets[ix];
        let now = Instant::now();
        target.drawn = now;
        let every = refresh_every(copy);
        // A new copy's first frame comes at once; after that, small copies wait their turn.
        if player.frames > target.frame && (target.image.is_none() || now.duration_since(target.made) >= every) {
            let pixels = player.copy(copy)?;
            let frame = image::RgbaImage::from_raw(copy.0, copy.1, pixels).context("a frame of the wrong size")?;
            freed.extend(target.image.replace(Arc::new(RenderImage::new([image::Frame::new(frame)]))));
            (target.frame, target.made) = (player.frames, now);
        }
        self.viewers.drew(view, target.frame, now, every);
        Ok(target.image.clone().map(|image| (image, at)))
    }

    fn tick(&mut self, path: &Path, freed: &mut Vec<Arc<RenderImage>>, redraw: &mut Vec<EntityId>) {
        let Some(player) = &mut self.player else { return };
        if let Err(e) = player.poll() {
            let (images, views) = self.fail(path, &e);
            freed.extend(images);
            redraw.extend(views);
            return;
        }
        redraw.extend(self.viewers.due(player.frames, Instant::now()).into_iter().map(|(_, view)| view));
        // No new frame (paused, ended, still loading): redrawn now and then, its views keep it.
        if self.drawn.elapsed() >= KEEP_ALIVE {
            redraw.extend(self.viewers.take().into_iter().map(|(_, view)| view));
        }
        self.targets.retain_mut(|t| {
            let keep = t.drawn.elapsed() < IDLE;
            if !keep {
                freed.extend(t.image.take());
            }
            keep
        });
    }

    /// For its next player, as this one is closed; take 0 starts over.
    fn closed(&self, take: u64) -> Option<Closed> {
        let player = self.player.as_ref().filter(|_| take != 0)?;
        let Some(length) = player.duration() else { return self.from };
        let was = Progress { at: player.position(), length, paused: player.paused(), ended: player.ended() };
        Some(Closed::new(was, player.repeat, player.clip, Instant::now()))
    }

    fn fail(&mut self, path: &Path, e: &anyhow::Error) -> (Vec<Arc<RenderImage>>, Vec<EntityId>) {
        let played = self.player.take().is_some_and(|player| player.frames > 0);
        if self.failure.failed(Instant::now(), played) {
            log_error(path, e);
        }
        let images = self.targets.drain(..).filter_map(|t| t.image).collect();
        (images, self.viewers.take().into_iter().map(|(_, view)| view).collect())
    }
}

struct Target {
    size: (u32, u32),
    image: Option<Arc<RenderImage>>,
    /// 0: none yet.
    frame: u64,
    made: Instant,
    drawn: Instant,
}

impl Target {
    fn new(size: (u32, u32)) -> Self {
        Target { size, image: None, frame: 0, made: Instant::now(), drawn: Instant::now() }
    }
}

/// Looping, each pass asks for the next before it ends (`segment_done`). `position`, `duration` and `seek` count from
/// the start of its `Clip`'s part.
pub(crate) struct Player {
    gst: &'static Gst,
    playbin: *mut c_void,
    bus: *mut c_void,
    /// The appsink, which `playbin` holds.
    sink: *mut c_void,
    /// The size frames are scaled to before `playbin` converts them, which `playbin` holds; null without one.
    size: *mut c_void,
    /// What the streaming threads hand over.
    shared: Arc<Shared>,
    /// Plays again from the start at the end.
    pub(crate) repeat: bool,
    muted: bool,
    paused: bool,
    clip: Clip,
    /// Where the part it plays starts in the file, in seconds, once loaded.
    from: f64,
    /// Where in that part it starts, the first time.
    start: f64,
    length: Option<f64>,
    /// Holds there until `play`.
    ended: bool,
    pub(crate) frames: u64,
    /// The video's own size (square pixels), from its first frame.
    native: Option<(u32, u32)>,
    scaled: Option<(u32, u32)>,
    frame: Option<Sample>,
    opened: Instant,
    has_video: Option<bool>,
    /// What the file needs that this system lacks, as GStreamer names it ("H.265 (Main Profile) decoder").
    missing: Vec<String>,
    /// The last seek asked for segments: each pass ends with `SEGMENT_DONE`, not EOS.
    looping: std::cell::Cell<bool>,
    /// Where it last was, or was last sent: GStreamer has no answer while a seek is under way.
    at: std::cell::Cell<f64>,
}

struct Shared {
    gst: &'static Gst,
    sample: Mutex<Option<Sample>>,
    frames: AtomicU64,
    repeat: AtomicBool,
    /// Where a pass starts and ends in the file, in ns; -1: where the file ends.
    from: AtomicI64,
    to: AtomicI64,
    /// The pipeline, whose own `SEGMENT_DONE` starts the next pass.
    playbin: std::sync::atomic::AtomicPtr<c_void>,
    /// `next_pass` failed: `poll` starts the pass instead.
    stalled: AtomicBool,
}

impl Player {
    /// Call it on the main thread, where it is polled.
    pub(crate) fn open_here(path: &Path, repeat: bool) -> Result<Self> {
        Self::open(path, repeat, true)
    }

    /// `open_here`; without `sound`, no sound is decoded or played, whatever `set_muted` says.
    fn open(path: &Path, repeat: bool, sound: bool) -> Result<Self> {
        let gst = gst()?;
        let uri = file_uri(gst, path)?;
        let shared = Arc::new(Shared {
            gst,
            sample: Mutex::new(None),
            frames: AtomicU64::new(0),
            repeat: AtomicBool::new(repeat),
            from: AtomicI64::new(0),
            to: AtomicI64::new(-1),
            playbin: Default::default(),
            stalled: AtomicBool::new(false),
        });
        // SAFETY: plain GStreamer calls with valid arguments, each property given the type it is
        // declared with. The callbacks get a strong reference to `shared` each, released by the destroy
        // notifications when the elements go.
        unsafe {
            let playbin = (gst.element_factory_make)(c"playbin".as_ptr(), null());
            ensure!(!playbin.is_null(), "GStreamer has no playbin: install its base plugins");
            (gst.object_ref_sink)(playbin);
            shared.playbin.store(playbin, Ordering::Release);
            // Made first, so a player that fails below is stopped and freed by `drop`.
            let mut player = Player {
                gst,
                playbin,
                bus: (gst.element_get_bus)(playbin),
                sink: null_mut(),
                size: null_mut(),
                shared: shared.clone(),
                repeat,
                muted: true,
                paused: false,
                clip: Clip::default(),
                from: 0.0,
                start: 0.0,
                length: None,
                ended: false,
                frames: 0,
                native: None,
                scaled: None,
                frame: None,
                opened: Instant::now(),
                has_video: None,
                missing: Vec::new(),
                looping: std::cell::Cell::new(false),
                at: std::cell::Cell::new(0.0),
            };
            let sink = (gst.element_factory_make)(c"appsink".as_ptr(), null());
            ensure!(!sink.is_null(), "GStreamer has no appsink: install its base plugins");
            player.sink = sink;
            player.set_caps(None);
            // Frames are taken as they are due; keep no extra reference to the last one.
            (gst.object_set)(sink, c"enable-last-sample".as_ptr(), 0 as c_int, null::<c_char>());
            let callbacks = AppSinkCallbacks {
                eos: null(),
                new_preroll: Some(new_preroll),
                new_sample: Some(new_sample),
                new_event: null(),
                propose_allocation: null(),
                reserved: [null_mut(); 2],
            };
            let data = Arc::into_raw(shared.clone()).cast_mut().cast();
            (gst.app_sink_set_callbacks)(sink, &callbacks, data, Some(release_shared));
            let flags = PLAY_FLAG_VIDEO | PLAY_FLAG_SOFT_VOLUME | PLAY_FLAG_DEINTERLACE | if sound { PLAY_FLAG_AUDIO } else { 0 };
            (gst.object_set)(playbin, c"flags".as_ptr(), flags, null::<c_char>());
            (gst.object_set)(playbin, c"video-sink".as_ptr(), sink, null::<c_char>());
            // A phone's upright video is stored on its side: videoflip turns the frames as the file says and passes
            // others through. It is in the good plugins; without it such a video shows as it is stored.
            for filter in [c"videoflip video-direction=auto ! videoscale ! capsfilter name=size", c"videoscale ! capsfilter name=size"] {
                let mut error = null_mut();
                let filter = (gst.parse_bin_from_description)(filter.as_ptr(), 1, &mut error);
                if error.is_null() && !filter.is_null() {
                    (gst.object_set)(playbin, c"video-filter".as_ptr(), filter, null::<c_char>());
                    player.size = (gst.bin_get_by_name)(filter, c"size".as_ptr());
                    break;
                }
                if !error.is_null() {
                    log::debug!("video: {}", take_error(gst, error));
                }
                if !filter.is_null() {
                    (gst.object_unref)((gst.object_ref_sink)(filter));
                }
            }
            (gst.object_set)(playbin, c"mute".as_ptr(), 1 as c_int, null::<c_char>());
            (gst.object_set)(playbin, c"uri".as_ptr(), uri.as_ptr(), null::<c_char>());
            // The system's clock, not the sound card's: the sound card's stops for a moment where a looping
            // file with sound starts over (its decoder drains), and the picture, timed by it, stalled 75–150 ms.
            let clock = (gst.system_clock_obtain)();
            (gst.pipeline_use_clock)(playbin, clock);
            (gst.object_unref)(clock);
            if !player.bus.is_null() {
                let data = Arc::into_raw(shared.clone()).cast_mut().cast();
                (gst.bus_set_sync_handler)(player.bus, Some(segment_done), data, Some(release_shared));
            }
            let handler = element_setup as unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void);
            (gst.signal_connect_data)(playbin, c"element-setup".as_ptr(), handler as *const c_void, null_mut(), None, 0);
            // Loads in the background, paused: `poll` notices when it has (and then, looping, starts the
            // first pass as a segment and plays), or why not.
            if (gst.element_set_state)(playbin, STATE_PAUSED) == STATE_CHANGE_FAILURE {
                player.poll()?;
                bail!("GStreamer can't play the file");
            }
            Ok(player)
        }
    }

    pub(crate) fn poll(&mut self) -> Result<()> {
        let gst = self.gst;
        self.shared.repeat.store(self.repeat, Ordering::Relaxed);
        let mut failed = None;
        let mut loaded = false;
        // SAFETY: plain GStreamer calls; each message is read while held and unreffed after.
        unsafe {
            loop {
                let message = (gst.bus_pop_filtered)(self.bus, POLLED);
                if message.is_null() {
                    break;
                }
                match (*message.cast::<Message>()).kind {
                    MESSAGE_ERROR if failed.is_none() => {
                        let (mut error, mut debug) = (null_mut(), null_mut());
                        (gst.message_parse_error)(message, &mut error, &mut debug);
                        let debug = take_string(gst, debug);
                        failed = Some((classify(gst, error), take_error(gst, error), debug));
                    }
                    MESSAGE_WARNING => {
                        let (mut error, mut debug) = (null_mut(), null_mut());
                        (gst.message_parse_warning)(message, &mut error, &mut debug);
                        let debug = take_string(gst, debug);
                        log::warn!("video: {} ({debug})", take_error(gst, error));
                    }
                    MESSAGE_ELEMENT if (gst.is_missing_plugin_message)(message) != 0 => {
                        let what = take_string(gst, (gst.missing_plugin_message_get_description)(message));
                        log::warn!("video: GStreamer is missing {what}");
                        self.missing.push(what);
                    }
                    MESSAGE_ASYNC_DONE => loaded = true,
                    // Played to its end with repeat on. A looping pass ends in `SEGMENT_DONE`, which `segment_done`
                    // has already answered; EOS all the same (MPEG-TS ends its second pass so) starts over here.
                    MESSAGE_EOS if self.repeat => self.seek_to(0.0),
                    MESSAGE_SEGMENT_DONE if self.repeat => {
                        if !self.looping.get() {
                            self.seek_to(0.0);
                        }
                    }
                    MESSAGE_EOS | MESSAGE_SEGMENT_DONE => self.ended = true,
                    _ => {}
                }
                (gst.mini_object_unref)(message);
            }
        }
        if let Some((kind, error, debug)) = failed {
            log::debug!("video: {error} ({debug})");
            bail!(self.describe(kind, &error));
        }
        // `next_pass` couldn't start the next pass: start over from here instead of stopping for good.
        if self.shared.stalled.swap(false, Ordering::AcqRel) && self.repeat {
            self.seek_to(0.0);
        }
        if self.length.is_none() {
            if loaded {
                let length = self.query(true).filter(|l| *l > 0.0).context("the file has no duration")?;
                let (from, to) = self.clip.span(length);
                (self.from, self.length) = (from, Some(to - from));
                self.shared.from.store(ns(from), Ordering::Relaxed);
                self.shared.to.store(if to < length { ns(to) } else { -1 }, Ordering::Relaxed);
                let mut videos: c_int = 0;
                // SAFETY: `n-video` is a gint property, read into a gint.
                unsafe { (gst.object_get)(self.playbin, c"n-video".as_ptr(), &mut videos as *mut c_int, null::<c_char>()) };
                self.has_video = Some(videos > 0);
                let start = std::mem::take(&mut self.start).min(to - from);
                if from + start > 0.0 {
                    // The file's first frame. Paused since it opened, the sink is given no other until the seek.
                    self.shared.sample.lock().unwrap_or_else(|e| e.into_inner()).take();
                }
                if self.repeat || from + start > 0.0 || to < length {
                    self.seek_to(start);
                }
                if !self.paused {
                    self.set_state(STATE_PLAYING);
                }
            } else if self.opened.elapsed() >= LOAD_TIMEOUT {
                bail!("it didn't load within {} s", LOAD_TIMEOUT.as_secs());
            }
        }
        let frames = self.shared.frames.load(Ordering::Acquire);
        if frames != self.frames
            && !self.waits()
            && let Some(sample) = self.shared.sample.lock().unwrap_or_else(|e| e.into_inner()).take()
        {
            // Before `scale_to`, frames come at the video's own size.
            if self.native.is_none() {
                self.native = sample.size(gst);
            }
            self.frame = Some(sample);
            self.frames = frames;
        }
        Ok(())
    }

    pub(crate) fn set_muted(&mut self, muted: bool) {
        if muted != self.muted {
            self.muted = muted;
            // SAFETY: `mute` is a gboolean property.
            unsafe { (self.gst.object_set)(self.playbin, c"mute".as_ptr(), c_int::from(muted), null::<c_char>()) };
        }
    }

    /// 0 (silent) to 1 (the file's own level).
    pub(crate) fn set_volume(&self, volume: f32) {
        let volume = f64::from(volume.clamp(0.0, 1.0));
        // SAFETY: `volume` is a gdouble property.
        unsafe { (self.gst.object_set)(self.playbin, c"volume".as_ptr(), volume, null::<c_char>()) };
    }

    /// How it plays. Its start and end count if it hasn't loaded yet.
    pub(crate) fn set_clip(&mut self, clip: Clip) {
        self.clip = clip;
        self.set_volume(clip.volume);
    }

    /// Opened, it goes there before anything of it is seen or heard.
    pub(crate) fn start_at(&mut self, to: f64) {
        self.start = to;
        self.at.set(to);
    }

    /// Still loading, at the file's first frame, with a start of its own to go to: nothing of it may be seen or heard.
    fn waits(&self) -> bool {
        (self.clip.start_ms > 0 || self.start > 0.0) && self.length.is_none()
    }

    pub(crate) fn paused(&self) -> bool {
        self.paused
    }

    pub(crate) fn ended(&self) -> bool {
        self.ended
    }

    pub(crate) fn pause(&mut self) {
        self.paused = true;
        self.set_state(STATE_PAUSED);
    }

    /// Plays on; at the end of a file played once, from the start again.
    pub(crate) fn play(&mut self) {
        self.paused = false;
        if std::mem::take(&mut self.ended) {
            self.seek_to(0.0);
        }
        // Once loaded, `poll` starts it.
        if !self.waits() {
            self.set_state(STATE_PLAYING);
        }
    }

    /// Its length once it has played to the end.
    pub(crate) fn position(&self) -> f64 {
        match self.length {
            Some(length) if self.ended => length,
            _ => {
                let at = self.query(false).map_or(self.at.get(), |at| (at - self.from).max(0.0));
                self.at.set(at);
                at
            }
        }
    }

    pub(crate) fn duration(&self) -> Option<f64> {
        self.length
    }

    /// Jumps to `to` seconds into the part it plays: exactly, not to the nearest key frame.
    /// After the end of a file played once it waits there, paused, for `play`: the pipeline is still playing at
    /// its end and would play on from `to` while `ended` said otherwise.
    pub(crate) fn seek(&mut self, to: f64) {
        let Some(length) = self.length else { return };
        if std::mem::take(&mut self.ended) {
            self.pause();
        }
        self.seek_to(to.clamp(0.0, length));
    }

    /// A flushing seek to `to` seconds into the part it plays, which plays to that part's end; looping, as a segment,
    /// so the pass ends in `SEGMENT_DONE` and goes round again.
    fn seek_to(&self, to: f64) {
        self.looping.set(self.repeat);
        self.at.set(to);
        let flags = SEEK_FLUSH | SEEK_ACCURATE | if self.repeat { SEEK_SEGMENT } else { 0 };
        if !self.shared.seek(self.playbin, flags, ns(self.from + to)) {
            log::error!("video: can't seek to {to} s");
        }
    }

    fn set_state(&self, state: c_int) {
        // SAFETY: plain GStreamer call on a live pipeline.
        if unsafe { (self.gst.element_set_state)(self.playbin, state) } == STATE_CHANGE_FAILURE {
            log::error!("video: can't change to state {state}");
        }
    }

    /// With `length`, the duration.
    fn query(&self, length: bool) -> Option<f64> {
        let mut ns = -1i64;
        let query = if length { self.gst.element_query_duration } else { self.gst.element_query_position };
        // SAFETY: plain GStreamer call; `ns` is live.
        let known = unsafe { query(self.playbin, FORMAT_TIME, &mut ns) } != 0;
        (known && ns >= 0).then(|| ns as f64 / 1e9)
    }

    /// None until the file has loaded and its first frame is in.
    pub(crate) fn video_size(&self) -> Result<Option<(u32, u32)>> {
        if self.has_video == Some(false) {
            match self.missing.is_empty() {
                true => bail!("it has no video"),
                false => bail!("{NO_DECODER} ({}): {INSTALL}", self.missing.join(", ")),
            }
        }
        Ok(self.native)
    }

    /// Has GStreamer convert each frame at `size` (the biggest copy drawn), not at the video's own size: a 4K file
    /// drawn at 1080p is converted and copied at 1080p. A new size takes effect from a coming frame; until then
    /// `copy` scales what it has.
    fn scale_to(&mut self, size: (u32, u32)) {
        let size = (Some(size) != self.native).then_some(size);
        if size != self.scaled {
            self.scaled = size;
            if !self.size.is_null() {
                // Scaled as decoded, then converted: a 4K file at 1080p takes a fifth of the time of both in one step.
                let caps = size.map_or("video/x-raw".into(), |(width, height)| format!("video/x-raw,width={width},height={height}"));
                self.set(self.size, CString::new(caps).unwrap_or_default());
            }
            self.set_caps(size);
            // SAFETY: plain GStreamer calls on the live appsink; the event is handed over. Upstream (playbin's
            // converter and scaler) asks for the new caps before its next frame.
            unsafe { (self.gst.element_send_event)(self.sink, (self.gst.event_new_reconfigure)()) };
        }
    }

    fn set_caps(&self, size: Option<(u32, u32)>) {
        self.set(self.sink, caps(size));
    }

    /// The `caps` of the appsink or of `size`.
    fn set(&self, element: *mut c_void, caps: CString) {
        // SAFETY: `caps` is a GstCaps property; the caps made here are released after it took its own reference.
        unsafe {
            let caps = (self.gst.caps_from_string)(caps.as_ptr());
            (self.gst.object_set)(element, c"caps".as_ptr(), caps, null::<c_char>());
            (self.gst.mini_object_unref)(caps);
        }
    }

    /// The newest frame at `size`, BGRA, rows packed: the frame's own pixels when it is that size, else a scaled
    /// copy (smaller, or bigger for the few frames before `scale_to` takes effect).
    pub(crate) fn copy(&self, size: (u32, u32)) -> Result<Vec<u8>> {
        let frame = self.frame.as_ref().context("no frame yet")?;
        let video = frame.size(self.gst).context("a frame without a size")?;
        frame.read(self.gst, |bytes| {
            let (width, height) = (video.0 as usize, video.1 as usize);
            let pitch = bytes.len() / height;
            ensure!(pitch >= width * 4, "a frame of {} bytes for {width}×{height}", bytes.len());
            Ok(if size == video { pack_rows(bytes, pitch, width * 4, height) } else { shrink(bytes, pitch, video, size) })
        })
    }

    fn describe(&self, kind: Failure, error: &str) -> String {
        if !self.missing.is_empty() || kind == Failure::NoPlugin {
            let missing = if self.missing.is_empty() { error.to_string() } else { self.missing.join(", ") };
            return format!("{NO_DECODER} ({missing}): {INSTALL}");
        }
        match kind {
            Failure::NotFound => "the file is missing".into(),
            Failure::NotMedia => NOT_MEDIA.into(),
            _ => error.to_string(),
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // SAFETY: stops the streaming threads before the pipeline is freed; nothing uses it after.
        unsafe {
            (self.gst.element_set_state)(self.playbin, STATE_NULL);
            if !self.bus.is_null() {
                (self.gst.object_unref)(self.bus);
            }
            if !self.size.is_null() {
                (self.gst.object_unref)(self.size);
            }
            (self.gst.object_unref)(self.playbin);
        }
    }
}

fn ns(secs: f64) -> i64 {
    (secs * 1e9).round() as i64
}

/// What the appsink takes: BGRA in square pixels at the video's own size, or at `size`. At a size, with no pixel
/// aspect ratio: GStreamer picks the one that keeps the picture's shape, never adding borders when `size` is a pixel off.
fn caps(size: Option<(u32, u32)>) -> CString {
    let caps = match size {
        None => "video/x-raw,format=BGRA,pixel-aspect-ratio=1/1".to_string(),
        Some((width, height)) => format!("video/x-raw,format=BGRA,width={width},height={height}"),
    };
    CString::new(caps).unwrap_or_default()
}

/// The newest sample at the video's size in `to`, each pixel the average of up to 4×4 pixels spread
/// over the area it covers: smooth enough for a preview, and it reads at most 16 pixels per pixel made.
fn shrink(bytes: &[u8], pitch: usize, from: (u32, u32), to: (u32, u32)) -> Vec<u8> {
    // The source pixels (at most 4) sampled for each output pixel along one axis.
    let samples = |from: u32, to: u32| -> Vec<Vec<usize>> {
        (0..to as usize)
            .map(|i| {
                let start = i * from as usize / to as usize;
                let end = ((i + 1) * from as usize / to as usize).max(start + 1).min(from as usize);
                let n = (end - start).min(4);
                (0..n).map(|k| start + k * (end - start) / n).collect()
            })
            .collect()
    };
    let (xs, ys) = (samples(from.0, to.0), samples(from.1, to.1));
    let mut out = Vec::with_capacity(to.0 as usize * to.1 as usize * 4);
    for rows in &ys {
        for cols in &xs {
            let mut sum = [0u32; 4];
            for &y in rows {
                for &x in cols {
                    let px = &bytes[y * pitch + x * 4..][..4];
                    sum.iter_mut().zip(px).for_each(|(s, &b)| *s += u32::from(b));
                }
            }
            let n = (rows.len() * cols.len()) as u32;
            out.extend(sum.map(|s| ((s + n / 2) / n) as u8));
        }
    }
    out
}

/// A held `GstSample`: a decoded frame and its caps. GStreamer's reference counting is thread-safe.
struct Sample(*mut c_void);

// SAFETY: a GstSample is immutable once made and reference-counted atomically.
unsafe impl Send for Sample {}

impl Sample {
    fn size(&self, gst: &Gst) -> Option<(u32, u32)> {
        let (mut width, mut height) = (0, 0);
        // SAFETY: the caps and structure are borrowed from the sample, which this holds.
        unsafe {
            let caps = (gst.sample_get_caps)(self.0);
            let structure = if caps.is_null() { null_mut() } else { (gst.caps_get_structure)(caps, 0) };
            if structure.is_null()
                || (gst.structure_get_int)(structure, c"width".as_ptr(), &mut width) == 0
                || (gst.structure_get_int)(structure, c"height".as_ptr(), &mut height) == 0
            {
                return None;
            }
        }
        (width > 0 && height > 0).then_some((width as u32, height as u32))
    }

    fn read<T>(&self, gst: &Gst, read: impl FnOnce(&[u8]) -> Result<T>) -> Result<T> {
        // SAFETY: the buffer is borrowed from the sample, which this holds; the mapping is read only
        // within its size and unmapped before returning.
        unsafe {
            let buffer = (gst.sample_get_buffer)(self.0);
            ensure!(!buffer.is_null(), "a frame without pixels");
            let mut map = std::mem::zeroed::<MapInfo>();
            ensure!((gst.buffer_map)(buffer, &mut map, MAP_READ) != 0, "can't read a frame");
            let read = match map.data.is_null() {
                true => Err(anyhow!("a frame without pixels")),
                false => read(std::slice::from_raw_parts(map.data, map.size)),
            };
            (gst.buffer_unmap)(buffer, &mut map);
            read
        }
    }
}

impl Drop for Sample {
    fn drop(&mut self) {
        if let Some(gst) = GST.get().and_then(|g| g.as_ref().ok()) {
            // SAFETY: releases the reference this holds.
            unsafe { (gst.mini_object_unref)(self.0) };
        }
    }
}

/// The appsink's new frame while playing (streaming thread): kept as the newest, and counted.
unsafe extern "C" fn new_sample(sink: *mut c_void, data: *mut c_void) -> c_int {
    // SAFETY: `data` is the `Shared` the player handed the appsink, alive until the destroy notification.
    let shared = unsafe { &*data.cast::<Shared>() };
    // SAFETY: called by the appsink with itself, which has a sample to pull.
    shared.store(unsafe { (shared.gst.app_sink_pull_sample)(sink) });
    FLOW_OK
}

/// The appsink's frame on loading, and after a seek while paused (streaming thread).
unsafe extern "C" fn new_preroll(sink: *mut c_void, data: *mut c_void) -> c_int {
    // SAFETY: as in `new_sample`.
    let shared = unsafe { &*data.cast::<Shared>() };
    // SAFETY: called by the appsink with itself, which has a preroll sample to pull.
    shared.store(unsafe { (shared.gst.app_sink_pull_preroll)(sink) });
    FLOW_OK
}

impl Shared {
    fn store(&self, sample: *mut c_void) {
        if sample.is_null() {
            return;
        }
        // The old sample, if the main thread never took it, is released here, outside the lock.
        let old = self.sample.lock().unwrap_or_else(|e| e.into_inner()).replace(Sample(sample));
        self.frames.fetch_add(1, Ordering::Release);
        wake();
        drop(old);
    }

    /// Plays from `from` ns into the file to the pass's end. False when the pipeline can't.
    fn seek(&self, playbin: *mut c_void, flags: c_int, from: i64) -> bool {
        let to = self.to.load(Ordering::Relaxed);
        // SAFETY: plain GStreamer call on a live pipeline.
        unsafe { (self.gst.element_seek)(playbin, 1.0, FORMAT_TIME, flags, SEEK_TYPE_SET, from, SEEK_TYPE_SET, to) != 0 }
    }
}

/// Every message, on the thread that posts it: one `poll` reads wakes the ticker. The pipeline's own `SEGMENT_DONE`
/// (a looping pass has been read to its end) asks for the start again at once, without a flush, so playback runs on
/// without a gap. The seek can't be made on a streaming thread, so GStreamer makes it on one of its own.
unsafe extern "C" fn segment_done(_bus: *mut c_void, message: *mut c_void, data: *mut c_void) -> c_int {
    // SAFETY: `data` is the `Shared` given with the handler, alive until it is released; `message` is live.
    let (shared, message) = unsafe { (&*data.cast::<Shared>(), &*message.cast::<Message>()) };
    if message.kind & POLLED != 0 {
        wake();
    }
    let playbin = shared.playbin.load(Ordering::Acquire);
    if message.kind == MESSAGE_SEGMENT_DONE && message.src == playbin && shared.repeat.load(Ordering::Relaxed) {
        // SAFETY: one more reference to `shared` for the call, released by `release_shared` after it. GStreamer
        // holds the pipeline until then.
        unsafe {
            Arc::increment_strong_count(data.cast::<Shared>().cast_const());
            (shared.gst.element_call_async)(playbin, Some(next_pass), data, Some(release_shared));
        }
    }
    BUS_PASS
}

/// Starts the next pass of a looping player (one of GStreamer's threads).
unsafe extern "C" fn next_pass(playbin: *mut c_void, data: *mut c_void) {
    // SAFETY: as in `segment_done`.
    let shared = unsafe { &*data.cast::<Shared>() };
    let from = shared.from.load(Ordering::Relaxed);
    let flags = SEEK_SEGMENT | if from > 0 { SEEK_ACCURATE } else { 0 };
    if !shared.seek(playbin, flags, from) {
        log::error!("video: can't start the next pass");
        shared.stalled.store(true, Ordering::Release);
        wake();
    }
}

/// Every element `playbin` makes (streaming or main thread): its colour converter converts on every core,
/// not one, since a frame at the video's size is converted to BGRA on the CPU.
unsafe extern "C" fn element_setup(_playbin: *mut c_void, element: *mut c_void, _data: *mut c_void) {
    let Some(gst) = GST.get().and_then(|g| g.as_ref().ok()) else { return };
    // SAFETY: plain GStreamer calls on the element being set up; the name is freed by `take_string`.
    unsafe {
        let factory = (gst.element_get_factory)(element);
        if factory.is_null() {
            return;
        }
        let name = take_string(gst, (gst.object_get_name)(factory));
        if name.starts_with("videoconvert") {
            (gst.object_set)(element, c"n-threads".as_ptr(), 0 as c_uint, null::<c_char>());
        }
    }
}

unsafe extern "C" fn release_shared(data: *mut c_void) {
    // SAFETY: made by `Arc::into_raw` in `Player::open`, released once.
    drop(unsafe { Arc::from_raw(data.cast::<Shared>().cast_const()) });
}

#[derive(Clone, Copy, PartialEq)]
enum Failure {
    NotFound,
    NotMedia,
    NoPlugin,
    Other,
}

/// What kind of failure a GError is (borrowed, not freed).
fn classify(gst: &Gst, error: *mut GError) -> Failure {
    if error.is_null() {
        return Failure::Other;
    }
    // SAFETY: a live GError; the quark functions take no arguments.
    let (domain, code) = unsafe { ((*error).domain, (*error).code) };
    // SAFETY: as above.
    let (core, resource, stream) = unsafe { ((gst.core_error_quark)(), (gst.resource_error_quark)(), (gst.stream_error_quark)()) };
    match (domain, code) {
        (d, RESOURCE_ERROR_NOT_FOUND) if d == resource => Failure::NotFound,
        (d, STREAM_ERROR_TYPE_NOT_FOUND) if d == stream => Failure::NotMedia,
        (d, STREAM_ERROR_CODEC_NOT_FOUND) if d == stream => Failure::NoPlugin,
        (d, CORE_ERROR_MISSING_PLUGIN) if d == core => Failure::NoPlugin,
        _ => Failure::Other,
    }
}

/// A GError's message, freeing it; "" for none.
fn take_error(gst: &Gst, error: *mut GError) -> String {
    if error.is_null() {
        return String::new();
    }
    // SAFETY: a live GError, freed once here.
    unsafe {
        let message = (*error).message;
        let text = if message.is_null() { String::new() } else { CStr::from_ptr(message).to_string_lossy().into_owned() };
        (gst.error_free)(error);
        text
    }
}

/// A string GLib allocated, freeing it; "" for none.
fn take_string(gst: &Gst, string: *mut c_char) -> String {
    if string.is_null() {
        return String::new();
    }
    // SAFETY: a NUL-terminated string from GLib's allocator, freed once here.
    unsafe {
        let text = CStr::from_ptr(string).to_string_lossy().into_owned();
        (gst.free)(string.cast());
        text
    }
}

/// A NULL-terminated array of strings (borrowed).
fn c_strings(array: *const *const c_char) -> Vec<String> {
    let mut strings = vec![];
    if array.is_null() {
        return strings;
    }
    // SAFETY: a NULL-terminated array of NUL-terminated strings.
    unsafe {
        let mut at = array;
        while !(*at).is_null() {
            strings.push(CStr::from_ptr(*at).to_string_lossy().into_owned());
            at = at.add(1);
        }
    }
    strings
}

fn file_uri(gst: &Gst, path: &Path) -> Result<CString> {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let path = CString::new(path.as_os_str().as_encoded_bytes()).context("a path with a NUL in it")?;
    let mut error = null_mut();
    // SAFETY: plain GStreamer call; the result is freed by `take_string`.
    let uri = take_string(gst, unsafe { (gst.filename_to_uri)(path.as_ptr(), &mut error) });
    let reason = take_error(gst, error);
    ensure!(uri.starts_with("file://"), "can't name the file for GStreamer: {reason}");
    Ok(CString::new(uri)?)
}

// GStreamer 1.x's stable ABI: the values and layouts its headers declare.
const STATE_NULL: c_int = 1;
const STATE_PAUSED: c_int = 3;
const STATE_PLAYING: c_int = 4;
const STATE_CHANGE_FAILURE: c_int = 0;
const FORMAT_TIME: c_int = 3;
const SEEK_FLUSH: c_int = 1 << 0;
const SEEK_ACCURATE: c_int = 1 << 1;
const SEEK_SEGMENT: c_int = 1 << 3;
const SEEK_TYPE_SET: c_int = 1;
const BUS_PASS: c_int = 1;
const MAP_READ: c_int = 1;
const FLOW_OK: c_int = 0;
const MESSAGE_EOS: c_uint = 1 << 0;
const MESSAGE_ERROR: c_uint = 1 << 1;
const MESSAGE_WARNING: c_uint = 1 << 2;
const MESSAGE_ELEMENT: c_uint = 1 << 15;
const MESSAGE_SEGMENT_DONE: c_uint = 1 << 17;
const MESSAGE_ASYNC_DONE: c_uint = 1 << 21;
const POLLED: c_uint =
    MESSAGE_EOS | MESSAGE_SEGMENT_DONE | MESSAGE_ERROR | MESSAGE_WARNING | MESSAGE_ELEMENT | MESSAGE_ASYNC_DONE;
const PLAY_FLAG_VIDEO: c_uint = 1 << 0;
const PLAY_FLAG_AUDIO: c_uint = 1 << 1;
const PLAY_FLAG_SOFT_VOLUME: c_uint = 1 << 4;
const PLAY_FLAG_DEINTERLACE: c_uint = 1 << 9;
const CORE_ERROR_MISSING_PLUGIN: c_int = 12;
const RESOURCE_ERROR_NOT_FOUND: c_int = 3;
const STREAM_ERROR_TYPE_NOT_FOUND: c_int = 4;
const STREAM_ERROR_CODEC_NOT_FOUND: c_int = 6;
const DISCOVERER_OK: c_int = 0;
const DISCOVERER_TIMEOUT: c_int = 3;
const DISCOVERER_MISSING_PLUGINS: c_int = 5;
const URI_SRC: c_int = 2;
const RANK_NONE: c_uint = 0;
const FACTORY_TYPE_ANY: u64 = (1 << 49) - 1;

#[repr(C)]
struct GError {
    domain: u32,
    code: c_int,
    message: *mut c_char,
}

#[repr(C)]
struct GList {
    data: *mut c_void,
    next: *mut GList,
    prev: *mut GList,
}

/// The start of a GstMessage: its GstMiniObject, its type, when, and the object that posted it.
#[repr(C)]
struct Message {
    mini_object: [usize; 8],
    kind: c_uint,
    timestamp: u64,
    src: *mut c_void,
}

#[repr(C)]
struct MapInfo {
    memory: *mut c_void,
    flags: c_int,
    data: *const u8,
    size: usize,
    maxsize: usize,
    user_data: [*mut c_void; 4],
    reserved: [*mut c_void; 4],
}

type FlowCallback = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;

#[repr(C)]
struct AppSinkCallbacks {
    eos: *const c_void,
    new_preroll: Option<FlowCallback>,
    new_sample: Option<FlowCallback>,
    new_event: *const c_void,
    propose_allocation: *const c_void,
    reserved: [*mut c_void; 2],
}

type Ptr = *mut c_void;

pub(crate) struct Gst {
    free: unsafe extern "C" fn(Ptr),
    error_free: unsafe extern "C" fn(*mut GError),
    object_set: unsafe extern "C" fn(Ptr, *const c_char, ...),
    object_get: unsafe extern "C" fn(Ptr, *const c_char, ...),
    signal_connect_data:
        unsafe extern "C" fn(Ptr, *const c_char, *const c_void, Ptr, Option<unsafe extern "C" fn(Ptr, Ptr)>, c_int) -> u64,
    object_ref_sink: unsafe extern "C" fn(Ptr) -> Ptr,
    object_unref: unsafe extern "C" fn(Ptr),
    object_get_name: unsafe extern "C" fn(Ptr) -> *mut c_char,
    mini_object_unref: unsafe extern "C" fn(Ptr),
    element_factory_make: unsafe extern "C" fn(*const c_char, *const c_char) -> Ptr,
    parse_bin_from_description: unsafe extern "C" fn(*const c_char, c_int, *mut *mut GError) -> Ptr,
    bin_get_by_name: unsafe extern "C" fn(Ptr, *const c_char) -> Ptr,
    element_get_factory: unsafe extern "C" fn(Ptr) -> Ptr,
    element_set_state: unsafe extern "C" fn(Ptr, c_int) -> c_int,
    element_get_bus: unsafe extern "C" fn(Ptr) -> Ptr,
    element_query_position: unsafe extern "C" fn(Ptr, c_int, *mut i64) -> c_int,
    element_query_duration: unsafe extern "C" fn(Ptr, c_int, *mut i64) -> c_int,
    element_seek: unsafe extern "C" fn(Ptr, f64, c_int, c_int, c_int, i64, c_int, i64) -> c_int,
    element_send_event: unsafe extern "C" fn(Ptr, Ptr) -> c_int,
    event_new_reconfigure: unsafe extern "C" fn() -> Ptr,
    bus_pop_filtered: unsafe extern "C" fn(Ptr, c_uint) -> Ptr,
    system_clock_obtain: unsafe extern "C" fn() -> Ptr,
    pipeline_use_clock: unsafe extern "C" fn(Ptr, Ptr),
    bus_set_sync_handler:
        unsafe extern "C" fn(Ptr, Option<unsafe extern "C" fn(Ptr, Ptr, Ptr) -> c_int>, Ptr, Option<unsafe extern "C" fn(Ptr)>),
    element_call_async:
        unsafe extern "C" fn(Ptr, Option<unsafe extern "C" fn(Ptr, Ptr)>, Ptr, Option<unsafe extern "C" fn(Ptr)>),
    message_parse_error: unsafe extern "C" fn(Ptr, *mut *mut GError, *mut *mut c_char),
    message_parse_warning: unsafe extern "C" fn(Ptr, *mut *mut GError, *mut *mut c_char),
    caps_from_string: unsafe extern "C" fn(*const c_char) -> Ptr,
    caps_get_structure: unsafe extern "C" fn(Ptr, c_uint) -> Ptr,
    structure_get_int: unsafe extern "C" fn(Ptr, *const c_char, *mut c_int) -> c_int,
    sample_get_buffer: unsafe extern "C" fn(Ptr) -> Ptr,
    sample_get_caps: unsafe extern "C" fn(Ptr) -> Ptr,
    buffer_map: unsafe extern "C" fn(Ptr, *mut MapInfo, c_int) -> c_int,
    buffer_unmap: unsafe extern "C" fn(Ptr, *mut MapInfo),
    filename_to_uri: unsafe extern "C" fn(*const c_char, *mut *mut GError) -> *mut c_char,
    core_error_quark: unsafe extern "C" fn() -> u32,
    resource_error_quark: unsafe extern "C" fn() -> u32,
    stream_error_quark: unsafe extern "C" fn() -> u32,
    app_sink_set_callbacks: unsafe extern "C" fn(Ptr, *const AppSinkCallbacks, Ptr, Option<unsafe extern "C" fn(Ptr)>),
    app_sink_pull_sample: unsafe extern "C" fn(Ptr) -> Ptr,
    app_sink_pull_preroll: unsafe extern "C" fn(Ptr) -> Ptr,
    is_missing_plugin_message: unsafe extern "C" fn(Ptr) -> c_int,
    missing_plugin_message_get_description: unsafe extern "C" fn(Ptr) -> *mut c_char,
    discoverer_new: unsafe extern "C" fn(u64, *mut *mut GError) -> Ptr,
    discoverer_discover_uri: unsafe extern "C" fn(Ptr, *const c_char, *mut *mut GError) -> Ptr,
    discoverer_info_get_result: unsafe extern "C" fn(Ptr) -> c_int,
    discoverer_info_get_duration: unsafe extern "C" fn(Ptr) -> u64,
    discoverer_info_get_missing_elements_installer_details: unsafe extern "C" fn(Ptr) -> *const *const c_char,
}

static GST: OnceLock<Result<Gst, String>> = OnceLock::new();

/// Loaded once for the whole process and never unloaded. Errors when this system lacks it or its base plugins; the
/// reason is logged once.
pub(crate) fn gst() -> Result<&'static Gst> {
    GST.get_or_init(|| {
        let started = Instant::now();
        let loaded = Gst::load().map_err(|e| format!("{e:#}"));
        match &loaded {
            Ok(_) => log::info!("video: GStreamer loaded in {:?}", started.elapsed()),
            Err(e) => log::warn!("video: videos and audio can't play: {e}"),
        }
        loaded
    })
    .as_ref()
    .map_err(|e| anyhow!("{e}"))
}

impl Gst {
    fn load() -> Result<Self> {
        let missing = "GStreamer is missing on this system: install GStreamer with its base, good and libav plugins";
        let [glib, gobject, gstreamer, app, pbutils] = [
            c"libglib-2.0.so.0",
            c"libgobject-2.0.so.0",
            c"libgstreamer-1.0.so.0",
            c"libgstapp-1.0.so.0",
            c"libgstpbutils-1.0.so.0",
        ]
        .map(open);
        let (glib, gobject, gstreamer) = (glib.context(missing)?, gobject.context(missing)?, gstreamer.context(missing)?);
        let base = "GStreamer's base plugin libraries are missing on this system";
        let (app, pbutils) = (app.context(base)?, pbutils.context(base)?);
        // SAFETY: each symbol is cast to the signature its GLib or GStreamer header declares; the
        // libraries are never closed, so the pointers stay valid.
        unsafe {
            let gst = Gst {
                free: find(glib, c"g_free")?,
                error_free: find(glib, c"g_error_free")?,
                object_set: find(gobject, c"g_object_set")?,
                object_get: find(gobject, c"g_object_get")?,
                signal_connect_data: find(gobject, c"g_signal_connect_data")?,
                object_ref_sink: find(gstreamer, c"gst_object_ref_sink")?,
                object_unref: find(gstreamer, c"gst_object_unref")?,
                object_get_name: find(gstreamer, c"gst_object_get_name")?,
                mini_object_unref: find(gstreamer, c"gst_mini_object_unref")?,
                element_factory_make: find(gstreamer, c"gst_element_factory_make")?,
                parse_bin_from_description: find(gstreamer, c"gst_parse_bin_from_description")?,
                bin_get_by_name: find(gstreamer, c"gst_bin_get_by_name")?,
                element_get_factory: find(gstreamer, c"gst_element_get_factory")?,
                element_set_state: find(gstreamer, c"gst_element_set_state")?,
                element_get_bus: find(gstreamer, c"gst_element_get_bus")?,
                element_query_position: find(gstreamer, c"gst_element_query_position")?,
                element_query_duration: find(gstreamer, c"gst_element_query_duration")?,
                element_seek: find(gstreamer, c"gst_element_seek")?,
                element_send_event: find(gstreamer, c"gst_element_send_event")?,
                event_new_reconfigure: find(gstreamer, c"gst_event_new_reconfigure")?,
                bus_pop_filtered: find(gstreamer, c"gst_bus_pop_filtered")?,
                system_clock_obtain: find(gstreamer, c"gst_system_clock_obtain")?,
                pipeline_use_clock: find(gstreamer, c"gst_pipeline_use_clock")?,
                bus_set_sync_handler: find(gstreamer, c"gst_bus_set_sync_handler")?,
                // Deprecated in 1.28 for gst_object_call_async, which older systems lack.
                element_call_async: find(gstreamer, c"gst_element_call_async")?,
                message_parse_error: find(gstreamer, c"gst_message_parse_error")?,
                message_parse_warning: find(gstreamer, c"gst_message_parse_warning")?,
                caps_from_string: find(gstreamer, c"gst_caps_from_string")?,
                caps_get_structure: find(gstreamer, c"gst_caps_get_structure")?,
                structure_get_int: find(gstreamer, c"gst_structure_get_int")?,
                sample_get_buffer: find(gstreamer, c"gst_sample_get_buffer")?,
                sample_get_caps: find(gstreamer, c"gst_sample_get_caps")?,
                buffer_map: find(gstreamer, c"gst_buffer_map")?,
                buffer_unmap: find(gstreamer, c"gst_buffer_unmap")?,
                filename_to_uri: find(gstreamer, c"gst_filename_to_uri")?,
                core_error_quark: find(gstreamer, c"gst_core_error_quark")?,
                resource_error_quark: find(gstreamer, c"gst_resource_error_quark")?,
                stream_error_quark: find(gstreamer, c"gst_stream_error_quark")?,
                app_sink_set_callbacks: find(app, c"gst_app_sink_set_callbacks")?,
                app_sink_pull_sample: find(app, c"gst_app_sink_pull_sample")?,
                app_sink_pull_preroll: find(app, c"gst_app_sink_pull_preroll")?,
                is_missing_plugin_message: find(pbutils, c"gst_is_missing_plugin_message")?,
                missing_plugin_message_get_description: find(pbutils, c"gst_missing_plugin_message_get_description")?,
                discoverer_new: find(pbutils, c"gst_discoverer_new")?,
                discoverer_discover_uri: find(pbutils, c"gst_discoverer_discover_uri")?,
                discoverer_info_get_result: find(pbutils, c"gst_discoverer_info_get_result")?,
                discoverer_info_get_duration: find(pbutils, c"gst_discoverer_info_get_duration")?,
                discoverer_info_get_missing_elements_installer_details: find(
                    pbutils,
                    c"gst_discoverer_info_get_missing_elements_installer_details",
                )?,
            };
            // GStreamer's own crash handler would hide the app's.
            let segtrap: unsafe extern "C" fn(c_int) = find(gstreamer, c"gst_segtrap_set_enabled")?;
            segtrap(0);
            let init: unsafe extern "C" fn(*mut c_int, *mut c_void, *mut *mut GError) -> c_int =
                find(gstreamer, c"gst_init_check")?;
            let mut error = null_mut();
            if init(null_mut(), null_mut(), &mut error) == 0 {
                bail!("GStreamer didn't start: {}", take_error(&gst, error));
            }
            let pb_init: unsafe extern "C" fn() = find(pbutils, c"gst_pb_utils_init")?;
            pb_init();
            let factory_find: unsafe extern "C" fn(*const c_char) -> Ptr = find(gstreamer, c"gst_element_factory_find")?;
            for (name, plugins) in [(c"playbin", "base"), (c"appsink", "base"), (c"autoaudiosink", "good")] {
                let factory = factory_find(name.as_ptr());
                ensure!(!factory.is_null(), "GStreamer's {plugins} plugins are missing on this system (no {name:?})");
                (gst.object_unref)(factory);
            }
            lock_out_network(&gst, gstreamer)?;
            Ok(gst)
        }
    }
}

/// Gives every element that could fetch something over a network rank none, so autoplugging never picks
/// it. What keeps a local file from reaching out is the demuxers: streaming (adaptive) ones, which fetch the
/// segments a playlist names, anything GStreamer classes as `Network` (SDP, RTP), and libav's, some of which
/// open URLs through FFmpeg (GStreamer's own demuxers read every format the media bin takes). Sources for any
/// URI but `file` lose their rank too, as a second line only: rank doesn't stop GStreamer making a source for
/// a URI it is handed, and players are only ever handed `file://`. In this process only; the registry on disk
/// is untouched.
unsafe fn lock_out_network(gst: &Gst, gstreamer: Ptr) -> Result<()> {
    // SAFETY: each symbol cast to the signature its header declares.
    let (list_elements, list_free, get_metadata, uri_type, uri_protocols, set_rank) = unsafe {
        (
            find::<unsafe extern "C" fn(u64, c_uint) -> *mut GList>(gstreamer, c"gst_element_factory_list_get_elements")?,
            find::<unsafe extern "C" fn(*mut GList)>(gstreamer, c"gst_plugin_feature_list_free")?,
            find::<unsafe extern "C" fn(Ptr, *const c_char) -> *const c_char>(gstreamer, c"gst_element_factory_get_metadata")?,
            find::<unsafe extern "C" fn(Ptr) -> c_int>(gstreamer, c"gst_element_factory_get_uri_type")?,
            find::<unsafe extern "C" fn(Ptr) -> *const *const c_char>(gstreamer, c"gst_element_factory_get_uri_protocols")?,
            find::<unsafe extern "C" fn(Ptr, c_uint)>(gstreamer, c"gst_plugin_feature_set_rank")?,
        )
    };
    let mut locked = vec![];
    // SAFETY: walks the list GStreamer returns, each node holding a factory reference, freed after.
    unsafe {
        let list = list_elements(FACTORY_TYPE_ANY, RANK_NONE);
        let mut node = list;
        while !node.is_null() {
            let factory = (*node).data;
            let klass = get_metadata(factory, c"klass".as_ptr());
            let klass = if klass.is_null() { "" } else { CStr::from_ptr(klass).to_str().unwrap_or("") };
            let name = take_string(gst, (gst.object_get_name)(factory));
            let network_source =
                uri_type(factory) == URI_SRC && c_strings(uri_protocols(factory)).iter().any(|p| p != "file");
            if network_source || klass.contains("Adaptive") || klass.contains("Network") || name.starts_with("avdemux_") {
                set_rank(factory, RANK_NONE);
                locked.push(name);
            }
            node = (*node).next;
        }
        list_free(list);
    }
    log::debug!("video: kept from autoplugging: {}", locked.join(" "));
    Ok(())
}

fn open(name: &CStr) -> Option<Ptr> {
    // SAFETY: dlopen with a NUL-terminated name; the handle is never closed.
    let lib = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    if lib.is_null() {
        // SAFETY: dlerror returns the last error as a NUL-terminated string, or null.
        let error = unsafe { libc::dlerror() };
        let error = if error.is_null() { "not found".into() } else { unsafe { CStr::from_ptr(error) }.to_string_lossy() };
        log::debug!("video: can't load {name:?}: {error}");
        return None;
    }
    Some(lib)
}

/// `T` is a function pointer type.
unsafe fn find<T: Copy>(lib: Ptr, name: &CStr) -> Result<T> {
    const { assert!(size_of::<T>() == size_of::<Ptr>()) };
    // SAFETY: dlsym with a live handle and a NUL-terminated name.
    let symbol = unsafe { libc::dlsym(lib, name.as_ptr()) };
    ensure!(!symbol.is_null(), "GStreamer is too old or broken: it has no {name:?}");
    // SAFETY: the caller names the function's real signature as `T`, a pointer-sized function pointer.
    Ok(unsafe { std::mem::transmute_copy::<Ptr, T>(&symbol) })
}

#[cfg(test)]
mod tests {
    // tests/video.rs (harness = false) builds this with cfg(test) but drops the #[test]s. Not a glob:
    // gpui's `test` attribute would shadow the standard one.
    #[allow(unused_imports)]
    use super::{Player, Players, WAKE, caps, gst, shrink, wake};

    #[test]
    fn two_spellings_of_a_file_share_a_player_and_few_paths_are_remembered() {
        let dir = std::env::temp_dir();
        let mut players = Players::default();
        let key = players.key(&dir, 7);
        assert_eq!(key, (dir.canonicalize().unwrap(), 7));
        assert_eq!(players.key(&dir.join("."), 7), key);
        let missing = dir.join("no-such-video.mp4");
        assert_eq!(players.key(&missing, 0), (missing.clone(), 0));
        for n in 0..200 {
            players.key(&dir.join(format!("missing-{n}.mp4")), 0);
        }
        assert!(players.canonical.len() <= 64, "{} paths remembered", players.canonical.len());
    }

    #[test]
    fn a_smaller_copy_averages_the_pixels_it_covers() {
        // 4×2 BGRA, rows padded to 20 bytes: a white and a black 2×2 square side by side.
        let (w, b) = ([255u8, 255, 255, 255], [0u8, 0, 0, 255]);
        let row = [w, w, b, b].concat();
        let bytes = [&row[..], &[9; 4], &row[..], &[9; 4]].concat();
        assert_eq!(shrink(&bytes, 20, (4, 2), (2, 1)), [w, b].concat());
        assert_eq!(shrink(&bytes, 20, (4, 2), (1, 1)), [128, 128, 128, 255]);
        assert_eq!(shrink(&bytes, 20, (4, 2), (4, 1)).len(), 16);
        assert_eq!(shrink(&bytes, 20, (4, 2), (1, 2)).len(), 8);
        // Bigger, for the frames before GStreamer scales at a new size: each pixel repeated.
        assert_eq!(shrink(&bytes, 20, (4, 2), (8, 1)), [w, w, w, w, b, b, b, b].concat());
    }

    #[test]
    fn frames_are_asked_for_at_the_size_drawn_with_no_borders() {
        assert_eq!(caps(None).to_str().unwrap(), "video/x-raw,format=BGRA,pixel-aspect-ratio=1/1");
        assert_eq!(caps(Some((1920, 1080))).to_str().unwrap(), "video/x-raw,format=BGRA,width=1920,height=1080");
    }

    /// The only test here that plays: the wakes it checks would disturb another that played at the same time.
    #[test]
    fn frames_wake_the_ticker_and_are_converted_at_the_size_asked() {
        while WAKE.1.try_recv().is_ok() {}
        for _ in 0..5 {
            wake();
        }
        assert!(WAKE.1.try_recv().is_ok());
        assert!(WAKE.1.try_recv().is_err(), "one poll for a burst of wakes");

        let dir = std::env::temp_dir().join(format!("worship-badi-scale-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("clip.mp4");
        let made = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=320x180:rate=30", "-t", "2", "-pix_fmt", "yuv420p"])
            .arg(&clip)
            .status();
        if gst().is_err() || !made.is_ok_and(|s| s.success()) {
            println!("skipped: needs GStreamer and ffmpeg");
            std::fs::remove_dir_all(&dir).unwrap();
            return;
        }
        let mut player = Player::open_here(&clip, true).unwrap();
        let until = |player: &mut Player, what: &str, done: &dyn Fn(&Player) -> bool| {
            let start = std::time::Instant::now();
            while !done(player) {
                assert!(start.elapsed().as_secs() < 5, "{what} within 5 s");
                std::thread::sleep(std::time::Duration::from_millis(5));
                player.poll().unwrap();
            }
        };
        let frame = |p: &Player| p.frame.as_ref().and_then(|f| f.size(p.gst));
        until(&mut player, "a first frame", &|p| p.native.is_some());
        assert_eq!(player.native, Some((320, 180)));
        assert!(!player.size.is_null(), "frames are scaled before they are converted");
        assert!(WAKE.1.try_recv().is_ok(), "a frame wakes the ticker");
        player.scale_to((160, 90));
        until(&mut player, "frames at 160×90", &|p| frame(p) == Some((160, 90)));
        assert_eq!(player.video_size().unwrap(), Some((320, 180)), "the video's own size stays");
        assert_eq!(player.copy((160, 90)).unwrap().len(), 160 * 90 * 4);
        player.scale_to((320, 180));
        until(&mut player, "frames at the video's size again", &|p| frame(p) == Some((320, 180)));
        drop(player);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_big_shrink_samples_at_most_four_by_four_pixels_per_pixel() {
        let bytes = vec![200u8; 1920 * 1080 * 4];
        let small = shrink(&bytes, 1920 * 4, (1920, 1080), (64, 36));
        assert_eq!(small.len(), 64 * 36 * 4);
        assert!(small.iter().all(|&b| b == 200));
    }
}
