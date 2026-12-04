//! Writing rotation and resize results back to disk.

use crate::transform::{resize, rotate};
use crate::{DecodeRequest, Format, Image, Pixels, Rotation, SaveError, SavedPath};
use image::{ExtendedColorType, ImageFormat};
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

/// Where a resize goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ResizeTarget {
    /// A new file next to the original, see [`copy_name`].
    #[default]
    Copy,
    /// Overwrite the original (atomic: temp file + rename).
    Original,
}

/// Persists `rot` into the file. JPEG: rewrite/insert the EXIF Orientation tag (lossless, pixel
/// data untouched). Other writable formats: decode at full resolution, rotate, re-encode in the
/// same format. Non-writable formats: `SaveError::Unsupported`. Atomic write.
pub fn save_rotation(path: &Path, rot: Rotation, jpeg_quality: u8) -> Result<(), SaveError> {
    let format = sniff(path)?;
    if !format.writable() {
        return Err(SaveError::Unsupported(format));
    }
    if rot == Rotation::R0 {
        return Ok(());
    }
    if format == Format::Jpeg {
        let bytes = fs::read(path)?;
        return atomic_write(path, &rotate_jpeg(bytes, rot)?);
    }
    let img = decode_still(path, format)?;
    atomic_write(path, &encode(&rotate(&img, rot), format, jpeg_quality)?)
}

/// Decodes `path` at full resolution (orientation and `rot` applied), resizes to
/// `width` x `height` (size after rotation), and writes it in the same format
/// (non-writable formats: written as PNG for `Copy`, `Unsupported` for `Original`).
/// Returns the path written.
pub fn save_resized(
    path: &Path,
    rot: Rotation,
    width: u32,
    height: u32,
    target: ResizeTarget,
    jpeg_quality: u8,
) -> Result<SavedPath, SaveError> {
    let format = sniff(path)?;
    let (out_format, out_path) = resize_destination(path, format, width, height, target)?;
    let img = decode_still(path, format)?;
    let resized = resize(&rotate(&img, rot), width, height);
    atomic_write(&out_path, &encode(&resized, out_format, jpeg_quality)?)?;
    Ok(out_path)
}

fn resize_destination(
    path: &Path,
    format: Format,
    width: u32,
    height: u32,
    target: ResizeTarget,
) -> Result<(Format, PathBuf), SaveError> {
    match (target, format.writable()) {
        (ResizeTarget::Original, true) => Ok((format, path.to_path_buf())),
        (ResizeTarget::Original, false) => Err(SaveError::Unsupported(format)),
        (ResizeTarget::Copy, true) => Ok((format, copy_name(path, width, height))),
        (ResizeTarget::Copy, false) => Ok((
            Format::Png,
            copy_name(&path.with_extension("png"), width, height),
        )),
    }
}

/// `photo.jpg` -> `photo (1920x1080).jpg`; if taken, `photo (1920x1080) 2.jpg`, `... 3.jpg`, ...
/// Never returns an existing path.
pub fn copy_name(path: &Path, width: u32, height: u32) -> PathBuf {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let first = path.with_file_name(format!("{stem} ({width}x{height}){ext}"));
    if !first.exists() {
        return first;
    }
    (2u32..)
        .map(|n| path.with_file_name(format!("{stem} ({width}x{height}) {n}{ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

fn sniff(path: &Path) -> Result<Format, SaveError> {
    let mut head = Vec::with_capacity(64);
    fs::File::open(path)?.take(64).read_to_end(&mut head)?;
    Format::detect(&head, path).ok_or(SaveError::Decode(crate::DecodeError::Unsupported))
}

/// Full-resolution upright pixels. Animations are refused: re-encoding would drop all but one frame.
fn decode_still(path: &Path, format: Format) -> Result<Image, SaveError> {
    let animate = matches!(format, Format::Png | Format::Gif | Format::Webp);
    let req = DecodeRequest {
        path,
        max_size: None,
        animate,
        allow_system: true,
    };
    match crate::decode::decode(&req)?.pixels {
        Pixels::Still(img) => Ok(img),
        Pixels::Animated(_) => Err(SaveError::Unsupported(format)),
    }
}

fn encode(img: &Image, format: Format, quality: u8) -> Result<Vec<u8>, SaveError> {
    let (w, h) = (img.width, img.height);
    let mut out = Vec::new();
    let result = match format {
        Format::Jpeg => {
            let mut enc =
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100));
            enc.encode(&drop_alpha(img), w, h, ExtendedColorType::Rgb8)
        }
        Format::Pnm => image::write_buffer_with_format(
            &mut Cursor::new(&mut out),
            &drop_alpha(img),
            w,
            h,
            ExtendedColorType::Rgb8,
            ImageFormat::Pnm,
        ),
        other => {
            let fmt = image_format(other).ok_or(SaveError::Unsupported(other))?;
            image::write_buffer_with_format(
                &mut Cursor::new(&mut out),
                &img.rgba,
                w,
                h,
                ExtendedColorType::Rgba8,
                fmt,
            )
        }
    };
    result.map_err(|e| SaveError::Encode(e.to_string()))?;
    Ok(out)
}

fn image_format(format: Format) -> Option<ImageFormat> {
    Some(match format {
        Format::Png => ImageFormat::Png,
        Format::Gif => ImageFormat::Gif,
        Format::Webp => ImageFormat::WebP,
        Format::Bmp => ImageFormat::Bmp,
        Format::Tiff => ImageFormat::Tiff,
        Format::Ico => ImageFormat::Ico,
        Format::Tga => ImageFormat::Tga,
        Format::Qoi => ImageFormat::Qoi,
        _ => return None,
    })
}

fn drop_alpha(img: &Image) -> Vec<u8> {
    img.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect()
}

/// Temp file next to `path`, synced, then renamed over it. The temp file is removed on failure.
fn atomic_write(path: &Path, data: &[u8]) -> Result<(), SaveError> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.px-tmp"));
    let result = write_synced(&tmp, data).and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    Ok(result?)
}

fn write_synced(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = fs::File::create(path)?;
    file.write_all(data)?;
    file.sync_all()
}

// ---- lossless JPEG rotation ----

/// Orientation tags 1..=8 as 2x2 matrices (row-major, y down) taking stored coordinates to display ones.
const ORIENTATIONS: [[i8; 4]; 8] = [
    [1, 0, 0, 1],
    [-1, 0, 0, 1],
    [-1, 0, 0, -1],
    [1, 0, 0, -1],
    [0, 1, 1, 0],
    [0, -1, 1, 0],
    [0, -1, -1, 0],
    [0, 1, -1, 0],
];

fn rotation_matrix(rot: Rotation) -> [i8; 4] {
    match rot {
        Rotation::R0 => [1, 0, 0, 1],
        Rotation::R90 => [0, -1, 1, 0],
        Rotation::R180 => [-1, 0, 0, -1],
        Rotation::R270 => [0, 1, -1, 0],
    }
}

fn mul(a: [i8; 4], b: [i8; 4]) -> [i8; 4] {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
    ]
}

/// The orientation that displays the same as `old` turned clockwise by `rot`.
fn compose_orientation(old: u16, rot: Rotation) -> u16 {
    let old = if (1..=8).contains(&old) { old } else { 1 };
    let m = mul(rotation_matrix(rot), ORIENTATIONS[usize::from(old) - 1]);
    ORIENTATIONS
        .iter()
        .position(|o| *o == m)
        .map_or(1, |i| i as u16 + 1)
}

/// Marker offsets of a JPEG header.
struct JpegLayout {
    /// The whole APP1 Exif segment, marker included.
    exif: Option<std::ops::Range<usize>>,
    /// Where a new APP1 goes: after SOI and a leading JFIF APP0.
    insert_at: usize,
}

fn jpeg_layout(b: &[u8]) -> Option<JpegLayout> {
    if !b.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut layout = JpegLayout {
        exif: None,
        insert_at: 2,
    };
    let mut pos = 2;
    while pos + 4 <= b.len() && b[pos] == 0xFF {
        let marker = b[pos + 1];
        if marker == 0xFF {
            pos += 1;
            continue;
        }
        if marker == 0xDA || marker == 0xD9 {
            break;
        }
        let end = pos + 2 + usize::from(u16::from_be_bytes([b[pos + 2], b[pos + 3]]));
        if end < pos + 4 || end > b.len() {
            return None;
        }
        note_segment(&mut layout, b, marker, pos..end);
        pos = end;
    }
    Some(layout)
}

fn note_segment(layout: &mut JpegLayout, b: &[u8], marker: u8, seg: std::ops::Range<usize>) {
    if marker == 0xE0 && seg.start == layout.insert_at {
        layout.insert_at = seg.end;
    }
    if marker == 0xE1 && layout.exif.is_none() && b[seg.start + 4..seg.end].starts_with(b"Exif\0\0")
    {
        layout.exif = Some(seg);
    }
}

fn rotate_jpeg(mut bytes: Vec<u8>, rot: Rotation) -> Result<Vec<u8>, SaveError> {
    let layout = jpeg_layout(&bytes).ok_or_else(|| SaveError::Encode("not a valid JPEG".into()))?;
    if let Some(seg) = &layout.exif
        && patch_orientation(&mut bytes[seg.start + 10..seg.end], rot).is_some()
    {
        return Ok(bytes);
    }
    // No orientation tag to patch: a fresh APP1 ahead of any existing one. Readers use the first.
    let app1 = minimal_exif(compose_orientation(1, rot));
    let at = layout.exif.map_or(layout.insert_at, |seg| seg.start);
    bytes.splice(at..at, app1);
    Ok(bytes)
}

fn read_u16(t: &[u8], off: usize, le: bool) -> Option<u16> {
    let b: [u8; 2] = t.get(off..off + 2)?.try_into().ok()?;
    Some(if le {
        u16::from_le_bytes(b)
    } else {
        u16::from_be_bytes(b)
    })
}

fn read_u32(t: &[u8], off: usize, le: bool) -> Option<u32> {
    let b: [u8; 4] = t.get(off..off + 4)?.try_into().ok()?;
    Some(if le {
        u32::from_le_bytes(b)
    } else {
        u32::from_be_bytes(b)
    })
}

/// Rewrites the Orientation SHORT of IFD0 inside the TIFF block `t`. `None` when there is none.
fn patch_orientation(t: &mut [u8], rot: Rotation) -> Option<()> {
    let le = match t.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let ifd = read_u32(t, 4, le)? as usize;
    let count = usize::from(read_u16(t, ifd, le)?);
    for i in 0..count {
        let entry = ifd + 2 + i * 12;
        if read_u16(t, entry, le)? == 0x0112 {
            return write_orientation(t, entry, le, rot);
        }
    }
    None
}

fn write_orientation(t: &mut [u8], entry: usize, le: bool, rot: Rotation) -> Option<()> {
    if read_u16(t, entry + 2, le)? != 3 || read_u32(t, entry + 4, le)? != 1 {
        return None;
    }
    let new = compose_orientation(read_u16(t, entry + 8, le)?, rot);
    let bytes = if le {
        new.to_le_bytes()
    } else {
        new.to_be_bytes()
    };
    t.get_mut(entry + 8..entry + 10)?.copy_from_slice(&bytes);
    Some(())
}

/// APP1 segment holding a big-endian TIFF with a single Orientation entry.
fn minimal_exif(orientation: u16) -> Vec<u8> {
    let mut s = vec![0xFF, 0xE1, 0x00, 0x22];
    s.extend_from_slice(b"Exif\0\0");
    s.extend_from_slice(b"MM\0\x2A\0\0\0\x08");
    s.extend_from_slice(&[0, 1]);
    s.extend_from_slice(&[0x01, 0x12, 0, 3, 0, 0, 0, 1]);
    s.extend_from_slice(&orientation.to_be_bytes());
    s.extend_from_slice(&[0, 0]);
    s.extend_from_slice(&[0, 0, 0, 0]);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: u32, h: u32) -> Image {
        let rgba = (0..w * h)
            .flat_map(|i| [(i % w * 255 / w) as u8, (i / w * 255 / h) as u8, 90, 255])
            .collect();
        Image {
            width: w,
            height: h,
            rgba,
        }
    }

    fn jpeg_bytes(w: u32, h: u32) -> Vec<u8> {
        encode(&gradient(w, h), Format::Jpeg, 90).unwrap()
    }

    /// Everything from the SOS marker on, i.e. the entropy-coded data.
    fn scan(b: &[u8]) -> &[u8] {
        let mut pos = 2;
        while b[pos + 1] != 0xDA {
            pos += 2 + usize::from(u16::from_be_bytes([b[pos + 2], b[pos + 3]]));
        }
        &b[pos..]
    }

    #[test]
    fn copy_name_numbers_collisions() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("photo.jpg");
        assert_eq!(copy_name(&p, 10, 5), dir.path().join("photo (10x5).jpg"));
        fs::write(dir.path().join("photo (10x5).jpg"), b"x").unwrap();
        assert_eq!(copy_name(&p, 10, 5), dir.path().join("photo (10x5) 2.jpg"));
        fs::write(dir.path().join("photo (10x5) 2.jpg"), b"x").unwrap();
        assert_eq!(copy_name(&p, 10, 5), dir.path().join("photo (10x5) 3.jpg"));
    }

    #[test]
    fn orientation_composition_covers_flips() {
        assert_eq!(compose_orientation(1, Rotation::R90), 6);
        assert_eq!(compose_orientation(6, Rotation::R90), 3);
        assert_eq!(compose_orientation(3, Rotation::R90), 8);
        assert_eq!(compose_orientation(8, Rotation::R90), 1);
        assert_eq!(compose_orientation(1, Rotation::R270), 8);
        assert_eq!(compose_orientation(2, Rotation::R180), 4);
        assert_eq!(compose_orientation(2, Rotation::R90), 7);
        assert_eq!(compose_orientation(5, Rotation::R90), 2);
        assert_eq!(compose_orientation(0, Rotation::R90), 6);
        for o in 1..=8 {
            assert_eq!(compose_orientation(o, Rotation::R0), o);
        }
    }

    #[test]
    fn jpeg_without_exif_gets_an_app1() {
        let original = jpeg_bytes(32, 16);
        let out = rotate_jpeg(original.clone(), Rotation::R90).unwrap();
        assert_eq!(crate::exif::read_orientation(&out), 6);
        assert_eq!(scan(&out), scan(&original));
        assert_eq!(out.len(), original.len() + 34 + 2);
    }

    #[test]
    fn jpeg_with_exif_is_patched_in_place() {
        let original = jpeg_bytes(32, 16);
        let once = rotate_jpeg(original, Rotation::R90).unwrap();
        let twice = rotate_jpeg(once.clone(), Rotation::R90).unwrap();
        assert_eq!(crate::exif::read_orientation(&twice), 3);
        assert_eq!(twice.len(), once.len());
        let back = rotate_jpeg(twice.clone(), Rotation::R180).unwrap();
        assert_eq!(crate::exif::read_orientation(&back), 1);
        assert_eq!(scan(&back), scan(&once));
    }

    #[test]
    fn save_rotation_rewrites_a_jpeg_file_losslessly() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.jpg");
        let original = jpeg_bytes(24, 24);
        fs::write(&path, &original).unwrap();
        save_rotation(&path, Rotation::R270, 90).unwrap();
        let out = fs::read(&path).unwrap();
        assert_eq!(crate::exif::read_orientation(&out), 8);
        assert_eq!(scan(&out), scan(&original));
        assert!(!dir.path().join(".a.jpg.px-tmp").exists());
    }

    #[test]
    fn save_rotation_reencodes_png() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        let img = gradient(6, 4);
        fs::write(&path, encode(&img, Format::Png, 90).unwrap()).unwrap();
        save_rotation(&path, Rotation::R90, 90).unwrap();
        let out = image::open(&path).unwrap().to_rgba8();
        assert_eq!(out.dimensions(), (4, 6));
        assert_eq!(out.into_raw(), rotate(&img, Rotation::R90).rgba);
    }

    #[test]
    fn save_resized_copy_writes_next_to_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        fs::write(&path, encode(&gradient(40, 20), Format::Png, 90).unwrap()).unwrap();
        let out = save_resized(&path, Rotation::R0, 20, 10, ResizeTarget::Copy, 90).unwrap();
        assert_eq!(out, dir.path().join("a (20x10).png"));
        assert_eq!(image::open(&out).unwrap().to_rgba8().dimensions(), (20, 10));
        assert!(path.exists());
    }
}
