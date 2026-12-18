//! SQLite library: songs, imported bibles, themes, services, settings.
use crate::bible::{Book, ParsedBible, Reference, Verse};
use crate::listener::{Bibles, MAX_RUN_VERSES, Place};
pub use crate::media::MediaKind;
pub use crate::video::Clip;
use crate::theme::{Background, Theme, VAlign};
use anyhow::{Context, Result, anyhow, bail};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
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
    /// The media bin's audio file that starts with the song. Left out when None: an older version reads a package
    /// with a field it doesn't know as made by a newer one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_id: Option<i64>,
}

impl Song {
    /// The song's tags, trimmed, without empty ones.
    pub fn tag_list(&self) -> impl Iterator<Item = &str> {
        tag_list(&self.tags)
    }

    /// The order of the named arrangement `name` (case ignored), if the song has one.
    pub fn named_arrangement(&self, name: &str) -> Option<&str> {
        let name = name.trim().to_lowercase();
        self.arrangements.iter().find(|(n, _)| n.trim().to_lowercase() == name).map(|(_, order)| order.as_str())
    }
}

/// The tags of a comma-separated list, trimmed, without empty ones.
fn tag_list(tags: &str) -> impl Iterator<Item = &str> {
    tags.split(',').map(str::trim).filter(|t| !t.is_empty())
}

/// What a song list shows of a song (`search_song_heads`): the whole song is read when one is loaded.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SongHead {
    pub id: i64,
    pub title: String,
    pub author: String,
    pub key: String,
    pub tags: String,
    /// The title, writers, tags and number do not hold every word searched for: the lyrics found it (or a close
    /// search, `find_songs`), so the list shows the line (`find::matching_line`).
    pub in_lyrics: bool,
}

impl SongHead {
    /// The song's tags, as `Song::tag_list`.
    pub fn tag_list(&self) -> impl Iterator<Item = &str> {
        tag_list(&self.tags)
    }
}

/// A song in `deleted_songs`, as Settings lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct DeletedSong {
    /// Its row there, for `Db::restore_song`.
    pub id: i64,
    /// The id it had, and gets back when restored.
    pub song_id: i64,
    pub title: String,
    pub author: String,
    /// The local day it was deleted or replaced, as unix seconds at UTC midnight (as `Db::last_shown`).
    pub day: i64,
    /// The song as it was before it changed, not as it was deleted: it is still here, or was deleted later.
    pub older: bool,
}

/// A song of an import that is here with other words (`Db::sort_songs`).
#[derive(Clone, Debug, PartialEq)]
pub struct OtherWords {
    /// The song here and its title.
    pub id: i64,
    pub title: String,
    pub song: Song,
    /// The song here has chords, the import's has none.
    pub loses_chords: bool,
    /// The import's song has other sections, and the song here an order that stays, its own or a named one: that may leave
    /// some out, or everything.
    pub check_order: bool,
    /// The translation here stays, under words with other sections or lines.
    pub check_translation: bool,
}

/// What the operator wants done with an import's `OtherWords`, one answer for all of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Words {
    New,
    Mine,
    Both,
}

/// One entry of a service order, stored as JSON in `service_items.data`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Item {
    /// `title` is the song's title when it was added, shown if the song is deleted. The rest are
    /// choices for this service only (None = the song's own): one of the song's named arrangements
    /// by name (a name it no longer has plays the default order), a theme and lines per slide.
    /// Rows saved before they existed have none. `hide_translation` leaves the song's translation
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
    /// verse (added later: None is not written, so older rows and passages without one match). `more`
    /// are the parts after the first of "3:16, 18" or "3:36–4:2" (`Reference::more`; added later too, not
    /// written when empty): read them all with `Item::reference`.
    Passage {
        bible_id: i64,
        book: u32,
        chapter: u32,
        verse_start: Option<u32>,
        verse_end: Option<u32>,
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        second_bible_id: Option<i64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        more: Vec<(u32, u32, u32)>,
    },
    /// Free text, a blank line starts a slide. `theme_id` None = the default song theme. `advance` moves on every so
    /// many seconds, looping.
    Custom {
        title: String,
        text: String,
        theme_id: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        advance: Option<u32>,
    },
    /// `label` is the caption over the time left: for `minutes`, or until `until` (minutes after
    /// local midnight) when set. `theme_id` None = the default song theme.
    Countdown {
        label: String,
        minutes: u32,
        // Rows saved before it existed have no `until`.
        #[serde(default)]
        until: Option<u32>,
        theme_id: Option<i64>,
    },
    /// A divider in the service list ("Worship", "Word"). Never loaded: stepping, numbering and
    /// what comes next pass over it (`is_presentable`).
    Header { title: String },
    /// Files of the media bin (`media` table) by id, in order: an image is one slide, a PDF one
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

    /// The verses a passage shows; None for any other item.
    pub fn reference(&self) -> Option<Reference> {
        let Item::Passage { book, chapter, verse_start, verse_end, more, .. } = self else { return None };
        let (book, chapter, verse_start, verse_end) = (*book, *chapter, *verse_start, *verse_end);
        let r = Reference { book, chapter, verse_start, verse_end, more: more.clone() };
        // A package says anything: parts no one can type are left out.
        Some(if r.is_sound() { r } else { Reference { more: vec![], ..r } })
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

/// A file of the media bin (`media` table), copied into `media/` like theme backgrounds.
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
    /// How a video or audio file plays.
    pub clip: Clip,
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
    /// For the operator only, never shown on the output. Rows saved before it existed have none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Planned length in minutes for the run-down (None = not planned). Headers have none: a
    /// section takes as long as its items. Not written when None.
    /// Not `minutes`: the item's fields sit beside it, and a countdown has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planned_minutes: Option<u32>,
    /// For the band: the stage display shows it, to anybody who opens it. Never `note`, which is the operator's alone.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub band_note: String,
    /// The stage layout while this item is on screen, as the `stage_layout` setting has it (None = the setting's). One a
    /// newer version knows is kept, and ignored here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage_layout: Option<String>,
}

impl ServiceItem {
    /// A new item (id 0) without notes, a length or a stage layout.
    pub fn new(item: Item) -> Self {
        ServiceItem { id: 0, item, note: String::new(), planned_minutes: None, band_note: String::new(), stage_layout: None }
    }
}

pub struct Db {
    conn: rusqlite::Connection,
    /// Where imported backgrounds are copied (see `media_dir`).
    media: PathBuf,
    /// Song writes since opening (`song_writes`).
    song_writes: std::cell::Cell<u64>,
}

/// The `user_version` this version leaves a library at: 1, plus one per migration. A library at a
/// higher one was saved by a newer version and is refused (`NewerLibrary`).
pub const SCHEMA_VERSION: i32 = 4;

/// The library's schema is newer than `SCHEMA_VERSION`: opening it is refused before anything is written.
#[derive(Debug)]
pub struct NewerLibrary(pub i32);

impl std::fmt::Display for NewerLibrary {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "the library's schema version {} is newer than this app's {SCHEMA_VERSION}", self.0)
    }
}

impl std::error::Error for NewerLibrary {}

/// The first release's whole schema, run in a transaction with the theme seeding (see `init`).
/// Never edited once shipped: a change is a migration after it, `MIGRATE_V2` first.
const SCHEMA_V1: &str = "
CREATE TABLE songs (
    id INTEGER PRIMARY KEY,
    title TEXT NOT NULL,
    alt_title TEXT NOT NULL DEFAULT '',
    author TEXT NOT NULL DEFAULT '',
    lyrics TEXT NOT NULL,
    translation TEXT NOT NULL DEFAULT '',
    arrangement TEXT NOT NULL DEFAULT '',
    copyright TEXT NOT NULL DEFAULT '',
    ccli TEXT NOT NULL DEFAULT '',
    theme_id INTEGER,
    key TEXT NOT NULL DEFAULT '',
    tempo INTEGER NOT NULL DEFAULT 0,
    tags TEXT NOT NULL DEFAULT '',
    songbook TEXT NOT NULL DEFAULT '',
    songbook_number TEXT NOT NULL DEFAULT '',
    notes TEXT NOT NULL DEFAULT '',
    max_lines INTEGER
);
-- Named section orders (Short, Christmas) beside songs.arrangement, in the same syntax. Names
-- are unique per song ignoring case; deleting a song deletes them.
CREATE TABLE song_arrangements (
    id INTEGER PRIMARY KEY,
    song_id INTEGER NOT NULL REFERENCES songs(id) ON DELETE CASCADE,
    name TEXT NOT NULL COLLATE NOCASE,
    arrangement TEXT NOT NULL,
    UNIQUE (song_id, name)
);
-- Songs shown on the output, for the CCLI report. A snapshot of the song, so deleting or
-- editing it later keeps the history.
CREATE TABLE song_usage (
    song_id INTEGER NOT NULL,
    day TEXT NOT NULL,
    title TEXT NOT NULL,
    author TEXT NOT NULL,
    copyright TEXT NOT NULL,
    ccli TEXT NOT NULL,
    PRIMARY KEY (song_id, day)
) WITHOUT ROWID;
CREATE TABLE bibles (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE
);
CREATE TABLE books (
    bible_id INTEGER NOT NULL REFERENCES bibles(id) ON DELETE CASCADE,
    number INTEGER NOT NULL,
    name TEXT NOT NULL,
    PRIMARY KEY (bible_id, number)
);
CREATE TABLE verses (
    bible_id INTEGER NOT NULL REFERENCES bibles(id) ON DELETE CASCADE,
    book INTEGER NOT NULL,
    chapter INTEGER NOT NULL,
    verse INTEGER NOT NULL,
    text TEXT NOT NULL,
    PRIMARY KEY (bible_id, book, chapter, verse)
) WITHOUT ROWID;
CREATE TABLE themes (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    data TEXT NOT NULL
);
-- Service orders (set lists): date is yyyy-mm-dd (NULL = undated), start is minutes after local
-- midnight (NULL = none), position orders a service's items.
CREATE TABLE services (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    date TEXT,
    start INTEGER
);
CREATE TABLE service_items (
    id INTEGER PRIMARY KEY,
    service_id INTEGER NOT NULL REFERENCES services(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    data TEXT NOT NULL
);
CREATE INDEX service_items_order ON service_items (service_id, position);
-- The media bin: images, videos, audio and PDFs copied into media/, file relative to it.
CREATE TABLE media (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    file TEXT NOT NULL,
    kind TEXT NOT NULL,
    duration_ms INTEGER NOT NULL DEFAULT 0,
    pages INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
-- Full-text indexes, each holding its own copy of the text. Nothing keeps them in step but the
-- code: index_song (lyrics go in without chords, which SQL can't strip) and import_bible /
-- delete_bible (verses has no rowid).
CREATE VIRTUAL TABLE songs_fts USING fts5(
    title, alt_title, author, tags, songbook_number, lyrics, tokenize = 'unicode61 remove_diacritics 2'
);
CREATE VIRTUAL TABLE verses_fts USING fts5(
    text, bible_id UNINDEXED, book UNINDEXED, chapter UNINDEXED, verse UNINDEXED,
    tokenize = 'unicode61 remove_diacritics 2'
);
PRAGMA user_version = 1;
";

/// Both search indexes rebuilt and the song list's index added, in one step (the versions between were never in a
/// release).
/// - The song index without its own copy of the text: search reads only its rowids (song ids), and `index_song`
///   deletes by rowid (`contentless_delete`). Prefix indexes for one and two letters, the search box's first
///   keystrokes, where a prefix query otherwise merges every word starting with them. Its tokens are copied from the
///   old index, so it finds exactly what that found. Only rows of songs that exist: a row left over in a damaged
///   index would sit under the next new song's id, and `index_song` does not delete before indexing a new song.
/// - The verse index without its own copy of the text (search reads it from `verses`) and without per-verse sizes
///   (nothing ranks by them), its rowid the verse's reference (`VERSE_ROWID`, `VERSE_INDEXED`, spelled out here
///   because a shipped migration never changes), so a Bible's rows are one rowid range in Bible order.
/// - `songs_by_title`, the song list's order as an index that holds what a list row shows (`HEAD_COLUMNS`): a blank
///   search, every song by title, reads it in order and neither sorts nor reads a song's row (lyrics and all).
const MIGRATE_V2: &str = "
ALTER TABLE songs_fts RENAME TO songs_fts_v1;
CREATE VIRTUAL TABLE songs_fts USING fts5(
    title, alt_title, author, tags, songbook_number, lyrics, content = '', contentless_delete = 1, prefix = '1 2',
    tokenize = 'unicode61 remove_diacritics 2'
);
INSERT INTO songs_fts (rowid, title, alt_title, author, tags, songbook_number, lyrics)
    SELECT rowid, title, alt_title, author, tags, songbook_number, lyrics FROM songs_fts_v1
    WHERE rowid IN (SELECT id FROM songs);
DROP TABLE songs_fts_v1;
DROP TABLE verses_fts;
CREATE VIRTUAL TABLE verses_fts USING fts5(
    text, content = '', columnsize = 0, tokenize = 'unicode61 remove_diacritics 2'
);
INSERT INTO verses_fts (rowid, text)
    SELECT (bible_id << 30) | (book << 20) | (chapter << 10) | verse, text FROM verses
    WHERE bible_id < 8589934592 AND book < 1024 AND chapter < 1024 AND verse < 1024
    ORDER BY bible_id, book, chapter, verse;
CREATE INDEX songs_by_title ON songs (title COLLATE NOCASE, id, author, key, tags);
PRAGMA user_version = 2;
";

/// Columns and a table for the features after it; nothing already stored changes.
/// - `songs.changed`: when the song's text was last saved, in unix seconds (0 = before this version).
/// - `songs.track_id`: the `media` audio file that starts with the song (NULL = none).
/// - `bibles.copyright`: the publisher's licence line, shown with the translation.
/// - `media.volume` (1 = as recorded).
/// - `deleted_songs`: songs deleted in the last 30 days, each a `Song` (and its `changed`) as JSON under the id it had, so a restored
///   song's service items and usage fit again; also a song as it was before an import gave it new words, so one song can
///   have several rows. Their own ids are never used again: a notice's *Undo* may still hold one. Its highest `song_id` is also the mark `NEXT_SONG_ID` counts on from:
///   a row with the data `{}` holds only an id, as the one added here does for songs deleted before this version,
///   which only song usage, service items and the groups marked *Not duplicates* still name (an id over 32 bits there
///   came from a damaged package).
const MIGRATE_V3: &str = "
ALTER TABLE songs ADD COLUMN changed INTEGER NOT NULL DEFAULT 0;
ALTER TABLE songs ADD COLUMN track_id INTEGER;
ALTER TABLE bibles ADD COLUMN copyright TEXT NOT NULL DEFAULT '';
ALTER TABLE verses ADD COLUMN last INTEGER NOT NULL DEFAULT 0;
ALTER TABLE media ADD COLUMN volume REAL NOT NULL DEFAULT 1;
CREATE TABLE deleted_songs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    song_id INTEGER NOT NULL,
    day TEXT NOT NULL,
    data TEXT NOT NULL
);
CREATE INDEX deleted_songs_song ON deleted_songs (song_id);
INSERT INTO deleted_songs (song_id, day, data) SELECT MAX(id), '', '{}' FROM (
    SELECT song_id AS id FROM song_usage
    UNION ALL
    SELECT CASE WHEN json_valid(data) THEN
        CASE WHEN json_extract(data, '$.kind') = 'song' AND json_type(data, '$.song_id') = 'integer'
            THEN json_extract(data, '$.song_id') END
        END FROM service_items
    UNION ALL
    SELECT ids.value FROM settings, json_tree(CASE WHEN json_valid(settings.value) THEN settings.value ELSE '[]' END) AS ids
        WHERE settings.key = 'duplicates_dismissed' AND ids.type = 'integer'
) WHERE id BETWEEN 1 AND 4294967295 HAVING MAX(id) IS NOT NULL;
PRAGMA user_version = 3;
";

/// Where a video of the media bin starts and ends, in ms from the start of its file (0 and 0: all of it, as every video
/// played before).
const MIGRATE_V4: &str = "
ALTER TABLE media ADD COLUMN start_ms INTEGER NOT NULL DEFAULT 0;
ALTER TABLE media ADD COLUMN end_ms INTEGER NOT NULL DEFAULT 0;
PRAGMA user_version = 4;
";

/// The migrations after `SCHEMA_V1`, in order: (the `user_version` each leaves, its SQL).
const MIGRATIONS: [(i32, &str); 3] = [(2, MIGRATE_V2), (3, MIGRATE_V3), (4, MIGRATE_V4)];

/// A verse's `verses_fts` rowid, from a `verses` row: its Bible in the top 33 bits, then 10 bits each for book,
/// chapter and verse, so one Bible's rows are one rowid range (`verse_rowids`) in Bible order. Not wider: FTS5 finds
/// a phrase four times slower when consecutive rowids are far apart (14 bits each measured 85 µs against 21).
const VERSE_ROWID: &str = "(bible_id << 30) | (book << 20) | (chapter << 10) | verse";

/// The `verses` rows that have a `verses_fts` row: those whose numbers fit `VERSE_ROWID` (every real Bible's). The
/// others can be read but not searched. Indexing and deleting both filter by it: the index has no text of its own,
/// and FTS5 does not promise what deleting a row it never had does.
const VERSE_INDEXED: &str = "bible_id < 8589934592 AND book < 1024 AND chapter < 1024 AND verse < 1024";

/// The first and last `verses_fts` rowid Bible `bible` can have; None for an id too large to have any.
fn verse_rowids(bible: i64) -> Option<(i64, i64)> {
    (0..1 << 33).contains(&bible).then_some((bible << 30, (bible << 30) | ((1 << 30) - 1)))
}

/// Settings naming the theme used by songs without their own and by Bible passages.
const THEME_SETTINGS: [&str; 2] = ["song_theme", "bible_theme"];

/// The id of a new song: above every song's, and every deleted one's, which its service items and usage still name
/// (SQLite alone would give the highest again once it is free). Two reads at the end of an index.
const NEXT_SONG_ID: &str =
    "1 + MAX(IFNULL((SELECT MAX(id) FROM songs), 0), IFNULL((SELECT MAX(song_id) FROM deleted_songs), 0))";

/// The highest id a deleted theme had: service items, looks and the logo may still name it, so no new theme takes it.
const LAST_THEME: &str = "last_theme";
/// The highest id a removed service item had (`mark_items`): no new item takes it, so an id the app still holds, of an
/// item on screen or one Undo puts back, is never another item's.
const LAST_SERVICE_ITEM: &str = "last_service_item";
/// The id of the next new service item, as an expression.
const NEXT_ITEM_ID: &str = "(SELECT 1 + MAX(IFNULL((SELECT MAX(id) FROM service_items), 0),
    IFNULL((SELECT CAST(value AS INTEGER) FROM settings WHERE key = 'last_service_item'), 0)))";
/// The id of the next new row of `table`, as an expression: above every id there and the highest one `mark_id` kept, as
/// what ⌘Z puts back may still name a deleted one.
fn next_id(table: &str) -> String {
    format!(
        "(SELECT 1 + MAX(IFNULL((SELECT MAX(id) FROM {table}), 0),
         IFNULL((SELECT CAST(value AS INTEGER) FROM settings WHERE key = 'last_{table}'), 0)))"
    )
}
/// The ids removed Bibles had, by name (JSON), and those of renamed ones by the name before: the passages of services
/// still name them, so no other Bible takes one, and the same Bible imported again gets its own back.
const REMOVED_BIBLES: &str = "removed_bibles";

/// The columns `song_row` reads, qualified so they work in joins.
const SONG_COLUMNS: &str = "songs.id, songs.title, songs.author, songs.lyrics, songs.arrangement, songs.copyright,
    songs.ccli, songs.theme_id, songs.key, songs.tempo, songs.tags, songs.songbook, songs.songbook_number,
    songs.alt_title, songs.notes, songs.max_lines, songs.translation, songs.track_id";

/// The columns of a `SongHead` that a song's row holds, in its order.
const HEAD_COLUMNS: &str = "songs.id, songs.title, songs.author, songs.key, songs.tags";

/// A row of `SELECT {HEAD_COLUMNS}, rank` (`ranked_song_heads`).
fn song_head(r: &rusqlite::Row) -> rusqlite::Result<SongHead> {
    let in_lyrics = r.get::<_, i64>(5)? > 2;
    Ok(SongHead { id: r.get(0)?, title: r.get(1)?, author: r.get(2)?, key: r.get(3)?, tags: r.get(4)?, in_lyrics })
}

/// At most this many songs are listed for a search nothing matches (`close_song_heads`).
const MAX_CLOSE_SONGS: usize = 30;
/// Words of such a search that count, the first ones: each is compared with every word of the library.
const MAX_CLOSE_WORDS: usize = 12;
/// Known words a misspelled one may stand for, the nearest.
const MAX_NEAR_WORDS: usize = 20;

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
        track_id: r.get(17)?,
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

/// A test library in memory takes its media folder (`open_in_memory`'s, by its name) with it.
#[cfg(test)]
impl Drop for Db {
    fn drop(&mut self) {
        let temp = self.media.parent() == Some(std::env::temp_dir().as_path());
        if temp && self.media.file_name().is_some_and(|n| n.to_string_lossy().starts_with("worship-badi-media-")) {
            _ = std::fs::remove_dir_all(&self.media);
        }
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

/// Puts song `id` in `songs_fts` as `song` was just written to `songs` (its title trimmed), with its `lyrics` and
/// `translation` without chords in the lyrics column; None (a deleted song) leaves it. `new`: the song was never
/// indexed, so there is nothing to delete first (a delete still writes a tombstone). Nothing else keeps `songs_fts`
/// in step.
fn index_song(conn: &Connection, id: i64, song: Option<&Song>, new: bool) -> Result<()> {
    use crate::chords::strip_lyrics;
    if !new {
        conn.prepare_cached("DELETE FROM songs_fts WHERE rowid = ?1")?.execute([id])?;
    }
    let Some(song) = song else { return Ok(()) };
    let words = format!("{}\n{}", strip_lyrics(&song.lyrics), strip_lyrics(&song.translation));
    // VALUES, not `INSERT … SELECT` from `songs`: that opens a statement savepoint, and FTS5 writes its pending index
    // out at each one (three times slower for an import).
    conn.prepare_cached(
        "INSERT INTO songs_fts (rowid, title, alt_title, author, tags, songbook_number, lyrics)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?
    .execute(params![
        id,
        song.title.trim(),
        song.alt_title,
        song.author,
        song.tags,
        song.songbook_number,
        words.trim_end()
    ])?;
    Ok(())
}

/// Takes Bible `bible`'s verses out of `verses_fts`, before they leave `verses`: a contentless index deletes a row by
/// being given the text it indexed, which `verses` still holds. Its cost is the Bible's own size, not the library's.
fn unindex_bible(conn: &Connection, bible: i64) -> Result<()> {
    conn.execute(
        &format!(
            "INSERT INTO verses_fts (verses_fts, rowid, text) SELECT 'delete', {VERSE_ROWID}, text FROM verses
             WHERE bible_id = ?1 AND {VERSE_INDEXED}"
        ),
        [bible],
    )?;
    Ok(())
}

/// Notes Bible `id` under its name in `REMOVED_BIBLES`, before it loses that name.
fn note_bible_id(conn: &Connection, id: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO settings (key, value) SELECT ?1, json_object(name, id) FROM bibles WHERE id = ?2
         ON CONFLICT (key) DO UPDATE SET value = json_patch(value, excluded.value)",
        params![REMOVED_BIBLES, id],
    )?;
    Ok(())
}

/// A list's length as SQL's `LIMIT` takes it.
fn row_limit(limit: usize) -> i64 {
    i64::try_from(limit).unwrap_or(i64::MAX)
}

/// `text` with single spaces between its words and none around them.
fn one_spaced(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `%`, `_` and `\` taken literally in `LIKE ... ESCAPE '\'`.
fn like_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

/// An FTS5 query matching every word of `query` as a word prefix; None when it has none. Each
/// word is quoted so no user text is read as FTS syntax; words without a letter or digit would be
/// empty phrases, so they are dropped.
pub(crate) fn fts_prefix_query(query: &str) -> Option<String> {
    let words: Vec<String> = query
        .split_whitespace()
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .map(|w| format!("\"{}\"*", w.replace('"', "\"\"")))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// The words of the song index (`Db::close_song_heads`), in a table of this connection alone: it takes no space and
/// writes nothing to the library. For a library at this version, before `query_only`, which refuses it.
fn name_song_words(conn: &Connection) -> Result<()> {
    Ok(conn.execute_batch("CREATE VIRTUAL TABLE temp.song_words USING fts5vocab(main, songs_fts, row)")?)
}

/// Settings every connection to the library gets: sorts (the whole song list's) in memory, not through a temp file,
/// with a 16 MB page cache to hold them.
/// A transaction holding the write lock from its start (`BEGIN IMMEDIATE`). A deferred one that reads before it writes
/// fails at once with "database is locked" when another connection (an import on another thread) wrote meanwhile;
/// this one waits for that write instead, up to `tune`'s busy timeout.
fn write_tx(conn: &Connection) -> rusqlite::Result<rusqlite::Transaction<'_>> {
    rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)
}

fn tune(conn: &Connection) -> Result<()> {
    // How long a write waits for another connection's (rusqlite's default, said here): an import writes for well under
    // a second.
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    conn.pragma_update(None, "cache_size", -16384)?;
    // The hot statements are `prepare_cached`; more of them than the default 16.
    conn.set_prepared_statement_cache_capacity(32);
    Ok(())
}

/// A new library: `SCHEMA_V1` and the preset themes in one transaction, at `user_version` 1.
fn create_v1(conn: &Connection) -> Result<()> {
    let tx = write_tx(conn)?;
    tx.execute_batch(SCHEMA_V1)?;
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
    tx.commit()?;
    Ok(())
}

/// Runs those of `migrations` the library still needs, all in one transaction: a full disk or a kill leaves it at the
/// version it had, never between two, which no release knows and `backup::before_update` would copy as the old one.
/// The version is read inside: another connection to the file may have got there first.
fn migrate(conn: &Connection, migrations: &[(i32, &str)]) -> Result<()> {
    let tx = write_tx(conn)?;
    let version: i32 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    for (_, sql) in migrations.iter().filter(|m| version < m.0) {
        tx.execute_batch(sql)?;
    }
    tx.commit()?;
    Ok(())
}

impl Db {
    pub fn open(path: &Path) -> Result<Db> {
        let dir = path.parent().unwrap_or(Path::new(""));
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir)?;
        }
        Self::init(Connection::open(path)?, dir.join("media"))
    }

    /// A second connection to the library file that only reads, for another thread (the phone remote's searches):
    /// no migrations and no writes, and WAL lets it read beside the main one. The same queries as `Db` itself.
    /// `query_only`, not a read-only open: closed last, a read-only connection can't fold the WAL back into the file,
    /// and `library.db` copied by hand after quitting would miss the latest changes.
    pub fn open_read_only(path: &Path) -> Result<Db> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        // It runs no migrations, so its queries fit only a library at this version (the app opens it after `open`).
        let version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version != SCHEMA_VERSION {
            bail!("the library's schema version {version} is not this app's {SCHEMA_VERSION}");
        }
        tune(&conn)?;
        name_song_words(&conn)?;
        conn.pragma_update(None, "query_only", true)?;
        let media = path.parent().unwrap_or(Path::new("")).join("media");
        Ok(Db { conn, media, song_writes: Default::default() })
    }

    /// The connection, for tests that set what the app never does.
    #[cfg(test)]
    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    /// The library file at `path` created as this tree creates it, but left at `version` (1 to `SCHEMA_VERSION`):
    /// `SCHEMA_V1`, then the migrations up to it, opened without the later ones. For tests of the migrations.
    #[cfg(test)]
    pub(crate) fn open_at_version(path: &Path, version: i32) -> Result<Db> {
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new("")))?;
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "foreign_keys", true)?;
        tune(&conn)?;
        create_v1(&conn)?;
        migrate(&conn, &MIGRATIONS[..version as usize - 1])?;
        let media = path.parent().unwrap_or(Path::new("")).join("media");
        Ok(Db { conn, media, song_writes: Default::default() })
    }

    /// Songs added to a library left at an earlier version (`open_at_version`), in the first release's columns:
    /// `save_song` and `add_songs` write this version's. Returns their ids. For tests of the migrations.
    #[cfg(test)]
    pub(crate) fn add_songs_v1(&self, songs: &[Song]) -> Result<Vec<i64>> {
        let tx = write_tx(&self.conn)?;
        let mut ids = vec![];
        for s in songs {
            tx.prepare_cached(
                "INSERT INTO songs (title, author, lyrics, arrangement, copyright, ccli, theme_id, key, tempo, tags,
                 songbook, songbook_number, alt_title, notes, max_lines, translation)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            )?
            .execute(params![
                s.title.trim(), s.author, s.lyrics, s.arrangement, s.copyright, s.ccli, s.theme_id, s.key, s.tempo, s.tags,
                s.songbook, s.songbook_number, s.alt_title, s.notes, s.max_lines, s.translation
            ])?;
            let id = tx.last_insert_rowid();
            index_song(&tx, id, Some(s), true)?;
            self.write_arrangements(id, &s.arrangements)?;
            ids.push(id);
        }
        tx.commit()?;
        Ok(ids)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Db> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let media = std::env::temp_dir().join(format!("worship-badi-media-{}-{n}", std::process::id()));
        // Left by an earlier run whose process had the same id; `Drop` removes it at the end.
        _ = std::fs::remove_dir_all(&media);
        Self::init(Connection::open_in_memory()?, media)
    }

    fn init(conn: Connection, media: PathBuf) -> Result<Db> {
        // First: switching to WAL below writes to the file, and a newer version's library stays untouched.
        let version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(NewerLibrary(version).into());
        }
        conn.pragma_update(None, "foreign_keys", true)?;
        // Returns the resulting mode ("memory" for in-memory dbs), so it must be queried.
        let journal: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
        if journal.eq_ignore_ascii_case("wal") {
            // A commit doesn't wait for the disk: a power cut or OS crash can lose the last commits but never
            // corrupts the file, and the app crashing loses nothing. Only with WAL: in a rollback journal it could corrupt.
            conn.pragma_update(None, "synchronous", "NORMAL")?;
        }
        tune(&conn)?;
        if version == 0 {
            create_v1(&conn)?;
        }
        // A new library runs them too, on top of `SCHEMA_V1`; `SCHEMA_VERSION` is the last one's number.
        if version < SCHEMA_VERSION {
            migrate(&conn, &MIGRATIONS)?;
        }
        name_song_words(&conn)?;
        Ok(Db { conn, media, song_writes: Default::default() })
    }

    /// Counts saved, deleted and merged songs and deleted themes (whose songs lose their theme)
    /// since opening, from any window: the operator reads its song list again when it moved. A
    /// write that rolls back (a merge's dry run) counts too; that costs one needless read.
    pub fn song_writes(&self) -> u64 {
        self.song_writes.get()
    }

    /// Counts a song write, also one made through another connection (an import on another thread).
    pub fn wrote_songs(&self) {
        self.song_writes.set(self.song_writes.get() + 1);
    }

    /// Songs matching every word of `query` as a word prefix in the title, alternate title,
    /// author, tags, song book number or lyrics (case and accents ignored); a blank query = all.
    /// Ranked: title starts with the query, title has every word, the other fields (lyrics left
    /// out) have every word, the lyrics have the words as a phrase, lyrics needed otherwise; then by title.
    pub fn search_songs(&self, query: &str) -> Result<Vec<Song>> {
        self.search_songs_up_to(query, usize::MAX)
    }

    /// The first `limit` songs `search_songs` finds, read alone (the ⌘K palette shows a few).
    pub fn search_songs_up_to(&self, query: &str, limit: usize) -> Result<Vec<Song>> {
        let heads = self.search_song_heads(query, limit)?;
        let mut songs = self.songs(&heads.iter().map(|h| h.id).collect::<Vec<_>>())?;
        Ok(heads.iter().filter_map(|h| songs.remove(&h.id)).collect())
    }

    /// The first `limit` songs `search_songs` finds, in its order, with only what a list row shows: the narrow rows
    /// sort in memory where whole songs (lyrics and all) cost about ten times more.
    pub fn search_song_heads(&self, query: &str, limit: usize) -> Result<Vec<SongHead>> {
        let Some(words) = fts_prefix_query(query) else {
            if !query.trim().is_empty() {
                return Ok(vec![]);
            }
            let sql = format!("SELECT {HEAD_COLUMNS}, 0 FROM songs ORDER BY title COLLATE NOCASE, id LIMIT ?1");
            let mut stmt = self.conn.prepare_cached(&sql)?;
            return Ok(stmt.query_map([row_limit(limit)], song_head)?.collect::<rusqlite::Result<_>>()?);
        };
        let typed = one_spaced(query);
        // Looked for in every field: the rows left when it counts have it in the lyrics or not at all, and it is
        // quicker than in one. One word needs no phrase.
        let phrase = typed.contains(' ').then(|| format!("\"{}\"*", typed.replace('"', "\"\"")));
        self.ranked_song_heads(&words, &typed, phrase, limit)
    }

    /// The songs that match `words` (an FTS5 query), in `search_songs` order; `typed` is the query as typed, `phrase`
    /// the FTS5 query for its words in a row.
    fn ranked_song_heads(&self, words: &str, typed: &str, phrase: Option<String>, limit: usize) -> Result<Vec<SongHead>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {HEAD_COLUMNS}, CASE
                 WHEN songs.title LIKE ?2 ESCAPE '\\' THEN 0
                 WHEN songs.id IN (SELECT rowid FROM songs_fts WHERE songs_fts MATCH ?3) THEN 1
                 WHEN songs.id IN (SELECT rowid FROM songs_fts WHERE songs_fts MATCH ?4) THEN 2
                 WHEN ?5 IS NOT NULL AND songs.id IN (SELECT rowid FROM songs_fts WHERE songs_fts MATCH ?5) THEN 3
                 ELSE 4
             END AS rank
             FROM songs_fts JOIN songs ON songs.id = songs_fts.rowid
             WHERE songs_fts MATCH ?1
             ORDER BY rank, songs.title COLLATE NOCASE, songs.id
             LIMIT ?6"
        ))?;
        let starts = format!("{}%", like_escape(typed));
        let title = format!("{{title}} : ({words})");
        let fields = format!("{{title alt_title author tags songbook_number}} : ({words})");
        let rows = stmt.query_map(params![words, starts, title, fields, phrase, row_limit(limit)], song_head)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// `search_song_heads`, and only when it finds nothing the closest songs (`close_song_heads`): true for those.
    pub fn find_songs(&self, query: &str, limit: usize) -> Result<(Vec<SongHead>, bool)> {
        let found = self.search_song_heads(query, limit)?;
        if !found.is_empty() {
            return Ok((found, false));
        }
        let close = self.close_song_heads(query, limit)?;
        let any = !close.is_empty();
        Ok((close, any))
    }

    /// The songs closest to a query no song matches, at most `MAX_CLOSE_SONGS`: a word no song has stands for the
    /// known words nearest to it (`find::Typed`); when that finds nothing either, any one of three or more words may
    /// be missing. Reads every word of the library: only for a search that found nothing.
    pub fn close_song_heads(&self, query: &str, limit: usize) -> Result<Vec<SongHead>> {
        let mut typed = crate::find::words(query);
        typed.truncate(MAX_CLOSE_WORDS);
        let mut known =
            self.conn.prepare_cached("SELECT EXISTS (SELECT 1 FROM songs_fts WHERE songs_fts MATCH ?1)")?;
        // Each word's FTS5 query; None when nothing is near it.
        let mut terms = vec![None; typed.len()];
        let mut unknown = vec![];
        for (ix, word) in typed.iter().enumerate() {
            // Asked of the index: its list of words can still hold those of songs changed or deleted.
            let prefix = format!("\"{word}\"*");
            if known.query_row([&prefix], |r| r.get(0))? {
                terms[ix] = Some(prefix);
            } else {
                unknown.push((ix, crate::find::Typed::new(word), vec![]));
            }
        }
        // Words that can't stand for another: more than the one that may be missing, and nothing is close.
        let may_miss = usize::from(typed.len() > 2);
        let hopeless = unknown.iter().filter(|(_, typed, _)| !typed.may_be_misspelled()).count();
        if hopeless > may_miss {
            return Ok(vec![]);
        }
        if unknown.len() > hopeless {
            let mut stmt = self.conn.prepare_cached("SELECT term FROM temp.song_words")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let word = row.get_ref(0)?.as_str()?;
                for (_, typed, near) in &mut unknown {
                    if let Some(distance) = typed.distance(word) {
                        near.push((distance, format!("\"{word}\"")));
                    }
                }
            }
        }
        for (ix, _, mut near) in unknown {
            near.sort_unstable();
            near.truncate(MAX_NEAR_WORDS);
            let words: Vec<String> = near.into_iter().map(|(_, word)| word).collect();
            terms[ix] = (!words.is_empty()).then(|| format!("({})", words.join(" OR ")));
        }
        // Every word but `missing`.
        let all_but = |missing: Option<usize>| {
            let words = terms.iter().enumerate().filter(|(ix, _)| Some(*ix) != missing).map(|(_, term)| term.as_deref());
            words.collect::<Option<Vec<&str>>>().filter(|words| !words.is_empty()).map(|words| words.join(" AND "))
        };
        let (shown, limit) = (one_spaced(query), limit.min(MAX_CLOSE_SONGS));
        if let Some(words) = all_but(None) {
            let found = self.ranked_song_heads(&words, &shown, None, limit)?;
            if !found.is_empty() {
                return Ok(found);
            }
        }
        if may_miss == 0 {
            return Ok(vec![]);
        }
        let rest: Vec<String> = (0..terms.len()).filter_map(|ix| all_but(Some(ix))).map(|words| format!("({words})")).collect();
        if rest.is_empty() {
            return Ok(vec![]);
        }
        self.ranked_song_heads(&rest.join(" OR "), &shown, None, limit)
    }

    /// `songs` with their named arrangements, in the order they were made.
    fn with_arrangements(&self, mut songs: Vec<Song>) -> Result<Vec<Song>> {
        if songs.is_empty() {
            return Ok(songs);
        }
        // Seeks the songs' own rows in the (song_id, name) index, however many arrangements the library has.
        let ids = serde_json::to_string(&songs.iter().map(|s| s.id).collect::<Vec<_>>())?;
        let mut stmt = self.conn.prepare_cached(
            "SELECT song_id, name, arrangement FROM song_arrangements
             WHERE song_id IN (SELECT value FROM json_each(?1)) ORDER BY id",
        )?;
        let mut named: std::collections::HashMap<i64, Vec<(String, String)>> = std::collections::HashMap::new();
        for row in stmt.query_map([ids], |r| Ok((r.get::<_, i64>(0)?, (r.get(1)?, r.get(2)?))))? {
            let (id, arrangement) = row?;
            named.entry(id).or_default().push(arrangement);
        }
        for song in &mut songs {
            song.arrangements = named.remove(&song.id).unwrap_or_default();
        }
        Ok(songs)
    }

    /// Every song in `search_songs("")` order (title `COLLATE NOCASE`, then id) but without its named arrangements:
    /// read in id order and sorted here, cheaper than SQLite sorting the wide rows. For reading the whole library.
    pub fn all_songs(&self) -> Result<Vec<Song>> {
        let mut stmt = self.conn.prepare(&format!("SELECT {SONG_COLUMNS} FROM songs ORDER BY id"))?;
        let mut songs = stmt.query_map([], song_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        // NOCASE folds ASCII letters only; the sort is stable, so equal titles stay in id order.
        songs.sort_by_cached_key(|s| s.title.to_ascii_lowercase());
        Ok(songs)
    }

    /// Every song's id, title and alternate titles.
    pub fn song_titles(&self) -> Result<Vec<(i64, String, String)>> {
        let mut stmt = self.conn.prepare("SELECT id, title, alt_title FROM songs ORDER BY id")?;
        Ok(stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?)
    }

    /// The song with this id, if it still exists.
    pub fn song(&self, id: i64) -> Result<Option<Song>> {
        let mut stmt = self.conn.prepare_cached(&format!("SELECT {SONG_COLUMNS} FROM songs WHERE id = ?1"))?;
        let song = stmt.query_row([id], song_row).optional()?;
        Ok(self.with_arrangements(song.into_iter().collect())?.pop())
    }

    /// The songs with these ids that still exist, by id, in two statements however many there are (a service's).
    pub fn songs(&self, ids: &[i64]) -> Result<std::collections::HashMap<i64, Song>> {
        let songs = self.with_arrangements(self.bare_songs(ids)?)?;
        Ok(songs.into_iter().map(|s| (s.id, s)).collect())
    }

    /// `songs` without their named arrangements, in no particular order: one statement.
    pub fn bare_songs(&self, ids: &[i64]) -> Result<Vec<Song>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {SONG_COLUMNS} FROM songs WHERE id IN (SELECT value FROM json_each(?1))"
        ))?;
        let rows = stmt.query_map([serde_json::to_string(ids)?], song_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every song tag once (the oldest song's spelling wins, case ignored), sorted.
    pub fn song_tags(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare("SELECT tags FROM songs WHERE tags != '' ORDER BY id")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let (mut tags, mut seen) = (Vec::new(), std::collections::HashSet::new());
        for row in rows {
            let song = Song { tags: row?, ..Song::default() };
            for tag in song.tag_list() {
                if seen.insert(tag.to_lowercase()) {
                    tags.push(tag.to_string());
                }
            }
        }
        tags.sort_by_cached_key(|t| t.to_lowercase());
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
        let saved =
            self.write_song(song.id, song).and_then(|id| self.write_arrangements(id, &song.arrangements).map(|()| id));
        let end = if saved.is_ok() { "RELEASE save_song" } else { "ROLLBACK TO save_song; RELEASE save_song" };
        self.conn.execute_batch(end)?;
        self.wrote_songs();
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
        self.conn.prepare_cached("DELETE FROM song_arrangements WHERE song_id = ?1")?.execute([id])?;
        let mut stmt =
            self.conn.prepare_cached("INSERT INTO song_arrangements (song_id, name, arrangement) VALUES (?1, ?2, ?3)")?;
        for (name, order) in arrangements {
            stmt.execute(params![id, name.trim(), order])?;
        }
        Ok(())
    }

    /// `save_song`'s song row and its search index (inside its savepoint): insert when `id` == 0, else
    /// update song `id` (`song.id` is not read). `songs.changed` becomes now. Returns the id.
    fn write_song(&self, id: i64, song: &Song) -> Result<i64> {
        // None once its file is gone: an editor can be open with a file that was deleted since, whose id may come back.
        const TRACK: &str = "(SELECT id FROM media WHERE id = ?17)";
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
            song.track_id,
            id
        ];
        if id == 0 {
            self.conn
                .prepare_cached(&format!(
                    "INSERT INTO songs (title, author, lyrics, arrangement, copyright, ccli, theme_id, key, tempo, tags,
                     songbook, songbook_number, alt_title, notes, max_lines, translation, track_id, id, changed)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, {TRACK}, {NEXT_SONG_ID},
                     unixepoch())"
                ))?
                .execute(&fields[..17])?;
            let id = self.conn.last_insert_rowid();
            index_song(&self.conn, id, Some(song), true)?;
            return Ok(id);
        }
        let n = self.conn.execute(
            &format!("UPDATE songs SET title = ?1, author = ?2, lyrics = ?3, arrangement = ?4, copyright = ?5, ccli = ?6,
             theme_id = ?7, key = ?8, tempo = ?9, tags = ?10, songbook = ?11, songbook_number = ?12,
             alt_title = ?13, notes = ?14, max_lines = ?15, translation = ?16, track_id = {TRACK}, changed = unixepoch()
             WHERE id = ?18"),
            fields,
        )?;
        if n == 0 {
            bail!("song {id} not found");
        }
        index_song(&self.conn, id, Some(song), false)?;
        Ok(id)
    }

    /// Gives songs `ids` the theme `theme` (None = the default song theme) and changes nothing else of them.
    pub fn set_song_themes(&self, ids: &[i64], theme: Option<i64>) -> Result<()> {
        let sql = "UPDATE songs SET theme_id = ?1 WHERE id IN (SELECT value FROM json_each(?2))";
        if self.conn.execute(sql, params![theme, serde_json::to_string(ids)?])? == 0 {
            bail!("song not found");
        }
        self.wrote_songs();
        Ok(())
    }

    /// Moves song `id` to `deleted_songs`, where `restore_song` finds it for 30 days (`purge_deleted_songs`). Returns its
    /// row there; None if the song was gone.
    pub fn delete_song(&self, id: i64) -> Result<Option<i64>> {
        // Read before the savepoint, which then writes first: see `write_tx` for what a read before a write meets.
        let Some(song) = self.song(id)? else { return Ok(None) };
        // A savepoint, not a transaction: `merge_songs` deletes inside its own.
        self.conn.execute_batch("SAVEPOINT delete_song")?;
        let deleted = self.keep_version(&song).and_then(|row| {
            self.conn.execute("DELETE FROM songs WHERE id = ?1", [id])?;
            index_song(&self.conn, id, None, false)?;
            Ok(Some(row))
        });
        let end = if deleted.is_ok() { "RELEASE delete_song" } else { "ROLLBACK TO delete_song; RELEASE delete_song" };
        self.conn.execute_batch(end)?;
        self.wrote_songs();
        deleted
    }

    /// Writes `song`, as it is in the library, to `deleted_songs`. Returns the row's id.
    fn keep_version(&self, song: &Song) -> Result<i64> {
        // `changed` goes along: it is no `Song` field, and a restored song is as old as it was.
        let sql = "INSERT INTO deleted_songs (song_id, day, data)
            SELECT id, date('now', 'localtime'), json_set(?2, '$.changed', changed) FROM songs WHERE id = ?1";
        self.conn.prepare_cached(sql)?.execute(params![song.id, serde_json::to_string(song)?])?;
        Ok(self.conn.last_insert_rowid())
    }

    /// The deleted songs and older versions that can be restored, newest first.
    pub fn deleted_songs(&self) -> Result<Vec<DeletedSong>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, song_id, data ->> 'title', data ->> 'author', unixepoch(day), song_id IN (SELECT id FROM songs)
                 OR EXISTS (SELECT 1 FROM deleted_songs AS later WHERE later.song_id = gone.song_id AND later.id > gone.id)
             FROM deleted_songs AS gone WHERE data != '{}' ORDER BY id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let (id, song_id, title, author) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
            Ok(DeletedSong { id, song_id, title, author, day: r.get(4)?, older: r.get(5)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The row of the deleted song that was exactly `song` (its id aside), if it can still be put back.
    pub fn deleted_copy(&self, song: &Song) -> Result<Option<i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, data FROM deleted_songs WHERE data ->> 'title' = ?1 AND song_id NOT IN (SELECT id FROM songs)
             ORDER BY id DESC",
        )?;
        let rows = stmt.query_map([&song.title], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?;
        let rows = rows.collect::<rusqlite::Result<Vec<(i64, String)>>>()?;
        let same = |data: &str| serde_json::from_str::<Song>(data).is_ok_and(|s| Song { id: song.id, ..s } == *song);
        Ok(rows.into_iter().find(|(_, data)| same(data)).map(|(row, _)| row))
    }

    /// Puts the song of row `row` of `deleted_songs` back as it was, under its old id: its service items and usage fit
    /// again. If the song is here, the two swap: as it is now, it takes a place in `deleted_songs`. Returns the song.
    pub fn restore_song(&self, row: i64) -> Result<Song> {
        self.in_transaction(|| self.put_back(row))
    }

    /// `restore_song` inside the caller's transaction.
    pub fn put_back(&self, row: i64) -> Result<Song> {
        let tx = &self.conn;
        let (id, data): (i64, String) = tx
            .query_row("SELECT song_id, data FROM deleted_songs WHERE id = ?1 AND data != '{}'", [row], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?
            .context("the song is no longer among the deleted songs")?;
        let song = Song { id, ..serde_json::from_str(&data)? };
        match self.song(id)? {
            Some(now) => _ = self.keep_version(&now)?,
            None => _ = tx.execute("INSERT INTO songs (id, title, lyrics) VALUES (?1, '', '')", [id])?,
        }
        self.write_song(id, &song)?;
        self.write_arrangements(id, &song.arrangements)?;
        tx.execute("UPDATE songs SET changed = ?2 ->> 'changed' WHERE id = ?1", params![id, data])?;
        tx.execute("DELETE FROM deleted_songs WHERE id = ?1", [row])?;
        self.wrote_songs();
        Ok(song)
    }

    /// Forgets what went to `deleted_songs` over 30 days ago, at launch. The last row of the newest song stays, emptied:
    /// the song's id must not be used again (`NEXT_SONG_ID`).
    pub fn purge_deleted_songs(&self) -> Result<()> {
        let tx = write_tx(&self.conn)?;
        let old = "day < date('now', 'localtime', '-30 days')";
        let newest = "(SELECT id FROM deleted_songs ORDER BY song_id DESC, id DESC LIMIT 1)";
        tx.execute(&format!("DELETE FROM deleted_songs WHERE {old} AND id != {newest}"), [])?;
        tx.execute(&format!("UPDATE deleted_songs SET data = '{{}}' WHERE {old} AND data != '{{}}'"), [])?;
        tx.commit()?;
        Ok(())
    }

    /// Merges songs `remove` into song `keep`, in one transaction, committed only when `apply`
    /// (false = a dry run for the preview). Service items pointing at a removed song point at
    /// `keep` (their JSON otherwise byte for byte as it was), song usage moves, named arrangements
    /// `keep` lacks by name are copied, its empty fields are filled from the removed songs in order,
    /// then the removed songs are deleted (and can be restored, without their items and usage).
    pub fn merge_songs(&self, keep: i64, remove: &[i64], apply: bool) -> Result<MergeReport> {
        let tx = write_tx(&self.conn)?;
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
            if kept.track_id.is_none() && song.track_id.is_some() {
                kept.track_id = song.track_id;
                report.filled.push(tk!("backing track"));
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
        // The church's song too from now on, whatever it was before.
        crate::samples::keep_song(self, keep)?;
        // Saved only when it gained something: `songs.changed` says when its text last changed.
        if !report.filled.is_empty() || !report.arrangements.is_empty() {
            self.save_song(&kept)?;
        }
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

    /// Adds the new ones of `songs` in one transaction, skipping any whose title and lyrics match a song already there
    /// or earlier in `songs` (ignoring case and surrounding whitespace). Returns how many were added, and those here
    /// with other words, which wait for the operator's answer (`add_other_words`).
    pub fn add_songs(&self, songs: &[Song]) -> Result<(usize, Vec<OtherWords>)> {
        let tx = write_tx(&self.conn)?;
        let (new, other) = self.sort_songs(songs)?;
        for song in &new {
            self.add_song(song)?;
        }
        tx.commit()?;
        Ok((new.len(), other))
    }

    /// `save_song` for a new song without its savepoint, for a batch whose transaction rolls back as a whole: FTS5
    /// writes its pending index out at every savepoint, a segment per song.
    fn add_song(&self, song: &Song) -> Result<i64> {
        self.wrote_songs();
        let id = self.write_song(0, song)?;
        self.write_arrangements(id, &song.arrangements)?;
        Ok(id)
    }

    /// The songs of an import that aren't here: the new ones, and those here with other words (`duplicates::Here`). Left
    /// out: one with the `song_key` of a song here or of one before it. A song here that the import brings too, as it
    /// is, is not asked about: another version beside it there is a song of its own. So is, of several versions of one
    /// song here, every one but the likeliest.
    pub fn sort_songs<'a>(&self, songs: &'a [Song]) -> Result<(Vec<&'a Song>, Vec<OtherWords>)> {
        let keys: Vec<(String, String)> = songs.iter().map(|s| song_key(&s.title, &s.lyrics)).collect();
        let brought: std::collections::HashSet<&(String, String)> = keys.iter().collect();
        let mut here = crate::duplicates::Here::new(songs);
        let mut seen = std::collections::HashSet::new();
        let mut stmt = self.conn.prepare("SELECT id, title, ccli, lyrics FROM songs ORDER BY id")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let (title, lyrics) = (r.get_ref(1)?.as_str()?, r.get_ref(3)?.as_str()?);
            let key = song_key(title, lyrics);
            match brought.get(&key) {
                Some(&key) => _ = seen.insert(key),
                None => here.add(r.get(0)?, title, r.get_ref(2)?.as_str()?, lyrics),
            }
        }
        let found: Vec<_> =
            songs.iter().zip(&keys).filter(|(_, key)| seen.insert(key)).map(|(song, _)| (song, here.other_words(song))).collect();
        let mut likeliest = std::collections::HashMap::new();
        for &(id, alike) in found.iter().filter_map(|(_, like)| like.as_ref()) {
            let best = likeliest.entry(id).or_insert(alike);
            if alike > *best {
                *best = alike;
            }
        }
        let (mut new, mut other) = (vec![], vec![]);
        for (song, like) in found {
            match like {
                Some((id, alike)) if likeliest.get(&id) == Some(&alike) => {
                    likeliest.remove(&id);
                    other.push((id, song));
                }
                _ => new.push(song),
            }
        }
        let mine = self.songs(&other.iter().map(|o| o.0).collect::<Vec<_>>())?;
        // The lines of each section.
        let shape = |lyrics: &str| {
            let mut lines = std::collections::BTreeMap::new();
            for slide in crate::song::parse_slides(lyrics, "", 0) {
                *lines.entry(slide.label.to_lowercase()).or_insert(0) += slide.text.lines().count();
            }
            lines
        };
        let other = other.into_iter().map(|(id, song)| {
            let mine = &mine[&id];
            let (was, now) = (shape(&mine.lyrics), shape(&song.lyrics));
            let keeps_order = !mine.arrangement.trim().is_empty() && song.arrangement.trim().is_empty();
            OtherWords {
                id,
                title: mine.title.clone(),
                song: song.clone(),
                loses_chords: crate::chords::has_chords(&mine.lyrics) && !crate::chords::has_chords(&song.lyrics),
                check_order: (keeps_order || !mine.arrangements.is_empty()) && !was.keys().eq(now.keys()),
                check_translation: !mine.translation.trim().is_empty() && song.translation.trim().is_empty() && was != now,
            }
        });
        Ok((new, other.collect()))
    }

    /// Does with the songs `add_songs` left as the operator answered, in one transaction: all of them or none. Returns
    /// how many were added, and the songs that have new words now. With `Words::New` one whose song was deleted since is
    /// added too.
    pub fn add_other_words(&self, songs: &[OtherWords], words: Words) -> Result<(usize, Vec<i64>)> {
        if words == Words::Mine {
            return Ok((0, vec![]));
        }
        let tx = write_tx(&self.conn)?;
        // The library may have changed while the question was open.
        let mut keys = self.song_keys()?;
        let (mut added, mut changed) = (0, vec![]);
        for OtherWords { id, song, .. } in songs {
            let key = song_key(&song.title, &song.lyrics);
            if keys.contains_key(&key) {
                continue;
            }
            if words == Words::New && self.change_words(*id, song)? {
                keys.insert(key, *id);
                changed.push(*id);
            } else {
                keys.insert(key, self.add_song(song)?);
                added += 1;
            }
        }
        tx.commit()?;
        Ok((added, changed))
    }

    /// Gives song `id` the words of `song`, an import's version of it, inside the caller's transaction, and keeps it as
    /// it was in `deleted_songs`. What is the church's own stays: its theme, lines per slide, backing track, tags, notes
    /// and named arrangements, and every field `song` leaves empty. False, with nothing done, if the song is gone.
    pub fn change_words(&self, id: i64, song: &Song) -> Result<bool> {
        let Some(mine) = self.song(id)? else { return Ok(false) };
        self.keep_version(&mine)?;
        let theirs = |theirs: &String, mine: &String| if theirs.trim().is_empty() { mine.clone() } else { theirs.clone() };
        let mut arrangements = mine.arrangements.clone();
        arrangements.extend(song.arrangements.iter().filter(|(name, _)| mine.named_arrangement(name).is_none()).cloned());
        let song = Song {
            id,
            title: song.title.clone(),
            lyrics: song.lyrics.clone(),
            author: theirs(&song.author, &mine.author),
            copyright: theirs(&song.copyright, &mine.copyright),
            ccli: theirs(&song.ccli, &mine.ccli),
            arrangement: theirs(&song.arrangement, &mine.arrangement),
            key: theirs(&song.key, &mine.key),
            tempo: if song.tempo == 0 { mine.tempo } else { song.tempo },
            songbook: theirs(&song.songbook, &mine.songbook),
            songbook_number: theirs(&song.songbook_number, &mine.songbook_number),
            alt_title: theirs(&song.alt_title, &mine.alt_title),
            translation: theirs(&song.translation, &mine.translation),
            tags: theirs(&mine.tags, &song.tags),
            notes: theirs(&mine.notes, &song.notes),
            track_id: mine.track_id.or(song.track_id),
            theme_id: mine.theme_id,
            max_lines: mine.max_lines,
            arrangements,
        };
        self.write_song(id, &song)?;
        self.write_arrangements(id, &song.arrangements)?;
        self.wrote_songs();
        Ok(true)
    }

    /// Replaces any bible with the same name. Returns its id.
    pub fn import_bible(&self, bible: &ParsedBible) -> Result<i64> {
        Ok(self.put_bible(bible, true)?.0)
    }

    /// As `import_bible`, but a bible with the same name stays as it is. Returns its id, and whether `bible` went in.
    pub fn add_bible(&self, bible: &ParsedBible) -> Result<(i64, bool)> {
        self.put_bible(bible, false)
    }

    fn put_bible(&self, bible: &ParsedBible, replace: bool) -> Result<(i64, bool)> {
        let tx = write_tx(&self.conn)?;
        let old: Option<i64> =
            tx.query_row("SELECT id FROM bibles WHERE name = ?1", [&bible.name], |r| r.get(0)).optional()?;
        if let Some(old) = old {
            if !replace {
                return Ok((old, false));
            }
            unindex_bible(&tx, old)?;
            tx.execute("DELETE FROM bibles WHERE id = ?1", [old])?;
        }
        // A replaced Bible keeps its id, and one removed before gets its own back: the passages in services name it by that.
        // Not while the one that had this name before a rename is still here under it.
        tx.execute(
            "WITH removed AS (SELECT r.key AS name, r.value AS id FROM settings,
                 json_each(CASE WHEN json_valid(settings.value) THEN settings.value ELSE '{}' END) AS r WHERE settings.key = ?4)
             INSERT INTO bibles (id, name, copyright) VALUES (COALESCE(?1,
                 (SELECT id FROM removed WHERE name = ?2 AND id NOT IN (SELECT id FROM bibles)),
                 1 + MAX(IFNULL((SELECT MAX(id) FROM bibles), 0), IFNULL((SELECT MAX(id) FROM removed), 0))), ?2, ?3)",
            params![old, bible.name, bible.copyright, REMOVED_BIBLES],
        )?;
        let id = tx.last_insert_rowid();
        {
            let mut stmt = tx.prepare("INSERT INTO books (bible_id, number, name) VALUES (?1, ?2, ?3)")?;
            for b in &bible.books {
                stmt.execute(params![id, b.number, b.name])?;
            }
            let mut stmt = tx
                .prepare("INSERT INTO verses (bible_id, book, chapter, verse, text, last) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
            for v in &bible.verses {
                stmt.execute(params![id, v.book, v.chapter, v.verse, v.text, v.last]).map_err(|e| {
                    if e.sqlite_error_code() != Some(rusqlite::ErrorCode::ConstraintViolation) {
                        return e.into();
                    }
                    let book = bible.books.iter().find(|b| b.number == v.book).map_or("", |b| &b.name);
                    let verse = format!("{book} {}:{}", v.chapter, v.verse);
                    anyhow!(t!("This Bible file has %{verse} twice, so it wasn't imported.", verse = verse).into_owned())
                })?;
            }
        }
        // In rowid order, which FTS5 writes fastest (the primary key's order: no sort).
        tx.execute(
            &format!(
                "INSERT INTO verses_fts (rowid, text) SELECT {VERSE_ROWID}, text FROM verses
                 WHERE bible_id = ?1 AND {VERSE_INDEXED} ORDER BY book, chapter, verse"
            ),
            [id],
        )?;
        tx.commit()?;
        Ok((id, true))
    }

    /// (id, name) sorted by name.
    pub fn bibles(&self) -> Result<Vec<(i64, String)>> {
        let mut stmt = self.conn.prepare("SELECT id, name FROM bibles ORDER BY name COLLATE NOCASE")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The copyright and licence line the Bible's file came with; empty when it had none.
    pub fn bible_copyright(&self, id: i64) -> Result<String> {
        Ok(self.conn.query_row("SELECT copyright FROM bibles WHERE id = ?1", [id], |r| r.get(0))?)
    }

    /// Renames Bible `id`. Passages keep it, as they name it by id. The name it had is noted too: its file, imported
    /// again after the Bible was removed, still brings them back.
    pub fn rename_bible(&self, id: i64, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            bail!("Bible name must not be empty");
        }
        let tx = write_tx(&self.conn)?;
        if tx.query_row("SELECT EXISTS (SELECT 1 FROM bibles WHERE name = ?1 AND id <> ?2)", params![name, id], |r| r.get(0))? {
            bail!(t!("There is already a Bible named \"%{name}\".", name = name).into_owned());
        }
        note_bible_id(&tx, id)?;
        tx.execute("UPDATE bibles SET name = ?1 WHERE id = ?2", params![name, id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_bible(&self, id: i64) -> Result<()> {
        let tx = write_tx(&self.conn)?;
        unindex_bible(&tx, id)?;
        note_bible_id(&tx, id)?;
        tx.execute("DELETE FROM bibles WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn books(&self, bible: i64) -> Result<Vec<Book>> {
        let mut stmt = self.conn.prepare_cached("SELECT number, name FROM books WHERE bible_id = ?1 ORDER BY number")?;
        let rows = stmt.query_map([bible], |r| Ok(Book { number: r.get(0)?, name: r.get(1)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Each book's number of chapters, by book number: `chapter_count` for every book in one statement. One seek per
    /// book: `GROUP BY book` would read every verse's text.
    pub fn chapter_counts(&self, bible: i64) -> Result<std::collections::HashMap<u32, u32>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT number, (SELECT COALESCE(MAX(chapter), 0) FROM verses WHERE bible_id = ?1 AND book = number)
             FROM books WHERE bible_id = ?1",
        )?;
        let rows = stmt.query_map([bible], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn chapter_count(&self, bible: i64, book: u32) -> Result<u32> {
        let mut stmt =
            self.conn.prepare_cached("SELECT COALESCE(MAX(chapter), 0) FROM verses WHERE bible_id = ?1 AND book = ?2")?;
        Ok(stmt.query_row(params![bible, book], |r| r.get(0))?)
    }

    pub fn verses(&self, bible: i64, book: u32, chapter: u32) -> Result<Vec<Verse>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT verse, max(verse, last), text FROM verses WHERE bible_id = ?1 AND book = ?2 AND chapter = ?3 ORDER BY verse",
        )?;
        let rows = stmt.query_map(params![bible, book, chapter], |r| {
            Ok(Verse { book, chapter, verse: r.get(0)?, last: r.get(1)?, text: r.get(2)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every verse of the chapters `r` names, in order.
    pub fn chapters(&self, bible: i64, r: &Reference) -> Result<Vec<Verse>> {
        let mut verses = vec![];
        let mut chapters: Vec<u32> = r.parts().map(|part| part.0).collect();
        chapters.dedup();
        for chapter in chapters {
            verses.extend(self.verses(bible, r.book, chapter)?);
        }
        Ok(verses)
    }

    /// `chapters` without the verses between the parts of `r`: what loading it shows as slides.
    pub fn passage_verses(&self, bible: i64, r: &Reference) -> Result<Vec<Verse>> {
        let mut verses = self.chapters(bible, r)?;
        if let Some(&(chapter, _, last)) = r.more.last() {
            let first = (r.chapter, r.verse_start.unwrap_or(0));
            verses.retain(|v| r.contains(v) || (v.chapter, v.last) < first || (v.chapter, v.verse) > (chapter, last));
        }
        Ok(verses)
    }

    /// The number of a chapter's last verse, also one joined to those before it; None where the Bible has no such
    /// chapter.
    pub fn last_verse(&self, bible: i64, book: u32, chapter: u32) -> Result<Option<u32>> {
        let mut stmt =
            self.conn.prepare_cached("SELECT MAX(max(verse, last)) FROM verses WHERE bible_id = ?1 AND book = ?2 AND chapter = ?3")?;
        Ok(stmt.query_row(params![bible, book, chapter], |r| r.get(0))?)
    }

    /// The verses of every Bible with the phrase `words` (case and accents ignored), at most `limit`, by Bible in Bible
    /// order: (Bible, (book, chapter, verse)).
    pub fn verses_with_phrase(&self, words: &str, limit: usize) -> Result<Vec<(i64, Place)>> {
        // `VERSE_ROWID`, taken apart.
        let mut stmt = self.conn.prepare_cached(
            "SELECT rowid >> 30, (rowid >> 20) & 1023, (rowid >> 10) & 1023, rowid & 1023 FROM verses_fts
             WHERE verses_fts MATCH ?1 LIMIT ?2",
        )?;
        let phrase = format!("\"{}\"", words.replace('"', "\"\""));
        let rows = stmt.query_map(params![phrase, limit as i64], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// One verse's text; None where the Bible has no such verse.
    pub fn verse_text(&self, bible: i64, (book, chapter, verse): Place) -> Result<Option<String>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT text FROM verses WHERE bible_id = ?1 AND book = ?2 AND chapter = ?3 AND verse = ?4",
        )?;
        Ok(stmt.query_row(params![bible, book, chapter, verse], |r| r.get(0)).optional()?)
    }

    /// Verses with every word of `query` as a word prefix (case and accents ignored): those with
    /// the exact phrase first, then in Bible order.
    pub fn search_verses(&self, bible: i64, query: &str, limit: usize) -> Result<Vec<Verse>> {
        let Some(words) = fts_prefix_query(query) else { return Ok(vec![]) };
        let phrase = format!("\"{}\"", query.split_whitespace().collect::<Vec<_>>().join(" ").replace('"', "\"\""));
        let Some((low, high)) = verse_rowids(bible) else { return Ok(vec![]) };
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        // The Bible's rowid range, in rowid order, which is Bible order, so SQLite stops at the limit instead of
        // sorting every match: the verses with the phrase, then the others. The text is read from `verses` by its
        // reference, decoded from the rowid (`VERSE_ROWID`).
        let mut stmt = self.conn.prepare_cached(
            "SELECT f.rowid, v.book, v.chapter, v.verse, max(v.verse, v.last), v.text FROM verses_fts f JOIN verses v
               ON v.bible_id = ?2 AND v.book = ((f.rowid >> 20) & 1023) AND v.chapter = ((f.rowid >> 10) & 1023)
               AND v.verse = (f.rowid & 1023)
             WHERE verses_fts MATCH ?1 AND f.rowid BETWEEN ?4 AND ?5 ORDER BY f.rowid LIMIT ?3",
        )?;
        let verse = |r: &rusqlite::Row| {
            let (verse, last) = (r.get(3)?, r.get(4)?);
            Ok((r.get::<_, i64>(0)?, Verse { book: r.get(1)?, chapter: r.get(2)?, verse, last, text: r.get(5)? }))
        };
        // A verse with the phrase has every word too: the phrase's tokens are the words' tokens in a row.
        let first: Vec<(i64, Verse)> =
            stmt.query_map(params![phrase, bible, limit, low, high], verse)?.collect::<rusqlite::Result<_>>()?;
        let taken: std::collections::HashSet<i64> = first.iter().map(|v| v.0).collect();
        let mut found: Vec<Verse> = first.into_iter().map(|v| v.1).collect();
        if (found.len() as i64) < limit {
            // `limit` rows hold every one still missing, whichever phrase verses come among them.
            for row in stmt.query_map(params![words, bible, limit, low, high], verse)? {
                let (rowid, verse) = row?;
                if found.len() as i64 == limit {
                    break;
                }
                if !taken.contains(&rowid) {
                    found.push(verse);
                }
            }
        }
        Ok(found)
    }

    /// Every theme, oldest first, with background files resolved in the media folder.
    pub fn themes(&self) -> Result<Vec<Theme>> {
        let mut stmt = self.conn.prepare("SELECT id, name, data FROM themes ORDER BY id")?;
        let rows = stmt.query_map([], theme_row)?;
        Ok(rows.map(|t| t.map(|t| self.resolve_media(t))).collect::<rusqlite::Result<_>>()?)
    }

    /// The themes and media bin as stored, as one text: the same while neither changed, whichever
    /// of their files exist (`themes` and `media` resolve paths through what is on disk).
    pub fn themes_and_media_stored(&self) -> Result<String> {
        let sql = "SELECT (SELECT json_group_array(json_array(id, name, data)) FROM (SELECT * FROM themes ORDER BY id))
            || (SELECT json_group_array(json_array(id, name, file, kind, duration_ms, pages)) FROM (SELECT * FROM media ORDER BY id))";
        Ok(self.conn.query_row(sql, [], |r| r.get(0))?)
    }

    fn resolve_media(&self, theme: Theme) -> Theme {
        Theme { background: map_media(&theme.background, |p| media_absolute(p, &self.media)), ..theme }
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        let mut stmt = self.conn.prepare_cached("SELECT value FROM settings WHERE key = ?1")?;
        Ok(stmt.query_row([key], |r| r.get(0)).optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )?;
        stmt.execute([key, value])?;
        Ok(())
    }

    /// Notes that `song` was shown on the output today (local date). True when that is new: its
    /// first showing today.
    // shortcut: once per song per day, so two services on one day count as one; upgrade to a per-service count if churches ask.
    pub fn record_song_use(&self, song: &Song) -> Result<bool> {
        let mut stmt = self.conn.prepare_cached(
            "INSERT OR IGNORE INTO song_usage (song_id, day, title, author, copyright, ccli)
             VALUES (?1, date('now', 'localtime'), ?2, ?3, ?4, ?5)",
        )?;
        let added = stmt.execute(params![song.id, song.title, song.author, song.copyright, song.ccli])?;
        Ok(added == 1)
    }

    /// The schema version, which every migration in `init` has brought up to date.
    pub fn schema_version(&self) -> Result<i32> {
        Ok(self.conn.pragma_query_value(None, "user_version", |r| r.get(0))?)
    }

    /// Writes a consistent copy of the whole database to `path`, which must not exist yet.
    pub fn vacuum_into(&self, path: &Path) -> Result<()> {
        vacuum_into(&self.conn, path)
    }

    /// The library file; None for an in-memory database.
    pub fn file(&self) -> Option<PathBuf> {
        self.conn.path().filter(|p| !p.is_empty()).map(PathBuf::from)
    }

    /// The songs shown in `span` as CSV, by title: one row each, with the number of days it was shown, the first and
    /// the last. A song is its id and its title: up to version 0.2.1 a new song could take a deleted one's id.
    pub fn song_usage_report(&self, span: &UsageSpan) -> Result<String> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT song_id, title, author, ccli, copyright, day FROM song_usage
             WHERE day BETWEEN ?1 AND ?2 AND (NOT ?3 OR {ON_SERVICE_DAY})
             ORDER BY title COLLATE NOCASE, song_id, day"
        ))?;
        let rows = stmt.query_map(params![span.from, span.to, span.service_days], |r| {
            let text = [r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?];
            Ok((r.get(0)?, text, r.get(5)?))
        })?;
        let uses: Vec<(i64, [String; 4], String)> = rows.collect::<rusqlite::Result<_>>()?;
        let mut csv = String::from("Title,Author,CCLI Song Number,Copyright,Times Used,First Used,Last Used\r\n");
        for song in uses.chunk_by(|a, b| a.0 == b.0 && a.1[0].eq_ignore_ascii_case(&b.1[0])) {
            // The words of its last use: a number added later is the right one.
            let (Some((.., first)), Some((_, text, last))) = (song.first(), song.last()) else { continue };
            let text: Vec<String> = text.iter().map(|f| csv_field(f)).collect();
            csv.push_str(&format!("{},{},{first},{last}\r\n", text.join(","), song.len()));
        }
        Ok(csv)
    }

    /// The days in `span` with a song use that its report counts, and how many more it leaves out for having no service.
    pub fn usage_days(&self, span: &UsageSpan) -> Result<(i64, i64)> {
        let sql = format!(
            "SELECT COUNT(DISTINCT day), COUNT(DISTINCT CASE WHEN {ON_SERVICE_DAY} THEN day END) FROM song_usage
             WHERE day BETWEEN ?1 AND ?2"
        );
        let (all, dated) = self.conn.query_row(&sql, [&span.from, &span.to], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(if span.service_days { (dated, all - dated) } else { (all, 0) })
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
        self.conn.execute(&format!("INSERT INTO services (id, name) VALUES ({}, ?1)", next_id("services")), [name])?;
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
        let tx = write_tx(&self.conn)?;
        if tx.query_row("SELECT COUNT(*) FROM services WHERE id = ?1", [id], |r| r.get::<_, i64>(0))? == 0 {
            bail!("service {id} not found");
        }
        let copy = self.create_service(name)?;
        // The plan's start time comes along; the date is the caller's.
        tx.execute("UPDATE services SET start = (SELECT start FROM services WHERE id = ?2) WHERE id = ?1", params![copy, id])?;
        tx.execute(
            &format!(
                "INSERT INTO service_items (id, service_id, position, data)
                 SELECT {NEXT_ITEM_ID} - 1 + row_number() OVER (ORDER BY position), ?1, position, data
                 FROM service_items WHERE service_id = ?2"
            ),
            params![copy, id],
        )?;
        tx.commit()?;
        Ok(copy)
    }

    /// Its items go with it.
    pub fn delete_service(&self, id: i64) -> Result<()> {
        self.in_transaction(|| self.drop_service(id))
    }

    /// `delete_service` inside the caller's transaction.
    pub fn drop_service(&self, id: i64) -> Result<()> {
        crate::samples::forget_service(self, id)?;
        self.mark_items(id)?;
        self.mark_id("services", id)?;
        self.conn.execute("DELETE FROM services WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Row `id` of `table` is about to go: its id stays taken (`next_id`).
    fn mark_id(&self, table: &str, id: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES ('last_' || ?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = MAX(CAST(value AS INTEGER), CAST(excluded.value AS INTEGER))",
            params![table, id],
        )?;
        Ok(())
    }

    /// Items of `service` are about to go: their ids stay taken (`NEXT_ITEM_ID`).
    fn mark_items(&self, service: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) SELECT ?1, MAX(id) FROM service_items WHERE service_id = ?2 HAVING MAX(id) > 0
             ON CONFLICT (key) DO UPDATE SET value = MAX(CAST(value AS INTEGER), CAST(excluded.value AS INTEGER))",
            params![LAST_SERVICE_ITEM, service],
        )?;
        Ok(())
    }

    /// The service's items in order.
    pub fn service_items(&self, service: i64) -> Result<Vec<ServiceItem>> {
        let mut stmt =
            self.conn.prepare_cached("SELECT id, data FROM service_items WHERE service_id = ?1 ORDER BY position")?;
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
        let tx = write_tx(&self.conn)?;
        if tx.query_row("SELECT COUNT(*) FROM services WHERE id = ?1", [service], |r| r.get::<_, i64>(0))? == 0 {
            bail!("service {service} not found");
        }
        self.mark_items(service)?;
        tx.execute("DELETE FROM service_items WHERE service_id = ?1", [service])?;
        let mut ids = vec![0; items.len()];
        {
            let mut stmt = tx.prepare(&format!(
                "INSERT INTO service_items (id, service_id, position, data) VALUES (IFNULL(?1, {NEXT_ITEM_ID}), ?2, ?3, ?4)"
            ))?;
            // Kept ids first: one put back may be higher than any now here.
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

    /// Whether service item `id` is in any service.
    pub fn holds_item(&self, id: i64) -> Result<bool> {
        Ok(self.conn.query_row("SELECT EXISTS (SELECT 1 FROM service_items WHERE id = ?1)", [id], |r| r.get(0))?)
    }

    /// Service item `id` in whichever service holds it; None when none does, or of an unknown kind.
    pub fn service_item(&self, id: i64) -> Result<Option<ServiceItem>> {
        let data = "SELECT data FROM service_items WHERE id = ?1";
        let data: Option<String> = self.conn.query_row(data, [id], |r| r.get(0)).optional()?;
        Ok(data.and_then(|data| serde_json::from_str(&data).ok()).map(|it| ServiceItem { id, ..it }))
    }

    /// Changes service item `id` in whichever service holds it. False when none does.
    pub fn change_item(&self, id: i64, change: impl FnOnce(&mut ServiceItem)) -> Result<bool> {
        let data = "SELECT data FROM service_items WHERE id = ?1";
        let data: Option<String> = self.conn.query_row(data, [id], |r| r.get(0)).optional()?;
        let Some(data) = data else { return Ok(false) };
        // Of an unknown kind: nothing here can change it.
        let Ok(mut item) = serde_json::from_str::<ServiceItem>(&data) else { return Ok(true) };
        change(&mut item);
        let data = serde_json::to_string(&item)?;
        self.conn.execute("UPDATE service_items SET data = ?1 WHERE id = ?2", params![data, id])?;
        Ok(true)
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
    /// Every song's `song_key` with its id, for matching a package's songs. Of songs with one key, the one a list in
    /// `search_songs("")` order (title `COLLATE NOCASE`, then id) has last, as package import always took; read
    /// unsorted, comparing titles as NOCASE does.
    pub fn song_keys(&self) -> Result<std::collections::HashMap<(String, String), i64>> {
        // NOCASE: bytes with ASCII letters folded, so "Élan" sorts before "élan".
        let nocase = |t: &str| t.bytes().map(|b| b.to_ascii_lowercase()).collect::<Vec<u8>>();
        let mut keys: std::collections::HashMap<(String, String), (Vec<u8>, i64)> = std::collections::HashMap::new();
        // In id order, so of titles alike under NOCASE the later wins.
        let mut stmt = self.conn.prepare("SELECT id, title, lyrics FROM songs ORDER BY id")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let title = r.get_ref(1)?.as_str()?;
            let (key, sort) = (song_key(title, r.get_ref(2)?.as_str()?), nocase(title));
            if keys.get(&key).is_none_or(|kept| kept.0 <= sort) {
                keys.insert(key, (sort, r.get(0)?));
            }
        }
        Ok(keys.into_iter().map(|(key, (_, id))| (key, id)).collect())
    }

    /// Runs `f` in one transaction, committed only when it returns Ok. `f` must not call a method
    /// that opens its own transaction (`add_songs`, `save_service_items`, `import_bible`…).
    pub fn in_transaction<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let tx = write_tx(&self.conn)?;
        let value = f()?;
        tx.commit()?;
        Ok(value)
    }

    /// Writes item rows, JSON as stored, as the whole list of the new, empty service `service`.
    pub fn insert_service_rows(&self, service: i64, rows: &[String]) -> Result<()> {
        let mut stmt = self.conn.prepare(&format!(
            "INSERT INTO service_items (id, service_id, position, data) VALUES ({NEXT_ITEM_ID}, ?1, ?2, ?3)"
        ))?;
        for (position, data) in rows.iter().enumerate() {
            stmt.execute(params![service, position as i64, data])?;
        }
        Ok(())
    }
}

/// `Db::vacuum_into` through any connection to the library, such as a background backup's own.
pub(crate) fn vacuum_into(conn: &Connection, path: &Path) -> Result<()> {
    let path = path.to_str().context("backup path isn't valid UTF-8")?;
    conn.execute("VACUUM INTO ?1", [path]).with_context(|| format!("can't copy the library to {path}"))?;
    Ok(())
}

/// What a song usage report counts: the days `from` to `to` (yyyy-mm-dd, both included), with `service_days` only
/// those a service is dated.
#[derive(Clone, Debug, PartialEq)]
pub struct UsageSpan {
    pub from: String,
    pub to: String,
    pub service_days: bool,
}

/// SQL: a `song_usage` row's day is a service's date.
const ON_SERVICE_DAY: &str = "song_usage.day IN (SELECT date FROM services WHERE date IS NOT NULL)";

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
            self.conn.execute(
                "INSERT INTO themes (id, name, data) VALUES (1 + MAX(IFNULL((SELECT MAX(id) FROM themes), 0),
                 IFNULL((SELECT CAST(value AS INTEGER) FROM settings WHERE key = ?3), 0)), ?1, ?2)",
                params![name, data, LAST_THEME],
            )?;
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
        let tx = write_tx(&self.conn)?;
        let other: Option<i64> = tx
            .query_row("SELECT id FROM themes WHERE id != ?1 ORDER BY id LIMIT 1", [id], |r| r.get(0))
            .optional()?;
        let Some(other) = other else { bail!("the last theme can't be deleted") };
        tx.execute("UPDATE songs SET theme_id = NULL WHERE theme_id = ?1", [id])?;
        // Deleted songs too: restored later, they must not name a theme that is gone or has taken its id.
        tx.execute(
            "UPDATE deleted_songs SET data = json_set(data, '$.theme_id', NULL) WHERE data ->> 'theme_id' = ?1",
            [id],
        )?;
        tx.execute(
            "INSERT INTO settings (key, value) SELECT ?1, id FROM themes WHERE id = ?2
             ON CONFLICT (key) DO UPDATE SET value = MAX(CAST(value AS INTEGER), CAST(excluded.value AS INTEGER))",
            params![LAST_THEME, id],
        )?;
        tx.execute("DELETE FROM themes WHERE id = ?1", [id])?;
        for key in THEME_SETTINGS {
            tx.execute(
                "UPDATE settings SET value = ?1 WHERE key = ?2 AND value = ?3",
                params![other.to_string(), key, id.to_string()],
            )?;
        }
        tx.commit()?;
        self.wrote_songs();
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
        let mut stmt = self.conn.prepare(
            "SELECT id, name, file, kind, duration_ms, pages, volume, start_ms, end_ms FROM media
             ORDER BY name COLLATE NOCASE, id",
        )?;
        let rows = stmt.query_map([], |r| {
            let (file, kind): (String, String) = (r.get(2)?, r.get(3)?);
            let ms = |ix| r.get::<_, i64>(ix).unwrap_or_default().max(0) as u64;
            Ok(MediaKind::parse(&kind).map(|kind| Media {
                id: r.get(0).unwrap_or_default(),
                name: r.get(1).unwrap_or_default(),
                path: media_absolute(Path::new(&file), &self.media),
                kind,
                duration_ms: ms(4),
                pages: r.get(5).unwrap_or_default(),
                clip: Clip { volume: r.get::<_, f32>(6).unwrap_or(1.).clamp(0., 1.), start_ms: ms(7), end_ms: ms(8) },
            }))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().flatten().collect())
    }

    /// Records a file already copied into the media folder (`import_media`). Returns its id.
    pub fn add_media(&self, m: &Media) -> Result<i64> {
        let file = media_relative(&m.path, &self.media);
        self.conn.execute(
            &format!(
                "INSERT INTO media (id, name, file, kind, duration_ms, pages, volume, start_ms, end_ms)
                 VALUES ({}, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                next_id("media")
            ),
            params![
                m.name, file.to_string_lossy(), m.kind.as_str(), m.duration_ms as i64, m.pages, m.clip.volume,
                m.clip.start_ms as i64, m.clip.end_ms as i64
            ],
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

    /// Saves how media `id` plays.
    pub fn set_media_clip(&self, id: i64, clip: Clip) -> Result<()> {
        self.conn.execute(
            "UPDATE media SET volume = ?1, start_ms = ?2, end_ms = ?3 WHERE id = ?4",
            params![clip.volume, clip.start_ms as i64, clip.end_ms as i64, id],
        )?;
        Ok(())
    }

    /// Song `id` starts audio file `track`, if it has no track yet.
    pub fn fill_song_track(&self, id: i64, track: i64) -> Result<()> {
        self.conn.execute("UPDATE songs SET track_id = ?1 WHERE id = ?2 AND track_id IS NULL", [track, id])?;
        Ok(())
    }

    /// Deletes media `id` and its file, unless a theme shows the file, a song plays it or a service holds it: then
    /// nothing is deleted and those are returned, named for the operator ("service \"Sunday\"").
    pub fn delete_media(&self, id: i64) -> Result<Vec<String>> {
        let Some(m) = self.media()?.into_iter().find(|m| m.id == id) else { return Ok(vec![]) };
        let mut users: Vec<String> = self
            .themes()?
            .into_iter()
            .filter(|t| matches!(&t.background, Background::Image(p) | Background::Video(p) if *p == m.path))
            .map(|t| t!("theme \"%{name}\"", name = t.name).into_owned())
            .collect();
        let mut stmt = self.conn.prepare("SELECT title FROM songs WHERE track_id = ?1 ORDER BY title COLLATE NOCASE")?;
        for title in stmt.query_map([id], |r| r.get::<_, String>(0))? {
            users.push(t!("song \"%{name}\"", name = title?).into_owned());
        }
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
            let tx = write_tx(&self.conn)?;
            // As `delete_theme` does: a song restored later must not name a file that is gone or has taken its id.
            tx.execute(
                "UPDATE deleted_songs SET data = json_remove(data, '$.track_id') WHERE data ->> 'track_id' = ?1",
                [id],
            )?;
            self.mark_id("media", id)?;
            tx.execute("DELETE FROM media WHERE id = ?1", [id])?;
            tx.commit()?;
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
    // A locked or hidden file would make a locked or hidden copy (`fs::copy` carries such flags): bytes alone for it.
    let fast = from.metadata().is_ok_and(|m| crate::platform::copies_plainly(&m));
    for n in 1.. {
        let name = if n == 1 { format!("{stem}{ext}") } else { format!("{stem}-{n}{ext}") };
        let path = dir.join(&name);
        // create_new claims the name atomically, so two imports never share a file.
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e).with_context(|| format!("can't write {}", path.display())),
        }
        // `fs::copy` (a clone on APFS, a kernel copy elsewhere) into a new name beside it, as only a new name gets
        // a clone, then over the claimed name. With the claimed file's permissions, not a read-only source's.
        if fast {
            let tmp = dir.join(format!(".{name}.import"));
            let copied = std::fs::copy(src, &tmp)
                .and_then(|_| std::fs::set_permissions(&tmp, std::fs::metadata(&path)?.permissions()))
                .and_then(|()| std::fs::rename(&tmp, &path));
            match copied {
                Ok(()) => return Ok(path),
                Err(e) => {
                    log::warn!("can't copy {} fast, copying it byte by byte: {e}", src.display());
                    let _ = std::fs::remove_file(&tmp);
                }
            }
        }
        let copied = std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&path)
            .and_then(|mut to| std::io::copy(&mut from, &mut to));
        if let Err(e) = copied {
            let _ = std::fs::remove_file(&path);
            return Err(e).with_context(|| format!("can't copy {}", src.display()));
        }
        return Ok(path);
    }
    unreachable!()
}

/// What the Sermon Listener asks while someone speaks: a failed read finds nothing.
impl Bibles for Db {
    fn with_phrase(&self, phrase: &str) -> Vec<(i64, Place)> {
        self.verses_with_phrase(phrase, MAX_RUN_VERSES).unwrap_or_default()
    }

    fn text(&self, bible: i64, place: Place) -> String {
        self.verse_text(bible, place).ok().flatten().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{HAlign, Outline, TransitionStyle};

    #[test]
    fn an_in_memory_library_takes_its_media_folder_with_it() {
        let db = Db::open_in_memory().unwrap();
        let media = db.media_dir();
        std::fs::write(media.join("dawn.png"), b"png").unwrap();
        drop(db);
        assert!(!media.exists());
        // A library on disk keeps its media folder.
        let dir = crate::package::TempDir::new("db-test-media-kept").unwrap();
        let db = Db::open(&dir.join("library.db")).unwrap();
        let media = db.media_dir();
        drop(db);
        assert!(media.is_dir());
    }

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
                    vs.push(Verse { book, chapter, verse, last: verse, text: format!("{word} {book}:{chapter}:{verse}") });
                }
            }
        }
        ParsedBible { name: name.into(), copyright: String::new(), books, verses: vs }
    }

    #[test]
    fn bible_import_and_queries() -> Result<()> {
        let db = Db::open_in_memory()?;
        // ~31k verses, the size of a full bible.
        let kjv = db.import_bible(&bible("KJV", 120, 130, "old"))?;
        let asv = db.import_bible(&bible("ASV", 2, 3, "asv"))?;
        assert_eq!(db.bibles()?, vec![(asv, "ASV".into()), (kjv, "KJV".into())]);

        // The same id, so the passages of a service stay, though another Bible was added since.
        assert_eq!(db.import_bible(&bible("KJV", 3, 4, "new"))?, kjv);
        assert_eq!(db.bibles()?.len(), 2);
        let n: i64 = db.conn.query_row("SELECT COUNT(*) FROM verses", [], |r| r.get(0))?;
        assert_eq!(n, 2 * 3 * 4 + 2 * 2 * 3);
        // Replacing a translation replaces its search index too.
        // Every verse has one of the three words; the index can't be counted without a query.
        let indexed = || -> Result<i64> {
            let sql = "SELECT COUNT(*) FROM verses_fts WHERE verses_fts MATCH 'old OR new OR asv'";
            db.conn.execute("INSERT INTO verses_fts (verses_fts) VALUES ('integrity-check')", [])?;
            Ok(db.conn.query_row(sql, [], |r| r.get(0))?)
        };
        assert_eq!(indexed()?, n);
        assert!(db.search_verses(kjv, "old", 10)?.is_empty());
        assert_eq!(db.search_verses(kjv, "new", 1000)?.len(), 2 * 3 * 4);
        // `add_bible` leaves one that is here alone.
        assert_eq!(db.add_bible(&bible("KJV", 1, 1, "other"))?, (kjv, false));
        assert_eq!(db.search_verses(kjv, "new", 1000)?.len(), 2 * 3 * 4);

        assert_eq!(db.books(kjv)?.iter().map(|b| b.number).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(db.chapter_count(kjv, 1)?, 3);
        assert_eq!(db.chapter_count(kjv, 40)?, 0);
        assert_eq!(db.chapter_counts(kjv)?, [(1, 3), (2, 3)].into());
        assert_eq!((db.last_verse(kjv, 2, 3)?, db.last_verse(kjv, 2, 9)?), (Some(4), None));
        db.conn.execute("UPDATE verses SET last = 5 WHERE bible_id = ?1 AND book = 2 AND chapter = 3 AND verse = 4", [kjv])?;
        assert_eq!(db.last_verse(kjv, 2, 3)?, Some(5), "verses 4 and 5 joined");
        db.conn.execute("UPDATE verses SET last = 4 WHERE bible_id = ?1 AND book = 2 AND chapter = 3 AND verse = 4", [kjv])?;
        let vs = db.verses(kjv, 2, 3)?;
        assert_eq!(vs.iter().map(|v| v.verse).collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert_eq!(vs[0], Verse { book: 2, chapter: 3, verse: 1, last: 1, text: "new 2:3:1".into() });

        db.delete_bible(kjv)?;
        assert_eq!(indexed()?, 2 * 2 * 3);
        assert_eq!(db.bibles()?, vec![(asv, "ASV".into())]);
        assert!(db.books(kjv)?.is_empty());
        assert!(db.verses(kjv, 2, 3)?.is_empty());
        let n: i64 = db.conn.query_row("SELECT COUNT(*) FROM books", [], |r| r.get(0))?;
        assert_eq!(n, 2);
        Ok(())
    }

    /// A verse whose numbers don't fit its index rowid is read but not searched, and replacing or deleting its Bible
    /// leaves the index sound.
    #[test]
    fn verses_with_numbers_too_large_are_read_but_not_searched() -> Result<()> {
        let db = Db::open_in_memory()?;
        let mut odd = bible("Odd", 1, 2, "word");
        // Packed, it would be chapter 2's verse 1.
        odd.verses.push(Verse { book: 1, chapter: 1, verse: (1 << 10) + 1, last: (1 << 10) + 1, text: "word huge verse".into() });
        odd.verses.push(Verse { book: 1, chapter: 5000, verse: 1, last: 1, text: "word huge chapter".into() });
        let other = db.import_bible(&bible("Other", 1, 2, "word"))?;
        let id = db.import_bible(&odd)?;
        assert_eq!(db.verses(id, 1, 1)?.last().map(|v| v.verse), Some((1 << 10) + 1));
        assert_eq!(db.verses(id, 1, 5000)?.len(), 1);
        assert_eq!(db.search_verses(id, "word", 100)?.len(), 4);
        assert!(db.search_verses(id, "huge", 100)?.is_empty());
        let id = db.import_bible(&odd)?;
        assert_eq!(db.search_verses(id, "word", 100)?.len(), 4, "replaced");
        db.delete_bible(id)?;
        db.conn.execute("INSERT INTO verses_fts (verses_fts) VALUES ('integrity-check')", [])?;
        assert_eq!(db.search_verses(other, "word", 100)?.len(), 4);
        assert!(db.search_verses(1 << 33, "word", 100)?.is_empty());
        assert!(db.search_verses((1 << 33) - 1, "word", 100)?.is_empty(), "the largest id's range does not overflow");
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
    fn a_new_library_has_the_schema_and_preset_themes() -> Result<()> {
        let path = std::env::temp_dir().join(format!("worship-badi-new-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = Db::open(&path)?;
        // A forgotten `SCHEMA_VERSION` bump fails here, not by refusing every library a migration made.
        assert_eq!(db.schema_version()?, SCHEMA_VERSION);
        let themes = db.themes()?;
        let names: Vec<&str> = themes.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Default", "Lower third", "Light"]);
        assert_eq!(themes[0], Theme { id: themes[0].id, ..Theme::default() });
        assert_eq!(themes[1].position, VAlign::Bottom);
        assert_eq!(themes[2].background, Background::Color(0xffffff));
        let default = themes[0].id.to_string();
        assert_eq!(db.setting("song_theme")?, Some(default.clone()));
        assert_eq!(db.setting("bible_theme")?, Some(default));
        db.save_song(&song("Kept", "la la"))?;
        drop(db);
        // Reopening is a no-op: nothing is seeded again and the songs are still there.
        let db = Db::open(&path)?;
        assert_eq!((db.themes()?.len(), db.search_songs("")?.len(), db.schema_version()?), (3, 1, SCHEMA_VERSION));
        assert_eq!(db.media, path.parent().unwrap().join("media"));
        drop(db);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
        }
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
        assert_eq!(db.add_songs(&batch)?.0, 2);
        assert_eq!(titles(db.search_songs("")?), ["Amazing Grace", "Oceans", "Oceans"]);
        assert_eq!(db.add_songs(&batch)?.0, 0);
        Ok(())
    }

    /// What ⌘Z puts back still names the service and the media files it was made with.
    #[test]
    fn a_deleted_services_or_media_files_id_is_never_used_again() -> Result<()> {
        let db = Db::open_in_memory()?;
        db.create_service("Kept")?;
        let gone = db.create_service("Gone")?;
        db.delete_service(gone)?;
        assert!(db.create_service("After")? > gone);
        let media = |name: &str| Media {
            id: 0, name: name.into(), path: format!("{name}.png").into(), kind: MediaKind::Image, duration_ms: 0, pages: 0, clip: Clip::default(),
        };
        let gone = db.add_media(&media("gone"))?;
        assert!(db.delete_media(gone)?.is_empty());
        assert!(db.add_media(&media("after"))? > gone);
        Ok(())
    }

    /// Service items and song usage keep a deleted song's id, so no later song may take it: not one saved, not one
    /// imported, not after the app starts again.
    #[test]
    fn a_deleted_songs_id_is_never_used_again() -> Result<()> {
        let dir = crate::package::TempDir::new("db-test-song-ids")?;
        let path = dir.join("library.db");
        let db = Db::open(&path)?;
        db.save_song(&song("Kept", "kept words"))?;
        let gone = Song { id: db.save_song(&song("Gone", "gone words"))?, ..song("Gone", "gone words") };
        let service = db.create_service("Sunday")?;
        db.save_service_items(service, &[ServiceItem::new(Item::song(gone.id, "Gone".into()))])?;
        db.record_song_use(&gone)?;
        db.delete_song(gone.id)?;
        let saved = db.save_song(&song("Saved", "saved words"))?;
        assert!(saved > gone.id, "the new song took the deleted one's id");
        db.delete_song(saved)?;
        db.add_songs(&[song("Imported", "a"), song("Imported too", "b")])?;
        assert!(db.search_songs("imported")?.iter().all(|s| s.id > saved));
        assert!(db.song_services()?.keys().chain(db.last_shown()?.keys()).all(|id| *id == gone.id));
        // Every song gone, and the app started again.
        let ids: Vec<i64> = db.search_songs("")?.iter().map(|s| s.id).collect();
        for id in &ids {
            db.delete_song(*id)?;
        }
        drop(db);
        let db = Db::open(&path)?;
        assert!(db.save_song(&song("After", "after words"))? > ids.into_iter().max().unwrap_or_default());
        Ok(())
    }

    /// Service items, looks and the logo keep a deleted theme's id, and passages a removed Bible's: nothing new takes
    /// one, and the same Bible imported again gets its own back.
    #[test]
    fn deleted_themes_and_removed_bibles_keep_their_ids() -> Result<()> {
        let dir = crate::package::TempDir::new("db-test-theme-ids")?;
        let db = Db::open(&dir.join("library.db"))?;
        let theme = |db: &Db, name: &str| db.save_theme(&Theme { id: 0, name: name.into(), ..Theme::default() });
        let [a, b] = [theme(&db, "A")?, theme(&db, "B")?];
        db.delete_theme(b)?;
        db.delete_theme(a)?;
        let names = ["It's \"A\"", "B", "C.d"];
        let [first, second] = [names[0], names[1]].map(|name| db.import_bible(&bible(name, 1, 1, "x")).unwrap());
        db.delete_bible(second)?;
        db.delete_bible(first)?;
        drop(db);
        let db = Db::open(&dir.join("library.db"))?;
        assert!(theme(&db, "C")? > b);
        let third = db.import_bible(&bible(names[2], 1, 1, "x"))?;
        assert!(third > second);
        assert_eq!(db.import_bible(&bible(names[0], 1, 1, "x"))?, first);
        assert_eq!(db.import_bible(&bible(names[1], 1, 1, "x"))?, second);
        Ok(())
    }

    /// A renamed Bible is the same one to the passages that name it, also when it is removed and its file, which still
    /// has the old name, is imported again.
    #[test]
    fn a_renamed_bible_keeps_its_id() -> Result<()> {
        let db = Db::open_in_memory()?;
        let file = bible("English ESV 2016 == The Holy Bible", 1, 1, "x");
        let id = db.import_bible(&file)?;
        let other = db.import_bible(&bible("KJV", 1, 1, "x"))?;
        db.rename_bible(id, " ESV ")?;
        assert_eq!(db.bibles()?, [(id, "ESV".to_string()), (other, "KJV".to_string())]);
        assert_eq!(db.verses(id, 1, 1)?.len(), 1);
        assert!(db.rename_bible(id, " ").is_err());
        assert!(db.rename_bible(id, "KJV").unwrap_err().to_string().contains("already a Bible named \"KJV\""));
        db.rename_bible(id, "ESV")?;
        assert_eq!(db.bibles()?[0], (id, "ESV".to_string()));
        db.delete_bible(id)?;
        assert_eq!(db.import_bible(&file)?, id);
        // While it is here under another name, its file is another Bible.
        db.rename_bible(id, "ESV")?;
        let again = db.import_bible(&file)?;
        assert!(again != id && again != other);
        Ok(())
    }

    /// Songs deleted before this version left no trace but the rows that name them: the migration reads the ids there.
    #[test]
    fn songs_deleted_before_the_migration_keep_their_ids() -> Result<()> {
        let dir = crate::package::TempDir::new("db-test-old-song-ids")?;
        for (n, (item, used)) in [(Some(7), None), (None, Some(9)), (Some(7), Some(9)), (None, None)].into_iter().enumerate() {
            let path = dir.join(format!("{n}.db"));
            let old = Db::open_at_version(&path, 2)?;
            old.add_songs_v1(&[song("Kept", "kept words")])?;
            let service = old.create_service("Sunday")?;
            // Rows of other kinds, broken ones and an absurd id (a package's, carried as it came) count for nothing.
            let mut rows: Vec<String> = ["not json", r#"{"kind":"future","song_id":50}"#,
                r#"{"kind":"song","song_id":9223372036854775807}"#, r#"{"kind":"song","song_id":"x"}"#]
                .map(String::from).into();
            rows.extend(item.map(|id| serde_json::to_string(&ServiceItem::new(Item::song(id, "Gone".into()))).unwrap()));
            old.insert_service_rows(service, &rows)?;
            if let Some(id) = used {
                old.record_song_use(&Song { id, ..song("Gone", "") })?;
            }
            drop(old);
            let next = Db::open(&path)?.save_song(&song("New", "new words"))?;
            assert_eq!(next, item.max(used).unwrap_or(1) + 1);
        }
        // Or a group marked *Not duplicates*, which would hide the new song too.
        for (dismissed, next) in [("[[1,2],[1,12]]", 13), ("not json", 2)] {
            let path = dir.join(format!("dismissed-{next}.db"));
            let old = Db::open_at_version(&path, 2)?;
            old.add_songs_v1(&[song("Kept", "kept words")])?;
            old.set_setting("duplicates_dismissed", dismissed)?;
            drop(old);
            assert_eq!(Db::open(&path)?.save_song(&song("New", "new words"))?, next);
        }
        Ok(())
    }

    #[test]
    fn setting_songs_themes_changes_nothing_else() -> Result<()> {
        let db = Db::open_in_memory()?;
        let words = Song { arrangements: vec![("Short".into(), "V1".into())], ..song("A", "first words") };
        let a = Song { id: db.save_song(&words)?, ..words };
        let [b, c] = ["B", "C"].map(|title| db.save_song(&song(title, "words")).unwrap());
        let writes = db.song_writes();
        db.set_song_themes(&[a.id, b, 999], Some(2))?;
        assert!(db.song_writes() > writes);
        assert_eq!(db.song(a.id)?, Some(Song { theme_id: Some(2), ..a.clone() }));
        let themes = |ids: [i64; 3]| ids.map(|id| db.song(id).unwrap().unwrap().theme_id);
        assert_eq!(themes([a.id, b, c]), [Some(2), Some(2), None]);
        db.set_song_themes(&[a.id], None)?;
        assert_eq!(themes([a.id, b, c]), [None, Some(2), None]);
        assert!(db.set_song_themes(&[999], None).is_err());
        Ok(())
    }

    /// `songs.changed` says when a song's text was last saved: not when it got a theme, was deleted and restored, or
    /// kept in a merge that gave it nothing.
    #[test]
    fn saving_a_songs_text_notes_when() -> Result<()> {
        let db = Db::open_in_memory()?;
        let changed = |id: i64| -> i64 { db.conn.query_row("SELECT changed FROM songs WHERE id = ?1", [id], |r| r.get(0)).unwrap() };
        let long_ago = |id: i64| assert_eq!(db.conn.execute("UPDATE songs SET changed = 7 WHERE id = ?1", [id]).unwrap(), 1);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs() as i64;
        let recent = |id: i64| (now - 1..now + 60).contains(&changed(id));
        let a = db.save_song(&song("A", "words"))?;
        db.add_songs(&[song("B", "words")])?;
        let b = db.search_songs("B")?[0].id;
        assert!(recent(a) && recent(b));
        long_ago(a);
        db.set_song_themes(&[a], Some(1))?;
        let row = db.delete_song(a)?.unwrap();
        db.restore_song(row)?;
        db.merge_songs(a, &[b], true)?;
        assert_eq!(changed(a), 7);
        db.save_song(&Song { id: a, ..song("A", "other words") })?;
        assert!(recent(a));
        // A merge that fills a field changes the song.
        long_ago(a);
        let c = db.save_song(&Song { author: "Newton".into(), ..song("C", "words") })?;
        db.merge_songs(a, &[c], true)?;
        assert!(recent(a) && db.song(a)?.is_some_and(|s| s.author == "Newton"));
        Ok(())
    }

    #[test]
    fn a_deleted_song_can_be_restored() -> Result<()> {
        let dir = crate::package::TempDir::new("db-test-restore-song")?;
        let db = Db::open(&dir.join("library.db"))?;
        let theme = db.save_theme(&Theme { id: 0, name: "Spare".into(), ..Theme::default() })?;
        let named = vec![("Short".into(), "V1 C".into()), ("Long".into(), "V1 C C".into())];
        let words = Song { arrangements: named, translation: "Sublime gracia".into(), tags: "Hymn".into(), tempo: 72,
            max_lines: Some(2), theme_id: Some(theme), author: "Newton".into(), ..song("Amazing Grace", "how [G]sweet") };
        let grace = Song { id: db.save_song(&words)?, ..words };
        let service = db.create_service("Sunday")?;
        db.save_service_items(service, &[ServiceItem::new(Item::song(grace.id, "AG".into()))])?;
        db.record_song_use(&grace)?;
        let track = Media { id: 0, name: "Click".into(), path: dir.join("click.wav"), kind: MediaKind::Audio, duration_ms: 1,
            pages: 0, clip: Clip::default() };
        let track = db.add_media(&track)?;
        let grace = Song { track_id: Some(track), ..grace };
        db.save_song(&grace)?;

        let row = db.delete_song(grace.id)?.unwrap();
        assert!(db.song(grace.id)?.is_none() && db.song_tags()?.is_empty() && db.song_keys()?.is_empty());
        assert!(db.search_songs("")?.is_empty() && db.search_songs("sweet")?.is_empty());
        let today: i64 = db.conn.query_row("SELECT unixepoch(date('now', 'localtime'))", [], |r| r.get(0))?;
        let (title, author) = ("Amazing Grace".into(), "Newton".into());
        let listed = DeletedSong { id: row, song_id: grace.id, title, author, day: today, older: false };
        assert_eq!(db.deleted_songs()?, [listed]);
        // A backup carries it; a service package never does.
        let copy = dir.join("backup.db");
        db.vacuum_into(&copy)?;
        assert_eq!(Db::open(&copy)?.deleted_songs()?.len(), 1);
        let package = dir.join("Sunday.wbservice");
        crate::package::pack(&db, service)?.write(&package)?;
        let other = Db::open_in_memory()?;
        crate::package::import(&other, &crate::package::read(&package)?, "Sunday")?;
        assert!(other.search_songs("")?.is_empty() && other.deleted_songs()?.is_empty());

        let before = db.song_writes();
        assert_eq!(db.restore_song(row)?, grace);
        assert!(db.song_writes() > before);
        assert_eq!(db.song(grace.id)?, Some(grace.clone()));
        assert_eq!(db.search_songs("sublime")?, std::slice::from_ref(&grace));
        assert_eq!(db.song_services()?[&grace.id], ["Sunday"]);
        assert!(db.last_shown()?.contains_key(&grace.id) && db.deleted_songs()?.is_empty());
        // Pressed twice, or an id that never was: refused, and nothing is left half done.
        assert!(db.restore_song(row).is_err() && db.restore_song(999).is_err());

        // Its theme is deleted meanwhile.
        let row = db.delete_song(grace.id)?.unwrap();
        db.delete_theme(theme)?;
        db.restore_song(row)?;
        assert_eq!(db.song(grace.id)?, Some(Song { theme_id: None, ..grace.clone() }));
        // Its track's file too: not while the song has it.
        assert_eq!(db.delete_media(track)?, ["song \"Amazing Grace\""]);
        let row = db.delete_song(grace.id)?.unwrap();
        assert!(db.delete_media(track)?.is_empty());
        db.restore_song(row)?;
        assert_eq!(db.song(grace.id)?, Some(Song { theme_id: None, track_id: None, ..grace.clone() }));
        // An editor still open with it saves the song without it.
        db.save_song(&grace)?;
        assert_eq!(db.song(grace.id)?.and_then(|s| s.track_id), None);
        // Deleting a song that is gone is nothing, not an error.
        assert_eq!(db.delete_song(999)?, None);
        assert!(db.deleted_songs()?.is_empty());
        // The row an *Undo* holds is never another song's.
        let other = db.save_song(&song("Other", "words"))?;
        assert!(db.delete_song(other)?.unwrap() > row);
        Ok(())
    }

    const GRACE: &str = "[Verse 1]\nAmazing grace how sweet the sound\nThat saved a wretch like me\nI once was lost but now \
        am found\nWas blind but now I see";

    /// A library with Amazing Grace as a church keeps it, and that song.
    fn with_grace() -> Result<(Db, Song)> {
        let db = Db::open_in_memory()?;
        let theme = db.save_theme(&Theme { id: 0, name: "Spare".into(), ..Theme::default() })?;
        let grace = Song { arrangement: "V1 V1".into(), arrangements: vec![("Short".into(), "V1".into())], tags: "Hymn".into(),
            notes: "Maria leads".into(), key: "G".into(), tempo: 72, max_lines: Some(2), theme_id: Some(theme),
            author: "Newton".into(), translation: "Sublime gracia".into(), ..song("Amazing Grace", &GRACE.replace("how", "[G]how")) };
        let grace = Song { id: db.save_song(&grace)?, ..grace };
        Ok((db, grace))
    }

    /// The words of every song here and in `deleted_songs`, sorted.
    fn all_words(db: &Db) -> Vec<String> {
        let mut words: Vec<String> = db.search_songs("").unwrap().into_iter().map(|s| s.lyrics).collect();
        let mut kept = db.conn.prepare("SELECT data ->> 'lyrics' FROM deleted_songs WHERE data != '{}'").unwrap();
        words.extend(kept.query_map([], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap));
        words.sort();
        words
    }

    #[test]
    fn a_song_here_with_other_words_waits_for_an_answer() -> Result<()> {
        let fixed = || Song { author: "John Newton".into(), tags: "Theirs".into(), notes: "Theirs".into(), tempo: 60,
            ..song("AMAZING GRACE!", &format!("{GRACE}\n[Verse 2]\nTwas grace that taught")) };
        let batch = [fixed(), song("New song", "New words")];
        for words in [Words::New, Words::Mine, Words::Both] {
            let (db, mine) = with_grace()?;
            let (added, other) = db.add_songs(&batch)?;
            assert_eq!((added, other.len()), (1, 1), "the new one goes in at once");
            assert_eq!((other[0].id, other[0].title.as_str(), &other[0].song), (mine.id, "Amazing Grace", &batch[0]));
            assert!(other[0].loses_chords && other[0].check_order && other[0].check_translation);
            assert_eq!(db.song(mine.id)?, Some(mine.clone()), "nothing changed before the answer");
            db.conn.execute("UPDATE songs SET changed = 7 WHERE id = ?1", [mine.id])?;

            let (added, changed) = db.add_other_words(&other, words)?;
            let now = db.song(mine.id)?.unwrap();
            match words {
                Words::New => {
                    assert_eq!((added, changed), (0, vec![mine.id]));
                    let Song { title, lyrics, author, tempo, .. } = fixed();
                    assert_eq!(now, Song { title, lyrics, author, tempo, ..mine.clone() }, "the rest is the church's");
                    assert!(db.search_songs("taught")?.iter().any(|s| s.id == mine.id), "found by its new words");
                    let old = db.deleted_songs()?.remove(0);
                    assert!((old.song_id, old.older, old.title.as_str()) == (mine.id, true, "Amazing Grace"));
                    // Restored, the older version and the present one swap, and swap back.
                    assert_eq!(db.restore_song(old.id)?, mine);
                    assert_eq!(db.song(mine.id)?, Some(mine.clone()));
                    let changed: i64 = db.conn.query_row("SELECT changed FROM songs WHERE id = ?1", [mine.id], |r| r.get(0))?;
                    assert_eq!(changed, 7);
                    assert!(db.restore_song(old.id).is_err(), "its row is gone");
                    let newer = db.deleted_songs()?.remove(0);
                    assert!(newer.older && db.deleted_songs()?.len() == 1);
                    db.restore_song(newer.id)?;
                    assert_eq!(db.song(mine.id)?, Some(now));
                    assert_eq!(db.deleted_songs()?.len(), 1);
                }
                Words::Mine | Words::Both => {
                    assert_eq!((added, changed), (usize::from(words == Words::Both), vec![]));
                    assert_eq!((now, db.deleted_songs()?.len()), (mine, 0));
                }
            }
            assert_eq!(db.search_songs("")?.len(), if words == Words::Both { 3 } else { 2 });
            // The same files again: with the answer they got, there is nothing more to ask.
            assert_eq!(db.add_songs(&batch)?.1.len(), usize::from(words == Words::Mine));
        }
        Ok(())
    }

    #[test]
    fn songs_that_only_look_alike_stay_apart() -> Result<()> {
        let db = Db::open_in_memory()?;
        let with_ccli = |ccli: &str, lyrics: &str| Song { ccli: ccli.into(), ..song("Amazing Grace", lyrics) };
        db.add_songs(&[song("Holy", "Holy holy holy Lord God Almighty early in the morning"), with_ccli("22025", GRACE)])?;
        let changed = format!("{GRACE} at last");
        let apart = [song("Holy", "You are holy and we will sing of your love for ever"), with_ccli("1037882", &changed)];
        let (added, other) = db.add_songs(&apart)?;
        assert_eq!((added, other.len()), (2, 0));
        // The same number, and none, are no conflict. Of the two here now, the one most alike.
        for (ccli, alike) in [("CCLI 22025", format!("{GRACE} today")), ("", format!("{changed} today"))] {
            let (added, other) = db.add_songs(&[with_ccli(ccli, &alike)])?;
            let here = db.song(other[0].id)?.unwrap();
            assert_eq!((added, here.ccli.as_str()), (0, if ccli.is_empty() { "1037882" } else { "22025" }));
        }
        // The same number wins over words more alike.
        db.save_song(&with_ccli("", &format!("{GRACE} we sing")))?;
        let (_, other) = db.add_songs(&[with_ccli("22025", &format!("{GRACE} we sing it"))])?;
        assert_eq!(db.song(other[0].id)?.unwrap().ccli, "22025");
        // Another version by its title is a song of its own, also beside a correction.
        let live = song("Amazing Grace (Live)", &format!("{GRACE} my chains are gone"));
        let (added, other) = db.add_songs(&[live, with_ccli("22025", &format!("{GRACE} for ever"))])?;
        assert_eq!((added, other.len(), other[0].song.lyrics.ends_with("for ever")), (1, 1, true));
        // No spaces between the words: compared by character.
        db.add_songs(&[song("奇異恩典", "奇異恩典何等甘甜我罪已得赦免\n前我失喪今被尋回瞎眼今得看見")])?;
        let (added, other) = db.add_songs(&[song("奇異恩典", "奇異恩典何等甘甜我罪已得赦免\n前我失喪今被尋回瞎眼今能看見")])?;
        assert_eq!((added, other.len()), (0, 1));
        Ok(())
    }

    #[test]
    fn what_stays_under_new_words_is_named() -> Result<()> {
        let old = "[Verse 1]\namazing grace how sweet the sound\nthat saved a wretch like me\n[Chorus]\nhow sweet the sound";
        let mine = song("Amazing Grace", old);
        let named = Song { arrangements: vec![("Short".into(), "C".into())], ..mine.clone() };
        let translated = Song { translation: "[Verse 1]\nsublime gracia".into(), ..mine.clone() };
        let ending = old.replace("Chorus", "Ending");
        let longer = old.replace("\n[Chorus]", "\noh me\n[Chorus]");
        // (here, the new words) -> (look at the order, look at the translation)
        for (mine, words, expected) in [
            (&mine, &ending, (false, false)),
            (&named, &ending, (true, false)),
            (&named, &longer, (false, false)),
            (&translated, &longer, (false, true)),
            (&translated, &ending, (false, true)),
            (&translated, &old.replace("sweet", "kind"), (false, false)),
        ] {
            let db = Db::open_in_memory()?;
            db.save_song(mine)?;
            let (_, other) = db.add_songs(&[song("Amazing Grace", words)])?;
            assert_eq!((other[0].check_order, other[0].check_translation), expected, "{words}");
        }
        Ok(())
    }

    #[test]
    fn no_words_are_lost_however_many_versions_come() -> Result<()> {
        let (db, mine) = with_grace()?;
        let version = |end: &str| song("Amazing Grace", &format!("{GRACE} {end}"));
        // Two files for one song: the likeliest gives it its words, the other is a song of its own.
        let (added, other) = db.add_songs(&[version("two and more"), version("one")])?;
        assert_eq!((added, other.len(), db.add_other_words(&other, Words::New)?), (1, 1, (0, vec![mine.id])));
        assert_eq!(db.song(mine.id)?.unwrap().lyrics, version("one").lyrics);
        let mut all = vec![mine.lyrics.clone(), version("one").lyrics, version("two and more").lyrics];
        all.sort();
        assert_eq!(all_words(&db), all);

        // Corrected again: both older versions can come back, in any order.
        let (db, mine) = with_grace()?;
        for end in ["one", "two and more"] {
            let (_, other) = db.add_songs(&[version(end)])?;
            assert_eq!(db.add_other_words(&other, Words::New)?, (0, vec![mine.id]));
        }
        assert_eq!(all_words(&db), all);
        let oldest = db.deleted_songs()?.pop().unwrap();
        db.restore_song(oldest.id)?;
        assert_eq!((db.song(mine.id)?, all_words(&db)), (Some(mine.clone()), all.clone()));
        // Deleted: that is listed as deleted, the versions before as older ones; an older one comes back too.
        let row = db.delete_song(mine.id)?.unwrap();
        let listed = db.deleted_songs()?;
        assert_eq!(listed.iter().map(|s| (s.id == row, s.older)).collect::<Vec<_>>(), [(true, false), (false, true), (false, true)]);
        db.restore_song(listed[2].id)?;
        assert_eq!((db.search_songs("")?.len(), all_words(&db)), (1, all));
        assert!(db.deleted_songs()?.iter().all(|s| s.older));
        Ok(())
    }

    #[test]
    fn an_answer_meets_the_library_as_it_is_by_then() -> Result<()> {
        let version = |end: &str| song("Amazing Grace", &format!("{GRACE} {end}"));
        // Edited while the question was open: the edit is kept.
        let (db, mine) = with_grace()?;
        let (_, other) = db.add_songs(&[version("fixed")])?;
        db.save_song(&Song { lyrics: "typed meanwhile".into(), ..mine.clone() })?;
        assert_eq!(db.add_other_words(&other, Words::New)?, (0, vec![mine.id]));
        assert_eq!(all_words(&db), [version("fixed").lyrics, "typed meanwhile".into()]);
        // Deleted: the new words come as a song of their own. There by then: nothing is added twice.
        let (db, mine) = with_grace()?;
        let (_, other) = db.add_songs(&[version("fixed")])?;
        db.delete_song(mine.id)?;
        assert_eq!(db.add_other_words(&other, Words::New)?, (1, vec![]));
        assert_eq!(db.add_other_words(&other, Words::Both)?, (0, vec![]));
        // One that can't be written: none is.
        let (db, mine) = with_grace()?;
        db.save_song(&song("Oceans", &GRACE.replace("grace", "sea")))?;
        let twice = vec![("Short".into(), "V1".into()), ("short".into(), "C".into())];
        let bad = Song { arrangements: twice, ..song("Oceans", &format!("{} x", GRACE.replace("grace", "sea"))) };
        let (_, other) = db.add_songs(&[version("fixed"), bad])?;
        let before = all_words(&db);
        assert_eq!(other.len(), 2);
        assert!(db.add_other_words(&other, Words::New).is_err());
        assert_eq!((db.song(mine.id)?, all_words(&db)), (Some(mine), before));
        assert!(db.search_songs("fixed")?.is_empty() && db.deleted_songs()?.is_empty());
        Ok(())
    }

    #[test]
    fn deleted_songs_are_forgotten_after_30_days() -> Result<()> {
        let db = Db::open_in_memory()?;
        db.purge_deleted_songs()?;
        let ids = ["a", "b", "c", "d"].map(|title| db.save_song(&song(title, title)).unwrap());
        // The last one corrected before it was deleted: that older version goes too.
        let (_, other) = db.add_songs(&[song("Newest", GRACE)])?;
        assert!(other.is_empty());
        let ids = [ids[0], ids[1], ids[2], db.search_songs("Newest")?[0].id];
        let (_, other) = db.add_songs(&[song("Newest", &format!("{GRACE} fixed"))])?;
        db.add_other_words(&other, Words::New)?;
        let mut rows = vec![];
        for (id, days) in ids.into_iter().zip([31, 30, 0, 31]) {
            rows.push(db.delete_song(id)?.unwrap());
            let day = "UPDATE deleted_songs SET day = date('now', 'localtime', ?1) WHERE song_id = ?2";
            db.conn.execute(day, params![format!("-{days} days"), id])?;
        }
        db.purge_deleted_songs()?;
        let left: Vec<i64> = db.deleted_songs()?.iter().map(|s| s.song_id).collect();
        assert_eq!(left, [ids[2], ids[1]]);
        // The newest song's words are gone, not its id.
        assert!(db.restore_song(rows[3]).is_err());
        let rows: Vec<(i64, String)> = db
            .conn
            .prepare("SELECT song_id, data FROM deleted_songs WHERE song_id IN (?1, ?2)")?
            .query_map([ids[0], ids[3]], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        assert_eq!(rows, [(ids[3], "{}".into())]);
        assert_eq!(db.save_song(&song("e", "e"))?, ids[3] + 1);
        Ok(())
    }

    #[test]
    fn song_keys_pick_as_the_sorted_list_did() -> Result<()> {
        // Package import's map was the whole library in title order (`search_songs("")`), the last song of a key
        // winning: compared here on spellings that sort apart and alike, in big enough a library that the sort spilled
        // to a file under the settings before `tune` (temp_store file, 2 MB cache), and under `tune`'s.
        let db = Db::open_in_memory()?;
        let filler = "a long line of words to fill the lyrics up\n".repeat(50);
        for n in 0..3000 {
            db.save_song(&song(&format!("Filler {}", (n * 7919) % 3000), &filler))?;
        }
        let spellings = ["Oceans", "OCEANS", "oceans", "Élan", "élan", "ÉLAN", "élan "];
        for round in 0..3 {
            for (n, title) in spellings.iter().enumerate() {
                let lyrics = if title.trim().to_lowercase() == "oceans" { "You call me" } else { "Vite" };
                db.save_song(&song(title, &format!("{lyrics}{}", " ".repeat((n + round) % 2))))?;
            }
        }
        // The newest of its key, but "É" sorts before "é" (NOCASE folds ASCII only): the last "élan" still wins.
        let newest = db.save_song(&song("ÉLAN", "Vite"))?;
        let sorted = || -> Result<std::collections::HashMap<(String, String), i64>> {
            Ok(db.search_songs("")?.into_iter().map(|s| (song_key(&s.title, &s.lyrics), s.id)).collect())
        };
        db.conn.pragma_update(None, "temp_store", "DEFAULT")?;
        db.conn.pragma_update(None, "cache_size", -2000)?;
        let before = sorted()?;
        tune(&db.conn)?;
        assert_eq!(sorted()?, before);
        let keys = db.song_keys()?;
        assert_eq!(keys.len(), 3002);
        assert_ne!(before[&song_key("élan", "vite")], newest);
        assert_eq!(keys, before);
        Ok(())
    }

    #[test]
    fn all_songs_come_in_the_sorted_list_order() -> Result<()> {
        let db = Db::open_in_memory()?;
        for title in ["b", "Élan", "B", "a", "élan", "ÉLAN", "b", "A b", "a", "Zed", "_x"] {
            db.save_song(&song(title, "words"))?;
        }
        let ids = |songs: Vec<Song>| songs.into_iter().map(|s| s.id).collect::<Vec<_>>();
        assert_eq!(ids(db.all_songs()?), ids(db.search_songs("")?));
        Ok(())
    }

    #[test]
    fn songs_by_id_read_as_one_by_one() -> Result<()> {
        let db = Db::open_in_memory()?;
        let named = vec![("Short".into(), "V1 C".into()), ("Long".into(), "V1 C C".into())];
        let a = db.save_song(&Song { arrangements: named, translation: "Gracia".into(), ..song("A", "a") })?;
        let b = db.save_song(&song("B", "b"))?;
        let found = db.songs(&[b, a, 999, a])?;
        assert_eq!(found.len(), 2);
        assert_eq!(found[&a], db.song(a)?.unwrap());
        assert_eq!(found[&b], db.song(b)?.unwrap());
        assert_eq!(found[&a].arrangements.len(), 2);
        assert!(db.songs(&[])?.is_empty());
        Ok(())
    }

    #[test]
    fn add_songs_adds_none_when_one_fails() -> Result<()> {
        let db = Db::open_in_memory()?;
        db.save_song(&song("Kept", "kept words"))?;
        let twice = vec![("Short".into(), "V1".into()), ("short".into(), "C".into())];
        for (bad, error) in [
            (song("  ", "no title"), "song title must not be empty"),
            (Song { arrangements: twice, ..song("Named", "named") }, "the song has two arrangements called \"short\""),
        ] {
            let before = db.song_writes();
            let batch = [song("First", "first words"), bad, song("Last", "last words")];
            assert_eq!(db.add_songs(&batch).unwrap_err().to_string(), error);
            assert!(db.song_writes() > before);
            // Nothing of the batch stays, in the songs, their arrangements or the search index.
            assert_eq!(titles(db.search_songs("")?), ["Kept"]);
            assert!(db.search_songs("first")?.is_empty() && db.search_songs("named")?.is_empty());
            let left: i64 = db.conn.query_row("SELECT COUNT(*) FROM song_arrangements", [], |r| r.get(0))?;
            let indexed: i64 = db.conn.query_row("SELECT COUNT(*) FROM songs_fts", [], |r| r.get(0))?;
            assert_eq!((left, indexed), (0, 1));
            // The library is not left inside a transaction.
            assert_eq!(db.add_songs(&[song("After", "after words")])?.0, 1);
            db.delete_song(db.search_songs("after")?[0].id)?;
        }
        Ok(())
    }

    #[test]
    fn song_writes_count_every_change_to_songs() -> Result<()> {
        let db = Db::open_in_memory()?;
        let mut seen = db.song_writes();
        let mut moved = || std::mem::replace(&mut seen, db.song_writes()) != db.song_writes();
        let a = db.save_song(&song("A", "a"))?;
        assert!(moved());
        assert_eq!(db.add_songs(&[song("B", "b"), song("A", "a")])?.0, 1);
        assert!(moved());
        let b = db.search_songs("b")?[0].id;
        db.merge_songs(a, &[b], true)?;
        assert!(moved());
        db.delete_song(a)?;
        assert!(moved());
        let theme = db.save_theme(&Theme { id: 0, name: "Spare".into(), ..Theme::default() })?;
        db.delete_theme(theme)?;
        assert!(moved());
        let c = Song { id: db.save_song(&song("C", "c"))?, ..song("C", "c") };
        assert!(moved());
        // Reading and recording a use change no song.
        db.search_songs("")?;
        db.record_song_use(&c)?;
        assert!(!moved());
        Ok(())
    }

    #[test]
    fn song_usage_once_per_day_and_csv() -> Result<()> {
        let db = Db::open_in_memory()?;
        let title = "Holy, \"Holy\"";
        let s = Song { id: db.save_song(&song(title, ""))?, title: title.into(), ccli: "1234".into(), ..Default::default() };
        assert!(db.record_song_use(&s)?);
        assert!(!db.record_song_use(&s)?);
        // The history outlives the song.
        db.delete_song(s.id)?;
        let csv = db.song_usage_csv()?;
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines.len(), 2, "{csv}");
        assert_eq!(lines[0], "Date,Title,Author,CCLI Song Number,Copyright");
        assert!(lines[1].ends_with(",\"Holy, \"\"Holy\"\"\",,1234,"), "{csv}");
        Ok(())
    }

    #[test]
    fn the_usage_report_totals_each_song_between_two_days() -> Result<()> {
        let db = Db::open_in_memory()?;
        let used = |id: i64, day: &str, title: &str, ccli: &str| {
            let sql = "INSERT INTO song_usage (song_id, day, title, author, copyright, ccli) VALUES (?1, ?2, ?3, 'A, B', '', ?4)";
            db.conn.execute(sql, params![id, day, title, ccli])
        };
        used(1, "2025-12-31", "Joy", "")?;
        used(1, "2026-01-01", "Joy", "")?;
        // Capitals and number corrected between two uses: the same song, as it was last.
        used(1, "2026-03-08", "JOY", "77")?;
        used(1, "2026-12-31", "Joy", "77")?;
        used(1, "2027-01-01", "Joy", "77")?;
        // A song of version 0.1.2 that took the id of one deleted, and another with the same title.
        used(2, "2026-03-01", "Deleted", "")?;
        used(2, "2026-03-08", "Newer", "")?;
        used(3, "2026-03-08", "Joy", "5")?;
        let dated = db.create_service("Sunday")?;
        db.set_service_date(dated, Some("2026-03-08"))?;
        db.create_service("Undated")?;

        let span = |service_days| UsageSpan { from: "2026-01-01".into(), to: "2026-12-31".into(), service_days };
        let rows = |span: &UsageSpan| -> Result<Vec<String>> { Ok(db.song_usage_report(span)?.lines().skip(1).map(String::from).collect()) };
        assert_eq!(rows(&span(false))?, [
            "Deleted,\"A, B\",,,1,2026-03-01,2026-03-01",
            "Joy,\"A, B\",77,,3,2026-01-01,2026-12-31",
            "Joy,\"A, B\",5,,1,2026-03-08,2026-03-08",
            "Newer,\"A, B\",,,1,2026-03-08,2026-03-08",
        ]);
        assert_eq!(db.usage_days(&span(false))?, (4, 0));
        // The rehearsals on other days are left out, and counted.
        assert_eq!(rows(&span(true))?, [
            "JOY,\"A, B\",77,,1,2026-03-08,2026-03-08",
            "Joy,\"A, B\",5,,1,2026-03-08,2026-03-08",
            "Newer,\"A, B\",,,1,2026-03-08,2026-03-08",
        ]);
        assert_eq!(db.usage_days(&span(true))?, (1, 3));
        let none = UsageSpan { from: "2024-01-01".into(), to: "2024-12-31".into(), service_days: true };
        assert_eq!((rows(&none)?.len(), db.usage_days(&none)?), (0, (0, 0)));
        Ok(())
    }

    fn custom(title: &str) -> Item {
        Item::Custom { title: title.into(), text: String::new(), theme_id: None, advance: None }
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
                label: "John 3:16–18, 20".into(),
                second_bible_id: Some(2),
                more: vec![(3, 20, 20)],
            },
            Item::Custom { title: "Welcome".into(), text: "Hello\n\nNotices".into(), theme_id: Some(2), advance: None },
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
    fn a_removed_service_item_keeps_its_id() -> Result<()> {
        let db = Db::open_in_memory()?;
        let (s, other) = (db.create_service("Sunday")?, db.create_service("Other")?);
        let new = |t: &str| ServiceItem::new(custom(t));
        let mut used = db.save_service_items(s, &[new("a"), new("b")])?;
        let items = db.service_items(s)?;
        // Every way to add an item, after the highest one was removed.
        db.save_service_items(s, &items[..1])?;
        used.extend(db.save_service_items(other, &[new("x")])?);
        db.delete_service(other)?;
        let copy = db.duplicate_service(s, "Copy")?;
        db.save_service_items(copy, &[])?;
        let package = db.create_service("Package")?;
        db.insert_service_rows(package, &[serde_json::to_string(&new("y"))?, serde_json::to_string(&new("z"))?])?;
        used.extend(db.service_items(package)?.iter().map(|it| it.id));
        // Undo: b is back under its id.
        assert_eq!(db.save_service_items(s, &items)?, used[..2]);
        used.extend(db.save_service_items(copy, &[new("last")])?);
        let count = used.len();
        used.sort_unstable();
        used.dedup();
        assert_eq!((used.len(), *used.last().unwrap()), (count, 7), "{used:?}");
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

    /// The band's note and the stage layout sit beside the item's fields, only when set, so a row without them stays byte
    /// for byte; a layout of a newer version is written back.
    #[test]
    fn a_band_note_and_a_stage_layout_round_trip() -> Result<()> {
        let db = Db::open_in_memory()?;
        let s = db.create_service("Sunday")?;
        let (note, band_note) = ("Capo broke, tell Ana".into(), "Capo 2, bridge twice".into());
        let chosen = ServiceItem { note, band_note, stage_layout: Some("hologram".into()), ..ServiceItem::new(custom("a")) };
        let ids = db.save_service_items(s, &[chosen.clone(), ServiceItem::new(custom("b"))])?;
        let items = db.service_items(s)?;
        assert_eq!(items[0], ServiceItem { id: ids[0], ..chosen });
        assert_eq!((items[1].band_note.as_str(), &items[1].stage_layout), ("", &None));
        let data: String = db.conn.query_row("SELECT data FROM service_items WHERE id = ?1", [ids[1]], |r| r.get(0))?;
        assert_eq!(data, r#"{"kind":"custom","title":"b","text":"","theme_id":null}"#);
        assert_eq!((db.service_item(ids[0])?, db.service_item(999)?), (Some(items[0].clone()), None));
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
    fn song_search_ignores_chords() -> Result<()> {
        let db = Db::open_in_memory()?;
        let mut crowns = Song { author: "Me".into(), ..song("Crowns", "[Verse 1]\n[G]Glo[D]ry to the [C]King\n[G] [C]") };
        crowns.id = db.save_song(&crowns)?;
        let find = |q: &str| -> Result<Vec<String>> { Ok(titles(db.search_songs(q)?)) };
        // A chord inside a word doesn't split it.
        assert_eq!(find("glory king")?, ["Crowns"]);
        assert_eq!(find("me crowns")?, ["Crowns"]);
        assert!(find("ry")?.is_empty());
        // Saving, adding and deleting keep the index chord-free.
        crowns.lyrics = "Ho[A]ly, [E]ho[D]ly".into();
        db.save_song(&crowns)?;
        assert_eq!(find("holy")?, ["Crowns"]);
        assert!(find("king")?.is_empty());
        db.add_songs(&[song("New", "Wor[G]thy is the [C]Lamb")])?;
        assert_eq!(find("worthy")?, ["New"]);
        db.delete_song(crowns.id)?;
        assert!(find("holy")?.is_empty());
        db.conn.execute("INSERT INTO songs_fts (songs_fts) VALUES ('integrity-check')", [])?;
        Ok(())
    }

    #[test]
    fn song_search_finds_translations() -> Result<()> {
        let db = Db::open_in_memory()?;
        let mut grace = song("Grace", "Amazing grace");
        grace.id = db.save_song(&grace)?;
        let find = |q: &str| -> Result<Vec<String>> { Ok(titles(db.search_songs(q)?)) };
        assert_eq!(find("amazing")?, ["Grace"]);
        // A translation's words are found too, its chords not in the way.
        grace.translation = "[Verse 1]\nSublime [G]gra[D]cia".into();
        db.save_song(&grace)?;
        assert_eq!(db.song(grace.id)?.unwrap().translation, grace.translation);
        assert_eq!(find("gracia sublime")?, ["Grace"]);
        assert_eq!(find("amazing")?, ["Grace"]);
        db.add_songs(&[Song { translation: "Santo santo".into(), ..song("Holy", "Holy holy") }])?;
        assert_eq!(find("santo")?, ["Holy"]);
        db.delete_song(grace.id)?;
        assert!(find("gracia")?.is_empty());
        db.conn.execute("INSERT INTO songs_fts (songs_fts) VALUES ('integrity-check')", [])?;
        Ok(())
    }

    #[test]
    fn the_media_bin_keeps_a_file_while_something_uses_it() -> Result<()> {
        let db = Db::open_in_memory()?;
        let dir = db.media_dir();
        let file = |name: &str, kind| -> Result<Media> {
            let path = dir.join(name);
            std::fs::write(&path, b"x")?;
            let mut m = Media { id: 0, name: name.into(), path, kind, duration_ms: 61_000, pages: 0, clip: Clip::default() };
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
        // How it plays is kept with it, and what no version writes (a damaged package) is read as the nearest it knows.
        let kept = || -> Result<Clip> { Ok(db.media()?.iter().find(|m| m.id == song.id).unwrap().clip) };
        let clip = Clip { volume: 0.35, start_ms: 12_000, end_ms: 65_000 };
        db.set_media_clip(song.id, clip)?;
        assert_eq!(kept()?, clip);
        db.conn.execute("UPDATE media SET volume = 40, start_ms = -5, end_ms = 'soon' WHERE id = ?1", [song.id])?;
        assert_eq!(kept()?, Clip::default());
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

    /// A file from any version before plays as it did: whole, at the volume it had.
    #[test]
    fn media_from_before_plays_as_it_did() -> Result<()> {
        let dir = crate::package::TempDir::new("db-test-old-media")?;
        for version in 1..SCHEMA_VERSION {
            let path = dir.join(format!("v{version}.db"));
            let old = Db::open_at_version(&path, version)?;
            old.conn.execute("INSERT INTO media (name, file, kind, duration_ms) VALUES ('Clip', 'clip.mp4', 'video', 90000)", [])?;
            let volume = if version < 3 { 1. } else { 0.35 };
            if version >= 3 {
                old.conn.execute("UPDATE media SET volume = 0.35", [])?;
            }
            drop(old);
            let media = Db::open(&path)?.media()?;
            assert_eq!((media[0].duration_ms, media[0].clip), (90_000, Clip { volume, ..Clip::default() }), "from version {version}");
        }
        Ok(())
    }

    #[test]
    fn media_items_store_only_the_options_they_change() {
        let custom = |advance| Item::Custom { title: "Hi".into(), text: "Hi".into(), theme_id: None, advance };
        let stored = |item| serde_json::to_string(&ServiceItem::new(item)).unwrap();
        assert_eq!(stored(custom(None)), r#"{"kind":"custom","title":"Hi","text":"Hi","theme_id":null}"#);
        assert_eq!(serde_json::from_str::<ServiceItem>(&stored(custom(Some(8)))).unwrap().item, custom(Some(8)));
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
        assert_eq!(db.add_songs(std::slice::from_ref(&imported))?.0, 1);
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
        let track = Media { id: 0, name: "Click".into(), path: "click.wav".into(), kind: MediaKind::Audio, duration_ms: 1,
            pages: 0, clip: Clip::default() };
        let track_id = Some(db.add_media(&track)?);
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
            track_id,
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
        assert_eq!(report.filled, ["CCLI number", "translation", "tempo", "backing track"]);
        assert_eq!(report.removed, ["Amazing Grace (Live)"]);

        let after = rows(&db)?;
        assert_eq!(after[0], before[0].replace(&format!(r#""song_id":{gone}"#), &format!(r#""song_id":{keep}"#)));
        assert_eq!(after[1], before[1]);
        assert!(db.song(gone)?.is_none());
        let kept = db.song(keep)?.unwrap();
        assert_eq!((kept.author.as_str(), kept.ccli.as_str(), kept.tempo), ("Kept Author", "22025", 72));
        assert_eq!((kept.translation.as_str(), kept.track_id), ("Sublime gracia", track_id));
        assert_eq!(kept.arrangements, [("Short".into(), "V1 C".into()), ("Long".into(), "V1 C V2 C".into())]);
        assert_eq!(db.song_use_counts()?, std::collections::HashMap::from([(keep, 2)]));
        let sunday = || vec!["Sunday".to_string()];
        assert_eq!(db.song_services()?, std::collections::HashMap::from([(keep, sunday()), (other, sunday())]));
        // Search follows: the removed song's own words are gone from the index.
        assert!(db.search_songs("unique")?.is_empty());
        assert!(db.merge_songs(keep, &[gone], true).is_err());
        // The dry run deleted nothing; the merged song can be restored, its items and usage stay with the kept one.
        let deleted = db.deleted_songs()?;
        assert_eq!(deleted.iter().map(|s| s.song_id).collect::<Vec<_>>(), [gone]);
        db.restore_song(deleted[0].id)?;
        assert_eq!(db.song(gone)?.map(|s| s.ccli), Some("22025".into()));
        assert_eq!((rows(&db)?, db.song_use_counts()?.get(&gone)), (after, None));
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
        let both = Item::Passage { bible_id, book, chapter, verse_start, verse_end, label, second_bible_id: Some(4), more: vec![] };
        let json = serde_json::to_string(&both).unwrap();
        assert!(json.ends_with(r#""label":"John 3:16","second_bible_id":4}"#), "{json}");
        assert_eq!(serde_json::from_str::<Item>(&json).unwrap(), both);
    }

    #[test]
    fn passage_parts_json() {
        // Written only when there are any: an older row and what is written for it stay byte for byte the same, which
        // `passage_second_translation_json` checks too.
        let list = r#"{"kind":"passage","bible_id":1,"book":43,"chapter":3,"verse_start":36,"verse_end":4294967295,"label":"John 3:36–4:2","more":[[4,1,2]]}"#;
        let item: Item = serde_json::from_str(list).unwrap();
        assert_eq!(serde_json::to_string(&item).unwrap(), list);
        assert_eq!(item.reference().unwrap().more, [(4, 1, 2)]);
        // A package says anything: a million chapters are never read.
        let wild = list.replace("[4,1,2]", "[4,1,2],[4000000,1,2]");
        let item: Item = serde_json::from_str(&wild).unwrap();
        assert_eq!(item.reference().unwrap().more, []);
        assert_eq!(Item::Header { title: "x".into() }.reference(), None);
    }

    #[test]
    fn a_passages_verses_leave_out_those_between_its_parts() -> Result<()> {
        let db = Db::open_in_memory()?;
        let verse = |chapter, verse| Verse { book: 43, chapter, verse, last: verse, text: "x".into() };
        let bible = ParsedBible {
            name: "T".into(),
            copyright: String::new(),
            books: vec![Book { number: 43, name: "John".into() }],
            verses: [3, 4, 5].iter().flat_map(|&c| (1..=5).map(move |v| verse(c, v))).collect(),
        };
        let id = db.import_bible(&bible)?;
        let of = |input: &str| {
            let r = crate::bible::parse_reference(input, &bible.books).unwrap();
            db.passage_verses(id, &r).unwrap().iter().map(|v| v.chapter * 10 + v.verse).collect::<Vec<_>>()
        };
        assert_eq!(of("john 4"), [41, 42, 43, 44, 45]);
        assert_eq!(of("john 4:3"), [41, 42, 43, 44, 45]);
        assert_eq!(of("john 3:2,4"), [31, 32, 34, 35]);
        assert_eq!(of("john 3:2; 5:4"), [31, 32, 54, 55]);
        assert_eq!(of("john 3:4-5:1, 3"), [31, 32, 33, 34, 35, 41, 42, 43, 44, 45, 51, 53, 54, 55]);
        Ok(())
    }

    #[test]
    fn verse_search() -> Result<()> {
        let db = Db::open_in_memory()?;
        let mut b = bible("KJV", 2, 3, "x");
        b.verses.push(Verse { book: 1, chapter: 2, verse: 4, last: 4, text: "For God so LOVED the world".into() });
        b.verses.push(Verse { book: 1, chapter: 1, verse: 4, last: 4, text: "the world was loved by God".into() });
        b.verses.push(Verse { book: 1, chapter: 1, verse: 5, last: 5, text: "100% of the_world".into() });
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
        // A limit keeps the first of the same order, blank query too.
        assert_eq!(titles(db.search_songs_up_to("holy", 3)?), ["Holy Spirit", "holy, holy, holy", "Is He holy"]);
        assert_eq!(titles(db.search_songs_up_to("", 2)?), titles(db.search_songs("")?)[..2]);
        // The list's rows (ids 1–8 as saved above): a title equal to another but for case sorts after it by id.
        db.save_song(&Song { title: "above".into(), lyrics: "holy ground".into(), ..Default::default() })?;
        let ids = |query: &str| -> Result<Vec<i64>> {
            Ok(db.search_song_heads(query, usize::MAX)?.into_iter().map(|h| h.id).collect())
        };
        assert_eq!(ids("holy")?, [7, 8, 6, 4, 3, 5, 2, 9, 1]);
        assert_eq!(ids("")?, [2, 9, 4, 7, 8, 6, 3, 5, 1]);
        assert_eq!(ids("lord holy")?, [2]);
        assert!(ids("!")?.is_empty());
        assert_eq!(db.search_song_heads("holy", 2)?.into_iter().map(|h| h.id).collect::<Vec<_>>(), [7, 8]);
        let mighty = &db.search_song_heads("mighty", 1)?[0];
        assert_eq!(mighty.tag_list().collect::<Vec<_>>(), ["Holy week"]);
        Ok(())
    }

    /// The lyrics' ranks: the words in a row, then scattered; only those rows carry `in_lyrics`.
    #[test]
    fn a_phrase_in_the_lyrics_comes_before_scattered_words() -> Result<()> {
        let db = Db::open_in_memory()?;
        db.add_songs(&[
            song("Alpha", "great is the morning\nand a great evening"),
            song("Beta", "a [G]great mor[D]ning\ncomes"),
            song("Great Morning", "la"),
            Song { author: "Morning Great".into(), ..song("Zeta", "great morning") },
        ])?;
        let found = |query: &str| -> Result<Vec<(String, bool)>> {
            Ok(db.search_song_heads(query, 9)?.into_iter().map(|h| (h.title, h.in_lyrics)).collect())
        };
        let titles = [("Great Morning", false), ("Zeta", false), ("Beta", true), ("Alpha", true)];
        assert_eq!(found(" great  morn")?, titles.map(|(t, l)| (t.to_string(), l)));
        // Quotes in what was typed are no FTS syntax in the phrase either; a blank search finds nothing by lyrics.
        assert_eq!(found("\"great \"morn")?, titles.map(|(t, l)| (t.to_string(), l)));
        assert!(found("")?.iter().all(|(_, in_lyrics)| !in_lyrics));
        Ok(())
    }

    #[test]
    fn close_songs_for_a_search_that_finds_none() -> Result<()> {
        let dir = crate::package::TempDir::new("db-test-close-songs")?;
        let db = Db::open(&dir.join("library.db"))?;
        let grace = "Amazing grace how sweet the sound\nThat saved a wretch like me\nThrough many dangers toils and snares";
        let ids = [
            db.save_song(&song("Amazing Grace", grace))?,
            db.save_song(&song("Hosanna", "Hosanna in the highest"))?,
            db.save_song(&song("Panginoon", "Nagpupuri kami sa iyo, alabanza"))?,
            db.save_song(&song("은혜", "할렐루야 주를 찬양"))?,
        ];
        let reader = Db::open_read_only(&dir.join("library.db"))?;
        let close = |query: &str| -> Result<Vec<i64>> {
            let (found, close) = db.find_songs(query, 50)?;
            assert_eq!(reader.find_songs(query, 50)?, (found.clone(), close), "{query}");
            assert_eq!(close, !found.is_empty(), "{query}");
            Ok(found.into_iter().map(|h| h.id).collect())
        };
        for (query, ix) in [
            ("amazng grace", 0), ("savd a wretch", 0), ("a wretch like you", 0), ("thru many dangers", 0),
            ("hosana", 1), ("hosnana", 1), ("panginon", 2), ("nagpupri", 2), ("alabansa", 2), ("은헤", 3), ("할렐루아", 3),
        ] {
            assert_eq!(close(query)?, [ids[ix]], "{query}");
        }
        for query in ["zebra", "qqq", "amazng zebra", "a qqq www like", "!", "\"", &"x".repeat(5000)] {
            assert!(close(query)?.is_empty(), "{query}");
        }
        assert_eq!(close(&"amazng ".repeat(500))?, [ids[0]]);
        // A search that finds something is never a close one.
        let (found, is_close) = db.find_songs("wretch", 50)?;
        assert_eq!((found[0].id, found[0].in_lyrics, is_close), (ids[0], true, false));
        assert!(db.close_song_heads("savd a wretch", 9)?[0].in_lyrics && !db.close_song_heads("amazng", 9)?[0].in_lyrics);
        assert_eq!(db.close_song_heads("savd a wretch", 0)?, []);
        // A deleted song is not close to anything, and a misspelling put right is no known word any more.
        db.delete_song(ids[1])?;
        assert!(close("hosana")?.is_empty());
        let wrong = db.save_song(&song("Bleesed", ""))?;
        db.save_song(&Song { id: wrong, ..song("Blessed", "") })?;
        assert_eq!(close("bleesed")?, [wrong]);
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
    fn settings_upsert() -> Result<()> {
        let db = Db::open_in_memory()?;
        assert_eq!(db.setting("theme")?, None);
        db.set_setting("theme", "dark")?;
        db.set_setting("theme", "light")?;
        assert_eq!(db.setting("theme")?.as_deref(), Some("light"));
        Ok(())
    }

    /// An update that fails part way, in any of its migrations, leaves the library as it was, whatever version that
    /// is, and runs again at the next open.
    #[test]
    fn a_failed_migration_leaves_the_library_as_it_was() -> Result<()> {
        let dir = crate::package::TempDir::new("db-test-failed-migration")?;
        let schema = |db: &Db| -> Result<(i32, Vec<String>)> {
            let mut stmt = db.conn.prepare("SELECT sql FROM sqlite_schema WHERE sql IS NOT NULL ORDER BY name")?;
            let sql = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            Ok((db.schema_version()?, sql))
        };
        for (from, fails) in (1..SCHEMA_VERSION).flat_map(|from| (from..SCHEMA_VERSION).map(move |fails| (from, fails))) {
            let path = dir.join(format!("v{from}-{fails}.db"));
            let db = Db::open_at_version(&path, from)?;
            db.add_songs_v1(&[song("Amazing Grace", "how sweet the sound")])?;
            let before = schema(&db)?;
            let mut migrations = MIGRATIONS;
            let broken = format!("{}\nSELECT no_such_function();", migrations[fails as usize - 1].1);
            migrations[fails as usize - 1].1 = &broken;
            assert!(migrate(&db.conn, &migrations).is_err());
            assert_eq!(schema(&db)?, before, "from {from}, migration to {} fails", fails + 1);
            drop(db);
            let db = Db::open(&path)?;
            assert_eq!(titles(db.search_songs("grace")?), ["Amazing Grace"]);
        }
        Ok(())
    }

    /// The blank search reads `songs_by_title` alone: a column added to `HEAD_COLUMNS` and not to the index (a new
    /// migration) brings back the sort and the read of every song's row.
    #[test]
    fn the_blank_song_search_reads_only_its_index() -> Result<()> {
        let db = Db::open_in_memory()?;
        let sql = format!("EXPLAIN QUERY PLAN SELECT {HEAD_COLUMNS} FROM songs ORDER BY title COLLATE NOCASE, id LIMIT 9");
        let plan: Vec<String> = db.conn.prepare(&sql)?.query_map([], |r| r.get(3))?.collect::<rusqlite::Result<_>>()?;
        assert_eq!(plan, ["SCAN songs USING COVERING INDEX songs_by_title"]);
        Ok(())
    }

    /// A row the old song index kept for a song that is gone does not come through the migration: the next new song
    /// takes that id and would be found by the gone song's words.
    #[test]
    fn a_migration_drops_index_rows_of_songs_that_are_gone() -> Result<()> {
        let dir = crate::package::TempDir::new("db-test-leftover-index-row")?;
        let path = dir.join("library.db");
        let old = Db::open_at_version(&path, 1)?;
        let id = old.add_songs_v1(&[song("Amazing Grace", "how sweet the sound")])?[0];
        old.conn.execute("INSERT INTO songs_fts (rowid, title, lyrics) VALUES (?1, 'Ghost', 'phantom words')", [id + 1])?;
        drop(old);
        let db = Db::open(&path)?;
        assert_eq!(db.save_song(&song("Holy Holy", "lord god almighty"))?, id + 1);
        assert!(db.search_songs("phantom")?.is_empty());
        assert_eq!(titles(db.search_songs("almighty")?), ["Holy Holy"]);
        Ok(())
    }

    /// A backup and a service package made from a library at the first schema restore and import into this version:
    /// the restored library migrates when the app opens it at its next start.
    #[test]
    fn old_backups_restore_and_their_services_export() -> Result<()> {
        use crate::backup::{Snapshot, apply_staged, unpack};
        let dir = crate::package::TempDir::new("db-test-old-backup")?;
        let old = Db::open_at_version(&dir.join("old/library.db"), 1)?;
        let id = old.add_songs_v1(&[song("Old Hymn", "[G]grace upon grace")])?[0];
        let service = old.create_service("Sunday")?;
        old.save_service_items(service, &[ServiceItem::new(Item::song(id, "Old Hymn".into()))])?;
        let zip = dir.join("backup.zip");
        Snapshot::take(&old)?.write_zip(&zip)?;
        drop(old);

        let live = dir.join("live/library.db");
        let db = Db::open(&live)?;
        let unpacked = unpack(&zip, &dir.join("live"), db.schema_version()?)?;
        assert_eq!(unpacked.songs, 1);
        unpacked.stage()?;
        drop(db);
        assert!(apply_staged(&live)?.is_some());
        let db = Db::open(&live)?;
        assert_eq!((db.schema_version()?, titles(db.search_songs("grac")?)), (SCHEMA_VERSION, vec!["Old Hymn".into()]));

        let package = dir.join("Sunday.wbservice");
        crate::package::pack(&db, service)?.write(&package)?;
        let new = Db::open(&dir.join("new/library.db"))?;
        crate::package::import(&new, &crate::package::read(&package)?, "Sunday")?;
        assert_eq!(titles(new.search_songs("old hymn")?), ["Old Hymn"]);
        drop((db, new));
        Ok(())
    }

    #[test]
    fn refuses_a_newer_library_without_touching_it() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("worship-badi-newer-test-{}", std::process::id()));
        let path = dir.join("library.db");
        std::fs::create_dir_all(&dir)?;
        // A rollback journal, as in a backup's copy: switching it to WAL before the check would change the file.
        let newer = format!("CREATE TABLE songs (id INTEGER PRIMARY KEY); PRAGMA user_version = {};", SCHEMA_VERSION + 1);
        Connection::open(&path)?.execute_batch(&newer)?;
        let before = std::fs::read(&path)?;
        let err = Db::open(&path).err().expect("refused");
        assert!(matches!(err.downcast_ref::<NewerLibrary>(), Some(NewerLibrary(v)) if *v == SCHEMA_VERSION + 1), "{err:#}");
        assert_eq!(std::fs::read(&path)?, before);
        std::fs::remove_dir_all(dir)?;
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
        // NORMAL (1) with WAL; sorts in memory (2).
        let pragma = |name: &str| db.conn.pragma_query_value(None, name, |r| r.get::<_, i64>(0));
        assert_eq!((pragma("synchronous")?, pragma("temp_store")?, pragma("cache_size")?), (1, 2, -16384));
        drop(db);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
    #[test]
    fn a_write_waits_for_an_import_on_another_connection() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("worship-badi-two-writers-{}", std::process::id()));
        let path = dir.join("library.db");
        let db = Db::open(&path)?;
        let keep = db.save_song(&song("Keep", "a"))?;
        let gone = db.save_song(&song("Gone", "b"))?;
        // An import's connection holds the write lock a while, as a Bible import does on its thread.
        let (locked, unlock) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
        let import = std::thread::spawn(move || -> Result<()> {
            let other = Db::open(&path)?;
            let tx = write_tx(&other.conn)?;
            tx.execute("INSERT INTO settings (key, value) VALUES ('import', 'x')", [])?;
            locked.0.send(())?;
            unlock.1.recv()?;
            std::thread::sleep(std::time::Duration::from_millis(100));
            tx.commit()?;
            Ok(())
        });
        locked.1.recv()?;
        unlock.0.send(())?;
        // Reads, then writes: deferred, it failed with "database is locked" once the import committed.
        let started = std::time::Instant::now();
        db.merge_songs(keep, &[gone], true)?;
        assert!(started.elapsed() >= std::time::Duration::from_millis(50));
        import.join().expect("the import thread")?;
        assert_eq!(db.setting("import")?.as_deref(), Some("x"));
        assert!(db.song(gone)?.is_none());
        drop(db);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn theme_json_round_trip() -> Result<()> {
        let db = Db::open_in_memory()?;
        let theme = Theme {
            name: "Custom".into(),
            font_family: "Georgia".into(),
            italic: true,
            one_size: true,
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
    fn import_media_takes_a_locked_file() -> Result<()> {
        // A Mac's Finder lock (`uchg`), which a FAT stick's read-only bit also reads as; `chflags` is the Mac's.
        if !crate::platform::MAC_CONVENTIONS {
            return Ok(());
        }
        let chflags = |flag: &str, path: &Path| std::process::Command::new("chflags").arg(flag).arg(path).status();
        let db = Db::open_in_memory()?;
        let src_dir = std::env::temp_dir().join(format!("worship-badi-locked-{}", std::process::id()));
        std::fs::create_dir_all(&src_dir)?;
        let src = src_dir.join("locked.mp4");
        std::fs::write(&src, b"frames")?;
        assert!(chflags("uchg", &src)?.success());
        let imported = (|| -> Result<()> {
            let copy = import_media(&db.media_dir(), &src)?;
            assert_eq!(std::fs::read(&copy)?, b"frames");
            assert!(!std::fs::metadata(&copy)?.permissions().readonly());
            // Nothing beside it, and an ordinary file the library can rename and delete.
            assert_eq!(std::fs::read_dir(db.media_dir())?.count(), 1);
            let moved = copy.with_file_name("moved.mp4");
            std::fs::rename(&copy, &moved)?;
            std::fs::remove_file(&moved)?;
            Ok(())
        })();
        // Unlocked whatever happened, so the folders can go.
        for entry in std::fs::read_dir(db.media_dir())?.chain(std::fs::read_dir(&src_dir)?) {
            chflags("nouchg", &entry?.path())?;
        }
        std::fs::remove_dir_all(db.media_dir())?;
        std::fs::remove_dir_all(src_dir)?;
        imported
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
        // A read-only source gives a copy the library can change and delete; nothing else is left in the folder.
        let mut read_only = std::fs::metadata(&src)?.permissions();
        read_only.set_readonly(true);
        std::fs::set_permissions(&src, read_only)?;
        let c = import_media(&db.media_dir(), &src)?;
        assert!(!std::fs::metadata(&c)?.permissions().readonly());
        assert_eq!(std::fs::read_dir(db.media_dir())?.count(), 3);
        let mut writable = std::fs::metadata(&src)?.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        writable.set_readonly(false);
        std::fs::set_permissions(&src, writable)?;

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
