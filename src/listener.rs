//! Sermon Listener detection: Bible references in what the speech recognizer heard ("John three
//! sixteen", "First Corinthians 13:4-7") and the queue the operator loads them from. Pure and
//! tested; the speech session and the Listen tab are in `operator/listener.rs`. Nothing here is stored: the queue lives in memory for the session.
use crate::bible::{ALIASES, Book, Reference, STANDARD_BOOKS};
use std::collections::HashMap;
use std::ops::Range;
use std::time::{Duration, Instant};

/// Settings key of the language listened in, a BCP 47 tag such as "en-US".
pub const LOCALE_SETTING: &str = "listener_locale";
/// The language listened in until another is chosen.
pub const DEFAULT_LOCALE: &str = "en-US";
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

/// Words, digit runs, ":" and dashes of `text`; other punctuation only separates.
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
            let word = text[at..end].to_lowercase();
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
    Some((Reference { book, chapter, verse_start: verse, verse_end }, i))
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
        Reference { book: from.book, chapter, verse_start: Some(start), verse_end: end }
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
                None => return Some((Relative::Chapter(Reference { book: from.book, chapter, verse_start: None, verse_end: None }), after)),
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
pub fn detect(text: &str, names: &BookNames) -> Vec<Hit> {
    let t = tokens(text);
    detect_in(text, &t, t.len(), names, &mut None, None, &|_, _| None)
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

/// A heard reference in the queue.
pub struct Entry {
    pub id: u64,
    pub reference: Reference,
    /// What was heard around it.
    pub snippet: String,
    /// When it was first heard, as the clock showed it.
    pub clock: String,
    /// The verse text, and the Bible it was read from; filled in by the panel.
    pub text: Option<(i64, String)>,
    /// Last time the reference was heard: hearing it again within `SAME_REFERENCE` refreshes it.
    seen: Instant,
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

    pub fn push(&mut self, reference: Reference, snippet: String, clock: String, now: Instant) {
        self.next_id += 1;
        let entry = Entry { id: self.next_id, reference, snippet, clock, text: None, seen: now };
        self.entries.insert(0, entry);
        self.entries.truncate(MAX_ENTRIES);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(book: u32, chapter: u32, verse_start: Option<u32>, verse_end: Option<u32>) -> Reference {
        Reference { book, chapter, verse_start, verse_end }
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
        queue.push(john.clone(), "John 3:16".into(), "10:00".into(), start);
        assert!(!queue.is_new(&john, start + Duration::from_secs(90)));
        // Heard again at 1:30, so 3:00 is still within its window.
        assert!(!queue.is_new(&john, start + Duration::from_secs(180)));
        assert!(queue.is_new(&r(45, 8, Some(28), None), start + Duration::from_secs(180)));
        assert!(queue.is_new(&john, start + Duration::from_secs(301)));
        queue.push(john.clone(), "again".into(), "10:05".into(), start + Duration::from_secs(301));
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
    fn contextual_strings_are_capped_and_unique() {
        let phrases = contextual_strings(&[Book { number: 43, name: "JOHN".into() }, Book { number: 43, name: "Juan".into() }]);
        assert_eq!(phrases.len(), 67);
        assert_eq!(phrases[66], "Juan");
        let many: Vec<Book> = (0..80).map(|n| Book { number: n, name: format!("Book {n}") }).collect();
        assert_eq!(contextual_strings(&many).len(), MAX_PHRASES);
    }
}
