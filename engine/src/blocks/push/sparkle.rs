//! 🟥 Sparkle move: flakes ride the flow. A flake at (`x`, `y`) (radii from the middle) moves with the
//! flow it would meet half a step along (midpoint, second order), so it follows curls without spiralling
//! out. Keeping flakes inside the walls, their flashes and wall hits stay with the dot's shape for now.

use crate::blocks::grid::{sample, Grid};

/// The flow a point at (`x`, `y`) rides over `dt` seconds, from the flow `pu`, `pv` on `g`.
pub fn ride(g: &Grid, pu: &[f32], pv: &[f32], x: f32, y: f32, dt: f32) -> (f32, f32) {
    let w = g.w;
    let sx = (x + g.rx) / g.h + 0.5;
    let sy = (y + g.ry) / g.h + 0.5;
    let hx = 0.5 * dt / g.h;
    let lu0 = sample(pu, w, g.wy, sx, sy);
    let lv0 = sample(pv, w, g.wy, sx, sy);
    let lu = sample(pu, w, g.wy, sx + lu0 * hx, sy + lv0 * hx);
    let lv = sample(pv, w, g.wy, sx + lu0 * hx, sy + lv0 * hx);
    (lu, lv)
}
