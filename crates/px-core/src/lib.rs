//! px-core: image decoding, transforms and saving. No UI.
//!
//! CONTRACT FILE: the public types and function signatures below are shared by every crate.
//! Implementers fill in the bodies in the submodules; do not change these signatures without
//! updating every caller.

use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fmt, io};

pub mod decode;
pub mod exif;
pub mod formats;
pub mod save;
pub mod transform;

pub use decode::decode;
pub use formats::{Format, SUPPORTED_EXTENSIONS, is_supported_path};
pub use save::{ResizeTarget, copy_name, save_resized, save_rotation};
pub use transform::{resize, rotate};

/// RGBA8 pixels, straight alpha, row-major, `rgba.len() == width * height * 4`.
#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Image({}x{})", self.width, self.height)
    }
}

impl Image {
    /// Bytes held by the pixel buffer; used for cache budgets.
    pub fn byte_size(&self) -> usize {
        self.rgba.len()
    }
}

/// One animation frame and how long it stays on screen.
#[derive(Clone, Debug)]
pub struct Frame {
    pub image: Image,
    pub delay: Duration,
}

#[derive(Clone, Debug)]
pub enum Pixels {
    Still(Image),
    /// At least two frames. Single-frame animations are returned as `Still`.
    Animated(Vec<Frame>),
}

impl Pixels {
    /// The still image or the first frame.
    pub fn first(&self) -> &Image {
        match self {
            Pixels::Still(img) => img,
            Pixels::Animated(frames) => &frames[0].image,
        }
    }

    pub fn byte_size(&self) -> usize {
        match self {
            Pixels::Still(img) => img.byte_size(),
            Pixels::Animated(frames) => frames.iter().map(|f| f.image.byte_size()).sum(),
        }
    }
}

/// A decoded file. EXIF orientation is already applied to `pixels` and `full_size`.
#[derive(Clone, Debug)]
pub struct Decoded {
    pub pixels: Pixels,
    /// Pixel size of the image at full resolution (after orientation).
    pub full_size: (u32, u32),
    /// `true` when `pixels` is smaller than `full_size` because a `max_size` was requested.
    pub scaled: bool,
    pub format: Format,
}

/// What to decode.
#[derive(Clone, Debug)]
pub struct DecodeRequest<'a> {
    pub path: &'a Path,
    /// Bounding box in physical pixels. The decoder may return anything between this box and
    /// full resolution (e.g. the next JPEG IDCT scale up); `None` means full resolution.
    pub max_size: Option<(u32, u32)>,
    /// Decode all frames of GIF/WebP/APNG; otherwise only the first.
    pub animate: bool,
    /// Allow the OS codecs (WIC on Windows, ImageIO on macOS) for formats the pure Rust decoders lack.
    pub allow_system: bool,
}

#[derive(Debug)]
pub enum DecodeError {
    /// No decoder for this file.
    Unsupported,
    /// Exceeds decode limits (pixel count).
    TooLarge,
    Io(io::Error),
    Decode(String),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::Unsupported => f.write_str("unsupported image format"),
            DecodeError::TooLarge => f.write_str("image exceeds the decode limits"),
            DecodeError::Io(e) => write!(f, "{e}"),
            DecodeError::Decode(e) => write!(f, "cannot decode: {e}"),
        }
    }
}

impl std::error::Error for DecodeError {}

impl From<io::Error> for DecodeError {
    fn from(e: io::Error) -> Self {
        DecodeError::Io(e)
    }
}

/// Clockwise quarter turns applied on screen and, on save, to the file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Rotation {
    #[default]
    R0,
    R90,
    R180,
    R270,
}

impl Rotation {
    pub fn cw(self) -> Self {
        match self {
            Self::R0 => Self::R90,
            Self::R90 => Self::R180,
            Self::R180 => Self::R270,
            Self::R270 => Self::R0,
        }
    }

    pub fn ccw(self) -> Self {
        self.cw().cw().cw()
    }

    pub fn degrees(self) -> u32 {
        match self {
            Self::R0 => 0,
            Self::R90 => 90,
            Self::R180 => 180,
            Self::R270 => 270,
        }
    }

    /// Whether width and height swap.
    pub fn swaps_axes(self) -> bool {
        matches!(self, Self::R90 | Self::R270)
    }
}

#[derive(Debug)]
pub enum SaveError {
    /// No encoder for this format (e.g. HEIC, RAW, SVG).
    Unsupported(Format),
    Io(io::Error),
    Decode(DecodeError),
    Encode(String),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SaveError::Unsupported(fmt_) => write!(f, "cannot write {fmt_:?} files"),
            SaveError::Io(e) => write!(f, "{e}"),
            SaveError::Decode(e) => write!(f, "{e}"),
            SaveError::Encode(e) => write!(f, "cannot encode: {e}"),
        }
    }
}

impl std::error::Error for SaveError {}

impl From<io::Error> for SaveError {
    fn from(e: io::Error) -> Self {
        SaveError::Io(e)
    }
}

impl From<DecodeError> for SaveError {
    fn from(e: DecodeError) -> Self {
        SaveError::Decode(e)
    }
}

/// Result of a resize save: where the file was written.
pub type SavedPath = PathBuf;
