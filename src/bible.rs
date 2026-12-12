//! Zefania XML bible parsing and verse reference parsing.

use std::borrow::Cow;

use anyhow::{anyhow, bail};
use quick_xml::events::{BytesStart, Event};
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::{Reader, XmlVersion};

#[derive(Clone, Debug, PartialEq)]
pub struct Book {
    /// 1..=66 in the standard Protestant order (Zefania `bnumber`).
    pub number: u32,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Verse {
    pub book: u32,
    pub chapter: u32,
    pub verse: u32,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParsedBible {
    pub name: String,
    pub books: Vec<Book>,
    pub verses: Vec<Verse>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub book: u32,
    pub chapter: u32,
    /// None = whole chapter.
    pub verse_start: Option<u32>,
    /// None = same as verse_start; Some(u32::MAX) = to the end of the chapter ("3:16-").
    pub verse_end: Option<u32>,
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
const ALIASES: &[(&str, u32)] = &[
    ("jdg", 7), ("ps", 19), ("psa", 19), ("psalm", 19), ("sos", 22), ("song", 22),
    ("songofsongs", 22), ("ezk", 26), ("mt", 40), ("mk", 41), ("mrk", 41), ("lk", 42),
    ("1kgs", 11), ("2kgs", 12), ("jn", 43), ("jhn", 43), ("phil", 50), ("php", 50), ("phm", 57), ("phlm", 57), ("jas", 59),
    ("1jn", 62), ("2jn", 63), ("3jn", 64), ("jud", 65), ("rev", 66),
];

/// Accepts UTF-8 (with or without BOM) and any encoding named in the XML declaration.
pub(crate) fn decode(bytes: &[u8]) -> Cow<'_, str> {
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return String::from_utf8_lossy(rest);
    }
    // shortcut: UTF-16 files fall through to lossy UTF-8 and fail as "not Zefania"; sniff the BOM if one shows up.
    if let Ok(Event::Decl(decl)) = Reader::from_reader(bytes).read_event_into(&mut Vec::new())
        && let Some(encoding) = decl.encoder()
    {
        return encoding.decode_without_bom_handling(bytes).0;
    }
    String::from_utf8_lossy(bytes)
}

fn attr(e: &BytesStart, key: &str) -> Option<String> {
    let a = e.attributes().flatten().find(|a| a.key.local_name().as_ref().eq_ignore_ascii_case(key))?;
    Some(a.normalized_value(XmlVersion::Implicit1_0).ok()?.trim().to_string())
}

fn num(e: &BytesStart, key: &str) -> Option<u32> {
    attr(e, key)?.parse().ok()
}

pub fn parse_zefania(bytes: &[u8]) -> anyhow::Result<ParsedBible> {
    let text = decode(bytes);
    let mut reader = Reader::from_str(&text);
    // Some files close tags in a different case than they open them.
    reader.config_mut().check_end_names = false;

    let (mut name, mut title) = (None, String::new());
    let (mut books, mut verses) = (Vec::new(), Vec::new());
    let (mut book, mut chapter) = (0, 0);
    let mut verse: Option<(u32, String)> = None;
    let (mut in_title, mut note_depth) = (false, 0u32);

    loop {
        let event = reader
            .read_event()
            .map_err(|e| anyhow!("invalid XML at byte {}: {e}", reader.error_position()))?;
        let text: Cow<str> = match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let open = matches!(event, Event::Start(_));
                match e.local_name().as_ref().to_ascii_lowercase().as_str() {
                    "xmlbible" => name = attr(e, "biblename").filter(|n| !n.is_empty()),
                    "title" => in_title = open && book == 0,
                    "biblebook" => {
                        book = num(e, "bnumber").unwrap_or(books.len() as u32 + 1);
                        chapter = 0;
                        let name = attr(e, "bname").filter(|n| !n.is_empty()).unwrap_or_else(|| {
                            match (book as usize).checked_sub(1).and_then(|i| STANDARD_BOOKS.get(i)) {
                                Some(n) => n.to_string(),
                                None => format!("Book {book}"),
                            }
                        });
                        books.push(Book { number: book, name });
                    }
                    "chapter" => chapter = num(e, "cnumber").unwrap_or(chapter + 1),
                    "vers" if open => verse = num(e, "vnumber").map(|n| (n, String::new())),
                    "note" if open => note_depth += 1,
                    "br" => {
                        if let Some((_, buf)) = &mut verse {
                            buf.push(' ');
                        }
                    }
                    _ => {}
                }
                continue;
            }
            Event::End(e) => {
                match e.local_name().as_ref().to_ascii_lowercase().as_str() {
                    "vers" => {
                        if let Some((n, raw)) = verse.take() {
                            let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
                            if !text.is_empty() {
                                verses.push(Verse { book, chapter, verse: n, text });
                            }
                        }
                    }
                    "note" => note_depth = note_depth.saturating_sub(1),
                    "title" => in_title = false,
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
        if note_depth > 0 {
        } else if let Some((_, buf)) = &mut verse {
            buf.push_str(&text);
        } else if in_title {
            title.push_str(&text);
        }
    }

    if verses.is_empty() {
        bail!("not a Zefania XML bible: no <BIBLEBOOK>/<CHAPTER>/<VERS> content found");
    }
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = name.or((!title.is_empty()).then_some(title)).unwrap_or_else(|| "Bible".into());
    Ok(ParsedBible { name, books, verses })
}

/// Lowercase, without spaces or dots: "1 Cor." -> "1cor".
fn key(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace() && *c != '.').flat_map(char::to_lowercase).collect()
}

/// Splits off the book part (everything up to the last letter: "1 cor", "song of solomon") and
/// resolves it against `books`. Returns the book number and the rest of the input.
fn resolve_book<'a>(input: &'a str, books: &[Book]) -> Option<(u32, &'a str)> {
    let input = input.trim();
    let split = input.char_indices().rfind(|(_, c)| c.is_alphabetic()).map(|(i, c)| i + c.len_utf8())?;
    let book = key(&input[..split]);

    // Match against the bible's own names and the English ones, limited to books it contains.
    let names = || {
        books.iter().map(|b| (b.number, key(&b.name))).chain(
            STANDARD_BOOKS.iter().zip(1..).filter(|(_, n)| books.iter().any(|b| b.number == *n)).map(|(s, n)| (n, key(s))),
        )
    };
    let number = names()
        .find(|(_, name)| *name == book)
        .map(|(n, _)| n)
        .or_else(|| ALIASES.iter().find(|(a, n)| *a == book && books.iter().any(|b| b.number == *n)).map(|(_, n)| *n))
        .or_else(|| names().filter(|(_, name)| name.starts_with(&book)).map(|(n, _)| n).min())?;
    Some((number, &input[split..]))
}

/// "jn 3:16-18", "1 Cor 13", "Genesis 1:1" -> Reference, matching names/prefixes of `books`.
/// Also "john 3.16", "john 3 16", "matt 1 2 3" (1:2-3), "john 3:16–18" and "john 3:16-" (to the
/// end of the chapter). Everything after a comma is ignored: "john 3:16,18" is just 3:16.
pub fn parse_reference(input: &str, books: &[Book]) -> Option<Reference> {
    let (number, rest) = resolve_book(input, books)?;
    let rest = rest.split(',').next().unwrap_or_default();
    if !rest.chars().all(|c| c.is_ascii_digit() || c.is_whitespace() || ":.-–".contains(c)) {
        return None;
    }

    let nums: Vec<u32> = rest.split(|c: char| !c.is_ascii_digit()).filter(|t| !t.is_empty()).map(str::parse).collect::<Result<_, _>>().ok()?;
    let to_end = rest.trim_end().ends_with(['-', '–']);
    let (chapter, verse_start, verse_end) = match nums[..] {
        [] => (1, None, None),
        [c] => (c, None, None),
        [c, v] => (c, Some(v), to_end.then_some(u32::MAX)),
        [c, v, e] => (c, Some(v), (e > v).then_some(e)),
        _ => return None,
    };
    if chapter == 0 || verse_start == Some(0) {
        return None;
    }
    Some(Reference { book: number, chapter, verse_start, verse_end })
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let b = parse_zefania(SAMPLE.as_bytes()).unwrap();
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
    fn handles_bom_title_and_latin1() {
        let mut bom = b"\xEF\xBB\xBF".to_vec();
        bom.extend(SAMPLE.replace(r#" biblename="Test Bible""#, "").bytes());
        assert_eq!(parse_zefania(&bom).unwrap().name, "Ignored Title");

        let latin1 = b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><XMLBIBLE><BIBLEBOOK bnumber=\"2\"><CHAPTER cnumber=\"1\"><VERS vnumber=\"1\">Caf\xE9 \x93q\x94</VERS></CHAPTER></BIBLEBOOK></XMLBIBLE>";
        let b = parse_zefania(latin1).unwrap();
        assert_eq!((b.name.as_str(), b.books[0].name.as_str()), ("Bible", "Exodus"));
        assert_eq!(b.verses[0].text, "Café \u{201C}q\u{201D}");
    }

    #[test]
    fn rejects_non_zefania() {
        let err = parse_zefania(b"<html><body>hi</body></html>").unwrap_err();
        assert!(err.to_string().contains("not a Zefania"));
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
        assert_eq!(r("john 3:18-16"), Some((43, 3, Some(18), None)));
        for bad in ["", "hello 3:16", "3:16", "john 0", "john 3:16:1:2", "john x3"] {
            assert_eq!(r(bad), None, "{bad}");
        }
        // Only books the bible contains match.
        assert_eq!(parse_reference("gen 1", &books[39..]), None);

        let max = Some(u32::MAX);
        assert_eq!(r("John 3:16-"), Some((43, 3, Some(16), max)));
        assert_eq!(r("John 3:16 -"), Some((43, 3, Some(16), max)));
        assert_eq!(r("John 3:16 –"), Some((43, 3, Some(16), max)));
        assert_eq!(r("John 3-"), Some((43, 3, None, None)));
        assert_eq!(r("Matt 1 2 3"), Some((40, 1, Some(2), Some(3))));
        assert_eq!(r("John 3:16–18"), Some((43, 3, Some(16), Some(18))));
        assert_eq!(r("John 3.16"), Some((43, 3, Some(16), None)));
        assert_eq!(r("John 3:16,18"), Some((43, 3, Some(16), None)));
        assert_eq!(r("John 3:16-18, 20"), Some((43, 3, Some(16), Some(18))));
        assert_eq!(r("John 3:16-16"), Some((43, 3, Some(16), None)));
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

        // Prefers the sentence end near the middle over the exact midpoint.
        let text = "In the beginning God created the heaven. And the earth was without form and void.";
        assert_eq!(split_text(text, 50), vec!["In the beginning God created the heaven.", "And the earth was without form and void."]);

        // Comma beats a plain space; with neither in the window, the nearest space wins.
        assert_eq!(split_text("aaaa bbbb, cccc dddd eeee", 15), vec!["aaaa bbbb,", "cccc dddd eeee"]);
        assert_eq!(split_text("aaaa bbbb cccc dddd", 10), vec!["aaaa bbbb", "cccc dddd"]);

        // Never inside a word, even far from the target; a single word stays whole.
        assert_eq!(split_text("a bbbbbbbbbbbbbbbbbbbb", 12), vec!["a", "bbbbbbbbbbbbbbbbbbbb"]);
        assert_eq!(split_text("abcdefghij", 3), vec!["abcdefghij"]);

        // Non-ASCII is cut on chars, and long text gets balanced parts.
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
