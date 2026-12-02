//! Big pictures split into tiles, so a change redraws only the tiles it touches.
//!
//! The frame's shape changes every frame while the tab sways on the liquid, and every picture
//! drawn from that shape (the frame's fill, the shade under the deck, the distance field the
//! liquid and its light read) used to be drawn again whole: at a maximized window, a few
//! million pixels a frame for a tab a few dozen pixels wide. Cut into tiles, each tile is kept
//! by a key made of only what its pixels depend on: the edges near it, in its own coordinates,
//! and whether its corner is inside the shape. A tile the change doesn't reach keeps its key,
//! and is neither drawn nor sent to the graphics card again.
//!
//! The pixels a tile draws are the ones the whole picture had there: every picture tiled here
//! is worked out pixel by pixel from the distance to the shape's edge (at most a `reach` away)
//! and whether the pixel is inside it.

use crate::raster;
use crate::shape::Point;
use std::hash::{Hash, Hasher};

/// A tile's side, in pixels.
pub const TILE: u32 = 256;

/// A box of pixels in a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// The tiles of a `width` by `height` picture, `tile_w` by `tile_h` (smaller along its right
/// and bottom edges), row by row.
pub fn grid(width: u32, height: u32, (tile_w, tile_h): (u32, u32)) -> Vec<Rect> {
    let (tile_w, tile_h) = (tile_w.max(1), tile_h.max(1));
    let mut tiles = Vec::new();
    for y in (0..height).step_by(tile_h as usize) {
        for x in (0..width).step_by(tile_w as usize) {
            tiles.push(Rect { x, y, w: tile_w.min(width - x), h: tile_h.min(height - y) });
        }
    }
    tiles
}

/// `polygon` moved so `(x, y)` is its origin.
pub fn local(polygon: &[Point], (x, y): (f32, f32)) -> Vec<Point> {
    polygon.iter().map(|&(px, py)| (px - x, py - y)).collect()
}

/// Whether the point is inside `polygon`, by the rule `raster::signed_field` uses: the edges
/// its row's centre line crosses at or left of it, odd inside.
fn inside(polygon: &[Point], (x, y): Point) -> bool {
    let n = polygon.len();
    let mut crossings = 0;
    for i in 0..n {
        let (a, b) = (polygon[i], polygon[(i + 1) % n]);
        if (a.1 <= y) != (b.1 <= y) && a.0 + (b.0 - a.0) * (y - a.1) / (b.1 - a.1) <= x {
            crossings += 1;
        }
    }
    crossings % 2 == 1
}

/// Hashes what in `polygon` the pixels of `tile` depend on, for a picture that reads its edges
/// at most `margin` pixels from the tile: those edges, from the tile's top left, and whether
/// the tile's first pixel is inside. Inside or out only changes across an edge, and the
/// edges inside the tile are among those hashed, so that one pixel settles every other's.
pub fn hash_shape(hasher: &mut impl Hasher, polygon: &[Point], tile: Rect, margin: f32) {
    let (left, top) = (tile.x as f32 - margin, tile.y as f32 - margin);
    let (right, bottom) = ((tile.x + tile.w) as f32 + margin, (tile.y + tile.h) as f32 + margin);
    let (ox, oy) = (tile.x as f32, tile.y as f32);
    let n = polygon.len();
    let mut near = 0u32;
    for i in 0..n {
        let (a, b) = (polygon[i], polygon[(i + 1) % n]);
        // Only the stretch of the edge in reach: a long straight side whose far end moves (the
        // top edge as the tab slides along it) reads the same to the tiles it passes.
        let Some((a, b)) = clip((a, b), (left, top, right, bottom)) else { continue };
        near += 1;
        ((a.0 - ox).to_bits(), (a.1 - oy).to_bits(), (b.0 - ox).to_bits(), (b.1 - oy).to_bits()).hash(hasher);
    }
    near.hash(hasher);
    inside(polygon, (ox + 0.5, oy + 0.5)).hash(hasher);
}

/// The part of the segment from `a` to `b` inside the box (`left`, `top`, `right`, `bottom`),
/// if any (Liang and Barsky's clip).
fn clip((a, b): (Point, Point), (left, top, right, bottom): (f32, f32, f32, f32)) -> Option<(Point, Point)> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    // Where along it the box starts and ends, and which side cuts it there: (axis, at), so the
    // cut end lies exactly on that side, however long the rest of the edge is.
    let (mut from, mut to) = ((0.0f32, None), (1.0f32, None));
    for (p, q, side) in [
        (-dx, a.0 - left, (0, left)),
        (dx, right - a.0, (0, right)),
        (-dy, a.1 - top, (1, top)),
        (dy, bottom - a.1, (1, bottom)),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                if t > from.0 {
                    from = (t, Some(side));
                }
            } else if t < to.0 {
                to = (t, Some(side));
            }
        }
    }
    if from.0 > to.0 {
        return None;
    }
    let at = |(t, side): (f32, Option<(usize, f32)>), end: Point| match side {
        None => end,
        Some((0, x)) => (x, if dy == 0.0 { a.1 } else { a.1 + dy * t }),
        Some((_, y)) => (if dx == 0.0 { a.0 } else { a.0 + dx * t }, y),
    };
    Some((at(from, a), at(to, b)))
}

/// One tile of a shape's signed distance field and its smoothed depths (as
/// `raster::signed_field` with `reach`, then `raster::smooth_depths` with `rounding`, over the
/// whole `width` by `height` picture would give there). The smoothing reads `2 × rounding`
/// pixels round each pixel, so the tile is worked out over that much more, cut at the
/// picture's edges as the whole picture is.
pub fn field_tile(polygon: &[Point], (width, height): (u32, u32), tile: Rect, reach: f32, rounding: u32) -> Fields {
    let grow = 2 * rounding;
    let (x0, y0) = (tile.x.saturating_sub(grow), tile.y.saturating_sub(grow));
    let (x1, y1) = ((tile.x + tile.w + grow).min(width), (tile.y + tile.h + grow).min(height));
    let (w, h) = (x1 - x0, y1 - y0);
    let placed = local(polygon, (x0 as f32, y0 as f32));
    let field = raster::signed_field(&placed, w, h, reach);
    let depths = raster::smooth_depths(&field, w, h, rounding);
    let crop = |all: &[f32]| {
        let mut out = Vec::with_capacity((tile.w * tile.h) as usize);
        for y in tile.y..tile.y + tile.h {
            let from = ((y - y0) * w + (tile.x - x0)) as usize;
            out.extend_from_slice(&all[from..from + tile.w as usize]);
        }
        out
    };
    Fields { field: crop(&field), depths: crop(&depths) }
}

/// How far from a tile a field tile reads the shape's edges (see `field_tile`).
pub fn field_margin(reach: f32, rounding: u32) -> f32 {
    reach + 2.0 * rounding as f32 + 1.0
}

/// A field tile's key: all its pixels depend on.
pub fn field_key(polygon: &[Point], (width, height): (u32, u32), tile: Rect, reach: f32, rounding: u32) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    "field tile".hash(&mut hasher);
    (tile.w, tile.h, reach.to_bits(), rounding).hash(&mut hasher);
    // How far the smoothing's room runs before the picture's edges cut it.
    let grow = 2 * rounding;
    (tile.x.min(grow), tile.y.min(grow)).hash(&mut hasher);
    ((width - tile.x - tile.w).min(grow), (height - tile.y - tile.h).min(grow)).hash(&mut hasher);
    hash_shape(&mut hasher, polygon, tile, field_margin(reach, rounding));
    hasher.finish()
}

/// A field tile (see `field_tile`).
#[derive(Clone, Debug, PartialEq)]
pub struct Fields {
    pub field: Vec<f32>,
    pub depths: Vec<f32>,
}

/// Puts `tile`'s values into `all`, a whole picture `width` wide.
pub fn place(all: &mut [f32], width: u32, tile: Rect, values: &[f32]) {
    for row in 0..tile.h {
        let to = ((tile.y + row) * width + tile.x) as usize;
        let from = (row * tile.w) as usize;
        all[to..to + tile.w as usize].copy_from_slice(&values[from..from + tile.w as usize]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raster::{Rgba, panel, smooth_depths, top_shade};
    use crate::shape::inset_tab_frame;

    /// A frame with a tab, as the launcher's, `width` by `height` pixels.
    fn frame(width: f32, height: f32, tab_left: f32) -> Vec<Point> {
        inset_tab_frame(width, (40.0, height - 6.0), Some((tab_left, tab_left + 90.0, 8.0)), (14.0, 18.0), 16.0, 4.0)
    }

    fn key_of(polygon: &[Point], tile: Rect, margin: f32) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        hash_shape(&mut hasher, polygon, tile, margin);
        hasher.finish()
    }

    #[test]
    fn the_grid_covers_the_picture_once() {
        let tiles = grid(600, 300, (TILE, TILE));
        assert_eq!(tiles.len(), 6);
        let area: u32 = tiles.iter().map(|t| t.w * t.h).sum();
        assert_eq!(area, 600 * 300);
        assert_eq!(tiles[2], Rect { x: 512, y: 0, w: 88, h: 256 });
        assert_eq!(tiles[5], Rect { x: 512, y: 256, w: 88, h: 44 });
    }

    #[test]
    fn tiled_panels_draw_the_whole_panel() {
        let (w, h) = (700u32, 420u32);
        let polygon = frame(w as f32, h as f32, 300.3);
        let fill = Rgba { r: 0.2, g: 0.3, b: 0.4, a: 1.0 };
        let border = Rgba { r: 0.9, g: 0.9, b: 0.9, a: 0.7 };
        let whole = panel(&polygon, w, h, 2.0, fill, border);
        let mut differ = 0;
        for tile in grid(w, h, (TILE, TILE)) {
            let part = panel(&local(&polygon, (tile.x as f32, tile.y as f32)), tile.w, tile.h, 2.0, fill, border);
            for y in 0..tile.h {
                for x in 0..tile.w {
                    let a = &part.bgra[((y * tile.w + x) * 4) as usize..][..4];
                    let b = &whole.bgra[(((tile.y + y) * w + tile.x + x) * 4) as usize..][..4];
                    differ += a.iter().zip(b).filter(|(a, b)| a.abs_diff(**b) > 1).count();
                }
            }
        }
        assert_eq!(differ, 0);
    }

    #[test]
    fn tiled_fields_match_the_whole_field() {
        let (w, h) = (640u32, 400u32);
        let polygon = frame(w as f32, h as f32, 200.7);
        let (reach, rounding) = (120.0, 9);
        let field = raster::signed_field(&polygon, w, h, reach);
        let depths = smooth_depths(&field, w, h, rounding);
        let (mut f, mut d) = (vec![0.0; (w * h) as usize], vec![0.0; (w * h) as usize]);
        for tile in grid(w, h, (TILE, TILE)) {
            let made = field_tile(&polygon, (w, h), tile, reach, rounding);
            place(&mut f, w, tile, &made.field);
            place(&mut d, w, tile, &made.depths);
        }
        let worst = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(worst(&f, &field) < 1e-3, "field off by {}", worst(&f, &field));
        assert!(worst(&d, &depths) < 1e-2, "depths off by {}", worst(&d, &depths));
    }

    #[test]
    fn moving_the_tab_changes_only_the_tiles_near_it() {
        let (w, h) = (2372u32, 959u32);
        let (reach, rounding) = (60.0, 9);
        let before = frame(w as f32, h as f32, 1200.0);
        let after = frame(w as f32, h as f32, 1200.4);
        let tiles = grid(w, h, (TILE, TILE));
        let changed: Vec<Rect> = tiles
            .iter()
            .copied()
            .filter(|&t| {
                field_key(&before, (w, h), t, reach, rounding) != field_key(&after, (w, h), t, reach, rounding)
            })
            .collect();
        assert!(!changed.is_empty());
        assert!(changed.len() <= 6, "{} of {} tiles changed: {changed:?}", changed.len(), tiles.len());
        assert!(changed.iter().all(|t| t.y == 0 && t.x + t.w + 100 >= 1200 && t.x <= 1290 + 100), "{changed:?}");
    }

    #[test]
    fn a_tile_with_no_edge_near_still_knows_inside_from_out() {
        // A square hole's middle and a solid square's middle: no edge near either.
        let big = |s: f32| vec![(0.0, 0.0), (s, 0.0), (s, s), (0.0, s)];
        let tile = Rect { x: 512, y: 512, w: 256, h: 256 };
        let filled = big(1280.0);
        let shifted: Vec<Point> = big(1280.0).into_iter().map(|(x, y)| (x + 2000.0, y)).collect();
        assert_ne!(key_of(&filled, tile, 10.0), key_of(&shifted, tile, 10.0));
    }

    #[test]
    fn a_top_shade_in_column_strips_is_the_whole_shade() {
        let (w, h) = (700u32, 300u32);
        let polygon = frame(w as f32, h as f32, 150.0);
        let color = Rgba { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
        let (depth, from) = (18.0, Some(40.0));
        let whole = top_shade(&polygon, w, h, (depth, from), 0.8, color);
        for tile in grid(w, h, (TILE, h)) {
            let part = top_shade(&local(&polygon, (tile.x as f32, 0.0)), tile.w, h, (depth, from), 0.8, color);
            for y in 0..h {
                let a = &part.bgra[(y * tile.w * 4) as usize..][..(tile.w * 4) as usize];
                let b = &whole.bgra[((y * w + tile.x) * 4) as usize..][..(tile.w * 4) as usize];
                assert!(a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 1), "row {y} of the strip at {}", tile.x);
            }
        }
    }
}
