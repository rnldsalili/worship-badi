use crate::look::notice::Notice;
use super::themes::Media;
use super::{SettingsView, library, report, setting_row};
use crate::library::OperatorWindow;
use crate::look::double_click::repeated;
use super::tiles::{self, Source, Tiles};
use crate::look::parts::{self, segmented, slider};
use crate::look::{self, Backdrop, Look, Preset, Tone, picture};
use anyhow::Context as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::path::PathBuf;

/// The names under four are longer.
const COLUMNS: u16 = 5;
const COLUMNS_LARGE_TEXT: u16 = 4;
const TILE_H: Pixels = px(84.);

pub struct Background {
    blur: Entity<SliderState>,
    own: Vec<(i64, String)>,
    tiles: Entity<Tiles>,
    adding: bool,
    _subscriptions: [Subscription; 2],
}

impl Background {
    pub fn new(tiles: Entity<Tiles>, window: &mut Window, cx: &mut Context<SettingsView>) -> Self {
        let blur = cx.new(|cx| SliderState::new().min(0.).max(100.).step(1.).default_value(f32::from(look::look(cx).blur)));
        let blurred = cx.subscribe_in(&blur, window, |_, _, event: &SliderEvent, window, cx| match event {
            SliderEvent::Change(value) => {
                super::hold(super::Unsaved::Look, window, cx);
                show(Look { blur: value.start().round() as u8, ..look::look(cx) }, cx);
                cx.notify();
            }
            SliderEvent::Release(_) => _ = report(super::write_held(cx), window, cx),
        });
        let own = report(library(cx).0.window_pictures(), window, cx).unwrap_or_default();
        let landed = cx.observe(&tiles, |_, _, cx| cx.notify());
        let this = Background { blur, own, tiles, adding: false, _subscriptions: [blurred, landed] };
        this.load_tiles(cx);
        this
    }

    fn all(&self) -> impl Iterator<Item = Backdrop> + '_ {
        Preset::ALL.into_iter().map(Backdrop::Preset).chain(self.own.iter().map(|(id, _)| Backdrop::Own(*id)))
    }

    fn load_tiles(&self, cx: &mut App) {
        let db = library(cx).0;
        self.tiles.update(cx, |tiles, cx| {
            tiles.load_presets(cx);
            for (id, _) in &self.own {
                let jpeg = || Source::Jpeg(db.window_picture(*id).ok().flatten().unwrap_or_default());
                tiles.load(Backdrop::Own(*id).key(), jpeg, cx);
            }
        });
    }

    pub fn rows(&self, cx: &mut Context<SettingsView>) -> [AnyElement; 3] {
        let look = look::look(cx);
        let tiles = self.all().map(|of| self.render_tile(of, look.backdrop == of, cx)).collect::<Vec<_>>();
        let add = tiles::add_button("add-window-picture", TILE_H, self.adding, cx)
            .on_click(cx.listener(|this, _, window, cx| this.add_window_picture(window, cx)));
        let columns = if super::large_text(cx) { COLUMNS_LARGE_TEXT } else { COLUMNS };
        let pictures = v_flex()
            .px_5()
            .py_4()
            .gap_4()
            .child(super::row_title(
                t!("Window background"),
                t!("For Worship Badi's own windows. The audience never sees it."),
                cx,
            ))
            .child(
                tiles::grid("window-backgrounds", t!("Window background"), columns)
                    .children(tiles)
                    .child(tiles::named(add, t!("Add…"))),
            );
        let tone = segmented(
            "window-tone",
            t!("Tone"),
            &Tone::ALL.map(Tone::label),
            Tone::ALL.iter().position(|t| *t == look.tone).unwrap_or(0),
            cx.listener(|_, ix: &usize, window, cx| {
                save(Look { tone: Tone::ALL[*ix], ..look::look(cx) }, window, cx);
                cx.notify();
            }),
            cx,
        );
        let blur = slider(&self.blur, t!("Blur"), format!("{}%", look.blur), false);
        [
            pictures.into_any_element(),
            setting_row(t!("Tone"), t!("How strong the colours and the contrast are."), tone, cx).into_any_element(),
            setting_row(t!("Blur"), t!("A softer picture is easier to read over."), blur, cx).into_any_element(),
        ]
    }

    fn render_tile(&self, of: Backdrop, chosen: bool, cx: &mut Context<SettingsView>) -> AnyElement {
        let name: SharedString = match of {
            Backdrop::Preset(preset) => preset.label().into(),
            Backdrop::Own(id) => self.own.iter().find(|(own, _)| *own == id).map_or("", |(_, name)| name).to_string().into(),
        };
        let picture = self.tiles.read(cx).get(&of.key());
        let id = SharedString::from(format!("backdrop-{}", of.key()));
        let button = tiles::button(id, name.clone(), picture, TILE_H, chosen, cx).on_click(cx.listener(move |_, _, window, cx| {
            save(Look { backdrop: of, ..look::look(cx) }, window, cx);
            cx.notify();
        }));
        let remove = match of {
            Backdrop::Preset(_) => None,
            Backdrop::Own(id) => Some(
                div().absolute().right(px(4.)).top(px(4.)).child(
                    parts::quiet_icon(("remove-window-picture", id as u64), IconName::X, t!("Remove %{name}", name = name))
                        .bg(rgba(0x000000a0))
                        .text_color(white())
                        .tooltip(t!("Remove %{name}", name = name))
                        .on_click(cx.listener(move |this, click, window, cx| {
                            // The next picture has moved under it.
                            if !repeated(click) {
                                this.remove_window_picture(id, window, cx);
                            }
                        })),
                ),
            ),
        };
        tiles::named(div().relative().child(button).children(remove), name).into_any_element()
    }
}

fn show(look: Look, cx: &mut App) {
    look::change(look::wants_dark(cx), look, cx);
}

fn save(look: Look, window: &mut Window, cx: &mut App) {
    if report(look.save(&library(cx).0), window, cx).is_some() {
        show(look, cx);
    }
}

fn save_in_front(look: Look, cx: &mut App) {
    let saved = look.save(&library(cx).0);
    if saved.is_ok() {
        show(look, cx);
    }
    report_in_front(saved, cx);
}

/// In Settings, or in the operator's window once Settings has closed.
fn report_in_front(result: anyhow::Result<()>, cx: &mut App) {
    if result.is_err()
        && let Some(window) = super::window(cx).or_else(|| cx.try_global::<OperatorWindow>().map(|w| w.0))
    {
        _ = window.update(cx, |_, window, cx| report(result, window, cx));
    }
}

impl SettingsView {
    fn add_window_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("Choose").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            _ = this.update_in(cx, |this, window, cx| this.keep_window_picture(path, window, cx));
        })
        .detach();
    }

    fn keep_window_picture(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !Media::Image.accepts(&path) {
            return Notice::error(Media::Image.wrong_type()).show(window, cx);
        }
        let Some(background) = &mut self.background else { return };
        background.adding = true;
        cx.notify();
        let before = look::look(cx).backdrop;
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let kept = cx.background_spawn(async move {
            let file = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
            picture::kept(&path)
                .with_context(|| crate::diag::UserError(t!("\"%{name}\" isn't a picture Worship Badi can read.", name = file).into_owned()))
        });
        // Settings may close, or open again, while a large picture is read.
        cx.spawn(async move |_, cx| {
            let kept = kept.await;
            cx.update(|cx| {
                let added = kept.and_then(|jpeg| library(cx).0.add_window_picture(&name, &jpeg));
                let look = look::look(cx);
                if let Ok(id) = &added
                    && look.backdrop == before
                {
                    save_in_front(Look { backdrop: Backdrop::Own(*id), ..look }, cx);
                }
                if let Some(view) = super::view(cx) {
                    view.update(cx, |this, cx| {
                        let Some(background) = &mut this.background else { return };
                        background.adding = false;
                        if let Ok(id) = &added && !background.own.iter().any(|(own, _)| own == id) {
                            background.own.push((*id, name));
                            background.load_tiles(cx);
                        }
                        cx.notify();
                    });
                }
                report_in_front(added.map(drop), cx);
            });
        })
        .detach();
    }

    pub fn qa_background(&mut self, row: &str, value: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<()> {
        let background = self.background.as_ref()?;
        let look = look::look(cx);
        match row {
            "backdrop" => {
                let backdrop = background.all().find(|of| of.key() == value)?;
                save(Look { backdrop, ..look }, window, cx);
            }
            "tone" => save(Look { tone: Tone::ALL.into_iter().find(|t| t.key() == value)?, ..look }, window, cx),
            "blur" => {
                let blur = value.parse().ok().filter(|blur| *blur <= 100)?;
                background.blur.update(cx, |slider, cx| slider.set_value(f32::from(blur), window, cx));
                save(Look { blur, ..look }, window, cx);
            }
            "add" => self.keep_window_picture(value.into(), window, cx),
            _ => {
                let id = background.own.iter().find(|(_, name)| name == value)?.0;
                self.remove_window_picture(id, window, cx);
            }
        }
        cx.notify();
        Some(())
    }

    fn remove_window_picture(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let look = look::look(cx);
        if look.backdrop == Backdrop::Own(id) {
            save(Look { backdrop: Backdrop::default(), ..look }, window, cx);
        }
        if report(library(cx).0.delete_window_picture(id), window, cx).is_none() {
            return;
        }
        let Some(background) = &mut self.background else { return };
        background.own.retain(|(own, _)| *own != id);
        background.tiles.update(cx, |tiles, cx| tiles.remove(&Backdrop::Own(id).key(), cx));
        cx.notify();
    }
}
