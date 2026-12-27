//! The pieces the app's own windows are built from.
use super::palette;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{StyledExt, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;

/// A see-through sheet on the backdrop. Nothing see-through goes on it but rows, fields and buttons.
pub fn panel(cx: &App) -> Div {
    let p = palette(cx);
    div().rounded(px(24.)).bg(p.panel).border_1().border_color(p.line).overflow_hidden()
}

/// A run of controls in the title bar, `height` high. Their clicks stop here, so a quick second press never reaches
/// the title bar's double-click (zoom); the gaps between groups still move and zoom the window. A press a control took
/// (a Button prevents the default) stops here too: on Windows the title bar is the system's caption, and a
/// press that reaches it starts the system's window move, which swallows the release and with it the click. So a
/// clickable element here that isn't a kit Button must prevent the default on its press.
pub fn pill_group(id: &'static str, height: Pixels, cx: &App) -> Stateful<Div> {
    let p = palette(cx);
    h_flex()
        .id(id)
        .flex_none()
        .h(height)
        .px(px(PILL_PAD - 1.))
        .rounded(height / 2.)
        .bg(p.panel)
        .border_1()
        .border_color(p.line)
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            if window.default_prevented() {
                cx.stop_propagation();
            }
        })
}

/// From a `pill_group`'s edge to its first control, its border included.
pub const PILL_PAD: f32 = 4.;

/// The name of a panel or of a part of it.
pub fn heading(text: impl Into<SharedString>) -> Div {
    div().text_size(crate::settings::scaled(15.)).font_semibold().child(text.into())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tag {
    /// On the screen now: the one red one.
    Live,
    /// The one that matters next to it.
    Strong,
    Quiet,
}

pub fn tag(text: impl Into<SharedString>, kind: Tag, cx: &App) -> Div {
    let p = palette(cx);
    let (bg, fg) = match kind {
        Tag::Live => (p.live_tag, white().into()),
        Tag::Strong => (p.primary, p.primary_text),
        Tag::Quiet => (p.raised, p.text),
    };
    div()
        .flex_none()
        .px(px(7.))
        .py(px(2.))
        .rounded(px(7.))
        .text_size(crate::settings::scaled(10.5))
        .line_height(relative(1.3))
        .font_bold()
        .bg(bg)
        .text_color(fg)
        .child(text.into())
}

/// A `TabBar` of a few words in a row of controls, its own size kept.
pub fn small_segments(bar: TabBar, cx: &App) -> TabBar {
    bar.pill().p(px(2.)).rounded(px(10.)).bg(palette(cx).raised)
}

/// One choice of a few words, all in view.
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
