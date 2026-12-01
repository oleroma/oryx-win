//! 🟥 Carried by walls: where a moving part of the shape sweeps through the liquid, the liquid is
//! dragged along with it (35 % of the way to the part's own speed each step).

use crate::blocks::field::Liquid;
use crate::blocks::grid::{Domain, Grid};
use crate::blocks::shape::DotShape;

/// Drags the flow in each open cell a part of `dot` moved through toward that part's speed (its move
/// since last step times `idt`, one over the frame's seconds).
pub fn carried(g: &Grid, l: &mut Liquid, dot: &mut DotShape, domain: Option<&Domain>, idt: f32) {
    let (nx, ny, w) = (g.nx, g.ny, g.w);
    for j in 1..=ny {
        for c0 in 1..=nx {
            let c = j * w + c0;
            if g.solid[c] {
                continue;
            }
            if dot.part_move(domain, g.at(c0), g.at_y(j)) {
                l.u[c] += (dot.kx * idt - l.u[c]) * 0.35;
                l.v[c] += (dot.ky * idt - l.v[c]) * 0.35;
            }
        }
    }
}
