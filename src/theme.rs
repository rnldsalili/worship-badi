//! How slides look: text style, layout and background. One theme is the default for songs,
//! one for Bible passages, and a song can pick its own. Stored as JSON in the `themes` table,
//! so new fields only need a default here.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;

/// Sizes are percentages of the screen, so the output and every preview look the same.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    /// Row id; 0 = not saved yet. Not part of the JSON.
    #[serde(skip)]
    pub id: i64,
    #[serde(skip)]
    pub name: String,

    /// Font family; empty = the system UI font.
    pub font_family: String,
    pub bold: bool,
    pub italic: bool,
    /// 0xRRGGBB
    pub text_color: u32,
    /// Largest text size, % of screen height. Text shrinks below this to fit.
    pub max_text_size: f32,
    /// Every slide of a song at one size, the smallest any of them needs, so the text doesn't change
    /// size between slides. Off: each slide as large as it fits.
    pub one_size: bool,
    /// Line height as a multiple of the text size.
    pub line_spacing: f32,
    pub align: HAlign,
    pub position: VAlign,
    /// Show slide text in capitals.
    pub uppercase: bool,
    /// Left/right margin, % of screen width.
    pub margin_x: f32,
    /// Top/bottom margin, % of screen height.
    pub margin_y: f32,
    pub shadow: Option<Shadow>,
    pub outline: Option<Outline>,

    /// The Bible reference shown with a passage.
    pub caption_color: u32,
    /// % of screen height.
    pub caption_size: f32,
    pub caption_position: CaptionPosition,
    /// None = aligned like the slide text.
    pub caption_align: Option<HAlign>,

    pub background: Background,
    /// Black overlay over an image or video background, 0 (none) to 1 (black).
    pub dim: f32,
    /// Crossfade, in ms, for slides and backgrounds coming in with this theme; 0 = hard cut.
    pub transition_ms: u32,
    /// How the text of slides coming in with this theme changes. Backgrounds always crossfade.
    pub transition_style: TransitionStyle,

    /// Second-language lines (a song's translation, a passage's second translation), drawn under
    /// each line: size as % of the slide text's, colour (None = the text colour) and italic.
    pub secondary_size: f32,
    pub secondary_color: Option<u32>,
    pub secondary_italic: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HAlign {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VAlign {
    Top,
    #[default]
    Middle,
    Bottom,
}

/// How slide text changes over `transition_ms` ([output](crate::output)). Reduce Motion turns
/// the moving styles into Fade.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransitionStyle {
    /// Old text fades out while the new fades in.
    #[default]
    Fade,
    /// No fade: text and background change at once, whatever `transition_ms` says.
    Cut,
    /// The new text moves up into place, the old up and out.
    Slide,
    /// The new text grows slightly into place while fading in.
    Zoom,
    /// The new slide's lines fade and rise in one after another.
    Rise,
}

/// Where the caption goes: with the text block, or pinned to the top or bottom of the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptionPosition {
    #[default]
    BelowText,
    AboveText,
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shadow {
    /// 0xRRGGBB
    pub color: u32,
    /// 0..1
    pub opacity: f32,
    /// Offset down and right, % of screen height.
    pub offset: f32,
    /// Softness, % of screen height; 0 = hard edge.
    pub blur: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outline {
    /// 0xRRGGBB
    pub color: u32,
    /// % of the text size.
    pub width: f32,
}

/// Image and video paths point into the library's media folder (see `db::import_media`). Stored
/// relative to it; `Db::themes` hands them out absolute.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Background {
    /// 0xRRGGBB
    Color(u32),
    /// Scaled to cover the screen.
    Image(PathBuf),
    /// Muted, looping, scaled to cover the screen.
    Video(PathBuf),
}

impl Default for Theme {
    /// The look before themes existed: bold white system text on black.
    fn default() -> Self {
        Self {
            id: 0,
            name: "Default".into(),
            font_family: String::new(),
            bold: true,
            italic: false,
            text_color: 0xffffff,
            max_text_size: 9.3,
            one_size: false,
            line_spacing: 1.2,
            align: HAlign::Center,
            position: VAlign::Middle,
            uppercase: false,
            margin_x: 2.6,
            margin_y: 8.0,
            shadow: Some(Shadow::default()),
            outline: None,
            caption_color: 0xbbbbbb,
            caption_size: 4.5,
            caption_position: CaptionPosition::BelowText,
            caption_align: None,
            background: Background::default(),
            dim: 0.0,
            transition_ms: 400,
            transition_style: TransitionStyle::Fade,
            secondary_size: 80.0,
            secondary_color: None,
            secondary_italic: true,
        }
    }
}

impl Theme {
    /// A start for a theme people with low vision or dyslexia read more easily: large bold upright text in the plain
    /// system font, from the left so every row starts in one place, with room between rows, white on a dark blue
    /// that glares less than black.
    pub fn easy_to_read() -> Self {
        Self {
            max_text_size: 12.0,
            line_spacing: 1.3,
            align: HAlign::Left,
            margin_x: 5.0,
            shadow: None,
            caption_color: 0xffffff,
            caption_size: 6.0,
            background: Background::Color(0x101820),
            secondary_italic: false,
            ..Self::default()
        }
    }
}

impl Default for Shadow {
    fn default() -> Self {
        Self { color: 0x000000, opacity: 0.8, offset: 0.2, blur: 0.0 }
    }
}

impl Default for Outline {
    fn default() -> Self {
        Self { color: 0x000000, width: 4.0 }
    }
}

impl Default for Background {
    fn default() -> Self {
        Background::Color(0x000000)
    }
}

impl Background {
    /// Video can't fade (GPUI's `surface` ignores opacity), so transitions treat it specially.
    pub fn is_video(&self) -> bool {
        matches!(self, Background::Video(_))
    }
}

/// The first of `choices` that names one of `themes`, else the first theme, else the default.
/// E.g. a song's own theme, then the `song_theme` setting.
pub fn pick(themes: &[Arc<Theme>], choices: &[Option<i64>]) -> Arc<Theme> {
    choices
        .iter()
        .flatten()
        .find_map(|id| themes.iter().find(|t| t.id == *id))
        .or(themes.first())
        .cloned()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{Background, CaptionPosition, HAlign, Theme, TransitionStyle, pick};
    use std::sync::Arc;

    #[test]
    fn caption_placement_defaults_and_round_trips() {
        // Themes saved before caption placement existed keep the caption under the text.
        let old: Theme = serde_json::from_str(r#"{"caption_size": 5.0}"#).unwrap();
        assert_eq!((old.caption_position, old.caption_align), (CaptionPosition::BelowText, None));
        let t = Theme { caption_position: CaptionPosition::Top, caption_align: Some(HAlign::Right), ..Theme::default() };
        assert_eq!(serde_json::from_str::<Theme>(&serde_json::to_string(&t).unwrap()).unwrap(), t);
    }

    #[test]
    fn easy_to_read_has_strong_contrast_and_no_italics() {
        let t = Theme::easy_to_read();
        assert!(t.bold && !t.italic && !t.secondary_italic && t.font_family.is_empty());
        assert!(t.max_text_size > Theme::default().max_text_size);
        let Background::Color(back) = t.background else { panic!("a picture behind the text") };
        // WCAG's contrast ratio; 7:1 is its stricter level.
        let light = |c: u32| {
            let part = |shift: u32| match (c >> shift & 0xff) as f32 / 255. {
                v if v <= 0.04045 => v / 12.92,
                v => ((v + 0.055) / 1.055).powf(2.4),
            };
            0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
        };
        for text in [t.text_color, t.caption_color, t.secondary_color.unwrap_or(t.text_color)] {
            assert!((light(text) + 0.05) / (light(back) + 0.05) >= 7.0, "{text:06x} on {back:06x}");
        }
    }

    #[test]
    fn secondary_style_defaults_and_round_trips() {
        // Themes saved before second languages: smaller italic lines in the text colour.
        let old: Theme = serde_json::from_str(r#"{"text_color": 1193046}"#).unwrap();
        assert_eq!((old.secondary_size, old.secondary_color, old.secondary_italic), (80.0, None, true));
        let t = Theme { secondary_size: 60.0, secondary_color: Some(0xffcc00), secondary_italic: false, ..Theme::default() };
        assert_eq!(serde_json::from_str::<Theme>(&serde_json::to_string(&t).unwrap()).unwrap(), t);
    }

    #[test]
    fn one_size_defaults_to_off_and_round_trips() {
        // Themes saved before the choice existed size each slide on its own, as new ones do.
        let old: Theme = serde_json::from_str(r#"{"max_text_size": 18.6}"#).unwrap();
        assert_eq!((old.one_size, old.max_text_size), (false, 18.6));
        let t = Theme { one_size: true, ..Theme::default() };
        assert_eq!(serde_json::from_str::<Theme>(&serde_json::to_string(&t).unwrap()).unwrap(), t);
    }

    #[test]
    fn transition_style_defaults_to_fade_and_round_trips() {
        // Themes saved before transition styles keep today's crossfade.
        let old: Theme = serde_json::from_str(r#"{"transition_ms": 800}"#).unwrap();
        assert_eq!((old.transition_style, old.transition_ms), (TransitionStyle::Fade, 800));
        let t = Theme { transition_style: TransitionStyle::Rise, ..Theme::default() };
        assert_eq!(serde_json::from_str::<Theme>(&serde_json::to_string(&t).unwrap()).unwrap(), t);
    }

    #[test]
    fn pick_falls_back_in_order() {
        let themes: Vec<Arc<Theme>> =
            (1..=3).map(|id| Arc::new(Theme { id, name: format!("t{id}"), ..Theme::default() })).collect();
        assert_eq!(pick(&themes, &[Some(3), Some(2)]).id, 3);
        assert_eq!(pick(&themes, &[None, Some(2)]).id, 2);
        assert_eq!(pick(&themes, &[Some(9), Some(2)]).id, 2);
        assert_eq!(pick(&themes, &[Some(9), None]).id, 1);
        assert_eq!(*pick(&[], &[Some(1)]), Theme::default());
    }
}
