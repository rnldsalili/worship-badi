//! `video.rs` for Windows (picked in main.rs): videos and audio played by Media Foundation's media
//! engine (`IMFMediaEngine`) in frame-server mode. Muted, looping backgrounds, and media-bin videos
//! played once per showing ("take"), whose sound only the output turns on; the same `Player` plays the
//! media bin's audio files, without a view. Same public API as the macOS `video.rs`.
//!
//! Threads: every call into Media Foundation and Direct3D below runs on GPUI's main thread, a COM
//! single-threaded apartment (GPUI calls `OleInitialize` before any window opens). Media Foundation
//! decodes (on the GPU when the driver can), plays the sound and keeps it in sync with the picture on
//! its own worker threads, sharing the Direct3D device through a DXGI device manager, which is why the
//! device is multithread-protected. The engine's one callback, `EventNotify`, arrives on one of those
//! threads and does nothing: the main thread asks the engine for its state (`GetError`, `IsEnded`,
//! `OnVideoStreamTick`) when it polls. `length_ms` runs on a background thread in a COM multithreaded
//! apartment of its own and touches nothing else here.
//!
//! Frames: GPUI has no `surface` element on Windows. Each window that draws a video asks every engine
//! on each of its own frames (`watch`; GPUI's vsync thread repaints every window each vblank) whether a
//! new frame is ready, and redraws only the views that drew an older one. A slow ticker drops idle
//! players and, about once a second, redraws the views of a paused or ended video, so they keep it
//! (`KEEP_ALIVE`). Drawing a view copies the frame
//! at the size it is drawn (never larger than the video): `TransferVideoFrame` scales and converts it on
//! the GPU into a BGRA texture, which is read back into a GPUI `RenderImage` (BGRA too, so the bytes go
//! in as they are). The image it replaces is dropped from every window's atlas at once. Thumbnails and
//! NEXT copy small and refresh at about 15 frames a second ([video_frame.rs](video_frame.rs)).
//!
//! Media Foundation's DLLs are loaded at run time: Windows N editions without the Media Feature Pack
//! have none, and a static import would stop the whole app from starting. No `crate::` paths:
//! `tests/video.rs` and `examples/video_demo.rs` include this file with `#[path]`.
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CStr, c_void};
use std::mem::ManuallyDrop;
use std::os::windows::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, HMODULE, RECT, S_OK};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
    D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Media::MediaFoundation::{
    CLSID_MFMediaEngineClassFactory, IMFAttributes, IMFDXGIDeviceManager, IMFMediaEngine, IMFMediaEngineClassFactory,
    IMFMediaEngineNotify, IMFMediaEngineNotify_Impl, IMFMediaError, IMFMediaSource, IMFMediaType, IMFSourceReader,
    IMFSourceResolver, MF_MEDIA_ENGINE_CALLBACK, MF_MEDIA_ENGINE_CREATEFLAGS, MF_MEDIA_ENGINE_DXGI_MANAGER, MF_MEDIA_ENGINE_ERR,
    MF_MEDIA_ENGINE_FORCEMUTE, MF_MEDIA_ENGINE_ERR_ABORTED, MF_MEDIA_ENGINE_ERR_DECODE,
    MF_MEDIA_ENGINE_ERR_ENCRYPTED, MF_MEDIA_ENGINE_ERR_NETWORK, MF_MEDIA_ENGINE_ERR_SRC_NOT_SUPPORTED,
    MF_MEDIA_ENGINE_READY_HAVE_METADATA, MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, MF_OBJECT_INVALID, MF_PD_DURATION,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_PIXEL_ASPECT_RATIO,
    MF_MT_SUBTYPE, MF_MT_VIDEO_ROTATION, MF_RESOLUTION_MEDIASOURCE, MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR, MF_VERSION, MFARGB,
    MFMediaType_Video, MFSTARTUP_LITE, MFVideoArea, MFVideoFormat_RGB32,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{BSTR, HRESULT, HSTRING, Interface, PCSTR, PCWSTR, implement, w};

#[path = "video_frame.rs"]
mod frame;
pub use frame::Clip;
use frame::{Hold, Viewers, copy_size, pack_rows, refresh_every};

/// Players nobody has drawn for this long are stopped and dropped; so are copies at a size nobody drew.
const IDLE: Duration = Duration::from_secs(3);
/// Sizes a player keeps copies at; drawing at a new one past this drops the one drawn longest ago.
const MAX_TARGETS: usize = 6;
/// How often the views of a player nobody drew lately are redrawn all the same: paused, ended or under
/// Black (`keep`), no new frame redraws them, and without this the idle check would drop it and the
/// next draw start it over.
const KEEP_ALIVE: Duration = Duration::from_secs(1);

/// `video_layer`: frames are drawn in the app here; macOS plays an output's background on an OS layer.
pub fn video_plane(path: &Path, window: &mut Window, cx: &mut App) -> AnyElement {
    video_layer(path, window, cx)
}

/// The current frame of the video at `path`, scaled to cover the parent and cropped to it.
/// Redraws the calling view when a new frame is ready. Every caller showing the same file
/// shares one player, so the output and the operator's previews show the same frame.
/// Black until the first frame is decoded, and black if the file can't be played.
/// Players nobody has drawn for a few seconds are stopped and dropped.
pub fn video_layer(path: &Path, window: &mut Window, cx: &mut App) -> AnyElement {
    media_video(path, 0, true, ObjectFit::Cover, Duration::ZERO, window, cx)
}

/// `video_layer` for one showing of a media-bin video: `take` names the showing (0 = the shared,
/// muted background player), so the output and the LIVE preview share its player while a new
/// showing starts over. `repeat` plays it again at its end, else it holds its last frame. It is
/// muted unless `set_sound` names it.
/// Small copies already refresh at about 15 fps (`refresh_every`), so `_every` changes nothing here.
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

/// The video's first frame, as large as fits `fit` (px), its shape kept and turned as the file says (the engine turns a
/// playing video by itself): the still thumbnails and NEXT show. Read
/// by a source reader of its own, which decodes and converts it on the CPU: no engine, no Direct3D, no sound. Like
/// `length_ms`, in a COM multithreaded apartment of its own. Blocks while it decodes: run it off the main thread.
pub fn poster(path: &Path, fit: (u32, u32)) -> Result<image::RgbaImage> {
    let _com = Com::multithreaded();
    let mf = mf()?;
    let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let mut raw = null_mut();
    // SAFETY: plain Media Foundation calls with valid arguments; each create function writes one interface pointer
    // into `raw`, which `take` checks before owning it. The buffer is read within its locked length, then unlocked.
    let (mut pixels, (width, height), kind, turn) = unsafe {
        let attributes: IMFAttributes = take((mf.create_attributes)(&mut raw, 1), raw)?;
        // Lets the reader convert the decoder's frames to RGB32.
        attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let url = HSTRING::from(path.as_os_str());
        let reader: IMFSourceReader = take((mf.create_source_reader)(PCWSTR(url.as_ptr()), attributes.as_raw(), &mut raw), raw)
            .context("Media Foundation can't read the file")?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(video, true).context("it has no video")?;
        // Degrees clockwise; only the file's own type has it, not the converted one.
        let turn = reader.GetNativeMediaType(video, 0).and_then(|t| t.GetUINT32(&MF_MT_VIDEO_ROTATION)).unwrap_or(0);
        let rgb: IMFMediaType = take((mf.create_media_type)(&mut raw), raw)?;
        rgb.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        rgb.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(video, None, &rgb).context("this system has no decoder for its video")?;
        let mut sample = None;
        while sample.is_none() {
            let mut flags = 0;
            reader.ReadSample(video, 0, None, Some(&mut flags), None, Some(&mut sample)).context("can't decode its first frame")?;
            ensure!(flags & MF_SOURCE_READERF_ERROR.0 as u32 == 0, "can't decode its first frame");
            ensure!(sample.is_some() || flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 == 0, "it has no frame");
        }
        let kind = reader.GetCurrentMediaType(video)?;
        let size = kind.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (width, height) = ((size >> 32) as usize, (size & 0xffff_ffff) as usize);
        // Negative: the rows go bottom-up.
        let stride = kind.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(width as i32 * 4, |s| s as i32);
        let pitch = stride.unsigned_abs() as usize;
        let buffer = sample.context("it has no frame")?.ConvertToContiguousBuffer()?;
        let (mut data, mut length) = (null_mut(), 0);
        buffer.Lock(&mut data, None, Some(&mut length))?;
        let bytes = std::slice::from_raw_parts(data, length as usize);
        let read = (pitch >= width * 4 && bytes.len() >= pitch * height).then(|| {
            let rows = (0..height).map(|y| if stride < 0 { height - 1 - y } else { y });
            rows.flat_map(|y| &bytes[y * pitch..][..width * 4]).copied().collect::<Vec<u8>>()
        });
        _ = buffer.Unlock();
        let pixels = read.with_context(|| format!("a frame of {length} bytes for {width}×{height}"))?;
        (pixels, (width as u32, height as u32), kind, turn)
    };
    // BGRX to RGBA; the X byte is undefined.
    pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|px| (px[0], px[2], px[3]) = (px[2], px[0], 255));
    let mut still = image::RgbaImage::from_raw(width, height, pixels).context("a frame of the wrong size")?;
    // The picture without the rows a decoder pads it with (1080p H.264 is decoded 1088 rows high).
    let mut area = MFVideoArea::default();
    // SAFETY: MFVideoArea is plain data, the blob's own layout; GetBlob writes at most its size.
    let blob = unsafe { std::slice::from_raw_parts_mut((&raw mut area).cast::<u8>(), size_of::<MFVideoArea>()) };
    // SAFETY: plain Media Foundation call; `blob` is live.
    if unsafe { kind.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, blob, None) }.is_ok() {
        let (x, y) = (area.OffsetX.value.max(0) as u32, area.OffsetY.value.max(0) as u32);
        let (w, h) = (area.Area.cx.max(0) as u32, area.Area.cy.max(0) as u32);
        if w > 0 && h > 0 && x + w <= width && y + h <= height && (w, h) != (width, height) {
            still = image::imageops::crop_imm(&still, x, y, w, h).to_image();
        }
    }
    // Its shape on screen: pixels that aren't square (some DVD and DV video) widen or narrow it.
    // SAFETY: plain Media Foundation call.
    let ratio = unsafe { kind.GetUINT64(&MF_MT_PIXEL_ASPECT_RATIO) }.map_or((1, 1), |r| ((r >> 32).max(1), (r & 0xffff_ffff).max(1)));
    let shown = (f64::from(still.width()) * ratio.0 as f64 / ratio.1 as f64, f64::from(still.height()));
    let fit = if turn % 180 == 90 { (fit.1, fit.0) } else { fit };
    let scale = (f64::from(fit.0) / shown.0).min(f64::from(fit.1) / shown.1).min(1.0);
    let to = ((shown.0 * scale).round().max(1.0) as u32, (shown.1 * scale).round().max(1.0) as u32);
    if to != still.dimensions() {
        still = image::imageops::resize(&still, to.0, to.1, image::imageops::FilterType::Triangle);
    }
    Ok(match turn {
        90 => image::imageops::rotate90(&still),
        180 => image::imageops::rotate180(&still),
        270 => image::imageops::rotate270(&still),
        _ => still,
    })
}

/// For a view that shows `media_video(path, take, repeat, …)` but draws nothing of it now (Black covers
/// it): its player plays on (opened if needed), so it is where it should be when the view draws it
/// again; a silent looping background (take 0) no view drew for `HOLD` pauses instead (`Hold`) and plays
/// on from there when one does. The ticker redraws the view about once a second (`KEEP_ALIVE`), never for a new frame.
pub fn keep(path: &Path, take: u64, repeat: bool, window: &mut Window, cx: &mut App) {
    let view = (window.window_handle().window_id(), window.current_view());
    let players = cx.default_global::<Players>();
    let key = players.key(path, take);
    let loud = players.sound.as_ref() == Some(&key);
    let entry = players.map.entry(key).or_insert_with(|| Entry::open(path, take, repeat, players.clips.get(path)));
    entry.drawn = Instant::now();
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

/// `path`'s showing `take` goes live: it plays from its first frame, where it was opened paused (for
/// NEXT, when it was cued), or opened now.
pub fn start(path: &Path, take: u64, repeat: bool, cx: &mut App) {
    let players = cx.default_global::<Players>();
    let key = players.key(path, take);
    let entry = players.map.entry(key).or_insert_with(|| Entry::open(path, take, repeat, players.clips.get(path)));
    entry.drawn = Instant::now();
    let Some(player) = &mut entry.player else { return };
    player.play();
    if !std::mem::replace(&mut players.ticking, true) {
        tick(cx);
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

/// A video's or audio file's length in ms (0 when the file doesn't say). Errors when Media Foundation
/// is missing or can't read the file. Blocks while it reads the file: run it off the main thread.
pub fn length_ms(path: &Path) -> Result<u64> {
    let _com = Com::multithreaded();
    let mf = mf()?;
    let mut raw = null_mut();
    // SAFETY: the resolver writes one interface pointer into `raw`; `take` checks it before owning it.
    let resolver: IMFSourceResolver = unsafe { take((mf.create_source_resolver)(&mut raw), raw)? };
    let (mut kind, mut object) = (MF_OBJECT_INVALID, None);
    // SAFETY: plain Media Foundation calls with valid arguments; the source is shut down before it goes.
    unsafe {
        let flags = MF_RESOLUTION_MEDIASOURCE.0 as u32;
        resolver
            .CreateObjectFromURL(&HSTRING::from(path.as_os_str()), flags, None, &mut kind, &mut object)
            .context("Media Foundation can't read the file")?;
        let source: IMFMediaSource = object.context("Media Foundation opened nothing")?.cast()?;
        // In 100 ns units; a file that doesn't say is 0, as on the Mac.
        let length = source.CreatePresentationDescriptor().map(|pd| pd.GetUINT64(&MF_PD_DURATION).unwrap_or(0) / 10_000);
        if let Err(e) = source.Shutdown() {
            log::error!("can't close {} after reading its length: {e}", path.display());
        }
        Ok(length?)
    }
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// What a view draws for the shared player of `path` and `take` at `bounds`: the newest frame copied
/// at that size, and where it goes. Opens the player if needed, starts the ticker and watches the window.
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
    let entry = players.map.entry(key).or_insert_with(|| Entry::open(path, take, repeat, players.clips.get(path)));
    entry.drawn = Instant::now();
    if entry.hold.drawn(entry.drawn)
        && let Some(player) = &mut entry.player
    {
        player.play();
    }
    let (mut freed, mut redraw) = (vec![], vec![]);
    let shown = entry.show(view, bounds, &fit, scale, repeat, loud, &mut freed).unwrap_or_else(|e| {
        log_error(path, &e);
        let (images, views) = entry.fail();
        freed.extend(images);
        redraw = views;
        None
    });
    let start = entry.player.is_some() && !std::mem::replace(&mut players.ticking, true);
    watch(window, cx);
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

/// While any player lives: every half `KEEP_ALIVE`, polls each engine (for a window that is not drawn,
/// such as a minimized one), redraws the views it keeps alive and drops players and copies nobody drew
/// for `IDLE`. Stops when no player is left.
fn tick(cx: &mut App) {
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(KEEP_ALIVE / 2).await;
            let ticking = cx.update(|cx| {
                let open: Vec<WindowId> = cx.windows().iter().map(|w| w.window_id()).collect();
                let players = cx.global_mut::<Players>();
                players.watched.retain(|w| open.contains(w));
                let (mut freed, mut redraw) = (vec![], vec![]);
                players.map.retain(|(path, _), entry| {
                    // Failed entries stay, so each bad file is logged once.
                    // shortcut: a video that failed on a lost GPU stays black until restart even after a new
                    // device is made (gpu()); drop failed entries on device loss if VM or field reports show it.
                    if entry.player.is_some() && entry.drawn.elapsed() >= IDLE {
                        freed.extend(entry.targets.drain(..).filter_map(|t| t.image));
                        return false;
                    }
                    entry.poll(path, &mut freed, &mut redraw);
                    entry.sweep(&mut freed, &mut redraw);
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

/// Polls every engine on `window`'s next frame, and on each after it while any player lives, redrawing the
/// views due a newer frame: new frames are picked up at the display's rate, with no timer of their own.
fn watch(window: &Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let players = cx.default_global::<Players>();
    if !players.watched.contains(&id) {
        players.watched.push(id);
        window.on_next_frame(on_frame);
    }
}

fn on_frame(window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let players = cx.global_mut::<Players>();
    players.watched.retain(|&w| w != id);
    let (mut freed, mut redraw) = (vec![], vec![]);
    for ((path, _), entry) in &mut players.map {
        entry.poll(path, &mut freed, &mut redraw);
    }
    if players.map.values().any(|e| e.player.is_some()) {
        watch(window, cx);
    }
    for image in freed {
        cx.drop_image(image, None);
    }
    for view in redraw {
        cx.notify(view);
    }
}

fn log_error(path: &Path, e: &anyhow::Error) {
    log::error!("can't play video {}: {e:#}", path.display());
}

type ViewId = (WindowId, EntityId);

#[derive(Default)]
struct Players {
    /// By canonical path and take (0 = backgrounds).
    map: HashMap<(PathBuf, u64), Entry>,
    /// The player `set_sound` let make a sound.
    sound: Option<(PathBuf, u64)>,
    ticking: bool,
    /// The windows whose next frame polls the engines (`watch`).
    watched: Vec<WindowId>,
    /// `set_clip`'s, by the path it was given: the media bin's, as its slides name it.
    clips: HashMap<PathBuf, Clip>,
    /// Each path asked for, canonical: views ask at the frame rate, and resolving a path reads the disk.
    canonical: HashMap<PathBuf, PathBuf>,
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

struct Entry {
    /// None: the file can't be played (already logged).
    player: Option<Player>,
    drawn: Instant,
    /// The sizes the video is drawn at, each with its newest copy.
    targets: Vec<Target>,
    viewers: Viewers<ViewId>,
    hold: Hold,
}

impl Default for Entry {
    fn default() -> Self {
        Entry { player: None, drawn: Instant::now(), targets: Vec::new(), viewers: Viewers::default(), hold: Hold::default() }
    }
}

impl Entry {
    /// Plays `path` (the caller's spelling, not the key's: canonical paths on Windows start with \\?\);
    /// a file that can't be opened is logged and stays black. Take 0 is never heard (`set_sound` names a media-bin take).
    fn open(path: &Path, take: u64, repeat: bool, clip: Option<&Clip>) -> Self {
        let player = if take == 0 { Player::open_silent(path, repeat) } else { Player::open_here(path, repeat) };
        let mut player = player.inspect_err(|e| log_error(path, e)).ok();
        // A media take waits on its first frame (for NEXT) until `start`.
        if take != 0
            && let Some(player) = &mut player
        {
            player.pause();
            player.set_clip(clip.copied().unwrap_or_default());
        }
        Entry { player, ..Entry::default() }
    }

    /// The image `view` draws at `bounds` and where: the copy at that size, refreshed when a newer frame
    /// is ready and the copy may refresh. Images it replaces go to `freed`. None while the file loads.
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
                self.targets.push(Target::new(player, copy)?);
                self.targets.len() - 1
            }
        };
        let target = &mut self.targets[ix];
        let now = Instant::now();
        target.drawn = now;
        let every = refresh_every(copy);
        // A new copy's first frame comes at once; after that, small copies wait their turn.
        if player.frames > target.frame && !player.held && (target.image.is_none() || now.duration_since(target.made) >= every) {
            let pixels = target.read(player)?;
            let frame = image::RgbaImage::from_raw(copy.0, copy.1, pixels).context("a frame of the wrong size")?;
            freed.extend(target.image.replace(Arc::new(RenderImage::new([image::Frame::new(frame)]))));
            (target.frame, target.made) = (player.frames, now);
        }
        self.viewers.drew(view, target.frame, now, every);
        Ok(target.image.clone().map(|image| (image, at)))
    }

    /// Polls the engine, then asks for the views due a newer frame to be redrawn.
    fn poll(&mut self, path: &Path, freed: &mut Vec<Arc<RenderImage>>, redraw: &mut Vec<EntityId>) {
        let Some(player) = &mut self.player else { return };
        if let Err(e) = player.poll() {
            log_error(path, &e);
            let (images, views) = self.fail();
            freed.extend(images);
            redraw.extend(views);
            return;
        }
        redraw.extend(self.viewers.due(player.frames, Instant::now()).into_iter().map(|(_, view)| view));
    }

    /// The ticker's part: redraws the views of a video nobody drew for `KEEP_ALIVE` and lets go of copies
    /// nobody drew for `IDLE`.
    fn sweep(&mut self, freed: &mut Vec<Arc<RenderImage>>, redraw: &mut Vec<EntityId>) {
        if self.player.is_none() {
            return;
        }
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

    /// Gives up on the file: no player, no copies; the views that drew it redraw black.
    fn fail(&mut self) -> (Vec<Arc<RenderImage>>, Vec<EntityId>) {
        self.player = None;
        let images = self.targets.drain(..).filter_map(|t| t.image).collect();
        (images, self.viewers.take().into_iter().map(|(_, view)| view).collect())
    }
}

/// One size a video is drawn at: the GPU texture the engine scales its frame into, the CPU-readable
/// copy of it, and the image made from that.
pub(crate) struct Target {
    size: (u32, u32),
    gpu: ID3D11Texture2D,
    cpu: ID3D11Texture2D,
    image: Option<Arc<RenderImage>>,
    /// The player's frame the image shows (0: none yet).
    frame: u64,
    made: Instant,
    drawn: Instant,
}

impl Target {
    pub(crate) fn new(player: &Player, size: (u32, u32)) -> Result<Self> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: 1,
            ArraySize: 1,
            // GPUI's image atlas is BGRA too: the bytes go in as they come out.
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            // TransferVideoFrame draws into a render target.
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let cpu_read = D3D11_CPU_ACCESS_READ.0 as u32;
        let readable = D3D11_TEXTURE2D_DESC { Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: cpu_read, ..desc };
        let (mut gpu, mut cpu) = (None, None);
        // SAFETY: valid descriptions, on the device the engine uses.
        unsafe {
            player.device.CreateTexture2D(&desc, None, Some(&mut gpu)).context("no texture for a video frame")?;
            player.device.CreateTexture2D(&readable, None, Some(&mut cpu)).context("no texture for a video frame")?;
        }
        let (gpu, cpu) = (gpu.context("no texture for a video frame")?, cpu.context("no texture for a video frame")?);
        Ok(Target { size, gpu, cpu, image: None, frame: 0, made: Instant::now(), drawn: Instant::now() })
    }

    /// The engine's current frame at this size, BGRA, rows packed.
    pub(crate) fn read(&self, player: &Player) -> Result<Vec<u8>> {
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        let rect = RECT { left: 0, top: 0, right: self.size.0 as i32, bottom: self.size.1 as i32 };
        // Opaque black, should the engine letterbox a video whose pixels aren't square.
        let border = MFARGB { rgbBlue: 0, rgbGreen: 0, rgbRed: 0, rgbAlpha: 255 };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: both textures were made on the engine's device at this size; the mapping is read
        // within its row pitch and unmapped before returning.
        unsafe {
            player.engine.TransferVideoFrame(&self.gpu, None, &rect, Some(&border)).context("can't copy the frame")?;
            player.context.CopyResource(&self.cpu, &self.gpu);
            // Waits for the GPU to finish the copy: a millisecond or two at 1080p.
            player.context.Map(&self.cpu, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).context("can't read the frame")?;
            let (pitch, row) = (mapped.RowPitch as usize, width * 4);
            let pixels = (!mapped.pData.is_null() && pitch >= row).then(|| {
                let bytes = std::slice::from_raw_parts(mapped.pData.cast::<u8>(), pitch * (height - 1) + row);
                pack_rows(bytes, pitch, row, height)
            });
            player.context.Unmap(&self.cpu, 0);
            pixels.context("the frame's texture mapped oddly")
        }
    }
}

/// A media engine playing one file, muted until told otherwise. Looping, the engine starts over at
/// the end itself; played once, it holds its last frame at the end. `position`, `duration` and `seek` count from the
/// start of the part its `Clip` names.
pub(crate) struct Player {
    engine: IMFMediaEngine,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    /// Plays again from the start at the end.
    pub(crate) repeat: bool,
    /// What the engine was last told to do at the end.
    looping: bool,
    muted: bool,
    paused: bool,
    clip: Clip,
    /// The part of the file it plays (`Clip`), if not all of it, once loaded.
    part: Option<Part>,
    /// The engine isn't at a frame of its part yet, or any more: what it has now may not be seen or heard.
    pub(crate) held: bool,
    /// How long what it plays is, in seconds, once loaded.
    length: Option<f64>,
    /// Played once to its end: it holds there until `play`.
    ended: bool,
    /// New frames the engine has reported so far.
    pub(crate) frames: u64,
}

/// Where a part of a file starts and ends, in seconds on the engine's clock. That isn't the file's: Media Foundation
/// ignores an MP4's edit list, which takes out the B-frame delay (2 frames with x264's defaults).
#[derive(Clone, Copy)]
struct Part {
    from: f64,
    /// Infinite: the file's end.
    to: f64,
    /// The time of the file's first frame, once it is in. Until then `from` and `to` are the file's own times.
    first: Option<f64>,
    /// The time of the newest frame counted.
    last: f64,
}

/// How much later than a frame's time a seek in a part goes, in seconds, so rounding can't land it on the frame before.
const LATER: f64 = 0.001;

impl Player {
    /// Opens `path` and starts it playing, muted. Call it on the main thread: its engine is used there.
    pub(crate) fn open_here(path: &Path, repeat: bool) -> Result<Self> {
        Self::open_with(path, repeat, MF_MEDIA_ENGINE_CREATEFLAGS(0))
    }

    /// `open_here` for a player nobody will hear (take 0): the engine renders no sound and opens no sound device,
    /// whatever `set_muted` says.
    pub(crate) fn open_silent(path: &Path, repeat: bool) -> Result<Self> {
        Self::open_with(path, repeat, MF_MEDIA_ENGINE_FORCEMUTE)
    }

    fn open_with(path: &Path, repeat: bool, flags: MF_MEDIA_ENGINE_CREATEFLAGS) -> Result<Self> {
        let gpu = gpu()?;
        let url = BSTR::from_wide(&path.as_os_str().encode_wide().collect::<Vec<_>>());
        // SAFETY: plain Media Foundation call with valid arguments.
        let engine = unsafe { gpu.engine(flags)? };
        // Made first, so an engine that fails below is shut down by `drop`.
        let player = Player {
            engine,
            device: gpu.device,
            context: gpu.context,
            repeat,
            looping: repeat,
            muted: true,
            paused: false,
            clip: Clip::default(),
            part: None,
            held: false,
            length: None,
            ended: false,
            frames: 0,
        };
        // SAFETY: plain Media Foundation calls with valid arguments, on the thread that made the engine.
        unsafe {
            // Muted before anything loads, so nothing is heard.
            player.engine.SetMuted(true)?;
            player.engine.SetLoop(repeat)?;
            // A plain file path: the engine's source resolver takes it as a file: URL. Loads in the background.
            player.engine.SetSource(&url)?;
            player.engine.Play()?;
        }
        Ok(player)
    }

    /// Counts a new frame if the engine has one, and notices loading, the end and failure. Errors if the
    /// file can't be played.
    pub(crate) fn poll(&mut self) -> Result<()> {
        // SAFETY: plain Media Foundation calls, on the thread that made the engine.
        unsafe {
            // Ok means there is an error to report.
            if let Ok(error) = self.engine.GetError() {
                bail!(describe(&error));
            }
            if self.length.is_none() && self.engine.GetReadyState() >= MF_MEDIA_ENGINE_READY_HAVE_METADATA.0 as u16 {
                let length = self.engine.GetDuration();
                ensure!(length.is_finite() && length > 0.0, "the file has no duration");
                let (from, to) = self.clip.span(length);
                self.length = Some(to - from);
                if from > 0.0 || to < length {
                    let to = if to < length { to } else { f64::INFINITY };
                    self.part = Some(Part { from, to, first: None, last: 0.0 });
                } else if std::mem::take(&mut self.held) && !self.paused {
                    self.engine.Play()?;
                }
                // Opened paused (a cued media video): a seek makes sure the engine reports its first frame
                // (on Windows 11 it did without one too).
                if (self.paused || self.held) && self.frames == 0 {
                    self.engine.SetCurrentTime(0.0)?;
                }
            }
            // The engine can only loop a whole file: `poll_part` takes a part back to its start.
            let looping = self.repeat && self.part.is_none() && !self.held;
            if looping != self.looping {
                self.engine.SetLoop(looping)?;
                self.looping = looping;
            }
            if let Some(part) = self.part {
                return self.poll_part(part);
            }
            // Still loading, with a part to go to.
            if self.held {
                return Ok(());
            }
            // Mid-seek the engine may still report the end it is leaving.
            if !self.repeat && !self.ended && self.engine.IsEnded().as_bool() && !self.engine.IsSeeking().as_bool() {
                self.ended = true;
            }
        }
        if self.new_frame().is_some() {
            self.frames += 1;
        }
        Ok(())
    }

    /// The time, in seconds, of the frame the engine has ready since the last call; None: no new one.
    fn new_frame(&self) -> Option<f64> {
        // S_OK: a new frame is ready; S_FALSE: none (also for audio). The generated wrapper turns both
        // into Ok, so the vtable is called directly.
        let mut pts = 0i64;
        // SAFETY: plain Media Foundation call, on the thread that made the engine; `pts` is live.
        let tick = unsafe { (Interface::vtable(&self.engine).OnVideoStreamTick)(Interface::as_raw(&self.engine), &mut pts) };
        (tick == S_OK).then_some(pts as f64 / 1e7)
    }

    /// The rest of `poll` for a part of the file, which the engine knows nothing of. Once the file's first frame tells
    /// its clock, it is sent to the start, and played from there when it has arrived. A frame after the end isn't
    /// counted: looping, the engine goes back to the start, a short gap; played once, to the last frame, and stops.
    fn poll_part(&mut self, mut part: Part) -> Result<()> {
        // SAFETY: plain Media Foundation calls, on the thread that made the engine.
        unsafe {
            // Asked while it seeks too: paused, the engine arrives only once it is asked for the frame it was sent to.
            let new = self.new_frame();
            if part.first.is_none() {
                let Some(first) = new else { return Ok(()) };
                let starts = part.from > 0.0;
                part = Part { from: part.from + first, to: part.to + first, first: new, ..part };
                self.part = Some(part);
                if starts {
                    return Ok(self.go(part.from)?);
                }
            }
            // Sent somewhere, the engine may hand over a frame of where it was first.
            if let Some(at) = new.filter(|at| (part.from..part.to).contains(at)) {
                self.part = Some(Part { last: at, ..part });
                self.frames += 1;
                if std::mem::take(&mut self.held) && !self.paused && !self.ended {
                    self.engine.Play()?;
                }
            }
            if self.held {
                return Ok(());
            }
            let past = new.is_some_and(|at| at >= part.to);
            // Mid-seek the engine may still report the end it is leaving.
            let file_ended = self.engine.IsEnded().as_bool() && !self.engine.IsSeeking().as_bool();
            if !self.ended && (past || self.engine.GetCurrentTime() >= part.to || file_ended) {
                if self.repeat {
                    self.go(part.from)?;
                    if !self.paused {
                        self.engine.Play()?;
                    }
                    return Ok(());
                }
                self.ended = true;
                self.engine.Pause()?;
            }
            // The frame it has now is one from after the end: a copy made later must not show it.
            if self.ended && past {
                self.go(part.last)?;
            }
        }
        Ok(())
    }

    /// Sends the engine to the frame at `at` on its clock; until it is there, `held`.
    fn go(&mut self, at: f64) -> windows::core::Result<()> {
        self.held = true;
        // SAFETY: plain Media Foundation call, on the thread that made the engine.
        unsafe { self.engine.SetCurrentTime(at + LATER) }
    }

    pub(crate) fn set_muted(&mut self, muted: bool) {
        if muted != self.muted {
            self.muted = muted;
            // SAFETY: plain Media Foundation call, on the thread that made the engine.
            check("SetMuted", unsafe { self.engine.SetMuted(muted) });
        }
    }

    /// 0 (silent) to 1 (the file's own level).
    pub(crate) fn set_volume(&self, volume: f32) {
        // SAFETY: plain Media Foundation call, on the thread that made the engine.
        check("SetVolume", unsafe { self.engine.SetVolume(f64::from(volume.clamp(0.0, 1.0))) });
    }

    /// How a player just opened, and paused, plays. Its start and end count if the file hasn't loaded yet.
    pub(crate) fn set_clip(&mut self, clip: Clip) {
        self.clip = clip;
        self.held = self.length.is_none() && (clip.start_ms > 0 || clip.end_ms > 0);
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
        // SAFETY: plain Media Foundation call, on the thread that made the engine.
        check("Pause", unsafe { self.engine.Pause() });
    }

    /// Plays on; at the end of a file played once, from the start again.
    pub(crate) fn play(&mut self) {
        self.paused = false;
        // SAFETY: plain Media Foundation calls, on the thread that made the engine.
        unsafe {
            if std::mem::take(&mut self.ended) {
                let sought = match self.part {
                    Some(part) => self.go(part.from),
                    None => self.engine.SetCurrentTime(0.0),
                };
                check("SetCurrentTime", sought);
            }
            // Held, `poll` plays it once it is where it starts.
            if !self.held {
                check("Play", self.engine.Play());
            }
        }
    }

    /// Seconds into what it plays; its length once it has played to the end. On a whole file's first frame that is the
    /// frame's raw time, not always 0 (`Part`).
    pub(crate) fn position(&self) -> f64 {
        match self.length {
            Some(length) if self.ended => length,
            Some(length) if let Some(part) = self.part => {
                // SAFETY: plain Media Foundation call, on the thread that made the engine.
                (unsafe { self.engine.GetCurrentTime() } - part.from).clamp(0.0, length)
            }
            // SAFETY: plain Media Foundation call, on the thread that made the engine.
            _ => unsafe { self.engine.GetCurrentTime() }.max(0.0),
        }
    }

    /// How long what it plays is, in seconds, once loaded.
    pub(crate) fn duration(&self) -> Option<f64> {
        self.length
    }

    /// Jumps to `to` seconds into what it plays: exactly, not to the nearest key frame (the engine's normal
    /// seek mode; `SetCurrentTimeEx` with the approximate mode would be the fast one). Not while `held`.
    pub(crate) fn seek(&self, to: f64) {
        let Some(length) = self.length.filter(|_| !self.held) else { return };
        let from = self.part.map_or(0.0, |part| part.from + LATER);
        // SAFETY: plain Media Foundation call, on the thread that made the engine.
        check("SetCurrentTime", unsafe { self.engine.SetCurrentTime(from + to.clamp(0.0, length)) });
    }

    /// The video's size in pixels once the file has loaded; None until then. Errors if the file has no
    /// video this system can decode.
    pub(crate) fn video_size(&self) -> Result<Option<(u32, u32)>> {
        if self.length.is_none() {
            return Ok(None);
        }
        let (mut width, mut height) = (0u32, 0u32);
        // SAFETY: plain Media Foundation calls, on the thread that made the engine; both pointers are live.
        unsafe {
            let no_video = "no video this system can decode: convert it to an MP4 with H.264 video";
            ensure!(self.engine.HasVideo().as_bool(), no_video);
            self.engine.GetNativeVideoSize(Some(&mut width), Some(&mut height))?;
        }
        Ok((width > 0 && height > 0).then_some((width, height)))
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // SAFETY: plain Media Foundation call, on the thread that made the engine; it is not used after.
        check("Shutdown", unsafe { self.engine.Shutdown() });
    }
}

/// Logs a failed engine call that has no caller to report to.
fn check(call: &str, result: windows::core::Result<()>) {
    if let Err(e) = result {
        log::error!("video: {call} failed: {e}");
    }
}

/// The engine's error as a log line, saying what to do where that is known.
fn describe(error: &IMFMediaError) -> String {
    // SAFETY: plain Media Foundation calls. The extended code is the call's own HRESULT.
    let (code, hr) = unsafe { (error.GetErrorCode(), error.GetExtendedErrorCode().err().map_or(S_OK, |e| e.code())) };
    let what = match MF_MEDIA_ENGINE_ERR(i32::from(code)) {
        _ if hr == ERROR_FILE_NOT_FOUND.to_hresult() || hr == ERROR_PATH_NOT_FOUND.to_hresult() => "the file is missing",
        MF_MEDIA_ENGINE_ERR_SRC_NOT_SUPPORTED | MF_MEDIA_ENGINE_ERR_DECODE => {
            "this system has no decoder for it: convert it to an MP4 with H.264 video and AAC audio"
        }
        MF_MEDIA_ENGINE_ERR_NETWORK => "it can't be read",
        MF_MEDIA_ENGINE_ERR_ENCRYPTED => "it is copy-protected",
        MF_MEDIA_ENGINE_ERR_ABORTED => "loading it stopped",
        _ => "Media Foundation failed",
    };
    format!("{what} (media engine error {code}, {})", windows::core::Error::from_hresult(hr))
}

/// The Media Foundation functions used, from mfplat.dll and mfreadwrite.dll loaded at run time (see the top), with
/// the signatures the Windows SDK's mfapi.h and mfreadwrite.h declare.
pub(crate) struct Mf {
    create_attributes: CreateAttributes,
    create_dxgi_device_manager: CreateDxgiDeviceManager,
    create_source_resolver: CreateSourceResolver,
    create_media_type: CreateMediaType,
    create_source_reader: CreateSourceReader,
}

type Proc = unsafe extern "system" fn() -> isize;
type Startup = unsafe extern "system" fn(u32, u32) -> HRESULT;
type CreateAttributes = unsafe extern "system" fn(*mut *mut c_void, u32) -> HRESULT;
type CreateDxgiDeviceManager = unsafe extern "system" fn(*mut u32, *mut *mut c_void) -> HRESULT;
type CreateSourceResolver = unsafe extern "system" fn(*mut *mut c_void) -> HRESULT;
type CreateMediaType = unsafe extern "system" fn(*mut *mut c_void) -> HRESULT;
type CreateSourceReader = unsafe extern "system" fn(PCWSTR, *mut c_void, *mut *mut c_void) -> HRESULT;

/// Media Foundation, loaded and started once for the whole process (and never shut down). Errors
/// when this Windows has none.
pub(crate) fn mf() -> Result<&'static Mf> {
    static MF: OnceLock<Result<Mf, String>> = OnceLock::new();
    MF.get_or_init(|| Mf::load().map_err(|e| format!("{e:#}"))).as_ref().map_err(|e| anyhow!("{e}"))
}

impl Mf {
    fn load() -> Result<Self> {
        // SAFETY: both DLLs are loaded from System32 and never unloaded, so the function pointers stay
        // valid; each is cast to the signature its Windows SDK header declares.
        unsafe {
            let missing = "Media Foundation is missing: on Windows N editions, install the Media Feature Pack";
            let dll = LoadLibraryExW(w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).context(missing)?;
            let readwrite = LoadLibraryExW(w!("mfreadwrite.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).context(missing)?;
            let startup = std::mem::transmute::<Proc, Startup>(find(dll, c"MFStartup")?);
            // LITE: no sockets; the engine only ever reads local files.
            startup(MF_VERSION, MFSTARTUP_LITE).ok().context("Media Foundation didn't start")?;
            Ok(Mf {
                create_attributes: std::mem::transmute::<Proc, CreateAttributes>(find(dll, c"MFCreateAttributes")?),
                create_dxgi_device_manager: std::mem::transmute::<Proc, CreateDxgiDeviceManager>(find(
                    dll,
                    c"MFCreateDXGIDeviceManager",
                )?),
                create_source_resolver: std::mem::transmute::<Proc, CreateSourceResolver>(find(dll, c"MFCreateSourceResolver")?),
                create_media_type: std::mem::transmute::<Proc, CreateMediaType>(find(dll, c"MFCreateMediaType")?),
                create_source_reader: std::mem::transmute::<Proc, CreateSourceReader>(find(
                    readwrite,
                    c"MFCreateSourceReaderFromURL",
                )?),
            })
        }
    }
}

/// A function exported by `dll`.
unsafe fn find(dll: HMODULE, name: &CStr) -> Result<Proc> {
    // SAFETY: `name` is NUL-terminated and `dll` is loaded.
    unsafe { GetProcAddress(dll, PCSTR(name.as_ptr().cast())) }.with_context(|| format!("Media Foundation has no {name:?}"))
}

/// The interface a Media Foundation function wrote into `raw`, once its HRESULT says it succeeded.
unsafe fn take<T: Interface>(hr: HRESULT, raw: *mut c_void) -> Result<T> {
    hr.ok()?;
    ensure!(!raw.is_null(), "Media Foundation returned nothing");
    // SAFETY: a non-null interface pointer the function handed over, with its reference.
    Ok(unsafe { T::from_raw(raw) })
}

thread_local! {
    /// The main thread's engine factory and the Direct3D device every engine decodes on. Never dropped:
    /// a thread-local's destructor runs while the process exits, and releasing Direct3D there ends the
    /// process with exit code 2170 instead of the app's own.
    static GPU: RefCell<Option<ManuallyDrop<Gpu>>> = const { RefCell::new(None) };
}

/// The engine factory and the Direct3D 11 device engines share; made again after the device is lost.
pub(crate) fn gpu() -> Result<Gpu> {
    GPU.with_borrow_mut(|gpu| {
        // SAFETY: plain Direct3D call; Ok means the device still works.
        if let Some(gpu) = gpu.as_ref().filter(|g| unsafe { g.device.GetDeviceRemovedReason() }.is_ok()) {
            return Ok(Gpu::clone(gpu));
        }
        let made = Gpu::new()?;
        // The lost device's is released here, while the process is still running.
        drop(gpu.replace(ManuallyDrop::new(made.clone())).map(ManuallyDrop::into_inner));
        Ok(made)
    })
}

#[derive(Clone)]
pub(crate) struct Gpu {
    factory: IMFMediaEngineClassFactory,
    manager: IMFDXGIDeviceManager,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
}

impl Gpu {
    fn new() -> Result<Self> {
        let mf = mf()?;
        let (device, context) = device()?;
        let (mut token, mut raw) = (0u32, null_mut());
        // SAFETY: plain Direct3D and Media Foundation calls with valid arguments, on a thread where COM is
        // initialized (GPUI's main thread).
        unsafe {
            // Media Foundation's threads use the device too.
            _ = device.cast::<ID3D10Multithread>()?.SetMultithreadProtected(true);
            let manager: IMFDXGIDeviceManager = take((mf.create_dxgi_device_manager)(&mut token, &mut raw), raw)?;
            manager.ResetDevice(&device, token)?;
            let factory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)
                .context("no media engine on this system")?;
            Ok(Gpu { factory, manager, device, context })
        }
    }

    /// A new engine in frame-server mode: frames are copied out with `TransferVideoFrame`, not shown in a
    /// window of its own.
    unsafe fn engine(&self, flags: MF_MEDIA_ENGINE_CREATEFLAGS) -> Result<IMFMediaEngine> {
        let mut raw = null_mut();
        // SAFETY: plain Media Foundation calls with valid arguments.
        unsafe {
            let attributes: IMFAttributes = take((mf()?.create_attributes)(&mut raw, 3), raw)?;
            let notify: IMFMediaEngineNotify = Notify.into();
            attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
            attributes.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &self.manager)?;
            attributes.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
            Ok(self.factory.CreateInstance(flags.0 as u32, &attributes)?)
        }
    }
}

/// A Direct3D 11 device that can decode and process video: the GPU's, else Windows' software one
/// (WARP), as in a VM without a video driver.
fn device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let flags = D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    let mut errors = vec![];
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let (mut device, mut context) = (None, None);
        let (out, version) = ((Some(&mut device as *mut _), Some(&mut context as *mut _)), D3D11_SDK_VERSION);
        // SAFETY: valid arguments; the out-pointers are live.
        let made = unsafe { D3D11CreateDevice(None, driver, HMODULE::default(), flags, None, version, out.0, None, out.1) };
        match (made, device, context) {
            (Ok(()), Some(device), Some(context)) => return Ok((device, context)),
            (Err(e), ..) => errors.push(e.to_string()),
            _ => errors.push("no device".into()),
        }
    }
    bail!("no Direct3D 11 device with video support ({})", errors.join("; "))
}

/// The engine's required callback. Its events come on Media Foundation's threads; the main thread
/// reads the same state from the engine when it polls, so this ignores them.
#[implement(IMFMediaEngineNotify)]
struct Notify;

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, _event: u32, _param1: usize, _param2: u32) -> windows::core::Result<()> {
        Ok(())
    }
}

/// COM on a background thread for as long as this lives; `length_ms` runs on GPUI's thread pool.
struct Com(bool);

impl Com {
    fn multithreaded() -> Self {
        // SAFETY: balanced by CoUninitialize on drop when it succeeds. S_FALSE (already initialized here)
        // counts too; RPC_E_CHANGED_MODE (a single-threaded apartment already) leaves COM usable as is.
        Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the CoInitializeEx above, on the same thread.
            unsafe { CoUninitialize() };
        }
    }
}

