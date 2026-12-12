//! The media bin's files: what kind each is, its length or pages, how it is drawn on the output
//! (`Live.media`), and PDF pages rendered to PNG once and cached. Storage is in `db.rs`; the
//! operator's Media tab, audio player and slide shows in `operator/media.rs`.
use anyhow::{Context as _, Result, bail};
use gpui_kit::prelude::*;
use gpui_kit::*;
use objc2_av_foundation::AVURLAsset;
use objc2_core_foundation::{CFURL, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, CGImageByteOrderInfo, CGPDFBox, CGPDFDocument, CGPDFPage,
    kCGColorSpaceSRGB,
};
use objc2_foundation::{NSString, NSURL};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    Image,
    Video,
    Audio,
    Pdf,
}

impl MediaKind {
    const ALL: [MediaKind; 4] = [MediaKind::Image, MediaKind::Video, MediaKind::Audio, MediaKind::Pdf];

    fn extensions(self) -> &'static [&'static str] {
        match self {
            // As the theme editor takes for backgrounds.
            MediaKind::Image => &["jpg", "jpeg", "png", "heic", "gif"],
            MediaKind::Video => &["mp4", "mov", "m4v"],
            MediaKind::Audio => &["mp3", "m4a", "aac", "wav", "aif", "aiff"],
            MediaKind::Pdf => &["pdf"],
        }
    }

    /// The kind of file `path` is, by its extension; None for one the bin doesn't take.
    pub fn of(path: &Path) -> Option<MediaKind> {
        let ext = path.extension()?.to_str()?;
        MediaKind::ALL.into_iter().find(|k| k.extensions().iter().any(|x| x.eq_ignore_ascii_case(ext)))
    }

    /// How the `media.kind` column spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            MediaKind::Image => "image",
            MediaKind::Video => "video",
            MediaKind::Audio => "audio",
            MediaKind::Pdf => "pdf",
        }
    }

    pub fn parse(s: &str) -> Option<MediaKind> {
        MediaKind::ALL.into_iter().find(|k| k.as_str() == s)
    }
}

/// A video's or audio file's length in ms (0 when AVFoundation can't tell), and a PDF's pages.
/// Blocks while it reads the file: run it off the main thread.
pub fn probe(path: &Path, kind: MediaKind) -> Result<(u64, u32)> {
    match kind {
        MediaKind::Image => Ok((0, 0)),
        MediaKind::Pdf => {
            let pages = CGPDFDocument::number_of_pages(Some(&*open_pdf(path)?));
            if pages == 0 {
                bail!("{} has no pages", path.display());
            }
            Ok((0, pages as u32))
        }
        MediaKind::Video | MediaKind::Audio => {
            let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str().context("path isn't UTF-8")?));
            // SAFETY: an AVURLAsset may be read on any thread; `duration` loads synchronously, which
            // is why this runs off the main thread.
            let length = unsafe { AVURLAsset::URLAssetWithURL_options(&url, None).duration() };
            let ms = length.value as f64 * 1000. / f64::from(length.timescale.max(1));
            Ok((ms.max(0.) as u64, 0))
        }
    }
}

/// "1:05", or "1:02:05" past an hour.
pub fn clock(secs: f64) -> String {
    let s = secs.max(0.).round() as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

// ---- on screen -----------------------------------------------------------------------------

/// What `Live.media` shows in place of the background and text.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    /// The file's name in the media bin, for the stage display and the slide list.
    pub name: SharedString,
    pub source: Source,
    /// Cropped to fill the screen rather than letterboxed.
    pub fill: bool,
    /// A video plays again at its end, else holds its last frame.
    pub repeat: bool,
    /// A video's showing (`video::media_video`): 0 in thumbnails and NEXT (a muted, looping shared
    /// player), a new one each time it goes live (`new_take`), so it starts from the beginning.
    pub take: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Image(PathBuf),
    /// A PDF and its page, from 1.
    Page(PathBuf, u32),
    Video(PathBuf),
    /// Never on screen: the operator plays it (`Live.media` never holds one).
    Audio(PathBuf),
}

impl Shown {
    /// The video player that may make a sound: one that went live.
    pub fn sound(&self) -> Option<(&Path, u64)> {
        match &self.source {
            Source::Video(path) if self.take != 0 => Some((path, self.take)),
            _ => None,
        }
    }

    pub fn is_video(&self) -> bool {
        matches!(self.source, Source::Video(_))
    }
}

/// A showing number for `Shown.take`, never 0.
pub fn new_take() -> u64 {
    static TAKES: AtomicU64 = AtomicU64::new(1);
    TAKES.fetch_add(1, Ordering::Relaxed)
}

/// `shown` over black, letterboxed or cropped. A slide `size` wide enough for the output gets the
/// full PDF page, a thumbnail the small one. Black while a PDF renders.
pub fn render(shown: &Shown, size: Size<Pixels>, window: &mut Window, cx: &mut App) -> Div {
    // ObjectFit isn't Copy.
    let fit = || if shown.fill { ObjectFit::Cover } else { ObjectFit::Contain };
    let picture = |path: PathBuf| img(path).size_full().object_fit(fit()).into_any_element();
    let content = match &shown.source {
        Source::Image(path) => Some(picture(path.clone())),
        Source::Page(pdf, page) => page_image(pdf, *page, f32::from(size.width) <= THUMB.0, cx).map(picture),
        // Take 0 (previews, thumbnails) is the shared looping player that backgrounds use too.
        Source::Video(path) => {
            Some(crate::video::media_video(path, shown.take, shown.repeat || shown.take == 0, fit(), window, cx))
        }
        Source::Audio(_) => None,
    };
    div().size_full().relative().overflow_hidden().bg(black()).children(content)
}

// ---- PDF pages ------------------------------------------------------------------------------

/// Pages render to fit these sizes (px): one for the output and previews, one for thumbnails.
// shortcut: pages are rendered to fit 1920×1080; render bigger if a 4K projector shows them soft.
const FULL: (f32, f32) = (1920., 1080.);
const THUMB: (f32, f32) = (480., 270.);

/// PDFs whose pages are rendered or rendering, by path.
#[derive(Default)]
struct Pages(HashMap<PathBuf, Pdf>);

impl Global for Pages {}

enum Pdf {
    Rendering,
    /// The cache folder and the number of pages.
    Done(PathBuf, u32),
    Failed,
}

/// The PNG of page `page` (from 1) of the PDF at `pdf`, the small one for a thumbnail. None until
/// its pages are rendered (off the main thread, once: they are cached on disk), then every window
/// redraws; None for good when the PDF can't be read (logged).
pub fn page_image(pdf: &Path, page: u32, thumb: bool, cx: &mut App) -> Option<PathBuf> {
    let pages = cx.default_global::<Pages>();
    match pages.0.get(pdf) {
        Some(Pdf::Done(dir, n)) => return (1..=*n).contains(&page).then(|| page_file(dir, page, thumb)),
        Some(_) => return None,
        None => {}
    }
    pages.0.insert(pdf.to_path_buf(), Pdf::Rendering);
    let path = pdf.to_path_buf();
    cx.spawn(async move |cx| {
        let src = path.clone();
        let rendered = cx.background_spawn(async move { cached_pages(&src) }).await;
        cx.update(|cx| {
            let state = match rendered {
                Ok((dir, n)) => Pdf::Done(dir, n),
                Err(e) => {
                    log::error!("can't show PDF {}: {e:#}", path.display());
                    Pdf::Failed
                }
            };
            cx.global_mut::<Pages>().0.insert(path, state);
            cx.refresh_windows();
        });
    })
    .detach();
    None
}

fn page_file(dir: &Path, page: u32, thumb: bool) -> PathBuf {
    dir.join(if thumb { format!("{page}-thumb.png") } else { format!("{page}.png") })
}

/// The PDF's rendered pages: its cache folder, keyed by the file's path, size and modification
/// time, and the number of pages. Renders them the first time.
// shortcut: rendered pages stay cached after the PDF is deleted; prune the folder by age if it grows.
fn cached_pages(pdf: &Path) -> Result<(PathBuf, u32)> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let meta = std::fs::metadata(pdf).with_context(|| format!("can't read {}", pdf.display()))?;
    let mut hash = DefaultHasher::new();
    (pdf, meta.len(), meta.modified().ok()).hash(&mut hash);
    let stem = pdf.file_stem().map_or_else(|| "pdf".into(), |s| s.to_string_lossy());
    let root = dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("worship-badi").join("pdf-pages");
    let dir = root.join(format!("{stem}-{:016x}", hash.finish()));
    if let Some(n) = std::fs::read_to_string(dir.join("pages")).ok().and_then(|n| n.trim().parse().ok()) {
        return Ok((dir, n));
    }
    let n = render_pages(pdf, &dir)?;
    // Written last: a render cut short is done again.
    std::fs::write(dir.join("pages"), n.to_string())?;
    Ok((dir, n))
}

/// Renders every page of `pdf` into `dir`: `<n>.png` fitting FULL and `<n>-thumb.png` fitting
/// THUMB, on white. Returns the number of pages.
fn render_pages(pdf: &Path, dir: &Path) -> Result<u32> {
    let doc = open_pdf(pdf)?;
    let n = CGPDFDocument::number_of_pages(Some(&*doc));
    if n == 0 {
        bail!("it has no pages");
    }
    std::fs::create_dir_all(dir)?;
    for number in 1..=n {
        let page = CGPDFDocument::page(Some(&*doc), number).with_context(|| format!("no page {number}"))?;
        for (fit, thumb) in [(FULL, false), (THUMB, true)] {
            let path = page_file(dir, number as u32, thumb);
            render_page(&page, fit)?.save_with_format(&path, image::ImageFormat::Png)?;
        }
    }
    Ok(n as u32)
}

fn open_pdf(path: &Path) -> Result<objc2_core_foundation::CFRetained<CGPDFDocument>> {
    let url = CFURL::from_file_path(path).with_context(|| format!("bad path {}", path.display()))?;
    let doc = CGPDFDocument::with_url(Some(&url)).with_context(|| format!("can't open {} as a PDF", path.display()))?;
    if !CGPDFDocument::is_unlocked(Some(&doc)) {
        bail!("{} is locked with a password", path.display());
    }
    Ok(doc)
}

/// `page` as large as fits `fit` (px), on white paper, turned as the PDF says.
fn render_page(page: &CGPDFPage, fit: (f32, f32)) -> Result<image::RgbaImage> {
    let crop = CGPDFPage::box_rect(Some(page), CGPDFBox::CropBox);
    let turned = CGPDFPage::rotation_angle(Some(page)) % 180 != 0;
    let (pw, ph) = if turned { (crop.size.height, crop.size.width) } else { (crop.size.width, crop.size.height) };
    if pw <= 0. || ph <= 0. {
        bail!("a page has no size");
    }
    let scale = (f64::from(fit.0) / pw).min(f64::from(fit.1) / ph);
    let (w, h) = ((pw * scale).round().max(1.) as usize, (ph * scale).round().max(1.) as usize);
    let mut pixels = vec![0u8; w * h * 4];
    // SAFETY: kCGColorSpaceSRGB is an immutable static CFString.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }));
    // RGBA bytes in memory, as `image` wants them; the page is drawn opaque, so premultiplied is plain.
    let info = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
    {
        // SAFETY: `pixels` holds h rows of w * 4 bytes and outlives the context, dropped at the end
        // of this block.
        let cg = unsafe { CGBitmapContextCreate(pixels.as_mut_ptr().cast(), w, h, 8, w * 4, space.as_deref(), info) }
            .context("can't make a bitmap to draw the page in")?;
        let cg = Some(&*cg);
        CGContext::set_rgb_fill_color(cg, 1., 1., 1., 1.);
        CGContext::fill_rect(cg, CGRect::new(CGPoint::new(0., 0.), CGSize::new(w as f64, h as f64)));
        // The drawing transform turns the page but never scales up, so it maps at 1:1 and the
        // context scales.
        CGContext::scale_ctm(cg, scale, scale);
        let at_size = CGRect::new(CGPoint::new(0., 0.), CGSize::new(pw, ph));
        CGContext::concat_ctm(cg, CGPDFPage::drawing_transform(Some(page), CGPDFBox::CropBox, at_size, 0, true));
        CGContext::draw_pdf_page(cg, Some(page));
    }
    image::RgbaImage::from_raw(w as u32, h as u32, pixels).context("bitmap of the wrong size")
}

#[cfg(test)]
mod tests {
    use super::{MediaKind, clock, render_pages};
    use std::path::Path;

    #[test]
    fn kinds_by_extension() {
        assert_eq!(MediaKind::of(Path::new("/a/Sunrise.JPG")), Some(MediaKind::Image));
        assert_eq!(MediaKind::of(Path::new("loop.mov")), Some(MediaKind::Video));
        assert_eq!(MediaKind::of(Path::new("prelude.M4A")), Some(MediaKind::Audio));
        assert_eq!(MediaKind::of(Path::new("slides.pdf")), Some(MediaKind::Pdf));
        assert_eq!(MediaKind::of(Path::new("notes.txt")), None);
        assert_eq!(MediaKind::of(Path::new("pdf")), None);
        for kind in MediaKind::ALL {
            assert_eq!(MediaKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(MediaKind::parse("hologram"), None);
    }

    #[test]
    fn clock_reads_minutes_then_hours() {
        assert_eq!(clock(0.), "0:00");
        assert_eq!(clock(65.4), "1:05");
        assert_eq!(clock(3725.), "1:02:05");
        assert_eq!(clock(-3.), "0:00");
    }

    /// A two-page PDF made with Core Graphics, as print does, renders to both sizes, upright.
    #[test]
    fn pdf_pages_render_to_png() -> anyhow::Result<()> {
        use objc2_core_foundation::{CFURL, CGPoint, CGRect, CGSize};
        use objc2_core_graphics::{CGContext, CGPDFContextBeginPage, CGPDFContextClose, CGPDFContextCreateWithURL, CGPDFContextEndPage};
        let dir = std::env::temp_dir().join(format!("worship-badi-pdf-test-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let pdf = dir.join("slides.pdf");
        let url = CFURL::from_file_path(&pdf).unwrap();
        // A4 landscape-ish: 400 x 300 pt, the top half black on page 1.
        let media = CGRect::new(CGPoint::new(0., 0.), CGSize::new(400., 300.));
        // SAFETY: valid URL and box; pages begin and end in pairs.
        let cg = unsafe { CGPDFContextCreateWithURL(Some(&url), &media, None) }.unwrap();
        for page in 0..2 {
            unsafe { CGPDFContextBeginPage(Some(&cg), None) };
            if page == 0 {
                CGContext::set_rgb_fill_color(Some(&cg), 0., 0., 0., 1.);
                CGContext::fill_rect(Some(&cg), CGRect::new(CGPoint::new(0., 150.), CGSize::new(400., 150.)));
            }
            CGPDFContextEndPage(Some(&cg));
        }
        CGPDFContextClose(Some(&cg));
        drop(cg);

        let out = dir.join("pages");
        assert_eq!(render_pages(&pdf, &out)?, 2);
        let full = image::open(out.join("1.png"))?.to_rgba8();
        // 400 x 300 fits 1920 x 1080 at 3.6x: 1440 x 1080.
        assert_eq!(full.dimensions(), (1440, 1080));
        assert_eq!(full.get_pixel(720, 10).0, [0, 0, 0, 255], "top half black");
        assert_eq!(full.get_pixel(720, 1070).0, [255, 255, 255, 255], "bottom half white paper");
        assert_eq!(image::open(out.join("2-thumb.png"))?.to_rgba8().dimensions(), (360, 270));
        assert!(render_pages(&dir.join("missing.pdf"), &out).is_err());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
