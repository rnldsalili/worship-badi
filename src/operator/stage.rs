//! The stage display: a plain, high-contrast window facing the band and singers with the slide
//! on screen now, the next one and a clock. It only reads the operator's state, so the audience
//! output never changes because of it.
use super::output_window::{Placement, display_uuid, projection_window, screen_list};
use super::*;
use crate::output::{ByHand, SECONDARY, plain_text, render_text};
use gpui_kit::component::Disableable;
use gpui_kit::component::input::InputEvent;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Labels and the next slide: light grey, 8:1 on black.
const DIM: u32 = 0xa3a3a3;

/// Lets a newer stage notice replace the last one.
struct StageNotice;

/// The stage window, while open or opening.
pub(super) struct StageWindow {
    /// None until it has opened.
    handle: Option<AnyWindowHandle>,
    /// UUID of the display it was opened on.
    display: String,
    /// Borderless over that display, rather than a normal window on the operator's screen.
    cover: bool,
}

/// Index in `screens` (UUID, is the operator's screen) of the display the stage opens on:
/// `chosen` if connected, else with nothing chosen the first display that is neither the
/// operator's nor the audience output's (`output_on`), else the operator's. Never the output's
/// display, unless that is the operator's own screen, where both are plain windows.
fn stage_screen(chosen: Option<&str>, output_on: Option<&str>, screens: &[(Option<String>, bool)]) -> Option<usize> {
    let free = |(uuid, primary): &(Option<String>, bool)| *primary || uuid.as_deref() != output_on;
    match chosen {
        Some(chosen) => screens.iter().position(|(u, _)| u.as_deref() == Some(chosen)).filter(|&ix| free(&screens[ix])),
        None => screens.iter().position(|s| !s.1 && free(s)).or_else(|| screens.iter().position(|s| s.1)),
    }
}

/// Why the stage display doesn't show on `chosen`, the display it is set to.
fn stage_notice(chosen: &str, screens: &[(Option<String>, bool)]) -> SharedString {
    match screens.iter().any(|(u, _)| u.as_deref() == Some(chosen)) {
        true => t!("Stage display hidden: its display now shows the audience output."),
        false => t!("Stage display disconnected. It comes back when the display reconnects."),
    }
    .into()
}

/// The time of day at `at` (Unix seconds) in the user's own locale and time zone, short style
/// ("9:41 AM", "09:41").
pub(super) fn time_of_day(at: f64) -> String {
    crate::platform::short_time(at, None)
}

/// Time until just after the wall clock's next whole second.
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

/// Amber and red for the sermon timer's last minutes and overtime: 11:1 and 7:1 on black.
const AMBER: u32 = 0xfbbf24;
const RED: u32 = 0xf87171;
/// The sermon timer turns amber this long before its target.
const CLOSING: u64 = 5 * 60;
/// The loaded item's time left turns amber this many seconds before its planned end.
const ITEM_CLOSING: i64 = 60;
/// A new stage message flashes this long, then stays steady.
const FLASH: Duration = Duration::from_secs(3);
/// Sermon lengths offered in the Stage menu, in minutes.
const SERMON_LENGTHS: [u32; 10] = [10, 15, 20, 25, 30, 35, 40, 45, 50, 60];
/// Sent in the language showing: the app's words, not the operator's.
pub(super) const MESSAGE_PRESETS: [&str; 5] =
    [tk!("Repeat chorus"), tk!("One more time"), tk!("Wrap up"), tk!("5 minutes"), tk!("2 minutes")];

/// What the stage display shows, picked in the Stage menu (`stage_layout` setting).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum StageLayout {
    /// The slide now, the next one below it, smaller.
    #[default]
    Lyrics,
    /// The slide now alone, as large as fits.
    Large,
    /// The slide now and the next one at equal size, for singers.
    NextUp,
    /// Clock, timers and message only, huge, for the pulpit.
    Timer,
    /// The slide now and the next one with their chords, for the band.
    Chords,
    /// Every slide of the item, the one on screen bright.
    Song,
    /// The same with the chords, for the band.
    SongChords,
}

impl StageLayout {
    /// Each layout, its settings value and its menu label.
    const ALL: [(StageLayout, &str, &str); 7] = [
        (StageLayout::Lyrics, "lyrics", tk!("Lyrics")),
        (StageLayout::Large, "large", tk!("Lyrics, large")),
        (StageLayout::NextUp, "next", tk!("Next up")),
        (StageLayout::Timer, "timer", tk!("Timer")),
        (StageLayout::Chords, "chords", tk!("Chords")),
        (StageLayout::Song, "song", tk!("Whole song")),
        (StageLayout::SongChords, "song_chords", tk!("Whole song, chords")),
    ];

    /// Whether the band's chords are on it.
    fn has_chords(self) -> bool {
        matches!(self, Self::Chords | Self::SongChords)
    }

    /// The layout a setting or service item names, if this version knows it.
    fn known(value: Option<&str>) -> Option<Self> {
        Self::ALL.iter().find(|(_, key, _)| Some(*key) == value).map(|l| l.0)
    }

    /// A saved setting's layout; missing or unknown is Lyrics.
    fn parse(value: Option<&str>) -> Self {
        Self::known(value).unwrap_or_default()
    }
}

/// Which languages the stage shows of slides in two, picked in the Stage menu (`stage_language` setting).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum StageLanguage {
    #[default]
    Both,
    First,
    Second,
}

impl StageLanguage {
    /// Each choice, its settings value and its menu label.
    const ALL: [(StageLanguage, &str, &str); 3] = [
        (StageLanguage::Both, "both", tk!("Both")),
        (StageLanguage::First, "first", tk!("First only")),
        (StageLanguage::Second, "second", tk!("Second only")),
    ];

    /// A saved setting's choice; missing or unknown is Both.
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

/// A saved sermon length in minutes; missing or unusable is 30.
fn sermon_minutes(value: Option<&str>) -> u32 {
    value.and_then(|v| v.trim().parse().ok()).filter(|m| (1..=600).contains(m)).unwrap_or(30)
}

/// A count-up timer that can pause.
#[derive(Clone, Copy, Default)]
struct Stopwatch {
    /// Time counted before the current run.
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

    /// Time counted, once it has been started.
    fn shown(&self, now: Instant) -> Option<Duration> {
        (self.since.is_some() || !self.banked.is_zero()).then(|| self.elapsed(now))
    }
}

/// Elapsed time as m:ss, or h:mm:ss from an hour.
fn elapsed_text(elapsed: Duration) -> String {
    let secs = elapsed.as_secs();
    match secs {
        3600.. => format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60),
        _ => format!("{}:{:02}", secs / 60, secs % 60),
    }
}

/// How the sermon is doing against its target length.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pace {
    OnTime,
    /// In the last five minutes.
    Closing,
    Over,
}

/// The sermon timer's text and pace: elapsed time, then the overtime past the target ("+3:12").
fn sermon_text(elapsed: Duration, target_minutes: u32) -> (String, Pace) {
    let (secs, target) = (elapsed.as_secs(), u64::from(target_minutes) * 60);
    match secs {
        s if s > target => (format!("+{}", elapsed_text(Duration::from_secs(s - target))), Pace::Over),
        s if s + CLOSING >= target => (elapsed_text(elapsed), Pace::Closing),
        _ => (elapsed_text(elapsed), Pace::OnTime),
    }
}

/// The loaded item's planned time left ("3:12 left"), amber in its last minute, then its overtime
/// ("+0:40 over") in red: the sermon timer's colours.
fn item_left_text(left_secs: i64) -> (String, Pace) {
    let text = |secs: i64| elapsed_text(Duration::from_secs(secs.unsigned_abs()));
    match left_secs {
        s if s < 0 => (t!("+%{time} over", time = text(s)).into(), Pace::Over),
        s if s <= ITEM_CLOSING => (t!("%{time} left", time = text(s)).into(), Pace::Closing),
        s => (t!("%{time} left", time = text(s)).into(), Pace::OnTime),
    }
}

/// Stage timers, message and layout: session state, except the layout, language and sermon length,
/// which are settings. None of it touches `Live` or the audience output.
pub(super) struct StageControls {
    layout: StageLayout,
    language: StageLanguage,
    sermon_minutes: u32,
    service: Stopwatch,
    sermon: Stopwatch,
    /// The message showing on the stage, and its number, which restarts the flash for each one sent.
    message: Option<(SharedString, usize)>,
    sent: usize,
    /// Redraws the operator's timer readout once a second while a timer runs.
    tick: Option<Task<()>>,
    /// "Transpose for the band": semitones the Chords layout moves chords by, -11 to 11.
    pub(super) transpose: i32,
    /// The band's note and the stage layout of the service item on screen (`Operator::read_stage_choices`).
    item: (SharedString, Option<StageLayout>),
}

/// The timers, the message and the band's transpose as they were before practice.
pub(super) struct Aside(Stopwatch, Stopwatch, Option<(SharedString, usize)>, i32);

impl StageControls {
    pub(super) fn aside(&self) -> Aside {
        Aside(self.service, self.sermon, self.message.clone(), self.transpose)
    }

    pub(super) fn new(layout: Option<String>, language: Option<String>, sermon: Option<String>) -> Self {
        Self {
            layout: StageLayout::parse(layout.as_deref()),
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

    /// A timer counts: the toolbar's readout ticks.
    fn running(&self) -> bool {
        self.service.since.is_some() || self.sermon.since.is_some()
    }

    /// The service timer's text and the sermon timer's text and pace, once started.
    fn readouts(&self, now: Instant) -> (Option<SharedString>, Option<(SharedString, Pace)>) {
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

    /// *Stage layout* in a service row's menu: the layout while item `id` is on screen.
    pub(super) fn stage_layout_menu(
        menu: PopupMenu,
        this: &WeakEntity<Operator>,
        id: i64,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let Some(op) = this.upgrade() else { return menu };
        let row = op.read(cx).service.iter().find(|e| e.id == id);
        let chosen = row.and_then(|e| StageLayout::known(e.stage_layout.as_deref()));
        let this = this.clone();
        menu.submenu(t!("Stage layout"), window, cx, move |menu, _, _| {
            let layouts = StageLayout::ALL.iter().map(|&(layout, key, label)| (Some(layout), Some(key), label));
            std::iter::once((None, None, tk!("As chosen in the Stage menu"))).chain(layouts).fold(menu, |menu, (layout, key, label)| {
                let this = this.clone();
                menu.item(PopupMenuItem::new(t!(label)).checked(chosen == layout).on_click(move |_, window, cx| {
                    _ = this.update(cx, |this, cx| {
                        this.update_item(id, |it| it.stage_layout = key.map(Into::into), window, cx);
                    });
                }))
            })
        })
    }

    fn set_stage_layout(&mut self, layout: StageLayout, window: &mut Window, cx: &mut Context<Self>) {
        let key = StageLayout::ALL.iter().find(|l| l.0 == layout).map_or("lyrics", |l| l.1);
        let saved = self.db.set_setting("stage_layout", key);
        self.report(saved, window, cx);
        self.stage_controls.layout = layout;
        cx.notify();
    }

    fn set_transpose(&mut self, semitones: i32, cx: &mut Context<Self>) {
        self.stage_controls.transpose = semitones;
        cx.notify();
    }

    fn set_stage_language(&mut self, language: StageLanguage, window: &mut Window, cx: &mut Context<Self>) {
        let key = StageLanguage::ALL.iter().find(|l| l.0 == language).map_or("both", |l| l.1);
        let saved = self.db.set_setting("stage_language", key);
        self.report(saved, window, cx);
        self.stage_controls.language = language;
        cx.notify();
    }

    fn set_sermon_minutes(&mut self, minutes: u32, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.db.set_setting("stage_sermon_minutes", &minutes.to_string());
        self.report(saved, window, cx);
        self.stage_controls.sermon_minutes = minutes;
        cx.notify();
    }

    /// Starts or pauses the sermon timer (⌘⇧T, the menu) or the service timer.
    pub(super) fn toggle_timer(&mut self, sermon: bool, cx: &mut Context<Self>) {
        let controls = &mut self.stage_controls;
        let timer = if sermon { &mut controls.sermon } else { &mut controls.service };
        timer.toggle(Instant::now());
        self.tick_timers(cx);
        cx.notify();
    }

    /// Practice ended: the timers and the message are as before it, a timer that ran then having run on.
    pub(super) fn restore_stage(&mut self, Aside(service, sermon, message, transpose): Aside, cx: &mut Context<Self>) {
        let controls = &mut self.stage_controls;
        (controls.service, controls.sermon, controls.message, controls.transpose) = (service, sermon, message, transpose);
        self.tick_timers(cx);
    }

    /// Redraws the toolbar's readout each second while a timer runs.
    fn tick_timers(&mut self, cx: &mut Context<Self>) {
        let controls = &mut self.stage_controls;
        if controls.running() {
            // Replaced rather than kept, so only one runs; it ends once no timer runs. Only the toolbar shows the
            // seconds: the stage display ticks itself, and phones count from the start time.
            controls.tick = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(until_next_second()).await;
                    let running = this.update(cx, |this, cx| {
                        this.redraw([Some(&this.panes.toolbar)], cx);
                        this.stage_controls.running()
                    });
                    if !matches!(running, Ok(true)) {
                        break;
                    }
                }
            }));
        }
    }

    /// Starts (`run`) or pauses a timer for a phone: nothing when it is so already.
    pub(super) fn run_timer(&mut self, sermon: bool, run: bool, cx: &mut Context<Self>) {
        let controls = &self.stage_controls;
        if (if sermon { controls.sermon } else { controls.service }).since.is_some() != run {
            self.toggle_timer(sermon, cx);
        }
    }

    /// Stops a timer and sets it back to zero.
    pub(super) fn reset_timer(&mut self, sermon: bool, cx: &mut Context<Self>) {
        let controls = &mut self.stage_controls;
        *(if sermon { &mut controls.sermon } else { &mut controls.service }) = Stopwatch::default();
        if !controls.running() {
            controls.tick = None;
        }
        cx.notify();
    }

    /// Shows a message on the stage display only, until cleared. Empty text clears it.
    pub(super) fn send_stage_message(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = text.trim();
        let controls = &mut self.stage_controls;
        controls.sent += 1;
        controls.message = (!text.is_empty()).then(|| (SharedString::from(text.to_string()), controls.sent));
        cx.notify();
    }

    /// The Stage menu's message dialog: type a message, or send a preset with one click.
    fn open_stage_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t!("Message for the stage")));
        cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.send_stage_message(&input.read(cx).value(), cx);
                window.close_dialog(cx);
            }
        })
        .detach();
        let this = cx.entity().downgrade();
        let showing = self.stage_controls.message.is_some();
        let field = input.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let send = |text: SharedString, this: WeakEntity<Operator>| {
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    _ = this.update(cx, |this, cx| this.send_stage_message(&text, cx));
                    window.close_dialog(cx);
                }
            };
            let presets = MESSAGE_PRESETS.iter().enumerate().map(|(ix, &text)| {
                let text: SharedString = t!(text).into();
                let button = Button::new(("stage-preset", ix)).small().outline().label(text.clone());
                button.on_click(send(text, this.clone()))
            });
            let typed = {
                let (input, this) = (input.clone(), this.clone());
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let text = input.read(cx).value();
                    _ = this.update(cx, |this, cx| this.send_stage_message(&text, cx));
                    window.close_dialog(cx);
                }
            };
            dialog
                .title(t!("Stage message"))
                .w(scaled_px(440., cx))
                .child(
                    v_flex()
                        .gap_3()
                        .child(t!("Shown large on the stage display only, until you clear it. The audience never sees it."))
                        .child(Input::new(&input))
                        .child(h_flex().flex_wrap().gap_2().children(presets)),
                )
                .footer(
                    h_flex()
                        .gap_2()
                        .justify_end()
                        .child(
                            Button::new("stage-message-clear")
                                .label(t!("Clear"))
                                .disabled(!showing)
                                .on_click(send(SharedString::default(), this.clone())),
                        )
                        .child(Button::new("stage-message-send").primary().label(t!("Send")).on_click(typed)),
                )
        });
        field.update(cx, |s, cx| s.focus(window, cx));
    }

    /// The Stage menu's layout, timer and message items, after the displays.
    fn stage_controls_menu(
        menu: PopupMenu,
        entity: WeakEntity<Operator>,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let Some(op) = entity.upgrade() else { return menu };
        let controls = &op.read(cx).stage_controls;
        let (layout, minutes, showing) = (controls.layout, controls.sermon_minutes, controls.message.is_some());
        let (language, transpose) = (controls.language, controls.transpose);
        let timers = [(false, controls.service), (true, controls.sermon)];
        // Submenus: the whole menu must fit the smallest window, which cuts off what hangs over its edge.
        let layouts = entity.clone();
        let name = StageLayout::ALL.iter().find(|l| l.0 == layout).map_or("Lyrics", |l| l.2);
        let menu = menu.separator().submenu(t!("Layout · %{name}", name = t!(name)), window, cx, move |menu, _, _| {
            StageLayout::ALL.iter().fold(menu, |menu, &(l, _, label)| {
                let entity = layouts.clone();
                menu.item(PopupMenuItem::new(t!(label)).checked(layout == l).on_click(move |_, window, cx| {
                    _ = entity.update(cx, |this, cx| this.set_stage_layout(l, window, cx));
                }))
            })
        });
        let languages = entity.clone();
        let name = StageLanguage::ALL.iter().find(|l| l.0 == language).map_or("Both", |l| l.2);
        let menu = menu.submenu(t!("Language · %{name}", name = t!(name)), window, cx, move |menu, _, _| {
            StageLanguage::ALL.iter().fold(menu, |menu, &(l, _, label)| {
                let entity = languages.clone();
                menu.item(PopupMenuItem::new(t!(label)).checked(language == l).on_click(move |_, window, cx| {
                    _ = entity.update(cx, |this, cx| this.set_stage_language(l, window, cx));
                }))
            })
        });
        let menu = {
            // Session only, and only the stage's chords: the song itself is transposed in its editor.
            let step = |label: &'static str, to: i32| {
                let entity = entity.clone();
                PopupMenuItem::new(t!(label)).disabled(to == transpose).on_click(move |_, _, cx| {
                    _ = entity.update(cx, |this, cx| this.set_transpose(to, cx));
                })
            };
            let heading = match transpose {
                0 => t!("Transpose for the band · none"),
                _ => t!("Transpose for the band · %{steps}", steps = format!("{transpose:+}")),
            };
            menu.separator()
                .label(heading)
                .item(step(tk!("Down a semitone"), (transpose - 1).max(-11)))
                .item(step(tk!("Up a semitone"), (transpose + 1).min(11)))
                .item(step(tk!("Reset"), 0))
        };
        let sermon_keys = key_label("secondary-shift-t");
        let menu = timers.into_iter().fold(menu.separator().label(t!("Timers")), |menu, (sermon, timer)| {
            let (toggle_label, reset_label) = match (sermon, timer.since.is_some()) {
                (false, false) => (t!("Start service timer"), t!("Reset service timer")),
                (false, true) => (t!("Pause service timer"), t!("Reset service timer")),
                (true, false) => (t!("Start sermon timer (%{keys})", keys = sermon_keys), t!("Reset sermon timer")),
                (true, true) => (t!("Pause sermon timer (%{keys})", keys = sermon_keys), t!("Reset sermon timer")),
            };
            let (toggle, reset) = (entity.clone(), entity.clone());
            menu.item(PopupMenuItem::new(toggle_label).on_click(move |_, _, cx| {
                _ = toggle.update(cx, |this, cx| this.toggle_timer(sermon, cx));
            }))
            .item(
                PopupMenuItem::new(reset_label)
                    .disabled(timer.shown(Instant::now()).is_none())
                    .on_click(move |_, _, cx| _ = reset.update(cx, |this, cx| this.reset_timer(sermon, cx))),
            )
        });
        let lengths = entity.clone();
        let menu = menu.submenu(t!("Sermon length · %{minutes} min", minutes = minutes), window, cx, move |menu, _, _| {
            SERMON_LENGTHS.iter().fold(menu, |menu, &m| {
                let entity = lengths.clone();
                let item = PopupMenuItem::new(t!("%{minutes} minutes", minutes = m)).checked(m == minutes);
                menu.item(item.on_click(move |_, window, cx| {
                    _ = entity.update(cx, |this, cx| this.set_sermon_minutes(m, window, cx));
                }))
            })
        });
        let (open, clear) = (entity.clone(), entity);
        menu.separator()
            .item(PopupMenuItem::new(t!("Stage message…")).on_click(move |_, window, cx| {
                _ = open.update(cx, |this, cx| this.open_stage_message(window, cx));
            }))
            .item(PopupMenuItem::new(t!("Clear stage message")).disabled(!showing).on_click(move |_, _, cx| {
                _ = clear.update(cx, |this, cx| this.send_stage_message("", cx));
            }))
    }

    /// The text of the toolbar's readout of running stage timers, None while there is none. `short`: the times
    /// without their names (service first), for narrow windows.
    pub(super) fn timers_label(&self, short: bool) -> Option<String> {
        let (service, sermon) = self.stage_controls.readouts(Instant::now());
        let parts = [
            service.map(|t| if short { t.to_string() } else { t!("Service %{time}", time = t).into_owned() }),
            sermon.map(|(t, _)| if short { t.to_string() } else { t!("Sermon %{time}", time = t).into_owned() }),
        ];
        let label = parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        (!label.is_empty()).then_some(label)
    }

    /// That readout; clicking it starts or pauses the sermon timer.
    pub(super) fn render_stage_timers(&self, short: bool, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        self.timers_label(short).map(|label| {
            let target = self.stage_controls.sermon_minutes;
            Button::new("stage-timers")
                .small()
                .ghost()
                .icon(IconName::Timer)
                .label(label)
                // Tabular digits: the readout doesn't jitter as the seconds tick.
                .font_features(TABULAR.clone())
                .tooltip(t!(
                    "Timers on the stage display. Click to start or pause the sermon timer (%{keys}); \
                     its target is %{minutes} minutes",
                    keys = key_label("secondary-shift-t"),
                    minutes = target
                ))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_timer(true, cx)))
        })
    }
}

impl Operator {
    /// ⌘⇧M: turns the stage display off, or on, on the display `stage_screen` picks.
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

    /// The stage window, once it has opened and while it is open.
    pub(super) fn stage_window(&self, cx: &mut App) -> Option<AnyWindowHandle> {
        self.stage.as_ref()?.handle.filter(|handle| handle.update(cx, |_, _, _| ()).is_ok())
    }

    /// Why the stage display, though turned on, has no display to show on, for *Check service…*.
    pub(super) fn stage_missing(&self, cx: &mut App) -> Option<SharedString> {
        let chosen = self.stage_display.as_deref()?;
        let (screens, output_on) = self.screens(&cx.displays(), cx);
        stage_screen(Some(chosen), output_on.as_deref(), &screens).is_none().then(|| stage_notice(chosen, &screens))
    }

    /// The toolbar's stage menu: a display's UUID, or None for off. Remembered in settings.
    pub(super) fn choose_stage(&mut self, uuid: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let (screens, output_on) = self.screens(&cx.displays(), cx);
        if let Some(uuid) = &uuid
            && stage_screen(Some(uuid), output_on.as_deref(), &screens).is_none()
        {
            let notice = t!("That display shows the audience output. Pick another one for the stage display.");
            window.push_notification(Notification::warning(notice).id::<StageNotice>(), cx);
            return;
        }
        let saved = self.db.set_setting("stage_display", uuid.as_deref().unwrap_or(""));
        self.report(saved, window, cx);
        self.stage_display = uuid;
        self.sync_stage(window, cx);
    }

    /// Each display's UUID and whether it is the operator's screen, and the UUID of the display
    /// the audience output covers, or opens on next.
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
                    window.push_notification(Notification::warning(notice).id::<StageNotice>(), cx);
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
        // Placed by hand: the bar names the display it goes on, unless that is the operator's own.
        let primary = crate::platform::primary_display(cx).map(|d| d.id());
        let to = (Some(display.id()) != primary)
            .then(|| cx.displays().iter().position(|d| d.id() == display.id()))
            .flatten()
            .map(|ix| SharedString::from(display_name(ix, display, primary)));
        let this = cx.entity().downgrade();
        let sync = Self::from_outside(window, cx, Self::sync_stage);
        let operator = window.window_handle();
        let task = cx.open_window(options, move |window, cx| {
            if cover {
                crate::platform::cover_screen(window);
                window.observe_window_display({
                    let sync = sync.clone();
                    move |_, cx| cx.defer(sync.clone())
                })
                .detach();
            }
            // Closing the plain window on the operator's screen turns the stage display off.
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

    /// The stage window was closed by hand.
    fn stage_closed(&mut self, cx: &mut Context<Self>) {
        self.stage = None;
        self.stage_display = None;
        if let Err(e) = self.db.set_setting("stage_display", "") {
            log::error!("{e:#}");
        }
        cx.notify();
    }

    /// The toolbar's stage display menu: off, or any display but the audience output's. Its label stays
    /// "Stage" (highlighted while on) so it keeps its width; the state is in its tooltip and spoken name.
    /// `short`: only its icon.
    pub(super) fn render_stage_menu(&mut self, short: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let displays = cx.displays();
        let (screens, output_on) = self.screens(&displays, cx);
        let primary = crate::platform::primary_display(cx).map(|d| d.id());
        let chosen = self.stage_display.clone();
        let shown = chosen.as_ref().and_then(|c| screens.iter().position(|(u, _)| u.as_ref() == Some(c)));
        let state = match (&chosen, shown.filter(|_| self.stage.is_some())) {
            (None, _) => t!("Stage off"),
            (Some(_), Some(ix)) => t!("Stage · Display %{n}", n = ix + 1),
            (Some(_), None) => t!("Stage · waiting"),
        };
        let keys = key_label("secondary-shift-m");
        let tip = t!("Stage display for the band: display, layout, timers and message (%{keys})", keys = keys);
        let entity = cx.entity().downgrade();
        Button::new("stage")
            .small()
            .ghost()
            .icon(IconName::MonitorSpeaker)
            .when(!short, |b| b.label(t!("Stage")))
            .selected(chosen.is_some())
            .accessibility_label(state.clone())
            .tooltip(format!("{state}\n{tip}"))
            .dropdown_menu(move |menu, window, cx| {
                // With larger text it is taller than the smallest window: there it scrolls.
                let menu = match large_text(cx) {
                    true => menu.scrollable(true).max_h(window.viewport_size().height - px(48.)),
                    false => menu,
                };
                let off = entity.clone();
                let menu = menu.item(PopupMenuItem::new(t!("Off")).checked(chosen.is_none()).on_click(move |_, window, cx| {
                    _ = off.update(cx, |this, cx| this.choose_stage(None, window, cx));
                }));
                let menu = displays.iter().enumerate().fold(menu.separator(), |menu, (ix, d)| {
                    let Some(uuid) = display_uuid(d) else { return menu };
                    // The audience output's display is listed, so the reason is plain, but can't be picked.
                    let free = stage_screen(Some(&uuid), output_on.as_deref(), &screens).is_some();
                    let name = display_name(ix, d, primary);
                    let label = if free { name } else { t!("%{name} · audience output", name = name).into_owned() };
                    let entity = entity.clone();
                    let checked = chosen.as_deref() == Some(uuid.as_str());
                    menu.item(PopupMenuItem::new(label).checked(checked).disabled(!free).on_click(move |_, window, cx| {
                        _ = entity.update(cx, |this, cx| this.choose_stage(Some(uuid.clone()), window, cx));
                    }))
                });
                Self::stage_controls_menu(menu, entity.clone(), window, cx)
            })
    }

    /// What the stage display shows now.
    fn stage_info(&self, cx: &App) -> StageInfo {
        let live = self.live.read(cx);
        let entry = |id: Option<i64>| self.service.iter().find(|e| Some(e.id) == id).map(|e| e.label.clone());
        // The next item with its planned length, so the band knows how long it runs.
        let with_length = |e: &service::Entry| match e.planned_minutes {
            Some(m) => t!("%{item} · %{minutes} min", item = e.label, minutes = m).into(),
            None => e.label.clone(),
        };
        let (next, next_section) = self.up_next(cx);
        // The band keeps the words while the audience's text is cleared, also once another item is loaded.
        let cleared_slide = self.live_ix.filter(|_| self.cleared).and_then(|ix| self.slide_live(ix)).or_else(|| {
            let (slides, ix) = self.words_on_screen().filter(|_| self.cleared)?;
            Some(Live { text: slides[ix].text.clone(), prose: slides[ix].verses.is_some(), ..live.clone() })
        });
        // The band reads a media slide's name in place of words.
        let named = |live: Live| match &live.media {
            Some(m) => Live { text: m.name.clone(), ..live },
            None => live,
        };
        let (now, next) = (named(cleared_slide.unwrap_or_else(|| live.clone())), named(next));
        let (service_timer, sermon_timer) = self.stage_controls.readouts(Instant::now());
        // The next slide is `up_next`'s target.
        let target = next_target(self.cue, self.live_ix, self.cleared, self.at_item_end(), self.item_at(1));
        let next_ix = match target {
            Next::Slide(ix) => Some(ix),
            // shortcut: the following item's first slide shows its words without chords; carry chords
            // through `first_slide` if bands ask for them at item changes.
            Next::Item(_) => None,
        };
        let next_counts = match target {
            Next::Slide(ix) => ix < self.slides.len() && matches!(self.custom, Some(Item::Countdown { .. })),
            Next::Item(ix) => matches!(self.service[ix].item, Item::Countdown { .. }),
        };
        let on_screen = self.item_on_screen();
        // In every layout: a wireless screen may be in the Chords layout by itself.
        let (slide, song) = on_screen.as_ref().map_or((None, None), |on| (on.slides.get(on.ix), on.song));
        let now_chords = self.stage_chords(slide, song, &now);
        let next_chords = self.stage_chords(next_ix.and_then(|ix| self.slides.get(ix)), self.song.as_ref(), &next);
        // New choices wait for the next slide: until then the slide there may be of another section than the words up.
        let section = slide.filter(|s| !self.live_waits || s.text == now.text).map(|s| s.label.clone()).unwrap_or_default();
        // The item on screen may have a layout of its own.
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
    /// The QA channel's `stage_menu/<layout, language or transpose>/<value>`: that choice in the Stage menu.
    pub fn qa_stage_menu(&mut self, what: &str, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            "layout" => self.set_stage_layout(StageLayout::parse(Some(value)), window, cx),
            "transpose" => self.set_transpose(value.parse().unwrap_or(0), cx),
            _ => self.set_stage_language(StageLanguage::parse(Some(value)), window, cx),
        }
    }

    /// The QA channel's `sermon_timer`, `service_timer` and `stage_message` ([qa](crate::qa)).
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
        wire::Stage {
            layout: StageLayout::ALL.iter().find(|l| l.0 == info.layout).map_or("lyrics", |l| l.1),
            language: StageLanguage::ALL.iter().find(|l| l.0 == info.language).map_or("both", |l| l.1),
            title: joined([&info.title, &info.section]),
            practice: info.practice,
            badge: badge(&info),
            on_screen: info.on_screen.as_ref().map(|text| text.to_string()),
            now_slide: slide(&info.now, &info.now_chords, self.item_on_screen().and_then(|on| on.song)),
            next_slide: slide(&info.next, &info.next_chords, self.song.as_ref()),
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

/// The captions a page shows: the end of what was heard, enough for three lines on a phone.
pub(super) fn caption_text(previous: &str, current: &str) -> String {
    let text = format!("{previous} {current}");
    let text = text.trim();
    match text.char_indices().rev().nth(399) {
        Some((at, _)) => text[at..].to_string(),
        None => text.to_string(),
    }
}

/// The non-empty parts joined with " · ": the header's "Amazing Grace · Verse 1".
fn joined(parts: [&SharedString; 2]) -> String {
    parts.into_iter().filter(|p| !p.is_empty()).map(|p| p.as_ref()).collect::<Vec<&str>>().join(" · ")
}

/// What the audience sees instead of the words, for the header's badge: black wins over the logo, which wins over
/// cleared text.
fn badge(info: &StageInfo) -> Option<&'static str> {
    match (info.black, info.cleared) {
        (true, _) => Some("black"),
        _ if info.logo => Some("logo"),
        (false, true) => Some("cleared"),
        _ => None,
    }
}

/// What the stage display shows, gathered from the operator.
#[derive(Clone, Default, PartialEq)]
struct StageInfo {
    /// The slide on screen, cleared text included.
    now: Live,
    /// Its item's title and section label.
    title: SharedString,
    section: SharedString,
    /// A live countdown's time left.
    countdown: Option<SharedString>,
    /// A media video's or audio file's time left, a slide show's next slide.
    media_times: Option<SharedString>,
    /// The audience sees none of it.
    practice: bool,
    cleared: bool,
    black: bool,
    /// The audience sees the logo screen.
    logo: bool,
    /// The audience message on screen, so the band knows.
    on_screen: Option<SharedString>,
    /// Live captions, while they are on and Settings → Sermon Listener → Captions shows them here too.
    captions: Option<Arc<crate::layers::Captions>>,
    /// What NEXT previews, and its section label.
    next: Live,
    next_section: SharedString,
    /// NEXT shows a countdown, whose time left changes each second.
    next_counts: bool,
    /// The service item that comes next, with its planned length.
    next_item: SharedString,
    /// The loaded service item's planned time left (or overtime) and pace; None without a length.
    item_left: Option<(SharedString, Pace)>,
    layout: StageLayout,
    language: StageLanguage,
    /// The band's note on the service item on screen, or on the one loaded before anything is.
    note: SharedString,
    /// The timers once started; the sermon one with its pace.
    service_timer: Option<SharedString>,
    sermon_timer: Option<(SharedString, Pace)>,
    /// The stage message and its number (a new number flashes again).
    message: Option<(SharedString, usize)>,
    /// The slide now and next with their chords, already transposed, for the Chords layout.
    now_chords: SharedString,
    next_chords: SharedString,
    /// The band's transpose, shown in the header of the layouts with chords.
    transpose: i32,
    /// *Whole song*'s slides, with or without chords, and the one on screen; None in another layout, and with no item's
    /// words on screen, when that layout looks as Lyrics.
    song: Option<(Vec<SongSlide>, usize)>,
}

/// A slide of *Whole song*.
#[derive(Clone, Default, PartialEq)]
struct SongSlide {
    label: SharedString,
    /// Its words or, when it is a `chart`, its lines with their chords, already transposed.
    text: SharedString,
    chart: bool,
}

pub(super) struct StageView {
    operator: WeakEntity<Operator>,
    info: StageInfo,
    clock: SharedString,
    /// The words, in a view of their own: a clock or timer tick and a message's flash redraw the rest.
    slides: Entity<StageSlides>,
    /// How often it looks again (`tick_every`), and the task that does.
    every: Duration,
    _tick: Task<()>,
    /// A look is queued for the end of this turn: the operator and `Live` both notify for one slide change.
    due: bool,
    /// Where the app can't place windows, what the operator moves and fills it with.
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

/// Time until just after the wall clock's next whole minute.
fn until_next_minute() -> Duration {
    let into = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    Duration::from_secs(59 - into.as_secs() % 60) + until_next_second()
}

/// How long `StageView::tick` sleeps when it looks again every `every`. The clock looks at least every 5 s: a
/// timer can fire late after a sleep, and a clock or time-zone change moves the minute's turn.
fn wait_for(every: Duration) -> Duration {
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
        let slides = cx.new(|_| StageSlides {
            shown,
            now_theme: stage_theme(0xffffff, true, 24.),
            next_theme: stage_theme(DIM, false, 24.),
            large_theme: stage_theme(0xffffff, true, 45.),
        });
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

    /// `refresh` once at the end of this turn, however many notifies asked for it.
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
        let viewport = window.viewport_size();
        // Over the bottom (or top) of whatever the layout shows, drawn like the output's.
        let captions = self.info.captions.clone().map(|c| {
            crate::layers::render_captions(&c, None, viewport, window, cx).absolute().inset_0()
        });
        // Sizes are shares of the window's height, so it reads the same on any screen.
        let vh = f32::from(viewport.height) / 100.;
        let info = &self.info;
        let now_line = joined([&info.title, &info.section]);
        let badge = badge(info).map(|badge| match badge {
            "black" => (t!("BLACK"), rgb(0x525252), white()),
            "logo" => (t!("LOGO"), rgb(0x2563eb), white()),
            _ => (t!("CLEARED"), rgb(0xfbbf24), black()),
        });
        let (timer, clock) = (info.layout == StageLayout::Timer, self.clock.clone());
        let header = bar(8., vh)
            // The pulpit's Timer layout leaves the words out.
            .child(div().flex_1().min_w_0().truncate().text_color(white()).when(!timer, |d| d.child(now_line)))
            .children(info.practice.then(|| (t!("PRACTICE"), rgb(AMBER), black())).into_iter().chain(badge).map(|(text, bg, fg)| {
                let pill = div().flex_none().px(px(1.2 * vh)).rounded(px(0.6 * vh)).font_weight(FontWeight::BOLD);
                pill.bg(bg).text_color(fg).child(text)
            }))
            .when_some(info.on_screen.clone(), |d, text| {
                d.child(div().max_w(px(60. * vh)).truncate().text_color(rgb(AMBER)).child(t!("On screen: %{text}", text = text)))
            })
            .when_some(info.countdown.clone(), |d, left| d.child(t!("Countdown %{time}", time = left)))
            .when_some(info.media_times.clone(), |d, times| d.child(div().text_color(white()).child(times)))
            // Layouts without a NEXT bar say what comes next up here.
            .when((matches!(info.layout, StageLayout::Large | StageLayout::Timer) || info.song.is_some()) && !info.next_item.is_empty(), |d| {
                d.child(div().max_w(px(50. * vh)).truncate().child(t!("Then: %{item}", item = info.next_item)))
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
            // Drawn fresh while assistive technology is on: a reused view drops out of its tree (`cached_pane`).
            _ if window.is_a11y_active() => page.children(banner).child(self.slides.clone()),
            _ => page.children(banner).child(self.slides.clone().cached(StyleRefinement::default().w_full().flex_1())),
        };
        let drawn = page.children(captions);
        match &self.by_hand {
            Some(by_hand) => by_hand.decorate(drawn, window),
            None => drawn.into_any_element(),
        }
    }
}

/// The stage message's and the band's note's heights, in hundredths of the window's height.
const MESSAGE_H: f32 = 14.;
const NOTE_H: f32 = 6.;

/// A stage row `height` hundredths of the window's height (`vh` points each) tall.
fn bar(height: f32, vh: f32) -> Div {
    h_flex().flex_none().h(px(height * vh)).px(px(2. * vh)).gap(px(2. * vh))
}

fn pace_color(pace: Pace) -> Hsla {
    match pace {
        Pace::OnTime => white(),
        Pace::Closing => rgb(AMBER).into(),
        Pace::Over => rgb(RED).into(),
    }
}

/// What the stage's words show: the slides now and next with their chords, and the NEXT bar's labels.
#[derive(Clone, Default, PartialEq)]
struct Slides {
    layout: StageLayout,
    now: Live,
    next: Live,
    now_chords: SharedString,
    next_chords: SharedString,
    next_section: SharedString,
    next_item: SharedString,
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
        Self {
            layout: info.layout,
            now: spoken(&info.now),
            next: spoken(&info.next),
            now_chords: info.now_chords.clone(),
            next_chords: info.next_chords.clone(),
            next_section: info.next_section.clone(),
            next_item: info.next_item.clone(),
            taken: info.message.as_ref().map_or(0., |_| MESSAGE_H) + if info.note.is_empty() { 0. } else { NOTE_H },
            song: info.song.as_ref().map(|(slides, ix)| {
                // A chart has the original's lines alone, which any language leaves as they are.
                (slides.iter().map(|s| SongSlide { text: info.language.of(&s.text), ..s.clone() }).collect(), *ix)
            }),
        }
    }

    /// The slide *Whole song* lights.
    fn lit(&self) -> Option<&str> {
        self.song.as_ref().map(|(slides, at)| slides[*at].text.as_ref())
    }
}

/// The stage's words under its header, laid out again only when they change.
struct StageSlides {
    shown: Slides,
    now_theme: Arc<Theme>,
    next_theme: Arc<Theme>,
    /// The "Lyrics, large" layout's slide: as large as fits.
    large_theme: Arc<Theme>,
}

impl Render for StageSlides {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::qa::render("stage_slides", cx);
        let viewport = window.viewport_size();
        let vh = f32::from(viewport.height) / 100.;
        let info = &self.shown;
        let taken = info.taken;
        let slide = |live: &Live, theme: &Arc<Theme>, height: f32, window: &mut Window| {
            let (text, group, theme) = (live.text.clone(), live.group.clone(), theme.clone());
            let live = Live { text, group, prose: live.prose, theme, ..Live::default() };
            let area = size(viewport.width, px(height * vh));
            div().flex_none().h(area.height).child(render_text(&live, area, window))
        };
        let next_bar = |d: Div| {
            d.border_t_1()
                .border_color(rgb(0x404040))
                .text_size(px(3. * vh))
                .child(div().flex_none().font_weight(FontWeight::BOLD).child(t!("NEXT")))
                .child(div().flex_1().min_w_0().truncate().child(info.next_section.clone()))
                .when(!info.next_item.is_empty(), |d| {
                    d.child(div().min_w_0().truncate().child(t!("Then: %{item}", item = info.next_item)))
                })
        };
        // The words end the side margin (2 vh) above the bottom edge, out of the last slide's height.
        let edge = || div().flex_none().h(px(2. * vh));
        let page = v_flex().size_full();
        if let Some((slides, at)) = &info.song {
            return page.child(whole_song(slides, *at, viewport.width, 92. - taken, vh));
        }
        match info.layout {
            StageLayout::Lyrics | StageLayout::Song | StageLayout::SongChords => page
                .child(slide(&info.now, &self.now_theme, 60. - taken, window))
                .child(next_bar(bar(6., vh)))
                .child(slide(&info.next, &self.next_theme, 24., window))
                .child(edge()),
            StageLayout::Large => {
                page.child(slide(&info.now, &self.large_theme, 90. - taken, window)).child(edge())
            }
            StageLayout::Chords => {
                // Slides without chords (a passage, a custom slide) look as in the Lyrics layout.
                let chart = |text: &SharedString, live: &Live, now: bool, height: f32, window: &mut Window| {
                    let (theme, color, max) =
                        if now { (&self.now_theme, 0xffffff, 9.) } else { (&self.next_theme, DIM, 6.) };
                    if !crate::chords::has_chords(text) {
                        return slide(live, theme, height, window);
                    }
                    chord_chart::chord_chart(text, size(viewport.width, px(height * vh)), max * vh, color, now)
                };
                page.child(chart(&info.now_chords, &info.now, true, 60. - taken, window))
                    .child(next_bar(bar(6., vh)))
                    .child(chart(&info.next_chords, &info.next, false, 24., window))
                    .child(edge())
            }
            StageLayout::NextUp => {
                let half = (84. - taken) / 2.;
                page.child(slide(&info.now, &self.now_theme, half, window))
                    .child(next_bar(bar(6., vh)))
                    .child(slide(&info.next, &self.next_theme, half, window))
                    .child(edge())
            }
            // Drawn by the stage view itself: clock and timers.
            StageLayout::Timer => page,
        }
    }
}

/// *Whole song*'s text, in hundredths of the window's height; a section's label is 0.7 of it, a row 1.25 of it. Smaller
/// where a slide with its chords would not fit whole (`song_scale`).
const SONG_TEXT: f32 = 5.;

/// The slides of *Whole song* from a little before `at`, its slide bright and marked, in an area `height` hundredths of
/// the window's height (`vh` points each) tall. Only what can be seen is laid out: Psalm 119 has 176 slides.
fn whole_song(slides: &[SongSlide], at: usize, width: Pixels, height: f32, vh: f32) -> Div {
    let size = SONG_TEXT * vh;
    // shortcut: rows are estimated from an average letter's width, so the slide on screen stands a row or two higher or
    // lower than meant with very wide or narrow text; measure the text if a band notices.
    let rows_at = |smaller: f32| {
        let letters = (f32::from(width) - 8. * vh) / (0.5 * size * smaller);
        slides.iter().map(move |slide| song_rows(slide, letters))
    };
    let seen = height / (SONG_TEXT * 1.25);
    let smaller = song_scale(seen * 0.85, |smaller| rows_at(smaller).fold(0., f32::max));
    let rows: Vec<f32> = rows_at(smaller).collect();
    let (size, seen) = (size * smaller, seen / smaller);
    // Some room to spare, or a wrong estimate would cut the song's last line.
    let first = first_shown(&rows, at, seen * 0.4, seen * 0.85);
    let mut room = seen * 1.5;
    let shown = slides.iter().enumerate().skip(first).zip(&rows[first..]).take_while(|(_, rows)| {
        room -= **rows;
        room + **rows > 0.
    });
    let column = v_flex().px(px(2. * vh)).text_size(px(size)).line_height(relative(1.25));
    let column = column.children(shown.map(|((ix, slide), _)| {
        // A section in several slides is named once.
        let named = !slide.label.is_empty() && (ix == first || slides[ix - 1].label != slide.label);
        let words = if slide.chart { "" } else { &slide.text };
        v_flex()
            .flex_none()
            .mb(px(0.6 * size))
            .pl(px(1.5 * vh))
            .border_l(px(0.6 * vh))
            .border_color(if ix == at { white() } else { black() })
            .when(ix == at, |d| d.text_color(white()))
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
fn letter_width(c: char) -> f32 {
    if matches!(c, '\u{1100}'..='\u{115f}' | '\u{2e80}'..='\u{a4cf}' | '\u{ac00}'..='\u{d7a3}' | '\u{f900}'..='\u{faff}' | '\u{ff01}'..='\u{ff60}' | '\u{20000}'..='\u{3ffff}') { 2. } else { 1. }
}

/// How much smaller *Whole song*'s text is, for the tallest slide to fit in `seen` rows: one size for all of them, as no
/// one can scroll this display. `tallest` is its height at a size, as smaller text wraps into fewer rows.
fn song_scale(seen: f32, tallest: impl Fn(f32) -> f32) -> f32 {
    let mut scale = 1.;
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
        Pace, Slides, SongSlide, StageInfo, StageLanguage, StageLayout, Stopwatch, elapsed_text, item_left_text, sermon_minutes, sermon_text, stage_screen, song_scale, first_shown, song_rows,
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
        // NEXT shows a countdown's time left, which changes each second.
        let next_counts = StageInfo { next_counts: true, ..StageInfo::default() };
        assert_eq!(tick_every(&next_counts), secs(1));
        let wait = until_next_minute();
        assert!(wait > Duration::from_millis(5) && wait <= secs(61), "{wait:?}");
        // The clock looks again just after the minute turns, and at least every 5 s, so a sleep or a clock or
        // time-zone change shows within seconds.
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
        // Shorter than the warning: amber from the start.
        assert_eq!(sermon_text(secs(0), 3).1, Pace::Closing);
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

    /// Nothing is above the first slides, and the one on screen never leaves the upper part, however tall those before it.
    #[test]
    fn the_whole_song_starts_a_little_before_the_slide_on_screen() {
        let even = [3.; 10];
        assert_eq!((0..5).map(|at| first_shown(&even, at, 6.5, 12.)).collect::<Vec<_>>(), [0, 0, 0, 1, 2]);
        // The last ones stand lower: what is after them fits, and nothing more comes.
        assert_eq!([7, 8, 9].map(|at| first_shown(&even, at, 6.5, 12.)), [5, 6, 6]);
        assert_eq!(first_shown(&[2., 40., 2.], 2, 6.5, 12.), 2);
        assert_eq!(first_shown(&[2.], 0, 6.5, 12.), 0);
        // A long line wraps; an empty slide still takes its place.
        let slide = |text: &'static str, chart| SongSlide { text: text.into(), chart, ..SongSlide::default() };
        assert_eq!(song_rows(&slide("Holy holy\nLord God Almighty", false), 10.), 1. + 1. + 2.);
        assert_eq!(song_rows(&slide("", false), 10.), 1.);
        assert_eq!(song_rows(&slide("여호와는 나의 목자", false), 10.), 1. + 2.);
        // Brackets in an announcement are its words; a chart's are chords, each with a row of its own.
        assert_eq!(song_rows(&slide("[G] [C]\n[G]Holy holy", false), 20.), 1. + 2.);
        assert!((song_rows(&slide("[G] [C]\n[G]Holy holy\nholy", true), 20.) - (1. + 0.6 + 1.6 + 1.)).abs() < 1e-3);
    }

    /// Wherever the song is, the slide on screen ends inside the window, however tall it is.
    #[test]
    fn a_tall_slide_is_wholly_in_view() {
        let (short, long) = ("[G]Holy [C]holy\n[G] [C]", "[G]Holy [C]holy\n".repeat(12));
        let slide = |text: &str| SongSlide { text: text.to_string().into(), chart: true, ..SongSlide::default() };
        let slides: Vec<SongSlide> = (0..14).map(|n| slide(if n % 5 == 3 { &long } else { short })).collect();
        let rows: Vec<f32> = slides.iter().map(|s| song_rows(s, 40.)).collect();
        for seen in [10., 12.5, 30.] {
            let seen = seen / song_scale(seen, |_| rows.iter().copied().fold(0., f32::max));
            for at in 0..slides.len() {
                let end: f32 = rows[first_shown(&rows, at, seen * 0.4, seen)..=at].iter().sum();
                assert!(end <= seen + 1e-3, "slide {at} ends {end} rows down of {seen}");
            }
        }
        assert_eq!(song_scale(12., |_| 11.), 1.);
        // Lines that don't wrap, and a paragraph, whose rows get fewer as well.
        assert!((0.47..=0.5).contains(&song_scale(12., |_| 24.)) && (0.67..=0.71).contains(&song_scale(12., |scale| 24. * scale)));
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
        // The words the size is fitted to as well.
        assert_eq!((one.text.as_ref(), one.group.iter().map(|t| t.as_ref()).collect::<Vec<&str>>()), (first, vec![first, first]));
        let one = shown(StageLanguage::Second, &now);
        assert_eq!((one.text.as_ref(), one.group.iter().map(|t| t.as_ref()).collect::<Vec<&str>>()), (second, vec![second, first]));
        // A slide without the language shows what it has.
        for (language, text) in [(StageLanguage::Second, first), (StageLanguage::First, &only_second), (StageLanguage::Second, "")] {
            let live = Live { text: text.to_string().into(), ..Live::default() };
            assert_eq!(shown(language, &live).text.as_ref(), text, "{language:?}");
        }
        assert_eq!(StageLanguage::parse(Some("second")), StageLanguage::Second);
        assert_eq!([StageLanguage::parse(None), StageLanguage::parse(Some("latin"))], [StageLanguage::Both; 2]);
    }

    fn screens(list: &[(&str, bool)]) -> Vec<(Option<String>, bool)> {
        list.iter().map(|(u, primary)| (Some(u.to_string()), *primary)).collect()
    }

    #[test]
    fn the_stage_never_shares_the_output_display() {
        let three = screens(&[("laptop", true), ("projector", false), ("stage", false)]);
        assert_eq!(stage_screen(Some("stage"), Some("projector"), &three), Some(2));
        assert_eq!(stage_screen(Some("projector"), Some("projector"), &three), None);
        // Gone: nothing until it comes back.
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
