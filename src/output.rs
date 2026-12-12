//! What is on screen: shared live state, the projection window, and the slide renderer
//! used by both the output window and the operator's preview.
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What the output shows. Empty `text` = cleared (caption and footer hidden too).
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
    shown: Live,
    /// The slide being faded out, and when the fade started.
    prev: Option<(Live, Instant)>,
}

const FADE: Duration = Duration::from_millis(400);

impl OutputView {
    pub fn new(live: Entity<Live>, cx: &mut Context<Self>) -> Self {
        cx.observe(&live, |this, live, cx| {
            let new = live.read(cx).clone();
            if new != this.shown {
                this.prev = Some((std::mem::replace(&mut this.shown, new), Instant::now()));
                cx.notify();
            }
        })
        .detach();
        let shown = live.read(cx).clone();
        Self { shown, prev: None }
    }
}

impl Render for OutputView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = window.viewport_size();
        let t = match &self.prev {
            Some((_, start)) if !cx.reduce_motion() => start.elapsed().as_secs_f32() / FADE.as_secs_f32(),
            _ => 1.0,
        };
        if t >= 1.0 {
            self.prev = None;
        } else {
            window.request_animation_frame();
        }
        // The new slide (opaque black) fades in over the old one, so there is never a dip to black.
        div()
            .size_full()
            .relative()
            .bg(black())
            .when_some(self.prev.as_ref(), |d, (old, _)| d.child(render_slide(old, size, window).absolute().inset_0()))
            .child(render_slide(&self.shown, size, window).absolute().inset_0().opacity(ease_in_out(t.min(1.0))))
    }
}

const LINE_HEIGHT: f32 = 1.2;
const SLIDE_FONT: &str = ".SystemUIFont";
const SLIDE_WEIGHT: FontWeight = FontWeight::BOLD;

/// Black screen with white, centered text sized to fit `size`. Everything is a proportion
/// of `size`, so the operator's small previews look exactly like the output.
/// Stretch a window over its whole screen, menu bar included. GPUI gives "borderless"
/// windows a hidden title bar, and AppKit keeps titled windows below the menu bar.
#[cfg(target_os = "macos")]
pub fn cover_screen(window: &Window) {
    use objc2_app_kit::{NSView, NSWindowStyleMask};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return };
    // SAFETY: GPUI's AppKit handle is its live content NSView, and we are on the main thread.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    let Some(ns_window) = view.window() else { return };
    let Some(screen) = ns_window.screen() else { return };
    ns_window.setStyleMask(NSWindowStyleMask::Borderless);
    ns_window.setFrame_display(screen.frame(), true);
}

pub fn render_slide(live: &Live, size: Size<Pixels>, window: &mut Window) -> Div {
    let (w, h) = (f32::from(size.width), f32::from(size.height));
    let (margin_x, margin_y) = (w * 0.026, h * 0.08);
    let bottom = if live.footer.is_empty() { margin_y } else { h * 0.10 };
    let caption_size = h * 0.045;
    let caption_h = if live.caption.is_empty() { 0.0 } else { caption_size * (LINE_HEIGHT + 0.6) };
    // 4% slack under the box width absorbs shaping/rounding differences.
    let (box_w, box_h) = ((w - 2.0 * margin_x) * 0.96, h - margin_y - bottom - caption_h);
    let max = h * 0.093;
    let fit = |text: &str| fit_font(&line_ratios(text, window), box_w, box_h, max);
    let font = live.group.iter().map(|t| fit(t)).fold(fit(&live.text), f32::min);
    let shadow = h * 0.002;

    div()
        .size_full()
        .relative()
        .overflow_hidden()
        .bg(black())
        .text_color(white())
        .font_family(SLIDE_FONT)
        .child(
            div()
                .absolute()
                .top(px(margin_y))
                .bottom(px(bottom))
                .left(px(margin_x))
                .right(px(margin_x))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .when(!live.text.is_empty(), |d| {
                    d.child(
                        shadowed(&live.text, shadow)
                            .font_weight(SLIDE_WEIGHT)
                            .text_size(px(font))
                            .line_height(relative(LINE_HEIGHT)),
                    )
                })
                .when(!live.text.is_empty() && !live.caption.is_empty(), |d| {
                    d.child(
                        shadowed(&live.caption, shadow)
                            .mt(px(caption_size * 0.6))
                            .text_size(px(caption_size))
                            .line_height(relative(LINE_HEIGHT))
                            .text_color(rgb(0xbbbbbb)),
                    )
                }),
        )
        .when(!live.text.is_empty() && !live.footer.is_empty(), |d| {
            d.child(
                div()
                    .absolute()
                    .bottom_0()
                    .left(px(margin_x))
                    .right(px(margin_x))
                    .h(px(bottom))
                    .flex()
                    .items_center()
                    .child(
                        shadowed(&live.footer, shadow)
                            .text_size(px(h * 0.027))
                            .line_height(relative(LINE_HEIGHT))
                            .text_color(white().opacity(0.8)),
                    ),
            )
        })
}

/// Centered `text` over a black copy of itself. GPUI has no text-shadow; the copy shares the
/// width and inherited font, so it wraps identically.
fn shadowed(text: &SharedString, offset: f32) -> Div {
    div()
        .relative()
        .w_full()
        .text_center()
        .child(
            div()
                .absolute()
                .top(px(offset))
                .left(px(offset))
                .w_full()
                .text_color(black().opacity(0.8))
                .child(text.clone()),
        )
        .child(text.clone())
}

/// Width of each line of `text` in ems, shaped in the slide font.
fn line_ratios(text: &str, window: &Window) -> Vec<f32> {
    let font = Font { weight: SLIDE_WEIGHT, ..font(SLIDE_FONT) };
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

/// Largest font size (px, at most `max`) at which lines of the given em widths fit a `w` x `h`
/// box. Keeps each line unwrapped when that is still readable, else lets long lines wrap.
fn fit_font(ratios: &[f32], w: f32, h: f32, max: f32) -> f32 {
    let n = ratios.len().max(1) as f32;
    let widest = ratios.iter().cloned().fold(0.0, f32::max);
    let unwrapped = max.min(h / (n * LINE_HEIGHT)).min(if widest > 0.0 { w / widest } else { f32::MAX });
    if unwrapped >= max.min(h / 14.0) {
        return unwrapped;
    }
    // Wrapping breaks at words, so leave 10% slack on the width.
    let mut size = max;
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
        let size = fit_font(&[15.0, 12.0], 1600.0, 900.0, 200.0);
        assert!((size - 1600.0 / 15.0).abs() < 0.01);
        // Short text is capped.
        assert_eq!(fit_font(&[2.0], 1600.0, 900.0, 100.0), 100.0);
        assert!(fit_font(&[], 100.0, 100.0, 10.0) > 0.0);
    }

    #[test]
    fn fit_font_wraps_long_verses() {
        // One 150-em bible verse: wrapping must kick in and still fit vertically.
        let size = fit_font(&[150.0], 1600.0, 900.0, 100.0);
        assert!(size > 900.0 / 14.0 * 0.5);
        let lines = (150.0 * size / (1600.0 * 0.9)).ceil();
        assert!(lines * size * 1.2 <= 900.0);
    }

    #[test]
    fn fit_font_scales_with_the_box() {
        // Previews are the output scaled down: same proportions give the same relative size.
        for ratios in [&[15.0, 12.0][..], &[150.0], &[30.0; 8]] {
            let big = fit_font(ratios, 1820.0, 860.0, 100.0);
            let small = fit_font(ratios, 1820.0 / 6.0, 860.0 / 6.0, 100.0 / 6.0);
            assert!((big / small - 6.0).abs() < 0.5, "{ratios:?}: {big} vs {small}");
        }
    }

    #[test]
    fn longer_slides_never_get_a_bigger_font() {
        // The group size is the minimum, which relies on fit_font shrinking as content grows.
        let mut last = f32::MAX;
        for n in 1..12 {
            let size = fit_font(&vec![20.0; n], 1820.0, 860.0, 100.0);
            assert!(size <= last + 0.01);
            last = size;
        }
    }
}
