//! 🟩 Readings: numbers measured from the stuff on a shape, for sound, light and wires to read.
//! Each reads only open cells.

use crate::blocks::field::Liquid;
use crate::blocks::grid::Grid;
use crate::jm;

/// The flow's mean swirl (|curl|), per second.
pub fn swirl_mean(g: &Grid, l: &Liquid) -> f32 {
    let (nx, ny, w) = (g.nx, g.ny, g.w);
    let (u, v) = (&l.u, &l.v);
    let mut sum = 0f32;
    let mut cnt = 0i32;
    for j in 1..=ny {
        for i in 1..=nx {
            let c = j * w + i;
            if g.solid[c] {
                continue;
            }
            sum += ((v[c + 1] - v[c - 1]) - (u[c + w] - u[c - w])).abs() / (2.0 * g.h);
            cnt += 1;
        }
    }
    if cnt > 0 {
        sum / cnt as f32
    } else {
        0.0
    }
}

/// How hard the flow squeezes and parts on average (|divergence|), per second.
pub fn squeeze_mean(g: &Grid, l: &Liquid) -> f32 {
    let (nx, ny, w) = (g.nx, g.ny, g.w);
    let (u, v, solid) = (&l.u, &l.v, &g.solid);
    let mut sum = 0f32;
    let mut cnt = 0i32;
    for j in 1..=ny {
        for i in 1..=nx {
            let c = j * w + i;
            if solid[c] {
                continue;
            }
            let ur = if solid[c + 1] { -u[c] } else { u[c + 1] };
            let ul = if solid[c - 1] { -u[c] } else { u[c - 1] };
            let vu = if solid[c + w] { -v[c] } else { v[c + w] };
            let vd = if solid[c - w] { -v[c] } else { v[c - w] };
            sum += (ur - ul + vu - vd).abs() / (2.0 * g.h);
            cnt += 1;
        }
    }
    if cnt > 0 {
        sum / cnt as f32
    } else {
        0.0
    }
}

/// How much of `f` there is in all, each cell's share weighed by `weight` (the depth, for ink).
pub fn total(g: &Grid, f: &[f32], weight: &[f32]) -> f32 {
    let mut sum = 0f32;
    for k in 0..g.w * g.wy {
        if !g.solid[k] {
            sum += f[k] * weight[k];
        }
    }
    sum
}

/// The highest value of `f` in any open cell (0 when none is higher).
pub fn top(g: &Grid, f: &[f32]) -> f32 {
    let mut top = 0f32;
    for c in 0..g.w * g.wy {
        if !g.solid[c] {
            top = jm::max(top, f[c]);
        }
    }
    top
}
