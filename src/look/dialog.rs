//! Every dialog of the app: what they look like, where the focus starts, and what Enter, Esc and Space do in them.
//!
//! `open` shows a `Dialog`, `ask` a question whose act can be taken back, `ask_final` one whose act can't, and `ask_text`
//! a single field.
use super::double_click;
use super::parts::{self, Type, Typed};
use crate::settings::scaled_px;
use gpui_kit::base::actions::Confirm;
use gpui_kit::base::{Root, RootPlugin};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::input::{Enter, InputEvent, InputState};
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::{ActiveTheme, Disableable, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type Act = Rc<dyn Fn(&mut Window, &mut App)>;

/// A dialog as it is drawn. Built again for each frame.
pub struct Dialog {
    title: SharedString,
    width: Width,
    body: AnyElement,
    extras: Vec<Button>,
    leave: Leave,
    main: Option<Main>,
    enter: EnterIs,
}

/// At the Normal text size, growing with the text, or as it is.
enum Width {
    Scaled(f32),
    Exact(Pixels),
}

struct Leave {
    label: SharedString,
    act: Option<Act>,
    /// A press beside the dialog is Esc.
    by_backdrop: bool,
}

struct Main {
    label: SharedString,
    variant: ButtonVariant,
    act: Act,
    off: bool,
    tooltip: Option<SharedString>,
}

enum EnterIs {
    /// The main button's, or without one *Done*'s.
    Main,
    Leave,
    Own(Act),
}

impl Dialog {
    /// With *Cancel*; `main` adds the button that does it.
    pub fn new(title: impl Into<SharedString>, body: impl IntoElement) -> Self {
        Dialog {
            title: title.into(),
            width: Width::Scaled(440.),
            body: body.into_any_element(),
            extras: vec![],
            leave: Leave { label: t!("Cancel").into(), act: None, by_backdrop: true },
            main: None,
            enter: EnterIs::Main,
        }
    }

    /// One with nothing to confirm: *Done* closes it.
    pub fn done(title: impl Into<SharedString>, body: impl IntoElement) -> Self {
        Self::new(title, body).leave(t!("Done"))
    }

    pub fn width(self, width: f32) -> Self {
        Dialog { width: Width::Scaled(width), ..self }
    }

    pub fn exact_width(self, width: Pixels) -> Self {
        Dialog { width: Width::Exact(width), ..self }
    }

    /// At the left of the footer: another way, or one that deletes, hides or turns something off.
    pub fn extra(mut self, button: Button) -> Self {
        self.extras.push(button);
        self
    }

    /// The name of the button that leaves everything as it is.
    pub fn leave(mut self, label: impl Into<SharedString>) -> Self {
        self.leave.label = label.into();
        self
    }

    /// `act` on leaving by that button, Esc or a press beside the dialog.
    pub fn on_leave(mut self, act: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.leave.act = Some(Rc::new(act));
        self
    }

    pub fn stays_when_pressed_beside(mut self) -> Self {
        self.leave.by_backdrop = false;
        self
    }

    /// The button that does what the dialog is for, named for it. `act` closes the dialog, or doesn't.
    pub fn main(self, label: impl Into<SharedString>, act: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        let main = Main { label: label.into(), variant: ButtonVariant::Primary, act: Rc::new(act), off: false, tooltip: None };
        Dialog { main: Some(main), ..self }
    }

    pub fn main_off(mut self, off: bool) -> Self {
        self.main.iter_mut().for_each(|main| main.off = off);
        self
    }

    pub fn main_tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        let tooltip = tooltip.into();
        self.main.iter_mut().for_each(|main| main.tooltip = Some(tooltip.clone()));
        self
    }

    /// What Enter does before Tab is pressed, where that isn't the main button.
    pub fn on_enter(self, act: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Dialog { enter: EnterIs::Own(Rc::new(act)), ..self }
    }
}

/// Opens the dialog `build` makes. The focus starts on `field`, else on the button Enter presses: never on one in the
/// body or at the left of the footer, where Space, the next slide's key, could show or stop something.
pub fn open(
    field: Option<FocusHandle>,
    window: &mut Window,
    cx: &mut App,
    build: impl Fn(&mut Window, &mut App) -> Dialog + 'static,
) -> DialogId {
    open_built(field, window, cx, Box::new(build))
}

type Build = Box<dyn Fn(&mut Window, &mut App) -> Dialog>;

/// Not generic, like `open_question` and `open_text`: a copy for each of the app's 40 dialogs would add 3% to the binary.
fn open_built(field: Option<FocusHandle>, window: &mut Window, cx: &mut App, build: Build) -> DialogId {
    let first = cx.focus_handle();
    if field.is_none() {
        remember(&mut cx.global_mut::<FirstButtons>().0, Some(first.clone()));
    }
    let start = field.unwrap_or_else(|| first.clone());
    let id = Rc::new(Cell::new(None));
    let own = id.clone();
    let opened = window.open_dialog(cx, move |dialog, window, cx| {
        let built = build(window, cx);
        let close = {
            let own = own.clone();
            move |window: &mut Window, cx: &mut App| {
                if let Some(id) = own.get() {
                    window.close_dialog_by_id(id, cx);
                }
            }
        };
        let leave: Act = {
            let act = built.leave.act;
            Rc::new(move |window, cx| {
                close(window, cx);
                if let Some(act) = &act {
                    act(window, cx);
                }
            })
        };
        let main = built.main;
        let on_leave = matches!(built.enter, EnterIs::Leave) || main.is_none();
        let first_on_leave = on_leave || main.as_ref().is_some_and(|main| main.off);
        let enter: Option<Act> = match built.enter {
            EnterIs::Own(act) => Some(act),
            EnterIs::Main if main.is_some() => main.as_ref().filter(|main| !main.off).map(|main| main.act.clone()),
            _ => Some(leave.clone()),
        };
        let left = {
            let leave = leave.clone();
            let done = main.is_none();
            parts::pill(Button::new("dialog-leave"), true)
                .label(built.leave.label)
                .when(done, |button| button.primary())
                .when(first_on_leave, |button| button.track_focus(&first))
                .on_click(move |_, window, cx| leave(window, cx))
        };
        let main = main.map(|main| {
            parts::pill(Button::new("dialog-main"), true)
                .label(main.label)
                .with_variant(main.variant)
                .disabled(main.off)
                .when_some(main.tooltip, |button, tooltip| button.tooltip(tooltip))
                .when(!first_on_leave, |button| button.track_focus(&first))
                .on_click(move |_, window, cx| (main.act)(window, cx))
        });
        let last = if crate::platform::main_button_first() { (main, Some(left)) } else { (Some(left), main) };
        let footer = crate::qa::watched(h_flex())
            .w_full()
            .flex_wrap()
            .gap_2()
            .children(built.extras.into_iter().map(|button| parts::pill(button, true)))
            .child(h_flex().ml_auto().gap_2().children(last.0).children(last.1));
        // Enter with a modifier is the field's own: it means the same here.
        let more = enter.clone();
        let body = div().w_full().child(built.body).on_action(move |enter: &Enter, window, cx| match &more {
            Some(act) if enter.secondary || enter.shift => act(window, cx),
            _ => cx.propagate(),
        });
        let width = match built.width {
            Width::Scaled(width) => scaled_px(width, cx),
            Width::Exact(width) => width,
        };
        // The kit's own × says "Close" in English only, and would be the first button Tab reaches.
        dialog
            .title(built.title)
            .w(width)
            .close_button(false)
            .overlay_closable(built.leave.by_backdrop)
            .child(body)
            .footer(footer)
            // Closed as the buttons do: the kit would give the keys to the window, not to a dialog under this one.
            .on_ok(move |_, window, cx| {
                if let Some(enter) = &enter {
                    enter(window, cx);
                }
                false
            })
            .on_cancel(move |_, window, cx| {
                leave(window, cx);
                false
            })
    });
    id.set(Some(opened));
    window.focus(&start, cx);
    opened
}

/// What `ask` and `ask_final` show.
pub struct Question {
    title: SharedString,
    text: SharedString,
    leave: SharedString,
    main: SharedString,
    variant: ButtonVariant,
    on_leave: Option<Act>,
    other: Option<(SharedString, Act)>,
}

impl Question {
    /// `main` names the act: "Delete", never "OK".
    pub fn new(title: impl Into<SharedString>, text: impl Into<SharedString>, main: impl Into<SharedString>) -> Self {
        let (title, text, main) = (title.into(), text.into(), main.into());
        let (leave, variant) = (t!("Cancel").into(), ButtonVariant::Danger);
        Question { title, text, leave, main, variant, on_leave: None, other: None }
    }

    /// Nothing is lost by it.
    pub fn harmless(self) -> Self {
        Question { variant: ButtonVariant::Primary, ..self }
    }

    pub fn leave(self, label: impl Into<SharedString>) -> Self {
        Question { leave: label.into(), ..self }
    }

    pub fn on_leave(self, act: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Question { on_leave: Some(Rc::new(act)), ..self }
    }

    /// A third answer, at the left of the footer.
    pub fn other(self, label: impl Into<SharedString>, act: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Question { other: Some((label.into(), Rc::new(act))), ..self }
    }
}

/// Asks before an act that can be undone or done again: Enter does it.
pub fn ask(question: Question, window: &mut Window, cx: &mut App, act: impl Fn(&mut Window, &mut App) + 'static) {
    open_question(question, false, window, cx, Rc::new(act));
}

/// Asks before an act that can't be taken back, or that changes at once what the audience sees: Enter is *Cancel*, and
/// the act needs Tab or a click.
pub fn ask_final(question: Question, window: &mut Window, cx: &mut App, act: impl Fn(&mut Window, &mut App) + 'static) {
    open_question(question, true, window, cx, Rc::new(act));
}

fn open_question(question: Question, last: bool, window: &mut Window, cx: &mut App, act: Act) {
    let over = double_click::Question::opens();
    let id: Rc<Cell<Option<DialogId>>> = Rc::default();
    let own = id.clone();
    let opened = open(None, window, cx, move |_, cx| {
        _ = &over;
        let quiet = super::secondary(false, cx);
        let body = v_flex()
            .gap_2()
            .typed(Type::Body)
            .text_color(quiet)
            .child(LiveRegion::new("question", question.text.clone()));
        // Gone before it acts, which may open another.
        let answer = |act: Act| {
            let own = own.clone();
            move |window: &mut Window, cx: &mut App| {
                if let Some(id) = own.take() {
                    window.close_dialog_by_id(id, cx);
                    act(window, cx);
                }
            }
        };
        let mut dialog = Dialog::new(question.title.clone(), body)
            .width(420.)
            .leave(question.leave.clone())
            .stays_when_pressed_beside()
            .main(question.main.clone(), answer(act.clone()));
        if let Some((label, act)) = question.other.clone() {
            let answer = answer(act);
            let button = Button::new("dialog-other").ghost().label(label).on_click(move |_, window, cx| answer(window, cx));
            dialog = dialog.extra(button);
        }
        dialog.main.iter_mut().for_each(|main| main.variant = question.variant);
        dialog.leave.act = question.on_leave.clone();
        if last {
            dialog.enter = EnterIs::Leave;
        }
        dialog
    });
    id.set(Some(opened));
}

/// What `ask_text` shows: `title` also names its field to a screen reader.
pub struct TextQuestion {
    pub title: SharedString,
    /// Shown while the field is empty; not `title` again.
    pub sample: SharedString,
    pub value: String,
    pub main: SharedString,
}

/// A dialog of one field, its text selected. `done` gets the text without the space round it; an `Err` keeps the dialog
/// open and says why under the field, or nothing if it is empty: `done` has told of it.
pub fn ask_text(
    question: TextQuestion,
    window: &mut Window,
    cx: &mut App,
    done: impl Fn(String, &mut Window, &mut App) -> Result<(), SharedString> + 'static,
) {
    open_text(question, window, cx, Rc::new(done));
}

type Done = Rc<dyn Fn(String, &mut Window, &mut App) -> Result<(), SharedString>>;

fn open_text(question: TextQuestion, window: &mut Window, cx: &mut App, done: Done) {
    let TextQuestion { title, sample, value, main } = question;
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(sample).default_value(value));
    let refused = cx.new(|_| SharedString::default());
    let why = refused.clone();
    window
        .subscribe(&input, cx, move |_, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) && !why.read(cx).is_empty() {
                why.update(cx, |why, _| *why = SharedString::default());
                window.refresh();
            }
        })
        .detach();
    let (id, field): (Rc<Cell<Option<DialogId>>>, _) = (Rc::default(), input.clone());
    let own = id.clone();
    let focus = input.focus_handle(cx);
    let opened = open(Some(focus), window, cx, move |_, cx| {
        let why = refused.read(cx).clone();
        let body = v_flex()
            .gap_2()
            .child(parts::field(&input, title.clone(), parts::NORMAL).w_full())
            .when(!why.is_empty(), |d| d.child(problem(why)));
        let (input, refused, own, done) = (input.clone(), refused.clone(), own.clone(), done.clone());
        Dialog::new(title.clone(), body).width(380.).main(main.clone(), move |window, cx| {
            let text = input.read(cx).value().trim().to_string();
            match (done(text, window, cx), own.get()) {
                (Ok(()), Some(id)) => window.close_dialog_by_id(id, cx),
                (Ok(()), None) => {}
                (Err(why), _) => {
                    refused.update(cx, |refused, _| *refused = why);
                    window.refresh();
                }
            }
        })
    });
    id.set(Some(opened));
    field.update(cx, |input, cx| input.select_all(window, cx));
}

/// Why a dialog can't go on, under the field that is wrong. Spoken as it appears.
pub fn problem(why: SharedString) -> impl IntoElement {
    Problem(why)
}

#[derive(IntoElement)]
struct Problem(SharedString);

impl RenderOnce for Problem {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div().typed(Type::Body).text_color(cx.theme().danger).child(LiveRegion::new("problem", self.0).assertive())
    }
}

/// In a dialog, Enter presses the button reached with Tab, as Space does. Until Tab is pressed Enter is the dialog's own
/// (`Dialog::enter`). The Enter that opened a question is no answer to it, however long it is held down, and Space, the
/// next slide's key elsewhere, presses nothing before Tab.
pub fn bind_keys(cx: &mut App) {
    cx.set_global(EnterDown(false));
    Root::register_plugin(cx, |window, cx| {
        // Pressed or let go in another app or in a file dialog, it isn't heard here.
        cx.observe_window_activation(window, |_, _, cx| cx.set_global(EnterDown(crate::platform::enter_down()))).detach();
        EnterLetGo
    });
    cx.set_global(FirstButtons(vec![]));
    let reached: Rc<RefCell<Vec<WeakFocusHandle>>> = Rc::default();
    cx.intercept_keystrokes(move |event, window, cx| {
        let stroke = &event.keystroke;
        if stroke.key == "tab" {
            let (reached, before) = (reached.clone(), window.focused(cx));
            // Once this key has moved the focus. Ctrl+Tab, say, doesn't.
            return window.defer(cx, move |window, cx| {
                let button = window.focused(cx).filter(|button| before.as_ref() != Some(button));
                remember(&mut reached.borrow_mut(), button);
            });
        }
        let focus = window.focused(cx).map(|focus| focus.downgrade());
        let among = |buttons: &[WeakFocusHandle]| focus.as_ref().is_some_and(|focus| buttons.contains(focus));
        let tabbed = among(&reached.borrow());
        if stroke.key == "space" && !tabbed && among(&cx.global::<FirstButtons>().0) {
            return cx.stop_propagation();
        }
        if stroke.key != "enter" {
            return;
        }
        let held = std::mem::replace(&mut cx.global_mut::<EnterDown>().0, true);
        // A field's own context is deeper than the dialog's content.
        let in_dialog = event.context_stack.last().is_some_and(|context| context.contains("DialogContent"));
        if stroke.modifiers.modified() || !in_dialog {
            return;
        }
        cx.stop_propagation();
        if held {
            return;
        }
        if tabbed {
            press_focused(window, cx);
        } else {
            window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
        }
    })
    .detach();
}

/// The button each dialog without a field opened on: one can open over another, or in another window.
struct FirstButtons(Vec<WeakFocusHandle>);

impl Global for FirstButtons {}

fn remember(buttons: &mut Vec<WeakFocusHandle>, button: Option<FocusHandle>) {
    buttons.retain(|button| button.upgrade().is_some());
    let button = button.map(|button| button.downgrade()).filter(|button| !buttons.contains(button));
    buttons.extend(button);
}

/// Whether Enter is down in the app. X11 marks no press as a held key's repeat, and GPUI's interceptors see no mark.
struct EnterDown(bool);

impl Global for EnterDown {}

/// Hears Enter let go anywhere in a window: a dialog is no child of the window's own view.
struct EnterLetGo;

impl RootPlugin for EnterLetGo {
    fn style(&self, root: &mut Stateful<Div>, _: &mut Window, _: &mut App) {
        root.interactivity().capture_key_up(|event, _, cx| {
            if event.keystroke.key == "enter" {
                cx.set_global(EnterDown(false));
            }
        });
    }

    fn has_open_layers(&self, _: &App) -> bool {
        false
    }
}

impl Render for EnterLetGo {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

pub fn press_focused(window: &mut Window, cx: &mut App) {
    window.defer(cx, |window, cx| {
        // Without its character the calendar takes it for a key of an input method.
        let keystroke = Keystroke { key: "space".into(), key_char: Some(" ".into()), ..Default::default() };
        let down = KeyDownEvent { keystroke: keystroke.clone(), is_held: false, prefer_character_input: false };
        window.dispatch_event(PlatformInput::KeyDown(down), cx);
        window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
    });
}
