use super::palette;
use crate::settings::scaled;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Icon, IconName, Sizable, StyledExt, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;

/// A see-through sheet on the backdrop. Nothing see-through goes on it but rows, fields and buttons.
pub fn panel(cx: &App) -> Div {
    let p = palette(cx);
    div().rounded(px(24.)).bg(p.panel).border_1().border_color(p.line).overflow_hidden()
}

/// Controls in the title bar. Their clicks stop here, so a quick second press never reaches
/// the title bar's double-click (zoom); the gaps between groups still move and zoom the window. A press a control took
/// (a Button prevents the default) stops here too: on Windows the title bar is the system's caption, and a
/// press that reaches it starts the system's window move, which swallows the release and with it the click. So a
/// clickable element here that isn't a kit Button must prevent the default on its press.
pub fn bar_group(id: &'static str) -> Stateful<Div> {
    h_flex()
        .id(id)
        .flex_none()
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            if window.default_prevented() {
                cx.stop_propagation();
            }
        })
}

/// `bar_group` in a pill of its own, `height` high.
pub fn pill_group(id: &'static str, height: Pixels, cx: &App) -> Stateful<Div> {
    let p = palette(cx);
    bar_group(id).h(height).px(px(PILL_PAD - 1.)).rounded(height / 2.).bg(p.panel).border_1().border_color(p.line)
}

/// The app's own windows' title bar: see-through, its height the caller's. `window_buttons` go in it.
pub fn title_bar() -> TitleBar {
    TitleBar::new().window_controls(!crate::platform::DRAWS_WINDOW_BUTTONS).bg(transparent_black()).border_b_0()
}

/// In points, as Windows' own.
const WINDOW_BUTTON: Size<f32> = Size { width: 46., height: 32. };
pub const WINDOW_BUTTONS_W: f32 = 3. * WINDOW_BUTTON.width;

/// Minimise, maximise and close where Windows has them. The system takes their clicks and shows its snap layouts.
pub fn window_buttons(window: &Window, cx: &App) -> Option<impl IntoElement + use<>> {
    if !crate::platform::DRAWS_WINDOW_BUTTONS {
        return None;
    }
    let p = palette(cx);
    let (red, white) = (rgb(0xc42b1c), rgb(0xffffff));
    let icons = if window.is_window_active() { p.text } else { Rgba { a: 0.45, ..p.text } };
    let (size, name) = match window.is_maximized() {
        true => (IconName::WindowRestore, t!("Restore")),
        false => (IconName::WindowMaximize, t!("Maximize")),
    };
    let buttons = [
        (WindowControlArea::Min, "minimize", IconName::WindowMinimize, t!("Minimize"), p.raised, p.hover, p.text),
        (WindowControlArea::Max, "maximize", size, name, p.raised, p.hover, p.text),
        (WindowControlArea::Close, "close", IconName::WindowClose, t!("Close"), red, Rgba { a: 0.9, ..red }, white),
    ];
    let buttons = buttons.map(|(area, id, icon, name, hover, pressed, over)| {
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(SharedString::from(name))
            .w(px(WINDOW_BUTTON.width))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(icons)
            .hover(|style| style.bg(hover).text_color(over))
            .active(|style| style.bg(pressed).text_color(over))
            // Without it the title bar's drag area, which these lie in, is found first.
            .occlude()
            .window_control_area(area)
            .child(Icon::new(icon).small())
    });
    Some(div().absolute().top_0().right_0().h(px(WINDOW_BUTTON.height)).flex().children(buttons))
}

/// From a `pill_group`'s edge to its first control, its border included.
pub const PILL_PAD: f32 = 4.;

pub fn heading(text: impl Into<SharedString>) -> Div {
    div().text_size(scaled(15.)).font_semibold().child(text.into())
}

/// Over the middle part and its editors: the name of what is open, large, with `under` below it.
pub fn title(name: impl IntoElement, under: Option<SharedString>, small: bool, cx: &App) -> Div {
    let size = if small { 21. } else { 30. };
    v_flex()
        .flex_1()
        .min_w(px(60.))
        .child(div().text_size(scaled(size)).line_height(relative(1.25)).font_extrabold().truncate().child(name))
        .children(under.map(|under| div().text_sm().text_color(super::secondary(false, cx)).truncate().child(under)))
}

/// Of everything typed or picked in, a list's rows, menus and tooltips.
pub const RADIUS: f32 = 14.;
const PILL: f32 = 40.;
/// How wide `round` is.
pub const ROUND: f32 = PILL;
const FIELD: f32 = 42.;
const SMALL_PILL: f32 = 34.;

/// A button that stands on its own on the backdrop.
pub fn pill(button: Button, small: bool) -> Button {
    let height = scaled(if small { SMALL_PILL } else { PILL });
    button.h(height).px(scaled(if small { 11. } else { 15. })).rounded(px(30.)).font_semibold()
}

/// `pill` with only an icon.
pub fn round(button: Button, small: bool) -> Button {
    let side = scaled(if small { SMALL_PILL } else { PILL });
    button.w(side).h(side).p_0().rounded(px(30.))
}

/// One of the choices that narrow a list. The kit's `selected` would dim the one that is on.
pub fn chip(button: Button, on: bool) -> Button {
    button.map(|b| if on { b.primary() } else { b }).h(scaled(28.)).px_3().rounded(px(20.)).border_0().text_xs().font_semibold()
}

/// The edge of a text field made with `bordered(false)`: a line, and one outline of 2 pt while the field has the keys.
/// The kit's own focus is a line and a band around it, which a panel cuts off.
pub fn field_edge<T: Styled>(field: T, focused: bool, cx: &App) -> T {
    let p = palette(cx);
    if focused { field.border_2().border_color(p.ring) } else { field.border_1().border_color(p.line) }
}

pub fn field(state: &Entity<InputState>, window: &Window, cx: &App) -> Input {
    let focused = state.focus_handle(cx).is_focused(window);
    // The words stay where they are as the edge gets thicker.
    let input = Input::new(state).bordered(false).rounded(px(14.)).px(px(if focused { 13. } else { 14. }));
    field_edge(tall(input, FIELD), focused, cx)
}

pub fn text_area(state: &Entity<TextareaState>, window: &Window, cx: &App) -> Textarea {
    let focused = state.focus_handle(cx).is_focused(window);
    let inset = px(if focused { 5. } else { 6. });
    field_edge(Textarea::new(state).bordered(false).rounded(px(18.)).px(inset).py(inset), focused, cx)
}

/// A button that shows what is chosen and opens the choices, as one of a form's fields.
pub fn picker(button: Button, cx: &App) -> Button {
    let line = palette(cx).line;
    button.w_full().h(scaled(FIELD)).rounded(px(14.)).border_1().border_color(line).dropdown_caret(true)
}

/// `input` under its name.
pub fn labeled(label: impl Into<SharedString>, input: impl IntoElement) -> Div {
    let label = div().px(px(6.)).text_size(scaled(12.5)).font_bold().child(label.into());
    v_flex().gap(px(7.)).min_w_0().child(label).child(input)
}

/// `search` with the edge of `field`.
pub fn search_field(state: &Entity<InputState>, window: &Window, cx: &App) -> Input {
    let focused = state.focus_handle(cx).is_focused(window);
    let input = search(Input::new(state).bordered(false), cx).when(focused, |input| input.pl(px(13.)));
    field_edge(input, focused, cx)
}

/// `Input::h` is for fields of several lines only.
fn tall(input: Input, height: f32) -> Input {
    Styled::h(input, scaled(height))
}

/// A list's search field, as high as the `round` button beside it.
pub fn search(input: Input, cx: &App) -> Input {
    tall(input, PILL)
        .pl(px(14.))
        .rounded(px(30.))
        .prefix(Icon::new(IconName::Search).small().text_color(super::secondary(false, cx)))
        .cleanable(true)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tag {
    /// On the screen now: the one red one.
    Live,
    Strong,
    Quiet,
}

pub fn tag(text: impl Into<SharedString>, kind: Tag, cx: &App) -> Div {
    let p = palette(cx);
    // Quiet has no fill of its own: on a selected row, light on light, its words would be hard to read.
    let (bg, fg, line) = match kind {
        Tag::Live => (p.live_tag, white().into(), p.live_tag),
        Tag::Strong => (p.primary, p.primary_text, p.primary),
        Tag::Quiet => (transparent_black().into(), p.text, p.ring),
    };
    div()
        .flex_none()
        .px(px(6.))
        .py(px(1.))
        .rounded(px(7.))
        .border_1()
        .border_color(line)
        .text_size(scaled(10.5))
        .line_height(relative(1.3))
        .font_bold()
        .bg(bg)
        .text_color(fg)
        .child(text.into())
}

/// The name of a part of a list or a form.
pub fn section(text: impl Into<SharedString>, cx: &App) -> Div {
    div().text_xs().font_bold().text_color(super::secondary(false, cx)).child(text.into())
}

pub fn segmented<L: Into<SharedString> + Clone>(
    id: &'static str,
    labels: &[L],
    chosen: usize,
    on_click: impl Fn(&usize, &mut Window, &mut App) + 'static,
    cx: &App,
) -> TabBar {
    TabBar::new(id)
        .pill()
        .flex_none()
        .p(px(3.))
        .rounded(px(13.))
        .bg(palette(cx).raised)
        .selected_index(chosen)
        .children(labels.iter().map(|label| Tab::new().h(px(28.)).rounded(px(10.)).font_semibold().label(label.clone())))
        .on_click(on_click)
}
