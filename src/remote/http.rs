//! The little HTTP/1.1 the pages need, by hand: GET, and POST for a phone's commands, requests one after another on
//! a connection kept open (the server chooses for how long), a cap on the request's size, and never a panic on what a
//! broken or hostile device sends. Pure: the server reads the bytes and checks the PIN, this says what to answer.
use super::command::MAX_BODY;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// The most a request's line and headers may take; a longer one is answered 431 and closed.
pub const MAX_HEAD: usize = 8 * 1024;

/// The pages, embedded: plain files, no build step, nothing fetched from anywhere else. Filled in when served.
const STAGE_HTML: &str = include_str!("web/stage.html");
const REMOTE_HTML: &str = include_str!("web/remote.html");
const CHOOSER_HTML: &str = include_str!("web/index.html");
const WORDS_HTML: &str = include_str!("web/words.html");
const STREAM_HTML: &str = include_str!("web/stream.html");

const CSS: &str = "text/css; charset=utf-8";
const JS: &str = "text/javascript; charset=utf-8";

/// Every other file, by path. The phone remote's tabs are one script and one style sheet each, under `tabs/`, served
/// joined to `remote.js` and `remote.css` in this order, so the remote loads in few requests; a tab's script
/// registers it (`Remote.tab`).
const FILES: &[(&str, &str, &[u8])] = &[
    ("/stage.css", CSS, include_bytes!("web/stage.css")),
    ("/stage.js", JS, concat!(include_str!("web/fit.js"), include_str!("web/stage.js")).as_bytes()),
    // Both pages of the words: people's phones' and the one for a video stream.
    ("/words.css", CSS, include_bytes!("web/words.css")),
    ("/words.js", JS, concat!(include_str!("web/fit.js"), include_str!("web/words.js")).as_bytes()),
    ("/index.css", CSS, include_bytes!("web/index.css")),
    ("/index.js", JS, include_bytes!("web/index.js")),
    (
        "/remote.css",
        CSS,
        concat!(
            include_str!("web/remote.css"),
            include_str!("web/tabs/live.css"),
            include_str!("web/tabs/service.css"),
            include_str!("web/tabs/bible.css"),
            include_str!("web/tabs/songs.css"),
            include_str!("web/tabs/tools.css"),
        )
        .as_bytes(),
    ),
    (
        "/remote.js",
        JS,
        // Each file is one `(function () { … })();`, ended by its `;`.
        concat!(
            include_str!("web/remote.js"),
            include_str!("web/tabs/live.js"),
            include_str!("web/tabs/service.js"),
            include_str!("web/tabs/bible.js"),
            include_str!("web/tabs/songs.js"),
            include_str!("web/tabs/tools.js"),
        )
        .as_bytes(),
    ),
    ("/remote.webmanifest", "application/manifest+json", include_bytes!("web/remote.webmanifest")),
    ("/icon.svg", "image/svg+xml", include_bytes!("../../assets/icon/icon.svg")),
    ("/icon-256.png", "image/png", include_bytes!("../../assets/icon/hicolor/256x256/apps/org.worshipbadi.WorshipBadi.png")),
    ("/icon-512.png", "image/png", include_bytes!("../../assets/icon/hicolor/512x512/apps/org.worshipbadi.WorshipBadi.png")),
];

/// The pages' build: an open page whose build differs reloads (`Stage.v`). FNV-1a of the files, folded to 32 bits
/// so JavaScript reads it exactly.
pub const VERSION: u32 = {
    let pages = [STAGE_HTML, REMOTE_HTML, CHOOSER_HTML, WORDS_HTML, STREAM_HTML];
    let (mut hash, mut i) = (0xcbf2_9ce4_8422_2325, 0);
    while i < pages.len() {
        hash = fnv(pages[i].as_bytes(), hash);
        i += 1;
    }
    i = 0;
    while i < FILES.len() {
        hash = fnv(FILES[i].2, hash);
        i += 1;
    }
    (hash ^ (hash >> 32)) as u32
};

/// Each file's ETag, worked out when the app is built.
const TAGS: [u64; FILES.len()] = {
    let mut tags = [0; FILES.len()];
    let mut i = 0;
    while i < FILES.len() {
        tags[i] = fnv(FILES[i].2, 0xcbf2_9ce4_8422_2325);
        i += 1;
    }
    tags
};

/// FNV-1a, 64 bits, continuing from `hash`.
pub const fn fnv(bytes: &[u8], mut hash: u64) -> u64 {
    let mut i = 0;
    while i < bytes.len() {
        hash = (hash ^ bytes[i] as u64).wrapping_mul(0x100_0000_01b3);
        i += 1;
    }
    hash
}

/// Words the stage page shows itself (the ticking timers' sentences, badges), in the language showing when the
/// page is served; a page made in another language reloads (`Stage.lang`). Text from the operator comes translated.
const PAGE_WORDS: [&str; 45] = [
    tk!("NEXT"),
    tk!("PRACTICE"),
    tk!("BLACK"),
    tk!("LOGO"),
    tk!("CLEARED"),
    tk!("On screen: %{text}"),
    tk!("Countdown %{time}"),
    tk!("Then: %{item}"),
    tk!("Item %{time}"),
    tk!("%{time} left"),
    tk!("+%{time} over"),
    tk!("Service %{time}"),
    tk!("Sermon %{time}"),
    tk!("Transpose %{steps}"),
    tk!("ITEM"),
    tk!("SERVICE"),
    tk!("SERMON"),
    tk!("Reconnecting…"),
    tk!("Full screen"),
    tk!("This browser can't show the stage display. Try another one."),
    tk!("Stage display"),
    // This device's own choices.
    tk!("This screen"),
    tk!("These choices change this screen only."),
    tk!("Layout"),
    tk!("Same as the computer"),
    tk!("Lyrics"),
    tk!("Lyrics, large"),
    tk!("Next up"),
    tk!("Timer"),
    tk!("Chords"),
    tk!("Whole song"),
    tk!("Whole song, chords"),
    tk!("Text size"),
    tk!("Smaller text"),
    tk!("Larger text"),
    tk!("My chords"),
    tk!("My chords %{steps}"),
    tk!("Capo %{fret}"),
    tk!("Down a semitone"),
    tk!("Up a semitone"),
    tk!("Language"),
    tk!("Both"),
    tk!("First only"),
    tk!("Second only"),
    tk!("Done"),
];

/// A request's line and the headers that matter.
#[derive(Debug, Default, PartialEq)]
pub struct Request<'a> {
    pub method: &'a str,
    /// Without the query.
    pub path: &'a str,
    /// `If-None-Match`: the page the browser already has.
    pub cached: Option<&'a str>,
    /// `X-Pin`: a phone's PIN on a command. A custom header: a web page on another site can't send it without asking
    /// first (CORS), and this server never says yes.
    pub pin: Option<&'a str>,
    /// The query's `key`: a signed-in phone's stream key on its event stream, which a browser opens without headers
    /// of its own. Never the PIN: another site's page can send this GET too.
    pub query_key: Option<&'a str>,
    /// The query's `for`: whose event stream is asked for; none, a screen's or a phone's.
    pub query_for: Option<&'a str>,
    /// The query's `page`: the open page's own number, in hex, on a reader's stream.
    pub query_page: Option<&'a str>,
    /// The query's `captions=1`: a reader wants the captions too.
    pub query_captions: bool,
    /// The query's `v`: the pages' build a file's address names (`VERSION`).
    pub query_version: Option<&'a str>,
    /// `Accept-Encoding` takes gzip.
    pub gzip: bool,
    /// `Content-Length`.
    pub length: Option<usize>,
    /// `Content-Type: application/json`.
    pub json: bool,
    /// The device wants the connection closed after the answer: `Connection: close`, or HTTP/1.0 without
    /// `keep-alive`.
    pub close: bool,
    /// Bytes of the head, its blank line included: the body starts there.
    pub head: usize,
}

#[derive(Debug, PartialEq)]
pub enum Parse<'a> {
    /// No blank line yet: read more.
    Partial,
    Done(Request<'a>),
    /// Answer with this status and close.
    Bad(u16),
}

/// Whether `Host` names a computer on the church's own network: an address, a name without a dot, or one under a name
/// kept for local use. A web site whose own name leads here (DNS rebinding) would read the words and the stage display.
fn is_local(host: &str) -> bool {
    // An IPv6 address is in brackets.
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name).trim_end_matches('.').to_ascii_lowercase();
    host.starts_with('[')
        || !name.contains('.')
        || name.parse::<std::net::Ipv4Addr>().is_ok()
        || [".local", ".lan", ".home", ".internal", ".home.arpa"].iter().any(|local| name.ends_with(local))
}

/// Reads a request's head from the bytes received so far.
pub fn parse(buf: &[u8]) -> Parse<'_> {
    let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
        return if buf.len() >= MAX_HEAD { Parse::Bad(431) } else { Parse::Partial };
    };
    if end + 4 > MAX_HEAD {
        return Parse::Bad(431);
    }
    let Ok(head) = std::str::from_utf8(&buf[..end]) else { return Parse::Bad(400) };
    let mut lines = head.split("\r\n");
    let mut words = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(target), Some(version), None) = (words.next(), words.next(), words.next(), words.next())
    else {
        return Parse::Bad(400);
    };
    let token = |s: &str| !s.is_empty() && s.len() <= 16 && s.bytes().all(|b| b.is_ascii_uppercase());
    if !token(method) || !matches!(version, "HTTP/1.1" | "HTTP/1.0") {
        return Parse::Bad(400);
    }
    // The origin form; a proxy's absolute form keeps its path.
    let target = match target.strip_prefix("http://") {
        Some(rest) => rest.find('/').map_or("/", |at| &rest[at..]),
        None if target.starts_with('/') => target,
        None => return Parse::Bad(400),
    };
    let target = target.split('#').next().unwrap_or("/");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let value = |name: &str| query.split('&').find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='));
    let mut request = Request {
        method,
        path,
        query_key: value("key"),
        query_version: value("v"),
        query_for: value("for"),
        query_page: value("page"),
        query_captions: value("captions") == Some("1"),
        close: version == "HTTP/1.0",
        head: end + 4,
        ..Request::default()
    };
    for line in lines {
        let Some((name, value)) = line.split_once(':') else { return Parse::Bad(400) };
        // Folded lines (a leading space) and names with spaces are refused, as RFC 9112 asks.
        if name.is_empty() || name.contains([' ', '\t']) {
            return Parse::Bad(400);
        }
        let value = value.trim();
        if name.eq_ignore_ascii_case("if-none-match") {
            request.cached = Some(value);
        } else if name.eq_ignore_ascii_case("x-pin") {
            request.pin = Some(value);
        } else if name.eq_ignore_ascii_case("connection") {
            for option in value.split(',').map(str::trim) {
                if option.eq_ignore_ascii_case("close") {
                    request.close = true;
                } else if option.eq_ignore_ascii_case("keep-alive") && version == "HTTP/1.0" {
                    request.close = false;
                }
            }
        } else if name.eq_ignore_ascii_case("accept-encoding") {
            request.gzip = value.split(',').any(|coding| {
                let mut parts = coding.split(';');
                let named = parts.next().is_some_and(|name| name.trim().eq_ignore_ascii_case("gzip"));
                named && !parts.any(|p| p.trim().strip_prefix("q=").and_then(|q| q.parse::<f32>().ok()) == Some(0.))
            });
        } else if name.eq_ignore_ascii_case("content-type") {
            request.json = value.split(';').next().is_some_and(|t| t.trim().eq_ignore_ascii_case("application/json"));
        } else if name.eq_ignore_ascii_case("host") {
            if !is_local(value) {
                return Parse::Bad(421);
            }
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            // No page sends one; where its body ends is how requests get smuggled.
            return Parse::Bad(400);
        } else if name.eq_ignore_ascii_case("content-length") {
            // Digits only, once: a sign, a space or a second length is how requests get smuggled.
            let digits = !value.is_empty() && value.len() <= 9 && value.bytes().all(|b| b.is_ascii_digit());
            match (digits, request.length) {
                (true, None) => request.length = value.parse().ok(),
                _ => return Parse::Bad(400),
            }
        }
    }
    Parse::Done(request)
}

/// What to do with a request.
#[derive(Debug, PartialEq)]
pub enum Reply {
    /// Keep the connection as the stage's event stream (`EVENTS_HEAD`, then the events).
    Events,
    /// Send this.
    Bytes(Answer),
    /// A phone's event stream, once its stream key is checked: it gets the phone's events too.
    PhoneEvents { key: String },
    /// The event stream of a phone in the room, once its switch and places are checked: the words alone.
    Words { captions: bool, page: Option<u64> },
    /// The event stream of the page for a video stream: the words as its look draws them.
    Stream,
    /// The page for people's phones, once its switch is checked.
    WordsPage(Answer),
    /// A phone's command, once its body of `length` bytes is read and its PIN checked.
    Command { pin: Option<String>, length: usize },
}

/// The answer to a parsed head (`Partial` has none yet: it reads as 400).
pub fn reply(parsed: Parse) -> Reply {
    let request = match parsed {
        Parse::Done(request) => request,
        Parse::Bad(status) => return Reply::Bytes(status_only(status)),
        Parse::Partial => return Reply::Bytes(status_only(400)),
    };
    // Typed on a TV: any case, a slash at the end.
    let path = request.path.to_ascii_lowercase();
    let path = match path.trim_end_matches('/') {
        "" => "/",
        path => path,
    };
    match (request.method, path) {
        ("POST", "/remote/api") => {
            return Reply::Bytes(match (request.json, request.length) {
                (false, _) => status_only(415),
                (true, None) => status_only(411),
                (true, Some(length)) if length > MAX_BODY => status_only(413),
                (true, Some(length)) => return Reply::Command { pin: request.pin.map(String::from), length },
            });
        }
        ("GET", _) => {}
        _ => return Reply::Bytes(status_only(405)),
    }
    let html = |page: fn(&Pages) -> &Page| {
        let pages = pages(&rust_i18n::locale());
        let page = page(&pages);
        file("text/html; charset=utf-8", &page.html, page.gz.as_deref(), page.tag, &request, false)
    };
    let page = |page| Reply::Bytes(html(page));
    match path {
        "/" => page(|p| &p.chooser),
        "/events" => match (request.query_for, request.query_key) {
            (Some("words"), _) => Reply::Words {
                captions: request.query_captions,
                page: request.query_page.and_then(|page| u64::from_str_radix(page, 16).ok()),
            },
            (Some("stream"), _) => Reply::Stream,
            (Some(_), _) => Reply::Bytes(status_only(404)),
            (None, Some(key)) => Reply::PhoneEvents { key: key.to_string() },
            (None, None) => Reply::Events,
        },
        "/stage" => page(|p| &p.stage),
        "/words" => Reply::WordsPage(html(|p| &p.words)),
        "/stream" => page(|p| &p.stream),
        // `/remote/123456`: the QR code's address, which signs in. The page keeps the PIN and drops it from the
        // address bar.
        "/remote" => page(|p| &p.remote),
        path if path.strip_prefix("/remote/").is_some_and(|pin| pin.len() == 6 && pin.bytes().all(|b| b.is_ascii_digit())) => {
            page(|p| &p.remote)
        }
        path => match FILES.iter().position(|f| f.0 == path) {
            Some(ix) => Reply::Bytes(file(FILES[ix].1, FILES[ix].2, gzipped(ix), TAGS[ix], &request, true)),
            None => Reply::Bytes(status_only(404)),
        },
    }
}

/// The pages in one language, filled in once (`pages`).
struct Pages {
    chooser: Page,
    stage: Page,
    remote: Page,
    words: Page,
    stream: Page,
}

struct Page {
    html: Vec<u8>,
    gz: Option<Vec<u8>>,
    tag: u64,
}

impl Page {
    fn new(html: String) -> Page {
        Page { tag: fnv(html.as_bytes(), 0xcbf2_9ce4_8422_2325), gz: gzip(html.as_bytes()), html: html.into_bytes() }
    }
}

/// File `ix` gzipped, made at its first request; None for a picture, which is compressed already.
fn gzipped(ix: usize) -> Option<&'static [u8]> {
    static GZ: [OnceLock<Option<Vec<u8>>>; FILES.len()] = [const { OnceLock::new() }; FILES.len()];
    let (_, kind, body) = FILES[ix];
    GZ[ix].get_or_init(|| if kind.starts_with("image/png") { None } else { gzip(body) }).as_deref()
}

fn gzip(bytes: &[u8]) -> Option<Vec<u8>> {
    use std::io::Write as _;
    let mut out = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    out.write_all(bytes).ok()?;
    out.finish().ok()
}

/// The pages in `lang` (the language showing now): filled in at its first request, then kept for the run (one set
/// per language used, so a few at most). Everything is made in `lang`, never the locale read again, which the main
/// thread may have changed meanwhile: what is kept under a language is in it.
fn pages(lang: &str) -> Arc<Pages> {
    static PAGES: Mutex<Vec<(String, Arc<Pages>)>> = Mutex::new(vec![]);
    let mut cache = PAGES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, pages)) = cache.iter().find(|(l, _)| l == lang) {
        return pages.clone();
    }
    let pages = Arc::new(Pages {
        chooser: Page::new(chooser_page(lang)),
        stage: Page::new(stage_page(lang)),
        remote: Page::new(scripted_page(REMOTE_HTML, "/remote.js", &t!("Remote", locale = lang), lang)),
        words: Page::new(words_page(lang)),
        stream: Page::new(fill(STREAM_HTML, &t!("Words for a video stream", locale = lang), serde_json::Map::new(), lang)),
    });
    cache.push((lang.to_string(), pages.clone()));
    pages
}

/// An answer to send: its status line and headers, then (`bytes`) the `Connection` line, which the server chooses,
/// and the body.
#[derive(Debug, PartialEq)]
pub struct Answer {
    head: String,
    body: Vec<u8>,
    /// The connection must close after it: an error, a request with a body that isn't read, or the device asked.
    pub close: bool,
}

impl Answer {
    /// Its bytes, the connection kept open for `keep` (unless it must close) or closed.
    pub fn bytes(&self, keep: Option<std::time::Duration>) -> Vec<u8> {
        let connection = match keep.filter(|_| !self.close) {
            Some(idle) => format!("Connection: keep-alive\r\nKeep-Alive: timeout={}\r\n\r\n", idle.as_secs()),
            None => "Connection: close\r\n\r\n".into(),
        };
        [self.head.as_bytes(), connection.as_bytes(), &self.body].concat()
    }
}

/// The start of an event stream: `retry` makes a dropped page try again after 2 s.
pub const EVENTS_HEAD: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\n\
Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: keep-alive\r\n\r\nretry: 2000\n\n";

/// One event's bytes, the same for every screen.
pub fn event(name: &str, data: &str) -> Vec<u8> {
    format!("event: {name}\ndata: {data}\n\n").into_bytes()
}

/// The stage page with the language and the words it needs (`PAGE_WORDS`).
fn stage_page(lang: &str) -> String {
    let words = PAGE_WORDS.iter().map(|&key| (key.to_string(), t!(key, locale = lang).into_owned().into())).collect();
    fill(STAGE_HTML, &t!("Stage display", locale = lang), words, lang)
}

/// A page with the words its script shows: every `t('…')` in it, so new ones need no line here.
fn scripted_page(html: &str, script: &str, title: &str, lang: &str) -> String {
    let words = words_of(script).into_iter().map(|key| {
        let text = t!(key.as_str(), locale = lang).into_owned().into();
        (key, text)
    });
    fill(html, title, words.collect(), lang)
}

/// The page for people's phones, with a captions button only where this computer can make captions.
fn words_page(lang: &str) -> String {
    let page = scripted_page(WORDS_HTML, "/words.js", &t!("Words on screen", locale = lang), lang);
    page.replace("{{no_captions}}", if crate::platform::SPEECH { "" } else { "hidden" })
        .replace("{{stuck}}", &escape(&t!("If nothing shows here in a few seconds, load this page again.", locale = lang)))
}

/// The keys the script at `path` looks up by `t('…')`; `/remote.js` holds the tabs' too.
pub fn words_of(path: &str) -> Vec<String> {
    let script = FILES.iter().find(|f| f.0 == path).map_or(&[][..], |f| f.2);
    let mut words: Vec<String> = vec![];
    for word in script_words(&String::from_utf8_lossy(script)) {
        if !words.contains(&word) {
            words.push(word);
        }
    }
    words
}

/// Each `t('…')` or `t("…")` with its key written out, in a script.
pub fn script_words(js: &str) -> Vec<String> {
    let mut words = vec![];
    for (at, _) in js.match_indices("t(") {
        // `split(` and the like are other functions.
        if js[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$') {
            continue;
        }
        let rest = &js[at + 2..];
        let Some(quote) = rest.chars().next().filter(|&c| c == '\'' || c == '"') else { continue };
        let (mut word, mut chars) = (String::new(), rest[1..].chars());
        while let Some(c) = chars.next() {
            match c {
                '\\' => word.extend(chars.next()),
                c if c == quote => {
                    words.push(std::mem::take(&mut word));
                    break;
                }
                c => word.push(c),
            }
        }
    }
    words
}

/// `/`: which page this device is for. Opened on TVs, so no script but the arrow keys'.
fn chooser_page(lang: &str) -> String {
    fill(CHOOSER_HTML, "Worship Badi", serde_json::Map::new(), lang)
        .replace("{{stage}}", &escape(&t!("Stage screen", locale = lang)))
        .replace("{{stage_help}}", &escape(&t!("The words and timers for the band and the preacher", locale = lang)))
        .replace("{{remote}}", &escape(&t!("Remote", locale = lang)))
        .replace("{{remote_help}}", &escape(&t!("Run the slides from this phone", locale = lang)))
}

/// A page with its language, title and `words` (in a JSON `<script>` its script reads).
fn fill(html: &str, title: &str, words: serde_json::Map<String, serde_json::Value>, lang: &str) -> String {
    let config = serde_json::json!({ "v": VERSION, "lang": lang, "t": words });
    // Inside <script type="application/json">: no `</script>` may end it early.
    let config = config.to_string().replace('<', "\\u003c");
    let html = html.replace("{{lang}}", lang).replace("{{title}}", &escape(title)).replace("{{config}}", &config);
    html.replace("{{v}}", &VERSION.to_string())
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

/// A phone's answer: JSON, never cached, and no CORS header, so a page on another site can't read it.
pub fn json(status: u16, body: &str) -> Answer {
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\n",
        reason(status),
        body.len()
    );
    Answer { head, body: body.as_bytes().to_vec(), close: false }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        405 => "Method Not Allowed",
        411 => "Length Required",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        421 => "Misdirected Request",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        503 => "Service Unavailable",
        _ => "Error",
    }
}

/// A file, gzipped when the browser takes it, or 304 when the browser's copy is the same. A `versioned` file (a
/// script, style or picture, not a page) asked for with this build's `?v=` (the pages name theirs so) is kept by the
/// browser for good: a new build is a new address. Anything else, the pages above all, is `no-cache`: the browser asks each time, so an update of the app is never
/// hidden behind an old copy, and the ETag keeps asking cheap.
fn file(kind: &str, body: &[u8], gz: Option<&[u8]>, tag: u64, request: &Request, versioned: bool) -> Answer {
    let (body, tag, coding) = match gz.filter(|_| request.gzip) {
        Some(gz) => (gz, format!("\"{tag:016x}g\""), "Content-Encoding: gzip\r\n"),
        None => (body, format!("\"{tag:016x}\""), ""),
    };
    let vary = if gz.is_some() { "Vary: Accept-Encoding\r\n" } else { "" };
    let version = VERSION.to_string();
    let cache = match versioned && request.query_version == Some(version.as_str()) {
        true => "max-age=31536000, immutable",
        false => "no-cache",
    };
    let same = request.cached.is_some_and(|c| c.split(',').any(|t| t.trim().trim_start_matches("W/") == tag));
    // The page loads nothing from anywhere else, even if a song's words held markup (they are set as text anyway).
    let policy = "Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; \
                  connect-src 'self'; manifest-src 'self'; base-uri 'none'; form-action 'none'; \
                  frame-ancestors 'none'\r\n";
    let (status, length) = match same {
        true => ("304 Not Modified", String::new()),
        false => ("200 OK", format!("Content-Length: {}\r\n", body.len())),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\n{length}{coding}{vary}Cache-Control: {cache}\r\nETag: {tag}\r\n\
         X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n{policy}"
    );
    // A GET with a body is never read: what follows it can't be told from the next request.
    let close = request.close || request.length.is_some_and(|n| n > 0);
    Answer { head, body: if same { vec![] } else { body.to_vec() }, close }
}

/// A status with a short plain-text body; the connection closes after it, since the rest of what was sent may be
/// unread.
pub fn status_only(status: u16) -> Answer {
    let reason = reason(status);
    let allow = if status == 405 { "Allow: GET, POST\r\n" } else { "" };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\n{allow}\
         Cache-Control: no-store\r\n",
        reason.len() + 1
    );
    Answer { head, body: format!("{reason}\n").into_bytes(), close: true }
}

#[cfg(test)]
mod tests {
    use super::{EVENTS_HEAD, FILES, MAX_HEAD, Parse, Reply, Request, VERSION, event, parse, reply};
    use crate::remote::command::MAX_BODY;

    fn text(reply: Reply) -> String {
        match reply {
            Reply::Bytes(answer) => String::from_utf8_lossy(&answer.bytes(None)).into_owned(),
            other => format!("{other:?}"),
        }
    }

    fn get(path: &str) -> String {
        text(reply(parse(format!("GET {path} HTTP/1.1\r\nHost: 192.168.1.20\r\n\r\n").as_bytes())))
    }

    fn post(head: &str) -> Reply {
        reply(parse(format!("POST /remote/api HTTP/1.1\r\nHost: tv\r\n{head}\r\n").as_bytes()))
    }

    #[test]
    fn a_browsers_request_is_read() {
        let head = b"GET /stage.js?x=1 HTTP/1.1\r\nHost: tv\r\nIf-None-Match:  \"abc\" \r\nAccept: */*\r\n\r\nleftover";
        let request = Request { method: "GET", path: "/stage.js", cached: Some("\"abc\""), head: head.len() - 8, ..Request::default() };
        assert_eq!(parse(head), Parse::Done(request));
        // A proxy's absolute form, HTTP/1.0.
        let proxied: &[u8] = b"GET http://192.168.1.20/events HTTP/1.0\r\n\r\n";
        let head = proxied.len();
        assert_eq!(parse(proxied), Parse::Done(Request { method: "GET", path: "/events", head, close: true, ..Request::default() }));
        // Kept open unless the device says otherwise.
        let closes = |head: &str| matches!(parse(head.as_bytes()), Parse::Done(r) if r.close);
        assert!(!closes("GET / HTTP/1.1\r\nConnection: keep-alive\r\n\r\n") && !closes("GET / HTTP/1.1\r\n\r\n"));
        assert!(closes("GET / HTTP/1.1\r\nConnection: Upgrade, Close\r\n\r\n"));
        assert!(!closes("GET / HTTP/1.0\r\nConnection: keep-alive\r\n\r\n"));
        let bare: &[u8] = b"GET http://tv HTTP/1.1\r\n\r\n";
        let head = bare.len();
        assert_eq!(parse(bare), Parse::Done(Request { method: "GET", path: "/", head, ..Request::default() }));
        // A phone's command and its stream.
        let command = b"POST /remote/api HTTP/1.1\r\nContent-Type: application/json; charset=utf-8\r\nX-Pin: 123456\r\n\
Content-Length: 15\r\n\r\n{\"cmd\":\"next\"}";
        let Parse::Done(request) = parse(command) else { panic!() };
        assert_eq!((request.pin, request.json, request.length), (Some("123456"), true, Some(15)));
        assert_eq!(&command[request.head..], b"{\"cmd\":\"next\"}");
        let Parse::Done(stream) = parse(b"GET /events?v=1&key=0a1b#x HTTP/1.1\r\n\r\n") else { panic!() };
        assert_eq!((stream.path, stream.query_key, stream.pin), ("/events", Some("0a1b"), None));
    }

    /// The server says how long a connection stays open; an error, or a GET with a body, always closes it.
    #[test]
    fn an_answer_keeps_the_connection_unless_it_must_close() {
        let keep = Some(std::time::Duration::from_secs(5));
        let Reply::Bytes(page) = reply(parse(b"GET /stage HTTP/1.1\r\n\r\n")) else { panic!() };
        let page = String::from_utf8(page.bytes(keep)).unwrap();
        assert!(page.contains("\r\nConnection: keep-alive\r\nKeep-Alive: timeout=5\r\n\r\n<!DOCTYPE html>"), "{page}");
        for bad in [&b"GET / HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc"[..], b"GET /nothing HTTP/1.1\r\n\r\n", b"PUT / HTTP/1.1\r\n\r\n"] {
            let Reply::Bytes(answer) = reply(parse(bad)) else { panic!() };
            assert!(String::from_utf8(answer.bytes(keep)).unwrap().contains("\r\nConnection: close\r\n\r\n"));
        }
    }

    #[test]
    fn a_request_still_arriving_waits_and_a_huge_one_is_refused() {
        assert_eq!(parse(b""), Parse::Partial);
        assert_eq!(parse(b"GET / HTTP/1.1\r\nHost: tv\r\n"), Parse::Partial);
        let mut huge = b"GET / HTTP/1.1\r\nX: ".to_vec();
        huge.resize(MAX_HEAD, b'a');
        assert_eq!(parse(&huge), Parse::Bad(431));
        huge.extend_from_slice(b"\r\n\r\n");
        assert_eq!(parse(&huge), Parse::Bad(431));
    }

    #[test]
    fn malformed_requests_are_answered_400_never_a_panic() {
        let bad: [&[u8]; 18] = [
            b"\r\n\r\n",
            b"GET\r\n\r\n",
            b"GET /\r\n\r\n",
            b"GET / HTTP/2.0\r\n\r\n",
            b"get / HTTP/1.1\r\n\r\n",
            b"GET  / HTTP/1.1\r\n\r\n",
            b"GET / HTTP/1.1 extra\r\n\r\n",
            b"GET stage HTTP/1.1\r\n\r\n",
            b"GET / HTTP/1.1\r\nNo colon here\r\n\r\n",
            b"GET / HTTP/1.1\r\nHost: tv\r\n folded\r\n\r\n",
            b"GET / HTTP/1.1\r\nBad Name: x\r\n\r\n",
            b"GET /\xff\xfe HTTP/1.1\r\n\r\n",
            b"POST /remote/api HTTP/1.1\r\nContent-Length: -1\r\n\r\n",
            b"POST /remote/api HTTP/1.1\r\nContent-Length: 1 2\r\n\r\n",
            b"POST /remote/api HTTP/1.1\r\nContent-Length: 2\r\nContent-Length: 2\r\n\r\n",
            b"POST /remote/api HTTP/1.1\r\nContent-Length: \r\n\r\n",
            b"POST /remote/api HTTP/1.1\r\nContent-Length: 0x10\r\n\r\n",
            b"POST /remote/api HTTP/1.1\r\nContent-Length: 99999999999999999999\r\n\r\n",
        ];
        for head in bad {
            assert_eq!(parse(head), Parse::Bad(400), "{}", String::from_utf8_lossy(head));
            assert!(text(reply(parse(head))).starts_with("HTTP/1.1 400 "));
        }
        // A web site whose name leads here.
        for host in ["192.168.1.20:8080", "192.168.1.20", "tv", "Mac.local:8080", "[fe80::1]:80", "localhost:8080", "pc.home.arpa."] {
            let head = format!("GET /words HTTP/1.1\r\nHost: {host}\r\n\r\n");
            assert!(matches!(parse(head.as_bytes()), Parse::Done(_)), "{host}");
        }
        for host in ["evil.example", "evil.example:8080", "192.168.1.20.evil.example", "notlocal.example."] {
            let head = format!("GET /words HTTP/1.1\r\nHost: {host}\r\n\r\n");
            assert_eq!(parse(head.as_bytes()), Parse::Bad(421), "{host}");
        }
        // Noise of every kind: answered or waited for, never a panic.
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        for _ in 0..2000 {
            let len = (seed % 300) as usize;
            let bytes: Vec<u8> = (0..len)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    let alphabet = b"GETPOS /\r\n: HTP1.x?pin=Content-Length0";
                    alphabet[(seed % alphabet.len() as u64) as usize]
                })
                .collect();
            _ = reply(parse(&bytes));
        }
    }

    #[test]
    fn routes_serve_the_pages_and_nothing_else() {
        let root = get("/");
        assert!(root.starts_with("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n"), "{root}");
        assert!(root.contains("href=\"/stage\"") && root.contains("href=\"/remote\"") && root.contains("Stage screen"));
        // Typed on a TV: case and a slash at the end don't matter.
        for path in ["/stage", "/STAGE", "/Stage/"] {
            let page = get(path);
            assert!(page.starts_with("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n"), "{path}");
            assert!(page.contains("Cache-Control: no-cache\r\n") && page.contains("Content-Security-Policy: "));
            assert!(page.contains(&format!("src=\"/stage.js?v={VERSION}\"")), "{page}");
            assert!(page.contains(&format!("\"v\":{VERSION}")) && page.contains("\"NEXT\":\"NEXT\""), "{page}");
        }
        // The QR code's capitals, with the PIN that signs in.
        for path in ["/remote", "/remote/", "/REMOTE/123456", "/remote/000000"] {
            let page = get(path);
            assert!(page.starts_with("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n"), "{path}");
            assert!(page.contains("\"Type the PIN\":\"Type the PIN\""), "{page}");
            assert!(page.contains(&format!("src=\"/remote.js?v={VERSION}\"")) && page.contains("rel=\"manifest\""));
            // One script and one style sheet: the tabs' are joined to the remote's.
            assert!(!page.contains("/tabs/") && page.matches("<script src=").count() == 1, "{page}");
        }
        let phones = match reply(parse(b"GET /Words/ HTTP/1.1\r\n\r\n")) {
            Reply::WordsPage(page) => text(Reply::Bytes(page)),
            other => panic!("the server must check the switch first: {other:?}"),
        };
        assert!(phones.contains(&format!("src=\"/words.js?v={VERSION}\"")) && phones.contains("\"Larger text\":\"Larger text\""));
        assert!(get("/stream").starts_with("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n"));
        for page in [get("/"), get("/stage"), get("/remote"), get("/stream"), phones] {
            assert!(!page.contains("{{"), "a placeholder was left: {page}");
        }
        for (path, kind, _) in FILES {
            assert!(get(path).contains(&format!("Content-Type: {kind}\r\n")), "{path}");
        }
        assert_eq!(get("/events"), "Events");
        assert_eq!(get("/events?key=0a1b"), "PhoneEvents { key: \"0a1b\" }");
        // A reader's stream, whatever else the address says; never a screen's or a phone's by mistake.
        assert_eq!(get("/events?for=words"), "Words { captions: false, page: None }");
        assert_eq!(get("/events?captions=1&page=ff&for=words&key=0a1b"), "Words { captions: true, page: Some(255) }");
        for odd in ["xyz", "", "-1", "11112222333344445"] {
            assert_eq!(get(&format!("/events?for=words&page={odd}&captions=yes")), "Words { captions: false, page: None }");
        }
        assert_eq!(get("/events?for=stream&captions=1"), "Stream");
        for other in ["", "stage", "WORDS", "words%20"] {
            assert!(get(&format!("/events?for={other}")).starts_with("HTTP/1.1 404 "), "{other}");
        }
        // A PIN in the address signs nothing in: that stream is a screen's.
        assert_eq!(get("/events?pin=123456"), "Events");
        for path in ["/remote/12345", "/remote/1234567", "/remote/abcdef", "/remote/api", "/favicon.ico", "/../etc/passwd", "/stage.html", "/tabs/live.js"] {
            assert!(get(path).starts_with("HTTP/1.1 404 Not Found\r\n"), "{path}");
        }
        let wrong = text(reply(parse(b"POST /stage HTTP/1.1\r\nContent-Length: 0\r\n\r\n")));
        assert!(wrong.starts_with("HTTP/1.1 405 Method Not Allowed\r\n") && wrong.contains("\r\nAllow: GET, POST\r\n"));
        assert!(text(reply(parse(b"PUT /remote/api HTTP/1.1\r\n\r\n"))).starts_with("HTTP/1.1 405 "));
        assert!(String::from_utf8_lossy(EVENTS_HEAD).contains("text/event-stream"));
        assert_eq!(event("stage", "{}"), b"event: stage\ndata: {}\n\n");
    }

    #[test]
    fn a_command_needs_json_a_length_and_a_small_body() {
        let json = "Content-Type: application/json\r\n";
        assert_eq!(post(&format!("{json}X-Pin: 123456\r\nContent-Length: 15\r\n")), Reply::Command { pin: Some("123456".into()), length: 15 });
        assert_eq!(post(&format!("{json}Content-Length: 15\r\n")), Reply::Command { pin: None, length: 15 });
        // A form a page on another site could send without asking: refused before its PIN is looked at.
        assert!(text(post("Content-Type: text/plain\r\nX-Pin: 1\r\nContent-Length: 15\r\n")).starts_with("HTTP/1.1 415 "));
        assert!(text(post(&format!("{json}X-Pin: 1\r\n"))).starts_with("HTTP/1.1 411 "));
        assert!(text(post(&format!("{json}X-Pin: 1\r\nTransfer-Encoding: chunked\r\n"))).starts_with("HTTP/1.1 400 "));
        let big = format!("{json}X-Pin: 1\r\nContent-Length: {}\r\n", MAX_BODY + 1);
        assert!(text(post(&big)).starts_with("HTTP/1.1 413 "));
        assert_eq!(post(&format!("{json}Content-Length: {MAX_BODY}\r\n")), Reply::Command { pin: None, length: MAX_BODY });
    }

    #[test]
    fn a_browsers_copy_is_kept_until_the_file_changes() {
        let first = get("/stage.css");
        let tag = first.lines().find_map(|l| l.strip_prefix("ETag: ")).unwrap();
        let again = |cached: &str| {
            text(reply(parse(format!("GET /stage.css HTTP/1.1\r\nIf-None-Match: {cached}\r\n\r\n").as_bytes())))
        };
        let same = again(tag);
        assert!(same.starts_with("HTTP/1.1 304 Not Modified\r\n") && same.ends_with("\r\n\r\n"), "{same}");
        assert!(!same.contains("Content-Length"));
        assert!(again(&format!("\"old\", W/{tag}")).starts_with("HTTP/1.1 304 "));
        assert!(again("\"old\"").starts_with("HTTP/1.1 200 OK\r\n"));
    }

    /// Filled in and hashed once per language, not at each request.
    #[test]
    fn a_page_is_made_once() {
        let pages = super::pages(&rust_i18n::locale());
        assert!(std::sync::Arc::ptr_eq(&pages, &super::pages(&rust_i18n::locale())));
        // Made in the language it is kept under, whatever the locale showing (tests run in English).
        let spanish = super::pages("es");
        let page = String::from_utf8_lossy(&spanish.remote.html).into_owned();
        assert!(page.contains(r#"lang="es""#) && page.contains("Bloqueado por el operador") && page.contains(r#""lang":"es""#));
        assert!(!String::from_utf8_lossy(&pages.remote.html).contains("Bloqueado por el operador"));
        assert_eq!(super::TAGS[0], super::fnv(super::FILES[0].2, 0xcbf2_9ce4_8422_2325));
    }

    /// A file at this build's address is kept for good, anything else is asked again; text goes gzipped to a browser
    /// that takes it, and comes out the same.
    #[test]
    fn files_are_kept_by_build_and_gzipped() {
        let with = |path: &str, headers: &str| {
            let Reply::Bytes(answer) = reply(parse(format!("GET {path} HTTP/1.1\r\n{headers}\r\n").as_bytes())) else { panic!() };
            let bytes = answer.bytes(None);
            let at = bytes.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
            (String::from_utf8_lossy(&bytes[..at]).into_owned(), bytes[at..].to_vec())
        };
        let (head, _) = with(&format!("/remote.js?v={VERSION}"), "");
        assert!(head.contains("Cache-Control: max-age=31536000, immutable\r\n"), "{head}");
        // A page is never kept: its address stays the same across builds, whatever its query says.
        for old in ["/remote.js?v=1", "/remote.js", &format!("/stage?v={VERSION}"), &format!("/remote?v={VERSION}")] {
            assert!(with(old, "").0.contains("Cache-Control: no-cache\r\n"), "{old}");
        }
        let gzip = "Accept-Encoding: gzip, deflate, br\r\n";
        for path in ["/remote.js", "/stage.css", "/remote", "/icon.svg"] {
            let (plain_head, plain) = with(path, "");
            let (head, body) = with(path, gzip);
            assert!(!plain_head.contains("Content-Encoding") && plain_head.contains("Vary: Accept-Encoding\r\n"));
            assert!(head.contains("Content-Encoding: gzip\r\n") && body.len() < plain.len() / 2, "{path}: {head}");
            let mut back = vec![];
            std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&body[..]), &mut back).unwrap();
            assert_eq!(back, plain, "{path}");
            // Its own tag: a 304 is never for the other encoding.
            let tag = head.lines().find_map(|l| l.strip_prefix("ETag: ")).unwrap();
            assert!(!plain_head.contains(tag));
            assert!(with(path, &format!("{gzip}If-None-Match: {tag}\r\n")).0.starts_with("HTTP/1.1 304 "));
        }
        assert!(!with("/icon-512.png", gzip).0.contains("Content-Encoding"), "a PNG is compressed already");
        assert!(!with("/remote.js", "Accept-Encoding: gzip;q=0, identity\r\n").0.contains("Content-Encoding"));
    }

    #[test]
    fn the_remotes_words_are_read_from_its_scripts() {
        let js = r#"t('Next'); R.t("That's it"); split('%{'); t(label); t('It\'s \\ here', { n: 1 }); at('x'); t('unended"#;
        assert_eq!(super::script_words(js), ["Next", "That's it", "It's \\ here"]);
        let words = super::words_of("/remote.js");
        for word in ["Next", "Locked by the operator", "Type the PIN", "Live", "Service", "Undo"] {
            assert!(words.iter().any(|w| w == word), "{word} in {words:?}");
        }
    }

    /// Every answer to a phone is JSON without a CORS header: a page on another site can never read it.
    #[test]
    fn no_answer_lets_another_site_in() {
        let answer = String::from_utf8(super::json(401, "{\"ok\":false}").bytes(None)).unwrap();
        assert!(answer.starts_with("HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\n"), "{answer}");
        for page in [answer, get("/remote"), get("/"), get("/tabs/live.js")] {
            assert!(!page.to_ascii_lowercase().contains("access-control-"), "{page}");
        }
    }
}
