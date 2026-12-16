//! Where the operator is: loading an item, the way back to the one on air, and where each item and the service
//! stopped.
use super::*;
use crate::db::ServiceItem;

actions!(operator, [Resume]);

/// The slide on screen is written this long after it went up, with the ones shown meanwhile: never in a key's own frame.
const SAVE_AFTER: Duration = Duration::from_secs(1);

/// The offer to resume, so *Resume* from the palette takes it down too.
struct ResumeOffer;

/// What `Places.recent` keeps at most.
const MAX_RECENT: usize = 12;

/// What fills the slide pane: one of a song, a chapter, or a service or media item.
#[derive(Default)]
pub(super) struct Loaded {
    pub song: Option<Song>,
    /// `Operator.song_item`.
    pub song_item: Option<Item>,
    pub chapter: Option<scripture::Chapter>,
    pub custom: Option<Item>,
}

/// The places the operator can come back to, all in memory. Its default is a fresh start.
#[derive(Default)]
pub(super) struct Places {
    /// What is on air while another item, not shown yet, is loaded. None once a slide of the loaded one shows.
    pub on_air: Option<OnAir>,
    /// What is on air of a song that was deleted since: back as `on_air` with the song (`song_back`).
    deleted: Option<OnAir>,
    /// The slide each service item but a song showed last, by item id, while an output was open: it opens there again
    /// (`reopens_at`). Forgotten when the outputs are hidden or shown, so a rehearsal doesn't set where Sunday starts.
    pub shown: HashMap<i64, usize>,
    /// The service item's slide that went up last while an output was open, for the next launch; forgotten when the
    /// outputs are hidden.
    stopped: Option<Stopped>,
    /// `stopped` waits to be written (`save_place`).
    saving: bool,
    /// Where the app stopped before this launch, until *Resume* goes there.
    pub offer: Option<Stopped>,
    /// What was on screen, newest first. The first one is what is on screen, but for a song deleted since.
    recent: Vec<Recent>,
}

/// Something that was on screen, to go back to (`Operator::go_back_to`).
#[derive(Clone)]
pub(super) struct Recent {
    /// As a service item. One of a service is kept up with it (`item_changed`), but for a passage, which may have grown
    /// on screen.
    item: Item,
    /// The service item it was.
    entry: Option<i64>,
    /// The slide it was left at; not kept up while it is on screen.
    slide: usize,
}

impl Recent {
    /// The same service item, or the same thing from the library.
    fn same(&self, other: &Recent) -> bool {
        self.entry == other.entry && (self.entry.is_some() || self.item == other.item)
    }
}

impl Places {
    /// `recent` is the newest, listed once.
    fn put_first(&mut self, recent: Recent) {
        self.recent.retain(|r| !r.same(&recent));
        self.recent.insert(0, recent);
        self.recent.truncate(MAX_RECENT);
    }

    /// Bible `id` was removed: its passages go, and those with it as second translation go on in one language. True when
    /// the one on air does.
    pub fn bible_removed(&mut self, id: i64) -> bool {
        let mut on_air_changed = false;
        self.on_air.take_if(|on_air| {
            let Some(ch) = &mut on_air.item.chapter else { return false };
            on_air_changed = ch.second.take_if(|s| s.0 == id).is_some();
            ch.bible == id
        });
        self.recent.retain_mut(|r| {
            let Item::Passage { bible_id, second_bible_id, .. } = &mut r.item else { return true };
            second_bible_id.take_if(|second| *second == id);
            *bible_id != id
        });
        on_air_changed
    }

    /// Media file `id` was deleted: an id can come back as another file's. An item left with no file is passed over, but
    /// stays: the first is what is on screen.
    pub fn media_deleted(&mut self, id: i64) {
        for r in &mut self.recent {
            if let Item::Media { ids, .. } = &mut r.item {
                ids.retain(|&other| other != id);
            }
        }
    }

    /// Service item `id` is `item` now: gone back to, it has its corrected words and choices.
    pub fn item_changed(&mut self, id: i64, item: &Item) {
        if !matches!(item, Item::Passage { .. }) {
            self.recent.iter_mut().filter(|r| r.entry == Some(id)).for_each(|r| r.item = item.clone());
        }
    }

    /// Songs were merged into others (`MergedSongs`).
    pub fn songs_merged(&mut self, merged: &HashMap<i64, i64>) {
        // Read again when Previous goes back to it.
        if let Some(song) = self.on_air.as_mut().and_then(|on_air| on_air.item.song.as_mut())
            && let Some(&id) = merged.get(&song.id)
        {
            song.id = id;
        }
        for mut recent in std::mem::take(&mut self.recent).into_iter().rev() {
            if let Item::Song { song_id, .. } = &mut recent.item {
                *song_id = merged.get(song_id).copied().unwrap_or(*song_id);
            }
            self.put_first(recent);
        }
    }

    /// Service item `was`, taken out while it was edited, was added back as `id`.
    pub fn recent_added_back(&mut self, was: i64, id: i64) {
        self.recent.iter_mut().filter(|r| r.entry == Some(was)).for_each(|r| r.entry = Some(id));
    }

    /// The slides of service item `id` were edited: `to` is where each went.
    pub fn slides_moved(&mut self, id: i64, to: impl Fn(usize) -> Option<usize>) {
        if let Some(ix) = self.shown.remove(&id).and_then(&to) {
            self.shown.insert(id, ix);
        }
        for r in self.recent.iter_mut().filter(|r| r.entry == Some(id)) {
            r.slide = to(r.slide).unwrap_or(r.slide);
        }
    }

    /// A slide of the loaded item is on screen: what was on air before it no longer is.
    pub fn shown_another(&mut self) {
        (self.on_air, self.deleted) = (None, None);
    }

    /// Practice ended: only what really was on screen is kept, which practice never changes.
    pub fn leave_practice(&mut self) {
        *self = Self { stopped: self.stopped, recent: std::mem::take(&mut self.recent), ..Self::default() };
    }
}

/// The `resume` setting, as JSON: a slide of a service item, and the local day it was on screen (`service::local_day`).
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(super) struct Stopped {
    day: i64,
    service: i64,
    item: i64,
    slide: usize,
}

/// The item on air behind the loaded one. Which service item it is, is `Operator.live_item`.
pub(super) struct OnAir {
    pub item: Loaded,
    /// `Operator.item_title` while it was loaded.
    title: SharedString,
    /// Its slides as they were, and the one on screen.
    slides: Vec<SlideItem>,
    ix: usize,
    /// `Operator.service_resume` and `loaded_at` while it was loaded.
    pub resume: Option<i64>,
    loaded_at: Option<(i64, Instant, f64)>,
}

/// The item whose slide went up last, as `Operator::item_on_screen` finds it.
pub(super) struct OnScreen<'a> {
    pub title: &'a SharedString,
    pub song: Option<&'a Song>,
    pub custom: Option<&'a Item>,
    pub slides: &'a [SlideItem],
    /// The slide on screen.
    pub ix: usize,
}

/// An item's slides and what they share, built without loading it.
pub(super) struct Built {
    pub slides: Vec<SlideItem>,
    /// As `Operator`'s fields of these names.
    pub group: Arc<[SharedString]>,
    pub footer: SharedString,
    pub theme: Arc<Theme>,
}

impl Built {
    /// Slide `ix` as the output shows it.
    pub fn live(&self, ix: usize) -> Option<Live> {
        let slide = self.slides.get(ix)?;
        Some(Live {
            text: slide.text.clone(),
            caption: slide.caption.clone(),
            footer: if ix == 0 { self.footer.clone() } else { "".into() },
            item_footer: self.footer.clone(),
            group: self.group.clone(),
            prose: slide.verses.is_some(),
            theme: self.theme.clone(),
            ..Live::default()
        })
    }
}

impl Operator {
    /// Puts `item` in the slide pane, from its top, with nothing live or cued: every load comes here. Never changes the
    /// output; the item on air is kept for Previous. Whoever loads a service item marks it loaded afterwards.
    pub(super) fn load(&mut self, item: Loaded, cx: &mut Context<Self>) {
        let was = Loaded {
            song: std::mem::replace(&mut self.song, item.song),
            song_item: std::mem::replace(&mut self.song_item, item.song_item),
            chapter: std::mem::replace(&mut self.chapter, item.chapter),
            custom: std::mem::replace(&mut self.custom, item.custom),
        };
        let slides = std::mem::take(&mut self.slides);
        // Nothing shown since the load before this one: that item isn't on air, the one kept then still is.
        if let Some(ix) = self.live_ix {
            let (resume, loaded_at) = (self.service_resume, self.loaded_at);
            self.places.on_air = Some(OnAir { item: was, title: self.item_title.clone(), slides, ix, resume, loaded_at });
        }
        self.reset_position();
        self.build_slides(cx);
        cx.notify();
    }

    /// The loaded item is gone from the library: nothing is loaded. If it was on air, the caller decides whether
    /// Previous has a way back to it.
    pub(super) fn unload(&mut self, cx: &mut Context<Self>) {
        self.load(Loaded::default(), cx);
        self.item_title = "".into();
        self.item_subtitle = "".into();
    }

    /// Song `id` was deleted: it is no longer loaded and Previous has no way back to it, until it is restored. The
    /// output keeps its words.
    pub(super) fn unload_song(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.song.as_ref().is_some_and(|s| s.id == id) {
            self.unload(cx);
        }
        if self.song_on_screen() == Some(id) {
            self.places.deleted = self.places.on_air.take();
        }
    }

    /// The song whose slide went up last: the loaded one, or the one on air behind it.
    pub(super) fn song_on_screen(&self) -> Option<i64> {
        let song = match self.live_ix {
            Some(_) => self.song.as_ref(),
            None => self.places.on_air.as_ref()?.item.song.as_ref(),
        };
        song.map(|s| s.id)
    }

    /// Songs were added or restored. The deleted one on screen is the item on air again, and loaded at its slide when
    /// nothing is; a service item loaded while its song was deleted is loaded again with it.
    pub(super) fn song_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let db = self.db.clone();
        let there = |on_air: &mut OnAir| on_air.item.song.as_ref().is_some_and(|s| matches!(db.song(s.id), Ok(Some(_))));
        let back = self.places.deleted.take_if(there);
        let on_air = back.is_some();
        self.places.on_air = back.or(self.places.on_air.take());
        if self.song.is_some() || self.chapter.is_some() || self.custom.is_some() {
            return;
        }
        if on_air && (self.loaded_item.is_none() || self.loaded_item == self.live_item) {
            self.back_on_air(cx);
        } else if let Some(ix) = self.service.iter().position(|e| Some(e.id) == self.loaded_item && e.available) {
            self.load_behind_editor(ix, window, cx);
        }
    }

    /// Previous before the loaded item has shown anything: loads the item on air again, at its slide, as both are now.
    /// The output isn't touched, so a video plays on and nothing fades. Does nothing when no item is on air.
    pub(super) fn back_on_air(&mut self, cx: &mut Context<Self>) {
        let Some(OnAir { mut item, slides, ix, resume, loaded_at, .. }) = self.places.on_air.take() else { return };
        self.read_again(&mut item);
        self.reset_position();
        Loaded { song: self.song, song_item: self.song_item, chapter: self.chapter, custom: self.custom } = item;
        (self.loaded_item, self.service_resume, self.loaded_at) = (self.live_item, resume, loaded_at);
        if self.ix_of(self.live_item).is_some() {
            self.service_sel = self.live_item;
        }
        self.slides = slides;
        self.live_ix = Some(ix);
        self.build_slides(cx);
        self.scroll_target = self.live_ix;
        cx.notify();
    }

    /// The item on air behind the loaded one as it is saved now: its song, and its service item's own choices.
    fn read_again(&self, item: &mut Loaded) {
        if let Some(song) = &mut item.song
            && let Some(saved) = self.full_song(song.id)
        {
            *song = saved;
        }
        let entry = self.service.iter().find(|e| Some(e.id) == self.live_item);
        match entry.map(|e| &e.item) {
            Some(it @ Item::Song { .. }) if item.song.is_some() => item.song_item = Some(it.clone()),
            Some(it) if item.custom.is_some() => item.custom = Some(it.clone()),
            _ => {}
        }
    }

    /// The slide on air behind the loaded item, built again for a restyle. None when there is none, and for what has
    /// no editor or keeps its look until the next slide: a passage, a countdown or media.
    pub(super) fn on_air_live(&mut self, cx: &App) -> Option<Live> {
        let mut on_air = self.places.on_air.take()?;
        self.read_again(&mut on_air.item);
        if let Some(song) = &on_air.item.song {
            on_air.title = song.title.clone().into();
        }
        let prefs = self.prefs.read(cx);
        let built = match &on_air.item {
            Loaded { song: Some(song), song_item: Some(item), .. } => Some(songs::built(&item.present(song.clone()), prefs)),
            Loaded { song: Some(song), .. } => Some(songs::built(song, prefs)),
            Loaded { custom: Some(item @ Item::Custom { .. }), .. } => Some(service::built(item, prefs)),
            _ => None,
        };
        let live = built.and_then(|built| {
            on_air.ix = same_place(&on_air.slides, &built.slides, on_air.ix)?;
            let live = built.live(on_air.ix);
            on_air.slides = built.slides;
            live
        });
        self.places.on_air = Some(on_air);
        live
    }

    /// Slide `ix` of the item on screen went up: noted if that is an item of the open service.
    pub(super) fn note_shown(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(entry) = self.service.iter().find(|e| Some(e.id) == self.live_item) else { return };
        // A song sung again starts at its top.
        let (item, song) = (entry.id, matches!(entry.item, Item::Song { .. }));
        let Some(service) = self.service_id.filter(|_| self.output_in_use(cx)) else { return };
        if !song {
            self.places.shown.insert(item, ix);
        }
        self.places.stopped = Some(Stopped { day: service::local_day(), service, item, slide: ix });
        if !std::mem::replace(&mut self.places.saving, true) {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SAVE_AFTER).await;
                _ = this.update(cx, |this, _| this.save_place());
            })
            .detach();
        }
    }

    /// Writes the place `note_shown` left to write; also at quit.
    pub(super) fn save_place(&mut self) {
        if std::mem::take(&mut self.places.saving) {
            self.write_place();
        }
    }

    fn write_place(&self) {
        let place = self.places.stopped.and_then(|stopped| serde_json::to_string(&stopped).ok()).unwrap_or_default();
        if let Err(e) = self.db.set_setting("resume", &place) {
            log::error!("where the service is wasn't saved: {e:#}");
        }
    }

    /// The outputs are hidden or shown. Forgotten when showing too: an output window can also be closed by itself.
    pub(super) fn forget_shown(&mut self, hidden: bool) {
        self.places.shown.clear();
        // Kept when showing: after a crash the outputs are often shown before *Resume* is pressed.
        if hidden {
            self.places.stopped = None;
            self.write_place();
        }
    }

    /// At launch, and when practice ends: offers to go back to the slide that was on screen when the app stopped or
    /// practice started, if that was today and its item is still there.
    pub(super) fn offer_resume(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.db.setting("resume").ok().flatten().and_then(|json| serde_json::from_str::<Stopped>(&json).ok());
        let Some(stopped) = saved.filter(|s| s.day == service::local_day()) else { return };
        let items = self.db.service_items(stopped.service).unwrap_or_default();
        // Numbered as the service list numbers them.
        let Some(ix) = items.iter().filter(|it| it.item.is_presentable()).position(|it| it.id == stopped.item) else { return };
        self.places.offer = Some(stopped);
        let this = cx.entity().downgrade();
        let note = t!("You were at item %{item}, slide %{slide}.", item = ix + 1, slide = stopped.slide + 1);
        let note = Notification::info(note).id::<ResumeOffer>().autohide(false).action(move |_, _, _| {
            let this = this.clone();
            let resume = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                _ = this.update(cx, |this, cx| this.resume(&Resume, window, cx));
            };
            Button::new("resume").small().primary().label(t!("Resume")).on_click(resume)
        });
        // The window's notification layer isn't up while the operator is being built.
        cx.defer_in(window, move |_, window, cx| window.push_notification(note, cx));
    }

    /// *Resume*: opens the service and the item offered, its slide cued. Shows nothing and opens no output.
    pub(super) fn resume(&mut self, _: &Resume, window: &mut Window, cx: &mut Context<Self>) {
        if self.places.offer.is_none() {
            return;
        }
        self.unless_unsaved(window, cx, |this, window, cx| {
            window.remove_notification::<ResumeOffer>(cx);
            let Some(Stopped { service, item, slide, .. }) = this.places.offer.take() else { return };
            // Taken out, or its service deleted, since it was offered.
            let items = this.report(this.db.service_items(service), window, cx).unwrap_or_default();
            if !items.iter().any(|it| it.id == item) {
                return window.push_notification(Notification::warning(t!("That's no longer there.")), cx);
            }
            if this.service_id != Some(service) {
                this.reload_services(Some(service), window, cx);
            }
            let Some(ix) = this.service.iter().position(|e| e.id == item) else { return };
            this.set_tab(2, window, cx);
            this.editor = None;
            this.load_behind_editor(ix, window, cx);
            // It may have fewer slides by now.
            this.cue = this.slides.len().checked_sub(1).map(|last| slide.min(last));
            this.scroll_target = this.cue;
        });
    }

    /// The slide service item `id` is cued at when loaded, its own slides being `first` to `last`: the one shown last,
    /// or from the start again once it was through.
    pub(super) fn reopens_at(&self, id: i64, first: usize, last: usize) -> usize {
        self.places.shown.get(&id).copied().filter(|ix| (first..last).contains(ix)).unwrap_or(first)
    }

    /// The item whose slide went up last: the loaded one, or the one on air behind it, a song deleted since too. What
    /// the band reads comes from here, so it stays while the operator loads or cues another item.
    pub(super) fn item_on_screen(&self) -> Option<OnScreen<'_>> {
        if let Some(ix) = self.live_ix {
            let (song, custom) = (self.song.as_ref(), self.custom.as_ref());
            return Some(OnScreen { title: &self.item_title, song, custom, slides: &self.slides, ix });
        }
        let OnAir { item, title, slides, ix, .. } = self.places.on_air.as_ref().or(self.places.deleted.as_ref())?;
        Some(OnScreen { title, song: item.song.as_ref(), custom: item.custom.as_ref(), slides, ix: *ix })
    }

    /// The slides of the item on screen, and the one that is up, when *Whole song* can light it: not while other words
    /// are up than that slide's, because new choices wait for the next slide or an edit for the lock.
    pub(super) fn whole_song(&self, cx: &App) -> Option<(&[SlideItem], usize)> {
        let (slides, ix) = self.words_on_screen()?;
        let up = match &self.over {
            Some(controls::Override::Logo { under, .. }) => &under.text,
            _ => &self.live.read(cx).text,
        };
        (self.cleared || slides[ix].text == *up).then_some((slides, ix))
    }

    /// The slides of the item whose words the stage shows, and the one on screen: not a countdown's, media's, or while
    /// quick text or the test pattern stands in for it.
    pub(super) fn words_on_screen(&self) -> Option<(&[SlideItem], usize)> {
        let other = self.over.as_ref().is_some_and(controls::Override::stands_in);
        let on = self.item_on_screen().filter(|_| !other)?;
        let words = !matches!(on.custom, Some(Item::Countdown { .. } | Item::Media { .. }));
        (words && on.ix < on.slides.len()).then_some((on.slides, on.ix))
    }

    /// The service or media item whose slide went up last, loaded or on air behind the loaded one, and that slide.
    pub(super) fn custom_on_screen(&self) -> Option<(&Item, usize)> {
        let on_screen = self.item_on_screen()?;
        Some((on_screen.custom?, on_screen.ix))
    }

    /// The slide show put slide `ix` of the item on screen up. Clamped: edited under the lock, the item can have fewer
    /// slides by now than the show.
    pub(super) fn slide_moved(&mut self, ix: usize) {
        if let Some(live_ix) = &mut self.live_ix {
            *live_ix = ix.min(self.slides.len().saturating_sub(1));
            self.scroll_target = self.live_ix;
        } else if let Some(on_air) = &mut self.places.on_air {
            on_air.ix = ix.min(on_air.slides.len().saturating_sub(1));
        }
    }

    // ---- recent ------------------------------------------------------------------------

    /// What is loaded, as a service item: one from the service with its choices.
    pub(super) fn loaded_as_item(&self) -> Option<Item> {
        match (&self.song, &self.chapter, &self.custom) {
            (Some(song), ..) => Some(self.song_item.clone().unwrap_or_else(|| Item::song(song.id, song.title.clone()))),
            (None, Some(ch), _) => Some(service::passage_item(ch)),
            (None, None, custom) => custom.clone(),
        }
    }

    /// What is on screen makes way: it is gone back to at the slide it is on now.
    pub(super) fn leave_recent(&mut self) {
        let behind = self.places.on_air.as_ref().or(self.places.deleted.as_ref()).map(|on_air| on_air.ix);
        if let Some((slide, first)) = self.live_ix.or(behind).zip(self.places.recent.first_mut()) {
            first.slide = slide;
        }
    }

    /// The first slide since loading goes up: the loaded item is the newest of `recent`. Only then, never at every
    /// slide, and not in practice.
    pub(super) fn note_recent(&mut self) {
        if self.practice.is_some() {
            return;
        }
        self.leave_recent();
        self.put_loaded_first();
    }

    fn put_loaded_first(&mut self) {
        if let Some(item) = self.loaded_as_item() {
            self.places.put_first(Recent { item, entry: self.loaded_item, slide: 0 });
        }
    }

    /// The loaded item changed into another one while on screen: a passage grew or has another second translation, or
    /// what was loaded was added to the service.
    pub(super) fn recent_changed(&mut self) {
        if self.live_ix.is_some() && self.practice.is_none() && !self.places.recent.is_empty() {
            self.places.recent.remove(0);
            self.put_loaded_first();
        }
    }

    /// What was on screen before, newest first: not what is there now from the loaded item. In practice, all that was
    /// before it but what is still there.
    fn recent(&self) -> &[Recent] {
        let recent = &self.places.recent;
        let loaded = || Some(Recent { item: self.loaded_as_item()?, entry: self.loaded_item, slide: 0 });
        let now = self.live_ix.is_some()
            && (self.practice.is_none() || recent.first().zip(loaded()).is_some_and(|(first, loaded)| first.same(&loaded)));
        &recent[usize::from(now).min(recent.len())..]
    }

    /// `recent` as the service list would show it. None when it can't be loaded any more: its song was deleted.
    fn recent_entry(&self, recent: &Recent) -> Option<service::Entry> {
        let item = recent.item.clone();
        let songs = match item {
            Item::Song { song_id, .. } => self.db.songs(&[song_id]).inspect_err(|e| log::error!("{e:#}")).unwrap_or_default(),
            _ => HashMap::new(),
        };
        let id = recent.entry.unwrap_or(0);
        let entry = self.entry(ServiceItem { id, ..ServiceItem::new(item) }, &songs);
        entry.available.then_some(entry)
    }

    /// What the palette lists as *Recent*.
    pub(super) fn recent_entries(&self) -> Vec<(Recent, service::Entry)> {
        self.recent().iter().filter_map(|r| Some((r.clone(), self.recent_entry(r)?))).collect()
    }

    /// The passages among `recent`, with their translations' names, for the Bible tab's menu.
    pub(super) fn recent_passages(&self) -> Vec<(Recent, String)> {
        let named = |r: &Recent| match &r.item {
            Item::Passage { label, bible_id, .. } => Some((r.clone(), format!("{label} · {}", self.bible_name(*bible_id)))),
            _ => None,
        };
        self.recent().iter().filter_map(named).collect()
    }

    /// `r`: back to what was on screen before. The item on air, before the loaded one has shown anything, as Previous.
    pub(super) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.places.on_air.is_some() {
            return self.unless_unsaved(window, cx, |this, _, cx| {
                this.editor = None;
                this.back_on_air(cx);
            });
        }
        if let Some(recent) = self.recent().iter().find(|r| self.recent_entry(r).is_some()).cloned() {
            self.go_back_to(recent, window, cx);
        }
    }

    /// Loads `recent` with the slide it was left at cued; what is still on air is loaded at its slide, as Previous does
    /// (`back_on_air`). Never changes the output. Only a service item becomes the resume point.
    pub(super) fn go_back_to(&mut self, recent: Recent, window: &mut Window, cx: &mut Context<Self>) {
        self.unless_unsaved(window, cx, move |this, window, cx| {
            this.editor = None;
            window.focus(&this.focus, cx);
            let on_air = this.places.on_air.is_some() && this.practice.is_none();
            if on_air && this.places.recent.first().is_some_and(|r| r.same(&recent)) {
                return this.back_on_air(cx);
            }
            let Some(entry) = this.recent_entry(&recent) else { return };
            this.load_listed(&entry, window, cx);
            // It may have fewer slides by now.
            this.cue = this.slides.len().checked_sub(1).map(|last| recent.slide.min(last));
            this.scroll_target = this.cue;
        });
    }

    /// Whether a slide went up and nothing was unloaded since: of the loaded item, or of the one on air behind it.
    pub(super) fn on_screen(&self) -> bool {
        self.live_ix.is_some() || self.places.on_air.is_some()
    }
}

/// Where slide `ix` of `old` is in `new`, the same item built again after an edit or for other lines per slide: the
/// slide whose words are on screen, else the one that took its place. None when `new` is empty.
pub(super) fn same_place(old: &[SlideItem], new: &[SlideItem], ix: usize) -> Option<usize> {
    let last = new.len().checked_sub(1)?;
    if ix >= old.len() {
        return Some(ix.min(last));
    }
    let (start, end) = unchanged_ends(old, new);
    if let Some(at) = unchanged(old.len(), new.len(), (start, end), ix) {
        return Some(at);
    }
    // Put in another order: the one slide that says the same.
    let only = |slides: &[SlideItem]| {
        let mut same = slides.iter().enumerate().filter(|(_, slide)| slide.text == old[ix].text).map(|(at, _)| at);
        same.next().filter(|_| same.next().is_none())
    };
    if let (Some(_), Some(at)) = (only(old), only(new)) {
        return Some(at);
    }
    // In the part that changed: the same section, and in it the same slide.
    let (was, now) = (section_runs(old), section_runs(new));
    let r = was.iter().position(|run| run.contains(&ix))?;
    let label = &old[ix].label;
    let nth = was[..r].iter().filter(|run| run.end > start && old[run.start].label == *label).count();
    let named = |run: &Range<usize>| run.end > start && run.start < new.len() - end && new[run.start].label == *label;
    let as_many = now.get(r).filter(|_| was.len() == now.len());
    // As many sections as before: the same one, also under a new name, unless they were put in another order.
    let to = as_many.filter(|run| new[run.start].label == *label).or(now.iter().filter(|run| named(run)).nth(nth)).or(as_many);
    let Some(to) = to else {
        return Some(ix.clamp(start, (new.len() - end).max(start + 1) - 1).min(last));
    };
    let (a, b) = (&old[was[r].clone()], &new[to.clone()]);
    let offset = ix - was[r].start;
    Some(to.start + unchanged(a.len(), b.len(), unchanged_ends(a, b), offset).unwrap_or(offset.min(b.len() - 1)))
}

/// How many slides at the start and at the end say the same in `old` and `new`, none counted twice.
fn unchanged_ends(old: &[SlideItem], new: &[SlideItem]) -> (usize, usize) {
    let same = |(a, b): &(&SlideItem, &SlideItem)| a.text == b.text;
    let start = old.iter().zip(new).take_while(same).count();
    let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(same).count();
    (start, end)
}

/// Where slide `ix` of `old` went among `new` slides, if it is in one of the unchanged ends.
fn unchanged(old: usize, new: usize, (start, end): (usize, usize), ix: usize) -> Option<usize> {
    let from_end = old - ix;
    if ix < start { Some(ix) } else { (from_end <= end).then(|| new - from_end) }
}

/// The slides of each section in a row ([section_starts]).
fn section_runs(slides: &[SlideItem]) -> Vec<Range<usize>> {
    section_starts(slides).chunk_by(|a, b| a == b).map(|run| run[0]..run[0] + run.len()).collect()
}

#[cfg(test)]
mod tests {
    use super::{HashMap, Item, MAX_RECENT, Places, Recent, SlideItem, same_place};

    /// "Label: words" per slide.
    fn slides(list: &[&str]) -> Vec<SlideItem> {
        let slide = |s: &&str| {
            let (label, text) = s.split_once(": ").unwrap_or(("", s));
            SlideItem {
                label: label.to_string().into(),
                text: text.to_string().into(),
                caption: "".into(),
                verses: None,
                chords: "".into(),
            }
        };
        list.iter().map(slide).collect()
    }

    /// The words slide `ix` of `old` is on in `new`.
    fn after(old: &[&str], new: &[&str], ix: usize) -> Option<usize> {
        same_place(&slides(old), &slides(new), ix)
    }

    fn song(id: i64, entry: Option<i64>) -> Recent {
        Recent { item: Item::song(id, String::new()), entry, slide: 1 }
    }

    fn passage(bible_id: i64, second_bible_id: Option<i64>) -> Recent {
        let (label, more) = ("John 3:16".to_string(), vec![]);
        let item = Item::Passage { bible_id, book: 43, chapter: 3, verse_start: Some(16), verse_end: Some(16), label, second_bible_id, more };
        Recent { item, entry: None, slide: 0 }
    }

    fn places(recent: Vec<Recent>) -> Places {
        Places { recent, ..Places::default() }
    }

    /// Song ids and service item ids, newest first.
    fn songs(places: &Places) -> Vec<(i64, Option<i64>)> {
        let id = |r: &Recent| match r.item {
            Item::Song { song_id, .. } => song_id,
            _ => 0,
        };
        places.recent.iter().map(|r| (id(r), r.entry)).collect()
    }

    #[test]
    fn recent_lists_each_thing_once_newest_first() {
        let mut p = places(vec![]);
        for r in [song(1, None), song(2, None), song(1, Some(7)), song(1, None)] {
            p.put_first(r);
        }
        // The song from the library and its service item are two places.
        assert_eq!(songs(&p), [(1, None), (1, Some(7)), (2, None)]);
        for id in 10..40 {
            p.put_first(song(id, None));
        }
        assert_eq!((p.recent.len(), songs(&p)[0]), (MAX_RECENT, (39, None)));
    }

    #[test]
    fn recent_follows_what_is_deleted_merged_or_moved() {
        let mut p = places(vec![passage(1, Some(2)), passage(2, None), song(5, None)]);
        p.bible_removed(2);
        assert_eq!(p.recent.len(), 2);
        assert!(matches!(p.recent[0].item, Item::Passage { bible_id: 1, second_bible_id: None, .. }));

        let mut p = places(vec![song(1, None), song(2, None), song(3, None)]);
        p.songs_merged(&HashMap::from([(1, 2)]));
        assert_eq!(songs(&p), [(2, None), (3, None)]);

        let mut p = places(vec![song(1, Some(7)), song(1, Some(8))]);
        p.recent_added_back(7, 9);
        assert_eq!(songs(&p), [(1, Some(9)), (1, Some(8))]);

        p.slides_moved(8, |ix| Some(ix + 2));
        p.slides_moved(9, |_| None);
        assert_eq!([p.recent[0].slide, p.recent[1].slide], [1, 3]);
    }

    #[test]
    fn a_corrected_slide_keeps_its_place() {
        let old = ["V1: a", "V1: b", "C: c", "V2: d"];
        assert_eq!(after(&old, &["V1: a", "V1: B", "C: c", "V2: d"], 1), Some(1));
        assert_eq!(after(&old, &old, 3), Some(3));
        // Corrected, and a verse put before it and one after it.
        assert_eq!(after(&old, &["V0: z", "V1: a", "V1: b", "C: C", "V2: d", "V3: e"], 2), Some(3));
        assert_eq!(after(&old, &["V0: z", "V1: a", "V1: B", "C: C", "V2: d", "V3: e"], 1), Some(2));
        // Corrected under another name.
        assert_eq!(after(&old, &["V1: a", "V1: b", "B: C", "V2: d"], 2), Some(2));
    }

    #[test]
    fn a_split_verse_moves_what_follows_it() {
        let old = ["V1: ab", "C: c", "V2: d"];
        let new = ["V1: a", "V1: b", "C: c", "V2: d"];
        assert_eq!([0, 1, 2].map(|ix| after(&old, &new, ix)), [Some(0), Some(2), Some(3)]);
        // And joined again: both halves are the one slide.
        assert_eq!([0, 1, 2, 3].map(|ix| after(&new, &old, ix)), [Some(0), Some(0), Some(1), Some(2)]);
        // A line put in before the words on screen.
        assert_eq!(after(&["V1: a", "V1: b", "C: c"], &["V1: a", "V1: x", "V1: b", "C: C"], 1), Some(2));
    }

    #[test]
    fn a_repeated_chorus_gaining_a_slide_stays_the_same_chorus() {
        let old = ["C: c", "C: c", "C: c", "V1: v"];
        let new = ["C: c", "C: d", "C: c", "C: d", "C: c", "C: d", "V1: v"];
        assert_eq!([0, 1, 2, 3].map(|ix| after(&old, &new, ix)), [Some(0), Some(2), Some(4), Some(6)]);
        let first = ["C: b", "C: c", "C: b", "C: c", "C: b", "C: c", "V1: v"];
        assert_eq!([0, 1, 2, 3].map(|ix| after(&old, &first, ix)), [Some(1), Some(3), Some(5), Some(6)]);
    }

    #[test]
    fn a_removed_section_gives_way_to_the_next() {
        let old = ["V1: a", "C: c", "V2: d", "C: c"];
        assert_eq!([0, 1, 2, 3].map(|ix| after(&old, &["V1: a", "C: c", "C: c"], ix)), [Some(0), Some(1), Some(2), Some(2)]);
        // The last one: the new last one. Nothing left: no place.
        assert_eq!(after(&["V1: a", "V2: b"], &["V1: a"], 1), Some(0));
        assert_eq!(after(&old, &[], 1), None);
        // Put in another order.
        assert_eq!(after(&old, &["V1: a", "V2: d", "C: c", "C: c"], 1), Some(2));
    }

    #[test]
    fn unnamed_slides_keep_their_place() {
        let old = ["a", "b", "c", "d"];
        assert_eq!([1, 2, 3].map(|ix| after(&old, &["a", "x", "b", "c", "d"], ix)), [Some(2), Some(3), Some(4)]);
        // Two made one, corrected.
        assert_eq!([1, 2, 3].map(|ix| after(&old, &["a", "B C", "d"], ix)), [Some(1), Some(1), Some(2)]);
        assert_eq!(after(&old, &["a", "B", "C", "d"], 2), Some(2));
        // Put in another order, each goes with its words.
        assert_eq!([0, 1, 2, 3].map(|ix| after(&old, &["c", "a", "b", "e"], ix)), [Some(1), Some(2), Some(0), Some(3)]);
        // A chorus written out twice: the second one corrected is still the second.
        assert_eq!(after(&["V1: a", "C: b", "V2: c", "C: b"], &["V1: a", "C: b", "V2: c", "C: B"], 3), Some(3));
    }
}
