//! The bottom bar: image size and position on the left; unsaved marker, zoom slider, zoom and the fit and
//! fullscreen buttons on the right.

use crate::canvas::Canvas;
use crate::command::Command;
use crate::icons::Icon;
use crate::theme;
use crate::toolbar::{self, Item};
use crate::zoom;
use egui::{Align, Layout, RichText, Slider, Ui};
use px_app::{Rotation, Viewer, t, tr};

const SLIDER_WIDTH: f32 = 140.0;
const PERCENT_WIDTH: f32 = 48.0;

/// Draws the bar; returns the command of the clicked button. The slider zooms the canvas directly.
pub fn show(
    ui: &mut Ui,
    viewer: &Viewer,
    canvas: &mut Canvas,
    fullscreen: bool,
) -> Option<Command> {
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().interact_size.y = toolbar::BUTTON.y;
        info(ui, viewer);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            clicked = controls(ui, viewer, canvas, fullscreen);
        });
    });
    clicked
}

/// Left side: pixel size, position in the folder, unsaved marker.
fn info(ui: &mut Ui, viewer: &Viewer) {
    let dim = |text: String| RichText::new(text).color(theme::dim());
    if let Some((width, height)) = viewer.current_size() {
        ui.label(dim(tr(
            "status.size",
            &[
                ("width", &width.to_string()),
                ("height", &height.to_string()),
            ],
        )));
    }
    if let Some(index) = viewer.index() {
        let (index, total) = ((index + 1).to_string(), viewer.entries().len().to_string());
        ui.label(dim(tr(
            "status.position",
            &[("index", &index), ("total", &total)],
        )));
    }
    if viewer.rotation() != Rotation::R0 {
        ui.label(RichText::new(t("status.unsaved")).color(theme::accent()));
    }
}

/// Right side, from the right edge inwards: fullscreen, fit, zoom percent, slider.
fn controls(
    ui: &mut Ui,
    viewer: &Viewer,
    canvas: &mut Canvas,
    fullscreen: bool,
) -> Option<Command> {
    let image = viewer.shown().is_some();
    let item = |command, icon, enabled, active| Item {
        command,
        icon,
        enabled,
        active,
    };
    let buttons = [
        item(Command::Fullscreen, Icon::Maximize, true, fullscreen),
        item(
            Command::ZoomFit,
            Icon::Scan,
            image,
            image && canvas.is_fit(),
        ),
    ];
    let mut clicked = None;
    for item in &buttons {
        if toolbar::button(ui, item).clicked() {
            clicked = Some(item.command);
        }
    }
    if image {
        zoom_slider(ui, canvas);
    }
    clicked
}

/// A logarithmic slider over the whole zoom range, with the percent beside it.
fn zoom_slider(ui: &mut Ui, canvas: &mut Canvas) {
    let mut percent = f64::from(canvas.scale()) * 100.0;
    let range = f64::from(zoom::MIN_SCALE) * 100.0..=f64::from(zoom::MAX_SCALE) * 100.0;
    ui.add_sized(
        [PERCENT_WIDTH, toolbar::BUTTON.y],
        egui::Label::new(
            RichText::new(tr(
                "status.zoom",
                &[("percent", &canvas.percent().to_string())],
            ))
            .color(theme::dim()),
        ),
    );
    ui.spacing_mut().slider_width = SLIDER_WIDTH;
    let slider = Slider::new(&mut percent, range)
        .logarithmic(true)
        .show_value(false);
    if ui.add(slider).changed() {
        canvas.zoom_to_percent(percent);
    }
}
