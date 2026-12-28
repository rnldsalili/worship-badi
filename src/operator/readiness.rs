use super::arrangements::missing_arrangement;
use super::service::{Entry, edit_label, iso_days, item_numbers, item_theme, local_day, local_secs_of_day, time_label, today_iso};
use super::*;
use anyhow::Context as _;
use crate::song::arrangement_problems;
use crate::theme::Background;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Problem {
    pub ix: usize,
    pub warning: bool,
    pub text: String,
}

pub(super) struct Lookup<'a> {
    pub song: &'a dyn Fn(i64) -> Option<Song>,
    pub prefs: &'a Prefs,
    pub exists: &'a dyn Fn(&Path) -> bool,
    pub media: &'a dyn Fn(i64) -> Option<crate::db::Media>,
    /// Minutes since local midnight, when the service is dated today; else None.
    pub now: Option<u32>,
    pub bibles: &'a [(i64, String)],
}

pub(super) fn problems(entries: &[Entry], lookup: &Lookup) -> Vec<Problem> {
    let prefs = lookup.prefs;
    let mut found = vec![];
    // A service planned with lengths: an item without one throws off the times after it.
    let timed = entries.iter().any(|e| e.planned_minutes.is_some() && e.item.is_presentable());
    for (ix, e) in entries.iter().enumerate() {
        let mut add = |warning: bool, text: String| found.push(Problem { ix, warning, text });
        // As loading it would show it: in the item's arrangement, theme and lines per slide.
        let song = match &e.item {
            Item::Song { song_id, .. } => (lookup.song)(*song_id).map(|s| e.item.present(s)),
            _ => None,
        };
        let theme = shown_theme(&e.item, song.as_ref(), prefs);
        let media = theme.as_ref().and_then(|t| match &t.background {
            Background::Image(path) | Background::Video(path) => Some((t.name.clone(), path)),
            Background::Color(_) => None,
        });
        let gone = |name: &str| song.as_ref().is_some_and(|s| s.named_arrangement(name).is_none());
        match &e.item {
            Item::Song { .. } if song.is_none() => add(false, t!("The song was deleted").into()),
            Item::Song { arrangement: Some(name), .. } if gone(name) => add(false, missing_arrangement(name)),
            Item::Passage { .. } if !e.available => add(false, t!("Its Bible translation was removed").into()),
            &Item::Passage { second_bible_id: Some(id), .. } if !lookup.bibles.iter().any(|b| b.0 == id) => {
                add(false, t!("Its second translation was removed: it shows in one language").into())
            }
            Item::Custom { text, .. } if text.trim().is_empty() && media.is_none() => {
                add(false, t!("No text, and its theme has no image or video: it shows a blank screen").into())
            }
            &Item::Countdown { until: Some(until), .. } if lookup.now.is_some_and(|now| now >= until) => {
                add(false, t!("Counts down to %{time}, which has passed: it shows 0:00", time = time_label(until)).into())
            }
            Item::Unknown(_) => add(false, t!("Saved by a newer version of Worship Badi").into()),
            _ => {}
        }
        // Not on an unknown item: its row menu can't give it a length.
        if timed && e.planned_minutes.is_none() && e.item.is_presentable() && !matches!(e.item, Item::Unknown(_)) {
            add(true, t!("No planned length: the times after it count it as taking none").into());
        }
        if let Item::Media { ids, .. } = &e.item {
            let files: Vec<_> = ids.iter().filter_map(|id| (lookup.media)(*id)).collect();
            match ids.len() - files.len() {
                0 => {}
                _ if ids.len() == 1 => add(false, t!("Its file was deleted from the media bin").into()),
                // Only more than one file reaches here, so "of its %{total} files" is always plural.
                n => {
                    let total = ids.len();
                    add(false, t!("%{n} of its %{total} files were deleted from the media bin", n = n, total = total).into())
                }
            }
            for m in files.iter().filter(|m| !(lookup.exists)(&m.path)) {
                add(false, t!("The file of \"%{name}\" is missing from the library folder", name = m.name).into());
            }
        }
        if let Some(song) = &song {
            if let Some(m) = song.track_id.and_then(lookup.media).filter(|m| !(lookup.exists)(&m.path)) {
                add(false, t!("The file of its backing track \"%{name}\" is missing from the library folder", name = m.name).into());
            }
            for problem in arrangement_problems(&song.lyrics, &song.arrangement) {
                add(false, t!("Order: %{problem}", problem = problem).into());
            }
        }
        if let Some((theme, path)) = media.filter(|(_, path)| !(lookup.exists)(path)) {
            let file = path.file_name().map_or(path.display().to_string(), |f| f.to_string_lossy().into_owned());
            add(false, t!("Theme \"%{theme}\" is missing its background file \"%{file}\"", theme = theme, file = file).into());
        }
    }
    found
}

/// One row for all of them: a hymn anyone may use has neither, and a row each would bury what is really wrong.
fn unsigned_songs(entries: &[Entry], songs: &HashMap<i64, Song>) -> Option<Row> {
    const NAMED: usize = 6;
    let mut seen = HashSet::new();
    let ids = entries.iter().filter_map(|e| if let Item::Song { song_id, .. } = e.item { Some(song_id) } else { None });
    let unsigned = ids.filter(|id| seen.insert(*id)).filter_map(|id| songs.get(&id));
    let unsigned: Vec<&Song> = unsigned.filter(|s| s.ccli.trim().is_empty() || s.copyright.trim().is_empty()).collect();
    let item = match unsigned.len() {
        0 => return None,
        1 => t!("1 song has no CCLI number or copyright line"),
        n => t!("%{count} songs have no CCLI number or copyright line", count = n),
    };
    let more = (unsigned.len() > NAMED).then_some("…");
    let names = unsigned.iter().take(NAMED).map(|s| s.title.as_str()).chain(more).collect::<Vec<_>>().join(", ");
    Some(Row { item: Some(item.into()), text: names.into(), warning: true, button: None })
}

fn shown_theme(item: &Item, song: Option<&Song>, prefs: &Prefs) -> Option<Arc<Theme>> {
    match item {
        Item::Song { .. } => song.map(|s| theme::pick(&prefs.themes, &[s.theme_id, prefs.song_theme])),
        Item::Passage { .. } => Some(theme::pick(&prefs.themes, &[prefs.bible_theme])),
        Item::Custom { .. } | Item::Countdown { .. } => Some(theme::pick(&prefs.themes, &[item_theme(item), prefs.song_theme])),
        Item::Header { .. } | Item::Media { .. } | Item::Unknown(_) => None,
    }
}

const BACKUP_DAYS: i64 = 14;

#[derive(Default)]
struct Room {
    no_display: Vec<String>,
    /// No output is open or waiting for its display.
    hidden: bool,
    stage: Option<SharedString>,
    themes: Vec<Arc<Theme>>,
    fonts: Vec<String>,
    /// The `last_backup` setting (yyyy-mm-dd).
    last_backup: Option<String>,
    /// Today, as days after 1970-01-01.
    today: i64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    /// Selects the item with this id, and with `true` opens its editor.
    Item(i64, bool),
    ShowOutput,
    Settings(Section),
}

struct Row {
    item: Option<SharedString>,
    text: SharedString,
    warning: bool,
    /// The button's label (a translation key) and what it does.
    button: Option<(&'static str, Act)>,
}

fn room_problems(room: &Room, prefs: &Prefs) -> Vec<Row> {
    let mut found = vec![];
    let mut add = |warning: bool, text: SharedString, button| found.push(Row { item: None, text, warning, button });
    let settings = |section| Some((tk!("Open Settings"), Act::Settings(section)));
    for name in &room.no_display {
        let text = t!("No display for \"%{name}\": its projector or screen isn't connected", name = name);
        add(false, text.into(), settings(Section::Outputs));
    }
    if !prefs.outputs.iter().any(|o| o.enabled) {
        add(false, t!("Every output is off. Turn one on in Settings → Outputs.").into(), settings(Section::Outputs));
    } else if room.hidden {
        add(true, t!("The output is hidden").into(), Some((tk!("Show output"), Act::ShowOutput)));
    }
    if let Some(stage) = &room.stage {
        add(false, stage.clone(), None);
    }
    // Every theme that can come up: the items' own, and those the outputs' looks show instead.
    let looks = prefs.all_looks();
    let by_look = prefs.outputs.iter().filter(|o| o.enabled).map(|o| outputs::find(&looks, &o.look));
    let by_look = by_look.flat_map(|l| [l.theme, l.bible_theme]).flatten();
    let by_look = by_look.filter_map(|id| prefs.themes.iter().find(|t| t.id == id));
    let mut seen = vec![];
    for theme in room.themes.iter().chain(by_look) {
        let font = theme.font_family.trim();
        // Empty is the system's font. A warning: Windows lists some families by a translated name.
        let installed = font.is_empty() || room.fonts.iter().any(|f| f.to_lowercase() == font.to_lowercase());
        if !installed && !seen.contains(&theme.id) {
            seen.push(theme.id);
            let text = t!(
                "The font \"%{font}\" of theme \"%{theme}\" isn't on this computer: another font shows instead",
                font = font,
                theme = theme.name
            );
            add(true, text.into(), settings(Section::Themes(Some(theme.id))));
        }
    }
    // "Recorded in this library": a restored library only knows the backups made before the one it came from.
    let age = room.last_backup.as_deref().and_then(iso_days).map(|day| room.today - day);
    match age {
        None => add(true, t!("No backup is recorded in this library yet").into(), settings(Section::Library)),
        Some(days) if days > BACKUP_DAYS => {
            let text = t!("The last backup recorded in this library was %{days} days ago", days = days);
            add(true, text.into(), settings(Section::Library));
        }
        Some(_) => {}
    }
    found
}

impl Operator {
    /// The library, the media files and the font list are read in the background: none of it may hold up the
    /// outputs' thread.
    pub fn check_service(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(service) = self.services.iter().find(|s| Some(s.0) == self.service_id) else { return };
        let (id, name) = (service.0, service.1.clone());
        let dated_today = service.2.as_deref() == Some(today_iso().as_str());
        let now = dated_today.then(|| (local_secs_of_day() / 60.) as u32);
        let prefs = self.prefs.read(cx).clone();
        let room = Room {
            no_display: self.outputs_without_display(cx),
            hidden: !self.output_in_use(cx),
            stage: self.stage_missing(cx),
            today: local_day(),
            ..Room::default()
        };
        let (entries, bibles) = (self.service.clone(), self.bibles.clone());
        let media = entries.iter().filter_map(|e| if let Item::Media { ids, .. } = &e.item { Some(ids) } else { None }).flatten();
        let files: Vec<_> = media.filter_map(|id| self.media_file(*id).cloned()).collect();
        let (file, fonts) = (self.db.file(), cx.text_system().clone());
        let checked = cx.background_spawn(async move {
            let db = Db::open_read_only(&file.context("the library isn't a file")?)?;
            let ids = entries.iter().filter_map(|e| if let Item::Song { song_id, .. } = e.item { Some(song_id) } else { None });
            let songs = db.songs(&ids.collect::<Vec<_>>())?;
            let song = |id| songs.get(&id).cloned();
            let media = |id| files.iter().find(|m| m.id == id).cloned();
            let lookup =
                Lookup { song: &song, prefs: &prefs, exists: &|path: &Path| path.exists(), media: &media, now, bibles: &bibles };
            let themes = entries.iter().filter_map(|e| {
                let song = if let Item::Song { song_id, .. } = e.item { song(song_id).map(|s| e.item.present(s)) } else { None };
                shown_theme(&e.item, song.as_ref(), &prefs)
            });
            // The setting, never the backup folder: that may be an unplugged or slow drive.
            let (themes, last_backup) = (themes.collect(), db.setting("last_backup")?);
            let mut room = room_problems(&Room { themes, fonts: fonts.all_font_names(), last_backup, ..room }, &prefs);
            let mut rows = item_rows(&entries, &problems(&entries, &lookup));
            rows.extend(unsigned_songs(&entries, &songs));
            // What will go wrong before what may.
            for rows in [&mut room, &mut rows] {
                rows.sort_by_key(|row| row.warning);
            }
            anyhow::Ok((room, rows, item_numbers(&entries).iter().flatten().count()))
        });
        cx.spawn_in(window, async move |this, cx| {
            let checked = checked.await;
            _ = this.update_in(cx, |this, window, cx| {
                // Another service was opened meanwhile: this is no longer about the one on screen.
                let current = this.service_id == Some(id);
                if let Some((room, rows, items)) = this.report(checked, window, cx).filter(|_| current) {
                    let line = |r: &Row| r.item.iter().chain([&r.text]).map(|t| t.to_string()).collect::<Vec<_>>().join(": ");
                    this.qa_check = Some(room.iter().chain(&rows).map(line).collect());
                    this.show_check(&name, room, rows, items, window, cx);
                }
            });
        })
        .detach();
    }

    fn show_check(&mut self, name: &str, room: Vec<Row>, rows: Vec<Row>, items: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (name, room, rows) = (SharedString::from(name.to_string()), Rc::new(room), Rc::new(rows));
        let this = cx.entity().downgrade();
        let scroll = ScrollHandle::new();
        let handles: Vec<FocusHandle> = room.iter().chain(&*rows).map(|_| cx.focus_handle()).collect();
        let focused = Cell::new(None);
        dialog::open(None, window, cx, move |window, cx| {
            let theme = cx.theme();
            let heading = |text: SharedString| parts::section(text, cx).pt_1();
            let lines = |id: &'static str, rows: &[Row], handles: &[FocusHandle]| {
                let row = |(ix, (row, handle)): (usize, (&Row, &FocusHandle))| {
                    div().track_focus(handle).child(render_row((id, ix), row, &this, cx)).into_any_element()
                };
                rows.iter().zip(handles).enumerate().map(row).collect::<Vec<_>>()
            };
            let (in_room, in_service) = handles.split_at(room.len());
            let service = if rows.is_empty() {
                let text = match items {
                    0 => t!("This service has no items yet."),
                    1 => t!("Ready: nothing to fix in its 1 item."),
                    n => t!("Ready: nothing to fix in its %{count} items.", count = n),
                };
                let ready = h_flex()
                    .gap_2()
                    .py_2()
                    .child(Icon::new(IconName::CircleCheck).text_color(theme.success))
                    .child(div().text_sm().child(words(text)));
                vec![ready.into_any_element()]
            } else {
                lines("item-problem", &rows, in_service)
            };
            // A button Tab went to comes into view, once: the wheel may leave it again.
            let now = handles.iter().position(|handle| handle.contains_focused(window, cx));
            if let Some(ix) = now.filter(|_| focused.replace(now) != now) {
                let headings = if room.is_empty() { 0 } else if ix < room.len() { 1 } else { 2 };
                scroll.scroll_to_item(ix + headings);
            }
            let body = v_flex()
                .id("check-rows")
                .gap_2()
                .pr(px(14.))
                .max_h(window.viewport_size().height * 0.55)
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .when(!room.is_empty(), |d| {
                    d.child(heading(t!("This room").into()))
                        .children(lines("room-problem", &room, in_room))
                        .child(heading(t!("Service").into()))
                })
                .children(service);
            // Always shown: macOS hides the scroll bar, and a row cut off at the edge looks like the last one.
            let more = Scrollbar::vertical(&scroll).id("check-scroll").mode(ScrollbarMode::Always);
            let body = div().relative().child(body).child(div().absolute().inset_0().child(more));
            Dialog::done(t!("Check \"%{name}\"", name = name), body).width(480.)
        });
    }

    fn act_on_problem(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            Act::Item(id, edit) => self.show_problem(id, edit, window, cx),
            // Shown meanwhile: the toggle would hide it.
            Act::ShowOutput if self.output_in_use(cx) => {}
            Act::ShowOutput => self.toggle_output(&ToggleOutput, window, cx),
            Act::Settings(section) => settings::open(section, cx),
        }
    }

    fn show_problem(&mut self, id: i64, edit: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.service.iter().position(|e| e.id == id) else { return };
        self.service_sel = Some(id);
        self.service_reveal = Some(ix);
        if edit {
            self.edit_service_item(id, window, cx);
        }
        cx.notify();
    }
}

/// One row per item with `problems` (in service order): its problems joined, a warning only if all are.
fn item_rows(entries: &[Entry], problems: &[Problem]) -> Vec<Row> {
    let numbers = item_numbers(entries);
    let of_one_item = problems.chunk_by(|a, b| a.ix == b.ix);
    of_one_item
        .map(|found| {
            let (ix, e) = (found[0].ix, &entries[found[0].ix]);
            let item = format!("{}{}", numbers[ix].map_or(String::new(), |n| format!("{n}. ")), e.label);
            let edit = edit_label(e);
            Row {
                item: Some(item.into()),
                text: found.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" · ").into(),
                warning: found.iter().all(|p| p.warning),
                button: Some((edit.unwrap_or(tk!("Select")), Act::Item(e.id, edit.is_some()))),
            }
        })
        .collect()
}

fn render_row(id: (&'static str, usize), row: &Row, this: &WeakEntity<Operator>, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (icon, color) = match row.warning {
        true => (IconName::TriangleAlert, theme.warning),
        false => (IconName::CircleAlert, theme.danger),
    };
    let text = v_flex().flex_1().min_w_0().map(|d| match &row.item {
        Some(item) => d
            .child(div().text_sm().font_medium().truncate().child(words(item.clone())))
            .child(div().text_xs().text_color(crate::look::secondary(false, cx)).child(words(row.text.clone()))),
        None => d.child(div().text_sm().child(words(row.text.clone()))),
    });
    let button = row.button.map(|(label, act)| {
        let this = this.clone();
        let what = row.item.as_ref().unwrap_or(&row.text);
        let button = parts::chip(Button::new(id), false).label(t!(label)).accessibility_label(format!("{}, {what}", t!(label)));
        button.on_click(move |_, window, cx| {
            window.close_dialog(cx);
            _ = this.update(cx, |this, cx| this.act_on_problem(act, window, cx));
        })
    });
    h_flex().id((id.0, id.1 + 1000)).items_start().gap_2().child(Icon::new(icon).small().mt_0p5().text_color(color)).child(text).children(button)
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's `test` attribute would shadow the standard one.
    use super::{Act, Background, Entry, Item, Lookup, Path, Prefs, Room, Section, Song, Theme, problems, room_problems, unsigned_songs};
    use crate::db::{Media, MediaKind};
    use std::sync::Arc;

    fn entry(item: Item, available: bool) -> Entry {
        let (label, detail, note, arrangements) = ("x".into(), "".into(), String::new(), vec![]);
        let (band_note, stage_layout) = (String::new(), None);
        Entry { id: 1, item, label, detail, available, note, arrangements, translated: false, planned_minutes: None, band_note, stage_layout }
    }

    fn custom(text: &str, theme_id: Option<i64>) -> Item {
        Item::Custom { title: String::new(), text: text.into(), theme_id, advance: None }
    }

    fn found(entries: &[Entry], now: Option<u32>) -> Vec<(usize, bool, String)> {
        let theme = |id, background| Arc::new(Theme { id, name: format!("T{id}"), background, ..Theme::default() });
        let prefs = Prefs {
            themes: vec![
                theme(1, Background::Color(0)),
                theme(2, Background::Image("/media/gone.jpg".into())),
                theme(3, Background::Video("/media/here.mp4".into())),
            ],
            song_theme: Some(1),
            bible_theme: Some(2),
            ..Prefs::default()
        };
        let song = |id| match id {
            1 => Some(Song { id, lyrics: "[V1]\nla".into(), arrangement: "V1 X".into(), ..Song::default() }),
            2 => Some(Song { id, ccli: "123".into(), copyright: "© Someone".into(), track_id: Some(1), ..Song::default() }),
            4 => Some(Song { id, ccli: "123".into(), copyright: "© Someone".into(), track_id: Some(2), ..Song::default() }),
            3 => Some(Song {
                id,
                lyrics: "[V1]\nla\n[Chorus]\nlo".into(),
                arrangements: vec![("Short".into(), "V1 Chorus X".into())],
                ccli: "123".into(),
                copyright: "© Someone".into(),
                ..Song::default()
            }),
            _ => None,
        };
        let exists = |path: &Path| path == Path::new("/media/here.mp4");
        let media = |id| {
            let path = if id == 1 { "/media/here.mp4" } else { "/media/gone.png" };
            let kind = if id == 1 { MediaKind::Video } else { MediaKind::Image };
            (id < 3).then(|| Media { id, name: format!("M{id}"), path: path.into(), kind, duration_ms: 0, pages: 0, clip: Default::default() })
        };
        let bibles = [(9, "KJV".to_string())];
        let lookup = Lookup { song: &song, prefs: &prefs, exists: &exists, media: &media, now, bibles: &bibles };
        problems(entries, &lookup).into_iter().map(|p| (p.ix, p.warning, p.text)).collect()
    }

    #[test]
    fn finds_what_would_go_wrong() {
        let song = |song_id| Item::song(song_id, "Old".into());
        let passage = |second_bible_id| Item::Passage {
            bible_id: 9,
            book: 43,
            chapter: 3,
            verse_start: None,
            verse_end: None,
            label: "".into(),
            second_bible_id,
            more: vec![],
        };
        let entries = [
            entry(song(1), true),
            entry(song(2), true),
            entry(song(7), false),
            entry(passage(None), false),
            entry(Item::Header { title: "Word".into() }, true),
            entry(custom("", None), true),
            entry(custom("", Some(3)), true),
            entry(custom("Hello", Some(2)), true),
            entry(passage(Some(4)), true),
            entry(passage(Some(9)), true),
            entry(song(4), true),
        ];
        let texts: Vec<(usize, bool, String)> = found(&entries, None);
        let at = |ix: usize| texts.iter().filter(|t| t.0 == ix).map(|t| (t.1, t.2.as_str())).collect::<Vec<_>>();
        assert_eq!(at(0), [
            (false, "Order: Unknown section \"X\""),
        ]);
        assert_eq!(at(1), []);
        assert_eq!(at(10), [(false, "The file of its backing track \"M2\" is missing from the library folder")]);
        assert_eq!(at(2), [(false, "The song was deleted")]);
        assert_eq!(at(3), [
            (false, "Its Bible translation was removed"),
            (false, "Theme \"T2\" is missing its background file \"gone.jpg\""),
        ]);
        assert_eq!(at(4), []);
        assert_eq!(at(5), [(false, "No text, and its theme has no image or video: it shows a blank screen")]);
        // Empty over a video that exists: an intended background-only slide.
        assert_eq!(at(6), []);
        assert_eq!(at(7), [(false, "Theme \"T2\" is missing its background file \"gone.jpg\"")]);
        let theme = (false, "Theme \"T2\" is missing its background file \"gone.jpg\"");
        assert_eq!(at(8), [(false, "Its second translation was removed: it shows in one language"), theme]);
        assert_eq!(at(9), [theme]);
    }

    #[test]
    fn songs_without_their_rights_are_one_row() {
        let song = |id: i64, ccli: &str, copyright: &str| {
            (id, Song { id, title: format!("S{id}"), ccli: ccli.into(), copyright: copyright.into(), ..Song::default() })
        };
        let songs = [song(1, "", "© A"), song(2, "12", "© B"), song(3, "12", " ")].into();
        let row = |ids: &[i64]| {
            let entries: Vec<Entry> = ids.iter().map(|id| entry(Item::song(*id, "".into()), true)).collect();
            unsigned_songs(&entries, &songs).map(|row| (row.item.unwrap().to_string(), row.text.to_string()))
        };
        assert_eq!(row(&[2, 9]), None);
        assert_eq!(row(&[1, 2, 1]), Some(("1 song has no CCLI number or copyright line".into(), "S1".into())));
        assert_eq!(row(&[3, 1]), Some(("2 songs have no CCLI number or copyright line".into(), "S3, S1".into())));
    }

    #[test]
    fn song_items_are_checked_in_their_choices() {
        let song = |arrangement: Option<&str>, theme_id| {
            let arrangement = arrangement.map(str::to_string);
            entry(Item::Song { song_id: 3, title: "Joy".into(), arrangement, theme_id, max_lines: None, hide_translation: false }, true)
        };
        let entries = [song(None, None), song(Some("short"), None), song(Some("Long"), None), song(None, Some(2))];
        let texts = found(&entries, None);
        let at = |ix: usize| texts.iter().filter(|t| t.0 == ix).map(|t| (t.1, t.2.as_str())).collect::<Vec<_>>();
        // The default order (as written) is fine; the item's own order is the one checked.
        assert_eq!(at(0), []);
        assert_eq!(at(1), [(false, "Order: Unknown section \"X\"")]);
        assert_eq!(at(2), [(false, "The song has no arrangement \"Long\" any more: it plays in its default order")]);
        assert_eq!(at(3), [(false, "Theme \"T2\" is missing its background file \"gone.jpg\"")]);
    }

    #[test]
    fn until_countdowns_count_as_past_only_on_the_service_day() {
        let countdown = |until| entry(Item::Countdown { label: "".into(), minutes: 5, until, theme_id: None }, true);
        let entries = [countdown(Some(10 * 60)), countdown(None)];
        assert_eq!(found(&entries, None), []);
        assert_eq!(found(&entries, Some(9 * 60 + 59)), []);
        let past = found(&entries, Some(10 * 60));
        assert_eq!(past.iter().map(|p| (p.0, p.1)).collect::<Vec<_>>(), [(0, false)]);
        assert!(past[0].2.ends_with("which has passed: it shows 0:00"), "{}", past[0].2);
    }

    #[test]
    fn media_items_report_deleted_and_missing_files() {
        let media = |ids: Vec<i64>| entry(Item::Media { ids, name: "".into(), fill: false, advance: None, repeat: false }, true);
        let entries = [media(vec![1]), media(vec![2]), media(vec![9]), media(vec![1, 9, 8])];
        let texts = found(&entries, None);
        let at = |ix: usize| texts.iter().filter(|t| t.0 == ix).map(|t| (t.1, t.2.as_str())).collect::<Vec<_>>();
        assert_eq!(at(0), []);
        assert_eq!(at(1), [(false, "The file of \"M2\" is missing from the library folder")]);
        assert_eq!(at(2), [(false, "Its file was deleted from the media bin")]);
        assert_eq!(at(3), [(false, "2 of its 3 files were deleted from the media bin")]);
    }

    #[test]
    fn items_without_a_length_are_flagged_only_in_a_timed_service() {
        let timed = |planned_minutes| Entry { planned_minutes, ..entry(custom("Hi", None), true) };
        let header = Entry { planned_minutes: None, ..entry(Item::Header { title: "Word".into() }, true) };
        assert_eq!(found(&[timed(None), timed(None)], None), []);
        let got = found(&[header, timed(Some(5)), timed(None)], None);
        assert_eq!(got, [(2, true, "No planned length: the times after it count it as taking none".to_string())]);
    }

    /// A room where nothing is wrong, on day 1000.
    fn room() -> Room {
        let fonts = vec!["Helvetica Neue".to_string(), "Lora".to_string()];
        Room { fonts, last_backup: Some("1972-09-27".into()), today: 1000, ..Room::default() }
    }

    fn font(id: i64, family: &str) -> Arc<Theme> {
        Arc::new(Theme { id, name: format!("T{id}"), font_family: family.into(), ..Theme::default() })
    }

    fn said(room: &Room, prefs: &Prefs) -> Vec<(bool, String)> {
        room_problems(room, prefs).into_iter().map(|r| (r.warning, r.text.to_string())).collect()
    }

    #[test]
    fn the_room_names_its_screens() {
        let on = Prefs { outputs: vec![crate::outputs::Output::default()], ..Prefs::default() };
        assert!(said(&room(), &on).is_empty());
        let stage = Some("Stage display disconnected.".into());
        let dark = Room { no_display: vec!["Main".into(), "Foyer".into()], hidden: true, stage, ..room() };
        assert_eq!(said(&dark, &on), [
            (false, "No display for \"Main\": its projector or screen isn't connected".into()),
            (false, "No display for \"Foyer\": its projector or screen isn't connected".into()),
            (true, "The output is hidden".into()),
            (false, "Stage display disconnected.".into()),
        ]);
        assert_eq!(room_problems(&dark, &on)[2].button, Some(("Show output", Act::ShowOutput)));
        // With every output off there is nothing to show: turning one on comes first.
        let off = Prefs { outputs: vec![crate::outputs::Output { enabled: false, ..Default::default() }], ..Prefs::default() };
        let found = said(&Room { hidden: true, ..room() }, &off);
        assert_eq!(found, [(false, "Every output is off. Turn one on in Settings → Outputs.".to_string())]);
    }

    #[test]
    fn a_missing_font_is_named_once_for_the_items_and_the_looks() {
        use crate::outputs::{Look, Output};
        let missing = |font, theme| {
            (true, format!("The font \"{font}\" of theme \"{theme}\" isn't on this computer: another font shows instead"))
        };
        let look = |name: &str, theme, bible_theme| Look { name: name.into(), theme, bible_theme, ..Look::default() };
        let output = |look: &str, enabled| Output { look: look.into(), enabled, ..Output::default() };
        let prefs = Prefs {
            themes: vec![font(1, ""), font(2, "Gone"), font(3, "lora "), font(4, "Look Font"), font(5, "Verse Font"), font(6, "Unused")],
            looks: vec![look("Stream", Some(4), Some(5)), look("Off", Some(6), None), look("Old", Some(99), None)],
            outputs: vec![output("Stream", true), output("Off", false), output("Old", true)],
            ..Prefs::default()
        };
        let themes = [1, 2, 3, 2].map(|id: usize| prefs.themes[id - 1].clone()).to_vec();
        let found = room_problems(&Room { themes, ..room() }, &prefs);
        assert_eq!(found[0].button, Some(("Open Settings", Act::Settings(Section::Themes(Some(2))))));
        let found: Vec<_> = found.into_iter().map(|r| (r.warning, r.text.to_string())).collect();
        assert_eq!(found, [missing("Gone", "T2"), missing("Look Font", "T4"), missing("Verse Font", "T5")]);
    }

    #[test]
    fn a_backup_is_old_after_fourteen_days() {
        let on = Prefs { outputs: vec![crate::outputs::Output::default()], ..Prefs::default() };
        let at = |day: Option<&str>| said(&Room { last_backup: day.map(String::from), ..room() }, &on);
        // Day 1000 is 1972-09-27; a day to come (the clock was set back) is not old.
        assert_eq!((at(Some("1972-09-13")), at(Some("1972-10-01"))), (vec![], vec![]));
        assert_eq!(at(Some("1972-09-12")), [(true, "The last backup recorded in this library was 15 days ago".to_string())]);
        let none = [(true, "No backup is recorded in this library yet".to_string())];
        assert_eq!(at(None), none);
        assert_eq!(at(Some("soon")), none);
    }
}
