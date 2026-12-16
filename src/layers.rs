//! Output layers over the slide: the audience message (alert band or ticker), the corner overlay
//! and live captions of the sermon, plus Clear background. They live in `Live.layers`, so slide
//! changes keep them and the output and the LIVE preview draw them from one source. Drawing order:
//! background, slide text, overlay, message, captions, then Black over everything. Pure: no
//! settings or `Db` reads while drawing.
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
    /// Live captions of what the Sermon Listener hears; None = captions off.
    pub captions: Option<Arc<Captions>>,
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
                // Examples in the language showing; once saved they are the user's.
                saved(&t!("Nursery"), &t!("Parent of child {} please come to the nursery")),
                saved(&t!("Car lights"), &t!("The car with licence plate {} has its lights on")),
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
    /// With translation keys for their names (`t!(label)` shows one).
    pub const ALL: [(Corner, &'static str); 4] = [
        (Corner::TopLeft, tk!("Top left")),
        (Corner::TopRight, tk!("Top right")),
        (Corner::BottomLeft, tk!("Bottom left")),
        (Corner::BottomRight, tk!("Bottom right")),
    ];

    /// The name's translation key.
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

/// Captions as shown: the recognizer's text, in memory only, and how it looks. Each request's text
/// is kept apart so its lines stay put when the recognizer chains to the next request.
#[derive(Clone, Debug, PartialEq)]
pub struct Captions {
    /// What the request before the running one heard.
    pub previous: SharedString,
    /// What the running request has heard so far.
    pub current: SharedString,
    pub style: CaptionStyle,
}

/// How captions look (`captions` setting). Sizes are shares of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptionStyle {
    /// Lines shown, 1 to 3; older ones scroll off the top.
    pub lines: u8,
    /// Text size, % of the screen height.
    pub size: f32,
    /// At the top of the screen, else the bottom.
    pub top: bool,
    /// The background behind each line, 0 to 1.
    pub opacity: f32,
    /// The stage display shows them too.
    pub stage: bool,
}

impl Default for CaptionStyle {
    fn default() -> Self {
        Self { lines: 2, size: 4.5, top: false, opacity: 0.7, stage: false }
    }
}

impl CaptionStyle {
    pub const LINES: (u8, u8) = (1, 3);
    pub const SIZES: (f32, f32) = (2.0, 10.0);
    pub const OPACITIES: (f32, f32) = (0.0, 1.0);

    /// The `captions` setting; missing or unreadable is the default, values clamped.
    pub fn parse(json: Option<&str>) -> CaptionStyle {
        let s: CaptionStyle = json.and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default();
        CaptionStyle {
            lines: s.lines.clamp(Self::LINES.0, Self::LINES.1),
            size: s.size.clamp(Self::SIZES.0, Self::SIZES.1),
            opacity: s.opacity.clamp(Self::OPACITIES.0, Self::OPACITIES.1),
            ..s
        }
    }
}

/// `text` cut wherever a line may end, by the rules GPUI wraps text by: after spaces and hyphens, and between Chinese
/// or Japanese characters, though never before closing punctuation. A piece keeps the spaces after it.
pub fn pieces(text: &str) -> Vec<&str> {
    let ends = icu_segmenter::LineSegmenter::new_for_non_complex_scripts(Default::default()).segment_str(text);
    let mut from = 0;
    ends.filter_map(|to| {
        let piece = &text[from..to];
        from = to;
        (!piece.is_empty()).then_some(piece)
    })
    .collect()
}

/// `text` broken into lines at most `max` wide where a line may end (`pieces`): `width` measures a piece without its
/// spaces, a space is `space` wide. A piece wider than `max` gets a line of its own.
pub fn wrap(text: &str, max: f32, space: f32, width: impl Fn(&str) -> f32) -> Vec<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut lines: Vec<String> = vec![];
    // The last line's width, with the space after it.
    let mut line_w = 0.0;
    for piece in pieces(&text) {
        let word = piece.trim_end();
        let w = width(word);
        match lines.last_mut() {
            Some(line) if line_w + w <= max => line.push_str(piece),
            _ => {
                lines.push(piece.to_string());
                line_w = 0.0;
            }
        }
        line_w += if word.len() < piece.len() { w + space } else { w };
    }
    for line in &mut lines {
        line.truncate(line.trim_end().len());
    }
    lines
}

/// A text wrapped by `wrap`, kept so the next draw costs nothing while it stays the same, and only
/// its last lines while it grows at its end, as a request's text does word by word.
#[derive(Default)]
struct Wrapped {
    text: SharedString,
    lines: Vec<String>,
}

impl Wrapped {
    /// `wrap(text, max, space, width)`, the lines `wrap` would give. Greedy breaks before the last
    /// two lines can't move when words are added (the last word may have been half heard), so a
    /// text that starts with the one wrapped last keeps those lines and wraps the rest.
    fn wrap(&mut self, text: &SharedString, max: f32, space: f32, width: impl Fn(&str) -> f32) -> &[String] {
        if *text != self.text {
            let kept = if text.starts_with(self.text.as_str()) { self.lines.len().saturating_sub(2) } else { 0 };
            self.lines.truncate(kept);
            // The lines hold the text's characters, but not all its spaces: the rest starts after as many.
            let solid = |t: &str| t.chars().filter(|c| !c.is_whitespace()).count();
            let kept: usize = self.lines.iter().map(|l| solid(l)).sum();
            let rest = text.char_indices().filter(|(_, c)| !c.is_whitespace()).nth(kept).map_or("", |(at, _)| &text[at..]);
            self.lines.extend(wrap(rest, max, space, width));
            self.text = text.clone();
        }
        &self.lines
    }
}

thread_local! {
    /// Each request's text wrapped (previous, current), per line width in ems: the output, the
    /// LIVE preview and the stage may each have their own. Captions keep to one font, measured in
    /// ems, so the width is all that differs between them.
    static CAPTION_LINES: std::cell::RefCell<std::collections::HashMap<u32, [Wrapped; 2]>> = Default::default();
}

/// The caption lines on screen: each request's text wrapped on its own, then the last
/// `style.lines`. When the recognizer chains, the running request's text becomes the previous one
/// unchanged, so the lines stay exactly where they were: no jump, no blank. Wrapped from what an
/// earlier draw wrapped where it can be (`Wrapped`).
fn caption_lines(c: &Captions, max: f32, space: f32, width: impl Fn(&str) -> f32) -> Vec<String> {
    CAPTION_LINES.with_borrow_mut(|kept| {
        if kept.len() >= 8 && !kept.contains_key(&max.to_bits()) {
            kept.clear();
        }
        let [previous, current] = kept.entry(max.to_bits()).or_default();
        let current = current.wrap(&c.current, max, space, &width);
        let previous = previous.wrap(&c.previous, max, space, &width);
        let mut lines: Vec<String> = previous.iter().chain(current).rev().take(c.style.lines.into()).cloned().collect();
        lines.reverse();
        lines
    })
}

/// Gap between the captions and the screen's edge, % of the screen height.
const CAPTION_MARGIN: f32 = 5.0;
/// Gap between the captions and a message band on the same edge, % of the screen height.
const CAPTION_GAP: f32 = 1.5;

/// The captions' distance in px from their edge of a screen `h` px tall. A message band on the
/// same edge (`band`: top?, height px) pushes them past it, so both stay readable; one on the
/// other edge changes nothing.
pub fn captions_offset(top: bool, h: f32, band: Option<(bool, f32)>) -> f32 {
    match band {
        Some((band_top, band_h)) if band_top == top => band_h + h * CAPTION_GAP / 100.,
        _ => h * CAPTION_MARGIN / 100.,
    }
}

/// The message band's height in px on a screen `h` px tall, with `lines` lines of text (the
/// ticker one, a still message at most two): `render_message`'s line height and padding.
pub fn band_height(style: &MessageStyle, h: f32, lines: u32) -> f32 {
    let text_size = h * style.size / 100.;
    text_size * 1.25 * lines.clamp(1, 2) as f32 + 2. * text_size * BAND_PAD
}

/// The message band's padding above and below the text, in text sizes.
const BAND_PAD: f32 = 0.35;

/// Clear all (⇧Esc): no text, background, message, overlay or captions (listening goes on). Black
/// stays, and so do the theme and `prose`, which say what background comes back on each output.
pub fn clear_all(live: &Live) -> Live {
    let layers = Layers { message: None, overlay: None, hide_background: true, captions: None };
    Live { theme: live.theme.clone(), prose: live.prose, black: live.black, layers, ..Live::default() }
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
    let pad = text_size * BAND_PAD;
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
        let (line, text_w) = ticker_line(&m.text, text_size, window);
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

/// The captions on a transparent layer filling `size`: white text, each line on its own translucent
/// dark strip, left-aligned in a centred column so the line being spoken grows without shifting.
/// They sit above (or below) a message band on the same edge.
pub fn render_captions(c: &Captions, message: Option<&Message>, size: Size<Pixels>, window: &mut Window, cx: &App) -> Div {
    let (w, h) = (f32::from(size.width), f32::from(size.height));
    let text_size = h * c.style.size / 100.;
    let pad = text_size * 0.3;
    // Measured in ems, so the LIVE preview breaks lines where the output does; 3% slack for shaping.
    let em = |t: &str| text_width(&SharedString::from(t.to_string()), 100., window) / 100.;
    let max = ((w * 0.9 - 2. * pad) / text_size * 0.97).max(1.);
    let lines = caption_lines(c, max, em(" "), em);
    let band = message.map(|m| {
        let lines = if m.style.ticker && !cx.reduce_motion() {
            1
        } else {
            let text_w = text_width(&m.text, h * m.style.size / 100., window);
            (text_w / (w * 0.94)).ceil() as u32
        };
        (m.style.top, band_height(&m.style, h, lines))
    });
    let offset = captions_offset(c.style.top, h, band);
    let column = div()
        .flex()
        .flex_col()
        .absolute()
        .left(px(w * 0.05))
        .right(px(w * 0.05))
        .items_start()
        .map(|d| if c.style.top { d.top(px(offset)) } else { d.bottom(px(offset)) })
        .text_color(white())
        .font_family(".SystemUIFont")
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(text_size))
        .line_height(relative(1.25))
        .children(lines.into_iter().map(|line| {
            div().px(px(pad)).bg(black().opacity(c.style.opacity)).whitespace_nowrap().child(line)
        }));
    div().size_full().relative().child(column)
}

/// The ticker's text on one line and its width at `size` px, worked out once rather than every frame.
fn ticker_line(text: &SharedString, size: f32, window: &Window) -> (SharedString, f32) {
    type Line = (SharedString, u32, SharedString, f32);
    thread_local! {
        /// The last few, as (text, size, line, width): an output and the LIVE preview each have one.
        static LINES: std::cell::RefCell<Vec<Line>> = const { std::cell::RefCell::new(vec![]) };
    }
    let found = |lines: &Vec<Line>| {
        lines.iter().find(|l| l.0 == *text && l.1 == size.to_bits()).map(|l| (l.2.clone(), l.3))
    };
    if let Some(hit) = LINES.with_borrow(found) {
        return hit;
    }
    let line: SharedString = text.split_whitespace().collect::<Vec<_>>().join(" ").into();
    let width = text_width(&line, size, window);
    LINES.with_borrow_mut(|lines| {
        if lines.len() == 4 {
            lines.remove(0);
        }
        lines.push((text.clone(), size.to_bits(), line.clone(), width));
    });
    (line, width)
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
    use super::{
        CaptionStyle, Captions, Corner, Layers, Message, MessageStyle, Overlay, Saved, band_height, caption_lines,
        captions_offset, clear_all, fill, parse_saved, ticker_x, wrap,
    };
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
            layers: Layers { message, overlay, hide_background: false, captions: Some(Arc::new(captions("Amen", ""))) },
            ..Live::default()
        };
        let cleared = clear_all(&live);
        assert!(cleared.text.is_empty() && cleared.caption.is_empty() && cleared.footer.is_empty());
        assert!(cleared.black && Arc::ptr_eq(&cleared.theme, &theme));
        // Captions go too; listening goes on in the operator.
        assert_eq!(cleared.layers, Layers { message: None, overlay: None, hide_background: true, captions: None });
        // Again changes nothing.
        assert!(clear_all(&cleared) == cleared);
    }

    fn captions(previous: &str, current: &str) -> Captions {
        Captions { previous: previous.into(), current: current.into(), style: CaptionStyle::default() }
    }

    /// One unit per character, a space one unit: lines of at most `max` characters.
    fn chars(t: &str) -> f32 {
        t.chars().count() as f32
    }

    #[test]
    fn caption_style_parses_with_defaults_and_clamps() {
        assert_eq!(CaptionStyle::parse(None), CaptionStyle::default());
        assert_eq!(CaptionStyle::parse(Some("nope")), CaptionStyle::default());
        let s = CaptionStyle::parse(Some(r#"{"lines":9,"size":50,"opacity":-1,"top":true}"#));
        assert_eq!(s, CaptionStyle { lines: 3, size: 10.0, top: true, opacity: 0.0, stage: false });
        assert_eq!(CaptionStyle::parse(Some(r#"{"lines":0}"#)).lines, 1);
        let s = CaptionStyle { lines: 1, stage: true, ..CaptionStyle::default() };
        assert_eq!(CaptionStyle::parse(Some(&serde_json::to_string(&s).unwrap())), s);
    }

    #[test]
    fn words_wrap_at_spaces() {
        assert_eq!(wrap("the grace of God has appeared", 12.0, 1.0, chars), ["the grace of", "God has", "appeared"]);
        assert_eq!(wrap("  ", 12.0, 1.0, chars), Vec::<String>::new());
        // A word too long for a line stands alone.
        assert_eq!(wrap("a unquestionably b", 5.0, 1.0, chars), ["a", "unquestionably", "b"]);
    }

    #[test]
    fn chinese_and_japanese_wrap_between_characters() {
        assert_eq!(wrap("神爱世人，甚至将他的独生子赐给他们", 6.0, 1.0, chars), ["神爱世人，甚", "至将他的独生", "子赐给他们"]);
        // Closing punctuation never starts a line: the character before it comes along.
        assert_eq!(wrap("神は世を愛された。それほどに", 8.0, 1.0, chars), ["神は世を愛され", "た。それほどに"]);
        // A Latin word among the characters stays whole.
        assert_eq!(wrap("耶稣说 Amen Amen 我告诉你们", 9.0, 1.0, chars), ["耶稣说 Amen", "Amen 我告诉你", "们"]);
    }

    #[test]
    fn captions_keep_the_last_lines_and_older_words_scroll_off() {
        let mut c = captions("", "for God so loved the world that he gave");
        c.style.lines = 2;
        assert_eq!(caption_lines(&c, 12.0, 1.0, chars), ["world that", "he gave"]);
        // The next word arrives: the bottom line grows, then rolls up when full.
        c.current = "for God so loved the world that he gave his".into();
        assert_eq!(caption_lines(&c, 12.0, 1.0, chars), ["world that", "he gave his"]);
        c.current = "for God so loved the world that he gave his only".into();
        assert_eq!(caption_lines(&c, 12.0, 1.0, chars), ["he gave his", "only"]);
        c.style.lines = 3;
        assert_eq!(caption_lines(&c, 12.0, 1.0, chars), ["world that", "he gave his", "only"]);
        assert!(caption_lines(&captions("", ""), 12.0, 1.0, chars).is_empty());
    }

    #[test]
    fn kept_lines_are_the_lines() {
        use super::Wrapped;
        let speech = "for God so loved the world that he gave his only begotten Son that whosoever believeth";
        let measured = std::cell::Cell::new(0);
        let width = |t: &str| {
            measured.set(measured.get() + 1);
            chars(t)
        };
        // Word by word, each word heard half first, a revision, then a new request.
        let mut said: Vec<String> = vec![];
        for (i, word) in speech.split(' ').enumerate() {
            let before = said.last().map_or(String::new(), |s| s.clone() + " ");
            said.push(before.clone() + &word[..word.len().div_ceil(2)]);
            said.push(before + word);
            if i == 9 {
                said.push("for God so loved the world, that he gave".into());
            }
        }
        for max in [12.0, 30.0] {
            let mut kept = Wrapped::default();
            for text in &said {
                let text: gpui_kit::SharedString = text.clone().into();
                measured.set(0);
                let whole = wrap(&text, max, 1.0, chars);
                assert_eq!(kept.wrap(&text, max, 1.0, width), whole, "{text:?} in {max}");
                // Growing at its end, only words of its last lines are measured again (the revision: all).
                let tail: usize = whole.iter().rev().take(3).map(|l| l.split(' ').count()).sum();
                assert!(measured.get() <= tail || text.contains(','), "{text:?}: {} measured", measured.get());
                assert_eq!(kept.wrap(&text, max, 1.0, width), wrap(&text, max, 1.0, chars));
            }
        }
        // Without spaces, character by character: the same lines, measuring only the last ones again.
        let speech = "神は、実に、そのひとり子をお与えになったほどに、世を愛された。それは御子を信じる者が、一人として滅びることなく";
        let mut kept = Wrapped::default();
        for (end, _) in speech.char_indices().skip(1) {
            let text: gpui_kit::SharedString = speech[..end].to_string().into();
            measured.set(0);
            assert_eq!(kept.wrap(&text, 9.0, 1.0, width), wrap(&text, 9.0, 1.0, chars), "{text:?}");
            assert!(measured.get() <= 27, "{text:?}: {} measured", measured.get());
        }
        // As shown: the same lines as wrapping both requests whole, every time.
        for lines in [1, 3] {
            for (previous, current) in [("", "and so we come"), ("earlier words here and more", "and so we come to the end"), ("x y", "")] {
                let mut c = captions(previous, current);
                c.style.lines = lines;
                let mut whole = wrap(previous, 12.0, 1.0, chars);
                whole.extend(wrap(current, 12.0, 1.0, chars));
                assert_eq!(caption_lines(&c, 12.0, 1.0, chars), whole.split_off(whole.len().saturating_sub(lines.into())));
            }
        }
    }

    #[test]
    fn chaining_requests_leaves_the_lines_where_they_were() {
        // The running request ends: its text becomes the previous one and the next starts empty.
        let before = captions("earlier words here", "and so we come to the end");
        let after = captions("and so we come to the end", "");
        let lines = caption_lines(&before, 12.0, 1.0, chars);
        assert_eq!(lines, caption_lines(&after, 12.0, 1.0, chars));
        assert_eq!(lines, ["come to the", "end"]);
        // The next request's first words start a line of their own below.
        let next = captions("and so we come to the end", "amen");
        assert_eq!(caption_lines(&next, 12.0, 1.0, chars), ["end", "amen"]);
    }

    #[test]
    fn captions_stack_past_a_message_on_the_same_edge() {
        // Alone: 5% of the screen height from their edge.
        assert_eq!(captions_offset(false, 1000.0, None), 50.0);
        assert_eq!(captions_offset(true, 1000.0, None), 50.0);
        // A message band on the other edge changes nothing.
        assert_eq!(captions_offset(false, 1000.0, Some((true, 80.0))), 50.0);
        // On the same edge: just past the band.
        assert_eq!(captions_offset(false, 1000.0, Some((false, 80.0))), 95.0);
        assert_eq!(captions_offset(true, 1000.0, Some((true, 120.0))), 135.0);
        // The band's height follows the message size and its lines, at most two.
        let style = MessageStyle { size: 4.0, ..MessageStyle::default() };
        assert!((band_height(&style, 1000.0, 1) - 78.0).abs() < 1e-3);
        assert!((band_height(&style, 1000.0, 2) - 128.0).abs() < 1e-3);
        assert_eq!(band_height(&style, 1000.0, 7), band_height(&style, 1000.0, 2));
        assert_eq!(band_height(&style, 1000.0, 0), band_height(&style, 1000.0, 1));
    }
}
