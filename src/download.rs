//! The one thing the app gets from the internet, and only when someone presses Download: a Bible, as a file that never
//! changes under its address. The request says nothing about who asks (`platform::fetch`), and what comes back is read
//! only if its size and SHA-256 are the ones below.
use crate::bible::{self, ParsedBible};
use crate::platform::{self, FetchError};
use sha2::{Digest as _, Sha256};
use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// As in its file, and as the sample service's passage names it.
pub const BIBLE: &str = "King James Version";
pub const SITE: &str = "worship.tellbadi.com";
/// `scripts/starter.py` writes these three with the file, which is in `site/public/bibles/` with those of older versions.
const FILE: &str = "https://worship.tellbadi.com/bibles/kjv-0be9af1f.xml.gz";
const SIZE: usize = 1315488;
const SHA256: &str = "0be9af1f7af632bb233921ef3892b9777e9a6fc9b567cf5fe864fb328e5211f3";
/// Offers the same file to a web browser, for a computer that is never online.
pub const PAGE: &str = "https://worship.tellbadi.com/#bible";

pub fn size() -> String {
    format!("{:.1} MB", SIZE as f64 / 1e6)
}

pub fn rights() -> Cow<'static, str> {
    t!("King James Version: public domain, except in the United Kingdom, where the Crown holds the right to print it \
        (letters patent).")
}

/// What to know before pressing Download.
pub fn about() -> Cow<'static, str> {
    t!("%{size} from %{site}. Worship Badi connects to the internet only when you press Download, only to fetch this one \
        file, and sends nothing about you.", size = size(), site = SITE)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    Offline,
    Site,
    Insecure,
    /// Not the file: by far the likeliest is a Wi-Fi login page.
    Wrong,
    NoDownloader,
    DiskFull,
    Library(String),
}

impl Problem {
    pub fn text(&self) -> Cow<'static, str> {
        match self {
            Problem::Offline => t!("This computer isn't connected to the internet. Connect it and try again, or bring the file \
                over from another computer: the download page shows how."),
            Problem::Site => t!("%{site} can't be reached right now. Try again in a few minutes.", site = SITE),
            Problem::Insecure => t!("No safe connection to %{site}. A Wi-Fi login page may be in the way: open a web browser and \
                sign in. Also check this computer's date and time.", site = SITE),
            Problem::Wrong => t!("What came back isn't the Bible file, so nothing was added. Usually a Wi-Fi login page answered \
                instead: open a web browser, sign in, then try again."),
            Problem::NoDownloader => t!("This system has no program to download with. Install curl or wget and try again, or get \
                the file from the download page in a web browser."),
            Problem::DiskFull => t!("This computer's disk is full, so nothing was added. Free some space, then try again."),
            Problem::Library(error) => t!("The Bible couldn't be added to your library: %{error}", error = error),
        }
    }

    /// For the QA channel.
    pub fn name(&self) -> &'static str {
        match self {
            Problem::Offline => "offline",
            Problem::Site => "site",
            Problem::Insecure => "insecure",
            Problem::Wrong => "wrong",
            Problem::NoDownloader => "no_downloader",
            Problem::DiskFull => "disk_full",
            Problem::Library(_) => "library",
        }
    }

    pub fn of_library(e: &anyhow::Error) -> Problem {
        if crate::backup::disk_full(e) { Problem::DiskFull } else { Problem::Library(format!("{e:#}")) }
    }
}

impl From<FetchError> for Problem {
    fn from(e: FetchError) -> Problem {
        match e {
            FetchError::Offline => Problem::Offline,
            FetchError::Unreachable(_) | FetchError::Cancelled => Problem::Site,
            FetchError::Insecure(_) => Problem::Insecure,
            FetchError::Unexpected(_) => Problem::Wrong,
            FetchError::NoDownloader => Problem::NoDownloader,
        }
    }
}

/// One at a time, whichever window it was asked for in.
#[derive(Default)]
pub enum Download {
    #[default]
    Idle,
    Running { percent: u8, stop: Arc<AtomicBool> },
    /// The file is whole and good, and goes into the library.
    Adding,
    Failed(Problem),
}

impl gpui_kit::Global for Download {}

impl Download {
    /// None: one is under way. The flag stops this one and tells it from a later one.
    pub fn start(&mut self) -> Option<Arc<AtomicBool>> {
        if matches!(self, Download::Running { .. } | Download::Adding) {
            return None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        *self = Download::Running { percent: 0, stop: stop.clone() };
        Some(stop)
    }

    /// Too late once it goes into the library. Also takes a failure's message away.
    pub fn cancel(&mut self) {
        match self {
            Download::Adding => return,
            Download::Running { stop, .. } => stop.store(true, Ordering::Relaxed),
            Download::Idle | Download::Failed(_) => {}
        }
        *self = Download::Idle;
    }

    /// False: that one was cancelled, and what it still says counts for nothing.
    pub fn hears(&self, of: &Arc<AtomicBool>) -> bool {
        matches!(self, Download::Running { stop, .. } if Arc::ptr_eq(stop, of))
    }

    pub fn got(&mut self, of: &Arc<AtomicBool>, now: u8) {
        if let Download::Running { percent, stop } = self
            && Arc::ptr_eq(stop, of)
        {
            *percent = now;
        }
    }

    /// For the QA channel.
    pub fn name(&self) -> &'static str {
        match self {
            Download::Idle => "idle",
            Download::Running { .. } => "running",
            Download::Adding => "adding",
            Download::Failed(problem) => problem.name(),
        }
    }
}

/// None when `stop` was set. Blocks for as long as it takes: not for the main thread or the shared background ones.
pub fn get(stop: &AtomicBool, percent: &mut dyn FnMut(u8)) -> Result<Option<ParsedBible>, Problem> {
    match address() {
        Some(url) => get_from(&url, stop, percent),
        None => Err(Problem::Offline),
    }
}

/// Under the QA channel only the driver's own server is ever asked, and without one nothing is.
fn address() -> Option<Cow<'static, str>> {
    if crate::qa::on() { DRIVEN.lock().ok()?.clone().map(Cow::Owned) } else { Some(FILE.into()) }
}

static DRIVEN: Mutex<Option<String>> = Mutex::new(None);

pub fn qa_from(url: String) {
    if let Ok(mut driven) = DRIVEN.lock() {
        *driven = Some(url);
    }
}

fn get_from(url: &str, stop: &AtomicBool, percent: &mut dyn FnMut(u8)) -> Result<Option<ParsedBible>, Problem> {
    let mut last = 0;
    let fetched = platform::fetch(url, SIZE, &mut |got| {
        let now = (got * 100 / SIZE) as u8;
        if now != last {
            last = now;
            percent(now);
        }
        !stop.load(Ordering::Relaxed)
    });
    match fetched {
        Ok(bytes) => read(&bytes).map(Some),
        Err(FetchError::Cancelled) => Ok(None),
        Err(e) => {
            log::error!("the Bible wasn't downloaded: {e:?}");
            Err(e.into())
        }
    }
}

fn read(bytes: &[u8]) -> Result<ParsedBible, Problem> {
    if !is_the_file(bytes) {
        log::error!("the Bible wasn't downloaded: what came back is another file, {} bytes long", bytes.len());
        return Err(Problem::Wrong);
    }
    let parsed = bible::unzipped(bytes.into()).and_then(|xml| bible::parse_bible(&xml, BIBLE));
    parsed.inspect_err(|e| log::error!("{e:#}")).map_err(|e| Problem::Library(format!("{e:#}")))
}

fn is_the_file(bytes: &[u8]) -> bool {
    bytes.len() == SIZE && sha256(bytes) == SHA256
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{BIBLE, Download, FILE, PAGE, Problem, SHA256, SITE, SIZE, get_from, is_the_file, read, sha256};
    use crate::remote::test_site::{self, Answer};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};

    fn public() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("site/public")
    }

    pub(crate) fn file() -> Vec<u8> {
        std::fs::read(public().join(FILE.strip_prefix("https://worship.tellbadi.com/").unwrap())).unwrap()
    }

    #[test]
    fn the_site_has_the_file_the_app_asks_for() {
        let file = file();
        assert_eq!((file.len(), sha256(&file).as_str()), (SIZE, SHA256));
        assert!([FILE, PAGE].iter().all(|url| url.starts_with(&format!("https://{SITE}/"))));
        let page = std::fs::read_to_string(public().join("index.html")).unwrap();
        let name = FILE.rsplit('/').next().unwrap();
        assert!(page.contains(&format!("href=\"bibles/{name}\"")) && page.contains("id=\"bible\""));
        let headers = std::fs::read_to_string(public().join("_headers")).unwrap();
        assert!(headers.contains("/bibles/*\n  Cache-Control: public, max-age=31536000, immutable"));
    }

    /// Released apps ask for theirs by address, size and hash: a file is never changed or removed, only added.
    #[test]
    fn every_bible_on_the_site_is_named_after_its_content() {
        for entry in std::fs::read_dir(public().join("bibles")).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let hash = sha256(&std::fs::read(&path).unwrap());
            assert!(name.ends_with(&format!("-{}.xml.gz", &hash[..8])), "{name} is {hash}");
        }
    }

    #[test]
    fn only_the_file_itself_is_read() {
        let file = file();
        let parsed = read(&file).unwrap();
        assert_eq!((parsed.name.as_str(), parsed.books.len(), parsed.verses.len()), (BIBLE, 66, 31_102));
        let mut altered = file.clone();
        altered[SIZE / 2] ^= 1;
        let mut page = b"<!doctype html><title>Sign in to Church Wi-Fi</title>".to_vec();
        for wrong in [&file[..SIZE - 1], &[&file[..], &[0]].concat(), &altered, &page, &[]] {
            assert!(!is_the_file(wrong));
            assert_eq!(read(wrong).err(), Some(Problem::Wrong));
        }
        page.resize(SIZE, b' ');
        assert_eq!(read(&page).err(), Some(Problem::Wrong));
    }

    #[test]
    fn a_download_ends_in_the_bible_or_says_why_not() {
        let get = |answer| {
            let site = test_site::start(answer);
            get_from(&site.url, &AtomicBool::new(false), &mut |_| {}).map(|bible| bible.unwrap().verses.len())
        };
        assert_eq!(get(Answer::File(file())), Ok(31_102));
        assert_eq!(get(Answer::File(b"<html>Sign in</html>".to_vec())), Err(Problem::Wrong));
        assert_eq!(get(Answer::File([file(), vec![0; 200_000]].concat())), Err(Problem::Wrong));
        assert_eq!(get(Answer::Redirect("http://127.0.0.1:1/login".into())), Err(Problem::Wrong));
        assert_eq!(get(Answer::Status(404)), Err(Problem::Site));

        let (stop, mut heard) = (AtomicBool::new(false), vec![]);
        let site = test_site::start(Answer::Stuck(file()[..SIZE / 2].to_vec(), SIZE));
        let got = get_from(&site.url, &stop, &mut |percent| {
            heard.push(percent);
            stop.store(percent >= 40, Ordering::Relaxed);
        });
        assert!(matches!(got, Ok(None)) && heard.is_sorted() && matches!(heard.last(), Some(40..=50)), "{heard:?}");
    }

    #[test]
    fn one_runs_at_a_time_and_a_cancelled_one_is_not_heard() {
        let mut download = Download::default();
        let first = download.start().unwrap();
        assert!(download.start().is_none(), "pressed twice");
        assert!(download.hears(&first));
        download.cancel();
        assert!(first.load(Ordering::Relaxed) && !download.hears(&first) && matches!(download, Download::Idle));

        let second = download.start().unwrap();
        assert!(download.hears(&second) && !download.hears(&first), "the cancelled one ends later");
        download.got(&second, 40);
        download.got(&first, 90);
        assert!(matches!(download, Download::Running { percent: 40, .. }));
        download = Download::Adding;
        download.cancel();
        assert!(matches!(download, Download::Adding) && download.start().is_none(), "too late to cancel");

        download = Download::Failed(Problem::Offline);
        let again = download.start().expect("a click after a failure tries again");
        assert!(!again.load(Ordering::Relaxed));
        download = Download::Failed(Problem::Wrong);
        download.cancel();
        assert!(matches!(download, Download::Idle), "its message can be put away");
    }

    #[test]
    fn a_full_disk_is_told_from_other_troubles() {
        use rusqlite::{Error, ffi};
        let failed = |code| anyhow::Error::from(Error::SqliteFailure(ffi::Error::new(code), None)).context("adding the Bible");
        assert_eq!(Problem::of_library(&failed(ffi::SQLITE_FULL)), Problem::DiskFull);
        assert!(matches!(Problem::of_library(&failed(ffi::SQLITE_READONLY)), Problem::Library(_)));
    }
}
