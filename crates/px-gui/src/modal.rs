//! Building blocks shared by every modal: the frame, its button row and the primary button.

use crate::theme;
use egui::{Align, Button, Context, Frame, Id, Layout, Modal, Response, RichText, Ui, Vec2};

/// Space around the content of every window and dialog.
pub const CONTENT_PADDING: i8 = 12;
const WIDTH: f32 = 380.0;
pub const BUTTON_MIN: Vec2 = Vec2::new(84.0, 26.0);

/// Stores the value of the first clicked choice in `slot`.
pub fn pick<T, const N: usize>(slot: &mut T, choices: [(bool, T); N]) {
    if let Some((_, value)) = choices.into_iter().find(|(clicked, _)| *clicked) {
        *slot = value;
    }
}

/// Shows a modal with a stable id (field state survives frames). The closure returns `true` to close it.
pub fn modal(ctx: &Context, id: &'static str, content: impl FnOnce(&mut Ui) -> bool) -> bool {
    let modal = Modal::new(Id::unique(id)).frame(frame(ctx));
    let response = modal.show(ctx, |ui| {
        ui.set_width(content_width(ui.ctx().content_rect().width()));
        content(ui)
    });
    response.inner || response.should_close()
}

/// Narrower than usual in a narrow window, keeping a margin around the padded frame.
fn content_width(window: f32) -> f32 {
    WIDTH.min(window - 4.0 * f32::from(CONTENT_PADDING))
}

/// The frame of a modal: the popup look with the shared content padding.
pub fn frame(ctx: &Context) -> Frame {
    Frame::popup(&ctx.global_style()).inner_margin(CONTENT_PADDING)
}

/// Right-aligned button row; the closure adds buttons in right-to-left order (primary first).
pub fn button_row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.add_space(8.0);
    ui.with_layout(Layout::right_to_left(Align::Center), add);
}

/// A button in the accent color.
pub fn primary_button(ui: &mut Ui, text: &str) -> Response {
    let label = RichText::new(text).color(theme::on_accent());
    ui.add(
        Button::new(label)
            .fill(theme::accent())
            .min_size(BUTTON_MIN),
    )
}

/// A normal button with the shared minimum size.
pub fn button(ui: &mut Ui, text: &str) -> Response {
    ui.add(Button::new(text).min_size(BUTTON_MIN))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Margin;

    #[test]
    fn a_modal_and_its_padding_fit_a_narrow_window() {
        assert_eq!(content_width(1000.0), WIDTH);
        let narrow = content_width(300.0);
        assert!(narrow > 200.0 && narrow + 2.0 * f32::from(CONTENT_PADDING) < 300.0);
    }

    #[test]
    fn modals_use_the_shared_content_padding() {
        let ctx = Context::default();
        assert_eq!(frame(&ctx).inner_margin, Margin::same(12));
    }
}
