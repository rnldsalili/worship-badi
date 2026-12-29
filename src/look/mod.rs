//! How the app's own windows look: a softened picture under a wash of one colour, with see-through panels on it.
//! Nothing here reaches an output, the stage display, a phone, print or a slide's preview.
pub mod dialog;
pub mod double_click;
pub mod notice;
pub mod palette;
pub mod parts;
pub mod picture;

use crate::db::Db;
use crate::library::{Library, OperatorWindow};
use gpui_kit::component::{Theme as UiTheme, ThemeMode, ThemeRegistry};
use gpui_kit::*;
use image::RgbImage;
pub use palette::{Palette, Tone};
use std::borrow::Cow;
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

/// Manrope under a name of its own, so that no slide in an installed Manrope is ever drawn with this one.
pub const FONT: &str = "Worship Badi UI";

/// One file a weight: macOS and Linux load a variable font at one weight only. A request for 400 gets the 500.
const FONTS: [&[u8]; 4] = [
    include_bytes!("../../assets/font/Medium.ttf"),
    include_bytes!("../../assets/font/SemiBold.ttf"),
    include_bytes!("../../assets/font/Bold.ttf"),
    include_bytes!("../../assets/font/ExtraBold.ttf"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preset {
    #[default]
    Indigo,
    Dusk,
    Mist,
    Sea,
    Night,
    Rose,
    Ember,
    Graphite,
}

impl Preset {
    pub const ALL: [Preset; 8] = [
        Preset::Indigo, Preset::Dusk, Preset::Mist, Preset::Sea, Preset::Night, Preset::Rose, Preset::Ember, Preset::Graphite,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Preset::Indigo => "indigo",
            Preset::Dusk => "dusk",
            Preset::Mist => "mist",
            Preset::Sea => "sea",
            Preset::Night => "night",
            Preset::Rose => "rose",
            Preset::Ember => "ember",
            Preset::Graphite => "graphite",
        }
    }

    pub fn label(self) -> Cow<'static, str> {
        match self {
            Preset::Indigo => t!("Indigo"),
            Preset::Dusk => t!("Dusk"),
            Preset::Mist => t!("Mist"),
            Preset::Sea => t!("Sea"),
            Preset::Night => t!("Night"),
            Preset::Rose => t!("Rose"),
            Preset::Ember => t!("Ember"),
            Preset::Graphite => t!("Graphite"),
        }
    }

    pub fn jpeg(self) -> &'static [u8] {
        match self {
            Preset::Indigo => include_bytes!("../../assets/backdrops/indigo.jpg"),
            Preset::Dusk => include_bytes!("../../assets/backdrops/dusk.jpg"),
            Preset::Mist => include_bytes!("../../assets/backdrops/mist.jpg"),
            Preset::Sea => include_bytes!("../../assets/backdrops/sea.jpg"),
            Preset::Night => include_bytes!("../../assets/backdrops/night.jpg"),
            Preset::Rose => include_bytes!("../../assets/backdrops/rose.jpg"),
            Preset::Ember => include_bytes!("../../assets/backdrops/ember.jpg"),
            Preset::Graphite => include_bytes!("../../assets/backdrops/graphite.jpg"),
        }
    }

    /// The one this file is a copy of, whatever its name. Reads the file.
    pub fn in_file(file: &Path) -> Option<Preset> {
        Preset::ALL.into_iter().find(|preset| crate::db::holds(file, preset.jpeg()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backdrop {
    Preset(Preset),
    Own(i64),
}

impl Default for Backdrop {
    fn default() -> Self {
        Backdrop::Preset(Preset::default())
    }
}

impl Backdrop {
    fn parse(value: Option<&str>) -> Backdrop {
        let Some(value) = value else { return Backdrop::default() };
        match value.strip_prefix("own:") {
            Some(id) => id.parse().map_or_else(|_| Backdrop::default(), Backdrop::Own),
            None => Preset::ALL.into_iter().find(|p| p.key() == value).map_or_else(Backdrop::default, Backdrop::Preset),
        }
    }

    pub fn key(self) -> String {
        match self {
            Backdrop::Preset(preset) => preset.key().into(),
            Backdrop::Own(id) => format!("own:{id}"),
        }
    }
}

impl Tone {
    pub const ALL: [Tone; 3] = [Tone::Soft, Tone::Muted, Tone::Neutral];

    fn parse(value: Option<&str>) -> Tone {
        Tone::ALL.into_iter().find(|t| Some(t.key()) == value).unwrap_or_default()
    }

    pub fn key(self) -> &'static str {
        match self {
            Tone::Soft => "soft",
            Tone::Muted => "muted",
            Tone::Neutral => "neutral",
        }
    }

    pub fn label(self) -> Cow<'static, str> {
        match self {
            Tone::Soft => t!("Soft"),
            Tone::Muted => t!("Muted"),
            Tone::Neutral => t!("Neutral"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub backdrop: Backdrop,
    pub tone: Tone,
    /// 0 to 100.
    pub blur: u8,
}

impl Default for Look {
    fn default() -> Self {
        Look { backdrop: Backdrop::default(), tone: Tone::default(), blur: 80 }
    }
}

impl Look {
    pub fn load(db: &Db) -> Look {
        let setting = |key| db.setting(key).ok().flatten();
        Look {
            backdrop: Backdrop::parse(setting("window_background").as_deref()),
            tone: Tone::parse(setting("window_tone").as_deref()),
            blur: setting("window_blur").and_then(|v| v.parse().ok()).filter(|b| *b <= 100).unwrap_or(Look::default().blur),
        }
    }

    pub fn save(self, db: &Db) -> anyhow::Result<()> {
        db.set_setting("window_background", &self.backdrop.key())?;
        db.set_setting("window_tone", self.tone.key())?;
        db.set_setting("window_blur", &self.blur.to_string())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Wanted {
    dark: bool,
    look: Look,
    solid: bool,
}

impl Wanted {
    fn new(dark: bool, look: Look) -> Self {
        Wanted { dark, look, solid: wants_solid() }
    }

    fn palette(self) -> &'static Palette {
        if self.solid { Palette::solid(self.dark, self.look.tone) } else { Palette::of(self.dark, self.look.tone) }
    }
}

/// A driven app doesn't look as its computer's owner has set the system.
fn wants_solid() -> bool {
    if crate::qa::on() { QA_SOLID.load(Ordering::Relaxed) } else { crate::platform::wants_solid() }
}

static QA_SOLID: AtomicBool = AtomicBool::new(false);

pub fn qa_solid(on: bool, cx: &mut App) {
    QA_SOLID.store(on, Ordering::Relaxed);
    follow_system(cx);
}

/// Asks the system again what `Wanted::solid` holds.
pub fn follow_system(cx: &mut App) {
    change(wants_dark(cx), look(cx), cx);
}

struct Made {
    of: Wanted,
    baked: picture::Baked,
}

struct Shown {
    wanted: Wanted,
    /// What the windows are drawn with now: `wanted` once its picture is ready.
    palette: &'static Palette,
    picture: Option<Arc<RenderImage>>,
    wash: f32,
    making: bool,
    first: Option<mpsc::Receiver<Made>>,
}

impl Global for Shown {}

pub fn palette(cx: &App) -> &'static Palette {
    // Without a library no look is loaded: the kit's mode follows the system.
    let dark = || cx.try_global::<UiTheme>().is_none_or(|theme| theme.mode.is_dark());
    cx.try_global::<Shown>().map_or_else(|| Palette::of(dark(), Tone::Soft), |s| s.palette)
}

/// Quiet words; `strong` on a selected, live or cued row, where a warning is drawn in it too.
pub fn secondary(strong: bool, cx: &App) -> Hsla {
    let palette = palette(cx);
    if strong { palette.on_selection.into() } else { palette.secondary.into() }
}

/// How much of the picture the wash covers, for the QA state; 0 with no picture yet.
pub fn wash(cx: &App) -> f32 {
    cx.try_global::<Shown>().map_or(0., |s| s.wash)
}

pub fn settled(cx: &App) -> bool {
    cx.try_global::<Shown>().is_some_and(|s| !s.making && s.picture.is_some())
}

/// `gpui_kit::init`, with a monospace font named, which nothing here draws in. Else the kit makes sure of its own by asking
/// for a font no system has, and for each of the four names GPUI then tries Windows looks through all its fonts anew.
pub fn init_kit(cx: &mut App) {
    let mut theme = UiTheme::default();
    theme.mono_font_family = FONT.into();
    cx.set_global(theme);
    gpui_kit::init(cx);
    let themes = ThemeRegistry::global(cx);
    let (light, dark) = (themes.default_light_theme().clone(), themes.default_dark_theme().clone());
    let theme = UiTheme::global_mut(cx);
    (theme.light_theme, theme.dark_theme) = (light, dark);
}

pub fn add_fonts(cx: &App) {
    if let Err(e) = cx.text_system().add_fonts(FONTS.map(Cow::Borrowed).to_vec()) {
        log::error!("can't load the app's font: {e:#}");
    }
}

/// The launch's picture, read on a thread of its own while GPUI and the graphics driver start: the first frame waits
/// for it.
pub struct FirstPicture {
    look: Look,
    picture: std::thread::JoinHandle<RgbImage>,
}

impl FirstPicture {
    pub fn read(db: &Db) -> Self {
        let look = Look::load(db);
        let jpeg = source(look.backdrop, db);
        FirstPicture { look, picture: std::thread::spawn(move || decode(&jpeg)) }
    }
}

/// Before any window: sets the colours and starts on softening the picture, which `first_picture` puts up.
pub fn init(dark: bool, first: FirstPicture, cx: &mut App) {
    add_fonts(cx);
    let FirstPicture { look, picture } = first;
    let wanted = Wanted::new(dark, look);
    let (made, first) = mpsc::channel();
    // Not GPUI's executor: the main thread waits for this one.
    std::thread::spawn(move || _ = made.send(make(wanted, &picture.join().unwrap_or_default())));
    cx.set_global(Shown {
        wanted,
        palette: wanted.palette(),
        picture: None,
        wash: 0.,
        making: true,
        first: Some(first),
    });
    paint(cx);
}

/// Waits for the launch's picture so the first frame has it: it is made while the window opens.
pub fn first_picture(cx: &mut App) {
    let Some(first) = cx.global_mut::<Shown>().first.take() else { return };
    match first.recv_timeout(Duration::from_millis(500)) {
        Ok(made) => land(made, cx),
        Err(_) => cx
            .spawn(async move |cx| {
                let made = cx.background_spawn(async move { first.recv() }).await;
                cx.update(|cx| match made {
                    Ok(made) => land(made, cx),
                    Err(_) => cx.global_mut::<Shown>().making = false,
                })
            })
            .detach(),
    }
}

/// The windows change once the new picture is ready, colours and picture together.
pub fn change(dark: bool, look: Look, cx: &mut App) {
    if !cx.has_global::<Shown>() {
        return;
    }
    let shown = cx.global_mut::<Shown>();
    let wanted = Wanted::new(dark, look);
    if shown.wanted == wanted {
        return;
    }
    shown.wanted = wanted;
    if !shown.making {
        start(cx);
    }
}

pub fn look(cx: &App) -> Look {
    cx.try_global::<Shown>().map_or_else(Look::default, |s| s.wanted.look)
}

pub fn wants_dark(cx: &App) -> bool {
    cx.try_global::<Shown>().is_none_or(|s| s.wanted.dark)
}

/// One at a time, always for the newest wish: a dragged slider asks far more often than a picture takes.
fn start(cx: &mut App) {
    let db = cx.global::<Library>().db.clone();
    let shown = cx.global_mut::<Shown>();
    shown.making = true;
    let wanted = shown.wanted;
    let jpeg = source(wanted.look.backdrop, &db);
    cx.spawn(async move |cx| {
        let made = cx.background_spawn(async move { make(wanted, &decode(&jpeg)) }).await;
        cx.update(|cx| land(made, cx));
    })
    .detach();
}

fn land(made: Made, cx: &mut App) {
    let shown = cx.global_mut::<Shown>();
    shown.making = false;
    let recoloured = !std::ptr::eq(shown.palette, made.of.palette());
    (shown.palette, shown.wash) = (made.of.palette(), made.baked.wash);
    let old = shown.picture.replace(made.baked.image());
    let newer = shown.wanted != made.of;
    match recoloured {
        true => paint(cx),
        // The kit's theme redraws every window, the outputs too.
        false => {
            let operator = cx.try_global::<OperatorWindow>().map(|window| window.0);
            for window in operator.into_iter().chain(crate::settings::window(cx)) {
                _ = window.update(cx, |_, window, _| window.refresh());
            }
        }
    }
    if let Some(old) = old {
        cx.drop_image(old, None);
    }
    if newer {
        start(cx);
    }
}

fn source(backdrop: Backdrop, db: &Db) -> Cow<'static, [u8]> {
    match backdrop {
        Backdrop::Preset(preset) => preset.jpeg().into(),
        Backdrop::Own(id) => match db.window_picture(id) {
            Ok(Some(jpeg)) => jpeg.into(),
            missing => {
                log::error!("can't read the background picture {id}: {:?}", missing.err());
                Preset::default().jpeg().into()
            }
        },
    }
}

fn decode(jpeg: &[u8]) -> RgbImage {
    picture::decode(jpeg).unwrap_or_else(|e| {
        log::error!("{e:#}");
        picture::decode(Preset::default().jpeg()).unwrap_or_default()
    })
}

fn make(of: Wanted, picture: &RgbImage) -> Made {
    Made { of, baked: picture::bake(picture, of.look.blur, of.palette()) }
}

fn paint(cx: &mut App) {
    let palette = palette(cx);
    UiTheme::change(if palette.dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
    UiTheme::update(cx, |theme| palette.paint(theme));
}

pub fn backdrop(cx: &App) -> impl IntoElement + use<> {
    let (wash, picture) = (palette(cx).wash, cx.try_global::<Shown>().and_then(|s| s.picture.clone()));
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let Some(picture) = picture else { return window.paint_quad(fill(bounds, wash)) };
            let filled = ObjectFit::Cover.get_bounds(bounds, picture.size(0));
            if let Err(e) = window.paint_image(bounds, filled, Corners::default(), picture, 0, false) {
                log::error!("can't draw the window background: {e:#}");
            }
        },
    )
    .absolute()
    .inset_0()
}

/// Over both edges of the parent, a scrolled view, whose whole list lies at `list`: the backdrop again, stronger towards
/// the edge, while there is more behind it.
pub fn fades(height: Pixels, list: Rc<Cell<Bounds<Pixels>>>, cx: &App) -> [Canvas<()>; 2] {
    [false, true].map(|top| fade(height, top, list.clone(), cx))
}

fn fade(height: Pixels, top: bool, list: Rc<Cell<Bounds<Pixels>>>, cx: &App) -> Canvas<()> {
    /// The picture's colours hardly change over so little of it.
    const STEP: Pixels = px(8.);
    let (wash, picture) = (palette(cx).wash, cx.try_global::<Shown>().and_then(|s| s.picture.clone()));
    let over = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            // Tab brings a control only just into view: the fade would lie over it.
            let more = match top {
                true => list.get().top() < bounds.top() - px(1.),
                false => list.get().bottom() > bounds.bottom() + px(1.),
            };
            if !more || window.last_input_was_keyboard() {
                return;
            }
            let view = Bounds { origin: Point::default(), size: window.viewport_size() };
            let mut x = bounds.left();
            while x < bounds.right() {
                let part = Bounds::from_corners(point(x, bounds.top()), point((x + STEP).min(bounds.right()), bounds.bottom()));
                let under = picture.as_ref().and_then(|picture| pixel(picture, view, part.center()));
                let [r, g, b] = under.unwrap_or([wash.r, wash.g, wash.b]);
                let stop = |a: f32, at: f32| linear_color_stop(Rgba { r, g, b, a }, at);
                window.paint_quad(fill(part, linear_gradient(if top { 0. } else { 180. }, stop(0., 0.), stop(1., 1.))));
                x += STEP;
            }
        },
    )
    .absolute()
    .left_0()
    .right_0()
    .h(height);
    if top { over.top_0() } else { over.bottom_0() }
}

/// Over something square: what is behind it, the backdrop under `sheet`, outside corners of this radius.
pub fn round_corners(radius: Pixels, sheet: Rgba, cx: &App) -> impl IntoElement + use<> {
    let (palette, picture) = (palette(cx), cx.try_global::<Shown>().and_then(|s| s.picture.clone()));
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let view = Bounds { origin: Point::default(), size: window.viewport_size() };
            for (corner, x, y) in [
                (bounds.origin, 1., 1.),
                (bounds.top_right(), -1., 1.),
                (bounds.bottom_right(), -1., -1.),
                (bounds.bottom_left(), 1., -1.),
            ] {
                let mut path = PathBuilder::fill();
                path.move_to(corner);
                path.line_to(corner + point(radius * x, px(0.)));
                path.arc_to(point(radius, radius), px(0.), false, x * y < 0., corner + point(px(0.), radius * y));
                path.close();
                let under = picture.as_ref().and_then(|picture| pixel(picture, view, corner)).unwrap_or([
                    palette.wash.r,
                    palette.wash.g,
                    palette.wash.b,
                ]);
                let [r, g, b] = palette::over(under, sheet);
                match path.build() {
                    Ok(path) => window.paint_path(path, Rgba { r, g, b, a: 1. }),
                    Err(e) => log::error!("can't round a preview's corner: {e}"),
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

/// The backdrop's colour at `at`, where `backdrop` draws it over `view`.
fn pixel(picture: &RenderImage, view: Bounds<Pixels>, at: Point<Pixels>) -> Option<palette::Channels> {
    let (size, drawn) = (picture.size(0), ObjectFit::Cover.get_bounds(view, picture.size(0)));
    let place = |at: Pixels, from: Pixels, length: Pixels, pixels: DevicePixels| {
        ((at - from) / length * i32::from(pixels) as f32).clamp(0., i32::from(pixels) as f32 - 1.) as usize
    };
    let x = place(at.x, drawn.origin.x, drawn.size.width, size.width);
    let y = place(at.y, drawn.origin.y, drawn.size.height, size.height);
    let start = (y * i32::from(size.width) as usize + x) * 4;
    let bgra = picture.as_bytes(0)?.get(start..start + 3)?;
    Some([bgra[2], bgra[1], bgra[0]].map(|v| f32::from(v) / 255.))
}

#[cfg(test)]
mod tests;
