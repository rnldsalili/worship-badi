//! For systems without a video backend: videos draw black and audio files don't play; `platform::VIDEO` is false.
use anyhow::{Result, bail};
use gpui_kit::*;
use std::path::Path;
use std::time::Duration;

#[allow(dead_code)]
#[path = "video_frame.rs"]
mod frame;
pub use frame::Clip;

/// Whether a video can go under all that GPUI paints in an output's window: only on Windows.
pub fn goes_under(_video: Option<f32>, _window: &mut Window, _cx: &mut App) -> bool {
    false
}

/// Whether `video_plane` can draw this one with round corners.
pub fn rounds(_path: &Path, _take: u64, _cx: &mut App) -> bool {
    false
}

#[expect(clippy::too_many_arguments)]
pub fn video_plane(
    path: &Path,
    take: u64,
    repeat: bool,
    fit: ObjectFit,
    every: Duration,
    _radius: Pixels,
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

pub fn poster(_path: &Path, _fit: (u32, u32)) -> Result<image::RgbaImage> {
    bail!("stills of videos aren't made on this system")
}

pub fn keep(_path: &Path, _take: u64, _repeat: bool, _window: &mut Window, _cx: &mut App) {}

pub fn start(_path: &Path, _take: u64, _repeat: bool, _cx: &mut App) {}

pub fn set_sound(_sound: Option<(&Path, u64)>, _cx: &mut App) {}

pub fn set_clip(_path: &Path, _clip: Clip, _cx: &mut App) {}

pub fn progress(_path: &Path, _take: u64, _cx: &App) -> Option<(f64, f64)> {
    None
}

pub fn length_ms(_path: &Path) -> Result<u64> {
    Ok(0)
}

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
