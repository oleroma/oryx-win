// Made by engine/shader/gen from engine/shader/goo.look: don't edit it, edit that and run the generator.
#![allow(non_snake_case, unused_parens, unused_mut, unused_variables, unused_assignments, clippy::all, clippy::cognitive_complexity, clippy::too_many_lines)]

use super::rt::*;

pub const AC_MIN: f32 = 0.001f32;
pub const DYE_SHARE: f32 = 0.99752125f32;
pub const EDGE: f32 = 0.08f32;
pub const GLOW_DYE: f32 = 1.0f32;
pub const LIQ_CATCH: f32 = 0.8f32;
pub const SKY_FLAT: f32 = 0.2925f32;
pub const LAMP_Z0: f32 = 0.66063f32;
pub const LAMP_FLAT: f32 = 0.75071f32;
pub const DOME_CELLS: f32 = 40.0f32;
pub const DOME_LOW: f32 = 0.25f32;
pub const HGT_CLEAR: f32 = 0.35f32;
pub const FLOW_FAST: f32 = 3.0f32;
pub const FLOW_SHEAR: f32 = 20.0f32;
pub const FLOW_TAP: f32 = 1.0f32;
pub const CELL_REF: f32 = 0.13f32;
pub const FLOW_TAPS: i32 = 6i32;
pub const STIR_MOST: f32 = 80.0f32;
pub const FLOW_CLEAR_MIN: f32 = 0.04f32;
pub const FLOW_CLEAR_FULL: f32 = 0.8f32;

/// The shader's functions (provided), over what the app gives it (required).
pub trait Goo {
    fn lightCol(&self) -> V4;
    fn lamp(&self) -> V4;
    fn emitCol(&self) -> V3;
    fn cloud(&self) -> f32;
    fn clr(&self) -> f32;
    fn thk(&self) -> V2;
    fn lqG(&self) -> V4;
    fn glw(&self) -> V4;
    fn edgeN(&self) -> V2;
    fn gelM(&self) -> V2;
    fn skinK(&self) -> V2;
    fn surf(&self) -> V4;
    fn surfF(&self) -> V2;
    fn surfM(&self) -> V3;
    fn surfK(&self) -> V2;
    fn surfD(&self) -> V4;
    fn surfW(&self) -> V4;
    fn flowK(&self) -> V3;
    fn flowS(&self) -> V3;
    fn flowAge(&self) -> f32;
    fn flake(&self) -> V3;
    fn liqK(&self) -> V2;
    fn hgtK(&self) -> V2;
    fn fullness(&self) -> f32;
    fn fxA(&self) -> V2;
    fn fxB(&self) -> f32;
    fn fxF(&self) -> V2;
    fn glowOver(&self) -> f32;
    fn shoal(&self) -> f32 { 0.0 }
    fn wdy(&self) -> f32 { 0.0 }
    fn mapSmooth(&self) -> f32 { 0.0 }
    fn shoalAt(&self, p: V2) -> f32 { 0.0 }
    fn flowN2(&self, ) -> V2;
    fn reach2(&self, ) -> V2;
    fn gridAt(&self, q: V2) -> V2;
    fn cellR(&self, ) -> f32;
    fn glintN2(&self, ) -> V2;
    fn glintCell(&self, ) -> f32;
    fn liqAt(&self, g: V2) -> V4;
    fn hgtAt(&self, g: V2) -> V4;
    fn inkAt(&self, g: V2) -> V4;
    fn glintAt(&self, c: V2) -> V4;
    fn accentTaps(&self, p: V2, e: f32, r: f32) -> V4;
    fn mapsOn(&self, ) -> bool;

    #[inline]
    fn cover(&self, mut d: f32, mut s: f32) -> f32 {
        if s > 1.0f32 {
            return 1.0f32 - smoothstep(-s * 0.5f32, s * 0.5f32, d);
        }
        return clamp(0.5f32 - d, 0.0f32, 1.0f32);
    }

    #[inline]
    fn over(&self, mut dst: V4, mut c: V4, mut cov: f32) -> V4 {
        let mut a: f32 = c.w * cov;
        return V4::make((c.xyz() * a, a)) + dst * (1.0f32 - a);
    }

    #[inline]
    fn hash21(&self, mut p: V2) -> f32 {
        let mut q: V3 = fract(V3::make((p.x, p.y, p.x)) * 0.1031f32);
        q += dot(q, q.yzx() + 33.33f32);
        return fract((q.x + q.y) * q.z);
    }

    #[inline]
    fn vnoise(&self, mut p: V2) -> f32 {
        let mut i: V2 = floor(p);
        let mut f: V2 = fract(p);
        let mut w: V2 = f * f * (3.0f32 - 2.0f32 * f);
        return mix(mix(self.hash21(i), self.hash21(i + V2::make((1.0f32, 0.0f32))), w.x), mix(self.hash21(i + V2::make((0.0f32, 1.0f32))), self.hash21(i + V2::make((1.0f32, 1.0f32))), w.x), w.y);
    }

    #[inline]
    fn cellPoint(&self, mut c: V2, mut tm: f32) -> V2 {
        let mut a: f32 = self.hash21(c);
        let mut b: f32 = self.hash21(c + 17.3f32);
        return c + 0.5f32 + 0.3f32 * V2::make((sin(tm * (0.6f32 + 0.5f32 * a) + 6.283f32 * b), cos(tm * (0.5f32 + 0.5f32 * b) + 6.283f32 * a)));
    }

    #[inline]
    fn causticAt(&self, mut q: V2, mut tm: f32) -> f32 {
        let mut i: V2 = q;
        let mut c: f32 = 0.0f32;
        for n in 0i32..4i32 {
            let mut t: f32 = tm * (1.0f32 - 3.5f32 / to_f32(n + 1i32));
            i = q + V2::make((cos(t - i.x) + sin(t + i.y), sin(t - i.y) + cos(t + i.x)));
            c += 1.0f32 / length(V2::make((q.x / (sin(i.x + t) / 0.005f32), q.y / (cos(i.y + t) / 0.005f32))));
        }
        c = 1.17f32 - pow(abs(c / 4.0f32), 1.4f32);
        return clamp(pow(abs(c), 8.0f32), 0.0f32, 1.0f32);
    }

    #[inline]
    fn flowAt(&self, mut q: V2, mut tm: f32) -> f32 {
        let mut w: V2 = V2::make((self.vnoise(q * 0.9f32 + V2::make((tm * 0.35f32, 0.0f32))), self.vnoise(q * 0.9f32 + V2::make((5.2f32, -tm * 0.3f32)))));
        return sin((q.x * 0.7f32 + q.y * 0.4f32 + 3.0f32 * (w.x + w.y)) * 2.2f32 + tm * 0.8f32);
    }

    #[inline]
    fn surfaceAt(&self, mut kind: f32, mut u: V2, mut tm: f32, mut fv: V2) -> V3 {
        let mut g: V2 = V2::make(0.0f32);
        let mut shine: f32 = 0.0f32;
        if kind < 1.5f32 {
            let mut d1: V2 = V2::make((0.8f32, 0.6f32));
            let mut d2: V2 = V2::make((-0.5f32, 0.87f32));
            let mut d3: V2 = V2::make((0.28f32, -0.96f32));
            g += d1 * (0.05f32 * 6.0f32) * cos(dot(u, d1) * 6.0f32 + tm * 1.7f32);
            g += d2 * (0.04f32 * 8.0f32) * cos(dot(u, d2) * 8.0f32 - tm * 2.1f32);
            g += d3 * (0.03f32 * 11.0f32) * cos(dot(u, d3) * 11.0f32 + tm * 2.6f32);
        } else if kind < 2.5f32 {
            let mut q: V2 = u * 16.0f32;
            let mut m1: V2 = V2::make((tm * 0.9f32, tm * 0.4f32));
            let mut m2: V2 = V2::make((-tm * 0.5f32, tm * 0.8f32));
            let mut h: f32 = self.vnoise(q + m1) * 0.6f32 + self.vnoise(q * 1.6f32 + m2) * 0.4f32;
            let mut hx: f32 = self.vnoise(q + m1 + V2::make((0.35f32, 0.0f32))) * 0.6f32 + self.vnoise((q + V2::make((0.35f32, 0.0f32))) * 1.6f32 + m2) * 0.4f32;
            let mut hy: f32 = self.vnoise(q + m1 + V2::make((0.0f32, 0.35f32))) * 0.6f32 + self.vnoise((q + V2::make((0.0f32, 0.35f32))) * 1.6f32 + m2) * 0.4f32;
            g = V2::make((hx - h, hy - h)) * 1.6f32;
        } else if kind < 4.5f32 {
            let mut q: V2 = u * (if kind < 3.5f32 { 3.2f32 } else { 2.6f32 });
            let mut c: V2 = floor(q);
            let mut b1: f32 = 1e5f32;
            let mut b2: f32 = 1e5f32;
            let mut v1: V2 = V2::make(0.0f32);
            let mut v2: V2 = V2::make(0.0f32);
            for j in (-1i32)..=1i32 {
                for i in (-1i32)..=1i32 {
                    let mut v: V2 = q - self.cellPoint(c + V2::make((to_f32(i), to_f32(j))), tm);
                    let mut dd: f32 = dot(v, v);
                    if dd < b1 {
                        b2 = b1;
                        v2 = v1;
                        b1 = dd;
                        v1 = v;
                    } else if dd < b2 {
                        b2 = dd;
                        v2 = v;
                    }
                }
            }
            if kind < 3.5f32 {
                g = v1 * 0.9f32;
            } else {
                let mut l1: f32 = sqrt(b1);
                let mut l2: f32 = sqrt(b2);
                let mut wall: f32 = exp(-(l2 - l1) * 7.0f32);
                g = -7.0f32 * wall * (v2 / max(l2, 0.001f32) - v1 / max(l1, 0.001f32)) * 0.06f32;
            }
        } else if kind < 5.5f32 {
            let mut q: V2 = u * 3.0f32 + 20.0f32;
            let mut t: f32 = tm * 0.5f32 + 23.0f32;
            let mut c: f32 = self.causticAt(q, t);
            let mut e: f32 = 0.04f32;
            g = V2::make((self.causticAt(q + V2::make((e, 0.0f32)), t) - c, self.causticAt(q + V2::make((0.0f32, e)), t) - c)) / e * 0.012f32;
            shine = (c - 0.12f32) * 0.9f32;
        } else if kind < 6.5f32 {
            let mut q: V2 = u * 2.5f32;
            let mut e: f32 = 0.05f32;
            let mut h: f32 = self.flowAt(q, tm);
            g = V2::make((self.flowAt(q + V2::make((e, 0.0f32)), tm) - h, self.flowAt(q + V2::make((0.0f32, e)), tm) - h)) / e * 0.1f32;
        } else {
            let mut q: V2 = u * 4.0f32 + V2::make((0.0f32, tm * 0.7f32));
            let mut c: V2 = floor(q);
            let mut best: f32 = 0.0f32;
            for j in (-1i32)..=1i32 {
                for i in (-1i32)..=1i32 {
                    let mut cell: V2 = c + V2::make((to_f32(i), to_f32(j)));
                    let mut a: f32 = self.hash21(cell);
                    let mut b: f32 = self.hash21(cell + 31.7f32);
                    if b < 0.35f32 {
                        continue;
                    }
                    let mut rad: f32 = 0.16f32 + 0.22f32 * a;
                    let mut pt: V2 = cell + 0.5f32 + V2::make((0.25f32 * (a - 0.5f32) + 0.08f32 * sin(tm * 2.3f32 + 6.283f32 * b), 0.2f32 * (b - 0.5f32)));
                    let mut v: V2 = q - pt;
                    let mut h2: f32 = rad * rad - dot(v, v);
                    if h2 > best {
                        best = h2;
                        g = -v / sqrt(h2 + rad * rad * 0.08f32) * 0.35f32;
                    }
                }
            }
        }
        let mut l: f32 = length(fv);
        if l > 0.001f32 && l < 50.0f32 {
            let mut ph: f32 = l * 10.0f32 - self.surfK().y * 7.0f32;
            let mut env: f32 = exp(-l * 0.9f32);
            g += fv / l * (10.0f32 * cos(ph) - 0.9f32 * sin(ph)) * env * 0.05f32;
        }
        return V3::make((g, shine));
    }

    #[inline]
    fn particleGlints(&self, mut q: V2, mut size: f32, mut a2: f32) -> V2 {
        let mut cs: f32 = self.glintCell();
        let mut c0: V2 = floor((q + self.reach2()) / cs);
        let mut r0: f32 = 0.035f32 * size;
        let mut r: f32 = max(r0, 1.5f32 / max(self.flowK().z, 1.0f32));
        let mut dim: f32 = r0 * r0 / (r * r);
        let mut n: f32 = clamp(ceil(1.7f32 * r / cs + 0.5f32), 1.0f32, 3.0f32);
        let mut rho: f32 = min(1.7f32 * r, (n - 0.5f32) * cs);
        let mut best: V2 = V2::make(0.0f32);
        for j in (-3i32)..=3i32 {
            if abs(to_f32(j)) > n {
                continue;
            }
            for i in (-3i32)..=3i32 {
                if abs(to_f32(i)) > n {
                    continue;
                }
                let mut c: V2 = c0 + V2::make((to_f32(i), to_f32(j)));
                if c.x < 0.0f32 || c.y < 0.0f32 || c.x > self.glintN2().x - 1.0f32 || c.y > self.glintN2().y - 1.0f32 {
                    continue;
                }
                let mut t: V4 = self.glintAt(c);
                if t.z <= 0.0f32 {
                    continue;
                }
                let mut dv: V2 = q - ((c + t.xy() * 2.0f32 - 0.5f32) * cs - self.reach2());
                let mut d2: f32 = dot(dv, dv);
                let mut w: f32 = max(1.0f32 - d2 / (rho * rho), 0.0f32);
                let mut spot: f32 = exp(-2.0f32 * d2 / (r * r)) * w * w;
                if spot <= best.x {
                    continue;
                }
                let mut nh: f32 = cos((1.0f32 - (t.z * 255.0f32 - 1.0f32) / 254.0f32) * 3.14159265f32);
                let mut qq: f32 = nh * nh * (a2 - 1.0f32) + 1.0f32;
                let mut lobe: f32 = if nh > 0.0f32 { a2 / max(qq, 0.0001f32) } else { 0.0f32 };
                best = V2::make((spot, lobe * lobe + SKY_FLAT));
            }
        }
        return V2::make((dim * best.x, best.y));
    }

    #[inline]
    fn smoothTaps(&self, mut g: V2) -> V4 {
        let mut t: V2 = g - 0.5f32;
        let mut i: V2 = floor(t);
        let mut f: V2 = t - i;
        let mut f2: V2 = f * f;
        let mut f3: V2 = f2 * f;
        let mut w0: V2 = (1.0f32 - 3.0f32 * f + 3.0f32 * f2 - f3) / 6.0f32;
        let mut w1: V2 = (4.0f32 - 6.0f32 * f2 + 3.0f32 * f3) / 6.0f32;
        let mut w2: V2 = (1.0f32 + 3.0f32 * f + 3.0f32 * f2 - 3.0f32 * f3) / 6.0f32;
        let mut w3: V2 = f3 / 6.0f32;
        let mut a: V2 = i - 0.5f32 + w1 / (w0 + w1);
        let mut b: V2 = i + 1.5f32 + w3 / (w2 + w3);
        return V4::make((a, b));
    }

    #[inline]
    fn smoothShare(&self, mut g: V2) -> V2 {
        let mut f: V2 = g - 0.5f32 - floor(g - 0.5f32);
        let mut f2: V2 = f * f;
        let mut f3: V2 = f2 * f;
        return (1.0f32 - 3.0f32 * f + 3.0f32 * f2 - f3) / 6.0f32 + (4.0f32 - 6.0f32 * f2 + 3.0f32 * f3) / 6.0f32;
    }

    #[inline]
    fn liqSmooth(&self, mut g: V2) -> V4 {
        let mut v: V4 = V4::make(0.0f32);
        if self.mapSmooth() < 0.5f32 {
            v = self.liqAt(g);
        } else {
            let mut t: V4 = self.smoothTaps(g);
            let mut s: V2 = self.smoothShare(g);
            let mut top: V4 = mix(self.liqAt(V2::make((t.z, t.y))), self.liqAt(t.xy()), s.x);
            let mut bot: V4 = mix(self.liqAt(t.zw()), self.liqAt(V2::make((t.x, t.w))), s.x);
            v = mix(bot, top, s.y);
        }
        return v;
    }

    #[inline]
    fn hgtSmooth(&self, mut g: V2) -> V4 {
        let mut v: V4 = V4::make(0.0f32);
        if self.mapSmooth() < 0.5f32 {
            v = self.hgtAt(g);
        } else {
            let mut t: V4 = self.smoothTaps(g);
            let mut s: V2 = self.smoothShare(g);
            let mut top: V4 = mix(self.hgtAt(V2::make((t.z, t.y))), self.hgtAt(t.xy()), s.x);
            let mut bot: V4 = mix(self.hgtAt(t.zw()), self.hgtAt(V2::make((t.x, t.w))), s.x);
            v = mix(bot, top, s.y);
        }
        return v;
    }

    #[inline]
    fn inkTap(&self, mut c: V2) -> V4 {
        return self.inkAt(clamp(c, V2::make(0.5f32), self.flowN2() + 1.5f32));
    }

    #[inline]
    fn inkSmooth(&self, mut g: V2) -> V4 {
        let mut v: V4 = V4::make(0.0f32);
        if self.mapSmooth() < 0.5f32 {
            let mut b: V2 = floor(g - 0.5f32) + 0.5f32;
            let mut f: V2 = g - b;
            v = mix(mix(self.inkTap(b), self.inkTap(b + V2::make((1.0f32, 0.0f32))), f.x), mix(self.inkTap(b + V2::make((0.0f32, 1.0f32))), self.inkTap(b + V2::make((1.0f32, 1.0f32))), f.x), f.y);
        } else {
            let mut t: V4 = self.smoothTaps(g);
            let mut s: V2 = self.smoothShare(g);
            let mut top: V4 = mix(self.inkTap(V2::make((t.z, t.y))), self.inkTap(t.xy()), s.x);
            let mut bot: V4 = mix(self.inkTap(t.zw()), self.inkTap(V2::make((t.x, t.w))), s.x);
            v = mix(bot, top, s.y);
        }
        return v;
    }

    #[inline]
    fn dyeTap(&self, mut c: V2) -> V4 {
        let mut dm: V4 = self.inkAt(clamp(c, V2::make(0.5f32), self.flowN2() + 1.5f32));
        let mut a: f32 = clamp(dm.w, 0.0f32, 1.0f32);
        if a < 0.003f32 {
            return V4::make(0.0f32);
        }
        let mut q: f32 = -log(1.0f32 - a * DYE_SHARE);
        return V4::make((-log(clamp(dm.xyz() / a, 0.004f32, 1.0f32)) * q, q));
    }

    #[inline]
    fn dyeAt(&self, mut g: V2, mut none: V3) -> V4 {
        let mut b: V2 = floor(g - 0.5f32) + 0.5f32;
        let mut f: V2 = g - b;
        let mut d: V4 = mix(mix(self.dyeTap(b), self.dyeTap(b + V2::make((1.0f32, 0.0f32))), f.x), mix(self.dyeTap(b + V2::make((0.0f32, 1.0f32))), self.dyeTap(b + V2::make((1.0f32, 1.0f32))), f.x), f.y);
        if d.w < 0.0005f32 {
            return V4::make((none, 0.0f32));
        }
        return V4::make((exp(-d.xyz() / d.w), clamp((1.0f32 - exp(-d.w)) / DYE_SHARE, 0.0f32, 1.0f32)));
    }

    #[inline]
    fn inkShareAt(&self, mut g: V2, mut c0: V3, mut a0: f32) -> f32 {
        let mut b: V2 = floor(g - 0.5f32) + 0.5f32;
        let mut f: V2 = g - b;
        let mut d: V4 = mix(mix(self.dyeTap(b), self.dyeTap(b + V2::make((1.0f32, 0.0f32))), f.x), mix(self.dyeTap(b + V2::make((0.0f32, 1.0f32))), self.dyeTap(b + V2::make((1.0f32, 1.0f32))), f.x), f.y);
        let mut q0: f32 = -log(max(1.0f32 - clamp(a0, 0.0f32, 1.0f32) * DYE_SHARE, 1e-4f32));
        let mut k0: V3 = -log(clamp(c0, 0.004f32, 1.0f32)) * q0;
        let mut all: f32 = d.x + d.y + d.z + d.w;
        let mut mine: f32 = k0.x + k0.y + k0.z + q0;
        return if all > mine { 1.0f32 - mine / all } else { 0.0f32 };
    }

    #[inline]
    fn ownDye(&self, mut c0: V3, mut a0: f32) -> V4 {
        let mut q0: f32 = -log(max(1.0f32 - clamp(a0, 0.0f32, 1.0f32) * DYE_SHARE, 1e-4f32));
        return V4::make((-log(clamp(c0, 0.004f32, 1.0f32)) * q0, q0));
    }

    #[inline]
    fn liquidsAt(&self, mut g: V2, mut none: V3) -> V4 {
        let mut d: V4 = self.inkSmooth(g);
        if d.w < 0.002f32 {
            return V4::make((none, 0.0f32));
        }
        return V4::make((clamp(d.xyz() / d.w, 0.0f32, 1.0f32), clamp(d.w, 0.0f32, 1.0f32)));
    }

    #[inline]
    fn halfV(&self, ) -> V3 {
        return normalize(self.lamp().xyz() + V3::make((0.0f32, 0.0f32, 1.0f32)));
    }

    #[inline]
    fn lampFlat(&self, mut wr: f32) -> f32 {
        return (max(self.lamp().z, LAMP_Z0) + wr) / (1.0f32 + wr);
    }

    #[inline]
    fn lampShare(&self, mut wr: f32) -> f32 {
        let mut lt: f32 = clamp(self.lightCol().w, 0.0f32, 1.0f32);
        let mut lf: f32 = self.lampFlat(wr);
        return lt * (0.08f32 + lf) / (0.08f32 + lt * lf);
    }

    #[inline]
    fn surfaceLight(&self, mut sf: V3, mut str: f32, mut l: V3) -> f32 {
        let mut nd3: V3 = normalize(V3::make((-sf.xy() * str * 1.4f32, 1.0f32)));
        return str * ((dot(nd3, l) - l.z) * 1.6f32 + sf.z);
    }

    #[inline]
    fn toLin(&self, mut c: V3) -> V3 {
        return pow(max(c, V3::make(0.0f32)), V3::make(2.2f32));
    }

    #[inline]
    fn toSrgb(&self, mut c: V3) -> V3 {
        return pow(max(c, V3::make(0.0f32)), V3::make(0.4545455f32));
    }

    #[inline]
    fn lampLight(&self, mut n: V3, mut wr: f32) -> f32 {
        return clamp(self.lightCol().w, 0.0f32, 1.0f32) * max((dot(n, self.lamp().xyz()) + wr) / (1.0f32 + wr), 0.0f32);
    }

    #[inline]
    fn roomLight(&self, mut n: V3) -> f32 {
        return 0.08f32 * self.lamp().w - 0.05f32 * n.y * clamp(self.lightCol().w, 0.0f32, 1.0f32);
    }

    #[inline]
    fn skinLight(&self, mut n: V3, mut wr: f32) -> f32 {
        let mut level: f32 = 0.08f32 + clamp(self.lightCol().w, 0.0f32, 1.0f32) * self.lampFlat(wr);
        return max(self.roomLight(n) + self.lampLight(n, wr), 0.0f32) / level;
    }

    #[inline]
    fn skinSpec(&self, mut n: V3, mut a2: f32) -> f32 {
        let mut nh: f32 = max(dot(n, self.halfV()), 0.0f32);
        let mut q: f32 = nh * nh * (a2 - 1.0f32) + 1.0f32;
        let mut s: f32 = a2 / max(q, 0.0001f32);
        return s * s;
    }

    #[inline]
    fn domeHeight(&self, mut t: V4) -> f32 {
        return (t.x * 256.0f32 + t.y) * (255.0f32 / 65535.0f32) * (1.0f32 + DOME_LOW) - DOME_LOW;
    }

    #[inline]
    fn domeDepth(&self, mut d: f32, mut h: f32, mut wl: f32) -> f32 {
        return if d < 0.0f32 { wl * (sqrt(clamp(1.0f32 - h, 0.0f32, 1.0f32)) - 1.0f32) } else { d };
    }

    #[inline]
    fn domeAt(&self, mut d: f32, mut wl: f32) -> f32 {
        let mut t: f32 = clamp(1.0f32 + d / max(wl, 1.0f32), 0.0f32, 1.0f32);
        return sqrt(max(1.0f32 - t * t, 0.0f32));
    }

    #[inline]
    fn thickAt(&self, mut hgt: f32, mut dep: V2) -> f32 {
        let mut up: f32 = (1.0f32 - EDGE) * self.fullness();
        let mut dd: f32 = if self.thk().x > 0.5f32 { max(2.0f32 - dep.x, 0.04f32) } else { dep.x };
        if dep.y != 1.0f32 {
            dd = clamp(dd * dep.y, 0.04f32, 2.0f32);
        }
        return (EDGE + up * hgt) / (EDGE + up) * dd;
    }

    #[inline]
    fn passAt(&self, mut a: f32, mut th: f32) -> f32 {
        let mut t: f32 = 1.0f32 - a;
        if t < 0.001f32 {
            return 0.0f32;
        }
        return exp(th * log(t));
    }

    #[inline]
    fn waterPass(&self, mut a: f32, mut th: f32, mut hgt: f32, mut fc: f32) -> f32 {
        if fc < 1.0f32 {
            a = min(a, 0.9f32 + 0.1f32 * fc);
        }
        if self.clr() <= 0.0f32 {
            return self.passAt(a, th);
        }
        let mut g: f32 = smoothstep(HGT_CLEAR, 1.0f32, hgt);
        let mut w: f32 = min(self.clr(), 1.0f32) * g;
        let mut s: f32 = min(0.5f32 * th, 1.0f32);
        let mut tc: f32 = th * mix(1.0f32, s * s / max(hgt, HGT_CLEAR), w);
        if self.clr() > 1.0f32 {
            tc *= pow(0.03f32, 0.5f32 * min(self.clr() - 1.0f32, 2.0f32) * g);
        }
        return self.passAt(min(a, 1.0f32 - 0.1f32 * w), tc);
    }

    #[inline]
    fn waterFilter(&self, mut c: V4, mut pa: f32, mut s: f32, mut hgt: f32, mut dep: V2) -> V3 {
        let mut top: f32 = max(pa, c.w);
        let mut ab: f32 = clamp(c.w / max(top, 0.0001f32), 0.0f32, 1.0f32);
        let mut th: f32 = self.thickAt(hgt, dep) * s;
        let mut b: V3 = clamp(self.toLin(c.xyz()), 0.0f32, 1.0f32);
        return V3::make((self.waterPass(ab * (1.0f32 - b.x), th, hgt, dep.y), self.waterPass(ab * (1.0f32 - b.y), th, hgt, dep.y), self.waterPass(ab * (1.0f32 - b.z), th, hgt, dep.y)));
    }

    #[inline]
    fn dyeFilter(&self, mut c: V4, mut b: V4, mut pa: f32, mut s: f32, mut hgt: f32, mut dep: V2) -> V3 {
        let mut top: f32 = max(pa, max(c.w, b.w));
        let mut ac: f32 = clamp(c.w / max(top, 0.0001f32), 0.0f32, 1.0f32);
        let mut ab: f32 = clamp(b.w / max(top, 0.0001f32), 0.0f32, 1.0f32);
        let mut th: f32 = self.thickAt(hgt, dep) * s;
        let mut fc: V3 = max(mix(V3::make(1.0f32), self.toLin(c.xyz()), 1.0f32 - self.waterPass(ac, th, hgt, dep.y)), V3::make(0.0001f32));
        let mut fb: V3 = max(mix(V3::make(1.0f32), self.toLin(b.xyz()), 1.0f32 - self.waterPass(ab, th, hgt, dep.y)), V3::make(0.0001f32));
        return mix(V3::make(1.0f32), clamp(fc / fb, 0.0f32, 1.0f32), GLOW_DYE);
    }

    #[inline]
    fn gelLit(&self, mut c: V4, mut p: V2, mut d: f32, mut rr: f32, mut wl: f32, mut ce: V2, mut r: f32, mut sf: V3, mut ss: f32, mut kr: V2, mut sp: f32, mut lq: V4, mut pa: f32, mut fk: V3, mut dep: V2) -> V4 {
        let mut e: f32 = clamp(rr * 0.2f32, 1.5f32, 14.0f32);
        let mut g: V2 = V2::make(0.0f32);
        if self.fullness() > 0.0f32 || ss > 0.0f32 {
            let mut tp: V4 = self.accentTaps(p, e, r);
            g = V2::make((tp.x - tp.y, tp.z - tp.w));
        }
        let mut gl: f32 = length(g);
        let mut nd: V2 = if gl > 0.0001f32 { g / gl } else { V2::make(0.0f32) };
        let mut at: V2 = p - ce;
        let mut la: f32 = length(at);
        if la > 0.5f32 {
            let mut m: V2 = nd + at / la * 0.5f32;
            let mut lm: f32 = length(m);
            nd = if lm > 0.0001f32 { m / lm } else { nd };
        }
        nd *= min(gl / (2.0f32 * e) * 1.5f32, 1.0f32);
        let mut t: f32 = clamp(1.0f32 + d / max(wl, 1.0f32), 0.0f32, 1.0f32);
        let mut hgt: f32 = sqrt(max(1.0f32 - t * t, 0.0f32));
        let mut n0: V3 = normalize(V3::make((nd * (t * self.fullness()), max(hgt, 0.001f32))));
        let mut n: V3 = n0;
        if ss > 0.0f32 {
            n = normalize(V3::make((n0.xy() - sf.xy() * ss * 1.4f32, n0.z)));
        }
        let mut tight: f32 = clamp(self.skinK().x, 0.0f32, 1.0f32);
        let mut nk: V3 = n;
        if tight > 0.0f32 && ss > 0.0f32 {
            nk = normalize(V3::make((n0.xy() - kr * ss * 1.4f32, n0.z)));
        }
        let mut gloss: f32 = clamp(self.gelM().x, 0.0f32, 1.0f32);
        let mut mt: f32 = clamp(self.gelM().y, 0.0f32, 1.0f32);
        mt = mt * mt;
        let mut wr: f32 = mix(0.45f32, 0.25f32, gloss);
        let mut cl: f32 = self.cloud() * self.fullness();
        if cl > 0.0f32 {
            wr += cl * (1.6f32 - wr);
        }
        let mut ro: f32 = 1.0f32 - gloss;
        let mut al: f32 = mix(0.08f32, 0.7f32, ro * ro);
        let mut a2: f32 = al * al;
        let mut lt: f32 = clamp(self.lightCol().w, 0.0f32, 1.0f32);
        let mut lcol: V3 = self.toLin(self.lightCol().xyz());
        let mut e0: f32 = self.skinLight(n0, wr);
        let mut f2: f32 = self.fullness() * self.fullness();
        let mut lw: f32 = self.lampShare(wr);
        let mut shade: f32 = e0 / (1.0f32 - lw * f2 / (3.0f32 * (1.0f32 + f2)));
        let mut ll: f32 = self.lampLight(n0, wr);
        let mut tintL: V3 = mix(V3::make(1.0f32), lcol, ll / max(ll + max(self.roomLight(n0), 0.0f32), 0.0001f32));
        let mut s0: f32 = self.skinSpec(n0, a2);
        let mut sF: f32 = self.skinSpec(V3::make((0.0f32, 0.0f32, 1.0f32)), a2);
        let mut s1: f32 = s0;
        let mut f0: f32 = 0.02f32 + 0.9f32 * mt;
        let mut om: f32 = 1.0f32 - clamp(nk.z, 0.0f32, 1.0f32);
        let mut om2: f32 = om * om;
        let mut fr: f32 = f0 + (1.0f32 - f0) * om2 * om2 * om;
        let mut tr: f32 = 1.0f32;
        if tight > 0.0f32 {
            tr = 1.0f32 - tight * fr;
        }
        if ss > 0.0f32 {
            if tight > 0.0f32 {
                let mut dk: f32 = (self.skinLight(nk, wr) - e0) * 3.5f32;
                let mut dg: f32 = (self.skinLight(n, wr) - e0) * 3.5f32 + sf.z * 2.0f32 * lt;
                shade += ss * (dk + (dg - dk) * (1.0f32 - 0.7f32 * tight));
                let mut ai: f32 = mix(al, 0.7f32, 0.3f32 * tight);
                let mut a2i: f32 = ai * ai;
                s1 = self.skinSpec(nk, a2) * (1.0f32 + 0.5f32 * tight) + max(self.skinSpec(n, a2i) - self.skinSpec(nk, a2i), 0.0f32) * (1.0f32 - 0.4f32 * tight) * tr;
            } else {
                shade += ss * ((self.skinLight(n, wr) - e0) * 3.5f32 + sf.z * 2.0f32 * lt);
                s1 = self.skinSpec(n, a2);
            }
        }
        shade = max(shade, 0.0f32);
        let mut hl: f32 = lt * clamp((gloss * gloss * 0.9f32 + 0.05f32) * (s1 - sF), 0.0f32, 1.0f32);
        let mut up: f32 = clamp(0.5f32 - 0.5f32 * nk.y, 0.0f32, 1.0f32);
        let mut rf: f32 = lt * clamp(fr * (0.08f32 + 0.85f32 * up * up) - f0 * SKY_FLAT, 0.0f32, 1.0f32);
        let mut top: f32 = max(pa, c.w);
        let mut ab: f32 = clamp(c.w / max(top, 0.0001f32), 0.0f32, 1.0f32);
        let mut cv: f32 = 1.0f32 - self.waterPass(ab, self.thickAt(hgt, dep), hgt, dep.y);
        let mut sc: f32 = if cl > 0.0f32 { cl * (1.0f32 - exp(-2.0f32 * hgt * dep.x)) } else { 0.0f32 };
        if sc > 0.0f32 {
            cv = 1.0f32 - (1.0f32 - cv) * (1.0f32 - 0.8f32 * sc);
        }
        let mut base: V3 = self.toLin(c.xyz());
        let mut hue: V3 = base / max(max(base.x, max(base.y, base.z)), 0.05f32);
        let mut mc: V3 = lcol * mix(V3::make(1.0f32), hue, mt);
        let mut dc: V3 = lcol * mix(V3::make(1.0f32), hue, 0.3f32 * ab * hgt * self.fullness());
        let mut fm: f32 = clamp(self.flake().y, 0.0f32, 1.0f32);
        let mut fkm: f32 = max(max(fk.x, max(fk.y, fk.z)), 0.0001f32);
        let mut fc: V3 = dc * mix(V3::make(1.0f32), hue, fm * fm) * (fk / fkm);
        let mut rgb: V3 = min(base * tintL * shade + mc * (hl + rf), V3::make(1.0f32));
        if sc > 0.0f32 {
            let mut scol: V3 = mix(V3::make(1.0f32), lcol, lw) * pow(hue, V3::make(0.5f32 + 1.5f32 * hgt * max(ab, 0.3f32))) * clamp(0.3f32 * min(lt + self.lamp().w, 1.0f32) + 0.7f32 * e0, 0.0f32, 1.0f32);
            rgb = mix(rgb, min(scol, V3::make(1.0f32)), 0.6f32 * sc);
        }
        let mut pm: f32 = 1.0f32 + 0.45f32 * lq.z;
        rgb = clamp(rgb * pm * pm + dc * (max(lq.z, 0.0f32) * 0.12f32), 0.0f32, 1.0f32);
        let mut ps: f32 = clamp(max(lq.z, 0.0f32) * 1.5f32, 0.0f32, 1.0f32);
        let mut thin: f32 = self.fullness() * (1.0f32 - hgt);
        let mut far: f32 = smoothstep(-0.2f32, 0.6f32, dot(nd, -self.lamp().xy()));
        let mut thru: f32 = 0.4f32 * thin * sqrt(thin) * far;
        let mut kc: V3 = lcol * mix(V3::make(1.0f32), hue, 0.35f32 * ab);
        if cl > 0.0f32 {
            thru = mix(thru, 0.5f32 * exp(-(1.5f32 + 3.0f32 * ab) * hgt) * mix(far, 1.0f32, 0.5f32), cl);
            kc = lcol * mix(V3::make(1.0f32), pow(hue, V3::make(1.0f32 + hgt)), min((0.35f32 + 0.5f32 * self.cloud()) * ab, 1.0f32));
        }
        let mut rk: f32 = lt * clamp(thru * (1.0f32 - mt), 0.0f32, 1.0f32);
        rgb = mix(rgb, kc, rk);
        let mut sk: f32 = clamp(sp, 0.0f32, 1.0f32) * fkm * lt;
        if tight > 0.0f32 {
            sk *= tr;
        }
        rgb = min(rgb + fc * sk, V3::make(1.0f32));
        let mut tk: f32 = ps + hl + rf + rk + sk;
        let mut lc: V3 = V3::make(1.0f32);
        if tk > 0.0001f32 {
            lc = (dc * ps + fc * sk + mc * (hl + rf) + kc * rk) / tk;
        }
        let mut ls: f32 = 1.0f32 - (1.0f32 - ps) * (1.0f32 - hl) * (1.0f32 - rf) * (1.0f32 - rk) * (1.0f32 - sk);
        let mut ba: f32 = top * cv;
        let mut lo: f32 = (top - ba) * ls;
        let mut oa: f32 = ba + lo;
        if oa <= 0.0001f32 {
            return V4::make((self.toSrgb(rgb), 0.0f32));
        }
        return V4::make((self.toSrgb((rgb * ba + lc * lo) / oa), oa));
    }

    #[inline]
    fn shellGlow(&self, mut cz: f32, mut h: f32, mut kk: f32, mut n: f32) -> V2 {
        let mut c: f32 = max(cz, 0.0001f32);
        let mut x: f32 = sqrt(0.5f32 * h) / (if abs(n - 1.0f32) < 0.0001f32 { c } else { pow(c, max(n, 0.0f32)) });
        let mut s: f32 = min(x, 1.0f32);
        if n > 1.0f32 {
            let mut xs: f32 = min(x, 16.0f32);
            s = mix(s, xs / pow(1.0f32 + xs * xs * xs * xs, 0.25f32), clamp(n - 1.0f32, 0.0f32, 1.0f32));
        }
        if kk < 0.001f32 {
            return V2::make((s, 0.0f32));
        }
        let mut a: f32 = 1.0f32 - exp(-kk * s);
        return V2::make((a / (1.0f32 - exp(-kk)), a));
    }

    #[inline]
    fn liquidLight(&self, mut c: V4, mut pa: f32, mut hgt: f32, mut dep: V2, mut cl: f32) -> V3 {
        let mut top: f32 = max(pa, c.w);
        let mut ab: f32 = clamp(c.w / max(top, 0.0001f32), 0.0f32, 1.0f32);
        let mut b: V3 = clamp(self.toLin(c.xyz()), 0.0f32, 1.0f32);
        let mut th: f32 = self.thickAt(hgt, dep);
        let mut tm: f32 = self.thickAt(1.0f32, dep);
        let mut v: V3 = V3::make(0.0f32);
        let mut vm: V3 = V3::make(0.0f32);
        for i in 0i32..3i32 {
            let mut ai: f32 = ab * (1.0f32 - b[(i) as usize]);
            let mut t: f32 = self.waterPass(ai, th, hgt, dep.y);
            let mut tt: f32 = self.waterPass(ai, tm, 1.0f32, dep.y);
            let mut q: f32 = -log(max(t, 1e-6f32));
            let mut qm: f32 = -log(max(tt, 1e-6f32));
            let mut e: f32 = ab * b[(i) as usize];
            v[(i) as usize] = e * (if q < 1e-4f32 { th } else { th * (1.0f32 - t) / q });
            vm[(i) as usize] = e * (if qm < 1e-4f32 { tm } else { tm * (1.0f32 - tt) / qm });
        }
        v = mix(v, vm, 0.6f32 * cl);
        let mut sc: f32 = self.shellGlow(hgt, self.lqG().y, self.lqG().z, self.edgeN().y).y;
        return v * (1.0f32 - sc) + vm * (LIQ_CATCH * sc);
    }

    #[inline]
    fn flowStirAt(&self, mut g: V2) -> f32 {
        let mut g0: V2 = V2::make(0.5f32);
        let mut g1: V2 = self.flowN2() + 1.5f32;
        let mut tap: f32 = FLOW_TAP * CELL_REF / self.cellR();
        let mut spd: f32 = 0.0f32;
        let mut dx: V2 = V2::make(0.0f32);
        let mut dy: V2 = V2::make(0.0f32);
        for i in 0i32..FLOW_TAPS {
            let mut an: f32 = 0.2618f32 + 6.2832f32 * to_f32(i) / to_f32(FLOW_TAPS);
            let mut d: V2 = V2::make((cos(an), sin(an)));
            let mut v: V2 = (self.liqSmooth(clamp(g + d * tap, g0, g1)).xy() * 255.0f32 - 128.0f32) / 127.0f32 * 6.0f32;
            spd += length(v);
            dx += v * d.x;
            dy += v * d.y;
        }
        let mut r: f32 = FLOW_TAP * CELL_REF;
        let mut sc: f32 = 2.0f32 / (to_f32(FLOW_TAPS) * r);
        dx *= sc;
        dy *= sc;
        let mut slide: f32 = dx.y + dy.x;
        let mut shear: f32 = sqrt(2.0f32 * (dx.x * dx.x + dy.y * dy.y) + slide * slide);
        let mut kept: f32 = self.liqSmooth(clamp(g, g0, g1)).w * 255.0f32;
        if kept < 254.5f32 {
            let mut m: f32 = kept / 254.0f32;
            shear = STIR_MOST * m * m;
        }
        let mut s: f32 = 0.75f32 * shear / FLOW_SHEAR + 0.25f32 * spd / (to_f32(FLOW_TAPS) * FLOW_FAST);
        return s;
    }

    #[inline]
    fn flowSpeedAt(&self, mut g: V2) -> f32 {
        let mut v: V2 = (self.liqSmooth(clamp(g, V2::make(0.5f32), self.flowN2() + 1.5f32)).xy() * 255.0f32 - 128.0f32) / 127.0f32 * 6.0f32;
        return length(v) / FLOW_FAST;
    }

    #[inline]
    fn flowClearAt(&self, mut s: f32) -> f32 {
        let mut u: f32 = smoothstep(0.0f32, FLOW_CLEAR_FULL, s / sqrt(1.0f32 + s * s));
        return pow(FLOW_CLEAR_MIN, abs(self.thk().y) * (if self.thk().y > 0.0f32 { u } else { 1.0f32 - u }));
    }

    #[inline]
    fn burn(&self, mut v: V3) -> V3 {
        let mut ex: V3 = max(v - 1.0f32, V3::make(0.0f32));
        let mut c: V3 = min(v, V3::make(1.0f32));
        return c + (1.0f32 - c) * (1.0f32 - exp(-1.5f32 * (ex.x + ex.y + ex.z)));
    }

    #[inline]
    fn glowOn(&self, mut dst: V4, mut e: V3, mut t: f32) -> V4 {
        let mut rgb: V3 = min(dst.xyz() * (1.0f32 - t) + e, V3::make(1.0f32));
        let mut a: f32 = dst.w * (1.0f32 - t) + t;
        return V4::make((rgb, min(max(a, max(rgb.x, max(rgb.y, rgb.z))), 1.0f32)));
    }

    #[inline]
    fn look(&self, mut p: V2, mut o: V4, mut da: f32, mut ca: V4, mut pa: f32, mut ow: f32, mut ia: f32, mut sa: f32, mut ga: V4, mut ce: V2, mut rr: f32, mut wl: f32, mut hk: f32, mut ac: f32, mut r: f32, mut pc: V2, mut glowOnly: bool) -> V4 {
        let mut sf: V3 = V3::make(0.0f32);
        let mut kr: V2 = V2::make(0.0f32);
        let mut ss: f32 = if self.surf().x > 0.5f32 { self.surf().y } else { 0.0f32 };
        let mut sp: f32 = 0.0f32;
        let mut sp0: f32 = 0.0f32;
        let mut lq: V4 = V4::make(0.0f32);
        let mut cf: V4 = ca;
        let mut shed: f32 = 0.0f32;
        let mut dep: f32 = 1.0f32;
        let mut gdep: f32 = 1.0f32;
        let mut fgl: f32 = 1.0f32;
        let mut inkShare: f32 = 0.0f32;
        let mut mixGlow: f32 = -1.0f32;
        let mut fcl: f32 = 1.0f32;
        let mut maps: bool = self.mapsOn();
        let mut liq: bool = maps && self.liqK().x + self.liqK().y > 0.0f32;
        let mut fls: bool = maps && self.flowS().x > 0.0f32;
        let mut hgts: bool = maps && (self.hgtK().x > 0.0f32 || self.hgtK().y > 0.0f32 || self.lqG().x > 0.0f32 || self.thk().y != 0.0f32);
        if (self.surf().x > 0.5f32 || fls || liq || hgts) && da < 1e4f32 && ac > AC_MIN {
            let mut sz: f32 = max(rr * self.surf().z, 1.0f32);
            let mut x0: V2 = (p - pc) / sz;
            let mut u: V2 = V2::make((dot(self.surfD().xy(), x0), dot(self.surfD().zw(), x0))) * self.surfK().x - self.surfM().xy();
            if self.surfM().z > 0.0f32 {
                let mut wa: V2 = u * 1.7f32 + self.surfW().xy();
                let mut wb: V2 = u * 3.9f32 + self.surfW().zw();
                let mut wv: V2 = V2::make((self.vnoise(wa), self.vnoise(wa + V2::make((7.3f32, 3.1f32))))) - 0.5f32;
                let mut wv2: V2 = V2::make((self.vnoise(wb), self.vnoise(wb + V2::make((3.1f32, 1.7f32))))) - 0.5f32;
                u += (wv * 1.2f32 + wv2 * 0.5f32) * self.surfM().z;
            }
            if self.surf().x > 0.5f32 {
                sf = self.surfaceAt(self.surf().x, u, self.surf().w, (p - self.surfF()) / sz);
                if self.skinK().x > 0.0f32 {
                    let mut kq: f32 = self.skinK().y * 6.2832f32 * self.surfK().x / max(self.surf().z, 0.05f32);
                    kr = sf.xy() / (1.0f32 + kq * kq);
                }
            }
            let mut q: V2 = (p - self.flowK().xy()) / max(self.flowK().z, 1.0f32);
            let mut g: V2 = self.gridAt(q);
            if fls {
                let mut lm: V4 = self.liqSmooth(g);
                shed = if self.wdy() > 0.5f32 { 0.0f32 } else { lm.z };
                let mut qp: V2 = q;
                if self.flowAge() > 0.0f32 {
                    qp -= (lm.xy() * 255.0f32 - 128.0f32) / 127.0f32 * 6.0f32 * self.flowAge();
                }
                let mut fg: f32 = clamp(self.flake().x, 0.0f32, 1.0f32);
                let mut fmt: f32 = clamp(self.flake().y, 0.0f32, 1.0f32);
                let mut fal: f32 = mix(0.08f32, 0.7f32, (1.0f32 - fg) * (1.0f32 - fg));
                let mut pg: V2 = self.particleGlints(qp, self.flowS().y, fal * fal);
                sp0 = self.flowS().x * pg.x;
                sp += sp0 * pg.y * (0.55f32 + 1.3f32 * fg) / 1.005f32 * (1.0f32 + 0.8f32 * fmt * fmt) / 1.008f32;
            }
            if liq {
                let mut inside: f32 = ow;
                let mut lm: V4 = self.liqSmooth(g);
                let mut vel: V2 = (lm.xy() * 255.0f32 - 128.0f32) / 127.0f32 * 6.0f32;
                let mut spd: f32 = length(vel);
                if self.liqK().x > 0.0f32 && ow > 0.0f32 {
                    let mut dy: V4 = V4::make(0.0f32);
                    if self.wdy() > 0.5f32 {
                        dy = self.liquidsAt(g, ca.xyz());
                        mixGlow = lm.z * 4.0f32;
                    } else {
                        dy = self.dyeAt(g, ca.xyz());
                        if self.glw().z != self.glw().w {
                            inkShare = ow * self.inkShareAt(g, ca.xyz(), ca.w);
                        }
                    }
                    let mut wet: f32 = clamp(1.0f32 - self.shoal() * self.shoalAt(p), 0.0f32, 1.0f32);
                    ca = mix(ca, V4::make((dy.xyz(), dy.w * pa)), ow * wet);
                }
                if self.liqK().y > 0.0f32 {
                    let mut align: f32 = smoothstep(0.03f32, 0.9f32, spd);
                    let mut dir: V2 = if spd > 0.0001f32 { vel / spd } else { V2::make((1.0f32, 0.0f32)) };
                    let mut face: f32 = cos(2.0f32 * atan2(dir.y, dir.x) - 1.8f32);
                    let mut silk: f32 = self.vnoise(V2::make((dot(q, dir) * 2.5f32, dot(q, V2::make((-dir.y, dir.x))) * 16.0f32)));
                    lq.z = self.liqK().y * align * face * (0.45f32 + 0.9f32 * silk) * inside;
                }
            }
            if hgts {
                let mut hm: V4 = self.hgtSmooth(g);
                let mut b: f32 = hm.z;
                let mut inside: f32 = ow * step(0.1f32, b);
                let mut bd: f32 = 2.0f32 * clamp((b * 255.0f32 - 64.0f32) / 191.0f32, 0.0f32, 1.0f32);
                if self.shoal() > 0.0f32 {
                    bd = bd - self.shoal() * self.shoalAt(p) * inside;
                }
                if self.hgtK().x > 0.0f32 {
                    let mut hs: V2 = (hm.xy() * 255.0f32 - 128.0f32) / 127.0f32 * 2.0f32 * inside;
                    let mut s0: f32 = ss;
                    ss = max(s0, self.hgtK().x);
                    sf = V3::make(((sf.xy() * s0 + hs * self.hgtK().x) / ss, sf.z * s0 / ss));
                    if self.skinK().x > 0.0f32 {
                        let mut oc: f32 = min(self.skinK().y, 0.3f32) / self.cellR();
                        let mut g0: V2 = V2::make(0.5f32);
                        let mut g1: V2 = self.flowN2() + 1.5f32;
                        let mut h1: V4 = self.hgtAt(clamp(g + V2::make((oc, 0.0f32)), g0, g1));
                        let mut h2: V4 = self.hgtAt(clamp(g - V2::make((oc, 0.0f32)), g0, g1));
                        let mut h3: V4 = self.hgtAt(clamp(g + V2::make((0.0f32, oc)), g0, g1));
                        let mut h4: V4 = self.hgtAt(clamp(g - V2::make((0.0f32, oc)), g0, g1));
                        let mut i1: f32 = inside;
                        let mut i2: f32 = inside;
                        let mut i3: f32 = inside;
                        let mut i4: f32 = inside;
                        let mut ha: V2 = h1.xy() * i1 + h2.xy() * i2 + h3.xy() * i3 + h4.xy() * i4;
                        let mut hq: V2 = (hs + (ha * 255.0f32 - 128.0f32 * (i1 + i2 + i3 + i4)) / 127.0f32 * 2.0f32) * 0.2f32;
                        let mut kh: f32 = self.skinK().y * 3.1416f32;
                        kr = (kr * s0 + hq * self.hgtK().x / (1.0f32 + kh * kh)) / ss;
                    }
                }
                if self.hgtK().y > 0.0f32 && inside > 0.0f32 {
                    let mut w: f32 = self.hgtK().y * inside;
                    dep = mix(1.0f32, max(bd, 0.04f32), w);
                    ca = V4::make((ca.xyz(), ca.w * (1.0f32 - 0.2f32 * w)));
                    cf = V4::make((cf.xyz(), cf.w * (1.0f32 - 0.2f32 * w)));
                }
                if self.lqG().x > 0.0f32 {
                    gdep = mix(1.0f32, max(bd, 0.04f32), inside * (1.0f32 - clamp(self.glw().x, 0.0f32, 1.0f32)));
                }
                let mut fGlow: bool = self.lqG().x > 0.0f32 && (self.lqG().w > 0.0f32 || self.glw().y > 0.0f32);
                if (fGlow || self.thk().y != 0.0f32) && ow > 0.0f32 {
                    let mut stir: f32 = self.flowStirAt(g);
                    if fGlow {
                        let mut fast: f32 = if self.glw().y > 0.0f32 { self.flowSpeedAt(g) } else { 0.0f32 };
                        fgl = mix(1.0f32, 1.0f32 + self.lqG().w * stir / sqrt(1.0f32 + stir * stir) + self.glw().y * fast / sqrt(1.0f32 + fast * fast), ow);
                    }
                    if self.thk().y != 0.0f32 {
                        fcl = mix(1.0f32, self.flowClearAt(stir), ow);
                    }
                }
            }
        }
        let mut tdp: V2 = V2::make((dep, 1.0f32));
        let mut tgd: V2 = V2::make((gdep, 1.0f32));
        if fcl != 1.0f32 {
            let mut fw: f32 = mix(1.0f32, fcl, smoothstep(HGT_CLEAR, 1.0f32, self.domeAt(da, wl)));
            tdp.y = fw;
            tgd.y = fw;
        }
        let mut fe: f32 = if self.flake().z > 0.0f32 { min(self.flake().z, 1.0f32) * (0.6f32 * min(sp0 * sp0, 1.0f32) + 0.5f32 * self.flowS().x * shed * (1.0f32 - exp(-2.0f32 * self.cloud() * self.fullness()))) } else { 0.0f32 };
        let mut gS: V3 = V3::make(0.0f32);
        let mut gT: f32 = 0.0f32;
        let mut gF: V3 = V3::make(0.0f32);
        if ia > 0.0f32 && (ac > 0.0f32 || self.fxA().y > 0.0f32) {
            let mut cz: f32 = self.domeAt(da, wl);
            let mut sh: f32 = clamp(ia / max(wl, 1.0f32), 0.001f32, 1.0f32);
            let mut sg: V2 = self.shellGlow(cz, sh, self.fxA().x, self.edgeN().x);
            let mut kk: f32 = sa;
            if self.fxB() > 0.0f32 {
                let mut at: V2 = p - ce;
                let mut la: f32 = length(at);
                let mut to: V2 = self.fxF() - ce;
                let mut lt: f32 = length(to);
                let mut facing: f32 = if lt > 0.5f32 && la > 0.5f32 { 0.5f32 + 0.5f32 * dot(to / lt, at / la) } else { 0.5f32 };
                kk *= mix(1.0f32, 0.15f32 + 1.7f32 * (1.0f32 - facing) * (1.0f32 - facing), self.fxB());
            }
            if ss > 0.0f32 {
                let mut gd: V3 = normalize(mix(V3::make((0.0f32, 0.0f32, 1.0f32)), self.lamp().xyz(), clamp(self.lightCol().w, 0.0f32, 1.0f32)));
                if self.skinK().x > 0.0f32 {
                    kk *= max(1.0f32 + self.surfaceLight(V3::make((kr, sf.z)), ss, gd), 0.0f32);
                } else {
                    kk *= max(1.0f32 + self.surfaceLight(sf, ss, gd), 0.0f32);
                }
            }
            let mut eg: f32 = sg.x * max(kk, 0.0f32);
            let mut fg: V3 = V3::make(1.0f32);
            if GLOW_DYE > 0.0f32 {
                let mut ci: f32 = sqrt(sh * (2.0f32 - sh));
                let mut fw: V3 = mix(self.dyeFilter(ca, cf, pa, 1.0f32, cz, tdp), self.waterFilter(ca, pa, 1.0f32, cz, tdp), smoothstep(ci, min(ci + 0.3f32, 1.0f32), cz));
                fg = 0.5f32 + 0.5f32 * fw;
            }
            let mut gl: V3 = self.toSrgb(self.toLin(ga.xyz()) * fg) * eg;
            let mut cl: f32 = self.cloud() * self.fullness();
            if cl > 0.0f32 {
                let mut x: f32 = clamp(-da / max(wl, 1.0f32), 0.0f32, 1.0f32);
                let mut es: f32 = max(kk, 0.0f32) * min(self.lqG().y / 0.01f32, 1.0f32) * 0.5f32 * (1.0f32 - exp(-2.0f32 * cl)) * exp(-2.0f32 * x * (1.0f32 + 2.0f32 * cl));
                let mut dx: f32 = min(2.0f32 * x, 1.0f32);
                let mut wt: V3 = self.toLin(cf.xyz());
                wt = wt / max(max(wt.x, max(wt.y, wt.z)), 0.05f32);
                let mut wa: f32 = clamp(cf.w / max(max(pa, cf.w), 0.0001f32), 0.0f32, 1.0f32);
                let mut st: V3 = self.toLin(ga.xyz()) * mix(V3::make(1.0f32), wt, wa * dx);
                if GLOW_DYE > 0.0f32 {
                    st *= self.dyeFilter(ca, cf, pa, dx, cz, tdp);
                }
                gl += self.toSrgb(st) * es;
            }
            gS = self.burn(gl) * ac;
            let mut mt: f32 = clamp(self.gelM().y, 0.0f32, 1.0f32);
            let mut f0: f32 = 0.02f32 + 0.9f32 * mt * mt;
            let mut czm: f32 = max(cz, 0.001f32);
            let mut om: f32 = 1.0f32 - czm / sqrt(czm * czm + self.fullness() * self.fullness() * (1.0f32 - czm * czm));
            let mut om2: f32 = om * om;
            gT = ac * (1.0f32 - (1.0f32 - sg.y) * (1.0f32 - (1.0f32 - f0) * om2 * om2 * om));
            if self.fxA().y > 0.0f32 && da > 0.0f32 {
                gS += ga.xyz() * ((1.0f32 - ac) * self.fxA().y * 0.6f32 * min(sa, 1.5f32) * exp(-da / max(rr * 0.21f32, 1.0f32)) * hk);
            }
        }
        if fe > 0.0f32 && ac > 0.0f32 {
            let mut ff: V3 = if GLOW_DYE > 0.0f32 { self.dyeFilter(ca, cf, pa, 0.5f32, self.domeAt(da, wl), tdp) } else { V3::make(1.0f32) };
            gF = self.toSrgb(self.toLin(self.emitCol()) * ff) * (fe * ac);
        }
        if glowOnly {
            return V4::make((gS, max(gT, max(gS.x, max(gS.y, gS.z)))));
        }
        let mut lk: f32 = clamp(self.lightCol().w, 0.0f32, 1.0f32);
        lq = V4::make((lq.xy(), lq.zw() * lk));
        let mut cs: V4 = ca;
        if (self.fullness() > 0.0f32 || ss > 0.0f32 || sp > 0.0f32 || liq || self.hgtK().y > 0.0f32 || self.clr() > 0.0f32 || fcl != 1.0f32) && ac > AC_MIN {
            let mut fk: V3 = V3::make(1.0f32);
            if GLOW_DYE > 0.0f32 && sp > 0.0f32 {
                fk = self.dyeFilter(ca, cf, pa, 0.5f32, self.domeAt(da, wl), tdp);
            }
            cs = self.gelLit(ca, p, da, rr, wl, ce, r, sf, ss, kr, sp, lq, pa, fk, tdp);
        }
        o = self.over(o, cs, ac);
        if self.glowOver() < 0.5f32 && (gT > 0.0f32 || gS.x + gS.y + gS.z > 0.0f32) {
            o = self.glowOn(o, gS, gT);
        }
        if gF.x + gF.y + gF.z > 0.0f32 {
            o = self.glowOn(o, gF, 0.0f32);
        }
        if self.lqG().x > 0.0f32 && ac > AC_MIN {
            let mut own: f32 = if mixGlow >= 0.0f32 { mixGlow } else { mix(1.0f32 + self.glw().z, 1.0f32 + self.glw().w, inkShare) };
            let mut lv: V3 = self.burn(self.toSrgb(self.toLin(o.xyz()) + self.liquidLight(ca, pa, self.domeAt(da, wl), tgd, self.cloud() * self.fullness()) * (self.lqG().x * fgl * ac * own)));
            o = V4::make((lv, min(max(o.w, max(lv.x, max(lv.y, lv.z))), 1.0f32)));
        }
        return o;
    }
}

impl V2 {
    #[inline]
    pub fn xy(self) -> V2 {
        V2::new(self.x, self.y)
    }
}

impl V3 {
    #[inline]
    pub fn xy(self) -> V2 {
        V2::new(self.x, self.y)
    }
    #[inline]
    pub fn xyz(self) -> V3 {
        V3::new(self.x, self.y, self.z)
    }
    #[inline]
    pub fn yzx(self) -> V3 {
        V3::new(self.y, self.z, self.x)
    }
}

impl V4 {
    #[inline]
    pub fn xy(self) -> V2 {
        V2::new(self.x, self.y)
    }
    #[inline]
    pub fn xyz(self) -> V3 {
        V3::new(self.x, self.y, self.z)
    }
    #[inline]
    pub fn yzx(self) -> V3 {
        V3::new(self.y, self.z, self.x)
    }
    #[inline]
    pub fn zw(self) -> V2 {
        V2::new(self.z, self.w)
    }
}
