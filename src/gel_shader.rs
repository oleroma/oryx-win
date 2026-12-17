//! The goo's shader for the frame, on the processor. Its look (how the goo is lit and coloured) is
//! the engine's, made from the one source both apps draw with (`engine::look`: the same code the
//! graphics card runs in `win/goo.hlsl`, and swipely's phone in its goo.agsl); what is the frame's
//! own is here, as in `win/goo.hlsl`: its distance field, its spine, and the maps it reads. The card
//! draws it wherever there is one; this draws it where there is none, and lets the tests look at the
//! picture. [`uniforms`] works out the constants both read (what swipely's `GooPass.draw` sets), from
//! the engine's [`Maps`] and the look [`Gel`].

use crate::liquid::{Gel, Maps};
use crate::raster::Picture;
use engine::look::goo::Goo;
use engine::look::rt::{V2, V3, V4};

/// The shader's `Goo` constants: 24 float4s, in its order (see `goo.hlsl`).
pub type Uniforms = [[f32; 4]; 26];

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
        [
            if maps.chip { 1.0 } else { gel.liquid_glow.max(0.0) },
            glow.thickness.clamp(engine::frame::glow::MIN_SHELL, 1.0),
            glow.tau(),
            flow_lit,
        ],
        [glow.edge_focus, glow.edge_focus, gel.gloss.clamp(0.0, 1.0), gel.reflect.clamp(0.0, 1.0)],
        [gel.skin_tight.clamp(0.0, 1.0), skin_reach(gel.skin_tight), -1e5, -1e5],
        [surface as f32, gel.surface_strength, gel.surface_size, st.time],
        [st.offset.0, st.offset.1, st.warp, 0.0],
        [st.zoom, st.clock, look.ink, look.pearl],
        st.turn,
        st.waves,
        [cx, cy, maps.radius * s, 1.0],
        // The maps read smooth (the look's mapSmooth): no crease at a cell's edge.
        // z: Shallows to the pixel (the look's shoal), 0 off.
        [look.brightness, look.size, maps.shoal.as_ref().map_or(0.0, |s| s.amount), 1.0],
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
        // The look's Liquid glow (glw), and the liquids mixed in the dye map (wdy: the liquid on
        // the graphics chip).
        maps.glw,
        [if maps.chip { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
    ]
}

/// Skin tightness as the membrane's screening length, radii (swipely's `GooPass.skinReach`).
fn skin_reach(skin: f32) -> f32 {
    let t = skin.clamp(0.0, 1.0);
    0.25 * t / (1.0 - t).max(0.02)
}

fn map(data: &[u32], w: usize, h: usize, none: u32) -> Map<'_> {
    Map { data, w: w.max(1), h: h.max(1), none }
}

fn v2(a: f32, b: f32) -> V2 {
    V2::new(a, b)
}

fn v3(a: [f32; 4]) -> V3 {
    V3::new(a[0], a[1], a[2])
}

fn v4(a: [f32; 4]) -> V4 {
    V4::new(a[0], a[1], a[2], a[3])
}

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
        V4::new(ch(16), ch(8), ch(0), ch(24))
    }

    /// Read between texels (linear, clamped), at `g` in its own pixels (texel centres at .5).
    fn eval(&self, g: V2) -> V4 {
        let (x, y) = (g.x - 0.5, g.y - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (tx, ty) = (x - x0, y - y0);
        let (i, j) = (x0 as i64, y0 as i64);
        let lerp = |a: V4, b: V4, t: f32| a + (b - a) * t;
        let a = lerp(self.texel(i, j), self.texel(i + 1, j), tx);
        let b = lerp(self.texel(i, j + 1), self.texel(i + 1, j + 1), tx);
        lerp(a, b, ty)
    }
}

/// The shader's inputs: its constants (as `win/goo.hlsl`'s `Goo` block), the frame's distance
/// field and the maps.
struct Shader<'a> {
    u: Uniforms,
    field: &'a [f32],
    glint_map: Map<'a>,
    liq_map: Map<'a>,
    ink_map: Map<'a>,
    hgt_map: Map<'a>,
    /// Shallows' cover at each pixel (crate::shallows::Shoal::pixels), if any.
    shoal: Option<std::sync::Arc<Vec<f32>>>,
}

/// The shader for a picture `width` × `height` pixels, or None when there's nothing to draw.
fn shader<'a>(field: &'a [f32], width: u32, height: u32, maps: &'a Maps, place: Place) -> Option<Shader<'a>> {
    if width as usize * height as usize == 0
        || field.len() < width as usize * height as usize
        || maps.cols * maps.rows == 0
    {
        return None;
    }
    let (cols, rows) = (maps.cols as usize, maps.rows as usize);
    Some(Shader {
        u: uniforms(maps, &maps.gel, place, (width, height)),
        field,
        glint_map: map(&maps.glints, maps.glint_cols as usize, maps.glint_rows as usize, 0),
        liq_map: map(&maps.liquid, cols, rows, STILL),
        ink_map: map(&maps.ink, cols, rows, 0),
        hgt_map: map(&maps.height, cols, rows, STILL),
        shoal: maps
            .shoal
            .as_ref()
            .map(|s| crate::shallows::pixels(s, width, height, (place.bounds.0, place.bounds.1), place.scale)),
    })
}

/// The goo on the processor: as `win/goo.hlsl` draws it on the card. `field` is the frame's distance
/// inside its edge (pixels, a pixel each).
pub fn draw(field: &[f32], width: u32, height: u32, maps: &Maps, place: Place) -> Picture {
    let w = width as usize;
    let mut picture = Picture { width, height, bgra: vec![0; w * height as usize * 4] };
    let Some(sh) = shader(field, width, height, maps, place) else { return picture };
    use rayon::prelude::*;
    picture.bgra.par_chunks_mut(w * 4).enumerate().with_min_len(4).for_each(|(y, row)| {
        for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *px = sh.bgra(x, y);
        }
    });
    picture
}

/// The mean blue, green, red and alpha (0 to 255) of what [`draw`] draws, over every `every`th
/// pixel across and down from the first: the same as `Picture`'s pixels there would give,
/// without drawing the rest.
pub fn sampled_means(field: &[f32], width: u32, height: u32, maps: &Maps, place: Place, every: u32) -> [f32; 4] {
    let Some(sh) = shader(field, width, height, maps, place) else { return [0.0; 4] };
    let every = every.max(1) as usize;
    use rayon::prelude::*;
    let rows: Vec<usize> = (0..height as usize).step_by(every).collect();
    let (sum, n) = rows
        .par_iter()
        .map(|&y| {
            let mut sum = [0.0f32; 4];
            let mut n = 0usize;
            for x in (0..width as usize).step_by(every) {
                let px = sh.bgra(x, y);
                for c in 0..4 {
                    sum[c] += px[c] as f32;
                }
                n += 1;
            }
            (sum, n)
        })
        .reduce(|| ([0.0; 4], 0), |(a, n), (b, m)| ([a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]], n + m));
    sum.map(|v| v / n.max(1) as f32)
}

impl Shader<'_> {
    /// The pixel at `x`, `y`: blue, green, red, alpha bytes, premultiplied as the card's.
    fn bgra(&self, x: usize, y: usize) -> [u8; 4] {
        let o = self.shade(v2(x as f32 + 0.5, y as f32 + 0.5));
        if o.w <= 0.0 {
            return [0; 4];
        }
        let c = |v: f32| (v / o.w).clamp(0.0, 1.0);
        let a = o.w.clamp(0.0, 1.0);
        let byte = |v: f32| (v * 255.0 + 0.5) as u8;
        [byte(c(o.z)), byte(c(o.y)), byte(c(o.x)), byte(a)]
    }

    /// The frame's distance at p (negative inside), px, between its pixels.
    fn field_at(&self, p: V2) -> f32 {
        let (sw, shh) = (self.u[19][2], self.u[19][3]);
        let c = v2((p.x - 0.5).clamp(0.0, sw - 1.0), (p.y - 0.5).clamp(0.0, shh - 1.0));
        let f = v2(c.x.floor(), c.y.floor());
        let t = c - f;
        let w = sw as usize;
        let (x0, y0) = (f.x as usize, f.y as usize);
        let x1 = (x0 + 1).min(w - 1);
        let y1 = (y0 + 1).min(shh as usize - 1);
        let fd = |x: usize, y: usize| self.field[y * w + x];
        let mix = |a: f32, b: f32, t: f32| a * (1.0 - t) + b * t;
        let a = mix(fd(x0, y0), fd(x1, y0), t.x);
        let b = mix(fd(x0, y1), fd(x1, y1), t.x);
        -mix(a, b, t.y)
    }

    /// swipely's main, for the frame alone: one accent, the liquid's own, drawn whole (part 0).
    fn shade(&self, p: V2) -> V4 {
        let u = &self.u;
        let da = self.field_at(p);
        let (sa, ia, half, pa) = (u[21][0], u[21][1], u[21][2], u[21][3]);
        let spine = u[23];
        let ce = v2(p.x.clamp(spine[0], spine[2]), p.y.clamp(spine[1], spine[3]));
        let ac = self.cover(da, u[0][3]);
        let r = u[1][2].max(0.001);
        let pc = v2(u[14][0], u[14][1]);
        self.look(p, V4::default(), da, v4(u[20]), pa, 1.0, ia, sa, v4(u[22]), ce, half, half, 1.0, ac, r, pc, false)
    }
}

// What the look reads, from the constants (laid out as `win/goo.hlsl`'s block) and the maps.
impl Goo for Shader<'_> {
    fn fxA(&self) -> V2 {
        v2(self.u[0][0], self.u[0][1])
    }
    fn fxB(&self) -> f32 {
        self.u[0][2]
    }
    fn fxF(&self) -> V2 {
        v2(self.u[1][0], self.u[1][1])
    }
    fn fullness(&self) -> f32 {
        self.u[1][3]
    }
    fn lightCol(&self) -> V4 {
        v4(self.u[2])
    }
    fn lamp(&self) -> V4 {
        v4(self.u[3])
    }
    fn emitCol(&self) -> V3 {
        v3(self.u[4])
    }
    fn cloud(&self) -> f32 {
        self.u[4][3]
    }
    fn clr(&self) -> f32 {
        self.u[5][0]
    }
    fn thk(&self) -> V2 {
        v2(self.u[5][1], self.u[5][2])
    }
    fn glowOver(&self) -> f32 {
        self.u[5][3]
    }
    fn lqG(&self) -> V4 {
        v4(self.u[6])
    }
    fn edgeN(&self) -> V2 {
        v2(self.u[7][0], self.u[7][1])
    }
    fn gelM(&self) -> V2 {
        v2(self.u[7][2], self.u[7][3])
    }
    fn skinK(&self) -> V2 {
        v2(self.u[8][0], self.u[8][1])
    }
    fn surfF(&self) -> V2 {
        v2(self.u[8][2], self.u[8][3])
    }
    fn surf(&self) -> V4 {
        v4(self.u[9])
    }
    fn surfM(&self) -> V3 {
        v3(self.u[10])
    }
    fn flowAge(&self) -> f32 {
        self.u[10][3]
    }
    fn surfK(&self) -> V2 {
        v2(self.u[11][0], self.u[11][1])
    }
    fn glw(&self) -> V4 {
        v4(self.u[24])
    }
    fn wdy(&self) -> f32 {
        self.u[25][0]
    }
    fn liqK(&self) -> V2 {
        v2(self.u[11][2], self.u[11][3])
    }
    fn surfD(&self) -> V4 {
        v4(self.u[12])
    }
    fn surfW(&self) -> V4 {
        v4(self.u[13])
    }
    fn flowK(&self) -> V3 {
        v3(self.u[14])
    }
    fn flowS(&self) -> V3 {
        v3(self.u[15])
    }
    fn mapSmooth(&self) -> f32 {
        self.u[15][3]
    }
    fn flake(&self) -> V3 {
        v3(self.u[18])
    }
    fn hgtK(&self) -> V2 {
        v2(self.u[19][0], self.u[19][1])
    }
    // Frame: the liquid's grid reaches reach2 radii each way, its cells flowN2 across and down.
    fn flowN2(&self) -> V2 {
        v2(self.u[16][2], self.u[16][3])
    }
    fn reach2(&self) -> V2 {
        v2(self.u[16][0], self.u[16][1])
    }
    fn gridAt(&self, q: V2) -> V2 {
        let n = self.flowN2();
        let g = (q + self.reach2()) * (n * 0.5 / self.reach2()) + 1.0;
        v2(g.x.clamp(0.5, n.x + 1.5), g.y.clamp(0.5, n.y + 1.5))
    }
    fn cellR(&self) -> f32 {
        2.0 * self.reach2().x / self.flowN2().x.max(1.0)
    }
    // Frame: the sparkles' grid, glint.xy cells of glint.z radii.
    fn glintN2(&self) -> V2 {
        v2(self.u[17][0], self.u[17][1])
    }
    fn glintCell(&self) -> f32 {
        self.u[17][2]
    }
    fn liqAt(&self, g: V2) -> V4 {
        self.liq_map.eval(g)
    }
    fn hgtAt(&self, g: V2) -> V4 {
        self.hgt_map.eval(g)
    }
    fn inkAt(&self, g: V2) -> V4 {
        self.ink_map.eval(g)
    }
    fn glintAt(&self, c: V2) -> V4 {
        self.glint_map.texel(c.x as i64, c.y as i64)
    }
    // Frame: the frame's own field at the four points.
    fn accentTaps(&self, p: V2, e: f32, _r: f32) -> V4 {
        V4::new(
            self.field_at(p + v2(e, 0.0)),
            self.field_at(p - v2(e, 0.0)),
            self.field_at(p + v2(0.0, e)),
            self.field_at(p - v2(0.0, e)),
        )
    }
    fn shoal(&self) -> f32 {
        self.u[15][2]
    }
    fn shoalAt(&self, p: V2) -> f32 {
        let Some(c) = self.shoal.as_deref() else { return 0.0 };
        let (sw, shh) = (self.u[19][2], self.u[19][3]);
        let (w, h) = (sw as usize, shh as usize);
        if c.len() < w * h || w == 0 || h == 0 {
            return 0.0;
        }
        let q = v2((p.x - 0.5).clamp(0.0, sw - 1.0), (p.y - 0.5).clamp(0.0, shh - 1.0));
        let (x0, y0) = (q.x.floor() as usize, q.y.floor() as usize);
        let (tx, ty) = (q.x - x0 as f32, q.y - y0 as f32);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let mix = |a: f32, b: f32, t: f32| a * (1.0 - t) + b * t;
        let a = mix(c[y0 * w + x0], c[y0 * w + x1], tx);
        let b = mix(c[y1 * w + x0], c[y1 * w + x1], tx);
        mix(a, b, ty)
    }
    fn mapsOn(&self) -> bool {
        self.u[14][3] > 0.5
    }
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
    fn sampled_means_are_the_drawn_pictures_means_at_those_pixels() {
        let (field, w, h, place) = pill(80, 20);
        let pic = draw(&field, w, h, &maps(), place);
        for every in [1u32, 3, 7] {
            let (mut sum, mut n) = ([0.0f32; 4], 0.0f32);
            for y in (0..h).step_by(every as usize) {
                for x in (0..w).step_by(every as usize) {
                    let i = ((y * w + x) * 4) as usize;
                    for (sum, &v) in sum.iter_mut().zip(&pic.bgra[i..i + 4]) {
                        *sum += v as f32;
                    }
                    n += 1.0;
                }
            }
            let want = sum.map(|v| v / n);
            let got = sampled_means(&field, w, h, &maps(), place, every);
            for c in 0..4 {
                assert!((want[c] - got[c]).abs() < 1e-3, "every {every}: {want:?} {got:?}");
            }
        }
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
        assert_eq!(std::mem::size_of_val(&u), 26 * 16);
        // The liquid's middle, its radius, and the maps bound.
        assert_eq!(u[14], [44.0, 14.0, 10.0, 1.0]);
        // The spine: the box, its half width in from each side.
        assert_eq!(u[23], [14.0, 14.0, 74.0, 14.0]);
    }
}
