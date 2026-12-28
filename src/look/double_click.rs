//! The second press of a double click never reaches a dialog the first one opened, nor what one it closed was over.
use gpui_kit::base::{Root, RootPlugin};
use gpui_kit::component::WindowExt;
use gpui_kit::prelude::*;
use gpui_kit::*;

/// Call before the first window opens.
pub fn init(cx: &mut App) {
    cx.set_global(Questions(0));
    Root::register_plugin(cx, |_, _| SecondPress { over: None });
}

/// How many questions have opened: one may open over a dialog, and the kit doesn't say how many are open.
struct Questions(usize);

impl Global for Questions {}

pub fn question_opens(cx: &mut App) {
    cx.global_mut::<Questions>().0 += 1;
}

/// The kit makes a dialog's whole backdrop the window's drag area. Its press there closes the dialog, or, as high as
/// a title bar, is left to the system, which on Windows takes it for a double click on the caption and zooms the window.
struct SecondPress {
    /// The questions opened by the first press, if a dialog was open.
    over: Option<usize>,
}

impl SecondPress {
    /// Whether the press must go no further.
    fn stops(&mut self, click_count: usize, dialog: bool, questions: usize) -> bool {
        let over = dialog.then_some(questions);
        if click_count <= 1 {
            self.over = over;
        }
        self.over != over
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
                let questions = cx.global::<Questions>().0;
                if this.update(cx, |this, _| this.stops(press.click_count, dialog, questions)) {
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
    fn a_dialog_the_first_press_opened_or_closed_stops_the_next_ones() {
        let mut presses = SecondPress { over: None };
        assert!(!presses.stops(1, false, 0));
        assert!(presses.stops(2, true, 0) && presses.stops(3, true, 0));
        // A new click on the open dialog, and a double click on its backdrop.
        assert!(!presses.stops(1, true, 0) && !presses.stops(2, true, 0));
        assert!(presses.stops(2, true, 1), "the click before opened a question over the dialog");
        assert!(!presses.stops(1, true, 1) && !presses.stops(2, true, 1));
        assert!(presses.stops(2, false, 1), "the click before closed the dialog");
        assert!(!presses.stops(1, false, 1) && !presses.stops(2, false, 1), "no dialog, nothing to keep it from");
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
