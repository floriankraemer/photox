//! Zoom and pan math, in physical pixels. Pure functions so they are testable without a window.
//!
//! The scale is physical screen pixels per full-resolution image pixel (1.0 is "100 %"). The pan is the offset of the
//! image center from the center of the canvas.

use egui::{Vec2, vec2};
use px_app::Rotation;

pub const MIN_SCALE: f32 = 0.01;
pub const MAX_SCALE: f32 = 64.0;
/// Factor of one zoom in / zoom out command.
pub const STEP: f32 = 1.25;
/// Wheel points to a zoom factor: `exp(delta * WHEEL_SPEED)`.
const WHEEL_SPEED: f32 = 0.0015;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zoom {
    /// Fit the window (small images keep their size unless upscaling is on).
    Fit,
    Free(f32),
}

/// The size an image has on screen before scaling: its full size, axes swapped by a quarter turn.
pub fn display_size(full: (u32, u32), rotation: Rotation) -> Vec2 {
    let (w, h) = (full.0 as f32, full.1 as f32);
    if rotation.swaps_axes() {
        vec2(h, w)
    } else {
        vec2(w, h)
    }
}

/// The scale that fits `image` into `area`; without `upscale` never above 1.0.
pub fn fit_scale(image: Vec2, area: Vec2, upscale: bool) -> f32 {
    if image.x <= 0.0 || image.y <= 0.0 || area.x <= 0.0 || area.y <= 0.0 {
        return 1.0;
    }
    let fit = (area.x / image.x).min(area.y / image.y);
    let fit = if upscale { fit } else { fit.min(1.0) };
    clamp_scale(fit)
}

pub fn clamp_scale(scale: f32) -> f32 {
    scale.clamp(MIN_SCALE, MAX_SCALE)
}

/// The scale shown for `zoom`.
pub fn effective_scale(zoom: Zoom, image: Vec2, area: Vec2, upscale: bool) -> f32 {
    match zoom {
        Zoom::Fit => fit_scale(image, area, upscale),
        Zoom::Free(scale) => clamp_scale(scale),
    }
}

/// The pan that keeps the image point under `anchor` (offset from the canvas center) fixed when the scale
/// changes from `old` to `new`.
pub fn pan_after_zoom(pan: Vec2, anchor: Vec2, old: f32, new: f32) -> Vec2 {
    if old <= 0.0 {
        return pan;
    }
    anchor - (anchor - pan) * (new / old)
}

/// Keeps a `shown`-sized image from leaving `area`: centered on an axis where it is smaller, edges not past the
/// canvas edges where it is larger.
pub fn clamp_pan(pan: Vec2, shown: Vec2, area: Vec2) -> Vec2 {
    let limit = |shown: f32, area: f32| ((shown - area) / 2.0).max(0.0);
    let (lx, ly) = (limit(shown.x, area.x), limit(shown.y, area.y));
    vec2(pan.x.clamp(-lx, lx), pan.y.clamp(-ly, ly))
}

/// Zoom factor of a wheel / scroll delta in points.
pub fn wheel_factor(scroll_y: f32) -> f32 {
    (scroll_y * WHEEL_SPEED).exp()
}

/// Whether the decoded pixels are too few for `scale`: the image was decoded smaller than its full size and is now
/// shown larger than that decode.
pub fn needs_full_resolution(scale: f32, decoded_width: u32, full_width: u32) -> bool {
    if decoded_width >= full_width || full_width == 0 {
        return false;
    }
    let decoded_scale = decoded_width as f32 / full_width as f32;
    scale > decoded_scale * 1.02
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_shrinks_large_images_and_keeps_small_ones() {
        let area = vec2(800.0, 600.0);
        assert_eq!(fit_scale(vec2(1600.0, 1200.0), area, false), 0.5);
        assert_eq!(fit_scale(vec2(400.0, 300.0), area, false), 1.0);
        assert_eq!(fit_scale(vec2(400.0, 300.0), area, true), 2.0);
        assert_eq!(fit_scale(vec2(0.0, 300.0), area, true), 1.0);
    }

    #[test]
    fn fit_is_limited_by_the_tighter_axis() {
        assert_eq!(
            fit_scale(vec2(1000.0, 4000.0), vec2(1000.0, 1000.0), false),
            0.25
        );
    }

    #[test]
    fn rotation_swaps_the_display_size() {
        assert_eq!(display_size((300, 200), Rotation::R0), vec2(300.0, 200.0));
        assert_eq!(display_size((300, 200), Rotation::R90), vec2(200.0, 300.0));
        assert_eq!(display_size((300, 200), Rotation::R180), vec2(300.0, 200.0));
        assert_eq!(display_size((300, 200), Rotation::R270), vec2(200.0, 300.0));
    }

    #[test]
    fn effective_scale_follows_the_mode() {
        let (img, area) = (vec2(2000.0, 1000.0), vec2(1000.0, 1000.0));
        assert_eq!(effective_scale(Zoom::Fit, img, area, false), 0.5);
        assert_eq!(effective_scale(Zoom::Free(1.0), img, area, false), 1.0);
        assert_eq!(
            effective_scale(Zoom::Free(1e6), img, area, false),
            MAX_SCALE
        );
    }

    #[test]
    fn zooming_keeps_the_point_under_the_cursor() {
        let (pan, anchor) = (vec2(10.0, -20.0), vec2(100.0, 50.0));
        let (old, new) = (1.0, 2.5);
        let point = (anchor - pan) / old;
        let moved = pan_after_zoom(pan, anchor, old, new);
        let after = (anchor - moved) / new;
        assert!((point - after).length() < 1e-4);
    }

    #[test]
    fn zooming_about_the_center_scales_the_pan() {
        let pan = vec2(30.0, 10.0);
        assert_eq!(pan_after_zoom(pan, Vec2::ZERO, 1.0, 2.0), vec2(60.0, 20.0));
    }

    #[test]
    fn pan_is_centered_when_the_image_is_smaller() {
        let pan = clamp_pan(vec2(50.0, 50.0), vec2(100.0, 100.0), vec2(200.0, 200.0));
        assert_eq!(pan, Vec2::ZERO);
    }

    #[test]
    fn pan_stops_at_the_image_edges_when_larger() {
        let shown = vec2(1000.0, 200.0);
        let area = vec2(400.0, 400.0);
        assert_eq!(clamp_pan(vec2(900.0, 30.0), shown, area), vec2(300.0, 0.0));
        assert_eq!(clamp_pan(vec2(-100.0, 0.0), shown, area), vec2(-100.0, 0.0));
    }

    #[test]
    fn wheel_zooms_in_for_positive_delta_and_is_neutral_at_zero() {
        assert_eq!(wheel_factor(0.0), 1.0);
        assert!(wheel_factor(100.0) > 1.0);
        assert!(wheel_factor(-100.0) < 1.0);
        let product = wheel_factor(40.0) * wheel_factor(-40.0);
        assert!((product - 1.0).abs() < 1e-6);
    }

    #[test]
    fn full_resolution_is_requested_only_past_the_decoded_size() {
        assert!(!needs_full_resolution(0.5, 1000, 1000));
        assert!(!needs_full_resolution(0.25, 500, 1000));
        assert!(!needs_full_resolution(0.5, 500, 1000));
        assert!(needs_full_resolution(0.75, 500, 1000));
        assert!(!needs_full_resolution(2.0, 0, 0));
    }
}
