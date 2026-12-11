//! What is on screen: shared live state, the projection window, and the slide renderer
//! used by both the output window and the operator's preview.
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::sync::Arc;

/// What the output shows. Empty `text` = cleared.
#[derive(Clone, Default, PartialEq)]
pub struct Live {
    pub text: SharedString,
    /// Reference under the text, e.g. "John 3:16 (KJV)".
    pub caption: SharedString,
    /// Small copyright line at the bottom of the screen.
    pub footer: SharedString,
    /// Every slide of the current item. The font size fits the largest of them, so it
    /// doesn't jump between slides. Empty = fit `text` alone.
    pub group: Arc<[SharedString]>,
}

pub struct OutputView {
    live: Entity<Live>,
}

impl OutputView {
    pub fn new(live: Entity<Live>, cx: &mut Context<Self>) -> Self {
        cx.observe(&live, |_, _, cx| cx.notify()).detach();
        Self { live }
    }
}

impl Render for OutputView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let live = self.live.read(cx).clone();
        render_slide(&live, window.viewport_size(), window)
    }
}

/// Black screen with white, centered text sized to fit `size`.
// TODO(polish agent): group font size, footer, shadow, margins.
pub fn render_slide(live: &Live, size: Size<Pixels>, window: &mut Window) -> Div {
    let (text, caption) = (&live.text, &live.caption);
    let (w, h) = (f32::from(size.width), f32::from(size.height));
    let text_h = if caption.is_empty() { h * 0.85 } else { h * 0.72 };
    // Slack under the 90% content width absorbs shaping/rounding differences.
    let font = fit_font(&line_ratios(text, window), w * 0.86, text_h);
    let caption_font = (h * 0.045).max(8.0);
    div()
        .size_full()
        .bg(black())
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .px(px(w * 0.05))
        .text_color(white())
        .font_family(SLIDE_FONT)
        .when(!text.is_empty(), |d| {
            d.child(
                div()
                    .w_full()
                    .text_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(font))
                    .line_height(relative(LINE_HEIGHT))
                    .child(text.clone()),
            )
        })
        .when(!text.is_empty() && !caption.is_empty(), |d| {
            d.child(
                div()
                    .mt(px(caption_font * 0.8))
                    .text_size(px(caption_font))
                    .text_color(rgb(0xbbbbbb))
                    .child(caption.clone()),
            )
        })
}

const LINE_HEIGHT: f32 = 1.2;
const SLIDE_FONT: &str = ".SystemUIFont";

/// Width of each line of `text` in ems, shaped in the slide font.
fn line_ratios(text: &str, window: &mut Window) -> Vec<f32> {
    let font = Font { weight: FontWeight::SEMIBOLD, ..font(SLIDE_FONT) };
    text.lines()
        .map(|line| {
            let run = TextRun {
                len: line.len(),
                font: font.clone(),
                color: white(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shaped = window.text_system().shape_line(line.to_string().into(), px(100.), &[run], None);
            f32::from(shaped.width) / 100.
        })
        .collect()
}

/// Largest font size (px) at which lines of the given em widths fit a `w` x `h` box.
/// Keeps each line unwrapped when that is still readable, else lets long lines wrap.
pub fn fit_font(ratios: &[f32], w: f32, h: f32) -> f32 {
    let max_size = h / 5.0; // so "Amen" isn't giant
    let n = ratios.len().max(1) as f32;
    let widest = ratios.iter().cloned().fold(0.0, f32::max);
    let unwrapped = max_size.min(h / (n * LINE_HEIGHT)).min(if widest > 0.0 { w / widest } else { f32::MAX });
    if unwrapped >= h / 14.0 {
        return unwrapped;
    }
    // Wrapping breaks at words, so leave 10% slack on the width.
    let mut size = max_size;
    while size > 6.0 {
        let lines: f32 = ratios.iter().map(|r| (r * size / (w * 0.9)).ceil().max(1.0)).sum();
        if lines * size * LINE_HEIGHT <= h {
            break;
        }
        size *= 0.95;
    }
    size
}

#[cfg(test)]
mod tests {
    use super::fit_font;

    #[test]
    fn fit_font_keeps_lyrics_unwrapped() {
        // Two lyric lines ~15 ems wide on a 1600x900 box: width-limited, no wrap.
        let size = fit_font(&[15.0, 12.0], 1600.0, 900.0);
        assert!((size - 1600.0 / 15.0).abs() < 0.01);
        // Short text is capped.
        assert_eq!(fit_font(&[2.0], 1600.0, 900.0), 180.0);
        assert!(fit_font(&[], 100.0, 100.0) > 0.0);
    }

    #[test]
    fn fit_font_wraps_long_verses() {
        // One 150-em bible verse: wrapping must kick in and still fit vertically.
        let size = fit_font(&[150.0], 1600.0, 900.0);
        assert!(size > 900.0 / 14.0 * 0.5);
        let lines = (150.0 * size / (1600.0 * 0.9)).ceil();
        assert!(lines * size * 1.2 <= 900.0);
    }
}
