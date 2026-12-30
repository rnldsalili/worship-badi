//! Every OS without its own file (the BSDs…): portable Rust only, so it builds anywhere. A new OS starts from a copy
//! of this file.
use super::DateStyle;
use anyhow::{Result, bail};
use gpui_kit::*;
use std::path::Path;

pub const SPEECH: bool = false;
pub const VIDEO: bool = false;
pub const PDF_SLIDES: bool = false;
pub const HEIC: bool = false;
pub const PRINT: bool = true;
pub const UI_FONT_FAMILY: &str = "Noto Sans";

pub fn print_font_files() -> Vec<std::path::PathBuf> {
    vec![]
}

/// Under *Transition*, naming the system's own setting for less movement.
pub const TRANSITION_NOTE: &str =
    tk!("Rise brings in the lines one after another. If Reduce Motion is on in your computer's settings, every style becomes a simple fade.");
pub const MAC_CONVENTIONS: bool = false;
pub fn main_button_first() -> bool {
    false
}
pub const DRAWS_WINDOW_BUTTONS: bool = false;

pub const BY_HAND: bool = false;

pub fn copies_plainly(_meta: &std::fs::Metadata) -> bool {
    true
}

pub fn preferred_languages() -> Vec<String> {
    vec![locale_id()]
}

pub fn locale_id() -> String {
    let lang = std::env::var("LANG").unwrap_or_default();
    let tag = lang.split(['.', '@']).next().unwrap_or_default().replace('_', "-");
    if tag.is_empty() || tag == "C" || tag == "POSIX" { "en".into() } else { tag }
}

pub fn utc_offset(at: f64) -> i64 {
    local_time("%s", at).parse::<i64>().map_or(0, |local| local - at.floor() as i64)
}

pub fn date(at: f64, _style: DateStyle, _locale: Option<&str>) -> String {
    local_time("%Y-%m-%d", at)
}

pub fn weekday_date(at: f64, _with_year: bool, _locale: Option<&str>) -> String {
    local_time("%Y-%m-%d", at)
}

pub fn short_time(at: f64, _locale: Option<&str>) -> String {
    local_time("%H:%M", at)
}

pub fn twelve_hour(_locale: Option<&str>) -> bool {
    false
}

pub fn uses_metric() -> bool {
    true
}

pub fn language_name(tag: &str) -> String {
    tag.to_string()
}

/// Through SQLite because std has no time zones; empty if it fails.
fn local_time(format: &str, at: f64) -> String {
    rusqlite::Connection::open_in_memory()
        .and_then(|c| c.query_row("SELECT strftime(?1, ?2, 'unixepoch', 'localtime')", (format, at), |r| r.get(0)))
        .unwrap_or_default()
}

pub fn os_version() -> String {
    std::env::consts::OS.to_string()
}

pub fn raise_file_limit() {}

pub fn local_host_name() -> Option<String> {
    None
}

/// Always the running copy and sends nothing, so two launches here can open the same library.
pub fn claim_instance(_library: &Path, _urls: &[String], _later: futures::channel::mpsc::UnboundedSender<Vec<String>>) -> bool {
    true
}

pub fn relaunch(cx: &mut App) -> std::io::Result<()> {
    cx.restart();
    Ok(())
}

pub fn open_print_preview(_path: &Path) -> Result<bool> {
    Ok(false)
}

pub fn speech_permitted() -> bool {
    false
}

pub fn microphone_denied() -> bool {
    false
}

pub fn microphones() -> Vec<String> {
    vec![]
}

/// The person asked the system for more contrast or less see-through: the look then draws solid panels.
pub fn wants_solid() -> bool {
    false
}

/// How much larger than usual the system draws text.
pub fn text_scale(cx: &App) -> f32 {
    cx.text_scale_factor()
}

pub fn places_windows(_cx: &App) -> bool {
    true
}

pub fn overlay(options: WindowOptions, _cover: bool, _cx: &App) -> WindowOptions {
    options
}

pub fn primary_display(cx: &App) -> Option<std::rc::Rc<dyn PlatformDisplay>> {
    cx.primary_display()
}

pub fn cover_screen(_window: &Window) {}

pub fn audience_window(_window: &Window) {}

pub fn mend_window_menu(_window: &Window) {}

/// Only the Mac's menu bar asks for it.
pub fn show_about() {}

pub fn place_window_buttons(_window: &Window, _at: Point<Pixels>) {}

/// The system or the kit draws them.
pub fn press_window_button(_window: &Window, _button: WindowControlArea) {}

pub fn keep_aspect(_window: &Window) {}

pub struct DisplayAwake;

impl DisplayAwake {
    pub fn new() -> Self {
        DisplayAwake
    }
}

pub fn keep_drawing<V: 'static>(
    _window: &Window,
    _cx: &mut App,
    _view: &Entity<V>,
    _moving: impl Fn(&V, &App) -> bool + 'static,
) {
}

pub fn borderless(_window: &Window, _size: Size<Pixels>) {}

pub fn pdf_pages(_path: &Path) -> Result<u32> {
    bail!("PDF pages can't be read on this system")
}

pub fn find_office() -> Option<std::path::PathBuf> {
    None
}

pub fn render_pdf(_path: &Path, _fits: &[(f32, f32)], _save: &mut dyn FnMut(u32, usize, image::RgbaImage) -> Result<()>) -> Result<u32> {
    bail!("PDF pages can't be drawn on this system")
}

pub fn read_picture(path: &Path, _side: Option<u32>) -> Result<image::RgbaImage> {
    anyhow::bail!("{} isn't a picture this system can read", path.display())
}

pub fn small_jpeg(_path: &Path, _side: u32) -> Option<image::RgbaImage> {
    None
}

pub fn picture_size(_path: &Path) -> Option<(u32, u32)> {
    None
}

#[cfg(test)]
mod tests {
    use super::{DateStyle, date, short_time, utc_offset};

    #[test]
    fn dates_and_times_have_fixed_formats() {
        // 2026-12-13 12:00 UTC, moved to that wall-clock time in the test machine's zone.
        let noon = 1_797_163_200.;
        let offset = utc_offset(noon);
        assert!((-12 * 3600..=14 * 3600).contains(&offset) && offset % 900 == 0, "{offset}");
        let local = noon - offset as f64;
        assert_eq!(date(local, DateStyle::Full, Some("es-PH")), "2026-12-13");
        assert_eq!(short_time(local, None), "12:00");
    }
}
