//! Windows: the Win32 locale and time zone APIs for dates and times, Windows.Data.Pdf for PDF
//! pages. Windows are left as GPUI opens them; video is src/video_windows.rs.
use super::{DateStyle, instance};
use anyhow::{Context as _, Result, anyhow, bail};
use gpui_kit::*;
use std::io::{Read as _, Write as _};
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _};
use std::path::Path;
use windows::Data::Pdf::{PdfDocument, PdfPage, PdfPageRenderOptions};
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
/// Print hand-outs as PDF (cosmic-text and krilla, `src/operator/print/pdf_portable.rs`).
pub const PRINT: bool = true;
/// The family hand-outs print in: the UI font (it has no Hangul; Malgun Gothic fills in).
pub const UI_FONT_FAMILY: &str = "Segoe UI";

/// Keys as Ctrl+Shift+O and neutral words, not the Mac's ⌘⇧O and "this Mac".
pub const MAC_CONVENTIONS: bool = false;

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
//
// Windows.Data.Pdf is WinRT, and its calls are async: `join` blocks the calling thread until each
// is done. Blocking is fine in the multithreaded apartment, and GPUI's background threads (pool
// threads that never initialize COM) are in it: windows-rs joins the process to the MTA
// (CoIncrementMTAUsage) the first time it finds a thread without COM. The UI thread is a
// single-threaded apartment (OLE) that must not block on WinRT, and package import probes PDFs
// there, so `pdf_pages` opens the file on a thread of its own; `render_pdf` only ever runs on a
// background thread (`media::cached_pages`).
// Unverified until run on Windows: the error code for a password, that `Size` is the crop box turned
// by `Rotation`, that rendering at both destination sizes keeps the page unstretched.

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
    for index in 0..n {
        let page = doc.GetPage(index).with_context(|| format!("no page {}", index + 1))?;
        for (ix, &fit) in fits.iter().enumerate() {
            save(index + 1, ix, render_page(&page, fit)?)?;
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

/// `page` as large as fits `fit` (px), on white paper, turned as the PDF says.
fn render_page(page: &PdfPage, fit: (f32, f32)) -> Result<image::RgbaImage> {
    // In DIPs, from the crop box, turned by the page's rotation.
    let size = page.Size()?;
    let (pw, ph) = (f64::from(size.Width), f64::from(size.Height));
    if pw <= 0. || ph <= 0. {
        bail!("a page has no size");
    }
    let scale = (f64::from(fit.0) / pw).min(f64::from(fit.1) / ph);
    let options = PdfPageRenderOptions::new()?;
    options.SetDestinationWidth((pw * scale).round().max(1.) as u32)?;
    options.SetDestinationHeight((ph * scale).round().max(1.) as u32)?;
    options.SetBackgroundColor(Color { A: 255, R: 255, G: 255, B: 255 })?;
    // The PDF's own colours, even under a high-contrast theme.
    options.SetIsIgnoringHighContrast(true)?;
    // Rendered as a PNG (the default encoder) into memory, then decoded.
    let stream = InMemoryRandomAccessStream::new()?;
    page.RenderWithOptionsToStreamAsync(&stream, &options)?.join()?;
    let len = u32::try_from(stream.Size()?).context("page image too large")?;
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    reader.LoadAsync(len)?.join()?;
    let mut png = vec![0u8; len as usize];
    reader.ReadBytes(&mut png)?;
    Ok(image::load_from_memory_with_format(&png, image::ImageFormat::Png)?.into_rgba8())
}
