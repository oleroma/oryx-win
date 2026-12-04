//! The grid's helpers: what's inside the frame, regridding, and sampling the liquid.

use super::*;

pub(super) fn inside(polygon: &[(f32, f32)], p: (f32, f32)) -> bool {
    let mut inside = false;
    let mut j = polygon.len().wrapping_sub(1);
    for i in 0..polygon.len() {
        let (a, b) = (polygon[i], polygon[j]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// What share of the light solid water stops (swipely's `SOLID_SHARE`).
pub(super) fn solid_share() -> f32 {
    1.0 - (-SOLID).exp()
}

impl Regrid {
    /// Where the new grid's spot `(x, y)` (cells) was on the old grid: the same spot on screen.
    pub(super) fn to_old(self, x: f32, y: f32) -> (f32, f32) {
        ((x * self.cell + self.at.0 - self.was.0) / self.old, (y * self.cell + self.at.1 - self.was.1) / self.old)
    }

    /// Where the old grid's spot `p` (cells) is on the new grid.
    pub(super) fn to_new(self, p: (f32, f32)) -> (f32, f32) {
        ((p.0 * self.old + self.was.0 - self.at.0) / self.cell, (p.1 * self.old + self.was.1 - self.at.1) / self.cell)
    }

    /// Whether the old grid's spot `p` (cells) is on it.
    pub(super) fn on_old(&self, p: (f32, f32)) -> bool {
        p.0 >= 0.0 && p.1 >= 0.0 && p.0 < self.ow as f32 && p.1 < self.oh as f32
    }
}

/// What piles past the deepest the liquid gets runs on in, toward the middle of the `w` by `h`
/// grid, until none is over; then every cell is kept to the deepest.
pub(super) fn spill_over(depth: &mut [f32], w: usize, h: usize) {
    for _ in 0..w.max(h) {
        let mut over = false;
        for i in 0..w * h {
            let extra = depth[i] - DEEPEST;
            if extra <= 0.0 {
                continue;
            }
            over = true;
            let j = toward_middle(i, w, h);
            if j == i {
                continue;
            }
            depth[i] = DEEPEST;
            depth[j] += extra;
        }
        if !over {
            break;
        }
    }
    for d in depth {
        *d = d.min(DEEPEST);
    }
}

/// The cell beside cell `i` of a `w` by `h` grid that is one step nearer its middle, across or
/// down, whichever way is further off; `i` itself where the grid ends.
pub(super) fn toward_middle(i: usize, w: usize, h: usize) -> usize {
    let (x, y) = (i % w, i / w);
    let (dx, dy) = ((w as f32 / 2.0 - x as f32), (h as f32 / 2.0 - y as f32));
    let step = |d: f32, at: usize, last: usize| if d > 0.0 { (at + 1).min(last) } else { at.saturating_sub(1) };
    if dx.abs() * h as f32 >= dy.abs() * w as f32 { y * w + step(dx, x, w - 1) } else { step(dy, y, h - 1) * w + x }
}

pub(super) fn dye_of(colour: [f32; 3], alpha: f32) -> [f32; 4] {
    let q = -(1.0 - alpha.clamp(0.0, 1.0) * solid_share()).ln();
    let absorb = |c: f32| -c.clamp(0.0, 1.0).powf(2.2).max(DARKEST).ln();
    [q * absorb(colour[0]), q * absorb(colour[1]), q * absorb(colour[2]), q]
}

/// `values` at `x`, `y` (cell centres at whole numbers), blended, held inside the grid.
pub(super) fn sample(values: &[f32], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (gx, gy) = (x as usize, y as usize);
    let (nx, ny) = ((gx + 1).min(w - 1), (gy + 1).min(h - 1));
    let (tx, ty) = (x - gx as f32, y - gy as f32);
    let at = |x: usize, y: usize| values[y * w + x];
    let top = at(gx, gy) + (at(nx, gy) - at(gx, gy)) * tx;
    let bottom = at(gx, ny) + (at(nx, ny) - at(gx, ny)) * tx;
    top + (bottom - top) * ty
}

/// The same for one part `c` of the dye.
pub(super) fn sample_dye(values: &[[f32; 4]], c: usize, w: usize, h: usize, x: f32, y: f32) -> f32 {
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (gx, gy) = (x as usize, y as usize);
    let (nx, ny) = ((gx + 1).min(w - 1), (gy + 1).min(h - 1));
    let (tx, ty) = (x - gx as f32, y - gy as f32);
    let at = |x: usize, y: usize| values[y * w + x][c];
    let top = at(gx, gy) + (at(nx, gy) - at(gx, gy)) * tx;
    let bottom = at(gx, ny) + (at(nx, ny) - at(gx, ny)) * tx;
    top + (bottom - top) * ty
}
