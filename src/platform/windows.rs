//! Windows: the Win32 locale and time zone APIs for dates and times, Windows.Data.Pdf for PDF
//! pages. Outputs and capture windows are fixed up through window subclasses; video is src/video_windows.rs.
use super::{DateStyle, instance};
use anyhow::{Context as _, Result, anyhow, bail};
use gpui_kit::*;
use std::io::{Read as _, Write as _};
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _};
use std::path::Path;
use windows::Data::Pdf::{PdfDocument, PdfPage, PdfPageRenderOptions};
use windows::Graphics::Imaging::BitmapEncoder;
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows::UI::Color;
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_WRONG_PASSWORD, FILETIME, HANDLE, SYSTEMTIME,
};
use windows::Win32::Globalization::{
    DATE_LONGDATE, DATE_SHORTDATE, ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetLocaleInfoEx, GetTimeFormatEx,
    GetUserDefaultLocaleName, GetUserPreferredUILanguages, IsValidLocaleName, LOCALE_IMEASURE, LOCALE_SLOCALIZEDDISPLAYNAME,
    LOCALE_SMONTHDAY, LOCALE_SSHORTDATE, LOCALE_SSHORTTIME, MUI_LANGUAGE_NAME, TIME_NOSECONDS,
};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
};
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, FileTimeToSystemTime, GetDynamicTimeZoneInformation, SystemTimeToFileTime,
    SystemTimeToTzSpecificLocalTimeEx,
};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
use windows::core::{HRESULT, HSTRING, PCWSTR, PWSTR};

/// Off for good: Windows' speech recognizer needs online mode, and the app sends nothing anywhere.
pub const SPEECH: bool = false;
/// Media Foundation plays videos and audio (src/video_windows.rs). Windows N editions without the Media
/// Feature Pack lack it: the media bin then refuses each file when it can't read its length.
pub const VIDEO: bool = true;
/// The media bin's PDFs as slides (Windows.Data.Pdf: `pdf_pages`, `render_pdf`).
pub const PDF_SLIDES: bool = true;
/// HEIC pictures in the media bin: the `image` crate can't read them, and this system's decoder isn't used.
pub const HEIC: bool = false;
/// Print hand-outs as PDF (cosmic-text and krilla, `src/operator/print/pdf_portable.rs`).
pub const PRINT: bool = true;
/// The family hand-outs print in: the UI font (it has no Hangul; Malgun Gothic fills in).
pub const UI_FONT_FAMILY: &str = "Segoe UI";

/// `UI_FONT_FAMILY`'s regular, bold, italic and bold italic files, those found: a print reads only these until it
/// needs a glyph they lack.
pub fn print_font_files() -> Vec<std::path::PathBuf> {
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let dir = std::path::Path::new(&windows).join("Fonts");
    let faces = ["segoeui.ttf", "segoeuib.ttf", "segoeuii.ttf", "segoeuiz.ttf"];
    faces.map(|f| dir.join(f)).into_iter().filter(|p| p.is_file()).collect()
}

/// Keys as Ctrl+Shift+O and neutral words, not the Mac's ⌘⇧O and "this Mac".
pub const MAC_CONVENTIONS: bool = false;

/// Whether `places_windows` can be false here, so the shortcuts sheet lists the keys of a window placed by hand.
pub const BY_HAND: bool = false;

/// Whether `std::fs::copy` of a file with this metadata gives an ordinary file the app can rename and delete
/// (`db::import_media`'s fast copy); else it copies the bytes alone.
pub fn copies_plainly(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    // The copy carries the attributes: FILE_ATTRIBUTE_HIDDEN and _SYSTEM. Read-only is reset after it.
    meta.file_attributes() & (0x2 | 0x4) == 0
}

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

/// More files and sockets for the local-network server, where the system gives an app few (macOS): Windows has no such limit on files and sockets.
pub fn raise_file_limit() {}

/// The name this computer answers to as `<name>.local`: only asked on macOS, where Bonjour always answers it.
pub fn local_host_name() -> Option<String> {
    None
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

pub fn microphone_denied() -> bool {
    false
}

pub fn microphones() -> Vec<String> {
    vec![]
}

// ---- one running copy -------------------------------------------------------------------

/// Makes this process the library's one running copy, or hands `urls` to the copy already running.
/// True: carry on; what later launches send arrives on `later`: their URLs, or an empty list for a
/// plain launch (bring the window to the front; a link never takes the focus mid-service). False: the running copy has them (or can't be reached):
/// exit without touching the library, which two processes must never open.
///
/// Windows starts a new process for every clicked link and launch, and GPUI never calls
/// `on_open_urls` here. The running copy holds a named pipe per user and library; it is local
/// only (`PIPE_REJECT_REMOTE_CLIENTS`), not network access. Its default DACL lets other users
/// read but not write, so only this user's launches (and administrators) can send to it.
pub fn claim_instance(library: &Path, urls: &[String], later: futures::channel::mpsc::UnboundedSender<Vec<String>>) -> bool {
    let library = std::path::absolute(library).unwrap_or_else(|_| library.to_path_buf());
    let key = library.to_string_lossy().to_lowercase();
    let name = format!(r"\\.\pipe\{}", instance::instance_name(&std::env::var("USERNAME").unwrap_or_default(), Path::new(&key)));
    // Twice more if the running copy quits between our two tries.
    for _ in 0..3 {
        match create_pipe(&name) {
            Ok(pipe) => {
                std::thread::spawn(move || listen(pipe, later));
                return true;
            }
            // Another process has the name: the running copy.
            Err(e) if [ERROR_ACCESS_DENIED.0, ERROR_PIPE_BUSY.0].contains(&(e.raw_os_error().unwrap_or(0) as u32)) => {}
            Err(e) => {
                log::error!("can't check for a running copy, starting anyway: {e}");
                return true;
            }
        }
        match send_to_running(&name, urls) {
            Ok(()) => return false,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                log::error!("another copy has this library open but can't be reached: {e}");
                return false;
            }
        }
    }
    log::error!("another copy keeps starting and quitting on this library");
    false
}

/// The pipe's only instance; fails while any process holds the name.
fn create_pipe(name: &str) -> std::io::Result<std::fs::File> {
    let name = wide(name);
    let (open, mode) = (PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS);
    // SAFETY: `name` is NUL-terminated; no security attributes = the default DACL (see `claim_instance`).
    let pipe = unsafe { CreateNamedPipeW(PCWSTR(name.as_ptr()), open, mode, 1, 0, instance::MESSAGE_MAX as u32, 0, None) };
    if pipe.is_invalid() {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: a fresh handle that only this File owns.
    Ok(unsafe { std::fs::File::from_raw_handle(pipe.0) })
}

/// Serves later launches one at a time, for as long as the app runs. Never returns: dropping
/// the pipe would free the name and let another copy open the library.
fn listen(pipe: std::fs::File, later: futures::channel::mpsc::UnboundedSender<Vec<String>>) -> ! {
    let handle = HANDLE(pipe.as_raw_handle());
    loop {
        // SAFETY: `handle` is our pipe, open for the life of this loop.
        // A launch that connected before this call is already connected.
        if let Err(e) = unsafe { ConnectNamedPipe(handle, None) }
            && e.code() != ERROR_PIPE_CONNECTED.to_hresult()
        {
            log::error!("the pipe for later launches failed: {e}");
            // SAFETY: as above.
            _ = unsafe { DisconnectNamedPipe(handle) };
            std::thread::sleep(std::time::Duration::from_secs(1));
            continue;
        }
        let mut message = Vec::new();
        let read = (&pipe).take(instance::MESSAGE_MAX as u64 + 1).read_to_end(&mut message);
        // SAFETY: as above.
        _ = unsafe { DisconnectNamedPipe(handle) };
        match read.ok().and_then(|_| instance::decode_message(&message)) {
            Some(urls) => _ = later.unbounded_send(urls),
            None => log::error!("ignored what another launch sent: unreadable or over {} bytes", instance::MESSAGE_MAX),
        }
    }
}

/// Hands `urls` to the running copy and lets it take the foreground. NotFound: it has just quit.
fn send_to_running(name: &str, urls: &[String]) -> std::io::Result<()> {
    let mut pipe = loop {
        match std::fs::OpenOptions::new().write(true).open(name) {
            // Another launch is talking to it: wait our turn.
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) => {
                // SAFETY: a NUL-terminated name.
                if !unsafe { WaitNamedPipeW(PCWSTR(wide(name).as_ptr()), 5000) }.as_bool() {
                    return Err(std::io::Error::last_os_error());
                }
            }
            opened => break opened?,
        }
    };
    let (mut server, mut theirs, mut ours) = (0, 0, 0);
    // SAFETY: `pipe` is open; the out-pointers are live u32s.
    unsafe {
        GetNamedPipeServerProcessId(HANDLE(pipe.as_raw_handle()), &mut server)?;
        ProcessIdToSessionId(server, &mut theirs)?;
        ProcessIdToSessionId(std::process::id(), &mut ours)?;
    }
    // Same user, another session (or a stranger squatting the name): send it nothing.
    if theirs != ours {
        return Err(std::io::Error::other(format!("it runs in another Windows session ({theirs})")));
    }
    // The user just launched us, so we may hand the foreground on (GPUI's `activate` needs it).
    // SAFETY: a plain process id.
    _ = unsafe { AllowSetForegroundWindow(server) };
    pipe.write_all(&instance::encode_message(urls))?;
    // FlushFileBuffers: returns once the running copy has read it all.
    pipe.sync_all()
}

// ---- windows --------------------------------------------------------------------------------
//
// GPUI owns each window's procedure. Where a window needs an answer GPUI doesn't give, a comctl32
// subclass (`SetWindowSubclass`) sees the message first and hands every other one on unchanged;
// GPUI's procedure is never replaced. Rejected: replacing GWLP_WNDPROC (GPUI's state hangs off
// it), and snapping the size after GPUI's resize callback (the window would jump while dragged).

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetClientRect, GetWindowLongPtrW, GetWindowRect, HWND_TOPMOST, MA_NOACTIVATE, PostMessageW,
    RemovePropW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos,
    WM_APP, WM_MOUSEACTIVATE, WM_NCDESTROY, WM_SIZING, WMSZ_BOTTOM, WMSZ_TOP, WMSZ_TOPLEFT, WMSZ_TOPRIGHT,
    WS_CAPTION, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
};

/// Subclass ids, one per tweak, and the messages `cover_screen` and `borderless` post to themselves.
const COVER: usize = 1;
const ASPECT: usize = 2;
const BADGE: usize = 3;
const WM_COVER: u32 = WM_APP + 0x57;
const WM_FIT: u32 = WM_APP + 0x58;

/// The HWND behind a GPUI window.
fn hwnd(window: &Window) -> Option<HWND> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else { return None };
    Some(HWND(handle.hwnd.get() as *mut _))
}

/// Whether the app puts a projection window over a chosen display itself. Always here: Win32 places it.
pub fn places_windows(_cx: &App) -> bool {
    true
}

/// The options as they are: a `PopUp` that `cover_screen` or `borderless` fixes once it opens.
pub fn overlay(options: WindowOptions, _cover: bool, _cx: &App) -> WindowOptions {
    options
}

/// The primary monitor, which outputs never cover by default.
pub fn primary_display(cx: &App) -> Option<std::rc::Rc<dyn PlatformDisplay>> {
    cx.primary_display()
}

/// Stretches an output or stage window over its whole monitor, taskbar included, above the taskbar,
/// and keeps clicks from giving it the focus. GPUI opens it as a topmost pop-up but (checked on a
/// 125% operator screen and a 100% projector) at the size scaled for the operator's DPI, 1536×864 of
/// 1920×1080, with a caption-style frame and its NonRudeHWND mark, which keeps the taskbar above it.
/// The work is posted: a resize while GPUI builds or updates the window is lost on GPUI's side.
pub fn cover_screen(window: &Window) {
    let Some(hwnd) = hwnd(window) else { return };
    // SAFETY: a live window of this thread; the subclass is removed on WM_NCDESTROY.
    unsafe {
        _ = SetWindowSubclass(hwnd, Some(cover_proc), COVER, 0);
        if let Err(e) = PostMessageW(Some(hwnd), WM_COVER, WPARAM(0), LPARAM(0)) {
            log::error!("can't cover the screen: {e}");
        }
    }
}

unsafe extern "system" fn cover_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, id: usize, _: usize) -> LRESULT {
    match msg {
        WM_COVER => {
            cover(hwnd);
            LRESULT(0)
        }
        // A non-activating panel like the Mac's: a click on the projector leaves the operator's focus alone.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => {
            if msg == WM_NCDESTROY {
                // SAFETY: our own subclass on the window being destroyed.
                _ = unsafe { RemoveWindowSubclass(hwnd, Some(cover_proc), id) };
            }
            // SAFETY: hands the message on to GPUI's procedure.
            unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
        }
    }
}

/// Frameless, unmarked and topmost over the monitor the window is on (GPUI opened it there).
fn cover(hwnd: HWND) {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: a live window of this thread; `info` is a sized MONITORINFO.
    unsafe {
        if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool() {
            return;
        }
        // Without a caption or frame GPUI's WM_NCCALCSIZE leaves no border: the picture is the whole window.
        let frame = (WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX).0 as isize;
        SetWindowLongPtrW(hwnd, GWL_STYLE, GetWindowLongPtrW(hwnd, GWL_STYLE) & !frame);
        // Unmarked, a window over a whole monitor counts as fullscreen and the taskbar steps aside.
        _ = RemovePropW(hwnd, windows::core::w!("NonRudeHWND"));
        let r = info.rcMonitor;
        let flags = SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_NOOWNERZORDER;
        if let Err(e) = SetWindowPos(hwnd, Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, flags) {
            log::error!("can't cover the screen: {e}");
        }
    }
}

/// Keeps a capture window's picture 16:9 while it is resized by its edges (WM_SIZING). Maximized it
/// fills the screen, and the slides letterbox inside it.
pub fn keep_aspect(window: &Window) {
    if let Some(hwnd) = hwnd(window) {
        // SAFETY: a live window of this thread; the subclass is removed on WM_NCDESTROY.
        _ = unsafe { SetWindowSubclass(hwnd, Some(aspect_proc), ASPECT, 0) };
    }
}

unsafe extern "system" fn aspect_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, id: usize, _: usize) -> LRESULT {
    if msg == WM_SIZING {
        let (mut outer, mut client) = (RECT::default(), RECT::default());
        // SAFETY: a live window; WM_SIZING's lparam is the RECT being dragged, ours to change.
        unsafe {
            if GetWindowRect(hwnd, &mut outer).is_ok() && GetClientRect(hwnd, &mut client).is_ok() {
                let frame = (outer.right - outer.left - client.right, outer.bottom - outer.top - client.bottom);
                let drag = &mut *(lparam.0 as *mut RECT);
                *drag = aspect_rect(wparam.0 as u32, *drag, frame);
                return LRESULT(1);
            }
        }
    }
    if msg == WM_NCDESTROY {
        // SAFETY: our own subclass on the window being destroyed.
        _ = unsafe { RemoveWindowSubclass(hwnd, Some(aspect_proc), id) };
    }
    // SAFETY: hands the message on to GPUI's procedure.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// The window rect `drag` (being dragged by `edge`, a WMSZ_ value) changed so its client area, the
/// rect less `frame` (width, height), is 16:9: a top or bottom edge sets the width, anything else
/// the height, on the side being dragged.
fn aspect_rect(edge: u32, mut drag: RECT, frame: (i32, i32)) -> RECT {
    let (width, height) = (drag.right - drag.left - frame.0, drag.bottom - drag.top - frame.1);
    let fit = |n: i32, num: i32, den: i32| (n as f32 * num as f32 / den as f32).round() as i32;
    match edge {
        WMSZ_TOP | WMSZ_BOTTOM => drag.right = drag.left + frame.0 + fit(height, 16, 9),
        WMSZ_TOPLEFT | WMSZ_TOPRIGHT => drag.top = drag.bottom - frame.1 - fit(width, 9, 16),
        _ => drag.bottom = drag.top + frame.1 + fit(width, 9, 16),
    }
    drag
}

/// Nothing to do: GPUI's Windows backend reports a covered window as visible (Windows has no
/// occlusion event) and keeps presenting its frames. Checked by PrintWindow (PW_RENDERFULLCONTENT,
/// what window capture reads) of a capture window fully under the operator's: each slide change
/// and the frames of its fade arrived. OBS itself was not run.
pub fn keep_drawing<T: 'static>(
    _window: &Window,
    _cx: &mut App,
    _source: &Entity<T>,
    _busy: impl Fn(&T, std::time::Duration, &App) -> bool + 'static,
) {
}

/// Keeps the displays awake, and the PC from idle sleep, while it lives: an output shows the service, and a slide can
/// stand still for a whole sermon. Made and dropped on the main thread, whose execution state it sets; Windows clears
/// it when the app quits.
pub struct DisplayAwake;

impl DisplayAwake {
    pub fn new() -> Self {
        // SAFETY: plain Win32 call; ES_CONTINUOUS holds the state until the next call on this thread.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED) };
        DisplayAwake
    }
}

impl Drop for DisplayAwake {
    fn drop(&mut self) {
        // SAFETY: plain Win32 call; back to the system's own timers.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

/// Sizes a badge to `size` (logical px of its own monitor) and centres it there. GPUI already hides a
/// pop-up's caption (WM_NCCALCSIZE) and its Windows 11 border, so it has no title bar or frame. But on
/// a monitor of another scale than the operator's GPUI sizes it for the operator's DPI (350×191 for
/// 440×240 at 100% beside 125%), and Windows keeps only its left edge. Posted, like `cover_screen`;
/// a badge already right (the operator's monitor) is left alone.
pub fn borderless(window: &Window, size: Size<Pixels>) {
    let Some(hwnd) = hwnd(window) else { return };
    let (width, height) = (f32::from(size.width).round() as usize, f32::from(size.height).round() as isize);
    // SAFETY: a live window of this thread; the subclass is removed on WM_NCDESTROY.
    unsafe {
        _ = SetWindowSubclass(hwnd, Some(badge_proc), BADGE, 0);
        if let Err(e) = PostMessageW(Some(hwnd), WM_FIT, WPARAM(width), LPARAM(height)) {
            log::error!("can't size the badge: {e}");
        }
    }
}

unsafe extern "system" fn badge_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, id: usize, _: usize) -> LRESULT {
    if msg == WM_FIT {
        fit_centred(hwnd, wparam.0 as i32, lparam.0 as i32);
        return LRESULT(0);
    }
    if msg == WM_NCDESTROY {
        // SAFETY: our own subclass on the window being destroyed.
        _ = unsafe { RemoveWindowSubclass(hwnd, Some(badge_proc), id) };
    }
    // SAFETY: hands the message on to GPUI's procedure.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Gives the window a client area of `width`×`height` logical px at its monitor's DPI, centred on that
/// monitor, keeping its frame (the sides and bottom GPUI's WM_NCCALCSIZE leaves). No-op when it already is.
fn fit_centred(hwnd: HWND, width: i32, height: i32) {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (mut outer, mut client, mut origin) = (RECT::default(), RECT::default(), POINT::default());
    // SAFETY: a live window of this thread; the out-pointers are live locals.
    unsafe {
        if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool()
            || GetWindowRect(hwnd, &mut outer).is_err()
            || GetClientRect(hwnd, &mut client).is_err()
            || !ClientToScreen(hwnd, &mut origin).as_bool()
        {
            return;
        }
        let dpi = GetDpiForWindow(hwnd) as i32;
        let (w, h) = ((width * dpi + 48) / 96, (height * dpi + 48) / 96);
        let m = info.rcMonitor;
        let (left, top) = (m.left + (m.right - m.left - w) / 2, m.top + (m.bottom - m.top - h) / 2);
        if (client.right - w).abs() <= 1 && (client.bottom - h).abs() <= 1 && (origin.x - left).abs() <= 1 && (origin.y - top).abs() <= 1 {
            return;
        }
        // The frame around the client area, per side.
        let (frame_left, frame_top) = (origin.x - outer.left, origin.y - outer.top);
        let (frame_w, frame_h) = (outer.right - outer.left - client.right, outer.bottom - outer.top - client.bottom);
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        if let Err(e) = SetWindowPos(hwnd, None, left - frame_left, top - frame_top, w + frame_w, h + frame_h, flags) {
            log::error!("can't size the badge: {e}");
        }
    }
}

// ---- PDF pages ------------------------------------------------------------------------------
//
// Windows.Data.Pdf is WinRT, and its calls are async: `join` blocks the calling thread until each
// is done. Blocking is fine in the multithreaded apartment, and GPUI's background threads (pool
// threads that never initialize COM) are in it: windows-rs joins the process to the MTA
// (CoIncrementMTAUsage) the first time it finds a thread without COM. The UI thread is a
// single-threaded apartment (OLE) that must not block on WinRT, and package import probes PDFs
// there, so `pdf_pages` opens the file on a thread of its own; `render_pdf` only ever runs on a
// background thread (`media::cached_pages`).
// Checked on Windows 11 with hand-written PDFs (`media` tests): a file with a user password fails to
// load with ERROR_WRONG_PASSWORD; `Size` is the crop box in DIPs (a 400 pt side is 533.3), turned by
// `Rotation`; the bitmap is exactly the destination width and height, stretched if their ratio isn't
// the page's, times the system DPI's scale (the PNG says 120 dpi at 125%), so `render_page` checks it.

/// The number of pages of the PDF at `path`. Blocks: call it off the main thread when you can.
pub fn pdf_pages(path: &Path) -> Result<u32> {
    std::thread::scope(|s| s.spawn(|| Ok(open_pdf(path)?.PageCount()?)).join())
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// Renders every page of the PDF at `path` as large as fits each of `fits` (px), on white paper,
/// turned as the PDF says, and hands each to `save` with its page number (from 1) and the index
/// of its fit. Returns the number of pages. Never call it on the UI thread (see above).
pub fn render_pdf(path: &Path, fits: &[(f32, f32)], save: &mut dyn FnMut(u32, usize, image::RgbaImage) -> Result<()>) -> Result<u32> {
    let doc = open_pdf(path)?;
    let n = doc.PageCount()?;
    if n == 0 {
        bail!("it has no pages");
    }
    let mut zoom = 1.;
    for index in 0..n {
        let page = doc.GetPage(index).with_context(|| format!("no page {}", index + 1))?;
        for (ix, &fit) in fits.iter().enumerate() {
            save(index + 1, ix, render_page(&page, fit, &mut zoom)?)?;
        }
    }
    Ok(n)
}

fn open_pdf(path: &Path) -> Result<PdfDocument> {
    // WinRT takes whole paths only.
    let path = std::path::absolute(path)?;
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_path()))?
        .join()
        .with_context(|| format!("can't open {}", path.display()))?;
    PdfDocument::LoadFromFileAsync(&file)?.join().map_err(|e| match e.code() == HRESULT::from_win32(ERROR_WRONG_PASSWORD.0) {
        true => anyhow!("{} is locked with a password", path.display()),
        false => anyhow!("can't open {} as a PDF: {e}", path.display()),
    })
}

/// `page` as large as fits `fit` (px), on white paper, turned as the PDF says. `zoom` is how many
/// pixels the renderer draws per pixel asked for, learnt from the bitmaps it hands back (1 to start).
fn render_page(page: &PdfPage, fit: (f32, f32), zoom: &mut f64) -> Result<image::RgbaImage> {
    // In DIPs (1/96 in), from the crop box, turned by the page's rotation.
    let size = page.Size()?;
    let (pw, ph) = (f64::from(size.Width), f64::from(size.Height));
    if pw <= 0. || ph <= 0. {
        bail!("a page has no size");
    }
    let scale = (f64::from(fit.0) / pw).min(f64::from(fit.1) / ph);
    let (w, h) = ((pw * scale).round().max(1.) as u32, (ph * scale).round().max(1.) as u32);
    // The destination size is in DIPs too: the renderer multiplies it by the system DPI's scale
    // (1.25 at 125%, whatever the thread's DPI awareness), so ask for less and check what came back.
    let ask = |zoom: f64| ((f64::from(w) / zoom).round().max(1.) as u32, (f64::from(h) / zoom).round().max(1.) as u32);
    let (mut aw, mut ah) = ask(*zoom);
    let mut bitmap = render_at(page, aw, ah)?;
    // More than rounding's pixel off: the scale is new (the first page). Measured on the longer side.
    if bitmap.width().abs_diff(w) > 1 || bitmap.height().abs_diff(h) > 1 {
        let (got, asked) = if aw >= ah { (bitmap.width(), aw) } else { (bitmap.height(), ah) };
        *zoom = f64::from(got) / f64::from(asked);
        (aw, ah) = ask(*zoom);
        bitmap = render_at(page, aw, ah)?;
    }
    // A scale that doesn't divide the size leaves it a pixel off: never stretched more than that.
    if bitmap.dimensions() != (w, h) {
        bitmap = image::imageops::resize(&bitmap, w, h, image::imageops::FilterType::Triangle);
    }
    Ok(bitmap)
}

/// `page` rendered at `w` x `h` DIPs, stretched to that, on white paper.
fn render_at(page: &PdfPage, w: u32, h: u32) -> Result<image::RgbaImage> {
    let options = PdfPageRenderOptions::new()?;
    options.SetDestinationWidth(w)?;
    options.SetDestinationHeight(h)?;
    options.SetBackgroundColor(Color { A: 255, R: 255, G: 255, B: 255 })?;
    // The PDF's own colours, even under a high-contrast theme.
    options.SetIsIgnoringHighContrast(true)?;
    // Rendered as a BMP into memory, then read: the default PNG cost a deflate and an inflate a page.
    options.SetBitmapEncoderId(BitmapEncoder::BmpEncoderId()?)?;
    let stream = InMemoryRandomAccessStream::new()?;
    page.RenderWithOptionsToStreamAsync(&stream, &options)?.join()?;
    let len = u32::try_from(stream.Size()?).context("page image too large")?;
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    reader.LoadAsync(len)?.join()?;
    let mut bmp = vec![0u8; len as usize];
    reader.ReadBytes(&mut bmp)?;
    Ok(image::load_from_memory_with_format(&bmp, image::ImageFormat::Bmp)?.into_rgba8())
}

/// Pictures the `image` crate can't read: none here (`HEIC`).
pub fn read_picture(path: &Path) -> Result<image::RgbaImage> {
    anyhow::bail!("{} isn't a picture this system can read", path.display())
}

#[cfg(test)]
mod tests {
    // Named imports, not `super::*`: gpui_kit's glob would bring a `test` attribute over the standard one.
    use super::aspect_rect;
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{WMSZ_BOTTOM, WMSZ_BOTTOMRIGHT, WMSZ_LEFT, WMSZ_RIGHT, WMSZ_TOPLEFT};

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn dragged_capture_window_keeps_16_9() {
        // A 16-px frame around the sides and bottom, 39 px of caption: (16, 47).
        let frame = (16, 47);
        let size = |r: RECT| (r.right - r.left - frame.0, r.bottom - r.top - frame.1);
        // Wider by the right edge or a corner: taller below, the top stays.
        let r = aspect_rect(WMSZ_RIGHT, rect(100, 100, 100 + 1600 + 16, 100 + 500), frame);
        assert_eq!((r.top, size(r)), (100, (1600, 900)));
        assert_eq!(size(aspect_rect(WMSZ_BOTTOMRIGHT, rect(0, 0, 976, 100), frame)), (960, 540));
        assert_eq!(aspect_rect(WMSZ_LEFT, rect(-50, 0, 926, 100), frame).left, -50);
        // Taller by the bottom edge: wider to the right.
        let r = aspect_rect(WMSZ_BOTTOM, rect(10, 20, 30, 20 + 720 + 47), frame);
        assert_eq!((r.left, size(r)), (10, (1280, 720)));
        // By a top corner: the top moves, the bottom stays.
        let r = aspect_rect(WMSZ_TOPLEFT, rect(0, 0, 640 + 16, 1000), frame);
        assert_eq!((r.bottom, size(r)), (1000, (640, 360)));
    }
}
