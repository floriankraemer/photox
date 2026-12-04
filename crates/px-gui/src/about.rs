//! About window: version and build identity.

use crate::modal::{CONTENT_PADDING, button, button_row};
use crate::theme;
use egui::{
    CentralPanel, Context, Frame, Key, Modifiers, RichText, Ui, ViewportBuilder, ViewportCommand,
    ViewportId,
};
use px_app::{t, tr};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const HASH: &str = env!("PX_GIT_HASH");
const DATE: &str = env!("PX_BUILD_DATE");

pub fn viewport_id() -> ViewportId {
    ViewportId::from_hash_of("about")
}

/// Brings the about window to the front.
pub fn focus(ctx: &Context) {
    ctx.send_viewport_cmd_to(viewport_id(), ViewportCommand::Focus);
}

/// Draws the about window. Returns true when it should be closed.
pub fn show(ctx: &Context) -> bool {
    let builder = ViewportBuilder::default()
        .with_title(t("about.title"))
        .with_inner_size([360.0, 200.0])
        .with_resizable(false);
    let mut close = false;
    ctx.show_viewport_immediate(viewport_id(), builder, |ui, _class| {
        let ctx = ui.ctx().clone();
        close |= ctx.input(|i| i.viewport().close_requested())
            || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let style = ui.style().clone();
        CentralPanel::default()
            .frame(Frame::central_panel(&style).inner_margin(CONTENT_PADDING))
            .show(ui, |ui| close |= content(ui));
    });
    close
}

/// Window content; true when Close was clicked.
fn content(ui: &mut Ui) -> bool {
    ui.heading(t("app.title"));
    ui.label(tr("about.version", &[("version", VERSION)]));
    ui.label(
        RichText::new(format!("{HASH}, {DATE}"))
            .small()
            .color(theme::dim()),
    );
    let mut close = false;
    button_row(ui, |ui| close = button(ui, t("about.close")).clicked());
    close
}
