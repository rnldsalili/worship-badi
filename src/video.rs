use anyhow::{Context as _, Result, bail};
use block2::RcBlock;
use gpui_kit::*;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{AllocAnyThread, MainThreadMarker, msg_send};
use objc2_av_foundation::{
    AVAssetImageGenerator, AVAsynchronousKeyValueLoading, AVKeyValueStatus, AVPlayerItem, AVPlayerItemStatus, AVPlayerItemVideoOutput,
    AVQueuePlayer, AVURLAsset, AVVideoComposition,
};
use objc2_core_foundation::{CFRetained, CFString, CGAffineTransform, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColor, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo, kCGColorBlack,
    kCGColorSpaceSRGB,
};
use objc2_core_media::CMTime;
use objc2_core_video::{
    CVPixelBuffer, kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferMetalCompatibilityKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNumber, NSString, NSURL, ns_string};
use std::collections::HashMap;

// Part of it is only the Windows and Linux backends' arithmetic.
#[allow(dead_code)]
#[path = "video_frame.rs"]
mod frame;
pub use frame::{Clip, Progress};
use frame::{Closed, ClosedPlayers, Failed, Hold};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const IDLE: Duration = Duration::from_secs(3);
const RETRY: Duration = Duration::from_millis(8);
/// For a copy to reach its start before it is sent again, doubled each time: it took up to 160 ms.
const SEEK_WAIT: Duration = Duration::from_millis(250);
/// Drawing a view tells the idle sweep its video is still shown, so a paused, ended or kept video holds its frame or
/// plays on rather than starting over. Under `IDLE`.
const KEEP_ALIVE: Duration = Duration::from_secs(1);
/// For a seek to land: 2 s in a 4K file with one key frame.
const LANDS: Duration = Duration::from_secs(10);

/// Whether a video can go under all that GPUI paints in an output's window: only on Windows.
pub fn goes_under(_video: Option<f32>, _window: &mut Window, _cx: &mut App) -> bool {
    false
}

/// Every caller showing the same file shares one player. Players nobody has drawn for `IDLE` are dropped.
pub fn video_layer(path: &Path, window: &mut Window, cx: &mut App) -> AnyElement {
    media_video(path, 0, true, ObjectFit::Cover, Duration::ZERO, window, cx)
}

/// The video plays on a Core Animation layer (`AVPlayerLayer`) under the window's GPUI content, shown through
/// `NativeView`, so the window server composites each frame (window capture included) in the video's own colours, which
/// `media_video` only comes near: one on screen must not change from one to the other. What is painted after it covers
/// it; element opacity does not reach it. Drawn frame by frame, as `media_video` does: a part of a file (`Clip`), as a
/// layer may show the picture next to it, and an output (`every` 0) in a covered window, whose layer the window server
/// updates only now and then (grabs held one frame 0.2–0.5 s).
pub fn video_plane(
    path: &Path,
    take: u64,
    repeat: bool,
    fit: ObjectFit,
    every: Duration,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let covered = every.is_zero() && window.visibility() == WindowVisibility::Hidden;
    if covered || !cx.default_global::<Players>().whole(path, take) {
        return media_video(path, take, repeat, fit, every, window, cx);
    }
    current_frame(path, take, repeat, every, Use::Layer, window, cx);
    if starting(path, take, cx) {
        return div().size_full().bg(black()).into_any_element();
    }
    match plane(path, take, fit, window, cx) {
        Some(plane) => plane.view.clone().into_any_element(),
        None => div().size_full().bg(black()).into_any_element(),
    }
}

/// Whether the window can show a picture of the video at once, rather than black. Asked until it can, it opens the
/// video and gets the picture. One that failed is ready, until it is tried again.
pub fn ready(path: &Path, take: u64, repeat: bool, fit: ObjectFit, window: &mut Window, cx: &mut App) -> bool {
    let by_frame = window.visibility() == WindowVisibility::Hidden || !cx.default_global::<Players>().whole(path, take);
    let shown = if by_frame { Use::Frame } else { Use::Layer };
    let frame = current_frame(path, take, repeat, KEEP_ALIVE, shown, window, cx);
    if by_frame {
        let players = cx.global_mut::<Players>();
        let key = players.key(path, take);
        return frame.is_some() || players.map.get(&key).is_none_or(|e| e.player.is_none());
    }
    if starting(path, take, cx) {
        return false;
    }
    // SAFETY: a BOOL property of AVPlayerLayer, on the main thread.
    plane(path, take, fit, window, cx).is_none_or(|plane| unsafe { msg_send![&*plane.layer, isReadyForDisplay] })
}

fn starting(path: &Path, take: u64, cx: &mut App) -> bool {
    let players = cx.global_mut::<Players>();
    let key = players.key(path, take);
    players.map.get(&key).and_then(|e| e.player.as_ref()).is_some_and(Player::starting)
}

/// The window's layer for a player, made once. None: the video can't be shown (already logged).
fn plane<'a>(path: &Path, take: u64, fit: ObjectFit, window: &mut Window, cx: &'a mut App) -> Option<&'a mut Plane> {
    let players = cx.global_mut::<Players>();
    let key = (window.window_handle().window_id(), players.key(path, take));
    let player = players.map.get(&key.1)?.player.as_ref()?.player.clone();
    let cover = matches!(fit, ObjectFit::Cover);
    // A player dropped and opened again (the idle sweep) needs a new layer.
    if players.planes.get(&key).is_none_or(|plane| !std::ptr::eq(&*plane.player, &*player)) {
        // SAFETY: AppKit and AVFoundation calls on the main thread (AVPlayerLayer isn't in the enabled bindings); the
        // NSView is new and in no hierarchy, as `NativeView::new` asks. A layer-hosting view: its layer is set first.
        let (layer, made) = unsafe {
            let view: Retained<AnyObject> = msg_send![objc2::class!(NSView), new];
            let layer: Retained<AnyObject> = msg_send![objc2::class!(AVPlayerLayer), playerLayerWithPlayer: &*player];
            // Beside a picture of another shape, and until there is one.
            let black = CGColor::constant_color(Some(kCGColorBlack));
            let _: () = msg_send![&*layer, setBackgroundColor: black.as_deref()];
            let _: () = msg_send![&*view, setLayer: &*layer];
            let _: () = msg_send![&*view, setWantsLayer: true];
            (layer, NativeView::new(std::ptr::NonNull::from(&*view).cast(), window, cx))
        };
        let view = match made {
            Ok(view) => view,
            Err(e) => {
                log::error!("can't show video {}: {e:#}", path.display());
                return None;
            }
        };
        // What shows where it lags a resize.
        view.set_background(black(), cx);
        cx.global_mut::<Players>().planes.insert(key.clone(), Plane { view, layer, player, cover: None });
    }
    let plane = cx.global_mut::<Players>().planes.get_mut(&key)?;
    if plane.cover != Some(cover) {
        plane.cover = Some(cover);
        // The values of AVLayerVideoGravityResizeAspectFill and AVLayerVideoGravityResizeAspect: as `ObjectFit`.
        let gravity = match cover {
            true => ns_string!("AVLayerVideoGravityResizeAspectFill"),
            false => ns_string!("AVLayerVideoGravityResizeAspect"),
        };
        // SAFETY: an NSString property of AVPlayerLayer, on the main thread.
        let _: () = unsafe { msg_send![&*plane.layer, setVideoGravity: gravity] };
    }
    Some(plane)
}

/// `take` 0 is the shared, muted background player; a new take starts over. Muted unless `set_sound` names it. Redrawn
/// for a new frame no more often than `every` (0: each frame, at the refresh it is due at).
pub fn media_video(
    path: &Path,
    take: u64,
    repeat: bool,
    fit: ObjectFit,
    every: Duration,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let frame = current_frame(path, take, repeat, every, Use::Frame, window, cx);
    div()
        .size_full()
        .overflow_hidden()
        .bg(black())
        .children(frame.map(|frame| surface(frame).size_full().object_fit(fit)))
        .into_any_element()
}

/// For a view that draws nothing of it now (Black covers it): its player plays on, so it is where it should be when
/// drawn again; a silent looping background (take 0) no view drew for `HOLD` pauses instead, and plays on from there
/// when one does.
pub fn keep(path: &Path, take: u64, repeat: bool, window: &mut Window, cx: &mut App) {
    current_frame(path, take, repeat, KEEP_ALIVE, Use::Kept, window, cx);
}

/// Plays from its first frame, where it was opened paused (cued for NEXT), or opened now.
pub fn start(path: &Path, take: u64, repeat: bool, cx: &mut App) {
    let players = cx.default_global::<Players>();
    let key = players.key(path, take);
    let entry = entry(&mut players.map, &players.clips, &mut players.closed, path, key, repeat);
    if let Some(player) = &mut entry.player {
        player.play();
    }
    if !std::mem::replace(&mut players.sweeping, true) {
        sweep_idle(cx);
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

/// For `platform::keep_drawing`: every refresh while a video plays in the window, about once a second while one was
/// drawn or kept there lately (so its player stays), else None. Every refresh too while a seek lands: paused, its one
/// picture comes a moment after it.
pub fn frames_wanted(window: WindowId, cx: &App) -> Option<Duration> {
    let players = cx.try_global::<Players>()?;
    if players.watching.keys().any(|((w, _), _)| *w == window) {
        return Some(Duration::ZERO);
    }
    let sent = |p: &Player| p.sought.as_ref().is_some_and(|s| s.at.elapsed() < KEEP_ALIVE);
    let landing = players.map.values().filter_map(|e| e.player.as_ref()).any(|p| sent(p) || p.landing());
    let wait = if landing { Duration::ZERO } else { KEEP_ALIVE };
    players.shown.get(&window).filter(|at| at.elapsed() < IDLE).map(|_| wait)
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

/// 0 when AVFoundation can't tell. Blocks while it reads the file: run it off the main thread.
pub fn length_ms(path: &Path) -> Result<u64> {
    let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str().context("path isn't UTF-8")?));
    // SAFETY: an AVURLAsset may be read on any thread; `duration` loads synchronously, which
    // is why this runs off the main thread.
    let length = unsafe { AVURLAsset::URLAssetWithURL_options(&url, None).duration() };
    let ms = length.value as f64 * 1000. / f64::from(length.timescale.max(1));
    Ok(ms.max(0.) as u64)
}

/// Turned as the file says. Blocks while it decodes: run it off the main thread.
pub fn poster(path: &Path, fit: (u32, u32)) -> Result<image::RgbaImage> {
    let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str().context("path isn't UTF-8")?));
    // SAFETY: an AVURLAsset and its image generator may be used on any thread; the copy blocks, which is why this
    // runs off the main thread. The time is a copy of the duration (valid timescale and flags) at 0, as in `seek`.
    let image = unsafe {
        let asset = AVURLAsset::URLAssetWithURL_options(&url, None);
        let generator = AVAssetImageGenerator::assetImageGeneratorWithAsset(&asset);
        generator.setAppliesPreferredTrackTransform(true);
        generator.setMaximumSize(CGSize::new(f64::from(fit.0), f64::from(fit.1)));
        let mut start = asset.duration();
        start.value = 0;
        // Its replacement only calls back; this runs off the main thread already.
        #[allow(deprecated)]
        let image = generator.copyCGImageAtTime_actualTime_error(start, std::ptr::null_mut());
        image.map_err(|e| anyhow::anyhow!(describe(Some(e))))?
    };
    let (w, h) = (CGImage::width(Some(&image)), CGImage::height(Some(&image)));
    let mut pixels = vec![0u8; w * h * 4];
    // SAFETY: kCGColorSpaceSRGB is an immutable static CFString.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }));
    // RGBA bytes in memory, as `image` wants them; a video frame is opaque, so premultiplied is plain.
    let info = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
    {
        // SAFETY: `pixels` holds h rows of w * 4 bytes and outlives the context, dropped at the end of this block.
        let cg = unsafe { CGBitmapContextCreate(pixels.as_mut_ptr().cast(), w, h, 8, w * 4, space.as_deref(), info) }
            .context("can't make a bitmap to draw in")?;
        let all = CGRect::new(CGPoint::new(0., 0.), CGSize::new(w as f64, h as f64));
        CGContext::draw_image(Some(&cg), all, Some(&image));
    }
    image::RgbaImage::from_raw(w as u32, h as u32, pixels).context("bitmap of the wrong size")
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
    let open = |key: &PlayerKey| Entry::open(&key.0, take, repeat, clips.get(path), Failed::default(), closed.remove(key));
    let entry = map.entry(key).or_insert_with_key(open);
    if take == 0 && entry.player.is_none() && entry.failure.over(now) {
        *entry = Entry::open(&canonical(path), take, repeat, clips.get(path), entry.failure, None);
    }
    entry.drawn = now;
    entry
}

#[derive(Clone, Copy, PartialEq)]
enum Use {
    Frame,
    /// The window server draws it (`video_plane`).
    Layer,
    /// Not drawn (`keep`).
    Kept,
}

/// Redrawn when the next frame is due, but no sooner than `soonest`; on a layer, only to keep the player going.
fn current_frame(
    path: &Path,
    take: u64,
    repeat: bool,
    soonest: Duration,
    shown: Use,
    window: &mut Window,
    cx: &mut App,
) -> Option<CFRetained<CVPixelBuffer>> {
    let players = cx.default_global::<Players>();
    let key = players.key(path, take);
    let loud = players.sound.as_ref() == Some(&key);
    let entry = entry(&mut players.map, &players.clips, &mut players.closed, path, key.clone(), repeat);
    let player = entry.player.as_mut()?;
    player.repeat = repeat;
    player.layered = entry.whole;
    player.set_muted(!loud);
    // A silent looping background nobody draws (Black, a picture over it) pauses; drawn, it plays on.
    if shown != Use::Kept {
        if entry.hold.drawn(entry.drawn) {
            player.play();
        }
    } else if entry.hold.kept(Instant::now(), take == 0 && repeat && !loud) {
        player.pause();
    }
    if let Err(e) = player.poll() {
        entry.fail(path, &e);
        return None;
    }
    let frame = player.frame.clone();
    let view = (window.window_handle().window_id(), window.current_view());
    players.shown.insert(view.0, Instant::now());
    // Drawn and playing: the window's own frames look for the next video frame (`watch`), so it is drawn at the
    // refresh it is due at, and the view wakes once per video frame with no timer in between. One drawn no more
    // often than `soonest` (the LIVE preview) wakes on a timer instead.
    let watched = shown == Use::Frame && soonest.is_zero() && !player.paused && !player.ended;
    let wait = if shown == Use::Layer { player.next_look() } else { player.next_frame_in().max(soonest) };
    let frames = player.frames;
    let watch_key = (view, key);
    if watched {
        if players.watching.insert(watch_key.clone(), frames).is_none() {
            watch(watch_key, window);
        }
    } else {
        players.watching.remove(&watch_key);
        // One wake-up per view: redraws in between (other videos, other windows) don't add timers.
        let due = Instant::now() + wait;
        if players.wakes.get(&view).is_none_or(|&pending| due < pending) {
            players.wakes.insert(view, due);
            wake_at(view, due, cx);
        }
    }
    let players = cx.global_mut::<Players>();
    if !std::mem::replace(&mut players.sweeping, true) {
        sweep_idle(cx);
    }
    frame
}

/// Also redraws when the player paused, ended, failed or went.
fn watch(watched: (ViewId, PlayerKey), window: &Window) {
    window.on_next_frame(move |window, cx| {
        let players = cx.global_mut::<Players>();
        let Some(&seen) = players.watching.get(&watched) else { return };
        let player = players.map.get_mut(&watched.1).and_then(|e| e.player.as_mut());
        let waiting = player.is_some_and(|p| p.poll().is_ok() && p.frames == seen && !p.paused && !p.ended);
        if waiting {
            watch(watched, window);
        } else {
            players.watching.remove(&watched);
            cx.notify(watched.0.1);
        }
    });
}

/// Unless an earlier wake-up has replaced this one.
fn wake_at(view: (WindowId, EntityId), due: Instant, cx: &mut App) {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(due.saturating_duration_since(Instant::now())).await;
        cx.update(|cx| {
            let wakes = &mut cx.global_mut::<Players>().wakes;
            if wakes.get(&view) == Some(&due) {
                wakes.remove(&view);
                cx.notify(view.1);
            }
        });
    })
    .detach();
}

fn log_error(path: &Path, e: &anyhow::Error) {
    log::error!("can't play video {}: {e:#}", path.display());
}

fn sweep_idle(cx: &mut App) {
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(IDLE).await;
            let done = cx.update(|cx| {
                let open: Vec<WindowId> = cx.windows().iter().map(|w| w.window_id()).collect();
                let players = cx.global_mut::<Players>();
                // Failed entries stay, so each bad file is logged once (`Failed`).
                for (key, entry) in players.map.extract_if(|_, e| e.player.is_some() && e.drawn.elapsed() >= IDLE) {
                    if let Some(closed) = entry.closed(key.1) {
                        players.closed.insert(key, closed);
                    }
                }
                players.shown.retain(|_, at| at.elapsed() < IDLE);
                // A layer stays while its window and player do, hidden under Black or a picture, so it shows the
                // held frame at once when the background comes back.
                let Players { map, planes, .. } = players;
                planes.retain(|(window, key), plane| {
                    let player = map.get(key).and_then(|e| e.player.as_ref());
                    open.contains(window) && player.is_some_and(|p| std::ptr::eq(&*p.player, &*plane.player))
                });
                players.sweeping = players.map.values().any(|e| e.player.is_some());
                !players.sweeping
            });
            if done {
                break;
            }
        }
    })
    .detach();
}

type ViewId = (WindowId, EntityId);
/// 0 = backgrounds.
type PlayerKey = (PathBuf, u64);

#[derive(Default)]
struct Players {
    map: HashMap<(PathBuf, u64), Entry>,
    sound: Option<(PathBuf, u64)>,
    sweeping: bool,
    wakes: HashMap<(WindowId, EntityId), Instant>,
    /// With the player's frame count when the view last drew.
    watching: HashMap<(ViewId, PlayerKey), u64>,
    /// By the path it was given: the media bin's, as its slides name it.
    clips: HashMap<PathBuf, Clip>,
    closed: ClosedPlayers,
    /// Views ask at the frame rate, and resolving a path reads the disk.
    canonical: HashMap<PathBuf, PathBuf>,
    shown: HashMap<WindowId, Instant>,
    planes: HashMap<(WindowId, PlayerKey), Plane>,
}

struct Plane {
    view: NativeView,
    layer: Retained<AnyObject>,
    player: Retained<AVQueuePlayer>,
    /// As its video gravity was last set.
    cover: Option<bool>,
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

    /// See `Entry.whole`; for one not open yet, as it will be opened.
    fn whole(&mut self, path: &Path, take: u64) -> bool {
        let key = self.key(path, take);
        let closed = self.closed.get(&key).map(|closed| closed.clip(1.));
        self.map.get(&key).map_or_else(|| take == 0 || whole(closed.as_ref().or(self.clips.get(path))), |entry| entry.whole)
    }
}

fn whole(clip: Option<&Clip>) -> bool {
    clip.is_none_or(|clip| clip.start_ms == 0 && clip.end_ms == 0)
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
    /// Opens `path`'s showing `take`: a media take (not 0) paused on its first frame until `start`.
    fn open(path: &Path, take: u64, repeat: bool, clip: Option<&Clip>, failure: Failed, from: Option<Closed>) -> Self {
        let player = if take == 0 { Player::open_silent(path, repeat) } else { Player::open_here(path, repeat) };
        let now = Instant::now();
        let clip = clip.copied().unwrap_or_default();
        let clip = from.map_or(clip, |from| from.clip(clip.volume));
        let mut entry = Entry { player: None, whole: take == 0 || whole(Some(&clip)), drawn: now, hold: Hold::default(), failure, from };
        match player {
            Ok(player) => {
                let player = entry.player.insert(player);
                if take != 0 {
                    player.pause();
                    player.set_clip(clip);
                    if let Some(from) = from {
                        from.open(player);
                    }
                }
            }
            Err(e) => entry.fail(path, &e),
        }
        entry
    }

    /// For its next player, as this one is closed; take 0 starts over.
    fn closed(&self, take: u64) -> Option<Closed> {
        let player = self.player.as_ref().filter(|_| take != 0)?;
        let Some(length) = player.duration() else { return self.from };
        let was = Progress { at: player.position(), length, paused: player.paused(), ended: player.ended() };
        Some(Closed::new(was, player.repeat, player.clip, Instant::now()))
    }

    fn fail(&mut self, path: &Path, e: &anyhow::Error) {
        let played = self.player.take().is_some_and(|player| player.frames > 0);
        if self.failure.failed(Instant::now(), played) {
            log_error(path, e);
        }
    }
}

struct Entry {
    /// None: the file can't be played (already logged).
    player: Option<Player>,
    /// It plays its whole file, not a part of it (`Clip`).
    whole: bool,
    drawn: Instant,
    hold: Hold,
    failure: Failed,
    /// What its player started from, until that has loaded.
    from: Option<Closed>,
}

/// Looping, it always has a second copy of the file queued, so playback runs on without a gap (as AVPlayerLooper does,
/// but with each copy's video output in plain sight). `position`, `duration` and `seek` count from the start of its
/// `Clip`'s part.
pub(crate) struct Player {
    asset: Retained<AVURLAsset>,
    pub(crate) player: Retained<AVQueuePlayer>,
    queue: Vec<Copy>,
    clip: Clip,
    /// Where the part it plays starts in the file, in seconds, once loaded, and where it ends if before the file does.
    from: f64,
    to: Option<f64>,
    /// Stopped because the copy on turn isn't at `from` yet.
    held: bool,
    /// A layer may show it: at the end of a file played once the last copy stays queued, paused, or the layer would go
    /// black.
    pub(crate) layered: bool,
    /// May be heard. Without it, each item's sound tracks are turned off once it is ready, so they aren't decoded.
    sound: bool,
    turned: Option<Retained<AVVideoComposition>>,
    attributes: Retained<NSDictionary<NSString, AnyObject>>,
    mtm: MainThreadMarker,
    /// Kept so every window draws the same one.
    pub(crate) frame: Option<CFRetained<CVPixelBuffer>>,
    /// Where in the file `frame` starts.
    frame_time: Option<CMTime>,
    pub(crate) frames: u64,
    next_frame: Instant,
    period: Option<f64>,
    pub(crate) repeat: bool,
    muted: bool,
    paused: bool,
    length: Option<f64>,
    /// Nothing is queued again until `play` or `seek`.
    ended: bool,
    /// Where the next copy queued starts, in the part it plays, if not at the beginning: its last one was gone.
    resume: Option<f64>,
    sought: Option<Sought>,
}

/// On its way to where `seek` sent it, macOS says that it is still where it was.
struct Sought {
    to: f64,
    at: Instant,
    there: Arc<AtomicBool>,
    /// When it was seen to be there, and `Player.frames` then: one that came earlier may be of a seek before it.
    seen: Option<(Instant, u64)>,
}

struct Copy {
    item: Retained<AVPlayerItem>,
    output: Retained<AVPlayerItemVideoOutput>,
    /// The output is on the item. The first in the queue and one sent again wait until they are `placed`: with an output
    /// on it, an item now and then stops on its way there, or hands over a frame from before it. Not the other copies:
    /// having waited, a loop starts over on the frame before its start.
    added: bool,
    /// Where it starts in the file, in seconds.
    start: f64,
    /// What waits for its tracks is done: its sound turned off (`Player.sound`), sent to the start (`Player.from`).
    ready: bool,
    /// At the start: none of it may be seen or heard before.
    placed: Arc<AtomicBool>,
    /// When it was last sent to the start, and how long until it is sent again.
    sent: Option<(Instant, Duration)>,
}

impl Player {
    /// `open` from code that runs on the main thread without a marker for it.
    pub(crate) fn open_here(path: &Path, repeat: bool) -> Result<Self> {
        Self::open(path, repeat, MainThreadMarker::new().context("not on the main thread")?)
    }

    /// `open_here` for a player nobody will hear (take 0): its sound is never decoded, whatever `set_muted` says.
    pub(crate) fn open_silent(path: &Path, repeat: bool) -> Result<Self> {
        let mut player = Self::open_here(path, repeat)?;
        player.sound = false;
        Ok(player)
    }

    pub(crate) fn open(path: &Path, repeat: bool, mtm: MainThreadMarker) -> Result<Self> {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str().context("path isn't UTF-8")?));
        let format = NSNumber::new_u32(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
        let yes = NSNumber::new_bool(true);
        let none = NSDictionary::<NSString, AnyObject>::new();
        // SAFETY: the CoreVideo keys are immutable static CFStrings, toll-free bridged to NSString.
        let keys: [&NSString; 3] = unsafe {
            [kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferMetalCompatibilityKey, kCVPixelBufferIOSurfacePropertiesKey]
                .map(|key: &CFString| &*(key as *const CFString).cast::<NSString>())
        };
        // GPUI's Metal renderer only draws 420f, IOSurface-backed buffers.
        let attributes = NSDictionary::from_slices(&keys, &[format.as_ref(), yes.as_ref(), none.as_ref()]);
        // SAFETY: plain AVFoundation calls with valid arguments, on the main thread.
        let (asset, player) = unsafe {
            let asset = AVURLAsset::URLAssetWithURL_options(&url, None);
            asset.loadValuesAsynchronouslyForKeys_completionHandler(&NSArray::from_slice(&[ns_string!("duration"), ns_string!("tracks")]), None);
            let player = AVQueuePlayer::new(mtm);
            player.setMuted(true);
            (asset, player)
        };
        Ok(Player {
            asset,
            player,
            queue: Vec::new(),
            clip: Clip::default(),
            from: 0.0,
            to: None,
            held: false,
            layered: false,
            sound: true,
            turned: None,
            attributes,
            mtm,
            frame: None,
            frame_time: None,
            frames: 0,
            next_frame: Instant::now(),
            period: None,
            repeat,
            muted: true,
            paused: false,
            length: None,
            ended: false,
            resume: None,
            sought: None,
        })
    }

    /// Takes the frame due now if a new one is decoded, and keeps the queue filled.
    pub(crate) fn poll(&mut self) -> Result<()> {
        // SAFETY: plain AVFoundation calls with valid arguments, on the main thread.
        unsafe {
            if self.queue.is_empty() && !self.loaded()? {
                return Ok(());
            }
            let items = self.player.items();
            let before = self.queue.len();
            self.queue.retain(|copy| items.iter().any(|i| i == copy.item));
            if let Some(copy) = self.queue.iter().find(|copy| copy.item.status() == AVPlayerItemStatus::Failed) {
                bail!(describe(copy.item.error()));
            }
            // Not with another copy queued (a loop turned off): stopped before that one, the player goes back to the last key
            // frame, and at once when that one is taken out.
            let stays = self.layered && !self.repeat && self.queue.len() < 2;
            // AVPlayerActionAtItemEndPause and AVPlayerActionAtItemEndAdvance.
            let _: () = msg_send![&*self.player, setActionAtItemEnd: if stays { 1isize } else { 0 }];
            let rate: f32 = msg_send![&*self.player, rate];
            let over = stays && rate == 0.0 && !self.paused && !self.held && self.length.is_some_and(|l| l - self.position() < 0.05);
            // Played once and gone, or at its end for good: done, holding the last frame.
            if (before > 0 && self.queue.is_empty() && !self.repeat) || over {
                if over && !self.ended {
                    self.take_frame();
                    // At the very end, the next layer it gets would send it back to the last key frame. Not just before the
                    // end: where the sound is longer there is no picture, and the layers would be black.
                    if let Some(last) = self.frame_time {
                        let zero = self.time(0.0);
                        self.player.seekToTime_toleranceBefore_toleranceAfter(last, zero, zero);
                    }
                }
                self.ended = true;
            }
            if self.ended {
                if !self.queue.is_empty() {
                    self.take_frame();
                }
                return Ok(());
            }
            let copies = if self.repeat { 2 } else { 1 };
            if self.queue.len() < copies {
                while self.queue.len() < copies {
                    let item = AVPlayerItem::playerItemWithAsset(&self.asset, self.mtm);
                    let output = AVPlayerItemVideoOutput::initWithPixelBufferAttributes(
                        AVPlayerItemVideoOutput::alloc(),
                        Some(&self.attributes),
                    );
                    let start = self.from + self.resume.take().unwrap_or(0.0);
                    let whole = start == 0.0;
                    let added = whole || !self.queue.is_empty();
                    if added {
                        item.addOutput(&output);
                    }
                    item.setVideoComposition(self.turned.as_deref());
                    if let Some(to) = self.to {
                        item.setForwardPlaybackEndTime(self.time(to));
                    }
                    self.player.insertItem_afterItem(&item, None);
                    self.queue.push(Copy { item, output, added, start, ready: self.sound && whole, placed: Arc::new(whole.into()), sent: None });
                }
                if !self.paused {
                    self.player.play();
                }
            }
            // An item's tracks are known once it is ready, before it plays (the second copy is ready well before).
            let zero = self.time(0.0);
            for copy in self.queue.iter_mut().filter(|copy| !copy.ready && copy.item.status() == AVPlayerItemStatus::ReadyToPlay) {
                copy.ready = true;
                if !self.sound {
                    silence(&copy.item);
                }
            }
            // Only a ready item can be sent somewhere. Now and then macOS never says that it is there: sent again, it does.
            for copy in self.queue.iter_mut().filter(|copy| copy.ready && !copy.placed.load(Ordering::Acquire)) {
                let wait = match copy.sent {
                    Some((at, wait)) if at.elapsed() < wait => continue,
                    Some((_, wait)) => wait * 2,
                    None => SEEK_WAIT,
                };
                if copy.sent.replace((Instant::now(), wait)).is_some() && std::mem::take(&mut copy.added) {
                    copy.item.removeOutput(&copy.output);
                }
                let mut start = zero;
                start.value = (copy.start * f64::from(zero.timescale.max(1))).round() as i64;
                copy.item.seekToTime_toleranceBefore_toleranceAfter_completionHandler(start, zero, zero, Some(&arrives(&copy.placed)));
            }
            for copy in self.queue.iter_mut().filter(|copy| !copy.added && copy.placed.load(Ordering::Acquire)) {
                copy.added = true;
                copy.item.addOutput(&copy.output);
            }
            if !self.queue[0].placed.load(Ordering::Acquire) {
                if !std::mem::replace(&mut self.held, true) {
                    self.player.pause();
                }
                return Ok(());
            }
            if std::mem::take(&mut self.held) && !self.paused {
                self.player.play();
            }
        }
        self.take_frame();
        Ok(())
    }

    /// The one due now, if a new one is decoded.
    fn take_frame(&mut self) {
        let frames = self.frames;
        if let Some(sought) = self.sought.as_mut().filter(|sought| sought.there.load(Ordering::Acquire)) {
            sought.seen.get_or_insert((Instant::now(), frames));
        }
        let from = self.time(self.from);
        let (item, output) = (self.queue[0].item.clone(), self.queue[0].output.clone());
        // SAFETY: plain AVFoundation calls, on the main thread.
        unsafe {
            let time = item.currentTime();
            let mut shown = time;
            // A loop's next copy may begin a few milliseconds before its start.
            if seconds(time.value, time.timescale) > seconds(from.value, from.timescale) - 0.001
                && output.hasNewPixelBufferForItemTime(time)
                && let Some(frame) = output.copyPixelBufferForItemTime_itemTimeForDisplay(time, &mut shown)
                // The frame that starts right at the end is after it.
                && self.to.is_none_or(|to| seconds(shown.value, shown.timescale) < to)
            {
                (self.frame, self.frame_time) = (Some(frame.into()), Some(shown));
                self.frames += 1;
                // The next frame is due one period after this one was; timed from the video's
                // clock, so late redraws don't add up.
                let period = self.frame_period(&item);
                let ahead = seconds(shown.value, shown.timescale) + period - seconds(time.value, time.timescale);
                self.next_frame = Instant::now() + Duration::from_secs_f64(ahead.clamp(0.0, period));
            }
        }
    }

    pub(crate) fn set_muted(&mut self, muted: bool) {
        if muted != self.muted {
            self.muted = muted;
            // SAFETY: plain AVFoundation call, on the main thread.
            unsafe { self.player.setMuted(muted) };
        }
    }

    /// 0 (silent) to 1 (the file's own level).
    pub(crate) fn set_volume(&self, volume: f32) {
        // SAFETY: plain AVFoundation call, on the main thread.
        unsafe { self.player.setVolume(volume.clamp(0.0, 1.0)) };
    }

    /// How it plays. Its start and end count if it hasn't been polled yet.
    pub(crate) fn set_clip(&mut self, clip: Clip) {
        self.clip = clip;
        self.set_volume(clip.volume);
    }

    /// Opened, it goes there before anything of it is seen or heard.
    pub(crate) fn start_at(&mut self, to: f64) {
        self.resume = Some(to).filter(|to| *to > 0.0);
    }

    /// Not at its start yet, where it was opened to start: a layer would show the file's first frame.
    fn starting(&self) -> bool {
        self.resume.is_some() || self.queue.first().is_some_and(|copy| !copy.placed.load(Ordering::Acquire))
    }

    pub(crate) fn paused(&self) -> bool {
        self.paused
    }

    pub(crate) fn ended(&self) -> bool {
        self.ended
    }

    pub(crate) fn pause(&mut self) {
        self.paused = true;
        // SAFETY: plain AVFoundation call, on the main thread.
        unsafe { self.player.pause() };
    }

    /// Plays on; at the end of a file played once, from the start again.
    pub(crate) fn play(&mut self) {
        if self.ended && !self.queue.is_empty() {
            self.go(0.0);
        }
        self.paused = false;
        self.ended = false;
        // Held, `poll` starts it.
        if !self.held {
            // SAFETY: plain AVFoundation call, on the main thread.
            unsafe { self.player.play() };
        }
    }

    /// Its length once it has played to the end.
    pub(crate) fn position(&self) -> f64 {
        if let Some(sought) = self.sought.as_ref().filter(|s| !s.there.load(Ordering::Acquire) && s.at.elapsed() < LANDS) {
            return sought.to;
        }
        match self.queue.first().filter(|_| !self.ended) {
            Some(copy) if !copy.placed.load(Ordering::Acquire) => copy.start - self.from,
            Some(copy) => {
                // SAFETY: plain AVFoundation call, on the main thread.
                let time = unsafe { copy.item.currentTime() };
                (seconds(time.value, time.timescale) - self.from).max(0.0)
            }
            None if self.ended => self.length.unwrap_or(0.0),
            None => self.resume.unwrap_or(0.0),
        }
    }

    pub(crate) fn duration(&self) -> Option<f64> {
        self.length
    }

    /// Exactly, not to the nearest key frame. After the end of a file played once it waits there, paused, for `play`.
    pub(crate) fn seek(&mut self, to: f64) {
        let Some(length) = self.length else { return };
        if std::mem::take(&mut self.ended) {
            self.pause();
        }
        self.go(to.clamp(0.0, length));
    }

    fn go(&mut self, to: f64) {
        let (start, time, zero) = (self.from + to, self.time(self.from + to), self.time(0.0));
        match self.queue.first_mut() {
            None => self.resume = Some(to),
            // `poll` sends it, once it is ready.
            Some(copy) if !copy.placed.load(Ordering::Acquire) => {
                (copy.start, copy.sent, copy.placed) = (start, None, Arc::default());
                self.sought = Some(Sought { to, at: Instant::now(), there: copy.placed.clone(), seen: None });
            }
            Some(_) => {
                let there = Arc::default();
                // SAFETY: plain AVFoundation call, on the main thread; the handler only stores a flag, on any thread.
                unsafe {
                    self.player.seekToTime_toleranceBefore_toleranceAfter_completionHandler(time, zero, zero, &arrives(&there));
                }
                self.sought = Some(Sought { to, at: Instant::now(), there, seen: None });
            }
        }
    }

    /// Its picture is still to come.
    fn landing(&self) -> bool {
        let Some(sought) = self.sought.as_ref().filter(|sought| sought.at.elapsed() < LANDS) else { return false };
        // That picture may come just before macOS says that it is there.
        let shows = self.frame_time.is_some_and(|shown| {
            let before = self.from + sought.to - seconds(shown.value, shown.timescale);
            (-0.001..self.period.unwrap_or(1.0 / 30.0)).contains(&before)
        });
        // None comes where the sound is longer than the picture, or within a picture that was up already.
        let waits = |(at, frames): (Instant, u64)| frames == self.frames && at.elapsed() < KEEP_ALIVE;
        !sought.there.load(Ordering::Acquire) || !shows && sought.seen.is_none_or(waits)
    }

    /// Only once the file has loaded.
    fn time(&self, secs: f64) -> CMTime {
        // SAFETY: plain AVFoundation call, on the main thread; the duration is loaded, so reading it doesn't block.
        let mut time = unsafe { self.asset.duration() };
        // The copy keeps its valid timescale and flags.
        time.value = (secs * f64::from(time.timescale.max(1))).round() as i64;
        time
    }

    /// Paused with a frame, or ended, none is coming: only the slow keep-alive.
    pub(crate) fn next_frame_in(&self) -> Duration {
        // Opened paused (a cued media video), the first frame is still worth a quick look.
        let coming = self.landing()
            || self.queue.first().is_some_and(|copy| !copy.placed.load(Ordering::Acquire));
        // None comes where the sound goes on without a picture.
        let none = self.queue.first().and_then(|copy| copy.sent).is_some_and(|(at, _)| at.elapsed() >= LANDS);
        if (self.paused && (self.frame.is_some() || none) && !coming) || self.ended {
            return KEEP_ALIVE;
        }
        match self.next_frame.saturating_duration_since(Instant::now()) {
            wait if coming || wait.is_zero() => RETRY,
            wait => wait,
        }
    }

    /// On a layer it needs no look per frame: soon while it opens, then as the seconds left (LIVE says them, rounded) go
    /// down, at its end, and at least twice a loop, as a short file's two queued copies would run out between looks and the
    /// layer show black.
    fn next_look(&self) -> Duration {
        if !self.ended && (self.starting() || self.queue.first().is_none_or(|copy| !copy.ready)) {
            return RETRY;
        }
        let Some(length) = self.length.filter(|_| !self.paused && !self.ended) else { return KEEP_ALIVE };
        let left = (length - self.position()).max(0.0);
        let half = if self.repeat { length / 2.0 } else { left };
        let wait = Duration::try_from_secs_f64((left + 0.5).fract().min(half) + 0.01);
        wait.map_or(KEEP_ALIVE, |wait| wait.clamp(Duration::from_millis(50), KEEP_ALIVE))
    }

    /// Seconds per frame: the video's frame rate capped at 60 fps, or 30 fps until it's known.
    fn frame_period(&mut self, item: &AVPlayerItem) -> f64 {
        if self.period.is_none() {
            // SAFETY: -[AVPlayerItem tracks] holds AVPlayerItemTracks, whose assetTrack's
            // nominalFrameRate is a float (0 for audio); none of these are in the enabled bindings.
            // They're loaded once the item plays, so reading them doesn't block.
            let rate = unsafe {
                let tracks: Retained<NSArray<AnyObject>> = msg_send![item, tracks];
                tracks
                    .iter()
                    .filter_map(|track| -> Option<Retained<AnyObject>> { msg_send![&*track, assetTrack] })
                    .map(|track| -> f32 { msg_send![&*track, nominalFrameRate] })
                    .fold(0.0, f32::max)
            };
            if rate > 0.0 {
                self.period = Some(1.0 / f64::from(rate.min(60.0)));
            }
        }
        self.period.unwrap_or(1.0 / 30.0)
    }

    /// Loading them first means opening never blocks, and a file that ends instantly can't make the queue spin.
    fn loaded(&mut self) -> Result<bool> {
        let mut error: Option<Retained<NSError>> = None;
        // SAFETY: statusOfValueForKey:error: (missing from the bindings) returns an AVKeyValueStatus
        // and takes an NSError out-parameter. Duration and tracks are read only once loaded, so they don't block.
        unsafe {
            let tracks: AVKeyValueStatus =
                msg_send![&self.asset, statusOfValueForKey: ns_string!("tracks"), error: std::ptr::null_mut::<*mut NSError>()];
            let status: AVKeyValueStatus =
                msg_send![&self.asset, statusOfValueForKey: ns_string!("duration"), error: &mut error];
            match status {
                AVKeyValueStatus::Loaded if matches!(tracks, AVKeyValueStatus::Unknown | AVKeyValueStatus::Loading) => Ok(false),
                AVKeyValueStatus::Loaded if self.asset.duration().value > 0 => {
                    self.turned = turned(&self.asset);
                    let length = self.asset.duration();
                    let length = seconds(length.value, length.timescale);
                    let (from, to) = self.clip.span(length);
                    (self.from, self.to, self.length) = (from, (to < length).then_some(to), Some(to - from));
                    Ok(true)
                }
                AVKeyValueStatus::Loaded => bail!("the file has no duration"),
                AVKeyValueStatus::Failed | AVKeyValueStatus::Cancelled => bail!(describe(error)),
                _ => Ok(false),
            }
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // SAFETY: plain AVFoundation calls, on the main thread.
        unsafe {
            self.player.pause();
            self.player.removeAllItems();
        }
    }
}

/// For a video stored on its side (a phone's): the frames an item's output hands over are as stored. None for one
/// stored as it is shown.
///
/// # Safety
/// On the main thread, with the asset's tracks loaded.
unsafe fn turned(asset: &AVURLAsset) -> Option<Retained<AVVideoComposition>> {
    // SAFETY: -[AVAsset tracksWithMediaType:] holds AVAssetTracks, whose preferredTransform is a CGAffineTransform;
    // neither is in the enabled bindings. "vide" is AVMediaTypeVideo.
    unsafe {
        let tracks: Retained<NSArray<AnyObject>> = msg_send![asset, tracksWithMediaType: ns_string!("vide")];
        let on_its_side = tracks.iter().any(|track| {
            let t: CGAffineTransform = msg_send![&*track, preferredTransform];
            t.b != 0. || t.a < 0. || t.d < 0.
        });
        // Its replacement only calls back; the tracks are loaded, so this doesn't wait for the file.
        #[allow(deprecated)]
        on_its_side.then(|| AVVideoComposition::videoCompositionWithPropertiesOfAsset(asset))
    }
}

/// # Safety
/// On the main thread, with the item ready (its tracks loaded).
unsafe fn silence(item: &AVPlayerItem) {
    // SAFETY: -[AVPlayerItem tracks] holds AVPlayerItemTracks (`enabled` is a BOOL property), each with an
    // AVAssetTrack whose mediaType is an NSString; none of these are in the enabled bindings.
    unsafe {
        let tracks: Retained<NSArray<AnyObject>> = msg_send![item, tracks];
        for track in tracks.iter() {
            let asset: Option<Retained<AnyObject>> = msg_send![&*track, assetTrack];
            let kind: Option<Retained<NSString>> = asset.and_then(|asset| msg_send![&*asset, mediaType]);
            // AVMediaTypeAudio.
            if kind.is_some_and(|kind| &*kind == ns_string!("soun")) {
                let _: () = msg_send![&*track, setEnabled: false];
            }
        }
    }
}

/// For a seek: sets `there` when it has arrived, not when another was sent before it did.
fn arrives(there: &Arc<AtomicBool>) -> RcBlock<dyn Fn(Bool)> {
    let there = there.clone();
    RcBlock::new(move |finished: Bool| {
        if finished.as_bool() {
            there.store(true, Ordering::Release);
        }
    })
}

fn seconds(value: i64, timescale: i32) -> f64 {
    value as f64 / f64::from(timescale.max(1))
}

fn describe(error: Option<Retained<NSError>>) -> String {
    error.map_or_else(|| "unknown error".into(), |e| e.localizedDescription().to_string())
}

#[cfg(test)]
mod tests {
    // tests/video.rs (harness = false) builds this with cfg(test) but drops the #[test]s. Not a glob:
    // gpui's `test` attribute would shadow the standard one.
    #[allow(unused_imports)]
    use super::{Clip, Players};

    #[test]
    fn a_part_of_a_file_never_plays_on_a_layer() {
        let file = std::path::Path::new("clip.mp4");
        let mut players = Players::default();
        assert!(players.whole(file, 7));
        players.clips.insert(file.into(), Clip { volume: 0.2, ..Clip::default() });
        assert!(players.whole(file, 7));
        for clip in [Clip { start_ms: 1, ..Clip::default() }, Clip { end_ms: 9000, ..Clip::default() }] {
            players.clips.insert(file.into(), clip);
            // A theme's background of the same file plays all of it.
            assert!(!players.whole(file, 7) && players.whole(file, 0), "{clip:?}");
        }
    }

    #[test]
    fn a_layer_drawn_once_a_second_is_never_held() {
        // A macOS output draws its video layer every KEEP_ALIVE; a view keeping the player between must not pause it.
        assert!(super::frame::HOLD >= super::KEEP_ALIVE + std::time::Duration::from_millis(250));
    }

    #[test]
    fn two_spellings_of_a_file_share_a_player_and_few_paths_are_remembered() {
        // macOS's temp folder is under /var, a link to /private/var.
        let dir = std::env::temp_dir();
        let mut players = Players::default();
        let key = players.key(&dir, 7);
        assert_eq!(key, (dir.canonicalize().unwrap(), 7));
        assert_eq!(players.key(&key.0, 7), key);
        assert_eq!(players.key(&dir.join("."), 7), key);
        assert_eq!(players.key(&dir, 7), key);
        let missing = dir.join("no-such-video.mp4");
        assert_eq!(players.key(&missing, 0), (missing.clone(), 0));
        for n in 0..200 {
            players.key(&dir.join(format!("missing-{n}.mp4")), 0);
        }
        assert!(players.canonical.len() <= 64, "{} paths remembered", players.canonical.len());
    }
}
