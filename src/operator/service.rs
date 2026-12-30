use super::songs::{LIST_PAD, PREVIEW_W, ROW_PAD, editor_body, editor_header, preview_column};
use super::*;
use crate::db::{DeletedService, ServiceItem};
use gpui_kit::component::input::{InputEvent, Position, TextareaState};
use gpui_kit::component::time_field::{HourCycle, TimeFieldState};
use gpui_kit::component::calendar::{Calendar, CalendarEvent, CalendarState, Date};
use crate::platform::{self, DateStyle};
use gpui_kit::component::tooltip::Tooltip;
use std::cell::Cell;
use std::cmp::Ordering;
use std::time::Duration;


const MAX_MINUTES: u32 = 999;

pub(super) enum Removed {
    Item(RemovedItem),
    /// With the service that opened in its place.
    Service(DeletedService, Option<i64>),
    /// The Listen tab's queue, and the entry selected in it.
    Heard(Vec<crate::listener::Entry>, Option<u64>),
    /// A file in Media that another took the place of, by its id.
    File(i64, crate::db::Media),
}

pub(super) struct RemovedItem {
    service: i64,
    ix: usize,
    item: ServiceItem,
    by: Option<i64>,
}

impl Removed {
    fn items(&mut self) -> &mut [ServiceItem] {
        match self {
            Removed::Item(removed) => std::slice::from_mut(&mut removed.item),
            Removed::Service(gone, _) => &mut gone.items,
            Removed::Heard(..) | Removed::File(..) => &mut [],
        }
    }
}

#[derive(Clone)]
pub(super) struct Undo(Rc<Cell<Option<Removed>>>);

impl Undo {
    fn item(&self, id: i64) -> Option<ServiceItem> {
        let mut removed = self.0.take();
        let item = removed.as_mut().and_then(|r| r.items().iter().find(|it| it.id == id).cloned());
        self.0.set(removed);
        item
    }

    pub(super) fn songs_merged(&self, merged: &HashMap<i64, i64>) {
        let mut removed = self.0.take();
        for it in removed.iter_mut().flat_map(Removed::items) {
            if let Item::Song { song_id, .. } = &mut it.item
                && let Some(&kept) = merged.get(song_id)
            {
                *song_id = kept;
            }
        }
        self.0.set(removed);
    }
}

/// A service row being dragged to a new place; `ix` is where it started.
#[derive(Clone)]
struct DraggedItem {
    id: i64,
    ix: usize,
    label: SharedString,
}

impl Render for DraggedItem {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .px_3()
            .py_1()
            .rounded(px(parts::RADIUS))
            .typed(Type::Body)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .shadow_md()
            .child(self.label.clone())
    }
}

/// Of an item's row, in points at the Normal text size.
const ROW_H: f32 = 48.;
/// In a small window, which would show too few of them.
const SMALL_ROW_H: f32 = 38.;

pub(super) struct ServiceRows {
    selected: Option<usize>,
    live: Tally,
    up_next: Option<usize>,
    resume: Option<usize>,
    numbers: Vec<Option<usize>>,
    count: usize,
    starts: Vec<String>,
    lengths: Vec<String>,
    themes: Vec<Arc<Theme>>,
    /// Rows whose title another row has too, about something else.
    alike: Vec<bool>,
    small: bool,
}

#[derive(Clone)]
pub(super) struct Entry {
    pub id: i64,
    pub item: Item,
    pub label: SharedString,
    pub detail: SharedString,
    /// False when its song or translation is gone.
    pub available: bool,
    /// The operator's note; never shown on the output.
    pub note: String,
    pub arrangements: Vec<String>,
    pub translated: bool,
    pub planned_minutes: Option<u32>,
    pub band_note: String,
    pub stage_layout: Option<String>,
}

pub(super) type Service = crate::db::ServiceRow;

pub(super) struct ItemEditor {
    /// Service item being edited; 0 = a new one.
    pub(super) id: i64,
    original: Item,
    title: Entity<InputState>,
    pub(super) text: Entity<TextareaState>,
    minutes: Entity<InputState>,
    /// A countdown until a time of day (`time`), rather than for `minutes`.
    until: bool,
    time: Entity<TimeFieldState>,
    /// None = the default song theme.
    theme_id: Option<i64>,
    /// A custom slide's seconds between its slides; None = by hand.
    advance: Option<u32>,
    note: Entity<InputState>,
    band_note: Entity<InputState>,
    pub(super) stage_layout: Option<String>,
    original_asides: Asides,
    pub(super) song: Option<arrangements::SongOptions>,
    /// A new custom slide of a sermon's notes: saving it offers the passages they name.
    pub(super) notes: bool,
    narrow: Rc<Cell<bool>>,
    pub(super) view: songs::FormView,
}

/// What an item says beside what it shows: to the operator, and to the band.
#[derive(Clone, PartialEq)]
struct Asides {
    note: String,
    band_note: String,
    stage_layout: Option<String>,
}

impl ItemEditor {
    /// Whether it edits what the item shows, and not only what goes for it in this service.
    pub(super) fn edits_slides(&self) -> bool {
        matches!(self.original, Item::Custom { .. } | Item::Countdown { .. })
    }

    pub(super) fn focus_first(&self, window: &mut Window, cx: &mut App) {
        let field = if self.edits_slides() { &self.title } else { &self.note };
        field.update(cx, |s, cx| s.focus(window, cx));
    }

    fn value(&self, cx: &App) -> Item {
        let title = self.title.read(cx).value().to_string();
        match self.original {
            Item::Song { .. } => self.song.as_ref().map_or_else(|| self.original.clone(), |o| o.item.clone()),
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
            Item::Custom { .. } => {
                let text = self.text.read(cx).value().to_string();
                Item::Custom { title, text, theme_id: self.theme_id, advance: self.advance }
            }
            _ => self.original.clone(),
        }
    }

    fn error(&self, cx: &App) -> Option<&'static str> {
        let minutes = matches!(self.original, Item::Countdown { .. }) && !self.until;
        (minutes && parse_minutes(&self.minutes.read(cx).value()).is_none()).then_some(tk!("Whole minutes, 1 to 999"))
    }

    fn asides(&self, cx: &App) -> Asides {
        let typed = |field: &Entity<InputState>| field.read(cx).value().trim().to_string();
        Asides { note: typed(&self.note), band_note: typed(&self.band_note), stage_layout: self.stage_layout.clone() }
    }

    pub(super) fn dirty(&self, cx: &App) -> bool {
        self.value(cx) != self.original || self.asides(cx) != self.original_asides
    }

    pub(super) fn title(&self, cx: &App) -> String {
        self.title.read(cx).value().to_string()
    }
}

/// Whether there is a name, and what to say if not.
pub(super) fn named(name: &str) -> Result<(), SharedString> {
    if name.is_empty() { Err(t!("It needs a name.").into()) } else { Ok(()) }
}

impl Operator {

    pub(super) fn reload_services(&mut self, open: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        self.services = self.report(self.db.services(), window, cx).unwrap_or_default();
        order_services(&mut self.services, &today_iso());
        let id = open.filter(|id| self.services.iter().any(|s| s.0 == *id)).or(self.services.first().map(|s| s.0));
        let other = id != self.service_id;
        if other {
            self.service_sel = None;
            self.removed.clear();
            // The field holds the old service's name: committing it would rename this one.
            self.renaming = false;
        }
        self.service_id = id;
        if let Some(id) = id {
            let saved = self.db.set_setting("service", &id.to_string());
            self.report(saved, window, cx);
        }
        self.refresh_service(window, cx);
        if other {
            let here = |id: Option<i64>| id.filter(|_| self.ix_of(id).is_some());
            let live = here(self.live_item);
            self.service_resume = here(self.loaded_item).or(live);
            if let Some(on_air) = &mut self.places.on_air {
                on_air.resume = live;
            }
        }
    }

    pub(super) fn open_first_service(&mut self, last: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        // A failed read is reported by reload_services.
        let services = self.db.services().unwrap_or_default();
        let upcoming = upcoming_instead(last, &services, &today_iso());
        self.reload_services(upcoming.or(last), window, cx);
        if upcoming.is_some() && self.service_id == upcoming {
            let note = Notice::info(t!("Opened \"%{name}\", the next service coming up", name = self.service_label()));
            // The window's notification layer isn't up while the operator is being built.
            cx.defer_in(window, move |_, window, cx| note.show(window, cx));
        }
    }

    pub(super) fn service_label(&self) -> String {
        self.services.iter().find(|s| Some(s.0) == self.service_id).map_or(String::new(), |s| s.1.clone())
    }

    pub(super) fn refresh_service(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Songs, translations or the list changed: the next item's first slide may have too.
        self.next_slide.take();
        let items = match self.service_id {
            Some(id) => self.db.service_items(id),
            None => Ok(vec![]),
        };
        let Some(items) = self.report(items, window, cx) else { return };
        let ids: Vec<i64> =
            items.iter().filter_map(|it| if let Item::Song { song_id, .. } = it.item { Some(song_id) } else { None }).collect();
        let songs = self.db.songs(&ids).inspect_err(|e| log::error!("{e:#}")).unwrap_or_default();
        self.service = items.into_iter().map(|it| self.entry(it, &songs)).collect();
        for e in &self.service {
            self.places.item_changed(e.id, &e.item);
        }
        self.read_stage_choices(false);
        self.reset_service_rows();
        cx.notify();
    }

    fn reset_service_rows(&mut self) {
        let top = self.service_rows.logical_scroll_top();
        self.service_rows.reset(self.service.len());
        self.service_rows.scroll_to(top);
        self.service_rows_new = true;
    }

    pub(super) fn entry(&self, it: ServiceItem, songs: &HashMap<i64, Song>) -> Entry {
        let ServiceItem { id, item, note, planned_minutes, band_note, stage_layout } = it;
        let named = |s: &str, fallback: &str| if s.trim().is_empty() { fallback.to_string() } else { s.to_string() };
        let (mut arrangements, mut translated) = (vec![], false);
        let (label, detail, available) = match &item {
            Item::Song { song_id, title, .. } => {
                match songs.get(song_id) {
                    Some(song) => {
                        arrangements = song.arrangements.iter().map(|(name, _)| name.clone()).collect();
                        translated = !song.translation.trim().is_empty();
                        (song.title.clone(), named(&song.author, &t!("Song")), true)
                    }
                    None => (title.clone(), t!("Song deleted").into(), false),
                }
            }
            Item::Passage { bible_id, label, .. } => match self.bibles.iter().find(|b| b.0 == *bible_id) {
                Some((_, name)) => (label.clone(), name.clone(), true),
                None => (label.clone(), t!("Bible deleted").into(), false),
            },
            Item::Custom { title, .. } => (named(title, &t!("Custom slide")), t!("Custom slide").into(), true),
            Item::Countdown { label, minutes, until, .. } => {
                let detail = match until {
                    Some(until) => t!("Countdown · until %{time}", time = time_label(*until)).into(),
                    None => t!("Countdown · %{minutes} min", minutes = minutes).into(),
                };
                (named(label, &t!("Countdown")), detail, true)
            }
            Item::Header { title } => (named(title, &t!("Heading")), t!("Heading").into(), true),
            Item::Media { ids, name, .. } => {
                let (detail, available) = self.media_entry(ids);
                (named(name, &t!("Media")), detail, available)
            }
            Item::Unknown(_) => (t!("Unknown item").into(), t!("Saved by a newer version").into(), false),
        };
        let (label, detail) = (label.into(), detail.into());
        Entry { id, item, label, detail, available, note, arrangements, translated, planned_minutes, band_note, stage_layout }
    }

    fn service_items(&self) -> Vec<ServiceItem> {
        let item = |e: &Entry| ServiceItem {
            id: e.id,
            item: e.item.clone(),
            note: e.note.clone(),
            planned_minutes: e.planned_minutes,
            band_note: e.band_note.clone(),
            stage_layout: e.stage_layout.clone(),
        };
        self.service.iter().map(item).collect()
    }

    pub(super) fn ix_of(&self, id: Option<i64>) -> Option<usize> {
        id.and_then(|id| self.service.iter().position(|e| e.id == id))
    }

    pub(super) fn sel_ix(&self) -> Option<usize> {
        self.ix_of(self.service_sel)
    }

    fn select_beside(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(last) = self.service.len().checked_sub(1) else { return };
        let ix = self.sel_ix().map_or(0, |ix| ix.saturating_add_signed(by).min(last));
        self.service_sel = Some(self.service[ix].id);
        self.service_reveal = Some(ix);
        cx.notify();
    }

    pub(super) fn save_service(&mut self, items: Vec<ServiceItem>, window: &mut Window, cx: &mut Context<Self>) -> Option<Vec<i64>> {
        let id = self.service_id?;
        let ids = self.report(self.db.save_service_items(id, &items), window, cx);
        self.refresh_service(window, cx);
        ids
    }

    pub(super) fn new_service(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<i64> {
        let id = self.report(self.db.create_service(&unique_name(&today_label(), &self.services)), window, cx)?;
        self.report(self.db.set_service_date(id, Some(&today_iso())), window, cx);
        self.reload_services(Some(id), window, cx);
        Some(id)
    }

    fn start_new_service(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.new_service(window, cx).is_some() {
            self.start_rename(window, cx);
        }
    }

    fn duplicate_service(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.service_id else { return };
        let (today, date) = (local_day(), self.services.iter().find(|s| s.0 == id).and_then(|s| iso_days(s.2.as_deref()?)));
        let next = next_date(date, today);
        let name = copy_name(&self.service_label(), date.unwrap_or(today), next, full_date);
        if let Some(copy) = self.report(self.db.duplicate_service(id, &unique_name(&name, &self.services)), window, cx) {
            self.report(self.db.set_service_date(copy, Some(&iso_date(next))), window, cx);
            self.reload_services(Some(copy), window, cx);
            self.start_rename(window, cx);
        }
    }

    pub(super) fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.service_id.is_none() {
            return;
        }
        self.renaming = true;
        let name = self.service_label();
        self.service_name.update(cx, |s, cx| {
            s.set_value(name, window, cx);
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        cx.notify();
    }

    pub(super) fn finish_rename(&mut self, commit: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.renaming) {
            return;
        }
        let name = self.service_name.read(cx).value().trim().to_string();
        if let Some(id) = self.service_id.filter(|_| commit && !name.is_empty() && name != self.service_label())
            && self.report(self.db.rename_service(id, &name), window, cx).is_some()
            && let Some(s) = self.services.iter_mut().find(|s| s.0 == id)
        {
            s.1 = name;
        }
        cx.notify();
    }

    pub(super) fn on_service_name(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::PressEnter { .. } => {
                self.finish_rename(true, window, cx);
                self.focus_list(window, cx);
            }
            InputEvent::Blur => self.finish_rename(true, window, cx),
            _ => {}
        }
    }

    fn choose_date(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.service_id else { return };
        let date = self.services.iter().find(|s| s.0 == id).and_then(|s| s.2.clone());
        let calendar = cx.new(|cx| {
            let mut state = CalendarState::new(window, cx);
            // The kit's date type (jiff's, not re-exported) parses from yyyy-mm-dd.
            if let Some(day) = date.and_then(|d| d.parse().ok()) {
                state.set_date(Date::Single(Some(day)), window, cx);
            }
            state
        });
        // Enter picks a day and is done; a click only picks it, for *Save*.
        cx.subscribe_in(&calendar, window, move |this, _, CalendarEvent::Selected(date), window, cx| {
            if let Some(day) = date.start().filter(|_| window.last_input_was_keyboard()) {
                this.set_date(id, Some(day.to_string()), window, cx);
                window.close_dialog(cx);
            }
        })
        .detach();
        let days = calendar.read(cx).focus_handle.clone();
        let this = cx.entity().downgrade();
        dialog::open(Some(days), window, cx, move |_, _| {
            let (this, clear, days) = (this.clone(), this.clone(), calendar.clone());
            let none = Button::new("no-date").ghost().label(t!("No date")).on_click(move |_, window, cx| {
                _ = clear.update(cx, |this, cx| this.set_date(id, None, window, cx));
                window.close_dialog(cx);
            });
            let calendar = h_flex().justify_center().child(Calendar::new(&calendar));
            // Enter picks the day the keys are on.
            Dialog::new(t!("Service date"), calendar).width(320.).extra(none).on_enter(dialog::press_focused).main(t!("Save"), move |window, cx| {
                if let Some(day) = days.read(cx).date().start() {
                    _ = this.update(cx, |this, cx| this.set_date(id, Some(day.to_string()), window, cx));
                }
                window.close_dialog(cx);
            })
        });
    }

    fn set_date(&mut self, id: i64, date: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.report(self.db.set_service_date(id, date.as_deref()), window, cx).is_some() {
            self.reload_services(self.service_id, window, cx);
        }
    }

    fn choose_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.service_id else { return };
        let start = self.services.iter().find(|s| s.0 == id).and_then(|s| s.3).unwrap_or(10 * 60);
        let time = cx.new(|cx| time_field(start, window, cx));
        let this = cx.entity().downgrade();
        dialog::open(Some(time.focus_handle(cx)), window, cx, move |_, _| {
            let (this, clear, at) = (this.clone(), this.clone(), time.clone());
            let none = Button::new("no-start").ghost().label(t!("No start time")).on_click(move |_, window, cx| {
                _ = clear.update(cx, |this, cx| this.set_start(id, None, window, cx));
                window.close_dialog(cx);
            });
            let field = parts::time(&time, t!("Service start time"), parts::NORMAL).w(scaled(140.));
            Dialog::new(t!("Service start time"), field).width(380.).extra(none).main(t!("Save"), move |window, cx| {
                let at = at.read(cx).time();
                let start = at.hour() as u32 * 60 + at.minute() as u32;
                _ = this.update(cx, |this, cx| this.set_start(id, Some(start), window, cx));
                window.close_dialog(cx);
            })
        });
    }

    fn set_start(&mut self, id: i64, start: Option<u32>, window: &mut Window, cx: &mut Context<Self>) {
        if self.report(self.db.set_service_start(id, start), window, cx).is_some() {
            self.reload_services(self.service_id, window, cx);
        }
    }

    fn edit_length(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(minutes) = self.service.iter().find(|e| e.id == id).map(|e| e.planned_minutes) else { return };
        let labels = (tk!("Planned length in minutes"), tk!("e.g. 5; empty for none"), tk!("Save"));
        let value = minutes.map_or(String::new(), |m| m.to_string());
        self.ask_text(labels, value, move |this, text, window, cx| {
            let minutes = parse_minutes(&text);
            if minutes.is_none() && !text.is_empty() {
                return Err(t!("A length is whole minutes, 1 to 999").into());
            }
            this.update_item(id, |it| it.planned_minutes = minutes, window, cx);
            Ok(())
        }, window, cx);
    }

    /// Minutes after midnight.
    pub(super) fn planned_starts(&self) -> Option<Vec<u32>> {
        let start = self.services.iter().find(|s| Some(s.0) == self.service_id)?.3?;
        Some(planned_starts(start, &planned_lengths(&self.service)))
    }

    /// Behind (+) or ahead (-) in whole minutes; None before the service started, on another day, or without a start
    /// time.
    pub(super) fn service_pace(&self) -> Option<i64> {
        let service = self.services.iter().find(|s| Some(s.0) == self.service_id)?;
        if service.2.as_deref().is_some_and(|d| d != today_iso()) {
            return None;
        }
        let (id, _, loaded) = self.loaded_at?;
        let ix = self.ix_of(Some(id))?;
        pace(service.3?, self.planned_starts()?[ix], loaded)
    }

    /// Seconds, negative once over.
    pub(super) fn planned_left(&self) -> Option<i64> {
        let (at, minutes) = self.planned()?;
        Some(i64::from(minutes) * 60 - at.elapsed().as_secs() as i64)
    }

    /// The planned length is in minutes.
    pub(super) fn planned(&self) -> Option<(Instant, u32)> {
        let (id, at, _) = self.loaded_at.filter(|l| Some(l.0) == self.loaded_item)?;
        Some((at, self.service.iter().find(|e| e.id == id)?.planned_minutes?))
    }

    /// `dialog::ask_text`, whose `done` gets the operator.
    pub(super) fn ask_text(
        &mut self,
        (title, sample, main): (&'static str, &'static str, &'static str),
        value: String,
        done: impl Fn(&mut Operator, String, &mut Window, &mut Context<Operator>) -> Result<(), SharedString> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sample = if sample.is_empty() { SharedString::default() } else { t!(sample).into() };
        let question = TextQuestion { title: t!(title).into(), sample, value, main: t!(main).into() };
        let this = cx.entity().downgrade();
        dialog::ask_text(question, window, cx, move |text, window, cx| {
            this.update(cx, |this, cx| done(this, text, window, cx)).unwrap_or(Ok(()))
        });
    }

    fn edit_note(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(note) = self.service.iter().find(|e| e.id == id).map(|e| e.note.clone()) else { return };
        let labels = (tk!("Note"), tk!("e.g. Key of G, skip verse 2"), tk!("Save"));
        self.ask_text(labels, note, move |this, note, window, cx| {
            this.update_item(id, |it| it.note = note, window, cx);
            Ok(())
        }, window, cx);
    }

    fn new_header(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let labels = (tk!("New heading"), tk!("e.g. Worship"), tk!("Add"));
        self.ask_text(labels, String::new(), |this, title, window, cx| {
            named(&title)?;
            this.add_item(ServiceItem::new(Item::Header { title }), window, cx);
            Ok(())
        }, window, cx);
    }

    fn rename_header(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Item::Header { title }) = self.service.iter().find(|e| e.id == id).map(|e| e.item.clone()) else {
            return;
        };
        let labels = (tk!("Rename heading"), tk!("e.g. Worship"), tk!("Rename"));
        self.ask_text(labels, title, move |this, title, window, cx| {
            named(&title)?;
            this.update_item(id, |it| it.item = Item::Header { title }, window, cx);
            Ok(())
        }, window, cx);
    }

    /// Some(false) when no service holds it any more, None when saving failed.
    pub(super) fn update_item(&mut self, id: i64, change: impl FnOnce(&mut ServiceItem), window: &mut Window, cx: &mut Context<Self>) -> Option<bool> {
        let mut items = self.service_items();
        let Some(it) = items.iter_mut().find(|it| it.id == id) else {
            let mut changed = None;
            let saved = self.db.change_item(id, |it| {
                change(it);
                changed = Some(it.item.clone());
            });
            if let Some(item) = &changed {
                self.places.item_changed(id, item);
            }
            return self.report(saved, window, cx);
        };
        change(it);
        self.save_service(items, window, cx).map(|_| true)
    }

    /// At once, with Undo.
    fn delete_service(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.service_id else { return };
        let name = self.service_label();
        let Some(gone) = self.report(self.db.delete_service(id), window, cx) else { return };
        self.reload_services(None, window, cx);
        let message = match self.service_id {
            Some(_) => t!("Deleted \"%{name}\". \"%{next}\" is open now.", name = name, next = self.service_label()),
            None => t!("Deleted \"%{name}\"", name = name),
        };
        self.offer_undo(Removed::Service(gone, self.service_id), message.into(), window, cx);
    }

    /// Opens it again, unless another service was opened since: that one stays.
    fn restore_service(&mut self, gone: &DeletedService, next: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        if self.report(self.db.restore_service(gone), window, cx).is_none() {
            return;
        }
        let stays = self.service_id.filter(|_| self.service_id != next);
        self.reload_services(stays.or(Some(gone.row.0)), window, cx);
        if stays.is_some()
            && let Some((_, name, ..)) = self.services.iter().find(|s| s.0 == gone.row.0)
        {
            Notice::success(t!("\"%{name}\" is back in the list of services", name = name)).show(window, cx);
        }
    }

    /// Whether `id` is an item of the open service, or was until it was taken out.
    pub(super) fn of_service(&self, id: i64) -> bool {
        self.ix_of(Some(id)).is_some() || self.removed.contains(&id)
    }

    pub(super) fn add_item(&mut self, item: ServiceItem, window: &mut Window, cx: &mut Context<Self>) -> Option<i64> {
        self.add_items(vec![item], window, cx)
    }

    pub(super) fn add_items(&mut self, new: Vec<ServiceItem>, window: &mut Window, cx: &mut Context<Self>) -> Option<i64> {
        if self.service_id.is_none() {
            self.new_service(window, cx)?;
        }
        let at = self.sel_ix().map_or(self.service.len(), |ix| ix + 1);
        let last = (at + new.len()).checked_sub(1)?;
        let mut items = self.service_items();
        items.splice(at..at, new);
        let id = *self.save_service(items, window, cx)?.get(last)?;
        self.service_sel = Some(id);
        self.service_reveal = Some(last);
        Some(id)
    }

    pub(super) fn add_to_service(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) -> Option<i64> {
        self.add_and_say(ServiceItem::new(item), window, cx)
    }

    /// `item` for adding item `id` again, which may have been taken out of its service: with its note, length and what
    /// the band was told, as Undo would bring it back.
    fn as_taken_out(&self, id: i64, item: Item) -> ServiceItem {
        let was = self.undos.iter().rev().find_map(|undo| undo.item(id));
        ServiceItem { id: 0, item: item.clone(), ..was.unwrap_or_else(|| ServiceItem::new(item)) }
    }

    fn add_and_say(&mut self, item: ServiceItem, window: &mut Window, cx: &mut Context<Self>) -> Option<i64> {
        let id = self.add_item(item, window, cx)?;
        let at = self.ix_of(Some(id))?;
        let before = at.checked_sub(1).map(|ix| self.service[ix].label.to_string());
        let added = added_message(&self.service_label(), before.as_deref(), at + 1 == self.service.len());
        Notice::success(added).show(window, cx);
        Some(id)
    }

    /// An item of another service stays that one's, with its place in it: the open service gets a copy.
    pub(super) fn add_loaded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.loaded_as_item().filter(|it| !matches!(it, Item::Custom { .. } | Item::Countdown { .. })) else {
            return;
        };
        let elsewhere = self.loaded_item.is_some_and(|id| self.report(self.db.holds_item(id), window, cx) != Some(false));
        let item = match self.loaded_item {
            Some(id) if !elsewhere => self.as_taken_out(id, item),
            _ => ServiceItem::new(item),
        };
        if let Some(id) = self.add_and_say(item, window, cx).filter(|_| !elsewhere) {
            self.loaded_item = Some(id);
            self.service_resume = Some(id);
            // A live slide belongs to the loaded item.
            if self.live_ix.is_some() {
                self.set_live_item(Some(id));
            }
            self.recent_changed();
        }
    }

    pub(super) fn move_item(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        self.row_menu.in_library = true;
        if let Some(id) = self.service_sel {
            self.shift_item(id, delta, window, cx);
        }
    }

    pub(super) fn shift_item(&mut self, id: i64, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.ix_of(Some(id)).and_then(|ix| ix.checked_add_signed(delta));
        if let Some(to) = to.filter(|&to| to < self.service.len()) {
            self.move_item_to(id, to, window, cx);
        }
    }

    /// Every reorder (arrows, row menu, dragging) comes here; none loads anything.
    fn move_item_to(&mut self, id: i64, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self.ix_of(Some(id)) else { return };
        let to = to.min(self.service.len() - 1);
        self.service_sel = Some(id);
        if from != to {
            let mut items = self.service_items();
            let item = items.remove(from);
            items.insert(to, item);
            if self.save_service(items, window, cx).is_some() {
                self.service_reveal = Some(to);
            }
        }
        cx.notify();
    }

    /// Takes the selected item out of the service, with Undo. Its slides stay loaded if they are,
    /// and Next at their end still goes on to the item that followed it.
    pub(super) fn remove_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.sel_ix() {
            self.remove_at(ix, tk!("Removed \"%{name}\""), window, cx);
        }
    }

    pub(super) fn remove_at(&mut self, ix: usize, message: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<Undo> {
        let service = self.service_id?;
        let label = self.service.get(ix)?.label.clone();
        let mut items = self.service_items();
        let removed = items.remove(ix);
        self.save_service(items, window, cx)?;
        self.service_sel = self.service.get(ix).or(self.service.last()).map(|e| e.id);
        Some(self.offer_item_undo(RemovedItem { service, ix, item: removed, by: None }, t!(message, name = label).into(), window, cx))
    }

    /// The pick of a row's *Replace with…*: `item` takes the place of item `id` and keeps its note and length, not what
    /// the band was told for the old one. Loads nothing, and the item it replaces counts as removed, so what is loaded
    /// or on screen stays.
    pub(super) fn replace_item(&mut self, id: i64, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(service), Some(ix)) = (self.service_id, self.ix_of(Some(id))) else { return };
        let label = self.service[ix].label.clone();
        let mut items = self.service_items();
        let mut new =
            ServiceItem { note: items[ix].note.clone(), planned_minutes: items[ix].planned_minutes, ..ServiceItem::new(item) };
        // True of the line the list brought, not of what is there now; in the language the list was read in.
        if crate::i18n::LANGUAGES.iter().any(|(code, _)| new.note == t!("Not found in the library", locale = code)) {
            new.note.clear();
        }
        let old = std::mem::replace(&mut items[ix], new);
        let Some(by) = self.save_service(items, window, cx).and_then(|ids| ids.get(ix).copied()) else { return };
        self.service_sel = Some(by);
        self.service_reveal = Some(ix);
        let message = t!("Replaced \"%{old}\" with \"%{new}\"", old = label, new = self.service[ix].label);
        self.offer_item_undo(RemovedItem { service, ix, item: old, by: Some(by) }, message.into(), window, cx);
    }

    /// Item `id` left the open service, where `ix` is now what followed or replaced it: it counts as removed, and Next
    /// at its end goes on from the item before it.
    fn took_out(&mut self, id: i64, ix: usize) {
        self.removed.insert(id);
        let presentable: Vec<bool> = self.service.iter().map(|e| e.item.is_presentable()).collect();
        let before = resume_after_removal(&presentable, ix).map(|ix| self.service[ix].id);
        // The item on air behind the loaded one goes back to its own resume point.
        let on_air = self.places.on_air.as_mut().map(|on_air| &mut on_air.resume);
        for resume in std::iter::once(&mut self.service_resume).chain(on_air) {
            if *resume == Some(id) {
                *resume = before;
            }
        }
    }

    fn offer_item_undo(&mut self, removed: RemovedItem, message: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Undo {
        self.took_out(removed.item.id, removed.ix);
        self.offer_undo(Removed::Item(removed), message, window, cx)
    }

    pub(super) fn offer_undo(&mut self, removed: Removed, message: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Undo {
        let this = cx.entity().downgrade();
        let undo = Undo(Rc::new(Cell::new(Some(removed))));
        let pressed = undo.clone();
        let note = Notice::undo(message, move |window, cx| {
            _ = this.update(cx, |this, cx| this.undo_removal(&pressed, window, cx));
        });
        note.show(window, cx);
        cx.notify();
        self.undos.push(undo.clone());
        undo
    }

    pub(super) fn put_back_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(undo) = self.undos.pop() {
            if self.undo_removal(&undo, window, cx) {
                return;
            }
        }
    }

    /// False when its Undo was pressed already.
    pub(super) fn undo_removal(&mut self, undo: &Undo, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(removed) = undo.0.take() else { return false };
        match removed {
            Removed::Item(removed) => self.restore_item(removed, window, cx),
            Removed::Service(gone, next) => self.restore_service(&gone, next, window, cx),
            Removed::Heard(heard, selected) => self.put_back_heard(heard, selected),
            Removed::File(id, old) => self.put_back_file(id, &old, window, cx),
        }
        cx.notify();
        true
    }

    /// Undo for Remove and *Replace with…*: puts the item back at its old place (the end, if the list got shorter) in
    /// the service it came from, even if another is open now. With its old id, so it is the loaded item or the one on
    /// screen again if it still was.
    fn restore_item(&mut self, removed: RemovedItem, window: &mut Window, cx: &mut Context<Self>) {
        let RemovedItem { service, ix, item, by } = removed;
        let Some(name) = self.services.iter().find(|s| s.0 == service).map(|s| s.1.clone()) else {
            Notice::warning(t!("Can't undo: that service was deleted")).show(window, cx);
            return;
        };
        let Some(mut items) = self.report(self.db.service_items(service), window, cx) else { return };
        let id = item.id;
        let swap = by.and_then(|by| Some((by, items.iter().position(|it| it.id == by)?)));
        let at = match swap {
            Some((_, at)) => {
                items[at] = item;
                at
            }
            None => reinsert(&mut items, ix, item),
        };
        if self.report(self.db.save_service_items(service, &items), window, cx).is_none() {
            return;
        }
        if self.service_id != Some(service) {
            Notice::success(t!("Put back in \"%{name}\"", name = name)).show(window, cx);
            return;
        }
        self.removed.remove(&id);
        self.refresh_service(window, cx);
        if let Some((by, at)) = swap {
            self.took_out(by, at);
        }
        if self.loaded_item == Some(id) {
            self.service_resume = Some(id);
        }
        if let Some(on_air) = self.places.on_air.as_mut().filter(|_| self.live_item == Some(id)) {
            on_air.resume = Some(id);
        }
        self.service_sel = Some(id);
        self.service_reveal = Some(at);
        // The row is not there to see.
        if self.tab != 2 {
            Notice::success(t!("Put back in \"%{name}\"", name = name)).show(window, cx);
        }
    }

    /// Loads service item `ix` into the slide pane with its first slide cued, selects it and
    /// makes it the resume point, closing an open editor (asking about unsaved edits). Never
    /// changes the output.
    pub(super) fn load_entry(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.service.get(ix).filter(|e| e.item.is_presentable()).map(|e| e.id) else { return };
        self.unless_unsaved(window, cx, move |this, window, cx| {
            // Its place now: the list may have changed while the operator was asked.
            let Some(ix) = this.ix_of(Some(id)) else { return };
            this.editor = None;
            this.load_behind_editor(ix, window, cx);
        });
    }

    /// `load_entry` for Next at an item's end: an open editor stays open over it with what was typed. A press in the
    /// middle of a song must neither stop at a question nor throw edits away.
    pub(super) fn load_behind_editor(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(entry) = self.service.get(ix).cloned() {
            self.load_listed(&entry, window, cx);
        }
    }

    /// Previous at an item's start: as `load_behind_editor`, with its last slide ready.
    pub(super) fn load_at_end(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.load_behind_editor(ix, window, cx);
        self.cue = (!self.slides.is_empty()).then(|| self.last_of_item());
        self.scroll_target = self.cue;
        self.came_back = true;
    }

    /// Loads `entry`, an item of any service or (id 0) of none; one in the open service is the resume point from now on.
    pub(super) fn load_listed(&mut self, entry: &Entry, window: &mut Window, cx: &mut Context<Self>) {
        self.load_item(entry, window, cx);
        self.loaded_item = Some(entry.id).filter(|&id| id != 0);
        cx.notify();
        let Some(ix) = self.ix_of(Some(entry.id)) else { return };
        // Loading it again (or after Songs) keeps when it was first loaded.
        if self.loaded_at.is_none_or(|l| l.0 != entry.id) {
            self.loaded_at = Some((entry.id, Instant::now(), local_secs_of_day()));
        }
        self.service_sel = Some(entry.id);
        self.service_resume = Some(entry.id);
        self.service_reveal = Some(ix);
    }

    fn load_item(&mut self, entry: &Entry, window: &mut Window, cx: &mut Context<Self>) {
        let loaded = match &entry.item {
            Item::Song { song_id, .. } => match self.report(self.db.song(*song_id), window, cx).flatten() {
                Some(song) => {
                    let song_item = Some(entry.item.clone());
                    self.load(Loaded { song: Some(song), song_item, ..Loaded::default() }, cx);
                    true
                }
                None => false,
            },
            &Item::Passage { bible_id, second_bible_id, .. } if entry.available => match entry.item.reference() {
                // In its own translations; the Bible tab keeps the ones picked there.
                Some(r) => self.load_passage(bible_id, second_bible_id, &r, window, cx),
                None => false,
            },
            Item::Custom { .. } | Item::Countdown { .. } | Item::Media { .. } if entry.available => {
                self.load(Loaded { custom: Some(entry.item.clone()), ..Loaded::default() }, cx);
                true
            }
            _ => false,
        };
        if !loaded {
            self.load(Loaded::default(), cx);
            self.item_title = entry.label.clone();
            self.item_subtitle = t!("Unavailable: %{reason}", reason = entry.detail.to_lowercase()).into();
        }
        // A passage is cued at its first verse by load_passage.
        if self.chapter.is_none() {
            self.cue = (!self.slides.is_empty()).then_some(0);
        }
        let last = self.last_of_item();
        self.cue = self.cue.map(|first| self.reopens_at(entry.id, first, last));
        self.scroll_target = self.cue;
    }

    pub(super) fn step_item(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(ix) = self.item_at(delta) else { return false };
        self.load_entry(ix, window, cx);
        true
    }

    /// Index of the service item `delta` after the resume point (the first if there is none),
    /// passing over headers.
    pub(super) fn item_at(&self, delta: isize) -> Option<usize> {
        // The loaded item was taken out and the resume point moved to the one before it: `[` loads that.
        let out = self.loaded_item.is_some_and(|id| self.removed.contains(&id));
        let delta = if delta < 0 && out { delta + 1 } else { delta };
        let presentable: Vec<bool> = self.service.iter().map(|e| e.item.is_presentable()).collect();
        step_index(self.ix_of(self.service_resume), delta, &presentable)
    }

    /// What `]` loads, marked while the loaded item isn't the resume point (e.g. a song loaded from Songs), so the
    /// operator sees where the service goes on.
    pub(super) fn marked_up_next(&self) -> Option<usize> {
        self.item_at(1).filter(|_| self.loaded_item.is_none_or(|id| Some(id) != self.service_resume))
    }

    fn item_note(&self, ix: usize) -> Option<SharedString> {
        self.service.get(ix).filter(|e| !e.note.trim().is_empty()).map(|e| e.note.clone().into())
    }

    pub(super) fn loaded_note(&self) -> Option<SharedString> {
        self.item_note(self.loaded_item.and_then(|id| self.ix_of(Some(id)))?)
    }

    pub(super) fn next_note(&self) -> Option<SharedString> {
        match self.next_target() {
            Next::Item(ix) => self.item_note(ix),
            Next::Slide(_) => None,
        }
    }

    pub(super) fn item_number(&self, id: i64) -> Option<(usize, usize)> {
        let numbers = item_numbers(&self.service);
        Some((numbers[self.ix_of(Some(id))?]?, numbers.iter().flatten().count()))
    }

    /// `first_slide` of service item `ix`, kept until `refresh_service` or `restyle` clears it (the list, songs,
    /// translations or prefs changed): it reads the database, and `up_next` runs on every redraw.
    pub(super) fn next_first_slide(&self, ix: usize, cx: &App) -> Option<ItemStart> {
        let entry = &self.service[ix];
        // A countdown's time left changes every second, and it reads nothing.
        if matches!(entry.item, Item::Countdown { .. }) {
            return self.first_slide(entry, cx);
        }
        let mut cache = self.next_slide.borrow_mut();
        let shown = self.places.shown.get(&entry.id).copied();
        if let Some(((id, item, at), slide)) = &*cache
            && (*id, item, *at) == (entry.id, &entry.item, shown)
        {
            return slide.clone();
        }
        let slide = self.first_slide(entry, cx);
        *cache = Some(((entry.id, entry.item.clone(), shown), slide.clone()));
        slide
    }

    /// The slide `load_item` would cue for `entry`, its section label, and those after it, without
    /// loading it. None when there is nothing to show; a failed read is reported on loading.
    fn first_slide(&self, entry: &Entry, cx: &App) -> Option<ItemStart> {
        let prefs = self.prefs.read(cx);
        let (built, ix) = match &entry.item {
            Item::Song { song_id, .. } => {
                (songs::built(&entry.item.present(self.db.song(*song_id).ok().flatten()?), prefs), 0)
            }
            &Item::Passage { bible_id, second_bible_id, .. } if entry.available => {
                let ch = self.read_passage(bible_id, second_bible_id, &entry.item.reference()?).ok()?.ok()?;
                let (slides, _) = self.passage_slides(&ch);
                let first = ch.merged.as_ref().and_then(|m| scripture::slide_with_verse(&slides, m.start)).unwrap_or(0);
                let ix = self.reopens_at(entry.id, first, last_slide(&slides, ch.merged.as_ref()));
                let theme = theme::pick(&prefs.themes, &[prefs.bible_theme]);
                (Built { slides, group: Arc::default(), footer: "".into(), theme }, ix)
            }
            Item::Custom { .. } | Item::Countdown { .. } => {
                let built = built(&entry.item, prefs);
                let ix = self.reopens_at(entry.id, 0, last_slide(&built.slides, None));
                (built, ix)
            }
            // A file shows as itself; audio shows the background it plays over.
            Item::Media { .. } => {
                let shown = self.media_shown(&entry.item);
                let ix = self.reopens_at(entry.id, 0, shown.len().saturating_sub(1));
                let media = shown.into_iter().nth(ix)?;
                let theme = theme::pick(&prefs.themes, &[prefs.song_theme]);
                let media = (!matches!(media.source, crate::media::Source::Audio(_))).then_some(media);
                return Some((Live { theme, media, ..Live::default() }, "".into(), Rc::default()));
            }
            Item::Passage { .. } | Item::Header { .. } | Item::Unknown(_) => return None,
        };
        let mut live = built.live(ix)?;
        if let Some(&end) = self.countdowns.get(&entry.id) {
            live.text = clock(end).into();
        }
        let after = (ix + 1..).map_while(|ix| built.live(ix)).take(MEASURED).collect();
        Some((live, built.slides[ix].label.clone(), after))
    }

    /// Whether the loaded service item has nothing left for Next to show. A passage ends with
    /// its verses, not its chapter; an unavailable item has nothing at all.
    pub(super) fn at_item_end(&self) -> bool {
        if self.cue.is_some() {
            return false;
        }
        let Some(id) = self.loaded_item else {
            // With nothing loaded, Next starts the service.
            return self.slides.is_empty() && self.item_title.is_empty();
        };
        if !self.of_service(id) {
            return false;
        }
        self.slides.is_empty() || (!self.slide_due() && self.live_ix.is_some_and(|ix| ix >= self.last_of_item()))
    }

    /// Whether the loaded service item has nothing before what is up for Previous to show. A passage starts at its
    /// verses, not at its chapter's.
    pub(super) fn at_item_start(&self) -> bool {
        if !self.loaded_item.is_some_and(|id| self.of_service(id)) {
            return false;
        }
        if self.slides.is_empty() {
            return self.went_back();
        }
        let merged = self.chapter.as_ref().and_then(|ch| ch.merged.as_ref());
        let first = merged.and_then(|m| scripture::slide_with_verse(&self.slides, m.start)).unwrap_or(0);
        self.live_ix.is_some_and(|ix| (ix == first || ix == 0) && self.is_up(ix))
    }

    fn last_of_item(&self) -> usize {
        last_slide(&self.slides, self.chapter.as_ref().and_then(|ch| ch.merged.as_ref()))
    }

    pub(super) fn build_custom(&mut self, item: &Item, prefs: &Prefs) {
        let (title, kind) = match item {
            Item::Custom { title, .. } => (title, tk!("Custom slide")),
            Item::Countdown { label, .. } => (label, tk!("Countdown")),
            Item::Media { .. } => return self.build_media(item, prefs),
            _ => return,
        };
        self.item_title = if title.trim().is_empty() { t!(kind).into() } else { title.clone().into() };
        self.item_subtitle = t!(kind).into();
        let Built { slides, group, footer, theme } = built(item, prefs);
        (self.slides, self.group, self.footer, self.theme) = (slides, group, footer, theme);
    }

    pub(super) fn choose_item_theme(&mut self, id: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut item) = self.custom.clone() else { return };
        if let Item::Custom { theme_id, .. } | Item::Countdown { theme_id, .. } = &mut item {
            *theme_id = id;
        }
        if let Some(loaded) = self.loaded_item {
            self.update_item(loaded, |it| it.item = item.clone(), window, cx);
        }
        self.custom = Some(item);
        self.restyle(cx);
    }


    /// Starts the loaded countdown the first time it is shown. Showing it again (after Esc) or
    /// loading it again keeps its time; Restart and saving a new length start it over.
    pub(super) fn start_countdown(&mut self) {
        if let (Some(id), None) = (self.loaded_item, self.countdown())
            && let Some(end) = self.custom.as_ref().and_then(ends_at)
        {
            self.countdowns.insert(id, end);
        }
    }

    /// When the loaded countdown reaches 0:00, once it has been shown.
    pub(super) fn countdown(&self) -> Option<Instant> {
        self.countdowns.get(&self.loaded_item?).copied()
    }

    /// Restart in the slide header: the loaded countdown starts over, at once if the output shows
    /// it (also when it was loaded again since). `show` replaces the ticker, so only one runs.
    pub(super) fn restart_countdown(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.loaded_item else { return };
        self.countdowns.remove(&id);
        // Also with the time it had before a new length was saved.
        if self.live_item == Some(id) && self.live.read(cx).countdown.is_some() {
            return self.show(self.live_ix.unwrap_or(0), cx);
        }
        // The logo covers it: it runs from now, and is what comes back.
        if self.live_item == Some(id) && self.logo_countdown().is_some() {
            self.start_countdown();
            let end = self.countdown();
            if let Some(under) = self.logo_countdown() {
                *under = end;
            }
        }
        cx.notify();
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
                    // `Live` redraws the live preview; the loaded countdown's slides tick too.
                    if this.countdown() == Some(end) {
                        this.redraw([Some(&this.panes.slides)], cx);
                    }
                    on_air && Instant::now() < end
                });
                if !matches!(ticking, Ok(true)) {
                    break;
                }
            }
        }));
    }


    /// Opens the editor on service item `id`, if it is a custom slide or countdown. The loaded
    /// one, taken out of the service since, opens too: saving adds it back.
    pub(super) fn edit_entry(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let item = match self.service.iter().find(|e| e.id == id) {
            Some(e) => Some(e.item.clone()),
            None => self.custom.clone().filter(|_| self.loaded_item == Some(id)),
        };
        if let Some(item) = item {
            self.edit_item(id, item, None, window, cx);
        }
    }

    pub(super) fn slides_editable(&self) -> bool {
        self.song.is_some()
            || matches!(self.custom, Some(Item::Custom { .. })) && self.loaded_item.is_some_and(|id| self.of_service(id))
    }

    pub(super) fn edit_slide(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slide) = self.slides.get(ix).filter(|_| self.slides_editable()) else { return };
        if let Some(song) = self.song.clone() {
            let slide = crate::song::Slide { label: slide.label.to_string(), text: slide.text.to_string(), chords: String::new() };
            let line = crate::song::line_of(&song.lyrics, &slide);
            self.edit_song_at(song, line, window, cx);
        } else if let (Some(id), Some(item @ Item::Custom { text, .. })) = (self.loaded_item, &self.custom) {
            self.edit_item(id, item.clone(), Some(custom_line(text, ix)), window, cx);
        }
    }

    pub(super) fn edit_service_item(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        match self.service.iter().find(|e| e.id == id).map(|e| e.item.clone()) {
            Some(Item::Song { song_id, .. }) => {
                if let Some(song) = self.report(self.db.song(song_id), window, cx).flatten() {
                    self.edit_song(song, window, cx);
                }
            }
            Some(Item::Header { .. }) => self.rename_header(id, window, cx),
            Some(_) => self.edit_entry(id, window, cx),
            None => {}
        }
    }

    /// Opens the editor on `item`, service item `id` (0 = a new item), on line `line` of its text if one is given.
    pub(super) fn edit_item(&mut self, id: i64, item: Item, line: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.unless_unsaved(window, cx, move |this, window, cx| {
            let (title, text, minutes, until, theme_id, title_hint) = match &item {
                Item::Custom { title, text, theme_id, .. } => {
                    (title.clone(), text.clone(), 5, None, *theme_id, tk!("e.g. Welcome"))
                }
                Item::Countdown { label, minutes, until, theme_id } => {
                    (label.clone(), String::new(), *minutes, *until, *theme_id, tk!("e.g. Service starts in"))
                }
                // Its title names it in the question about unsaved edits; the options of an item have no title field.
                Item::Song { .. } | Item::Passage { .. } | Item::Media { .. } => match this.service.iter().find(|e| e.id == id) {
                    Some(e) => (e.label.to_string(), String::new(), 5, None, None, ""),
                    None => return,
                },
                _ => return,
            };
            let song = match &item {
                Item::Song { song_id, .. } => match this.report(this.db.song(*song_id), window, cx).flatten() {
                    Some(song) => Some(arrangements::SongOptions { song, item: item.clone() }),
                    None => return,
                },
                _ => None,
            };
            let asides = this.service.iter().find(|e| e.id == id).map_or(
                Asides { note: String::new(), band_note: String::new(), stage_layout: None },
                |e| Asides { note: e.note.clone(), band_note: e.band_note.clone(), stage_layout: e.stage_layout.clone() },
            );
            // Until mode starts at the next whole hour.
            let time = until.unwrap_or((local_secs_of_day() as u32 / 3600 + 1) % 24 * 60);
            let input = |value: String, placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>| {
                cx.new(|cx| InputState::new(window, cx).placeholder(t!(placeholder)).default_value(value))
            };
            let notes = id == 0 && !text.is_empty();
            let editor = ItemEditor {
                id,
                notes,
                title: input(title, title_hint, window, cx),
                text: cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .placeholder(t!("e.g. Welcome!\n\nCoffee and tea in the hall after the service"))
                        .default_value(text)
                }),
                minutes: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("5")
                        .default_value(minutes.to_string())
                        .validate(|s, _| s.len() <= 3 && s.chars().all(|c| c.is_ascii_digit()))
                        .min(1.)
                        .max(f64::from(MAX_MINUTES))
                }),
                until: until.is_some(),
                time: cx.new(|cx| time_field(time, window, cx)),
                theme_id,
                advance: media::advances(&item),
                narrow: Rc::default(),
                view: songs::FormView::default(),
                note: input(asides.note.clone(), tk!("e.g. Leave it up"), window, cx),
                band_note: input(asides.band_note.clone(), tk!("e.g. Capo 2"), window, cx),
                stage_layout: asides.stage_layout.clone(),
                original_asides: asides,
                // Notes from a file count as typed: leaving them asks.
                original: if notes { Item::Custom { title: String::new(), text: String::new(), theme_id: None, advance: None } } else { item.clone() },
                song,
            };
            this.preview_follows(&editor.title, cx);
            this.preview_follows(&editor.text, cx);
            this.preview_follows(&editor.minutes, cx);
            // A time field has no cursor to blink.
            cx.observe(&editor.time, |this, _, cx| this.redraw([Some(&this.panes.center)], cx)).detach();
            match line {
                Some(line) => editor.text.update(cx, |s, cx| s.set_cursor_position(Position::new(line as u32, 0), window, cx)),
                None => editor.focus_first(window, cx),
            }
            this.editor = None;
            this.item_editor = Some(editor);
            cx.notify();
        });
    }

    /// Saves the editor's item without taking over the next press: the loaded item is rebuilt in
    /// place, another one is only selected while a slide is on screen, else it is loaded. A custom
    /// slide's corrected words are on screen at once, like a song's (`save_song`); for a countdown
    /// or a song's choices the output keeps what it shows until the next slide. False when it can't be saved.
    pub(super) fn save_item(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(ed) = &self.item_editor else { return false };
        if ed.error(cx).is_some() {
            return false;
        }
        let (edited, item, original, options) = (ed.id, ed.value(cx), ed.original.clone(), !ed.edits_slides() && ed.song.is_none());
        let notes = ed.notes.then(|| ed.text.read(cx).value().to_string());
        // Only what changed here: the row menu's Note… may have given it another one meanwhile.
        let (now, was) = (ed.asides(cx), ed.original_asides.clone());
        let write = move |it: &mut ServiceItem| {
            if now.note != was.note {
                it.note = now.note;
            }
            if now.band_note != was.band_note {
                it.band_note = now.band_note;
            }
            if now.stage_layout != was.stage_layout {
                it.stage_layout = now.stage_layout;
            }
        };
        let mut item = item;
        let saved = self.update_item(edited, |it| {
            item = item.clone().over(&original, &it.item);
            it.item = item.clone();
            write.clone()(it);
        }, window, cx);
        let id = match saved {
            Some(true) => Some(edited),
            Some(false) => {
                let mut again = self.as_taken_out(edited, item.clone());
                write(&mut again);
                self.add_item(again, window, cx)
            }
            None => None,
        };
        let Some(id) = id else { return false };
        self.item_editor = None;
        // Added back with a new id (Undo may still bring the one taken out): it is the loaded item or the one on screen
        // if that one was.
        if self.loaded_item == Some(edited) {
            (self.loaded_item, self.service_resume) = (Some(id), Some(id));
        }
        if self.live_item == Some(edited) {
            self.set_live_item(Some(id));
            if let Some(on_air) = &mut self.places.on_air {
                on_air.resume = Some(id);
            }
        }
        self.places.recent_added_back(edited, id);
        if let Some(end) = self.countdowns.get(&edited).copied() {
            self.countdowns.insert(id, end);
        }
        // A passage or a media file: nothing it shows can have changed.
        if options {
            self.service_sel = Some(id);
            window.focus(&self.focus, cx);
            cx.notify();
            return true;
        }
        // Slides added or removed before the one it opens at.
        let (was, now) = (self.item_slides(&original, cx), self.item_slides(&item, cx));
        self.places.slides_moved(id, |ix| place::same_place(&was, &now, ix));
        if self.live_item == Some(id) {
            self.slides_edited(|ix| place::same_place(&was, &now, ix));
        }
        let length = |item: &Item| match item {
            Item::Countdown { minutes, until, .. } => Some((*minutes, *until)),
            _ => None,
        };
        // A new length starts over the next time it is shown.
        if length(&item) != length(&original) {
            self.countdowns.remove(&id);
            if let Some(practice) = &mut self.practice {
                practice.countdowns.remove(&id);
            }
        }
        if let Some(text) = notes {
            self.offer_passages(id, text, window, cx);
        }
        let ix = self.service.iter().position(|e| e.id == id);
        self.choices_saved(id, &item);
        if self.loaded_item == Some(id) {
            // Like a theme change: the live slide and the cue stay where they were.
            match item.clone() {
                item @ Item::Song { .. } => self.song_item = Some(item),
                item => self.custom = Some(item),
            }
            // Never a countdown: with a new length its end is forgotten, so running digits would freeze.
            match self.custom {
                Some(Item::Custom { .. }) => self.restyle(cx),
                _ => self.build_slides(cx),
            }
        } else if self.on_screen() {
            if self.live_item == Some(id) && matches!(item, Item::Custom { .. }) {
                self.restyle(cx);
            }
            if let Some(ix) = ix {
                (self.service_sel, self.service_reveal) = (Some(id), Some(ix));
            }
        } else if let Some(ix) = ix {
            self.load_entry(ix, window, cx);
        }
        // Chosen for the slides on screen: the loop starts now. Locked, or under the logo, they stay as they are.
        let as_is = self.cleared || self.over.is_some() || self.output_locked;
        if !as_is && self.live_item == Some(id) && media::advances(&item) != media::advances(&original) {
            self.refresh_slideshow(true, cx);
        }
        window.focus(&self.focus, cx);
        cx.notify();
        true
    }

    pub(super) fn item_slides(&self, item: &Item, cx: &App) -> Vec<SlideItem> {
        match item {
            Item::Song { song_id, .. } => self.full_song(*song_id).map_or(vec![], |song| {
                songs::song_slides(&item.present(song), self.prefs.read(cx).max_lines)
            }),
            _ => item_slides(item),
        }
    }

    /// Service item `id` has new choices: if it is on screen, they wait for the next slide. A custom slide's words don't.
    pub(super) fn choices_saved(&mut self, id: i64, item: &Item) {
        self.live_waits |= self.on_screen() && self.live_item == Some(id) && !matches!(item, Item::Custom { .. });
    }


    pub(super) fn render_service(&mut self, small: bool, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.service_id.is_none() {
            let actions = vec![
                (
                    Button::new("first-service")
                        .icon(IconName::Plus)
                        .on_click(cx.listener(|this, _, window, cx| this.start_new_service(window, cx))),
                    t!("New service").into(),
                ),
                (
                    Button::new("list-first-service")
                        .icon(IconName::ListOrdered)
                        .on_click(cx.listener(|this, _, window, cx| this.new_from_list(window, cx))),
                    t!("From a list…").into(),
                ),
                (
                    Button::new("import-first-service")
                        .icon(IconName::FileUp)
                        .on_click(cx.listener(|this, _, window, cx| this.import_service(window, cx))),
                    t!("Import service…").into(),
                ),
            ];
            let body = t!("Plan the songs, readings and notices ahead.");
            return v_flex().flex_1().child(super::songs::library_empty(IconName::ListOrdered, t!("No services yet"), body, actions, cx));
        }

        let entity = cx.entity().downgrade();
        let (services, current, name) = (self.services.clone(), self.service_id, self.service_label());
        let today = today_iso();
        type Act = fn(&mut Operator, &mut Window, &mut Context<Operator>);
        let item = |menu: PopupMenu, entity: &WeakEntity<Self>, label: SharedString, act: Act| {
            let entity = entity.clone();
            menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                _ = entity.update(cx, |this, cx| act(this, window, cx));
            }))
        };
        // With some room to spare: GPUI adds up the letters without their kerning to see whether to cut a line.
        let named_w = typed_width(&name, Type::Heading, window, cx) * 1.1 + 4. + f32::from(scaled_px(12., cx));
        let named_room = f32::from(self.library_inner(cx) - scaled_px(2. * parts::SMALL, cx)) - 2. * LIST_PAD - ROW_PAD - 4.;
        let named = h_flex()
            .w(px(named_w.min(named_room)))
            .min_w_0()
            .gap_1()
            .child(div().flex_1().min_w_0().typed(Type::Heading).truncate().child(name.clone()))
            .child(Icon::new(IconName::ChevronDown).xsmall().flex_none().text_color(crate::look::secondary(false, cx)));
        // As far left as the rows' words: its own space is outside them.
        let switch = parts::pill(Button::new("services"), true)
            .ghost()
            .pl_2()
            .pr(px(1.))
            .ml(px(-8.))
            .w_full()
            .justify_start()
            .accessibility_label(format!("{}, {name}", t!("Services")))
            .tooltip(format!("{name}\n{}", t!("Open, add or import a service")))
            .child(named)
            .dropdown_menu(move |menu, _, _| {
                let menu = item(menu.scrollable(true), &entity, t!("New service").into(), Self::start_new_service);
                let menu = item(menu, &entity, t!("New service from a list…").into(), Self::new_from_list);
                let menu = item(menu, &entity, t!("Import service…").into(), Self::import_service);
                services.iter().fold(menu.separator(), |menu, (id, name, date, _)| {
                    let (entity, id, name) = (entity.clone(), *id, name.clone());
                    let date: SharedString = date.as_deref().map_or(String::new(), |d| date_label(d, &today)).into();
                    let spoken = if date.is_empty() { name.clone() } else { format!("{name}, {date}") };
                    let row = move |_: &mut Window, cx: &mut App| {
                        let muted = crate::look::secondary(false, cx);
                        h_flex()
                            .w_full()
                            .gap_4()
                            .child(div().flex_1().truncate().child(name.clone()))
                            .child(div().typed(Type::Small).text_color(muted).child(date.clone()))
                    };
                    menu.item(PopupMenuItem::element(row).accessibility_label(spoken).checked(Some(id) == current).on_click(
                        move |_, window, cx| {
                            _ = entity.update(cx, |this, cx| this.reload_services(Some(id), window, cx));
                        },
                    ))
                })
            });
        let (entity, name) = (cx.entity().downgrade(), self.service_label());
        let more = parts::quiet_icon("service-actions", IconName::Ellipsis, t!("More actions for %{name}", name = name))
            .tooltip(t!("Rename, date, check, print, copy, export or delete this service"))
            .dropdown_menu(move |menu, _, _| {
                let menu = item(menu, &entity, t!("Rename…").into(), Self::start_rename);
                let menu = item(menu, &entity, t!("Set date…").into(), Self::choose_date);
                let menu = item(menu, &entity, t!("Set start time…").into(), Self::choose_start);
                let menu = item(menu.separator(), &entity, t!("Check service…").into(), Self::check_service);
                let menu = if platform::PRINT { item(menu, &entity, t!("Print…").into(), Self::open_print) } else { menu };
                let menu = item(menu.separator(), &entity, t!("Duplicate service").into(), Self::duplicate_service);
                let menu = item(menu, &entity, t!("Export service…").into(), Self::export_service);
                item(menu.separator(), &entity, t!("Delete service").into(), Self::delete_service)
            });
        let entity = cx.entity().downgrade();
        let add = parts::quiet_icon("add-item", IconName::Plus, t!("Add to the service"))
            .tooltip(t!("Add a song, passage, custom slide, countdown or header"))
            .dropdown_menu(move |menu, _, _| {
                let pick = |menu: PopupMenu, label: &'static str, picks: palette::Picks| {
                    let entity = entity.clone();
                    menu.item(PopupMenuItem::new(t!(label)).on_click(move |_, window, cx| {
                        _ = entity.update(cx, |this, cx| this.open_palette(picks, window, cx));
                    }))
                };
                let item = |menu: PopupMenu, label: &'static str, item: Item| {
                    let entity = entity.clone();
                    menu.item(PopupMenuItem::new(t!(label)).on_click(move |_, window, cx| {
                        _ = entity.update(cx, |this, cx| this.edit_item(0, item.clone(), None, window, cx));
                    }))
                };
                let custom = Item::Custom { title: String::new(), text: String::new(), theme_id: None, advance: None };
                // A default name, in the language showing; the operator's own text from then on.
                let label = t!("Service starts in").into();
                let countdown = Item::Countdown { label, minutes: 5, until: None, theme_id: None };
                let menu = pick(menu, tk!("Song…"), palette::Picks::AddSong);
                let menu = pick(menu, tk!("Bible passage…"), palette::Picks::AddPassage);
                let media = entity.clone();
                let menu = menu.item(PopupMenuItem::new(t!("Media…")).on_click(move |_, window, cx| {
                    _ = media.update(cx, |this, cx| this.add_media(window, cx));
                }));
                let menu = menu.separator();
                let entity = entity.clone();
                item(item(menu, tk!("Custom slide…"), custom), tk!("Countdown…"), countdown).separator().item(
                    PopupMenuItem::new(t!("Heading…")).on_click(move |_, window, cx| {
                        _ = entity.update(cx, |this, cx| this.new_header(window, cx));
                    }),
                )
            });
        let title = if self.renaming {
            div()
                .flex_1()
                // Esc puts the old name back (the field passes Esc on).
                .on_action(cx.listener(|this, _: &Escape, window, cx| {
                    this.finish_rename(false, window, cx);
                    this.focus_list(window, cx);
                }))
                .child(parts::field(&self.service_name, t!("Service name"), parts::NORMAL).w_full())
                .into_any_element()
        } else {
            div().flex_1().min_w_0().flex().child(switch).into_any_element()
        };

        let selected = self.sel_ix();
        let rows = self.service.len();
        let numbers = item_numbers(&self.service);
        let count = numbers.iter().flatten().count();
        let open = self.services.iter().find(|s| Some(s.0) == self.service_id);
        let start = open.and_then(|s| s.3);
        let lengths = planned_lengths(&self.service);
        // Row times only once some item has a length: before that every row reads the start time.
        let starts = start.filter(|_| lengths.iter().any(Option::is_some)).map(|start| planned_starts(start, &lengths));
        let date = open.and_then(|s| s.2.as_deref()).map(|d| date_label(d, &today_iso()));
        let items = match count {
            1 => t!("1 item"),
            n => t!("%{count} items", count = n),
        };
        let pace = self.service_pace();
        let total: u32 = lengths.iter().flatten().sum();
        let (times, total) = match start.filter(|_| total > 0) {
            Some(start) => (format!("{}–{}", time_label(start), time_label(start + total)), t!("%{n} min", n = total).into()),
            None => (run_label(start, total), String::new()),
        };
        let run = {
            let width = |text: &str, what| typed_width(text, what, window, cx);
            let pace = pace.map_or(0., |behind| width(&pace_label(behind), Type::Label) + 8.);
            let parts = [(1, times), (2, total), (0, date.unwrap_or_default()), (3, items.into())];
            run_line(&parts, self.row_room(false, cx) - pace, |line| width(line, Type::Small) + 1.)
        };
        let shared = ServiceRows {
            selected,
            live: self.seen(cx),
            up_next: self.marked_up_next(),
            resume: self.ix_of(self.service_resume),
            numbers,
            count,
            starts: (0..rows).map(|ix| timing_label(starts.as_ref().map(|s| s[ix]), None)).collect(),
            lengths: lengths.iter().map(|&length| timing_label(None, length)).collect(),
            themes: self.prefs.read(cx).themes.clone(),
            alike: alike(&self.service),
            small,
        };
        if std::mem::replace(&mut self.service_rows_small, small) != small {
            self.service_rows.remeasure();
        }
        if self.service_rows.item_count() != rows {
            self.reset_service_rows();
        }
        let new = std::mem::take(&mut self.service_rows_new);
        if let Some(ix) = self.service_reveal.take() {
            self.service_reveal = reveal_row(&self.service_rows, ix, new, &self.panes.library, cx);
        }
        let theme = cx.theme();

        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .pl(px(LIST_PAD + ROW_PAD))
                    .pr(px(LIST_PAD + 3.))
                    .min_h(scaled(parts::NORMAL))
                    .child(title)
                    .child(more)
                    .child(add),
            )
            .child(
                div().px(px(LIST_PAD + ROW_PAD - 8.)).pb_1().child(
                    Button::new("service-run")
                        .ghost()
                        .h_auto()
                        .w_full()
                        .px_2()
                        .py(px(2.))
                        .rounded(parts::TIGHT)
                        .tooltip(t!("Planned times. Click to set the start time"))
                        .on_click(cx.listener(|this, _, window, cx| this.choose_start(window, cx)))
                        .child(
                            watched(h_flex())
                                .w_full()
                                .flex_wrap()
                                .gap_2()
                                .typed(Type::Small)
                                .text_color(crate::look::secondary(false, cx))
                                .child(div().flex_grow(1.).flex_shrink_0().max_w_full().truncate().child(run))
                                .when_some(pace, |d, behind| {
                                    let color = if behind > 0 { theme.warning } else { crate::look::secondary(false, cx) };
                                    d.child(div().flex_none().typed(Type::Label).text_color(color).child(pace_label(behind)))
                                }),
                        ),
                ),
            )
            .child(if self.service.is_empty() {
                div()
                    .flex_1()
                    .min_h_0()
                    .px(px(LIST_PAD + ROW_PAD))
                    .child(
                        div().py_2().typed(Type::Body).text_color(crate::look::secondary(false, cx)).child(t!(
                            "Add songs, passages, custom slides, countdowns and headers with +. Or \
                             right-click a song or verse, or press Add to service above its slides."
                        )),
                    )
                    .into_any_element()
            } else {
                let shared = Rc::new(shared);
                let rows = cx.processor(move |this, ix, window, cx| this.render_service_row(ix, &shared, window, cx));
                v_flex()
                    .id("service-list")
                    .role(Role::List)
                    .aria_label(t!("Service order"))
                    .relative()
                    .rounded(px(parts::RADIUS))
                    .flex_1()
                    .min_h_0()
                    // Beside an open editor a click here leaves the keys to the panel, away from the slides.
                    .when(!self.editing(), |d| d.track_focus(&self.service_focus))
                    .key_context(ROWS)
                    .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.select_beside(1, cx)))
                    .on_action(cx.listener(|this, _: &SelectPrev, _, cx| this.select_beside(-1, cx)))
                    .on_any_mouse_down(cx.listener(|this, _, window, cx| {
                        this.focus_list(window, cx);
                        window.prevent_default();
                    }))
                    .children(frame::rows_ring(&self.service_focus, window, cx))
                    .child(list(self.service_rows.clone(), rows).flex_1().px(px(LIST_PAD)))
                    .into_any_element()
            })
            .child(
                div().flex_none().p(px(LIST_PAD)).pt_1().child(
                    Button::new("service-search")
                        .ghost()
                        .h(scaled(parts::LARGE))
                        .w_full()
                        .px(px(ROW_PAD))
                        .rounded(px(parts::RADIUS))
                        .accessibility_label(t!("Search"))
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_palette(window, cx)))
                        .child(
                            h_flex()
                                .w_full()
                                .gap_2()
                                .text_color(crate::look::secondary(false, cx))
                                .child(Icon::new(IconName::Search).small())
                                .child(div().flex_1().min_w_0().typed(Type::Body).truncate().child(t!("Search")))
                                .child(parts::key_cap(key_label("secondary-k"), cx)),
                        ),
                ),
            )
    }

    fn render_service_row(&mut self, ix: usize, shared: &ServiceRows, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(e) = self.service.get(ix) else { return div().into_any_element() };
        let (rows, entity, theme) = (self.service.len(), cx.entity().downgrade(), cx.theme());
        let id = e.id;
        let header = !e.item.is_presentable();
        let unknown = matches!(e.item, Item::Unknown(_));
        let is_sel = Some(ix) == shared.selected;
        let tally = (Some(id) == self.live_item).then_some(shared.live);
        let is_loaded = Some(id) == self.loaded_item;
        let is_next = Some(ix) == shared.up_next;
        // Done: before the resume point. What is on screen, or comes back with Esc, stays bright.
        let done = shared.resume.is_some_and(|r| ix < r) && tally.is_none();
        // Spoken as a list, so each part is a whole phrase of its own.
        let states = [
            (is_loaded, tk!("loaded")),
            (is_next, tk!("up next")),
            (done, tk!("done")),
        ];
        let mut label = match shared.numbers[ix] {
            Some(n) => {
                let place = t!("%{n} of %{count}", n = n, count = shared.count).into_owned();
                vec![place, e.label.to_string(), e.detail.to_string()]
            }
            None => vec![t!("Header").into_owned(), e.label.to_string()],
        };
        label.extend(tally.map(Tally::spoken));
        label.extend(states.iter().filter(|s| s.0).map(|&(_, state)| t!(state).into_owned()));
        label.extend((!e.available).then(|| t!("unavailable").into_owned()));
        label.extend((!e.note.is_empty()).then(|| t!("note: %{note}", note = e.note).into_owned()));
        let band = (!e.band_note.is_empty()).then(|| t!("For the band: %{note}", note = e.band_note).into_owned());
        label.extend(band.clone());
        let notes = [Some(e.note.clone()).filter(|n| !n.is_empty()), band].into_iter().flatten().collect::<Vec<_>>().join("\n");
        let (choices, missing) = arrangements::song_item_choices(e, &shared.themes);
        label.extend(choices.iter().cloned());
        let problem = if e.available { missing } else { Some(e.detail.to_string()) };
        let (start, length) = (&shared.starts[ix], &shared.lengths[ix]);
        let timing = [start, length].into_iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
        label.extend((!timing.is_empty()).then(|| t!("planned %{timing}", timing = timing).into_owned()));
        // The row has the title alone; the rest of what the item says is here.
        let tip = {
            let about = [e.detail.to_string()].into_iter().chain(choices).chain([timing.clone()]).filter(|s| !s.is_empty());
            let about = std::iter::once(e.label.to_string()).chain(about).collect::<Vec<_>>().join("\n");
            SharedString::from(if notes.is_empty() { about } else { format!("{about}\n\n{notes}") })
        };
        let icon = match e.item {
            Item::Song { .. } => IconName::Music,
            Item::Passage { .. } => IconName::BookOpen,
            Item::Custom { .. } => IconName::StickyNote,
            Item::Countdown { .. } => IconName::Timer,
            Item::Header { .. } => IconName::Heading,
            Item::Media { .. } => IconName::Images,
            Item::Unknown(_) => IconName::CircleAlert,
        };
        let note = (!notes.is_empty()).then(|| Icon::new(IconName::MessageSquareText).small().flex_none());
        let menu = {
            let (entity, edit) = (entity.clone(), edit_label(e));
            let options = match e.item {
                Item::Song { .. } => e.available,
                Item::Passage { .. } | Item::Media { .. } => true,
                _ => false,
            };
            move |menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>| {
                _ = entity.update(cx, |this, cx| {
                    this.service_sel = Some(id);
                    cx.notify();
                });
                type Act = fn(&mut Operator, i64, &mut Window, &mut Context<Operator>);
                type Key = Option<Box<dyn Action>>;
                let keyed = |menu: PopupMenu, label: &'static str, enabled: bool, key: Key, act: Act| {
                    let entity = entity.clone();
                    let item = PopupMenuItem::new(t!(label)).disabled(!enabled).on_click(move |_, window, cx| {
                        _ = entity.update(cx, |this, cx| act(this, id, window, cx));
                    });
                    // The action only shows its key: the click handler runs instead of it.
                    menu.item(match key {
                        Some(key) => item.action(key),
                        None => item,
                    })
                };
                let item = |menu, label, enabled, act| keyed(menu, label, enabled, None, act);
                let menu = if header {
                    menu
                } else {
                    keyed(menu, tk!("Open"), true, Some(Box::new(LoadItem)), |this, id, window, cx| {
                        if let Some(ix) = this.ix_of(Some(id)) {
                            this.load_entry(ix, window, cx);
                        }
                    })
                };
                let menu = match edit {
                    Some(edit) => item(menu, edit, true, |this, id, window, cx| this.edit_service_item(id, window, cx)),
                    None => menu,
                };
                let menu = item(menu, tk!("Replace with…"), true, |this, id, window, cx| this.open_palette(palette::Picks::Replace(id), window, cx));
                let menu = if options {
                    item(menu, tk!("Change for this service only…"), true, |this, id, window, cx| this.edit_entry(id, window, cx))
                } else {
                    menu
                };
                // An unknown item is written back as it was read, so a note on it wouldn't be saved.
                let menu = item(menu, tk!("Note…"), !unknown, |this, id, window, cx| {
                    this.edit_note(id, window, cx)
                });
                let menu = if header {
                    menu
                } else {
                    item(menu, tk!("Length…"), !unknown, |this, id, window, cx| this.edit_length(id, window, cx))
                };
                let menu = arrangements::arrangement_menu(menu, &entity, id, window, cx);
                let menu = item(menu.separator(), tk!("Move to top"), ix > 0, |this, id, window, cx| {
                    this.move_item_to(id, 0, window, cx)
                });
                let up: Key = Some(Box::new(MoveItemUp));
                let menu = keyed(menu, tk!("Move up"), ix > 0, up, |this, id, window, cx| {
                    this.shift_item(id, -1, window, cx)
                });
                let down: Key = Some(Box::new(MoveItemDown));
                let menu = keyed(menu, tk!("Move down"), ix + 1 < rows, down, |this, id, window, cx| {
                    this.shift_item(id, 1, window, cx)
                });
                let menu = item(menu, tk!("Move to bottom"), ix + 1 < rows, |this, id, window, cx| {
                    this.move_item_to(id, usize::MAX, window, cx)
                });
                let remove: Key = Some(Box::new(RemoveItem));
                keyed(menu.separator(), tk!("Remove from service"), true, remove, |this, id, window, cx| {
                    this.service_sel = Some(id);
                    this.remove_item(window, cx);
                })
            }
        };
        let key = ("service-item", id as u64);
        let quiet = crate::look::secondary(is_sel, cx);
        let small = shared.small;
        let time = if start.is_empty() { length.as_str() } else { digits(start) }.to_string();
        let title_type = if done || !e.available { Type::Body } else { Type::Name };
        let other = (shared.alike[ix] && !header).then(|| e.detail.clone());
        let tag = match (tally, is_loaded, is_next) {
            (Some(tally), ..) => Some((tally.name(), tally.kind(), if tally == Tally::Live { IconName::MonitorPlay } else { IconName::EyeOff })),
            (_, true, _) => Some((tk!("OPEN"), parts::Tag::Strong, IconName::Check)),
            (.., true) => Some((tk!("UP NEXT"), parts::Tag::Quiet, IconName::ArrowRight)),
            _ => None,
        };
        let text = (tag.is_none() && !e.available).then(|| e.detail.clone());
        let gap = if small { 8. } else { 12. };
        const NUMBER_GAP: f32 = 6.;
        // As wide as the longest, so the rows' icons stand in a line; and what it takes with its space.
        let number = shared.numbers[ix].map(|n| {
            let width = typed_width(&"0".repeat(shared.count.to_string().len()), Type::Small, window, cx) + 1.;
            (n, width + NUMBER_GAP, width)
        });
        let width = |text: &str, what| {
            if text.is_empty() { 0. } else { typed_width(text, what, window, cx) + gap }
        };
        let plain = |text: &str| width(text, Type::Small);
        let mut whole_tag = true;
        let (mut shown, mut other_w) = (Beside { text: 0., time: tally.is_none() && !time.is_empty(), note: true }, 0.);
        let mut seen = true;
        if other.is_some() || tag.is_some() || text.is_some() || is_sel {
            const LEAST: f32 = 44.;
            let icon = |shown: bool| if shown { 16. + gap } else { 0. };
            let mark = 16. * f32::from(scaled_px(1., cx)) + gap;
            let fixed = number.as_ref().map_or(0., |n| n.1) + mark + icon(problem.is_some());
            let title = typed_width(&e.label, title_type, window, cx) + 1.;
            let word = tag.as_ref().map_or(0., |tag| width(&t!(tag.0), Type::Tag) + 14.);
            seen = self.sees_dots(key, is_sel, self.row_room(true, cx) < fixed + title + word, window);
            let room = self.row_room(seen && self.has_dots(key, is_sel), cx) - fixed - title;
            let (time, note) = (plain(&time), icon(note.is_some()));
            let whole = other.as_ref().map_or(0., |other| plain(other));
            // The title is the last to give way: before it, the tag's word becomes a sign, but for LIVE.
            whole_tag = tally == Some(Tally::Live) || room - word - whole.min(LEAST) - if is_next { time } else { 0. } >= 0.;
            let sign = f32::from(scaled_px(parts::TAG_ICON_W, cx)) + gap;
            let tag = if tag.is_none() { 0. } else if whole_tag { word } else { sign };
            let room = room - tag;
            if tally.is_none() && (tag > 0. || text.is_some()) {
                let text = text.as_ref().map_or(0., |text| plain(text));
                shown = beside_title(room - whole.min(LEAST), text, time, note, is_next);
            }
            let beside = shown.text + if shown.time { time } else { 0. } + if shown.note { note } else { 0. };
            other_w = whole.min((room - beside).max(LEAST)) - gap;
        }
        let quietly = |text: SharedString| div().flex_none().typed(Type::Small).text_color(quiet).child(text);
        let row = parts::list_row(watched(h_flex()).id(key), is_sel, cx)
            .aria_position_in_set(ix + 1)
            .aria_size_of_set(rows)
            .aria_label(label.join(", "))
            .when(!self.row_menu_open(), |d| d.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx)))
            .map(|d| match header {
                true => d
                    .py(px(if small { 2. } else { 4. }))
                    .gap_2()
                    .typed(Type::Small)
                    .text_color(quiet)
                    .child(div().min_w_0().typed(Type::Label).truncate().child(e.label.clone()))
                    .children(note)
                    .when(!time.is_empty(), |d| d.child(quietly(time.into()).ml_auto())),
                false => d
                    .h(scaled(if small { SMALL_ROW_H } else { ROW_H }))
                    .gap(px(gap))
                    .children(number.map(|(n, _, width)| {
                        let number = quietly(n.to_string().into()).w(px(width)).text_right().font_features(TABULAR.clone());
                        number.mr(px(NUMBER_GAP - gap))
                    }))
                    .child(
                        Icon::new(icon)
                            .flex_none()
                            .when(done || !e.available, |icon| icon.text_color(quiet)),
                    )
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(gap))
                            .child(
                                div()
                                    .min_w_0()
                                    .typed(title_type)
                                    .when(done || !e.available, |d| d.text_color(quiet))
                                    .truncate()
                                    .child(e.label.clone()),
                            )
                            .children(other.map(|other| quietly(other).w(px(other_w)).truncate())),
                    )
                    .children(note.filter(|_| shown.note).map(|note| note.text_color(quiet)))
                    .children(problem.is_some().then(|| Icon::new(IconName::CircleAlert).small().flex_none().text_color(theme.warning)))
                    .children(tag.map(|(word, kind, icon)| match whole_tag {
                        true => parts::tag(t!(word), kind, cx),
                        false => parts::tag_icon(icon, kind, cx),
                    }))
                    .children(text.filter(|_| shown.text > 0.).map(|text| quietly(text).max_w(px(shown.text - gap)).truncate()))
                    .when(shown.time, |d| d.child(quietly(time.into()))),
            })
            // One click selects, a double click loads (renames a header): a click
            // never changes what the next press shows.
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.focus_list(window, cx);
                this.service_sel = Some(id);
                if event.click_count() > 1 && header {
                    this.rename_header(id, window, cx);
                } else if event.click_count() > 1 {
                    this.load_entry(ix, window, cx);
                }
                cx.notify();
            }))
            .on_drag(DraggedItem { id, ix, label: e.label.clone() }, |drag, _, _, cx| {
                cx.new(|_| drag.clone())
            })
            // The thick edge shows where it lands: below this row coming from above, else above.
            .drag_over::<DraggedItem>(move |style, drag, _, cx| {
                let style = style.rounded(px(0.)).border_0().border_color(cx.theme().drag_border);
                match drag.ix.cmp(&ix) {
                    Ordering::Less => style.border_b_2(),
                    Ordering::Greater => style.border_t_2(),
                    Ordering::Equal => style,
                }
            })
            .on_drop(cx.listener(move |this, drag: &DraggedItem, window, cx| {
                this.move_item_to(drag.id, ix, window, cx)
            }));
        let row = self.with_menu(row, (key, e.label.clone()), (is_sel, seen), None, menu, cx);
        // A list row is laid out on its own: as wide as the list. A header has more room above than below.
        div().w_full().when(header, |d| d.pt(px(if small { 7. } else { 9. }))).child(row).into_any_element()
    }

    /// The notes on an item, and what the stage shows with it.
    pub(super) fn render_asides(&self, ed: &ItemEditor, cx: &mut Context<Self>) -> Div {
        let note = |label: &'static str, hint: &'static str, state: &Entity<InputState>| {
            parts::labeled(t!(label), parts::field(state, t!(label), parts::LARGE).w_full()).child(songs::hint(t!(hint), cx))
        };
        let chosen = ed.stage_layout.clone();
        let current = stage::item_layouts().filter(|l| l.0.is_none() || l.0 == chosen.as_deref()).last().map_or("", |l| l.1);
        let entity = cx.entity().downgrade();
        let layouts = parts::picker("item-stage-layout", t!("Stage layout"), t!(current), parts::LARGE, cx).w_full().dropdown_menu(
            move |menu, _, _| {
                stage::item_layouts().fold(menu, |menu, (key, label)| {
                    let entity = entity.clone();
                    menu.item(PopupMenuItem::new(t!(label)).checked(label == current).on_click(move |_, _, cx| {
                        _ = entity.update(cx, |this, cx| {
                            if let Some(ed) = &mut this.item_editor {
                                ed.stage_layout = key.map(Into::into);
                            }
                            cx.notify();
                        });
                    }))
                })
            },
        );
        v_flex()
            .gap_3()
            .child(songs::pair(
                note(tk!("Note"), tk!("Only you see it, beside the item in the service list"), &ed.note),
                note(tk!("Note for the band"), tk!("The stage display shows it with this item"), &ed.band_note),
            ))
            .child(parts::labeled(t!("Stage layout"), layouts).max_w(scaled(300.)))
    }

    pub(super) fn render_item_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(ed) = &self.item_editor else { return div() };
        if !ed.edits_slides() {
            return self.render_item_options(window, cx);
        }
        let item = ed.value(cx);
        let countdown = matches!(item, Item::Countdown { .. });
        let error = ed.error(cx);
        let prefs = self.prefs.read(cx).clone();
        let slides = if error.is_some() { vec![] } else { item_slides(&item) };

        let card = size(px(PREVIEW_W), px(PREVIEW_W / self.output_aspect(cx)));
        let slide_theme = theme::pick(&prefs.themes, &[item_theme(&item), prefs.song_theme]);
        let cards: Vec<_> = slides
            .iter()
            .map(|s| {
                let theme = slide_theme.clone();
                (SharedString::default(), Live { text: s.text.clone(), caption: s.caption.clone(), theme, ..Live::default() })
            })
            .collect();

        let own = own_theme(item_theme(&item), &prefs.themes);
        let small = self.center_w(window, cx) < f32::from(scaled_px(520., cx)).into();
        let default_label = t!("Same as songs (%{theme})", theme = theme::pick(&prefs.themes, &[prefs.song_theme]).name).into_owned();
        let theme_label = if own.is_some() { slide_theme.name.clone() } else { default_label.clone() };
        let choices: Vec<(Option<i64>, SharedString)> = std::iter::once((None, default_label.into()))
            .chain(prefs.themes.iter().map(|t| (Some(t.id), t.name.clone().into())))
            .collect();
        let entity = cx.entity().downgrade();
        let theme_select = parts::picker("item-theme", t!("Theme"), theme_label, parts::LARGE, cx)
            .w_full()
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

        let advance = ed.advance;
        let entity = cx.entity().downgrade();
        let advance_select = parts::picker("item-advance", t!("Change slides"), media::advance_label(advance), parts::LARGE, cx)
            .w_full()
            .dropdown_menu(move |menu, _, _| {
                std::iter::once(None).chain(media::ADVANCE.map(Some)).fold(menu, |menu, choice| {
                    let entity = entity.clone();
                    menu.item(PopupMenuItem::new(media::advance_label(choice)).checked(advance == choice).on_click(move |_, _, cx| {
                        _ = entity.update(cx, |this, cx| {
                            if let Some(ed) = &mut this.item_editor {
                                ed.advance = choice;
                            }
                            cx.notify();
                        });
                    }))
                })
            });

        let asides = self.render_asides(ed, cx);
        let labeled = |label: &'static str, hint: &'static str, input: AnyElement| {
            parts::labeled(t!(label), input).when(!hint.is_empty(), |d| {
                d.child(songs::hint(t!(hint), cx))
            })
        };
        let entry = |label: &'static str, hint: &'static str, state: &Entity<InputState>| {
            labeled(label, hint, parts::field(state, t!(label), parts::LARGE).w_full().into_any_element())
        };
        let heading = match (ed.id == 0, countdown) {
            (true, false) => t!("New custom slide"),
            (false, false) => t!("Edit custom slide"),
            (true, true) => t!("New countdown"),
            (false, true) => t!("Edit countdown"),
        };
        let form = if countdown {
            let mode = parts::segmented(
                "countdown-to",
                t!("Count down"),
                &[t!("For|countdown length"), t!("Until")],
                usize::from(ed.until),
                cx.listener(|this, ix: &usize, window, cx| {
                    if let Some(ed) = &mut this.item_editor {
                        ed.until = *ix == 1;
                        match ed.until {
                            true => ed.time.update(cx, |s, cx| s.focus(window, cx)),
                            false => ed.minutes.update(cx, |s, cx| s.focus(window, cx)),
                        }
                    }
                    cx.notify();
                }),
                cx,
            );
            let mode = h_flex().h(scaled(parts::LARGE)).child(mode);
            let length = if ed.until {
                let field = parts::time(&ed.time, t!("Time of day"), parts::LARGE).w_full();
                labeled(tk!("Time of day"), "", field.into_any_element())
            } else {
                let field = parts::number(&ed.minutes, t!("Minutes"), parts::LARGE).w_full();
                labeled(tk!("Minutes"), "", field.into_any_element())
            };
            let hint = match ed.until {
                true => t!("The clock starts when you show the slide. Once the time has passed it shows 0:00."),
                false => t!("The clock starts when you show the slide, and stops at 0:00."),
            };
            v_flex()
                .gap_3()
                .child(entry(tk!("Text beside the clock"), "", &ed.title))
                .child(
                    h_flex()
                        .flex_wrap()
                        .items_start()
                        .gap_3()
                        .child(labeled(tk!("Count down"), "", mode.into_any_element()))
                        .child(v_flex().w(scaled(140.)).gap_1().child(length).when_some(error, |d, error| {
                            d.child(dialog::problem(t!(error).into()))
                        }))
                        .child(div().w(scaled(200.)).child(labeled(tk!("Theme"), "", theme_select.into_any_element()))),
                )
                .child(songs::hint(hint, cx))
                .child(asides)
        } else {
            v_flex()
                .gap_3()
                .child(entry(tk!("Name"), tk!("Only shown in the service list"), &ed.title))
                .child(
                    v_flex()
                        .flex_1()
                        .gap_2()
                        .child(
                            h_flex()
                                .gap_2()
                                .px_2()
                                .child(div().flex_1().min_w_0().typed(Type::Label).child(words(t!("Text"))))
                                .child(
                                    parts::chip(Button::new("split"), false)
                                        .label(t!("Split into slides"))
                                        .tooltip(t!("Break text that is too long for one slide: at each line, and after a sentence"))
                                        .on_click(cx.listener(|this, _, window, cx| this.split_item_text(window, cx))),
                                ),
                        )
                        .child(ed.view.follow(&ed.text, parts::text_area(&ed.text, t!("Text"), window, cx).h_full(), songs::TYPING_H).flex_1())
                        .child(songs::hint(t!("Blank line starts a slide · leave empty to show just the theme's image or video"), cx)),
                )
                // "Song default:" and the theme's name.
                .child(songs::pair_of(
                    220.,
                    labeled(tk!("Theme"), "", theme_select.into_any_element()),
                    labeled(tk!("Change slides"), "", advance_select.into_any_element()),
                ))
                .child(asides)
        };

        let preview = preview_column("item-preview", card, cards, &[], cx);
        let (narrow, form_w) = (ed.narrow.clone(), scaled_px(320., cx));
        let body = editor_body("item-body", narrow.get(), small, &ed.view, form, Some(preview));
        let header = editor_header(heading, None, small, None, error.is_none(), cx);
        let measure = canvas(
            move |bounds, window, _| {
                let now = bounds.size.width < card.width + form_w;
                if narrow.replace(now) != now {
                    window.on_next_frame(|window, _| window.refresh());
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        div().size_full().relative().child(measure).child(v_flex().size_full().child(header).child(body))
    }
}

/// What a service row has room for beside its title.
#[derive(Debug, PartialEq)]
struct Beside {
    /// As wide as what is wrong with the item may be; 0 leaves it out.
    text: f32,
    time: bool,
    note: bool,
}

/// `room`: what the whole title leaves, less than nothing when it is cut off. The first to go is what is wrong with the
/// item, then the time, then the note's icon; the time of what comes `next` always shows.
fn beside_title(room: f32, text: f32, time: f32, note: f32, next: bool) -> Beside {
    const WORTH_READING: f32 = 50.;
    let left = room - time - note;
    Beside {
        text: if left >= text.min(WORTH_READING) { text.min(left) } else { 0. },
        time: time > 0. && (next || left >= 0.),
        note: room - note - if next { time } else { 0. } >= 0.,
    }
}

/// For each entry, whether another one has its title and is about something else: a passage in two Bibles, two songs
/// of one name.
fn alike(entries: &[Entry]) -> Vec<bool> {
    let mut about: HashMap<&SharedString, HashSet<&SharedString>> = HashMap::new();
    for e in entries.iter().filter(|e| e.item.is_presentable()) {
        about.entry(&e.label).or_default().insert(&e.detail);
    }
    entries.iter().map(|e| about.get(&e.label).is_some_and(|about| about.len() > 1)).collect()
}

/// As many of `parts`, each with its place in the line, as fit in `room`: the last of them goes first, the first never.
fn run_line(parts: &[(usize, String)], room: f32, width: impl Fn(&str) -> f32) -> String {
    let line = |n: usize| {
        let mut shown: Vec<_> = parts[..n].iter().filter(|part| !part.1.is_empty()).collect();
        shown.sort_by_key(|part| part.0);
        shown.into_iter().map(|part| part.1.as_str()).collect::<Vec<_>>().join(" · ")
    };
    (1..=parts.len()).rev().map(line).find(|line| width(line) <= room).unwrap_or_else(|| line(1))
}

pub(super) fn note_line(id: &'static str, note: SharedString, cx: &App) -> impl IntoElement + use<> {
    let line: SharedString = note.split_whitespace().collect::<Vec<_>>().join(" ").into();
    let cut = Rc::new(Cell::new(line != note));
    h_flex()
        .id(id)
        .role(Role::Note)
        .aria_label(t!("note: %{note}", note = note))
        .min_w_0()
        .gap_1()
        .typed(Type::Small)
        .child(Icon::new(IconName::MessageSquareText).xsmall().flex_none().text_color(crate::look::secondary(false, cx)))
        .child(div().relative().flex_1().min_w_0().truncate().child(line.clone()).child(cut_off(line, cut.clone())))
        .tooltip(move |window, cx| match cut.get() {
            true => Tooltip::new(note.clone()).build(window, cx),
            false => cx.new(|_| EmptyView).into(),
        })
}

/// An invisible child that sets `cut` while painting when `text`, in its parent's text style, is
/// wider than the parent: the parent truncates it.
pub(super) fn cut_off(text: SharedString, cut: Rc<Cell<bool>>) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let style = window.text_style();
            let size = style.font_size.to_pixels(window.rem_size());
            let width = window.text_system().shape_line(text.clone(), size, &[style.to_run(text.len())], None).width;
            if width > bounds.size.width + px(0.5) {
                cut.set(true);
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

pub(super) fn edit_label(e: &Entry) -> Option<&'static str> {
    match e.item {
        Item::Song { .. } if e.available => Some(tk!("Edit song")),
        Item::Custom { .. } => Some(tk!("Edit custom slide")),
        Item::Countdown { .. } => Some(tk!("Edit countdown")),
        Item::Header { .. } => Some(tk!("Rename header…")),
        _ => None,
    }
}

fn step_index(from: Option<usize>, delta: isize, presentable: &[bool]) -> Option<usize> {
    let Some(mut ix) = from else { return presentable.iter().position(|&p| p) };
    for _ in 0..delta.unsigned_abs() {
        ix = loop {
            ix = ix.checked_add_signed(delta.signum())?;
            if *presentable.get(ix)? {
                break ix;
            }
        };
    }
    Some(ix)
}

pub(super) fn item_numbers(entries: &[Entry]) -> Vec<Option<usize>> {
    let mut n = 0;
    entries.iter().map(|e| e.item.is_presentable().then(|| { n += 1; n })).collect()
}

fn resume_after_removal(presentable: &[bool], ix: usize) -> Option<usize> {
    presentable.get(..ix)?.iter().rposition(|&p| p)
}

fn order_services(services: &mut [Service], today: &str) {
    let rank = |s: &Service| match s.2.as_deref() {
        Some(date) if date >= today => 0,
        Some(_) => 1,
        None => 2,
    };
    services.sort_by(|a, b| {
        rank(a).cmp(&rank(b)).then_with(|| match rank(a) {
            0 => a.2.cmp(&b.2),
            1 => b.2.cmp(&a.2),
            _ => Ordering::Equal,
        })
    });
}

fn upcoming_instead(remembered: Option<i64>, services: &[Service], today: &str) -> Option<i64> {
    let date = services.iter().find(|s| Some(s.0) == remembered)?.2.as_deref()?;
    if date >= today {
        return None;
    }
    let upcoming = services.iter().filter_map(|s| Some((s.2.as_deref().filter(|d| *d >= today)?, s.0)));
    upcoming.min_by_key(|&(date, _)| date).map(|(_, id)| id)
}

/// Today's date in the user's time zone (std has none), as `yyyy-mm-dd`.
pub(super) fn today_iso() -> String {
    iso_date(local_day())
}

pub(super) fn local_day() -> i64 {
    let now = platform::now();
    ((now + platform::utc_offset(now) as f64) / 86_400.).floor() as i64
}

/// The Gregorian `yyyy-mm-dd` of `days` after 1970-01-01, whatever calendar the user's locale
/// uses (Hinnant's `civil_from_days`).
fn iso_date(days: i64) -> String {
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

pub(super) fn iso_days(date: &str) -> Option<i64> {
    let mut parts = date.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let year = if month <= 2 { year - 1 } else { year };
    let (era, yoe) = (year.div_euclid(400), year.rem_euclid(400));
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    Some(era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468)
}

pub(super) fn date_label(date: &str, today: &str) -> String {
    let Some(days) = iso_days(date) else { return date.to_string() };
    let other_year = date.get(..4) != today.get(..4);
    platform::weekday_date(local_noon(days), other_year, crate::i18n::formatter_locale().as_deref())
}

/// Noon local time on the day `days` after 1970-01-01, in Unix seconds: a moment the time zone
/// can't move to another day.
pub(super) fn local_noon(days: i64) -> f64 {
    let noon = days as f64 * 86_400. + 43_200.;
    noon - platform::utc_offset(noon) as f64
}

fn reinsert<T>(items: &mut Vec<T>, ix: usize, item: T) -> usize {
    let at = ix.min(items.len());
    items.insert(at, item);
    at
}

/// The theme a custom slide or countdown picked; None = the default song theme.
pub(super) fn item_theme(item: &Item) -> Option<i64> {
    match item {
        Item::Custom { theme_id, .. } | Item::Countdown { theme_id, .. } => *theme_id,
        _ => None,
    }
}

pub(super) fn passage_item(ch: &scripture::Chapter) -> Item {
    let r = ch.reference.clone();
    Item::Passage {
        bible_id: ch.bible,
        book: r.book,
        chapter: r.chapter,
        verse_start: r.verse_start,
        verse_end: r.verse_end.or(r.verse_start),
        label: crate::bible::reference_label(&ch.book_name, &r),
        second_bible_id: ch.second.as_ref().map(|s| s.0),
        more: r.more,
    }
}

/// An item's last slide among `slides`: for a passage (`merged`: its verses) the one its verses end on, not its
/// chapter's. 0 with no slides.
fn last_slide(slides: &[SlideItem], merged: Option<&Range<usize>>) -> usize {
    let passage_end = merged.and_then(|verses| {
        let last = verses.end.checked_sub(1)?;
        slides.iter().rposition(|s| s.verses.as_ref().is_some_and(|r| r.contains(&last)))
    });
    passage_end.unwrap_or(slides.len().saturating_sub(1))
}

pub(super) fn built(item: &Item, prefs: &Prefs) -> Built {
    let theme = theme::pick(&prefs.themes, &[item_theme(item), prefs.song_theme]);
    Built { slides: item_slides(item), group: Arc::default(), footer: "".into(), theme }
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
        .map(|text| SlideItem { label: "".into(), text: text.into(), caption: caption.clone(), verses: None, chords: "".into() })
        .collect()
}

/// Custom slide text split at blank lines. Empty text is one slide with only the background.
pub(super) fn custom_slides(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let slides: Vec<String> =
        lines.split(|l| l.trim().is_empty()).filter(|s| !s.is_empty()).map(|s| s.join("\n")).collect();
    if slides.is_empty() { vec![String::new()] } else { slides }
}

fn custom_line(text: &str, ix: usize) -> usize {
    let blank: Vec<bool> = text.lines().map(|l| l.trim().is_empty()).collect();
    (0..blank.len()).filter(|&l| !blank[l] && (l == 0 || blank[l - 1])).nth(ix).unwrap_or(0)
}

/// When `item`, a countdown, reaches 0:00 if it starts now: after its minutes, or at its time of
/// day (0:00 at once if that has passed today; it never rolls over to tomorrow).
pub(super) fn ends_at(item: &Item) -> Option<Instant> {
    let &Item::Countdown { minutes, until, .. } = item else { return None };
    let left = match until {
        Some(until) => left_until(until, local_secs_of_day()),
        None => Duration::from_secs(u64::from(minutes.min(MAX_MINUTES)) * 60),
    };
    Some(Instant::now() + left)
}

/// Time from `now_secs` (seconds into the day) until `until` minutes after midnight; zero once
/// it has passed.
fn left_until(until: u32, now_secs: f64) -> Duration {
    Duration::from_secs_f64((f64::from(until) * 60. - now_secs).max(0.))
}

/// Seconds since local midnight now, in the user's time zone (std has none).
// Uses the offset now: a target across a DST change (2-3 AM) is an hour off.
pub(super) fn local_secs_of_day() -> f64 {
    secs_of_day(platform::now())
}

/// Seconds from local midnight to `now` (Unix seconds).
fn secs_of_day(now: f64) -> f64 {
    (now + platform::utc_offset(now) as f64).rem_euclid(86_400.)
}

pub(super) fn time_label(until: u32) -> String {
    // One reading of the clock, and whole seconds: a second reading is a moment later, which put the
    // time a hair before its minute, and Windows cuts the seconds off ("9:59 AM" for 10:00).
    let now = platform::now();
    let at = (now + f64::from(until) * 60. - secs_of_day(now)).round();
    platform::short_time(at, crate::i18n::formatter_locale().as_deref())
}

fn today_label() -> String {
    full_date(local_day())
}

fn full_date(days: i64) -> String {
    platform::date(local_noon(days), DateStyle::Full, crate::i18n::formatter_locale().as_deref())
}

/// The date of a copy of a service on `date` (days after 1970-01-01): its next weekday after both that day and `today`,
/// a Sunday without a date.
fn next_date(date: Option<i64>, today: i64) -> i64 {
    // 1970-01-04.
    const SUNDAY: i64 = 3;
    let after = date.map_or(today, |date| date.max(today));
    after + 1 + (date.unwrap_or(SUNDAY) - after - 1).rem_euclid(7)
}

/// The name of a copy dated `next`. One that is only a date (as `label` writes it, maybe with " (2)") becomes the new
/// date. A month around `date` is tried: a service is named after the day it was made, not the day it is for.
fn copy_name(name: &str, date: i64, next: i64, label: impl Fn(i64) -> String) -> String {
    let number = |n: &str| n.strip_suffix(')').is_some_and(|n| n.parse::<u32>().is_ok());
    let plain = name.rsplit_once(" (").filter(|(_, n)| number(n)).map_or(name, |(plain, _)| plain);
    match (date - 31..=date + 31).any(|day| label(day) == plain) {
        true => label(next),
        false => t!("%{name} copy", name = name).into(),
    }
}

pub(super) fn unique_name(name: &str, services: &[Service]) -> String {
    let taken = |n: &str| services.iter().any(|s| s.1 == n);
    if !taken(name) {
        return name.to_string();
    }
    (2..).map(|n| format!("{name} ({n})")).find(|n| !taken(n)).unwrap_or_default()
}

fn added_message(service: &str, before: Option<&str>, last: bool) -> String {
    match (before, last) {
        (None, true) => t!("Added to \"%{service}\"", service = service).into(),
        (None, false) => t!("Added to the top of \"%{service}\"", service = service).into(),
        (Some(_), true) => t!("Added to the end of \"%{service}\"", service = service).into(),
        (Some(before), false) => t!("Added to \"%{service}\" after \"%{item}\"", service = service, item = before).into(),
    }
}

fn time_field(minutes: u32, window: &mut Window, cx: &mut Context<TimeFieldState>) -> TimeFieldState {
    let cycle = if twelve_hour() { HourCycle::H12 } else { HourCycle::H23 };
    let mut state = TimeFieldState::new(window, cx).hour_cycle(cycle);
    let at = state.time().with().hour((minutes / 60) as i8).minute((minutes % 60) as i8).build();
    if let Ok(at) = at {
        state.set_time(at, window, cx);
    }
    state
}

/// Each entry's planned length in minutes: none for a header, whose section takes its items' time.
pub(super) fn planned_lengths(entries: &[Entry]) -> Vec<Option<u32>> {
    entries.iter().map(|e| e.planned_minutes.filter(|_| e.item.is_presentable())).collect()
}

/// Each row's planned start in minutes after midnight: `start` plus the lengths before it. An
/// item without a length takes no time, so the times after it assume none.
pub(super) fn planned_starts(start: u32, lengths: &[Option<u32>]) -> Vec<u32> {
    lengths
        .iter()
        .scan(start, |at, minutes| {
            let this = *at;
            *at += minutes.unwrap_or(0);
            Some(this)
        })
        .collect()
}

/// Behind (+) or ahead (-) in whole minutes, nearest: an item planned for `planned` (minutes after
/// midnight) was loaded at `loaded` (seconds into the day). None when it was loaded before the
/// service's `start`: the service hadn't started.
// Compares times of day: a service running past midnight reads wrong after 00:00.
fn pace(start: u32, planned: u32, loaded: f64) -> Option<i64> {
    (loaded >= f64::from(start) * 60.).then(|| ((loaded - f64::from(planned) * 60.) / 60.).round() as i64)
}

pub(super) fn pace_label(behind: i64) -> String {
    match behind {
        0 => t!("On time").into(),
        b if b > 0 => t!("%{n} min behind", n = b).into(),
        b => t!("%{n} min ahead", n = -b).into(),
    }
}

pub(super) fn timing_label(start: Option<u32>, minutes: Option<u32>) -> String {
    let minutes = minutes.map(|m| t!("%{n} min", n = m).into_owned());
    [start.map(time_label), minutes].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// "10:45" of "10:45 AM" or "오전 10:45": the line under the service's name says which half of the day it is.
fn digits(time: &str) -> &str {
    let digit = |c: char| c.is_numeric();
    let end = |at: usize| at + time[at..].chars().next().map_or(0, char::len_utf8);
    time.find(digit).zip(time.rfind(digit)).map_or(time, |(first, last)| &time[first..end(last)])
}

pub(super) fn run_label(start: Option<u32>, total: u32) -> String {
    match (start, total) {
        (Some(start), 0) => t!("Starts %{time}", time = time_label(start)).into(),
        (Some(start), total) => {
            t!("%{start}–%{end} · %{n} min", start = time_label(start), end = time_label(start + total), n = total).into()
        }
        (None, 0) => String::new(),
        (None, total) => t!("%{n} min planned", n = total).into(),
    }
}

fn twelve_hour() -> bool {
    platform::twelve_hour(crate::i18n::formatter_locale().as_deref())
}

fn parse_minutes(text: &str) -> Option<u32> {
    text.trim().parse().ok().filter(|m| (1..=MAX_MINUTES).contains(m))
}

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
    use super::{
        Beside, Entry, Item, added_message, alike, beside_title, digits, run_line, pace, pace_label, planned_lengths, planned_starts, timing_label, clock_text, copy_name, custom_line, custom_slides, iso_date, iso_days, item_numbers, left_until, next_date,
        order_services, parse_minutes, reinsert, resume_after_removal, step_index, unique_name, upcoming_instead,
    };
    use std::time::Duration;

    #[test]
    fn a_removed_songs_item_follows_a_merge() {
        use super::{Cell, HashMap, Item, Rc, Removed, RemovedItem, ServiceItem, Undo};
        let removed = |song| {
            Removed::Item(RemovedItem { service: 1, ix: 0, item: ServiceItem::new(Item::song(song, "Grace".into())), by: None })
        };
        let undo = |song| Undo(Rc::new(Cell::new(Some(removed(song)))));
        let merged = HashMap::from([(7, 3)]);
        for (song, kept) in [(7, 3), (5, 5)] {
            let undo = undo(song);
            undo.songs_merged(&merged);
            assert!(undo.0.take().is_some_and(|mut r| r.items() == removed(kept).items()));
        }
    }

    #[test]
    fn service_names_are_unique() {
        let services = |names: &[&str]| names.iter().map(|n| (1, n.to_string(), None, None)).collect::<Vec<_>>();
        assert_eq!(unique_name("Sunday", &services(&[])), "Sunday");
        assert_eq!(unique_name("Sunday", &services(&["Sunday copy", "sunday"])), "Sunday");
        assert_eq!(unique_name("Sunday", &services(&["Sunday"])), "Sunday (2)");
        assert_eq!(unique_name("Sunday", &services(&["Sunday (2)", "Sunday"])), "Sunday (3)");
        assert_eq!(unique_name("Sunday", &services(&["Sunday", "Sunday (3)"])), "Sunday (2)");
        assert_eq!(unique_name("Sunday copy", &services(&["Sunday", "Sunday copy"])), "Sunday copy (2)");
    }

    #[test]
    fn added_message_says_where_it_went() {
        assert_eq!(added_message("Sunday", None, true), "Added to \"Sunday\"");
        assert_eq!(added_message("Sunday", None, false), "Added to the top of \"Sunday\"");
        assert_eq!(added_message("Sunday", Some("Oceans"), true), "Added to the end of \"Sunday\"");
        assert_eq!(added_message("Sunday", Some("Oceans"), false), "Added to \"Sunday\" after \"Oceans\"");
    }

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
        assert_eq!(left_until(ten, 9. * 3600. + 55. * 60. + 30.), Duration::from_secs(270));
        assert_eq!(clock_text(left_until(ten, 9. * 3600. + 55. * 60. + 30.)), "4:30");
        assert_eq!(left_until(ten, 10. * 3600.), Duration::ZERO);
        // Past it: 0:00, not tomorrow's 10:00.
        assert_eq!(left_until(ten, 10. * 3600. + 1.), Duration::ZERO);
        assert_eq!(left_until(ten, 23. * 3600.), Duration::ZERO);
        assert_eq!(clock_text(left_until(23 * 60 + 59, 0.)), "1439:00");
    }

    #[test]
    fn items_step_from_the_resume_point() {
        let three = [true; 3];
        assert_eq!(step_index(None, 1, &three), Some(0));
        assert_eq!(step_index(None, -1, &three), Some(0));
        assert_eq!(step_index(Some(1), 1, &three), Some(2));
        assert_eq!(step_index(Some(1), -1, &three), Some(0));
        assert_eq!(step_index(Some(2), 1, &three), None);
        assert_eq!(step_index(Some(0), -1, &three), None);
        assert_eq!(step_index(None, 1, &[]), None);
    }

    #[test]
    fn stepping_passes_over_headers() {
        // Worship: a b | Word: c | Response:
        let list = [false, true, true, false, true, false];
        assert_eq!(step_index(None, 1, &list), Some(1));
        assert_eq!(step_index(Some(2), 1, &list), Some(4));
        assert_eq!(step_index(Some(4), -1, &list), Some(2));
        assert_eq!(step_index(Some(1), 2, &list), Some(4));
        assert_eq!(step_index(Some(1), -1, &list), None);
        assert_eq!(step_index(Some(4), 1, &list), None);
        assert_eq!(step_index(None, 1, &[false, false]), None);
    }

    #[test]
    fn a_rows_title_keeps_its_room() {
        let beside = |text, time, note| Beside { text, time, note };
        assert_eq!(beside_title(200., 60., 50., 0., false), beside(60., true, true));
        assert_eq!(beside_title(105., 80., 50., 0., false), beside(55., true, true));
        // What is wrong goes, then the time, then the note's icon.
        assert_eq!(beside_title(80., 80., 50., 26., false), beside(0., true, true));
        assert_eq!(beside_title(60., 80., 50., 26., false), beside(0., false, true));
        assert_eq!(beside_title(10., 80., 50., 26., false), beside(0., false, false));
        assert_eq!(beside_title(-90., 0., 50., 26., true), beside(0., true, false));
        assert_eq!(beside_title(60., 0., 50., 26., true), beside(0., true, false));
        assert_eq!(beside_title(80., 0., 0., 26., true), beside(0., false, true));
    }

    #[test]
    fn the_line_under_the_services_name_keeps_the_times_to_the_last() {
        let parts = [(1, "9:55–11:00".to_string()), (2, "65 min".into()), (0, "Sun".into()), (3, "9 items".into())];
        let line = |room| run_line(&parts, room, |line| line.chars().count() as f32);
        assert_eq!(line(99.), "Sun · 9:55–11:00 · 65 min · 9 items");
        assert_eq!(line(30.), "Sun · 9:55–11:00 · 65 min");
        assert_eq!(line(20.), "9:55–11:00 · 65 min");
        assert_eq!(line(12.), "9:55–11:00");
        assert_eq!(line(3.), "9:55–11:00");
    }

    #[test]
    fn titles_alike_only_about_different_things() {
        let entry = |label: &'static str, detail: &'static str| Entry {
            id: 1,
            item: Item::song(1, label.into()),
            label: label.into(),
            detail: detail.into(),
            available: true,
            note: "".into(),
            arrangements: vec![],
            translated: false,
            planned_minutes: None,
            band_note: "".into(),
            stage_layout: None,
        };
        let entries = [entry("Holy", "Heber"), entry("Grace", "Newton"), entry("Holy", "Smith"), entry("Grace", "Newton")];
        assert_eq!(alike(&entries), [true, false, true, false]);
    }

    #[test]
    fn numbers_count_only_items() {
        let entry = |item: Item| Entry {
            id: 1,
            item,
            label: "".into(),
            detail: "".into(),
            available: true,
            note: String::new(),
            arrangements: vec![],
            translated: false,
            planned_minutes: None,
            band_note: String::new(),
            stage_layout: None,
        };
        let header = || entry(Item::Header { title: "Word".into() });
        let custom = || entry(Item::Custom { title: String::new(), text: String::new(), theme_id: None, advance: None });
        let entries = [header(), custom(), custom(), header(), custom(), entry(Item::Unknown(String::new()))];
        assert_eq!(item_numbers(&entries), [None, Some(1), Some(2), None, Some(3), Some(4)]);
    }

    #[test]
    fn removing_the_resume_point_goes_on_to_the_item_that_followed() {
        // a b c d with b (index 1) loaded; b is removed: `]` loads c.
        let after = [true; 3];
        let resume = resume_after_removal(&after, 1);
        assert_eq!(resume, Some(0));
        assert_eq!(step_index(resume, 1, &after), Some(1));
        assert_eq!(resume_after_removal(&after, 0), None);
        assert_eq!(step_index(None, 1, &after), Some(0));
        assert_eq!(step_index(Some(2), 1, &after), None);
        // a | Word: b removed: the resume point is a, never the header; `]` loads what followed b.
        let after = [true, false, true];
        assert_eq!(resume_after_removal(&after, 2), Some(0));
        assert_eq!(step_index(Some(0), 1, &after), Some(2));
        assert_eq!(resume_after_removal(&[false, true], 1), None);
    }

    #[test]
    fn a_copy_is_for_the_next_same_weekday() {
        let next = |date: Option<&str>, today: &str| iso_date(next_date(date.map(|d| iso_days(d).unwrap()), iso_days(today).unwrap()));
        assert_eq!(next(Some("2026-12-13"), "2026-12-16"), "2026-12-20");
        assert_eq!(next(Some("2026-12-13"), "2026-12-13"), "2026-12-20");
        assert_eq!(next(Some("2026-12-27"), "2026-12-16"), "2027-01-03");
        assert_eq!(next(Some("2026-09-06"), "2026-12-20"), "2026-12-27");
        assert_eq!(next(Some("2026-12-09"), "2026-12-13"), "2026-12-16");
        assert_eq!(next(None, "2026-12-16"), "2026-12-20");
        assert_eq!(next(None, "2026-12-20"), "2026-12-27");
    }

    #[test]
    fn a_copy_of_a_date_is_named_after_the_new_date() {
        let name = |name: &str| {
            let (date, next) = (iso_days("2026-12-13").unwrap(), iso_days("2026-12-20").unwrap());
            copy_name(name, date, next, |day| format!("on {}", iso_date(day)))
        };
        assert_eq!(name("on 2026-12-13"), "on 2026-12-20");
        assert_eq!(name("on 2026-12-13 (2)"), "on 2026-12-20");
        assert_eq!(name("on 2026-12-09"), "on 2026-12-20");
        for typed in ["Morning on 2026-12-13", "Christmas (2)", "on 2024-12-13", "Youth (evening)"] {
            assert_eq!(name(typed), format!("{typed} copy"));
        }
    }

    #[test]
    fn iso_dates_round_trip() {
        assert_eq!(iso_date(0), "1970-01-01");
        assert_eq!(iso_date(-1), "1969-12-31");
        assert_eq!(iso_days("2026-12-13"), Some(20_800));
        assert_eq!(iso_date(20_800), "2026-12-13");
        assert_eq!(iso_date(iso_days("2028-02-28").unwrap() + 1), "2028-02-29");
        assert_eq!(iso_date(iso_days("2100-02-28").unwrap() + 1), "2100-03-01");
        for days in (-719_000..2_900_000).step_by(997) {
            assert_eq!(iso_days(&iso_date(days)), Some(days));
        }
        for bad in ["", "2026", "2026-13-01", "2026-12-00", "2026-12-x", "today"] {
            assert_eq!(iso_days(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn services_list_coming_up_then_past_then_undated() {
        let mut services = vec![
            (1, "Undated old".to_string(), None, None),
            (2, "Last week".to_string(), Some("2026-12-06".to_string()), None),
            (3, "Next week".to_string(), Some("2026-12-20".to_string()), None),
            (4, "Today".to_string(), Some("2026-12-13".to_string()), None),
            (5, "Last month".to_string(), Some("2026-11-29".to_string()), None),
            (6, "Undated new".to_string(), None, None),
        ];
        services.reverse();
        order_services(&mut services, "2026-12-13");
        let ids: Vec<i64> = services.iter().map(|s| s.0).collect();
        assert_eq!(ids, [4, 3, 2, 5, 6, 1]);
    }

    #[test]
    fn a_past_service_gives_way_to_the_next_one_at_launch() {
        let services = [
            (1, "Last week".to_string(), Some("2026-12-06".to_string()), None),
            (2, "Next week".to_string(), Some("2026-12-20".to_string()), None),
            (3, "Sunday".to_string(), Some("2026-12-13".to_string()), None),
            (4, "Undated".to_string(), None, None),
        ];
        let today = "2026-12-13";
        assert_eq!(upcoming_instead(Some(1), &services, today), Some(3));
        assert_eq!(upcoming_instead(Some(1), &services, "2026-12-14"), Some(2));
        assert_eq!(upcoming_instead(Some(3), &services, today), None);
        assert_eq!(upcoming_instead(Some(2), &services, today), None);
        assert_eq!(upcoming_instead(Some(4), &services, today), None);
        assert_eq!(upcoming_instead(Some(1), &services, "2026-12-21"), None);
        assert_eq!(upcoming_instead(None, &services, today), None);
        assert_eq!(upcoming_instead(Some(99), &services, today), None);
    }

    #[test]
    fn undo_puts_an_item_back_where_it_was_or_at_the_end() {
        let mut items = vec!['a', 'c'];
        assert_eq!(reinsert(&mut items, 1, 'b'), 1);
        assert_eq!(items, ['a', 'b', 'c']);
        let mut items = vec!['a'];
        assert_eq!(reinsert(&mut items, 3, 'd'), 1);
        assert_eq!(items, ['a', 'd']);
        let mut items: Vec<char> = vec![];
        assert_eq!(reinsert(&mut items, 0, 'a'), 0);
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
        let line = |ix| custom_line("\nWelcome!\nGlad you're here\n\n  \nNotices\n\n", ix);
        assert_eq!([line(0), line(1), line(2)], [1, 5, 0]);
        assert_eq!(custom_slides("[Youth]\r\nFriday 7pm"), ["[Youth]\nFriday 7pm"]);
        assert_eq!(custom_slides(""), [""]);
        assert_eq!(custom_slides(" \n\n"), [""]);
    }

    #[test]
    fn planned_starts_add_up_lengths_and_pass_over_headers() {
        let entry = |item: Item, minutes| Entry {
            id: 1,
            item,
            label: "".into(),
            detail: "".into(),
            available: true,
            note: String::new(),
            arrangements: vec![],
            translated: false,
            planned_minutes: minutes,
            band_note: String::new(),
            stage_layout: None,
        };
        let custom = |minutes| entry(Item::Custom { title: String::new(), text: String::new(), theme_id: None, advance: None }, minutes);
        // A length on a header (e.g. from a package) doesn't count: its section takes its items' time.
        let header = entry(Item::Header { title: "Word".into() }, Some(30));
        let entries = [header, custom(Some(5)), custom(None), custom(Some(20)), custom(Some(3))];
        let lengths = planned_lengths(&entries);
        assert_eq!(lengths, [None, Some(5), None, Some(20), Some(3)]);
        assert_eq!(planned_starts(600, &lengths), [600, 600, 605, 605, 625]);
        assert_eq!(lengths.iter().flatten().sum::<u32>(), 28);
        assert_eq!(planned_starts(600, &[]), Vec::<u32>::new());
    }

    #[test]
    fn pace_compares_when_an_item_was_loaded_with_its_planned_start() {
        let at = |h: u32, m: u32, s: u32| f64::from(h * 3600 + m * 60 + s);
        assert_eq!(pace(600, 605, at(10, 8, 10)), Some(3));
        assert_eq!(pace(600, 605, at(10, 3, 0)), Some(-2));
        assert_eq!(pace(600, 605, at(10, 5, 29)), Some(0));
        assert_eq!(pace(600, 605, at(10, 5, 31)), Some(1));
        assert_eq!(pace(600, 600, at(9, 55, 0)), None);
        assert_eq!(pace(600, 600, at(10, 0, 0)), Some(0));
        assert_eq!([pace_label(0), pace_label(3), pace_label(-2)], ["On time", "3 min behind", "2 min ahead"]);
    }

    #[test]
    fn timing_reads_start_then_length() {
        assert_eq!(timing_label(None, None), "");
        assert_eq!(timing_label(None, Some(5)), "5 min");
        let ten = super::time_label(600);
        assert_eq!(timing_label(Some(600), None), ten);
        assert_eq!(timing_label(Some(600), Some(5)), format!("{ten} · 5 min"));
        for time in ["10:45 AM", "오전 10:45", "10:45 a. m.", "10:45"] {
            assert_eq!(digits(time), "10:45");
        }
        assert_eq!([digits("١٠:٤٥ ص"), digits("")], ["١٠:٤٥", ""]);
    }
}
