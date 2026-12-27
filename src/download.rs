//! The one thing the app gets from the internet, and only when someone presses Download: one of these Bibles, as a file
//! that never changes under its address. The request says nothing about who asks (`platform::fetch`), and what comes back
//! is read only if its size and SHA-256 are the ones below.
use crate::bible::{self, ParsedBible};
use crate::platform::{self, FetchError};
use sha2::{Digest as _, Sha256};
use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub struct Bible {
    /// As in its file: a library that has a Bible of this name has this one.
    pub name: &'static str,
    /// Its name in English, a key for `t!`.
    pub language: &'static str,
    about: &'static str,
    rights: Rights,
    /// What the file says of its source and rights, which the library keeps; the King James Version's says nothing.
    notice: &'static str,
    file: &'static str,
    size: usize,
    sha256: &'static str,
}

enum Rights {
    /// A key for `t!`.
    Public(&'static str),
    /// The owner and the licence, the same in every language. The notice has the terms.
    Licence(&'static str),
}

const CEBUANO_NOTICE: &str = "Biblica® Open Ang Pulong sa Dios™. Katungod sa pagmantala © 2009, 2010, 2014, 2024 Biblica, Inc. \
    Biblica® Open Cebuano Contemporary Bible™. Copyright © 2009, 2010, 2014, 2024 by Biblica, Inc. “Biblica” narehistro kini \
    nga tatak sa United States Patent ug Trademark Office sa Biblica, Inc. Gigamit pinaagi sa pagtugot. “Biblica” is a \
    trademark registered in the United States Patent and Trademark Office by Biblica, Inc. Used with permission. \
    Licence: CC BY-SA 4.0, https://creativecommons.org/licenses/by-sa/4.0/. The original Work by its copyright holders is \
    available for free at www.biblica.com and open.bible. This copy comes from https://ebible.org/find/details.php?id=cebocb \
    and was changed by Worship Badi, not by Biblica: another file format, without the headings, psalm titles, footnotes and \
    cross-references; an opening bracket at the end of a verse now starts the next one. It has the same licence.";
const TAGALOG_NOTICE: &str = "Tagalog Unlocked Literal Bible. Copyright © 2018 Door43 World Missions Community, \
    https://door43.org/. Licence: CC BY-SA 4.0, https://creativecommons.org/licenses/by-sa/4.0/. The original is at \
    https://ebible.org/find/details.php?id=tglulb. Changed by Worship Badi, not by Door43: another file format, without the \
    two psalm titles that stood apart; 8 verses that were only a dash are joined with the verse after them, which has their \
    text; invisible characters taken out; the book names EZRA, JUAN and Mga taga-Efeso written Ezra, Juan and Mga \
    Taga-Efeso. It has the same licence.";

/// `scripts/starter.py` writes the last three fields with the files, which are in `site/public/bibles/` with those of
/// older versions.
pub const BIBLES: [Bible; 5] = [
    Bible {
        name: BIBLE,
        language: tk!("English"),
        about: tk!("The classic translation, first printed in 1611."),
        rights: Rights::Public(tk!("Public domain, except in the United Kingdom, where the Crown holds the right to print it \
            (letters patent).")),
        notice: "",
        file: "kjv-0be9af1f.xml.gz",
        size: 1315488,
        sha256: "0be9af1f7af632bb233921ef3892b9777e9a6fc9b567cf5fe864fb328e5211f3",
    },
    Bible {
        name: "Berean Standard Bible",
        language: tk!("English"),
        about: tk!("A modern translation, completed in 2020."),
        rights: Rights::Public(tk!("Public domain.")),
        notice: "Public domain. The Berean Standard Bible, by BSB Publishing, LLC, from \
            https://ebible.org/find/details.php?id=engbsb.",
        file: "bsb-efc9e355.xml.gz",
        size: 1318283,
        sha256: "efc9e355f87353be67e9b9a0e9e492628c81ebb2ff74b4c86d55cca772f5116e",
    },
    Bible {
        name: "World English Bible",
        language: tk!("English"),
        about: tk!("A modern translation, revised from the American Standard Version of 1901."),
        rights: Rights::Public(tk!("Public domain.")),
        notice: "Public domain. “World English Bible” is a trademark of eBible.org. The text is unchanged, from \
            https://ebible.org/find/details.php?id=engwebp.",
        file: "web-a5d0e3ab.xml.gz",
        size: 1303199,
        sha256: "a5d0e3ab2bfb6017bd3492d4214bfb86c03c65cf34a4fd868c58bf2b8bdaecc7",
    },
    Bible {
        name: "Tagalog Unlocked Literal Bible",
        language: tk!("Tagalog"),
        about: tk!("A literal translation that writes God's name as Yahweh."),
        rights: Rights::Licence("© 2018 Door43 World Missions Community, CC BY-SA 4.0"),
        notice: TAGALOG_NOTICE,
        file: "tgl-05cba29a.xml.gz",
        size: 1470029,
        sha256: "05cba29ae6efa96108b971c80329ff61994faec4cdc5a2ea46ea402038acac98",
    },
    Bible {
        name: "Biblica® Open Ang Pulong sa Dios",
        language: tk!("Cebuano"),
        about: tk!("A modern translation in everyday words."),
        rights: Rights::Licence("© 2009, 2010, 2014, 2024 Biblica, Inc., CC BY-SA 4.0"),
        notice: CEBUANO_NOTICE,
        file: "ceb-1784fe3a.xml.gz",
        size: 1353722,
        sha256: "1784fe3a2b03589b4bae9b5526f792a646ef63f9a951019f3ac72b2ebe153535",
    },
];

/// The first in `BIBLES`, by the name the sample service's passage has for it.
pub const BIBLE: &str = "King James Version";
pub const SITE: &str = "worship.tellbadi.com";
/// Offers the same files to a web browser, for a computer that is never online.
pub const PAGE: &str = "https://worship.tellbadi.com/#bible";

/// `BIBLES` as places in it, those in the app's language first: the Philippine ones when it is Filipino.
pub fn listed(app_language: &str) -> [usize; BIBLES.len()] {
    let mut places = std::array::from_fn(|ix| ix);
    if app_language == "fil" {
        places.sort_by_key(|ix| BIBLES[*ix].language == "English");
    }
    places
}

impl Bible {
    pub fn size(&self) -> String {
        format!("{:.1} MB", self.size as f64 / 1e6)
    }

    pub fn about(&self) -> Cow<'static, str> {
        t!(self.about)
    }

    pub fn rights(&self) -> Cow<'static, str> {
        match self.rights {
            Rights::Public(key) => t!(key),
            Rights::Licence(line) => line.into(),
        }
    }

    /// The terms to show before the download, where there are any to keep to.
    pub fn terms(&self) -> Option<&'static str> {
        matches!(self.rights, Rights::Licence(_)).then_some(self.notice)
    }
}

/// What to know before pressing Download.
pub fn about() -> Cow<'static, str> {
    t!("The files come from %{site}. Worship Badi connects to the internet only when you press Download, only to fetch that \
        one file, and sends nothing about you.", site = SITE)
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

/// One at a time, whichever window it was asked for in. Each names its Bible, as a place in `BIBLES`.
#[derive(Default)]
pub enum Download {
    #[default]
    Idle,
    Running { bible: usize, percent: u8, stop: Arc<AtomicBool> },
    /// The file is whole and good, and goes into the library.
    Adding { bible: usize },
    Failed { bible: usize, problem: Problem },
}

impl gpui_kit::Global for Download {}

impl Download {
    /// None: one is under way. The flag stops this one and tells it from a later one.
    pub fn start(&mut self, bible: usize) -> Option<Arc<AtomicBool>> {
        if self.under_way() {
            return None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        *self = Download::Running { bible, percent: 0, stop: stop.clone() };
        Some(stop)
    }

    pub fn under_way(&self) -> bool {
        matches!(self, Download::Running { .. } | Download::Adding { .. })
    }

    /// The Bible it is, or was, about.
    pub fn bible(&self) -> Option<usize> {
        match self {
            Download::Idle => None,
            Download::Running { bible, .. } | Download::Adding { bible } | Download::Failed { bible, .. } => Some(*bible),
        }
    }

    /// Too late once it goes into the library. Also takes a failure's message away.
    pub fn cancel(&mut self) {
        match self {
            Download::Adding { .. } => return,
            Download::Running { stop, .. } => stop.store(true, Ordering::Relaxed),
            Download::Idle | Download::Failed { .. } => {}
        }
        *self = Download::Idle;
    }

    /// False: that one was cancelled, and what it still says counts for nothing.
    pub fn hears(&self, of: &Arc<AtomicBool>) -> bool {
        matches!(self, Download::Running { stop, .. } if Arc::ptr_eq(stop, of))
    }

    pub fn got(&mut self, of: &Arc<AtomicBool>, now: u8) {
        if let Download::Running { percent, stop, .. } = self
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
            Download::Adding { .. } => "adding",
            Download::Failed { problem, .. } => problem.name(),
        }
    }
}

/// None when `stop` was set. Blocks for as long as it takes: not for the main thread or the shared background ones.
pub fn get(bible: &Bible, stop: &AtomicBool, percent: &mut dyn FnMut(u8)) -> Result<Option<ParsedBible>, Problem> {
    match site() {
        Some(site) => get_from(&site, bible, stop, percent),
        None => Err(Problem::Offline),
    }
}

/// Under the QA channel only the driver's own server is ever asked, and without one nothing is.
fn site() -> Option<Cow<'static, str>> {
    if crate::qa::on() { DRIVEN.lock().ok()?.clone().map(Cow::Owned) } else { Some(format!("https://{SITE}/").into()) }
}

static DRIVEN: Mutex<Option<String>> = Mutex::new(None);

pub fn qa_from(site: String) {
    if let Ok(mut driven) = DRIVEN.lock() {
        *driven = Some(site);
    }
}

fn get_from(site: &str, bible: &Bible, stop: &AtomicBool, percent: &mut dyn FnMut(u8)) -> Result<Option<ParsedBible>, Problem> {
    let mut last = 0;
    let fetched = platform::fetch(&format!("{site}bibles/{}", bible.file), bible.size, &mut |got| {
        let now = (got * 100 / bible.size) as u8;
        if now != last {
            last = now;
            percent(now);
        }
        !stop.load(Ordering::Relaxed)
    });
    match fetched {
        Ok(bytes) => read(bible, &bytes).map(Some),
        Err(FetchError::Cancelled) => Ok(None),
        Err(e) => {
            log::error!("the Bible wasn't downloaded: {e:?}");
            Err(e.into())
        }
    }
}

fn read(bible: &Bible, bytes: &[u8]) -> Result<ParsedBible, Problem> {
    if !is_the_file(bible, bytes) {
        log::error!("the Bible wasn't downloaded: what came back is another file, {} bytes long", bytes.len());
        return Err(Problem::Wrong);
    }
    let parsed = bible::unzipped(bytes.into()).and_then(|xml| bible::parse_bible(&xml, bible.name));
    parsed.inspect_err(|e| log::error!("{e:#}")).map_err(|e| Problem::Library(format!("{e:#}")))
}

fn is_the_file(bible: &Bible, bytes: &[u8]) -> bool {
    bytes.len() == bible.size && sha256(bytes) == bible.sha256
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{BIBLE, BIBLES, Bible, Download, PAGE, Problem, SITE, get_from, is_the_file, listed, read, sha256, site};
    use crate::bible::Verse;
    use crate::remote::test_site::{self, Answer};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};

    fn public() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("site/public")
    }

    fn file_of(bible: &Bible) -> Vec<u8> {
        std::fs::read(public().join("bibles").join(bible.file)).unwrap()
    }

    /// The King James Version's.
    pub(crate) fn file() -> Vec<u8> {
        file_of(&BIBLES[0])
    }

    #[test]
    fn the_site_has_each_file_the_app_asks_for() {
        let page = std::fs::read_to_string(public().join("index.html")).unwrap();
        for bible in &BIBLES {
            let file = file_of(bible);
            assert_eq!((file.len(), sha256(&file).as_str()), (bible.size, bible.sha256), "{}", bible.name);
            assert!(page.contains(&format!("href=\"bibles/{}\"", bible.file)), "no link to save {}", bible.name);
        }
        assert_eq!(site().as_deref(), Some("https://worship.tellbadi.com/"));
        assert!(PAGE.starts_with(&format!("https://{SITE}/")) && page.contains("id=\"bible\""));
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
        // 0.2.x asks for this one.
        assert!(public().join("bibles/kjv-0be9af1f.xml.gz").exists());
    }

    #[test]
    fn each_bible_is_whole() {
        // Texts, texts that join verses, and the start of John 3:16.
        let expected = [
            (31_102, 0, "For God so loved the world, that he gave his only begotten Son,"),
            (31_086, 0, "For God so loved the world that He gave His one and only Son,"),
            (31_098, 0, "For God so loved the world, that he gave his only born Son,"),
            (31_095, 6, "Dahil labis na inibig ng Diyos ang sangkatauhan, ibinigay niya"),
            (30_552, 457, "Kay gihigugma gayod sa Dios ang kalibotan, mao nga gihatag niya"),
        ];
        let read_all: Vec<_> = std::thread::scope(|scope| {
            let threads: Vec<_> = BIBLES.iter().map(|bible| scope.spawn(|| read(bible, &file_of(bible)).unwrap())).collect();
            threads.into_iter().map(|thread| thread.join().unwrap()).collect()
        });
        for ((bible, parsed), (texts, joined, john)) in BIBLES.iter().zip(&read_all).zip(expected) {
            let name = bible.name;
            assert_eq!(parsed.name, name);
            assert_eq!(parsed.copyright, bible.notice, "{name}");
            assert!(parsed.books.iter().map(|b| b.number).eq(1..=66), "{name}");
            assert_eq!((parsed.verses.len(), parsed.verses.iter().filter(|v| v.last > v.verse).count()), (texts, joined), "{name}");
            let text = |place: (u32, u32, u32)| {
                let verse = parsed.verses.iter().find(|v| (v.book, v.chapter, v.verse) == place);
                verse.map(|v| (v.last, v.text.as_str())).unwrap_or_default()
            };
            assert!(text((43, 3, 16)).1.starts_with(john), "{name}: {}", text((43, 3, 16)).1);
            let odd = |v: &&Verse| {
                !v.text.contains(char::is_alphabetic) || v.text.contains(|c: char| c.is_control() || "¶\u{fffc}\u{fffd}<".contains(c))
            };
            assert_eq!(parsed.verses.iter().find(odd), None, "{name}");
            // A footnote before a comma leaves no gap; the source has these in Tagalog.
            let gap = |v: &&Verse| [" ,", " .", " )", " ?", " ;", "’ ”"].iter().any(|gap| v.text.contains(gap));
            assert!(name.starts_with("Tagalog") || parsed.verses.iter().find(gap).is_none(), "{name}");
            let names: Vec<&str> = parsed.books.iter().map(|b| b.name.as_str()).collect();
            assert!(!names.iter().any(|n| n.len() > 3 && n.chars().all(|c| !c.is_lowercase())), "{names:?}");
        }
        let verse = |ix: usize, place: (u32, u32, u32)| {
            read_all[ix].verses.iter().find(|v| (v.book, v.chapter, v.verse) == place).map(|v| (v.last, v.text.as_str()))
        };
        // Joined in the source, and "-" there for the verses whose names are in the next one.
        assert_eq!(verse(3, (4, 14, 36)).unwrap().0, 37);
        let (last, sons) = verse(3, (13, 8, 22)).unwrap();
        assert!(last == 25 && sons.starts_with("Ito ang mga anak na lalaki ni Sasac: sina Ispan, Eber,"), "{last} {sons}");
        assert_eq!((verse(3, (13, 8, 23)), verse(3, (13, 8, 25))), (None, None));
        assert_eq!(verse(3, (27, 4, 28)).unwrap().0, 29);
        assert_eq!(verse(4, (1, 1, 17)).unwrap().0, 18);
        // After the end mark of its verse in the source, and in two paragraphs.
        assert!(verse(4, (66, 4, 8)).unwrap().1.ends_with("makagagahom sa tanan. Siya mao ang Dios kaniadto, karon ug sa umaabot.”"));
        assert!(verse(4, (40, 17, 20)).unwrap().1.ends_with("mahimo.") && verse(4, (40, 17, 21)).unwrap().1.starts_with('['));
        // Verses these leave out: no empty ones.
        assert_eq!((verse(1, (40, 17, 21)), verse(2, (44, 8, 37)), verse(4, (47, 13, 14))), (None, None, None));
    }

    #[test]
    fn a_licence_and_joined_verses_arrive_in_the_library() {
        let db = crate::db::Db::open_in_memory().unwrap();
        let bible = &BIBLES[4];
        let (id, new) = db.add_bible(&read(bible, &file_of(bible)).unwrap()).unwrap();
        assert!(new && db.bible_copyright(id).unwrap() == bible.notice);
        assert_eq!(db.bibles().unwrap(), [(id, bible.name.to_string())]);
        let verses = db.verses(id, 1, 1).unwrap();
        assert!(verses.iter().any(|v| (v.verse, v.last) == (17, 18)) && !verses.iter().any(|v| v.verse == 18), "{verses:?}");
    }

    #[test]
    fn a_licence_says_whose_where_and_what_was_changed() {
        let licensed: Vec<_> = BIBLES.iter().filter_map(|bible| Some((bible.name, bible.rights(), bible.terms()?))).collect();
        assert_eq!(licensed.len(), 2);
        for (name, rights, terms) in licensed {
            let owner = rights.strip_suffix(", CC BY-SA 4.0").unwrap();
            for part in [owner.trim_start_matches("© "), "CC BY-SA 4.0, https://creativecommons.org/licenses/by-sa/4.0/", "https://ebible.org/find/details.php?id=", "hanged by Worship Badi, not by",
                "another file format"] {
                assert!(terms.contains(part), "{name}: {part}");
            }
        }
    }

    #[test]
    fn the_ones_in_the_apps_language_come_first() {
        let languages = |app| listed(app).map(|ix| BIBLES[ix].language);
        assert_eq!(languages("fil"), ["Tagalog", "Cebuano", "English", "English", "English"]);
        for app in ["en", "es", "ko"] {
            assert_eq!(languages(app), ["English", "English", "English", "Tagalog", "Cebuano"]);
            assert_eq!(BIBLES[listed(app)[0]].name, BIBLE);
        }
    }

    #[test]
    fn only_the_file_itself_is_read() {
        let bible = &BIBLES[1];
        let file = file_of(bible);
        let mut altered = file.clone();
        altered[bible.size / 2] ^= 1;
        let mut page = b"<!doctype html><title>Sign in to Church Wi-Fi</title>".to_vec();
        let another = file_of(&BIBLES[2]);
        for wrong in [&file[..bible.size - 1], &[&file[..], &[0]].concat(), &altered, &page, &[], &another] {
            assert!(!is_the_file(bible, wrong));
            assert_eq!(read(bible, wrong).err(), Some(Problem::Wrong));
        }
        page.resize(bible.size, b' ');
        assert_eq!(read(bible, &page).err(), Some(Problem::Wrong));
    }

    fn root(site: &test_site::Site) -> &str {
        site.url.strip_suffix("bible.gz").unwrap()
    }

    #[test]
    fn a_download_ends_in_the_bible_or_says_why_not() {
        let bible = &BIBLES[4];
        let file = file_of(bible);
        let get = |answer| {
            let site = test_site::start(answer);
            let got = get_from(root(&site), bible, &AtomicBool::new(false), &mut |_| {}).map(|bible| bible.unwrap().verses.len());
            let asked = site.requests();
            assert!(asked.len() == 1 && asked[0].starts_with(&format!("GET /bibles/{} HTTP/1.1", bible.file)), "{asked:?}");
            got
        };
        assert_eq!(get(Answer::File(file.clone())), Ok(30_552));
        assert_eq!(get(Answer::File(b"<html>Sign in</html>".to_vec())), Err(Problem::Wrong));
        assert_eq!(get(Answer::File([&file[..], &vec![0; 200_000]].concat())), Err(Problem::Wrong));
        assert_eq!(get(Answer::Redirect("http://127.0.0.1:1/login".into())), Err(Problem::Wrong));
        assert_eq!(get(Answer::Status(404)), Err(Problem::Site));

        let (stop, mut heard) = (AtomicBool::new(false), vec![]);
        let site = test_site::start(Answer::Stuck(file[..bible.size / 2].to_vec(), bible.size));
        let got = get_from(root(&site), bible, &stop, &mut |percent| {
            heard.push(percent);
            stop.store(percent >= 40, Ordering::Relaxed);
        });
        assert!(matches!(got, Ok(None)) && heard.is_sorted() && matches!(heard.last(), Some(40..=50)), "{heard:?}");
    }

    #[test]
    fn one_runs_at_a_time_and_a_cancelled_one_is_not_heard() {
        let mut download = Download::default();
        let first = download.start(0).unwrap();
        assert!(download.start(0).is_none(), "pressed twice");
        assert!(download.start(1).is_none(), "another one meanwhile");
        assert!(download.hears(&first) && download.bible() == Some(0));
        download.cancel();
        assert!(first.load(Ordering::Relaxed) && !download.hears(&first) && matches!(download, Download::Idle));

        let second = download.start(1).unwrap();
        assert!(download.hears(&second) && !download.hears(&first), "the cancelled one ends later");
        download.got(&second, 40);
        download.got(&first, 90);
        assert!(matches!(download, Download::Running { bible: 1, percent: 40, .. }));
        download = Download::Adding { bible: 1 };
        download.cancel();
        assert!(matches!(download, Download::Adding { bible: 1 }) && download.start(0).is_none(), "too late to cancel");

        download = Download::Failed { bible: 1, problem: Problem::Offline };
        let again = download.start(1).expect("a click after a failure tries again");
        assert!(!again.load(Ordering::Relaxed));
        download = Download::Failed { bible: 1, problem: Problem::Wrong };
        assert!(download.start(2).is_some(), "another one after a failure");
        download = Download::Failed { bible: 1, problem: Problem::Wrong };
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
