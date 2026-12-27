//! Only the hovered, the selected and the menu-open row have "⋯", so a long list costs no more to draw.
use super::*;
use gpui_kit::component::menu::{ContextMenuExt, ShowContextMenu};

pub(super) type RowKey = (&'static str, u64);

/// Beside a row's own space at its end: what the row says gives way to the button.
const ROOM: f32 = 22.;

pub(super) struct RowMenu {
    hovered: Option<RowKey>,
    /// Its row keeps "⋯" while the pointer is on the menu, which goes with its button.
    open: Option<RowKey>,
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
    pub(super) fn has_dots(&self, key: RowKey, selected: bool) -> bool {
        selected || self.row_menu.hovered == Some(key) || self.row_menu.open == Some(key)
    }

    pub(super) fn with_menu(
        &self,
        row: Stateful<Div>,
        key: RowKey,
        selected: bool,
        menu: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dots = self.has_dots(key, selected).then(|| {
            let this = cx.entity().downgrade();
            // No tooltip: the row's own shows here too.
            let button = Button::new(("dots", key.1))
                .small()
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
            h_flex().absolute().top_0().right(px(6.)).h_full().child(button)
        });
        row.relative()
            .when(dots.is_some(), |d| d.pr(px(super::songs::ROW_PAD) + scaled_px(ROOM, cx)))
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

    /// Only a drawn row has the focus handle, so the selected row's menu opens only while it is in view.
    pub(super) fn open_row_menu(&mut self, _: &ShowContextMenu, window: &mut Window, cx: &mut Context<Self>) {
        let row = self.row_menu.selected.clone();
        // The row's menu asks the operator for what it shows.
        window.defer(cx, move |window, cx| row.dispatch_action(&ShowContextMenu, window, cx));
    }
}
