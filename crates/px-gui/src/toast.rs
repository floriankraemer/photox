//! Transient notice shown top-right below the toolbar.

use crate::theme;
use egui::{Align2, Area, Context, Frame, Id, Margin, Order, RichText, Sense, Stroke, vec2};
use px_app::Notice;
use std::time::{Duration, Instant};

const LIFETIME: Duration = Duration::from_secs(4);
/// Clears the toolbar.
const TOP_OFFSET: f32 = 48.0;

pub struct Toast {
    notice: Notice,
    shown_at: Instant,
}

impl Toast {
    pub fn new(notice: Notice) -> Self {
        Self {
            notice,
            shown_at: Instant::now(),
        }
    }
}

/// Draws the toast. Returns false once it expired or was clicked.
pub fn show(ctx: &Context, toast: &Toast) -> bool {
    let remaining = LIFETIME.saturating_sub(toast.shown_at.elapsed());
    if remaining.is_zero() {
        return false;
    }
    ctx.request_repaint_after(remaining);
    let (color, fill) = if toast.notice.error {
        (theme::error(), theme::error().gamma_multiply(0.25))
    } else {
        (theme::accent(), theme::panel_hi())
    };
    let area = Area::new(Id::unique("px-toast"))
        .order(Order::Tooltip)
        .anchor(Align2::RIGHT_TOP, vec2(-12.0, TOP_OFFSET))
        .show(ctx, |ui| {
            Frame::new()
                .fill(fill)
                .stroke(Stroke::new(1.0, color))
                .corner_radius(4)
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_max_width(420.0);
                    ui.label(RichText::new(&toast.notice.text).color(theme::text()));
                })
                .response
                .interact(Sense::click())
        });
    !area.inner.clicked()
}
