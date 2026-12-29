use gpui_kit::Rgba;
use gpui_kit::component::Theme as UiTheme;
use gpui_kit::component::input::CursorBlink;
use gpui_kit::*;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// The caret of a field nobody types in stays lit after this.
const BLINKS_FOR: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Soft,
    Muted,
    Neutral,
}

/// The colours of the app's own windows by what they are for. Those with an alpha are see-through: they go on the
/// backdrop or on a panel, and what they are drawn on is listed in `surfaces`.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub text: Rgba,
    pub secondary: Rgba,
    /// `secondary` on a selected, live or cued row, and on a panel in a panel.
    pub on_selection: Rgba,
    /// The words of slides that aren't on screen.
    pub faded: Rgba,
    pub panel: Rgba,
    /// Of panels and cards, where it only decorates.
    pub line: Rgba,
    /// The fill, the edge and the sample words of what is typed or picked in; the edge is also an off switch's track.
    pub field: Rgba,
    pub field_line: Rgba,
    pub placeholder: Rgba,
    /// A switch's, on either track.
    pub knob: Rgba,
    /// Over words chosen in a field.
    pub marked: Rgba,
    pub hover: Rgba,
    pub selection: Rgba,
    pub raised: Rgba,
    pub primary: Rgba,
    pub primary_text: Rgba,
    pub ring: Rgba,
    /// Dots and outlines; nothing but what the room sees is red.
    pub live: Rgba,
    /// Behind white words.
    pub live_tag: Rgba,
    /// Words and icons only, never a fill.
    pub danger: Rgba,
    pub warning: Rgba,
    /// Under `danger` and `warning` on a button.
    pub danger_fill: Rgba,
    pub warning_fill: Rgba,
    pub popup: Rgba,
    pub popup_line: Rgba,
    pub popup_hover: Rgba,
    pub shade: Rgba,
    pub wash: Rgba,
    /// Of the picture, after the 1.35 every tone starts from.
    pub saturation: f32,
    pub least_wash: f32,
}

const fn c(rgb: u32, a: f32) -> Rgba {
    Rgba { r: (rgb >> 16 & 255) as f32 / 255., g: (rgb >> 8 & 255) as f32 / 255., b: (rgb & 255) as f32 / 255., a }
}

const fn white(a: f32) -> Rgba {
    c(0xffffff, a)
}

static DARK_SOFT: Palette = Palette {
    dark: true,
    text: c(0xeeedf3, 1.),
    secondary: c(0xeeedf3, 0.88),
    on_selection: c(0xeeedf3, 0.95),
    faded: c(0xeeedf3, 0.78),
    panel: white(0.065),
    line: white(0.07),
    field: c(0x0a0812, 0.34),
    field_line: c(0xeeedf3, 0.62),
    placeholder: c(0xeeedf3, 0.66),
    knob: c(0x16141d, 1.),
    marked: c(0xdedbea, 0.20),
    hover: white(0.05),
    selection: white(0.09),
    raised: white(0.10),
    primary: c(0xdedbea, 1.),
    primary_text: c(0x25222f, 1.),
    ring: c(0xdedbea, 0.84),
    live: c(0xff6b62, 1.),
    live_tag: c(0xc9403b, 1.),
    danger: c(0xfbd3cf, 1.),
    warning: c(0xf3dfb4, 1.),
    danger_fill: c(0x6b2630, 0.55),
    warning_fill: c(0x5a4316, 0.55),
    popup: c(0x383647, 1.),
    popup_line: white(0.12),
    popup_hover: white(0.11),
    shade: c(0x0a0812, 0.42),
    wash: c(0x2c2b39, 1.),
    saturation: 0.6,
    least_wash: 0.62,
};

static DARK_MUTED: Palette = Palette {
    dark: true,
    text: c(0xf1f0f5, 1.),
    secondary: c(0xf1f0f5, 0.80),
    on_selection: c(0xf1f0f5, 0.92),
    faded: c(0xf1f0f5, 0.70),
    panel: c(0x0a0910, 0.34),
    line: white(0.09),
    field: c(0x050409, 0.30),
    field_line: c(0xf1f0f5, 0.52),
    placeholder: c(0xf1f0f5, 0.62),
    knob: c(0x16141d, 1.),
    marked: c(0xe9e7f0, 0.20),
    hover: white(0.05),
    selection: white(0.11),
    raised: white(0.11),
    primary: c(0xe9e7f0, 1.),
    primary_text: c(0x1d1a28, 1.),
    ring: c(0xe9e7f0, 0.75),
    live: c(0xff6b62, 1.),
    live_tag: c(0xc9403b, 1.),
    danger: c(0xf6b3ae, 1.),
    warning: c(0xeecb8c, 1.),
    danger_fill: c(0x6b2630, 0.55),
    warning_fill: c(0x5a4316, 0.55),
    popup: c(0x262433, 1.),
    popup_line: white(0.12),
    popup_hover: white(0.11),
    shade: c(0x050409, 0.5),
    wash: c(0x12111a, 1.),
    saturation: 0.55,
    least_wash: 0.45,
};

static DARK_NEUTRAL: Palette = Palette {
    dark: true,
    text: c(0xeeeef1, 1.),
    secondary: c(0xeeeef1, 0.84),
    on_selection: c(0xeeeef1, 0.92),
    faded: c(0xeeeef1, 0.72),
    panel: white(0.045),
    line: white(0.075),
    field: c(0x08080a, 0.30),
    field_line: c(0xeeeef1, 0.56),
    placeholder: c(0xeeeef1, 0.64),
    knob: c(0x16141d, 1.),
    marked: c(0xe6e6ea, 0.22),
    hover: white(0.05),
    selection: white(0.10),
    raised: white(0.10),
    primary: c(0xe6e6ea, 1.),
    primary_text: c(0x1d1d22, 1.),
    ring: c(0xe6e6ea, 0.75),
    live: c(0xff6b62, 1.),
    live_tag: c(0xc9403b, 1.),
    danger: c(0xf7b9b4, 1.),
    warning: c(0xeecb8c, 1.),
    danger_fill: c(0x6b2630, 0.55),
    warning_fill: c(0x5a4316, 0.55),
    popup: c(0x2f2f36, 1.),
    popup_line: white(0.12),
    popup_hover: white(0.11),
    shade: c(0x08080a, 0.5),
    wash: c(0x1d1d22, 1.),
    saturation: 0.45,
    least_wash: 0.80,
};

static LIGHT_SOFT: Palette = Palette {
    dark: false,
    text: c(0x1c1430, 1.),
    secondary: c(0x1c1430, 0.76),
    on_selection: c(0x1c1430, 0.76),
    faded: c(0x1c1430, 0.78),
    panel: white(0.66),
    line: c(0x28143c, 0.13),
    field: white(0.92),
    field_line: c(0x1c1430, 0.55),
    placeholder: c(0x1c1430, 0.62),
    knob: white(1.),
    marked: c(0x1c1430, 0.18),
    hover: c(0x28143c, 0.05),
    selection: white(0.85),
    raised: c(0x28143c, 0.08),
    primary: c(0x1c1430, 1.),
    primary_text: white(1.),
    ring: c(0x1c1430, 0.7),
    live: c(0xc01f1f, 1.),
    live_tag: c(0xd92a2a, 1.),
    danger: c(0x8c1518, 1.),
    warning: c(0x613b00, 1.),
    danger_fill: c(0xffe1df, 0.75),
    warning_fill: c(0xffedc9, 0.75),
    popup: c(0xfffdfe, 1.),
    popup_line: c(0x28143c, 0.13),
    popup_hover: c(0x28143c, 0.07),
    shade: c(0x28193c, 0.22),
    wash: c(0xfff8fc, 1.),
    saturation: 1.,
    least_wash: 0.74,
};

static LIGHT_MUTED: Palette = Palette {
    dark: false,
    text: c(0x1b1922, 1.),
    secondary: c(0x1b1922, 0.84),
    on_selection: c(0x1b1922, 0.94),
    faded: c(0x1b1922, 0.80),
    panel: white(0.50),
    line: c(0x1e192d, 0.10),
    field: white(0.92),
    field_line: c(0x1b1922, 0.60),
    placeholder: c(0x1b1922, 0.62),
    knob: white(1.),
    marked: c(0x1c1430, 0.18),
    hover: c(0x1e192d, 0.05),
    selection: white(0.82),
    raised: c(0x1e192d, 0.08),
    primary: c(0x2a2734, 1.),
    primary_text: white(1.),
    ring: c(0x2a2734, 0.7),
    live: c(0x9c1915, 1.),
    live_tag: c(0xc7352f, 1.),
    danger: c(0x6d0f12, 1.),
    warning: c(0x4c2f00, 1.),
    danger_fill: c(0xffe1df, 0.75),
    warning_fill: c(0xffedc9, 0.75),
    popup: c(0xfaf9fc, 1.),
    popup_line: c(0x1e192d, 0.13),
    popup_hover: c(0x1e192d, 0.07),
    shade: c(0x1e192d, 0.25),
    wash: c(0xd9d7e0, 1.),
    saturation: 0.55,
    least_wash: 0.66,
};

static LIGHT_NEUTRAL: Palette = Palette {
    dark: false,
    text: c(0x1f1f23, 1.),
    secondary: c(0x1f1f23, 0.78),
    on_selection: c(0x1f1f23, 0.78),
    faded: c(0x1f1f23, 0.78),
    panel: white(0.78),
    line: c(0x000000, 0.085),
    field: white(0.92),
    field_line: c(0x1f1f23, 0.55),
    placeholder: c(0x1f1f23, 0.62),
    knob: white(1.),
    marked: c(0x1c1430, 0.18),
    hover: c(0x000000, 0.04),
    selection: c(0x000000, 0.07),
    raised: c(0x000000, 0.07),
    primary: c(0x2b2b30, 1.),
    primary_text: white(1.),
    ring: c(0x2b2b30, 0.7),
    live: c(0xcc332d, 1.),
    live_tag: c(0xcc332d, 1.),
    danger: c(0x96171a, 1.),
    warning: c(0x7a4b00, 1.),
    danger_fill: c(0xffe1df, 0.75),
    warning_fill: c(0xffedc9, 0.75),
    popup: c(0xffffff, 1.),
    popup_line: c(0x000000, 0.12),
    popup_hover: c(0x000000, 0.06),
    shade: c(0x000000, 0.25),
    wash: c(0xf3f3f5, 1.),
    saturation: 0.30,
    least_wash: 0.86,
};

pub type Channels = [f32; 3];

pub fn over(under: Channels, color: Rgba) -> Channels {
    let mix = |u: f32, c: f32| u + (c - u) * color.a;
    [mix(under[0], color.r), mix(under[1], color.g), mix(under[2], color.b)]
}

pub fn luminance([r, g, b]: Channels) -> f32 {
    let linear = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// WCAG's, 1 to 21, of `text` drawn on `under`.
pub fn contrast(text: Rgba, under: Channels) -> f32 {
    let (a, b) = (luminance(over(under, text)), luminance(under));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// What a text role is drawn on: these over the washed picture, in this order.
type On = Vec<Rgba>;

impl Palette {
    pub fn of(dark: bool, tone: Tone) -> &'static Palette {
        match (dark, tone) {
            (true, Tone::Soft) => &DARK_SOFT,
            (true, Tone::Muted) => &DARK_MUTED,
            (true, Tone::Neutral) => &DARK_NEUTRAL,
            (false, Tone::Soft) => &LIGHT_SOFT,
            (false, Tone::Muted) => &LIGHT_MUTED,
            (false, Tone::Neutral) => &LIGHT_NEUTRAL,
        }
    }

    /// `of` for someone who asked the system for more contrast or less see-through: no picture, solid panels with edges
    /// one can see, and quiet words as strong as the others.
    pub fn solid(dark: bool, tone: Tone) -> &'static Palette {
        static MADE: [OnceLock<Palette>; 6] = [const { OnceLock::new() }; 6];
        MADE[tone as usize + if dark { 3 } else { 0 }].get_or_init(|| {
            let p = Palette::of(dark, tone);
            let on = |under: Rgba, color: Rgba| {
                let [r, g, b] = over([under.r, under.g, under.b], color);
                Rgba { r, g, b, a: 1. }
            };
            let panel = on(p.wash, p.panel);
            let edge = on(panel, p.field_line);
            Palette {
                secondary: p.text,
                on_selection: p.text,
                faded: p.text,
                panel,
                line: edge,
                // The light look's is white, and so is the panel.
                selection: if dark { p.selection } else { Rgba { a: 0.12, ..p.text } },
                field: on(panel, p.field),
                field_line: p.text,
                popup_line: edge,
                least_wash: 1.,
                ..p.clone()
            }
        })
    }

    /// Every pair of words and see-through surface the windows draw: the wash is as strong as the worst of them needs.
    pub fn surfaces(&self) -> Vec<(&'static str, Rgba, On)> {
        let mut pairs = vec![("faded", self.faded, vec![])];
        // A group of rows in a panel.
        pairs.extend([("card", self.text, vec![self.panel; 2]), ("card", self.on_selection, vec![self.panel; 2])]);
        for (place, base) in [("backdrop", vec![]), ("panel", vec![self.panel])] {
            let on = |top: Rgba| base.iter().copied().chain([top]).collect::<Vec<_>>();
            pairs.extend([
                (place, self.text, base.clone()),
                (place, self.secondary, base.clone()),
                (place, self.danger, base.clone()),
                (place, self.warning, base.clone()),
                ("hover", self.text, on(self.hover)),
                ("hover", self.secondary, on(self.hover)),
                ("selection", self.text, on(self.selection)),
                ("selection", self.on_selection, on(self.selection)),
                ("raised", self.text, on(self.raised)),
            ]);
        }
        pairs
    }

    /// The least wash, from `least_wash` up, that leaves every pair in `surfaces` at `goal` on each of `pixels`.
    pub fn wash_for(&self, pixels: &[Channels], goal: f32) -> f32 {
        let surfaces = self.surfaces();
        let readable = |wash: f32| {
            pixels.iter().all(|&pixel| {
                let washed = over(pixel, Rgba { a: wash, ..self.wash });
                surfaces.iter().all(|(_, text, on)| contrast(*text, on.iter().fold(washed, |u, c| over(u, *c))) >= goal)
            })
        };
        if readable(self.least_wash) {
            return self.least_wash;
        }
        let (mut low, mut high) = (self.least_wash, 1.);
        for _ in 0..8 {
            let middle = (low + high) / 2.;
            if readable(middle) { high = middle } else { low = middle }
        }
        high
    }

    /// The kit's own components in these colours. After `Theme::change`, which sets them all back.
    pub(super) fn paint(&self, theme: &mut UiTheme) {
        let clear = transparent_black();
        let hsla = Hsla::from;
        let (text, secondary, line, raised) = (hsla(self.text), hsla(self.secondary), hsla(self.line), hsla(self.raised));
        let (primary, primary_text, popup) = (hsla(self.primary), hsla(self.primary_text), hsla(self.popup));
        let (danger, warning) = (hsla(self.danger), hsla(self.warning));
        let more = |c: Hsla, by: f32| c.opacity(by);

        theme.font_family = super::FONT.into();
        theme.radius = px(super::parts::RADIUS);
        theme.radius_lg = px(16.);
        // The search field keeps the focus for a whole service, and each blink draws the library again.
        theme.cursor_blink = CursorBlink::default().with_idle_timeout(BLINKS_FOR);
        // Its own background would be a flat block behind each text editor.
        Arc::make_mut(&mut theme.highlight_theme).style.editor_background = None;

        let t = &mut theme.colors;
        // The kit fills dialogs, the colour picker and light text fields with it: never see-through.
        t.background = popup;
        t.foreground = text;
        t.border = line;
        t.window_border = line;
        // Of a dark field, a third of it is the fill.
        t.input = if self.dark { hsla(white(0.17)) } else { hsla(c(rgb_of(self.line), 0.24)) };
        t.ring = hsla(self.ring);
        t.caret = text;
        t.selection = hsla(self.marked);
        t.overlay = hsla(self.shade);
        t.muted = hsla(self.hover);
        // The kit has no colour of its own for a field's sample words: the app's quiet words take `look::secondary`.
        t.muted_foreground = hsla(self.placeholder);
        t.accent = hsla(self.popup_hover);
        t.accent_foreground = text;
        (t.popover, t.popover_foreground) = (popup, text);
        (t.link, t.link_hover, t.link_active) = (text, text, text);

        (t.primary, t.primary_hover, t.primary_active) = (primary, primary.opacity(0.88), primary.opacity(0.78));
        t.primary_foreground = primary_text;
        (t.button_primary, t.button_primary_hover, t.button_primary_active) = (t.primary, t.primary_hover, t.primary_active);
        t.button_primary_foreground = primary_text;
        (t.secondary, t.secondary_hover, t.secondary_active) = (raised, more(raised, 1.4), more(raised, 1.8));
        t.secondary_foreground = text;
        (t.button, t.button_hover, t.button_active) = (t.secondary, t.secondary_hover, t.secondary_active);
        t.button_foreground = text;
        (t.button_secondary, t.button_secondary_hover, t.button_secondary_active) = (t.button, t.button_hover, t.button_active);
        t.button_secondary_foreground = text;

        // No strong colour but the red of what is live: these are for words and icons, on a calm fill.
        let fill = |c: Rgba| (hsla(c), hsla(Rgba { a: c.a + 0.12, ..c }), hsla(Rgba { a: c.a + 0.22, ..c }));
        (t.danger, t.danger_hover, t.danger_active) = (danger, danger.opacity(0.88), danger.opacity(0.78));
        t.danger_foreground = popup;
        (t.button_danger, t.button_danger_hover, t.button_danger_active) = fill(self.danger_fill);
        t.button_danger_foreground = danger;
        (t.warning, t.warning_hover, t.warning_active) = (warning, warning.opacity(0.88), warning.opacity(0.78));
        t.warning_foreground = popup;
        (t.button_warning, t.button_warning_hover, t.button_warning_active) = fill(self.warning_fill);
        t.button_warning_foreground = warning;
        (t.success, t.success_hover, t.success_active, t.success_foreground) = (primary, t.primary_hover, t.primary_active, primary_text);
        (t.button_success, t.button_success_hover, t.button_success_active) = (t.primary, t.primary_hover, t.primary_active);
        t.button_success_foreground = primary_text;
        (t.info, t.info_hover, t.info_active, t.info_foreground) = (primary, t.primary_hover, t.primary_active, primary_text);
        (t.button_info, t.button_info_hover, t.button_info_active) = (t.primary, t.primary_hover, t.primary_active);
        t.button_info_foreground = primary_text;

        // Rows and tables also show in dialogs, where a white row on white wouldn't.
        let chosen = if self.dark { hsla(self.selection) } else { hsla(self.popup_hover) };
        (t.list, t.list_head, t.list_even) = (clear, clear, clear);
        (t.list_hover, t.list_active, t.list_active_border) = (hsla(self.hover), chosen, clear);
        t.list_highlight_foreground = text;
        (t.table, t.table_head, t.table_foot, t.table_even) = (clear, clear, clear, clear);
        (t.table_hover, t.table_active, t.table_active_border) = (hsla(self.hover), chosen, clear);
        (t.table_head_foreground, t.table_foot_foreground, t.table_row_border) = (secondary, secondary, line);

        (t.title_bar, t.title_bar_border, t.status_bar, t.status_bar_border) = (clear, clear, clear, clear);
        (t.sidebar, t.sidebar_border, t.sidebar_foreground) = (clear, clear, text);
        (t.sidebar_accent, t.sidebar_accent_foreground) = (hsla(self.selection), text);
        (t.sidebar_primary, t.sidebar_primary_foreground) = (primary, primary_text);
        (t.tab, t.tab_bar, t.tab_bar_segmented) = (clear, clear, hsla(self.hover));
        (t.tab_active, t.tab_active_foreground, t.tab_foreground) = (hsla(self.selection), text, text);

        let grip = |a: f32| text.opacity(a);
        (t.scrollbar, t.scrollbar_thumb, t.scrollbar_thumb_hover) = (clear, grip(0.28), grip(0.45));
        (t.slider_bar, t.slider_thumb) = (primary, if self.dark { primary } else { popup });
        (t.switch, t.switch_thumb) = (hsla(self.field_line), hsla(self.knob));
        (t.progress_bar, t.skeleton) = (primary, raised);
        (t.accordion, t.group_box, t.group_box_foreground) = (clear, hsla(self.panel), text);
        (t.description_list_label, t.description_list_label_foreground) = (hsla(self.hover), secondary);
        (t.drag_border, t.drop_target) = (primary, primary.opacity(0.16));
    }
}

fn rgb_of(c: Rgba) -> u32 {
    let byte = |v: f32| (v * 255.).round() as u32;
    byte(c.r) << 16 | byte(c.g) << 8 | byte(c.b)
}
