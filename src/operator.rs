//! The operator window: song library and editor, bible lookup, slide list, live preview.
use crate::bible::{self, Book};
use crate::db::{Db, Song};
use crate::output::{Live, OutputView, render_slide};
use crate::song;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;

actions!(operator, [NextSlide, PrevSlide, ToggleClear]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("right", NextSlide, Some("Slides")),
        KeyBinding::new("down", NextSlide, Some("Slides")),
        KeyBinding::new("space", NextSlide, Some("Slides")),
        KeyBinding::new("pagedown", NextSlide, Some("Slides")),
        KeyBinding::new("left", PrevSlide, Some("Slides")),
        KeyBinding::new("up", PrevSlide, Some("Slides")),
        KeyBinding::new("pageup", PrevSlide, Some("Slides")),
        KeyBinding::new("escape", ToggleClear, Some("Slides")),
        KeyBinding::new("b", ToggleClear, Some("Slides")),
    ]);
}

struct SlideItem {
    label: SharedString,
    text: SharedString,
    caption: SharedString,
}

/// A bible chapter currently loaded in the slide list.
#[derive(Clone)]
struct Chapter {
    bible: i64,
    book: u32,
    chapter: u32,
}

struct SongEditor {
    id: i64,
    title: Entity<InputState>,
    author: Entity<InputState>,
    lyrics: Entity<TextareaState>,
    confirm_delete: bool,
}

pub struct Operator {
    db: Db,
    live: Entity<Live>,
    output: Option<AnyWindowHandle>,
    display_ix: usize,
    tab: usize,
    status: Option<SharedString>,

    song_search: Entity<InputState>,
    songs: Vec<Song>,
    song: Option<Song>,
    editor: Option<SongEditor>,

    bibles: Vec<(i64, String)>,
    bible_ix: usize,
    books: Vec<Book>,
    reference: Entity<InputState>,
    chapter: Option<Chapter>,
    /// Bible whose Remove button was pressed once and awaits confirmation.
    confirm_remove: Option<i64>,

    item_title: SharedString,
    slides: Vec<SlideItem>,
    live_ix: Option<usize>,
    /// Slide that the next "next" press shows (set by a bible lookup).
    cue: Option<usize>,
    cleared: bool,
    slides_focus: FocusHandle,
    slides_scroll: ScrollHandle,
}

impl Operator {
    pub fn new(db: Db, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let song_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search songs…"));
        cx.subscribe_in(&song_search, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.reload_songs(cx);
            }
        })
        .detach();
        let reference =
            cx.new(|cx| InputState::new(window, cx).placeholder("John 3:16, ps 23, 1 cor 13:4"));
        cx.subscribe_in(&reference, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.lookup(window, cx);
            }
        })
        .detach();
        cx.on_release(|_, cx| cx.quit()).detach();

        let displays = cx.displays();
        let primary = cx.primary_display().map(|d| d.id());
        let display_ix = displays.iter().position(|d| Some(d.id()) != primary).unwrap_or(0);

        let mut this = Self {
            db,
            live: cx.new(|_| Live::default()),
            output: None,
            display_ix,
            tab: 0,
            status: None,
            song_search,
            songs: vec![],
            song: None,
            editor: None,
            bibles: vec![],
            bible_ix: 0,
            books: vec![],
            reference,
            chapter: None,
            confirm_remove: None,
            item_title: "".into(),
            slides: vec![],
            live_ix: None,
            cue: None,
            cleared: false,
            slides_focus: cx.focus_handle(),
            slides_scroll: ScrollHandle::new(),
        };
        this.reload_songs(cx);
        let last_bible = this.db.setting("bible").ok().flatten().and_then(|v| v.parse().ok());
        this.reload_bibles(last_bible);
        this
    }

    fn report<T>(&mut self, result: anyhow::Result<T>) -> Option<T> {
        result.map_err(|e| self.status = Some(format!("Error: {e:#}").into())).ok()
    }

    // ---- live output -------------------------------------------------------------------

    fn show(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(slide) = self.slides.get(ix) else { return };
        self.live_ix = Some(ix);
        self.cue = None;
        self.cleared = false;
        let (text, caption) = (slide.text.clone(), slide.caption.clone());
        self.live.update(cx, |live, cx| {
            *live = Live { text, caption, ..Default::default() };
            cx.notify();
        });
        self.slides_scroll.scroll_to_item(ix);
        cx.notify();
    }

    fn next(&mut self, _: &NextSlide, _: &mut Window, cx: &mut Context<Self>) {
        let ix = match (self.cue, self.live_ix) {
            (Some(cue), _) => cue,
            (None, Some(ix)) if self.cleared => ix,
            (None, Some(ix)) => (ix + 1).min(self.slides.len().saturating_sub(1)),
            (None, None) => 0,
        };
        self.show(ix, cx);
    }

    fn prev(&mut self, _: &PrevSlide, _: &mut Window, cx: &mut Context<Self>) {
        let ix = match (self.cue, self.live_ix) {
            (Some(cue), _) => cue,
            (None, Some(ix)) if self.cleared => ix,
            (None, Some(ix)) => ix.saturating_sub(1),
            (None, None) => 0,
        };
        self.show(ix, cx);
    }

    fn toggle_clear(&mut self, _: &ToggleClear, _: &mut Window, cx: &mut Context<Self>) {
        match self.live_ix {
            Some(ix) if self.cleared => self.show(ix, cx),
            _ => {
                self.cleared = true;
                self.live.update(cx, |live, cx| {
                    *live = Live::default();
                    cx.notify();
                });
                cx.notify();
            }
        }
    }

    fn toggle_output(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.output.take()
            && handle.update(cx, |_, window, _| window.remove_window()).is_ok()
        {
            cx.notify();
            return;
        }
        let displays = cx.displays();
        let Some(display) = displays.get(self.display_ix).or(displays.first()) else { return };
        let on_operator_screen = Some(display.id()) == cx.primary_display().map(|d| d.id());
        let options = if on_operator_screen {
            // A fullscreen cover on the operator's own screen would hide the controls.
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    Some(display.id()),
                    size(px(960.), px(540.)),
                    cx,
                ))),
                titlebar: Some(TitlebarOptions { title: Some("Output".into()), ..Default::default() }),
                display_id: Some(display.id()),
                focus: false,
                ..Default::default()
            }
        } else {
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(display.bounds())),
                titlebar: None,
                kind: WindowKind::PopUp,
                display_id: Some(display.id()),
                focus: false,
                is_movable: false,
                is_resizable: false,
                ..Default::default()
            }
        };
        let live = self.live.clone();
        let task = cx.open_window(options, move |_, cx| cx.new(|cx| OutputView::new(live, cx)));
        cx.spawn(async move |this, cx| {
            let handle = task.await;
            this.update(cx, |this, cx| {
                if let Some(handle) = this.report(handle) {
                    this.output = Some(handle.into());
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn output_open(&self, cx: &mut App) -> bool {
        self.output.is_some_and(|h| h.update(cx, |_, _, _| ()).is_ok())
    }

    // ---- songs -------------------------------------------------------------------------

    fn reload_songs(&mut self, cx: &mut Context<Self>) {
        let query = self.song_search.read(cx).value();
        self.songs = self.report(self.db.search_songs(&query)).unwrap_or_default();
        cx.notify();
    }

    fn select_song(&mut self, song: Song, window: &mut Window, cx: &mut Context<Self>) {
        self.editor = None;
        self.chapter = None;
        self.item_title = song.title.clone().into();
        self.set_slides(
            song::parse_slides(&song.lyrics, &song.arrangement, 4)
                .into_iter()
                .map(|s| SlideItem { label: s.label.into(), text: s.text.into(), caption: "".into() })
                .collect(),
        );
        self.song = Some(song);
        window.focus(&self.slides_focus, cx);
        cx.notify();
    }

    fn edit_song(&mut self, song: Song, window: &mut Window, cx: &mut Context<Self>) {
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("Title").default_value(song.title));
        let author =
            cx.new(|cx| InputState::new(window, cx).placeholder("Author").default_value(song.author));
        let lyrics = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("[Verse 1]\nAmazing grace, how sweet the sound\n\n[Chorus]\n…")
                .default_value(song.lyrics)
        });
        self.editor = Some(SongEditor { id: song.id, title, author, lyrics, confirm_delete: false });
        cx.notify();
    }

    fn save_song(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = &self.editor else { return };
        let song = Song {
            id: ed.id,
            title: ed.title.read(cx).value().to_string(),
            author: ed.author.read(cx).value().to_string(),
            lyrics: ed.lyrics.read(cx).value().to_string(),
            ..Default::default()
        };
        if let Some(id) = self.report(self.db.save_song(&song)) {
            self.status = Some("Song saved".into());
            self.reload_songs(cx);
            self.select_song(Song { id, title: song.title.trim().into(), ..song }, window, cx);
        }
        cx.notify();
    }

    fn delete_song(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = &mut self.editor else { return };
        if !ed.confirm_delete {
            ed.confirm_delete = true;
        } else {
            let id = ed.id;
            if self.report(self.db.delete_song(id)).is_some() {
                self.editor = None;
                self.song = None;
                self.item_title = "".into();
                self.set_slides(vec![]);
                self.status = Some("Song deleted".into());
                self.reload_songs(cx);
            }
        }
        cx.notify();
    }

    // ---- bible -------------------------------------------------------------------------

    fn reload_bibles(&mut self, select: Option<i64>) {
        self.bibles = self.report(self.db.bibles()).unwrap_or_default();
        if let Some(id) = select {
            self.bible_ix = self.bibles.iter().position(|b| b.0 == id).unwrap_or(0);
        }
        self.bible_ix = self.bible_ix.min(self.bibles.len().saturating_sub(1));
        self.books = match self.bibles.get(self.bible_ix) {
            Some(&(id, _)) => {
                let result = self.db.set_setting("bible", &id.to_string());
                self.report(result);
                self.report(self.db.books(id)).unwrap_or_default()
            }
            None => vec![],
        };
    }

    fn remove_bible(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.confirm_remove != Some(id) {
            self.confirm_remove = Some(id);
        } else if self.report(self.db.delete_bible(id)).is_some() {
            self.confirm_remove = None;
            if self.chapter.as_ref().is_some_and(|c| c.bible == id) {
                self.chapter = None;
                self.item_title = "".into();
                self.set_slides(vec![]);
            }
            self.reload_bibles(None);
        }
        cx.notify();
    }

    fn import_bible(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import Zefania XML".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |this, cx| {
                this.status = Some("Importing bible…".into());
                cx.notify();
            });
            let parsed = cx
                .background_spawn(async move { bible::parse_zefania(&std::fs::read(&path)?) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(parsed) = this.report(parsed)
                    && let Some(id) = this.report(this.db.import_bible(&parsed))
                {
                    this.status =
                        Some(format!("Imported {} ({} verses)", parsed.name, parsed.verses.len()).into());
                    this.reload_bibles(Some(id));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn lookup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.reference.read(cx).value();
        if input.trim().is_empty() {
            return;
        }
        let Some(&(bible, _)) = self.bibles.get(self.bible_ix) else {
            self.status = Some("Import a bible first".into());
            return cx.notify();
        };
        match bible::parse_reference(&input, &self.books) {
            Some(r) => {
                self.load_chapter(Chapter { bible, book: r.book, chapter: r.chapter }, window, cx);
                if let Some(v) = r.verse_start {
                    self.cue = self.slides.iter().position(|s| s.label.as_ref() == v.to_string());
                    if let Some(cue) = self.cue {
                        self.slides_scroll.scroll_to_item(cue);
                    }
                }
            }
            None => self.status = Some(format!("Can't find \"{input}\"").into()),
        }
        cx.notify();
    }

    fn load_chapter(&mut self, ch: Chapter, window: &mut Window, cx: &mut Context<Self>) {
        let Some(verses) = self.report(self.db.verses(ch.bible, ch.book, ch.chapter)) else { return };
        if verses.is_empty() {
            self.status = Some("No such chapter in this bible".into());
            return;
        }
        let book = self.books.iter().find(|b| b.number == ch.book).map_or("", |b| &b.name);
        let version = self.bibles.iter().find(|b| b.0 == ch.bible).map_or("", |b| &b.1);
        self.item_title = format!("{book} {} — {version}", ch.chapter).into();
        let slides = verses
            .into_iter()
            .map(|v| SlideItem {
                label: v.verse.to_string().into(),
                caption: format!("{book} {}:{} ({version})", ch.chapter, v.verse).into(),
                text: v.text.into(),
            })
            .collect();
        self.set_slides(slides);
        self.editor = None;
        self.song = None;
        self.chapter = Some(ch);
        self.status = None;
        window.focus(&self.slides_focus, cx);
    }

    fn step_chapter(&mut self, delta: i32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut ch) = self.chapter.clone() else { return };
        let count = self.db.chapter_count(ch.bible, ch.book).unwrap_or(0);
        let next = ch.chapter as i32 + delta;
        if next < 1 || next as u32 > count {
            return;
        }
        ch.chapter = next as u32;
        self.load_chapter(ch, window, cx);
        cx.notify();
    }

    fn set_slides(&mut self, slides: Vec<SlideItem>) {
        self.slides = slides;
        self.live_ix = None;
        self.cue = None;
        self.slides_scroll.set_offset(point(px(0.), px(0.)));
    }

    // ---- rendering ---------------------------------------------------------------------

    fn render_toolbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let displays = cx.displays();
        let display_label = format!("Display {} of {}", self.display_ix + 1, displays.len().max(1));
        let open = self.output_open(cx);
        h_flex()
            .gap_2()
            .p_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                Button::new("output")
                    .when(open, |b| b.danger())
                    .when(!open, |b| b.primary())
                    .small()
                    .label(if open { "Close Output" } else { "Show Output" })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_output(cx))),
            )
            .child(
                Button::new("display")
                    .small()
                    .ghost()
                    .label(display_label)
                    .tooltip("Display used for output (click to change)")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.display_ix = (this.display_ix + 1) % cx.displays().len().max(1);
                        cx.notify();
                    })),
            )
            .child(
                Button::new("clear")
                    .small()
                    .when(self.cleared, |b| b.primary())
                    .label(if self.cleared { "Restore (Esc)" } else { "Clear (Esc)" })
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_clear(&ToggleClear, window, cx))),
            )
            .child(div().flex_1())
            .children(self.status.clone().map(|s| {
                div().text_sm().text_color(cx.theme().muted_foreground).child(s)
            }))
    }

    fn render_library(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = TabBar::new("library-tabs")
            .underline()
            .selected_index(self.tab)
            .child(Tab::new().label("Songs"))
            .child(Tab::new().label("Bible"))
            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                this.tab = *ix;
                cx.notify();
            }));
        let body = if self.tab == 0 { self.render_songs(cx).into_any_element() } else { self.render_bible(cx).into_any_element() };
        v_flex()
            .w(px(300.))
            .h_full()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(div().px_2().child(tabs))
            .child(body)
    }

    fn render_songs(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.song.as_ref().map(|s| s.id);
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_2()
            .p_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.song_search).small().cleanable(true)))
                    .child(
                        Button::new("new-song")
                            .small()
                            .label("New")
                            .on_click(cx.listener(|this, _, window, cx| this.edit_song(Song::default(), window, cx))),
                    ),
            )
            .child(
                v_flex()
                    .id("song-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(self.songs.iter().enumerate().map(|(ix, song)| {
                        let s = song.clone();
                        div()
                            .id(("song", ix))
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .when(Some(song.id) == selected, |d| d.bg(cx.theme().accent))
                            .hover(|d| d.bg(cx.theme().secondary_hover))
                            .child(song.title.clone())
                            .when(!song.author.is_empty(), |d| {
                                d.child(
                                    div().text_xs().text_color(cx.theme().muted_foreground).child(song.author.clone()),
                                )
                            })
                            .on_click(cx.listener(move |this, _, window, cx| this.select_song(s.clone(), window, cx)))
                    }))
                    .when(self.songs.is_empty(), |d| {
                        d.child(div().p_2().text_sm().text_color(cx.theme().muted_foreground).child("No songs yet. Click New."))
                    }),
            )
    }

    fn render_bible(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_2()
            .p_2()
            .child(Input::new(&self.reference).small())
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Type a reference and press Enter."),
            )
            .child(div().pt_2().text_sm().font_weight(FontWeight::SEMIBOLD).child("Bibles"))
            .children(self.bibles.iter().enumerate().map(|(ix, &(id, ref name))| {
                let confirming = self.confirm_remove == Some(id);
                h_flex()
                    .id(("bible", ix))
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .when(ix == self.bible_ix, |d| d.bg(cx.theme().accent))
                    .hover(|d| d.bg(cx.theme().secondary_hover))
                    .child(div().flex_1().child(name.clone()))
                    .child(
                        Button::new(("remove-bible", ix))
                            .xsmall()
                            .ghost()
                            .when(confirming, |b| b.danger())
                            .label(if confirming { "Really remove?" } else { "Remove" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.remove_bible(id, cx)
                            })),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.confirm_remove = None;
                        this.bible_ix = ix;
                        this.reload_bibles(None);
                        cx.notify();
                    }))
            }))
            .child(
                Button::new("import-bible")
                    .small()
                    .label("Import Zefania XML…")
                    .on_click(cx.listener(|this, _, _, cx| this.import_bible(cx))),
            )
    }

    fn render_center(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(ed) = &self.editor {
            return v_flex()
                .flex_1()
                .h_full()
                .gap_2()
                .p_3()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(if ed.id == 0 { "New song" } else { "Edit song" }))
                .child(Input::new(&ed.title))
                .child(Input::new(&ed.author))
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Start sections with [Verse 1], [Chorus]… Blank lines split slides."),
                )
                .child(div().flex_1().min_h_0().child(Textarea::new(&ed.lyrics).h_full()))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("save")
                                .primary()
                                .label("Save")
                                .on_click(cx.listener(|this, _, window, cx| this.save_song(window, cx))),
                        )
                        .child(Button::new("cancel").label("Cancel").on_click(cx.listener(|this, _, _, cx| {
                            this.editor = None;
                            cx.notify();
                        })))
                        .child(div().flex_1())
                        .when(ed.id != 0, |d| {
                            d.child(
                                Button::new("delete")
                                    .danger()
                                    .label(if ed.confirm_delete { "Really delete?" } else { "Delete" })
                                    .on_click(cx.listener(|this, _, _, cx| this.delete_song(cx))),
                            )
                        }),
                )
                .into_any_element();
        }

        let header = h_flex()
            .gap_2()
            .p_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child(self.item_title.clone()))
            .when(self.chapter.is_some(), |d| {
                d.child(
                    Button::new("prev-ch")
                        .small()
                        .ghost()
                        .label("◀ Chapter")
                        .on_click(cx.listener(|this, _, window, cx| this.step_chapter(-1, window, cx))),
                )
                .child(
                    Button::new("next-ch")
                        .small()
                        .ghost()
                        .label("Chapter ▶")
                        .on_click(cx.listener(|this, _, window, cx| this.step_chapter(1, window, cx))),
                )
            })
            .when_some(self.song.clone(), |d, song| {
                d.child(
                    Button::new("edit")
                        .small()
                        .ghost()
                        .label("Edit")
                        .on_click(cx.listener(move |this, _, window, cx| this.edit_song(song.clone(), window, cx))),
                )
            });

        let focused = self.slides_focus.is_focused(window);
        let list = v_flex()
            .id("slides")
            .track_focus(&self.slides_focus)
            .key_context("Slides")
            .on_action(cx.listener(Self::next))
            .on_action(cx.listener(Self::prev))
            .on_action(cx.listener(Self::toggle_clear))
            .flex_1()
            .min_h_0()
            .p_2()
            .gap_1()
            .overflow_y_scroll()
            .track_scroll(&self.slides_scroll)
            .children(self.slides.iter().enumerate().map(|(ix, slide)| {
                let is_live = Some(ix) == self.live_ix;
                let is_cue = Some(ix) == self.cue;
                h_flex()
                    .id(("slide", ix))
                    .items_start()
                    .gap_3()
                    .p_2()
                    .rounded_md()
                    .border_2()
                    .border_color(if is_cue { cx.theme().primary } else { transparent_black() })
                    .cursor_pointer()
                    .when(is_live, |d| d.bg(cx.theme().primary).text_color(cx.theme().primary_foreground))
                    .when(!is_live, |d| d.bg(cx.theme().secondary).hover(|d| d.bg(cx.theme().secondary_hover)))
                    .child(div().w(px(64.)).flex_none().text_xs().opacity(0.7).child(slide.label.clone()))
                    .child(div().flex_1().min_w_0().text_sm().child(slide.text.clone()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&this.slides_focus, cx);
                        this.show(ix, cx);
                    }))
            }))
            .when(self.slides.is_empty(), |d| {
                d.child(
                    div()
                        .p_4()
                        .text_color(cx.theme().muted_foreground)
                        .child("Pick a song or look up a bible passage."),
                )
            });

        v_flex()
            .flex_1()
            .h_full()
            .min_w_0()
            .child(header)
            .child(list)
            .child(
                div()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(if focused {
                        "→ / Space next · ← previous · Esc clear"
                    } else {
                        "Click a slide to go live; then use the arrow keys"
                    }),
            )
            .into_any_element()
    }

    fn render_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let preview = size(px(320.), px(180.));
        let live = self.live.read(cx).clone();
        let next = match (self.cue, self.live_ix) {
            (Some(cue), _) => self.slides.get(cue),
            (None, Some(ix)) => self.slides.get(ix + 1),
            (None, None) => self.slides.first(),
        };
        v_flex()
            .w(px(336.))
            .h_full()
            .gap_2()
            .p_2()
            .border_l_1()
            .border_color(cx.theme().border)
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Live"))
            .child(
                div()
                    .w(preview.width)
                    .h(preview.height)
                    .border_1()
                    .border_color(cx.theme().border)
                    .child(render_slide(&live, preview, window)),
            )
            .child(div().pt_2().text_sm().font_weight(FontWeight::SEMIBOLD).child("Next"))
            .child(div().w(preview.width).h(preview.height).opacity(0.8).child(match next {
                Some(s) => render_slide(
                    &Live { text: s.text.clone(), caption: s.caption.clone(), ..Default::default() },
                    preview,
                    window,
                ),
                None => render_slide(&Live::default(), preview, window),
            }))
    }
}

impl Render for Operator {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_toolbar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_library(cx))
                    .child(self.render_center(window, cx))
                    .child(self.render_preview(window, cx)),
            )
    }
}
