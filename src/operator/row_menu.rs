//! "⋯" on the rows of the library lists: the sign that a row has a menu. It opens the row's right-click menu. Only the row
//! under the pointer, the selected one and the one whose menu is open have it, so the others cost no more to draw.
use super::*;
use gpui_kit::component::menu::{ContextMenuExt, ShowContextMenu};

/// A row, as the two parts of its element id.
pub(super) type RowKey = (&'static str, u64);

/// What "⋯" takes at the end of a row's line. The text there gives way, so neither the row's height nor a tag on
/// another line changes.
pub(super) const ROOM: Pixels = px(20.);

pub(super) struct RowMenu {
    hovered: Option<RowKey>,
    /// The row whose "⋯" opened its menu: the pointer is on the menu by then, and the menu goes with its button.
    open: Option<RowKey>,
    /// On the selected row's "⋯", so Shift+F10 finds the row. A click never focuses it.
    selected: FocusHandle,
}

impl RowMenu {
    pub fn new(cx: &mut App) -> Self {
        Self { hovered: None, open: None, selected: cx.focus_handle() }
    }

    /// Another tab shows: no row is left to say that the pointer is no longer on it.
    pub fn leave(&mut self) {
        (self.hovered, self.open) = (None, None);
    }
}

impl Operator {
    /// Whether row `key` has "⋯" now: its last line leaves `ROOM` for it.
    pub(super) fn has_dots(&self, key: RowKey, selected: bool) -> bool {
        selected || self.row_menu.hovered == Some(key) || self.row_menu.open == Some(key)
    }

    /// `row` with `menu`, on a right click, "⋯" (put in the row by `at`) and, on the `selected` row, Shift+F10.
    pub(super) fn with_menu(
        &self,
        row: Stateful<Div>,
        key: RowKey,
        selected: bool,
        at: fn(Div) -> Div,
        menu: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dots = self.has_dots(key, selected).then(|| {
            let this = cx.entity().downgrade();
            // No tooltip: the row's own shows here too.
            let button = Button::new(("dots", key.1))
                .xsmall()
                .ghost()
                .icon(IconName::Ellipsis)
                .accessibility_label(t!("More actions"))
                .when(selected, |b| b.track_focus(&self.row_menu.selected))
                .dropdown_menu_with_anchor(Anchor::TopRight, menu.clone())
                .on_open_change(move |open, _, cx| {
                    _ = this.update(cx, |this, cx| {
                        this.row_menu.open = open.then_some(key);
                        this.redraw([Some(&this.panes.library)], cx);
                    });
                });
            at(div().absolute().right_0p5()).child(button)
        });
        row.relative()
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

    /// Shift+F10 with no row or field in focus that has a menu: the selected row's, if it is in view. The keyboard
    /// returns to where it was when the menu closes.
    pub(super) fn open_row_menu(&mut self, _: &ShowContextMenu, window: &mut Window, cx: &mut Context<Self>) {
        let row = self.row_menu.selected.clone();
        // The row's menu asks the operator for what it shows.
        window.defer(cx, move |window, cx| row.dispatch_action(&ShowContextMenu, window, cx));
    }
}
