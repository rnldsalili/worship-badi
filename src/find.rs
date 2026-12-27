use crate::db::Song;
use crate::duplicates::{fold_words, lyric_lines};

/// The longest typed word compared with the library's words, in letters (`letters`).
const MAX_LETTERS: usize = 40;

/// `text` split and folded as the song index splits it: an apostrophe parts words there.
pub fn words(text: &str) -> Vec<String> {
    fold_words(&text.replace(['\'', '’'], " "))
}

/// A word's letters, a Korean syllable as the two or three letters it is written with, so one wrong letter in it is
/// one edit.
fn letters(word: &str) -> impl Iterator<Item = char> {
    word.chars().flat_map(|c| {
        let at = (c as u32).wrapping_sub(0xac00);
        let parts = match at {
            0..11_172 => [0x1100 + at / 588, 0x1161 + at % 588 / 28, if at.is_multiple_of(28) { 0 } else { 0x11a7 + at % 28 }],
            _ => [c as u32, 0, 0],
        };
        parts.into_iter().filter(|&part| part != 0).filter_map(char::from_u32)
    })
}

pub struct Typed {
    letters: Vec<char>,
    /// Edits (a letter wrong, missing or too many, or two swapped) it may be from a known word: short words would
    /// match nearly anything, and a number is never a misspelling.
    edits: u8,
}

impl Typed {
    pub fn new(word: &str) -> Typed {
        let letters: Vec<char> = letters(word).collect();
        let edits = match letters.len() {
            _ if word.contains(|c: char| c.is_ascii_digit()) => 0,
            4..=7 => 1,
            8..=MAX_LETTERS => 2,
            _ => 0,
        };
        Typed { letters, edits }
    }

    pub fn may_be_misspelled(&self) -> bool {
        self.edits > 0
    }

    /// Whether it is the whole of `known` but for one edit, the first letter being right: few mistakes are in it, and
    /// "dark" and "facts" are no Mark and Acts.
    pub fn is_slip_of(&self, known: &str) -> bool {
        let known: Vec<char> = letters(known).collect();
        let same = self.letters.iter().zip(&known).take_while(|(a, b)| a == b).count();
        if !self.may_be_misspelled() || same == 0 {
            return false;
        }
        match (&self.letters[same..], &known[same..]) {
            ([], []) => false,
            ([a, b, typed @ ..], [c, d, known @ ..]) if (a, b) == (d, c) && typed == known => true,
            ([_, typed @ ..], [_, known @ ..]) if typed == known => true,
            ([_, typed @ ..], known) if typed == known => true,
            (typed, [_, known @ ..]) => typed == known,
            _ => false,
        }
    }

    /// How close `known` is, smallest first: the edits to the nearest start of it (the word may be half typed), then
    /// how many letters longer or shorter it is. None when it is too far.
    pub fn distance(&self, known: &str) -> Option<(u8, usize)> {
        if !self.may_be_misspelled() {
            return None;
        }
        // Row j, kept at j % 3: the edits between the first j letters of `known` and the first i typed ones.
        let n = self.letters.len();
        let mut rows = [std::array::from_fn::<u8, { MAX_LETTERS + 1 }, _>(|i| i as u8); 3];
        let (mut nearest, mut before) = (u8::MAX, None);
        for (j, letter) in letters(known).enumerate() {
            let (older, old) = (rows[(j + 2) % 3], rows[j % 3]);
            let row = &mut rows[(j + 1) % 3];
            row[0] = old[0] + 1;
            for i in 1..=n {
                let typed = self.letters[i - 1];
                row[i] = (old[i - 1] + u8::from(typed != letter)).min(old[i] + 1).min(row[i - 1] + 1);
                if i > 1 && before == Some(typed) && self.letters[i - 2] == letter {
                    row[i] = row[i].min(older[i - 2] + 1);
                }
            }
            nearest = nearest.min(row[n]);
            // No longer start of `known` can be near again.
            if row[..=n].iter().all(|&edits| edits > self.edits) {
                break;
            }
            before = Some(letter);
        }
        (nearest <= self.edits).then(|| (nearest, letters(known).count().abs_diff(n)))
    }
}

/// The line of the song's lyrics, then of its translation, that `query` found it by, without chords: the first one the
/// typed words run on from (the last may be half typed, and they may run into the next line), else the first one with
/// the most of them. `close`: the query only came close, so misspelled words count too.
pub fn matching_line(song: &Song, query: &str, close: bool) -> Option<String> {
    let query: Vec<(String, Typed)> = words(query).into_iter().map(|w| (w.clone(), Typed::new(&w))).collect();
    if query.is_empty() {
        return None;
    }
    let hit = |(typed, near): &(String, Typed), word: &str| {
        word.starts_with(typed.as_str()) || (close && near.distance(word).is_some())
    };
    let lines: Vec<_> = lyric_lines(&song.lyrics).chain(lyric_lines(&song.translation)).collect();
    let text: Vec<(usize, String)> =
        lines.iter().enumerate().flat_map(|(ix, line)| words(line).into_iter().map(move |w| (ix, w))).collect();
    let phrase = text.windows(query.len()).find(|run| {
        let mut pairs = query.iter().zip(*run).enumerate();
        pairs.all(|(i, (typed, (_, word)))| if close || i + 1 == query.len() { hit(typed, word) } else { typed.0 == *word })
    });
    let ix = phrase.map(|run| run[0].0).or_else(|| {
        let count = |line: &[(usize, String)]| query.iter().filter(|typed| line.iter().any(|(_, w)| hit(typed, w))).count();
        let mut best = (0, None);
        for line in text.chunk_by(|a, b| a.0 == b.0) {
            let count = count(line);
            if count > best.0 {
                best = (count, Some(line[0].0));
            }
        }
        best.1
    })?;
    Some(lines[ix].trim().to_string())
}

pub fn first_lines(lyrics: &str, max: usize) -> Vec<String> {
    lyric_lines(lyrics).map(|line| line.trim().to_string()).filter(|line| !line.is_empty()).take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::{Typed, first_lines, matching_line, words};
    use crate::db::Song;

    #[test]
    fn misspelled_words_are_near_the_right_ones() {
        let near = |typed: &str, known: &str| Typed::new(&words(typed)[0]).distance(&words(known)[0]).map(|d| d.0);
        for (typed, known) in [
            ("amazng", "amazing"), ("savd", "saved"), ("swet", "sweet"), ("nagpupri", "nagpupuri"),
            ("panginon", "panginoon"), ("alabansa", "alabanza"), ("grasia", "gracia"), ("은헤", "은혜"),
            ("할렐루아", "할렐루야"), ("wrold", "world"), ("thru", "through"),
        ] {
            assert_eq!(near(typed, known), Some(1), "{typed} / {known}");
        }
        assert_eq!(near("halelu", "hallelujah"), Some(1));
        assert_eq!((near("halelujha", "hallelujah"), near("grxcx", "grace")), (Some(2), None));
        assert!(Typed::new("grase").distance("grace") < Typed::new("grase").distance("graceful"));
        for (typed, known) in [("teh", "the"), ("1234", "1235"), ("zebra", "grace"), (&"a".repeat(41), "aaaa")] {
            assert_eq!(near(typed, known), None, "{typed} / {known}");
        }
        assert_eq!(near(&"a".repeat(40), &"a".repeat(300)), Some(0));
    }

    #[test]
    fn a_slip_is_one_mistake_in_the_whole_word() {
        let slip = |typed: &str, known: &str| Typed::new(typed).is_slip_of(known);
        for (typed, known) in [
            ("jhon", "john"), ("jonh", "john"), ("johm", "john"), ("johnn", "john"), ("jjohn", "john"), ("jonh", "jonah"),
            ("romns", "romans"), ("genesys", "genesis"), ("요한복은", "요한복음"), ("johb", "job"),
        ] {
            assert!(slip(typed, known), "{typed} / {known}");
        }
        for (typed, known) in [
            ("john", "john"), ("rom", "romans"), ("jhn", "john"), ("phillipians", "philippians"), ("dark", "mark"),
            ("facts", "acts"), ("jh0n", "john"), ("", "john"), ("john", ""), ("jhno", "john"),
        ] {
            assert!(!slip(typed, known), "{typed} / {known}");
        }
    }

    #[test]
    fn the_line_a_song_was_found_by() {
        let song = Song {
            lyrics: "[Verse 1]\n[G] [C] [D]\nAmazing grace how sweet the sound\nThat saved a [C]wretch like me\n\n\
                     [Chorus]\nGlo[D]ry to the [G] King\nDon't you see\n[Chorus 2]\nGlory to the King"
                .into(),
            translation: "[Verse 1]\nSublime gracia del Señor\nQue a un infeliz salvó".into(),
            ..Song::default()
        };
        let line = |query: &str| matching_line(&song, query, false);
        let is = |query: &str, expected: &str| assert_eq!(line(query).as_deref(), Some(expected), "{query}");
        is("saved a wre", "That saved a wretch like me");
        is("the sound that sav", "Amazing grace how sweet the sound");
        is("GLORY to the king", "Glory to the King");
        is("don't you", "Don't you see");
        is("senor", "Sublime gracia del Señor");
        is("infeliz", "Que a un infeliz salvó");
        is("wretch saved sound", "That saved a wretch like me");
        is("king amazing", "Amazing grace how sweet the sound");
        is("like me glory", "That saved a wretch like me");
        for none in ["zebra", "", "!", "savd"] {
            assert_eq!(line(none), None, "{none}");
        }
        let close = |query: &str| matching_line(&song, query, true);
        assert_eq!(close("savd a wretch").as_deref(), Some("That saved a wretch like me"));
        assert_eq!(close("a wretch like you").as_deref(), Some("That saved a wretch like me"));
    }

    #[test]
    fn first_lines_are_sung_ones() {
        let lyrics = "[Verse 1]\n\n[G] [C] [D]\n [G]One\nTwo\n\n[Chorus]\nThree";
        assert_eq!(first_lines(lyrics, 2), ["One", "Two"]);
        assert_eq!(first_lines(lyrics, 9), ["One", "Two", "Three"]);
        assert!(first_lines("[Verse 1]", 4).is_empty());
    }
}
