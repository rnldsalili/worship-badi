//! Output layers from the operator's side: audience messages (⌘J), the corner overlay, Clear
//! background and Clear all (⇧Esc). Each one changes `Live.layers`, which slide changes keep, and
//! each goes through the output lock. Drawing: [layers](crate::layers).
use super::*;
use crate::layers::{self, Message, MessageStyle, Saved, fill};
use gpui_kit::component::Disableable;
use gpui_kit::component::input::{InputEvent, NumberInput};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use std::time::Duration;

actions!(operator, [OpenMessages, HideMessage, ToggleOverlay, ToggleClearBackground, ClearAll]);

pub(super) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        binding("secondary-j", OpenMessages, Some("Operator"), cx),
        // With a menu open too, which takes only Esc: the key that empties the screen at once never waits.
        KeyBinding::new("shift-escape", ClearAll, Some("Operator && !Input")),
    ]);
}

/// The command palette's rows for this module: English keys, which the palette translates.
pub(super) fn palette_actions() -> [(&'static str, Option<Box<dyn Action>>); 5] {
    [
        (tk!("Messages"), Some(Box::new(OpenMessages))),
        (tk!("Hide message"), Some(Box::new(HideMessage))),
        (tk!("Toggle overlay"), Some(Box::new(ToggleOverlay))),
        (tk!("Clear background"), Some(Box::new(ToggleClearBackground))),
        (tk!("Clear all"), Some(Box::new(ClearAll))),
    ]
}

impl Operator {
    /// The handlers of this module's actions, on the operator's root element.
    pub(super) fn layer_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(|this, _: &OpenMessages, window, cx| this.open_messages(window, cx)))
            .on_action(cx.listener(|this, _: &HideMessage, window, cx| this.hide_message(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleOverlay, window, cx| this.toggle_overlay(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleClearBackground, window, cx| this.toggle_clear_background(window, cx)))
            .on_action(cx.listener(|this, _: &ClearAll, window, cx| this.clear_all(window, cx)))
    }

    pub(super) fn layers(&self, cx: &App) -> layers::Layers {
        self.live.read(cx).layers.clone()
    }

    pub(super) fn set_layers(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut layers::Layers)) {
        // Only `Live` notifies: the panes take what they show of it (`shown_of_live`), so a caption word redraws
        // the preview, not every pane.
        self.live.update(cx, |live, cx| {
            f(&mut live.layers);
            cx.notify();
        });
    }

    /// Puts `text` up as the audience message, over whatever is on screen, until hidden (or for
    /// the style's auto-hide minutes).
    pub(super) fn show_message(&mut self, text: String, style: MessageStyle, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked_out(window, cx) {
            return;
        }
        let since = Instant::now();
        self.set_layers(cx, |l| l.message = Some(Arc::new(Message { text: text.into(), style, since })));
        // Not gated by the lock: the operator asked for it when showing, like a countdown's ticks.
        self.message_hide = (style.auto_hide > 0).then(|| {
            let after = Duration::from_secs(u64::from(style.auto_hide) * 60);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(after).await;
                _ = this.update(cx, |this, cx| {
                    if this.layers(cx).message.is_some_and(|m| m.since == since) {
                        this.set_layers(cx, |l| l.message = None);
                    }
                });
            })
        });
    }

    pub(super) fn hide_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.layers(cx).message.is_none() || self.locked_out(window, cx) {
            return;
        }
        self.message_hide = None;
        self.set_layers(cx, |l| l.message = None);
    }

    /// Shows or hides the overlay chosen in Settings → Outputs.
    pub(super) fn toggle_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked_out(window, cx) {
            return;
        }
        let overlay = self.prefs.read(cx).overlay.clone();
        if self.layers(cx).overlay.is_some() {
            self.set_layers(cx, |l| l.overlay = None);
        } else if overlay.has_image() {
            self.set_layers(cx, |l| l.overlay = Some(Arc::new(overlay)));
        } else {
            let notice = t!("No overlay image yet. Choose one in Settings → Outputs → Overlay.");
            window.push_notification(Notification::warning(notice), cx);
        }
    }

    /// A shown overlay follows its settings as they change in Settings. Called by `restyle`.
    pub(super) fn refresh_overlay(&mut self, cx: &mut Context<Self>) {
        let overlay = self.prefs.read(cx).overlay.clone();
        if self.layers(cx).overlay.is_some_and(|o| *o != overlay) {
            self.set_layers(cx, |l| l.overlay = overlay.has_image().then(|| Arc::new(overlay)));
        }
    }

    /// Black instead of the theme's background, behind the text; again brings it back.
    pub(super) fn toggle_clear_background(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.locked_out(window, cx) {
            self.set_layers(cx, |l| l.hide_background = !l.hide_background);
        }
    }

    /// ⇧Esc: text, background, message, overlay and captions off at once (listening goes on); Black
    /// stays. Esc brings the text back, Clear background the background, ⌘⇧C the captions.
    pub(super) fn clear_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked_out(window, cx) {
            return;
        }
        let beneath = self.leave_override(cx);
        self.cleared = true;
        self.message_hide = None;
        self.live.update(cx, |live, cx| {
            let cleared = layers::clear_all(live);
            let (theme, prose) = beneath.unwrap_or_else(|| (cleared.theme.clone(), cleared.prose));
            *live = Live { theme, prose, ..cleared };
            cx.notify();
        });
        cx.notify();
    }

    /// ⌘J: saved messages, a field for a new one and the placeholder, and how messages look.
    pub(super) fn open_messages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let operator = cx.entity().downgrade();
        let panel = cx.new(|cx| MessagesPanel::new(operator, &self.db, window, cx));
        let field = panel.read(cx).text.clone();
        window.open_dialog(cx, move |dialog, _, cx| dialog.title(t!("Messages")).w(scaled_px(560., cx)).child(panel.clone()));
        field.update(cx, |s, cx| s.focus(window, cx));
    }

    // ---- rendering ---------------------------------------------------------------------

    /// The caret joined to Clear (a split button, filled with it): each layer on its own, and all of them.
    pub(super) fn render_clear_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (cleared, l) = (self.cleared, self.layers(cx));
        let focus = self.focus.clone();
        filled(Button::new("clear-menu").small().dropdown_caret(true), cleared, cx.theme().warning, black(), cx)
            .w_5()
            .rounded_l_none()
            .accessibility_label(t!("Clear and layers"))
            .tooltip(t!(
                "Clear the background, message or overlay, or everything (%{keys})",
                keys = key_label("shift-escape")
            ))
            .dropdown_menu(move |menu, _, _| {
                let item = |label: &'static str, action: Box<dyn Action>| PopupMenuItem::new(t!(label)).action(action);
                // Actions go to the operator, whose handlers run each item.
                menu.action_context(focus.clone())
                    .item(item(tk!("Clear text"), Box::new(ToggleClear)).checked(cleared))
                    .item(item(tk!("Clear background"), Box::new(ToggleClearBackground)).checked(l.hide_background))
                    .item(item(tk!("Hide message"), Box::new(HideMessage)).disabled(l.message.is_none()))
                    .item(item(tk!("Overlay"), Box::new(ToggleOverlay)).checked(l.overlay.is_some()))
                    .separator()
                    .item(item(tk!("Clear all"), Box::new(ClearAll)))
                    .separator()
                    .item(item(tk!("Messages…"), Box::new(OpenMessages)))
            })
    }

    /// The toolbar's pill while a message is on screen, with Hide. In narrow windows less of the message
    /// shows (`short`), or none of it and Hide is an icon (`bare`): the LIVE preview shows it too.
    pub(super) fn render_message_pill(
        &self,
        short: bool,
        bare: bool,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let message = self.layers(cx).message?;
        let text = div().max_w(scaled(if short { 80. } else { 160. })).truncate().font_normal().child(message.text.clone());
        let theme = cx.theme();
        Some(
            h_flex()
                .gap_1()
                .pl_2()
                .rounded_full()
                .bg(theme.info.opacity(0.15))
                .text_xs()
                .font_medium()
                .child(Icon::new(IconName::Megaphone).xsmall().text_color(theme.info))
                .when(!short, |d| d.child(t!("Message:")))
                .when(!bare, |d| d.child(text))
                .child(
                    Button::new("hide-message")
                        .xsmall()
                        .ghost()
                        .map(|b| if bare { b.icon(IconName::Close) } else { b.label(t!("Hide")) })
                        .accessibility_label(t!("Hide"))
                        .tooltip(t!("Hide the audience message"))
                        .on_click(cx.listener(|this, _, window, cx| this.hide_message(window, cx))),
                ),
        )
    }
}

/// The Messages dialog's body: its own view, so it redraws as fields change.
struct MessagesPanel {
    operator: WeakEntity<Operator>,
    db: Rc<Db>,
    saved: Vec<Saved>,
    selected: Option<usize>,
    name: Entity<InputState>,
    text: Entity<InputState>,
    /// Fills the text's `{}`.
    value: Entity<InputState>,
    style: MessageStyle,
    size: Entity<SliderState>,
    speed: Entity<SliderState>,
    minutes: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl MessagesPanel {
    fn new(operator: WeakEntity<Operator>, db: &Rc<Db>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let setting = |key: &str| db.setting(key).inspect_err(|e| log::error!("{e:#}")).ok().flatten();
        let style = MessageStyle::parse(setting("message_style").as_deref());
        let hint = t!("Message, e.g. Parent of child {} please come to the nursery");
        let text = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let value = cx.new(|cx| InputState::new(window, cx).placeholder(t!("Fills the {} in the message")));
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(t!("Name (optional)")));
        let minutes = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(style.auto_hide.to_string())
                .validate(|s, _| s.chars().all(|c| c.is_ascii_digit()))
                .step(1.)
                .min(0.)
                .max(240.)
        });
        let slider = |(min, max): (f32, f32), v: f32| SliderState::new().min(min).max(max).step(1.).default_value(v);
        let size = cx.new(|_| slider(MessageStyle::SIZES, style.size));
        let speed = cx.new(|_| slider(MessageStyle::SPEEDS, style.speed));
        let typed = |this: &mut Self, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => this.show(window, cx),
            _ => {}
        };
        let subscriptions = vec![
            cx.subscribe_in(&text, window, move |this, _, e, window, cx| typed(this, e, window, cx)),
            cx.subscribe_in(&value, window, move |this, _, e, window, cx| typed(this, e, window, cx)),
            cx.subscribe_in(&size, window, |this, _, e: &SliderEvent, _, cx| {
                if let SliderEvent::Change(v) = e {
                    this.set_style(cx, |s| s.size = v.start());
                }
            }),
            cx.subscribe_in(&speed, window, |this, _, e: &SliderEvent, _, cx| {
                if let SliderEvent::Change(v) = e {
                    this.set_style(cx, |s| s.speed = v.start());
                }
            }),
            cx.subscribe_in(&minutes, window, |this, input, e, _, cx| {
                if let (InputEvent::Change, Ok(n)) = (e, input.read(cx).value().trim().parse::<u32>()) {
                    this.set_style(cx, |s| s.auto_hide = n.min(240));
                }
            }),
        ];
        Self {
            operator,
            db: db.clone(),
            saved: layers::parse_saved(setting("messages").as_deref()),
            selected: None,
            name,
            text,
            value,
            style,
            size,
            speed,
            minutes,
            _subscriptions: subscriptions,
        }
    }

    /// Changes and saves the style. It applies from the next Show.
    fn set_style(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut MessageStyle)) {
        f(&mut self.style);
        let json = serde_json::to_string(&self.style).unwrap_or_default();
        if let Err(e) = self.db.set_setting("message_style", &json) {
            log::error!("can't save the message style: {e:#}");
        }
        cx.notify();
    }

    /// What Show puts up: the text with its placeholder filled, if it is ready.
    fn ready(&self, cx: &App) -> Option<String> {
        fill(&self.text.read(cx).value(), &self.value.read(cx).value())
    }

    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.ready(cx) else { return };
        window.close_dialog(cx);
        let style = self.style;
        _ = self.operator.update(cx, |op, cx| op.show_message(text, style, window, cx));
    }

    fn pick(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.saved.get(ix).cloned() else { return };
        self.selected = Some(ix);
        self.name.update(cx, |i, cx| i.set_value(s.name, window, cx));
        self.text.update(cx, |i, cx| i.set_value(s.text, window, cx));
        self.value.update(cx, |i, cx| {
            i.set_value("", window, cx);
            i.focus(window, cx);
        });
        cx.notify();
    }

    /// The name Save stores the message under: the name field, else the text's start. None
    /// without text.
    fn save_name(&self, cx: &App) -> Option<String> {
        let text = self.text.read(cx).value();
        let text = text.trim();
        match self.name.read(cx).value().trim() {
            _ if text.is_empty() => None,
            "" => Some(text.chars().take(30).collect()),
            name => Some(name.to_string()),
        }
    }

    /// Saves the message field as a saved message; one with the same name is replaced.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.save_name(cx) else { return };
        let saved = Saved { name, text: self.text.read(cx).value().trim().to_string() };
        match self.saved.iter().position(|s| s.name == saved.name) {
            Some(ix) => {
                self.saved[ix] = saved;
                self.selected = Some(ix);
            }
            None => {
                self.saved.push(saved);
                self.selected = Some(self.saved.len() - 1);
            }
        }
        self.store(window, cx);
    }

    fn delete(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.saved.len() {
            return;
        }
        self.saved.remove(ix);
        self.selected = self.selected.and_then(|s| match s.cmp(&ix) {
            std::cmp::Ordering::Less => Some(s),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(s - 1),
        });
        self.store(window, cx);
    }

    fn store(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let json = serde_json::to_string(&self.saved).unwrap_or_default();
        if let Err(e) = self.db.set_setting("messages", &json) {
            log::error!("{e:#}");
            window.push_notification(Notification::error(t!("Can't save the messages: %{error}", error = format!("{e:#}"))), cx);
        }
        cx.notify();
    }
}

impl Render for MessagesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;
        let showing = self.operator.upgrade().is_some_and(|op| op.read(cx).live.read(cx).layers.message.is_some());
        let placeholder = self.text.read(cx).value().contains("{}");
        let ready = self.ready(cx).is_some();
        let save_name = self.save_name(cx);
        let updates = save_name.as_ref().is_some_and(|n| self.saved.iter().any(|s| &s.name == n));
        let heading = |text: &'static str| div().text_sm().font_semibold().child(t!(text));
        let rows = self.saved.iter().enumerate().map(|(ix, s)| {
            let picked = Some(ix) == self.selected;
            h_flex()
                .id(("saved-message", ix))
                .gap_2()
                .pl_2()
                .pr_1()
                .py_1()
                .rounded_md()
                .hover(|d| d.bg(theme.secondary_hover))
                .when(picked, |d| d.bg(theme.secondary_active))
                .child(
                    v_flex()
                        .id(("use-message", ix))
                        .role(Role::Button)
                        .aria_label(SharedString::from(s.name.clone()))
                        .aria_selected(picked)
                        .flex_1()
                        .min_w_0()
                        .cursor_pointer()
                        .child(div().text_sm().font_medium().truncate().child(s.name.clone()))
                        .child(div().text_xs().text_color(muted).truncate().child(s.text.clone()))
                        .on_click(cx.listener(move |this, _, window, cx| this.pick(ix, window, cx))),
                )
                .child(
                    Button::new(("delete-message", ix))
                        .xsmall()
                        .ghost()
                        .icon(IconName::Trash)
                        .accessibility_label(t!("Delete this saved message"))
                        .tooltip(t!("Delete this saved message"))
                        .on_click(cx.listener(move |this, _, window, cx| this.delete(ix, window, cx))),
                )
        });
        let saved = v_flex()
            .id("saved-messages")
            .max_h(scaled(168.))
            .overflow_y_scroll()
            .gap_0p5()
            .children(rows)
            .when(self.saved.is_empty(), |d| d.child(div().text_sm().text_color(muted).child(t!("No saved messages yet."))));
        let style = self.style;
        let position = ButtonGroup::new("message-position")
            .small()
            .outline()
            .child(Button::new("bottom").label(t!("Bottom")).selected(!style.top))
            .child(Button::new("top").label(t!("Top")).selected(style.top))
            .on_click(cx.listener(|this, clicked: &Vec<usize>, _, cx| {
                this.set_style(cx, |s| s.top = clicked.contains(&1))
            }));
        let labelled = |label: &'static str, control: AnyElement| {
            h_flex().gap_3().child(div().w(scaled(136.)).text_sm().child(t!(label))).child(div().flex_1().child(control))
        };
        let slider = |state: &Entity<SliderState>, label: &'static str, value: String, off: bool| {
            h_flex()
                .gap_3()
                .child(Slider::new(state).disabled(off).accessibility_label(t!(label)))
                .child(div().w(scaled(56.)).text_xs().text_right().child(value))
                .into_any_element()
        };
        let divider = || div().h_px().bg(theme.border);
        v_flex()
            .gap_3()
            // What to show now.
            .child(heading(tk!("Message")))
            .child(Input::new(&self.text))
            .when(placeholder, |d| d.child(Input::new(&self.value)))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .when(showing, |d| {
                        d.child(Button::new("message-hide").label(t!("Hide message")).on_click(cx.listener(
                            |this, _, window, cx| {
                                window.close_dialog(cx);
                                _ = this.operator.update(cx, |op, cx| op.hide_message(window, cx));
                            },
                        )))
                    })
                    .child(Button::new("message-show").primary().label(t!("Show")).disabled(!ready).on_click(
                        cx.listener(|this, _, window, cx| this.show(window, cx)),
                    )),
            )
            .child(divider())
            .child(heading(tk!("Saved messages")))
            .child(saved)
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.name).small()))
                    .child(
                        Button::new("save-message")
                            .small()
                            .outline()
                            .label(if updates { t!("Update saved message") } else { t!("Save message") })
                            .disabled(save_name.is_none())
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
            .child(divider())
            .child(
                v_flex()
                    .child(heading(tk!("How messages look")))
                    .child(div().text_xs().text_color(muted).child(t!("Changes apply the next time a message is shown."))),
            )
            .child(labelled(tk!("Position"), position.into_any_element()))
            .child(labelled(tk!("Text size"), slider(&self.size, tk!("Text size"), format!("{:.0}%", style.size), false)))
            .child(labelled(
                tk!("Ticker"),
                h_flex()
                    .gap_3()
                    .child(Switch::new("message-ticker").checked(style.ticker).accessibility_label(t!("Ticker")).on_click(
                        cx.listener(|this, on: &bool, _, cx| this.set_style(cx, |s| s.ticker = *on)),
                    ))
                    .child(div().flex_1().child(slider(
                        &self.speed,
                        tk!("Ticker speed"),
                        format!("{:.0}%/s", style.speed),
                        !style.ticker,
                    )))
                    .into_any_element(),
            ))
            .child(labelled(
                tk!("Auto-hide"),
                h_flex()
                    .gap_2()
                    .child(
                        div().w(scaled(120.)).child(NumberInput::new(&self.minutes).small().accessibility_label(t!("Auto-hide minutes"))),
                    )
                    .child(div().text_xs().text_color(muted).child(t!("minutes, 0 = stays until hidden")))
                    .into_any_element(),
            ))
    }
}
