//! Splits an image that exceeds the GPU's texture size into tiles, and places tiles on screen under a quarter-turn
//! rotation. Pure math; the canvas uploads one texture per tile.

use egui::{Pos2, Rect, Vec2, pos2, vec2};

/// A pixel rectangle of the source image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Evenly sized tiles, none wider or taller than `max_side`. An image within the limit is one tile.
pub fn grid(width: u32, height: u32, max_side: u32) -> Vec<Tile> {
    let max_side = max_side.max(1);
    let (cols, rows) = (
        width.div_ceil(max_side).max(1),
        height.div_ceil(max_side).max(1),
    );
    let edge = |i: u32, n: u32, total: u32| (u64::from(i) * u64::from(total) / u64::from(n)) as u32;
    let mut tiles = Vec::with_capacity((cols * rows) as usize);
    for row in 0..rows {
        let (y0, y1) = (edge(row, rows, height), edge(row + 1, rows, height));
        for col in 0..cols {
            let (x0, x1) = (edge(col, cols, width), edge(col + 1, cols, width));
            tiles.push(Tile {
                x: x0,
                y: y0,
                w: x1 - x0,
                h: y1 - y0,
            });
        }
    }
    tiles
}

impl Tile {
    /// The tile as fractions (0..1) of an image of `width` x `height`.
    pub fn fractions(&self, width: u32, height: u32) -> Rect {
        let (w, h) = (width.max(1) as f32, height.max(1) as f32);
        Rect::from_min_max(
            pos2(self.x as f32 / w, self.y as f32 / h),
            pos2((self.x + self.w) as f32 / w, (self.y + self.h) as f32 / h),
        )
    }
}

/// The RGBA bytes of `tile`, copied row by row out of an image `width` pixels wide.
pub fn crop(rgba: &[u8], width: u32, tile: &Tile) -> Vec<u8> {
    let stride = width as usize * 4;
    let row_len = tile.w as usize * 4;
    let mut out = Vec::with_capacity(row_len * tile.h as usize);
    for y in tile.y..tile.y + tile.h {
        let start = y as usize * stride + tile.x as usize * 4;
        out.extend_from_slice(&rgba[start..start + row_len]);
    }
    out
}

/// Screen corners (top-left, top-right, bottom-right, bottom-left of the *texture* tile) of `fractions` of an
/// unrotated image of `size` centered at `center`, turned clockwise by `quarter_turns`.
pub fn quad(center: Pos2, size: Vec2, fractions: Rect, quarter_turns: u32) -> [Pos2; 4] {
    let corner = |fx: f32, fy: f32| {
        let local = vec2((fx - 0.5) * size.x, (fy - 0.5) * size.y);
        let turned = match quarter_turns % 4 {
            0 => local,
            1 => vec2(-local.y, local.x),
            2 => vec2(-local.x, -local.y),
            _ => vec2(local.y, -local.x),
        };
        center + turned
    };
    [
        corner(fractions.min.x, fractions.min.y),
        corner(fractions.max.x, fractions.min.y),
        corner(fractions.max.x, fractions.max.y),
        corner(fractions.min.x, fractions.max.y),
    ]
}

/// The four texture coordinates matching the corners from [`quad`], within a texture holding exactly one tile.
pub const TILE_UV: [Pos2; 4] = [
    pos2(0.0, 0.0),
    pos2(1.0, 0.0),
    pos2(1.0, 1.0),
    pos2(0.0, 1.0),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_image_within_the_limit_is_one_tile() {
        let tiles = grid(800, 600, 2048);
        assert_eq!(
            tiles,
            [Tile {
                x: 0,
                y: 0,
                w: 800,
                h: 600
            }]
        );
    }

    #[test]
    fn tiles_cover_the_image_exactly_and_respect_the_limit() {
        let (w, h, max) = (10_001, 4_097, 2048);
        let tiles = grid(w, h, max);
        assert_eq!(tiles.len(), 5 * 3);
        let area: u64 = tiles.iter().map(|t| u64::from(t.w) * u64::from(t.h)).sum();
        assert_eq!(area, u64::from(w) * u64::from(h));
        assert!(
            tiles
                .iter()
                .all(|t| t.w <= max && t.h <= max && t.w > 0 && t.h > 0)
        );
        let last = tiles.last().unwrap();
        assert_eq!((last.x + last.w, last.y + last.h), (w, h));
    }

    #[test]
    fn tiles_do_not_overlap() {
        let tiles = grid(5000, 3000, 2048);
        for (i, a) in tiles.iter().enumerate() {
            for b in &tiles[i + 1..] {
                let apart =
                    a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
                assert!(apart, "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn fractions_span_the_unit_square_for_one_tile() {
        let t = grid(100, 50, 4096)[0];
        assert_eq!(
            t.fractions(100, 50),
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))
        );
        let half = Tile {
            x: 50,
            y: 0,
            w: 50,
            h: 50,
        };
        assert_eq!(half.fractions(100, 50).min, pos2(0.5, 0.0));
    }

    #[test]
    fn crop_copies_the_rows_of_the_tile() {
        let rgba: Vec<u8> = (0..4 * 3 * 4).map(|v| v as u8).collect();
        let tile = Tile {
            x: 1,
            y: 1,
            w: 2,
            h: 2,
        };
        let out = crop(&rgba, 4, &tile);
        assert_eq!(out.len(), 16);
        assert_eq!(&out[..8], &rgba[20..28]);
        assert_eq!(&out[8..], &rgba[36..44]);
    }

    #[test]
    fn unrotated_quad_is_the_tile_rect() {
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let q = quad(pos2(100.0, 100.0), vec2(40.0, 20.0), full, 0);
        assert_eq!(q[0], pos2(80.0, 90.0));
        assert_eq!(q[2], pos2(120.0, 110.0));
    }

    #[test]
    fn a_clockwise_quarter_turn_moves_the_top_left_to_the_top_right() {
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let q = quad(pos2(0.0, 0.0), vec2(40.0, 20.0), full, 1);
        assert_eq!(q[0], pos2(10.0, -20.0));
        assert_eq!(q[2], pos2(-10.0, 20.0));
        let half_turn = quad(pos2(0.0, 0.0), vec2(40.0, 20.0), full, 2);
        assert_eq!(half_turn[0], pos2(20.0, 10.0));
        let three = quad(pos2(0.0, 0.0), vec2(40.0, 20.0), full, 3);
        assert_eq!(three[0], pos2(-10.0, 20.0));
    }
}
