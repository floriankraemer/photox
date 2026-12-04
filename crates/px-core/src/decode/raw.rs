//! RAW files: the largest embedded JPEG preview, found by walking the TIFF IFDs (most RAW
//! formats) or, failing that, by scanning for JPEG start markers (CR3 and oddballs).

use super::{jpeg, system};
use crate::exif::read_orientation;
use crate::{DecodeError, DecodeRequest, Decoded, Format};

const MAX_IFDS: usize = 32;
const MAX_VALUES: u32 = 16;
const MAX_SCAN_STARTS: usize = 64;

const TAG_COMPRESSION: u16 = 0x0103;
const TAG_STRIP_OFFSETS: u16 = 0x0111;
const TAG_SUB_IFDS: u16 = 0x014A;
const TAG_JPEG_OFFSET: u16 = 0x0201;
#[cfg(test)]
const TAG_JPEG_LENGTH: u16 = 0x0202;
const TYPE_SHORT: u16 = 3;
const TYPE_LONG: u16 = 4;

pub(super) fn decode(req: &DecodeRequest<'_>, bytes: &[u8]) -> Result<Decoded, DecodeError> {
    if let Some(offset) = best_preview(bytes) {
        let orientation = read_orientation(bytes);
        let preview = jpeg::decode(&bytes[offset..], req.max_size, orientation, Format::Raw);
        if preview.is_ok() {
            return preview;
        }
    }
    system_fallback(req)
}

fn system_fallback(req: &DecodeRequest<'_>) -> Result<Decoded, DecodeError> {
    if !req.allow_system {
        return Err(DecodeError::Unsupported);
    }
    system::decode_system(req, Format::Raw).map_err(|_| DecodeError::Unsupported)
}

/// Offset of the decodable embedded JPEG with the most pixels.
fn best_preview(bytes: &[u8]) -> Option<usize> {
    largest(bytes, &tiff_candidates(bytes)).or_else(|| largest(bytes, &scan_candidates(bytes)))
}

fn largest(bytes: &[u8], offsets: &[usize]) -> Option<usize> {
    offsets
        .iter()
        .filter_map(|&o| {
            let (w, h) = jpeg::probe(&bytes[o..])?;
            Some((u64::from(w) * u64::from(h), o))
        })
        .max_by_key(|&(pixels, _)| pixels)
        .map(|(_, offset)| offset)
}

fn is_jpeg_at(bytes: &[u8], offset: usize) -> bool {
    bytes.get(offset..offset + 3) == Some(&[0xFF, 0xD8, 0xFF][..])
}

fn scan_candidates(bytes: &[u8]) -> Vec<usize> {
    bytes
        .windows(3)
        .enumerate()
        .filter(|(_, w)| *w == [0xFF, 0xD8, 0xFF])
        .map(|(i, _)| i)
        .take(MAX_SCAN_STARTS)
        .collect()
}

struct Tiff<'a> {
    data: &'a [u8],
    little: bool,
}

struct Entry {
    tag: u16,
    kind: u16,
    count: u32,
    /// Position of the values (inline in the entry or at the stored offset).
    values_at: usize,
}

#[derive(Default)]
struct Ifd {
    jpeg_offset: Option<u32>,
    compression: u16,
    strip_offset: Option<u32>,
    sub_ifds: Vec<u32>,
}

impl<'a> Tiff<'a> {
    fn new(data: &'a [u8]) -> Option<Self> {
        let little = match data.get(..2)? {
            b"II" => true,
            b"MM" => false,
            _ => return None,
        };
        Some(Tiff { data, little })
    }

    fn u16_at(&self, at: usize) -> Option<u16> {
        let b: [u8; 2] = self.data.get(at..at + 2)?.try_into().ok()?;
        Some(if self.little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    }

    fn u32_at(&self, at: usize) -> Option<u32> {
        let b: [u8; 4] = self.data.get(at..at + 4)?.try_into().ok()?;
        Some(if self.little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    }

    fn entries(&self, ifd: usize) -> Option<(Vec<Entry>, u32)> {
        let count = usize::from(self.u16_at(ifd)?);
        let mut entries = Vec::with_capacity(count);
        for i in 0..count {
            let at = ifd + 2 + i * 12;
            entries.push(self.entry(at)?);
        }
        let next = self.u32_at(ifd + 2 + count * 12).unwrap_or(0);
        Some((entries, next))
    }

    fn entry(&self, at: usize) -> Option<Entry> {
        let kind = self.u16_at(at + 2)?;
        let count = self.u32_at(at + 4)?;
        let size = u64::from(count) * type_size(kind);
        let values_at = if size <= 4 {
            at + 8
        } else {
            self.u32_at(at + 8)? as usize
        };
        Some(Entry {
            tag: self.u16_at(at)?,
            kind,
            count,
            values_at,
        })
    }

    fn values(&self, e: &Entry) -> Vec<u32> {
        let mut out = Vec::new();
        for i in 0..e.count.min(MAX_VALUES) as usize {
            let value = match e.kind {
                TYPE_SHORT => self.u16_at(e.values_at + i * 2).map(u32::from),
                TYPE_LONG => self.u32_at(e.values_at + i * 4),
                _ => None,
            };
            match value {
                Some(v) => out.push(v),
                None => break,
            }
        }
        out
    }

    fn parse_ifd(&self, entries: &[Entry]) -> Ifd {
        let mut ifd = Ifd::default();
        for e in entries {
            let values = self.values(e);
            let first = values.first().copied();
            match e.tag {
                TAG_JPEG_OFFSET => ifd.jpeg_offset = first,
                TAG_COMPRESSION => ifd.compression = first.unwrap_or(0) as u16,
                TAG_STRIP_OFFSETS => ifd.strip_offset = first,
                TAG_SUB_IFDS => ifd.sub_ifds = values,
                _ => {}
            }
        }
        ifd
    }
}

fn type_size(kind: u16) -> u64 {
    match kind {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 => 4,
        _ => 8,
    }
}

/// JPEG offsets named by the IFDs: JPEGInterchangeFormat, and strips compressed as JPEG.
fn tiff_candidates(bytes: &[u8]) -> Vec<usize> {
    let Some(tiff) = Tiff::new(bytes) else {
        return Vec::new();
    };
    let mut queue = vec![tiff.u32_at(4).unwrap_or(0)];
    let mut seen = Vec::new();
    let mut found = Vec::new();
    while let Some(offset) = queue.pop() {
        if seen.len() >= MAX_IFDS || offset == 0 || seen.contains(&offset) {
            continue;
        }
        seen.push(offset);
        visit_ifd(&tiff, offset as usize, &mut queue, &mut found);
    }
    found.retain(|&o| is_jpeg_at(bytes, o));
    found.dedup();
    found
}

fn visit_ifd(tiff: &Tiff<'_>, offset: usize, queue: &mut Vec<u32>, found: &mut Vec<usize>) {
    let Some((entries, next)) = tiff.entries(offset) else {
        return;
    };
    let ifd = tiff.parse_ifd(&entries);
    found.extend(ifd.jpeg_offset.map(|o| o as usize));
    if matches!(ifd.compression, 6 | 7) {
        found.extend(ifd.strip_offset.map(|o| o as usize));
    }
    queue.push(next);
    queue.extend(ifd.sub_ifds);
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgb, RgbImage};
    use std::io::Cursor;

    fn jpeg(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        RgbImage::from_pixel(w, h, Rgb([200, 100, 50]))
            .write_to(&mut Cursor::new(&mut out), ImageFormat::Jpeg)
            .unwrap();
        out
    }

    /// Little-endian TIFF whose IFD0 has JPEGInterchangeFormat/Length pointing at `jpeg`.
    fn tiff_with_preview(jpeg: &[u8]) -> Vec<u8> {
        let jpeg_at = 8 + 2 + 2 * 12 + 4;
        let mut t = b"II*\0\x08\0\0\0".to_vec();
        t.extend_from_slice(&2u16.to_le_bytes());
        for (tag, value) in [
            (TAG_JPEG_OFFSET, jpeg_at as u32),
            (TAG_JPEG_LENGTH, jpeg.len() as u32),
        ] {
            t.extend_from_slice(&tag.to_le_bytes());
            t.extend_from_slice(&TYPE_LONG.to_le_bytes());
            t.extend_from_slice(&1u32.to_le_bytes());
            t.extend_from_slice(&value.to_le_bytes());
        }
        t.extend_from_slice(&0u32.to_le_bytes());
        t.extend_from_slice(jpeg);
        t
    }

    #[test]
    fn preview_is_found_through_the_ifd() {
        let preview = jpeg(40, 30);
        let tiff = tiff_with_preview(&preview);
        let offset = best_preview(&tiff).unwrap();
        assert_eq!(&tiff[offset..], &preview[..]);
    }

    #[test]
    fn scan_finds_previews_in_non_tiff_containers() {
        let mut data = b"\0\0\0\x18ftypcrx ".to_vec();
        data.extend_from_slice(&[7; 40]);
        let start = data.len();
        data.extend_from_slice(&jpeg(24, 16));
        assert_eq!(best_preview(&data), Some(start));
    }

    #[test]
    fn no_preview_is_none() {
        assert_eq!(best_preview(b"II*\0\x08\0\0\0\0\0\0\0\0\0"), None);
        assert_eq!(best_preview(&[1, 2, 3]), None);
    }

    #[test]
    fn raw_decode_uses_the_preview() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.dng");
        std::fs::write(&path, tiff_with_preview(&jpeg(64, 48))).unwrap();
        let req = DecodeRequest {
            path: &path,
            max_size: None,
            animate: false,
            allow_system: false,
        };
        let d = crate::decode(&req).unwrap();
        assert_eq!(d.format, Format::Raw);
        assert_eq!(d.full_size, (64, 48));
    }

    #[test]
    fn raw_without_preview_is_unsupported_when_system_is_off() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("empty.nef");
        std::fs::write(&path, b"II*\0\x08\0\0\0\0\0\0\0\0\0").unwrap();
        let req = DecodeRequest {
            path: &path,
            max_size: None,
            animate: false,
            allow_system: false,
        };
        assert!(matches!(crate::decode(&req), Err(DecodeError::Unsupported)));
    }
}
