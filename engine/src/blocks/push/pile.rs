//! 🟥 Pile: lets the liquid heap up where it's squeezed and fall back under its weight. Weigh pushes
//! the flow down the depth's slope, Settle evens out what Squeeze left, and Heap carries the depth
//! along the flow (keeping the total).

use crate::blocks::field::{Depth, Liquid};
use crate::blocks::grid::{sample, Grid};
use crate::jm::{self, coerce};
/// How hard depth pushes the flow down its slope.
pub const GRAVITY: f32 = 10.0;

/// Takes `k` of the flow's squeeze out, cell corner by cell corner.
pub fn settle(g: &Grid, l: &mut Liquid, k: f32) {
    let (nx, ny, w) = (g.nx, g.ny, g.w);
    for j in 0..=ny {
        for i in 0..=nx {
            let c = j * w + i;
            let (u, v, solid) = (&l.u, &l.v, &g.solid);
            l.div[c] = if solid[c] || solid[c + 1] || solid[c + w] || solid[c + w + 1] {
                0.0
            } else {
                (u[c + 1] + u[c + w + 1]) - (u[c] + u[c + w]) + (v[c + w] + v[c + w + 1])
                    - (v[c] + v[c + 1])
            };
        }
    }
    let q = 0.25 * k;
    for j in 1..=ny {
        for i in 1..=nx {
            let c = j * w + i;
            if g.solid[c] {
                continue;
            }
            let div = &l.div;
            let du = q * ((div[c - w] + div[c]) - (div[c - w - 1] + div[c - 1]));
            let dv = q * ((div[c - 1] + div[c]) - (div[c - w - 1] + div[c - w]));
            l.u[c] += du;
            l.v[c] += dv;
        }
    }
}

/// How hard depth pushes the flow down its slope at Compressibility `c0`: the square of the speed
/// the liquid's waves run at, radii a second.
pub fn stiffness(c0: f32) -> f32 {
    GRAVITY * (1.5 - coerce(c0, 0.0, 1.0))
}

/// Pushes the flow down the depth's slope (`c0` how squeezable it is).
pub fn weigh(g: &Grid, l: &mut Liquid, d: &Depth, dt: f32, c0: f32) {
    weigh_by(g, l, d, dt, stiffness(c0));
}

/// Pushes the flow down the depth's slope, `stiff` hard ([`stiffness`]: its waves' speed, radii
/// a second, squared). No harder than a step can carry: waves cross at most half a cell a step.
pub fn weigh_by(g: &Grid, l: &mut Liquid, d: &Depth, dt: f32, stiff: f32) {
    let by = stiff;
    let k = dt / (2.0 * g.h);
    let most = 0.25 * g.h * g.h / (dt * dt);
    let w = g.w;
    for j in 1..=g.ny {
        for i in 1..=g.nx {
            let q = j * w + i;
            if g.solid[q] {
                continue;
            }
            let dep = &d.dep;
            let solid = &g.solid;
            let h0 = dep[q];
            let xp = if solid[q + 1] { h0 } else { dep[q + 1] };
            let xm = if solid[q - 1] { h0 } else { dep[q - 1] };
            let yp = if solid[q + w] { h0 } else { dep[q + w] };
            let ym = if solid[q - w] { h0 } else { dep[q - w] };
            let stiff = jm::min(by * (1.0 + 3.0 * (h0 - 1.0) * (h0 - 1.0)), most) * k;
            l.u[q] -= (xp - xm) * stiff;
            l.v[q] -= (yp - ym) * stiff;
        }
    }
}

/// Carries the depth along the flow and grows or shrinks it by the squeeze, keeping its total.
pub fn heap(g: &Grid, l: &Liquid, dp: &mut Depth, tmp: &mut [f32], dt: f32) {
    dp.deep = true;
    let d = dt / g.h;
    let (nx, ny, w, wy) = (g.nx, g.ny, g.w, g.wy);
    let (nfx, nfy) = (nx as f32, ny as f32);
    for j in 0..wy {
        for i in 0..w {
            let q = j * w + i;
            if g.solid[q] || i == 0 || j == 0 || i == w - 1 || j == wy - 1 {
                tmp[q] = 1.0;
                continue;
            }
            let (u, v, solid) = (&l.u, &l.v, &g.solid);
            let x = coerce(i as f32 - d * u[q], 0.5, nfx + 0.5);
            let y = coerce(j as f32 - d * v[q], 0.5, nfy + 0.5);
            let ur = if solid[q + 1] { -u[q] } else { u[q + 1] };
            let ul = if solid[q - 1] { -u[q] } else { u[q - 1] };
            let vu = if solid[q + w] { -v[q] } else { v[q + w] };
            let vd = if solid[q - w] { -v[q] } else { v[q - w] };
            let dv = (ur - ul + vu - vd) / (2.0 * g.h);
            tmp[q] = coerce(sample(&dp.dep, w, wy, x, y) * (1.0 - dv * dt), 0.15, 3.0);
        }
    }
    let mut sum = 0f32;
    let mut cnt = 0i32;
    for q in 0..w * wy {
        if !g.solid[q] {
            sum += tmp[q];
            cnt += 1;
        }
    }
    let back = if sum > 0.0 { cnt as f32 / sum } else { 1.0 };
    for q in 0..w * wy {
        dp.dep[q] = if g.solid[q] {
            1.0
        } else {
            coerce(tmp[q] * back, 0.15, 3.0)
        };
    }
}
