//! The media bin's files: what kind each is, its length or pages, how it is drawn on the output
//! (`Live.media`), and PDF pages and image thumbnails rendered to PNG once and cached. Storage is in `db.rs`; the
//! operator's Media tab, audio player and slide shows in `operator/media.rs`.
use anyhow::{Context as _, Result, bail};
use image::ImageDecoder as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use crate::output::Motion;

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
            // HEIC only where the system reads it (`platform::read_picture`).
            MediaKind::Image if crate::platform::HEIC => &["jpg", "jpeg", "png", "heic", "gif"],
            MediaKind::Image => &["jpg", "jpeg", "png", "gif"],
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

    /// Whether this system can show or play the kind (`platform`'s features).
    pub fn available(self) -> bool {
        match self {
            MediaKind::Image => true,
            MediaKind::Video | MediaKind::Audio => crate::platform::video_plays(),
            MediaKind::Pdf => crate::platform::pdf_slides(),
        }
    }

    /// Why this system can't show or play the kind, naming what to install, where it can say
    /// (`platform::video_missing`, `pdf_missing`); None when it can, or can't name it.
    pub fn missing(self) -> Option<String> {
        match self {
            MediaKind::Image => None,
            MediaKind::Video | MediaKind::Audio => crate::platform::video_missing(),
            MediaKind::Pdf => crate::platform::pdf_missing(),
        }
    }
}

/// A video's or audio file's length in ms (0 when the system can't tell), and a PDF's pages.
/// Blocks while it reads the file: run it off the main thread.
pub fn probe(path: &Path, kind: MediaKind) -> Result<(u64, u32)> {
    match kind {
        MediaKind::Image => Ok((0, 0)),
        MediaKind::Pdf => {
            let pages = crate::platform::pdf_pages(path)?;
            if pages == 0 {
                bail!("{} has no pages", path.display());
            }
            Ok((0, pages))
        }
        MediaKind::Video | MediaKind::Audio => Ok((crate::video::length_ms(path)?, 0)),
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

/// The whole seconds of a time typed the way `clock` writes one: "0:12", "1:05", "1:02:05"; "90" too.
pub fn parse_clock(text: &str) -> Option<u64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    parts.iter().enumerate().try_fold(0, |secs, (ix, part)| {
        let n: u64 = part.parse().ok().filter(|_| part.len() <= 4 && part.bytes().all(|b| b.is_ascii_digit()))?;
        // After a colon, two digits: "1:5" could mean 1:05 or 1:50.
        (ix == 0 || (part.len() == 2 && n < 60)).then_some(secs * 60 + n)
    })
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

    /// The video it plays, as `video::media_video` takes it: path, take, and whether it plays again at
    /// its end. Take 0 (lists, an item not loaded) is the shared looping player that backgrounds use too; a
    /// loaded item's video has its own take, opened paused when cued and started on going live.
    pub fn video(&self) -> Option<(&Path, u64, bool)> {
        match &self.source {
            Source::Video(path) => Some((path, self.take, self.repeat || self.take == 0)),
            _ => None,
        }
    }
}

/// A showing number for `Shown.take`, never 0.
pub fn new_take() -> u64 {
    static TAKES: AtomicU64 = AtomicU64::new(1);
    TAKES.fetch_add(1, Ordering::Relaxed)
}

/// An `img` of `path` filling its box, the picture placed in it by `fit` alone. Draw every picture
/// that fills a box through this.
///
/// Trap: GPUI gives an `img` with no aspect ratio its picture's, and taffy (0.16, `compute_leaf_layout`)
/// lays a leaf out at least width ÷ ratio tall even when its height is set, under a block parent
/// (GPUI's default display). A picture narrower than its box (4:3 or portrait on 16:9) so got a taller
/// box, 1920×1440 on 1920×1080, and `fit` centred it in that: drawn from the top, cut off at the bottom.
/// A ratio at least as wide as the box changes nothing else; this one is wider than any screen.
pub fn picture(path: impl Into<ImageSource>, fit: ObjectFit) -> Img {
    img(path).size_full().aspect_ratio(PICTURE_BOX_RATIO).object_fit(fit)
}

/// See `picture`: wider than any box a picture fills, so taffy never makes the box taller.
const PICTURE_BOX_RATIO: f32 = 1000.;

/// `shown` over black, letterboxed or cropped. A slide `size` wide enough for the output gets the
/// full PDF page, a thumbnail the small one. Black while a PDF renders. Pictures are decoded at the
/// size drawn (`picture_file`).
pub fn render(shown: &Shown, size: Size<Pixels>, motion: Motion, window: &mut Window, cx: &mut App) -> Div {
    // ObjectFit isn't Copy.
    let fit = || if shown.fill { ObjectFit::Cover } else { ObjectFit::Contain };
    let picture = |path: PathBuf| picture_file(path, fit());
    let content = match &shown.source {
        Source::Image(path) => Some(picture(path.clone())),
        Source::Page(pdf, page) => {
            let thumb = f32::from(size.width) <= THUMB.0;
            // The next page decoded now at this size, so a key press shows it at once.
            if !thumb && let Some(next) = page_image(pdf, page + 1, false, window, cx) {
                let px = (f32::from(size.width) * window.scale_factor(), f32::from(size.height) * window.scale_factor());
                picture_at(&next, px, shown.fill, None, false, cx);
            }
            page_image(pdf, *page, thumb, window, cx).map(picture)
        }
        Source::Video(_) => {
            shown.video().map(|(path, take, repeat)| match motion.still(take) {
                true => poster(path, fit(), window, cx),
                false => crate::video::media_video(path, take, repeat, fit(), motion.every(), window, cx),
            })
        }
        Source::Audio(_) => None,
    };
    div().size_full().relative().overflow_hidden().bg(black()).children(content)
}

// ---- pictures at the size drawn -------------------------------------------------------------

/// Decoded pictures are kept up to this many bytes, the copy drawn longest ago dropped first. CPU bytes
/// only: each window that draws a copy also holds it in its GPU atlas until it is dropped, so the real
/// bound is this times (1 + windows drawing pictures), 384 MB with the operator and one output, plus
/// the copies on air (`on_air`), which are never dropped.
const PICTURE_BUDGET: usize = 128 << 20;
/// A copy's longest side is a multiple of this (px), so resizing a window doesn't decode again at every size.
const PICTURE_STEP: u32 = 256;

/// Every picture file drawn, by path: decoded copies at the sizes drawn, bounded by `PICTURE_BUDGET`.
#[derive(Default)]
struct Pictures {
    files: HashMap<PathBuf, Picture>,
    /// The copies' bytes, all files together.
    bytes: usize,
    /// Counts draws, to find the copy drawn longest ago.
    clock: u64,
    /// What each output shows (`on_air`).
    on_air: HashMap<EntityId, Arc<Shown>>,
    /// Each output's size in device pixels, as last drawn (`output_drawn`).
    outputs: HashMap<EntityId, (f32, f32)>,
    /// The picture file Go shows next (`warm`).
    cued: Option<PathBuf>,
}

impl Global for Pictures {}

#[derive(Default)]
struct Picture {
    /// Its own size, upright, once read.
    size: Option<(u32, u32)>,
    /// Decoded copies (BGRA, as GPUI draws them) and when each was last drawn (`Pictures.clock`).
    copies: Vec<(Arc<RenderImage>, u64)>,
    /// The longest side asked of the decode in progress (`ask`).
    loading: Option<u32>,
    /// The views waiting for a copy, redrawn when one lands.
    views: Vec<EntityId>,
    /// It can't be decoded (logged once).
    failed: bool,
}

/// One copy's longest side (px).
fn longest(image: &RenderImage) -> u32 {
    let size = image.size(0);
    size.width.0.max(size.height.0) as u32
}

/// The longest side (px) a copy of a `size` picture needs to look as sharp as the file itself drawn
/// into a box of `bounds` device pixels: letterboxed in it, or `cover`ing it. Never past its own size.
fn needed(size: (u32, u32), bounds: (f32, f32), cover: bool) -> u32 {
    let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let (x, y) = (bounds.0 / w, bounds.1 / h);
    let scale = if cover { x.max(y) } else { x.min(y) }.min(1.);
    ((w.max(h) * scale).ceil() as u32).max(1)
}

/// The longest side to decode a copy at, for `need`: up to the next `PICTURE_STEP`, never past `own`.
fn stepped(need: u32, own: u32) -> u32 {
    need.div_ceil(PICTURE_STEP).saturating_mul(PICTURE_STEP).min(own)
}

/// The picture file at `path` filling its box by `fit` (Contain or Cover). Decoded off the main thread
/// at the size the box needs on this display, not the file's own (a 12-megapixel photo on a 1080p
/// output holds about 5 MB, not 49), and kept in a bounded cache: a bigger box (an output moved to a
/// larger display) decodes a bigger copy, drawing the smaller one until it lands. Nothing is drawn
/// until the first copy lands. A GIF goes through GPUI's `img`, which plays it.
pub fn picture_file(path: PathBuf, fit: ObjectFit) -> AnyElement {
    if is_gif(&path) {
        return picture(path, fit).into_any_element();
    }
    let cover = matches!(fit, ObjectFit::Cover);
    canvas(
        move |bounds, window, cx| {
            let scale = window.scale_factor();
            let px = (f32::from(bounds.size.width) * scale, f32::from(bounds.size.height) * scale);
            // Thumbnails and previews wait their turn; an output never waits behind them.
            let queued = f32::from(bounds.size.width) <= THUMB.0;
            picture_at(&path, px, cover, Some(window), queued, cx)
        },
        move |bounds, image, window, _| {
            let Some(image) = image else { return };
            let at = fit.get_bounds(bounds, image.size(0));
            if let Err(e) = window.paint_image(bounds, at, Corners::default(), image, 0, false) {
                log::error!("can't draw a picture: {e:#}");
            }
        },
    )
    .size_full()
    .into_any_element()
}

/// The copy of the picture at `path` to draw into `px` device pixels: the smallest that is sharp
/// enough, else the biggest there is while a sharp one is decoded. None until one lands; then the
/// `window`'s view drawing now redraws (none: decoded ahead, nobody redraws). `queued`: the decode
/// waits for one of the `DECODING` turns.
fn picture_at(
    path: &Path,
    px: (f32, f32),
    cover: bool,
    window: Option<&Window>,
    queued: bool,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let pictures = cx.default_global::<Pictures>();
    pictures.clock += 1;
    let now = pictures.clock;
    let picture = pictures.files.entry(path.to_path_buf()).or_default();
    if picture.failed {
        return None;
    }
    let need = picture.size.map(|size| needed(size, px, cover));
    let drawn = picture.copy_for(need, now);
    if let Some((image, true)) = drawn {
        return Some(image);
    }
    if let Some(window) = window {
        wait(&mut picture.views, window);
    }
    // Its own size not known yet, the box's longest side stands in.
    let target = match picture.size.zip(need) {
        Some((size, need)) => stepped(need, size.0.max(size.1)),
        None => stepped(px.0.max(px.1).ceil() as u32, u32::MAX),
    };
    if picture.ask(target) {
        decode_picture(path.to_path_buf(), px, cover, target, queued, cx);
    }
    drawn.map(|(image, _)| image)
}

impl Picture {
    /// The copy to draw for `need` (its longest side, None while the picture's size is unknown), marked
    /// drawn at `now`, and whether it is sharp: the smallest at least `need`, else the biggest.
    fn copy_for(&mut self, need: Option<u32>, now: u64) -> Option<(Arc<RenderImage>, bool)> {
        let sides = || self.copies.iter().map(|(image, _)| longest(image)).enumerate();
        let sharp = need.and_then(|need| sides().filter(|&(_, side)| side >= need).min_by_key(|&(_, side)| side));
        let (ix, _) = sharp.or_else(|| sides().max_by_key(|&(_, side)| side))?;
        let (image, used) = &mut self.copies[ix];
        *used = now;
        Some((image.clone(), sharp.is_some()))
    }

    /// Whether a copy sharp enough for a `px` box is here, or none ever will be (it can't be decoded).
    fn ready(&self, px: (f32, f32), cover: bool) -> bool {
        let sharp = |size| self.copies.iter().any(|(image, _)| longest(image) >= needed(size, px, cover));
        self.failed || self.size.is_some_and(sharp)
    }

    /// Whether to decode a copy `target` long: not while that size or a bigger one is being decoded.
    /// True marks it as being decoded.
    fn ask(&mut self, target: u32) -> bool {
        let ask = self.loading.is_none_or(|loading| loading < target);
        if ask {
            self.loading = Some(target);
        }
        ask
    }

    /// The decode asked for `target` landed: none is in progress, unless a bigger one was asked for since.
    fn landed(&mut self, target: u32) {
        if self.loading == Some(target) {
            self.loading = None;
        }
    }
}

/// Two thumbnail decodes at a time: a grid of phone photos would otherwise decode them all at once,
/// each tens of MB before it is scaled down. Boxes wider than `THUMB` (outputs) don't wait for a turn,
/// so a picture going live is never stuck behind the grid's.
static DECODING: smol::lock::Semaphore = smol::lock::Semaphore::new(2);

/// Decodes the picture at `path` off the main thread at the size a `px` box needs (`target` long, as
/// `ask` marked it), keeps the copy and redraws the views that waited for it. `queued`: after a
/// `DECODING` turn.
fn decode_picture(path: PathBuf, px: (f32, f32), cover: bool, target: u32, queued: bool, cx: &mut App) {
    cx.spawn(async move |cx| {
        let turn = if queued { Some(DECODING.acquire().await) } else { None };
        let src = path.clone();
        let decoded = cx.background_spawn(async move { scaled_picture(&src, px, cover) }).await;
        drop(turn);
        cx.update(|cx| {
            let pictures = cx.global_mut::<Pictures>();
            let Some(picture) = pictures.files.get_mut(&path) else { return };
            picture.landed(target);
            match decoded {
                Ok((pixels, size)) => {
                    picture.size = Some(size);
                    pictures.bytes += pixels.len();
                    pictures.clock += 1;
                    let image = Arc::new(RenderImage::new([image::Frame::new(pixels)]));
                    picture.copies.push((image, pictures.clock));
                }
                Err(e) => {
                    log::warn!("can't show the picture {}: {e:#}", path.display());
                    picture.failed = true;
                }
            }
            let views = std::mem::take(&mut picture.views);
            evict_pictures(cx);
            views.into_iter().for_each(|view| cx.notify(view));
        });
    })
    .detach();
}

/// What output `view` shows now (None: nothing). Its picture's copies are never dropped: a still
/// output doesn't draw again, so they would look unused.
pub fn on_air(view: EntityId, media: Option<Arc<Shown>>, cx: &mut App) {
    let on_air = &mut cx.default_global::<Pictures>().on_air;
    match media {
        Some(media) => on_air.insert(view, media),
        None => on_air.remove(&view),
    };
}

/// Output `view` drew at `px` device pixels: `warm` decodes for the largest.
pub fn output_drawn(view: EntityId, px: (f32, f32), cx: &mut App) {
    cx.default_global::<Pictures>().outputs.insert(view, px);
}

/// Output `view` closed.
pub fn output_closed(view: EntityId, cx: &mut App) {
    let pictures = cx.default_global::<Pictures>();
    pictures.on_air.remove(&view);
    pictures.outputs.remove(&view);
}

/// `shown` is what Go shows next (None: nothing): its picture is decoded now at the largest output's
/// size, not waiting for a turn, and kept while it is cued, so Go draws it sharp in the first frame.
pub fn warm(shown: Option<&Shown>, cx: &mut App) {
    let path = shown.and_then(|shown| picture_path(shown, cx));
    let pictures = cx.default_global::<Pictures>();
    if pictures.cued != path {
        pictures.cued.clone_from(&path);
    }
    let largest = pictures.outputs.values().copied().max_by(|a, b| (a.0 * a.1).total_cmp(&(b.0 * b.1)));
    if let (Some(path), Some(px), Some(shown)) = (path, largest, shown) {
        picture_at(&path, px, shown.fill, None, false, cx);
    }
}

/// Whether `shown` can be drawn sharp at `px` device pixels now. Only a picture (or a PDF page on
/// disk) can wait for a copy; one that can't be decoded is ready, as it never will be.
pub fn ready(shown: &Shown, px: (f32, f32), cx: &App) -> bool {
    let Some(path) = picture_path(shown, cx) else { return true };
    let picture = cx.try_global::<Pictures>().and_then(|pictures| pictures.files.get(&path));
    picture.is_some_and(|picture| picture.ready(px, shown.fill))
}

/// The file `shown` draws through the picture cache: a picture (not a GIF, which `img` plays) or a
/// PDF page already on disk.
fn picture_path(shown: &Shown, cx: &App) -> Option<PathBuf> {
    match &shown.source {
        Source::Image(path) if !is_gif(path) => Some(path.clone()),
        Source::Page(pdf, page) => {
            let pdf = cx.try_global::<Pages>()?.0.get(pdf)?;
            pdf.dir.as_ref().filter(|_| (1..=pdf.done).contains(page)).map(|dir| page_file(dir, *page, false))
        }
        _ => None,
    }
}

fn is_gif(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif"))
}

/// Drops the copies drawn longest ago, from the cache and every window's atlas, until the rest fit
/// `PICTURE_BUDGET`, sparing what the outputs show and what is cued. The copy just decoded is the
/// newest, so it stays.
fn evict_pictures(cx: &mut App) {
    let pictures = cx.global::<Pictures>();
    let on_air = pictures.on_air.values().filter_map(|shown| picture_path(shown, cx));
    let kept: HashSet<PathBuf> = on_air.chain(pictures.cued.clone()).collect();
    for image in cx.global_mut::<Pictures>().evict(PICTURE_BUDGET, &kept) {
        cx.drop_image(image, None);
    }
}

impl Pictures {
    /// Drops the copies drawn longest ago until the rest fit `budget`, never one of a file in `kept`,
    /// and returns them.
    fn evict(&mut self, budget: usize, kept: &HashSet<PathBuf>) -> Vec<Arc<RenderImage>> {
        let mut dropped = vec![];
        while self.bytes > budget {
            let copies = self.files.iter().filter(|(path, _)| !kept.contains(*path));
            let oldest = copies.flat_map(|(path, p)| p.copies.iter().enumerate().map(move |(ix, (_, used))| (*used, path, ix))).min();
            let Some((_, path, ix)) = oldest else { break };
            let path = path.clone();
            let Some(picture) = self.files.get_mut(&path) else { break };
            let (image, _) = picture.copies.remove(ix);
            self.bytes -= image.as_bytes(0).map_or(0, <[u8]>::len);
            dropped.push(image);
        }
        dropped
    }
}

/// The picture at `path`, upright, scaled down to the size a `px` box needs (`needed`, `stepped`), as
/// BGRA, and its own size. Blocks while it decodes: run it off the main thread.
fn scaled_picture(path: &Path, px: (f32, f32), cover: bool) -> Result<(image::RgbaImage, (u32, u32))> {
    let picture = open_upright(path)?;
    let size = (picture.width(), picture.height());
    let own = size.0.max(size.1);
    let side = stepped(needed(size, px, cover), own);
    let picture = if side < own { picture.thumbnail(side, side) } else { picture };
    let mut pixels = picture.into_rgba8();
    // GPUI draws BGRA, as its own decoder makes it.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Ok((pixels, size))
}

/// The picture at `path` decoded, turned as its EXIF orientation says (as GPUI turns an `img`). A kind
/// the `image` crate doesn't know (HEIC) the system reads, where it can (`platform::read_picture`).
fn open_upright(path: &Path) -> Result<image::DynamicImage> {
    let reader = image::ImageReader::open(path)?.with_guessed_format()?;
    if reader.format().is_none() {
        return Ok(crate::platform::read_picture(path)?.into());
    }
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut picture = image::DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(orientation);
    Ok(picture)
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

/// A PDF's pages, shown as each lands: they render in order, so pages 1 to `done` are on disk.
#[derive(Default)]
struct Pdf {
    /// The cache folder, once known.
    dir: Option<PathBuf>,
    done: u32,
    /// Every page is on disk, or the PDF can't be read (logged): no more come.
    finished: bool,
    /// The views that asked for a page not there yet, redrawn as pages land.
    views: Vec<EntityId>,
}

/// The PNG of page `page` (from 1) of the PDF at `pdf`, the small one for a thumbnail. None until
/// that page is rendered (off the main thread, once: they are cached on disk; each page shows as it
/// lands, so the first in about one page's time), then the views that asked redraw; None for good
/// when the PDF can't be read (logged).
pub fn page_image(pdf: &Path, page: u32, thumb: bool, window: &Window, cx: &mut App) -> Option<PathBuf> {
    let pages = cx.default_global::<Pages>();
    if let Some(p) = pages.0.get_mut(pdf) {
        if let Some(dir) = p.dir.as_ref().filter(|_| (1..=p.done).contains(&page)) {
            return Some(page_file(dir, page, thumb));
        }
        if !p.finished {
            wait(&mut p.views, window);
        }
        return None;
    }
    pages.0.insert(pdf.to_path_buf(), Pdf { views: vec![window.current_view()], ..Pdf::default() });
    let (landed, mut lands) = futures::channel::mpsc::unbounded();
    let src = pdf.to_path_buf();
    cx.background_spawn(async move {
        let rendered = cached_pages(&src, &mut |dir, done| _ = landed.unbounded_send((dir.to_path_buf(), done)));
        if let Err(e) = rendered {
            log::error!("can't show PDF {}: {e:#}", src.display());
        }
    })
    .detach();
    let path = pdf.to_path_buf();
    cx.spawn(async move |cx| {
        use futures::StreamExt as _;
        // Pages as they land, then the end (all done, or failed) when the render drops its sender.
        loop {
            let page = lands.next().await;
            let finished = page.is_none();
            cx.update(|cx| {
                let Some(p) = cx.global_mut::<Pages>().0.get_mut(&path) else { return };
                if let Some((dir, done)) = page {
                    (p.dir, p.done) = (Some(dir), done);
                }
                p.finished = finished;
                let views = if finished { std::mem::take(&mut p.views) } else { p.views.clone() };
                views.into_iter().for_each(|view| cx.notify(view));
            });
            if finished {
                break;
            }
        }
    })
    .detach();
    None
}

/// Notes the view drawing now among `views` waiting for something made off the main thread, to
/// redraw it (and no other) when that lands.
fn wait(views: &mut Vec<EntityId>, window: &Window) {
    let view = window.current_view();
    if !views.contains(&view) {
        views.push(view);
    }
}

fn page_file(dir: &Path, page: u32, thumb: bool) -> PathBuf {
    dir.join(if thumb { format!("{page}-thumb.png") } else { format!("{page}.png") })
}

/// `<cache>/worship-badi/<folder>/<stem>-<hash>` for what is made from `file`, keyed by its path,
/// size and modification time, so a changed file is made again.
// shortcut: what is made stays cached after the file is deleted; prune the folders by age if they grow.
fn cache_path(file: &Path, folder: &str) -> Result<PathBuf> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let meta = std::fs::metadata(file).with_context(|| format!("can't read {}", file.display()))?;
    let mut hash = DefaultHasher::new();
    (file, meta.len(), meta.modified().ok()).hash(&mut hash);
    let stem = file.file_stem().map_or_else(|| "media".into(), |s| s.to_string_lossy());
    let root = dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("worship-badi").join(folder);
    Ok(root.join(format!("{stem}-{:016x}", hash.finish())))
}

/// Renders the PDF's pages the first time, else finds them in the cache, telling `landed` the cache
/// folder and how many pages are there as they land.
fn cached_pages(pdf: &Path, landed: &mut dyn FnMut(&Path, u32)) -> Result<()> {
    let dir = cache_path(pdf, "pdf-pages")?;
    if let Some(n) = std::fs::read_to_string(dir.join("pages")).ok().and_then(|n| n.trim().parse().ok()) {
        landed(&dir, n);
        return Ok(());
    }
    let n = render_pages(pdf, &dir, &mut |page| landed(&dir, page))?;
    // Written last: a render cut short is done again.
    std::fs::write(dir.join("pages"), n.to_string())?;
    Ok(())
}

/// Renders every page of `pdf` into `dir`, once each: `<n>.png` fitting FULL, on white, and
/// `<n>-thumb.png` fitting THUMB made from it. Tells `landed` each page number as both are written,
/// in order. Returns the number of pages.
fn render_pages(pdf: &Path, dir: &Path, landed: &mut dyn FnMut(u32)) -> Result<u32> {
    crate::platform::render_pdf(pdf, &[FULL], &mut |number, _, page| {
        std::fs::create_dir_all(dir)?;
        let page = image::DynamicImage::from(page);
        page.save_with_format(page_file(dir, number, false), image::ImageFormat::Png)?;
        page.thumbnail(THUMB.0 as u32, THUMB.1 as u32).save_with_format(page_file(dir, number, true), image::ImageFormat::Png)?;
        landed(number);
        Ok(())
    })
}

// ---- image thumbnails -----------------------------------------------------------------------

/// The media list's thumbnails fit this (px): twice its 64×36 frame, so sharp on a Retina screen.
// shortcut: 2x; make them bigger if a 3x Windows display shows them soft.
const IMAGE_THUMB: (u32, u32) = (128, 72);

/// What is made from a file, an image's thumbnail or a video's still, by its path: Some once made (or the file
/// itself when it can't be), None while waiting; the files waiting, made one at a time, each with what makes it;
/// and the views that asked meanwhile.
#[derive(Default)]
struct Thumbs {
    made: HashMap<PathBuf, Option<PathBuf>>,
    waiting: VecDeque<(PathBuf, Make)>,
    views: Vec<EntityId>,
}

/// Makes a file's thumbnail or still and says where it is (blocking: off the main thread).
type Make = fn(&Path) -> Result<PathBuf>;

impl Global for Thumbs {}

/// A small PNG of the image at `path` for the media list, so it never decodes every photo at full
/// size. None until it is made (off the main thread, once: it is cached on disk), then the views that
/// asked redraw, not every window. When it can't be made (logged once), the picture itself, as before
/// thumbnails.
pub fn image_thumb(path: &Path, window: &Window, cx: &mut App) -> Option<PathBuf> {
    made(path, cached_thumb, window, cx)
}

/// The still a video's thumbnail or NEXT shows in its place: the video at `path`'s first frame (`video::poster`),
/// made once off the main thread and kept on disk, like an image's thumbnail, and drawn through the bounded picture
/// cache, so no player is opened for it. Nothing (the black under it, as a video before its first frame) until it
/// is made; where none can be made, the video plays, as before stills.
pub fn poster(path: &Path, fit: ObjectFit, window: &mut Window, cx: &mut App) -> AnyElement {
    match made(path, cached_poster, window, cx) {
        Some(still) if still != path => picture_file(still, fit),
        Some(_) => crate::video::media_video(path, 0, true, fit, std::time::Duration::ZERO, window, cx),
        None => div().into_any_element(),
    }
}

/// The media bin no longer holds the file at `path`: what was made from it is forgotten, so a new file
/// imported under its name gets its own thumbnail or still.
pub fn forget(path: &Path, cx: &mut App) {
    cx.default_global::<Thumbs>().made.remove(path);
}

/// What `make` makes from the file at `path` (`Thumbs`), asked for by the view drawing now, which redraws
/// when it lands.
fn made(path: &Path, make: Make, window: &Window, cx: &mut App) -> Option<PathBuf> {
    let thumbs = cx.default_global::<Thumbs>();
    match thumbs.made.get(path) {
        Some(Some(made)) => return Some(made.clone()),
        Some(None) => {
            wait(&mut thumbs.views, window);
            return None;
        }
        None => wait(&mut thumbs.views, window),
    }
    thumbs.made.insert(path.to_path_buf(), None);
    thumbs.waiting.push_back((path.to_path_buf(), make));
    // One at a time, by the one task the first request starts: a bin of phone photos would
    // otherwise decode them all at once, each tens of MB.
    if thumbs.waiting.len() > 1 {
        return None;
    }
    cx.spawn(async move |cx| {
        while let Some((path, make)) = cx.update(|cx| cx.global::<Thumbs>().waiting.front().cloned()) {
            let src = path.clone();
            let made = cx.background_spawn(async move { make(&src) }).await;
            cx.update(|cx| {
                let made = made.unwrap_or_else(|e| {
                    log::warn!("can't make a thumbnail of {}, showing the file itself: {e:#}", path.display());
                    path.clone()
                });
                let thumbs = cx.global_mut::<Thumbs>();
                thumbs.waiting.pop_front();
                thumbs.made.insert(path, Some(made));
                // Each lands on its own: the list fills as they come. Redraws within a frame coalesce.
                let views = if thumbs.waiting.is_empty() { std::mem::take(&mut thumbs.views) } else { thumbs.views.clone() };
                views.into_iter().for_each(|view| cx.notify(view));
            });
        }
    })
    .detach();
    None
}

/// The image's thumbnail, made the first time: a PNG fitting `IMAGE_THUMB`, turned as its EXIF
/// orientation says (GPUI shows the picture that way too), in the cache folder.
fn cached_thumb(path: &Path) -> Result<PathBuf> {
    let mut png = cache_path(path, "image-thumbs")?.into_os_string();
    png.push("-thumb.png");
    let png = PathBuf::from(png);
    if !png.is_file() {
        make_thumb(path, &png)?;
    }
    Ok(png)
}

pub(crate) fn make_thumb(path: &Path, png: &Path) -> Result<()> {
    save_png(&open_upright(path)?.thumbnail(IMAGE_THUMB.0, IMAGE_THUMB.1).into_rgba8(), png)
}

/// A video's still fits this (px): NEXT is 320 points wide, 640 pixels on a Retina screen.
const POSTER: (u32, u32) = (960, 540);

/// The video's still, made the first time: its first frame fitting `POSTER`, a PNG in the cache folder, keyed by
/// the file's size and time too, so a changed file gets a new one.
fn cached_poster(path: &Path) -> Result<PathBuf> {
    let mut png = cache_path(path, "video-stills")?.into_os_string();
    png.push(".png");
    let png = PathBuf::from(png);
    if !png.is_file() {
        save_png(&crate::video::poster(path, POSTER)?, &png)?;
    }
    Ok(png)
}

/// Writes `thumb` to `png`, making its folder.
fn save_png(thumb: &image::RgbaImage, png: &Path) -> Result<()> {
    if let Some(dir) = png.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Renamed into place once whole, so one cut short is made again.
    let partial = png.with_extension("partial");
    thumb.save_with_format(&partial, image::ImageFormat::Png)?;
    Ok(std::fs::rename(&partial, png)?)
}

#[cfg(test)]
mod tests {
    use super::{MediaKind, Picture, Pictures, RenderImage, clock, longest, parse_clock, make_thumb, needed, page_file, render_pages, scaled_picture, stepped};
    use std::collections::HashSet;
    use std::path::PathBuf;
    use std::sync::Arc;
    use gpui_kit::{Bounds, DevicePixels, ObjectFit, Size, point, px, size};
    use std::path::Path;

    /// `picture` keeps the box the slide's own size, so the picture's place comes from `fit` alone:
    /// letterboxed between bars, or filling and cropped evenly, centred either way. Drawing itself is
    /// untested; this pins the arithmetic the slide's box is meant to get.
    #[test]
    fn a_picture_is_placed_in_the_slide_by_its_fit() {
        let slide = Bounds { origin: point(px(0.), px(0.)), size: size(px(1920.), px(1080.)) };
        let placed = |fit: ObjectFit, w: i32, h: i32| {
            let b = fit.get_bounds(slide, Size { width: DevicePixels(w), height: DevicePixels(h) });
            [b.origin.x, b.origin.y, b.size.width, b.size.height].map(f32::from)
        };
        // Narrower than the slide (4:3, portrait): bars at the sides; filled, cut top and bottom.
        assert_eq!(placed(ObjectFit::Contain, 1600, 1200), [240., 0., 1440., 1080.]);
        assert_eq!(placed(ObjectFit::Cover, 1600, 1200), [0., -180., 1920., 1440.]);
        assert_eq!(placed(ObjectFit::Contain, 1080, 1920), [656.25, 0., 607.5, 1080.]);
        // Wider (8:3): bars top and bottom; filled, cut at the sides. 16:9 exactly: the whole slide.
        assert_eq!(placed(ObjectFit::Contain, 2880, 1080), [0., 180., 1920., 720.]);
        assert_eq!(placed(ObjectFit::Cover, 2880, 1080), [-480., 0., 2880., 1080.]);
        assert_eq!(placed(ObjectFit::Contain, 1920, 1080), [0., 0., 1920., 1080.]);
    }

    /// A picture is decoded no bigger than its box needs on screen, in 256 px steps, and never past its own size.
    #[test]
    fn a_copy_is_as_long_as_its_box_needs_in_256_px_steps() {
        // A 12-megapixel photo letterboxed on a 1080p output shows 1440 x 1080; filling it, 1920 wide, cropped.
        assert_eq!(needed((4032, 3024), (1920., 1080.), false), 1440);
        assert_eq!(needed((4032, 3024), (1920., 1080.), true), 1920);
        assert_eq!(needed((4032, 3024), (3840., 2160.), false), 2880);
        // Portrait in a 2x 320-point preview: 360 tall.
        assert_eq!(needed((3024, 4032), (640., 360.), false), 360);
        // Smaller than the box: as it is.
        assert_eq!(needed((800, 600), (3840., 2160.), true), 800);
        assert_eq!((stepped(1440, 4032), stepped(1920, 4032), stepped(1, 4032)), (1536, 2048, 256));
        assert_eq!((stepped(700, 800), stepped(790, 800)), (768, 800));
    }

    /// A copy `side` px long (wide, a quarter as tall).
    fn copy(side: u32) -> Arc<RenderImage> {
        Arc::new(RenderImage::new([image::Frame::new(image::RgbaImage::new(side, side / 4))]))
    }

    #[test]
    fn the_smallest_sharp_copy_is_drawn_else_the_biggest() {
        let mut picture = Picture { copies: vec![(copy(512), 0), (copy(2048), 0), (copy(1280), 0)], ..Picture::default() };
        let side = |drawn: Option<(Arc<RenderImage>, bool)>| drawn.map(|(image, sharp)| (longest(&image), sharp));
        assert_eq!(side(picture.copy_for(Some(1000), 7)), Some((1280, true)));
        assert_eq!(picture.copies[2].1, 7, "the copy drawn is marked drawn");
        assert_eq!(side(picture.copy_for(Some(3000), 8)), Some((2048, false)));
        assert_eq!(side(picture.copy_for(None, 9)), Some((2048, false)));
        assert_eq!(side(Picture::default().copy_for(Some(10), 1)), None);
    }

    /// Photo A is on air, then other copies push past the budget: A's copy stays, however long ago it
    /// was drawn (a still output doesn't draw again); the others go oldest first.
    #[test]
    fn a_copy_on_air_is_never_dropped() {
        let mut pictures = Pictures::default();
        for (name, side, used) in [("a.jpg", 2048, 1), ("b.jpg", 1024, 2), ("c.jpg", 1024, 3), ("d.jpg", 1024, 4)] {
            let image = copy(side);
            pictures.bytes += image.as_bytes(0).unwrap().len();
            pictures.files.entry(name.into()).or_default().copies.push((image, used));
        }
        let budget = pictures.bytes - 1;
        let dropped = pictures.evict(budget, &HashSet::from([PathBuf::from("a.jpg")]));
        assert_eq!(dropped.iter().map(|image| longest(image)).collect::<Vec<_>>(), [1024]);
        assert!(pictures.files[Path::new("b.jpg")].copies.is_empty() && !pictures.files[Path::new("a.jpg")].copies.is_empty());
        // Only what is on air left, over the budget: kept all the same.
        assert!(pictures.evict(0, &HashSet::from([PathBuf::from("a.jpg")])).len() == 2);
        assert_eq!(pictures.files[Path::new("a.jpg")].copies.len(), 1);
    }

    /// The output holds the old slide until the new picture is ready: a copy sharp for its box, or never.
    #[test]
    fn a_picture_is_ready_once_a_sharp_copy_is_here() {
        // A 4032 x 3024 photo letterboxed on a 1080p output needs 1440.
        let photo = |copies: Vec<u32>| Picture {
            size: Some((4032, 3024)),
            copies: copies.into_iter().map(|side| (copy(side), 0)).collect(),
            ..Picture::default()
        };
        let output = (1920., 1080.);
        assert!(!Picture::default().ready(output, false), "nothing decoded yet");
        assert!(!photo(vec![]).ready(output, false));
        assert!(!photo(vec![768]).ready(output, false), "the grid's copy is soft on the output");
        assert!(photo(vec![768, 1536]).ready(output, false));
        assert!(!photo(vec![1536]).ready(output, true), "filling the output needs 1920");
        assert!(Picture { failed: true, ..Picture::default() }.ready(output, false), "never decodes: don't wait");
    }

    /// NEXT asks 1280, Go asks 2048: the 1280 landing first must not let the output ask 2048 again.
    #[test]
    fn one_size_is_never_decoded_twice() {
        let mut picture = Picture::default();
        assert!(picture.ask(1280));
        assert!(!picture.ask(1280) && !picture.ask(512), "that size or a smaller one is on its way");
        assert!(picture.ask(2048));
        picture.landed(1280);
        assert!(!picture.ask(2048), "2048 is still on its way");
        picture.landed(2048);
        assert!(picture.ask(2048), "landed: a new ask decodes again");
    }

    /// The decoded copy is upright-sized for its box and in GPUI's BGRA order.
    #[test]
    fn a_picture_decodes_scaled_down_as_bgra() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("worship-badi-picture-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let red = dir.join("red.png");
        image::RgbaImage::from_pixel(1000, 500, image::Rgba([255, 0, 0, 255])).save(&red)?;
        // A 100 x 100 box needs it 100 wide: decoded at the first step, 256 x 128.
        let (pixels, size) = scaled_picture(&red, (100., 100.), false)?;
        assert_eq!((pixels.dimensions(), size), ((256, 128), (1000, 500)));
        assert_eq!(pixels.get_pixel(10, 10).0, [0, 0, 255, 255]);
        // A box bigger than the picture: its own size.
        assert_eq!(scaled_picture(&red, (3840., 2160.), true)?.0.dimensions(), (1000, 500));
        std::fs::write(dir.join("not.png"), "not a picture")?;
        assert!(scaled_picture(&dir.join("not.png"), (100., 100.), false).is_err());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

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
        // Offered only where the system can show it.
        assert_eq!(MediaKind::of(Path::new("IMG_0001.HEIC")), crate::platform::HEIC.then_some(MediaKind::Image));
    }

    /// Where the system reads HEIC (macOS: ImageIO), a HEIC photo decodes like any picture, at the size
    /// its box needs. `sips` makes one from a PNG, unturned: an EXIF turn is not tested here.
    #[test]
    fn heic_pictures_decode_where_the_system_reads_them() -> anyhow::Result<()> {
        if !crate::platform::HEIC {
            return Ok(());
        }
        let dir = std::env::temp_dir().join(format!("worship-badi-heic-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let png = dir.join("photo.png");
        image::RgbaImage::from_fn(600, 300, |x, _| image::Rgba(if x < 300 { [255, 0, 0, 255] } else { [0, 0, 255, 255] })).save(&png)?;
        let heic = dir.join("photo.heic");
        let made = std::process::Command::new("sips").args(["-s", "format", "heic"]).arg(&png).arg("--out").arg(&heic).output()?;
        assert!(made.status.success() && heic.is_file(), "{made:?}");
        // A 200 x 200 box needs it 200 wide: the first step, 256 x 128, as BGRA: red on the left, blue on the right.
        let (pixels, size) = scaled_picture(&heic, (200., 200.), false)?;
        assert_eq!((pixels.dimensions(), size), ((256, 128), (600, 300)));
        let [b, _, r, a] = pixels.get_pixel(40, 64).0;
        assert!(r > 200 && b < 60 && a == 255, "left {:?}", pixels.get_pixel(40, 64));
        let [b, _, r, _] = pixels.get_pixel(216, 64).0;
        assert!(b > 200 && r < 60, "right {:?}", pixels.get_pixel(216, 64));
        // The list's thumbnail too.
        make_thumb(&heic, &dir.join("thumb.png"))?;
        assert_eq!(image::open(dir.join("thumb.png"))?.to_rgba8().dimensions(), (128, 64));
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn clock_reads_minutes_then_hours() {
        assert_eq!(clock(0.), "0:00");
        assert_eq!(clock(65.4), "1:05");
        assert_eq!(clock(3725.), "1:02:05");
        assert_eq!(clock(-3.), "0:00");
        for secs in [0, 12, 65, 3599, 3725, 36_000] {
            assert_eq!(parse_clock(&clock(secs as f64)), Some(secs));
        }
        assert_eq!(parse_clock(" 90 "), Some(90));
        assert_eq!(parse_clock("90:00"), Some(5400));
        for bad in ["", ":", "x", "0:5", "0:60", "1:65:00", "0:005", "1:2:3:4", "-1", "+5", "0:-1", "0:12.5", "1 05", "99999"] {
            assert_eq!(parse_clock(bad), None, "{bad}");
        }
    }

    /// A thumbnail fits 128 x 72, turned as the photo's EXIF orientation says; a file that isn't a
    /// picture is an error, so the list falls back to the file itself.
    #[test]
    fn image_thumbnails_are_small_and_upright() -> anyhow::Result<()> {
        use image::{ImageEncoder, codecs::jpeg::JpegEncoder};
        let dir = std::env::temp_dir().join(format!("worship-badi-thumb-test-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        // 400 x 200, the left half black; EXIF says turn it a quarter clockwise (orientation 6).
        let photo = image::RgbImage::from_fn(400, 200, |x, _| image::Rgb(if x < 200 { [0; 3] } else { [255; 3] }));
        let exif = b"II\x2a\x00\x08\x00\x00\x00\x01\x00\x12\x01\x03\x00\x01\x00\x00\x00\x06\x00\x00\x00\x00\x00\x00\x00";
        let mut jpeg = vec![];
        let mut encoder = JpegEncoder::new(&mut jpeg);
        encoder.set_exif_metadata(exif.to_vec())?;
        encoder.write_image(&photo, 400, 200, image::ExtendedColorType::Rgb8)?;
        std::fs::write(dir.join("photo.jpg"), jpeg)?;
        let png = dir.join("photo-thumb.png");
        make_thumb(&dir.join("photo.jpg"), &png)?;
        // Upright it is 200 x 400 with the black half on top: 36 x 72.
        let thumb = image::open(&png)?.to_rgba8();
        assert_eq!(thumb.dimensions(), (36, 72));
        assert!(thumb.get_pixel(18, 10).0[0] < 40, "top half black");
        assert!(thumb.get_pixel(18, 62).0[0] > 215, "bottom half white");
        assert!(!dir.join("photo-thumb.partial").exists());
        std::fs::write(dir.join("not.jpg"), "not a picture")?;
        assert!(make_thumb(&dir.join("not.jpg"), &dir.join("not-thumb.png")).is_err());
        assert!(make_thumb(&dir.join("missing.jpg"), &dir.join("missing-thumb.png")).is_err());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    /// A four-page 400 x 300 pt PDF: the top half of page 1 black; page 2 turned a quarter clockwise,
    /// its left half black; page 3 cropped to its right 300 x 300, the left half black; page 4
    /// cropped to its bottom 400 x 200 and turned a quarter clockwise, the top half black.
    fn slides_pdf() -> Vec<u8> {
        pdf(
            &[
                "<</Type/Catalog/Pages 2 0 R>>",
                "<</Type/Pages/Kids[3 0 R 4 0 R 7 0 R 8 0 R]/Count 4/MediaBox[0 0 400 300]>>",
                "<</Type/Page/Parent 2 0 R/Contents 5 0 R>>",
                "<</Type/Page/Parent 2 0 R/Contents 6 0 R/Rotate 90>>",
                "<</Length 22>>stream\n0 g 0 150 400 150 re f\nendstream",
                "<</Length 20>>stream\n0 g 0 0 200 300 re f\nendstream",
                "<</Type/Page/Parent 2 0 R/Contents 6 0 R/CropBox[100 0 400 300]>>",
                "<</Type/Page/Parent 2 0 R/Contents 5 0 R/CropBox[0 0 400 200]/Rotate 90>>",
            ],
            "",
        )
    }

    /// A one-page PDF locked with the user password "secret" (40-bit RC4, standard security handler
    /// revision 2; /O and /U worked out for owner password "owner", /P -4 and this /ID).
    fn locked_pdf() -> Vec<u8> {
        pdf(
            &[
                "<</Type/Catalog/Pages 2 0 R>>",
                "<</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 400 300]>>",
                "<</Type/Page/Parent 2 0 R>>",
                "<</Filter/Standard/V 1/R 2/P -4\
                 /O<92FE0F4454AD4C9644693F33C07CB54F587DCE1E2682FE9ECEA6107A1EF630DD>\
                 /U<902D6C0D6B77ADEF97CA1C71E49308C613B917B2AD6EF711A0CB410737994360>>>",
            ],
            "/Encrypt 4 0 R/ID[<30313233343536373839616263646566><30313233343536373839616263646566>]",
        )
    }

    /// A PDF of `objects`, numbered from 1 (the first is the catalog), `trailer` added to its trailer.
    fn pdf(objects: &[&str], trailer: &str) -> Vec<u8> {
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = vec![];
        for (ix, object) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend(format!("{} 0 obj\n{object}\nendobj\n", ix + 1).bytes());
        }
        let (xref, size) = (pdf.len(), objects.len() + 1);
        pdf.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").bytes());
        for offset in offsets {
            pdf.extend(format!("{offset:010} 00000 n \n").bytes());
        }
        pdf.extend(format!("trailer\n<</Size {size}/Root 1 0 R{trailer}>>\nstartxref\n{xref}\n%%EOF\n").bytes());
        pdf
    }

    /// Pages render to both sizes, upright, cropped and turned as the PDF says, on white paper, at
    /// exactly the size asked for whatever the display's scale; a locked PDF is refused; all refused
    /// where the system can't draw PDFs. Runs on the Windows CI job too.
    #[test]
    fn pdf_pages_render_to_png() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("worship-badi-pdf-test-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let pdf = dir.join("slides.pdf");
        std::fs::write(&pdf, slides_pdf())?;
        let out = dir.join("pages");
        let none = &mut |_| {};
        if !crate::platform::pdf_slides() {
            assert!(render_pages(&pdf, &out, none).is_err());
            return Ok(std::fs::remove_dir_all(&dir)?);
        }
        // Each page lands once, in order, both sizes written by then.
        let mut landed = vec![];
        let count = render_pages(&pdf, &out, &mut |page| {
            assert!(page_file(&out, page, false).is_file() && page_file(&out, page, true).is_file());
            landed.push(page);
        })?;
        assert_eq!((count, landed), (4, vec![1, 2, 3, 4]));
        let full = image::open(out.join("1.png"))?.to_rgba8();
        // 400 x 300 fits 1920 x 1080 at 3.6x: 1440 x 1080.
        assert_eq!(full.dimensions(), (1440, 1080));
        assert_eq!(full.get_pixel(720, 10).0, [0, 0, 0, 255], "top half black");
        assert_eq!(full.get_pixel(720, 1070).0, [255, 255, 255, 255], "bottom half white paper");
        assert_eq!(image::open(out.join("1-thumb.png"))?.to_rgba8().dimensions(), (360, 270));
        // Turned: 300 x 400 fits 480 x 270 at 0.675x, and the black left half is now on top.
        let turned = image::open(out.join("2-thumb.png"))?.to_rgba8();
        assert!(turned.height() == 270 && (202..=203).contains(&turned.width()), "{:?}", turned.dimensions());
        assert_eq!(turned.get_pixel(100, 10).0, [0, 0, 0, 255], "top half black");
        assert_eq!(turned.get_pixel(100, 260).0, [255, 255, 255, 255], "bottom half white paper");
        // The crop box: 300 x 300 fits 1080 x 1080, its left third black.
        let cropped = image::open(out.join("3.png"))?.to_rgba8();
        assert_eq!(cropped.dimensions(), (1080, 1080));
        assert_eq!(cropped.get_pixel(300, 540).0, [0, 0, 0, 255], "left third black");
        assert_eq!(cropped.get_pixel(420, 540).0, [255, 255, 255, 255], "the rest white paper");
        // Cropped to 400 x 200 then turned: 200 x 400 fits at 2.7x, 540 x 1080; the top quarter of
        // the crop box, black, is now on the right.
        let both = image::open(out.join("4.png"))?.to_rgba8();
        assert_eq!(both.dimensions(), (540, 1080));
        assert_eq!(both.get_pixel(500, 540).0, [0, 0, 0, 255], "right quarter black");
        assert_eq!(both.get_pixel(360, 540).0, [255, 255, 255, 255], "the rest white paper");
        assert_eq!(image::open(out.join("4-thumb.png"))?.to_rgba8().dimensions(), (135, 270));
        let locked = dir.join("locked.pdf");
        std::fs::write(&locked, locked_pdf())?;
        let refused = render_pages(&locked, &dir.join("locked"), none).expect_err("a locked PDF renders");
        assert!(format!("{refused:#}").contains("password"), "{refused:#}");
        assert!(render_pages(&dir.join("missing.pdf"), &out, none).is_err());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
