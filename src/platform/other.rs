//! Every OS without its own file (the BSDs…): portable Rust only, so it builds anywhere (tests compile it on
//! every OS). Print works (its PDF writer is portable), the other features are off, dates and
//! times come in fixed formats, windows are left as GPUI opens them. A new OS starts from a copy
//! of this file (docs/agents/platform.md).
use super::DateStyle;
use anyhow::{Result, bail};
use gpui_kit::*;
use std::path::Path;

pub const SPEECH: bool = false;
pub const VIDEO: bool = false;
pub const PDF_SLIDES: bool = false;
/// HEIC pictures in the media bin: the `image` crate can't read them, and this system's decoder isn't used.
pub const HEIC: bool = false;
/// Print hand-outs as PDF (cosmic-text and krilla, `src/operator/print/pdf_portable.rs`).
pub const PRINT: bool = true;
/// The family hand-outs print in; cosmic-text falls back through the installed fonts without it.
pub const UI_FONT_FAMILY: &str = "Noto Sans";

/// No known place for `UI_FONT_FAMILY`'s files: a print reads every installed font.
pub fn print_font_files() -> Vec<std::path::PathBuf> {
    vec![]
}

/// Keys as Ctrl+Shift+O and neutral words, as on Windows.
pub const MAC_CONVENTIONS: bool = false;

/// Whether `places_windows` can be false here, so the shortcuts sheet lists the keys of a window placed by hand.
pub const BY_HAND: bool = false;

/// Whether `std::fs::copy` of a file with this metadata gives an ordinary file the app can rename and delete
/// (`db::import_media`'s fast copy); else it copies the bytes alone.
pub fn copies_plainly(_meta: &std::fs::Metadata) -> bool {
    true
}

/// The language `LANG` names, as `locale_id` reads it.
pub fn preferred_languages() -> Vec<String> {
    vec![locale_id()]
}

/// `LANG`'s locale ("es_PH.UTF-8" → "es-PH"); "en" when it has none.
pub fn locale_id() -> String {
    let lang = std::env::var("LANG").unwrap_or_default();
    let tag = lang.split(['.', '@']).next().unwrap_or_default().replace('_', "-");
    if tag.is_empty() || tag == "C" || tag == "POSIX" { "en".into() } else { tag }
}

/// The local time zone's offset from UTC at `at`, through SQLite, which knows the time zone.
pub fn utc_offset(at: f64) -> i64 {
    local_time("%s", at).parse::<i64>().map_or(0, |local| local - at.floor() as i64)
}

/// The date at `at` as `yyyy-mm-dd`, whatever the style or locale.
pub fn date(at: f64, _style: DateStyle, _locale: Option<&str>) -> String {
    local_time("%Y-%m-%d", at)
}

/// The date at `at` with its weekday number ("2026-12-13"), the year always.
pub fn weekday_date(at: f64, _with_year: bool, _locale: Option<&str>) -> String {
    local_time("%Y-%m-%d", at)
}

/// The time of day at `at` on a 24-hour clock ("09:41").
pub fn short_time(at: f64, _locale: Option<&str>) -> String {
    local_time("%H:%M", at)
}

pub fn twelve_hour(_locale: Option<&str>) -> bool {
    false
}

/// A4 paper: most of the world.
pub fn uses_metric() -> bool {
    true
}

/// The tag itself: there is no portable list of language names.
pub fn language_name(tag: &str) -> String {
    tag.to_string()
}

/// `at` in local time through SQLite's strftime (std has no time zones); empty if it fails.
fn local_time(format: &str, at: f64) -> String {
    rusqlite::Connection::open_in_memory()
        .and_then(|c| c.query_row("SELECT strftime(?1, ?2, 'unixepoch', 'localtime')", (format, at), |r| r.get(0)))
        .unwrap_or_default()
}

/// The OS's name, for crash reports.
pub fn os_version() -> String {
    std::env::consts::OS.to_string()
}

/// More files and sockets for the local-network server, where the system gives an app few (macOS): left as the system gives it.
pub fn raise_file_limit() {}

/// The name this computer answers to as `<name>.local`: only asked on macOS, where Bonjour always answers it.
pub fn local_host_name() -> Option<String> {
    None
}

/// Always the running copy, and later launches send nothing yet.
// shortcut: two launches can open the same library on an OS without its own file (Windows: a pipe, Linux: a socket).
pub fn claim_instance(_library: &Path, _urls: &[String], _later: futures::channel::mpsc::UnboundedSender<Vec<String>>) -> bool {
    true
}

/// GPUI's restart: waits for this process to end and starts the binary again.
pub fn relaunch(cx: &mut App) -> std::io::Result<()> {
    cx.restart();
    Ok(())
}

/// Leaves opening a printed PDF to `cx.open_with_system`.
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

/// Whether the app puts a projection window over a chosen display itself. Always here: GPUI places it.
pub fn places_windows(_cx: &App) -> bool {
    true
}

/// The options as they are: a borderless `PopUp` on its display's bounds.
pub fn overlay(options: WindowOptions, _cover: bool, _cx: &App) -> WindowOptions {
    options
}

/// GPUI's primary display, which outputs never cover by default.
pub fn primary_display(cx: &App) -> Option<std::rc::Rc<dyn PlatformDisplay>> {
    cx.primary_display()
}

/// Windows stay as GPUI opens them: borderless on the display's bounds.
pub fn cover_screen(_window: &Window) {}

pub fn keep_aspect(_window: &Window) {}

/// Would keep the display awake while an output shows; nothing here knows how.
pub struct DisplayAwake;

impl DisplayAwake {
    pub fn new() -> Self {
        DisplayAwake
    }
}

pub fn keep_drawing<T: 'static>(
    _window: &Window,
    _cx: &mut App,
    _source: &Entity<T>,
    _busy: impl Fn(&T, std::time::Duration, &App) -> bool + 'static,
) {
}

/// Leaves the badge as GPUI opens it; `size` is its wanted logical size.
pub fn borderless(_window: &Window, _size: Size<Pixels>) {}

pub fn pdf_pages(_path: &Path) -> Result<u32> {
    bail!("PDF pages can't be read on this system")
}

pub fn render_pdf(_path: &Path, _fits: &[(f32, f32)], _save: &mut dyn FnMut(u32, usize, image::RgbaImage) -> Result<()>) -> Result<u32> {
    bail!("PDF pages can't be drawn on this system")
}

/// Pictures the `image` crate can't read: none here (`HEIC`).
pub fn read_picture(path: &Path) -> Result<image::RgbaImage> {
    anyhow::bail!("{} isn't a picture this system can read", path.display())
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
