//! Muted, looping video backgrounds, decoded by AVFoundation and drawn with GPUI's
//! `surface` element (CVPixelBuffer, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange).
use gpui_kit::*;
use std::path::Path;

/// The current frame of the video at `path`, scaled to cover the parent and cropped to it.
/// Keeps the window redrawing while the video plays. Every caller showing the same file
/// shares one player, so the output and the operator's previews show the same frame.
/// Black until the first frame is decoded, and black if the file can't be played.
/// Players nobody has drawn for a few seconds are stopped and dropped.
pub fn video_layer(path: &Path, window: &mut Window, cx: &mut App) -> AnyElement {
    // Stub until the video task lands.
    let _ = (path, window, cx);
    div().size_full().bg(black()).into_any_element()
}
