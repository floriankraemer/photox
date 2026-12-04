//! ImageIO decoding on macOS (HEIC, AVIF, RAW and whatever the system supports).

use crate::{DecodeError, DecodeRequest, Decoded, Format, Image, Pixels};
use objc2_core_foundation::{
    CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CFURL, CGPoint, CGRect, CGSize,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo,
};
use objc2_image_io::{
    CGImageSource, kCGImageSourceCreateThumbnailFromImageAlways,
    kCGImageSourceCreateThumbnailWithTransform, kCGImageSourceThumbnailMaxPixelSize,
};
use std::path::Path;

fn fail(what: &str) -> DecodeError {
    DecodeError::Decode(what.to_string())
}

pub(super) fn decode(req: &DecodeRequest<'_>, format: Format) -> Result<Decoded, DecodeError> {
    let url = CFURL::from_file_path(req.path).ok_or_else(|| fail("bad path"))?;
    // SAFETY: plain ImageIO call; no options.
    let source = unsafe { CGImageSource::with_url(&url, None) }.ok_or(DecodeError::Unsupported)?;
    let orientation = file_orientation(req.path);
    // A CGImage is decoded lazily, so asking for the full one only to learn its size is cheap.
    // SAFETY: index 0 of a valid source.
    let full = unsafe { source.image_at_index(0, None) }.ok_or_else(|| fail("no image"))?;
    let (fw, fh) = (CGImage::width(Some(&full)), CGImage::height(Some(&full)));
    let swapped = orientation >= 5;
    let full_size = if swapped { (fh, fw) } else { (fw, fh) };
    let full_size = (to_u32(full_size.0)?, to_u32(full_size.1)?);
    let wanted = req
        .max_size
        .filter(|m| m.0 < full_size.0 || m.1 < full_size.1);
    let mut image = match wanted {
        Some(max) => thumbnail(&source, max.0.max(max.1))?,
        None => crate::exif::apply_orientation(draw(&full)?, orientation),
    };
    if image.width == 0 || image.height == 0 {
        return Err(fail("empty image"));
    }
    let scaled = (image.width, image.height) != full_size;
    image.rgba.shrink_to_fit();
    Ok(Decoded {
        pixels: Pixels::Still(image),
        full_size,
        scaled,
        format,
    })
}

fn to_u32(v: usize) -> Result<u32, DecodeError> {
    u32::try_from(v).map_err(|_| DecodeError::TooLarge)
}

fn file_orientation(path: &Path) -> u16 {
    std::fs::read(path).map_or(1, |bytes| crate::exif::read_orientation(&bytes))
}

/// ImageIO scales and applies the orientation in one pass.
fn thumbnail(source: &CGImageSource, edge: u32) -> Result<Image, DecodeError> {
    let yes = CFBoolean::new(true);
    let size = CFNumber::new_i64(i64::from(edge));
    // SAFETY: reading ImageIO's constant option keys.
    let keys: [&CFString; 3] = unsafe {
        [
            kCGImageSourceCreateThumbnailFromImageAlways,
            kCGImageSourceCreateThumbnailWithTransform,
            kCGImageSourceThumbnailMaxPixelSize,
        ]
    };
    let values: [&CFType; 3] = [yes.as_ref(), yes.as_ref(), size.as_ref()];
    let options: CFRetained<CFDictionary<CFString, CFType>> =
        CFDictionary::from_slices(&keys, &values);
    // SAFETY: index 0 of a valid source with a well-formed options dictionary.
    let thumb = unsafe { source.thumbnail_at_index(0, Some(options.as_opaque())) }
        .ok_or_else(|| fail("no thumbnail"))?;
    draw(&thumb)
}

/// Draws `image` into a straight-alpha RGBA buffer.
fn draw(image: &CGImage) -> Result<Image, DecodeError> {
    let (w, h) = (CGImage::width(Some(image)), CGImage::height(Some(image)));
    if w == 0 || h == 0 {
        return Err(fail("empty image"));
    }
    let mut pixels = vec![0u8; w * h * 4];
    let space = CGColorSpace::new_device_rgb().ok_or_else(|| fail("no color space"))?;
    let info = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
    // SAFETY: `pixels` holds `h` rows of `w * 4` bytes and outlives the context, dropped right after drawing.
    let context = unsafe {
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            w,
            h,
            8,
            w * 4,
            Some(&space),
            info,
        )
    }
    .ok_or_else(|| fail("no bitmap context"))?;
    let rect = CGRect::new(CGPoint::ZERO, CGSize::new(w as f64, h as f64));
    CGContext::draw_image(Some(&context), rect, Some(image));
    drop(context);
    for p in pixels.as_chunks_mut::<4>().0 {
        unpremultiply(p);
    }
    Ok(Image {
        width: to_u32(w)?,
        height: to_u32(h)?,
        rgba: pixels,
    })
}

fn unpremultiply(p: &mut [u8; 4]) {
    let a = u32::from(p[3]);
    if a == 0 || a == 255 {
        return;
    }
    for c in &mut p[..3] {
        *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
    }
}
