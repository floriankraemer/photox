//! User settings as plain data, persisted as TOML in `<config dir>/photox/settings.toml`.
//! Pattern copied from fx-explorer `crates/fx-app/src/settings/mod.rs` (load/clamp/save/quarantine).
//!
//! CONTRACT: field names and types are used by px-gui. Agent C implements the bodies.

mod paths;

use crate::i18n::Language;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(not(windows))]
pub(crate) use paths::home_dir;
pub(crate) use paths::{config_dir, quarantine_corrupt, warn_no_config_dir, write_atomic};

pub const DEFAULT_THEME: &str = "nord-dark";
pub const MIN_STRIP_SIZE: u32 = 48;
pub const MAX_STRIP_SIZE: u32 = 256;
pub const MIN_CACHE_MB: u32 = 64;
pub const MAX_CACHE_MB: u32 = 8192;
pub const MAX_PREFETCH: u32 = 8;
pub const MIN_JPEG_QUALITY: u8 = 50;
pub const MAX_JPEG_QUALITY: u8 = 100;

/// How a newly shown image is sized.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoomMode {
    /// Fit into the window; small images keep their size unless `upscale_small`.
    #[default]
    Fit,
    /// 100 %, one image pixel per screen pixel.
    Actual,
}

/// Canvas background behind the image.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Background {
    /// The theme's panel color.
    #[default]
    Theme,
    Black,
    Gray,
    White,
    Checkerboard,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// UI language; `system` follows the OS.
    pub language: Language,
    /// Theme id, e.g. `nord-dark`.
    pub theme: String,
    /// Show the filmstrip at the bottom when the folder has more than one image.
    pub show_filmstrip: bool,
    /// Filmstrip tile edge in points, clamped to `MIN_STRIP_SIZE..=MAX_STRIP_SIZE`.
    pub filmstrip_size: u32,
    /// Use the OS thumbnail cache (Windows shell, freedesktop, QuickLook) for the filmstrip.
    pub use_system_thumbnails: bool,
    /// Before a resize is written, ask whether to save a copy or resize the original.
    pub ask_resize_target: bool,
    /// What a resize does when `ask_resize_target` is off.
    pub resize_default_target: ResizeTargetChoice,
    /// JPEG quality for re-encoded files, clamped to `MIN_JPEG_QUALITY..=MAX_JPEG_QUALITY`.
    pub jpeg_quality: u8,
    /// Images decoded ahead in each direction, clamped to `0..=MAX_PREFETCH`.
    pub prefetch: u32,
    /// Decoded image cache budget in MiB, clamped to `MIN_CACHE_MB..=MAX_CACHE_MB`.
    pub cache_mb: u32,
    pub zoom_mode: ZoomMode,
    /// Enlarge images smaller than the window in Fit mode.
    pub upscale_small: bool,
    /// Linear filtering when the image is shown at other than 100 %; off = nearest (pixel art).
    pub smooth_scaling: bool,
    /// Play animated GIF/WebP/APNG.
    pub play_animations: bool,
    pub background: Background,
    /// Use OS codecs (WIC / ImageIO) for HEIC, AVIF, RAW, JXR.
    pub system_codecs: bool,
    /// Ask before leaving the app with unsaved rotations.
    pub confirm_unsaved_rotation: bool,
    /// Wrap from the last image to the first and back.
    pub wrap_navigation: bool,
    /// Shortcut overrides: command id to shortcut strings such as `"ctrl+shift+n"`. Empty list unbinds.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub keymap: BTreeMap<String, Vec<String>>,
}

/// Serializable mirror of [`px_core::ResizeTarget`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResizeTargetChoice {
    #[default]
    Copy,
    Original,
}

impl From<ResizeTargetChoice> for px_core::ResizeTarget {
    fn from(c: ResizeTargetChoice) -> Self {
        match c {
            ResizeTargetChoice::Copy => px_core::ResizeTarget::Copy,
            ResizeTargetChoice::Original => px_core::ResizeTarget::Original,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Language::default(),
            theme: DEFAULT_THEME.to_owned(),
            show_filmstrip: true,
            filmstrip_size: 96,
            use_system_thumbnails: true,
            ask_resize_target: true,
            resize_default_target: ResizeTargetChoice::Copy,
            jpeg_quality: 92,
            prefetch: 2,
            cache_mb: 512,
            zoom_mode: ZoomMode::Fit,
            upscale_small: false,
            smooth_scaling: true,
            play_animations: true,
            background: Background::Theme,
            system_codecs: true,
            confirm_unsaved_rotation: true,
            wrap_navigation: false,
            keymap: BTreeMap::new(),
        }
    }
}

impl Settings {
    /// Loads from [`Settings::path`]; missing -> defaults, corrupt -> quarantined + defaults. Clamps values.
    pub fn load() -> Self {
        match Self::path() {
            Some(path) => Self::load_from(&path),
            None => {
                warn_no_config_dir();
                Self::default()
            }
        }
    }

    pub fn load_from(path: &Path) -> Self {
        let text = read_text(path);
        let mut settings = text.map_or_else(Self::default, |text| parse_or_default(&text, path));
        settings.clamp();
        settings
    }

    /// Brings every ranged value into its documented range.
    pub fn clamp(&mut self) {
        self.filmstrip_size = self.filmstrip_size.clamp(MIN_STRIP_SIZE, MAX_STRIP_SIZE);
        self.cache_mb = self.cache_mb.clamp(MIN_CACHE_MB, MAX_CACHE_MB);
        self.prefetch = self.prefetch.min(MAX_PREFETCH);
        self.jpeg_quality = self.jpeg_quality.clamp(MIN_JPEG_QUALITY, MAX_JPEG_QUALITY);
    }

    /// Saves to [`Settings::path`]. Fails if there is no config directory.
    pub fn save(&self) -> io::Result<()> {
        let path = Self::path().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "no config directory available")
        })?;
        self.save_to(&path)
    }

    /// Writes a temporary file next to `path`, syncs it, then renames it over `path`.
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(io::Error::other)?;
        write_atomic(path, &text)
    }

    /// `<config dir>/photox/settings.toml`.
    pub fn path() -> Option<PathBuf> {
        config_dir().map(|dir| dir.join("photox").join("settings.toml"))
    }

    /// `<config dir>/photox/themes`, where user theme files live.
    pub fn themes_dir() -> Option<PathBuf> {
        config_dir().map(|dir| dir.join("photox").join("themes"))
    }
}

fn read_text(path: &Path) -> Option<String> {
    match fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => {
            log::warn!("cannot read settings {}: {err}", path.display());
            None
        }
    }
}

fn parse_or_default(text: &str, path: &Path) -> Settings {
    toml::from_str(text).unwrap_or_else(|err| {
        quarantine_corrupt(path, &err);
        Settings::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changed() -> Settings {
        Settings {
            language: Language::Uk,
            theme: "solarized-dark".to_owned(),
            show_filmstrip: false,
            filmstrip_size: 160,
            use_system_thumbnails: false,
            ask_resize_target: false,
            resize_default_target: ResizeTargetChoice::Original,
            jpeg_quality: 80,
            prefetch: 5,
            cache_mb: 1024,
            zoom_mode: ZoomMode::Actual,
            upscale_small: true,
            smooth_scaling: false,
            play_animations: false,
            background: Background::Checkerboard,
            system_codecs: false,
            confirm_unsaved_rotation: false,
            wrap_navigation: true,
            keymap: BTreeMap::from([
                ("next".to_owned(), vec!["space".to_owned(), "d".to_owned()]),
                ("prev".to_owned(), Vec::new()),
            ]),
        }
    }

    #[test]
    fn roundtrips_every_field() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photox").join("settings.toml");
        let settings = changed();
        settings.save_to(&path).unwrap();
        assert_eq!(Settings::load_from(&path), settings);
    }

    #[test]
    fn missing_file_yields_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = Settings::load_from(&dir.path().join("none.toml"));
        assert_eq!(loaded, Settings::default());
    }

    #[test]
    fn partial_file_keeps_defaults_for_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, "prefetch = 4\n").unwrap();
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.prefetch, 4);
        assert_eq!(loaded.cache_mb, Settings::default().cache_mb);
    }

    #[test]
    fn out_of_range_values_are_clamped_on_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let text = "filmstrip_size = 1\ncache_mb = 1000000\nprefetch = 99\njpeg_quality = 3\n";
        fs::write(&path, text).unwrap();
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.filmstrip_size, MIN_STRIP_SIZE);
        assert_eq!(loaded.cache_mb, MAX_CACHE_MB);
        assert_eq!(loaded.prefetch, MAX_PREFETCH);
        assert_eq!(loaded.jpeg_quality, MIN_JPEG_QUALITY);
    }

    #[test]
    fn clamp_raises_small_and_lowers_large_values() {
        let mut s = Settings {
            filmstrip_size: 9999,
            cache_mb: 1,
            jpeg_quality: 100,
            ..Settings::default()
        };
        s.clamp();
        assert_eq!(s.filmstrip_size, MAX_STRIP_SIZE);
        assert_eq!(s.cache_mb, MIN_CACHE_MB);
        assert_eq!(s.jpeg_quality, MAX_JPEG_QUALITY);
    }

    #[test]
    fn corrupt_file_is_kept_as_backup_before_defaults_are_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, "theme = \"mine\"\n[broken").unwrap();
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.theme, Settings::default().theme);
        assert!(!path.exists());
        let backup = dir.path().join("settings.toml.corrupt");
        assert_eq!(
            fs::read_to_string(backup).unwrap(),
            "theme = \"mine\"\n[broken"
        );
    }
}
