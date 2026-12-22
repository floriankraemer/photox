//! The bottom filmstrip: a virtualized row of thumbnails. Only the visible tiles are laid out, painted and requested.

use crate::theme;
use egui::{Align2, FontId};
use egui::{
    Color32, ColorImage, Context, CornerRadius, Frame, Margin, Rect, ScrollArea, Sense, Stroke,
    StrokeKind, TextureHandle, TextureId, Ui, pos2, vec2,
};
use px_app::{MAX_STRIP_SIZE, MIN_STRIP_SIZE, Viewer};
use std::collections::HashMap;
use std::ops::Range;

/// Gap between tiles in points.
const SPACING: f32 = 6.0;
/// Padding of the panel on the left, right and bottom.
const PAD: i8 = 6;
/// Top padding, which holds the resize handle.
const HANDLE_ROW: i8 = 14;
const HANDLE_SIZE: egui::Vec2 = egui::Vec2::new(40.0, 4.0);
/// Thumbnails this many tiles outside the visible range stay cached.
const KEEP_TILES: usize = 24;

/// Indices of the tiles that intersect the horizontal span `offset..offset + width`, for tiles `pitch` apart.
pub fn visible_range(offset: f32, width: f32, pitch: f32, count: usize) -> Range<usize> {
    if pitch <= 0.0 || width <= 0.0 || count == 0 {
        return 0..0;
    }
    let start = (offset.max(0.0) / pitch).floor() as usize;
    let end = (((offset.max(0.0) + width) / pitch).ceil() as usize).min(count);
    start.min(end)..end
}

/// The scroll offset that brings tile `index` (`size` wide) into a view `view_width` wide, centered; `None` when
/// it is already fully visible.
pub fn scroll_target(
    index: usize,
    pitch: f32,
    size: f32,
    view_width: f32,
    offset: f32,
) -> Option<f32> {
    let left = index as f32 * pitch;
    let right = left + size;
    if left >= offset && right <= offset + view_width {
        return None;
    }
    Some((left + size / 2.0 - view_width / 2.0).max(0.0))
}

/// The largest rect with the aspect of `w` x `h` that fits into `avail`, centered.
fn fit_rect(avail: Rect, w: u32, h: u32) -> Rect {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let scale = (avail.width() / w).min(avail.height() / h);
    Rect::from_center_size(avail.center(), vec2(w * scale, h * scale))
}

struct Cached {
    key: u64,
    texture: TextureHandle,
    size: (u32, u32),
}

pub struct Filmstrip {
    thumbs: HashMap<usize, Cached>,
    range: Range<usize>,
    edge: u32,
    last_index: Option<usize>,
    offset: f32,
    pending_offset: Option<f32>,
    /// Tile edge while the handle is dragged; committed to the settings when the drag ends.
    live_size: Option<f32>,
    resized: Option<u32>,
}

impl Default for Filmstrip {
    fn default() -> Self {
        Self::new()
    }
}

impl Filmstrip {
    pub fn new() -> Self {
        Self {
            thumbs: HashMap::new(),
            range: 0..0,
            edge: 0,
            last_index: None,
            offset: 0.0,
            pending_offset: None,
            live_size: None,
            resized: None,
        }
    }

    /// The tile edge chosen by a finished handle drag, once.
    pub fn take_resized(&mut self) -> Option<u32> {
        self.resized.take()
    }

    /// The handle in the middle of the panel's top edge: dragging up makes the tiles bigger.
    fn handle(&mut self, ui: &mut Ui, size: f32) {
        let top = ui.max_rect().top() - f32::from(HANDLE_ROW);
        let center = pos2(ui.max_rect().center().x, top + f32::from(HANDLE_ROW) / 2.0);
        let hit = Rect::from_center_size(center, vec2(HANDLE_SIZE.x * 1.5, f32::from(HANDLE_ROW)));
        let response = ui
            .interact(hit, ui.scope_id().with("resize"), Sense::drag())
            .on_hover_cursor(egui::CursorIcon::ResizeVertical);
        let active = response.hovered() || response.dragged();
        let color = if active {
            theme::accent()
        } else {
            theme::dim()
        };
        let bar = Rect::from_center_size(center, HANDLE_SIZE);
        ui.painter().rect_filled(bar, CornerRadius::same(2), color);
        if response.dragged() {
            let next = (size - response.drag_delta().y)
                .clamp(MIN_STRIP_SIZE as f32, MAX_STRIP_SIZE as f32);
            self.live_size = Some(next);
        }
        if response.drag_stopped() {
            self.resized = self.live_size.take().map(|s| s.round() as u32);
        }
    }

    /// The thumbnail texture of entry `index`, uploaded when new or changed.
    fn texture(
        &mut self,
        ctx: &Context,
        viewer: &Viewer,
        index: usize,
    ) -> Option<(TextureId, (u32, u32))> {
        let (key, thumb) = viewer.strip_thumb(index)?;
        let fresh = self.thumbs.get(&index).is_some_and(|c| c.key == key);
        if !fresh {
            let size = [thumb.width as usize, thumb.height as usize];
            let image = ColorImage::from_rgba_unmultiplied(size, &thumb.rgba);
            let texture = ctx.load_texture(
                format!("strip-{index}"),
                image,
                egui::TextureOptions::LINEAR,
            );
            self.thumbs.insert(
                index,
                Cached {
                    key,
                    texture,
                    size: (thumb.width, thumb.height),
                },
            );
        }
        let cached = &self.thumbs[&index];
        Some((cached.texture.id(), cached.size))
    }

    /// Tells the viewer which tiles are visible, only when that changed, and drops far-away thumbnails.
    fn report(&mut self, viewer: &mut Viewer, range: Range<usize>, edge: u32) {
        if range == self.range && edge == self.edge {
            return;
        }
        let keep = range.start.saturating_sub(KEEP_TILES)..range.end + KEEP_TILES;
        self.thumbs.retain(|i, _| keep.contains(i));
        viewer.set_strip_visible(range.clone(), edge);
        self.range = range;
        self.edge = edge;
    }

    /// Scrolls the strip when the wheel turns over it (vertical wheel moves it sideways) or the current image changed.
    fn plan_scroll(&mut self, ui: &Ui, viewer: &Viewer, pitch: f32, size: f32) {
        let width = ui.available_width();
        if ui.rect_contains_pointer(ui.available_rect_before_wrap()) {
            let delta = ui
                .ctx()
                .input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta));
            if delta != egui::Vec2::ZERO {
                self.pending_offset = Some((self.offset - delta.y - delta.x).max(0.0));
            }
        }
        let index = viewer.index();
        if index != self.last_index {
            self.last_index = index;
            let target = index.and_then(|i| scroll_target(i, pitch, size, width, self.offset));
            self.pending_offset = target.or(self.pending_offset);
        }
    }

    /// Shows the strip. Call only when it is visible.
    pub fn show(&mut self, ui: &mut Ui, viewer: &mut Viewer) {
        let configured = viewer.settings().filmstrip_size as f32;
        let size = self.live_size.unwrap_or(configured);
        self.handle(ui, size);
        let pitch = size + SPACING;
        self.plan_scroll(ui, viewer, pitch, size);
        let mut area = ScrollArea::horizontal()
            .id_salt("filmstrip")
            .auto_shrink([false, true]);
        if let Some(offset) = self.pending_offset.take() {
            area = area.horizontal_scroll_offset(offset);
        }
        let ppp = ui.pixels_per_point();
        let out = area.show_viewport(ui, |ui, viewport| {
            let count = viewer.entries().len();
            let range = visible_range(viewport.min.x, viewport.width(), pitch, count);
            self.report(viewer, range.clone(), (size * ppp).round() as u32);
            let (strip, _) =
                ui.allocate_exact_size(vec2(count as f32 * pitch, size), Sense::hover());
            self.tiles(ui, viewer, strip, range, size)
        });
        self.offset = out.state.clamped_offset().x;
        if let Some(index) = out.inner {
            viewer.go_to(index);
        }
    }

    /// Paints the tiles of `range`; returns the one clicked.
    fn tiles(
        &mut self,
        ui: &mut Ui,
        viewer: &Viewer,
        strip: Rect,
        range: Range<usize>,
        size: f32,
    ) -> Option<usize> {
        let mut clicked = None;
        for index in range {
            let min = strip.min + vec2(index as f32 * (size + SPACING), 0.0);
            let rect = Rect::from_min_size(min, vec2(size, size));
            if self.tile(ui, viewer, index, rect) {
                clicked = Some(index);
            }
        }
        clicked
    }

    /// Paints one tile with its tooltip; true when it was clicked.
    fn tile(&mut self, ui: &mut Ui, viewer: &Viewer, index: usize, rect: Rect) -> bool {
        let mut response = ui.interact(rect, ui.scope_id().with(("tile", index)), Sense::click());
        let thumb = self.texture(ui.ctx(), viewer, index);
        paint_tile(
            ui,
            rect,
            thumb,
            viewer.index() == Some(index),
            response.hovered(),
        );
        if let Some(entry) = viewer.entries().get(index) {
            if thumb.is_none() {
                paint_placeholder(ui, rect, &entry.path);
            }
            response = response.on_hover_text(entry.name.as_str());
        }
        response.clicked()
    }
}

fn paint_tile(
    ui: &Ui,
    rect: Rect,
    thumb: Option<(TextureId, (u32, u32))>,
    current: bool,
    hovered: bool,
) {
    let painter = ui.painter();
    let radius = CornerRadius::same(4);
    let fill = if current {
        theme::selected()
    } else {
        theme::panel_hi()
    };
    painter.rect_filled(rect, radius, fill);
    if let Some((texture, (w, h))) = thumb {
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(
            texture,
            fit_rect(rect.shrink(2.0), w, h),
            uv,
            Color32::WHITE,
        );
    }
    let stroke = match (current, hovered) {
        (true, _) => Stroke::new(2.0, theme::accent()),
        (false, true) => Stroke::new(1.0, theme::border()),
        (false, false) => Stroke::NONE,
    };
    painter.rect_stroke(rect, radius, stroke, StrokeKind::Inside);
}

/// The file type in capitals on a tile whose thumbnail has not arrived.
fn paint_placeholder(ui: &Ui, rect: Rect, path: &std::path::Path) {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_uppercase();
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        ext,
        FontId::proportional(12.0),
        theme::dim(),
    );
}

/// The panel frame: the usual bottom-panel look with tight padding.
pub fn frame(ctx: &Context) -> Frame {
    Frame::side_top_panel(&ctx.global_style()).inner_margin(Margin {
        left: PAD,
        right: PAD,
        top: HANDLE_ROW,
        bottom: PAD,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_range_covers_partially_visible_tiles() {
        assert_eq!(visible_range(0.0, 100.0, 50.0, 10), 0..2);
        assert_eq!(visible_range(25.0, 100.0, 50.0, 10), 0..3);
        assert_eq!(visible_range(50.0, 100.0, 50.0, 10), 1..3);
    }

    #[test]
    fn visible_range_is_clamped_to_the_entry_count() {
        assert_eq!(visible_range(400.0, 300.0, 50.0, 10), 8..10);
        assert_eq!(visible_range(10_000.0, 300.0, 50.0, 10), 10..10);
        assert_eq!(visible_range(0.0, 300.0, 50.0, 0), 0..0);
        assert_eq!(visible_range(0.0, 0.0, 50.0, 5), 0..0);
        assert_eq!(visible_range(-30.0, 100.0, 50.0, 5), 0..2);
    }

    #[test]
    fn scroll_target_is_none_when_the_tile_is_visible() {
        assert_eq!(scroll_target(1, 50.0, 44.0, 200.0, 0.0), None);
        assert_eq!(scroll_target(3, 50.0, 44.0, 200.0, 0.0), None);
    }

    #[test]
    fn scroll_target_centers_a_tile_outside_the_view() {
        let target = scroll_target(20, 50.0, 44.0, 200.0, 0.0).unwrap();
        assert_eq!(target, 1000.0 + 22.0 - 100.0);
        assert_eq!(scroll_target(0, 50.0, 44.0, 200.0, 500.0), Some(0.0));
    }

    #[test]
    fn thumbnails_are_fitted_with_their_aspect() {
        let avail = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 100.0));
        let wide = fit_rect(avail, 200, 100);
        assert_eq!((wide.width(), wide.height()), (100.0, 50.0));
        assert_eq!(wide.center(), avail.center());
        let tall = fit_rect(avail, 50, 100);
        assert_eq!((tall.width(), tall.height()), (50.0, 100.0));
    }
}
