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
    /// Each with the lyric line it was found by, if its lyrics did.
    songs: Vec<(SongHead, Option<SharedString>)>,
    /// The songs only come close to what was typed: their group goes last, so Enter never takes a guess first.
    close: bool,
    /// Reference label, verse excerpt, reference.
    passages: Vec<(SharedString, SharedString, Reference)>,
    /// What was on screen before, as the palette opened.
    recent: Vec<(place::Recent, service::Entry)>,
    /// The service item a song or passage picked here takes the place of (*Replace with…*): nothing else is listed then.
    replacing: Option<i64>,
    /// What each row does, by group and row, as last rendered.
    targets: Vec<Vec<Target>>,
}

#[derive(Clone)]
enum Target {
    /// A song by id, read whole when it is cued, and the lyric line it was found by.
    Song(i64, Option<SharedString>),
    Passage(Reference),
    Recent(place::Recent),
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
pub(super) fn excerpt(text: &str, max: usize) -> String {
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
        self.open_palette(None, window, cx);
    }

    /// A row's *Replace with…*: the palette with songs and passages only, for the place of service item `id`.
    pub(super) fn pick_replacement(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette(Some(id), window, cx);
    }

    fn open_palette(&mut self, replacing: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let state = cx.new(|cx| CommandState::new(window, cx));
        state.update(cx, |state, cx| state.focus(window, cx));
        let focus = cx.focus_handle();
        let recent = self.recent_entries();
        self.palette = Some(Palette {
            state,
            focus,
            query: String::new(),
            songs: vec![],
            close: false,
            passages: vec![],
            recent,
            replacing,
            targets: vec![],
        });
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

    /// Re-runs the song and Bible searches for what was typed.
    fn palette_query(&mut self, query: &str, cx: &mut Context<Self>) {
        let query = query.trim();
        let mut songs = match query {
            "" => vec![],
            q => self.db.search_song_heads(q, MAX_HITS).inspect_err(|e| log::error!("{e:#}")).unwrap_or_default(),
        };
        let passages = match self.bibles.get(self.bible_ix) {
            Some(_) if query.is_empty() => vec![],
            Some(&(bible, _)) => match bible::parse_reference(query, &self.books) {
                Some(r) => {
                    let book = self.books.iter().find(|b| b.number == r.book).map_or("", |b| &b.name);
                    // Its first words, or why Enter won't find it.
                    let words = self.opening_words(bible, &r).unwrap_or_else(|missing| missing);
                    vec![(reference_label(book, &r).into(), words.into(), r)]
                }
                None if query.chars().count() < MIN_VERSE_QUERY => vec![],
                None => {
                    let hits = self.db.search_verses(bible, query, MAX_HITS).inspect_err(|e| log::error!("{e:#}"));
                    hits.unwrap_or_default()
                        .into_iter()
                        .map(|v| {
                            let book = self.books.iter().find(|b| b.number == v.book).map_or("", |b| &b.name);
                            let label = format!("{book} {}:{}", v.chapter, v.label());
                            let r = Reference { book: v.book, chapter: v.chapter, verse_start: Some(v.verse), ..Reference::default() };
                            (label.into(), excerpt(&v.text, 70).into(), r)
                        })
                        .collect()
                }
            },
            None => vec![],
        };
        let close = songs.is_empty() && passages.is_empty() && !query.is_empty();
        if close {
            songs = self.db.close_song_heads(query, MAX_HITS).inspect_err(|e| log::error!("{e:#}")).unwrap_or_default();
        }
        let songs = songs.into_iter().map(|song| {
            let line = self.found_line(&song, query, close);
            (song, line)
        }).collect();
        if let Some(p) = &mut self.palette {
            p.query = query.to_string();
            p.songs = songs;
            p.close = close;
            p.passages = passages;
        }
        cx.notify();
    }

    fn palette_confirm(&mut self, at: IndexPath, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.palette.as_ref().and_then(|p| p.targets.get(at.section)?.get(at.row).cloned());
        let replacing = self.palette.as_ref().and_then(|p| p.replacing);
        self.close_palette(window, cx);
        if let (Some(id), Some(target)) = (replacing, &target) {
            return self.replace_with(id, target, window, cx);
        }
        match target {
            Some(Target::Song(id, line)) => {
                if let Some(song) = self.full_song(id) {
                    self.cue_song(song, line, true, window, cx);
                }
            }
            Some(Target::Passage(r)) => self.cue_passage(r, true, window, cx),
            Some(Target::Recent(recent)) => self.go_back_to(recent, window, cx),
            Some(Target::Entry(ix)) => self.load_entry(ix, window, cx),
            Some(Target::Black) => self.toggle_black(cx),
            Some(Target::Logo) => self.toggle_logo(window, cx),
            Some(Target::Action) | None => {}
        }
    }

    /// Puts the song or passage picked in the place of service item `id`.
    fn replace_with(&mut self, id: i64, target: &Target, window: &mut Window, cx: &mut Context<Self>) {
        let item = match target {
            Target::Song(song, _) => self.full_song(*song).map(|song| Item::song(song.id, song.title.clone())),
            Target::Passage(r) => match self.bibles.get(self.bible_ix).map(|b| self.opening_words(b.0, r)) {
                Some(Err(missing)) => return window.push_notification(Notification::warning(missing), cx),
                _ => self.passage(r),
            },
            _ => None,
        };
        if let Some(item) = item {
            self.replace_item(id, item, window, cx);
        }
    }

    /// The palette's groups for the current query, and what each row does.
    fn palette_groups(&self) -> (Vec<CommandGroup>, Vec<Vec<Target>>) {
        let Some(p) = &self.palette else { return (vec![], vec![]) };
        let q = p.query.as_str();
        let mut groups: Vec<(SharedString, Vec<(CommandItem, Target)>)> = vec![];
        // Until something is typed: what `r` goes back to first, then what was there before it.
        let recent = p.recent.iter().filter(|_| q.is_empty()).map(|(recent, e)| {
            let icon = match e.item {
                Item::Song { .. } => IconName::Music,
                Item::Passage { .. } => IconName::BookOpen,
                _ => IconName::ListOrdered,
            };
            (palette_row(icon, e.label.clone(), e.detail.clone(), q), Target::Recent(recent.clone()))
        });
        groups.push((t!("Recent").into(), recent.collect()));
        let songs = p.songs.iter().map(|(s, line)| {
            let more = line.clone().unwrap_or_else(|| s.author.clone().into());
            (palette_row(IconName::Music, s.title.clone().into(), more, q), Target::Song(s.id, line.clone()))
        });
        let songs: Vec<_> = songs.collect();
        let (songs, close_songs) = if p.close { (vec![], songs) } else { (songs, vec![]) };
        groups.push((t!("Songs").into(), songs));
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
        let actions: [(&str, Option<Box<dyn Action>>); 25] = [
            (tk!("Resume where you stopped"), Some(Box::new(place::Resume))),
            (tk!("Black|screen"), None),
            (tk!("Logo"), None),
            (tk!("Quick text"), Some(Box::new(controls::QuickText))),
            (shortcut("secondary-l"), Some(Box::new(controls::ToggleLock))),
            (tk!("Show test pattern"), Some(Box::new(controls::ShowTestPattern))),
            (tk!("Identify displays"), Some(Box::new(controls::IdentifyDisplays))),
            (tk!("Clear"), Some(Box::new(ToggleClear))),
            (tk!("Show or hide outputs"), Some(Box::new(ToggleOutput))),
            (tk!("Practice"), Some(Box::new(practice::TogglePractice))),
            (tk!("End practice"), Some(Box::new(practice::TogglePractice))),
            (tk!("Toggle stage display"), Some(Box::new(ToggleStage))),
            (tk!("Connect a phone or screen…"), Some(Box::new(ConnectDevices))),
            (tk!("Start/pause sermon timer"), Some(Box::new(ToggleSermonTimer))),
            (tk!("Next service item"), Some(Box::new(NextItem))),
            (tk!("Previous service item"), Some(Box::new(PrevItem))),
            (tk!("Edit this slide"), Some(Box::new(EditSlide))),
            (shortcut("secondary-n"), Some(Box::new(NewSong))),
            (tk!("New service from a list…"), Some(Box::new(order::NewServiceFromList))),
            (tk!("Open settings"), Some(Box::new(OpenSettings))),
            (tk!("Print…"), Some(Box::new(print::Print))),
            (shortcut("secondary-1"), Some(Box::new(ShowSongs))),
            (shortcut("secondary-2"), Some(Box::new(ShowBible))),
            (shortcut("secondary-3"), Some(Box::new(ShowService))),
            (shortcut("secondary-/"), Some(Box::new(shortcuts::ShowShortcuts))),
        ];
        // Print only where this system can (`platform::PRINT`); elsewhere ⌘P answers with a notice.
        let actions = actions.into_iter().filter(|(label, _)| crate::platform::PRINT || *label != tk!("Print…"));
        // Resume only while the launch's offer stands.
        let resumes = self.places.offer.is_some();
        let actions = actions.filter(move |(label, _)| resumes || *label != tk!("Resume where you stopped"));
        // The live slide, else the cued one.
        let editable = self.slides_editable() && self.live_ix.or(self.cue).is_some();
        let actions = actions.filter(move |(label, _)| editable || *label != tk!("Edit this slide"));
        let not_now = if self.practice.is_some() { tk!("Practice") } else { tk!("End practice") };
        let actions = actions.filter(move |(label, _)| *label != not_now);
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
        groups.push((t!("Closest matches").into(), close_songs));

        if p.replacing.is_some() {
            for (_, rows) in &mut groups {
                rows.retain(|(_, target)| matches!(target, Target::Song(..) | Target::Passage(_)));
            }
        }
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
        let replaced = self.palette.as_ref()?.replacing.map(|id| self.ix_of(Some(id)).map_or("".into(), |ix| self.service[ix].label.clone()));
        let palette = self.palette.as_mut()?;
        palette.targets = targets;
        let (placeholder, nothing) = match replaced {
            Some(name) if palette.query.is_empty() => {
                (t!("Replace \"%{name}\" with…", name = name), t!("Type a song's title or words, or a Bible reference"))
            }
            Some(name) => (t!("Replace \"%{name}\" with…", name = name), t!("Nothing matches")),
            None => (t!("Search songs, Bible, service items and actions"), t!("Nothing matches")),
        };
        let this = cx.entity().downgrade();
        let (on_query, on_confirm, on_cancel) = (this.clone(), this.clone(), this);
        let command = groups
            .into_iter()
            .fold(Command::new(&palette.state), Command::group)
            .large()
            .filterable(false)
            .placeholder(placeholder)
            .max_h(px(420.))
            .shadow_lg()
            .empty(move |_, _, cx| {
                div().p_4().text_sm().text_color(cx.theme().muted_foreground).child(nothing.clone())
            })
            .on_query(move |query, _, cx| _ = on_query.update(cx, |this, cx| this.palette_query(query, cx)))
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
                        .w(scaled(600.))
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
        let r = |verse_start, verse_end| Reference { book: 43, chapter: 3, verse_start, verse_end, ..Reference::default() };
        assert_eq!(reference_label("John", &r(None, None)), "John 3");
        assert_eq!(reference_label("John", &r(Some(16), None)), "John 3:16");
        assert_eq!(reference_label("John", &r(Some(16), Some(18))), "John 3:16–18");
        assert_eq!(reference_label("John", &r(Some(16), Some(16))), "John 3:16");
        assert_eq!(reference_label("John", &r(Some(16), Some(u32::MAX))), "John 3:16 to the end");
        assert_eq!(excerpt("For God so loved", 7), "For God…");
        assert_eq!(excerpt("Jesus wept", 70), "Jesus wept");
    }
}
