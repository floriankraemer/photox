//! px-app: UI-agnostic view-model of the image viewer. No UI dependencies.
//!
//! CONTRACT FILE: the re-exports below and the public API of `Viewer`, `Settings` and
//! `i18n` are what px-gui codes against. Keep signatures stable.

mod cache;
mod folder;
mod format;
pub mod i18n;
pub mod logging;
mod prefetch;
mod settings;
mod strip;
mod viewer;
mod waker;

pub use folder::{Entry, natural_cmp};
pub use i18n::{Language, t, tn, tr};
pub use px_core::{Decoded, Format, Image, Pixels, ResizeTarget, Rotation};
pub use px_thumbs::Thumb;
pub use settings::{
    Background, DEFAULT_THEME, MAX_CACHE_MB, MAX_JPEG_QUALITY, MAX_PREFETCH, MAX_STRIP_SIZE,
    MIN_CACHE_MB, MIN_JPEG_QUALITY, MIN_STRIP_SIZE, ResizeTargetChoice, Settings, ZoomMode,
};
pub use viewer::{LoadStatus, Notice, ShownImage, Viewer};
pub use waker::Waker;
