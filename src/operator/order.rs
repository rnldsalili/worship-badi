//! *New service from a list…*: a pasted order of service becomes a service, a line at a time: a song by its title, a
//! Bible passage, else a header. A guess says so in its note. Nothing is loaded or shown.
use super::*;
use crate::bible::Reference;
use crate::db::ServiceItem;
use crate::duplicates::{fold_words, normalize_title};
use crate::find::Typed;
use crate::listener::{self, BookNames, Hit};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};

actions!(operator, [NewServiceFromList]);

/// Lines the notice names as not found.
const MAX_NAMED: usize = 5;
/// Words that say a line is a song, in the app's languages: "Opening song: …", "Hymn 245 …". Not "awit", a psalm too.
const SONG_WORDS: [&str; 18] = [
    "song", "songs", "hymn", "hymns", "kanta", "himno", "cancion", "canto", "cantico", "hino", "louvor", "musica", "찬양", "찬송",
    "찬송가", "lagu", "nyanyian", "pujian",
];

/// A song's title as a line is compared with it.
struct Title {
    id: i64,
    title: String,
    words: Vec<String>,
    /// The title and the alternate ones, without brackets or a leading article.
    names: Vec<String>,
}

impl Title {
    fn new((id, title, alt): (i64, String, String)) -> Title {
        let names = std::iter::once(title.as_str()).chain(alt.split(';')).map(normalize_title).filter(|n| !n.is_empty()).collect();
        Title { id, words: fold_words(&title), names, title }
    }
}

/// What a line of the list is.
#[derive(Debug, PartialEq)]
enum Found {
    /// A song, by id and title.
    Song(i64, String),
    Passages(Vec<Reference>),
    Nothing,
}

#[derive(Debug, PartialEq)]
struct Line {
    /// As written, and without its bullet, number, time and length.
    written: String,
    text: String,
    found: Found,
    /// Not word for word what was found: its item's note shows the line.
    guess: bool,
}

/// `text` after the number ("1.", "2)") or the time ("10:00 am", "9.30") it starts with.
fn after_number(text: &str) -> Option<&str> {
    let digits = |text: &str| text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let n = digits(text);
    if !(1..=3).contains(&n) {
        return None;
    }
    let after = text[n..].strip_prefix([':', '.', 'h', ')'])?;
    if digits(after) == 2 && !text[n..].starts_with(')') {
        let after = &after[2..];
        let half = ["am", "pm", "a.m.", "p.m."].iter().find_map(|half| {
            let time = after.trim_start();
            let rest = time.get(half.len()..).filter(|_| time[..half.len()].eq_ignore_ascii_case(half))?;
            (!rest.starts_with(char::is_alphanumeric)).then_some(rest)
        });
        return half.or(Some(after).filter(|a| a.starts_with(|c: char| c.is_whitespace() || "-–—".contains(c))));
    }
    (digits(after) == 0 && !text[n..].starts_with([':', 'h'])).then_some(after)
}

/// `text` without the length it ends with: "(5 min)".
fn without_length(text: &str) -> &str {
    let end = text.trim_end_matches(|c: char| c.is_whitespace() || ".)]".contains(c));
    let number = end.trim_end_matches(char::is_alphabetic);
    let unit = end[number.len()..].to_lowercase();
    let rest = number.trim_end().trim_end_matches(|c: char| c.is_ascii_digit());
    let is_length = matches!(unit.as_str(), "min" | "mins" | "minute" | "minutes") && rest.len() < number.trim_end().len();
    if is_length { rest.trim_end_matches(|c: char| c.is_whitespace() || "([-–—,".contains(c)) } else { text }
}

/// A line without its bullets, number, time and length.
fn clean(line: &str) -> &str {
    let mut text = line.trim();
    loop {
        let rest = text.trim_start_matches(|c: char| c.is_whitespace() || "-–—•·*▪◦●○#>".contains(c));
        let rest = after_number(rest).unwrap_or(rest);
        if rest.len() == text.len() {
            break;
        }
        text = rest;
    }
    Some(without_length(text)).filter(|text| text.contains(char::is_alphanumeric)).unwrap_or(line.trim())
}

/// What follows the label a line starts with, and whether the label says it is a song: "Opening song: Amazing Grace",
/// "Hymn 245 Amazing Grace", "Reading - John 3".
fn after_label(text: &str) -> Option<(bool, &str)> {
    let says = |rest: &str| rest.contains(char::is_alphanumeric);
    let is_song = |words: &[String]| words.iter().any(|w| SONG_WORDS.contains(&w.as_str()));
    let rest = text.trim_start_matches(char::is_alphabetic);
    let after = rest.trim_start_matches(|c: char| c.is_whitespace() || c.is_ascii_digit() || "#.:)-–—".contains(c));
    if is_song(&fold_words(&text[..text.len() - rest.len()])) && after.len() < rest.trim_start().len() && says(after) {
        return Some((true, after));
    }
    let (at, separator) = [": ", " - ", " – ", " — "].iter().filter_map(|s| Some((text.find(s)?, s))).min_by_key(|s| s.0)?;
    let (label, after) = (fold_words(&text[..at]), text[at + separator.len()..].trim());
    ((1..=3).contains(&label.len()) && says(after)).then(|| (is_song(&label), after))
}

/// The song whose title `text` comes close to. A single word must be the whole title, brackets aside: every order of
/// service has its "Welcome" and "Prayer".
fn guess(text: &str, titles: &[Title]) -> Option<usize> {
    let named = |text: &str| {
        let name = normalize_title(text);
        titles.iter().position(|t| t.names.contains(&name))
    };
    let before = ["(", "[", ",", "/", "|", " - ", " – ", " — "].iter().filter_map(|s| text.find(s)).min().map(|at| &text[..at]);
    let words = fold_words(text);
    let several = || titles.iter().enumerate().filter(|(_, t)| words.len() > 1 && t.words.len() > 1);
    named(text)
        .or_else(|| before.and_then(named))
        // The title, then something more: "Amazing Grace John Newton in G".
        .or_else(|| several().filter(|(_, t)| words.starts_with(&t.words)).max_by_key(|(ix, t)| (t.words.len(), usize::MAX - ix)).map(|t| t.0))
        // Words of the title.
        .or_else(|| several().filter(|(_, t)| words.iter().all(|w| t.words.contains(w))).min_by_key(|(_, t)| t.words.len()).map(|t| t.0))
        // The same, misspelled.
        .or_else(|| {
            let typed: Vec<(&String, Typed)> = words.iter().map(|w| (w, Typed::new(w))).collect();
            let edits = |t: &Title| {
                let nearest = |(word, typed): &(&String, Typed)| {
                    t.words.iter().filter_map(|known| if known == *word { Some((0, 0)) } else { typed.distance(known) }).min()
                };
                typed.iter().map(|word| nearest(word).map(|d| usize::from(d.0))).sum::<Option<usize>>()
            };
            several().filter_map(|(ix, t)| Some(((edits(t)?, t.words.len()), ix))).min().map(|(_, ix)| ix)
        })
}

/// Reads `list`, a line for each item: an exact title, a reference (`passages` finds those the Bible has), then the
/// closest title; a line that says it is a song is one before it is a passage. Lines without a word in them are left out.
fn read_list(list: &str, titles: &[Title], passages: impl Fn(&str) -> Vec<Hit>) -> Vec<Line> {
    let lines = list.lines().map(str::trim).filter(|line| line.contains(char::is_alphanumeric));
    lines
        .map(|written| {
            let text = clean(written);
            let label = after_label(text);
            let (is_song, named) = match label {
                Some((true, after)) => (true, after),
                _ => (false, text),
            };
            // "2 Amazing Grace", but "1 John 4" is no song's number.
            let bare = named.trim_start_matches(|c: char| c.is_ascii_digit());
            let bare = if bare.starts_with(' ') { bare.trim_start() } else { named };
            let same = |text: &str| {
                let words = fold_words(text);
                titles.iter().position(|t| !words.is_empty() && t.words == words)
            };
            let song = |ix: usize| Found::Song(titles[ix].id, titles[ix].title.clone());
            let passage = || {
                let hits = passages(named);
                let mut at = 0;
                let mut more = String::new();
                for hit in &hits {
                    more += &named[at..hit.span.start];
                    at = hit.span.end;
                }
                more += &named[at..];
                let more = more.contains(char::is_alphanumeric);
                (!hits.is_empty()).then(|| (Found::Passages(hits.into_iter().map(|hit| hit.reference).collect()), more))
            };
            let close = || {
                let texts = [Some(named), Some(bare), label.map(|l| l.1)];
                texts.into_iter().flatten().find_map(|text| guess(text, titles)).map(|ix| (song(ix), true))
            };
            let (found, guess) = [written, named, bare]
                .into_iter()
                .find_map(same)
                .map(|ix| (song(ix), false))
                .or_else(|| if is_song { close().or_else(passage) } else { passage().or_else(close) })
                .unwrap_or((Found::Nothing, false));
            Line { written: written.into(), text: text.into(), found, guess }
        })
        .collect()
}

/// `read_list` with the songs of the library and, when there is one, the Bible `bible`, whose books are `books`.
fn read_with(db: &Db, list: &str, bible: Option<i64>, books: &[Book]) -> anyhow::Result<Vec<Line>> {
    let titles: Vec<Title> = db.song_titles()?.into_iter().map(Title::new).collect();
    let names = BookNames::written(books);
    Ok(read_list(list, &titles, |text| hits(db, text, &names, bible, books)))
}

/// The references in `text` that `bible` has the verses of.
fn hits(db: &Db, text: &str, names: &BookNames, bible: Option<i64>, books: &[Book]) -> Vec<Hit> {
    let has = |hit: &Hit| {
        let verses = bible.and_then(|bible| db.passage_verses(bible, &hit.reference).inspect_err(|e| log::error!("{e:#}")).ok());
        verses.is_some_and(|verses| hit.reference.missing(&verses).is_none())
    };
    listener::written(text, names, books).into_iter().filter(has).collect()
}

/// The passages named in `text`, each once, in order. Line by line: the number a verse or a point starts with is no part
/// of the reference above it.
pub(super) fn passages(db: &Db, text: &str, bible: Option<i64>, books: &[Book]) -> Vec<Reference> {
    let names = BookNames::written(books);
    let mut found: Vec<Reference> = vec![];
    for hit in text.lines().flat_map(|line| hits(db, line, &names, bible, books)) {
        if !found.contains(&hit.reference) {
            found.push(hit.reference);
        }
    }
    found
}

impl Operator {
    /// *New service from a list…* in the services menu and the palette: the dialog the list is pasted into.
    pub(super) fn new_from_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let list = cx.new(|cx| TextareaState::new(window, cx).placeholder(t!("1. Amazing Grace\n2. Reading: John 3:16-18\n3. Sermon")));
        cx.subscribe_in(&list, window, |this, list, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { secondary: true, .. }) {
                this.read_order(list.read(cx).value().to_string(), window, cx);
            }
        })
        .detach();
        let this = cx.entity().downgrade();
        let field = list.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let (this, text) = (this.clone(), list.clone());
            let hint = t!("Paste the order of service, one item on each line. Songs and Bible passages are looked up; the rest become headers.");
            let body = v_flex()
                .gap_2()
                .child(div().text_sm().text_color(cx.theme().muted_foreground).child(hint))
                .child(Textarea::new(&list).h(px(280.)).aria_label(t!("Order of service")));
            dialog.title(t!("New service from a list")).w(scaled_px(520., cx)).child(body).footer(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(Button::new("cancel").label(t!("Cancel")).on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(Button::new("create").primary().label(t!("Create")).tooltip(key_label("secondary-enter")).on_click(
                        move |_, window, cx| {
                            let text = text.read(cx).value().to_string();
                            _ = this.update(cx, |this, cx| this.read_order(text, window, cx));
                        },
                    )),
            )
        });
        field.update(cx, |s, cx| s.focus(window, cx));
    }

    /// Looks the pasted `list` up in the background and makes a service of it.
    fn read_order(&mut self, list: String, window: &mut Window, cx: &mut Context<Self>) {
        if !list.contains(char::is_alphanumeric) {
            return;
        }
        window.close_dialog(cx);
        let (file, bible, books) = (self.db.file(), self.bibles.get(self.bible_ix).map(|b| b.0), self.books.clone());
        cx.spawn_in(window, async move |this, cx| {
            // Through a connection of its own: the outputs draw on this thread.
            let lines = cx
                .background_spawn(async move {
                    let file = file.ok_or_else(|| anyhow::anyhow!("the library isn't a file"))?;
                    read_with(&Db::open_read_only(&file)?, &list, bible, &books)
                })
                .await;
            _ = this.update_in(cx, |this, window, cx| {
                if let Some(lines) = this.report(lines, window, cx) {
                    this.create_from(lines, window, cx);
                }
            });
        })
        .detach();
    }

    /// A new service, open and being named, of what the list's lines are.
    fn create_from(&mut self, lines: Vec<Line>, window: &mut Window, cx: &mut Context<Self>) {
        let (mut items, mut missing) = (vec![], vec![]);
        for line in lines {
            let note = if line.guess { t!("From the list: %{line}", line = line.written).into() } else { String::new() };
            let found: Vec<Item> = match line.found {
                Found::Song(id, title) => vec![Item::song(id, title)],
                Found::Passages(references) => references.iter().filter_map(|r| self.passage(r)).collect(),
                Found::Nothing => vec![],
            };
            if found.is_empty() {
                let note = t!("Not found in the library").into();
                items.push(ServiceItem { note, ..ServiceItem::new(Item::Header { title: line.text.clone() }) });
                missing.push(line.text);
            }
            items.extend(found.into_iter().map(|item| ServiceItem { note: note.clone(), ..ServiceItem::new(item) }));
        }
        let added = items.len() - missing.len();
        if self.new_service(window, cx).is_none() || self.save_service(items, window, cx).is_none() {
            return;
        }
        self.set_tab(2, window, cx);
        self.start_rename(window, cx);
        let mut named: Vec<String> = missing.iter().take(MAX_NAMED).map(|line| palette::excerpt(line, 40)).collect();
        named.extend((missing.len() > MAX_NAMED).then(|| "…".into()));
        let done = match missing.len() {
            0 => t!("Items added: %{added}", added = added),
            n => t!("Items added: %{added}. Not found: %{count} (%{lines})", added = added, count = n, lines = named.join(", ")),
        };
        window.push_notification(Notification::success(done), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{BookNames, Found, Title, clean, passages, read_list};
    use crate::bible::{Book, ParsedBible, STANDARD_BOOKS, Verse, reference_label};
    use crate::listener::written;

    /// What each line of a list is: a song's title, references or the header's text; "?" before a guess.
    fn read(list: &str) -> Vec<String> {
        let songs = [
            ("Amazing Grace", "Sublime Gracia"), ("Amazing Grace (My Chains Are Gone)", ""), ("10,000 Reasons", ""), ("How Great Thou Art", ""),
            ("Oceans (Where Feet May Fail)", ""), ("Holy, Holy, Holy", ""), ("Sweet Hour of Prayer", ""), ("You Are Welcome Here", ""),
            ("The Lord's Prayer", ""), ("Psalm 23 (Surely Goodness)", ""), ("Build My Life", ""), ("3:16", ""), ("Grace", ""),
        ];
        let titles: Vec<Title> = songs.iter().zip(1..).map(|((t, alt), id)| Title::new((id, t.to_string(), alt.to_string()))).collect();
        let books: Vec<Book> =
            STANDARD_BOOKS.iter().zip(1..).map(|(name, number)| Book { number, name: name.to_string() }).collect();
        let names = BookNames::written(&books);
        let lines = read_list(list, &titles, |text| written(text, &names, &books));
        let shown = lines.into_iter().map(|line| {
            let found = match line.found {
                Found::Song(_, title) => title,
                Found::Passages(r) => {
                    r.iter().map(|r| reference_label(STANDARD_BOOKS[r.book as usize - 1], r)).collect::<Vec<_>>().join(" + ")
                }
                Found::Nothing => format!("[{}]", line.text),
            };
            if line.guess { format!("?{found}") } else { found }
        });
        shown.collect()
    }

    #[test]
    fn a_list_is_read_line_by_line() {
        for (line, expected) in [
            // As written, numbered, timed, with a bullet, a length or a label.
            ("Amazing Grace", "Amazing Grace"),
            ("amazing grace!", "Amazing Grace"),
            ("1. Amazing Grace", "Amazing Grace"),
            ("2 Amazing Grace", "Amazing Grace"),
            ("3) 10:05 am – Amazing Grace (5 min)", "Amazing Grace"),
            ("10:00–10:05 • Amazing Grace", "Amazing Grace"),
            ("Song: Amazing Grace", "Amazing Grace"),
            ("Opening song - Amazing Grace", "Amazing Grace"),
            ("Hymn 245 Amazing Grace", "Amazing Grace"),
            ("10,000 Reasons", "10,000 Reasons"),
            ("4. 10,000 Reasons", "10,000 Reasons"),
            ("3:16", "3:16"),
            // Guesses: an alternate title, something more or less, a slip of the finger.
            ("Sublime Gracia", "?Amazing Grace"),
            ("Amazing Grace - John Newton, key of G", "?Amazing Grace"),
            ("Amazing Grace my chains are gone", "Amazing Grace (My Chains Are Gone)"),
            ("Oceans", "?Oceans (Where Feet May Fail)"),
            ("Oceans - Hillsong", "?Oceans (Where Feet May Fail)"),
            ("How graet thou art", "?How Great Thou Art"),
            ("Buld My Life", "?Build My Life"),
            ("Lord's Prayer", "?The Lord's Prayer"),
            ("Response: Build My Life", "?Build My Life"),
            ("Song: Psalm 23", "?Psalm 23 (Surely Goodness)"),
            // References, with what else is on the line.
            ("John 3:16", "John 3:16"),
            ("- 1 John 4:7-8", "1 John 4:7–8"),
            ("1. 1 John 4:7, 9", "1 John 4:7, 9"),
            ("Psalm 23", "Psalms 23"),
            ("Psalm 23 (5 min)", "Psalms 23"),
            ("Reading: Rom. 8:28-39 (NIV)", "?Romans 8:28–39"),
            ("Isaiah 53:5 and Romans 5:8", "?Isaiah 53:5 + Romans 5:8"),
            ("Mic 6:8", "Micah 6:8"),
            // A microphone and a person.
            ("Mic 2 - Sarah", "[Mic 2 - Sarah]"),
            ("Dan 2 songs", "[Dan 2 songs]"),
            // Neither: one word is only the title it is.
            ("Welcome", "[Welcome]"),
            ("Prayer", "[Prayer]"),
            ("6. Offering (10 min)", "[Offering]"),
            ("Sermon: The road home", "[Sermon: The road home]"),
            ("Song 1", "[Song 1]"),
            ("10:00", "[10:00]"),
        ] {
            assert_eq!(read(line), [expected], "{line}");
        }
        // Blank lines and rules are no items.
        assert_eq!(read("Welcome\r\n\r\n-----\n  Amazing Grace\n"), ["[Welcome]", "Amazing Grace"]);
        // Every script, and cuts at any byte.
        for line in ["찬양: 놀라운 은혜", "¡Aleluya! – ñandú (5 min)", "١. سلام", "10h", "1:", "3)", "(min)", "5 min", "–", "é:ñ - ü"] {
            assert!(!clean(line).is_empty());
            _ = read(line);
        }
    }

    #[test]
    fn passages_are_the_ones_the_bible_has_each_once() {
        let db = crate::db::Db::open_in_memory().unwrap();
        let books = vec![Book { number: 43, name: "John".into() }];
        let verse = |verse: u32| Verse { book: 43, chapter: 3, verse, last: verse, text: format!("Verse {verse}") };
        let bible = ParsedBible { name: "Test".into(), books: books.clone(), verses: (1..=20).map(verse).collect(), copyright: String::new() };
        let bible = db.import_bible(&bible).unwrap();
        let notes = "Text: John 3:16.\nAgain John 3:16, then Jn 3:17-18; not John 3:99 and not Rom. 8:28.";
        let found = passages(&db, notes, Some(bible), &books);
        assert_eq!(found.iter().map(|r| reference_label("John", r)).collect::<Vec<_>>(), ["John 3:16", "John 3:17–18"]);
        assert!(passages(&db, notes, None, &books).is_empty());
        for (notes, expected) in [
            ("John 3:1-5\n1 There was a man of the Pharisees", "John 3:1–5"),
            ("John 3:16-17\n16 For God so loved", "John 3:16–17"),
            ("1. Read John 3\r\n2. Pray", "John 3"),
        ] {
            let found = passages(&db, notes, Some(bible), &books);
            assert_eq!(found.iter().map(|r| reference_label("John", r)).collect::<Vec<_>>(), [expected], "{notes}");
        }
    }
}
