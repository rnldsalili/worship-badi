//! Windows: the Win32 locale and time zone APIs for dates and times. Windows are left as GPUI
//! opens them, and PDF slides and print wait for their Windows backends; video is src/video_windows.rs.
use super::DateStyle;
use anyhow::{Result, bail};
use gpui_kit::*;
use std::path::Path;
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Globalization::{
    DATE_LONGDATE, DATE_SHORTDATE, ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetLocaleInfoEx, GetTimeFormatEx,
    GetUserDefaultLocaleName, GetUserPreferredUILanguages, IsValidLocaleName, LOCALE_IMEASURE, LOCALE_SLOCALIZEDDISPLAYNAME,
    LOCALE_SMONTHDAY, LOCALE_SSHORTDATE, LOCALE_SSHORTTIME, MUI_LANGUAGE_NAME, TIME_NOSECONDS,
};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, FileTimeToSystemTime, GetDynamicTimeZoneInformation, SystemTimeToFileTime,
    SystemTimeToTzSpecificLocalTimeEx,
};
use windows::core::{PCWSTR, PWSTR};

/// Off for good: Windows' speech recognizer needs online mode, and the app sends nothing anywhere.
pub const SPEECH: bool = false;
/// Media Foundation plays videos and audio (src/video_windows.rs). Windows N editions without the Media
/// Feature Pack lack it: the media bin then refuses each file when it can't read its length.
pub const VIDEO: bool = true;
// shortcut: off until the Windows backends land (Windows.Data.Pdf pages, a PDF writer for print).
pub const PDF_SLIDES: bool = false;
pub const PRINT: bool = false;

// ---- language, dates and times --------------------------------------------------------------

/// The user's preferred display languages as BCP 47 tags, most preferred first.
pub fn preferred_languages() -> Vec<String> {
    let (mut count, mut len) = (0u32, 0u32);
    // SAFETY: the first call only measures; the second writes at most `len` chars into `buf`.
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len).is_err() {
            return vec![];
        }
        let mut buf = vec![0u16; len as usize];
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(buf.as_mut_ptr())), &mut len).is_err() {
            return vec![];
        }
        String::from_utf16_lossy(&buf).split('\0').filter(|tag| !tag.is_empty()).map(String::from).collect()
    }
}

/// The user's locale name ("en-PH").
pub fn locale_id() -> String {
    let mut buf = [0u16; 128];
    // SAFETY: writes at most the buffer's length.
    let n = unsafe { GetUserDefaultLocaleName(&mut buf) };
    if n > 1 { String::from_utf16_lossy(&buf[..n as usize - 1]) } else { "en-US".into() }
}

/// The local time zone's offset from UTC at `at` (Unix seconds), in seconds.
pub fn utc_offset(at: f64) -> i64 {
    let Some(local) = local_time(at) else { return 0 };
    let mut file = FILETIME::default();
    // SAFETY: both point at live values.
    if unsafe { SystemTimeToFileTime(&local, &mut file) }.is_err() {
        return 0;
    }
    let ticks = (u64::from(file.dwHighDateTime) << 32) | u64::from(file.dwLowDateTime);
    // The local wall clock read as if it were UTC, minus the real UTC.
    (ticks / 10_000_000) as i64 - EPOCH_1601 - at.floor() as i64
}

/// The date at `at` (local time zone) in `style`. Windows has short and long dates: medium is short.
pub fn date(at: f64, style: DateStyle, locale: Option<&str>) -> String {
    let flags = if style == DateStyle::Medium { DATE_SHORTDATE } else { DATE_LONGDATE };
    format_date(at, flags, None, locale)
}

/// The date at `at` short with its weekday: the locale's month and day ("Sun Dec 13"), or its
/// short date with the year ("Sun 12/13/2026"). Windows has no skeletons, so the weekday leads.
pub fn weekday_date(at: f64, with_year: bool, locale: Option<&str>) -> String {
    let name = locale_name(locale);
    let pattern = locale_info(&name, if with_year { LOCALE_SSHORTDATE } else { LOCALE_SMONTHDAY }).unwrap_or_default();
    format_date(at, ENUM_DATE_FORMATS_FLAGS(0), Some(&format!("ddd {}", pattern.replace("MMMM", "MMM"))), locale)
}

/// The time of day at `at`, the locale's short time ("10:00 AM", "10:00").
pub fn short_time(at: f64, locale: Option<&str>) -> String {
    let (name, Some(time)) = (locale_name(locale), local_time(at)) else { return String::new() };
    wide_out(|buf| unsafe { GetTimeFormatEx(ptr(&name), TIME_NOSECONDS, Some(&time), PCWSTR::null(), Some(buf)) })
}

/// Whether `locale` writes times on a 12-hour clock (its short time has an AM/PM field, `t`).
pub fn twelve_hour(locale: Option<&str>) -> bool {
    let pattern = locale_info(&locale_name(locale), LOCALE_SSHORTTIME).unwrap_or_default();
    // Quoted parts are literal text.
    pattern.split('\'').step_by(2).any(|part| part.contains('t'))
}

/// Whether the user's region measures in metric (A4 paper) rather than US units (Letter).
pub fn uses_metric() -> bool {
    locale_info(&None, LOCALE_IMEASURE).as_deref() != Some("1")
}

/// A language's name in the user's display language ("English (United States)"); the tag when
/// Windows has no name for it.
pub fn language_name(tag: &str) -> String {
    locale_info(&Some(wide(tag)), LOCALE_SLOCALIZEDDISPLAYNAME).unwrap_or_else(|| tag.to_string())
}

/// Seconds from 1601-01-01 (FILETIME's start) to 1970-01-01.
const EPOCH_1601: i64 = 11_644_473_600;

/// `at` (Unix seconds) as the local wall clock, through the current time zone's rules for that year.
fn local_time(at: f64) -> Option<SYSTEMTIME> {
    let ticks = ((at + EPOCH_1601 as f64) * 1e7) as u64;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut local, mut zone) = (SYSTEMTIME::default(), SYSTEMTIME::default(), DYNAMIC_TIME_ZONE_INFORMATION::default());
    // SAFETY: every pointer is to a live value of the right type.
    unsafe {
        GetDynamicTimeZoneInformation(&mut zone);
        FileTimeToSystemTime(&file, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTimeEx(Some(&zone), &utc, &mut local).ok()?;
    }
    Some(local)
}

fn format_date(at: f64, flags: ENUM_DATE_FORMATS_FLAGS, format: Option<&str>, locale: Option<&str>) -> String {
    let (name, Some(date)) = (locale_name(locale), local_time(at)) else { return String::new() };
    let format = format.map(wide);
    let picture = format.as_ref().map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr()));
    wide_out(|buf| unsafe { GetDateFormatEx(ptr(&name), flags, Some(&date), picture, Some(buf), PCWSTR::null()) })
}

/// `locale` as a Windows locale name, NUL-terminated; None (the user's own locale, their
/// overrides included) when `locale` is None or unknown to this Windows.
fn locale_name(locale: Option<&str>) -> Option<Vec<u16>> {
    // Mac-style identifiers and keywords ("es_PH@rg=phzzzz") become "es-PH".
    let name = wide(&locale?.split('@').next()?.replace('_', "-"));
    // SAFETY: `name` is NUL-terminated.
    unsafe { IsValidLocaleName(PCWSTR(name.as_ptr())) }.as_bool().then_some(name)
}

/// A locale name for the Ex functions: null is the user's default locale.
fn ptr(name: &Option<Vec<u16>>) -> PCWSTR {
    name.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr()))
}

fn locale_info(name: &Option<Vec<u16>>, kind: u32) -> Option<String> {
    let text = wide_out(|buf| unsafe { GetLocaleInfoEx(ptr(name), kind, Some(buf)) });
    (!text.is_empty()).then_some(text)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The text a Win32 call writes into a buffer, its returned length counting the NUL; empty when it fails.
fn wide_out(call: impl FnOnce(&mut [u16]) -> i32) -> String {
    let mut buf = [0u16; 256];
    let n = call(&mut buf);
    if n > 1 { String::from_utf16_lossy(&buf[..n as usize - 1]) } else { String::new() }
}

// ---- the system -------------------------------------------------------------------------

/// "Windows 10.0.26100", for crash reports. RtlGetVersion tells the truth whatever the manifest says.
pub fn os_version() -> String {
    let mut info = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    // SAFETY: `info` is sized as the call expects; it can't fail.
    _ = unsafe { RtlGetVersion(&mut info) };
    format!("Windows {}.{}.{}", info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber)
}

/// GPUI's restart: it waits for this process to end, then starts the binary again with the same
/// environment (`WORSHIP_BADI_DB` included), and quits.
pub fn relaunch(cx: &mut App) -> std::io::Result<()> {
    cx.restart();
    Ok(())
}

/// Leaves opening a printed PDF to `cx.open_with_system` (the default PDF viewer).
pub fn open_print_preview(_path: &Path) -> Result<bool> {
    Ok(false)
}

pub fn speech_permitted() -> bool {
    false
}

// ---- windows --------------------------------------------------------------------------------

/// Leaves the output as GPUI opens it: borderless on the display's bounds.
// shortcut: no-op; in a Windows VM check that the output covers the whole screen, taskbar included, and stays on top of it.
pub fn cover_screen(_window: &Window) {}

// shortcut: no-op; in a Windows VM check whether a capture window can be resized off 16:9 (slides then letterbox inside it).
pub fn keep_aspect(_window: &Window) {}

// shortcut: no-op; in a Windows VM check that OBS window capture keeps moving while the capture window is fully covered.
pub fn keep_drawing(_window: &Window, _cx: &App) {}

// shortcut: no-op; in a Windows VM check that the identify-display badge opens with no title bar.
pub fn borderless(_window: &Window) {}

// ---- PDF pages ------------------------------------------------------------------------------

// shortcut: PDF slides need a Windows backend (Windows.Data.Pdf); until then the media bin refuses PDFs.
pub fn pdf_pages(_path: &Path) -> Result<u32> {
    bail!("PDF pages can't be read on this system")
}

pub fn render_pdf(_path: &Path, _fits: &[(f32, f32)], _save: &mut dyn FnMut(u32, usize, image::RgbaImage) -> Result<()>) -> Result<u32> {
    bail!("PDF pages can't be drawn on this system")
}
