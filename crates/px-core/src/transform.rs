//! Pixel transforms.

use crate::{Image, Rotation};
use fast_image_resize::images::{Image as FirImage, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};

/// Edge of the square tiles the rotation walks in; keeps both source and destination in cache.
const TILE: usize = 32;

/// Rotates clockwise by `rot`. `R0` returns a clone.
pub fn rotate(img: &Image, rot: Rotation) -> Image {
    let (w, h) = (img.width as usize, img.height as usize);
    let (src, _) = img.rgba.as_chunks::<4>();
    let (pixels, nw, nh) = match rot {
        Rotation::R0 => return img.clone(),
        Rotation::R180 => (
            src.iter().rev().copied().collect::<Vec<_>>(),
            img.width,
            img.height,
        ),
        Rotation::R90 => (turn(src, w, h, true), img.height, img.width),
        Rotation::R270 => (turn(src, w, h, false), img.height, img.width),
    };
    Image {
        width: nw,
        height: nh,
        rgba: pixels.into_flattened(),
    }
}

/// Quarter turn of a `w` x `h` pixel grid into an `h` x `w` one, in cache-sized tiles.
fn turn(src: &[[u8; 4]], w: usize, h: usize, clockwise: bool) -> Vec<[u8; 4]> {
    let mut dst = vec![[0u8; 4]; src.len()];
    for ty in (0..h).step_by(TILE) {
        for tx in (0..w).step_by(TILE) {
            turn_tile(src, &mut dst, (w, h), (tx, ty), clockwise);
        }
    }
    dst
}

fn turn_tile(
    src: &[[u8; 4]],
    dst: &mut [[u8; 4]],
    (w, h): (usize, usize),
    (tx, ty): (usize, usize),
    cw: bool,
) {
    for y in ty..(ty + TILE).min(h) {
        for x in tx..(tx + TILE).min(w) {
            let di = if cw {
                x * h + (h - 1 - y)
            } else {
                (w - 1 - x) * h + y
            };
            dst[di] = src[y * w + x];
        }
    }
}

/// High-quality resize (Lanczos3, SIMD via fast_image_resize) to exactly `width` x `height`.
pub fn resize(img: &Image, width: u32, height: u32) -> Image {
    let (width, height) = (width.max(1), height.max(1));
    if (img.width, img.height) == (width, height) {
        return img.clone();
    }
    run_resize(img, width, height).unwrap_or_else(|| img.clone())
}

/// Alpha is premultiplied and divided back by the resizer itself (`use_alpha`, on by default).
fn run_resize(img: &Image, width: u32, height: u32) -> Option<Image> {
    let src = ImageRef::new(img.width, img.height, &img.rgba, PixelType::U8x4).ok()?;
    let mut dst = FirImage::new(width, height, PixelType::U8x4);
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));
    Resizer::new().resize(&src, &mut dst, &options).ok()?;
    Some(Image {
        width,
        height,
        rgba: dst.into_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3x2 image whose pixel at (x, y) is `[x, y, 0, 255]`.
    fn grid() -> Image {
        let mut rgba = Vec::new();
        for y in 0..2u8 {
            for x in 0..3u8 {
                rgba.extend_from_slice(&[x, y, 0, 255]);
            }
        }
        Image {
            width: 3,
            height: 2,
            rgba,
        }
    }

    fn at(img: &Image, x: u32, y: u32) -> [u8; 2] {
        let i = ((y * img.width + x) * 4) as usize;
        [img.rgba[i], img.rgba[i + 1]]
    }

    #[test]
    fn r90_moves_top_left_to_top_right() {
        let r = rotate(&grid(), Rotation::R90);
        assert_eq!((r.width, r.height), (2, 3));
        assert_eq!(at(&r, 1, 0), [0, 0]);
        assert_eq!(at(&r, 0, 0), [0, 1]);
        assert_eq!(at(&r, 1, 2), [2, 0]);
    }

    #[test]
    fn r180_reverses() {
        let r = rotate(&grid(), Rotation::R180);
        assert_eq!((r.width, r.height), (3, 2));
        assert_eq!(at(&r, 0, 0), [2, 1]);
        assert_eq!(at(&r, 2, 1), [0, 0]);
    }

    #[test]
    fn r270_moves_top_left_to_bottom_left() {
        let r = rotate(&grid(), Rotation::R270);
        assert_eq!((r.width, r.height), (2, 3));
        assert_eq!(at(&r, 0, 2), [0, 0]);
        assert_eq!(at(&r, 1, 0), [2, 1]);
    }

    #[test]
    fn r0_is_identity_and_four_turns_return() {
        let g = grid();
        assert_eq!(rotate(&g, Rotation::R0), g);
        let mut r = g.clone();
        for _ in 0..4 {
            r = rotate(&r, Rotation::R90);
        }
        assert_eq!(r, g);
    }

    #[test]
    fn rotation_crosses_tile_edges() {
        let (w, h) = (70u32, 45u32);
        let rgba = (0..w * h)
            .flat_map(|i| [(i % 251) as u8, (i / 251) as u8, 7, 255])
            .collect();
        let img = Image {
            width: w,
            height: h,
            rgba,
        };
        let back = rotate(&rotate(&img, Rotation::R90), Rotation::R270);
        assert_eq!(back, img);
    }

    #[test]
    fn resize_has_exact_dims_and_keeps_flat_colour() {
        let img = Image {
            width: 40,
            height: 20,
            rgba: [10, 200, 30, 255].repeat(800),
        };
        let r = resize(&img, 10, 5);
        assert_eq!((r.width, r.height), (10, 5));
        assert_eq!(r.rgba.len(), 200);
        assert_eq!(&r.rgba[..4], &[10, 200, 30, 255]);
    }
}
