//! Threads: every call into Media Foundation and Direct3D below runs on GPUI's main thread, a COM single-threaded
//! apartment (GPUI calls `OleInitialize` before any window opens). Media Foundation decodes, plays the sound and
//! keeps it in sync on its own worker threads, sharing the Direct3D device through a DXGI device manager, which is
//! why the device is multithread-protected. The engine's one callback, `EventNotify`, arrives on one of those threads
//! and does nothing: the main thread asks the engine for its state when it polls. `length_ms` and `poster` run on a
//! background thread in a COM multithreaded apartment of their own and touch nothing else here.
//!
//! GPUI has no `surface` element on Windows. An output's video goes straight to the screen (`goes_under`): the engine
//! draws each frame into a swap chain on the window itself. Any other view copies the frame at its drawn size into a
//! `RenderImage`, and the image it replaces is dropped from every window's atlas at once.
//!
//! Media Foundation's DLLs are loaded at run time: Windows N editions without the Media Feature Pack have none, and a
//! static import would stop the whole app from starting. No `crate::` paths: `tests/video.rs` and
//! `examples/video_demo.rs` include this file with `#[path]`.
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use gpui_kit::*;
use raw_window_handle::RawWindowHandle;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, hash_map};
use std::ffi::{CStr, c_void};
use std::mem::ManuallyDrop;
use std::os::windows::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, HMODULE, HWND, RECT, S_OK};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_QUERY_DESC, D3D11_QUERY_EVENT, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Query,
    ID3D11Texture2D,
};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    DXGI_MWA_NO_ALT_ENTER, DXGI_MWA_NO_WINDOW_CHANGES, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2,
    IDXGISwapChain1,
};
use windows::Win32::Media::MediaFoundation::{
    CLSID_MFMediaEngineClassFactory, IMFAttributes, IMFDXGIDeviceManager, IMFMediaEngine, IMFMediaEngineClassFactory,
    IMFMediaEngineEx, IMFMediaEngineNotify, IMFMediaEngineNotify_Impl, IMFMediaError, IMFMediaSource, IMFMediaType,
    IMFSourceReader, IMFSourceResolver, MF_MEDIA_ENGINE_CALLBACK, MF_MEDIA_ENGINE_CREATEFLAGS, MF_MEDIA_ENGINE_DXGI_MANAGER,
    MF_MEDIA_ENGINE_ERR, MF_MEDIA_ENGINE_FORCEMUTE, MF_MEDIA_ENGINE_ERR_ABORTED, MF_MEDIA_ENGINE_ERR_DECODE,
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
pub use frame::{Clip, Progress};
use frame::{Closed, ClosedPlayers, Failed, Hold, Viewers, copy_size, pack_rows, refresh_every};

/// Also copies at a size nobody drew.
const IDLE: Duration = Duration::from_secs(3);
/// Sizes a player keeps copies at; drawing at a new one past this drops the one drawn longest ago.
const MAX_TARGETS: usize = 6;
/// For the views of a paused, ended or kept player, which no new frame redraws: without it the idle check would drop
/// the player and the next draw start it over.
const KEEP_ALIVE: Duration = Duration::from_secs(1);
/// How long a draw waits for the GPU to have a video's first picture on the window: a few milliseconds, as a rule. Past
/// this the draw shows black there.
const LANDS: Duration = Duration::from_millis(100);
/// How many draws a video stays covered before another takes its place: what GPUI paints can reach the desktop that late.
const COVERED: u8 = 3;

/// An output says in every draw whether a video fills its window, the lowest thing it draws there. True: the video goes
/// on a swap chain of the window itself, which Windows shows under GPUI's content ("the contents drawn directly to the
/// window handle", `CreateTargetForHwnd`), so nothing may be painted under it. `video_plane` leaves the window open where
/// the picture is there and paints black where it isn't, so what is behind the window never shows.
///
/// GPUI's content is see-through where nothing is painted only in a transparent window, and there GPUI smooths words in
/// grey: ClearType's are wrong over a hole. So an output is one from its first draw on, video or not: words GPUI keeps
/// from an earlier draw would else stay as they were smoothed for the other kind.
///
/// `video`: how much of it is to be seen in this draw, from 0 where something covers it to 1.
pub fn goes_under(video: Option<f32>, window: &mut Window, cx: &mut App) -> bool {
    if cx.default_global::<Players>().closed.is_none() {
        // Before the window is destroyed: nothing is presented to one that is gone.
        let closed = cx.on_window_closed(|cx, id| drop(cx.global_mut::<Players>().unders.remove(&id)));
        cx.global_mut::<Players>().closed = Some(closed);
    }
    let players = cx.global_mut::<Players>();
    let under = players.unders.entry(window.window_handle().window_id()).or_default();
    if under.view.replace(window.current_view()).is_none() {
        window.set_background_appearance(WindowBackgroundAppearance::Transparent);
    }
    under.draw(video, Instant::now())
}

/// Under the window's content where `goes_under` has just said so; else, as in LIVE and NEXT, a copy.
pub fn video_plane(
    path: &Path,
    take: u64,
    repeat: bool,
    fit: ObjectFit,
    every: Duration,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id = window.window_handle().window_id();
    if !cx.default_global::<Players>().unders.get(&id).is_some_and(|under| under.asked.is_some()) {
        return media_video(path, take, repeat, fit, every, window, cx);
    }
    let path = path.to_path_buf();
    canvas(
        move |bounds, window, cx| {
            let put = put_under(&path, take, repeat, &fit, true, window, cx);
            let copied = || current_frame(&path, take, repeat, bounds, fit, window, cx);
            (put == Put::Shown, (put == Put::Copied).then(copied).flatten())
        },
        |bounds, (open, copy), window, _| {
            if !open {
                window.paint_quad(fill(bounds, black()));
            }
            paint_copy(bounds, copy, window);
        },
    )
    .size_full()
    .into_any_element()
}

/// Whether its first picture can be shown at once, or it failed. An output that shows no video now has it put under
/// its content here, unseen; the view is redrawn until it is there.
pub fn ready(path: &Path, take: u64, repeat: bool, fit: ObjectFit, window: &mut Window, cx: &mut App) -> bool {
    put_under(path, take, repeat, &fit, false, window, cx) != Put::Coming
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
        |bounds, frame, window, _| paint_copy(bounds, frame, window),
    );
    div().size_full().overflow_hidden().bg(black()).child(picture.size_full()).into_any_element()
}

fn paint_copy(bounds: Bounds<Pixels>, copy: Option<(Arc<RenderImage>, Bounds<Pixels>)>, window: &mut Window) {
    if let Some((image, at)) = copy
        && let Err(e) = window.paint_image(bounds, at, Corners::default(), image, 0, false)
    {
        log::error!("can't draw a video frame: {e:#}");
    }
}

/// Turned as the file says (the engine turns a playing video by itself). Read by a source reader of its own, on the
/// CPU: no engine, no Direct3D, no sound. Blocks while it decodes: run it off the main thread.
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

/// For a view that draws nothing of it now (Black covers it): its player plays on, so it is where it should be when
/// drawn again; a silent looping background (take 0) no view drew for `HOLD` pauses instead, and plays on from there
/// when one does.
pub fn keep(path: &Path, take: u64, repeat: bool, window: &mut Window, cx: &mut App) {
    let view = (window.window_handle().window_id(), window.current_view());
    let players = cx.default_global::<Players>();
    let key = players.key(path, take);
    let loud = players.sound.as_ref() == Some(&key);
    let entry = entry(&mut players.map, &players.clips, &mut players.closed_showings, path, key, repeat);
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
    let entry = entry(&mut players.map, &players.clips, &mut players.closed_showings, path, key, repeat);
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
    let Some(entry) = players.map.get(&key) else { return players.closed_showings.get(&key).map(|closed| closed.progress(Instant::now())) };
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
    } else if let Some(showing) = players.closed_showings.get_mut(&key) {
        closed(showing);
    }
}

/// 0 when the file doesn't say. Errors when Media Foundation is missing or can't read the file. Blocks while it reads
/// the file: run it off the main thread.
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
    let entry = entry(&mut players.map, &players.clips, &mut players.closed_showings, path, key, repeat);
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
    let start = (entry.player.is_some() || entry.broken.is_some()) && !std::mem::replace(&mut players.ticking, true);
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

#[derive(Clone, Copy, PartialEq)]
enum Put {
    /// On the window's swap chain.
    Shown,
    /// Ready, but this view has no swap chain, or it just failed.
    Copied,
    Coming,
    /// It can't be played.
    Never,
}

/// `draw`: the view shows it now, rather than asking whether it could.
fn put_under(path: &Path, take: u64, repeat: bool, fit: &ObjectFit, draw: bool, window: &mut Window, cx: &mut App) -> Put {
    let view = (window.window_handle().window_id(), window.current_view());
    let (size, scale) = (window.viewport_size(), window.scale_factor());
    let client = (f32::from(size.width) * scale, f32::from(size.height) * scale);
    let players = cx.default_global::<Players>();
    let key = players.key(path, take);
    let loud = players.sound.as_ref() == Some(&key);
    let entry = entry(&mut players.map, &players.clips, &mut players.closed_showings, path, key.clone(), repeat);
    let now = Instant::now();
    if draw
        && entry.hold.drawn(now)
        && let Some(player) = &mut entry.player
    {
        player.play();
    }
    // Only the output's own view puts a video there before it shows: not its text, which asks for the one cued next.
    let free = |under: &Under| under.asked.is_none() && !under.failed && under.view == Some(view.1);
    let under = players.unders.get_mut(&view.0).filter(|under| if draw { under.asked.is_some() } else { free(under) });
    let (mut freed, mut redraw, playable) = (vec![], vec![], entry.player.is_some());
    let put = match entry.picture(repeat, loud) {
        Err(e) => {
            (freed, redraw) = entry.fail(path, &e);
            Put::Never
        }
        Ok(None) => if playable { Put::Coming } else { Put::Never },
        Ok(Some((player, shape))) => match under {
            None if player.held => Put::Coming,
            None => Put::Copied,
            Some(under) => match under.put(player, Picture::new(key, shape, client, matches!(fit, ObjectFit::Cover)), window) {
                Ok(true) => Put::Shown,
                Ok(false) => Put::Coming,
                Err(e) => {
                    under.fail(&e, &mut players.logged);
                    Put::Copied
                }
            },
        },
    };
    match (put, &entry.player) {
        (Put::Shown | Put::Copied, _) => entry.viewers.keep(view, now),
        // Redrawn at its next picture, or in the next frame if it has one that may be seen.
        (Put::Coming, Some(player)) => {
            entry.viewers.drew(view, if player.held { player.frames } else { 0 }, now, Duration::ZERO)
        }
        _ => {}
    }
    let start = (entry.player.is_some() || entry.broken.is_some()) && !std::mem::replace(&mut players.ticking, true);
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
    put
}

fn hwnd(window: &Window) -> Result<HWND> {
    // Not imported: GPUI's window has a `window_handle` of its own.
    let handle = raw_window_handle::HasWindowHandle::window_handle(window).map_err(|e| anyhow!("no window: {e}"))?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else { bail!("no window handle") };
    Ok(HWND(handle.hwnd.get() as *mut c_void))
}

/// The video under an output's content.
#[derive(Default)]
struct Under {
    /// How much of the video the last draw wanted seen, where `goes_under` agreed.
    asked: Option<f32>,
    /// How much of it that draw left to be seen, and the one before.
    open: f32,
    was_open: f32,
    /// In how many draws its video has been covered for the next one.
    covered: u8,
    /// When a view last drew it, or asked for it.
    seen: Option<Instant>,
    /// Copies are drawn instead, until no video is shown for `IDLE`.
    failed: bool,
    /// Kept while the window may be open, so there is always a picture behind it.
    chain: Option<Chain>,
    view: Option<EntityId>,
}

/// Which video, and where it goes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Picture {
    key: (PathBuf, u64),
    /// Of the swap chain: the window's shape, but no bigger than the video needs.
    size: (u32, u32),
    /// Of the whole video, with its bars, of which the middle is shown if this is bigger.
    whole: (u32, u32),
}

impl Picture {
    /// Fills a window of `client` pixels, or with `cover` false fits it: the engine adds the bars.
    pub(crate) fn new(key: (PathBuf, u64), video: (f32, f32), client: (f32, f32), cover: bool) -> Self {
        let (x, y) = (client.0 / video.0, client.1 / video.1);
        let side = |client: f32, scale: f32| (client / scale.max(1.)).round().max(1.) as u32;
        let (fits, fills) = (x.min(y), x.max(y));
        // Bars thinner than a pixel would be a line along the edge.
        if !cover && (client.0 - video.0 * fits).max(client.1 - video.1 * fits) >= 1. {
            let size = (side(client.0, fits), side(client.1, fits));
            return Picture { key, size, whole: size };
        }
        // The engine adds bars unless the size has the video's own shape, to the nearest pixel. The longer side follows
        // from the shorter: the other way round it could be a pixel off.
        let short = (video.0.min(video.1) * fills.min(1.)).round().max(1.);
        let long = |side: f32, other: f32| (short * (side / other).max(1.)).round() as u32;
        let whole = (long(video.0, video.1), long(video.1, video.0));
        // The system stretches it to the window: by less than a pixel, where one is all there would be to cut.
        let part = |client: f32, whole: u32| match side(client, fills) {
            part if part + 1 < whole => part,
            _ => whole,
        };
        Picture { key, size: (part(client.0, whole.0), part(client.1, whole.1)), whole }
    }
}

impl Under {
    fn draw(&mut self, video: Option<f32>, now: Instant) -> bool {
        self.was_open = std::mem::take(&mut self.open);
        if video.is_some() {
            self.seen = Some(now);
        }
        self.asked = video.filter(|_| !self.failed);
        if self.asked.is_none() {
            self.covered = 0;
        }
        self.asked.is_some()
    }

    /// True once the window shows it where nothing is painted over it.
    fn put(&mut self, player: &Player, picture: Picture, window: &Window) -> Result<bool> {
        let other = self.chain.as_ref().is_none_or(|c| c.picture.key != picture.key);
        // Mid-seek the engine has a frame that may not be seen, and what the window has is another video's or an old one.
        if player.held && (other || self.was_open == 0.) {
            return Ok(false);
        }
        // The one before belongs to a lost device. It goes once the window isn't open on it any more.
        if self.chain.as_ref().is_some_and(|c| c.device != player.device) {
            if self.was_open > 0. {
                return Ok(false);
            }
            self.chain = None;
        }
        let chain = match &mut self.chain {
            Some(chain) => chain,
            None => self.chain.insert(Chain::new(player, hwnd(window)?, picture.clone())?),
        };
        self.seen = Some(Instant::now());
        let Some(open) = self.asked else {
            chain.show(player, picture, other)?;
            return chain.landed(Duration::ZERO);
        };
        // The desktop may show what is presented here a picture later than what GPUI paints in this draw, or before it.
        // So a video that is covered gives way only some draws later, or the next one would flash up uncovered, and one
        // that is uncovered must be there first, or the last one would.
        if other && (open < self.was_open || (1..COVERED).contains(&self.covered)) {
            self.covered += 1;
            return Ok(false);
        }
        self.covered = 0;
        let first = open > self.was_open && (other || self.was_open == 0.);
        chain.show(player, picture, first)?;
        if first && !chain.on_desktop(LANDS)? {
            return Ok(false);
        }
        self.open = open;
        Ok(true)
    }

    fn fail(&mut self, e: &anyhow::Error, logged: &mut HashSet<String>) {
        (self.asked, self.failed) = (None, true);
        let e = format!("{e:#}");
        if !logged.contains(&e) {
            log::error!("can't show videos under a window, so they are copied into it: {e}");
            logged.insert(e);
        }
    }

    /// The swap chain can go. Never while the window is open: what is behind it would show.
    fn done(&self, now: Instant) -> bool {
        let used = self.chain.is_some() || self.failed;
        used && self.open == 0. && self.idle(now) >= IDLE
    }

    fn idle(&self, now: Instant) -> Duration {
        self.seen.map_or(IDLE, |seen| now.saturating_duration_since(seen))
    }
}

pub(crate) struct Chain {
    pub(crate) swap: IDXGISwapChain1,
    context: Flushed,
    device: ID3D11Device,
    picture: Picture,
    /// Of its buffers; the system stretches them to the window.
    size: (u32, u32),
    /// The whole video and its size, where only a part of it is shown.
    uncut: Option<((u32, u32), ID3D11Texture2D)>,
    /// The player's, 0 before the first of this picture.
    frame: u64,
    /// Done once the GPU has drawn the last `first` frame.
    first: ID3D11Query,
    landed: bool,
}

/// A window takes a new flip-model swap chain only once the last one is destroyed, which Direct3D puts off until its
/// context is flushed. Dropped after the swap chain is released: a struct's fields go in their order.
struct Flushed(ID3D11DeviceContext);

impl Drop for Flushed {
    fn drop(&mut self) {
        // SAFETY: plain Direct3D calls on the main thread.
        unsafe {
            self.0.ClearState();
            self.0.Flush();
        }
    }
}

impl Chain {
    pub(crate) fn new(player: &Player, hwnd: HWND, picture: Picture) -> Result<Self> {
        let size = picture.size;
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size.0,
            Height: size.1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: 0,
        };
        let event = D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 };
        let mut first = None;
        // SAFETY: plain Direct3D and DXGI calls with valid arguments, on the thread of the window.
        unsafe {
            player.device.CreateQuery(&event, Some(&mut first))?;
            let factory: IDXGIFactory2 = player.device.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
            let swap = factory.CreateSwapChainForHwnd(&player.device, hwnd, &desc, None, None).context("no swap chain")?;
            // DXGI would else watch the window for Alt+Enter and change it.
            factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES)?;
            Ok(Chain {
                swap,
                context: Flushed(player.context.clone()),
                device: player.device.clone(),
                picture,
                size,
                uncut: None,
                frame: 0,
                first: first.context("no query")?,
                landed: false,
            })
        }
    }

    /// The player's newest frame, if it isn't there yet. `first`: what comes after it waits until it has `landed`.
    pub(crate) fn show(&mut self, player: &Player, picture: Picture, first: bool) -> Result<()> {
        if self.picture != picture {
            (self.picture, self.frame) = (picture, 0);
        }
        if self.frame == player.frames || player.held || player.blank || self.frame > 0 && !self.landed(Duration::ZERO)? {
            return Ok(());
        }
        let Picture { size, whole, .. } = self.picture;
        let rect = RECT { left: 0, top: 0, right: whole.0 as i32, bottom: whole.1 as i32 };
        // SAFETY: plain Direct3D and Media Foundation calls on the main thread; no reference to a buffer outlives this
        // block, as ResizeBuffers asks.
        unsafe {
            if self.size != size {
                self.swap.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0))?;
                self.size = size;
            }
            let back: ID3D11Texture2D = self.swap.GetBuffer(0)?;
            let draw = |to: &ID3D11Texture2D| {
                player.engine.TransferVideoFrame(to, None, &rect, Some(&BLACK)).context("can't draw the frame")
            };
            if whole == size {
                self.uncut = None;
                draw(&back)?;
            } else {
                // Not cut by the engine: it does that in whole pixels of the file, which aren't always square, and adds
                // a bar for the difference.
                if self.uncut.as_ref().is_none_or(|(size, _)| *size != whole) {
                    self.uncut = Some((whole, texture(player, whole)?));
                }
                let (_, uncut) = self.uncut.as_ref().context("no texture")?;
                draw(uncut)?;
                let (left, top) = ((whole.0 - size.0) / 2, (whole.1 - size.1) / 2);
                let part = D3D11_BOX { left, top, front: 0, right: left + size.0, bottom: top + size.1, back: 1 };
                player.context.CopySubresourceRegion(&back, 0, 0, 0, 0, uncut, 0, Some(&part));
            }
            self.swap.Present(0, DXGI_PRESENT(0)).ok()?;
            if first {
                player.context.End(&self.first);
                player.context.Flush();
            }
        }
        (self.frame, self.landed) = (player.frames, !first);
        Ok(())
    }

    /// Whether the GPU has drawn its first frame, or does within `wait`.
    pub(crate) fn landed(&mut self, wait: Duration) -> Result<bool> {
        let until = Instant::now() + wait;
        while !self.landed && self.frame > 0 {
            let mut done = 0i32;
            // SAFETY: plain Direct3D call; an event query writes one BOOL, only once it is done.
            unsafe { self.context.0.GetData(&self.first, Some((&raw mut done).cast()), size_of_val(&done) as u32, 0)? };
            self.landed = done != 0;
            if self.landed || Instant::now() >= until {
                break;
            }
            std::thread::sleep(Duration::from_micros(250));
        }
        Ok(self.landed)
    }

    fn on_desktop(&mut self, wait: Duration) -> Result<bool> {
        let landed = self.landed(wait)?;
        if landed {
            // SAFETY: takes nothing. It returns with the desktop's next picture, which has all that was presented and
            // drawn by now; at once where there is none, as with the display asleep.
            unsafe { DwmFlush() }.ok();
        }
        Ok(landed)
    }
}

/// Also polls each engine for a window that isn't drawn, such as a minimized one.
fn tick(cx: &mut App) {
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(KEEP_ALIVE / 2).await;
            let (ticking, closed, broken) = cx.update(|cx| {
                let open: Vec<WindowId> = cx.windows().iter().map(|w| w.window_id()).collect();
                let players = cx.global_mut::<Players>();
                let (mut freed, mut redraw, now) = (vec![], vec![], Instant::now());
                // GPUI drops a frame's callbacks if a message from Windows comes while it works; the next draw asks again.
                players.watched.retain(|w, since| open.contains(w) && now.duration_since(*since) < KEEP_ALIVE / 2);
                for under in players.unders.values_mut() {
                    let done = under.done(now);
                    if done {
                        (under.chain, under.failed) = (None, false);
                    }
                    if under.asked.is_some() && under.idle(now) >= KEEP_ALIVE {
                        redraw.extend(under.view);
                    }
                }
                // Failed entries stay, so each bad file is logged once (`Failed`).
                let idle = |entry: &Entry| entry.player.is_some() && entry.drawn.elapsed() >= IDLE;
                let mut closed = vec![];
                for (key, entry) in players.map.extract_if(|_, entry| idle(entry)) {
                    if let Some(showing) = entry.closed(key.1) {
                        players.closed_showings.insert(key, showing);
                    }
                    closed.push(entry);
                }
                freed.extend(closed.iter_mut().flat_map(|entry| entry.targets.drain(..)).filter_map(|t| t.image));
                for ((path, _), entry) in &mut players.map {
                    entry.poll(path, &mut freed, &mut redraw);
                    entry.sweep(&mut freed, &mut redraw);
                }
                players.show_unders(&mut redraw);
                let broken: Vec<Player> = players.map.values_mut().filter_map(|entry| entry.broken.take()).collect();
                let used = |under: &Under| under.chain.is_some() || under.failed;
                players.ticking = players.map.values().any(|e| e.player.is_some()) || players.unders.values().any(used);
                let ticking = players.ticking;
                for image in freed {
                    cx.drop_image(image, None);
                }
                for view in redraw {
                    cx.notify(view);
                }
                (ticking, closed, broken)
            });
            // Not inside `update`: an engine that shuts down lets Windows' messages in, and GPUI, busy, would drop them and
            // the window's next frame.
            drop((closed, broken));
            if !ticking {
                break;
            }
        }
    })
    .detach();
}

/// New frames are picked up on the window's own frames, at the display's rate, with no timer of their own.
fn watch(window: &Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    if let hash_map::Entry::Vacant(watched) = cx.default_global::<Players>().watched.entry(id) {
        let since = *watched.insert(Instant::now());
        window.on_next_frame(move |window, cx| on_frame(since, window, cx));
    }
}

fn on_frame(since: Instant, window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let players = cx.global_mut::<Players>();
    // Given up by `tick`: a later draw has asked again, or will.
    if players.watched.get(&id) != Some(&since) {
        return;
    }
    players.watched.remove(&id);
    let (mut freed, mut redraw) = (vec![], vec![]);
    for ((path, _), entry) in &mut players.map {
        entry.poll(path, &mut freed, &mut redraw);
    }
    players.show_unders(&mut redraw);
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
    /// 0 = backgrounds.
    map: HashMap<(PathBuf, u64), Entry>,
    sound: Option<(PathBuf, u64)>,
    ticking: bool,
    /// Windows whose next frame calls `on_frame`, and since when.
    watched: HashMap<WindowId, Instant>,
    /// Outputs, but those with a clear window.
    unders: HashMap<WindowId, Under>,
    /// Takes a closed window out of `unders`.
    closed: Option<Subscription>,
    /// Why videos couldn't go under a window, each once.
    logged: HashSet<String>,
    /// `set_clip`'s, by the path it was given: the media bin's, as its slides name it.
    clips: HashMap<PathBuf, Clip>,
    closed_showings: ClosedPlayers,
    /// Each path asked for, canonical: views ask at the frame rate, and resolving a path reads the disk.
    canonical: HashMap<PathBuf, PathBuf>,
}

impl Global for Players {}

impl Players {
    fn show_unders(&mut self, redraw: &mut Vec<EntityId>) {
        for under in self.unders.values_mut().filter(|under| under.asked.is_some()) {
            let Some(chain) = &mut under.chain else { continue };
            let Some(entry) = self.map.get_mut(&chain.picture.key) else { continue };
            let Some(player) = &mut entry.player else { continue };
            // Drawn, though no view draws it: another output that only keeps it mustn't pause it.
            if entry.hold.drawn(Instant::now()) {
                player.play();
            }
            if let Err(e) = chain.show(player, chain.picture.clone(), false) {
                under.fail(&e, &mut self.logged);
                redraw.extend(under.view);
            }
        }
    }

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
    /// The one that failed, for `tick` to drop.
    broken: Option<Player>,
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
            broken: None,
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
    /// The caller's spelling, not the key's: canonical paths on Windows start with \\?\. Take 0 is never heard.
    fn open(path: &Path, take: u64, repeat: bool, clip: Option<&Clip>, failure: Failed, from: Option<Closed>) -> Self {
        let mut entry = Entry { failure, from, ..Entry::default() };
        let player = if take == 0 { Player::open_silent(path, repeat) } else { Player::open_here(path, repeat) };
        match player {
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
                self.targets.push(Target::new(player, copy)?);
                self.targets.len() - 1
            }
        };
        let target = &mut self.targets[ix];
        let now = Instant::now();
        target.drawn = now;
        let every = refresh_every(copy);
        // A new copy's first frame comes at once; after that, small copies wait their turn.
        if player.frames > target.frame && !player.held && !player.blank && (target.image.is_none() || now.duration_since(target.made) >= every) {
            let pixels = target.read(player)?;
            let frame = image::RgbaImage::from_raw(copy.0, copy.1, pixels).context("a frame of the wrong size")?;
            freed.extend(target.image.replace(Arc::new(RenderImage::new([image::Frame::new(frame)]))));
            (target.frame, target.made) = (player.frames, now);
        }
        self.viewers.drew(view, target.frame, now, every);
        // At a new size, where there is none to copy: one of another size.
        let image = target.image.clone().or_else(|| self.targets.iter().filter(|_| player.blank).find_map(|t| t.image.clone()));
        Ok(image.map(|image| (image, at)))
    }

    /// Its player and the shape its video is to be shown in, once it has a picture.
    fn picture(&mut self, repeat: bool, loud: bool) -> Result<Option<(&Player, (f32, f32))>> {
        let Some(player) = &mut self.player else { return Ok(None) };
        player.repeat = repeat;
        player.set_muted(!loud);
        let shape = player.shape()?;
        Ok(shape.filter(|_| player.frames > 0).map(|shape| (&*player, shape)))
    }

    fn poll(&mut self, path: &Path, freed: &mut Vec<Arc<RenderImage>>, redraw: &mut Vec<EntityId>) {
        let Some(player) = &mut self.player else { return };
        if let Err(e) = player.poll() {
            let (images, views) = self.fail(path, &e);
            freed.extend(images);
            redraw.extend(views);
            return;
        }
        redraw.extend(self.viewers.due(player.frames, Instant::now()).into_iter().map(|(_, view)| view));
    }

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

    /// For its next player, as this one is closed; take 0 starts over.
    fn closed(&self, take: u64) -> Option<Closed> {
        let player = self.player.as_ref().filter(|_| take != 0)?;
        let Some(length) = player.duration() else { return self.from };
        let was = Progress { at: player.position(), length, paused: player.paused(), ended: player.ended() };
        Some(Closed::new(was, player.repeat, player.clip, Instant::now()))
    }

    fn fail(&mut self, path: &Path, e: &anyhow::Error) -> (Vec<Arc<RenderImage>>, Vec<EntityId>) {
        self.broken = self.player.take();
        if self.failure.failed(Instant::now(), self.broken.as_ref().is_some_and(|player| player.frames > 0)) {
            log_error(path, e);
        }
        let images = self.targets.drain(..).filter_map(|t| t.image).collect();
        (images, self.viewers.take().into_iter().map(|(_, view)| view).collect())
    }
}

/// Around a video the engine letterboxes, such as one whose pixels aren't square.
const BLACK: MFARGB = MFARGB { rgbBlue: 0, rgbGreen: 0, rgbRed: 0, rgbAlpha: 255 };

/// For `TransferVideoFrame` to draw into.
fn texture(player: &Player, size: (u32, u32)) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: size.0,
        Height: size.1,
        MipLevels: 1,
        ArraySize: 1,
        // GPUI's image atlas is BGRA too: the bytes go in as they come out.
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut made = None;
    // SAFETY: a valid description, on the device the engine uses.
    unsafe { player.device.CreateTexture2D(&desc, None, Some(&mut made)).context("no texture for a video frame")? };
    made.context("no texture for a video frame")
}

pub(crate) struct Target {
    size: (u32, u32),
    gpu: ID3D11Texture2D,
    cpu: ID3D11Texture2D,
    image: Option<Arc<RenderImage>>,
    /// 0: none yet.
    frame: u64,
    made: Instant,
    drawn: Instant,
}

impl Target {
    pub(crate) fn new(player: &Player, size: (u32, u32)) -> Result<Self> {
        let gpu = texture(player, size)?;
        let (mut desc, mut cpu) = (D3D11_TEXTURE2D_DESC::default(), None);
        // SAFETY: plain Direct3D calls; a valid description, on the device the engine uses.
        unsafe {
            gpu.GetDesc(&mut desc);
            (desc.Usage, desc.BindFlags) = (D3D11_USAGE_STAGING, 0);
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            player.device.CreateTexture2D(&desc, None, Some(&mut cpu)).context("no texture for a video frame")?;
        }
        let cpu = cpu.context("no texture for a video frame")?;
        Ok(Target { size, gpu, cpu, image: None, frame: 0, made: Instant::now(), drawn: Instant::now() })
    }

    pub(crate) fn read(&self, player: &Player) -> Result<Vec<u8>> {
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        let rect = RECT { left: 0, top: 0, right: self.size.0 as i32, bottom: self.size.1 as i32 };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: both textures were made on the engine's device at this size; the mapping is read
        // within its row pitch and unmapped before returning.
        unsafe {
            player.engine.TransferVideoFrame(&self.gpu, None, &rect, Some(&BLACK)).context("can't copy the frame")?;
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

/// Looping, the engine starts over at the end itself. `position`, `duration` and `seek` count from the start of its
/// `Clip`'s part.
pub(crate) struct Player {
    engine: IMFMediaEngine,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    pub(crate) repeat: bool,
    /// What the engine was last told to do at the end.
    looping: bool,
    muted: bool,
    paused: bool,
    clip: Clip,
    /// If not the whole file, once loaded.
    part: Option<Part>,
    /// Where in what it plays it starts, in seconds, until it has loaded.
    start: f64,
    /// The engine isn't at a frame of its part, or where it starts, yet, or any more: what it has now may not be seen or heard.
    pub(crate) held: bool,
    /// The engine may have an empty picture, green when copied: no frame came where it was last sent.
    pub(crate) blank: bool,
    /// Until it is there: the engine says for a moment that it is still where it was.
    sought: Option<Sought>,
    /// Paused here, in seconds into what it plays, where no frame came. Looking for one, the engine ran to the file's end,
    /// so it was sent back to the picture that is up, for a window that takes it anew.
    rest: Option<f64>,
    /// Where it was sent to play on without a picture. Played just as its file ends, the engine starts over by itself: behind
    /// this it has.
    least: Option<f64>,
    /// Where its last frame counted is, in seconds into what it plays.
    shown: Option<f64>,
    /// It had to step to the frame it was last sent to (`settle`).
    stepped: bool,
    length: Option<f64>,
    /// Holds there until `play`.
    ended: bool,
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
    /// Where it starts the first time, in seconds into the part.
    start: f64,
    last: f64,
}

/// Where it was last sent, in seconds into what it plays.
#[derive(Clone, Copy)]
struct Sought {
    to: f64,
    at: Instant,
    /// A frame of an earlier place may come first: sent by `seek`, maybe again and again, or before the last one landed.
    wary: bool,
    /// A frame came that may have been such a one, or this place's own, which began long before it.
    unsure: bool,
    /// Sent there again as a step from there went too far.
    again: bool,
    /// Sent there after all else brought no frame: there is none to wait for.
    last: bool,
}

/// How much later than a frame's time a seek in a part goes, in seconds, so rounding can't land it on the frame before.
const LATER: f64 = 0.001;

/// How long the engine may take to say that it seeks.
const SEEKS: Duration = Duration::from_millis(100);

/// Past this a move is over, whatever the engine says: one in a 4K file with one key frame takes up to 4 s.
const LOST: Duration = Duration::from_secs(10);

/// A frame this far from where it was sent, in seconds, is that place's.
const NEAR: f64 = 0.1;

/// How much later than where it was sent the frame of a step may be, in seconds: no more than the next of 20 a second.
const AHEAD: f64 = 0.05;

impl Player {
    /// Call it on the main thread: its engine is used there.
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
            start: 0.0,
            held: false,
            blank: false,
            sought: None,
            rest: None,
            shown: None,
            least: None,
            stepped: false,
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
                let start = std::mem::take(&mut self.start).min(to - from);
                if from > 0.0 || to < length {
                    let to = if to < length { to } else { f64::INFINITY };
                    self.part = Some(Part { from, to, first: None, start, last: 0.0 });
                    self.sent(0.0);
                } else if start > 0.0 {
                    self.send(start)?;
                    // The file's first frame may come before it.
                    self.sought = self.sought.map(|sought| Sought { wary: true, ..sought });
                } else if std::mem::take(&mut self.held) && !self.paused {
                    self.engine.Play()?;
                }
                // Opened paused (a cued media video): a seek makes sure the engine reports its first frame.
                if (self.paused || self.held) && (start == 0.0 || self.part.is_some()) && self.frames == 0 {
                    self.engine.SetCurrentTime(0.0)?;
                }
            }
            self.set_loop()?;
            self.ends_if_over()?;
            if let Some(part) = self.part {
                return self.poll_part(part);
            }
            // Still loading, with a place to go to.
            if self.held && self.length.is_none() {
                return Ok(());
            }
            // Mid-seek the engine may still report the end it is leaving.
            let here = self.held || self.rest.is_some() || self.on_its_way();
            if !self.ended && !here && self.engine.IsEnded().as_bool() && !self.engine.IsSeeking().as_bool() {
                if !self.repeat {
                    self.ended = true;
                } else if !self.paused {
                    self.engine.Play()?;
                }
            }
        }
        if let Some(at) = self.new_frame() {
            if self.too_far(at)? {
                return Ok(());
            }
            let arrived = self.arrived(at);
            if arrived || !self.held {
                self.shown = Some(at);
                self.frames += 1;
                self.blank = false;
            }
            if arrived {
                self.sought = None;
                if std::mem::take(&mut self.held) && !self.paused && !self.ended {
                    // SAFETY: plain Media Foundation call, on the thread that made the engine.
                    unsafe { self.engine.Play()? };
                }
            } else if let Some(sought) = &mut self.sought {
                sought.unsure = true;
            }
        } else {
            self.settle()?;
        }
        self.play_after_step()?;
        Ok(())
    }

    fn sent(&mut self, to: f64) {
        (self.stepped, self.least) = (false, None);
        self.sought = Some(Sought { to, at: Instant::now(), wary: self.sought.is_some(), unsure: false, again: false, last: false });
    }

    fn on_its_way(&self) -> bool {
        self.sought.is_some_and(|sought| {
            // SAFETY: plain Media Foundation call, on the thread that made the engine.
            let seeking = unsafe { self.engine.IsSeeking() }.as_bool();
            sought.at.elapsed() < if seeking { LOST } else { KEEP_ALIVE }
        })
    }

    /// Whether the frame at `at` seconds into what it plays is of where it was last sent.
    fn arrived(&self, at: f64) -> bool {
        self.sought.filter(|sought| sought.wary).is_none_or(|sought| {
            // SAFETY: plain Media Foundation call, on the thread that made the engine.
            let seeking = sought.at.elapsed() < SEEKS || unsafe { self.engine.IsSeeking() }.as_bool();
            (at - sought.to).abs() < NEAR || !seeking
        })
    }

    /// Paused, a seek ends when its frame is taken. Now and then the engine ends it without, and never hands the frame
    /// over, even when sent there again: a step to it does. But after an `unsure` frame a step could go one too far. Where
    /// the sound goes on without a picture there is none at all, and the step ends the file: sent there a last time, it
    /// has landed. Each try has its time, as until one ends `held` keeps it from playing.
    fn settle(&mut self) -> windows::core::Result<()> {
        let Some(sought) = self.sought else { return Ok(()) };
        // SAFETY: plain Media Foundation calls, on the thread that made the engine.
        unsafe {
            let (waited, seeking) = (sought.at.elapsed(), self.engine.IsSeeking().as_bool());
            if waited < SEEKS || seeking && waited < LOST {
                return Ok(());
            }
            // Playing, it hands over the next ones by itself.
            let frames_come = self.engine.HasVideo().as_bool() && self.engine.IsPaused().as_bool();
            if !frames_come || seeking || sought.last {
                return self.land(sought.to);
            }
            if sought.unsure {
                self.sought = None;
                return self.send(sought.to);
            }
            if !self.stepped {
                self.stepped = true;
                self.sought = Some(Sought { at: Instant::now(), ..sought });
                return self.engine.cast::<IMFMediaEngineEx>()?.FrameStep(true);
            }
        }
        self.send_last(sought.to)
    }

    /// Plays at once if it is to: at the file's end again a moment later, the engine would start over.
    fn send_last(&mut self, to: f64) -> windows::core::Result<()> {
        self.send(to)?;
        self.stepped = true;
        self.sought = Some(Sought { to, at: Instant::now(), wary: false, unsure: false, again: true, last: true });
        if !self.paused && !self.ended {
            self.least = Some(to);
            self.set_loop()?;
            // SAFETY: plain Media Foundation call, on the thread that made the engine.
            unsafe { self.engine.Play()? };
        }
        Ok(())
    }

    /// The engine can only loop a whole file: `poll_part` takes a part back to its start. Not on its way to a picture while
    /// paused: a step from the last one would go on to the file's first.
    fn set_loop(&mut self) -> windows::core::Result<()> {
        let looks = self.paused && (self.sought.is_some() || self.rest.is_some());
        let looping = self.repeat && self.part.is_none() && !self.held && !looks;
        if looping != self.looping {
            // SAFETY: plain Media Foundation call, on the thread that made the engine.
            unsafe { self.engine.SetLoop(looping)? };
            self.looping = looping;
        }
        Ok(())
    }

    /// It is at `to`, though no frame came.
    fn land(&mut self, to: f64) -> windows::core::Result<()> {
        let gone = self.sought.is_some_and(|sought| sought.last) && self.paused && !self.ended;
        (self.sought, self.blank) = (None, true);
        if gone && self.rest.is_none() {
            self.rest = Some(to);
            if let Some(shown) = self.shown {
                self.send(shown + LATER)?;
                self.sought = self.sought.map(|sought| Sought { wary: true, ..sought });
                return Ok(());
            }
        }
        if let Some(part) = &mut self.part {
            part.last = part.from + to;
        }
        if std::mem::take(&mut self.held) && !self.paused && !self.ended {
            // SAFETY: plain Media Foundation calls, on the thread that made the engine.
            unsafe {
                if self.engine.IsPaused().as_bool() && !self.engine.IsEnded().as_bool() {
                    self.engine.Play()?;
                }
            }
        }
        self.ends_if_over()
    }

    /// The engine started over by itself (`least`): a whole file that loops may, else it has ended.
    fn ends_if_over(&mut self) -> windows::core::Result<()> {
        let from = self.part.map_or(0.0, |part| part.from);
        // SAFETY: plain Media Foundation calls, on the thread that made the engine.
        unsafe {
            let sent = self.sought.is_some_and(|sought| sought.at.elapsed() < SEEKS) || self.engine.IsSeeking().as_bool();
            let behind = |least: &mut f64| !sent && self.engine.GetCurrentTime() - from < *least - 0.5;
            if self.least.take_if(behind).is_none() {
                return Ok(());
            }
            if !self.repeat {
                self.ended = true;
                self.engine.Pause()?;
                // With the picture that is up, for a window that takes it anew.
                return self.shown.map_or(Ok(()), |shown| self.send(shown + LATER));
            }
            if self.part.is_some() {
                self.go(from)?;
                if !self.paused {
                    self.engine.Play()?;
                }
            }
        }
        Ok(())
    }

    /// Sent to a place in the picture it has already, the engine hands over none, and the step goes on to the next, maybe
    /// seconds later: now it has another, so it is sent there again, once.
    fn too_far(&mut self, at: f64) -> windows::core::Result<bool> {
        let late = |sought: &mut Sought| !sought.again && at > sought.to + AHEAD;
        let Some(Sought { to, .. }) = self.sought.take_if(|sought| self.stepped && late(sought)) else { return Ok(false) };
        self.send(to)?;
        self.stepped = true;
        if let Some(sought) = &mut self.sought {
            sought.again = true;
        }
        Ok(true)
    }

    /// A step pauses the engine when it completes, a moment after its frame: maybe after a `Play`.
    fn play_after_step(&self) -> windows::core::Result<()> {
        // SAFETY: plain Media Foundation calls, on the thread that made the engine.
        unsafe {
            let file_ends = self.engine.IsEnded().as_bool();
            if self.stepped && !self.paused && !self.ended && !file_ends && self.engine.IsPaused().as_bool() {
                self.engine.Play()?;
            }
        }
        Ok(())
    }

    /// In seconds; None: no new one.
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
                // None for so long: the file's own clock will do.
                let lost = self.sought.is_some_and(|sought| sought.at.elapsed() >= LOST);
                let Some(first) = new.or(lost.then_some(0.0)) else { return Ok(()) };
                self.sought = None;
                let starts = part.from + part.start > 0.0 || new.is_none();
                part = Part { from: part.from + first, to: part.to + first, first: Some(first), ..part };
                self.part = Some(part);
                if starts {
                    return Ok(self.go(part.from + part.start)?);
                }
            }
            if let Some(at) = new && self.too_far(at - part.from)? {
                return Ok(());
            }
            // Sent somewhere, the engine may hand over a frame of where it was first.
            let inside = new.filter(|at| (part.from..part.to).contains(at));
            if let Some(at) = inside.filter(|at| self.arrived(at - part.from)) {
                self.part = Some(Part { last: at, ..part });
                self.shown = Some(at - part.from);
                self.frames += 1;
                self.blank = false;
                self.sought = None;
                if std::mem::take(&mut self.held) && !self.paused && !self.ended {
                    self.engine.Play()?;
                }
            }
            if self.held {
                if new.is_none() {
                    self.settle()?;
                } else if let Some(sought) = self.sought.as_mut().filter(|_| inside.is_some()) {
                    sought.unsure = true;
                }
                return Ok(());
            }
            if self.rest.is_some() {
                return Ok(());
            }
            self.play_after_step()?;
            let past = new.is_some_and(|at| at >= part.to);
            // Mid-seek the engine may still report the end it is leaving.
            let over = self.engine.IsEnded().as_bool() || self.engine.GetCurrentTime() >= part.to;
            if !self.ended && (past || over && !self.engine.IsSeeking().as_bool()) {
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
        self.sent(at - self.part.map_or(0.0, |part| part.from));
        // SAFETY: plain Media Foundation call, on the thread that made the engine.
        unsafe { self.engine.SetCurrentTime(at + LATER) }
    }

    /// To `to` seconds into what it plays.
    fn send(&mut self, to: f64) -> windows::core::Result<()> {
        if let Some(part) = self.part {
            return self.go(part.from + to);
        }
        self.sent(to);
        // SAFETY: plain Media Foundation call, on the thread that made the engine.
        unsafe { self.engine.SetCurrentTime(to) }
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

    /// Its start and end count if the file hasn't loaded yet.
    pub(crate) fn set_clip(&mut self, clip: Clip) {
        self.clip = clip;
        self.held = self.length.is_none() && (clip.start_ms > 0 || clip.end_ms > 0);
        self.set_volume(clip.volume);
    }

    /// Opened, it goes there before anything of it is seen or heard.
    pub(crate) fn start_at(&mut self, to: f64) {
        self.start = to;
        self.held |= to > 0.0;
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
        let was_paused = std::mem::take(&mut self.paused);
        // SAFETY: plain Media Foundation calls, on the thread that made the engine.
        unsafe {
            // A step may be on its way to the file's end, which would count as played to.
            let steps = self.sought.filter(|_| was_paused && self.stepped).map(|sought| sought.to);
            let from = self.rest.take().or(steps);
            if std::mem::take(&mut self.ended) {
                check("SetCurrentTime", self.send(0.0));
            } else if let Some(to) = from {
                return check("Play", self.send_last(to));
            }
            // Held, `poll` plays it once it is where it starts.
            if !self.held {
                check("SetLoop", self.set_loop());
                check("Play", self.engine.Play());
            }
        }
    }

    /// Seconds into what it plays; its length once it has played to the end. On a whole file's first frame that is the
    /// frame's raw time, not always 0 (`Part`).
    pub(crate) fn position(&self) -> f64 {
        match self.length {
            Some(length) if self.ended => length,
            Some(_) if let Some(to) = self.rest => to,
            Some(_) if let Some(Sought { to, .. }) = self.sought.filter(|_| self.on_its_way()) => to,
            Some(length) if let Some(part) = self.part => {
                // SAFETY: plain Media Foundation call, on the thread that made the engine.
                (unsafe { self.engine.GetCurrentTime() } - part.from).clamp(0.0, length)
            }
            // SAFETY: plain Media Foundation call, on the thread that made the engine.
            _ => unsafe { self.engine.GetCurrentTime() }.max(0.0),
        }
    }

    pub(crate) fn duration(&self) -> Option<f64> {
        self.length
    }

    /// Jumps to `to` seconds into what it plays: exactly, not to the nearest key frame (the engine's normal
    /// seek mode; `SetCurrentTimeEx` with the approximate mode would be the fast one). After the end of a file played
    /// once it waits there, paused, for `play`. Not before a part's own start is known.
    pub(crate) fn seek(&mut self, to: f64) {
        let Some(length) = self.length.filter(|_| self.part.is_none_or(|part| part.first.is_some())) else { return };
        if std::mem::take(&mut self.ended) {
            self.pause();
        }
        self.rest = None;
        check("SetCurrentTime", self.send(to.clamp(0.0, length)));
        if let Some(sought) = &mut self.sought {
            sought.wary = true;
        }
    }

    /// None until the file has loaded.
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

    /// `video_size` with square pixels, which some DVD and DV video hasn't.
    pub(crate) fn shape(&self) -> Result<Option<(f32, f32)>> {
        let Some((width, height)) = self.video_size()? else { return Ok(None) };
        let (mut x, mut y) = (0u32, 0u32);
        // SAFETY: plain Media Foundation call, on the thread that made the engine; both pointers are live.
        let known = unsafe { self.engine.GetVideoAspectRatio(Some(&mut x), Some(&mut y)) }.is_ok() && x > 0 && y > 0;
        let width = if known { height as f32 * x as f32 / y as f32 } else { width as f32 };
        Ok(Some((width, height as f32)))
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // SAFETY: plain Media Foundation call, on the thread that made the engine; it is not used after.
        check("Shutdown", unsafe { self.engine.Shutdown() });
    }
}

fn check(call: &str, result: windows::core::Result<()>) {
    if let Err(e) = result {
        log::error!("video: {call} failed: {e}");
    }
}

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

/// Loaded at run time, with the signatures the Windows SDK's mfapi.h and mfreadwrite.h declare.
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

/// Loaded and started once for the whole process, and never shut down.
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

/// Made again after the device is lost.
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
    let mut errors = vec![];
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        match device_of(driver) {
            Ok(made) => return Ok(made),
            Err(e) => errors.push(e.to_string()),
        }
    }
    bail!("no Direct3D 11 device with video support ({})", errors.join("; "))
}

fn device_of(driver: D3D_DRIVER_TYPE) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    // WARP refuses the video flag (DXGI_ERROR_UNSUPPORTED); without it Media Foundation decodes on the CPU.
    let mut flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    if driver != D3D_DRIVER_TYPE_WARP {
        // With a thread of its own to put work off to, Intel's driver (30.0.101.3111) can stop for good: a decoder that
        // opens waits, holding the driver's lock, for a job that a copy or Present on the main thread has queued but
        // needs that lock to start.
        flags |= D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS;
    }
    let (mut device, mut context) = (None, None);
    let (out, version) = ((Some(&mut device as *mut _), Some(&mut context as *mut _)), D3D11_SDK_VERSION);
    // SAFETY: valid arguments; the out-pointers are live.
    unsafe { D3D11CreateDevice(None, driver, HMODULE::default(), flags, None, version, out.0, None, out.1)? };
    device.zip(context).context("no device")
}

/// Its events come on Media Foundation's threads; the main thread reads the same state from the engine when it polls,
/// so this ignores them.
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

#[cfg(test)]
mod tests {
    // tests/video.rs (harness = false) builds this with cfg(test) but drops the #[test]s.
    #[allow(unused_imports)]
    use super::{D3D_DRIVER_TYPE_WARP, Duration, HashSet, IDLE, Instant, PathBuf, Picture, Under, anyhow, device_of};

    #[test]
    fn windows_own_renderer_takes_over_without_a_gpu() {
        device_of(D3D_DRIVER_TYPE_WARP).unwrap();
    }

    #[test]
    fn a_video_goes_under_its_window_until_that_fails() {
        let (mut under, mut logged, now) = (Under::default(), HashSet::new(), Instant::now());
        assert!(!under.draw(None, now) && under.draw(Some(1.), now));
        for _ in 0..3 {
            under.fail(&anyhow!("no swap chain"), &mut logged);
            assert!(under.asked.is_none() && !under.draw(Some(1.), now), "it is copied from then on");
        }
        assert_eq!(logged.len(), 1);
        under.fail(&anyhow!("the GPU is gone"), &mut logged);
        assert_eq!(logged.len(), 2, "another cause is told too");
        // Tried again for the next video, once none has been shown for a while.
        assert!(!under.done(now + IDLE / 2) && under.done(now + IDLE));
    }

    #[test]
    fn what_is_under_an_open_window_stays_there() {
        let (mut under, now) = (Under::default(), Instant::now());
        under.draw(Some(1.), now);
        (under.open, under.failed) = (1., true);
        assert!(!under.done(now + IDLE * 100));
        under.draw(None, now + IDLE * 100);
        assert!(under.was_open > 0. && under.open == 0. && under.done(now + IDLE * 100));
        under.draw(None, now + IDLE * 100);
        assert_eq!(under.was_open, 0.);
        assert!(under.idle(now + Duration::from_secs(1)) == Duration::from_secs(1));
    }

    #[test]
    fn a_picture_fills_the_window_or_fits_it() {
        let placed = |video, client, cover| {
            let picture = Picture::new((PathBuf::new(), 0), video, client, cover);
            (picture.size, picture.whole)
        };
        let same = |size| (size, size);
        let (wide, old, phone) = ((1920., 1080.), (1440., 1080.), (1080., 1920.));
        assert_eq!(placed(wide, wide, true), same((1920, 1080)));
        assert_eq!(placed(wide, wide, false), same((1920, 1080)));
        // No more pixels than the video has: the system stretches them to the window.
        assert_eq!(placed(wide, (3840., 2160.), true), same((1920, 1080)));
        assert_eq!(placed(wide, (960., 540.), true), same((960, 540)));
        // 4:3 in a wide window, whole between bars or cut at its top and bottom.
        assert_eq!(placed(old, wide, false), same((1920, 1080)));
        assert_eq!(placed(old, wide, true), ((1440, 810), (1440, 1080)));
        assert_eq!(placed(wide, old, true), ((1440, 1080), (1920, 1080)));
        // Turned upright, as the engine gives a phone's video.
        assert_eq!(placed(phone, wide, false), same((1920, 1080)));
        assert_eq!(placed(phone, wide, true), ((1080, 608), (1080, 1920)));
        // Bars of a third of a pixel would be a line at the edge.
        assert_eq!(placed(wide, (1366., 768.), false), placed(wide, (1366., 768.), true));
        assert_eq!(placed(wide, (0., 0.), true), same((2, 1)));
    }

    #[test]
    fn a_filled_window_has_no_line_at_its_edge() {
        let videos = [
            (1920., 1080.), (1280., 720.), (854., 480.), (1080., 1920.), (480., 854.), (1024., 576.), (654.54, 480.), (3840., 1634.),
            (426., 240.),
        ];
        let mut seen = 0;
        for video in videos {
            for (n, width) in (320..3900).step_by(7).enumerate() {
                let client = (width as f32, (200 + n * 37 % 2000) as f32);
                let Picture { size, whole, .. } = Picture::new((PathBuf::new(), 0), video, client, true);
                let what = format!("{video:?} in {client:?}: {size:?} of {whole:?}");
                // What the engine does: it fits the video into the size, each side to the nearest pixel.
                let (width, height) = (whole.0 as f32, whole.1 as f32);
                let fits = (width / video.0).min(height / video.1);
                let fitted = ((video.0 * fits).round() as u32, (video.1 * fits).round() as u32);
                assert_eq!(fitted, whole, "bars: {what}");
                assert!(size.0 <= whole.0 && size.1 <= whole.1 && (size.0 == whole.0 || size.1 == whole.1), "{what}");
                // The system stretches both sides alike, but for a pixel or two.
                let fills = (client.0 / video.0).max(client.1 / video.1).max(1.);
                assert!((size.0 as f32 - client.0 / fills).abs() < 2. && (size.1 as f32 - client.1 / fills).abs() < 2., "{what}");
                seen += 1;
            }
        }
        assert!(seen > 4_000);
    }
}
