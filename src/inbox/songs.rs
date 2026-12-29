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
    /// Its file's name.
    file: String,
    /// What the file said, as `print`s of the `fields`.
    prints: Vec<u32>,
}

/// The names of the folder's files. One that is missing has only left when it was seen here before, in this run: the
/// drive may not have been there, or a sync app may not have brought it yet.
#[derive(Clone, Default)]
pub struct Names {
    there: HashSet<String>,
    /// Left as those not yet imported came: one of these may be it, under another name.
    left: HashSet<String>,
    gone: HashSet<String>,
}

impl Names {
    /// A look found the files `there`. None at all is as if the folder couldn't be read: a drive's empty place.
    pub fn look(&mut self, there: HashSet<String>) {
        if there.is_empty() {
            return *self = Names::default();
        }
        self.left.extend(std::mem::take(&mut self.there));
        self.left.retain(|name| !there.contains(name) && !self.gone.contains(name));
        self.gone.retain(|name| !there.contains(name));
        self.there = there;
    }

    /// All that came are imported.
    pub fn settled(&mut self) {
        self.gone.extend(self.left.drain());
    }

    pub fn has_left(&self, name: &str) -> bool {
        self.left.contains(name) || self.gone.contains(name)
    }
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
    /// The song here.
    Change(Box<Song>),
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

/// Only for a song that the file added or changed; `mine`: as it was before. A field that stayed is as much the file's as
/// it was.
fn record(brought: &mut Vec<Brought>, id: i64, file: &str, mine: Option<&Song>, song: &Song) {
    let before = brought.iter().position(|b| b.id == id).map(|ix| brought.remove(ix).prints).unwrap_or_default();
    let (mine, theirs) = (mine.map(fields), fields(song));
    let stayed = |ix: usize| theirs[ix].is_empty() || mine.as_ref().is_some_and(|mine| mine[ix] == theirs[ix]);
    let print = |ix: usize| if stayed(ix) { before.get(ix).copied().unwrap_or(0) } else { print(&theirs[ix]) };
    brought.push(Brought { id, file: file.into(), prints: (0..theirs.len()).map(print).collect() });
}

/// Only its own file changes a song, or any once that has left the folder.
fn may_change(brought: &Brought, file: &str, names: &Names) -> bool {
    brought.file == file || names.has_left(&brought.file)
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

/// Those of `ids` whose words are like those of `song`, whatever their titles are.
fn alike(db: &Db, ids: &[i64], song: &Song) -> Result<Vec<i64>> {
    let alike = |mine: &Song| {
        let mut here = Here::new(std::slice::from_ref(song));
        here.add(mine.id, &song.title, &mine.ccli, &mine.lyrics);
        here.other_words(song).is_some()
    };
    Ok(db.songs(ids)?.into_values().filter(alike).map(|mine| mine.id).collect())
}

/// Puts the songs of the file named `file` into the library, all or none. None, with nothing done:
/// song `editing` would get other words under the operator's hands.
pub fn take(db: &Db, file: &str, names: &Names, songs: &[Song], editing: Option<i64>) -> Result<Option<Came>> {
    db.in_transaction(|| {
        let mut brought = load(db);
        let (new, other) = db.sort_songs(songs)?;
        let keys = db.song_keys(titles(songs))?;
        let (mut steps, mut came) = (vec![], Came::default());
        for song in songs {
            let new = new.iter().any(|n| std::ptr::eq(*n, song));
            let here = keys.get(&song_key(&song.title, &song.lyrics)).copied();
            // By its file, under whatever title: the one it was sent as before, or one that left as this one came.
            let sent_as = |left: bool| {
                let was = |b: &&Brought| if left { names.left.contains(&b.file) } else { b.file == file };
                let ids: Vec<i64> = brought.iter().filter(was).map(|b| b.id).collect();
                if songs.len() == 1 && !ids.is_empty() { alike(db, &ids, song) } else { Ok(vec![]) }
            };
            let by_title = || other.iter().find(|o| o.song == *song).map(|o| o.id);
            let mut sent = sent_as(false)?;
            let mut id = sent.first().copied().or(here).or_else(by_title);
            if id.is_none() && new {
                sent = sent_as(true)?;
                id = sent.first().copied();
            }
            if sent.len() > 1 {
                // It may be meant for any of them, such as one that was deleted, sent again and then restored.
                came.left |= here.is_none();
                continue;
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
            } else if here.is_some_and(|here| here != id) {
                // It would become a double of the song that has these words.
                came.left = true;
            } else if brought.iter().any(|b| b.id == id && may_change(b, file, names) && untouched(b, &mine, song))
                && !(asks.loses_chords || asks.check_order || asks.check_translation)
            {
                if editing == Some(id) {
                    return Ok(None);
                }
                steps.push((Step::Change(Box::new(mine)), song));
            } else {
                came.left |= here.is_none();
            }
        }
        for (step, song) in steps {
            match step {
                Step::Add => {
                    came.added.push(song.title.clone());
                    record(&mut brought, db.add_song(song)?, file, None, song);
                }
                Step::Change(mine) => {
                    db.change_words(mine.id, song)?;
                    came.changed.push((mine.id, song.title.clone()));
                    record(&mut brought, mine.id, file, Some(&mine), song);
                }
                Step::Same(id) => {
                    if let Some(b) = brought.iter_mut().find(|b| b.id == id && may_change(b, file, names)) {
                        b.file = file.into();
                    }
                }
            }
        }
        save(db, &brought)?;
        Ok(Some(came))
    })
}

fn titles(songs: &[Song]) -> impl Iterator<Item = &str> {
    songs.iter().map(|s| s.title.as_str())
}

/// Those of `songs` that aren't here with these words: what an import may add or change.
pub fn not_here(db: &Db, songs: &[Song]) -> Result<Vec<Song>> {
    let keys = db.song_keys(titles(songs))?;
    Ok(songs.iter().filter(|s| !keys.contains_key(&song_key(&s.title, &s.lyrics))).cloned().collect())
}

/// After the operator imported the file named `file`: those of `songs`, which weren't here before, that now are.
pub fn note(db: &Db, file: &str, songs: &[Song]) -> Result<()> {
    db.in_transaction(|| {
        let (mut brought, keys) = (load(db), db.song_keys(titles(songs))?);
        for song in songs {
            if let Some(&id) = keys.get(&song_key(&song.title, &song.lyrics)) {
                record(&mut brought, id, file, None, song);
            }
        }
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

    fn names(there: &[&str], left: &[&str]) -> Names {
        let set = |names: &[&str]| names.iter().map(|n| n.to_string()).collect();
        Names { there: set(there), left: set(left), gone: HashSet::new() }
    }

    /// Any other file that brought a song was seen leaving as this one came.
    fn send(db: &Db, file: &str, there: &[&str], song: &Song) -> Result<Came> {
        let brought = load(db);
        let left: Vec<&str> = brought.iter().map(|b| b.file.as_str()).filter(|f| !there.contains(f)).collect();
        take(db, file, &names(there, &left), std::slice::from_ref(song), None)?.context("in the editor")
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
        let came = not_here(&db, std::slice::from_ref(&fixed))?;
        let (_, other) = db.add_songs(std::slice::from_ref(&fixed))?;
        db.add_other_words(&other, crate::db::Words::New)?;
        note(&db, "a.xml", &came)?;
        assert_eq!(send(&db, "a.xml", &["a.xml"], &song("Lantern", WORDS))?.changed.len(), 1);
        // *Import* for a file with a song that is here already.
        db.save_song(&song("Doxology", "Praise God from whom all blessings flow"))?;
        let twice = song("Doxology", "Praise God from whom all blessings flow");
        assert_eq!(not_here(&db, std::slice::from_ref(&twice))?, []);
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
        let mut gone = names(&["b.xml", "c.xml"], &["a.xml"]);
        gone.settled();
        let acoustic = [song("Lantern (Acoustic)", WORDS)];
        assert_eq!(take(&db, "c.xml", &gone, &acoustic, None)?.map(|c| c.added.len()), Some(1));
        // The file's name used again for another song.
        assert_eq!(send(&db, "b.xml", &["b.xml"], &song("Lantern (Live)", "Quite another song with its own words"))?.added.len(), 1);
        assert_eq!(db.search_songs("")?.len(), 4);
        Ok(())
    }

    #[test]
    fn a_song_open_in_the_editor_waits() -> Result<()> {
        let db = Db::open_in_memory()?;
        let names = names(&["a.xml"], &[]);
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

    #[test]
    fn words_typed_here_are_never_the_inboxs() -> Result<()> {
        let db = Db::open_in_memory()?;
        db.save_song(&song("Lantern", WORDS))?;
        let fixed = song("Lantern", &WORDS.replace("weary", "tired"));
        assert_eq!(send(&db, "a.xml", &["a.xml"], &song("Lantern", WORDS))?, Came::default());
        assert_eq!(send(&db, "a.xml", &["a.xml"], &fixed)?, Came { left: true, ..Came::default() });
        assert_eq!(only(&db)?.lyrics, WORDS);
        // Nor when a song it brought was changed here to what its file says later, or got a writer here first.
        let db = Db::open_in_memory()?;
        send(&db, "a.xml", &["a.xml"], &song("Lantern", WORDS))?;
        db.save_song(&Song { author: "J. Doe".into(), ..only(&db)? })?;
        let credited = Song { author: "J. Doe".into(), ..fixed.clone() };
        assert_eq!(send(&db, "a.xml", &["a.xml"], &credited)?.changed.len(), 1);
        assert_eq!(send(&db, "a.xml", &["a.xml"], &Song { author: "Jane Doe".into(), ..credited.clone() })?, Came::default());
        assert_eq!(only(&db)?.author, "J. Doe");
        db.save_song(&Song { lyrics: WORDS.into(), ..only(&db)? })?;
        assert_eq!(send(&db, "a.xml", &["a.xml"], &Song { lyrics: WORDS.into(), ..credited })?, Came::default());
        assert!(send(&db, "a.xml", &["a.xml"], &fixed)?.left);
        assert_eq!(only(&db)?.lyrics, WORDS);
        Ok(())
    }

    #[test]
    fn two_files_with_one_title_dont_replace_each_other() -> Result<()> {
        let db = Db::open_in_memory()?;
        let (ana, ben, both) = ("Grace (Ana).xml", "Grace (Ben).xml", ["Grace (Ana).xml", "Grace (Ben).xml"]);
        let bens = song("Lantern", &WORDS.replace("weary", "tired"));
        send(&db, ana, &[ana], &song("Lantern", WORDS))?;
        assert_eq!(send(&db, ben, &both, &bens)?, Came { left: true, ..Came::default() });
        assert_eq!(only(&db)?.lyrics, WORDS);
        // A copy that says the same doesn't become its file.
        assert_eq!(send(&db, ben, &both, &song("Lantern", WORDS))?, Came::default());
        assert!(send(&db, ben, &both, &bens)?.left);
        assert_eq!(send(&db, ana, &both, &song("Lantern", &WORDS.replace("weary", "tireless")))?.changed.len(), 1);
        // Once the first is gone, the other is the song's file.
        assert_eq!(send(&db, ben, &[ben], &bens)?.changed.len(), 1);
        assert_eq!(only(&db)?.lyrics, bens.lyrics);
        assert_eq!(send(&db, ben, &[ben], &song("Lanterns", &bens.lyrics))?.changed.len(), 1);
        Ok(())
    }

    #[test]
    fn a_correction_never_makes_a_double() -> Result<()> {
        let db = Db::open_in_memory()?;
        let fixed = song("Lantern", &WORDS.replace("weary", "tired"));
        send(&db, "a.xml", &["a.xml"], &song("Lantern", WORDS))?;
        db.save_song(&fixed)?;
        assert_eq!(send(&db, "a.xml", &["a.xml"], &fixed)?, Came { left: true, ..Came::default() });
        let mut words: Vec<String> = db.search_songs("")?.into_iter().map(|s| s.lyrics).collect();
        words.sort();
        assert_eq!(words, [fixed.lyrics, WORDS.to_string()]);
        // Two versions in one file: the corrected one doesn't go over the other.
        let (db, names) = (Db::open_in_memory()?, names(&["a.json"], &[]));
        let mut both = [song("Lantern", WORDS), song("Lantern", &WORDS.replace("weary", "tired"))];
        assert_eq!(take(&db, "a.json", &names, &both, None)?.map(|c| c.added.len()), Some(2));
        both[0].lyrics = WORDS.replace("weary", "lonely");
        assert!(take(&db, "a.json", &names, &both, None)?.is_some_and(|c| c.changed.len() < 2));
        assert!(db.search_songs("")?.iter().any(|s| s.lyrics == both[1].lyrics), "the second version is gone");
        Ok(())
    }

    #[test]
    fn only_a_file_seen_in_the_folder_can_leave_it() -> Result<()> {
        let look = |names: &mut Names, there: &[&str]| names.look(there.iter().map(|n| n.to_string()).collect());
        let db = Db::open_in_memory()?;
        send(&db, "ana.xml", &["ana.xml"], &song("Lantern", WORDS))?;
        let bens = [song("Lantern", &WORDS.replace("weary", "tired"))];
        let mut names = Names::default();
        let waits = |names: &Names| Ok::<_, anyhow::Error>(take(&db, "ben.xml", names, &bens, None)?.is_some_and(|came| came.left));
        // After a start: the folder isn't there, then empty, then half synced.
        assert!(waits(&names)?);
        look(&mut names, &[]);
        look(&mut names, &["ben.xml"]);
        names.settled();
        assert!(waits(&names)?);
        // Seen, but then the drive went: its empty place, and half of the files as it is back.
        look(&mut names, &["ana.xml", "ben.xml"]);
        look(&mut names, &[]);
        look(&mut names, &["ben.xml"]);
        assert!(waits(&names)?);
        // Gone, and back.
        for there in [&["ana.xml", "ben.xml"][..], &["ben.xml"], &["ana.xml", "ben.xml"]] {
            look(&mut names, there);
            names.settled();
        }
        assert!(waits(&names)? && only(&db)?.lyrics == WORDS);
        look(&mut names, &["ben.xml"]);
        assert!(names.left.contains("ana.xml"));
        names.settled();
        look(&mut names, &["ben.xml"]);
        assert!(names.left.is_empty());
        assert_eq!(take(&db, "ben.xml", &names, &bens, None)?.map(|came| came.changed.len()), Some(1));
        Ok(())
    }

    #[test]
    fn a_file_with_two_songs_like_it_waits() -> Result<()> {
        let db = Db::open_in_memory()?;
        let there = ["a.xml"];
        send(&db, "a.xml", &there, &song("Lantern", WORDS))?;
        let first = only(&db)?;
        db.delete_song(first.id)?;
        send(&db, "a.xml", &there, &song("Lantern", &WORDS.replace("weary", "tired")))?;
        let mut brought = load(&db);
        let again = db.add_song(&first)?;
        brought[0].id = again;
        save(&db, &brought)?;
        let before: Vec<String> = db.search_songs("")?.into_iter().map(|s| s.lyrics).collect();
        assert_eq!((before.len(), brought.len()), (2, 2));
        assert!(send(&db, "a.xml", &there, &song("Lantern", &WORDS.replace("weary", "lonely")))?.left);
        assert_eq!(send(&db, "a.xml", &there, &song("Lantern", WORDS))?, Came::default());
        assert_eq!(db.search_songs("")?.into_iter().map(|s| s.lyrics).collect::<Vec<_>>(), before);
        Ok(())
    }
}
