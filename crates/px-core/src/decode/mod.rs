//! Decoding entry point. Picks a decoder by sniffed format.
//!
//! Submodules: jpeg (scaled IDCT), raster (image crate), anim, svg (resvg), raw (embedded
//! preview) and system (OS codecs).

mod anim;
mod jpeg;
mod raster;
mod raw;
mod svg;
mod system;

use crate::exif::read_orientation;
use crate::{DecodeError, DecodeRequest, Decoded, Format, Image, Pixels};
use std::fmt::Display;
use std::io::Read;
use std::path::Path;

/// Pixel-count limit; larger images are refused with `TooLarge`.
pub(crate) const MAX_PIXELS: u64 = 300_000_000;
/// Bytes sniffed to detect the format.
const HEAD_BYTES: u64 = 64;

/// Decodes `req.path`. Must be callable from any thread concurrently.
pub fn decode(req: &DecodeRequest<'_>) -> Result<Decoded, DecodeError> {
    let head = read_head(req.path)?;
    let format = Format::detect(&head, req.path).ok_or(DecodeError::Unsupported)?;
    if matches!(format, Format::Heif | Format::Avif | Format::Jxr) {
        return decode_with_system(req, format);
    }
    let bytes = std::fs::read(req.path)?;
    decode_bytes(req, &bytes, format)
}

fn read_head(path: &Path) -> Result<Vec<u8>, DecodeError> {
    let mut head = Vec::with_capacity(HEAD_BYTES as usize);
    std::fs::File::open(path)?
        .take(HEAD_BYTES)
        .read_to_end(&mut head)?;
    Ok(head)
}

fn decode_with_system(req: &DecodeRequest<'_>, format: Format) -> Result<Decoded, DecodeError> {
    if !req.allow_system {
        return Err(DecodeError::Unsupported);
    }
    system::decode_system(req, format)
}

fn decode_bytes(
    req: &DecodeRequest<'_>,
    bytes: &[u8],
    format: Format,
) -> Result<Decoded, DecodeError> {
    match format {
        Format::Jpeg => jpeg::decode(bytes, req.max_size, read_orientation(bytes), format),
        Format::Svg => svg::decode(bytes, req.max_size),
        Format::Raw => raw::decode(req, bytes),
        Format::Gif | Format::Webp | Format::Png if req.animate => {
            decode_animated_or_still(req, bytes, format)
        }
        _ => raster::decode(bytes, format, req.max_size),
    }
}

fn decode_animated_or_still(
    req: &DecodeRequest<'_>,
    bytes: &[u8],
    format: Format,
) -> Result<Decoded, DecodeError> {
    match anim::decode(bytes, format)? {
        Some(pixels) => {
            let first = pixels.first();
            let full_size = (first.width, first.height);
            Ok(Decoded {
                pixels,
                full_size,
                scaled: false,
                format,
            })
        }
        None => raster::decode(bytes, format, req.max_size),
    }
}

pub(crate) fn decode_error(e: impl Display) -> DecodeError {
    DecodeError::Decode(e.to_string())
}

pub(crate) fn check_pixels(width: u32, height: u32) -> Result<(), DecodeError> {
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(DecodeError::TooLarge);
    }
    Ok(())
}

/// The size of a `w` x `h` image scaled down to fit the box, keeping the aspect ratio.
/// Never enlarges and never returns a zero side.
pub(crate) fn fit_within(w: u32, h: u32, box_w: u32, box_h: u32) -> (u32, u32) {
    let sx = f64::from(box_w.max(1)) / f64::from(w.max(1));
    let sy = f64::from(box_h.max(1)) / f64::from(h.max(1));
    let scale = sx.min(sy).min(1.0);
    let side = |v: u32| ((f64::from(v) * scale).round() as u32).max(1);
    (side(w), side(h))
}

pub(crate) fn still(image: Image, full_size: (u32, u32), format: Format) -> Decoded {
    let scaled = image.width < full_size.0 || image.height < full_size.1;
    Decoded {
        pixels: Pixels::Still(image),
        full_size,
        scaled,
        format,
    }
}

#[cfg(test)]
mod tests;
