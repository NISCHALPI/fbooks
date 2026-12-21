//! Turns whatever picture a book carries into a small WebP.

use std::io::Cursor;

use image::{DynamicImage, ImageDecoder, ImageReader, Limits, RgbImage, metadata::Orientation};

const MAX_WIDTH: u32 = 400;
const MAX_HEIGHT: u32 = 600;
/// A tiny file can claim an enormous picture. Larger than this is not decoded.
const MAX_PIXELS: u64 = 40_000_000;
const QUALITY: f32 = 82.0;

/// `None` for a picture that is broken or too big: a book is fine without a cover.
pub fn to_webp(data: &[u8]) -> Option<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return None;
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    picture.apply_orientation(orientation);
    if picture.width() > MAX_WIDTH || picture.height() > MAX_HEIGHT {
        picture = picture.thumbnail(MAX_WIDTH, MAX_HEIGHT);
    }
    let flat = on_white(picture);
    let encoded = webp::Encoder::from_rgb(&flat, flat.width(), flat.height()).encode(QUALITY);
    Some(encoded.to_vec())
}

/// Transparent parts would otherwise come out black.
fn on_white(picture: DynamicImage) -> RgbImage {
    if !picture.color().has_alpha() {
        return picture.into_rgb8();
    }
    let source = picture.into_rgba8();
    RgbImage::from_fn(source.width(), source.height(), |x, y| {
        let [r, g, b, a] = source.get_pixel(x, y).0;
        let over = |c: u8| {
            let (c, a) = (u16::from(c), u16::from(a));
            ((c * a + 255 * (255 - a)) / 255) as u8
        };
        image::Rgb([over(r), over(g), over(b)])
    })
}
