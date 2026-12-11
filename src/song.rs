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
// TODO(polish agent): implement.
pub fn section_kind(label: &str) -> (SectionKind, Option<u32>) {
    let _ = label;
    (SectionKind::Other, None)
}

/// Problems with an arrangement, for the editor, e.g. `Unknown section "B2"`.
// TODO(polish agent): implement.
pub fn arrangement_problems(lyrics: &str, arrangement: &str) -> Vec<String> {
    let _ = (lyrics, arrangement);
    vec![]
}

/// Slides in `arrangement` order ("V1 C V2 C B C"; empty = document order), with any slide
/// longer than `max_lines` split into evenly sized slides.
// TODO(polish agent): honour arrangement and max_lines.
pub fn parse_slides(lyrics: &str, arrangement: &str, max_lines: usize) -> Vec<Slide> {
    let _ = (arrangement, max_lines);
    parse_document(lyrics)
}

/// `[Name]` on its own line starts a section; blank lines split slides within a section.
fn parse_document(lyrics: &str) -> Vec<Slide> {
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
}
