//! How the app's own windows look: a softened picture under a wash of one colour, with see-through panels on it.
//! Nothing here reaches an output, the stage display, a phone, print or a slide's preview.
pub mod palette;
pub mod parts;
pub mod picture;

use crate::db::Db;
use crate::library::{Library, OperatorWindow};
use gpui_kit::component::{Theme as UiTheme, ThemeMode};
use gpui_kit::*;
use image::RgbImage;
pub use palette::{Palette, Tone};
use std::borrow::Cow;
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backdrop {
    Preset(Preset),
    /// A row of `window_pictures`.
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
}

/// The picture a backdrop is made from, kept so that a dragged slider doesn't decode it again.
type Source = (Backdrop, Arc<RgbImage>);

struct Made {
    of: Wanted,
    source: Source,
    baked: picture::Baked,
}

struct Shown {
    wanted: Wanted,
    /// What the windows are drawn with now: `wanted` once its picture is ready.
    dark: bool,
    tone: Tone,
    picture: Option<Arc<RenderImage>>,
    wash: f32,
    source: Option<Source>,
    making: bool,
    /// The picture of the launch.
    first: Option<mpsc::Receiver<Made>>,
}

impl Global for Shown {}

/// The colours the app's own windows are drawn with now.
pub fn palette(cx: &App) -> &'static Palette {
    cx.try_global::<Shown>().map_or(Palette::of(true, Tone::Soft), |s| Palette::of(s.dark, s.tone))
}

/// How much of the picture the wash covers, for the QA state; 0 with no picture yet.
pub fn wash(cx: &App) -> f32 {
    cx.try_global::<Shown>().map_or(0., |s| s.wash)
}

/// The look on screen, not one still being made.
pub fn settled(cx: &App) -> bool {
    cx.try_global::<Shown>().is_some_and(|s| !s.making && s.picture.is_some())
}

pub fn add_fonts(cx: &App) {
    if let Err(e) = cx.text_system().add_fonts(FONTS.map(Cow::Borrowed).to_vec()) {
        log::error!("can't load the app's font: {e:#}");
    }
}

/// Before any window: sets the colours and starts on the picture, which `first_picture` puts up.
pub fn init(dark: bool, cx: &mut App) {
    add_fonts(cx);
    let library = cx.global::<Library>().db.clone();
    let wanted = Wanted { dark, look: Look::load(&library) };
    let (made, first) = mpsc::channel();
    let work = source(wanted.look.backdrop, None, &library);
    // Not GPUI's executor: the main thread waits for this one.
    std::thread::spawn(move || _ = made.send(make(wanted, work)));
    cx.set_global(Shown {
        wanted,
        dark,
        tone: wanted.look.tone,
        picture: None,
        wash: 0.,
        source: None,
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
    let wanted = Wanted { dark, look };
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
    let work = source(wanted.look.backdrop, shown.source.as_ref(), &db);
    cx.spawn(async move |cx| {
        let made = cx.background_spawn(async move { make(wanted, work) }).await;
        cx.update(|cx| land(made, cx));
    })
    .detach();
}

fn land(made: Made, cx: &mut App) {
    let shown = cx.global_mut::<Shown>();
    shown.making = false;
    let recoloured = (shown.dark, shown.tone) != (made.of.dark, made.of.look.tone);
    (shown.dark, shown.tone, shown.wash) = (made.of.dark, made.of.look.tone, made.baked.wash);
    shown.source = Some(made.source);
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

enum Work {
    Decoded(Arc<RgbImage>),
    Encoded(Cow<'static, [u8]>),
}

fn source(backdrop: Backdrop, kept: Option<&Source>, db: &Db) -> Work {
    if let Some((_, picture)) = kept.filter(|(of, _)| *of == backdrop) {
        return Work::Decoded(picture.clone());
    }
    Work::Encoded(match backdrop {
        Backdrop::Preset(preset) => preset.jpeg().into(),
        Backdrop::Own(id) => match db.window_picture(id) {
            Ok(Some(jpeg)) => jpeg.into(),
            missing => {
                log::error!("can't read the background picture {id}: {:?}", missing.err());
                Preset::default().jpeg().into()
            }
        },
    })
}

fn make(of: Wanted, work: Work) -> Made {
    let picture = match work {
        Work::Decoded(picture) => picture,
        Work::Encoded(jpeg) => Arc::new(picture::decode(&jpeg).unwrap_or_else(|e| {
            log::error!("{e:#}");
            picture::decode(Preset::default().jpeg()).unwrap_or_default()
        })),
    };
    let baked = picture::bake(&picture, of.look.blur, Palette::of(of.dark, of.look.tone));
    Made { of, source: (of.look.backdrop, picture), baked }
}

fn paint(cx: &mut App) {
    let (palette, dark) = (palette(cx), cx.global::<Shown>().dark);
    UiTheme::change(if dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
    UiTheme::update(cx, |theme| palette.paint(theme));
}

/// The bottom layer of a window of the app's own.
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

#[cfg(test)]
mod tests;
