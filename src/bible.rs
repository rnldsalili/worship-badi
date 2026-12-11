//! Zefania XML bible parsing and verse reference parsing.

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
    /// None = same as verse_start.
    pub verse_end: Option<u32>,
}

pub const STANDARD_BOOKS: [&str; 66] = [""; 66]; // TODO

pub fn parse_zefania(bytes: &[u8]) -> anyhow::Result<ParsedBible> {
    todo!("{}", bytes.len())
}

/// "jn 3:16-18", "1 Cor 13", "Genesis 1:1" -> Reference, matching names/prefixes of `books`.
pub fn parse_reference(input: &str, books: &[Book]) -> Option<Reference> {
    todo!("{input}{}", books.len())
}
