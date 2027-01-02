//! The stage display only reads the operator's state, so the audience output never changes because of it.
use super::chord_chart::Fit;
use super::stage_look::{StageColor, StageLook, StageNext, StageText, opening, opening_chart, strip};
use super::output_window::{Placement, display_uuid, projection_window, screen_list};
use super::*;
use crate::theme::LongLines;
use crate::output::{ByHand, SECONDARY, plain_text, render_text};
use gpui_kit::component::Disableable;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Labels and the next slide: light grey, 8:1 on black.
const DIM: u32 = 0xa3a3a3;

struct StageNotice;

pub(super) struct StageWindow {
    /// None until it has opened. Set before that, so a burst of display changes doesn't open two windows.
    handle: Option<AnyWindowHandle>,
    display: String,
    cover: bool,
}

/// Never the output's display, unless that is the operator's own screen, where both are plain windows.
fn stage_screen(chosen: Option<&str>, output_on: Option<&str>, screens: &[(Option<String>, bool)]) -> Option<usize> {
    let free = |(uuid, primary): &(Option<String>, bool)| *primary || uuid.as_deref() != output_on;
    match chosen {
        Some(chosen) => screens.iter().position(|(u, _)| u.as_deref() == Some(chosen)).filter(|&ix| free(&screens[ix])),
        None => screens.iter().position(|s| !s.1 && free(s)).or_else(|| screens.iter().position(|s| s.1)),
    }
}

fn stage_notice(chosen: &str, screens: &[(Option<String>, bool)]) -> SharedString {
    match screens.iter().any(|(u, _)| u.as_deref() == Some(chosen)) {
        true => t!("Stage display hidden: its display now shows the output."),
        false => t!("Stage display disconnected. It comes back when the display reconnects."),
    }
    .into()
}

/// The time of day at `at` (Unix seconds) in the user's own locale and time zone, short style
/// ("9:41 AM", "09:41").
pub(super) fn time_of_day(at: f64) -> String {
    crate::platform::short_time(at, None)
}

pub(super) fn until_next_second() -> Duration {
    let into = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().subsec_nanos();
    Duration::from_nanos(u64::from(1_000_000_000 - into)) + Duration::from_millis(5)
}

/// Slide text on the stage: plain and centred in the system font, no shadow, a song's slides at one
/// size whatever its theme says, so the words now and next read alike.
fn stage_theme(text_color: u32, bold: bool, max_text_size: f32) -> Arc<Theme> {
    let (margin_x, margin_y) = (3., 4.);
    Arc::new(Theme { text_color, bold, max_text_size, margin_x, margin_y, shadow: None, one_size: true, ..Theme::default() })
}

/// `theme` with *Large* text, each slide at a size of its own.
fn breaks_lines(theme: &Theme) -> Theme {
    Theme { long_lines: LongLines::Big, one_size: false, ..theme.clone() }
}

/// Amber and red for the sermon timer's last minutes and overtime: 11:1 and 7:1 on black.
const AMBER: u32 = 0xfbbf24;
const RED: u32 = 0xf87171;
const CLOSING: u64 = 5 * 60;
/// The loaded item's time left turns amber this many seconds before its planned end.
const ITEM_CLOSING: i64 = 60;
const FLASH: Duration = Duration::from_secs(3);
/// Sermon lengths offered in the Stage menu and in Settings, in minutes.
pub const SERMON_LENGTHS: [u32; 10] = [10, 15, 20, 25, 30, 35, 40, 45, 50, 60];
/// Sent in the language showing: the app's words, not the operator's.
pub(super) const MESSAGE_PRESETS: [&str; 5] =
    [tk!("Repeat chorus"), tk!("One more time"), tk!("Wrap up"), tk!("5 minutes"), tk!("2 minutes")];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum StageLayout {
    #[default]
    Lyrics,
    Large,
    NextUp,
    Timer,
    Chords,
    Song,
    SongChords,
}

/// What an item may ask of the stage while it is on screen, by its settings value, and its name.
pub(super) fn item_layouts() -> impl Iterator<Item = (Option<&'static str>, &'static str)> {
    let layouts = StageLayout::ALL.iter().map(|&(_, key, label)| (Some(key), label));
    std::iter::once((None, tk!("As chosen in the Stage menu"))).chain(layouts)
}

impl StageLayout {
    pub const ALL: [(StageLayout, &str, &str); 7] = [
        (StageLayout::Lyrics, "lyrics", tk!("Lyrics")),
        (StageLayout::Large, "large", tk!("Lyrics, large")),
        (StageLayout::NextUp, "next", tk!("Next up")),
        (StageLayout::Timer, "timer", tk!("Timer")),
        (StageLayout::Chords, "chords", tk!("Chords")),
        (StageLayout::Song, "song", tk!("Whole song")),
        (StageLayout::SongChords, "song_chords", tk!("Whole song, chords")),
    ];

    fn has_chords(self) -> bool {
        matches!(self, Self::Chords | Self::SongChords)
    }

    /// *Whole song*'s lines break already, at a size of its own.
    pub fn sizes_text(self) -> bool {
        !matches!(self, Self::Timer | Self::Song | Self::SongChords)
    }

    pub fn shortens_next(self) -> bool {
        matches!(self, Self::Lyrics | Self::Chords)
    }

    fn known(value: Option<&str>) -> Option<Self> {
        Self::ALL.iter().find(|(_, key, _)| Some(*key) == value).map(|l| l.0)
    }

    fn parse(value: Option<&str>) -> Self {
        Self::known(value).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum StageLanguage {
    #[default]
    Both,
    First,
    Second,
}

impl StageLanguage {
    pub const ALL: [(StageLanguage, &str, &str); 3] = [
        (StageLanguage::Both, "both", tk!("Both")),
        (StageLanguage::First, "first", tk!("First language only")),
        (StageLanguage::Second, "second", tk!("Second language only")),
    ];

    fn parse(value: Option<&str>) -> Self {
        Self::ALL.iter().find(|(_, key, _)| Some(*key) == value).map_or(Self::Both, |l| l.0)
    }

    /// `text`'s lines in this language, the second alone set as the first is. A slide without it shows what it has. As
    /// `spoken` in stage.js.
    fn of(self, text: &SharedString) -> SharedString {
        if self == Self::Both || !text.contains(SECONDARY) {
            return text.clone();
        }
        let lines: Vec<&str> = text.lines().filter(|l| l.starts_with(SECONDARY) == (self == Self::Second)).collect();
        if lines.is_empty() { text.clone() } else { plain_text(&lines.join("\n")).into() }
    }
}

fn sermon_minutes(value: Option<&str>) -> u32 {
    value.and_then(|v| v.trim().parse().ok()).filter(|m| (1..=600).contains(m)).unwrap_or(30)
}

#[derive(Clone, Copy, Default)]
struct Stopwatch {
    banked: Duration,
    /// When the current run began; None while paused.
    since: Option<Instant>,
}

impl Stopwatch {
    fn elapsed(&self, now: Instant) -> Duration {
        self.banked + self.since.map_or(Duration::ZERO, |since| now.saturating_duration_since(since))
    }

    fn toggle(&mut self, now: Instant) {
        match self.since.take() {
            Some(since) => self.banked += now.saturating_duration_since(since),
            None => self.since = Some(now),
        }
    }

    fn shown(&self, now: Instant) -> Option<Duration> {
        (self.since.is_some() || !self.banked.is_zero()).then(|| self.elapsed(now))
    }
}

fn elapsed_text(elapsed: Duration) -> String {
    let secs = elapsed.as_secs();
    match secs {
        3600.. => format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60),
        _ => format!("{}:{:02}", secs / 60, secs % 60),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Pace {
    OnTime,
    Closing,
    Over,
}

fn sermon_text(elapsed: Duration, target_minutes: u32) -> (String, Pace) {
    let (secs, target) = (elapsed.as_secs(), u64::from(target_minutes) * 60);
    match secs {
        s if s > target => (format!("+{}", elapsed_text(Duration::from_secs(s - target))), Pace::Over),
        s if s + CLOSING >= target => (elapsed_text(elapsed), Pace::Closing),
        _ => (elapsed_text(elapsed), Pace::OnTime),
    }
}

fn item_left_text(left_secs: i64) -> (String, Pace) {
    let text = |secs: i64| elapsed_text(Duration::from_secs(secs.unsigned_abs()));
    match left_secs {
        s if s < 0 => (t!("+%{time} over", time = text(s)).into(), Pace::Over),
        s if s <= ITEM_CLOSING => (t!("%{time} left", time = text(s)).into(), Pace::Closing),
        s => (t!("%{time} left", time = text(s)).into(), Pace::OnTime),
    }
}

/// Stage timers, message and layout: session state, except the layout, look, language and sermon length,
/// which are settings. None of it touches `Live` or the audience output.
pub(super) struct StageControls {
    layout: StageLayout,
    language: StageLanguage,
    look: StageLook,
    sermon_minutes: u32,
    service: Stopwatch,
    sermon: Stopwatch,
    /// The message showing on the stage, and its number, which restarts the flash for each one sent.
    message: Option<(SharedString, usize)>,
    sent: usize,
    tick: Option<Task<()>>,
    /// "Transpose for the band": semitones the Chords layout moves chords by, -11 to 11.
    pub(super) transpose: i32,
    item: (SharedString, Option<StageLayout>),
}

/// What the operator sets for the stage and the app remembers.
#[derive(Clone, Copy, PartialEq)]
pub struct StageChoices {
    pub layout: StageLayout,
    pub language: StageLanguage,
    pub look: StageLook,
    pub sermon_minutes: u32,
}

/// The service's time and the sermon's.
type Readouts = (Option<SharedString>, Option<(SharedString, Pace)>);

pub(super) struct Aside(Stopwatch, Stopwatch, Option<(SharedString, usize)>, i32);

impl StageControls {
    pub(super) fn aside(&self) -> Aside {
        Aside(self.service, self.sermon, self.message.clone(), self.transpose)
    }

    pub(super) fn new(layout: Option<String>, look: Option<String>, language: Option<String>, sermon: Option<String>) -> Self {
        Self {
            layout: StageLayout::parse(layout.as_deref()),
            look: StageLook::parse(look.as_deref()),
            language: StageLanguage::parse(language.as_deref()),
            sermon_minutes: sermon_minutes(sermon.as_deref()),
            service: Stopwatch::default(),
            sermon: Stopwatch::default(),
            message: None,
            sent: 0,
            tick: None,
            transpose: 0,
            item: Default::default(),
        }
    }

    fn running(&self) -> bool {
        self.service.since.is_some() || self.sermon.since.is_some()
    }

    fn readouts(&self, now: Instant) -> Readouts {
        let service = self.service.shown(now).map(|e| elapsed_text(e).into());
        let sermon = self.sermon.shown(now).map(|e| {
            let (text, pace) = sermon_text(e, self.sermon_minutes);
            (text.into(), pace)
        });
        (service, sermon)
    }
}

impl Operator {
    /// A slide of service item `id` went up (None: of what isn't a service item).
    pub(super) fn set_live_item(&mut self, id: Option<i64>) {
        if self.live_item != id {
            self.live_item = id;
            self.read_stage_choices(true);
        }
    }

    /// Reads the band's note and the stage layout of the service item on screen again: its row may have changed. With
    /// its row gone (another service opened, the item taken out) they stay, as its words do on screen; `shown` just now,
    /// they come from wherever it is.
    pub(super) fn read_stage_choices(&mut self, shown: bool) {
        let choices = |note: &str, layout: &Option<String>| (note.to_string().into(), StageLayout::known(layout.as_deref()));
        let row = self.service.iter().find(|e| Some(e.id) == self.live_item);
        let found = row.map(|e| choices(&e.band_note, &e.stage_layout));
        if found.is_none() && !shown {
            return;
        }
        let elsewhere = || {
            let item = self.db.service_item(self.live_item?).inspect_err(|e| log::error!("{e:#}")).ok()??;
            Some(choices(&item.band_note, &item.stage_layout))
        };
        self.stage_controls.item = found.or_else(elsewhere).unwrap_or_default();
    }

    pub fn stage_choices(&self) -> StageChoices {
        let StageControls { layout, language, look, sermon_minutes, .. } = self.stage_controls;
        StageChoices { layout, language, look, sermon_minutes }
    }

    pub fn set_stage_layout(&mut self, layout: StageLayout, window: &mut Window, cx: &mut Context<Self>) {
        let key = StageLayout::ALL.iter().find(|l| l.0 == layout).map_or("lyrics", |l| l.1);
        let saved = self.db.set_setting("stage_layout", key);
        self.report(saved, window, cx);
        self.stage_controls.layout = layout;
        cx.notify();
    }

    pub fn set_stage_look(&mut self, look: StageLook, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.db.set_setting("stage_look", &serde_json::to_string(&look).unwrap_or_default());
        self.report(saved, window, cx);
        self.stage_controls.look = look;
        cx.notify();
    }

    fn set_transpose(&mut self, semitones: i32, cx: &mut Context<Self>) {
        self.stage_controls.transpose = semitones;
        cx.notify();
    }

    pub fn set_stage_language(&mut self, language: StageLanguage, window: &mut Window, cx: &mut Context<Self>) {
        let key = StageLanguage::ALL.iter().find(|l| l.0 == language).map_or("both", |l| l.1);
        let saved = self.db.set_setting("stage_language", key);
        self.report(saved, window, cx);
        self.stage_controls.language = language;
        cx.notify();
    }

    pub fn set_sermon_minutes(&mut self, minutes: u32, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.db.set_setting("stage_sermon_minutes", &minutes.to_string());
        self.report(saved, window, cx);
        self.stage_controls.sermon_minutes = minutes;
        cx.notify();
    }

    pub(super) fn toggle_timer(&mut self, sermon: bool, cx: &mut Context<Self>) {
        let controls = &mut self.stage_controls;
        let timer = if sermon { &mut controls.sermon } else { &mut controls.service };
        timer.toggle(Instant::now());
        self.tick_timers(cx);
        cx.notify();
    }

    pub(super) fn sermon_timer_runs(&self) -> bool {
        self.stage_controls.sermon.since.is_some()
    }

    pub(super) fn restore_stage(&mut self, Aside(service, sermon, message, transpose): Aside, cx: &mut Context<Self>) {
        let controls = &mut self.stage_controls;
        (controls.service, controls.sermon, controls.message, controls.transpose) = (service, sermon, message, transpose);
        self.tick_timers(cx);
    }

    fn tick_timers(&mut self, cx: &mut Context<Self>) {
        let controls = &mut self.stage_controls;
        if controls.running() {
            // Replaced rather than kept, so only one runs; it ends once no timer runs. Only the timers' pane shows the
            // seconds: the stage display ticks itself, and phones count from the start time.
            controls.tick = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(until_next_second()).await;
                    let running = this.update(cx, |this, cx| {
                        this.redraw([Some(&this.panes.timers)], cx);
                        this.stage_controls.running()
                    });
                    if !matches!(running, Ok(true)) {
                        break;
                    }
                }
            }));
        }
    }

    pub(super) fn run_timer(&mut self, sermon: bool, run: bool, cx: &mut Context<Self>) {
        let controls = &self.stage_controls;
        if (if sermon { controls.sermon } else { controls.service }).since.is_some() != run {
            self.toggle_timer(sermon, cx);
        }
    }

    pub(super) fn reset_timer(&mut self, sermon: bool, cx: &mut Context<Self>) {
        let controls = &mut self.stage_controls;
        *(if sermon { &mut controls.sermon } else { &mut controls.service }) = Stopwatch::default();
        if !controls.running() {
            controls.tick = None;
        }
        cx.notify();
    }

    pub(super) fn send_stage_message(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = text.trim();
        let controls = &mut self.stage_controls;
        controls.sent += 1;
        controls.message = (!text.is_empty()).then(|| (SharedString::from(text.to_string()), controls.sent));
        cx.notify();
    }

    fn open_stage_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t!("e.g. Two minutes left")));
        let this = cx.entity().downgrade();
        let showing = self.stage_controls.message.is_some();
        dialog::open(Some(input.focus_handle(cx)), window, cx, move |_, _| {
            let send = |text: SharedString| {
                let this = this.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    _ = this.update(cx, |this, cx| this.send_stage_message(&text, cx));
                    window.close_dialog(cx);
                }
            };
            let presets = MESSAGE_PRESETS.iter().enumerate().map(|(ix, &text)| {
                let text: SharedString = t!(text).into();
                parts::pill(Button::new(("stage-preset", ix)), true).label(text.clone()).on_click(send(text))
            });
            let body = v_flex()
                .gap_3()
                .child(div().typed(Type::Body).child(words(t!("Shown large on the stage display only, until you clear it. The audience never sees it."))))
                .child(parts::field(&input, t!("Stage message"), parts::NORMAL).w_full())
                .child(h_flex().flex_wrap().gap_2().children(presets));
            let (typed, this) = (input.clone(), this.clone());
            Dialog::new(t!("Stage message"), body)
                .extra(Button::new("stage-message-clear").label(t!("Clear")).disabled(!showing).on_click(send(SharedString::default())))
                .main(t!("Send"), move |window, cx| {
                    let text = typed.read(cx).value();
                    _ = this.update(cx, |this, cx| this.send_stage_message(&text, cx));
                    window.close_dialog(cx);
                })
        });
    }

    fn stage_controls_menu(
        menu: PopupMenu,
        entity: WeakEntity<Operator>,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let Some(op) = entity.upgrade() else { return menu };
        let controls = &op.read(cx).stage_controls;
        let (layout, minutes, showing) = (controls.layout, controls.sermon_minutes, controls.message.is_some());
        let (language, transpose, look) = (controls.language, controls.transpose, controls.look);
        let timers = [(false, controls.service), (true, controls.sermon)];
        type Act = Box<dyn Fn(&mut Operator, &mut Window, &mut Context<Operator>)>;
        let item = |entity: &WeakEntity<Operator>, label: Cow<'static, str>, act: Act| {
            let entity = entity.clone();
            PopupMenuItem::new(label).on_click(move |_, window, cx| _ = entity.update(cx, |this, cx| act(this, window, cx)))
        };
        let menu = menu
            .separator()
            .item(item(&entity, t!("Stage message…"), Box::new(Self::open_stage_message)))
            .item(
                item(&entity, t!("Clear stage message"), Box::new(|this, _, cx| this.send_stage_message("", cx)))
                    .disabled(!showing),
            );
        let on = entity.clone();
        let name = StageLayout::ALL.iter().find(|l| l.0 == layout).map_or("Lyrics", |l| l.2);
        let menu = menu.separator().submenu(t!("Layout · %{name}", name = t!(name)), window, cx, move |menu, _, _| {
            StageLayout::ALL.iter().fold(menu, |menu, &(l, _, label)| {
                let act: Act = Box::new(move |this, window, cx| this.set_stage_layout(l, window, cx));
                menu.item(item(&on, t!(label), act).checked(layout == l))
            })
        });
        // Still to be chosen where this layout doesn't use them: a tablet or a service item may have another one.
        let unused = |menu: PopupMenu, used: bool| if used { menu } else { menu.label(t!("No effect in this layout")).separator() };
        let on = entity.clone();
        let name = StageText::ALL.iter().find(|l| l.0 == look.text).map_or("Normal", |l| l.2);
        let menu = menu.submenu(t!("Text size · %{name}", name = t!(name)), window, cx, move |menu, _, _| {
            StageText::ALL.iter().fold(unused(menu, layout.sizes_text()), |menu, &(text, _, label)| {
                let act: Act = Box::new(move |this, window, cx| this.set_stage_look(StageLook { text, ..look }, window, cx));
                menu.item(item(&on, t!(label), act).checked(look.text == text))
            })
        });
        let on = entity.clone();
        let name = StageNext::ALL.iter().find(|l| l.0 == look.next).map_or("Whole slide", |l| l.2);
        let menu = menu.submenu(t!("Next slide · %{name}", name = t!(name)), window, cx, move |menu, _, _| {
            StageNext::ALL.iter().fold(unused(menu, layout.shortens_next()), |menu, &(next, _, label)| {
                let act: Act = Box::new(move |this, window, cx| this.set_stage_look(StageLook { next, ..look }, window, cx));
                menu.item(item(&on, t!(label), act).checked(look.next == next))
            })
        });
        let on = entity.clone();
        let name = StageLanguage::ALL.iter().find(|l| l.0 == language).map_or("Both", |l| l.2);
        let menu = menu.submenu(t!("Language · %{name}", name = t!(name)), window, cx, move |menu, _, _| {
            StageLanguage::ALL.iter().fold(menu, |menu, &(l, _, label)| {
                let act: Act = Box::new(move |this, window, cx| this.set_stage_language(l, window, cx));
                menu.item(item(&on, t!(label), act).checked(language == l))
            })
        });
        let menu = menu.item(item(&entity, t!("Stage display settings…"), Box::new(|_, _, cx| settings::open(Section::Stage, cx))));
        let on = entity.clone();
        let heading = match transpose {
            0 => t!("Transpose for the band · none"),
            _ => t!("Transpose for the band · %{steps}", steps = format!("{transpose:+}")),
        };
        let menu = menu.submenu(heading, window, cx, move |menu, _, _| {
            let step = |label: &'static str, to: i32| {
                item(&on, t!(label), Box::new(move |this, _, cx| this.set_transpose(to, cx))).disabled(to == transpose)
            };
            menu.item(step(tk!("Down a semitone"), (transpose - 1).max(-11)))
                .item(step(tk!("Up a semitone"), (transpose + 1).min(11)))
                .item(step(tk!("Reset"), 0))
        });
        timers.into_iter().fold(menu.separator(), |menu, (sermon, timer)| {
            let time = timer.shown(Instant::now());
            let name = match (sermon, &time) {
                (false, None) => t!("Service timer"),
                (false, Some(time)) => t!("Service timer · %{time}", time = elapsed_text(*time)),
                (true, None) => t!("Sermon timer · %{minutes} min", minutes = minutes),
                (true, Some(time)) => t!("Sermon timer · %{time}", time = elapsed_text(*time)),
            };
            let (on, set) = (entity.clone(), time.is_some());
            menu.submenu(name, window, cx, move |menu, _, _| {
                let keys = key_label("secondary-shift-t");
                let (toggle, reset) = match (sermon, timer.since.is_some()) {
                    (false, false) => (t!("Start the service timer"), t!("Reset the service timer")),
                    (false, true) => (t!("Pause the service timer"), t!("Reset the service timer")),
                    (true, false) => (t!("Start the sermon timer (%{keys})", keys = keys), t!("Reset the sermon timer")),
                    (true, true) => (t!("Pause the sermon timer (%{keys})", keys = keys), t!("Reset the sermon timer")),
                };
                let menu = menu
                    .item(item(&on, toggle, Box::new(move |this, _, cx| this.toggle_timer(sermon, cx))))
                    .item(item(&on, reset, Box::new(move |this, _, cx| this.reset_timer(sermon, cx))).disabled(!set));
                if !sermon {
                    return menu;
                }
                SERMON_LENGTHS.iter().fold(menu.separator().label(t!("Sermon length")), |menu, &m| {
                    let act: Act = Box::new(move |this, window, cx| this.set_sermon_minutes(m, window, cx));
                    menu.item(item(&on, t!("%{minutes} minutes", minutes = m), act).checked(m == minutes))
                })
            })
        })
    }

    /// None with neither.
    pub(super) fn timer_readouts(&self) -> Option<Readouts> {
        let (service, sermon) = self.stage_controls.readouts(Instant::now());
        (service.is_some() || sermon.is_some()).then_some((service, sermon))
    }

    pub(super) fn sermon_running(&self) -> bool {
        self.stage_controls.sermon.since.is_some()
    }

    pub(super) fn timers_label(&self) -> Option<String> {
        let (service, sermon) = self.timer_readouts()?;
        let parts = [
            service.map(|time| t!("Service %{time}", time = time).into_owned()),
            sermon.map(|(time, _)| t!("Sermon %{time}", time = time).into_owned()),
        ];
        Some(parts.into_iter().flatten().collect::<Vec<_>>().join(" · "))
    }

    pub(super) fn sermon_length(&self) -> u32 {
        self.stage_controls.sermon_minutes
    }
}

impl Operator {
    pub(super) fn toggle_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let uuid = match self.stage_display {
            Some(_) => None,
            None => {
                let (screens, output_on) = self.screens(&cx.displays(), cx);
                let pick = stage_screen(None, output_on.as_deref(), &screens).and_then(|ix| screens[ix].0.clone());
                let Some(uuid) = pick else { return };
                Some(uuid)
            }
        };
        self.choose_stage(uuid, window, cx);
    }

    pub(super) fn stage_window(&self, cx: &mut App) -> Option<AnyWindowHandle> {
        self.stage.as_ref()?.handle.filter(|handle| handle.update(cx, |_, _, _| ()).is_ok())
    }

    pub(super) fn stage_missing(&self, cx: &mut App) -> Option<SharedString> {
        let chosen = self.stage_display.as_deref()?;
        let (screens, output_on) = self.screens(&cx.displays(), cx);
        stage_screen(Some(chosen), output_on.as_deref(), &screens).is_none().then(|| stage_notice(chosen, &screens))
    }

    pub(super) fn choose_stage(&mut self, uuid: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let (screens, output_on) = self.screens(&cx.displays(), cx);
        if let Some(uuid) = &uuid
            && stage_screen(Some(uuid), output_on.as_deref(), &screens).is_none()
        {
            let notice = t!("That display shows the output. Pick another one for the stage display.");
            Notice::warning(notice).id::<StageNotice>().show(window, cx);
            return;
        }
        let saved = self.db.set_setting("stage_display", uuid.as_deref().unwrap_or(""));
        self.report(saved, window, cx);
        self.stage_display = uuid;
        self.sync_stage(window, cx);
    }

    fn screens(
        &self,
        displays: &[Rc<dyn PlatformDisplay>],
        cx: &mut App,
    ) -> (Vec<(Option<String>, bool)>, Option<String>) {
        (screen_list(displays, cx), self.main_output_on(cx))
    }

    /// Opens, moves or closes the stage window to match its display as displays come and go and
    /// the audience output moves: never over the output's display or the operator's controls.
    /// Only ever changes the stage window.
    pub(super) fn sync_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let displays = cx.displays();
        let (screens, output_on) = self.screens(&displays, cx);
        let target = self.stage_display.as_deref().and_then(|c| stage_screen(Some(c), output_on.as_deref(), &screens));
        let want = target.and_then(|ix| screens[ix].0.as_deref());
        if let Some(stage) = self.stage.take() {
            // Where it is now: an error once it is closed, None while it opens.
            let now_on =
                stage.handle.map(|h| h.update(cx, |_, window, cx| window.display(cx).as_ref().and_then(display_uuid)));
            // macOS moves a window off a screen that goes away, maybe over the operator's controls.
            let in_place = match &now_on {
                Some(Ok(on)) => !stage.cover || on.as_deref() == Some(stage.display.as_str()),
                Some(Err(_)) => false,
                None => true,
            };
            if in_place && want == Some(stage.display.as_str()) {
                // Its display may have changed size: cover it again.
                if let Some(handle) = stage.handle.filter(|_| stage.cover) {
                    _ = handle.update(cx, |_, window, _| crate::platform::cover_screen(window));
                }
                self.stage = Some(stage);
            } else {
                if let Some(handle) = stage.handle {
                    _ = handle.update(cx, |_, window, _| window.remove_window());
                }
                if let (Some(Ok(_)), None, Some(chosen)) = (&now_on, want, &self.stage_display) {
                    let notice = stage_notice(chosen, &screens);
                    Notice::warning(notice).id::<StageNotice>().show(window, cx);
                }
            }
        }
        if self.stage.is_none()
            && let Some(ix) = target
        {
            self.open_stage(&displays[ix], window, cx);
        }
        cx.notify();
    }

    fn open_stage(&mut self, display: &Rc<dyn PlatformDisplay>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(uuid) = display_uuid(display) else { return };
        let (options, placement) = projection_window(display, &t!("Stage display"), cx);
        let (cover, by_hand) = (placement == Placement::Covers, placement == Placement::ByHand);
        let primary = crate::platform::primary_display(cx).map(|d| d.id());
        let to = (Some(display.id()) != primary)
            .then(|| cx.displays().iter().position(|d| d.id() == display.id()))
            .flatten()
            .map(|ix| SharedString::from(display_name(ix, display, primary)));
        let this = cx.entity().downgrade();
        let sync = Self::from_outside(window, cx, Self::sync_stage);
        let operator = window.window_handle();
        let task = cx.open_window(options, move |window, cx| {
            crate::platform::audience_window(window);
            if cover {
                crate::platform::cover_screen(window);
                window.observe_window_display({
                    let sync = sync.clone();
                    move |_, cx| cx.defer(sync.clone())
                })
                .detach();
            }
            let off = this.clone();
            window.on_window_should_close(cx, move |_, cx| {
                _ = off.update(cx, |this, cx| this.stage_closed(cx));
                true
            });
            cx.new(|cx| {
                let mut view = StageView::new(this, cx);
                if by_hand {
                    view.by_hand = Some(ByHand::new(to, operator, sync, window, cx));
                }
                view
            })
        });
        self.stage = Some(StageWindow { handle: None, display: uuid.clone(), cover });
        cx.spawn_in(window, async move |this, cx| {
            let handle = task.await;
            this.update_in(cx, |this, window, cx| {
                let opened = this.report(handle, window, cx);
                let pending = this.stage.as_mut().filter(|s| s.handle.is_none() && s.display == uuid);
                match (opened, pending) {
                    (Some(handle), Some(stage)) => stage.handle = Some(handle.into()),
                    // Switched off or moved while it opened.
                    (Some(handle), None) => _ = handle.update(cx, |_, window, _| window.remove_window()),
                    // The next display change tries again.
                    (None, Some(_)) => this.stage = None,
                    (None, None) => {}
                }
                cx.notify();
            })?;
            if by_hand {
                super::output_window::give_back_focus(&this, cx).await;
            }
            anyhow::Ok(())
        })
        .detach();
    }

    fn stage_closed(&mut self, cx: &mut Context<Self>) {
        self.stage = None;
        self.stage_display = None;
        if let Err(e) = self.db.set_setting("stage_display", "") {
            log::error!("{e:#}");
        }
        cx.notify();
    }

    /// The toolbar's stage display menu: off, or any display but the audience output's. Its tooltip
    /// and spoken name say which.
    pub(super) fn render_stage_menu(&mut self, button: Button, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let displays = cx.displays();
        let (screens, output_on) = self.screens(&displays, cx);
        let primary = crate::platform::primary_display(cx).map(|d| d.id());
        let chosen = self.stage_display.clone();
        let shown = chosen.as_ref().and_then(|c| screens.iter().position(|(u, _)| u.as_ref() == Some(c)));
        let state = match (&chosen, shown.filter(|_| self.stage.is_some())) {
            (None, _) => t!("Stage off"),
            (Some(_), Some(ix)) => t!("Stage · Display %{n}", n = ix + 1),
            (Some(_), None) => t!("Stage · screen not connected"),
        };
        let keys = key_label("secondary-shift-m");
        let tip = t!("Stage display for the band: display, layout, timers and message (%{keys})", keys = keys);
        let entity = cx.entity().downgrade();
        button
            .selected(chosen.is_some())
            .accessibility_label(state.clone())
            .tooltip(format!("{state}\n{tip}"))
            .dropdown_menu(move |menu, window, cx| {
                // The kit cuts a long menu off at half the window's height, with nothing to say that there is more.
                let menu = menu.scrollable(true).max_h(window.viewport_size().height - px(48.));
                let off = entity.clone();
                let menu = menu.item(PopupMenuItem::new(t!("Off")).checked(chosen.is_none()).on_click(move |_, window, cx| {
                    _ = off.update(cx, |this, cx| this.choose_stage(None, window, cx));
                }));
                let menu = displays.iter().enumerate().fold(menu.separator(), |menu, (ix, d)| {
                    let Some(uuid) = display_uuid(d) else { return menu };
                    // The audience output's display is listed, so the reason is plain, but can't be picked.
                    let free = stage_screen(Some(&uuid), output_on.as_deref(), &screens).is_some();
                    let name = display_name(ix, d, primary);
                    let label = if free { name } else { t!("%{name} · shows the output", name = name).into_owned() };
                    let entity = entity.clone();
                    let checked = chosen.as_deref() == Some(uuid.as_str());
                    menu.item(PopupMenuItem::new(label).checked(checked).disabled(!free).on_click(move |_, window, cx| {
                        _ = entity.update(cx, |this, cx| this.choose_stage(Some(uuid.clone()), window, cx));
                    }))
                });
                Self::stage_controls_menu(menu, entity.clone(), window, cx)
            })
    }

    fn stage_info(&self, cx: &App) -> StageInfo {
        let live = self.live.read(cx);
        // The band goes on under the audience's logo.
        let words = match &self.over {
            Some(controls::Override::Logo { under, .. }) => under,
            _ => live,
        };
        let entry = |id: Option<i64>| self.service.iter().find(|e| Some(e.id) == id).map(|e| e.label.clone());
        let with_length = |e: &service::Entry| match e.planned_minutes {
            Some(m) => t!("%{item} · %{minutes} min", item = e.label, minutes = m).into(),
            None => e.label.clone(),
        };
        let (next, next_section) = self.up_next(cx);
        // The band keeps the words while the audience's text is cleared or the test pattern is up, also once another item is loaded.
        let kept = self.cleared || matches!(self.over, Some(controls::Override::TestPattern));
        let cleared_slide = self.live_ix.filter(|_| kept).and_then(|ix| self.slide_live(ix)).or_else(|| {
            let (slides, ix) = self.words_on_screen().filter(|_| kept)?;
            Some(Live { text: slides[ix].text.clone(), prose: slides[ix].verses.is_some(), ..live.clone() })
        });
        let named = |live: Live| match &live.media {
            Some(m) => Live { text: m.name.clone(), ..live },
            None => live,
        };
        let (now, next) = (named(cleared_slide.unwrap_or_else(|| words.clone())), named(next));
        let (service_timer, sermon_timer) = self.stage_controls.readouts(Instant::now());
        let target = self.next_target();
        let next_ix = match target {
            Next::Slide(ix) => Some(ix),
            // The following item's first slide shows its words without chords.
            Next::Item(_) => None,
        };
        let next_counts = match target {
            Next::Slide(ix) => ix < self.slides.len() && matches!(self.custom, Some(Item::Countdown { .. })),
            Next::Item(ix) => matches!(self.service[ix].item, Item::Countdown { .. }),
        };
        // Of another item than the one on screen, the slide next is named by its item.
        let next_section = match target {
            Next::Item(ix) => with_length(&self.service[ix]),
            Next::Slide(_) if self.live_ix.is_none() => self
                .service
                .iter()
                .find(|e| Some(e.id) == self.loaded_item)
                .map_or_else(|| self.item_title.clone(), with_length),
            Next::Slide(_) => next_section,
        };
        let on_screen = self.item_on_screen();
        // In every layout: a wireless screen may be in the Chords layout by itself.
        let (slide, song) = on_screen.as_ref().map_or((None, None), |on| (on.slides.get(on.ix), on.song));
        let now_chords = self.stage_chords(slide, song, &now);
        let next_chords = self.stage_chords(next_ix.and_then(|ix| self.slides.get(ix)), self.song.as_ref(), &next);
        // New choices wait for the next slide: until then the slide there may be of another section than the words up.
        let section = slide.filter(|s| !self.live_waits || s.text == now.text).map(|s| s.label.clone()).unwrap_or_default();
        let layout = self.stage_controls.item.1.unwrap_or(self.stage_controls.layout);
        let whole = self.whole_song(cx).filter(|_| matches!(layout, StageLayout::Song | StageLayout::SongChords));
        let song = whole.map(|(slides, ix)| {
            let slide = |s: &SlideItem| {
                let chart = if layout.has_chords() { self.slide_chart(s, song) } else { None };
                SongSlide { label: s.label.clone(), chart: chart.is_some(), text: chart.unwrap_or_else(|| s.text.clone()) }
            };
            (slides.iter().map(slide).collect(), ix)
        });
        StageInfo {
            song,
            now_chords,
            next_chords,
            transpose: self.stage_controls.transpose,
            layout,
            note: match self.live_item {
                Some(_) => self.stage_controls.item.0.clone(),
                // Before anything is shown, what the operator has ready.
                None if on_screen.is_none() => self
                    .service
                    .iter()
                    .find(|e| Some(e.id) == self.loaded_item)
                    .map_or_else(SharedString::default, |e| e.band_note.clone().into()),
                None => SharedString::default(),
            },
            look: self.stage_controls.look,
            language: self.stage_controls.language,
            service_timer,
            sermon_timer,
            message: self.stage_controls.message.clone(),
            countdown: now.countdown.map(|end| service::clock(end).into()),
            media_times: Some(self.media_times(cx).join(" · ").into()).filter(|t: &SharedString| !t.is_empty()),
            now,
            // The item on screen, whatever is loaded since; else the service item still showing.
            title: match &on_screen {
                Some(on) => on.title.clone(),
                None => entry(self.live_item).unwrap_or_default(),
            },
            section,
            practice: self.practice.is_some(),
            cleared: self.cleared,
            black: live.black,
            logo: self.logo_up(),
            test_pattern: live.test_pattern,
            on_screen: (!live.black && !live.test_pattern)
                .then(|| live.layers.message.as_ref().map(|m| m.text.clone()))
                .flatten(),
            captions: live.layers.captions.clone().filter(|c| c.style.stage),
            next,
            next_section,
            next_counts,
            // A loaded item with nothing of it on screen yet comes next, else the one `]` loads.
            next_item: match (self.loaded_item, self.live_ix) {
                (Some(id), None) => self.service.iter().find(|e| e.id == id).map(with_length),
                _ => self.item_at(1).map(|ix| with_length(&self.service[ix])),
            }
            .unwrap_or_default(),
            item_left: self.planned_left().map(|left| {
                let (text, pace) = item_left_text(left);
                (text.into(), pace)
            }),
        }
    }
}

impl Operator {
    pub fn qa_stage_menu(&mut self, what: &str, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            "layout" => self.set_stage_layout(StageLayout::parse(Some(value)), window, cx),
            "transpose" => self.set_transpose(value.parse().unwrap_or(0), cx),
            "text" | "next" | "color" => {
                let mut look = self.stage_controls.look;
                match what {
                    "color" => look.color = StageColor::ALL.iter().find(|l| l.1 == value).map_or(StageColor::White, |l| l.0),
                    "text" => look.text = StageText::ALL.iter().find(|l| l.1 == value).map_or(StageText::Normal, |l| l.0),
                    _ => look.next = StageNext::ALL.iter().find(|l| l.1 == value).map_or(StageNext::Whole, |l| l.0),
                }
                self.set_stage_look(look, window, cx)
            }
            _ => self.set_stage_language(StageLanguage::parse(Some(value)), window, cx),
        }
    }

    pub(super) fn qa_stage(&self, state: &mut crate::qa::State) {
        let controls = &self.stage_controls;
        let watch = |w: &Stopwatch| match (w.since, w.banked.is_zero()) {
            (Some(_), _) => Some("running"),
            (None, false) => Some("paused"),
            (None, true) => None,
        };
        (state.sermon_timer, state.service_timer) = (watch(&controls.sermon), watch(&controls.service));
        state.stage_message = controls.message.as_ref().map(|(text, _)| text.to_string());
    }

    /// What a wireless stage screen draws ([remote](crate::remote)): `stage_info`, the wired stage's own gathering, so
    /// the two never drift, with its times as points on the operator's clock for the page to tick, the Chords
    /// layout's lines split and the time of day as this computer writes it.
    pub(super) fn stage_wire(&self, cx: &App) -> crate::remote::wire::Stage {
        use crate::remote::{ms, wire};
        let info = self.stage_info(cx);
        let now = Instant::now();
        let watch = |w: &Stopwatch| match w.since {
            Some(since) => Some(wire::Watch::Running { from: ms(since) - w.banked.as_millis() as i64 }),
            None => (!w.banked.is_zero()).then_some(wire::Watch::Paused { ms: w.banked.as_millis() as i64 }),
        };
        let slide = |live: &Live, chords: &SharedString, song: Option<&Song>| {
            let chart = crate::chords::has_chords(chords).then(|| self.wire_chart(chords, song));
            let (chords, flats) = chart.map_or((None, 0), |(lines, flats)| (Some(lines), flats));
            wire::Slide {
                lines: wire::lines(live),
                count: live.countdown.map(ms),
                prose: live.prose,
                chords,
                flats,
            }
        };
        let media = self.media_clocks(cx).into_iter().map(|clock| {
            let left = (clock.left.max(0.) * 1000.) as i64;
            wire::Clock {
                text: t!(clock.text).into_owned(),
                end: clock.running.then(|| ms(now) + left),
                left: (!clock.running).then_some(left),
            }
        });
        let controls = &self.stage_controls;
        let first = Live { text: opening(&info.next.text), ..info.next.clone() };
        wire::Stage {
            layout: StageLayout::ALL.iter().find(|l| l.0 == info.layout).map_or("lyrics", |l| l.1),
            text: StageText::ALL.iter().find(|l| l.0 == info.look.text).map_or("normal", |l| l.1),
            next: StageNext::ALL.iter().find(|l| l.0 == info.look.next).map_or("whole", |l| l.1),
            color: StageColor::ALL.iter().find(|l| l.0 == info.look.color).map_or("white", |l| l.1),
            language: StageLanguage::ALL.iter().find(|l| l.0 == info.language).map_or("both", |l| l.1),
            title: joined([&info.title, &info.section]),
            practice: info.practice,
            badge: badge(&info),
            on_screen: info.on_screen.as_ref().map(|text| text.to_string()),
            now_slide: slide(&info.now, &info.now_chords, self.item_on_screen().and_then(|on| on.song)),
            next_slide: slide(&info.next, &info.next_chords, self.song.as_ref()),
            next_first: slide(&first, &opening_chart(&info.next_chords), self.song.as_ref()),
            next_section: info.next_section.to_string(),
            next_item: info.next_item.to_string(),
            countdown: info.now.countdown.map(ms),
            media: media.collect(),
            item_end: self.planned().map(|(at, minutes)| ms(at) + i64::from(minutes) * 60_000),
            service: watch(&controls.service),
            sermon: watch(&controls.sermon),
            sermon_minutes: controls.sermon_minutes,
            transpose: info.transpose,
            at: None,
            clock: time_of_day(crate::platform::now()),
            note: info.note.to_string(),
            message: info.message.as_ref().map(|(text, n)| (text.to_string(), *n)),
            captions: info.captions.as_ref().map(|c| wire::Captions {
                text: caption_text(&c.previous, &c.current),
                lines: c.style.lines,
                size: c.style.size,
                top: c.style.top,
                opacity: c.style.opacity,
            }),
            lang: rust_i18n::locale().to_string(),
            v: crate::remote::http::VERSION,
        }
    }
}

pub(super) fn caption_text(previous: &str, current: &str) -> String {
    let text = format!("{previous} {current}");
    let text = text.trim();
    match text.char_indices().rev().nth(399) {
        Some((at, _)) => text[at..].to_string(),
        None => text.to_string(),
    }
}

fn joined(parts: [&SharedString; 2]) -> String {
    parts.into_iter().filter(|p| !p.is_empty()).map(|p| p.as_ref()).collect::<Vec<&str>>().join(" · ")
}

fn badge(info: &StageInfo) -> Option<&'static str> {
    match (info.black, info.cleared) {
        (true, _) => Some("black"),
        _ if info.logo => Some("logo"),
        _ if info.test_pattern => Some("test"),
        (false, true) => Some("cleared"),
        _ => None,
    }
}

/// Wireless screens get it too (`stage_wire`, `wire::Stage`, stage.js): what one draws, the other must.
#[derive(Clone, Default, PartialEq)]
struct StageInfo {
    /// The slide on screen, cleared text included.
    now: Live,
    title: SharedString,
    section: SharedString,
    countdown: Option<SharedString>,
    media_times: Option<SharedString>,
    /// The audience sees none of it.
    practice: bool,
    cleared: bool,
    black: bool,
    logo: bool,
    test_pattern: bool,
    on_screen: Option<SharedString>,
    captions: Option<Arc<crate::layers::Captions>>,
    next: Live,
    next_section: SharedString,
    next_counts: bool,
    next_item: SharedString,
    item_left: Option<(SharedString, Pace)>,
    layout: StageLayout,
    look: StageLook,
    language: StageLanguage,
    /// The band's note on the service item on screen, or on the one loaded before anything is.
    note: SharedString,
    service_timer: Option<SharedString>,
    sermon_timer: Option<(SharedString, Pace)>,
    message: Option<(SharedString, usize)>,
    /// The slide now and next with their chords, already transposed, for the Chords layout.
    now_chords: SharedString,
    next_chords: SharedString,
    transpose: i32,
    /// *Whole song*'s slides, with or without chords, and the one on screen; None in another layout, and with no item's
    /// words on screen, when that layout looks as Lyrics.
    song: Option<(Vec<SongSlide>, usize)>,
}

#[derive(Clone, Default, PartialEq)]
struct SongSlide {
    label: SharedString,
    /// Its words or, when it is a `chart`, its lines with their chords, already transposed.
    text: SharedString,
    chart: bool,
}

pub(super) struct StageView {
    /// Weak: a strong one would keep the app from quitting once the operator window closes.
    operator: WeakEntity<Operator>,
    info: StageInfo,
    clock: SharedString,
    /// The words, in a view of their own: a clock or timer tick and a message's flash redraw the rest.
    slides: Entity<StageSlides>,
    every: Duration,
    _tick: Task<()>,
    /// A look is queued for the end of this turn: the operator and `Live` both notify for one slide change.
    due: bool,
    by_hand: Option<crate::output::ByHand>,
}

/// How often the stage looks again: four times a second while a media time shows, each second while a timer, a
/// countdown (live or in NEXT) or an item's time left shows (or a live video, whose time left comes once its player knows its
/// length), else each minute for the clock (hours and minutes).
fn tick_every(info: &StageInfo) -> Duration {
    let video = info.now.media.as_ref().is_some_and(|m| m.sound().is_some());
    let timer = info.service_timer.is_some() || info.sermon_timer.is_some();
    let seconds = timer || info.countdown.is_some() || info.next_counts || video;
    match () {
        _ if info.media_times.is_some() => Duration::from_millis(250),
        _ if seconds || info.item_left.is_some() => Duration::from_secs(1),
        _ => Duration::from_secs(60),
    }
}

fn until_next_minute() -> Duration {
    let into = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    Duration::from_secs(59 - into.as_secs() % 60) + until_next_second()
}

/// The clock looks at least every 5 s: a timer can fire late after a sleep, and a clock or time-zone change moves
/// the minute's turn.
pub(super) fn wait_for(every: Duration) -> Duration {
    match every.as_secs() {
        60 => until_next_minute().min(Duration::from_secs(5)),
        1 => until_next_second(),
        _ => until_next_second().min(every),
    }
}

impl StageView {
    fn new(operator: WeakEntity<Operator>, cx: &mut Context<Self>) -> Self {
        let mut info = StageInfo::default();
        if let Some(op) = operator.upgrade() {
            info = op.read(cx).stage_info(cx);
            let live = op.read(cx).live.clone();
            cx.observe(&op, |this, _, cx| this.refresh_soon(cx)).detach();
            cx.observe(&live, |this, _, cx| this.refresh_soon(cx)).detach();
        }
        let every = tick_every(&info);
        let shown = Slides::of(&info);
        crate::qa::stage_song(shown.lit());
        let slides = cx.new(|_| StageSlides { themes: StageThemes::new(shown.color), shown });
        Self {
            operator,
            info,
            clock: time_of_day(crate::platform::now()).into(),
            slides,
            every,
            _tick: Self::tick(every, cx),
            due: false,
            by_hand: None,
        }
    }

    /// Looks again every `every`, just after the second (or minute) turns: the clock, timers, and a cleared
    /// countdown's time left. A playing video wakes only the operator's preview.
    fn tick(every: Duration, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(wait_for(every)).await;
                let ticked = this.update(cx, |this, cx| {
                    let clock: SharedString = time_of_day(crate::platform::now()).into();
                    if clock != this.clock {
                        this.clock = clock;
                        cx.notify();
                    }
                    this.refresh(cx);
                });
                if ticked.is_err() {
                    break;
                }
            }
        })
    }

    fn refresh_soon(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.due, true) {
            return;
        }
        let view = cx.entity().downgrade();
        cx.defer(move |cx| {
            _ = view.update(cx, |this, cx| {
                this.due = false;
                this.refresh(cx);
            });
        });
    }

    /// Redraws only when what it shows changed: the operator notifies for every change of its own
    /// (a search typed, a tab picked), most of which the stage doesn't show.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(op) = self.operator.upgrade() else { return };
        let info = op.read(cx).stage_info(cx);
        if info == self.info {
            return;
        }
        let slides = Slides::of(&info);
        crate::qa::stage_song(slides.lit());
        self.slides.update(cx, |this, cx| {
            if this.shown != slides {
                if this.shown.color != slides.color {
                    this.themes = StageThemes::new(slides.color);
                }
                this.shown = slides;
                cx.notify();
            }
        });
        let every = tick_every(&info);
        if every != self.every {
            (self.every, self._tick) = (every, Self::tick(every, cx));
        }
        self.info = info;
        cx.notify();
    }
}

impl Render for StageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::qa::render("stage", cx);
        // Drawn fresh while assistive technology is on: a reused view drops out of its tree (`cached_pane`).
        let slides = match window.is_a11y_active() {
            true => self.slides.clone().into_any_element(),
            false => self.slides.clone().cached(StyleRefinement::default().w_full().flex_1()).into_any_element(),
        };
        let drawn = self.info.draw(self.clock.clone(), slides, window.viewport_size(), window, cx);
        match &self.by_hand {
            Some(by_hand) => by_hand.decorate(drawn, window, cx),
            None => drawn.into_any_element(),
        }
    }
}

impl StageInfo {
    /// The whole display, `viewport` large, with the words as `slides`.
    fn draw(&self, clock: SharedString, slides: AnyElement, viewport: Size<Pixels>, window: &mut Window, cx: &mut App) -> Div {
        let captions = self.captions.clone().map(|c| {
            crate::layers::render_captions(&c, None, viewport, window, cx).absolute().inset_0()
        });
        let vh = f32::from(viewport.height) / 100.;
        let info = self;
        let now_line = joined([&info.title, &info.section]);
        let badge = badge(info).map(|badge| match badge {
            "black" => (t!("BLACK"), rgb(0x525252), white()),
            "logo" => (t!("LOGO"), rgb(0x2563eb), white()),
            "test" => (t!("TEST PATTERN"), rgb(0x525252), white()),
            _ => (t!("CLEARED"), rgb(0xfbbf24), black()),
        });
        let timer = info.layout == StageLayout::Timer;
        let header = bar(8., vh)
            .child(div().flex_auto().min_w_0().truncate().text_color(white()).when(!timer, |d| d.child(now_line)))
            .children(info.practice.then(|| (t!("PRACTICE"), rgb(AMBER), black())).into_iter().chain(badge).map(|(text, bg, fg)| {
                let pill = div().flex_none().px(px(1.2 * vh)).rounded(px(0.6 * vh)).font_weight(FontWeight::BOLD);
                pill.bg(bg).text_color(fg).child(text)
            }))
            .when_some(info.on_screen.clone(), |d, text| {
                d.child(gives_way().text_color(rgb(AMBER)).child(t!("On screen: %{text}", text = text)))
            })
            .when_some(info.countdown.clone(), |d, left| d.child(t!("Countdown %{time}", time = left)))
            .when_some(info.media_times.clone(), |d, times| d.child(div().text_color(white()).child(times)))
            .when((matches!(info.layout, StageLayout::Large | StageLayout::Timer) || info.song.is_some()) && !info.next_item.is_empty(), |d| {
                d.child(gives_way().child(t!("Then: %{item}", item = info.next_item)))
            })
            .when(!timer, |d| {
                d.when_some(info.item_left.clone(), |d, (t, pace)| {
                    d.child(div().text_color(pace_color(pace)).child(t!("Item %{time}", time = t)))
                })
                .when_some(info.service_timer.clone(), |d, t| d.child(t!("Service %{time}", time = t))).when_some(
                    info.sermon_timer.clone(),
                    |d, (t, pace)| d.child(div().text_color(pace_color(pace)).child(t!("Sermon %{time}", time = t))),
                )
            })
            .when(info.layout.has_chords() && info.transpose != 0, |d| {
                d.child(div().text_color(white()).child(t!("Transpose %{steps}", steps = format!("{:+}", info.transpose))))
            })
            .when(!timer, |d| d.child(div().font_weight(FontWeight::BOLD).text_color(white()).child(clock.clone())));
        // Shown large, flashing between amber and white for its first seconds (steady with Reduce
        // Motion, which `with_animation` honours by drawing the end state).
        let message_h = if info.message.is_some() { MESSAGE_H } else { 0. };
        let banner = info.message.clone().map(|(text, n)| {
            div()
                .flex_none()
                .h(px(message_h * vh))
                .px(px(2. * vh))
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(AMBER))
                .text_color(black())
                .text_size(px(5.5 * vh))
                .font_weight(FontWeight::BOLD)
                .child(div().text_center().line_clamp(2).child(text))
                .with_animation(("stage-message", n), Animation::new(FLASH).with_max_fps(30.), |d, delta| {
                    // Three on-off cycles, ending steady amber.
                    if (delta * 6.).ceil() as u32 % 2 == 1 { d.bg(white()) } else { d.bg(rgb(AMBER)) }
                })
        });
        let page = v_flex()
            .size_full()
            .relative()
            .bg(black())
            .font_family(".SystemUIFont")
            .text_size(px(3.6 * vh))
            .text_color(rgb(DIM))
            .child(header)
            .when(!info.note.is_empty(), |d| {
                d.child(bar(NOTE_H, vh).bg(rgb(0x262626)).text_color(white()).child(div().truncate().child(info.note.clone())))
            });
        let page = match info.layout {
            StageLayout::Timer => {
                let readout = |label: &'static str, text: SharedString, color: Hsla| {
                    v_flex()
                        .items_center()
                        .child(div().text_size(px(3.6 * vh)).child(t!(label)))
                        .child(div().text_size(px(16. * vh)).font_weight(FontWeight::BOLD).text_color(color).child(text))
                };
                let timers = h_flex()
                    .gap(px(8. * vh))
                    .when_some(info.item_left.clone(), |d, (t, pace)| d.child(readout(tk!("ITEM"), t, pace_color(pace))))
                    .when_some(info.service_timer.clone(), |d, t| d.child(readout(tk!("SERVICE"), t, white())))
                    .when_some(info.sermon_timer.clone(), |d, (t, pace)| d.child(readout(tk!("SERMON"), t, pace_color(pace))));
                page.child(
                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .items_center()
                        .justify_center()
                        .gap(px(3. * vh))
                        .child(div().text_size(px(26. * vh)).font_weight(FontWeight::BOLD).text_color(white()).child(clock))
                        .child(timers),
                )
                .children(banner)
            }
            _ => page.children(banner).child(slides),
        };
        page.children(captions)
    }
}

/// The stage display with an example on it, drawn as the real one is: what the operator's choices look like.
pub struct StagePreview {
    info: StageInfo,
    slides: Slides,
    themes: StageThemes,
}

/// Public domain, and as a user's own words never translated.
const EXAMPLE: [&str; 2] = [
    "[D]Holy, [Bm]holy, [A]holy! [D]Lord God Al[G]might[D]y!\n[A]Early in the [D]morning our [E]song shall rise to [A]Thee",
    "[D]Holy, [Bm]holy, [A]holy! [D]All the saints a[G]dore [D]Thee,\n[A]Casting down their [D]golden crowns a[E]round the glassy [A]sea",
];

impl StagePreview {
    pub fn new(StageChoices { layout, look, sermon_minutes, .. }: StageChoices) -> Self {
        let (sermon, pace) = sermon_text(Duration::from_secs(754), sermon_minutes);
        let words = |ix: usize| SharedString::from(EXAMPLE[ix].lines().map(crate::chords::strip).collect::<Vec<_>>().join("\n"));
        let live = |ix| Live { text: words(ix), ..Live::default() };
        let label = |ix| SharedString::from(format!("Verse {}", ix + 1));
        let song = matches!(layout, StageLayout::Song | StageLayout::SongChords).then(|| {
            let chart = layout.has_chords();
            let slide = |ix: usize| SongSlide { label: label(ix), text: if chart { SharedString::from(EXAMPLE[ix]) } else { words(ix) }, chart };
            ((0..EXAMPLE.len()).map(slide).collect(), 0)
        });
        let info = StageInfo {
            layout,
            look,
            title: "Holy, Holy, Holy".into(),
            section: label(0),
            now: live(0),
            now_chords: EXAMPLE[0].into(),
            next: live(1),
            next_chords: EXAMPLE[1].into(),
            next_section: label(1),
            next_item: "Amazing Grace".into(),
            sermon_timer: Some((sermon.into(), pace)),
            song,
            ..StageInfo::default()
        };
        Self { slides: Slides::of(&info), themes: StageThemes::new(look.color), info }
    }

    pub fn draw(&self, size: Size<Pixels>, window: &mut Window, cx: &mut App) -> Div {
        let slides = self.slides.draw(&self.themes, size, window).into_any_element();
        let clock = time_of_day(crate::platform::now()).into();
        self.info.draw(clock, slides, size, window, cx)
    }
}

/// The stage message's and the band's note's heights, in hundredths of the window's height.
const MESSAGE_H: f32 = 14.;
const NOTE_H: f32 = 6.;
/// The next slide's height, and the largest its words get, in the same hundredths.
const NEXT_H: f32 = 24.;
const NEXT_TEXT: f32 = NEXT_H * 0.24;

/// A stage row `height` hundredths of the window's height (`vh` points each) tall.
fn bar(height: f32, vh: f32) -> Div {
    h_flex().flex_none().h(px(height * vh)).px(px(2. * vh)).gap(px(2. * vh))
}

/// In a `bar` that is too narrow this is cut short before the title is.
fn gives_way() -> Div {
    div().flex_shrink(10_000.).min_w_0().truncate()
}

fn pace_color(pace: Pace) -> Hsla {
    match pace {
        Pace::OnTime => white(),
        Pace::Closing => rgb(AMBER).into(),
        Pace::Over => rgb(RED).into(),
    }
}

#[derive(Clone, Default, PartialEq)]
struct Slides {
    layout: StageLayout,
    now: Live,
    next: Live,
    now_chords: SharedString,
    next_chords: SharedString,
    next_section: SharedString,
    next_item: SharedString,
    large: bool,
    color: StageColor,
    /// Only the first line of the slide coming next, which `next` and `next_chords` then are.
    first: bool,
    /// Captions lie over the foot of the screen: the next slide keeps its room, or they would lie over the words now.
    captioned: bool,
    /// What a stage message and the band's note take of the height, in hundredths of the window's.
    taken: f32,
    song: Option<(Vec<SongSlide>, usize)>,
}

impl Slides {
    fn of(info: &StageInfo) -> Self {
        let spoken = |live: &Live| match info.language {
            StageLanguage::Both => live.clone(),
            // The item's other slides too, or the size would still fit the hidden lines.
            language => Live {
                text: language.of(&live.text),
                group: live.group.iter().map(|text| language.of(text)).collect(),
                ..live.clone()
            },
        };
        // A layout of the whole song without one looks as Lyrics.
        let first = info.look.next == StageNext::First && info.song.is_none() && !matches!(info.layout, StageLayout::Large | StageLayout::NextUp);
        let (next, next_chords) = match first {
            true => (spoken(&Live { text: opening(&info.next.text), ..info.next.clone() }), opening_chart(&info.next_chords)),
            false => (spoken(&info.next), info.next_chords.clone()),
        };
        Self {
            layout: info.layout,
            now: spoken(&info.now),
            next,
            now_chords: info.now_chords.clone(),
            next_chords,
            large: info.look.text == StageText::Large,
            color: info.look.color,
            first,
            captioned: info.captions.as_ref().is_some_and(|c| !c.style.top),
            next_section: info.next_section.clone(),
            next_item: info.next_item.clone(),
            taken: info.message.as_ref().map_or(0., |_| MESSAGE_H) + if info.note.is_empty() { 0. } else { NOTE_H },
            song: info.song.as_ref().map(|(slides, ix)| {
                // A chart has the original's lines alone, which any language leaves as they are.
                (slides.iter().map(|s| SongSlide { text: info.language.of(&s.text), ..s.clone() }).collect(), *ix)
            }),
        }
    }

    /// The slide now and the next one's heights, in hundredths of the window's, where the next one's text is `next`.
    fn heights(&self, next: &str) -> (f32, f32) {
        let next = if self.first { strip(next) } else { NEXT_H };
        let freed = if self.captioned { 0. } else { NEXT_H - next };
        (60. + freed - self.taken, next)
    }

    fn lit(&self) -> Option<&str> {
        self.song.as_ref().map(|(slides, at)| slides[*at].text.as_ref())
    }
}

struct StageSlides {
    shown: Slides,
    themes: StageThemes,
}

struct StageThemes {
    now: Arc<Theme>,
    next: Arc<Theme>,
    large: Arc<Theme>,
}

impl StageThemes {
    fn new(color: StageColor) -> Self {
        Self { now: stage_theme(color.rgb(), true, 24.), next: stage_theme(DIM, false, 24.), large: stage_theme(color.rgb(), true, 45.) }
    }
}

impl Render for StageSlides {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::qa::render("stage_slides", cx);
        self.shown.draw(&self.themes, window.viewport_size(), window)
    }
}

impl Slides {
    fn draw(&self, themes: &StageThemes, viewport: Size<Pixels>, window: &mut Window) -> Div {
        let vh = f32::from(viewport.height) / 100.;
        let info = self;
        let taken = info.taken;
        let slide = |live: &Live, theme: &Arc<Theme>, height: f32, window: &mut Window| {
            let strip = info.first && Arc::ptr_eq(theme, &themes.next);
            let theme = match strip || info.large {
                // Its letters are as large as a whole next slide's may be.
                true if strip => Arc::new(Theme { max_text_size: NEXT_TEXT * 100. / height, ..breaks_lines(theme) }),
                true => Arc::new(breaks_lines(theme)),
                false => theme.clone(),
            };
            let (text, group, whole_words) = (live.text.clone(), live.group.clone(), strip || info.large && !live.prose);
            let live = Live { text, group, prose: live.prose, whole_words, theme, ..Live::default() };
            let area = size(viewport.width, px(height * vh));
            div().flex_none().h(area.height).child(render_text(&live, area, window))
        };
        let next_bar = |d: Div| {
            d.border_t_1()
                .border_color(rgb(0x404040))
                .text_size(px(3. * vh))
                .child(div().flex_none().font_weight(FontWeight::BOLD).child(t!("NEXT")))
                .child(div().flex_1().min_w_0().truncate().child(info.next_section.clone()))
                .when(!info.next_item.is_empty() && info.next_item != info.next_section, |d| {
                    d.child(div().min_w_0().truncate().child(t!("Then: %{item}", item = info.next_item)))
                })
        };
        let edge = || div().flex_none().h(px(2. * vh));
        let page = v_flex().size_full();
        if let Some((slides, at)) = &info.song {
            return page.child(whole_song(slides, *at, info.color, viewport.width, 92. - taken, vh));
        }
        match info.layout {
            StageLayout::Lyrics | StageLayout::Song | StageLayout::SongChords => {
                let (now, next) = info.heights(&info.next.text);
                page.child(slide(&info.now, &themes.now, now, window))
                    .child(next_bar(bar(6., vh)))
                    .child(slide(&info.next, &themes.next, next, window))
                    .child(edge())
            }
            StageLayout::Large => {
                page.child(slide(&info.now, &themes.large, 90. - taken, window)).child(edge())
            }
            StageLayout::Chords => {
                let chart = |text: &SharedString, live: &Live, now: bool, height: f32, window: &mut Window| {
                    let (theme, max) = if now { (&themes.now, 9. * vh) } else { (&themes.next, 6. * vh) };
                    if !crate::chords::has_chords(text) {
                        return slide(live, theme, height, window);
                    }
                    let larger = if info.first && now { max.max(height * vh * 0.15) } else { max };
                    let how = match info.large || info.first && !now {
                        true => Fit::Broken(larger),
                        false if info.first => Fit::Larger(larger),
                        false => Fit::Guessed,
                    };
                    let usual = if info.first && now { 60. - taken } else { height };
                    chord_chart::chord_chart(text, size(viewport.width, px(height * vh)), px(usual * vh), max, theme, how, window)
                };
                let chorded = crate::chords::has_chords(&info.next_chords);
                let (now, next) = info.heights(if chorded { &info.next_chords } else { &info.next.text });
                page.child(chart(&info.now_chords, &info.now, true, now, window))
                    .child(next_bar(bar(6., vh)))
                    .child(chart(&info.next_chords, &info.next, false, next, window))
                    .child(edge())
            }
            StageLayout::NextUp => {
                let half = (84. - taken) / 2.;
                page.child(slide(&info.now, &themes.now, half, window))
                    .child(next_bar(bar(6., vh)))
                    .child(slide(&info.next, &themes.next, half, window))
                    .child(edge())
            }
            StageLayout::Timer => page,
        }
    }
}

/// *Whole song*'s text, in hundredths of the window's height; a section's label is 0.7 of it, a row 1.25 of it. Smaller
/// where a slide with its chords would not fit whole (`song_scale`), and up to `SONG_LARGER` times as large where all of
/// it fits.
const SONG_TEXT: f32 = 5.;
const SONG_LARGER: f32 = 1.6;

/// The slides of *Whole song* from a little before `at`, its slide bright and marked, in an area `height` hundredths of
/// the window's height (`vh` points each) tall. Only what can be seen is laid out: Psalm 119 has 176 slides.
fn whole_song(slides: &[SongSlide], at: usize, color: StageColor, width: Pixels, height: f32, vh: f32) -> Div {
    let size = SONG_TEXT * vh;
    // Rows are estimated from an average letter's width: with very wide or narrow text the slide on screen stands a row
    // or two higher or lower than meant.
    let rows_at = |scale: f32| {
        let letters = (f32::from(width) - 8. * vh) / (0.5 * size * scale);
        slides.iter().map(move |slide| song_rows(slide, letters))
    };
    let seen = height / (SONG_TEXT * 1.25);
    let scale = song_scale(seen * 0.85, |scale| rows_at(scale).sum(), |scale| rows_at(scale).fold(0., f32::max));
    let rows: Vec<f32> = rows_at(scale).collect();
    let (size, seen) = (size * scale, seen / scale);
    // Some room to spare, or a wrong estimate would cut the song's last line.
    let first = first_shown(&rows, at, seen * 0.4, seen * 0.85);
    let mut room = seen * 1.5;
    let shown = slides.iter().enumerate().skip(first).zip(&rows[first..]).take_while(|(_, rows)| {
        room -= **rows;
        room + **rows > 0.
    });
    let column = v_flex().px(px(2. * vh)).text_size(px(size)).line_height(relative(1.25));
    let column = column.children(shown.map(|((ix, slide), _)| {
        let named = !slide.label.is_empty() && (ix == first || slides[ix - 1].label != slide.label);
        let words = if slide.chart { "" } else { &slide.text };
        v_flex()
            .flex_none()
            .mb(px(0.6 * size))
            .pl(px(1.5 * vh))
            .border_l(px(0.6 * vh))
            .border_color(if ix == at { rgb(color.rgb()).into() } else { black() })
            .when(ix == at, |d| d.text_color(rgb(color.rgb())))
            .when(named, |d| d.child(div().text_size(px(0.7 * size)).font_weight(FontWeight::BOLD).child(slide.label.clone())))
            .when(slide.chart, |d| d.children(chord_chart::chart_rows(&slide.text, size)))
            .children(words.lines().map(|line| match line.strip_prefix(SECONDARY) {
                Some(second) => div().text_size(px(0.8 * size)).italic().child(second.to_string()),
                None => div().child(line.to_string()),
            }))
    }));
    div().flex_none().h(px(height * vh)).overflow_hidden().child(column)
}

/// A slide's height in *Whole song*, in rows of `letters` letters, its label and the gap below it counted as one.
fn song_rows(slide: &SongSlide, letters: f32) -> f32 {
    if slide.chart {
        return 1. + chord_chart::rows(&slide.text, letters);
    }
    1. + slide.text.lines().map(|line| (line.chars().map(letter_width).sum::<f32>() / letters.max(1.)).ceil().max(1.)).sum::<f32>()
}

/// How many average letters `c` is as wide as: two for a Chinese, Japanese or Korean one.
pub(super) fn letter_width(c: char) -> f32 {
    if matches!(c, '\u{1100}'..='\u{115f}' | '\u{2e80}'..='\u{a4cf}' | '\u{ac00}'..='\u{d7a3}' | '\u{f900}'..='\u{faff}' | '\u{ff01}'..='\u{ff60}' | '\u{20000}'..='\u{3ffff}') { 2. } else { 1. }
}

/// How much larger *Whole song*'s text is, for `all` of it to fit in `seen` rows, or how much smaller for its `tallest`
/// slide to: one size for all slides, as no one can scroll this display. Both are a height at a scale, as smaller text
/// wraps into fewer rows.
fn song_scale(seen: f32, all: impl Fn(f32) -> f32, tallest: impl Fn(f32) -> f32) -> f32 {
    let mut scale = SONG_LARGER;
    while scale > 1. && all(scale) * scale > seen {
        scale *= 0.95;
    }
    if scale > 1. {
        return scale;
    }
    scale = 1.;
    while tallest(scale) * scale > seen && scale > 0.1 {
        scale *= 0.95;
    }
    scale
}

/// The first slide to draw so that slide `at` starts at most `above` rows down: higher where it would not fit whole in the
/// `seen` rows, lower where all after it still fits; `rows` is each slide's height.
fn first_shown(rows: &[f32], at: usize, above: f32, seen: f32) -> usize {
    let mut room = above.min(seen - rows[at]).max(seen - rows[at..].iter().sum::<f32>());
    let before = rows[..at].iter().rev().take_while(|rows| {
        room -= **rows;
        room >= 0.
    });
    at - before.count()
}

#[cfg(test)]
mod tests {
    use super::{
        Pace, Slides, SongSlide, StageChoices, StageInfo, StagePreview, StageLanguage, StageLayout, StageLook, StageNext, Stopwatch, elapsed_text, item_left_text, sermon_minutes, sermon_text, stage_screen, song_scale, first_shown, song_rows,
        tick_every, time_of_day, until_next_minute, until_next_second, wait_for,
    };
    use crate::media::{Shown, Source};
    use crate::output::{Live, SECONDARY};
    use std::sync::Arc;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    #[test]
    fn the_stage_wakes_each_minute_with_only_the_clock() {
        let info = StageInfo::default();
        assert_eq!(tick_every(&info), secs(60));
        let timer = StageInfo { sermon_timer: Some(("1:00".into(), Pace::OnTime)), ..StageInfo::default() };
        assert_eq!(tick_every(&timer), secs(1));
        let left = StageInfo { item_left: Some(("1:00 left".into(), Pace::OnTime)), ..StageInfo::default() };
        assert_eq!(tick_every(&left), secs(1));
        let media = StageInfo { media_times: Some("0:12".into()), ..timer };
        assert_eq!(tick_every(&media), Duration::from_millis(250));
        // A live video before its player reports a length: its time left comes within a second.
        let video = Shown { name: "clip".into(), source: Source::Video("clip.mp4".into()), fill: true, repeat: false, take: 1 };
        let playing = StageInfo { now: Live { media: Some(Arc::new(video)), ..Live::default() }, ..StageInfo::default() };
        assert_eq!(tick_every(&playing), secs(1));
        let next_counts = StageInfo { next_counts: true, ..StageInfo::default() };
        assert_eq!(tick_every(&next_counts), secs(1));
        let wait = until_next_minute();
        assert!(wait > Duration::from_millis(5) && wait <= secs(61), "{wait:?}");
        let wait = wait_for(secs(60));
        let lands = (SystemTime::now() + wait).duration_since(UNIX_EPOCH).unwrap();
        assert!(wait == secs(5) || (lands.as_secs().is_multiple_of(60) && wait < secs(5)), "{wait:?} lands at {lands:?}");
        assert!(wait_for(secs(1)) <= secs(1) + Duration::from_millis(5));
    }

    const fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    #[test]
    fn timers_read_minutes_then_hours() {
        assert_eq!(elapsed_text(secs(0)), "0:00");
        assert_eq!(elapsed_text(Duration::from_millis(59_999)), "0:59");
        assert_eq!(elapsed_text(secs(754)), "12:34");
        assert_eq!(elapsed_text(secs(3599)), "59:59");
        assert_eq!(elapsed_text(secs(3600)), "1:00:00");
        assert_eq!(elapsed_text(secs(3 * 3600 + 62)), "3:01:02");
    }

    #[test]
    fn the_sermon_timer_turns_amber_then_red_and_counts_overtime() {
        assert_eq!(sermon_text(secs(24 * 60 + 59), 30), ("24:59".into(), Pace::OnTime));
        assert_eq!(sermon_text(secs(25 * 60), 30), ("25:00".into(), Pace::Closing));
        assert_eq!(sermon_text(secs(30 * 60), 30), ("30:00".into(), Pace::Closing));
        assert_eq!(sermon_text(secs(30 * 60 + 1), 30), ("+0:01".into(), Pace::Over));
        assert_eq!(sermon_text(secs(33 * 60 + 12), 30), ("+3:12".into(), Pace::Over));
        assert_eq!(sermon_text(secs(90 * 60), 20), ("+1:10:00".into(), Pace::Over));
        assert_eq!(sermon_text(secs(0), 3).1, Pace::Closing);
        let preview = |sermon_minutes| {
            let choices = StageChoices { layout: StageLayout::Timer, language: StageLanguage::Both, look: StageLook::default(), sermon_minutes };
            StagePreview::new(choices).info.sermon_timer.unwrap()
        };
        assert_eq!([10, 15, 30].map(preview), [("+2:34".into(), Pace::Over), ("12:34".into(), Pace::Closing), ("12:34".into(), Pace::OnTime)]);
    }

    #[test]
    fn an_items_time_left_turns_amber_in_its_last_minute_then_counts_over() {
        assert_eq!(item_left_text(61), ("1:01 left".into(), Pace::OnTime));
        assert_eq!(item_left_text(60), ("1:00 left".into(), Pace::Closing));
        assert_eq!(item_left_text(0), ("0:00 left".into(), Pace::Closing));
        assert_eq!(item_left_text(-40), ("+0:40 over".into(), Pace::Over));
    }

    #[test]
    fn a_stopwatch_pauses_and_resumes() {
        let start = Instant::now();
        let mut timer = Stopwatch::default();
        assert_eq!(timer.shown(start), None);
        timer.toggle(start);
        assert_eq!(timer.shown(start + secs(10)), Some(secs(10)));
        timer.toggle(start + secs(10));
        assert_eq!(timer.shown(start + secs(100)), Some(secs(10)));
        timer.toggle(start + secs(100));
        assert_eq!(timer.elapsed(start + secs(105)), secs(15));
    }

    #[test]
    fn stage_settings_fall_back_to_defaults() {
        assert_eq!(StageLayout::parse(Some("large")), StageLayout::Large);
        assert_eq!(StageLayout::parse(Some("next")), StageLayout::NextUp);
        assert_eq!(StageLayout::parse(Some("timer")), StageLayout::Timer);
        assert_eq!(StageLayout::parse(Some("lyrics")), StageLayout::Lyrics);
        assert_eq!(StageLayout::parse(Some("chords")), StageLayout::Chords);
        assert_eq!(StageLayout::parse(Some("song")), StageLayout::Song);
        assert_eq!(StageLayout::parse(Some("song_chords")), StageLayout::SongChords);
        assert_eq!(StageLayout::parse(Some("huge")), StageLayout::Lyrics);
        assert_eq!(StageLayout::parse(None), StageLayout::Lyrics);
        assert_eq!(sermon_minutes(Some("45")), 45);
        assert_eq!(sermon_minutes(Some("0")), 30);
        assert_eq!(sermon_minutes(Some("soon")), 30);
        assert_eq!(sermon_minutes(None), 30);
    }

    #[test]
    fn the_whole_song_starts_a_little_before_the_slide_on_screen() {
        let even = [3.; 10];
        assert_eq!((0..5).map(|at| first_shown(&even, at, 6.5, 12.)).collect::<Vec<_>>(), [0, 0, 0, 1, 2]);
        assert_eq!([7, 8, 9].map(|at| first_shown(&even, at, 6.5, 12.)), [5, 6, 6]);
        assert_eq!(first_shown(&[2., 40., 2.], 2, 6.5, 12.), 2);
        assert_eq!(first_shown(&[2.], 0, 6.5, 12.), 0);
        let slide = |text: &'static str, chart| SongSlide { text: text.into(), chart, ..SongSlide::default() };
        assert_eq!(song_rows(&slide("Holy holy\nLord God Almighty", false), 10.), 1. + 1. + 2.);
        assert_eq!(song_rows(&slide("", false), 10.), 1.);
        assert_eq!(song_rows(&slide("여호와는 나의 목자", false), 10.), 1. + 2.);
        // Brackets in an announcement are its words; a chart's are chords, each with a row of its own.
        assert_eq!(song_rows(&slide("[G] [C]\n[G]Holy holy", false), 20.), 1. + 2.);
        assert!((song_rows(&slide("[G] [C]\n[G]Holy holy\nholy", true), 20.) - (1. + 0.6 + 1.6 + 1.)).abs() < 1e-3);
    }

    #[test]
    fn a_tall_slide_is_wholly_in_view() {
        let (short, long) = ("[G]Holy [C]holy\n[G] [C]", "[G]Holy [C]holy\n".repeat(12));
        let slide = |text: &str| SongSlide { text: text.to_string().into(), chart: true, ..SongSlide::default() };
        let slides: Vec<SongSlide> = (0..14).map(|n| slide(if n % 5 == 3 { &long } else { short })).collect();
        let rows: Vec<f32> = slides.iter().map(|s| song_rows(s, 40.)).collect();
        for seen in [10., 12.5, 30.] {
            let seen = seen / song_scale(seen, |_| f32::MAX, |_| rows.iter().copied().fold(0., f32::max));
            for at in 0..slides.len() {
                let end: f32 = rows[first_shown(&rows, at, seen * 0.4, seen)..=at].iter().sum();
                assert!(end <= seen + 1e-3, "slide {at} ends {end} rows down of {seen}");
            }
        }
        let long = |_| 100.;
        assert_eq!(song_scale(12., long, |_| 11.), 1.);
        assert!((0.47..=0.5).contains(&song_scale(12., long, |_| 24.)) && (0.67..=0.71).contains(&song_scale(12., long, |scale| 24. * scale)));
        // All of a short song fits: larger, but not without end.
        assert_eq!(song_scale(12., |_| 4., |_| 2.), super::SONG_LARGER);
        assert!((1.14..=1.2).contains(&song_scale(12., |_| 10., |_| 5.)));
    }

    #[test]
    fn the_stage_shows_one_language_of_a_slide_in_two() {
        let (first, second) = ("Holy holy\nLord God", "Santo santo\nSeñor Dios");
        let both = format!("Holy holy\n{SECONDARY}Santo santo\nLord God\n{SECONDARY}Señor Dios");
        let only_second = format!("{SECONDARY}Santo santo");
        let now = Live { text: both.clone().into(), group: [both.clone().into(), first.into()].into(), ..Live::default() };
        let shown = |language, live: &Live| Slides::of(&StageInfo { language, now: live.clone(), ..StageInfo::default() }).now;
        assert!(shown(StageLanguage::Both, &now) == now);
        let one = shown(StageLanguage::First, &now);
        assert_eq!((one.text.as_ref(), one.group.iter().map(|t| t.as_ref()).collect::<Vec<&str>>()), (first, vec![first, first]));
        let one = shown(StageLanguage::Second, &now);
        assert_eq!((one.text.as_ref(), one.group.iter().map(|t| t.as_ref()).collect::<Vec<&str>>()), (second, vec![second, first]));
        for (language, text) in [(StageLanguage::Second, first), (StageLanguage::First, &only_second), (StageLanguage::Second, "")] {
            let live = Live { text: text.to_string().into(), ..Live::default() };
            assert_eq!(shown(language, &live).text.as_ref(), text, "{language:?}");
        }
        assert_eq!(StageLanguage::parse(Some("second")), StageLanguage::Second);
        assert_eq!([StageLanguage::parse(None), StageLanguage::parse(Some("latin"))], [StageLanguage::Both; 2]);
    }

    #[test]
    fn the_first_line_alone_gives_its_room_to_the_slide_now() {
        let next = Live { text: "Holy\nLord".into(), ..Live::default() };
        let look = StageLook { next: StageNext::First, ..StageLook::default() };
        let info = StageInfo { next: next.clone(), look, next_chords: "[G]Holy\n[C]Lord".into(), ..StageInfo::default() };
        let shown = |layout| Slides::of(&StageInfo { layout, ..info.clone() });
        for layout in [StageLayout::Lyrics, StageLayout::Chords, StageLayout::Song] {
            let slides = shown(layout);
            assert_eq!((slides.next.text.as_ref(), slides.next_chords.as_ref()), ("Holy", "[G]Holy"), "{layout:?}");
            assert_eq!(slides.heights(&slides.next.text), (74., 10.));
        }
        // Next up is for reading the whole next slide.
        for layout in [StageLayout::NextUp, StageLayout::Large] {
            assert!(shown(layout).next == next, "{layout:?}");
        }
        let whole = Slides::of(&StageInfo { look: StageLook::default(), ..info.clone() });
        assert!(whole.next == next && whole.heights(&next.text) == (60., 24.));
        let both = StageInfo { next: Live { text: format!("Holy\n{SECONDARY}Santo\nLord").into(), ..Live::default() }, ..info.clone() };
        let slides = Slides::of(&both);
        assert_eq!(slides.heights(&slides.next.text), (70., 14.));
        let second = Slides::of(&StageInfo { language: StageLanguage::Second, ..both });
        assert_eq!((second.next.text.as_ref(), second.heights(&second.next.text)), ("Santo", (74., 10.)));
        // A message and a note take theirs from the slide now, and captions are never over it.
        let message = Some(("Wrap up".into(), 1));
        let style = |top| crate::layers::CaptionStyle { top, ..Default::default() };
        let captions = |top| Some(Arc::new(crate::layers::Captions { previous: "".into(), current: "".into(), style: style(top) }));
        let busy = StageInfo { message, note: "Capo 2".into(), captions: captions(false), ..info };
        assert_eq!(Slides::of(&busy).heights("Holy"), (40., 10.));
        assert_eq!(Slides::of(&StageInfo { captions: captions(true), ..busy }).heights("Holy"), (54., 10.));
    }

    fn screens(list: &[(&str, bool)]) -> Vec<(Option<String>, bool)> {
        list.iter().map(|(u, primary)| (Some(u.to_string()), *primary)).collect()
    }

    #[test]
    fn the_stage_never_shares_the_output_display() {
        let three = screens(&[("laptop", true), ("projector", false), ("stage", false)]);
        assert_eq!(stage_screen(Some("stage"), Some("projector"), &three), Some(2));
        assert_eq!(stage_screen(Some("projector"), Some("projector"), &three), None);
        assert_eq!(stage_screen(Some("tv"), Some("projector"), &three), None);
        // The operator's screen is a plain window, beside an output window there too.
        let laptop = screens(&[("laptop", true)]);
        assert_eq!(stage_screen(Some("laptop"), Some("laptop"), &laptop), Some(0));
    }

    #[test]
    fn with_nothing_chosen_the_stage_takes_a_free_display() {
        let three = screens(&[("laptop", true), ("projector", false), ("stage", false)]);
        assert_eq!(stage_screen(None, Some("projector"), &three), Some(2));
        let two = screens(&[("laptop", true), ("projector", false)]);
        assert_eq!(stage_screen(None, Some("projector"), &two), Some(0));
        assert_eq!(stage_screen(None, Some("laptop"), &screens(&[("laptop", true)])), Some(0));
        assert_eq!(stage_screen(None, None, &[]), None);
    }

    #[test]
    fn the_clock_reads_the_time_of_day() {
        let now = time_of_day(crate::platform::now());
        assert!(now.chars().any(char::is_numeric), "{now}");
        assert_ne!(now, time_of_day(crate::platform::now() + 3600.));
        let wait = until_next_second();
        assert!(wait.as_millis() > 0 && wait.as_millis() <= 1005, "{wait:?}");
    }
}
