use super::palette::{Channels, Palette, luminance, over};
use anyhow::{Context as _, Result};
use gpui_kit::{RenderImage, Rgba};
use image::{ImageBuffer, Rgb, RgbImage, RgbaImage};
use std::sync::Arc;

/// Of the longer side: what a picture of the user's is kept at, and the most one is drawn from.
const KEPT: u32 = 1600;
/// The least width a softened picture is drawn from.
const SOFT: f32 = 960.;
/// The words' contrast the wash aims for: a little over the 4.5 they must have, for what rounding takes.
const GOAL: f32 = 4.6;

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
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 88).encode_image(&picture.into_rgb8())?;
    Ok(jpeg)
}

/// As it is, cut to `size`: for a choice of pictures.
pub fn tile(jpeg: &[u8], size: (u32, u32)) -> Result<Arc<RenderImage>> {
    let picture = image::DynamicImage::from(decode(jpeg)?);
    let mut pixels = picture.resize_to_fill(size.0, size.1, image::imageops::FilterType::Triangle).into_rgba8();
    pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    Ok(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
}

/// Softened, coloured and washed: all that is left to do is draw it.
pub struct Baked {
    pub pixels: RgbaImage,
    pub wash: f32,
}

impl Baked {
    pub fn image(self) -> Arc<RenderImage> {
        Arc::new(RenderImage::new([image::Frame::new(self.pixels)]))
    }
}

/// The picture softened and coloured.
fn colors(picture: &RgbImage, blur: u8, palette: &Palette) -> Vec<Channels> {
    soften(picture, softness(blur)).pixels().map(|p| saturate(saturate(p.0, 1.35), palette.saturation)).collect()
}

pub fn bake(picture: &RgbImage, blur: u8, palette: &Palette) -> Baked {
    let (colors, size) = (colors(picture, blur, palette), drawn(picture, softness(blur)));
    let wash = palette.wash_for(&hardest(&colors, palette.dark), GOAL);
    let mut random = 0x9e37_79b9_u32;
    let mut pixels = RgbaImage::new(size.0, size.1);
    for (color, pixel) in colors.iter().zip(pixels.as_chunks_mut::<4>().0) {
        let washed = over(*color, Rgba { a: wash, ..palette.wash });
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
    Baked { pixels, wash }
}

/// The size a picture is drawn from: one softened a lot looks the same from fewer pixels.
fn drawn(picture: &RgbImage, softness: f32) -> (u32, u32) {
    let side = picture.width().max(picture.height());
    let drawn = (4. / softness.max(0.001)).max(SOFT).min(side.min(KEPT) as f32);
    let small = |v: u32| ((v as f32 * drawn / side as f32).round() as u32).max(1);
    (small(picture.width()), small(picture.height()))
}

fn soften(picture: &RgbImage, softness: f32) -> ImageBuffer<Rgb<f32>, Vec<f32>> {
    let (width, height) = drawn(picture, softness);
    let picture = match width < picture.width() || height < picture.height() {
        true => image::imageops::thumbnail(picture, width, height),
        false => picture.clone(),
    };
    let float = ImageBuffer::from_fn(width, height, |x, y| Rgb(picture.get_pixel(x, y).0.map(|v| f32::from(v) / 255.)));
    let sigma = softness * width.max(height) as f32;
    if sigma < 0.5 { float } else { image::imageops::fast_blur(&float, sigma) }
}

fn saturate(color: Channels, by: f32) -> Channels {
    let grey = 0.299 * color[0] + 0.587 * color[1] + 0.114 * color[2];
    color.map(|v| (grey + (v - grey) * by).clamp(0., 1.))
}

/// The pixels words are hardest to read over: the brightest under light words, the darkest under dark ones.
fn hardest(colors: &[Channels], dark: bool) -> Vec<Channels> {
    const FEW: usize = 256;
    let sign = if dark { -1. } else { 1. };
    let mut ranked: Vec<(f32, Channels)> = colors.iter().map(|&c| (sign * brightness(c), c)).collect();
    if ranked.len() > FEW {
        ranked.select_nth_unstable_by(FEW, |a, b| a.0.total_cmp(&b.0));
        ranked.truncate(FEW);
    }
    // The real luminance decides among those the cheap one picked.
    ranked.sort_by(|a, b| (sign * luminance(a.1)).total_cmp(&(sign * luminance(b.1))));
    ranked.truncate(64);
    ranked.into_iter().map(|(_, c)| c).collect()
}

/// `luminance` with a square for the curve: it ranks every pixel of a picture, where the curve itself takes longer
/// than the rest of the work.
fn brightness([r, g, b]: Channels) -> f32 {
    0.2126 * r * r + 0.7152 * g * g + 0.0722 * b * b
}
