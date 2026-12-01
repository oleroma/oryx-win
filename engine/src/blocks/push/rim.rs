//! 🟥 Rim follow: liquid near the skin moves with the skin. In the ring between half a radius and
//! 1.5 radii from the middle, the flow's outward part is drawn toward the skin's own outward speed there
//! (its lobes, `lobes`: 3-lobe and 4-lobe cos and sin rates), by `take` at the skin, fading to none at
//! half a radius.

use crate::blocks::field::Liquid;
use crate::blocks::grid::Grid;
use crate::jm;

/// The skin's outward speed at the direction (`ex`, `ey`) from its 3- and 4-lobe rates `a`.
pub fn lobes_at(ex: f32, ey: f32, a: &[f32; 4]) -> f32 {
    let c2 = ex * ex - ey * ey;
    let s2 = 2.0 * ex * ey;
    a[0] * (c2 * ex - s2 * ey)
        + a[1] * (s2 * ex + c2 * ey)
        + a[2] * (c2 * c2 - s2 * s2)
        + a[3] * (2.0 * s2 * c2)
}

/// Draws the flow near the skin toward the skin's outward speed, by `take`.
pub fn rim_follow(g: &Grid, liq: &mut Liquid, lobes: &[f32; 4], take: f32) {
    let (nx, ny, w) = (g.nx, g.ny, g.w);
    for j in 1..=ny {
        for c0 in 1..=nx {
            let c = j * w + c0;
            if g.solid[c] {
                continue;
            }
            let x = g.at(c0);
            let y = g.at_y(j);
            let l2 = x * x + y * y;
            if l2 < 0.25 || l2 > 2.25 {
                continue;
            }
            let l = jm::sqrt(l2);
            let ex = x / l;
            let ey = y / l;
            let wgt = jm::min((l - 0.5) * 2.0, 1.0) * take;
            let wall = lobes_at(ex, ey, lobes) * l;
            let has = liq.u[c] * ex + liq.v[c] * ey;
            liq.u[c] += (wall - has) * wgt * ex;
            liq.v[c] += (wall - has) * wgt * ey;
        }
    }
}
