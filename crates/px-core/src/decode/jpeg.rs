//! JPEG through the scaled IDCT: a 24 MP photo decodes at 1/8 size without ever building the
//! full image.

use super::{check_pixels, decode_error, still};
use crate::exif::{Orientation, apply_orientation, swaps_axes};
use crate::{DecodeError, Decoded, Format, Image};
use jpeg_decoder::{Decoder, ImageInfo, PixelFormat};
use std::io::Cursor;

/// Decodes a JPEG stream at the smallest IDCT scale that still covers `max` (a box in
/// display space, after `orientation`). Trailing bytes after the EOI marker are ignored.
pub(super) fn decode(
    bytes: &[u8],
    max: Option<(u32, u32)>,
    orientation: Orientation,
    format: Format,
) -> Result<Decoded, DecodeError> {
    let mut decoder = Decoder::new(Cursor::new(bytes));
    decoder.read_info().map_err(decode_error)?;
    let info = decoder.info().ok_or(DecodeError::Unsupported)?;
    let (w, h) = (u32::from(info.width), u32::from(info.height));
    check_pixels(w, h)?;
    let full_size = if swaps_axes(orientation) {
        (h, w)
    } else {
        (w, h)
    };
    let divisor = max.map_or(1, |m| divisor(full_size, m));
    if divisor > 1 {
        let scaled_w = u16::try_from((w / divisor).max(1)).unwrap_or(u16::MAX);
        let scaled_h = u16::try_from((h / divisor).max(1)).unwrap_or(u16::MAX);
        decoder.scale(scaled_w, scaled_h).map_err(decode_error)?;
    }
    let pixels = decoder.decode().map_err(decode_error)?;
    let info = decoder.info().ok_or(DecodeError::Unsupported)?;
    let image = apply_orientation(to_rgba(&info, &pixels)?, orientation);
    Ok(still(image, full_size, format))
}

/// Header dimensions of the JPEG at the start of `bytes`; `None` when it is not decodable here
/// (for example lossless JPEG inside a DNG).
pub(super) fn probe(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut decoder = Decoder::new(Cursor::new(bytes));
    decoder.read_info().ok()?;
    let info = decoder.info()?;
    Some((u32::from(info.width), u32::from(info.height)))
}

/// The largest IDCT divisor (8, 4, 2 or 1) whose output still covers the image fitted to `max`.
fn divisor((w, h): (u32, u32), (box_w, box_h): (u32, u32)) -> u32 {
    let (box_w, box_h) = (box_w.max(1), box_h.max(1));
    [8, 4, 2]
        .into_iter()
        .find(|d| w >= d * box_w || h >= d * box_h)
        .unwrap_or(1)
}

fn to_rgba(info: &ImageInfo, pixels: &[u8]) -> Result<Image, DecodeError> {
    let (width, height) = (u32::from(info.width), u32::from(info.height));
    let count = width as usize * height as usize;
    let mut rgba = Vec::with_capacity(count * 4);
    match info.pixel_format {
        PixelFormat::RGB24 => rgb_to_rgba(pixels, count, &mut rgba),
        PixelFormat::L8 => gray_to_rgba(pixels, count, 1, &mut rgba),
        PixelFormat::L16 => gray_to_rgba(pixels, count, 2, &mut rgba),
        PixelFormat::CMYK32 => cmyk_to_rgba(pixels, count, &mut rgba),
    }
    if rgba.len() != count * 4 {
        return Err(DecodeError::Decode(
            "pixel buffer does not match the image size".into(),
        ));
    }
    Ok(Image {
        width,
        height,
        rgba,
    })
}

fn rgb_to_rgba(pixels: &[u8], count: usize, out: &mut Vec<u8>) {
    for p in pixels.as_chunks::<3>().0.iter().take(count) {
        out.extend_from_slice(&[p[0], p[1], p[2], 255]);
    }
}

/// `stride` is the bytes per sample; 16-bit samples are big endian, the high byte is kept.
fn gray_to_rgba(pixels: &[u8], count: usize, stride: usize, out: &mut Vec<u8>) {
    for sample in pixels.chunks_exact(stride).take(count) {
        out.extend_from_slice(&[sample[0], sample[0], sample[0], 255]);
    }
}

/// jpeg-decoder returns Adobe-inverted CMYK; this is the usual naive conversion.
fn cmyk_to_rgba(pixels: &[u8], count: usize, out: &mut Vec<u8>) {
    for p in pixels.as_chunks::<4>().0.iter().take(count) {
        let k = u16::from(p[3]);
        let channel = |i: usize| (u16::from(p[i]) * k / 255) as u8;
        out.extend_from_slice(&[channel(0), channel(1), channel(2), 255]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exif::jpeg_with_orientation;
    use image::{ImageFormat, Rgb, RgbImage};

    fn jpeg(w: u32, h: u32) -> Vec<u8> {
        let img = RgbImage::from_fn(w, h, |x, y| Rgb([(x % 256) as u8, (y % 256) as u8, 90]));
        let mut out = Vec::new();
        img.write_to(&mut Cursor::new(&mut out), ImageFormat::Jpeg)
            .unwrap();
        out
    }

    #[test]
    fn divisor_picks_the_smallest_scale_covering_the_box() {
        assert_eq!(divisor((2000, 1000), (500, 500)), 4);
        assert_eq!(divisor((800, 400), (100, 100)), 8);
        assert_eq!(divisor((800, 400), (400, 400)), 2);
        assert_eq!(divisor((800, 400), (800, 400)), 1);
        assert_eq!(divisor((800, 400), (3000, 3000)), 1);
    }

    #[test]
    fn full_resolution_without_a_box() {
        let d = decode(&jpeg(64, 32), None, 1, Format::Jpeg).unwrap();
        assert_eq!(d.full_size, (64, 32));
        assert!(!d.scaled);
        assert_eq!((d.pixels.first().width, d.pixels.first().height), (64, 32));
    }

    #[test]
    fn scaled_idct_shrinks_but_keeps_the_box_covered() {
        let d = decode(&jpeg(800, 400), Some((100, 100)), 1, Format::Jpeg).unwrap();
        let img = d.pixels.first();
        assert_eq!(d.full_size, (800, 400));
        assert!(d.scaled);
        assert!(img.width < 800 && img.width >= 100);
        assert_eq!(img.rgba.len(), (img.width * img.height * 4) as usize);
    }

    #[test]
    fn orientation_six_swaps_the_dimensions() {
        let bytes = jpeg_with_orientation(&jpeg(64, 32), 6);
        let d = decode(
            &bytes,
            None,
            crate::exif::read_orientation(&bytes),
            Format::Jpeg,
        )
        .unwrap();
        assert_eq!(d.full_size, (32, 64));
        assert_eq!((d.pixels.first().width, d.pixels.first().height), (32, 64));
    }

    #[test]
    fn probe_reads_the_header_only() {
        assert_eq!(probe(&jpeg(48, 16)), Some((48, 16)));
        assert_eq!(probe(b"nope"), None);
    }
}
