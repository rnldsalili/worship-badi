//! A song the Inbox brought may get its file's newer words without a question, but only while nobody has edited it here.
use crate::db::{Db, OtherWords, Song, song_key};
use crate::duplicates::Here;
use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// The most songs remembered, the latest.
const KEEP_BROUGHT: usize = 3000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Brought {
    /// The song here.
    id: i64,
    /// Its file's name; empty once that has left the folder.
    file: String,
    /// What the file said, as `print`s of the `fields`.
    prints: Vec<u32>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Came {
    pub added: Vec<String>,
    /// Songs here that got the file's words.
    pub changed: Vec<(i64, String)>,
    /// Some are for the operator to decide on.
    pub left: bool,
}

enum Step {
    Add,
    Change(i64),
    /// Here as the file has it.
    Same(i64),
}

/// What `Db::change_words` takes from an import where it says something.
fn fields(song: &Song) -> [String; 12] {
    let tempo = if song.tempo == 0 { String::new() } else { song.tempo.to_string() };
    let texts = [
        &song.title, &song.lyrics, &song.author, &song.copyright, &song.ccli, &song.arrangement, &song.key, &song.songbook,
        &song.songbook_number, &song.alt_title, &song.translation, &tempo,
    ];
    texts.map(|text| text.trim().to_string())
}

/// FNV-1a: the same in every build, unlike std's hasher. 0: empty.
fn print(text: &str) -> u32 {
    if text.is_empty() { 0 } else { text.bytes().fold(0x811c_9dc5, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193)) }
}

fn load(db: &Db) -> Vec<Brought> {
    db.setting("inbox_brought").ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save(db: &Db, brought: &[Brought]) -> Result<()> {
    let brought = &brought[brought.len().saturating_sub(KEEP_BROUGHT)..];
    db.set_setting("inbox_brought", &serde_json::to_string(brought)?)
}

fn record(brought: &mut Vec<Brought>, id: i64, file: &str, song: &Song) {
    let before = brought.iter().position(|b| b.id == id).map(|ix| brought.remove(ix).prints).unwrap_or_default();
    let mut prints = fields(song).map(|theirs| print(&theirs));
    for (print, before) in prints.iter_mut().zip(before).filter(|(print, _)| **print == 0) {
        // It kept what an earlier file said.
        *print = before;
    }
    brought.push(Brought { id, file: file.into(), prints: prints.into() });
}

/// `song` brings nothing that `mine` doesn't have.
fn same(mine: &Song, song: &Song) -> bool {
    fields(mine).iter().zip(&fields(song)).all(|(mine, theirs)| theirs.is_empty() || mine == theirs)
}

/// Nothing that `song` would replace in `mine` was written here.
fn untouched(brought: &Brought, mine: &Song, song: &Song) -> bool {
    let (mine, theirs) = (fields(mine), fields(song));
    let mut each = mine.iter().zip(&theirs).enumerate();
    each.all(|(ix, (mine, theirs))| theirs.is_empty() || mine == theirs || brought.prints.get(ix) == Some(&print(mine)))
}

/// The one of `ids` whose words are most like those of `song`, whatever its title is; None if none are alike.
fn likeliest(db: &Db, ids: &[i64], song: &Song) -> Result<Option<i64>> {
    let mut here = Here::new(std::slice::from_ref(song));
    for mine in db.songs(ids)?.into_values() {
        here.add(mine.id, &song.title, &mine.ccli, &mine.lyrics);
    }
    Ok(here.other_words(song).map(|(id, _)| id))
}

/// Puts the songs of the file named `file` into the library, all or none. `names`: the files in the folder now. None, with
/// nothing done: song `editing` would get other words under the operator's hands.
pub fn take(db: &Db, file: &str, names: &HashSet<String>, songs: &[Song], editing: Option<i64>) -> Result<Option<Came>> {
    db.in_transaction(|| {
        let mut brought = load(db);
        let (new, other) = db.sort_songs(songs)?;
        let keys = db.song_keys()?;
        let (mut steps, mut came) = (vec![], Came::default());
        for song in songs {
            let new = new.iter().any(|n| std::ptr::eq(*n, song));
            let here = keys.get(&song_key(&song.title, &song.lyrics)).copied();
            // By its file, under whatever title: the one it was sent as before, or one that left as this one came.
            let sent_as = |gone: bool| {
                let was = |b: &&Brought| if gone { !b.file.is_empty() && !names.contains(&b.file) } else { b.file == file };
                let ids: Vec<i64> = brought.iter().filter(was).map(|b| b.id).collect();
                if songs.len() == 1 && !ids.is_empty() { likeliest(db, &ids, song) } else { Ok(None) }
            };
            let by_title = || other.iter().find(|o| o.song == *song).map(|o| o.id);
            let mut id = sent_as(false)?.or(here).or_else(by_title);
            if id.is_none() && new {
                id = sent_as(true)?;
            }
            let Some(id) = id else {
                if new {
                    steps.push((Step::Add, song));
                }
                continue;
            };
            let mine = db.song(id)?.context("the song is gone")?;
            let asks = OtherWords::new(&mine, song);
            if same(&mine, song) {
                steps.push((Step::Same(id), song));
            } else if brought.iter().any(|b| b.id == id && untouched(b, &mine, song))
                && !(asks.loses_chords || asks.check_order || asks.check_translation)
            {
                if editing == Some(id) {
                    return Ok(None);
                }
                steps.push((Step::Change(id), song));
            } else {
                came.left |= here.is_none();
            }
        }
        for (step, song) in steps {
            let id = match step {
                Step::Add => {
                    came.added.push(song.title.clone());
                    db.add_song(song)?
                }
                Step::Change(id) => {
                    db.change_words(id, song)?;
                    came.changed.push((id, song.title.clone()));
                    id
                }
                Step::Same(id) => id,
            };
            record(&mut brought, id, file, song);
        }
        save(db, &brought)?;
        Ok(Some(came))
    })
}

/// After the operator imported the file named `file`: those of its songs that are here with its words.
pub fn note(db: &Db, file: &str, songs: &[Song]) -> Result<()> {
    db.in_transaction(|| {
        let (mut brought, keys) = (load(db), db.song_keys()?);
        for song in songs {
            let Some(&id) = keys.get(&song_key(&song.title, &song.lyrics)) else { continue };
            if db.song(id)?.is_some_and(|mine| same(&mine, song)) {
                record(&mut brought, id, file, song);
            }
        }
        save(db, &brought)
    })
}

/// Files that left the folder: only one that comes as they go may be theirs under another name.
pub fn forget_gone(db: &Db, names: &HashSet<String>) -> Result<()> {
    let gone = |b: &Brought| !b.file.is_empty() && !names.contains(&b.file);
    if !load(db).iter().any(gone) {
        return Ok(());
    }
    db.in_transaction(|| {
        let mut brought = load(db);
        brought.iter_mut().filter(|b| gone(b)).for_each(|b| b.file.clear());
        save(db, &brought)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORDS: &str = "[Verse 1]\nLantern in the window burning low\nLight the road for every weary soul\n\
        [Chorus]\nShine on shine on till the morning comes";

    fn song(title: &str, lyrics: &str) -> Song {
        Song { title: title.into(), lyrics: lyrics.into(), ..Song::default() }
    }

    fn send(db: &Db, file: &str, there: &[&str], song: &Song) -> Result<Came> {
        let names = there.iter().map(|n| n.to_string()).collect();
        let came = take(db, file, &names, std::slice::from_ref(song), None)?.context("in the editor")?;
        forget_gone(db, &names)?;
        Ok(came)
    }

    fn only(db: &Db) -> Result<Song> {
        let mut all = db.search_songs("")?;
        assert_eq!(all.len(), 1, "{:?}", all.iter().map(|s| &s.title).collect::<Vec<_>>());
        Ok(all.remove(0))
    }

    #[test]
    fn a_corrected_song_gets_its_words_until_someone_edits_it_here() -> Result<()> {
        let db = Db::open_in_memory()?;
        let there = ["Lantern.xml"];
        assert_eq!(send(&db, there[0], &there, &song("Lantern", WORDS))?.added, ["Lantern"]);
        let mut mine = only(&db)?;
        (mine.key, mine.notes, mine.max_lines) = ("G".into(), "slowly".into(), Some(2));
        db.save_song(&mine)?;
        let fixed = WORDS.replace("weary", "tired");
        let came = send(&db, there[0], &there, &song("Lantern", &fixed))?;
        assert_eq!(came, Came { changed: vec![(mine.id, "Lantern".into())], ..Came::default() });
        let now = only(&db)?;
        assert_eq!((now.id, &now.lyrics, now.key.as_str(), now.max_lines), (mine.id, &fixed, "G", Some(2)));
        assert_eq!(db.deleted_songs()?.len(), 1, "the old words can come back");
        assert_eq!(send(&db, there[0], &there, &song("Lantern", &fixed))?, Came::default(), "sent again as it is");

        db.save_song(&Song { lyrics: fixed.replace("morning", "Morning"), ..now })?;
        let came = send(&db, there[0], &there, &song("Lantern", WORDS))?;
        assert_eq!(came, Came { left: true, ..Came::default() });
        assert!(only(&db)?.lyrics.contains("Morning"));
        Ok(())
    }

    #[test]
    fn an_order_or_author_written_here_is_not_replaced_without_asking() -> Result<()> {
        let db = Db::open_in_memory()?;
        let sent = Song { arrangement: "V1 C".into(), author: "J. Doe".into(), ..song("Lantern", WORDS) };
        send(&db, "a.xml", &["a.xml"], &sent)?;
        let credited = Song { author: "Jane Doe".into(), ..sent.clone() };
        assert_eq!(send(&db, "a.xml", &["a.xml"], &credited)?.changed.len(), 1, "only the writer was corrected");
        assert_eq!(only(&db)?.author, "Jane Doe");
        db.save_song(&Song { arrangement: "C V1 C".into(), ..only(&db)? })?;
        let fixed = Song { lyrics: WORDS.replace("weary", "tired"), ..credited };
        assert!(send(&db, "a.xml", &["a.xml"], &fixed)?.left);
        // A file without an order takes none away.
        assert_eq!(send(&db, "a.xml", &["a.xml"], &Song { arrangement: String::new(), ..fixed })?.changed.len(), 1);
        assert_eq!(only(&db)?.arrangement, "C V1 C");
        Ok(())
    }

    #[test]
    fn what_the_question_would_warn_about_is_asked() -> Result<()> {
        let db = Db::open_in_memory()?;
        send(&db, "a.xml", &["a.xml"], &Song { arrangement: "V1 C".into(), ..song("Lantern", WORDS) })?;
        let longer = song("Lantern", &format!("{WORDS}\n[Verse 2]\nLight the road"));
        assert!(send(&db, "a.xml", &["a.xml"], &longer)?.left, "the order here leaves the new verse out");
        Ok(())
    }

    #[test]
    fn a_song_the_inbox_did_not_bring_is_left() -> Result<()> {
        let db = Db::open_in_memory()?;
        db.save_song(&song("Lantern", WORDS))?;
        let fixed = song("Lantern", &WORDS.replace("weary", "tired"));
        assert_eq!(send(&db, "a.xml", &["a.xml"], &fixed)?, Came { left: true, ..Came::default() });
        // The operator's answer to the question, *Use the new words*, then a second correction.
        let (_, other) = db.add_songs(std::slice::from_ref(&fixed))?;
        db.add_other_words(&other, crate::db::Words::New)?;
        note(&db, "a.xml", &[fixed])?;
        assert_eq!(send(&db, "a.xml", &["a.xml"], &song("Lantern", WORDS))?.changed.len(), 1);
        Ok(())
    }

    #[test]
    fn a_corrected_title_renames_the_song() -> Result<()> {
        let db = Db::open_in_memory()?;
        send(&db, "Lantren.xml", &["Lantren.xml"], &song("Lantren", WORDS))?;
        let id = only(&db)?.id;
        // Worship Badi Tools: a file of the new name, and the old one goes.
        send(&db, "lantern.xml", &["lantern.xml"], &song("lantern", &WORDS.replace("weary", "tired")))?;
        assert_eq!((only(&db)?.id, only(&db)?.title.as_str()), (id, "lantern"));
        // Capitals alone, in the same file.
        assert_eq!(send(&db, "lantern.xml", &["lantern.xml"], &song("Lantern", WORDS))?.changed.len(), 1);
        assert_eq!(only(&db)?.title, "Lantern");
        // Renamed here: the operator's title stays, and the file is theirs to decide on.
        db.save_song(&Song { title: "The Lantern Song".into(), ..only(&db)? })?;
        assert!(send(&db, "Lantern.xml", &["Lantern.xml"], &song("Lanterns", WORDS))?.left);
        assert_eq!(only(&db)?.title, "The Lantern Song");
        Ok(())
    }

    #[test]
    fn another_version_is_a_song_of_its_own() -> Result<()> {
        let db = Db::open_in_memory()?;
        send(&db, "a.xml", &["a.xml"], &song("Lantern", WORDS))?;
        assert_eq!(send(&db, "b.xml", &["a.xml", "b.xml"], &song("Lantern (Live)", WORDS))?.added, ["Lantern (Live)"]);
        // Its file is gone since an earlier check.
        send(&db, "b.xml", &["b.xml"], &song("Lantern (Live)", WORDS))?;
        assert_eq!(send(&db, "c.xml", &["b.xml", "c.xml"], &song("Lantern (Acoustic)", WORDS))?.added.len(), 1);
        // The file's name used again for another song.
        assert_eq!(send(&db, "b.xml", &["b.xml"], &song("Lantern (Live)", "Quite another song with its own words"))?.added.len(), 1);
        assert_eq!(db.search_songs("")?.len(), 4);
        Ok(())
    }

    #[test]
    fn a_song_open_in_the_editor_waits() -> Result<()> {
        let db = Db::open_in_memory()?;
        let names = HashSet::from(["a.xml".to_string()]);
        send(&db, "a.xml", &["a.xml"], &song("Lantern", WORDS))?;
        let (id, fixed) = (only(&db)?.id, song("Lantern", &WORDS.replace("weary", "tired")));
        assert_eq!(take(&db, "a.xml", &names, std::slice::from_ref(&fixed), Some(id))?, None);
        assert_eq!(only(&db)?.lyrics, WORDS);
        assert_eq!(take(&db, "a.xml", &names, &[fixed], Some(id + 1))?.map(|c| c.changed.len()), Some(1));
        Ok(())
    }

    #[test]
    fn a_deleted_song_comes_back_only_with_a_new_file() -> Result<()> {
        let db = Db::open_in_memory()?;
        send(&db, "a.xml", &["a.xml"], &song("Lantern", WORDS))?;
        db.delete_song(only(&db)?.id)?;
        assert_eq!(send(&db, "a.xml", &["a.xml"], &song("Lantern", WORDS))?.added.len(), 1);
        Ok(())
    }
}
