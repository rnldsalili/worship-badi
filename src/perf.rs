//! Benchmarks for catching slowdowns, ignored by a plain `cargo test`. Run them with
//! `cargo test --release --bin worship-badi -- --ignored --nocapture --test-threads=1 perf_`.
//! Each measurement prints one `PERF {json}` line (name, unit, median, min, p95, n); a runner keeps
//! them and compares a machine's runs with its own earlier ones. The data is generated here from fixed
//! seeds, so every run measures the same work: changing a generator or renaming a metric starts its
//! history over.
use crate::bible::{self, ParsedBible};
use crate::db::{Db, Item, Media, MediaKind, ServiceItem, Song, SongHead};
use std::fmt::Write as _;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// Untimed runs first (caches, the CPU's clock), then timed runs until both minimums are reached.
const WARM_UP: Duration = Duration::from_millis(100);
const MIN_RUNS: usize = 10;
const MIN_TIME: Duration = Duration::from_millis(400);
/// A measurement is taken again, up to `ATTEMPTS` in all, when the calibration workload's time moved more
/// than this between just before and just after it: the machine's load changed while it ran.
const MAX_DRIFT: f64 = 0.05;
const ATTEMPTS: usize = 3;

#[derive(serde::Serialize)]
struct Record<'a> {
    name: &'a str,
    unit: &'a str,
    median: f64,
    min: f64,
    p95: f64,
    n: usize,
}

/// Setup and dropping `run`'s result are not timed. A result is dropped before the next run starts (an open library,
/// a folder its drop removes): a run must not share the machine with the one before.
fn measure<S, R>(name: &str, unit: &str, mut setup: impl FnMut() -> S, mut run: impl FnMut(S) -> R) -> R {
    let scale = match unit {
        "us" => 1e6,
        "ms" => 1e3,
        _ => panic!("unknown unit {unit}"),
    };
    let mut last = None;
    let mut timed = |last: &mut Option<R>| {
        *last = None;
        let input = setup();
        let start = Instant::now();
        let out = black_box(run(black_box(input)));
        let time = start.elapsed();
        *last = Some(out);
        time
    };
    let mut attempt = 1;
    let mut times = loop {
        let warming = Instant::now();
        timed(&mut last);
        while warming.elapsed() < WARM_UP {
            timed(&mut last);
        }
        // After the warm-up, so the CPU's clock is up.
        let before = calibration_time();
        let (mut times, mut total) = (vec![], Duration::ZERO);
        while times.len() < MIN_RUNS || total < MIN_TIME {
            let time = timed(&mut last);
            times.push(time);
            total += time;
        }
        let after = calibration_time();
        let drift = before.max(after).as_secs_f64() / before.min(after).as_secs_f64() - 1.;
        if drift <= MAX_DRIFT || attempt == ATTEMPTS {
            break times;
        }
        let drift = drift * 100.;
        eprintln!("perf: {name}: the machine's load changed during the measurement ({drift:.0}%), measuring again");
        attempt += 1;
    };
    times.sort_unstable();
    let n = times.len();
    let at = |ix: usize| times[ix].as_secs_f64() * scale;
    let median = if n.is_multiple_of(2) { (at(n / 2 - 1) + at(n / 2)) / 2. } else { at(n / 2) };
    let round = |x: f64| (x * 1000.).round() / 1000.;
    let p95 = at((n * 95).div_ceil(100) - 1);
    let record = Record { name, unit, median: round(median), min: round(at(0)), p95: round(p95), n };
    // On a line of its own: libtest's "test perf::… ... " has no line break before a test's first one.
    println!("\nPERF {}", serde_json::to_string(&record).unwrap());
    last.expect("at least one run")
}

fn size(name: &str, bytes: u64) {
    let bytes = bytes as f64;
    let record = Record { name, unit: "bytes", median: bytes, min: bytes, p95: bytes, n: 1 };
    println!("\nPERF {}", serde_json::to_string(&record).unwrap());
}

/// The bytes a library's backup copy of the database takes (`vacuum_into`: no free pages).
fn library_bytes(db: &Db, dir: &Path) -> u64 {
    let copy = dir.join("size.db");
    _ = std::fs::remove_file(&copy);
    db.vacuum_into(&copy).unwrap();
    std::fs::metadata(&copy).unwrap().len()
}

fn bench<R>(name: &str, unit: &str, mut run: impl FnMut() -> R) -> R {
    measure(name, unit, || (), |()| run())
}

const CALIBRATION_SIZE: usize = 100_000;
static CALIBRATION_DATA: LazyLock<Vec<u64>> = LazyLock::new(|| {
    let mut rng = Rng(3);
    (0..CALIBRATION_SIZE).map(|_| rng.below(1 << 30) as u64).collect()
});

/// The calibration workload: no app code and no allocation (the heap's state after a benchmark must not
/// change it), the same work on every run: sorting 100,000 numbers in `buffer`.
fn calibration_work(buffer: &mut Vec<u64>) -> u64 {
    buffer.clear();
    buffer.extend_from_slice(&CALIBRATION_DATA);
    buffer.sort_unstable();
    buffer[CALIBRATION_SIZE / 2]
}

fn calibration_time() -> Duration {
    let mut buffer = Vec::with_capacity(CALIBRATION_SIZE);
    let mut once = || {
        let start = Instant::now();
        black_box(calibration_work(&mut buffer));
        start.elapsed()
    };
    (0..5).map(|_| once()).min().unwrap()
}

/// Times the calibration workload first in each test (`calibration_<test>`): when it is slower than in
/// earlier runs, something else was using the machine and that test's numbers are not comparable.
fn calibrate(test: &str) {
    let mut buffer = Vec::with_capacity(CALIBRATION_SIZE);
    let median = bench(&format!("calibration_{test}"), "us", || calibration_work(&mut buffer));
    assert!(buffer.windows(2).all(|w| w[0] <= w[1]) && median > 0);
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(what: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("worship-badi-perf-{what}-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Fixed seed: the same data on every run and machine.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n as u64) as usize
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn word(&mut self, common: &[&'static str]) -> &'static str {
        if self.chance(80) {
            let u = self.below(1000);
            common[u * u * common.len() / 1_000_000]
        } else {
            &RARE[self.below(RARE.len())]
        }
    }

    fn words(&mut self, common: &[&'static str], count: usize) -> Vec<&'static str> {
        (0..count).map(|_| self.word(common)).collect()
    }
}

/// 3,000 made-up words ("bacedi"), each in a few songs or verses: what makes search selective.
static RARE: LazyLock<Vec<String>> = LazyLock::new(|| {
    const SYLLABLES: [&str; 24] = [
        "ba", "ce", "di", "fo", "gu", "ha", "je", "ki", "lo", "mu", "na", "pe", "qui", "ro", "su", "ta", "ve", "wi",
        "xo", "yu", "za", "bre", "clo", "dra",
    ];
    let s = |n: usize| SYLLABLES[n % SYLLABLES.len()];
    (0..3000).map(|n| format!("{}{}{}", s(n), s(n / 24), s(n / 576))).collect()
});

/// Lyric words, most frequent first.
const LYRIC_WORDS: [&str; 120] = [
    "you", "the", "and", "my", "lord", "is", "of", "your", "we", "i", "in", "to", "will", "love", "all", "be", "god",
    "our", "name", "with", "are", "for", "grace", "holy", "praise", "glory", "king", "heart", "sing", "jesus",
    "great", "forever", "light", "high", "worthy", "come", "now", "he", "his", "who", "me", "so", "how", "there",
    "no", "one", "like", "faithful", "mercy", "hope", "power", "spirit", "free", "life", "alive", "above", "earth",
    "heaven", "sky", "rise", "shine", "stand", "trust", "word", "savior", "cross", "peace", "joy", "strength",
    "rock", "fire", "water", "river", "mountain", "night", "day", "morning", "song", "voice", "hands", "eyes",
    "soul", "beautiful", "wonderful", "amazing", "mighty", "endless", "good", "kind", "near", "here", "home", "way",
    "truth", "open", "fall", "run", "carry", "break", "chains", "gone", "found", "lost", "saved", "sound", "sweet",
    "blind", "see", "nations", "crown", "throne", "lamb", "worship", "hallelujah", "hosanna", "amen", "redeemer",
    "shepherd", "fountain", "wonder",
];

/// A second language's words, for songs with a translation (accents included: search folds them).
const SECOND_WORDS: [&str; 40] = [
    "señor", "tu", "mi", "es", "el", "de", "gracia", "santo", "amor", "dios", "gloria", "rey", "corazón", "cantar",
    "nombre", "alabaré", "eterno", "luz", "vida", "fiel", "poder", "espíritu", "libre", "cielo", "tierra", "jesús",
    "aleluya", "digno", "misericordia", "esperanza", "paz", "gozo", "roca", "fuego", "agua", "río", "noche", "día",
    "canción", "alma",
];

const BIBLE_WORDS: [&str; 80] = [
    "the", "and", "of", "to", "that", "in", "he", "shall", "unto", "lord", "his", "i", "they", "be", "is", "him",
    "not", "them", "it", "with", "all", "thou", "thy", "was", "god", "which", "my", "me", "said", "but", "ye",
    "their", "have", "will", "thee", "from", "as", "are", "when", "this", "out", "were", "upon", "man", "by", "you",
    "israel", "king", "son", "up", "there", "hath", "then", "people", "came", "had", "house", "into", "her", "come",
    "one", "we", "children", "before", "your", "also", "day", "land", "an", "so", "men", "against", "earth",
    "heaven", "father", "spirit", "word", "light", "water", "city",
];

const REPEATED_TITLES: [&str; 12] = [
    "River of Light", "Great Is Your Mercy", "Holy Fire", "Crown Him Again", "Shine On Us", "Morning Song",
    "Endless Hallelujah", "Open Heaven", "Carry Me Home", "Fountain of Grace", "Mighty Redeemer", "Here I Stand",
];

const FIRST_NAMES: [&str; 12] =
    ["Anna", "Ben", "Carla", "David", "Elena", "Femi", "Grace", "Hiro", "Isaac", "Joy", "Kofi", "Lena"];
const LAST_NAMES: [&str; 12] =
    ["Reyes", "Okafor", "Lindqvist", "Tan", "Moreau", "Silva", "Kim", "Novak", "Bauer", "Mensah", "Ortiz", "Walsh"];
const TAGS: [&str; 10] =
    ["worship", "praise", "hymn", "christmas", "easter", "communion", "opener", "response", "slow", "kids"];
const KEYS: [(&str, [&str; 4]); 6] = [
    ("G", ["G", "C", "D", "Em"]),
    ("D", ["D", "G", "A", "Bm"]),
    ("C", ["C", "F", "G", "Am"]),
    ("A", ["A", "D", "E", "F#m"]),
    ("E", ["E", "A", "B", "C#m"]),
    ("Bb", ["Bb", "Eb", "F", "Gm"]),
];

const SONG_COUNT: usize = 3000;
static SONGS: LazyLock<Vec<Song>> = LazyLock::new(|| {
    let mut rng = Rng(7);
    (0..SONG_COUNT).map(|n| song(&mut rng, n)).collect()
});

fn short(label: &str) -> String {
    match label.strip_prefix("Verse ") {
        Some(n) => format!("V{n}"),
        None => label[..1].into(),
    }
}

fn title_case(words: &[&str]) -> String {
    let word = |w: &&str| w.chars().next().map(|c| c.to_uppercase().chain(w.chars().skip(1)).collect::<String>());
    words.iter().filter_map(word).collect::<Vec<_>>().join(" ")
}

fn song(rng: &mut Rng, n: usize) -> Song {
    let (key, chords) = KEYS[rng.below(KEYS.len())];
    let chorded = rng.chance(30);
    let translated = rng.chance(20);
    let verses = 2 + rng.below(3);
    let mut sections: Vec<String> = (1..=verses).map(|v| format!("Verse {v}")).collect();
    let pre_chorus = rng.chance(30);
    sections.insert(1, "Chorus".into());
    if pre_chorus {
        sections.insert(1, "Pre-Chorus".into());
    }
    let bridge = rng.chance(50);
    if bridge {
        sections.push("Bridge".into());
    }
    if rng.chance(15) {
        sections.push("Tag".into());
    }
    let (mut lyrics, mut translation, mut chorus) = (vec![], vec![], vec![]);
    for label in &sections {
        lyrics.push(format!("[{label}]"));
        translation.push(format!("[{label}]"));
        for _ in 0..if label == "Chorus" { 4 } else { 4 + rng.below(3) } {
            let count = 5 + rng.below(5);
            let words = rng.words(&LYRIC_WORDS, count);
            if label == "Chorus" && chorus.is_empty() {
                chorus = words.clone();
            }
            let line: Vec<String> = words
                .iter()
                .map(|w| if chorded && rng.chance(25) { format!("[{}]{w}", chords[rng.below(4)]) } else { w.to_string() })
                .collect();
            lyrics.push(line.join(" "));
            let count = 5 + rng.below(5);
            translation.push(rng.words(&SECOND_WORDS, count).join(" "));
        }
        lyrics.push(String::new());
        translation.push(String::new());
    }
    let mut arrangement = vec![];
    for v in 1..=verses {
        arrangement.push(format!("V{v}"));
        if pre_chorus {
            arrangement.push("P".into());
        }
        arrangement.push("C".into());
    }
    if bridge {
        arrangement.extend(["B".into(), "C".into()]);
    }
    let name = |rng: &mut Rng| format!("{} {}", FIRST_NAMES[rng.below(12)], LAST_NAMES[rng.below(12)]);
    let authors = if rng.chance(40) { format!("{}, {}", name(rng), name(rng)) } else { name(rng) };
    let tags: Vec<&str> = (0..rng.below(4)).map(|_| TAGS[rng.below(TAGS.len())]).collect();
    let hymn = rng.chance(15);
    let title = if n.is_multiple_of(50) {
        // Each title five times: once as is, then as live recordings.
        let repeated = REPEATED_TITLES[n / 50 % REPEATED_TITLES.len()];
        if n / 50 < REPEATED_TITLES.len() { repeated.to_string() } else { format!("{repeated} (Live)") }
    } else {
        title_case(&chorus[..2 + rng.below(3)])
    };
    Song {
        title,
        author: authors,
        lyrics: lyrics.join("\n").trim_end().into(),
        arrangement: if rng.chance(50) { arrangement.join(" ") } else { String::new() },
        copyright: format!("© {} {} Music", 1990 + n % 35, LAST_NAMES[n % 12]),
        ccli: if rng.chance(80) { (1_000_000 + rng.below(8_000_000)).to_string() } else { String::new() },
        key: if chorded || rng.chance(50) { key.into() } else { String::new() },
        tempo: if rng.chance(50) { 60 + rng.below(80) as u32 } else { 0 },
        tags: tags.join(", "),
        songbook: if hymn { "Hymnal".into() } else { String::new() },
        songbook_number: if hymn { (n % 700 + 1).to_string() } else { String::new() },
        alt_title: if rng.chance(10) { title_case(&rng.words(&LYRIC_WORDS, 3)) } else { String::new() },
        translation: if translated { translation.join("\n").trim_end().into() } else { String::new() },
        ..Song::default()
    }
}

const CHAPTERS: [usize; 66] = [
    50, 40, 27, 36, 34, 24, 21, 4, 31, 24, 22, 25, 29, 36, 10, 13, 10, 42, 150, 31, 12, 8, 66, 52, 5, 48, 12, 14, 3,
    9, 1, 4, 7, 3, 3, 3, 2, 14, 4, 28, 16, 24, 21, 28, 16, 16, 13, 6, 6, 4, 4, 5, 3, 6, 4, 3, 1, 13, 5, 5, 3, 5, 1,
    1, 1, 22,
];
const VERSES: usize = 31_102;
/// In six verses of the generated Bible, and nowhere else.
const RARE_PHRASE: &str = "pillar of salt";

static BIBLE_XML: LazyLock<String> = LazyLock::new(|| {
    let mut rng = Rng(11);
    let mut counts: Vec<usize> = (0..CHAPTERS.iter().sum()).map(|_| 12 + rng.below(29)).collect();
    // Nudged to the real total, a verse per chapter at a time.
    let mut ix = 0;
    while counts.iter().sum::<usize>() != VERSES {
        let more = counts.iter().sum::<usize>() < VERSES;
        counts[ix] = if more { counts[ix] + 1 } else { counts[ix] - 1 };
        ix = (ix + 1) % counts.len();
    }
    let mut counts = counts.into_iter();
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<XMLBIBLE biblename=\"Perf Bible\">\n");
    let mut n = 0usize;
    for (book, (name, chapters)) in bible::STANDARD_BOOKS.iter().zip(CHAPTERS).enumerate() {
        write!(xml, "<BIBLEBOOK bnumber=\"{}\" bname=\"{name}\">", book + 1).unwrap();
        for chapter in 1..=chapters {
            write!(xml, "<CHAPTER cnumber=\"{chapter}\">").unwrap();
            for verse in 1..=counts.next().unwrap() {
                n += 1;
                let count = 8 + rng.below(23);
                let mut text = title_case(&rng.words(&BIBLE_WORDS, 1)) + " " + &rng.words(&BIBLE_WORDS, count).join(" ");
                if n % 5000 == 1234 {
                    text = format!("{text} {RARE_PHRASE}");
                }
                write!(xml, "<VERS vnumber=\"{verse}\">{text}.</VERS>").unwrap();
            }
            xml.push_str("</CHAPTER>");
        }
        xml.push_str("</BIBLEBOOK>\n");
    }
    xml + "</XMLBIBLE>\n"
});

static BIBLE: LazyLock<ParsedBible> = LazyLock::new(|| bible::parse_bible(BIBLE_XML.as_bytes(), "").unwrap());

struct FileLibrary {
    db: Db,
    path: PathBuf,
    service: i64,
}

fn file_library(dir: &Path) -> FileLibrary {
    let path = dir.join("library").join("library.db");
    let db = Db::open(&path).unwrap();
    assert_eq!(db.add_songs(&SONGS).unwrap().0, SONG_COUNT);
    let bible = db.import_bible(&BIBLE).unwrap();
    let picture = crate::db::import_media(&db.media_dir(), &jpeg(dir)).unwrap();
    let media = Media { id: 0, name: "Sunrise".into(), path: picture, kind: MediaKind::Image, duration_ms: 0, pages: 0, clip: Default::default() };
    let media = db.add_media(&media).unwrap();
    let service = db.create_service("Sunday").unwrap();
    let songs = db.search_songs("").unwrap();
    let passage = |book, chapter, verse_start, verse_end, label: &str| Item::Passage {
        bible_id: bible,
        book,
        chapter,
        verse_start,
        verse_end,
        label: label.into(),
        second_bible_id: None,
        more: vec![],
    };
    let mut items = vec![Item::Header { title: "Worship".into() }];
    items.extend(songs.iter().step_by(600).map(|s| Item::song(s.id, s.title.clone())));
    items.push(passage(43, 3, Some(16), Some(21), "John 3:16–21"));
    items.push(passage(19, 23, None, None, "Psalms 23"));
    items.push(Item::Custom { title: "Welcome".into(), text: "Welcome\n\nNotices".into(), theme_id: None, advance: None });
    items.push(Item::Media { ids: vec![media], name: "Sunrise".into(), fill: false, advance: None, repeat: false });
    db.save_service_items(service, &items.into_iter().map(ServiceItem::new).collect::<Vec<_>>()).unwrap();
    FileLibrary { db, path, service }
}

fn jpeg(dir: &Path) -> PathBuf {
    use image::ImageEncoder as _;
    let pixel = |x: u32, y: u32| image::Rgb([(x / 8) as u8, (y / 5) as u8, ((x ^ y) & 0xff) as u8]);
    let picture = image::RgbImage::from_fn(1920, 1080, pixel);
    let mut bytes = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 85)
        .write_image(&picture, 1920, 1080, image::ExtendedColorType::Rgb8)
        .unwrap();
    let path = dir.join("sunrise.jpg");
    std::fs::write(&path, bytes).unwrap();
    path
}

/// The song list's search box: every keystroke runs `search_song_heads`, the rows the list shows (in memory: queries
/// only, no file system).
#[test]
#[ignore]
fn perf_song_search() {
    calibrate("song_search");
    let db = Db::open_in_memory().unwrap();
    assert_eq!(db.add_songs(&SONGS).unwrap().0, SONG_COUNT);
    let hits = |name, query| bench(name, "us", || db.search_song_heads(query, usize::MAX).unwrap()).len();
    assert_eq!(hits("song_search_all_3000", ""), SONG_COUNT);
    assert!(hits("song_search_letter_3000", "g") > 1000);
    assert!(hits("song_search_title_prefix_3000", "riv") >= 5);
    assert!(hits("song_search_lyric_phrase_3000", "carry me home") > 0);
    assert!(hits("song_search_words_3000", "great is your mercy") >= 5);
    assert_eq!(hits("song_search_no_hits_3000", "zebra"), 0);
    // What the list draws after a search found by lyrics: the line of each row in view, read once per answer.
    let rows = db.search_song_heads("carry me home", 30).unwrap();
    let lines = bench("song_search_row_lines_30", "us", || {
        let line = |row: &SongHead| crate::find::matching_line(&db.bare_songs(&[row.id]).unwrap()[0], "carry me home", false);
        rows.iter().filter_map(line).count()
    });
    assert_eq!(lines, rows.len());
    // Nothing matches, so the closest songs are looked for: a misspelled word, then three with one no song has.
    let (close, _) = bench("song_search_close_3000", "us", || db.find_songs("grcae", usize::MAX).unwrap());
    assert_eq!(close.len(), 30);
    let (close, _) = bench("song_search_close_missing_3000", "us", || db.find_songs("great is your mxxxcy", usize::MAX).unwrap());
    assert_eq!(close.len(), 30);
    // The ⌘K palette: the first 8.
    assert_eq!(bench("song_search_palette_3000", "us", || db.search_song_heads("gra", 8).unwrap()).len(), 8);
    // Whole songs in the list's order, for export and the other readers of the whole library.
    assert_eq!(bench("song_search_whole_all_3000", "us", || db.search_songs("").unwrap()).len(), SONG_COUNT);
}

#[test]
#[ignore]
fn perf_bible() {
    calibrate("bible");
    const REFERENCES: [&str; 24] = [
        "jn 3:16", "John 3:16-18", "1 cor 13", "ps 23", "rom 8:28", "gen 1:1", "Matt 5:3-12", "phil 4:13",
        "isa 40:31", "heb 11", "rev 21:1-4", "1 john 1:9", "song of solomon 2:4", "2 tim 3:16", "eph 2:8-9",
        "prov 3:5-6", "jer 29:11", "mark 16:15", "luke 2:1-20", "acts 2:38", "jas 1:2", "1 pet 5:7", "deut 6:4-9",
        "josh 1:9",
    ];
    let db = Db::open_in_memory().unwrap();
    let id = db.import_bible(&BIBLE).unwrap();
    let books = db.books(id).unwrap();
    let parsed = bench("bible_parse_reference_24", "us", || {
        REFERENCES.iter().filter_map(|r| bible::parse_reference(r, &books)).count()
    });
    assert_eq!(parsed, REFERENCES.len());
    assert!(bench("bible_verses_chapter", "us", || db.verses(id, 43, 3).unwrap()).len() >= 12);
    assert_eq!(bench("bible_search_common_31102", "us", || db.search_verses(id, "lord", 200).unwrap()).len(), 200);
    assert_eq!(bench("bible_search_rare_phrase_31102", "us", || db.search_verses(id, RARE_PHRASE, 200).unwrap()).len(), 6);
    // The last of three translations: a search reads only its own Bible's matches, not the two before it.
    db.import_bible(&ParsedBible { name: "Second".into(), ..BIBLE.clone() }).unwrap();
    let third = db.import_bible(&ParsedBible { name: "Third".into(), ..BIBLE.clone() }).unwrap();
    assert_eq!(bench("bible_search_common_3_bibles", "us", || db.search_verses(third, "lord", 200).unwrap()).len(), 200);
    // What a partial result of two new words costs the Sermon Listener: here, the words of a verse read aloud.
    let names = crate::listener::BookNames::new(&books);
    let words: Vec<&str> = BIBLE.verses[1000..1060].iter().flat_map(|v| v.text.split(' ')).collect();
    let (mut transcript, mut n, mut quotes) = (crate::listener::Transcript::default(), 0, 0);
    bench("listener_partial_3_bibles", "us", || {
        n = if n + 2 > words.len() { 2 } else { n + 2 };
        transcript.detect("", &words[..n].join(" "), None, &names, &|_, _| None);
        quotes += transcript.quotes(false, &db).len();
    });
    assert!(quotes > 0);
}

#[test]
#[ignore]
fn perf_bible_import() {
    calibrate("bible_import");
    let parsed = bench("bible_parse_zefania_31102", "ms", || bible::parse_bible(BIBLE_XML.as_bytes(), "").unwrap());
    assert_eq!((parsed.books.len(), parsed.verses.len()), (66, VERSES));
    let dir = TempDir::new("bible-import");
    let file = |n: usize| dir.0.join(format!("import-{n}.db"));
    let mut n = 0usize;
    let (db, id) = measure(
        "bible_import_31102",
        "ms",
        || {
            n += 1;
            // Two runs back: closed by now.
            _ = std::fs::remove_file(file(n.saturating_sub(2)));
            Db::open(&file(n)).unwrap()
        },
        |db| {
            let id = db.import_bible(&parsed).unwrap();
            (db, id)
        },
    );
    assert_eq!(db.chapter_count(id, 19).unwrap(), 150);
    // Replacing it with two more Bibles in the library: what one costs should not grow with the others.
    for name in ["Second", "Third"] {
        db.import_bible(&ParsedBible { name: name.into(), ..parsed.clone() }).unwrap();
    }
    bench("bible_replace_31102", "ms", || db.import_bible(&parsed).unwrap());
    measure("bible_delete_31102", "ms", || db.import_bible(&parsed).unwrap(), |id| db.delete_bible(id).unwrap());
    assert_eq!(db.bibles().unwrap().len(), 2);
}

/// `BIBLE_WORDS`, then made-up ones.
fn varied_words(count: usize) -> Vec<String> {
    const SYLLABLES: [&str; 16] = ["bar", "ce", "dun", "fo", "gil", "ha", "jo", "kem", "li", "mo", "nar", "pe", "ros", "ta", "vi", "zu"];
    let s = |n: usize| SYLLABLES[n % SYLLABLES.len()];
    let made_up = (BIBLE_WORDS.len()..count).map(|n| [s(n), s(n / 16), s(n / 256), s(n / 4096)].concat());
    BIBLE_WORDS.iter().map(|w| w.to_string()).chain(made_up).collect()
}

/// Like a real translation: 12,000 different words, most of them in a verse or two and a few in nearly all, and
/// `TYPED` at Psalm 23:1.
fn varied_bible() -> ParsedBible {
    const WORDS: usize = 12_000;
    let words = varied_words(WORDS);
    let mut rng = Rng(23);
    let mut varied = BIBLE.clone();
    for verse in &mut varied.verses {
        let count = 12 + rng.below(27);
        // The nth word of the list comes about 1/n as often as the first.
        let mut word = || words[((WORDS as f64).powf(rng.below(1_000_000) as f64 / 1e6) as usize).min(WORDS) - 1].as_str();
        verse.text = match (verse.book, verse.chapter, verse.verse) {
            (19, 23, 1) => TYPED.into(),
            _ => (0..count).map(|_| word()).collect::<Vec<_>>().join(" "),
        };
    }
    varied
}

const TYPED: &str = "the king is my lanternkeeper i shall wait";

/// At each letter of a verse typed into ⌘K, with three translations.
#[test]
#[ignore]
fn perf_bible_typing() {
    calibrate("bible_typing");
    let bible = varied_bible();
    let db = Db::open_in_memory().unwrap();
    for name in ["First", "Second", "Third"] {
        db.import_bible(&ParsedBible { name: name.into(), ..bible.clone() }).unwrap();
    }
    let id = db.bibles().unwrap()[1].0;
    let found = bench("bible_search_typing_3_bibles", "ms", || {
        (3..=TYPED.len()).map(|to| db.search_verses(id, &TYPED[..to], 8).unwrap()).last().unwrap()
    });
    assert_eq!((found[0].book, found[0].chapter, found[0].verse), (19, 23, 1));
    // Misspelled: the closest verses, off the main thread. A last word of one letter begins thousands of words.
    let queries = ["the king is my lanternkeepr", "the king is my lanternkeepr i s", "lanternkeeprs abidding feilds nihgt"];
    for (name, query) in ["bible_search_close_3_bibles", "bible_search_close_letter_3_bibles", "bible_search_close_none_3_bibles"].into_iter().zip(queries) {
        let found = bench(name, "ms", || db.close_verses(id, query, 8).unwrap());
        assert_eq!(found.is_some(), query.starts_with("the"), "{query}");
    }
    // Once after a Bible came or went.
    let bytes = bench("bible_words_read_3_bibles", "ms", || db.read_verse_words().unwrap());
    size("bible_words_bytes_3_bibles", bytes as u64);
}

/// A library from before the search indexes lost their text copies (schema version 1: 3,000 songs and five Bibles)
/// opened at startup by this version, which migrates it; and the library's size (as a backup copies it) before and
/// after, with one Bible and with five.
#[test]
#[ignore]
fn perf_migrate() {
    calibrate("migrate");
    let dir = TempDir::new("migrate-bench");
    let old = dir.0.join("old.db");
    // `VACUUM INTO`, not a copy that APFS clones: the migration then reads its pages from the disk cache, as at startup.
    let copy = |path: &Path| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        rusqlite::Connection::open(&old).unwrap().execute("VACUUM INTO ?1", [path.to_str().unwrap()]).unwrap();
    };
    let db = Db::open_at_version(&old, 1).unwrap();
    db.add_songs_v1(&SONGS).unwrap();
    import_bible_before_v2(&db, &BIBLE);
    size("library_bytes_v1_3000_1_bible", library_bytes(&db, &dir.0));
    copy(&dir.0.join("one").join("library.db"));
    let one = Db::open(&dir.0.join("one").join("library.db")).unwrap();
    size("library_bytes_3000_1_bible", library_bytes(&one, &dir.0));
    for n in 2..=5 {
        import_bible_before_v2(&db, &ParsedBible { name: format!("Bible {n}"), ..BIBLE.clone() });
        if n == 3 {
            size("library_bytes_v1_3000_3_bibles", library_bytes(&db, &dir.0));
            // What the copy made first (`backup::open_library`) adds to that one start.
            let due = dir.0.join("due").join("library.db");
            copy(&due);
            let zip = bench("library_copy_before_update_3000_3_bibles", "ms", || crate::backup::before_update(&due).unwrap());
            size("library_copy_before_update_bytes", std::fs::metadata(zip.expect("an update is due")).unwrap().len());
            copy(&dir.0.join("three").join("library.db"));
            let three = Db::open(&dir.0.join("three").join("library.db")).unwrap();
            size("library_bytes_3000_3_bibles", library_bytes(&three, &dir.0));
        }
    }
    size("library_bytes_v1_3000_5_bibles", library_bytes(&db, &dir.0));
    drop((db, one));
    let mut n = 0usize;
    let file = |n: usize| dir.0.join(format!("open-{n}")).join("library.db");
    let setup = || {
        n += 1;
        _ = std::fs::remove_dir_all(file(n.saturating_sub(2)).parent().unwrap());
        copy(&file(n));
        file(n)
    };
    let db = measure("library_migrate_3000_5_bibles", "ms", setup, |path| Db::open(&path).unwrap());
    size("library_bytes_3000_5_bibles", library_bytes(&db, &dir.0));
}

#[test]
#[ignore]
fn perf_library() {
    calibrate("library");
    let dir = TempDir::new("library");
    let FileLibrary { db, path, service } = file_library(&dir.0);
    let mut n = 0usize;
    let fresh = |n: usize| dir.0.join(format!("new-{n}")).join("library.db");
    measure(
        "library_open_new",
        "us",
        || {
            n += 1;
            _ = std::fs::remove_dir_all(fresh(n.saturating_sub(2)).parent().unwrap());
            fresh(n)
        },
        |path| Db::open(&path).unwrap(),
    );
    // As at startup: no other connection, and the last one closed cleanly.
    drop(db);
    bench("library_reopen_3000", "us", || Db::open(&path).unwrap());
    let db = Db::open(&path).unwrap();
    assert_eq!(bench("library_prefs_load", "us", || crate::library::Prefs::load(&db).unwrap()).themes.len(), 3);

    use crate::backup::{Snapshot, unpack};
    drop(bench("backup_snapshot_3000", "ms", || Snapshot::take(&db).unwrap()));
    let zip = dir.0.join("backup.zip");
    measure("backup_zip_3000", "ms", || Snapshot::take(&db).unwrap(), |snapshot| snapshot.write_zip(&zip).unwrap());
    let restore = dir.0.join("restore");
    std::fs::create_dir_all(&restore).unwrap();
    let version = db.schema_version().unwrap();
    assert_eq!(bench("backup_unpack_3000", "ms", || unpack(&zip, &restore, version).unwrap()).songs, SONG_COUNT as i64);

    use crate::package::{import, pack, read};
    drop(bench("package_pack", "us", || pack(&db, service).unwrap()));
    let file = dir.0.join("Sunday.wbservice");
    measure("package_write", "us", || pack(&db, service).unwrap(), |packed| packed.write(&file).unwrap());
    assert_eq!(bench("package_read", "us", || read(&file).unwrap()).name(), "Sunday");
    let (imported, _) = measure("package_import_3000", "ms", || read(&file).unwrap(), |package| {
        // The package goes after the clock stops: deleting its folder is not importing.
        (import(&db, &package, "Imported").unwrap(), package)
    });
    assert_eq!((imported.1.songs_added, db.search_songs("").unwrap().len()), (0, SONG_COUNT));
    drop(db);
}

#[test]
#[ignore]
fn perf_songs() {
    calibrate("songs");
    let slides = bench("song_slides_3000", "ms", || {
        let slides = |s: &Song| crate::song::translated_slides(&s.lyrics, &s.translation, &s.arrangement, 4).len();
        SONGS.iter().map(slides).sum::<usize>()
    });
    assert!(slides > SONG_COUNT * 5, "{slides}");
    let chorded: Vec<&Song> = SONGS.iter().filter(|s| crate::chords::has_chords(&s.lyrics)).collect();
    assert!(chorded.len() > SONG_COUNT / 5);
    let transposed = bench("song_transpose_chorded_3000", "ms", || {
        chorded.iter().map(|s| crate::chords::transpose_lyrics(&s.lyrics, 2, &s.key)).collect::<Vec<_>>()
    });
    assert!(transposed.iter().zip(&chorded).all(|(t, s)| *t != s.lyrics));
    let groups = bench("duplicates_find_3000", "ms", || crate::duplicates::find(&SONGS));
    assert!(groups.iter().filter(|g| g.confidence >= 40).count() >= REPEATED_TITLES.len(), "{}", groups.len());

    use crate::songfile;
    let songs = &SONGS[..100];
    let plain = |s: &Song| {
        let lyrics = crate::chords::strip_lyrics(&s.lyrics);
        let line = |l: &str| l.strip_prefix('[').and_then(|l| l.strip_suffix(']')).unwrap_or(l).to_string();
        lyrics.lines().map(line).collect::<Vec<_>>().join("\n")
    };
    let opensong = |s: &Song| {
        let lines = crate::chords::strip_lyrics(&s.lyrics);
        let lines = lines.lines().map(|l| match l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            Some(label) => format!("[{}]", short(label)),
            None => format!(" {l}"),
        });
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<song>\n  <title>{}</title>\n  <author>{}</author>\n  \
             <presentation>{}</presentation>\n  <lyrics>{}</lyrics>\n</song>",
            s.title,
            s.author,
            s.arrangement,
            lines.collect::<Vec<_>>().join("\n")
        )
    };
    fn files(songs: &[Song], ext: &str, write: impl Fn(&Song) -> String) -> Vec<(String, String)> {
        songs.iter().map(|s| (format!("{}.{ext}", s.title), write(s))).collect()
    }
    let songselect = |s: &Song| {
        format!(
            "{}\n\n{}\n\nCCLI Song # {}\n{}\n{}\nFor use solely with the SongSelect® Terms of Use. All rights reserved. \
             www.ccli.com\nCCLI License # 1234567\n",
            s.title,
            plain(s),
            s.ccli,
            s.author.replace(", ", " | "),
            s.copyright
        )
    };
    let formats = [
        ("songfile_parse_openlyrics_100", files(songs, "xml", songfile::to_openlyrics)),
        ("songfile_parse_chordpro_100", files(songs, "cho", songfile::to_chordpro)),
        ("songfile_parse_opensong_100", files(songs, "", opensong)),
        ("songfile_parse_text_100", files(songs, "txt", |s| format!("{}\n\n{}\n", s.title, plain(s)))),
        ("songfile_parse_songselect_100", files(songs, "txt", songselect)),
    ];
    for (name, files) in formats {
        let parse = || files.iter().map(|(file, text)| songfile::parse(file, text.as_bytes())).collect::<Vec<_>>();
        let read = bench(name, "ms", parse);
        for (song, read) in songs.iter().zip(read) {
            let read = read.unwrap_or_else(|e| panic!("{name}: {e:#}"));
            assert_eq!(read.title, song.title, "{name}");
            assert!(read.lyrics.len() * 2 > crate::chords::strip_lyrics(&song.lyrics).len(), "{name}: {}", read.lyrics);
        }
    }
}

#[test]
#[ignore]
fn perf_media_thumb() {
    calibrate("media_thumb");
    let dir = TempDir::new("thumb");
    let picture = jpeg(&dir.0);
    let thumb = dir.0.join("thumb.png");
    bench("media_thumb_1920x1080", "ms", || crate::media::make_thumb(&picture, &thumb).unwrap());
    assert_eq!(image::image_dimensions(&thumb).unwrap(), (160, 90));
}

/// The wireless stage display's push ([remote](crate::remote)): a slide change serialized as the main thread does it,
/// handed to the server's thread and read whole by a screen on this computer (loopback).
#[test]
#[ignore]
fn perf_remote_push() {
    use crate::remote::{server_tests, wire};
    calibrate("remote_push");
    let (server, _counts, _asks) = server_tests::serve();
    let mut screen = server_tests::stream(server.port());
    let lines = |words: &[&str]| words.iter().map(|w| (w.to_string(), false)).collect();
    let mut n = 0;
    let (name, data) = bench("remote_push_slide", "us", || {
        n += 1;
        let stage = wire::Stage {
            layout: "lyrics",
            title: format!("Song {n} · Verse 1"),
            now_slide: wire::Slide {
                lines: lines(&["Amazing grace how sweet the sound", "That saved a wretch like me"]),
                ..Default::default()
            },
            next_slide: wire::Slide {
                lines: lines(&["Twas grace that taught my heart", "And grace my fears relieved"]),
                ..Default::default()
            },
            next_section: "Verse 2".into(),
            clock: "9:41 AM".into(),
            ..Default::default()
        };
        server.publish("stage", serde_json::to_string(&stage).unwrap());
        server_tests::next_event(&mut screen)
    });
    assert_eq!(name, "stage");
    assert!(data.contains(&format!("\"Song {n} · Verse 1\"")), "{data}");
}

/// The phone remote's Next, tap to screen on this computer (loopback): the phone's POST read and its PIN checked,
/// the command handed to a main thread that publishes the next slide and answers, and the screen reading it whole.
/// The app's own work for the slide (showing it, building the event) is not in it: `remote_push` and the e2e have it.
#[test]
#[ignore]
fn perf_remote_tap() {
    use crate::remote::{server_tests, wire};
    use futures::StreamExt;
    calibrate("remote_tap");
    let (server, _counts, mut asks) = server_tests::serve();
    let port = server.port();
    let mut screen = server_tests::stream(port);
    std::thread::spawn(move || {
        let mut n = 0;
        while let Some(asked) = futures::executor::block_on(asks.next()) {
            n += 1;
            let stage = wire::Stage { title: format!("Slide {n}"), ..Default::default() };
            server.publish("stage", serde_json::to_string(&stage).unwrap());
            _ = asked.answer.send(Ok(None));
        }
    });
    let mut n = 0;
    let (name, data) = bench("remote_tap_next", "us", || {
        n += 1;
        let answer = server_tests::post(port, server_tests::PIN, r#"{"cmd":"next"}"#);
        assert!(answer.ends_with(r#""ok":true}"#), "{answer}");
        server_tests::next_event(&mut screen)
    });
    assert_eq!(name, "stage");
    assert!(data.contains(&format!("\"Slide {n}\"")), "{data}");
}

/// 200 people's phones following the words on this computer (loopback). The phone remote's Next as `remote_tap_next`
/// times it, but a moment apart (no hand taps every half millisecond), with nobody following and then with all 200
/// attached and each tap's slide sent to them too; a slide published to the last of them having it. Last, with every
/// reader's place taken, a phone still signs in and a stage screen connects.
#[test]
#[ignore]
fn perf_remote_readers() {
    use crate::remote::{server_tests, wire};
    use futures::StreamExt;
    use std::io::Read as _;
    const READERS: usize = 200;
    calibrate("remote_readers");
    let words = |n: i32| format!(r#"{{"lines":[["Amazing grace how sweet the sound",false],["That saved a wretch like me",false]],"n":{n}}}"#);
    let (server, _counts, mut asks) = server_tests::serve();
    let port = server.port();
    server.set_words(true);
    let server = std::sync::Arc::new(server);
    let main = server.clone();
    std::thread::spawn(move || {
        let mut n = 0;
        while let Some(asked) = futures::executor::block_on(asks.next()) {
            n += 1;
            let stage = wire::Stage { title: format!("Slide {n}"), ..Default::default() };
            main.publish("stage", serde_json::to_string(&stage).unwrap());
            main.publish("words", words(n));
            _ = asked.answer.send(Ok(None));
        }
    });
    let mut screen = server_tests::stream(port);
    let mut n = 0;
    let mut taps = |name: &str| {
        measure(name, "us", || std::thread::sleep(Duration::from_millis(2)), |()| {
            n += 1;
            let answer = server_tests::post(port, server_tests::PIN, r#"{"cmd":"next"}"#);
            assert!(answer.ends_with(r#""ok":true}"#), "{answer}");
            let (name, data) = server_tests::next_event(&mut screen);
            assert!(name == "stage" && data.contains(&format!("\"Slide {n}\"")), "{name} {data}");
        })
    };
    taps("remote_tap_next_spaced");
    let mut readers: Vec<_> = (0..READERS).map(|_| server_tests::words(port, "/events?for=words")).collect();
    let mut sent = 0;
    bench("remote_push_200_readers", "us", || {
        sent -= 1;
        server.publish("words", words(sent));
        for reader in &mut readers {
            while !server_tests::next_event(reader).1.ends_with(&format!("\"n\":{sent}}}")) {}
        }
    });
    // Phones elsewhere take what comes by themselves: here a thread reads it away, now and then.
    let mut taken: Vec<_> = readers.into_iter().map(|reader| reader.into_inner()).collect();
    taken.iter().for_each(|stream| stream.set_nonblocking(true).unwrap());
    std::thread::spawn(move || {
        let mut away = [0; 64 * 1024];
        loop {
            for stream in &mut taken {
                while matches!(stream.read(&mut away), Ok(n) if n > 0) {}
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    taps("remote_tap_next_200_readers");
    assert_eq!(server.counts().readers, READERS, "a reader was dropped");
    let more: Vec<_> = (READERS..256).map(|_| server_tests::stream_at(port, "/events?for=words")).collect();
    let full = server_tests::get(&server, "/events?for=words");
    assert!(full.starts_with("HTTP/1.1 503 "), "{full}");
    drop((server_tests::phone_stream(port), server_tests::stream(port), more));
}

/// A phone's search as the Bible and Songs tabs send it, keystroke to answer on this computer (loopback): the POST
/// read and its PIN checked, then the query on the server's own read-only connection of a library file, off the main
/// thread ([search](crate::remote::search)), and the answer read whole.
#[test]
#[ignore]
fn perf_remote_search() {
    use crate::remote::server_tests;
    calibrate("remote_search");
    let dir = TempDir::new("remote-search");
    let library = file_library(&dir.0);
    let bible = library.db.bibles().unwrap()[0].0;
    let (server, _counts, _asks) = server_tests::serve_library(Some(library.path.clone()));
    let ask = |name, body: String| bench(name, "us", || server_tests::post(server.port(), server_tests::PIN, &body));
    let verses = |text: &str| format!(r#"{{"cmd":"find_verses","bible":{bible},"text":"{text}"}}"#);
    let found = ask("remote_search_reference", verses("jn 3:16-18"));
    assert!(found.contains(r#""label":"John 3:16–18""#), "{found}");
    let found = ask("remote_search_verses_31102", verses("lord"));
    assert_eq!(found.matches(r#""label":"#).count(), crate::remote::search::MAX_HITS, "{found}");
    let found = ask("remote_search_songs_3000", r#"{"cmd":"find_songs","text":"gra"}"#.into());
    assert_eq!(found.matches(r#""id":"#).count(), crate::remote::search::MAX_HITS, "{found}");
    let found = ask("remote_search_books", format!(r#"{{"cmd":"books","bible":{bible}}}"#));
    assert!(found.contains(r#""data":[[1,"#), "{found}");
    drop(server);
}

/// Not a benchmark: writes the benchmarks' file library (3,000 songs, the Bible, a picture, a service) into the folder
/// `WORSHIP_BADI_QA_LIBRARY` names, as `library/library.db` and its `media/`, for the quality skill's startup
/// measurement (app.py, `library_3000`). Does nothing without it.
#[test]
#[ignore]
fn qa_library() {
    let Some(dir) = std::env::var_os("WORSHIP_BADI_QA_LIBRARY") else { return };
    drop(file_library(Path::new(&dir)));
}

/// A service package whose theme has a 200 MB video background already in the library, imported again: the file
/// work (comparing the two copies byte for byte) is `prepare`'s, off the main thread; `import_prepared` is what
/// is left on it.
#[test]
#[ignore]
fn perf_package_video() {
    use crate::package::{Here, import_prepared, pack, prepare, read};
    use crate::theme::{Background, Theme};
    calibrate("package_video");
    let dir = TempDir::new("package-video");
    let db = Db::open(&dir.0.join("library").join("library.db")).unwrap();
    let video = db.media_dir().join("loop.mp4");
    std::fs::write(&video, vec![7u8; 200 << 20]).unwrap();
    let theme = db.save_theme(&Theme { name: "Loop".into(), background: Background::Video(video), ..Theme::default() }).unwrap();
    let service = db.create_service("Sunday").unwrap();
    let item = Item::Custom { title: "Welcome".into(), text: "Welcome".into(), theme_id: Some(theme), advance: None };
    db.save_service_items(service, &[ServiceItem::new(item)]).unwrap();
    let file = dir.0.join("Sunday.wbservice");
    pack(&db, service).unwrap().write(&file).unwrap();
    let package = read(&file).unwrap();
    let here = || Here::of(&db).unwrap();
    drop(bench("package_prepare_video_200mb", "ms", || prepare(&package, here()).unwrap()));
    let (_, summary) = measure(
        "package_import_video_200mb_main",
        "ms",
        || prepare(&package, here()).unwrap(),
        |prepared| import_prepared(&db, &package, prepared, "Imported", &[], crate::db::Words::Mine).unwrap().unwrap(),
    );
    assert_eq!((summary.themes_reused, summary.media), (1, 0));
}

/// The daily automatic backup of the 3,000-song library with a 100 MB video in its media folder, after the first
/// one, which copies media once beside the zips rather than into each.
#[test]
#[ignore]
fn perf_backup_auto() {
    use crate::backup::Snapshot;
    calibrate("backup_auto");
    let dir = TempDir::new("backup-auto");
    let FileLibrary { db, path, .. } = file_library(&dir.0);
    std::fs::write(db.media_dir().join("loop.mp4"), vec![7u8; 100 << 20]).unwrap();
    let folder = dir.0.join("backups");
    std::fs::create_dir_all(&folder).unwrap();
    let snapshot = || Snapshot::take_file(&path, db.media_dir()).unwrap();
    snapshot().write_auto(&folder, 10).unwrap();
    let zip = measure("backup_auto_media_100mb", "ms", snapshot, |s| s.write_auto(&folder, 10).unwrap().zip);
    assert!(zip.is_file());
}

#[test]
#[ignore]
fn perf_data() {
    calibrate("data");
    let dir = TempDir::new("data");
    let file = |n: usize| dir.0.join(format!("songs-{n}")).join("library.db");
    let mut n = 0usize;
    let added = measure(
        "songs_add_3000",
        "ms",
        || {
            n += 1;
            // Two runs back: closed by now.
            _ = std::fs::remove_dir_all(file(n.saturating_sub(2)).parent().unwrap());
            Db::open(&file(n)).unwrap()
        },
        |db| db.add_songs(&SONGS).unwrap().0,
    );
    assert_eq!(added, SONG_COUNT);

    let FileLibrary { db, .. } = file_library(&dir.0);
    let ids: Vec<i64> = db.search_songs("").unwrap().iter().step_by(200).map(|s| s.id).collect();
    assert_eq!(ids.len(), 15);
    let read = bench("service_song_reads_15", "us", || ids.iter().filter(|&&id| db.song(id).unwrap().is_some()).count());
    assert_eq!(read, 15);
    assert_eq!(bench("service_songs_batch_15", "us", || db.songs(&ids).unwrap()).len(), 15);
    assert!(bench("song_tags_3000", "us", || db.song_tags().unwrap()).len() == TAGS.len());
    let bible = db.bibles().unwrap()[0].0;
    let chapters = bench("bible_chapter_counts_66", "us", || {
        (1..=66).map(|book| db.chapter_count(bible, book).unwrap()).sum::<u32>()
    });
    assert_eq!(chapters as usize, CHAPTERS.iter().sum::<usize>());
    assert_eq!(bench("bible_search_the_31102", "us", || db.search_verses(bible, "the", 200).unwrap()).len(), 200);
    assert_eq!(bench("bible_search_palette_31102", "us", || db.search_verses(bible, "lord", 8).unwrap()).len(), 8);
    let mut on = false;
    bench("setting_write_file", "us", || {
        on = !on;
        db.set_setting("perf_toggle", if on { "on" } else { "off" }).unwrap()
    });

    // 64 MB, the size of a short video.
    let video = dir.0.join("clip.mp4");
    std::fs::write(&video, vec![7u8; 64 << 20]).unwrap();
    let media = db.media_dir();
    // The last run's copy goes first, so each run copies to the same name.
    let setup = || _ = std::fs::remove_file(media.join("clip.mp4"));
    let copy = measure("media_import_64mb", "ms", setup, |()| crate::db::import_media(&media, &video).unwrap());
    assert_eq!(std::fs::metadata(&copy).unwrap().len(), 64 << 20);
    drop(db);
}

/// FNV-1a of `text`: a fingerprint of a large output that a refactor must not change.
fn fingerprint(text: &str) -> u64 {
    text.bytes().fold(0xcbf29ce484222325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3))
}

/// Duplicates and slides of the generated library are what they were before their code was made faster.
#[test]
fn songs_work_out_as_before() {
    // Numbered: the generated songs have no ids, and groups of equal confidence are ordered by them.
    let numbered: Vec<Song> = SONGS.iter().enumerate().map(|(n, s)| Song { id: n as i64 + 1, ..s.clone() }).collect();
    let groups = crate::duplicates::find(&numbered);
    assert_eq!((groups.len(), fingerprint(&format!("{groups:?}"))), (47, 0xb33823bc854e8fe5));
    for (max, expected) in [(0, 0x8a5add62e6d4485d), (2, 0x2147656a79de7151), (4, 0xedaec59c67674b3d)] {
        let slides = |s: &Song| crate::song::translated_slides(&s.lyrics, &s.translation, &s.arrangement, max);
        let slides: Vec<_> = SONGS.iter().map(slides).collect();
        assert_eq!(fingerprint(&format!("{slides:?}")), expected, "{max} lines");
    }
}

/// `import_bible` as it was at schema version 1, for a library left there.
fn import_bible_before_v2(db: &Db, bible: &ParsedBible) -> i64 {
    let tx = db.conn().unchecked_transaction().unwrap();
    let old: Option<i64> = tx.query_row("SELECT id FROM bibles WHERE name = ?1", [&bible.name], |r| r.get(0)).ok();
    if let Some(old) = old {
        tx.execute("DELETE FROM verses_fts WHERE bible_id = ?1", [old]).unwrap();
        tx.execute("DELETE FROM bibles WHERE id = ?1", [old]).unwrap();
    }
    tx.execute("INSERT INTO bibles (name) VALUES (?1)", [&bible.name]).unwrap();
    let id = tx.last_insert_rowid();
    for b in &bible.books {
        tx.execute("INSERT INTO books (bible_id, number, name) VALUES (?1, ?2, ?3)", rusqlite::params![id, b.number, b.name])
            .unwrap();
    }
    let mut stmt = tx.prepare("INSERT INTO verses (bible_id, book, chapter, verse, text) VALUES (?1, ?2, ?3, ?4, ?5)").unwrap();
    for v in &bible.verses {
        stmt.execute(rusqlite::params![id, v.book, v.chapter, v.verse, v.text]).unwrap();
    }
    drop(stmt);
    tx.execute(
        "INSERT INTO verses_fts (text, bible_id, book, chapter, verse)
         SELECT text, bible_id, book, chapter, verse FROM verses WHERE bible_id = ?1 ORDER BY book, chapter, verse",
        [id],
    )
    .unwrap();
    tx.commit().unwrap();
    id
}

/// The verse search's first version, one sorted query on the index at schema version 1, with today's words: the exact
/// phrase first, then Bible order, the limit applied last.
fn search_verses_before_v2(db: &Db, bible: i64, query: &str, limit: usize) -> Vec<bible::Verse> {
    let common = |word: &str| {
        let sql = "SELECT count(*) FROM verses_fts WHERE verses_fts MATCH ?1 AND bible_id = ?2";
        db.conn().query_row(sql, rusqlite::params![word, bible], |r| r.get::<_, i64>(0)).unwrap() >= crate::db::COMMON
    };
    let words = [crate::db::verse_query(query, common), crate::db::fts_prefix_query(query)].into_iter().flatten();
    let phrase = format!("\"{}\"", query.split_whitespace().collect::<Vec<_>>().join(" ").replace('"', "\"\""));
    let mut stmt = db
        .conn()
        .prepare(
            "SELECT book, chapter, verse, text FROM verses_fts WHERE verses_fts MATCH ?1 AND bible_id = ?2
             ORDER BY rowid IN (SELECT rowid FROM verses_fts WHERE verses_fts MATCH ?3) DESC, book, chapter, verse
             LIMIT ?4",
        )
        .unwrap();
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let found = |words: String| {
        let rows = stmt.query_map(rusqlite::params![words, bible, phrase, limit], |r| {
            Ok(bible::Verse { book: r.get(0)?, chapter: r.get(1)?, verse: r.get(2)?, last: r.get(2)?, text: r.get(3)? })
        });
        rows.unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()
    };
    words.map(found).find(|verses| !verses.is_empty()).unwrap_or_default()
}

const VERSE_QUERIES: [(&str, usize); 15] = [
    ("lord", 200),
    ("lord", 8),
    ("the", 200),
    ("the lord", 30),
    ("the lord", usize::MAX),
    ("unto the", 500),
    (RARE_PHRASE, 200),
    ("pillar of", 3),
    ("salt pillar", 200),
    ("John 3:16", 200),
    ("3 16", 200),
    ("\"lord\" OR", 200),
    ("LÓRD", 8),
    ("zebra", 200),
    ("--", 200),
];

/// A library left at each earlier schema version with two Bibles (one given backwards, and read back backwards where
/// no ORDER BY pins it: only the order the index keeps may decide) finds the same verses, in the same order, after the
/// migrations as the first version's query did before them, with every other row as it was. A Bible replaced and one
/// deleted after them search as in a library that was always new.
#[test]
fn migrated_bibles_search_as_before() {
    let dir = TempDir::new("migrate-bibles");
    let backwards = ParsedBible { name: "Second".into(), verses: BIBLE.verses.iter().rev().cloned().collect(), ..BIBLE.clone() };
    let mut changed = ParsedBible { verses: vec![], ..backwards.clone() };
    for v in BIBLE.verses.iter().filter(|v| v.book != 2) {
        let text = if v.verse == 1 { format!("{} zebra", v.text) } else { v.text.clone() };
        changed.verses.push(bible::Verse { text, ..v.clone() });
    }
    let found = |db: &Db, bible: i64| -> Vec<Vec<bible::Verse>> {
        VERSE_QUERIES.iter().map(|&(q, limit)| db.search_verses(bible, q, limit).unwrap()).collect()
    };
    let new = Db::open(&dir.0.join("new.db")).unwrap();
    let (first, second) = (new.import_bible(&BIBLE).unwrap(), new.import_bible(&backwards).unwrap());
    let replaced = new.import_bible(&changed).unwrap();
    new.delete_bible(first).unwrap();
    // What is left, imported once: its index has no row of a replaced or deleted Bible.
    let once = Db::open(&dir.0.join("once.db")).unwrap();
    once.import_bible(&changed).unwrap();
    // The one version whose verse index `import_bible_before_v2` can write: migration 2 changed it.
    for version in 1..2 {
        let path = dir.0.join(format!("v{version}.db"));
        let old = Db::open_at_version(&path, version).unwrap();
        assert_eq!(import_bible_before_v2(&old, &BIBLE), first);
        old.conn().pragma_update(None, "reverse_unordered_selects", true).unwrap();
        assert_eq!(import_bible_before_v2(&old, &backwards), second);
        old.conn().pragma_update(None, "reverse_unordered_selects", false).unwrap();
        let before: Vec<Vec<Vec<bible::Verse>>> = [first, second]
            .map(|bible| VERSE_QUERIES.iter().map(|&(q, limit)| search_verses_before_v2(&old, bible, q, limit)).collect())
            .into();
        assert!(before[1][0].len() == 200 && before[1][4].len() > 200 && before[1][6].len() == 6);
        let tables = library_tables(&old);
        let content = library_content(&old, &tables);
        drop(old);

        let db = Db::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), crate::db::SCHEMA_VERSION);
        assert_eq!([found(&db, first), found(&db, second)], *before, "from version {version}");
        assert_eq!(library_content(&db, &tables), content, "from version {version}");
        let (import, search) = (Db::open(&path).unwrap(), Db::open_read_only(&path).unwrap());
        assert_eq!((found(&import, second), found(&search, second)), (before[1].clone(), before[1].clone()));
        drop((import, search));

        assert_eq!(db.import_bible(&changed).unwrap(), replaced);
        db.delete_bible(first).unwrap();
        assert_eq!(found(&db, replaced), found(&new, replaced), "after migrating from version {version}");
        assert_eq!(found(&db, first), found(&new, first));
        assert_eq!(found(&db, replaced)[13].len(), 200, "the changed verses");
        // The index holds what importing the Bible left once makes: a row left of a replaced or deleted Bible is never
        // found (the search reads verses that exist), but it would take space.
        let rows = |db: &Db| {
            let sql = "SELECT COUNT(*) FROM verses_fts WHERE verses_fts MATCH 'the OR lord OR zebra'";
            db.conn().query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap()
        };
        assert_eq!(rows(&db), rows(&once));
        db.conn().execute("INSERT INTO verses_fts (verses_fts) VALUES ('integrity-check')", []).unwrap();
    }
}

fn odd_songs() -> Vec<Song> {
    let song = |title: &str, lyrics: &str, author: &str, tags: &str, number: &str, translation: &str| Song {
        title: title.into(),
        lyrics: lyrics.into(),
        author: author.into(),
        tags: tags.into(),
        songbook_number: number.into(),
        translation: translation.into(),
        ..Song::default()
    };
    vec![
        song("Glory Train", "[G]glo[D]ry to the [C]king\nlord have mercy", "", "Gospel", "", ""),
        song("Jésus est le rocher", "Ô Jésus, mon Sauveur", "Hélène Côté", "French", "", "Jesus is the rock"),
        song("Χριστός ανέστη", "Χριστός ανέστη εκ νεκρών", "", "Easter", "", ""),
        song("Blessed 100%", "it_is well with my soul", "O'Neil", "Hymn, Classic", "100", ""),
        song("\"Grace\" alone", "grace OR love NEAR(this) -minus title:grace ^start", "", "", "7a", ""),
        song("Straße der Gnade", "Größer ist die Liebe", "", "German", "", ""),
        song("   Spaced   title  ", "word* AND (paren)", "", "", "", "Translation line ö"),
    ]
}

const TYPED_SONG_QUERIES: [&str; 38] = [
    "", "   ", "g", "G", "gr", "gra", "grace", "riv", "great is your mercy", "carry me home", "glory", "glo", "king",
    "gospel", "hymn", "classic", "100%", "100", "it_is", "o_e", "%", "jesus", "JÉSUS", "ô", "Χριστός", "χρι", "strasse",
    "straße", "größer", "\"grace\"", "\"", "grace OR love", "NEAR(this)", "title:grace", "-minus", "^start", "word*",
    "(paren) AND",
];

/// Every row of every table but the search indexes, as text: a migration must leave them as they were.
fn library_content(db: &Db, tables: &[(String, String)]) -> Vec<String> {
    let mut rows = vec![];
    for (table, columns) in tables {
        let mut stmt = db.conn().prepare(&format!("SELECT {columns} FROM {table}")).unwrap();
        let n = stmt.column_count();
        let mut read = stmt.query([]).unwrap();
        while let Some(r) = read.next().unwrap() {
            let values: Vec<rusqlite::types::Value> = (0..n).map(|i| r.get(i).unwrap()).collect();
            rows.push(format!("{table} {values:?}"));
        }
    }
    rows.sort();
    rows
}

/// The library's tables but the search indexes, each with its columns: what `library_content` reads of a later
/// version of it, whose migrations may have added to both.
fn library_tables(db: &Db) -> Vec<(String, String)> {
    db.conn()
        .prepare(
            "SELECT t.name, group_concat(c.name, ', ') FROM sqlite_schema t, pragma_table_info(t.name) c
             WHERE t.type = 'table' AND t.name NOT LIKE '%fts%' GROUP BY t.name ORDER BY t.name",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

fn song_ids(db: &Db) -> Vec<Vec<i64>> {
    let ids = |q: &&str| db.search_song_heads(q, usize::MAX).unwrap().into_iter().map(|h| h.id).collect();
    TYPED_SONG_QUERIES.iter().map(ids).collect()
}

fn song_index_is_sound(db: &Db) {
    db.conn().execute("INSERT INTO songs_fts (songs_fts) VALUES ('integrity-check')", []).unwrap();
}

/// A library left at each earlier schema version by this tree finds the same songs, in the same order, after the
/// migrations as before them, with every other row as it was; and edits made after them search as in a library
/// that was always new. The second connections (an import's, a search's) open it too.
#[test]
fn migrated_libraries_search_as_before() {
    let dir = TempDir::new("migrate");
    let songs: Vec<Song> = SONGS.iter().cloned().chain(odd_songs()).collect();
    let edit = |db: &Db| {
        let mut s = db.song(5).unwrap().unwrap();
        s.title = "Renamed [D]river".into();
        s.lyrics = "[A]brand new [E]words".into();
        db.save_song(&s).unwrap();
        db.delete_song(6).unwrap();
        db.merge_songs(7, &[8], true).unwrap();
        db.save_song(&Song { title: "Zebra crossing".into(), lyrics: "gracefully".into(), ..Song::default() }).unwrap();
    };
    let new = Db::open(&dir.0.join("new.db")).unwrap();
    new.add_songs(&songs).unwrap();
    edit(&new);
    for version in 1..crate::db::SCHEMA_VERSION {
        let path = dir.0.join(format!("v{version}.db"));
        let old = Db::open_at_version(&path, version).unwrap();
        assert_eq!(old.add_songs_v1(&songs).unwrap().len(), songs.len());
        let tables = library_tables(&old);
        let (ids, content) = (song_ids(&old), library_content(&old, &tables));
        assert!(ids.iter().filter(|ids| !ids.is_empty()).count() > 30, "the queries find something");
        // A search connection refuses a library it has no queries for; the app opens it only after `open`.
        assert!(Db::open_read_only(&path).is_err());
        drop(old);

        let db = Db::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), crate::db::SCHEMA_VERSION);
        assert_eq!(song_ids(&db), ids, "from version {version}");
        assert_eq!(library_content(&db, &tables), content, "from version {version}");
        song_index_is_sound(&db);
        let (import, search) = (Db::open(&path).unwrap(), Db::open_read_only(&path).unwrap());
        assert_eq!((song_ids(&import), song_ids(&search)), (ids.clone(), ids));
        drop((import, search));

        edit(&db);
        assert_eq!(song_ids(&db), song_ids(&new), "edited after migrating from version {version}");
        song_index_is_sound(&db);
    }
}

/// A big church's library: 20,000 songs, five Bibles, 1,000 media files, 500 services of 15 items and ten years of
/// use, in a file.
struct BigLibrary {
    db: Db,
    path: PathBuf,
    songs: Vec<Song>,
    services: Vec<i64>,
}

const BIG_SONGS: usize = 20_000;

fn big_songs() -> Vec<Song> {
    let mut rng = Rng(29);
    let words = varied_words(30_000);
    let mut songs: Vec<Song> = (0..BIG_SONGS).map(|n| song(&mut rng, n)).collect();
    for (n, song) in songs.iter_mut().enumerate() {
        let line: Vec<&str> = (0..6).map(|_| words[80 + rng.below(words.len() - 80)].as_str()).collect();
        song.lyrics.push_str(&format!("\n{}", line.join(" ")));
        if n >= 60 && n.is_multiple_of(50) {
            song.title = format!("{} {}", song.title, n / 600);
        }
    }
    songs
}

fn big_library(dir: &Path) -> BigLibrary {
    let path = dir.join("library").join("library.db");
    let db = Db::open(&path).unwrap();
    let songs = big_songs();
    db.add_songs(&songs).unwrap();
    let varied = varied_bible();
    for n in 1..=5 {
        db.import_bible(&ParsedBible { name: format!("Bible {n}"), ..varied.clone() }).unwrap();
    }
    let ids = db.song_ids().unwrap();
    let media_dir = db.media_dir();
    let services = db
        .in_transaction(|| {
            for n in 0..1000 {
                let path = media_dir.join(format!("picture-{n}.jpg"));
                std::fs::write(&path, b"x")?;
                db.add_media(&Media { id: 0, name: format!("Picture {n}"), path, kind: MediaKind::Image, duration_ms: 0, pages: 0, clip: Default::default() })?;
            }
            (0..500).map(|n| db.create_service(&format!("Service {n}"))).collect::<anyhow::Result<Vec<_>>>()
        })
        .unwrap();
    for (n, &service) in services.iter().enumerate() {
        let item = |i: usize| match i % 5 {
            0 => Item::Custom { title: "Welcome".into(), text: "Welcome\n\nNotices".into(), theme_id: None, advance: None },
            1 => Item::Media { ids: vec![(n * 15 + i) as i64 % 1000 + 1], name: "Picture".into(), fill: false, advance: None, repeat: false },
            _ => Item::song(ids[(n * 97 + i * 13) % ids.len()], "Song".into()),
        };
        db.save_service_items(service, &(0..15).map(|i| ServiceItem::new(item(i))).collect::<Vec<_>>()).unwrap();
        db.set_service_date(service, Some("2025-01-05")).unwrap();
    }
    db.conn()
        .execute(
            "INSERT OR IGNORE INTO song_usage (song_id, day, title, author, copyright, ccli)
             SELECT s.id, date('2016-01-03', (n.value * 7) || ' days'), s.title, s.author, s.copyright, s.ccli
             FROM json_each(?1) n JOIN songs s ON s.id % 520 = n.value % 520 AND s.id < 6000",
            [serde_json::to_string(&(0..520).collect::<Vec<_>>()).unwrap()],
        )
        .unwrap();
    BigLibrary { db, path, songs, services }
}

/// Quick: a median and minimum of at least 5 runs and 80 ms, in microseconds, not a `PERF` record.
fn look<R>(name: &str, mut run: impl FnMut() -> R) -> R {
    let (mut times, mut last) = (vec![], black_box(run()));
    let start = Instant::now();
    while times.len() < 5 || start.elapsed() < Duration::from_millis(80) {
        let from = Instant::now();
        let out = black_box(run());
        times.push(from.elapsed());
        last = out;
    }
    times.sort_unstable();
    println!("SCALE {name:40} {:>10.1} {:>10.1}", times[times.len() / 2].as_secs_f64() * 1e6, times[0].as_secs_f64() * 1e6);
    last
}

/// What the main thread asks of a big library, and what its imports hold it for.
#[test]
#[ignore]
fn scale_library() {
    let dir = TempDir::new("scale");
    let BigLibrary { db, path, songs, services } = big_library(&dir.0);
    println!("library.db {} MB", std::fs::metadata(&path).unwrap().len() >> 20);
    let heads = |name: &str, query: &str, limit: usize| look(&format!("{name} [{query}]"), || db.search_song_heads(query, limit).unwrap()).len();
    for query in ["", "g", "gr", "grace", "carry me home", "great is your mercy", "the lord", "zebra"] {
        heads("list", query, usize::MAX);
    }
    for query in ["g", "gr", "grace", "the", "great is your mercy", "you the and"] {
        heads("palette", query, 8);
    }
    for query in ["grcae", "great is your mxxxcy", "hallelujha", "qqqq"] {
        look(&format!("close [{query}]"), || db.close_song_heads(query, 8).unwrap());
    }
    look("song_tags", || db.song_tags().unwrap());
    println!("used {}", look("last_shown", || db.last_shown().unwrap()).len());
    let mut n = 0;
    look("save_song", || {
        n += 1;
        let mut song = db.song(100).unwrap().unwrap();
        song.notes = format!("{n}");
        db.save_song(&song).unwrap()
    });
    look("delete_and_restore_song", || db.restore_song(db.delete_song(200).unwrap().unwrap()).unwrap());
    let edited = db.song(100).unwrap().unwrap();
    let mut edits = 0;
    let mut save = || {
        edits += 1;
        db.save_song(&Song { lyrics: format!("{}\nedit {edits}", edited.lyrics), ..edited.clone() }).unwrap();
    };
    for query in ["", "gr", "grcae"] {
        look(&format!("save_then_list [{query}]"), || { save(); db.search_song_heads(query, usize::MAX).unwrap() });
    }
    look("save_then_close [grcae]", || { save(); db.close_song_heads("grcae", 8).unwrap() });
    let file = dir.0.join("Sunday.wbservice");
    crate::package::pack(&db, services[0]).unwrap().write(&file).unwrap();
    let package = crate::package::read(&file).unwrap();
    look("package_import", || {
        let prepared = crate::package::prepare(&package, crate::package::Here::of(&db).unwrap()).unwrap();
        crate::package::import_prepared(&db, &package, prepared, "Imported", &[], crate::db::Words::Mine).unwrap()
    });
    look("merge_dry_run", || db.merge_songs(300, &[301], false).unwrap());
    look("services", || db.services().unwrap());
    look("service_items", || db.service_items(services[7]).unwrap());
    let items = db.service_items(services[7]).unwrap();
    look("save_service_items", || db.save_service_items(services[7], &items).unwrap());
    look("song_services", || db.song_services().unwrap());
    look("media", || db.media().unwrap());
    look("media_users", || db.media_users(500).unwrap());
    look("usage_csv", || db.song_usage_csv().unwrap());
    let span = crate::db::UsageSpan { from: "2016-01-01".into(), to: "2027-01-01".into(), service_days: true };
    look("usage_days", || db.usage_days(&span).unwrap());
    look("usage_report", || db.song_usage_report(&span).unwrap());
    look("songs_by_tag", || db.songs_by_tag().unwrap());
    look("song_ids", || db.song_ids().unwrap());
    let ids = db.song_ids().unwrap();
    look("set_song_themes_all", || db.set_song_themes(&ids, Some(1)).unwrap());
    look("songs_by_theme_all", || db.songs_by_theme(&ids).unwrap());
    look("themes", || db.themes().unwrap());
    look("bibles", || db.bibles().unwrap());
    let bible = db.bibles().unwrap()[4].0;
    for query in ["the", "the lord", "the king is my lan", "lord of the", "a b c", "zebra"] {
        look(&format!("verses [{query}]"), || db.search_verses(bible, query, 8).unwrap());
    }
    look("close_verses", || db.close_verses(bible, "the king is my lanternkeepr", 8).unwrap());
    look("purge_deleted", || db.purge_deleted_songs().unwrap());
    let all = db.all_songs().unwrap();
    look("all_songs", || db.all_songs().unwrap());
    look("duplicates_find", || crate::duplicates::find(&all));
    look("sort_songs_5000_again", || db.sort_songs(&songs[..5000]).unwrap());
    let fresh: Vec<Song> = songs[..5000].iter().map(|s| Song { title: format!("{} new", s.title), ..s.clone() }).collect();
    look("sort_songs_5000_new", || db.sort_songs(&fresh).unwrap());
    look("snapshot", || crate::backup::Snapshot::take(&db).unwrap());
    drop(db);
    look("reopen", || Db::open(&path).unwrap());
    let start = Instant::now();
    let db = Db::open(&path).unwrap();
    db.add_songs(&fresh).unwrap();
    println!("add_songs_5000 {:?}", start.elapsed());
}

/// Where a big library's bytes are, what deleting gives back, and how large the write-ahead log and the copies get.
#[test]
#[ignore]
fn scale_disk() {
    let dir = TempDir::new("scale-disk");
    let BigLibrary { db, path, .. } = big_library(&dir.0);
    let mb = |bytes: u64| bytes as f64 / 1e6;
    let file = |name: &str| std::fs::metadata(path.with_file_name(name)).map_or(0, |m| m.len());
    let int = |sql: &str| db.conn().query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    println!("DISK wal after the imports {:.1} MB", mb(file("library.db-wal")));
    db.conn().query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
    println!("DISK library.db {:.1} MB", mb(file("library.db")));
    let mut stmt = db.conn().prepare("SELECT name, SUM(pgsize), SUM(unused) FROM dbstat GROUP BY name ORDER BY 2 DESC LIMIT 14").unwrap();
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))).unwrap();
    rows.map(Result::unwrap).for_each(|(name, size, unused)| println!("DISK   {name:28} {:>7.2} MB, {:>5.2} unused", mb(size as u64), mb(unused as u64)));
    drop(stmt);
    let zip = dir.0.join("backup.zip");
    let write = || {
        crate::backup::Snapshot::take(&db).unwrap().write_zip(&zip).unwrap();
        mb(std::fs::metadata(&zip).unwrap().len())
    };
    println!("DISK one backup {:.1} MB", write());
    let song = db.song(100).unwrap().unwrap();
    let start = Instant::now();
    for n in 0..200 {
        db.save_song(&Song { notes: n.to_string(), ..song.clone() }).unwrap();
    }
    println!("DISK wal after 200 saved songs {:.1} MB in {:?}", mb(file("library.db-wal")), start.elapsed());
    let free = || (int("PRAGMA freelist_count"), int("PRAGMA page_count"));
    println!("DISK free pages {:?}", free());
    let bible = db.bibles().unwrap()[2].0;
    db.delete_bible(bible).unwrap();
    println!("DISK free pages without one Bible {:?}, a backup {:.1} MB", free(), write());
}

/// 5,000 song files read and put into a big library, and how long a write on the main thread waits meanwhile.
#[test]
#[ignore]
fn scale_import() {
    let dir = TempDir::new("scale-import");
    let BigLibrary { db, path, songs, .. } = big_library(&dir.0);
    let folder = dir.0.join("files");
    std::fs::create_dir(&folder).unwrap();
    for (n, song) in songs[..5000].iter().enumerate() {
        let (title, lyrics) = (format!("{} again {n}", song.title), crate::chords::strip_lyrics(&song.lyrics));
        std::fs::write(folder.join(format!("{n}.txt")), format!("{title}\n\n{lyrics}\n")).unwrap();
    }
    let start = Instant::now();
    let (read, failed) = crate::songfile::read_all(&[folder]);
    println!("IMPORT 5,000 files read in {:?}", start.elapsed());
    assert_eq!((read.len(), failed.len()), (5000, 0));
    let waits = |what: &str, write: &(dyn Fn(&Db) + Sync)| {
        let done = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let start = Instant::now();
                write(&Db::open(&path).unwrap());
                println!("IMPORT {what} in {:?}", start.elapsed());
                done.store(true, std::sync::atomic::Ordering::Relaxed);
            });
            let mut most = Duration::ZERO;
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                let start = Instant::now();
                db.set_setting("perf_wait", &format!("{start:?}")).unwrap();
                most = most.max(start.elapsed());
                std::thread::sleep(Duration::from_millis(1));
            }
            println!("IMPORT {what}: a setting written meanwhile waited up to {most:?}");
        });
    };
    waits("5,000 songs added", &|db| assert_eq!(db.add_songs(&read).unwrap().0, 5000));
    waits("the same again", &|db| assert_eq!(db.add_songs(&read).unwrap().0, 0));
    let bible = ParsedBible { name: "Sixth".into(), ..varied_bible() };
    waits("a Bible added", &|db| _ = db.import_bible(&bible).unwrap());
    waits("a Bible replaced", &|db| _ = db.import_bible(&bible).unwrap());
    waits("a Bible deleted", &|db| db.delete_bible(db.bibles().unwrap()[0].0).unwrap());
}
