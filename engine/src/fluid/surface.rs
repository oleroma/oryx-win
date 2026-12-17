//! The surface: its height from the liquid's depth, swirls and speed, and the height map's
//! tilt, thickness and shallows.

use super::*;

impl FluidCore {
    pub(super) fn height(&mut self, dt: f32, f: &FluidLook, o: &mut FluidOutput) {
        // A shape's surface reads the flow over the dot's own cell spacing whatever its grid's
        // cells are, so a finer or coarser grid (Liquid detail, the governor) gives the same
        // look. The dot reads its own cells, as swipely's Kotlin does (its reference traces).
        let span = Self::H_REF / self.g.h;
        let exact = self.domain.is_none() || (span - 1.0).abs() < 1e-4;
        let h2 = if exact {
            2.0 * self.g.h
        } else {
            2.0 * Self::H_REF
        };
        self.height_target(f.soft_edges, span, exact, h2);
        self.height_ease(dt, span, exact);
        let (w, wy) = (self.g.w, self.g.wy);
        let k = 0.35 / h2;
        for j in 0..wy {
            for i in 0..w {
                let c = j * w + i;
                o.height[c] = self.height_texel(f, i, j, span, exact, k);
            }
        }
        self.near();
        for c in 0..w * wy {
            let s = self.ink.dye_near[c];
            if s >= 0 && s as usize != c {
                o.height[c] = o.height[s as usize];
            }
        }
        o.height_drawn = true;
    }

    /// Where the surface heads in each open cell: up where the liquid is deep, down in swirls
    /// and where it runs fast.
    pub(super) fn height_target(&mut self, soft: f32, span: f32, exact: bool, h2: f32) {
        let (nx, ny, w) = (self.g.nx, self.g.ny, self.g.w);
        for j in 1..=ny {
            for i in 1..=nx {
                let c = j * w + i;
                if self.g.solid[c] {
                    self.depth.h_target[c] = 0.0;
                    continue;
                }
                let (u, v) = (&self.liquid.u, &self.liquid.v);
                let cu = if exact {
                    ((v[c + 1] - v[c - 1]) - (u[c + w] - u[c - w])) / h2
                } else {
                    ((spaced(&self.g, v, i, j, 1.0, 0.0, span)
                        - spaced(&self.g, v, i, j, -1.0, 0.0, span))
                        - (spaced(&self.g, u, i, j, 0.0, 1.0, span)
                            - spaced(&self.g, u, i, j, 0.0, -1.0, span)))
                        / h2
                };
                let swirl = -jm::soft_limit(cu.abs() / 12.0, 1.0, soft) * 0.5;
                let sp2 = u[c] * u[c] + v[c] * v[c];
                let fast = -jm::soft_limit(sp2 / 4.0, 1.0, soft) * 0.2;
                self.depth.h_target[c] = (self.depth.dep[c] - 1.0) * 0.6 + swirl + fast;
            }
        }
    }

    /// The surface easing toward its target, smoothed over each cell's open neighbours.
    pub(super) fn height_ease(&mut self, dt: f32, span: f32, exact: bool) {
        let (nx, ny, w) = (self.g.nx, self.g.ny, self.g.w);
        let ease = jm::min(1.0, dt * 10.0);
        for j in 1..=ny {
            for i in 1..=nx {
                let c = j * w + i;
                if self.g.solid[c] {
                    self.depth.hgt[c] += (0.0 - self.depth.hgt[c]) * ease;
                    continue;
                }
                let mut sum = self.depth.h_target[c] * 2.0;
                let mut wt = 2.0f32;
                if exact {
                    for d in self.next {
                        let q = (c as isize + d) as usize;
                        if !self.g.solid[q] {
                            sum += self.depth.h_target[q];
                            wt += 1.0;
                        }
                    }
                } else {
                    let t = &self.depth.h_target;
                    for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
                        sum += spaced(&self.g, t, i, j, dx, dy, span);
                        wt += 1.0;
                    }
                }
                self.depth.hgt[c] += (sum / wt - self.depth.hgt[c]) * ease;
            }
        }
    }

    /// The surface's tilt in cell (`i`, `j`), `k` per unit of height (0 outside the liquid).
    pub(super) fn tilt(&self, i: usize, j: usize, span: f32, exact: bool, k: f32) -> (f32, f32) {
        let (w, c) = (self.g.w, j * self.g.w + i);
        let inner = (1..=self.g.nx).contains(&i) && (1..=self.g.ny).contains(&j);
        if !inner || self.g.solid[c] {
            return (0.0, 0.0);
        }
        let (hgt, solid) = (&self.depth.hgt, &self.g.solid);
        if !exact {
            let at = |dx, dy| spaced(&self.g, hgt, i, j, dx, dy, span);
            return (
                (at(1.0, 0.0) - at(-1.0, 0.0)) * k,
                (at(0.0, 1.0) - at(0.0, -1.0)) * k,
            );
        }
        let h0 = hgt[c];
        let xp = if solid[c + 1] { h0 } else { hgt[c + 1] };
        let xm = if solid[c - 1] { h0 } else { hgt[c - 1] };
        let yp = if solid[c + w] { h0 } else { hgt[c + w] };
        let ym = if solid[c - w] { h0 } else { hgt[c - w] };
        ((xp - xm) * k, (yp - ym) * k)
    }

    /// The height map's texel for cell (`i`, `j`): its tilt (red, green), thickness (blue) and
    /// what of it isn't shallows (alpha).
    pub(super) fn height_texel(
        &self,
        f: &FluidLook,
        i: usize,
        j: usize,
        span: f32,
        exact: bool,
        k: f32,
    ) -> i32 {
        let soft = f.soft_edges;
        let e = 127.0 / Self::SLOPE;
        let c = j * self.g.w + i;
        let (mut hx, mut hy) = self.tilt(i, j, span, exact, k);
        if soft > 0.0 {
            // The tilt eases into the map's steepest along its own way.
            let m = jm::hypot(hx, hy) * e;
            if m > 0.0 {
                let keep = jm::soft_limit(m, 127.0, soft) / m;
                hx *= keep;
                hy *= keep;
            }
        }
        let r = coerce_i((128.0 + hx * e) as i32, 1, 255);
        let g = coerce_i((128.0 + hy * e) as i32, 1, 255);
        let inner = (1..=self.g.nx).contains(&i) && (1..=self.g.ny).contains(&j);
        let open = inner && !self.g.solid[c];
        let b = if open {
            // The surface: the water and the floor the text's shallows raise under it (the look
            // takes the floor away again at each pixel: `shoal`).
            let floor = if self.shallows.on {
                self.shallows.now.get(c).copied().unwrap_or(0.0)
                    * (1.0 - coerce(self.shallows.level, crate::fluid::shallows::THINNEST, 1.0))
            } else {
                0.0
            };
            let thick = 0.5 + jm::soft_limit((self.depth.dep[c] - 1.0 + floor) * 0.8, 0.5, soft);
            coerce_i((64.0 + 191.0 * thick) as i32, 64, 255)
        } else {
            0
        };
        // Alpha: 1 less the cell's share of the shallows (255 with none), so the look can
        // swap it for the app's shapes' at each pixel (`shoal`).
        let a = if self.shallows.on && open {
            let cover = self.shallows.now.get(c).copied().unwrap_or(0.0);
            coerce_i(
                (255.0 - 255.0 * coerce(cover, 0.0, 1.0)).round() as i32,
                0,
                255,
            )
        } else {
            0xFF
        };
        if f.surface_from_liquid > 0.0 {
            argb(a, r, g, b)
        } else {
            argb(a, 128, 128, b)
        }
    }
}
