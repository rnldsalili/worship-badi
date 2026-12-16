//! Chords in lyrics, ChordPro style: `[G]Amazing [G7]grace`, also mid-word (`glo[D]ry`). A bracket
//! token alone on a line is a section marker, never a chord (`[C]` alone is a section); a line of two
//! or more chord tokens and nothing else is a chord-only line; bracketed text that isn't a valid chord
//! stays text. Pure text functions: the audience never sees chords, the stage and the band do.
use std::borrow::Cow;

const SHARPS: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const FLATS: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];

/// Pitch class (C = 0) of the note name starting `s`, and its length: "Bb7" -> (10, 2).
fn note(s: &str) -> Option<(u8, usize)> {
    let base = match s.as_bytes().first()? {
        b'C' => 0,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        b'B' => 11,
        _ => return None,
    };
    match s.as_bytes().get(1) {
        Some(b'#') => Some(((base + 1) % 12, 2)),
        Some(b'b') => Some(((base + 11) % 12, 2)),
        _ => Some((base, 1)),
    }
}

/// A chord's quality and extensions: words, numbers of one or two digits, and b/# before a number
/// ("m", "maj7", "m7b5", "sus4", "add9", "7(#9)", "°7"). Empty = major.
fn is_quality(mut q: &str) -> bool {
    // Longer words first, so "maj" isn't read as "m" + "aj".
    const WORDS: [&str; 14] = ["maj", "min", "dim", "aug", "sus", "add", "m", "M", "+", "-", "°", "ø", "(", ")"];
    while !q.is_empty() {
        let digits = q.len() - q.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if digits > 2 {
            return false;
        } else if digits > 0 {
            q = &q[digits..];
        } else if let Some(rest) = q.strip_prefix(['b', '#']).filter(|r| r.starts_with(|c: char| c.is_ascii_digit())) {
            q = rest;
        } else if let Some(w) = WORDS.iter().find(|w| q.starts_with(**w)) {
            q = &q[w.len()..];
        } else {
            return false;
        }
    }
    true
}

/// A chord's root, quality and bass note: "F#m7/C#" -> (6, "m7", Some(1)). None if it isn't a chord.
fn parse(chord: &str) -> Option<(u8, &str, Option<u8>)> {
    let (main, bass) = match chord.split_once('/') {
        Some((main, bass)) => (main, Some(bass)),
        None => (chord, None),
    };
    let (root, n) = note(main)?;
    let bass = match bass {
        Some(b) => Some(note(b).filter(|&(_, n)| n == b.len())?.0),
        None => None,
    };
    is_quality(&main[n..]).then_some((root, &main[n..], bass))
}

/// Whether the text between brackets is a chord: root A–G, optional # or b, a quality, optional /bass.
pub fn is_chord(s: &str) -> bool {
    parse(s).is_some()
}

/// Byte ranges of the chord tokens in a line, brackets included.
fn tokens(line: &str) -> Vec<(usize, usize)> {
    let (mut out, mut at) = (Vec::new(), 0);
    while let Some(open) = line[at..].find('[').map(|i| at + i) {
        let Some(close) = line[open + 1..].find(['[', ']']).map(|i| open + 1 + i) else { break };
        if line.as_bytes()[close] == b']' && is_chord(&line[open + 1..close]) {
            out.push((open, close + 1));
            at = close + 1;
        } else {
            at = close;
        }
    }
    out
}

/// A line split at its chords: each chord with the text sung from it up to the next chord. Text
/// before the first chord has the chord "". `glo[D]ry` -> [("", "glo"), ("D", "ry")].
pub fn segments(line: &str) -> Vec<(&str, &str)> {
    segments_at(line, &tokens(line))
}

/// `segments` of `line` for its `tokens`.
fn segments_at<'a>(line: &'a str, tokens: &[(usize, usize)]) -> Vec<(&'a str, &'a str)> {
    let (mut out, mut chord, mut from) = (Vec::new(), "", 0);
    for &(open, close) in tokens {
        if open > from || !chord.is_empty() {
            out.push((chord, &line[from..open]));
        }
        (chord, from) = (&line[open + 1..close - 1], close);
    }
    out.push((chord, &line[from..]));
    out
}

/// One line of a chord chart (the stage's, a printed sheet's), split at its chords once.
pub struct Line<'a> {
    pub text: &'a str,
    pub kind: Kind,
    /// Its words (`words`).
    pub words: Vec<Vec<(&'a str, &'a str)>>,
    /// Its characters without chords, as `strip` counts them.
    pub len: usize,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// No chords (a `[Section]` marker counts as none), as `has_chords` tells it.
    Plain,
    /// A row of chords alone, `[G] [C]`: `is_chord_line`.
    Chords,
    /// Lyrics with chords over them.
    Chorded,
}

impl<'a> Line<'a> {
    pub fn parse(text: &'a str) -> Self {
        let segments = segments(text);
        let named = segments.iter().filter(|(c, _)| !c.is_empty()).count();
        let blank = segments.iter().all(|(_, text)| text.trim().is_empty());
        let kind = match named {
            0 => Kind::Plain,
            // One chord alone is a section marker.
            1 if blank => Kind::Plain,
            _ if blank => Kind::Chords,
            _ => Kind::Chorded,
        };
        let len = match named {
            0 => text.chars().count(),
            _ => {
                let lyric: String = segments.iter().map(|(_, text)| *text).collect();
                let words: Vec<usize> = lyric.split_whitespace().map(|w| w.chars().count()).collect();
                words.iter().sum::<usize>() + words.len().saturating_sub(1)
            }
        };
        Line { text, kind, words: words(segments), len }
    }

    /// A chord-only line's chords.
    pub fn chords(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.words.iter().flatten().map(|(c, _)| *c).filter(|c| !c.is_empty())
    }
}

/// A line's words from its `segments`, each a run of (chord, text) parts that must not wrap
/// apart; a chord starts a part where it falls and spaces end words. "glo[D]ry to" -> [[("", "glo"),
/// ("D", "ry")], [("", "to")]].
fn words<'a>(segments: Vec<(&'a str, &'a str)>) -> Vec<Vec<(&'a str, &'a str)>> {
    let mut words: Vec<Vec<(&str, &str)>> = vec![vec![]];
    for (chord, text) in segments {
        let mut chord = Some(chord).filter(|c| !c.is_empty());
        for (i, piece) in text.split(' ').enumerate() {
            if i > 0 {
                words.push(vec![]);
            }
            if !piece.is_empty() || chord.is_some() {
                words.last_mut().expect("a word").push((chord.take().unwrap_or(""), piece));
            }
        }
    }
    words.retain(|w| !w.is_empty());
    words
}

/// The line without its chords: "[G]Amazing [C] grace" -> "Amazing grace". Spaces left around a
/// removed chord close up; a line without chords is returned as it is.
pub fn strip(line: &str) -> Cow<'_, str> {
    sung(line).unwrap_or_else(|| strip_at(&segments(line)))
}

/// Two or more chord tokens and nothing else but spaces: `[G] [C] [D]`.
pub fn is_chord_line(line: &str) -> bool {
    sung(line).is_none()
}

/// `strip(line)`, or None for a chord-only line (`is_chord_line`), finding the line's chords once.
pub fn sung(line: &str) -> Option<Cow<'_, str>> {
    let tokens = tokens(line);
    if tokens.is_empty() {
        return Some(Cow::Borrowed(line));
    }
    let segments = segments_at(line, &tokens);
    if tokens.len() >= 2 && segments.iter().all(|(_, text)| text.trim().is_empty()) {
        return None;
    }
    Some(strip_at(&segments))
}

/// The text of a line's `segments` (it has chords) with its spaces closed up.
fn strip_at<'a>(segments: &[(&str, &str)]) -> Cow<'a, str> {
    let text: String = segments.iter().map(|(_, text)| *text).collect();
    Cow::Owned(text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// A `[Section]` marker line: bracketed at both ends and without chords, or one chord token alone
/// (`[C]` alone is a section). `[G]Amazing grace[C]` is a lyric line, `[G] [C]` a chord-only line.
pub fn is_section(line: &str) -> bool {
    let t = line.trim();
    // The brackets first: most lines are lyrics, and finding chords costs more.
    t.starts_with('[') && t.ends_with(']') && {
        let tokens = tokens(t);
        tokens.is_empty() || tokens == [(0, t.len())]
    }
}

/// Whether any line of `text` has a chord.
pub fn has_chords(text: &str) -> bool {
    text.lines().any(|l| !is_section(l) && !tokens(l).is_empty())
}

/// Lyrics without chords or chord-only lines, section markers kept: what search indexes and
/// what a lyric sheet prints.
pub fn strip_lyrics(lyrics: &str) -> String {
    let lines = lyrics.lines().filter(|l| is_section(l) || !is_chord_line(l));
    lines.map(|l| if is_section(l) { Cow::Borrowed(l) } else { strip(l) }).collect::<Vec<_>>().join("\n")
}

/// Whether a key is written with flats: F, Bb, Eb, Ab, Db, Gb and their relative minors.
fn flat_key(root: u8, minor: bool) -> bool {
    let major = if minor { (root + 3) % 12 } else { root };
    matches!(major, 5 | 10 | 3 | 8 | 1 | 6)
}

fn is_minor(quality: &str) -> bool {
    quality.starts_with('m') && !quality.starts_with("maj")
}

/// The chord moved by `semitones` (root and bass; the quality kept), spelled with flats or sharps.
/// None if it isn't a chord. `transpose("F#m7/C#", 1, true)` -> "Gm7/D".
pub fn transpose(chord: &str, semitones: i32, flats: bool) -> Option<String> {
    let (root, quality, bass) = parse(chord)?;
    let names = if flats { FLATS } else { SHARPS };
    let name = |pc: u8| names[(i32::from(pc) + semitones).rem_euclid(12) as usize];
    Some(match bass {
        Some(bass) => format!("{}{quality}/{}", name(root), name(bass)),
        None => format!("{}{quality}", name(root)),
    })
}

/// Whether chords in `key`, or else in the key of the first chord of `text`, moved by `semitones`,
/// are spelled with flats.
pub fn flats_after(key: &str, text: &str, semitones: i32) -> bool {
    let first =
        || text.lines().filter(|l| !is_section(l)).find_map(|l| tokens(l).first().map(|&(a, b)| &l[a + 1..b - 1]));
    let Some((root, quality, _)) = parse(key.trim()).or_else(|| parse(first()?)) else { return false };
    flat_key((i32::from(root) + semitones).rem_euclid(12) as u8, is_minor(quality))
}

/// `flats_after` for `text`'s chords moved up by 0 to 11 semitones: bit n is set when n up is spelled with flats. A
/// stage screen that moves the chords itself (stage.js, `moved`) spells them by it.
pub fn flats_by_step(key: &str, text: &str) -> u16 {
    (0..12).fold(0, |bits, n| bits | u16::from(flats_after(key, text, n)) << n)
}

/// The key moved by `semitones`, spelled by the rule for keys ("Gb", "C#m"); None if it isn't a key.
pub fn transpose_key(key: &str, semitones: i32) -> Option<String> {
    transpose(key.trim(), semitones, flats_after(key, "", semitones))
}

/// Every chord in a line moved by `semitones`; a section marker line is left alone.
pub fn transpose_line(line: &str, semitones: i32, flats: bool) -> String {
    if is_section(line) {
        return line.to_string();
    }
    let (mut out, mut from) = (String::new(), 0);
    for (open, close) in tokens(line) {
        let chord = &line[open + 1..close - 1];
        out += &line[from..=open];
        out += &transpose(chord, semitones, flats).unwrap_or_else(|| chord.to_string());
        out.push(']');
        from = close;
    }
    out + &line[from..]
}

/// Every chord in the lyrics moved by `semitones`, spelled for the new key (the song's `key`, or
/// else the key of its first chord). Everything else is kept exactly.
pub fn transpose_lyrics(lyrics: &str, semitones: i32, key: &str) -> String {
    let flats = flats_after(key, lyrics, semitones);
    lyrics.split('\n').map(|l| transpose_line(l, semitones, flats)).collect::<Vec<_>>().join("\n")
}

/// A chord sheet's line of bare chords, each with its column: "G     C" -> [(0, "G"), (6, "C")].
/// None if any word isn't a chord, or for a lone "A", which is a word.
// shortcut: a tab counts as one column; expand tabs if tab-aligned chord sheets come out shifted.
fn chord_columns(line: &str) -> Option<Vec<(usize, &str)>> {
    let (mut out, mut word) = (Vec::new(), None);
    for (col, (at, c)) in line.char_indices().chain([(line.len(), ' ')]).enumerate() {
        match (c.is_whitespace(), word) {
            (false, None) => word = Some((col, at)),
            (true, Some((start, from))) => {
                let chord = &line[from..at];
                if !is_chord(chord) {
                    return None;
                }
                out.push((start, chord));
                word = None;
            }
            _ => {}
        }
    }
    (!out.is_empty() && line.trim() != "A").then_some(out)
}

/// Chord sheets' chord lines moved into the words under them by column: "G       C" over
/// "Amazing grace" -> "[G]Amazing [C]grace"; a chord past the words' end goes at the end. A chord
/// line with no words under it (blank, a `[Section]`, another chord line, the end) becomes a
/// chord-only line `[G] [C]`; a single chord there is dropped, since `[G]` alone is a section.
/// Returns the lines and how many chord lines were moved.
pub fn inline_chord_lines(lines: &[String]) -> (Vec<String>, usize) {
    let (mut out, mut moved, mut i) = (Vec::new(), 0, 0);
    while i < lines.len() {
        let Some(chords) = chord_columns(&lines[i]) else {
            out.push(lines[i].clone());
            i += 1;
            continue;
        };
        moved += 1;
        let words = lines.get(i + 1).filter(|l| {
            !l.trim().is_empty() && !is_section(l) && !is_chord_line(l) && chord_columns(l).is_none()
        });
        if let Some(words) = words {
            let (mut line, mut from) = (String::new(), 0);
            for (col, chord) in chords {
                let at = words.char_indices().nth(col).map_or(words.len(), |(b, _)| b);
                line += &words[from..at];
                line += &format!("[{chord}]");
                from = at;
            }
            out.push(line + &words[from..]);
            i += 2;
        } else {
            if chords.len() > 1 {
                out.push(chords.iter().map(|(_, c)| format!("[{c}]")).collect::<Vec<_>>().join(" "));
            }
            i += 1;
        }
    }
    (out, moved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords_are_recognised() {
        for chord in [
            "A", "G", "Bb", "F#", "Am", "Cmaj7", "Em7", "D7", "Dsus2", "Asus4", "Bdim", "Caug", "Gadd9", "A6", "E9", "F11",
            "G13", "Bm7b5", "C/G", "D/F#", "Am7/G", "Ebmaj7/Bb", "C#m", "Bbm", "G7(#9)", "C2", "E5", "Asus", "F°7", "Cm(maj7)",
        ] {
            assert!(is_chord(chord), "{chord}");
        }
        for not in [
            "", "H", "g", "Am ", " G", "Chorus", "Verse 1", "Bridge", "Amen", "Add", "Be", "Each", "Do", "C/", "C/H", "C/Gm",
            "C123", "Gb#", "x", "1", "N.C.", "Cmajor",
        ] {
            assert!(!is_chord(not), "{not:?}");
        }
    }

    #[test]
    fn lines_split_at_chords() {
        assert_eq!(segments("[G]Amazing [G7]grace"), [("G", "Amazing "), ("G7", "grace")]);
        assert_eq!(segments("glo[D]ry"), [("", "glo"), ("D", "ry")]);
        assert_eq!(segments("[G][C]la"), [("G", ""), ("C", "la")]);
        assert_eq!(segments("end[D]"), [("", "end"), ("D", "")]);
        assert_eq!(segments("no chords"), [("", "no chords")]);
        // Brackets that aren't chords stay text, even around chords.
        assert_eq!(segments("[x] a [Am]b [[G]c"), [("", "[x] a "), ("Am", "b ["), ("G", "c")]);
        assert_eq!(segments("[G"), [("", "[G")]);
    }

    fn words_of(line: &str) -> Vec<Vec<(&str, &str)>> {
        words(segments(line))
    }

    #[test]
    fn words_keep_chords_with_their_syllables() {
        assert_eq!(words_of("glo[D]ry to"), [vec![("", "glo"), ("D", "ry")], vec![("", "to")]]);
        assert_eq!(words_of("[G]Amazing [C] grace"), [vec![("G", "Amazing")], vec![("C", "")], vec![("", "grace")]]);
        assert_eq!(words_of("  two  spaces "), [vec![("", "two")], vec![("", "spaces")]]);
        assert_eq!(words_of("end[D]"), [vec![("", "end"), ("D", "")]]);
    }

    #[test]
    fn one_parse_tells_what_the_chord_functions_do() {
        let lines = [
            "", "Amazing grace", "[G]Amazing [C] grace", "glo[D]ry to", "[G] [C]", " [G]  [C/E] ", "[C]", " [Verse 1] ",
            "[Chorus]", "end[D]", "a [notachord] b", "[G]", "\t[Am]tab\tbed  words", "[G]x [C]", "[[G]] odd",
        ];
        for text in lines {
            let line = Line::parse(text);
            let kind = match (is_chord_line(text), has_chords(text)) {
                (true, _) => Kind::Chords,
                (false, true) => Kind::Chorded,
                _ => Kind::Plain,
            };
            assert!(line.kind == kind, "{text:?}");
            assert_eq!(line.len, strip(text).chars().count(), "{text:?}");
            assert_eq!(line.words, words_of(text), "{text:?}");
        }
    }

    #[test]
    fn stripping_chords() {
        assert_eq!(strip("[G]Amazing [G7]grace, how [C]sweet the [G]sound"), "Amazing grace, how sweet the sound");
        assert_eq!(strip("glo[D]ry to [G] God"), "glory to God");
        assert_eq!(strip("[G] Amazing"), "Amazing");
        // Without chords nothing changes, spaces and brackets included.
        assert!(matches!(strip("  two  spaces [x]"), Cow::Borrowed("  two  spaces [x]")));
        assert!(is_chord_line("[G] [C] [D]") && is_chord_line("  [G][Am/E]  "));
        assert!(!is_chord_line("[G]") && !is_chord_line("[G] [C] x") && !is_chord_line("[G] [Chorus]"));
        assert_eq!(
            strip_lyrics("[Verse 1]\n[G]Amazing glo[D]ry\n[G] [C]\n[C]\nplain [x]"),
            "[Verse 1]\nAmazing glory\n[C]\nplain [x]"
        );
        assert!(has_chords("a\nglo[D]ry") && !has_chords("[C]\n[Chorus]\nplain"));
        // Sections: bracketed lines without chords, or one chord alone; a lyric line may start and end with chords.
        for section in ["[Chorus]", " [C] ", "[Verse 1]", "[Bridge] [x2]", "[]"] {
            assert!(is_section(section), "{section:?}");
        }
        for not in ["[G]Amazing grace[C]", "[G] [C]", "[G] [Chorus]", "Chorus", "[Chorus"] {
            assert!(!is_section(not), "{not:?}");
        }
    }

    #[test]
    fn transposing() {
        assert_eq!(transpose("G", 2, false).as_deref(), Some("A"));
        assert_eq!(transpose("G", 1, false).as_deref(), Some("G#"));
        assert_eq!(transpose("G", 1, true).as_deref(), Some("Ab"));
        assert_eq!(transpose("Bbmaj7", -1, false).as_deref(), Some("Amaj7"));
        assert_eq!(transpose("D/F#", 3, true).as_deref(), Some("F/A"));
        assert_eq!(transpose("F#m7/C#", 1, true).as_deref(), Some("Gm7/D"));
        assert_eq!(transpose("Am7b5", -10, false).as_deref(), Some("Bm7b5"));
        assert_eq!(transpose("Chorus", 1, false), None);
        // Twelve semitones come back to the same chord, either way round.
        for chord in ["C", "F#m7", "Bb/D", "Ebsus4", "G13"] {
            let flats = chord.contains('b');
            assert_eq!(transpose(chord, 12, flats).as_deref(), Some(chord));
            assert_eq!(transpose(chord, -12, flats).as_deref(), Some(chord));
        }
        // Keys: flats for F Bb Eb Ab Db Gb and their relative minors, sharps otherwise.
        let keys = |key: &str| (1..12).map(|n| transpose_key(key, n).unwrap()).collect::<Vec<_>>().join(" ");
        assert_eq!(keys("C"), "Db D Eb E F Gb G Ab A Bb B");
        assert_eq!(keys("Am"), "Bbm Bm Cm C#m Dm Ebm Em Fm F#m Gm G#m");
        assert_eq!(transpose_key("G major", 1), None);
        // A screen moving the chords itself is told the same rule for each step.
        for (key, text) in [("C", "[Am]x"), ("Am", ""), ("F#", "[C]x"), ("", "[Verse]\n[Em]a [B7]b"), ("H", "[Bb]a"), ("", "no chords")] {
            let bits = flats_by_step(key, text);
            for n in 0..12 {
                assert_eq!(bits >> n & 1 == 1, flats_after(key, text, n), "{key:?} {text:?} +{n}");
            }
        }
        assert_eq!((flats_by_step("C", ""), flats_by_step("", "no chords")), (0b0101_0110_1010, 0));
    }

    #[test]
    fn transposing_lyrics() {
        let lyrics = "[Chorus]\n[C]\n[G]Amazing glo[D/F#]ry\n[G] [Em] [C]\nplain [x] text\n";
        assert_eq!(transpose_lyrics(lyrics, 2, "G"), "[Chorus]\n[C]\n[A]Amazing glo[E/G#]ry\n[A] [F#m] [D]\nplain [x] text\n");
        // Into F: flats.
        assert_eq!(transpose_lyrics(lyrics, -2, "G"), "[Chorus]\n[C]\n[F]Amazing glo[C/E]ry\n[F] [Dm] [Bb]\nplain [x] text\n");
        // No key: the first chord's key decides; Em -> Fm is a flat key.
        assert_eq!(transpose_lyrics("[Em]a [B7]b", 1, ""), "[Fm]a [C7]b");
        assert_eq!(transpose_lyrics(&transpose_lyrics(lyrics, 5, "G"), 7, "C"), lyrics);
    }

    #[test]
    fn chord_lines_move_inline() {
        let inline = |text: &str| {
            let lines: Vec<String> = text.lines().map(String::from).collect();
            let (out, moved) = inline_chord_lines(&lines);
            (out.join("\n"), moved)
        };
        // By column, mid-word too; a chord past the words' end goes at the end, in order.
        assert_eq!(inline("G       C\nAmazing grace"), ("[G]Amazing [C]grace".into(), 1));
        assert_eq!(inline("  D/F#  Em7\nglory to"), ("gl[D/F#]ory to[Em7]".into(), 1));
        assert_eq!(inline("G   C  D  G\nshort"), ("[G]shor[C]t[D][G]".into(), 1));
        // Accented words count characters, not bytes.
        assert_eq!(inline("   Am\nCanción ti"), ("Can[Am]ción ti".into(), 1));
        // No words under it: a chord-only line; a single chord there is dropped (it would read as a section).
        assert_eq!(
            inline("G  C  D\n\nG\n[Chorus]\nA  E\nD  A\nwords"),
            ("[G] [C] [D]\n\n[Chorus]\n[A] [E]\n[D]wor[A]ds".into(), 4)
        );
        // Lyrics, a lone "A", headings and existing bracket syntax are left alone.
        let plain = "A\nAmazing grace\nChorus\n[G]How sweet\n[G] [C]\nAm I";
        assert_eq!(inline(plain), (plain.into(), 0));
    }
}
