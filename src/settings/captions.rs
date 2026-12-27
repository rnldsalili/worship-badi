use super::{group, library, report, setting_row, slider};
use crate::layers::CaptionStyle;
use crate::look::parts::segmented;
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::*;
use gpui_kit::*;

pub struct CaptionsGroup {
    size: Entity<SliderState>,
    opacity: Entity<SliderState>,
    _subscriptions: Vec<Subscription>,
}

impl CaptionsGroup {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let s = library(cx).1.read(cx).captions;
        let mut slider = |(min, max): (f32, f32), step: f32, v: f32| {
            cx.new(|_| SliderState::new().min(min).max(max).step(step).default_value(v))
        };
        let size = slider(CaptionStyle::SIZES, 0.5, s.size);
        let opacity = slider(CaptionStyle::OPACITIES, 0.05, s.opacity);
        let on_change = |set: fn(&mut CaptionStyle, f32)| {
            move |_: &mut Self, _: &Entity<SliderState>, e: &SliderEvent, window: &mut Window, cx: &mut Context<Self>| {
                match e {
                    SliderEvent::Change(v) => drag(window, cx, |s| set(s, v.start())),
                    SliderEvent::Release(_) => _ = report(super::write_held(cx), window, cx),
                }
            }
        };
        let subscriptions = vec![
            cx.subscribe_in(&size, window, on_change(|s, v| s.size = v)),
            cx.subscribe_in(&opacity, window, on_change(|s, v| s.opacity = v)),
        ];
        Self { size, opacity, _subscriptions: subscriptions }
    }
}

fn save(window: &mut Window, cx: &mut App, f: impl FnOnce(&mut CaptionStyle)) {
    let (db, prefs) = library(cx);
    let mut s = prefs.read(cx).captions;
    f(&mut s);
    let json = serde_json::to_string(&s).unwrap_or_default();
    if report(db.set_setting("captions", &json), window, cx).is_some() {
        share(s, cx);
    }
}

/// `save` while a slider moves: shared at once, saved when the drag ends or pauses.
fn drag(window: &mut Window, cx: &mut App, f: impl FnOnce(&mut CaptionStyle)) {
    let mut s = library(cx).1.read(cx).captions;
    f(&mut s);
    super::hold(super::Unsaved::Captions, window, cx);
    share(s, cx);
}

fn share(s: CaptionStyle, cx: &mut App) {
    library(cx).1.update(cx, |p, cx| {
        p.captions = s;
        cx.notify();
    });
}

impl Render for CaptionsGroup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = library(cx).1.read(cx).captions;
        let lines = segmented(
            "captions-lines",
            &(CaptionStyle::LINES.0..=CaptionStyle::LINES.1).map(|n| n.to_string()).collect::<Vec<_>>(),
            usize::from(s.lines - CaptionStyle::LINES.0),
            |ix, window, cx| save(window, cx, |s| s.lines = CaptionStyle::LINES.0 + *ix as u8),
            cx,
        );
        let position = segmented(
            "captions-position",
            &[t!("Top"), t!("Bottom")],
            usize::from(!s.top),
            |ix, window, cx| save(window, cx, |s| s.top = *ix == 0),
            cx,
        );
        let stage = Switch::new("captions-stage")
            .checked(s.stage)
            .accessibility_label(t!("Captions on the stage display"))
            .on_click(|on: &bool, window, cx| save(window, cx, |s| s.stage = *on));
        group(
            [
                setting_row(
                    t!("Lines"),
                    t!("What the preacher says, live on the output: ⌘⇧C or the Listen tab turns them on. Machine-made \
                        on this Mac, so they can be wrong; nothing is recorded. Older words scroll off the top."),
                    lines,
                    cx,
                )
                .into_any_element(),
                setting_row(
                    t!("Position"),
                    t!("Top or bottom of the screen. An audience message on the same edge goes below them."),
                    position,
                    cx,
                )
                .into_any_element(),
                setting_row(
                    t!("Text size"),
                    t!("As a share of the screen height."),
                    slider(&self.size, t!("Captions text size"), format!("{:.1}%", s.size)),
                    cx,
                )
                .into_any_element(),
                setting_row(
                    t!("Background"),
                    t!("The dark strip behind each line. 0% shows the slide through."),
                    slider(&self.opacity, t!("Captions background opacity"), format!("{:.0}%", s.opacity * 100.)),
                    cx,
                )
                .into_any_element(),
                setting_row(t!("Stage display"), t!("Show them on the stage display too."), stage, cx).into_any_element(),
            ],
            cx,
        )
    }
}
