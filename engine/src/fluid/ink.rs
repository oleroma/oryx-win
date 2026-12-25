//! The ink: dye carried and spread by the flow, poured in, and drawn as the ink map.

use super::*;

impl FluidCore {
    pub(crate) fn dye_of(color: i32, alpha: f32, out: &mut [f32; 4]) {
        let q = Self::amount_of(alpha);
        out[0] = q * Self::absorb_of(ch(color, 16));
        out[1] = q * Self::absorb_of(ch(color, 8));
        out[2] = q * Self::absorb_of(ch(color, 0));
        out[3] = q;
    }

    pub(super) fn nearer(&mut self, k: usize, from: usize, step: f32) {
        let d = self.ink.dye_far[from] + step;
        if d < self.ink.dye_far[k] {
            self.ink.dye_far[k] = d;
            self.ink.dye_near[k] = self.ink.dye_near[from];
        }
    }

    pub(super) fn dye_out(&mut self) {
        self.near();
        for k in 0..self.g.w * self.g.wy {
            let s = self.ink.dye_near[k];
            if s < 0 || s as usize == k {
                continue;
            }
            let s = s as usize;
            for c in 0..4 {
                self.ink.dye[c][k] = self.ink.dye[c][s];
            }
        }
    }

    pub(super) fn near(&mut self) {
        if self.ink.near_known {
            return;
        }
        self.nearest();
        self.ink.near_known = true;
    }

    pub(super) fn nearest(&mut self) {
        let (nx, ny, w, wy) = (self.g.nx, self.g.ny, self.g.w, self.g.wy);
        for j in 0..wy {
            for i in 0..w {
                let k = j * w + i;
                let open = (1..=nx).contains(&i) && (1..=ny).contains(&j) && !self.g.solid[k];
                self.ink.dye_near[k] = if open { k as i32 } else { -1 };
                self.ink.dye_far[k] = if open { 0.0 } else { 1e9 };
            }
        }
        for j in 0..wy {
            for i in 0..w {
                let k = j * w + i;
                if self.ink.dye_far[k] == 0.0 {
                    continue;
                }
                if i > 0 {
                    self.nearer(k, k - 1, 1.0);
                }
                if j > 0 {
                    self.nearer(k, k - w, 1.0);
                    if i > 0 {
                        self.nearer(k, k - w - 1, 1.4142);
                    }
                    if i < w - 1 {
                        self.nearer(k, k - w + 1, 1.4142);
                    }
                }
            }
        }
        for j in (0..wy).rev() {
            for i in (0..w).rev() {
                let k = j * w + i;
                if self.ink.dye_far[k] == 0.0 {
                    continue;
                }
                if i < w - 1 {
                    self.nearer(k, k + 1, 1.0);
                }
                if j < wy - 1 {
                    self.nearer(k, k + w, 1.0);
                    if i < w - 1 {
                        self.nearer(k, k + w + 1, 1.4142);
                    }
                    if i > 0 {
                        self.nearer(k, k + w - 1, 1.4142);
                    }
                }
            }
        }
    }

    pub(super) fn paint(
        &mut self,
        dt: f32,
        f: &FluidLook,
        i: &FluidInput,
        fresh: bool,
        o: &mut FluidOutput,
    ) {
        if !(f.ink > 0.0) {
            self.ink.ink_set = false;
            o.ink_unrest = 0.0;
            return;
        }
        self.ink_dyes(f, i.base_color, i.ink_color, fresh);
        let d = dt / self.g.h;
        let blur = crate::fluid::FluidCore::DIFFUSION * f.ink_diffusion * f.ink_diffusion * dt
            / (self.g.h * self.g.h);
        for c in 0..4 {
            self.carry_dye(c, d, blur);
        }
        self.depth.dep_was.copy_from_slice(&self.depth.dep);
        let far = self.pour(dt, f, i.pour_width);
        o.ink_unrest = if self.ink.ink_far < 0.0 {
            0.0
        } else {
            (far - self.ink.ink_far).abs() / dt
        };
        self.ink.ink_far = far;
        self.dye_out();
        self.ink_map(o);
    }

    /// The dyes of the liquid (`base`) and of the ink poured (`ink`, `f.ink` of it over the
    /// liquid's); the whole liquid the liquid's dye when it starts afresh or its colour changed.
    pub(super) fn ink_dyes(&mut self, f: &FluidLook, base: i32, ink: i32, fresh: bool) {
        Self::dye_of(
            base,
            (base as u32 >> 24) as f32 / 255.0,
            &mut self.ink.base_dye,
        );
        if ink != 0 {
            Self::dye_of(
                ink,
                f.ink * (ink as u32 >> 24) as f32 / 255.0,
                &mut self.ink.pour_dye,
            );
            for c in 0..4 {
                self.ink.pour_dye[c] += self.ink.base_dye[c] * (1.0 - f.ink);
            }
        } else {
            self.ink.pour_dye = self.ink.base_dye;
        }
        if fresh || !self.ink.ink_set || base != self.ink.ink_base {
            for c in 0..4 {
                self.ink.dye[c].fill(self.ink.base_dye[c]);
            }
            self.depth.dep_was.copy_from_slice(&self.depth.dep);
            self.ink.ink_set = true;
            self.ink.ink_base = base;
            self.ink.ink_far = -1.0;
        }
    }

    /// Dye channel `c` carried `d` cells a second by the flow (forward, back and corrected,
    /// within its neighbours' range), spread `blur`, and its amount kept as it was.
    pub(super) fn carry_dye(&mut self, c: usize, d: f32, blur: f32) {
        let (nx, ny, w) = (self.g.nx, self.g.ny, self.g.w);
        let mut src = std::mem::take(&mut self.ink.dye[c]);
        let mut old = std::mem::take(&mut self.ink.ink_old);
        let mut fwd = std::mem::take(&mut self.ink.ink_fwd);
        let mut tmp = std::mem::take(&mut self.tmp);
        let before = self.amount(&src, &self.depth.dep_was);
        self.g.fill_walls(&mut src);
        old.copy_from_slice(&src);
        fwd.copy_from_slice(&src);
        carry::carry_scalar(
            &self.g,
            &self.liquid,
            &mut fwd,
            &old,
            d,
            Some((&mut self.ink.ink_lo, &mut self.ink.ink_hi)),
        );
        self.g.fill_walls(&mut fwd);
        tmp.copy_from_slice(&fwd);
        carry::carry_scalar(&self.g, &self.liquid, &mut tmp, &fwd, -d, None);
        for j in 1..=ny {
            for i in 1..=nx {
                let k = j * w + i;
                if self.g.solid[k] {
                    continue;
                }
                src[k] = coerce(
                    fwd[k] + 0.5 * (old[k] - tmp[k]),
                    self.ink.ink_lo[k],
                    self.ink.ink_hi[k],
                );
            }
        }
        if blur > 0.0 {
            old.copy_from_slice(&src);
            self.blur(&mut src, &old, blur);
        }
        let after = self.amount(&src, &self.depth.dep);
        if after > 1e-9 && before != after {
            let keep = before / after;
            for k in 0..w * self.g.wy {
                if !self.g.solid[k] {
                    src[k] = jm::max(src[k] * keep, 0.0);
                }
            }
        }
        self.ink.dye[c] = src;
        self.ink.ink_old = old;
        self.ink.ink_fwd = fwd;
        self.tmp = tmp;
    }

    /// How much of `dye` the open cells hold, `dep` deep.
    pub(super) fn amount(&self, dye: &[f32], dep: &[f32]) -> f32 {
        let mut sum = 0f32;
        for k in 0..self.g.w * self.g.wy {
            if !self.g.solid[k] {
                sum += dye[k] * dep[k];
            }
        }
        sum
    }

    /// `src` spread `blur` from `old` over INK_SWEEPS sweeps; walls and the grid's edge give
    /// back the cell's own.
    pub(super) fn blur(&self, src: &mut [f32], old: &[f32], blur: f32) {
        let (nx, ny, w) = (self.g.nx, self.g.ny, self.g.w);
        let solid = &self.g.solid;
        for _ in 0..Self::INK_SWEEPS {
            for j in 1..=ny {
                for i in 1..=nx {
                    let k = j * w + i;
                    if solid[k] {
                        continue;
                    }
                    let x0 = src[k];
                    let side = |q: usize, edge: bool| if solid[q] || edge { x0 } else { src[q] };
                    let sum = side(k - 1, i == 1)
                        + side(k + 1, i == nx)
                        + side(k - w, j == 1)
                        + side(k + w, j == ny);
                    src[k] = (old[k] + blur * sum) / (1.0 + 4.0 * blur);
                }
            }
        }
    }

    /// Ink poured round (`pour_x`, `pour_y`), `width` radii wide, and how far the liquid is from the ink's colour:
    /// its share of a SOLID dye, over the open cells.
    pub(super) fn pour(&mut self, dt: f32, f: &FluidLook, width: f32) -> f32 {
        let (nx, ny, w) = (self.g.nx, self.g.ny, self.g.w);
        let rate = dt * Self::POUR_FAST * f.ink_pour * f.ink_pour;
        let r = Self::POUR_R * width;
        let r2 = r * r;
        let mut far = 0f32;
        let mut open = 0i32;
        let pd = self.ink.pour_dye;
        let at = Self::absorb_top();
        for j in 1..=ny {
            for i in 1..=nx {
                let k = j * w + i;
                if self.g.solid[k] {
                    continue;
                }
                let x = self.g.at(i) - self.pour_x;
                let y = self.g.at_y(j) - self.pour_y;
                let s = 1.0 - (x * x + y * y) / r2;
                if s > 0.0 {
                    let wgt = 1.0 - jm::exp(-rate * s * s);
                    for c in 0..4 {
                        self.ink.dye[c][k] += (pd[c] - self.ink.dye[c][k]) * wgt;
                    }
                }
                let [ir, ig, ib, iq] = [
                    self.ink.dye[0][k],
                    self.ink.dye[1][k],
                    self.ink.dye[2][k],
                    self.ink.dye[3][k],
                ];
                far += (iq - pd[3]).abs()
                    + ((ir - pd[0]).abs() + (ig - pd[1]).abs() + (ib - pd[2]).abs()) / (3.0 * at);
                open += 1;
            }
        }
        if open > 0 {
            far / (open as f32 * Self::SOLID)
        } else {
            0.0
        }
    }

    /// The ink's map: each cell's dye as a colour and how solid it is.
    pub(super) fn ink_map(&self, o: &mut FluidOutput) {
        for k in 0..self.g.w * self.g.wy {
            let q = self.ink.dye[3][k];
            o.ink[k] = if q > 1e-5 {
                let a = coerce_i((Self::alpha_of(q) * 255.0 + 0.5) as i32, 0, 255);
                argb(
                    a,
                    Self::shade_of(self.ink.dye[0][k] / q),
                    Self::shade_of(self.ink.dye[1][k] / q),
                    Self::shade_of(self.ink.dye[2][k] / q),
                )
            } else {
                0
            };
        }
        o.ink_drawn = true;
    }
}
