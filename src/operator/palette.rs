//! ⌘K command palette: songs, Bible passages, service items and operator actions in one search.
//! It lives inside the operator's element tree, so its actions reach the operator and its field
//! keeps the slide keys off (`NOT_TYPING`). Nothing in it shows a slide: loading only cues.
use super::*;
use crate::bible::{self, Reference};
pub(super) use crate::bible::reference_label;
use gpui_kit::component::IndexPath;
use gpui_kit::component::label::Label;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};

actions!(operator, [TogglePalette]);

/// Songs and verse hits listed at most.
const MAX_HITS: usize = 8;
/// Shortest text a verse search starts at.
const MIN_VERSE_QUERY: usize = 3;

pub(super) struct Palette {
    state: Entity<CommandState>,
    /// Around the palette: whether focus is still inside when it closes.
    focus: FocusHandle,
    query: String,
    songs: Vec<SongHead>,
    /// Reference label, verse excerpt (empty for a typed reference), reference.
    passages: Vec<(SharedString, SharedString, Reference)>,
    /// What each row does, by group and row, as last rendered.
    targets: Vec<Vec<Target>>,
    /// The search running off the main thread for the text typed last (`Operator::search_library`).
    search: Option<Task<()>>,
}

#[derive(Clone)]
enum Target {
    /// A song by id, read whole when it is cued.
    Song(i64),
    Passage(Reference),
    /// Service item by index.
    Entry(usize),
    Black,
    Logo,
    /// The row's own Action, dispatched by the palette.
    Action,
}

/// Whether `text` contains every word of `query`, ignoring case.
fn matches(query: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    query.to_lowercase().split_whitespace().all(|w| text.contains(w))
}

/// Whether `query` finds the palette label `label` (an English key) in the language `locale` or
/// in English, so steps written for the English app still work.
fn label_matches(query: &str, label: &str, locale: &str) -> bool {
    matches(query, label.split('|').next().unwrap_or(label)) || matches(query, &t!(label, locale = locale))
}

/// A key's description in the shortcuts sheet, so the palette and the sheet name it alike.
fn shortcut(key: &str) -> &'static str {
    shortcuts::SHORTCUTS.iter().find(|s| s.keys.contains(&key)).map_or("", |s| s.what)
}

/// First `max` characters of `text`, with an ellipsis when cut.
fn excerpt(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", text[..at].trim_end()),
        None => text.to_string(),
    }
}

/// A song or passage row: `main` then `more` muted, cut with an ellipsis at the palette's edge.
fn palette_row(icon: IconName, main: SharedString, more: SharedString, query: &str) -> CommandItem {
    let query: SharedString = query.to_string().into();
    let label = if more.is_empty() { main.clone() } else { format!("{main} · {more}").into() };
    CommandItem::new().label(label).child(move |_, cx| {
        let text = Label::new(main.clone()).highlights(query.clone()).flex_1().min_w_0().truncate();
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .items_center()
            .child(Icon::new(icon).size_4().text_color(cx.theme().muted_foreground))
            .child(if more.is_empty() { text } else { text.secondary(more.clone()) })
    })
}

impl Operator {
    /// ⌘K: opens the palette over the operator window, or closes it.
    pub(super) fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            return self.close_palette(window, cx);
        }
        let state = cx.new(|cx| CommandState::new(window, cx));
        state.update(cx, |state, cx| state.focus(window, cx));
        let focus = cx.focus_handle();
        self.palette =
            Some(Palette { state, focus, query: String::new(), songs: vec![], passages: vec![], targets: vec![], search: None });
        cx.notify();
    }

    /// Closes the palette; focus goes back to the slides unless an action moved it elsewhere.
    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(palette) = self.palette.take()
            && palette.focus.contains_focused(window, cx)
        {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// Re-runs the song and Bible searches for what was typed, off the main thread unless `now`: the rows shown
    /// stay until the answer lands.
    fn palette_query(&mut self, query: &str, now: bool, cx: &mut Context<Self>) {
        let query = query.trim().to_string();
        // A reference needs no search; words do, from three characters.
        let bible = self.bibles.get(self.bible_ix).map(|&(bible, _)| bible).filter(|_| !query.is_empty());
        let reference = bible.and_then(|_| bible::parse_reference(&query, &self.books));
        let verses = bible.filter(|_| reference.is_none() && query.chars().count() >= MIN_VERSE_QUERY);
        let asked = query.clone();
        let search = move |db: &Db| {
            let songs = match asked.as_str() {
                "" => Ok(vec![]),
                q => db.search_song_heads(q, MAX_HITS),
            };
            let verses = verses.map_or(Ok(vec![]), |bible| db.search_verses(bible, &asked, MAX_HITS));
            (songs, verses)
        };
        let search = self.search_library(now, search, move |this, (songs, verses), cx| {
            let name = |number: u32| this.books.iter().find(|b| b.number == number).map_or("", |b| b.name.as_str());
            let passages = match reference {
                Some(r) => vec![(reference_label(name(r.book), &r).into(), "".into(), r)],
                None => verses
                    .inspect_err(|e| log::error!("{e:#}"))
                    .unwrap_or_default()
                    .into_iter()
                    .map(|v| {
                        let label = format!("{} {}:{}", name(v.book), v.chapter, v.verse);
                        let r = Reference { book: v.book, chapter: v.chapter, verse_start: Some(v.verse), verse_end: None };
                        (label.into(), excerpt(&v.text, 70).into(), r)
                    })
                    .collect(),
            };
            if let Some(p) = &mut this.palette {
                p.query = query;
                p.songs = songs.inspect_err(|e| log::error!("{e:#}")).unwrap_or_default();
                p.passages = passages;
                p.search = None;
            }
            cx.notify();
        }, cx);
        if let Some(p) = &mut self.palette {
            p.search = search;
        }
    }

    fn palette_confirm(&mut self, at: IndexPath, window: &mut Window, cx: &mut Context<Self>) {
        // Enter straight after typing: the rows for the text as typed, now, where the palette's selection lands.
        if let Some(p) = &mut self.palette
            && p.search.take().is_some()
        {
            let query = p.state.read(cx).query(cx);
            self.palette_query(&query, true, cx);
            let (_, targets) = self.palette_groups();
            if let Some(p) = &mut self.palette {
                p.targets = targets;
            }
        }
        let target = self.palette.as_ref().and_then(|p| {
            p.targets.get(at.section)?.get(at.row).or_else(|| p.targets.first()?.first()).cloned()
        });
        self.close_palette(window, cx);
        match target {
            Some(Target::Song(id)) => {
                if let Some(song) = self.full_song(id) {
                    self.cue_song(song, window, cx);
                }
            }
            Some(Target::Passage(r)) => self.cue_passage(r, window, cx),
            Some(Target::Entry(ix)) => self.load_entry(ix, window, cx),
            Some(Target::Black) => self.toggle_black(cx),
            Some(Target::Logo) => self.toggle_logo(window, cx),
            Some(Target::Action) | None => {}
        }
    }

    /// The palette's groups for the current query, and what each row does.
    fn palette_groups(&self) -> (Vec<CommandGroup>, Vec<Vec<Target>>) {
        let Some(p) = &self.palette else { return (vec![], vec![]) };
        let q = p.query.as_str();
        let mut groups: Vec<(SharedString, Vec<(CommandItem, Target)>)> = vec![];
        let songs = p.songs.iter().map(|s| {
            let item = palette_row(IconName::Music, s.title.clone().into(), s.author.clone().into(), q);
            (item, Target::Song(s.id))
        });
        groups.push((t!("Songs").into(), songs.collect()));
        // The translation once, in the heading, rather than on every row.
        let bible = match self.bibles.get(self.bible_ix) {
            Some((_, version)) => format!("{} · {version}", t!("Bible")).into(),
            None => t!("Bible").into(),
        };
        let passages = p.passages.iter().map(|(label, text, r)| {
            (palette_row(IconName::BookOpen, label.clone(), text.clone(), q), Target::Passage(r.clone()))
        });
        groups.push((bible, passages.collect()));
        // Headers aren't loadable; items keep the service list's numbers.
        let numbers = service::item_numbers(&self.service);
        let entries = self.service.iter().zip(numbers).enumerate().filter_map(|(ix, (e, n))| {
            let n = n.filter(|_| matches(q, &e.label) || matches(q, &e.detail))?;
            let item = palette_row(IconName::ListOrdered, format!("{n}. {}", e.label).into(), e.detail.clone(), q);
            Some((item, Target::Entry(ix)))
        });
        groups.push((t!("Service").into(), entries.collect()));
        let actions: [(&str, Option<Box<dyn Action>>); 20] = [
            (tk!("Black|screen"), None),
            (tk!("Logo"), None),
            (tk!("Quick text"), Some(Box::new(controls::QuickText))),
            (shortcut("secondary-l"), Some(Box::new(controls::ToggleLock))),
            (tk!("Show test pattern"), Some(Box::new(controls::ShowTestPattern))),
            (tk!("Identify displays"), Some(Box::new(controls::IdentifyDisplays))),
            (tk!("Clear"), Some(Box::new(ToggleClear))),
            (tk!("Show or hide outputs"), Some(Box::new(ToggleOutput))),
            (tk!("Toggle stage display"), Some(Box::new(ToggleStage))),
            (tk!("Connect a phone or screen…"), Some(Box::new(ConnectDevices))),
            (tk!("Start/pause sermon timer"), Some(Box::new(ToggleSermonTimer))),
            (tk!("Next service item"), Some(Box::new(NextItem))),
            (tk!("Previous service item"), Some(Box::new(PrevItem))),
            (shortcut("secondary-n"), Some(Box::new(NewSong))),
            (tk!("Open settings"), Some(Box::new(OpenSettings))),
            (tk!("Print…"), Some(Box::new(print::Print))),
            (shortcut("secondary-1"), Some(Box::new(ShowSongs))),
            (shortcut("secondary-2"), Some(Box::new(ShowBible))),
            (shortcut("secondary-3"), Some(Box::new(ShowService))),
            (shortcut("secondary-/"), Some(Box::new(shortcuts::ShowShortcuts))),
        ];
        // Print only where this system can (`platform::PRINT`); elsewhere ⌘P answers with a notice.
        let actions = actions.into_iter().filter(|(label, _)| crate::platform::PRINT || *label != tk!("Print…"));
        let actions = actions.chain(output_layers::palette_actions());
        // Sermon Listener rows.
        let actions = actions.into_iter().chain(listener::palette_actions());
        // Black and Logo have no Action: "." and "l" are read in `on_key`, so their rows draw their own key.
        // Labels are English keys (from `tk!` here, the shortcuts sheet, the layers and the listener).
        let locale = rust_i18n::locale();
        let actions = actions.filter(|(label, _)| label_matches(q, label, &locale)).map(|(label, action)| match action {
            Some(action) => (CommandItem::new().label(t!(label)).action(action), Target::Action),
            None => {
                let (key, target) = if label == tk!("Black|screen") { (".", Target::Black) } else { ("L", Target::Logo) };
                let row = move |_: &mut Window, _: &mut App| {
                    h_flex().flex_1().items_center().child(t!(label)).child(div().ml_auto().child(Kbd::label(key)))
                };
                (CommandItem::new().label(t!(label)).child(row), target)
            }
        });
        groups.push((t!("Actions").into(), actions.collect()));

        groups
            .into_iter()
            .filter(|(_, rows)| !rows.is_empty())
            .map(|(label, rows)| {
                let (items, targets): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
                (CommandGroup::new().label(label).items(items), targets)
            })
            .unzip()
    }

    /// The open palette, drawn over the whole operator window; a click outside closes it.
    pub(super) fn render_palette(&mut self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (groups, targets) = self.palette_groups();
        let palette = self.palette.as_mut()?;
        palette.targets = targets;
        let this = cx.entity().downgrade();
        let (on_query, on_confirm, on_cancel) = (this.clone(), this.clone(), this);
        let command = groups
            .into_iter()
            .fold(Command::new(&palette.state), Command::group)
            .large()
            .filterable(false)
            .placeholder(t!("Search songs, Bible, service items and actions"))
            .max_h(px(420.))
            .shadow_lg()
            .empty(|_, _, cx| {
                div().p_4().text_sm().text_color(cx.theme().muted_foreground).child(t!("Nothing matches"))
            })
            .on_query(move |query, _, cx| _ = on_query.update(cx, |this, cx| this.palette_query(query, false, cx)))
            .on_confirm(move |at, window, cx| _ = on_confirm.update(cx, |this, cx| this.palette_confirm(at, window, cx)))
            .on_cancel(move |window, cx| _ = on_cancel.update(cx, |this, cx| this.close_palette(window, cx)));
        Some(deferred(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .justify_center()
                .bg(black().opacity(0.3))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.close_palette(window, cx)))
                .child(
                    div()
                        .track_focus(&palette.focus)
                        .mt(px(72.))
                        .w(px(600.))
                        .h_auto()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(command),
                ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{Reference, excerpt, label_matches, matches, reference_label};

    #[test]
    fn every_word_must_match() {
        assert!(matches("", "Amazing Grace"));
        assert!(matches("grace AMAZ", "Amazing Grace"));
        assert!(!matches("grace love", "Amazing Grace"));
    }

    #[test]
    fn commands_are_found_in_the_language_showing_and_in_english() {
        assert!(label_matches("rápido", "Quick text", "es"));
        assert!(label_matches("quick", "Quick text", "es"));
        assert!(!label_matches("rápido", "Quick text", "en"));
    }

    #[test]
    fn labels_and_excerpts() {
        let r = |verse_start, verse_end| Reference { book: 43, chapter: 3, verse_start, verse_end };
        assert_eq!(reference_label("John", &r(None, None)), "John 3");
        assert_eq!(reference_label("John", &r(Some(16), None)), "John 3:16");
        assert_eq!(reference_label("John", &r(Some(16), Some(18))), "John 3:16–18");
        assert_eq!(reference_label("John", &r(Some(16), Some(16))), "John 3:16");
        assert_eq!(reference_label("John", &r(Some(16), Some(u32::MAX))), "John 3:16 to the end");
        assert_eq!(excerpt("For God so loved", 7), "For God…");
        assert_eq!(excerpt("Jesus wept", 70), "Jesus wept");
    }
}
