//! Song library panel and song editor.
use super::*;
use crate::{find, song};
use gpui_kit::component::Placement;
use gpui_kit::component::button::{ButtonCustomVariant, ButtonVariant};
use gpui_kit::component::switch::Switch;
use gpui_kit::base::input::{MoveDown, MoveUp};
use gpui_kit::component::input::{InputEvent, Position, Textarea, TextareaState};
use std::cell::Cell;
use std::rc::Rc;

/// Most lines per slide the editor's menu offers for one song.
pub(super) const MAX_SONG_LINES: u32 = 10;

/// Lyric lines a song row's tooltip shows.
const TOOLTIP_LINES: usize = 4;

/// Song list state beside the search box.
#[derive(Default)]
pub(super) struct SongList {
    /// Every tag in the library, sorted.
    tags: Vec<String>,
    /// Tags a listed song must all have (case ignored); clicking a tag chip toggles it.
    filter: Vec<String>,
    /// When each song last reached the output, by song id: "Shown 7 Dec 2026" in the user's locale.
    last_shown: HashMap<i64, SharedString>,
    /// `Db::song_writes` when the list was last read.
    pub(super) writes: u64,
    /// Songs whose use is recorded today, so a slide of one costs no write.
    shown_today: ShownToday,
    /// The search running off the main thread for the text typed last; replacing it drops an older one's answer.
    search: Option<Task<()>>,
    /// The search box holds text typed since a song was last chosen with it or from the list: Enter takes the first
    /// result, not the loaded song.
    typed: bool,
    /// The text of the last search: the kit reports a change after Enter too, with the same text.
    text: SharedString,
    /// The text the listed songs were found by: the list keeps them until a newer search's answer lands.
    found_by: String,
    /// The listed songs only come close to that text (`Db::close_song_heads`).
    pub(super) close: bool,
    /// The lyric line each was found by, by song id, read as its row first draws (`listed_line`).
    lines: HashMap<i64, Option<SharedString>>,
}

/// The songs shown on one local day (days after 1970-01-01), and those not written yet.
#[derive(Default)]
struct ShownToday {
    day: i64,
    ids: std::collections::HashSet<i64>,
    /// Uses `show` noted, written once the slide reached the output (`record_song_uses`).
    pending: Vec<Song>,
}

impl ShownToday {
    /// Notes `song` shown on `day` the first time it is (a new day starts over); true when nothing else waits
    /// to be written, so a write is due.
    fn note(&mut self, day: i64, song: &Song) -> bool {
        if day != self.day {
            (self.day, self.ids) = (day, Default::default());
        }
        if !self.ids.insert(song.id) {
            return false;
        }
        self.pending.push(song.clone());
        self.pending.len() == 1
    }

    /// Writes the noted uses; the ids newly recorded. A failed write is forgotten, so the song's next slide that
    /// day tries again.
    fn record(&mut self, db: &crate::db::Db) -> Vec<i64> {
        let mut added = vec![];
        for song in std::mem::take(&mut self.pending) {
            match db.record_song_use(&song) {
                Ok(true) => added.push(song.id),
                Ok(false) => {}
                Err(e) => {
                    log::error!("can't record song use: {e:#}");
                    self.ids.remove(&song.id);
                }
            }
        }
        added
    }
}

pub(super) struct SongEditor {
    pub(super) original: Song,
    title: Entity<InputState>,
    author: Entity<InputState>,
    copyright: Entity<InputState>,
    ccli: Entity<InputState>,
    pub(super) arrangement: Entity<InputState>,
    lyrics: Entity<TextareaState>,
    translation: Entity<TextareaState>,
    /// None = the default song theme.
    theme_id: Option<i64>,
    alt_title: Entity<InputState>,
    songbook: Entity<InputState>,
    songbook_number: Entity<InputState>,
    key: Entity<InputState>,
    tempo: Entity<InputState>,
    tags: Entity<InputState>,
    notes: Entity<TextareaState>,
    /// None = the `max_lines` setting.
    max_lines: Option<u32>,
    pub(super) track_id: Option<i64>,
    /// Every order by name: Default (the song's `arrangement`) first, then the named ones. The
    /// Order field holds the text of `order_ix`; the others wait here (see `arrangements.rs`).
    pub(super) orders: Vec<(String, String)>,
    pub(super) order_ix: usize,
    /// The last *Clean up*, offered for Revert while the lyrics are still what it left.
    cleaned: Option<CleanedUp>,
    /// 0 = the Lyrics tab, 1 = Details.
    tab: usize,
    /// The Translation column beside the lyrics; hidden, its text is still saved.
    show_translation: bool,
    /// The editor's width at the last paint: the preview cards shrink so the form keeps room.
    width: Rc<Cell<Pixels>>,
    /// The preview's slides and the order problems, and what they were parsed from (`editor_preview`).
    preview: Option<EditorPreview>,
}

struct EditorPreview {
    of: PreviewOf,
    slides: Rc<[SlideItem]>,
    problems: Rc<[String]>,
}

/// What the editor's preview is parsed from: a draw parses again only when it changed.
#[derive(PartialEq)]
struct PreviewOf {
    lyrics: String,
    translation: String,
    arrangement: String,
    arrangements: Vec<(String, String)>,
    /// The order the preview plays: the one being edited.
    order: String,
    max_lines: Option<u32>,
    default_lines: usize,
    /// The problems are worded in it (`t!`).
    locale: String,
}

/// What *Clean up* did: its note for the operator, the lyrics before and after, and the fields it
/// filled with what it put there.
struct CleanedUp {
    note: SharedString,
    before: String,
    after: String,
    filled: Vec<(Entity<InputState>, String)>,
}

impl SongEditor {
    pub(super) fn value(&self, cx: &App) -> Song {
        let text = |s: &Entity<InputState>| s.read(cx).value().to_string();
        // The Order field edits order `order_ix`; the others wait in `orders`.
        let mut orders = self.orders.clone();
        orders[self.order_ix].1 = text(&self.arrangement);
        let arrangement = orders.remove(0).1;
        Song {
            id: self.original.id,
            title: text(&self.title),
            author: text(&self.author),
            copyright: text(&self.copyright),
            ccli: text(&self.ccli),
            arrangement,
            lyrics: self.lyrics.read(cx).value().to_string(),
            theme_id: self.theme_id,
            key: text(&self.key),
            tempo: text(&self.tempo).trim().parse().unwrap_or(0),
            tags: text(&self.tags),
            songbook: text(&self.songbook),
            songbook_number: text(&self.songbook_number),
            alt_title: text(&self.alt_title),
            notes: self.notes.read(cx).value().to_string(),
            max_lines: self.max_lines,
            track_id: self.track_id,
            arrangements: orders,
            translation: self.translation.read(cx).value().to_string(),
        }
    }
}

impl Operator {
    pub(super) fn on_song_search(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            // The list keeps the last answer until the new one lands (`find_songs`).
            InputEvent::Change => {
                let text = self.song_search.read(cx).value();
                if text != self.song_list.text {
                    self.song_list.typed = !text.trim().is_empty();
                    self.song_list.text = text;
                    self.find_songs(false, cx);
                }
            }
            // Enter: take the first song found, or the one chosen since typing, and get ready to go live.
            InputEvent::PressEnter { .. } => {
                self.finish_song_search(cx);
                let loaded = self.song.clone().filter(|_| !self.song_list.typed);
                if let Some(song) = loaded.or_else(|| self.full_song(self.songs.first()?.id)) {
                    let line = self.listed_line(song.id);
                    self.unless_unsaved(window, cx, move |this, window, cx| {
                        this.song_list.typed = false;
                        this.cue_song(song, line, true, window, cx);
                    });
                }
            }
            _ => {}
        }
    }

    /// Reads the song list, its tags and Shown dates again, after songs were added, changed or deleted.
    pub(super) fn reload_songs(&mut self, cx: &mut Context<Self>) {
        self.song_list.writes = self.db.song_writes();
        if let Ok(tags) = self.db.song_tags() {
            // A tag no song has any more stops filtering.
            self.song_list.filter.retain(|f| tags.iter().any(|t| same_tag(t, f)));
            self.song_list.tags = tags;
        }
        self.refresh_last_shown();
        // Now: a search still running may have read the library before the change, and its answer is dropped.
        self.find_songs(true, cx);
        cx.notify();
    }

    /// Searches for the text in the search box, off the main thread unless `now` (a keystroke, a tag chip): the
    /// list shows the answer when it lands and keeps the last one until then.
    fn find_songs(&mut self, now: bool, cx: &mut Context<Self>) {
        let query = self.song_search.read(cx).value().to_string();
        let search = move |db: &Db| db.find_songs(&query, usize::MAX).map(|(songs, close)| (songs, close, query));
        self.song_list.search = self.search_library(now, search, |this, found, cx| {
            this.song_list.search = None;
            this.show_songs(found, cx);
        }, cx);
    }

    /// The answer to a search still running, now: Enter and Up/Down act on the list for the text as typed.
    fn finish_song_search(&mut self, cx: &mut Context<Self>) {
        if self.song_list.search.take().is_some() {
            self.find_songs(true, cx);
        }
    }

    /// Lists the songs `found` (whether they only come close, the text they were found by) that have every chosen tag.
    /// The song list changes, and the centre when the list is
    /// or was empty: its welcome needs an empty list and search.
    fn show_songs(&mut self, found: anyhow::Result<(Vec<SongHead>, bool, String)>, cx: &mut Context<Self>) {
        let was_empty = self.songs.is_empty();
        // A failing search keeps the old list; errors surface on the next action that has a window.
        if let Ok((mut songs, close, found_by)) = found.inspect_err(|e| log::error!("song search: {e:#}")) {
            let filter = &self.song_list.filter;
            songs.retain(|s| filter.iter().all(|f| s.tag_list().any(|t| same_tag(t, f))));
            self.songs = songs;
            (self.song_list.close, self.song_list.found_by) = (close, found_by);
            self.song_list.lines.clear();
        }
        self.reset_song_rows();
        let center = was_empty || self.songs.is_empty();
        self.redraw([Some(&self.panes.library), center.then_some(&self.panes.center)], cx);
    }

    /// Runs `search` on the library's query-only second connection on a background thread, then `done` with its
    /// answer here. The returned task is the search: dropping it drops the answer, so whoever keeps the newest one
    /// never sees an older one land after it. With `now`, or for a library without a file (tests: no second
    /// connection), both run here at once on the main connection, and there is no task. So does `search` when the
    /// second connection won't open, after the background thread tried (once a session).
    fn search_library<T: Send + 'static>(
        &mut self,
        now: bool,
        search: impl FnOnce(&Db) -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Option<Task<()>> {
        let Some(file) = self.db.file().filter(|_| !now) else {
            let found = search(&self.db);
            done(self, found, cx);
            return None;
        };
        let reader = self.reader.clone();
        let found = cx.background_spawn(async move {
            let reader = reader.get_or_init(|| {
                let reader = Db::open_read_only(&file);
                reader.inspect_err(|e| log::error!("can't open the library to search: {e:#}")).ok().map(std::sync::Mutex::new)
            });
            match reader {
                Some(reader) => Ok(search(&reader.lock().unwrap_or_else(|e| e.into_inner()))),
                None => Err(search),
            }
        });
        let slow = self.qa_slow_search;
        Some(cx.spawn(async move |this, cx| {
            let found = found.await;
            if !slow.is_zero() {
                cx.background_executor().timer(slow).await;
            }
            _ = this.update(cx, |this, cx| {
                let found = found.unwrap_or_else(|search| search(&this.db));
                done(this, found, cx)
            });
        }))
    }

    /// The song list's rows changed (other songs, or a "last shown" line come or gone): measured
    /// again as they come into view, kept scrolled to the same row.
    fn reset_song_rows(&self) {
        let top = self.song_rows.logical_scroll_top();
        self.song_rows.reset(self.songs.len());
        self.song_rows.scroll_to(top);
    }

    /// `reset_song_rows` for another text size.
    pub(super) fn measure_song_rows(&self, cx: &App) {
        let top = self.song_rows.logical_scroll_top();
        self.song_rows.reset_with_uniform_height(self.songs.len(), scaled_px(SONG_ROW_H, cx));
        self.song_rows.scroll_to(top);
    }

    /// Reads the song list's "last shown" dates again.
    pub(super) fn refresh_last_shown(&mut self) {
        if let Ok(days) = self.db.last_shown() {
            let locale = crate::i18n::formatter_locale();
            // Once per day, not per song: songs share Sundays, and a formatter is slow to make.
            let mut labels = HashMap::new();
            let mut label =
                |secs: i64| labels.entry(secs).or_insert_with(|| shown_label(secs, locale.as_deref())).clone();
            self.song_list.last_shown = days.into_iter().map(|(id, secs)| (id, label(secs))).collect();
        }
        self.reset_song_rows();
    }

    /// `show` put a slide of the loaded song on the output: its use is written on a later turn, after the
    /// output's frame, and only at its first showing today.
    pub(super) fn note_song_use(&mut self, cx: &mut Context<Self>) {
        // Only what reaches the screen counts for the CCLI report; unsaved songs have no id.
        let Some(song) = self.song.as_ref().filter(|s| s.id != 0) else { return };
        if self.output_open(cx) && self.song_list.shown_today.note(service::local_day(), song) {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
                _ = this.update(cx, |this, cx| this.record_song_uses(cx));
            })
            .detach();
        }
    }

    /// Writes the uses `note_song_use` noted; also at quit, so none is lost. A new one shows "Shown" with today's
    /// date in the song list.
    pub(super) fn record_song_uses(&mut self, cx: &mut App) {
        let added = self.song_list.shown_today.record(&self.db);
        if added.is_empty() {
            return;
        }
        let label = shown_label(service::local_day() * 86_400, crate::i18n::formatter_locale().as_deref());
        for id in added {
            self.song_list.last_shown.insert(id, label.clone());
            // Measured again: a "last shown" line may have come.
            if let Some(ix) = self.songs.iter().position(|s| s.id == id) {
                self.song_rows.splice(ix..ix + 1, 1);
            }
        }
        self.panes.library.update(cx, |_, cx| cx.notify());
    }

    /// Lists only songs with `tag` too, or no longer filters by it.
    fn toggle_tag(&mut self, tag: &str, cx: &mut Context<Self>) {
        let filter = &mut self.song_list.filter;
        match filter.iter().position(|f| same_tag(f, tag)) {
            Some(ix) => _ = filter.remove(ix),
            None => filter.push(tag.to_string()),
        }
        self.find_songs(false, cx);
        cx.notify();
    }

    /// Song `id` from the song list, for its row's click and menu.
    fn listed_song(&self, id: i64) -> Option<&SongHead> {
        self.songs.iter().find(|s| s.id == id)
    }

    /// The lyric line listed song `id` was found by; None when its title or another field has what was typed.
    fn listed_line(&mut self, id: i64) -> Option<SharedString> {
        if let Some(line) = self.song_list.lines.get(&id) {
            return line.clone();
        }
        let line = self.found_line(self.listed_song(id)?, &self.song_list.found_by, self.song_list.close);
        self.song_list.lines.insert(id, line.clone());
        line
    }

    /// The lyric line the search for `query` found `song` by, if its lyrics did (`close`: only nearly).
    pub(super) fn found_line(&self, song: &SongHead, query: &str, close: bool) -> Option<SharedString> {
        if !song.in_lyrics {
            return None;
        }
        let song = self.db.bare_songs(&[song.id]).inspect_err(|e| log::error!("{e:#}")).ok()?.pop()?;
        find::matching_line(&song, query, close).map(SharedString::from)
    }

    /// What a song row's tooltip shows: the song's title, which the row may cut short, and its first lines.
    fn first_lines(&self, id: i64) -> Vec<SharedString> {
        let Some(song) = self.full_song(id) else { return vec![] };
        let lines = find::first_lines(&song.lyrics, TOOLTIP_LINES);
        std::iter::once(song.title).chain(lines).map(SharedString::from).collect()
    }

    /// The whole song `id`, read when it is loaded or edited; None when it is gone.
    pub(super) fn full_song(&self, id: i64) -> Option<Song> {
        self.db.song(id).inspect_err(|e| log::error!("{e:#}")).ok().flatten()
    }

    /// Up/Down in the search box walk the results.
    fn move_song(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_song_search(cx);
        if self.songs.is_empty() {
            return;
        }
        // After typing, the first press takes the first result, wherever the loaded song is in the list.
        let chosen = self.song.as_ref().filter(|_| !self.song_list.typed);
        let current = chosen.and_then(|s| self.songs.iter().position(|x| x.id == s.id));
        let ix = match current {
            Some(ix) => (ix as isize + delta).clamp(0, self.songs.len() as isize - 1) as usize,
            None => 0,
        };
        self.song_rows.scroll_to_reveal_item(ix);
        self.select_song(self.songs[ix].id, window, cx);
    }

    /// Loads listed song `id` into the slide list (never changes the output), the slide with the line it was found by
    /// cued.
    fn select_song(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(song) = self.full_song(id) else { return };
        let line = self.listed_line(id);
        self.unless_unsaved(window, cx, move |this, _, cx| {
            this.editor = None;
            this.song_list.typed = false;
            this.load_song(song.clone(), cx);
            this.cue = line.as_ref().and_then(|line| slide_with(&this.slides, line));
        });
    }

    pub(super) fn load_song(&mut self, song: Song, cx: &mut Context<Self>) {
        self.load(Loaded { song: Some(song), ..Loaded::default() }, cx);
    }

    /// The loaded song's slides, copyright line and theme.
    pub(super) fn build_song(&mut self, song: &Song, prefs: &Prefs) {
        // A song loaded from the service follows its item's arrangement, theme and lines per slide.
        let presented = self.song_item.as_ref().map(|item| item.present(song.clone()));
        let song = presented.as_ref().unwrap_or(song);
        self.item_title = song.title.clone().into();
        self.item_subtitle = song.author.clone().into();
        let Built { slides, group, footer, theme } = built(song, prefs);
        (self.slides, self.group, self.footer, self.theme) = (slides, group, footer, theme);
    }

    /// After Settings merged duplicate songs ([crate::library::MergedSongs]): nothing here points at
    /// a deleted song. The loaded song and its service item move to the song kept, the open service
    /// is read again, and an editor on a merged song closes, unless it has unsaved edits: then a
    /// removed song's editor saves as a new song, so the edits aren't lost.
    /// True when songs were merged.
    pub(super) fn follow_merged_songs(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let merged = std::mem::take(&mut cx.default_global::<crate::library::MergedSongs>().0);
        if merged.is_empty() {
            return false;
        }
        let kept = |id: i64| merged.get(&id).copied().or(merged.values().any(|&k| k == id).then_some(id));
        if let Some(id) = self.song.as_ref().and_then(|s| kept(s.id)) {
            self.song = self.db.song(id).inspect_err(|e| log::error!("{e:#}")).ok().flatten();
        }
        if let Some(Item::Song { song_id, .. }) = &mut self.song_item
            && let Some(&id) = merged.get(song_id)
        {
            *song_id = id;
        }
        self.places.songs_merged(&merged);
        self.undos.iter().for_each(|undo| undo.songs_merged(&merged));
        if let Some(ed) = &mut self.editor
            && kept(ed.original.id).is_some()
        {
            if ed.value(cx) == ed.original {
                self.editor = None;
            } else if merged.contains_key(&ed.original.id) {
                ed.original.id = 0;
            }
        }
        self.refresh_service(window, cx);
        true
    }

    /// After an import gave songs new words, or Settings an older version back ([crate::library::ChangedSongs]): the
    /// loaded one is read again, and what is on screen waits for the next slide. An editor with the old words closes, or
    /// with unsaved edits saves as a new song, so neither they nor the new words are lost. True when songs were changed.
    pub(super) fn follow_changed_songs(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = std::mem::take(&mut cx.default_global::<crate::library::ChangedSongs>().0);
        if changed.is_empty() {
            return false;
        }
        let loaded = self.song.as_ref().map(|s| s.id).filter(|id| changed.contains(id));
        if let Some(song) = loaded.and_then(|id| self.full_song(id)) {
            self.song = Some(song);
        }
        self.live_waits |= self.song_on_screen().is_some_and(|id| changed.contains(&id));
        if let Some(ed) = self.editor.as_mut().filter(|ed| changed.contains(&ed.original.id)) {
            if ed.value(cx) == ed.original {
                self.editor = None;
            } else {
                ed.original.id = 0;
                let message = t!("\"%{name}\" got other words while you were editing it. Saving adds your version as a second song.",
                    name = ed.original.title);
                window.push_notification(Notification::warning(message).autohide(false), cx);
            }
        }
        true
    }

    pub(super) fn edit_song(&mut self, song: Song, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_song_at(song, 0, window, cx);
    }

    /// `edit_song` with the cursor on line `line` of the lyrics.
    pub(super) fn edit_song_at(&mut self, song: Song, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.unless_unsaved(window, cx, move |this, window, cx| {
            let input = |value: &str, placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>| {
                let value = value.to_string();
                cx.new(|cx| InputState::new(window, cx).placeholder(t!(placeholder)).default_value(value))
            };
            let (lyrics, translation) = (song.lyrics.clone(), song.translation.clone());
            let notes = song.notes.clone();
            let tempo = if song.tempo == 0 { String::new() } else { song.tempo.to_string() };
            let editor = SongEditor {
                title: input(&song.title, tk!("Song title"), window, cx),
                author: input(&song.author, tk!("Writers"), window, cx),
                copyright: input(&song.copyright, tk!("e.g. Public domain"), window, cx),
                ccli: input(&song.ccli, tk!("e.g. 4348399"), window, cx),
                arrangement: input(&song.arrangement, tk!("e.g. V1 C V2 C B C"), window, cx),
                lyrics: cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .placeholder("[Verse 1]\nAmazing grace,\nhow sweet the sound\n[Chorus]\n…")
                        .default_value(lyrics)
                }),
                translation: cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .placeholder(t!("Lyrics in a second\nlanguage, same\n[Section] markers,\na line under each line"))
                        .default_value(translation)
                }),
                theme_id: song.theme_id,
                alt_title: input(&song.alt_title, tk!("Also known as"), window, cx),
                songbook: input(&song.songbook, tk!("e.g. Hymns of Faith"), window, cx),
                songbook_number: input(&song.songbook_number, tk!("e.g. 48"), window, cx),
                key: input(&song.key, tk!("e.g. G"), window, cx),
                tempo: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("BPM")
                        .default_value(tempo)
                        .validate(|s, _| s.chars().all(|c| c.is_ascii_digit()))
                }),
                tags: input(&song.tags, tk!("e.g. Christmas, Communion"), window, cx),
                notes: cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .placeholder(t!("Notes for the operator,\nnever shown on the output"))
                        .default_value(notes)
                }),
                max_lines: song.max_lines,
                track_id: song.track_id,
                orders: std::iter::once(("Default".to_string(), song.arrangement.clone()))
                    .chain(song.arrangements.iter().cloned())
                    .collect(),
                order_ix: 0,
                cleaned: None,
                tab: 0,
                show_translation: !song.translation.trim().is_empty(),
                width: Rc::new(Cell::new(px(f32::MAX))),
                preview: None,
                original: song.clone(),
            };
            // Keep the preview beside the editor in step with typing.
            this.preview_follows(&editor.lyrics, cx);
            this.preview_follows(&editor.translation, cx);
            this.preview_follows(&editor.arrangement, cx);
            // A new song starts at its title, a saved one at its lyrics.
            if song.id == 0 {
                editor.title.update(cx, |s, cx| s.focus(window, cx));
            } else {
                editor.lyrics.update(cx, |s, cx| s.set_cursor_position(Position::new(line as u32, 0), window, cx));
            }
            this.editor = Some(editor);
            cx.notify();
        });
    }

    /// Saves the editor's song without taking over the next press. The loaded one is rebuilt in place, so corrected
    /// words on screen change at once (when unlocked, if the output is locked), also behind another item loaded since.
    /// A new song is loaded; another saved one only while nothing is on screen.
    pub(super) fn save_song(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else { return };
        let song = editor.value(cx);
        let Some(id) = self.report(self.db.save_song(&song), window, cx) else { return };
        let new = song.id == 0;
        let song = Song { id, title: song.title.trim().into(), ..song };
        self.editor = None;
        self.reload_songs(cx);
        self.refresh_service(window, cx);
        // Corrected words on screen don't wait, whatever else does.
        if self.song_on_screen() == Some(id) {
            self.live_waits = false;
        }
        if self.song.as_ref().is_some_and(|s| s.id == id) {
            self.song = Some(song);
            self.restyle(cx);
        } else if !new && self.on_screen() {
            self.restyle(cx);
        } else {
            self.load_song(song, cx);
        }
        window.focus(&self.focus, cx);
    }

    /// The editor's Transpose buttons: every chord in the lyrics and the key move by `semitones`,
    /// spelled for the new key. An edit like typing: saved with Save.
    fn transpose_song(&mut self, semitones: i32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = &self.editor else { return };
        let (lyrics, key) = (ed.lyrics.read(cx).value().to_string(), ed.key.read(cx).value().to_string());
        let moved = crate::chords::transpose_lyrics(&lyrics, semitones, &key);
        ed.lyrics.update(cx, |s, cx| s.set_value(moved, window, cx));
        if let Some(key) = crate::chords::transpose_key(&key, semitones) {
            ed.key.update(cx, |s, cx| s.set_value(key, window, cx));
        }
        cx.notify();
    }

    /// The Lyrics box's *Clean up*: pasted text into the app's syntax (`songfile::clean_up`), and a
    /// trailing CCLI footer into the empty writers, copyright and CCLI fields. Recorded in each box's
    /// undo history (⌘Z); Revert undoes all of it at once.
    fn clean_up_lyrics(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = &mut self.editor else { return };
        let before = ed.lyrics.read(cx).value().to_string();
        let c = crate::songfile::clean_up(&before);
        let mut filled = Vec::new();
        for (field, value) in [(&ed.author, &c.author), (&ed.copyright, &c.copyright), (&ed.ccli, &c.ccli)] {
            if !value.is_empty() && field.read(cx).value().trim().is_empty() {
                field.update(cx, |s, cx| s.replace_all(value.clone(), window, cx));
                filled.push((field.clone(), value.clone()));
            }
        }
        if c.lyrics == before && filled.is_empty() {
            ed.cleaned = None;
            window.push_notification(Notification::success(t!("The lyrics are already clean.")), cx);
            return;
        }
        if c.lyrics != before {
            ed.lyrics.update(cx, |s, cx| s.replace_all(c.lyrics.clone(), window, cx));
        }
        let mut done = Vec::new();
        match c.headings {
            0 => {}
            1 => done.push(t!("1 heading").into_owned()),
            n => done.push(t!("%{count} headings", count = n).into_owned()),
        }
        match c.chord_lines {
            0 => {}
            1 => done.push(t!("1 chord line").into_owned()),
            n => done.push(t!("%{count} chord lines", count = n).into_owned()),
        }
        let names = [(&c.author, tk!("writers")), (&c.copyright, tk!("copyright")), (&c.ccli, tk!("CCLI number"))];
        let moved: Vec<String> =
            names.iter().filter(|(v, _)| filled.iter().any(|(_, f)| f == *v)).map(|&(_, n)| t!(n).into_owned()).collect();
        if !moved.is_empty() {
            done.push(t!("footer to %{fields}", fields = moved.join(", ")).into_owned());
        } else if names.iter().any(|(v, _)| !v.is_empty()) {
            done.push(t!("footer removed (its fields were already filled)").into_owned());
        }
        if done.is_empty() {
            done.push(t!("spacing tidied").into_owned());
        }
        let note = t!("Cleaned up: %{changes}.", changes = done.join(", ")).into();
        ed.cleaned = Some(CleanedUp { note, before, after: c.lyrics, filled });
        cx.notify();
    }

    /// Puts back the lyrics and empties the fields the last *Clean up* filled, unless edited since.
    fn revert_clean_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = &mut self.editor else { return };
        let Some(c) = ed.cleaned.take() else { return };
        ed.lyrics.update(cx, |s, cx| s.replace_all(c.before, window, cx));
        for (field, put) in c.filled {
            if field.read(cx).value() == put.as_str() {
                field.update(cx, |s, cx| s.replace_all("", window, cx));
            }
        }
        cx.notify();
    }

    pub(super) fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.unless_unsaved(window, cx, |this, window, cx| {
            this.editor = None;
            window.focus(&this.focus, cx);
            cx.notify();
        });
    }

    /// Delete… in the editor and on a song row: asks, then removes song `id` from the library, with Undo.
    fn confirm_delete(&mut self, id: i64, title: String, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let mut about = t!("You can restore it for 30 days in Settings → Library → Recently deleted.").into_owned();
        if self.editor.as_ref().is_some_and(|ed| ed.original.id == id) && self.draft(cx).is_some() {
            about = format!("{about} {}", t!("Your unsaved changes to it will be lost."));
        }
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            let title = title.clone();
            alert
                .confirm()
                .title(t!("Delete \"%{name}\"?", name = title))
                .description(about.clone())
                .ok_text(t!("Delete"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    _ = this.update(cx, |this, cx| {
                        if let Some(row) = this.report(this.db.delete_song(id), window, cx) {
                            if this.editor.as_ref().is_some_and(|ed| ed.original.id == id) {
                                this.editor = None;
                            }
                            this.unload_song(id, cx);
                            this.reload_songs(cx);
                            this.refresh_service(window, cx);
                            let note = Notification::info(t!("Deleted \"%{name}\"", name = title));
                            // None: it was gone already.
                            let note = match row {
                                Some(row) => note.action(move |_, _, cx| {
                                    Button::new("undo").small().label(t!("Undo")).on_click(cx.listener(move |note, _, window, cx| {
                                        settings::restore_song(row, window, cx);
                                        note.dismiss(window, cx);
                                    }))
                                }),
                                None => note,
                            };
                            // An action keeps a notification up until closed; this one goes like the others.
                            window.push_notification(note.autohide(true), cx);
                        }
                    });
                    true
                })
        });
    }

    /// Gives songs `ids` the theme `theme` (None = the default song theme), the loaded one included: only the theme is
    /// written, never the loaded copy of the song, whose words may have changed in the library since. False when it
    /// failed.
    pub(super) fn set_song_themes(
        &mut self,
        ids: &[i64],
        theme: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.report(self.db.set_song_themes(ids, theme), window, cx).is_none() {
            return false;
        }
        if let Some(song) = self.song.as_mut().filter(|s| ids.contains(&s.id)) {
            song.theme_id = theme;
        }
        // An open editor would save the old theme back, unless another was picked in it.
        if let Some(ed) = self.editor.as_mut().filter(|ed| ids.contains(&ed.original.id)) {
            if ed.theme_id == ed.original.theme_id {
                ed.theme_id = theme;
            }
            ed.original.theme_id = theme;
        }
        self.reload_songs(cx);
        self.restyle(cx);
        true
    }

    /// *Theme for all … listed songs* on a song row: asks, then gives `ids`, the songs listed when the menu opened,
    /// the theme `theme` (None = the default song theme).
    fn confirm_song_themes(&mut self, ids: Rc<[i64]>, theme: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, name)) = song_theme_choices(self.prefs.read(cx)).into_iter().find(|c| c.0 == theme) else { return };
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, ids) = (this.clone(), ids.clone());
            alert
                .confirm()
                .title(t!("Change the theme of %{count} songs?", count = ids.len()))
                .description(t!("They will use \"%{theme}\" instead of the theme each has now. A song on the screen \
                    changes at once. This can't be undone.", theme = name))
                .ok_text(t!("Change theme"))
                .cancel_text(t!("Cancel"))
                .on_ok(move |_, window, cx| {
                    _ = this.update(cx, |this, cx| {
                        if this.set_song_themes(&ids, theme, window, cx) {
                            let done = t!("Changed the theme of %{count} songs", count = ids.len());
                            window.push_notification(Notification::success(done), cx);
                        }
                    });
                    true
                })
        });
    }

    /// The songs listed now, for what a row's menu does to all of them.
    fn listed_ids(&self) -> Rc<[i64]> {
        self.songs.iter().map(|s| s.id).collect()
    }

    /// `song_themes/<theme>` from the QA channel: *Theme for all … listed songs* with the theme of that name, or the
    /// default song theme for none.
    pub fn qa_song_themes(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let theme = self.prefs.read(cx).themes.iter().find(|t| t.name == name).map(|t| t.id);
        if theme.is_some() || name.is_empty() {
            self.confirm_song_themes(self.listed_ids(), theme, window, cx);
        }
    }

    /// `delete_song/<title>` from the QA channel: a row's Delete… for the listed song of that title.
    pub fn qa_delete_song(&mut self, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, title)) = self.songs.iter().find(|s| s.title == title).map(|s| (s.id, s.title.clone())) {
            self.confirm_delete(id, title, window, cx);
        }
    }

    /// The title, maybe empty, of the song, custom slide or countdown being edited while its edits aren't saved.
    pub(super) fn draft(&self, cx: &App) -> Option<String> {
        if let Some(e) = self.item_editor.as_ref().filter(|e| e.dirty(cx)) {
            return Some(e.title(cx));
        }
        let editor = self.editor.as_ref()?;
        let song = editor.value(cx);
        (song != editor.original).then_some(song.title)
    }

    /// Runs `then` now, or after the operator agrees to throw away unsaved editor changes. A
    /// custom slide or countdown editor closes either way.
    pub(super) fn unless_unsaved(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(title) = self.draft(cx) else {
            self.item_editor = None;
            return then(self, window, cx);
        };
        // A phone's command waits for the operator's answer here (`Refusal::Waiting`), and never opens a second
        // prompt over one already up.
        if let Some(waiting) = self.remote.asking.as_mut() {
            *waiting = true;
            if window.has_active_dialog(cx) {
                return;
            }
        }
        // Nor does a link pressed again: the answer is for the first.
        if self.asking_to_discard.upgrade().is_some() {
            return;
        }
        let open = Rc::new(());
        self.asking_to_discard = Rc::downgrade(&open);
        let what = match &self.item_editor {
            Some(_) => tk!("Discard changes to this slide?"),
            None => tk!("Discard changes to this song?"),
        };
        let then = Rc::new(Cell::new(Some(then)));
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            // Kept as long as the question is open.
            _ = &open;
            let (this, then) = (this.clone(), then.clone());
            let heading = match title.trim() {
                "" => t!(what),
                title => t!("Discard changes to \"%{name}\"?", name = title),
            };
            alert
                .confirm()
                .title(heading)
                .description(t!("Your edits haven't been saved."))
                .ok_text(t!("Discard"))
                .ok_variant(ButtonVariant::Danger)
                .cancel_text(t!("Keep editing"))
                .on_ok(move |_, window, cx| {
                    if let Some(then) = then.take() {
                        _ = this.update(cx, |this, cx| {
                            this.editor = None;
                            this.item_editor = None;
                            then(this, window, cx);
                        });
                    }
                    true
                })
        });
    }

    // ---- rendering ---------------------------------------------------------------------

    pub(super) fn render_songs(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let query_empty = self.song_search.read(cx).value().trim().is_empty();
        let tag_chips = (!self.song_list.tags.is_empty()).then(|| self.render_tag_chips(cx));
        let theme = cx.theme();
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .px_2()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                                this.move_song(-1, window, cx);
                                cx.stop_propagation();
                            }))
                            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                                this.move_song(1, window, cx);
                                cx.stop_propagation();
                            }))
                            .child(
                                Input::new(&self.song_search)
                                    .small()
                                    .prefix(Icon::new(IconName::Search).small().text_color(theme.muted_foreground))
                                    .cleanable(true),
                            ),
                    )
                    .child(
                        Button::new("new-song")
                            .small()
                            .ghost()
                            .icon(IconName::Plus)
                            .accessibility_label(t!("New song"))
                            .tooltip(t!("New song (%{keys})", keys = key_label("secondary-n")))
                            .on_click(cx.listener(|this, _, window, cx| this.edit_song(Song::default(), window, cx))),
                    ),
            )
            .children(tag_chips)
            .when(self.song_list.close && !self.songs.is_empty(), |d| {
                d.child(
                    div()
                        .px_4()
                        .pt_2()
                        .text_xs()
                        .font_medium()
                        .text_color(theme.muted_foreground)
                        .child(t!("Closest matches")),
                )
            })
            .child(if self.songs.is_empty() {
                // The empty states: no songs yet, or none matching.
                v_flex()
                    .id("song-list")
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    .py_1()
                    .overflow_y_scroll()
                    .when(self.songs.is_empty() && query_empty, |d| {
                        let actions = vec![
                            Button::new("first-song")
                                .icon(IconName::Plus)
                                .label(t!("New song"))
                                .on_click(cx.listener(|this, _, window, cx| this.edit_song(Song::default(), window, cx))),
                            Button::new("import-songs")
                                .icon(IconName::FileUp)
                                .label(t!("Import songs…"))
                                .on_click(|_, window, cx| crate::settings::import_songs(window, cx)),
                        ];
                        d.child(library_empty(IconName::Music, t!("No songs yet"), t!("Add your first song to get started."), actions, cx))
                    })
                    .when(self.songs.is_empty() && !query_empty, |d| {
                        d.child(
                            div()
                                .p_2()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(t!("No songs match your search")),
                        )
                    })
                    .into_any_element()
            } else {
                // Only the rows in view are built and measured; the rest count as `SONG_ROW_H` (`reset_song_rows`).
                list(self.song_rows.clone(), cx.processor(|this, ix, _, cx| this.render_song_row(ix, cx)))
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    .py_1()
                    .into_any_element()
            })
            .child({
                let count: SharedString = match self.songs.len() {
                    0 => t!("0 songs"),
                    1 => t!("1 song · right-click to add to the service"),
                    n => t!("%{count} songs · right-click to add to the service", count = n),
                }
                .into();
                // Longer languages cut it short in a narrow panel: the whole line on hover.
                let tip = count.clone();
                div()
                    .id("song-count")
                    .px_3()
                    .py_1p5()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .border_t_1()
                    .border_color(theme.border)
                    .truncate()
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .child(count)
            })
    }

    /// Row `ix` of the song list.
    fn render_song_row(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        // Rows hold the id alone: a click or menu item looks the song up in the list.
        let Some(id) = self.songs.get(ix).map(|song| song.id) else { return div().into_any_element() };
        let line = self.listed_line(id);
        let song = &self.songs[ix];
        let is_selected = self.song.as_ref().is_some_and(|s| s.id == id);
        let key = ("song", id as u64);
        let dots = self.has_dots(key, is_selected);
        let shown = self.song_list.last_shown.get(&id).cloned();
        let entity = cx.entity().downgrade();
        let operator = entity.clone();
        let theme = cx.theme();
        let one_line = line.is_none() && song.author.is_empty() && shown.is_none();
        // Add to service adds it without loading it.
        let menu = move |menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>| {
            let (e1, e2, e3) = (entity.clone(), entity.clone(), entity.clone());
            let menu = menu.item(PopupMenuItem::new(t!("Add to service")).on_click(move |_, window, cx| {
                _ = e1.update(cx, |this, cx| {
                    if let Some(s) = this.listed_song(id) {
                        this.add_to_service(Item::song(id, s.title.clone()), window, cx);
                    }
                });
            }))
            .separator()
            .item(PopupMenuItem::new(t!("Edit")).on_click(move |_, window, cx| {
                _ = e2.update(cx, |this, cx| {
                    if let Some(s) = this.full_song(id) {
                        this.edit_song(s, window, cx);
                    }
                });
            }))
            .item(PopupMenuItem::new(t!("Delete…")).on_click(move |_, window, cx| {
                _ = e3.update(cx, |this, cx| {
                    if let Some(s) = this.listed_song(id) {
                        this.confirm_delete(id, s.title.clone(), window, cx);
                    }
                });
            }));
            listed_theme_menu(&entity, menu, window, cx)
        };
        // A list item is laid out on its own, not stretched like a child of a column: as wide as the list.
        let row = list_row(v_flex().id(key).w_full(), is_selected, cx)
            .role(Role::Button)
            .aria_label(song.title.clone())
            .aria_selected(is_selected)
            .child(
                h_flex()
                    .gap_2()
                    .when(dots && one_line, |d| d.pr(scaled(row_menu::ROOM)))
                    .child(div().flex_1().min_w_0().text_sm().truncate().child(song.title.clone()))
                    .when(!song.key.is_empty(), |d| {
                        d.child(
                            div()
                                .flex_none()
                                .text_xs()
                                .font_medium()
                                .text_color(theme.muted_foreground)
                                .child(song.key.clone()),
                        )
                    }),
            )
            // One line, whichever it is: a taller row needs `SONG_ROW_H` raised.
            .map(|d| {
                let second = h_flex().gap_2().text_xs().text_color(theme.muted_foreground).when(dots, |d| d.pr(scaled(row_menu::ROOM)));
                let text = div().flex_1().min_w_0().truncate();
                match line {
                    Some(line) => d.child(second.child(text.child(line))),
                    None if one_line => d,
                    None => d.child(
                        second
                            .child(text.child(song.author.clone()))
                            .children(shown.map(|day| div().flex_none().child(day))),
                    ),
                }
            })
            // Its first lines, read when the pointer rests on the row.
            .tooltip(move |window, cx| {
                let lines = operator.upgrade().map_or(vec![], |operator| operator.read(cx).first_lines(id));
                Tooltip::element(move |_, _| {
                    let line = |(ix, line): (usize, &SharedString)| div().when(ix == 0, |d| d.font_medium()).child(line.clone());
                    v_flex().max_w(scaled(360.)).children(lines.iter().enumerate().map(line))
                })
                .build(window, cx)
            })
            .on_click(cx.listener(move |this, _, window, cx| this.select_song(id, window, cx)));
        let at: fn(Div) -> Div = if one_line { Styled::bottom_1 } else { Styled::bottom_0p5 };
        self.with_menu(row, key, is_selected, at, menu, cx)
    }

    /// One chip per tag; songs must have every chosen tag.
    fn render_tag_chips(&self, cx: &mut Context<Self>) -> AnyElement {
        let filter = &self.song_list.filter;
        div()
            .id("song-tags")
            .flex_none()
            .px_2()
            .py_1()
            .flex()
            .flex_wrap()
            .gap_1()
            // Three whole rows of 20 pt chips at most, the rest a scroll away: never a row cut in half.
            .max_h(scaled(3. * 20. + 2. * 4. + 8.))
            .content_start()
            .overflow_y_scroll()
            .children(self.song_list.tags.iter().enumerate().map(|(ix, tag)| {
                let on = filter.iter().any(|f| same_tag(f, tag));
                let t = tag.clone();
                Button::new(("tag", ix))
                    .xsmall()
                    .map(|b| if on { b.primary() } else { b.outline() })
                    .label(tag.clone())
                    .selected(on)
                    .tooltip(if on { t!("Stop filtering by this tag") } else { t!("Show only songs with this tag") })
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_tag(&t, cx)))
            }))
            .into_any_element()
    }

    /// The song editor's preview slides and order problems for what its fields hold now, parsed only when that
    /// changed since the last draw.
    fn editor_preview(&mut self, song: &Song, cx: &App) -> (Rc<[SlideItem]>, Rc<[String]>) {
        let default_lines = self.prefs.read(cx).max_lines;
        let Some(ed) = &mut self.editor else { return (Rc::new([]), Rc::new([])) };
        let of = PreviewOf {
            lyrics: song.lyrics.clone(),
            translation: song.translation.clone(),
            arrangement: song.arrangement.clone(),
            arrangements: song.arrangements.clone(),
            // The preview plays the order being edited.
            order: ed.arrangement.read(cx).value().to_string(),
            max_lines: song.max_lines,
            default_lines,
            locale: rust_i18n::locale().to_string(),
        };
        match &ed.preview {
            Some(p) if p.of == of => (p.slides.clone(), p.problems.clone()),
            _ => {
                let preview = Song { arrangement: of.order.clone(), ..song.clone() };
                let slides: Rc<[SlideItem]> = song_slides(&preview, default_lines).into();
                let mut problems = song::arrangement_problems(&song.lyrics, &song.arrangement);
                // Each named order is checked too, under its name.
                for (name, order) in &song.arrangements {
                    let named = song::arrangement_problems(&song.lyrics, order).into_iter().map(|p| format!("{name}: {p}"));
                    problems.extend(named);
                }
                let problems: Rc<[String]> = problems.into();
                ed.preview = Some(EditorPreview { of, slides: slides.clone(), problems: problems.clone() });
                (slides, problems)
            }
        }
    }

    /// Redraws the centre, where the editors and their previews are, when `input`'s text changes: not at each
    /// blink of its cursor, which notifies too.
    pub(super) fn preview_follows<T: EventEmitter<InputEvent>>(&self, input: &Entity<T>, cx: &mut Context<Self>) {
        cx.subscribe(input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.redraw([Some(&this.panes.center)], cx);
            }
        })
        .detach();
    }

    pub(super) fn render_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(song) = self.editor.as_ref().map(|ed| ed.value(cx)) else { return div() };
        let (slides, problems) = self.editor_preview(&song, cx);
        let Some(ed) = &self.editor else { return div() };
        let prefs = self.prefs.read(cx).clone();
        let lines_default = t!("Default (%{name})", name = lines_label(prefs.max_lines as u32)).into_owned();
        // Typing after Clean up ends its Revert.
        let cleaned_note: Option<SharedString> =
            ed.cleaned.as_ref().filter(|c| c.after == song.lyrics).map(|c| c.note.clone());

        // Preview cards look like the output: the chosen theme and its text sizes, copyright first. They
        // shrink from 220 pt to 120 pt in a narrow window, past padding, gap and 240 pt of form.
        // Large text leaves the form no room beside them there: they go under it, a scroll away.
        let under = large_text(cx) && ed.width.get() < px(24. + 16. + 120.) + scaled_px(200., cx);
        let card_w = if under { px(220.) } else { (ed.width.get() - px(24. + 16. + 240.)).clamp(px(120.), px(220.)) };
        let card = size(card_w, card_w / self.output_aspect(cx));
        let group: Arc<[SharedString]> = slides.iter().map(|s| s.text.clone()).collect();
        let slide_theme = theme::pick(&prefs.themes, &[song.theme_id, prefs.song_theme]);
        let footer: SharedString = copyright_line(&song, &prefs.ccli_licence).into();
        let renders: Vec<Div> = slides
            .iter()
            .enumerate()
            .map(|(ix, s)| {
                let live = Live {
                    text: s.text.clone(),
                    footer: if ix == 0 { footer.clone() } else { "".into() },
                    item_footer: footer.clone(),
                    group: group.clone(),
                    theme: slide_theme.clone(),
                    ..Live::default()
                };
                render_slide(&live, card, window, cx)
            })
            .collect();

        let own = own_theme(song.theme_id, &prefs.themes);
        let default_label = t!("Default (%{name})", name = theme::pick(&prefs.themes, &[prefs.song_theme]).name).into_owned();
        let theme_label = if own.is_some() { slide_theme.name.clone() } else { default_label.clone() };
        let choices: Vec<(Option<i64>, SharedString)> = std::iter::once((None, default_label.into()))
            .chain(prefs.themes.iter().map(|t| (Some(t.id), t.name.clone().into())))
            .collect();
        let entity = cx.entity().downgrade();
        let theme_select = Button::new("song-theme")
            .outline()
            .w_full()
            .dropdown_caret(true)
            .label(theme_label)
            .dropdown_menu(move |menu, _, _| {
                choices.iter().fold(menu, |menu, (id, name)| {
                    let (entity, id) = (entity.clone(), *id);
                    menu.item(PopupMenuItem::new(name.clone()).checked(own == id).on_click(move |_, _, cx| {
                        _ = entity.update(cx, |this, cx| {
                            if let Some(ed) = &mut this.editor {
                                ed.theme_id = id;
                            }
                            cx.notify();
                        });
                    }))
                })
            });

        let lines_choices: Vec<(Option<u32>, SharedString)> = std::iter::once((None, lines_default.clone().into()))
            .chain((0..=MAX_SONG_LINES).map(|n| (Some(n), lines_label(n).into())))
            .collect();
        let entity = cx.entity().downgrade();
        let lines_select = Button::new("song-lines")
            .outline()
            .w_full()
            .dropdown_caret(true)
            .label(song.max_lines.map_or(lines_default, lines_label))
            .dropdown_menu(move |menu, _, _| {
                lines_choices.iter().fold(menu, |menu, (n, name)| {
                    let (entity, n) = (entity.clone(), *n);
                    menu.item(PopupMenuItem::new(name.clone()).checked(song.max_lines == n).on_click(move |_, _, cx| {
                        _ = entity.update(cx, |this, cx| {
                            if let Some(ed) = &mut this.editor {
                                ed.max_lines = n;
                            }
                            cx.notify();
                        });
                    }))
                })
            });

        let tracks = self.audio_files();
        let track = tracks.iter().find(|(id, _)| song.track_id == Some(*id));
        let entity = cx.entity().downgrade();
        let track_select = Button::new("song-track")
            .outline()
            .w_full()
            .dropdown_caret(true)
            .label(track.map_or(t!("None").into(), |(_, name)| name.clone()))
            .dropdown_menu(move |menu, _, _| {
                let choose = |menu: PopupMenu, id: Option<i64>, name: SharedString| {
                    let entity = entity.clone();
                    menu.item(PopupMenuItem::new(name).checked(song.track_id == id).on_click(move |_, _, cx| {
                        _ = entity.update(cx, |this, cx| {
                            if let Some(ed) = &mut this.editor {
                                ed.track_id = id;
                            }
                            cx.notify();
                        });
                    }))
                };
                let menu = choose(menu.max_h(px(320.)).scrollable(true), None, t!("None").into());
                if tracks.is_empty() {
                    return menu.item(PopupMenuItem::new(t!("Add audio files in the Media tab first")).disabled(true));
                }
                tracks.iter().fold(menu, |menu, (id, name)| choose(menu, Some(*id), name.clone()))
            });

        let order_picker = self.render_order_picker(cx);
        let theme = cx.theme();
        let labeled = |label: &'static str, input: AnyElement| {
            v_flex().gap_1().min_w_0().child(div().text_xs().font_medium().child(t!(label))).child(input)
        };
        // Two equal columns, so labels and fields line up row after row; one column when narrow.
        let pair = |a: Div, b: Div| {
            let cell = |d: Div| d.flex_1().min_w(scaled(140.));
            h_flex().flex_wrap().gap_3().items_start().child(cell(a)).child(cell(b))
        };

        // Quiet until hovered: the one destructive button, kept apart from Cancel and Save.
        let quiet_danger = ButtonCustomVariant::new(cx)
            .foreground(theme.danger)
            .hover(theme.danger.opacity(0.1))
            .active(theme.danger.opacity(0.2));
        let header = h_flex()
            .gap_2()
            .px_3()
            .h_12()
            .flex_none()
            .border_b_1()
            .border_color(theme.border)
            .child(div().flex_1().min_w_0().truncate().font_semibold().child(if ed.original.id == 0 {
                t!("New song")
            } else {
                t!("Edit song")
            }))
            .when(ed.original.id != 0, |d| {
                d.child(
                    Button::new("delete")
                        .small()
                        .custom(quiet_danger)
                        .icon(IconName::Trash)
                        // An icon in a narrow window, so the heading isn't cut short.
                        .map(|b| match ed.width.get() < scaled_px(420., cx) {
                            true => b.tooltip(t!("Delete…")).accessibility_label(t!("Delete…")),
                            false => b.label(t!("Delete…")),
                        })
                        .mr_2()
                        .on_click(cx.listener(|this, _, window, cx| {
                            let Some(ed) = &this.editor else { return };
                            let (id, title) = (ed.original.id, ed.original.title.clone());
                            this.confirm_delete(id, title, window, cx);
                        })),
                )
            })
            .child(
                Button::new("cancel")
                    .small()
                    .label(t!("Cancel"))
                    .on_click(cx.listener(|this, _, window, cx| this.cancel_edit(window, cx))),
            )
            .child(
                Button::new("save")
                    .small()
                    .primary()
                    .icon(IconName::Save)
                    .label(t!("Save"))
                    .tooltip(t!("Save (%{keys})", keys = key_label("secondary-s")))
                    // The pointer often rests here as the editor opens: keep the bubble off the preview.
                    .tooltip_placement(Placement::Left)
                    .on_click(cx.listener(|this, _, window, cx| this.save_song(window, cx))),
            );

        let tabs = TabBar::new("song-editor-tabs")
            .underline()
            .small()
            .selected_index(ed.tab)
            .child(Tab::new().label(t!("Lyrics")))
            .child(Tab::new().label(t!("Details")))
            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                if let Some(ed) = &mut this.editor {
                    ed.tab = *ix;
                }
                cx.notify();
            }));

        let body = if ed.tab == 0 {
            // One muted line; the full syntax (or the whole Clean up note) shows on hover.
            let (hint, tip): (SharedString, SharedString) = match cleaned_note.clone() {
                Some(note) => (note.clone(), note),
                None => (
                    t!("[Chorus] section · [G] chord").into(),
                    t!("[Chorus] on its own line starts a section · blank line starts a slide · \
                        [G] before a syllable is a chord for the band")
                    .into(),
                ),
            };
            let tools = h_flex()
                .flex_wrap()
                .justify_end()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id("lyrics-hint")
                        .flex_1()
                        .min_w(scaled(120.))
                        .truncate()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(hint)
                        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx)),
                )
                .when(cleaned_note.is_some(), |row| {
                    row.child(
                        Button::new("revert-clean-up")
                            .xsmall()
                            .outline()
                            .label(t!("Revert"))
                            .tooltip(t!("Put back the lyrics and fields as they were before Clean up"))
                            .on_click(cx.listener(|this, _, window, cx| this.revert_clean_up(window, cx))),
                    )
                })
                .child(
                    Switch::new("show-translation")
                        .xsmall()
                        .checked(ed.show_translation)
                        .label(SharedString::from(t!("Translation")))
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            if let Some(ed) = &mut this.editor {
                                ed.show_translation = *on;
                            }
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("clean-up-lyrics")
                        .xsmall()
                        .ghost()
                        .label(t!("Clean up"))
                        .tooltip(t!(
                            "Headings to [Section] markers, chord lines above the words inline, \
                             a CCLI footer into the empty fields, spacing tidied"
                        ))
                        .on_click(cx.listener(|this, _, window, cx| this.clean_up_lyrics(window, cx))),
                );
            let column = |area: &Entity<TextareaState>, label: &'static str| {
                div().flex_1().min_w_0().h_full().child(Textarea::new(area).h_full().aria_label(t!(label)))
            };
            v_flex()
                .flex_1()
                .min_h_0()
                .gap_3()
                .child(pair(
                    labeled(tk!("Title"), Input::new(&ed.title).into_any_element()),
                    labeled(tk!("Writers"), Input::new(&ed.author).into_any_element()),
                ))
                .child(
                    v_flex().flex_1().min_h_0().gap_1p5().child(tools).child(
                        // Side by side while the form has room for two lines of lyrics, else the translation under.
                        div()
                            .flex()
                            .when(ed.width.get() - px(24. + 16.) - card_w < scaled_px(400., cx), |d| d.flex_col())
                            .flex_1()
                            .min_h_0()
                            .gap_3()
                            .child(column(&ed.lyrics, tk!("Lyrics")))
                            .when(ed.show_translation, |d| d.child(column(&ed.translation, tk!("Translation")))),
                    ),
                )
                .into_any_element()
        } else {
            let transpose = {
                let step = |id: &'static str, icon: IconName, semitones: i32, tip: &'static str| {
                    Button::new(id)
                        .outline()
                        .icon(icon)
                        .tooltip(t!(tip))
                        .on_click(cx.listener(move |this, _, window, cx| this.transpose_song(semitones, window, cx)))
                };
                let down = tk!("Transpose down a semitone: chords and key");
                let up = tk!("Transpose up a semitone: chords and key");
                h_flex()
                    .gap_1()
                    .child(step("transpose-down", IconName::Minus, -1, down))
                    .child(step("transpose-up", IconName::Plus, 1, up))
                    .into_any_element()
            };
            let input = |state: &Entity<InputState>| Input::new(state).into_any_element();
            // Groups: how it plays, the music, where it comes from, licensing, notes.
            v_flex()
                .id("song-details")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap_6()
                .child(
                    v_flex()
                        .gap_3()
                        .child(pair(labeled(tk!("Arrangement"), order_picker), labeled(tk!("Order"), input(&ed.arrangement))))
                        .child(pair(
                            labeled(tk!("Theme"), theme_select.into_any_element()),
                            labeled(tk!("Lines per slide"), lines_select.into_any_element()),
                        ))
                        .child(labeled(tk!("Backing track (starts with the song's first slide)"), track_select.into_any_element())),
                )
                .child(
                    v_flex()
                        .gap_3()
                        .child(pair(
                            h_flex()
                                .gap_3()
                                .child(labeled(tk!("Key"), input(&ed.key)).flex_1())
                                .child(labeled(tk!("Transpose"), transpose)),
                            labeled(tk!("Tempo"), input(&ed.tempo)),
                        ))
                        .child(labeled(tk!("Tags"), input(&ed.tags))),
                )
                .child(
                    v_flex()
                        .gap_3()
                        .child(labeled(tk!("Alternate title"), input(&ed.alt_title)))
                        .child(pair(
                            labeled(tk!("Song book"), input(&ed.songbook)),
                            labeled(tk!("Number"), input(&ed.songbook_number)),
                        )),
                )
                .child(pair(
                    labeled(tk!("Copyright"), input(&ed.copyright)),
                    labeled(tk!("CCLI song number"), input(&ed.ccli)),
                ))
                .child(labeled(tk!("Notes"), Textarea::new(&ed.notes).h(scaled(96.)).into_any_element()))
                .into_any_element()
        };
        let form = v_flex().flex_1().min_w_0().gap_3().child(tabs).child(body);

        let preview = v_flex()
            .id("editor-preview")
            .w(card.width + px(2.))
            .flex_none()
            .gap_1p5()
            .overflow_y_scroll()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(theme.muted_foreground)
                    .child(match slides.len() {
                        1 => t!("PREVIEW · 1 slide"),
                        n => t!("PREVIEW · %{count} slides", count = n),
                    }),
            )
            .children(problems.iter().map(|p| {
                h_flex()
                    .gap_1()
                    .text_xs()
                    .text_color(theme.warning)
                    .child(Icon::new(IconName::CircleAlert).xsmall())
                    .child(p.clone())
            }))
            .children(slides.iter().zip(renders).map(|(s, render)| {
                let (kind, _) = section_kind(&s.label);
                v_flex()
                    .items_start()
                    .gap_1()
                    .when(!s.label.is_empty(), |d| d.child(section_pill(&s.label, kind)))
                    .child(
                        div()
                            .w(card.width + px(2.))
                            .h(card.height + px(2.))
                            .flex_none()
                            .rounded_md()
                            .overflow_hidden()
                            .border_1()
                            .border_color(theme.border)
                            .child(render),
                    )
            }));

        let width = ed.width.clone();
        let measure = canvas(
            move |bounds, window, _| {
                if width.replace(bounds.size.width) != bounds.size.width {
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        );
        let body = if under {
            let body = v_flex().id("editor-body").flex_1().min_h_0().overflow_y_scroll().gap_4().p_3();
            body.child(form.w_full().h_full().flex_none()).child(preview)
        } else {
            let body = h_flex().id("editor-body").flex_1().min_h_0().items_start().gap_4().p_3();
            body.child(form.h_full()).child(preview.h_full())
        };
        div().size_full().relative().child(measure.absolute().size_full()).child(v_flex().size_full().child(header).child(body))
    }
}

/// A library tab's empty state: its first action primary, any others outline, all small; the text
/// wraps to the same measure in every tab.
pub(super) fn library_empty(
    icon: IconName,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    actions: Vec<Button>,
    cx: &App,
) -> Div {
    let has_actions = !actions.is_empty();
    let buttons = actions.into_iter().enumerate().map(|(ix, b)| if ix == 0 { b.small().primary() } else { b.small().outline() });
    empty_state(icon, title, body, cx)
        .w_full()
        .max_w(scaled(260.))
        .mx_auto()
        .when(has_actions, |d| d.child(h_flex().mt_2().gap_2().flex_wrap().justify_center().children(buttons)))
}

/// A song row's height with its second line (author, Shown date), the tallest it gets: the song list's estimate for
/// rows it has not measured (`Operator::song_rows`). Rows never wrap, so it changes only with their
/// style. At the Normal text size.
pub(super) const SONG_ROW_H: f32 = 52.;

/// A row of a library list (Songs, Bible results, Service, Listen, Media): selected is a primary
/// outline over a faint fill (`list_active` alone is barely visible in light appearance). Every row
/// keeps its 1 px border, so selecting never resizes it or moves its content.
pub(super) fn list_row(row: Stateful<Div>, selected: bool, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    row.px_2()
        .py_1()
        .rounded_md()
        .cursor_pointer()
        .border_1()
        .border_color(if selected { theme.list_active_border } else { theme.transparent })
        .map(|d| if selected { d.bg(theme.list_active) } else { d.hover(|d| d.bg(theme.list_hover)) })
}

/// A song's slides with its translation's lines under theirs, split at its own lines per slide,
/// else at `max_lines` (0 = no limit). Clear `translation` (as `Item::present` does) to leave it off.
pub(super) fn song_slides(song: &Song, max_lines: usize) -> Vec<SlideItem> {
    let max_lines = song.max_lines.map_or(max_lines, |n| n as usize);
    song::translated_slides(&song.lyrics, &song.translation, &song.arrangement, max_lines)
        .into_iter()
        .map(|s| {
            // Chord text only when it differs, so other slides' empty `chords` mean the same.
            let chords = if s.chords == s.text { "".into() } else { s.chords.into() };
            SlideItem { label: s.label.into(), text: s.text.into(), caption: "".into(), verses: None, chords }
        })
        .collect()
}

/// The first of `slides` with this lyric line, as `Operator::found_line` gives it; None when the song's order leaves
/// that line out.
pub(super) fn slide_with(slides: &[SlideItem], line: &str) -> Option<usize> {
    slides.iter().position(|s| crate::output::plain_text(&s.text).lines().any(|l| l.trim() == line))
}

/// `song` (as its service item presents it) built for the output.
pub(super) fn built(song: &Song, prefs: &Prefs) -> Built {
    let slides = song_slides(song, prefs.max_lines);
    Built {
        group: slides.iter().map(|s| s.text.clone()).collect(),
        slides,
        footer: copyright_line(song, &prefs.ccli_licence).into(),
        theme: theme::pick(&prefs.themes, &[song.theme_id, prefs.song_theme]),
    }
}

/// "Public domain" as a copyright field says it in the app's languages.
const PUBLIC_DOMAIN: [&str; 5] = ["public domain", "dominio público", "domínio público", "퍼블릭 도메인", "domain publik"];

/// CCLI asks for title, writers, copyright and the church's licence number at least once.
pub(super) fn copyright_line(song: &Song, licence: &str) -> String {
    let copyright = song.copyright.trim();
    if copyright.is_empty() && song.ccli.trim().is_empty() {
        return String::new();
    }
    let unsigned = copyright.trim_start_matches(['©', ' ']);
    let said = unsigned.to_lowercase();
    // Where the field says "public domain", if it does: first, or beside an owner of the music alone.
    let copyright = match PUBLIC_DOMAIN.iter().find_map(|words| said.find(words)) {
        Some(0) => unsigned.to_string(),
        None if !copyright.is_empty() && !copyright.contains('©') => format!("© {copyright}"),
        _ => copyright.to_string(),
    };
    // Licensing wants "CCLI" and the numbers as they are: translations keep both.
    let ccli = (!song.ccli.trim().is_empty()).then(|| t!("CCLI Song # %{number}", number = song.ccli.trim()).into_owned());
    // CCLI's are numbers; another licence ("OneLicense A-701234") names itself.
    let licence = match licence.chars().any(char::is_alphabetic) {
        false if !licence.is_empty() => t!("CCLI Licence # %{number}", number = licence).into_owned(),
        _ => licence.to_string(),
    };
    [song.title.trim().to_string(), song.author.trim().to_string(), copyright, ccli.unwrap_or_default(), licence]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Tags compare without case.
fn same_tag(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// "No limit", "1 line", "4 lines".
pub(crate) fn lines_label(n: u32) -> String {
    match n {
        0 => t!("No limit").into(),
        1 => t!("1 line").into(),
        n => t!("%{count} lines", count = n).into(),
    }
}

/// What a song's theme can be: the default song theme (None), then every theme, each as a menu names it.
fn song_theme_choices(prefs: &Prefs) -> Vec<(Option<i64>, SharedString)> {
    let default = t!("Default (%{theme})", theme = theme::pick(&prefs.themes, &[prefs.song_theme]).name);
    std::iter::once((None, default.into())).chain(prefs.themes.iter().map(|t| (Some(t.id), t.name.clone().into()))).collect()
}

/// The song row menu's submenu that gives every listed song one theme; none for a single song, whose own theme menu
/// does it.
fn listed_theme_menu(
    operator: &WeakEntity<Operator>,
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some((ids, choices)) = operator.upgrade().map(|op| {
        let op = op.read(cx);
        (op.listed_ids(), song_theme_choices(op.prefs.read(cx)))
    }) else {
        return menu;
    };
    if ids.len() < 2 {
        return menu;
    }
    let (operator, label) = (operator.clone(), t!("Theme for all %{count} listed songs", count = ids.len()));
    menu.separator().submenu(label, window, cx, move |menu, _, _| {
        choices.iter().fold(menu, |menu, (theme, name)| {
            let (operator, ids, theme) = (operator.clone(), ids.clone(), *theme);
            menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, window, cx| {
                _ = operator.update(cx, |this, cx| this.confirm_song_themes(ids.clone(), theme, window, cx));
            }))
        })
    })
}

/// A song list's "Shown 7 Dec 2026" for the day starting at UTC midnight `secs` (as `Db::last_shown` gives it).
fn shown_label(secs: i64, locale: Option<&str>) -> SharedString {
    t!("Shown %{day}", day = day_label(secs, locale)).into()
}

/// The day `secs` (unix seconds at UTC midnight, as `Db::last_shown`) falls on: "7 Dec 2026" in `locale`.
pub(crate) fn day_label(secs: i64, locale: Option<&str>) -> String {
    // That day's local noon has the same date.
    let noon = super::service::local_noon(secs.div_euclid(86_400));
    crate::platform::date(noon, crate::platform::DateStyle::Medium, locale)
}

#[cfg(test)]
mod tests {
    use super::{Item, ShownToday, Song, copyright_line, slide_with, song_slides};
    use crate::db::Db;

    #[test]
    fn the_copyright_line_says_only_what_is_true() {
        let line = |copyright: &str, licence| {
            copyright_line(&Song { title: "Joy".into(), copyright: copyright.into(), ..Song::default() }, licence)
        };
        assert_eq!(line("2004 Someone", "12345"), "Joy · © 2004 Someone · CCLI Licence # 12345");
        // Nobody owns a song in the public domain, however its field says so.
        assert_eq!(line("Public Domain", ""), "Joy · Public Domain");
        assert_eq!(line(" © Public domain ", ""), "Joy · Public domain");
        assert_eq!(line("Dominio público", ""), "Joy · Dominio público");
        // One sign is enough, and an owner of the music alone keeps theirs.
        assert_eq!(line("© 2004 Someone", ""), "Joy · © 2004 Someone");
        for own in ["Words: public domain. Music © 2004 Someone", "© 2004 Someone (words: public domain)", "Words: Public Domain"] {
            assert_eq!(line(own, ""), format!("Joy · {own}"));
        }
        // Another licence than CCLI's names itself.
        assert_eq!(line("2004 Someone", "OneLicense A-701234"), "Joy · © 2004 Someone · OneLicense A-701234");
    }

    #[test]
    fn a_song_is_recorded_once_a_day() -> anyhow::Result<()> {
        let db = Db::open_in_memory()?;
        let song = |id| Song { id: db.save_song(&Song { title: format!("Song {id}"), ..Song::default() }).unwrap(), ..Song::default() };
        let (a, b) = (song(1), song(2));
        let mut shown = ShownToday::default();
        // The first slide plans the write; a second song waits for the same one; nothing is written yet.
        assert!(shown.note(20_000, &a));
        assert!(!shown.note(20_000, &a));
        assert!(!shown.note(20_000, &b));
        assert_eq!(db.song_usage_csv()?.lines().count(), 1, "only the header before the write");
        assert_eq!(shown.record(&db), [a.id, b.id]);
        assert!(shown.record(&db).is_empty(), "written once");
        assert!(!shown.note(20_000, &a), "a later slide that day costs no write");
        // The next day starts over (the library keys its own day, so the write adds nothing).
        assert!(shown.note(20_001, &a));
        assert!(shown.record(&db).is_empty());
        // A failed write is forgotten, so the song's next slide that day tries again.
        let c = song(3);
        assert!(shown.note(20_001, &c));
        db.conn().pragma_update(None, "query_only", true)?;
        assert!(shown.record(&db).is_empty());
        db.conn().pragma_update(None, "query_only", false)?;
        assert!(shown.note(20_001, &c), "the failed song is noted again");
        assert_eq!(shown.record(&db), [c.id]);
        Ok(())
    }

    #[test]
    fn song_lines_override_the_setting() {
        let song = Song { lyrics: "a\nb\nc\nd".into(), ..Song::default() };
        let count = |max_lines: Option<u32>, setting| song_slides(&Song { max_lines, ..song.clone() }, setting).len();
        assert_eq!((count(None, 4), count(None, 1)), (1, 4));
        assert_eq!((count(Some(2), 4), count(Some(2), 0)), (2, 2));
        // 0 = no limit, whatever the setting.
        assert_eq!(count(Some(0), 1), 1);
    }

    #[test]
    fn service_items_build_slides_in_their_choices() {
        let song = Song {
            lyrics: "[V1]\na\nb\n[C]\nc\nd".into(),
            max_lines: Some(2),
            arrangements: vec![("Short".into(), "C".into())],
            ..Song::default()
        };
        let slides = |arrangement: Option<&str>, max_lines, setting| {
            let arrangement = arrangement.map(str::to_string);
            let item = Item::Song { song_id: 1, title: String::new(), arrangement, theme_id: None, max_lines, hide_translation: false };
            song_slides(&item.present(song.clone()), setting).into_iter().map(|s| s.text.to_string()).collect::<Vec<_>>()
        };
        assert_eq!(slides(None, None, 4), ["a\nb", "c\nd"]);
        assert_eq!(slides(Some("Short"), None, 4), ["c\nd"]);
        // The item's lines per slide beat the song's own and the setting.
        assert_eq!(slides(Some("Short"), Some(1), 4), ["c", "d"]);
        assert_eq!(slides(None, Some(0), 1), ["a\nb", "c\nd"]);
        // A name the song no longer has: its default order.
        assert_eq!(slides(Some("Gone"), None, 4), ["a\nb", "c\nd"]);
    }

    #[test]
    fn a_found_line_is_on_its_first_slide() {
        let song = Song {
            lyrics: "[V1]\n[G]one [C]two\nthree\n[C]\nglo[D]ry\n[V2]\nfour\n[B]\nleft out".into(),
            translation: "[V1]\nuno dos\n[V2]\ncuatro".into(),
            arrangement: "V1 C V2 C".into(),
            ..Song::default()
        };
        let slides = song_slides(&song, 1);
        let on = |query: &str| slide_with(&slides, &crate::find::matching_line(&song, query, false).unwrap());
        // The slides: one two / uno dos, three, glory, four / cuatro, glory.
        assert_eq!((slides.len(), on("two"), on("three"), on("glory")), (5, Some(0), Some(1), Some(2)));
        assert_eq!((on("dos"), on("cuatro"), on("left")), (Some(0), Some(3), None));
    }

    #[test]
    fn translations_show_unless_the_item_hides_them() {
        let song = Song { lyrics: "[V1]\na\nb\nc".into(), translation: "[V1]\nA\nB\nC".into(), ..Song::default() };
        let m = crate::output::SECONDARY;
        let texts = |song: &Song, max| song_slides(song, max).into_iter().map(|s| s.text.to_string()).collect::<Vec<_>>();
        // Loaded from Songs: with the translation; two lines per slide are two pairs.
        assert_eq!(texts(&song, 2), [format!("a\n{m}A\nb\n{m}B"), format!("c\n{m}C")]);
        let hidden =
            Item::Song { song_id: 1, title: String::new(), arrangement: None, theme_id: None, max_lines: None, hide_translation: true };
        assert_eq!(texts(&hidden.present(song.clone()), 2), ["a\nb", "c"]);
    }
}
