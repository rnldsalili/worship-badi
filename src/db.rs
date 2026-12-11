//! SQLite library: songs, imported bibles, settings.
use crate::bible::{Book, ParsedBible, Verse};
use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq)]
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
}

pub struct Db {
    conn: rusqlite::Connection,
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

/// `%`, `_` and `\` taken literally in `LIKE ... ESCAPE '\'`.
fn like_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

impl Db {
    pub fn open(path: &Path) -> Result<Db> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        Self::init(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Db> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Db> {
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
        Ok(Db { conn })
    }

    /// Case-insensitive match on title, author or lyrics; empty query = all. Ranked: title starts
    /// with the query, title contains it, author contains it, lyrics only; then by title.
    pub fn search_songs(&self, query: &str) -> Result<Vec<Song>> {
        let escaped = like_escape(query);
        let mut stmt = self.conn.prepare(
            "SELECT id, title, author, lyrics, arrangement, copyright, ccli FROM songs
             WHERE title LIKE ?1 ESCAPE '\\' OR author LIKE ?1 ESCAPE '\\' OR lyrics LIKE ?1 ESCAPE '\\'
             ORDER BY CASE
                 WHEN title LIKE ?2 ESCAPE '\\' THEN 0
                 WHEN title LIKE ?1 ESCAPE '\\' THEN 1
                 WHEN author LIKE ?1 ESCAPE '\\' THEN 2
                 ELSE 3
             END, title COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([format!("%{escaped}%"), format!("{escaped}%")], |r| {
            Ok(Song {
                id: r.get(0)?,
                title: r.get(1)?,
                author: r.get(2)?,
                lyrics: r.get(3)?,
                arrangement: r.get(4)?,
                copyright: r.get(5)?,
                ccli: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Insert when id == 0, else update. Returns the id.
    pub fn save_song(&self, song: &Song) -> Result<i64> {
        let title = song.title.trim();
        if title.is_empty() {
            bail!("song title must not be empty");
        }
        if song.id == 0 {
            self.conn.execute(
                "INSERT INTO songs (title, author, lyrics, arrangement, copyright, ccli)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![title, song.author, song.lyrics, song.arrangement, song.copyright, song.ccli],
            )?;
            return Ok(self.conn.last_insert_rowid());
        }
        let n = self.conn.execute(
            "UPDATE songs SET title = ?1, author = ?2, lyrics = ?3, arrangement = ?4, copyright = ?5, ccli = ?6
             WHERE id = ?7",
            params![title, song.author, song.lyrics, song.arrangement, song.copyright, song.ccli, song.id],
        )?;
        if n == 0 {
            bail!("song {} not found", song.id);
        }
        Ok(song.id)
    }

    pub fn delete_song(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM songs WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Replaces any bible with the same name. Returns its id.
    pub fn import_bible(&self, bible: &ParsedBible) -> Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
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
        self.conn.execute("DELETE FROM bibles WHERE id = ?1", [id])?;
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

    /// Verses containing every word of `query` (case-insensitive), in canonical order.
    pub fn search_verses(&self, bible: i64, query: &str, limit: usize) -> Result<Vec<Verse>> {
        let words: Vec<String> = query.split_whitespace().map(|w| format!("%{}%", like_escape(w))).collect();
        if words.is_empty() {
            return Ok(vec![]);
        }
        // Verses containing the exact phrase come first, then the rest in Bible order.
        let phrase = format!("%{}%", like_escape(&query.split_whitespace().collect::<Vec<_>>().join(" ")));
        let sql = format!(
            "SELECT book, chapter, verse, text FROM verses WHERE bible_id = ? AND {}
             ORDER BY text LIKE ? ESCAPE '\\' DESC, book, chapter, verse LIMIT ?",
            vec!["text LIKE ? ESCAPE '\\'"; words.len()].join(" AND ")
        );
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut args: Vec<&dyn rusqlite::ToSql> = vec![&bible];
        args.extend(words.iter().map(|w| w as &dyn rusqlite::ToSql));
        args.push(&phrase);
        args.push(&limit);
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(&*args, |r| {
            Ok(Verse { book: r.get(0)?, chapter: r.get(1)?, verse: r.get(2)?, text: r.get(3)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
        // `%` and `_` are literal, not wildcards.
        assert_eq!(titles(db.search_songs("%")?), ["Blessed 100%"]);
        assert_eq!(titles(db.search_songs("t_i")?), ["Blessed 100%"]);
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

        assert_eq!(db.books(kjv)?.iter().map(|b| b.number).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(db.chapter_count(kjv, 1)?, 3);
        assert_eq!(db.chapter_count(kjv, 40)?, 0);
        let vs = db.verses(kjv, 2, 3)?;
        assert_eq!(vs.iter().map(|v| v.verse).collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert_eq!(vs[0], Verse { book: 2, chapter: 3, verse: 1, text: "new 2:3:1".into() });

        db.delete_bible(kjv)?;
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
        assert_eq!(version, 2);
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
        assert_eq!(version, 2);
        Ok(())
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
        // `%` and `_` are literal.
        assert_eq!(refs("%", 10)?, [(1, 1, 5)]);
        assert_eq!(refs("e_w", 10)?, [(1, 1, 5)]);
        // Ordered by book, chapter, verse even though imported in reverse.
        assert_eq!(refs("x", 3)?, [(1, 1, 1), (1, 1, 2), (1, 1, 3)]);
        assert_eq!(refs("x", 100)?.len(), 12);
        assert!(refs("", 10)?.is_empty());
        assert!(refs(" \t ", 10)?.is_empty());
        assert!(db.search_verses(id + 1, "god", 10)?.is_empty());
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
}
