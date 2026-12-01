//! 🟦 Shapes: the baseplate every other block sits on (see `engine/BLOCKS.md`).
//!
//! A [`Grid`] is square cells laid over a shape, with a wall cell round the edge and a mask of the
//! cells that are walls (`solid`). A [`Domain`] is any closed outline, as a signed distance.
//! Moved as is from `fluid.rs`: same maths, same order, so swipely's numbers don't move.

use crate::jm::{self, coerce, coerce_i};

/// The dot's cells across at Liquid detail 40: the reference the other sizes are measured against.
pub const CELLS: usize = 40;

/// Cells over a shape. Columns `1..=nx` and rows `1..=ny` are the shape's; column 0 and `nx + 1`, row 0
/// and `ny + 1` are walls. Row `j` starts at `j * w`.
#[derive(Clone, Debug)]
pub struct Grid {
    /// The dot's grid reaches `r` radii each way (`rx` = `ry` = `r`); a [`Domain`]'s grid reaches
    /// `rx` and `ry`, and `r` is then its cells' size as the dot's grid would have them at rest.
    pub r: f32,
    pub rx: f32,
    pub ry: f32,
    /// The cells setting, the cells across and down, and the rows' stride and count (cells + 2).
    pub n: usize,
    pub nx: usize,
    pub ny: usize,
    pub w: usize,
    pub wy: usize,
    /// One cell's size, radii.
    pub h: f32,
    /// The cells that are walls (outside the shape).
    pub solid: Vec<bool>,
}

impl Grid {
    /// `n` cells each way over `r` radii each way, every cell open, room for `cells` cells.
    pub fn square(r: f32, n: usize, cells: usize) -> Grid {
        Grid {
            r,
            rx: r,
            ry: r,
            n,
            nx: n,
            ny: n,
            w: n + 2,
            wy: n + 2,
            h: 2.0 * r / n as f32,
            solid: vec![false; cells],
        }
    }

    #[inline]
    pub fn ix(&self, i: usize, j: usize) -> usize {
        j * self.w + i
    }

    /// A column's centre, radii from the middle.
    #[inline]
    pub fn at(&self, i: usize) -> f32 {
        (i as f32 - 0.5) * self.h - self.rx
    }

    /// A row's centre, radii from the middle.
    #[inline]
    pub fn at_y(&self, j: usize) -> f32 {
        (j as f32 - 0.5) * self.h - self.ry
    }

    /// Fills each wall cell of `f` with the mean of its open neighbours, so anything read across the
    /// wall (ink, heat) sees the liquid's own value there and not a hard edge.
    pub fn fill_walls(&self, f: &mut [f32]) {
        let (nx, ny, w, wy) = (self.nx, self.ny, self.w, self.wy);
        let solid = &self.solid;
        for j in 0..wy {
            for i in 0..w {
                let k = j * w + i;
                let edge = i == 0 || j == 0 || i == w - 1 || j == wy - 1;
                if !edge && !solid[k] {
                    continue;
                }
                let mut sum = 0f32;
                let mut cnt = 0i32;
                if i > 0 && !solid[k - 1] && i >= 2 {
                    sum += f[k - 1];
                    cnt += 1;
                }
                if i < w - 1 && !solid[k + 1] && i < nx {
                    sum += f[k + 1];
                    cnt += 1;
                }
                if j > 0 && !solid[k - w] && j >= 2 {
                    sum += f[k - w];
                    cnt += 1;
                }
                if j < wy - 1 && !solid[k + w] && j < ny {
                    sum += f[k + w];
                    cnt += 1;
                }
                if cnt > 0 {
                    f[k] = sum / cnt as f32;
                }
            }
        }
    }

    /// The cells along one axis within 3 `s` of `c` (radii): across, or down when `down`.
    pub fn near_range(&self, c: f32, s: f32, down: bool) -> std::ops::RangeInclusive<usize> {
        let (n, r) = if down {
            (self.ny as i32, self.ry)
        } else {
            (self.nx as i32, self.rx)
        };
        let lo = coerce_i(jm::floor((c - 3.0 * s + r) / self.h + 0.5) as i32, 1, n);
        let hi = coerce_i(jm::ceil((c + 3.0 * s + r) / self.h + 0.5) as i32, 1, n);
        lo as usize..=hi as usize
    }
}

/// Bilinear `f` at grid position (`x`, `y`) on a grid `w` across.
#[inline]
pub fn sample(f: &[f32], w: usize, wy: usize, x: f32, y: f32) -> f32 {
    let i0 = coerce_i(x as i32, 0, w as i32 - 2) as usize;
    let j0 = coerce_i(y as i32, 0, wy as i32 - 2) as usize;
    let s = coerce(x - i0 as f32, 0.0, 1.0);
    let t = coerce(y - j0 as f32, 0.0, 1.0);
    (1.0 - s) * ((1.0 - t) * f[j0 * w + i0] + t * f[(j0 + 1) * w + i0])
        + s * ((1.0 - t) * f[j0 * w + i0 + 1] + t * f[(j0 + 1) * w + i0 + 1])
}

/// A shape for the liquid to fill in place of the dot (oryx-win's frame): its signed distance,
/// radii (negative inside), sampled on `cols` × `rows` points spread evenly over `half_x` and
/// `half_y` radii each way from the shape's middle, which is the input's (`cx`, `cy`). Not in
/// swipely: the dot's own shapes stay as they are, and give swipely's numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct Domain {
    pub half_x: f32,
    pub half_y: f32,
    pub cols: usize,
    pub rows: usize,
    pub sd: Vec<f32>,
}

impl Domain {
    /// The shape inside the closed polygon `points` (radii from its middle; any winding), its
    /// distance sampled every `step` radii or so.
    pub fn polygon(points: &[(f32, f32)], step: f32) -> Domain {
        let (mut hx, mut hy) = (0f32, 0f32);
        for &(x, y) in points {
            hx = hx.max(x.abs());
            hy = hy.max(y.abs());
        }
        let step = step.max(1e-3);
        let cols = ((2.0 * hx / step).ceil() as usize + 1).clamp(2, 4096);
        let rows = ((2.0 * hy / step).ceil() as usize + 1).clamp(2, 4096);
        let mut sd = vec![0f32; cols * rows];
        let n = points.len();
        for r in 0..rows {
            let y = -hy + 2.0 * hy * r as f32 / (rows - 1) as f32;
            for c in 0..cols {
                let x = -hx + 2.0 * hx * c as f32 / (cols - 1) as f32;
                let mut d2 = f32::MAX;
                let mut inside = false;
                for k in 0..n {
                    let (ax, ay) = points[k];
                    let (bx, by) = points[(k + 1) % n];
                    let (ex, ey) = (bx - ax, by - ay);
                    let (px, py) = (x - ax, y - ay);
                    let l2 = ex * ex + ey * ey;
                    let t = if l2 > 0.0 {
                        ((px * ex + py * ey) / l2).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let (qx, qy) = (px - ex * t, py - ey * t);
                    d2 = d2.min(qx * qx + qy * qy);
                    if (ay > y) != (by > y) && x < ax + (y - ay) * ex / ey {
                        inside = !inside;
                    }
                }
                let d = d2.sqrt();
                sd[r * cols + c] = if inside { -d } else { d };
            }
        }
        Domain {
            half_x: hx,
            half_y: hy,
            cols,
            rows,
            sd,
        }
    }

    /// The signed distance at (`x`, `y`), radii from the middle: bilinear between the samples,
    /// and past them the nearest edge sample's plus how far out it is.
    pub fn at(&self, x: f32, y: f32) -> f32 {
        let fx = (x + self.half_x) / (2.0 * self.half_x).max(1e-6) * (self.cols - 1) as f32;
        let fy = (y + self.half_y) / (2.0 * self.half_y).max(1e-6) * (self.rows - 1) as f32;
        let cx = fx.clamp(0.0, (self.cols - 1) as f32);
        let cy = fy.clamp(0.0, (self.rows - 1) as f32);
        let out = jm::hypot(
            (fx - cx) * 2.0 * self.half_x / (self.cols - 1) as f32,
            (fy - cy) * 2.0 * self.half_y / (self.rows - 1) as f32,
        );
        let i0 = (cx as usize).min(self.cols - 2);
        let j0 = (cy as usize).min(self.rows - 2);
        let (s, t) = (cx - i0 as f32, cy - j0 as f32);
        let q = |i: usize, j: usize| self.sd[j * self.cols + i];
        let d = (1.0 - s) * ((1.0 - t) * q(i0, j0) + t * q(i0, j0 + 1))
            + s * ((1.0 - t) * q(i0 + 1, j0) + t * q(i0 + 1, j0 + 1));
        d + out
    }
}
