//! What the systems' own downloaders share. Only `src/download.rs` calls them: the guard test in `src/remote/mod.rs`.
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// All the request says of who asks: no version, no system.
pub(super) const USER_AGENT: &str = "Worship-Badi";
/// Seconds without an answer or another byte.
pub(super) const PATIENCE: u32 = 30;
/// Seconds for the whole file: 1.3 MB at 15 kbit/s.
pub(super) const LONGEST: u32 = 12 * 60;

#[derive(Clone, Debug, PartialEq)]
pub enum FetchError {
    /// The site's address couldn't be looked up, or the system says it is offline.
    Offline,
    Unreachable(String),
    /// No connection to trust: something in between answers for the site, or this computer's clock is wrong.
    Insecure(String),
    Unexpected(String),
    /// This system has no program to download with.
    #[cfg_attr(any(target_os = "macos", target_os = "windows"), allow(dead_code))]
    NoDownloader,
    Cancelled,
}

pub(super) enum Event {
    Data(Vec<u8>),
    End(Result<(), FetchError>),
}

/// Never keeps more than `size` bytes. `progress` hears how many there are, several times a second, and ends it with
/// false.
pub(super) fn collect(events: &Receiver<Event>, size: usize, progress: &mut dyn FnMut(usize) -> bool) -> Result<Vec<u8>, FetchError> {
    // Past the system's own limits, whose errors say more.
    let (patience, longest) = (Duration::from_secs(u64::from(PATIENCE) + 5), Duration::from_secs(u64::from(LONGEST) + 5));
    let started = Instant::now();
    let (mut bytes, mut heard) = (Vec::with_capacity(size), started);
    loop {
        if !progress(bytes.len()) {
            return Err(FetchError::Cancelled);
        }
        if heard.elapsed() > patience || started.elapsed() > longest {
            return Err(FetchError::Unreachable("it took too long".into()));
        }
        match events.recv_timeout(Duration::from_millis(100)) {
            Ok(Event::Data(more)) if more.len() > size - bytes.len() => {
                return Err(FetchError::Unexpected(format!("it is longer than {size} bytes")));
            }
            Ok(Event::Data(more)) => {
                bytes.extend_from_slice(&more);
                heard = Instant::now();
            }
            Ok(Event::End(end)) => return end.map(|()| bytes),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(FetchError::Unreachable("it ended without a word".into())),
        }
    }
}

/// No redirect is followed: the file never moves, and one is a Wi-Fi login page's usual answer.
pub(super) fn status(code: u32) -> Result<(), FetchError> {
    match code {
        200 => Ok(()),
        // 511: "Network Authentication Required", made for login pages.
        201..=399 | 511 => Err(FetchError::Unexpected(format!("the answer was HTTP {code}"))),
        _ => Err(FetchError::Unreachable(format!("the answer was HTTP {code}"))),
    }
}

#[derive(Debug, PartialEq)]
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) struct Address<'a> {
    pub secure: bool,
    pub host: &'a str,
    pub port: u16,
    pub path: &'a str,
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn address(url: &str) -> Option<Address<'_>> {
    let (scheme, rest) = url.split_once("://")?;
    let secure = match scheme {
        "https" => true,
        "http" => false,
        _ => return None,
    };
    let (host, path) = rest.split_at(rest.find('/')?);
    let (host, port) = match host.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (host, if secure { 443 } else { 80 }),
    };
    (!host.is_empty()).then_some(Address { secure, host, port, path })
}

#[cfg(test)]
pub(super) mod tests {
    use super::{Address, Event, FetchError, address, collect, status};
    use crate::remote::test_site::{self, Answer};
    use std::sync::mpsc::channel;

    #[test]
    fn it_never_keeps_more_than_the_file() {
        let (tell, events) = channel();
        for _ in 0..3 {
            tell.send(Event::Data(vec![7; 40])).unwrap();
        }
        let mut heard = vec![];
        let got = collect(&events, 100, &mut |n| {
            heard.push(n);
            true
        });
        assert!(matches!(got, Err(FetchError::Unexpected(_))), "{got:?}");
        assert_eq!(heard, [0, 40, 80]);
    }

    #[test]
    fn it_ends_as_the_system_says_or_when_told_to() {
        let (tell, events) = channel();
        tell.send(Event::Data(vec![1, 2])).unwrap();
        tell.send(Event::End(Ok(()))).unwrap();
        assert_eq!(collect(&events, 100, &mut |_| true), Ok(vec![1, 2]));
        tell.send(Event::Data(vec![1, 2])).unwrap();
        tell.send(Event::End(Err(FetchError::Offline))).unwrap();
        assert_eq!(collect(&events, 100, &mut |_| true), Err(FetchError::Offline));
        assert_eq!(collect(&events, 100, &mut |_| false), Err(FetchError::Cancelled));
        drop(tell);
        assert!(matches!(collect(&events, 100, &mut |_| true), Err(FetchError::Unreachable(_))));
    }

    #[test]
    fn only_a_plain_200_is_an_answer() {
        assert_eq!(status(200), Ok(()));
        for code in [204, 206, 301, 302, 304, 307, 511] {
            assert!(matches!(status(code), Err(FetchError::Unexpected(_))), "{code}");
        }
        for code in [403, 404, 407, 500, 503] {
            assert!(matches!(status(code), Err(FetchError::Unreachable(_))), "{code}");
        }
    }

    #[test]
    fn an_address_comes_apart() {
        let file = address("https://example.org/bibles/a.gz");
        assert_eq!(file, Some(Address { secure: true, host: "example.org", port: 443, path: "/bibles/a.gz" }));
        let local = address("http://127.0.0.1:8080/");
        assert_eq!(local, Some(Address { secure: false, host: "127.0.0.1", port: 8080, path: "/" }));
        for bad in ["example.org/a", "ftp://example.org/a", "https://example.org", "https:///a", "http://a:b/"] {
            assert_eq!(address(bad), None, "{bad}");
        }
    }

    type Fetch = fn(&str, usize, &mut dyn FnMut(usize) -> bool) -> Result<Vec<u8>, FetchError>;

    /// What every system's downloader must do, against a server on this computer.
    pub(in crate::platform) fn behaves(fetch: Fetch) {
        let file: Vec<u8> = (0..300_000u32).map(|n| (n % 251) as u8).collect();
        let all = |url: &str| fetch(url, file.len(), &mut |_| true);

        let site = test_site::start(Answer::File(file.clone()));
        let mut most = 0;
        let got = fetch(&site.url, file.len(), &mut |n| {
            most = most.max(n);
            true
        });
        assert!(got.as_deref() == Ok(&file[..]), "{:?}", got.map(|bytes| bytes.len()));
        assert_eq!(most, file.len());
        let asked = site.requests();
        assert_eq!(asked.len(), 1);
        let (first, headers) = asked[0].split_once("\r\n").unwrap();
        assert_eq!(first, "GET /bible.gz HTTP/1.1");
        for line in headers.lines().filter(|line| !line.is_empty()) {
            let (name, value) = line.split_once(": ").unwrap();
            let allowed = match name.to_ascii_lowercase().as_str() {
                "host" => value.starts_with("127.0.0.1:"),
                "user-agent" => value == "Worship-Badi",
                "accept" | "accept-language" => value == "*/*" || value == "*",
                "accept-encoding" => value == "identity",
                "connection" => value.eq_ignore_ascii_case("keep-alive"),
                _ => false,
            };
            assert!(allowed, "the request also says {line:?}");
        }

        let site = test_site::start(Answer::File([&file[..], &file[..]].concat()));
        assert!(matches!(all(&site.url), Err(FetchError::Unexpected(_))));
        let short = test_site::start(Answer::File(file[..1000].to_vec()));
        assert_eq!(all(&short.url).as_deref(), Ok(&file[..1000]));

        let elsewhere = test_site::start(Answer::File(file.clone()));
        let site = test_site::start(Answer::Redirect(elsewhere.url.clone()));
        let got = all(&site.url);
        assert!(!matches!(&got, Ok(bytes) if bytes.len() == file.len()), "it followed a redirect");
        assert!(matches!(got, Err(FetchError::Unexpected(_))), "{got:?}");
        assert!(elsewhere.requests().is_empty(), "it asked where the redirect pointed");

        let site = test_site::start(Answer::Status(404));
        assert!(matches!(all(&site.url), Err(FetchError::Unreachable(_))));
        assert_eq!(site.requests().len(), 1, "it tried again by itself");
        let closed = test_site::start(Answer::Status(404)).url.clone();
        assert!(matches!(all(&closed), Err(FetchError::Unreachable(_))));

        let site = test_site::start(Answer::Stuck(file[..1000].to_vec(), file.len()));
        let started = std::time::Instant::now();
        assert_eq!(fetch(&site.url, file.len(), &mut |n| n < 1000), Err(FetchError::Cancelled));
        assert!(started.elapsed().as_secs() < 10);
    }
}
