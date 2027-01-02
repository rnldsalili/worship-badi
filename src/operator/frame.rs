//! The operator window around its panes: the title bar's controls, the sizes, and what the screen shows in words.
use super::*;
use crate::look::parts::{self, PILL_PAD, pill_group};
use crate::look;
use gpui_kit::base::ResizeHandleState;
use gpui_kit::component::resizable::ResizablePanelGroup;

actions!(operator, [NextTab, PrevTab, FirstTab, LastTab]);

/// Of the tabs while one has the focus, as in any row of tabs: there the slides have the other keys.
const TABS: &str = "LibraryTabs";

pub(super) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("right", NextTab, Some(TABS)),
        KeyBinding::new("left", PrevTab, Some(TABS)),
        KeyBinding::new("home", FirstTab, Some(TABS)),
        KeyBinding::new("end", LastTab, Some(TABS)),
    ]);
}

/// Sizes in points, at any text size: only the words grow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Frame {
    pub bar: f32,
    pub pill: f32,
    pub margin: f32,
    pub right_w: f32,
}

impl Frame {
    pub(super) fn of(window: &Window) -> Frame {
        Frame::at(window.viewport_size())
    }

    fn at(size: Size<Pixels>) -> Frame {
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        let right_w = (w * 0.2583).clamp(270., 372.).round();
        match w < 1100. || h < 700. {
            true => Frame { bar: 62., pill: 40., margin: 14., right_w },
            false => Frame { bar: 74., pill: 44., margin: 16., right_w },
        }
    }

    pub(super) fn small(self) -> bool {
        self.pill < 44.
    }

    /// The library panel's, until it is dragged.
    pub fn library_w(self, window: &Window) -> f32 {
        library_w(f32::from(window.viewport_size().width))
    }

    fn control(self) -> f32 {
        self.pill - 2. * PILL_PAD
    }

    pub(super) fn window_buttons(self) -> Point<Pixels> {
        if self.small() { point(px(17.), px(24.)) } else { WINDOW_BUTTONS }
    }

    pub(super) fn transport(self) -> f32 {
        if self.small() { 46. } else { 60. }
    }

    /// Inside the right panel.
    pub(super) fn pad_x(self) -> f32 {
        if self.small() { 16. } else { 18. }
    }

    pub(super) fn pad_y(self) -> f32 {
        if self.small() { 14. } else { 18. }
    }

    /// The panel's border and the preview's own are 1 and `PREVIEW_LINE`.
    pub(super) fn preview_w(self) -> f32 {
        self.right_w - 2. * self.pad_x() - 2. - 2. * PREVIEW_LINE
    }

    fn pad(self) -> f32 {
        if self.small() { 11. } else { 14. }
    }
}

/// In a window that opens at its usual size: with the middle of the pills beside them.
pub const WINDOW_BUTTONS: Point<Pixels> = point(px(22.), px(30.));

const PILL_GAP: f32 = 8.;
const GRIP: Size<Pixels> = size(px(3.), px(40.));
const CONTROL_GAP: f32 = 2.;
const CARET_W: f32 = 27.;
/// What an audience message gets at least, before the other words go; it takes the free room as well.
const MESSAGE_W: f32 = 160.;
const SHORT_MESSAGE_W: f32 = 80.;

/// Which words the title bar has room for, from all of them to none. They go in this order: most of an audience message,
/// the stage's word, the names of the tabs not open, the output button's word, the rest of the message, the open tab's
/// name, and last Clear, Black, Logo and Lock.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Words {
    tabs: bool,
    message: Message,
    stage: bool,
    output: bool,
    tab: bool,
    live: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Message {
    Whole,
    Short,
    Icons,
}

const WORDS: [Words; 8] = {
    let all = Words { tabs: true, message: Message::Whole, stage: true, output: true, tab: true, live: true };
    let short = Words { message: Message::Short, ..all };
    let stage = Words { stage: false, ..short };
    let tabs = Words { tabs: false, ..stage };
    let output = Words { output: false, ..tabs };
    let message = Words { message: Message::Icons, ..output };
    let tab = Words { tab: false, ..message };
    [all, short, stage, tabs, output, message, tab, Words { live: false, ..tab }]
};

struct Measured {
    tabs: Vec<f32>,
    open_tab: usize,
    live: [f32; 4],
    output: f32,
    stage: f32,
    /// The controls of the third pill that never have a word.
    icons: usize,
    /// `Message:`, the text and *Hide*.
    message: Option<[f32; 3]>,
    /// Left of the first pill and right of the last: the window's own buttons.
    sides: f32,
}

impl Measured {
    fn need(&self, words: Words, frame: Frame, k: f32) -> f32 {
        let control = frame.control();
        let button = |word: f32| 2. * frame.pad() + (16. + 8.) * k + word;
        let pill = |controls: &[f32]| 2. * PILL_PAD + controls.iter().sum::<f32>() + CONTROL_GAP * (controls.len() - 1) as f32;
        let shown = |on: bool, word: f32| if on { button(word) } else { control };
        let tabs: Vec<f32> = self.tabs.iter().enumerate()
            .map(|(ix, &w)| shown(if ix == self.open_tab { words.tab } else { words.tabs }, w)).collect();
        let [clear, black, logo, lock] = self.live.map(|w| shown(words.live, w));
        let mut output = vec![control; self.icons];
        output.extend([shown(words.output, self.output) + CARET_W, shown(words.stage, self.stage)]);
        let message = self.message.map_or(0., |[label, text, hide]| PILL_GAP + match words.message {
            Message::Whole => 2. * PILL_PAD + frame.pad() + 16. * k + 16. + label + text.min(MESSAGE_W * k) + 2. * frame.pad() + hide,
            Message::Short => 2. * PILL_PAD + frame.pad() + 16. * k + 8. + text.min(SHORT_MESSAGE_W * k) + 2. * frame.pad() + hide,
            Message::Icons => 2. * PILL_PAD + frame.pad() + 16. * k + control,
        });
        // 6 for the rounding of laid-out text.
        self.sides + pill(&tabs) + PILL_GAP + message + pill(&[clear + CARET_W, black, logo, lock]) + PILL_GAP + pill(&output) + 6.
    }
}

/// A control in a title bar pill: `word` beside its icon, or only the icon. `name` is what a screen reader says.
fn control(id: &'static str, icon: IconName, word: Option<SharedString>, name: impl Into<SharedString>, frame: Frame) -> Button {
    let height = frame.control();
    Button::new(id)
        .ghost()
        .icon(icon)
        .h(px(height))
        .rounded(parts::FULL)
        .typed(Type::Name)
        .map(|b| match word {
            Some(word) => b.px(px(frame.pad())).label(word),
            None => b.w(px(height)),
        })
        .accessibility_label(name)
}

/// A control that is on is filled, and as wide as when it is off.
pub(super) fn filled_when(button: Button, on: bool) -> Button {
    if on { button.primary().toggled(true) } else { button.toggled(false) }
}

impl Operator {
    /// Without speech recognition there is no Listen tab; the tabs after it keep their numbers.
    fn tabs() -> impl Iterator<Item = (usize, &'static str, &'static str, IconName)> {
        [
            (0, tk!("Songs"), tk!("Songs|library tab"), IconName::Music),
            (1, tk!("Bible"), tk!("Bible"), IconName::BookOpen),
            (2, tk!("Service"), tk!("Service"), IconName::ListOrdered),
            (listener::TAB, tk!("Listen"), tk!("Listen"), IconName::Ear),
            (media::TAB, tk!("Media|tab"), tk!("Media|tab"), IconName::Images),
        ]
        .into_iter()
        .filter(|tab| crate::platform::SPEECH || tab.0 != listener::TAB)
    }

    pub(super) fn render_toolbar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let frame = Frame::of(window);
        let live = self.live.read(cx).clone();
        let shown = self.output_open(cx) || self.output_waiting();
        let (show, hide): (SharedString, SharedString) = (t!("Start projecting").into(), t!("Stop projecting").into());
        let k = f32::from(scaled_px(1., cx));
        // What the bar really shows, measured in the language showing, says which words fit.
        let width = |text: &str| typed_width(text, Type::Name, window, cx);
        let measured = Measured {
            tabs: Self::tabs().map(|(_, _, short, _)| width(&t!(short))).collect(),
            open_tab: Self::tabs().position(|tab| tab.0 == self.tab).unwrap_or(0),
            live: [t!("Clear"), t!("Black"), t!("Logo"), t!("Lock")].map(|word| width(&word)),
            output: width(&show).max(width(&hide)),
            stage: width(&t!("Stage")),
            icons: 1 + self.listener.listening() as usize + self.has_inbox(cx) as usize,
            message: self.layers(cx).message.map(|m| [width(&t!("Message:")), width(&m.text), width(&t!("Hide"))]),
            sides: f32::from(left_side(window, frame)) + frame.margin + window_buttons(window),
        };
        let room = f32::from(window.viewport_size().width);
        let words = WORDS.into_iter().find(|&words| measured.need(words, frame, k) <= room).unwrap_or(WORDS[WORDS.len() - 1]);
        let spare = (room - measured.need(words, frame, k)).max(0.);

        let output_label = if shown { hide.clone() } else { show.clone() };
        let output = control("output", if shown { IconName::MonitorOff } else { IconName::MonitorPlay }, None, output_label.clone(), frame)
            .when(words.output, |b| {
                b.w_auto().px(px(frame.pad())).child(steady_label(output_label, [show, hide]))
            })
            .when(!shown, |b| b.primary())
            .track_focus(&self.output_focus)
            .rounded_r_none()
            .tooltip(match (&self.practice, shown) {
                (Some(_), _) => t!("End practice and start projecting, empty (%{keys})", keys = key_label("secondary-shift-o")),
                (None, true) => t!("Stop projecting. The screen will show what is behind it; use Black to blank it (%{keys})", keys = key_label("secondary-shift-o")),
                (None, false) => t!("Start projecting on the output (%{keys})", keys = key_label("secondary-shift-o")),
            })
            .on_click(cx.listener(|this, _, window, cx| this.toggle_output(&ToggleOutput, window, cx)));
        let split = |id, apart: f32| {
            Button::new(id).ghost().dropdown_caret(true).w(px(CARET_W - apart)).h(px(frame.control())).px(px(0.))
                .rounded(parts::FULL).rounded_l_none()
        };
        // Filled, a line parts the two: as wide as the focus ring while the first has it, which the second would cover.
        let keyboard = window.last_input_was_keyboard();
        let apart = |filled: bool, first: &FocusHandle| match filled {
            true if keyboard && first.is_focused(window) => 3.,
            true => 1.,
            false => 0.,
        };
        let (clear_apart, output_apart) = (apart(self.cleared, &self.clear_focus), apart(!shown, &self.output_focus));
        let word = |word: Cow<'static, str>| words.live.then(|| word.into());
        let clear = filled_when(control("clear", IconName::EyeOff, word(t!("Clear")), t!("Clear"), frame), self.cleared)
            .track_focus(&self.clear_focus)
            .rounded_r_none()
            .disabled(!self.can_clear(cx))
            .tooltip(if self.cleared {
                t!("The text is cleared. Press again or Esc to show it")
            } else {
                t!("Hide the text on the output, keeping your place (Esc)")
            })
            .on_click(cx.listener(|this, _, window, cx| this.toggle_clear(&ToggleClear, window, cx)));
        let black = filled_when(control("black", IconName::Square, word(t!("Black")), t!("Black"), frame), live.black)
            .tooltip(if live.black {
                t!("The output is black. Press again or . to restore it")
            } else {
                t!("Fade everything to black, background included (. or %{keys})", keys = key_label("secondary-shift-b"))
            })
            .on_click(cx.listener(|this, _, _, cx| this.toggle_black(cx)));
        let logo_up = self.logo_up();
        let logo = filled_when(control("logo", IconName::Image, word(t!("Logo")), t!("Logo"), frame), logo_up)
            .tooltip(match logo_up {
                true => t!("The logo is showing. Press again or L to hide it"),
                false => t!("Show the logo (L)"),
            })
            .on_click(cx.listener(|this, _, window, cx| this.toggle_logo(window, cx)));
        let settings = control("settings", IconName::Settings, None, t!("Settings"), frame)
            .tooltip(t!("Settings (%{keys})", keys = key_label("secondary-,")))
            .on_click(|_, _, cx| settings::open(Section::General, cx));
        let clear_menu = filled_when(split("clear-menu", clear_apart), self.cleared);
        let output_menu = split("output-menu", output_apart).when(!shown, |b| b.primary());
        let lock = self.render_lock(control("lock", IconName::LockOpen, word(t!("Lock")), t!("Lock"), frame), cx);
        let stage = control("stage", IconName::MonitorSpeaker, words.stage.then(|| t!("Stage").into()), t!("Stage"), frame);

        let pill = |id, cx: &App| pill_group(id, px(frame.pill), cx).gap(px(CONTROL_GAP));
        let live_pill = pill("live-group", cx)
            .child(h_flex().gap(px(clear_apart)).child(clear).child(self.render_clear_menu(clear_menu, cx)))
            .child(black)
            .child(logo)
            .child(lock);
        let output_pill = pill("output-group", cx)
            .child(h_flex().gap(px(output_apart)).child(output).child(self.render_output_menu(output_menu, cx)))
            .child(self.render_stage_menu(stage, cx))
            .children(self.listener.listening().then(|| {
                self.render_stop_listening(control("listen", IconName::Mic, None, "", frame), cx)
            }))
            .children(self.render_inbox(control("inbox", IconName::Inbox, None, "", frame), cx))
            .child(settings);
        h_flex()
            .size_full()
            // The kit's own buttons come after the bar, ours lie over it.
            .when(!crate::platform::MAC_CONVENTIONS, |bar| {
                bar.pr(px(frame.margin + if crate::platform::DRAWS_WINDOW_BUTTONS { window_buttons(window) } else { 0. }))
            })
            .gap(px(PILL_GAP))
            // A button of it has the focus: its keys are the slides' only without an editor (`SLIDE_KEYS`).
            .when(self.editing(), |d| d.key_context("Aside"))
            // It takes the free room itself: a spacer would add a second gap, which `Measured` doesn't count.
            .child(h_flex().flex_grow(1.).flex_shrink_0().child(self.render_tabs(words, frame, cx)))
            .children(self.render_message_pill(words.message, spare, frame, cx))
            .child(live_pill)
            .child(output_pill.children(crate::qa::on().then(|| {
                let end = f32::from(window.viewport_size().width) - frame.margin - window_buttons(window);
                canvas(move |bounds, _, _| crate::qa::title_bar(f32::from(bounds.right()) - end), |_, _, _, _| {}).absolute().inset_0()
            })))
    }

    fn render_tabs(&self, words: Words, frame: Frame, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let selection = look::palette(cx).selection;
        let tabs: Vec<_> = Self::tabs()
            .map(|(ix, label, short, icon)| {
                let open = ix == self.tab;
                let word = if open { words.tab } else { words.tabs };
                control(["songs", "bible", "service", "listen", "media"][ix], icon, word.then(|| t!(short).into()), t!(label), frame)
                    .role(Role::Tab)
                    .track_focus(&self.tab_focus[ix])
                    .aria_selected(open)
                    .when(open, |b| b.bg(selection))
                    // A tooltip that repeats the word beside it says nothing.
                    .when(!word || t!(label) != t!(short), |b| b.tooltip(t!(label)))
                    .on_click(cx.listener(move |this, _, window, cx| this.set_tab(ix, window, cx)))
            })
            .collect();
        pill_group("library-tabs", px(frame.pill), cx)
            .role(Role::TabList)
            .aria_label(t!("Library"))
            .gap(px(CONTROL_GAP))
            .key_context(TABS)
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.step_tab(|at, count| (at + 1) % count, window, cx)))
            .on_action(cx.listener(|this, _: &PrevTab, window, cx| this.step_tab(|at, count| (at + count - 1) % count, window, cx)))
            .on_action(cx.listener(|this, _: &FirstTab, window, cx| this.step_tab(|_, _| 0, window, cx)))
            .on_action(cx.listener(|this, _: &LastTab, window, cx| this.step_tab(|_, count| count - 1, window, cx)))
            .children(tabs)
    }

    /// Opens another tab from the one that has the focus, which goes with it and not into the tab's search field.
    fn step_tab(&mut self, to: impl Fn(usize, usize) -> usize, window: &mut Window, cx: &mut Context<Self>) {
        let tabs: Vec<usize> = Self::tabs().map(|tab| tab.0).collect();
        let at = tabs.iter().position(|&tab| self.tab_focus[tab].is_focused(window)).unwrap_or(0);
        let tab = tabs[to(at, tabs.len())];
        self.set_tab(tab, window, cx);
        window.focus(&self.tab_focus[tab], cx);
    }

    /// An audience message on screen, with *Hide*: as much of it as there is room for, the preview shows it too.
    fn render_message_pill(&self, words: Message, spare: f32, frame: Frame, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let message = self.layers(cx).message?;
        let text = |w: f32| div().max_w(scaled_px(w, cx) + px(spare)).min_w_0().truncate().child(message.text.clone());
        let whole: SharedString = format!("{} {}", t!("Message:"), message.text).into();
        let hide = match words {
            Message::Icons => control("hide-message", IconName::Close, None, t!("Hide"), frame),
            _ => Button::new("hide-message").ghost().h(px(frame.control())).rounded(parts::FULL)
                .px(px(frame.pad())).typed(Type::Name).label(t!("Hide")),
        };
        Some(
            pill_group("message", px(frame.pill), cx)
                .min_w_0()
                .flex_shrink(1.)
                .pl(px(PILL_PAD - 1. + frame.pad()))
                .typed(Type::Name)
                .child(
                    h_flex()
                        .id("message-text")
                        .role(Role::Label)
                        .aria_label(whole.clone())
                        .min_w_0()
                        .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx))
                        .child(Icon::new(IconName::Megaphone).flex_none())
                        .map(|d| match words {
                            Message::Whole => {
                                d.child(div().ml_2().flex_none().child(t!("Message:"))).child(text(MESSAGE_W).ml_2())
                            }
                            Message::Short => d.child(text(SHORT_MESSAGE_W).ml_2()),
                            Message::Icons => d,
                        }),
                )
                .child(
                    hide.flex_none().tooltip(t!("Hide message"))
                        .on_click(cx.listener(|this, _, window, cx| this.hide_message(window, cx))),
                ),
        )
    }

    fn has_inbox(&self, cx: &App) -> bool {
        cx.try_global::<crate::inbox::Inbox>().is_some_and(|i| i.dir.is_some())
    }

    pub(super) fn screen_status(&self, cx: &mut App) -> Status {
        let (open, waits, seen) = (self.output_open(cx), self.waits(), self.seen(cx));
        let lost = waits == Waits::Projector;
        let live = self.live.read(cx);
        let word = match seen {
            Tally::Practice => tk!("Practice"),
            _ if lost => tk!("Projector disconnected"),
            Tally::Live if !open && live.shows_something() => tk!("Not projecting · phones see it"),
            _ if !open && waits == Waits::Others => tk!("No display connected"),
            _ if !open => tk!("Not projecting"),
            Tally::Black => tk!("Black"),
            Tally::Logo => tk!("Logo"),
            Tally::Covered if live.test_pattern => tk!("Test pattern"),
            Tally::Covered => tk!("Quick text"),
            Tally::Cleared => tk!("Words hidden"),
            _ if !live.shows_something() => tk!("Nothing on screen"),
            _ => tk!("On the screen"),
        };
        let locked = self.output_locked;
        Status { word, locked, no_background: live.layers.hide_background && open && !lost && !live.black }
    }

    pub(super) fn render_status(&self, small: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let status = self.screen_status(cx);
        let palette = look::palette(cx);
        let dot = match status.word {
            "On the screen" | "Not projecting · phones see it" => palette.live,
            "Practice" | "Projector disconnected" | "No display connected" => palette.warning,
            _ => palette.secondary,
        };
        let label = status.label();
        let stands_in = self.over.as_ref().is_some_and(controls::Override::stands_in);
        let position = self.item_on_screen().filter(|_| !stands_in)
            .map(|on| t!("%{n} of %{count}", n = on.ix + 1, count = on.slides.len()));
        h_flex()
            .gap_2()
            .child(
                h_flex()
                    .id("status")
                    .role(Role::Status)
                    .aria_label(label.clone())
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                    .child(div().flex_none().size(px(9.)).rounded_full().bg(dot))
                    .child(parts::heading(t!(status.word)).flex_shrink(0.2).min_w_0().truncate())
                    .when(status.no_background, |d| {
                        d.child(Icon::new(IconName::ImageOff).small().flex_none().text_color(palette.secondary))
                    }),
            )
            .when(status.locked, |d| {
                let lock = Icon::new(IconName::Lock).xsmall();
                let word = parts::tag(t!("Locked"), parts::Tag::Live, cx);
                d.child(word.flex().items_center().flex_row_reverse().gap_1().child(lock))
            })
            // The slides beside it say the place too: there the lock and the words get its room.
            .when(!(small && status.locked), |d| d.child(
                div()
                    .flex_none()
                    .typed(Type::Body)
                    .text_color(palette.secondary)
                    .font_features(TABULAR.clone())
                    .children(position),
            ))
    }

    pub(super) fn qa_look(&self, state: &mut crate::qa::State, window: &Window, cx: &mut App) {
        static WIDTHS: std::sync::OnceLock<[f32; 5]> = std::sync::OnceLock::new();
        let line = "Hide output 0123456789";
        let width = |weight| text_width(line, 1., FontWeight(weight), window, cx);
        state.font_widths = *WIDTHS.get_or_init(|| [400., 500., 600., 700., 800.].map(width));
        (state.theme_pictures, state.theme_picture_chosen) =
            crate::settings::qa_theme_pictures(cx).map_or((None, None), |(all, chosen)| (Some(all), chosen));
        if let Some((page, tab, over)) = crate::settings::qa_pages(window, cx) {
            (state.settings_page, state.settings_tab, state.settings_names_over) = (Some(page), tab, over);
        }
        let look = look::look(cx);
        state.window_background = look.backdrop.key();
        (state.window_tone, state.window_blur) = (look.tone.key(), look.blur);
        (state.window_dark, state.window_wash) = (cx.theme().is_dark(), look::wash(cx));
        state.window_settled = look::settled(cx);
        state.window_pictures = self.db.window_pictures().unwrap_or_default().into_iter().map(|(_, name)| name).collect();
        state.status = self.screen_status(cx).label().to_string();
    }

    /// At the foot of the right panel. Its own view: a running timer draws it each second, the clock each minute.
    pub(super) fn render_timers(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let palette = look::palette(cx);
        let frame = Frame::of(window);
        let small = frame.small();
        let figures = if small { Type::Heading } else { Type::Title };
        let readout = |name: Div, time: Div| {
            v_flex()
                .min_w_0()
                .child(name.typed(Type::Small).text_color(palette.secondary))
                .child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .typed(figures)
                        .font_features(TABULAR.clone())
                        .child(time),
                )
        };
        let (service, sermon) = self.timer_readouts().unwrap_or_default();
        let target = self.sermon_length();
        let (sermon, pace) = sermon.unwrap_or_else(|| ("0:00".into(), stage::Pace::OnTime));
        let name = self.timers_label().unwrap_or_else(|| t!("Sermon %{time}", time = sermon).into_owned());
        let name = format!("{name} / {target}:00");
        let colour = match pace {
            stage::Pace::OnTime => palette.text,
            stage::Pace::Closing => palette.warning,
            stage::Pace::Over => palette.danger,
        };
        let running = self.sermon_running();
        // The kit's button is as wide as its words want to be: a long name gets what the other readouts leave.
        // Figures are of equal width there, as wide as a 0.
        let wide = |text: &str, what| typed_width(&text.replace(|c: char| c.is_ascii_digit(), "0"), what, window, cx);
        let taken = |time: &str, name: Cow<'static, str>| {
            let time = wide(time, figures);
            // 8 between them, and some for the rounding of laid-out text.
            time.max(typed_width(&name, Type::Small, window, cx)) + 16.
        };
        let others = taken(&self.clock, t!("Clock")) + service.as_ref().map_or(0., |time| taken(time, t!("Service")));
        let room = frame.right_w - 2. * frame.pad_x() - 2. - others - 8.;
        let of = format!(" / {target}:00");
        // Without the room for the length, the tooltip has it.
        let wanted = wide(&sermon, figures) + wide(&of, Type::Small);
        let length = (wanted <= room).then(|| {
            div().pb(scaled(if small { 0. } else { 2.5 })).typed(Type::Small).text_color(palette.secondary).child(of)
        });
        let label = h_flex()
            .max_w(px(room))
            .gap_1()
            .child(Icon::new(if running { IconName::Pause } else { IconName::Play }).xsmall().flex_none())
            .child(div().min_w_0().truncate().child(t!("Sermon timer")));
        let time = h_flex().items_end().child(div().text_color(colour).child(sermon)).children(length);
        let plain = |name: Cow<'static, str>| div().child(name);
        let button = Button::new("stage-timers")
            .ghost()
            .h_auto()
            .min_w_0()
            .px(px(8.))
            .rounded(px(parts::RADIUS))
            .accessibility_label(name)
            .child(readout(label, time).items_end())
            .tooltip(t!(
                "Timers on the stage display. Click to start or pause the sermon timer (%{keys}); \
                 its target is %{minutes} minutes",
                keys = key_label("secondary-shift-t"),
                minutes = target
            ))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_timer(true, cx)));
        let clock = readout(plain(t!("Clock")), div().child(self.clock.clone())).flex_none();
        let readouts = h_flex()
            .id("timers")
            // The button's words end where the panel's do, and its fill goes past them.
            .absolute()
            .inset_0()
            .right(px(-8.))
            .overflow_x_scroll()
            .track_scroll(&self.timers_scroll)
            .gap_2()
            .items_start()
            .justify_between()
            .child(clock.id("clock").role(Role::Timer).aria_label(format!("{} {}", t!("Clock"), self.clock)))
            .children(service.map(|time| readout(plain(t!("Service")), div().child(time)).flex_none().items_center()))
            .child(button);
        div().relative().size_full().child(readouts).into_any_element()
    }

    /// Ticks for as long as the operator is there. Only a new minute draws anything.
    pub(super) fn start_clock(cx: &mut Context<Self>) {
        cx.spawn(async |this, cx| {
            loop {
                cx.background_executor().timer(stage::wait_for(Duration::from_secs(60))).await;
                let there = this.update(cx, |this, cx| {
                    let now = SharedString::from(stage::time_of_day(crate::platform::now()));
                    if this.clock != now {
                        this.clock = now;
                        this.redraw([Some(&this.panes.timers)], cx);
                    }
                });
                if there.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Whether the clock and the timers are there: always while a timer runs, else only where the previews keep most
    /// of their width.
    pub(super) fn timers_shown(&self, window: &Window, cx: &App) -> bool {
        let frame = Frame::of(window);
        self.timer_readouts().is_some() || f32::from(self.preview_size(0, false, true, window, cx).width) >= 0.85 * frame.preview_w()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Status {
    pub word: &'static str,
    /// *Clear background* is on where the audience can see it.
    pub no_background: bool,
    pub locked: bool,
}

impl Status {
    fn label(self) -> SharedString {
        let parts = [Some(t!(self.word)), self.no_background.then(|| t!("no background")), self.locked.then(|| t!("Locked"))];
        parts.into_iter().flatten().collect::<Vec<_>>().join(" · ").into()
    }
}

/// The room the window's own buttons take at the right of the title bar: none where the desktop draws a bar of its own.
fn window_buttons(window: &Window) -> f32 {
    match crate::platform::MAC_CONVENTIONS {
        true => 0.,
        false if crate::platform::DRAWS_WINDOW_BUTTONS => parts::WINDOW_BUTTONS_W,
        false if matches!(window.window_decorations(), Decorations::Server) => 0.,
        false => 3. * f32::from(gpui_kit::component::TITLE_BAR_HEIGHT),
    }
}

/// From the window's edge to the title bar's first pill: past the traffic lights, which a full-screen window hides.
pub(super) fn left_side(window: &Window, frame: Frame) -> Pixels {
    match crate::platform::MAC_CONVENTIONS && !window.is_fullscreen() {
        true if frame.small() => px(87.),
        true => px(100.),
        false => px(frame.margin),
    }
}

pub(super) const LIBRARY_LEAST: f32 = 236.;

fn library_w(window: f32) -> f32 {
    (LIBRARY_LEAST + (window - 980.) * 54. / 460.).clamp(LIBRARY_LEAST, 290.).round()
}

/// The room above the clock and the timers and below them, and their line's own height at the Normal text size.
pub(super) fn timers_space(frame: Frame) -> (f32, f32, f32) {
    if frame.small() { (9., frame.pad_y(), (Type::Small.line() + Type::Heading.line()).ceil()) } else { (15., frame.pad_y(), (Type::Small.line() + Type::Title.line()).ceil()) }
}

pub(super) fn title_bar(window: &Window) -> TitleBar {
    let frame = Frame::of(window);
    parts::title_bar()
        .h(px(frame.bar))
        .pl(left_side(window, frame))
        .pr(px(if crate::platform::MAC_CONVENTIONS { frame.margin } else { 0. }))
}

pub(super) fn panes_handle(panes: ResizablePanelGroup) -> ResizablePanelGroup {
    panes.with_handle_appearance(Rc::new(|handle, _, cx| {
        let grip = (handle.state() != ResizeHandleState::Idle).then(|| {
            div().absolute().left(px(-1.)).w(GRIP.width).h(GRIP.height).rounded_full().bg(look::palette(cx).secondary)
        });
        Some(div().flex_none().relative().w(px(1.)).h_full().flex().items_center().children(grip).into_any_element())
    }))
}

/// A key in a small box, and what it does.
pub(super) fn key_hint(key: &'static str, what: impl Into<SharedString>, cx: &App) -> Div {
    let palette = look::palette(cx);
    let what = div().typed(Type::Small).text_color(palette.secondary).child(what.into());
    h_flex().flex_none().gap_2().child(parts::key_cap(key, cx)).child(what)
}

/// Round a list that Tab gave the keys.
pub(super) fn rows_ring(focus: &FocusHandle, window: &Window, cx: &App) -> Option<Div> {
    let ring = div().absolute().inset_0().rounded(px(parts::RADIUS)).border_2().border_color(cx.theme().ring);
    focus.is_focused(window).then_some(ring)
}

pub(super) fn tally_tag(tally: Tally, cx: &App) -> Div {
    parts::tag(t!(tally.name()), tally.kind(), cx)
}

#[cfg(test)]
mod tests {
    use super::{Frame, Measured, Message, WORDS, Words, library_w, px, size};

    fn measured(message: bool) -> Measured {
        // Words of the longest language, at the Normal text size.
        let message = message.then_some([70., 400., 60.]);
        Measured { tabs: vec![70., 45., 60., 75., 50.], open_tab: 3, live: [60., 50., 45., 55.], output: 120., stage: 60., icons: 3, message, sides: 101. }
    }

    #[test]
    fn words_leave_the_title_bar_one_by_one() {
        let frame = Frame::at(size(px(1440.), px(900.)));
        let needs = WORDS.map(|words| measured(true).need(words, frame, 1.));
        assert!(needs.windows(2).all(|pair| pair[0] > pair[1]), "{needs:?}");
        assert_eq!(WORDS[1], Words { message: Message::Short, ..WORDS[0] });
        assert_eq!(WORDS[7], Words { tabs: false, message: Message::Icons, stage: false, output: false, tab: false, live: false });
    }

    #[test]
    fn the_smallest_window_has_room_for_the_icons_at_any_text_size() {
        let frame = Frame::at(size(px(980.), px(600.)));
        for (message, k) in [(false, 1.), (true, 1.), (false, 1.25), (true, 1.25)] {
            let sides = Measured { sides: 14. + 14. + 138., ..measured(message) };
            for measured in [measured(message), sides] {
                assert!(measured.need(WORDS[7], frame, k) <= 980., "{message} {k}: {}", measured.need(WORDS[7], frame, k));
            }
        }
        assert!(measured(false).need(WORDS[6], frame, 1.) <= 980.);
    }

    #[test]
    fn a_small_window_gets_smaller_bars_and_a_narrower_right_panel() {
        let at = |w: f32, h: f32| Frame::at(size(px(w), px(h)));
        assert_eq!(at(1440., 900.), Frame { bar: 74., pill: 44., margin: 16., right_w: 372. });
        assert_eq!(at(980., 600.), Frame { bar: 62., pill: 40., margin: 14., right_w: 270. });
        assert_eq!(at(2560., 1400.).right_w, 372.);
        assert_eq!([980., 1440., 2560.].map(library_w), [236., 290., 290.]);
    }
}
