//! `remove` takes only what is still exactly as `add` put it in (the `samples` setting): never a song or a service the
//! church made, changed or uses elsewhere.
use crate::db::{Db, ServiceItem, Song, song_key};
use crate::operator::unique_name;
use crate::package::{self, Package};
use anyhow::Result;
use serde::{Deserialize, Serialize};

const SERVICE: &[u8] = include_bytes!("../assets/starter/sample.wbservice");
const SETTING: &str = "samples";

/// Kept as JSON: a field added to `Song` or `ServiceItem` later reads back as its serde default when `remove` compares.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Added {
    /// 0 = none.
    service: i64,
    name: String,
    items: Vec<ServiceItem>,
    /// Only those `add` added, not those the library had.
    songs: Vec<Song>,
}

impl Added {
    fn load(db: &Db) -> Result<Added> {
        let saved = db.setting(SETTING)?.filter(|json| !json.is_empty());
        // Unreadable: nothing is known to be a sample, so nothing is removed.
        let read = |json: String| serde_json::from_str(&json).inspect_err(|e| log::error!("the samples' record: {e}")).ok();
        Ok(saved.and_then(read).unwrap_or_default())
    }

    fn save(&self, db: &Db) -> Result<()> {
        let empty = self.service == 0 && self.songs.is_empty();
        db.set_setting(SETTING, &if empty { String::new() } else { serde_json::to_string(self)? })
    }
}

pub fn added(db: &Db) -> bool {
    db.setting(SETTING).ok().flatten().is_some_and(|json| !json.is_empty())
}

fn sample_service() -> Result<Package> {
    let tmp = package::TempDir::new("samples")?;
    let path = tmp.join("sample.wbservice");
    std::fs::write(&path, SERVICE)?;
    package::read(&path)
}

/// Returns the service's id, and false when all of it was there. Its passage is a custom slide in a library without the
/// King James Version (`crate::download`).
pub fn add(db: &Db) -> Result<(i64, bool)> {
    let mut new = false;
    let package = sample_service()?;
    db.in_transaction(|| {
        let mut added = Added::load(db)?;
        let here = db.bare_songs(&added.songs.iter().map(|s| s.id).collect::<Vec<_>>())?;
        added.songs.retain(|song| here.iter().any(|s| s.id == song.id));
        let mut songs = db.song_keys()?;
        for hymn in package.songs() {
            let key = song_key(&hymn.title, &hymn.lyrics);
            if let Some(ours) = added.songs.iter().find(|s| song_key(&s.title, &s.lyrics) == key) {
                // Maybe edited since: that one is used, no second copy added beside it.
                songs.insert(key, ours.id);
                continue;
            }
            if songs.contains_key(&key) {
                continue;
            }
            // Removed or deleted before: the same song comes back, so no copy waits among the deleted ones.
            let id = match db.deleted_copy(&hymn)? {
                Some(row) => db.put_back(row)?.id,
                None => db.save_song(&Song { id: 0, ..hymn })?,
            };
            songs.insert(key, id);
            added.songs.extend(db.song(id)?);
            new = true;
        }
        let services = db.services()?;
        // One the church renamed is theirs.
        if !services.iter().any(|s| s.0 == added.service && s.1 == added.name) {
            let name = unique_name(package.name(), &services);
            added.service = package::import_plain(db, &package, &name, songs)?.0;
            added.items = plain_items(db, added.service)?;
            added.name = name;
            new = true;
        }
        added.save(db)?;
        Ok((added.service, new))
    })
}

/// A service's items without their ids, which saving the service can change.
fn plain_items(db: &Db, service: i64) -> Result<Vec<ServiceItem>> {
    Ok(db.service_items(service)?.into_iter().map(|item| ServiceItem { id: 0, ..item }).collect())
}

fn item_ids(db: &Db, service: i64) -> Result<Vec<i64>> {
    Ok(db.service_items(service)?.iter().map(|item| item.id).collect())
}

#[derive(Debug, Default, PartialEq)]
pub struct Removed {
    pub songs: Vec<i64>,
    pub items: Vec<i64>,
    pub service: bool,
    pub kept: bool,
}

/// `song` and the service `service` or with item `item` are being edited and stay.
pub fn remove(db: &Db, song: Option<i64>, service: Option<i64>, item: Option<i64>) -> Result<Removed> {
    db.in_transaction(|| {
        let mut added = Added::load(db)?;
        let mut removed = Removed::default();
        match db.services()?.into_iter().find(|s| s.0 == added.service) {
            Some((id, name, None, None))
                if name == added.name
                    && service != Some(id)
                    && item_ids(db, id)?.iter().all(|id| item != Some(*id))
                    && plain_items(db, id)? == added.items =>
            {
                removed.items = item_ids(db, id)?;
                removed.service = true;
                db.drop_service(id)?;
                added.service = 0;
            }
            Some(_) => removed.kept = true,
            None => added.service = 0,
        }
        let used = db.song_services()?;
        for sample in std::mem::take(&mut added.songs) {
            let id = sample.id;
            match db.song(id)? {
                None => {}
                Some(now) if now == sample && song != Some(id) && !used.contains_key(&id) => {
                    db.delete_song(id)?;
                    removed.songs.push(id);
                }
                Some(_) => {
                    // Still noted, so adding the samples again adds no second copy.
                    added.songs.push(sample);
                    removed.kept = true;
                }
            }
        }
        added.save(db)?;
        Ok(removed)
    })
}

/// Song `id` is the church's now: `remove` leaves it.
pub fn keep_song(db: &Db, id: i64) -> Result<()> {
    let mut added = Added::load(db)?;
    let before = added.songs.len();
    added.songs.retain(|s| s.id != id);
    if added.songs.len() < before { added.save(db) } else { Ok(()) }
}

/// Whether service `id`, about to go, was the sample one.
pub fn forget_service(db: &Db, id: i64) -> Result<bool> {
    let mut added = Added::load(db)?;
    if added.service != id || id == 0 {
        return Ok(false);
    }
    added.service = 0;
    added.save(db)?;
    Ok(true)
}

/// The sample service is back with its id, unless another one was added meanwhile.
pub fn remember_service(db: &Db, id: i64) -> Result<()> {
    let mut added = Added::load(db)?;
    if added.service != 0 {
        return Ok(());
    }
    added.service = id;
    added.save(db)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bible::{self, ParsedBible};
    use crate::db::Item;
    use crate::download::{self, BIBLE};

    fn with_samples() -> Result<(Db, i64)> {
        let db = Db::open_in_memory()?;
        db.import_bible(&little_bible())?;
        let (service, new) = add(&db)?;
        assert!(new && service != 0 && added(&db));
        Ok((db, service))
    }

    fn little_bible() -> ParsedBible {
        let verse = bible::Verse { book: 43, chapter: 3, verse: 16, last: 16, text: "The church's own words".into() };
        let books = vec![bible::Book { number: 43, name: "John".into() }];
        ParsedBible { name: BIBLE.into(), books, verses: vec![verse], copyright: String::new() }
    }

    fn hymn(db: &Db, title: &str) -> Song {
        let songs = db.search_songs("").unwrap();
        let mut found = songs.into_iter().filter(|s| s.title == title);
        let song = found.next().unwrap_or_else(|| panic!("no {title}"));
        assert!(found.next().is_none(), "two of {title}");
        song
    }

    fn titles(db: &Db) -> Vec<String> {
        db.search_songs("").unwrap().into_iter().map(|s| s.title).collect()
    }

    #[test]
    fn the_samples_go_in_whole_and_come_out_whole() -> Result<()> {
        let db = Db::open_in_memory()?;
        let themes = db.themes()?.len();
        db.import_bible(&bible::parse_bible(&bible::unzipped(download::tests::file())?, "")?)?;
        let (service, new) = add(&db)?;
        let bibles = db.bibles()?;
        assert!(new && bibles.len() == 1 && bibles[0].1 == BIBLE, "{bibles:?}");
        assert_eq!(db.books(bibles[0].0)?.len(), 66);
        assert_eq!(db.chapter_counts(bibles[0].0)?.values().sum::<u32>(), 1189);
        let john = db.verse_text(bibles[0].0, (43, 3, 16))?.unwrap_or_default();
        assert!(john.starts_with("For God so loved the world"), "{john}");
        assert_eq!((db.song_keys()?.len(), db.themes()?.len(), db.media()?.len()), (17, themes, 0));
        let items = db.service_items(service)?;
        let mut kinds = (0, 0);
        for it in &items {
            match &it.item {
                Item::Song { song_id, .. } => kinds.0 += usize::from(db.song(*song_id)?.is_some()),
                Item::Passage { bible_id, .. } => kinds.1 += usize::from(*bible_id == bibles[0].0),
                _ => {}
            }
        }
        assert_eq!((items.len(), kinds), (7, (2, 1)));

        assert_eq!(add(&db)?, (service, false));
        assert_eq!((db.song_keys()?.len(), db.services()?.len(), db.bibles()?.len()), (17, 1, 1));

        let ids: Vec<i64> = db.songs(&db.song_keys()?.into_values().collect::<Vec<_>>())?.into_keys().collect();
        let removed = remove(&db, None, None, None)?;
        assert_eq!((removed.songs.len(), removed.items.len(), removed.service, removed.kept), (17, 7, true, false));
        assert!(titles(&db).is_empty() && db.services()?.is_empty() && !added(&db));
        assert_eq!((db.bibles()?, db.deleted_songs()?.len()), (bibles.clone(), 17), "the Bible stays");
        assert_eq!(remove(&db, None, None, None)?, Removed::default());

        assert!(add(&db)?.1);
        assert_eq!((db.song_keys()?.len(), db.deleted_songs()?.len(), db.bibles()?), (17, 0, bibles));
        assert!(ids.iter().all(|id| matches!(db.song(*id), Ok(Some(_)))));
        assert_eq!(remove(&db, None, None, None)?.songs.len(), 17);
        // The copies forgotten after 30 days: new ones.
        db.conn().execute("UPDATE deleted_songs SET day = '2020-01-01'", [])?;
        db.purge_deleted_songs()?;
        add(&db)?;
        assert_eq!((db.song_keys()?.len(), db.deleted_songs()?.len()), (17, 0));
        Ok(())
    }

    #[test]
    fn without_the_bible_the_passage_is_a_slide_with_its_words() -> Result<()> {
        let db = Db::open_in_memory()?;
        let (service, new) = add(&db)?;
        assert!(new && db.bibles()?.is_empty());
        let items = db.service_items(service)?;
        let slide = items.iter().find_map(|it| match &it.item {
            Item::Custom { title, text, .. } if title.starts_with("John 3:16") => Some((title.as_str(), text.as_str())),
            _ => None,
        });
        let (title, text) = slide.expect("the passage");
        assert_eq!(title, "John 3:16–17 (King James Version)");
        assert!(text.contains("For God so loved the world"), "{text}");
        assert_eq!((items.len(), db.song_keys()?.len()), (7, 17));
        assert_eq!(add(&db)?, (service, false));
        let removed = remove(&db, None, None, None)?;
        assert_eq!((removed.songs.len(), removed.service, removed.kept), (17, true, false));
        Ok(())
    }

    #[test]
    fn what_the_church_had_stays() -> Result<()> {
        let db = Db::open_in_memory()?;
        db.import_bible(&little_bible())?;
        let packed = sample_service()?.songs().find(|s| s.title == "Amazing Grace").unwrap();
        let own = db.save_song(&Song { id: 0, title: "AMAZING GRACE".into(), lyrics: packed.lyrics, ..Song::default() })?;
        let other = db.save_song(&Song { title: "Doxology".into(), lyrics: "Our own".into(), ..Song::default() })?;
        let service = db.create_service("Sample service")?;
        db.save_service_items(service, &[ServiceItem::new(Item::Header { title: "Ours".into() })])?;

        let (samples, _) = add(&db)?;
        assert_eq!(db.services()?[0].1, "Sample service (2)");
        assert_eq!(db.search_songs("")?.len(), 18);
        assert!(db.service_items(samples)?.iter().any(|it| matches!(it.item, Item::Song { song_id, .. } if song_id == own)));
        let words = db.verses(db.bibles()?[0].0, 43, 3)?;
        assert_eq!((words.len(), words[0].text.as_str()), (1, "The church's own words"), "their Bible is not replaced");

        let removed = remove(&db, None, None, None)?;
        assert!(removed.service && !removed.kept && removed.songs.len() == 16);
        assert_eq!(db.search_songs("")?.iter().map(|s| s.id).collect::<Vec<_>>(), [own, other]);
        assert_eq!((db.services()?.len(), db.services()?[0].0, db.service_items(service)?.len()), (1, service, 1));
        Ok(())
    }

    #[test]
    fn what_the_church_changed_or_uses_stays() -> Result<()> {
        let (db, _) = with_samples()?;
        let change = |title: &str, change: fn(&mut Song)| {
            let mut song = hymn(&db, title);
            change(&mut song);
            db.save_song(&song).map(drop)
        };
        // All in the second the samples were added in: `songs.changed` would not tell.
        change("Amazing Grace", |s| s.lyrics = s.lyrics.replace("wretch", "soul"))?;
        change("Joy to the World", |s| s.key = "D".into())?;
        change("Silent Night", |s| s.arrangements.push(("Short".into(), "V1".into())))?;
        change("Just As I Am", |s| s.notes.clear())?;
        let theme = db.themes()?[1].id;
        db.set_song_themes(&[hymn(&db, "Rock of Ages").id], Some(theme))?;
        db.conn().execute("UPDATE songs SET track_id = 1 WHERE title = 'Doxology'", [])?;
        let own = db.save_song(&Song { title: "Be thou my vision".into(), lyrics: "Ours".into(), ..Song::default() })?;
        db.merge_songs(hymn(&db, "Be Thou My Vision").id, &[own], true)?;
        let sunday = db.create_service("Sunday")?;
        let used = hymn(&db, "Come, Thou Fount");
        db.save_service_items(sunday, &[ServiceItem::new(Item::song(used.id, used.title))])?;
        let open = hymn(&db, "Blessed Assurance").id;

        let stay = ["Amazing Grace", "Be Thou My Vision", "Blessed Assurance", "Come, Thou Fount", "Doxology",
            "Joy to the World", "Just As I Am", "Rock of Ages", "Silent Night"];
        let removed = remove(&db, Some(open), None, None)?;
        assert!(removed.service && removed.kept && removed.songs.len() == 17 - stay.len());
        assert_eq!(titles(&db), stay);
        assert_eq!(db.services()?.len(), 1);

        let (service, _) = add(&db)?;
        assert_eq!((titles(&db).len(), db.deleted_songs()?.len()), (17, 1), "the merged song alone is still deleted");
        let grace = hymn(&db, "Amazing Grace");
        assert!(grace.lyrics.contains("soul"));
        let sung = |id| db.service_items(service).unwrap().iter().any(|it| matches!(it.item, Item::Song { song_id, .. } if song_id == id));
        assert!(sung(grace.id));
        db.delete_service(sunday)?;
        remove(&db, None, None, None)?;
        let gone = ["Blessed Assurance", "Come, Thou Fount"];
        assert_eq!(titles(&db), stay.into_iter().filter(|t| !gone.contains(t)).collect::<Vec<_>>());
        Ok(())
    }

    #[test]
    fn a_changed_sample_service_stays_with_its_hymns() -> Result<()> {
        type Change = fn(&Db, i64) -> Result<()>;
        let changes: [Change; 5] = [
            |db, id| db.rename_service(id, "Our first Sunday"),
            |db, id| db.set_service_date(id, Some("2026-12-20")),
            |db, id| db.set_service_start(id, Some(600)),
            |db, id| {
                let mut items = db.service_items(id)?;
                items.pop();
                db.save_service_items(id, &items).map(drop)
            },
            |db, id| {
                let mut items = db.service_items(id)?;
                items[2].note = "Slowly".into();
                db.save_service_items(id, &items).map(drop)
            },
        ];
        for change in changes {
            let (db, service) = with_samples()?;
            change(&db, service)?;
            let before = db.service_items(service)?;
            let removed = remove(&db, None, None, None)?;
            assert!(!removed.service && removed.items.is_empty() && removed.kept && removed.songs.len() == 15);
            assert_eq!(db.service_items(service)?, before);
            assert_eq!(titles(&db), ["Amazing Grace", "Holy, Holy, Holy"]);
        }
        let (db, service) = with_samples()?;
        db.save_service_items(service, &db.service_items(service)?)?;
        assert!(!remove(&db, None, Some(service), None)?.service, "while one of its items is being edited");
        let item = db.service_items(service)?[4].id;
        assert!(!remove(&db, None, None, Some(item))?.service, "while another service is open");
        assert!(remove(&db, None, None, None)?.service);
        Ok(())
    }

    /// Should the next service get the deleted sample service's id, it stays, even when it looks the same.
    #[test]
    fn a_service_with_the_samples_old_id_stays() -> Result<()> {
        let (db, service) = with_samples()?;
        let items = plain_items(&db, service)?;
        db.delete_service(service)?;
        // As an older version deletes one, which keeps no id taken.
        db.set_setting("last_services", "0")?;
        let own = db.create_service("Sample service")?;
        db.save_service_items(own, &items)?;
        assert_eq!(own, service);
        assert!(!remove(&db, None, None, None)?.service);
        assert_eq!((db.services()?.len(), titles(&db).len()), (1, 2));
        db.set_setting(SETTING, "{")?;
        assert_eq!(remove(&db, None, None, None)?, Removed::default());
        Ok(())
    }
}
