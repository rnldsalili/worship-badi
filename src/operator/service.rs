//! Service orders: the Service tab, running through a service, custom slides and countdowns.
use super::*;
use crate::bible::Reference;
use crate::db::ServiceItem;
use gpui_kit::component::Disableable;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, NumberInput, Textarea, TextareaState};
use gpui_kit::component::time_field::{HourCycle, TimeField, TimeFieldState};
use objc2::rc::Retained;
use objc2_foundation::{NSDate, NSDateFormatter, NSDateFormatterStyle, NSTimeZone};
use std::time::Duration;

/// A countdown is at most this long, in minutes.
const MAX_MINUTES: u32 = 999;

/// A service item and what the Service list shows for it.
#[derive(Clone)]
pub(super) struct Entry {
    pub id: i64,
    pub item: Item,
    pub label: SharedString,
    pub detail: SharedString,
    /// False when its song or translation is gone.
    pub available: bool,
}

/// Editor for a custom slide or a countdown.
pub(super) struct ItemEditor {
    /// Service item being edited; 0 = a new one.
    id: i64,
    original: Item,
    /// Custom slide title, or countdown label.
    title: Entity<InputState>,
    text: Entity<TextareaState>,
    minutes: Entity<InputState>,
    /// A countdown until a time of day (`time`), rather than for `minutes`.
    until: bool,
    time: Entity<TimeFieldState>,
    /// None = the default song theme.
    theme_id: Option<i64>,
}

impl ItemEditor {
    fn value(&self, cx: &App) -> Item {
        let title = self.title.read(cx).value().to_string();
        match self.original {
            Item::Countdown { .. } => {
                let time = self.time.read(cx).time();
                Item::Countdown {
                    label: title,
                    // Not valid: 0, which `error` refuses in minutes mode.
                    minutes: parse_minutes(&self.minutes.read(cx).value()).unwrap_or(0),
                    until: self.until.then(|| time.hour() as u32 * 60 + time.minute() as u32),
                    theme_id: self.theme_id,
                }
            }
            _ => Item::Custom { title, text: self.text.read(cx).value().to_string(), theme_id: self.theme_id },
        }
    }

    /// Why it can't be saved: a countdown's minutes that aren't a whole number in range.
    fn error(&self, cx: &App) -> Option<&'static str> {
        let minutes = matches!(self.original, Item::Countdown { .. }) && !self.until;
        (minutes && parse_minutes(&self.minutes.read(cx).value()).is_none()).then_some("Whole minutes, 1 to 999")
    }

    pub(super) fn dirty(&self, cx: &App) -> bool {
        self.value(cx) != self.original
    }

    pub(super) fn title(&self, cx: &App) -> String {
        self.title.read(cx).value().to_string()
    }
}

impl Operator {
    // ---- services ----------------------------------------------------------------------

    /// Reloads the list of services and opens `open`, else the newest.
    pub(super) fn reload_services(&mut self, open: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        self.services = self.report(self.db.services(), window, cx).unwrap_or_default();
        let id = open.filter(|id| self.services.iter().any(|s| s.0 == *id)).or(self.services.first().map(|s| s.0));
        if id != self.service_id {
            self.service_sel = None;
            self.loaded_item = None;
        }
        self.service_id = id;
        if let Some(id) = id {
            let saved = self.db.set_setting("service", &id.to_string());
            self.report(saved, window, cx);
        }
        let name = self.service_label();
        self.service_name.update(cx, |s, cx| s.set_value(name, window, cx));
        self.refresh_service(window, cx);
    }

    /// The open service's name.
    fn service_label(&self) -> String {
        self.services.iter().find(|s| Some(s.0) == self.service_id).map_or(String::new(), |s| s.1.clone())
    }

    /// Re-reads the open service's items and what each shows (song titles, availability).
    pub(super) fn refresh_service(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = match self.service_id {
            Some(id) => self.db.service_items(id),
            None => Ok(vec![]),
        };
        let Some(items) = self.report(items, window, cx) else { return };
        self.service = items.into_iter().map(|it| self.entry(it)).collect();
        cx.notify();
    }

    fn entry(&self, ServiceItem { id, item }: ServiceItem) -> Entry {
        let named = |s: &str, fallback: &str| if s.trim().is_empty() { fallback.to_string() } else { s.to_string() };
        let (label, detail, available) = match &item {
            Item::Song { song_id, title } => {
                match self.db.song(*song_id).inspect_err(|e| log::error!("{e:#}")).ok().flatten() {
                    Some(song) => (song.title, named(&song.author, "Song"), true),
                    None => (title.clone(), "Song deleted".into(), false),
                }
            }
            Item::Passage { bible_id, label, .. } => match self.bibles.iter().find(|b| b.0 == *bible_id) {
                Some((_, name)) => (label.clone(), name.clone(), true),
                None => (label.clone(), "Translation removed".into(), false),
            },
            Item::Custom { title, .. } => (named(title, "Custom slide"), "Custom slide".into(), true),
            Item::Countdown { label, minutes, until, .. } => {
                let detail = match until {
                    Some(until) => format!("Countdown · until {}", time_label(*until)),
                    None => format!("Countdown · {minutes} min"),
                };
                (named(label, "Countdown"), detail, true)
            }
            Item::Unknown => ("Unknown item".into(), "Saved by a newer version".into(), false),
        };
        Entry { id, item, label: label.into(), detail: detail.into(), available }
    }

    fn service_items(&self) -> Vec<ServiceItem> {
        self.service.iter().map(|e| ServiceItem { id: e.id, item: e.item.clone() }).collect()
    }

    fn sel_ix(&self) -> Option<usize> {
        self.service_sel.and_then(|id| self.service.iter().position(|e| e.id == id))
    }

    /// Makes `items` the open service's list and reloads it. Returns the items' ids.
    fn save_service(&mut self, items: Vec<ServiceItem>, window: &mut Window, cx: &mut Context<Self>) -> Option<Vec<i64>> {
        let id = self.service_id?;
        let ids = self.report(self.db.save_service_items(id, &items), window, cx);
        self.refresh_service(window, cx);
        ids
    }

    fn new_service(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<i64> {
        let id = self.report(self.db.create_service("New service"), window, cx)?;
        self.reload_services(Some(id), window, cx);
        Some(id)
    }

    /// New service from the menu: name it straight away.
    fn start_new_service(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.new_service(window, cx).is_some() {
            self.service_name.update(cx, |s, cx| {
                s.focus(window, cx);
                s.select_all(window, cx);
            });
        }
    }

    pub(super) fn on_service_name(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.service_id else { return };
        let name = input.read(cx).value().trim().to_string();
        match event {
            // An empty name isn't saved, and comes back when the field loses focus.
            InputEvent::Change if !name.is_empty() => {
                if self.report(self.db.rename_service(id, &name), window, cx).is_some()
                    && let Some(s) = self.services.iter_mut().find(|s| s.0 == id)
                {
                    s.1 = name;
                }
                cx.notify();
            }
            InputEvent::Blur if name.is_empty() => {
                let name = self.service_label();
                input.update(cx, |s, cx| s.set_value(name, window, cx));
            }
            InputEvent::PressEnter { .. } => window.focus(&self.focus, cx),
            _ => {}
        }
    }

    fn confirm_delete_service(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.service_id else { return };
        let name = self.service_label();
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .confirm()
                .title(format!("Delete \"{name}\"?"))
                .description("The service order is removed. Its songs and passages stay in the library.")
                .ok_text("Delete")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    _ = this.update(cx, |this, cx| {
                        if this.report(this.db.delete_service(id), window, cx).is_some() {
                            this.reload_services(None, window, cx);
                        }
                    });
                    true
                })
        });
    }

    // ---- items -------------------------------------------------------------------------

    /// Adds `item` after the selected one (or at the end), making a service first if there is
    /// none, and selects it. Returns its id.
    fn add_item(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) -> Option<i64> {
        if self.service_id.is_none() {
            self.new_service(window, cx)?;
        }
        let at = self.sel_ix().map_or(self.service.len(), |ix| ix + 1);
        let mut items = self.service_items();
        items.insert(at, ServiceItem { id: 0, item });
        let id = *self.save_service(items, window, cx)?.get(at)?;
        self.service_sel = Some(id);
        self.service_scroll.scroll_to_item(at);
        Some(id)
    }

    /// "Add to service" in the slide header: the loaded song or passage, which then counts as
    /// loaded from the service.
    pub(super) fn add_loaded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let item = match (&self.song, &self.chapter) {
            (Some(song), _) => Item::Song { song_id: song.id, title: song.title.clone() },
            (None, Some(ch)) => passage_item(ch, &self.item_title),
            _ => return,
        };
        if let Some(id) = self.add_item(item, window, cx) {
            self.loaded_item = Some(id);
            let added = format!("Added to \"{}\"", self.service_label());
            window.push_notification(Notification::success(added), cx);
        }
    }

    /// ⌥↑ / ⌥↓ and the arrow buttons: moves the selected item.
    pub(super) fn move_item(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.sel_ix() else { return };
        let to = ix as isize + delta;
        if to < 0 || to as usize >= self.service.len() {
            return;
        }
        let mut items = self.service_items();
        items.swap(ix, to as usize);
        if self.save_service(items, window, cx).is_some() {
            self.service_scroll.scroll_to_item(to as usize);
        }
    }

    /// Takes the selected item out of the service. Its slides stay loaded if they are.
    fn remove_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.sel_ix() else { return };
        let mut items = self.service_items();
        let removed = items.remove(ix).id;
        if self.save_service(items, window, cx).is_some() {
            if self.loaded_item == Some(removed) {
                self.loaded_item = None;
            }
            self.service_sel = self.service.get(ix).or(self.service.last()).map(|e| e.id);
        }
    }

    /// Loads service item `ix` into the slide pane with its first slide cued. Never changes the
    /// output.
    pub(super) fn load_entry(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.service.get(ix).cloned() else { return };
        self.unless_unsaved(window, cx, move |this, window, cx| {
            this.editor = None;
            this.load_item(&entry, window, cx);
            this.loaded_item = Some(entry.id);
            this.service_sel = Some(entry.id);
            this.service_scroll.scroll_to_item(ix);
            cx.notify();
        });
    }

    fn load_item(&mut self, entry: &Entry, window: &mut Window, cx: &mut Context<Self>) {
        let loaded = match &entry.item {
            Item::Song { song_id, .. } => match self.report(self.db.song(*song_id), window, cx).flatten() {
                Some(song) => {
                    self.load_song(song, cx);
                    true
                }
                None => false,
            },
            &Item::Passage { bible_id, book, chapter, verse_start, verse_end, .. } if entry.available => {
                // Book names come from the translation picked in the Bible tab.
                if self.bibles.get(self.bible_ix).map(|b| b.0) != Some(bible_id) {
                    self.reload_bibles(Some(bible_id), window, cx);
                }
                self.load_chapter(bible_id, &Reference { book, chapter, verse_start, verse_end }, window, cx);
                self.chapter.as_ref().is_some_and(|c| (c.bible, c.book, c.chapter) == (bible_id, book, chapter))
            }
            Item::Custom { .. } | Item::Countdown { .. } => {
                self.song = None;
                self.chapter = None;
                self.custom = Some(entry.item.clone());
                self.build_slides(cx);
                self.reset_position();
                true
            }
            Item::Passage { .. } | Item::Unknown => false,
        };
        if !loaded {
            self.song = None;
            self.chapter = None;
            self.custom = None;
            self.slides.clear();
            self.reset_position();
            self.item_title = entry.label.clone();
            self.item_subtitle = format!("Unavailable: {}", entry.detail.to_lowercase()).into();
        }
        // A passage is cued at its first verse by load_chapter.
        if self.chapter.is_none() {
            self.cue = (!self.slides.is_empty()).then_some(0);
        }
        self.scroll_target = self.cue;
    }

    /// `]` / `[`: loads the item after or before the selected one (the first if none is).
    /// False when there is none.
    pub(super) fn step_item(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(ix) = self.item_at(delta) else { return false };
        self.load_entry(ix, window, cx);
        true
    }

    /// Index of the service item `delta` after the selected one (the first if none is).
    pub(super) fn item_at(&self, delta: isize) -> Option<usize> {
        let ix = self.sel_ix().map_or(0, |ix| ix as isize + delta);
        usize::try_from(ix).ok().filter(|&ix| ix < self.service.len())
    }

    /// The first slide `load_item` would cue for `entry`, and its section label, without
    /// loading it. None when there is nothing to show; a failed read is reported on loading.
    pub(super) fn first_slide(&self, entry: &Entry, cx: &App) -> Option<(Live, SharedString)> {
        let prefs = self.prefs.read(cx);
        let (slides, ix, group, footer, theme) = match &entry.item {
            Item::Song { song_id, .. } => {
                let song = self.db.song(*song_id).ok().flatten()?;
                let slides = songs::song_slides(&song, prefs.max_lines);
                let group = slides.iter().map(|s| s.text.clone()).collect();
                let footer = songs::copyright_line(&song, &prefs.ccli_licence).into();
                (slides, 0, group, footer, theme::pick(&prefs.themes, &[song.theme_id, prefs.song_theme]))
            }
            &Item::Passage { bible_id, book, chapter, verse_start, verse_end, .. } if entry.available => {
                let verses = self.db.verses(bible_id, book, chapter).ok()?;
                // Book names as loading it would show them: from its own translation.
                let books = self.db.books(bible_id).ok()?;
                let name = books.iter().find(|b| b.number == book).map_or("", |b| &b.name);
                let merged = scripture::merged_range(&verses, verse_start, verse_end);
                let place = format!("{name} {chapter}");
                let slides = scripture::chapter_slides(&verses, merged.clone(), &place, self.bible_name(bible_id));
                let ix = merged.and_then(|m| scripture::slide_with_verse(&slides, m.start)).unwrap_or(0);
                (slides, ix, Arc::default(), "".into(), theme::pick(&prefs.themes, &[prefs.bible_theme]))
            }
            Item::Custom { .. } | Item::Countdown { .. } => {
                let theme = theme::pick(&prefs.themes, &[item_theme(&entry.item), prefs.song_theme]);
                (item_slides(&entry.item), 0, Arc::default(), "".into(), theme)
            }
            Item::Passage { .. } | Item::Unknown => return None,
        };
        let slide = slides.get(ix)?;
        let footer = if ix == 0 { footer } else { "".into() };
        // A countdown shown earlier resumes when loaded.
        let text = self.countdowns.get(&entry.id).map_or(slide.text.clone(), |&end| clock(end).into());
        let caption = slide.caption.clone();
        let live = Live { text, caption, footer, group, theme, ..Live::default() };
        Some((live, slide.label.clone()))
    }

    /// Whether the loaded service item has nothing left for Next to show. A passage ends with
    /// its verses, not its chapter; an unavailable item has nothing at all.
    pub(super) fn at_item_end(&self) -> bool {
        if self.loaded_item.is_none() || self.cue.is_some() {
            return false;
        }
        let passage_end = self.chapter.as_ref().and_then(|ch| {
            let last = ch.merged.as_ref()?.end.checked_sub(1)?;
            self.slides.iter().rposition(|s| s.verses.as_ref().is_some_and(|r| r.contains(&last)))
        });
        let last = passage_end.unwrap_or(self.slides.len().saturating_sub(1));
        self.slides.is_empty() || (!self.cleared && self.live_ix.is_some_and(|ix| ix >= last))
    }

    /// The loaded custom slide's or countdown's slides and theme.
    pub(super) fn build_custom(&mut self, item: &Item, prefs: &Prefs) {
        let (title, kind) = match item {
            Item::Custom { title, .. } => (title, "Custom slide"),
            Item::Countdown { label, .. } => (label, "Countdown"),
            _ => return,
        };
        self.slides = item_slides(item);
        self.group = Arc::default();
        self.footer = "".into();
        self.item_title = if title.trim().is_empty() { kind.into() } else { title.clone().into() };
        self.item_subtitle = kind.into();
        self.theme = theme::pick(&prefs.themes, &[item_theme(item), prefs.song_theme]);
    }

    /// Theme menu for a custom slide or countdown: saved with its service item, if it still has one.
    pub(super) fn choose_item_theme(&mut self, id: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut item) = self.custom.clone() else { return };
        if let Item::Custom { theme_id, .. } | Item::Countdown { theme_id, .. } = &mut item {
            *theme_id = id;
        }
        let mut items = self.service_items();
        if let Some(it) = items.iter_mut().find(|it| Some(it.id) == self.loaded_item) {
            it.item = item.clone();
            self.save_service(items, window, cx);
        }
        self.custom = Some(item);
        self.restyle(cx);
    }

    // ---- countdown ---------------------------------------------------------------------

    /// Starts the loaded countdown the first time it is shown. Showing it again (after Esc) or
    /// loading it again keeps its time; Restart and saving a new length start it over.
    pub(super) fn start_countdown(&mut self) {
        self.countdown_end = self.countdown().or_else(|| ends_at(self.custom.as_ref()?));
        if let (Some(id), Some(end)) = (self.loaded_item, self.countdown_end) {
            self.countdowns.insert(id, end);
        }
    }

    /// When the loaded countdown reaches 0:00, once it has been shown: since it was loaded, or
    /// an earlier time it was.
    pub(super) fn countdown(&self) -> Option<Instant> {
        self.countdown_end.or_else(|| self.countdowns.get(&self.loaded_item?).copied())
    }

    /// Restart in the slide header: the loaded countdown starts over, at once if the output shows
    /// it (also when it was loaded again since). `show` replaces the ticker, so only one runs.
    pub(super) fn restart_countdown(&mut self, cx: &mut Context<Self>) {
        let end = self.countdown();
        self.countdown_end = None;
        if let Some(id) = self.loaded_item {
            self.countdowns.remove(&id);
        }
        if end.is_some() && self.live.read(cx).countdown == end {
            self.show(self.live_ix.unwrap_or(0), cx);
        } else {
            cx.notify();
        }
    }

    /// Rewrites the countdown's digits on the output each second until 0:00, or until something
    /// else replaces it. Runs whatever the operator loads meanwhile.
    pub(super) fn tick_countdown(&mut self, end: Instant, cx: &mut Context<Self>) {
        self.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                // Wake just after the shown second changes.
                let left = end.saturating_duration_since(Instant::now());
                let wait = Duration::from_nanos(u64::from(left.subsec_nanos())) + Duration::from_millis(5);
                cx.background_executor().timer(wait).await;
                let ticking = this.update(cx, |this, cx| {
                    let on_air = this.live.update(cx, |live, cx| {
                        let on_air = live.countdown == Some(end);
                        if on_air {
                            live.text = clock(end).into();
                            cx.notify();
                        }
                        on_air
                    });
                    // The live preview and the loaded countdown's thumbnails tick too.
                    cx.notify();
                    on_air && Instant::now() < end
                });
                if !matches!(ticking, Ok(true)) {
                    break;
                }
            }
        }));
    }

    // ---- custom slide and countdown editor ---------------------------------------------

    /// Opens the editor on service item `id`, if it is a custom slide or countdown.
    pub(super) fn edit_entry(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = self.service.iter().find(|e| e.id == id) {
            self.edit_item(id, e.item.clone(), window, cx);
        }
    }

    /// Opens the editor on `item`, service item `id` (0 = a new item).
    fn edit_item(&mut self, id: i64, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        self.unless_unsaved(window, cx, move |this, window, cx| {
            let (title, text, minutes, until, theme_id, title_hint) = match &item {
                Item::Custom { title, text, theme_id } => {
                    (title.clone(), text.clone(), 5, None, *theme_id, "e.g. Welcome")
                }
                Item::Countdown { label, minutes, until, theme_id } => {
                    (label.clone(), String::new(), *minutes, *until, *theme_id, "e.g. Service starts in")
                }
                _ => return,
            };
            // Until mode starts at the next whole hour.
            let time = until.unwrap_or((local_secs_of_day(&NSDate::now()) as u32 / 3600 + 1) % 24 * 60);
            let input = |value: String, placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>| {
                cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(value))
            };
            let editor = ItemEditor {
                id,
                title: input(title, title_hint, window, cx),
                text: cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .placeholder("Welcome!\n\nCoffee and tea in the hall after the service")
                        .default_value(text)
                }),
                minutes: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("5")
                        .default_value(minutes.to_string())
                        // Digits only; the up/down buttons stay within 1 to 999.
                        .validate(|s, _| s.len() <= 3 && s.chars().all(|c| c.is_ascii_digit()))
                        .min(1.)
                        .max(f64::from(MAX_MINUTES))
                }),
                until: until.is_some(),
                time: cx.new(|cx| {
                    let cycle = if twelve_hour() { HourCycle::H12 } else { HourCycle::H23 };
                    let mut state = TimeFieldState::new(window, cx).hour_cycle(cycle);
                    let at = state.time().with().hour((time / 60) as i8).minute((time % 60) as i8).build();
                    if let Ok(at) = at {
                        state.set_time(at, window, cx);
                    }
                    state
                }),
                theme_id,
                original: item.clone(),
            };
            // Keep the preview beside the editor in step with typing.
            cx.observe(&editor.title, |_, _, cx| cx.notify()).detach();
            cx.observe(&editor.text, |_, _, cx| cx.notify()).detach();
            cx.observe(&editor.minutes, |_, _, cx| cx.notify()).detach();
            cx.observe(&editor.time, |_, _, cx| cx.notify()).detach();
            editor.title.update(cx, |s, cx| s.focus(window, cx));
            this.editor = None;
            this.item_editor = Some(editor);
            cx.notify();
        });
    }

    /// Saves the editor's item without taking over the next press: the loaded item is rebuilt in
    /// place, another one is only selected while a slide is on screen, else it is loaded. The
    /// output keeps what it shows until the next slide.
    pub(super) fn save_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = &self.item_editor else { return };
        if ed.error(cx).is_some() {
            return;
        }
        let (id, item, original) = (ed.id, ed.value(cx), ed.original.clone());
        // A new item, or one removed from the open service while it was being edited, is added.
        let saved = if !self.service.iter().any(|e| e.id == id) {
            self.add_item(item.clone(), window, cx)
        } else {
            let mut items = self.service_items();
            items.iter_mut().filter(|it| it.id == id).for_each(|it| it.item = item.clone());
            self.save_service(items, window, cx).map(|_| id)
        };
        let Some(id) = saved else { return };
        self.item_editor = None;
        let length = |item: &Item| match item {
            Item::Countdown { minutes, until, .. } => Some((*minutes, *until)),
            _ => None,
        };
        // A new length starts over the next time it is shown.
        if length(&item) != length(&original) {
            self.countdowns.remove(&id);
            if self.loaded_item == Some(id) {
                self.countdown_end = None;
            }
        }
        let ix = self.service.iter().position(|e| e.id == id);
        if self.loaded_item == Some(id) {
            // Like a theme change: the live slide and the cue stay where they were.
            self.custom = Some(item);
            self.build_slides(cx);
        } else if self.live_ix.is_some() {
            self.service_sel = Some(id);
            if let Some(ix) = ix {
                self.service_scroll.scroll_to_item(ix);
            }
        } else if let Some(ix) = ix {
            self.load_entry(ix, window, cx);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    // ---- rendering ---------------------------------------------------------------------

    pub(super) fn render_service(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        if self.service_id.is_none() {
            return v_flex().flex_1().child(
                empty_state(IconName::ListOrdered, "No services yet", "Plan the songs, readings and notices ahead.", cx)
                    .child(
                        Button::new("first-service")
                            .small()
                            .icon(IconName::Plus)
                            .label("New service")
                            .on_click(cx.listener(|this, _, window, cx| this.start_new_service(window, cx))),
                    ),
            );
        }

        let entity = cx.entity().downgrade();
        let (services, current, name) = (self.services.clone(), self.service_id, self.service_label());
        let switch = Button::new("services")
            .small()
            .ghost()
            .icon(IconName::ChevronDown)
            .accessibility_label("Services")
            .tooltip("Open, add or delete a service")
            .dropdown_menu(move |menu, _, _| {
                let menu = services.iter().fold(menu, |menu, (id, name)| {
                    let (entity, id) = (entity.clone(), *id);
                    menu.item(PopupMenuItem::new(name.clone()).checked(Some(id) == current).on_click(
                        move |_, window, cx| {
                            _ = entity.update(cx, |this, cx| this.reload_services(Some(id), window, cx));
                        },
                    ))
                });
                let (new, delete) = (entity.clone(), entity.clone());
                menu.separator()
                    .item(PopupMenuItem::new("New service").on_click(move |_, window, cx| {
                        _ = new.update(cx, |this, cx| this.start_new_service(window, cx));
                    }))
                    .item(PopupMenuItem::new(format!("Delete \"{name}\"…")).on_click(move |_, window, cx| {
                        _ = delete.update(cx, |this, cx| this.confirm_delete_service(window, cx));
                    }))
            });
        let entity = cx.entity().downgrade();
        let add = Button::new("add-item")
            .small()
            .ghost()
            .icon(IconName::Plus)
            .accessibility_label("Add a custom slide or countdown")
            .tooltip("Add a custom slide or countdown")
            .dropdown_menu(move |menu, _, _| {
                let item = |menu: PopupMenu, label: &'static str, item: Item| {
                    let entity = entity.clone();
                    menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        _ = entity.update(cx, |this, cx| this.edit_item(0, item.clone(), window, cx));
                    }))
                };
                let custom = Item::Custom { title: String::new(), text: String::new(), theme_id: None };
                let countdown =
                    Item::Countdown { label: "Service starts in".into(), minutes: 5, until: None, theme_id: None };
                item(item(menu, "Custom slide", custom), "Countdown", countdown)
            });

        let theme = cx.theme();
        let selected = self.sel_ix();
        let count = self.service.len();
        let tool = |id: &'static str, icon: IconName, label: &'static str, tooltip: &'static str, enabled: bool| {
            Button::new(id).xsmall().ghost().icon(icon).accessibility_label(label).tooltip(tooltip).disabled(!enabled)
        };
        let editable =
            selected.is_some_and(|ix| matches!(self.service[ix].item, Item::Custom { .. } | Item::Countdown { .. }));
        let sel_id = self.service_sel;

        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .px_2()
                    .gap_1()
                    .child(div().flex_1().child(Input::new(&self.service_name).small()))
                    .child(switch)
                    .child(add),
            )
            .child(
                v_flex()
                    .id("service-list")
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    .py_1()
                    .overflow_y_scroll()
                    .track_scroll(&self.service_scroll)
                    .children(self.service.iter().enumerate().map(|(ix, e)| {
                        let (is_sel, is_live, is_loaded) =
                            (Some(ix) == selected, Some(e.id) == self.live_item, Some(e.id) == self.loaded_item);
                        let icon = match e.item {
                            Item::Song { .. } => IconName::Music,
                            Item::Passage { .. } => IconName::BookOpen,
                            Item::Custom { .. } => IconName::StickyNote,
                            Item::Countdown { .. } => IconName::Timer,
                            Item::Unknown => IconName::CircleAlert,
                        };
                        h_flex()
                            .id(("service-item", e.id as u64))
                            .role(Role::Button)
                            .aria_label(format!("{}, {}", e.label, e.detail))
                            .aria_selected(is_sel)
                            .items_start()
                            .gap_2()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .when(is_sel, |d| d.bg(theme.list_active))
                            .when(!is_sel, |d| d.hover(|d| d.bg(theme.list_hover)))
                            .child(Icon::new(icon).small().mt_0p5().text_color(theme.muted_foreground))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_sm()
                                            .truncate()
                                            .when(!e.available, |d| d.text_color(theme.muted_foreground))
                                            .child(e.label.clone()),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_1()
                                            .min_w_0()
                                            .when(is_live, |d| d.child(tag("LIVE", rgb(LIVE_RED).into(), white())))
                                            .when(is_loaded, |d| {
                                                d.child(tag("LOADED", theme.primary, theme.primary_foreground))
                                            })
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .truncate()
                                                    .text_color(match e.available {
                                                        true => theme.muted_foreground,
                                                        false => theme.warning,
                                                    })
                                                    .child(e.detail.clone()),
                                            ),
                                    ),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                window.focus(&this.focus, cx);
                                this.load_entry(ix, window, cx);
                            }))
                    }))
                    .when(self.service.is_empty(), |d| {
                        d.child(
                            div()
                                .p_2()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(
                                    "Load a song or passage and press Add to service in the slide header, \
                                     or add a custom slide or countdown with +.",
                                ),
                        )
                    }),
            )
            .child(
                h_flex()
                    .gap_0p5()
                    .px_3()
                    .py_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .border_t_1()
                    .border_color(theme.border)
                    .child(div().flex_1().child(match count {
                        1 => "1 item".to_string(),
                        n => format!("{n} items"),
                    }))
                    .child(
                        tool("item-up", IconName::ArrowUp, "Move up", "Move up (⌥↑)", selected.is_some_and(|ix| ix > 0))
                            .on_click(cx.listener(|this, _, window, cx| this.move_item(-1, window, cx))),
                    )
                    .child(
                        tool("item-down", IconName::ArrowDown, "Move down", "Move down (⌥↓)", {
                            selected.is_some_and(|ix| ix + 1 < count)
                        })
                        .on_click(cx.listener(|this, _, window, cx| this.move_item(1, window, cx))),
                    )
                    .child(
                        tool("item-edit", IconName::Pencil, "Edit", "Edit this slide", editable).on_click(cx.listener(
                            move |this, _, window, cx| {
                                if let Some(id) = sel_id {
                                    this.edit_entry(id, window, cx);
                                }
                            },
                        )),
                    )
                    .child(
                        tool("item-remove", IconName::X, "Remove from service", "Remove from service", selected.is_some())
                            .on_click(cx.listener(|this, _, window, cx| this.remove_item(window, cx))),
                    ),
            )
    }

    pub(super) fn render_item_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(ed) = &self.item_editor else { return div() };
        let item = ed.value(cx);
        let countdown = matches!(item, Item::Countdown { .. });
        let error = ed.error(cx);
        let prefs = self.prefs.read(cx).clone();
        // Invalid minutes have no time to preview.
        let slides = if error.is_some() { vec![] } else { item_slides(&item) };

        // Preview cards look like the output.
        let card = size(px(220.), px(220. / self.output_aspect(cx)));
        let slide_theme = theme::pick(&prefs.themes, &[item_theme(&item), prefs.song_theme]);
        let renders: Vec<Div> = slides
            .iter()
            .map(|s| {
                let theme = slide_theme.clone();
                let live = Live { text: s.text.clone(), caption: s.caption.clone(), theme, ..Live::default() };
                render_slide(&live, card, window, cx)
            })
            .collect();

        let own = own_theme(item_theme(&item), &prefs.themes);
        let default_label = format!("Default ({})", theme::pick(&prefs.themes, &[prefs.song_theme]).name);
        let theme_label = if own.is_some() { slide_theme.name.clone() } else { default_label.clone() };
        let choices: Vec<(Option<i64>, SharedString)> = std::iter::once((None, default_label.into()))
            .chain(prefs.themes.iter().map(|t| (Some(t.id), t.name.clone().into())))
            .collect();
        let entity = cx.entity().downgrade();
        let theme_select = Button::new("item-theme")
            .outline()
            .w_full()
            .dropdown_caret(true)
            .label(theme_label)
            .dropdown_menu(move |menu, _, _| {
                choices.iter().fold(menu, |menu, (id, name)| {
                    let (entity, id) = (entity.clone(), *id);
                    menu.item(PopupMenuItem::new(name.clone()).checked(own == id).on_click(move |_, _, cx| {
                        _ = entity.update(cx, |this, cx| {
                            if let Some(ed) = &mut this.item_editor {
                                ed.theme_id = id;
                            }
                            cx.notify();
                        });
                    }))
                })
            });

        let theme = cx.theme();
        let labeled = |label: &'static str, hint: &'static str, input: AnyElement| {
            let hint = div().flex_1().min_w_0().text_xs().text_color(theme.muted_foreground).truncate().child(hint);
            v_flex()
                .gap_1()
                .min_w_0()
                .child(h_flex().gap_2().child(div().text_xs().font_medium().child(label)).child(hint))
                .child(input)
        };
        let heading = match (ed.id == 0, countdown) {
            (true, false) => "New custom slide",
            (false, false) => "Edit custom slide",
            (true, true) => "New countdown",
            (false, true) => "Edit countdown",
        };
        let header = h_flex()
            .gap_2()
            .px_3()
            .h_12()
            .flex_none()
            .border_b_1()
            .border_color(theme.border)
            .child(div().font_semibold().child(heading))
            .child(div().flex_1())
            .child(
                Button::new("cancel")
                    .small()
                    .label("Cancel")
                    .on_click(cx.listener(|this, _, window, cx| this.cancel_edit(window, cx))),
            )
            .child(
                Button::new("save")
                    .small()
                    .primary()
                    .icon(IconName::Save)
                    .label("Save")
                    .tooltip("Save (⌘S)")
                    .disabled(error.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.save_item(window, cx))),
            );

        let form = if countdown {
            let mode = ButtonGroup::new("countdown-mode")
                .outline()
                .child(Button::new("for").label("For").selected(!ed.until))
                .child(Button::new("until").label("Until").selected(ed.until))
                .on_click(cx.listener(|this, clicked: &Vec<usize>, _, cx| {
                    if let Some(ed) = &mut this.item_editor {
                        ed.until = clicked.contains(&1);
                    }
                    cx.notify();
                }));
            let length = if ed.until {
                // Typing in it must not move slides: the slide keys are off inside an `Input` context.
                let field = div().key_context("Input").child(TimeField::new(&ed.time));
                labeled("Time of day", "", field.into_any_element())
            } else {
                let field = NumberInput::new(&ed.minutes).accessibility_label("Minutes");
                labeled("Minutes", "", field.into_any_element())
            };
            let hint = match ed.until {
                true => "The clock starts when you show the slide. Once the time has passed it shows 0:00.",
                false => "The clock starts when you show the slide, and stops at 0:00.",
            };
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_3()
                .child(labeled("Caption", "", Input::new(&ed.title).into_any_element()))
                .child(
                    h_flex()
                        .items_start()
                        .gap_3()
                        .child(labeled("Count down", "", mode.into_any_element()))
                        .child(v_flex().w(px(140.)).gap_1().child(length).when_some(error, |d, error| {
                            d.child(div().text_xs().text_color(theme.danger).child(error))
                        }))
                        .child(div().w(px(200.)).child(labeled("Theme", "", theme_select.into_any_element()))),
                )
                .child(div().text_xs().text_color(theme.muted_foreground).child(hint))
        } else {
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_3()
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            labeled("Name", "Only shown in the service list", Input::new(&ed.title).into_any_element())
                                .flex_1(),
                        )
                        .child(div().w(px(200.)).child(labeled("Theme", "", theme_select.into_any_element()))),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .gap_1()
                        .child(
                            h_flex()
                                .items_start()
                                .gap_2()
                                .child(div().text_xs().font_medium().child("Text"))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(
                                            "Blank line starts a slide · leave empty to show just the \
                                             theme's image or video",
                                        ),
                                ),
                        )
                        .child(div().flex_1().min_h_0().child(Textarea::new(&ed.text).h_full())),
                )
        };

        let preview = v_flex()
            .id("item-preview")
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
                        0 => "PREVIEW".to_string(),
                        1 => "PREVIEW · 1 slide".to_string(),
                        n => format!("PREVIEW · {n} slides"),
                    }),
            )
            .children(renders.into_iter().map(|render| {
                div()
                    .w(card.width + px(2.))
                    .h(card.height + px(2.))
                    .flex_none()
                    .rounded_md()
                    .overflow_hidden()
                    .border_1()
                    .border_color(theme.border)
                    .child(render)
            }));

        div().size_full().child(
            v_flex()
                .size_full()
                .child(header)
                .child(h_flex().flex_1().min_h_0().items_start().gap_4().p_3().child(form.h_full()).child(preview.h_full())),
        )
    }
}

/// The theme a custom slide or countdown picked; None = the default song theme.
pub(super) fn item_theme(item: &Item) -> Option<i64> {
    match item {
        Item::Custom { theme_id, .. } | Item::Countdown { theme_id, .. } => *theme_id,
        _ => None,
    }
}

/// The loaded passage as a service item: its merged verses, else the whole chapter.
fn passage_item(ch: &scripture::Chapter, place: &str) -> Item {
    let verse = |ix: usize| ch.verses.get(ix).map(|v| v.verse);
    let range = ch.merged.as_ref().and_then(|m| Some((verse(m.start)?, verse(m.end.checked_sub(1)?)?)));
    let label = match range {
        None => place.to_string(),
        Some((first, last)) if first == last => format!("{place}:{first}"),
        Some((first, last)) => format!("{place}:{first}–{last}"),
    };
    Item::Passage {
        bible_id: ch.bible,
        book: ch.book,
        chapter: ch.chapter,
        verse_start: range.map(|r| r.0),
        verse_end: range.map(|r| r.1),
        label,
    }
}

/// A custom slide's or countdown's slides. A countdown shows the time it would have left if it
/// started now.
fn item_slides(item: &Item) -> Vec<SlideItem> {
    let (texts, caption) = match item {
        Item::Custom { text, .. } => (custom_slides(text), ""),
        Item::Countdown { label, .. } => (vec![ends_at(item).map(clock).unwrap_or_default()], label.trim()),
        _ => return vec![],
    };
    let caption: SharedString = caption.to_string().into();
    texts
        .into_iter()
        .map(|text| SlideItem { label: "".into(), text: text.into(), caption: caption.clone(), verses: None })
        .collect()
}

/// Custom slide text split at blank lines. Empty text is one slide with only the background.
fn custom_slides(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let slides: Vec<String> =
        lines.split(|l| l.trim().is_empty()).filter(|s| !s.is_empty()).map(|s| s.join("\n")).collect();
    if slides.is_empty() { vec![String::new()] } else { slides }
}

/// When `item`, a countdown, reaches 0:00 if it starts now: after its minutes, or at its time of
/// day (0:00 at once if that has passed today; it never rolls over to tomorrow).
pub(super) fn ends_at(item: &Item) -> Option<Instant> {
    let &Item::Countdown { minutes, until, .. } = item else { return None };
    let left = match until {
        Some(until) => left_until(until, local_secs_of_day(&NSDate::now())),
        None => Duration::from_secs(u64::from(minutes.min(MAX_MINUTES)) * 60),
    };
    Some(Instant::now() + left)
}

/// Time from `now_secs` (seconds into the day) until `until` minutes after midnight; zero once
/// it has passed.
fn left_until(until: u32, now_secs: f64) -> Duration {
    Duration::from_secs_f64((f64::from(until) * 60. - now_secs).max(0.))
}

/// Seconds since local midnight at `at`, in the user's time zone (std has none).
// shortcut: uses the offset at `at`, so a target across a DST change (2-3 AM) is an hour off; fine for services.
fn local_secs_of_day(at: &NSDate) -> f64 {
    let offset = NSTimeZone::localTimeZone().secondsFromGMTForDate(at) as f64;
    (at.timeIntervalSince1970() + offset).rem_euclid(86_400.)
}

/// Formats times in the user's locale, short style ("10:00 AM", "10:00"), like the stage clock.
fn time_formatter() -> Retained<NSDateFormatter> {
    let formatter = NSDateFormatter::new();
    formatter.setDateStyle(NSDateFormatterStyle::NoStyle);
    formatter.setTimeStyle(NSDateFormatterStyle::ShortStyle);
    formatter
}

/// `until` minutes after midnight today, as the user's locale writes a time.
fn time_label(until: u32) -> String {
    let at = NSDate::dateWithTimeIntervalSinceNow(f64::from(until) * 60. - local_secs_of_day(&NSDate::now()));
    time_formatter().stringFromDate(&at).to_string()
}

/// Whether the user's locale writes times on a 12-hour clock (its pattern has an AM/PM field).
fn twelve_hour() -> bool {
    time_formatter().dateFormat().to_string().contains('a')
}

/// A countdown length as typed: whole minutes, 1 to `MAX_MINUTES`.
fn parse_minutes(text: &str) -> Option<u32> {
    text.trim().parse().ok().filter(|m| (1..=MAX_MINUTES).contains(m))
}

/// Time left until `end`, as m:ss.
pub(super) fn clock(end: Instant) -> String {
    clock_text(end.saturating_duration_since(Instant::now()))
}

/// m:ss, rounded up so it reads 0:00 only when the time is up.
fn clock_text(left: Duration) -> String {
    let secs = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    format!("{}:{:02}", secs / 60, secs % 60)
}

#[cfg(test)]
mod tests {
    use super::{clock_text, custom_slides, left_until, parse_minutes};
    use std::time::Duration;

    #[test]
    fn minutes_are_whole_and_in_range() {
        assert_eq!(parse_minutes("5"), Some(5));
        assert_eq!(parse_minutes(" 007 "), Some(7));
        assert_eq!(parse_minutes("999"), Some(999));
        for bad in ["", "0", "000", "1000", "2.5", "-3", "five"] {
            assert_eq!(parse_minutes(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn until_counts_to_the_time_of_day_and_never_rolls_over() {
        let ten = 10 * 60;
        // 9:55:30 → 4:30 left.
        assert_eq!(left_until(ten, 9. * 3600. + 55. * 60. + 30.), Duration::from_secs(270));
        assert_eq!(clock_text(left_until(ten, 9. * 3600. + 55. * 60. + 30.)), "4:30");
        assert_eq!(left_until(ten, 10. * 3600.), Duration::ZERO);
        // Past it: 0:00, not tomorrow's 10:00.
        assert_eq!(left_until(ten, 10. * 3600. + 1.), Duration::ZERO);
        assert_eq!(left_until(ten, 23. * 3600.), Duration::ZERO);
        assert_eq!(clock_text(left_until(23 * 60 + 59, 0.)), "1439:00");
    }

    #[test]
    fn clock_rounds_up_to_the_second() {
        let at = |ms: u64| clock_text(Duration::from_millis(ms));
        assert_eq!(at(300_000), "5:00");
        assert_eq!(at(299_200), "5:00");
        assert_eq!(at(299_000), "4:59");
        assert_eq!(at(61_000), "1:01");
        assert_eq!(at(400), "0:01");
        assert_eq!(at(0), "0:00");
        assert_eq!(at(999 * 60_000), "999:00");
    }

    #[test]
    fn custom_text_splits_at_blank_lines() {
        let slides = custom_slides("Welcome!\nGlad you're here\n\n  \nNotices  \n\n");
        assert_eq!(slides, ["Welcome!\nGlad you're here", "Notices"]);
        // Brackets are text, not song sections.
        assert_eq!(custom_slides("[Youth]\r\nFriday 7pm"), ["[Youth]\nFriday 7pm"]);
        // No text: one slide that shows only the theme's background.
        assert_eq!(custom_slides(""), [""]);
        assert_eq!(custom_slides(" \n\n"), [""]);
    }
}
