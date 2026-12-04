//! The resize dialog: width and height in pixels or percent, optionally keeping the aspect ratio.

use crate::modal::{button, button_row, modal, pick, primary_button};
use egui::{Context, DragValue, Grid, Ui};
use px_app::t;

/// JPEG's limit, and far beyond what fits in memory as RGBA.
const MAX_DIMENSION: u32 = 65_535;
const MAX_PERCENT: f64 = 1000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    Width,
    Height,
}

/// What the dialog did this frame.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Open,
    Cancel,
    Apply(u32, u32),
}

pub struct ResizeDialog {
    original: (u32, u32),
    /// The target size; percent mode shows it as a share of the original.
    size: (u32, u32),
    percent_mode: bool,
    keep_aspect: bool,
}

/// `percent` of `original` as a pixel count, at least 1.
fn from_percent(original: u32, percent: f64) -> u32 {
    let px = (f64::from(original) * percent / 100.0).round();
    px.clamp(1.0, f64::from(MAX_DIMENSION)) as u32
}

fn to_percent(original: u32, px: u32) -> f64 {
    if original == 0 {
        return 100.0;
    }
    f64::from(px) / f64::from(original) * 100.0
}

/// The size after `axis` was set to `value`; with `keep_aspect` the other side follows the original's ratio.
fn with_axis(
    original: (u32, u32),
    size: (u32, u32),
    axis: Axis,
    value: u32,
    keep_aspect: bool,
) -> (u32, u32) {
    let value = value.clamp(1, MAX_DIMENSION);
    let follow = |own: u32, other: u32| {
        let ratio = f64::from(other) / f64::from(own.max(1));
        ((f64::from(value) * ratio).round() as u32).clamp(1, MAX_DIMENSION)
    };
    match (axis, keep_aspect) {
        (Axis::Width, false) => (value, size.1),
        (Axis::Height, false) => (size.0, value),
        (Axis::Width, true) => (value, follow(original.0, original.1)),
        (Axis::Height, true) => (follow(original.1, original.0), value),
    }
}

impl ResizeDialog {
    pub fn new(original: (u32, u32)) -> Self {
        Self {
            original,
            size: original,
            percent_mode: false,
            keep_aspect: true,
        }
    }

    pub fn show(&mut self, ctx: &Context) -> Outcome {
        let mut outcome = Outcome::Open;
        let closed = modal(ctx, "px-resize", |ui| {
            ui.heading(t("resize.title"));
            self.fields(ui);
            self.mode_row(ui);
            let (w, h) = self.size;
            button_row(ui, |ui| {
                let ok = primary_button(ui, t("resize.ok")).clicked();
                let cancel = button(ui, t("resize.cancel")).clicked();
                pick(
                    &mut outcome,
                    [(ok, Outcome::Apply(w, h)), (cancel, Outcome::Cancel)],
                );
            });
            outcome != Outcome::Open
        });
        if closed && outcome == Outcome::Open {
            outcome = Outcome::Cancel;
        }
        outcome
    }

    fn fields(&mut self, ui: &mut Ui) {
        Grid::new("px-resize-grid").num_columns(2).show(ui, |ui| {
            for (axis, label) in [
                (Axis::Width, "resize.width"),
                (Axis::Height, "resize.height"),
            ] {
                ui.label(t(label));
                self.field(ui, axis);
                ui.end_row();
            }
        });
    }

    /// One DragValue in the current unit; a change is applied to the pixel size.
    fn field(&mut self, ui: &mut Ui, axis: Axis) {
        let (own, current) = match axis {
            Axis::Width => (self.original.0, self.size.0),
            Axis::Height => (self.original.1, self.size.1),
        };
        let changed = if self.percent_mode {
            let mut percent = to_percent(own, current);
            let drag = DragValue::new(&mut percent)
                .range(0.1..=MAX_PERCENT)
                .speed(0.5)
                .fixed_decimals(1)
                .suffix("%");
            ui.add(drag).changed().then(|| from_percent(own, percent))
        } else {
            let mut px = current;
            let drag = DragValue::new(&mut px).range(1..=MAX_DIMENSION).speed(1.0);
            ui.add(drag).changed().then_some(px)
        };
        if let Some(value) = changed {
            self.size = with_axis(self.original, self.size, axis, value, self.keep_aspect);
        }
    }

    fn mode_row(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.radio_value(&mut self.percent_mode, false, t("resize.pixels"));
            ui.radio_value(&mut self.percent_mode, true, t("resize.percent"));
        });
        ui.checkbox(&mut self.keep_aspect, t("resize.keep_aspect"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_converts_both_ways() {
        assert_eq!(from_percent(2000, 50.0), 1000);
        assert_eq!(from_percent(3, 10.0), 1);
        assert_eq!(from_percent(100, 1000.0), 1000);
        assert_eq!(to_percent(200, 100), 50.0);
        assert_eq!(to_percent(0, 100), 100.0);
    }

    #[test]
    fn percent_is_clamped_to_the_dimension_limit() {
        assert_eq!(from_percent(60_000, 1000.0), MAX_DIMENSION);
    }

    #[test]
    fn keeping_the_aspect_scales_the_other_side() {
        let original = (4000, 3000);
        assert_eq!(
            with_axis(original, original, Axis::Width, 2000, true),
            (2000, 1500)
        );
        assert_eq!(
            with_axis(original, original, Axis::Height, 600, true),
            (800, 600)
        );
    }

    #[test]
    fn without_the_lock_only_one_side_changes() {
        let original = (4000, 3000);
        assert_eq!(
            with_axis(original, (4000, 2500), Axis::Width, 100, false),
            (100, 2500)
        );
        assert_eq!(
            with_axis(original, (4000, 2500), Axis::Height, 100, false),
            (4000, 100)
        );
    }

    #[test]
    fn sizes_never_drop_below_one_pixel() {
        let original = (4000, 10);
        assert_eq!(with_axis(original, original, Axis::Width, 1, true), (1, 1));
        assert_eq!(
            with_axis(original, original, Axis::Width, 0, false),
            (1, 10)
        );
    }

    #[test]
    fn the_dialog_starts_at_the_original_size() {
        let dialog = ResizeDialog::new((640, 480));
        assert_eq!(dialog.size, (640, 480));
        assert!(dialog.keep_aspect && !dialog.percent_mode);
    }
}
