//! Song lyrics -> projectable slides.

#[derive(Clone, Debug, PartialEq)]
pub struct Slide {
    /// Section name from the nearest `[Section]` marker above, e.g. "Verse 1"; empty if none.
    pub label: String,
    pub text: String,
}

/// `[Name]` on its own line starts a section; blank lines split slides within a section.
pub fn parse_slides(lyrics: &str) -> Vec<Slide> {
    todo!("{lyrics}")
}
