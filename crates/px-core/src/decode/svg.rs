//! SVG and SVGZ through resvg, rendered at the size the viewer asks for so zooming stays crisp.

use super::{check_pixels, decode_error, still};
use crate::{DecodeError, Decoded, Format, Image};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::fontdb::Database;
use resvg::usvg::{Options, Tree};
use std::sync::{Arc, OnceLock};

/// Used when the SVG declares no usable size and no box was requested.
const DEFAULT_SIDE: f64 = 1024.0;

pub(super) fn decode(bytes: &[u8], max: Option<(u32, u32)>) -> Result<Decoded, DecodeError> {
    let tree = Tree::from_data(bytes, &options(bytes)).map_err(decode_error)?;
    let (natural_w, natural_h) = natural_size(&tree);
    let full_size = (side(natural_w), side(natural_h));
    let (out_w, out_h) = match max {
        Some((bw, bh)) => fit_box(natural_w, natural_h, bw, bh),
        None => full_size,
    };
    check_pixels(out_w, out_h)?;
    let image = render(&tree, (natural_w, natural_h), (out_w, out_h))?;
    Ok(still(image, full_size, Format::Svg))
}

fn natural_size(tree: &Tree) -> (f64, f64) {
    let size = tree.size();
    let (w, h) = (f64::from(size.width()), f64::from(size.height()));
    if w >= 1.0 && h >= 1.0 {
        (w, h)
    } else {
        (DEFAULT_SIDE, DEFAULT_SIDE)
    }
}

fn side(v: f64) -> u32 {
    (v.round() as u32).max(1)
}

/// Scales the natural size, up or down, to fit the box exactly on its limiting axis.
fn fit_box(w: f64, h: f64, box_w: u32, box_h: u32) -> (u32, u32) {
    let scale = (f64::from(box_w.max(1)) / w).min(f64::from(box_h.max(1)) / h);
    (side(w * scale), side(h * scale))
}

fn render(tree: &Tree, natural: (f64, f64), out: (u32, u32)) -> Result<Image, DecodeError> {
    let mut pixmap = Pixmap::new(out.0, out.1)
        .ok_or_else(|| DecodeError::Decode("cannot allocate the SVG canvas".into()))?;
    let sx = f64::from(out.0) / natural.0;
    let sy = f64::from(out.1) / natural.1;
    let transform = Transform::from_scale(sx as f32, sy as f32);
    resvg::render(tree, transform, &mut pixmap.as_mut());
    let mut rgba = pixmap.take();
    demultiply(&mut rgba);
    Ok(Image {
        width: out.0,
        height: out.1,
        rgba,
    })
}

/// tiny-skia renders premultiplied alpha; the rest of photox uses straight alpha.
fn demultiply(rgba: &mut [u8]) {
    for p in rgba.as_chunks_mut::<4>().0 {
        let a = u32::from(p[3]);
        if a == 0 || a == 255 {
            continue;
        }
        for c in &mut p[..3] {
            *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
        }
    }
}

fn options(bytes: &[u8]) -> Options<'static> {
    let mut options = Options::default();
    if needs_fonts(bytes) {
        options.fontdb = system_fonts();
    }
    options
}

/// Loading the system fonts takes a while; only SVGs with text (or compressed ones) pay for it.
fn needs_fonts(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1F, 0x8B]) || bytes.windows(5).any(|w| w == b"<text")
}

fn system_fonts() -> Arc<Database> {
    static FONTS: OnceLock<Arc<Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut db = Database::new();
            db.load_system_fonts();
            Arc::new(db)
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50"><rect width="100" height="25" fill="#ff0000"/></svg>"##;

    #[test]
    fn renders_at_natural_size() {
        let d = decode(SVG.as_bytes(), None).unwrap();
        let img = d.pixels.first();
        assert_eq!((img.width, img.height), (100, 50));
        assert_eq!(d.full_size, (100, 50));
        assert!(!d.scaled);
        assert_eq!(&img.rgba[..4], &[255, 0, 0, 255]);
        let bottom = (49 * 100 * 4) as usize;
        assert_eq!(img.rgba[bottom + 3], 0);
    }

    #[test]
    fn renders_to_fit_the_box() {
        let d = decode(SVG.as_bytes(), Some((200, 200))).unwrap();
        assert_eq!(
            (d.pixels.first().width, d.pixels.first().height),
            (200, 100)
        );
        assert_eq!(d.full_size, (100, 50));
        let small = decode(SVG.as_bytes(), Some((50, 50))).unwrap();
        assert_eq!(
            (small.pixels.first().width, small.pixels.first().height),
            (50, 25)
        );
        assert!(small.scaled);
    }

    #[test]
    fn half_transparent_pixels_are_straight_alpha() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4" fill="#ff0000" fill-opacity="0.5"/></svg>"##;
        let d = decode(svg.as_bytes(), None).unwrap();
        let p = &d.pixels.first().rgba[..4];
        assert!(p[0] >= 250 && (126..=129).contains(&p[3]), "{p:?}");
    }

    #[test]
    fn svgz_is_gunzipped_by_usvg() {
        let mut gz = Vec::new();
        {
            // Stored (uncompressed) deflate block inside a gzip wrapper.
            gz.extend_from_slice(&[0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 255]);
            let data = SVG.as_bytes();
            gz.push(1);
            gz.extend_from_slice(&(data.len() as u16).to_le_bytes());
            gz.extend_from_slice(&(!(data.len() as u16)).to_le_bytes());
            gz.write_all(data).unwrap();
            gz.extend_from_slice(&crc32(data).to_le_bytes());
            gz.extend_from_slice(&(data.len() as u32).to_le_bytes());
        }
        let d = decode(&gz, None).unwrap();
        assert_eq!(d.full_size, (100, 50));
    }

    fn crc32(data: &[u8]) -> u32 {
        !data
            .iter()
            .fold(!0u32, |crc, &b| crc_byte(crc ^ u32::from(b)))
    }

    fn crc_byte(crc: u32) -> u32 {
        (0..8).fold(crc, |c, _| {
            if c & 1 != 0 {
                (c >> 1) ^ 0xEDB8_8320
            } else {
                c >> 1
            }
        })
    }

    #[test]
    fn garbage_fails_to_decode() {
        assert!(matches!(
            decode(b"not svg", None),
            Err(DecodeError::Decode(_))
        ));
    }
}
