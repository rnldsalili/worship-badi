//! Settings → Outputs → Overlay: the corner overlay's image, corner, size, margin and opacity
//! (`overlay` setting). The operator toggles it on the output; a shown overlay follows changes here.
use super::themes::Media;
use super::{group, library, report, setting_row, scaled};
use crate::layers::{Corner, Overlay};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::{Sizable, h_flex};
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
                    let notice = gpui_kit::component::notification::Notification::error(Media::Image.wrong_type());
                    return gpui_kit::component::WindowExt::push_notification(window, notice, cx);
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

/// Changes the overlay, saves it and shares it through `Prefs`.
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
            .child(div().max_w(scaled(180.)).truncate().text_sm().child(name))
            .child(Button::new("overlay-choose").small().outline().label(t!("Choose…")).on_click(
                cx.listener(|this, _, window, cx| this.choose_image(window, cx)),
            ))
            .when(o.has_image(), |d| {
                d.child(Button::new("overlay-remove").small().ghost().label(t!("Remove")).on_click(|_, window, cx| {
                    save(window, cx, |o| o.image = PathBuf::new())
                }))
            });
        let corner = Button::new("overlay-corner")
            .small()
            .outline()
            .label(t!(o.corner.label()))
            .dropdown_caret(true)
            .accessibility_label(t!("Overlay corner"))
            .dropdown_menu(move |menu, _, _| {
                Corner::ALL.iter().fold(menu, |menu, &(c, label)| {
                    menu.item(PopupMenuItem::new(t!(label)).checked(c == o.corner).on_click(move |_, window, cx| {
                        save(window, cx, |o| o.corner = c)
                    }))
                })
            });
        let slider = |state: &Entity<SliderState>, label: SharedString, value: String| {
            h_flex()
                .w(scaled(240.))
                .gap_3()
                .child(div().flex_1().child(Slider::new(state).accessibility_label(label)))
                .child(div().w(scaled(40.)).text_xs().text_right().font_features(super::themes::tabular_digits()).child(value))
        };
        let size = slider(&self.size, t!("Overlay size").into(), format!("{:.0}%", o.size));
        let margin = slider(&self.margin, t!("Overlay margin").into(), format!("{:.1}%", o.margin));
        group(
            [
                setting_row(
                    t!("Image"),
                    t!(
                        "A logo or bug for a corner of the output, over the slides. Show or hide it from the \
                         toolbar's Clear menu or %{keys}.",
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
                    slider(&self.opacity, t!("Overlay opacity").into(), format!("{:.0}%", o.opacity * 100.)),
                    cx,
                )
                .into_any_element(),
            ],
            cx,
        )
    }
}
