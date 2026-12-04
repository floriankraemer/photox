//! Small pure helpers of the viewer.

use crate::i18n::{t, tr};
use px_core::{Decoded, Format, Image, Pixels, Rotation, SaveError};
use px_thumbs::Thumb;
use std::path::Path;

/// Scales `size` to fit `viewport` keeping the aspect ratio (it may grow); unchanged when either is empty.
pub(super) fn fit_dims(size: (u32, u32), viewport: (u32, u32)) -> (u32, u32) {
    if size.0 == 0 || size.1 == 0 || viewport.0 == 0 || viewport.1 == 0 {
        return size;
    }
    let scale =
        (f64::from(viewport.0) / f64::from(size.0)).min(f64::from(viewport.1) / f64::from(size.1));
    let side = |v: u32| (f64::from(v) * scale).round().max(1.0) as u32;
    (side(size.0), side(size.1))
}

/// A thumbnail dressed as a decode: its pixels, but the layout size of the real image
/// (estimated from the thumbnail's aspect ratio and the viewport).
pub(super) fn placeholder_from(thumb: &Thumb, viewport: (u32, u32)) -> Decoded {
    Decoded {
        pixels: Pixels::Still(Image {
            width: thumb.width,
            height: thumb.height,
            rgba: thumb.rgba.clone(),
        }),
        full_size: fit_dims((thumb.width, thumb.height), viewport),
        scaled: true,
        format: Format::Png,
    }
}

/// The rotation still to apply on screen after `saved` was written into the file while the
/// user had turned the image to `now`.
pub(super) fn residual(now: Rotation, saved: Rotation) -> Rotation {
    let turns = (now.degrees() + 360 - saved.degrees()) % 360 / 90;
    (0..turns).fold(Rotation::R0, |rotation, _| rotation.cw())
}

pub(super) fn save_error_text(error: &SaveError) -> String {
    match error {
        SaveError::Unsupported(_) => t("notice.unsupported").to_owned(),
        other => tr("notice.save_failed", &[("error", &other.to_string())]),
    }
}

pub(super) fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

pub(super) fn pixel_count(decoded: &Decoded) -> u64 {
    let image = decoded.pixels.first();
    u64::from(image.width) * u64::from(image.height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn residual_is_the_difference_in_quarter_turns() {
        assert_eq!(residual(Rotation::R90, Rotation::R90), Rotation::R0);
        assert_eq!(residual(Rotation::R180, Rotation::R90), Rotation::R90);
        assert_eq!(residual(Rotation::R0, Rotation::R90), Rotation::R270);
        assert_eq!(residual(Rotation::R0, Rotation::R0), Rotation::R0);
    }

    #[test]
    fn placeholders_keep_aspect_and_fit_the_viewport() {
        assert_eq!(fit_dims((100, 50), (800, 600)), (800, 400));
        assert_eq!(fit_dims((50, 100), (800, 600)), (300, 600));
        assert_eq!(fit_dims((100, 50), (0, 0)), (100, 50));
    }

    #[test]
    fn a_thumbnail_becomes_a_scaled_decode() {
        let thumb = Thumb {
            width: 2,
            height: 1,
            rgba: vec![7; 8],
        };
        let decoded = placeholder_from(&thumb, (400, 400));
        assert_eq!(decoded.full_size, (400, 200));
        assert!(decoded.scaled);
        assert_eq!(decoded.pixels.first().rgba, vec![7; 8]);
    }

    #[test]
    fn names_come_from_the_last_component() {
        assert_eq!(file_name_of(Path::new("/a/b/c.png")), "c.png");
        assert_eq!(file_name_of(Path::new("/")), "");
    }
}
