//! The central panel: the current image with zoom, pan, rotation, animation and the loading states.
//!
//! Textures are uploaded only when `ShownImage::key` changes. Rotation is applied through the mesh's texture
//! coordinates, so rotating never re-uploads. Images over the GPU's texture size are split into tiles.

use crate::command::Command;
use crate::theme;
use crate::tiler::{self, TILE_UV, Tile};
use crate::zoom::{self, Zoom};
use egui::epaint::{Mesh, Vertex};
use egui::{
    Align2, Button, Color32, ColorImage, Context, FontId, Pos2, Rect, Sense, Shape, Spinner,
    TextureHandle, TextureOptions, TextureWrapMode, Ui, Vec2, pos2, vec2,
};
use px_app::{Background, LoadStatus, Pixels, Settings, ShownImage, Viewer, ZoomMode, t};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Edge of one checkerboard square in points.
const CHECKER_CELL: f32 = 8.0;
/// A frame shorter than this plays at this length, as browsers do.
const MIN_FRAME_DELAY: Duration = Duration::from_millis(20);

/// The settings the canvas reads, copied out so the viewer is not borrowed while drawing.
#[derive(Clone, Copy)]
struct Cfg {
    smooth: bool,
    upscale: bool,
    play: bool,
    background: Background,
    zoom_mode: ZoomMode,
}

impl Cfg {
    fn new(s: &Settings) -> Self {
        Self {
            smooth: s.smooth_scaling,
            upscale: s.upscale_small,
            play: s.play_animations,
            background: s.background,
            zoom_mode: s.zoom_mode,
        }
    }

    fn texture_options(self) -> TextureOptions {
        if self.smooth {
            TextureOptions::LINEAR
        } else {
            TextureOptions::NEAREST
        }
    }
}

type TileSet = Vec<(Tile, TextureHandle)>;

/// The GPU side of one `ShownImage`: one tile set per animation frame, uploaded when first shown.
struct Uploaded {
    key: u64,
    smooth: bool,
    frames: Vec<Option<TileSet>>,
}

impl Uploaded {
    fn new(shown: &ShownImage, smooth: bool) -> Self {
        let count = match &shown.decoded.pixels {
            Pixels::Still(_) => 1,
            Pixels::Animated(frames) => frames.len(),
        };
        Self {
            key: shown.key,
            smooth,
            frames: (0..count).map(|_| None).collect(),
        }
    }

    /// The tiles of frame `index`, uploading them first when needed.
    fn tiles(&mut self, ctx: &Context, shown: &ShownImage, index: usize, cfg: Cfg) -> &TileSet {
        let index = index.min(self.frames.len() - 1);
        let key = self.key;
        self.frames[index].get_or_insert_with(|| {
            let image = match &shown.decoded.pixels {
                Pixels::Still(img) => img,
                Pixels::Animated(frames) => &frames[index].image,
            };
            upload(
                ctx,
                image,
                &format!("img-{key}-{index}"),
                cfg.texture_options(),
            )
        })
    }
}

/// Uploads `image` as one texture, or as several when it exceeds the GPU's texture size.
fn upload(ctx: &Context, image: &px_app::Image, name: &str, options: TextureOptions) -> TileSet {
    let max_side = ctx.input(|i| i.max_texture_side).clamp(1, 16_384) as u32;
    let tiles = tiler::grid(image.width, image.height, max_side);
    let single = tiles.len() == 1;
    tiles
        .into_iter()
        .enumerate()
        .map(|(n, tile)| {
            let size = [tile.w as usize, tile.h as usize];
            let color = if single {
                ColorImage::from_rgba_unmultiplied(size, &image.rgba)
            } else {
                let rgba = tiler::crop(&image.rgba, image.width, &tile);
                ColorImage::from_rgba_unmultiplied(size, &rgba)
            };
            (
                tile,
                ctx.load_texture(format!("{name}-{n}"), color, options),
            )
        })
        .collect()
}

/// Which animation frame is shown and since when.
struct Anim {
    frame: usize,
    since: Instant,
}

/// The frame shown after `elapsed` in frame `current`, and how far into it. Frames shorter than
/// `MIN_FRAME_DELAY` count as that long, so the loop always makes progress.
fn advance(current: usize, elapsed: Duration, delays: &[Duration]) -> (usize, Duration) {
    let delay = |i: usize| delays[i % delays.len()].max(MIN_FRAME_DELAY);
    let total: Duration = (0..delays.len()).map(delay).sum();
    let mut left = Duration::from_nanos((elapsed.as_nanos() % total.as_nanos().max(1)) as u64);
    let mut frame = current % delays.len();
    while left >= delay(frame) {
        left -= delay(frame);
        frame = (frame + 1) % delays.len();
    }
    (frame, left)
}

pub struct Canvas {
    zoom: Zoom,
    pan: Vec2,
    /// Effective scale and fit scale of the last frame (physical px per image px).
    scale: f32,
    fit: f32,
    path: Option<PathBuf>,
    uploaded: Option<Uploaded>,
    checker: Option<TextureHandle>,
    anim: Anim,
    /// The key for which a full-resolution decode was already requested.
    full_requested: Option<u64>,
    viewport: (u32, u32),
}

impl Default for Canvas {
    fn default() -> Self {
        Self::new()
    }
}

impl Canvas {
    pub fn new() -> Self {
        Self {
            zoom: Zoom::Fit,
            pan: Vec2::ZERO,
            scale: 1.0,
            fit: 1.0,
            path: None,
            uploaded: None,
            checker: None,
            anim: Anim {
                frame: 0,
                since: Instant::now(),
            },
            full_requested: None,
            viewport: (0, 0),
        }
    }

    /// Zoom shown on screen in percent of the image's full size.
    pub fn percent(&self) -> u32 {
        (self.scale * 100.0).round() as u32
    }

    /// The scale shown on screen (physical px per image px; 1.0 is 100 %).
    pub fn scale(&self) -> f32 {
        self.scale
    }

    pub fn is_fit(&self) -> bool {
        self.zoom == Zoom::Fit
    }

    /// Zooms to `percent` about the canvas center (the zoom slider).
    /// Always a free zoom, so the slider can shrink the image below the fit scale instead of snapping back to it.
    pub fn zoom_to_percent(&mut self, percent: f64) {
        self.set_scale(percent as f32 / 100.0, Vec2::ZERO);
        self.zoom = Zoom::Free(self.scale);
    }

    pub fn zoom_fit(&mut self) {
        self.zoom = Zoom::Fit;
        self.pan = Vec2::ZERO;
    }

    pub fn zoom_actual(&mut self) {
        self.set_scale(1.0, Vec2::ZERO);
    }

    /// Zooms by `factor` about the canvas center.
    pub fn zoom_by(&mut self, factor: f32) {
        self.set_scale(self.scale * factor, Vec2::ZERO);
    }

    /// Sets the scale keeping the point under `anchor` (offset from the canvas center, physical px) fixed. Zooming
    /// out to the fit scale goes back to fit mode.
    fn set_scale(&mut self, scale: f32, anchor: Vec2) {
        let new = zoom::clamp_scale(scale);
        self.pan = zoom::pan_after_zoom(self.pan, anchor, self.scale, new);
        self.zoom = if new <= self.fit && new < self.scale {
            Zoom::Fit
        } else {
            Zoom::Free(new)
        };
        self.scale = new;
    }

    /// Draws the canvas. Returns a command when the empty-state button was clicked.
    pub fn show(&mut self, ui: &mut Ui, viewer: &mut Viewer) -> Option<Command> {
        let ppp = ui.pixels_per_point();
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let size_px = (
            (rect.width() * ppp).round() as u32,
            (rect.height() * ppp).round() as u32,
        );
        if size_px != self.viewport && size_px.0 > 0 && size_px.1 > 0 {
            self.viewport = size_px;
            viewer.set_viewport(size_px.0, size_px.1);
        }
        let cfg = Cfg::new(viewer.settings());
        let painter = ui.painter_at(rect);
        self.paint_background(ui.ctx(), &painter, rect, cfg.background);
        let status = viewer.status();
        let mut want_full = false;
        let mut command = None;
        match viewer.shown() {
            Some(shown) => {
                want_full = self.show_image(ui, &response, rect, shown, cfg);
                if status == LoadStatus::Loading {
                    spinner(ui, rect.right_top() + vec2(-24.0, 24.0), 18.0);
                }
            }
            None => {
                self.forget();
                command = empty_state(ui, rect, &status);
            }
        }
        if want_full {
            viewer.request_full_resolution();
        }
        command
    }

    fn forget(&mut self) {
        self.uploaded = None;
        self.path = None;
    }

    fn paint_background(
        &mut self,
        ctx: &Context,
        painter: &egui::Painter,
        rect: Rect,
        bg: Background,
    ) {
        let fill = match bg {
            Background::Theme => theme::panel(),
            Background::Black => Color32::BLACK,
            Background::Gray => Color32::from_gray(0x80),
            Background::White => Color32::WHITE,
            Background::Checkerboard => return self.paint_checker(ctx, painter, rect),
        };
        painter.rect_filled(rect, 0.0, fill);
    }

    /// A 2x2 texture repeated over the canvas: one mesh quad instead of thousands of rectangles.
    fn paint_checker(&mut self, ctx: &Context, painter: &egui::Painter, rect: Rect) {
        let tex = self.checker.get_or_insert_with(|| {
            let (light, dark) = (0xC8, 0xA0);
            let rgba = [
                light, light, light, 255, dark, dark, dark, 255, dark, dark, dark, 255, light,
                light, light, 255,
            ];
            let image = ColorImage::from_rgba_unmultiplied([2, 2], &rgba);
            let options = TextureOptions {
                wrap_mode: TextureWrapMode::Repeat,
                ..TextureOptions::NEAREST
            };
            ctx.load_texture("px-checker", image, options)
        });
        let cells = rect.size() / (2.0 * CHECKER_CELL);
        let mut mesh = Mesh::with_texture(tex.id());
        mesh.add_rect_with_uv(rect, Rect::from_min_size(Pos2::ZERO, cells), Color32::WHITE);
        painter.add(Shape::mesh(mesh));
    }

    /// Syncs textures and view state with `shown`, handles input and paints. True when a full-resolution decode
    /// should be requested.
    fn show_image(
        &mut self,
        ui: &mut Ui,
        response: &egui::Response,
        rect: Rect,
        shown: &ShownImage,
        cfg: Cfg,
    ) -> bool {
        let ppp = ui.pixels_per_point();
        self.sync(shown, cfg);
        let image = zoom::display_size(shown.decoded.full_size, shown.rotation);
        let area = rect.size() * ppp;
        self.fit = zoom::fit_scale(image, area, cfg.upscale);
        self.scale = zoom::effective_scale(self.zoom, image, area, cfg.upscale);
        self.interact(ui, response, rect);
        self.scale = zoom::effective_scale(self.zoom, image, area, cfg.upscale);
        self.pan = zoom::clamp_pan(self.pan, image * self.scale, area);
        self.paint_image(ui, rect, shown, cfg);
        self.wants_full_resolution(shown)
    }

    /// Resets the view for a different file and re-uploads for a different decode.
    fn sync(&mut self, shown: &ShownImage, cfg: Cfg) {
        if self.path.as_ref() != Some(&shown.path) {
            self.path = Some(shown.path.clone());
            self.pan = Vec2::ZERO;
            self.zoom = match cfg.zoom_mode {
                ZoomMode::Fit => Zoom::Fit,
                ZoomMode::Actual => Zoom::Free(1.0),
            };
            self.anim = Anim {
                frame: 0,
                since: Instant::now(),
            };
            self.full_requested = None;
        }
        let stale = self
            .uploaded
            .as_ref()
            .is_none_or(|u| u.key != shown.key || u.smooth != cfg.smooth);
        if stale {
            self.uploaded = Some(Uploaded::new(shown, cfg.smooth));
        }
    }

    fn wants_full_resolution(&mut self, shown: &ShownImage) -> bool {
        let decoded = &shown.decoded;
        let needed = !shown.placeholder
            && decoded.scaled
            && self.full_requested != Some(shown.key)
            && zoom::needs_full_resolution(
                self.scale,
                decoded.pixels.first().width,
                decoded.full_size.0,
            );
        if needed {
            self.full_requested = Some(shown.key);
        }
        needed
    }

    /// Wheel zoom about the cursor, drag to pan, double click to toggle fit / 100 %.
    fn interact(&mut self, ui: &Ui, response: &egui::Response, rect: Rect) {
        let ppp = ui.pixels_per_point();
        let anchor = |pos: Pos2| (pos - rect.center()) * ppp;
        if response.hovered() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let factor = zoom::wheel_factor(scroll) * pinch;
            if let (Some(pos), true) = (response.hover_pos(), (factor - 1.0).abs() > f32::EPSILON) {
                self.set_scale(self.scale * factor, anchor(pos));
            }
        }
        if response.dragged() {
            self.pan += response.drag_delta() * ppp;
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        if response.double_clicked() {
            self.toggle_fit(response.interact_pointer_pos().map_or(Vec2::ZERO, anchor));
        }
    }

    fn toggle_fit(&mut self, anchor: Vec2) {
        if self.zoom == Zoom::Fit {
            self.zoom = Zoom::Free(self.scale);
            self.set_scale(1.0, anchor);
        } else {
            self.zoom_fit();
        }
    }

    fn paint_image(&mut self, ui: &Ui, rect: Rect, shown: &ShownImage, cfg: Cfg) {
        let ppp = ui.pixels_per_point();
        let full = vec2(
            shown.decoded.full_size.0 as f32,
            shown.decoded.full_size.1 as f32,
        );
        let size = full * self.scale / ppp;
        let shown_size = if shown.rotation.swaps_axes() {
            vec2(size.y, size.x)
        } else {
            size
        };
        let center = snapped_center(rect.center() + self.pan / ppp, shown_size, ppp);
        let frame = self.current_frame(ui.ctx(), shown, cfg);
        let Some(uploaded) = self.uploaded.as_mut() else {
            return;
        };
        let tiles = uploaded.tiles(ui.ctx(), shown, frame, cfg);
        let turns = shown.rotation.degrees() / 90;
        let painter = ui.painter_at(rect);
        let first = shown.decoded.pixels.first();
        let (iw, ih) = (first.width, first.height);
        for (tile, tex) in tiles {
            let corners = tiler::quad(center, size, tile.fractions(iw, ih), turns);
            if rect.intersects(Rect::from_points(&corners)) {
                painter.add(Shape::mesh(tile_mesh(tex.id(), corners)));
            }
        }
    }

    /// Advances the animation and schedules the next repaint.
    fn current_frame(&mut self, ctx: &Context, shown: &ShownImage, cfg: Cfg) -> usize {
        let Pixels::Animated(frames) = &shown.decoded.pixels else {
            return 0;
        };
        if !cfg.play {
            return 0;
        }
        let delays: Vec<Duration> = frames.iter().map(|f| f.delay).collect();
        let (frame, into) = advance(self.anim.frame, self.anim.since.elapsed(), &delays);
        if frame != self.anim.frame {
            self.anim = Anim {
                frame,
                since: Instant::now()
                    .checked_sub(into)
                    .unwrap_or_else(Instant::now),
            };
        }
        ctx.request_repaint_after(delays[frame].max(MIN_FRAME_DELAY).saturating_sub(into));
        frame
    }
}

/// Snaps the image's top-left corner to a physical pixel so that 100 % is crisp.
fn snapped_center(center: Pos2, size: Vec2, ppp: f32) -> Pos2 {
    let snap = |v: f32| (v * ppp).round() / ppp;
    let min = center - size / 2.0;
    pos2(snap(min.x), snap(min.y)) + size / 2.0
}

fn tile_mesh(texture: egui::TextureId, corners: [Pos2; 4]) -> Mesh {
    let mut mesh = Mesh::with_texture(texture);
    for (pos, uv) in corners.into_iter().zip(TILE_UV) {
        mesh.vertices.push(Vertex {
            pos,
            uv,
            color: Color32::WHITE,
        });
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    mesh
}

fn spinner(ui: &mut Ui, center: Pos2, size: f32) {
    ui.put(
        Rect::from_center_size(center, Vec2::splat(size)),
        Spinner::new().size(size),
    );
}

/// What shows when no image is: nothing opened, loading, or a failure.
fn empty_state(ui: &mut Ui, rect: Rect, status: &LoadStatus) -> Option<Command> {
    let center = rect.center();
    match status {
        LoadStatus::Loading => spinner(ui, center, 32.0),
        LoadStatus::Failed(message) => message_text(ui, center, message, theme::error()),
        LoadStatus::Empty | LoadStatus::Ready => return open_prompt(ui, center),
    }
    None
}

fn message_text(ui: &Ui, center: Pos2, text: &str, color: Color32) {
    let font = FontId::proportional(15.0);
    let galley = ui.painter().layout(
        text.to_owned(),
        font,
        color,
        (ui.available_width() * 0.8).max(120.0),
    );
    ui.painter()
        .galley(center - galley.size() / 2.0, galley, color);
}

fn open_prompt(ui: &mut Ui, center: Pos2) -> Option<Command> {
    ui.painter().text(
        center - vec2(0.0, 28.0),
        Align2::CENTER_CENTER,
        t("app.open_prompt"),
        FontId::proportional(16.0),
        theme::dim(),
    );
    let button = ui.put(
        Rect::from_center_size(center + vec2(0.0, 12.0), vec2(120.0, 28.0)),
        Button::new(t("cmd.open")),
    );
    button.clicked().then_some(Command::Open)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn animation_advances_by_frame_delays() {
        let delays = [MS(100), MS(100), MS(100)];
        assert_eq!(advance(0, MS(50), &delays), (0, MS(50)));
        assert_eq!(advance(0, MS(100), &delays), (1, MS(0)));
        assert_eq!(advance(0, MS(250), &delays), (2, MS(50)));
        assert_eq!(advance(2, MS(150), &delays), (0, MS(50)));
    }

    #[test]
    fn animation_wraps_after_a_long_pause() {
        let delays = [MS(100), MS(200)];
        let (frame, into) = advance(0, Duration::from_secs(3600) + MS(120), &delays);
        // 3600 s is a multiple of the 300 ms loop.
        assert_eq!((frame, into), (1, MS(20)));
    }

    #[test]
    fn zero_delays_still_make_progress() {
        let delays = [MS(0), MS(0)];
        let (frame, into) = advance(0, MS(30), &delays);
        assert_eq!(frame, 1);
        assert_eq!(into, MS(10));
    }

    #[test]
    fn snapping_puts_the_top_left_on_a_pixel() {
        let c = snapped_center(pos2(100.3, 50.6), vec2(40.0, 20.0), 2.0);
        let min = c - vec2(20.0, 10.0);
        assert_eq!(min, pos2(80.5, 40.5));
        assert_eq!(
            snapped_center(pos2(100.0, 50.0), vec2(40.0, 20.0), 1.0),
            pos2(100.0, 50.0)
        );
    }

    #[test]
    fn tile_meshes_have_two_triangles() {
        let corners = [
            pos2(0.0, 0.0),
            pos2(1.0, 0.0),
            pos2(1.0, 1.0),
            pos2(0.0, 1.0),
        ];
        let mesh = tile_mesh(egui::TextureId::default(), corners);
        assert_eq!(mesh.vertices.len(), 4);
        assert_eq!(mesh.indices, [0, 1, 2, 0, 2, 3]);
        assert_eq!(mesh.vertices[2].uv, pos2(1.0, 1.0));
    }

    #[test]
    fn set_scale_returns_to_fit_when_zooming_out_to_it() {
        let mut canvas = Canvas::new();
        canvas.fit = 0.5;
        canvas.scale = 2.0;
        canvas.zoom = Zoom::Free(2.0);
        canvas.set_scale(0.4, Vec2::ZERO);
        assert_eq!(canvas.zoom, Zoom::Fit);
        canvas.set_scale(3.0, Vec2::ZERO);
        assert_eq!(canvas.zoom, Zoom::Free(3.0));
    }

    #[test]
    fn actual_size_and_percent() {
        let mut canvas = Canvas::new();
        canvas.zoom_actual();
        assert_eq!(canvas.zoom, Zoom::Free(1.0));
        assert_eq!(canvas.percent(), 100);
    }
}
