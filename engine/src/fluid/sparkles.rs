//! The sparkles: flakes carried by the flow, how crowded they are and the light they shed,
//! their flashes and wall taps, and the flow's picture they're drawn over.

use super::*;

impl FluidCore {
    pub(super) fn open_cell(&self, i: i32, j: i32) -> bool {
        (1..=self.g.nx as i32).contains(&i)
            && (1..=self.g.ny as i32).contains(&j)
            && !self.g.solid[j as usize * self.g.w + i as usize]
    }

    pub(super) fn crowds(&mut self, sparkles: bool) {
        self.count.fill(0.0);
        let mut total = 0f32;
        let (nx, ny) = (self.g.nx as i32, self.g.ny as i32);
        if sparkles {
            for k in 0..self.sparkles.gn {
                if self.sparkles.gx[k] > 100.0 {
                    continue;
                }
                let sx = (self.sparkles.gx[k] + self.g.rx) / self.g.h + 0.5;
                let sy = (self.sparkles.gy[k] + self.g.ry) / self.g.h + 0.5;
                let i = jm::floor(sx) as i32;
                let j = jm::floor(sy) as i32;
                if i < 0 || j < 0 || i > nx || j > ny {
                    continue;
                }
                let s = sx - i as f32;
                let t = sy - j as f32;
                let a = if self.open_cell(i, j) {
                    (1.0 - s) * (1.0 - t)
                } else {
                    0.0
                };
                let b = if self.open_cell(i + 1, j) {
                    s * (1.0 - t)
                } else {
                    0.0
                };
                let c = if self.open_cell(i, j + 1) {
                    (1.0 - s) * t
                } else {
                    0.0
                };
                let d = if self.open_cell(i + 1, j + 1) {
                    s * t
                } else {
                    0.0
                };
                let wsum = a + b + c + d;
                if wsum < 1e-4 {
                    continue;
                }
                let (iu, ju) = (i as usize, j as usize);
                if a > 0.0 {
                    let q = self.g.ix(iu, ju);
                    self.count[q] += a / wsum;
                }
                if b > 0.0 {
                    let q = self.g.ix(iu + 1, ju);
                    self.count[q] += b / wsum;
                }
                if c > 0.0 {
                    let q = self.g.ix(iu, ju + 1);
                    self.count[q] += c / wsum;
                }
                if d > 0.0 {
                    let q = self.g.ix(iu + 1, ju + 1);
                    self.count[q] += d / wsum;
                }
                total += 1.0;
            }
        }
        let mut open = 0i32;
        for c in 0..self.g.w * self.g.wy {
            if !self.g.solid[c] {
                open += 1;
            }
        }
        self.crowd_mean = if total > 0.0 && open > 0 {
            total / open as f32
        } else {
            0.0
        };
    }

    pub(super) fn shed_light(&mut self, passes: i32) {
        let (nx, ny, w, wy) = (self.g.nx, self.g.ny, self.g.w, self.g.wy);
        for c in 0..w * wy {
            self.shed[c] = if self.g.solid[c] { 0.0 } else { self.count[c] };
        }
        for _ in 0..passes {
            self.shed_pass();
        }
        let half = Self::SHED_HALF * self.g.h * self.g.h;
        for j in 1..=ny {
            for i in 1..=nx {
                let c = j * w + i;
                if !self.g.solid[c] {
                    self.shed[c] = self.shed[c] / (self.shed[c] + half);
                }
            }
        }
        self.shed_into_walls();
    }

    /// The light shed smoothed once over each open cell's open neighbours.
    pub(super) fn shed_pass(&mut self) {
        let (nx, ny, w) = (self.g.nx, self.g.ny, self.g.w);
        for j in 1..=ny {
            for i in 1..=nx {
                let c = j * w + i;
                if self.g.solid[c] {
                    continue;
                }
                let mut sum = self.shed[c] * 2.0;
                let mut wt = 2.0f32;
                for d in self.next {
                    let q = (c as isize + d) as usize;
                    if !self.g.solid[q] {
                        sum += self.shed[q];
                        wt += 1.0;
                    }
                }
                self.tmp[c] = sum / wt;
            }
        }
        for j in 1..=ny {
            for i in 1..=nx {
                let c = j * w + i;
                if !self.g.solid[c] {
                    self.shed[c] = self.tmp[c];
                }
            }
        }
    }

    /// Each wall cell given its open neighbours' mean shed light, so the light reads to the rim.
    pub(super) fn shed_into_walls(&mut self) {
        let (w, wy) = (self.g.w, self.g.wy);
        for j in 0..wy {
            for i in 0..w {
                let c = j * w + i;
                if !self.g.solid[c] {
                    continue;
                }
                let mut sum = 0f32;
                let mut wt = 0f32;
                for dj in -1i32..=1 {
                    for di in -1i32..=1 {
                        let (a, b) = (i as i32 + di, j as i32 + dj);
                        if self.open_cell(a, b) {
                            sum += self.shed[b as usize * w + a as usize];
                            wt += 1.0;
                        }
                    }
                }
                self.tmp[c] = if wt > 0.0 { sum / wt } else { 0.0 };
            }
        }
        for c in 0..w * wy {
            if self.g.solid[c] {
                self.shed[c] = self.tmp[c];
            }
        }
    }

    pub(super) fn flow_picture(&mut self, cloud: f32, soft: f32, o: &mut FluidOutput) {
        let glow = cloud > 0.0;
        if glow {
            self.shed_light(2 + jm::round(4.0 * (1.0 - coerce(cloud, 0.0, 1.0))));
        }
        self.near();
        picture::flow_picture(
            &self.g,
            &self.liquid,
            &self.ink.dye_near,
            if glow { Some(&self.shed) } else { None },
            Self::VEL,
            soft,
            &mut o.liquid,
        );
        o.liquid_drawn = true;
    }

    pub(super) fn spawn(&mut self, k: usize) -> bool {
        let (sx, sy) = match &self.domain {
            Some(d) => (d.half_x, d.half_y),
            None => (1.8, 1.8),
        };
        for _ in 0..24 {
            let x = (self.random.next_float() * 2.0 - 1.0) * sx;
            let y = (self.random.next_float() * 2.0 - 1.0) * sy;
            if self.dot.in_head(self.domain.as_deref(), x, y, 0.03) {
                self.sparkles.gx[k] = x;
                self.sparkles.gy[k] = y;
                return true;
            }
        }
        false
    }

    pub(super) fn particles(&mut self, dt: f32, f: &FluidLook, o: &mut FluidOutput) {
        let want = if self.sparkle_share <= 0.0 {
            0
        } else if self.domain.is_some() {
            // As many to the area as the dot has.
            coerce_i(
                (260.0 * f.density * self.sparkle_share * self.area / PI_F) as i32,
                20,
                Self::DOMAIN_MAXP as i32,
            ) as usize
        } else {
            coerce_i(
                (260.0 * f.density * self.sparkle_share) as i32,
                20,
                Self::MAXP as i32,
            ) as usize
        };
        while self.sparkles.gn < want {
            let g = self.sparkles.gn;
            self.sparkles.gph[g] = self.random.next_float() * 6.283;
            self.sparkles.grate[g] = 1.2 + self.random.next_float() * 3.0;
            self.sparkles.gaz[g] = self.random.next_float() * Self::TWO_PI;
            self.sparkles.gb[g] = 2.0;
            if !self.spawn(g) {
                self.sparkles.gx[g] = 1e3;
            }
            self.sparkles.gn += 1;
        }
        self.sparkles.gn = want;
        o.glints.fill(0xFF000000u32 as i32);
        let cell = self.gcell;
        let twk = f.twinkle;
        let pm = 0.03 * f.size;
        let soft = f.compress > 0.0;
        for k in 0..self.sparkles.gn {
            if self.sparkles.gx[k] > 100.0 && !self.spawn(k) {
                continue;
            }
            let (pu, pv) = if soft {
                (&self.liquid.su, &self.liquid.sv)
            } else {
                (&self.liquid.u, &self.liquid.v)
            };
            let (lu, lv) = sparkle::ride(
                &self.g,
                pu,
                pv,
                self.sparkles.gx[k],
                self.sparkles.gy[k],
                dt,
            );
            let mut nx = self.sparkles.gx[k] + lu * dt;
            let mut ny = self.sparkles.gy[k] + lv * dt;
            let gs = jm::hypot(lu, lv);
            self.sparkles.gp_prev[k] = self.sparkles.gph[k];
            self.sparkles.gph[k] = (self.sparkles.gph[k]
                + self.sparkles.grate[k]
                    * dt
                    * 1.5
                    * (gs / (gs + Self::TUMBLE_REST)
                        + jm::min(gs / crate::tune::get(crate::tune::K::TUMBLE), 1.0)))
                % Self::TWO_PI;
            // The shallows' thin water turns it as a wall does (only with letters on the liquid).
            (nx, ny) =
                self.shallows
                    .keep_out(&self.g, self.sparkles.gx[k], self.sparkles.gy[k], nx, ny);
            if self.dot.part_move(
                self.domain.as_deref(),
                self.sparkles.gx[k],
                self.sparkles.gy[k],
            ) {
                nx += self.dot.kx;
                ny += self.dot.ky;
            }
            if self.dot.keep(
                self.domain.as_deref(),
                &mut self.sparkles.bounced,
                self.sparkles.gx[k],
                self.sparkles.gy[k],
                nx,
                ny,
                pm,
            ) {
                self.sparkles.gx[k] = self.dot.kx;
                self.sparkles.gy[k] = self.dot.ky;
                if self.sparkles.bounced > 0.0 {
                    self.wall_hit(k, self.sparkles.bounced / dt, o);
                }
            }
            self.bin(k, cell, twk, f, o);
        }
        o.glints_drawn = true;
    }

    pub(super) fn bin(
        &mut self,
        k: usize,
        cell: f32,
        twk: f32,
        f: &FluidLook,
        o: &mut FluidOutput,
    ) {
        let tilt = twk * Self::HALF_PI * jm::sin(self.sparkles.gph[k]);
        let az = self.sparkles.gaz[k];
        let st = jm::sin(tilt);
        let nh = coerce(
            st * jm::cos(az) * f.half_x + st * jm::sin(az) * f.half_y + jm::cos(tilt) * f.half_z,
            -1.0,
            1.0,
        );
        let b = 1.0 - jm::acos(nh) / Self::PI_F;
        self.flash(k, b, twk, o);
        let cx = (self.sparkles.gx[k] + self.g.rx) / cell;
        let cy = (self.sparkles.gy[k] + self.g.ry) / cell;
        let ci = cx as i32;
        let cj = cy as i32;
        let (g, gr) = (self.gcols as i32, self.grows as i32);
        if ci < 0 || cj < 0 || ci >= g || cj >= gr {
            return;
        }
        let bb = coerce_i((1.0 + b * 254.0 + 0.5) as i32, 1, 255);
        let fx = cx - ci as f32;
        let fy = cy - cj as f32;
        let di = if fx < 0.5 { -1 } else { 1 };
        let dj = if fy < 0.5 { -1 } else { 1 };
        let side_first = (fx - 0.5).abs() >= (fy - 0.5).abs();
        for t in 0..4 {
            let si = ci
                + if t == 3 || ((t == 1) == side_first && t != 0) {
                    di
                } else {
                    0
                };
            let sj = cj
                + if t == 3 || ((t == 2) == side_first && t != 0) {
                    dj
                } else {
                    0
                };
            if si < 0 || sj < 0 || si >= g || sj >= gr {
                continue;
            }
            let oi = (sj * g + si) as usize;
            if o.glints[oi] & 0xFF != 0 {
                continue;
            }
            let px = coerce_i(((cx - si as f32 + 0.5) * 127.5 + 0.5) as i32, 0, 255);
            let py = coerce_i(((cy - sj as f32 + 0.5) * 127.5 + 0.5) as i32, 0, 255);
            o.glints[oi] = argb(0xFF, px, py, bb);
            return;
        }
    }

    pub(super) fn flash(&mut self, k: usize, b: f32, twk: f32, o: &mut FluidOutput) {
        let was = self.sparkles.gb[k];
        self.sparkles.gb[k] = b;
        let flash_at = crate::tune::get(crate::tune::K::GLINT_B);
        if was > 1.0 || was >= flash_at || b < flash_at || twk <= 0.0 {
            return;
        }
        if o.glint_n >= Self::GLINT_EV {
            return;
        }
        if self.domain.is_none()
            && (self.sparkles.gx[k].abs() > 1.2 || self.sparkles.gy[k].abs() > 1.2)
        {
            return;
        }
        let mut turned = (self.sparkles.gph[k] - self.sparkles.gp_prev[k]).abs();
        if turned > Self::PI_F {
            turned = Self::TWO_PI - turned;
        }
        o.glint_ev[o.glint_n * 2] = self.pan(self.sparkles.gx[k]);
        o.glint_ev[o.glint_n * 2 + 1] = jm::min(turned * twk / 0.3, 1.0);
        o.glint_n += 1;
    }

    pub(super) fn wall_hit(&mut self, k: usize, speed: f32, o: &mut FluidOutput) {
        if speed < Self::WALL_MIN {
            return;
        }
        let mut since = self.time - self.sparkles.gwall[k];
        if since < 0.0 {
            since += 600.0;
        }
        if since < Self::WALL_AGAIN_S {
            return;
        }
        self.sparkles.gwall[k] = self.time;
        if o.wall_n >= Self::GLINT_EV {
            return;
        }
        o.wall_ev[o.wall_n * 2] = self.pan(self.sparkles.gx[k]);
        o.wall_ev[o.wall_n * 2 + 1] = jm::min(speed / Self::WALL_FAST, 1.0);
        o.wall_n += 1;
    }

    /// Where across the sound sits for something at `x` radii, -1 (left) to 1.
    pub(super) fn pan(&self, x: f32) -> f32 {
        match &self.domain {
            Some(d) => coerce(x / jm::max(d.half_x, 1.0), -1.0, 1.0),
            None => coerce(x, -1.0, 1.0),
        }
    }
}
