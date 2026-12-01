//! 🟥 Swirl keeper: puts back some of the spin each step's smoothing takes out of the eddies
//! (vorticity confinement), never more than `share` of what Calm took (`calm_loss`), so eddies last
//! without the liquid gaining energy.

use crate::blocks::field::Liquid;
use crate::blocks::grid::Grid;
use crate::blocks::grid::CELLS;
use crate::jm::{self, coerce};

/// Spins the flow up along its own swirls by `eps`, within `share` of `calm_loss`.
pub fn swirl_keeper(g: &Grid, l: &mut Liquid, eps: f32, share: f32, calm_loss: f32, dt: f32) {
    if eps <= 0.0 || calm_loss <= 0.0 {
        return;
    }
    let (nx, ny, w) = (g.nx, g.ny, g.w);
    let ih = 1.0 / (2.0 * g.h);
    let mut e0 = 0f32;
    for j in 1..=ny {
        for i in 1..=nx {
            let k = j * w + i;
            l.curl[k] = ((l.v[k + 1] - l.v[k - 1]) - (l.u[k + w] - l.u[k - w])) * ih;
            e0 += l.u[k] * l.u[k] + l.v[k] * l.v[k];
        }
    }
    if e0 < 1e-9 {
        return;
    }
    let f = eps * (2.0 * g.r / CELLS as f32) * dt;
    let mut cross = 0f32;
    let mut own = 0f32;
    for j in 2..ny {
        for i in 2..nx {
            let k = j * w + i;
            if g.solid[k] {
                l.u0[k] = 0.0;
                l.v0[k] = 0.0;
                continue;
            }
            let curl = &l.curl;
            let gx = curl[k + 1].abs() - curl[k - 1].abs();
            let gy = curl[k + w].abs() - curl[k - w].abs();
            let c = curl[k] * f / (jm::sqrt(gx * gx + gy * gy) + 1e-5);
            let du = gy * c;
            let dv = -gx * c;
            l.u0[k] = du;
            l.v0[k] = dv;
            cross += l.u[k] * du + l.v[k] * dv;
            own += du * du + dv * dv;
        }
    }
    if own < 1e-12 {
        return;
    }
    let allowed = share * calm_loss * e0;
    let much = if 2.0 * cross + own <= allowed {
        1.0
    } else {
        coerce(
            (jm::sqrt(jm::max(cross * cross + own * allowed, 0.0)) - cross) / own,
            0.0,
            1.0,
        )
    };
    if much <= 0.0 {
        return;
    }
    for j in 2..ny {
        for i in 2..nx {
            let k = j * w + i;
            l.u[k] += l.u0[k] * much;
            l.v[k] += l.v0[k] * much;
        }
    }
}
