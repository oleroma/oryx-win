//! 🟥 Splat: drops something in at a spot with a soft round edge (a Gaussian `s` radii wide, felt
//! out to 3 `s`). Poke drops a push, Twirl a spin. Each writes into whichever pair of fields it's
//! given (the liquid's gathered forces, for the dot), so the same block feeds any stuff.

use crate::blocks::grid::Grid;
use crate::jm;

/// A push (`fx`, `fy`) at (`x`, `y`), `s` radii wide, added to `fu`, `fv` in open cells.
pub fn poke(g: &Grid, fu: &mut [f32], fv: &mut [f32], x: f32, y: f32, s: f32, fx: f32, fy: f32) {
    let s2 = s * s;
    let w = g.w;
    for j in g.near_range(y, s, true) {
        for i in g.near_range(x, s, false) {
            let k = j * w + i;
            if g.solid[k] {
                continue;
            }
            let dx = g.at(i) - x;
            let dy = g.at_y(j) - y;
            let wgt = jm::exp(-(dx * dx + dy * dy) / s2);
            fu[k] += fx * wgt * 15.0;
            fv[k] += fy * wgt * 15.0;
        }
    }
}

/// A spin of strength `k` (anticlockwise when above 0) round (`x`, `y`), `s` radii wide, added to `fu`, `fv`.
pub fn twirl(g: &Grid, fu: &mut [f32], fv: &mut [f32], x: f32, y: f32, s: f32, k: f32) {
    let s2 = s * s;
    let w = g.w;
    for j in g.near_range(y, s, true) {
        for i in g.near_range(x, s, false) {
            let c = j * w + i;
            if g.solid[c] {
                continue;
            }
            let dx = g.at(i) - x;
            let dy = g.at_y(j) - y;
            let wgt = jm::exp(-(dx * dx + dy * dy) / s2);
            fu[c] += -dy / s * k * wgt * 15.0;
            fv[c] += dx / s * k * wgt * 15.0;
        }
    }
}

/// Adds `amount` of anything (ink, heat …) to `f` at (`x`, `y`), `s` radii wide, in open cells.
pub fn dab(g: &Grid, f: &mut [f32], x: f32, y: f32, s: f32, amount: f32) {
    let s2 = s * s;
    let w = g.w;
    for j in g.near_range(y, s, true) {
        for i in g.near_range(x, s, false) {
            let k = j * w + i;
            if g.solid[k] {
                continue;
            }
            let dx = g.at(i) - x;
            let dy = g.at_y(j) - y;
            f[k] += amount * jm::exp(-(dx * dx + dy * dy) / s2);
        }
    }
}
