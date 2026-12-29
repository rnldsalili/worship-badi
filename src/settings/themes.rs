use crate::look::notice::Notice;
use super::tiles::{self, Source, Tiles};
use super::{MARGIN, PICKER_W, TITLE_H, about, library, report, scaled, scaled_px, sidebar_w, slider_least};
use crate::library::Prefs;
use crate::look::double_click::repeated;
use crate::db::DeletedTheme;
use crate::look::Preset;
use crate::look::dialog::{self, Dialog, Question, TextQuestion, ask_final};
use crate::look::parts::{
    self, OpensMenu, Tag, Type, Typed, bar_group, chip, focus_ring, icon_button, panel, picker, pill, quiet_danger, switch, tag, words,
};
use crate::output::{Live, Motion, plays_video, progress, render_rounded, render_transition, transition};
use crate::theme::{Background, CaptionPosition, HAlign, LongLines, Outline, Shadow, Theme, TransitionStyle, VAlign};
use gpui_kit::assets::IconName;
use gpui_kit::base::{Radio, RadioGroup, Tab, Tabs};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

const RADIUS: Pixels = parts::PICTURE;
/// Around a theme's picture on the page, which its card fills when the pointer is on it, and between cards.
const CARD_PAD: f32 = 8.;
const CARD_GAP: f32 = 4.;
/// A card is no narrower, unless only two fit.
const CARD_LEAST: f32 = 224.;
/// One of the nine places of the text.
const CELL: Size<Pixels> = size(px(28.), px(24.));
const LABEL_W: f32 = 132.;
const FONT_W: f32 = 150.;
/// Room for the longest names, whatever the field has.
const FONT_LIST_W: f32 = 280.;
/// The font list's entry for an empty `font_family`: the system UI font.
const SYSTEM_FONT: &str = tk!("System font");
const TABS: [&str; 5] = [tk!("Text"), tk!("Layout"), tk!("Effects"), tk!("Bible"), tk!("Background")];

const BACKGROUND_TAB: usize = 4;

/// The editor's options, beside its preview.
fn options_w(cx: &App) -> Pixels {
    px(134.) + scaled_px(270., cx)
}

fn preview_size(viewport: Size<Pixels>, cx: &App) -> Size<Pixels> {
    let wide = f32::from(viewport.width - options_w(cx)) - 3. * MARGIN - 6.;
    let w = wide.min(f32::from(viewport.height - scaled_px(170., cx) - px(TITLE_H)) * 16. / 9.).max(200.).floor();
    size(px(w), px((w * 9. / 16.).floor()))
}

/// How many themes the page has side by side, and how large each one's picture is.
fn gallery(viewport: Size<Pixels>, cx: &App) -> (u16, Size<Pixels>) {
    let wide = f32::from(viewport.width - sidebar_w(cx)) - MARGIN - 2.;
    let columns = ((wide + CARD_GAP) / (CARD_LEAST + CARD_GAP)).floor().max(2.);
    let w = ((wide + CARD_GAP) / columns - CARD_GAP - 2. * CARD_PAD).floor();
    (columns as u16, size(px(w), px((w * 9. / 16.).floor())))
}

const SAMPLES: [&str; 4] = [tk!("Song"), tk!("Bible"), tk!("Two languages"), tk!("Long line")];
const LONG_SAMPLE: usize = 3;
/// Also under *Long line*. No one line tells all three `LongLines` apart: `Automatic` breaks this one as `Big` does,
/// and keeps the other on one row as `OneRow` does.
const LONGER_SAMPLE: usize = 4;

const LONG_LINES: [(LongLines, &str, &str); 3] = [
    (LongLines::OneRow, tk!("Keep on one row"), tk!("A long line gets much smaller before it breaks into rows.")),
    (LongLines::Automatic, tk!("Automatic|long lines"), tk!("A long line gets a little smaller, then breaks into rows.")),
    (LongLines::Big, tk!("Keep text big"), tk!("A long line breaks into rows before its text gets smaller.")),
];

/// The sample that shows what `long` does, when `shown` is on now.
fn long_sample(long: LongLines, shown: usize) -> usize {
    match long {
        LongLines::OneRow => LONGER_SAMPLE,
        LongLines::Automatic if shown == LONGER_SAMPLE => LONGER_SAMPLE,
        LongLines::Automatic | LongLines::Big => LONG_SAMPLE,
    }
}

fn fonts(cx: &App) -> Vec<SharedString> {
    let mut fonts = cx.text_system().all_font_names();
    fonts.retain(|f| !f.starts_with('.') && f != crate::look::FONT);
    fonts.sort_by_key(|f| f.to_lowercase());
    fonts.dedup();
    std::iter::once(t!(SYSTEM_FONT).into()).chain(fonts.into_iter().map(SharedString::from)).collect()
}

/// Sample words stand for the user's own, so they aren't translated.
fn sample(theme: Arc<Theme>, sample: usize, big: bool) -> Live {
    if !big {
        return Live { text: "Amazing grace\nHow sweet the sound".into(), theme, ..Live::default() };
    }
    if sample == 2 {
        let m = crate::output::SECONDARY;
        let text = format!(
            "Amazing grace, how sweet the sound\n{m}Sublime gracia del Señor\nThat saved a wretch like me\n{m}Que a un infeliz salvó"
        );
        let footer = "Amazing Grace · John Newton · Public domain".into();
        return Live { text: text.into(), footer, theme, ..Live::default() };
    }
    if sample == LONG_SAMPLE {
        let text = "Jesus loves me, this I know, for the Bible tells me so".into();
        return Live { text, footer: "Jesus Loves Me · Anna B. Warner · Public domain".into(), theme, ..Live::default() };
    }
    if sample == LONGER_SAMPLE {
        let text = "Amazing grace, how sweet the sound that saved a wretch like me".into();
        return Live { text, footer: "Amazing Grace · John Newton · Public domain".into(), theme, ..Live::default() };
    }
    if sample == 1 {
        Live {
            text: "For God so loved the world, that he gave his only begotten Son, that whosoever \
                   believeth in him should not perish, but have everlasting life."
                .into(),
            caption: "John 3:16 (KJV)".into(),
            prose: true,
            theme,
            ..Live::default()
        }
    } else {
        Live {
            text: "Amazing grace, how sweet the sound\nThat saved a wretch like me\nI once was lost, but now am found\nWas blind, but now I see".into(),
            footer: "Amazing Grace · John Newton · Public domain".into(),
            theme,
            ..Live::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Knob {
    TextSize,
    LineSpacing,
    MarginX,
    MarginY,
    ShadowOpacity,
    ShadowOffset,
    ShadowBlur,
    OutlineWidth,
    CaptionSize,
    Dim,
    Transition,
    SecondarySize,
}

impl Knob {
    const ALL: [Knob; 12] = [
        Knob::TextSize,
        Knob::LineSpacing,
        Knob::MarginX,
        Knob::MarginY,
        Knob::ShadowOpacity,
        Knob::ShadowOffset,
        Knob::ShadowBlur,
        Knob::OutlineWidth,
        Knob::CaptionSize,
        Knob::Dim,
        Knob::Transition,
        Knob::SecondarySize,
    ];

    /// (min, max, step). Also the bounds `clamp` keeps saved themes in.
    fn range(self) -> (f32, f32, f32) {
        match self {
            Knob::TextSize => (2.0, 20.0, 0.1),
            Knob::LineSpacing => (0.8, 2.0, 0.05),
            Knob::MarginX | Knob::MarginY => (0.0, 25.0, 0.5),
            Knob::ShadowOpacity | Knob::Dim => (0.0, 1.0, 0.05),
            Knob::ShadowOffset => (0.0, 2.0, 0.05),
            Knob::ShadowBlur => (0.0, 3.0, 0.05),
            Knob::OutlineWidth => (0.0, 15.0, 0.5),
            Knob::CaptionSize => (1.5, 10.0, 0.1),
            Knob::Transition => (0.0, 2000.0, 50.0),
            Knob::SecondarySize => (40.0, 100.0, 5.0),
        }
    }

    fn get(self, t: &Theme) -> f32 {
        let (shadow, outline) = (t.shadow.unwrap_or_default(), t.outline.unwrap_or_default());
        match self {
            Knob::TextSize => t.max_text_size,
            Knob::LineSpacing => t.line_spacing,
            Knob::MarginX => t.margin_x,
            Knob::MarginY => t.margin_y,
            Knob::ShadowOpacity => shadow.opacity,
            Knob::ShadowOffset => shadow.offset,
            Knob::ShadowBlur => shadow.blur,
            Knob::OutlineWidth => outline.width,
            Knob::CaptionSize => t.caption_size,
            Knob::Dim => t.dim,
            Knob::Transition => t.transition_ms as f32,
            Knob::SecondarySize => t.secondary_size,
        }
    }

    fn set(self, t: &mut Theme, v: f32) {
        match self {
            Knob::TextSize => t.max_text_size = v,
            Knob::LineSpacing => t.line_spacing = v,
            Knob::MarginX => t.margin_x = v,
            Knob::MarginY => t.margin_y = v,
            Knob::ShadowOpacity => t.shadow.iter_mut().for_each(|s| s.opacity = v),
            Knob::ShadowOffset => t.shadow.iter_mut().for_each(|s| s.offset = v),
            Knob::ShadowBlur => t.shadow.iter_mut().for_each(|s| s.blur = v),
            Knob::OutlineWidth => t.outline.iter_mut().for_each(|o| o.width = v),
            Knob::CaptionSize => t.caption_size = v,
            Knob::Dim => t.dim = v,
            Knob::Transition => t.transition_ms = v.round() as u32,
            Knob::SecondarySize => t.secondary_size = v,
        }
    }

    fn format(self, v: f32) -> String {
        match self {
            Knob::LineSpacing => format!("{v:.2}×"),
            Knob::ShadowOpacity | Knob::Dim => format!("{:.0}%", v * 100.),
            Knob::Transition if v < 1.0 => t!("Cut").into_owned(),
            Knob::Transition => t!("%{seconds} s", seconds = format!("{:.2}", v / 1000.)).into_owned(),
            Knob::SecondarySize => format!("{v:.0}%"),
            _ => format!("{v:.1}%"),
        }
    }
}

/// Keeps every number in its slider's range, so a theme can't lose its text off screen.
fn clamp(t: &mut Theme) {
    for knob in Knob::ALL {
        let (lo, hi, _) = knob.range();
        let v = knob.get(t);
        let clamped = if v.is_nan() { lo } else { v.clamp(lo, hi) };
        if clamped != v {
            knob.set(t, clamped);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Paint {
    Text,
    Shadow,
    Outline,
    Caption,
    Fill,
    Secondary,
}

impl Paint {
    const ALL: [Paint; 6] = [Paint::Text, Paint::Shadow, Paint::Outline, Paint::Caption, Paint::Fill, Paint::Secondary];

    fn get(self, t: &Theme) -> u32 {
        match self {
            Paint::Text => t.text_color,
            Paint::Shadow => t.shadow.unwrap_or_default().color,
            Paint::Outline => t.outline.unwrap_or_default().color,
            Paint::Caption => t.caption_color,
            Paint::Fill => match t.background {
                Background::Color(c) => c,
                _ => 0x000000,
            },
            Paint::Secondary => t.secondary_color.unwrap_or(t.text_color),
        }
    }

    fn set(self, t: &mut Theme, c: u32) {
        match self {
            Paint::Text => t.text_color = c,
            Paint::Shadow => t.shadow.iter_mut().for_each(|s| s.color = c),
            Paint::Outline => t.outline.iter_mut().for_each(|o| o.color = c),
            Paint::Caption => t.caption_color = c,
            Paint::Fill => t.background = Background::Color(c),
            Paint::Secondary => t.secondary_color = Some(c),
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// Among the `Tiles`, where a preset has its own key.
fn tile_key(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// 0xRRGGBB, dropping alpha.
fn to_rgb(c: Hsla) -> u32 {
    let c = c.to_rgb();
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
    byte(c.r) << 16 | byte(c.g) << 8 | byte(c.b)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Media {
    Image,
    Video,
}

impl Media {
    fn extensions(self) -> &'static [&'static str] {
        match self {
            Media::Image => &["jpg", "jpeg", "png", "heic", "gif"],
            Media::Video => &["mp4", "mov", "m4v"],
        }
    }

    /// The file picker can't filter by type, so the chosen file is checked here.
    pub(super) fn accepts(self, path: &Path) -> bool {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
        self.extensions().iter().any(|x| x.eq_ignore_ascii_case(ext))
    }

    pub(super) fn wrong_type(self) -> Cow<'static, str> {
        match self {
            Media::Image => t!("Choose a JPEG, PNG, HEIC or GIF image."),
            Media::Video => t!("Choose an MP4, MOV or M4V video."),
        }
    }

    fn of(background: &Background) -> Option<(Media, &Path)> {
        match background {
            Background::Color(_) => None,
            Background::Image(p) => Some((Media::Image, p)),
            Background::Video(p) => Some((Media::Video, p)),
        }
    }

    fn background(self, path: PathBuf) -> Background {
        match self {
            Media::Image => Background::Image(path),
            Media::Video => Background::Video(path),
        }
    }
}

/// The position picker's nine boxes, row by row from the top left.
const POSITION_NAMES: [&str; 9] = [
    tk!("Top left"),
    tk!("Top centre"),
    tk!("Top right"),
    tk!("Middle left"),
    tk!("Centre"),
    tk!("Middle right"),
    tk!("Bottom left"),
    tk!("Bottom centre"),
    tk!("Bottom right"),
];
const CAPTION_POSITIONS: [(CaptionPosition, &str); 4] = [
    (CaptionPosition::BelowText, tk!("Below text")),
    (CaptionPosition::AboveText, tk!("Above text")),
    (CaptionPosition::Top, tk!("Top")),
    (CaptionPosition::Bottom, tk!("Bottom")),
];
const TRANSITION_STYLES: [(TransitionStyle, &str); 5] = [
    (TransitionStyle::Fade, tk!("Fade")),
    (TransitionStyle::Cut, tk!("Cut")),
    (TransitionStyle::Slide, tk!("Slide|transition style")),
    (TransitionStyle::Zoom, tk!("Zoom")),
    (TransitionStyle::Rise, tk!("Rise")),
];
/// How far the shadow falls from the words and how soft its edge is, as shares of the screen height.
const SHADOW_SIZES: [((f32, f32), &str); 3] =
    [((0.1, 0.), tk!("Small")), ((0.2, 0.), tk!("Medium")), ((0.4, 0.4), tk!("Large"))];
const CAPTION_ALIGNS: [(Option<HAlign>, &str); 4] = [
    (None, tk!("Like text")),
    (Some(HAlign::Left), tk!("Left")),
    (Some(HAlign::Center), tk!("Centre")),
    (Some(HAlign::Right), tk!("Right")),
];

const COLUMNS: [HAlign; 3] = [HAlign::Left, HAlign::Center, HAlign::Right];
const ROWS: [VAlign; 3] = [VAlign::Top, VAlign::Middle, VAlign::Bottom];

/// The size nearest to a shadow made before there were three.
fn shadow_size(shadow: Shadow) -> usize {
    let off = |((offset, blur), _): &((f32, f32), &str)| (offset - shadow.offset).abs() + (blur - shadow.blur).abs();
    (0..SHADOW_SIZES.len()).min_by(|a, b| off(&SHADOW_SIZES[*a]).total_cmp(&off(&SHADOW_SIZES[*b]))).unwrap_or(1)
}

fn position_cell(align: HAlign, position: VAlign) -> usize {
    let col = COLUMNS.iter().position(|a| *a == align).unwrap_or(1);
    let row = ROWS.iter().position(|p| *p == position).unwrap_or(1);
    row * 3 + col
}

fn cell_position(cell: usize) -> (HAlign, VAlign) {
    (COLUMNS[cell % 3], ROWS[(cell / 3).min(2)])
}

fn clean_name(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty()).then(|| name.chars().take(60).collect::<String>().trim_end().to_string())
}

/// One slide drawn by the real renderer, in its own view, so a playing video background
/// redraws this view (and its ancestors), not the other previews.
pub(super) struct SlidePreview {
    theme_id: Option<i64>,
    theme: Arc<Theme>,
    sample: usize,
    big: bool,
    playing: Option<Instant>,
    _prefs: Subscription,
}

impl SlidePreview {
    fn new(theme_id: Option<i64>, big: bool, cx: &mut Context<Self>) -> Self {
        let prefs = library(cx).1;
        let _prefs = cx.observe(&prefs, |this, prefs, cx| {
            let theme = Self::find(prefs.read(cx), this.theme_id);
            if theme != this.theme {
                this.theme = theme;
                cx.notify();
            }
        });
        let theme = Self::find(prefs.read(cx), theme_id);
        Self { theme_id, theme, sample: 0, big, playing: None, _prefs }
    }

    fn find(prefs: &Prefs, id: Option<i64>) -> Arc<Theme> {
        prefs.themes.iter().find(|t| Some(t.id) == id).cloned().unwrap_or_default()
    }

    fn show(&mut self, theme_id: Option<i64>, sample: usize, cx: &mut Context<Self>) {
        self.theme_id = theme_id;
        self.theme = Self::find(library(cx).1.read(cx), theme_id);
        self.sample = sample;
        cx.notify();
    }

    fn play(&mut self, cx: &mut Context<Self>) {
        self.playing = Some(Instant::now());
        cx.notify();
    }
}

impl Render for SlidePreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = if self.big { preview_size(window.viewport_size(), cx) } else { gallery(window.viewport_size(), cx).1 };
        let live = sample(self.theme.clone(), self.sample, self.big);
        if let Some(start) = self.playing {
            let t = progress(start, transition(&self.theme));
            if t < 1.0 {
                window.request_animation_frame();
                // One group for both sides, as a song's slides share, so with `one_size` the text keeps one
                // size. Only the sample is in it: it ends at the size it rests at.
                let group: Arc<[SharedString]> = [live.text.clone()].into();
                let text = "Through many dangers, toils and snares\nI have already come".into();
                let old = Live { text, group: group.clone(), ..live.clone() };
                let moving = render_transition(&old, &Live { group, ..live }, t, size, window, cx);
                return moving.child(crate::look::round_corners(RADIUS, rgba(0), cx));
            }
            self.playing = None;
        }
        let corners = plays_video(&live, Motion::Full).then(|| crate::look::round_corners(RADIUS, rgba(0), cx));
        render_rounded(&live, size, Motion::Full, RADIUS, window, cx).children(corners)
    }
}

/// What is known of the picture file a theme names.
struct Seen {
    path: PathBuf,
    found: bool,
    /// None while the file is being read.
    is: Option<Picture>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Picture {
    Included(Preset),
    Own,
}

/// Every theme, or the editor of one, which takes the whole window.
pub struct ThemesPage {
    focus: FocusHandle,
    editing: bool,
    selected: Option<i64>,
    original: Option<Theme>,
    sample: usize,
    pub(super) tab: usize,
    preview: Entity<SlidePreview>,
    thumbs: Vec<(i64, Entity<SlidePreview>)>,
    font: Entity<SelectState<SearchableVec<SharedString>>>,
    sliders: Vec<(Knob, Entity<SliderState>)>,
    colors: Vec<(Paint, Entity<ColorPickerState>)>,
    /// The file of the user's own that is being copied into the library, and its name.
    copying: Option<(Media, String)>,
    /// Counts the choices of a background: an earlier one that lands late gives way.
    choice: u32,
    tiles: Entity<Tiles>,
    /// *Image* was pressed and no picture is chosen yet: the theme is as it was.
    picking: bool,
    seen: Option<Seen>,
    /// The last picture of the user's own the theme had since it was opened, which can be chosen again, and whether its
    /// file is there.
    own: Option<(PathBuf, bool)>,
    /// The theme in the editor is on an open output.
    on_screen: bool,
    /// The places text can have, row by row.
    position: [FocusHandle; 9],
    _subscriptions: Vec<Subscription>,
}

impl ThemesPage {
    pub fn new(tiles: Entity<Tiles>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let font = cx.new(|cx| SelectState::new(SearchableVec::new(fonts(cx)), None, window, cx).searchable(true));
        let mut subscriptions = vec![
            cx.observe(&tiles, |_, _, cx| cx.notify()),
            cx.subscribe_in(&font, window, |this, _, event, window, cx| {
                if let SelectEvent::Confirm(Some(name)) = event {
                    this.set_font(name, window, cx);
                }
            }),
            // The list's first entry names the system font in the language showing.
            cx.observe_global_in::<crate::i18n::Language>(window, |this, window, cx| {
                let fonts = SearchableVec::new(fonts(cx));
                this.font.update(cx, |s, cx| s.set_items(fonts, window, cx));
                this.load_widgets(window, cx);
            }),
        ];

        let sliders: Vec<_> = Knob::ALL
            .iter()
            .map(|&knob| {
                let (min, max, step) = knob.range();
                (knob, cx.new(|_| SliderState::new().min(min).max(max).step(step)))
            })
            .collect();
        for (knob, slider) in &sliders {
            let knob = *knob;
            subscriptions.push(cx.subscribe_in(slider, window, move |this, _, event, window, cx| match event {
                SliderEvent::Change(v) => this.drag(window, cx, |t| knob.set(t, v.start())),
                SliderEvent::Release(_) => _ = report(super::write_held(cx), window, cx),
            }));
        }

        let colors: Vec<_> = Paint::ALL.iter().map(|&p| (p, cx.new(|cx| ColorPickerState::new(window, cx)))).collect();
        for (paint, picker) in &colors {
            let paint = *paint;
            subscriptions.push(cx.subscribe_in(picker, window, move |this, _, event, window, cx| {
                let ColorPickerEvent::Change(Some(color)) = event else { return };
                let rgb = to_rgb(*color);
                // Colours are saved without the kit's alpha: its slider goes back instead of seeming to do something.
                if color.a < 1. {
                    this.color_picker(paint).update(cx, |p, cx| p.set_value(Hsla { a: 1., ..*color }, window, cx));
                }
                this.drag(window, cx, |t| paint.set(t, rgb));
            }));
        }

        let prefs = library(cx).1;
        subscriptions.push(cx.observe_in(&prefs, window, |this, _, window, cx| this.prefs_changed(window, cx)));
        if let Some(operator) = super::operator(cx) {
            subscriptions.push(cx.observe(&operator, |_, _, cx| {
                // The outputs take what the operator changed after this.
                let this = cx.entity();
                cx.defer(move |cx| this.update(cx, |this, cx| this.see_screen(cx)));
            }));
        }
        let mut this = Self {
            focus: cx.focus_handle(),
            editing: false,
            selected: None,
            original: None,
            sample: 0,
            tab: 0,
            preview: cx.new(|cx| SlidePreview::new(None, true, cx)),
            thumbs: vec![],
            font,
            sliders,
            colors,
            copying: None,
            choice: 0,
            tiles,
            picking: false,
            seen: None,
            own: None,
            on_screen: false,
            position: std::array::from_fn(|_| cx.focus_handle()),
            _subscriptions: subscriptions,
        };
        this.prefs_changed(window, cx);
        this
    }

    fn see_screen(&mut self, cx: &mut Context<Self>) {
        let operator = super::operator(cx).filter(|_| self.editing);
        let shows = operator.zip(self.selected).is_some_and(|(operator, id)| operator.read(cx).shows_theme(id, cx));
        if std::mem::replace(&mut self.on_screen, shows) != shows {
            cx.notify();
        }
    }

    fn theme(&self, cx: &App) -> Option<Arc<Theme>> {
        library(cx).1.read(cx).themes.iter().find(|t| Some(t.id) == self.selected).cloned()
    }

    pub fn editing(&self) -> bool {
        self.editing
    }

    /// The editor of this theme.
    pub fn open(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.select(Some(id), window, cx);
        self.editing = self.selected == Some(id);
        self.see_screen(cx);
        // What had the keys is gone with the page it was on.
        window.focus(&self.focus, cx);
    }

    /// Back to every theme.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.editing) {
            self.picking = false;
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn select(&mut self, id: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let prefs = library(cx).1;
        let themes = &prefs.read(cx).themes;
        let theme = id.and_then(|id| themes.iter().find(|t| t.id == id)).or(themes.first()).cloned();
        self.selected = theme.as_ref().map(|t| t.id);
        if let Some(t) = theme.as_ref().filter(|_| self.sample >= LONG_SAMPLE) {
            self.sample = long_sample(t.long_lines, 0);
        }
        self.original = theme.map(|t| (*t).clone());
        (self.picking, self.seen, self.own) = (false, None, None);
        let (selected, sample) = (self.selected, self.sample);
        self.preview.update(cx, |p, cx| p.show(selected, sample, cx));
        self.load_widgets(window, cx);
        cx.notify();
    }

    fn prefs_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<i64> = library(cx).1.read(cx).themes.iter().map(|t| t.id).collect();
        self.thumbs.retain(|(id, _)| ids.contains(id));
        for id in &ids {
            if !self.thumbs.iter().any(|(t, _)| t == id) {
                let thumb = cx.new(|cx| SlidePreview::new(Some(*id), false, cx));
                self.thumbs.push((*id, thumb));
            }
        }
        if !self.selected.is_some_and(|id| ids.contains(&id)) {
            self.close(window, cx);
            self.select(None, window, cx);
        }
        cx.notify();
    }

    fn load_widgets(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.theme(cx) else { return };
        for (knob, slider) in &self.sliders {
            let v = knob.get(&t);
            slider.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        for (paint, picker) in &self.colors {
            let color = Hsla::from(rgb(paint.get(&t)));
            picker.update(cx, |p, cx| p.set_value(color, window, cx));
        }
        let family = t.font_family.trim();
        let font = SharedString::from(if family.is_empty() { t!(SYSTEM_FONT).into_owned() } else { family.to_string() });
        self.font.update(cx, |s, cx| s.set_selected_value(&font, window, cx));
    }

    /// None when it changes nothing.
    fn changed(&self, cx: &App, change: impl FnOnce(&mut Theme)) -> Option<Theme> {
        let old = self.theme(cx)?;
        let mut theme = (*old).clone();
        change(&mut theme);
        clamp(&mut theme);
        (theme != *old).then_some(theme)
    }

    fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>, change: impl FnOnce(&mut Theme)) {
        if let Some(theme) = self.changed(cx, change) {
            save(theme, window, cx);
        }
    }

    /// `Prefs` (and so every preview) follows at once, the library once the drag ends or pauses.
    fn drag(&mut self, window: &mut Window, cx: &mut Context<Self>, change: impl FnOnce(&mut Theme)) {
        if let Some(theme) = self.changed(cx, change) {
            super::hold(super::Unsaved::Theme(theme.id), window, cx);
            share(Arc::new(theme), cx);
        }
    }

    fn set_font(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let family = if name == t!(SYSTEM_FONT) { String::new() } else { name.to_string() };
        self.edit(window, cx, |t| t.font_family = family);
    }

    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>, change: impl FnOnce(&mut Theme)) {
        self.edit(window, cx, change);
        self.load_widgets(window, cx);
    }

    fn add(&mut self, theme: Theme, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = save(theme, window, cx) {
            self.open(id, window, cx);
        }
    }

    fn revert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(original) = self.original.clone() else { return };
        self.picking = false;
        let long = original.long_lines;
        save(original, window, cx);
        if self.sample >= LONG_SAMPLE {
            self.show_sample(long_sample(long, self.sample), cx);
        }
        self.load_widgets(window, cx);
    }

    fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(theme) = self.theme(cx) else { return };
        let (value, this) = (theme.name.clone(), cx.entity().downgrade());
        let question =
            TextQuestion { title: t!("Rename theme").into(), sample: SharedString::default(), value, main: t!("Rename").into() };
        dialog::ask_text(question, window, cx, move |name, window, cx| {
            let Some(name) = clean_name(&name) else { return Err(t!("A theme needs a name.").into()) };
            _ = this.update(cx, |this, cx| this.edit(window, cx, |t| t.name = name));
            Ok(())
        });
    }

    /// Asks first if the audience sees it.
    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(theme) = self.theme(cx) else { return };
        if !self.on_screen {
            return delete_theme(theme.id, window, cx);
        }
        let question = Question::new(
            t!("Delete \"%{name}\"?", name = theme.name),
            t!("It is on the screen now: the slide changes its look at once."),
            t!("Delete"),
        );
        ask_final(question, window, cx, move |window, cx| delete_theme(theme.id, window, cx));
    }

    fn set_background_kind(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.copying.is_some() {
            return;
        }
        self.choice += 1;
        let has = self.theme(cx).and_then(|t| Media::of(&t.background).map(|(kind, _)| kind));
        let picked = std::mem::replace(&mut self.picking, ix == 1 && has != Some(Media::Image));
        cx.notify();
        match ix {
            0 => {
                let fill = self.color(Paint::Fill, cx);
                self.toggle(window, cx, |t| {
                    if !matches!(t.background, Background::Color(_)) {
                        t.background = Background::Color(fill);
                    }
                });
            }
            1 => {}
            // Back from the pictures to the video it still has.
            _ if picked && has == Some(Media::Video) => {}
            _ => self.choose_media(Media::Video, window, cx),
        }
    }

    fn color(&self, paint: Paint, cx: &App) -> u32 {
        let picker = self.colors.iter().find(|(p, _)| *p == paint).map(|(_, s)| s);
        picker.and_then(|s| s.read(cx).value()).map_or(0x000000, to_rgb)
    }

    fn choose_media(&mut self, kind: Media, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("Choose").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            _ = this.update_in(cx, |this, window, cx| this.use_media(kind, &path, window, cx));
        })
        .detach();
    }

    fn use_media(&mut self, kind: Media, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if !kind.accepts(path) {
            Notice::error(kind.wrong_type()).show(window, cx);
            return;
        }
        // A video can be big.
        let (dir, src) = (library(cx).0.media_dir(), path.to_path_buf());
        if self.copying.is_some() {
            return;
        }
        self.copying = Some((kind, file_name(path)));
        self.set_media(kind, window, cx, move || Ok((crate::db::import_media(&dir, &src)?, true)));
    }

    fn use_preset(&mut self, preset: Preset, window: &mut Window, cx: &mut Context<Self>) {
        if self.copying.is_some() {
            return;
        }
        if self.theme(cx).and_then(|t| self.chosen_picture(&t)) == Some(Picture::Included(preset)) {
            self.picking = false;
            self.choice += 1;
            return cx.notify();
        }
        let dir = library(cx).0.media_dir();
        self.set_media(Media::Image, window, cx, move || {
            crate::db::keep_media(&dir, preset.key(), ".jpg", preset.jpeg())
        });
    }

    /// `copy` puts the file in the media folder, off the main thread, and says whether it is new; the Db stays on it.
    fn set_media(
        &mut self,
        kind: Media,
        window: &mut Window,
        cx: &mut Context<Self>,
        copy: impl FnOnce() -> anyhow::Result<(PathBuf, bool)> + Send + 'static,
    ) {
        let Some(id) = self.selected else { return };
        self.choice += 1;
        let choice = self.choice;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let copied = cx.background_spawn(async move { copy() }).await;
            _ = this.update_in(cx, |this, window, cx| {
                if this.choice == choice {
                    this.copying = None;
                }
                cx.notify();
                let Some((copy, new)) = report(copied, window, cx) else { return };
                if new {
                    crate::media::written(&copy, cx);
                }
                if this.choice != choice && this.selected == Some(id) {
                    return;
                }
                // To the theme it was chosen for, even if another is selected now.
                let Some(theme) = library(cx).1.read(cx).themes.iter().find(|t| t.id == id).cloned() else { return };
                save(Theme { background: kind.background(copy), ..(*theme).clone() }, window, cx);
                if this.selected == Some(id) {
                    this.picking = false;
                    if let Some(theme) = this.theme(cx) {
                        this.see_picture(&theme, cx);
                    }
                }
                this.load_widgets(window, cx);
            });
        })
        .detach();
    }

    /// The Background tab shows pictures: the theme has one, or *Image* was pressed.
    fn shows_pictures(&self, t: &Theme) -> bool {
        self.picking || matches!(t.background, Background::Image(_))
    }

    /// Whether the file is there is asked at each draw, so that one put back shows; it is read once.
    fn see_picture(&mut self, t: &Theme, cx: &mut Context<Self>) {
        if !self.shows_pictures(t) {
            return;
        }
        self.tiles.update(cx, |tiles, cx| tiles.load_presets(cx));
        let Background::Image(path) = &t.background else { return };
        let found = path.exists();
        if self.seen.as_ref().is_some_and(|seen| (&seen.path, seen.found) == (path, found)) {
            return;
        }
        self.seen = Some(Seen { path: path.clone(), found, is: (!found).then_some(Picture::Own) });
        if !found {
            self.own = Some((path.clone(), false));
            self.tiles.update(cx, |tiles, cx| tiles.remove(&tile_key(path), cx));
            return;
        }
        let path = path.clone();
        cx.spawn(async move |this, cx| {
            let read = path.clone();
            let preset = cx.background_spawn(async move { Preset::in_file(&read) }).await;
            _ = this.update(cx, |this, cx| {
                let Some(seen) = this.seen.as_mut().filter(|seen| seen.found && seen.path == path) else { return };
                seen.is = Some(preset.map_or(Picture::Own, Picture::Included));
                match preset {
                    Some(_) => _ = this.own.take_if(|(own, _)| *own == path),
                    None => {
                        this.tiles.update(cx, |tiles, cx| tiles.load(tile_key(&path), || Source::File(path.clone()), cx));
                        this.own = Some((path, true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn chosen_picture(&self, t: &Theme) -> Option<Picture> {
        let Background::Image(path) = &t.background else { return None };
        self.seen.as_ref().filter(|seen| seen.path == *path)?.is
    }

    /// The user's own picture among the tiles, and whether its file is there.
    fn own_picture(&self, t: &Theme) -> Option<(&Path, bool)> {
        let (own, found) = self.own.as_ref()?;
        (*found || self.chosen_picture(t) == Some(Picture::Own)).then_some((own, *found))
    }

    fn render_pictures(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let wide = options_w(cx) - px(2. * 20. + 2.);
        let columns = tiles::columns(wide, 92., cx);
        let height = (((wide + px(12.)) / f32::from(columns) - px(12.)) * 9. / 16.).floor();
        let chosen = self.chosen_picture(t);
        let shown = |key: &str| self.tiles.read(cx).get(key);
        let mut pictures = vec![];
        for preset in Preset::ALL {
            let name = SharedString::from(preset.label());
            let id = ("theme-picture", preset as usize);
            let tile = tiles::button(id, name.clone(), shown(preset.key()), height, chosen == Some(Picture::Included(preset)), cx)
                .disabled(self.copying.is_some())
                .on_click(cx.listener(move |this, _, window, cx| this.use_preset(preset, window, cx)));
            pictures.push(tiles::named(tile, name));
        }
        if let Some((path, found)) = self.own_picture(t) {
            let name = file_name(path);
            let name = SharedString::from(if found { name } else { t!("%{name} (missing)", name = name).into_owned() });
            let own = path.to_path_buf();
            let tile = tiles::button("theme-own-picture", name.clone(), shown(&tile_key(path)), height, chosen == Some(Picture::Own), cx)
                .tooltip(name.clone())
                .disabled(self.copying.is_some())
                .on_click(cx.listener(move |this, _, window, cx| this.use_own_again(own.clone(), window, cx)));
            // All of a missing one's name, on more lines if need be: "(missing)" is its end.
            pictures.push(if found { tiles::named(tile, name) } else { tiles::named_in_full(tile, name) });
        }
        let adding = matches!(self.copying, Some((Media::Image, _)));
        let add = tiles::add_button("add-theme-picture", height, adding, cx)
            .on_click(cx.listener(|this, _, window, cx| this.choose_media(Media::Image, window, cx)));
        pictures.push(tiles::named(add, if adding { t!("Copying…") } else { t!("Add…") }));
        let grid = tiles::grid("theme-pictures", t!("Image"), columns).children(pictures);
        super::in_card(div().px_5().py_4().child(grid)).into_any_element()
    }

    fn use_own_again(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.copying.is_none() {
            self.picking = false;
            self.choice += 1;
            // Deleted since it was last chosen: it is not offered any more.
            if !path.exists() {
                self.own = None;
                return cx.notify();
            }
            self.toggle(window, cx, |t| t.background = Background::Image(path));
            if let Some(theme) = self.theme(cx) {
                self.see_picture(&theme, cx);
            }
            cx.notify();
        }
    }

    pub fn qa_background(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<()> {
        self.theme(cx).filter(|_| self.editing)?;
        let preset = Preset::ALL.into_iter().find(|preset| preset.key() == value);
        match (value, preset) {
            ("colour", _) => self.set_background_kind(0, window, cx),
            ("image", _) => self.set_background_kind(1, window, cx),
            ("own", _) => self.use_own_again(self.own.clone()?.0, window, cx),
            (_, Some(preset)) => self.use_preset(preset, window, cx),
            (file, None) => self.use_media(Media::Image, Path::new(file), window, cx),
        }
        Some(())
    }

    /// The tiles by name and the one that is chosen, while the editor's Background tab shows pictures.
    pub fn qa_pictures(&self, cx: &App) -> Option<(Vec<String>, Option<String>)> {
        let t = self.theme(cx).filter(|t| self.editing && self.tab == BACKGROUND_TAB && self.shows_pictures(t))?;
        let own = self.own_picture(&t).map(|(path, found)| format!("{}{}", file_name(path), if found { "" } else { " (missing)" }));
        let chosen = self.chosen_picture(&t).and_then(|picture| match picture {
            Picture::Included(preset) => Some(preset.key().into()),
            Picture::Own => own.clone(),
        });
        Some((Preset::ALL.map(|preset| preset.key().into()).into_iter().chain(own).collect(), chosen))
    }

    fn slider(&self, knob: Knob) -> &Entity<SliderState> {
        &self.sliders.iter().find(|(k, _)| *k == knob).expect("a slider per knob").1
    }

    fn slider_row(&self, knob: Knob, label: impl Into<SharedString>, t: &Theme, least: Pixels) -> AnyElement {
        let label = label.into();
        let slider = parts::slider(self.slider(knob), label.clone(), knob.format(knob.get(t)), false);
        filled_row(label, least, slider.w_full()).into_any_element()
    }

    fn color_picker(&self, paint: Paint) -> &Entity<ColorPickerState> {
        &self.colors.iter().find(|(p, _)| *p == paint).expect("a picker per paint").1
    }

    fn render_gallery(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let prefs = library(cx).1.read(cx).clone();
        let (hover, line) = (cx.theme().list_hover, cx.theme().border);
        let (columns, picture) = gallery(window.viewport_size(), cx);
        let cards = prefs.themes.iter().filter_map(|t| {
            let thumb = self.thumbs.iter().find(|(id, _)| *id == t.id)?.1.clone();
            let id = t.id;
            let open = cx.listener(move |this, _: &ClickEvent, window, cx| this.open(id, window, cx));
            let drawn = div().absolute().inset_0().child(thumb.cached(StyleRefinement::default().size_full()));
            let edge = div().absolute().inset_0().rounded(RADIUS).border_1().border_color(line);
            Some(
                v_flex()
                    .id(("theme-card", id as u64))
                    .min_w_0()
                    .p(px(CARD_PAD))
                    .gap_2()
                    .rounded(RADIUS + px(CARD_PAD))
                    .hover(|d| d.bg(hover))
                    .cursor_pointer()
                    .on_click(open)
                    // The keys' way to it: Enter clicks a button.
                    .child(
                        Button::new(("theme", id as u64))
                            .ghost()
                            .accessibility_label(t.name.clone())
                            .relative()
                            .w(picture.width)
                            .h(picture.height)
                            .p_0()
                            .rounded(RADIUS)
                            .child(drawn)
                            .child(edge)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.open(id, window, cx);
                            })),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .px_1()
                            .child(div().flex_1().min_w_0().typed(Type::Name).truncate().child(words(t.name.clone())))
                            .when(prefs.song_theme == Some(id), |d| d.child(tag(t!("Songs"), Tag::Quiet, cx)))
                            .when(prefs.bible_theme == Some(id), |d| d.child(tag(t!("Bible"), Tag::Quiet, cx))),
                    ),
            )
        });
        let cards = cards.collect::<Vec<_>>();
        let cards = div().grid().grid_cols(columns).gap_x(px(CARD_GAP)).gap_y_3().children(cards);
        super::scrolled("theme-cards", cards, cx)
    }

    /// In the title bar, after the page's name or instead of it.
    pub fn render_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        match self.theme(cx).filter(|_| self.editing) {
            Some(t) => self.render_editor_bar(&t, cx),
            None => self.render_new(cx),
        }
    }

    fn render_new(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        let new = pill(Button::new("new-theme"), true)
            .icon(IconName::Plus)
            .label(t!("New theme"))
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let starts: [(_, _, fn() -> Theme); 2] = [
                    (t!("Standard"), t!("New theme"), Theme::default),
                    (t!("Easy to read"), t!("Easy to read"), Theme::easy_to_read),
                ];
                starts.into_iter().fold(menu, |menu, (label, name, start)| {
                    let (this, name) = (this.clone(), name.into_owned());
                    menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        let theme = Theme { name: name.clone(), ..start() };
                        _ = this.update(cx, |this, cx| this.add(theme, window, cx));
                    }))
                })
            });
        bar_group("theme-new").child(new).into_any_element()
    }

    fn render_editor_bar(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let last = library(cx).1.read(cx).themes.len() <= 1;
        let changed = self.original.as_ref().is_some_and(|o| o != t);
        let back = pill(Button::new("themes"), true)
            .icon(IconName::ChevronLeft)
            .label(t!("Themes"))
            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)));
        let actions = bar_group("theme-actions")
            .gap_1()
            .child(
                icon_button("revert", IconName::Undo, t!("Revert"))
                    .disabled(!changed)
                    .tooltip(t!("Undo all changes since you opened this theme"))
                    .on_click(cx.listener(|this, _, window, cx| this.revert(window, cx))),
            )
            .child(
                icon_button("rename", IconName::Pencil, t!("Rename"))
                    .on_click(cx.listener(|this, _, window, cx| this.rename(window, cx))),
            )
            .child(
                icon_button("duplicate", IconName::Copy, t!("Duplicate")).on_click(cx.listener(|this, click, window, cx| {
                    // It would copy the copy, which is open by then.
                    if repeated(click) {
                        return;
                    }
                    let Some(t) = this.theme(cx) else { return };
                    let copy = Theme { id: 0, name: t!("%{name} copy", name = t.name).into(), ..(*t).clone() };
                    this.add(copy, window, cx);
                })),
            )
            .child(
                icon_button("delete", IconName::Trash, t!("Delete"))
                    .custom(quiet_danger(cx))
                    .disabled(last)
                    .tooltip(if last { t!("The last theme can't be deleted") } else { t!("Delete") })
                    .on_click(cx.listener(|this, _, window, cx| this.delete(window, cx))),
            );
        h_flex()
            .flex_1()
            .min_w_0()
            .gap(px(MARGIN))
            .child(bar_group("theme-back").child(back))
            .child(super::page_title(t.name.clone()))
            .child(actions)
            .into_any_element()
    }

    /// Under the preview: what it shows, and what the theme is used for.
    fn render_under(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let prefs = library(cx).1.read(cx).clone();
        let (id, name, quiet) = (t.id, SharedString::from(t.name.clone()), crate::look::secondary(false, cx));
        let in_use = |label: Cow<'static, str>| {
            let check = Icon::new(IconName::Check).small();
            h_flex().h(scaled(parts::NORMAL)).gap_1().typed(Type::Name).text_color(quiet).child(check).child(words(label))
        };
        let songs = pill(Button::new("song_theme"), true)
            .label(t!("Use for songs…"))
            .on_click(move |_, window, cx| ask_songs(id, name.clone(), window, cx));
        let bible = if prefs.bible_theme == Some(id) {
            in_use(t!("Used for Bible")).into_any_element()
        } else {
            pill(Button::new("bible_theme"), true)
                .label(t!("Use for Bible"))
                .on_click(move |_, window, cx| _ = use_theme("bible_theme", id, window, cx))
                .into_any_element()
        };
        let on_screen = self.on_screen.then(|| {
            crate::qa::settings_fit(|fit| fit.theme_live = true);
            div().typed(Type::Name).text_center().child(words(t!("On the screen now: changes show straight away.")))
        });
        let samples = SAMPLES.into_iter().enumerate().map(|(ix, name)| {
            wrapping_tab(("sample", ix), t!(name).into(), (ix, SAMPLES.len()), self.sample.min(LONG_SAMPLE) == ix, parts::SEGMENT, cx)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let long = this.theme(cx).map(|t| t.long_lines).unwrap_or_default();
                    this.show_sample(if ix == LONG_SAMPLE { long_sample(long, this.sample) } else { ix }, cx);
                }))
        });
        let samples = tab_group("sample", cx).children(samples.collect::<Vec<_>>());
        v_flex()
            .items_center()
            .gap_3()
            .child(div().id("samples").role(Role::Group).aria_label(t!("What the preview shows")).max_w_full().child(samples))
            .children(on_screen)
            .child(
                h_flex()
                    .flex_wrap()
                    .justify_center()
                    .gap_x_4()
                    .gap_y_1()
                    .when(prefs.song_theme == Some(id), |d| d.child(in_use(t!("Default for songs"))))
                    .child(songs)
                    .child(bible),
            )
            .into_any_element()
    }

    fn show_sample(&mut self, sample: usize, cx: &mut Context<Self>) {
        self.sample = sample;
        let selected = self.selected;
        self.preview.update(cx, |p, cx| p.show(selected, sample, cx));
        cx.notify();
    }

    fn set_long_lines(&mut self, long: LongLines, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(window, cx, |t| t.long_lines = long);
        self.show_sample(long_sample(long, self.sample), cx);
    }

    /// None: no theme is being edited.
    pub fn qa_long_lines(&mut self, long: LongLines, window: &mut Window, cx: &mut Context<Self>) -> Option<()> {
        self.theme(cx).filter(|_| self.editing)?;
        self.set_long_lines(long, window, cx);
        Some(())
    }

    fn render_long_lines(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let chosen = LONG_LINES.iter().position(|(long, ..)| *long == t.long_lines).unwrap_or(1);
        let choices = LONG_LINES.iter().enumerate().map(|(ix, &(long, label, _))| {
            wrapping_tab(("long-lines", ix), t!(label).into(), (ix, LONG_LINES.len()), ix == chosen, parts::SEGMENT, cx)
                .on_click(cx.listener(move |this, _, window, cx| this.set_long_lines(long, window, cx)))
        });
        let choices = tab_group("long-lines", cx).children(choices.collect::<Vec<_>>());
        let choices = div().id("long-lines-choices").role(Role::Group).aria_label(t!("Long lines")).max_w_full().child(choices);
        noted(row(t!("Long lines"), choices).into_any_element(), t!(LONG_LINES[chosen].2), cx)
    }

    fn render_controls(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let least = slider_least(cx);
        let slider = |knob: Knob, label: Cow<'static, str>| self.slider_row(knob, label, t, least);
        let color = |paint: Paint, label: Cow<'static, str>| {
            let picker = ColorPicker::new(self.color_picker(paint)).with_size(px(parts::SMALL)).accessibility_label(label.clone());
            row(label, picker).into_any_element()
        };
        match self.tab {
            0 => vec![
                filled_row(
                    t!("Font"),
                    scaled_px(FONT_W, cx),
                    Select::new(&self.font)
                        .menu_width(scaled(FONT_LIST_W))
                        .h(scaled(parts::NORMAL))
                        .border_1()
                        .border_color(crate::look::palette(cx).field_line)
                        .bg(crate::look::palette(cx).field)
                        .typed(Type::Name)
                        .accessibility_label(t!("Font"))
                        .search_placeholder(t!("Search fonts"))
                        .placeholder(t.font_family.clone()),
                )
                .into_any_element(),
                row(
                    t!("Style"),
                    h_flex()
                        .flex_wrap()
                        .gap_1()
                        .child(style_toggle("bold", t!("Bold"), t.bold, |t, on| t.bold = on, cx))
                        .child(style_toggle("italic", t!("Italic"), t.italic, |t, on| t.italic = on, cx))
                        .child(style_toggle("caps", t!("ALL CAPS"), t.uppercase, |t, on| t.uppercase = on, cx)),
                )
                .into_any_element(),
                color(Paint::Text, t!("Colour")),
                slider(Knob::TextSize, t!("Largest size")),
                self.render_long_lines(t, cx),
                noted(
                    switch_row("one-size", t!("One size per song"), t.one_size, |t, on| t.one_size = on, cx),
                    t!("Long slides use smaller text so everything fits. Turn on One size per song to keep the text the same size on every slide of a song."),
                    cx,
                ),
                slider(Knob::LineSpacing, t!("Line spacing")),
                about(
                    t!("These settings are for the second language shown under each line. To see it, choose Two languages under the preview."),
                    cx,
                ),
                color(Paint::Secondary, t!("Translation colour")),
                slider(Knob::SecondarySize, t!("Translation size")),
                row(
                    t!("Translation style"),
                    style_toggle("secondary-italic", t!("Italic"), t.secondary_italic, |t, on| t.secondary_italic = on, cx)
                        .accessibility_label(t!("Translation in italic")),
                )
                .into_any_element(),
            ],
            1 => vec![
                row(t!("Position"), self.render_position_picker(t, cx)).into_any_element(),
                slider(Knob::MarginX, t!("Side margins")),
                slider(Knob::MarginY, t!("Top and bottom margins")),
            ],
            2 => {
                let mut rows = vec![switch_row("shadow", t!("Shadow"), t.shadow.is_some(), |t, on| {
                    t.shadow = on.then(Shadow::default)
                }, cx)];
                if let Some(shadow) = t.shadow {
                    let size = choice(
                        "shadow-size",
                        t!("Shadow size"),
                        shadow_size(shadow),
                        SHADOW_SIZES.map(|(_, label)| label).to_vec(),
                        |t, ix| t.shadow.iter_mut().for_each(|s| (s.offset, s.blur) = SHADOW_SIZES[ix].0),
                        cx,
                    );
                    rows.extend([
                        color(Paint::Shadow, t!("Shadow colour")),
                        slider(Knob::ShadowOpacity, t!("Opacity")),
                        row(t!("Shadow size"), size).into_any_element(),
                    ]);
                }
                rows.push(switch_row("outline", t!("Outline"), t.outline.is_some(), |t, on| {
                    t.outline = on.then(Outline::default)
                }, cx));
                if t.outline.is_some() {
                    rows.extend([color(Paint::Outline, t!("Outline colour")), slider(Knob::OutlineWidth, t!("Outline width"))]);
                }
                let style = t.transition_style;
                let preview = pill(Button::new("preview-transition"), true)
                    .label(t!("Preview"))
                    .tooltip(t!("Play the transition on the preview"))
                    .on_click(cx.listener(|this, _, _, cx| this.preview.update(cx, |p, cx| p.play(cx))));
                rows.push(noted(
                    row(
                        t!("Transition"),
                        h_flex()
                            .flex_wrap()
                            .justify_end()
                            .gap_2()
                            .child(
                                choice(
                                    "transition-style",
                                    t!("Transition"),
                                    TRANSITION_STYLES.iter().position(|(s, _)| *s == style).unwrap_or(0),
                                    TRANSITION_STYLES.map(|(_, label)| label).to_vec(),
                                    |t, ix| t.transition_style = TRANSITION_STYLES[ix].0,
                                    cx,
                                ),
                            )
                            .child(preview),
                    )
                    .into_any_element(),
                    t!(crate::platform::TRANSITION_NOTE),
                    cx,
                ));
                // Cut has no length.
                if style != TransitionStyle::Cut {
                    rows.push(slider(Knob::Transition, t!("Transition time")));
                }
                rows
            }
            3 => vec![
                about(t!("The reference shown with a Bible passage: next to the text, or at the top or bottom of the screen."), cx),
                row(
                    t!("Position"),
                    choice(
                        "caption-position",
                        t!("Position"),
                        CAPTION_POSITIONS.iter().position(|(p, _)| *p == t.caption_position).unwrap_or(0),
                        CAPTION_POSITIONS.map(|(_, label)| label).to_vec(),
                        |t, ix| t.caption_position = CAPTION_POSITIONS[ix].0,
                        cx,
                    ),
                )
                .into_any_element(),
                row(
                    t!("Alignment"),
                    choice(
                        "caption-align",
                        t!("Alignment"),
                        CAPTION_ALIGNS.iter().position(|(a, _)| *a == t.caption_align).unwrap_or(0),
                        CAPTION_ALIGNS.map(|(_, label)| label).to_vec(),
                        |t, ix| t.caption_align = CAPTION_ALIGNS[ix].0,
                        cx,
                    ),
                )
                .into_any_element(),
                color(Paint::Caption, t!("Colour")),
                slider(Knob::CaptionSize, t!("Size")),
            ],
            _ => {
                let media = Media::of(&t.background);
                let kind = match media {
                    _ if self.shows_pictures(t) => 1,
                    Some((Media::Video, _)) => 2,
                    _ => 0,
                };
                let plays = crate::platform::video_plays();
                let kinds = [t!("Colour"), t!("Image"), t!("Video")].into_iter().enumerate().map(|(ix, label)| {
                    let missing = ix == 2 && !plays;
                    let tab = wrapping_tab(("background-kind", ix), label.into(), (ix, 3), kind == ix, parts::SEGMENT, cx).disabled(missing);
                    if missing {
                        let tip = crate::platform::video_missing().unwrap_or_else(|| t!("Videos can't play on this system yet.").into());
                        let tip = SharedString::from(tip);
                        return tab.opacity(0.5).tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx));
                    }
                    tab.on_click(cx.listener(move |this, _, window, cx| this.set_background_kind(ix, window, cx)))
                });
                let kinds = kinds.collect::<Vec<_>>();
                let tabs = tab_group("background-kind", cx).children(kinds);
                let mut rows = vec![row(t!("Background"), tabs).into_any_element()];
                let file_row = |name: String, button: Button| {
                    row(
                        t!("File"),
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            // All of it, on more lines if need be: "(missing)" is its end.
                            .child(div().max_w_full().typed(Type::Body).child(name))
                            .child(pill(button, true).flex_none()),
                    )
                    .into_any_element()
                };
                match media {
                    _ if let Some((Media::Video, name)) = self.copying.clone() => {
                        let button = Button::new("choose-media").label(t!("Copying…")).loading(true).disabled(true);
                        rows.push(file_row(name, button));
                    }
                    _ if self.shows_pictures(t) => {
                        rows.push(self.render_pictures(t, cx));
                        if !self.picking {
                            rows.push(slider(Knob::Dim, t!("Darken background")));
                        }
                    }
                    Some((kind, path)) => {
                        let name = file_name(path);
                        let name = if path.exists() { name } else { t!("%{name} (missing)", name = name).into_owned() };
                        let button = Button::new("choose-media")
                            .label(t!("Choose…"))
                            .on_click(cx.listener(move |this, _, window, cx| this.choose_media(kind, window, cx)));
                        rows.push(file_row(name, button));
                        rows.push(slider(Knob::Dim, t!("Darken background")));
                    }
                    None => rows.push(color(Paint::Fill, t!("Colour"))),
                }
                rows
            }
        }
    }

    fn render_position_picker(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let current = position_cell(t.align, t.position);
        let (p, theme) = (crate::look::palette(cx), cx.theme().clone());
        let cells = (0..9).map(|cell| {
            let (on, focus) = (cell == current, &self.position[cell]);
            let edge = if on { theme.primary } else { p.field_line.into() };
            Radio::new(("position", cell))
                .track_focus(focus)
                .checked(on)
                .accessibility_label(t!(POSITION_NAMES[cell]))
                .set_position(cell + 1, 9)
                .w(CELL.width)
                .h(CELL.height)
                .rounded(parts::TIGHT)
                .border_1()
                .border_color(edge)
                .bg(if on { theme.primary } else { p.field.into() })
                .cursor_pointer()
                .when(!on, |d| d.hover(|d| d.bg(p.hover)))
                .focus_visible(|d| d.shadow(vec![focus_ring(px(3.), cx)]))
                .on_change({
                    let place = cx.listener(move |this, _: &ClickEvent, window, cx| this.place_text(cell, window, cx));
                    move |_, click, window, cx| place(click, window, cx)
                })
        });
        // The group itself takes Up and Down for the cell before and the one after.
        RadioGroup::new("positions")
            .aria_label(t!("Position"))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let Some(cell) = this.position.iter().position(|cell| cell.is_focused(window)) else { return };
                let to = match event.keystroke.key.as_str() {
                    "up" => cell.checked_sub(3),
                    "down" => Some(cell + 3).filter(|cell| *cell < 9),
                    _ => return,
                };
                cx.stop_propagation();
                if let Some(to) = to {
                    window.focus(&this.position[to].clone(), cx);
                    this.place_text(to, window, cx);
                }
            }))
            .p(px(8.))
            .rounded(px(parts::RADIUS))
            .bg(p.raised)
            .w(CELL.width * 3. + px(2. * 4. + 2. * 8.))
            .flex()
            .flex_wrap()
            .gap(px(4.))
            .children(cells)
            .into_any_element()
    }

    fn place_text(&mut self, cell: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (align, position) = cell_position(cell);
        self.edit(window, cx, |t| (t.align, t.position) = (align, position));
    }
}

impl Render for ThemesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match self.theme(cx).filter(|_| self.editing) {
            Some(t) => {
                if self.tab == BACKGROUND_TAB {
                    self.see_picture(&t, cx);
                }
                self.render_editor(&t, window, cx)
            }
            None => self.render_gallery(window, cx),
        };
        div().size_full().track_focus(&self.focus).child(page)
    }
}

impl ThemesPage {
    fn render_editor(&self, t: &Theme, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let preview = preview_size(window.viewport_size(), cx);
        let line = cx.theme().border;
        let tabs = TABS.into_iter().enumerate().map(|(ix, label)| {
            wrapping_tab(("theme-tab", ix), t!(label).into(), (ix, TABS.len()), self.tab == ix, parts::FULL, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.tab = ix;
                    cx.notify();
                },
            ))
        });
        let tabs = Tabs::new("theme-tabs").flex().flex_wrap().gap_1().p_2().children(tabs.collect::<Vec<_>>());
        let shown = div()
            .relative()
            .w(preview.width)
            .h(preview.height)
            .flex_shrink_0()
            .child(self.preview.clone().cached(StyleRefinement::default().size_full()))
            .child(div().absolute().inset_0().rounded(RADIUS).border_1().border_color(line));
        let rows = self.render_controls(t, cx).into_iter().map(|row| div().border_t_1().border_color(line).child(row));
        let rows = rows.collect::<Vec<_>>();
        let options = panel(cx).flex().flex_col().flex_none().w(options_w(cx)).h_full().child(tabs).child(
            v_flex()
                .flex_1()
                .min_h_0()
                .pb_2()
                .children(rows)
                .overflow_y_scrollbar()
                .id(("theme-controls", self.tab)),
        );
        let left = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .gap(px(MARGIN))
            .child(shown)
            .child(self.render_under(t, cx).into_any_element())
            .overflow_y_scrollbar();
        h_flex().size_full().pl(px(MARGIN + 6.)).pr(px(MARGIN)).gap(px(MARGIN)).child(left).child(options).into_any_element()
    }
}

/// Choices in one box, as `wrapping_tab`s.
fn tab_group(id: &'static str, cx: &App) -> Tabs {
    Tabs::new(id).flex().flex_wrap().p(px(parts::SEGMENTS_PAD)).rounded(px(parts::RADIUS)).bg(crate::look::palette(cx).raised)
}

/// For a `Tabs` that wraps. The kit's `TabBar` is one line: in the smallest window its last tabs are out of sight.
fn wrapping_tab(
    id: (&'static str, usize),
    label: SharedString,
    (ix, of): (usize, usize),
    open: bool,
    radius: Pixels,
    cx: &App,
) -> Tab {
    let (theme, hover) = (cx.theme(), crate::look::palette(cx).hover);
    Tab::new(id)
        .selected(open)
        .set_position(ix + 1, of)
        .accessibility_label(label.clone())
        .h(scaled(parts::SMALL))
        .px_2()
        .rounded(radius)
        .typed(Type::Name)
        .map(|tab| if open { tab.bg(theme.primary).text_color(theme.primary_foreground) } else { tab.hover(|tab| tab.bg(hover)) })
        .focus_visible(|tab| tab.shadow(vec![BoxShadow { inset: true, ..focus_ring(px(2.), cx) }]))
        .child(label)
}

fn use_theme(key: &str, id: i64, window: &mut Window, cx: &mut App) -> bool {
    let (db, prefs) = library(cx);
    let used = crate::library::use_theme(&db, &prefs, key, id, cx);
    report(used, window, cx).is_some()
}

/// Gives songs `ids` the theme `theme` (None = the default song theme), with *Undo*.
pub fn give_theme(ids: Vec<i64>, theme: Option<i64>, window: &mut Window, cx: &mut App) {
    let Some(before) = report(library(cx).0.songs_by_theme(&ids), window, cx) else { return };
    let Some(operator) = super::operator(cx) else { return };
    if !operator.update(cx, |operator, cx| operator.set_song_themes(&ids, theme, window, cx)) {
        return;
    }
    let done = match ids.len() {
        1 => t!("Changed the theme of 1 song"),
        count => t!("Changed the theme of %{count} songs", count = count),
    };
    Notice::undo(done, move |window, cx| {
        operator.update(cx, |operator, cx| {
            for (theme, ids) in &before {
                operator.set_song_themes(ids, *theme, window, cx);
            }
        })
    })
    .show(window, cx);
}

fn delete_theme(id: i64, window: &mut Window, cx: &mut App) {
    if report(super::write_held(cx), window, cx).is_none() {
        return;
    }
    let (db, prefs) = library(cx);
    let Some(deleted) = report(db.delete_theme(id), window, cx) else { return };
    reload(window, cx);
    let default = prefs.read(cx).themes.iter().find(|t| t.id == deleted.other).map(|t| t.name.clone()).unwrap_or_default();
    Notice::undo(deleted_text(&deleted, &default), move |window, cx| {
        if report(library(cx).0.restore_theme(&deleted), window, cx).is_some() {
            reload(window, cx);
        }
    })
    .show(window, cx);
}

/// What a theme deleted or brought back changes in the library, seen by the whole app.
fn reload(window: &mut Window, cx: &mut App) {
    let (db, prefs) = library(cx);
    if let Some(loaded) = report(Prefs::load(&db), window, cx) {
        prefs.update(cx, |p, cx| {
            *p = loaded;
            cx.notify();
        });
    }
}

/// `default`: the theme that takes its place where it was one.
fn deleted_text(deleted: &DeletedTheme, default: &str) -> String {
    let mut text = t!("Deleted \"%{name}\"", name = deleted.name).into_owned();
    let moved = match deleted.defaults.as_slice() {
        [] => None,
        ["song_theme"] => Some(t!("Songs use \"%{theme}\" now.", theme = default)),
        ["bible_theme"] => Some(t!("Bible passages use \"%{theme}\" now.", theme = default)),
        _ => Some(t!("Songs and Bible passages use \"%{theme}\" now.", theme = default)),
    };
    let back = match deleted.songs.len() {
        0 => None,
        1 => Some(t!("1 song goes back to the default song theme.")),
        count => Some(t!("%{count} songs go back to the default song theme.", count = count)),
    };
    if moved.is_some() || back.is_some() {
        text.push('.');
    }
    for sentence in moved.into_iter().chain(back) {
        text = format!("{text} {sentence}");
    }
    text
}

#[derive(Clone, Copy, PartialEq)]
enum Songs {
    /// Those without a theme of their own.
    Default,
    All,
    Tagged,
}

/// Which songs a theme is given to.
struct SongsFor {
    choices: Vec<(Songs, &'static str)>,
    chosen: usize,
    all: Vec<i64>,
    tags: Rc<[(String, Vec<i64>)]>,
    tag: usize,
}

impl SongsFor {
    fn new(is_default: bool, cx: &App) -> anyhow::Result<Self> {
        let db = library(cx).0;
        let (all, tags) = (db.song_ids()?, db.songs_by_tag()?);
        let mut choices = vec![];
        if !is_default {
            choices.push((Songs::Default, tk!("Songs without a theme")));
        }
        choices.push((Songs::All, tk!("All songs")));
        if !tags.is_empty() {
            choices.push((Songs::Tagged, tk!("With a tag")));
        }
        Ok(SongsFor { choices, chosen: 0, all, tags: tags.into(), tag: 0 })
    }

    fn songs(&self) -> Songs {
        self.choices[self.chosen].0
    }

    /// None for the default, which is no song's own.
    fn ids(&self) -> Option<&Vec<i64>> {
        match self.songs() {
            Songs::Default => None,
            Songs::All => Some(&self.all),
            Songs::Tagged => self.tags.get(self.tag).map(|(_, ids)| ids),
        }
    }
}

impl Render for SongsFor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let labels: Vec<_> = self.choices.iter().map(|(_, label)| t!(*label)).collect();
        let pick = cx.listener(|this, ix: &usize, _, cx| {
            this.chosen = *ix;
            cx.notify();
        });
        let which = parts::segmented("songs-for", t!("Which songs"), &labels, self.chosen, pick, cx);
        let tag = (self.songs() == Songs::Tagged).then(|| {
            let (this, tags, chosen) = (cx.entity().downgrade(), self.tags.clone(), self.tag);
            picker("songs-tag", t!("Tag"), tags[chosen].0.clone(), parts::NORMAL, cx).dropdown_menu(move |menu, _, _| {
                tags.iter().enumerate().fold(menu.scrollable(true), |menu, (ix, (tag, _))| {
                    let this = this.clone();
                    menu.item(PopupMenuItem::new(tag.clone()).checked(ix == chosen).on_click(move |_, _, cx| {
                        _ = this.update(cx, |this, cx| {
                            this.tag = ix;
                            cx.notify();
                        });
                    }))
                })
            })
        });
        let text = match self.ids() {
            None => t!("Every song without a theme of its own, new songs too."),
            Some(ids) => t!(
                "Songs: %{count}. It replaces the theme a song has of its own, and a song on the screen changes at once.",
                count = ids.len()
            ),
        };
        v_flex().gap_3().child(h_flex().flex_wrap().gap_2().child(which).children(tag)).child(div().typed(Type::Body).child(words(text)))
    }
}

fn ask_songs(id: i64, name: SharedString, window: &mut Window, cx: &mut App) {
    let was = library(cx).1.read(cx).song_theme;
    let Some(songs) = report(SongsFor::new(was == Some(id), cx), window, cx) else { return };
    let songs = cx.new(|_| songs);
    dialog::open(None, window, cx, move |_, cx| {
        let chosen = songs.clone();
        let use_it = move |window: &mut Window, cx: &mut App| {
            window.close_dialog(cx);
            match chosen.read(cx).ids().cloned() {
                Some(ids) => give_theme(ids, Some(id), window, cx),
                None => make_default(id, was, window, cx),
            }
        };
        Dialog::new(t!("Use \"%{name}\" for songs", name = name), songs.clone())
            .width(480.)
            .main(t!("Use theme"), use_it)
            .main_off(songs.read(cx).ids().is_some_and(Vec::is_empty))
    });
}

fn make_default(id: i64, was: Option<i64>, window: &mut Window, cx: &mut App) {
    let name = library(cx).1.read(cx).themes.iter().find(|t| t.id == id).map(|t| t.name.clone()).unwrap_or_default();
    if !use_theme("song_theme", id, window, cx) {
        return;
    }
    let done = t!("Songs use \"%{theme}\" now.", theme = name);
    match was {
        Some(was) => Notice::undo(done, move |window, cx| _ = use_theme("song_theme", was, window, cx)),
        None => Notice::success(done),
    }
    .show(window, cx);
}

/// New when its id is 0.
fn save(theme: Theme, window: &mut Window, cx: &mut App) -> Option<i64> {
    let id = report(library(cx).0.save_theme(&theme), window, cx)?;
    share(Arc::new(Theme { id, ..theme }), cx);
    Some(id)
}

fn share(theme: Arc<Theme>, cx: &mut App) {
    library(cx).1.update(cx, |p, cx| {
        match p.themes.iter_mut().find(|t| t.id == theme.id) {
            Some(t) => *t = theme,
            // New themes have the highest id, so pushing keeps `Db::themes` order.
            None => p.themes.push(theme),
        }
        cx.notify();
    });
}

fn row(label: impl Into<SharedString>, control: impl IntoElement) -> Div {
    named(label, |name| name, div().max_w_full().min_w_0(), control)
}

/// A row whose control takes all the room beside its name, which is as wide in each, or below it when that is less
/// than `least`.
fn filled_row(label: impl Into<SharedString>, least: Pixels, control: impl IntoElement) -> Div {
    named(label, |name| name.min_w(px(LABEL_W)), div().flex_grow(1.).flex_basis(least).min_w_0(), control)
}

fn named(label: impl Into<SharedString>, name: fn(Div) -> Div, place: Div, control: impl IntoElement) -> Div {
    let written = Rc::new(Cell::new(Bounds::default()));
    let drawn = written.clone();
    let name = name(div().flex_none().max_w_full().typed(Type::Name))
        .on_children_prepainted(move |words, _, _| drawn.set(words[0]))
        .child(words(label));
    let place = place.on_children_prepainted(move |control, _, _| {
        let over = written.get().intersect(&control[0]);
        if over.size.height > px(0.) {
            crate::qa::settings_fit(|fit| fit.label_over = fit.label_over.max(f32::from(over.size.width)));
        }
    });
    let row = h_flex().flex_wrap().justify_between().min_h(scaled(48.)).px_5().py_2().gap_x_3().gap_y_2();
    super::in_card(row.child(name).child(place.child(control)))
}

fn noted(row: AnyElement, note: impl Into<SharedString>, cx: &App) -> AnyElement {
    let note = div().px_5().pb_3().typed(Type::Small).text_color(crate::look::secondary(false, cx)).child(words(note));
    v_flex().child(row).child(note).into_any_element()
}

/// Narrower than a segmented control, so it fits the editor at the window's smallest in every language.
fn choice(
    id: &'static str,
    label: Cow<'static, str>,
    selected: usize,
    options: Vec<&'static str>,
    pick: fn(&mut Theme, usize),
    cx: &mut Context<ThemesPage>,
) -> impl IntoElement + use<> {
    let this = cx.entity().downgrade();
    picker(id, label, t!(options[selected]), parts::NORMAL, cx)
        .max_w(scaled(PICKER_W))
        .dropdown_menu(move |menu, _, _| {
            options.iter().enumerate().fold(menu, |menu, (ix, &name)| {
                let this = this.clone();
                menu.item(PopupMenuItem::new(t!(name)).checked(ix == selected).on_click(move |_, window, cx| {
                    _ = this.update(cx, |this, cx| this.edit(window, cx, |t| pick(t, ix)));
                }))
            })
        })
}

fn style_toggle(
    id: &'static str,
    label: impl Into<SharedString>,
    on: bool,
    set: fn(&mut Theme, bool),
    cx: &mut Context<ThemesPage>,
) -> Button {
    chip(Button::new(id), on)
        .label(label)
        .toggled(on)
        .on_click(cx.listener(move |this, _, window, cx| this.edit(window, cx, |t| set(t, !on))))
}

fn switch_row(
    id: &'static str,
    label: impl Into<SharedString>,
    on: bool,
    set: fn(&mut Theme, bool),
    cx: &mut Context<ThemesPage>,
) -> AnyElement {
    let label = label.into();
    let switch = switch(id, label.clone(), on)
        .on_click(cx.listener(move |this, on: &bool, window, cx| this.toggle(window, cx, |t| set(t, *on))));
    row(label, switch).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        Knob, LONG_SAMPLE, LONGER_SAMPLE, Media, Paint, SHADOW_SIZES, cell_position, clamp, clean_name, deleted_text, long_sample, position_cell, shadow_size, to_rgb,
    };
    use crate::db::Db;
    use crate::theme::{Background, HAlign, LongLines, Outline, Shadow, Theme, VAlign};
    use gpui_kit::{Hsla, rgb};
    use std::path::Path;

    #[test]
    fn a_choice_for_long_lines_shows_what_it_does() {
        for shown in 0..=LONGER_SAMPLE {
            assert_eq!(long_sample(LongLines::OneRow, shown), LONGER_SAMPLE);
            assert_eq!(long_sample(LongLines::Big, shown), LONG_SAMPLE);
        }
        // From either choice the line stays, so what changes is how it breaks.
        assert_eq!([LONG_SAMPLE, LONGER_SAMPLE].map(|s| long_sample(LongLines::Automatic, s)), [LONG_SAMPLE, LONGER_SAMPLE]);
    }

    #[test]
    fn clamp_keeps_numbers_in_range() {
        let mut t = Theme {
            max_text_size: 80.0,
            line_spacing: 0.1,
            margin_x: -5.0,
            margin_y: f32::NAN,
            outline: Some(Outline { width: 99.0, ..Outline::default() }),
            shadow: None,
            dim: 3.0,
            transition_ms: 9000,
            secondary_size: 5.0,
            ..Theme::default()
        };
        clamp(&mut t);
        assert_eq!(t.secondary_size, 40.0);
        assert_eq!((t.max_text_size, t.line_spacing, t.margin_x, t.margin_y), (20.0, 0.8, 0.0, 0.0));
        assert_eq!((t.outline.unwrap().width, t.dim, t.transition_ms), (15.0, 1.0, 2000));
        assert_eq!(t.shadow, None, "an effect that is off stays off");

        let default = Theme::default();
        let mut same = default.clone();
        clamp(&mut same);
        assert_eq!(same, default);
        for knob in Knob::ALL {
            let (lo, hi, step) = knob.range();
            assert!(lo < hi && step > 0.0, "{knob:?}");
        }
    }

    #[test]
    fn a_shadow_has_the_nearest_of_three_sizes() {
        assert_eq!(shadow_size(Shadow::default()), 1);
        for (ix, ((offset, blur), _)) in SHADOW_SIZES.into_iter().enumerate() {
            assert_eq!(shadow_size(Shadow { offset, blur, ..Shadow::default() }), ix);
        }
        assert_eq!(shadow_size(Shadow { offset: 0., blur: 0., ..Shadow::default() }), 0);
        assert_eq!(shadow_size(Shadow { offset: 1.5, blur: 3., ..Shadow::default() }), 2);
        assert_eq!(Knob::Transition.format(350.), "0.35 s");
    }

    #[test]
    fn deleting_a_theme_says_what_takes_its_place() {
        let db = Db::open_in_memory().unwrap();
        let id = db.save_theme(&Theme { id: 0, name: "Mine".into(), ..Theme::default() }).unwrap();
        assert_eq!(deleted_text(&db.delete_theme(id).unwrap(), "Default"), "Deleted \"Mine\"");
        let id = db.save_theme(&Theme { id: 0, name: "Mine".into(), ..Theme::default() }).unwrap();
        db.set_setting("song_theme", &id.to_string()).unwrap();
        let song = crate::db::Song { title: "A".into(), theme_id: Some(id), ..Default::default() };
        db.save_song(&song).unwrap();
        let text = "Deleted \"Mine\". Songs use \"Default\" now. 1 song goes back to the default song theme.";
        assert_eq!(deleted_text(&db.delete_theme(id).unwrap(), "Default"), text);
    }

    #[test]
    fn position_picker_maps_boxes_to_alignment() {
        assert_eq!(position_cell(HAlign::Left, VAlign::Top), 0);
        assert_eq!(position_cell(HAlign::Center, VAlign::Middle), 4);
        assert_eq!(position_cell(HAlign::Right, VAlign::Bottom), 8);
        assert_eq!(cell_position(2), (HAlign::Right, VAlign::Top));
        assert_eq!(cell_position(7), (HAlign::Center, VAlign::Bottom));
        for cell in 0..9 {
            let (h, v) = cell_position(cell);
            assert_eq!(position_cell(h, v), cell);
        }
    }

    #[test]
    fn media_files_are_checked_by_extension() {
        assert!(Media::Image.accepts(Path::new("/a/Sunrise.JPG")));
        assert!(Media::Image.accepts(Path::new("b.heic")));
        assert!(!Media::Image.accepts(Path::new("loop.mov")));
        assert!(Media::Video.accepts(Path::new("loop.M4V")));
        assert!(!Media::Video.accepts(Path::new("notes.txt")));
        assert!(!Media::Video.accepts(Path::new("mp4")));
        let video = Background::Video("/m/x.mp4".into());
        assert_eq!(Media::of(&video), Some((Media::Video, Path::new("/m/x.mp4"))));
        assert!(Media::of(&Background::Color(0)).is_none());
    }

    #[test]
    fn names_are_trimmed_and_never_empty() {
        assert_eq!(clean_name("  Youth  ").as_deref(), Some("Youth"));
        assert_eq!(clean_name(" \t "), None);
        assert_eq!(clean_name(&"x".repeat(100)).map(|n| n.len()), Some(60));
    }

    #[test]
    fn colours_round_trip() {
        for c in [0x000000, 0xffffff, 0x1a1a1a, 0xbbbbbb, 0xef4444, 0x123456] {
            assert_eq!(to_rgb(Hsla::from(rgb(c))), c, "{c:06x}");
        }
        let mut t = Theme { shadow: None, ..Theme::default() };
        Paint::Shadow.set(&mut t, 0xff0000);
        assert_eq!(t.shadow, None);
        assert_eq!(Paint::Secondary.get(&t), t.text_color);
        Paint::Secondary.set(&mut t, 0xffcc00);
        assert_eq!((t.secondary_color, Paint::Secondary.get(&t)), (Some(0xffcc00), 0xffcc00));
        Paint::Fill.set(&mut t, 0x336699);
        assert_eq!((t.background.clone(), Paint::Fill.get(&t)), (Background::Color(0x336699), 0x336699));
    }
}
