//! Output layers over the slide: the audience message (alert band or ticker) and the corner
//! overlay, plus Clear background. They live in `Live.layers`, so slide changes keep them and the
//! output and the LIVE preview draw them from one source. Drawing order: background, slide text,
//! overlay, message, then Black over everything. Pure: no settings or `Db` reads while drawing.
use crate::output::Live;
use gpui_kit::prelude::*;
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// What sits over (or instead of) the slide until the operator takes it away.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layers {
    pub message: Option<Arc<Message>>,
    pub overlay: Option<Arc<Overlay>>,
    /// Clear background: black behind the text instead of the theme's colour, image or video.
    pub hide_background: bool,
}

/// An audience message as shown: its text with the placeholder filled, how it looks, and when it
/// went up (the ticker scrolls from then).
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub text: SharedString,
    pub style: MessageStyle,
    pub since: Instant,
}

/// How messages look (`message_style` setting). Sizes are shares of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MessageStyle {
    /// The band across the top of the screen, else the bottom.
    pub top: bool,
    /// Text size, % of the screen height.
    pub size: f32,
    /// Scrolls right to left instead of standing still.
    pub ticker: bool,
    /// Ticker speed, % of the screen width per second.
    pub speed: f32,
    /// Hides the message after this many minutes; 0 = stays until hidden.
    pub auto_hide: u32,
}

impl Default for MessageStyle {
    fn default() -> Self {
        Self { top: false, size: 5.0, ticker: false, speed: 12.0, auto_hide: 0 }
    }
}

impl MessageStyle {
    pub const SIZES: (f32, f32) = (2.0, 12.0);
    pub const SPEEDS: (f32, f32) = (2.0, 40.0);

    /// The `message_style` setting; missing or unreadable is the default, values clamped.
    pub fn parse(json: Option<&str>) -> MessageStyle {
        let s: MessageStyle = json.and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default();
        MessageStyle {
            size: s.size.clamp(Self::SIZES.0, Self::SIZES.1),
            speed: s.speed.clamp(Self::SPEEDS.0, Self::SPEEDS.1),
            auto_hide: s.auto_hide.min(240),
            ..s
        }
    }
}

/// A saved message: a name for the list and its text, which may hold one `{}` placeholder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub name: String,
    pub text: String,
}

/// The `messages` setting: the saved messages, or two examples until it has been saved once (an
/// unreadable value too, so the dialog is never empty by accident).
pub fn parse_saved(json: Option<&str>) -> Vec<Saved> {
    json.and_then(|j| serde_json::from_str(j).inspect_err(|e| log::error!("messages setting: {e}")).ok())
        .unwrap_or_else(|| {
            let saved = |name: &str, text: &str| Saved { name: name.into(), text: text.into() };
            vec![
                saved("Nursery", "Parent of child {} please come to the nursery"),
                saved("Car lights", "The car with licence plate {} has its lights on"),
            ]
        })
}

/// The text to show: `text` with its `{}` replaced by `value`. None when there is nothing to show
/// or the placeholder still needs filling.
pub fn fill(text: &str, value: &str) -> Option<String> {
    let (text, value) = (text.trim(), value.trim());
    match text.contains("{}") {
        _ if text.is_empty() => None,
        true if value.is_empty() => None,
        true => Some(text.replacen("{}", value, 1)),
        false => Some(text.to_string()),
    }
}

/// The corner the overlay sits in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

impl Corner {
    pub const ALL: [(Corner, &'static str); 4] = [
        (Corner::TopLeft, "Top left"),
        (Corner::TopRight, "Top right"),
        (Corner::BottomLeft, "Bottom left"),
        (Corner::BottomRight, "Bottom right"),
    ];

    pub fn label(self) -> &'static str {
        Self::ALL.iter().find(|(c, _)| *c == self).map_or("", |(_, l)| l)
    }
}

/// The corner overlay (`overlay` setting): one image in the media folder. Stored by file name;
/// `parse` makes it absolute, `to_setting` stores the name again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Overlay {
    /// Empty = no image chosen.
    pub image: PathBuf,
    pub corner: Corner,
    /// Height, % of the screen height. The width follows the image.
    pub size: f32,
    /// Gap to the screen's edges, % of the screen height on both sides.
    pub margin: f32,
    /// 0 to 1.
    pub opacity: f32,
}

impl Default for Overlay {
    fn default() -> Self {
        Self { image: PathBuf::new(), corner: Corner::default(), size: 12.0, margin: 4.0, opacity: 0.8 }
    }
}

impl Overlay {
    pub const SIZES: (f32, f32) = (3.0, 50.0);
    pub const MARGINS: (f32, f32) = (0.0, 20.0);
    pub const OPACITIES: (f32, f32) = (0.1, 1.0);

    /// The `overlay` setting with its image resolved in `media`; missing or unreadable is the
    /// default (no image), values clamped.
    pub fn parse(json: Option<&str>, media: &Path) -> Overlay {
        let o: Overlay = json.and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default();
        Overlay {
            image: if o.image.as_os_str().is_empty() { PathBuf::new() } else { media.join(&o.image) },
            size: o.size.clamp(Self::SIZES.0, Self::SIZES.1),
            margin: o.margin.clamp(Self::MARGINS.0, Self::MARGINS.1),
            opacity: o.opacity.clamp(Self::OPACITIES.0, Self::OPACITIES.1),
            ..o
        }
    }

    /// The setting's value: the image by file name, so a moved or restored library finds it.
    pub fn to_setting(&self) -> String {
        let image = self.image.file_name().map(PathBuf::from).unwrap_or_default();
        serde_json::to_string(&Overlay { image, ..self.clone() }).unwrap_or_default()
    }

    pub fn has_image(&self) -> bool {
        !self.image.as_os_str().is_empty()
    }

    /// Distance from each edge (top, right, bottom, left; None = not pinned to it) and the
    /// height, in px on a screen `h` px tall.
    pub fn place(&self, h: f32) -> ([Option<f32>; 4], f32) {
        let m = Some(h * self.margin / 100.);
        let edges = match self.corner {
            Corner::TopLeft => [m, None, None, m],
            Corner::TopRight => [m, m, None, None],
            Corner::BottomLeft => [None, None, m, m],
            Corner::BottomRight => [None, m, m, None],
        };
        (edges, h * self.size / 100.)
    }
}

/// Clear all (⇧Esc): no text, background, message or overlay. Black stays, and so does the theme,
/// which the background comes back in.
pub fn clear_all(live: &Live) -> Live {
    let layers = Layers { message: None, overlay: None, hide_background: true };
    Live { theme: live.theme.clone(), black: live.black, layers, ..Live::default() }
}

/// The ticker text's left edge, px from the band's left, `secs` after it started: it comes in at
/// the right edge, crosses at `speed` px a second, leaves at the left and comes round again.
pub fn ticker_x(secs: f32, speed: f32, band_w: f32, text_w: f32) -> f32 {
    let lap = band_w + text_w;
    if lap <= 0.0 || speed <= 0.0 {
        return 0.0;
    }
    band_w - (secs * speed) % lap
}

// ---- drawing ---------------------------------------------------------------------------

/// The overlay image on a transparent layer filling `size`.
pub fn render_overlay(o: &Overlay, size: Size<Pixels>) -> Div {
    let ([top, right, bottom, left], height) = o.place(f32::from(size.height));
    let image = img(o.image.clone()).h(px(height)).opacity(o.opacity);
    let placed = div()
        .absolute()
        .when_some(top, |d, v| d.top(px(v)))
        .when_some(right, |d, v| d.right(px(v)))
        .when_some(bottom, |d, v| d.bottom(px(v)))
        .when_some(left, |d, v| d.left(px(v)))
        .child(image);
    div().size_full().relative().child(placed)
}

/// The message band on a transparent layer filling `size`: white text on a translucent dark band
/// across the top or bottom. A ticker scrolls (asking for the next frame); with Reduce Motion it
/// stands still, wrapped to two lines at most.
pub fn render_message(m: &Message, size: Size<Pixels>, window: &mut Window, cx: &App) -> Div {
    let (w, h) = (f32::from(size.width), f32::from(size.height));
    let text_size = h * m.style.size / 100.;
    let pad = text_size * 0.35;
    let band = div()
        .absolute()
        .left_0()
        .right_0()
        .map(|d| if m.style.top { d.top_0() } else { d.bottom_0() })
        .bg(black().opacity(0.72))
        .text_color(white())
        .font_family(".SystemUIFont")
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(text_size))
        .line_height(relative(1.25));
    let band = if m.style.ticker && !cx.reduce_motion() {
        let line: SharedString = m.text.split_whitespace().collect::<Vec<_>>().join(" ").into();
        let text_w = text_width(&line, text_size, window);
        let x = ticker_x(m.since.elapsed().as_secs_f32(), w * m.style.speed / 100., w, text_w);
        window.request_animation_frame();
        band.h(px(text_size * 1.25 + 2. * pad))
            .overflow_hidden()
            .child(div().absolute().top(px(pad)).left(px(x)).w(px(text_w.ceil() + 2.)).whitespace_nowrap().child(line))
    } else {
        band.py(px(pad)).px(px(w * 0.03)).child(div().w_full().text_center().line_clamp(2).child(m.text.clone()))
    };
    div().size_full().relative().child(band)
}

/// Width in px of `text` on one line, `size` px tall, in the band's font.
fn text_width(text: &SharedString, size: f32, window: &Window) -> f32 {
    let run = TextRun {
        len: text.len(),
        font: Font { weight: FontWeight::SEMIBOLD, ..font(".SystemUIFont") },
        color: white(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(window.text_system().shape_line(text.clone(), px(size), &[run], None).width)
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` macro would replace `#[test]`.
    use super::{Corner, Layers, Message, MessageStyle, Overlay, Saved, clear_all, fill, parse_saved, ticker_x};
    use crate::output::Live;
    use crate::theme::Theme;
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Instant;

    #[test]
    fn the_placeholder_is_filled_once() {
        assert_eq!(fill("Parent of child {} please come", " 42 ").as_deref(), Some("Parent of child 42 please come"));
        assert_eq!(fill("Parent of child {} please come", "  "), None);
        assert_eq!(fill("  Service starts soon ", ""), Some("Service starts soon".into()));
        assert_eq!(fill("   ", "42"), None);
        // One placeholder: a second {} stays as typed.
        assert_eq!(fill("{} and {}", "A").as_deref(), Some("A and {}"));
    }

    #[test]
    fn saved_messages_parse_and_fall_back() {
        let saved = vec![Saved { name: "Fire".into(), text: "Please leave by the side doors".into() }];
        let json = serde_json::to_string(&saved).unwrap();
        assert_eq!(parse_saved(Some(&json)), saved);
        // Deleting every message keeps the list empty.
        assert!(parse_saved(Some("[]")).is_empty());
        // Never saved, or unreadable: the examples, one of them with a placeholder.
        let examples = parse_saved(None);
        assert_eq!(examples.len(), 2);
        assert!(examples[0].text.contains("{}"));
        assert_eq!(parse_saved(Some("not json")), examples);
    }

    #[test]
    fn message_style_parses_with_defaults_and_clamps() {
        assert_eq!(MessageStyle::parse(None), MessageStyle::default());
        assert_eq!(MessageStyle::parse(Some("{")), MessageStyle::default());
        let s = MessageStyle::parse(Some(r#"{"top":true,"size":40,"speed":0,"ticker":true}"#));
        assert_eq!(s, MessageStyle { top: true, size: 12.0, ticker: true, speed: 2.0, auto_hide: 0 });
        let s = MessageStyle { auto_hide: 5, ..MessageStyle::default() };
        assert_eq!(MessageStyle::parse(Some(&serde_json::to_string(&s).unwrap())), s);
    }

    #[test]
    fn overlay_is_stored_by_name_and_resolved_in_media() {
        let media = Path::new("/lib/media");
        let o = Overlay { image: media.join("logo.png"), corner: Corner::TopLeft, ..Overlay::default() };
        let stored = o.to_setting();
        assert!(stored.contains("\"logo.png\"") && stored.contains("top_left"), "{stored}");
        assert_eq!(Overlay::parse(Some(&stored), media), o);
        // A library moved elsewhere finds the image in its own media folder.
        assert_eq!(Overlay::parse(Some(&stored), Path::new("/new/media")).image, Path::new("/new/media/logo.png"));
        let none = Overlay::parse(None, media);
        assert!(!none.has_image());
        assert_eq!(Overlay::parse(Some(&none.to_setting()), media), none);
        let wild = Overlay::parse(Some(r#"{"size":90,"margin":-1,"opacity":3}"#), media);
        assert_eq!((wild.size, wild.margin, wild.opacity), (50.0, 0.0, 1.0));
    }

    #[test]
    fn overlay_sits_in_its_corner_as_shares_of_the_screen() {
        let at = |corner| Overlay { corner, size: 10.0, margin: 5.0, ..Overlay::default() }.place(1080.0);
        let m = Some(54.0);
        assert_eq!(at(Corner::TopLeft), ([m, None, None, m], 108.0));
        assert_eq!(at(Corner::TopRight), ([m, m, None, None], 108.0));
        assert_eq!(at(Corner::BottomLeft), ([None, None, m, m], 108.0));
        assert_eq!(at(Corner::BottomRight), ([None, m, m, None], 108.0));
        // A preview a sixth the size places it a sixth as far: the same share of the screen.
        let (edges, height) = Overlay { corner: Corner::TopRight, ..Overlay::default() }.place(180.0);
        assert_eq!((edges[0], height), (Some(7.2), 21.6));
    }

    #[test]
    fn the_ticker_enters_right_crosses_and_comes_round() {
        // 1000 px band, 500 px text, 250 px a second: one lap is 6 s.
        assert_eq!(ticker_x(0.0, 250.0, 1000.0, 500.0), 1000.0);
        assert_eq!(ticker_x(2.0, 250.0, 1000.0, 500.0), 500.0);
        assert_eq!(ticker_x(5.9, 250.0, 1000.0, 500.0), 1000.0 - 1475.0);
        assert_eq!(ticker_x(6.0, 250.0, 1000.0, 500.0), 1000.0);
        assert_eq!(ticker_x(8.0, 250.0, 1000.0, 500.0), 500.0);
        // Nothing to scroll, or no speed: stands at the left.
        assert_eq!(ticker_x(3.0, 0.0, 1000.0, 500.0), 0.0);
        assert_eq!(ticker_x(3.0, 250.0, 0.0, 0.0), 0.0);
    }

    #[test]
    fn clear_all_keeps_black_and_the_theme() {
        let theme = Arc::new(Theme { id: 7, ..Theme::default() });
        let overlay = Some(Arc::new(Overlay { image: "/m/bug.png".into(), ..Overlay::default() }));
        let message = Some(Arc::new(Message { text: "Hi".into(), style: MessageStyle::default(), since: Instant::now() }));
        let live = Live {
            text: "Amazing grace".into(),
            caption: "Verse 1".into(),
            footer: "© 1779".into(),
            theme: theme.clone(),
            black: true,
            layers: Layers { message, overlay, hide_background: false },
            ..Live::default()
        };
        let cleared = clear_all(&live);
        assert!(cleared.text.is_empty() && cleared.caption.is_empty() && cleared.footer.is_empty());
        assert!(cleared.black && Arc::ptr_eq(&cleared.theme, &theme));
        assert_eq!(cleared.layers, Layers { message: None, overlay: None, hide_background: true });
        // Again changes nothing.
        assert!(clear_all(&cleared) == cleared);
    }
}
