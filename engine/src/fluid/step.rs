//! One step of the liquid: the frame's input taken in (its shape, rim, ticks, finger), the flow
//! stepped on its own clock, then its pictures drawn and what it does read out.

use super::*;

impl FluidCore {
    /// One step of `i`'s length for the goo dot as `i` has it, its maps drawn into `o`.
    pub fn step(&mut self, i: &FluidInput, o: &mut FluidOutput) {
        let f = i.look;
        let fresh = self.begin(i, o);
        let dt = coerce(i.dt, 0.001, Self::MAX_DT);
        if self.domain.is_none() {
            self.reach(i, dt, f.reads());
        }
        let rim_moves = self.rims(i, dt, fresh);
        self.wall(
            i.shape, i.squash, i.angle, i.cx, i.cy, i.r, &i.parts, i.part_n,
        );
        self.ink.near_known = false;
        self.time = (self.time + dt) % 600.0;
        let rr = jm::max(i.r, 1.0);
        self.last_vx = i.body_vx / rr;
        self.last_vy = i.body_vy / rr;
        let sheds = f.brightness > 0.0 && f.cloud > 0.0 && f.flake_glow != 0.0;
        if sheds {
            self.crowds(true);
        }
        let (steps, h) = self.clock(i, dt, fresh);
        let ww = self.g.w * self.g.wy;
        let tick_n = i.tick_n as i32;
        for s in 0..steps.max(1) {
            let lo = s.min(tick_n);
            let hi = if s >= steps - 1 {
                tick_n
            } else {
                (s + 1).min(tick_n)
            };
            self.liquid.u0.fill(0.0);
            self.liquid.v0.fill(0.0);
            if f.motion.slosh > 0.0 {
                self.shaken(i, lo, hi, dt, rr);
            }
            if s == 0 {
                self.burst(i, dt);
                self.driven(i, rr);
            }
            for k in 0..ww {
                self.liquid.flow_u[k] += self.liquid.u0[k] * dt;
                self.liquid.flow_v[k] += self.liquid.v0[k] * dt;
            }
            if s < steps {
                let parts = self.wave_parts(&f, h);
                for _ in 0..parts {
                    self.flow(i, h / parts as f32, dt, rim_moves);
                }
            }
        }
        self.pictures(i, dt, fresh, sheds, o);
        self.read_flow(o);
        self.report(i, o);
    }

    /// The start of a step: `o` cleared, the grid sized and fitted to `i`'s shape, and the flow
    /// stilled when `i` starts afresh. Whether it does.
    pub(super) fn begin(&mut self, i: &FluidInput, o: &mut FluidOutput) -> bool {
        o.glints_drawn = false;
        o.glint_n = 0;
        o.wall_n = 0;
        o.height_drawn = false;
        o.liquid_drawn = false;
        o.ink_drawn = false;
        self.region = i.region.clone();
        self.sparkle_share = i.sparkles;
        let dot_was = self.domain.is_none();
        if i.cells != self.g.n as i32 || dot_was != i.domain.is_none() {
            self.domain = None;
            self.resize(i.cells, i.domain.is_some());
        }
        self.since_fit += i.dt;
        if let Some(d) = &i.domain {
            if !self
                .domain
                .as_ref()
                .is_some_and(|had| std::sync::Arc::ptr_eq(had, d))
                || self.most != i.most_cells
                || self.cell != i.cell
            {
                self.fit(d, i);
            }
            let len = self.g.w * self.g.wy;
            for map in [&mut o.height, &mut o.liquid, &mut o.ink] {
                if map.len() < len {
                    map.resize(len, 0);
                }
            }
        }
        self.pour_x = i.pour_x;
        self.pour_y = i.pour_y;
        o.cells = self.g.n as i32;
        let fresh = i.fresh || self.resized;
        self.resized = false;
        if fresh {
            for a in [
                &mut self.liquid.u,
                &mut self.liquid.v,
                &mut self.liquid.su,
                &mut self.liquid.sv,
                &mut self.liquid.flow_u,
                &mut self.liquid.flow_v,
            ] {
                a.fill(0.0);
            }
            self.depth.dep.fill(1.0);
            self.depth.hgt.fill(0.0);
        }
        fresh
    }

    /// The rim's four lobes from `i`, and how fast each moves. Whether any does.
    pub(super) fn rims(&mut self, i: &FluidInput, dt: f32, fresh: bool) -> bool {
        let mut rim_moves = false;
        self.dot.head_rimmed = false;
        for k in 0..4 {
            let a = i.rim[k];
            self.rim_rate[k] = if self.rim_known && !fresh && !i.forget {
                (a - self.prev_rim[k]) / dt
            } else {
                0.0
            };
            self.prev_rim[k] = a;
            self.dot.head_rim[k] = a;
            if a != 0.0 {
                self.dot.head_rimmed = true;
            }
            if self.rim_rate[k].abs() > 1e-3 {
                rim_moves = true;
            }
        }
        self.rim_known = true;
        rim_moves
    }

    /// How many flow steps this frame of `dt` takes (at most 4), and how long each is.
    pub(super) fn clock(&mut self, i: &FluidInput, dt: f32, fresh: bool) -> (i32, f32) {
        if fresh {
            self.flow_acc = dt % Self::FLOW_S;
            if self.flow_acc > Self::FLOW_S - 1e-4 {
                self.flow_acc = 0.0;
            }
            return (1, dt);
        }
        if i.slow > 1.0 {
            self.flow_acc = 0.0;
            return (1, dt);
        }
        self.flow_acc += dt;
        let steps = (((self.flow_acc + 1e-4) / Self::FLOW_S) as i32).min(4);
        self.flow_acc = jm::max(self.flow_acc - steps as f32 * Self::FLOW_S, 0.0);
        (steps, Self::FLOW_S)
    }

    /// The box's speeding up in ticks `lo..hi`, felt by the liquid: sloshing in a shape, and a
    /// push with eddies (the dot's) or carried tile by tile (a shape's).
    pub(super) fn shaken(&mut self, i: &FluidInput, lo: i32, hi: i32, dt: f32, rr: f32) {
        let m = i.look.motion;
        let share = Self::TICK / dt;
        let eddy = crate::tune::get(crate::tune::K::EDDY_TURN);
        let churn = (1.0 - eddy) + eddy * jm::max(m.turbulence, 0.0) / Self::TURBULENCE;
        // The liquid's mean flow, for how fast sloshing has it running.
        let sloshes = i.move_slosh > 0.0 && self.domain.is_some();
        let lag = if sloshes && hi > lo {
            self.mean_flow()
        } else {
            (0.0, 0.0)
        };
        for t in lo..hi {
            let acc_x = i.tick_ax[t as usize] / rr;
            let acc_y = i.tick_ay[t as usize] / rr;
            if sloshes {
                self.slosh_tick((i.move_slosh, i.push_unit), acc_x, acc_y, lag, share);
            }
            let al = jm::hypot(acc_x, acc_y);
            if al <= 1.0 {
                continue;
            }
            let k = jm::min(al, Self::MOST_ACC) * m.slosh * Self::SHAKE * share;
            let dx = -acc_x / al;
            let dy = -acc_y / al;
            if let Some(d) = self.domain.clone() {
                // A shape wider than the dot: the push is felt all through it, a dot's
                // worth of liquid at a time (the dot's own push and eddies, tile by tile),
                // not only round its middle.
                if i.move_swirls > 0.0 {
                    self.carry_tiles(&d, (dx, dy), k * i.move_swirls, al, churn, i.swirl_width);
                }
                continue;
            }
            self.shake_dot(dx, dy, k, al, churn, i.swirl_width);
        }
    }

    /// Sloshing: the whole liquid lags the box (radii a second squared against its speeding
    /// up), added to the flow like any push. A liquid this thin only takes so much:
    /// SLOSH_GAIN of the box's acceleration, easing into SLOSH_MOST, so a hard drag rocks it
    /// hard but never floods the maps. `amount` past 1 makes it all stronger: more of the box's
    /// speeding up, a higher most, and a faster run.
    pub(super) fn slosh_tick(
        &mut self,
        (amount, unit): (f32, f32),
        acc_x: f32,
        acc_y: f32,
        lag: (f32, f32),
        share: f32,
    ) {
        let ms = coerce(amount, 0.0, Self::SLOSH_MOST_AMOUNT);
        let al = jm::hypot(acc_x, acc_y);
        let felt = jm::soft_limit(
            al * Self::SLOSH_GAIN * ms,
            Self::SLOSH_MOST * unit * jm::max(ms, 1.0),
            1.0,
        );
        let (dx, dy) = if al > 0.0 {
            (-acc_x / al, -acc_y / al)
        } else {
            (0.0, 0.0)
        };
        // And it runs only so fast against its walls: the push fades out as the liquid's mean
        // flow that way nears SLOSH_RUN (a second, of `unit` radii each).
        let run = jm::max(lag.0 * dx + lag.1 * dy, 0.0);
        let felt = felt * jm::max(1.0 - run / (Self::SLOSH_RUN * unit * jm::max(ms, 1.0)), 0.0);
        // A tick is the box speeding up for TICK seconds (as the dot's are): its push, spread
        // over this step.
        let (sx, sy) = (dx * felt * share, dy * felt * share);
        for k in 0..self.g.w * self.g.wy {
            if !self.g.solid[k] {
                self.liquid.u0[k] += sx;
                self.liquid.v0[k] += sy;
            }
        }
    }

    /// The dot shaken `k` hard the way (`dx`, `dy`): one push off its middle and a few eddies,
    /// more the harder the box sped up (`al`), `width` radii wide on average.
    pub(super) fn shake_dot(&mut self, dx: f32, dy: f32, k: f32, al: f32, churn: f32, width: f32) {
        self.splat(
            dx * 0.45 * Self::WALL,
            dy * 0.45 * Self::WALL,
            0.5 * Self::WALL,
            dx * k,
            dy * k,
        );
        let sized = width / FluidInput::SWIRL_WIDTH;
        let eddies = tiles::as_many(2 + (jm::min(al, Self::MOST_ACC) / 150.0) as i32, sized);
        for _ in 0..eddies {
            let a = self.random.next_float() * 2.0 * PI_F;
            let d = jm::sqrt(self.random.next_float()) * 0.7 * Self::WALL;
            let turn = if self.random.next_boolean() {
                1.0
            } else {
                -1.0
            };
            let ex = jm::cos(a) * d;
            let ey = jm::sin(a) * d;
            let es = (0.2 + self.random.next_float() * 0.2) * Self::WALL * sized;
            let ek = k * 0.8 * churn * turn * (0.5 + self.random.next_float());
            self.vortex(ex, ey, es, ek);
        }
    }

    /// A burst of swirls all through a shape, `i.swirl_burst` strong, the way a random angle.
    pub(super) fn burst(&mut self, i: &FluidInput, dt: f32) {
        let m = i.look.motion;
        if !(i.swirl_burst > 0.0 && m.slosh > 0.0) {
            return;
        }
        let Some(d) = self.domain.clone() else {
            return;
        };
        let churn = (1.0 - Self::EDDY_TURN)
            + Self::EDDY_TURN * jm::max(m.turbulence, 0.0) / Self::TURBULENCE;
        let a = self.random.next_float() * 2.0 * PI_F;
        let k = Self::MOST_ACC * m.slosh * Self::SHAKE * (Self::TICK / dt) * i.swirl_burst;
        self.carry_tiles(
            &d,
            (jm::cos(a), jm::sin(a)),
            k,
            Self::MOST_ACC,
            churn,
            i.swirl_width,
        );
    }

    /// The finger on the liquid, pushing it as it moves against the body.
    pub(super) fn driven(&mut self, i: &FluidInput, rr: f32) {
        let m = i.look.motion;
        let (fx, fy) = (i.finger_x, i.finger_y);
        if fx.is_nan() || fy.is_nan() || !(m.drive > 0.0) {
            return;
        }
        let mut lx = (fx - i.cx) / rr;
        let mut ly = (fy - i.cy) / rr;
        let ll = jm::hypot(lx, ly);
        let outside = match &self.domain {
            Some(d) => d.at(lx, ly) > 0.0,
            None => {
                if ll > 0.9 * self.g.r {
                    lx *= 0.9 * self.g.r / ll;
                    ly *= 0.9 * self.g.r / ll;
                }
                ll > self.g.r
            }
        };
        let near = if outside { 0.4 } else { 1.0 };
        let mvx = i.finger_vx / rr - self.last_vx;
        let mvy = i.finger_vy / rr - self.last_vy;
        self.splat(
            lx,
            ly,
            Self::FINGER_REACH * i.finger_width,
            mvx * m.drive * 0.8 * near,
            mvy * m.drive * 0.8 * near,
        );
    }

    /// After the flow: the sparkles, the ink's picture, the flow's and the surface's.
    pub(super) fn pictures(
        &mut self,
        i: &FluidInput,
        dt: f32,
        fresh: bool,
        sheds: bool,
        o: &mut FluidOutput,
    ) {
        let f = i.look;
        if f.compress <= 0.0 && self.depth.deep {
            self.depth.dep.fill(1.0);
            self.depth.deep = false;
        }
        if f.brightness > 0.0 {
            self.particles(dt, &f, o);
        }
        if f.reads() {
            self.ink_picture(i, dt, fresh, o);
        } else {
            o.ink_unrest = 0.0;
        }
        if f.reads() || f.brightness > 0.0 || f.flow_glow || f.flow_clear {
            self.flow_picture(if sheds { f.cloud } else { 0.0 }, f.soft_edges, o);
        }
        if f.surface_from_liquid > 0.0 || f.see_through > 0.0 || f.depth_glow {
            self.height(dt, &f, o);
        }
    }

    /// The ink's picture: every step on the dot, every INK_EVERY steps in a shape (the one
    /// drawn last stands in between).
    pub(super) fn ink_picture(
        &mut self,
        i: &FluidInput,
        dt: f32,
        fresh: bool,
        o: &mut FluidOutput,
    ) {
        let f = i.look;
        let grid = (self.g.w, self.g.wy);
        self.ink.ink_wait += dt;
        let due = self.domain.is_none()
            || fresh
            || !self.ink.ink_set
            || grid != self.ink.ink_grid
            || self.ink.ink_wait >= Self::INK_EVERY * dt - 1e-6;
        if !due {
            o.ink_drawn = f.ink > 0.0;
            return;
        }
        let wait = if self.domain.is_none() {
            dt
        } else {
            self.ink.ink_wait
        };
        self.ink.ink_wait = 0.0;
        self.ink.ink_grid = grid;
        self.paint(wait, &f, i, fresh, o);
    }

    /// What the flow does as a whole, read over its open cells into `o`: its mean, its turning,
    /// its energy, and the flow round where ink pours.
    pub(super) fn read_flow(&self, o: &mut FluidOutput) {
        let (nx, ny, w) = (self.g.nx, self.g.ny, self.g.w);
        let (u, v) = (&self.liquid.u, &self.liquid.v);
        let mut turn = 0f32;
        let mut sum_u = 0f32;
        let mut sum_v = 0f32;
        let mut open = 0i32;
        let mut core_u = 0f32;
        let mut core_v = 0f32;
        let mut core_n = 0i32;
        let mut kin = 0f32;
        let mut curl_sum = 0f32;
        let mut shear_sum = 0f32;
        for j in 1..=ny {
            for c0 in 1..=nx {
                let c = j * w + c0;
                if self.g.solid[c] {
                    continue;
                }
                let dvx = v[c + 1] - v[c - 1];
                let duy = u[c + w] - u[c - w];
                let dux = u[c + 1] - u[c - 1];
                let dvy = v[c + w] - v[c - w];
                turn += dvx - duy;
                curl_sum += (dvx - duy).abs();
                shear_sum += jm::hypot(dux - dvy, duy + dvx);
                sum_u += u[c];
                sum_v += v[c];
                kin += u[c] * u[c] + v[c] * v[c];
                open += 1;
                let x = self.g.at(c0) - self.pour_x;
                let y = self.g.at_y(j) - self.pour_y;
                if x * x + y * y < 0.25 {
                    core_u += u[c];
                    core_v += v[c];
                    core_n += 1;
                }
            }
        }
        let h2 = 2.0 * self.g.h;
        let per = |sum: f32, n: i32| if n > 0 { sum / n as f32 } else { 0.0 };
        o.core_x = per(core_u, core_n);
        o.core_y = per(core_v, core_n);
        o.kinetic = per(kin, open);
        o.curl = per(curl_sum / h2, open);
        o.shear = per(shear_sum / h2, open);
        o.swirl = per(-0.5 * turn / h2, open);
        o.flow_x = per(sum_u, open);
        o.flow_y = per(sum_v, open);
    }

    /// The grid's size and reach, and the walls' push when `i` wants it, into `o`.
    pub(super) fn report(&self, i: &FluidInput, o: &mut FluidOutput) {
        o.top = self.top_now;
        o.reach = self.g.r;
        o.reach_x = self.g.rx;
        o.reach_y = self.g.ry;
        o.cells_x = self.g.nx as i32;
        o.cells_y = self.g.ny as i32;
        o.glint_cols = self.gcols as i32;
        o.glint_rows = self.grows as i32;
        o.glint_cell = self.gcell;
        o.push = [0.0; 6];
        if i.want_push {
            self.measure_push(&mut o.push, i.angle);
        }
    }
}
