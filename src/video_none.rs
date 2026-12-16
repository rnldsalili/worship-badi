//! `video.rs` for systems without a video backend yet (picked in main.rs): videos draw black and
//! audio files don't play. Same public API, so callers don't change; `platform::VIDEO` is false.
use anyhow::{Result, bail};
use gpui_kit::*;
use std::path::Path;
use std::time::Duration;

#[allow(dead_code)]
#[path = "video_frame.rs"]
mod frame;
pub use frame::Clip;

/// `video_layer`: frames are drawn in the app here; macOS plays an output's background on an OS layer.
pub fn video_plane(path: &Path, window: &mut Window, cx: &mut App) -> AnyElement {
    video_layer(path, window, cx)
}

/// Black, where a video background would play.
pub fn video_layer(path: &Path, window: &mut Window, cx: &mut App) -> AnyElement {
    media_video(path, 0, true, ObjectFit::Cover, Duration::ZERO, window, cx)
}

/// Black, where a media-bin video would play.
pub fn media_video(
    _path: &Path,
    _take: u64,
    _repeat: bool,
    _fit: ObjectFit,
    _every: Duration,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    div().size_full().bg(black()).into_any_element()
}

/// No stills here: thumbnails and NEXT draw the video, black.
pub fn poster(_path: &Path, _fit: (u32, u32)) -> Result<image::RgbaImage> {
    bail!("stills of videos aren't made on this system")
}

/// Nothing plays, so there is nothing to keep playing under Black.
pub fn keep(_path: &Path, _take: u64, _repeat: bool, _window: &mut Window, _cx: &mut App) {}

/// Nothing plays, so nothing starts.
pub fn start(_path: &Path, _take: u64, _repeat: bool, _cx: &mut App) {}

pub fn set_sound(_sound: Option<(&Path, u64)>, _cx: &mut App) {}

pub fn set_clip(_path: &Path, _clip: Clip, _cx: &mut App) {}

/// Nothing plays, so nothing has progress.
pub fn progress(_path: &Path, _take: u64, _cx: &App) -> Option<(f64, f64)> {
    None
}

/// A video's or audio file's length in ms: unknown (0) here.
pub fn length_ms(_path: &Path) -> Result<u64> {
    Ok(0)
}

/// The media bin's audio player; it never opens here.
pub(crate) struct Player {
    pub(crate) repeat: bool,
}

impl Player {
    pub(crate) fn open_here(_path: &Path, _repeat: bool) -> Result<Self> {
        bail!("audio and video can't play on this system yet")
    }

    pub(crate) fn poll(&mut self) -> Result<()> {
        Ok(())
    }

    pub(crate) fn set_muted(&mut self, _muted: bool) {}

    pub(crate) fn set_volume(&self, _volume: f32) {}

    pub(crate) fn paused(&self) -> bool {
        true
    }

    pub(crate) fn ended(&self) -> bool {
        true
    }

    pub(crate) fn pause(&mut self) {}

    pub(crate) fn play(&mut self) {}

    pub(crate) fn position(&self) -> f64 {
        0.
    }

    pub(crate) fn duration(&self) -> Option<f64> {
        None
    }

    pub(crate) fn seek(&self, _to: f64) {}
}
