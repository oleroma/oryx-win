//! 🟥 Squeeze: the liquid can't be crushed, so it moves aside instead (pressure projection,
//! `sweeps` rounds of over-relaxed Gauss-Seidel at `omega`). With `compress` above 0 it gives a little,
//! taking that long to push back.

use crate::blocks::field::Liquid;
use crate::blocks::grid::Grid;
use crate::jm::{self, coerce};
/// How long a squeezable liquid takes to push back, seconds at `compress` 1.
pub const SQUEEZE_S: f32 = 0.1;

/// Takes the squeeze out of the flow, all of it or, with `compress`, part of it this step.
pub fn squeeze(g: &Grid, fl: &mut Liquid, sweeps: usize, omega: f32, compress: f32, dt: f32) {
    let (nx, ny, w) = (g.nx, g.ny, g.w);
    let h = g.h;
    for j in 1..=ny {
        for i in 1..=nx {
            let k = j * w + i;
            fl.p[k] = 0.0;
            if g.solid[k] {
                fl.div[k] = 0.0;
                continue;
            }
            let (u, v, solid) = (&fl.u, &fl.v, &g.solid);
            let ur = if solid[k + 1] { -u[k] } else { u[k + 1] };
            let ul = if solid[k - 1] { -u[k] } else { u[k - 1] };
            let vu = if solid[k + w] { -v[k] } else { v[k + w] };
            let vd = if solid[k - w] { -v[k] } else { v[k - w] };
            fl.div[k] = -0.5 * h * (ur - ul + vu - vd);
        }
    }
    for _ in 0..sweeps {
        for j in 1..=ny {
            for i in 1..=nx {
                let k = j * w + i;
                let (solid, p) = (&g.solid, &fl.p);
                if solid[k] {
                    continue;
                }
                let mut cnt = 0i32;
                let mut sum = 0f32;
                let l = !solid[k - 1];
                let r = !solid[k + 1];
                let d = !solid[k - w];
                let t = !solid[k + w];
                if l {
                    sum += if solid[k - 2] { p[k - 1] } else { p[k - 2] };
                }
                if r {
                    sum += if solid[k + 2] { p[k + 1] } else { p[k + 2] };
                }
                if l != r {
                    sum += if l { p[k - 1] } else { p[k + 1] };
                }
                if l || r {
                    cnt += 2;
                }
                if d {
                    sum += if solid[k - 2 * w] {
                        p[k - w]
                    } else {
                        p[k - 2 * w]
                    };
                }
                if t {
                    sum += if solid[k + 2 * w] {
                        p[k + w]
                    } else {
                        p[k + 2 * w]
                    };
                }
                if d != t {
                    sum += if d { p[k - w] } else { p[k + w] };
                }
                if d || t {
                    cnt += 2;
                }
                if cnt == 0 {
                    continue;
                }
                let gs = (4.0 * fl.div[k] + sum) / cnt as f32;
                fl.p[k] += omega * (gs - fl.p[k]);
            }
        }
    }
    let soft = coerce(compress, 0.0, 1.0);
    let keep = if soft > 0.0 {
        jm::exp(-0.5 * dt / (soft * SQUEEZE_S))
    } else {
        0.0
    };
    for j in 1..=ny {
        for i in 1..=nx {
            let k = j * w + i;
            let (solid, p) = (&g.solid, &fl.p);
            if solid[k] {
                continue;
            }
            let pl = if solid[k - 1] { p[k] } else { p[k - 1] };
            let pr = if solid[k + 1] { p[k] } else { p[k + 1] };
            let pd = if solid[k - w] { p[k] } else { p[k - w] };
            let pu = if solid[k + w] { p[k] } else { p[k + w] };
            let gx = 0.5 * (pr - pl) / h;
            let gy = 0.5 * (pu - pd) / h;
            if soft > 0.0 {
                fl.su[k] = fl.u[k] - gx;
                fl.sv[k] = fl.v[k] - gy;
            }
            fl.u[k] -= (1.0 - keep) * gx;
            fl.v[k] -= (1.0 - keep) * gy;
        }
    }
}
