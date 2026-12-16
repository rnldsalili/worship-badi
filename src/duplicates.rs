//! Songs that are probably the same song imported twice, from two apps under slightly different
//! titles: the same title or alternate title once case, punctuation, accents, a leading article
//! and a bracketed "(Live)" are ignored, or the same opening words and largely the same lyrics
//! (chords and `[Section]` markers ignored). Settings → Library → Find duplicates lists them;
//! `Db::merge_songs` merges them. `Here` finds the song an import brings with other words.
use crate::db::Song;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

/// Songs likely to be one song: ids ascending, the best pair's confidence (0–100) and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub ids: Vec<i64>,
    pub confidence: u8,
    pub reason: String,
}

/// Lyrics at least this alike (bigram Jaccard) make songs with the same opening words a match.
const LYRICS_ALIKE: f32 = 0.6;
/// Words of lyrics that make up the opening key; shorter lyrics don't match on lyrics alone.
const OPENING_WORDS: usize = 8;
// shortcut: a bucket this big (a title like "Untitled" on hundreds of songs) is skipped, so
// pairs stay bounded; upgrade to a finer key if a real library has a legitimate one this size.
const MAX_BUCKET: usize = 100;

/// The groups among `songs`, most confident first. Buckets songs by normalized title, alternate
/// titles and opening words, and compares lyrics only within a bucket: no all-pairs comparison.
pub fn find(songs: &[Song]) -> Vec<Group> {
    let mut titles: HashMap<String, Vec<(usize, bool)>> = HashMap::new();
    let mut openings: HashMap<String, Vec<usize>> = HashMap::new();
    for (ix, song) in songs.iter().enumerate() {
        let title = normalize_title(&song.title);
        let alts = song.alt_title.split(';').map(normalize_title).filter(|a| !a.is_empty() && *a != title);
        let own = std::iter::once((title.clone(), false)).filter(|(t, _)| !t.is_empty());
        for (key, alt) in own.chain(alts.map(|a| (a, true))) {
            titles.entry(key).or_default().push((ix, alt));
        }
        if let Some(key) = opening(&song.lyrics) {
            openings.entry(key).or_default().push(ix);
        }
    }
    // Candidate pairs (low index first) and how they matched: (same title, same alt title, same opening).
    let mut pairs: HashMap<(usize, usize), (bool, bool, bool)> = HashMap::new();
    for bucket in titles.values().filter(|b| b.len() > 1 && b.len() <= MAX_BUCKET) {
        for (n, &(a, a_alt)) in bucket.iter().enumerate() {
            for &(b, b_alt) in &bucket[n + 1..] {
                if a == b {
                    continue;
                }
                let flags = pairs.entry((a.min(b), a.max(b))).or_default();
                if a_alt || b_alt { flags.1 = true } else { flags.0 = true }
            }
        }
    }
    for bucket in openings.values().filter(|b| b.len() > 1 && b.len() <= MAX_BUCKET) {
        for (n, &a) in bucket.iter().enumerate() {
            for &b in &bucket[n + 1..] {
                pairs.entry((a, b)).or_default().2 = true;
            }
        }
    }

    // All the words only of songs in a pair: most songs are in none.
    let words: HashMap<usize, Vec<String>> =
        pairs.keys().flat_map(|&(a, b)| [a, b]).map(|ix| (ix, lyric_words(&songs[ix].lyrics))).collect();
    let mut bigrams: HashMap<usize, HashSet<(&str, &str)>> = HashMap::new();
    let mut parent: Vec<usize> = (0..songs.len()).collect();
    let mut best: HashMap<usize, (u8, String)> = HashMap::new();
    let mut edges = vec![];
    for (&(a, b), &(title, alt, opening)) in &pairs {
        for ix in [a, b] {
            let pairs_of = || words[&ix].windows(2).map(|w| (w[0].as_str(), w[1].as_str())).collect();
            bigrams.entry(ix).or_insert_with(pairs_of);
        }
        let alike = jaccard(&bigrams[&a], &bigrams[&b]);
        if !title && !alt && !(opening && alike >= LYRICS_ALIKE) {
            continue;
        }
        let points = if title { 40. } else if alt { 30. } else { 0. } + 60. * alike;
        // Shown in Settings → Library → Find duplicates, so in the app's language.
        let mut why = vec![];
        if title {
            why.push(t!("Same title"));
        } else if alt {
            why.push(t!("Same alternate title"));
        }
        if opening {
            why.push(if why.is_empty() { t!("Same opening lines") } else { t!("same opening lines") });
        }
        why.push(t!("lyrics %{percent}% alike", percent = (alike * 100.).round()));
        edges.push((a, b, points.round() as u8, why.join(" · ")));
    }
    // Stable result whatever the hash order: the strongest edge first.
    edges.sort_by(|x, y| y.2.cmp(&x.2).then((x.0, x.1).cmp(&(y.0, y.1))));
    for (a, b, confidence, reason) in edges {
        let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
        if ra != rb {
            parent[rb] = ra;
            let (ea, eb) = (best.remove(&ra), best.remove(&rb));
            let kept = [ea, eb].into_iter().flatten().max_by_key(|e| e.0);
            best.insert(ra, kept.unwrap_or((confidence, reason)));
        }
    }
    let mut members: HashMap<usize, Vec<i64>> = HashMap::new();
    for (ix, song) in songs.iter().enumerate() {
        let r = root(&mut parent, ix);
        if best.contains_key(&r) {
            members.entry(r).or_default().push(song.id);
        }
    }
    let mut groups: Vec<Group> = members
        .into_iter()
        .map(|(r, mut ids)| {
            ids.sort_unstable();
            let (confidence, reason) = best.remove(&r).unwrap_or_default();
            Group { ids, confidence: confidence.min(100), reason }
        })
        .collect();
    groups.sort_by(|a, b| b.confidence.cmp(&a.confidence).then(a.ids.cmp(&b.ids)));
    groups
}

/// The songs of the library with the titles an import brings, to find the one it has with other words: the same title
/// (`whole_title`), lyrics at least `LYRICS_ALIKE` and no other CCLI number. Compared only within a title, as `find`.
pub struct Here(HashMap<String, Vec<HereSong>>);

struct HereSong {
    id: i64,
    ccli: String,
    lyrics: String,
    /// `word_pairs` of the lyrics, worked out at the first comparison.
    pairs: OnceCell<HashSet<(String, String)>>,
}

impl Here {
    /// None yet; `add` takes those with the title of one of `songs`.
    pub fn new(songs: &[Song]) -> Here {
        let titles = songs.iter().map(|s| whole_title(&s.title)).filter(|t| !t.is_empty());
        Here(titles.map(|title| (title, vec![])).collect())
    }

    pub fn add(&mut self, id: i64, title: &str, ccli: &str, lyrics: &str) {
        if let Some(songs) = self.0.get_mut(&whole_title(title)) {
            songs.push(HereSong { id, ccli: digits(ccli), lyrics: lyrics.into(), pairs: OnceCell::new() });
        }
    }

    /// The song here most like `song`, the oldest of equals, and how alike they are: whether both have the one CCLI
    /// number, which counts first, then the share of their word pairs.
    pub fn other_words(&self, song: &Song) -> Option<(i64, (bool, f32))> {
        let songs = self.0.get(&whole_title(&song.title)).filter(|s| (1..=MAX_BUCKET).contains(&s.len()))?;
        let (ccli, pairs) = (digits(&song.ccli), word_pairs(&song.lyrics));
        songs
            .iter()
            .filter(|s| ccli.is_empty() || s.ccli.is_empty() || s.ccli == ccli)
            .map(|s| {
                let alike = jaccard(s.pairs.get_or_init(|| word_pairs(&s.lyrics)), &pairs);
                (s.id, (!ccli.is_empty() && s.ccli == ccli, alike))
            })
            .filter(|(_, (_, alike))| *alike >= LYRICS_ALIKE)
            // `add`ed oldest first, and an equal one doesn't take its place.
            .reduce(|best, next| if next.1 > best.1 { next } else { best })
    }
}

fn digits(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

/// Every two words of the lyrics that follow each other, as `jaccard` compares them. In scripts written without spaces
/// (Chinese, Japanese, Thai, Lao, Burmese, Khmer) a whole line is one word, so there every two characters.
fn word_pairs(lyrics: &str) -> HashSet<(String, String)> {
    let spaceless = |c: char| {
        matches!(c, '\u{e00}'..='\u{eff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}' | '\u{2e80}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}')
    };
    let words: Vec<String> = lyric_words(lyrics)
        .into_iter()
        .flat_map(|w| if w.contains(spaceless) { w.chars().map(String::from).collect() } else { vec![w] })
        .collect();
    words.windows(2).map(|w| (w[0].clone(), w[1].clone())).collect()
}

fn root(parent: &mut [usize], mut ix: usize) -> usize {
    while parent[ix] != ix {
        parent[ix] = parent[parent[ix]];
        ix = parent[ix];
    }
    ix
}

fn jaccard<T: Eq + std::hash::Hash>(a: &HashSet<T>, b: &HashSet<T>) -> f32 {
    let shared = a.intersection(b).count();
    let all = a.len() + b.len() - shared;
    if all == 0 { 0. } else { shared as f32 / all as f32 }
}

/// A title as compared: bracketed parts gone (unless that leaves nothing), accents folded, lower
/// case, punctuation dropped, one leading article dropped. "The Blessing (Live)" -> "blessing".
pub fn normalize_title(title: &str) -> String {
    let mut bare = String::new();
    let mut depth = 0usize;
    for c in title.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ if depth == 0 => bare.push(c),
            _ => {}
        }
    }
    let words = fold_words(&bare);
    if words.is_empty() { whole_title(title) } else { without_article(words) }
}

/// `normalize_title` with the bracketed parts kept: "(Live)" names another version, not other words for the same one.
fn whole_title(title: &str) -> String {
    without_article(fold_words(title))
}

fn without_article(mut words: Vec<String>) -> String {
    if words.len() > 1 && matches!(words[0].as_str(), "the" | "a" | "an") {
        words.remove(0);
    }
    words.join(" ")
}

/// The lyrics' words as compared: no chords, chord-only lines or `[Section]` markers, accents
/// folded, lower case, punctuation dropped.
fn lyric_words(lyrics: &str) -> Vec<String> {
    lyric_lines(lyrics).flat_map(|l| fold_words(&l)).collect()
}

/// The first `OPENING_WORDS` of `lyric_words` joined, read no further; None for shorter lyrics.
fn opening(lyrics: &str) -> Option<String> {
    let words: Vec<String> = lyric_lines(lyrics).flat_map(|l| fold_words(&l)).take(OPENING_WORDS).collect();
    (words.len() == OPENING_WORDS).then(|| words.join(" "))
}

/// The lines of `chords::strip_lyrics` without its `[Section]` markers, one at a time (a line that is a marker once
/// its chords are gone too).
pub(crate) fn lyric_lines(lyrics: &str) -> impl Iterator<Item = std::borrow::Cow<'_, str>> {
    use crate::chords::{is_chord_line, is_section, strip};
    lyrics.lines().filter(|l| !is_section(l) && !is_chord_line(l)).map(strip).filter(|l| !is_section(l))
}

/// Lower-case words of letters and digits, accents folded; an apostrophe joins (`don't` -> `dont`).
pub(crate) fn fold_words(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut word = String::new();
    for c in s.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            word.push(fold(c));
        } else if !matches!(c, '\'' | '’') && !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// A lower-case Latin letter without its accent.
// shortcut: Latin-1 and common Latin Extended-A letters only (no Unicode decomposition crate in the
// tree); upgrade if songs in Vietnamese or another script with stacked marks need matching.
pub(crate) fn fold(c: char) -> char {
    if c.is_ascii() {
        return c;
    }
    const FOLDS: [(&str, char); 13] = [
        ("àáâãäåāăą", 'a'),
        ("çćĉċč", 'c'),
        ("ďđ", 'd'),
        ("èéêëēĕėęě", 'e'),
        ("ĝğġģ", 'g'),
        ("ìíîïĩīĭįı", 'i'),
        ("ñńņňŉ", 'n'),
        ("òóôõöøōŏő", 'o'),
        ("ŕŗř", 'r'),
        ("śŝşšș", 's'),
        ("ùúûüũūŭůűų", 'u'),
        ("ýÿŷ", 'y'),
        ("žźż", 'z'),
    ];
    FOLDS.iter().find(|(from, _)| from.contains(c)).map_or(c, |(_, to)| *to)
}

/// The `duplicates_dismissed` setting: id sets the operator said are not duplicates.
pub fn parse_dismissed(value: Option<&str>) -> Vec<Vec<i64>> {
    value.and_then(|v| serde_json::from_str(v).ok()).unwrap_or_default()
}

/// Whether the operator already said `group`'s songs are not duplicates: every song in it was in
/// one dismissed set. A song joining the group later offers it again.
pub fn is_dismissed(group: &Group, dismissed: &[Vec<i64>]) -> bool {
    dismissed.iter().any(|set| group.ids.iter().all(|id| set.contains(id)))
}

/// `dismissed` with `group` added, as the setting's JSON.
pub fn dismiss(dismissed: &[Vec<i64>], group: &Group) -> String {
    let mut all = dismissed.to_vec();
    all.push(group.ids.clone());
    serde_json::to_string(&all).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: i64, title: &str, lyrics: &str) -> Song {
        Song { id, title: title.into(), lyrics: lyrics.into(), ..Song::default() }
    }

    #[test]
    fn titles_normalize() {
        assert_eq!(normalize_title("The Blessing (Live)"), "blessing");
        assert_eq!(normalize_title("  BLESSING!!"), "blessing");
        assert_eq!(normalize_title("Cómo Agradecer"), "como agradecer");
        assert_eq!(normalize_title("A Mighty Fortress [Hymn]"), "mighty fortress");
        assert_eq!(normalize_title("10,000 Reasons (Bless the Lord)"), "10 000 reasons");
        assert_eq!(normalize_title("Don't Give Up"), "dont give up");
        // Only an article word is dropped, and never the whole title.
        assert_eq!(normalize_title("Anthem"), "anthem");
        assert_eq!(normalize_title("The"), "the");
        assert_eq!(normalize_title("(Live)"), "live");
    }

    #[test]
    fn lyrics_ignore_chords_and_sections() {
        let words = lyric_words("[Verse 1]\n[G]Amazing [C]grace, how\n[G] [D]\nsweet\n[G][Chorus]\nend");
        assert_eq!(words, ["amazing", "grace", "how", "sweet", "end"]);
        let opened = opening("[V1]\none two three\n[C] [G]\nfour five six seven eight nine");
        assert_eq!(opened.as_deref(), Some("one two three four five six seven eight"));
        assert_eq!(opening("one two three four five six seven"), None);
    }

    const GRACE: &str = "[Verse 1]\nAmazing grace how sweet the sound\nThat saved a wretch like me\n\
                         I once was lost but now am found\nWas blind but now I see";

    #[test]
    fn groups_by_title_alt_title_and_lyrics() {
        let songs = [
            song(1, "Amazing Grace", GRACE),
            song(2, "amazing grace (live)", &format!("[G]{GRACE}")),
            song(3, "My Chains Are Gone", &GRACE.replace("[Verse 1]", "[V1]")),
            song(4, "Holy", "Holy holy holy"),
            song(5, "Holy!", "A different song entirely about holiness and light"),
            Song { alt_title: "Here I Am To Worship".into(), ..song(6, "Light of the World", "You came down") },
            song(7, "Here I Am to Worship", "Light of the world you stepped down"),
            song(8, "Unrelated", "Nothing like the others at all in any way whatsoever"),
        ];
        let groups = find(&songs);
        let ids: Vec<&[i64]> = groups.iter().map(|g| g.ids.as_slice()).collect();
        assert_eq!(ids, [&[1, 2, 3][..], &[4, 5], &[6, 7]]);
        assert_eq!(groups[0].confidence, 100);
        assert!(groups[0].reason.starts_with("Same title"), "{}", groups[0].reason);
        assert!(groups[2].reason.starts_with("Same alternate title"), "{}", groups[2].reason);
        // Same title but different lyrics ranks below same title and same lyrics.
        assert!(groups[1].confidence < groups[0].confidence);
    }

    #[test]
    fn same_opening_needs_alike_lyrics() {
        let a = "one two three four five six seven eight nine ten eleven twelve";
        let b = "one two three four five six seven eight completely other words follow from here on and on";
        assert!(find(&[song(1, "A", a), song(2, "B", b)]).is_empty());
        assert_eq!(find(&[song(1, "A", a), song(2, "B", &format!("{a} thirteen"))]).len(), 1);
    }

    #[test]
    fn dismissed_groups_are_remembered() {
        let group = Group { ids: vec![3, 9], confidence: 90, reason: String::new() };
        let saved = dismiss(&parse_dismissed(None), &group);
        let dismissed = parse_dismissed(Some(&saved));
        assert!(is_dismissed(&group, &dismissed));
        assert!(!is_dismissed(&Group { ids: vec![3, 9, 12], ..group.clone() }, &dismissed));
        assert!(parse_dismissed(Some("not json")).is_empty());
    }

    #[test]
    fn five_thousand_songs_with_other_words_are_found_fast() -> anyhow::Result<()> {
        // A whole database imported again, every song with a word changed, and the same title on half a thousand.
        let word = |n: usize, i: usize| format!("w{}", (n * 31 + i * i * 7) % 3000);
        let words = |n: usize| format!("s{n} {}", (0..150).map(|i| word(n, i)).collect::<Vec<_>>().join(" "));
        let title = |n: usize| if n.is_multiple_of(10) { "Untitled".into() } else { format!("Song {n}") };
        let here: Vec<Song> = (0..5000).map(|n| song(0, &title(n), &words(n))).collect();
        let fixed: Vec<Song> = here.iter().map(|s| Song { lyrics: format!("{} amen", s.lyrics), ..s.clone() }).collect();
        let db = crate::db::Db::open_in_memory()?;
        assert_eq!(db.add_songs(&here)?.0, 5000);
        let started = std::time::Instant::now();
        let (new, other) = db.sort_songs(&fixed)?;
        let took = started.elapsed();
        println!("5,000 songs here with other words: found in {took:?}");
        // Too many of one title to compare: added, as before.
        assert_eq!((new.len(), other.len()), (500, 4500));
        assert!(took < std::time::Duration::from_secs(20), "took {took:?}");
        let started = std::time::Instant::now();
        assert_eq!(db.add_other_words(&other, crate::db::Words::New)?.1.len(), 4500);
        println!("4,500 songs changed in {:?}", started.elapsed());
        Ok(())
    }

    #[test]
    fn ten_thousand_songs_are_fast() {
        // A deterministic word soup: every song unique, plus 50 imported twice under a variant title.
        let mut seed = 42u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        let vocab: Vec<String> = (0..3000).map(|n| format!("w{n}")).collect();
        let mut songs: Vec<Song> = (0..10_000)
            .map(|n| {
                let lyrics: Vec<&str> = (0..150).map(|_| vocab[next() % vocab.len()].as_str()).collect();
                let title = format!("{} {}", vocab[next() % vocab.len()], vocab[next() % vocab.len()]);
                song(n as i64 + 1, &title, &lyrics.join(" "))
            })
            .collect();
        for n in 0..50 {
            let original = songs[n as usize].clone();
            let copy = Song { id: 20_000 + n, title: format!("{} (Live)", original.title), ..original };
            songs.push(copy);
        }
        let started = std::time::Instant::now();
        let groups = find(&songs);
        assert!(started.elapsed() < std::time::Duration::from_secs(20), "took {:?}", started.elapsed());
        assert!(groups.iter().filter(|g| g.confidence == 100).count() >= 50);
    }
}
