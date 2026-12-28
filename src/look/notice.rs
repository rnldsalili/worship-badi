//! The short messages at the bottom of a window.
use super::parts;
use gpui_kit::component::{ActiveTheme, WindowExt};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

/// Of the key line under the operator's window and the gap over it, at the Normal text size: no notice covers it.
const CLEAR_OF: f32 = 50.;
/// How long an *Undo* that is nowhere else can be pressed; a pointer on it stops the clock.
const UNDO_FOR: Duration = Duration::from_secs(10);
const TICK: Duration = Duration::from_millis(250);

/// Call again when the text size changes.
pub fn place(rem: Pixels, cx: &mut App) {
    let notification = &mut gpui_kit::component::Theme::global_mut(cx).notification;
    // Not at the top right, the kit's place for them: the LIVE preview is there.
    notification.placement = Anchor::BottomCenter;
    notification.margins.bottom = crate::settings::scaled(CLEAR_OF).to_pixels(rem);
}

type Act = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct Notice {
    note: Notification,
    kind: Kind,
    text: SharedString,
    title: Option<SharedString>,
    action: Option<(SharedString, Act)>,
    ends: Ends,
}

#[derive(Clone, Copy)]
enum Kind {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Copy, PartialEq)]
enum Ends {
    /// After the kit's five seconds.
    Soon,
    After(Duration),
    /// When it is closed or its button pressed.
    ByHand,
}

impl Notice {
    fn new(kind: Kind, text: SharedString) -> Self {
        Notice { note: Notification::new(), kind, text, title: None, action: None, ends: Ends::Soon }
    }

    pub fn info(text: impl Into<SharedString>) -> Self {
        Self::new(Kind::Info, text.into())
    }

    pub fn success(text: impl Into<SharedString>) -> Self {
        Self::new(Kind::Success, text.into())
    }

    pub fn warning(text: impl Into<SharedString>) -> Self {
        Self::new(Kind::Warning, text.into())
    }

    pub fn error(text: impl Into<SharedString>) -> Self {
        Self::new(Kind::Error, text.into())
    }

    /// Of something done that `undo` takes back.
    pub fn undo(text: impl Into<SharedString>, undo: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        let notice = Self::info(text).action(t!("Undo"), undo);
        Notice { ends: Ends::After(UNDO_FOR), ..notice }
    }

    pub fn title(self, title: impl Into<SharedString>) -> Self {
        Notice { title: Some(title.into()), ..self }
    }

    /// Takes the place of the one with the same `T` that is still up.
    pub fn id<T: 'static>(self) -> Self {
        Notice { note: self.note.id::<T>(), ..self }
    }

    /// A button that closes the notice and does `act`. The notice stays until then.
    pub fn action(self, label: impl Into<SharedString>, act: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Notice { action: Some((label.into(), Rc::new(act))), ends: Ends::ByHand, ..self }
    }

    pub fn stays(self) -> Self {
        Notice { ends: Ends::ByHand, ..self }
    }

    pub fn on_close(self, act: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Notice { note: self.note.on_close(act), ..self }
    }

    pub fn show(self, window: &mut Window, cx: &mut App) {
        let Notice { mut note, kind, text, title, action, ends } = self;
        note.style().padding.right = Some(px(8.).into());
        let hovered = Rc::new(Cell::new(false));
        let started = Cell::new(false);
        // The kit draws its own message out of a screen reader's sight, and its × says "Close" in English only.
        let urgent = matches!(kind, Kind::Warning | Kind::Error);
        let content = move |_: &mut Notification, window: &mut Window, cx: &mut Context<Notification>| {
            if let (Ends::After(left), false) = (ends, started.replace(true)) {
                let hovered = hovered.clone();
                cx.spawn_in(window, async move |note, cx| {
                    let mut left = left;
                    while !left.is_zero() {
                        cx.background_executor().timer(TICK).await;
                        if !hovered.get() {
                            left = left.saturating_sub(TICK);
                        }
                    }
                    _ = note.update_in(cx, |note, window, cx| note.dismiss(window, cx));
                })
                .detach();
            }
            let said = LiveRegion::new("notice", text.clone()).text_sm();
            let words = v_flex()
                .flex_1()
                .min_w_0()
                .py(px(4.))
                .children(title.clone().map(|title| LiveRegion::new("notice-title", title).text_sm().font_weight(FontWeight::SEMIBOLD)))
                .child(if urgent { said.assertive() } else { said });
            let act = action.clone().map(|(label, act)| {
                parts::pill(Button::new("notice-action"), true).label(label).on_click(cx.listener(move |note, _, window, cx| {
                    note.dismiss(window, cx);
                    let act = act.clone();
                    // Not while the notice is being changed: it may close or open others.
                    window.defer(cx, move |window, cx| act(window, cx));
                }))
            });
            let close = Button::new("notice-close").ghost().small().rounded(px(20.)).icon(Icon::new(IconName::Close));
            let side = crate::settings::scaled(28.);
            let close = close.w(side).h(side).p_0().accessibility_label(t!("Close"));
            let theme = cx.theme();
            let (icon, color) = match kind {
                Kind::Info => (IconName::Info, theme.info),
                Kind::Success => (IconName::CircleCheck, theme.success),
                Kind::Warning => (IconName::TriangleAlert, theme.warning),
                Kind::Error => (IconName::CircleX, theme.danger),
            };
            let icon = Icon::new(icon).text_color(color);
            let hovered = hovered.clone();
            h_flex()
                .id("notice-content")
                .w_full()
                .gap_2()
                .on_hover(move |on, _, _| hovered.set(*on))
                .child(h_flex().flex_none().self_start().h(side).child(icon))
                .child(words)
                .children(act)
                .child(close.on_click(cx.listener(|note, _, window, cx| {
                    cx.stop_propagation();
                    note.dismiss(window, cx);
                })))
                .into_any_element()
        };
        window.push_notification(note.content(content).closable(false).autohide(ends == Ends::Soon), cx);
    }
}
