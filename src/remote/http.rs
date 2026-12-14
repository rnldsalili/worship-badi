//! The little HTTP/1.1 the pages need, by hand: one request per connection (`Connection: close`, except the event
//! stream), GET only, a cap on the request's size, and never a panic on what a broken or hostile device sends.
//! Pure: the server reads the bytes, this says what to answer.
use std::borrow::Cow;

/// The most a request's line and headers may take; a longer one is answered 431 and closed.
pub const MAX_HEAD: usize = 8 * 1024;

/// The pages, embedded: plain files, no build step, nothing fetched from anywhere else.
const STAGE_HTML: &str = include_str!("web/stage.html");
const STAGE_CSS: &str = include_str!("web/stage.css");
const STAGE_JS: &str = include_str!("web/stage.js");
const ICON: &str = include_str!("../../assets/icon/icon.svg");

/// The pages' build: an open page whose build differs reloads (`Stage.v`). FNV-1a of the files, folded to 32 bits
/// so JavaScript reads it exactly.
pub const VERSION: u32 = {
    let hash = fnv(STAGE_HTML.as_bytes(), fnv(STAGE_CSS.as_bytes(), fnv(STAGE_JS.as_bytes(), 0xcbf2_9ce4_8422_2325)));
    (hash ^ (hash >> 32)) as u32
};

const fn fnv(bytes: &[u8], mut hash: u64) -> u64 {
    let mut i = 0;
    while i < bytes.len() {
        hash = (hash ^ bytes[i] as u64).wrapping_mul(0x100_0000_01b3);
        i += 1;
    }
    hash
}

/// Words the stage page shows itself (the ticking timers' sentences, badges), in the language showing when the
/// page is served; a page made in another language reloads (`Stage.lang`). Text from the operator comes translated.
const PAGE_WORDS: [&str; 20] = [
    tk!("NEXT"),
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
];

/// A request's line and the one header that matters.
#[derive(Debug, PartialEq)]
pub struct Request<'a> {
    pub method: &'a str,
    /// Without the query.
    pub path: &'a str,
    /// `If-None-Match`: the page the browser already has.
    pub cached: Option<&'a str>,
}

#[derive(Debug, PartialEq)]
pub enum Parse<'a> {
    /// No blank line yet: read more.
    Partial,
    Done(Request<'a>),
    /// Answer with this status and close.
    Bad(u16),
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
    let path = match target.strip_prefix("http://") {
        Some(rest) => rest.find('/').map_or("/", |at| &rest[at..]),
        None if target.starts_with('/') => target,
        None => return Parse::Bad(400),
    };
    let path = path.split(['?', '#']).next().unwrap_or("/");
    let mut cached = None;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else { return Parse::Bad(400) };
        // Folded lines (a leading space) and names with spaces are refused, as RFC 9112 asks.
        if name.is_empty() || name.contains([' ', '\t']) {
            return Parse::Bad(400);
        }
        if name.eq_ignore_ascii_case("if-none-match") {
            cached = Some(value.trim());
        }
    }
    Parse::Done(Request { method, path, cached })
}

/// What to do with a request.
#[derive(Debug, PartialEq)]
pub enum Reply {
    /// Keep the connection as an event stream (`EVENTS_HEAD`, then the events).
    Events,
    /// Send these bytes and close.
    Bytes(Vec<u8>),
}

/// The answer to a parsed head (`Partial` has none yet: it reads as 400).
pub fn reply(parsed: Parse) -> Reply {
    let request = match parsed {
        Parse::Done(request) => request,
        Parse::Bad(status) => return Reply::Bytes(status_only(status)),
        Parse::Partial => return Reply::Bytes(status_only(400)),
    };
    if request.method != "GET" {
        return Reply::Bytes(status_only(405));
    }
    // Typed on a TV: any case, a slash at the end.
    let path = request.path.to_ascii_lowercase();
    let path = match path.trim_end_matches('/') {
        "" => "/",
        path => path,
    };
    let (kind, body): (&str, Cow<[u8]>) = match path {
        // Only the stage so far: once the phone remote exists (`/remote`, reserved), `/` becomes a page offering both.
        "/" => return Reply::Bytes(redirect("/stage")),
        "/events" => return Reply::Events,
        "/stage" => ("text/html; charset=utf-8", Cow::Owned(stage_page().into_bytes())),
        "/stage.css" => ("text/css; charset=utf-8", Cow::Borrowed(STAGE_CSS.as_bytes())),
        "/stage.js" => ("text/javascript; charset=utf-8", Cow::Borrowed(STAGE_JS.as_bytes())),
        "/icon.svg" => ("image/svg+xml", Cow::Borrowed(ICON.as_bytes())),
        _ => return Reply::Bytes(status_only(404)),
    };
    Reply::Bytes(file(kind, &body, request.cached))
}

/// The start of an event stream: `retry` makes a dropped page try again after 2 s.
pub const EVENTS_HEAD: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\n\
Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: keep-alive\r\n\r\nretry: 2000\n\n";

/// Sent every 10 s with nothing else to send: it keeps the connection open through routers that drop quiet ones
/// and tells the page's watchdog the computer is still there (a comment would reach no script).
pub const PING: &[u8] = b"event: ping\ndata: 1\n\n";

/// One event's bytes, the same for every screen.
pub fn event(name: &str, data: &str) -> Vec<u8> {
    format!("event: {name}\ndata: {data}\n\n").into_bytes()
}

/// The stage page with the language and the words it needs (`PAGE_WORDS`).
fn stage_page() -> String {
    let lang = rust_i18n::locale().to_string();
    let words: serde_json::Map<String, serde_json::Value> =
        PAGE_WORDS.iter().map(|&key| (key.to_string(), t!(key).into_owned().into())).collect();
    let config = serde_json::json!({ "v": VERSION, "lang": lang, "t": words });
    // Inside <script type="application/json">: no `</script>` may end it early.
    let config = config.to_string().replace('<', "\\u003c");
    let title = t!("Stage display").replace('&', "&amp;").replace('<', "&lt;");
    STAGE_HTML.replace("{{lang}}", &lang).replace("{{title}}", &title).replace("{{config}}", &config)
}

/// A file, or 304 when the browser's copy is the same: `no-cache` makes it ask each time, so an update of the app is
/// never hidden behind an old copy, and the ETag keeps asking cheap.
fn file(kind: &str, body: &[u8], cached: Option<&str>) -> Vec<u8> {
    let tag = format!("\"{:016x}\"", fnv(body, 0xcbf2_9ce4_8422_2325));
    let same = cached.is_some_and(|c| c.split(',').any(|t| t.trim().trim_start_matches("W/") == tag));
    // The page loads nothing from anywhere else, even if a song's words held markup (they are set as text anyway).
    let policy = "Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; \
                  connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n";
    let (status, length) = match same {
        true => ("304 Not Modified", String::new()),
        false => ("200 OK", format!("Content-Length: {}\r\n", body.len())),
    };
    let mut out = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\n{length}Cache-Control: no-cache\r\nETag: {tag}\r\n\
         X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n{policy}Connection: close\r\n\r\n"
    )
    .into_bytes();
    if !same {
        out.extend_from_slice(body);
    }
    out
}

/// A status with a short plain-text body.
fn status_only(status: u16) -> Vec<u8> {
    let (reason, allow) = match status {
        400 => ("Bad Request", ""),
        404 => ("Not Found", ""),
        405 => ("Method Not Allowed", "Allow: GET\r\n"),
        431 => ("Request Header Fields Too Large", ""),
        _ => ("Error", ""),
    };
    format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\n{allow}\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n{reason}\n",
        reason.len() + 1
    )
    .into_bytes()
}

fn redirect(to: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
    )
    .into_bytes()
}

#[cfg(test)]
mod tests {
    use super::{EVENTS_HEAD, MAX_HEAD, Parse, Reply, Request, VERSION, event, parse, reply};

    fn text(reply: Reply) -> String {
        match reply {
            Reply::Bytes(bytes) => String::from_utf8(bytes).unwrap(),
            Reply::Events => "events".into(),
        }
    }

    fn get(path: &str) -> String {
        text(reply(parse(format!("GET {path} HTTP/1.1\r\nHost: 192.168.1.20\r\n\r\n").as_bytes())))
    }

    #[test]
    fn a_browsers_request_is_read() {
        let head = b"GET /stage.js?x=1 HTTP/1.1\r\nHost: tv\r\nIf-None-Match:  \"abc\" \r\nAccept: */*\r\n\r\nleftover";
        assert_eq!(parse(head), Parse::Done(Request { method: "GET", path: "/stage.js", cached: Some("\"abc\"") }));
        // A proxy's absolute form, HTTP/1.0.
        let proxied = parse(b"GET http://192.168.1.20/events HTTP/1.0\r\n\r\n");
        assert_eq!(proxied, Parse::Done(Request { method: "GET", path: "/events", cached: None }));
        let bare = parse(b"GET http://tv HTTP/1.1\r\n\r\n");
        assert_eq!(bare, Parse::Done(Request { method: "GET", path: "/", cached: None }));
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
        let bad: [&[u8]; 12] = [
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
        ];
        for head in bad {
            assert_eq!(parse(head), Parse::Bad(400), "{}", String::from_utf8_lossy(head));
            assert!(text(reply(parse(head))).starts_with("HTTP/1.1 400 "));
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
                    let alphabet = b"GET /\r\n: HTP1.x";
                    alphabet[(seed % alphabet.len() as u64) as usize]
                })
                .collect();
            _ = reply(parse(&bytes));
        }
    }

    #[test]
    fn routes_serve_the_stage_and_nothing_else() {
        let root = get("/");
        assert!(root.starts_with("HTTP/1.1 302 Found\r\n") && root.contains("\r\nLocation: /stage\r\n"), "{root}");
        // Typed on a TV: case and a slash at the end don't matter.
        for path in ["/stage", "/STAGE", "/Stage/"] {
            let page = get(path);
            assert!(page.starts_with("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n"), "{path}");
            assert!(page.contains("Cache-Control: no-cache\r\n") && page.contains("Content-Security-Policy: "));
            assert!(page.contains(&format!("\"v\":{VERSION}")) && page.contains("\"NEXT\":\"NEXT\""), "{page}");
            assert!(!page.contains("{{"), "a placeholder was left: {page}");
        }
        assert!(get("/stage.js").contains("Content-Type: text/javascript"));
        assert!(get("/stage.css").contains("Content-Type: text/css"));
        assert!(get("/icon.svg").contains("Content-Type: image/svg+xml"));
        assert_eq!(get("/events"), "events");
        for path in ["/remote", "/favicon.ico", "/../etc/passwd", "/stage.html"] {
            assert!(get(path).starts_with("HTTP/1.1 404 Not Found\r\n"), "{path}");
        }
        let post = text(reply(parse(b"POST /stage HTTP/1.1\r\nContent-Length: 0\r\n\r\n")));
        assert!(post.starts_with("HTTP/1.1 405 Method Not Allowed\r\n") && post.contains("\r\nAllow: GET\r\n"));
        assert!(String::from_utf8_lossy(EVENTS_HEAD).contains("text/event-stream"));
        assert_eq!(event("stage", "{}"), b"event: stage\ndata: {}\n\n");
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
}
