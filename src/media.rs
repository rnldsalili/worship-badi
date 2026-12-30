use anyhow::{Context as _, Result, bail};
use image::codecs::{jpeg::JpegDecoder, png::{PngDecoder, PngEncoder}, tiff::TiffDecoder, webp::WebPDecoder};
use image::{ImageFormat, metadata::Orientation};
use gpui_kit::prelude::*;
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{BufWriter, Cursor, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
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
            MediaKind::Image if crate::platform::HEIC => &["jpg", "jpeg", "png", "heic", "gif"],
            MediaKind::Image => &["jpg", "jpeg", "png", "gif"],
            MediaKind::Video => &["mp4", "mov", "m4v"],
            MediaKind::Audio => &["mp3", "m4a", "aac", "wav", "aif", "aiff"],
            MediaKind::Pdf => &["pdf"],
        }
    }

    pub fn of(path: &Path) -> Option<MediaKind> {
        let ext = path.extension()?.to_str()?;
        MediaKind::ALL.into_iter().find(|k| k.extensions().iter().any(|x| x.eq_ignore_ascii_case(ext)))
    }

    /// Stored in the `media.kind` column.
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

    pub fn available(self) -> bool {
        match self {
            MediaKind::Image => true,
            MediaKind::Video | MediaKind::Audio => crate::platform::video_plays(),
            MediaKind::Pdf => crate::platform::pdf_slides(),
        }
    }

    pub fn missing(self) -> Option<String> {
        match self {
            MediaKind::Image => None,
            MediaKind::Video | MediaKind::Audio => crate::platform::video_missing(),
            MediaKind::Pdf => crate::platform::pdf_missing(),
        }
    }
}

/// Length in ms (0 when the system can't tell) and a PDF's pages. Blocks: run it off the main thread.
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

pub fn clock(secs: f64) -> String {
    let s = secs.max(0.).round() as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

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

#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub name: SharedString,
    pub source: Source,
    pub fill: bool,
    pub repeat: bool,
    /// A video's showing (`video::media_video`): 0 is the muted, looping shared player (lists, an item not
    /// loaded); a loaded slide gets its own (`new_take`) each showing, so it starts from the beginning.
    pub take: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Image(PathBuf),
    /// Page from 1.
    Page(PathBuf, u32),
    Video(PathBuf),
    /// Never on screen: the operator plays it (`Live.media` never holds one).
    Audio(PathBuf),
}

impl Shown {
    pub fn sound(&self) -> Option<(&Path, u64)> {
        match &self.source {
            Source::Video(path) if self.take != 0 => Some((path, self.take)),
            _ => None,
        }
    }

    /// The page of a PDF, from 1.
    pub fn page(&self) -> Option<u32> {
        match self.source {
            Source::Page(_, page) => Some(page),
            _ => None,
        }
    }

    pub fn is_video(&self) -> bool {
        matches!(self.source, Source::Video(_))
    }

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

/// An `img` filling its box, the picture placed by `fit` alone. Trap: GPUI gives an `img` with no aspect ratio its
/// picture's, and taffy 0.16 lays a leaf out at least width ÷ ratio tall even with its height set, so a picture
/// narrower than its box (4:3 on 16:9) got a taller box and was drawn from the top, cut off at the bottom.
pub fn picture(path: impl Into<ImageSource>, fit: ObjectFit) -> Img {
    img(path).size_full().aspect_ratio(PICTURE_BOX_RATIO).object_fit(fit)
}

/// See `picture`: wider than any box a picture fills, so taffy never makes the box taller.
const PICTURE_BOX_RATIO: f32 = 1000.;

pub fn render(shown: &Shown, size: Size<Pixels>, motion: Motion, radius: Pixels, window: &mut Window, cx: &mut App) -> Div {
    let fit = || if shown.fill { ObjectFit::Cover } else { ObjectFit::Contain };
    let content = match &shown.source {
        Source::Image(path) => Some(picture_file(path.clone(), fit(), radius)),
        Source::Page(pdf, page) => {
            let thumb = f32::from(size.width) <= THUMB.0;
            // The next page decoded now at this size, so a key press shows it at once.
            if !thumb && let Some(next) = page_image(pdf, page + 1, false, Some(window), cx) {
                let px = (f32::from(size.width) * window.scale_factor(), f32::from(size.height) * window.scale_factor());
                picture_at(&next, px, shown.fill, None, false, cx);
            }
            page_image(pdf, *page, thumb, Some(window), cx).map(|path| picture_file(path, fit(), radius))
        }
        Source::Video(_) => {
            shown.video().map(|(path, take, repeat)| match motion {
                _ if motion.still(take) => poster(path, fit(), radius, window, cx),
                Motion::Full => crate::video::media_video(path, take, repeat, fit(), motion.every(), window, cx),
                _ => crate::video::video_plane(path, take, repeat, fit(), motion.every(), window, cx),
            })
        }
        Source::Audio(_) => None,
    };
    let bare = motion == Motion::Under && shown.is_video();
    div().size_full().relative().overflow_hidden().rounded(radius).when(!bare, |d| d.bg(black())).children(content)
}

/// A picture whole, for an `img`. GPUI's own loading by path keeps a failure for good.
pub fn whole_picture(path: PathBuf) -> ImageSource {
    let source = Resource::Path(path.clone().into());
    ImageSource::Custom(Arc::new(move |window, cx| {
        let loaded = window.use_asset::<ImageAssetLoader>(&source, cx);
        let bad_pictures = &mut cx.default_global::<BadPictures>().0;
        let Some(Err(e)) = &loaded else {
            if loaded.is_some() && let Some(bad) = bad_pictures.remove(&path) {
                // GPUI tells only the views that drew while it loaded. Deferred: during a draw it would do nothing.
                cx.defer(move |cx| bad.views.into_iter().for_each(|view| cx.notify(view)));
            }
            return loaded;
        };
        let bad = bad_pictures.entry(path.clone()).or_default();
        wait(&mut bad.views, window);
        if !std::mem::take(&mut bad.loading) {
            if bad.failed.rests(Instant::now()) {
                return loaded;
            }
            if bad.failed.0.is_some() {
                bad.loading = true;
                cx.remove_asset::<ImageAssetLoader>(&source);
                return window.use_asset::<ImageAssetLoader>(&source, cx);
            }
        }
        if bad.failed.note(Instant::now()) {
            log::error!("can't show the picture {}: {e}", path.display());
        }
        loaded
    }))
}

#[derive(Default)]
struct BadPictures(HashMap<PathBuf, BadPicture>);

impl Global for BadPictures {}

#[derive(Default)]
struct BadPicture {
    failed: Failure,
    /// Again, after it failed.
    loading: bool,
    views: Vec<EntityId>,
}

/// Decoded pictures that no output shows or has next (`kept_pictures`) stay up to this many bytes, the copy drawn longest
/// ago dropped first. CPU bytes only: each window that draws a copy also holds it in its GPU atlas until it is dropped.
const PICTURE_BUDGET: usize = 64 << 20;
/// A copy's longest side is a multiple of this (px), so resizing a window doesn't decode again at every size.
/// 1920 and 3840 are multiples of it.
const PICTURE_STEP: u32 = 128;
/// How soon a file that couldn't be shown is tried again, by the next view that draws it: it may be back.
const TRY_AGAIN: Duration = Duration::from_secs(3);

/// When a file last couldn't be shown, if it hasn't been since.
#[derive(Clone, Copy, Default)]
struct Failure(Option<Instant>);

impl Failure {
    /// Whether to log it: not each time a bad file is tried.
    fn note(&mut self, now: Instant) -> bool {
        self.0.replace(now).is_none()
    }

    fn rests(&self, now: Instant) -> bool {
        self.0.is_some_and(|at| now.saturating_duration_since(at) < TRY_AGAIN)
    }
}

#[derive(Default)]
struct Pictures {
    files: HashMap<PathBuf, Picture>,
    bytes: usize,
    /// Counts draws, to find the copy drawn longest ago.
    clock: u64,
    on_air: HashMap<EntityId, Vec<OnAir>>,
    /// Device pixels, as last drawn.
    outputs: HashMap<EntityId, (f32, f32)>,
    cued: Vec<PathBuf>,
}

/// What an output shows: its media and its theme's picture.
pub struct OnAir {
    pub media: Option<Arc<Shown>>,
    pub behind: Option<PathBuf>,
}

impl Global for Pictures {}

#[derive(Default)]
struct Picture {
    /// Another for a new file under an old name, so what was still decoding of the old one isn't taken for it.
    id: u64,
    /// Upright, once read.
    size: Option<(u32, u32)>,
    /// BGRA, as GPUI draws them, and when each was last drawn (`Pictures.clock`).
    copies: Vec<(Arc<RenderImage>, u64)>,
    /// The longest side asked of the decode in progress (`ask`).
    loading: Option<u32>,
    views: Vec<EntityId>,
    failed: Failure,
}

fn bytes(image: &RenderImage) -> usize {
    image.as_bytes(0).map_or(0, <[u8]>::len)
}

fn longest(image: &RenderImage) -> u32 {
    let size = image.size(0);
    size.width.0.max(size.height.0) as u32
}

fn needed(size: (u32, u32), bounds: (f32, f32), cover: bool) -> u32 {
    let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let (x, y) = (bounds.0 / w, bounds.1 / h);
    let scale = if cover { x.max(y) } else { x.min(y) }.min(1.);
    ((w.max(h) * scale).ceil() as u32).max(1)
}

fn stepped(need: u32, own: u32) -> u32 {
    need.div_ceil(PICTURE_STEP).saturating_mul(PICTURE_STEP).min(own)
}

/// Decoded at the size its box needs, in a bounded cache, never through `img`, which keeps every file decoded whole for
/// the session (a 12-megapixel photo is 49 MB, a GIF that much for every few frames, though only the first shows).
pub fn picture_file(path: PathBuf, fit: ObjectFit, radius: Pixels) -> AnyElement {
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
            if let Err(e) = window.paint_image(bounds, at, Corners::all(radius), image, 0, false) {
                log::error!("can't draw a picture: {e:#}");
            }
        },
    )
    .size_full()
    .into_any_element()
}

/// `window` None: decoded ahead, and nobody redraws when it lands.
fn picture_at(
    path: &Path,
    px: (f32, f32),
    cover: bool,
    window: Option<&Window>,
    queued: bool,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let (picture, now) = cx.default_global::<Pictures>().drawn(path);
    let need = picture.size.map(|size| needed(size, px, cover));
    let drawn = picture.copy_for(need, now);
    if let Some((image, true)) = drawn {
        return Some(image);
    }
    if let Some(window) = window {
        wait(&mut picture.views, window);
    }
    if picture.failed.rests(Instant::now()) {
        return drawn.map(|(image, _)| image);
    }
    // Its own size not known yet, the box's longest side stands in.
    let target = match picture.size.zip(need) {
        Some((size, need)) => stepped(need, size.0.max(size.1)),
        None => stepped(px.0.max(px.1).ceil() as u32, u32::MAX),
    };
    if picture.ask(target) {
        decode_picture((path.to_path_buf(), picture.id), px, cover, target, queued, cx);
    }
    drawn.map(|(image, _)| image)
}

impl Pictures {
    fn drawn(&mut self, path: &Path) -> (&mut Picture, u64) {
        self.clock += 1;
        let now = self.clock;
        (self.files.entry(path.to_path_buf()).or_insert_with(|| Picture { id: now, ..Picture::default() }), now)
    }

    /// Not if the file that was decoded is gone, or another now.
    fn asked(&self, path: &Path, id: u64) -> bool {
        self.files.get(path).is_some_and(|picture| picture.id == id)
    }
}

impl Picture {
    fn copy_for(&mut self, need: Option<u32>, now: u64) -> Option<(Arc<RenderImage>, bool)> {
        let sides = || self.copies.iter().map(|(image, _)| longest(image)).enumerate();
        let sharp = need.and_then(|need| sides().filter(|&(_, side)| side >= need).min_by_key(|&(_, side)| side));
        let (ix, _) = sharp.or_else(|| sides().max_by_key(|&(_, side)| side))?;
        let (image, used) = &mut self.copies[ix];
        *used = now;
        Some((image.clone(), sharp.is_some()))
    }

    fn ready(&self, px: (f32, f32), cover: bool) -> bool {
        let sharp = |size| self.copies.iter().any(|(image, _)| longest(image) >= needed(size, px, cover));
        self.failed.0.is_some() || self.size.is_some_and(sharp)
    }

    /// Not while that size or a bigger one is decoding. True marks it as decoding.
    fn ask(&mut self, target: u32) -> bool {
        let ask = self.loading.is_none_or(|loading| loading < target);
        if ask {
            self.loading = Some(target);
        }
        ask
    }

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

fn decode_picture((path, id): (PathBuf, u64), px: (f32, f32), cover: bool, target: u32, queued: bool, cx: &mut App) {
    cx.spawn(async move |cx| {
        let turn = if queued { Some(DECODING.acquire().await) } else { None };
        let src = path.clone();
        let decoded = cx.background_spawn(async move { scaled_picture(&src, px, cover) }).await;
        drop(turn);
        cx.update(|cx| {
            let pictures = cx.global_mut::<Pictures>();
            if !pictures.asked(&path, id) {
                return;
            }
            let Some(picture) = pictures.files.get_mut(&path) else { return };
            picture.landed(target);
            match decoded {
                Ok((pixels, size)) => {
                    picture.size = Some(size);
                    picture.failed = Failure::default();
                    pictures.bytes += pixels.len();
                    pictures.clock += 1;
                    let image = Arc::new(RenderImage::new([image::Frame::new(pixels)]));
                    picture.copies.push((image, pictures.clock));
                }
                Err(e) => {
                    if picture.failed.note(Instant::now()) {
                        log::error!("can't show the picture {}: {e:#}", path.display());
                    }
                }
            }
            let views = std::mem::take(&mut picture.views);
            evict_pictures(cx);
            views.into_iter().for_each(|view| cx.notify(view));
        });
    })
    .detach();
}

/// What output `view` shows now and next. Their copies are never dropped: a still output doesn't draw again, so they
/// would look unused.
pub fn on_air(view: EntityId, shown: Vec<OnAir>, cx: &mut App) {
    cx.default_global::<Pictures>().on_air.insert(view, shown);
}

pub fn output_drawn(view: EntityId, px: (f32, f32), cx: &mut App) {
    cx.default_global::<Pictures>().outputs.insert(view, px);
}

pub fn output_closed(view: EntityId, cx: &mut App) {
    let pictures = cx.default_global::<Pictures>();
    pictures.on_air.remove(&view);
    pictures.outputs.remove(&view);
}

/// Decoded now at the largest output's size, not waiting for a turn, and kept while cued, so Go draws them sharp in
/// its first frame.
pub fn warm(next: &[OnAir], cx: &mut App) {
    let media = next.iter().filter_map(|next| next.media.as_deref()).filter_map(|m| Some((picture_path(m, cx)?, m.fill)));
    let cued: HashSet<_> = media.chain(next.iter().filter_map(|next| Some((next.behind.clone()?, true)))).collect();
    let pictures = cx.default_global::<Pictures>();
    pictures.cued = cued.iter().map(|(path, _)| path.clone()).collect();
    let largest = pictures.outputs.values().copied().max_by(|a, b| (a.0 * a.1).total_cmp(&(b.0 * b.1)));
    let Some(px) = largest else { return };
    for (path, cover) in cued {
        picture_at(&path, px, cover, None, false, cx);
    }
}

/// Whether it draws sharp now, or a video has its first picture; if not, asks for it. One that couldn't be decoded is
/// ready, also while it is tried again: a bad file never holds up a slide.
pub fn ready(shown: &Shown, px: (f32, f32), window: &mut Window, cx: &mut App) -> bool {
    let path = match &shown.source {
        Source::Image(path) => path.clone(),
        Source::Page(pdf, page) => match page_image(pdf, *page, false, None, cx) {
            Some(path) => path,
            None => return cx.global::<Pages>().0.get(pdf).is_some_and(|pdf| pdf.finished),
        },
        Source::Video(_) => {
            let fit = if shown.fill { ObjectFit::Cover } else { ObjectFit::Contain };
            return shown.video().is_none_or(|(path, take, repeat)| crate::video::ready(path, take, repeat, fit, window, cx));
        }
        Source::Audio(_) => return true,
    };
    ready_file(&path, px, shown.fill, cx)
}

pub fn ready_file(path: &Path, px: (f32, f32), cover: bool, cx: &mut App) -> bool {
    picture_at(path, px, cover, None, false, cx);
    cx.global::<Pictures>().files.get(path).is_some_and(|picture| picture.ready(px, cover))
}

fn picture_path(shown: &Shown, cx: &App) -> Option<PathBuf> {
    match &shown.source {
        Source::Image(path) => Some(path.clone()),
        Source::Page(pdf, page) => {
            let pdf = cx.try_global::<Pages>()?.0.get(pdf)?;
            pdf.dir.as_ref().filter(|_| (1..=pdf.done).contains(page)).map(|dir| page_file(dir, *page, false))
        }
        _ => None,
    }
}

/// What the outputs show and what is cued.
fn kept_pictures(cx: &App) -> HashSet<PathBuf> {
    let Some(pictures) = cx.try_global::<Pictures>() else { return HashSet::new() };
    let on_air = || pictures.on_air.values().flatten();
    let media = on_air().filter_map(|shown| picture_path(shown.media.as_ref()?, cx));
    let behind = on_air().filter_map(|shown| shown.behind.clone());
    media.chain(behind).chain(pictures.cued.iter().cloned()).collect()
}

/// The copy just decoded is the newest, so it stays.
fn evict_pictures(cx: &mut App) {
    let kept = kept_pictures(cx);
    for image in cx.global_mut::<Pictures>().evict(PICTURE_BUDGET, &kept) {
        cx.drop_image(image, None);
    }
}

impl Pictures {
    fn evict(&mut self, budget: usize, kept: &HashSet<PathBuf>) -> Vec<Arc<RenderImage>> {
        let mut dropped = vec![];
        let on_air = self.files.iter().filter(|(path, _)| kept.contains(*path)).flat_map(|(_, picture)| &picture.copies);
        let on_air: usize = on_air.map(|(image, _)| bytes(image)).sum();
        while self.bytes > budget + on_air {
            let copies = self.files.iter().filter(|(path, _)| !kept.contains(*path));
            let oldest = copies.flat_map(|(path, p)| p.copies.iter().enumerate().map(move |(ix, (_, used))| (*used, path, ix))).min();
            let Some((_, path, ix)) = oldest else { break };
            let path = path.clone();
            let Some(picture) = self.files.get_mut(&path) else { break };
            let (image, _) = picture.copies.remove(ix);
            self.bytes -= bytes(&image);
            dropped.push(image);
        }
        dropped
    }
}

/// Blocks: run it off the main thread.
fn scaled_picture(path: &Path, px: (f32, f32), cover: bool) -> Result<(image::RgbaImage, (u32, u32))> {
    let (mut pixels, size) = open_upright(path, |size| stepped(needed(size, px, cover), size.0.max(size.1)))?;
    // GPUI draws BGRA, as its own decoder makes it.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Ok((pixels, size))
}

/// Turned as its EXIF orientation says, as GPUI turns an `img`, with its longest side at most what `side` gives for its
/// own size (upright), which comes with it. Blocks: run it off the main thread.
pub fn open_upright(path: &Path, side: impl FnOnce((u32, u32)) -> u32) -> Result<(image::RgbaImage, (u32, u32))> {
    use Orientation::{Rotate90, Rotate90FlipH, Rotate270, Rotate270FlipH};
    let bytes = std::fs::read(path)?;
    let Ok(format) = image::guess_format(&bytes) else {
        let size = crate::platform::picture_size(path).unwrap_or_default();
        let side = side(size);
        let picture = crate::platform::read_picture(path, (side < size.0.max(size.1)).then_some(side))?;
        return Ok((picture, size));
    };
    // Not `ImageReader` or `load_from_memory_with_format`: the app would hold a second copy of every decoder `image` has.
    let (own, turned, whole) = match format {
        ImageFormat::Jpeg => header(JpegDecoder::new(Cursor::new(&bytes))?)?,
        ImageFormat::Png => header(PngDecoder::new(Cursor::new(&bytes))?)?,
        ImageFormat::WebP => header(WebPDecoder::new(Cursor::new(&bytes))?)?,
        ImageFormat::Tiff => header(TiffDecoder::new(Cursor::new(&bytes))?)?,
        _ => {
            let picture = image::load_from_memory(&bytes)?;
            ((picture.width(), picture.height()), Orientation::NoTransforms, Some(picture))
        }
    };
    let size = if matches!(turned, Rotate90 | Rotate90FlipH | Rotate270 | Rotate270FlipH) { (own.1, own.0) } else { own };
    let side = side(size);
    let smaller = side < own.0.max(own.1);
    if smaller
        && format == ImageFormat::Jpeg
        && let Some(picture) = crate::platform::small_jpeg(path, side)
        && same_shape(picture.dimensions(), size)
    {
        return Ok((picture, size));
    }
    let mut picture = match whole {
        Some(picture) => picture,
        None => image::load_from_memory(&bytes)?,
    };
    if smaller {
        picture = picture.thumbnail(side, side);
    }
    picture.apply_orientation(turned);
    Ok((picture.into_rgba8(), size))
}

/// ImageIO stretches a picture whose dots per inch differ across and down; `image` draws its pixels as they are.
fn same_shape(small: (u32, u32), whole: (u32, u32)) -> bool {
    let scale = small.0.max(small.1) as f32 / whole.0.max(whole.1) as f32;
    (small.0 as f32 - whole.0 as f32 * scale).abs() <= 1. && (small.1 as f32 - whole.1 as f32 * scale).abs() <= 1.
}

type Header = ((u32, u32), Orientation, Option<image::DynamicImage>);

fn header(mut decoder: impl image::ImageDecoder) -> Result<Header> {
    Ok((decoder.dimensions(), decoder.orientation()?, None))
}

/// Not `save` or `save_with_format`, which bring an encoder for every format `image` has.
pub fn write_png<P>(picture: &image::ImageBuffer<P, Vec<u8>>, png: &Path) -> Result<()>
where
    P: image::PixelWithColorType<Subpixel = u8>,
{
    let mut file = BufWriter::new(File::create(png)?);
    picture.write_with_encoder(PngEncoder::new(&mut file))?;
    Ok(file.flush()?)
}

const FULL: (f32, f32) = (1920., 1080.);
const THUMB: (f32, f32) = (480., 270.);

#[derive(Default)]
struct Pages(HashMap<PathBuf, Pdf>);

impl Global for Pages {}

/// Pages render in order, so pages 1 to `done` are on disk.
#[derive(Default)]
struct Pdf {
    /// Another for a new file under an old name, as `Picture::id`.
    id: u64,
    dir: Option<PathBuf>,
    done: u32,
    /// Every page is on disk, or the PDF couldn't be read, also while it is tried again.
    finished: bool,
    rendering: bool,
    /// With no page to show. One that failed after some would render those again at each try.
    failed: Failure,
    views: Vec<EntityId>,
}

/// `page` from 1. None until rendered, then the views that asked redraw (none for no `window`).
pub fn page_image(pdf: &Path, page: u32, thumb: bool, window: Option<&Window>, cx: &mut App) -> Option<PathBuf> {
    static MADE: AtomicU64 = AtomicU64::new(0);
    let made = || Pdf { id: MADE.fetch_add(1, Ordering::Relaxed), ..Pdf::default() };
    let p = cx.default_global::<Pages>().0.entry(pdf.to_path_buf()).or_insert_with(made);
    if let Some(dir) = p.dir.as_ref().filter(|_| (1..=p.done).contains(&page)) {
        return Some(page_file(dir, page, thumb));
    }
    let failed = p.failed.0.is_some();
    if let Some(window) = window.filter(|_| !p.finished || failed) {
        wait(&mut p.views, window);
    }
    if p.rendering || (p.finished && !failed) || p.failed.rests(Instant::now()) {
        return None;
    }
    p.rendering = true;
    let id = p.id;
    let (landed, mut lands) = futures::channel::mpsc::unbounded();
    let src = pdf.to_path_buf();
    let rendered = cx.background_spawn(async move {
        cached_pages(&src, &mut |dir, done| _ = landed.unbounded_send((dir.to_path_buf(), done)))
    });
    let path = pdf.to_path_buf();
    cx.spawn(async move |cx| {
        use futures::StreamExt as _;
        // Pages as they land, until the render drops its sender.
        while let Some((dir, done)) = lands.next().await {
            cx.update(|cx| {
                let Some(p) = cx.global_mut::<Pages>().0.get_mut(&path).filter(|p| p.id == id) else { return };
                (p.dir, p.done) = (Some(dir), done);
                p.views.clone().into_iter().for_each(|view| cx.notify(view));
            });
        }
        let rendered = rendered.await;
        cx.update(|cx| {
            let Some(p) = cx.global_mut::<Pages>().0.get_mut(&path).filter(|p| p.id == id) else { return };
            (p.finished, p.rendering) = (true, false);
            // Tried again, and still nothing to draw: they wait on.
            let in_vain = p.failed.0.is_some() && p.dir.is_none();
            p.failed = Failure((rendered.is_err() && p.dir.is_none()).then(Instant::now));
            if in_vain {
                return;
            }
            if let Err(e) = rendered {
                log::error!("can't show PDF {}: {e:#}", path.display());
            }
            let views = std::mem::take(&mut p.views);
            views.into_iter().for_each(|view| cx.notify(view));
        });
    })
    .detach();
    None
}

/// Only the views that asked redraw when it lands, never every window.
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
/// size and modification time, so a changed file is made again. Only old decks are ever removed (`prune`).
fn cache_path(file: &Path, folder: &str) -> Result<PathBuf> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let meta = std::fs::metadata(file).with_context(|| format!("can't read {}", file.display()))?;
    let mut hash = DefaultHasher::new();
    (file, meta.len(), meta.modified().ok()).hash(&mut hash);
    let stem = file.file_stem().map_or_else(|| "media".into(), |s| s.to_string_lossy());
    let root = dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("worship-badi").join(folder);
    Ok(root.join(format!("{stem}-{:016x}", hash.finish())))
}

/// A deck shown after longer than this is drawn again.
const UNUSED: Duration = Duration::from_secs(90 * 24 * 3600);

/// Deletes the decks in `folder` last opened `UNUSED` ago: one of 60 slides is tens of MB, more with photos, and nothing
/// else removes it when its file is deleted or changed.
fn prune(folder: &Path, now: std::time::SystemTime, in_use: &HashSet<PathBuf>) {
    let decks = std::fs::read_dir(folder).into_iter().flatten().flatten();
    for deck in decks.filter(|deck| !in_use.contains(&deck.path())) {
        // Written when a deck is made and each time it is opened. One cut short has only its folder's time.
        let used = std::fs::metadata(deck.path().join("pages")).or_else(|_| deck.metadata()).and_then(|meta| meta.modified());
        if used.is_ok_and(|used| now.duration_since(used).is_ok_and(|unused| unused > UNUSED))
            && let Err(e) = std::fs::remove_dir_all(deck.path())
        {
            log::warn!("can't delete the old slides in {}: {e}", deck.path().display());
        }
    }
}

/// The decks opened since launch, kept whatever the clock said then. Locked while `prune` deletes, so none is opened
/// meanwhile.
static OPENED: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Mutex::default);

fn cached_pages(pdf: &Path, landed: &mut dyn FnMut(&Path, u32)) -> Result<()> {
    let dir = cache_path(pdf, "pdf-pages")?;
    let opened = || OPENED.lock().unwrap_or_else(PoisonError::into_inner);
    opened().insert(dir.clone());
    if let Some(n) = std::fs::read_to_string(dir.join("pages")).ok().and_then(|n| n.trim().parse().ok()) {
        landed(&dir, n);
        // Says it is in use (`prune`).
        _ = std::fs::write(dir.join("pages"), n.to_string());
        return Ok(());
    }
    if let Some(folder) = dir.parent() {
        prune(folder, std::time::SystemTime::now(), &opened());
    }
    let n = render_pages(pdf, &dir, &mut |page| landed(&dir, page))?;
    // Written last: a render cut short is done again.
    std::fs::write(dir.join("pages"), n.to_string())?;
    Ok(())
}

/// Saved on a few threads while the next page is drawn, as making a PNG takes longer than drawing most pages; they land
/// in order all the same.
fn render_pages(pdf: &Path, dir: &Path, landed: &mut dyn FnMut(u32)) -> Result<u32> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let most = cores.saturating_sub(1).clamp(1, SAVERS);
    std::thread::scope(|scope| {
        let mut saving: VecDeque<(u32, std::thread::ScopedJoinHandle<Result<()>>)> = VecDeque::new();
        let mut last = 0;
        let mut land = |(number, saved): (u32, std::thread::ScopedJoinHandle<Result<()>>)| -> Result<()> {
            saved.join().map_err(|_| anyhow::anyhow!("saving page {number} failed"))??;
            // None lands past one that failed: every page up to the last that landed is taken to be there.
            if number == last + 1 {
                last = number;
                landed(number);
            }
            Ok(())
        };
        let count = crate::platform::render_pdf(pdf, &[FULL], &mut |number, _, page| {
            while saving.len() >= most || saving.front().is_some_and(|(_, saved)| saved.is_finished()) {
                saving.pop_front().map_or(Ok(()), &mut land)?;
            }
            saving.push_back((number, scope.spawn(move || save_page(page, dir, number))));
            Ok(())
        });
        // Those drawn before a page that failed still land.
        saving.into_iter().try_for_each(land)?;
        count
    })
}

/// Each holds a page, 8 MB.
const SAVERS: usize = 4;

fn save_page(page: image::RgbaImage, dir: &Path, number: u32) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    write_png(&page, &page_file(dir, number, false))?;
    let page = image::DynamicImage::from(page).thumbnail(THUMB.0 as u32, THUMB.1 as u32);
    write_png(&page.into_rgba8(), &page_file(dir, number, true))
}

/// The media list's thumbnails fit this (px): twice its 80×45 frame, so sharp on a Retina screen.
const IMAGE_THUMB: (u32, u32) = (160, 90);

#[derive(Default)]
struct Thumbs {
    made: HashMap<PathBuf, Thumb>,
    waiting: VecDeque<(PathBuf, Make)>,
    views: Vec<EntityId>,
}

#[derive(Default)]
struct Thumb {
    /// Once made: its picture, or the file itself if that can't be saved.
    made: Option<PathBuf>,
    waiting: bool,
    failed: Failure,
    /// The file that failed.
    bad: Option<Stamp>,
}

/// A file's size and time.
type Stamp = (u64, Option<std::time::SystemTime>);

/// None if it can't be opened, as when another program has it locked.
fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::File::open(path).and_then(|file| file.metadata()).ok()?;
    Some((meta.len(), meta.modified().ok()))
}

/// Blocks: run it off the main thread.
type Make = fn(&Path) -> Result<PathBuf>;

impl Global for Thumbs {}

pub fn image_thumb(path: &Path, window: &Window, cx: &mut App) -> Option<PathBuf> {
    made(path, cached_thumb, window, cx)
}

/// A video's first frame in its place, so no player opens for a thumbnail or NEXT. Where none can be made, the video
/// plays.
pub fn poster(path: &Path, fit: ObjectFit, radius: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
    match made(path, cached_poster, window, cx) {
        Some(still) if still != path => picture_file(still, fit, radius),
        None if cx.global::<Thumbs>().made.get(path).is_none_or(|still| still.failed.0.is_none()) => div().into_any_element(),
        _ => crate::video::media_video(path, 0, true, fit, Duration::ZERO, window, cx),
    }
}

/// A video's first frame, once made; none for one that has none to give.
pub fn video_still(path: &Path, window: &Window, cx: &mut App) -> Option<PathBuf> {
    made(path, cached_poster, window, cx).filter(|still| still != path)
}

/// Forgets what was made from `path`, a deleted file, so a new one under its name gets its own. An output that shows it
/// keeps it.
pub fn forget(path: &Path, cx: &mut App) {
    cx.default_global::<Thumbs>().made.remove(path);
    if !kept_pictures(cx).contains(path) {
        drop_picture(path, cx);
    }
}

/// `path` is a new file: what draws an older one of that name, or waits for it, draws this one.
pub fn written(path: &Path, cx: &mut App) {
    cx.default_global::<Thumbs>().made.remove(path);
    if let Some(pages) = cx.default_global::<Pages>().0.remove(path) {
        pages.views.into_iter().for_each(|view| cx.notify(view));
    }
    drop_picture(path, cx);
}

/// Draws every page of a PDF, so that all of them can be shown at once. Blocks: run it off the main thread.
pub fn prepare_pages(pdf: &Path) -> Result<()> {
    cached_pages(pdf, &mut |_, _| ())
}

fn drop_picture(path: &Path, cx: &mut App) {
    let pictures = cx.default_global::<Pictures>();
    let Some(picture) = pictures.files.remove(path) else { return };
    for (image, _) in picture.copies {
        cx.global_mut::<Pictures>().bytes -= bytes(&image);
        cx.drop_image(image, None);
    }
    picture.views.into_iter().for_each(|view| cx.notify(view));
}

fn made(path: &Path, make: Make, window: &Window, cx: &mut App) -> Option<PathBuf> {
    let thumbs = cx.default_global::<Thumbs>();
    let thumb = thumbs.made.entry(path.to_path_buf()).or_default();
    if thumb.made.is_some() {
        return thumb.made.clone();
    }
    wait(&mut thumbs.views, window);
    if thumb.waiting || thumb.failed.rests(Instant::now()) {
        return None;
    }
    thumb.waiting = true;
    thumbs.waiting.push_back((path.to_path_buf(), make));
    // One at a time, by the one task the first request starts: a bin of phone photos would
    // otherwise decode them all at once, each tens of MB.
    if thumbs.waiting.len() > 1 {
        return None;
    }
    cx.spawn(async move |cx| {
        while let Some((path, make)) = cx.update(|cx| cx.global::<Thumbs>().waiting.front().cloned()) {
            let bad = cx.update(|cx| cx.global::<Thumbs>().made.get(&path).and_then(|thumb| thumb.bad));
            let src = path.clone();
            let (file, made) = cx.background_spawn(async move {
                let file = stamp(&src);
                // The same file fails again, and a video that has no still redraws, so asks, as long as it plays.
                let same = file.is_some() && file == bad;
                (file, if same { Err(anyhow::anyhow!("it is the same file")) } else { make(&src) })
            })
            .await;
            cx.update(|cx| {
                let thumbs = cx.global_mut::<Thumbs>();
                thumbs.waiting.pop_front();
                // `forget` came first.
                let Some(thumb) = thumbs.made.get_mut(&path) else { return };
                thumb.waiting = false;
                match made {
                    Ok(made) => thumb.made = Some(made),
                    Err(e) => {
                        thumb.bad = file;
                        // Tried again, and still nothing to draw: they wait on.
                        if !thumb.failed.note(Instant::now()) {
                            return;
                        }
                        log::error!("can't make a thumbnail of {}: {e:#}", path.display());
                    }
                }
                // Each lands on its own: the list fills as they come. Redraws within a frame coalesce.
                let views = if thumbs.waiting.is_empty() { std::mem::take(&mut thumbs.views) } else { thumbs.views.clone() };
                views.into_iter().for_each(|view| cx.notify(view));
            });
        }
    })
    .detach();
    None
}

fn cached_thumb(path: &Path) -> Result<PathBuf> {
    let mut png = cache_path(path, "media-thumbs")?.into_os_string();
    png.push("-thumb.png");
    let png = PathBuf::from(png);
    Ok(if png.is_file() { png } else { saved(&small(path)?, png, path) })
}

fn small(path: &Path) -> Result<image::RgbaImage> {
    let (wide, tall) = IMAGE_THUMB;
    let side = |(w, h): (u32, u32)| if w * tall >= h * wide { wide } else { tall * w.max(h) / h.max(1) };
    Ok(open_upright(path, |size| side(size).min(size.0.max(size.1)))?.0)
}

#[cfg(test)]
pub(crate) fn make_thumb(path: &Path, png: &Path) -> Result<()> {
    save_png(&small(path)?, png)
}

/// The file itself where the picture can't be saved (a full disk), for good: each try would decode it again.
fn saved(picture: &image::RgbaImage, png: PathBuf, path: &Path) -> PathBuf {
    match save_png(picture, &png) {
        Ok(()) => png,
        Err(e) => {
            log::warn!("can't save the thumbnail of {}, showing the file itself: {e:#}", path.display());
            path.to_path_buf()
        }
    }
}

/// A video's still fits this (px): NEXT is 320 points wide, 640 pixels on a Retina screen.
const POSTER: (u32, u32) = (960, 540);

fn cached_poster(path: &Path) -> Result<PathBuf> {
    let mut png = cache_path(path, "video-stills")?.into_os_string();
    png.push(".png");
    let png = PathBuf::from(png);
    Ok(if png.is_file() { png } else { saved(&crate::video::poster(path, POSTER)?, png, path) })
}

fn save_png(thumb: &image::RgbaImage, png: &Path) -> Result<()> {
    if let Some(dir) = png.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Renamed into place once whole, so one cut short is made again.
    let partial = png.with_extension("partial");
    write_png(thumb, &partial)?;
    Ok(std::fs::rename(&partial, png)?)
}

#[cfg(test)]
mod tests {
    use super::{Failure, MediaKind, Picture, Pictures, RenderImage, TRY_AGAIN, clock, longest, parse_clock, make_thumb, needed, page_file};
    use super::{render_pages, scaled_picture, stamp, stepped};
    use std::collections::HashSet;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Instant;
    use gpui_kit::{Bounds, DevicePixels, ObjectFit, Size, point, px, size};
    use std::path::Path;

    #[test]
    fn a_picture_is_placed_in_the_slide_by_its_fit() {
        let slide = Bounds { origin: point(px(0.), px(0.)), size: size(px(1920.), px(1080.)) };
        let placed = |fit: ObjectFit, w: i32, h: i32| {
            let b = fit.get_bounds(slide, Size { width: DevicePixels(w), height: DevicePixels(h) });
            [b.origin.x, b.origin.y, b.size.width, b.size.height].map(f32::from)
        };
        assert_eq!(placed(ObjectFit::Contain, 1600, 1200), [240., 0., 1440., 1080.]);
        assert_eq!(placed(ObjectFit::Cover, 1600, 1200), [0., -180., 1920., 1440.]);
        assert_eq!(placed(ObjectFit::Contain, 1080, 1920), [656.25, 0., 607.5, 1080.]);
        assert_eq!(placed(ObjectFit::Contain, 2880, 1080), [0., 180., 1920., 720.]);
        assert_eq!(placed(ObjectFit::Cover, 2880, 1080), [-480., 0., 2880., 1080.]);
        assert_eq!(placed(ObjectFit::Contain, 1920, 1080), [0., 0., 1920., 1080.]);
    }

    #[test]
    fn a_copy_is_as_long_as_its_box_needs_in_128_px_steps() {
        assert_eq!(needed((4032, 3024), (1920., 1080.), false), 1440);
        assert_eq!(needed((4032, 3024), (1920., 1080.), true), 1920);
        assert_eq!(needed((4032, 3024), (3840., 2160.), false), 2880);
        assert_eq!(needed((3024, 4032), (640., 360.), false), 360);
        assert_eq!(needed((800, 600), (3840., 2160.), true), 800);
        assert_eq!((stepped(1440, 4032), stepped(1920, 4032), stepped(1, 4032)), (1536, 1920, 128));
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

    /// A still output doesn't draw again, so its copy looks unused however long it stays on air.
    #[test]
    fn a_copy_on_air_is_never_dropped() {
        let mut pictures = Pictures::default();
        for (name, side, used) in [("a.jpg", 2048, 1), ("b.jpg", 1024, 2), ("c.jpg", 1024, 3), ("d.jpg", 1024, 4)] {
            let image = copy(side);
            pictures.bytes += image.as_bytes(0).unwrap().len();
            pictures.files.entry(name.into()).or_default().copies.push((image, used));
        }
        // What is on air doesn't count: three copies of 1 MB, room for two.
        let budget = 2 << 20;
        let dropped = pictures.evict(budget, &HashSet::from([PathBuf::from("a.jpg")]));
        assert_eq!(dropped.iter().map(|image| longest(image)).collect::<Vec<_>>(), [1024]);
        assert!(pictures.files[Path::new("b.jpg")].copies.is_empty() && !pictures.files[Path::new("a.jpg")].copies.is_empty());
        assert!(pictures.evict(0, &HashSet::from([PathBuf::from("a.jpg")])).len() == 2);
        assert_eq!(pictures.files[Path::new("a.jpg")].copies.len(), 1);
    }

    #[test]
    fn what_was_decoding_of_a_replaced_file_is_not_the_new_ones() {
        let (mut pictures, path) = (Pictures::default(), Path::new("a.jpg"));
        let old = pictures.drawn(path).0.id;
        assert_eq!(pictures.drawn(path).0.id, old);
        assert!(pictures.asked(path, old));
        pictures.files.remove(path);
        assert!(!pictures.asked(path, old), "deleted");
        let new = pictures.drawn(path).0.id;
        assert!(!pictures.asked(path, old) && pictures.asked(path, new), "written again");
    }

    #[test]
    fn a_picture_is_ready_once_a_sharp_copy_is_here() {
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
        assert!(Picture { failed: Failure(Some(Instant::now())), ..Picture::default() }.ready(output, false), "a bad file: don't wait");
    }

    #[test]
    fn a_bad_file_is_tried_now_and_then_and_logged_once() {
        let (mut failed, now) = (Failure::default(), Instant::now());
        assert!(!failed.rests(now));
        assert!(failed.note(now));
        assert!(failed.rests(now) && failed.rests(now + TRY_AGAIN / 2) && !failed.rests(now + TRY_AGAIN));
        assert!(!failed.note(now + TRY_AGAIN));
        assert!(failed.rests(now + TRY_AGAIN * 3 / 2) && !failed.rests(now + TRY_AGAIN * 2));
    }

    #[test]
    fn a_replaced_file_is_not_the_one_that_failed() -> anyhow::Result<()> {
        let file = std::env::temp_dir().join(format!("worship-badi-stamp-test-{}", std::process::id()));
        std::fs::write(&file, "half")?;
        let bad = stamp(&file);
        assert!(bad.is_some() && stamp(&file) == bad);
        std::fs::write(&file, "the whole")?;
        assert_ne!(stamp(&file), bad);
        std::fs::remove_file(&file)?;
        assert_eq!(stamp(&file), None);
        Ok(())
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

    #[test]
    fn a_picture_decodes_scaled_down_as_bgra() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("worship-badi-picture-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let red = dir.join("red.png");
        image::RgbaImage::from_pixel(1000, 500, image::Rgba([255, 0, 0, 255])).save(&red)?;
        let (pixels, size) = scaled_picture(&red, (100., 100.), false)?;
        assert_eq!((pixels.dimensions(), size), ((128, 64), (1000, 500)));
        assert_eq!(pixels.get_pixel(10, 10).0, [0, 0, 255, 255]);
        assert_eq!(scaled_picture(&red, (3840., 2160.), true)?.0.dimensions(), (1000, 500));
        std::fs::write(dir.join("not.png"), "not a picture")?;
        assert!(scaled_picture(&dir.join("not.png"), (100., 100.), false).is_err());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    /// A photo's own colour profile is not applied, whatever size it is decoded at.
    #[test]
    fn a_photo_decoded_small_keeps_the_colour_values_of_its_file() -> anyhow::Result<()> {
        use image::{ImageEncoder, codecs::jpeg::JpegEncoder};
        let dir = std::env::temp_dir().join(format!("worship-badi-profile-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let photo = image::RgbImage::from_pixel(1200, 600, image::Rgb([220, 60, 40]));
        let mut jpeg = vec![];
        let mut encoder = JpegEncoder::new_with_quality(&mut jpeg, 95);
        // A Mac's; elsewhere the photo has none.
        if let Ok(profile) = std::fs::read("/System/Library/ColorSync/Profiles/Display P3.icc") {
            encoder.set_icc_profile(profile)?;
        }
        encoder.write_image(&photo, 1200, 600, image::ExtendedColorType::Rgb8)?;
        std::fs::write(dir.join("photo.jpg"), jpeg)?;
        let (pixels, size) = scaled_picture(&dir.join("photo.jpg"), (500., 500.), false)?;
        assert_eq!((pixels.dimensions(), size), ((512, 256), (1200, 600)));
        let bgr = pixels.get_pixel(100, 100).0;
        assert!(bgr.iter().zip([40u8, 60, 220, 255]).all(|(is, was)| is.abs_diff(was) <= 3), "{bgr:?}");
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
        assert_eq!(MediaKind::of(Path::new("IMG_0001.HEIC")), crate::platform::HEIC.then_some(MediaKind::Image));
    }

    /// `sips` makes the HEIC from a PNG, unturned: an EXIF turn is not tested here.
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
        let (pixels, size) = scaled_picture(&heic, (200., 200.), false)?;
        assert_eq!((pixels.dimensions(), size), ((256, 128), (600, 300)));
        let [b, _, r, a] = pixels.get_pixel(40, 64).0;
        assert!(r > 200 && b < 60 && a == 255, "left {:?}", pixels.get_pixel(40, 64));
        let [b, _, r, _] = pixels.get_pixel(216, 64).0;
        assert!(b > 200 && r < 60, "right {:?}", pixels.get_pixel(216, 64));
        make_thumb(&heic, &dir.join("thumb.png"))?;
        assert_eq!(image::open(dir.join("thumb.png"))?.to_rgba8().dimensions(), (160, 80));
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

    #[test]
    fn a_small_copy_keeps_the_shape_and_the_turn_of_its_file() -> anyhow::Result<()> {
        use image::codecs::{jpeg::{JpegEncoder, PixelDensity, PixelDensityUnit}, webp::WebPEncoder};
        use image::ImageEncoder;
        let dir = std::env::temp_dir().join(format!("worship-badi-shape-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let photo = image::RgbImage::from_pixel(1200, 600, image::Rgb([220, 60, 40]));
        let mut jpeg = vec![];
        let mut encoder = JpegEncoder::new(&mut jpeg);
        encoder.set_pixel_density(PixelDensity { density: (300, 72), unit: PixelDensityUnit::Inches });
        encoder.write_image(&photo, 1200, 600, image::ExtendedColorType::Rgb8)?;
        std::fs::write(dir.join("dpi.jpg"), jpeg)?;
        assert_eq!(scaled_picture(&dir.join("dpi.jpg"), (500., 500.), false)?.0.dimensions(), (512, 256));
        let mut webp = vec![];
        let mut encoder = WebPEncoder::new_lossless(&mut webp);
        encoder.set_exif_metadata(QUARTER_TURN.to_vec())?;
        encoder.write_image(&photo, 1200, 600, image::ExtendedColorType::Rgb8)?;
        std::fs::write(dir.join("turned.webp"), webp)?;
        let (pixels, size) = scaled_picture(&dir.join("turned.webp"), (500., 500.), false)?;
        assert_eq!((pixels.dimensions(), size), ((256, 512), (600, 1200)));
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    /// EXIF orientation 6: turned a quarter clockwise.
    const QUARTER_TURN: &[u8] =
        b"II\x2a\x00\x08\x00\x00\x00\x01\x00\x12\x01\x03\x00\x01\x00\x00\x00\x06\x00\x00\x00\x00\x00\x00\x00";

    #[test]
    fn image_thumbnails_are_small_and_upright() -> anyhow::Result<()> {
        use image::{ImageEncoder, codecs::jpeg::JpegEncoder};
        let dir = std::env::temp_dir().join(format!("worship-badi-thumb-test-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        // 400 x 200, the left half black.
        let photo = image::RgbImage::from_fn(400, 200, |x, _| image::Rgb(if x < 200 { [0; 3] } else { [255; 3] }));
        let mut jpeg = vec![];
        let mut encoder = JpegEncoder::new(&mut jpeg);
        encoder.set_exif_metadata(QUARTER_TURN.to_vec())?;
        encoder.write_image(&photo, 400, 200, image::ExtendedColorType::Rgb8)?;
        std::fs::write(dir.join("photo.jpg"), jpeg)?;
        let png = dir.join("photo-thumb.png");
        make_thumb(&dir.join("photo.jpg"), &png)?;
        let thumb = image::open(&png)?.to_rgba8();
        assert_eq!(thumb.dimensions(), (45, 90));
        assert!(thumb.get_pixel(22, 12).0[0] < 40, "top half black");
        assert!(thumb.get_pixel(22, 78).0[0] > 215, "bottom half white");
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

    #[test]
    fn a_deck_long_unused_is_deleted() -> anyhow::Result<()> {
        let folder = std::env::temp_dir().join(format!("worship-badi-prune-test-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&folder);
        for deck in ["old", "used", "cut short"] {
            std::fs::create_dir_all(folder.join(deck))?;
            std::fs::write(folder.join(deck).join("1.png"), "a page")?;
        }
        let now = std::time::SystemTime::now();
        for (deck, at) in [("old", now), ("used", now + super::UNUSED)] {
            std::fs::write(folder.join(deck).join("pages"), "1")?;
            std::fs::File::options().write(true).open(folder.join(deck).join("pages"))?.set_modified(at)?;
        }
        super::prune(&folder, now + super::UNUSED / 2, &HashSet::new());
        assert_eq!(std::fs::read_dir(&folder)?.count(), 3, "none is old enough yet");
        let later = now + super::UNUSED + super::TRY_AGAIN;
        super::prune(&folder, later, &["old", "cut short"].map(|deck| folder.join(deck)).into());
        assert_eq!(std::fs::read_dir(&folder)?.count(), 3, "those opened since launch stay");
        super::prune(&folder, later, &HashSet::new());
        let left: Vec<_> = std::fs::read_dir(&folder)?.map(|e| e.map(|e| e.file_name())).collect::<Result<_, _>>()?;
        assert_eq!(left, ["used"]);
        super::prune(&folder.join("missing"), now, &HashSet::new());
        std::fs::remove_dir_all(&folder)?;
        Ok(())
    }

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
        let mut landed = vec![];
        let count = render_pages(&pdf, &out, &mut |page| {
            assert!(page_file(&out, page, false).is_file() && page_file(&out, page, true).is_file());
            landed.push(page);
        })?;
        assert_eq!((count, landed), (4, vec![1, 2, 3, 4]));
        let full = image::open(out.join("1.png"))?.to_rgba8();
        assert_eq!(full.dimensions(), (1440, 1080));
        assert_eq!(full.get_pixel(720, 10).0, [0, 0, 0, 255], "top half black");
        assert_eq!(full.get_pixel(720, 1070).0, [255, 255, 255, 255], "bottom half white paper");
        assert_eq!(image::open(out.join("1-thumb.png"))?.to_rgba8().dimensions(), (360, 270));
        let turned = image::open(out.join("2-thumb.png"))?.to_rgba8();
        assert!(turned.height() == 270 && (202..=203).contains(&turned.width()), "{:?}", turned.dimensions());
        assert_eq!(turned.get_pixel(100, 10).0, [0, 0, 0, 255], "top half black");
        assert_eq!(turned.get_pixel(100, 260).0, [255, 255, 255, 255], "bottom half white paper");
        let cropped = image::open(out.join("3.png"))?.to_rgba8();
        assert_eq!(cropped.dimensions(), (1080, 1080));
        assert_eq!(cropped.get_pixel(300, 540).0, [0, 0, 0, 255], "left third black");
        assert_eq!(cropped.get_pixel(420, 540).0, [255, 255, 255, 255], "the rest white paper");
        let both = image::open(out.join("4.png"))?.to_rgba8();
        assert_eq!(both.dimensions(), (540, 1080));
        assert_eq!(both.get_pixel(500, 540).0, [0, 0, 0, 255], "right quarter black");
        assert_eq!(both.get_pixel(360, 540).0, [255, 255, 255, 255], "the rest white paper");
        assert_eq!(image::open(out.join("4-thumb.png"))?.to_rgba8().dimensions(), (135, 270));
        let (broken, mut landed) = (dir.join("broken"), vec![]);
        std::fs::create_dir_all(broken.join("2.png"))?;
        assert!(render_pages(&pdf, &broken, &mut |page| landed.push(page)).is_err(), "page 2 can't be saved");
        assert_eq!(landed, [1], "none lands past it");
        let locked = dir.join("locked.pdf");
        std::fs::write(&locked, locked_pdf())?;
        let refused = render_pages(&locked, &dir.join("locked"), none).expect_err("a locked PDF renders");
        assert!(format!("{refused:#}").contains("password"), "{refused:#}");
        assert!(render_pages(&dir.join("missing.pdf"), &out, none).is_err());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
