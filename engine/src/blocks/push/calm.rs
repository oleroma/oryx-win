//! 🟥 Calm: slowly brings everything to rest. Each step the flow keeps `calm` of itself (the recipe
//! works out `calm` from how fast the liquid is, so fast liquid calms at its own pace), and wall cells
//! hold no flow at all.

use crate::blocks::field::Liquid;
use crate::blocks::grid::Grid;

/// Keeps `calm` of the flow (and its squeeze-free part) in open cells, none in wall cells.
pub fn calm(g: &Grid, l: &mut Liquid, calm: f32) {
    let ww = g.w * g.wy;
    for k in 0..ww {
        if g.solid[k] {
            l.u[k] = 0.0;
            l.v[k] = 0.0;
            l.su[k] = 0.0;
            l.sv[k] = 0.0;
        } else {
            l.u[k] *= calm;
            l.v[k] *= calm;
            l.su[k] *= calm;
            l.sv[k] *= calm;
        }
    }
}
