use super::palette::{Channels, Palette, luminance, over};
use anyhow::{Context as _, Result};
use gpui_kit::{RenderImage, Rgba};
use image::{DynamicImage, ImageBuffer, Rgb, RgbImage, RgbaImage};
use std::borrow::Cow;
use std::sync::Arc;

/// Of the longer side: what a picture of the user's is kept at, and the most one is drawn from.
const KEPT: u32 = 1600;
const SOFT: f32 = 960.;
/// The words' contrast the wash aims for: a little over the 4.5 they must have, for what rounding takes.
const GOAL: f32 = 4.6;
/// Threads a picture is drawn on.
const BANDS: usize = 4;

/// A standard deviation, as a part of the picture's longer side. At 80 it is what the presets were chosen with.
fn softness(blur: u8) -> f32 {
    26. / 480. * (f32::from(blur) / 80.).powi(2)
}

pub fn decode(bytes: &[u8]) -> Result<RgbImage> {
    Ok(image::load_from_memory(bytes).context("can't read the background picture")?.into_rgb8())
}

/// A picture file as the library keeps it: turned upright, no larger than it is ever drawn, as a JPEG.
pub fn kept(path: &std::path::Path) -> Result<Vec<u8>> {
    let picture = crate::media::open_upright(path)?;
    let large = picture.width().max(picture.height()) > KEPT;
    let picture = if large { picture.thumbnail(KEPT, KEPT) } else { picture };
    let picture = opaque(picture);
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 88).encode_image(&picture)?;
    Ok(jpeg)
}

fn opaque(picture: DynamicImage) -> RgbImage {
    if picture.color().has_alpha() { on_grey(&picture.into_rgba8()) } else { picture.into_rgb8() }
}

/// A see-through pixel still has a colour, often one nobody has ever seen.
fn on_grey(picture: &RgbaImage) -> RgbImage {
    RgbImage::from_fn(picture.width(), picture.height(), |x, y| {
        let [r, g, b, a] = picture.get_pixel(x, y).0.map(u32::from);
        Rgb([r, g, b].map(|v| ((v * a + 128 * (255 - a)) / 255) as u8))
    })
}

pub fn tile(jpeg: &[u8], size: (u32, u32)) -> Result<Arc<RenderImage>> {
    Ok(cropped(decode(jpeg)?.into(), size))
}

pub fn tile_of_file(path: &std::path::Path, size: (u32, u32)) -> Result<Arc<RenderImage>> {
    let picture = crate::media::open_upright(path)?;
    // Shrunk first: turning a large picture opaque takes longer than drawing it small.
    let picture = if picture.width().min(picture.height()) > 1024 { picture.thumbnail(1600, 1600) } else { picture };
    Ok(cropped(opaque(picture).into(), size))
}

fn cropped(picture: DynamicImage, size: (u32, u32)) -> Arc<RenderImage> {
    // Cropped first: `resize_to_fill` makes a very thin picture enormous before it crops.
    let (w, h) = (picture.width(), picture.height());
    let (crop_w, crop_h) = (w.min((h * size.0).div_ceil(size.1)), h.min((w * size.1).div_ceil(size.0)));
    let picture = picture.crop_imm((w - crop_w) / 2, (h - crop_h) / 2, crop_w, crop_h);
    let mut pixels = picture.resize_exact(size.0, size.1, image::imageops::FilterType::Triangle).into_rgba8();
    pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    Arc::new(RenderImage::new([image::Frame::new(pixels)]))
}

pub struct Baked {
    pub pixels: RgbaImage,
    pub wash: f32,
}

impl Baked {
    pub fn image(self) -> Arc<RenderImage> {
        Arc::new(RenderImage::new([image::Frame::new(self.pixels)]))
    }
}

type Colors = ImageBuffer<Rgb<f32>, Vec<f32>>;

fn colors(picture: &RgbImage, blur: u8, palette: &Palette) -> Colors {
    let mut colors = soften(picture, softness(blur));
    colors.pixels_mut().for_each(|p| p.0 = saturate(saturate(p.0, 1.35), palette.saturation));
    colors
}

pub fn bake(picture: &RgbImage, blur: u8, palette: &Palette) -> Baked {
    let colors = colors(picture, blur, palette);
    let wash = palette.wash_for(&hardest(&colors, palette), GOAL);
    let (width, height) = drawn(picture, softness(blur));
    let (across, down) = (between(width, colors.width()), between(height, colors.height()));
    let mut pixels = RgbaImage::new(width, height);
    let fill = |top: usize, rows: &mut [u8]| {
        let mut random = 0x9e37_79b9_u32.wrapping_mul(top as u32 + 1);
        for (row, &(y0, y1, low)) in rows.chunks_mut(width as usize * 4).zip(&down[top..]) {
            for (pixel, &(x0, x1, right)) in row.as_chunks_mut::<4>().0.iter_mut().zip(&across) {
                let row = |y| mix(colors.get_pixel(x0, y).0, colors.get_pixel(x1, y).0, right);
                let washed = over(mix(row(y0), row(y1), low), Rgba { a: wash, ..palette.wash });
                let mut byte = |v: f32| {
                    random ^= random << 13;
                    random ^= random >> 17;
                    random ^= random << 5;
                    // Rounded up or down by chance: rounded all one way, the dark tones show bands.
                    (v * 255. + (random >> 8) as f32 / (1 << 24) as f32).clamp(0., 255.) as u8
                };
                // GPUI draws BGRA.
                *pixel = [byte(washed[2]), byte(washed[1]), byte(washed[0]), 255];
            }
        }
    };
    // At launch the first frame waits for it.
    let band = (height as usize).div_ceil(BANDS);
    std::thread::scope(|threads| {
        for (ix, rows) in pixels.chunks_mut(band * width as usize * 4).enumerate() {
            let fill = &fill;
            threads.spawn(move || fill(ix * band, rows));
        }
    });
    Baked { pixels, wash }
}

fn mix(a: Channels, b: Channels, by: f32) -> Channels {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * by)
}

/// For each of `large` pixels: the two of `small` its middle lies between, and how near it is to the second.
fn between(large: u32, small: u32) -> Vec<(u32, u32, f32)> {
    let last = small - 1;
    (0..large)
        .map(|at| {
            let at = ((at as f32 + 0.5) * small as f32 / large as f32 - 0.5).clamp(0., last as f32);
            (at as u32, (at as u32 + 1).min(last), at.fract())
        })
        .collect()
}

/// `picture`'s size with its longer side `side`, or its own when that is smaller.
fn sized(picture: &RgbImage, side: f32) -> (u32, u32) {
    let own = picture.width().max(picture.height());
    let by = side.min(own.min(KEPT) as f32) / own as f32;
    let small = |v: u32| ((v as f32 * by).round() as u32).max(1);
    (small(picture.width()), small(picture.height()))
}

/// Enough pixels that the dither is too fine to see.
fn drawn(picture: &RgbImage, softness: f32) -> (u32, u32) {
    sized(picture, softened(softness).max(SOFT))
}

/// A picture softened a lot has nothing to show in more pixels, and takes far less time and memory in few.
fn softened(softness: f32) -> f32 {
    16. / softness.max(0.001)
}

fn soften(picture: &RgbImage, softness: f32) -> Colors {
    let (width, height) = sized(picture, softened(softness));
    let picture = match width < picture.width() || height < picture.height() {
        true => Cow::Owned(image::imageops::thumbnail(picture, width, height)),
        false => Cow::Borrowed(picture),
    };
    let float = ImageBuffer::from_fn(width, height, |x, y| Rgb(picture.get_pixel(x, y).0.map(|v| f32::from(v) / 255.)));
    let sigma = softness * width.max(height) as f32;
    if sigma < 0.5 { float } else { image::imageops::fast_blur(&float, sigma) }
}

fn saturate(color: Channels, by: f32) -> Channels {
    let grey = 0.299 * color[0] + 0.587 * color[1] + 0.114 * color[2];
    color.map(|v| (grey + (v - grey) * by).clamp(0., 1.))
}

/// The pixels words are hardest to read over: once washed, the brightest under light words, the darkest under dark ones.
fn hardest(colors: &Colors, palette: &Palette) -> Vec<Channels> {
    const FEW: usize = 256;
    const ROUND: usize = 4096;
    let sign = if palette.dark { -1. } else { 1. };
    let wash = Rgba { a: palette.least_wash, ..palette.wash };
    let mut ranked: Vec<(f32, Channels)> = Vec::with_capacity(FEW + ROUND);
    for some in colors.as_chunks::<3>().0.chunks(ROUND) {
        ranked.extend(some.iter().map(|&c| (sign * brightness(over(c, wash)), c)));
        if ranked.len() > FEW {
            ranked.select_nth_unstable_by(FEW, |a, b| a.0.total_cmp(&b.0));
            ranked.truncate(FEW);
        }
    }
    // The real luminance decides among those the cheap one picked.
    ranked.sort_by(|a, b| (sign * luminance(over(a.1, wash))).total_cmp(&(sign * luminance(over(b.1, wash)))));
    ranked.truncate(64);
    ranked.into_iter().map(|(_, c)| c).collect()
}

/// `luminance` with a square for the curve: it ranks every pixel of a picture, where the curve itself takes longer
/// than the rest of the work.
fn brightness([r, g, b]: Channels) -> f32 {
    0.2126 * r * r + 0.7152 * g * g + 0.0722 * b * b
}
