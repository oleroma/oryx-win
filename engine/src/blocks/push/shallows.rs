//! 🟥 Shallows: places where the floor rises under the liquid, as a sandbar does, so the water
//! over them is thin. The app draws what lies on the liquid (letters, icons, labels) into a
//! [`Floor`]: how much of each spot is covered, 0 to 1. Under it the floor rises to hold the
//! water at the depth asked for; the water it lifts runs off its top and piles round it (the total
//! is kept), and settles. A letter that appears pushes the water out of its place, so typing stirs
//! the liquid by itself. Thin water rubs on the floor (Drag), so the flow slows over the shallows
//! and curls round them.
//!
//! The water's depth is [`Depth`]'s: it needs Compressibility above 0 to move.

use crate::blocks::field::{Depth, Liquid};
use crate::blocks::grid::{sample, Grid};
use crate::blocks::shape::Shape;
use crate::jm::{self, coerce};

/// The thinnest the liquid gets ([`pile::heap`](super::pile::heap) keeps depth above it).
pub const THINNEST: f32 = 0.15;
/// How fast thin water rubs to a stop, a second, at Drag 1 over water a full depth thin
/// (thinner water rubs harder, as one over its depth).
pub const DRAG_RATE: f32 = 4.0;
/// How hard a shallow fully covered at Shallows 0 holds back the flow into it, a second (as a
/// wall: the flow there all but stops within a step).
pub const BLOCK_RATE: f32 = 400.0;
/// How far Softness 1 blurs a shallow's edge, radii.
pub const SOFT_R: f32 = 0.2;
/// The thinnest water a sparkle swims in, of the liquid's full depth: over a shallow thinner than
/// that it can't pass, and turns off the shallow's slope as off a wall.
pub const FLAKE_DEPTH: f32 = 0.7;

/// What lies on the liquid, as the app draws it: `cols` × `rows` spots of cover (0 open, 1 fully
/// covered), the first spot's corner at (`x0`, `y0`) radii from the shape's middle, each spot
/// `step` radii wide, rows downward.
#[derive(Clone, Debug, PartialEq)]
pub struct Floor {
    pub x0: f32,
    pub y0: f32,
    pub step: f32,
    pub cols: usize,
    pub rows: usize,
    pub cover: Vec<f32>,
}

impl Floor {
    /// Nothing covered.
    pub fn empty() -> Floor {
        Floor {
            x0: 0.0,
            y0: 0.0,
            step: 1.0,
            cols: 0,
            rows: 0,
            cover: Vec::new(),
        }
    }

    /// Running sums of the cover, one row and column of zeros first.
    fn running(&self) -> Vec<f32> {
        let w = self.cols + 1;
        let mut sat = vec![0f32; w * (self.rows + 1)];
        for r in 0..self.rows {
            let mut row = 0f32;
            for c in 0..self.cols {
                row += coerce(self.cover[r * self.cols + c], 0.0, 1.0);
                sat[(r + 1) * w + c + 1] = sat[r * w + c + 1] + row;
            }
        }
        sat
    }

    /// The running sum `sat` at (`x`, `y`) spots from the floor's corner, between its corners
    /// too: the cover is even across each spot, so its sum grows straight across one, both ways.
    fn sum_to(&self, sat: &[f32], x: f32, y: f32) -> f32 {
        let w = self.cols + 1;
        let x = coerce(x, 0.0, self.cols as f32);
        let y = coerce(y, 0.0, self.rows as f32);
        let (c, r) = (
            jm::min(x.floor(), (self.cols - 1) as f32) as usize,
            jm::min(y.floor(), (self.rows - 1) as f32) as usize,
        );
        let (fx, fy) = (x - c as f32, y - r as f32);
        let top = sat[r * w + c] * (1.0 - fx) + sat[r * w + c + 1] * fx;
        let bottom = sat[(r + 1) * w + c] * (1.0 - fx) + sat[(r + 1) * w + c + 1] * fx;
        top * (1.0 - fy) + bottom * fy
    }

    /// The mean cover over the box `half` radii each way round (`x`, `y`), radii: each spot
    /// counted by how much of it the box holds (past the floor's edge nothing is covered).
    /// (Until 2026-12-16 every spot the box touched counted whole, against the box's own size:
    /// a cell four spots wide summed five or six, so the cover read up to half again too much,
    /// reached full well inside an icon's soft edge, and by more in some cells than in others,
    /// as the grid fell across the spots: Swipely's lumpy edge round an icon.)
    fn mean(&self, sat: &[f32], x: f32, y: f32, half: f32) -> f32 {
        if self.cols == 0 || self.rows == 0 || half <= 0.0 {
            return 0.0;
        }
        let s = self.step.max(1e-6);
        let (x0, x1) = ((x - half - self.x0) / s, (x + half - self.x0) / s);
        let (y0, y1) = ((y - half - self.y0) / s, (y + half - self.y0) / s);
        let held = self.sum_to(sat, x1, y1) - self.sum_to(sat, x0, y1) - self.sum_to(sat, x1, y0)
            + self.sum_to(sat, x0, y0);
        coerce(held / ((x1 - x0) * (y1 - y0)), 0.0, 1.0)
    }
}

/// What lies on the liquid as shapes (a fast SDF), in place of a drawn [`Floor`]: each [`Shape`]
/// centred at (`x`, `y`) radii from the shape's middle. Each cell reads its cover straight from
/// the distance to the nearest shape, so the edges are exact at any grid size and there's no
/// image to draw.
/// The shapes join with a smooth min `blend` radii round (0 a hard min): close ones melt into
/// one shallow, as drops do.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    pub shapes: Vec<Placed>,
    pub blend: f32,
}

/// A [`Shape`] centred at (`x`, `y`), radii.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub x: f32,
    pub y: f32,
    pub shape: Shape,
}

impl Marks {
    /// The signed distance to the shapes at (`x`, `y`), radii (below 0 inside), joined by a
    /// smooth min `blend` round, looking only `reach` radii out (further is `reach`).
    pub fn sd(&self, x: f32, y: f32, reach: f32) -> f32 {
        let k = jm::max(self.blend, 0.0);
        let mut d = reach + k;
        for p in &self.shapes {
            let (hx, hy) = p.shape.half();
            if (x - p.x).abs() > hx + d + k || (y - p.y).abs() > hy + d + k {
                continue;
            }
            d = smooth_min(d, p.shape.sd(x - p.x, y - p.y), k);
        }
        jm::min(d, reach)
    }

    /// How much of a cell `size` radii across at (`x`, `y`) is covered, 0 to 1, its edge smoothed
    /// over `soft` radii more: the shapes' area over the cell, near enough.
    pub fn cover(&self, x: f32, y: f32, size: f32, soft: f32) -> f32 {
        let w = jm::max(size + 2.0 * soft, 1e-4);
        coerce(0.5 - self.sd(x, y, w) / w, 0.0, 1.0)
    }
}

/// The smooth min of `a` and `b`, `k` round (polynomial: within `k` of each other the two
/// blend, at most `k` / 4 under the min; 0 the plain min).
pub fn smooth_min(a: f32, b: f32, k: f32) -> f32 {
    if k <= 0.0 {
        return jm::min(a, b);
    }
    let h = jm::max(k - (a - b).abs(), 0.0) / k;
    jm::min(a, b) - h * h * k * 0.25
}

/// `old` (a cover on the grid `laid`: columns, rows, cell size, reach) read at each of `g`'s
/// cells by place, between its cells; none outside it or where there was none.
fn carried(old: &[f32], laid: (usize, usize, f32, f32, f32), g: &Grid) -> Vec<f32> {
    let (w, wy, h, rx, ry) = laid;
    let mut now = vec![0.0; g.w * g.wy];
    if old.len() != w * wy || w < 2 || wy < 2 || h <= 0.0 {
        return now;
    }
    for j in 1..=g.ny {
        for i in 1..=g.nx {
            let q = j * g.w + i;
            if g.solid[q] {
                continue;
            }
            // The old grid's column and row there ([`Grid::at`] backwards).
            let fx = (g.at(i) + rx) / h + 0.5;
            let fy = (g.at_y(j) + ry) / h + 0.5;
            if !(0.0..=(w - 1) as f32).contains(&fx) || !(0.0..=(wy - 1) as f32).contains(&fy) {
                continue;
            }
            let i0 = (fx as usize).min(w - 2);
            let j0 = (fy as usize).min(wy - 2);
            let (s, t) = (fx - i0 as f32, fy - j0 as f32);
            let at = |i: usize, j: usize| old[j * w + i];
            now[q] = (1.0 - s) * ((1.0 - t) * at(i0, j0) + t * at(i0, j0 + 1))
                + s * ((1.0 - t) * at(i0 + 1, j0) + t * at(i0 + 1, j0 + 1));
        }
    }
    now
}

/// The Shallows block's own state: the cover each cell is heading for and has now.
#[derive(Clone, Debug, Default)]
pub struct Shallows {
    /// The cover each cell is heading for, and what it has risen to.
    pub target: Vec<f32>,
    pub now: Vec<f32>,
    /// The floor and grid the target was made for, and the softness.
    floor: Option<std::sync::Arc<Floor>>,
    marks: Option<std::sync::Arc<Marks>>,
    made: (usize, usize, u32, u32, u32, u32),
    /// Whether anything is covered now or heading to be.
    pub on: bool,
    /// The first and last rows with any cover, one more each way (the pushers only look there).
    rows: (usize, usize),
    /// The depth asked for over the shallows this step (1 off).
    pub level: f32,
    /// Set by a liquid already running: a cover laid where there was none eases in from none
    /// (Rise time), and on a new grid the floor stays where it had risen (carried over by
    /// place). Unset, a new grid starts with its floor already risen.
    pub carry: bool,
    /// The grid `now` lies on: columns and rows (with walls), cell size and reach (radii).
    laid: (usize, usize, f32, f32, f32),
}

impl Shallows {
    /// Makes the target from `floor` on grid `g` when either changed (`soft` 0..1), and lets
    /// the floor rise toward it, `rise` seconds to get most of the way.
    pub fn rise(
        &mut self,
        g: &Grid,
        floor: Option<&std::sync::Arc<Floor>>,
        soft: f32,
        rise: f32,
        dt: f32,
    ) {
        self.rise_with(g, floor, None, soft, rise, dt);
    }

    /// As [`rise`](Self::rise), with `marks` (shapes) on the liquid too: a cell's cover is the
    /// more of the floor's and the marks'.
    pub fn rise_with(
        &mut self,
        g: &Grid,
        floor: Option<&std::sync::Arc<Floor>>,
        marks: Option<&std::sync::Arc<Marks>>,
        soft: f32,
        rise: f32,
        dt: f32,
    ) {
        let len = g.w * g.wy;
        let key = (
            g.w,
            g.wy,
            g.h.to_bits(),
            g.rx.to_bits(),
            g.ry.to_bits(),
            coerce(soft, 0.0, 1.0).to_bits(),
        );
        let same_floor = match (&self.floor, floor) {
            (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        } && match (&self.marks, marks) {
            (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let here = (g.w, g.wy, g.h, g.rx, g.ry);
        let regrid = if self.carry {
            self.now.len() != len || self.laid != here
        } else {
            self.now.len() != len || self.made.0 != g.w || self.made.1 != g.wy
        };
        if !same_floor || key != self.made || self.target.len() != len {
            self.floor = floor.cloned();
            self.marks = marks.cloned();
            self.made = key;
            // Every cell's, a wall's too: a wall that opens on the same grid (a shape that
            // changes) finds its floor there.
            self.target.clear();
            self.target.resize(len, 0.0);
            if let Some(fl) = floor {
                let sat = fl.running();
                // Its zone comes with its own soft edge: each cell the share of it it covers.
                let half = 0.5 * g.h;
                for j in 1..=g.ny {
                    for i in 1..=g.nx {
                        let q = j * g.w + i;
                        self.target[q] = fl.mean(&sat, g.at(i), g.at_y(j), half);
                    }
                }
            }
            if let Some(m) = marks.filter(|m| !m.shapes.is_empty()) {
                let soft = coerce(soft, 0.0, 1.0) * SOFT_R;
                for j in 1..=g.ny {
                    for i in 1..=g.nx {
                        let q = j * g.w + i;
                        let c = m.cover(g.at(i), g.at_y(j), g.h, soft);
                        self.target[q] = jm::max(self.target[q], c);
                    }
                }
            }
        }
        if regrid && self.carry {
            // The liquid runs on: the floor stays where it had risen (none where there was
            // none), so a new grid or a new cover never jolts the water.
            self.now = carried(&self.now, self.laid, g);
        } else if regrid {
            // A new grid starts with its floor already risen: only what's put on the liquid
            // afterwards pushes it.
            self.now.clear();
            self.now.extend_from_slice(&self.target);
        }
        self.laid = here;
        // Rise time 0: the floor is where it's heading at once (Olex 2026-12-16, Swipely's icons:
        // "applied right away without any easing").
        let k = if rise > 0.0 {
            1.0 - jm::exp(-dt / rise)
        } else {
            1.0
        };
        let (mut lo, mut hi) = (usize::MAX, 0);
        for q in 0..len {
            let n = self.now[q] + (self.target[q] - self.now[q]) * k;
            self.now[q] = if g.solid[q] { 0.0 } else { n };
            if !g.solid[q] && (self.now[q] > 1e-4 || self.target[q] > 1e-4) {
                let j = q / g.w;
                (lo, hi) = (lo.min(j), hi.max(j));
            }
        }
        self.on = lo <= hi;
        self.rows = if self.on {
            (lo.saturating_sub(1).max(1), (hi + 1).min(g.ny))
        } else {
            (1, 0)
        };
    }

    /// Where a sparkle going from (`x`, `y`) to (`nx`, `ny`) (radii from the middle) ends up: a
    /// move into water thinner than [`FLAKE_DEPTH`] turns off the shallow's slope, as off a wall
    /// (what crosses the slope is mirrored, what runs along it kept), and one already caught
    /// there (the floor rose under it) slides down the slope a step at a time.
    pub fn keep_out(&self, g: &Grid, x: f32, y: f32, nx: f32, ny: f32) -> (f32, f32) {
        let lv = coerce(self.level, THINNEST, 1.0);
        // Off, deep enough to pass over, or not yet made for this grid (it was just refit).
        if !self.on || lv >= FLAKE_DEPTH || self.now.len() != g.w * g.wy {
            return (nx, ny);
        }
        // The cover a sparkle can't pass: where the water is FLAKE_DEPTH deep.
        let edge = (1.0 - FLAKE_DEPTH) / (1.0 - lv);
        let at = |x: f32, y: f32| {
            sample(
                &self.now,
                g.w,
                g.wy,
                (x + g.rx) / g.h + 0.5,
                (y + g.ry) / g.h + 0.5,
            )
        };
        // The way up the shallow at (x, y): looked for farther out where it's flat (inside a
        // wide letter).
        let up = |x: f32, y: f32| {
            let mut e = 0.5 * g.h;
            for _ in 0..6 {
                let sx = at(x + e, y) - at(x - e, y);
                let sy = at(x, y + e) - at(x, y - e);
                let n = jm::hypot(sx, sy);
                if n > 1e-4 {
                    return Some((sx / n, sy / n));
                }
                e *= 2.0;
            }
            None
        };
        if at(x, y) >= edge {
            // Caught on the shallow (the floor rose under it): down its slope, a third of a cell
            // a step.
            return match up(x, y) {
                Some((ux, uy)) => (x - ux * g.h / 3.0, y - uy * g.h / 3.0),
                None => (nx, ny),
            };
        }
        if at(nx, ny) < edge {
            return (nx, ny);
        }
        let Some((ux, uy)) = up(nx, ny) else {
            return (x, y);
        };
        let (dx, dy) = (nx - x, ny - y);
        let into = dx * ux + dy * uy;
        if into <= 0.0 {
            return (nx, ny);
        }
        (x + dx - 2.0 * into * ux, y + dy - 2.0 * into * uy)
    }

    /// How deep the water is let be at cell `q` with `level` the depth asked for (1 off).
    #[inline]
    fn cap(&self, q: usize, level: f32) -> f32 {
        let lv = coerce(level, THINNEST, 1.0);
        1.0 - self.now[q] * (1.0 - lv)
    }

    /// Pushes the flow off the raised floor, down its slope, as hard as Pile's Weigh pushes it down
    /// the water's own slope (`c0` Compressibility): the water's top seeks level over the floor.
    pub fn lift(&self, g: &Grid, l: &mut Liquid, d: &Depth, level: f32, dt: f32, c0: f32) {
        self.lift_by(g, l, d, level, dt, super::pile::stiffness(c0));
    }

    /// [`Shallows::lift`], as hard as Pile's Weigh at `stiff` (`pile::weigh_by`).
    pub fn lift_by(&self, g: &Grid, l: &mut Liquid, d: &Depth, level: f32, dt: f32, stiff: f32) {
        if !self.on || level >= 1.0 {
            return;
        }
        let by = stiff;
        let k = dt / (2.0 * g.h);
        let most = 0.25 * g.h * g.h / (dt * dt);
        let w = g.w;
        let bed = |q: usize| 1.0 - self.cap(q, level);
        for j in self.rows.0..=self.rows.1 {
            for i in 1..=g.nx {
                let q = j * w + i;
                if g.solid[q] {
                    continue;
                }
                let b0 = bed(q);
                let xp = if g.solid[q + 1] { b0 } else { bed(q + 1) };
                let xm = if g.solid[q - 1] { b0 } else { bed(q - 1) };
                let yp = if g.solid[q + w] { b0 } else { bed(q + w) };
                let ym = if g.solid[q - w] { b0 } else { bed(q - w) };
                if xp == xm && yp == ym {
                    continue;
                }
                let h0 = d.dep[q];
                let stiff = jm::min(by * (1.0 + 3.0 * (h0 - 1.0) * (h0 - 1.0)), most) * k;
                l.u[q] -= (xp - xm) * stiff;
                l.v[q] -= (yp - ym) * stiff;
            }
        }
    }

    /// The shallows stand in the flow's way, as rocks in a stream do: the flow into them is
    /// held back, all of it where the floor reaches the top (`level` 0) and none with Shallows
    /// off (`level` 1), so Squeeze, which runs next, sends it round them instead.
    pub fn block(&self, g: &Grid, l: &mut Liquid, level: f32, dt: f32) {
        let lv = coerce(level, 0.0, 1.0);
        if !self.on || lv >= 1.0 {
            return;
        }
        let hard = (1.0 - lv) * (1.0 - lv);
        for q in self.rows.0 * g.w..(self.rows.1 + 1) * g.w {
            let c = self.now[q];
            if c <= 1e-4 || g.solid[q] {
                continue;
            }
            let keep = 1.0 / (1.0 + BLOCK_RATE * hard * c * c * dt);
            l.u[q] *= keep;
            l.v[q] *= keep;
        }
    }

    /// Thin water rubs on the floor: slows the flow over the shallows, harder the thinner it is
    /// (`drag` 0..1).
    pub fn drag(&self, g: &Grid, l: &mut Liquid, d: &Depth, drag: f32, dt: f32) {
        if !self.on || drag <= 0.0 {
            return;
        }
        for q in self.rows.0 * g.w..(self.rows.1 + 1) * g.w {
            let c = self.now[q];
            if c <= 1e-4 || g.solid[q] {
                continue;
            }
            let rate = DRAG_RATE * drag * c / jm::max(d.dep[q], THINNEST);
            let keep = jm::exp(-rate * dt);
            l.u[q] *= keep;
            l.v[q] *= keep;
        }
    }

    /// Holds the water over the shallows at its depth: what's above it moves to the neighbours
    /// on lower floor, `take` of it this step (0..1), keeping the total.
    pub fn hold(&self, g: &Grid, d: &mut Depth, tmp: &mut [f32], level: f32, take: f32) {
        if !self.on || level >= 1.0 || take <= 0.0 {
            return;
        }
        let w = g.w;
        let len = g.w * g.wy;
        let (a, b) = (
            self.rows.0.saturating_sub(1) * w,
            ((self.rows.1 + 2) * w).min(len),
        );
        tmp[a..b].fill(0.0);
        for j in self.rows.0..=self.rows.1 {
            for i in 1..=g.nx {
                let q = j * w + i;
                if g.solid[q] || self.now[q] <= 1e-4 {
                    continue;
                }
                let over = d.dep[q] - self.cap(q, level);
                if over <= 0.0 {
                    continue;
                }
                // Shared by how much lower each neighbour's floor is; with none lower, evenly
                // among the open ones.
                let mut ws = [0f32; 4];
                let nb = [q + 1, q - 1, q + w, q - w];
                let mut sum = 0f32;
                for (k, &n) in nb.iter().enumerate() {
                    if !g.solid[n] {
                        ws[k] = jm::max(self.now[q] - self.now[n], 0.0);
                        sum += ws[k];
                    }
                }
                if sum <= 1e-6 {
                    for (k, &n) in nb.iter().enumerate() {
                        ws[k] = if g.solid[n] { 0.0 } else { 1.0 };
                    }
                    sum = ws.iter().sum();
                }
                if sum <= 0.0 {
                    continue;
                }
                let moved = over * coerce(take, 0.0, 1.0);
                tmp[q] -= moved;
                for (k, &n) in nb.iter().enumerate() {
                    tmp[n] += moved * ws[k] / sum;
                }
            }
        }
        for q in a..b {
            if !g.solid[q] {
                d.dep[q] = coerce(d.dep[q] + tmp[q], THINNEST, 3.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(n: usize) -> Grid {
        Grid::square(2.6, n, (n + 2) * (n + 2))
    }

    /// A floor with the middle square (half side `half` radii) covered.
    fn square(half: f32) -> std::sync::Arc<Floor> {
        let step = 0.05;
        let n = (2.0 * 2.6 / step) as usize;
        let mut cover = vec![0f32; n * n];
        for r in 0..n {
            for c in 0..n {
                let (x, y) = (
                    -2.6 + (c as f32 + 0.5) * step,
                    -2.6 + (r as f32 + 0.5) * step,
                );
                if x.abs() < half && y.abs() < half {
                    cover[r * n + c] = 1.0;
                }
            }
        }
        std::sync::Arc::new(Floor {
            x0: -2.6,
            y0: -2.6,
            step,
            cols: n,
            rows: n,
            cover,
        })
    }

    #[test]
    fn a_cells_cover_is_the_share_of_it_the_floor_covers_wherever_the_cell_falls() {
        // Swipely 2026-12-16: a cell 4.05 spots wide counted every spot it touched (five or six
        // across) against its own size, so a floor half covered read 0.76 to 1 by where the
        // cell fell, and an icon's soft edge went full depth too soon, lumpy cell to cell.
        let n = 120;
        let step = 0.05;
        let half_covered = Floor {
            x0: -3.0,
            y0: -3.0,
            step,
            cols: n,
            rows: n,
            cover: vec![0.5; n * n],
        };
        let sat = half_covered.running();
        for k in 0..40 {
            let (x, y) = (-1.0 + 0.0137 * k as f32, 0.3 - 0.011 * k as f32);
            let m = half_covered.mean(&sat, x, y, 0.5 * 4.05 * step);
            assert!((m - 0.5).abs() < 1e-3, "at ({x}, {y}): {m}");
        }
        // A ramp, the cover rising straight left to right: a cell's mean is the cover at its
        // middle, whatever its size or where it falls.
        let ramp = Floor {
            cover: (0..n * n).map(|k| (k % n) as f32 / n as f32).collect(),
            ..half_covered
        };
        let sat = ramp.running();
        for k in 0..40 {
            let x = -2.0 + 0.0913 * k as f32;
            let want = ((x - ramp.x0) / step - 0.5) / n as f32;
            for half in [0.031, 0.1013, 0.2] {
                let m = ramp.mean(&sat, x, 0.2, half);
                assert!(
                    (m - want).abs() < 2e-3,
                    "at {x}, half {half}: {m} not {want}"
                );
            }
        }
        // Past the floor's edge nothing is covered: a box half off a full floor holds half.
        let full = Floor {
            cover: vec![1.0; n * n],
            ..ramp
        };
        let sat = full.running();
        let m = full.mean(&sat, -3.0, 0.0, 0.1);
        assert!((m - 0.5).abs() < 1e-3, "half off the edge: {m}");
    }

    #[test]
    fn sparkles_turn_off_the_shallows_as_off_a_wall() {
        let g = grid(40);
        let mut s = Shallows::default();
        s.rise(&g, Some(&square(0.5)), 0.0, 0.0, 1.0);
        s.level = 0.4;
        let at = |x: f32, y: f32| {
            sample(
                &s.now,
                g.w,
                g.wy,
                (x + g.rx) / g.h + 0.5,
                (y + g.ry) / g.h + 0.5,
            )
        };
        let edge = (1.0 - FLAKE_DEPTH) / (1.0 - 0.4);
        // Flakes carried straight at it from the left, at several heights, never get onto it.
        for k in 0..9 {
            let (mut x, mut y) = (-1.5, -0.4 + 0.1 * k as f32);
            for _ in 0..400 {
                (x, y) = s.keep_out(&g, x, y, x + 0.01, y);
                assert!(
                    at(x, y) < edge,
                    "a flake got onto the shallow at ({x}, {y})"
                );
            }
        }
        // One running along it goes on.
        assert_eq!(s.keep_out(&g, -1.0, 0.9, -0.9, 0.9), (-0.9, 0.9));
        // One the floor rose under slides off it.
        let (mut x, mut y) = (0.1, 0.05);
        for _ in 0..60 {
            (x, y) = s.keep_out(&g, x, y, x, y);
        }
        assert!(at(x, y) < edge, "still on it at ({x}, {y})");
        // Water deep enough over it (Shallows 0.8): flakes pass over.
        s.level = 0.8;
        assert_eq!(s.keep_out(&g, -0.6, 0.0, -0.4, 0.0), (-0.4, 0.0));
    }

    #[test]
    fn the_cover_is_the_share_of_each_cell_covered() {
        let g = grid(40);
        let mut s = Shallows::default();
        s.rise(&g, Some(&square(0.5)), 0.0, 0.0, 1.0);
        let mid = g.ix(20, 20);
        assert!((s.target[mid] - 1.0).abs() < 1e-4);
        assert_eq!(s.target[g.ix(2, 2)], 0.0);
        // A new grid starts risen.
        assert_eq!(s.now[mid], s.target[mid]);
    }

    #[test]
    fn a_wall_that_opens_on_the_same_grid_finds_its_floor_there() {
        // The review of 2026-12-22: a newly chosen tab opened cells that had been walls, the
        // grid the same size, and the water over its text stayed deep.
        let mut g = grid(40);
        let mid = g.ix(20, 20);
        g.solid[mid] = true;
        let mut s = Shallows::default();
        let floor = square(0.5);
        s.rise(&g, Some(&floor), 0.0, 0.0, 1.0);
        assert_eq!(s.now[mid], 0.0, "none in a wall");
        g.solid[mid] = false;
        s.rise(&g, Some(&floor), 0.0, 0.0, 1.0);
        assert!((s.now[mid] - 1.0).abs() < 1e-4);
    }

    #[test]
    fn the_floor_rises_in_its_rise_time() {
        let g = grid(40);
        let mut s = Shallows::default();
        s.rise(&g, None, 0.0, 0.2, 0.01);
        let floor = square(0.5);
        let mid = g.ix(20, 20);
        s.rise(&g, Some(&floor), 0.0, 0.2, 0.2);
        assert!((s.now[mid] - (1.0 - (-1.0f32).exp())).abs() < 1e-3);
    }

    #[test]
    fn holding_keeps_the_total_and_thins_the_water_over_the_floor() {
        let g = grid(40);
        let mut s = Shallows::default();
        // Nothing else moves the water here, so all it gives piles in the cells round the
        // floor; a floor small enough that the pile stays under the depth's most (3).
        s.rise(&g, Some(&square(0.4)), 0.0, 0.0, 1.0);
        let mut d = Depth::new(g.w * g.wy);
        let mut tmp = vec![0f32; g.w * g.wy];
        let total = |d: &Depth| {
            (0..g.w * g.wy)
                .filter(|&q| !g.solid[q])
                .map(|q| d.dep[q])
                .sum::<f32>()
        };
        let was = total(&d);
        for _ in 0..400 {
            s.hold(&g, &mut d, &mut tmp, 0.3, 0.5);
        }
        assert!((total(&d) - was).abs() / was < 1e-3, "{} {was}", total(&d));
        let mid = g.ix(20, 20);
        assert!(d.dep[mid] < 0.31, "{}", d.dep[mid]);
        // The water it lost piled round it.
        assert!(d.dep[g.ix(20, 20 + 5)] > 1.0);
    }

    #[test]
    fn lift_pushes_the_water_off_the_floor() {
        let g = grid(40);
        let mut s = Shallows::default();
        s.rise(&g, Some(&square(0.5)), 0.0, 0.0, 1.0);
        let mut l = Liquid::new(g.w * g.wy);
        let d = Depth::new(g.w * g.wy);
        s.lift(&g, &mut l, &d, 0.0, 1.0 / 60.0, 1.0);
        // Right of the square's right edge the flow runs right, left of its left edge left.
        let edge = (0.5 + 2.6) / g.h + 0.5;
        let right = g.ix(edge.round() as usize, 20);
        let left = g.ix((g.nx as f32 + 1.0 - edge).round() as usize, 20);
        assert!(
            l.u[right] > 0.0 && l.u[left] < 0.0,
            "{} {}",
            l.u[right],
            l.u[left]
        );
        // Off: nothing moves.
        let mut l2 = Liquid::new(g.w * g.wy);
        s.lift(&g, &mut l2, &d, 1.0, 1.0 / 60.0, 1.0);
        assert!(l2.u.iter().all(|&u| u == 0.0));
    }

    #[test]
    fn block_holds_back_the_flow_as_hard_as_the_shallows_are_shallow() {
        let g = grid(40);
        let mut s = Shallows::default();
        s.rise(&g, Some(&square(0.5)), 0.0, 0.0, 1.0);
        let run = |level: f32| {
            let mut l = Liquid::new(g.w * g.wy);
            l.u.fill(1.0);
            s.block(&g, &mut l, level, 1.0 / 60.0);
            (l.u[g.ix(20, 20)], l.u[g.ix(2, 2)])
        };
        let (wall, open) = run(0.0);
        assert!(wall < 0.15 && open == 1.0, "{wall} {open}");
        let (half, _) = run(0.5);
        assert!(half > wall && half < 1.0);
        assert_eq!(run(1.0).0, 1.0);
    }

    #[test]
    fn the_flow_goes_round_a_full_shallow() {
        let mut g = grid(40);
        for j in 0..g.wy {
            for i in 0..g.w {
                let q = g.ix(i, j);
                g.solid[q] = i == 0 || j == 0 || i == g.w - 1 || j == g.wy - 1;
            }
        }
        let mut s = Shallows::default();
        s.rise(&g, Some(&square(0.4)), 0.0, 0.0, 1.0);
        // One big loop: up the middle band, back down along the sides.
        let flow = |l: &mut Liquid| {
            for j in 1..=g.ny {
                for i in 1..=g.nx {
                    l.v[g.ix(i, j)] = if (11..=30).contains(&i) { 1.0 } else { -1.0 };
                }
            }
        };
        let run = |level: f32| {
            let mut l = Liquid::new(g.w * g.wy);
            flow(&mut l);
            for _ in 0..20 {
                s.block(&g, &mut l, level, 1.0 / 60.0);
                super::super::squeeze::squeeze(&g, &mut l, 60, 1.8, 0.0, 1.0 / 60.0);
            }
            // Through it: the mean flow over the cells it fully covers.
            let full: Vec<usize> = (0..g.w * g.wy).filter(|&q| s.now[q] >= 0.999).collect();
            let through = full.iter().map(|&q| l.v[q]).sum::<f32>() / full.len() as f32;
            (through, l.v[g.ix(27, 20)])
        };
        let (open_mid, open_beside) = run(1.0);
        let (mid, beside) = run(0.0);
        // Fully shallow: hardly any goes through, and more goes by beside it.
        assert!(mid < 0.25 * open_mid, "through {mid} of {open_mid}");
        assert!(beside > open_beside, "beside {beside} of {open_beside}");
        // Half shallow: some goes over it.
        let (half, _) = run(0.5);
        assert!(half > mid && half < open_mid, "half {half}");
    }

    #[test]
    fn drag_slows_thin_water_only() {
        let g = grid(40);
        let mut s = Shallows::default();
        s.rise(&g, Some(&square(0.5)), 0.0, 0.0, 1.0);
        let mut l = Liquid::new(g.w * g.wy);
        l.u.fill(1.0);
        let mut d = Depth::new(g.w * g.wy);
        d.dep.fill(0.3);
        s.drag(&g, &mut l, &d, 1.0, 0.1);
        assert!(l.u[g.ix(20, 20)] < 0.5);
        assert_eq!(l.u[g.ix(2, 2)], 1.0);
    }
}
