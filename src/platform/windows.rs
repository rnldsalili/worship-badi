use super::{DateStyle, instance};
use anyhow::{Context as _, Result, anyhow, bail};
use gpui_kit::*;
use std::io::{Read as _, Write as _};
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _};
use std::path::{Path, PathBuf};
use windows::Data::Pdf::{PdfDocument, PdfPage, PdfPageRenderOptions};
use windows::Graphics::Imaging::BitmapEncoder;
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows::UI::Color;
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
    ERROR_PIPE_NOT_CONNECTED, ERROR_WRONG_PASSWORD, FILETIME, HANDLE, SYSTEMTIME,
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
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, PROCESS_SYNCHRONIZE, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, FileTimeToSystemTime, GetDynamicTimeZoneInformation, SystemTimeToFileTime,
    SystemTimeToTzSpecificLocalTimeEx,
};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, GetSystemMetrics, InSendMessage, SM_SHUTTINGDOWN};
use windows::core::{HRESULT, HSTRING, PCWSTR, PWSTR};

/// Off for good: Windows' speech recognizer needs online mode, and the app sends nothing anywhere.
pub const SPEECH: bool = false;
/// Media Foundation plays videos and audio (src/video_windows.rs). Windows N editions without the Media
/// Feature Pack lack it: the media bin then refuses each file when it can't read its length.
pub const VIDEO: bool = true;
pub const PDF_SLIDES: bool = true;
pub const HEIC: bool = false;
pub const PRINT: bool = true;
/// The family hand-outs print in: the UI font (it has no Hangul; Malgun Gothic fills in).
pub const UI_FONT_FAMILY: &str = "Segoe UI";

pub fn print_font_files() -> Vec<std::path::PathBuf> {
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let dir = std::path::Path::new(&windows).join("Fonts");
    let faces = ["segoeui.ttf", "segoeuib.ttf", "segoeuii.ttf", "segoeuiz.ttf"];
    faces.map(|f| dir.join(f)).into_iter().filter(|p| p.is_file()).collect()
}

/// Under *Transition*, naming the system's own setting for less movement.
pub const TRANSITION_NOTE: &str = tk!("Rise brings in the lines one after another. If Animation effects is off in Windows settings, every style becomes a simple fade.");
pub const MAC_CONVENTIONS: bool = false;
pub fn main_button_first() -> bool {
    true
}
/// The look draws minimise, maximise and close as this system does; elsewhere the system or the kit draws them.
pub const DRAWS_WINDOW_BUTTONS: bool = true;

pub const BY_HAND: bool = false;

pub fn copies_plainly(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    // The copy carries the attributes: FILE_ATTRIBUTE_HIDDEN and _SYSTEM. Read-only is reset after it.
    meta.file_attributes() & (0x2 | 0x4) == 0
}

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

pub fn locale_id() -> String {
    let mut buf = [0u16; 128];
    // SAFETY: writes at most the buffer's length.
    let n = unsafe { GetUserDefaultLocaleName(&mut buf) };
    if n > 1 { String::from_utf16_lossy(&buf[..n as usize - 1]) } else { "en-US".into() }
}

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

/// Windows has short and long dates: medium is short.
pub fn date(at: f64, style: DateStyle, locale: Option<&str>) -> String {
    let flags = if style == DateStyle::Medium { DATE_SHORTDATE } else { DATE_LONGDATE };
    format_date(at, flags, None, locale)
}

/// Windows has no skeletons, so the weekday leads the locale's month and day, or its short date with the year.
pub fn weekday_date(at: f64, with_year: bool, locale: Option<&str>) -> String {
    let name = locale_name(locale);
    let pattern = locale_info(&name, if with_year { LOCALE_SSHORTDATE } else { LOCALE_SMONTHDAY }).unwrap_or_default();
    format_date(at, ENUM_DATE_FORMATS_FLAGS(0), Some(&format!("ddd {}", pattern.replace("MMMM", "MMM"))), locale)
}

pub fn short_time(at: f64, locale: Option<&str>) -> String {
    let (name, Some(time)) = (locale_name(locale), local_time(at)) else { return String::new() };
    wide_out(|buf| unsafe { GetTimeFormatEx(ptr(&name), TIME_NOSECONDS, Some(&time), PCWSTR::null(), Some(buf)) })
}

pub fn twelve_hour(locale: Option<&str>) -> bool {
    let pattern = locale_info(&locale_name(locale), LOCALE_SSHORTTIME).unwrap_or_default();
    // Quoted parts are literal text.
    pattern.split('\'').step_by(2).any(|part| part.contains('t'))
}

pub fn uses_metric() -> bool {
    locale_info(&None, LOCALE_IMEASURE).as_deref() != Some("1")
}

pub fn language_name(tag: &str) -> String {
    locale_info(&Some(wide(tag)), LOCALE_SLOCALIZEDDISPLAYNAME).unwrap_or_else(|| tag.to_string())
}

/// Seconds from 1601-01-01 (FILETIME's start) to 1970-01-01.
const EPOCH_1601: i64 = 11_644_473_600;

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

/// NUL-terminated; None (the user's own locale, their overrides included) when `locale` is None or unknown here.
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

/// RtlGetVersion tells the truth whatever the manifest says.
pub fn os_version() -> String {
    let mut info = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    // SAFETY: `info` is sized as the call expects; it can't fail.
    _ = unsafe { RtlGetVersion(&mut info) };
    format!("Windows {}.{}.{}", info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber)
}

pub fn raise_file_limit() {}

pub fn local_host_name() -> Option<String> {
    None
}

const AFTER: &str = "--after";

/// The next copy waits for this one to end (`wait_for_the_one_before`) and gets its environment (`WORSHIP_BADI_DB`).
/// Not GPUI's restart: it goes through a script shell, and says only in the log that it couldn't start.
pub fn relaunch(cx: &mut App) -> std::io::Result<()> {
    let mut next = std::process::Command::new(std::env::current_exe()?);
    next.args([AFTER, &std::process::id().to_string()]);
    // On another thread: starting a process may handle this thread's window messages, and GPUI is in the middle of one.
    let next = std::thread::spawn(move || next.spawn()).join().map_err(|_| std::io::Error::other("the thread starting it panicked"))??;
    // Else it opens behind the window that comes to the front as ours close. SAFETY: a plain process id.
    _ = unsafe { AllowSetForegroundWindow(next.id()) };
    crate::quit(cx);
    Ok(())
}

pub fn wait_for_the_one_before() {
    let mut args = std::env::args_os().skip_while(|arg| arg != AFTER).skip(1);
    let Some(pid) = args.next().and_then(|pid| pid.to_str()?.parse().ok()) else { return };
    // `claim_instance` knows what to do with one still running.
    wait_for_end(pid);
}

/// Not for ever: it may hang.
fn wait_for_end(pid: u32) {
    // SAFETY: the handle is this call's own, closed once. A process already gone can't be opened, which is as good.
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(process, 60_000);
            _ = CloseHandle(process);
        }
    }
}

/// `soffice.exe`, not `soffice.com`: the second is for a console.
pub fn find_office() -> Option<PathBuf> {
    let folders = ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"].into_iter().filter_map(std::env::var_os);
    let programs = folders.map(|dir| Path::new(&dir).join("LibreOffice").join("program")).chain(registered_offices());
    programs.map(|dir| dir.join("soffice.exe")).find(|file| file.is_absolute() && file.is_file())
}

/// The folder each installer wrote down, for one installed elsewhere.
fn registered_offices() -> impl Iterator<Item = PathBuf> {
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY, RRF_SUBKEY_WOW6464KEY, RegGetValueW,
    };
    use windows::core::w;
    let views = [RRF_SUBKEY_WOW6464KEY, RRF_SUBKEY_WOW6432KEY];
    [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER].into_iter().flat_map(move |root| views.map(|view| (root, view))).filter_map(|(root, view)| {
        let mut path = [0u16; 1024];
        let mut bytes = size_of_val(&path) as u32;
        // SAFETY: it writes at most `bytes` bytes into `path`, and ends the text with a NUL.
        let read = unsafe {
            let (key, buffer) = (w!("SOFTWARE\\LibreOffice\\UNO\\InstallPath"), Some(path.as_mut_ptr().cast()));
            RegGetValueW(root, key, None, RRF_RT_REG_SZ | view, None, buffer, Some(&mut bytes))
        };
        read.is_ok().then(|| String::from_utf16_lossy(&path).trim_end_matches('\0').into())
    })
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

/// At a sign-out, a shutdown or an update, GPUI calls `exit` as soon as its quit handlers are done (`WM_ENDSESSION`), and
/// `main` never gets to `end_process`. An update shows only in that the app quits while it answers another process's
/// message.
pub fn finish_quit() {
    // SAFETY: both only ask, about this thread and the session.
    if unsafe { InSendMessage().as_bool() || GetSystemMetrics(SM_SHUTTINGDOWN) != 0 } {
        end_process();
    }
}

/// Ends the process at once, as a success. A normal exit may never finish once Windows.Data.Pdf has drawn a page: while
/// it is being unloaded that library creates a Direct3D device, and Intel's driver hangs there. Nothing runs after this,
/// so everything must be saved.
pub fn end_process() {
    super::powerpoint::finish();
    // SAFETY: the pseudo-handle of this process, which needs no closing.
    if let Err(e) = unsafe { TerminateProcess(GetCurrentProcess(), 0) } {
        log::error!("can't end the process at once: {e}");
    }
}

/// False: the running copy has `urls` (or can't be reached), so exit without touching the library, which two processes
/// must never open. An empty list on `later` asks for the window; a link never takes the focus mid-service.
/// Windows starts a process for every clicked link, and GPUI never calls `on_open_urls` here. The pipe is local only
/// (`PIPE_REJECT_REMOTE_CLIENTS`), and its default DACL lets other users read but not write.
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

/// Never returns: dropping the pipe would free the name and let another copy open the library.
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
        // The app is quitting. Left unread, that launch waits for this process to end, then opens the app itself.
        while later.is_closed() {
            std::thread::park();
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

/// NotFound: the running copy has just quit.
fn send_to_running(name: &str, urls: &[String]) -> std::io::Result<()> {
    let mut pipe = loop {
        match std::fs::OpenOptions::new().write(true).open(name) {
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
    // FlushFileBuffers: returns once the running copy has read it all, or fails as one that was quitting ends.
    match pipe.write_all(&instance::encode_message(urls)).and_then(|()| pipe.sync_all()) {
        Err(e) if [ERROR_BROKEN_PIPE, ERROR_NO_DATA, ERROR_PIPE_NOT_CONNECTED].iter().any(|gone| e.raw_os_error() == Some(gone.0 as i32)) => {
            // Its pipe may close before its library.
            wait_for_end(server);
            Err(std::io::ErrorKind::NotFound.into())
        }
        sent => sent,
    }
}

// GPUI owns each window's procedure. Where a window needs an answer GPUI doesn't give, a comctl32
// subclass (`SetWindowSubclass`) sees the message first and hands every other one on unchanged;
// GPUI's procedure is never replaced. Rejected: replacing GWLP_WNDPROC (GPUI's state hangs off
// it), and snapping the size after GPUI's resize callback (the window would jump while dragged).

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    EnableMenuItem, GWL_STYLE, GetClientRect, GetSystemMenu, GetWindowLongPtrW, GetWindowRect, HWND_TOPMOST, IsZoomed,
    MA_NOACTIVATE, MF_BYCOMMAND, MF_ENABLED, MF_GRAYED, PostMessageW, RemovePropW, SC_CLOSE, SC_KEYMENU, SC_MAXIMIZE, SC_MINIMIZE, SC_MOVE,
    SC_RESTORE, SC_SIZE, SM_CYCAPTION, TPM_RETURNCMD, TrackPopupMenu, WM_SETTINGCHANGE, WM_SYSCOMMAND, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos,
    WM_APP, WM_MOUSEACTIVATE, WM_NCDESTROY, WM_SIZING, WMSZ_BOTTOM, WMSZ_TOP, WMSZ_TOPLEFT, WMSZ_TOPRIGHT,
    WS_CAPTION, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
};

const COVER: usize = 1;
const ASPECT: usize = 2;
const BADGE: usize = 3;
const DARK: usize = 4;
const MENU: usize = 5;
const WM_COVER: u32 = WM_APP + 0x57;
const WM_FIT: u32 = WM_APP + 0x58;

fn hwnd(window: &Window) -> Option<HWND> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else { return None };
    Some(HWND(handle.hwnd.get() as *mut _))
}

/// The person asked the system for more contrast or less see-through: the look then draws solid panels.
pub fn wants_solid() -> bool {
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows::Win32::UI::WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
    let mut contrast = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    // SAFETY: SPI_GETHIGHCONTRAST writes one HIGHCONTRASTW, of the size it states, into `contrast`.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            Some((&raw mut contrast).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_ok() && contrast.dwFlags.contains(HCF_HIGHCONTRASTON)
}

/// How much larger than usual the system draws text.
pub fn text_scale(_cx: &App) -> f32 {
    let scale = windows::UI::ViewManagement::UISettings::new().and_then(|settings| settings.TextScaleFactor());
    scale.map_or(1., |scale| scale as f32)
}

pub fn enter_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_RETURN};
    // The high bit: down now.
    unsafe { GetAsyncKeyState(i32::from(VK_RETURN.0)) < 0 }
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

/// GPUI opens it as a topmost pop-up, but sized for the operator's DPI (1536×864 of 1920×1080 beside a 125% screen),
/// with a caption-style frame and its NonRudeHWND mark, which keeps the taskbar above it. Posted: GPUI loses a resize
/// made while it builds or updates the window.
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

/// An output or the stage: a dark title bar, whatever the system's look, for a dark booth.
pub fn audience_window(window: &Window) {
    let Some(hwnd) = hwnd(window) else { return };
    darken(hwnd);
    // SAFETY: a live window of this thread; the subclass is removed on WM_NCDESTROY.
    _ = unsafe { SetWindowSubclass(hwnd, Some(dark_proc), DARK, 0) };
}

fn darken(hwnd: HWND) {
    let on = windows::core::BOOL(1);
    // SAFETY: `on` outlives the call, with its size. A Windows that lacks the attribute refuses it.
    _ = unsafe { DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const on).cast(), size_of_val(&on) as u32) };
}

unsafe extern "system" fn dark_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, id: usize, _: usize) -> LRESULT {
    if msg == WM_NCDESTROY {
        // SAFETY: the subclass set in `audience_window`.
        _ = unsafe { RemoveWindowSubclass(hwnd, Some(dark_proc), id) };
    }
    // SAFETY: hands the message on to GPUI's procedure.
    let done = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
    // GPUI gives the title bar the system's look when that changes.
    if msg == WM_SETTINGCHANGE {
        darken(hwnd);
    }
    done
}

/// Alt+Space: Windows' own handling keeps the window in menu mode after the Esc that closes the menu, and the next key
/// is lost. Shown by hand, one Esc ends it.
pub fn mend_window_menu(window: &Window) {
    if let Some(hwnd) = hwnd(window) {
        // SAFETY: a live window of this thread; the subclass is removed on WM_NCDESTROY.
        _ = unsafe { SetWindowSubclass(hwnd, Some(menu_proc), MENU, 0) };
    }
}

unsafe extern "system" fn menu_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, id: usize, _: usize) -> LRESULT {
    // The low four bits are the system's own.
    if msg == WM_SYSCOMMAND && wparam.0 as u32 & 0xfff0 == SC_KEYMENU && lparam.0 == isize::from(b' ') {
        show_window_menu(hwnd);
        return LRESULT(0);
    }
    if msg == WM_NCDESTROY {
        // SAFETY: the subclass set in `mend_window_menu`.
        _ = unsafe { RemoveWindowSubclass(hwnd, Some(menu_proc), id) };
    }
    // SAFETY: hands the message on to GPUI's procedure.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

fn show_window_menu(hwnd: HWND) {
    // SAFETY: a live window of this thread and its own menu; the chosen command is posted, so it runs outside this one.
    unsafe {
        let menu = GetSystemMenu(hwnd, false);
        let zoomed = IsZoomed(hwnd).as_bool();
        for (command, on) in [(SC_RESTORE, zoomed), (SC_MOVE, !zoomed), (SC_SIZE, !zoomed), (SC_MAXIMIZE, !zoomed)] {
            _ = EnableMenuItem(menu, command, MF_BYCOMMAND | if on { MF_ENABLED } else { MF_GRAYED });
        }
        let mut at = POINT { x: 0, y: GetSystemMetricsForDpi(SM_CYCAPTION, GetDpiForWindow(hwnd)) };
        _ = ClientToScreen(hwnd, &mut at);
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD, at.x, at.y, None, hwnd, None).0;
        if chosen != 0 {
            _ = PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(chosen as usize), LPARAM(0));
        }
    }
}

/// Only the Mac's menu bar asks for it.
pub fn show_about() {}

pub fn place_window_buttons(_window: &Window, _at: Point<Pixels>) {}

/// One of the app's own window buttons, as the system does it on a click: closing still asks first.
pub fn press_window_button(window: &Window, button: WindowControlArea) {
    let command = match button {
        WindowControlArea::Min => SC_MINIMIZE,
        WindowControlArea::Max if window.is_maximized() => SC_RESTORE,
        WindowControlArea::Max => SC_MAXIMIZE,
        WindowControlArea::Close => SC_CLOSE,
        WindowControlArea::Drag => return,
    };
    if let Some(hwnd) = hwnd(window) {
        // SAFETY: a live window; the message is posted, so it runs outside this call.
        _ = unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0)) };
    }
}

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

/// `frame` is the non-client (width, height); a top or bottom edge sets the width, anything else the height.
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

/// Nothing to do: GPUI's Windows backend reports a covered window as visible (no occlusion event) and keeps
/// presenting its frames, as PrintWindow (PW_RENDERFULLCONTENT, what window capture reads) showed.
pub fn keep_drawing<V: 'static>(
    _window: &Window,
    _cx: &mut App,
    _view: &Entity<V>,
    _moving: impl Fn(&V, &App) -> bool + 'static,
) {
}

/// Made and dropped on the main thread, whose execution state it sets.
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

/// `size` in logical px of its own monitor. On a monitor of another scale than the operator's GPUI sizes it for the
/// operator's DPI (350×191 for 440×240 at 100% beside 125%). Posted, like `cover_screen`.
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

/// Logical px at its monitor's DPI, keeping the frame GPUI's WM_NCCALCSIZE leaves (sides and bottom).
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
        let (frame_left, frame_top) = (origin.x - outer.left, origin.y - outer.top);
        let (frame_w, frame_h) = (outer.right - outer.left - client.right, outer.bottom - outer.top - client.bottom);
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        if let Err(e) = SetWindowPos(hwnd, None, left - frame_left, top - frame_top, w + frame_w, h + frame_h, flags) {
            log::error!("can't size the badge: {e}");
        }
    }
}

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

pub fn pdf_pages(path: &Path) -> Result<u32> {
    std::thread::scope(|s| s.spawn(|| Ok(open_pdf(path)?.PageCount()?)).join())
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// Never on the UI thread (see above).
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

/// Whole, for programs that have their own current folder, and without the `\\?\` of `canonicalize`: WinRT refuses it.
pub(super) fn whole_path(path: &Path) -> std::io::Result<PathBuf> {
    let path = std::path::absolute(path)?;
    let plain = path.to_str().and_then(|text| text.strip_prefix(r"\\?\")).filter(|rest| rest.as_bytes().get(1) == Some(&b':'));
    Ok(plain.map(PathBuf::from).unwrap_or(path))
}

fn open_pdf(path: &Path) -> Result<PdfDocument> {
    let path = whole_path(path)?;
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_path()))?
        .join()
        .with_context(|| format!("can't open {}", path.display()))?;
    PdfDocument::LoadFromFileAsync(&file)?.join().map_err(|e| match e.code() == HRESULT::from_win32(ERROR_WRONG_PASSWORD.0) {
        true => anyhow!("{} is locked with a password", path.display()),
        false => anyhow!("can't open {} as a PDF: {e}", path.display()),
    })
}

/// `zoom` is how many pixels the renderer draws per pixel asked for, learnt from the bitmaps it hands back (1 to start).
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

/// `w` x `h` in DIPs.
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
    // Named imports, not `super::*`: gpui_kit's glob would bring a `test` attribute over the standard one.
    use super::{aspect_rect, create_pipe, listen, send_to_running, whole_path};
    use std::path::Path;
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{WMSZ_BOTTOM, WMSZ_BOTTOMRIGHT, WMSZ_LEFT, WMSZ_RIGHT, WMSZ_TOPLEFT};

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn a_whole_path_has_no_verbatim_prefix() {
        let whole = |path: &str| whole_path(Path::new(path)).unwrap();
        assert_eq!(whole(r"\\?\C:\a b\Señor.pdf"), Path::new(r"C:\a b\Señor.pdf"));
        assert_eq!(whole(r"C:\a\..\b.pdf"), Path::new(r"C:\b.pdf"));
        for kept in [r"\\?\UNC\server\share\a.pdf", r"\\server\share\a.pdf"] {
            assert_eq!(whole(kept), Path::new(kept));
        }
        assert!(whole("a.pdf").is_absolute());
    }

    #[test]
    fn a_launch_is_heard_while_the_app_runs_and_waits_while_it_quits() {
        let name = format!(r"\\.\pipe\worship-badi-test-{}", std::process::id());
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let (pipe, links) = (create_pipe(&name).unwrap(), tx.clone());
        std::thread::spawn(move || listen(pipe, links));
        send_to_running(&name, &[]).unwrap();
        assert_eq!(futures::executor::block_on(futures::StreamExt::next(&mut rx)), Some(Vec::<String>::new()));
        tx.close_channel();
        let (done, sent) = std::sync::mpsc::channel();
        std::thread::spawn(move || done.send(send_to_running(&name, &[]).is_ok()));
        assert!(sent.recv_timeout(std::time::Duration::from_millis(500)).is_err(), "it was handed to an app that is quitting");
    }

    #[test]
    fn dragged_capture_window_keeps_16_9() {
        // A 16-px frame around the sides and bottom, 39 px of caption: (16, 47).
        let frame = (16, 47);
        let size = |r: RECT| (r.right - r.left - frame.0, r.bottom - r.top - frame.1);
        let r = aspect_rect(WMSZ_RIGHT, rect(100, 100, 100 + 1600 + 16, 100 + 500), frame);
        assert_eq!((r.top, size(r)), (100, (1600, 900)));
        assert_eq!(size(aspect_rect(WMSZ_BOTTOMRIGHT, rect(0, 0, 976, 100), frame)), (960, 540));
        assert_eq!(aspect_rect(WMSZ_LEFT, rect(-50, 0, 926, 100), frame).left, -50);
        let r = aspect_rect(WMSZ_BOTTOM, rect(10, 20, 30, 20 + 720 + 47), frame);
        assert_eq!((r.left, size(r)), (10, (1280, 720)));
        let r = aspect_rect(WMSZ_TOPLEFT, rect(0, 0, 640 + 16, 1000), frame);
        assert_eq!((r.bottom, size(r)), (1000, (640, 360)));
    }
}
