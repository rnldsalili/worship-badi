//! Muted, looping video backgrounds, decoded by AVFoundation and drawn with GPUI's
//! `surface` element (CVPixelBuffer, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange).
use anyhow::{Context as _, Result, bail};
use gpui_kit::*;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AllocAnyThread, MainThreadMarker, msg_send};
use objc2_av_foundation::{
    AVAsynchronousKeyValueLoading, AVKeyValueStatus, AVPlayerItem, AVPlayerItemStatus, AVPlayerItemVideoOutput,
    AVQueuePlayer, AVURLAsset,
};
use objc2_core_foundation::{CFRetained, CFString};
use objc2_core_video::{
    CVPixelBuffer, kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferMetalCompatibilityKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNumber, NSString, NSURL, ns_string};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Players nobody has drawn for this long are stopped and dropped.
const IDLE: Duration = Duration::from_secs(3);
/// How soon to look again while a file loads or a frame is late.
const RETRY: Duration = Duration::from_millis(8);

/// The current frame of the video at `path`, scaled to cover the parent and cropped to it.
/// Redraws the calling view when each new frame is due. Every caller showing the same file
/// shares one player, so the output and the operator's previews show the same frame.
/// Black until the first frame is decoded, and black if the file can't be played.
/// Players nobody has drawn for a few seconds are stopped and dropped.
pub fn video_layer(path: &Path, window: &mut Window, cx: &mut App) -> AnyElement {
    div()
        .size_full()
        .overflow_hidden()
        .bg(black())
        .children(current_frame(path, window, cx).map(|frame| surface(frame).size_full().object_fit(ObjectFit::Cover)))
        .into_any_element()
}

/// The newest frame of the shared player for `path`, opening it if needed.
fn current_frame(path: &Path, window: &mut Window, cx: &mut App) -> Option<CFRetained<CVPixelBuffer>> {
    let key = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let players = cx.default_global::<Players>();
    let entry = players.map.entry(key).or_insert_with_key(|path| {
        let player = MainThreadMarker::new().context("not on the main thread").and_then(|mtm| Player::open(path, mtm));
        Entry { player: player.inspect_err(|e| log_error(path, e)).ok(), drawn: Instant::now() }
    });
    entry.drawn = Instant::now();
    let player = entry.player.as_mut()?;
    if let Err(e) = player.poll() {
        log_error(path, &e);
        entry.player = None;
        return None;
    }
    let frame = player.frame.clone();
    // One wake-up per view: redraws in between (other videos, other windows) don't add timers.
    let due = Instant::now() + player.next_frame_in();
    let view = (window.window_handle().window_id(), window.current_view());
    let wake = players.wakes.get(&view).is_none_or(|&pending| due < pending);
    if wake {
        players.wakes.insert(view, due);
    }
    let sweep = !std::mem::replace(&mut players.sweeping, true);
    if wake {
        wake_at(view, due, cx);
    }
    if sweep {
        sweep_idle(cx);
    }
    frame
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
                let players = cx.global_mut::<Players>();
                // Failed entries stay, so each bad file is logged once.
                players.map.retain(|_, e| e.player.is_none() || e.drawn.elapsed() < IDLE);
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

#[derive(Default)]
struct Players {
    map: HashMap<PathBuf, Entry>,
    sweeping: bool,
    /// When each view showing a video is next redrawn.
    wakes: HashMap<(WindowId, EntityId), Instant>,
}

impl Global for Players {}

struct Entry {
    /// None: the file can't be played (already logged).
    player: Option<Player>,
    drawn: Instant,
}

/// A muted AVQueuePlayer looping one file: it always has a second copy of the file queued,
/// so playback runs on without a gap (what AVPlayerLooper does, but here each copy's video
/// output is in plain sight).
pub(crate) struct Player {
    asset: Retained<AVURLAsset>,
    player: Retained<AVQueuePlayer>,
    /// The player's queue, each item with its own video output.
    queue: Vec<(Retained<AVPlayerItem>, Retained<AVPlayerItemVideoOutput>)>,
    attributes: Retained<NSDictionary<NSString, AnyObject>>,
    mtm: MainThreadMarker,
    /// The newest frame, kept so every window draws the same one.
    pub(crate) frame: Option<CFRetained<CVPixelBuffer>>,
    /// When the frame after it is due.
    next_frame: Instant,
    /// Seconds per frame, once the video's frame rate is known.
    period: Option<f64>,
}

impl Player {
    pub(crate) fn open(path: &Path, mtm: MainThreadMarker) -> Result<Self> {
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
            asset.loadValuesAsynchronouslyForKeys_completionHandler(&NSArray::from_slice(&[ns_string!("duration")]), None);
            let player = AVQueuePlayer::new(mtm);
            player.setMuted(true);
            (asset, player)
        };
        Ok(Player {
            asset,
            player,
            queue: Vec::new(),
            attributes,
            mtm,
            frame: None,
            next_frame: Instant::now(),
            period: None,
        })
    }

    /// Takes the frame due now if a new one is decoded. Errors if the file can't be played.
    pub(crate) fn poll(&mut self) -> Result<()> {
        // SAFETY: plain AVFoundation calls with valid arguments, on the main thread.
        unsafe {
            if self.queue.is_empty() && !self.loaded()? {
                return Ok(());
            }
            let items = self.player.items();
            self.queue.retain(|(item, _)| items.iter().any(|i| i == *item));
            if let Some((item, _)) = self.queue.iter().find(|(item, _)| item.status() == AVPlayerItemStatus::Failed) {
                bail!(describe(item.error()));
            }
            if self.queue.len() < 2 {
                while self.queue.len() < 2 {
                    let item = AVPlayerItem::playerItemWithAsset(&self.asset, self.mtm);
                    let output = AVPlayerItemVideoOutput::initWithPixelBufferAttributes(
                        AVPlayerItemVideoOutput::alloc(),
                        Some(&self.attributes),
                    );
                    item.addOutput(&output);
                    self.player.insertItem_afterItem(&item, None);
                    self.queue.push((item, output));
                }
                self.player.play();
            }
            let (item, output) = self.queue[0].clone();
            let time = item.currentTime();
            let mut shown = time;
            if output.hasNewPixelBufferForItemTime(time)
                && let Some(frame) = output.copyPixelBufferForItemTime_itemTimeForDisplay(time, &mut shown)
            {
                self.frame = Some(frame.into());
                // The next frame is due one period after this one was; timed from the video's
                // clock, so late redraws don't add up.
                let period = self.frame_period(&item);
                let secs = |value: i64, timescale: i32| value as f64 / f64::from(timescale.max(1));
                let ahead = secs(shown.value, shown.timescale) + period - secs(time.value, time.timescale);
                self.next_frame = Instant::now() + Duration::from_secs_f64(ahead.clamp(0.0, period));
            }
        }
        Ok(())
    }

    /// How long until a new frame can be due; a short retry while loading or if a frame is late.
    pub(crate) fn next_frame_in(&self) -> Duration {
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

    /// Whether the file's duration has loaded. Loading it first means opening never blocks,
    /// and a file that ends instantly can't make the queue spin.
    fn loaded(&self) -> Result<bool> {
        let mut error: Option<Retained<NSError>> = None;
        // SAFETY: statusOfValueForKey:error: (missing from the bindings) returns an AVKeyValueStatus
        // and takes an NSError out-parameter. The duration is read only once loaded, so it doesn't block.
        unsafe {
            let status: AVKeyValueStatus =
                msg_send![&self.asset, statusOfValueForKey: ns_string!("duration"), error: &mut error];
            match status {
                AVKeyValueStatus::Loaded if self.asset.duration().value > 0 => Ok(true),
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

fn describe(error: Option<Retained<NSError>>) -> String {
    error.map_or_else(|| "unknown error".into(), |e| e.localizedDescription().to_string())
}
