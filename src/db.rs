//! SQLite library: songs, imported bibles, settings.
use crate::bible::{Book, ParsedBible, Verse};
use anyhow::Result;
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    /// 0 = not yet saved.
    pub id: i64,
    pub title: String,
    pub author: String,
    pub lyrics: String,
}

pub struct Db {
    conn: rusqlite::Connection,
}

impl Db {
    pub fn open(path: &Path) -> Result<Db> { todo!("{path:?}") }
    pub fn open_in_memory() -> Result<Db> { todo!() }
    /// Case-insensitive match on title or lyrics; empty query = all. Sorted by title.
    pub fn search_songs(&self, query: &str) -> Result<Vec<Song>> { todo!("{query}") }
    /// Insert when id == 0, else update. Returns the id.
    pub fn save_song(&self, song: &Song) -> Result<i64> { todo!("{song:?}") }
    pub fn delete_song(&self, id: i64) -> Result<()> { todo!("{id}") }
    /// Replaces any bible with the same name. Returns its id.
    pub fn import_bible(&self, bible: &ParsedBible) -> Result<i64> { todo!("{bible:?}") }
    /// (id, name) sorted by name.
    pub fn bibles(&self) -> Result<Vec<(i64, String)>> { todo!() }
    pub fn delete_bible(&self, id: i64) -> Result<()> { todo!("{id}") }
    pub fn books(&self, bible: i64) -> Result<Vec<Book>> { todo!("{bible}") }
    pub fn chapter_count(&self, bible: i64, book: u32) -> Result<u32> { todo!("{bible}{book}") }
    pub fn verses(&self, bible: i64, book: u32, chapter: u32) -> Result<Vec<Verse>> { todo!("{bible}{book}{chapter}") }
    pub fn setting(&self, key: &str) -> Result<Option<String>> { todo!("{key}") }
    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> { todo!("{key}{value}") }
}
