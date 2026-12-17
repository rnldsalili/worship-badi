//! Videos decoded by AVFoundation and drawn with GPUI's `surface` element (CVPixelBuffer,
//! kCVPixelFormatType_420YpCbCr8BiPlanarFullRange): muted, looping backgrounds, and media-bin
//! videos played once per showing ("take"), whose sound only the output turns on. The same
//! `Player` plays the media bin's audio files, without a view.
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
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo, kCGColorSpaceSRGB,
};
use objc2_core_media::CMTime;
use objc2_core_video::{
    CVPixelBuffer, kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferMetalCompatibilityKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNumber, NSString, NSURL, ns_string};
use std::collections::HashMap;

// Only `Hold` is used here; the rest is the Windows and Linux backends' arithmetic.
#[allow(dead_code)]
#[path = "video_frame.rs"]
mod frame;
pub use frame::Clip;
use frame::Hold;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Players nobody has drawn for this long are stopped and dropped.
const IDLE: Duration = Duration::from_secs(3);
/// How soon to look again while a file loads or a frame is late.
const RETRY: Duration = Duration::from_millis(8);
/// How often a view is redrawn while its video is paused or ended, or while Black covers it (`keep`): no
/// new frame is drawn, but drawing it tells the idle sweep it is still shown, so it holds its frame or
/// plays on rather than starting over. Under `IDLE`.
const KEEP_ALIVE: Duration = Duration::from_secs(1);

/// The current frame of the video at `path`, scaled to cover the parent and cropped to it.
/// Redraws the calling view when each new frame is due. Every caller showing the same file
/// shares one player, so the output and the operator's previews show the same frame.
/// Black until the first frame is decoded, and black if the file can't be played.
/// Players nobody has drawn for a few seconds are stopped and dropped.
pub fn video_layer(path: &Path, window: &mut Window, cx: &mut App) -> AnyElement {
    media_video(path, 0, true, ObjectFit::Cover, Duration::ZERO, window, cx)
}

/// `video_layer` for an output: the video plays on a Core Animation layer (`AVPlayerLayer`) under the window's GPUI
/// content, shown through GPUI's `NativeView`, so a video frame costs the app no draw and the window server composites
/// it (window capture included). What is painted after it covers it; element opacity does not reach it. One per window
/// and file, kept while both are (hidden under Black); the view is redrawn about once a second, which keeps the player.
/// A covered window (a capture window under another app's, say OBS's) draws it as `video_layer` does: the window
/// server then updates the layer only now and then (grabs held one frame 0.2–0.5 s), and the capture would stutter.
pub fn video_plane(path: &Path, window: &mut Window, cx: &mut App) -> AnyElement {
    if window.visibility() == WindowVisibility::Hidden {
        return video_layer(path, window, cx);
    }
    let none = || div().size_full().bg(black()).into_any_element();
    // Drawn (which polls the player) at least twice a loop: a short clip's two queued copies would run out between
    // draws, and the layer show black.
    let every = progress(path, 0, cx)
        .and_then(|(_, length)| Duration::try_from_secs_f64(length / 2.).ok())
        .map_or(KEEP_ALIVE, |half| half.clamp(Duration::from_millis(50), KEEP_ALIVE));
    current_frame(path, 0, true, every, true, window, cx);
    let players = cx.global_mut::<Players>();
    let key = (window.window_handle().window_id(), players.key(path, 0));
    let Some(player) = players.map.get(&key.1).and_then(|e| e.player.as_ref()).map(|p| p.player.clone()) else {
        return none();
    };
    // A player dropped and opened again (the idle sweep) needs a new layer.
    if let Some(plane) = players.planes.get(&key).filter(|p| std::ptr::eq(&*p.player, &*player)) {
        return plane.view.clone().into_any_element();
    }
    // SAFETY: AppKit and AVFoundation calls on the main thread (AVPlayerLayer isn't in the enabled bindings); the
    // NSView is new and in no hierarchy, as `NativeView::new` asks. A layer-hosting view: its layer is set first.
    let made = unsafe {
        let view: Retained<AnyObject> = msg_send![objc2::class!(NSView), new];
        let layer: Retained<AnyObject> = msg_send![objc2::class!(AVPlayerLayer), playerLayerWithPlayer: &*player];
        // The value of AVLayerVideoGravityResizeAspectFill: cover and crop, as `ObjectFit::Cover`.
        let _: () = msg_send![&*layer, setVideoGravity: ns_string!("AVLayerVideoGravityResizeAspectFill")];
        let _: () = msg_send![&*view, setLayer: &*layer];
        let _: () = msg_send![&*view, setWantsLayer: true];
        NativeView::new(std::ptr::NonNull::from(&*view).cast(), window, cx)
    };
    let view = match made {
        Ok(view) => view,
        Err(e) => {
            log::error!("can't show video {}: {e:#}", path.display());
            return none();
        }
    };
    // What shows until the layer has a frame, and where it lags a resize.
    view.set_background(black(), cx);
    let plane = Plane { view: view.clone(), player };
    cx.global_mut::<Players>().planes.insert(key, plane);
    view.into_any_element()
}

/// `video_layer` for one showing of a media-bin video: `take` names the showing (0 = the shared,
/// muted background player), so the output and the LIVE preview share its player while a new
/// showing starts over. `repeat` plays it again at its end, else it holds its last frame. It is
/// muted unless `set_sound` names it. The view is redrawn for a new frame no more often than `every` (0: each
/// frame, at the refresh it is due at).
pub fn media_video(
    path: &Path,
    take: u64,
    repeat: bool,
    fit: ObjectFit,
    every: Duration,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let frame = current_frame(path, take, repeat, every, true, window, cx);
    div()
        .size_full()
        .overflow_hidden()
        .bg(black())
        .children(frame.map(|frame| surface(frame).size_full().object_fit(fit)))
        .into_any_element()
}

/// For a view that shows `media_video(path, take, repeat, …)` but draws nothing of it now (Black covers
/// it): its player plays on (opened if needed), so it is where it should be when the view draws it
/// again; a silent looping background (take 0) that no view drew for `HOLD` pauses instead, and plays
/// on from there when one does. The view is redrawn about once a second, not at the frame rate.
pub fn keep(path: &Path, take: u64, repeat: bool, window: &mut Window, cx: &mut App) {
    current_frame(path, take, repeat, KEEP_ALIVE, false, window, cx);
}

/// `path`'s showing `take` goes live: it plays from its first frame, where it was opened paused (for
/// NEXT, when it was cued), or opened now.
pub fn start(path: &Path, take: u64, repeat: bool, cx: &mut App) {
    let players = cx.default_global::<Players>();
    let key = players.key(path, take);
    let entry = players.map.entry(key).or_insert_with_key(|key| Entry::open(&key.0, take, repeat, players.clips.get(path)));
    entry.drawn = Instant::now();
    if let Some(player) = &mut entry.player {
        player.play();
    }
    if !std::mem::replace(&mut players.sweeping, true) {
        sweep_idle(cx);
    }
}

/// The one player allowed to make a sound: the media video the output shows, by path and take.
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

/// How often a covered window must be drawn for the videos it shows (`platform::keep_drawing`): at every refresh
/// while one plays in it, about once a second while one was drawn or kept in it lately (so its player stays), else
/// None.
pub fn frames_wanted(window: WindowId, cx: &App) -> Option<Duration> {
    let players = cx.try_global::<Players>()?;
    if players.watching.keys().any(|((w, _), _)| *w == window) {
        return Some(Duration::ZERO);
    }
    players.shown.get(&window).filter(|at| at.elapsed() < IDLE).map(|_| KEEP_ALIVE)
}

/// How every media-bin showing (a take other than 0) of `path` plays from now on: its volume in those open too, its
/// start and end in those opened after this. A theme's background of the same file is silent and whole, and stays as it
/// is. Asks nothing of the disk.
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

/// Where the shared player of `path`'s showing `take` is, and how long the part it plays is, in seconds.
/// None until it has loaded, or when nobody draws it.
pub fn progress(path: &Path, take: u64, cx: &App) -> Option<(f64, f64)> {
    let players = cx.try_global::<Players>()?;
    let path = players.canonical.get(path).cloned().unwrap_or_else(|| canonical(path));
    let player = players.map.get(&(path, take))?.player.as_ref()?;
    Some((player.position(), player.duration()?))
}

/// A video's or audio file's length in ms (0 when AVFoundation can't tell). Blocks while it reads
/// the file: run it off the main thread.
pub fn length_ms(path: &Path) -> Result<u64> {
    let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str().context("path isn't UTF-8")?));
    // SAFETY: an AVURLAsset may be read on any thread; `duration` loads synchronously, which
    // is why this runs off the main thread.
    let length = unsafe { AVURLAsset::URLAssetWithURL_options(&url, None).duration() };
    let ms = length.value as f64 * 1000. / f64::from(length.timescale.max(1));
    Ok(ms.max(0.) as u64)
}

/// The video's first frame, as large as fits `fit` (px), its shape kept and turned as the file says: the still
/// thumbnails and NEXT show. Blocks while it decodes: run it off the main thread.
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

/// The newest frame of the shared player for `path` and `take`, opening it if needed. The calling view
/// is redrawn when the next frame is due, but no sooner than `soonest`. `drawn`: the view draws it, rather than
/// only keeping it (`keep`).
fn current_frame(
    path: &Path,
    take: u64,
    repeat: bool,
    soonest: Duration,
    drawn: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<CFRetained<CVPixelBuffer>> {
    let players = cx.default_global::<Players>();
    let key = players.key(path, take);
    let loud = players.sound.as_ref() == Some(&key);
    let entry = players.map.entry(key.clone()).or_insert_with_key(|key| Entry::open(&key.0, take, repeat, players.clips.get(path)));
    entry.drawn = Instant::now();
    let player = entry.player.as_mut()?;
    player.repeat = repeat;
    player.set_muted(!loud);
    // A silent looping background nobody draws (Black, a picture over it) pauses; drawn, it plays on.
    if drawn {
        if entry.hold.drawn(entry.drawn) {
            player.play();
        }
    } else if entry.hold.kept(Instant::now(), take == 0 && repeat && !loud) {
        player.pause();
    }
    if let Err(e) = player.poll() {
        log_error(path, &e);
        entry.player = None;
        return None;
    }
    let frame = player.frame.clone();
    let view = (window.window_handle().window_id(), window.current_view());
    players.shown.insert(view.0, Instant::now());
    // Drawn and playing: the window's own frames look for the next video frame (`watch`), so it is drawn at the
    // refresh it is due at, and the view wakes once per video frame with no timer in between. One drawn no more
    // often than `soonest` (the LIVE preview) wakes on a timer instead.
    let watched = drawn && soonest.is_zero() && !player.paused && !player.ended;
    let wait = player.next_frame_in().max(soonest);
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

/// On each of the view's window frames, looks for a new frame of the player it showed, and redraws the view when there
/// is one (or the player paused, ended, failed or went).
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

/// Redraws `view` at `due`, unless an earlier wake-up has replaced this one.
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

/// Every few seconds, drops the players nobody drew since the last check. Stops when none are left.
fn sweep_idle(cx: &mut App) {
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(IDLE).await;
            let done = cx.update(|cx| {
                let open: Vec<WindowId> = cx.windows().iter().map(|w| w.window_id()).collect();
                let players = cx.global_mut::<Players>();
                // Failed entries stay, so each bad file is logged once.
                players.map.retain(|_, e| e.player.is_none() || e.drawn.elapsed() < IDLE);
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
/// Canonical path and take (0 = backgrounds).
type PlayerKey = (PathBuf, u64);

#[derive(Default)]
struct Players {
    /// By canonical path and take (0 = backgrounds).
    map: HashMap<(PathBuf, u64), Entry>,
    /// The player `set_sound` let make a sound.
    sound: Option<(PathBuf, u64)>,
    sweeping: bool,
    /// When each view showing a paused, ended or kept video is next redrawn.
    wakes: HashMap<(WindowId, EntityId), Instant>,
    /// Views showing a playing video, by view and player, each with the player's frame count when it last drew (`watch`).
    watching: HashMap<(ViewId, PlayerKey), u64>,
    /// `set_clip`'s, by the path it was given: the media bin's, as its slides name it.
    clips: HashMap<PathBuf, Clip>,
    /// Each path asked for, canonical: views ask at the frame rate, and resolving a path reads the disk.
    canonical: HashMap<PathBuf, PathBuf>,
    /// When each window last drew or kept a video (`frames_wanted`).
    shown: HashMap<WindowId, Instant>,
    /// The video layers shown under windows' content (`video_plane`), by window and player.
    planes: HashMap<(WindowId, PlayerKey), Plane>,
}

/// A player's video layer in one window.
struct Plane {
    view: NativeView,
    /// The player it shows (the layer holds it too).
    player: Retained<AVQueuePlayer>,
}

impl Global for Players {}

impl Players {
    /// The map's key for `path`'s showing `take`: by canonical path, so two spellings of one file
    /// share a player.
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

impl Entry {
    /// Opens `path`'s showing `take`: a media take (not 0) paused on its first frame until `start`.
    fn open(path: &Path, take: u64, repeat: bool, clip: Option<&Clip>) -> Self {
        // Take 0 is never heard (`set_sound` names a media-bin take).
        let player = if take == 0 { Player::open_silent(path, repeat) } else { Player::open_here(path, repeat) };
        let mut player = player.inspect_err(|e| log_error(path, e)).ok();
        if take != 0
            && let Some(player) = &mut player
        {
            player.pause();
            player.set_clip(clip.copied().unwrap_or_default());
        }
        Entry { player, drawn: Instant::now(), hold: Hold::default() }
    }
}

struct Entry {
    /// None: the file can't be played (already logged).
    player: Option<Player>,
    /// Drawn or kept.
    drawn: Instant,
    /// Paused because only kept, until a view draws it.
    hold: Hold,
}

/// An AVQueuePlayer playing one file, muted until told otherwise. Looping, it always has a second
/// copy of the file queued, so playback runs on without a gap (what AVPlayerLooper does, but here
/// each copy's video output is in plain sight). Played once, it holds its last frame at the end.
/// `position`, `duration` and `seek` count from the start of the part its `Clip` names.
pub(crate) struct Player {
    asset: Retained<AVURLAsset>,
    player: Retained<AVQueuePlayer>,
    /// The player's queue.
    queue: Vec<Copy>,
    clip: Clip,
    /// Where the part it plays starts in the file, in seconds, once loaded, and where it ends if before the file does.
    from: f64,
    to: Option<f64>,
    /// Stopped because the copy on turn isn't at `from` yet.
    held: bool,
    /// May be heard. Without it, each item's sound tracks are turned off once it is ready, so they aren't decoded.
    sound: bool,
    /// Turns the frames of a video stored on its side (`turned`).
    turned: Option<Retained<AVVideoComposition>>,
    attributes: Retained<NSDictionary<NSString, AnyObject>>,
    mtm: MainThreadMarker,
    /// The newest frame, kept so every window draws the same one.
    pub(crate) frame: Option<CFRetained<CVPixelBuffer>>,
    /// Frames taken so far.
    pub(crate) frames: u64,
    /// When the frame after it is due.
    next_frame: Instant,
    /// Seconds per frame, once the video's frame rate is known.
    period: Option<f64>,
    /// Plays again from the start at the end.
    pub(crate) repeat: bool,
    muted: bool,
    paused: bool,
    /// How long the part it plays is, in seconds, once loaded.
    length: Option<f64>,
    /// Played once to its end: nothing is queued again until `play`.
    ended: bool,
}

/// The file in the player's queue, with its own video output.
struct Copy {
    item: Retained<AVPlayerItem>,
    output: Retained<AVPlayerItemVideoOutput>,
    /// The output is on the item. The first in the queue that turns its frames (`Player.turned`) waits until it is
    /// `placed`, or now and then it hands over the file's first frame. Not the copies after it: having waited, a loop
    /// starts over on the frame before its start.
    added: bool,
    /// What waits for its tracks is done: its sound turned off (`Player.sound`), sent to the start (`Player.from`).
    ready: bool,
    /// At the start: none of it may be seen or heard before.
    placed: Arc<AtomicBool>,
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
            sound: true,
            turned: None,
            attributes,
            mtm,
            frame: None,
            frames: 0,
            next_frame: Instant::now(),
            period: None,
            repeat,
            muted: true,
            paused: false,
            length: None,
            ended: false,
        })
    }

    /// Takes the frame due now if a new one is decoded, and keeps the queue filled. Errors if the
    /// file can't be played.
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
            // Played once and gone: done, holding the last frame.
            if before > 0 && self.queue.is_empty() && !self.repeat {
                self.ended = true;
            }
            if self.ended {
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
                    let whole = self.from == 0.0;
                    let added = whole || self.turned.is_none() || !self.queue.is_empty();
                    if added {
                        item.addOutput(&output);
                    }
                    item.setVideoComposition(self.turned.as_deref());
                    if let Some(to) = self.to {
                        item.setForwardPlaybackEndTime(self.time(to));
                    }
                    self.player.insertItem_afterItem(&item, None);
                    self.queue.push(Copy { item, output, added, ready: self.sound && whole, placed: Arc::new(whole.into()) });
                }
                if !self.paused {
                    self.player.play();
                }
            }
            // An item's tracks are known once it is ready, before it plays (the second copy is ready well before).
            let (from, zero) = (self.time(self.from), self.time(0.0));
            for copy in self.queue.iter_mut().filter(|copy| !copy.ready && copy.item.status() == AVPlayerItemStatus::ReadyToPlay) {
                copy.ready = true;
                if !self.sound {
                    silence(&copy.item);
                }
                // Only a ready item can be sent somewhere.
                if self.from > 0.0 {
                    let placed = copy.placed.clone();
                    let there = RcBlock::new(move |_: Bool| placed.store(true, Ordering::Release));
                    copy.item.seekToTime_toleranceBefore_toleranceAfter_completionHandler(from, zero, zero, Some(&there));
                }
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
            let (item, output) = (self.queue[0].item.clone(), self.queue[0].output.clone());
            let time = item.currentTime();
            let mut shown = time;
            if output.hasNewPixelBufferForItemTime(time)
                && let Some(frame) = output.copyPixelBufferForItemTime_itemTimeForDisplay(time, &mut shown)
                // The frame that starts right at the end is after it.
                && self.to.is_none_or(|to| seconds(shown.value, shown.timescale) < to)
            {
                self.frame = Some(frame.into());
                self.frames += 1;
                // The next frame is due one period after this one was; timed from the video's
                // clock, so late redraws don't add up.
                let period = self.frame_period(&item);
                let ahead = seconds(shown.value, shown.timescale) + period - seconds(time.value, time.timescale);
                self.next_frame = Instant::now() + Duration::from_secs_f64(ahead.clamp(0.0, period));
            }
        }
        Ok(())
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
        self.paused = false;
        self.ended = false;
        // Held, `poll` starts it.
        if !self.held {
            // SAFETY: plain AVFoundation call, on the main thread.
            unsafe { self.player.play() };
        }
    }

    /// Seconds into the part it plays; its length once it has played to the end.
    pub(crate) fn position(&self) -> f64 {
        match self.queue.first() {
            Some(copy) => {
                // SAFETY: plain AVFoundation call, on the main thread.
                let time = unsafe { copy.item.currentTime() };
                (seconds(time.value, time.timescale) - self.from).max(0.0)
            }
            None if self.ended => self.length.unwrap_or(0.0),
            None => 0.0,
        }
    }

    /// How long the part it plays is, in seconds, once loaded.
    pub(crate) fn duration(&self) -> Option<f64> {
        self.length
    }

    /// Jumps to `to` seconds into the part being played: exactly, not to the nearest key frame.
    pub(crate) fn seek(&self, to: f64) {
        let Some(length) = self.length else { return };
        let (time, zero) = (self.time(self.from + to.clamp(0.0, length)), self.time(0.0));
        // SAFETY: plain AVFoundation call, on the main thread.
        unsafe { self.player.seekToTime_toleranceBefore_toleranceAfter(time, zero, zero) };
    }

    /// `secs` into the file as AVFoundation counts it. Only once the file has loaded.
    fn time(&self, secs: f64) -> CMTime {
        // SAFETY: plain AVFoundation call, on the main thread; the duration is loaded, so reading it doesn't block.
        let mut time = unsafe { self.asset.duration() };
        // The copy keeps its valid timescale and flags.
        time.value = (secs * f64::from(time.timescale.max(1))).round() as i64;
        time
    }

    /// How long until a new frame can be due; a short retry while loading or if a frame is late. Paused
    /// with a frame, or ended, none is coming: only the slow keep-alive.
    pub(crate) fn next_frame_in(&self) -> Duration {
        // Opened paused (a cued media video), the first frame is still worth a quick look.
        if (self.paused && self.frame.is_some()) || self.ended {
            return KEEP_ALIVE;
        }
        match self.next_frame.saturating_duration_since(Instant::now()) {
            Duration::ZERO => RETRY,
            wait => wait,
        }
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

    /// Whether the file's duration and tracks have loaded. Loading them first means opening never blocks,
    /// and a file that ends instantly can't make the queue spin.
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

/// Turns each frame as the file says, for a video stored on its side (one a phone filmed upright): the frames an item's
/// output hands over are as stored. None for one stored as it is shown, which needs no such pass over each frame.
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

/// Turns off an item's sound tracks, so they aren't decoded or played.
///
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

/// A CMTime's value and timescale in seconds.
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
    use super::Players;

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
        // Asked again, it is remembered; a missing file keys by its own spelling.
        assert_eq!(players.key(&dir, 7), key);
        let missing = dir.join("no-such-video.mp4");
        assert_eq!(players.key(&missing, 0), (missing.clone(), 0));
        for n in 0..200 {
            players.key(&dir.join(format!("missing-{n}.mp4")), 0);
        }
        assert!(players.canonical.len() <= 64, "{} paths remembered", players.canonical.len());
    }
}
