//! The liquid's input for the graphics chip's liquid (`engine::gpu::liquid`): the grid fitted to
//! the shape, which cells are walls, and what pushes the liquid this step, worked out here as the
//! liquid on the processor does, without moving it.

use super::*;

/// One step's input for the graphics chip, from [`FluidCore::feed`].
pub struct Feed<'a> {
    /// Cells across and down, the outer ring of walls included.
    pub cols: usize,
    pub rows: usize,
    /// A cell's size, radii; the grid reaches `rx` and `ry` radii each way of the middle (its
    /// open cells, the walls' ring outside that).
    pub h: f32,
    pub rx: f32,
    pub ry: f32,
    /// The walls, row by row.
    pub solid: &'a [bool],
    /// What pushes the flow this step, radii a second added to each cell, across and down.
    pub push_u: &'a [f32],
    pub push_v: &'a [f32],
    /// The liquid starts afresh (new shape size, or asked).
    pub fresh: bool,
    /// The step's length, seconds.
    pub dt: f32,
}

impl FluidCore {
    /// Step `i`'s input as the graphics chip's liquid takes it: the grid sized and fitted to
    /// `i`'s shape, its walls, and the pushes of the shape's moving, the finger and bursts (all
    /// the step's ticks at once). The liquid here doesn't move.
    pub fn feed(&mut self, i: &FluidInput) -> Feed<'_> {
        let mut o = std::mem::take(&mut self.feed_out);
        let fresh = self.begin(i, &mut o);
        self.feed_out = o;
        let dt = coerce(i.dt, 0.001, Self::MAX_DT);
        self.wall(
            i.shape, i.squash, i.angle, i.cx, i.cy, i.r, &i.parts, i.part_n,
        );
        let rr = jm::max(i.r, 1.0);
        self.last_vx = i.body_vx / rr;
        self.last_vy = i.body_vy / rr;
        self.liquid.u0.fill(0.0);
        self.liquid.v0.fill(0.0);
        if i.look.motion.slosh > 0.0 {
            self.shaken(i, 0, i.tick_n as i32, dt, rr);
        }
        self.burst(i, dt);
        self.driven(i, rr);
        let n = self.g.w * self.g.wy;
        for k in 0..n {
            self.liquid.flow_u[k] = self.liquid.u0[k] * dt;
            self.liquid.flow_v[k] = self.liquid.v0[k] * dt;
        }
        Feed {
            cols: self.g.w,
            rows: self.g.wy,
            h: self.g.h,
            rx: self.g.rx,
            ry: self.g.ry,
            solid: &self.g.solid[..n],
            push_u: &self.liquid.flow_u[..n],
            push_v: &self.liquid.flow_v[..n],
            fresh,
            dt,
        }
    }
}
