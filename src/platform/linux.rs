//! Linux: the locale environment variables and glibc's locale data for the language and the clock,
//! jiff (already in the tree via GPUI) for the time zone, a Unix socket for one running copy, and
//! wlr-layer-shell surfaces for outputs on Wayland. Video and audio play through GStreamer when it is
//! installed (`src/video_linux.rs`); PDF slides through Poppler's command-line tools when they are
//! installed (`linux_pdf.rs`); speech is off; print works through the portable writer
//! (docs/agents/platform.md).
use super::{DateStyle, instance};
use anyhow::Result;
use gpui_kit::*;
use std::io::{Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const SPEECH: bool = false;
/// Built with the GStreamer backend; whether GStreamer is installed is known only at run time: `video_plays`.
pub const VIDEO: bool = true;
/// Built with the Poppler-tools backend; whether they are installed is known only at run time: `pdf_slides`.
pub const PDF_SLIDES: bool = true;
/// HEIC pictures in the media bin: the `image` crate can't read them, and this system's decoder isn't used.
pub const HEIC: bool = false;
/// Print hand-outs as PDF (cosmic-text and krilla, `src/operator/print/pdf_portable.rs`).
pub const PRINT: bool = true;
/// The family hand-outs print in; cosmic-text falls back through the installed fonts without it.
pub const UI_FONT_FAMILY: &str = "Noto Sans";

/// `UI_FONT_FAMILY`'s regular, bold, italic and bold italic files, from the first of the folders distributions put
/// them in that has the regular one: a print reads only these until it needs a glyph they lack. Empty when none has.
pub fn print_font_files() -> Vec<std::path::PathBuf> {
    let dirs =
        ["/usr/share/fonts/truetype/noto", "/usr/share/fonts/noto", "/usr/share/fonts/google-noto", "/usr/share/fonts/opentype/noto"];
    let faces = ["NotoSans-Regular.ttf", "NotoSans-Bold.ttf", "NotoSans-Italic.ttf", "NotoSans-BoldItalic.ttf"];
    let Some(dir) = dirs.iter().map(std::path::Path::new).find(|d| d.join(faces[0]).is_file()) else { return vec![] };
    faces.map(|f| dir.join(f)).into_iter().filter(|p| p.is_file()).collect()
}

/// Whether videos and audio play: GStreamer and its base plugins load (once, on the first call).
pub fn video_plays() -> bool {
    VIDEO && crate::video::available()
}

/// Why the media bin refuses videos and audio here, for its message: None when they play.
pub fn video_missing() -> Option<String> {
    (!video_plays())
        .then(|| t!("Videos and audio need GStreamer and its base plugins, which aren't installed on this system.").into())
}

#[path = "linux_pdf.rs"]
mod pdf;
pub use pdf::{pdf_missing, pdf_pages, pdf_slides, render_pdf};

/// Keys as Ctrl+Shift+O and neutral words, as on Windows.
pub const MAC_CONVENTIONS: bool = false;

/// Some desktops here (GNOME, X11) can't have their projection windows placed by the app (`places_windows`), so
/// the shortcuts sheet lists the keys of a window placed by hand.
pub const BY_HAND: bool = true;

/// Whether `std::fs::copy` of a file with this metadata gives an ordinary file the app can rename and delete
/// (`db::import_media`'s fast copy); else it copies the bytes alone.
pub fn copies_plainly(_meta: &std::fs::Metadata) -> bool {
    // It carries the permissions alone (reset after it), not `chattr` flags.
    true
}

// ---- language and locale --------------------------------------------------------------------
//
// POSIX order: LC_ALL beats the category's own variable (LC_TIME, LC_MESSAGES…), which beats LANG.
// GNU gettext's LANGUAGE, a colon-separated list, names the languages for messages, most wanted
// first, unless the messages locale is C. Desktops set these at login; a running app never sees them
// change.

/// An environment variable when set and not empty.
fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// The locale a category follows ("es_PH.UTF-8"), as the C library would pick it.
fn category(name: &str) -> Option<String> {
    env("LC_ALL").or_else(|| env(name)).or_else(|| env("LANG"))
}

/// A POSIX locale name as a BCP 47-ish tag: "es_PH.UTF-8@euro" → "es-PH"; None for C and POSIX.
fn tag_of(locale: &str) -> Option<String> {
    let tag = locale.split(['.', '@']).next().unwrap_or_default().replace('_', "-");
    (!tag.is_empty() && tag != "C" && tag != "POSIX").then_some(tag)
}

/// The languages for messages, most wanted first: LANGUAGE's list, then the messages locale.
pub fn preferred_languages() -> Vec<String> {
    languages(env("LANGUAGE").as_deref(), category("LC_MESSAGES").as_deref())
}

fn languages(language: Option<&str>, messages: Option<&str>) -> Vec<String> {
    let Some(messages) = messages.and_then(tag_of) else { return vec!["en".into()] };
    let mut tags: Vec<String> = vec![];
    for tag in language.unwrap_or_default().split(':').filter_map(tag_of).chain([messages]) {
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    tags
}

/// The locale dates and times follow (LC_TIME's), as a tag ("es-PH"); "en" when it is C or unset.
pub fn locale_id() -> String {
    category("LC_TIME").as_deref().and_then(tag_of).unwrap_or_else(|| "en".into())
}

/// A tag's language and region: "es-PH" → ("es", Some("PH")), "en_US.UTF-8" → ("en", Some("US")).
fn split_tag(tag: &str) -> (String, Option<String>) {
    let tag = tag.split(['.', '@']).next().unwrap_or_default();
    let mut parts = tag.split(['-', '_']);
    let lang = parts.next().unwrap_or_default().to_ascii_lowercase();
    // A region is two letters or three digits; a script ("Hans") is skipped.
    let region = parts.find(|p| {
        (p.len() == 2 && p.chars().all(|c| c.is_ascii_alphabetic())) || (p.len() == 3 && p.chars().all(|c| c.is_ascii_digit()))
    });
    (lang, region.map(|r| r.to_ascii_uppercase()))
}

// ---- dates and times --------------------------------------------------------------------------
//
// glibc has no long or full date formats and only names months in locales the system generated
// (often only en_US), so a Spanish interface on an English system would get English months. The
// app's own languages (`i18n::LANGUAGES`, which `formatter_locale` always names) carry their names and
// patterns here, after CLDR; any other language takes glibc's names when its locale is generated, else
// English. The clock (12 or 24 hours) is the system's: glibc's LC_TIME time format, which is how a
// Linux user picks one (en_US: 12, en_GB or C.UTF-8: 24); the region's custom when that locale isn't
// generated.

/// Month and weekday names and the day periods for one language.
struct Names {
    months: [String; 12],
    short_months: [String; 12],
    /// Sunday first.
    days: [String; 7],
    short_days: [String; 7],
    am: String,
    pm: String,
}

impl Names {
    fn of(months: &str, short_months: &str, days: &str, short_days: &str, am: &str, pm: &str) -> Self {
        fn split<const N: usize>(list: &str) -> [String; N] {
            let names: Vec<String> = list.split('|').map(str::to_string).collect();
            names.try_into().unwrap_or_else(|_| std::array::from_fn(|_| String::new()))
        }
        Names {
            months: split(months),
            short_months: split(short_months),
            days: split(days),
            short_days: split(short_days),
            am: am.into(),
            pm: pm.into(),
        }
    }
}

/// The order a language writes day, month and year in.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Order {
    Dmy,
    Mdy,
    Ymd,
}

/// What a formatter writes, as in macOS's file: `date` in a style, `weekday_date` with or without the
/// year, `short_time`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Date(DateStyle),
    Weekday(bool),
    Time,
}

/// Everything needed to write dates and times in one locale.
struct Format {
    names: Names,
    /// CLDR-style patterns: EEEE/EEE weekday, MMMM/MMM/M month, d day, y year, HH/H/h hour, mm minute,
    /// a day period; text in single quotes is literal.
    medium: &'static str,
    long: &'static str,
    full: &'static str,
    weekday: &'static str,
    weekday_year: &'static str,
    time12: &'static str,
    time24: &'static str,
    twelve: bool,
}

/// The app's languages, after CLDR. Built in so dates read in the interface's language whatever
/// locales the system generated.
fn built_in(lang: &str, region: Option<&str>) -> Option<Format> {
    let en = || {
        Names::of(
            "January|February|March|April|May|June|July|August|September|October|November|December",
            "Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec",
            "Sunday|Monday|Tuesday|Wednesday|Thursday|Friday|Saturday",
            "Sun|Mon|Tue|Wed|Thu|Fri|Sat",
            "AM",
            "PM",
        )
    };
    Some(match lang {
        // English writes month first where the region does (en_US, en_PH…), else day first (en_GB, en_001).
        "en" if region.is_none_or(|r| MONTH_FIRST.contains(&r)) => generic(en(), Order::Mdy),
        "en" => generic(en(), Order::Dmy),
        "fil" | "tl" => Format {
            names: Names::of(
                "Enero|Pebrero|Marso|Abril|Mayo|Hunyo|Hulyo|Agosto|Setyembre|Oktubre|Nobyembre|Disyembre",
                "Ene|Peb|Mar|Abr|May|Hun|Hul|Ago|Set|Okt|Nob|Dis",
                "Linggo|Lunes|Martes|Miyerkules|Huwebes|Biyernes|Sabado",
                "Lin|Lun|Mar|Miy|Huw|Biy|Sab",
                "AM",
                "PM",
            ),
            ..generic(en(), Order::Mdy)
        },
        "es" => Format {
            names: Names::of(
                "enero|febrero|marzo|abril|mayo|junio|julio|agosto|septiembre|octubre|noviembre|diciembre",
                "ene|feb|mar|abr|may|jun|jul|ago|sept|oct|nov|dic",
                "domingo|lunes|martes|miércoles|jueves|viernes|sábado",
                "dom|lun|mar|mié|jue|vie|sáb",
                "a.\u{a0}m.",
                "p.\u{a0}m.",
            ),
            medium: "d MMM y",
            long: "d 'de' MMMM 'de' y",
            full: "EEEE, d 'de' MMMM 'de' y",
            weekday: "EEE, d MMM",
            weekday_year: "EEE, d MMM y",
            time12: "h:mm\u{a0}a",
            time24: "H:mm",
            twelve: false,
        },
        "pt" => Format {
            names: Names::of(
                "janeiro|fevereiro|março|abril|maio|junho|julho|agosto|setembro|outubro|novembro|dezembro",
                "jan.|fev.|mar.|abr.|mai.|jun.|jul.|ago.|set.|out.|nov.|dez.",
                "domingo|segunda-feira|terça-feira|quarta-feira|quinta-feira|sexta-feira|sábado",
                "dom.|seg.|ter.|qua.|qui.|sex.|sáb.",
                "AM",
                "PM",
            ),
            medium: "d 'de' MMM 'de' y",
            long: "d 'de' MMMM 'de' y",
            full: "EEEE, d 'de' MMMM 'de' y",
            weekday: "EEE, d 'de' MMM",
            weekday_year: "EEE, d 'de' MMM 'de' y",
            time12: "h:mm\u{a0}a",
            time24: "HH:mm",
            twelve: false,
        },
        "ko" => Format {
            names: Names::of(
                "1월|2월|3월|4월|5월|6월|7월|8월|9월|10월|11월|12월",
                "1월|2월|3월|4월|5월|6월|7월|8월|9월|10월|11월|12월",
                "일요일|월요일|화요일|수요일|목요일|금요일|토요일",
                "일|월|화|수|목|금|토",
                "오전",
                "오후",
            ),
            medium: "y. M. d.",
            long: "y년 M월 d일",
            full: "y년 M월 d일 EEEE",
            weekday: "M월 d일 (EEE)",
            weekday_year: "y년 M월 d일 (EEE)",
            time12: "a h:mm",
            time24: "HH:mm",
            twelve: true,
        },
        "id" | "in" => Format {
            names: Names::of(
                "Januari|Februari|Maret|April|Mei|Juni|Juli|Agustus|September|Oktober|November|Desember",
                "Jan|Feb|Mar|Apr|Mei|Jun|Jul|Agu|Sep|Okt|Nov|Des",
                "Minggu|Senin|Selasa|Rabu|Kamis|Jumat|Sabtu",
                "Min|Sen|Sel|Rab|Kam|Jum|Sab",
                "AM",
                "PM",
            ),
            medium: "d MMM y",
            long: "d MMMM y",
            full: "EEEE, d MMMM y",
            weekday: "EEE, d MMM",
            weekday_year: "EEE, d MMM y",
            time12: "h.mm\u{a0}a",
            time24: "HH.mm",
            twelve: false,
        },
        _ => return None,
    })
}

/// Regions whose English writes the month first (CLDR: en_US and the locales that inherit it).
const MONTH_FIRST: [&str; 12] = ["US", "PH", "CA", "AS", "GU", "MH", "MP", "PR", "UM", "VI", "FM", "PW"];

/// Regions that keep a 12-hour clock (CLDR's preferred hour cycle), for when the system's own locale
/// isn't generated and can't say.
const TWELVE_HOUR: [&str; 22] = [
    "US", "PH", "CA", "AU", "NZ", "IN", "PK", "BD", "KR", "TW", "EG", "SA", "AE", "JO", "IQ", "KW", "QA", "MX", "CO", "VE",
    "MY", "PR",
];

/// Patterns for `order` with English-like punctuation; `names` gives the words.
fn generic(names: Names, order: Order) -> Format {
    let (medium, long, full, weekday, weekday_year) = match order {
        Order::Mdy => ("MMM d, y", "MMMM d, y", "EEEE, MMMM d, y", "EEE, MMM d", "EEE, MMM d, y"),
        Order::Dmy => ("d MMM y", "d MMMM y", "EEEE d MMMM y", "EEE d MMM", "EEE d MMM y"),
        Order::Ymd => ("y MMM d", "y MMMM d", "y MMMM d, EEEE", "MMM d, EEE", "y MMM d, EEE"),
    };
    Format { names, medium, long, full, weekday, weekday_year, time12: "h:mm\u{a0}a", time24: "HH:mm", twelve: false }
}

/// A glibc locale for one category, freed when dropped. None when the system hasn't generated it.
struct CLocale(libc::locale_t);

impl CLocale {
    fn new(mask: libc::c_int, name: &str) -> Option<Self> {
        let name = std::ffi::CString::new(name).ok()?;
        // SAFETY: a NUL-terminated name and no base locale; the result is ours to free.
        let locale = unsafe { libc::newlocale(mask, name.as_ptr(), std::ptr::null_mut()) };
        (!locale.is_null()).then(|| CLocale(locale))
    }

    /// The first of `names` the system has, for LC_TIME: the name as given, then its UTF-8 spelling.
    fn time(tag: &str) -> Option<Self> {
        let (lang, region) = split_tag(tag);
        let utf8 = match &region {
            Some(region) => format!("{lang}_{region}.UTF-8"),
            None => format!("{lang}.UTF-8"),
        };
        [tag, utf8.as_str()].into_iter().find_map(|name| CLocale::new(libc::LC_TIME_MASK, name))
    }

    fn item(&self, item: libc::nl_item) -> String {
        // SAFETY: a live locale; glibc returns a string it owns (never null) that stays valid while
        // the locale does, and we copy it at once.
        let text = unsafe { libc::nl_langinfo_l(item, self.0) };
        if text.is_null() {
            return String::new();
        }
        // SAFETY: NUL-terminated, see above.
        unsafe { std::ffi::CStr::from_ptr(text) }.to_string_lossy().into_owned()
    }

    /// Whether this locale's time format runs on a 12-hour clock.
    fn twelve_hour(&self) -> bool {
        let format = self.item(libc::T_FMT);
        ["%r", "%I", "%l", "%p", "%P"].iter().any(|f| format.contains(f))
    }

    /// Its names, and the day order of its numeric date format.
    fn names_and_order(&self) -> (Names, Order) {
        let list = |first: libc::nl_item, n: libc::nl_item| (0..n).map(|i| self.item(first + i)).collect::<Vec<_>>().join("|");
        let names = Names::of(
            &list(libc::MON_1, 12),
            &list(libc::ABMON_1, 12),
            &list(libc::DAY_1, 7),
            &list(libc::ABDAY_1, 7),
            &self.item(libc::AM_STR),
            &self.item(libc::PM_STR),
        );
        (names, order_of(&self.item(libc::D_FMT)))
    }
}

impl Drop for CLocale {
    fn drop(&mut self) {
        // SAFETY: made by newlocale and freed once.
        unsafe { libc::freelocale(self.0) }
    }
}

/// The order of day, month and year in a strftime date format ("%m/%d/%y" → Mdy).
fn order_of(format: &str) -> Order {
    let format = format.replace("%D", "%m/%d/%y").replace("%F", "%Y-%m-%d").replace("%x", "%m/%d/%y");
    let at = |codes: &[&str]| codes.iter().filter_map(|c| format.find(c)).min().unwrap_or(usize::MAX);
    let (d, m, y) = (at(&["%d", "%e", "%-d"]), at(&["%m", "%b", "%B", "%-m", "%h"]), at(&["%Y", "%y", "%C"]));
    if y < m && y < d {
        Order::Ymd
    } else if m < d {
        Order::Mdy
    } else {
        Order::Dmy
    }
}

/// Whether the system's clock is 12-hour: its LC_TIME locale's time format, else its region's custom.
fn system_twelve_hour() -> bool {
    let locale = category("LC_TIME");
    match locale.as_deref().and_then(|name| CLocale::new(libc::LC_TIME_MASK, name)) {
        Some(c) => c.twelve_hour(),
        None => region_twelve_hour(locale.as_deref().and_then(tag_of).as_deref().unwrap_or("en")),
    }
}

fn region_twelve_hour(tag: &str) -> bool {
    match split_tag(tag) {
        (_, Some(region)) => TWELVE_HOUR.contains(&region.as_str()),
        (lang, None) => ["en", "fil", "tl", "ko"].contains(&lang.as_str()),
    }
}

/// The format for `tag` on a `twelve`-hour clock.
fn format_for(tag: &str, twelve: bool) -> Format {
    let (lang, region) = split_tag(tag);
    let format = built_in(&lang, region.as_deref()).unwrap_or_else(|| match CLocale::time(tag) {
        Some(c) => {
            let (names, order) = c.names_and_order();
            generic(names, order)
        }
        None => built_in("en", Some("001")).expect("English is built in"),
    });
    Format { twelve, ..format }
}

thread_local! {
    /// One format per locale asked for: the environment never changes while the app runs.
    static FORMATS: std::cell::RefCell<Vec<(Option<String>, std::rc::Rc<Format>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The format for `locale`; None = the system's (LC_TIME's) own. Made once per locale, so the stage
/// clock and service rows may ask often.
fn format(locale: Option<&str>) -> std::rc::Rc<Format> {
    FORMATS.with_borrow_mut(|cache| {
        if let Some((_, f)) = cache.iter().find(|(l, _)| l.as_deref() == locale) {
            return f.clone();
        }
        let tag = locale.map_or_else(locale_id, str::to_string);
        let f = std::rc::Rc::new(format_for(&tag, system_twelve_hour()));
        cache.push((locale.map(str::to_string), f.clone()));
        f
    })
}

/// The local wall-clock fields of a moment.
struct Local {
    year: i32,
    /// 1–12.
    month: usize,
    day: u32,
    /// 0 = Sunday.
    weekday: usize,
    hour: u32,
    minute: u32,
}

/// `at` (Unix seconds) in the system's time zone: TZ, else /etc/localtime, which jiff re-reads every
/// few minutes.
fn local(at: f64) -> Local {
    let moment = jiff::Timestamp::from_second(at.floor() as i64).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
    let t = moment.to_zoned_datetime(jiff::tz::TimeZone::system());
    Local {
        year: i32::from(t.year()),
        month: t.month() as usize,
        day: t.day() as u32,
        weekday: t.weekday().to_sunday_zero_offset() as usize,
        hour: t.hour() as u32,
        minute: t.minute() as u32,
    }
}

/// Writes `t` by `pattern` (see `Format`).
fn write(pattern: &str, t: &Local, names: &Names) -> String {
    let mut out = String::new();
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' {
            out.extend(chars.by_ref().take_while(|&c| c != '\''));
            continue;
        }
        if !c.is_ascii_alphabetic() {
            out.push(c);
            continue;
        }
        let mut n = 1;
        while chars.next_if_eq(&c).is_some() {
            n += 1;
        }
        let hour12 = if t.hour.is_multiple_of(12) { 12 } else { t.hour % 12 };
        match (c, n) {
            ('E', 4..) => out.push_str(&names.days[t.weekday]),
            ('E', _) => out.push_str(&names.short_days[t.weekday]),
            ('M', 4..) => out.push_str(&names.months[t.month - 1]),
            ('M', 3) => out.push_str(&names.short_months[t.month - 1]),
            ('M', _) => out.push_str(&t.month.to_string()),
            ('d', _) => out.push_str(&t.day.to_string()),
            ('y', _) => out.push_str(&t.year.to_string()),
            ('H', 2) => out.push_str(&format!("{:02}", t.hour)),
            ('H', _) => out.push_str(&t.hour.to_string()),
            ('h', _) => out.push_str(&hour12.to_string()),
            ('m', _) => out.push_str(&format!("{:02}", t.minute)),
            ('a', _) => out.push_str(if t.hour < 12 { &names.am } else { &names.pm }),
            _ => (0..n).for_each(|_| out.push(c)),
        }
    }
    out
}

fn write_kind(kind: Kind, at: f64, locale: Option<&str>) -> String {
    let f = format(locale);
    let pattern = match kind {
        Kind::Date(DateStyle::Medium) => f.medium,
        Kind::Date(DateStyle::Long) => f.long,
        Kind::Date(DateStyle::Full) => f.full,
        Kind::Weekday(false) => f.weekday,
        Kind::Weekday(true) => f.weekday_year,
        Kind::Time if f.twelve => f.time12,
        Kind::Time => f.time24,
    };
    write(pattern, &local(at), &f.names)
}

/// The local time zone's offset from UTC at `at` (Unix seconds), in seconds.
pub fn utc_offset(at: f64) -> i64 {
    let moment = jiff::Timestamp::from_second(at.floor() as i64).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
    i64::from(jiff::tz::TimeZone::system().to_offset(moment).seconds())
}

/// The date at `at` (Unix seconds, local time zone) in `style`, without a time.
pub fn date(at: f64, style: DateStyle, locale: Option<&str>) -> String {
    write_kind(Kind::Date(style), at, locale)
}

/// The date at `at` short with its weekday ("Sun 13 Dec"), with the year when `with_year`.
pub fn weekday_date(at: f64, with_year: bool, locale: Option<&str>) -> String {
    write_kind(Kind::Weekday(with_year), at, locale)
}

/// The time of day at `at`, short ("10:00 AM", "10:00").
pub fn short_time(at: f64, locale: Option<&str>) -> String {
    write_kind(Kind::Time, at, locale)
}

/// Whether times are written on a 12-hour clock: the system's choice whatever the language.
pub fn twelve_hour(locale: Option<&str>) -> bool {
    format(locale).twelve
}

/// Whether the region prints on A4 rather than US Letter: LC_PAPER's region against CLDR's Letter list.
pub fn uses_metric() -> bool {
    a4(category("LC_PAPER").as_deref())
}

fn a4(locale: Option<&str>) -> bool {
    const LETTER: [&str; 14] = ["US", "CA", "MX", "PH", "CL", "CO", "CR", "GT", "NI", "PA", "PR", "SV", "VE", "BZ"];
    locale.and_then(tag_of).and_then(|tag| split_tag(&tag).1).is_none_or(|region| !LETTER.contains(&region.as_str()))
}

/// The app's languages in themselves; other tags as they are (Linux has no list of language names).
/// Only the Sermon Listener asks, and it is off here.
pub fn language_name(tag: &str) -> String {
    let (lang, _) = split_tag(tag);
    let name = match lang.as_str() {
        "en" => "English",
        "fil" | "tl" => "Filipino",
        "es" => "Español",
        "pt" => "Português",
        "ko" => "한국어",
        "id" | "in" => "Bahasa Indonesia",
        _ => return tag.to_string(),
    };
    name.to_string()
}

// ---- the system -------------------------------------------------------------------------

/// "Arch Linux · Linux 6.12.4-arch1-1 aarch64", for crash reports.
pub fn os_version() -> String {
    let release = std::fs::read_to_string("/etc/os-release").or_else(|_| std::fs::read_to_string("/usr/lib/os-release"));
    let field = |text: &str, key: &str| {
        text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('=')).map(|v| v.trim().trim_matches(['"', '\'']).to_string())
    };
    let distro = release
        .ok()
        .and_then(|t| field(&t, "PRETTY_NAME").or_else(|| field(&t, "NAME")))
        .unwrap_or_else(|| "unknown distribution".into());
    let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease").map_or_else(|_| "unknown".into(), |k| k.trim().to_string());
    format!("{distro} · Linux {kernel} {}", std::env::consts::ARCH)
}

/// More files and sockets for the local-network server, where the system gives an app few (macOS): Linux gives every app 1,024 as it is.
pub fn raise_file_limit() {}

/// The name this computer answers to as `<name>.local`: only asked on macOS, where Bonjour always answers it.
pub fn local_host_name() -> Option<String> {
    None
}

/// One running copy per library: the copy holds an exclusive lock on `<name>.lock` and listens on
/// `<name>.sock`, both in the per-user runtime directory, named by `instance_name` of the user id and
/// the library's absolute path (case-sensitive, symlinked folders resolved). The lock dies with its
/// process, so a crashed copy leaves nothing that blocks the next launch: a socket file it left is
/// replaced. A later launch connects, sends its URLs and waits until they are read.
pub fn claim_instance(library: &Path, urls: &[String], later: futures::channel::mpsc::UnboundedSender<Vec<String>>) -> bool {
    let Some(dir) = runtime_dir() else {
        log::error!("no private runtime directory, so a second copy could open this library too");
        return true;
    };
    // SAFETY: getuid can't fail.
    let user = unsafe { libc::getuid() }.to_string();
    let base = dir.join(instance::instance_name(&user, &library_key(library)));
    match claim(&base, urls, Duration::from_secs(5)) {
        Ok(Claim::Running(listener)) => {
            std::thread::spawn(move || listen(listener, later));
            true
        }
        Ok(Claim::Handed) => false,
        Ok(Claim::Unreachable(e)) => {
            log::error!("another copy has this library open but can't be reached: {e}");
            false
        }
        Err(e) => {
            log::error!("can't check for a running copy, starting anyway: {e}");
            true
        }
    }
}

/// The library's path as two launches agree on it: absolute, its folder's symlinks resolved (the file
/// itself may not exist yet), case kept.
fn library_key(library: &Path) -> PathBuf {
    let library = std::path::absolute(library).unwrap_or_else(|_| library.to_path_buf());
    match (library.parent().and_then(|p| std::fs::canonicalize(p).ok()), library.file_name()) {
        (Some(dir), Some(name)) => dir.join(name),
        _ => library,
    }
}

/// `$XDG_RUNTIME_DIR` (made by the login manager, the user's own, mode 0700); without one a folder of
/// our own in the temp dir, which must be ours and private.
fn runtime_dir() -> Option<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) {
        return Some(dir.into());
    }
    // SAFETY: getuid can't fail.
    let uid = unsafe { libc::getuid() };
    let dir = std::env::temp_dir().join(format!("worship-badi-{uid}"));
    _ = std::fs::DirBuilder::new().mode(0o700).create(&dir);
    let meta = std::fs::symlink_metadata(&dir).ok()?;
    (meta.is_dir() && meta.uid() == uid && meta.permissions().mode() & 0o077 == 0).then_some(dir)
}

enum Claim {
    /// This process is the running copy; later launches connect here.
    Running(UnixListener),
    /// The running copy has the URLs.
    Handed,
    /// Another process holds the lock but didn't take the URLs: hung, or still starting after `patience`.
    Unreachable(std::io::Error),
}

/// Takes the lock at `<base>.lock` and listens at `<base>.sock`, or hands `urls` to whoever holds
/// the lock. The holder binds right after locking, so a launch that finds the lock taken but nobody
/// listening yet retries for up to `patience`; if the holder quits meanwhile, the lock is free again.
fn claim(base: &Path, urls: &[String], patience: Duration) -> std::io::Result<Claim> {
    use std::io::ErrorKind;
    let (lock_path, sock_path) = (base.with_extension("lock"), base.with_extension("sock"));
    let started = std::time::Instant::now();
    loop {
        let lock = {
            use std::os::unix::fs::OpenOptionsExt as _;
            std::fs::OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(&lock_path)?
        };
        match lock.try_lock() {
            Ok(()) => {
                // A copy that crashed left its socket file: nobody listens there now.
                _ = std::fs::remove_file(&sock_path);
                let listener = UnixListener::bind(&sock_path)?;
                // Held until this process ends; the OS lets go of it even on a crash.
                std::mem::forget(lock);
                return Ok(Claim::Running(listener));
            }
            Err(std::fs::TryLockError::WouldBlock) => {}
            Err(std::fs::TryLockError::Error(e)) => return Err(e),
        }
        match send_to_running(&sock_path, urls) {
            Ok(()) => return Ok(Claim::Handed),
            // Not listening yet (still starting), or just quit: try the lock again.
            Err(e) if started.elapsed() < patience && matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Ok(Claim::Unreachable(e)),
        }
    }
}

/// Writes `urls`, then waits until the running copy has read them and hung up.
fn send_to_running(sock: &Path, urls: &[String]) -> std::io::Result<()> {
    let mut stream = UnixStream::connect(sock)?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.write_all(&instance::encode_message(urls))?;
    stream.shutdown(std::net::Shutdown::Write)?;
    // EOF once the running copy has read it all.
    stream.read_to_end(&mut vec![])?;
    Ok(())
}

/// Serves later launches one at a time, for as long as the app runs.
fn listen(listener: UnixListener, later: futures::channel::mpsc::UnboundedSender<Vec<String>>) {
    for stream in listener.incoming() {
        let mut stream = match stream {
            Ok(stream) => stream,
            Err(e) => {
                log::error!("the socket for later launches failed: {e}");
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        // A launch that never finishes writing can't hold up the next one.
        _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut message = Vec::new();
        let read = (&mut stream).take(instance::MESSAGE_MAX as u64 + 1).read_to_end(&mut message);
        match read.ok().and_then(|_| instance::decode_message(&message)) {
            Some(urls) => {
                if later.unbounded_send(urls).is_err() {
                    return;
                }
            }
            None => log::error!("ignored what another launch sent: unreadable or over {} bytes", instance::MESSAGE_MAX),
        }
        // Dropping the stream hangs up: the sender's wait ends.
    }
}

/// Quits, and starts the app again once this process has gone, keeping the environment
/// (`WORSHIP_BADI_DB`). The same `/bin/sh` loop as macOS; GPUI's `cx.restart()` does the same through
/// bash, which a minimal system may lack.
pub fn relaunch(cx: &mut App) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt as _;
    // /proc/self/exe names a binary replaced while running (an upgrade, a rebuild) "… (deleted)".
    let exe = std::env::current_exe()?;
    let exe = exe.to_str().and_then(|s| s.strip_suffix(" (deleted)")).map_or(exe.clone(), PathBuf::from);
    std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(r#"while kill -0 "$0" 2>/dev/null; do sleep 0.1; done; exec "$1""#)
        .arg(std::process::id().to_string())
        .arg(exe)
        .process_group(0)
        .spawn()?;
    cx.quit();
    Ok(())
}

/// Leaves opening a printed PDF to `cx.open_with_system` (the desktop's PDF viewer).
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

// ---- windows --------------------------------------------------------------------------------
//
// Wayland lets no client place its own windows, and GPUI opens `PopUp` as an ordinary toplevel that
// the compositor puts wherever it likes. On compositors with wlr-layer-shell (Hyprland, sway, KDE
// Plasma, river, niri, COSMIC…) `overlay` makes outputs, the stage display and the identify badge
// layer-shell surfaces on the overlay layer of the chosen output, which GPUI supports: a cover is
// anchored to every edge at the display's size, above panels and bars; a badge is centred at its size.
//
// Elsewhere `places_windows` is false and shared code opens them as ordinary windows the operator
// drags onto the projector and fills (output_window.rs, `ByHand`):
// - Without layer shell (GNOME's Mutter, checked with Mutter 51): GPUI uses `display_id` only for a
//   layer surface, so a toplevel opens where Mutter puts it, on the operator's monitor; Mutter has no
//   xdg-decoration, so a window without GPUI's own title bar has no frame to drag. `toggle_fullscreen`
//   sends `set_fullscreen(NULL)`, which fills the monitor the window is on. The window's `display()`
//   follows `wl_surface.enter` (sticky to the output it was on until it has left it entirely).
// - X11: GPUI reports one display, the whole X screen (UUID all zeros), never reports a change of
//   monitors, ignores `display_id`, and makes a `PopUp` override-redirect at its bounds. Placing
//   windows per monitor would need RandR monitors offered as displays through every `cx.displays()`
//   in shared code; not done. `toggle_fullscreen` asks the window manager (EWMH), which fills the
//   monitor the window is on.

/// Whether the Wayland compositor offers wlr-layer-shell: asked once, on a connection of our own.
fn layer_shell() -> bool {
    static HAS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HAS.get_or_init(|| wayland_globals().is_some_and(|globals| globals.iter().any(|g| g == "zwlr_layer_shell_v1")))
}

/// The interfaces the Wayland compositor advertises.
fn wayland_globals() -> Option<Vec<String>> {
    use wayland_client::protocol::wl_registry;
    struct Globals(Vec<String>);
    impl wayland_client::Dispatch<wl_registry::WlRegistry, ()> for Globals {
        fn event(
            state: &mut Self,
            _: &wl_registry::WlRegistry,
            event: wl_registry::Event,
            _: &(),
            _: &wayland_client::Connection,
            _: &wayland_client::QueueHandle<Self>,
        ) {
            if let wl_registry::Event::Global { interface, .. } = event {
                state.0.push(interface);
            }
        }
    }
    let connection = wayland_client::Connection::connect_to_env().ok()?;
    let mut queue = connection.new_event_queue();
    let _registry = connection.display().get_registry(&queue.handle(), ());
    let mut globals = Globals(vec![]);
    queue.roundtrip(&mut globals).ok()?;
    Some(globals.0)
}

/// Whether the app puts a projection window over a chosen display itself: on Wayland with layer shell.
/// Elsewhere (GNOME, X11) outputs open as windows the operator moves and fills.
pub fn places_windows(cx: &App) -> bool {
    cx.compositor_name() == "Wayland" && layer_shell()
}

/// Makes `options` (a borderless `PopUp` on `display_id`) an overlay of its display where the
/// compositor allows: `cover` = over the whole display, else centred at its size.
pub fn overlay(mut options: WindowOptions, cover: bool, cx: &App) -> WindowOptions {
    use gpui_kit::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
    if !places_windows(cx) {
        return options;
    }
    options.kind = WindowKind::LayerShell(LayerShellOptions {
        namespace: if cover { "worship-badi-output" } else { "worship-badi-badge" }.into(),
        layer: Layer::Overlay,
        anchor: if cover { Anchor::all() } else { Anchor::empty() },
        // Over panels and bars, never pushed aside by their reserved space.
        exclusive_zone: cover.then_some(px(-1.)),
        keyboard_interactivity: KeyboardInteractivity::None,
        ..Default::default()
    });
    // A cover keeps the display's size: GPUI can't open a window of no size (its viewport would be 0×0, a
    // protocol error), so the compositor can't be left to size it.
    options
}

/// The display that counts as the operator's own screen (the one outputs never cover by default). GPUI
/// names none on Wayland; then the display at the origin of the desktop, where compositors put the
/// first (usually the built-in) one, else the only one.
pub fn primary_display(cx: &App) -> Option<std::rc::Rc<dyn PlatformDisplay>> {
    if let Some(primary) = cx.primary_display() {
        return Some(primary);
    }
    let displays = cx.displays();
    let at = |d: &std::rc::Rc<dyn PlatformDisplay>| {
        let o = d.bounds().origin;
        (f32::from(o.y), f32::from(o.x))
    };
    displays.iter().min_by(|a, b| at(a).partial_cmp(&at(b)).unwrap_or(std::cmp::Ordering::Equal)).cloned()
}

/// A layer-shell overlay already covers its output (`overlay`); elsewhere windows stay as GPUI opens them.
pub fn cover_screen(_window: &Window) {}

/// Neither Wayland nor GPUI's X11 windows take an aspect ratio; the capture window resizes freely.
pub fn keep_aspect(_window: &Window) {}

/// Keeps the display from blanking or locking while it lives (an output shows the service, and a slide can stand
/// still for a whole sermon): the desktop portal's Inhibit with its Idle flag (GPUI's own portal call asks only for
/// Suspend), over the session's D-Bus, a local socket, on a thread of its own; dropped, it closes the request. GNOME's
/// and KDE's portals take it; where the portal has no Inhibit (wlroots' alone) it logs why and the display blanks as
/// before. Compiled, never run (2026-12-15).
pub struct DisplayAwake {
    /// Dropped, it ends the thread's wait.
    _done: smol::channel::Sender<()>,
}

impl DisplayAwake {
    pub fn new() -> Self {
        let (done, until) = smol::channel::bounded::<()>(1);
        let started = std::thread::Builder::new().name("display awake".into()).spawn(move || {
            smol::block_on(async {
                match inhibit_idle().await {
                    Ok(request) => {
                        _ = until.recv().await;
                        if let Err(e) = request.close().await {
                            log::warn!("can't let the display sleep again: {e}");
                        }
                    }
                    Err(e) => log::warn!("can't keep the display awake: {e}"),
                }
            })
        });
        if let Err(e) = started {
            log::warn!("can't keep the display awake: {e}");
        }
        DisplayAwake { _done: done }
    }
}

async fn inhibit_idle() -> Result<ashpd::desktop::Request<()>, ashpd::Error> {
    use ashpd::desktop::inhibit::{InhibitFlags, InhibitOptions, InhibitProxy};
    let proxy = InhibitProxy::new().await?;
    let options = InhibitOptions::default().set_reason("An output is showing");
    let request = proxy.inhibit(None, InhibitFlags::IDLE, options).await?;
    request.response()?;
    Ok(request)
}

/// GPUI draws when the compositor asks, which it may stop doing while the window is hidden.
pub fn keep_drawing<T: 'static>(
    _window: &Window,
    _cx: &mut App,
    _source: &Entity<T>,
    _busy: impl Fn(&T, std::time::Duration, &App) -> bool + 'static,
) {
}

/// A layer-shell badge has no frame and opens at `size` (`overlay`).
pub fn borderless(_window: &Window, _size: Size<Pixels>) {}

/// Pictures the `image` crate can't read: none here (`HEIC`).
pub fn read_picture(path: &Path) -> Result<image::RgbaImage> {
    anyhow::bail!("{} isn't a picture this system can read", path.display())
}

/// Waits for GPUI's `wgpu-atlas-reclaim` thread to exit after windows drop and before the Wayland display
/// disconnects: in gpui_renderer_wgpu 0.3.0 `WgpuAtlas::drop` sets `stopped = true` without joining it, and its
/// `Arc<wgpu::Device>` otherwise runs `eglTerminate` on a freed `wl_display` (SIGSEGV). Deliberately blocks
/// synchronously up to 500 ms (past GPUI's 200 ms `SHUTDOWN_TIMEOUT`, since the reclaim thread backs off up to
/// 250 ms and an async timer would be cut off), so other `on_app_quit` handlers must stay ready on their first
/// poll. Returns at once when no such thread runs; recheck on GPUI upgrades.
pub fn finish_quit() {
    wait_for_thread("wgpu-atlas-recl", std::time::Duration::from_millis(500));
}

/// Waits up to `limit` for any thread of this process named `name` (Linux `/proc/self/task/*/comm`, 15-byte cap)
/// to exit.
fn wait_for_thread(name: &str, limit: std::time::Duration) {
    let deadline = std::time::Instant::now() + limit;
    while has_thread(name) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn has_thread(name: &str) -> bool {
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else { return false };
    tasks.flatten().any(|e| std::fs::read_to_string(e.path().join("comm")).is_ok_and(|c| c.trim_end() == name))
}

#[cfg(test)]
mod tests {
    // Named, not `super::*`: gpui_kit's glob brings GPUI's own `test` macro.
    use super::{
        CLocale, Claim, Duration, Local, Order, PathBuf, UnixListener, a4, claim, format_for, has_thread, languages,
        library_key, listen, local, order_of, os_version, region_twelve_hour, split_tag, tag_of, utc_offset,
        wait_for_thread, write,
    };

    /// Local fields for 2026-12-13 (a Sunday) at `hour`:05.
    fn sunday(hour: u32) -> Local {
        Local { year: 2026, month: 12, day: 13, weekday: 0, hour, minute: 5 }
    }

    fn all(tag: &str, twelve: bool, hour: u32) -> Vec<String> {
        let f = format_for(tag, twelve);
        let t = sunday(hour);
        let time = if f.twelve { f.time12 } else { f.time24 };
        [f.medium, f.long, f.full, f.weekday, f.weekday_year, time].iter().map(|p| write(p, &t, &f.names)).collect()
    }

    #[test]
    fn the_apps_languages_write_dates_as_cldr_does() {
        let nb = '\u{a0}';
        assert_eq!(
            all("en-US", true, 14),
            [
                "Dec 13, 2026",
                "December 13, 2026",
                "Sunday, December 13, 2026",
                "Sun, Dec 13",
                "Sun, Dec 13, 2026",
                &format!("2:05{nb}PM")
            ]
        );
        assert_eq!(
            all("en-GB", false, 9),
            ["13 Dec 2026", "13 December 2026", "Sunday 13 December 2026", "Sun 13 Dec", "Sun 13 Dec 2026", "09:05"]
        );
        assert_eq!(all("en-PH", true, 0)[5], format!("12:05{nb}AM"));
        assert_eq!(
            all("es-PH", false, 14),
            [
                "13 dic 2026",
                "13 de diciembre de 2026",
                "domingo, 13 de diciembre de 2026",
                "dom, 13 dic",
                "dom, 13 dic 2026",
                "14:05"
            ]
        );
        assert_eq!(all("es_MX.UTF-8", true, 14)[5], format!("2:05{nb}p.{nb}m."));
        assert_eq!(all("pt-BR", false, 9)[0..2], ["13 de dez. de 2026", "13 de dezembro de 2026"]);
        assert_eq!(
            all("ko-KR", true, 14),
            ["2026. 12. 13.", "2026년 12월 13일", "2026년 12월 13일 일요일", "12월 13일 (일)", "2026년 12월 13일 (일)", "오후 2:05"]
        );
        assert_eq!(all("id-ID", false, 14)[2..], ["Minggu, 13 Desember 2026", "Min, 13 Des", "Min, 13 Des 2026", "14.05"]);
        assert_eq!(all("fil-PH", true, 14)[0..3], ["Dis 13, 2026", "Disyembre 13, 2026", "Linggo, Disyembre 13, 2026"]);
        // Not generated and not built in: English names, day first.
        assert_eq!(all("xx-ZZ", false, 14)[1], "13 December 2026");
    }

    #[test]
    fn the_clock_and_paper_follow_the_region() {
        assert!(region_twelve_hour("en-US") && region_twelve_hour("es-PH") && region_twelve_hour("ko"));
        assert!(!region_twelve_hour("en-GB") && !region_twelve_hour("pt-BR") && !region_twelve_hour("es"));
        assert!(a4(Some("en_GB.UTF-8")) && a4(Some("de_DE.UTF-8")) && a4(None) && a4(Some("C.UTF-8")));
        assert!(!a4(Some("en_US.UTF-8")) && !a4(Some("es_PH")));
    }

    #[test]
    fn locale_names_become_tags() {
        assert_eq!(tag_of("es_PH.UTF-8@euro").as_deref(), Some("es-PH"));
        assert_eq!(tag_of("C.UTF-8"), None);
        assert_eq!(tag_of("POSIX"), None);
        assert_eq!(split_tag("pt_BR.UTF-8"), ("pt".into(), Some("BR".into())));
        assert_eq!(split_tag("zh-Hans-CN"), ("zh".into(), Some("CN".into())));
        assert_eq!(split_tag("es-419"), ("es".into(), Some("419".into())));
        assert_eq!(languages(Some("fil:en_US:en"), Some("en_US.UTF-8")), ["fil", "en-US", "en"]);
        assert_eq!(languages(None, Some("es_PH.UTF-8")), ["es-PH"]);
        // gettext ignores LANGUAGE under the C locale.
        assert_eq!(languages(Some("es"), Some("C")), ["en"]);
        assert_eq!(order_of("%m/%d/%Y"), Order::Mdy);
        assert_eq!(order_of("%d.%m.%Y"), Order::Dmy);
        assert_eq!(order_of("%Y年%m月%d日"), Order::Ymd);
        assert_eq!(order_of("%D"), Order::Mdy);
    }

    #[test]
    fn the_time_zone_is_the_systems() {
        // 2026-12-13 12:00 UTC.
        let noon = 1_797_163_200.;
        let offset = utc_offset(noon);
        assert!((-12 * 3600..=14 * 3600).contains(&offset) && offset % 900 == 0, "{offset}");
        let local = local(noon - offset as f64);
        assert_eq!((local.year, local.month, local.day, local.weekday, local.hour), (2026, 12, 13, 0, 12));
        // The C library's own locale, there on every system: 24 hours, English names, month first.
        let c = CLocale::new(libc::LC_TIME_MASK, "C").unwrap();
        assert!(!c.twelve_hour());
        let (names, order) = c.names_and_order();
        assert_eq!((names.months[11].as_str(), names.short_days[0].as_str(), order), ("December", "Sun", Order::Mdy));
        assert!(CLocale::new(libc::LC_TIME_MASK, "xx_ZZ.UTF-8").is_none(), "a locale the system lacks");
    }

    #[test]
    fn a_crash_report_names_the_kernel() {
        assert!(os_version().contains(" · Linux "), "{}", os_version());
    }

    /// A fresh folder in the temp dir, removed when the guard drops.
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("wb-instance-{}-{name}", std::process::id()));
        _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    /// Serves `listener` the way the app does, collecting what arrives.
    fn serve(listener: UnixListener) -> futures::channel::mpsc::UnboundedReceiver<Vec<String>> {
        let (tx, rx) = futures::channel::mpsc::unbounded();
        std::thread::spawn(move || listen(listener, tx));
        rx
    }

    fn next(rx: &mut futures::channel::mpsc::UnboundedReceiver<Vec<String>>) -> Vec<String> {
        futures::executor::block_on(futures::StreamExt::next(rx)).unwrap()
    }

    #[test]
    fn a_later_launch_hands_its_links_to_the_running_copy() {
        let dir = scratch("hand");
        let base = dir.0.join("worship-badi-test");
        let Ok(Claim::Running(listener)) = claim(&base, &[], Duration::from_secs(1)) else { panic!("first launch") };
        let mut rx = serve(listener);
        let link = vec!["worshipbadi://next".to_string()];
        // The lock is per open file, so a second claim in this process stands in for a second launch.
        assert!(matches!(claim(&base, &link, Duration::from_secs(1)), Ok(Claim::Handed)));
        assert_eq!(next(&mut rx), link);
        // No link: bring the window to the front.
        assert!(matches!(claim(&base, &[], Duration::from_secs(1)), Ok(Claim::Handed)));
        assert_eq!(next(&mut rx), Vec::<String>::new());
    }

    #[test]
    fn a_crashed_copys_socket_file_doesnt_block_the_next_launch() {
        let dir = scratch("stale");
        let base = dir.0.join("worship-badi-test");
        // What a killed copy leaves: a socket file nobody listens on, and an unlocked lock file.
        drop(UnixListener::bind(base.with_extension("sock")).unwrap());
        std::fs::write(base.with_extension("lock"), "").unwrap();
        let Ok(Claim::Running(listener)) = claim(&base, &[], Duration::from_secs(1)) else { panic!("should take over") };
        let mut rx = serve(listener);
        assert!(matches!(claim(&base, &["worshipbadi://black".into()], Duration::from_secs(1)), Ok(Claim::Handed)));
        assert_eq!(next(&mut rx), ["worshipbadi://black"]);
    }

    #[test]
    fn racing_launches_end_with_one_running_copy() {
        let dir = scratch("race");
        let base = dir.0.join("worship-badi-test");
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let launches: Vec<_> = (0..8)
            .map(|i| {
                let (base, tx) = (base.clone(), tx.clone());
                std::thread::spawn(move || match claim(&base, &[format!("worshipbadi://slide/{i}")], Duration::from_secs(5)) {
                    // The winner serves at once, as the app does, while the others wait for it.
                    Ok(Claim::Running(listener)) => {
                        std::thread::spawn(move || listen(listener, tx));
                        true
                    }
                    Ok(Claim::Handed) => false,
                    Ok(Claim::Unreachable(e)) | Err(e) => panic!("{e}"),
                })
            })
            .collect();
        let running = launches.into_iter().map(|l| l.join().unwrap()).filter(|&won| won).count();
        assert_eq!(running, 1);
        let got: Vec<String> = (0..7).flat_map(|_| next(&mut rx)).collect();
        assert_eq!(got.len(), 7);
    }

    #[test]
    fn libraries_and_spellings() {
        let guard = scratch("keys");
        let dir = &guard.0;
        std::fs::create_dir(dir.join("real")).unwrap();
        std::os::unix::fs::symlink(dir.join("real"), dir.join("link")).unwrap();
        assert_eq!(library_key(&dir.join("link/library.db")), library_key(&dir.join("real/library.db")));
        // Case matters on Linux: two folders, two libraries.
        assert_ne!(library_key(&dir.join("real/library.db")), library_key(&dir.join("Real/library.db")));
        // A scratch library beside the real one: two names, two running copies.
        let (a, b) = (dir.join("a"), dir.join("b"));
        assert!(matches!(claim(&a, &[], Duration::from_secs(1)), Ok(Claim::Running(_))));
        assert!(matches!(claim(&b, &[], Duration::from_secs(1)), Ok(Claim::Running(_))));
    }

    #[test]
    fn wait_for_thread_sees_a_named_thread_exit() {
        let name = "wb-quit-probe";
        assert!(!has_thread(name));
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel();
        let handle = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                _ = ready_tx.send(());
                _ = go_rx.recv();
            })
            .unwrap();
        ready_rx.recv().unwrap();
        assert!(has_thread(name));
        _ = go_tx.send(());
        wait_for_thread(name, Duration::from_secs(1));
        assert!(!has_thread(name));
        handle.join().unwrap();
    }
}
