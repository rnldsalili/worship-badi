//! Service packages (`.wbservice`): a service with the songs, themes, background files, media-bin
//! files and verse text it uses, in one zip made and read by `backup::zip_to` and `unzip` (as backups
//! are), so a service planned on one computer runs on another. Everything read from a package is
//! untrusted: its unpacked size is capped, its JSON is size limited and checked, and no path may
//! lead out of the folder it was unpacked into.
use crate::backup::{ZipOut, add_file, add_folder, local_time, unzip, zip_to};
use crate::db::{self, Clip, Db, Item, Media, MediaKind, OtherWords, ServiceItem, Song, Words};
use crate::theme::{Background, Theme};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};

/// The file extension, without the dot.
pub const EXTENSION: &str = "wbservice";
/// The format this version writes. A newer one imports as far as this version understands it.
const FORMAT: u32 = 1;
const MANIFEST: &str = "manifest.json";
const CONTENT: &str = "service.json";
/// The folder holding background and media-bin files, under the names the packed themes and
/// media give them.
const MEDIA: &str = "media";
/// Most bytes read from each JSON file.
const MAX_MANIFEST: u64 = 64 << 10;
const MAX_CONTENT: u64 = 32 << 20;
/// Most a package may unpack to, and most entries: room for a service with several long videos.
const MAX_UNPACKED: u64 = 64 << 30;
const MAX_ENTRIES: usize = 10_000;

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: u32,
    app_version: String,
    /// Local date and time, `yyyy-mm-ddTHH:MM:SS`.
    exported: String,
}

/// `service.json`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Content {
    name: String,
    /// `yyyy-mm-dd`; None = undated.
    date: Option<String>,
    /// Start time in minutes after local midnight; None = none. Item lengths travel in the items.
    #[serde(skip_serializing_if = "Option::is_none")]
    start: Option<u32>,
    /// Each item's JSON as stored (`ServiceItem`, note included), an unknown kind's as it was.
    items: Vec<Value>,
    /// The songs the items name, as `Song` JSON with their ids in the exporting library.
    songs: Vec<Value>,
    themes: Vec<PackedTheme>,
    /// Verse text of the passage items, so the receiver can rebuild or replace them.
    passages: Vec<Passage>,
    /// The media-bin files the media items show.
    media: Vec<PackedMedia>,
    /// An item has something 0.1.0 to 0.2.0 would leave out without a word (a passage's `more`, a custom slide's
    /// `advance`, a video's start and end): they warn of a field here that they don't know, never of an item's.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    newer_items: bool,
}

#[derive(Serialize, Deserialize)]
struct PackedMedia {
    /// Its id in the exporting library, as the items name it.
    id: i64,
    name: String,
    /// `MediaKind`, as text: a kind this version doesn't know is skipped, not a damaged package.
    kind: String,
    /// Its file name in `media/`.
    file: String,
    /// How it plays; added later.
    #[serde(default)]
    clip: Clip,
}

#[derive(Serialize, Deserialize)]
struct PackedTheme {
    id: i64,
    name: String,
    /// `Theme` JSON; an image or video path is a file name in `media/`.
    data: Value,
}

#[derive(Serialize, Deserialize)]
struct Passage {
    /// Index of its item in `items`.
    item: usize,
    /// The translation's name, matched by name on import.
    translation: String,
    /// The second translation's name (`second_bible_id`), matched the same way; added later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    second: Option<String>,
    /// (verse number, text) of each verse in its range or ranges.
    verses: Vec<(u32, String)>,
}

/// A service package, by its extension.
pub fn is_package(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

/// "Sunday service 2026-12-13.wbservice"; characters a file name can't hold become "-".
pub fn file_name(service: &str, date: &str) -> String {
    let name: String =
        service.trim().chars().map(|c| if matches!(c, '/' | ':') || c.is_control() { '-' } else { c }).collect();
    format!("{name} {date}.{EXTENSION}")
}

/// A new folder in the temp directory, deleted with everything in it when dropped. Tests use it
/// too: a folder left by an earlier run with the same process id is deleted first, and a failing
/// test leaves none.
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(what: &str) -> Result<TempDir> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let mut tmp = TempDir(std::env::temp_dir().join(format!("worship-badi-{what}-{}-{n}", std::process::id())));
        _ = std::fs::remove_dir_all(&tmp.0);
        std::fs::create_dir_all(&tmp.0).context("can't create a temporary folder")?;
        // Canonical, so resolved paths compare with it as they are (/var is a link on macOS).
        tmp.0 = tmp.0.canonicalize()?;
        Ok(tmp)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

impl std::ops::Deref for TempDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

// ---- export ------------------------------------------------------------------------------

/// A service packed into a temp folder on the main thread (the connection lives there); `write`
/// zips it with its background and media files on any thread.
pub struct Packed {
    tmp: TempDir,
    /// Background and media files to zip: where they are, and their name in `media/`.
    media: Vec<(PathBuf, String)>,
}

/// Packs service `id` with the songs, themes and verse text its items use.
pub fn pack(db: &Db, id: i64) -> Result<Packed> {
    let (_, name, date, start) = db.services()?.into_iter().find(|s| s.0 == id).context("the service no longer exists")?;
    let bibles = db.bibles()?;
    let mut content = Content { name, date, start, ..Content::default() };
    let (mut song_ids, mut theme_ids, mut media_ids) = (vec![], vec![], vec![]);
    for it in db.service_items(id)? {
        let value = match &it.item {
            // As it was: a newer version may know it.
            Item::Unknown(raw) => match serde_json::from_str(raw) {
                Ok(value) => value,
                Err(e) => {
                    log::warn!("service package: left out a broken item: {e}");
                    continue;
                }
            },
            item => {
                match item {
                    &Item::Song { song_id, .. } => song_ids.push(song_id),
                    Item::Media { ids, .. } => media_ids.extend(ids),
                    _ => {}
                }
                let value = serde_json::to_value(&it)?;
                // Any kind's `theme_id`, so one a later version adds to an item comes along too.
                theme_ids.extend(value.get("theme_id").and_then(Value::as_i64));
                value
            }
        };
        content.newer_items |= match &it.item {
            Item::Passage { more, .. } => !more.is_empty(),
            Item::Custom { advance, .. } => advance.is_some(),
            _ => false,
        };
        if let (&Item::Passage { bible_id, second_bible_id, .. }, Some(r)) = (&it.item, it.item.reference())
            && let Some((_, translation)) = bibles.iter().find(|b| b.0 == bible_id)
        {
            let verses = db.chapters(bible_id, &r)?.into_iter().filter(|v| r.contains(v));
            let verses = verses.map(|v| (v.verse, v.text)).collect();
            let second = second_bible_id.and_then(|id| bibles.iter().find(|b| b.0 == id)).map(|b| b.1.clone());
            let (item, translation) = (content.items.len(), translation.clone());
            content.passages.push(Passage { item, translation, second, verses });
        }
        content.items.push(value);
    }
    song_ids.sort_unstable();
    song_ids.dedup();
    for id in song_ids {
        if let Some(song) = db.song(id)? {
            theme_ids.extend(song.theme_id);
            media_ids.extend(song.track_id);
            content.songs.push(serde_json::to_value(&song)?);
        }
    }
    let mut media = vec![];
    for theme in db.themes()?.into_iter().filter(|t| theme_ids.contains(&t.id)) {
        let mut packed = theme.clone();
        if let Some(path) = media_path_mut(&mut packed.background) {
            *path = media_name(&mut media, path).into();
        }
        content.themes.push(PackedTheme { id: theme.id, name: theme.name, data: serde_json::to_value(&packed)? });
    }
    for m in db.media()?.into_iter().filter(|m| media_ids.contains(&m.id)) {
        let file = media_name(&mut media, &m.path);
        content.newer_items |= m.kind == MediaKind::Video && (m.clip.start_ms, m.clip.end_ms) != (0, 0);
        content.media.push(PackedMedia { id: m.id, name: m.name, kind: m.kind.as_str().into(), file, clip: m.clip });
    }
    let tmp = TempDir::new("package")?;
    let manifest = Manifest {
        format: FORMAT,
        app_version: env!("CARGO_PKG_VERSION").into(),
        exported: local_time("%Y-%m-%dT%H:%M:%S"),
    };
    std::fs::write(tmp.0.join(MANIFEST), serde_json::to_vec_pretty(&manifest)?)?;
    std::fs::write(tmp.0.join(CONTENT), serde_json::to_vec(&content)?)?;
    Ok(Packed { tmp, media })
}

/// The name the file at `path` goes under in `media/`: its own, numbered when another file took it.
fn media_name(media: &mut Vec<(PathBuf, String)>, path: &Path) -> String {
    if let Some((_, name)) = media.iter().find(|(p, _)| p == path) {
        return name.clone();
    }
    let file = path.file_name().map_or_else(|| "media".into(), |n| n.to_string_lossy().into_owned());
    let taken = |name: &str| media.iter().any(|(_, m)| m == name);
    let name = (1..).map(|n| if n == 1 { file.clone() } else { format!("{n}-{file}") }).find(|n| !taken(n));
    let name = name.unwrap_or_default();
    media.push((path.to_path_buf(), name.clone()));
    name
}

impl Packed {
    /// Zips it all to `path`, which is only replaced once complete, the files straight from where
    /// they are. A file that is gone is left out (logged); its theme or item still goes.
    pub fn write(mut self, path: &Path) -> Result<()> {
        self.media.sort_by(|a, b| a.1.cmp(&b.1));
        let partial = path.with_extension(format!("{EXTENSION}.partial"));
        // The order zipping a folder of them gave: names sorted, `media/` flat.
        let zipped = zip_to(&partial, |writer| {
            let json = |writer: &mut ZipOut, name: &str| {
                let path = self.tmp.0.join(name);
                let file = File::open(&path).with_context(|| format!("can't read {}", path.display()))?;
                add_file(writer, file, &path, name)
            };
            json(writer, MANIFEST)?;
            add_folder(writer, MEDIA)?;
            for (src, name) in &self.media {
                match File::open(src) {
                    Ok(file) => add_file(writer, file, src, &format!("{MEDIA}/{name}"))?,
                    Err(e) => log::warn!("service package: left out {}: {e}", src.display()),
                }
            }
            json(writer, CONTENT)
        })
        .and_then(|()| std::fs::rename(&partial, path).map_err(Into::into));
        if zipped.is_err() {
            _ = std::fs::remove_file(&partial);
        }
        zipped.with_context(|| format!("can't write {}", path.display()))
    }
}

// ---- import ------------------------------------------------------------------------------

/// A package unpacked into a temp folder (deleted when dropped) and its JSON read.
pub struct Package {
    tmp: TempDir,
    content: Content,
    /// Made by a newer version, or holds fields this version doesn't know.
    newer: bool,
}

impl Package {
    /// The service's name as packed (maybe empty).
    pub fn name(&self) -> &str {
        &self.content.name
    }

    /// The songs in it that can be read, with their ids in the exporting library.
    pub fn songs(&self) -> impl Iterator<Item = Song> {
        self.content.songs.iter().filter_map(|raw| Song::deserialize(raw).ok())
    }
}

/// Unpacks the package at `path` and reads its manifest and service.
pub fn read(path: &Path) -> Result<Package> {
    let tmp = TempDir::new("import")?;
    // unzip refuses unsafe names, links and oversized zips; `inside` still guards every file read.
    unzip(path, &tmp.0, MAX_UNPACKED, MAX_ENTRIES)
        .with_context(|| format!("can't open {} as a service package", path.display()))?;
    let not_package = || format!("{} isn't a Worship Badi service package", path.display());
    let manifest_json = read_json(&tmp.0, MANIFEST, MAX_MANIFEST).with_context(not_package)?;
    let manifest = Manifest::deserialize(&manifest_json).with_context(not_package)?;
    let content_json = read_json(&tmp.0, CONTENT, MAX_CONTENT)?;
    let content = Content::deserialize(&content_json).context("the package's service is damaged")?;
    let newer = manifest.format > FORMAT
        || unknown_fields(&manifest_json, &manifest)
        // Its keys from an empty one: the whole service serialized again was a third copy of it.
        || unknown_fields(&content_json, &Content { start: Some(0), newer_items: true, ..Content::default() });
    Ok(Package { tmp, content, newer })
}

/// The JSON file `name` at the top of the unpacked package `root`, at most `max` bytes.
fn read_json(root: &Path, name: &str, max: u64) -> Result<Value> {
    let path = inside(root, Path::new(name))?.with_context(|| format!("{name} is missing"))?;
    let file = File::open(&path)?;
    if file.metadata()?.len() > max {
        bail!("{name} is too big");
    }
    serde_json::from_reader(std::io::BufReader::new(file.take(max))).with_context(|| format!("{name} is damaged"))
}

/// The file `rel` of the unpacked package `root` (canonical): None when there is none, an error
/// when `rel` or a link on its way leads out of `root`.
fn inside(root: &Path, rel: &Path) -> Result<Option<PathBuf>> {
    if rel.as_os_str().is_empty() || !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        bail!("the package names a file outside it: {}", rel.display());
    }
    let path = root.join(rel);
    if path.symlink_metadata().is_err() {
        return Ok(None);
    }
    let real = path.canonicalize()?;
    if !real.starts_with(root) {
        bail!("the package links to a file outside it: {}", rel.display());
    }
    Ok(real.is_file().then_some(real))
}

/// Whether the JSON object `raw` has fields that `parsed`, what this version read from it, lacks.
fn unknown_fields(raw: &Value, parsed: &impl Serialize) -> bool {
    match (raw, serde_json::to_value(parsed)) {
        (Value::Object(raw), Ok(Value::Object(known))) => raw.keys().any(|k| !known.contains_key(k)),
        _ => false,
    }
}

/// What an import did, for its notification.
#[derive(Debug, Default, PartialEq)]
pub struct Summary {
    pub songs_added: usize,
    pub songs_reused: usize,
    /// The songs here that have the package's words now.
    pub songs_changed: Vec<i64>,
    pub themes_added: usize,
    pub themes_reused: usize,
    /// Background and media-bin files copied into the media folder.
    pub media: usize,
    /// Passages turned into custom slides, and the translations they needed.
    pub converted: usize,
    pub missing_translations: Vec<String>,
    /// Songs, themes, items or media that couldn't be read, and files missing from the package.
    pub skipped: usize,
    /// Made by a newer version, or with fields or item kinds this version doesn't know.
    pub newer: bool,
}

impl Summary {
    /// "Imported "Sunday": 2 songs added, 3 already in the library, 1 theme added, 1 media file."
    pub fn message(&self, service: &str) -> String {
        let (songs_added, songs_reused) = (self.songs_added, self.songs_reused);
        let (themes_added, themes_reused, media) = (self.themes_added, self.themes_reused, self.media);
        let parts = [
            (songs_added, if songs_added == 1 { t!("1 song added") } else { t!("%{count} songs added", count = songs_added) }),
            (songs_reused, match songs_reused {
                1 => t!("1 song already in the library"),
                n => t!("%{count} songs already in the library", count = n),
            }),
            (self.songs_changed.len(), match self.songs_changed.len() {
                1 => t!("new words for 1 song"),
                n => t!("new words for %{count} songs", count = n),
            }),
            (themes_added, match themes_added {
                1 => t!("1 theme added"),
                n => t!("%{count} themes added", count = n),
            }),
            (themes_reused, match themes_reused {
                1 => t!("1 theme already here"),
                n => t!("%{count} themes already here", count = n),
            }),
            (media, if media == 1 { t!("1 media file") } else { t!("%{count} media files", count = media) }),
        ];
        let parts: Vec<_> = parts.into_iter().filter(|(n, _)| *n > 0).map(|(_, s)| s).collect();
        let mut sentences = vec![match parts.is_empty() {
            true => t!("Imported \"%{service}\".", service = service),
            false => t!("Imported \"%{service}\": %{parts}.", service = service, parts = parts.join(", ")),
        }];
        if self.converted > 0 {
            let translations = self.missing_translations.join(", ");
            sentences.push(match self.converted {
                1 => t!("1 passage became custom slides (not installed: %{translations}).", translations = translations),
                n => t!("%{count} passages became custom slides (not installed: %{translations}).", count = n,
                    translations = translations),
            });
        }
        if self.skipped > 0 {
            sentences.push(match self.skipped {
                1 => t!("1 part couldn't be read."),
                n => t!("%{count} parts couldn't be read.", count = n),
            });
        }
        if self.newer {
            sentences.push(t!(
                "It was made by a newer version: what this version doesn't know was left out or shows as unavailable."
            ));
        }
        sentences.join(" ")
    }

    /// Whether the operator should look at it (a warning rather than a success).
    pub fn warn(&self) -> bool {
        self.converted > 0 || self.skipped > 0 || self.newer
    }
}

/// The library's themes, media bin and media folder, read on the main thread for `prepare`.
pub struct Here {
    themes: Vec<Theme>,
    media: Vec<Media>,
    media_dir: PathBuf,
    /// The rows as stored, what two `Here`s compare: `themes` and `media` resolve a path that is
    /// gone to a file of the same name in the media folder, which the import's own copy may be.
    stored: String,
}

impl Here {
    pub fn of(db: &Db) -> Result<Here> {
        let stored = db.themes_and_media_stored()?;
        Ok(Here { themes: db.themes()?, media: db.media()?, media_dir: db.media_dir(), stored })
    }
}

impl PartialEq for Here {
    fn eq(&self, other: &Here) -> bool {
        self.stored == other.stored
    }
}

/// A package's themes and media files matched with the library's and the new files copied into its
/// media folder: the file work (comparing, copying, probing a video) of an import, on any thread, so a
/// big video doesn't stall the outputs. `import_prepared` saves it; dropped unsaved, it deletes its copies.
pub struct Prepared {
    /// What it was matched against.
    here: Here,
    /// Packed id → a theme or media-bin id here, or the new one at index `-id - 1` below.
    themes: HashMap<i64, i64>,
    media: HashMap<i64, i64>,
    new_themes: Vec<Theme>,
    new_media: Vec<Media>,
    summary: Summary,
    copied: Vec<PathBuf>,
}

impl Drop for Prepared {
    fn drop(&mut self) {
        // Not saved: the library is as it was, and the copied files would be orphans.
        for path in &self.copied {
            _ = std::fs::remove_file(path);
        }
    }
}

/// Matches `package`'s themes and media files with `here`'s, copying in the new ones.
pub fn prepare(package: &Package, here: Here) -> Result<Prepared> {
    let Package { tmp, content, newer } = package;
    let mut prepared = Prepared {
        here,
        themes: HashMap::new(),
        media: HashMap::new(),
        new_themes: vec![],
        new_media: vec![],
        summary: Summary { newer: *newer, ..Summary::default() },
        copied: vec![],
    };
    prepare_themes(&mut prepared, &tmp.0, &content.themes)?;
    prepare_media_files(&mut prepared, &tmp.0, &content.media)?;
    Ok(prepared)
}

/// `prepare` and `import_prepared` in one go, on this thread.
#[cfg(test)]
pub fn import(db: &Db, package: &Package, name: &str) -> Result<(i64, Summary)> {
    import_asked(db, package, name, &[], Words::Mine)
}

/// `import` with the operator's answer about the songs here with other words.
#[cfg(test)]
fn import_asked(db: &Db, package: &Package, name: &str, other: &[OtherWords], words: Words) -> Result<(i64, Summary)> {
    let prepared = prepare(package, Here::of(db)?)?;
    import_prepared(db, package, prepared, name, other, words)?.context("the library changed while it was prepared")
}

/// Adds `package`, prepared on any thread, to the library in one transaction, as a new service
/// called `name` (made unique by the caller) with the package's date. `other`: its songs that are here with other words
/// (`Db::sort_songs`), and `words` what to do with them. Returns the service's id and what was done; None, with nothing
/// done, if the library's themes or media bin changed since `prepare` read them (another package imported meanwhile, a
/// theme edited): prepare it again, so that packages imported together end as if imported one after another.
pub fn import_prepared(
    db: &Db,
    package: &Package,
    mut prepared: Prepared,
    name: &str,
    other: &[OtherWords],
    words: Words,
) -> Result<Option<(i64, Summary)>> {
    if Here::of(db)? != prepared.here {
        return Ok(None);
    }
    let imported = db.in_transaction(|| import_into(db, package, &prepared, name, db.song_keys()?, other, words));
    if imported.is_ok() {
        prepared.copied.clear();
    }
    imported.map(Some)
}

/// Adds `package`, which brings no files, as a service called `name` inside the caller's transaction. `songs`: the song
/// here for each `song_key`, as `Db::song_keys` gives them.
pub fn import_plain(db: &Db, package: &Package, name: &str, songs: HashMap<(String, String), i64>) -> Result<(i64, Summary)> {
    import_into(db, package, &prepare(package, Here::of(db)?)?, name, songs, &[], Words::Mine)
}

/// The ids here for packed ones: an existing theme or media file (`import_prepared` checked the
/// library is as `prepare` read it), or one of `new` saved by `save`.
fn saved_ids<T>(planned: &HashMap<i64, i64>, new: &[T], save: impl FnMut(&T) -> Result<i64>) -> Result<HashMap<i64, i64>> {
    let saved = new.iter().map(save).collect::<Result<Vec<i64>>>()?;
    Ok(planned.iter().map(|(&packed, &id)| (packed, usize::try_from(-id - 1).map_or(id, |ix| saved[ix]))).collect())
}

fn import_into(
    db: &Db,
    package: &Package,
    prepared: &Prepared,
    name: &str,
    mut keys: HashMap<(String, String), i64>,
    other: &[OtherWords],
    words: Words,
) -> Result<(i64, Summary)> {
    let Package { content, .. } = package;
    let mut summary = Summary { missing_translations: vec![], songs_changed: vec![], ..prepared.summary };
    let themes = saved_ids(&prepared.themes, &prepared.new_themes, |t| db.save_theme(t))?;
    let media = saved_ids(&prepared.media, &prepared.new_media, |m| db.add_media(m))?;

    // Songs: the import's duplicate rule picks one already here, or the operator did; else the song is added.
    let other: HashMap<_, i64> = other.iter().map(|o| (db::song_key(&o.song.title, &o.song.lyrics), o.id)).collect();
    let mut songs = HashMap::new();
    for raw in &content.songs {
        let song = match Song::deserialize(raw) {
            Ok(song) if !song.title.trim().is_empty() => song,
            _ => {
                summary.skipped += 1;
                continue;
            }
        };
        summary.newer |= unknown_fields(raw, &song);
        let key = db::song_key(&song.title, &song.lyrics);
        let track_id = song.track_id.and_then(|t| media.get(&t).copied());
        let theme_id = song.theme_id.and_then(|t| themes.get(&t).copied());
        let new = Song { id: 0, theme_id, track_id, ..song.clone() };
        let mine = other.get(&key).copied();
        let same = match (keys.get(&key), mine) {
            (None, Some(mine)) if words == Words::Mine && db.song(mine)?.is_some() => Some(mine),
            (same, _) => same.copied(),
        };
        let id = match (same, mine) {
            (Some(id), _) => {
                summary.songs_reused += 1;
                // The song stays as it is here, but a track planned for it isn't lost.
                track_id.map_or(Ok(()), |track| db.fill_song_track(id, track))?;
                id
            }
            (_, Some(mine)) if words == Words::New && db.change_words(mine, &new)? => {
                summary.songs_changed.push(mine);
                keys.insert(key, mine);
                mine
            }
            _ => {
                let id = db.save_song(&new)?;
                keys.insert(key, id);
                summary.songs_added += 1;
                id
            }
        };
        songs.insert(song.id, id);
    }

    let bibles = db.bibles()?;
    let bible_theme: Option<i64> = db.setting("bible_theme")?.and_then(|v| v.parse().ok());
    let mut rows = vec![];
    for (ix, raw) in content.items.iter().enumerate() {
        if !raw.get("kind").is_some_and(Value::is_string) {
            summary.skipped += 1;
            continue;
        }
        let Ok(known) = ServiceItem::deserialize(raw) else {
            // A kind this version doesn't know travels as it was and shows as unavailable.
            summary.newer = true;
            rows.push(raw.to_string());
            continue;
        };
        // Ids from the other library mean nothing here: each is mapped, else cleared.
        let mut value = raw.clone();
        if let Some(old) = value.get("theme_id").and_then(Value::as_i64) {
            value["theme_id"] = themes.get(&old).map_or(Value::Null, |&id| id.into());
        }
        match &known.item {
            // 0 = no song: listed by its title as deleted.
            Item::Song { song_id, .. } => value["song_id"] = songs.get(song_id).copied().unwrap_or(0).into(),
            // 0 = a file not in the package: listed as deleted.
            Item::Media { ids, .. } => {
                value["ids"] = ids.iter().map(|id| media.get(id).copied().unwrap_or(0)).collect::<Vec<i64>>().into()
            }
            Item::Passage { label, .. } => {
                let passage = content.passages.iter().find(|p| p.item == ix);
                // The second translation by name too; one not installed here is left off.
                let second = passage.and_then(|p| p.second.as_ref()).and_then(|name| bibles.iter().find(|b| &b.1 == name));
                match second {
                    Some(&(id, _)) => value["second_bible_id"] = id.into(),
                    None => _ = value.as_object_mut().and_then(|fields| fields.remove("second_bible_id")),
                }
                match passage {
                    // Unavailable where it was exported too: it stays so (no translation has id 0).
                    None => value["bible_id"] = 0.into(),
                    Some(p) => match bibles.iter().find(|b| b.1 == p.translation) {
                        Some(&(id, _)) => value["bible_id"] = id.into(),
                        None => {
                            let text: Vec<String> = p.verses.iter().map(|(n, text)| format!("{n} {text}")).collect();
                            let title = format!("{label} ({})", p.translation);
                            let item = Item::Custom { title, text: text.join("\n\n"), theme_id: bible_theme, advance: None };
                            value = serde_json::to_value(ServiceItem { item, ..known.clone() })?;
                            summary.converted += 1;
                            if !summary.missing_translations.contains(&p.translation) {
                                summary.missing_translations.push(p.translation.clone());
                            }
                        }
                    },
                }
            }
            _ => {}
        }
        // Untrusted: a length the editor could set (1 to 999 minutes), else none.
        if known.planned_minutes.is_some_and(|m| !(1..=999).contains(&m)) {
            _ = value.as_object_mut().and_then(|fields| fields.remove("planned_minutes"));
        }
        rows.push(value.to_string());
    }

    let id = db.create_service(name)?;
    if let Some(date) = content.date.as_deref().filter(|d| is_iso_date(d)) {
        db.set_service_date(id, Some(date))?;
    }
    // Untrusted: a time of day or nothing.
    db.set_service_start(id, content.start.filter(|&m| m < 24 * 60))?;
    db.insert_service_rows(id, &rows)?;
    Ok((id, summary))
}

/// Maps each packed theme's id to a theme here: one with its name (or an earlier import's
/// "<name> (imported)") that looks the same, else a new one under the first of those names not
/// taken. A new theme's background file is copied into the media folder.
fn prepare_themes(prepared: &mut Prepared, root: &Path, packed: &[PackedTheme]) -> Result<()> {
    let Prepared { here, themes: ids, new_themes, summary, copied, .. } = prepared;
    let mut existing = here.themes.clone();
    let mut copies = HashMap::<PathBuf, PathBuf>::new();
    for p in packed {
        let Ok(mut theme) = Theme::deserialize(&p.data) else {
            summary.skipped += 1;
            continue;
        };
        summary.newer |= unknown_fields(&p.data, &theme);
        // A name with a path in it is refused, never followed.
        let file = match media_path(&theme.background) {
            Some(rel) => inside(root, &Path::new(MEDIA).join(rel))?,
            None => None,
        };
        if media_path(&theme.background).is_some() && file.is_none() {
            summary.skipped += 1;
        }
        let base = if p.name.trim().is_empty() { "Theme" } else { p.name.trim() };
        let id = 'named: {
            for n in 0.. {
                let candidate = match n {
                    0 => base.to_string(),
                    1 => format!("{base} (imported)"),
                    n => format!("{base} (imported {n})"),
                };
                let mut named = existing.iter().filter(|t| t.name == candidate).peekable();
                if named.peek().is_some() {
                    if let Some(same) = named.find(|t| same_look(t, &theme, file.as_deref())) {
                        summary.themes_reused += 1;
                        break 'named same.id;
                    }
                    continue;
                }
                if let (Some(src), Some(path)) = (&file, media_path_mut(&mut theme.background)) {
                    if !copies.contains_key(src) {
                        let copy = db::import_media(&here.media_dir, src)?;
                        copied.push(copy.clone());
                        copies.insert(src.clone(), copy);
                        summary.media += 1;
                    }
                    path.clone_from(&copies[src]);
                }
                let theme = Theme { id: 0, name: candidate, ..theme };
                // Saved by `import_prepared`; until then known by its place.
                let id = -(new_themes.len() as i64) - 1;
                existing.push(Theme { id, ..theme.clone() });
                new_themes.push(theme);
                summary.themes_added += 1;
                break 'named id;
            }
            unreachable!()
        };
        ids.insert(p.id, id);
    }
    Ok(())
}

/// Maps each packed media file's id to one in the media bin here: one with the same name, kind and
/// bytes, else a copy, read again (length, pages) rather than trusting the package.
fn prepare_media_files(prepared: &mut Prepared, root: &Path, packed: &[PackedMedia]) -> Result<()> {
    let Prepared { here, media: ids, new_media, summary, copied, .. } = prepared;
    for p in packed {
        // A name with a path in it is refused, never followed.
        let (Some(kind), Some(file)) = (MediaKind::parse(&p.kind), inside(root, &Path::new(MEDIA).join(&p.file))?) else {
            summary.skipped += 1;
            continue;
        };
        if let Some(same) = here.media.iter().find(|m| (&m.name, m.kind) == (&p.name, kind) && same_bytes(&m.path, &file)) {
            ids.insert(p.id, same.id);
            continue;
        }
        let path = db::import_media(&here.media_dir, &file)?;
        let Ok((duration_ms, pages)) = crate::media::probe(&path, kind) else {
            // Nothing will list it.
            _ = std::fs::remove_file(&path);
            summary.skipped += 1;
            continue;
        };
        copied.push(path.clone());
        let name = if p.name.trim().is_empty() { "Media".into() } else { p.name.clone() };
        ids.insert(p.id, -(new_media.len() as i64) - 1);
        new_media.push(Media { id: 0, name, path, kind, duration_ms, pages, clip: p.clip });
        summary.media += 1;
    }
    Ok(())
}

fn media_path(background: &Background) -> Option<&Path> {
    match background {
        Background::Image(p) | Background::Video(p) => Some(p),
        Background::Color(_) => None,
    }
}

fn media_path_mut(background: &mut Background) -> Option<&mut PathBuf> {
    match background {
        Background::Image(p) | Background::Video(p) => Some(p),
        Background::Color(_) => None,
    }
}

/// Whether `here`, a theme in this library, looks like `packed`, whose background file in the
/// package is `file`: the same settings, and a background file with the same bytes.
fn same_look(here: &Theme, packed: &Theme, file: Option<&Path>) -> bool {
    let settings = |t: &Theme| {
        let mut t = Theme { id: 0, name: String::new(), ..t.clone() };
        if let Some(path) = media_path_mut(&mut t.background) {
            *path = PathBuf::new();
        }
        t
    };
    settings(here) == settings(packed)
        && match (media_path(&here.background), file) {
            (None, _) => true,
            (Some(mine), Some(theirs)) => same_bytes(mine, theirs),
            // Not in the package: the same name will have to do.
            (Some(mine), None) => media_path(&packed.background).and_then(Path::file_name) == mine.file_name(),
        }
}

/// Whether two files hold the same bytes.
fn same_bytes(a: &Path, b: &Path) -> bool {
    let (Ok(mut a), Ok(mut b)) = (File::open(a), File::open(b)) else { return false };
    let len = |f: &File| f.metadata().map(|m| m.len()).ok();
    if len(&a) != len(&b) {
        return false;
    }
    let (mut x, mut y) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let n = match a.read(&mut x) {
            Ok(0) => return true,
            Ok(n) => n,
            Err(_) => return false,
        };
        if b.read_exact(&mut y[..n]).is_err() || x[..n] != y[..n] {
            return false;
        }
    }
}

/// `yyyy-mm-dd` in digits; the services menu sorts dates as text.
fn is_iso_date(date: &str) -> bool {
    date.len() == 10 && date.bytes().enumerate().all(|(i, c)| if i == 4 || i == 7 { c == b'-' } else { c.is_ascii_digit() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::zip_dir;
    use crate::bible::{Book, ParsedBible, Verse};

    fn bible(name: &str) -> ParsedBible {
        let verse = |verse, text: &str| Verse { book: 43, chapter: 3, verse, last: verse, text: format!("{text} ({name})") };
        ParsedBible {
            copyright: String::new(),
            name: name.into(),
            books: vec![Book { number: 43, name: "John".into() }],
            verses: vec![verse(15, "Whoever believes"), verse(16, "For God so loved"), verse(17, "Not to condemn")],
        }
    }

    fn passage(bible_id: i64, verse_start: Option<u32>, verse_end: Option<u32>, label: &str) -> ServiceItem {
        let label = label.into();
        ServiceItem::new(Item::Passage { bible_id, book: 43, chapter: 3, verse_start, verse_end, label, second_bible_id: None, more: vec![] })
    }

    fn song(title: &str, lyrics: &str) -> Song {
        Song { title: title.into(), lyrics: lyrics.into(), ..Song::default() }
    }

    /// A theme called `name` in `db`, looking like the default but for `text_color`.
    fn theme(db: &Db, name: &str, text_color: u32, background: Background) -> i64 {
        db.save_theme(&Theme { name: name.into(), text_color, background, ..Theme::default() }).unwrap()
    }

    /// The path `name` in a new folder of its own, deleted with it when dropped.
    struct TempFile {
        path: PathBuf,
        _dir: TempDir,
    }

    impl std::ops::Deref for TempFile {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.path
        }
    }

    impl AsRef<Path> for TempFile {
        fn as_ref(&self) -> &Path {
            &self.path
        }
    }

    fn temp_file(name: &str) -> TempFile {
        let dir = TempDir::new("package-test").unwrap();
        TempFile { path: dir.join(name), _dir: dir }
    }

    /// Exports service `id` of `db` and reads the package back.
    fn round_trip(db: &Db, id: i64) -> Package {
        let path = temp_file(&file_name("Sunday", "2026-12-13"));
        pack(db, id).unwrap().write(&path).unwrap();
        read(&path).unwrap()
    }

    /// A package written by hand: `files` (path, contents) zipped as an export is.
    fn crafted(files: &[(&str, &str)]) -> TempFile {
        let mut file = temp_file("crafted");
        for (path, contents) in files {
            let path = file.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }
        let zip = file.with_extension(EXTENSION);
        zip_dir(&file, false, &zip).unwrap();
        file.path = zip;
        file
    }

    const MANIFEST_V1: &str = r#"{"format": 1, "app_version": "0.1.0", "exported": "2026-12-12T10:00:00"}"#;

    #[test]
    fn round_trip_reuses_adds_and_converts() {
        let a = Db::open_in_memory().unwrap();
        let kjv = a.import_bible(&bible("KJV")).unwrap();
        let niv = a.import_bible(&bible("NIV")).unwrap();
        let image = a.media_dir().join("dawn.jpg");
        std::fs::write(&image, b"not really a jpeg").unwrap();
        let blue = theme(&a, "Blue", 0x0000ff, Background::Image(image.clone()));
        let plain = theme(&a, "Plain", 0x123456, Background::Color(0));
        let default = a.themes().unwrap()[0].id;
        let grace = Song {
            author: "John Newton".into(),
            theme_id: Some(blue),
            key: "G".into(),
            tempo: 72,
            tags: "hymn, grace".into(),
            songbook_number: "123".into(),
            notes: "Slow intro".into(),
            max_lines: Some(2),
            arrangements: vec![("Short".into(), "V1".into())],
            ..song("Amazing Grace", "[Verse 1]\nAmazing grace")
        };
        let grace = a.save_song(&grace).unwrap();
        let great = a.save_song(&song("How Great", "O Lord my God")).unwrap();
        let service = a.create_service("Sunday").unwrap();
        a.set_service_date(service, Some("2026-12-13")).unwrap();
        a.set_service_start(service, Some(10 * 60 + 30)).unwrap();
        let unknown = r#"{"kind":"poll","question":"Coffee?","note":"from the future"}"#;
        let items = vec![
            ServiceItem::new(Item::Header { title: "Worship".into() }),
            ServiceItem {
                note: "Start in G".into(),
                planned_minutes: Some(4),
                band_note: "Capo 2".into(),
                stage_layout: Some("chords".into()),
                ..ServiceItem::new(Item::Song {
                    song_id: grace,
                    title: "Amazing Grace".into(),
                    arrangement: Some("Short".into()),
                    theme_id: Some(plain),
                    max_lines: Some(1),
                    hide_translation: true,
                })
            },
            ServiceItem::new(Item::song(great, "How Great".into())),
            // Its second translation isn't installed where it goes: it arrives without one.
            second(passage(kjv, Some(16), Some(17), "John 3:16–17"), niv),
            ServiceItem { note: "Read slowly".into(), ..passage(niv, Some(16), None, "John 3:16") },
            ServiceItem::new(Item::Custom { title: "Welcome".into(), text: "Hello".into(), theme_id: Some(plain), advance: None }),
            ServiceItem::new(Item::Countdown { label: "Starting".into(), minutes: 5, until: None, theme_id: Some(default) }),
            ServiceItem::new(Item::Unknown(unknown.into())),
        ];
        a.save_service_items(service, &items).unwrap();
        let package = round_trip(&a, service);
        assert_eq!(package.name(), "Sunday");

        // The receiver has KJV but not NIV, "How Great" (spelt differently), and another "Plain".
        let b = Db::open_in_memory().unwrap();
        b.import_bible(&bible("ESV")).unwrap();
        let b_kjv = b.import_bible(&bible("KJV")).unwrap();
        let b_great = b.save_song(&song("how great ", "O Lord my God")).unwrap();
        let b_plain = theme(&b, "Plain", 0xffffff, Background::Color(0x333333));
        let b_default = b.themes().unwrap()[0].id;
        b.set_setting("bible_theme", &b_default.to_string()).unwrap();

        let (id, summary) = import(&b, &package, "Sunday").unwrap();
        let expected = Summary {
            songs_added: 1,
            songs_reused: 1,
            songs_changed: vec![],
            themes_added: 2,
            themes_reused: 1,
            media: 1,
            converted: 1,
            missing_translations: vec!["NIV".into()],
            skipped: 0,
            newer: true,
        };
        assert_eq!(summary, expected);
        assert!(summary.message("Sunday").starts_with("Imported \"Sunday\": 1 song added, 1 song already in the library"));
        assert_eq!(b.services().unwrap()[0], (id, "Sunday".to_string(), Some("2026-12-13".to_string()), Some(630)));

        let themes = b.themes().unwrap();
        let named = |name: &str| themes.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("no theme {name}"));
        assert_eq!(named("Plain").id, b_plain);
        assert_eq!(named("Plain (imported)").text_color, 0x123456);
        let Background::Image(copy) = &named("Blue").background else { panic!("Blue lost its image") };
        assert!(copy.starts_with(b.media_dir()));
        assert_eq!(std::fs::read(copy).unwrap(), b"not really a jpeg");

        let got = b.service_items(id).unwrap();
        assert_eq!(got.len(), items.len());
        assert_eq!(got[0].item, Item::Header { title: "Worship".into() });
        let Item::Song { song_id, ref arrangement, theme_id, max_lines, hide_translation, .. } = got[1].item else {
            panic!("not a song: {:?}", got[1])
        };
        // The item's own choices come along, its theme mapped to the copy here.
        assert_eq!((arrangement.as_deref(), theme_id, max_lines), (Some("Short"), Some(named("Plain (imported)").id), Some(1)));
        assert!(hide_translation);
        assert_eq!((got[1].note.as_str(), got[1].planned_minutes), ("Start in G", Some(4)));
        assert_eq!((got[1].band_note.as_str(), got[1].stage_layout.as_deref()), ("Capo 2", Some("chords")));
        // Items without a length arrive without one.
        assert!(got[2..].iter().all(|it| it.planned_minutes.is_none()));
        let b_grace = b.song(song_id).unwrap().unwrap();
        assert_eq!((b_grace.key.as_str(), b_grace.tempo, b_grace.tags.as_str()), ("G", 72, "hymn, grace"));
        assert_eq!((b_grace.notes.as_str(), b_grace.max_lines, b_grace.theme_id), ("Slow intro", Some(2), Some(named("Blue").id)));
        assert_eq!(b_grace.arrangements, [("Short".to_string(), "V1".to_string())]);
        assert_eq!(got[2].item, Item::song(b_great, "How Great".into()));
        assert_eq!(got[3].item, passage(b_kjv, Some(16), Some(17), "John 3:16–17").item);
        let converted = Item::Custom {
            title: "John 3:16 (NIV)".into(),
            text: "16 For God so loved (NIV)".into(),
            theme_id: Some(b_default),
            advance: None,
        };
        assert_eq!((&got[4].item, got[4].note.as_str()), (&converted, "Read slowly"));
        let Item::Custom { theme_id, .. } = got[5].item else { panic!("not a custom slide") };
        assert_eq!(theme_id, Some(named("Plain (imported)").id));
        let Item::Countdown { theme_id, .. } = got[6].item else { panic!("not a countdown") };
        assert_eq!(theme_id, Some(b_default));
        let Item::Unknown(raw) = &got[7].item else { panic!("unknown item lost") };
        assert_eq!(serde_json::from_str::<Value>(raw).unwrap(), serde_json::from_str::<Value>(unknown).unwrap());

        // Importing it again adds nothing but the service: the earlier import's themes match.
        let (_, again) = import(&b, &package, "Sunday (2)").unwrap();
        assert_eq!((again.songs_added, again.songs_reused, again.themes_added, again.themes_reused), (0, 2, 0, 3));
        assert_eq!((again.media, b.themes().unwrap().len()), (0, themes.len()));
    }

    /// `it`, a passage, with `bible` as its second translation.
    fn second(mut it: ServiceItem, bible: i64) -> ServiceItem {
        if let Item::Passage { second_bible_id, .. } = &mut it.item {
            *second_bible_id = Some(bible);
        }
        it
    }

    #[test]
    fn a_passage_in_parts_travels_whole() {
        let a = Db::open_in_memory().unwrap();
        let kjv = a.import_bible(&bible("KJV")).unwrap();
        let service = a.create_service("Sunday").unwrap();
        let mut list = passage(kjv, Some(15), Some(15), "John 3:15, 17");
        if let Item::Passage { more, .. } = &mut list.item {
            *more = vec![(3, 17, 17)];
        }
        a.save_service_items(service, &[list.clone()]).unwrap();
        let package = round_trip(&a, service);
        assert_eq!(package.content.passages[0].verses.iter().map(|v| v.0).collect::<Vec<_>>(), [15, 17]);
        // Said at the top, where older versions look for what they don't know, and only then.
        assert!(package.content.newer_items && !package.newer);
        assert_eq!(serde_json::to_value(Content::default()).unwrap().get("newer_items"), None);
        for advance in [None, Some(8)] {
            let notices = Item::Custom { title: "".into(), text: "One\n\nTwo".into(), theme_id: None, advance };
            let service = a.create_service("Notices").unwrap();
            a.save_service_items(service, &[ServiceItem::new(notices)]).unwrap();
            assert_eq!(round_trip(&a, service).content.newer_items, advance.is_some());
        }
        // A video that starts or ends elsewhere than its file: an older version would show what was cut off.
        let path = a.media_dir().join("clip.mp4");
        std::fs::write(&path, b"a video").unwrap();
        let clip = Media { id: 0, name: "Clip".into(), path, kind: MediaKind::Video, duration_ms: 0, pages: 0, clip: Clip::default() };
        let id = a.add_media(&clip).unwrap();
        let service = a.create_service("Clip").unwrap();
        let show = Item::Media { ids: vec![id], name: "Clip".into(), fill: false, advance: None, repeat: false };
        a.save_service_items(service, &[ServiceItem::new(show)]).unwrap();
        for (clip, newer) in [
            (Clip { volume: 0.5, ..Clip::default() }, false),
            (Clip { start_ms: 12_000, ..Clip::default() }, true),
            (Clip { end_ms: 65_000, ..Clip::default() }, true),
        ] {
            a.set_media_clip(id, clip).unwrap();
            let content = round_trip(&a, service).content;
            assert_eq!((content.newer_items, content.media[0].clip), (newer, clip));
        }

        let b = Db::open_in_memory().unwrap();
        b.import_bible(&bible("ADB")).unwrap();
        let b_kjv = b.import_bible(&bible("KJV")).unwrap();
        let (id, summary) = import(&b, &package, "Sunday").unwrap();
        if let Item::Passage { bible_id, .. } = &mut list.item {
            *bible_id = b_kjv;
        }
        assert_eq!((&b.service_items(id).unwrap()[0].item, summary.newer), (&list.item, false));

        // Without its Bible: the verses of both parts, named by the whole list.
        let c = Db::open_in_memory().unwrap();
        let (id, _) = import(&c, &package, "Sunday").unwrap();
        let Item::Custom { title, text, .. } = &c.service_items(id).unwrap()[0].item else { panic!("not a custom slide") };
        assert_eq!((title.as_str(), text.as_str()), ("John 3:15, 17 (KJV)", "15 Whoever believes (KJV)\n\n17 Not to condemn (KJV)"));
    }

    #[test]
    fn second_translations_match_by_name_and_song_translations_travel() {
        let a = Db::open_in_memory().unwrap();
        let (kjv, adb) = (a.import_bible(&bible("KJV")).unwrap(), a.import_bible(&bible("ADB")).unwrap());
        let translation = "[Verse 1]\nSublime gracia".to_string();
        let grace = Song { translation, ..song("Amazing Grace", "[Verse 1]\nAmazing grace") };
        let grace = a.save_song(&grace).unwrap();
        let service = a.create_service("Sunday").unwrap();
        let song_item = ServiceItem::new(Item::song(grace, "Amazing Grace".into()));
        let items = [song_item, second(passage(kjv, Some(16), None, "John 3:16"), adb)];
        a.save_service_items(service, &items).unwrap();
        let package = round_trip(&a, service);

        // Installed in another order here, so with other ids.
        let b = Db::open_in_memory().unwrap();
        let b_adb = b.import_bible(&bible("ADB")).unwrap();
        let b_kjv = b.import_bible(&bible("KJV")).unwrap();
        assert_ne!((b_kjv, b_adb), (kjv, adb));
        let (id, _) = import(&b, &package, "Sunday").unwrap();
        let got = b.service_items(id).unwrap();
        assert_eq!(got[1].item, second(passage(b_kjv, Some(16), None, "John 3:16"), b_adb).item);
        let Item::Song { song_id, .. } = got[0].item else { panic!("not a song") };
        assert_eq!(b.song(song_id).unwrap().unwrap().translation, "[Verse 1]\nSublime gracia");
        assert_eq!(b.search_songs("sublime").unwrap().len(), 1);
    }

    #[test]
    fn media_items_carry_their_files() {
        let file = |db: &Db, name: &str, bytes: &[u8]| {
            let path = db.media_dir().join(name);
            std::fs::write(&path, bytes).unwrap();
            db.add_media(&Media { id: 0, name: name.into(), path, kind: MediaKind::Image, duration_ms: 0, pages: 0, clip: Clip::default() }).unwrap()
        };
        let a = Db::open_in_memory().unwrap();
        let (dawn, dusk) = (file(&a, "dawn.png", b"dawn"), file(&a, "dusk.png", b"dusk"));
        let clip = Clip { volume: 0.25, start_ms: 12_000, end_ms: 65_000 };
        for id in [dawn, dusk] {
            a.set_media_clip(id, clip).unwrap();
        }
        let service = a.create_service("Sunday").unwrap();
        // 99: deleted from the bin before the export.
        let show = |ids| Item::Media { ids, name: "Welcome".into(), fill: true, advance: Some(8), repeat: false };
        a.save_service_items(service, &[ServiceItem::new(show(vec![dawn, dusk, 99]))]).unwrap();
        let package = round_trip(&a, service);

        // The receiver has dawn already (same name and bytes), not dusk.
        let b = Db::open_in_memory().unwrap();
        let b_dawn = file(&b, "dawn.png", b"dawn");
        let (id, summary) = import(&b, &package, "Sunday").unwrap();
        assert_eq!((summary.media, summary.skipped), (1, 0));
        let media = b.media().unwrap();
        let b_dusk = media.iter().find(|m| m.name == "dusk.png").unwrap();
        // A new file comes with its volume, start and end; one here already keeps its own.
        assert_eq!(media.iter().map(|m| (m.id, m.clip)).collect::<Vec<_>>(), [(b_dawn, Clip::default()), (b_dusk.id, clip)]);
        assert_eq!(std::fs::read(&b_dusk.path).unwrap(), b"dusk");
        assert!(b_dusk.path.starts_with(b.media_dir()));
        assert_eq!(b.service_items(id).unwrap()[0].item, show(vec![b_dawn, b_dusk.id, 0]));

        // A file named out of the package is refused, the import with it.
        let content = r#"{"items":[],"media":[{"id":1,"name":"x","kind":"image","file":"../../etc/hosts"}]}"#;
        let zip = crafted(&[("manifest.json", MANIFEST_V1), ("service.json", content)]);
        assert!(import(&b, &read(&zip).unwrap(), "Bad").is_err());
    }

    #[test]
    fn songs_bring_their_backing_tracks() {
        // Pictures stand in for audio files: nothing here plays them, and a picture needs no probing.
        let file = |db: &Db, name: &str, bytes: &[u8]| {
            let path = db.media_dir().join(name);
            std::fs::write(&path, bytes).unwrap();
            db.add_media(&Media { id: 0, name: name.into(), path, kind: MediaKind::Image, duration_ms: 0, pages: 0, clip: Clip::default() }).unwrap()
        };
        let a = Db::open_in_memory().unwrap();
        _ = file(&a, "other.png", b"other");
        let track_id = Some(file(&a, "click.png", b"click"));
        let service = a.create_service("Sunday").unwrap();
        let items = ["New", "Here", "Here with its own"].map(|title| {
            let id = a.save_song(&Song { track_id, ..song(title, "words") }).unwrap();
            ServiceItem::new(Item::song(id, title.into()))
        });
        a.save_service_items(service, &items).unwrap();
        let package = round_trip(&a, service);

        let b = Db::open_in_memory().unwrap();
        let own = Some(file(&b, "own.png", b"own"));
        b.save_song(&song("Here", "words")).unwrap();
        b.save_song(&Song { track_id: own, ..song("Here with its own", "words") }).unwrap();
        let (_, summary) = import(&b, &package, "Sunday").unwrap();
        assert_eq!((summary.songs_added, summary.songs_reused, summary.media, summary.newer), (1, 2, 1, false));
        let click = b.media().unwrap().iter().find(|m| m.name == "click.png").map(|m| m.id);
        assert!(click.is_some());
        let tracks: Vec<_> = b.search_songs("").unwrap().into_iter().map(|s| (s.title, s.track_id)).collect();
        assert_eq!(tracks, [("Here".into(), click), ("Here with its own".into(), own), ("New".into(), click)]);
    }

    #[test]
    fn files_are_prepared_on_another_thread_and_undone_unless_saved() {
        let file = |db: &Db, name: &str, bytes: &[u8]| {
            let path = db.media_dir().join(name);
            std::fs::write(&path, bytes).unwrap();
            db.add_media(&Media { id: 0, name: name.into(), path, kind: MediaKind::Image, duration_ms: 0, pages: 0, clip: Clip::default() }).unwrap()
        };
        let a = Db::open_in_memory().unwrap();
        let (dawn, dusk) = (file(&a, "dawn.png", b"dawn"), file(&a, "dusk.png", b"dusk"));
        let service = a.create_service("Sunday").unwrap();
        let show = |ids| Item::Media { ids, name: "Welcome".into(), fill: true, advance: None, repeat: false };
        a.save_service_items(service, &[ServiceItem::new(show(vec![dawn, dusk]))]).unwrap();
        let package = round_trip(&a, service);
        let b = Db::open_in_memory().unwrap();
        let b_dawn = file(&b, "dawn.png", b"dawn");
        let listing = |db: &Db| std::fs::read_dir(db.media_dir()).unwrap().count();
        let prepare_beside = |db: &Db, package: Package| {
            let here = Here::of(db).unwrap();
            std::thread::spawn(move || (prepare(&package, here).unwrap(), package)).join().unwrap()
        };

        // Prepared, never saved: the copy of dusk goes again and the library has nothing new.
        let (prepared, package) = prepare_beside(&b, package);
        assert_eq!(listing(&b), 2);
        drop(prepared);
        assert_eq!((listing(&b), b.media().unwrap().len()), (1, 1));

        // The file it reuses was deleted in between, or deleted and another added (the same id
        // again, maybe), or a theme edited: nothing done, its copies go, and it is prepared again.
        let (prepared, package) = prepare_beside(&b, package);
        b.delete_media(b_dawn).unwrap();
        assert!(import_prepared(&b, &package, prepared, "Sunday", &[], Words::Mine).unwrap().is_none());
        assert_eq!((listing(&b), b.media().unwrap().len(), b.services().unwrap().len()), (0, 0, 0));
        let (prepared, package) = prepare_beside(&b, package);
        let mut plain = b.themes().unwrap()[0].clone();
        plain.text_color ^= 1;
        b.save_theme(&plain).unwrap();
        assert!(import_prepared(&b, &package, prepared, "Sunday", &[], Words::Mine).unwrap().is_none());
        assert_eq!((listing(&b), b.services().unwrap().len()), (0, 0));

        // Saved: the copy stays.
        let (prepared, package) = prepare_beside(&b, package);
        let (id, summary) = import_prepared(&b, &package, prepared, "Sunday", &[], Words::Mine).unwrap().unwrap();
        assert_eq!((summary.media, listing(&b)), (2, 2));
        let ids: Vec<i64> = b.media().unwrap().iter().map(|m| m.id).collect();
        assert_eq!(b.service_items(id).unwrap()[0].item, show(ids));
    }

    #[test]
    fn a_packages_other_words_follow_the_answer() {
        const GRACE: &str = "Amazing grace how sweet the sound that saved a wretch like me I once was lost but now am found";
        let a = Db::open_in_memory().unwrap();
        // The sender has two versions: the likeliest is other words for the one here, the other a song of its own.
        let sent = ["one", "two and more"].map(|end| song("Amazing Grace", &format!("{GRACE} {end}")));
        let ids = sent.clone().map(|s| a.save_song(&s).unwrap());
        let service = a.create_service("Sunday").unwrap();
        a.save_service_items(service, &ids.map(|id| ServiceItem::new(Item::song(id, "AG".into())))).unwrap();
        let package = round_trip(&a, service);

        for words in [Words::New, Words::Mine, Words::Both] {
            let b = Db::open_in_memory().unwrap();
            let look = theme(&b, "Hymns", 0xffffff, Background::Color(0));
            let mine = Song { tags: "Hymn".into(), theme_id: Some(look), ..song("Amazing grace", GRACE) };
            let mine = Song { id: b.save_song(&mine).unwrap(), ..mine };
            let other = b.sort_songs(&package.songs().collect::<Vec<_>>()).unwrap().1;
            assert_eq!(other.iter().map(|o| (o.id, &o.song.lyrics)).collect::<Vec<_>>(), [(mine.id, &sent[0].lyrics)]);

            let (id, summary) = import_asked(&b, &package, "Sunday", &other, words).unwrap();
            // What each of the service's items shows.
            let shown: Vec<(i64, String)> = b.service_items(id).unwrap().into_iter().map(|item| {
                let Item::Song { song_id, .. } = item.item else { panic!("{item:?}") };
                (song_id, b.song(song_id).unwrap().unwrap().lyrics)
            }).collect();
            let counts = (summary.songs_added, summary.songs_reused, summary.songs_changed.len());
            let lyrics = |ix: usize| sent[ix].lyrics.clone();
            match words {
                Words::New => {
                    assert_eq!(counts, (1, 0, 1));
                    assert_eq!((shown[0].clone(), &shown[1].1), ((mine.id, lyrics(0)), &lyrics(1)));
                    let now = b.song(mine.id).unwrap().unwrap();
                    assert_eq!((now.tags.as_str(), now.theme_id), ("Hymn", Some(look)));
                    assert!(summary.message("Sunday").contains("new words for 1 song"));
                    let old = b.deleted_songs().unwrap().remove(0);
                    assert_eq!(b.restore_song(old.id).unwrap(), mine);
                }
                Words::Mine => {
                    assert_eq!(counts, (1, 1, 0));
                    assert_eq!((shown[0].clone(), &shown[1].1), ((mine.id, GRACE.to_string()), &lyrics(1)));
                }
                Words::Both => {
                    assert_eq!(counts, (2, 0, 0));
                    assert_eq!([&shown[0].1, &shown[1].1], [&lyrics(0), &lyrics(1)]);
                    assert_eq!(b.song(mine.id).unwrap(), Some(mine));
                }
            }
        }

        // Deleted while the question was open: the service has its song all the same.
        for words in [Words::New, Words::Mine] {
            let b = Db::open_in_memory().unwrap();
            let mine = b.save_song(&song("Amazing Grace", GRACE)).unwrap();
            let other = b.sort_songs(&package.songs().collect::<Vec<_>>()).unwrap().1;
            b.delete_song(mine).unwrap();
            let (_, summary) = import_asked(&b, &package, "Sunday", &other, words).unwrap();
            assert_eq!((summary.songs_added, b.deleted_songs().unwrap().len()), (2, 1));
        }

        // The song here is in the package too, as it is: nothing to ask, the other version is added beside it.
        let b = Db::open_in_memory().unwrap();
        let mine = b.save_song(&sent[0]).unwrap();
        assert!(b.sort_songs(&package.songs().collect::<Vec<_>>()).unwrap().1.is_empty());
        let (_, summary) = import(&b, &package, "Sunday").unwrap();
        assert_eq!((summary.songs_added, summary.songs_reused, b.song(mine).unwrap().unwrap().lyrics), (1, 1, sent[0].lyrics.clone()));
    }

    #[test]
    fn a_file_that_cant_be_read_leaves_no_copy() {
        let a = Db::open_in_memory().unwrap();
        let path = a.media_dir().join("order of service.pdf");
        std::fs::write(&path, b"not a pdf").unwrap();
        let pdf = a.add_media(&Media { id: 0, name: "Order".into(), path, kind: MediaKind::Pdf, duration_ms: 0, pages: 1, clip: Clip::default() }).unwrap();
        let service = a.create_service("Sunday").unwrap();
        let show = Item::Media { ids: vec![pdf], name: "Order".into(), fill: true, advance: None, repeat: false };
        a.save_service_items(service, &[ServiceItem::new(show)]).unwrap();
        let b = Db::open_in_memory().unwrap();
        let (_, summary) = import(&b, &round_trip(&a, service), "Sunday").unwrap();
        assert_eq!((summary.media, summary.skipped), (0, 1));
        assert_eq!(std::fs::read_dir(b.media_dir()).map_or(0, |d| d.count()), 0, "no orphan in the media folder");
    }

    #[test]
    fn a_background_found_again_by_the_import_doesnt_make_it_start_over() {
        // Here, a theme saved before paths were relative: its video is gone from where it was, and
        // no media/loop.mp4 stands in for it yet.
        let b = Db::open_in_memory().unwrap();
        theme(&b, "Old loop", 0xffffff, Background::Video(PathBuf::from("/Users/old/Movies/loop.mp4")));
        // The package brings a loop.mp4, which its copy into media/ makes the old theme find.
        let a = Db::open_in_memory().unwrap();
        let video = a.media_dir().join("loop.mp4");
        std::fs::write(&video, b"a new loop").unwrap();
        let looped = theme(&a, "Loop", 0xffffff, Background::Video(video));
        let service = a.create_service("Sunday").unwrap();
        let welcome = Item::Custom { title: "".into(), text: "Welcome".into(), theme_id: Some(looped), advance: None };
        a.save_service_items(service, &[ServiceItem::new(welcome)]).unwrap();
        let package = round_trip(&a, service);
        let prepared = prepare(&package, Here::of(&b).unwrap()).unwrap();
        let (_, summary) = import_prepared(&b, &package, prepared, "Sunday", &[], Words::Mine).unwrap().expect("imported the first time");
        assert_eq!((summary.themes_added, summary.media), (1, 1));
        assert_eq!(std::fs::read(b.media_dir().join("loop.mp4")).unwrap(), b"a new loop");
    }

    #[test]
    fn packages_prepared_together_end_as_if_imported_one_after_another() {
        let a = Db::open_in_memory().unwrap();
        let video = a.media_dir().join("loop.mp4");
        std::fs::write(&video, b"the same background every week").unwrap();
        let looped = theme(&a, "Loop", 0xffffff, Background::Video(video.clone()));
        // As a picture: the import probes a video, and GStreamer (Linux) refuses these bytes as one.
        let clip = a.add_media(&Media { id: 0, name: "Loop".into(), path: video, kind: MediaKind::Image, duration_ms: 0, pages: 0, clip: Clip::default() });
        let service = a.create_service("Sunday").unwrap();
        let welcome = Item::Custom { title: "".into(), text: "Welcome".into(), theme_id: Some(looped), advance: None };
        let show = Item::Media { ids: vec![clip.unwrap()], name: "Loop".into(), fill: true, advance: None, repeat: true };
        a.save_service_items(service, &[ServiceItem::new(welcome), ServiceItem::new(show)]).unwrap();
        let weeks: Vec<Package> = (0..3).map(|_| round_trip(&a, service)).collect();
        let state = |db: &Db| {
            let names: Vec<String> = db.themes().unwrap().into_iter().map(|t| t.name).collect();
            (names, db.media().unwrap().len(), std::fs::read_dir(db.media_dir()).unwrap().count())
        };

        let one_by_one = Db::open_in_memory().unwrap();
        for (n, week) in weeks.iter().enumerate() {
            import(&one_by_one, week, &format!("Week {n}")).unwrap();
        }
        // Several at once (a drop, the Import dialog): each prepared against the library before any was saved.
        let together = Db::open_in_memory().unwrap();
        let mut waiting: Vec<(usize, Prepared)> =
            weeks.iter().enumerate().map(|(n, week)| (n, prepare(week, Here::of(&together).unwrap()).unwrap())).collect();
        while let Some((n, prepared)) = waiting.pop() {
            if import_prepared(&together, &weeks[n], prepared, &format!("Week {n}"), &[], Words::Mine).unwrap().is_none() {
                waiting.push((n, prepare(&weeks[n], Here::of(&together).unwrap()).unwrap()));
            }
        }
        assert_eq!(state(&together), state(&one_by_one));
        assert_eq!(state(&together).1, 1, "one copy of the video in the bin");
    }

    #[test]
    fn a_package_zip_keeps_its_layout() {
        let a = Db::open_in_memory().unwrap();
        let media = a.media_dir();
        std::fs::create_dir_all(media.join("sub")).unwrap();
        for name in ["dawn.jpg", "sub/dawn.jpg", "zebra.txt", "gone.png"] {
            std::fs::write(media.join(name), name).unwrap();
        }
        let blue = theme(&a, "Blue", 0x0000ff, Background::Image(media.join("dawn.jpg")));
        let add = |path: &str| {
            let file = media.join(path);
            a.add_media(&Media { id: 0, name: path.into(), path: file, kind: MediaKind::Image, duration_ms: 0, pages: 0, clip: Clip::default() }).unwrap()
        };
        let ids = vec![add("zebra.txt"), add("sub/dawn.jpg"), add("gone.png")];
        let service = a.create_service("Sunday").unwrap();
        let custom = Item::Custom { title: "".into(), text: "Hi".into(), theme_id: Some(blue), advance: None };
        let show = Item::Media { ids, name: "Show".into(), fill: false, advance: None, repeat: false };
        a.save_service_items(service, &[ServiceItem::new(custom), ServiceItem::new(show)]).unwrap();
        // A file gone by the time the package is written is left out.
        let packed = pack(&a, service).unwrap();
        std::fs::remove_file(media.join("gone.png")).unwrap();
        let path = temp_file("layout.wbservice");
        packed.write(&path).unwrap();
        let mut archive = zip::ZipArchive::new(File::open(&path).unwrap()).unwrap();
        let mut layout = vec![];
        for i in 0..archive.len() {
            let entry = archive.by_index_raw(i).unwrap();
            layout.push((entry.name().to_owned(), entry.compression() == zip::CompressionMethod::Stored));
        }
        // As every earlier version wrote it: the top's names sorted, `media/` flat and sorted, a clash
        // numbered; already-compressed kinds stored, by extension.
        let want = [
            ("manifest.json", false),
            ("media/", true),
            ("media/2-dawn.jpg", true),
            ("media/dawn.jpg", true),
            ("media/zebra.txt", false),
            ("service.json", false),
        ];
        assert_eq!(layout, want.map(|(n, s)| (n.to_string(), s)));
    }

    #[test]
    fn a_taken_theme_name_gets_imported_numbers() {
        let a = Db::open_in_memory().unwrap();
        let red = theme(&a, "Stage", 0xff0000, Background::Color(0));
        let service = a.create_service("Evening").unwrap();
        let custom = Item::Custom { title: "".into(), text: "Hi".into(), theme_id: Some(red), advance: None };
        a.save_service_items(service, &[ServiceItem::new(custom)]).unwrap();
        let package = round_trip(&a, service);

        let b = Db::open_in_memory().unwrap();
        theme(&b, "Stage", 0x00ff00, Background::Color(0));
        theme(&b, "Stage (imported)", 0x0000ff, Background::Color(0));
        let (_, summary) = import(&b, &package, "Evening").unwrap();
        assert_eq!((summary.themes_added, summary.themes_reused, summary.newer), (1, 0, false));
        let added = b.themes().unwrap().into_iter().find(|t| t.name == "Stage (imported 2)").unwrap();
        assert_eq!(added.text_color, 0xff0000);
    }

    #[test]
    fn a_newer_package_imports_what_this_version_knows() {
        let content = r#"{
            "name": "Future", "date": "next sunday", "start": 1440, "playlists": [1, 2],
            "items": [
                {"kind": "song", "song_id": 7, "title": "Grace", "arrangement": "Short", "planned_minutes": 4294967295},
                {"kind": "hologram", "id": 3},
                {"no_kind": true}
            ],
            "songs": [{"id": 7, "title": "Grace", "lyrics": "Amazing", "chords_key": "G"}, {"title": ""}],
            "themes": [{"id": 1, "name": "Broken", "data": {"text_color": "red"}}]
        }"#;
        let manifest = r#"{"format": 9, "app_version": "9.0", "exported": "2030-01-01T00:00:00", "signed": true}"#;
        let package = read(&crafted(&[(MANIFEST, manifest), (CONTENT, content)])).unwrap();
        let db = Db::open_in_memory().unwrap();
        let (id, summary) = import(&db, &package, "Future").unwrap();
        assert!(summary.newer && summary.warn());
        // The song without a title, the item without a kind and the broken theme.
        assert_eq!((summary.songs_added, summary.skipped), (1, 3));
        assert_eq!(db.services().unwrap()[0], (id, "Future".to_string(), None, None));
        let items = db.service_items(id).unwrap();
        assert_eq!(items.len(), 2);
        let grace = db.search_songs("Grace").unwrap()[0].id;
        // Its arrangement name is a field this version knows now.
        let short = Item::Song {
            song_id: grace,
            title: "Grace".into(),
            arrangement: Some("Short".into()),
            theme_id: None,
            max_lines: None,
            hide_translation: false,
        };
        assert_eq!(items[0].item, short);
        // A length no editor could set is dropped.
        assert_eq!(items[0].planned_minutes, None);
        assert!(matches!(&items[1].item, Item::Unknown(raw) if raw.contains("hologram")));
    }

    #[test]
    fn a_path_out_of_the_package_is_refused() {
        let theme_with = |path: &str| {
            format!(
                r#"{{"name": "Bad", "items": [{{"kind": "custom", "title": "", "text": "x", "theme_id": 1}}],
                "themes": [{{"id": 1, "name": "Evil", "data": {{"background": {{"Image": "{path}"}}}}}}]}}"#
            )
        };
        let db = Db::open_in_memory().unwrap();
        let themes = db.themes().unwrap().len();
        for path in ["../../../etc/hosts", "/etc/hosts", "sub/../../x.jpg"] {
            let package = read(&crafted(&[(MANIFEST, MANIFEST_V1), (CONTENT, &theme_with(path))])).unwrap();
            let e = import(&db, &package, "Bad").unwrap_err();
            assert!(format!("{e:#}").contains("outside"), "{path}: {e:#}");
        }
        // A link in the zip, and a link in the unpacked folder to a file outside it.
        let zip = crafted(&[(MANIFEST, MANIFEST_V1), (CONTENT, &theme_with("media/hosts.jpg"))]);
        let mut writer = zip::ZipWriter::new_append(File::options().read(true).write(true).open(&zip).unwrap()).unwrap();
        writer.add_symlink("media/hosts.jpg", "/etc/hosts", zip::write::SimpleFileOptions::default()).unwrap();
        writer.finish().unwrap();
        let e = read(&zip).err().expect("refused");
        assert!(format!("{e:#}").contains("is a link"), "{e:#}");
        #[cfg(unix)]
        {
            let root = zip.with_extension("").canonicalize().unwrap();
            std::os::unix::fs::symlink("/etc/hosts", root.join("hosts.jpg")).unwrap();
            let e = inside(&root, Path::new("hosts.jpg")).unwrap_err();
            assert!(format!("{e:#}").contains("links to a file outside"), "{e:#}");
        }
        // Nothing was added.
        assert!(db.services().unwrap().is_empty());
        assert_eq!(db.themes().unwrap().len(), themes);
        // Not a package at all.
        assert!(read(&crafted(&[("song.txt", "Amazing grace")])).is_err());
        assert!(read(&crafted(&[(MANIFEST, "[1, 2"), (CONTENT, "{}")])).is_err());
    }

    #[test]
    fn reads_a_package_made_by_ditto() {
        // `ditto -c -k --sequesterRsrc`, as earlier versions wrote packages: names not flagged
        // UTF-8, `__MACOSX/` and `._` entries, a .DS_Store.
        let package = read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ditto-package.wbservice")).unwrap();
        assert_eq!(package.name(), "Fixture");
        let root = &package.tmp.0;
        let file = |rel: &str| std::fs::read(inside(root, Path::new(rel)).unwrap().unwrap()).unwrap();
        assert_eq!(file("media/Café.mp4"), "café video".as_bytes());
        assert_eq!(file("media/찬양.png"), b"korean image");
        assert_eq!(file("media/nested/deep.txt"), b"deep bytes");
        let mut top: Vec<_> = std::fs::read_dir(root).unwrap().map(|e| e.unwrap().file_name()).collect();
        top.sort();
        assert_eq!(top, [MANIFEST, MEDIA, CONTENT]);
        let mut media: Vec<_> = std::fs::read_dir(root.join(MEDIA)).unwrap().map(|e| e.unwrap().file_name()).collect();
        media.sort();
        assert_eq!(media, ["Café.mp4", "nested", "찬양.png"]);
    }

    #[test]
    fn file_names_and_dates() {
        assert_eq!(file_name(" Sunday 12/13: AM ", "2026-12-13"), "Sunday 12-13- AM 2026-12-13.wbservice");
        assert!(is_package(Path::new("/x/Sunday.WBSERVICE")) && !is_package(Path::new("/x/Sunday.zip")));
        assert!(is_iso_date("2026-12-13") && !is_iso_date("2026-12-1x") && !is_iso_date("13.12.2026"));
    }

    /// The files `scripts/starter.py` builds in `assets/starter/`.
    #[test]
    fn the_starter_pack_is_sound() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/starter");
        let mut xml = vec![];
        flate2::read::GzDecoder::new(File::open(dir.join("kjv.xml.gz")).unwrap()).read_to_end(&mut xml).unwrap();
        let kjv = crate::bible::parse_bible(&xml, "").unwrap();
        assert_eq!((kjv.name.as_str(), kjv.books.len(), kjv.verses.len()), ("King James Version", 66, 31_102));
        let names: Vec<&str> = kjv.books.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, crate::bible::STANDARD_BOOKS);
        let text = |book, chapter, verse| {
            kjv.verses.iter().find(|v| (v.book, v.chapter, v.verse) == (book, chapter, verse)).unwrap().text.as_str()
        };
        // No psalm title, no paragraph mark; a word in italics is in its place.
        assert_eq!(text(19, 23, 1), "The LORD is my shepherd; I shall not want.");
        assert!(text(1, 1, 2).ends_with("and darkness was upon the face of the deep. And the Spirit of God moved upon the face of the waters."));
        assert!(!kjv.verses.iter().any(|v| v.text.contains(['¶', '[', '<', '\u{fffd}'])));

        let package = read(&dir.join("sample.wbservice")).unwrap();
        let db = Db::open_in_memory().unwrap();
        let bible = db.import_bible(&kjv).unwrap();
        let (id, summary) = import(&db, &package, package.name()).unwrap();
        let songs = db.search_songs("").unwrap();
        assert_eq!(summary, Summary { songs_added: 17, ..Summary::default() });
        assert_eq!(songs.len(), 17);
        for song in &songs {
            assert!(!song.author.is_empty() && song.notes.contains("Link: https://"), "{}", song.title);
            assert_eq!((song.copyright.as_str(), song.tags.as_str()), ("Public domain", "Sample"), "{}", song.title);
            assert_eq!(crate::song::arrangement_problems(&song.lyrics, &song.arrangement), [""; 0], "{}", song.title);
            let slides = crate::song::parse_slides(&song.lyrics, &song.arrangement, 0);
            assert!(!slides.is_empty() && slides.iter().all(|s| !s.label.is_empty() && s.text.lines().count() <= 4), "{}", song.title);
        }
        // An edited hymn needs the script run again.
        let mut sources = 0;
        for file in std::fs::read_dir(dir.join("hymns")).unwrap() {
            let source = std::fs::read_to_string(file.unwrap().path()).unwrap();
            let (head, lyrics) = source.split_once("\n\n").unwrap();
            assert!(songs.iter().any(|s| head.starts_with(&format!("Title: {}\n", s.title)) && s.lyrics == lyrics.trim()), "{head}");
            sources += 1;
        }
        assert_eq!(sources, 17);

        let items = db.service_items(id).unwrap();
        assert_eq!(items.len(), 7);
        let item_songs: Vec<Song> = items
            .iter()
            .filter_map(|i| if let Item::Song { song_id, .. } = i.item { db.song(song_id).unwrap() } else { None })
            .collect();
        assert_eq!(item_songs.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["Holy, Holy, Holy", "Amazing Grace"]);
        let short = item_songs[1].named_arrangement("short").unwrap();
        let slides = crate::song::parse_slides(&item_songs[1].lyrics, short, 0);
        assert_eq!(slides.len(), 3);
        assert_eq!(slides[0].text.lines().next(), Some("Amazing grace! how sweet the sound,"));
        assert!(slides[0].chords.starts_with("A[G]mazing"));
        let Item::Passage { bible_id, book, chapter, verse_start, verse_end, .. } = items[5].item else { panic!("{:?}", items[5]) };
        assert_eq!((bible_id, book, chapter, verse_start, verse_end), (bible, 43, 3, Some(16), Some(17)));
        assert_eq!(package.content.passages[0].verses, [(16, text(43, 3, 16).into()), (17, text(43, 3, 17).into())]);
    }
}
