//! The output windows ([outputs](crate::outputs)): shown and hidden together, each over its display
//! or in a capture window, kept on its display while screens come and go (a loose HDMI cable or a
//! projector power cycling mid-service). The stage display (stage.rs) opens its window the same way.
use super::{Operator, ToggleOutput};
use crate::library::Prefs;
use crate::output::{ByHand, Cue, Live, OutputView, transition};
use crate::outputs::{self, Backdrop, Target};
use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

/// Lets "reconnected" replace the "disconnected" notice.
struct ProjectorNotice;

/// What the output window needs after the displays changed.
#[derive(Debug, PartialEq)]
enum Fix {
    /// Its display went away: close it and wait, black, for the display to come back.
    Lost,
    /// The display it waits for is back: open it there, still black.
    Back,
    /// macOS moved it off its display, which is still there: open it there again.
    Moved,
}

/// One output's window, by index into `Prefs.outputs`.
#[derive(Default)]
pub(super) struct OutputWindow {
    handle: Option<AnyWindowHandle>,
    /// UUID of the display the borderless window covers, to notice it going away.
    cover: Option<String>,
    /// Should be open but its display is missing: it reopens when the display is back.
    waiting: bool,
    /// What the window draws: the shared `Live` through the output's look. New at each opening, so a
    /// window that finishes opening after its output changed or was hidden can tell.
    live: Option<Entity<Live>>,
    /// An ordinary window the operator drags onto its display and fills (`Placement::ByHand`). Its
    /// `cover` is the display it fills, else the one it opened for: it never counts as moved.
    by_hand: bool,
}

/// How a projection window gets onto its display.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Placement {
    /// Borderless over the whole display, placed by the app.
    Covers,
    /// A normal window on the operator's own screen, so the controls stay visible.
    OwnScreen,
    /// The app can't place it (`platform::places_windows`): an ordinary window, wherever the desktop
    /// puts it, that the operator drags onto the display and fills (`ByHand`).
    ByHand,
}

/// What an output's window was opened for. A settings change that alters it reopens the window;
/// any other change (a name, a look's theme or layers) only redraws it.
#[derive(Clone, PartialEq)]
pub(super) struct Layout {
    target: Target,
    enabled: bool,
    /// Opened transparent: a window output with a Transparent look. Over a display it would show the
    /// desktop behind it, so there the look draws on black.
    clear: bool,
    /// Plays a media video's sound.
    sound: bool,
}

pub(super) fn layout(prefs: &Prefs) -> Vec<Layout> {
    let (looks, sound) = (prefs.all_looks(), outputs::sound_output(&prefs.outputs));
    let each = |(i, o): (usize, &outputs::Output)| Layout {
        target: o.target.clone(),
        enabled: o.enabled,
        clear: clear(o, &looks),
        sound: sound == Some(i),
    };
    prefs.outputs.iter().enumerate().map(each).collect()
}

fn clear(output: &outputs::Output, looks: &[outputs::Look]) -> bool {
    output.target == Target::Window && outputs::find(looks, &output.look).background == Backdrop::Transparent
}

/// The display each output opens on, by index into `displays` (UUID, is the operator's screen).
/// `wanted`: per output, its chosen display (Some(None) = any), or None for a window or an output
/// that is off. A connected chosen display is taken first, even when another output has it too.
/// Then outputs with nothing chosen take the first display that is neither the operator's nor
/// taken. Last, the first output whose display is missing opens wherever it can, the operator's
/// screen included, as the single output always did; any other waits for its own display.
fn assign(wanted: &[Option<Option<&str>>], displays: &[(Option<String>, bool)]) -> Vec<Option<usize>> {
    let find = |uuid: &str| displays.iter().position(|(u, _)| u.as_deref() == Some(uuid));
    let mut on: Vec<Option<usize>> = wanted.iter().map(|w| w.flatten().and_then(find)).collect();
    let unset = (0..wanted.len()).filter(|&i| wanted[i] == Some(None));
    let first_missing = (matches!(wanted.first(), Some(Some(Some(_)))) && on[0].is_none()).then_some(0);
    for i in unset.chain(first_missing) {
        let free = (0..displays.len()).find(|&ix| !displays[ix].1 && !on.contains(&Some(ix)));
        on[i] = free.or((i == 0 && !displays.is_empty()).then_some(0));
    }
    on
}

/// Which of the outputs `assign` placed (`wanted` and `on` as there) have no screen of their own: none at all,
/// or the operator's own though it isn't the one chosen.
fn without_display(wanted: &[Option<Option<&str>>], on: &[Option<usize>], displays: &[(Option<String>, bool)]) -> Vec<usize> {
    let missing = |i: usize| match (wanted[i], on[i]) {
        (None, _) => false,
        (_, None) => true,
        (Some(chosen), Some(ix)) => displays[ix].1 && (chosen.is_none() || displays[ix].0.as_deref() != chosen),
    };
    (0..wanted.len()).filter(|&i| missing(i)).collect()
}

/// `cover`: the UUID of the display the borderless output was opened on and of the one it is on
/// now, while it is open. `waiting`: the output should be open but its display is missing.
/// `chosen`: the display picked for the output. `assigned`: the display `assign` gives it now.
/// `displays`: each connected display's UUID, and whether it is the operator's own screen.
fn output_fix(
    cover: Option<(&str, Option<&str>)>,
    waiting: bool,
    chosen: Option<&str>,
    assigned: Option<usize>,
    displays: &[(Option<String>, bool)],
) -> Option<Fix> {
    let present = |uuid: &str| displays.iter().any(|(u, _)| u.as_deref() == Some(uuid));
    // Back on the chosen display, or with none chosen on a free one that isn't the operator's own.
    let back = || assigned.is_some_and(|ix| chosen.map_or(!displays[ix].1, |c| displays[ix].0.as_deref() == Some(c)));
    match cover {
        Some((opened_on, _)) if !present(opened_on) => Some(Fix::Lost),
        Some((opened_on, now_on)) if now_on != Some(opened_on) => Some(Fix::Moved),
        None if waiting && back() => Some(Fix::Back),
        _ => None,
    }
}

pub(super) fn display_uuid(display: &Rc<dyn PlatformDisplay>) -> Option<String> {
    display.uuid().ok().map(|u| u.to_string())
}

/// Each display's UUID, and whether it is the operator's own screen.
pub(super) fn screen_list(displays: &[Rc<dyn PlatformDisplay>], cx: &App) -> Vec<(Option<String>, bool)> {
    let primary = crate::platform::primary_display(cx).map(|d| d.id());
    displays.iter().map(|d| (display_uuid(d), Some(d.id()) == primary)).collect()
}

/// Options for a window shown on `display`: borderless over the whole screen (`platform::overlay`; run
/// `platform::cover_screen` once it opens), or on the operator's own screen a normal 960×540
/// window titled `title`, so the controls stay visible. Where the app can't place windows, a window
/// to drag there by hand. Also returns which of these it is.
pub(super) fn projection_window(
    display: &Rc<dyn PlatformDisplay>,
    title: &str,
    cx: &App,
) -> (WindowOptions, Placement) {
    if !crate::platform::places_windows(cx) {
        return (by_hand_window(title, cx), Placement::ByHand);
    }
    if Some(display.id()) == crate::platform::primary_display(cx).map(|d| d.id()) {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                Some(display.id()),
                size(px(960.), px(540.)),
                cx,
            ))),
            titlebar: Some(TitlebarOptions { title: Some(title.to_string().into()), ..Default::default() }),
            display_id: Some(display.id()),
            focus: false,
            ..unthrottled()
        };
        return (options, Placement::OwnScreen);
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(display.bounds())),
        titlebar: None,
        kind: WindowKind::PopUp,
        display_id: Some(display.id()),
        focus: false,
        is_movable: false,
        is_resizable: false,
        ..unthrottled()
    };
    (crate::platform::overlay(options, true, cx), Placement::Covers)
}

/// Options for a projection window the operator places by hand: an ordinary resizable 960×540 window
/// titled `title`, with the app id so the desktop shows it as the app's. Wrap its view in `ByHand`.
fn by_hand_window(title: &str, cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(960.), px(540.)), cx))),
        titlebar: Some(TitlebarOptions { title: Some(title.to_string().into()), ..Default::default() }),
        app_id: Some(crate::APP_ID.into()),
        window_min_size: Some(size(px(320.), px(180.))),
        focus: false,
        ..unthrottled()
    }
}

/// The desktop gives a new window the focus, and a window placed by hand is a new ordinary window: once it
/// has mapped, ask for the focus back for the operator's window, whose keys run the service. Granted where
/// the compositor allows (Mutter wants a recent key press or click in the app, as when ⌘⇧O opened it).
/// Not while a test driver keeps the app behind its user's windows (`qa::behind`).
pub(super) async fn give_back_focus(this: &WeakEntity<Operator>, cx: &mut AsyncWindowContext) {
    if crate::qa::behind() {
        return;
    }
    cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
    _ = this.update_in(cx, |_, window, _| window.activate_window());
}

/// GPUI holds a window that isn't key, and any window in Low Power Mode, to ~30 FPS. An output never
/// is key (the operator keeps focus), so fades, tickers and videos would play at 30: draw at the
/// display's rate instead. Idle outputs still draw nothing; the thermal limit stays.
fn unthrottled() -> WindowOptions {
    WindowOptions { inactive_frame_interval: None, low_power_frame_interval: None, ..Default::default() }
}

/// Held by each output window open on a display, for as long as it is open: the displays stay awake while any is
/// (one `platform::DisplayAwake` for them all).
fn display_awake() -> Rc<crate::platform::DisplayAwake> {
    thread_local! {
        static AWAKE: RefCell<Weak<crate::platform::DisplayAwake>> = const { RefCell::new(Weak::new()) };
    }
    AWAKE.with_borrow_mut(|held| {
        held.upgrade().unwrap_or_else(|| {
            let awake = Rc::new(crate::platform::DisplayAwake::new());
            *held = Rc::downgrade(&awake);
            awake
        })
    })
}

/// Whether an output showing `live` may still be moving `since` it last changed: during the longest fade a change
/// starts (the theme's transition, or the 400 ms of Black and messages) and a little after, so its last frame is drawn
/// too; and while a ticker scrolls. A covered capture window is drawn while this holds (`platform::keep_drawing`).
fn moving(live: &Live, since: Duration, reduce_motion: bool) -> bool {
    let fade = crate::output::transition(&live.theme).max(Duration::from_millis(400)) + Duration::from_millis(250);
    let ticker = live.layers.message.as_ref().is_some_and(|m| m.style.ticker) && !live.black && !reduce_motion;
    since < fade || ticker
}

/// Options for an output in an ordinary titled window, for screen capture: 960×540 on the operator's
/// screen, resizable. Run `platform::keep_aspect` once it opens.
fn capture_window(title: &str, cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(960.), px(540.)), cx))),
        titlebar: Some(TitlebarOptions { title: Some(title.to_string().into()), ..Default::default() }),
        window_min_size: Some(size(px(320.), px(180.))),
        focus: false,
        ..unthrottled()
    }
}

/// The identify-displays badge's size, logical px of its display.
pub(super) fn badge_size() -> Size<Pixels> {
    size(px(440.), px(240.))
}

/// Options for a small badge centred on `display` that never takes focus: a non-activating
/// panel. Run `platform::borderless(window, badge_size())` once it opens.
pub(super) fn badge_window(display: &Rc<dyn PlatformDisplay>, cx: &App) -> WindowOptions {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(Some(display.id()), badge_size(), cx))),
        titlebar: None,
        kind: WindowKind::PopUp,
        display_id: Some(display.id()),
        focus: false,
        is_movable: false,
        is_resizable: false,
        ..Default::default()
    };
    crate::platform::overlay(options, false, cx)
}

impl Operator {
    /// Runs `f` on the operator from outside its window: display events, waking from sleep,
    /// a projection window moving.
    pub(super) fn from_outside(
        window: &Window,
        cx: &Context<Self>,
        f: fn(&mut Self, &mut Window, &mut Context<Self>),
    ) -> impl Fn(&mut App) + Clone + 'static {
        let (handle, this) = (window.window_handle(), cx.entity().downgrade());
        move |cx| {
            _ = handle.update(cx, |_, window, cx| this.update(cx, |this, cx| f(this, window, cx)));
        }
    }

    /// Runs `sync_output` from outside the operator window.
    pub(super) fn output_sync(window: &Window, cx: &Context<Self>) -> impl Fn(&mut App) + Clone + 'static {
        Self::from_outside(window, cx, Self::sync_output)
    }

    /// Keeps the output on its display as displays come and go, change size, or the Mac wakes.
    pub(super) fn watch_displays(window: &Window, cx: &mut Context<Self>) {
        let sync = Self::output_sync(window, cx);
        cx.observe_displays({
            let sync = sync.clone();
            move |_, cx| sync(cx)
        })
        .detach();
        cx.on_system_wake(move |cx| sync(cx)).detach();
    }

    /// Per output: closes it when its display goes away and reopens it when the display returns;
    /// the first output (the audience's) turns Black on both, and never off again by itself.
    /// Otherwise fits each to its display again. Then the stage display follows, so it never lands
    /// on the first output's display.
    fn sync_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let displays = screen_list(&cx.displays(), cx);
        let assigned = self.output_displays(cx);
        let list = self.prefs.read(cx).outputs.clone();
        for (i, output) in list.iter().enumerate().take(self.outputs.len()) {
            let Some(chosen) = output.display() else { continue };
            let by_hand = self.outputs[i].by_hand;
            if by_hand {
                self.follow_fill(i, &displays, cx);
            }
            let w = &self.outputs[i];
            // Fails, and so is None, once the window is closed.
            let cover = w.handle.zip(w.cover.clone()).and_then(|(handle, opened_on)| {
                let now_on = handle.update(cx, |_, window, cx| window.display(cx)).ok()?;
                // The operator moves a window placed by hand; only its display going away counts.
                let now_on = if by_hand { Some(opened_on.clone()) } else { now_on.and_then(|d| display_uuid(&d)) };
                Some((handle, opened_on, now_on))
            });
            let state = cover.as_ref().map(|(_, opened_on, now_on)| (opened_on.as_str(), now_on.as_deref()));
            let audience = i == 0;
            match output_fix(state, w.waiting, chosen, assigned[i], &displays) {
                Some(Fix::Lost) => {
                    self.close_output(i, cx);
                    self.outputs[i].waiting = true;
                    log::error!("output display disconnected: {}", output.name);
                    let notice = if audience {
                        self.go_black(cx);
                        t!("Projector disconnected. Output will come back black when it reconnects.")
                    } else {
                        t!("Display of “%{name}” disconnected. It comes back when the display reconnects.", name = output.name)
                    };
                    window.push_notification(Notification::warning(notice).id::<ProjectorNotice>().autohide(false), cx);
                }
                Some(Fix::Back) => {
                    let by_hand_here = !crate::platform::places_windows(cx);
                    let notice = match (audience, by_hand_here) {
                        (true, _) => {
                            // Black even if Restore was pressed meanwhile: the operator decides when it shows.
                            self.go_black(cx);
                            if by_hand_here {
                                t!("Projector reconnected. Drag the output window onto it and click Fill screen, \
                                    then press . (or Restore) to show the slide.")
                            } else {
                                t!("Projector reconnected. Press . (or Restore) to show the slide.")
                            }
                        }
                        (false, true) => t!(
                            "Display of “%{name}” reconnected. Drag its window onto it and click Fill screen.",
                            name = output.name
                        ),
                        (false, false) => t!("Display of “%{name}” reconnected.", name = output.name),
                    };
                    self.open_output(i, window, cx);
                    window.push_notification(Notification::info(notice).id::<ProjectorNotice>(), cx);
                }
                Some(Fix::Moved) => {
                    self.close_output(i, cx);
                    self.open_output(i, window, cx);
                }
                // Its display may have changed size: cover it again.
                None => {
                    if let Some((handle, ..)) = cover {
                        _ = handle.update(cx, |_, window, _| crate::platform::cover_screen(window));
                    }
                }
            }
        }
        self.sync_stage(window, cx);
        cx.notify();
    }

    /// A window placed by hand that fills a display now covers that one, so the output goes black and
    /// waits if it is unplugged (the desktop would move it, filling, onto the operator's screen). Kept
    /// while the display it covers is gone, for `output_fix` to see.
    fn follow_fill(&mut self, i: usize, displays: &[(Option<String>, bool)], cx: &mut App) {
        let w = &self.outputs[i];
        let Some(handle) = w.handle else { return };
        let present = |uuid: &str| displays.iter().any(|(u, _)| u.as_deref() == Some(uuid));
        if w.cover.as_deref().is_some_and(|c| !present(c)) {
            return;
        }
        let fills = handle.update(cx, |_, window, cx| window.is_fullscreen().then(|| window.display(cx)).flatten());
        if let Some(on) = fills.ok().flatten().as_ref().and_then(display_uuid) {
            self.outputs[i].cover = Some(on);
        }
    }

    fn close_output(&mut self, i: usize, cx: &mut App) {
        let Some(w) = self.outputs.get_mut(i) else { return };
        (w.live, w.cover, w.by_hand) = (None, None, false);
        if let Some(handle) = w.handle.take() {
            _ = handle.update(cx, |_, window, _| window.remove_window());
        }
    }

    fn go_black(&self, cx: &mut App) {
        self.live.update(cx, |live, cx| {
            live.black = true;
            cx.notify();
        });
    }

    /// Index into `cx.displays()` each output opens on (`assign`).
    fn output_displays(&self, cx: &App) -> Vec<Option<usize>> {
        let wanted: Vec<_> = self.prefs.read(cx).outputs.iter().map(|o| o.display()).collect();
        assign(&wanted, &screen_list(&cx.displays(), cx))
    }

    /// The names of the outputs that are on but whose display isn't connected, for *Check service…*. None where the
    /// app can't place windows: X11 offers it one display however many there are.
    pub(super) fn outputs_without_display(&self, cx: &App) -> Vec<String> {
        if !crate::platform::places_windows(cx) {
            return vec![];
        }
        let outputs = &self.prefs.read(cx).outputs;
        let wanted: Vec<_> = outputs.iter().map(|o| o.display()).collect();
        let missing = without_display(&wanted, &self.output_displays(cx), &screen_list(&cx.displays(), cx));
        missing.into_iter().map(|i| outputs[i].name.clone()).collect()
    }

    /// The display the first output shows on, or opens on next; None for a window, or when it is off.
    pub(super) fn output_target(&self, cx: &App) -> Option<Rc<dyn PlatformDisplay>> {
        let ix = (*self.output_displays(cx).first()?)?;
        cx.displays().get(ix).cloned()
    }

    /// UUID of the display the first output covers, or opens on next: the stage display keeps off it.
    /// shortcut: only the first output's display is kept free of the stage, not every output's;
    /// upgrade if churches put the stage display and another output on the same screen by mistake.
    pub(super) fn main_output_on(&self, cx: &mut App) -> Option<String> {
        match self.outputs.first().and_then(|w| w.cover.clone()) {
            Some(cover) if self.window_open(0, cx) => Some(cover),
            _ => {
                let chosen = self.prefs.read(cx).outputs.first()?.display()?.map(String::from);
                chosen.or_else(|| self.output_target(cx).as_ref().and_then(display_uuid))
            }
        }
    }

    fn window_open(&self, i: usize, cx: &mut App) -> bool {
        self.outputs.get(i).and_then(|w| w.handle).is_some_and(|h| h.update(cx, |_, _, _| ()).is_ok())
    }

    /// Whether any output window is open.
    pub(super) fn output_open(&self, cx: &mut App) -> bool {
        (0..self.outputs.len()).any(|i| self.window_open(i, cx))
    }

    /// Whether an output is open or waits for its display to come back: a service may be running.
    pub fn output_in_use(&self, cx: &mut App) -> bool {
        self.output_open(cx) || self.output_waiting()
    }

    /// The output windows that are open, in the outputs' order.
    pub(super) fn open_outputs(&self, cx: &mut App) -> Vec<AnyWindowHandle> {
        (0..self.outputs.len()).filter(|&i| self.window_open(i, cx)).filter_map(|i| self.outputs[i].handle).collect()
    }

    /// Whether any output waits for its display to come back.
    pub(super) fn output_waiting(&self) -> bool {
        self.outputs.iter().any(|w| w.waiting)
    }

    /// Closes every output's window, one still opening too, and none waits for its display any more.
    pub(super) fn hide_outputs(&mut self, cx: &mut App) {
        for i in 0..self.outputs.len() {
            self.close_output(i, cx);
            self.outputs[i].waiting = false;
        }
    }

    /// ⌘⇧O and the toolbar: hides every output while any is open or waiting for its display, else
    /// shows every enabled one. In practice it ends practice first, so they open empty, also while locked: that lock
    /// was practice.
    pub(super) fn toggle_output(&mut self, _: &ToggleOutput, window: &mut Window, cx: &mut Context<Self>) {
        self.end_practice(window, cx);
        if self.locked_out(window, cx) {
            return;
        }
        let hide = self.output_open(cx) || self.output_waiting();
        self.forget_shown(hide);
        if hide {
            self.hide_outputs(cx);
        } else {
            let enabled: Vec<bool> = self.prefs.read(cx).outputs.iter().map(|o| o.enabled).collect();
            if !enabled.contains(&true) {
                let notice = Notification::warning(t!("Every output is off. Turn one on in Settings → Outputs."));
                window.push_notification(notice, cx);
            }
            for (i, _) in enabled.iter().enumerate().filter(|(_, on)| **on) {
                self.open_output(i, window, cx);
            }
            // Said each time: every showing opens the windows afresh, wherever the desktop puts them.
            let list = self.prefs.read(cx).outputs.clone();
            let on_display = list.iter().any(|o| o.enabled && o.target != Target::Window);
            if on_display && !crate::platform::places_windows(cx) {
                let notice = t!(
                    "On this desktop the app can't put the output on the projector itself. Drag the output window \
                     onto the projector by the bar at its top, then click Fill screen."
                );
                window.push_notification(Notification::info(notice).id::<ProjectorNotice>().autohide(false), cx);
            }
        }
        cx.notify();
    }

    /// Opens output `i` over its display, or in a capture window. With no display for it, it waits. Never in practice:
    /// every way to open one comes here.
    fn open_output(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.practice.is_some() {
            return;
        }
        let prefs = self.prefs.read(cx);
        let Some(output) = prefs.outputs.get(i).cloned() else { return };
        let looks = prefs.all_looks();
        let shown = outputs::find(&looks, &output.look).apply(self.live.read(cx), &prefs.themes);
        let sound = outputs::sound_output(&prefs.outputs) == Some(i);
        let clear = clear(&output, &looks);
        let (mut options, placement, cover, to) = match &output.target {
            Target::Window => (capture_window(&output.name, cx), Placement::OwnScreen, None, None),
            Target::Display(chosen) => {
                let displays = cx.displays();
                let display = self.output_displays(cx)[i].and_then(|ix| displays.get(ix).cloned().map(|d| (ix, d)));
                match display {
                    Some((ix, display)) => {
                        // A fullscreen cover on the operator's own screen would hide the controls.
                        let (options, placement) = projection_window(&display, &output.name, cx);
                        let own = Some(display.id()) == crate::platform::primary_display(cx).map(|d| d.id());
                        let cover = (placement == Placement::Covers || placement == Placement::ByHand && !own)
                            .then(|| display_uuid(&display))
                            .flatten();
                        let primary = crate::platform::primary_display(cx).map(|d| d.id());
                        let to = (!own).then(|| super::display_name(ix, &display, primary).into());
                        (options, placement, cover, to)
                    }
                    // Placed by hand, an output with no display of its own still opens (X11 offers only one):
                    // the operator puts it where it goes.
                    None if chosen.is_none() && !crate::platform::places_windows(cx) => {
                        (by_hand_window(&output.name, cx), Placement::ByHand, None, None)
                    }
                    None => {
                        self.outputs[i].waiting = true;
                        return;
                    }
                }
            }
        };
        let (covers, by_hand) = (placement == Placement::Covers, placement == Placement::ByHand);
        if clear {
            options.window_background = WindowBackgroundAppearance::Transparent;
        }
        let live = cx.new(|_| shown);
        let id = live.entity_id();
        (self.outputs[i].live, self.outputs[i].waiting) = (Some(live.clone()), false);
        let capture = output.target == Target::Window;
        let sync = Self::output_sync(window, cx);
        let operator = window.window_handle();
        let task = cx.open_window(options, move |window, cx| {
            if covers {
                crate::platform::cover_screen(window);
                // macOS moves windows off a screen that goes away, maybe over the operator's controls.
                window.observe_window_display({
                    let sync = sync.clone();
                    move |_, cx| cx.defer(sync.clone())
                })
                .detach();
            } else if capture {
                crate::platform::keep_aspect(window);
                crate::platform::keep_drawing(window, cx, &live, |live, since, cx| moving(live, since, cx.reduce_motion()));
            }
            let view = cx.new(|cx| {
                let view = OutputView::new(live, sound, clear, cx);
                if by_hand { view.placed_by_hand(ByHand::new(to, operator, sync, window, cx)) } else { view }
            });
            if !capture {
                let awake = display_awake();
                cx.observe_release(&view, move |_, _| drop(awake)).detach();
            }
            view
        });
        cx.spawn_in(window, async move |this, cx| {
            let handle = task.await;
            this.update_in(cx, |this, window, cx| {
                let Some(handle) = this.report(handle, window, cx) else { return };
                match this.outputs.get_mut(i).filter(|w| w.live.as_ref().map(|l| l.entity_id()) == Some(id)) {
                    Some(w) => {
                        (w.handle, w.cover, w.by_hand) = (Some(handle.into()), cover, by_hand);
                        // A window closed by hand tells nobody: the toolbar's output state follows when it goes.
                        if let Ok(view) = handle.update(cx, |_, _, cx| cx.entity()) {
                            cx.observe_release(&view, |_, _, cx| cx.notify()).detach();
                        }
                        // The stage display gives way if it was on this display.
                        this.sync_stage(window, cx);
                    }
                    // Hidden or changed while it opened.
                    None => _ = handle.update(cx, |_, window, _| window.remove_window()),
                }
                cx.notify();
            })?;
            if by_hand {
                give_back_focus(&this, cx).await;
            }
            anyhow::Ok(())
        })
        .detach();
    }

    /// The toolbar's display menu: where the first output shows. Saved; an open or waiting output
    /// moves there (`outputs_changed`).
    pub(super) fn choose_display(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked_out(window, cx) {
            return;
        }
        let mut list = self.prefs.read(cx).outputs.clone();
        let Some(first) = list.first_mut() else { return };
        first.target = target;
        let saved = self.db.set_setting("outputs", &outputs::to_setting(&list));
        if self.report(saved, window, cx).is_some() {
            self.prefs.update(cx, |p, cx| {
                p.outputs = list;
                cx.notify();
            });
        }
    }

    /// The outputs or looks may have changed (any `Prefs` change, and once at launch): reopens each
    /// output whose `Layout` changed, if outputs are showing; the rest only redraw.
    pub(super) fn outputs_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let layout = layout(self.prefs.read(cx));
        if layout != self.output_layout {
            let shown = self.output_open(cx) || self.output_waiting();
            for i in 0..layout.len().max(self.outputs.len()) {
                if layout.get(i) == self.output_layout.get(i) {
                    continue;
                }
                self.close_output(i, cx);
                match self.outputs.get_mut(i) {
                    Some(w) => w.waiting = false,
                    None => self.outputs.push(OutputWindow::default()),
                }
                if shown && layout.get(i).is_some_and(|l| l.enabled) {
                    self.open_output(i, window, cx);
                }
            }
            self.outputs.truncate(layout.len());
            self.output_layout = layout;
            self.sync_stage(window, cx);
        }
        self.feed_outputs(cx);
    }

    /// Gives each output window the shared `Live` through its look.
    pub(super) fn feed_outputs(&mut self, cx: &mut Context<Self>) {
        let shown: Vec<Live> = {
            let (live, prefs) = (self.live.read(cx), self.prefs.read(cx));
            let looks = prefs.all_looks();
            prefs.outputs.iter().map(|o| outputs::find(&looks, &o.look).apply(live, &prefs.themes)).collect()
        };
        for (w, shown) in self.outputs.iter().zip(shown) {
            if let Some(live) = &w.live {
                live.update(cx, |live, cx| {
                    if *live != shown {
                        *live = shown;
                        cx.notify();
                    }
                });
            }
        }
    }

    /// What each open output window draws, for the QA channel's state.
    pub(super) fn qa_outputs<'a>(&'a self, cx: &'a App) -> impl Iterator<Item = &'a Live> {
        self.outputs.iter().filter(|w| w.handle.is_some()).filter_map(|w| Some(w.live.as_ref()?.read(cx)))
    }

    /// `next`, what Go shows next (None: nothing), through each output's look as `feed_outputs` feeds it: laid out
    /// ahead (`output::cue`).
    pub(super) fn cue_outputs(&self, next: Option<&Live>, cx: &mut App) {
        let prefs = self.prefs.read(cx);
        let looks = prefs.all_looks();
        let cues = next.map_or_else(Vec::new, |next| {
            let looked = prefs.outputs.iter().map(|o| outputs::find(&looks, &o.look).apply(next, &prefs.themes));
            let outputs = self.outputs.iter().zip(looked);
            outputs.filter_map(|(w, next)| Some(Cue::new(w.live.as_ref()?, next, cx))).collect()
        });
        crate::output::cue(cues, cx);
    }

    /// How long `live`, just shown, takes to come in: in the preview's theme or an output's, whichever is slowest.
    pub(super) fn longest_transition(&self, live: &Live, cx: &App) -> Duration {
        let outputs = self.outputs.iter().filter_map(|w| Some(transition(&w.live.as_ref()?.read(cx).theme)));
        outputs.fold(transition(&live.theme), Duration::max)
    }

    /// The names of the enabled outputs each display shows, or opens them on next, by index into
    /// `cx.displays()`; for Identify displays.
    pub(super) fn outputs_by_display(&self, cx: &mut App) -> Vec<Vec<String>> {
        let (displays, assigned) = (cx.displays(), self.output_displays(cx));
        let list = self.prefs.read(cx).outputs.clone();
        let mut names = vec![vec![]; displays.len()];
        for (i, output) in list.iter().enumerate().filter(|(_, o)| o.enabled) {
            let handle = self.outputs.get(i).and_then(|w| w.handle);
            let now_on = handle.and_then(|h| h.update(cx, |_, window, cx| window.display(cx)).ok().flatten());
            let now_on = now_on.and_then(|d| displays.iter().position(|x| x.id() == d.id()));
            if let Some(ix) = now_on.or(assigned[i]) {
                names[ix].push(output.name.clone());
            }
        }
        names
    }
}

#[cfg(test)]
mod tests {
    use super::{Fix, assign, moving};
    use crate::layers::{Message, MessageStyle};
    use crate::output::Live;
    use crate::theme::Theme;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    #[test]
    fn outputs_on_displays_share_one_hold_on_the_display_and_let_go_with_the_last() {
        let (first, second) = (super::display_awake(), super::display_awake());
        assert!(std::rc::Rc::ptr_eq(&first, &second));
        let held = std::rc::Rc::downgrade(&first);
        drop((first, second));
        assert!(held.upgrade().is_none(), "the last output closed and the display is still held awake");
    }

    #[test]
    fn a_covered_capture_window_is_drawn_through_a_fade_and_while_a_ticker_scrolls() {
        let ms = Duration::from_millis;
        let fade = |transition_ms| Live { theme: Arc::new(Theme { transition_ms, ..Theme::default() }), ..Live::default() };
        // The theme's fade and a little after, so its last frame is drawn; Black's and messages' 400 ms at least.
        assert!(moving(&fade(400), ms(600), false) && !moving(&fade(400), ms(700), false));
        assert!(moving(&fade(2000), ms(2200), false) && !moving(&fade(2000), ms(2300), false));
        assert!(moving(&fade(0), ms(600), false) && !moving(&fade(0), ms(700), false));
        // A ticker scrolls on; not under Black or Reduce Motion, where it stands still.
        let style = MessageStyle { ticker: true, ..MessageStyle::default() };
        let message = Some(Arc::new(Message { text: "Welcome".into(), style, since: Instant::now() }));
        let mut ticker = fade(400);
        ticker.layers.message = message;
        assert!(moving(&ticker, ms(60_000), false));
        assert!(!moving(&ticker, ms(60_000), true));
        ticker.black = true;
        assert!(!moving(&ticker, ms(60_000), false));
    }

    fn displays(list: &[(&str, bool)]) -> Vec<(Option<String>, bool)> {
        list.iter().map(|(u, primary)| (Some(u.to_string()), *primary)).collect()
    }

    #[test]
    fn an_output_left_on_the_operators_screen_has_no_display() {
        let laptop = displays(&[("laptop", true)]);
        let both = displays(&[("laptop", true), ("projector", false)]);
        let missing = |wanted: &[Option<Option<&str>>], on: &[(Option<String>, bool)]| {
            super::without_display(wanted, &assign(wanted, on), on)
        };
        // Nothing chosen, or the chosen one gone: the first output opens over the laptop all the same.
        assert_eq!(missing(&[Some(None)], &laptop), [0]);
        assert_eq!(missing(&[Some(Some("projector"))], &laptop), [0]);
        assert_eq!(missing(&[Some(None)], &both), [0; 0]);
        // Another projector than the one chosen still shows the words.
        assert_eq!(missing(&[Some(Some("old projector"))], &both), [0; 0]);
        // Chosen on purpose, a window, or off: nothing is missing. A second output waits for its own.
        assert_eq!(missing(&[Some(Some("laptop")), None], &laptop), [0; 0]);
        assert_eq!(missing(&[Some(None), Some(Some("foyer"))], &both), [1]);
    }

    /// `output_fix` for a single output, the way the app had it before several outputs.
    fn output_fix(
        cover: Option<(&str, Option<&str>)>,
        waiting: bool,
        chosen: Option<&str>,
        displays: &[(Option<String>, bool)],
    ) -> Option<Fix> {
        super::output_fix(cover, waiting, chosen, assign(&[Some(chosen)], displays)[0], displays)
    }

    #[test]
    fn a_cover_whose_display_goes_is_lost() {
        let both = displays(&[("laptop", true), ("projector", false)]);
        let laptop = displays(&[("laptop", true)]);
        assert_eq!(output_fix(Some(("projector", Some("projector"))), false, None, &both), None);
        // macOS has already moved it onto the laptop: still lost, never kept there.
        assert_eq!(output_fix(Some(("projector", Some("laptop"))), false, None, &laptop), Some(Fix::Lost));
        assert_eq!(output_fix(Some(("projector", None)), false, Some("projector"), &laptop), Some(Fix::Lost));
    }

    #[test]
    fn a_cover_moved_off_its_display_goes_back() {
        let both = displays(&[("laptop", true), ("projector", false)]);
        assert_eq!(output_fix(Some(("projector", Some("laptop"))), false, None, &both), Some(Fix::Moved));
        assert_eq!(output_fix(Some(("projector", None)), false, None, &both), Some(Fix::Moved));
    }

    #[test]
    fn waiting_output_returns_on_the_chosen_display_only() {
        let laptop = displays(&[("laptop", true)]);
        let other = displays(&[("laptop", true), ("tv", false)]);
        let back = displays(&[("laptop", true), ("projector", false)]);
        assert_eq!(output_fix(None, true, Some("projector"), &laptop), None);
        assert_eq!(output_fix(None, true, Some("projector"), &other), None);
        assert_eq!(output_fix(None, true, Some("projector"), &back), Some(Fix::Back));
        // Nothing chosen: any display but the operator's own.
        assert_eq!(output_fix(None, true, None, &laptop), None);
        assert_eq!(output_fix(None, true, None, &other), Some(Fix::Back));
        // Not waiting: a display coming back opens nothing.
        assert_eq!(output_fix(None, false, None, &other), None);
    }

    #[test]
    fn the_single_output_opens_where_it_always_did() {
        let all = displays(&[("laptop", true), ("tv", false), ("projector", false)]);
        assert_eq!(assign(&[Some(Some("projector"))], &all), [Some(2)]);
        // Its display missing, or nothing chosen: the first other display, else the operator's.
        assert_eq!(assign(&[Some(Some("gone"))], &all), [Some(1)]);
        assert_eq!(assign(&[Some(None)], &all), [Some(1)]);
        assert_eq!(assign(&[Some(Some("gone"))], &displays(&[("laptop", true)])), [Some(0)]);
        assert_eq!(assign(&[Some(None)], &[]), [None]);
        // A window, or off: no display.
        assert_eq!(assign(&[None], &all), [None]);
    }

    #[test]
    fn displays_are_shared_out_and_a_missing_one_waits() {
        // Main on the projector, Overflow on the TV, Lobby on whatever is free, Stream in a window.
        let wanted = [Some(Some("projector")), Some(Some("tv")), Some(None), None];
        let all = displays(&[("laptop", true), ("projector", false), ("tv", false), ("lobby", false)]);
        assert_eq!(assign(&wanted, &all), [Some(1), Some(2), Some(3), None]);
        // The TV goes: Overflow waits for it rather than taking the lobby screen.
        let no_tv = displays(&[("laptop", true), ("projector", false), ("lobby", false)]);
        assert_eq!(assign(&wanted, &no_tv), [Some(1), None, Some(2), None]);
        // The projector goes: Lobby keeps its screen; Main falls back to the operator's, as it always did.
        let no_projector = displays(&[("laptop", true), ("tv", false), ("lobby", false)]);
        assert_eq!(assign(&wanted, &no_projector), [Some(0), Some(1), Some(2), None]);
        // Nothing chosen never takes a display another output chose, wherever it is in the list.
        let first_free = [Some(None), Some(Some("projector"))];
        assert_eq!(assign(&first_free, &displays(&[("laptop", true), ("projector", false), ("tv", false)])), [Some(2), Some(1)]);
        // A waiting Overflow comes back only on its own display.
        let fix = |list: &[(Option<String>, bool)]| super::output_fix(None, true, Some("tv"), assign(&wanted, list)[1], list);
        assert_eq!(fix(&no_tv), None);
        assert_eq!(fix(&all), Some(Fix::Back));
    }
}
