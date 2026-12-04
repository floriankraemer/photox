//! EXIF orientation: read it (decode) and rewrite it (lossless JPEG rotation save).

use crate::Image;
use std::io::Cursor;

/// EXIF orientation values 1..=8; 1 = normal.
pub type Orientation = u16;

/// Reads the EXIF orientation of a JPEG/TIFF/HEIF/WebP/PNG file; `1` when absent.
pub fn read_orientation(bytes: &[u8]) -> Orientation {
    parse_orientation(bytes).unwrap_or(1)
}

fn parse_orientation(bytes: &[u8]) -> Option<Orientation> {
    let exif = ::exif::Reader::new()
        .read_from_container(&mut Cursor::new(bytes))
        .ok()?;
    let field = exif.get_field(::exif::Tag::Orientation, ::exif::In::PRIMARY)?;
    let value = u16::try_from(field.value.get_uint(0)?).ok()?;
    (1..=8).contains(&value).then_some(value)
}

/// Whether the orientation exchanges width and height (values 5..=8).
pub fn swaps_axes(orientation: Orientation) -> bool {
    (5..=8).contains(&orientation)
}

/// Where source pixel (0, 0) lands in the destination buffer and how the index moves per source
/// column and per source row.
struct Mapping {
    base: isize,
    step_x: isize,
    step_y: isize,
}

fn mapping(orientation: Orientation, w: isize, h: isize) -> Option<Mapping> {
    let (base, step_x, step_y) = match orientation {
        2 => (w - 1, -1, w),
        3 => (w * h - 1, -1, -w),
        4 => ((h - 1) * w, 1, -w),
        5 => (0, h, 1),
        6 => (h - 1, h, -1),
        7 => (w * h - 1, -h, -1),
        8 => ((w - 1) * h, -h, 1),
        _ => return None,
    };
    Some(Mapping {
        base,
        step_x,
        step_y,
    })
}

/// Applies an EXIF orientation (1..=8) to decoded pixels.
pub fn apply_orientation(img: Image, orientation: Orientation) -> Image {
    let (w, h) = (img.width as usize, img.height as usize);
    let Some(map) = mapping(orientation, w as isize, h as isize) else {
        return img;
    };
    if w == 0 || h == 0 || img.rgba.len() != w * h * 4 {
        return img;
    }
    let mut out = vec![0u8; img.rgba.len()];
    scatter(&img.rgba, &mut out, w, &map);
    let (width, height) = if swaps_axes(orientation) {
        (img.height, img.width)
    } else {
        (img.width, img.height)
    };
    Image {
        width,
        height,
        rgba: out,
    }
}

fn scatter(src: &[u8], dst: &mut [u8], w: usize, map: &Mapping) {
    let src_px = src.as_chunks::<4>().0;
    let dst_px = dst.as_chunks_mut::<4>().0;
    for (y, row) in src_px.chunks_exact(w).enumerate() {
        let row_base = map.base + map.step_y * y as isize;
        for (x, px) in row.iter().enumerate() {
            let index = row_base + map.step_x * x as isize;
            dst_px[index as usize] = *px;
        }
    }
}

/// Test helper: inserts an EXIF APP1 segment carrying `orientation` right after the SOI marker.
#[cfg(test)]
pub(crate) fn jpeg_with_orientation(jpeg: &[u8], orientation: Orientation) -> Vec<u8> {
    let mut payload = b"Exif\0\0II*\0\x08\0\0\0\x01\0".to_vec();
    payload.extend_from_slice(&[0x12, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00]);
    payload.extend_from_slice(&orientation.to_le_bytes());
    payload.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    let mut out = jpeg[..2].to_vec();
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(&payload);
    out.extend_from_slice(&jpeg[2..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3x2 image whose pixel (x, y) has red = 10 * (y * 3 + x).
    fn sample() -> Image {
        let mut rgba = Vec::new();
        for i in 0..6u8 {
            rgba.extend_from_slice(&[i * 10, 0, 0, 255]);
        }
        Image {
            width: 3,
            height: 2,
            rgba,
        }
    }

    fn reds(img: &Image) -> Vec<u8> {
        img.rgba.chunks(4).map(|p| p[0] / 10).collect()
    }

    #[test]
    fn all_orientations_map_pixels_like_the_exif_spec() {
        let expected: [(Orientation, (u32, u32), [u8; 6]); 8] = [
            (1, (3, 2), [0, 1, 2, 3, 4, 5]),
            (2, (3, 2), [2, 1, 0, 5, 4, 3]),
            (3, (3, 2), [5, 4, 3, 2, 1, 0]),
            (4, (3, 2), [3, 4, 5, 0, 1, 2]),
            (5, (2, 3), [0, 3, 1, 4, 2, 5]),
            (6, (2, 3), [3, 0, 4, 1, 5, 2]),
            (7, (2, 3), [5, 2, 4, 1, 3, 0]),
            (8, (2, 3), [2, 5, 1, 4, 0, 3]),
        ];
        for (o, dims, reds_expected) in expected {
            let out = apply_orientation(sample(), o);
            assert_eq!((out.width, out.height), dims, "orientation {o}");
            assert_eq!(reds(&out), reds_expected, "orientation {o}");
        }
    }

    #[test]
    fn invalid_orientation_is_a_no_op() {
        assert_eq!(apply_orientation(sample(), 0), sample());
        assert_eq!(apply_orientation(sample(), 9), sample());
    }

    #[test]
    fn orientation_is_read_from_a_jpeg_and_defaults_to_one() {
        let mut jpeg = Vec::new();
        image::RgbImage::new(8, 8)
            .write_to(&mut Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
            .unwrap();
        assert_eq!(read_orientation(&jpeg), 1);
        assert_eq!(read_orientation(&jpeg_with_orientation(&jpeg, 6)), 6);
        assert_eq!(read_orientation(b"garbage"), 1);
    }
}
