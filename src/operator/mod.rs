//! The operator window: library, slide list, live control and previews.
mod scripture;
mod songs;

use crate::bible::{Book, Verse};
use crate::db::{Db, Song};
use crate::output::{Live, OutputView, render_slide};
use crate::song::{SectionKind, section_kind};
use crate::theme::{self, Theme};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{
    ActiveTheme, Icon, Selectable, Sizable, StyledExt, WindowExt, h_flex, h_resizable, resizable_panel, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

actions!(
    operator,
    [
        NextSlide,
        PrevSlide,
        FirstSlide,
        LastSlide,
        ToggleClear,
        ToggleOutput,
        NewSong,
        SaveSong,
        FindFocus,
        OpenSettings,
        ShowSongs,
        ShowBible
    ]
);

/// Bindings that must not fire while the operator types in a field.
const NOT_TYPING: &str = "Operator && !Input";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("right", NextSlide, Some(NOT_TYPING)),
        KeyBinding::new("down", NextSlide, Some(NOT_TYPING)),
        KeyBinding::new("space", NextSlide, Some(NOT_TYPING)),
        KeyBinding::new("left", PrevSlide, Some(NOT_TYPING)),
        KeyBinding::new("up", PrevSlide, Some(NOT_TYPING)),
        KeyBinding::new("home", FirstSlide, Some(NOT_TYPING)),
        KeyBinding::new("end", LastSlide, Some(NOT_TYPING)),
        KeyBinding::new("escape", ToggleClear, Some(NOT_TYPING)),
        // Clickers send PageUp/PageDown: keep them working while a search field has focus.
        KeyBinding::new("pagedown", NextSlide, Some("Operator")),
        KeyBinding::new("pageup", PrevSlide, Some("Operator")),
        KeyBinding::new("cmd-shift-o", ToggleOutput, Some("Operator")),
        KeyBinding::new("cmd-n", NewSong, Some("Operator")),
        KeyBinding::new("cmd-s", SaveSong, Some("Operator")),
        KeyBinding::new("cmd-f", FindFocus, Some("Operator")),
        KeyBinding::new("cmd-,", OpenSettings, Some("Operator")),
        KeyBinding::new("cmd-1", ShowSongs, Some("Operator")),
        KeyBinding::new("cmd-2", ShowBible, Some("Operator")),
    ]);
}

const LIVE_RED: u32 = 0xef4444;

#[derive(Clone)]
struct SlideItem {
    label: SharedString,
    text: SharedString,
    caption: SharedString,
    /// Indices into the loaded chapter's verses (bible slides only).
    verses: Option<Range<usize>>,
}

pub struct Operator {
    db: Rc<Db>,
    focus: FocusHandle,
    live: Entity<Live>,
    output: Option<AnyWindowHandle>,
    /// UUID of the display chosen for output, remembered in settings.
    output_display: Option<String>,
    tab: usize,
    max_lines: usize,
    ccli_licence: String,
    settings_lines: Entity<InputState>,
    settings_ccli: Entity<InputState>,
    themes: Vec<Arc<Theme>>,
    /// Theme ids from settings: songs without their own theme, and Bible passages.
    song_theme: Option<i64>,
    bible_theme: Option<i64>,

    song_search: Entity<InputState>,
    songs: Vec<Song>,
    song_scroll: ScrollHandle,
    song: Option<Song>,
    editor: Option<songs::SongEditor>,

    bibles: Vec<(i64, String)>,
    bible_ix: usize,
    books: Vec<Book>,
    reference: Entity<InputState>,
    chapter: Option<scripture::Chapter>,
    /// Book whose chapter grid is open in the picker.
    browse_book: Option<u32>,
    verse_hits: Vec<Verse>,

    item_title: SharedString,
    item_subtitle: SharedString,
    slides: Vec<SlideItem>,
    /// Every slide text of a song, so the output keeps one font size across it.
    group: Arc<[SharedString]>,
    /// Copyright line shown on a song's first slide.
    footer: SharedString,
    /// Theme of the loaded song or passage.
    theme: Arc<Theme>,
    live_ix: Option<usize>,
    /// Slide the next "next" press shows (set by a lookup or by Enter in the song search).
    cue: Option<usize>,
    cleared: bool,
    slides_scroll: ScrollHandle,
}

impl Operator {
    pub fn new(db: Rc<Db>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let song_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search songs"));
        cx.subscribe_in(&song_search, window, Self::on_song_search).detach();
        let reference = cx.new(|cx| InputState::new(window, cx).placeholder("John 3:16, or words to find"));
        cx.subscribe_in(&reference, window, Self::on_reference).detach();
        let settings_lines = cx.new(|cx| InputState::new(window, cx));
        let settings_ccli = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. 1234567"));
        cx.on_release(|_, cx| cx.quit()).detach();

        let setting = |key: &str| db.setting(key).ok().flatten();
        let max_lines = setting("max_lines").and_then(|v| v.parse().ok()).unwrap_or(4);
        let ccli_licence = setting("ccli_licence").unwrap_or_default();
        let output_display = setting("output_display");
        let last_bible = setting("bible").and_then(|v| v.parse().ok());
        let song_theme = setting("song_theme").and_then(|v| v.parse().ok());
        let bible_theme = setting("bible_theme").and_then(|v| v.parse().ok());

        let mut this = Self {
            db,
            focus,
            live: cx.new(|_| Live::default()),
            output: None,
            output_display,
            tab: 0,
            max_lines,
            ccli_licence,
            settings_lines,
            settings_ccli,
            themes: vec![],
            song_theme,
            bible_theme,
            song_search,
            songs: vec![],
            song_scroll: ScrollHandle::new(),
            song: None,
            editor: None,
            bibles: vec![],
            bible_ix: 0,
            books: vec![],
            reference,
            chapter: None,
            browse_book: None,
            verse_hits: vec![],
            item_title: "".into(),
            item_subtitle: "".into(),
            slides: vec![],
            group: Arc::default(),
            footer: "".into(),
            theme: Arc::default(),
            live_ix: None,
            cue: None,
            cleared: false,
            slides_scroll: ScrollHandle::new(),
        };
        let themes = this.db.themes();
        this.themes = this.report(themes, window, cx).unwrap_or_default().into_iter().map(Arc::new).collect();
        // Until something goes live, the output shows the song theme's background.
        this.theme = theme::pick(&this.themes, &[this.song_theme]);
        let theme = this.theme.clone();
        this.live.update(cx, |live, _| live.theme = theme);
        this.reload_songs(cx);
        this.reload_bibles(last_bible, window, cx);
        this
    }

    /// Shows the error as a notification and turns the result into an Option.
    fn report<T>(&self, result: anyhow::Result<T>, window: &mut Window, cx: &mut App) -> Option<T> {
        result
            .map_err(|e| window.push_notification(Notification::error(format!("{e:#}")), cx))
            .ok()
    }

    fn set_slides(&mut self, slides: Vec<SlideItem>) {
        self.slides = slides;
        self.live_ix = None;
        self.cue = None;
        self.slides_scroll.set_offset(point(px(0.), px(0.)));
    }

    // ---- live control ------------------------------------------------------------------

    /// Slide `ix` of the loaded item, as the output would show it.
    fn slide_live(&self, ix: usize) -> Option<Live> {
        let slide = self.slides.get(ix)?;
        Some(Live {
            text: slide.text.clone(),
            caption: slide.caption.clone(),
            footer: if ix == 0 { self.footer.clone() } else { "".into() },
            group: self.group.clone(),
            theme: self.theme.clone(),
            black: false,
        })
    }

    fn show(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(live) = self.slide_live(ix) else { return };
        self.live_ix = Some(ix);
        self.cue = None;
        self.cleared = false;
        self.live.update(cx, |l, cx| {
            *l = Live { black: l.black, ..live };
            cx.notify();
        });
        self.slides_scroll.scroll_to_item(ix);
        cx.notify();
    }

    /// Where next/previous moves from: the cue, else the live slide.
    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let last = self.slides.len().saturating_sub(1) as isize;
        let ix = match (self.cue, self.live_ix) {
            (Some(cue), _) => cue,
            (None, Some(ix)) if self.cleared => ix,
            (None, Some(ix)) => (ix as isize + delta).clamp(0, last) as usize,
            (None, None) => 0,
        };
        self.show(ix, cx);
    }

    fn next(&mut self, _: &NextSlide, _: &mut Window, cx: &mut Context<Self>) {
        self.step(1, cx);
    }

    fn prev(&mut self, _: &PrevSlide, _: &mut Window, cx: &mut Context<Self>) {
        self.step(-1, cx);
    }

    fn first(&mut self, _: &FirstSlide, _: &mut Window, cx: &mut Context<Self>) {
        self.show(0, cx);
    }

    fn last(&mut self, _: &LastSlide, _: &mut Window, cx: &mut Context<Self>) {
        self.show(self.slides.len().saturating_sub(1), cx);
    }

    fn toggle_clear(&mut self, _: &ToggleClear, _: &mut Window, cx: &mut Context<Self>) {
        match self.live_ix {
            Some(ix) if self.cleared => self.show(ix, cx),
            _ => {
                self.cleared = true;
                // The background stays up behind the cleared text.
                self.live.update(cx, |live, cx| {
                    *live = Live { theme: live.theme.clone(), black: live.black, ..Live::default() };
                    cx.notify();
                });
                cx.notify();
            }
        }
    }

    /// Section hotkeys (C chorus, B bridge, P pre-chorus, T tag, I intro, E ending, 1-9 verse)
    /// and + to extend a bible passage. Only while no field has focus.
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let m = ks.modifiers;
        // Shift is allowed: "+" is shift-= on most layouts.
        if !self.focus.is_focused(window) || m.control || m.alt || m.platform || m.function {
            return;
        }
        let target = match ks.key.as_str() {
            "c" => (SectionKind::Chorus, None),
            "b" => (SectionKind::Bridge, None),
            "p" => (SectionKind::PreChorus, None),
            "t" => (SectionKind::Tag, None),
            "i" => (SectionKind::Intro, None),
            "e" => (SectionKind::Ending, None),
            "+" | "=" => return self.extend_passage(window, cx),
            k => match k.parse::<u32>() {
                Ok(n) if n > 0 => (SectionKind::Verse, Some(n)),
                _ => return,
            },
        };
        if let Some(ix) = self.find_section(target) {
            self.show(ix, cx);
        }
    }

    /// First slide of the next section matching `target` after the current position, wrapping.
    fn find_section(&self, (kind, number): (SectionKind, Option<u32>)) -> Option<usize> {
        let n = self.slides.len();
        let from = self.cue.or(self.live_ix).map_or(0, |ix| ix + 1);
        (0..n).map(|i| (from + i) % n).find(|&ix| {
            let starts = ix == 0 || self.slides[ix - 1].label != self.slides[ix].label;
            let (k, num) = section_kind(&self.slides[ix].label);
            starts && k == kind && (number.is_none() || num.unwrap_or(1) == number.unwrap())
        })
    }

    // ---- output window -----------------------------------------------------------------

    fn output_target(&self, cx: &App) -> Option<std::rc::Rc<dyn PlatformDisplay>> {
        let displays = cx.displays();
        let primary = cx.primary_display().map(|d| d.id());
        let uuid = |d: &std::rc::Rc<dyn PlatformDisplay>| d.uuid().ok().map(|u| u.to_string());
        displays
            .iter()
            .find(|d| self.output_display.is_some() && uuid(d) == self.output_display)
            .or_else(|| displays.iter().find(|d| Some(d.id()) != primary))
            .or(displays.first())
            .cloned()
    }

    fn output_open(&self, cx: &mut App) -> bool {
        self.output.is_some_and(|h| h.update(cx, |_, _, _| ()).is_ok())
    }

    fn toggle_output(&mut self, _: &ToggleOutput, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(handle) = self.output.take()
            && handle.update(cx, |_, window, _| window.remove_window()).is_ok()
        {
            return cx.notify();
        }
        self.open_output(window, cx);
    }

    fn open_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(display) = self.output_target(cx) else { return };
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
        let task = cx.open_window(options, move |window, cx| {
            if !on_operator_screen {
                crate::output::cover_screen(window);
            }
            cx.new(|cx| OutputView::new(live, cx))
        });
        cx.spawn_in(window, async move |this, cx| {
            let handle = task.await;
            this.update_in(cx, |this, window, cx| {
                if let Some(handle) = this.report(handle, window, cx) {
                    this.output = Some(handle.into());
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn choose_display(&mut self, uuid: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(uuid) = &uuid {
            let saved = self.db.set_setting("output_display", uuid);
            self.report(saved, window, cx);
        }
        self.output_display = uuid;
        // Move an open output to the new display.
        if let Some(handle) = self.output.take()
            && handle.update(cx, |_, window, _| window.remove_window()).is_ok()
        {
            self.open_output(window, cx);
        }
        cx.notify();
    }

    // ---- settings ----------------------------------------------------------------------

    fn open_settings(&mut self, _: &OpenSettings, window: &mut Window, cx: &mut Context<Self>) {
        let (lines, ccli) = (self.settings_lines.clone(), self.settings_ccli.clone());
        let (max_lines, licence) = (self.max_lines.to_string(), self.ccli_licence.clone());
        lines.update(cx, |s, cx| s.set_value(max_lines, window, cx));
        ccli.update(cx, |s, cx| s.set_value(licence, window, cx));
        let this = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let this = this.clone();
            dialog
                .title("Settings")
                .w(px(440.))
                .child(
                    v_flex()
                        .gap_4()
                        .child(field("Lines per slide", "Longer song slides are split evenly. 0 = no limit.", &lines, cx))
                        .child(field(
                            "CCLI licence number",
                            "Shown in the copyright line on each song's first slide.",
                            &ccli,
                            cx,
                        )),
                )
                .footer(
                    h_flex()
                        .gap_2()
                        .justify_end()
                        .child(Button::new("cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                        .child(Button::new("save").primary().label("Save").on_click(move |_, window, cx| {
                            _ = this.update(cx, |this, cx| this.save_settings(window, cx));
                            window.close_dialog(cx);
                        })),
                )
        });
    }

    fn save_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lines = self.settings_lines.read(cx).value();
        let Ok(max_lines) = lines.trim().parse::<usize>() else {
            window.push_notification(Notification::error(format!("\"{lines}\" isn't a number of lines")), cx);
            return;
        };
        self.max_lines = max_lines;
        self.ccli_licence = self.settings_ccli.read(cx).value().trim().to_string();
        let saved = self
            .db
            .set_setting("max_lines", &max_lines.to_string())
            .and_then(|_| self.db.set_setting("ccli_licence", &self.ccli_licence));
        self.report(saved, window, cx);
        // Re-split the loaded song with the new limit.
        if let Some(song) = self.song.clone() {
            self.load_song(song, cx);
        }
        cx.notify();
    }

    // ---- rendering ---------------------------------------------------------------------

    fn render_toolbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.output_open(cx);
        let target = self.output_target(cx);
        let primary = cx.primary_display().map(|d| d.id());
        let display_name = move |ix: usize, d: &std::rc::Rc<dyn PlatformDisplay>| {
            let b = d.bounds();
            let main = if Some(d.id()) == primary { " (this screen)" } else { "" };
            format!("Display {} · {}×{}{main}", ix + 1, f32::from(b.size.width), f32::from(b.size.height))
        };
        let displays = cx.displays();
        let target_label = target
            .as_ref()
            .and_then(|t| displays.iter().position(|d| d.id() == t.id()).map(|ix| display_name(ix, t)))
            .unwrap_or_else(|| "No display".into());
        let entity = cx.entity().downgrade();

        h_flex()
            .gap_1()
            .px_2()
            .py_1p5()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                Button::new("output")
                    .small()
                    .icon(if open { IconName::MonitorOff } else { IconName::MonitorPlay })
                    .label(if open { "Hide output" } else { "Show output" })
                    .when(!open, |b| b.primary())
                    .tooltip("Show or hide the projection window (⌘⇧O)")
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_output(&ToggleOutput, window, cx))),
            )
            .child(
                Button::new("display")
                    .small()
                    .ghost()
                    .icon(IconName::Monitor)
                    .label(target_label)
                    .tooltip("Display used for output")
                    .dropdown_menu(move |menu, _, cx| {
                        let current = entity
                            .upgrade()
                            .and_then(|e| e.read(cx).output_target(cx))
                            .map(|d| d.id());
                        cx.displays().iter().enumerate().fold(menu, |menu, (ix, d)| {
                            let uuid = d.uuid().ok().map(|u| u.to_string());
                            let entity = entity.clone();
                            menu.item(
                                PopupMenuItem::new(display_name(ix, d))
                                    .checked(Some(d.id()) == current)
                                    .on_click(move |_, window, cx| {
                                        _ = entity.update(cx, |this, cx| this.choose_display(uuid.clone(), window, cx));
                                    }),
                            )
                        })
                    }),
            )
            .child(div().w(px(1.)).h_5().mx_1().bg(cx.theme().border))
            .child(
                Button::new("clear")
                    .small()
                    .ghost()
                    .icon(if self.cleared { IconName::Eye } else { IconName::EyeOff })
                    .label(if self.cleared { "Show text" } else { "Clear" })
                    .selected(self.cleared)
                    .tooltip("Hide the text on the output, keeping your place (Esc)")
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_clear(&ToggleClear, window, cx))),
            )
            .child(div().flex_1())
            .child(status_badge(open, self.cleared, self.live.read(cx).text.is_empty(), cx))
            .child(
                Button::new("settings")
                    .small()
                    .ghost()
                    .icon(IconName::Settings)
                    .tooltip("Settings (⌘,)")
                    .on_click(cx.listener(|this, _, window, cx| this.open_settings(&OpenSettings, window, cx))),
            )
    }

    fn render_library(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = TabBar::new("library-tabs")
            .segmented()
            .small()
            .selected_index(self.tab)
            .child(Tab::new().prefix(Icon::new(IconName::Music).small()).label("Songs").flex_1())
            .child(Tab::new().prefix(Icon::new(IconName::BookOpen).small()).label("Bible").flex_1())
            .on_click(cx.listener(|this, ix: &usize, window, cx| this.set_tab(*ix, window, cx)));
        let body = if self.tab == 0 {
            self.render_songs(cx).into_any_element()
        } else {
            self.render_bible(window, cx).into_any_element()
        };
        v_flex()
            .size_full()
            .bg(cx.theme().sidebar)
            .child(div().p_2().child(tabs))
            .child(body)
    }

    fn set_tab(&mut self, tab: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        let input = if tab == 0 { &self.song_search } else { &self.reference };
        input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn render_center(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.editor.is_some() {
            return self.render_editor(window, cx).into_any_element();
        }

        let header = (!self.item_title.is_empty()).then(|| h_flex()
            .gap_2()
            .px_3()
            .h_12()
            .flex_none()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_semibold().truncate().child(self.item_title.clone()))
                    .when(!self.item_subtitle.is_empty(), |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .truncate()
                                .child(self.item_subtitle.clone()),
                        )
                    }),
            )
            .when(self.chapter.is_some(), |d| {
                d.child(
                    Button::new("prev-ch")
                        .small()
                        .ghost()
                        .icon(IconName::ChevronLeft)
                        .tooltip("Previous chapter")
                        .on_click(cx.listener(|this, _, window, cx| this.step_chapter(-1, window, cx))),
                )
                .child(
                    Button::new("next-ch")
                        .small()
                        .ghost()
                        .icon(IconName::ChevronRight)
                        .tooltip("Next chapter")
                        .on_click(cx.listener(|this, _, window, cx| this.step_chapter(1, window, cx))),
                )
            })
            .when_some(self.song.clone(), |d, song| {
                d.child(
                    Button::new("edit")
                        .small()
                        .ghost()
                        .icon(IconName::Pencil)
                        .label("Edit")
                        .on_click(cx.listener(move |this, _, window, cx| this.edit_song(song.clone(), window, cx))),
                )
            }));

        let theme = cx.theme();
        let list = v_flex()
            .id("slides")
            .flex_1()
            .min_h_0()
            .p_2()
            .gap_1p5()
            .overflow_y_scroll()
            .track_scroll(&self.slides_scroll)
            .children(self.slides.iter().enumerate().map(|(ix, slide)| {
                let is_live = Some(ix) == self.live_ix;
                let is_cue = Some(ix) == self.cue;
                let (kind, _) = section_kind(&slide.label);
                h_flex()
                    .id(("slide", ix))
                    .items_start()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .border_2()
                    .cursor_pointer()
                    .bg(theme.secondary)
                    .border_color(transparent_black())
                    .hover(|d| d.bg(theme.secondary_hover))
                    .when(is_cue, |d| d.border_color(theme.primary))
                    .when(is_live, |d| {
                        d.border_color(rgb(LIVE_RED)).bg(Hsla::from(rgb(LIVE_RED)).opacity(0.16))
                    })
                    .child(
                        v_flex()
                            .w(px(76.))
                            .flex_none()
                            .gap_1()
                            .items_start()
                            .when(!slide.label.is_empty(), |d| d.child(section_pill(&slide.label, kind)))
                            .when(is_live, |d| d.child(tag("LIVE", rgb(LIVE_RED).into(), white())))
                            .when(is_cue, |d| d.child(tag("NEXT", theme.primary, theme.primary_foreground))),
                    )
                    .child(div().flex_1().min_w_0().text_sm().child(slide.text.clone()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&this.focus, cx);
                        this.show(ix, cx);
                    }))
            }))
            .when(self.slides.is_empty(), |d| {
                d.child(empty_state(
                    IconName::Presentation,
                    "Nothing loaded",
                    "Pick a song, or look up a Bible passage.",
                    cx,
                ))
            });

        let hints: &[(&str, &str)] = if self.chapter.is_some() {
            &[("→", "next"), ("←", "previous"), ("+", "add verse"), ("Esc", "clear")]
        } else {
            &[("→", "next"), ("←", "previous"), ("C", "chorus"), ("1–9", "verse"), ("Esc", "clear")]
        };
        v_flex()
            .size_full()
            .min_w_0()
            .children(header)
            .child(list)
            .child(
                h_flex()
                    .flex_none()
                    .gap_3()
                    .px_3()
                    .py_1p5()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .children(hints.iter().map(|(key, what)| {
                        h_flex().gap_1().child(Kbd::label(*key)).child(*what)
                    })),
            )
            .into_any_element()
    }

    fn render_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let aspect = self.output_target(cx).map_or(16. / 9., |d| {
            let b = d.bounds();
            f32::from(b.size.width) / f32::from(b.size.height).max(1.)
        });
        let preview = size(px(320.), px(320. / aspect));
        let live = self.live.read(cx).clone();
        let next = match (self.cue, self.live_ix) {
            (Some(cue), _) => Some(cue),
            (None, Some(ix)) if !self.cleared => Some(ix + 1),
            (None, Some(ix)) => Some(ix),
            (None, None) => Some(0),
        }
        .and_then(|ix| self.slide_live(ix))
        .unwrap_or_else(|| Live { theme: self.theme.clone(), ..Live::default() });
        let open = self.output_open(cx);
        let live_slide = render_slide(&live, preview, window, cx);
        let next_slide = render_slide(&next, preview, window, cx);
        let frame = |el: Div, highlight: Option<Hsla>| {
            div()
                .w(preview.width)
                .h(preview.height)
                .rounded_md()
                .overflow_hidden()
                .border_2()
                .border_color(highlight.unwrap_or(cx.theme().border))
                .child(el)
        };
        let heading = |label: &'static str| {
            div().text_xs().font_semibold().text_color(cx.theme().muted_foreground).child(label)
        };
        let live_border = (open && !live.text.is_empty()).then(|| rgb(LIVE_RED).into());
        v_flex()
            .size_full()
            .gap_2()
            .p_3()
            .child(heading("LIVE"))
            .child(
                div()
                    .relative()
                    .child(frame(live_slide, live_border))
                    .when(self.cleared, |d| {
                        d.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(tag("CLEARED · Esc to show", cx.theme().warning, cx.theme().warning_foreground)),
                        )
                    }),
            )
            .when(!open, |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Output window is hidden. Press ⌘⇧O to show it."),
                )
            })
            .child(div().pt_2().child(heading("NEXT")))
            .child(frame(next_slide, None).opacity(0.85))
    }
}

impl Render for Operator {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .key_context("Operator")
            .on_action(cx.listener(Self::next))
            .on_action(cx.listener(Self::prev))
            .on_action(cx.listener(Self::first))
            .on_action(cx.listener(Self::last))
            .on_action(cx.listener(Self::toggle_clear))
            .on_action(cx.listener(Self::toggle_output))
            .on_action(cx.listener(Self::open_settings))
            .on_action(cx.listener(|this, _: &NewSong, window, cx| this.edit_song(Song::default(), window, cx)))
            .on_action(cx.listener(|this, _: &SaveSong, window, cx| this.save_song(window, cx)))
            .on_action(cx.listener(|this, _: &ShowSongs, window, cx| this.set_tab(0, window, cx)))
            .on_action(cx.listener(|this, _: &ShowBible, window, cx| this.set_tab(1, window, cx)))
            .on_action(cx.listener(|this, _: &FindFocus, window, cx| this.set_tab(this.tab, window, cx)))
            .on_key_down(cx.listener(Self::on_key))
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_toolbar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div().flex_1().min_w_0().h_full().child(
                            h_resizable("panes")
                                .child(
                                    resizable_panel()
                                        .size(px(300.))
                                        .size_range(px(240.)..px(480.))
                                        .child(self.render_library(window, cx)),
                                )
                                .child(resizable_panel().child(self.render_center(window, cx))),
                        ),
                    )
                    .child(
                        div()
                            .w(px(346.))
                            .flex_none()
                            .h_full()
                            .border_l_1()
                            .border_color(cx.theme().border)
                            .child(self.render_preview(window, cx)),
                    ),
            )
    }
}

// ---- small shared pieces ---------------------------------------------------------------

fn section_color(kind: SectionKind) -> Hsla {
    rgb(match kind {
        SectionKind::Verse => 0x60a5fa,
        SectionKind::Chorus => 0xfbbf24,
        SectionKind::PreChorus => 0x2dd4bf,
        SectionKind::Bridge => 0xa78bfa,
        SectionKind::Tag => 0xf472b6,
        SectionKind::Intro | SectionKind::Ending => 0x94a3b8,
        SectionKind::Other => 0xa1a1aa,
    })
    .into()
}

fn section_pill(label: &SharedString, kind: SectionKind) -> impl IntoElement {
    let color = section_color(kind);
    div()
        .px_1p5()
        .rounded_sm()
        .text_xs()
        .font_medium()
        .bg(color.opacity(0.16))
        .text_color(color)
        .child(label.clone())
}

fn tag(text: &'static str, bg: Hsla, fg: Hsla) -> impl IntoElement {
    div()
        .px_1p5()
        .rounded_sm()
        .text_xs()
        .font_bold()
        .bg(bg)
        .text_color(fg)
        .child(text)
}

fn status_badge(open: bool, cleared: bool, empty: bool, cx: &App) -> impl IntoElement {
    let (color, text): (Hsla, &str) = match (open, cleared, empty) {
        (false, _, _) => (cx.theme().muted_foreground, "Output hidden"),
        (true, true, _) => (cx.theme().warning, "Cleared"),
        (true, false, true) => (cx.theme().muted_foreground, "Nothing on screen"),
        (true, false, false) => (rgb(LIVE_RED).into(), "Live"),
    };
    h_flex()
        .gap_1p5()
        .px_2()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(div().size_2().rounded_full().bg(color))
        .child(text)
}

fn empty_state(icon: IconName, title: &'static str, body: &'static str, cx: &App) -> Div {
    v_flex()
        .items_center()
        .gap_2()
        .py_8()
        .px_4()
        .text_center()
        .child(Icon::new(icon).size_8().text_color(cx.theme().muted_foreground))
        .child(div().font_semibold().child(title))
        .child(div().text_sm().text_color(cx.theme().muted_foreground).child(body))
}

fn field(label: &'static str, help: &'static str, input: &Entity<InputState>, cx: &App) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(div().text_sm().font_medium().child(label))
        .child(Input::new(input))
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(help))
}
