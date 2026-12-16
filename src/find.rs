//! Finding a song by what was typed: the lyric line a search found it by. Pure text functions; the query is
//! `Db::search_song_heads`.
use crate::db::Song;
use crate::duplicates::{fold_words, lyric_lines};

/// `text` split and folded as the song index splits it: an apostrophe parts words there.
pub fn words(text: &str) -> Vec<String> {
    fold_words(&text.replace(['\'', '’'], " "))
}

/// The line of the song's lyrics, then of its translation, that `query` found it by, without chords: the first one the
/// typed words run on from (the last may be half typed, and they may run into the next line), else the first one with
/// the most of them.
pub fn matching_line(song: &Song, query: &str) -> Option<String> {
    let query = words(query);
    if query.is_empty() {
        return None;
    }
    let hit = |typed: &str, word: &str| word.starts_with(typed);
    let lines: Vec<_> = lyric_lines(&song.lyrics).chain(lyric_lines(&song.translation)).collect();
    let text: Vec<(usize, String)> =
        lines.iter().enumerate().flat_map(|(ix, line)| words(line).into_iter().map(move |w| (ix, w))).collect();
    let phrase = text.windows(query.len()).find(|run| {
        let mut pairs = query.iter().zip(*run).enumerate();
        pairs.all(|(i, (typed, (_, word)))| if i + 1 == query.len() { hit(typed, word) } else { typed == word })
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

/// The first `max` lines of `lyrics` with words in them, without chords.
pub fn first_lines(lyrics: &str, max: usize) -> Vec<String> {
    lyric_lines(lyrics).map(|line| line.trim().to_string()).filter(|line| !line.is_empty()).take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::{first_lines, matching_line};
    use crate::db::Song;

    #[test]
    fn the_line_a_song_was_found_by() {
        let song = Song {
            lyrics: "[Verse 1]\n[G] [C] [D]\nAmazing grace how sweet the sound\nThat saved a [C]wretch like me\n\n\
                     [Chorus]\nGlo[D]ry to the [G] King\nDon't you see\n[Chorus 2]\nGlory to the King"
                .into(),
            translation: "[Verse 1]\nSublime gracia del Señor\nQue a un infeliz salvó".into(),
            ..Song::default()
        };
        let line = |query: &str| matching_line(&song, query);
        let is = |query: &str, expected: &str| assert_eq!(line(query).as_deref(), Some(expected), "{query}");
        is("saved a wre", "That saved a wretch like me");
        // A phrase that runs into the next line is found where it starts.
        is("the sound that sav", "Amazing grace how sweet the sound");
        // Chords inside a word and between words; a repeated line is its first one.
        is("GLORY to the king", "Glory to the King");
        is("don't you", "Don't you see");
        is("senor", "Sublime gracia del Señor");
        is("infeliz", "Que a un infeliz salvó");
        // Scattered words: the line with the most of them, else the first with any. A phrase wins over both.
        is("wretch saved sound", "That saved a wretch like me");
        is("king amazing", "Amazing grace how sweet the sound");
        is("like me glory", "That saved a wretch like me");
        for none in ["zebra", "", "!", "savd"] {
            assert_eq!(line(none), None, "{none}");
        }
    }

    #[test]
    fn first_lines_are_sung_ones() {
        let lyrics = "[Verse 1]\n\n[G] [C] [D]\n [G]One\nTwo\n\n[Chorus]\nThree";
        assert_eq!(first_lines(lyrics, 2), ["One", "Two"]);
        assert_eq!(first_lines(lyrics, 9), ["One", "Two", "Three"]);
        assert!(first_lines("[Verse 1]", 4).is_empty());
    }
}
