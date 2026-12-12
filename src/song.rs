//! Song lyrics -> projectable slides.

#[derive(Clone, Debug, PartialEq)]
pub struct Slide {
    /// Section name from the nearest `[Section]` marker above, e.g. "Verse 1"; empty if none.
    pub label: String,
    pub text: String,
}

/// Section types, for colours and jump hotkeys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionKind {
    Verse,
    Chorus,
    PreChorus,
    Bridge,
    Tag,
    Intro,
    Ending,
    Other,
}

/// "Verse 2" -> (Verse, Some(2)); "Chorus" -> (Chorus, None); "Pre-Chorus" -> (PreChorus, None).
/// Case-insensitive; spaces, hyphens and dots are ignored, so "V2", "verse2" and "Verse 2" agree.
pub fn section_kind(label: &str) -> (SectionKind, Option<u32>) {
    let s: String =
        label.chars().filter(|c| !c.is_whitespace() && !matches!(c, '-' | '.')).flat_map(char::to_lowercase).collect();
    let word = s.trim_end_matches(|c: char| c.is_ascii_digit());
    let number = s[word.len()..].parse().ok();
    use SectionKind::*;
    let kind = match word {
        "verse" | "v" => Verse,
        "chorus" | "refrain" | "c" => Chorus,
        "prechorus" | "pre" | "pc" | "p" => PreChorus,
        "bridge" | "b" => Bridge,
        "tag" | "t" => Tag,
        "intro" | "i" => Intro,
        "ending" | "end" | "outro" | "e" | "o" => Ending,
        _ => Other,
    };
    (kind, number)
}

/// Problems with an arrangement, for the editor: `Unknown section "B2"` for tokens that match
/// nothing, then `"Bridge" isn't in the order` for labelled sections it never uses.
pub fn arrangement_problems(lyrics: &str, arrangement: &str) -> Vec<String> {
    if arrangement.trim().is_empty() {
        return vec![];
    }
    let doc = parse_document(lyrics);
    let resolved = resolve(&doc, arrangement);
    let mut used: Vec<String> = resolved.iter().filter_map(|(_, s)| s.map(|s| norm(&s[0].label))).collect();
    let mut problems: Vec<String> = Vec::new();
    for (token, _) in resolved.iter().filter(|(_, s)| s.is_none()) {
        let p = format!("Unknown section \"{token}\"");
        if !problems.contains(&p) {
            problems.push(p);
        }
    }
    for section in doc.chunk_by(|a, b| a.label == b.label) {
        let (label, key) = (&section[0].label, norm(&section[0].label));
        // A label written out twice (e.g. a repeated [Chorus]) counts as used if either copy is.
        if !label.is_empty() && !used.contains(&key) {
            problems.push(format!("\"{label}\" isn't in the order"));
            used.push(key);
        }
    }
    problems
}

/// Slides in `arrangement` order ("V1 C V2 C B C"; empty = document order), with any slide
/// longer than `max_lines` split into evenly sized slides (0 = no limit).
pub fn parse_slides(lyrics: &str, arrangement: &str, max_lines: usize) -> Vec<Slide> {
    let doc = parse_document(lyrics);
    let ordered: Vec<Slide> = if arrangement.trim().is_empty() {
        doc
    } else {
        resolve(&doc, arrangement).into_iter().flat_map(|(_, s)| s.unwrap_or_default()).cloned().collect()
    };
    ordered.into_iter().flat_map(|s| split(s, max_lines)).collect()
}

/// Lowercase with whitespace removed, for exact label matching.
fn norm(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect()
}

/// Tokens split on whitespace and commas; a bare number joins the word before it, so
/// "Verse 1, Chorus" is ["Verse 1", "Chorus"].
fn tokens(arrangement: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in arrangement.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()) {
        match out.last_mut() {
            Some(prev) if t.bytes().all(|b| b.is_ascii_digit()) && !prev.ends_with(|c: char| c.is_ascii_digit()) => {
                prev.push(' ');
                prev.push_str(t);
            }
            _ => out.push(t.to_string()),
        }
    }
    out
}

/// Each arrangement token with the section (consecutive slides under one label) it names, if any.
pub(crate) fn resolve<'a>(slides: &'a [Slide], arrangement: &str) -> Vec<(String, Option<&'a [Slide]>)> {
    let sections: Vec<&[Slide]> = slides.chunk_by(|a, b| a.label == b.label).collect();
    tokens(arrangement)
        .into_iter()
        .map(|t| {
            let key = norm(&t);
            let (kind, number) = section_kind(&t);
            let exact = sections.iter().find(|s| norm(&s[0].label) == key);
            let by_kind = || {
                sections.iter().find(|s| {
                    let (k, n) = section_kind(&s[0].label);
                    kind != SectionKind::Other && k == kind && (number.is_none() || n == number)
                })
            };
            let found = exact.or_else(by_kind).copied();
            (t, found)
        })
        .collect()
}

/// Splits a slide of n > max lines into ceil(n / max) slides, larger ones first: 5 by 4 -> 3 + 2.
fn split(slide: Slide, max: usize) -> Vec<Slide> {
    let lines: Vec<&str> = slide.text.lines().collect();
    if max == 0 || lines.len() <= max {
        return vec![slide];
    }
    let k = lines.len().div_ceil(max);
    let (base, extra) = (lines.len() / k, lines.len() % k);
    let mut rest = &lines[..];
    (0..k)
        .map(|i| {
            let (chunk, tail) = rest.split_at(base + usize::from(i < extra));
            rest = tail;
            Slide { label: slide.label.clone(), text: chunk.join("\n") }
        })
        .collect()
}

/// `[Name]` on its own line starts a section; blank lines split slides within a section.
pub(crate) fn parse_document(lyrics: &str) -> Vec<Slide> {
    let mut slides = Vec::new();
    let mut label = String::new();
    let mut lines: Vec<&str> = Vec::new();
    let mut flush = |label: &str, lines: &mut Vec<&str>| {
        let text = lines.join("\n");
        let text = text.trim();
        if !text.is_empty() {
            slides.push(Slide { label: label.to_string(), text: text.to_string() });
        }
        lines.clear();
    };
    // `lines()` already strips a trailing '\r'.
    for line in lyrics.lines() {
        let t = line.trim();
        if let Some(name) = t.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            flush(&label, &mut lines);
            label = name.trim().to_string();
        } else if t.is_empty() {
            flush(&label, &mut lines);
        } else {
            lines.push(line.trim_end());
        }
    }
    flush(&label, &mut lines);
    slides
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(label: &str, text: &str) -> Slide {
        Slide { label: label.into(), text: text.into() }
    }

    #[test]
    fn no_markers() {
        assert_eq!(
            parse_document("Amazing grace  \nhow sweet\n\nI once was lost"),
            vec![s("", "Amazing grace\nhow sweet"), s("", "I once was lost")]
        );
    }

    #[test]
    fn markers_with_multiple_slides() {
        let lyrics = "intro line\r\n[Verse 1]\r\na\r\nb\r\n\r\nc\r\n[ Chorus ]\r\nd\r\n";
        assert_eq!(
            parse_document(lyrics),
            vec![s("", "intro line"), s("Verse 1", "a\nb"), s("Verse 1", "c"), s("Chorus", "d")]
        );
    }

    #[test]
    fn consecutive_blank_lines() {
        assert_eq!(parse_document("\n\na\n\n\n  \n\nb\n\n"), vec![s("", "a"), s("", "b")]);
    }

    #[test]
    fn empty_input() {
        assert!(parse_document("").is_empty());
        assert!(parse_document("\r\n  \n").is_empty());
    }

    #[test]
    fn marker_without_text() {
        assert_eq!(parse_document("[Intro]\n\n[Verse]\nx"), vec![s("Verse", "x")]);
        assert!(parse_document("[Outro]").is_empty());
    }
    #[test]
    fn section_kinds() {
        use SectionKind::*;
        for (label, want) in [
            ("Verse 2", (Verse, Some(2))),
            ("verse2", (Verse, Some(2))),
            ("V2", (Verse, Some(2))),
            ("v", (Verse, None)),
            ("Chorus", (Chorus, None)),
            ("REFRAIN 3", (Chorus, Some(3))),
            ("C1", (Chorus, Some(1))),
            ("Pre-Chorus", (PreChorus, None)),
            ("prechorus 2", (PreChorus, Some(2))),
            ("Pre", (PreChorus, None)),
            ("PC", (PreChorus, None)),
            ("p1", (PreChorus, Some(1))),
            ("Bridge", (Bridge, None)),
            ("b 2", (Bridge, Some(2))),
            ("Tag", (Tag, None)),
            ("T", (Tag, None)),
            ("Intro", (Intro, None)),
            ("i", (Intro, None)),
            ("Ending", (Ending, None)),
            ("End", (Ending, None)),
            ("Outro", (Ending, None)),
            ("E", (Ending, None)),
            ("o.", (Ending, None)),
            ("Vamp", (Other, None)),
            ("Verses", (Other, None)),
            ("cv", (Other, None)),
            ("", (Other, None)),
        ] {
            assert_eq!(section_kind(label), want, "{label:?}");
        }
    }

    const SONG: &str = "[Verse 1]\nv1\n[Chorus]\nc1\n\nc2\n[Verse 2]\nv2\n[Bridge]\nb";

    fn texts(slides: Vec<Slide>) -> Vec<String> {
        slides.into_iter().map(|s| s.text).collect()
    }

    #[test]
    fn arrangement_order() {
        assert_eq!(texts(parse_slides(SONG, "", 0)), ["v1", "c1", "c2", "v2", "b"]);
        assert_eq!(texts(parse_slides(SONG, "  ", 0)), ["v1", "c1", "c2", "v2", "b"]);
        // Repeats, abbreviations, unknown tokens skipped, unmentioned sections omitted.
        assert_eq!(texts(parse_slides(SONG, "V1 C V2, c X9 C", 0)), ["v1", "c1", "c2", "v2", "c1", "c2", "c1", "c2"]);
        // Full names with a space before the number, comma separated.
        assert_eq!(texts(parse_slides(SONG, "Verse 2, Bridge,Verse 1", 0)), ["v2", "b", "v1"]);
        assert_eq!(texts(parse_slides(SONG, "verse2 BRIDGE", 0)), ["v2", "b"]);
        // A token without a number takes the first section of that kind; "V" -> Verse 1.
        assert_eq!(texts(parse_slides(SONG, "V", 0)), ["v1"]);
        assert!(parse_slides(SONG, "Z Q", 0).is_empty());
        // Labels keep their original text.
        assert_eq!(parse_slides(SONG, "B", 0), vec![s("Bridge", "b")]);
    }

    #[test]
    fn arrangement_exact_label_beats_kind() {
        // "C" is an exact label here, so it wins over "Chorus 1".
        let lyrics = "[Chorus 1]\nfirst\n[C]\nexact\n[Chorus 2]\nsecond";
        assert_eq!(texts(parse_slides(lyrics, "C", 0)), ["exact"]);
        assert_eq!(texts(parse_slides(lyrics, "C2 Chorus1", 0)), ["second", "first"]);
        // Numbered sections only: a bare kind matches the first, a missing number matches nothing.
        let lyrics = "[Chorus 1]\na\n[Chorus 2]\nb";
        assert_eq!(texts(parse_slides(lyrics, "Chorus C3", 0)), ["a"]);
    }

    #[test]
    fn max_lines_split() {
        let lines = |n: usize| (1..=n).map(|i| i.to_string()).collect::<Vec<_>>().join("\n");
        let counts = |n: usize, max: usize| -> Vec<usize> {
            parse_slides(&format!("[Verse]\n{}", lines(n)), "", max).iter().map(|s| s.text.lines().count()).collect()
        };
        assert_eq!(counts(4, 4), [4]);
        assert_eq!(counts(5, 4), [3, 2]);
        assert_eq!(counts(6, 4), [3, 3]);
        assert_eq!(counts(9, 4), [3, 3, 3]);
        assert_eq!(counts(7, 2), [2, 2, 2, 1]);
        assert_eq!(counts(9, 0), [9]);
        assert_eq!(
            parse_slides("[Verse]\na\nb\nc\n\nd", "", 2),
            vec![s("Verse", "a\nb"), s("Verse", "c"), s("Verse", "d")]
        );
        // Splitting applies after arrangement.
        assert_eq!(texts(parse_slides("[C]\na\nb\nc\n[V]\nv", "C V C", 2)), ["a\nb", "c", "v", "a\nb", "c"]);
    }

    #[test]
    fn problems() {
        assert!(arrangement_problems(SONG, "").is_empty());
        assert!(arrangement_problems(SONG, "V1 C V2 C B C").is_empty());
        assert_eq!(
            arrangement_problems(SONG, "V1 C X9 V1 X9"),
            ["Unknown section \"X9\"", "\"Verse 2\" isn't in the order", "\"Bridge\" isn't in the order"]
        );
        // Unlabelled text never counts as missing; a label written twice is used if either copy is.
        assert!(arrangement_problems("intro\n[Chorus]\na\n[V]\nb\n[Chorus]\nc", "C V").is_empty());
        assert_eq!(arrangement_problems("", "Verse 1"), ["Unknown section \"Verse 1\""]);
    }
}
