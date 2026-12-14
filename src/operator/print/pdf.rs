//! Draws laid-out pages into a PDF: Core Text sets the text (system font, with the system's
//! fallback fonts for any script), Core Graphics writes the file. Safe off the main thread: each
//! document has its own context and fonts.
use super::layout::{self, Page, Para, Placed, Setup, Style};
use anyhow::{Result, bail};
use objc2_core_foundation::{CFAttributedString, CFDictionary, CFRange, CFRetained, CFString, CFType, CFURL, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGAffineTransformIdentity, CGColor, CGContext, CGPDFContextBeginPage, CGPDFContextClose, CGPDFContextCreateWithURL,
    CGPDFContextEndPage, CGPath,
};
use objc2_core_text::{
    CTFont, CTFontSymbolicTraits, CTFontUIFontType, CTFramesetter, CTLine, kCTFontAttributeName,
    kCTForegroundColorAttributeName,
};
use std::path::Path;

/// Text attributes for each style at one body size.
struct Typesetter {
    styles: Vec<(Style, CFRetained<CFDictionary<CFString, CFType>>)>,
}

impl Typesetter {
    fn new(base: f64) -> Typesetter {
        let grey = CGColor::new_generic_gray(0.4, 1.);
        let styles = Style::ALL
            .into_iter()
            .map(|style| {
                let size = style.size(base);
                // SAFETY: valid arguments; a null matrix keeps the font's own.
                let font = unsafe {
                    let plain = CTFont::new_ui_font_for_language(CTFontUIFontType::System, size, None)
                        .expect("the system font exists");
                    let mut traits = CTFontSymbolicTraits::empty();
                    traits.set(CTFontSymbolicTraits::BoldTrait, style.bold());
                    traits.set(CTFontSymbolicTraits::ItalicTrait, style.italic());
                    plain.copy_with_symbolic_traits(size, std::ptr::null(), traits, traits).unwrap_or(plain)
                };
                // SAFETY: the attribute names are Core Text's own statics.
                let (font_key, color_key) = unsafe { (kCTFontAttributeName, kCTForegroundColorAttributeName) };
                let attributes = match style.grey() {
                    true => CFDictionary::from_slices(&[font_key, color_key], &[font.as_ref(), grey.as_ref()]),
                    false => CFDictionary::from_slices(&[font_key], &[font.as_ref()]),
                };
                (style, attributes)
            })
            .collect();
        Typesetter { styles }
    }

    fn text(&self, text: &str, style: Style) -> CFRetained<CFAttributedString> {
        let attributes = &self.styles.iter().find(|s| s.0 == style).expect("every style is set").1;
        // SAFETY: a valid string and a dictionary of text attributes.
        unsafe { CFAttributedString::new(None, Some(&CFString::from_str(text)), Some(attributes.as_ref())) }
            .expect("attributed string")
    }

    /// Height of `text` wrapped at `width`, rounded up to a whole point, and its framesetter to draw it with.
    fn measure(&self, text: &str, style: Style, width: f64) -> (f64, Setter) {
        let setter = self.setter(text, style);
        // SAFETY: the whole string (an empty range), no frame attributes, no fit range wanted.
        let size = unsafe {
            setter.suggest_frame_size_with_constraints(
                CFRange { location: 0, length: 0 },
                None,
                CGSize { width, height: f64::MAX },
                std::ptr::null_mut(),
            )
        };
        (size.height.ceil(), setter)
    }

    fn setter(&self, text: &str, style: Style) -> Setter {
        // SAFETY: a valid attributed string.
        unsafe { CTFramesetter::with_attributed_string(&self.text(text, style)) }
    }

    /// Width of one line of `text`.
    fn width(&self, text: &str, style: Style) -> f64 {
        // SAFETY: null out-pointers: only the width is wanted.
        unsafe {
            let line = CTLine::with_attributed_string(&self.text(text, style));
            line.typographic_bounds(std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut())
        }
    }

    /// Draws `p` on a page `page_h` tall (PDF space counts up from the bottom).
    fn draw(&self, cx: &CGContext, p: &Placed<Setter>, page_h: f64) {
        // One point of slack, so rounding never drops the last line.
        let rect = CGRect::new(CGPoint::new(p.x, page_h - p.y - p.h - 1.), CGSize::new(p.w, p.h + 1.));
        // SAFETY: a valid rect and no transform; the frame covers the whole string.
        unsafe {
            let path = CGPath::with_rect(rect, std::ptr::null());
            p.shaped.frame(CFRange { location: 0, length: 0 }, &path, None).draw(cx);
        }
    }
}

/// A paragraph's text set by Core Text: measured, then drawn.
type Setter = CFRetained<CTFramesetter>;

/// Lays out `paras` on `setup`'s pages in `columns` columns and writes them to `path` as a PDF,
/// replacing it. Returns the number of pages.
pub(crate) fn write(path: &Path, paras: &[Para], setup: &Setup, columns: usize, printed: &str) -> Result<usize> {
    let ts = Typesetter::new(setup.base());
    let pages = layout::layout(paras, setup, columns, printed, &|text, style, width| ts.measure(text, style, width));
    let (page_w, page_h) = setup.page();
    let Some(url) = CFURL::from_file_path(path) else { bail!("can't write {}", path.display()) };
    let media = CGRect::new(CGPoint::new(0., 0.), CGSize::new(page_w, page_h));
    // SAFETY: a valid URL and media box; no extra document info.
    let Some(cx) = (unsafe { CGPDFContextCreateWithURL(Some(&url), &media, None) }) else {
        bail!("can't write {}", path.display())
    };
    // The footer's height is the same on every page.
    let footer_h = ts.measure("Page", Style::Small, page_w).0;
    for page in &pages {
        // SAFETY: no page info: every page uses the media box.
        unsafe { CGPDFContextBeginPage(Some(&cx), None) };
        CGContext::set_text_matrix(Some(&cx), unsafe { CGAffineTransformIdentity });
        for p in &page.items {
            ts.draw(&cx, p, page_h);
        }
        draw_footer(&ts, &cx, page, setup, footer_h);
        CGPDFContextEndPage(Some(&cx));
    }
    CGPDFContextClose(Some(&cx));
    Ok(pages.len())
}

/// The footer, in the space `layout` keeps above the bottom margin: left and right aligned.
fn draw_footer(ts: &Typesetter, cx: &CGContext, page: &Page<Setter>, setup: &Setup, h: f64) {
    let (page_w, page_h) = setup.page();
    let margin = layout::MARGINS[setup.margin].2;
    let y = page_h - margin - h;
    let (left, right) = &page.footer;
    let right_w = ts.width(right, Style::Small).ceil() + 1.;
    let left_w = page_w - 2. * margin - right_w;
    let placed = |text: &String, x, w| {
        let shaped = ts.setter(text, Style::Small);
        Placed { text: text.clone(), style: Style::Small, x, y, w, h, shaped }
    };
    ts.draw(cx, &placed(left, margin, left_w), page_h);
    ts.draw(cx, &placed(right, page_w - margin - right_w, right_w), page_h);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Song;
    use objc2_core_graphics::CGPDFDocument;

    #[test]
    fn writes_a_pdf_with_any_script() {
        let dir = std::env::temp_dir().join(format!("worship-badi-print-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lyrics.pdf");
        let song = |title: &str, lyrics: &str| Song { title: title.into(), lyrics: lyrics.into(), ..Song::default() };
        let songs = [
            (song("Kahanga-hangang Biyaya", "[Verse 1]\n[G]Kahanga-hangang [C]biyaya\nNiño, café, ñ"), "© Public Domain".into()),
            (song("주 하나님 지으신 모든 세계", "[Chorus]\n찬양하라 내 영혼아"), String::new()),
        ];
        let setup = Setup { paper: 0, margin: 1, size: 1, columns: 2, new_page: true };
        let paras = layout::lyric_sheets(&songs, true);
        assert_eq!(write(&path, &paras, &setup, 2, "12 December 2026").unwrap(), 2);
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.starts_with(b"%PDF"));
        let doc = CGPDFDocument::with_url(CFURL::from_file_path(&path).as_deref()).expect("readable PDF");
        assert_eq!(CGPDFDocument::number_of_pages(Some(&doc)), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn measures_wrapped_text_taller() {
        let ts = Typesetter::new(12.);
        let one = ts.measure("Amazing grace", Style::Body, 400.).0;
        assert!(one > 10. && one < 30., "{one}");
        assert!(ts.measure("Amazing grace how sweet the sound", Style::Body, 60.).0 > 2. * one);
        assert!(ts.measure("a\nb", Style::Body, 400.).0 > one * 1.5);
    }
}
