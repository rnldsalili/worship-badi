//! Check service…: what would go wrong during the service, found before it starts.
use super::arrangements::missing_arrangement;
use super::service::{Entry, edit_label, item_numbers, item_theme, local_secs_of_day, time_label, today_iso};
use super::*;
use crate::song::arrangement_problems;
use crate::theme::Background;
use std::path::Path;

/// Something in a service to fix before it starts, or (a warning) worth a look.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Problem {
    /// Index of the item in the service.
    pub ix: usize,
    pub warning: bool,
    pub text: String,
}

/// What the check reads besides the items.
pub(super) struct Lookup<'a> {
    pub song: &'a dyn Fn(i64) -> Option<Song>,
    pub prefs: &'a Prefs,
    pub exists: &'a dyn Fn(&Path) -> bool,
    /// The media bin's file by id.
    pub media: &'a dyn Fn(i64) -> Option<crate::db::Media>,
    /// Minutes since local midnight, when the service is dated today; else None.
    pub now: Option<u32>,
    /// The installed Bible translations, for passages' second translations.
    pub bibles: &'a [(i64, String)],
}

/// Every problem in `entries`, in service order. A passage's translation is checked through its
/// entry's `available`, its second translation in `lookup.bibles`.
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
        // The theme it shows in, picked as loading it would.
        let theme = match &e.item {
            Item::Song { .. } => song.as_ref().map(|s| theme::pick(&prefs.themes, &[s.theme_id, prefs.song_theme])),
            Item::Passage { .. } => Some(theme::pick(&prefs.themes, &[prefs.bible_theme])),
            Item::Custom { .. } | Item::Countdown { .. } => {
                Some(theme::pick(&prefs.themes, &[item_theme(&e.item), prefs.song_theme]))
            }
            Item::Header { .. } | Item::Media { .. } | Item::Unknown(_) => None,
        };
        let media = theme.as_ref().and_then(|t| match &t.background {
            Background::Image(path) | Background::Video(path) => Some((t.name.clone(), path)),
            Background::Color(_) => None,
        });
        // A named arrangement the song no longer has.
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
            if song.ccli.trim().is_empty() {
                add(true, t!("No CCLI song number").into());
            }
            if song.copyright.trim().is_empty() {
                add(true, t!("No copyright").into());
            }
        }
        if let Some((theme, path)) = media.filter(|(_, path)| !(lookup.exists)(path)) {
            let file = path.file_name().map_or(path.display().to_string(), |f| f.to_string_lossy().into_owned());
            add(false, t!("Theme \"%{theme}\" is missing its background file \"%{file}\"", theme = theme, file = file).into());
        }
    }
    found
}

/// A line of the check: item id, its name ("3. Amazing Grace"), what is wrong, whether it is a
/// warning, and its editor's label.
type Row = (i64, SharedString, SharedString, bool, Option<&'static str>);

impl Operator {
    /// Check service… in the services menu: a dialog listing the open service's problems, each
    /// with a button that selects its item and opens its editor where there is one.
    pub(super) fn check_service(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(service) = self.services.iter().find(|s| Some(s.0) == self.service_id) else { return };
        let name = service.1.clone();
        let dated_today = service.2.as_deref() == Some(today_iso().as_str());
        let now = dated_today.then(|| (local_secs_of_day() / 60.) as u32);
        let db = self.db.clone();
        let prefs = self.prefs.read(cx).clone();
        let song = |id| db.song(id).inspect_err(|e| log::error!("{e:#}")).ok().flatten();
        let media = |id| self.media_file(id).cloned();
        let bibles = self.bibles.clone();
        let lookup = Lookup { song: &song, prefs: &prefs, exists: &|path: &Path| path.exists(), media: &media, now, bibles: &bibles };
        let numbers = item_numbers(&self.service);
        let items = numbers.iter().flatten().count();
        // One row per item: its problems (they come in service order) joined, a warning only if all are.
        let mut grouped: Vec<(usize, Vec<String>, bool)> = vec![];
        for p in problems(&self.service, &lookup) {
            match grouped.last_mut() {
                Some((ix, texts, warning)) if *ix == p.ix => {
                    texts.push(p.text);
                    *warning &= p.warning;
                }
                _ => grouped.push((p.ix, vec![p.text], p.warning)),
            }
        }
        let rows: Rc<[Row]> = grouped
            .into_iter()
            .map(|(ix, texts, warning)| {
                let e = &self.service[ix];
                let item = format!("{}{}", numbers[ix].map_or(String::new(), |n| format!("{n}. ")), e.label);
                (e.id, item.into(), texts.join(" · ").into(), warning, edit_label(e))
            })
            .collect();
        let this = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let theme = cx.theme();
            let body = if rows.is_empty() {
                let text = match items {
                    0 => t!("This service has no items yet."),
                    1 => t!("Ready: nothing to fix in its 1 item."),
                    n => t!("Ready: nothing to fix in its %{count} items.", count = n),
                };
                h_flex()
                    .gap_2()
                    .py_2()
                    .child(Icon::new(IconName::CircleCheck).text_color(theme.success))
                    .child(div().text_sm().child(text))
                    .into_any_element()
            } else {
                v_flex()
                    .id("service-problems")
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .gap_2()
                    .children(rows.iter().enumerate().map(|(ix, (id, item, text, warning, edit))| {
                        let (id, edit, this) = (*id, *edit, this.clone());
                        let (icon, color) = match warning {
                            true => (IconName::TriangleAlert, theme.warning),
                            false => (IconName::CircleAlert, theme.danger),
                        };
                        h_flex()
                            .items_start()
                            .gap_2()
                            .child(Icon::new(icon).small().mt_0p5().text_color(color))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().text_sm().font_medium().truncate().child(item.clone()))
                                    .child(div().text_xs().text_color(theme.muted_foreground).child(text.clone())),
                            )
                            .child(Button::new(("problem", ix)).xsmall().outline().label(t!(edit.unwrap_or(tk!("Select")))).on_click(
                                move |_, window, cx| {
                                    window.close_dialog(cx);
                                    _ = this.update(cx, |this, cx| this.show_problem(id, edit.is_some(), window, cx));
                                },
                            ))
                    }))
                    .into_any_element()
            };
            dialog.title(t!("Check \"%{name}\"", name = name)).w(px(480.)).child(body).footer(
                h_flex()
                    .justify_end()
                    .child(Button::new("done").primary().label(t!("Done")).on_click(|_, window, cx| window.close_dialog(cx))),
            )
        });
    }

    /// A problem's button: selects item `id` and, with `edit`, opens its editor.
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

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's `test` attribute would shadow the standard one.
    use super::{Background, Entry, Item, Lookup, Path, Prefs, Song, Theme, problems};
    use crate::db::{Media, MediaKind};
    use std::sync::Arc;

    fn entry(item: Item, available: bool) -> Entry {
        let (label, detail, note, arrangements) = ("x".into(), "".into(), String::new(), vec![]);
        Entry { id: 1, item, label, detail, available, note, arrangements, translated: false, planned_minutes: None }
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
            (true, "No CCLI song number"),
            (true, "No copyright"),
        ]);
        // Complete, in a theme without media, its track there: nothing.
        assert_eq!(at(1), []);
        assert_eq!(at(10), [(false, "The file of its backing track \"M2\" is missing from the library folder")]);
        assert_eq!(at(2), [(false, "The song was deleted")]);
        // The removed translation, and the Bible theme's missing image.
        assert_eq!(at(3), [
            (false, "Its Bible translation was removed"),
            (false, "Theme \"T2\" is missing its background file \"gone.jpg\""),
        ]);
        assert_eq!(at(4), []);
        assert_eq!(at(5), [(false, "No text, and its theme has no image or video: it shows a blank screen")]);
        // Empty over a video that exists: an intended background-only slide.
        assert_eq!(at(6), []);
        assert_eq!(at(7), [(false, "Theme \"T2\" is missing its background file \"gone.jpg\"")]);
        // A second translation no longer installed; an installed one is fine (only the theme).
        let theme = (false, "Theme \"T2\" is missing its background file \"gone.jpg\"");
        assert_eq!(at(8), [(false, "Its second translation was removed: it shows in one language"), theme]);
        assert_eq!(at(9), [theme]);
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
        // The item's theme is the one shown, so its missing image counts.
        assert_eq!(at(3), [(false, "Theme \"T2\" is missing its background file \"gone.jpg\"")]);
    }

    #[test]
    fn until_countdowns_count_as_past_only_on_the_service_day() {
        let countdown = |until| entry(Item::Countdown { label: "".into(), minutes: 5, until, theme_id: None }, true);
        let entries = [countdown(Some(10 * 60)), countdown(None)];
        // Not dated today: nothing to say about the time.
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
}
