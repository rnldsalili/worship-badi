//! It lives inside the operator's element tree, not in a Dialog, so its actions reach the operator, its key hints
//! come from the operator's bindings and its field keeps the slide keys off (`NOT_TYPING`). Nothing in it shows a
//! slide: loading only cues.
use super::*;
use super::scripture::Asked;
use crate::bible::{self, Reference};
pub(super) use crate::bible::reference_label;
use gpui_kit::component::IndexPath;
use gpui_kit::component::label::Label;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};

actions!(operator, [TogglePalette]);

const MAX_HITS: usize = 8;
const MIN_VERSE_QUERY: usize = 3;

pub(super) struct Palette {
    state: Entity<CommandState>,
    /// Tells whether focus is still inside when it closes.
    focus: FocusHandle,
    query: String,
    /// Each with the lyric line it was found by, if its lyrics did.
    songs: Vec<(SongHead, Option<SharedString>)>,
    /// The songs only come close to what was typed: their group goes last, so Enter never takes a guess first.
    close: bool,
    pub guessed: Option<(Guess, Asked)>,
    /// Reference label, verse excerpt, reference.
    passages: Vec<(SharedString, SharedString, Reference)>,
    recent: Vec<(place::Recent, service::Entry)>,
    replacing: Option<i64>,
    /// What each row does, by group and row, as last rendered.
    targets: Vec<Vec<Target>>,
}

/// Why the passages are only near what was typed: they go under a heading of their own, last.
pub(super) enum Guess {
    /// The one its misspelled book name must mean.
    Book,
    /// Verses with these words, as none has the ones typed.
    Words(SharedString),
}

#[derive(Clone)]
enum Target {
    Song(i64, Option<SharedString>),
    Passage(Reference),
    /// One of `Palette::guessed`.
    Guess(Reference),
    Recent(place::Recent),
    /// Index into `service`.
    Entry(usize),
    Black,
    Logo,
    /// The row's own Action, dispatched by the palette.
    Action,
}

fn matches(query: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    query.to_lowercase().split_whitespace().all(|w| text.contains(w))
}

/// In English too, so steps written for the English app still work.
fn label_matches(query: &str, label: &str, locale: &str) -> bool {
    matches(query, label.split('|').next().unwrap_or(label)) || matches(query, &t!(label, locale = locale))
}

fn shortcut(key: &str) -> &'static str {
    shortcuts::SHORTCUTS.iter().find(|s| s.keys.contains(&key)).map_or("", |s| s.what)
}

pub(super) fn excerpt(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", text[..at].trim_end()),
        None => text.to_string(),
    }
}

/// A custom row: the kit's default one doesn't truncate.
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
    pub(super) fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            return self.close_palette(window, cx);
        }
        self.open_palette(None, window, cx);
    }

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
            guessed: None,
            passages: vec![],
            recent,
            replacing,
            targets: vec![],
        });
        cx.notify();
    }

    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(palette) = self.palette.take()
            && palette.focus.contains_focused(window, cx)
        {
            window.focus(&self.focus, cx);
        }
        self.palette_close_search = None;
        cx.notify();
    }

    /// Searches on this thread: the kit's Enter runs the highlighted row's Action from the rows as drawn, before
    /// `on_confirm`, so rows still waiting for an answer could run two rows' actions. Only the closest verses come
    /// later: below all others, so no row drawn before moves.
    fn palette_query(&mut self, query: &str, cx: &mut Context<Self>) {
        let query = query.trim();
        let mut songs = match query {
            "" => vec![],
            q => self.db.search_song_heads(q, MAX_HITS).inspect_err(|e| log::error!("{e:#}")).unwrap_or_default(),
        };
        let passage = |bible: i64, r: Reference| {
            let book = self.books.iter().find(|b| b.number == r.book).map_or("", |b| &b.name);
            // Its first words, or why Enter won't find it.
            let words = self.opening_words(bible, &r).unwrap_or_else(|missing| missing);
            (reference_label(book, &r).into(), words.into(), r)
        };
        let mut passages = match self.bibles.get(self.bible_ix) {
            Some(_) if query.is_empty() => vec![],
            Some(&(bible, _)) => match bible::parse_reference(query, &self.books) {
                Some(r) => vec![passage(bible, r)],
                None if query.chars().count() < MIN_VERSE_QUERY => vec![],
                None => {
                    let hits = self.db.search_verses(bible, query, MAX_HITS).inspect_err(|e| log::error!("{e:#}"));
                    hits.unwrap_or_default().into_iter().map(|v| self.verse_row(v)).collect()
                }
            },
            None => vec![],
        };
        let nothing = songs.is_empty() && passages.is_empty();
        if nothing && let Some(&(bible, _)) = self.bibles.get(self.bible_ix) {
            passages.extend(self.suggested(query).map(|r| passage(bible, r)));
        }
        let guessed = (nothing && !passages.is_empty()).then(|| (Guess::Book, Asked::now()));
        let close = nothing && guessed.is_none() && !query.is_empty();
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
            p.guessed = guessed;
            p.passages = passages;
        }
        cx.notify();
        self.palette_close_search = None;
        if close && query.chars().count() >= MIN_VERSE_QUERY {
            self.find_palette_close_verses(query.to_string(), cx);
        }
    }

    fn verse_row(&self, v: Verse) -> (SharedString, SharedString, Reference) {
        let book = self.books.iter().find(|b| b.number == v.book).map_or("", |b| &b.name);
        let label = format!("{book} {}:{}", v.chapter, v.label());
        let r = Reference { book: v.book, chapter: v.chapter, verse_start: Some(v.verse), ..Reference::default() };
        (label.into(), excerpt(&v.text, 70).into(), r)
    }

    fn find_palette_close_verses(&mut self, query: String, cx: &mut Context<Self>) {
        let Some(&(bible, _)) = self.bibles.get(self.bible_ix) else { return };
        let search = move |db: &crate::db::Db| db.close_verses(bible, &query, MAX_HITS);
        self.palette_close_search = self.search_library(false, search, move |this, found, cx| {
            this.palette_close_search = None;
            let found = found.inspect_err(|e| log::error!("{e:#}")).ok().flatten();
            // Another translation chosen meanwhile.
            let Some((meant, verses)) = found.filter(|_| this.bibles.get(this.bible_ix).is_some_and(|b| b.0 == bible)) else { return };
            let passages = verses.into_iter().map(|v| this.verse_row(v)).collect();
            if let Some(p) = &mut this.palette {
                p.passages = passages;
                p.guessed = Some((Guess::Words(meant.into()), Asked::now()));
                cx.notify();
            }
        }, cx);
    }

    /// Whether Enter, pressed now, is no answer yet to the guess it would take.
    fn palette_holds_enter(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(p) = &mut self.palette else { return false };
        let target = p.state.read(cx).selected_index().and_then(|at| p.targets.get(at.section)?.get(at.row));
        if !matches!(target, Some(Target::Guess(_))) {
            return false;
        }
        cx.notify();
        // None: the row is still drawn, but another text is typed.
        !p.guessed.as_mut().is_some_and(|(_, asked)| asked.second_enter())
    }

    /// The first passage guessed for the text in ⌘K, and whether its Enter is asked for again.
    pub(super) fn palette_guess(&self) -> Option<(String, bool)> {
        let p = self.palette.as_ref()?;
        Some((p.passages.first()?.0.to_string(), p.guessed.as_ref()?.1.again))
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
            Some(Target::Passage(r) | Target::Guess(r)) => self.cue_passage(r, true, window, cx),
            Some(Target::Recent(recent)) => self.go_back_to(recent, window, cx),
            Some(Target::Entry(ix)) => self.load_entry(ix, window, cx),
            Some(Target::Black) => self.toggle_black(cx),
            Some(Target::Logo) => self.toggle_logo(window, cx),
            Some(Target::Action) | None => {}
        }
    }

    fn replace_with(&mut self, id: i64, target: &Target, window: &mut Window, cx: &mut Context<Self>) {
        let item = match target {
            Target::Song(song, _) => self.full_song(*song).map(|song| Item::song(song.id, song.title.clone())),
            Target::Passage(r) | Target::Guess(r) => match self.bibles.get(self.bible_ix).map(|b| self.opening_words(b.0, r)) {
                Some(Err(missing)) => return window.push_notification(Notification::warning(missing), cx),
                _ => self.passage(r),
            },
            _ => None,
        };
        if let Some(item) = item {
            self.replace_item(id, item, window, cx);
        }
    }

    fn palette_groups(&self) -> (Vec<CommandGroup>, Vec<Vec<Target>>) {
        let Some(p) = &self.palette else { return (vec![], vec![]) };
        let q = p.query.as_str();
        let mut groups: Vec<(SharedString, Vec<(CommandItem, Target)>)> = vec![];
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
        let bible = match self.bibles.get(self.bible_ix) {
            Some((_, version)) => format!("{} · {version}", t!("Bible")).into(),
            None => SharedString::from(t!("Bible")),
        };
        let lit = if let Some((Guess::Words(words), _)) = &p.guessed { words } else { q };
        let passages = p.passages.iter().map(|(label, text, r)| {
            let target = if p.guessed.is_some() { Target::Guess } else { Target::Passage };
            (palette_row(IconName::BookOpen, label.clone(), text.clone(), lit), target(r.clone()))
        });
        let passages: Vec<_> = passages.collect();
        let (passages, guessed) = if p.guessed.is_some() { (vec![], passages) } else { (passages, vec![]) };
        let guess: SharedString = match &p.guessed {
            Some((Guess::Words(words), _)) => format!("{bible} · {}", t!("Closest matches for \"%{words}\"", words = words)).into(),
            _ => t!("Did you mean").into(),
        };
        groups.push((bible, passages));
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
        let actions = actions.into_iter().filter(|(label, _)| crate::platform::PRINT || *label != tk!("Print…"));
        let resumes = self.places.offer.is_some();
        let actions = actions.filter(move |(label, _)| resumes || *label != tk!("Resume where you stopped"));
        let editable = self.slides_editable() && self.live_ix.or(self.cue).is_some();
        let actions = actions.filter(move |(label, _)| editable || *label != tk!("Edit this slide"));
        let not_now = if self.practice.is_some() { tk!("Practice") } else { tk!("End practice") };
        let actions = actions.filter(move |(label, _)| *label != not_now);
        let actions = actions.chain(output_layers::palette_actions());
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
        groups.push((guess, guessed));

        if p.replacing.is_some() {
            for (_, rows) in &mut groups {
                rows.retain(|(_, target)| matches!(target, Target::Song(..) | Target::Passage(_) | Target::Guess(_)));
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
        let again = palette.guessed.as_ref().is_some_and(|(_, asked)| asked.again);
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
        let command = command.when(again, |command| {
            command.footer(|_, _, cx| {
                let line = div().px_4().py_2().border_t_1().border_color(cx.theme().border).text_sm();
                line.text_color(cx.theme().muted_foreground).child(t!("Press Enter again to choose it"))
            })
        });
        Some(deferred(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .justify_center()
                .bg(crate::look::palette(cx).shade)
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.close_palette(window, cx)))
                .child(
                    div()
                        .track_focus(&palette.focus)
                        // Before the kit's own, which chooses the row; a click doesn't come this way.
                        .capture_action(cx.listener(|this, _: &Confirm, _, cx| {
                            if this.palette_holds_enter(cx) {
                                cx.stop_propagation();
                            }
                        }))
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
