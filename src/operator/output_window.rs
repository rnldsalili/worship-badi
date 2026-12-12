//! Keeps the output on its display while screens come and go: a loose HDMI cable or a projector
//! power cycling mid-service. The stage display (stage.rs) opens its window the same way.
use super::Operator;
use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;
use std::rc::Rc;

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

/// `cover`: the UUID of the display the borderless output was opened on and of the one it is on
/// now, while it is open. `waiting`: the output should be open but its display is missing.
/// `chosen`: the display picked for output. `displays`: each connected display's UUID, and
/// whether it is the operator's own screen.
fn output_fix(
    cover: Option<(&str, Option<&str>)>,
    waiting: bool,
    chosen: Option<&str>,
    displays: &[(Option<String>, bool)],
) -> Option<Fix> {
    let present = |uuid: &str| displays.iter().any(|(u, _)| u.as_deref() == Some(uuid));
    // The chosen display, or with none chosen any display but the operator's own.
    let back = || displays.iter().any(|(u, primary)| chosen.map_or(!primary, |c| u.as_deref() == Some(c)));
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
    let primary = cx.primary_display().map(|d| d.id());
    displays.iter().map(|d| (display_uuid(d), Some(d.id()) == primary)).collect()
}

/// Options for a window shown on `display`: borderless over the whole screen (run `cover_screen`
/// once it opens), or on the operator's own screen a normal 960×540 window titled `title`, so
/// the controls stay visible. Also returns whether it covers the screen.
pub(super) fn projection_window(display: &Rc<dyn PlatformDisplay>, title: &str, cx: &App) -> (WindowOptions, bool) {
    if Some(display.id()) == cx.primary_display().map(|d| d.id()) {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                Some(display.id()),
                size(px(960.), px(540.)),
                cx,
            ))),
            titlebar: Some(TitlebarOptions { title: Some(title.to_string().into()), ..Default::default() }),
            display_id: Some(display.id()),
            focus: false,
            ..Default::default()
        };
        return (options, false);
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(display.bounds())),
        titlebar: None,
        kind: WindowKind::PopUp,
        display_id: Some(display.id()),
        focus: false,
        is_movable: false,
        is_resizable: false,
        ..Default::default()
    };
    (options, true)
}

/// Options for a small badge centred on `display` that never takes focus: a non-activating
/// panel. Run `borderless` once it opens.
pub(super) fn badge_window(display: &Rc<dyn PlatformDisplay>, cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(Some(display.id()), size(px(440.), px(240.)), cx))),
        titlebar: None,
        kind: WindowKind::PopUp,
        display_id: Some(display.id()),
        focus: false,
        is_movable: false,
        is_resizable: false,
        ..Default::default()
    }
}

/// Drops the hidden title bar GPUI gives a window opened without one (see `cover_screen`).
#[cfg(target_os = "macos")]
pub(super) fn borderless(window: &Window) {
    use objc2_app_kit::{NSView, NSWindowStyleMask};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return };
    // SAFETY: GPUI's AppKit handle is its live content NSView, and we are on the main thread.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    if let Some(ns_window) = view.window() {
        ns_window.setStyleMask(NSWindowStyleMask::Borderless);
    }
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

    /// Closes the output, black, when its display goes away and reopens it, still black, when
    /// the display returns. Otherwise fits it to its display again. Then the stage display
    /// follows, so it never lands on the output's display.
    fn sync_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let displays = screen_list(&cx.displays(), cx);
        // Fails, and so is None, once the output window is closed.
        let cover = self.output.zip(self.output_cover.clone()).and_then(|(handle, opened_on)| {
            let now_on = handle.update(cx, |_, window, cx| window.display(cx)).ok()?;
            Some((handle, opened_on, now_on.and_then(|d| display_uuid(&d))))
        });
        let state = cover.as_ref().map(|(_, opened_on, now_on)| (opened_on.as_str(), now_on.as_deref()));
        match output_fix(state, self.output_waiting, self.output_display.as_deref(), &displays) {
            Some(Fix::Lost) => {
                self.close_output(cx);
                self.output_waiting = true;
                self.go_black(cx);
                log::error!("output display disconnected");
                let notice = Notification::warning("Projector disconnected. Output will come back black when it reconnects.");
                window.push_notification(notice.id::<ProjectorNotice>().autohide(false), cx);
            }
            Some(Fix::Back) => {
                self.output_waiting = false;
                // Black even if Restore was pressed meanwhile: the operator decides when it shows.
                self.go_black(cx);
                self.open_output(window, cx);
                let notice = Notification::info("Projector reconnected. Press . (or Restore) to show the slide.");
                window.push_notification(notice.id::<ProjectorNotice>(), cx);
            }
            Some(Fix::Moved) => {
                self.close_output(cx);
                self.open_output(window, cx);
            }
            // Its display may have changed size: cover it again.
            None => {
                if let Some((handle, ..)) = cover {
                    _ = handle.update(cx, |_, window, _| crate::output::cover_screen(window));
                }
            }
        }
        self.sync_stage(window, cx);
        cx.notify();
    }

    fn close_output(&mut self, cx: &mut App) {
        if let Some(handle) = self.output.take() {
            _ = handle.update(cx, |_, window, _| window.remove_window());
        }
    }

    fn go_black(&self, cx: &mut App) {
        self.live.update(cx, |live, cx| {
            live.black = true;
            cx.notify();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Fix, output_fix};

    fn displays(list: &[(&str, bool)]) -> Vec<(Option<String>, bool)> {
        list.iter().map(|(u, primary)| (Some(u.to_string()), *primary)).collect()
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
}
