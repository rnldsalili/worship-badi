//! Live output controls: the logo screen (L), quick text (⌘T), the output lock (⌘L), the
//! projector test pattern and identifying displays. Each one changes the shared `Live` like a
//! slide does, so the output and every preview show it.
use super::output_window::{badge_size, badge_window};
use super::*;
use gpui_kit::component::input::InputEvent;
use std::time::Duration;

actions!(operator, [QuickText, ToggleLock, ToggleLogo, IdentifyDisplays, ShowTestPattern]);

/// Lets a newer lock notice replace the last one.
struct LockNotice;

pub(super) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        binding("secondary-t", QuickText, Some("Operator"), cx),
        binding("secondary-l", ToggleLock, Some("Operator"), cx),
    ]);
}

/// Shown in place of the loaded item's slides until a slide is shown or Esc clears it.
pub(super) enum Override {
    /// The logo theme's background. Holds the screen it covers, which leaving the logo brings back, and the quick text or
    /// test pattern that screen is.
    Logo { under: Live, was: Option<Box<Override>> },
    /// A one-off slide typed with ⌘T.
    QuickText,
    /// The projector test pattern.
    TestPattern,
}

impl Override {
    /// Words or a picture of its own are up, or under the logo, in place of the item's slide.
    pub fn stands_in(&self) -> bool {
        !matches!(self, Override::Logo { was: None, .. })
    }
}

impl Operator {
    /// The handlers of this module's actions, on the operator's root element.
    pub(super) fn control_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(|this, _: &QuickText, window, cx| this.open_quick_text(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleLock, window, cx| this.toggle_lock(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleLogo, window, cx| this.toggle_logo(window, cx)))
            .on_action(cx.listener(|this, _: &IdentifyDisplays, window, cx| this.identify_displays(window, cx)))
            .on_action(cx.listener(|this, _: &ShowTestPattern, window, cx| this.show_test_pattern(window, cx)))
    }

    // ---- output lock -------------------------------------------------------------------

    /// ⌘L and the toolbar's lock: while locked only Black changes what the audience sees. Not saved.
    pub(super) fn toggle_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.output_locked = !self.output_locked;
        if !self.output_locked {
            window.remove_notification::<LockNotice>(cx);
            // Theme, song and output edits made while locked reach the output now.
            self.restyle(cx);
            self.outputs_changed(window, cx);
        }
        cx.notify();
    }

    /// The output lock's gate, at every action that changes the output: true, after telling the
    /// operator, while the lock stops it.
    pub(super) fn locked_out(&self, window: &mut Window, cx: &mut App) -> bool {
        if self.output_locked {
            let keys = key_label("secondary-l");
            let notice = Notification::warning(t!("Output locked. Only Black (.) works until you unlock it (%{keys}).", keys = keys));
            window.push_notification(notice.id::<LockNotice>(), cx);
        }
        self.output_locked
    }

    // ---- logo --------------------------------------------------------------------------

    pub(super) fn logo_up(&self) -> bool {
        matches!(self.over, Some(Override::Logo { .. }))
    }

    /// The end of the countdown the logo covers.
    pub(super) fn logo_countdown(&mut self) -> Option<&mut Option<Instant>> {
        match &mut self.over {
            Some(Override::Logo { under, .. }) => Some(&mut under.countdown).filter(|end| end.is_some()),
            _ => None,
        }
    }

    /// L and the toolbar's Logo: shows the logo theme's background with no text, or leaves it for
    /// the screen it covered. The place in the item and the cue stay as they are.
    pub(super) fn toggle_logo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked_out(window, cx) {
            return;
        }
        match self.over.take() {
            Some(Override::Logo { under, was }) => self.put_back(under, was, cx),
            over => {
                self.over = over;
                if self.prefs.read(cx).logo().is_none() {
                    let notice = t!("No logo theme yet. Pick one in Settings → Outputs → Logo theme.");
                    let open = |_: &mut Notification, _: &mut Window, cx: &mut Context<Notification>| {
                        Button::new("open-settings").small().label(t!("Open Settings")).on_click(cx.listener(
                            |this, _, window, cx| {
                                this.dismiss(window, cx);
                                settings::open(Section::Outputs, cx);
                            },
                        ))
                    };
                    window.push_notification(Notification::warning(notice).action(open), cx);
                    return;
                }
                let under = self.live.read(cx).clone();
                // Pressing L asks for the logo, so it ends Clear background rather than showing black.
                self.live.update(cx, |l, _| l.layers.hide_background = false);
                let was = self.over.take().map(Box::new);
                self.cover_with_logo(under, was, cx);
            }
        }
    }

    /// Shows the logo over `under`, the screen it covers (`was`, if not a slide); with no logo theme left, `under` itself.
    pub(super) fn cover_with_logo(&mut self, under: Live, was: Option<Box<Override>>, cx: &mut Context<Self>) {
        let Some(logo) = self.prefs.read(cx).logo() else { return self.put_back(under, was, cx) };
        self.over = Some(Override::Logo { under, was });
        self.set_live(Live { theme: logo, ..Live::default() }, cx);
    }

    /// Brings back the screen the logo covered. A countdown on it ticks on: its time kept running.
    fn put_back(&mut self, under: Live, was: Option<Box<Override>>, cx: &mut Context<Self>) {
        self.over = was.map(|was| *was);
        let countdown = under.countdown;
        let text = countdown.map_or(under.text.clone(), |end| service::clock(end).into());
        self.set_live(Live { text, ..under }, cx);
        if let Some(end) = countdown {
            self.tick_countdown(end, cx);
        }
    }

    /// Esc: ends the logo, quick text or test pattern, if one is up, and gives the theme whose
    /// background stays on screen, and whether that is a passage's (`Live.prose`).
    pub(super) fn leave_override(&mut self, cx: &App) -> Option<(Arc<Theme>, bool)> {
        Some(match self.over.take()? {
            Override::Logo { under, .. } => (under.theme, under.prose),
            _ => {
                let live = self.live.read(cx);
                (live.theme.clone(), live.prose)
            }
        })
    }

    /// Puts `live` on the output, keeping Black and the layers (message, overlay, background).
    fn set_live(&mut self, live: Live, cx: &mut Context<Self>) {
        self.live.update(cx, |l, cx| {
            *l = Live { black: l.black, layers: l.layers.clone(), ..live };
            cx.notify();
        });
        cx.notify();
    }

    // ---- quick text --------------------------------------------------------------------

    /// ⌘T: one field in a dialog. Enter shows its text at once; Esc cancels. Slide keys stay off
    /// while it is open: the dialog sits outside the operator's key context.
    pub(super) fn open_quick_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked_out(window, cx) {
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t!("Words to show now")));
        cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.submit_quick_text(&input.read(cx).value(), window, cx);
            }
        })
        .detach();
        let this = cx.entity().downgrade();
        let field = input.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let (this, field) = (this.clone(), input.clone());
            dialog.title(t!("Quick text")).w(scaled_px(460., cx)).child(Input::new(&input)).footer(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(Button::new("cancel").label(t!("Cancel")).on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(Button::new("show").primary().label(t!("Show")).on_click(move |_, window, cx| {
                        let text = field.read(cx).value();
                        _ = this.update(cx, |this, cx| this.submit_quick_text(&text, window, cx));
                    })),
            )
        });
        field.update(cx, |s, cx| s.focus(window, cx));
    }

    fn submit_quick_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        window.close_dialog(cx);
        if self.locked_out(window, cx) {
            return;
        }
        // An explicit action, like clicking a slide, in the default song theme. Not saved; the
        // place and cue stay, so Next goes on from the slide shown before it.
        let theme = {
            let prefs = self.prefs.read(cx);
            theme::pick(&prefs.themes, &[prefs.song_theme])
        };
        self.over = Some(Override::QuickText);
        self.cleared = false;
        self.set_live(Live { text: text.to_string().into(), theme, ..Live::default() }, cx);
    }

    // ---- test pattern and identifying displays -----------------------------------------

    /// The output display menu's test pattern; Esc or the next slide takes it away.
    pub(super) fn show_test_pattern(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked_out(window, cx) {
            return;
        }
        self.over = Some(Override::TestPattern);
        let theme = self.live.read(cx).theme.clone();
        self.set_live(Live { theme, test_pattern: true, ..Live::default() }, cx);
    }

    /// Each display's number and name, and the outputs it shows, for 3 s in a small window on it that
    /// never takes focus.
    pub(super) fn identify_displays(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The badge shows on the audience's screen too.
        if self.locked_out(window, cx) {
            return;
        }
        if self.practice.is_some() {
            let notice = t!("The audience would see the numbers. End practice first.");
            return window.push_notification(Notification::warning(notice), cx);
        }
        // A badge would open wherever the desktop puts it, not on its display.
        if !crate::platform::places_windows(cx) {
            let notice = t!(
                "On this desktop the app can't show a number on each display. The display menus name each display \
                 by its size, and an output window's bar names the display it is for."
            );
            window.push_notification(Notification::info(notice), cx);
            return;
        }
        let primary = crate::platform::primary_display(cx).map(|d| d.id());
        let names = self.outputs_by_display(cx);
        let opening: Vec<_> = cx
            .displays()
            .iter()
            .enumerate()
            .map(|(ix, d)| {
                let label: SharedString = display_name(ix, d, primary).into();
                let outputs: SharedString = names.get(ix).map(|n| n.join(", ")).unwrap_or_default().into();
                let options = badge_window(d, cx);
                cx.open_window(options, move |window, cx| {
                    crate::platform::borderless(window, badge_size());
                    cx.new(|_| DisplayBadge { number: ix + 1, label, outputs })
                })
            })
            .collect();
        cx.spawn(async move |_, cx| {
            let mut opened = vec![];
            for window in opening {
                match window.await {
                    Ok(handle) => opened.push(handle),
                    Err(e) => log::error!("can't open a display badge: {e:#}"),
                }
            }
            cx.background_executor().timer(Duration::from_secs(3)).await;
            cx.update(|cx| {
                for handle in opened {
                    _ = handle.update(cx, |_, window, _| window.remove_window());
                }
            });
        })
        .detach();
    }

    // ---- rendering ---------------------------------------------------------------------

    /// The toolbar's Logo button and output lock, filled while on. `short`: the lock shows only its icon;
    /// `short_logo`: the logo too.
    pub(super) fn render_live_controls(&self, short: bool, short_logo: bool, cx: &mut Context<Self>) -> (Button, Button) {
        let (logo, locked) = (self.logo_up(), self.output_locked);
        let theme = cx.theme();
        let button = Button::new("logo")
            .small()
            .icon(IconName::Image)
            .when(!short_logo, |b| b.label(t!("Logo")))
            .accessibility_label(t!("Logo"));
        let logo = filled(button, logo, theme.info, black(), cx)
            .toggled(logo)
            .tooltip(match logo {
                true => t!("The logo is showing. Press again or L to leave it"),
                false => t!("Show the logo (L)"),
            })
            .on_click(cx.listener(|this, _, window, cx| this.toggle_logo(window, cx)));
        let icon = if locked { IconName::Lock } else { IconName::LockOpen };
        let lock = filled(Button::new("lock").small().icon(icon), locked, theme.danger, black(), cx)
            .when(!short, |b| b.label(t!("Lock")))
            .accessibility_label(t!("Lock"))
            .toggled(locked)
            .tooltip(if locked {
                t!("Unlock the output (%{keys})", keys = key_label("secondary-l"))
            } else {
                t!(
                    "Lock the output: nothing but Black changes what the audience sees (%{keys})",
                    keys = key_label("secondary-l")
                )
            })
            .on_click(cx.listener(|this, _, window, cx| this.toggle_lock(window, cx)));
        (logo, lock)
    }

    /// The output display menu's tools, after the displays.
    pub(super) fn display_tools(menu: PopupMenu, entity: &WeakEntity<Self>) -> PopupMenu {
        let (identify, pattern) = (entity.clone(), entity.clone());
        menu.separator()
            .item(PopupMenuItem::new(t!("Identify displays")).on_click(move |_, window, cx| {
                _ = identify.update(cx, |this, cx| this.identify_displays(window, cx));
            }))
            .item(PopupMenuItem::new(t!("Show test pattern")).on_click(move |_, window, cx| {
                _ = pattern.update(cx, |this, cx| this.show_test_pattern(window, cx));
            }))
    }

    /// The LIVE preview's tag for the logo or the test pattern.
    pub(super) fn override_text(&self) -> Option<Cow<'static, str>> {
        match self.over {
            Some(Override::Logo { .. }) => Some(t!("LOGO · L to leave")),
            Some(Override::TestPattern) => Some(t!("TEST PATTERN · Esc to leave")),
            _ => None,
        }
    }
}

/// A display's number and name, and the names of the outputs on it, shown on it by "Identify displays".
struct DisplayBadge {
    number: usize,
    label: SharedString,
    outputs: SharedString,
}

impl Render for DisplayBadge {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .border_2()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(div().text_size(px(96.)).line_height(relative(1.)).font_bold().child(self.number.to_string()))
            .child(div().text_lg().child(self.label.clone()))
            .when(!self.outputs.is_empty(), |d| d.child(div().text_lg().font_semibold().child(self.outputs.clone())))
    }
}
