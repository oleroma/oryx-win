//! The liquid's input for the graphics chip's liquid (`engine::gpu::liquid`): the grid fitted to
//! the shape, which cells are walls, and what pushes the liquid this step, worked out here as the
//! liquid on the processor does, without moving it, and the shallows under the text.

use super::*;

/// What the graphics chip's liquid gave back after a step, on the grid [`FluidCore::feed`] fitted
/// (`cols` × `rows` cells, the walls' ring included, row by row).
/// What the graphics chip's sparkles and readings take from a step's input, as the processor's
/// liquid has them after [`FluidCore::feed`] ([`FluidCore::chip_sparkles`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SparklePlan {
    /// How many flakes, 0 with sparkles off.
    pub want: usize,
    /// The glints map's cells across and down, and a cell's size (radii).
    pub cols: usize,
    pub rows: usize,
    pub cell: f32,
    /// Twinkle, a flake's room from the wall (radii), the half vector.
    pub twinkle: f32,
    pub room: f32,
    pub half: [f32; 3],
    /// The sound's pan's half width (radii), a shape's (true) or the dot's.
    pub pan: f32,
    pub shape: bool,
    /// The shallows' cover a flake can't pass (above 1: none).
    pub edge: f32,
    /// Where ink pours (radii), whether the rim's push is measured, the shape's turn.
    pub pour: [f32; 2],
    pub want_push: bool,
    pub angle: f32,
}

pub struct ChipBack<'a> {
    pub cols: usize,
    pub rows: usize,
    /// Four floats a cell: the depth over the rest depth, the flow across and down (radii a
    /// second), and one unused.
    pub flow: &'a [f32],
    /// The maps as the chip drew them, four bytes a cell (RGBA): flow, dye (premultiplied) and
    /// height.
    pub liquid: &'a [u8],
    pub ink: &'a [u8],
    pub height: &'a [u8],
}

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
    /// How much of each cell the text's shallows cover now (0 open, 1 fully), row by row: the
    /// floor rises there (see [`crate::blocks::push::shallows`]). `None`: no shallows.
    pub cover: Option<&'a [f32]>,
    /// Where the grid's middle is on the last step's (radii): a shape that changed on one side.
    pub shift: [f32; 2],
    /// The liquid starts afresh, as asked, or as another kind of shape does (a dot, or a shape of
    /// its own). A new size doesn't: the liquid goes on where it was.
    pub fresh: bool,
    /// The step's length, seconds.
    pub dt: f32,
}

impl FluidCore {
    /// Step `i`'s input as the graphics chip's liquid takes it: the grid sized and fitted to
    /// `i`'s shape, its walls, and the pushes of the drift, the shape's moving, the finger and
    /// bursts (all the step's ticks at once). The liquid here doesn't move.
    pub fn feed(&mut self, i: &FluidInput) -> Feed<'_> {
        let mut o = std::mem::take(&mut self.feed_out);
        // The processor's own flow stands still here: what the walls that moved leave in it is
        // their push, this step's alone.
        for f in [
            &mut self.liquid.u,
            &mut self.liquid.v,
            &mut self.liquid.flow_u,
            &mut self.liquid.flow_v,
        ] {
            f.fill(0.0);
        }
        let refit = match (&self.domain, &i.domain) {
            (Some(had), Some(d)) => !std::sync::Arc::ptr_eq(had, d),
            _ => false,
        };
        let fresh = i.fresh || self.domain.is_some() != i.domain.is_some();
        self.begin(i, &mut o);
        self.feed_out = o;
        if fresh {
            self.chip_flow = (0.0, 0.0);
        }
        let dt = coerce(i.dt, 0.001, Self::MAX_DT);
        // The dot's grid reaches as far as its tail and drop do, as on the processor.
        if self.domain.is_none() {
            self.reach_in_steps(i, dt);
        }
        self.wall(
            i.shape, i.squash, i.angle, i.cx, i.cy, i.r, &i.parts, i.part_n,
        );
        self.ink.near_known = false;
        let rr = jm::max(i.r, 1.0);
        self.last_vx = i.body_vx / rr;
        self.last_vy = i.body_vy / rr;
        let n = self.g.w * self.g.wy;
        for (flow, push) in [
            (&mut self.liquid.flow_u, &mut self.liquid.u),
            (&mut self.liquid.flow_v, &mut self.liquid.v),
        ] {
            flow[..n].copy_from_slice(&push[..n]);
            push[..n].fill(0.0);
        }
        // The drift, the slow wander that never stops: what it adds to the flow this step.
        if i.drift_x != 0.0 || i.drift_y != 0.0 {
            let l = &mut self.liquid;
            self.drift.run(
                &self.g,
                l,
                self.domain.as_deref(),
                i.drift_x,
                i.drift_y,
                i.drift_way,
                dt,
            );
            for k in 0..n {
                l.flow_u[k] += l.u[k];
                l.flow_v[k] += l.v[k];
            }
            l.u[..n].fill(0.0);
            l.v[..n].fill(0.0);
        }
        self.liquid.u0.fill(0.0);
        self.liquid.v0.fill(0.0);
        self.driven(i, rr);
        if i.look.motion.slosh > 0.0 {
            self.shaken(i, 0, i.tick_n as i32, dt, rr);
        }
        self.burst(i, dt);
        // The shallows under the text, risen toward where it lies now; on a liquid already
        // running they ease in and out over Rise time, whatever the grid does.
        self.shallows.carry = !fresh;
        self.shallows_rise(i, dt);
        for k in 0..n {
            self.liquid.flow_u[k] += self.liquid.u0[k] * dt;
            self.liquid.flow_v[k] += self.liquid.v0[k] * dt;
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
            cover: (self.shallows.on && self.shallows.now.len() >= n)
                .then(|| &self.shallows.now[..n]),
            shift: if refit {
                [i.shift_x, i.shift_y]
            } else {
                [0.0; 2]
            },
            fresh,
            dt,
        }
    }

    /// How fast the whole liquid on the graphics chip flows (its mean, radii a second), as last
    /// read back: what the next [`FluidCore::feed`]'s sloshing is held to.
    pub fn flows(&mut self, flow: [f32; 2]) {
        self.chip_flow = (flow[0], flow[1]);
    }

    /// The dot's grid reaching as far as its parts do, as [`FluidCore::step`]'s does, but a step
    /// at a time (REACH_STEP): the liquid on the graphics chip is carried onto a new grid each
    /// time it changes ([`crate::gpu::liquid`]), and carried every frame, a tail's opening and
    /// closing blurred it. It is out as far as the tail at once, and back once the tail has been
    /// in for a while.
    fn reach_in_steps(&mut self, i: &FluidInput, dt: f32) {
        let want = self.wanted_reach(i);
        self.eased_reach = jm::max(want, self.eased_reach);
        self.eased_reach += (want - self.eased_reach) * jm::min(1.0, dt * 3.0);
        let step_for = |r: f32| {
            let n = ((r / Self::MIN_R).ln() / REACH_STEP.ln() - 1e-3).ceil();
            jm::min(Self::MIN_R * REACH_STEP.powf(n.max(0.0)), Self::MAX_R)
        };
        let out = step_for(want);
        // Back to a step only with room to spare in it: a tail that lies about as far as one
        // reaches doesn't take the grid to and fro.
        let roomy = if want > Self::MIN_R {
            step_for(want * REACH_SPARE)
        } else {
            out
        };
        let back = jm::max(roomy, step_for(self.eased_reach / REACH_SPARE));
        let r = if out > self.g.r {
            out
        } else {
            jm::min(self.g.r, back)
        };
        self.reaches(r, false);
    }
}

/// How much further each step of the dot's grid reaches than the one before, and how much
/// room to spare a step has (its share more) before the grid goes back to it.
const REACH_STEP: f32 = 1.2;
const REACH_SPARE: f32 = 1.05;

impl FluidCore {
    /// The sparkles the graphics chip carries for step `i` (after [`FluidCore::feed`] for it):
    /// as many as the processor's liquid would (`sparkles.rs`' particles), on its glints grid.
    pub fn chip_sparkles(&self, i: &FluidInput) -> SparklePlan {
        let f = i.look;
        let share = i.sparkles;
        let want = if f.brightness <= 0.0 || share <= 0.0 || f.density <= 0.0 {
            0
        } else if self.domain.is_some() {
            coerce_i(
                (260.0 * f.density * share * self.area / Self::PI_F) as i32,
                20,
                (Self::DOMAIN_MAXP as f32 * share.max(1.0)) as i32,
            ) as usize
        } else {
            coerce_i((260.0 * f.density * share) as i32, 20, Self::MAXP as i32) as usize
        };
        let lv = coerce(self.shallows.level, shallows::THINNEST, 1.0);
        let edge = if self.shallows.on && lv < shallows::FLAKE_DEPTH {
            (1.0 - shallows::FLAKE_DEPTH) / (1.0 - lv)
        } else {
            2.0
        };
        SparklePlan {
            want,
            cols: self.gcols,
            rows: self.grows,
            cell: self.gcell,
            twinkle: f.twinkle,
            room: 0.03 * f.size,
            half: [f.half_x, f.half_y, f.half_z],
            pan: self.domain.as_ref().map_or(1.0, |d| d.half_x),
            shape: self.domain.is_some(),
            edge,
            pour: [self.pour_x, self.pour_y],
            want_push: i.want_push,
            angle: i.angle,
        }
    }

    /// What step `i` gives besides the chip's own readings ([`FluidCore::report`] less what the
    /// flow says: its grid, its reach), into `o`; the maps stay on the chip.
    pub fn report_chip(&self, o: &mut FluidOutput) {
        o.glints_drawn = false;
        o.height_drawn = false;
        o.liquid_drawn = false;
        o.ink_drawn = false;
        o.cells = self.g.n as i32;
        o.reach = self.g.r;
        o.reach_x = self.g.rx;
        o.reach_y = self.g.ry;
        o.cells_x = self.g.nx as i32;
        o.cells_y = self.g.ny as i32;
        o.glint_cols = self.gcols as i32;
        o.glint_rows = self.grows as i32;
        o.glint_cell = self.gcell;
    }

    /// What the graphics chip's liquid gave back for step `i` ([`ChipBack`], after
    /// [`FluidCore::feed`] for the same step) into `o`, as the processor's liquid gives it: its
    /// maps (ARGB, the dye's straight, not premultiplied), the sparkles carried by its flow, and
    /// the readings of its flow (how fast, how it turns, where it pushes the rim) and of its dye
    /// (how fast it still changes). The maps keep the chip's meaning: the dye map holds the
    /// liquids mixed (the look's `wdy` 1).
    pub fn read_chip(&mut self, i: &FluidInput, back: &ChipBack<'_>, o: &mut FluidOutput) {
        o.glints_drawn = false;
        o.glint_n = 0;
        o.wall_n = 0;
        o.height_drawn = false;
        o.liquid_drawn = false;
        o.ink_drawn = false;
        let n = self.g.w * self.g.wy;
        let cells = back.cols * back.rows;
        if cells != n
            || back.flow.len() < 4 * n
            || [back.liquid, back.ink, back.height]
                .iter()
                .any(|m| m.len() < 4 * n)
        {
            return;
        }
        // A shape's grid (an app's own outline, Oryx's pill) can hold more cells than a dot's
        // maps: they grow to it (once), or nothing came back for any shape but the dot.
        for m in [&mut o.liquid, &mut o.ink, &mut o.height] {
            if m.len() < n {
                m.resize(n, 0);
            }
        }
        let f = i.look;
        let dt = coerce(i.dt, 0.001, Self::MAX_DT);
        self.time = (self.time + dt) % 600.0;
        let l = &mut self.liquid;
        for c in 0..n {
            let s = &back.flow[4 * c..4 * c + 4];
            self.depth.dep[c] = s[0];
            (l.u[c], l.v[c]) = (s[1], s[2]);
        }
        self.without_squeeze();
        o.cells = self.g.n as i32;
        if f.brightness > 0.0 {
            // The chip's layer always squeezes: they ride its flow without that.
            let riding = FluidLook {
                compress: f.compress.max(1.0),
                ..f
            };
            self.particles(dt, &riding, o);
        }
        let argb = |m: &[u8], c: usize| {
            let p = &m[4 * c..4 * c + 4];
            i32::from_be_bytes([p[3], p[0], p[1], p[2]])
        };
        for c in 0..n {
            // Its alpha as the processor's (255): the shear the chip's water remembers can't
            // ride an app's premultiplied bitmap (Android scales the flow by it).
            o.liquid[c] = argb(back.liquid, c) | (0xFF << 24);
            o.height[c] = argb(back.height, c);
            let p = &back.ink[4 * c..4 * c + 4];
            let a = p[3];
            // How solid its dye shows as the processor's: its share of dye times how deep the
            // water is here (the processor carries the dye's amount, so a heap shows darker and
            // thinned water paler; the chip's share alone left the goo one even colour, its
            // swirls unseen: Swipely 2026-12-15).
            let shown = if a == 0 {
                0
            } else {
                let deep = Self::amount_of(a as f32 / 255.0) * self.depth.dep[c].max(0.0);
                (Self::alpha_of(deep) * 255.0).round().clamp(1.0, 255.0) as u8
            };
            let straight = |v: u8| {
                if a == 0 {
                    0
                } else {
                    ((v as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8
                }
            };
            o.ink[c] = i32::from_be_bytes([shown, straight(p[0]), straight(p[1]), straight(p[2])]);
        }
        // Outside the liquid each cell shows the nearest liquid's dye, as on the processor
        // ([`FluidCore::dye_out`]): the look reads the dye between cells, and the chip's empty
        // cells (no colour at all) washed the dye out of the goo's rim (Swipely 2026-12-15: the
        // goo pale and pink along its edge where the processor's was even).
        self.near();
        for k in 0..n {
            let s = self.ink.dye_near[k];
            if s >= 0 && s as usize != k {
                o.ink[k] = o.ink[s as usize];
            }
        }
        o.liquid_drawn = true;
        o.height_drawn = true;
        o.ink_drawn = f.ink > 0.0;
        // How fast the dye still changes, of solid water's worth a second, over the open cells.
        let fresh = self.chip_dye.len() != n;
        self.chip_dye.resize(n, 0.0);
        let (mut moved, mut open) = (0f32, 0usize);
        for c in 0..n {
            let p = &back.ink[4 * c..4 * c + 4];
            let dye = [p[0], p[1], p[2], p[3]].map(|v| v as f32 / 255.0);
            let now = dye[3] + (dye[0] + dye[1] + dye[2]) / 3.0;
            if !self.g.solid[c] {
                moved += (now - self.chip_dye[c]).abs();
                open += 1;
            }
            self.chip_dye[c] = now;
        }
        o.ink_unrest = if fresh || open == 0 || !o.ink_drawn {
            0.0
        } else {
            moved / open as f32 / dt
        };
        self.top_now = self.top_speed();
        self.read_flow(o);
        self.flows([o.flow_x, o.flow_y]);
        self.report(i, o);
    }
}

impl FluidCore {
    /// The flow without its squeeze, into `su` and `sv`: the chip's flow heaps and thins the
    /// layer, and what does that (its divergence) taken out leaves how the water turns and runs
    /// along, which the sparkles ride (as on the processor, [`FluidLook::compress`]): riding the
    /// squeeze too, they gathered in strings where the water heaped (Swipely 2026-12-15).
    fn without_squeeze(&mut self) {
        const SWEEPS: usize = 60;
        let (w, wy, h) = (self.g.w, self.g.wy, self.g.h);
        let n = w * wy;
        let solid = &self.g.solid;
        let (u, v) = (&self.liquid.u, &self.liquid.v);
        let open = |c: usize| !solid[c];
        let mut div = vec![0f32; n];
        for j in 1..wy - 1 {
            for i in 1..w - 1 {
                let c = j * w + i;
                if !open(c) {
                    continue;
                }
                // A wall's side carries nothing through it.
                let side = |q: usize, f: &[f32]| if open(q) { f[q] } else { -f[c] };
                div[c] =
                    (side(c + 1, u) - side(c - 1, u) + side(c + w, v) - side(c - w, v)) / (2.0 * h);
            }
        }
        // ∇²p = div, by sweeps (a wall's p is its open neighbour's: nothing pushes through it).
        let mut p = vec![0f32; n];
        let mut q = vec![0f32; n];
        for _ in 0..SWEEPS {
            for j in 1..wy - 1 {
                for i in 1..w - 1 {
                    let c = j * w + i;
                    if !open(c) {
                        continue;
                    }
                    let at = |k: usize| if open(k) { p[k] } else { p[c] };
                    q[c] = (at(c + 1) + at(c - 1) + at(c + w) + at(c - w) - h * h * div[c]) / 4.0;
                }
            }
            std::mem::swap(&mut p, &mut q);
        }
        let l = &mut self.liquid;
        for c in 0..n {
            (l.su[c], l.sv[c]) = (l.u[c], l.v[c]);
        }
        for j in 1..wy - 1 {
            for i in 1..w - 1 {
                let c = j * w + i;
                if !open(c) {
                    continue;
                }
                let at = |k: usize| if open(k) { p[k] } else { p[c] };
                l.su[c] -= (at(c + 1) - at(c - 1)) / (2.0 * h);
                l.sv[c] -= (at(c + w) - at(c - w)) / (2.0 * h);
            }
        }
    }
}
