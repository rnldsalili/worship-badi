use super::palette;
use crate::settings::scaled;
use gpui_kit::base::actions::Confirm;
use gpui_kit::base::input::InputContextMenuCapabilities;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::date_picker::{DatePicker, DatePickerState};
use gpui_kit::component::input::{
    Input, InputState, NumberInput, Textarea, TextareaState, spelling_context_menu,
};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::time_field::{TimeField, TimeFieldState};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Selectable, Sizable, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;

/// What a text is, which says how large, how heavy and how far apart its lines are: the same in every window. The sizes are
/// the kit's own, for its menus, tooltips and buttons.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Type {
    Tag,
    /// Help, a row's second line, times and counts.
    Small,
    /// Over a field or a part of a list, and on a chip.
    Label,
    Body,
    /// Of a row, a setting or a card, and on a button.
    Name,
    /// Of a dialog, a panel or a group.
    Heading,
    /// Of a page.
    Title,
    /// Of what is open in the middle.
    Large,
}

impl Type {
    #[cfg(test)]
    pub const ALL: [Type; 8] =
        [Type::Tag, Type::Small, Type::Label, Type::Body, Type::Name, Type::Heading, Type::Title, Type::Large];

    /// In points at the Normal text size.
    pub const fn size(self) -> f32 {
        match self {
            Type::Tag | Type::Small | Type::Label => 12.,
            Type::Body | Type::Name => 14.,
            Type::Heading => 16.,
            Type::Title => 22.,
            Type::Large => 30.,
        }
    }

    pub const fn weight(self) -> FontWeight {
        match self {
            Type::Small | Type::Body => FontWeight::MEDIUM,
            Type::Label | Type::Name | Type::Heading => FontWeight::SEMIBOLD,
            Type::Tag => FontWeight::BOLD,
            Type::Title | Type::Large => FontWeight::EXTRA_BOLD,
        }
    }

    const fn leading(self) -> f32 {
        match self {
            Type::Tag => 1.2,
            Type::Small | Type::Label | Type::Body | Type::Name => 1.5,
            Type::Heading | Type::Title | Type::Large => 1.25,
        }
    }

    /// How high a line of it is, in points at the Normal text size.
    pub const fn line(self) -> f32 {
        self.size() * self.leading()
    }
}

pub trait Typed: Styled {
    fn typed(self, what: Type) -> Self {
        self.text_size(scaled(what.size())).font_weight(what.weight()).line_height(relative(what.leading()))
    }
}

impl<T: Styled> Typed for T {}

/// Of a tag, a key and a small picture in a row, which is `RADIUS` round itself.
pub const TIGHT: Pixels = px(7.);
/// Of a slide's picture, whatever its size.
pub const PICTURE: Pixels = px(RADIUS);
/// Of a card of rows.
pub const GROUP: Pixels = px(20.);
pub const PANEL: Pixels = px(24.);
/// Of a button: half circles at its ends, however high it is.
pub const FULL: Pixels = px(100.);

/// A see-through sheet on the backdrop. Nothing see-through goes on it but rows, fields and buttons.
pub fn panel(cx: &App) -> Div {
    let p = palette(cx);
    div().rounded(PANEL).bg(p.panel).border_1().border_color(p.line).overflow_hidden()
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
            // The system takes the mouse's clicks here, but not a screen reader's.
            .on_a11y_action(accesskit::Action::Click, move |_, window, _| {
                crate::platform::press_window_button(window, area);
            })
            .child(Icon::new(icon).small())
    });
    Some(div().absolute().top_0().right_0().h(px(WINDOW_BUTTON.height)).flex().children(buttons))
}

/// From a `pill_group`'s edge to its first control, its border included.
pub const PILL_PAD: f32 = 4.;

/// Text a screen reader finds as well: a plain string stays out of its tree. Two that say the same need an element with
/// an id of its own round each, or to be written in two places.
#[track_caller]
pub fn words(text: impl Into<SharedString>) -> Text {
    let (text, at) = (text.into(), std::panic::Location::caller());
    Text::new(ElementId::NamedInteger(text.clone(), u64::from(at.line()) << 32 | u64::from(at.column())), text)
}

#[track_caller]
pub fn heading(text: impl Into<SharedString>) -> Div {
    div().typed(Type::Heading).child(as_heading(text.into(), 2))
}

/// `level` 1 names a page, 2 a part of it.
#[track_caller]
pub fn as_heading(text: SharedString, level: usize) -> Stateful<Div> {
    let at = std::panic::Location::caller();
    let id = ElementId::NamedInteger(text.clone(), u64::from(at.line()) << 32 | u64::from(at.column()));
    div().id(id).min_w_0().truncate().role(Role::Heading).aria_level(level).aria_label(text.clone()).child(text)
}

/// Over the middle part and its editors: the name of what is open, large, with `under` below it.
pub fn title(name: impl IntoElement, under: Option<SharedString>, small: bool, cx: &App) -> Div {
    v_flex()
        .flex_1()
        .min_w(px(60.))
        .child(div().typed(if small { Type::Title } else { Type::Large }).truncate().child(name))
        // Never what makes the whole as wide as it is.
        .children(under.map(|under| {
            div().w_0().min_w_full().typed(Type::Body).text_color(super::secondary(false, cx)).line_clamp(2).child(words(under))
        }))
}

/// Of everything typed or picked in, a list's rows, menus and tooltips.
pub const RADIUS: f32 = 14.;
/// How high a button, a field or a picker is: in an editor, and everywhere else.
pub const LARGE: f32 = 42.;
pub const NORMAL: f32 = 34.;
/// The side of an `icon_button`.
pub const SMALL: f32 = 28.;

/// A button with words.
pub fn pill(button: Button, small: bool) -> Button {
    let height = scaled(if small { NORMAL } else { LARGE });
    button.h(height).px(scaled(if small { 13. } else { 15. })).rounded(FULL).typed(Type::Name)
}

/// `pill` with only an icon.
pub fn round(button: Button, small: bool) -> Button {
    let side = scaled(if small { NORMAL } else { LARGE });
    button.w(side).h(side).p_0().rounded(FULL)
}

/// An icon in a row, `name` being its tooltip and what a screen reader says.
pub fn icon_button(id: impl Into<ElementId>, icon: impl Into<Icon>, name: impl Into<SharedString>) -> Button {
    let name = name.into();
    quiet_icon(id, icon, name.clone()).tooltip(name)
}

/// `icon_button` without the tooltip.
pub fn quiet_icon(id: impl Into<ElementId>, icon: impl Into<Icon>, name: impl Into<SharedString>) -> Button {
    let side = scaled(SMALL);
    Button::new(id).small().ghost().w(side).h(side).p_0().rounded(FULL).icon(icon.into()).accessibility_label(name)
}

/// Round what has the keys.
pub fn focus_ring(width: Pixels, cx: &App) -> BoxShadow {
    BoxShadow { color: cx.theme().ring, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: width, inset: false }
}

/// Of a button that deletes, where a fill would be too loud.
pub fn quiet_danger(cx: &App) -> ButtonCustomVariant {
    let danger = cx.theme().danger;
    ButtonCustomVariant::new(cx).foreground(danger).hover(danger.opacity(0.1)).active(danger.opacity(0.2))
}

/// One of the choices that narrow a list. The kit's `selected` would dim the one that is on.
pub fn chip(button: Button, on: bool) -> Button {
    button.map(|b| if on { b.primary() } else { b }).h(scaled(SMALL)).px_3().rounded(FULL).border_0().typed(Type::Label)
}

/// The fill and edge of what is typed or picked in: a line, and one outline of 2 pt while it has the keys. The kit's own
/// focus is a line and a band around it, which a panel cuts off.
fn edge<T: Styled>(field: T, focused: bool, cx: &App) -> T {
    let p = palette(cx);
    let field = field.bg(p.field).rounded(px(RADIUS));
    if focused { field.border_2().border_color(p.ring) } else { field.border_1().border_color(p.field_line) }
}

/// Room for its words, which stay where they are as the edge gets thicker.
fn inset(room: f32, focused: bool) -> Pixels {
    px(if focused { room - 1. } else { room })
}

/// One line to type in. `name` is what a screen reader says, `height` `LARGE` or `NORMAL`.
#[derive(IntoElement)]
pub struct Field {
    state: Entity<InputState>,
    input: Input,
    height: f32,
    search: bool,
}

pub fn field(state: &Entity<InputState>, name: impl Into<SharedString>, height: f32) -> Field {
    Field { state: state.clone(), input: Input::new(state).bordered(false).aria_label(name), height, search: false }
}

/// A list's search field, as high as the `round` button beside it.
pub fn search_field(state: &Entity<InputState>, name: impl Into<SharedString>, height: f32) -> Field {
    Field { search: true, ..field(state, name, height) }
}

impl Styled for Field {
    fn style(&mut self) -> &mut StyleRefinement {
        self.input.style()
    }
}

impl RenderOnce for Field {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focused = self.state.focus_handle(cx).is_focused(window);
        let state = self.state.clone();
        // `Input::h` is for fields of several lines only.
        let input = edge(Styled::h(self.input, scaled(self.height)), focused, cx).px(inset(13., focused));
        let input = match crate::i18n::kit_speaks() {
            true => input,
            false => input.context_menu(move |menu, _, cx| {
                let state = state.read(cx);
                edit_menu(spelling_context_menu(menu, state.context_menu_misspelling(cx).as_ref()), state.context_menu_capabilities())
            }),
        };
        match self.search {
            true => {
                let glass = Icon::new(IconName::Search).small().text_color(super::secondary(false, cx));
                input.rounded(FULL).prefix(glass).cleanable(true)
            }
            false => input,
        }
    }
}

/// The kit's `default_context_menu` for a field, in the languages the kit doesn't have.
fn edit_menu(menu: NativeMenu, can: InputContextMenuCapabilities) -> NativeMenu {
    use gpui_kit::base::input::{Copy, Cut, Paste, SelectAll};
    let editable = !can.is_disabled() && !can.is_readonly();
    menu.menu_with_disabled(t!("Cut|clipboard"), !(editable && can.is_copyable()), Box::new(Cut))
        .menu_with_disabled(t!("Copy"), !can.is_copyable(), Box::new(Copy))
        .menu_with_disabled(t!("Paste"), !editable, Box::new(Paste))
        .separator()
        .menu(t!("Select All"), Box::new(SelectAll))
}

pub fn text_area(state: &Entity<TextareaState>, name: impl Into<SharedString>, window: &Window, cx: &App) -> Textarea {
    let focused = state.focus_handle(cx).is_focused(window);
    let room = inset(6., focused);
    let area = edge(Textarea::new(state).bordered(false).aria_label(name), focused, cx).px(room).py(room).typed(Type::Body).line_height(relative(1.6));
    let state = state.clone();
    match crate::i18n::kit_speaks() {
        true => area,
        false => area.context_menu(move |menu, _, cx| {
            let state = state.read(cx);
            edit_menu(spelling_context_menu(menu, state.context_menu_misspelling(cx).as_ref()), state.context_menu_capabilities())
        }),
    }
}

/// A number with its − and +.
pub fn number(state: &Entity<InputState>, name: impl Into<SharedString>, height: f32) -> Framed {
    let input = NumberInput::new(state).appearance(false).accessibility_label(name).h_full();
    Framed::new(state.clone(), height, input).w(scaled(120.))
}

pub fn time(state: &Entity<TimeFieldState>, name: impl Into<SharedString>, height: f32) -> Framed {
    // In `Input`, so the operator's keys leave its digits alone.
    let time = div().id("time").role(Role::Group).aria_label(name).key_context("Input").size_full();
    let time = time.child(TimeField::new(state).size_full().border_0().bg(transparent_black()));
    Framed::new(state.clone(), height, time)
}

pub fn date(state: &Entity<DatePickerState>, name: impl Into<SharedString>, change: impl FnOnce(DatePicker) -> DatePicker) -> Framed {
    let picker = DatePicker::new(state).appearance(false).accessibility_label(name).placeholder(t!("Select a date"));
    let picker = div().size_full().flex().items_center().child(change(picker));
    Framed::new(state.clone(), NORMAL, picker)
}

type Focused = Box<dyn Fn(&Window, &App) -> bool>;

/// A control of the kit's that draws no edge, in a field's.
#[derive(IntoElement)]
pub struct Framed {
    focused: Focused,
    base: Div,
    height: f32,
    control: AnyElement,
}

impl Framed {
    fn new<V: Focusable>(state: Entity<V>, height: f32, control: impl IntoElement) -> Self {
        let focused = move |window: &Window, cx: &App| state.focus_handle(cx).contains_focused(window, cx);
        Framed { focused: Box::new(focused), base: div(), height, control: control.into_any_element() }
    }
}

impl Styled for Framed {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl RenderOnce for Framed {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focused = (self.focused)(window, cx);
        edge(self.base.flex_none().h(scaled(self.height)), focused, cx).overflow_hidden().child(self.control)
    }
}

/// A button that shows what is chosen and opens the choices. A screen reader says `name` and `value`.
pub fn picker(id: impl Into<ElementId>, name: impl Into<SharedString>, value: impl Into<SharedString>, height: f32, cx: &App) -> Button {
    let (p, name, value) = (palette(cx), name.into(), value.into());
    Button::new(id)
        .h(scaled(height))
        .px(scaled(13.))
        .rounded(px(RADIUS))
        .border_1()
        .border_color(p.field_line)
        .bg(p.field)
        .typed(Type::Name)
        .accessibility_label(format!("{name}, {value}"))
        .label(value)
        .dropdown_caret(true)
}

/// The kit's `dropdown_menu`, for a button a screen reader can open too: the kit's opens on a press of the mouse or on
/// Enter, and says nothing of either.
pub trait OpensMenu {
    fn dropdown_menu(
        self,
        menu: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> impl IntoElement;
}

impl OpensMenu for Button {
    fn dropdown_menu(
        self,
        menu: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> impl IntoElement {
        menu_from(self, Anchor::TopLeft, |_, _, _| {}, menu)
    }
}

/// `OpensMenu::dropdown_menu` from another corner; `on_open` hears it open and close.
pub fn menu_from(
    button: Button,
    corner: Anchor,
    on_open: impl Fn(&bool, &mut Window, &mut App) + 'static,
    menu: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> impl IntoElement {
    // With a click of its own, a screen reader is offered one and GPUI presses the mouse for it, which opens the menu.
    // Space is a click as well, but no press.
    let button = button.on_click(|click, window, cx| {
        if click.is_keyboard() {
            window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
        }
    });
    MenuButton(button, false).dropdown_menu_with_anchor(corner, menu).on_open_change(on_open)
}

/// A button whose menu a screen reader hears is open or closed.
#[derive(IntoElement)]
struct MenuButton(Button, bool);

impl Selectable for MenuButton {
    fn selected(self, selected: bool) -> Self {
        MenuButton(self.0.selected(selected), self.1)
    }

    fn is_selected(&self) -> bool {
        self.0.is_selected()
    }

    fn open(self, open: bool) -> Self {
        MenuButton(self.0.open(open), open)
    }

    fn is_open(&self) -> bool {
        self.0.is_open()
    }
}

impl Styled for MenuButton {
    fn style(&mut self) -> &mut StyleRefinement {
        self.0.style()
    }
}

impl InteractiveElement for MenuButton {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.0.interactivity()
    }
}

impl DropdownMenu for MenuButton {}

impl RenderOnce for MenuButton {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        Expander(self.0).says(self.1)
    }
}

/// A button that opens and closes a part of the page. A screen reader hears whether it is `open` and can change it.
pub fn expander(button: Button, open: bool) -> impl IntoElement {
    Expander(button).says(open)
}

#[derive(IntoElement)]
struct Expander(Button);

impl Expander {
    /// Windows then offers "expand" and "collapse" in place of a press, and GPUI does nothing on either: here both press
    /// the button in its middle, as GPUI does on a screen reader's press.
    fn says(self, open: bool) -> Self {
        // Only to know where the button is drawn.
        let at = ScrollHandle::new();
        let press = {
            let at = at.clone();
            move |_: Option<&accesskit::ActionData>, window: &mut Window, cx: &mut App| {
                let (button, position) = (MouseButton::Left, at.bounds().center());
                let down = MouseDownEvent { button, position, click_count: 1, ..Default::default() };
                window.dispatch_event(PlatformInput::MouseDown(down), cx);
                let up = MouseUpEvent { button, position, click_count: 1, ..Default::default() };
                window.dispatch_event(PlatformInput::MouseUp(up), cx);
            }
        };
        Expander(self.0.aria_expanded(open))
            .track_scroll(&at)
            .on_a11y_action(accesskit::Action::Expand, press.clone())
            .on_a11y_action(accesskit::Action::Collapse, press)
    }
}

impl InteractiveElement for Expander {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.0.interactivity()
    }
}

impl StatefulInteractiveElement for Expander {}

impl RenderOnce for Expander {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.0
    }
}

pub fn switch(id: impl Into<ElementId>, name: impl Into<SharedString>, on: bool) -> Switch {
    Switch::new(id).large().checked(on).accessibility_label(name)
}

/// A track long enough to aim at, and the value beside it, which a screen reader says too: the number of its own is `0.800000011920929`.
pub fn slider(state: &Entity<SliderState>, name: impl Into<SharedString>, value: String, off: bool) -> Div {
    let track = Slider::new(state).disabled(off).accessibility_label(format!("{}, {value}", name.into()));
    h_flex()
        .w(scaled(260.))
        .gap_3()
        .child(div().flex_1().on_children_prepainted(|track, _, _| note_track(&track)).child(track))
        .child(div().w(scaled(54.)).whitespace_nowrap().typed(Type::Name).text_right().font_features(tabular_digits()).child(value))
}

/// Digits of one width, so a value doesn't jiggle as its slider moves.
pub fn tabular_digits() -> FontFeatures {
    FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]))
}

fn note_track(track: &[Bounds<Pixels>]) {
    let width = track.iter().map(|b| f32::from(b.size.width)).fold(f32::MAX, f32::min);
    crate::qa::settings_fit(|fit| fit.track = Some(fit.track.map_or(width, |least| least.min(width))));
}

/// `input` under its name.
#[track_caller]
pub fn labeled(label: impl Into<SharedString>, input: impl IntoElement) -> Div {
    let label = div().px_2().typed(Type::Label).child(words(label));
    v_flex().gap_2().min_w_0().child(label).child(input)
}

/// A row of a library list (Songs, Bible results, Service, Listen, Media) or of a dialog's. Not a button to a screen
/// reader: one that is `selected` can't be pressed on Windows, and doesn't say so on a Mac.
pub fn list_row(row: Stateful<Div>, selected: bool, cx: &App) -> Stateful<Div> {
    let p = palette(cx);
    let row = row.role(Role::ListItem).aria_selected(selected);
    row.w_full().px(px(ROW_PAD - 1.)).rounded(px(RADIUS)).border_1().cursor_pointer().map(|d| match selected {
        true => d.bg(p.selection).border_color(p.ring),
        false => d.border_color(transparent_black()).hover(|d| d.bg(p.hover)),
    })
}

/// Beside what a list's row says.
pub const ROW_PAD: f32 = 13.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tag {
    /// On the screen now: the one red one.
    Live,
    Strong,
    Quiet,
}

pub fn tag(text: impl Into<SharedString>, kind: Tag, cx: &App) -> Div {
    tag_of(text.into(), kind, cx)
}

/// How wide a `tag_icon` is, in points at the Normal text size.
pub const TAG_ICON_W: f32 = 26.;

/// `tag` where its word has no room. The row's tooltip has the word.
pub fn tag_icon(icon: impl Into<Icon>, kind: Tag, cx: &App) -> Div {
    tag_of(icon.into().size(scaled(Type::Tag.size())), kind, cx).w(scaled(TAG_ICON_W)).py(px(2.)).flex().justify_center()
}

fn tag_of(content: impl IntoElement, kind: Tag, cx: &App) -> Div {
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
        .rounded(TIGHT)
        .border_1()
        .border_color(line)
        .typed(Type::Tag)
        .bg(bg)
        .text_color(fg)
        .child(content)
}

/// The name of a part of a list or a form.
#[track_caller]
pub fn section(text: impl Into<SharedString>, cx: &App) -> Div {
    div().typed(Type::Label).text_color(super::secondary(false, cx)).child(words(text))
}

/// Round a `segmented`'s choices, which makes it `NORMAL` high.
pub const SEGMENTS_PAD: f32 = (NORMAL - SMALL) / 2.;
pub const SEGMENT: Pixels = px(RADIUS - SEGMENTS_PAD);

/// A key as it is written on the keyboard.
pub fn key_cap(key: impl Into<SharedString>, cx: &App) -> Div {
    let p = palette(cx);
    h_flex()
        .flex_none()
        .justify_center()
        .min_w(scaled(KEY_CAP))
        .h(scaled(KEY_CAP))
        .px(px(6.))
        .rounded(TIGHT)
        .bg(p.raised)
        .typed(Type::Label)
        .text_color(p.text)
        .child(key.into())
}

pub const KEY_CAP: f32 = 22.;

/// On a picture that is chosen.
pub fn chosen_mark(cx: &App) -> Div {
    let p = palette(cx);
    let check = Icon::new(IconName::Check).xsmall();
    div().absolute().p_1().rounded_full().bg(p.primary).text_color(p.primary_text).child(check)
}

/// A few choices side by side, one of them on. `name` is what they choose.
pub fn segmented<L: Into<SharedString> + Clone>(
    id: &'static str,
    name: impl Into<SharedString>,
    labels: &[L],
    chosen: usize,
    on_click: impl Fn(&usize, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    let tabs = labels.iter().map(|label| Tab::new().h(scaled(SMALL)).rounded(SEGMENT).typed(Type::Name).label(label.clone()));
    let bar = TabBar::new(id)
        .pill()
        .flex_none()
        .p(px(SEGMENTS_PAD))
        .rounded(px(RADIUS))
        .bg(palette(cx).raised)
        .selected_index(chosen)
        .children(tabs)
        .on_click(on_click);
    div().id((id, 0usize)).role(Role::Group).aria_label(name).flex().flex_none().child(bar)
}
