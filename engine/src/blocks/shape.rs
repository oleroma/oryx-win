//! 🟦 Shapes: signed distances (radii from the middle, below 0 inside) that say where stuff can be.
//! [`Shape`] is a simple one for recipes; [`DotShape`] is swipely's dot (head, lobes, icon mask and
//! round-cone parts), moved as is from `fluid.rs` so its numbers don't move. A [`Domain`] (any outline)
//! is in `grid.rs`.

#![allow(clippy::too_many_arguments)]

use crate::blocks::grid::Domain;
use crate::blocks::push::rim::lobes_at;
use crate::jm::{self, coerce};

/// The most parts (round cones) a dot has.
pub const PARTS: usize = 8;
/// The icon mask's texels a side, and how many radii it spans each way.
pub const MASK_N: usize = 256;
pub const MASK_E: f32 = 2.0;

/// 🟦 A shape as a signed distance (radii, below 0 inside), from simple parts.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// A circle `r` radii across from the middle.
    Circle { r: f32 },
    /// A box `hx` by `hy` radii each way from the middle, its corners rounded by `round` radii.
    Box { hx: f32, hy: f32, round: f32 },
}

impl Shape {
    /// The signed distance at (`x`, `y`), radii from the middle.
    pub fn sd(&self, x: f32, y: f32) -> f32 {
        match *self {
            Shape::Circle { r } => (x * x + y * y).sqrt() - r,
            Shape::Box { hx, hy, round } => {
                let round = round.clamp(0.0, hx.min(hy));
                let qx = x.abs() - hx + round;
                let qy = y.abs() - hy + round;
                let out = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
                out + qx.max(qy).min(0.0) - round
            }
        }
    }

    /// How far it reaches each way from the middle, radii.
    pub fn half(&self) -> (f32, f32) {
        match *self {
            Shape::Circle { r } => (r, r),
            Shape::Box { hx, hy, .. } => (hx, hy),
        }
    }
}

/// A round cone's distance: from (`ax`, `ay`) `r1` wide to (`bx`, `by`) `r2` wide.
pub fn round_cone(px: f32, py: f32, ax: f32, ay: f32, r1: f32, bx: f32, by: f32, r2: f32) -> f32 {
    let bax = bx - ax;
    let bay = by - ay;
    let l2 = bax * bax + bay * bay;
    let rr = r1 - r2;
    if l2 < 1e-6 || l2 <= rr * rr {
        return if r1 >= r2 {
            jm::hypot(px - ax, py - ay) - r1
        } else {
            jm::hypot(px - bx, py - by) - r2
        };
    }
    let a2 = l2 - rr * rr;
    let il2 = 1.0 / l2;
    let pax = px - ax;
    let pay = py - ay;
    let yy = pax * bax + pay * bay;
    let z = yy - l2;
    let xvx = pax * l2 - bax * yy;
    let xvy = pay * l2 - bay * yy;
    let x2 = xvx * xvx + xvy * xvy;
    let y2 = yy * yy * l2;
    let z2 = z * z * l2;
    let k = jm::sign(rr) * rr * rr * x2;
    if jm::sign(z) * a2 * z2 > k {
        return jm::sqrt(x2 + z2) * il2 - r2;
    }
    if jm::sign(yy) * a2 * y2 < k {
        return jm::sqrt(x2 + y2) * il2 - r1;
    }
    (jm::sqrt(x2 * a2 * il2) + yy * rr) * il2 - r1
}

/// swipely's dot as a shape: its head (circle, rounded square, squircle or icon mask, squashed along
/// an angle, its rim bent by lobes) and up to [`PARTS`] round-cone parts, in radii from the head's
/// middle. It also keeps where the parts were last step, so a point inside a moving part can be carried
/// with it.
#[derive(Clone, Debug)]
pub struct DotShape {
    pub head_rim: [f32; 4],
    pub head_rimmed: bool,
    pub head_shape: i32,
    pub head_region: Option<std::sync::Arc<Vec<bool>>>,
    pub head_squash: f32,
    pub head_k: f32,
    pub head_cos: f32,
    pub head_sin: f32,
    /// The parts now and last step: (ax, ay, r1, bx, by, r2) each.
    pub pn: [f32; PARTS * 6],
    pub pp: [f32; PARTS * 6],
    pub part_count: usize,
    /// The parts last step, or 0 when their count changed (nothing is carried then).
    pub prev_count: usize,
    /// The last point found (by `part_move`: how far the part moved; by `keep`: where to put it).
    pub kx: f32,
    pub ky: f32,
}

impl Default for DotShape {
    fn default() -> Self {
        Self::new()
    }
}

impl DotShape {
    pub fn new() -> Self {
        DotShape {
            head_rim: [0.0; 4],
            head_rimmed: false,
            head_shape: 0,
            head_region: None,
            head_squash: 0.0,
            head_k: 1.0,
            head_cos: 1.0,
            head_sin: 0.0,
            pn: [0.0; PARTS * 6],
            pp: [0.0; PARTS * 6],
            part_count: 0,
            prev_count: 0,
            kx: 0.0,
            ky: 0.0,
        }
    }

    /// This step's head (`shape` 0 circle, 1 rounded square, 2 squircle, 3 the icon mask `region`),
    /// squashed by `squash` along `angle`, and its `n` parts (pixels, as `(ax, ay, r1, bx, by, r2)`),
    /// made radii from the head's middle (`cx`, `cy`, `r` pixels a radius).
    pub fn set(
        &mut self,
        shape: i32,
        region: Option<std::sync::Arc<Vec<bool>>>,
        squash: f32,
        angle: f32,
        cx: f32,
        cy: f32,
        r: f32,
        parts: &[f32],
        n: usize,
    ) {
        self.head_shape = shape;
        self.head_region = if shape == 3 { region } else { None };
        self.head_squash = squash;
        self.head_k = if squash > 0.0 {
            1.0 + squash
        } else {
            1.0 / (1.0 - squash)
        };
        self.head_cos = jm::cos(angle);
        self.head_sin = jm::sin(angle);
        let inv = 1.0 / jm::max(r, 1.0);
        self.prev_count = if n == self.part_count { n } else { 0 };
        self.pp = self.pn;
        self.part_count = n;
        for k in 0..n {
            let o = k * 6;
            self.pn[o] = (parts[o] - cx) * inv;
            self.pn[o + 1] = (parts[o + 1] - cy) * inv;
            self.pn[o + 2] = parts[o + 2] * inv;
            self.pn[o + 3] = (parts[o + 3] - cx) * inv;
            self.pn[o + 4] = (parts[o + 4] - cy) * inv;
            self.pn[o + 5] = parts[o + 5] * inv;
        }
    }

    pub fn part_move(&mut self, domain: Option<&Domain>, x: f32, y: f32) -> bool {
        if self.prev_count == 0 || self.in_head(domain, x, y, 0.0) {
            return false;
        }
        let pn = &self.pn;
        let mut best = 0f32;
        let mut found: i32 = -1;
        let mut bt = 0f32;
        for k in 0..self.part_count {
            let o = k * 6;
            let dx = pn[o + 3] - pn[o];
            let dy = pn[o + 4] - pn[o + 1];
            let l2 = dx * dx + dy * dy;
            let t = if l2 < 1e-6 {
                0.0
            } else {
                coerce(((x - pn[o]) * dx + (y - pn[o + 1]) * dy) / l2, 0.0, 1.0)
            };
            let d = round_cone(
                x,
                y,
                pn[o],
                pn[o + 1],
                pn[o + 2],
                pn[o + 3],
                pn[o + 4],
                pn[o + 5],
            );
            if d < best {
                best = d;
                found = k as i32;
                bt = t;
            }
        }
        if found < 0 {
            return false;
        }
        let o = found as usize * 6;
        let pp = &self.pp;
        let mx = (pn[o] - pp[o]) * (1.0 - bt) + (pn[o + 3] - pp[o + 3]) * bt;
        let my = (pn[o + 1] - pp[o + 1]) * (1.0 - bt) + (pn[o + 4] - pp[o + 4]) * bt;
        if jm::hypot(mx, my) > 1.5 {
            return false;
        }
        self.kx = mx;
        self.ky = my;
        true
    }

    pub fn inside(&self, domain: Option<&Domain>, x: f32, y: f32, m: f32) -> bool {
        if self.in_head(domain, x, y, m) {
            return true;
        }
        self.parts_sd(x, y) < -m
    }

    pub fn in_head(&self, domain: Option<&Domain>, x: f32, y: f32, m: f32) -> bool {
        if let Some(d) = domain {
            return d.at(x, y) < -m;
        }
        let mut dx0 = x;
        let mut dy0 = y;
        if self.head_squash != 0.0 {
            let rx = (self.head_cos * x + self.head_sin * y) / self.head_k;
            let ry = (-self.head_sin * x + self.head_cos * y) * self.head_k;
            dx0 = self.head_cos * rx - self.head_sin * ry;
            dy0 = self.head_sin * rx + self.head_cos * ry;
        }
        let mut g = 1.0 / jm::max(1.0 - m, 0.05);
        if self.head_rimmed {
            let l2 = dx0 * dx0 + dy0 * dy0;
            if l2 > 1e-8 {
                let il = 1.0 / jm::sqrt(l2);
                g /= jm::max(1.0 + lobes_at(dx0 * il, dy0 * il, &self.head_rim), 0.2);
            }
        }
        dx0 *= g;
        dy0 *= g;
        if let Some(rg) = &self.head_region {
            let mn = MASK_N as f32;
            let k = mn / (2.0 * MASK_E);
            let mi = (dx0 * k + mn / 2.0) as i32;
            let mj = (dy0 * k + mn / 2.0) as i32;
            let n = MASK_N as i32;
            return (0..n).contains(&mi) && (0..n).contains(&mj) && rg[(mj * n + mi) as usize];
        }
        match self.head_shape {
            1 => {
                let qx = dx0.abs() - 0.4;
                let qy = dy0.abs() - 0.4;
                jm::hypot(jm::max(qx, 0.0), jm::max(qy, 0.0)) + jm::min(jm::max(qx, qy), 0.0) < 0.6
            }
            2 => dx0 * dx0 * dx0 * dx0 + dy0 * dy0 * dy0 * dy0 < 1.0,
            _ => jm::hypot(dx0, dy0) < 1.0,
        }
    }

    pub fn parts_sd(&self, x: f32, y: f32) -> f32 {
        let mut d = 1e5f32;
        let pn = &self.pn;
        for k in 0..self.part_count {
            let o = k * 6;
            d = jm::min(
                d,
                round_cone(
                    x,
                    y,
                    pn[o],
                    pn[o + 1],
                    pn[o + 2],
                    pn[o + 3],
                    pn[o + 4],
                    pn[o + 5],
                ),
            );
        }
        d
    }

    pub fn keep(
        &mut self,
        domain: Option<&Domain>,
        bounced: &mut f32,
        ox: f32,
        oy: f32,
        nx: f32,
        ny: f32,
        m: f32,
    ) -> bool {
        *bounced = 0.0;
        if self.inside(domain, nx, ny, m) {
            self.kx = nx;
            self.ky = ny;
            return true;
        }
        if self.inside(domain, ox, oy, m) {
            if self.inside(domain, nx, oy, m) {
                self.kx = nx;
                self.ky = oy;
                *bounced = (ny - oy).abs();
            } else if self.inside(domain, ox, ny, m) {
                self.kx = ox;
                self.ky = ny;
                *bounced = (nx - ox).abs();
            } else {
                self.kx = ox;
                self.ky = oy;
                *bounced = jm::hypot(nx - ox, ny - oy);
            }
            return true;
        }
        let mut x = nx;
        let mut y = ny;
        if let Some(dm) = domain {
            // Back in along the shape's own slope.
            for _ in 0..8 {
                let d = dm.at(x, y);
                let e = 0.02;
                let gx = dm.at(x + e, y) - dm.at(x - e, y);
                let gy = dm.at(x, y + e) - dm.at(x, y - e);
                let gl = jm::hypot(gx, gy);
                if gl < 1e-6 {
                    break;
                }
                let step = d + m + 0.01;
                x -= gx / gl * step;
                y -= gy / gl * step;
                if self.inside(domain, x, y, m) {
                    self.kx = x;
                    self.ky = y;
                    return true;
                }
            }
            return false;
        }
        for _ in 0..4 {
            let d = self.parts_sd(x, y);
            let hd = jm::hypot(x, y);
            if d < hd - 0.9 {
                let e = 0.02;
                let gx = self.parts_sd(x + e, y) - self.parts_sd(x - e, y);
                let gy = self.parts_sd(x, y + e) - self.parts_sd(x, y - e);
                let gl = jm::hypot(gx, gy);
                if gl < 1e-6 {
                    break;
                }
                let step = d + m + 0.01;
                x -= gx / gl * step;
                y -= gy / gl * step;
            } else {
                if hd < 1e-4 {
                    break;
                }
                let step = jm::min(0.2, hd);
                x -= x / hd * step;
                y -= y / hd * step;
            }
            if self.inside(domain, x, y, m) {
                self.kx = x;
                self.ky = y;
                return true;
            }
        }
        for _ in 0..48 {
            let hd = jm::hypot(x, y);
            if hd < 1e-4 {
                break;
            }
            let step = jm::min(0.15, hd);
            x -= x / hd * step;
            y -= y / hd * step;
            if self.inside(domain, x, y, m) {
                self.kx = x;
                self.ky = y;
                return true;
            }
        }
        false
    }
}
