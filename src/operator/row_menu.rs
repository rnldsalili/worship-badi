//! Only the hovered, the selected and the menu-open row have "⋯", so a long list costs no more to draw.
use super::*;
use gpui_kit::component::menu::ContextMenuExt;

pub(super) type RowKey = (&'static str, u64);

/// Beside a row's own space at its end, for each button there: what the row says gives way to them.
pub(super) const ROOM: f32 = 26.;

pub(super) struct RowMenu {
    hovered: Option<RowKey>,
    /// Its row keeps "⋯" while the pointer is on the menu, which goes with its button.
    open: Option<RowKey>,
    /// A row's right-click menu.
    menu: Option<EntityId>,
    selected: FocusHandle,
    /// The selected row's other button.
    pub beside: FocusHandle,
    /// Where the slides' menu opens from the keyboard.
    pub slide: FocusHandle,
    /// The library had the operator's last click or key, not the slides: both take their keys with one focus.
    pub in_library: bool,
}

impl RowMenu {
    pub fn new(cx: &mut App) -> Self {
        let [selected, beside, slide] = std::array::from_fn(|_| cx.focus_handle());
        Self { hovered: None, open: None, menu: None, selected, beside, slide, in_library: false }
    }

    /// Another tab shows: no row is left to say that the pointer is no longer on it.
    pub fn leave(&mut self) {
        (self.hovered, self.open, self.menu) = (None, None, None);
    }
}

impl Operator {
    pub(super) fn has_dots(&self, key: RowKey, selected: bool) -> bool {
        selected || self.row_menu.hovered == Some(key) || self.row_menu.open == Some(key)
    }

    /// Whether the buttons a row has are seen, and take room: a selected row whose name they would cut (`tight`) shows
    /// them only to the pointer and to Tab.
    pub(super) fn sees_dots(&self, key: RowKey, selected: bool, tight: bool, window: &Window) -> bool {
        let tabbed = || [&self.row_menu.selected, &self.row_menu.beside].iter().any(|button| button.is_focused(window));
        self.has_dots(key, selected && (!tight || tabbed()))
    }

    /// Rows then have no tooltip: it would cover the menu.
    pub(super) fn row_menu_open(&self) -> bool {
        self.row_menu.open.is_some() || self.row_menu.menu.is_some()
    }

    pub(super) fn with_menu(
        &self,
        row: Stateful<Div>,
        (key, name): (RowKey, SharedString),
        (selected, seen): (bool, bool),
        beside: Option<Button>,
        menu: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let room = ROOM * if beside.is_some() { 2. } else { 1. };
        let dots = self.has_dots(key, selected).then(|| {
            let this = cx.entity().downgrade();
            // No tooltip: the row's own shows here too.
            let button = parts::quiet_icon(("dots", key.1), IconName::Ellipsis, t!("More actions for %{name}", name = name))
                .when(selected, |b| b.track_focus(&self.row_menu.selected));
            let on_open = move |open: &bool, _: &mut Window, cx: &mut App| {
                _ = this.update(cx, |this, cx| {
                    this.row_menu.open = open.then_some(key);
                    this.redraw([Some(&this.panes.library)], cx);
                });
            };
            let button = parts::menu_from(button, Anchor::TopRight, on_open, menu.clone());
            let buttons = h_flex().absolute().top_0().right_0().h_full().children(beside).child(button);
            let width = if seen { parts::SMALL * room / ROOM } else { 0. };
            // Without a width while nobody sees them: nothing of the row is then under them.
            div().absolute().top_0().right(px(6.)).h_full().w(scaled(width)).when(!seen, |d| d.opacity(0.)).child(buttons)
        });
        let this = cx.entity().downgrade();
        let menu = move |popup: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>| {
            let id = cx.entity_id();
            _ = this.update(cx, |this, cx| this.set_open_menu(Some(id), cx));
            let (closed, gone, itself) = (this.clone(), this.clone(), cx.entity());
            cx.subscribe(&itself, move |_, _, _: &DismissEvent, cx| {
                _ = closed.update(cx, |this, cx| this.menu_closed(id, cx));
            })
            .detach();
            cx.on_release(move |_, cx| _ = gone.update(cx, |this, cx| this.menu_closed(id, cx))).detach();
            menu(popup, window, cx)
        };
        row.relative()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, _| this.row_menu.in_library = true))
            .when(dots.is_some() && seen, |d| d.pr(px(parts::ROW_PAD - 1.) + scaled_px(room, cx)))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                match hovered {
                    true => this.row_menu.hovered = Some(key),
                    // Not when the pointer is on another row already.
                    false => _ = this.row_menu.hovered.take_if(|row| *row == key),
                }
                this.redraw([Some(&this.panes.library)], cx);
            }))
            .children(dots)
            .context_menu(menu)
            .into_any_element()
    }

    fn set_open_menu(&mut self, menu: Option<EntityId>, cx: &mut Context<Self>) {
        self.row_menu.menu = menu;
        self.redraw([Some(&self.panes.library)], cx);
    }

    /// Not when another row's menu has taken its place.
    fn menu_closed(&mut self, menu: EntityId, cx: &mut Context<Self>) {
        if self.row_menu.menu == Some(menu) {
            self.set_open_menu(None, cx);
        }
    }

    /// The live slide's menu while the slides have the keys, else the selected row's. Only a drawn row has the focus
    /// handle, so its menu opens only while it is in view.
    pub(super) fn open_row_menu(&mut self, _: &ShowContextMenu, window: &mut Window, cx: &mut Context<Self>) {
        let row = self.row_menu.selected.clone();
        if self.focus.is_focused(window) && !(self.row_menu.in_library && row.is_rendered(window)) {
            return self.open_slide_menu(cx);
        }
        // The row's menu asks the operator for what it shows.
        window.defer(cx, move |window, cx| row.dispatch_action(&ShowContextMenu, window, cx));
    }
}
