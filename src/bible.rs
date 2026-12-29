
use std::borrow::Cow;
use std::path::Path;

use crate::duplicates::fold;
use quick_xml::events::{BytesStart, Event};
use quick_xml::encoding::{DetectedEncoding, detect_encoding};
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::{Reader, XmlVersion};

#[derive(Clone, Debug, PartialEq)]
pub struct Book {
    /// 1..=66 in the standard Protestant order (Zefania `bnumber`), deuterocanon from 67.
    pub number: u32,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Verse {
    pub book: u32,
    pub chapter: u32,
    pub verse: u32,
    /// The last verse the text holds: `verse`, or later when the translation joins verses ("17-18").
    pub last: u32,
    pub text: String,
}

impl Verse {
    pub fn label(&self) -> String {
        numbers(self.verse, self.last)
    }
}

pub fn numbers(first: u32, last: u32) -> String {
    if first == last { first.to_string() } else { format!("{first}–{last}") }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParsedBible {
    pub name: String,
    pub copyright: String,
    pub books: Vec<Book>,
    pub verses: Vec<Verse>,
}

/// The most parts of a reference, and the most chapters it may reach over: a slip of the finger is no reference.
pub const MAX_PARTS: usize = 20;
const MAX_CHAPTERS: u32 = 10;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reference {
    pub book: u32,
    pub chapter: u32,
    /// None = whole chapter.
    pub verse_start: Option<u32>,
    /// None = same as verse_start; Some(u32::MAX) = to the end of the chapter ("3:16-").
    pub verse_end: Option<u32>,
    /// The parts after that one, as [Reference::parts] has them: "3:16,18" and "3:36-4:2", whose first part runs to
    /// its chapter's end. Empty for a whole chapter.
    pub more: Vec<(u32, u32, u32)>,
}

impl Reference {
    /// Its parts in Bible order, each on slides of its own: chapter, first verse and last verse (u32::MAX = the
    /// chapter's end).
    pub fn parts(&self) -> impl Iterator<Item = (u32, u32, u32)> {
        let first = (self.chapter, self.verse_start.unwrap_or(0), self.verse_end.or(self.verse_start).unwrap_or(u32::MAX));
        std::iter::once(first).chain(self.more.iter().copied())
    }

    pub fn part_of(&self, v: &Verse) -> Option<usize> {
        self.parts().position(|(chapter, first, last)| v.chapter == chapter && v.last >= first && v.verse <= last)
    }

    pub fn contains(&self, v: &Verse) -> bool {
        self.part_of(v).is_some()
    }

    pub fn last_chapter(&self) -> u32 {
        self.more.last().map_or(self.chapter, |part| part.0)
    }

    /// Whether its parts are ones a person could have typed: in Bible order, none over another, and not too many.
    /// Ask it of any that comes from a phone or a file.
    pub fn is_sound(&self) -> bool {
        let rises = |((c, _, last), (next, first, end)): ((u32, u32, u32), (u32, u32, u32))| {
            first > 0 && first <= end && (c, last) < (next, first)
        };
        self.more.is_empty()
            || (self.verse_start.is_some_and(|start| start <= self.verse_end.unwrap_or(start))
                && self.more.len() < MAX_PARTS
                && self.parts().zip(self.parts().skip(1)).all(rises)
                && self.last_chapter() - self.chapter < MAX_CHAPTERS)
    }

    /// The chapter and first verse of the part that `verses` (its chapters, as a Bible has them) don't hold. A range
    /// that runs past the chapter's end is cut there; one that starts past it loads nothing, so no verse 1 stands in
    /// for a verse that isn't there. Nor does the next verse stand in for one this Bible leaves out.
    pub fn missing(&self, verses: &[Verse]) -> Option<(u32, u32)> {
        let found = |&(chapter, first, last): &(u32, u32, u32)| {
            let last = if self.more.is_empty() && self.verse_end.is_some() { u32::MAX } else { last };
            verses.iter().any(|v| v.chapter == chapter && v.last >= first && v.verse <= last)
        };
        self.parts().find(|part| !found(part)).map(|(chapter, first, _)| (chapter, first))
    }
}

pub const STANDARD_BOOKS: [&str; 66] = [
    "Genesis", "Exodus", "Leviticus", "Numbers", "Deuteronomy", "Joshua", "Judges", "Ruth",
    "1 Samuel", "2 Samuel", "1 Kings", "2 Kings", "1 Chronicles", "2 Chronicles", "Ezra",
    "Nehemiah", "Esther", "Job", "Psalms", "Proverbs", "Ecclesiastes", "Song of Solomon",
    "Isaiah", "Jeremiah", "Lamentations", "Ezekiel", "Daniel", "Hosea", "Joel", "Amos",
    "Obadiah", "Jonah", "Micah", "Nahum", "Habakkuk", "Zephaniah", "Haggai", "Zechariah",
    "Malachi", "Matthew", "Mark", "Luke", "John", "Acts", "Romans", "1 Corinthians",
    "2 Corinthians", "Galatians", "Ephesians", "Philippians", "Colossians", "1 Thessalonians",
    "2 Thessalonians", "1 Timothy", "2 Timothy", "Titus", "Philemon", "Hebrews", "James",
    "1 Peter", "2 Peter", "1 John", "2 John", "3 John", "Jude", "Revelation",
];

/// Short names for the book picker grid, in canonical order. Each one parses back to its book.
pub const BOOK_ABBREVIATIONS: [&str; 66] = [
    "Gen", "Exod", "Lev", "Num", "Deut", "Josh", "Judg", "Ruth", "1 Sam", "2 Sam", "1 Kgs",
    "2 Kgs", "1 Chr", "2 Chr", "Ezra", "Neh", "Esth", "Job", "Ps", "Prov", "Eccl", "Song",
    "Isa", "Jer", "Lam", "Ezek", "Dan", "Hos", "Joel", "Amos", "Obad", "Jonah", "Mic", "Nah",
    "Hab", "Zeph", "Hag", "Zech", "Mal", "Matt", "Mark", "Luke", "John", "Acts", "Rom", "1 Cor",
    "2 Cor", "Gal", "Eph", "Phil", "Col", "1 Th", "2 Th", "1 Tim", "2 Tim", "Titus", "Phlm",
    "Heb", "Jas", "1 Pet", "2 Pet", "1 Jn", "2 Jn", "3 Jn", "Jude", "Rev",
];

pub fn reference_label(book: &str, r: &Reference) -> String {
    if r.verse_start.is_none() {
        return format!("{book} {}", r.chapter);
    }
    // First and last verse of each part, a range over chapters as the one it was typed as.
    let mut spans: Vec<[(u32, u32); 2]> = vec![];
    for (chapter, first, last) in r.parts() {
        match spans.last_mut() {
            Some([_, end]) if first == 1 && *end == (chapter - 1, u32::MAX) => *end = (chapter, last),
            _ => spans.push([(chapter, first), (chapter, last)]),
        }
    }
    let (mut verses, mut at) = (String::new(), r.chapter);
    for (i, [(chapter, first), (to, last)]) in spans.iter().enumerate() {
        verses += &match i {
            0 => first.to_string(),
            _ if *chapter == at => format!(", {first}"),
            _ => format!("; {chapter}:{first}"),
        };
        let to_end = *last == u32::MAX;
        verses += &match (to == chapter, to_end) {
            (true, false) if first == last => String::new(),
            (true, false) => format!("–{last}"),
            (true, true) if i + 1 == spans.len() => String::new(),
            (true, true) => "–".into(),
            (false, false) => format!("–{to}:{last}"),
            (false, true) => format!("–{to}"),
        };
        at = *to;
    }
    match spans.last() {
        Some([_, (_, u32::MAX)]) => {
            t!("%{book} %{chapter}:%{verse} to the end", book = book, chapter = r.chapter, verse = verses).into()
        }
        _ => format!("{book} {}:{verses}", r.chapter),
    }
}

/// The book the user is most likely typing, for inline completion: "1 the" -> 1 Thessalonians.
/// Always the book `parse_reference` would pick for the same input.
pub fn suggest_book<'a>(input: &str, books: &'a [Book]) -> Option<&'a Book> {
    let (number, _) = resolve_book(input, books)?;
    books.iter().find(|b| b.number == number)
}

/// Splits text longer than `max_chars` into balanced parts at sentence or clause boundaries.
/// Parts are near equal in length, so one may run up to ~25% over `max_chars`; a word is never
/// broken, so text without spaces stays whole. `max_chars == 0` returns the text unchanged.
pub fn split_text(text: &str, max_chars: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    if n <= max_chars || max_chars == 0 {
        return vec![text.to_string()];
    }
    let k = n.div_ceil(max_chars);
    let window = n / k / 4;
    // A cut at p splits before the space chars[p]; rank it by the char just before.
    let rank = |p: usize| match chars[p - 1] {
        '.' | ';' | ':' | '?' | '!' => 0,
        ',' => 1,
        _ => 2,
    };
    let mut cuts = vec![0];
    for i in 1..k {
        let target = n * i / k;
        let prev = cuts[cuts.len() - 1];
        let best = (prev + 1..n).filter(|&p| chars[p].is_whitespace()).min_by_key(|&p| {
            let d = p.abs_diff(target);
            (if d <= window { rank(p) } else { 3 }, d)
        });
        cuts.extend(best);
    }
    cuts.push(n);
    cuts.windows(2)
        .map(|w| chars[w[0]..w[1]].iter().collect::<String>().trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Common abbreviations that are not prefixes of the book name (or would hit the wrong book).
pub(crate) const ALIASES: &[(&str, u32)] = &[
    ("jdg", 7), ("ps", 19), ("psa", 19), ("psalm", 19), ("sos", 22), ("song", 22),
    ("songofsongs", 22), ("ezk", 26), ("mt", 40), ("mk", 41), ("mrk", 41), ("lk", 42),
    ("1kgs", 11), ("2kgs", 12), ("jn", 43), ("jhn", 43), ("phil", 50), ("php", 50), ("phm", 57), ("phlm", 57), ("jas", 59),
    ("1jn", 62), ("2jn", 63), ("3jn", 64), ("jud", 65), ("rev", 66),
];

/// The Korean Bible Society's short names of books 1..=66 (bskorea.or.kr, 성경약어표).
const KOREAN_BOOKS: [&str; 66] = [
    "창", "출", "레", "민", "신", "수", "삿", "룻", "삼상", "삼하", "왕상", "왕하", "대상", "대하", "스", "느", "에", "욥",
    "시", "잠", "전", "아", "사", "렘", "애", "겔", "단", "호", "욜", "암", "옵", "욘", "미", "나", "합", "습", "학", "슥",
    "말", "마", "막", "눅", "요", "행", "롬", "고전", "고후", "갈", "엡", "빌", "골", "살전", "살후", "딤전", "딤후", "딛",
    "몬", "히", "약", "벧전", "벧후", "요일", "요이", "요삼", "유", "계",
];

/// Short names that count only where a reference is typed. Not in `ALIASES`, which are looked for in any text: "3시 30분"
/// is half past three, "약 5분" about five minutes, "I am 3" no Amos.
const TYPED_ALIASES: &[(&str, u32)] = &[
    // The same table's names for the Common Translation, those that don't begin its book names, and both spellings of
    // the letters of John.
    ("판관", 7), ("1사무", 9), ("2사무", 10), ("1열왕", 11), ("2열왕", 12), ("1역대", 13), ("2역대", 14), ("1고린", 46),
    ("2고린", 47), ("1데살", 52), ("2데살", 53), ("1디모", 54), ("2디모", 55), ("1베드", 60), ("2베드", 61), ("1요한", 62),
    ("2요한", 63), ("3요한", 64), ("묵시", 66), ("요한1서", 62), ("요한2서", 63), ("요한3서", 64), ("요한일서", 62),
    ("요한이서", 63), ("요한삼서", 64),
    // Indonesian Amos, which Amsal (Proverbs) comes before, and Filipino "Mga Taga-Filipos" beside Filemon.
    ("am", 30), ("fil", 50),
];

/// Accepts UTF-8 (with or without BOM), UTF-16 with a BOM and any encoding named in the XML declaration.
pub(crate) fn decode(bytes: &[u8]) -> Cow<'_, str> {
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return String::from_utf8_lossy(rest);
    }
    if let Some(d @ (DetectedEncoding::Utf16LeBom | DetectedEncoding::Utf16BeBom)) = detect_encoding(bytes) {
        return d.encoding().decode_with_bom_removal(bytes).0;
    }
    if let Ok(Event::Decl(decl)) = Reader::from_reader(bytes).read_event_into(&mut Vec::new())
        && let Some(encoding) = decl.encoder()
    {
        return encoding.decode_without_bom_handling(bytes).0;
    }
    String::from_utf8_lossy(bytes)
}

fn value<'a>(e: &'a BytesStart, key: &str) -> Option<Cow<'a, str>> {
    let a = e.attributes().flatten().find(|a| a.key.local_name().as_ref().eq_ignore_ascii_case(key))?;
    a.normalized_value(XmlVersion::Implicit1_0).ok()
}

fn attr(e: &BytesStart, key: &str) -> Option<String> {
    Some(value(e, key)?.trim().to_string())
}

fn num(e: &BytesStart, key: &str) -> Option<u32> {
    value(e, key)?.trim().parse().ok()
}

/// `name` in lower case in `buf`, for matching element names once per element without a new string. Empty when
/// longer than `buf`: no name read here is.
fn lower<'a>(name: &str, buf: &'a mut [u8; 16]) -> &'a str {
    let Some(buf) = buf.get_mut(..name.len()) else { return "" };
    buf.copy_from_slice(name.as_bytes());
    buf.make_ascii_lowercase();
    std::str::from_utf8(buf).unwrap_or("")
}

/// OSIS book ids for books 1..=66 (same order as `STANDARD_BOOKS`).
const OSIS_BOOKS: [&str; 66] = [
    "Gen", "Exod", "Lev", "Num", "Deut", "Josh", "Judg", "Ruth", "1Sam", "2Sam", "1Kgs", "2Kgs", "1Chr", "2Chr",
    "Ezra", "Neh", "Esth", "Job", "Ps", "Prov", "Eccl", "Song", "Isa", "Jer", "Lam", "Ezek", "Dan", "Hos", "Joel",
    "Amos", "Obad", "Jonah", "Mic", "Nah", "Hab", "Zeph", "Hag", "Zech", "Mal", "Matt", "Mark", "Luke", "John",
    "Acts", "Rom", "1Cor", "2Cor", "Gal", "Eph", "Phil", "Col", "1Thess", "2Thess", "1Tim", "2Tim", "Titus", "Phlm",
    "Heb", "Jas", "1Pet", "2Pet", "1John", "2John", "3John", "Jude", "Rev",
];

/// Deuterocanonical books as (OSIS id, English name), numbered from 67 the way Zefania files number them.
const DEUTEROCANON: [(&str, &str); 15] = [
    ("Jdt", "Judith"), ("Wis", "Wisdom"), ("Tob", "Tobit"), ("Sir", "Sirach"), ("Bar", "Baruch"),
    ("1Macc", "1 Maccabees"), ("2Macc", "2 Maccabees"), ("AddDan", "Additions to Daniel"),
    ("AddEsth", "Additions to Esther"), ("PrMan", "Prayer of Manasseh"), ("3Macc", "3 Maccabees"),
    ("4Macc", "4 Maccabees"), ("EpJer", "Letter of Jeremiah"), ("1Esd", "1 Esdras"), ("2Esd", "2 Esdras"),
];

/// USFM book codes, which USFX files use, for the books numbered from 1: `STANDARD_BOOKS`, then `DEUTEROCANON`
/// (Daniel and Esther from the Greek are whole books here, and take the numbers of the additions to them).
const USFM_BOOKS: [&str; 81] = [
    "GEN", "EXO", "LEV", "NUM", "DEU", "JOS", "JDG", "RUT", "1SA", "2SA", "1KI", "2KI", "1CH", "2CH", "EZR", "NEH", "EST",
    "JOB", "PSA", "PRO", "ECC", "SNG", "ISA", "JER", "LAM", "EZK", "DAN", "HOS", "JOL", "AMO", "OBA", "JON", "MIC", "NAM",
    "HAB", "ZEP", "HAG", "ZEC", "MAL", "MAT", "MRK", "LUK", "JHN", "ACT", "ROM", "1CO", "2CO", "GAL", "EPH", "PHP", "COL",
    "1TH", "2TH", "1TI", "2TI", "TIT", "PHM", "HEB", "JAS", "1PE", "2PE", "1JN", "2JN", "3JN", "JUD", "REV", "JDT", "WIS",
    "TOB", "SIR", "BAR", "1MA", "2MA", "DAG", "ESG", "MAN", "3MA", "4MA", "LJE", "1ES", "2ES",
];

/// Books with an id this app doesn't know are numbered from here, in order of appearance.
const UNKNOWN_BOOKS: u32 = 100;

fn default_name(number: u32) -> String {
    let i = number as usize;
    let name = i.checked_sub(1).and_then(|i| STANDARD_BOOKS.get(i).copied());
    match name.or_else(|| i.checked_sub(67).and_then(|i| DEUTEROCANON.get(i)).map(|d| d.1)) {
        Some(n) => n.to_string(),
        None => format!("Book {number}"),
    }
}

fn book_by_name(name: &str) -> Option<u32> {
    let name = key(name);
    let names = STANDARD_BOOKS.iter().copied().zip(1..).chain(DEUTEROCANON.iter().map(|d| d.1).zip(67..));
    let mut names = names.map(|(s, n)| (key(s), n));
    names.find(|(s, _)| *s == name).map(|(_, n)| n).or_else(|| ALIASES.iter().find(|(a, _)| *a == name).map(|(_, n)| *n))
}

fn osis_book(id: &str, unknown: &mut Vec<String>) -> u32 {
    book_by_id(OSIS_BOOKS.iter().copied().chain(DEUTEROCANON.iter().map(|d| d.0)), id, unknown)
}

fn book_by_id<'a>(mut known: impl Iterator<Item = &'a str>, id: &str, unknown: &mut Vec<String>) -> u32 {
    if let Some(i) = known.position(|b| b.eq_ignore_ascii_case(id)) {
        return i as u32 + 1;
    }
    let i = unknown.iter().position(|u| u == id).unwrap_or_else(|| {
        unknown.push(id.to_string());
        unknown.len() - 1
    });
    UNKNOWN_BOOKS + i as u32
}

/// "Gen.1.1", "KJV:Gen.1.1 Gen.1.2" (first one wins) or "Gen.1.1.seID.00001" -> (book, chapter, verse).
fn osis_ref(id: &str, unknown: &mut Vec<String>) -> Option<(u32, u32, u32)> {
    let id = id.split_whitespace().next()?;
    let mut parts = id.split_once(':').map_or(id, |(_, r)| r).split('.');
    let (book, chapter, verse) = (parts.next()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    Some((osis_book(book, unknown), chapter, verse))
}

fn add_book(books: &mut Vec<Book>, number: u32, name: impl FnOnce() -> String) {
    // The last book first: a verse is nearly always in the book before it.
    if books.last().is_none_or(|b| b.number != number) && !books.iter().any(|b| b.number == number) {
        books.push(Book { number, name: name() });
    }
}

fn collapse(raw: &str) -> String {
    let mut text = String::with_capacity(raw.len());
    for word in raw.split_whitespace() {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(word);
    }
    text
}

fn finish_verse(verse: Option<Verse>, name: &str, books: &mut Vec<Book>, verses: &mut Vec<Verse>) {
    let Some(mut verse) = verse else { return };
    verse.text = collapse(&verse.text);
    if !verse.text.is_empty() {
        add_book(books, verse.book, || Some(collapse(name)).filter(|n| !n.is_empty()).unwrap_or_else(|| default_name(verse.book)));
        verses.push(verse);
    }
}

/// A USFX verse id's first and last numbers: "17", "17-18", "17a" (17), "17,18".
fn verse_numbers(id: &str) -> Option<(u32, u32)> {
    let mut numbers = id.split(|c: char| !c.is_ascii_digit()).filter(|n| !n.is_empty()).map(|n| n.parse().ok());
    let first = numbers.next()??;
    Some((first, numbers.next_back().flatten().unwrap_or(first).max(first)))
}

/// USFX elements with no Bible text in them: notes, cross-references, headings, other editions' numbers, pictures.
const USFX_SKIPPED: [&str; 18] =
    ["f", "fm", "x", "fe", "ef", "ex", "s", "ca", "cp", "cl", "cd", "va", "vp", "fig", "rem", "rq", "esb", "generated"];

/// USFM styles of paragraphs with no Bible text: titles, headings, the references under them, speakers, the
/// letters of an acrostic psalm, the translators' remarks. Numbers ("ms1") are left out.
const USFX_HEADINGS: [&str; 11] = ["mt", "mte", "ms", "mr", "r", "sr", "s", "sp", "qa", "rem", "iex"];

/// USFM styles of paragraphs with Bible text that eBible.org's files put after the end mark of the verse they belong
/// to: quoted poetry, centred lines ("Amen and Amen."), refrains, a list's first and last lines, openings of letters.
const USFX_LAST_LINES: [&str; 6] = ["qm", "qc", "pmr", "lh", "lf", "po"];

fn not_a_bible() -> anyhow::Error {
    crate::diag::user_error(t!(
        "Worship Badi couldn't read this Bible file. Try a zip from eBible.org (USFX), or a Zefania, OSIS, Beblia or OpenSong XML file."
    ))
}

/// Most a Bible file may hold, zipped or not: the largest on eBible.org is under 40 MB.
const MAX_BIBLE: u64 = 256 << 20;
/// Most entries in a Bible zip, and most it may declare to unpack to. Only two files in it are read.
const MAX_ENTRIES: usize = 10_000;
const MAX_UNPACKED: u64 = 1 << 30;
/// Most read of the file with a Bible's details: eBible.org's are under 30 KB.
const MAX_DETAILS: u64 = 1 << 20;
/// Most kept of a Bible's rights line, in characters.
const MAX_RIGHTS: usize = 1500;
/// Most books a Bible may have: the standard ones, the deuterocanon and what a file adds come to about 100.
const MAX_BOOKS: usize = 300;

/// The name eBible.org gives the Bible in a USFX zip ("tglulb_usfx.xml").
const USFX: &str = "_usfx.xml";

type BibleZip = zip::ZipArchive<std::io::BufReader<std::fs::File>>;

/// Whether `path` is a Bible in a zip, or a folder one was unpacked to (Safari unpacks a download by itself).
pub fn is_usfx(path: &Path) -> bool {
    if path.is_dir() {
        return usfx_in(path).is_some();
    }
    open_zip(path).is_some_and(|zip| zip.file_names().flatten().any(|n| is_usfx_name(&n)))
}

/// Whether a file's first bytes are a Bible's: the roots `read_bible` tells apart (Zefania, OSIS, Beblia, OpenSong, USFX).
pub fn has_root(head: &[u8]) -> bool {
    let text = String::from_utf8_lossy(head).to_lowercase();
    ["<xmlbible", "<osis", "<bible", "<usfx"].iter().any(|root| text.contains(root))
}

/// The start of a file; of a gzip file, the start of what is in it.
pub fn read_head(path: &Path) -> Vec<u8> {
    use std::io::Read as _;
    let mut head = Vec::new();
    if path.is_file()
        && let Ok(file) = std::fs::File::open(path)
    {
        _ = file.take(4096).read_to_end(&mut head);
    }
    if head.starts_with(&[0x1f, 0x8b]) {
        let packed = std::mem::take(&mut head);
        // Cut short, it ends in an error after what could be read.
        _ = flate2::read::GzDecoder::new(&packed[..]).take(4096).read_to_end(&mut head);
    }
    head
}

fn usfx_in(dir: &Path) -> Option<std::path::PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().find(|e| is_usfx_name(&e.file_name().to_string_lossy())).map(|e| e.path())
}

/// Whether a file in a folder or zip is the Bible by its name, and not what macOS keeps beside it on other disks
/// (`._x_usfx.xml`) and in the `__MACOSX/` folder of its zips.
fn is_usfx_name(name: &str) -> bool {
    name.ends_with(USFX) && !name.starts_with("__MACOSX/") && !name.rsplit('/').next().is_some_and(|n| n.starts_with("._"))
}

fn open_zip(path: &Path) -> Option<BibleZip> {
    use std::io::{Read as _, Seek as _};
    let (mut file, mut head) = (std::fs::File::open(path).ok()?, [0; 4]);
    file.read_exact(&mut head).ok()?;
    if &head != b"PK\x03\x04" {
        return None;
    }
    file.rewind().ok()?;
    zip::ZipArchive::new(std::io::BufReader::new(file)).ok()
}

/// All of `from`, refused past `max`, whatever size a zip's header says.
fn read_capped(from: impl std::io::Read, max: u64) -> anyhow::Result<Vec<u8>> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    from.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(crate::diag::user_error(t!("This file is too big to be a Bible.")));
    }
    Ok(bytes)
}

/// A Bible file's text, unpacked when it is gzip.
fn unzipped(bytes: Vec<u8>) -> anyhow::Result<Vec<u8>> {
    if bytes.starts_with(&[0x1f, 0x8b]) { read_capped(flate2::read::GzDecoder::new(&bytes[..]), MAX_BIBLE) } else { Ok(bytes) }
}

/// The one entry point for importing a Bible file.
pub fn read_bible(path: &Path) -> anyhow::Result<ParsedBible> {
    let stem = |path: &Path| {
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        stem.trim_end_matches(".xml").trim_end_matches("_usfx").to_string()
    };
    let Some(mut zip) = open_zip(path) else {
        let path = &usfx_in(path).unwrap_or_else(|| path.to_path_buf());
        let mut bible = parse_bible(&unzipped(read_capped(std::fs::File::open(path)?, MAX_BIBLE)?)?, &stem(path))?;
        // eBible.org's details of the Bible come in a file beside it.
        if let Some(id) = path.to_string_lossy().strip_suffix(USFX)
            && let Ok(file) = std::fs::File::open(format!("{id}metadata.xml"))
        {
            add_details(&mut bible, &read_details(file)?);
        }
        return Ok(bible);
    };
    // The checks every zip gets, though nothing is written: names, links, entry count, declared size.
    crate::backup::checked(&mut zip, MAX_UNPACKED, MAX_ENTRIES)?;
    let name = zip.file_names().flatten().find(|n| is_usfx_name(n)).map(|n| n.into_owned()).ok_or_else(not_a_bible)?;
    let mut bible = parse_bible(&read_capped(zip.by_name(&name)?, MAX_BIBLE)?, &stem(path))?;
    let details = format!("{}metadata.xml", name.trim_end_matches(USFX));
    if let Ok(entry) = zip.by_name(&details) {
        add_details(&mut bible, &read_details(entry)?);
    }
    Ok(bible)
}

/// The start of a metadata file, as much as is read of one: its size is no reason to refuse the Bible.
fn read_details(from: impl std::io::Read) -> anyhow::Result<String> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    from.take(MAX_DETAILS).read_to_end(&mut bytes)?;
    Ok(decode(&bytes).into_owned())
}

/// The English name, because many local ones only say "Holy Bible" and a Bible replaces the one with its name; the
/// local one when that is the shorter and the English one is too long for a caption. Never cut short: two editions cut to one name would replace
/// each other.
fn add_details(bible: &mut ParsedBible, xml: &str) {
    let mut reader = Reader::from_str(xml);
    let (mut path, mut name, mut local, mut statement) = (Vec::<String>::new(), String::new(), String::new(), String::new());
    // A broken file gives what comes before the break: the details are not worth refusing a Bible for.
    while let Ok(event) = reader.read_event() {
        let text: Cow<str> = match event {
            Event::Start(e) => {
                path.push(e.local_name().as_ref().to_owned());
                continue;
            }
            Event::End(_) => {
                path.pop();
                continue;
            }
            Event::Text(t) => t.into_inner(),
            Event::GeneralRef(r) => match r.resolve_char_ref() {
                Ok(Some(c)) => c.to_string().into(),
                _ => resolve_predefined_entity(&r).unwrap_or(" ").into(),
            },
            Event::Eof => break,
            _ => continue,
        };
        // The first levels only: a file may nest its tags as deep as it likes.
        let at = |level: usize| path.get(level).map_or("", String::as_str);
        match (at(1), at(2)) {
            ("identification", "name") if path.len() == 3 => name.push_str(&text),
            ("identification", "nameLocal") if path.len() == 3 => local.push_str(&text),
            ("copyright", "statement") => statement.push_str(&text),
            _ => {}
        }
    }
    let (name, local) = (collapse(&name), collapse(&local));
    let name = if name.len() > 40 && !local.is_empty() && local.len() < name.len() { local } else { name };
    if !name.is_empty() {
        bible.name = name;
    }
    let line = statement.lines().map(collapse).find(|l| !l.is_empty()).unwrap_or_default();
    let licence = xml.split_once("creativecommons.org/licenses/").map(|(_, rest)| {
        let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || "-./".contains(c))).unwrap_or(rest.len());
        let parts: Vec<&str> = rest[..end].split('/').filter(|p| p.len() > 1).take(3).collect();
        format!("CC {}", parts.join(" ").to_uppercase())
    });
    // Beside a public domain text the link is about something else in the file.
    let licence = licence.filter(|l| l.len() > 3 && !line.to_lowercase().contains("public domain"));
    let lines = [Some(line).filter(|l| !l.is_empty()), licence];
    bible.copyright = lines.into_iter().flatten().collect::<Vec<_>>().join(", ").chars().take(200).collect();
}

pub fn parse_bible(bytes: &[u8], fallback_name: &str) -> anyhow::Result<ParsedBible> {
    let text = decode(bytes);
    let mut reader = Reader::from_str(&text);
    // Some files close tags in a different case than they open them.
    reader.config_mut().check_end_names = false;

    let (mut seen_root, mut name, mut title) = (false, None, String::new());
    let (mut books, mut verses) = (Vec::<Book>::new(), Vec::<Verse>::new());
    let (mut book, mut chapter, mut unknown) = (0, 0, Vec::new());
    let mut verse: Option<Verse> = None;
    // USFX names a book (`h`) before it is known to hold verses: prefaces and glossaries hold none.
    let (mut usfx, mut book_name, mut in_name) = (false, String::new(), false);
    let (mut in_title, mut skip_depth) = (false, 0u32);
    let (mut rights, mut in_rights) = (String::new(), false);
    // In a USFX heading paragraph, whose text is skipped up to a verse in it ("BETH. <v id="2"/>En toi…").
    let mut in_heading = false;
    // The last verse's numbers in this chapter, and whether a paragraph after its end mark goes on with it.
    let (mut last_verse, mut goes_on) = (None, false);
    let mut tag_buf = [0u8; 16];

    loop {
        let event = reader
            .read_event()
            .map_err(|e| {
                log::error!("can't read a Bible: invalid XML at byte {}: {e}", reader.error_position());
                crate::diag::user_error(t!("This Bible file is damaged."))
            })?;
        let text: Cow<str> = match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let open = matches!(event, Event::Start(_));
                let tag = lower(e.local_name().as_ref(), &mut tag_buf);
                if !seen_root && !matches!(tag, "xmlbible" | "osis" | "bible" | "usfx") {
                    return Err(not_a_bible());
                }
                seen_root = true;
                // Books are looked up in lists: a file of nothing but books would take minutes.
                if books.len().max(unknown.len()) > MAX_BOOKS {
                    return Err(crate::diag::user_error(t!("This file doesn't look like a valid Bible.")));
                }
                let number = |keys: &[&str]| keys.iter().find_map(|k| num(e, k));
                if usfx {
                    let styled = |styles: &[&str]| {
                        let style = value(e, "sfm").or_else(|| value(e, "style")).unwrap_or_default();
                        styles.contains(&style.trim_end_matches(|c: char| c.is_ascii_digit()))
                    };
                    let new = |(verse, last)| Verse { book, chapter, verse, last, text: String::new() };
                    match tag {
                        // Whatever is inside a skipped element goes with it, the verse numbers in a note too.
                        _ if skip_depth > 0 => skip_depth += u32::from(open),
                        "p" | "q" if styled(&USFX_HEADINGS) => in_heading = open,
                        // Psalm 119's letters are centred lines too.
                        "p" | "q" if open && verse.is_none() && (book, chapter) != (19, 119) && styled(&USFX_LAST_LINES) => {
                            verse = last_verse.map(new);
                            goes_on = true;
                        }
                        _ if USFX_SKIPPED.contains(&tag) => skip_depth += u32::from(open),
                        // Some files leave verse ends out, so a new book, chapter or verse ends a verse too.
                        "book" => {
                            in_heading = false;
                            finish_verse(verse.take(), &book_name, &mut books, &mut verses);
                            let id = attr(e, "id").unwrap_or_default();
                            book = book_by_id(USFM_BOOKS.into_iter(), &id, &mut unknown);
                            (chapter, last_verse) = (0, None);
                            book_name = if book >= UNKNOWN_BOOKS { id } else { String::new() };
                        }
                        "h" if open => {
                            in_name = true;
                            book_name.clear();
                        }
                        "c" => {
                            in_heading = false;
                            finish_verse(verse.take(), &book_name, &mut books, &mut verses);
                            (chapter, last_verse) = (num(e, "id").unwrap_or(chapter + 1), None);
                        }
                        "v" => {
                            in_heading = false;
                            finish_verse(verse.take(), &book_name, &mut books, &mut verses);
                            last_verse = value(e, "id").and_then(|id| verse_numbers(&id));
                            verse = last_verse.map(new);
                            goes_on = false;
                        }
                        "ve" => finish_verse(verse.take(), &book_name, &mut books, &mut verses),
                        "p" | "q" | "b" | "d" | "tr" | "th" | "tc" => {
                            if let Some(verse) = &mut verse {
                                verse.text.push(' ');
                            }
                        }
                        _ => {}
                    }
                    continue;
                }
                match tag {
                    "usfx" => usfx = true,
                    "xmlbible" => name = attr(e, "biblename").filter(|n| !n.is_empty()),
                    "bible" => name = attr(e, "translation").or_else(|| attr(e, "name")).filter(|n| !n.is_empty()),
                    "title" if open && book == 0 && skip_depth == 0 && title.is_empty() => in_title = true,
                    "rights" if open && book == 0 && rights.is_empty() => in_rights = true,
                    "title" if open => {
                        // OSIS: <title short="Genesis"> at the top of a book names it.
                        if let (Some(short), Some(b)) = (attr(e, "short"), books.last_mut())
                            && b.number == book
                            && verses.last().is_none_or(|v| v.book != book)
                        {
                            b.name = short;
                        }
                        skip_depth += 1;
                    }
                    "biblebook" | "book" | "b" => {
                        let label = attr(e, "bname")
                            .or_else(|| attr(e, "name"))
                            .or_else(|| attr(e, "n").filter(|n| n.parse::<u32>().is_err()))
                            .filter(|n| !n.is_empty());
                        book = number(&["bnumber", "number", "n"])
                            .or_else(|| label.as_deref().and_then(book_by_name))
                            .unwrap_or(book + 1);
                        chapter = 0;
                        add_book(&mut books, book, || label.unwrap_or_else(|| default_name(book)));
                    }
                    "div" if value(e, "type").is_some_and(|t| t.trim() == "book") => {
                        if let Some(id) = attr(e, "osisid") {
                            book = osis_book(&id, &mut unknown);
                            chapter = 0;
                            add_book(&mut books, book, || if book >= UNKNOWN_BOOKS { id } else { default_name(book) });
                        }
                    }
                    "chapter" | "c" => chapter = number(&["cnumber", "number", "n"]).unwrap_or(chapter + 1),
                    // OSIS milestones: <verse sID="Gen.1.1"/>text<verse eID="Gen.1.1"/>.
                    "vers" | "verse" | "v" if value(e, "eid").is_some() => finish_verse(verse.take(), "", &mut books, &mut verses),
                    "vers" | "verse" | "v" if open || value(e, "sid").is_some() => {
                        finish_verse(verse.take(), "", &mut books, &mut verses);
                        let osis = value(e, "osisid").or_else(|| value(e, "sid")).and_then(|id| osis_ref(&id, &mut unknown));
                        let place = osis.or_else(|| Some((book, chapter, number(&["vnumber", "number", "n"])?)));
                        // Zefania's `e` is the last verse of a joined text.
                        let last = num(e, "e").unwrap_or(0);
                        verse = place.map(|(book, chapter, verse)| Verse { book, chapter, verse, last: last.max(verse), text: String::new() });
                    }
                    "note" if open => skip_depth += 1,
                    "br" | "lb" | "l" | "p" => {
                        if let Some(verse) = &mut verse {
                            verse.text.push(' ');
                        }
                    }
                    _ => {}
                }
                continue;
            }
            Event::End(e) if usfx => {
                if skip_depth > 0 {
                    skip_depth -= 1;
                } else if matches!(lower(e.local_name().as_ref(), &mut tag_buf), "p" | "q") {
                    in_heading = false;
                    if std::mem::take(&mut goes_on) {
                        finish_verse(verse.take(), &book_name, &mut books, &mut verses);
                    }
                }
                in_name = false;
                continue;
            }
            Event::End(e) => {
                match lower(e.local_name().as_ref(), &mut tag_buf) {
                    "vers" | "verse" | "v" => finish_verse(verse.take(), "", &mut books, &mut verses),
                    "note" => skip_depth = skip_depth.saturating_sub(1),
                    "title" if in_title => in_title = false,
                    "rights" => in_rights = false,
                    "title" => skip_depth = skip_depth.saturating_sub(1),
                    _ => {}
                }
                continue;
            }
            Event::Text(t) => t.into_inner(),
            Event::CData(t) => t.into_inner(),
            Event::GeneralRef(r) => match r.resolve_char_ref() {
                Ok(Some(c)) => c.to_string().into(),
                // Unknown (HTML-style) entities become a space so words don't fuse.
                _ => resolve_predefined_entity(&r).unwrap_or(" ").into(),
            },
            Event::Eof => break,
            _ => continue,
        };
        if skip_depth > 0 || in_heading {
        } else if let Some(verse) = &mut verse {
            // Old editions on eBible.org mark paragraphs with it.
            verse.text.push_str(if usfx { text.trim_matches('¶') } else { &text });
        } else if in_name {
            book_name.push_str(&text);
        } else if in_title {
            title.push_str(&text);
        } else if in_rights {
            rights.push_str(&text);
        }
    }
    finish_verse(verse.take(), &book_name, &mut books, &mut verses);
    if usfx {
        // A verse in parts ("6a", "6b", lines after its end mark) is one verse. Only parts in a row: any other number given twice is a mistake
        // `Db::import_bible` refuses.
        verses.dedup_by(|part, verse| {
            let same = (part.book, part.chapter, part.verse) == (verse.book, verse.chapter, verse.verse);
            if same {
                verse.text.push(' ');
                verse.text.push_str(&part.text);
                verse.last = verse.last.max(part.last);
            }
            same
        });
    } else {
        // An `e` that runs over the verses after it is a mistake: they keep their own numbers.
        for i in 1..verses.len() {
            let next = (verses[i].book, verses[i].chapter, verses[i].verse);
            let verse = &mut verses[i - 1];
            if (verse.book, verse.chapter) == (next.0, next.1) && verse.verse < next.2 {
                verse.last = verse.last.min(next.2 - 1);
            }
        }
    }

    if verses.is_empty() {
        return Err(not_a_bible());
    }
    let title = collapse(&title);
    let fallback = Some(fallback_name.trim()).filter(|n| !n.is_empty()).unwrap_or("Bible");
    let name = name.or((!title.is_empty()).then_some(title)).unwrap_or_else(|| fallback.into());
    let copyright = collapse(&rights).chars().take(MAX_RIGHTS).collect();
    Ok(ParsedBible { name, copyright, books, verses })
}

fn key(s: &str) -> String {
    key_chars(s).collect()
}

/// `fold_name` of the name in lower case without spaces and dots, a letter at a time: every name is compared with each
/// reference typed, and nearly all differ in the first.
fn key_chars(s: &str) -> impl Iterator<Item = char> + '_ {
    let lower = || s.chars().filter(|c| !c.is_whitespace() && *c != '.').flat_map(char::to_lowercase);
    let job = lower().eq(JOB.chars());
    lower().map(move |c| if job { c } else { fold(c) })
}

const JOB: &str = "jó";

/// A lower-case book name without its accents, but for "jó": in Portuguese that is Job, and "Jo" is short for João.
pub(crate) fn fold_name(name: String) -> String {
    if name == JOB { name } else { name.chars().map(fold).collect() }
}

fn resolve_book<'a>(input: &'a str, books: &[Book]) -> Option<(u32, &'a str)> {
    let input = input.trim();
    let split = input.char_indices().rfind(|(_, c)| c.is_alphabetic()).map(|(i, c)| i + c.len_utf8())?;
    let (book, rest) = (key(&input[..split]), &input[split..]);
    let has = |number: u32| books.iter().any(|b| b.number == number);
    if book == "요"
        && let Some((number, rest)) = korean_letter_of_john(rest).filter(|(number, _)| has(*number))
    {
        return Some((number, rest));
    }

    let own = || books.iter().map(|b| (b.number, b.name.as_str()));
    let english = || STANDARD_BOOKS.iter().copied().zip(1..).filter(|(_, n)| has(*n)).map(|(s, n)| (n, s));
    let names = || own().chain(english());
    let aliases = || {
        let korean = KOREAN_BOOKS.iter().copied().zip(1..);
        ALIASES.iter().chain(TYPED_ALIASES).copied().chain(korean).filter(|(_, n)| has(*n))
    };
    // "Jó" may begin a longer name too (Czech "Jób").
    let start = book.replace('ó', "o");
    let begins = |(n, name): (u32, &str)| {
        let mut name = key_chars(name);
        start.chars().all(|c| name.next() == Some(c)).then_some(n)
    };
    let number = names()
        .find(|(_, name)| key_chars(name).eq(book.chars()))
        .map(|(n, _)| n)
        .or_else(|| aliases().find(|(a, _)| *a == book).map(|(_, n)| n))
        .or_else(|| names().find(|(_, name)| book == "jo" && key(name) == "joao").map(|(n, _)| n))
        // The Bible's own names first: "Ez" is Ezequiel, not the English Ezra, in a Bible whose Ezra is Esdras.
        .or_else(|| own().filter_map(begins).min())
        .or_else(|| english().filter_map(begins).min())?;
    Some((number, rest))
}

/// "요1 4:8" is 1 John 4:8, the Korean Bible Society's other short name for it; "요1:4" and "요1 4" are John 1:4.
fn korean_letter_of_john(rest: &str) -> Option<(u32, &str)> {
    let (number, rest) = rest.split_once(char::is_whitespace)?;
    let number = ["1", "2", "3"].iter().position(|n| *n == number)? as u32 + 62;
    let after = rest.trim_start().trim_start_matches(|c: char| c.is_ascii_digit());
    (after.len() < rest.trim_start().len() && after.trim_start().starts_with(':')).then_some((number, rest))
}

/// "jn 3:16-18", "1 Cor 13", "Genesis 1:1" -> Reference, matching names/prefixes of `books`.
/// Also "john 3.16", "john 3 16", "matt 1 2 3" (1:2-3), "john 3:16–18" and "john 3:16-" (to the end of the chapter);
/// lists and ranges over chapters ("john 3:16,18", "john 3:36-4:2", "john 3:16; 4:2"), "john 3,16" (3:16) and
/// "john 3:16a" (verse 16: the file doesn't say where a verse divides). A backward range is its first verse; parts out of
/// Bible order are no reference. Any start of a book name matches, so a line of prose goes to `listener::written`.
pub fn parse_reference(input: &str, books: &[Book]) -> Option<Reference> {
    let input = without_verse_letters(input);
    let (book, rest) = resolve_book(&input, books)?;
    parse_places(book, rest)
}

/// The passage a misspelled book name must mean ("Jhon 3:16"), only to be offered: a guess is never opened by itself.
/// None unless `parse_reference` knows no such book, a chapter is given, and one book alone that `has` the passage
/// comes within one mistake, or two in a long name: this Bible's name for it, or the English one when none of its own
/// does.
pub fn suggest_reference(input: &str, books: &[Book], has: impl Fn(&Reference) -> bool) -> Option<Reference> {
    let input = without_verse_letters(input.trim());
    let split = input.char_indices().rfind(|(_, c)| c.is_alphabetic()).map(|(i, c)| i + c.len_utf8())?;
    let (name, rest) = input.split_at(split);
    if !rest.contains(|c: char| c.is_ascii_digit()) || resolve_book(&input, books).is_some() {
        return None;
    }
    let numbered = |name: &str| {
        let name = key(name);
        let letters = name.trim_start_matches(|c: char| c.is_ascii_digit());
        (name[..name.len() - letters.len()].to_string(), letters.to_string())
    };
    let (number, typed) = numbered(name);
    let typed = crate::find::Typed::new(&typed);
    if !typed.may_be_misspelled() {
        return None;
    }
    let slips = |name: &str| {
        let (n, letters) = numbered(name);
        typed.slips_from(&letters).filter(|_| n == number)
    };
    let own: Vec<_> = books.iter().map(|b| (slips(&b.name), b.number)).collect();
    let english = STANDARD_BOOKS.iter().zip(1..).filter(|(_, n)| books.iter().any(|b| b.number == *n));
    let english: Vec<_> = english.map(|(name, n)| (slips(name), n)).collect();
    let within = |names: &[(Option<(usize, bool)>, u32)], most| -> Vec<(u32, bool)> {
        names.iter().filter_map(|&(slips, n)| slips.filter(|s| s.0 == most).map(|s| (n, s.1))).collect()
    };
    let tries = [(&own, 1), (&english, 1), (&own, 2), (&english, 2)];
    let found = tries.into_iter().map(|(names, most)| within(names, most)).find(|found| !found.is_empty())?;
    let found = found.into_iter().filter_map(|(book, meant)| Some((parse_places(book, rest)?, meant)));
    let mut found = found.filter(|(r, _)| has(r));
    let (r, meant) = found.next()?;
    (meant && found.next().is_none()).then_some(r)
}

fn parse_places(book: u32, rest: &str) -> Option<Reference> {
    if !rest.chars().all(|c| c.is_ascii_digit() || c.is_whitespace() || ":.-–,;".contains(c)) {
        return None;
    }
    let (mut chapter, mut parts, mut comma) = (None, vec![], false);
    for piece in rest.split_inclusive([',', ';']) {
        let text = piece.trim_end_matches([',', ';']).trim_end();
        let sides = text.split(['-', '–']).map(|side| {
            side.split(|c: char| !c.is_ascii_digit()).filter(|t| !t.is_empty()).map(str::parse).collect::<Result<Vec<u32>, _>>()
        });
        let mut sides: Vec<Vec<u32>> = sides.collect::<Result<_, _>>().ok()?;
        sides.retain(|side| !side.is_empty());
        if sides.iter().flatten().any(|&n| n == 0) {
            return None;
        }
        let alone = chapter.is_some() && parts.is_empty();
        let at = match (chapter, &sides[..]) {
            (_, []) => continue,
            (Some(at), _) => at,
            // "john 3-4:2": from which verse?
            (None, [first, second]) if (first.len(), second.len()) == (1, 2) => return None,
            (None, _) => {
                let at = sides[0].remove(0);
                // "matt 1 2 3" has its range in spaces.
                if sides.len() == 1 && sides[0].len() == 2 {
                    sides = sides[0].iter().map(|&n| vec![n]).collect();
                }
                sides.retain(|side| !side.is_empty());
                at
            }
        };
        chapter = Some(at);
        // After a chapter alone only a comma leads to its verse: "3,16".
        if alone && (!comma || sides[0].len() > 1) {
            return None;
        }
        comma = piece.ends_with(',');
        let to_end = text.ends_with(['-', '–']);
        let ((at, first), (to, last)) = match &sides[..] {
            [] => continue,
            [from] => {
                let (c, v) = place(from, at)?;
                ((c, v), (c, if to_end { u32::MAX } else { v }))
            }
            [from, to] => {
                let from = place(from, at)?;
                (from, place(to, from.0)?)
            }
            _ => return None,
        };
        if to == at {
            parts.push((at, first, first.max(last)));
        } else if (at..at.saturating_add(MAX_CHAPTERS)).contains(&to) {
            parts.push((at, first, u32::MAX));
            parts.extend((at + 1..to).map(|c| (c, 1, u32::MAX)));
            parts.push((to, 1, last));
        } else {
            return None;
        }
        chapter = Some(to);
    }
    let mut parts = parts.into_iter();
    let r = match parts.next() {
        None => Reference { book, chapter: chapter.unwrap_or(1), ..Reference::default() },
        Some((chapter, first, last)) => Reference {
            book,
            chapter,
            verse_start: Some(first),
            verse_end: (last > first).then_some(last),
            more: parts.collect(),
        },
    };
    r.is_sound().then_some(r)
}

fn place(numbers: &[u32], at: u32) -> Option<(u32, u32)> {
    match *numbers {
        [verse] => Some((at, verse)),
        [chapter, verse] => Some((chapter, verse)),
        _ => None,
    }
}

/// `input` without the letter of a verse's part ("3:16a"): an a, b or c right after a number that follows another, so
/// "1c" is still the start of a book.
fn without_verse_letters(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        let verse = || {
            let before = out.trim_end_matches(|c: char| c.is_ascii_digit());
            before.len() < out.len()
                && before.trim_end_matches(|c: char| c.is_whitespace() || ":.-–,;".contains(c)).ends_with(|c: char| c.is_ascii_digit())
        };
        if !(matches!(c, 'a'..='c' | 'A'..='C') && chars.peek().is_none_or(|c| !c.is_alphanumeric()) && verse()) {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_past_the_chapters_end_is_not_in_it() {
        let chapter: Vec<Verse> =
            (1..=176).map(|verse| Verse { book: 19, chapter: 119, verse, last: verse, text: String::new() }).collect();
        let r = |start: Option<u32>, end: Option<u32>| Reference { book: 19, chapter: 119, verse_start: start, verse_end: end, ..Reference::default() };
        assert!(r(None, None).missing(&chapter).is_none());
        assert!(r(Some(176), None).missing(&chapter).is_none());
        assert!(r(Some(170), Some(180)).missing(&chapter).is_none());
        assert!(r(Some(176), Some(u32::MAX)).missing(&chapter).is_none());
        assert!(r(Some(177), None).missing(&chapter).is_some());
        assert!(r(Some(177), Some(180)).missing(&chapter).is_some());
        assert!(r(None, None).missing(&[]).is_some());
        // A verse this Bible leaves out: the next one is no answer, but a range has the rest.
        let without: Vec<Verse> = chapter.into_iter().filter(|v| v.verse != 4).collect();
        assert_eq!(r(Some(4), None).missing(&without), Some((119, 4)));
        assert!(r(Some(4), Some(6)).missing(&without).is_none());
    }

    #[test]
    fn a_book_is_found_without_its_accents() {
        let books = [(2, "Êxodo"), (6, "Josué"), (18, "Jó"), (23, "Isaías"), (43, "João"), (62, "1 João")];
        let books = books.map(|(number, name)| Book { number, name: name.into() });
        let book = |s| parse_reference(s, &books).map(|r| r.book);
        assert_eq!(["Isaias 53:5", "isaías 53:5", "Joao 3:16", "jos 1:9"].map(book), [23, 23, 43, 6].map(Some));
        assert_eq!(["Jó 1:1", "Jo 3:16", "1 Jo 4:8"].map(book), [18, 43, 62].map(Some));
        assert_eq!(["Êx 20:3", "ex 20:3", "Éx 20:3"].map(book), [Some(2); 3]);
        // Czech: the same two letters begin a longer name.
        let books = [(18, "Jób"), (43, "Jan")].map(|(number, name)| Book { number, name: name.into() });
        assert_eq!(parse_reference("Jó 1:1", &books).map(|r| r.book), Some(18));
    }

    /// As the Korean Bible Society's Revised Version names them.
    const KOREAN_NAMES: [&str; 66] = [
        "창세기", "출애굽기", "레위기", "민수기", "신명기", "여호수아", "사사기", "룻기", "사무엘상", "사무엘하", "열왕기상",
        "열왕기하", "역대상", "역대하", "에스라", "느헤미야", "에스더", "욥기", "시편", "잠언", "전도서", "아가", "이사야",
        "예레미야", "예레미야애가", "에스겔", "다니엘", "호세아", "요엘", "아모스", "오바댜", "요나", "미가", "나훔", "하박국",
        "스바냐", "학개", "스가랴", "말라기", "마태복음", "마가복음", "누가복음", "요한복음", "사도행전", "로마서",
        "고린도전서", "고린도후서", "갈라디아서", "에베소서", "빌립보서", "골로새서", "데살로니가전서", "데살로니가후서",
        "디모데전서", "디모데후서", "디도서", "빌레몬서", "히브리서", "야고보서", "베드로전서", "베드로후서", "요한일서",
        "요한이서", "요한삼서", "유다서", "요한계시록",
    ];

    #[test]
    fn korean_short_names_open_their_books() {
        let korean: Vec<Book> = KOREAN_NAMES.iter().zip(1..).map(|(n, number)| Book { number, name: n.to_string() }).collect();
        // Whatever the Bible in use calls its books.
        for books in [&korean, &standard_books()] {
            for (short, n) in KOREAN_BOOKS.iter().zip(1..) {
                for typed in [format!("{short} 1:1"), format!("{short}1:1"), format!("{short} 1"), short.to_string()] {
                    assert_eq!(parse_reference(&typed, books).map(|r| r.book), Some(n), "{typed}");
                }
            }
            assert!(TYPED_ALIASES.iter().all(|(a, n)| parse_reference(a, books).map(|r| r.book) == Some(*n)));
        }
        let r = |s: &str| parse_reference(s, &korean).map(|r| (r.book, r.chapter, r.verse_start));
        for (name, n) in KOREAN_NAMES.iter().zip(1..) {
            assert_eq!(r(&format!("{name} 1:1")), Some((n, 1, Some(1))), "{name}");
        }
        assert_eq!(["요 3:16", "요엘 2:28", "요나 1:1"].map(r), [(43, 3, 16), (29, 2, 28), (32, 1, 1)].map(|(b, c, v)| Some((b, c, Some(v)))));
        // "사" is Isaiah; one more letter tells 1 Samuel, which is not 2 Samuel.
        assert_eq!(["사 53", "사무 3", "사무엘하 7", "삼하 7", "사사 7"].map(|s| r(s).unwrap().0), [23, 9, 10, 10, 7]);
        // The first letter of John has a number of its own; so has a chapter of the Gospel.
        assert_eq!(["요일 4:8", "요1 4:8", "요한1서 4:8", "1요한 4:8"].map(r), [Some((62, 4, Some(8))); 4]);
        assert_eq!(["요1:4", "요1 4", "요 1:4", "요 1 4"].map(r), [Some((43, 1, Some(4))); 4]);
        assert_eq!(["요3 16", "요3 16, 4:2", "요2 1:5", "요3 1:4"].map(|s| r(s).unwrap().0), [43, 43, 63, 64]);
        let without_letters: Vec<Book> = korean.iter().filter(|b| b.number < 62).cloned().collect();
        assert_eq!(parse_reference("요1 4:8", &without_letters).map(|r| r.book), Some(43));
    }

    #[test]
    fn a_short_name_opens_the_book_its_language_means() {
        let book = |typed: &str, names: &[(u32, &str)]| {
            let books: Vec<Book> = names.iter().map(|&(number, name)| Book { number, name: name.into() }).collect();
            parse_reference(typed, &books).map(|r| r.book)
        };
        assert_eq!(book("Ez 37", &[(15, "Esdras"), (26, "Ezequiel")]), Some(26));
        assert_eq!(book("Ezra 1", &[(15, "Esdras"), (26, "Ezequiel")]), Some(15));
        assert_eq!(book("Ez 1", &[(15, "Ezra"), (26, "Ezekiel")]), Some(15));
        let indonesian = [(20, "Amsal"), (30, "Amos")];
        assert_eq!(["Am 5:24", "Ams 3:5", "Amsal 3:5"].map(|s| book(s, &indonesian)), [Some(30), Some(20), Some(20)]);
        let filipino = [(50, "Mga Taga-Filipos"), (57, "Filemon")];
        assert_eq!(["Fil 4:13", "Filemon 1", "File 1"].map(|s| book(s, &filipino)), [Some(50), Some(57), Some(57)]);
    }

    /// What a whole Bible has of these books.
    fn has(r: &Reference) -> bool {
        const CHAPTERS: [(u32, u32); 12] =
            [(7, 21), (9, 31), (10, 24), (18, 42), (29, 3), (32, 4), (43, 21), (50, 4), (57, 1), (62, 5), (63, 1), (65, 1)];
        let chapters = CHAPTERS.iter().find(|c| c.0 == r.book).map_or(1, |c| c.1);
        // Jonah 1, its longest chapter, ends at verse 17, Jonah 3 at verse 10.
        r.chapter <= chapters && (r.book != 32 || r.verse_start.is_none_or(|verse| verse <= if r.chapter == 1 { 17 } else { 10 }))
    }

    #[test]
    fn a_misspelled_book_is_suggested_and_never_opened() {
        let books = standard_books();
        let suggested = |typed: &str| {
            assert!(parse_reference(typed, &books).is_none() || suggest_reference(typed, &books, has).is_none(), "{typed}");
            suggest_reference(typed, &books, has).map(|r| reference_label(STANDARD_BOOKS[r.book as usize - 1], &r))
        };
        for (typed, meant) in [
            ("Jhon 3:16", "John 3:16"), ("jhon 3 16-18", "John 3:16–18"), ("Jonh 3:16,18a", "John 3:16, 18"),
            ("Jonh 5", "John 5"), ("Jobb 40", "Job 40"), ("Jole 2", "Joel 2"), ("Jnoah 1:17", "Jonah 1:17"),
            ("Juds 1", "Jude 1"), ("Judgs 4", "Judges 4"), ("Philemn 1", "Philemon 1"), ("Philipians 4:13", "Philippians 4:13"),
            ("1 Jhon 4:8", "1 John 4:8"), ("2Jhon 1:5", "2 John 1:5"), ("3 Jhon 1", "3 John 1"), ("1 Samual 17", "1 Samuel 17"),
            ("2 samule 7", "2 Samuel 7"), ("Phillipians 4:13", "Philippians 4:13"), ("Habbakuk 1", "Habakkuk 1"),
        ] {
            assert_eq!(suggested(typed).as_deref(), Some(meant), "{typed}");
        }
        for typed in [
            // John or Jonah; Job or John.
            "Jonh 3", "Jonh 3:9", "Johb 3",
            // A verse no near book has, a letter of John there is not, no chapter, no reference.
            "Jhon 40", "Jnoah 9", "4 Jhon 1", "Jhon", "1 Jhon", "Jhon 0", "Jhon 3:16:1:2", "3:16", "", "Jhon x3",
            // Two mistakes in a short name, one in a shorter, three in a long one, two from both Zechariah and Zephaniah.
            "Jhonn 3", "Jhno 3", "Jbo 3", "Rht 1", "Phillipeeans 4", "Zeckaniah 1",
            // Books as they stand.
            "John 3:16", "jn 3", "jo 3", "phil 4", "john 3:16ff",
            "dark 3", "park 3", "truth 1", "names 1", "facts 2", "page 3", "slide 3", "hymn 45", "verse 2", "part 1", "bark 1",
            "numbered 1",
        ] {
            assert_eq!(suggested(typed), None, "{typed}");
        }
        assert_eq!(suggest_reference("Jhon 3", &books[..42], |_| true), None);
    }

    #[test]
    fn a_misspelled_name_is_looked_for_in_the_bibles_language_first() {
        let korean: Vec<Book> = KOREAN_NAMES.iter().zip(1..).map(|(n, number)| Book { number, name: n.to_string() }).collect();
        let near = |typed: &str| suggest_reference(typed, &korean, has).map(|r| r.book);
        assert_eq!(["요한복은 3:16", "사무앨상 17", "사무엘허 7", "Jhon 3:16"].map(near), [43, 9, 10, 43].map(Some));
        // One letter from both books of Samuel; two from one to the Thessalonians, more from the other.
        assert_eq!(near("사무엘사 7"), None);
        // Two from 2 Chronicles, a short name, as from 1 Chronicles.
        assert_eq!(near("역대각 1"), None);
        assert_eq!(["데살르니가젼서 1", "데살르니거후서 1"].map(near), [52, 53].map(Some));
        let spanish = [(7, "Jueces"), (43, "Juan"), (62, "1 Juan"), (65, "Judas")].map(|(number, name)| Book { number, name: name.into() });
        let near = |typed: &str| suggest_reference(typed, &spanish, |_| true).map(|r| r.book);
        assert_eq!(["Jaun 3:16", "1 Jaun 4:8", "Jueses 4", "Jhon 3:16"].map(near), [43, 62, 7, 43].map(Some));
    }

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<XMLBIBLE biblename="Test Bible">
  <INFORMATION><title>Ignored Title</title></INFORMATION>
  <BIBLEBOOK bnumber="1" bname="Genesis">
    <CHAPTER cnumber="1">
      <VERS vnumber="1">In the <STYLE css="x">beginning</STYLE> God<NOTE>a note</NOTE>
        created   &amp; made.</VERS>
      <VERS vnumber="2"><gr str="1">And</gr> the<BR/>earth &#x2014; void</VERS>
      <VERS vnumber="3">  </VERS>
    </CHAPTER>
  </BIBLEBOOK>
  <biblebook bnumber="43"><chapter cnumber="3"><vers vnumber="16">For God so loved</vers></chapter></biblebook>
</XMLBIBLE>"#;

    #[test]
    fn parses_zefania() {
        let b = parse_bible(SAMPLE.as_bytes(), "").unwrap();
        assert_eq!(b.name, "Test Bible");
        assert_eq!(b.books, vec![Book { number: 1, name: "Genesis".into() }, Book { number: 43, name: "John".into() }]);
        let texts: Vec<_> = b.verses.iter().map(|v| (v.book, v.chapter, v.verse, v.text.as_str())).collect();
        assert_eq!(texts, vec![
            (1, 1, 1, "In the beginning God created & made."),
            (1, 1, 2, "And the earth \u{2014} void"),
            (43, 3, 16, "For God so loved"),
        ]);
    }

    #[test]
    fn zefania_names_its_rights_and_joined_verses() {
        let xml = r#"<XMLBIBLE biblename="Joined">
          <INFORMATION><title>Joined</title><rights> © 2020 Somebody,
            CC BY-SA 4.0 </rights><rights>Another line</rights></INFORMATION>
          <BIBLEBOOK bnumber="1"><CHAPTER cnumber="1">
            <VERS vnumber="16" e="17">Sixteen and seventeen</VERS><VERS vnumber="18" e="2">Eighteen</VERS><VERS vnumber="19" e="x">Nineteen</VERS>
          </CHAPTER></BIBLEBOOK></XMLBIBLE>"#;
        let b = parse_bible(xml.as_bytes(), "").unwrap();
        assert_eq!((b.name.as_str(), b.copyright.as_str()), ("Joined", "© 2020 Somebody, CC BY-SA 4.0"));
        assert_eq!(b.verses.iter().map(|v| (v.verse, v.last)).collect::<Vec<_>>(), [(16, 17), (18, 18), (19, 19)]);
        assert_eq!(b.verses[0].text, "Sixteen and seventeen");

        let over = parse_bible(xml.replace("e=\"17\"", "e=\"4294967295\"").as_bytes(), "").unwrap();
        assert_eq!(over.verses.iter().map(|v| (v.verse, v.last)).collect::<Vec<_>>(), [(16, 17), (18, 18), (19, 19)]);

        let long = xml.replace("CC BY-SA 4.0", &"é".repeat(2 * MAX_RIGHTS));
        assert_eq!(parse_bible(long.as_bytes(), "").unwrap().copyright.chars().count(), MAX_RIGHTS);
        assert_eq!(parse_bible(SAMPLE.as_bytes(), "").unwrap().copyright, "");
    }

    #[test]
    fn handles_bom_title_and_latin1() {
        let mut bom = b"\xEF\xBB\xBF".to_vec();
        bom.extend(SAMPLE.replace(r#" biblename="Test Bible""#, "").bytes());
        assert_eq!(parse_bible(&bom, "").unwrap().name, "Ignored Title");

        let latin1 = b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><XMLBIBLE><BIBLEBOOK bnumber=\"2\"><CHAPTER cnumber=\"1\"><VERS vnumber=\"1\">Caf\xE9 \x93q\x94</VERS></CHAPTER></BIBLEBOOK></XMLBIBLE>";
        let b = parse_bible(latin1, "").unwrap();
        assert_eq!((b.name.as_str(), b.books[0].name.as_str()), ("Bible", "Exodus"));
        assert_eq!(b.verses[0].text, "Café \u{201C}q\u{201D}");
        let xml = SAMPLE.replace("For God", "¶ For God");
        assert_eq!(parse_bible(xml.as_bytes(), "").unwrap().verses[2].text, "¶ For God so loved");
    }

    #[test]
    fn rejects_other_xml() {
        for xml in [&b"<html><body>hi</body></html>"[..], b"<song><verse number=\"1\">la</verse></song>", b"<bible><x/></bible>"] {
            let err = parse_bible(xml, "x").unwrap_err().to_string();
            assert!(err.contains("Zefania, OSIS, Beblia or OpenSong"), "{err}");
        }
    }

    fn verses(b: &ParsedBible) -> Vec<(u32, u32, u32, &str)> {
        b.verses.iter().map(|v| (v.book, v.chapter, v.verse, v.text.as_str())).collect()
    }

    #[test]
    fn parses_osis_containers() {
        let xml = r#"<?xml version="1.0"?><osis xmlns="http://www.bibletechnologies.net/2003/OSIS/namespace"><osisText osisIDWork="T">
<header><work osisWork="T"><title>Test OSIS Version</title></work></header>
<div type="bookGroup"><div type="book" osisID="Gen"><title type="main" short="Genese">The Book of Beginnings</title>
<chapter osisID="Gen.1"><title type="chapter">Chapter 1</title>
<verse osisID="Gen.1.1"><w lemma="strong:H1" morph="x">Alpha</w> <w lemma="strong:H2">beta</w><note type="crossReference"><reference osisRef="John.1.1">Jn 1:1</reference></note>.</verse>
<verse osisID="Gen.1.2 Gen.1.3"><transChange type="added">Gamma</transChange><lb/>delta<note>foot</note></verse>
</chapter></div>
<div type="book" osisID="1Macc"><chapter osisID="1Macc.2"><verse osisID="T:1Macc.2.4">Epsilon</verse></chapter></div>
<div type="book" osisID="XYZ"><chapter osisID="XYZ.1"><verse osisID="XYZ.1.1">Zeta</verse></chapter></div>
</div></osisText></osis>"#;
        let b = parse_bible(xml.as_bytes(), "file").unwrap();
        assert_eq!(b.name, "Test OSIS Version");
        assert_eq!(b.books, vec![
            Book { number: 1, name: "Genese".into() },
            Book { number: 72, name: "1 Maccabees".into() },
            Book { number: UNKNOWN_BOOKS, name: "XYZ".into() },
        ]);
        assert_eq!(verses(&b), vec![
            (1, 1, 1, "Alpha beta."),
            (1, 1, 2, "Gamma delta"),
            (72, 2, 4, "Epsilon"),
            (UNKNOWN_BOOKS, 1, 1, "Zeta"),
        ]);
    }

    #[test]
    fn parses_osis_milestones() {
        let xml = r#"<osis><osisText><div type="book" osisID="Ps"><chapter sID="Ps.3"/>
<title type="psalm">A heading</title><p><verse osisID="Ps.3.1" sID="Ps.3.1.seID.1"/>One <hi type="i">two</hi><note type="study">dropped</note></p>
<p>three<verse eID="Ps.3.1.seID.1"/> outside <verse sID="Ps.3.2"/><l>four</l><l>five</l><verse eID="Ps.3.2"/></p>
<chapter eID="Ps.3"/></div></osisText></osis>"#;
        let b = parse_bible(xml.as_bytes(), "Fallback").unwrap();
        assert_eq!(b.name, "Fallback");
        assert_eq!(b.books, vec![Book { number: 19, name: "Psalms".into() }]);
        assert_eq!(verses(&b), vec![(19, 3, 1, "One two three"), (19, 3, 2, "four five")]);
    }

    #[test]
    fn parses_beblia() {
        let xml = r#"<bible translation="Test Translation" status="x"><testament name="Old">
<book number="1"><chapter number="1"><verse number="1">Alpha</verse><verse number="2">Beta</verse></chapter>
<chapter number="2"><verse number="1">Gamma</verse></chapter></book></testament>
<testament name="New"><book number="43"><chapter number="3"><verse number="16">Delta</verse></chapter></book></testament></bible>"#;
        let b = parse_bible(xml.as_bytes(), "file").unwrap();
        assert_eq!(b.name, "Test Translation");
        assert_eq!(b.books, vec![Book { number: 1, name: "Genesis".into() }, Book { number: 43, name: "John".into() }]);
        assert_eq!(verses(&b), vec![(1, 1, 1, "Alpha"), (1, 1, 2, "Beta"), (1, 2, 1, "Gamma"), (43, 3, 16, "Delta")]);
    }

    #[test]
    fn parses_opensong() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?><bible>
<b n="Genesis"><c n="1"><v n="1">Alpha</v></c></b><b n="Exodo"><c n="1"><v n="1">Beta</v></c></b>
<b n="Psalm"><c n="23"><v n="1">Gamma</v><v n="2"/></c></b><b n="Tobit"><c n="1"><v n="1">Delta</v></c></b></bible>"#;
        let b = parse_bible(xml.as_bytes(), "My OpenSong").unwrap();
        assert_eq!(b.name, "My OpenSong");
        let books: Vec<_> = b.books.iter().map(|b| (b.number, b.name.as_str())).collect();
        assert_eq!(books, vec![(1, "Genesis"), (2, "Exodo"), (19, "Psalm"), (69, "Tobit")]);
        assert_eq!(verses(&b), vec![(1, 1, 1, "Alpha"), (2, 1, 1, "Beta"), (19, 23, 1, "Gamma"), (69, 1, 1, "Delta")]);
    }

    /// Written for this test in eBible.org's layout: not a real translation.
    const USFX_SAMPLE: &str = r#"<?xml version="1.0" encoding="utf-8"?><usfx><languageCode>xxx</languageCode>
<book id="FRT"><id id="FRT">Preface</id><h>Preface</h><p sfm="ip">About this text.</p></book>
<book id="GEN"><id id="GEN">Test text</id><ide charset="UTF-8"/><h>Unang Aklat
</h><toc level="1">A long name</toc><p sfm="mt" style="mt1">Unang Aklat</p>
<c id="1"/><s style="s1">A heading</s><p sfm="r" style="r">(Other 1:1)</p>
<p style="p"><v id="1" bcv="GEN.1.1"/>¶ Alpha
<w s="H7225">beta</w><f caller="+"><fr>1:1 </fr><ft>a <nd>deep</nd> note</ft></f><fm>,</fm> <add>gamma</add>.
<ve/><v id="2-3" bcv="GEN.1.2"/>Two and</p><s>Middle heading</s><q level="1" style="q1">three<x caller="-"><xt>X 1:2</xt></x></q>
<p style="p"><v id="4"/>no end mark &amp; more
<v id="5"/></p><c id="2"/><d style="d">A title.</d><p><v id="1a"/>First half<ve/><v id="1b"/>second half<ve/>
<v id="2-3"/>Joined at the end</p></book>
<book id="PSA"><c id="3"/><q><v id="1"/>Psalm<ve/></q></book>
<book id="TOB"><h> </h><c id="1"/><p><v id="1"/>Tobit<ve/></p></book>
<book id="XXA"><c id="1"/><p><v id="1"/>Extra<ve/></p></book></usfx>"#;

    const USFX_DETAILS: &str = r#"<?xml version="1.0"?><DBLMetadata><identification><name>Test  Bible</name><nameLocal>Bibliya</nameLocal></identification>
<language><name>Test</name></language><copyright><statement contentType="xhtml"><p>Copyright © 2020 Somebody

More words</p></statement></copyright><promotion><promoVersionInfo>&lt;a href="http://creativecommons.org/licenses/by-sa/4.0/"&gt;</promoVersionInfo></promotion></DBLMetadata>"#;

    #[test]
    fn parses_usfx() {
        let b = parse_bible(USFX_SAMPLE.as_bytes(), "file").unwrap();
        let books: Vec<_> = b.books.iter().map(|b| (b.number, b.name.as_str())).collect();
        assert_eq!(books, [(1, "Unang Aklat"), (19, "Psalms"), (69, "Tobit"), (101, "XXA")]);
        let found: Vec<_> = b.verses.iter().map(|v| (v.book, v.chapter, v.verse, v.last, v.text.as_str())).collect();
        assert_eq!(found, [
            (1, 1, 1, 1, "Alpha beta gamma."),
            (1, 1, 2, 3, "Two and three"),
            (1, 1, 4, 4, "no end mark & more"),
            (1, 2, 1, 1, "First half second half"),
            (1, 2, 2, 3, "Joined at the end"),
            (19, 3, 1, 1, "Psalm"),
            (69, 1, 1, 1, "Tobit"),
            (101, 1, 1, 1, "Extra"),
        ]);
        for end in (0..USFX_SAMPLE.len()).filter(|&end| USFX_SAMPLE.is_char_boundary(end)) {
            _ = parse_bible(&USFX_SAMPLE.as_bytes()[..end], "");
        }
        let db = crate::db::Db::open_in_memory().unwrap();
        let id = db.import_bible(&b).unwrap();
        let chapter = db.verses(id, 1, 2).unwrap();
        assert_eq!(chapter.iter().map(|v| (v.label(), v.text.as_str())).collect::<Vec<_>>(), [
            ("1".into(), "First half second half"),
            ("2–3".into(), "Joined at the end"),
        ]);
        let r = |verse| Reference { book: 1, chapter: 2, verse_start: Some(verse), ..Reference::default() };
        assert!(r(3).missing(&chapter).is_none() && r(4).missing(&chapter).is_some());
    }

    #[test]
    fn a_heading_never_takes_a_verse_with_it() {
        let xml = r#"<usfx><book id="PSA"><c id="25"/><p sfm="qa">ALEPH. <v id="1"/>One<ve/></p>
<p sfm="qa">BETH.<f><v id="7"/>a note</f> x <v id="2"/>Two<f caller="+"><ft>see <v id="9"/>there</ft></f> more<ve/></p><p sfm="r">(Other 1)</p>
<q>and <v id="3"/>Three</q><p style="qa">GIMEL</p><q>goes on<ve/></q><p sfm="ms1">BOOK II <c id="26"/></p><p><v id="1"/>Next<ve/></p>
<p sfm="mr">(a <nd>range</nd>)<book id="PRO"><c id="1"/><p><v id="1"/>Last<ve/></p></book></p></book></usfx>"#;
        let b = parse_bible(xml.as_bytes(), "").unwrap();
        assert_eq!(verses(&b), [
            (19, 25, 1, "One"),
            (19, 25, 2, "Two more"),
            (19, 25, 3, "Three goes on"),
            (19, 26, 1, "Next"),
            (20, 1, 1, "Last"),
        ]);
    }

    #[test]
    fn lines_after_a_verses_end_mark_are_its_own() {
        let xml = r#"<usfx><book id="2CH"><c id="6"/><p sfm="lh">No verse yet</p><q><v id="41"/>Arise,<ve/></q><p sfm="qm" style="qm2">you and<f><ft>x</ft></f> your ark.</p>
<p style="qm1">Be <nd>glad</nd>.</p><p sfm="iex">[Some have more.]</p><p>Loose words</p><p><v id="42"/>Lord<p sfm="iex">[A remark]</p>,<ve/></p>
<p sfm="qc">Amen.</p><c id="7"/><p sfm="pmr">Nobody's</p><p><v id="1"/><ve/></p><p sfm="po">To all</p><p><v id="2"/>End<ve/></p></book>
<book id="PSA"><c id="119"/><q><v id="8"/>Eight<ve/></q><p sfm="qc">BETH.</p><q><v id="9"/>Nine<ve/></q></book></usfx>"#;
        let b = parse_bible(xml.as_bytes(), "").unwrap();
        assert_eq!(verses(&b), [
            (14, 6, 41, "Arise, you and your ark. Be glad."),
            (14, 6, 42, "Lord, Amen."),
            (14, 7, 1, "To all"),
            (14, 7, 2, "End"),
            (19, 119, 8, "Eight"),
            (19, 119, 9, "Nine"),
        ]);
    }

    /// A file that gives a verse twice is refused by name, not glued together: which text is the verse is not ours to say.
    #[test]
    fn a_verse_given_twice_is_refused() {
        let db = crate::db::Db::open_in_memory().unwrap();
        let beblia = r#"<bible><testament><book number="1"><chapter number="1"><verse number="1">In the beginning</verse></chapter></book></testament>
<testament><book number="1"><chapter number="1"><verse number="1">The book of</verse></chapter></book></testament></bible>"#;
        let osis = r#"<osis><div type="book" osisID="Gen"><verse osisID="Gen.1.1">One</verse><verse osisID="Gen.1.1">Two</verse></div></osis>"#;
        let usfx = r#"<usfx><book id="GEN"><c id="1"/><v id="1a"/>One<ve/><v id="2"/>Two<ve/><v id="1b"/>Three<ve/></book></usfx>"#;
        for xml in [beblia, osis, usfx] {
            let err = db.import_bible(&parse_bible(xml.as_bytes(), "Twice").unwrap()).unwrap_err();
            assert_eq!(format!("{err:#}"), "This Bible file has Genesis 1:1 twice, so it wasn't imported.");
        }
        assert!(db.bibles().unwrap().is_empty());
    }

    /// However many parts a file gives a verse, joining them takes no longer than reading as many verses.
    #[test]
    fn a_verse_in_many_parts_is_joined_in_one_pass() {
        let read = |ids: [&str; 2]| {
            let two = ids.map(|id| format!("<v id=\"{id}\"/>{}<ve/>", "word".repeat(12))).concat().repeat(25_000);
            let started = std::time::Instant::now();
            let b = parse_bible(format!("<usfx><book id=\"GEN\"><c id=\"1\"/>{two}</book></usfx>").as_bytes(), "").unwrap();
            ((b.verses.len(), b.verses[0].text.len()), started.elapsed())
        };
        let (before, joined, after) = (read(["1", "2"]), read(["1a", "1b"]), read(["1", "2"]));
        assert_eq!((before.0, joined.0), ((50_000, 48), (1, 50_000 * 49 - 1)));
        // Not against the clock: other tests share the cores. Copying the verse for each part takes 20 times as long.
        let verses = (before.1 + after.1) / 2;
        assert!(joined.1 < verses * 4, "{:?} for one verse, {verses:?} for as many", joined.1);
    }

    #[test]
    fn verse_ids() {
        let found = ["7", "17-18", "17a", "6b-8a", "3,5", "8-2", "", "x", "99999999999"].map(verse_numbers);
        let pair = |a, b| Some((a, b));
        assert_eq!(found, [pair(7, 7), pair(17, 18), pair(17, 17), pair(6, 8), pair(3, 5), pair(8, 8), None, None, None]);
    }

    fn zip_of(path: &Path, files: &[(&str, &str)]) {
        use std::io::Write as _;
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, text) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn reads_ebible_zips_and_unpacked_folders() {
        let dir = crate::package::TempDir::new("usfx").unwrap();
        let zip = dir.join("test_usfx.zip");
        zip_of(&zip, &[("BookNames.xml", "<x/>"), ("test_usfx.xml", USFX_SAMPLE), ("testmetadata.xml", USFX_DETAILS)]);
        let b = read_bible(&zip).unwrap();
        assert_eq!((b.name.as_str(), b.copyright.as_str()), ("Test Bible", "Copyright © 2020 Somebody, CC BY-SA 4.0"));
        assert_eq!(b.verses.len(), 8);
        let folder = dir.join("test_usfx");
        std::fs::create_dir(&folder).unwrap();
        assert!(is_usfx(&zip) && !is_usfx(&folder));
        std::fs::write(folder.join("test_usfx.xml"), USFX_SAMPLE).unwrap();
        let alone = read_bible(&folder).unwrap();
        assert_eq!((alone.name.as_str(), alone.copyright.as_str()), ("test", ""));
        std::fs::write(folder.join("testmetadata.xml"), USFX_DETAILS).unwrap();
        assert!(is_usfx(&folder));
        assert_eq!(read_bible(&folder).unwrap(), b);
        assert_eq!(read_bible(&folder.join("test_usfx.xml")).unwrap(), b);
        let usb = dir.join("usb");
        std::fs::create_dir(&usb).unwrap();
        std::fs::write(usb.join("._x_usfx.xml"), "junk").unwrap();
        assert!(!is_usfx(&usb));
        std::fs::write(usb.join("x_usfx.xml"), USFX_SAMPLE).unwrap();
        for n in 0..8 {
            std::fs::write(usb.join(format!("._{n}_usfx.xml")), "junk").unwrap();
        }
        assert_eq!(read_bible(&usb).unwrap().verses, b.verses);
        let mac = dir.join("mac.zip");
        zip_of(&mac, &[("__MACOSX/._x_usfx.xml", "junk"), ("a/._x_usfx.xml", "junk")]);
        assert!(!is_usfx(&mac));
        zip_of(&mac, &[("__MACOSX/._x_usfx.xml", "junk"), ("a/._x_usfx.xml", "junk"), ("a/x_usfx.xml", USFX_SAMPLE)]);
        assert!(is_usfx(&mac));
        assert_eq!(read_bible(&mac).unwrap().verses, b.verses);
        let other = dir.join("other.zip");
        zip_of(&other, &[("readme.txt", "hello")]);
        assert!(!is_usfx(&other) && read_bible(&other).is_err());
        zip_of(&other, &[("test_usfx.xml", USFX_SAMPLE), ("../x", "out")]);
        assert!(read_bible(&other).is_err());
        let gz = |name: &str, content: &[u8]| {
            use std::io::Write as _;
            let mut file = flate2::write::GzEncoder::new(vec![], flate2::Compression::default());
            file.write_all(content).unwrap();
            std::fs::write(dir.join(name), file.finish().unwrap()).unwrap();
            read_bible(&dir.join(name))
        };
        let packed = gz("test_usfx.xml.gz", USFX_SAMPLE.as_bytes()).unwrap();
        assert_eq!((packed.name.as_str(), &packed.verses), ("test", &b.verses));
        assert!(gz("notes.gz", b"hello").is_err());
        let bomb = gz("bomb.xml.gz", &vec![0; MAX_BIBLE as usize + 1]);
        assert_eq!(bomb.unwrap_err().to_string(), "This file is too big to be a Bible.");
        let bytes = std::fs::read(&zip).unwrap();
        for end in (4..bytes.len()).step_by(7) {
            std::fs::write(&other, &bytes[..end]).unwrap();
            assert!(read_bible(&other).is_err(), "cut at {end}");
        }
        assert!(read_capped(&[0u8; 11][..], 10).is_err() && read_capped(&[0u8; 10][..], 10).is_ok());
    }

    #[test]
    fn a_public_domain_text_has_no_licence_after_it() {
        let mut b = ParsedBible { name: "x".into(), copyright: String::new(), books: vec![], verses: vec![] };
        let text = "<m><copyright><statement><p>Public Domain\nNotes: creativecommons.org/licenses/by-sa/3.0/</p></statement></copyright></m>";
        add_details(&mut b, text);
        assert_eq!((b.name.as_str(), b.copyright.as_str()), ("x", "Public Domain"));
        let names = "<m><identification><name>Testish: The Good Bible (Bible) for Somewhere</name><nameLocal>Ang Good Bible</nameLocal>";
        add_details(&mut b, &format!("{names}</identification></m>"));
        assert_eq!(b.name, "Ang Good Bible");
        add_details(&mut b, "<m><copyright><<");
        assert_eq!(b.copyright, "");
    }

    #[test]
    fn hostile_files_take_no_time() {
        let mut b = ParsedBible { name: "x".into(), copyright: String::new(), books: vec![], verses: vec![] };
        let started = std::time::Instant::now();
        add_details(&mut b, &format!("<m><identification><name>Deep</name></identification>{}", "<a>x".repeat(250_000)));
        assert_eq!(b.name, "Deep");
        let usfx: String = (0..100_000).map(|n| format!("<book id=\"X{n}\"><c id=\"1\"/><v id=\"1\"/>a<ve/></book>")).collect();
        let osis: String = (0..100_000).map(|n| format!("<verse osisID=\"X{n}.1.1\">a</verse>")).collect();
        let beblia: String = (0..100_000).map(|n| format!("<book number=\"{n}\"><verse number=\"1\">a</verse></book>")).collect();
        for xml in [format!("<usfx>{usfx}</usfx>"), format!("<osis>{osis}</osis>"), format!("<bible>{beblia}</bible>")] {
            assert_eq!(parse_bible(xml.as_bytes(), "").unwrap_err().to_string(), "This file doesn't look like a valid Bible.");
        }
        assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
    }

    #[test]
    fn decodes_utf16_with_bom() {
        let xml = r#"<?xml version="1.0" encoding="UTF-16"?><bible translation="Ünï"><b n="John"><c n="3"><v n="16">Café</v></c></b></bible>"#;
        let units: Vec<u16> = xml.encode_utf16().collect();
        let le = [&[0xFF, 0xFE][..], &units.iter().flat_map(|u| u.to_le_bytes()).collect::<Vec<_>>()].concat();
        let be = [&[0xFE, 0xFF][..], &units.iter().flat_map(|u| u.to_be_bytes()).collect::<Vec<_>>()].concat();
        for bytes in [le, be] {
            let b = parse_bible(&bytes, "x").unwrap();
            assert_eq!((b.name.as_str(), verses(&b)), ("Ünï", vec![(43, 3, 16, "Café")]));
        }
    }

    #[test]
    fn maps_book_ids_and_names() {
        let mut unknown = Vec::new();
        for (id, n) in OSIS_BOOKS.iter().zip(1..) {
            assert_eq!(osis_book(id, &mut unknown), n, "{id}");
            assert_eq!(book_by_id(USFM_BOOKS.into_iter(), USFM_BOOKS[n as usize - 1], &mut unknown), n);
            assert_eq!(book_by_name(STANDARD_BOOKS[n as usize - 1]), Some(n));
        }
        assert_eq!([osis_book("Tob", &mut unknown), osis_book("Jdt", &mut unknown), osis_book("Sir", &mut unknown)], [69, 67, 70]);
        assert_eq!([osis_book("Wis", &mut unknown), osis_book("Bar", &mut unknown), osis_book("2Esd", &mut unknown)], [68, 71, 81]);
        assert_eq!([osis_book("Odes", &mut unknown), osis_book("Sus", &mut unknown), osis_book("Odes", &mut unknown)], [100, 101, 100]);
        assert!(unknown.len() == 2);
        assert_eq!((default_name(70).as_str(), default_name(66).as_str(), default_name(90).as_str()), ("Sirach", "Revelation", "Book 90"));
        assert_eq!(USFM_BOOKS.len(), STANDARD_BOOKS.len() + DEUTEROCANON.len());
        assert_eq!(osis_ref("KJV:Rev.22.21 Rev.22.22", &mut unknown), Some((66, 22, 21)));
        assert_eq!(osis_ref("Rev.22", &mut unknown), None);
    }

    #[test]
    fn parses_references() {
        let books: Vec<Book> = STANDARD_BOOKS.iter().zip(1..).map(|(n, number)| Book { number, name: n.to_string() }).collect();
        let r = |s| parse_reference(s, &books).map(|r| (r.book, r.chapter, r.verse_start, r.verse_end));
        assert_eq!(r("John 3:16"), Some((43, 3, Some(16), None)));
        assert_eq!(r("jn 3:16-18"), Some((43, 3, Some(16), Some(18))));
        assert_eq!(r("1 Cor 13"), Some((46, 13, None, None)));
        assert_eq!(r("1cor 13:4-7"), Some((46, 13, Some(4), Some(7))));
        assert_eq!(r("Gen 1"), Some((1, 1, None, None)));
        assert_eq!(r("psalm 23"), Some((19, 23, None, None)));
        assert_eq!(r("ps 23"), Some((19, 23, None, None)));
        assert_eq!(r("Song of Solomon 2:1"), Some((22, 2, Some(1), None)));
        assert_eq!(r("john 3 16"), Some((43, 3, Some(16), None)));
        assert_eq!(r("  JOHN   3 : 16 "), Some((43, 3, Some(16), None)));
        assert_eq!(r("jo 1"), Some((6, 1, None, None)));
        assert_eq!(r("phil 4:13"), Some((50, 4, Some(13), None)));
        assert_eq!(r("philemon 1"), Some((57, 1, None, None)));
        assert_eq!(r("jas 1"), Some((59, 1, None, None)));
        assert_eq!(r("jud 1"), Some((65, 1, None, None)));
        assert_eq!(r("rev"), Some((66, 1, None, None)));
        assert_eq!(r("1 john 4:8"), Some((62, 4, Some(8), None)));
        // The first verse of a backward range, as someone typing 3:16-18 or 3:16-4:2 sees it on the way.
        assert_eq!(r("john 3:18-16"), Some((43, 3, Some(18), None)));
        for bad in ["", "hello 3:16", "3:16", "john 0", "john 3:16:1:2", "john x3", "john 3-4:2", "john 3:0", "john 3:16ff"] {
            assert_eq!(r(bad), None, "{bad}");
        }
        assert_eq!(parse_reference("gen 1", &books[39..]), None);

        let max = Some(u32::MAX);
        assert_eq!(r("John 3:16-"), Some((43, 3, Some(16), max)));
        assert_eq!(r("John 3:16 -"), Some((43, 3, Some(16), max)));
        assert_eq!(r("John 3:16 –"), Some((43, 3, Some(16), max)));
        assert_eq!(r("John 3-"), Some((43, 3, None, None)));
        assert_eq!(r("Matt 1 2 3"), Some((40, 1, Some(2), Some(3))));
        assert_eq!(r("John 3:16–18"), Some((43, 3, Some(16), Some(18))));
        assert_eq!(r("John 3.16"), Some((43, 3, Some(16), None)));
        assert_eq!(r("John 3:16-16"), Some((43, 3, Some(16), None)));
        assert_eq!(r("John 3-4"), Some((43, 3, Some(4), None)));
    }

    #[test]
    fn parses_lists_and_ranges_over_chapters() {
        let books = standard_books();
        const END: u32 = u32::MAX;
        let parts = |s: &str| parse_reference(s, &books).map(|r| (r.book, r.parts().collect::<Vec<_>>()));
        let john = |parts: &[(u32, u32, u32)]| Some((43, parts.to_vec()));
        for (input, want) in [
            ("John 3:16,18", john(&[(3, 16, 16), (3, 18, 18)])),
            ("John 3:16, 17", john(&[(3, 16, 16), (3, 17, 17)])),
            ("jn 3:16-18, 20–22", john(&[(3, 16, 18), (3, 20, 22)])),
            ("jn 3 16-18 , 20", john(&[(3, 16, 18), (3, 20, 20)])),
            ("John 3:36-4:2", john(&[(3, 36, END), (4, 1, 2)])),
            ("John 3:36 – 5:2", john(&[(3, 36, END), (4, 1, END), (5, 1, 2)])),
            ("John 3:16-3:18", john(&[(3, 16, 18)])),
            ("John 3:16; 4:2", john(&[(3, 16, 16), (4, 2, 2)])),
            ("John 3:16, 4:2-5, 7", john(&[(3, 16, 16), (4, 2, 5), (4, 7, 7)])),
            ("John 3:16; 18", john(&[(3, 16, 16), (3, 18, 18)])),
            ("John 3:16, 18-", john(&[(3, 16, 16), (3, 18, END)])),
            ("John 3:16, 20-18", john(&[(3, 16, 16), (3, 20, 20)])),
            ("John 3,16", john(&[(3, 16, 16)])),
            ("John 3,16-18", john(&[(3, 16, 18)])),
            ("John 3,16,18", john(&[(3, 16, 16), (3, 18, 18)])),
            ("John 3,", john(&[(3, 0, END)])),
            ("John 3:16,", john(&[(3, 16, 16)])),
            ("John 3:16-18; ", john(&[(3, 16, 18)])),
            ("John, 3:16", john(&[(3, 16, 16)])),
            ("John 3:16a", john(&[(3, 16, 16)])),
            ("John 3:16B-18a, 20c", john(&[(3, 16, 18), (3, 20, 20)])),
            ("1c 3:16", Some((13, vec![(3, 16, 16)]))),
            ("1c", Some((13, vec![(1, 0, END)]))),
            ("1 john 3a", None),
            ("john 3:16d", None),
            ("John 3:18,16", None),
            ("John 3:16-18, 18", None),
            ("John 3:16, 16", None),
            ("John 4:2; 3:16", None),
            ("John 4:2-3:16", None),
            ("John 3:16-, 18", None),
            ("John 3:16-12:1", john(&[(3, 16, END), (4, 1, END), (5, 1, END), (6, 1, END), (7, 1, END), (8, 1, END), (9, 1, END), (10, 1, END), (11, 1, END), (12, 1, 1)])),
            ("John 3:16-13:1", None),
            ("John 3:16; 13:1", None),
            ("John 3:16-4000000000:1", None),
            ("John 3; 5", None),
            ("John 3, 5:2", None),
            ("John 3:16, 99999999999", None),
        ] {
            assert_eq!(parts(input), want, "{input}");
        }
        let list = |n: u32| (1..=n).map(|v| (v * 2).to_string()).collect::<Vec<_>>().join(",");
        assert!(parts(&format!("ps 119:{}", list(20))).is_some());
        assert!(parts(&format!("ps 119:{}", list(21))).is_none());
    }

    #[test]
    fn references_are_named_as_typed() {
        let books = standard_books();
        let label = |s| reference_label("John", &parse_reference(s, &books).unwrap());
        for (input, want) in [
            ("jn 3:16,18", "John 3:16, 18"),
            ("jn 3:16-18,20-22", "John 3:16–18, 20–22"),
            ("jn 3:36-4:2", "John 3:36–4:2"),
            ("jn 3:36-5:2, 4", "John 3:36–5:2, 4"),
            ("jn 3:16; 4:2, 3-5", "John 3:16; 4:2, 3–5"),
            ("jn 3:16, 18-", "John 3:16, 18 to the end"),
            ("jn 3:16-; 5:2", "John 3:16–; 5:2"),
        ] {
            assert_eq!(label(input), want);
            if !want.ends_with("end") {
                assert_eq!(parse_reference(want, &books), parse_reference(input, &books), "{want}");
            }
        }
    }

    #[test]
    fn every_part_of_a_reference_must_be_there() {
        let books = standard_books();
        // John 3 has 36 verses here, John 4 has 1 to 43 and 45, John 5 isn't there.
        let verse = |chapter, verse| Verse { book: 43, chapter, verse, last: verse, text: String::new() };
        let verses: Vec<Verse> =
            (1..=36).map(|v| verse(3, v)).chain((1..=45).filter(|&v| v != 44).map(|v| verse(4, v))).collect();
        let missing = |s| parse_reference(s, &books).unwrap().missing(&verses);
        assert_eq!([missing("jn 3:16,18"), missing("jn 3:36-4:2"), missing("jn 3:30-99, 4:40-99")], [None; 3]);
        assert_eq!((missing("jn 3:16, 40"), missing("jn 3:40-4:2")), (Some((3, 40)), Some((3, 40))));
        assert_eq!((missing("jn 4:2, 44"), missing("jn 3:16; 5:1")), (Some((4, 44)), Some((5, 1))));
    }

    fn standard_books() -> Vec<Book> {
        STANDARD_BOOKS.iter().zip(1..).map(|(n, number)| Book { number, name: n.to_string() }).collect()
    }

    #[test]
    fn abbreviations_round_trip() {
        let books = standard_books();
        for (a, n) in BOOK_ABBREVIATIONS.iter().zip(1..) {
            assert!(!a.is_empty() && a.chars().count() <= 5, "{a}");
            assert_eq!(parse_reference(a, &books).map(|r| r.book), Some(n), "{a}");
        }
    }

    #[test]
    fn suggests_books() {
        let books = standard_books();
        let s = |s| suggest_book(s, &books).map(|b| b.name.as_str());
        assert_eq!(s("1 the"), Some("1 Thessalonians"));
        assert_eq!(s("jn"), Some("John"));
        assert_eq!(s("jn 3"), Some("John"));
        assert_eq!(s("ps"), Some("Psalms"));
        assert_eq!(s("song of"), Some("Song of Solomon"));
        for none in ["", "  ", "1", "xyz", "3:16"] {
            assert_eq!(s(none), None, "{none}");
        }
        for input in ["jo 1", "1 cor 13", "rev", "phil 4:13", "gen 1:1-"] {
            assert_eq!(s(input).map(|n| books.iter().find(|b| b.name == n).unwrap().number), parse_reference(input, &books).map(|r| r.book), "{input}");
        }
    }

    #[test]
    fn splits_long_text() {
        assert_eq!(split_text("Short verse.", 20), vec!["Short verse."]);

        let text = "In the beginning God created the heaven. And the earth was without form and void.";
        assert_eq!(split_text(text, 50), vec!["In the beginning God created the heaven.", "And the earth was without form and void."]);

        assert_eq!(split_text("aaaa bbbb, cccc dddd eeee", 15), vec!["aaaa bbbb,", "cccc dddd eeee"]);
        assert_eq!(split_text("aaaa bbbb cccc dddd", 10), vec!["aaaa bbbb", "cccc dddd"]);

        assert_eq!(split_text("a bbbbbbbbbbbbbbbbbbbb", 12), vec!["a", "bbbbbbbbbbbbbbbbbbbb"]);
        assert_eq!(split_text("abcdefghij", 3), vec!["abcdefghij"]);

        let long = "Él dijo: ¿quién sabe? Nadie, señor. ".repeat(12);
        let parts = split_text(&long, 100);
        assert_eq!(parts.len(), long.chars().count().div_ceil(100));
        assert_eq!(parts.join(" "), long.trim());
        for p in &parts {
            assert!(p.chars().count() <= 125, "{p}");
            assert!(p.ends_with(['.', ':', '?']), "{p}");
        }
    }
}
