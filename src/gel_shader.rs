//! swipely's goo shader (`res/raw/goo.agsl`) for the frame, on the processor: the same functions,
//! names and constants as `win/goo.hlsl`, which the graphics card runs, line for line, so either
//! draws the same picture. The card draws it wherever there is one; this draws it where there is
//! none, and lets the tests look at the picture. [`uniforms`] works out the constants both read
//! (what swipely's `GooPass.draw` sets), from the engine's [`Maps`] and the look [`Gel`].

// The shader's own numbers (its 6.2832 and 3.1416, its dye share), as it writes them.
#![allow(clippy::approx_constant, clippy::excessive_precision)]

use crate::liquid::{Gel, Maps};
use crate::raster::Picture;
use std::ops::{Add, Div, Mul, Neg, Sub};

/// The shader's `Goo` constants: 24 float4s, in its order (see `goo.hlsl`).
pub type Uniforms = [[f32; 4]; 24];

/// What a map holds where the engine drew none: no flow, a flat surface outside the liquid, no
/// dye, no glint.
pub const STILL: u32 = 0xFF80_8000;

/// Where the goo is in its picture: its box (left, top, right, bottom, pixels), pixels a DIP, and
/// its half width (pixels).
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub bounds: (f32, f32, f32, f32),
    pub scale: f32,
    pub half: f32,
}

/// The shader's constants for the goo `place`d in a picture `size` pixels big, with the engine's
/// `maps` and the look `gel`: what swipely's `GooPass.draw` sets.
pub fn uniforms(maps: &Maps, gel: &Gel, place: Place, size: (u32, u32)) -> Uniforms {
    let (l, t, r, b) = place.bounds;
    let s = place.scale;
    let half = place.half.max(1.0);
    let look = &maps.look;
    let glow = &gel.glow;
    let lamp = &gel.lamp;
    let col = |c: i32, sh: u32| ((c as u32 >> sh) & 0xFF) as f32 / 255.0;
    // The skin glow, as `innerGlow` and `put` set it (no flare: Skin glow motion isn't read here).
    let inner = if gel.inner && glow.strength > 0.0 { glow.thickness.max(engine::frame::glow::MIN_SHELL) } else { 0.0 };
    let (sa, ia) =
        if inner > 0.0 { (glow.strength, (inner * half).max(0.25 * (inner / 0.01).min(1.0))) } else { (0.0, 0.0) };
    let tau = if inner > 0.0 { glow.tau() } else { 0.0 };
    let flow_lit = if gel.liquid_glow > 0.0 && look.flow_glow { gel.flow_glow } else { 0.0 };
    let flow_clr = if look.flow_clear { gel.flow_clear.clamp(-1.0, 1.0) } else { 0.0 };
    let flake_glow = if look.flake_glow >= 0.0 { look.flake_glow } else { sa };
    let surface = if gel.surface_strength > 0.0 { gel.surface } else { 0 };
    let st = &maps.surface;
    let (cx, cy) = (l + maps.middle.0 * s, t + maps.middle.1 * s);
    // The spine its round ends are drawn round: the box, its half width in from each side.
    let (mx, my) = ((l + r) / 2.0, (t + b) / 2.0);
    let spine = [(l + half).min(mx), (t + half).min(my), (r - half).max(mx), (b - half).max(my)];
    let (dye, solid) = maps.base;
    [
        [tau, glow.bloom, 0.0, gel.soft * s],
        [0.0, 0.0, 10.0 * s, gel.fullness.clamp(0.0, 1.0)],
        [col(lamp.color, 16), col(lamp.color, 8), col(lamp.color, 0), lamp.strength],
        [lamp.x, lamp.y, lamp.z, lamp.ambient],
        [gel.emission[0], gel.emission[1], gel.emission[2], gel.cloud.clamp(0.0, 1.0)],
        [gel.clear_thin.clamp(0.0, 3.0), if gel.clear_thick { 1.0 } else { 0.0 }, flow_clr, 0.0],
        [gel.liquid_glow.max(0.0), glow.thickness.clamp(engine::frame::glow::MIN_SHELL, 1.0), glow.tau(), flow_lit],
        [glow.edge_focus, glow.edge_focus, gel.gloss.clamp(0.0, 1.0), gel.reflect.clamp(0.0, 1.0)],
        [gel.skin_tight.clamp(0.0, 1.0), skin_reach(gel.skin_tight), -1e5, -1e5],
        [surface as f32, gel.surface_strength, gel.surface_size, st.time],
        [st.offset.0, st.offset.1, st.warp, 0.0],
        [st.zoom, st.clock, look.ink, look.pearl],
        st.turn,
        st.waves,
        [cx, cy, maps.radius * s, 1.0],
        [look.brightness, look.size, 0.0, 0.0],
        [maps.reach.0, maps.reach.1, maps.cells.0, maps.cells.1],
        [maps.glint_cols as f32, maps.glint_rows as f32, maps.glint_cell, 0.0],
        [
            if look.flake_gloss >= 0.0 { look.flake_gloss } else { gel.gloss },
            if look.flake_reflect >= 0.0 { look.flake_reflect } else { gel.reflect },
            flake_glow,
            0.0,
        ],
        [look.surface_from_liquid, look.see_through, size.0 as f32, size.1 as f32],
        [dye[0], dye[1], dye[2], solid],
        [sa, ia, half, 1.0],
        [gel.emission[0], gel.emission[1], gel.emission[2], 1.0],
        spine,
    ]
}

/// Skin tightness as the membrane's screening length, radii (swipely's `GooPass.skinReach`).
fn skin_reach(skin: f32) -> f32 {
    let t = skin.clamp(0.0, 1.0);
    0.25 * t / (1.0 - t).max(0.02)
}

// --- Vectors, as the shader has them ---

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct V2(f32, f32);
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct V3(f32, f32, f32);
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct V4(f32, f32, f32, f32);

macro_rules! ops {
    ($t:ident, $($f:tt),+) => {
        impl Add for $t { type Output = $t; fn add(self, o: $t) -> $t { $t($(self.$f + o.$f),+) } }
        impl Sub for $t { type Output = $t; fn sub(self, o: $t) -> $t { $t($(self.$f - o.$f),+) } }
        impl Mul for $t { type Output = $t; fn mul(self, o: $t) -> $t { $t($(self.$f * o.$f),+) } }
        impl Div for $t { type Output = $t; fn div(self, o: $t) -> $t { $t($(self.$f / o.$f),+) } }
        impl Mul<f32> for $t { type Output = $t; fn mul(self, o: f32) -> $t { $t($(self.$f * o),+) } }
        impl Div<f32> for $t { type Output = $t; fn div(self, o: f32) -> $t { $t($(self.$f / o),+) } }
        impl Add<f32> for $t { type Output = $t; fn add(self, o: f32) -> $t { $t($(self.$f + o),+) } }
        impl Sub<f32> for $t { type Output = $t; fn sub(self, o: f32) -> $t { $t($(self.$f - o),+) } }
        impl Neg for $t { type Output = $t; fn neg(self) -> $t { $t($(-self.$f),+) } }
        #[allow(dead_code)]
        impl $t {
            fn splat(v: f32) -> $t { $t($({ let _ = $f; v }),+) }
            fn map(self, f: impl Fn(f32) -> f32) -> $t { $t($(f(self.$f)),+) }
            fn zip(self, o: $t, f: impl Fn(f32, f32) -> f32) -> $t { $t($(f(self.$f, o.$f)),+) }
            fn dot(self, o: $t) -> f32 { 0.0 $(+ self.$f * o.$f)+ }
            fn length(self) -> f32 { self.dot(self).sqrt() }
            fn lerp(self, o: $t, t: f32) -> $t { self + (o - self) * t }
            fn clamp(self, lo: f32, hi: f32) -> $t { self.map(|v| v.clamp(lo, hi)) }
        }
    };
}
ops!(V2, 0, 1);
ops!(V3, 0, 1, 2);
ops!(V4, 0, 1, 2, 3);

impl V3 {
    fn normalize(self) -> V3 {
        self / self.length()
    }
    fn at(self, i: usize) -> f32 {
        [self.0, self.1, self.2][i]
    }
}

impl V4 {
    fn rgb(self) -> V3 {
        V3(self.0, self.1, self.2)
    }
}

fn map(data: &[u32], w: usize, h: usize, none: u32) -> Map<'_> {
    Map { data, w: w.max(1), h: h.max(1), none }
}

fn v4(a: [f32; 4]) -> V4 {
    V4(a[0], a[1], a[2], a[3])
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn fract(x: f32) -> f32 {
    x - x.floor()
}

fn step(edge: f32, x: f32) -> f32 {
    if x < edge { 0.0 } else { 1.0 }
}

const AC_MIN: f32 = 0.001;
const DYE_SHARE: f32 = 0.997_521_25;
const EDGE: f32 = 0.08;
const GLOW_DYE: f32 = 1.0;
const LIQ_CATCH: f32 = 0.8;
const SKY_FLAT: f32 = 0.2925;
const LAMP_Z0: f32 = 0.66063;
const HGT_CLEAR: f32 = 0.35;
const FLOW_FAST: f32 = 3.0;
const FLOW_SHEAR: f32 = 20.0;
const FLOW_TAP: f32 = 1.0;
/// The taps are `FLOW_TAP` of the dot's own cells apart (radii) whatever the shape's grid is.
const CELL_REF: f32 = 0.13;
const FLOW_TAPS: i32 = 6;
const FLOW_CLEAR_MIN: f32 = 0.04;
const FLOW_CLEAR_FULL: f32 = 0.8;

/// One of the engine's maps as the card reads it: argb texels, `w` by `h`.
struct Map<'a> {
    data: &'a [u32],
    w: usize,
    h: usize,
    none: u32,
}

impl Map<'_> {
    fn texel(&self, x: i64, y: i64) -> V4 {
        let (x, y) = (x.clamp(0, self.w as i64 - 1) as usize, y.clamp(0, self.h as i64 - 1) as usize);
        let c = if self.data.len() >= self.w * self.h { self.data[y * self.w + x] } else { self.none };
        let ch = |s: u32| ((c >> s) & 0xFF) as f32 / 255.0;
        V4(ch(16), ch(8), ch(0), ch(24))
    }

    /// Read between texels (linear, clamped), at `g` in its own pixels (texel centres at .5).
    fn eval(&self, g: V2) -> V4 {
        let (x, y) = (g.0 - 0.5, g.1 - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (tx, ty) = (x - x0, y - y0);
        let (i, j) = (x0 as i64, y0 as i64);
        let a = self.texel(i, j).lerp(self.texel(i + 1, j), tx);
        let b = self.texel(i, j + 1).lerp(self.texel(i + 1, j + 1), tx);
        a.lerp(b, ty)
    }

    fn load(&self, x: i64, y: i64) -> V4 {
        self.texel(x, y)
    }
}

/// The shader's inputs: its constants, the frame's distance field and the maps.
struct Shader<'a> {
    fx_a: V2,
    fx_b: f32,
    dot_soft: f32,
    fx_f: V2,
    k: f32,
    fullness: f32,
    light_col: V4,
    lamp: V4,
    emit_col: V3,
    cloud: f32,
    clr: f32,
    thk: V2,
    glow_over: f32,
    lq_g: V4,
    edge_n: V2,
    gel_m: V2,
    skin_k: V2,
    surf_f: V2,
    surf: V4,
    surf_m: V3,
    flow_age: f32,
    surf_k: V2,
    liq_k: V2,
    surf_d: V4,
    surf_w: V4,
    flow_k: V4,
    flow_s: V4,
    reach_cells: V4,
    glint: V4,
    flake: V3,
    hgt_k: V2,
    size: V2,
    accent: V4,
    skin_a: V4,
    glow_col: V4,
    spine: V4,
    field: &'a [f32],
    glint_map: Map<'a>,
    liq_map: Map<'a>,
    ink_map: Map<'a>,
    hgt_map: Map<'a>,
}

/// The goo on the processor: as `win/goo.hlsl` draws it on the card. `field` is the frame's distance
/// inside its edge (pixels, a pixel each).
pub fn draw(field: &[f32], width: u32, height: u32, maps: &Maps, place: Place) -> Picture {
    let (w, h) = (width as usize, height as usize);
    let mut picture = Picture { width, height, bgra: vec![0; w * h * 4] };
    if w * h == 0 || field.len() < w * h || maps.cols * maps.rows == 0 {
        return picture;
    }
    let u = uniforms(maps, &maps.gel, place, (width, height));
    let (cols, rows) = (maps.cols as usize, maps.rows as usize);
    let sh = Shader {
        fx_a: V2(u[0][0], u[0][1]),
        fx_b: u[0][2],
        dot_soft: u[0][3],
        fx_f: V2(u[1][0], u[1][1]),
        k: u[1][2],
        fullness: u[1][3],
        light_col: v4(u[2]),
        lamp: v4(u[3]),
        emit_col: V3(u[4][0], u[4][1], u[4][2]),
        cloud: u[4][3],
        clr: u[5][0],
        thk: V2(u[5][1], u[5][2]),
        glow_over: u[5][3],
        lq_g: v4(u[6]),
        edge_n: V2(u[7][0], u[7][1]),
        gel_m: V2(u[7][2], u[7][3]),
        skin_k: V2(u[8][0], u[8][1]),
        surf_f: V2(u[8][2], u[8][3]),
        surf: v4(u[9]),
        surf_m: V3(u[10][0], u[10][1], u[10][2]),
        flow_age: u[10][3],
        surf_k: V2(u[11][0], u[11][1]),
        liq_k: V2(u[11][2], u[11][3]),
        surf_d: v4(u[12]),
        surf_w: v4(u[13]),
        flow_k: v4(u[14]),
        flow_s: v4(u[15]),
        reach_cells: v4(u[16]),
        glint: v4(u[17]),
        flake: V3(u[18][0], u[18][1], u[18][2]),
        hgt_k: V2(u[19][0], u[19][1]),
        size: V2(u[19][2], u[19][3]),
        accent: v4(u[20]),
        skin_a: v4(u[21]),
        glow_col: v4(u[22]),
        spine: v4(u[23]),
        field,
        glint_map: map(&maps.glints, maps.glint_cols as usize, maps.glint_rows as usize, 0),
        liq_map: map(&maps.liquid, cols, rows, STILL),
        ink_map: map(&maps.ink, cols, rows, 0),
        hgt_map: map(&maps.height, cols, rows, STILL),
    };
    use rayon::prelude::*;
    picture.bgra.par_chunks_mut(w * 4).enumerate().with_min_len(4).for_each(|(y, row)| {
        for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let o = sh.shade(V2(x as f32 + 0.5, y as f32 + 0.5));
            if o.3 <= 0.0 {
                continue;
            }
            let c = (o.rgb() / o.3).clamp(0.0, 1.0);
            let a = o.3.clamp(0.0, 1.0);
            let byte = |v: f32| (v * 255.0 + 0.5) as u8;
            *px = [byte(c.2), byte(c.1), byte(c.0), byte(a)];
        }
    });
    picture
}

impl Shader<'_> {
    fn flow_n2(&self) -> V2 {
        V2(self.reach_cells.2, self.reach_cells.3)
    }
    fn reach2(&self) -> V2 {
        V2(self.reach_cells.0, self.reach_cells.1)
    }

    fn grid_at(&self, q: V2) -> V2 {
        let n = self.flow_n2();
        let g = (q + self.reach2()) * (n * 0.5 / self.reach2()) + 1.0;
        V2(g.0.clamp(0.5, n.0 + 1.5), g.1.clamp(0.5, n.1 + 1.5))
    }

    fn clamp_grid(&self, g: V2) -> V2 {
        let n = self.flow_n2();
        V2(g.0.clamp(0.5, n.0 + 1.5), g.1.clamp(0.5, n.1 + 1.5))
    }

    fn cell_r(&self) -> f32 {
        2.0 * self.reach2().0 / self.flow_n2().0.max(1.0)
    }

    fn field_at(&self, p: V2) -> f32 {
        let (sw, shh) = (self.size.0, self.size.1);
        let c = V2((p.0 - 0.5).clamp(0.0, sw - 1.0), (p.1 - 0.5).clamp(0.0, shh - 1.0));
        let f = V2(c.0.floor(), c.1.floor());
        let t = c - f;
        let w = sw as usize;
        let (x0, y0) = (f.0 as usize, f.1 as usize);
        let x1 = (x0 + 1).min(w - 1);
        let y1 = (y0 + 1).min(shh as usize - 1);
        let fd = |x: usize, y: usize| self.field[y * w + x];
        let a = mix(fd(x0, y0), fd(x1, y0), t.0);
        let b = mix(fd(x0, y1), fd(x1, y1), t.0);
        -mix(a, b, t.1)
    }

    fn accent_taps(&self, p: V2, e: f32) -> V4 {
        V4(
            self.field_at(p + V2(e, 0.0)),
            self.field_at(p - V2(e, 0.0)),
            self.field_at(p + V2(0.0, e)),
            self.field_at(p - V2(0.0, e)),
        )
    }

    fn surface_at(&self, kind: f32, u: V2, tm: f32, fv: V2) -> V3 {
        let mut g = V2::default();
        let mut shine = 0.0;
        if kind < 1.5 {
            let d1 = V2(0.8, 0.6);
            let d2 = V2(-0.5, 0.87);
            let d3 = V2(0.28, -0.96);
            g = g + d1 * (0.05 * 6.0) * (u.dot(d1) * 6.0 + tm * 1.7).cos();
            g = g + d2 * (0.04 * 8.0) * (u.dot(d2) * 8.0 - tm * 2.1).cos();
            g = g + d3 * (0.03 * 11.0) * (u.dot(d3) * 11.0 + tm * 2.6).cos();
        } else if kind < 2.5 {
            let q = u * 16.0;
            let m1 = V2(tm * 0.9, tm * 0.4);
            let m2 = V2(-tm * 0.5, tm * 0.8);
            let h = vnoise(q + m1) * 0.6 + vnoise(q * 1.6 + m2) * 0.4;
            let hx = vnoise(q + m1 + V2(0.35, 0.0)) * 0.6 + vnoise((q + V2(0.35, 0.0)) * 1.6 + m2) * 0.4;
            let hy = vnoise(q + m1 + V2(0.0, 0.35)) * 0.6 + vnoise((q + V2(0.0, 0.35)) * 1.6 + m2) * 0.4;
            g = V2(hx - h, hy - h) * 1.6;
        } else if kind < 4.5 {
            let q = u * if kind < 3.5 { 3.2 } else { 2.6 };
            let c = V2(q.0.floor(), q.1.floor());
            let (mut b1, mut b2) = (1e5f32, 1e5f32);
            let (mut v1, mut v2) = (V2::default(), V2::default());
            for j in -1..=1 {
                for i in -1..=1 {
                    let v = q - cell_point(c + V2(i as f32, j as f32), tm);
                    let dd = v.dot(v);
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
            if kind < 3.5 {
                g = v1 * 0.9;
            } else {
                let (l1, l2) = (b1.sqrt(), b2.sqrt());
                let wall = (-(l2 - l1) * 7.0).exp();
                g = (v2 / l2.max(0.001) - v1 / l1.max(0.001)) * (-7.0 * wall * 0.06);
            }
        } else if kind < 5.5 {
            let q = u * 3.0 + 20.0;
            let t = tm * 0.5 + 23.0;
            let c = caustic_at(q, t);
            let e = 0.04;
            g = V2(caustic_at(q + V2(e, 0.0), t) - c, caustic_at(q + V2(0.0, e), t) - c) / e * 0.012;
            shine = (c - 0.12) * 0.9;
        } else if kind < 6.5 {
            let q = u * 2.5;
            let e = 0.05;
            let h = flow_at(q, tm);
            g = V2(flow_at(q + V2(e, 0.0), tm) - h, flow_at(q + V2(0.0, e), tm) - h) / e * 0.1;
        } else {
            let q = u * 4.0 + V2(0.0, tm * 0.7);
            let c = V2(q.0.floor(), q.1.floor());
            let mut best = 0.0;
            for j in -1..=1 {
                for i in -1..=1 {
                    let cell = c + V2(i as f32, j as f32);
                    let a = hash21(cell);
                    let b = hash21(cell + 31.7);
                    if b < 0.35 {
                        continue;
                    }
                    let rad = 0.16 + 0.22 * a;
                    let pt = cell + 0.5 + V2(0.25 * (a - 0.5) + 0.08 * (tm * 2.3 + 6.283 * b).sin(), 0.2 * (b - 0.5));
                    let v = q - pt;
                    let h2 = rad * rad - v.dot(v);
                    if h2 > best {
                        best = h2;
                        g = -v / (h2 + rad * rad * 0.08).sqrt() * 0.35;
                    }
                }
            }
        }
        let l = fv.length();
        if l > 0.001 && l < 50.0 {
            let ph = l * 10.0 - self.surf_k.1 * 7.0;
            let env = (-l * 0.9).exp();
            g = g + fv / l * ((10.0 * ph.cos() - 0.9 * ph.sin()) * env * 0.05);
        }
        V3(g.0, g.1, shine)
    }

    fn particle_glints(&self, q: V2, size: f32, a2: f32) -> V2 {
        let cs = self.glint.2;
        let c0 = (q + self.reach2()) / cs;
        let c0 = V2(c0.0.floor(), c0.1.floor());
        let r0 = 0.035 * size;
        let r = r0.max(1.5 / self.flow_k.2.max(1.0));
        let dim = (r0 * r0) / (r * r);
        let n = (1.7 * r / cs + 0.5).ceil().clamp(1.0, 3.0);
        let rho = (1.7 * r).min((n - 0.5) * cs);
        let mut best = V2::default();
        for j in -3i32..=3 {
            if (j as f32).abs() > n {
                continue;
            }
            for i in -3i32..=3 {
                if (i as f32).abs() > n {
                    continue;
                }
                let c = c0 + V2(i as f32, j as f32);
                if c.0 < 0.0 || c.1 < 0.0 || c.0 > self.glint.0 - 1.0 || c.1 > self.glint.1 - 1.0 {
                    continue;
                }
                let t = self.glint_map.load(c.0 as i64, c.1 as i64);
                if t.2 <= 0.0 {
                    continue;
                }
                let dv = q - ((c + V2(t.0, t.1) * 2.0 - 0.5) * cs - self.reach2());
                let d2 = dv.dot(dv);
                let w = (1.0 - d2 / (rho * rho)).max(0.0);
                let spot = (-2.0 * d2 / (r * r)).exp() * w * w;
                if spot <= best.0 {
                    continue;
                }
                let nh = ((1.0 - (t.2 * 255.0 - 1.0) / 254.0) * std::f32::consts::PI).cos();
                let qq = nh * nh * (a2 - 1.0) + 1.0;
                let lobe = if nh > 0.0 { a2 / qq.max(0.0001) } else { 0.0 };
                best = V2(spot, lobe * lobe + SKY_FLAT);
            }
        }
        V2(dim * best.0, best.1)
    }

    fn dye_tap(&self, c: V2) -> V4 {
        let dm = self.ink_map.eval(self.clamp_grid(c));
        let a = dm.3.clamp(0.0, 1.0);
        if a < 0.003 {
            return V4::default();
        }
        let q = -(1.0 - a * DYE_SHARE).ln();
        let l = (dm.rgb() / a).map(|v| -v.clamp(0.004, 1.0).ln()) * q;
        V4(l.0, l.1, l.2, q)
    }

    fn dye_at(&self, g: V2, none: V3) -> V4 {
        let b = V2((g.0 - 0.5).floor() + 0.5, (g.1 - 0.5).floor() + 0.5);
        let f = g - b;
        let d = self
            .dye_tap(b)
            .lerp(self.dye_tap(b + V2(1.0, 0.0)), f.0)
            .lerp(self.dye_tap(b + V2(0.0, 1.0)).lerp(self.dye_tap(b + V2(1.0, 1.0)), f.0), f.1);
        if d.3 < 0.0005 {
            return V4(none.0, none.1, none.2, 0.0);
        }
        let c = (d.rgb() / -d.3).map(f32::exp);
        V4(c.0, c.1, c.2, ((1.0 - (-d.3).exp()) / DYE_SHARE).clamp(0.0, 1.0))
    }

    fn lamp3(&self) -> V3 {
        self.lamp.rgb()
    }

    fn half_v(&self) -> V3 {
        (self.lamp3() + V3(0.0, 0.0, 1.0)).normalize()
    }

    fn lamp_flat(&self, wr: f32) -> f32 {
        (self.lamp.2.max(LAMP_Z0) + wr) / (1.0 + wr)
    }

    fn lamp_share(&self, wr: f32) -> f32 {
        let lt = self.light_col.3.clamp(0.0, 1.0);
        let lf = self.lamp_flat(wr);
        lt * (0.08 + lf) / (0.08 + lt * lf)
    }

    fn surface_light(&self, sf: V3, s: f32, l: V3) -> f32 {
        let nd3 = V3(-sf.0 * s * 1.4, -sf.1 * s * 1.4, 1.0).normalize();
        s * ((nd3.dot(l) - l.2) * 1.6 + sf.2)
    }

    fn lamp_light(&self, n: V3, wr: f32) -> f32 {
        self.light_col.3.clamp(0.0, 1.0) * ((n.dot(self.lamp3()) + wr) / (1.0 + wr)).max(0.0)
    }

    fn room_light(&self, n: V3) -> f32 {
        0.08 * self.lamp.3 - 0.05 * n.1 * self.light_col.3.clamp(0.0, 1.0)
    }

    fn skin_light(&self, n: V3, wr: f32) -> f32 {
        let level = 0.08 + self.light_col.3.clamp(0.0, 1.0) * self.lamp_flat(wr);
        (self.room_light(n) + self.lamp_light(n, wr)).max(0.0) / level
    }

    fn skin_spec(&self, n: V3, a2: f32) -> f32 {
        let nh = n.dot(self.half_v()).max(0.0);
        let q = nh * nh * (a2 - 1.0) + 1.0;
        let s = a2 / q.max(0.0001);
        s * s
    }

    fn thick_at(&self, hgt: f32, dep: V2) -> f32 {
        let up = (1.0 - EDGE) * self.fullness;
        let mut dd = if self.thk.0 > 0.5 { (2.0 - dep.0).max(0.04) } else { dep.0 };
        if dep.1 != 1.0 {
            dd = (dd * dep.1).clamp(0.04, 2.0);
        }
        (EDGE + up * hgt) / (EDGE + up) * dd
    }

    fn water_pass(&self, mut a: f32, th: f32, hgt: f32, fc: f32) -> f32 {
        if fc < 1.0 {
            a = a.min(0.9 + 0.1 * fc);
        }
        if self.clr <= 0.0 {
            return pass_at(a, th);
        }
        let g = smoothstep(HGT_CLEAR, 1.0, hgt);
        let w = self.clr.min(1.0) * g;
        let s = (0.5 * th).min(1.0);
        let mut tc = th * mix(1.0, s * s / hgt.max(HGT_CLEAR), w);
        if self.clr > 1.0 {
            tc *= 0.03f32.powf(0.5 * (self.clr - 1.0).min(2.0) * g);
        }
        pass_at(a.min(1.0 - 0.1 * w), tc)
    }

    fn water_filter(&self, c: V4, pa: f32, s: f32, hgt: f32, dep: V2) -> V3 {
        let top = pa.max(c.3);
        let ab = (c.3 / top.max(0.0001)).clamp(0.0, 1.0);
        let th = self.thick_at(hgt, dep) * s;
        let b = to_lin(c.rgb()).clamp(0.0, 1.0);
        b.map(|v| self.water_pass(ab * (1.0 - v), th, hgt, dep.1))
    }

    fn dye_filter(&self, c: V4, b: V4, pa: f32, s: f32, hgt: f32, dep: V2) -> V3 {
        let top = pa.max(c.3.max(b.3));
        let ac = (c.3 / top.max(0.0001)).clamp(0.0, 1.0);
        let ab = (b.3 / top.max(0.0001)).clamp(0.0, 1.0);
        let th = self.thick_at(hgt, dep) * s;
        let fc = V3::splat(1.0).lerp(to_lin(c.rgb()), 1.0 - self.water_pass(ac, th, hgt, dep.1)).map(|v| v.max(0.0001));
        let fb = V3::splat(1.0).lerp(to_lin(b.rgb()), 1.0 - self.water_pass(ab, th, hgt, dep.1)).map(|v| v.max(0.0001));
        V3::splat(1.0).lerp((fc / fb).clamp(0.0, 1.0), GLOW_DYE)
    }

    #[allow(clippy::too_many_arguments)]
    fn gel_lit(
        &self,
        c: V4,
        p: V2,
        d: f32,
        rr: f32,
        wl: f32,
        ce: V2,
        sf: V3,
        ss: f32,
        kr: V2,
        sp: f32,
        lq: V4,
        pa: f32,
        fk: V3,
        dep: V2,
    ) -> V4 {
        let fullness = self.fullness;
        let e = (rr * 0.2).clamp(1.5, 14.0);
        let mut g = V2::default();
        if fullness > 0.0 || ss > 0.0 {
            let tp = self.accent_taps(p, e);
            g = V2(tp.0 - tp.1, tp.2 - tp.3);
        }
        let gl = g.length();
        let mut nd = if gl > 0.0001 { g / gl } else { V2::default() };
        let at = p - ce;
        let la = at.length();
        if la > 0.5 {
            let m = nd + at / la * 0.5;
            let lm = m.length();
            nd = if lm > 0.0001 { m / lm } else { nd };
        }
        nd = nd * (gl / (2.0 * e) * 1.5).min(1.0);
        let t = (1.0 + d / wl.max(1.0)).clamp(0.0, 1.0);
        let hgt = (1.0 - t * t).max(0.0).sqrt();
        let n0 = V3(nd.0 * (t * fullness), nd.1 * (t * fullness), hgt.max(0.001)).normalize();
        let mut n = n0;
        if ss > 0.0 {
            n = V3(n0.0 - sf.0 * ss * 1.4, n0.1 - sf.1 * ss * 1.4, n0.2).normalize();
        }
        let tight = self.skin_k.0.clamp(0.0, 1.0);
        let mut nk = n;
        if tight > 0.0 && ss > 0.0 {
            nk = V3(n0.0 - kr.0 * ss * 1.4, n0.1 - kr.1 * ss * 1.4, n0.2).normalize();
        }
        let gloss = self.gel_m.0.clamp(0.0, 1.0);
        let mut mt = self.gel_m.1.clamp(0.0, 1.0);
        mt *= mt;
        let mut wr = mix(0.45, 0.25, gloss);
        let cl = self.cloud * fullness;
        if cl > 0.0 {
            wr += cl * (1.6 - wr);
        }
        let ro = 1.0 - gloss;
        let al = mix(0.08, 0.7, ro * ro);
        let a2 = al * al;
        let lt = self.light_col.3.clamp(0.0, 1.0);
        let lcol = to_lin(self.light_col.rgb());

        let e0 = self.skin_light(n0, wr);
        let f2 = fullness * fullness;
        let lw = self.lamp_share(wr);
        let mut shade = e0 / (1.0 - lw * f2 / (3.0 * (1.0 + f2)));
        let ll = self.lamp_light(n0, wr);
        let tint_l = V3::splat(1.0).lerp(lcol, ll / (ll + self.room_light(n0).max(0.0)).max(0.0001));
        let s0 = self.skin_spec(n0, a2);
        let s_f = self.skin_spec(V3(0.0, 0.0, 1.0), a2);
        let mut s1 = s0;
        let f0 = 0.02 + 0.9 * mt;
        let om = 1.0 - nk.2.clamp(0.0, 1.0);
        let om2 = om * om;
        let fr = f0 + (1.0 - f0) * om2 * om2 * om;
        let mut tr = 1.0;
        if tight > 0.0 {
            tr = 1.0 - tight * fr;
        }
        if ss > 0.0 {
            if tight > 0.0 {
                let dk = (self.skin_light(nk, wr) - e0) * 3.5;
                let dg = (self.skin_light(n, wr) - e0) * 3.5 + sf.2 * 2.0 * lt;
                shade += ss * (dk + (dg - dk) * (1.0 - 0.7 * tight));
                let ai = mix(al, 0.7, 0.3 * tight);
                let a2i = ai * ai;
                s1 = self.skin_spec(nk, a2) * (1.0 + 0.5 * tight)
                    + (self.skin_spec(n, a2i) - self.skin_spec(nk, a2i)).max(0.0) * (1.0 - 0.4 * tight) * tr;
            } else {
                shade += ss * ((self.skin_light(n, wr) - e0) * 3.5 + sf.2 * 2.0 * lt);
                s1 = self.skin_spec(n, a2);
            }
        }
        shade = shade.max(0.0);
        let hl = lt * ((gloss * gloss * 0.9 + 0.05) * (s1 - s_f)).clamp(0.0, 1.0);
        let up = (0.5 - 0.5 * nk.1).clamp(0.0, 1.0);
        let rf = lt * (fr * (0.08 + 0.85 * up * up) - f0 * SKY_FLAT).clamp(0.0, 1.0);

        let top = pa.max(c.3);
        let ab = (c.3 / top.max(0.0001)).clamp(0.0, 1.0);
        let mut cv = 1.0 - self.water_pass(ab, self.thick_at(hgt, dep), hgt, dep.1);
        let sc = if cl > 0.0 { cl * (1.0 - (-2.0 * hgt * dep.0).exp()) } else { 0.0 };
        if sc > 0.0 {
            cv = 1.0 - (1.0 - cv) * (1.0 - 0.8 * sc);
        }
        let base = to_lin(c.rgb());
        let hue = base / base.0.max(base.1.max(base.2)).max(0.05);
        let mc = lcol * V3::splat(1.0).lerp(hue, mt);
        let dc = lcol * V3::splat(1.0).lerp(hue, 0.3 * ab * hgt * fullness);
        let fm = self.flake.1.clamp(0.0, 1.0);
        let fkm = fk.0.max(fk.1.max(fk.2)).max(0.0001);
        let fc = dc * V3::splat(1.0).lerp(hue, fm * fm) * (fk / fkm);

        let mut rgb = (base * tint_l * shade + mc * (hl + rf)).map(|v| v.min(1.0));
        if sc > 0.0 {
            let ex = 0.5 + 1.5 * hgt * ab.max(0.3);
            let scol = V3::splat(1.0).lerp(lcol, lw)
                * hue.map(|v| v.powf(ex))
                * (0.3 * (lt + self.lamp.3).min(1.0) + 0.7 * e0).clamp(0.0, 1.0);
            rgb = rgb.lerp(scol.map(|v| v.min(1.0)), 0.6 * sc);
        }
        let pm = 1.0 + 0.45 * lq.2;
        rgb = (rgb * (pm * pm) + dc * (lq.2.max(0.0) * 0.12)).clamp(0.0, 1.0);
        let ps = (lq.2.max(0.0) * 1.5).clamp(0.0, 1.0);
        let thin = fullness * (1.0 - hgt);
        let far = smoothstep(-0.2, 0.6, nd.dot(V2(-self.lamp.0, -self.lamp.1)));
        let mut thru = 0.4 * thin * thin.sqrt() * far;
        let mut kc = lcol * V3::splat(1.0).lerp(hue, 0.35 * ab);
        if cl > 0.0 {
            thru = mix(thru, 0.5 * (-(1.5 + 3.0 * ab) * hgt).exp() * mix(far, 1.0, 0.5), cl);
            kc = lcol * V3::splat(1.0).lerp(hue.map(|v| v.powf(1.0 + hgt)), ((0.35 + 0.5 * self.cloud) * ab).min(1.0));
        }
        let rk = lt * (thru * (1.0 - mt)).clamp(0.0, 1.0);
        rgb = rgb.lerp(kc, rk);
        let mut sk = sp.clamp(0.0, 1.0) * fkm * lt;
        if tight > 0.0 {
            sk *= tr;
        }
        rgb = (rgb + fc * sk).map(|v| v.min(1.0));
        let tk = ps + hl + rf + rk + sk;
        let mut lc = V3::splat(1.0);
        if tk > 0.0001 {
            lc = (dc * ps + fc * sk + mc * (hl + rf) + kc * rk) / tk;
        }
        let ls = 1.0 - (1.0 - ps) * (1.0 - hl) * (1.0 - rf) * (1.0 - rk) * (1.0 - sk);
        let ba = top * cv;
        let lo = (top - ba) * ls;
        let oa = ba + lo;
        if oa <= 0.0001 {
            let s = to_srgb(rgb);
            return V4(s.0, s.1, s.2, 0.0);
        }
        let s = to_srgb((rgb * ba + lc * lo) / oa);
        V4(s.0, s.1, s.2, oa)
    }

    fn liquid_light(&self, c: V4, pa: f32, hgt: f32, dep: V2, cl: f32) -> V3 {
        let top = pa.max(c.3);
        let ab = (c.3 / top.max(0.0001)).clamp(0.0, 1.0);
        let b = to_lin(c.rgb()).clamp(0.0, 1.0);
        let th = self.thick_at(hgt, dep);
        let tm = self.thick_at(1.0, dep);
        let mut v = [0.0f32; 3];
        let mut vm = [0.0f32; 3];
        for i in 0..3 {
            let ai = ab * (1.0 - b.at(i));
            let t = self.water_pass(ai, th, hgt, dep.1);
            let tt = self.water_pass(ai, tm, 1.0, dep.1);
            let q = -t.max(1e-6).ln();
            let qm = -tt.max(1e-6).ln();
            let e = ab * b.at(i);
            v[i] = e * if q < 1e-4 { th } else { th * (1.0 - t) / q };
            vm[i] = e * if qm < 1e-4 { tm } else { tm * (1.0 - tt) / qm };
        }
        let (v, vm) = (V3(v[0], v[1], v[2]), V3(vm[0], vm[1], vm[2]));
        let v = v.lerp(vm, 0.6 * cl);
        let sc = shell_glow(hgt, self.lq_g.1, self.lq_g.2, self.edge_n.1).1;
        v * (1.0 - sc) + vm * (LIQ_CATCH * sc)
    }

    fn flow_stir_at(&self, g: V2) -> f32 {
        let mut spd = 0.0;
        let mut dx = V2::default();
        let mut dy = V2::default();
        for i in 0..FLOW_TAPS {
            let an = 0.2618 + 6.2832 * i as f32 / FLOW_TAPS as f32;
            let d = V2(an.cos(), an.sin());
            let m = self.liq_map.eval(self.clamp_grid(g + d * (FLOW_TAP * CELL_REF / self.cell_r())));
            let v = (V2(m.0, m.1) * 255.0 - 128.0) / 127.0 * 6.0;
            spd += v.length();
            dx = dx + v * d.0;
            dy = dy + v * d.1;
        }
        let r = FLOW_TAP * CELL_REF;
        let sc = 2.0 / (FLOW_TAPS as f32 * r);
        dx = dx * sc;
        dy = dy * sc;
        0.75 * (dx.dot(dx) + dy.dot(dy)).sqrt() / FLOW_SHEAR + 0.25 * spd / (FLOW_TAPS as f32 * FLOW_FAST)
    }

    fn flow_clear_at(&self, s: f32) -> f32 {
        let u = smoothstep(0.0, FLOW_CLEAR_FULL, s / (1.0 + s * s).sqrt());
        let t = self.thk.1;
        FLOW_CLEAR_MIN.powf(t.abs() * if t > 0.0 { u } else { 1.0 - u })
    }

    /// swipely's main, for the frame alone: one accent, the liquid's own, drawn whole.
    fn shade(&self, p: V2) -> V4 {
        let da = self.field_at(p);
        let mut ca = self.accent;
        let pa = self.skin_a.3;
        let ow = 1.0;
        let ia = self.skin_a.1;
        let sa = self.skin_a.0;
        let ga = self.glow_col;
        let ce = V2(p.0.clamp(self.spine.0, self.spine.2), p.1.clamp(self.spine.1, self.spine.3));
        let rr = self.skin_a.2;
        let wl = self.skin_a.2;
        let _ = self.k;
        let mut o = V4::default();
        let hk = 1.0;
        let ac = cover(da, self.dot_soft) * hk;
        let mut sf = V3::default();
        let mut kr = V2::default();
        let mut ss = if self.surf.0 > 0.5 { self.surf.1 } else { 0.0 };
        let mut sp = 0.0;
        let mut sp0 = 0.0;
        let mut lq = V4::default();
        let mut cf = ca;
        let mut shed = 0.0;
        let mut dep = 1.0;
        let mut gdep = 1.0;
        let mut fgl = 1.0;
        let mut fcl = 1.0;
        let maps = self.flow_k.3 > 0.5;
        let (liq_k, hgt_k, lq_g, thk) = (self.liq_k, self.hgt_k, self.lq_g, self.thk);
        let liq = maps && liq_k.0 + liq_k.1 > 0.0;
        let fls = maps && self.flow_s.0 > 0.0;
        let hgts = maps && (hgt_k.0 > 0.0 || hgt_k.1 > 0.0 || lq_g.0 > 0.0 || thk.1 != 0.0);
        if (self.surf.0 > 0.5 || fls || liq || hgts) && ac > AC_MIN {
            let sz = (rr * self.surf.2).max(1.0);
            let x0 = (p - V2(self.flow_k.0, self.flow_k.1)) / sz;
            let sd = self.surf_d;
            let mut u = V2(sd.0 * x0.0 + sd.1 * x0.1, sd.2 * x0.0 + sd.3 * x0.1) * self.surf_k.0
                - V2(self.surf_m.0, self.surf_m.1);
            if self.surf_m.2 > 0.0 {
                let w = self.surf_w;
                let wa = u * 1.7 + V2(w.0, w.1);
                let wb = u * 3.9 + V2(w.2, w.3);
                let wv = V2(vnoise(wa), vnoise(wa + V2(7.3, 3.1))) - 0.5;
                let wv2 = V2(vnoise(wb), vnoise(wb + V2(3.1, 1.7))) - 0.5;
                u = u + (wv * 1.2 + wv2 * 0.5) * self.surf_m.2;
            }
            if self.surf.0 > 0.5 {
                sf = self.surface_at(self.surf.0, u, self.surf.3, (p - self.surf_f) / sz);
                if self.skin_k.0 > 0.0 {
                    let kq = self.skin_k.1 * 6.2832 * self.surf_k.0 / self.surf.2.max(0.05);
                    kr = V2(sf.0, sf.1) / (1.0 + kq * kq);
                }
            }
            let q = (p - V2(self.flow_k.0, self.flow_k.1)) / self.flow_k.2.max(1.0);
            let g = self.grid_at(q);
            if fls {
                let lm = self.liq_map.eval(g);
                shed = lm.2;
                let mut qp = q;
                if self.flow_age > 0.0 {
                    qp = qp - (V2(lm.0, lm.1) * 255.0 - 128.0) / 127.0 * (6.0 * self.flow_age);
                }
                let fg = self.flake.0.clamp(0.0, 1.0);
                let fmt = self.flake.1.clamp(0.0, 1.0);
                let fal = mix(0.08, 0.7, (1.0 - fg) * (1.0 - fg));
                let pg = self.particle_glints(qp, self.flow_s.1, fal * fal);
                sp0 = self.flow_s.0 * pg.0;
                sp += sp0 * pg.1 * (0.55 + 1.3 * fg) / 1.005 * (1.0 + 0.8 * fmt * fmt) / 1.008;
            }
            if liq {
                let inside = ow;
                let lm = self.liq_map.eval(g);
                let vel = (V2(lm.0, lm.1) * 255.0 - 128.0) / 127.0 * 6.0;
                let spd = vel.length();
                if liq_k.0 > 0.0 && ow > 0.0 {
                    let dy = self.dye_at(g, ca.rgb());
                    ca = ca.lerp(V4(dy.0, dy.1, dy.2, dy.3 * pa), ow);
                }
                if liq_k.1 > 0.0 {
                    let align = smoothstep(0.03, 0.9, spd);
                    let dir = if spd > 0.0001 { vel / spd } else { V2(1.0, 0.0) };
                    let face = (2.0 * dir.1.atan2(dir.0) - 1.8).cos();
                    let silk = vnoise(V2(q.dot(dir) * 2.5, q.dot(V2(-dir.1, dir.0)) * 16.0));
                    lq.2 = liq_k.1 * align * face * (0.45 + 0.9 * silk) * inside;
                }
            }
            if hgts {
                let hm = self.hgt_map.eval(g);
                let b = hm.2;
                let inside = ow * step(0.1, b);
                if hgt_k.0 > 0.0 {
                    let hs = (V2(hm.0, hm.1) * 255.0 - 128.0) / 127.0 * (2.0 * inside);
                    let s0 = ss;
                    ss = s0.max(hgt_k.0);
                    let sxy = (V2(sf.0, sf.1) * s0 + hs * hgt_k.0) / ss;
                    sf = V3(sxy.0, sxy.1, sf.2 * s0 / ss);
                    if self.skin_k.0 > 0.0 {
                        let oc = self.skin_k.1.min(0.3) / self.cell_r();
                        let h1 = self.hgt_map.eval(self.clamp_grid(g + V2(oc, 0.0)));
                        let h2 = self.hgt_map.eval(self.clamp_grid(g - V2(oc, 0.0)));
                        let h3 = self.hgt_map.eval(self.clamp_grid(g + V2(0.0, oc)));
                        let h4 = self.hgt_map.eval(self.clamp_grid(g - V2(0.0, oc)));
                        let i = inside;
                        let ha = (V2(h1.0, h1.1) + V2(h2.0, h2.1) + V2(h3.0, h3.1) + V2(h4.0, h4.1)) * i;
                        let hq = (hs + (ha * 255.0 - 128.0 * (4.0 * i)) / 127.0 * 2.0) * 0.2;
                        let kh = self.skin_k.1 * 3.1416;
                        kr = (kr * s0 + hq * (hgt_k.0 / (1.0 + kh * kh))) / ss;
                    }
                }
                if hgt_k.1 > 0.0 && inside > 0.0 {
                    let w = hgt_k.1 * inside;
                    dep = mix(1.0, (2.0 * ((b * 255.0 - 64.0) / 191.0).clamp(0.0, 1.0)).max(0.04), w);
                    ca.3 *= 1.0 - 0.2 * w;
                    cf.3 *= 1.0 - 0.2 * w;
                }
                if lq_g.0 > 0.0 {
                    gdep = mix(1.0, (2.0 * ((b * 255.0 - 64.0) / 191.0).clamp(0.0, 1.0)).max(0.04), inside);
                }
                let f_glow = lq_g.0 > 0.0 && lq_g.3 > 0.0;
                if (f_glow || thk.1 != 0.0) && ow > 0.0 {
                    let stir = self.flow_stir_at(g);
                    if f_glow {
                        fgl = mix(1.0, 1.0 + lq_g.3 * stir / (1.0 + stir * stir).sqrt(), ow);
                    }
                    if thk.1 != 0.0 {
                        fcl = mix(1.0, self.flow_clear_at(stir), ow);
                    }
                }
            }
        }
        let mut tdp = V2(dep, 1.0);
        let mut tgd = V2(gdep, 1.0);
        if fcl != 1.0 {
            let fw = mix(1.0, fcl, smoothstep(HGT_CLEAR, 1.0, dome_at(da, wl)));
            tdp.1 = fw;
            tgd.1 = fw;
        }
        let fullness = self.fullness;
        let cloud = self.cloud;
        let fe = if self.flake.2 > 0.0 {
            self.flake.2.min(1.0)
                * (0.6 * (sp0 * sp0).min(1.0) + 0.5 * self.flow_s.0 * shed * (1.0 - (-2.0 * cloud * fullness).exp()))
        } else {
            0.0
        };
        let mut g_s = V3::default();
        let mut g_t = 0.0;
        let mut g_f = V3::default();
        if ia > 0.0 && (ac > 0.0 || self.fx_a.1 > 0.0) {
            let cz = dome_at(da, wl);
            let sh = (ia / wl.max(1.0)).clamp(0.001, 1.0);
            let sg = shell_glow(cz, sh, self.fx_a.0, self.edge_n.0);
            let mut kk = sa;
            if self.fx_b > 0.0 {
                let at = p - ce;
                let la = at.length();
                let to = self.fx_f - ce;
                let lt = to.length();
                let facing = if lt > 0.5 && la > 0.5 { 0.5 + 0.5 * (to / lt).dot(at / la) } else { 0.5 };
                kk *= mix(1.0, 0.15 + 1.7 * (1.0 - facing) * (1.0 - facing), self.fx_b);
            }
            if ss > 0.0 {
                let gd = V3(0.0, 0.0, 1.0).lerp(self.lamp3(), self.light_col.3.clamp(0.0, 1.0)).normalize();
                if self.skin_k.0 > 0.0 {
                    kk *= (1.0 + self.surface_light(V3(kr.0, kr.1, sf.2), ss, gd)).max(0.0);
                } else {
                    kk *= (1.0 + self.surface_light(sf, ss, gd)).max(0.0);
                }
            }
            let eg = sg.0 * kk.max(0.0);
            let mut fg = V3::splat(1.0);
            if GLOW_DYE > 0.0 {
                let ci = (sh * (2.0 - sh)).sqrt();
                let fw = self
                    .dye_filter(ca, cf, pa, 1.0, cz, tdp)
                    .lerp(self.water_filter(ca, pa, 1.0, cz, tdp), smoothstep(ci, (ci + 0.3).min(1.0), cz));
                fg = fw * 0.5 + 0.5;
            }
            let mut gl = to_srgb(to_lin(ga.rgb()) * fg) * eg;
            let cl = cloud * fullness;
            if cl > 0.0 {
                let x = (-da / wl.max(1.0)).clamp(0.0, 1.0);
                let es = kk.max(0.0)
                    * (lq_g.1 / 0.01).min(1.0)
                    * 0.5
                    * (1.0 - (-2.0 * cl).exp())
                    * (-2.0 * x * (1.0 + 2.0 * cl)).exp();
                let dx = (2.0 * x).min(1.0);
                let mut wt = to_lin(cf.rgb());
                wt = wt / wt.0.max(wt.1.max(wt.2)).max(0.05);
                let wa = (cf.3 / pa.max(cf.3).max(0.0001)).clamp(0.0, 1.0);
                let mut st = to_lin(ga.rgb()) * V3::splat(1.0).lerp(wt, wa * dx);
                if GLOW_DYE > 0.0 {
                    st = st * self.dye_filter(ca, cf, pa, dx, cz, tdp);
                }
                gl = gl + to_srgb(st) * es;
            }
            g_s = burn(gl) * ac;
            let mt = self.gel_m.1.clamp(0.0, 1.0);
            let f0 = 0.02 + 0.9 * mt * mt;
            let czm = cz.max(0.001);
            let om = 1.0 - czm / (czm * czm + fullness * fullness * (1.0 - czm * czm)).sqrt();
            let om2 = om * om;
            g_t = ac * (1.0 - (1.0 - sg.1) * (1.0 - (1.0 - f0) * om2 * om2 * om));
            if self.fx_a.1 > 0.0 && da > 0.0 {
                g_s = g_s
                    + ga.rgb()
                        * ((1.0 - ac) * self.fx_a.1 * 0.6 * sa.min(1.5) * (-da / (rr * 0.21).max(1.0)).exp() * hk);
            }
        }
        if fe > 0.0 && ac > 0.0 {
            let ff =
                if GLOW_DYE > 0.0 { self.dye_filter(ca, cf, pa, 0.5, dome_at(da, wl), tdp) } else { V3::splat(1.0) };
            g_f = to_srgb(to_lin(self.emit_col) * ff) * (fe * ac);
        }
        let lk = self.light_col.3.clamp(0.0, 1.0);
        lq = V4(lq.0, lq.1, lq.2 * lk, lq.3 * lk);
        let mut cs = ca;
        if (fullness > 0.0 || ss > 0.0 || sp > 0.0 || liq || hgt_k.1 > 0.0 || self.clr > 0.0 || fcl != 1.0)
            && ac > AC_MIN
        {
            let mut fk = V3::splat(1.0);
            if GLOW_DYE > 0.0 && sp > 0.0 {
                fk = self.dye_filter(ca, cf, pa, 0.5, dome_at(da, wl), tdp);
            }
            cs = self.gel_lit(ca, p, da, rr, wl, ce, sf, ss, kr, sp, lq, pa, fk, tdp);
        }
        o = over(o, cs, ac);
        if self.glow_over < 0.5 && (g_t > 0.0 || g_s.0 + g_s.1 + g_s.2 > 0.0) {
            o = glow_on(o, g_s, g_t);
        }
        if g_f.0 + g_f.1 + g_f.2 > 0.0 {
            o = glow_on(o, g_f, 0.0);
        }
        if lq_g.0 > 0.0 && ac > AC_MIN {
            let lv = burn(to_srgb(
                to_lin(o.rgb())
                    + self.liquid_light(ca, pa, dome_at(da, wl), tgd, cloud * fullness) * (lq_g.0 * fgl * ac),
            ));
            o = V4(lv.0, lv.1, lv.2, o.3.max(lv.0.max(lv.1.max(lv.2))).min(1.0));
        }
        o
    }
}

fn cover(d: f32, s: f32) -> f32 {
    if s > 1.0 {
        return 1.0 - smoothstep(-s * 0.5, s * 0.5, d);
    }
    (0.5 - d).clamp(0.0, 1.0)
}

fn over(dst: V4, c: V4, cov: f32) -> V4 {
    let a = c.3 * cov;
    V4(c.0 * a, c.1 * a, c.2 * a, a) + dst * (1.0 - a)
}

fn hash21(p: V2) -> f32 {
    let mut q = V3(fract(p.0 * 0.1031), fract(p.1 * 0.1031), fract(p.0 * 0.1031));
    let d = q.dot(V3(q.1, q.2, q.0) + 33.33);
    q = q + d;
    fract((q.0 + q.1) * q.2)
}

fn vnoise(p: V2) -> f32 {
    let i = V2(p.0.floor(), p.1.floor());
    let f = p - i;
    let w = f * f * (V2::splat(3.0) - f * 2.0);
    mix(
        mix(hash21(i), hash21(i + V2(1.0, 0.0)), w.0),
        mix(hash21(i + V2(0.0, 1.0)), hash21(i + V2(1.0, 1.0)), w.0),
        w.1,
    )
}

fn cell_point(c: V2, tm: f32) -> V2 {
    let a = hash21(c);
    let b = hash21(c + 17.3);
    c + 0.5 + V2((tm * (0.6 + 0.5 * a) + 6.283 * b).sin(), (tm * (0.5 + 0.5 * b) + 6.283 * a).cos()) * 0.3
}

fn caustic_at(q: V2, tm: f32) -> f32 {
    let mut i = q;
    let mut c = 0.0;
    for n in 0..4 {
        let t = tm * (1.0 - 3.5 / (n + 1) as f32);
        i = q + V2((t - i.0).cos() + (t + i.1).sin(), (t - i.1).sin() + (t + i.0).cos());
        c += 1.0 / V2(q.0 / ((i.0 + t).sin() / 0.005), q.1 / ((i.1 + t).cos() / 0.005)).length();
    }
    let c = 1.17 - (c / 4.0).abs().powf(1.4);
    c.abs().powf(8.0).clamp(0.0, 1.0)
}

fn flow_at(q: V2, tm: f32) -> f32 {
    let w = V2(vnoise(q * 0.9 + V2(tm * 0.35, 0.0)), vnoise(q * 0.9 + V2(5.2, -tm * 0.3)));
    ((q.0 * 0.7 + q.1 * 0.4 + 3.0 * (w.0 + w.1)) * 2.2 + tm * 0.8).sin()
}

fn to_lin(c: V3) -> V3 {
    c.map(|v| v.max(0.0).powf(2.2))
}

fn to_srgb(c: V3) -> V3 {
    c.map(|v| v.max(0.0).powf(0.454_545_5))
}

fn dome_at(d: f32, wl: f32) -> f32 {
    let t = (1.0 + d / wl.max(1.0)).clamp(0.0, 1.0);
    (1.0 - t * t).max(0.0).sqrt()
}

fn pass_at(a: f32, th: f32) -> f32 {
    let t = 1.0 - a;
    if t < 0.001 {
        return 0.0;
    }
    (th * t.ln()).exp()
}

fn shell_glow(cz: f32, h: f32, k: f32, n: f32) -> V2 {
    let c = cz.max(0.0001);
    let x = (0.5 * h).sqrt() / if (n - 1.0).abs() < 0.0001 { c } else { c.powf(n.max(0.0)) };
    let mut s = x.min(1.0);
    if n > 1.0 {
        let xs = x.min(16.0);
        s = mix(s, xs / (1.0 + xs * xs * xs * xs).powf(0.25), (n - 1.0).clamp(0.0, 1.0));
    }
    if k < 0.001 {
        return V2(s, 0.0);
    }
    let a = 1.0 - (-k * s).exp();
    V2(a / (1.0 - (-k).exp()), a)
}

fn burn(v: V3) -> V3 {
    let ex = v.map(|x| (x - 1.0).max(0.0));
    let c = v.map(|x| x.min(1.0));
    c + (V3::splat(1.0) - c) * (1.0 - (-1.5 * (ex.0 + ex.1 + ex.2)).exp())
}

fn glow_on(dst: V4, e: V3, t: f32) -> V4 {
    let rgb = (dst.rgb() * (1.0 - t) + e).map(|v| v.min(1.0));
    let a = dst.3 * (1.0 - t) + t;
    V4(rgb.0, rgb.1, rgb.2, a.max(rgb.0.max(rgb.1.max(rgb.2))).min(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pill `w` by `h` pixels in a picture 4 px bigger each way, and its distance inside the edge.
    fn pill(w: usize, h: usize) -> (Vec<f32>, u32, u32, Place) {
        let (pw, ph) = (w + 8, h + 8);
        let r = h as f32 / 2.0;
        let (l, t) = (4.0, 4.0);
        let (x0, x1, cy) = (l + r, l + w as f32 - r, t + r);
        let mut field = vec![0.0; pw * ph];
        for y in 0..ph {
            for x in 0..pw {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let dx = px - px.clamp(x0, x1);
                field[y * pw + x] = r - (dx * dx + (py - cy) * (py - cy)).sqrt();
            }
        }
        let place = Place { bounds: (l, t, l + w as f32, t + h as f32), scale: 1.0, half: r };
        (field, pw as u32, ph as u32, place)
    }

    fn maps() -> Maps {
        Maps {
            cols: 10,
            rows: 4,
            reach: (4.0, 1.0),
            cells: (8.0, 2.0),
            radius: 10.0,
            middle: (40.0, 10.0),
            glint_cols: 8,
            glint_rows: 2,
            glint_cell: 1.0,
            base: (crate::goo::BODY_DYE, 0.46),
            look: engine::fluid::FluidLook { brightness: 1.4, size: 1.21, see_through: 1.0, ..Default::default() },
            ..Maps::default()
        }
    }

    #[test]
    fn the_frame_is_drawn_inside_its_edge_and_nothing_outside() {
        let (field, w, h, place) = pill(80, 20);
        let pic = draw(&field, w, h, &maps(), place);
        // The water covers more where it's thicker, through the middle, than at its edge.
        assert!(pic.alpha(44, 5) > 0, "edge");
        assert_eq!(pic.alpha(1, 1), 0, "outside");
        assert!(pic.alpha(44, 5) < pic.alpha(44, 14), "{} {}", pic.alpha(44, 5), pic.alpha(44, 14));
    }

    #[test]
    fn a_lamp_lights_the_body() {
        let (field, w, h, place) = pill(80, 20);
        let dark = draw(&field, w, h, &maps(), place);
        let mut lit = maps();
        lit.gel.lamp = engine::frame::lamp::DEFAULT;
        let lit = draw(&field, w, h, &lit, place);
        let px = |p: &Picture, x: usize, y: usize| {
            let i = (y * p.width as usize + x) * 4;
            p.bgra[i..i + 4].iter().map(|&b| b as u32).sum::<u32>()
        };
        // Up toward the lamp, its edge catches the light.
        assert!(px(&lit, 44, 5) > px(&dark, 44, 5));
    }

    #[test]
    fn the_constants_fill_the_shaders_block() {
        let u = uniforms(
            &maps(),
            &Gel::default(),
            Place { bounds: (4.0, 4.0, 84.0, 24.0), scale: 1.0, half: 10.0 },
            (88, 28),
        );
        assert_eq!(std::mem::size_of_val(&u), 24 * 16);
        // The liquid's middle, its radius, and the maps bound.
        assert_eq!(u[14], [44.0, 14.0, 10.0, 1.0]);
        // The spine: the box, its half width in from each side.
        assert_eq!(u[23], [14.0, 14.0, 74.0, 14.0]);
    }
}
