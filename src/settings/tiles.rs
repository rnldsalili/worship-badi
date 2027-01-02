//! Pictures to choose from, side by side: the window's background and a theme's.
use super::scaled_px;
use crate::look::parts::{self, Type, Typed};
use crate::look::{self, Preset, picture};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;

/// Pixels of a tile's picture, drawn at about half of it.
const TILE: (u32, u32) = (320, 200);

pub enum Source {
    Jpeg(Vec<u8>),
    File(PathBuf),
}

/// Small pictures by key, which both pages draw from.
#[derive(Default)]
pub struct Tiles {
    /// None while a picture is being read, or when it can't be.
    made: Vec<(String, Option<Arc<RenderImage>>)>,
    waiting: VecDeque<(String, Source)>,
    reading: bool,
}

impl Tiles {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.on_release(|tiles, cx| {
            tiles.made.drain(..).filter_map(|(_, tile)| tile).for_each(|tile| cx.drop_image(tile, None));
        })
        .detach();
        Tiles::default()
    }

    /// Once for each key.
    pub fn load(&mut self, key: String, source: impl FnOnce() -> Source, cx: &mut Context<Self>) {
        if self.made.iter().any(|(of, _)| *of == key) {
            return;
        }
        self.made.push((key.clone(), None));
        self.waiting.push_back((key, source()));
        if !std::mem::replace(&mut self.reading, true) {
            self.read_next(cx);
        }
    }

    /// One at a time: a whole picture takes megabytes, which the system is slow to take back.
    fn read_next(&mut self, cx: &mut Context<Self>) {
        let Some((key, source)) = self.waiting.pop_front() else {
            self.reading = false;
            return;
        };
        cx.spawn(async move |this, cx| {
            let made = cx.background_spawn(async move {
                match source {
                    Source::Jpeg(jpeg) => picture::tile(&jpeg, TILE),
                    Source::File(path) => picture::tile_of_file(&path, TILE),
                }
            });
            let made = made.await;
            _ = this.update(cx, |this, cx| {
                match made {
                    Ok(made) => {
                        if let Some((_, tile)) = this.made.iter_mut().find(|(of, _)| *of == key) {
                            *tile = Some(made);
                        }
                        cx.notify();
                    }
                    Err(e) => log::warn!("no small picture of {key}: {e:#}"),
                }
                this.read_next(cx);
            });
        })
        .detach();
    }

    pub fn load_presets(&mut self, cx: &mut Context<Self>) {
        for preset in Preset::ALL {
            self.load(preset.key().into(), || Source::Jpeg(preset.jpeg().to_vec()), cx);
        }
    }

    pub fn remove(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(at) = self.made.iter().position(|(of, _)| of == key)
            && let (_, Some(tile)) = self.made.remove(at)
        {
            cx.drop_image(tile, None);
        }
    }

    pub fn get(&self, key: &str) -> Option<Arc<RenderImage>> {
        self.made.iter().find(|(of, _)| of == key).and_then(|(_, tile)| tile.clone())
    }
}

/// `label`: what the pictures are for.
pub fn grid(id: &'static str, label: impl Into<SharedString>, columns: u16) -> Stateful<Div> {
    div().id(id).role(Role::RadioGroup).aria_label(label.into()).w_full().grid().grid_cols(columns).gap_x_3().gap_y_4()
}

pub fn button(
    id: impl Into<ElementId>,
    name: SharedString,
    picture: Option<Arc<RenderImage>>,
    height: Pixels,
    chosen: bool,
    cx: &App,
) -> Button {
    choice(id, name, chosen, cx)
        .relative()
        .w_full()
        .h(height)
        .bg(look::palette(cx).raised)
        .children(picture.map(|p| img(p).absolute().inset_0().size_full().rounded(parts::PICTURE).object_fit(ObjectFit::Cover)))
        .when(chosen, |d| d.child(parts::chosen_mark(cx).right_2().bottom_2()))
}

/// One of a group, with a ring around it while it is `chosen`.
pub fn choice(id: impl Into<ElementId>, name: SharedString, chosen: bool, cx: &App) -> Button {
    let palette = look::palette(cx);
    let around = |color: Rgba, spread: f32| BoxShadow {
        color: color.into(),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(spread),
        inset: false,
    };
    Button::new(id)
        .ghost()
        .role(Role::RadioButton)
        .toggled(chosen)
        .accessibility_label(name)
        .p_0()
        .rounded(parts::PICTURE)
        .when(chosen, |d| d.shadow(vec![around(palette.ring, 4.), around(palette.popup, 2.)]))
}

pub fn add_button(id: &'static str, height: Pixels, adding: bool, cx: &App) -> Button {
    Button::new(id)
        .ghost()
        .w_full()
        .h(height)
        .rounded(parts::PICTURE)
        .border_1()
        .border_dashed()
        .border_color(look::secondary(false, cx))
        .loading(adding)
        .icon(IconName::Plus)
        .accessibility_label(t!("Add picture…"))
}

/// A picture with its name under it.
pub fn named(picture: impl IntoElement, name: impl Into<SharedString>) -> Div {
    v_flex().min_w_0().gap_2().child(picture).child(div().px_1().truncate().typed(Type::Label).child(name.into()))
}

/// `named`, the name on as many lines as it takes.
pub fn named_in_full(picture: impl IntoElement, name: impl Into<SharedString>) -> Div {
    v_flex().min_w_0().gap_2().child(picture).child(div().px_1().typed(Type::Label).child(parts::words(name)))
}

/// How many of these widths, with the space between, fit.
pub fn columns(wide: Pixels, least: f32, cx: &App) -> u16 {
    ((wide + px(12.)) / (scaled_px(least, cx) + px(12.))).floor().max(1.) as u16
}
