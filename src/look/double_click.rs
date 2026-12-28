//! The second press of a double click never reaches a dialog the first one opened.
use gpui_kit::base::{Root, RootPlugin};
use gpui_kit::component::WindowExt;
use gpui_kit::prelude::*;
use gpui_kit::*;

/// Call before the first window opens.
pub fn init(cx: &mut App) {
    Root::register_plugin(cx, |_, _| SecondPress { over_dialog: false });
}

/// The kit makes a dialog's whole backdrop the window's drag area. Its press there closes the dialog, or, as high as
/// a title bar, is left to the system, which on Windows takes it for a double click on the caption and zooms the window.
struct SecondPress {
    /// A dialog was open at the first press.
    over_dialog: bool,
}

impl SecondPress {
    /// Whether the press must go no further.
    fn stops(&mut self, click_count: usize, dialog: bool) -> bool {
        if click_count <= 1 {
            self.over_dialog = dialog;
        }
        dialog && !self.over_dialog
    }
}

impl RootPlugin for SecondPress {
    fn has_open_layers(&self, _: &App) -> bool {
        false
    }
}

impl Render for SecondPress {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        // On the window, not an element: a dialog covers every element's place.
        let listen = move |_, _, window: &mut Window, _: &mut App| {
            window.on_mouse_event(move |press: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || press.button != MouseButton::Left {
                    return;
                }
                let dialog = window.has_active_dialog(cx);
                if this.update(cx, |this, _| this.stops(press.click_count, dialog)) {
                    cx.stop_propagation();
                }
            });
        };
        canvas(|_, _, _| {}, listen).absolute().size_0()
    }
}

/// Whether `click` is the second of a double click, or a later one. Its press says so: on Windows the release over a
/// title bar always counts 1, and so does `ClickEvent::click_count`.
pub fn repeated(click: &ClickEvent) -> bool {
    match click {
        ClickEvent::Mouse(click) => click.down.click_count > 1,
        click => click.click_count() > 1,
    }
}

#[cfg(test)]
mod tests {
    use super::{SecondPress, repeated};
    use gpui_kit::{ClickEvent, MouseClickEvent, MouseDownEvent, MouseUpEvent};

    #[test]
    fn only_a_dialog_opened_by_the_first_press_is_kept_from_the_next_ones() {
        let mut presses = SecondPress { over_dialog: false };
        assert!(!presses.stops(1, false));
        assert!(presses.stops(2, true) && presses.stops(3, true));
        // A new click on the open dialog, and a double click on its backdrop.
        assert!(!presses.stops(1, true) && !presses.stops(2, true));
        assert!(!presses.stops(1, false) && !presses.stops(2, false), "no dialog, nothing to keep it from");
    }

    #[test]
    fn a_repeated_click_is_told_by_its_press() {
        let click = |down, up| {
            ClickEvent::Mouse(MouseClickEvent {
                down: MouseDownEvent { click_count: down, ..Default::default() },
                up: MouseUpEvent { click_count: up, ..Default::default() },
            })
        };
        assert!(!repeated(&click(1, 1)) && repeated(&click(2, 2)));
        assert!(repeated(&click(2, 1)), "a title bar's on Windows");
        assert!(!repeated(&ClickEvent::Keyboard(Default::default())));
    }
}
