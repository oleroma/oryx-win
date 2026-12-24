//! The flow itself: what pushes it (swirls, walls, the rim, shallows, squeezing), carrying it,
//! calming it, and the pushes it gives back to the walls.

use super::*;

impl FluidCore {
    pub(super) fn flow(&mut self, i: &FluidInput, dt: f32, frame_s: f32, rim_moves: bool) {
        let f = i.look;
        let m = f.motion;
        let ww = self.g.w * self.g.wy;
        self.shallows_rise(i, dt);
        for k in 0..ww {
            self.liquid.u[k] += self.liquid.flow_u[k];
            self.liquid.v[k] += self.liquid.flow_v[k];
            self.liquid.flow_u[k] = 0.0;
            self.liquid.flow_v[k] = 0.0;
        }
        if i.drift_x != 0.0 || i.drift_y != 0.0 {
            self.drift.run(
                &self.g,
                &mut self.liquid,
                self.domain.as_deref(),
                i.drift_x,
                i.drift_y,
                i.drift_way,
                dt,
            );
        }
        let turb = jm::max(m.turbulence, 0.0);
        self.confine(
            crate::tune::get(crate::tune::K::SWIRL_KEEP) + turb * 2.5,
            jm::min(
                crate::tune::get(crate::tune::K::SWIRL_SHARE) + Self::SWIRL_MORE * turb,
                Self::SWIRL_MOST,
            ),
            dt,
        );
        if self.dot.prev_count > 0 {
            let idt = 1.0 / jm::max(frame_s, 0.004);
            walls::carried(
                &self.g,
                &mut self.liquid,
                &mut self.dot,
                self.domain.as_deref(),
                idt,
            );
        }
        if rim_moves && m.slosh > 0.0 {
            let take = m.slosh * jm::min(1.0, dt * 12.0);
            rim::rim_follow(&self.g, &mut self.liquid, &self.rim_rate, take);
        }
        self.grip(
            dt,
            crate::tune::get(crate::tune::K::WALL_GRIP)
                * (1.0 - crate::tune::get(crate::tune::K::WALL_SLIP) * coerce(m.slosh, 0.0, 1.0)),
        );
        if f.compress > 0.0 {
            let stiff = f.stiffness();
            pile::weigh_by(&self.g, &mut self.liquid, &self.depth, dt, stiff);
            self.shallows
                .lift_by(&self.g, &mut self.liquid, &self.depth, i.shallow, dt, stiff);
        }
        self.shallows
            .drag(&self.g, &mut self.liquid, &self.depth, i.shallow_drag, dt);
        self.shallows
            .block(&self.g, &mut self.liquid, i.shallow, dt);
        self.project(&f, dt);
        self.advect(dt);
        if f.compress > 0.0 {
            self.damp(
                crate::tune::get(crate::tune::K::SQUEEZE_DAMP) * coerce(f.compress, 0.0, 1.0),
            );
        }
        self.shallows
            .block(&self.g, &mut self.liquid, i.shallow, dt);
        self.project(&f, dt);
        let top = self.top_speed();
        let e = jm::min(top / 4.0, 1.0);
        let calm = jm::exp(-dt * m.calm_rate(e));
        self.calm_loss = 1.0 - calm * calm;
        calm::calm(&self.g, &mut self.liquid, calm);
        if f.drag > 0.0 || f.viscosity > 0.0 {
            let layer = friction::Friction {
                drag: jm::max(f.drag, 0.0),
                viscosity: jm::max(f.viscosity, 0.0),
                flow_index: f.flow_index,
                shear: f.shear,
                shear_time: f.shear_time,
            };
            friction::friction(&self.g, &mut self.liquid, &layer, dt);
        }
        if f.compress > 0.0 {
            self.pile(dt);
            let take = if i.shallow_rise > 0.0 {
                1.0 - jm::exp(-dt / i.shallow_rise)
            } else {
                1.0
            };
            self.shallows
                .hold(&self.g, &mut self.depth, &mut self.tmp, i.shallow, take);
        }
        self.top_now = top * calm;
    }

    /// The shallows under the text rising to `i`'s floor and marks, or gone.
    pub(super) fn shallows_rise(&mut self, i: &FluidInput, dt: f32) {
        self.shallows.level = i.shallow;
        if i.shallow < 1.0 && (i.floor.is_some() || i.marks.is_some() || self.shallows.on) {
            self.shallows.rise_with(
                &self.g,
                i.floor.as_ref(),
                i.marks.as_ref(),
                i.shallow_soft,
                i.shallow_rise,
                dt,
            );
        } else {
            self.shallows.on = false;
        }
    }

    /// The flow's peak speed (|u| + |v|, radii a second), as the dot's cells would see it.
    pub(super) fn top_speed(&self) -> f32 {
        let ww = self.g.w * self.g.wy;
        let mut top = 0f32;
        let span = Self::H_REF / self.g.h;
        if self.domain.is_none() || (span - 1.0).abs() < 1e-4 {
            for c in 0..ww {
                top = jm::max(top, self.liquid.u[c].abs() + self.liquid.v[c].abs());
            }
        } else {
            // A shape on a finer or coarser grid: its peak speed as the dot's cells would see it
            // (averaged over the dot's cell spacing), so its liquid calms at the same pace.
            // Only round the fastest cells: an average is never above the fastest of the cells it
            // reads, and the peak sits where they are.
            let (w, wy) = (self.g.w, self.g.wy);
            let mut raw = 0f32;
            for c in 0..ww {
                raw = jm::max(raw, self.liquid.u[c].abs() + self.liquid.v[c].abs());
            }
            let near = 0.5 * raw;
            for j in 1..wy - 1 {
                for i in 1..w - 1 {
                    let c = j * w + i;
                    if self.liquid.u[c].abs() + self.liquid.v[c].abs() < near {
                        continue;
                    }
                    let mut su = 0f32;
                    let mut sv = 0f32;
                    for (dx, dy) in [(0.0, 0.0), (-0.5, 0.0), (0.5, 0.0), (0.0, -0.5), (0.0, 0.5)] {
                        let (x, y) = (i as f32 + dx * span, j as f32 + dy * span);
                        su += sample(&self.liquid.u, w, wy, x, y);
                        sv += sample(&self.liquid.v, w, wy, x, y);
                    }
                    top = jm::max(top, (su.abs() + sv.abs()) / 5.0);
                }
            }
        }
        top
    }

    pub(super) fn measure_push(&self, push: &mut [f32; 6], angle: f32) {
        let mut n = 0i32;
        let pc = jm::cos(angle);
        let ps = jm::sin(angle);
        let w = self.g.w;
        for j in 1..=self.g.ny {
            for c0 in 1..=self.g.nx {
                let c = j * w + c0;
                if self.g.solid[c] {
                    continue;
                }
                let x = self.g.at(c0) - self.pour_x;
                let y = self.g.at_y(j) - self.pour_y;
                let l2 = x * x + y * y;
                if l2 < 0.36
                    || l2 > 1.44
                    || !self.dot.in_head(
                        self.domain.as_deref(),
                        x + self.pour_x,
                        y + self.pour_y,
                        0.0,
                    )
                {
                    continue;
                }
                let il = 1.0 / jm::sqrt(l2);
                let ex = x * il;
                let ey = y * il;
                let go = self.liquid.u[c] * ex + self.liquid.v[c] * ey;
                let c2 = ex * ex - ey * ey;
                let s2 = 2.0 * ex * ey;
                push[0] += go * (c2 * ex - s2 * ey);
                push[1] += go * (s2 * ex + c2 * ey);
                push[2] += go * (c2 * c2 - s2 * s2);
                push[3] += go * (2.0 * s2 * c2);
                push[4] += go;
                let ax = pc * ex + ps * ey;
                let ay = -ps * ex + pc * ey;
                push[5] += go * (ax * ax - ay * ay);
                n += 1;
            }
        }
        if n == 0 {
            return;
        }
        let k = 2.0 / n as f32;
        for (q, p) in push.iter_mut().enumerate() {
            *p *= if q == 4 { 0.5 * k } else { k };
        }
    }

    /// The parts a flow step of `dt` is taken in so `f`'s waves cross at most half a cell a
    /// part (what Weigh can carry): 1 for the liquid as `compress` has it.
    pub(super) fn wave_parts(&self, f: &FluidLook, dt: f32) -> usize {
        if !(f.wave > 0.0 && f.compress > 0.0) {
            return 1;
        }
        let parts = (f.wave * dt / (0.5 * self.g.h) - 1e-3).ceil();
        coerce(parts, 1.0, Self::WAVE_PARTS as f32) as usize
    }

    pub(super) fn pile(&mut self, dt: f32) {
        pile::heap(&self.g, &self.liquid, &mut self.depth, &mut self.tmp, dt);
    }

    /// A move's push in a shape ([`Domain`]): the round dot's push (`k` the other way from the
    /// move, `way`, toward the side it lags to) and its eddies, `width` radii wide on average, in each dot-sized tile of
    /// the shape that liquid fills, so a wide frame feels the move everywhere at the strength
    /// a dot does.
    pub(super) fn carry_tiles(
        &mut self,
        d: &Domain,
        way: (f32, f32),
        k: f32,
        al: f32,
        churn: f32,
        width: f32,
    ) {
        tiles::tiles(
            &self.g,
            &mut self.liquid,
            &mut self.random,
            d,
            Self::WALL,
            way,
            k,
            al,
            churn,
            width / FluidInput::SWIRL_WIDTH,
        );
    }

    pub(super) fn splat(&mut self, x: f32, y: f32, s: f32, fx: f32, fy: f32) {
        splat::poke(
            &self.g,
            &mut self.liquid.u0,
            &mut self.liquid.v0,
            x,
            y,
            s,
            fx,
            fy,
        );
    }

    pub(super) fn vortex(&mut self, x: f32, y: f32, s: f32, k: f32) {
        splat::twirl(
            &self.g,
            &mut self.liquid.u0,
            &mut self.liquid.v0,
            x,
            y,
            s,
            k,
        );
    }

    pub(super) fn confine(&mut self, eps: f32, share: f32, dt: f32) {
        swirl_keeper::swirl_keeper(&self.g, &mut self.liquid, eps, share, self.calm_loss, dt);
    }

    pub(super) fn grip(&mut self, dt: f32, rate: f32) {
        grip::wall_grip(&self.g, &mut self.liquid, dt, rate);
    }

    pub(super) fn damp(&mut self, k: f32) {
        pile::settle(&self.g, &mut self.liquid, k);
    }

    pub(super) fn project(&mut self, f: &FluidLook, dt: f32) {
        squeeze::squeeze(
            &self.g,
            &mut self.liquid,
            self.sweeps,
            self.omega,
            f.compress,
            dt,
        );
    }

    pub(super) fn advect(&mut self, dt: f32) {
        carry::carry(&self.g, &mut self.liquid, dt);
    }
}
