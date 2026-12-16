//! `pdf.rs` where there is no Core Text (picked in `print/mod.rs`; tests build it on macOS too):
//! cosmic-text shapes and wraps the text in the system UI font, falling back through the installed
//! fonts for any script it lacks, and krilla writes the PDF with those fonts embedded and subsetted,
//! so the text stays selectable. Portable Rust, no OS calls. Safe off the main thread.
use super::layout::{self, Page, Para, Placed, Setup, Style, Typeset};
use anyhow::{Context as _, Result, anyhow};
use cosmic_text::fontdb::{ID, Query, Source};
use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Stretch, Weight};
use krilla::Document;
use krilla::color::luma;
use krilla::geom::Point;
use krilla::page::PageSettings;
use krilla::paint::Fill;
use krilla::surface::Surface;
use krilla::text::{Font, GlyphId, KrillaGlyph, Tag};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

/// The fonts read so far, and whether they are all the installed ones. At first only the UI family's files
/// (`platform::print_font_files`); every installed font (up to a second to read) the first time a print needs a
/// glyph those lack, or when they aren't found.
static FONTS: LazyLock<Mutex<(FontSystem, bool)>> = LazyLock::new(|| {
    let mut db = cosmic_text::fontdb::Database::new();
    for file in crate::platform::print_font_files() {
        if let Err(e) = db.load_font_file(&file) {
            log::warn!("can't read the font {}: {e}", file.display());
        }
    }
    let all = db.is_empty();
    if all {
        db.load_system_fonts();
    }
    Mutex::new((FontSystem::new_with_locale_and_db(crate::platform::locale_id(), db), all))
});

/// Grey text, as `pdf.rs` draws it (40% of white).
const GREY: u8 = 102;

/// Shapes and draws text at one body size. Drawing draws the lines `measure` shaped, so the lines
/// drawn are the lines measured.
struct Typesetter {
    fonts: RefCell<MutexGuard<'static, (FontSystem, bool)>>,
    base: f64,
    /// Each style's line height in points.
    heights: Vec<(Style, f32)>,
    /// krilla's copy of each font a glyph came from, by face and weight (a variable font's instance).
    embedded: RefCell<HashMap<(ID, u16), Option<Font>>>,
}

/// Each style's line height: the UI font's own spacing (ascent, descent, line gap), as Core Text spaces lines;
/// 1.2 em without it.
fn heights(fonts: &mut FontSystem, base: f64) -> Vec<(Style, f32)> {
    Style::ALL
        .into_iter()
        .map(|style| {
            let a = attrs(style);
            let query = Query { families: &[a.family], weight: a.weight, stretch: Stretch::Normal, style: a.style };
            let id = fonts.db().query(&query);
            let em = id.and_then(|id| fonts.get_font(id, a.weight)).map(|font| {
                let m = font.metrics();
                (m.ascent - m.descent + m.leading) / f32::from(m.units_per_em)
            });
            (style, em.unwrap_or(1.2) * style.size(base) as f32)
        })
        .collect()
}

fn attrs(style: Style) -> Attrs<'static> {
    let slant = if style.italic() { cosmic_text::Style::Italic } else { cosmic_text::Style::Normal };
    let weight = if style.bold() { Weight::BOLD } else { Weight::NORMAL };
    Attrs::new().family(Family::Name(crate::platform::UI_FONT_FAMILY)).weight(weight).style(slant)
}

impl Typesetter {
    fn new(base: f64) -> Typesetter {
        let mut fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
        let heights = heights(&mut fonts.0, base);
        Typesetter { fonts: RefCell::new(fonts), base, heights, embedded: RefCell::default() }
    }

    /// Whether a glyph of `pages` (their footers too) is missing from the fonts read.
    fn missing(&self, pages: &[Page<Buffer>]) -> bool {
        let missing = |b: &Buffer| b.layout_runs().any(|run| run.glyphs.iter().any(|g| g.glyph_id == 0));
        let footer = pages.first().map(|p| [&p.footer.0, &p.footer.1]).into_iter().flatten();
        pages.iter().flat_map(|p| &p.items).any(|p| missing(&p.shaped))
            || footer.map(|text| self.shape(text, Style::Small, None)).any(|b| missing(&b))
    }

    /// Reads every installed font, unless they are read already; true when it did.
    fn read_all_fonts(&mut self) -> bool {
        let fonts = &mut *self.fonts.borrow_mut();
        if fonts.1 {
            return false;
        }
        fonts.0.db_mut().load_system_fonts();
        fonts.1 = true;
        self.heights = heights(&mut fonts.0, self.base);
        true
    }

    /// `text` shaped and wrapped at `width` (unwrapped without one).
    fn shape(&self, text: &str, style: Style, width: Option<f32>) -> Buffer {
        let height = self.heights.iter().find(|h| h.0 == style).expect("every style has a height").1;
        let mut buffer = Buffer::new_empty(Metrics::new(style.size(self.base) as f32, height));
        buffer.set_size(width, None);
        buffer.set_text(text, &attrs(style), Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.fonts.borrow_mut().0, false);
        buffer
    }

    /// The font `id` at `weight` for krilla; None (logged) when krilla can't read it.
    fn embedded(&self, id: ID, weight: Weight) -> Option<Font> {
        let mut embedded = self.embedded.borrow_mut();
        let font = embedded.entry((id, weight.0)).or_insert_with(|| {
            let fonts = self.fonts.borrow();
            let face = fonts.0.db().face(id)?;
            // cosmic-text has already mapped the file of every font it shaped with.
            let data: krilla::Data = match &face.source {
                Source::Binary(data) | Source::SharedFile(_, data) => data.clone().into(),
                Source::File(path) => std::fs::read(path).ok()?.into(),
            };
            // The weight picks a variable font's instance, as cosmic-text did; a static font ignores it.
            let font = Font::new_variable(data, face.index, &[(Tag::new(b"wght"), f32::from(weight.0))]);
            if font.is_none() {
                log::warn!("can't embed the font {} in a PDF", face.post_script_name);
            }
            font
        });
        font.clone()
    }

    /// Draws `p` (krilla's page space counts down from the top, as `layout` does).
    fn draw(&self, surface: &mut Surface, p: &Placed<Buffer>) {
        let lines = &p.shaped;
        let size = p.style.size(self.base) as f32;
        let paint = if p.style.grey() { luma::Color::new(GREY) } else { luma::Color::black() };
        surface.set_fill(Some(Fill { paint: paint.into(), ..Fill::default() }));
        for run in lines.layout_runs() {
            // A missing glyph is glyph 0 of the first font: krilla draws its missing-glyph box.
            for group in run.glyphs.chunk_by(|a, b| (a.font_id, a.font_weight) == (b.font_id, b.font_weight)) {
                let Some(font) = self.embedded(group[0].font_id, group[0].font_weight) else { continue };
                let glyphs: Vec<KrillaGlyph> = group
                    .iter()
                    .enumerate()
                    .map(|(ix, g)| {
                        // krilla puts each glyph one advance after the last: this lands it where cosmic-text did.
                        let advance = group.get(ix + 1).map_or(g.w, |next| next.x - g.x);
                        let id = GlyphId::new(u32::from(g.glyph_id));
                        KrillaGlyph::new(id, advance / size, g.x_offset, g.y_offset, 0., g.start..g.end, None)
                    })
                    .collect();
                let start = Point::from_xy(p.x as f32 + group[0].x, p.y as f32 + run.line_y);
                surface.draw_glyphs(start, &glyphs, font, run.text, size, false);
            }
        }
    }
}

impl Typeset for Typesetter {
    type Shaped = Buffer;

    /// Rounded up to a whole point, with the lines to draw.
    fn measure(&self, text: &str, style: Style, width: f64) -> (f64, Buffer) {
        let lines = self.shape(text, style, Some(width as f32));
        (f64::from(lines.layout_runs().map(|run| run.line_height).sum::<f32>()).ceil(), lines)
    }

    fn offset(&self, text: &str, style: Style, at: usize) -> f64 {
        let line = self.shape(text, style, None);
        let start = |run: cosmic_text::LayoutRun| run.glyphs.iter().find(|g| g.start >= at).map_or(run.line_w, |g| g.x);
        line.layout_runs().next().map_or(0., |run| f64::from(start(run)))
    }

    fn baseline(&self, shaped: &Buffer, _: f64, _: f64) -> f64 {
        shaped.layout_runs().next().map_or(0., |run| f64::from(run.line_y))
    }
}

/// Lays out `paras` on `setup`'s pages in `columns` columns and writes them to `path` as a PDF,
/// replacing it. Returns the number of pages.
pub(crate) fn write(path: &Path, paras: &[Para], setup: &Setup, columns: usize, printed: &str) -> Result<usize> {
    let mut ts = Typesetter::new(setup.base());
    let mut pages = layout::layout(paras, setup, columns, printed, &ts);
    // Another script than the UI font's: every installed font, once a run, and the layout again.
    if ts.missing(&pages) && ts.read_all_fonts() {
        pages = layout::layout(paras, setup, columns, printed, &ts);
    }
    let (page_w, page_h) = setup.page();
    // The footer's height is the same on every page.
    let footer_h = ts.measure("Page", Style::Small, page_w).0;
    let mut doc = Document::new();
    for page in &pages {
        let settings = PageSettings::from_wh(page_w as f32, page_h as f32).context("a page has no size")?;
        let mut pdf_page = doc.start_page_with(settings);
        let mut surface = pdf_page.surface();
        for p in &page.items {
            ts.draw(&mut surface, p);
        }
        draw_footer(&ts, &mut surface, page, setup, footer_h);
        surface.finish();
        pdf_page.finish();
    }
    let bytes = doc.finish().map_err(|e| anyhow!("can't make the PDF: {e}"))?;
    std::fs::write(path, bytes).with_context(|| format!("can't write {}", path.display()))?;
    Ok(pages.len())
}

/// The footer, in the space `layout` keeps above the bottom margin: left and right aligned.
fn draw_footer(ts: &Typesetter, surface: &mut Surface, page: &Page<Buffer>, setup: &Setup, h: f64) {
    let (page_w, page_h) = setup.page();
    let margin = layout::MARGINS[setup.margin].2;
    let y = page_h - margin - h;
    let (left, right) = &page.footer;
    let right_w = ts.width(right, Style::Small).ceil() + 1.;
    let left_w = page_w - 2. * margin - right_w;
    let placed = |text: &String, x, w: f64| {
        let shaped = ts.shape(text, Style::Small, Some(w as f32));
        Placed { text: text.clone(), style: Style::Small, x, y, w, h, shaped }
    };
    ts.draw(surface, &placed(left, margin, left_w));
    ts.draw(surface, &placed(right, page_w - margin - right_w, right_w));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Song;
    use layout::RunItem;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("worship-badi-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Each page's MediaBox, read from the file (krilla writes page objects uncompressed).
    fn media_boxes(pdf: &[u8]) -> Vec<Vec<f64>> {
        let text = String::from_utf8_lossy(pdf);
        text.split("/MediaBox").skip(1).map(|rest| {
            let numbers = rest.trim_start().trim_start_matches('[').split(']').next().unwrap_or_default();
            numbers.split_whitespace().filter_map(|n| n.parse().ok()).collect()
        }).collect()
    }

    fn songs() -> Vec<(Song, String)> {
        let song = |title: &str, lyrics: &str| Song { title: title.into(), lyrics: lyrics.into(), ..Song::default() };
        vec![
            (song("Kahanga-hangang Biyaya", "[Verse 1]\n[G]Kahanga-hangang [C]biyaya\nNiño, café, ñ"), "© Public Domain".into()),
            (song("주 하나님 지으신 모든 세계", "[Chorus]\n찬양하라 내 영혼아\nPraise the Lord, my soul"), String::new()),
            // U+0378 is unassigned: no font has it, so it prints as the missing-glyph box.
            (song("Amazing Grace", "[Verse 1]\nAmazing grace how sweet the sound\nThat saved a wretch like me \u{378}"), String::new()),
        ]
    }

    /// Lyric sheets with each song on a new page, and a run sheet long enough for several pages, on
    /// both papers: the page count `write` returns is the one in the file, every page is that paper,
    /// and where this system reads PDFs (`platform::pdf_slides`) it opens them and finds ink on them.
    #[test]
    fn writes_lyric_and_run_sheets_on_a4_and_letter() {
        let dir = temp_dir("portable-print");
        let items: Vec<RunItem> = (1..=60)
            .map(|n| RunItem { number: Some(n), title: format!("Item {n}"), detail: "Song · Key G".into(), note: String::new() })
            .collect();
        let documents = [
            (layout::lyric_sheets(&songs(), true, false), 2, Some(3)),
            (layout::run_sheet("Sunday 주일", Some("13 December 2026"), &items), 1, None),
        ];
        for (paper, size) in [(0, (595.28, 841.89)), (1, (612., 792.))] {
            for (ix, (paras, columns, expected)) in documents.iter().enumerate() {
                let setup = Setup { paper, margin: 1, size: 1, columns: *columns, new_page: true, chords: false };
                let path = dir.join(format!("{paper}-{ix}.pdf"));
                let pages = write(&path, paras, &setup, *columns, "12 December 2026").unwrap();
                if let Some(expected) = expected {
                    assert_eq!(pages, *expected);
                } else {
                    assert!(pages > 1, "60 items fill more than a page: {pages}");
                }
                let bytes = std::fs::read(&path).unwrap();
                assert!(bytes.starts_with(b"%PDF"));
                let boxes = media_boxes(&bytes);
                assert_eq!(boxes.len(), pages);
                for b in boxes {
                    assert!(b.len() == 4 && (b[2] - b[0] - size.0).abs() < 0.01 && (b[3] - b[1] - size.1).abs() < 0.01, "{b:?}");
                }
                if crate::platform::pdf_slides() {
                    assert_eq!(crate::platform::pdf_pages(&path).unwrap(), pages as u32);
                    let mut inked = 0;
                    crate::platform::render_pdf(&path, &[(600., 800.)], &mut |_, _, image| {
                        inked += image.pixels().any(|p| p.0[0] < 128) as usize;
                        Ok(())
                    })
                    .unwrap();
                    assert_eq!(inked, pages, "every page has text on it");
                }
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Latin with accents and Korean find real glyphs, Korean through a fallback font; the PDF embeds
    /// both. A Linux CI job needs a Hangul font installed (fonts-noto-cjk).
    #[test]
    fn latin_and_korean_get_real_glyphs() {
        let mut ts = Typesetter::new(12.);
        // As `write` does once a glyph is missing: where `print_font_files` finds the UI font, only it is read at first.
        ts.read_all_fonts();
        for style in [Style::Body, Style::Title, Style::Note] {
            let lines = ts.shape("Niño café 찬양하라 내 영혼아", style, None);
            let glyphs: Vec<_> = lines.layout_runs().flat_map(|run| run.glyphs.iter()).collect();
            assert!(glyphs.len() > 10 && glyphs.iter().all(|g| g.glyph_id != 0), "{style:?}: a missing glyph");
            let hangul = glyphs.iter().find(|g| g.start == "Niño café ".len()).unwrap();
            assert_ne!(hangul.font_id, glyphs[0].font_id, "Hangul comes from a fallback font");
        }
        drop(ts);
        let dir = temp_dir("portable-print-fonts");
        let path = dir.join("lyrics.pdf");
        let setup = Setup { paper: 0, margin: 1, size: 1, columns: 1, new_page: false, chords: false };
        write(&path, &layout::lyric_sheets(&songs(), false, false), &setup, 1, "").unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let embedded = String::from_utf8_lossy(&bytes).matches("/FontFile").count();
        assert!(embedded >= 3, "regular, bold and a Hangul font: {embedded}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn chords_are_set_where_the_words_are_drawn() {
        let mut ts = Typesetter::new(12.);
        ts.read_all_fonts();
        layout::tests::sets_chords_over_their_words(&ts);
    }

    /// What `measure` reserves is what `draw` fills: every line drawn inside the paragraph's box,
    /// a long line wrapping, a word longer than the column breaking.
    #[test]
    fn measure_and_draw_agree() {
        let ts = Typesetter::new(12.);
        let one = ts.measure("Amazing grace", Style::Body, 400.).0;
        assert!(one > 10. && one < 30., "{one}");
        assert!(ts.measure("Amazing grace how sweet the sound", Style::Body, 60.).0 > 2. * one);
        assert!(ts.measure("a\nb", Style::Body, 400.).0 > one * 1.5);
        let texts = ["Amazing grace how sweet the sound that saved a wretch like me", "찬양하라 내 영혼아 찬양하라", "Supercalifragilistic"];
        for (text, width) in texts.iter().flat_map(|t| [(t, 60.), (t, 150.), (t, 400.)]) {
            let (h, lines) = ts.measure(text, Style::Body, width);
            let mut bottom = 0f32;
            for run in lines.layout_runs() {
                assert!(run.line_w <= width as f32 + 0.01, "{text:?} at {width}: {} wide", run.line_w);
                bottom = run.line_top + run.line_height;
            }
            assert!(f64::from(bottom) <= h, "{text:?} at {width}: drawn {bottom}, measured {h}");
        }
        assert!(ts.width("Page 10 of 12", Style::Small) > ts.width("Page 1", Style::Small));
    }
}
