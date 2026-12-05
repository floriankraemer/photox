//! The top bar: icon buttons for the commands and, on the right, the status of the current image.

use crate::command::{Command, tip};
use crate::icons::{self, Icon};
use crate::theme;
use egui::{Response, Role, Sense, Ui, WidgetInfo, vec2};
use px_app::{Rotation, Viewer};

pub const BUTTON: egui::Vec2 = egui::Vec2::new(30.0, 28.0);
const ICON_SIZE: f32 = 18.0;

/// A toolbar button: its command, icon and whether it is a toggle that is on.
pub struct Item {
    pub command: Command,
    pub icon: Icon,
    pub enabled: bool,
    pub active: bool,
}

/// Draws the toolbar; returns the command of the clicked button.
pub fn show(ui: &mut Ui, viewer: &Viewer) -> Option<Command> {
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().interact_size.y = BUTTON.y;
        for group in groups(viewer) {
            clicked = group_buttons(ui, group).or(clicked);
            ui.separator();
        }
    });
    clicked
}

/// Draws one group of buttons; returns the command of the clicked one.
fn group_buttons(ui: &mut Ui, group: Vec<Item>) -> Option<Command> {
    let mut clicked = None;
    for item in group {
        if button(ui, &item).clicked() {
            clicked = Some(item.command);
        }
    }
    clicked
}

fn groups(viewer: &Viewer) -> [Vec<Item>; 5] {
    let image = viewer.shown().is_some();
    let several = viewer.entries().len() > 1;
    let item = |command, icon, enabled| Item {
        command,
        icon,
        enabled,
        active: false,
    };
    let filmstrip = Item {
        active: viewer.settings().show_filmstrip,
        ..item(Command::ToggleFilmstrip, Icon::PanelBottom, true)
    };
    [
        vec![
            item(Command::Open, Icon::FolderOpen, true),
            item(Command::Prev, Icon::ChevronLeft, several),
            item(Command::Next, Icon::ChevronRight, several),
        ],
        vec![
            item(Command::RotateCcw, Icon::RotateCcw, image),
            item(Command::RotateCw, Icon::RotateCw, image),
            item(
                Command::SaveRotation,
                Icon::Save,
                viewer.rotation() != Rotation::R0,
            ),
            item(Command::Resize, Icon::Scaling, image),
        ],
        vec![
            item(Command::ZoomOut, Icon::ZoomOut, image),
            item(Command::ZoomFit, Icon::Scan, image),
            item(Command::ZoomActual, Icon::Square, image),
            item(Command::ZoomIn, Icon::ZoomIn, image),
        ],
        vec![filmstrip, item(Command::Fullscreen, Icon::Maximize, true)],
        vec![item(Command::Settings, Icon::Settings, true)],
    ]
}

/// A flat icon button with a tooltip; `active` toggles stay highlighted.
pub fn button(ui: &mut Ui, item: &Item) -> Response {
    let sense = if item.enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(BUTTON, sense);
    let label = tip(item.command);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, item.enabled, &label));
    if item.active {
        ui.painter().rect_filled(rect, 4.0, theme::selection_bg());
    } else if item.enabled && response.hovered() {
        ui.painter().rect_filled(rect, 4.0, theme::panel_hi());
    }
    let color = if item.enabled {
        theme::text()
    } else {
        theme::dim().gamma_multiply(0.6)
    };
    icons::paint(
        ui,
        egui::Rect::from_center_size(rect.center(), vec2(ICON_SIZE, ICON_SIZE)),
        item.icon,
        color,
    );
    response.on_hover_text(label)
}
