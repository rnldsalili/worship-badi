//! macOS: Foundation for dates and the locale, AppKit for windows, Core Graphics for PDF pages.
use super::DateStyle;
use anyhow::{Context as _, Result, bail};
use gpui_kit::*;
use objc2::rc::Retained;
use objc2_app_kit::{NSView, NSWindow, NSWindowStyleMask};
use objc2_core_foundation::{CFRetained, CFRunLoop, CFString, CFType, CFURL, CGPoint, CGRect, CGSize, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo, CGPDFBox, CGPDFDocument,
    CGPDFPage, kCGColorSpaceSRGB,
};
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_foundation::{
    NSActivityOptions, NSBundle, NSDate, NSDateFormatter, NSDateFormatterStyle, NSLocale, NSProcessInfo, NSString, NSTimeZone,
    ns_string,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use futures::StreamExt as _;
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// On-device speech recognition (SFSpeechRecognizer) for the Sermon Listener and captions.
pub const SPEECH: bool = true;
/// Video backgrounds and the media bin's videos and audio (AVFoundation, `src/video.rs`).
pub const VIDEO: bool = true;
/// The media bin's PDFs as slides (`pdf_pages`, `render_pdf`).
pub const PDF_SLIDES: bool = true;
/// Print hand-outs as PDF (Core Text, `src/operator/print/pdf.rs`).
pub const PRINT: bool = true;
/// HEIC pictures in the media bin, which the `image` crate can't read (`read_picture`, ImageIO).
pub const HEIC: bool = true;
/// The family the portable PDF writer's tests print in; the app prints through Core Text here.
#[cfg(test)]
pub const UI_FONT_FAMILY: &str = ".SF NS";

/// The portable PDF writer's tests read every installed font here.
#[cfg(test)]
pub fn print_font_files() -> Vec<std::path::PathBuf> {
    vec![]
}

/// Mac conventions in what the app says: keys as ⌘⇧O (Command Shift O) and Mac words (this Mac,
/// System Settings, Preview). Off: Ctrl+Shift+O (Control Shift O) and neutral words.
pub const MAC_CONVENTIONS: bool = true;

/// Whether `places_windows` can be false here, so the shortcuts sheet lists the keys of a window placed by hand.
pub const BY_HAND: bool = false;

/// Whether `std::fs::copy` of a file with this metadata gives an ordinary file the app can rename and delete
/// (`db::import_media`'s fast copy); else it copies the bytes alone.
pub fn copies_plainly(meta: &std::fs::Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    // The copy carries the BSD flags: a Finder lock (`uchg`, also a FAT stick's read-only bit) would lock it, and
    // `hidden` would hide it. Only UF_COMPRESSED and UF_TRACKED, which change neither, are ordinary.
    meta.st_flags() & !(0x20 | 0x40) == 0
}

// ---- language, dates and times --------------------------------------------------------------

/// The Mac's preferred languages as BCP 47 tags, most preferred first; a language set for this
/// app alone in System Settings → General → Language & Region comes first.
pub fn preferred_languages() -> Vec<String> {
    NSLocale::preferredLanguages().iter().map(|tag| tag.to_string()).collect()
}

/// The Mac's current locale identifier ("en_PH", "en_US@rg=gbzzzz").
pub fn locale_id() -> String {
    NSLocale::currentLocale().localeIdentifier().to_string()
}

/// The local time zone's offset from UTC at `at` (Unix seconds), in seconds.
pub fn utc_offset(at: f64) -> i64 {
    NSTimeZone::localTimeZone().secondsFromGMTForDate(&NSDate::dateWithTimeIntervalSince1970(at)) as i64
}

/// The date at `at` (Unix seconds, local time zone) in `style`, without a time.
pub fn date(at: f64, style: DateStyle, locale: Option<&str>) -> String {
    formatter(Kind::Date(style), locale).stringFromDate(&NSDate::dateWithTimeIntervalSince1970(at)).to_string()
}

/// The date at `at` short with its weekday ("Sun 13 Dec"), with the year when `with_year`.
pub fn weekday_date(at: f64, with_year: bool, locale: Option<&str>) -> String {
    formatter(Kind::Weekday(with_year), locale).stringFromDate(&NSDate::dateWithTimeIntervalSince1970(at)).to_string()
}

/// The time of day at `at`, short style ("10:00 AM", "10:00").
pub fn short_time(at: f64, locale: Option<&str>) -> String {
    formatter(Kind::Time, locale).stringFromDate(&NSDate::dateWithTimeIntervalSince1970(at)).to_string()
}

/// Whether `locale` writes times on a 12-hour clock (its pattern has an AM/PM field).
pub fn twelve_hour(locale: Option<&str>) -> bool {
    formatter(Kind::Time, locale).dateFormat().to_string().contains('a')
}

/// Whether the Mac's region measures in metric (A4 paper) rather than US units (Letter).
pub fn uses_metric() -> bool {
    NSLocale::currentLocale().usesMetricSystem()
}

/// A language's name in the user's language ("English (United States)"), from its tag; the
/// tag when the Mac has no name for it.
pub fn language_name(tag: &str) -> String {
    let name = NSLocale::currentLocale().localizedStringForLocaleIdentifier(&NSString::from_str(tag)).to_string();
    if name.is_empty() { tag.to_string() } else { name }
}

/// What a formatter writes: `date` in a style, `weekday_date` with or without the year, `short_time`.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Date(DateStyle),
    Weekday(bool),
    Time,
}

/// A formatter made once and the Mac's locale and time zone it was made under (kept alive, so a
/// new one is never at the same address).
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

/// A formatter for `kind` in `locale`; None = the Mac's own locale, its preferences (a 24-hour
/// clock…) included. Making one is slow and service rows and the stage clock ask often, so each is
/// made once and reused while Foundation hands out the same current locale and default time zone
/// it was made with: it makes new ones when the region, clock, calendar or time zone change.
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

// ---- the system -------------------------------------------------------------------------

/// "macOS 15.2", for crash reports.
pub fn os_version() -> String {
    let version = std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map_or_else(|| "unknown".into(), |v| v.trim().to_string());
    format!("macOS {version}")
}

/// The name this Mac answers to on its network as `<name>.local` (Bonjour), which stays put when its address
/// changes. Asked once (`scutil`, a few ms) and kept for the run.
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

/// Lets this process hold more files and sockets open: apps started from Finder get 256, fewer than the people's
/// phones the local-network server lets follow the words. 1,024, the most `select` takes, and never less than it was.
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

/// Opens a PDF to print in Preview, which prints it. Blocks while `open` runs: call it off the
/// main thread. True: it is open; false would leave it to `cx.open_with_system`.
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

// ---- windows --------------------------------------------------------------------------------

/// The NSWindow behind a GPUI window.
fn ns_window(window: &Window) -> Option<Retained<NSWindow>> {
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return None };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return None };
    // SAFETY: GPUI's AppKit handle is its live content NSView, and we are on the main thread.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    view.window()
}

/// Whether the app puts a projection window over a chosen display itself. Always here: AppKit places it.
pub fn places_windows(_cx: &App) -> bool {
    true
}

/// The options as they are: a `PopUp` that `cover_screen` or `borderless` fixes once it opens.
pub fn overlay(options: WindowOptions, _cover: bool, _cx: &App) -> WindowOptions {
    options
}

/// The display with the menu bar, which outputs never cover by default.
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

/// Stretch a window over its whole screen, menu bar included. GPUI gives "borderless"
/// windows a hidden title bar, and AppKit keeps titled windows below the menu bar. Done on the next run loop turn.
pub fn cover_screen(window: &Window) {
    let Some(ns_window) = ns_window(window) else { return };
    later(ns_window, |ns_window| {
        let Some(screen) = ns_window.screen() else { return };
        ns_window.setStyleMask(NSWindowStyleMask::Borderless);
        ns_window.setFrame_display(screen.frame(), true);
    });
}

/// Keeps a capture window's picture 16:9 as it is resized, like the slides it shows.
pub fn keep_aspect(window: &Window) {
    if let Some(ns_window) = ns_window(window) {
        ns_window.setContentAspectRatio(objc2_foundation::NSSize::new(16., 9.));
    }
}

/// GPUI stops drawing a window that is fully covered, but OBS's window capture still records it, so a capture window
/// behind the operator's would stream a frozen slide. While it is covered, ask AppKit to draw it (GPUI draws on its
/// request even then): once for each change of `source`, then at the display's rate while
/// `busy(source, time since it changed)` says it may still move or a video plays in it, and once a second while a
/// video is only kept or paused in it (so its player stays). Otherwise, as when it shows, nothing wakes for it.
pub fn keep_drawing<T: 'static>(
    window: &Window,
    cx: &mut App,
    source: &Entity<T>,
    busy: impl Fn(&T, Duration, &App) -> bool + 'static,
) {
    let (kick, mut kicks) = futures::channel::mpsc::unbounded::<()>();
    let changed = Rc::new(Cell::new(Instant::now()));
    cx.observe(source, {
        let (kick, changed) = (kick.clone(), changed.clone());
        move |_, _| {
            changed.set(Instant::now());
            _ = kick.unbounded_send(());
        }
    })
    .detach();
    // Opened already covered: no visibility change will say so.
    _ = kick.unbounded_send(());
    // Covered while something moves.
    window
        .observe_window_visibility(move |visibility, _, _| {
            if visibility == WindowVisibility::Hidden {
                _ = kick.unbounded_send(());
            }
        })
        .detach();
    let (source, id) = (source.downgrade(), window.window_handle().window_id());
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
                            && let view = objc2::Message::retain(unsafe { handle.ns_view.cast::<NSView>().as_ref() })
                            && let Some(ns_window) = view.window()
                        {
                            // Drawn at once, outside GPUI's update, never only marked for Core Animation's flush at the
                            // end of the turn: a close in between left GPUI a frame request for a removed window.
                            later(ns_window, move |_| {
                                // SAFETY: NSView's `layer` and CALayer's `display` (which calls GPUI's displayLayer),
                                // on the main thread.
                                unsafe {
                                    let layer: Option<Retained<objc2::runtime::AnyObject>> = objc2::msg_send![&*view, layer];
                                    if let Some(layer) = layer {
                                        let _: () = objc2::msg_send![&*layer, display];
                                    }
                                }
                            });
                        }
                        let refresh = window.refresh_interval(cx).unwrap_or(Duration::from_micros(16_667));
                        if source.upgrade().is_some_and(|source| busy(source.read(cx), changed.get().elapsed(), cx)) {
                            return Some(refresh);
                        }
                        crate::video::frames_wanted(id, cx).map(|every| every.max(refresh))
                    });
                    match wait {
                        Ok(Some(wait)) => cx.background_executor().timer(wait).await,
                        Ok(None) => break,
                        // The window closed.
                        Err(_) => return,
                    }
                }
            }
        })
        .detach();
}

/// Keeps the displays awake, and the Mac from idle sleep, while it lives: an output shows the service, and a slide
/// can stand still for a whole sermon. Ended when dropped, and by macOS when the app quits.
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

/// Drops the hidden title bar GPUI gives a window opened without one (see `cover_screen`). `size` is
/// the badge's wanted logical size, which AppKit already gives it.
pub fn borderless(window: &Window, _size: Size<Pixels>) {
    if let Some(ns_window) = ns_window(window) {
        later(ns_window, |ns_window| ns_window.setStyleMask(NSWindowStyleMask::Borderless));
    }
}

// ---- PDF pages ------------------------------------------------------------------------------

/// The number of pages of the PDF at `path`.
pub fn pdf_pages(path: &Path) -> Result<u32> {
    Ok(CGPDFDocument::number_of_pages(Some(&*open_pdf(path)?)) as u32)
}

/// Renders every page of the PDF at `path` as large as fits each of `fits` (px), on white paper,
/// turned as the PDF says, and hands each to `save` with its page number (from 1) and the index
/// of its fit. Returns the number of pages.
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

// ---- pictures ImageIO reads ------------------------------------------------------------------

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCreateWithURL(url: &CFURL, options: *const std::ffi::c_void) -> *mut CFType;
    fn CGImageSourceCreateThumbnailAtIndex(source: &CFType, index: usize, options: *const std::ffi::c_void) -> *mut CGImage;
    static kCGImageSourceCreateThumbnailFromImageAlways: &'static CFString;
    static kCGImageSourceCreateThumbnailWithTransform: &'static CFString;
}

/// The picture at `path` read by ImageIO (HEIC, and every other kind macOS reads) at its own size,
/// turned as its orientation says. Blocks while it decodes: run it off the main thread.
pub fn read_picture(path: &Path) -> Result<image::RgbaImage> {
    use objc2_foundation::{NSDictionary, NSNumber};
    let url = CFURL::from_file_path(path).with_context(|| format!("bad path {}", path.display()))?;
    let yes = NSNumber::new_bool(true);
    // SAFETY: the keys are immutable static CFStrings, toll-free bridged to NSString; a source and
    // image ImageIO creates are returned retained (the Create rule), so CFRetained releases them.
    let image = unsafe {
        let keys = [kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailWithTransform]
            .map(|key| &*(key as *const CFString).cast::<NSString>());
        // A "thumbnail" with no size limit is the whole picture, turned upright.
        let options = NSDictionary::from_slices(&keys, &[&*yes, &*yes]);
        let options = Retained::as_ptr(&options).cast();
        let source = std::ptr::NonNull::new(CGImageSourceCreateWithURL(&url, std::ptr::null()))
            .with_context(|| format!("can't open {}", path.display()))?;
        let source = CFRetained::from_raw(source);
        let image = std::ptr::NonNull::new(CGImageSourceCreateThumbnailAtIndex(&source, 0, options))
            .with_context(|| format!("{} isn't a picture macOS can read", path.display()))?;
        CFRetained::from_raw(image)
    };
    let (w, h) = (CGImage::width(Some(&image)), CGImage::height(Some(&image)));
    bitmap(w, h, |cg| CGContext::draw_image(Some(cg), CGRect::new(CGPoint::new(0., 0.), CGSize::new(w as f64, h as f64)), Some(&image)))
}

/// A `w` × `h` RGBA bitmap `draw` draws in, sRGB.
fn bitmap(w: usize, h: usize, draw: impl FnOnce(&CGContext)) -> Result<image::RgbaImage> {
    let mut pixels = vec![0u8; w * h * 4];
    // SAFETY: kCGColorSpaceSRGB is an immutable static CFString.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }));
    // RGBA bytes in memory, as `image` wants them; premultiplied, which is plain for what is opaque.
    let info = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
    {
        // SAFETY: `pixels` holds h rows of w * 4 bytes and outlives the context, dropped at the end
        // of this block.
        let cg = unsafe { CGBitmapContextCreate(pixels.as_mut_ptr().cast(), w, h, 8, w * 4, space.as_deref(), info) }
            .context("can't make a bitmap to draw in")?;
        draw(&cg);
    }
    image::RgbaImage::from_raw(w as u32, h as u32, pixels).context("bitmap of the wrong size")
}

/// `page` as large as fits `fit` (px), on white paper, turned as the PDF says.
fn render_page(page: &CGPDFPage, fit: (f32, f32)) -> Result<image::RgbaImage> {
    let crop = CGPDFPage::box_rect(Some(page), CGPDFBox::CropBox);
    let turned = CGPDFPage::rotation_angle(Some(page)) % 180 != 0;
    let (pw, ph) = if turned { (crop.size.height, crop.size.width) } else { (crop.size.width, crop.size.height) };
    if pw <= 0. || ph <= 0. {
        bail!("a page has no size");
    }
    let scale = (f64::from(fit.0) / pw).min(f64::from(fit.1) / ph);
    let (w, h) = ((pw * scale).round().max(1.) as usize, (ph * scale).round().max(1.) as usize);
    bitmap(w, h, |cg| {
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

    /// A formatter made the way each call made one before they were cached.
    fn fresh(locale: Option<&str>) -> Retained<NSDateFormatter> {
        let f = NSDateFormatter::new();
        let locale = match locale {
            Some(id) => NSLocale::localeWithLocaleIdentifier(&NSString::from_str(id)),
            None => NSLocale::currentLocale(),
        };
        f.setLocale(Some(&locale));
        f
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
