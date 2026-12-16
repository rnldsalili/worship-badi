//! Sermon Listener detection: Bible references in what the speech recognizer heard ("John three
//! sixteen", "First Corinthians 13:4-7") and the queue the operator loads them from. Pure and
//! tested; the speech session and the Listen tab are in `operator/listener.rs`. Nothing here is stored: the queue lives in memory for the session.
use crate::bible::{ALIASES, BOOK_ABBREVIATIONS, Book, Reference, STANDARD_BOOKS, parse_reference, reference_label};
use crate::duplicates::fold;
use std::collections::HashMap;
use std::ops::Range;
use std::time::{Duration, Instant};

/// Settings key of the language listened in, a BCP 47 tag such as "en-US".
pub const LOCALE_SETTING: &str = "listener_locale";
/// The language listened in until another is chosen.
pub const DEFAULT_LOCALE: &str = "en-US";
/// Settings key of the microphone, an input device's name; none or empty: the system's default.
pub const INPUT_SETTING: &str = "listener_input";
/// The same reference heard again within this long stays one queue entry.
const SAME_REFERENCE: Duration = Duration::from_secs(120);
/// Queue entries kept, newest first.
const MAX_ENTRIES: usize = 100;
/// Apple advises at most this many contextual strings per recognition request.
const MAX_PHRASES: usize = 100;
/// The longest chapter (Psalm 119) and the most chapters (Psalms) a spoken reference can have.
const MAX_VERSE: u32 = 176;
const MAX_CHAPTERS: u32 = 150;

/// Chapters of books 1..=66 (`STANDARD_BOOKS` order): a chapter past the end is no reference.
const CHAPTERS: [u32; 66] = [
    50, 40, 27, 36, 34, 24, 21, 4, 31, 24, 22, 25, 29, 36, 10, 13, 10, 42, 150, 31, 12, 8, 66, 52, 5, 48, 12, 14, 3, 9,
    1, 4, 7, 3, 3, 3, 2, 14, 4, 28, 16, 24, 21, 28, 16, 16, 13, 6, 6, 4, 4, 5, 3, 6, 4, 3, 1, 13, 5, 5, 3, 5, 1, 1, 1,
    22,
];

/// Names the recognizer writes that are neither the app's names nor `ALIASES`.
const SPOKEN: &[(&str, u32)] = &[("song of songs", 22), ("songs of solomon", 22), ("revelations", 66)];

/// Words that join a reference's numbers. A reference followed by nothing else may still grow.
const LINKS: &[&str] =
    &[":", "-", "chapter", "chapters", "verse", "verses", "v", "and", "to", "through", "thru", "till", "until"];
/// Words between the first and last verse of a range.
const RANGE_LINKS: &[&str] = &["-", "to", "through", "thru", "till", "until", "and"];

const UNITS: [&str; 19] = [
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen",
    "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
];
const TENS: [&str; 8] = ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];

#[derive(Debug)]
struct Token {
    /// Lowercase; ":" and "-" (any dash) are tokens of their own.
    word: String,
    /// Byte range in the transcript.
    span: Range<usize>,
    /// A sentence ended right before it: a reference never runs across that.
    stop: bool,
}

impl Token {
    fn is_word(&self) -> bool {
        self.word.starts_with(char::is_alphanumeric)
    }
}

/// Words (without accents), digit runs, ":" and dashes of `text`; other punctuation only separates.
fn tokens(text: &str) -> Vec<Token> {
    let mut out = Vec::new();
    tokenize(text, 0, false, &mut out);
    out
}

/// Appends `tokens` of `text` to `out`, their spans moved by `base`; `stop`: a sentence ended before `text`.
/// Returns whether one ended after its last token.
fn tokenize(text: &str, base: usize, mut stop: bool, out: &mut Vec<Token>) -> bool {
    let first = out.len();
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if c.is_alphanumeric() {
            let mut end = at + c.len_utf8();
            while let Some(&(i, c)) = chars.peek().filter(|(_, c)| c.is_alphanumeric() || matches!(c, '\'' | '’')) {
                end = i + c.len_utf8();
                chars.next();
            }
            let mut word = text[at..end].to_lowercase().replace('’', "'");
            // As `bible::key` reads a name: "Jó" is not "Jo".
            if !word.is_ascii() && word.chars().count() > 2 {
                word = word.chars().map(fold).collect();
            }
            // "1samuel" is "1" "samuel", but "1st" stays one word.
            let digits = word.find(|c: char| !c.is_ascii_digit()).unwrap_or(word.len());
            if digits > 0 && digits < word.len() && !matches!(&word[digits..], "st" | "nd" | "rd" | "th") {
                out.push(Token { word: word[..digits].to_string(), span: at..at + digits, stop });
                out.push(Token { word: word[digits..].to_string(), span: at + digits..end, stop: false });
            } else {
                out.push(Token { word, span: at..end, stop });
            }
            stop = false;
        } else if matches!(c, ':' | '-' | '–' | '—') {
            let word = if c == ':' { ":" } else { "-" };
            out.push(Token { word: word.to_string(), span: at..at + c.len_utf8(), stop });
            stop = false;
        } else if STOPS.contains(&c) {
            stop = true;
        }
    }
    for t in &mut out[first..] {
        t.span = t.span.start + base..t.span.end + base;
    }
    stop
}

/// The word at `i`, unless a sentence ended before it.
fn word(t: &[Token], i: usize) -> Option<&str> {
    t.get(i).filter(|t| !t.stop).map(|t| t.word.as_str())
}

fn unit(word: &str) -> Option<u32> {
    UNITS.iter().position(|u| *u == word).map(|i| i as u32 + 1)
}

/// A number at `t[i..]` in digits or words ("119", "twenty-three", "one hundred nineteen", "a
/// hundred and five"), and the index after it.
fn number(t: &[Token], i: usize) -> Option<(u32, usize)> {
    if let Some(n) = word(t, i).and_then(|w| w.parse().ok()) {
        return Some((n, i + 1));
    }
    let (mut n, mut j) = (0, i);
    if matches!(word(t, j), Some("a" | "one")) && word(t, j + 1) == Some("hundred") {
        (n, j) = (100, j + 2);
    } else if word(t, j) == Some("hundred") {
        (n, j) = (100, j + 1);
    }
    let small = |w: Option<&str>| w.is_some_and(|w| unit(w).is_some() || TENS.contains(&w));
    if n == 100 && word(t, j) == Some("and") && small(word(t, j + 1)) {
        j += 1;
    }
    if let Some(tens) = word(t, j).and_then(|w| TENS.iter().position(|x| *x == w)) {
        n += 20 + 10 * tens as u32;
        j += 1;
        // "twenty three" and "twenty-three".
        let k = if word(t, j) == Some("-") { j + 1 } else { j };
        if let Some(u) = word(t, k).and_then(unit).filter(|u| *u < 10) {
            (n, j) = (n + u, k + 1);
        }
    } else if let Some(u) = word(t, j).and_then(unit) {
        (n, j) = (n + u, j + 1);
    }
    (j > i).then_some((n, j))
}

/// "1", "1st", "first" and "one" all name the first of a numbered book ("one John").
fn ordinal(word: &str) -> Option<u32> {
    match word {
        "1" | "1st" | "first" | "one" => Some(1),
        "2" | "2nd" | "second" | "two" => Some(2),
        "3" | "3rd" | "third" | "three" => Some(3),
        _ => None,
    }
}

/// Book names to look for, as words: the app's English names, `ALIASES`, common recognizer
/// spellings and the names in the Bible tab's translation. By first word (`first_key`), so a word
/// no name starts with is passed over at once; longest first, so "1 John" wins.
pub struct BookNames(HashMap<String, Vec<(Vec<String>, u32)>>);

/// The key a name's first word is filed under: "1", "1st", "first" and "one" are one (`ordinal`).
fn first_key(word: &str) -> &str {
    match ordinal(word) {
        Some(1) => "#1",
        Some(2) => "#2",
        Some(3) => "#3",
        _ => word,
    }
}

impl BookNames {
    pub fn new(books: &[Book]) -> Self {
        let english = STANDARD_BOOKS.iter().copied().zip(1..);
        let own = books.iter().map(|b| (b.name.as_str(), b.number));
        let names = english.chain(ALIASES.iter().copied()).chain(SPOKEN.iter().copied()).chain(own);
        let mut names: Vec<(Vec<String>, u32)> = names
            .map(|(name, n)| (tokens(name).into_iter().map(|t| t.word).collect::<Vec<_>>(), n))
            .filter(|(words, _)| !words.is_empty())
            .collect();
        names.sort_by_key(|(words, _)| std::cmp::Reverse(words.len()));
        let mut by_first: HashMap<String, Vec<(Vec<String>, u32)>> = HashMap::new();
        for (words, n) in names {
            by_first.entry(first_key(&words[0]).to_string()).or_default().push((words, n));
        }
        Self(by_first)
    }

    /// The names a person writes (`written`): the short ones too ("Rom 8"), "Salmo 23" of the book "Salmos" and "1 Jo" of
    /// "1 João", but never "song" alone, as "Song 1" in a service order is no chapter of Song of Solomon.
    pub fn written(books: &[Book]) -> Self {
        let short = BOOK_ABBREVIATIONS.iter().zip(1..).map(|(name, number)| Book { number, name: name.to_string() });
        let psalm = books.iter().filter(|b| b.number == 19).filter_map(|b| b.name.strip_suffix('s'));
        let psalm = psalm.map(|name| Book { number: 19, name: name.to_string() });
        let john = books.iter().filter_map(|b| Some(Book { number: b.number, name: format!("{}Jo", b.name.strip_suffix("João")?) }));
        let mut names = Self::new(&books.iter().cloned().chain(short).chain(psalm).chain(john).collect::<Vec<_>>());
        names.0.values_mut().for_each(|names| names.retain(|(words, _)| words.len() > 1 || words[0] != "song"));
        names
    }

    /// Books whose name starts at `t[i]`, with the index after the name, longest name first.
    fn at<'a>(&'a self, t: &'a [Token], i: usize) -> impl Iterator<Item = (u32, usize)> + 'a {
        let names = t.get(i).and_then(|first| self.0.get(first_key(&first.word))).map_or(&[][..], Vec::as_slice);
        names.iter().filter_map(move |(words, n)| {
            let found = t.get(i..i + words.len())?;
            let same = words[1..].iter().zip(&found[1..]).all(|(w, t)| !t.stop && *w == t.word);
            same.then_some((*n, i + words.len()))
        })
    }
}

/// Three or more digits the recognizer ran together, as chapter and verse, the longest chapter
/// the book has first: "316" in John (21 chapters) is 3:16, "119105" in Psalms is 119:105.
fn split_digits(digits: &str, max_chapter: u32) -> Option<(u32, u32)> {
    if digits.len() < 3 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    (1..digits.len()).rev().find_map(|at| {
        let (c, v) = digits.split_at(at);
        let (chapter, verse) = (c.parse().ok()?, v.parse().ok()?);
        let fits = !v.starts_with('0') && (1..=max_chapter).contains(&chapter) && (1..=MAX_VERSE).contains(&verse);
        fits.then_some((chapter, verse))
    })
}

/// The numbers after a book at `t[at..]`: "three sixteen", "chapter 3 verse 16", "3:16-18",
/// "thirteen four through seven", "316". A chapter must come right after the book (or after
/// "chapter"). Returns the reference and the index after it.
fn numbers(t: &[Token], at: usize, book: u32) -> Option<(Reference, usize)> {
    let max_chapter = (book as usize).checked_sub(1).and_then(|i| CHAPTERS.get(i)).copied().unwrap_or(MAX_CHAPTERS);
    let named = matches!(word(t, at), Some("chapter" | "chapters"));
    let i = at + usize::from(named);
    let (n, mut i) = number(t, i)?;
    let (chapter, mut verse) = match n {
        n if (1..=max_chapter).contains(&n) => (n, None),
        // "Jude 3": a book of one chapter is cited by its verses.
        n if max_chapter == 1 && !named && (1..=MAX_VERSE).contains(&n) => (1, Some(n)),
        // One token right after the book: digits run together ("John 316").
        _ if i == at + 1 => split_digits(&t[at].word, max_chapter).map(|(c, v)| (c, Some(v)))?,
        _ => return None,
    };
    if verse.is_none() {
        // "3:16", "3 verse 16", "3 and verse 16", or just "three sixteen".
        let mut j = i;
        if word(t, j) == Some("and") && matches!(word(t, j + 1), Some("verse" | "verses")) {
            j += 1;
        }
        if matches!(word(t, j), Some(":" | "verse" | "verses" | "v")) {
            j += 1;
        }
        if let Some((v, next)) = number(t, j).filter(|(v, _)| (1..=MAX_VERSE).contains(v)) {
            (verse, i) = (Some(v), next);
        }
    }
    let mut verse_end = None;
    if let Some(start) = verse {
        (verse_end, i) = range_end(t, i, start);
    }
    Some((Reference { book, chapter, verse_start: verse, verse_end, ..Reference::default() }, i))
}

/// The last verse of a range from `start`, when `t[i..]` goes on "to 10", and the index after it; else None and `i`.
fn range_end(t: &[Token], i: usize, start: u32) -> (Option<u32>, usize) {
    let end = word(t, i).filter(|w| RANGE_LINKS.contains(w)).and_then(|_| number(t, i + 1));
    match end.filter(|(end, _)| (start + 1..=MAX_VERSE).contains(end)) {
        Some((end, next)) => (Some(end), next),
        None => (None, i),
    }
}

/// What words without a book name say about the passage in hand.
enum Relative {
    /// "verse 8", "chapter 5 verse 3", "next verse".
    Verses(Reference),
    /// "chapter 5" alone: the verses named after it are in that chapter.
    Chapter(Reference),
    /// A verse of something else, or of a book still to be named ("verse two of the hymn", "verse 28 of Romans 8").
    Other,
}

/// Words before "verse 2" that make the number count something else: "in this verse two things stand out".
const DETERMINERS: &[&str] = &["a", "another", "any", "each", "every", "first", "last", "same", "that", "the", "this"];

/// What `t[i..]` says about `from`, the last reference heard, and the index after it.
fn relative(t: &[Token], i: usize, from: &Reference, names: &BookNames) -> Option<(Relative, usize)> {
    let verses = |chapter, (start, end): (u32, Option<u32>)| {
        Reference { book: from.book, chapter, verse_start: Some(start), verse_end: end, ..Reference::default() }
    };
    let (found, end) = match word_or_first(t, i)? {
        "next" if word(t, i + 1) == Some("verse") => {
            let next = from.verse_end.or(from.verse_start)?.checked_add(1)?;
            (verses(from.chapter, (next, None)), i + 2)
        }
        "chapter" => {
            let (chapter, after) = number(t, i + 1)?;
            let verse = after + usize::from(matches!(word(t, after), Some("and" | "in")));
            match verse_numbers(t, verse) {
                Some((numbers, end)) => (verses(chapter, numbers), end),
                None => return Some((Relative::Chapter(Reference { book: from.book, chapter, ..Reference::default() }), after)),
            }
        }
        "verse" | "verses" if i == 0 || !DETERMINERS.contains(&t[i - 1].word.as_str()) => {
            // "verse 1 John 4:8": the number is the book's.
            if names.at(t, i + 1).any(|(book, after)| numbers(t, after, book).is_some()) {
                return None;
            }
            let (numbers, end) = verse_numbers(t, i)?;
            (verses(from.chapter, numbers), end)
        }
        _ => return None,
    };
    if word(t, end) != Some("of") {
        return Some((Relative::Verses(found), end));
    }
    // "verse 8 of chapter 5", "of this chapter", "of our text"; anything else has verses of its own.
    if word(t, end + 1) == Some("chapter")
        && let Some((chapter, after)) = number(t, end + 2)
    {
        return Some((Relative::Verses(Reference { chapter, ..found }), after));
    }
    let here = (2..=4).any(|k| matches!(word(t, end + k), Some("chapter" | "passage" | "text")));
    Some((if here { Relative::Verses(found) } else { Relative::Other }, end))
}

/// The word at `i`, which may start a sentence.
fn word_or_first(t: &[Token], i: usize) -> Option<&str> {
    t.get(i).map(|t| t.word.as_str())
}

/// "verse 8", "verses 8 to 10" at `t[i..]`: the first verse, the last, and the index after them.
fn verse_numbers(t: &[Token], i: usize) -> Option<((u32, Option<u32>), usize)> {
    word_or_first(t, i).filter(|w| matches!(*w, "verse" | "verses"))?;
    let (start, after) = number(t, i + 1).filter(|(v, _)| (1..=MAX_VERSE).contains(v))?;
    let (end, after) = range_end(t, after, start);
    Some(((start, end), after))
}

/// A reference found in a transcript, with the bytes it spans.
#[derive(Debug, PartialEq)]
pub struct Hit {
    pub reference: Reference,
    pub span: Range<usize>,
}

/// Punctuation that ends a sentence: a reference never runs across it, and one before it is complete.
const STOPS: [char; 4] = ['.', '?', '!', ';'];

/// The references in `text`. A book name counts only with a chapter number right after it, so
/// "John said", "Mark my words" and "Acts of kindness" are not references. A reference followed
/// by nothing but joining words, with no sentence end after it, is left for a later call: the
/// speaker may still be saying its verse ("John three…" becoming "John three sixteen").
#[cfg(test)]
fn detect(text: &str, names: &BookNames) -> Vec<Hit> {
    let t = tokens(text);
    detect_in(text, &t, t.len(), names, &mut None, None, &|_, _| None)
}

/// The references written in `text`, a line of a service order or sermon notes; `names` from `BookNames::written` of
/// `books`. Read as spoken ones are, and also "Rom. 8:28", "II Cor 5:17", "John 3.16" and the parts after the first of
/// "John 3:16, 18; 4:2".
pub fn written(text: &str, names: &BookNames, books: &[Book]) -> Vec<Hit> {
    // Nothing more is coming: a reference at the very end is complete.
    let text = format!("{text}.");
    let mut t = tokens(&text);
    for i in 0..t.len() {
        // A full stop that shortens a book's name, or stands between chapter and verse, ends no sentence.
        if t[i].stop && i > 0 && t[i].word.starts_with(|c: char| c.is_ascii_digit()) {
            let (before, gap) = (&t[i - 1], &text[t[i - 1].span.end..t[i].span.start]);
            let number = before.word.bytes().all(|b| b.is_ascii_digit());
            if gap == "." && number || gap.trim_end() == "." && is_short_name(&before.word) {
                t[i].stop = false;
            }
        }
        // "II Timothy": without its number another book, or none.
        let number = ["I", "II", "III"].iter().position(|n| *n == &text[t[i].span.clone()]).map(|n| (n + 1).to_string());
        if let Some(number) = number
            && let Some(next) = t.get(i + 1)
            && names.0.get(first_key(&number)).is_some_and(|names| names.iter().any(|(words, _)| words.get(1) == Some(&next.word)))
        {
            t[i].word = number;
        }
    }
    let mut hits = detect_in(&text, &t, t.len(), names, &mut None, None, &|_, _| None);
    // "Mic 2 – Sarah" and "Dan 2 songs" name a microphone and a person; "Mic 6:8" and "Dan. 2" a chapter.
    hits.retain(|hit| {
        let name = text[hit.span.clone()].split_whitespace().next().unwrap_or_default().to_lowercase();
        hit.reference.verse_start.is_some() || !matches!(name.as_str(), "mic" | "dan")
    });
    for hit in &mut hits {
        let book = books.iter().find(|b| b.number == hit.reference.book);
        let (Some(book), Some(_)) = (book, hit.reference.verse_start) else { continue };
        // What goes on as the parts of a typed reference do, the longest that reads as one.
        let rest = &text[hit.span.end..];
        let mut before = '0';
        let end = rest.char_indices().find(|&(at, c)| {
            let verse_part = matches!(c, 'a'..='c')
                && before.is_ascii_digit()
                && !rest[at + 1..].starts_with(char::is_alphanumeric);
            let goes_on = c.is_ascii_digit() || c.is_whitespace() || ":-–,;".contains(c) || verse_part;
            before = c;
            !goes_on
        });
        let mut more = rest[..end.map_or(rest.len(), |(at, _)| at)].trim_end_matches(|c: char| !c.is_alphanumeric());
        let first = reference_label(&book.name, &hit.reference);
        while !more.is_empty() {
            if let Some(r) = parse_reference(&format!("{first}{more}"), books)
                && (r.book, r.chapter, r.verse_start) == (hit.reference.book, hit.reference.chapter, hit.reference.verse_start)
            {
                (hit.reference, hit.span.end) = (r, hit.span.end + more.len());
                break;
            }
            more = more.rfind([',', ';', '-', '–']).map_or("", |at| &more[..at]);
        }
    }
    hits
}

/// Whether `word` is how a book's name is shortened, with a full stop after it: "rom", the "cor" of "1 cor".
fn is_short_name(word: &str) -> bool {
    let last = |name: &str| name.trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ').to_lowercase();
    let short = BOOK_ABBREVIATIONS.iter().copied().chain(ALIASES.iter().map(|a| a.0));
    short.into_iter().any(|name| last(name) == word) && !STANDARD_BOOKS.iter().any(|name| last(name) == word)
}

/// The last verse of a book's chapter (book, chapter) in the Bible in use; None where it has no such chapter.
pub type LastVerse<'a> = &'a dyn Fn(u32, u32) -> Option<u32>;

/// `detect` of `text` split into `t`. `from` is the reference heard before `text`, which "verse 8", "chapter 5 verse
/// 3" and "next verse" go on from, left to right; it is left at the last one in `text`. With none heard they go on
/// from `loaded`, the passage loaded once so many tokens had been heard. They count only when `last_verse` has the
/// verse. English only, like the number words. References that start at token `until` or later are left out.
fn detect_in(
    text: &str,
    t: &[Token],
    until: usize,
    names: &BookNames,
    from: &mut Option<Reference>,
    loaded: Option<&(usize, Reference)>,
    last_verse: LastVerse,
) -> Vec<Hit> {
    let mut hits = Vec::new();
    let mut i = 0;
    while i < until {
        let named = names.at(t, i).find_map(|(book, after)| numbers(t, after, book));
        let (reference, end) = match named {
            Some(found) => found,
            None => match from.as_ref().or(loaded.filter(|l| i >= l.0).map(|l| &l.1)).and_then(|f| relative(t, i, f, names)) {
                Some((Relative::Verses(r), end)) if last_verse(r.book, r.chapter) >= r.verse_start => (r, end),
                Some((Relative::Chapter(r), end)) if last_verse(r.book, r.chapter).is_some() => {
                    *from = Some(r);
                    i = end;
                    continue;
                }
                Some((_, end)) => {
                    i = end;
                    continue;
                }
                None => {
                    i += 1;
                    continue;
                }
            },
        };
        let ended = text[t[end - 1].span.end..].contains(STOPS);
        let growing = !ended && t[end..].iter().all(|t| LINKS.contains(&t.word.as_str()));
        if !growing {
            *from = Some(reference.clone());
            hits.push(Hit { reference, span: t[i].span.start..t[end - 1].span.end });
        }
        i = end;
    }
    hits
}

/// The rolling transcript, `previous` (what the request before heard) then `current` (the running one's words),
/// with `previous` split into tokens once: each word heard splits only `current` again.
#[derive(Default)]
pub struct Transcript {
    /// `previous` and `current` as last read.
    pub text: String,
    previous: String,
    tokens: Vec<Token>,
    /// Tokens of `previous`, and whether a sentence ended after its last.
    kept: usize,
    stop: bool,
    /// The reference heard last before `text`: every reading starts from it again, so "next verse" read twice is one verse.
    before: Option<Reference>,
    /// The one heard last in it.
    from: Option<Reference>,
    /// The words of `text` looked up so far, for `quotes`.
    heard: Vec<Heard>,
    /// A quotation that several verses have so far, up to the word at this index of `heard`: the next may tell which.
    open: Option<(usize, Quote)>,
    /// The loaded passage, and how many tokens had been heard when it was: what "verse 8" goes on from while nothing
    /// was heard. It stays once something went on from it, so loading that verse doesn't move what was already read.
    loaded: Option<(usize, Reference)>,
}

impl Transcript {
    /// The references in `{previous} {current}`, also left in `text`. With none heard, `loaded` is the passage "verse
    /// 8" goes on from.
    pub fn detect(
        &mut self,
        previous: &str,
        current: &str,
        loaded: Option<Reference>,
        names: &BookNames,
        last_verse: LastVerse,
    ) -> Vec<Hit> {
        if self.previous != previous {
            // `previous` is the end of what was heard until now: go on from the last reference before it.
            let cut = self.text.rfind(previous.trim_start_matches('…')).unwrap_or(self.text.len());
            let gone = self.tokens.partition_point(|t| t.span.end <= cut);
            detect_in(&self.text, &self.tokens, gone, names, &mut self.before, self.loaded.as_ref(), last_verse);
            self.loaded.iter_mut().for_each(|(at, _)| *at = at.saturating_sub(gone));
            let words = self.tokens[..gone].iter().filter(|t| t.is_word()).count();
            self.heard.drain(..words.min(self.heard.len()));
            self.open.iter_mut().for_each(|(at, _)| *at = at.saturating_sub(words));
            self.previous = previous.to_string();
            self.tokens.clear();
            self.stop = tokenize(previous, 0, false, &mut self.tokens);
            self.kept = self.tokens.len();
        }
        if self.from.is_none() && self.loaded.as_ref().map(|l| &l.1) != loaded.as_ref() {
            self.loaded = loaded.map(|r| (self.tokens.len(), r));
        }
        self.tokens.truncate(self.kept);
        // The space between them separates and carries a sentence end on, as in the joined text.
        tokenize(current, previous.len() + 1, self.stop, &mut self.tokens);
        self.text = format!("{previous} {current}");
        self.from = self.before.clone();
        detect_in(&self.text, &self.tokens, self.tokens.len(), names, &mut self.from, self.loaded.as_ref(), last_verse)
    }
}

/// A verse's place: book, chapter, verse.
pub type Place = (u32, u32, u32);

/// The installed Bibles, as `Transcript::quotes` asks them.
pub trait Bibles {
    /// The verses of every Bible with the words `phrase` in a row, at most `MAX_RUN_VERSES` of them: (Bible, place).
    fn with_phrase(&self, phrase: &str) -> Vec<(i64, Place)>;
    /// A verse's text in one of them.
    fn text(&self, bible: i64, place: Place) -> String;
}

// What makes a quotation. The numbers were chosen on one set of sermons and checked on another: change them only with
// the evaluation in `listener_eval.rs`.

/// Words looked up together: each heard word with the ones before it.
const RUN: usize = 4;
/// A run in this many verses is everyday wording ("and it came to pass"), no sign of any of them.
pub const MAX_RUN_VERSES: usize = 64;
/// A run in at most this many places is rare. A quotation has one.
const RARE: usize = 3;
/// Words back from the last one that a quotation is looked for in.
const QUOTE_WORDS: usize = 40;
/// A quotation is this many of a verse's words in order, or one fewer when nearly all its runs are rare.
const LEAST: usize = 8;
/// What a quotation's words are worth at least: one each, less two for each word that is not the verse's.
const LEAST_WORTH: i32 = 6;
/// A whole verse may be this short ("I and my Father are one").
const LEAST_VERSE: usize = 5;
/// Words after which verses that all have them are taken as one: until then the next word may tell them apart.
const SAME_WORDS: usize = 20;

/// A heard word, the run that ends at it and the verses with that run.
struct Heard {
    word: String,
    run: String,
    verses: Vec<(i64, Place)>,
}

/// A verse's words, heard without its reference.
#[derive(Clone, Debug)]
pub struct Quote {
    /// The verse; with others that have the same words (parallel accounts), the best match first, else in Bible order.
    pub places: Vec<Place>,
    /// The bytes of the transcript it spans.
    pub span: Range<usize>,
}

/// What `words`, one for each `same` and less two for each `other`, are worth as a quotation.
fn worth(same: usize, other: usize) -> i32 {
    same as i32 - 2 * other as i32
}

/// The stretch at the end of `heard` worth most as `verse`'s words in order: (the same words, others in between or
/// left out, its start in `heard`).
fn align(heard: &[&str], verse: &[&str]) -> (usize, usize, usize) {
    let key = |c: &(usize, usize, usize)| worth(c.0, c.1);
    // For each word of the verse, the best stretch that ends at it and at the heard word last read.
    let mut row = vec![(0, 0, 0); verse.len() + 1];
    for (i, word) in heard.iter().enumerate() {
        let mut before = std::mem::replace(&mut row[0], (0, 0, i + 1));
        for (j, w) in verse.iter().enumerate() {
            let (extra, missed) = (row[j + 1], row[j]);
            let both = if word == w { (before.0 + 1, before.1, before.2) } else { (before.0, before.1 + 1, before.2) };
            let best = [both, (extra.0, extra.1 + 1, extra.2), (missed.0, missed.1 + 1, missed.2)].into_iter().max_by_key(key);
            before = extra;
            // Worth nothing: a stretch starts over after this word.
            row[j + 1] = best.filter(|b| key(b) > 0).unwrap_or((0, 0, i + 1));
        }
    }
    row.into_iter().max_by_key(key).unwrap_or_default()
}

impl Transcript {
    /// The quotations in the words `detect` read last that were not in what it read before, one for each word that
    /// ends or continues one. `whole`: the last word is final, not one the next partial result may change.
    pub fn quotes(&mut self, whole: bool, bibles: &dyn Bibles) -> Vec<Quote> {
        let words: Vec<&Token> = self.tokens.iter().filter(|t| t.is_word()).collect();
        let words = &words[..words.len().saturating_sub(usize::from(!whole))];
        let same = self.heard.iter().zip(words).take_while(|(h, t)| h.word == t.word).count();
        // A word changed or added by the recognizer leaves most runs after it as they were.
        let old = self.heard.split_off(same);
        self.open.take_if(|(at, _)| *at >= same);
        let mut quotes = vec![];
        for (i, token) in words.iter().enumerate().skip(same) {
            let run = words[(i + 1).saturating_sub(RUN)..=i].iter().map(|t| t.word.as_str()).collect::<Vec<_>>().join(" ");
            let verses = match old.iter().find(|h| h.run == run) {
                Some(known) => known.verses.clone(),
                None if i + 1 < RUN => vec![],
                None => Some(bibles.with_phrase(&run)).filter(|v| v.len() < MAX_RUN_VERSES).unwrap_or_default(),
            };
            self.heard.push(Heard { word: token.word.clone(), run, verses });
            let from = (i + 1).saturating_sub(QUOTE_WORDS);
            match quoted(&self.heard[from..], bibles) {
                Some((places, length, start)) => {
                    let quote = Quote { span: words[from + start].span.start..token.span.end, places };
                    // "Now unto him that is able to" is in two verses: wait for "keep you from falling".
                    if quote.places.len() == 1 || length >= SAME_WORDS {
                        self.open = None;
                        quotes.push(quote);
                    } else {
                        self.open = Some((i, quote));
                    }
                }
                None => quotes.extend(self.open.take().map(|(_, quote)| quote)),
            }
        }
        quotes
    }
}

/// The verses quoted by the words that end `heard`, how many words they share with the best, and where in `heard` those
/// start.
fn quoted(heard: &[Heard], bibles: &dyn Bibles) -> Option<(Vec<Place>, usize, usize)> {
    // The verses with the last run, each with its runs among the words before, and the rare ones of those.
    let mut runs: HashMap<(i64, Place), (usize, usize)> =
        heard.last()?.verses.iter().map(|v| (*v, (0, 0))).collect();
    if runs.is_empty() {
        return None;
    }
    for h in heard {
        // The same verse in every Bible is one place.
        let mut places: Vec<Place> = h.verses.iter().map(|v| v.1).collect();
        places.sort_unstable();
        places.dedup();
        for verse in &h.verses {
            if let Some((all, rare)) = runs.get_mut(verse) {
                *all += 1;
                *rare += usize::from(places.len() <= RARE);
            }
        }
    }
    let words: Vec<&str> = heard.iter().map(|h| h.word.as_str()).collect();
    let mut found: Vec<(i32, Place, usize, usize)> = vec![];
    for ((bible, place), (all, rare)) in runs {
        if all < 2 || rare == 0 {
            continue;
        }
        let verse = tokens(&bibles.text(bible, place));
        let verse: Vec<&str> = verse.iter().filter(|t| t.is_word()).map(|t| t.word.as_str()).collect();
        let (same, other, start) = align(&words, &verse);
        let long = same >= LEAST || same + 1 == LEAST && rare >= 3;
        let whole = other == 0 && same >= LEAST_VERSE && same * 10 >= verse.len() * 9;
        if long && worth(same, other) >= LEAST_WORTH || whole {
            found.push((worth(same, other), place, same, start));
        }
    }
    let best = found.iter().map(|f| f.0).max()?;
    found.retain(|f| f.0 >= best - 1);
    found.sort_unstable_by_key(|f| (-f.0, f.1));
    let (_, _, same, start) = found[0];
    let mut places: Vec<Place> = vec![];
    for (_, place, ..) in found {
        if !places.contains(&place) {
            places.push(place);
        }
    }
    Some((places, same, start))
}

/// The words around `span` in `text`, for a queue row: six before, four after.
pub fn snippet(text: &str, span: Range<usize>) -> String {
    let words: Vec<Range<usize>> = text
        .split_whitespace()
        .map(|w| {
            let at = w.as_ptr() as usize - text.as_ptr() as usize;
            at..at + w.len()
        })
        .collect();
    let Some(first) = words.iter().position(|w| w.end > span.start) else { return String::new() };
    let last = words.iter().rposition(|w| w.start < span.end).unwrap_or(first);
    let (from, to) = (first.saturating_sub(6), (last + 4).min(words.len() - 1));
    let cut = |more: bool| if more { "…" } else { "" };
    format!("{}{}{}", cut(from > 0), &text[words[from].start..words[to].end], cut(to + 1 < words.len()))
}

/// The end of `text`, at most `max` characters, cut at a word: the transcript tail the panel shows.
pub fn tail(text: &str, max: usize) -> String {
    let text = text.trim();
    let Some((at, _)) = text.char_indices().rev().nth(max) else { return text.to_string() };
    let rest = &text[at..];
    format!("…{}", rest.split_once(' ').map_or(rest, |(_, r)| r).trim_start())
}

/// Phrases the recognizer should expect: the app's English book names, then the Bible tab's own
/// names, at most `MAX_PHRASES`.
pub fn contextual_strings(books: &[Book]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in STANDARD_BOOKS.into_iter().chain(books.iter().map(|b| b.name.as_str())) {
        if out.len() < MAX_PHRASES && !out.iter().any(|o| o.eq_ignore_ascii_case(name)) {
            out.push(name.to_string());
        }
    }
    out
}

/// The language to listen in: the saved one, else `DEFAULT_LOCALE`, when it can be recognized
/// on this Mac (`on_device`: the tags with an on-device model). Err names the language that
/// can't: the listener refuses rather than send audio to a server or switch language.
pub fn pick_locale(saved: Option<&str>, on_device: &[&str]) -> Result<String, String> {
    let wanted = saved.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(DEFAULT_LOCALE).replace('_', "-");
    let found = on_device.iter().find(|tag| tag.replace('_', "-").eq_ignore_ascii_case(&wanted));
    found.map(|tag| tag.to_string()).ok_or(wanted)
}

/// The microphone to listen with, by name: the saved one, None for the system's default. Err names a saved one that is
/// not among the `connected`.
pub fn pick_input(saved: Option<String>, connected: &[String]) -> Result<Option<String>, String> {
    match saved.filter(|name| !name.is_empty()) {
        Some(name) if !connected.contains(&name) => Err(name),
        saved => Ok(saved),
    }
}

/// A heard reference in the queue.
pub struct Entry {
    pub id: u64,
    pub reference: Reference,
    /// Found by its words, without a reference: it grows while the verses after it are read.
    pub quoted: bool,
    /// What was heard around it.
    pub snippet: String,
    /// When it was first heard, as the clock showed it.
    pub clock: String,
    /// The verse text, and the Bible it was read from; filled in by the panel.
    pub text: Option<(i64, String)>,
    /// Last time the reference was heard: hearing it again within `SAME_REFERENCE` refreshes it.
    seen: Instant,
}

/// Whether `r` names the verse at `place`.
fn covers(r: &Reference, (book, chapter, verse): Place) -> bool {
    let end = r.verse_end.or(r.verse_start).unwrap_or(u32::MAX);
    (r.book, r.chapter) == (book, chapter) && (r.verse_start.unwrap_or(0)..=end).contains(&verse)
}

/// Heard references, newest first.
#[derive(Default)]
pub struct Queue {
    pub entries: Vec<Entry>,
    next_id: u64,
}

impl Queue {
    /// Whether `reference` is new: not heard within `SAME_REFERENCE` of `now`. Hearing an old one
    /// again keeps it one entry and restarts its window, so a transcript re-read adds nothing.
    pub fn is_new(&mut self, reference: &Reference, now: Instant) -> bool {
        let recent = self.entries.iter_mut().find(|e| e.reference == *reference && now.duration_since(e.seen) < SAME_REFERENCE);
        match recent {
            Some(entry) => {
                entry.seen = now;
                false
            }
            None => true,
        }
    }

    /// Takes in a quotation of one of `places`: the verse that makes a new entry, for `push`. None when an entry from
    /// the last `SAME_REFERENCE` has it, or takes it in as the verse after its own: a passage read aloud is one entry.
    pub fn quote(&mut self, places: &[Place], now: Instant) -> Option<Reference> {
        let recent = |e: &&mut Entry| now.duration_since(e.seen) < SAME_REFERENCE;
        if let Some(entry) = self.entries.iter_mut().filter(recent).find(|e| places.iter().any(|p| covers(&e.reference, *p))) {
            entry.seen = now;
            return None;
        }
        for entry in self.entries.iter_mut().filter(recent).filter(|e| e.quoted) {
            let r = &mut entry.reference;
            let end = r.verse_end.or(r.verse_start).unwrap_or(0);
            // A verse too short to find by its words may be between them.
            if let Some(p) = places.iter().find(|p| (p.0, p.1) == (r.book, r.chapter) && (end + 1..=end + 2).contains(&p.2)) {
                r.verse_end = Some(p.2);
                entry.seen = now;
                return None;
            }
        }
        let &(book, chapter, verse) = places.first()?;
        Some(Reference { book, chapter, verse_start: Some(verse), ..Reference::default() })
    }

    pub fn push(&mut self, reference: Reference, quoted: bool, snippet: String, clock: String, now: Instant) {
        self.next_id += 1;
        let entry = Entry { id: self.next_id, reference, quoted, snippet, clock, text: None, seen: now };
        self.entries.insert(0, entry);
        self.entries.truncate(MAX_ENTRIES);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(book: u32, chapter: u32, verse_start: Option<u32>, verse_end: Option<u32>) -> Reference {
        Reference { book, chapter, verse_start, verse_end, ..Reference::default() }
    }

    /// The references in a finished sentence, against the English names only.
    fn refs(text: &str) -> Vec<Reference> {
        detect(&format!("{text}."), &BookNames::new(&[])).into_iter().map(|h| h.reference).collect()
    }

    fn spoken(text: &str) -> Option<u32> {
        let t = tokens(text);
        number(&t, 0).filter(|(_, end)| *end == t.len()).map(|(n, _)| n)
    }

    /// A sermon's worth of words with references, ordinals and sentence ends, cut into two requests.
    fn sermon() -> (String, Vec<&'static str>) {
        let words = [
            "and", "so", "turn", "with", "me", "to", "John", "three", "sixteen.", "First", "Corinthians", "thirteen",
            "four", "through", "seven", "says", "one", "John", "four", "eight;", "the", "Song", "of", "Songs", "two",
            "four", "Romans", "8:28", "and", "second", "Timothy", "3", "16", "then", "Psalm", "one", "hundred",
            "nineteen", "verse", "a", "hundred", "and", "five!", "1st", "Samuel", "17", "Jude", "3", "Revelations",
            "21", "Mark", "my", "words", "John", "316", "chapter", "two", "John", "three", "sixteen", "John", "three",
        ];
        let previous: Vec<&str> = (0..150).map(|i| words[i % words.len()]).collect();
        let current = (0..250).map(|i| words[(i * 7 + 3) % words.len()]).collect();
        (previous.join(" "), current)
    }

    #[test]
    fn book_names_by_first_word_find_what_a_scan_of_them_all_found() {
        let names = BookNames::new(&[Book { number: 43, name: "Juan".into() }, Book { number: 46, name: "1 Corinto".into() }]);
        // The old lookup: every name, longest first, the first word equal or the same ordinal.
        let mut all: Vec<&(Vec<String>, u32)> = names.0.values().flatten().collect();
        all.sort_by_key(|(words, _)| std::cmp::Reverse(words.len()));
        let scan = |t: &[Token], i: usize| -> Vec<(u32, usize)> {
            all.iter()
                .filter_map(|(words, n)| {
                    let found = t.get(i..i + words.len())?;
                    let same = words.iter().zip(found).enumerate().all(|(k, (w, t))| {
                        (k == 0 || !t.stop)
                            && (*w == t.word || (k == 0 && ordinal(w).is_some() && ordinal(w) == ordinal(&t.word)))
                    });
                    same.then_some((*n, i + words.len()))
                })
                .collect()
        };
        let (previous, current) = sermon();
        let text = format!("{previous} {} Juan 3:16 primera 1 Corinto 13", current.join(" "));
        let t = tokens(&text);
        let mut found = 0;
        for i in 0..t.len() {
            let at: Vec<_> = names.at(&t, i).collect();
            assert_eq!(at, scan(&t, i), "at {i}");
            found += at.len();
        }
        assert!(found > 50, "{found}");
    }

    #[test]
    fn a_transcript_detects_as_the_joined_text_does() {
        let names = BookNames::new(&[]);
        let (previous, current) = sermon();
        let mut transcript = Transcript::default();
        let mut hits = 0;
        // Word by word, as partial results come; then a new request, whose previous is the last one's tail.
        for previous in [previous.as_str(), "", "Turn to John"] {
            for n in 0..=current.len() {
                let current = current[..n].join(" ");
                let found = transcript.detect(previous, &current, None, &names, &|_, _| None);
                let joined = format!("{previous} {current}");
                assert_eq!(transcript.text, joined);
                assert_eq!(found, detect(&joined, &names), "{previous:?} + {n} words");
                hits += found.len();
            }
        }
        assert!(hits > 1000, "{hits}");
    }

    #[test]
    fn spoken_numbers() {
        assert_eq!(spoken("one hundred nineteen"), Some(119));
        assert_eq!(spoken("twenty-three"), Some(23));
        assert_eq!(spoken("twenty three"), Some(23));
        assert_eq!(spoken("a hundred and five"), Some(105));
        assert_eq!(spoken("one hundred seventy six"), Some(176));
        assert_eq!(spoken("hundred"), Some(100));
        assert_eq!(spoken("sixteen"), Some(16));
        assert_eq!(spoken("forty"), Some(40));
        assert_eq!(spoken("119"), Some(119));
        assert_eq!(spoken("a"), None);
        assert_eq!(spoken("said"), None);
        // Two numbers, not one: "three sixteen" is 3 then 16.
        assert_eq!(spoken("three sixteen"), None);
    }

    #[test]
    fn spoken_references() {
        assert_eq!(refs("turn to John three sixteen please"), [r(43, 3, Some(16), None)]);
        assert_eq!(refs("John chapter three verse sixteen"), [r(43, 3, Some(16), None)]);
        assert_eq!(refs("as John 3:16 says"), [r(43, 3, Some(16), None)]);
        assert_eq!(refs("Romans eight twenty eight"), [r(45, 8, Some(28), None)]);
        assert_eq!(refs("Romans 8 28"), [r(45, 8, Some(28), None)]);
        assert_eq!(refs("Psalm twenty-three"), [r(19, 23, None, None)]);
        assert_eq!(refs("Psalms one hundred nineteen verse a hundred and five"), [r(19, 119, Some(105), None)]);
        assert_eq!(refs("Genesis chapter 1 and verse 1"), [r(1, 1, Some(1), None)]);
        assert_eq!(refs("In John 3, Jesus says"), [r(43, 3, None, None)]);
    }

    #[test]
    fn ranges() {
        assert_eq!(refs("First Corinthians thirteen four through seven"), [r(46, 13, Some(4), Some(7))]);
        assert_eq!(refs("1st Corinthians 13:4-7"), [r(46, 13, Some(4), Some(7))]);
        assert_eq!(refs("John 3 verses four to seven"), [r(43, 3, Some(4), Some(7))]);
        assert_eq!(refs("Romans 8 verses 28 and 29"), [r(45, 8, Some(28), Some(29))]);
        assert_eq!(refs("Matthew 5:3–12"), [r(40, 5, Some(3), Some(12))]);
        // A backwards range is just the first verse.
        assert_eq!(refs("John 3:16 to 1"), [r(43, 3, Some(16), None)]);
    }

    #[test]
    fn ordinal_books() {
        assert_eq!(refs("one John four eight"), [r(62, 4, Some(8), None)]);
        assert_eq!(refs("Two John 6"), [r(63, 1, Some(6), None)]);
        assert_eq!(refs("three John two"), [r(64, 1, Some(2), None)]);
        assert_eq!(refs("second Timothy three sixteen"), [r(55, 3, Some(16), None)]);
        assert_eq!(refs("1 Samuel 17"), [r(9, 17, None, None)]);
        assert_eq!(refs("Jude 3"), [r(65, 1, Some(3), None)]);
        // Known limit: a number word before "John" reads as the book's ordinal.
        assert_eq!(refs("chapter two John three sixteen"), [r(63, 1, Some(3), None)]);
    }

    #[test]
    fn digits_run_together() {
        assert_eq!(refs("John 316"), [r(43, 3, Some(16), None)]);
        assert_eq!(refs("Romans 828 and"), [r(45, 8, Some(28), None)]);
        assert_eq!(refs("Psalm 119105"), [r(19, 119, Some(105), None)]);
        assert_eq!(refs("Mark 2000 years ago"), []);
    }

    #[test]
    fn false_positives() {
        assert_eq!(refs("John said to them"), []);
        assert_eq!(refs("Mark my words"), []);
        assert_eq!(refs("Job was a patient man"), []);
        assert_eq!(refs("Acts of kindness matter"), []);
        assert_eq!(refs("First, John wrote this"), []);
        assert_eq!(refs("We read John. Three people came"), []);
        assert_eq!(refs("John 22"), [], "John has 21 chapters");
    }

    #[test]
    fn a_sermon_transcript() {
        let text = "Good morning church. Open your Bibles to John chapter three verse sixteen. For God so loved \
                    the world. Mark my words, Paul says in Romans 8 28 that all things work together. And in \
                    first Corinthians thirteen four through seven love is patient.";
        assert_eq!(refs(text), [r(43, 3, Some(16), None), r(45, 8, Some(28), None), r(46, 13, Some(4), Some(7))]);
    }

    /// What each reading of a growing text adds, as the queue has it: `loaded` is the loaded passage at each word.
    fn follow(requests: &[&str], loaded: impl Fn(&str) -> Option<Reference>) -> Vec<Reference> {
        let (names, mut transcript, mut previous) = (BookNames::new(&[]), Transcript::default(), String::new());
        // Chapters of 36 verses, Romans 16 chapters.
        let last = |book: u32, chapter: u32| (chapter <= CHAPTERS[book as usize - 1]).then_some(36);
        let mut heard: Vec<Reference> = vec![];
        for request in requests {
            let words: Vec<&str> = request.split(' ').collect();
            for n in 1..=words.len() {
                let current = words[..n].join(" ");
                let loaded = loaded(&format!("{previous} {current}"));
                // Read twice, as a partial result that changes nothing is.
                for _ in 0..2 {
                    for hit in transcript.detect(&previous, &current, loaded.clone(), &names, &last) {
                        if !heard.contains(&hit.reference) {
                            heard.push(hit.reference);
                        }
                    }
                }
            }
            previous = tail(request, 60);
        }
        heard
    }

    #[test]
    fn verses_without_a_book_follow_the_last_reference() {
        let heard = |text: &str| follow(&[text], |_| None);
        let romans = |chapter, start, end| r(45, chapter, Some(start), end);
        assert_eq!(heard("Romans 8 28 says. Now verse 30 tells us"), [romans(8, 28, None), romans(8, 30, None)]);
        assert_eq!(heard("Romans 8 28. Verses eight to ten, then"), [romans(8, 28, None), romans(8, 8, Some(10))]);
        assert_eq!(heard("Romans 8 28 and chapter 5 verse 3 says"), [romans(8, 28, None), romans(5, 3, None)]);
        // A chapter alone is no entry, but the verses after it are in it.
        assert_eq!(heard("Romans 8 28. In chapter five, we read, verse three says"), [romans(8, 28, None), romans(5, 3, None)]);
        assert_eq!(heard("Romans 8. Verse 8 of chapter 5 says"), [r(45, 8, None, None), romans(5, 8, None)]);
        assert_eq!(heard("Romans 8. Verse 8 of this great chapter says"), [r(45, 8, None, None), romans(8, 8, None)]);
        // Left to right, each once, however often it is read again.
        assert_eq!(heard("Romans 8 28 is it. The next verse says so. And the next verse too"), [28, 29, 30].map(|v| romans(8, v, None)));
        assert_eq!(heard("Romans 8 verses 1 to 4. The next verse says"), [romans(8, 1, Some(4)), romans(8, 5, None)]);
        // The last reference wins.
        assert_eq!(heard("Romans 8 28. John 3 16. Verse 17 says"), [romans(8, 28, None), r(43, 3, Some(16), None), r(43, 3, Some(17), None)]);
    }

    #[test]
    fn verses_that_are_not_there_or_of_something_else_are_not_queued() {
        let heard = |text: &str| follow(&[&format!("Romans 8 28. {text}")], |_| None)[1..].to_vec();
        assert_eq!(heard("verse 37 is not there, and the next verse says"), [r(45, 8, Some(29), None)]);
        assert_eq!(heard("chapter 17 verse 1 is not there"), []);
        for text in [
            "In this verse two things stand out to me", "Let us sing verse two of the hymn together now",
            "the first verse one more time", "he read verse after verse to them all", "chapter five is long and good",
            "in the next chapter we see", "Verse by verse. Two of them came home",
        ] {
            assert_eq!(heard(text), [], "{text}");
        }
        // The book said after the verse is the reference.
        assert_eq!(heard("Look at verse 8 of John 3 with me now"), [r(43, 3, None, None)]);
        assert_eq!(heard("Read the verse one John four eight today"), [r(62, 4, Some(8), None)]);
        // Nothing to follow.
        assert_eq!(follow(&["verse 8 says, and the next verse too, in chapter 5 verse 3 there"], |_| None), []);
        // After a whole chapter there is no next verse.
        assert_eq!(follow(&["Romans 8. The next verse says"], |_| None), [r(45, 8, None, None)]);
    }

    #[test]
    fn next_verse_holds_still_across_requests() {
        let requests = [
            "Turn to Romans 8 28 with me. The next verse says whom he did foreknow he also did predestinate",
            "to be conformed to the image of his Son. And the next verse says moreover whom he did predestinate them",
            "he also called and verse 35 asks who shall separate us from the love of Christ",
            "",
            "the next verse says for thy sake we are killed all the day long",
        ];
        assert_eq!(follow(&requests, |_| None), [28, 29, 30, 35, 36].map(|v| r(45, 8, Some(v), None)));
    }

    #[test]
    fn with_nothing_heard_the_loaded_passage_is_the_start() {
        let romans = |verse| r(45, 8, Some(verse), None);
        assert_eq!(follow(&["as verse 30 says to us"], |_| Some(romans(28))), [romans(30)]);
        // The operator loads what was queued: the words already read don't go on from that.
        let loads = |heard: &str| Some(if heard.contains("whom") { romans(29) } else { romans(28) });
        assert_eq!(follow(&["and the next verse says whom he did foreknow", "and the next verse too"], loads), [romans(29), romans(30)]);
        // A passage loaded after the words were said is not what they meant.
        let later = |heard: &str| heard.contains("evening").then(|| romans(28));
        assert_eq!(follow(&["so verse 8 told us this evening and verse 9 as well"], later), [romans(9)]);
        // What is heard goes before what is loaded.
        assert_eq!(follow(&["John 3 16 and then verse 17 says"], |_| Some(romans(28))), [r(43, 3, Some(16), None), r(43, 3, Some(17), None)]);
    }

    #[test]
    fn the_bibles_own_names_count() {
        let books = [Book { number: 43, name: "Juan".into() }, Book { number: 19, name: "Mga Awit".into() }];
        let names = BookNames::new(&books);
        let found: Vec<_> = detect("Juan 3:16 at Mga Awit 23.", &names).into_iter().map(|h| h.reference).collect();
        assert_eq!(found, [r(43, 3, Some(16), None), r(19, 23, None, None)]);
        // Written without its accent, and one psalm of the Psalms.
        let books = [Book { number: 23, name: "Isaías".into() }, Book { number: 19, name: "Salmos".into() }];
        let found: Vec<_> = written("Isaias 53:5; Salmo 23", &BookNames::written(&books), &books).into_iter().map(|h| h.reference).collect();
        assert_eq!(found, [r(23, 53, Some(5), None), r(19, 23, None, None)]);
        let books = [(18, "Jó"), (43, "João"), (62, "1 João")].map(|(number, name)| Book { number, name: name.into() });
        let found: Vec<_> = written("Jo 3:16, Jó 1:1, 1 Jo 4:8", &BookNames::written(&books), &books).into_iter().map(|h| h.reference).collect();
        assert_eq!(found, [r(43, 3, Some(16), None), r(18, 1, Some(1), None), r(62, 4, Some(8), None)]);
    }

    #[test]
    fn a_reference_still_being_said_waits() {
        let names = BookNames::new(&[]);
        assert_eq!(detect("turn to John three", &names), []);
        assert_eq!(detect("turn to John three verse", &names), []);
        assert_eq!(detect("turn to John 3:16 through", &names), []);
        let hits = detect("turn to John three sixteen for", &names);
        assert_eq!(hits.len(), 1);
        assert_eq!(&"turn to John three sixteen for"[hits[0].span.clone()], "John three sixteen");
        // A sentence end: nothing more is coming ("Turn to Psalm 23." and a pause).
        assert_eq!(detect("Turn to Psalm 23.", &names).len(), 1);
        assert_eq!(detect("Romans 828 and?", &names).len(), 1);
    }

    #[test]
    fn snippets_and_tails() {
        let text = "one two three four five six seven John 3:16 eight nine ten eleven twelve";
        let hit = &detect(text, &BookNames::new(&[]))[0];
        assert_eq!(snippet(text, hit.span.clone()), "…two three four five six seven John 3:16 eight nine ten eleven…");
        assert_eq!(snippet("John 3:16.", 0..9), "John 3:16.");
        assert_eq!(tail("short", 10), "short");
        assert_eq!(tail("the quick brown fox jumps", 12), "…fox jumps");
    }

    #[test]
    fn the_same_reference_within_two_minutes_is_one_entry() {
        let mut queue = Queue::default();
        let start = Instant::now();
        let john = r(43, 3, Some(16), None);
        assert!(queue.is_new(&john, start));
        queue.push(john.clone(), false, "John 3:16".into(), "10:00".into(), start);
        assert!(!queue.is_new(&john, start + Duration::from_secs(90)));
        // Heard again at 1:30, so 3:00 is still within its window.
        assert!(!queue.is_new(&john, start + Duration::from_secs(180)));
        assert!(queue.is_new(&r(45, 8, Some(28), None), start + Duration::from_secs(180)));
        assert!(queue.is_new(&john, start + Duration::from_secs(301)));
        queue.push(john.clone(), false, "again".into(), "10:05".into(), start + Duration::from_secs(301));
        assert_eq!(queue.entries.len(), 2);
        assert_eq!(queue.entries[0].snippet, "again", "newest first");
        assert_ne!(queue.entries[0].id, queue.entries[1].id);
    }

    #[test]
    fn only_on_device_languages_are_used() {
        let here = ["en-US", "en-PH", "en_ID", "en-SA"];
        assert_eq!(pick_locale(None, &here), Ok("en-US".into()));
        assert_eq!(pick_locale(Some(""), &here), Ok("en-US".into()));
        assert_eq!(pick_locale(Some("en-ph"), &here), Ok("en-PH".into()));
        assert_eq!(pick_locale(Some("en-ID"), &here), Ok("en_ID".into()));
        // Filipino has no on-device model: refused, never sent to a server or swapped for English.
        assert_eq!(pick_locale(Some("fil-PH"), &here), Err("fil-PH".into()));
        assert_eq!(pick_locale(None, &[]), Err("en-US".into()));
    }

    #[test]
    fn the_saved_microphone_or_the_default() {
        let connected = ["MacBook Pro Microphone".to_string(), "USB Mixer".to_string()];
        assert_eq!(pick_input(None, &connected), Ok(None));
        assert_eq!(pick_input(Some(String::new()), &connected), Ok(None));
        assert_eq!(pick_input(Some("USB Mixer".into()), &connected), Ok(Some("USB Mixer".into())));
        assert_eq!(pick_input(Some("Pulpit".into()), &connected), Err("Pulpit".into()));
    }

    #[test]
    fn contextual_strings_are_capped_and_unique() {
        let phrases = contextual_strings(&[Book { number: 43, name: "JOHN".into() }, Book { number: 43, name: "Juan".into() }]);
        assert_eq!(phrases.len(), 67);
        assert_eq!(phrases[66], "Juan");
        let many: Vec<Book> = (0..80).map(|n| Book { number: n, name: format!("Book {n}") }).collect();
        assert_eq!(contextual_strings(&many).len(), MAX_PHRASES);
    }

    /// Public-domain verses (King James Version) that tests read aloud.
    const KJV: &[(Place, &str)] = &[
        ((1, 1, 1), "In the beginning God created the heaven and the earth."),
        ((19, 23, 1), "The LORD is my shepherd; I shall not want."),
        ((19, 23, 2), "He maketh me to lie down in green pastures: he leadeth me beside the still waters."),
        ((19, 23, 3), "He restoreth my soul: he leadeth me in the paths of righteousness for his name's sake."),
        ((19, 23, 4), "Yea, though I walk through the valley of the shadow of death, I will fear no evil: for thou art with \
                       me; thy rod and thy staff they comfort me."),
        ((20, 3, 5), "Trust in the LORD with all thine heart; and lean not unto thine own understanding."),
        ((23, 40, 31), "But they that wait upon the LORD shall renew their strength; they shall mount up with wings as \
                        eagles; they shall run, and not be weary; and they shall walk, and not faint."),
        ((40, 11, 28), "Come unto me, all ye that labour and are heavy laden, and I will give you rest."),
        ((40, 19, 14), "But Jesus said, Suffer little children, and forbid them not, to come unto me: for of such is the \
                        kingdom of heaven."),
        ((42, 18, 16), "But Jesus called them unto him, and said, Suffer little children to come unto me, and forbid them \
                        not: for of such is the kingdom of God."),
        ((43, 1, 1), "In the beginning was the Word, and the Word was with God, and the Word was God."),
        ((43, 3, 16), "For God so loved the world, that he gave his only begotten Son, that whosoever believeth in him \
                       should not perish, but have everlasting life."),
        ((43, 3, 17), "For God sent not his Son into the world to condemn the world; but that the world through him might \
                       be saved."),
        ((43, 10, 30), "I and my Father are one."),
        ((45, 8, 28), "And we know that all things work together for good to them that love God, to them who are the called \
                       according to his purpose."),
        ((49, 2, 8), "For by grace are ye saved through faith; and that not of yourselves: it is the gift of God:"),
        ((49, 3, 20), "Now unto him that is able to do exceeding abundantly above all that we ask or think, according to \
                       the power that worketh in us,"),
        ((50, 4, 13), "I can do all things through Christ which strengtheneth me."),
        ((65, 1, 24), "Now unto him that is able to keep you from falling, and to present you faultless before the \
                       presence of his glory with exceeding joy,"),
    ];

    /// `KJV` installed twice, as two translations that agree are.
    fn kjv() -> crate::db::Db {
        use crate::bible::{Book, ParsedBible, Verse};
        let verses = KJV.iter().map(|(p, text)| Verse { book: p.0, chapter: p.1, verse: p.2, last: p.2, text: text.to_string() }).collect();
        let books = (1..).zip(STANDARD_BOOKS).map(|(number, name)| Book { number, name: name.to_string() }).collect();
        let bible = ParsedBible { name: "One".into(), copyright: String::new(), books, verses };
        let db = crate::db::Db::open_in_memory().unwrap();
        db.import_bible(&bible).unwrap();
        db.import_bible(&ParsedBible { name: "Two".into(), ..bible }).unwrap();
        db
    }

    /// The queue after `requests` are said, each a word at a time: newest first, (the verse, where its passage ends).
    fn read_aloud(requests: &[&str]) -> Vec<(Place, Option<u32>)> {
        let (db, names, now) = (kjv(), BookNames::new(&[]), Instant::now());
        let (mut transcript, mut queue, mut previous) = (Transcript::default(), Queue::default(), String::new());
        for request in requests {
            let words: Vec<&str> = request.split(' ').collect();
            for n in 1..=words.len() {
                // Read twice, as a partial result that changes nothing is.
                for _ in 0..2 {
                    for hit in transcript.detect(&previous, &words[..n].join(" "), None, &names, &|_, _| Some(36)) {
                        if queue.is_new(&hit.reference, now) {
                            queue.push(hit.reference, false, String::new(), String::new(), now);
                        }
                    }
                    for quote in transcript.quotes(n == words.len(), &db) {
                        if let Some(reference) = queue.quote(&quote.places, now) {
                            queue.push(reference, true, String::new(), String::new(), now);
                        }
                    }
                }
            }
            previous = tail(request, 2000);
        }
        queue.entries.iter().map(|e| ((e.reference.book, e.reference.chapter, e.reference.verse_start.unwrap()), e.reference.verse_end)).collect()
    }

    #[test]
    fn every_verse_is_found_by_its_words() {
        for (place, text) in KJV {
            let said = format!("and so my friends I tell you {} Now think about that tonight", text.to_lowercase());
            assert_eq!(read_aloud(&[&said]), [(*place, None)], "{text}");
        }
    }

    #[test]
    fn everyday_words_quote_nothing() {
        for said in [
            "in the beginning was a small church and in the beginning God was good to this town and to every one of us",
            "I can do all things on my list by Friday and we know that all of us work together for the good of the school",
            "the Lord is my helper and I shall not complain about the waters or the valley or the pastures this week",
            "for God so loved your family that he brought you here and for God so loved mine",
            "now unto him that is able to",
            "come to me after the service all of you that are new and I will give you a book and some coffee",
        ] {
            assert_eq!(read_aloud(&[said]), [], "{said}");
        }
    }

    #[test]
    fn a_quotation_survives_misheard_words_and_a_new_request() {
        let john = [((43, 3, 16), None)];
        assert_eq!(read_aloud(&["for God so loved the word that he gave his only begotten son that whosoever believes in him"]), john);
        assert_eq!(read_aloud(&["he said for God so loved the world", "that he gave his only begotten son amen"]), john);
        assert_eq!(read_aloud(&["for God so loved the world that he gave his", "only begotten son that whosoever believeth"]), john);
    }

    #[test]
    fn verses_with_the_same_words_wait_for_the_word_that_tells() {
        assert_eq!(read_aloud(&["now unto him that is able to keep you from falling"]), [((65, 1, 24), None)]);
        assert_eq!(read_aloud(&["now unto him that is able to do exceeding abundantly above all"]), [((49, 3, 20), None)]);
        // Alike to the end: the first is queued once something else is said.
        let said = "for of such is the kingdom of";
        assert_eq!(read_aloud(&[&format!("suffer little children to come unto me and forbid them not {said} God")]), [((42, 18, 16), None)]);
    }

    #[test]
    fn a_passage_read_aloud_is_one_entry() {
        let psalm = KJV[1..5].iter().map(|v| v.1).collect::<Vec<_>>().join(" ");
        assert_eq!(read_aloud(&[&psalm]), [((19, 23, 1), Some(4))]);
        // Verse 2 left out is in the passage all the same; a verse from elsewhere is not.
        let (one, three, john) = (KJV[1].1, KJV[3].1, KJV[11].1);
        assert_eq!(read_aloud(&[&format!("{one} {three} {john}")]), [((43, 3, 16), None), ((19, 23, 1), Some(3))]);
        // Said again: the same entry.
        assert_eq!(read_aloud(&[john, john]), [((43, 3, 16), None)]);
    }

    #[test]
    fn a_verse_whose_reference_was_heard_is_not_queued_again() {
        assert_eq!(read_aloud(&[&format!("John three sixteen says {}", KJV[11].1)]), [((43, 3, 16), None)]);
        // Read on past the reference: the next verse is a quotation of its own.
        let both = format!("John three sixteen says {} {}", KJV[11].1, KJV[12].1);
        assert_eq!(read_aloud(&[&both]), [((43, 3, 17), None), ((43, 3, 16), None)]);
    }

    #[test]
    fn written_references() {
        let books: Vec<Book> =
            STANDARD_BOOKS.iter().zip(1..).map(|(name, number)| Book { number, name: name.to_string() }).collect();
        let names = BookNames::written(&books);
        let found = |text: &str| -> Vec<String> {
            let label = |hit: &Hit| reference_label(STANDARD_BOOKS[hit.reference.book as usize - 1], &hit.reference);
            written(text, &names, &books).iter().map(label).collect()
        };
        for (text, expected) in [
            ("John 3:16", "John 3:16"),
            ("Psalm 23", "Psalms 23"),
            ("Reading: Rom. 8:28-39 (NIV)", "Romans 8:28–39"),
            ("1 Cor. 13:4-7", "1 Corinthians 13:4–7"),
            ("II Tim 3:16", "2 Timothy 3:16"),
            ("I John 4:7", "1 John 4:7"),
            ("III John 1:4", "3 John 1:4"),
            ("Matt 5.3", "Matthew 5:3"),
            ("John 3:16, 18; 4:2", "John 3:16, 18; 4:2"),
            ("John 3:36–4:2", "John 3:36–4:2"),
            ("Luke 2:1a, 3b", "Luke 2:1, 3"),
            // What follows is no part of it.
            ("John 3:16, 2 things", "John 3:16"),
            ("John 3:16, 18 - Maria", "John 3:16, 18"),
        ] {
            assert_eq!(found(text), [expected], "{text}");
        }
        for none in ["Song 1", "Song", "Opening song 2", "Grace", "we read of John. 3 people came", "Mark my words", ""] {
            assert!(found(none).is_empty(), "{none}: {:?}", found(none));
        }
        assert_eq!(found("Song of Solomon 2:1"), ["Song of Solomon 2:1"]);
        let notes = "God loved the world (John 3:16).\nIn Acts 2 they prayed. Rom. 5:8 says it again; see 1 Pet 2:9.";
        assert_eq!(found(notes), ["John 3:16", "Acts 2", "Romans 5:8", "1 Peter 2:9"]);
        // Spans and letters of any script.
        assert_eq!(written("Señor… Ps. 23:1", &names, &books)[0].span.start, "Señor… ".len());
    }
}
