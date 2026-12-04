//! File formats: detection by magic bytes and the extension list used to filter folders.

use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Jpeg,
    Png,
    Gif,
    Webp,
    Bmp,
    Tiff,
    Ico,
    Tga,
    Qoi,
    Pnm,
    Svg,
    Heif,
    Avif,
    Jxr,
    Raw,
}

/// Lowercase extensions of every format photox may open (pure Rust or OS codec).
pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "png", "apng", "gif", "webp", "bmp", "dib", "tif", "tiff", "ico",
    "tga", "qoi", "pbm", "pgm", "ppm", "pnm", "svg", "svgz", "heic", "heif", "hif", "avif", "jxr",
    "wdp", "hdp", "dng", "cr2", "cr3", "nef", "nrw", "arw", "srf", "sr2", "orf", "rw2", "raf",
    "pef", "srw", "x3f", "3fr", "erf", "kdc", "mrw", "raw", "rwl", "iiq",
];

/// Whether the path's extension is in [`SUPPORTED_EXTENSIONS`] (case-insensitive).
pub fn is_supported_path(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        SUPPORTED_EXTENSIONS
            .iter()
            .any(|s| s.eq_ignore_ascii_case(e))
    })
}

impl Format {
    /// Detects the format from the first bytes of the file (at least 32 bytes recommended),
    /// falling back to the extension for formats without a reliable signature (TGA, SVG, RAW).
    pub fn detect(head: &[u8], path: &Path) -> Option<Format> {
        let ext = extension(path);
        sniff(head, &ext).or_else(|| from_extension(&ext))
    }

    /// Whether photox can write this format back (rotation/resize save).
    pub fn writable(self) -> bool {
        matches!(
            self,
            Self::Jpeg
                | Self::Png
                | Self::Gif
                | Self::Webp
                | Self::Bmp
                | Self::Tiff
                | Self::Ico
                | Self::Tga
                | Self::Qoi
                | Self::Pnm
        )
    }
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

const RAW_EXTENSIONS: &[&str] = &[
    "dng", "cr2", "cr3", "nef", "nrw", "arw", "srf", "sr2", "orf", "rw2", "raf", "pef", "srw",
    "x3f", "3fr", "erf", "kdc", "mrw", "raw", "rwl", "iiq",
];

fn sniff(head: &[u8], ext: &str) -> Option<Format> {
    sniff_simple(head)
        .or_else(|| sniff_tiff(head, ext))
        .or_else(|| sniff_ftyp(head))
        .or_else(|| sniff_text(head, ext))
}

fn sniff_simple(head: &[u8]) -> Option<Format> {
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(Format::Jpeg);
    }
    if head.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some(Format::Png);
    }
    if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        return Some(Format::Gif);
    }
    if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return Some(Format::Webp);
    }
    if head.starts_with(b"BM") {
        return Some(Format::Bmp);
    }
    if head.starts_with(&[0, 0, 1, 0]) {
        return Some(Format::Ico);
    }
    if head.starts_with(b"qoif") {
        return Some(Format::Qoi);
    }
    sniff_pnm(head)
}

fn sniff_pnm(head: &[u8]) -> Option<Format> {
    let is_pnm = head.len() >= 3
        && head[0] == b'P'
        && (b'1'..=b'7').contains(&head[1])
        && head[2].is_ascii_whitespace();
    is_pnm.then_some(Format::Pnm)
}

fn sniff_tiff(head: &[u8], ext: &str) -> Option<Format> {
    if head.starts_with(&[b'I', b'I', 0xBC]) {
        return Some(Format::Jxr);
    }
    let tiff = head.starts_with(b"II*\0") || head.starts_with(b"MM\0*");
    if !tiff {
        return None;
    }
    if RAW_EXTENSIONS.contains(&ext) {
        Some(Format::Raw)
    } else {
        Some(Format::Tiff)
    }
}

fn sniff_ftyp(head: &[u8]) -> Option<Format> {
    if head.len() < 12 || &head[4..8] != b"ftyp" {
        return None;
    }
    match &head[8..12] {
        b"heic" | b"heix" | b"hevc" | b"heim" | b"heis" | b"mif1" | b"msf1" => Some(Format::Heif),
        b"avif" | b"avis" => Some(Format::Avif),
        b"crx " => Some(Format::Raw),
        _ => None,
    }
}

fn sniff_text(head: &[u8], ext: &str) -> Option<Format> {
    if ext == "svgz" && head.starts_with(&[0x1F, 0x8B]) {
        return Some(Format::Svg);
    }
    let body = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head);
    let start = body.iter().position(|b| !b.is_ascii_whitespace())?;
    let text = &body[start..];
    (text.starts_with(b"<?xml") || text.starts_with(b"<svg")).then_some(Format::Svg)
}

fn from_extension(ext: &str) -> Option<Format> {
    match ext {
        "svg" | "svgz" => Some(Format::Svg),
        "tga" => Some(Format::Tga),
        e if RAW_EXTENSIONS.contains(&e) => Some(Format::Raw),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detect(head: &[u8], name: &str) -> Option<Format> {
        Format::detect(head, Path::new(name))
    }

    fn ftyp(brand: &[u8; 4]) -> Vec<u8> {
        let mut v = vec![0, 0, 0, 24];
        v.extend_from_slice(b"ftyp");
        v.extend_from_slice(brand);
        v.extend_from_slice(&[0; 16]);
        v
    }

    #[test]
    fn detect_table() {
        let mut webp = b"RIFF".to_vec();
        webp.extend_from_slice(&[1, 2, 3, 4]);
        webp.extend_from_slice(b"WEBPVP8 ");
        let cases: Vec<(Vec<u8>, &str, Option<Format>)> = vec![
            (
                vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 0],
                "a.bin",
                Some(Format::Jpeg),
            ),
            (
                b"\x89PNG\r\n\x1a\n....".to_vec(),
                "a.png",
                Some(Format::Png),
            ),
            (b"GIF89a....".to_vec(), "a.gif", Some(Format::Gif)),
            (b"GIF87a....".to_vec(), "a.gif", Some(Format::Gif)),
            (webp, "a.webp", Some(Format::Webp)),
            (b"BM......".to_vec(), "a.bmp", Some(Format::Bmp)),
            (b"II*\0....".to_vec(), "a.tif", Some(Format::Tiff)),
            (b"MM\0*....".to_vec(), "a.tiff", Some(Format::Tiff)),
            (b"II*\0....".to_vec(), "a.CR2", Some(Format::Raw)),
            (b"MM\0*....".to_vec(), "a.dng", Some(Format::Raw)),
            (vec![0, 0, 1, 0, 1, 0], "a.ico", Some(Format::Ico)),
            (b"qoif....".to_vec(), "a.qoi", Some(Format::Qoi)),
            (b"P6\n2 2\n255\n".to_vec(), "a.ppm", Some(Format::Pnm)),
            (b"P7\nWIDTH 1".to_vec(), "a.pam", Some(Format::Pnm)),
            (ftyp(b"heic"), "a.heic", Some(Format::Heif)),
            (ftyp(b"mif1"), "a.heif", Some(Format::Heif)),
            (ftyp(b"avif"), "a.avif", Some(Format::Avif)),
            (ftyp(b"crx "), "a.cr3", Some(Format::Raw)),
            (b"II\xBC\x01....".to_vec(), "a.jxr", Some(Format::Jxr)),
            (
                b"<?xml version=\"1.0\"?><svg/>".to_vec(),
                "a.txt",
                Some(Format::Svg),
            ),
            (
                b"  \n<svg xmlns=\"\"/>".to_vec(),
                "a.txt",
                Some(Format::Svg),
            ),
            (b"whatever".to_vec(), "a.svg", Some(Format::Svg)),
            (vec![0x1F, 0x8B, 8, 0], "a.svgz", Some(Format::Svg)),
            (vec![0, 1, 2, 3, 4, 5], "a.tga", Some(Format::Tga)),
            (b"FUJIFILMCCD-RAW".to_vec(), "a.raf", Some(Format::Raw)),
            (b"hello".to_vec(), "a.txt", None),
            (Vec::new(), "a.png", None),
        ];
        for (head, name, expected) in cases {
            assert_eq!(detect(&head, name), expected, "{name}");
        }
    }
}
