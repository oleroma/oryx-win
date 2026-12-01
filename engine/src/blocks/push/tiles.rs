//! 🟥 Tiles: a push felt all through a shape wider than the dot. The shape is cut into dot-sized tiles
//! (`size` the dot's radius), and each tile inside it gets the dot's own push and eddies: a poke
//! toward (`dx`, `dy`) of strength `k`, and one eddy for every 300 of `al` (at most 3), turning either
//! way, `churn` strong.

use crate::blocks::field::Liquid;
use crate::blocks::grid::{Domain, Grid};
use crate::blocks::push::splat;
use crate::jm::{self, JRandom};

/// The dot's push and eddies in every tile of `d` that's inside it.
pub fn tiles(
    g: &Grid,
    l: &mut Liquid,
    rnd: &mut JRandom,
    d: &Domain,
    size: f32,
    dx: f32,
    dy: f32,
    k: f32,
    al: f32,
    churn: f32,
) {
    let tile = 2.0 * size;
    let nx = (jm::ceil(2.0 * d.half_x / tile) as i32).clamp(1, 64);
    let ny = (jm::ceil(2.0 * d.half_y / tile) as i32).clamp(1, 64);
    let (sx, sy) = (2.0 * d.half_x / nx as f32, 2.0 * d.half_y / ny as f32);
    let eddies = 1 + (jm::min(al, 600.0) / 300.0) as i32;
    for ty in 0..ny {
        for tx in 0..nx {
            let cx = -d.half_x + (tx as f32 + 0.5) * sx;
            let cy = -d.half_y + (ty as f32 + 0.5) * sy;
            if d.at(cx, cy) > 0.0 {
                continue;
            }
            splat::poke(
                g,
                &mut l.u0,
                &mut l.v0,
                cx + dx * 0.45 * size,
                cy + dy * 0.45 * size,
                0.5 * size,
                dx * k,
                dy * k,
            );
            for _ in 0..eddies {
                let ex = cx + (rnd.next_float() - 0.5) * sx;
                let ey = cy + (rnd.next_float() - 0.5) * sy;
                let turn = if rnd.next_boolean() { 1.0 } else { -1.0 };
                let es = (0.2 + rnd.next_float() * 0.2) * size;
                let ek = k * 0.8 * churn * turn * (0.5 + rnd.next_float());
                splat::twirl(g, &mut l.u0, &mut l.v0, ex, ey, es, ek);
            }
        }
    }
}
