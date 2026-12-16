//! Song lyrics -> projectable slides.
use crate::chords;
use crate::output::SECONDARY;
use std::borrow::Cow;

#[derive(Clone, Debug, PartialEq)]
pub struct Slide {
    /// Section name from the nearest `[Section]` marker above, e.g. "Verse 1"; empty if none.
    pub label: String,
    /// What the audience sees: no chords, no chord-only lines; a translation's lines as `SECONDARY`
    /// lines under the lines they translate.
    pub text: String,
    /// The same lines with their chords and chord-only lines, for the stage; equal to `text` when
    /// the slide has no chords.
    pub chords: String,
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
        let p = t!("Unknown section \"%{section}\"", section = token).into_owned();
        if !problems.contains(&p) {
            problems.push(p);
        }
    }
    for section in doc.chunk_by(|a, b| a.label == b.label) {
        let (label, key) = (&section[0].label, norm(&section[0].label));
        // A label written out twice (e.g. a repeated [Chorus]) counts as used if either copy is.
        if !label.is_empty() && !used.contains(&key) {
            problems.push(t!("\"%{section}\" isn't in the order", section = label).into_owned());
            used.push(key);
        }
    }
    problems
}

/// Slides in `arrangement` order ("V1 C V2 C B C"; empty = document order), with any slide
/// longer than `max_lines` split into evenly sized slides (0 = no limit).
pub fn parse_slides(lyrics: &str, arrangement: &str, max_lines: usize) -> Vec<Slide> {
    translated_slides(lyrics, "", arrangement, max_lines)
}

/// `parse_slides` with the lines of `translation` (same `[Section]` markers) under the lines they
/// translate (`pair`). Lines per slide count a line and its translation as one.
pub fn translated_slides(lyrics: &str, translation: &str, arrangement: &str, max_lines: usize) -> Vec<Slide> {
    let doc = pair(parse_document(lyrics), translation);
    arranged(doc, arrangement).into_iter().flat_map(|s| split(s, max_lines)).collect()
}

/// The song as the band plays it, for a printed chord sheet: `parse_slides` unsplit, and its slides of nothing but
/// chord-only lines (an intro) too, with no text.
pub fn played_slides(lyrics: &str, arrangement: &str) -> Vec<Slide> {
    arranged(document(lyrics, true), arrangement)
}

/// `doc`'s sections in `arrangement` order; empty = as they are.
fn arranged(doc: Vec<Slide>, arrangement: &str) -> Vec<Slide> {
    if arrangement.trim().is_empty() {
        return doc;
    }
    resolve(&doc, arrangement).into_iter().flat_map(|(_, s)| s.unwrap_or_default()).cloned().collect()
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
    // Each section with its label's `norm` and `section_kind`, worked out once.
    let sections: Vec<_> = slides
        .chunk_by(|a, b| a.label == b.label)
        .map(|s| (s, norm(&s[0].label), section_kind(&s[0].label)))
        .collect();
    tokens(arrangement)
        .into_iter()
        .map(|t| {
            let key = norm(&t);
            let (kind, number) = section_kind(&t);
            let exact = sections.iter().find(|s| s.1 == key);
            let by_kind = || {
                sections.iter().find(|&&(_, _, (k, n))| {
                    kind != SectionKind::Other && k == kind && (number.is_none() || n == number)
                })
            };
            let found = exact.or_else(by_kind).map(|s| s.0);
            (t, found)
        })
        .collect()
}

/// Each line of `doc`'s sections followed by the line at the same position in the translation's
/// section of the same label (spaces and case ignored), as a `SECONDARY` line; blank lines in the
/// translation don't count. A section the translation lacks, or lines past its end, stay alone; a
/// label written twice in either starts from the translation's first section of that label.
fn pair(doc: Vec<Slide>, translation: &str) -> Vec<Slide> {
    let translated = parse_document(translation);
    if translated.is_empty() {
        return doc;
    }
    let sections: Vec<(String, Vec<&str>)> = translated
        .chunk_by(|a, b| a.label == b.label)
        .map(|s| (norm(&s[0].label), s.iter().flat_map(|slide| slide.text.lines()).collect()))
        .collect();
    let mut out = Vec::with_capacity(doc.len());
    for section in doc.chunk_by(|a, b| a.label == b.label) {
        let key = norm(&section[0].label);
        let lines = sections.iter().find(|s| s.0 == key).map_or(&[][..], |s| &s.1[..]);
        let mut at = 0;
        for slide in section {
            let mut text = String::new();
            for line in slide.text.lines() {
                text += if text.is_empty() { "" } else { "\n" };
                text += line;
                if let Some(t) = lines.get(at) {
                    text.push('\n');
                    text.push(SECONDARY);
                    text += t;
                }
                at += 1;
            }
            out.push(Slide { text, label: slide.label.clone(), chords: slide.chords.clone() });
        }
    }
    out
}

/// Splits a slide of n > max lines into ceil(n / max) slides, larger ones first: 5 by 4 -> 3 + 2.
/// Only sung lines count; a chord-only line goes with the sung line after it (the last at the end),
/// a translation's line with the line above it.
fn split(slide: Slide, max: usize) -> Vec<Slide> {
    // Counted before any copying: most slides need no split. A first line counts even as a translation's.
    let count = slide.text.lines().enumerate().filter(|(i, l)| *i == 0 || !l.starts_with(SECONDARY)).count();
    if max == 0 || count <= max {
        return vec![slide];
    }
    let mut lines: Vec<String> = Vec::new();
    for line in slide.text.lines() {
        match lines.last_mut() {
            Some(last) if line.starts_with(SECONDARY) => *last += &format!("\n{line}"),
            _ => lines.push(line.to_string()),
        }
    }
    // Each line of `chords` with the index of the sung line it belongs to.
    let mut sung = 0;
    let chord_lines: Vec<(usize, &str)> = slide
        .chords
        .lines()
        .map(|l| {
            let ix = sung.min(lines.len() - 1);
            sung += usize::from(!chords::is_chord_line(l));
            (ix, l)
        })
        .collect();
    let k = lines.len().div_ceil(max);
    let (base, extra) = (lines.len() / k, lines.len() % k);
    let (mut rest, mut start) = (&lines[..], 0);
    (0..k)
        .map(|i| {
            let (chunk, tail) = rest.split_at(base + usize::from(i < extra));
            let range = start..start + chunk.len();
            (rest, start) = (tail, range.end);
            let with_chords: Vec<&str> = chord_lines.iter().filter(|(ix, _)| range.contains(ix)).map(|l| l.1).collect();
            Slide { label: slide.label.clone(), text: chunk.join("\n"), chords: with_chords.join("\n") }
        })
        .collect()
}

/// `s.trim()`, reusing `s` when that is all of it.
fn trimmed(s: String) -> String {
    if s.trim().len() == s.len() { s } else { s.trim().to_string() }
}

/// `[Name]` on its own line starts a section; blank lines split slides within a section. Chords
/// stay in `Slide::chords` only; a slide of nothing but chord-only lines has no text and is left out.
pub(crate) fn parse_document(lyrics: &str) -> Vec<Slide> {
    document(lyrics, false)
}

/// `parse_document`, with the slides of nothing but chord-only lines when `played`.
fn document(lyrics: &str, played: bool) -> Vec<Slide> {
    let mut slides = Vec::new();
    let mut label = String::new();
    let mut lines: Vec<&str> = Vec::new();
    let mut flush = |label: &str, lines: &mut Vec<&str>| {
        let (mut text, mut chorded) = (String::new(), false);
        for line in lines.iter() {
            let Some(sung) = chords::sung(line) else {
                chorded = true;
                continue;
            };
            chorded |= matches!(sung, Cow::Owned(_));
            text += if text.is_empty() { "" } else { "\n" };
            text += &sung;
        }
        let text = trimmed(text);
        if !text.is_empty() || (played && chorded) {
            // Without chords the lines are the text's.
            let chords = if chorded { trimmed(lines.join("\n")) } else { text.clone() };
            slides.push(Slide { label: label.to_string(), text, chords });
        }
        lines.clear();
    };
    // `lines()` already strips a trailing '\r'.
    for line in lyrics.lines() {
        let t = line.trim();
        if chords::is_section(t) {
            flush(&label, &mut lines);
            label = t[1..t.len() - 1].trim().to_string();
        } else if t.is_empty() {
            flush(&label, &mut lines);
        } else {
            lines.push(line.trim_end());
        }
    }
    flush(&label, &mut lines);
    slides
}

/// The line of `lyrics` (from 0) where `slide` starts, for the editor's cursor: where its section has the slide's lines,
/// else its first one, else its `[Section]` marker. The top when the lyrics have none of them.
pub fn line_of(lyrics: &str, slide: &Slide) -> usize {
    let words: Vec<&str> = slide.text.lines().filter(|l| !l.starts_with(SECONDARY)).map(str::trim).collect();
    let key = norm(&slide.label);
    let (mut here, mut marker) = (key.is_empty(), None);
    // The section's sung lines, each with its line in the lyrics. A label may be written twice.
    let mut lines: Vec<(usize, Cow<'_, str>)> = Vec::new();
    for (ix, line) in lyrics.lines().enumerate() {
        let t = line.trim();
        if chords::is_section(t) {
            here = norm(&t[1..t.len() - 1]) == key;
            marker = marker.or(here.then_some(ix));
        } else if here && !t.is_empty() {
            lines.extend(chords::sung(t).map(|sung| (ix, sung)));
        }
    }
    let starts = |n: usize| {
        (0..lines.len()).find(|&i| lines[i..].iter().map(|l| l.1.trim()).take(n).eq(words.iter().copied().take(n)))
    };
    let found = if words.is_empty() { None } else { starts(words.len()).or_else(|| starts(1)) };
    found.map(|i| lines[i].0).or(marker).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(label: &str, text: &str) -> Slide {
        Slide { label: label.into(), text: text.into(), chords: text.into() }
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
    fn a_slide_is_found_in_the_lyrics() {
        let lyrics = "[Verse 1]\n[G]Holy [C]holy\nLord\n\n[G] [C]\nHoly holy\nis the one\nwho was\nand is\n\n\
                      [ chorus ]\nsing\n[Verse 2]\nHoly holy\n[Bridge]\n[Chorus]\nsing\nloud";
        let at = |slide: &Slide| line_of(lyrics, slide);
        // As the output has them: a repeated section, chords, a translation, two lines per slide.
        let slides = translated_slides(lyrics, "[Verse 1]\nSanto", "V1 V2 C V1", 2);
        assert_eq!(slides.iter().map(|s| s.text.lines().next().unwrap()).collect::<Vec<_>>(), [
            "Holy holy", "Holy holy", "who was", "Holy holy", "sing", "Holy holy", "Holy holy", "who was"
        ]);
        assert_eq!(slides.iter().map(at).collect::<Vec<_>>(), [1, 5, 7, 13, 11, 1, 5, 7]);
        // The second of two sections under one label.
        assert_eq!(at(&s("Chorus", "sing\nloud")), 16);
        // A line changed since: the first line, else the section, else the top.
        assert_eq!(at(&s("Chorus", "sing\nsoftly")), 11);
        assert_eq!(at(&s("Bridge", "gone")), 14);
        assert_eq!(at(&s("Tag", "gone")), 0);
        assert_eq!(line_of("Amazing\n\nlost", &s("", "lost")), 2);
        assert_eq!(line_of("", &s("", "")), 0);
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
    fn chords_stay_off_the_audience_text() {
        let lyrics = "[Verse 1]\n[G] [C] [G] [D]\n[G]Amazing [G7]grace, how [C]sweet the [G]sound\nThat saved a glo[D]ry\n\n\
                      [C]\n[F]Chorus [x] line\n[F] [C]";
        let slides = parse_slides(lyrics, "", 0);
        assert_eq!(texts(slides.clone()), ["Amazing grace, how sweet the sound\nThat saved a glory", "Chorus [x] line"]);
        assert_eq!(slides[0].chords, "[G] [C] [G] [D]\n[G]Amazing [G7]grace, how [C]sweet the [G]sound\nThat saved a glo[D]ry");
        // `[C]` alone is a section, as before; a chord-only line at the end stays with its slide.
        assert_eq!((slides[1].label.as_str(), slides[1].chords.as_str()), ("C", "[F]Chorus [x] line\n[F] [C]"));
        // A section of chords only makes no slide.
        assert!(parse_slides("[Intro]\n[G] [C]\n[D] [G]", "", 0).is_empty());
        // The band's sheet has it, in its place in the order.
        let played = played_slides("[V]\n[G]a\n[Intro]\n[G] [C]\n[D] [G]", "I V");
        assert_eq!(played.iter().map(|s| s.chords.as_str()).collect::<Vec<_>>(), ["[G] [C]\n[D] [G]", "[G]a"]);
        assert_eq!((played[0].label.as_str(), played[0].text.as_str()), ("Intro", ""));
        // A line starting and ending with a chord is sung, not a section.
        let sung = Slide { chords: "[G]Amazing grace[C]".into(), ..s("", "Amazing grace") };
        assert_eq!(parse_slides("[G]Amazing grace[C]", "", 0), [sung]);
    }

    #[test]
    fn lines_per_slide_count_only_sung_lines() {
        let lyrics = "[G] [C]\n[G]one\ntwo\n[D] [G]\nth[C]ree\nfour\n[G] [D]";
        let slides = parse_slides(lyrics, "", 2);
        assert_eq!(texts(slides.clone()), ["one\ntwo", "three\nfour"]);
        let chords: Vec<&str> = slides.iter().map(|s| s.chords.as_str()).collect();
        assert_eq!(chords, ["[G] [C]\n[G]one\ntwo", "[D] [G]\nth[C]ree\nfour\n[G] [D]"]);
        assert_eq!(parse_slides(lyrics, "", 4).len(), 1);
    }

    #[test]
    fn songs_without_chords_are_unchanged() {
        // Lyrics with brackets that aren't chords, `[C]` as a section and every fixture above: each
        // slide's chord text is its text, and the text is what these tests expected before chords.
        let fixtures = [
            SONG,
            "intro line\r\n[Verse 1]\r\na\r\nb\r\n\r\nc\r\n[ Chorus ]\r\nd\r\n",
            "[Chorus 1]\nfirst\n[C]\nexact\n[Chorus 2]\nsecond",
            "[C]\na\nb\nc\n[V]\nv",
            "Amazing grace  \nhow sweet [x]\n\n  I once [was] lost\n[Bridge] [x2]\nla",
        ];
        for lyrics in fixtures {
            for max in [0, 1, 2, 4] {
                for slide in parse_slides(lyrics, "", max) {
                    assert_eq!(slide.chords, slide.text, "{lyrics:?} by {max}");
                }
            }
        }
        assert_eq!(
            parse_document(fixtures[4]),
            vec![s("", "Amazing grace\nhow sweet [x]"), s("", "I once [was] lost"), s("Bridge] [x2", "la")]
        );
        assert_eq!(texts(parse_slides(fixtures[3], "C V C", 2)), ["a\nb", "c", "v", "a\nb", "c"]);
    }

    #[test]
    fn translation_lines_pair_by_position_within_sections() {
        let lyrics = "[Verse 1]\na\nb\n\nc\n[Chorus]\nd\ne\n[Bridge]\nf";
        // Its own blank lines and chords don't count; a section the song lacks is ignored.
        let translation = "[verse 1]\n[G]A[C]a\n\nB\n[D] [G]\nC\nextra\n[Chorus]\nD\n[Tag]\nT";
        let m = SECONDARY;
        let slides = translated_slides(lyrics, translation, "", 0);
        assert_eq!(texts(slides.clone()), [format!("a\n{m}Aa\nb\n{m}B"), format!("c\n{m}C"), format!("d\n{m}D\ne"), "f".into()]);
        // The stage's chord text is the original's alone.
        assert_eq!(slides[0].chords, "a\nb");
        // Lines per slide count pairs; repeats in the order keep theirs.
        let by_one = texts(translated_slides(lyrics, translation, "C C", 1));
        assert_eq!(by_one, [format!("d\n{m}D"), "e".into(), format!("d\n{m}D"), "e".into()]);
        // A section written out twice pairs from the translation's start each time.
        assert_eq!(texts(translated_slides("[C]\nx\n[V]\nv\n[C]\ny", "[C]\nX", "", 0)), [format!("x\n{m}X"), "v".into(), format!("y\n{m}X")]);
        // No translation: exactly the slides without one.
        assert_eq!(translated_slides(lyrics, " \n", "", 2), parse_slides(lyrics, "", 2));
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
