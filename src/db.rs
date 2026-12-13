//! SQLite library: songs, imported bibles, themes, services, settings.
use crate::bible::{Book, ParsedBible, Verse};
pub use crate::media::MediaKind;
use crate::theme::{Background, Theme, VAlign};
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

// Serde for service packages (`package.rs`): a field added later needs only a default.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Song {
    /// 0 = not yet saved.
    pub id: i64,
    pub title: String,
    pub author: String,
    pub lyrics: String,
    /// Section order, e.g. "V1 C V2 C B C"; empty = as written.
    pub arrangement: String,
    pub copyright: String,
    /// CCLI song number.
    pub ccli: String,
    /// None = the default song theme (setting `song_theme`).
    pub theme_id: Option<i64>,
    /// Musical key, e.g. "G" or "Bb".
    pub key: String,
    /// Beats per minute; 0 = none.
    pub tempo: u32,
    /// Comma-separated, see `tag_list`.
    pub tags: String,
    pub songbook: String,
    pub songbook_number: String,
    pub alt_title: String,
    /// For the operator only; never on the output.
    pub notes: String,
    /// Lines per slide for this song (0 = no limit); None = the `max_lines` setting.
    pub max_lines: Option<u32>,
    /// Named section orders (name, order in the syntax of `arrangement`) beside the default one, in
    /// the order they were made; names are unique ignoring case. `save_song` replaces them all.
    pub arrangements: Vec<(String, String)>,
    /// The lyrics in a second language with the same `[Section]` markers; its lines show under the
    /// lyrics' lines (`song::translated_slides`). Empty = none.
    pub translation: String,
}

impl Song {
    /// The song's tags, trimmed, without empty ones.
    pub fn tag_list(&self) -> impl Iterator<Item = &str> {
        self.tags.split(',').map(str::trim).filter(|t| !t.is_empty())
    }

    /// The order of the named arrangement `name` (case ignored), if the song has one.
    pub fn named_arrangement(&self, name: &str) -> Option<&str> {
        let name = name.trim().to_lowercase();
        self.arrangements.iter().find(|(n, _)| n.trim().to_lowercase() == name).map(|(_, order)| order.as_str())
    }
}

/// One entry of a service order, stored as JSON in `service_items.data`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Item {
    /// `title` is the song's title when it was added, shown if the song is deleted. The rest are
    /// choices for this service only (None = the song's own): one of the song's named arrangements
    /// by name (a name it no longer has plays the default order), a theme and lines per slide.
    /// Added with schema v9: older rows have none. `hide_translation` leaves the song's translation
    /// off in this service (false = shown when the song has one; added later, written only when true).
    Song {
        song_id: i64,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        arrangement: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        theme_id: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_lines: Option<u32>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        hide_translation: bool,
    },
    /// Verses `verse_start..=verse_end` of a chapter (None = the whole chapter); `label` is the
    /// reference, e.g. "John 3:16–18". `second_bible_id` shows a second translation under each
    /// verse (added later: None is not written, so older rows and passages without one match).
    Passage {
        bible_id: i64,
        book: u32,
        chapter: u32,
        verse_start: Option<u32>,
        verse_end: Option<u32>,
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        second_bible_id: Option<i64>,
    },
    /// Free text, a blank line starts a slide. `theme_id` None = the default song theme.
    Custom { title: String, text: String, theme_id: Option<i64> },
    /// `label` is the caption over the time left: for `minutes`, or until `until` (minutes after
    /// local midnight) when set. `theme_id` None = the default song theme.
    Countdown {
        label: String,
        minutes: u32,
        // Added after v5: older rows have no `until`.
        #[serde(default)]
        until: Option<u32>,
        theme_id: Option<i64>,
    },
    /// A divider in the service list ("Worship", "Word"). Never loaded: stepping, numbering and
    /// what comes next pass over it (`is_presentable`).
    Header { title: String },
    /// Files of the media bin (`media` table, v10) by id, in order: an image is one slide, a PDF one
    /// per page, a video one that plays with its sound, audio plays in the background. Several make
    /// a slide show. `name` is kept for when the files are deleted. `fill` crops to fill the screen
    /// instead of letterboxing; `advance` moves on every so many seconds, looping; `repeat` plays a
    /// video or audio file again at its end.
    Media {
        ids: Vec<i64>,
        name: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        fill: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        advance: Option<u32>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        repeat: bool,
    },
    /// Saved by a newer or broken version; shown as unavailable. Holds the row's JSON as it was,
    /// which saving writes back unchanged (`save_service_items`), so a downgrade loses nothing.
    #[serde(skip)]
    Unknown(String),
}

impl Item {
    /// Whether it has slides to load: false for a header, which only divides the list.
    pub fn is_presentable(&self) -> bool {
        !matches!(self, Item::Header { .. })
    }

    /// A song item without choices of its own.
    pub fn song(song_id: i64, title: String) -> Item {
        Item::Song { song_id, title, arrangement: None, theme_id: None, max_lines: None, hide_translation: false }
    }

    /// `song` as this song item presents it: in the named arrangement it chose (the default order
    /// when the song has none by that name), with its theme and lines per slide over the song's,
    /// without its translation when the item hides it. Other items leave the song as it is. The
    /// song itself is never changed.
    pub fn present(&self, song: Song) -> Song {
        let Item::Song { arrangement, theme_id, max_lines, hide_translation, .. } = self else { return song };
        let named = arrangement.as_deref().and_then(|name| song.named_arrangement(name)).map(str::to_string);
        Song {
            arrangement: named.unwrap_or(song.arrangement),
            theme_id: theme_id.or(song.theme_id),
            max_lines: max_lines.or(song.max_lines),
            translation: if *hide_translation { String::new() } else { song.translation },
            ..song
        }
    }
}

/// A file of the media bin (`media` table, v10), copied into `media/` like theme backgrounds.
#[derive(Clone, Debug, PartialEq)]
pub struct Media {
    /// 0 = not yet saved.
    pub id: i64,
    pub name: String,
    /// Absolute once loaded; stored relative to `media/` (`media_relative`).
    pub path: PathBuf,
    pub kind: MediaKind,
    /// A video's or audio file's length; 0 = unknown.
    pub duration_ms: u64,
    /// A PDF's pages; 0 for the other kinds.
    pub pages: u32,
}

/// A service as listed: id, name, date (`yyyy-mm-dd`, None = undated) and start time (minutes
/// after local midnight, None = none).
pub type ServiceRow = (i64, String, Option<String>, Option<u32>);

/// A service item as stored: the item's JSON with the operator's `note` beside its fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ServiceItem {
    /// 0 = not yet saved.
    #[serde(skip)]
    pub id: i64,
    #[serde(flatten)]
    pub item: Item,
    /// For the operator only, never shown on the output. Added after v5: older rows have none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Planned length in minutes for the run-down (None = not planned). Headers have none: a
    /// section takes as long as its items. Added with v12's start times: not written when None.
    /// Not `minutes`: the item's fields sit beside it, and a countdown has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planned_minutes: Option<u32>,
}

impl ServiceItem {
    /// A new item (id 0) without a note or length.
    pub fn new(item: Item) -> Self {
        ServiceItem { id: 0, item, note: String::new(), planned_minutes: None }
    }
}

pub struct Db {
    conn: rusqlite::Connection,
    /// Where imported backgrounds are copied (see `media_dir`).
    media: PathBuf,
}

const SCHEMA_V1: &str = "
BEGIN;
CREATE TABLE IF NOT EXISTS songs (
    id INTEGER PRIMARY KEY,
    title TEXT NOT NULL,
    author TEXT NOT NULL DEFAULT '',
    lyrics TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS bibles (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS books (
    bible_id INTEGER NOT NULL REFERENCES bibles(id) ON DELETE CASCADE,
    number INTEGER NOT NULL,
    name TEXT NOT NULL,
    PRIMARY KEY (bible_id, number)
);
CREATE TABLE IF NOT EXISTS verses (
    bible_id INTEGER NOT NULL REFERENCES bibles(id) ON DELETE CASCADE,
    book INTEGER NOT NULL,
    chapter INTEGER NOT NULL,
    verse INTEGER NOT NULL,
    text TEXT NOT NULL,
    PRIMARY KEY (bible_id, book, chapter, verse)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
PRAGMA user_version = 1;
COMMIT;
";

const MIGRATE_V2: &str = "
BEGIN;
ALTER TABLE songs ADD COLUMN arrangement TEXT NOT NULL DEFAULT '';
ALTER TABLE songs ADD COLUMN copyright TEXT NOT NULL DEFAULT '';
ALTER TABLE songs ADD COLUMN ccli TEXT NOT NULL DEFAULT '';
PRAGMA user_version = 2;
COMMIT;
";

/// Run in a transaction with the theme seeding, see `init`.
const MIGRATE_V3: &str = "
CREATE TABLE IF NOT EXISTS themes (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    data TEXT NOT NULL
);
ALTER TABLE songs ADD COLUMN theme_id INTEGER;
PRAGMA user_version = 3;
";

/// Songs shown on the output, for the CCLI report. A snapshot of the song, so deleting or
/// editing it later keeps the history.
const MIGRATE_V4: &str = "
BEGIN;
CREATE TABLE IF NOT EXISTS song_usage (
    song_id INTEGER NOT NULL,
    day TEXT NOT NULL,
    title TEXT NOT NULL,
    author TEXT NOT NULL,
    copyright TEXT NOT NULL,
    ccli TEXT NOT NULL,
    PRIMARY KEY (song_id, day)
) WITHOUT ROWID;
PRAGMA user_version = 4;
COMMIT;
";

/// Service orders (set lists). `position` orders a service's items.
const MIGRATE_V5: &str = "
BEGIN;
CREATE TABLE IF NOT EXISTS services (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS service_items (
    id INTEGER PRIMARY KEY,
    service_id INTEGER NOT NULL REFERENCES services(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    data TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS service_items_order ON service_items (service_id, position);
PRAGMA user_version = 5;
COMMIT;
";

/// Song records (key, tempo, tags, song book, alternate title, notes, lines per slide) and
/// full-text indexes. `songs_fts` reads its text from `songs` and triggers keep it in step;
/// `verses_fts` holds its own copy because `verses` has no rowid, and `import_bible` and
/// `delete_bible` keep it in step.
const MIGRATE_V6: &str = "
BEGIN;
ALTER TABLE songs ADD COLUMN key TEXT NOT NULL DEFAULT '';
ALTER TABLE songs ADD COLUMN tempo INTEGER NOT NULL DEFAULT 0;
ALTER TABLE songs ADD COLUMN tags TEXT NOT NULL DEFAULT '';
ALTER TABLE songs ADD COLUMN songbook TEXT NOT NULL DEFAULT '';
ALTER TABLE songs ADD COLUMN songbook_number TEXT NOT NULL DEFAULT '';
ALTER TABLE songs ADD COLUMN alt_title TEXT NOT NULL DEFAULT '';
ALTER TABLE songs ADD COLUMN notes TEXT NOT NULL DEFAULT '';
ALTER TABLE songs ADD COLUMN max_lines INTEGER;
CREATE VIRTUAL TABLE songs_fts USING fts5(
    title, alt_title, author, tags, songbook_number, lyrics,
    content = 'songs', content_rowid = 'id', tokenize = 'unicode61 remove_diacritics 2'
);
INSERT INTO songs_fts (songs_fts) VALUES ('rebuild');
CREATE TRIGGER songs_fts_insert AFTER INSERT ON songs BEGIN
    INSERT INTO songs_fts (rowid, title, alt_title, author, tags, songbook_number, lyrics)
    VALUES (new.id, new.title, new.alt_title, new.author, new.tags, new.songbook_number, new.lyrics);
END;
CREATE TRIGGER songs_fts_delete AFTER DELETE ON songs BEGIN
    INSERT INTO songs_fts (songs_fts, rowid, title, alt_title, author, tags, songbook_number, lyrics)
    VALUES ('delete', old.id, old.title, old.alt_title, old.author, old.tags, old.songbook_number, old.lyrics);
END;
CREATE TRIGGER songs_fts_update AFTER UPDATE OF title, alt_title, author, tags, songbook_number, lyrics ON songs BEGIN
    INSERT INTO songs_fts (songs_fts, rowid, title, alt_title, author, tags, songbook_number, lyrics)
    VALUES ('delete', old.id, old.title, old.alt_title, old.author, old.tags, old.songbook_number, old.lyrics);
    INSERT INTO songs_fts (rowid, title, alt_title, author, tags, songbook_number, lyrics)
    VALUES (new.id, new.title, new.alt_title, new.author, new.tags, new.songbook_number, new.lyrics);
END;
CREATE VIRTUAL TABLE verses_fts USING fts5(
    text, bible_id UNINDEXED, book UNINDEXED, chapter UNINDEXED, verse UNINDEXED,
    tokenize = 'unicode61 remove_diacritics 2'
);
INSERT INTO verses_fts (text, bible_id, book, chapter, verse) SELECT text, bible_id, book, chapter, verse FROM verses;
PRAGMA user_version = 6;
COMMIT;
";

/// The day a service is for, `yyyy-mm-dd`; NULL = undated.
const MIGRATE_V7: &str = "
BEGIN;
ALTER TABLE services ADD COLUMN date TEXT;
PRAGMA user_version = 7;
COMMIT;
";

/// Song search indexes lyrics without chords: `songs_fts` gets its own copy of the text, which
/// SQL can't strip, so the v6 triggers go and `index_song` fills it from Rust, here (run in a
/// transaction with the reindex, see `init`) and on every song write.
const MIGRATE_V8: &str = "
DROP TRIGGER songs_fts_insert;
DROP TRIGGER songs_fts_delete;
DROP TRIGGER songs_fts_update;
DROP TABLE songs_fts;
CREATE VIRTUAL TABLE songs_fts USING fts5(
    title, alt_title, author, tags, songbook_number, lyrics, tokenize = 'unicode61 remove_diacritics 2'
);
PRAGMA user_version = 8;
";

/// Named section orders ("Short", "Christmas") beside `songs.arrangement`, in the same syntax.
/// Names are unique per song ignoring case; deleting a song deletes them.
const MIGRATE_V9: &str = "
BEGIN;
CREATE TABLE IF NOT EXISTS song_arrangements (
    id INTEGER PRIMARY KEY,
    song_id INTEGER NOT NULL REFERENCES songs(id) ON DELETE CASCADE,
    name TEXT NOT NULL COLLATE NOCASE,
    arrangement TEXT NOT NULL,
    UNIQUE (song_id, name)
);
PRAGMA user_version = 9;
COMMIT;
";

/// A song's lyrics in a second language (`Song.translation`). Search finds its words through
/// `index_song`; existing songs have none, so their index stays as it is.
const MIGRATE_V10: &str = "
BEGIN;
ALTER TABLE songs ADD COLUMN translation TEXT NOT NULL DEFAULT '';
PRAGMA user_version = 10;
COMMIT;
";

/// The media bin: images, videos, audio and PDFs copied into `media/`, `file` relative to it.
const MIGRATE_V11: &str = "
BEGIN;
CREATE TABLE IF NOT EXISTS media (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    file TEXT NOT NULL,
    kind TEXT NOT NULL,
    duration_ms INTEGER NOT NULL DEFAULT 0,
    pages INTEGER NOT NULL DEFAULT 0
);
PRAGMA user_version = 11;
COMMIT;
";

/// When a service starts, in minutes after local midnight; NULL = no start time.
const MIGRATE_V12: &str = "
BEGIN;
ALTER TABLE services ADD COLUMN start INTEGER;
PRAGMA user_version = 12;
COMMIT;
";

/// Settings naming the theme used by songs without their own and by Bible passages.
const THEME_SETTINGS: [&str; 2] = ["song_theme", "bible_theme"];

/// The columns `song_row` reads, qualified so they work in joins.
const SONG_COLUMNS: &str = "songs.id, songs.title, songs.author, songs.lyrics, songs.arrangement, songs.copyright,
    songs.ccli, songs.theme_id, songs.key, songs.tempo, songs.tags, songs.songbook, songs.songbook_number,
    songs.alt_title, songs.notes, songs.max_lines, songs.translation";

/// A row of `SELECT {SONG_COLUMNS}`.
fn song_row(r: &rusqlite::Row) -> rusqlite::Result<Song> {
    Ok(Song {
        id: r.get(0)?,
        title: r.get(1)?,
        author: r.get(2)?,
        lyrics: r.get(3)?,
        arrangement: r.get(4)?,
        copyright: r.get(5)?,
        ccli: r.get(6)?,
        theme_id: r.get(7)?,
        key: r.get(8)?,
        tempo: r.get(9)?,
        tags: r.get(10)?,
        songbook: r.get(11)?,
        songbook_number: r.get(12)?,
        alt_title: r.get(13)?,
        notes: r.get(14)?,
        max_lines: r.get(15)?,
        translation: r.get(16)?,
        // Filled by `with_arrangements`.
        arrangements: Vec::new(),
    })
}

fn theme_row(r: &rusqlite::Row) -> rusqlite::Result<Theme> {
    let (id, name, data): (i64, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
    // A theme saved by a newer or broken version still loads, as the default look.
    Ok(Theme { id, name, ..serde_json::from_str(&data).unwrap_or_default() })
}

/// `background` with its image or video path changed by `f`.
fn map_media(background: &Background, f: impl FnOnce(&Path) -> PathBuf) -> Background {
    match background {
        Background::Color(c) => Background::Color(*c),
        Background::Image(p) => Background::Image(f(p)),
        Background::Video(p) => Background::Video(f(p)),
    }
}

/// How a theme stores a media file: relative to `media` (its file name) when it is in there, so a
/// library restored on another Mac or moved still finds it.
fn media_relative(path: &Path, media: &Path) -> PathBuf {
    path.strip_prefix(media).map_or_else(|_| path.to_path_buf(), Path::to_path_buf)
}

/// A stored media path made absolute for the renderer: a relative one is in `media`; an absolute
/// one that is gone (saved before paths were relative, then restored or moved, perhaps from another
/// OS) becomes the file of the same name in `media` when there is one. A missing file stays missing.
fn media_absolute(path: &Path, media: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    // Absolute on the OS that saved it: "/Users/…" read on Windows, "C:\Users\…" read on a Mac.
    let elsewhere = (path.has_root() && !path.is_absolute())
        || (std::path::MAIN_SEPARATOR == '/' && text.as_bytes().get(1) == Some(&b':') && text[2..].starts_with(['\\', '/']));
    if path.is_relative() && !elsewhere {
        return media.join(path);
    }
    let name = text.rsplit(['/', '\\']).next().unwrap_or_default();
    match media.join(name) {
        found if !name.is_empty() && !path.exists() && found.exists() => found,
        _ => path.to_path_buf(),
    }
}

/// The themes a new library starts with: the default, a lower third and a light one.
fn preset_themes() -> [Theme; 3] {
    let default = Theme::default();
    let lower_third = Theme {
        name: "Lower third".into(),
        max_text_size: 6.0,
        position: VAlign::Bottom,
        margin_x: 5.0,
        margin_y: 6.0,
        caption_size: 3.5,
        ..Theme::default()
    };
    let light = Theme {
        name: "Light".into(),
        text_color: 0x1a1a1a,
        caption_color: 0x555555,
        shadow: None,
        background: Background::Color(0xffffff),
        ..Theme::default()
    };
    [default, lower_third, light]
}

/// Puts song `id` in `songs_fts` as it now is in `songs`, with its `lyrics` and `translation`
/// (its own, v10) without chords in the lyrics column; a deleted song leaves it. Nothing else keeps
/// `songs_fts` in step (v8).
fn index_song(conn: &Connection, id: i64, lyrics: &str, translation: &str) -> Result<()> {
    use crate::chords::strip_lyrics;
    conn.execute("DELETE FROM songs_fts WHERE rowid = ?1", [id])?;
    let words = format!("{}\n{}", strip_lyrics(lyrics), strip_lyrics(translation));
    conn.execute(
        "INSERT INTO songs_fts (rowid, title, alt_title, author, tags, songbook_number, lyrics)
         SELECT id, title, alt_title, author, tags, songbook_number, ?2 FROM songs WHERE id = ?1",
        params![id, words.trim_end()],
    )?;
    Ok(())
}

/// `%`, `_` and `\` taken literally in `LIKE ... ESCAPE '\'`.
fn like_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

/// An FTS5 query matching every word of `query` as a word prefix; None when it has none. Each
/// word is quoted so no user text is read as FTS syntax; words without a letter or digit would be
/// empty phrases, so they are dropped.
fn fts_prefix_query(query: &str) -> Option<String> {
    let words: Vec<String> = query
        .split_whitespace()
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .map(|w| format!("\"{}\"*", w.replace('"', "\"\"")))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

impl Db {
    pub fn open(path: &Path) -> Result<Db> {
        let dir = path.parent().unwrap_or(Path::new(""));
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir)?;
        }
        Self::init(Connection::open(path)?, dir.join("media"))
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Db> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let media = std::env::temp_dir().join(format!("worship-badi-media-{}-{n}", std::process::id()));
        Self::init(Connection::open_in_memory()?, media)
    }

    fn init(conn: Connection, media: PathBuf) -> Result<Db> {
        conn.pragma_update(None, "foreign_keys", true)?;
        // Returns the resulting mode ("memory" for in-memory dbs), so it must be queried.
        conn.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
        let version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version < 1 {
            conn.execute_batch(SCHEMA_V1)?;
        }
        if version < 2 {
            conn.execute_batch(MIGRATE_V2)?;
        }
        if version < 3 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(MIGRATE_V3)?;
            if tx.query_row("SELECT COUNT(*) FROM themes", [], |r| r.get::<_, i64>(0))? == 0 {
                for (i, theme) in preset_themes().iter().enumerate() {
                    tx.execute(
                        "INSERT INTO themes (name, data) VALUES (?1, ?2)",
                        params![theme.name, serde_json::to_string(theme)?],
                    )?;
                    if i == 0 {
                        let id = tx.last_insert_rowid().to_string();
                        for key in THEME_SETTINGS {
                            tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)", [key, &id])?;
                        }
                    }
                }
            }
            tx.commit()?;
        }
        if version < 4 {
            conn.execute_batch(MIGRATE_V4)?;
        }
        if version < 5 {
            conn.execute_batch(MIGRATE_V5)?;
        }
        if version < 6 {
            conn.execute_batch(MIGRATE_V6)?;
        }
        if version < 7 {
            conn.execute_batch(MIGRATE_V7)?;
        }
        if version < 8 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(MIGRATE_V8)?;
            let mut stmt = tx.prepare("SELECT id, lyrics FROM songs")?;
            let songs: Vec<(i64, String)> =
                stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
            drop(stmt);
            for (id, lyrics) in songs {
                index_song(&tx, id, &lyrics, "")?;
            }
            tx.commit()?;
        }
        if version < 9 {
            conn.execute_batch(MIGRATE_V9)?;
        }
        if version < 10 {
            conn.execute_batch(MIGRATE_V10)?;
        }
        if version < 11 {
            conn.execute_batch(MIGRATE_V11)?;
        }
        if version < 12 {
            conn.execute_batch(MIGRATE_V12)?;
        }
        Ok(Db { conn, media })
    }

    /// Songs matching every word of `query` as a word prefix in the title, alternate title,
    /// author, tags, song book number or lyrics (case and accents ignored); a blank query = all.
    /// Ranked: title starts with the query, title has every word, the other fields (lyrics left
    /// out) have every word, lyrics needed; then by title.
    pub fn search_songs(&self, query: &str) -> Result<Vec<Song>> {
        let Some(words) = fts_prefix_query(query) else {
            if !query.trim().is_empty() {
                return Ok(vec![]);
            }
            let sql = format!("SELECT {SONG_COLUMNS} FROM songs ORDER BY title COLLATE NOCASE");
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map([], song_row)?;
            return self.with_arrangements(rows.collect::<rusqlite::Result<_>>()?);
        };
        let starts = format!("{}%", like_escape(&query.split_whitespace().collect::<Vec<_>>().join(" ")));
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {SONG_COLUMNS} FROM songs_fts JOIN songs ON songs.id = songs_fts.rowid
             WHERE songs_fts MATCH ?1
             ORDER BY CASE
                 WHEN songs.title LIKE ?2 ESCAPE '\\' THEN 0
                 WHEN songs.id IN (SELECT rowid FROM songs_fts WHERE songs_fts MATCH ?3) THEN 1
                 WHEN songs.id IN (SELECT rowid FROM songs_fts WHERE songs_fts MATCH ?4) THEN 2
                 ELSE 3
             END, songs.title COLLATE NOCASE"
        ))?;
        let title = format!("{{title}} : ({words})");
        let fields = format!("{{title alt_title author tags songbook_number}} : ({words})");
        let rows = stmt.query_map(params![words, starts, title, fields], song_row)?;
        self.with_arrangements(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// `songs` with their named arrangements, in the order they were made.
    fn with_arrangements(&self, mut songs: Vec<Song>) -> Result<Vec<Song>> {
        if songs.is_empty() {
            return Ok(songs);
        }
        // One song (`song`) reads only its own; a list reads them all at once.
        let one = match songs.as_slice() {
            [s] => Some(s.id),
            _ => None,
        };
        let mut stmt = self.conn.prepare_cached(
            "SELECT song_id, name, arrangement FROM song_arrangements WHERE ?1 IS NULL OR song_id = ?1 ORDER BY id",
        )?;
        let mut named: std::collections::HashMap<i64, Vec<(String, String)>> = std::collections::HashMap::new();
        for row in stmt.query_map([one], |r| Ok((r.get::<_, i64>(0)?, (r.get(1)?, r.get(2)?))))? {
            let (id, arrangement) = row?;
            named.entry(id).or_default().push(arrangement);
        }
        for song in &mut songs {
            song.arrangements = named.remove(&song.id).unwrap_or_default();
        }
        Ok(songs)
    }

    /// The song with this id, if it still exists.
    pub fn song(&self, id: i64) -> Result<Option<Song>> {
        let song = self
            .conn
            .query_row(&format!("SELECT {SONG_COLUMNS} FROM songs WHERE id = ?1"), [id], song_row)
            .optional()?;
        Ok(self.with_arrangements(song.into_iter().collect())?.pop())
    }

    /// Every song tag once (first spelling wins, case ignored), sorted.
    pub fn song_tags(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare("SELECT tags FROM songs WHERE tags != ''")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut tags: Vec<String> = Vec::new();
        for row in rows {
            let song = Song { tags: row?, ..Song::default() };
            for tag in song.tag_list() {
                if !tags.iter().any(|t| t.to_lowercase() == tag.to_lowercase()) {
                    tags.push(tag.to_string());
                }
            }
        }
        tags.sort_by_key(|t| t.to_lowercase());
        Ok(tags)
    }

    /// The local day each song was last shown on the output, as unix seconds at UTC midnight of
    /// that day, by song id.
    pub fn last_shown(&self) -> Result<std::collections::HashMap<i64, i64>> {
        let mut stmt = self.conn.prepare("SELECT song_id, unixepoch(MAX(day)) FROM song_usage GROUP BY song_id")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Insert when id == 0, else update, with its named arrangements: all or nothing. Returns the id.
    pub fn save_song(&self, song: &Song) -> Result<i64> {
        // A savepoint, not a transaction: `add_songs` saves inside its own.
        self.conn.execute_batch("SAVEPOINT save_song")?;
        let saved = self.write_song(song).and_then(|id| self.write_arrangements(id, &song.arrangements).map(|()| id));
        let end = if saved.is_ok() { "RELEASE save_song" } else { "ROLLBACK TO save_song; RELEASE save_song" };
        self.conn.execute_batch(end)?;
        saved
    }

    /// Replaces song `id`'s named arrangements. Names are trimmed and must be unique ignoring case.
    fn write_arrangements(&self, id: i64, arrangements: &[(String, String)]) -> Result<()> {
        let mut names = std::collections::HashSet::new();
        for (name, _) in arrangements {
            if name.trim().is_empty() {
                bail!("an arrangement needs a name");
            }
            if !names.insert(name.trim().to_lowercase()) {
                bail!("the song has two arrangements called \"{}\"", name.trim());
            }
        }
        self.conn.execute("DELETE FROM song_arrangements WHERE song_id = ?1", [id])?;
        let mut stmt =
            self.conn.prepare_cached("INSERT INTO song_arrangements (song_id, name, arrangement) VALUES (?1, ?2, ?3)")?;
        for (name, order) in arrangements {
            stmt.execute(params![id, name.trim(), order])?;
        }
        Ok(())
    }

    /// `save_song`'s song row and its search index (inside its savepoint): insert when id == 0, else
    /// update. Returns the id.
    fn write_song(&self, song: &Song) -> Result<i64> {
        let title = song.title.trim();
        if title.is_empty() {
            bail!("song title must not be empty");
        }
        let fields = params![
            title,
            song.author,
            song.lyrics,
            song.arrangement,
            song.copyright,
            song.ccli,
            song.theme_id,
            song.key,
            song.tempo,
            song.tags,
            song.songbook,
            song.songbook_number,
            song.alt_title,
            song.notes,
            song.max_lines,
            song.translation,
            song.id
        ];
        if song.id == 0 {
            self.conn.execute(
                "INSERT INTO songs (title, author, lyrics, arrangement, copyright, ccli, theme_id, key, tempo, tags,
                 songbook, songbook_number, alt_title, notes, max_lines, translation)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
                &fields[..16],
            )?;
            let id = self.conn.last_insert_rowid();
            index_song(&self.conn, id, &song.lyrics, &song.translation)?;
            return Ok(id);
        }
        let n = self.conn.execute(
            "UPDATE songs SET title = ?1, author = ?2, lyrics = ?3, arrangement = ?4, copyright = ?5, ccli = ?6,
             theme_id = ?7, key = ?8, tempo = ?9, tags = ?10, songbook = ?11, songbook_number = ?12,
             alt_title = ?13, notes = ?14, max_lines = ?15, translation = ?16 WHERE id = ?17",
            fields,
        )?;
        if n == 0 {
            bail!("song {} not found", song.id);
        }
        index_song(&self.conn, song.id, &song.lyrics, &song.translation)?;
        Ok(song.id)
    }

    pub fn delete_song(&self, id: i64) -> Result<()> {
        // A savepoint, not a transaction: `merge_songs` deletes inside its own.
        self.conn.execute_batch("SAVEPOINT delete_song")?;
        let deleted = self.conn.execute("DELETE FROM songs WHERE id = ?1", [id]);
        let deleted = deleted.map_err(Into::into).and_then(|_| index_song(&self.conn, id, "", ""));
        let end = if deleted.is_ok() { "RELEASE delete_song" } else { "ROLLBACK TO delete_song; RELEASE delete_song" };
        self.conn.execute_batch(end)?;
        deleted
    }

    /// Merges songs `remove` into song `keep`, in one transaction, committed only when `apply`
    /// (false = a dry run for the preview). Service items pointing at a removed song point at
    /// `keep` (their JSON otherwise byte for byte as it was), song usage moves, named arrangements
    /// `keep` lacks by name are copied, its empty fields are filled from the removed songs in order,
    /// then the removed songs are deleted.
    pub fn merge_songs(&self, keep: i64, remove: &[i64], apply: bool) -> Result<MergeReport> {
        let tx = self.conn.unchecked_transaction()?;
        let mut kept = self.song(keep)?.context("the song to keep no longer exists")?;
        let mut report = MergeReport::default();
        let remove: Vec<i64> = remove.iter().copied().filter(|&id| id != keep).collect();
        for &id in &remove {
            let song = self.song(id)?.with_context(|| format!("song {id} no longer exists"))?;
            let fields = [
                (tk!("author"), &mut kept.author, &song.author),
                (tk!("copyright"), &mut kept.copyright, &song.copyright),
                (tk!("CCLI number"), &mut kept.ccli, &song.ccli),
                (tk!("key"), &mut kept.key, &song.key),
                (tk!("tags"), &mut kept.tags, &song.tags),
                (tk!("song book"), &mut kept.songbook, &song.songbook),
                (tk!("song book number"), &mut kept.songbook_number, &song.songbook_number),
                (tk!("alternate title"), &mut kept.alt_title, &song.alt_title),
                (tk!("notes"), &mut kept.notes, &song.notes),
                (tk!("translation"), &mut kept.translation, &song.translation),
            ];
            for (name, field, from) in fields {
                if field.trim().is_empty() && !from.trim().is_empty() {
                    field.clone_from(from);
                    report.filled.push(name);
                }
            }
            if kept.tempo == 0 && song.tempo != 0 {
                kept.tempo = song.tempo;
                report.filled.push(tk!("tempo"));
            }
            for (name, order) in &song.arrangements {
                if kept.named_arrangement(name).is_none() {
                    kept.arrangements.push((name.clone(), order.clone()));
                    report.arrangements.push(name.clone());
                }
            }
            // A day both were shown stays one use (the key is song and day).
            let moved = "UPDATE OR IGNORE song_usage SET song_id = ?1 WHERE song_id = ?2";
            report.usage += self.conn.execute(moved, [keep, id])?;
            self.conn.execute("DELETE FROM song_usage WHERE song_id = ?1", [id])?;
            report.removed.push(song.title);
        }
        let rows: Vec<(i64, String)> = {
            let mut stmt = self.conn.prepare("SELECT id, data FROM service_items")?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        for (id, data) in rows {
            if let Some(data) = repoint_song_item(&data, &remove, keep) {
                self.conn.execute("UPDATE service_items SET data = ?1 WHERE id = ?2", params![data, id])?;
                report.items += 1;
            }
        }
        self.save_song(&kept)?;
        for &id in &remove {
            self.delete_song(id)?;
        }
        if apply {
            tx.commit()?;
        }
        Ok(report)
    }

    /// Times each song was shown (days in `song_usage`), by song id.
    pub fn song_use_counts(&self) -> Result<std::collections::HashMap<i64, i64>> {
        let mut stmt = self.conn.prepare("SELECT song_id, COUNT(*) FROM song_usage GROUP BY song_id")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The names of the services with an item for each song, once each, by song id.
    pub fn song_services(&self) -> Result<std::collections::HashMap<i64, Vec<String>>> {
        let mut stmt = self.conn.prepare(
            "SELECT services.name, service_items.data FROM service_items
             JOIN services ON services.id = service_items.service_id ORDER BY services.id DESC",
        )?;
        let mut by_song: std::collections::HashMap<i64, Vec<String>> = std::collections::HashMap::new();
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (name, data) = row?;
            if let Ok(ServiceItem { item: Item::Song { song_id, .. }, .. }) = serde_json::from_str(&data) {
                let names = by_song.entry(song_id).or_default();
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        Ok(by_song)
    }

    /// Adds new songs in one transaction, skipping any whose title and lyrics match a song
    /// already there or earlier in `songs` (ignoring case and surrounding whitespace). Returns
    /// how many were added.
    pub fn add_songs(&self, songs: &[Song]) -> Result<usize> {
        let key = song_key;
        let tx = self.conn.unchecked_transaction()?;
        let mut seen = std::collections::HashSet::new();
        {
            let mut stmt = tx.prepare("SELECT title, lyrics FROM songs")?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                seen.insert(key(&r.get::<_, String>(0)?, &r.get::<_, String>(1)?));
            }
        }
        let mut added = 0;
        for song in songs {
            if seen.insert(key(&song.title, &song.lyrics)) {
                self.save_song(&Song { id: 0, ..song.clone() })?;
                added += 1;
            }
        }
        tx.commit()?;
        Ok(added)
    }

    /// Replaces any bible with the same name. Returns its id.
    pub fn import_bible(&self, bible: &ParsedBible) -> Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM verses_fts WHERE bible_id IN (SELECT id FROM bibles WHERE name = ?1)", [&bible.name])?;
        tx.execute("DELETE FROM bibles WHERE name = ?1", [&bible.name])?;
        tx.execute("INSERT INTO bibles (name) VALUES (?1)", [&bible.name])?;
        let id = tx.last_insert_rowid();
        {
            let mut stmt = tx.prepare("INSERT INTO books (bible_id, number, name) VALUES (?1, ?2, ?3)")?;
            for b in &bible.books {
                stmt.execute(params![id, b.number, b.name])?;
            }
            let mut stmt = tx.prepare(
                "INSERT INTO verses (bible_id, book, chapter, verse, text) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for v in &bible.verses {
                stmt.execute(params![id, v.book, v.chapter, v.verse, v.text])?;
            }
        }
        tx.execute(
            "INSERT INTO verses_fts (text, bible_id, book, chapter, verse)
             SELECT text, bible_id, book, chapter, verse FROM verses WHERE bible_id = ?1",
            [id],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// (id, name) sorted by name.
    pub fn bibles(&self) -> Result<Vec<(i64, String)>> {
        let mut stmt = self.conn.prepare("SELECT id, name FROM bibles ORDER BY name COLLATE NOCASE")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn delete_bible(&self, id: i64) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM verses_fts WHERE bible_id = ?1", [id])?;
        tx.execute("DELETE FROM bibles WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn books(&self, bible: i64) -> Result<Vec<Book>> {
        let mut stmt = self.conn.prepare("SELECT number, name FROM books WHERE bible_id = ?1 ORDER BY number")?;
        let rows = stmt.query_map([bible], |r| Ok(Book { number: r.get(0)?, name: r.get(1)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn chapter_count(&self, bible: i64, book: u32) -> Result<u32> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(MAX(chapter), 0) FROM verses WHERE bible_id = ?1 AND book = ?2",
            params![bible, book],
            |r| r.get(0),
        )?)
    }

    pub fn verses(&self, bible: i64, book: u32, chapter: u32) -> Result<Vec<Verse>> {
        let mut stmt = self.conn.prepare(
            "SELECT verse, text FROM verses WHERE bible_id = ?1 AND book = ?2 AND chapter = ?3 ORDER BY verse",
        )?;
        let rows = stmt.query_map(params![bible, book, chapter], |r| {
            Ok(Verse { book, chapter, verse: r.get(0)?, text: r.get(1)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Verses with every word of `query` as a word prefix (case and accents ignored): those with
    /// the exact phrase first, then in Bible order.
    pub fn search_verses(&self, bible: i64, query: &str, limit: usize) -> Result<Vec<Verse>> {
        let Some(words) = fts_prefix_query(query) else { return Ok(vec![]) };
        let phrase = format!("\"{}\"", query.split_whitespace().collect::<Vec<_>>().join(" ").replace('"', "\"\""));
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = self.conn.prepare(
            "SELECT book, chapter, verse, text FROM verses_fts WHERE verses_fts MATCH ?1 AND bible_id = ?2
             ORDER BY rowid IN (SELECT rowid FROM verses_fts WHERE verses_fts MATCH ?3) DESC, book, chapter, verse
             LIMIT ?4",
        )?;
        let rows = stmt.query_map(params![words, bible, phrase, limit], |r| {
            Ok(Verse { book: r.get(0)?, chapter: r.get(1)?, verse: r.get(2)?, text: r.get(3)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every theme, oldest first, with background files resolved in the media folder.
    pub fn themes(&self) -> Result<Vec<Theme>> {
        let mut stmt = self.conn.prepare("SELECT id, name, data FROM themes ORDER BY id")?;
        let rows = stmt.query_map([], theme_row)?;
        Ok(rows.map(|t| t.map(|t| self.resolve_media(t))).collect::<rusqlite::Result<_>>()?)
    }

    fn resolve_media(&self, theme: Theme) -> Theme {
        Theme { background: map_media(&theme.background, |p| media_absolute(p, &self.media)), ..theme }
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    /// Notes that `song` was shown on the output today (local date).
    // shortcut: once per song per day, so two services on one day count as one; upgrade to a per-service count if churches ask.
    pub fn record_song_use(&self, song: &Song) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO song_usage (song_id, day, title, author, copyright, ccli)
             VALUES (?1, date('now', 'localtime'), ?2, ?3, ?4, ?5)",
            params![song.id, song.title, song.author, song.copyright, song.ccli],
        )?;
        Ok(())
    }

    /// The schema version, which every migration in `init` has brought up to date.
    pub fn schema_version(&self) -> Result<i32> {
        Ok(self.conn.pragma_query_value(None, "user_version", |r| r.get(0))?)
    }

    /// Writes a consistent copy of the whole database to `path`, which must not exist yet.
    pub fn vacuum_into(&self, path: &Path) -> Result<()> {
        let path = path.to_str().context("backup path isn't valid UTF-8")?;
        self.conn.execute("VACUUM INTO ?1", [path]).with_context(|| format!("can't copy the library to {path}"))?;
        Ok(())
    }

    /// Every recorded song use as CSV, oldest first.
    pub fn song_usage_csv(&self) -> Result<String> {
        let mut stmt = self.conn.prepare(
            "SELECT day, title, author, ccli, copyright FROM song_usage ORDER BY day, title COLLATE NOCASE",
        )?;
        let mut csv = String::from("Date,Title,Author,CCLI Song Number,Copyright\r\n");
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let fields: Vec<String> = (0..5).map(|i| r.get::<_, String>(i).map(|f| csv_field(&f))).collect::<rusqlite::Result<_>>()?;
            csv.push_str(&fields.join(","));
            csv.push_str("\r\n");
        }
        Ok(csv)
    }
}

/// Service orders.
impl Db {
    /// Every service, newest first.
    pub fn services(&self) -> Result<Vec<ServiceRow>> {
        let mut stmt = self.conn.prepare("SELECT id, name, date, start FROM services ORDER BY id DESC")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// `start` is minutes after local midnight (under 24 hours); None clears it.
    pub fn set_service_start(&self, id: i64, start: Option<u32>) -> Result<()> {
        if start.is_some_and(|m| m >= 24 * 60) {
            bail!("start time out of range");
        }
        if self.conn.execute("UPDATE services SET start = ?1 WHERE id = ?2", params![start, id])? == 0 {
            bail!("service {id} not found");
        }
        Ok(())
    }

    /// `date` is `yyyy-mm-dd`; None makes it undated.
    pub fn set_service_date(&self, id: i64, date: Option<&str>) -> Result<()> {
        if self.conn.execute("UPDATE services SET date = ?1 WHERE id = ?2", params![date, id])? == 0 {
            bail!("service {id} not found");
        }
        Ok(())
    }

    /// Returns the new service's id.
    pub fn create_service(&self, name: &str) -> Result<i64> {
        let name = name.trim();
        if name.is_empty() {
            bail!("service name must not be empty");
        }
        self.conn.execute("INSERT INTO services (name) VALUES (?1)", [name])?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn rename_service(&self, id: i64, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            bail!("service name must not be empty");
        }
        if self.conn.execute("UPDATE services SET name = ?1 WHERE id = ?2", params![name, id])? == 0 {
            bail!("service {id} not found");
        }
        Ok(())
    }

    /// A new service called `name` with copies of service `id`'s items (new ids, same order), in
    /// one transaction. Returns the new service's id.
    pub fn duplicate_service(&self, id: i64, name: &str) -> Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        if tx.query_row("SELECT COUNT(*) FROM services WHERE id = ?1", [id], |r| r.get::<_, i64>(0))? == 0 {
            bail!("service {id} not found");
        }
        let copy = self.create_service(name)?;
        // The plan's start time comes along; the date is the caller's.
        tx.execute("UPDATE services SET start = (SELECT start FROM services WHERE id = ?2) WHERE id = ?1", params![copy, id])?;
        tx.execute(
            "INSERT INTO service_items (service_id, position, data)
             SELECT ?1, position, data FROM service_items WHERE service_id = ?2 ORDER BY position",
            params![copy, id],
        )?;
        tx.commit()?;
        Ok(copy)
    }

    /// Its items go with it.
    pub fn delete_service(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM services WHERE id = ?1", [id])?;
        Ok(())
    }

    /// The service's items in order.
    pub fn service_items(&self, service: i64) -> Result<Vec<ServiceItem>> {
        let mut stmt =
            self.conn.prepare("SELECT id, data FROM service_items WHERE service_id = ?1 ORDER BY position")?;
        let rows = stmt.query_map([service], |r| {
            let data: String = r.get(1)?;
            // An unknown kind keeps its whole row, note included, and has no note of its own.
            let item = serde_json::from_str(&data).unwrap_or_else(|_| ServiceItem::new(Item::Unknown(data)));
            Ok(ServiceItem { id: r.get(0)?, ..item })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Makes `items`, in this order, the service's whole list: new items (id 0) are added, items
    /// left out are removed. Returns each item's id.
    pub fn save_service_items(&self, service: i64, items: &[ServiceItem]) -> Result<Vec<i64>> {
        let tx = self.conn.unchecked_transaction()?;
        if tx.query_row("SELECT COUNT(*) FROM services WHERE id = ?1", [service], |r| r.get::<_, i64>(0))? == 0 {
            bail!("service {service} not found");
        }
        tx.execute("DELETE FROM service_items WHERE service_id = ?1", [service])?;
        let mut ids = vec![0; items.len()];
        {
            let mut stmt =
                tx.prepare("INSERT INTO service_items (id, service_id, position, data) VALUES (?1, ?2, ?3, ?4)")?;
            // Kept ids first: a new row takes the highest id + 1, which may be one not yet written back.
            for new in [false, true] {
                for (position, it) in items.iter().enumerate().filter(|(_, it)| (it.id == 0) == new) {
                    let id = (it.id != 0).then_some(it.id);
                    let data = match &it.item {
                        Item::Unknown(raw) => raw.clone(),
                        _ => serde_json::to_string(it)?,
                    };
                    stmt.execute(params![id, service, position as i64, data])?;
                    ids[position] = tx.last_insert_rowid();
                }
            }
        }
        tx.commit()?;
        Ok(ids)
    }
}

/// What `Db::merge_songs` did, or would do: service items repointed, usage days moved, named
/// arrangements copied, fields filled (names as translation keys, once per removed song that
/// filled one) and the removed songs' titles.
#[derive(Debug, Default, PartialEq)]
pub struct MergeReport {
    pub items: usize,
    pub usage: usize,
    pub arrangements: Vec<String>,
    pub filled: Vec<&'static str>,
    pub removed: Vec<String>,
}

/// A song item row's JSON pointing at `to` instead of one of `from`, every other byte unchanged;
/// None when the row is not a song item for one of `from`.
fn repoint_song_item(data: &str, from: &[i64], to: i64) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(data).ok()?;
    let id = value.get("song_id")?.as_i64()?;
    if value.get("kind")?.as_str()? != "song" || !from.contains(&id) {
        return None;
    }
    // The top-level `song_id` value's bytes: walk strings and nesting, so no text inside a string
    // and no nested object's key can match.
    let bytes = data.as_bytes();
    let (mut depth, mut i) = (0usize, 0usize);
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let start = i + 1;
                i = start;
                while bytes[i] != b'"' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
                let key = &data[start..i];
                i += 1;
                let rest = data[i..].trim_start();
                if depth == 1 && key == "song_id" && rest.starts_with(':') {
                    let value = rest[1..].trim_start();
                    let at = data.len() - value.len();
                    let len = value.find(|c: char| !(c.is_ascii_digit() || c == '-')).unwrap_or(value.len());
                    return Some(format!("{}{to}{}", &data[..at], &data[at + len..]));
                }
                continue;
            }
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        i += 1;
    }
    None
}

/// What makes two songs duplicates for an import: title and lyrics, ignoring case and
/// surrounding whitespace (`add_songs`, service packages).
pub fn song_key(title: &str, lyrics: &str) -> (String, String) {
    (title.trim().to_lowercase(), lyrics.trim().to_lowercase())
}

/// Service packages (`package.rs`): one transaction around many calls.
impl Db {
    /// Runs `f` in one transaction, committed only when it returns Ok. `f` must not call a method
    /// that opens its own transaction (`add_songs`, `save_service_items`, `import_bible`…).
    pub fn in_transaction<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let tx = self.conn.unchecked_transaction()?;
        let value = f()?;
        tx.commit()?;
        Ok(value)
    }

    /// Writes item rows, JSON as stored, as the whole list of the new, empty service `service`.
    pub fn insert_service_rows(&self, service: i64, rows: &[String]) -> Result<()> {
        let mut stmt = self.conn.prepare("INSERT INTO service_items (service_id, position, data) VALUES (?1, ?2, ?3)")?;
        for (position, data) in rows.iter().enumerate() {
            stmt.execute(params![service, position as i64, data])?;
        }
        Ok(())
    }
}

/// Quoted when it holds a comma, quote or line break (RFC 4180).
fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

/// Theme and media editing, for the theme editor.
impl Db {
    #[cfg(test)]
    pub fn theme(&self, id: i64) -> Result<Option<Theme>> {
        Ok(self
            .conn
            .query_row("SELECT id, name, data FROM themes WHERE id = ?1", [id], theme_row)
            .optional()?
            .map(|t| self.resolve_media(t)))
    }

    /// Insert when id == 0, else update. Returns the id.
    pub fn save_theme(&self, theme: &Theme) -> Result<i64> {
        let name = theme.name.trim();
        if name.is_empty() {
            bail!("theme name must not be empty");
        }
        let background = map_media(&theme.background, |p| media_relative(p, &self.media));
        let data = serde_json::to_string(&Theme { background, ..theme.clone() })?;
        if theme.id == 0 {
            self.conn.execute("INSERT INTO themes (name, data) VALUES (?1, ?2)", params![name, data])?;
            return Ok(self.conn.last_insert_rowid());
        }
        let n = self
            .conn
            .execute("UPDATE themes SET name = ?1, data = ?2 WHERE id = ?3", params![name, data, theme.id])?;
        if n == 0 {
            bail!("theme {} not found", theme.id);
        }
        Ok(theme.id)
    }

    /// Songs using it go back to the default song theme, and the default song or Bible theme
    /// moves to the oldest remaining theme. The last theme can't be deleted.
    pub fn delete_theme(&self, id: i64) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let other: Option<i64> = tx
            .query_row("SELECT id FROM themes WHERE id != ?1 ORDER BY id LIMIT 1", [id], |r| r.get(0))
            .optional()?;
        let Some(other) = other else { bail!("the last theme can't be deleted") };
        tx.execute("UPDATE songs SET theme_id = NULL WHERE theme_id = ?1", [id])?;
        tx.execute("DELETE FROM themes WHERE id = ?1", [id])?;
        for key in THEME_SETTINGS {
            tx.execute(
                "UPDATE settings SET value = ?1 WHERE key = ?2 AND value = ?3",
                params![other.to_string(), key, id.to_string()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// `media/` next to the library file, where imported backgrounds live. Created on demand.
    pub fn media_dir(&self) -> PathBuf {
        // A failure shows up as an error when copying into it.
        let _ = std::fs::create_dir_all(&self.media);
        self.media.clone()
    }
}

/// The media bin.
impl Db {
    /// Every file in the media bin, by name (case ignored), with paths resolved in the media folder.
    /// A kind a newer version added is left out.
    pub fn media(&self) -> Result<Vec<Media>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, file, kind, duration_ms, pages FROM media ORDER BY name COLLATE NOCASE, id")?;
        let rows = stmt.query_map([], |r| {
            let (file, kind): (String, String) = (r.get(2)?, r.get(3)?);
            Ok(MediaKind::parse(&kind).map(|kind| Media {
                id: r.get(0).unwrap_or_default(),
                name: r.get(1).unwrap_or_default(),
                path: media_absolute(Path::new(&file), &self.media),
                kind,
                duration_ms: r.get::<_, i64>(4).unwrap_or_default().max(0) as u64,
                pages: r.get(5).unwrap_or_default(),
            }))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().flatten().collect())
    }

    /// Records a file already copied into the media folder (`import_media`). Returns its id.
    pub fn add_media(&self, m: &Media) -> Result<i64> {
        let file = media_relative(&m.path, &self.media);
        self.conn.execute(
            "INSERT INTO media (name, file, kind, duration_ms, pages) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![m.name, file.to_string_lossy(), m.kind.as_str(), m.duration_ms as i64, m.pages],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Renames media `id` in the bin. Service items keep the name they were added with.
    pub fn rename_media(&self, id: i64, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            bail!("media name must not be empty");
        }
        self.conn.execute("UPDATE media SET name = ?1 WHERE id = ?2", params![name, id])?;
        Ok(())
    }

    /// Deletes media `id` and its file, unless a theme shows the file or a service holds it: then
    /// nothing is deleted and those are returned, named for the operator ("service \"Sunday\"").
    pub fn delete_media(&self, id: i64) -> Result<Vec<String>> {
        let Some(m) = self.media()?.into_iter().find(|m| m.id == id) else { return Ok(vec![]) };
        let mut users: Vec<String> = self
            .themes()?
            .into_iter()
            .filter(|t| matches!(&t.background, Background::Image(p) | Background::Video(p) if *p == m.path))
            .map(|t| t!("theme \"%{name}\"", name = t.name).into_owned())
            .collect();
        let mut stmt = self.conn.prepare(
            "SELECT services.name, service_items.data FROM service_items
             JOIN services ON services.id = service_items.service_id ORDER BY services.id",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (service, data) = row?;
            let holds = matches!(serde_json::from_str::<ServiceItem>(&data),
                Ok(ServiceItem { item: Item::Media { ids, .. }, .. }) if ids.contains(&id));
            let name = t!("service \"%{name}\"", name = service).into_owned();
            if holds && !users.contains(&name) {
                users.push(name);
            }
        }
        if users.is_empty() {
            self.conn.execute("DELETE FROM media WHERE id = ?1", [id])?;
            // Only ever a file the bin copied into the media folder: directly in it, so no `..` leads out.
            if m.path.parent() == Some(self.media.as_path())
                && let Err(e) = std::fs::remove_file(&m.path)
            {
                log::warn!("can't delete {}: {e}", m.path.display());
            }
        }
        Ok(users)
    }
}

/// Copies `src` into the media folder `dir` (`Db::media_dir`), keeping its name and extension
/// (`name-2.jpg` when taken), and returns the copy's path. Needs no `Db`, so it runs on any thread.
pub fn import_media(dir: &Path, src: &Path) -> Result<PathBuf> {
    use std::io::ErrorKind;
    let stem = src.file_stem().map_or("media".into(), |s| s.to_string_lossy());
    let ext = src.extension().map_or(String::new(), |e| format!(".{}", e.to_string_lossy()));
    let mut from = std::fs::File::open(src).with_context(|| format!("can't open {}", src.display()))?;
    for n in 1.. {
        let name = if n == 1 { format!("{stem}{ext}") } else { format!("{stem}-{n}{ext}") };
        let path = dir.join(name);
        // create_new claims the name atomically, so two imports never share a file.
        let mut to = match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e).with_context(|| format!("can't write {}", path.display())),
        };
        if let Err(e) = std::io::copy(&mut from, &mut to) {
            let _ = std::fs::remove_file(&path);
            return Err(e).with_context(|| format!("can't copy {}", src.display()));
        }
        return Ok(path);
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{HAlign, Outline, TransitionStyle};

    fn song(title: &str, lyrics: &str) -> Song {
        Song { title: title.into(), lyrics: lyrics.into(), ..Default::default() }
    }

    fn titles(songs: Vec<Song>) -> Vec<String> {
        songs.into_iter().map(|s| s.title).collect()
    }

    #[test]
    fn song_crud_and_search() -> Result<()> {
        let db = Db::open_in_memory()?;
        let a = db.save_song(&song("  amazing Grace ", "how sweet the sound"))?;
        let b = db.save_song(&song("Blessed 100%", "it_is well"))?;
        db.save_song(&song("Cornerstone", "my hope is built"))?;

        assert_eq!(titles(db.search_songs("")?), ["amazing Grace", "Blessed 100%", "Cornerstone"]);
        assert_eq!(titles(db.search_songs("GRACE")?), ["amazing Grace"]);
        assert_eq!(titles(db.search_songs("hope")?), ["Cornerstone"]);
        // `%` and `_` are word breaks, not wildcards.
        assert!(db.search_songs("%")?.is_empty());
        assert_eq!(titles(db.search_songs("100%")?), ["Blessed 100%"]);
        assert_eq!(titles(db.search_songs("it_is")?), ["Blessed 100%"]);
        assert!(db.search_songs("o_e")?.is_empty());

        let mut s = db.search_songs("grace")?.remove(0);
        assert_eq!(s.id, a);
        s.author = "Newton".into();
        s.title = "Amazing Grace".into();
        assert_eq!(db.save_song(&s)?, a);
        assert_eq!(db.search_songs("newton")?, vec![s.clone()]);
        assert_eq!(db.search_songs("amazing")?, vec![s.clone()]);

        assert!(db.save_song(&song("   ", "x")).is_err());
        assert!(db.save_song(&Song { id: 999, ..s.clone() }).is_err());

        db.delete_song(b)?;
        assert_eq!(titles(db.search_songs("")?), ["Amazing Grace", "Cornerstone"]);
        Ok(())
    }

    fn bible(name: &str, chapters: u32, verses: u32, word: &str) -> ParsedBible {
        let books = vec![Book { number: 1, name: "Genesis".into() }, Book { number: 2, name: "Exodus".into() }];
        let mut vs = Vec::new();
        for book in [2, 1] {
            for chapter in 1..=chapters {
                for verse in (1..=verses).rev() {
                    vs.push(Verse { book, chapter, verse, text: format!("{word} {book}:{chapter}:{verse}") });
                }
            }
        }
        ParsedBible { name: name.into(), books, verses: vs }
    }

    #[test]
    fn bible_import_and_queries() -> Result<()> {
        let db = Db::open_in_memory()?;
        // ~31k verses, the size of a full bible.
        let kjv = db.import_bible(&bible("KJV", 120, 130, "old"))?;
        let asv = db.import_bible(&bible("ASV", 2, 3, "asv"))?;
        assert_eq!(db.bibles()?, vec![(asv, "ASV".into()), (kjv, "KJV".into())]);

        let kjv = db.import_bible(&bible("KJV", 3, 4, "new"))?;
        assert_eq!(db.bibles()?.len(), 2);
        let n: i64 = db.conn.query_row("SELECT COUNT(*) FROM verses", [], |r| r.get(0))?;
        assert_eq!(n, 2 * 3 * 4 + 2 * 2 * 3);
        // Replacing a translation replaces its search index too.
        let indexed = || -> Result<i64> { Ok(db.conn.query_row("SELECT COUNT(*) FROM verses_fts", [], |r| r.get(0))?) };
        assert_eq!(indexed()?, n);
        assert!(db.search_verses(kjv, "old", 10)?.is_empty());
        assert_eq!(db.search_verses(kjv, "new", 1000)?.len(), 2 * 3 * 4);

        assert_eq!(db.books(kjv)?.iter().map(|b| b.number).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(db.chapter_count(kjv, 1)?, 3);
        assert_eq!(db.chapter_count(kjv, 40)?, 0);
        let vs = db.verses(kjv, 2, 3)?;
        assert_eq!(vs.iter().map(|v| v.verse).collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert_eq!(vs[0], Verse { book: 2, chapter: 3, verse: 1, text: "new 2:3:1".into() });

        db.delete_bible(kjv)?;
        assert_eq!(indexed()?, 2 * 2 * 3);
        assert_eq!(db.bibles()?, vec![(asv, "ASV".into())]);
        assert!(db.books(kjv)?.is_empty());
        assert!(db.verses(kjv, 2, 3)?.is_empty());
        let n: i64 = db.conn.query_row("SELECT COUNT(*) FROM books", [], |r| r.get(0))?;
        assert_eq!(n, 2);
        Ok(())
    }

    #[test]
    fn search_ranking_and_new_fields() -> Result<()> {
        let db = Db::open_in_memory()?;
        for (title, author, lyrics) in [
            ("Zion lyric", "", "we sing of love"),
            ("Above all", "", "love so amazing"),
            ("Beautiful love", "", ""),
            ("love divine", "", ""),
            ("Cornerstone", "LOVEJOY", ""),
            ("Lovely", "", ""),
            ("Unrelated", "", "nothing here"),
        ] {
            db.save_song(&Song {
                title: title.into(),
                author: author.into(),
                lyrics: lyrics.into(),
                ..Default::default()
            })?;
        }
        assert_eq!(
            titles(db.search_songs("Love")?),
            ["love divine", "Lovely", "Beautiful love", "Cornerstone", "Above all", "Zion lyric"]
        );
        assert_eq!(titles(db.search_songs("")?)[0], "Above all");
        assert_eq!(db.search_songs("")?.len(), 7);

        let mut s = Song {
            title: "Oceans".into(),
            arrangement: "V1 C V2 C B".into(),
            copyright: "2013 Hillsong".into(),
            ccli: "6428767".into(),
            ..Default::default()
        };
        s.id = db.save_song(&s)?;
        assert_eq!(db.search_songs("oceans")?, vec![s.clone()]);
        s.arrangement = "C".into();
        s.ccli.clear();
        db.save_song(&s)?;
        assert_eq!(db.search_songs("oceans")?, vec![s]);
        Ok(())
    }

    #[test]
    fn migrates_v1_in_place() -> Result<()> {
        let path = std::env::temp_dir().join(format!("worship-badi-v1-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let conn = Connection::open(&path)?;
            conn.execute_batch(SCHEMA_V1)?;
            conn.execute("INSERT INTO songs (title, author, lyrics) VALUES ('Old', 'Me', 'la la')", [])?;
            conn.execute("INSERT INTO settings (key, value) VALUES ('k', 'v')", [])?;
        }
        let db = Db::open(&path)?;
        let version: i32 = db.conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        assert_eq!(version, 12);
        let old = db.search_songs("")?.remove(0);
        assert_eq!((old.title.as_str(), old.author.as_str(), old.lyrics.as_str()), ("Old", "Me", "la la"));
        assert_eq!((old.arrangement, old.copyright, old.ccli), (String::new(), String::new(), String::new()));
        assert_eq!(db.setting("k")?.as_deref(), Some("v"));
        drop(db);
        // Reopening an up-to-date database is a no-op.
        assert_eq!(Db::open(&path)?.search_songs("")?.len(), 1);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
        }

        let db = Db::open_in_memory()?;
        let version: i32 = db.conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        assert_eq!(version, 12);
        Ok(())
    }

    #[test]
    fn add_songs_skips_duplicates() -> Result<()> {
        let db = Db::open_in_memory()?;
        db.save_song(&song("Amazing Grace", "How sweet the sound"))?;
        let batch = [
            song("  amazing grace ", "how SWEET the sound\n"),
            Song { id: 99, ..song("Oceans", "You call me out") },
            song("OCEANS", " you call me out "),
            song("Oceans", "a different song"),
        ];
        assert_eq!(db.add_songs(&batch)?, 2);
        assert_eq!(titles(db.search_songs("")?), ["Amazing Grace", "Oceans", "Oceans"]);
        assert_eq!(db.add_songs(&batch)?, 0);
        Ok(())
    }

    #[test]
    fn song_usage_once_per_day_and_csv() -> Result<()> {
        let db = Db::open_in_memory()?;
        let title = "Holy, \"Holy\"";
        let s = Song { id: db.save_song(&song(title, ""))?, title: title.into(), ccli: "1234".into(), ..Default::default() };
        db.record_song_use(&s)?;
        db.record_song_use(&s)?;
        // The history outlives the song.
        db.delete_song(s.id)?;
        let csv = db.song_usage_csv()?;
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines.len(), 2, "{csv}");
        assert_eq!(lines[0], "Date,Title,Author,CCLI Song Number,Copyright");
        assert!(lines[1].ends_with(",\"Holy, \"\"Holy\"\"\",,1234,"), "{csv}");
        Ok(())
    }

    fn custom(title: &str) -> Item {
        Item::Custom { title: title.into(), text: String::new(), theme_id: None }
    }

    fn titles_of(items: &[ServiceItem]) -> Vec<&str> {
        items
            .iter()
            .map(|it| match &it.item {
                Item::Custom { title, .. } => title.as_str(),
                _ => "?",
            })
            .collect()
    }

    #[test]
    fn service_crud_and_ordering() -> Result<()> {
        let db = Db::open_in_memory()?;
        let a = db.create_service(" Sunday 7 Dec ")?;
        let b = db.create_service("Sunday 14 Dec")?;
        assert!(db.create_service("  ").is_err());
        assert_eq!(db.services()?, vec![(b, "Sunday 14 Dec".into(), None, None), (a, "Sunday 7 Dec".into(), None, None)]);
        db.rename_service(a, "Carols")?;
        assert!(db.rename_service(a, "").is_err());
        assert!(db.rename_service(999, "x").is_err());
        assert_eq!(db.services()?[1].1, "Carols");

        // Every kind round-trips, in order.
        let song_id = db.save_song(&song("Oceans", "you call me out"))?;
        let items = vec![
            Item::song(song_id, "Oceans".into()),
            Item::Passage {
                bible_id: 1,
                book: 43,
                chapter: 3,
                verse_start: Some(16),
                verse_end: Some(18),
                label: "John 3:16–18".into(),
                second_bible_id: Some(2),
            },
            Item::Custom { title: "Welcome".into(), text: "Hello\n\nNotices".into(), theme_id: Some(2) },
            Item::Countdown { label: "Service starts in".into(), minutes: 5, until: None, theme_id: None },
            Item::Countdown { label: "Welcome".into(), minutes: 5, until: Some(10 * 60), theme_id: Some(1) },
        ];
        let new: Vec<ServiceItem> = items.iter().map(|item| ServiceItem::new(item.clone())).collect();
        let ids = db.save_service_items(a, &new)?;
        let saved = db.service_items(a)?;
        assert_eq!(saved.iter().map(|it| it.id).collect::<Vec<_>>(), ids);
        assert_eq!(saved.iter().map(|it| it.item.clone()).collect::<Vec<_>>(), items);
        assert!(db.service_items(b)?.is_empty());
        assert_eq!(db.song(song_id)?.map(|s| s.title), Some("Oceans".into()));
        assert_eq!(db.song(song_id + 1)?, None);
        assert!(db.save_service_items(999, &new).is_err());
        Ok(())
    }

    #[test]
    fn old_countdown_without_until_round_trips() -> Result<()> {
        let db = Db::open_in_memory()?;
        let s = db.create_service("Sunday")?;
        let id = db.save_service_items(s, &[ServiceItem::new(custom("x"))])?[0];
        // As saved before `until` existed.
        let old = r#"{"kind":"countdown","label":"Starts in","minutes":7,"theme_id":null}"#;
        db.conn.execute("UPDATE service_items SET data = ?1 WHERE id = ?2", params![old, id])?;
        let items = db.service_items(s)?;
        let countdown = Item::Countdown { label: "Starts in".into(), minutes: 7, until: None, theme_id: None };
        assert_eq!(items[0].item, countdown);
        db.save_service_items(s, &items)?;
        assert_eq!(db.service_items(s)?, items);
        Ok(())
    }

    #[test]
    fn unknown_item_kind_survives_reorder_and_save() -> Result<()> {
        let db = Db::open_in_memory()?;
        let s = db.create_service("Sunday")?;
        let ids = db.save_service_items(s, &[ServiceItem::new(custom("a")), ServiceItem::new(custom("b"))])?;
        // As a newer version might save it.
        let future = r#"{"kind":"future_kind","title":"Offering","extra":{"loop":true,"n":[1,2]}}"#;
        db.conn.execute("UPDATE service_items SET data = ?1 WHERE id = ?2", params![future, ids[1]])?;
        let mut items = db.service_items(s)?;
        assert_eq!(items[1].item, Item::Unknown(future.into()));
        items.swap(0, 1);
        db.save_service_items(s, &items)?;
        let data: String = db.conn.query_row(
            "SELECT data FROM service_items WHERE service_id = ?1 AND position = 0",
            [s],
            |r| r.get(0),
        )?;
        assert_eq!(serde_json::from_str::<serde_json::Value>(&data)?, serde_json::from_str::<serde_json::Value>(future)?);
        assert_eq!(db.service_items(s)?, items);
        Ok(())
    }

    #[test]
    fn service_reorder_insert_remove_and_cascade() -> Result<()> {
        let db = Db::open_in_memory()?;
        let s = db.create_service("Sunday")?;
        let other = db.create_service("Other")?;
        let new = |t: &str| ServiceItem::new(custom(t));
        let ids = db.save_service_items(s, &[new("a"), new("b"), new("c")])?;
        db.save_service_items(other, &[new("x")])?;

        // Move c to the front and insert d after it: ids stay with their items.
        let mut items = db.service_items(s)?;
        items.swap(1, 2);
        items.swap(0, 1);
        items.insert(1, new("d"));
        let saved = db.save_service_items(s, &items)?;
        let items = db.service_items(s)?;
        assert_eq!(titles_of(&items), ["c", "d", "a", "b"]);
        assert_eq!((items[0].id, items[2].id, items[3].id), (ids[2], ids[0], ids[1]));
        assert_eq!(items[1].id, saved[1]);

        // A new item before kept ones never takes an id still to be written back (q's is the highest).
        let lone = db.create_service("Lone")?;
        let kept = db.save_service_items(lone, &[new("p"), new("q")])?;
        let mut lone_items = db.service_items(lone)?;
        lone_items.insert(1, new("r"));
        let lone_ids = db.save_service_items(lone, &lone_items)?;
        assert_eq!((lone_ids[0], lone_ids[2]), (kept[0], kept[1]));
        assert_eq!(titles_of(&db.service_items(lone)?), ["p", "r", "q"]);
        db.delete_service(lone)?;

        // Edit one, remove another.
        let mut items = items;
        items[1].item = custom("d2");
        items.remove(2);
        db.save_service_items(s, &items)?;
        assert_eq!(titles_of(&db.service_items(s)?), ["c", "d2", "b"]);

        // A broken row loads as unknown instead of failing the whole service.
        db.conn.execute("UPDATE service_items SET data = 'nope' WHERE id = ?1", [ids[1]])?;
        assert_eq!(db.service_items(s)?[2].item, Item::Unknown("nope".into()));

        // Deleting a service deletes its items only.
        db.delete_service(s)?;
        assert!(db.service_items(s)?.is_empty());
        let n: i64 = db.conn.query_row("SELECT COUNT(*) FROM service_items", [], |r| r.get(0))?;
        assert_eq!(n, 1);
        assert_eq!(db.services()?, vec![(other, "Other".into(), None, None)]);
        Ok(())
    }

    #[test]
    fn duplicate_service_copies_items_with_new_ids() -> Result<()> {
        let db = Db::open_in_memory()?;
        let s = db.create_service("Sunday")?;
        let new = |t: &str| ServiceItem::new(custom(t));
        let ids = db.save_service_items(s, &[new("a"), new("b"), new("c")])?;
        // Positions with a gap, as after a reorder elsewhere: order is kept, not positions.
        let mut items = db.service_items(s)?;
        items.swap(0, 2);
        db.save_service_items(s, &items)?;
        let before = db.service_items(s)?;

        let copy = db.duplicate_service(s, "Sunday copy")?;
        assert_eq!(db.services()?[0], (copy, "Sunday copy".into(), None, None));
        let copied = db.service_items(copy)?;
        assert_eq!(titles_of(&copied), ["c", "b", "a"]);
        assert!(copied.iter().all(|it| !ids.contains(&it.id)));
        // The original is untouched, and the copy saves on its own.
        assert_eq!(db.service_items(s)?, before);
        db.save_service_items(copy, &copied[..1])?;
        assert_eq!(db.service_items(s)?, before);

        assert!(db.duplicate_service(999, "x").is_err());
        assert!(db.duplicate_service(s, " ").is_err());
        assert_eq!(db.services()?.len(), 2);
        Ok(())
    }

    #[test]
    fn migrates_v4_to_v5() -> Result<()> {
        let path = std::env::temp_dir().join(format!("worship-badi-v4-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let conn = Connection::open(&path)?;
            conn.execute_batch(SCHEMA_V1)?;
            conn.execute_batch(MIGRATE_V2)?;
            conn.execute_batch(&format!("BEGIN; {MIGRATE_V3} COMMIT;"))?;
            conn.execute_batch(MIGRATE_V4)?;
            conn.execute("INSERT INTO songs (title, lyrics, theme_id) VALUES ('Old', 'la la', 7)", [])?;
            conn.execute("INSERT INTO settings (key, value) VALUES ('k', 'v')", [])?;
        }
        let db = Db::open(&path)?;
        let version: i32 = db.conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        assert_eq!(version, 12);
        let old = db.search_songs("")?.remove(0);
        assert_eq!((old.title.as_str(), old.theme_id), ("Old", Some(7)));
        assert_eq!(db.setting("k")?.as_deref(), Some("v"));
        assert!(db.services()?.is_empty());
        let s = db.create_service("Sunday")?;
        db.save_service_items(s, &[ServiceItem::new(Item::song(old.id, "Old".into()))])?;
        assert_eq!(db.service_items(s)?.len(), 1);
        drop(db);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
        }
        Ok(())
    }

    #[test]
    fn notes_and_headers_round_trip() -> Result<()> {
        let db = Db::open_in_memory()?;
        let s = db.create_service("Sunday")?;
        let header = ServiceItem::new(Item::Header { title: "Worship".into() });
        let noted = ServiceItem { note: "Key of G, skip verse 2".into(), ..ServiceItem::new(custom("a")) };
        db.save_service_items(s, &[header.clone(), noted.clone(), ServiceItem::new(custom("b"))])?;
        let items = db.service_items(s)?;
        assert_eq!(items.iter().map(|it| (&it.item, it.note.as_str())).collect::<Vec<_>>(), [
            (&header.item, ""),
            (&noted.item, "Key of G, skip verse 2"),
            (&custom("b"), ""),
        ]);
        assert!(!items[0].item.is_presentable() && items[1].item.is_presentable());
        // The note sits beside the item's fields, and only when there is one.
        let data = |id: i64| -> Result<String> {
            Ok(db.conn.query_row("SELECT data FROM service_items WHERE id = ?1", [id], |r| r.get(0))?)
        };
        assert_eq!(data(items[0].id)?, r#"{"kind":"header","title":"Worship"}"#);
        assert!(data(items[1].id)?.contains(r#""note":"Key of G, skip verse 2""#));
        assert!(!data(items[2].id)?.contains("note"));
        // An unknown kind keeps its note inside its row, written back unchanged.
        let newer = r#"{"kind":"video","path":"a.mp4","note":"loud"}"#;
        db.conn.execute("UPDATE service_items SET data = ?1 WHERE id = ?2", params![newer, items[2].id])?;
        let items = db.service_items(s)?;
        assert_eq!((&items[2].item, items[2].note.as_str()), (&Item::Unknown(newer.into()), ""));
        db.save_service_items(s, &items)?;
        assert_eq!(data(items[2].id)?, newer);
        Ok(())
    }

    #[test]
    fn service_dates() -> Result<()> {
        let db = Db::open_in_memory()?;
        let s = db.create_service("Sunday")?;
        db.set_service_date(s, Some("2026-12-13"))?;
        assert_eq!(db.services()?, vec![(s, "Sunday".into(), Some("2026-12-13".into()), None)]);
        db.set_service_date(s, None)?;
        assert_eq!(db.services()?[0].2, None);
        assert!(db.set_service_date(999, Some("2026-12-13")).is_err());
        Ok(())
    }

    #[test]
    fn service_start_times_and_planned_lengths() -> Result<()> {
        let db = Db::open_in_memory()?;
        let s = db.create_service("Sunday")?;
        db.set_service_start(s, Some(10 * 60))?;
        assert_eq!(db.services()?[0].3, Some(600));
        assert!(db.set_service_start(s, Some(24 * 60)).is_err());
        assert!(db.set_service_start(999, Some(600)).is_err());
        // A copy keeps the plan's start time.
        let copy = db.duplicate_service(s, "Copy")?;
        assert_eq!(db.services()?[0], (copy, "Copy".into(), None, Some(600)));
        db.set_service_start(s, None)?;
        assert_eq!(db.services()?[1].3, None);

        // A length sits beside the item's fields, only when set: rows without one stay byte for byte.
        let plain = ServiceItem::new(custom("a"));
        let timed = ServiceItem { planned_minutes: Some(5), ..ServiceItem::new(custom("b")) };
        db.save_service_items(s, &[plain.clone(), timed.clone()])?;
        let data = |id: i64| -> Result<String> {
            Ok(db.conn.query_row("SELECT data FROM service_items WHERE id = ?1", [id], |r| r.get(0))?)
        };
        let items = db.service_items(s)?;
        assert_eq!(data(items[0].id)?, r#"{"kind":"custom","title":"a","text":"","theme_id":null}"#);
        assert_eq!(data(items[1].id)?, r#"{"kind":"custom","title":"b","text":"","theme_id":null,"planned_minutes":5}"#);
        assert_eq!((items[0].planned_minutes, items[1].planned_minutes), (None, Some(5)));
        // A countdown's own `minutes` and the planned length don't clash.
        let countdown = Item::Countdown { label: "Soon".into(), minutes: 7, until: None, theme_id: None };
        let timed = ServiceItem { planned_minutes: Some(10), ..ServiceItem::new(countdown) };
        db.save_service_items(s, std::slice::from_ref(&timed))?;
        assert_eq!(db.service_items(s)?, [ServiceItem { id: db.service_items(s)?[0].id, ..timed }]);
        Ok(())
    }

    #[test]
    fn migrates_v11_to_v12_with_start_times() -> Result<()> {
        let path = std::env::temp_dir().join(format!("worship-badi-v11-v12-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            // A v11 library: today's schema without `services.start`.
            let db = Db::open(&path)?;
            db.conn.execute_batch("ALTER TABLE services DROP COLUMN start; PRAGMA user_version = 11;")?;
            let s = db.create_service("Sunday")?;
            db.set_service_date(s, Some("2026-12-13"))?;
            db.save_service_items(s, &[ServiceItem::new(custom("a"))])?;
        }
        let db = Db::open(&path)?;
        assert_eq!(db.schema_version()?, 12);
        // Old services have no start time, and their items no length.
        assert_eq!(db.services()?, vec![(1, "Sunday".into(), Some("2026-12-13".into()), None)]);
        assert_eq!(db.service_items(1)?[0].planned_minutes, None);
        db.set_service_start(1, Some(570))?;
        drop(db);
        let db = Db::open(&path)?;
        assert_eq!((db.schema_version()?, db.services()?[0].3), (12, Some(570)));
        drop(db);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
        }
        Ok(())
    }

    #[test]
    fn migrates_v5_to_v7() -> Result<()> {
        let path = std::env::temp_dir().join(format!("worship-badi-v5-v7-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let conn = Connection::open(&path)?;
            conn.execute_batch(SCHEMA_V1)?;
            conn.execute_batch(MIGRATE_V2)?;
            conn.execute_batch(&format!("BEGIN; {MIGRATE_V3} COMMIT;"))?;
            conn.execute_batch(MIGRATE_V4)?;
            conn.execute_batch(MIGRATE_V5)?;
            conn.execute("INSERT INTO services (name) VALUES ('Old')", [])?;
            let data = r#"{"kind":"custom","title":"Hi","text":"","theme_id":null}"#;
            conn.execute("INSERT INTO service_items (service_id, position, data) VALUES (1, 0, ?1)", [data])?;
        }
        let db = Db::open(&path)?;
        let version: i32 = db.conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        assert_eq!(version, 12);
        // Old services are undated, and their items load without notes.
        assert_eq!(db.services()?, vec![(1, "Old".into(), None, None)]);
        assert_eq!(db.service_items(1)?, vec![ServiceItem { id: 1, ..ServiceItem::new(custom("Hi")) }]);
        db.set_service_date(1, Some("2026-12-20"))?;
        assert_eq!(db.services()?[0].2.as_deref(), Some("2026-12-20"));
        drop(db);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
        }
        Ok(())
    }

    #[test]
    fn migrates_v7_to_v8_and_searches_lyrics_without_chords() -> Result<()> {
        let path = std::env::temp_dir().join(format!("worship-badi-v7-v8-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let conn = Connection::open(&path)?;
            conn.execute_batch(SCHEMA_V1)?;
            conn.execute_batch(MIGRATE_V2)?;
            conn.execute_batch(&format!("BEGIN; {MIGRATE_V3} COMMIT;"))?;
            conn.execute_batch(MIGRATE_V4)?;
            conn.execute_batch(MIGRATE_V5)?;
            conn.execute_batch(MIGRATE_V6)?;
            conn.execute_batch(MIGRATE_V7)?;
            let lyrics = "[Verse 1]\n[G]Glo[D]ry to the [C]King\n[G] [C]";
            conn.execute("INSERT INTO songs (title, author, lyrics) VALUES ('Crowns', 'Me', ?1)", [lyrics])?;
            // Before: the chord splits the word.
            let found: i64 = conn.query_row("SELECT COUNT(*) FROM songs_fts WHERE songs_fts MATCH 'glory'", [], |r| r.get(0))?;
            assert_eq!(found, 0);
        }
        let db = Db::open(&path)?;
        assert_eq!(db.schema_version()?, 12);
        let find = |q: &str| -> Result<Vec<String>> { Ok(titles(db.search_songs(q)?)) };
        assert_eq!(find("glory king")?, ["Crowns"]);
        assert_eq!(find("me crowns")?, ["Crowns"]);
        assert!(find("ry")?.is_empty());
        // Saving, adding and deleting keep the index chord-free.
        let mut crowns = db.search_songs("glory")?.remove(0);
        crowns.lyrics = "Ho[A]ly, [E]ho[D]ly".into();
        db.save_song(&crowns)?;
        assert_eq!(find("holy")?, ["Crowns"]);
        assert!(find("king")?.is_empty());
        db.add_songs(&[song("New", "Wor[G]thy is the [C]Lamb")])?;
        assert_eq!(find("worthy")?, ["New"]);
        db.delete_song(crowns.id)?;
        assert!(find("holy")?.is_empty());
        db.conn.execute("INSERT INTO songs_fts (songs_fts) VALUES ('integrity-check')", [])?;
        drop(db);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
        }
        Ok(())
    }

    #[test]
    fn migrates_v9_to_v10_and_searches_translations() -> Result<()> {
        let path = std::env::temp_dir().join(format!("worship-badi-v9-v10-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let conn = Connection::open(&path)?;
            conn.execute_batch(SCHEMA_V1)?;
            conn.execute_batch(MIGRATE_V2)?;
            conn.execute_batch(&format!("BEGIN; {MIGRATE_V3} COMMIT;"))?;
            for migration in [MIGRATE_V4, MIGRATE_V5, MIGRATE_V6, MIGRATE_V7] {
                conn.execute_batch(migration)?;
            }
            conn.execute_batch(&format!("BEGIN; {MIGRATE_V8} COMMIT;"))?;
            conn.execute_batch(MIGRATE_V9)?;
            conn.execute("INSERT INTO songs (title, lyrics) VALUES ('Grace', 'Amazing grace')", [])?;
            index_song(&conn, 1, "Amazing grace", "")?;
        }
        let db = Db::open(&path)?;
        assert_eq!(db.schema_version()?, 12);
        let find = |q: &str| -> Result<Vec<String>> { Ok(titles(db.search_songs(q)?)) };
        // Still searchable as it was, with no translation yet.
        assert_eq!(find("amazing")?, ["Grace"]);
        let mut grace = db.song(1)?.unwrap();
        assert_eq!(grace.translation, "");
        // A translation's words are found too, its chords not in the way.
        grace.translation = "[Verse 1]\nSublime [G]gra[D]cia".into();
        db.save_song(&grace)?;
        assert_eq!(db.song(1)?.unwrap().translation, grace.translation);
        assert_eq!(find("gracia sublime")?, ["Grace"]);
        assert_eq!(find("amazing")?, ["Grace"]);
        db.add_songs(&[Song { translation: "Santo santo".into(), ..song("Holy", "Holy holy") }])?;
        assert_eq!(find("santo")?, ["Holy"]);
        db.delete_song(grace.id)?;
        assert!(find("gracia")?.is_empty());
        db.conn.execute("INSERT INTO songs_fts (songs_fts) VALUES ('integrity-check')", [])?;
        drop(db);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
        }
        Ok(())
    }

    #[test]
    fn migrates_v7_to_v9_with_named_arrangements() -> Result<()> {
        let path = std::env::temp_dir().join(format!("worship-badi-v7-v9-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let conn = Connection::open(&path)?;
            conn.execute_batch(SCHEMA_V1)?;
            conn.execute_batch(MIGRATE_V2)?;
            conn.execute_batch(&format!("BEGIN; {MIGRATE_V3} COMMIT;"))?;
            for migration in [MIGRATE_V4, MIGRATE_V5, MIGRATE_V6, MIGRATE_V7] {
                conn.execute_batch(migration)?;
            }
            conn.execute("INSERT INTO songs (title, lyrics, arrangement) VALUES ('Old', '[V1]\nla', 'V1 V1')", [])?;
            conn.execute("INSERT INTO services (name) VALUES ('Sunday')", [])?;
            let data = r#"{"kind":"song","song_id":1,"title":"Old"}"#;
            conn.execute("INSERT INTO service_items (service_id, position, data) VALUES (1, 0, ?1)", [data])?;
        }
        let db = Db::open(&path)?;
        assert_eq!(db.schema_version()?, 12);
        // Songs have no named arrangements yet, and items saved before have no choices.
        let mut old = db.song(1)?.unwrap();
        assert_eq!((old.arrangement.as_str(), old.arrangements.len()), ("V1 V1", 0));
        assert_eq!(db.service_items(1)?[0].item, Item::song(1, "Old".into()));
        old.arrangements = vec![("Short".into(), "V1".into())];
        db.save_song(&old)?;
        assert_eq!(db.song(1)?.unwrap().arrangements, old.arrangements);
        drop(db);
        assert_eq!(Db::open(&path)?.schema_version()?, 12);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
        }
        Ok(())
    }

    #[test]
    fn migrates_v10_to_v11_with_the_media_bin() -> Result<()> {
        let path = std::env::temp_dir().join(format!("worship-badi-v10-v11-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            // A v10 library: today's schema without the media table.
            let db = Db::open(&path)?;
            db.conn.execute_batch("DROP TABLE media; ALTER TABLE services DROP COLUMN start; PRAGMA user_version = 10;")?;
            db.create_service("Sunday")?;
        }
        let db = Db::open(&path)?;
        assert_eq!(db.schema_version()?, 12);
        assert_eq!(db.media()?, vec![]);
        assert_eq!(db.services()?.len(), 1);
        let clip = Media { id: 0, name: "Clip".into(), path: "/elsewhere/clip.mp4".into(), kind: MediaKind::Video, duration_ms: 1500, pages: 0 };
        let id = db.add_media(&clip)?;
        assert_eq!(db.media()?, vec![Media { id, ..clip }]);
        drop(db);
        assert_eq!(Db::open(&path)?.schema_version()?, 12);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
        }
        Ok(())
    }

    #[test]
    fn the_media_bin_keeps_a_file_while_something_uses_it() -> Result<()> {
        let db = Db::open_in_memory()?;
        let dir = db.media_dir();
        let file = |name: &str, kind| -> Result<Media> {
            let path = dir.join(name);
            std::fs::write(&path, b"x")?;
            let mut m = Media { id: 0, name: name.into(), path, kind, duration_ms: 61_000, pages: 0 };
            m.id = db.add_media(&m)?;
            Ok(m)
        };
        let (song, deck, bg) = (file("song.mp3", MediaKind::Audio)?, file("Deck.pdf", MediaKind::Pdf)?, file("bg.jpg", MediaKind::Image)?);
        // By name ignoring case; stored relative to the media folder, read back absolute.
        assert_eq!(db.media()?, vec![bg.clone(), deck.clone(), song.clone()]);
        let stored: String = db.conn.query_row("SELECT file FROM media WHERE id = ?1", [song.id], |r| r.get(0))?;
        assert_eq!(stored, "song.mp3");
        // Renamed in the bin, trimmed; an empty name is refused.
        db.rename_media(song.id, "  Opening song ")?;
        assert_eq!(db.media()?.iter().find(|m| m.id == song.id).map(|m| m.name.as_str()), Some("Opening song"));
        assert!(db.rename_media(song.id, " ").is_err());
        db.rename_media(song.id, "song.mp3")?;
        // A kind this version doesn't know is left out.
        db.conn.execute("INSERT INTO media (name, file, kind) VALUES ('Poll', 'p.x', 'poll')", [])?;
        assert_eq!(db.media()?.len(), 3);

        // Used by a service or a theme: kept, and the users named.
        let service = db.create_service("Sunday")?;
        let show = Item::Media { ids: vec![deck.id, song.id], name: "Deck".into(), fill: false, advance: Some(10), repeat: false };
        db.save_service_items(service, &[ServiceItem::new(show)])?;
        db.save_theme(&Theme { name: "Photo".into(), background: Background::Image(bg.path.clone()), ..Theme::default() })?;
        assert_eq!(db.delete_media(song.id)?, ["service \"Sunday\""]);
        assert_eq!(db.delete_media(bg.id)?, ["theme \"Photo\""]);
        assert!(song.path.exists() && bg.path.exists());
        // Out of the service: the record and the file go.
        db.save_service_items(service, &[])?;
        assert_eq!(db.delete_media(song.id)?, Vec::<String>::new());
        assert!(!song.path.exists());
        assert_eq!(db.media()?, vec![bg, deck]);
        Ok(())
    }

    #[test]
    fn media_items_store_only_the_options_they_change() {
        let plain = Item::Media { ids: vec![3, 1], name: "Welcome".into(), fill: false, advance: None, repeat: false };
        let json = serde_json::to_value(ServiceItem::new(plain.clone())).unwrap();
        assert_eq!(json, serde_json::json!({"kind": "media", "ids": [3, 1], "name": "Welcome"}));
        assert_eq!(serde_json::from_value::<ServiceItem>(json).unwrap().item, plain);
        let options = Item::Media { ids: vec![3], name: "".into(), fill: true, advance: Some(8), repeat: true };
        let json = serde_json::to_string(&ServiceItem::new(options.clone())).unwrap();
        assert_eq!(serde_json::from_str::<ServiceItem>(&json).unwrap().item, options);
    }

    #[test]
    fn named_arrangements_are_saved_with_the_song() -> Result<()> {
        let db = Db::open_in_memory()?;
        let named = |list: &[(&str, &str)]| list.iter().map(|(n, a)| (n.to_string(), a.to_string())).collect();
        let mut s = Song { arrangements: named(&[("Short", "V1 C"), ("Christmas", "V1 C V2 C C")]), ..song("Joy", "x") };
        s.id = db.save_song(&s)?;
        assert_eq!(db.song(s.id)?, Some(s.clone()));
        assert_eq!(db.search_songs("joy")?, vec![s.clone()]);
        // Renamed, reordered and one deleted: the list is replaced as given, trimmed.
        s.arrangements = named(&[(" Acoustic ", "C"), ("Short", "V1")]);
        db.save_song(&s)?;
        assert_eq!(db.song(s.id)?.unwrap().arrangements, named(&[("Acoustic", "C"), ("Short", "V1")]));
        assert_eq!(db.song(s.id)?.unwrap().named_arrangement("SHORT"), Some("V1"));

        // Names are unique ignoring case, and a refused save changes nothing, the song row included.
        let clash = named(&[("Short", "V1"), ("short", "C")]);
        let clash = Song { title: "Renamed".into(), arrangements: clash, ..s.clone() };
        assert!(db.save_song(&clash).is_err());
        assert!(db.save_song(&Song { arrangements: named(&[(" ", "C")]), ..s.clone() }).is_err());
        let kept = db.song(s.id)?.unwrap();
        assert_eq!((kept.title.as_str(), kept.arrangements.len()), ("Joy", 2));
        // The table backs it up too.
        let insert = "INSERT INTO song_arrangements (song_id, name, arrangement) VALUES (?1, 'ACOUSTIC', '')";
        assert!(db.conn.execute(insert, [s.id]).is_err());

        // Saved inside an import's transaction too.
        let imported = Song { arrangements: named(&[("Short", "C")]), ..song("Other", "y") };
        assert_eq!(db.add_songs(std::slice::from_ref(&imported))?, 1);
        assert_eq!(db.search_songs("other")?[0].arrangements, imported.arrangements);

        // Deleting a song deletes its arrangements.
        db.delete_song(s.id)?;
        let left: i64 = db.conn.query_row("SELECT COUNT(*) FROM song_arrangements", [], |r| r.get(0))?;
        assert_eq!(left, 1);
        Ok(())
    }

    #[test]
    fn song_item_choices_round_trip() -> Result<()> {
        let db = Db::open_in_memory()?;
        let s = db.create_service("Sunday")?;
        let chosen = Item::Song {
            song_id: 1,
            title: "Joy".into(),
            arrangement: Some("Short".into()),
            theme_id: Some(2),
            max_lines: Some(0),
            hide_translation: true,
        };
        let items = [ServiceItem::new(chosen.clone()), ServiceItem::new(Item::song(1, "Joy".into()))];
        db.save_service_items(s, &items)?;
        let data: Vec<String> = db
            .conn
            .prepare("SELECT data FROM service_items ORDER BY position")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        assert!(data[0].contains(r#""arrangement":"Short""#) && data[0].contains(r#""max_lines":0"#), "{}", data[0]);
        assert!(data[0].contains(r#""hide_translation":true"#), "{}", data[0]);
        // No choices, no fields: the JSON stays as older versions wrote it.
        assert_eq!(data[1], r#"{"kind":"song","song_id":1,"title":"Joy"}"#);
        let copy = db.duplicate_service(s, "Copy")?;
        for service in [s, copy] {
            let loaded: Vec<Item> = db.service_items(service)?.into_iter().map(|it| it.item).collect();
            assert_eq!(loaded, [chosen.clone(), Item::song(1, "Joy".into())]);
        }
        Ok(())
    }

    #[test]
    fn repointing_a_song_item_changes_only_its_song_id() {
        let row = r#"{"kind":"song", "song_id" : 7,"title":"\"song_id\":7","note":"x","future":{"song_id":7}}"#;
        let moved = repoint_song_item(row, &[7], 12).unwrap();
        assert_eq!(moved, row.replacen(" 7,", " 12,", 1));
        assert_eq!(repoint_song_item(row, &[8], 12), None);
        assert_eq!(repoint_song_item(r#"{"kind":"custom","song_id":7}"#, &[7], 12), None);
        assert_eq!(repoint_song_item("not json", &[7], 12), None);
    }

    #[test]
    fn merging_songs_moves_items_usage_and_arrangements() -> Result<()> {
        let db = Db::open_in_memory()?;
        let keep = db.save_song(&Song {
            author: "Kept Author".into(),
            arrangements: vec![("Short".into(), "V1 C".into())],
            ..song("Amazing Grace", "how sweet")
        })?;
        let gone = db.save_song(&Song {
            author: "Other".into(),
            ccli: "22025".into(),
            tempo: 72,
            arrangements: vec![("short".into(), "C".into()), ("Long".into(), "V1 C V2 C".into())],
            translation: "Sublime gracia".into(),
            ..song("Amazing Grace (Live)", "how sweet unique")
        })?;
        let other = db.save_song(&song("Other", ""))?;
        let service = db.create_service("Sunday")?;
        let (arrangement, theme_id) = (Some("Long".into()), Some(3));
        let item = Item::Song { song_id: gone, title: "AG".into(), arrangement, theme_id, max_lines: None, hide_translation: false };
        let noted = ServiceItem { note: "slow".into(), ..ServiceItem::new(item) };
        db.save_service_items(service, &[noted, ServiceItem::new(Item::song(other, "Other".into()))])?;
        let usage =
            "INSERT INTO song_usage (song_id, day, title, author, copyright, ccli) VALUES (?1, ?2, '', '', '', '')";
        for (id, day) in [(keep, "2026-01-04"), (gone, "2026-01-04"), (gone, "2026-01-11")] {
            db.conn.execute(usage, params![id, day])?;
        }
        let rows = |db: &Db| -> Result<Vec<String>> {
            let mut stmt = db.conn.prepare("SELECT data FROM service_items ORDER BY position")?;
            Ok(stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
        };
        let before = rows(&db)?;

        // The dry run reports and changes nothing.
        let preview = db.merge_songs(keep, &[gone], false)?;
        assert_eq!(rows(&db)?, before);
        assert!(db.song(gone)?.is_some());
        let report = db.merge_songs(keep, &[gone], true)?;
        assert_eq!(report, preview);
        assert_eq!(report.items, 1);
        assert_eq!(report.usage, 1);
        assert_eq!(report.arrangements, ["Long"]);
        assert_eq!(report.filled, ["CCLI number", "translation", "tempo"]);
        assert_eq!(report.removed, ["Amazing Grace (Live)"]);

        let after = rows(&db)?;
        assert_eq!(after[0], before[0].replace(&format!(r#""song_id":{gone}"#), &format!(r#""song_id":{keep}"#)));
        assert_eq!(after[1], before[1]);
        assert!(db.song(gone)?.is_none());
        let kept = db.song(keep)?.unwrap();
        assert_eq!((kept.author.as_str(), kept.ccli.as_str(), kept.tempo), ("Kept Author", "22025", 72));
        assert_eq!(kept.translation, "Sublime gracia");
        assert_eq!(kept.arrangements, [("Short".into(), "V1 C".into()), ("Long".into(), "V1 C V2 C".into())]);
        assert_eq!(db.song_use_counts()?, std::collections::HashMap::from([(keep, 2)]));
        let sunday = || vec!["Sunday".to_string()];
        assert_eq!(db.song_services()?, std::collections::HashMap::from([(keep, sunday()), (other, sunday())]));
        // Search follows: the removed song's own words are gone from the index.
        assert!(db.search_songs("unique")?.is_empty());
        assert!(db.merge_songs(keep, &[gone], true).is_err());
        Ok(())
    }

    #[test]
    fn song_items_present_the_song_with_their_choices() {
        let song = Song {
            arrangement: "V1 C V2 C".into(),
            theme_id: Some(1),
            max_lines: Some(4),
            arrangements: vec![("Short".into(), "V1 C".into())],
            ..Song::default()
        };
        let item = |arrangement: Option<&str>, theme_id, max_lines| Item::Song {
            song_id: 1,
            title: String::new(),
            arrangement: arrangement.map(str::to_string),
            theme_id,
            max_lines,
            hide_translation: false,
        };
        // No choices: the song as it is.
        assert_eq!(item(None, None, None).present(song.clone()), song);
        assert_eq!(Item::Header { title: "x".into() }.present(song.clone()), song);
        let shown = item(Some("short"), Some(3), Some(0)).present(song.clone());
        assert_eq!((shown.arrangement.as_str(), shown.theme_id, shown.max_lines), ("V1 C", Some(3), Some(0)));
        assert_eq!(shown.arrangements, song.arrangements);
        // A name the song no longer has plays the default order.
        assert_eq!(item(Some("Christmas"), None, None).present(song.clone()).arrangement, "V1 C V2 C");
        // The translation shows unless the item hides it.
        let song = Song { translation: "uno".into(), ..song };
        assert_eq!(item(None, None, None).present(song.clone()).translation, "uno");
        let mut hidden = item(None, None, None);
        if let Item::Song { hide_translation, .. } = &mut hidden {
            *hide_translation = true;
        }
        assert_eq!(hidden.present(song.clone()), Song { translation: String::new(), ..song });
    }

    #[test]
    fn passage_second_translation_json() {
        let older = r#"{"kind":"passage","bible_id":1,"book":43,"chapter":3,"verse_start":16,"verse_end":null,"label":"John 3:16"}"#;
        let item: Item = serde_json::from_str(older).unwrap();
        assert!(matches!(item, Item::Passage { second_bible_id: None, .. }));
        // Without a second translation the JSON is byte for byte what older versions wrote.
        assert_eq!(serde_json::to_string(&item).unwrap(), older);
        let Item::Passage { bible_id, book, chapter, verse_start, verse_end, label, .. } = item else { panic!() };
        let both = Item::Passage { bible_id, book, chapter, verse_start, verse_end, label, second_bible_id: Some(4) };
        let json = serde_json::to_string(&both).unwrap();
        assert!(json.ends_with(r#""label":"John 3:16","second_bible_id":4}"#), "{json}");
        assert_eq!(serde_json::from_str::<Item>(&json).unwrap(), both);
    }

    #[test]
    fn verse_search() -> Result<()> {
        let db = Db::open_in_memory()?;
        let mut b = bible("KJV", 2, 3, "x");
        b.verses.push(Verse { book: 1, chapter: 2, verse: 4, text: "For God so LOVED the world".into() });
        b.verses.push(Verse { book: 1, chapter: 1, verse: 4, text: "the world was loved by God".into() });
        b.verses.push(Verse { book: 1, chapter: 1, verse: 5, text: "100% of the_world".into() });
        let id = db.import_bible(&b)?;
        let refs = |q: &str, limit| -> Result<Vec<(u32, u32, u32)>> {
            Ok(db.search_verses(id, q, limit)?.iter().map(|v| (v.book, v.chapter, v.verse)).collect())
        };
        assert_eq!(refs("  god   Loved ", 10)?, [(1, 1, 4), (1, 2, 4)]);
        // The exact phrase ranks ahead of Bible order.
        assert_eq!(refs("loved  the", 10)?, [(1, 2, 4), (1, 1, 4)]);
        assert_eq!(refs("world god", 1)?, [(1, 1, 4)]);
        assert_eq!(refs("world", 10)?, [(1, 1, 4), (1, 1, 5), (1, 2, 4)]);
        assert_eq!(refs("god sheep", 10)?, []);
        // Every word is a prefix; punctuation is a word break, never FTS syntax.
        assert_eq!(refs("wor LOV", 10)?, [(1, 1, 4), (1, 2, 4)]);
        assert_eq!(refs("100%", 10)?, [(1, 1, 5)]);
        assert_eq!(refs("the_world", 10)?, [(1, 1, 4), (1, 1, 5), (1, 2, 4)]);
        assert!(refs("%", 10)?.is_empty());
        for q in ["\"god", "god*", "-god", "(god", "god)", "god:", "«god»", "^god", "{god}"] {
            assert_eq!(refs(q, 10)?, [(1, 1, 4), (1, 2, 4)], "{q}");
        }
        // FTS operators are words to find like any other.
        assert!(refs("god NOT", 10)?.is_empty());
        // Ordered by book, chapter, verse even though imported in reverse.
        assert_eq!(refs("x", 3)?, [(1, 1, 1), (1, 1, 2), (1, 1, 3)]);
        assert_eq!(refs("x", 100)?.len(), 12);
        assert!(refs("", 10)?.is_empty());
        assert!(refs(" \t ", 10)?.is_empty());
        assert!(db.search_verses(id + 1, "god", 10)?.is_empty());
        Ok(())
    }

    #[test]
    fn fts_song_search() -> Result<()> {
        let db = Db::open_in_memory()?;
        let mut grace = Song {
            title: "Amazing Grace".into(),
            alt_title: "Sublime Gracia".into(),
            author: "John Newton".into(),
            lyrics: "How sweet the sound".into(),
            tags: "Hymn, Grace".into(),
            songbook: "Hymns".into(),
            songbook_number: "48".into(),
            ..Default::default()
        };
        grace.id = db.save_song(&grace)?;
        db.save_song(&song("Señor, ten piedad", "Kyrie \"eleison\" - Christe"))?;
        db.save_song(&song("Gracefully Broken", "it's all yours"))?;
        let find = |q: &str| -> Result<Vec<String>> { Ok(titles(db.search_songs(q)?)) };

        // Prefixes, any field, every word required.
        assert_eq!(find("amaz")?, ["Amazing Grace"]);
        assert_eq!(find("GRAC")?, ["Gracefully Broken", "Amazing Grace"]);
        assert_eq!(find("sublime")?, ["Amazing Grace"]);
        assert_eq!(find("newt sweet")?, ["Amazing Grace"]);
        assert_eq!(find("48")?, ["Amazing Grace"]);
        assert_eq!(find("hymn")?, ["Amazing Grace"]);
        assert!(find("amazing broken")?.is_empty());
        // Case and accents are ignored; quotes, operators and stars are plain text.
        assert_eq!(find("senor")?, ["Señor, ten piedad"]);
        assert_eq!(find("SEÑOR")?, ["Señor, ten piedad"]);
        for q in ["\"eleison\"", "eleison*", "-christe", "(kyrie", "kyrie)", "christe:", "«kyrie»", "{kyrie}"] {
            assert_eq!(find(q)?, ["Señor, ten piedad"], "{q}");
        }
        // FTS operators are words to find like any other.
        assert!(find("kyrie AND")?.is_empty() && find("NOT")?.is_empty());
        assert_eq!(find("it's")?, ["Gracefully Broken"]);
        for q in ["\"", "*", "-", "\"\"", "()", "%"] {
            assert!(find(q)?.is_empty(), "{q}");
        }

        // Writes keep the index in step: a rename, a tag change and a delete.
        grace.title = "Chains Gone".into();
        grace.tags = "Freedom".into();
        db.save_song(&grace)?;
        assert!(find("amazing")?.is_empty() && find("hymn")?.is_empty());
        assert_eq!(find("chains freedom")?, ["Chains Gone"]);
        db.delete_song(grace.id)?;
        assert!(find("chains")?.is_empty());
        // A theme change doesn't touch the indexed text.
        db.conn.execute("UPDATE songs SET theme_id = 2", [])?;
        assert_eq!(find("gracef")?, ["Gracefully Broken"]);
        db.conn.execute("INSERT INTO songs_fts (songs_fts) VALUES ('integrity-check')", [])?;
        Ok(())
    }

    #[test]
    fn fts_ranking_bands() -> Result<()> {
        let db = Db::open_in_memory()?;
        for (title, alt_title, author, tags, lyrics) in [
            ("Zion", "", "", "", "holy holy holy"),
            ("Above", "", "", "", "holy is the lord"),
            ("Mighty", "", "", "Holy week", ""),
            ("Cornerstone", "Holy ground", "", "", ""),
            ("We fall down", "", "Holyfield", "", ""),
            ("Is He holy", "", "", "", ""),
            ("Holy Spirit", "", "", "", ""),
            ("holy, holy, holy", "", "", "", ""),
        ] {
            let s = Song {
                title: title.into(),
                alt_title: alt_title.into(),
                author: author.into(),
                tags: tags.into(),
                lyrics: lyrics.into(),
                ..Default::default()
            };
            db.save_song(&s)?;
        }
        // Title starts with it, title has it, other fields, lyrics only; then by title.
        assert_eq!(
            titles(db.search_songs("holy")?),
            ["Holy Spirit", "holy, holy, holy", "Is He holy", "Cornerstone", "Mighty", "We fall down", "Above", "Zion"]
        );
        // Several words: every one must be in the title for the title bands.
        assert_eq!(titles(db.search_songs("holy spir")?), ["Holy Spirit"]);
        assert_eq!(titles(db.search_songs("lord holy")?), ["Above"]);
        Ok(())
    }

    #[test]
    fn song_records_tags_and_last_shown() -> Result<()> {
        let db = Db::open_in_memory()?;
        let mut s = Song {
            title: "Oceans".into(),
            key: "D".into(),
            tempo: 66,
            tags: " Faith, ,  worship ".into(),
            songbook: "Hillsong".into(),
            songbook_number: "12b".into(),
            alt_title: "Where feet may fail".into(),
            notes: "Long build\nKeys only on V1".into(),
            max_lines: Some(2),
            ..Default::default()
        };
        s.id = db.save_song(&s)?;
        assert_eq!(db.song(s.id)?, Some(s.clone()));
        assert_eq!(s.tag_list().collect::<Vec<_>>(), ["Faith", "worship"]);
        s.max_lines = Some(0);
        s.tempo = 0;
        db.save_song(&s)?;
        assert_eq!(db.search_songs("oceans")?, vec![s.clone()]);
        s.max_lines = None;
        db.save_song(&s)?;
        assert_eq!(db.song(s.id)?.and_then(|s| s.max_lines), None);

        db.save_song(&Song { title: "B".into(), tags: "WORSHIP, Advent".into(), ..Default::default() })?;
        assert_eq!(db.song_tags()?, ["Advent", "Faith", "worship"]);

        assert!(db.last_shown()?.is_empty());
        db.record_song_use(&s)?;
        let today: i64 = db.conn.query_row("SELECT unixepoch(date('now', 'localtime'))", [], |r| r.get(0))?;
        assert_eq!(db.last_shown()?.get(&s.id), Some(&today));
        assert_eq!(today % 86_400, 0);
        Ok(())
    }

    #[test]
    fn migrates_v5_to_v6_and_indexes() -> Result<()> {
        let path = std::env::temp_dir().join(format!("worship-badi-v5-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let conn = Connection::open(&path)?;
            conn.execute_batch(SCHEMA_V1)?;
            conn.execute_batch(MIGRATE_V2)?;
            conn.execute_batch(&format!("BEGIN; {MIGRATE_V3} COMMIT;"))?;
            conn.execute_batch(MIGRATE_V4)?;
            conn.execute_batch(MIGRATE_V5)?;
            conn.execute(
                "INSERT INTO songs (title, author, lyrics, ccli, theme_id) VALUES ('Old', 'Me', 'la la land', '42', 3)",
                [],
            )?;
            conn.execute("INSERT INTO bibles (id, name) VALUES (1, 'KJV')", [])?;
            conn.execute("INSERT INTO books (bible_id, number, name) VALUES (1, 43, 'John')", [])?;
            conn.execute(
                "INSERT INTO verses (bible_id, book, chapter, verse, text) VALUES
                 (1, 43, 3, 16, 'For God so loved the world'), (1, 43, 10, 2, 'the world loved God')",
                [],
            )?;
            conn.execute("INSERT INTO settings (key, value) VALUES ('k', 'v')", [])?;
        }
        let db = Db::open(&path)?;
        assert_eq!(db.schema_version()?, 12);
        let old = db.search_songs("land")?.remove(0);
        let expected = Song {
            id: old.id,
            title: "Old".into(),
            author: "Me".into(),
            lyrics: "la la land".into(),
            ccli: "42".into(),
            theme_id: Some(3),
            ..Default::default()
        };
        assert_eq!(old, expected);
        assert_eq!(db.setting("k")?.as_deref(), Some("v"));
        let refs = |q: &str| -> Result<Vec<(u32, u32)>> {
            Ok(db.search_verses(1, q, 10)?.iter().map(|v| (v.chapter, v.verse)).collect())
        };
        // Phrase first, then Bible order (chapter 3 before 10, compared as numbers).
        assert_eq!(refs("loved god")?, [(10, 2), (3, 16)]);
        assert_eq!(refs("world")?, [(3, 16), (10, 2)]);
        // The index follows writes after the upgrade.
        db.save_song(&Song { title: "Old".into(), notes: "x".into(), ..old.clone() })?;
        assert_eq!(db.search_songs("land")?.len(), 1);
        db.delete_song(old.id)?;
        assert!(db.search_songs("land")?.is_empty());
        db.delete_bible(1)?;
        let n: i64 = db.conn.query_row("SELECT COUNT(*) FROM verses_fts", [], |r| r.get(0))?;
        assert_eq!(n, 0);
        drop(db);
        // Reopening an up-to-date library is a no-op.
        assert_eq!(Db::open(&path)?.schema_version()?, 12);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
        }
        Ok(())
    }

    #[test]
    fn settings_upsert() -> Result<()> {
        let db = Db::open_in_memory()?;
        assert_eq!(db.setting("theme")?, None);
        db.set_setting("theme", "dark")?;
        db.set_setting("theme", "light")?;
        assert_eq!(db.setting("theme")?.as_deref(), Some("light"));
        Ok(())
    }

    #[test]
    fn open_file_creates_dirs_and_persists() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("worship-badi-db-test-{}", std::process::id()));
        let path = dir.join("nested/library.db");
        {
            let db = Db::open(&path)?;
            db.set_setting("k", "v")?;
        }
        let db = Db::open(&path)?;
        assert_eq!(db.setting("k")?.as_deref(), Some("v"));
        let mode: String = db.conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
        assert_eq!(mode, "wal");
        drop(db);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
    #[test]
    fn migrates_v2_to_v3_and_seeds_themes() -> Result<()> {
        let path = std::env::temp_dir().join(format!("worship-badi-v2-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let conn = Connection::open(&path)?;
            conn.execute_batch(SCHEMA_V1)?;
            conn.execute_batch(MIGRATE_V2)?;
            conn.execute("INSERT INTO songs (title, lyrics, ccli) VALUES ('Old', 'la la', '42')", [])?;
        }
        let db = Db::open(&path)?;
        let version: i32 = db.conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        assert_eq!(version, 12);
        let old = db.search_songs("")?.remove(0);
        assert_eq!((old.title.as_str(), old.ccli.as_str(), old.theme_id), ("Old", "42", None));
        let themes = db.themes()?;
        let names: Vec<&str> = themes.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Default", "Lower third", "Light"]);
        assert_eq!(themes[0], Theme { id: themes[0].id, ..Theme::default() });
        assert_eq!(themes[1].position, VAlign::Bottom);
        assert_eq!(themes[2].background, Background::Color(0xffffff));
        let default = themes[0].id.to_string();
        assert_eq!(db.setting("song_theme")?, Some(default.clone()));
        assert_eq!(db.setting("bible_theme")?, Some(default));
        drop(db);
        // Reopening doesn't seed again.
        assert_eq!(Db::open(&path)?.themes()?.len(), 3);
        assert_eq!(Db::open(&path)?.media, path.parent().unwrap().join("media"));
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
        }
        Ok(())
    }

    #[test]
    fn theme_json_round_trip() -> Result<()> {
        let db = Db::open_in_memory()?;
        let theme = Theme {
            name: "Custom".into(),
            font_family: "Georgia".into(),
            italic: true,
            align: HAlign::Left,
            position: VAlign::Bottom,
            outline: Some(Outline { color: 0x112233, width: 6.0 }),
            shadow: None,
            background: Background::Image("/tmp/x.jpg".into()),
            dim: 0.4,
            transition_ms: 0,
            transition_style: TransitionStyle::Rise,
            ..Theme::default()
        };
        let id = db.save_theme(&theme)?;
        assert_eq!(db.theme(id)?, Some(Theme { id, ..theme.clone() }));
        // id and name are columns, not JSON.
        let json = serde_json::to_string(&theme)?;
        assert!(!json.contains("Custom") && !json.contains("\"id\""));

        let raw = |data: &str| -> Result<Theme> {
            db.conn.execute("UPDATE themes SET data = ?1 WHERE id = ?2", params![data, id])?;
            Ok(db.theme(id)?.unwrap())
        };
        // Missing fields take their defaults, unknown ones are ignored.
        let t = raw(r#"{"italic": true, "sparkle": 3, "outline": {"width": 2.0}}"#)?;
        assert_eq!(t, Theme { id, name: "Custom".into(), italic: true, outline: Some(Outline { width: 2.0, ..Outline::default() }), ..Theme::default() });
        // Themes saved before transitions existed fade for 400 ms; before styles, they crossfade.
        assert_eq!((t.transition_ms, t.transition_style), (400, TransitionStyle::Fade));
        // Broken or unknown data loads as the default look, keeping id and name.
        for bad in ["not json", r#"{"background": {"Hologram": 1}}"#, r#"{"bold": "yes"}"#, ""] {
            assert_eq!(raw(bad)?, Theme { id, name: "Custom".into(), ..Theme::default() }, "{bad}");
        }
        assert_eq!(db.theme(id + 100)?, None);
        Ok(())
    }

    #[test]
    fn theme_save_update_delete() -> Result<()> {
        let db = Db::open_in_memory()?;
        let seeded: Vec<i64> = db.themes()?.iter().map(|t| t.id).collect();
        assert_eq!(seeded.len(), 3);

        let mut t = Theme { name: "  Youth ".into(), ..Theme::default() };
        t.id = db.save_theme(&t)?;
        assert_eq!(db.theme(t.id)?.unwrap().name, "Youth");
        t.name = "Youth night".into();
        t.uppercase = true;
        assert_eq!(db.save_theme(&t)?, t.id);
        assert_eq!(db.theme(t.id)?, Some(t.clone()));
        assert_eq!(db.themes()?.last(), Some(&t));
        assert!(db.save_theme(&Theme { name: " ".into(), ..Theme::default() }).is_err());
        assert!(db.save_theme(&Theme { id: 999, ..t.clone() }).is_err());

        // Deleting moves songs and default settings off the theme.
        let song = Song { title: "S".into(), theme_id: Some(t.id), ..Default::default() };
        let other = Song { title: "O".into(), theme_id: Some(seeded[1]), ..Default::default() };
        db.save_song(&song)?;
        db.save_song(&other)?;
        db.set_setting("bible_theme", &t.id.to_string())?;
        db.delete_theme(t.id)?;
        assert_eq!(db.theme(t.id)?, None);
        let ids: Vec<Option<i64>> = db.search_songs("")?.iter().map(|s| s.theme_id).collect();
        assert_eq!(ids, [Some(seeded[1]), None]);
        assert_eq!(db.setting("bible_theme")?, Some(seeded[0].to_string()));
        assert_eq!(db.setting("song_theme")?, Some(seeded[0].to_string()));

        // The default theme can go; the settings move to the next one. The last one stays.
        db.delete_theme(seeded[0])?;
        assert_eq!(db.setting("song_theme")?, Some(seeded[1].to_string()));
        db.delete_theme(seeded[1])?;
        assert!(db.delete_theme(seeded[2]).is_err());
        assert_eq!(db.themes()?.len(), 1);
        assert_eq!(db.setting("bible_theme")?, Some(seeded[2].to_string()));
        Ok(())
    }

    #[test]
    fn song_theme_round_trip() -> Result<()> {
        let db = Db::open_in_memory()?;
        let mut s = Song { title: "Oceans".into(), theme_id: Some(2), ..Default::default() };
        s.id = db.save_song(&s)?;
        assert_eq!(db.search_songs("")?, vec![s.clone()]);
        s.theme_id = None;
        db.save_song(&s)?;
        assert_eq!(db.search_songs("")?, vec![s]);
        Ok(())
    }

    #[test]
    fn import_media_copies_with_unique_names() -> Result<()> {
        let db = Db::open_in_memory()?;
        let src_dir = std::env::temp_dir().join(format!("worship-badi-src-{}", std::process::id()));
        std::fs::create_dir_all(&src_dir)?;
        let src = src_dir.join("sunrise.JPG");
        std::fs::write(&src, b"pixels")?;

        let a = import_media(&db.media_dir(), &src)?;
        let b = import_media(&db.media_dir(), &src)?;
        assert_ne!(a, b);
        for p in [&a, &b] {
            assert_eq!(p.parent(), Some(db.media_dir().as_path()));
            assert_eq!(p.extension().and_then(|e| e.to_str()), Some("JPG"));
            assert_eq!(std::fs::read(p)?, b"pixels");
        }
        assert_eq!(a.file_name().unwrap(), "sunrise.JPG");
        assert_eq!(b.file_name().unwrap(), "sunrise-2.JPG");
        assert!(import_media(&db.media_dir(), &src_dir.join("missing.png")).is_err());

        std::fs::remove_dir_all(db.media_dir())?;
        std::fs::remove_dir_all(src_dir)?;
        Ok(())
    }

    #[test]
    fn theme_media_paths_are_portable() -> Result<()> {
        let db = Db::open_in_memory()?;
        let media = db.media_dir();
        std::fs::write(media.join("sunrise.jpg"), b"pixels")?;
        let stored = |id: i64| -> Result<String> {
            Ok(db.conn.query_row("SELECT data FROM themes WHERE id = ?1", [id], |r| r.get(0))?)
        };
        let bg = |p: PathBuf| Theme { name: "Bg".into(), background: Background::Image(p), ..Theme::default() };

        // Saved by file name, loaded as the file in this library's media folder.
        let id = db.save_theme(&bg(media.join("sunrise.jpg")))?;
        assert!(stored(id)?.contains(r#""Image":"sunrise.jpg""#), "{}", stored(id)?);
        assert_eq!(db.theme(id)?.unwrap().background, Background::Image(media.join("sunrise.jpg")));
        assert!(db.themes()?.iter().any(|t| t.background == Background::Image(media.join("sunrise.jpg"))));

        // An absolute path from an older library somewhere else relinks to the file of that name here.
        let old = r#"{"background":{"Image":"/Users/someone/Library/worship-badi/media/sunrise.jpg"}}"#;
        db.conn.execute("UPDATE themes SET data = ?1 WHERE id = ?2", params![old, id])?;
        assert_eq!(db.theme(id)?.unwrap().background, Background::Image(media.join("sunrise.jpg")));

        // So does one saved on Windows and read here (and the Mac path above, read on Windows).
        let windows = r#"{"background":{"Image":"C:\\Users\\someone\\AppData\\Local\\worship-badi\\media\\sunrise.jpg"}}"#;
        db.conn.execute("UPDATE themes SET data = ?1 WHERE id = ?2", params![windows, id])?;
        assert_eq!(db.theme(id)?.unwrap().background, Background::Image(media.join("sunrise.jpg")));

        // A file that is nowhere stays missing: absolute as stored, relative in the media folder.
        let gone = r#"{"background":{"Video":"/Users/someone/Library/worship-badi/media/loop.mov"}}"#;
        db.conn.execute("UPDATE themes SET data = ?1 WHERE id = ?2", params![gone, id])?;
        assert_eq!(db.theme(id)?.unwrap().background, Background::Video("/Users/someone/Library/worship-badi/media/loop.mov".into()));
        db.conn.execute("UPDATE themes SET data = ?1 WHERE id = ?2", params![r#"{"background":{"Video":"loop.mov"}}"#, id])?;
        assert_eq!(db.theme(id)?.unwrap().background, Background::Video(media.join("loop.mov")));

        // A file outside the media folder keeps its absolute path.
        db.save_theme(&Theme { id, ..bg("/elsewhere/x.png".into()) })?;
        assert_eq!(db.theme(id)?.unwrap().background, Background::Image("/elsewhere/x.png".into()));
        std::fs::remove_dir_all(media)?;
        Ok(())
    }
}
