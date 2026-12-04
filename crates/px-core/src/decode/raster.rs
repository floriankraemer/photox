//! Raster formats through the image crate, with an optional fast_image_resize downscale so
//! the decoded cache stays small.

use super::{check_pixels, decode_error, fit_within, still};
use crate::exif::{apply_orientation, read_orientation, swaps_axes};
use crate::{DecodeError, Decoded, Format, Image};
use fast_image_resize::images::{Image as FirImage, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::io::Cursor;

const MAX_ALLOC: u64 = 2 * 1024 * 1024 * 1024;

pub(super) fn decode(
    bytes: &[u8],
    format: Format,
    max: Option<(u32, u32)>,
) -> Result<Decoded, DecodeError> {
    let image = read_rgba(bytes, format)?;
    let orientation = match format {
        Format::Png | Format::Webp | Format::Tiff => read_orientation(bytes),
        _ => 1,
    };
    let swap = swaps_axes(orientation);
    let full_size = if swap {
        (image.height, image.width)
    } else {
        (image.width, image.height)
    };
    let image = match max.and_then(|m| shrink_target(&image, swap, m)) {
        Some((w, h)) => resize(&image, w, h)?,
        None => image,
    };
    Ok(still(
        apply_orientation(image, orientation),
        full_size,
        format,
    ))
}

fn image_format(format: Format) -> Result<ImageFormat, DecodeError> {
    Ok(match format {
        Format::Png => ImageFormat::Png,
        Format::Gif => ImageFormat::Gif,
        Format::Webp => ImageFormat::WebP,
        Format::Bmp => ImageFormat::Bmp,
        Format::Tiff => ImageFormat::Tiff,
        Format::Ico => ImageFormat::Ico,
        Format::Tga => ImageFormat::Tga,
        Format::Qoi => ImageFormat::Qoi,
        Format::Pnm => ImageFormat::Pnm,
        _ => return Err(DecodeError::Unsupported),
    })
}

fn read_rgba(bytes: &[u8], format: Format) -> Result<Image, DecodeError> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), image_format(format)?);
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let decoder = reader.into_decoder().map_err(decode_error)?;
    let (w, h) = decoder.dimensions();
    check_pixels(w, h)?;
    let rgba = DynamicImage::from_decoder(decoder)
        .map_err(decode_error)?
        .into_rgba8();
    Ok(Image {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

/// The size to shrink to when the image is more than twice as large as the box (given in
/// display space; `swap` converts it to the image's own axes).
fn shrink_target(image: &Image, swap: bool, (box_w, box_h): (u32, u32)) -> Option<(u32, u32)> {
    let (box_w, box_h) = if swap { (box_h, box_w) } else { (box_w, box_h) };
    let (w, h) = fit_within(image.width, image.height, box_w, box_h);
    (u64::from(w) * 2 < u64::from(image.width)).then_some((w, h))
}

/// Resamples straight-alpha RGBA to `width` x `height`.
pub(super) fn resize(image: &Image, width: u32, height: u32) -> Result<Image, DecodeError> {
    let source = ImageRef::new(image.width, image.height, &image.rgba, PixelType::U8x4)
        .map_err(decode_error)?;
    let mut target = FirImage::new(width, height, PixelType::U8x4);
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear));
    Resizer::new()
        .resize(&source, &mut target, &options)
        .map_err(decode_error)?;
    Ok(Image {
        width,
        height,
        rgba: target.into_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage, Rgba, RgbaImage};

    fn encode(img: &DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut out = Vec::new();
        img.write_to(&mut Cursor::new(&mut out), format).unwrap();
        out
    }

    #[test]
    fn lossless_formats_round_trip() {
        let src = RgbaImage::from_fn(5, 3, |x, y| Rgba([x as u8 * 40, y as u8 * 70, 9, 255]));
        let dynamic = DynamicImage::ImageRgba8(src.clone());
        let cases = [
            (ImageFormat::Png, Format::Png),
            (ImageFormat::Bmp, Format::Bmp),
            (ImageFormat::Tiff, Format::Tiff),
            (ImageFormat::Tga, Format::Tga),
            (ImageFormat::Qoi, Format::Qoi),
            (ImageFormat::Gif, Format::Gif),
            (ImageFormat::WebP, Format::Webp),
            (ImageFormat::Ico, Format::Ico),
        ];
        for (image_format, format) in cases {
            let bytes = encode(&dynamic, image_format);
            let d = decode(&bytes, format, None).unwrap();
            assert_eq!(d.full_size, (5, 3), "{format:?}");
            assert!(!d.scaled);
            assert_eq!(d.format, format);
        }
    }

    #[test]
    fn png_pixels_are_preserved() {
        let src = RgbaImage::from_fn(4, 4, |x, y| Rgba([x as u8, y as u8, 7, 200]));
        let bytes = encode(&DynamicImage::ImageRgba8(src.clone()), ImageFormat::Png);
        let d = decode(&bytes, Format::Png, None).unwrap();
        assert_eq!(d.pixels.first().rgba, src.into_raw());
    }

    #[test]
    fn pnm_decodes() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(3, 2, Rgb([1, 2, 3])));
        let bytes = encode(&img, ImageFormat::Pnm);
        let d = decode(&bytes, Format::Pnm, None).unwrap();
        assert_eq!(d.full_size, (3, 2));
    }

    #[test]
    fn much_larger_images_are_downscaled_to_the_box() {
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(400, 200, Rgba([9, 9, 9, 255])));
        let bytes = encode(&img, ImageFormat::Png);
        let d = decode(&bytes, Format::Png, Some((100, 100))).unwrap();
        assert_eq!(d.full_size, (400, 200));
        assert!(d.scaled);
        assert_eq!((d.pixels.first().width, d.pixels.first().height), (100, 50));
        let near = decode(&bytes, Format::Png, Some((300, 300))).unwrap();
        assert!(!near.scaled);
        assert_eq!(near.pixels.first().width, 400);
    }

    #[test]
    fn unsupported_format_is_rejected() {
        assert!(matches!(
            decode(b"x", Format::Heif, None),
            Err(DecodeError::Unsupported)
        ));
    }
}
