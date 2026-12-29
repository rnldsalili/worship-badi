use crate::look::notice::Notice;
use super::themes::Media;
use super::{PICKER_W, group, library, report, scaled, setting_row};
use crate::layers::{Corner, Overlay};
use crate::look::parts::{self, OpensMenu, Type, Typed, picker, pill, slider, words};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::h_flex;
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::path::PathBuf;

pub struct OverlayGroup {
    size: Entity<SliderState>,
    margin: Entity<SliderState>,
    opacity: Entity<SliderState>,
    _subscriptions: Vec<Subscription>,
}

impl OverlayGroup {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let o = library(cx).1.read(cx).overlay.clone();
        let mut slider = |(min, max): (f32, f32), step: f32, v: f32| {
            cx.new(|_| SliderState::new().min(min).max(max).step(step).default_value(v))
        };
        let size = slider(Overlay::SIZES, 1., o.size);
        let margin = slider(Overlay::MARGINS, 0.5, o.margin);
        let opacity = slider(Overlay::OPACITIES, 0.05, o.opacity);
        let on_change = |set: fn(&mut Overlay, f32)| {
            move |_: &mut Self, _: &Entity<SliderState>, e: &SliderEvent, window: &mut Window, cx: &mut Context<Self>| {
                match e {
                    SliderEvent::Change(v) => drag(window, cx, |o| set(o, v.start())),
                    SliderEvent::Release(_) => _ = report(super::write_held(cx), window, cx),
                }
            }
        };
        let subscriptions = vec![
            cx.subscribe_in(&size, window, on_change(|o, v| o.size = v)),
            cx.subscribe_in(&margin, window, on_change(|o, v| o.margin = v)),
            cx.subscribe_in(&opacity, window, on_change(|o, v| o.opacity = v)),
        ];
        Self { size, margin, opacity, _subscriptions: subscriptions }
    }

    fn choose_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("Choose").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(src) = paths.into_iter().next() else { return };
            _ = this.update_in(cx, |_, window, cx| {
                if !Media::Image.accepts(&src) {
                    return Notice::error(Media::Image.wrong_type()).show(window, cx);
                }
                // Copied in like a theme background, so backups and restores carry it.
                let dir = library(cx).0.media_dir();
                if let Some(copy) = report(crate::db::import_media(&dir, &src), window, cx) {
                    save(window, cx, |o| o.image = copy);
                }
            });
        })
        .detach();
    }
}

fn save(window: &mut Window, cx: &mut App, f: impl FnOnce(&mut Overlay)) {
    let (db, prefs) = library(cx);
    let mut o = prefs.read(cx).overlay.clone();
    f(&mut o);
    if report(db.set_setting("overlay", &o.to_setting()), window, cx).is_some() {
        share(o, cx);
    }
}

/// `save` while a slider moves: shared at once, saved when the drag ends or pauses.
fn drag(window: &mut Window, cx: &mut App, f: impl FnOnce(&mut Overlay)) {
    let mut o = library(cx).1.read(cx).overlay.clone();
    f(&mut o);
    super::hold(super::Unsaved::Overlay, window, cx);
    share(o, cx);
}

fn share(o: Overlay, cx: &mut App) {
    library(cx).1.update(cx, |p, cx| {
        p.overlay = o;
        cx.notify();
    });
}

impl Render for OverlayGroup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let o = library(cx).1.read(cx).overlay.clone();
        let name = o.image.file_name().map_or(t!("None").into_owned(), |n| n.to_string_lossy().into_owned());
        let image = h_flex()
            .gap_2()
            .child(div().max_w(scaled(180.)).truncate().typed(Type::Body).child(words(name)))
            .child(
                pill(Button::new("overlay-choose"), true)
                    .label(t!("Choose…"))
                    .accessibility_label(t!("Choose the overlay's image…"))
                    .on_click(cx.listener(|this, _, window, cx| this.choose_image(window, cx))),
            )
            .when(o.has_image(), |d| {
                d.child(
                    pill(Button::new("overlay-remove"), true)
                        .ghost()
                        .label(t!("Remove"))
                        .accessibility_label(t!("Remove the overlay's image"))
                        .on_click(|_, window, cx| save(window, cx, |o| o.image = PathBuf::new())),
                )
            });
        let corner = picker("overlay-corner", t!("Overlay corner"), t!(o.corner.label()), parts::NORMAL, cx)
            .max_w(scaled(PICKER_W))
            .dropdown_menu(move |menu, _, _| {
                Corner::ALL.iter().fold(menu, |menu, &(c, label)| {
                    menu.item(PopupMenuItem::new(t!(label)).checked(c == o.corner).on_click(move |_, window, cx| {
                        save(window, cx, |o| o.corner = c)
                    }))
                })
            });
        let size = slider(&self.size, t!("Overlay size"), format!("{:.0}%", o.size), false);
        let margin = slider(&self.margin, t!("Overlay margin"), format!("{:.1}%", o.margin), false);
        group(
            [
                setting_row(
                    t!("Image"),
                    t!(
                        "A small picture, such as your church's logo, that stays in a corner on top of the slides. Show or hide it from the toolbar's Clear menu or with %{keys}.",
                        keys = crate::operator::key_label("secondary-k")
                    ),
                    image,
                    cx,
                )
                .into_any_element(),
                setting_row(t!("Corner"), t!("Where it sits."), corner, cx).into_any_element(),
                setting_row(t!("Size"), t!("Height, as a share of the screen height."), size, cx).into_any_element(),
                setting_row(t!("Margin"), t!("Gap to the screen's edges."), margin, cx).into_any_element(),
                setting_row(
                    t!("Opacity"),
                    t!("Lower lets the slide show through."),
                    slider(&self.opacity, t!("Overlay opacity"), format!("{:.0}%", o.opacity * 100.), false),
                    cx,
                )
                .into_any_element(),
            ],
            cx,
        )
    }
}
