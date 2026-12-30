use super::{DateStyle, Picked, one_file};
use anyhow::{Context as _, Result, bail};
use gpui_kit::*;
use objc2::rc::Retained;
use objc2_app_kit::{NSApplication, NSModalResponseOK, NSOpenPanel, NSView, NSWindow, NSWindowStyleMask};
use objc2_core_foundation::{CFRetained, CFRunLoop, CFString, CFType, CFURL, CGPoint, CGRect, CGSize, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGColorSpaceModel, CGContext, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo, CGPDFBox,
    CGPDFDocument, CGPDFPage, kCGColorSpaceSRGB,
};
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_foundation::{
    NSActivityOptions, NSBundle, NSDate, NSDateFormatter, NSDateFormatterStyle, NSLocale, NSProcessInfo, NSString, NSTimeZone,
    NSURL, ns_string,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use futures::StreamExt as _;
use std::alloc::{GlobalAlloc, Layout, System};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[path = "macos_glyphs.rs"]
mod glyphs;
pub use glyphs::application;

pub const SPEECH: bool = true;
pub const VIDEO: bool = true;
pub const PDF_SLIDES: bool = true;
pub const PRINT: bool = true;
pub const HEIC: bool = true;
#[cfg(test)]
pub const UI_FONT_FAMILY: &str = ".SF NS";

#[cfg(test)]
pub fn print_font_files() -> Vec<std::path::PathBuf> {
    vec![]
}

/// The connection to the window server and the graphics devices, asked for while the system answers GPUI's first question,
/// the keyboard layout: 30 ms on the main thread, the only one that may ask it. macOS keeps both for the process.
pub fn warm_up() {
    std::thread::spawn(|| _ = objc2_core_graphics::CGMainDisplayID());
    // As GPUI asks: the system's default device would switch a Mac with two GPUs to the fast one.
    std::thread::spawn(|| _ = objc2_metal::MTLCopyAllDevices());
}

/// Under *Transition*, naming the system's own setting for less movement.
pub const TRANSITION_NOTE: &str =
    tk!("Rise brings in the lines one after another. If Reduce Motion is on in your computer's settings, every style becomes a simple fade.");
/// Mac key labels (⇧⌘O) and Mac words (this Mac, System Settings, Preview); off: Ctrl+Shift+O and neutral words.
pub const MAC_CONVENTIONS: bool = true;
/// The system's order in a dialog: Windows has *Cancel* after the main button, macOS and GNOME before it.
pub fn main_button_first() -> bool {
    false
}
pub const DRAWS_WINDOW_BUTTONS: bool = false;

/// Whether `places_windows` can be false here, so the shortcuts sheet lists the keys of a window placed by hand.
pub const BY_HAND: bool = false;

/// Whether `std::fs::copy` of a file with this metadata gives an ordinary file the app can rename and delete.
pub fn copies_plainly(meta: &std::fs::Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    // The copy carries the BSD flags: a Finder lock (`uchg`, also a FAT stick's read-only bit) would lock it, and
    // `hidden` would hide it. Only UF_COMPRESSED and UF_TRACKED, which change neither, are ordinary.
    meta.st_flags() & !(0x20 | 0x40) == 0
}

pub fn preferred_languages() -> Vec<String> {
    NSLocale::preferredLanguages().iter().map(|tag| tag.to_string()).collect()
}

pub fn locale_id() -> String {
    NSLocale::currentLocale().localeIdentifier().to_string()
}

/// Seconds, positive east of UTC.
pub fn utc_offset(at: f64) -> i64 {
    NSTimeZone::localTimeZone().secondsFromGMTForDate(&NSDate::dateWithTimeIntervalSince1970(at)) as i64
}

pub fn date(at: f64, style: DateStyle, locale: Option<&str>) -> String {
    formatter(Kind::Date(style), locale).stringFromDate(&NSDate::dateWithTimeIntervalSince1970(at)).to_string()
}

pub fn weekday_date(at: f64, with_year: bool, locale: Option<&str>) -> String {
    formatter(Kind::Weekday(with_year), locale).stringFromDate(&NSDate::dateWithTimeIntervalSince1970(at)).to_string()
}

pub fn short_time(at: f64, locale: Option<&str>) -> String {
    formatter(Kind::Time, locale).stringFromDate(&NSDate::dateWithTimeIntervalSince1970(at)).to_string()
}

pub fn twelve_hour(locale: Option<&str>) -> bool {
    formatter(Kind::Time, locale).dateFormat().to_string().contains('a')
}

pub fn uses_metric() -> bool {
    NSLocale::currentLocale().usesMetricSystem()
}

pub fn language_name(tag: &str) -> String {
    let name = NSLocale::currentLocale().localizedStringForLocaleIdentifier(&NSString::from_str(tag)).to_string();
    if name.is_empty() { tag.to_string() } else { name }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Date(DateStyle),
    Weekday(bool),
    Time,
}

/// Keeps the locale and time zone alive, so a new one is never at the same address.
struct Cached {
    kind: Kind,
    locale: Option<String>,
    mac: Retained<NSLocale>,
    zone: Retained<NSTimeZone>,
    formatter: Retained<NSDateFormatter>,
}

thread_local! {
    static FORMATTERS: std::cell::RefCell<Vec<Cached>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// `locale` None = the Mac's own, its preferences (a 24-hour clock…) included. Making one is slow and callers ask per
/// row and per second, so each is reused while Foundation hands out the same current locale and default time zone
/// objects: a change of region, clock, calendar or time zone makes new ones.
fn formatter(kind: Kind, locale: Option<&str>) -> Retained<NSDateFormatter> {
    let (mac, zone) = (NSLocale::currentLocale(), NSTimeZone::defaultTimeZone());
    FORMATTERS.with_borrow_mut(|cache| {
        cache.retain(|c| std::ptr::eq(&*c.mac, &*mac) && std::ptr::eq(&*c.zone, &*zone));
        if let Some(c) = cache.iter().find(|c| c.kind == kind && c.locale.as_deref() == locale) {
            return c.formatter.clone();
        }
        // A new formatter takes the default time zone, `zone`.
        let formatter = NSDateFormatter::new();
        let in_locale = match locale {
            Some(id) => NSLocale::localeWithLocaleIdentifier(&NSString::from_str(id)),
            None => mac.clone(),
        };
        // The locale goes in before a template, which it localizes.
        formatter.setLocale(Some(&in_locale));
        match kind {
            Kind::Date(style) => {
                formatter.setDateStyle(match style {
                    DateStyle::Medium => NSDateFormatterStyle::MediumStyle,
                    DateStyle::Long => NSDateFormatterStyle::LongStyle,
                    DateStyle::Full => NSDateFormatterStyle::FullStyle,
                });
                formatter.setTimeStyle(NSDateFormatterStyle::NoStyle);
            }
            Kind::Weekday(with_year) => {
                let template = if with_year { "EEEdMMMy" } else { "EEEdMMM" };
                formatter.setLocalizedDateFormatFromTemplate(&NSString::from_str(template));
            }
            Kind::Time => {
                formatter.setDateStyle(NSDateFormatterStyle::NoStyle);
                formatter.setTimeStyle(NSDateFormatterStyle::ShortStyle);
            }
        }
        let locale = locale.map(str::to_string);
        cache.push(Cached { kind, locale, mac, zone, formatter: formatter.clone() });
        formatter
    })
}

pub fn os_version() -> String {
    let version = std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map_or_else(|| "unknown".into(), |v| v.trim().to_string());
    format!("macOS {version}")
}

pub fn local_host_name() -> Option<String> {
    static NAME: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        let out = std::process::Command::new("/usr/sbin/scutil").args(["--get", "LocalHostName"]).output().ok()?;
        let name = String::from_utf8(out.stdout).ok()?.trim().to_string();
        let plain = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        (out.status.success() && plain).then_some(name)
    })
    .clone()
}

/// Maps large buffers (decoded pictures, mostly) straight from the system, so freeing one gives its memory back at once.
/// macOS's own allocator keeps freed ones as the app's until the whole Mac runs short, and has no call that returns them.
struct LargeBuffers;

#[global_allocator]
static ALLOCATOR: LargeBuffers = LargeBuffers;

const LARGE: usize = 1 << 20;
/// The smallest page of any Mac: a mapping starts on one.
const PAGE: usize = 4096;

fn mapped(layout: Layout) -> bool {
    layout.size() >= LARGE && layout.align() <= PAGE
}

unsafe extern "C" {
    fn mmap(at: *mut c_void, len: usize, access: i32, flags: i32, file: i32, offset: i64) -> *mut c_void;
    fn munmap(at: *mut c_void, len: usize) -> i32;
}

// SAFETY: `dealloc` gets the layout of its `alloc`, so both choose the same way; a mapping is `size` bytes, zeroed, and
// aligned to a page. `realloc` copies the smaller of the two sizes whenever either side is a mapping.
unsafe impl GlobalAlloc for LargeBuffers {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if !mapped(layout) {
            return unsafe { System.alloc(layout) };
        }
        // <sys/mman.h>: PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, MAP_FAILED.
        let at = unsafe { mmap(std::ptr::null_mut(), layout.size(), 0x1 | 0x2, 0x2 | 0x1000, -1, 0) };
        if at.addr() == usize::MAX { std::ptr::null_mut() } else { at.cast() }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if mapped(layout) { unsafe { self.alloc(layout) } } else { unsafe { System.alloc_zeroed(layout) } }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        if mapped(layout) {
            unsafe { munmap(at.cast(), layout.size()) };
        } else {
            unsafe { System.dealloc(at, layout) }
        }
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if !mapped(layout) && size < LARGE {
            return unsafe { System.realloc(at, layout, size) };
        }
        let Ok(new) = Layout::from_size_align(size, layout.align()) else { return std::ptr::null_mut() };
        let to = unsafe { self.alloc(new) };
        if !to.is_null() {
            unsafe {
                std::ptr::copy_nonoverlapping(at, to, layout.size().min(size));
                self.dealloc(at, layout);
            }
        }
        to
    }
}

/// Apps started from Finder get 256 files and sockets, too few for the local-network server's phones; 1,024 is the
/// most `select` takes.
pub fn raise_file_limit() {
    // <sys/resource.h>: `rlim_t` is 64 bits, RLIMIT_NOFILE 8.
    #[repr(C)]
    struct Limit {
        soft: u64,
        hard: u64,
    }
    unsafe extern "C" {
        fn getrlimit(resource: i32, limit: *mut Limit) -> i32;
        fn setrlimit(resource: i32, limit: *const Limit) -> i32;
    }
    let mut limit = Limit { soft: 0, hard: 0 };
    // SAFETY: both calls only read or write `limit`, which has the C struct's layout.
    unsafe {
        if getrlimit(8, &mut limit) == 0 && limit.soft < 1024 {
            limit.soft = limit.hard.min(1024);
            if setrlimit(8, &limit) != 0 {
                log::warn!("can't raise the open file limit: {}", std::io::Error::last_os_error());
            }
        }
    }
}

/// Whether Rosetta runs this process: the Intel build on a Mac with Apple silicon.
pub fn translated() -> bool {
    unsafe extern "C" {
        fn sysctlbyname(
            name: *const std::ffi::c_char,
            old: *mut std::ffi::c_void,
            old_len: *mut usize,
            new: *mut std::ffi::c_void,
            new_len: usize,
        ) -> i32;
    }
    let (mut value, mut len) = (0i32, size_of::<i32>());
    // SAFETY: the name is a C string, and `old` has room for the `int` this name holds, as `len` says.
    let found = unsafe {
        sysctlbyname(c"sysctl.proc_translated".as_ptr(), (&raw mut value).cast(), &mut len, std::ptr::null_mut(), 0)
    };
    // An Intel Mac doesn't know the name.
    found == 0 && value == 1
}

/// macOS keeps one copy of the app running and hands it `worshipbadi://` links itself (GPUI's
/// `on_open_urls`), so this process is always the running copy.
pub fn claim_instance(_library: &Path, _urls: &[String], _later: futures::channel::mpsc::UnboundedSender<Vec<String>>) -> bool {
    true
}

/// Quits, and starts the app again once this process has gone. Unlike `cx.restart()`, which
/// relaunches through `open`, this keeps `WORSHIP_BADI_DB` and needs no app bundle.
pub fn relaunch(cx: &mut App) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt as _;
    std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(r#"while kill -0 "$0" 2>/dev/null; do sleep 0.1; done; exec "$1""#)
        .arg(std::process::id().to_string())
        .arg(std::env::current_exe()?)
        .process_group(0)
        .spawn()?;
    cx.quit();
    Ok(())
}

/// With `start` a panel of its own: GPUI's opens where the last one was, and Finder hides the library's folder.
pub fn pick_file(start: Option<&Path>, prompt: SharedString, cx: &App) -> Picked {
    let Some(url) = start.and_then(NSURL::from_directory_path) else { return cx.prompt_for_paths(one_file(prompt)) };
    let (done, picked) = futures::channel::oneshot::channel();
    // Once the click that asked is over: the panel runs the app's event loop.
    cx.foreground_executor()
        .spawn(async move {
            let Some(main) = objc2::MainThreadMarker::new() else { return };
            let panel = NSOpenPanel::openPanel(main);
            panel.setDirectoryURL(Some(&url));
            panel.setPrompt(Some(&NSString::from_str(&prompt)));
            let (done, chosen) = (std::cell::Cell::new(Some(done)), panel.clone());
            let answered = block2::RcBlock::new(move |response| {
                let path = || chosen.URLs().iter().filter_map(|url| url.to_file_path()).collect();
                let paths: Option<Vec<_>> = (response == NSModalResponseOK).then(path);
                _ = done.take().map(|done| done.send(Ok(paths)));
            });
            panel.beginWithCompletionHandler(&answered);
        })
        .detach();
    picked
}

pub fn find_office() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let folders = [PathBuf::from("/Applications"), home.join("Applications")];
    folders.iter().find_map(|folder| office_in(&folder.join("LibreOffice.app"))).or_else(|| {
        let elsewhere = objc2_app_kit::NSWorkspace::sharedWorkspace()
            .URLForApplicationWithBundleIdentifier(ns_string!("org.libreoffice.script"))?;
        office_in(&elsewhere.to_file_path()?)
    })
}

/// None for the one from the App Store: its sandbox can't open the folder the deck is converted in.
fn office_in(app: &Path) -> Option<PathBuf> {
    let office = app.join("Contents/MacOS/soffice");
    (office.is_file() && !app.join("Contents/_MASReceipt").exists()).then_some(office)
}

/// Blocks while `open` runs. False leaves it to `cx.open_with_system`.
pub fn open_print_preview(path: &Path) -> Result<bool> {
    let open = std::process::Command::new("/usr/bin/open").args(["-a", "Preview"]).arg(path).status();
    if !open.context("can't run open")?.success() {
        bail!("can't open {} in Preview", path.display());
    }
    Ok(true)
}

/// Whether macOS lets this process ask for speech recognition: only an app with a usage
/// description may, and `cargo run` has no Info.plist.
pub fn speech_permitted() -> bool {
    NSBundle::mainBundle().objectForInfoDictionaryKey(&NSString::from_str("NSSpeechRecognitionUsageDescription")).is_some()
}

/// Whether the user or a policy denied this app the microphone: macOS then captures silence, not an error.
pub fn microphone_denied() -> bool {
    use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};
    // SAFETY: reading an immutable framework constant.
    let Some(audio) = (unsafe { AVMediaTypeAudio }) else { return false };
    // SAFETY: audio is one of the two media types the method takes; reading the status never prompts.
    let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) };
    status == AVAuthorizationStatus::Denied || status == AVAuthorizationStatus::Restricted
}

/// The connected microphones, by the name Core Audio gives them too. Opens none, so macOS asks for no permission.
pub fn microphones() -> Vec<String> {
    use objc2_av_foundation::{AVCaptureDevice, AVMediaTypeAudio};
    // SAFETY: reading an immutable framework constant.
    let Some(audio) = (unsafe { AVMediaTypeAudio }) else { return vec![] };
    // Deprecated for a session that must be told every kind of device: this one needs no list of kinds.
    // SAFETY: audio is one of the two media types the method takes; reading a device's name changes nothing.
    #[allow(deprecated)]
    let devices = unsafe { AVCaptureDevice::devicesWithMediaType(audio) };
    devices.iter().map(|d| unsafe { d.localizedName() }.to_string()).collect()
}

fn ns_window(window: &Window) -> Option<Retained<NSWindow>> {
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return None };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return None };
    // SAFETY: GPUI's AppKit handle is its live content NSView, and we are on the main thread.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    view.window()
}

/// The person asked the system for more contrast or less see-through: the look then draws solid panels.
pub fn wants_solid() -> bool {
    let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
    workspace.accessibilityDisplayShouldIncreaseContrast() || workspace.accessibilityDisplayShouldReduceTransparency()
}

/// How much larger than usual the system draws text.
pub fn text_scale(cx: &App) -> f32 {
    cx.text_scale_factor()
}

pub fn enter_down() -> bool {
    use objc2_core_graphics::{CGEventSource, CGEventSourceStateID};
    // kVK_Return and kVK_ANSI_KeypadEnter.
    [0x24, 0x4c].into_iter().any(|key| CGEventSource::key_state(CGEventSourceStateID::CombinedSessionState, key))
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

/// Runs `f` on the main thread's next run loop turn, outside GPUI's update. A new style mask makes AppKit tell the
/// window at once that it resized and moved, and GPUI can't take that inside an update (callers are in one): it
/// logged "RefCell already borrowed" and missed the resize. Skipped if GPUI removed the window meanwhile (its
/// MacWindow's Drop clears the delegate at once, the NSWindow closes later): drawing it would hand GPUI a frame
/// request for a window it no longer has ("window not found" in errors.log).
fn later(ns_window: Retained<NSWindow>, f: impl Fn(&NSWindow) + 'static) {
    let block = block2::RcBlock::new(move || {
        if ns_window.delegate().is_some() {
            f(&ns_window);
        }
    });
    let main = CFRunLoop::main().expect("a main run loop");
    // SAFETY: the main run loop runs the block on the main thread, where the NSWindow lives; common modes, so it
    // also runs during a live resize. Waking it makes it run without waiting for the next event.
    unsafe { main.perform_block(kCFRunLoopCommonModes.map(|m| m as &CFType), Some(&block)) };
    main.wake_up();
}

/// GPUI gives "borderless" windows a hidden title bar, and AppKit keeps titled windows below the menu bar.
pub fn cover_screen(window: &Window) {
    let Some(ns_window) = ns_window(window) else { return };
    later(ns_window, |ns_window| {
        let Some(screen) = ns_window.screen() else { return };
        ns_window.setStyleMask(NSWindowStyleMask::Borderless);
        ns_window.setFrame_display(screen.frame(), true);
    });
}

/// An output or the stage: Hide (⌘H) must not take it off its screen.
pub fn audience_window(window: &Window) {
    if let Some(ns_window) = ns_window(window) {
        ns_window.setCanHide(false);
    }
}

pub fn mend_window_menu(_window: &Window) {}

pub fn show_about() {
    let main = objc2::MainThreadMarker::new().expect("menu actions run on the main thread");
    NSApplication::sharedApplication(main).orderFrontStandardAboutPanel(None);
}

/// The traffic lights: the left one's top left corner, from the window's.
pub fn place_window_buttons(window: &Window, at: Point<Pixels>) {
    window.set_traffic_light_position(at);
}

/// The system draws them.
pub fn press_window_button(_window: &Window, _button: WindowControlArea) {}

pub fn keep_aspect(window: &Window) {
    if let Some(ns_window) = ns_window(window) {
        ns_window.setContentAspectRatio(objc2_foundation::NSSize::new(16., 9.));
    }
}

/// GPUI stops drawing a window that is fully covered, but OBS's window capture still records it, so a capture window
/// behind the operator's would stream a frozen slide. While it is covered, ask AppKit to draw it (GPUI draws on its
/// request even then): each time `view` asks to be redrawn, at the display's rate while `moving(view)` or a video plays
/// in it, and once a second while a video is only kept or paused in it (so its player stays). Otherwise, as when it
/// shows, nothing wakes for it.
pub fn keep_drawing<V: 'static>(
    window: &Window,
    cx: &mut App,
    view: &Entity<V>,
    moving: impl Fn(&V, &App) -> bool + 'static,
) {
    let (kick, mut kicks) = futures::channel::mpsc::unbounded::<()>();
    cx.observe(view, {
        let kick = kick.clone();
        move |_, _| _ = kick.unbounded_send(())
    })
    .detach();
    // Opened already covered: no visibility change will say so.
    _ = kick.unbounded_send(());
    window
        .observe_window_visibility(move |visibility, _, _| {
            if visibility == WindowVisibility::Hidden {
                _ = kick.unbounded_send(());
            }
        })
        .detach();
    let (view, id) = (view.downgrade(), window.window_handle().window_id());
    window
        .spawn(cx, async move |cx| {
            while kicks.next().await.is_some() {
                loop {
                    while kicks.try_recv().is_ok() {}
                    let wait = cx.update(|window, cx| {
                        if window.visibility() != WindowVisibility::Hidden {
                            return None;
                        }
                        if let Ok(handle) = HasWindowHandle::window_handle(window)
                            && let RawWindowHandle::AppKit(handle) = handle.as_raw()
                            // SAFETY: GPUI's AppKit handle is its live content NSView, and we are on the main thread.
                            && let ns_view = objc2::Message::retain(unsafe { handle.ns_view.cast::<NSView>().as_ref() })
                            && let Some(ns_window) = ns_view.window()
                        {
                            // Drawn at once, outside GPUI's update, never only marked for Core Animation's flush at the
                            // end of the turn: a close in between left GPUI a frame request for a removed window.
                            later(ns_window, move |_| {
                                // SAFETY: NSView's `layer` and CALayer's `display` (which calls GPUI's displayLayer),
                                // on the main thread.
                                unsafe {
                                    let layer: Option<Retained<objc2::runtime::AnyObject>> = objc2::msg_send![&*ns_view, layer];
                                    if let Some(layer) = layer {
                                        let _: () = objc2::msg_send![&*layer, display];
                                    }
                                }
                            });
                        }
                        let refresh = window.refresh_interval(cx).unwrap_or(Duration::from_micros(16_667));
                        let every = if view.upgrade().is_some_and(|view| moving(view.read(cx), cx)) {
                            Some(refresh)
                        } else {
                            crate::video::frames_wanted(id, cx)
                        };
                        every.map(|every| (refresh, every.saturating_sub(refresh)))
                    });
                    match wait {
                        Ok(Some((refresh, more))) => {
                            cx.background_executor().timer(refresh).await;
                            if !more.is_zero() {
                                let more = cx.background_executor().timer(more);
                                futures::future::select(kicks.next(), more).await;
                            }
                        }
                        Ok(None) => break,
                        Err(_) => return,
                    }
                }
            }
        })
        .detach();
}

pub struct DisplayAwake(Retained<ProtocolObject<dyn NSObjectProtocol>>);

impl DisplayAwake {
    pub fn new() -> Self {
        let options = NSActivityOptions::IdleDisplaySleepDisabled | NSActivityOptions::IdleSystemSleepDisabled;
        DisplayAwake(NSProcessInfo::processInfo().beginActivityWithOptions_reason(options, ns_string!("An output is showing")))
    }
}

impl Drop for DisplayAwake {
    fn drop(&mut self) {
        // SAFETY: the activity `new` began, ended once.
        unsafe { NSProcessInfo::processInfo().endActivity(&self.0) };
    }
}

/// Drops the hidden title bar GPUI gives a window opened without one. AppKit already gives it `size`.
pub fn borderless(window: &Window, _size: Size<Pixels>) {
    if let Some(ns_window) = ns_window(window) {
        later(ns_window, |ns_window| ns_window.setStyleMask(NSWindowStyleMask::Borderless));
    }
}

pub fn pdf_pages(path: &Path) -> Result<u32> {
    Ok(CGPDFDocument::number_of_pages(Some(&*open_pdf(path)?)) as u32)
}

/// `save` gets each page number (from 1), the index into `fits` and the page as large as fits that, on white.
pub fn render_pdf(path: &Path, fits: &[(f32, f32)], save: &mut dyn FnMut(u32, usize, image::RgbaImage) -> Result<()>) -> Result<u32> {
    let doc = open_pdf(path)?;
    let n = CGPDFDocument::number_of_pages(Some(&*doc));
    if n == 0 {
        bail!("it has no pages");
    }
    for number in 1..=n {
        let page = CGPDFDocument::page(Some(&*doc), number).with_context(|| format!("no page {number}"))?;
        for (ix, &fit) in fits.iter().enumerate() {
            save(number as u32, ix, render_page(&page, fit)?)?;
        }
    }
    Ok(n as u32)
}

fn open_pdf(path: &Path) -> Result<CFRetained<CGPDFDocument>> {
    let url = CFURL::from_file_path(path).with_context(|| format!("bad path {}", path.display()))?;
    let doc = CGPDFDocument::with_url(Some(&url)).with_context(|| format!("can't open {} as a PDF", path.display()))?;
    if !CGPDFDocument::is_unlocked(Some(&doc)) {
        bail!("{} is locked with a password", path.display());
    }
    Ok(doc)
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCreateWithURL(url: &CFURL, options: *const std::ffi::c_void) -> *mut CFType;
    fn CGImageSourceCreateThumbnailAtIndex(source: &CFType, index: usize, options: *const std::ffi::c_void) -> *mut CGImage;
    fn CGImageSourceCopyPropertiesAtIndex(source: &CFType, index: usize, options: *const std::ffi::c_void) -> *mut std::ffi::c_void;
    static kCGImageSourceCreateThumbnailFromImageAlways: &'static CFString;
    static kCGImageSourceCreateThumbnailWithTransform: &'static CFString;
    static kCGImageSourceThumbnailMaxPixelSize: &'static CFString;
}

/// Upright, its longest side at most `side` px (None: whole). Blocks while it decodes.
pub fn read_picture(path: &Path, side: Option<u32>) -> Result<image::RgbaImage> {
    let source = source(path)?;
    let image = upright(&source, side).with_context(|| format!("{} isn't a picture macOS can read", path.display()))?;
    // SAFETY: kCGColorSpaceSRGB is an immutable static CFString.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }));
    draw_image(&image, space.as_deref())
}

/// A JPEG upright, its longest side at most `side` px, decoded at about that size: a photo takes a fraction of the time and
/// memory of decoding it whole. Its colour values as the file has them, as `image` gives them. None: not one of
/// ordinary colours, or macOS can't read it. Blocks while it decodes.
pub fn small_jpeg(path: &Path, side: u32) -> Option<image::RgbaImage> {
    let source = source(path).ok()?;
    // Asked of the file: ImageIO gives the small copy of a CMYK one in RGB, in other colours than `image` makes.
    let model = properties(&source)?.objectForKey(ns_string!("ColorModel"))?.downcast::<NSString>().ok()?;
    if !model.isEqualToString(ns_string!("RGB")) {
        return None;
    }
    let image = upright(&source, Some(side))?;
    let space = CGImage::color_space(Some(&image)).filter(|space| CGColorSpace::model(Some(space)) == CGColorSpaceModel::RGB)?;
    draw_image(&image, Some(&space)).ok()
}

/// Upright, in px. Reads the file's header only.
pub fn picture_size(path: &Path) -> Option<(u32, u32)> {
    let properties = properties(&*source(path).ok()?)?;
    let number = |key| Some(properties.objectForKey(key)?.downcast::<objc2_foundation::NSNumber>().ok()?.as_u32());
    let (w, h) = (number(ns_string!("PixelWidth"))?, number(ns_string!("PixelHeight"))?);
    // EXIF orientations 5 to 8 are turned a quarter.
    Some(if number(ns_string!("Orientation")).is_some_and(|o| o >= 5) { (h, w) } else { (w, h) })
}

fn properties(source: &CFType) -> Option<Retained<objc2_foundation::NSDictionary<NSString, objc2::runtime::AnyObject>>> {
    // SAFETY: the source is valid; the properties are returned retained (the Create rule), a CFDictionary with string
    // keys, toll-free bridged to NSDictionary.
    unsafe { Retained::from_raw(CGImageSourceCopyPropertiesAtIndex(source, 0, std::ptr::null()).cast()) }
}

fn source(path: &Path) -> Result<CFRetained<CFType>> {
    let url = CFURL::from_file_path(path).with_context(|| format!("bad path {}", path.display()))?;
    // SAFETY: a valid URL and no options; what ImageIO creates is returned retained (the Create rule).
    let source = unsafe { std::ptr::NonNull::new(CGImageSourceCreateWithURL(&url, std::ptr::null())).map(|s| CFRetained::from_raw(s)) };
    source.with_context(|| format!("can't open {}", path.display()))
}

fn upright(source: &CFType, side: Option<u32>) -> Option<CFRetained<CGImage>> {
    use objc2_foundation::{NSDictionary, NSNumber};
    let yes = NSNumber::new_bool(true);
    // A "thumbnail" with no size limit is the whole picture.
    let (side, given) = (NSNumber::new_u32(side.unwrap_or(0)), if side.is_some() { 3 } else { 2 });
    // SAFETY: the keys are immutable static CFStrings, toll-free bridged to NSString; what ImageIO creates is returned
    // retained (the Create rule).
    unsafe {
        let keys = [
            kCGImageSourceCreateThumbnailFromImageAlways,
            kCGImageSourceCreateThumbnailWithTransform,
            kCGImageSourceThumbnailMaxPixelSize,
        ]
        .map(|key| &*(key as *const CFString).cast::<NSString>());
        let options = NSDictionary::from_slices(&keys[..given], &[&*yes, &*yes, &*side][..given]);
        let image = CGImageSourceCreateThumbnailAtIndex(source, 0, Retained::as_ptr(&options).cast());
        std::ptr::NonNull::new(image).map(|image| CFRetained::from_raw(image))
    }
}

fn draw_image(image: &CGImage, space: Option<&CGColorSpace>) -> Result<image::RgbaImage> {
    let (w, h) = (CGImage::width(Some(image)), CGImage::height(Some(image)));
    let all = CGRect::new(CGPoint::new(0., 0.), CGSize::new(w as f64, h as f64));
    bitmap(w, h, space, |cg| CGContext::draw_image(Some(cg), all, Some(image)))
}

fn bitmap(w: usize, h: usize, space: Option<&CGColorSpace>, draw: impl FnOnce(&CGContext)) -> Result<image::RgbaImage> {
    let mut pixels = vec![0u8; w * h * 4];
    // RGBA bytes in memory, as `image` wants them; premultiplied, which is plain for what is opaque.
    let info = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
    {
        // SAFETY: `pixels` holds h rows of w * 4 bytes and outlives the context, dropped at the end
        // of this block.
        let cg = unsafe { CGBitmapContextCreate(pixels.as_mut_ptr().cast(), w, h, 8, w * 4, space, info) }
            .context("can't make a bitmap to draw in")?;
        draw(&cg);
    }
    image::RgbaImage::from_raw(w as u32, h as u32, pixels).context("bitmap of the wrong size")
}

fn render_page(page: &CGPDFPage, fit: (f32, f32)) -> Result<image::RgbaImage> {
    let crop = CGPDFPage::box_rect(Some(page), CGPDFBox::CropBox);
    let turned = CGPDFPage::rotation_angle(Some(page)) % 180 != 0;
    let (pw, ph) = if turned { (crop.size.height, crop.size.width) } else { (crop.size.width, crop.size.height) };
    if pw <= 0. || ph <= 0. {
        bail!("a page has no size");
    }
    let scale = (f64::from(fit.0) / pw).min(f64::from(fit.1) / ph);
    let (w, h) = ((pw * scale).round().max(1.) as usize, (ph * scale).round().max(1.) as usize);
    // SAFETY: kCGColorSpaceSRGB is an immutable static CFString.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }));
    bitmap(w, h, space.as_deref(), |cg| {
        let cg = Some(cg);
        CGContext::set_rgb_fill_color(cg, 1., 1., 1., 1.);
        CGContext::fill_rect(cg, CGRect::new(CGPoint::new(0., 0.), CGSize::new(w as f64, h as f64)));
        // The drawing transform turns the page but never scales up, so it maps at 1:1 and the
        // context scales.
        CGContext::scale_ctm(cg, scale, scale);
        let at_size = CGRect::new(CGPoint::new(0., 0.), CGSize::new(pw, ph));
        CGContext::concat_ctm(cg, CGPDFPage::drawing_transform(Some(page), CGPDFBox::CropBox, at_size, 0, true));
        CGContext::draw_pdf_page(cg, Some(page));
    })
}

#[cfg(test)]
mod tests {
    use super::{DateStyle, Kind, NSDate, NSDateFormatter, NSDateFormatterStyle, NSLocale, NSString, Retained, formatter};

    fn fresh(locale: Option<&str>) -> Retained<NSDateFormatter> {
        let f = NSDateFormatter::new();
        let locale = match locale {
            Some(id) => NSLocale::localeWithLocaleIdentifier(&NSString::from_str(id)),
            None => NSLocale::currentLocale(),
        };
        f.setLocale(Some(&locale));
        f
    }

    /// Bytes of this process's own memory, as Activity Monitor counts them.
    fn footprint() -> u64 {
        unsafe extern "C" {
            fn proc_pid_rusage(pid: i32, flavor: i32, info: *mut u64) -> i32;
        }
        let mut info = [0u64; 20];
        // SAFETY: RUSAGE_INFO_V2 (2) fills 160 bytes, `info`'s size.
        assert_eq!(unsafe { proc_pid_rusage(std::process::id() as i32, 2, info.as_mut_ptr()) }, 0);
        info[9]
    }

    #[test]
    fn libreoffice_from_the_app_store_is_left_alone() {
        let app = std::env::temp_dir().join(format!("wb-find-office-{}/LibreOffice.app", std::process::id()));
        assert_eq!(super::office_in(&app), None);
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(app.join("Contents/MacOS/soffice"), "").unwrap();
        assert_eq!(super::office_in(&app), Some(app.join("Contents/MacOS/soffice")));
        std::fs::create_dir(app.join("Contents/_MASReceipt")).unwrap();
        assert_eq!(super::office_in(&app), None);
        std::fs::remove_dir_all(app.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_freed_large_buffer_goes_back_to_the_system() {
        let before = footprint();
        let buffers: Vec<Vec<u8>> = (1..=4).map(|fill| vec![fill; 64 << 20]).collect();
        assert!(footprint() > before + (200 << 20));
        drop(buffers);
        assert!(footprint() < before + (100 << 20));
    }

    #[test]
    fn a_buffer_keeps_its_bytes_as_it_grows_and_shrinks_past_the_mapped_size() {
        let mut buffer: Vec<u8> = (0..super::LARGE - 10).map(|i| i as u8).collect();
        let whole = |buffer: &[u8]| buffer.iter().enumerate().all(|(i, byte)| *byte == i as u8);
        for size in [super::LARGE + 1, 3 * super::LARGE + 7, super::LARGE, 100] {
            (buffer.len()..size).for_each(|i| buffer.push(i as u8));
            buffer.truncate(size);
            buffer.shrink_to_fit();
            assert!(whole(&buffer), "{size}");
        }
        assert!(vec![0u8; 5 * super::LARGE].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn cached_formatters_write_what_fresh_ones_did() {
        let write = |f: &NSDateFormatter, at: f64| f.stringFromDate(&NSDate::dateWithTimeIntervalSince1970(at)).to_string();
        let styles = [
            (DateStyle::Medium, NSDateFormatterStyle::MediumStyle),
            (DateStyle::Long, NSDateFormatterStyle::LongStyle),
            (DateStyle::Full, NSDateFormatterStyle::FullStyle),
        ];
        // Twice round, kinds interleaved: a reused formatter writes what a new one did.
        for _ in 0..2 {
            for locale in [None, Some("es_PH"), Some("en_US"), Some("en_GB"), Some("fil_PH")] {
                for at in [0., 1_765_620_000., 1_783_000_000.5] {
                    for (style, ns) in styles {
                        let f = fresh(locale);
                        f.setDateStyle(ns);
                        f.setTimeStyle(NSDateFormatterStyle::NoStyle);
                        assert_eq!(super::date(at, style, locale), write(&f, at));
                    }
                    for (with_year, template) in [(false, "EEEdMMM"), (true, "EEEdMMMy")] {
                        let f = fresh(locale);
                        f.setLocalizedDateFormatFromTemplate(&NSString::from_str(template));
                        assert_eq!(super::weekday_date(at, with_year, locale), write(&f, at));
                    }
                    let f = fresh(locale);
                    f.setDateStyle(NSDateFormatterStyle::NoStyle);
                    f.setTimeStyle(NSDateFormatterStyle::ShortStyle);
                    assert_eq!(super::short_time(at, locale), write(&f, at));
                    assert_eq!(super::twelve_hour(locale), f.dateFormat().to_string().contains('a'));
                }
                assert!(std::ptr::eq(&*formatter(Kind::Time, locale), &*formatter(Kind::Time, locale)));
            }
        }
    }
}
