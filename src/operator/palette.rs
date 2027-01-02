//! It lives inside the operator's element tree, not in a Dialog, so its actions reach the operator, its key hints
//! come from the operator's bindings and its field keeps the slide keys off (`SLIDE_KEYS`). Nothing in it shows a
//! slide: loading only cues.
use super::*;
use super::scripture::Asked;
use crate::bible::{self, Reference};
pub(super) use crate::bible::reference_label;
use gpui_kit::base::actions::Confirm;
use gpui_kit::component::IndexPath;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};

actions!(operator, [TogglePalette]);

const MAX_HITS: usize = 8;
const MIN_VERSE_QUERY: usize = 3;
const PALETTE_RADIUS: Pixels = parts::PANEL;
const PALETTE_PAD: f32 = 8.;
/// The kit's list, in points: its edge, a group's heading and a `palette_row`.
const LIST_PAD: f32 = 4.;
const HEADING_H: f32 = 32.;
const ROW_H: f32 = 46.;

pub(super) struct Palette {
    state: Entity<CommandState>,
    /// Tells whether focus is still inside when it closes.
    focus: FocusHandle,
    query: String,
    /// Each with the lyric line it was found by, if its lyrics did.
    songs: Vec<(SongHead, Option<SharedString>)>,
    /// The line that tells each of them from another with its title and writers.
    telling_lines: HashMap<i64, SharedString>,
    /// The songs only come close to what was typed: their group goes last, so Enter never takes a guess first.
    close: bool,
    pub guessed: Option<(Guess, Asked)>,
    /// Reference label, verse excerpt, reference.
    passages: Vec<(SharedString, SharedString, Reference)>,
    recent: Vec<(place::Recent, service::Entry)>,
    picks: Picks,
    /// What each row does, by group and row, as last rendered.
    targets: Vec<Vec<Target>>,
}

/// What a pick is for.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Picks {
    Open,
    /// In place of this service item.
    Replace(i64),
    /// A song or a passage for the service, after the selected item.
    AddSong,
    AddPassage,
    AddMedia,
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
    /// Of the media files.
    Media(i64),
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

/// Where `text` has a word of `query`, in order and apart.
fn found(query: &str, text: &str) -> Vec<Range<usize>> {
    // Each lowercase character, and where in `text` the one it is of starts and ends.
    let mut lower = String::new();
    let mut from = vec![];
    for (at, c) in text.char_indices() {
        for l in c.to_lowercase() {
            lower.push(l);
            from.extend(std::iter::repeat_n(at..at + c.len_utf8(), l.len_utf8()));
        }
    }
    let query = query.to_lowercase();
    let mut ranges: Vec<Range<usize>> = query
        .split_whitespace()
        .flat_map(|word| lower.match_indices(word).map(|(at, word)| from[at].start..from[at + word.len() - 1].end).collect::<Vec<_>>())
        .collect();
    ranges.sort_by_key(|range| range.start);
    ranges.into_iter().fold(vec![], |mut apart: Vec<Range<usize>>, range| {
        match apart.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => apart.push(range),
        }
        apart
    })
}

/// `text` with the words looked for bold and underlined.
fn lit(text: &SharedString, query: &str) -> StyledText {
    let style = HighlightStyle {
        font_weight: Some(FontWeight::EXTRA_BOLD),
        underline: Some(UnderlineStyle { thickness: px(2.), color: None, wavy: false }),
        ..Default::default()
    };
    StyledText::new(text.clone()).with_highlights(found(query, text).into_iter().map(|range| (range, style)))
}

/// At a row's right end.
enum End {
    /// Other words of what it finds, `"` around those that are a song's or the Bible's.
    Words(SharedString, bool),
    Key(&'static str),
    /// The key of the row's own Action, as it is where the palette has the focus.
    Binding(Box<dyn Action>, FocusHandle),
}

fn palette_row(icon: Option<IconName>, main: SharedString, end: End, query: &str) -> CommandItem {
    let query = query.to_string();
    let label = match &end {
        End::Words(more, _) if !more.is_empty() => format!("{main} · {more}").into(),
        _ => main.clone(),
    };
    CommandItem::new().label(label).child(move |window, cx| {
        let quiet = crate::look::palette(cx).secondary;
        h_flex()
            .flex_1()
            .min_w_0()
            .h(scaled(parts::NORMAL))
            .gap_3()
            .typed(Type::Name)
            .children(icon.map(|icon| Icon::new(icon).flex_none()))
            .child(div().min_w_0().max_w(relative(0.7)).flex_none().truncate().child(lit(&main, &query)))
            .child(div().flex_1().min_w_0().text_right().truncate().map(|d| match &end {
                End::Words(more, _) if more.is_empty() => d,
                End::Words(more, quoted) => {
                    let more = if *quoted { format!("\"{more}\"").into() } else { more.clone() };
                    d.typed(Type::Small).text_color(quiet).child(lit(&more, &query))
                }
                End::Key(key) => d.child(h_flex().justify_end().child(parts::key_cap(*key, cx))),
                End::Binding(action, focus) => {
                    let bound = window.highest_precedence_binding_for_action_in(&**action, focus);
                    let key = bound.and_then(|bound| Some(key_label(&bound.keystrokes().first()?.unparse(cx.platform_info().os))));
                    d.child(h_flex().justify_end().children(key.map(|key| parts::key_cap(key, cx))))
                }
            }))
    })
}

/// How high the whole list is, in points at the Normal text size. `groups`: the rows of each.
fn list_end(groups: &[usize]) -> f32 {
    2. * LIST_PAD + groups.iter().map(|&rows| HEADING_H + rows as f32 * ROW_H).sum::<f32>()
}

/// Under `most`, in points: where the list ends inside a row, below its words, so it shows that more follows. `groups`:
/// the rows of each.
fn list_height(groups: &[usize], most: f32) -> f32 {
    let mut top = LIST_PAD;
    let mut ends = vec![];
    for rows in groups {
        top += HEADING_H;
        ends.extend((0..*rows).map(|n| top + (n as f32 + 0.75) * ROW_H));
        top += *rows as f32 * ROW_H;
    }
    if top + LIST_PAD <= most { most } else { ends.into_iter().rfind(|end| *end <= most).unwrap_or(most) }
}

impl Operator {
    pub(super) fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            return self.close_palette(window, cx);
        }
        self.open_palette(Picks::Open, window, cx);
    }

    pub(super) fn open_palette(&mut self, picks: Picks, window: &mut Window, cx: &mut Context<Self>) {
        let state = cx.new(|cx| CommandState::new(window, cx));
        state.update(cx, |state, cx| state.focus(window, cx));
        let focus = cx.focus_handle();
        let recent = self.recent_entries();
        self.palette = Some(Palette {
            state,
            focus,
            query: String::new(),
            songs: vec![],
            telling_lines: HashMap::new(),
            close: false,
            guessed: None,
            passages: vec![],
            recent,
            picks,
            targets: vec![],
        });
        self.choose_no_action(window, cx);
        // A misspelled search needs them on this thread: read before it, off this thread.
        let words = |db: &crate::db::Db| db.song_words().map(drop);
        let read = self.search_library(false, words, |_, read, _| _ = read.inspect_err(|e| log::error!("{e:#}")), cx);
        read.into_iter().for_each(Task::detach);
        cx.notify();
    }

    /// Enter by habit in the empty box must not change what the audience sees: with nothing to go back to and no service,
    /// only actions are listed, and none of them is chosen.
    fn choose_no_action(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.palette else { return };
        if p.picks == Picks::Open && p.recent.is_empty() && !self.service.iter().any(|e| e.item.is_presentable()) {
            p.state.update(cx, |state, cx| state.set_selected_index(None, window, cx));
        }
    }

    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(palette) = self.palette.take()
            && palette.focus.contains_focused(window, cx)
        {
            self.rest_focus(window, cx);
        }
        self.palette_close_search = None;
        cx.notify();
    }

    /// Searches on this thread: the kit's Enter runs the highlighted row's Action from the rows as drawn, before
    /// `on_confirm`, so rows still waiting for an answer could run two rows' actions. Only the closest verses come
    /// later: below all others, so no row drawn before moves.
    fn palette_query(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        let query = query.trim();
        if query.is_empty() {
            self.choose_no_action(window, cx);
        }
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
        let alike = songs::alike(&songs).into_iter();
        let telling_lines = alike.filter_map(|id| Some((id, self.telling_line(id, &songs)?))).collect();
        let songs = songs.into_iter().map(|song| {
            let line = self.found_line(&song, query, close);
            (song, line)
        }).collect();
        if let Some(p) = &mut self.palette {
            p.query = query.to_string();
            p.songs = songs;
            p.telling_lines = telling_lines;
            p.close = close;
            p.guessed = guessed;
            p.passages = passages;
        }
        self.redraw([Some(&self.panes.palette)], cx);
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
            }
            this.redraw([Some(&this.panes.palette)], cx);
        }, cx);
    }

    /// Whether Enter, pressed now, is no answer yet to the guess it would take.
    fn palette_holds_enter(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(p) = &mut self.palette else { return false };
        let target = p.state.read(cx).selected_index().and_then(|at| p.targets.get(at.section)?.get(at.row));
        if !matches!(target, Some(Target::Guess(_))) {
            return false;
        }
        self.panes.palette.update(cx, |_, cx| cx.notify());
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
        let picks = self.palette.as_ref().map_or(Picks::Open, |p| p.picks);
        self.close_palette(window, cx);
        if let Some(target) = target.as_ref().filter(|_| picks != Picks::Open) {
            return self.pick_for_service(picks, target, window, cx);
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
            Some(Target::Media(_) | Target::Action) | None => {}
        }
    }

    fn pick_for_service(&mut self, picks: Picks, target: &Target, window: &mut Window, cx: &mut Context<Self>) {
        let item = match target {
            Target::Song(song, _) => self.full_song(*song).map(|song| Item::song(song.id, song.title.clone())),
            Target::Passage(r) | Target::Guess(r) => match self.bibles.get(self.bible_ix).map(|b| self.opening_words(b.0, r)) {
                Some(Err(missing)) => return Notice::warning(missing).show(window, cx),
                _ => self.passage(r),
            },
            Target::Media(id) => self.media_item(*id),
            _ => None,
        };
        match (item, picks) {
            (Some(item), Picks::Replace(id)) => self.replace_item(id, item, window, cx),
            (Some(item), _) => _ = self.add_to_service(item, window, cx),
            _ => {}
        }
    }

    fn palette_groups(&self, cx: &mut App) -> (Vec<CommandGroup>, Vec<Vec<Target>>) {
        let Some(p) = &self.palette else { return (vec![], vec![]) };
        let q = p.query.as_str();
        let mut groups: Vec<(SharedString, Vec<(CommandItem, Target)>)> = vec![];
        let recent = p.recent.iter().filter(|_| q.is_empty()).map(|(recent, e)| {
            let icon = match e.item {
                Item::Song { .. } => IconName::Music,
                Item::Passage { .. } => IconName::BookOpen,
                _ => IconName::ListOrdered,
            };
            (palette_row(Some(icon), e.label.clone(), End::Words(e.detail.clone(), false), q), Target::Recent(recent.clone()))
        });
        groups.push((t!("Recent").into(), recent.collect()));
        let songs = p.songs.iter().map(|(s, line)| {
            let words = line.as_ref().or(p.telling_lines.get(&s.id));
            let more = End::Words(words.cloned().unwrap_or_else(|| s.author.clone().into()), words.is_some());
            (palette_row(Some(IconName::Music), s.title.clone().into(), more, q), Target::Song(s.id, line.clone()))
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
            (palette_row(Some(IconName::BookOpen), label.clone(), End::Words(text.clone(), !text.is_empty()), lit), target(r.clone()))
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
            let item = palette_row(Some(IconName::ListOrdered), format!("{n}. {}", e.label).into(), End::Words(e.detail.clone(), false), q);
            Some((item, Target::Entry(ix)))
        });
        groups.push((t!("Service").into(), entries.collect()));
        let on = |on: bool, off_label: &'static str, on_label: &'static str| if on { on_label } else { off_label };
        let shown = self.output_open(cx) || self.output_waiting();
        let (live, layers) = (self.live.read(cx), self.layers(cx));
        let logo = matches!(self.over, Some(controls::Override::Logo { .. }));
        type Row = (&'static str, Option<Box<dyn Action>>);
        let harmless: [Row; 16] = [
            (tk!("Resume where you stopped"), Some(Box::new(place::Resume))),
            (tk!("Next service item"), Some(Box::new(NextItem))),
            (tk!("Previous service item"), Some(Box::new(PrevItem))),
            (tk!("Edit this slide"), Some(Box::new(EditSlide))),
            (shortcut("secondary-n"), Some(Box::new(NewSong))),
            (tk!("New service from a list…"), Some(Box::new(order::NewServiceFromList))),
            (tk!("Print…"), Some(Box::new(print::Print))),
            (shortcut("secondary-1"), Some(Box::new(ShowSongs))),
            (shortcut("secondary-2"), Some(Box::new(ShowBible))),
            (shortcut("secondary-3"), Some(Box::new(ShowService))),
            (tk!("Media tab"), Some(Box::new(ShowMedia))),
            (tk!("Open Settings"), Some(Box::new(OpenSettings))),
            (shortcut("secondary-/"), Some(Box::new(shortcuts::ShowShortcuts))),
            (tk!("Connect a phone or screen…"), Some(Box::new(ConnectDevices))),
            (
                on(self.sermon_timer_runs(), tk!("Start the sermon timer"), tk!("Pause the sermon timer")),
                Some(Box::new(ToggleSermonTimer)),
            ),
            (on(self.practice.is_some(), tk!("Practice"), tk!("End practice")), Some(Box::new(practice::TogglePractice))),
        ];
        // What the audience or the band sees changes with these.
        let video = self.live_video(cx).map(|(_, _, video)| video);
        let live: [Row; 14] = [
            (on(self.cleared, tk!("Clear text"), tk!("Show the text again")), Some(Box::new(ToggleClear))),
            (on(live.black, tk!("Black|screen"), tk!("Back from black")), None),
            (on(logo, tk!("Show the logo"), tk!("Hide the logo")), None),
            (tk!("Text instead of the slide…"), Some(Box::new(controls::QuickText))),
            (on(self.output_locked, tk!("Lock the output"), tk!("Unlock the output")), Some(Box::new(controls::ToggleLock))),
            (on(shown, tk!("Start projecting"), tk!("Stop projecting")), Some(Box::new(ToggleOutput))),
            (
                on(self.stage_display.is_some(), tk!("Show the stage display"), tk!("Hide the stage display")),
                Some(Box::new(ToggleStage)),
            ),
            (tk!("Show test pattern"), Some(Box::new(controls::ShowTestPattern))),
            (tk!("Show a number on each screen"), Some(Box::new(controls::IdentifyDisplays))),
            (tk!("Message over the slide…"), Some(Box::new(output_layers::OpenMessages))),
            (tk!("Hide audience message"), Some(Box::new(output_layers::HideMessage))),
            (on(layers.overlay.is_some(), tk!("Show the corner logo"), tk!("Hide the corner logo")), Some(Box::new(output_layers::ToggleOverlay))),
            (
                on(layers.hide_background, tk!("Clear background"), tk!("Show the background again")),
                Some(Box::new(output_layers::ToggleClearBackground)),
            ),
            (
                on(video.as_ref().is_some_and(|video| video.plays()), tk!("Play the video"), tk!("Pause the video")),
                Some(Box::new(ToggleVideo)),
            ),
        ];
        let clear_all: Row = (tk!("Clear all"), Some(Box::new(output_layers::ClearAll)));
        let (listen, captions) = listener::palette_actions(self.listener.listening(), layers.captions.is_some());
        let resumes = self.places.offer.is_some();
        let editable = self.slides_editable() && self.live_ix.or(self.cue).is_some();
        let not_now = |label: &str| {
            !crate::platform::PRINT && label == tk!("Print…")
                || video.is_none() && [tk!("Play the video"), tk!("Pause the video")].contains(&label)
                || !resumes && label == tk!("Resume where you stopped")
                || !editable && label == tk!("Edit this slide")
        };
        let actions = harmless.into_iter().chain(listen).chain(live).chain([clear_all]).chain(captions)
            .filter(|(label, _)| !not_now(label));
        // Black and Logo name their one key, not the chord Black has as well.
        // Labels are English keys (from `tk!` here, the shortcuts sheet and the listener).
        let locale = rust_i18n::locale();
        let actions = actions.filter(|(label, _)| label_matches(q, label, &locale)).map(|(label, action)| match action {
            Some(action) => {
                let end = End::Binding(action.boxed_clone(), p.focus.clone());
                (palette_row(None, t!(label).into(), end, q).action(action), Target::Action)
            }
            None => {
                let black = [tk!("Black|screen"), tk!("Back from black")].contains(&label);
                let (key, target) = if black { (".", Target::Black) } else { ("L", Target::Logo) };
                (palette_row(None, t!(label).into(), End::Key(key), q), target)
            }
        });
        groups.push((t!("Actions").into(), actions.collect()));
        groups.push((t!("Closest matches").into(), close_songs));
        groups.push((guess, guessed));

        if p.picks != Picks::Open {
            for (_, rows) in &mut groups {
                rows.retain(|(_, target)| {
                    p.picks != Picks::AddMedia && matches!(target, Target::Song(..) | Target::Passage(_) | Target::Guess(_))
                });
            }
        }
        if p.picks == Picks::AddMedia {
            let rows = self.media_named(q).map(|(id, name, detail)| {
                (palette_row(Some(IconName::Images), name.into(), End::Words(detail.into(), false), q), Target::Media(id))
            });
            groups.push((t!("Media").into(), rows.collect()));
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

    pub(super) fn render_palette(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        const NAME: usize = 30;
        let (groups, targets) = self.palette_groups(cx);
        let picks = self.palette.as_ref()?.picks;
        let placeholder = match picks {
            Picks::Open => t!("Search everything: songs, Bible, service items and actions"),
            Picks::Replace(id) => {
                let name = self.ix_of(Some(id)).map_or(String::new(), |ix| excerpt(&self.service[ix].label, NAME));
                t!("Replace \"%{name}\" with…", name = name)
            }
            Picks::AddSong => t!("Add a song: its title or words"),
            Picks::AddPassage => t!("Add a Bible passage: John 3:16 or words"),
            Picks::AddMedia => t!("Add media: the file's name"),
        };
        let palette = self.palette.as_mut()?;
        let nothing = match picks {
            Picks::Open => t!("Nothing matches"),
            _ if !palette.query.is_empty() => t!("Nothing matches"),
            _ => t!("Type a song's title or words, or a Bible reference"),
        };
        let rows: Vec<usize> = targets.iter().map(Vec::len).collect();
        palette.targets = targets.clone();
        let again = palette.guessed.as_ref().is_some_and(|(_, asked)| asked.again);
        let this = cx.entity().downgrade();
        let (on_query, on_confirm, on_cancel) = (this.clone(), this.clone(), this);
        let top = if Frame::of(window).small() { 64. } else { 120. };
        let most = px(420.).min(window.viewport_size().height - px(top) - scaled_px(130., cx));
        let k = f32::from(scaled_px(1., cx));
        let height = list_height(&rows, f32::from(most) / k) * k;
        let more = height < list_end(&rows) * k;
        let command = groups
            .into_iter()
            .fold(Command::new(&palette.state), Command::group)
            .large()
            .filterable(false)
            .placeholder(placeholder)
            .max_h(px(height))
            .bordered(false)
            .rounded(PALETTE_RADIUS - px(PALETTE_PAD))
            .empty(move |_, _, cx| {
                div().p_4().typed(Type::Body).text_color(crate::look::secondary(false, cx)).child(nothing.clone())
            })
            .on_query(move |query, window, cx| _ = on_query.update(cx, |this, cx| this.palette_query(query, window, cx)))
            .on_confirm(move |at, window, cx| _ = on_confirm.update(cx, |this, cx| this.palette_confirm(at, window, cx)))
            .on_cancel(move |window, cx| _ = on_cancel.update(cx, |this, cx| this.close_palette(window, cx)));
        let command = command.footer(move |state, _, cx| {
            let target = state.selected_index().and_then(|at| targets.get(at.section)?.get(at.row));
            let enter = target.map(|target| match (picks, target) {
                (Picks::Replace(_), _) => t!("replace"),
                (Picks::AddSong | Picks::AddPassage | Picks::AddMedia, _) => t!("add"),
                (_, Target::Black | Target::Logo | Target::Action) => t!("do it"),
                _ => t!("open"),
            });
            let hints = [("↑↓", (!targets.is_empty()).then(|| t!("choose"))), ("Enter", enter), ("Esc", Some(t!("close")))];
            let hints = hints.into_iter().filter_map(|(key, what)| Some(frame::key_hint(key, what?, cx)));
            // The row the list ends in goes out under it, as in Settings.
            let solid = crate::look::palette(cx).popup;
            let end = linear_gradient(180., linear_color_stop(Rgba { a: 0., ..solid }, 0.), linear_color_stop(solid, 1.));
            h_flex()
                .relative()
                .when(more, |d| d.child(div().absolute().left_0().right_0().bottom_full().h(scaled(0.6 * ROW_H)).bg(end)))
                .gap_5()
                .px_3()
                .py_2()
                .border_t_1()
                .border_color(cx.theme().border)
                .children(hints)
                .when(again, |d| d.child(div().flex_1().text_right().typed(Type::Body).child(t!("Press Enter again to choose it"))))
        });
        let colors = crate::look::palette(cx);
        Some(deferred(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .justify_center()
                .items_start()
                .bg(colors.shade)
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
                        .mt(px(top))
                        .w(scaled(640.))
                        .h_auto()
                        .p(px(PALETTE_PAD))
                        .rounded(PALETTE_RADIUS)
                        .bg(colors.popup)
                        .border_1()
                        .border_color(colors.popup_line)
                        .shadow_xl()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(command),
                ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{Reference, excerpt, found, label_matches, list_height, matches, reference_label};

    #[test]
    fn every_word_must_match() {
        assert!(matches("", "Amazing Grace"));
        assert!(matches("grace AMAZ", "Amazing Grace"));
        assert!(!matches("grace love", "Amazing Grace"));
    }

    #[test]
    fn the_words_looked_for_are_marked() {
        let marked = |query: &str, text: &str| found(query, text).into_iter().map(|r| text[r].to_string()).collect::<Vec<_>>();
        assert_eq!(marked("grace am", "Amazing Grace"), ["Am", "Grace"]);
        // Overlapping and touching ones are one.
        assert_eq!(marked("gra race", "Amazing grace"), ["grace"]);
        assert_eq!(marked("o", "Come, Thou Fount"), ["o", "o", "o"]);
        assert!(marked("", "Amazing Grace").is_empty() && marked("love", "Amazing Grace").is_empty());
        // Lowercase is longer here, and shorter there.
        assert_eq!(marked("i", "İstanbul"), ["İ"]);
        assert_eq!(marked("x", "ẞx"), ["x"]);
    }

    #[test]
    fn commands_are_found_in_the_language_showing_and_in_english() {
        assert!(label_matches("rápido", "Quick text", "es"));
        assert!(label_matches("quick", "Quick text", "es"));
        assert!(!label_matches("rápido", "Quick text", "en"));
    }

    #[test]
    fn the_list_ends_inside_a_row() {
        assert_eq!(list_height(&[3], 420.), 420.);
        // The first row is at 36, the third, after another heading, at 160.
        assert_eq!(list_height(&[2, 20], 200.), 160. + 34.5);
        assert_eq!(list_height(&[2, 20], 194.), 36. + 46. + 34.5);
        assert_eq!(list_height(&[9], 40.), 40.);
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
