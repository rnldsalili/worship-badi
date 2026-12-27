//! Leaving practice clears all that was practised before any output can open. Audience pages outside the outputs check
//! `practice` themselves (`pages_live`); the stage display and the phones are the team's and keep working.
use super::*;

actions!(operator, [TogglePractice]);

/// While practising: what was set before it and comes back when it ends.
pub(super) struct Practice {
    black: bool,
    /// `Operator.countdowns`: one that ran before practice runs on.
    pub countdowns: HashMap<i64, Instant>,
    stage: stage::Aside,
    listening: bool,
}

/// Its height, at any text size.
pub(super) const STRIP_H: f32 = 40.;

impl Operator {
    pub(super) fn toggle_practice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.practice.is_some() {
            return self.end_practice(window, cx);
        }
        if self.locked_out(window, cx) {
            return;
        }
        if !self.output_in_use(cx) {
            return self.start_practice(window, cx);
        }
        let this = cx.entity().downgrade();
        ask(window, cx, move |alert, _, _| {
            let this = this.clone();
            let closes = t!("The output closes and its screen shows what is behind it.");
            let empty = t!("When practice ends, the screen starts empty.");
            alert
                .confirm()
                .title(t!("Practice while the output is on?"))
                .description(format!("{closes} {empty}"))
                .ok_text(t!("Practice"))
                .ok_variant(ButtonVariant::Danger)
                .cancel_text(t!("Cancel"))
                .on_ok(move |_, window, cx| {
                    _ = this.update(cx, |this, cx| this.start_practice(window, cx));
                    true
                })
        });
    }

    /// Hides every output, and from here on none can open (`open_output`). What is on screen stays in the previews.
    fn start_practice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Locked or started since the question was asked.
        if self.practice.is_some() || self.locked_out(window, cx) {
            return;
        }
        self.hide_outputs(cx);
        // The slide that really was on screen last: practice changes neither it nor the `resume` setting.
        self.save_place();
        self.leave_recent();
        self.practice = Some(Practice {
            black: self.live.read(cx).black,
            countdowns: self.countdowns.clone(),
            stage: self.stage_controls.aside(),
            listening: self.listener.listening(),
        });
        cx.notify();
    }

    /// Ends practice with nothing loaded and an empty screen. Opens no output. A countdown's ticks and a message's
    /// auto-hide stop by themselves: each looks for its own on screen.
    pub(super) fn end_practice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Practice { black, countdowns, stage, listening }) = self.practice.take() else { return };
        (self.over, self.cleared, self.live_waits) = (None, false, false);
        self.set_live_item(None);
        self.bin.leave_practice();
        // Else the next captions would open with words heard in practice.
        if !listening && self.listener.listening() {
            self.stop_listening(cx);
        }
        self.unload(cx);
        (self.service_resume, self.loaded_at) = (None, None);
        self.countdowns = countdowns;
        self.next_slide.take();
        self.places.leave_practice();
        self.restore_stage(stage, cx);
        let theme = self.theme.clone();
        // Nothing practised stays in `Live`, so an output opened next has nothing of it to draw, not even to fade from.
        self.live.update(cx, |live, cx| {
            *live = Live { black, theme, ..Live::default() };
            cx.notify();
        });
        // After the rest: unlocking brings the outputs up to date with the settings changed meanwhile.
        if self.output_locked {
            self.toggle_lock(window, cx);
        }
        // Practice started in the middle of a service: the way back to where it was.
        self.offer_resume(window, cx);
        cx.notify();
    }

    pub(super) fn render_practice(&self, margin: f32, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        self.practice.as_ref()?;
        let keys = key_label("secondary-shift-o");
        let palette = crate::look::palette(cx);
        Some(
            h_flex()
                .id("practice")
                .role(Role::Status)
                .aria_label(t!("PRACTICE · The audience sees nothing"))
                .flex_none()
                .h(px(STRIP_H))
                .mx(px(margin))
                .mb(px(margin))
                .pl(px(18.))
                .pr(px(5.))
                .gap_3()
                .rounded(px(STRIP_H / 2.))
                .bg(palette.primary)
                .text_color(palette.primary_text)
                .text_sm()
                .child(div().flex_none().font_bold().child(t!("PRACTICE · The audience sees nothing")))
                .child(
                    div().flex_1().min_w_0().truncate().child(t!("%{keys} ends practice and shows an empty output.", keys = keys)),
                )
                .child(
                    Button::new("end-practice")
                        .h(px(STRIP_H - 10.))
                        .rounded(px(STRIP_H / 2. - 5.))
                        .border_0()
                        .bg(palette.popup)
                        .label(t!("End practice"))
                        .tooltip(t!("End practice and keep the output hidden"))
                        .on_click(cx.listener(|this, _, window, cx| this.end_practice(window, cx))),
                ),
        )
    }
}
