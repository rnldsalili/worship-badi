use super::{CONTROL, MARGIN, TITLE_H, about, icon_button, library, picker, quiet_danger, report, scaled, scaled_px, sidebar_w, slider_least};
use crate::library::Prefs;
use crate::look::double_click::repeated;
use crate::look::parts::{Tag, bar_group, chip, panel, pill, tag};
use crate::operator::ask;
use crate::output::{Live, Motion, plays_video, progress, render_rounded, render_transition, transition};
use crate::theme::{Background, CaptionPosition, HAlign, Outline, Shadow, Theme, TransitionStyle, VAlign};
use gpui_kit::assets::IconName;
use gpui_kit::base::{Tab, Tabs};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

const RADIUS: Pixels = px(14.);
/// Around a theme's picture on the page, which its card fills when the pointer is on it, and between cards.
const CARD_PAD: f32 = 8.;
const CARD_GAP: f32 = 4.;
/// A card is no narrower, unless only two fit.
const CARD_LEAST: f32 = 224.;
const LABEL_W: f32 = 132.;
const FONT_W: f32 = 150.;
/// Room for the longest names, whatever the field has.
const FONT_LIST_W: f32 = 280.;
/// The font list's entry for an empty `font_family`: the system UI font.
const SYSTEM_FONT: &str = tk!("System");
const TABS: [&str; 5] = [tk!("Text"), tk!("Layout"), tk!("Effects"), tk!("Caption"), tk!("Background")];

/// The editor's options, beside its preview.
fn options_w(cx: &App) -> Pixels {
    px(126.) + scaled_px(270., cx)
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

const SAMPLES: [&str; 3] = [tk!("Song"), tk!("Bible"), tk!("Two languages")];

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
    if sample == 1 {
        Live {
            text: "For God so loved the world, that he gave his only begotten Son, that whosoever \
                   believeth in him should not perish, but have everlasting life."
                .into(),
            caption: "John 3:16 (KJV)".into(),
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
            Knob::ShadowOffset | Knob::ShadowBlur => format!("{v:.2}%"),
            Knob::Transition if v < 1.0 => t!("Cut").into_owned(),
            Knob::Transition => format!("{v:.0} ms"),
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
const CAPTION_ALIGNS: [(Option<HAlign>, &str); 4] = [
    (None, tk!("Like text")),
    (Some(HAlign::Left), tk!("Left")),
    (Some(HAlign::Center), tk!("Centre")),
    (Some(HAlign::Right), tk!("Right")),
];

const COLUMNS: [HAlign; 3] = [HAlign::Left, HAlign::Center, HAlign::Right];
const ROWS: [VAlign; 3] = [VAlign::Top, VAlign::Middle, VAlign::Bottom];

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
    copying: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl ThemesPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let font = cx.new(|cx| SelectState::new(SearchableVec::new(fonts(cx)), None, window, cx).searchable(true));
        let mut subscriptions = vec![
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
                this.drag(window, cx, |t| paint.set(t, rgb));
            }));
        }

        let prefs = library(cx).1;
        subscriptions.push(cx.observe_in(&prefs, window, |this, _, window, cx| this.prefs_changed(window, cx)));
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
            _subscriptions: subscriptions,
        };
        this.prefs_changed(window, cx);
        this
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
        // What had the keys is gone with the page it was on.
        window.focus(&self.focus, cx);
    }

    /// Back to every theme.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.editing) {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn select(&mut self, id: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let prefs = library(cx).1;
        let themes = &prefs.read(cx).themes;
        let theme = id.and_then(|id| themes.iter().find(|t| t.id == id)).or(themes.first()).cloned();
        self.selected = theme.as_ref().map(|t| t.id);
        self.original = theme.map(|t| (*t).clone());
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
        save(original, window, cx);
        self.load_widgets(window, cx);
    }

    fn use_for(&mut self, key: &str, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let (db, prefs) = library(cx);
        report(crate::library::use_theme(&db, &prefs, key, id, cx), window, cx);
    }

    fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(theme) = self.theme(cx) else { return };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(theme.name.clone()));
        // Enter alone is the dialog's own.
        cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { secondary: true, .. } | InputEvent::PressEnter { shift: true, .. })
                && this.rename_to(&input.read(cx).value(), window, cx)
            {
                window.close_dialog(cx);
            }
        })
        .detach();
        let this = cx.entity().downgrade();
        let commit = {
            let input = input.clone();
            move |window: &mut Window, cx: &mut App| {
                let name = input.read(cx).value();
                if this.update(cx, |this, cx| this.rename_to(&name, window, cx)).unwrap_or(false) {
                    window.close_dialog(cx);
                }
            }
        };
        let field = input.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let commit = commit.clone();
            let enter = commit.clone();
            let enter = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                enter(window, cx);
                false
            };
            let field = super::field(&input, 330., cx).w_full();
            dialog.title(t!("Rename theme")).w(scaled_px(380., cx)).on_ok(enter).child(field).footer(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(pill(Button::new("cancel"), true).label(t!("Cancel")).on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(
                        pill(Button::new("rename"), true).primary().label(t!("Rename")).on_click(move |_, window, cx| commit(window, cx)),
                    ),
            )
        });
        field.update(cx, |s, cx| s.focus(window, cx));
    }

    fn rename_to(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(name) = clean_name(name) else {
            window.push_notification(Notification::error(t!("A theme needs a name.")), cx);
            return false;
        };
        self.edit(window, cx, |t| t.name = name);
        true
    }

    fn confirm_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(theme) = self.theme(cx) else { return };
        let (id, name) = (theme.id, theme.name.clone());
        let this = cx.entity().downgrade();
        ask(window, cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .confirm()
                .title(t!("Delete \"%{name}\"?", name = name))
                .description(t!("Songs that use it go back to the default song theme. This can't be undone."))
                .ok_text(t!("Delete"))
                .cancel_text(t!("Cancel"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    _ = this.update(cx, |this, cx| this.delete(id, window, cx));
                    true
                })
        });
    }

    fn delete(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let (db, prefs) = library(cx);
        if report(db.delete_theme(id), window, cx).is_none() {
            return;
        }
        // Deleting moves songs and the default themes off it: reload all of it from the library.
        if let Some(loaded) = report(Prefs::load(&db), window, cx) {
            prefs.update(cx, |p, cx| {
                *p = loaded;
                cx.notify();
            });
        }
    }

    fn set_background_kind(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.copying.is_some() {
            return;
        }
        match ix {
            0 => {
                let fill = self.color(Paint::Fill, cx);
                self.toggle(window, cx, |t| {
                    if !matches!(t.background, Background::Color(_)) {
                        t.background = Background::Color(fill);
                    }
                });
            }
            1 => self.choose_media(Media::Image, window, cx),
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
            window.push_notification(Notification::error(kind.wrong_type()), cx);
            return;
        }
        let Some(id) = self.selected else { return };
        // The copy runs off the main thread (a video can be big); the Db stays on it.
        let (dir, src) = (library(cx).0.media_dir(), path.to_path_buf());
        self.copying = Some(path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let copied = cx.background_spawn(async move { crate::db::import_media(&dir, &src) }).await;
            _ = this.update_in(cx, |this, window, cx| {
                this.copying = None;
                cx.notify();
                let Some(copy) = report(copied, window, cx) else { return };
                // To the theme it was chosen for, even if another is selected now.
                let Some(theme) = library(cx).1.read(cx).themes.iter().find(|t| t.id == id).cloned() else { return };
                save(Theme { background: kind.background(copy), ..(*theme).clone() }, window, cx);
                this.load_widgets(window, cx);
            });
        })
        .detach();
    }

    fn slider(&self, knob: Knob) -> &Entity<SliderState> {
        &self.sliders.iter().find(|(k, _)| *k == knob).expect("a slider per knob").1
    }

    fn slider_row(&self, knob: Knob, label: impl Into<SharedString>, t: &Theme, least: Pixels) -> AnyElement {
        let label = label.into();
        let slider = super::slider(self.slider(knob), label.clone(), knob.format(knob.get(t)));
        filled_row(label, least, slider.w_full()).into_any_element()
    }

    fn picker(&self, paint: Paint) -> &Entity<ColorPickerState> {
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
                    .gap_1p5()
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
                            .px_0p5()
                            .child(div().flex_1().min_w_0().text_sm().font_semibold().truncate().child(t.name.clone()))
                            .when(prefs.song_theme == Some(id), |d| d.child(tag(t!("Songs"), Tag::Quiet, cx)))
                            .when(prefs.bible_theme == Some(id), |d| d.child(tag(t!("Bible"), Tag::Quiet, cx))),
                    ),
            )
        });
        let cards = cards.collect::<Vec<_>>();
        div()
            .id("theme-cards")
            .size_full()
            .overflow_y_scroll()
            .pr(px(MARGIN + 2.))
            .child(div().grid().grid_cols(columns).gap_x(px(CARD_GAP)).gap_y(px(10.)).children(cards))
            .into_any_element()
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
                    (t!("Default look"), t!("New theme"), Theme::default),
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
                    .tooltip(t!("Restore the theme as it was when you selected it"))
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
                    .on_click(cx.listener(|this, _, window, cx| this.confirm_delete(window, cx))),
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
        let id = t.id;
        let (songs, bible) = (prefs.song_theme == Some(id), prefs.bible_theme == Some(id));
        let in_use = |key: &'static str, label: Cow<'static, str>, tip: Cow<'static, str>, cx: &App| {
            let tip = SharedString::from(tip);
            h_flex()
                .id(key)
                .h(scaled(34.))
                .gap_1()
                .text_sm()
                .font_semibold()
                .text_color(crate::look::secondary(false, cx))
                .child(Icon::new(IconName::Check).small())
                .child(label)
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .into_any_element()
        };
        let use_for = |key: &'static str, label: Cow<'static, str>, cx: &mut Context<Self>| {
            pill(Button::new(key), true)
                .label(label)
                .on_click(cx.listener(move |this, _, window, cx| this.use_for(key, id, window, cx)))
                .into_any_element()
        };
        let songs = if songs {
            in_use("song_theme", t!("Used for songs"), t!("In use for songs: changes show on the output straight away."), cx)
        } else {
            use_for("song_theme", t!("Use for songs"), cx)
        };
        let bible = if bible {
            in_use("bible_theme", t!("Used for Bible"), t!("In use for Bible passages: changes show on the output straight away."), cx)
        } else {
            use_for("bible_theme", t!("Use for Bible"), cx)
        };
        let samples = SAMPLES.into_iter().enumerate().map(|(ix, name)| {
            wrapping_tab(("sample", ix), t!(name).into(), (ix, SAMPLES.len()), self.sample == ix, px(10.), cx)
                .on_click(cx.listener(move |this, _, _, cx| this.show_sample(ix, cx)))
        });
        let samples = tab_group("sample", cx).children(samples.collect::<Vec<_>>());
        v_flex()
            .items_center()
            .gap(px(12.))
            .child(div().id("samples").aria_label(t!("What the preview shows")).max_w_full().child(samples))
            .child(h_flex().flex_wrap().justify_center().gap_x_4().gap_y_1().child(songs).child(bible))
            .into_any_element()
    }

    fn show_sample(&mut self, sample: usize, cx: &mut Context<Self>) {
        self.sample = sample;
        let selected = self.selected;
        self.preview.update(cx, |p, cx| p.show(selected, sample, cx));
        cx.notify();
    }

    fn render_controls(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let least = slider_least(cx);
        let slider = |knob: Knob, label: Cow<'static, str>| self.slider_row(knob, label, t, least);
        let color = |paint: Paint, label: Cow<'static, str>| {
            let picker = ColorPicker::new(self.picker(paint)).with_size(px(26.)).accessibility_label(label.clone());
            row(label, picker).into_any_element()
        };
        match self.tab {
            0 => vec![
                filled_row(
                    t!("Font"),
                    scaled_px(FONT_W, cx),
                    Select::new(&self.font)
                        .menu_width(scaled(FONT_LIST_W))
                        .h(scaled(CONTROL))
                        .rounded(px(13.))
                        .border_0()
                        .bg(crate::look::palette(cx).raised)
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
                noted(
                    switch_row("one-size", t!("One size per song"), t.one_size, |t, on| t.one_size = on, cx),
                    t!("Text shrinks below the largest size when its lines are long or many. One size per song keeps a \
                        song's slides all at the smallest size any of them needs."),
                    cx,
                ),
                slider(Knob::LineSpacing, t!("Line spacing")),
                about(
                    t!("A song's translation or a passage's second translation, under each line: see the Two languages sample."),
                    cx,
                ),
                color(Paint::Secondary, t!("Translation colour")),
                slider(Knob::SecondarySize, t!("Translation size")),
                row(
                    t!("Translation style"),
                    style_toggle("secondary-italic", t!("Italic"), t.secondary_italic, |t, on| t.secondary_italic = on, cx),
                )
                .into_any_element(),
            ],
            1 => vec![
                row(t!("Position"), self.render_position_picker(t, cx)).into_any_element(),
                slider(Knob::MarginX, t!("Side margins")),
                slider(Knob::MarginY, t!("Top & bottom")),
            ],
            2 => {
                let mut rows = vec![switch_row("shadow", t!("Shadow"), t.shadow.is_some(), |t, on| {
                    t.shadow = on.then(Shadow::default)
                }, cx)];
                if t.shadow.is_some() {
                    rows.extend([
                        color(Paint::Shadow, t!("Shadow colour")),
                        slider(Knob::ShadowOpacity, t!("Opacity")),
                        slider(Knob::ShadowOffset, t!("Offset")),
                        slider(Knob::ShadowBlur, t!("Blur")),
                    ]);
                }
                rows.push(switch_row("outline", t!("Outline"), t.outline.is_some(), |t, on| {
                    t.outline = on.then(Outline::default)
                }, cx));
                if t.outline.is_some() {
                    rows.extend([color(Paint::Outline, t!("Outline colour")), slider(Knob::OutlineWidth, t!("Width"))]);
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
                    t!("How slides change: Rise brings the lines in one after another. With Reduce Motion on, nothing \
                        moves: every style crossfades."),
                    cx,
                ));
                // Cut has no length.
                if style != TransitionStyle::Cut {
                    rows.push(slider(Knob::Transition, t!("Length")));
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
                    None => 0,
                    Some((Media::Image, _)) => 1,
                    Some((Media::Video, _)) => 2,
                };
                let plays = crate::platform::video_plays();
                let kinds = [t!("Colour"), t!("Image"), t!("Video")].into_iter().enumerate().map(|(ix, label)| {
                    let missing = ix == 2 && !plays;
                    let tab = wrapping_tab(("background-kind", ix), label.into(), (ix, 3), kind == ix, px(10.), cx).disabled(missing);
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
                            .child(div().max_w_full().text_sm().child(name))
                            .child(pill(button, true).flex_none()),
                    )
                    .into_any_element()
                };
                match media {
                    _ if let Some(name) = self.copying.clone() => {
                        let button = Button::new("choose-media").label(t!("Copying…")).loading(true).disabled(true);
                        rows.push(file_row(name, button));
                    }
                    None => rows.push(color(Paint::Fill, t!("Colour"))),
                    Some((kind, path)) => {
                        let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                        let name = if path.exists() { name } else { t!("%{name} (missing)", name = name).into_owned() };
                        let button = Button::new("choose-media")
                            .label(t!("Choose…"))
                            .on_click(cx.listener(move |this, _, window, cx| this.choose_media(kind, window, cx)));
                        rows.push(file_row(name, button));
                        rows.push(slider(Knob::Dim, t!("Dim")));
                    }
                }
                rows
            }
        }
    }

    fn render_position_picker(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let current = position_cell(t.align, t.position);
        let theme = cx.theme().clone();
        let cells = (0..9).map(|cell| {
            let on = cell == current;
            div()
                .id(("position", cell))
                .role(Role::RadioButton)
                .aria_label(t!(POSITION_NAMES[cell]))
                .aria_selected(on)
                .w(px(26.))
                .h(px(16.))
                .rounded_sm()
                .border_1()
                .border_color(if on { theme.primary } else { theme.border })
                .bg(if on { theme.primary } else { theme.secondary })
                .cursor_pointer()
                .when(!on, |d| d.hover(|d| d.bg(theme.secondary_hover)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let (align, position) = cell_position(cell);
                    this.edit(window, cx, |t| (t.align, t.position) = (align, position));
                }))
        });
        div()
            .p(px(6.))
            .rounded(px(13.))
            .bg(theme.secondary)
            .w(px(26. * 3. + 4. * 2. + 12.))
            .flex()
            .flex_wrap()
            .gap(px(4.))
            .children(cells)
            .into_any_element()
    }
}

impl Render for ThemesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match self.theme(cx).filter(|_| self.editing) {
            Some(t) => self.render_editor(&t, window, cx),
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
            wrapping_tab(("theme-tab", ix), t!(label).into(), (ix, TABS.len()), self.tab == ix, px(20.), cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.tab = ix;
                    cx.notify();
                },
            ))
        });
        let tabs = Tabs::new("theme-tabs").flex().flex_wrap().gap(px(2.)).p(px(10.)).children(tabs.collect::<Vec<_>>());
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
            v_flex().id(("theme-controls", self.tab)).flex_1().min_h_0().overflow_y_scroll().pb(px(10.)).children(rows),
        );
        let left = v_flex()
            .id("theme-preview")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .items_center()
            .gap(px(MARGIN))
            .child(shown)
            .child(self.render_under(t, cx).into_any_element());
        h_flex().size_full().pl(px(MARGIN + 6.)).pr(px(MARGIN)).gap(px(MARGIN)).child(left).child(options).into_any_element()
    }
}

/// Choices in one box, as `wrapping_tab`s.
fn tab_group(id: &'static str, cx: &App) -> Tabs {
    Tabs::new(id).flex().flex_wrap().p(px(3.)).rounded(px(13.)).bg(crate::look::palette(cx).raised)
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
    let ring = BoxShadow { color: theme.ring, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(2.), inset: true };
    Tab::new(id)
        .selected(open)
        .set_position(ix + 1, of)
        .accessibility_label(label.clone())
        .h(scaled(29.))
        .px(px(10.))
        .rounded(radius)
        .text_sm()
        .font_semibold()
        .map(|tab| if open { tab.bg(theme.primary).text_color(theme.primary_foreground) } else { tab.hover(|tab| tab.bg(hover)) })
        .focus_visible(|tab| tab.shadow(vec![ring]))
        .child(label)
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
    let words = Rc::new(Cell::new(Bounds::default()));
    let drawn = words.clone();
    let name = name(div().flex_none().max_w_full().text_sm().font_semibold())
        .on_children_prepainted(move |words, _, _| drawn.set(words[0]))
        .child(label.into());
    let place = place.on_children_prepainted(move |control, _, _| {
        let over = words.get().intersect(&control[0]);
        if over.size.height > px(0.) {
            crate::qa::settings_fit(|fit| fit.label_over = fit.label_over.max(f32::from(over.size.width)));
        }
    });
    let row = h_flex().flex_wrap().justify_between().min_h(scaled(48.)).px_5().py_1p5().gap_x_3().gap_y_1p5();
    super::in_card(row.child(name).child(place.child(control)))
}

fn noted(row: AnyElement, note: impl Into<SharedString>, cx: &App) -> AnyElement {
    let note = div().px_5().pb_3().text_xs().text_color(crate::look::secondary(false, cx)).child(note.into());
    v_flex().child(row).child(note).into_any_element()
}

/// Digits of one width, so a value doesn't jiggle as its slider moves.
pub(super) fn tabular_digits() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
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
    picker(id)
        .label(t!(options[selected]))
        .accessibility_label(label)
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
    let switch = Switch::new(id)
        .checked(on)
        .accessibility_label(label.clone())
        .on_click(cx.listener(move |this, on: &bool, window, cx| this.toggle(window, cx, |t| set(t, *on))));
    row(label, switch).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Knob, Media, Paint, cell_position, clamp, clean_name, position_cell, to_rgb};
    use crate::theme::{Background, HAlign, Outline, Theme, VAlign};
    use gpui_kit::{Hsla, rgb};
    use std::path::Path;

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
