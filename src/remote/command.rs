//! What a signed-in phone asks (`POST /remote/api`, a small JSON body such as `{"cmd":"next"}`) and what it is
//! told back. Pure: the server thread parses, the operator runs it on the main thread (`Operator::remote_command`).
//!
//! A new command is a variant here (under its tab's heading, so tabs added side by side don't touch the same
//! lines), its arm in `remote_command`, and a test. One that sends data back returns it as `Ok(Some(value))`, which
//! the phone reads as `data`. None of these is a `worshipbadi://` link: any web page can open one of those.
use crate::bible::Reference;
use crate::command_url::UrlCommand;
use serde::{Deserialize, Serialize};

/// The most a command's body may take; a longer one is refused with 413.
pub const MAX_BODY: usize = 2048;
/// The most characters a phone may type: a stage message, or what fills a saved message's `{}`. The stage banner
/// shows one short line; a longer text is no command (400).
pub const MAX_TEXT: usize = 100;

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    /// Only checks the PIN: the sign-in screen sends it.
    Hello,

    // ---- Live tab
    Next,
    Previous,
    First,
    Last,
    Black,
    Clear,
    Logo,
    /// Shows slide `index` of the loaded item, while `token` (`wire::Live::token`) still names what the phone saw.
    Slide { index: usize, token: u32 },

    // ---- Service tab
    NextItem,
    PreviousItem,
    /// Loads item `id` cued, while the list is still at `version` (`wire::Service::version`).
    Load { id: i64, version: u32 },
    /// Moves item `id` one place up (-1) or down (1).
    Move { id: i64, by: i8, version: u32 },
    Remove { id: i64, version: u32 },
    /// Puts back what a `Remove` took out: its answer's `removal`.
    Undo { removal: u32 },

    // ---- Bible and Songs tabs
    /// Translation `bible`'s books with their chapter counts, for the picker: `[[number, name, chapters]…]`.
    Books { bible: i64 },
    /// A reference (`jn 3:16`) or words to find in translation `bible` ([search](super::search)).
    FindVerses { bible: i64, text: String },
    /// Songs for a search; an empty one lists the first songs.
    FindSongs { text: String },
    /// A passage of translation `bible`, still the Bible tab's: loaded cued, shown, or added to the service.
    /// `more`: the parts after the first (`bible::Reference::more`); a page from before it sends none.
    Passage {
        bible: i64,
        book: u32,
        chapter: u32,
        start: Option<u32>,
        end: Option<u32>,
        #[serde(default)]
        more: Vec<(u32, u32, u32)>,
        to: To,
    },
    /// Library song `id`: loaded cued, shown, or added to the service. Never edited.
    Song { id: i64, to: To },
    /// Grows the passage on screen by one verse, as the `+` key does.
    MoreVerse,
    /// Makes translation `bible` the Bible tab's, on the computer too.
    Translation { bible: i64 },

    // ---- Tools tab
    Overlay,
    Captions,
    /// Starts a timer, as the Stage menu and ⌘⇧T do; nothing if it runs already, so two phones can't undo each other.
    StartTimer { timer: Timer },
    PauseTimer { timer: Timer },
    ResetTimer { timer: Timer },
    /// Shows `text` on the stage display only; empty clears it.
    StageMessage { text: String },
    /// The loaded service item `id`'s own theme, while the list is still at `version`: a song item's (None = the
    /// song's theme; the song is never changed) or a custom slide's or countdown's (None = the theme for songs).
    ItemTheme { id: i64, version: u32, theme: Option<i64> },
    /// The theme for songs (`song_theme`), as *Use for songs* in Settings → Themes.
    SongTheme { theme: i64 },
    /// The theme for Bible passages (`bible_theme`).
    BibleTheme { theme: i64 },
}

/// The stage display's two timers.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Timer {
    Sermon,
    Service,
}

/// Text a phone typed: short, one line.
fn typed(text: &str) -> bool {
    text.chars().count() <= MAX_TEXT && !text.chars().any(char::is_control)
}

/// What a song or passage from the phone's search is for. Show loads it and puts it on screen in one step.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum To {
    Load,
    Show,
    Add,
}

/// Reads a command's body; None for anything that isn't one (it is answered 400).
pub fn parse(body: &[u8]) -> Option<Command> {
    let command: Command = serde_json::from_slice(body).ok()?;
    match command {
        Command::Move { by, .. } if by != -1 && by != 1 => None,
        Command::StageMessage { ref text } if !typed(text.trim()) => None,
        // Only parts the Bible tab's own parser gives.
        Command::Passage { book, chapter, start, end, ref more, .. }
            if !(Reference { book, chapter, verse_start: start, verse_end: end, more: more.clone() }).is_sound() =>
        {
            None
        }
        command => Some(command),
    }
}

impl Command {
    /// The operator's own command that does the same, for those `run_command` already has.
    pub fn url(&self) -> Option<UrlCommand> {
        use Command::*;
        Some(match self {
            Next => UrlCommand::Next,
            Previous => UrlCommand::Previous,
            First => UrlCommand::First,
            Last => UrlCommand::Last,
            Black => UrlCommand::Black,
            Clear => UrlCommand::Clear,
            Logo => UrlCommand::Logo,
            NextItem => UrlCommand::NextItem,
            PreviousItem => UrlCommand::PreviousItem,
            Overlay => UrlCommand::Overlay,
            Captions => UrlCommand::Captions,
            _ => return None,
        })
    }

    /// It changes what the audience sees, so the output lock (⌘L) refuses it, as it refuses the keys. Black works
    /// while locked; loading an item only cues it; timers and the stage message are for the stage display only. A
    /// theme restyles the live slide at once: locked too, though the computer's own theme menu isn't.
    pub fn shows(&self) -> bool {
        use Command::*;
        matches!(
            self,
            Next | Previous | First | Last | Clear | Logo | Slide { .. } | Overlay | Captions
                | Passage { to: To::Show, .. } | Song { to: To::Show, .. } | MoreVerse
                | ItemTheme { .. } | SongTheme { .. } | BibleTheme { .. }
        )
    }

    /// Only reads the library: the server's thread answers it on a connection of its own ([search](super::search)).
    pub fn searches(&self) -> bool {
        matches!(self, Command::Books { .. } | Command::FindVerses { .. } | Command::FindSongs { .. })
    }
}

/// Why a command wasn't run: the phone shows each in plain words.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// The output is locked.
    Locked,
    /// The phone's slides or list are out of date: it shows the new ones.
    Stale,
    /// The operator has unsaved edits: the computer asks them first.
    Waiting,
    /// What it named is gone.
    NotFound,
    /// The computer didn't answer in time.
    Busy,
    /// Captions didn't turn on (no speech recognition here, no permission): the computer shows why.
    NoCaptions,
}

/// What the operator answers: done, perhaps with data for the phone, or refused.
pub type Answer = Result<Option<serde_json::Value>, Refusal>;

/// The answer's JSON: `{"ok":true}`, `{"ok":true,"data":…}` or `{"ok":false,"error":"locked"}`.
pub fn answer_json(answer: &Answer) -> String {
    #[derive(serde::Serialize)]
    struct Json<'a, T: serde::Serialize> {
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        data: Option<&'a serde_json::Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<T>,
    }
    // Borrowed, not copied into a new tree first: a search's answer is the bulk of it.
    let json = match answer {
        Ok(None) => return r#"{"ok":true}"#.into(),
        Ok(data) => serde_json::to_string(&Json::<Refusal> { ok: true, data: data.as_ref(), error: None }),
        Err(refusal) => serde_json::to_string(&Json { ok: false, data: None, error: Some(refusal) }),
    };
    json.unwrap_or_else(|_| r#"{"ok":false,"error":"bad"}"#.into())
}

#[cfg(test)]
mod tests {
    use super::{Command::*, MAX_TEXT, Refusal, Timer, To, answer_json, parse};
    use crate::command_url::parse_command_url;
    use serde_json::json;

    #[test]
    fn every_command_is_read() {
        let cases = [
            (r#"{"cmd":"hello"}"#, Hello),
            (r#"{"cmd":"next"}"#, Next),
            (r#"{"cmd":"previous"}"#, Previous),
            (r#"{"cmd":"first"}"#, First),
            (r#"{"cmd":"last"}"#, Last),
            (r#"{"cmd":"black"}"#, Black),
            (r#"{"cmd":"clear"}"#, Clear),
            (r#"{"cmd":"logo"}"#, Logo),
            (r#"{"cmd":"slide","index":3,"token":99}"#, Slide { index: 3, token: 99 }),
            (r#"{"cmd":"next_item"}"#, NextItem),
            (r#"{"cmd":"previous_item"}"#, PreviousItem),
            (r#"{"cmd":"load","id":4,"version":7}"#, Load { id: 4, version: 7 }),
            (r#"{"cmd":"move","id":4,"by":-1,"version":7}"#, Move { id: 4, by: -1, version: 7 }),
            (r#"{"cmd":"move","id":4,"by":1,"version":7}"#, Move { id: 4, by: 1, version: 7 }),
            (r#"{"cmd":"remove","id":4,"version":7}"#, Remove { id: 4, version: 7 }),
            (r#"{"cmd":"undo","removal":2}"#, Undo { removal: 2 }),
            (r#"{"cmd":"overlay"}"#, Overlay),
            (r#" {"extra":true, "cmd":"captions"} "#, Captions),
            (r#"{"cmd":"books","bible":2}"#, Books { bible: 2 }),
            (r#"{"cmd":"find_verses","bible":2,"text":"jn 3 16"}"#, FindVerses { bible: 2, text: "jn 3 16".into() }),
            (r#"{"cmd":"find_songs","text":""}"#, FindSongs { text: "".into() }),
            (
                r#"{"cmd":"passage","bible":2,"book":43,"chapter":3,"start":16,"end":18,"to":"show"}"#,
                Passage { bible: 2, book: 43, chapter: 3, start: Some(16), end: Some(18), more: vec![], to: To::Show },
            ),
            (
                r#"{"cmd":"passage","bible":2,"book":19,"chapter":23,"start":null,"to":"add"}"#,
                Passage { bible: 2, book: 19, chapter: 23, start: None, end: None, more: vec![], to: To::Add },
            ),
            (
                r#"{"cmd":"passage","bible":2,"book":43,"chapter":3,"start":36,"end":4294967295,"more":[[4,1,2]],"to":"load"}"#,
                Passage { bible: 2, book: 43, chapter: 3, start: Some(36), end: Some(u32::MAX), more: vec![(4, 1, 2)], to: To::Load },
            ),
            (r#"{"cmd":"song","id":5,"to":"load"}"#, Song { id: 5, to: To::Load }),
            (r#"{"cmd":"more_verse"}"#, MoreVerse),
            (r#"{"cmd":"translation","bible":3}"#, Translation { bible: 3 }),
            (r#"{"cmd":"start_timer","timer":"sermon"}"#, StartTimer { timer: Timer::Sermon }),
            (r#"{"cmd":"pause_timer","timer":"service"}"#, PauseTimer { timer: Timer::Service }),
            (r#"{"cmd":"reset_timer","timer":"sermon"}"#, ResetTimer { timer: Timer::Sermon }),
            (r#"{"cmd":"stage_message","text":"Wrap up"}"#, StageMessage { text: "Wrap up".into() }),
            (r#"{"cmd":"stage_message","text":""}"#, StageMessage { text: "".into() }),
            (r#"{"cmd":"item_theme","id":4,"version":7,"theme":2}"#, ItemTheme { id: 4, version: 7, theme: Some(2) }),
            (r#"{"cmd":"item_theme","id":4,"version":7,"theme":null}"#, ItemTheme { id: 4, version: 7, theme: None }),
            (r#"{"cmd":"song_theme","theme":2}"#, SongTheme { theme: 2 }),
            (r#"{"cmd":"bible_theme","theme":3}"#, BibleTheme { theme: 3 }),
        ];
        for (body, command) in cases {
            assert_eq!(parse(body.as_bytes()), Some(command), "{body}");
        }
    }

    #[test]
    fn malformed_bodies_are_no_command_never_a_panic() {
        let bad = [
            "", "{", "null", "[]", "\"next\"", "{}", r#"{"cmd":"Next"}"#, r#"{"cmd":"output"}"#, r#"{"cmd":"lock"}"#,
            r#"{"cmd":"stage"}"#, r#"{"cmd":"song","title":"x"}"#, r#"{"cmd":"slide","index":-1,"token":1}"#,
            r#"{"cmd":"slide","index":1}"#, r#"{"cmd":"load","id":"4","version":7}"#, r#"{"cmd":"move","id":4,"by":2,"version":7}"#,
            r#"{"cmd":"move","id":4,"by":0,"version":7}"#, r#"{"cmd":"remove","id":4}"#, r#"{"cmd":"undo","removal":4294967296}"#,
            "{\"cmd\":\"next\"\u{0}}", r#"{"cmd":"next"} {"cmd":"next"}"#,
            r#"{"cmd":"find_verses","text":"jn 3:16"}"#, r#"{"cmd":"find_songs"}"#, r#"{"cmd":"song","id":5}"#,
            r#"{"cmd":"song","id":5,"to":"edit"}"#, r#"{"cmd":"song","id":5,"to":"Show"}"#,
            r#"{"cmd":"passage","bible":1,"book":43,"chapter":-3,"to":"load"}"#, r#"{"cmd":"books"}"#,
            r#"{"cmd":"translation","bible":"KJV"}"#, r#"{"cmd":"save_song","id":5}"#,
            "{\"cmd\":\"next\"\u{0}}", r#"{"cmd":"next"} {"cmd":"next"}"#, r#"{"cmd":"start_timer"}"#,
            r#"{"cmd":"start_timer","timer":"Sermon"}"#, r#"{"cmd":"pause_timer","timer":"item"}"#, r#"{"cmd":"reset_timer","timer":1}"#,
            r#"{"cmd":"stage_message"}"#, r#"{"cmd":"stage_message","text":null}"#, r#"{"cmd":"stage_message","text":"a\nb"}"#,
            r#"{"cmd":"stage_message","text":"a\u0007"}"#, r#"{"cmd":"show_message","name":"Nursery"}"#,
            r#"{"cmd":"hide_message"}"#, r#"{"cmd":"clear_all"}"#, r#"{"cmd":"toggle_timer","timer":"sermon"}"#,
            r#"{"cmd":"item_theme","id":4,"theme":2}"#, r#"{"cmd":"item_theme","version":7,"theme":2}"#,
            r#"{"cmd":"item_theme","id":4,"version":7,"theme":"Light"}"#, r#"{"cmd":"song_theme"}"#,
            r#"{"cmd":"song_theme","theme":null}"#, r#"{"cmd":"bible_theme","theme":"2"}"#, r#"{"cmd":"theme","theme":2}"#,
            r#"{"cmd":"save_theme","theme":2}"#,
            // Parts over one another, out of order, or without end.
            r#"{"cmd":"passage","bible":1,"book":43,"chapter":3,"start":16,"more":[[3,16,18]],"to":"load"}"#,
            r#"{"cmd":"passage","bible":1,"book":43,"chapter":3,"start":16,"more":[[2,1,1]],"to":"load"}"#,
            r#"{"cmd":"passage","bible":1,"book":43,"chapter":3,"start":16,"more":[[4000000000,1,1]],"to":"load"}"#,
            r#"{"cmd":"passage","bible":1,"book":43,"chapter":3,"start":16,"more":[[3,18]],"to":"load"}"#,
        ];
        for body in bad {
            assert_eq!(parse(body.as_bytes()), None, "{body}");
        }
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let pool = b"{}\":,cmdnextslideindx0123-\\ ";
        for _ in 0..2000 {
            let bytes: Vec<u8> = (0..(seed % 80))
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    pool[(seed % pool.len() as u64) as usize]
                })
                .collect();
            _ = parse(&bytes);
        }
    }

    /// A typed text may have `MAX_TEXT` characters, counted as characters (not bytes) after trimming.
    #[test]
    fn typed_text_is_short() {
        let body = |text: &str| format!(r#"{{"cmd":"stage_message","text":"{text}"}}"#);
        let most = "é".repeat(MAX_TEXT);
        assert!(parse(body(&most).as_bytes()).is_some());
        assert!(parse(body(&format!("  {most}  ")).as_bytes()).is_some());
        assert_eq!(parse(body(&format!("{most}e")).as_bytes()), None);
    }

    #[test]
    fn the_lock_refuses_what_changes_the_screen() {
        for command in
            [Next, Previous, First, Last, Clear, Logo, Slide { index: 0, token: 0 }, Overlay, Captions]
        {
            assert!(command.shows(), "{command:?}");
        }
        let passage = |to| Passage { bible: 1, book: 43, chapter: 3, start: Some(16), end: None, more: vec![], to };
        let themes = [ItemTheme { id: 1, version: 1, theme: None }, SongTheme { theme: 1 }, BibleTheme { theme: 1 }];
        for command in [passage(To::Show), Song { id: 1, to: To::Show }, MoreVerse].into_iter().chain(themes) {
            assert!(command.shows(), "{command:?}");
        }
        // The band's and the preacher's: the stage display only, which the lock never covers.
        let stage = [
            StartTimer { timer: Timer::Sermon },
            PauseTimer { timer: Timer::Service },
            ResetTimer { timer: Timer::Sermon },
            StageMessage { text: "Wrap up".into() },
        ];
        for command in [Hello, Black, NextItem, PreviousItem, Load { id: 1, version: 1 }, Remove { id: 1, version: 1 }, Undo { removal: 1 }]
            .into_iter()
            .chain(stage)
        {
            assert!(!command.shows(), "{command:?}");
        }
        // Loading cues, adding changes the service, a search or the translation changes nothing on screen.
        let quiet = [
            passage(To::Load), passage(To::Add), Song { id: 1, to: To::Load }, Song { id: 1, to: To::Add },
            Translation { bible: 1 }, Books { bible: 1 }, FindVerses { bible: 1, text: "x".into() }, FindSongs { text: "x".into() },
        ];
        for command in quiet {
            assert!(!command.shows(), "{command:?}");
        }
    }

    /// A phone can't reach what the remote never offers (Output, Stage, Lock, Song, Bible), and no remote-only
    /// command is a `worshipbadi://` link, which any web page could open.
    #[test]
    fn no_link_reaches_a_remote_only_command() {
        for cmd in ["output", "stage", "lock", "song", "bible", "item"] {
            assert_eq!(parse(format!(r#"{{"cmd":"{cmd}"}}"#).as_bytes()), None, "{cmd}");
        }
        for line in [
            "slide/3", "load/4", "move/4", "remove/4", "undo/1", "hello", "slide", "remove", "undo", "start_timer/sermon",
            "pause_timer/sermon", "reset_timer/service", "timer", "timer/sermon", "stage_message/Hi", "stage/message/Hi",
            "show_message/Nursery", "message/Nursery", "message/show", "books/1", "find_verses/jn 3", "find_songs/grace",
            "passage/43", "more_verse", "translation/2", "item_theme/4", "song_theme/2", "bible_theme/2", "theme/2",
        ] {
            assert_eq!(parse_command_url(&format!("worshipbadi://{line}")), None, "{line}");
        }
        for body in [
            r#"{"cmd":"slide","index":1,"token":1}"#,
            r#"{"cmd":"start_timer","timer":"sermon"}"#,
            r#"{"cmd":"pause_timer","timer":"sermon"}"#,
            r#"{"cmd":"reset_timer","timer":"sermon"}"#,
            r#"{"cmd":"stage_message","text":"Hi"}"#,
            r#"{"cmd":"books","bible":1}"#,
            r#"{"cmd":"find_verses","bible":1,"text":"jn 3"}"#,
            r#"{"cmd":"find_songs","text":"x"}"#,
            r#"{"cmd":"passage","bible":1,"book":43,"chapter":3,"to":"show"}"#,
            r#"{"cmd":"song","id":1,"to":"show"}"#,
            r#"{"cmd":"more_verse"}"#,
            r#"{"cmd":"translation","bible":1}"#,
            r#"{"cmd":"item_theme","id":1,"version":1,"theme":null}"#,
            r#"{"cmd":"song_theme","theme":1}"#,
            r#"{"cmd":"bible_theme","theme":1}"#,
        ] {
            assert!(parse(body.as_bytes()).unwrap().url().is_none(), "{body}");
        }
        assert_eq!(parse(br#"{"cmd":"next"}"#).unwrap().url(), parse_command_url("worshipbadi://next"));
    }

    #[test]
    fn answers_are_small_json() {
        let read = |answer| serde_json::from_str::<serde_json::Value>(&answer_json(&answer)).unwrap();
        assert_eq!(read(Ok(None)), json!({"ok": true}));
        assert_eq!(read(Ok(Some(json!({"removal": 3})))), json!({"ok": true, "data": {"removal": 3}}));
        assert_eq!(read(Err(Refusal::NotFound)), json!({"ok": false, "error": "not_found"}));
        assert_eq!(read(Err(Refusal::NoCaptions)), json!({"ok": false, "error": "no_captions"}));
    }
}
