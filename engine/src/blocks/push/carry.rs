//! 🟥 Carry: the flow carries itself along (semi-Lagrangian, with a back-and-forth correction
//! clamped to its neighbours, MacCormack style), never gaining energy.

use crate::blocks::field::Liquid;
use crate::blocks::grid::{sample, Grid};
use crate::jm::{self, coerce, coerce_i};

/// Carries the flow along itself for `dt` seconds.
pub fn carry(g: &Grid, l: &mut Liquid, dt: f32) {
    let (nx, ny, w) = (g.nx, g.ny, g.w);
    let (nfx, nfy) = (nx as f32, ny as f32);
    let d = dt / g.h;
    let mut e0 = 0f32;
    let mut e1 = 0f32;
    for j in 1..=ny {
        for i in 1..=nx {
            let k = j * w + i;
            if g.solid[k] {
                l.u0[k] = 0.0;
                l.v0[k] = 0.0;
                continue;
            }
            let (u, v) = (&l.u, &l.v);
            e0 += u[k] * u[k] + v[k] * v[k];
            let x = coerce(i as f32 - d * u[k], 0.5, nfx + 0.5);
            let y = coerce(j as f32 - d * v[k], 0.5, nfy + 0.5);
            let i0 = x as usize;
            let j0 = y as usize;
            let s = x - i0 as f32;
            let t = y - j0 as f32;
            let q = j0 * w + i0;
            let (a, b, c, e) = (u[q], u[q + 1], u[q + w], u[q + w + 1]);
            let nu = (1.0 - s) * ((1.0 - t) * a + t * c) + s * ((1.0 - t) * b + t * e);
            let (lo, hi) = (
                jm::min(jm::min(a, b), jm::min(c, e)),
                jm::max(jm::max(a, b), jm::max(c, e)),
            );
            let (a2, b2, c2, e2) = (v[q], v[q + 1], v[q + w], v[q + w + 1]);
            let nv = (1.0 - s) * ((1.0 - t) * a2 + t * c2) + s * ((1.0 - t) * b2 + t * e2);
            let (lo2, hi2) = (
                jm::min(jm::min(a2, b2), jm::min(c2, e2)),
                jm::max(jm::max(a2, b2), jm::max(c2, e2)),
            );
            l.u0[k] = nu;
            l.u_lo[k] = lo;
            l.u_hi[k] = hi;
            l.v0[k] = nv;
            l.v_lo[k] = lo2;
            l.v_hi[k] = hi2;
        }
    }
    for j in 1..=ny {
        for i in 1..=nx {
            let k = j * w + i;
            if g.solid[k] {
                l.u_back[k] = 0.0;
                l.v_back[k] = 0.0;
                continue;
            }
            let (u, v, u0, v0) = (&l.u, &l.v, &l.u0, &l.v0);
            let x = coerce(i as f32 + d * u[k], 0.5, nfx + 0.5);
            let y = coerce(j as f32 + d * v[k], 0.5, nfy + 0.5);
            let i0 = x as usize;
            let j0 = y as usize;
            let s = x - i0 as f32;
            let t = y - j0 as f32;
            let q = j0 * w + i0;
            let ub = (1.0 - s) * ((1.0 - t) * u0[q] + t * u0[q + w])
                + s * ((1.0 - t) * u0[q + 1] + t * u0[q + w + 1]);
            let vb = (1.0 - s) * ((1.0 - t) * v0[q] + t * v0[q + w])
                + s * ((1.0 - t) * v0[q + 1] + t * v0[q + w + 1]);
            let nu = coerce(u0[k] + 0.5 * (u[k] - ub), l.u_lo[k], l.u_hi[k]);
            let nv = coerce(v0[k] + 0.5 * (v[k] - vb), l.v_lo[k], l.v_hi[k]);
            l.u_back[k] = nu;
            l.v_back[k] = nv;
            e1 += nu * nu + nv * nv;
        }
    }
    let keep = if e1 > e0 && e1 > 0.0 {
        jm::sqrt(e0 / e1)
    } else {
        1.0
    };
    for j in 1..=ny {
        for i in 1..=nx {
            let k = j * w + i;
            l.u[k] = l.u_back[k] * keep;
            l.v[k] = l.v_back[k] * keep;
        }
    }
}

/// Carries any amount (`src`, such as ink, heat or smoke) along the flow `l` into `dst`, `d` cells per
/// unit of flow (back along it when `d` is below 0). With `bound`, also notes the four cells each value
/// came from as its lowest and highest, for a back-and-forth correction to stay within.
pub fn carry_scalar(
    g: &Grid,
    l: &Liquid,
    dst: &mut [f32],
    src: &[f32],
    d: f32,
    mut bound: Option<(&mut [f32], &mut [f32])>,
) {
    let (nx, ny, w, wy) = (g.nx, g.ny, g.w, g.wy);
    let (nfx, nfy) = (nx as f32, ny as f32);
    for j in 1..=ny {
        for i in 1..=nx {
            let k = j * w + i;
            if g.solid[k] {
                continue;
            }
            let x = coerce(i as f32 - d * l.u[k], 0.5, nfx + 0.5);
            let y = coerce(j as f32 - d * l.v[k], 0.5, nfy + 0.5);
            dst[k] = sample(src, w, wy, x, y);
            if let Some((lo, hi)) = bound.as_mut() {
                let i0 = coerce_i(x as i32, 0, w as i32 - 2) as usize;
                let j0 = coerce_i(y as i32, 0, wy as i32 - 2) as usize;
                let a = src[j0 * w + i0];
                let b = src[j0 * w + i0 + 1];
                let c = src[(j0 + 1) * w + i0];
                let e = src[(j0 + 1) * w + i0 + 1];
                lo[k] = jm::min(jm::min(a, b), jm::min(c, e));
                hi[k] = jm::max(jm::max(a, b), jm::max(c, e));
            }
        }
    }
}
