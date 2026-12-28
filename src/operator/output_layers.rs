use super::*;
use crate::layers::{self, Message, MessageStyle, Saved, fill};
use crate::look::double_click::repeated;
use gpui_kit::component::input::{Enter, InputEvent};
use gpui_kit::component::slider::{SliderEvent, SliderState};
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
            Notice::warning(notice).show(window, cx);
        }
    }

    /// Called by `restyle`, which skips it while locked.
    pub(super) fn refresh_overlay(&mut self, cx: &mut Context<Self>) {
        let overlay = self.prefs.read(cx).overlay.clone();
        if self.layers(cx).overlay.is_some_and(|o| *o != overlay) {
            self.set_layers(cx, |l| l.overlay = overlay.has_image().then(|| Arc::new(overlay)));
        }
    }

    pub(super) fn toggle_clear_background(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.locked_out(window, cx) {
            self.set_layers(cx, |l| l.hide_background = !l.hide_background);
        }
    }

    pub(super) fn clear_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked_out(window, cx) {
            return;
        }
        let beneath = self.leave_override(cx);
        self.cleared = self.comes_back();
        self.message_hide = None;
        self.live.update(cx, |live, cx| {
            let cleared = layers::clear_all(live);
            let (theme, prose) = beneath.unwrap_or_else(|| (cleared.theme.clone(), cleared.prose));
            *live = Live { theme, prose, ..cleared };
            cx.notify();
        });
        cx.notify();
    }

    pub(super) fn open_messages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let operator = cx.entity().downgrade();
        let panel = cx.new(|cx| MessagesPanel::new(operator, &self.db, window, cx));
        let field = panel.read(cx).text.focus_handle(cx);
        dialog::open(Some(field), window, cx, move |_, cx| {
            let open = panel.read(cx);
            let showing = open.operator.upgrade().is_some_and(|op| op.read(cx).live.read(cx).layers.message.is_some());
            let (ready, operator, shows) = (open.ready(cx).is_some(), open.operator.clone(), panel.clone());
            let hide = Button::new("message-hide").label(t!("Hide message")).on_click(move |_, window, cx| {
                window.close_dialog(cx);
                _ = operator.update(cx, |op, cx| op.hide_message(window, cx));
            });
            let show = move |window: &mut Window, cx: &mut App| shows.update(cx, |panel, cx| panel.show(window, cx));
            let dialog = Dialog::new(t!("Messages"), panel.clone()).width(480.).main(t!("Show"), show).main_off(!ready);
            if showing { dialog.extra(hide) } else { dialog }
        });
    }

    pub(super) fn render_clear_menu(&self, button: Button, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (cleared, l) = (self.cleared, self.layers(cx));
        let (can_clear, focus, this) = (self.can_clear(cx), self.focus.clone(), cx.entity().downgrade());
        type Act = fn(&mut Operator, &mut Window, &mut Context<Operator>);
        let clear_text: Act = |this, window, cx| this.toggle_clear(&ToggleClear, window, cx);
        button
            .accessibility_label(t!("Clear or show more"))
            .tooltip(t!("Clear more than the text, or show a text, a message or the overlay"))
            .dropdown_menu(move |menu, _, _| {
                // With the key as the rest of the app writes it: the kit draws Esc as a sign no keyboard has, and ⇧ before ⌘.
                let keyed = |label: &'static str, key: &'static str, act: Act| {
                    let this = this.clone();
                    let row = move |_: &mut Window, cx: &mut App| {
                        let key = div().text_xs().text_color(cx.theme().muted_foreground).child(key_label(key));
                        h_flex().w_full().gap_4().child(div().flex_1().child(t!(label))).child(key)
                    };
                    PopupMenuItem::element(row).accessibility_label(t!(label)).on_click(move |_, window, cx| {
                        _ = this.update(cx, |this, cx| act(this, window, cx));
                    })
                };
                let item = |label: &'static str, action: Box<dyn Action>| PopupMenuItem::new(t!(label)).action(action);
                // Actions go to the operator, whose handlers run each item.
                menu.action_context(focus.clone())
                    .label(t!("Clear"))
                    .item(keyed(tk!("Clear text"), "escape", clear_text).checked(cleared).disabled(!can_clear))
                    .item(item(tk!("Clear background"), Box::new(ToggleClearBackground)).checked(l.hide_background))
                    .item(item(tk!("Hide message"), Box::new(HideMessage)).disabled(l.message.is_none()))
                    .item(keyed(tk!("Clear all"), "shift-escape", Self::clear_all))
                    .separator()
                    .label(t!("Show"))
                    .item(item(tk!("Quick text…"), Box::new(controls::QuickText)))
                    .item(item(tk!("Message…"), Box::new(OpenMessages)))
                    .item(item(tk!("Corner overlay"), Box::new(ToggleOverlay)).checked(l.overlay.is_some()))
                    .when(crate::platform::SPEECH, |menu| {
                        menu.item(keyed(tk!("Captions"), "secondary-shift-c", Self::toggle_captions).checked(l.captions.is_some()))
                    })
            })
    }
}

/// How fast a ticker goes, in hundredths of the screen's width a second.
const SPEEDS: [(&str, f32); 3] = [(tk!("Slow"), 7.), (tk!("Normal"), 12.), (tk!("Fast"), 22.)];

/// The nearest of `SPEEDS`: any speed could be chosen once.
fn speed_ix(speed: f32) -> usize {
    let far = |ix: &usize| (SPEEDS[*ix].1 - speed).abs();
    (0..SPEEDS.len()).min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(1)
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
    /// *How messages look* is open.
    look: bool,
    minutes: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl MessagesPanel {
    fn new(operator: WeakEntity<Operator>, db: &Rc<Db>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let setting = |key: &str| db.setting(key).inspect_err(|e| log::error!("{e:#}")).ok().flatten();
        let style = MessageStyle::parse(setting("message_style").as_deref());
        let hint = t!("e.g. Parent of child {}, please come to the nursery");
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
        let (min, max) = MessageStyle::SIZES;
        let size = cx.new(|_| SliderState::new().min(min).max(max).step(1.).default_value(style.size));
        let typed = |event: &InputEvent, cx: &mut Context<Self>| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        };
        let subscriptions = vec![
            cx.subscribe(&text, move |_, _, e, cx| typed(e, cx)),
            cx.subscribe(&value, move |_, _, e, cx| typed(e, cx)),
            cx.subscribe_in(&size, window, |this, _, e: &SliderEvent, _, cx| {
                if let SliderEvent::Change(v) = e {
                    this.set_style(cx, |s| s.size = v.start());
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
            look: false,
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

    fn save_name(&self, cx: &App) -> Option<String> {
        let text = self.text.read(cx).value();
        let text = text.trim();
        match self.name.read(cx).value().trim() {
            _ if text.is_empty() => None,
            "" => Some(text.chars().take(30).collect()),
            name => Some(name.to_string()),
        }
    }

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
            Notice::error(t!("Can't save the messages: %{error}", error = format!("{e:#}"))).show(window, cx);
        }
        cx.notify();
    }
}

impl Render for MessagesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let line = cx.theme().border;
        let muted = crate::look::secondary(false, cx);
        let placeholder = self.text.read(cx).value().contains("{}");
        let save_name = self.save_name(cx);
        let updates = save_name.as_ref().is_some_and(|n| self.saved.iter().any(|s| &s.name == n));
        let rows = self.saved.iter().enumerate().map(|(ix, s)| {
            let quiet = crate::look::secondary(Some(ix) == self.selected, cx);
            let ring = parts::focus_ring(px(2.), cx);
            let row = parts::list_row(v_flex().id(("use-message", ix)), Some(ix) == self.selected, cx)
                .aria_label(format!("{}, {}", s.name, s.text))
                .tab_index(0)
                .focus_visible(|d| d.shadow(vec![ring]))
                .py_1()
                .child(div().w_full().text_sm().font_medium().truncate().child(s.name.clone()))
                .child(div().w_full().text_xs().text_color(quiet).truncate().child(s.text.clone()))
                .on_click(cx.listener(move |this, _, window, cx| this.pick(ix, window, cx)));
            let bin = parts::icon_button(("delete-message", ix), IconName::Trash, t!("Delete the saved message %{name}", name = s.name))
                .custom(parts::quiet_danger(cx))
                .on_click(cx.listener(move |this, click, window, cx| {
                    // The next message has moved up under it.
                    if !repeated(click) {
                        this.delete(ix, window, cx);
                    }
                }));
            h_flex().gap_1().child(div().flex_1().min_w_0().child(row)).child(bin)
        });
        let saved = v_flex()
            .id("saved-messages")
            .role(Role::List)
            .aria_label(t!("Saved messages"))
            .gap_0p5()
            // Room for a row's focus ring, which the list would cut off.
            .p(px(2.))
            .children(rows)
            .when(self.saved.is_empty(), |d| {
                d.child(div().text_sm().text_color(muted).child(words(t!("No saved messages yet."))))
            });
        let style = self.style;
        let position = parts::segmented(
            "message-position",
            t!("Position"),
            &[t!("Bottom"), t!("Top")],
            usize::from(style.top),
            cx.listener(|this, ix: &usize, _, cx| this.set_style(cx, |s| s.top = *ix == 1)),
            cx,
        );
        let labelled = |label: &'static str, control: AnyElement| {
            h_flex().gap_3().child(div().w(scaled(136.)).text_sm().child(words(t!(label)))).child(div().flex_1().child(control))
        };
        let size = parts::slider(&self.size, t!("Text size"), format!("{:.0}%", style.size), false);
        let speed = parts::segmented(
            "ticker-speed",
            t!("Ticker speed"),
            &SPEEDS.map(|(name, _)| t!(name)),
            speed_ix(style.speed),
            cx.listener(|this, ix: &usize, _, cx| this.set_style(cx, |s| s.speed = SPEEDS[*ix].1)),
            cx,
        );
        let ticker = parts::switch("message-ticker", t!("Ticker"), style.ticker)
            .on_click(cx.listener(|this, on: &bool, _, cx| this.set_style(cx, |s| s.ticker = *on)));
        let divider = || div().h_px().flex_none().bg(line);
        v_flex()
            .gap_3()
            .child(parts::field(&self.text, t!("Message"), parts::NORMAL).w_full())
            .when(placeholder, |d| {
                let value = parts::field(&self.value, t!("Number or name"), parts::NORMAL).w_full();
                d.child(labelled(tk!("Number or name"), value.into_any_element()))
            })
            .child(divider())
            .child(parts::heading(t!("Saved messages")))
            .child(saved)
            .children(save_name.as_ref().map(|_| {
                h_flex()
                    .gap_2()
                    // Enter would show the message.
                    .on_action(cx.listener(|this, _: &Enter, window, cx| this.save(window, cx)))
                    .child(div().flex_1().min_w_0().child(parts::field(&self.name, t!("Name (optional)"), parts::NORMAL).w_full()))
                    .child(
                        parts::pill(Button::new("save-message"), true)
                            .label(if updates { t!("Update saved message") } else { t!("Save message") })
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    )
            }))
            .child(divider())
            .child(
                h_flex().child(
                    Button::new("message-look")
                        .ghost()
                        .ml(px(-10.))
                        .icon(if self.look { IconName::ChevronDown } else { IconName::ChevronRight })
                        .label(t!("How messages look"))
                        .aria_expanded(self.look)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.look = !this.look;
                            cx.notify();
                        })),
                ),
            )
            .when(self.look, |d| {
                d.child(div().text_xs().text_color(muted).child(words(t!("Changes apply the next time a message is shown."))))
                    .child(labelled(tk!("Position"), position.into_any_element()))
                    .child(labelled(tk!("Text size"), size.w_full().into_any_element()))
                    .child(labelled(tk!("Ticker"), ticker.into_any_element()))
                    .when(style.ticker, |d| d.child(labelled(tk!("Ticker speed"), speed.into_any_element())))
                    .child(labelled(
                        tk!("Auto-hide"),
                        h_flex()
                            .gap_2()
                            .on_action(|_: &Enter, _, _| {})
                            .child(parts::number(&self.minutes, t!("Auto-hide minutes"), parts::NORMAL))
                            .child(div().text_xs().text_color(muted).child(words(t!("minutes, 0 = stays until hidden"))))
                            .into_any_element(),
                    ))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::speed_ix;

    #[test]
    fn a_speed_chosen_before_there_were_three_is_the_nearest_of_them() {
        assert_eq!([2., 9., 10., 12., 18., 40.].map(speed_ix), [0, 0, 1, 1, 2, 2]);
    }
}
