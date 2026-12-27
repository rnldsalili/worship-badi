//! Run on the server's thread with a read-only connection of its own, so a phone typing never waits for the main
//! thread nor holds it up; a library without a file (tests) answers them on the main thread instead.
use super::command::{Answer, Command, Refusal};
use crate::bible;
use crate::db::{Db, Song};
use crate::find;
use serde_json::{Value, json};

/// A phone's screen shows fewer.
pub const MAX_HITS: usize = 30;
/// Shorter text doesn't search the verses (as in the ⌘K palette): "jo" would match thousands.
const MIN_VERSE_QUERY: usize = 3;
/// A verse or a song's first line is cut after this many characters.
const MAX_TEXT: usize = 240;

pub fn run(db: &Db, command: &Command) -> Answer {
    let found = match command {
        Command::Books { bible } => books(db, *bible),
        Command::FindVerses { bible, text } => verses(db, *bible, text.trim()),
        Command::FindSongs { text } => songs(db, text.trim()),
        _ => return Ok(None),
    };
    found.map(Some).map_err(|e| {
        log::error!("a phone's search: {e:#}");
        Refusal::Busy
    })
}

fn books(db: &Db, bible: i64) -> anyhow::Result<Value> {
    let chapters = db.chapter_counts(bible)?;
    let books = db.books(bible)?.into_iter();
    Ok(books.map(|b| json!([b.number, b.name, chapters.get(&b.number).copied().unwrap_or(0)])).collect())
}

/// A reference: `{"reference": {label, book, chapter, start, end, more, missing, count, verses: [[n, text]…]}}`:
/// `more` as `Command::Passage` takes it back, `missing` null or the chapter and verse this Bible doesn't have (nothing
/// loads then), `count` the chapter's last verse (0: no such chapter), `n` "4:1" in a later chapter. A book's start is one
/// too (`jo` is Joshua 1, the lowest-numbered book it starts, as `suggest_book` reads it), so the label is the hint
/// as the phone types. Else words: `{"verses": [{label, book, chapter, verse, text}…]}`, the exact phrase first, as
/// in the operator's Bible tab. With none, `"suggestion": {label, book, chapter, start, end, more}` when a misspelled
/// book name must mean that passage: the phone only asks. Or `"close": words`: no verse has the words typed, and these
/// were looked for instead.
fn verses(db: &Db, bible: i64, text: &str) -> anyhow::Result<Value> {
    let books = db.books(bible)?;
    let name = |number: u32| books.iter().find(|b| b.number == number).map_or("", |b| b.name.as_str());
    if let Some(r) = bible::parse_reference(text, &books) {
        let chapters = db.chapters(bible, &r)?;
        let shown: Vec<Value> = chapters
            .iter()
            .filter(|v| r.contains(v))
            .take(MAX_HITS)
            .map(|v| match v.chapter == r.chapter {
                true => json!([v.verse, cut(&v.text)]),
                false => json!([format!("{}:{}", v.chapter, v.verse), cut(&v.text)]),
            })
            .collect();
        return Ok(json!({ "reference": {
            "label": bible::reference_label(name(r.book), &r),
            "book": r.book,
            "chapter": r.chapter,
            "start": r.verse_start,
            "end": r.verse_end,
            "more": r.more,
            "missing": r.missing(&chapters),
            "count": chapters.iter().rfind(|v| v.chapter == r.chapter).map_or(0, |v| v.last),
            "verses": shown,
        }}));
    }
    let long_enough = text.chars().count() >= MIN_VERSE_QUERY;
    let hits = if long_enough { db.search_verses(bible, text, MAX_HITS)? } else { vec![] };
    let rows = |hits: &[bible::Verse]| -> Vec<Value> {
        let row = |v: &bible::Verse| {
            json!({
                "label": format!("{} {}:{}", name(v.book), v.chapter, v.label()),
                "book": v.book,
                "chapter": v.chapter,
                "verse": v.verse,
                "text": cut(&v.text),
            })
        };
        hits.iter().map(row).collect()
    };
    let has = |r: &bible::Reference| db.passage_verses(bible, r).is_ok_and(|verses| r.missing(&verses).is_none());
    if hits.is_empty() && let Some(r) = bible::suggest_reference(text, &books, has) {
        return Ok(json!({ "verses": [], "suggestion": {
            "label": bible::reference_label(name(r.book), &r),
            "book": r.book,
            "chapter": r.chapter,
            "start": r.verse_start,
            "end": r.verse_end,
            "more": r.more,
        }}));
    }
    if hits.is_empty() && long_enough && let Some((meant, close)) = db.close_verses(bible, text, MAX_HITS)? {
        return Ok(json!({ "verses": rows(&close), "close": meant }));
    }
    Ok(json!({ "verses": rows(&hits) }))
}

/// `[{id, title, author, line}…]`: `line` the lyric line it was found by, else the song's first. `"close": true` too
/// when nothing matches and these only come close.
fn songs(db: &Db, text: &str) -> anyhow::Result<Value> {
    // The rows, then their lyrics alone: no named arrangements, which a phone never shows.
    let (heads, close) = db.find_songs(text, MAX_HITS)?;
    let songs: std::collections::HashMap<i64, Song> =
        db.bare_songs(&heads.iter().map(|h| h.id).collect::<Vec<_>>())?.into_iter().map(|s| (s.id, s)).collect();
    let rows = heads.iter().map(|head| {
        let song = songs.get(&head.id);
        let found = song.filter(|_| head.in_lyrics).and_then(|song| find::matching_line(song, text, close));
        let line = found.or_else(|| find::first_lines(&song?.lyrics, 1).pop()).unwrap_or_default();
        let mut row = json!({ "id": head.id, "title": head.title, "author": head.author, "line": cut(&line) });
        if close {
            row["close"] = true.into();
        }
        row
    });
    Ok(Value::Array(rows.collect()))
}

fn cut(text: &str) -> String {
    match text.char_indices().nth(MAX_TEXT) {
        Some((at, _)) => format!("{}…", text[..at].trim_end()),
        None => text.to_string(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{Command, run};
    use crate::db::{Db, Song};
    use serde_json::{Value, json};

    /// "QAV": Joshua 1:1, Psalms 23:1–2 and John 3:16–18. Joshua comes before John, as in a whole Bible: a bare
    /// `jo` is Joshua.
    pub(crate) const BIBLE: &str = r#"<?xml version="1.0" encoding="utf-8"?><XMLBIBLE biblename="QAV">
        <BIBLEBOOK bnumber="6" bname="Joshua"><CHAPTER cnumber="1">
            <VERS vnumber="1">Now after the death of Moses the servant of the Lord it came to pass.</VERS></CHAPTER></BIBLEBOOK>
        <BIBLEBOOK bnumber="19" bname="Psalms"><CHAPTER cnumber="23">
            <VERS vnumber="1">The Lord is my shepherd; I shall not want.</VERS>
            <VERS vnumber="2">He maketh me to lie down in green pastures.</VERS></CHAPTER></BIBLEBOOK>
        <BIBLEBOOK bnumber="43" bname="John"><CHAPTER cnumber="1"><VERS vnumber="1">In the beginning was the Word.</VERS></CHAPTER>
        <CHAPTER cnumber="3">
            <VERS vnumber="16">For God so loved the world, that he gave his only begotten Son.</VERS>
            <VERS vnumber="17">For God sent not his Son into the world to condemn the world.</VERS>
            <VERS vnumber="18">He that believeth on him is not condemned.</VERS></CHAPTER></BIBLEBOOK>
    </XMLBIBLE>"#;

    pub(crate) fn fill(db: &Db) -> i64 {
        let song = |title: &str, author: &str, lyrics: &str| Song {
            title: title.into(),
            author: author.into(),
            lyrics: lyrics.into(),
            ..Song::default()
        };
        db.add_songs(&[
            song("Amazing Grace", "John Newton", "[Verse 1]\n[G]Amazing grace how [C]sweet the sound\nThat saved a wretch"),
            song("Lantern Road", "", "[Chorus]\n[G] [C] [D]\nWalk the lantern road"),
        ])
        .unwrap();
        db.import_bible(&crate::bible::parse_bible(BIBLE.as_bytes(), "").unwrap()).unwrap()
    }

    fn data(db: &Db, command: Command) -> Value {
        run(db, &command).unwrap().unwrap()
    }

    #[test]
    fn a_reference_answers_its_verses() {
        let db = Db::open_in_memory().unwrap();
        let bible = fill(&db);
        let found = data(&db, Command::FindVerses { bible, text: " jn 3 16-17 ".into() });
        assert_eq!(
            found,
            json!({ "reference": {
                "label": "John 3:16–17", "book": 43, "chapter": 3, "start": 16, "end": 17, "more": [], "missing": null,
                "count": 18,
                "verses": [
                    [16, "For God so loved the world, that he gave his only begotten Son."],
                    [17, "For God sent not his Son into the world to condemn the world."],
                ],
            }})
        );
        let chapter = data(&db, Command::FindVerses { bible, text: "ps 23".into() });
        assert_eq!(chapter["reference"]["label"], "Psalms 23");
        assert_eq!(chapter["reference"]["verses"].as_array().unwrap().len(), 2);
        let missing = data(&db, Command::FindVerses { bible, text: "jn 9".into() });
        assert_eq!((&missing["reference"]["count"], &missing["reference"]["verses"]), (&json!(0), &json!([])));
        // Past the chapter's end: no verses, and `count` says where it ends, so the phone says so and offers nothing
        // to show.
        let past = data(&db, Command::FindVerses { bible, text: "jn 3:40-45".into() });
        assert_eq!((&past["reference"]["start"], &past["reference"]["count"]), (&json!(40), &json!(18)));
        assert_eq!(past["reference"]["verses"], json!([]));
        assert_eq!(past["reference"]["missing"], json!([3, 40]));
        let list = data(&db, Command::FindVerses { bible, text: "jn 1:1; 3:16,18".into() })["reference"].clone();
        assert_eq!((&list["label"], &list["more"]), (&json!("John 1:1; 3:16, 18"), &json!([[3, 16, 16], [3, 18, 18]])));
        let numbers: Vec<&Value> = list["verses"].as_array().unwrap().iter().map(|v| &v[0]).collect();
        assert_eq!((numbers, &list["count"], &list["missing"]), (vec![&json!(1), &json!("3:16"), &json!("3:18")], &json!(1), &json!(null)));
        let lacks = data(&db, Command::FindVerses { bible, text: "jn 3:16,19".into() });
        assert_eq!(lacks["reference"]["missing"], json!([3, 19]));
    }

    #[test]
    fn words_search_the_verses() {
        let db = Db::open_in_memory().unwrap();
        let bible = fill(&db);
        let found = data(&db, Command::FindVerses { bible, text: "the world".into() });
        let labels: Vec<&str> = found["verses"].as_array().unwrap().iter().map(|v| v["label"].as_str().unwrap()).collect();
        assert_eq!(labels, ["John 3:16", "John 3:17"]);
        assert_eq!(found["verses"][0]["verse"], 16);
        assert_eq!(data(&db, Command::FindVerses { bible, text: "jo".into() })["reference"]["label"], "Joshua 1");
        assert_eq!(data(&db, Command::FindVerses { bible, text: "joh".into() })["reference"]["label"], "John 1");
        assert_eq!(data(&db, Command::FindVerses { bible, text: "go".into() }), json!({ "verses": [] }));
        assert_eq!(data(&db, Command::FindVerses { bible, text: "zebra".into() }), json!({ "verses": [] }));
        let suggestion = data(&db, Command::FindVerses { bible, text: "Jhon 3:16-17".into() });
        assert_eq!(suggestion, json!({ "verses": [], "suggestion": {
            "label": "John 3:16–17", "book": 43, "chapter": 3, "start": 16, "end": 17, "more": [],
        }}));
        let close = data(&db, Command::FindVerses { bible, text: "my shephard".into() });
        assert_eq!((&close["close"], &close["verses"][0]["label"]), (&json!("my shepherd"), &json!("Psalms 23:1")));
        assert_eq!(data(&db, Command::FindVerses { bible, text: "Jhon 4".into() }), json!({ "verses": [] }));
        assert_eq!(data(&db, Command::Books { bible }), json!([[6, "Joshua", 1], [19, "Psalms", 23], [43, "John", 3]]));
    }

    #[test]
    fn songs_answer_title_author_and_first_line() {
        let db = Db::open_in_memory().unwrap();
        fill(&db);
        let found = data(&db, Command::FindSongs { text: "grace".into() });
        let id = db.search_songs("grace").unwrap()[0].id;
        assert_eq!(
            found,
            json!([{ "id": id, "title": "Amazing Grace", "author": "John Newton", "line": "Amazing grace how sweet the sound" }])
        );
        // Empty: the first songs, so the tab is never blank; a chord line is no first line.
        let all = data(&db, Command::FindSongs { text: " ".into() });
        assert_eq!(all.as_array().unwrap().len(), 2);
        assert_eq!(all[1]["line"], "Walk the lantern road");
        assert_eq!(data(&db, Command::FindSongs { text: "zebra".into() }), json!([]));
        let wretch = data(&db, Command::FindSongs { text: "a wretch".into() });
        assert_eq!((&wretch[0]["line"], &wretch[0]["close"]), (&json!("That saved a wretch"), &Value::Null));
        let close = data(&db, Command::FindSongs { text: "savd a wretch".into() });
        assert_eq!((&close[0]["line"], &close[0]["close"]), (&json!("That saved a wretch"), &json!(true)));
        assert_eq!(run(&db, &Command::Next), Ok(None));
    }

    #[test]
    fn the_read_only_connection_answers_as_the_library_does() {
        let dir = std::env::temp_dir().join(format!("worship-badi-remote-search-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&dir);
        let db = Db::open(&dir.join("library.db")).unwrap();
        let bible = fill(&db);
        let reader = Db::open_read_only(&db.file().unwrap()).unwrap();
        let commands = [
            Command::FindVerses { bible, text: "jn 3:16".into() },
            Command::FindVerses { bible, text: "for god".into() },
            Command::FindSongs { text: "".into() },
            Command::FindSongs { text: "savd a wretch".into() },
            Command::Books { bible },
        ];
        for command in commands {
            assert_eq!(run(&reader, &command), run(&db, &command), "{command:?}");
        }
        db.add_songs(&[Song { title: "Doxology".into(), ..Song::default() }]).unwrap();
        assert_eq!(data(&reader, Command::FindSongs { text: "doxo".into() })[0]["title"], "Doxology");
        assert!(reader.set_setting("bible", "1").is_err());
        // Closed after the library, it still folds the WAL back in: the file alone has everything.
        drop(db);
        drop(reader);
        assert!(!dir.join("library.db-wal").exists());
        _ = std::fs::remove_dir_all(&dir);
    }
}
