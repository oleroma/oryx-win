//! 🟥 Wall grip: liquid by a wall loses the part of its flow that slides along the wall, at `rate`
//! per second (the wall's grip; less when it's slippery).

use crate::blocks::field::Liquid;
use crate::blocks::grid::Grid;
use crate::blocks::grid::CELLS;
use crate::jm;

/// Takes the sliding part of the flow off cells next to a wall, at `rate` per second.
pub fn wall_grip(g: &Grid, l: &mut Liquid, dt: f32, rate: f32) {
    if rate <= 0.0 {
        return;
    }
    let (nx, ny, w) = (g.nx, g.ny, g.w);
    let take = 1.0 - jm::exp(-rate * dt * g.n as f32 / CELLS as f32);
    for j in 1..=ny {
        for i in 1..=nx {
            let k = j * w + i;
            let solid = &g.solid;
            if solid[k] {
                continue;
            }
            let mut nx = 0f32;
            let mut ny = 0f32;
            if solid[k - 1] {
                nx -= 1.0;
            }
            if solid[k + 1] {
                nx += 1.0;
            }
            if solid[k - w] {
                ny -= 1.0;
            }
            if solid[k + w] {
                ny += 1.0;
            }
            let n2 = nx * nx + ny * ny;
            if n2 == 0.0 {
                if !(solid[k - w - 1] || solid[k - w + 1] || solid[k + w - 1] || solid[k + w + 1]) {
                    continue;
                }
                l.u[k] -= l.u[k] * take * 0.5;
                l.v[k] -= l.v[k] * take * 0.5;
                continue;
            }
            let along = (l.u[k] * nx + l.v[k] * ny) / n2;
            l.u[k] -= (l.u[k] - along * nx) * take;
            l.v[k] -= (l.v[k] - along * ny) * take;
        }
    }
}
