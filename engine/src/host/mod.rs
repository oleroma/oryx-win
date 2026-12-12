//! The engine's host part: what every app does around the engine to show its liquid, so each app
//! only draws. The one settings list ([`settings`]), the liquid in a rounded shape stepped on a
//! fixed clock, text held shallow under the water, what moves it from outside (in the engine file
//! when one is loaded, as the liquid itself), and what the look's shader takes: its four maps and
//! its uniforms (`engine::look::WGSL`, swipely's `GooPass`). Goo lab, the web playground and Oryx
//! use it; how the picture is put on the screen (wgpu, a window, a UI) stays in each app.
//!
//! Units: CSS px (DIPs), `dpr` device px each. A point is given from the shape's middle.

pub mod profile;
pub mod settings;

use crate::fluid::FluidCore;
use crate::fluid::{Domain, Floor, FluidInput, FluidLook, FluidOutput};
use crate::frame::{glow, lamp::Lamp};
use crate::link::{Fluid, LinkedPushes};
use crate::material::LiquidPhysics;
use crate::pushes::{Feel, Finger, Pushes};
use crate::slosh::{Grid, Slosh};
use settings::{S, SETTINGS};
use std::sync::Arc;

/// How solid the water's own dye is (oryx-win's `BODY_ALPHA`); its colour is Liquid hue and
/// Liquid saturation (oryx-win's `BODY_DYE` by default).
const BODY_ALPHA: f32 = 0.46;
/// Settings the slider audit (tests/audit.rs) found doing what another does, or nothing seen,
/// held at Olex's values: Edge focus (as Skin glow), Flow glow and See-through where thin (as
/// Liquid glow), Soft swirls, the skin's Gloss and the sparkles' Gloss.
const EDGE_FOCUS: f32 = 3.37;
const FLOW_GLOW: f32 = 3.0;
const SEE_THROUGH: f32 = 1.0;
const EDGE_SOFT: f32 = 1.0;
const GLOSS: f32 = 0.0;
const FLAKE_GLOSS: f32 = 0.72;
/// The Emission colour: the skin's glow and the sparkles' own light.
const EMISSION: f32 = 0x9d as f32 / 255.0;
/// The gel body's squash (oryx-win's `Body` default): how the surface slosh feels it.
const SQUASH: f32 = 0.32;
/// What a map holds where the engine drew none: no flow, a flat surface.
const STILL: u32 = 0xFF80_8000;
/// The most steps it catches up at once (a longer gap jumps).
const MOST_STEPS: usize = 4;
/// The page's background (sRGB), Goo lab's: the look blends the thin edge into it.
pub const BACK: [f32; 3] = [0.035, 0.035, 0.045];
/// One map as the shader takes it: `w` by `h` texels, RGBA bytes.
#[derive(Clone, Default)]
pub struct Map {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

impl Map {
    fn fill(&mut self, w: u32, h: u32, argb: Option<&[i32]>, none: u32, premultiply: bool) {
        self.w = w.max(1);
        self.h = h.max(1);
        let n = (self.w * self.h) as usize;
        self.rgba.clear();
        self.rgba.reserve(n * 4);
        for k in 0..n {
            let mut c = argb.and_then(|m| m.get(k)).map_or(none, |&c| c as u32);
            if premultiply {
                c = premultiplied(c);
            }
            self.rgba.extend_from_slice(&[
                (c >> 16) as u8,
                (c >> 8) as u8,
                c as u8,
                (c >> 24) as u8,
            ]);
        }
    }
}

/// An argb colour premultiplied by its alpha, as Android's bitmaps hold it (Skia's rounding), so
/// the dye map is read as swipely's shader reads it.
fn premultiplied(c: u32) -> u32 {
    let a = c >> 24;
    let mul = |v: u32| {
        let x = v * a + 128;
        (x + (x >> 8)) >> 8
    };
    (a << 24) | (mul((c >> 16) & 0xFF) << 16) | (mul((c >> 8) & 0xFF) << 8) | mul(c & 0xFF)
}

/// An sRGB colour as the engine's argb, `alpha` 0..1.
pub fn argb(colour: [f32; 3], alpha: f32) -> i32 {
    let c = |x: f32| ((x.clamp(0.0, 1.0) * 255.0).round() as u32) & 0xFF;
    ((c(alpha) << 24) | (c(colour[0]) << 16) | (c(colour[1]) << 8) | c(colour[2])) as i32
}

/// A bright colour of hue `h` (0..1) and saturation `s` (0..1), as HSV with value 1.
pub fn hsv(h: f32, s: f32) -> [f32; 3] {
    let f = |n: f32| {
        let k = (n + h * 6.0) % 6.0;
        1.0 - s.clamp(0.0, 1.0) * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [f(5.0), f(3.0), f(1.0)]
}

/// A colour of hue `h` (0..1), full and bright, as swipely's `InkColor.adjust` makes it at
/// Ink saturation `sat`.
pub fn ink_of(h: f32, sat: f32) -> i32 {
    let f = |n: f32| {
        let k = (n + h * 6.0) % 6.0;
        1.0 - (k.min(4.0 - k).clamp(0.0, 1.0))
    };
    let (r, g, b) = (f(5.0), f(3.0), f(1.0));
    let grey = 0.299 * r + 0.587 * g + 0.114 * b;
    let s = sat.clamp(0.0, 2.0);
    let t = |c: f32| grey + (c - grey) * s;
    argb([t(r), t(g), t(b)], 1.0)
}

/// The shape, CSS px: its middle in the engine's frame (the page's middle; it's drawn moved by the
/// offset), half its width and height, and its corners' radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub cx: f32,
    pub cy: f32,
    pub hx: f32,
    pub hy: f32,
    pub rc: f32,
}

impl Shape {
    /// Half its smaller side: how far its middle is from its nearest edge.
    pub fn half(&self) -> f32 {
        self.hx.min(self.hy)
    }

    /// Its area, px².
    pub fn area(&self) -> f32 {
        4.0 * self.hx * self.hy - (4.0 - std::f32::consts::PI) * self.rc * self.rc
    }
}

/// Where the shape is drawn and what points at it, for the look's uniforms: its middle as shown
/// (CSS px in the picture), and the finger or pointer pressing it there, if any.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shown {
    pub x: f32,
    pub y: f32,
    pub pointer: Option<(f32, f32)>,
}

/// What the look's uniforms are worked out from, once a frame ([`Host::uniforms`]).
struct Ready<'a> {
    /// Device px a CSS px, where the shape is shown (CSS px) and its ripple size.
    s: f32,
    cx: f32,
    cy: f32,
    r: f32,
    lamp: Lamp,
    fx: glow::InnerFx,
    tau: f32,
    look: &'a FluidLook,
    st: &'a Slosh,
    flow_lit: f32,
    flow_clr: f32,
    shoal: f32,
    skin: f32,
    skin_reach: f32,
    fin: (f32, f32),
    kind: f32,
    ring: (f32, f32),
    age: f32,
}

/// The liquid in its shape and what it needs to be drawn. Settings are by [`S`] in `vals`.
pub struct Host {
    core: Fluid,
    input: FluidInput,
    out: FluidOutput,
    pushes: LinkedPushes,
    grid: Grid,
    /// Every setting's value, in [`SETTINGS`]' order.
    pub vals: Vec<f32>,
    /// Device pixels a CSS px.
    pub dpr: f32,
    /// What's behind the shape (sRGB).
    pub back: [f32; 3],
    /// The shape as the engine has it, and its size in ripples (half width, half height, corner)
    /// it was made for.
    domain: Option<([f32; 3], Arc<Domain>)>,
    /// Steps taken, and the time since the last one (s).
    pub steps: u64,
    left: f32,
    /// The maps: flow, dye, surface, sparkles, and the text (its cover, 0..255 in every channel,
    /// device px, centred on the shape; 1 by 1 and empty with no text).
    pub maps: [Map; 5],
    /// Whether there's any text, and the floor the engine raises under it, with the ripple and
    /// device px it was made for.
    text: bool,
    floor: Option<((f32, f32), Arc<Floor>)>,
    /// The liquid runs on the graphics chip (`engine::gpu::liquid`): a step only works out its
    /// input, kept for [`Host::take_fed`], and the processor's liquid stands still.
    pub gpu: bool,
    fed: Vec<FluidInput>,
}

impl Default for Host {
    fn default() -> Self {
        let mut h = Host {
            core: Fluid::new(),
            input: FluidInput {
                fresh: true,
                ..FluidInput::default()
            },
            out: FluidOutput::default(),
            pushes: LinkedPushes::new(11),
            grid: Grid::default(),
            vals: SETTINGS.iter().map(|s| s.default).collect(),
            dpr: 1.0,
            back: BACK,
            domain: None,
            steps: 0,
            left: 0.0,
            maps: Default::default(),
            text: false,
            floor: None,
            gpu: false,
            fed: Vec::new(),
        };
        h.maps[4].fill(1, 1, None, 0, false);
        h.make_maps();
        h
    }
}

impl Host {
    pub fn get(&self, s: S) -> f32 {
        self.vals[s as usize]
    }

    /// Sets a setting by its name (`settings::Setting::name`); false when there's none.
    pub fn set(&mut self, name: &str, v: f32) -> bool {
        match SETTINGS.iter().position(|s| s.name == name) {
            Some(k) => {
                self.vals[k] = v;
                true
            }
            None => false,
        }
    }

    /// The liquid anew, settings and text kept.
    pub fn reset(&mut self) {
        let vals = std::mem::take(&mut self.vals);
        let (dpr, back, text, gpu) = (self.dpr, self.back, self.text, self.gpu);
        let mask = std::mem::take(&mut self.maps[4]);
        *self = Host {
            vals,
            dpr,
            back,
            text,
            gpu,
            ..Host::default()
        };
        self.maps[4] = mask;
    }

    /// A character typed (`added`) or taken away at `at` (the caret, from the shape's middle): it
    /// pushes the liquid there, out and up as the text goes, back in as it's taken away.
    pub fn typed(&mut self, at: (f32, f32), added: bool) {
        let rate = self.get(S::RATE);
        self.pushes.typed(at, added, rate);
    }

    /// One burst of random swirls all through the liquid (a launcher opening).
    pub fn burst(&mut self) {
        self.pushes.burst();
    }

    /// The shape moved by (dx, dy) on the screen: the liquid feels it, carried and sloshing.
    pub fn moved(&mut self, dx: f32, dy: f32) {
        self.pushes.moved(dx, dy);
    }

    /// The liquid thrown along `way` (a unit vector) as hard as Shake asks.
    pub fn kick(&mut self, way: (f32, f32)) {
        let shake = self.get(S::SHAKE);
        self.pushes.kick(way, shake);
    }

    /// A tab switch `forward` or back: the liquid thrown sideways and landing, as hard as Shake
    /// asks.
    pub fn switched(&mut self, forward: bool) {
        let shake = self.get(S::SHAKE);
        self.pushes.switched(forward, shake);
    }

    /// Tab switches so far.
    pub fn switches(&self) -> i64 {
        self.pushes.switches()
    }

    /// How far the shape is shown from where the liquid feels it, CSS px.
    pub fn lag(&self) -> (f32, f32) {
        self.pushes.lag()
    }

    /// Ink of colour `argb` pours in at `at` (from the shape's middle) at the next step.
    pub fn pour(&mut self, shape: &Shape, at: (f32, f32), argb: i32) {
        let r = self.ripple(shape);
        self.input.pour_x = at.0 / r;
        self.input.pour_y = at.1 / r;
        self.input.ink_color = argb;
    }

    /// The colour the next pour takes (argb).
    pub fn ink(&self) -> i32 {
        self.input.ink_color
    }

    /// The text in the shape, as the app draws it: `w` × `h` device px of cover (0..255), centred
    /// on the shape. The water over it is held shallow (Shallows), and the look thins it there to
    /// the pixel.
    pub fn set_text(&mut self, w: u32, h: u32, cover: &[u8]) {
        let n = (w * h) as usize;
        self.text = cover.len() >= n && cover[..n].iter().any(|&c| c > 0);
        let m = &mut self.maps[4];
        if self.text {
            m.w = w;
            m.h = h;
            m.rgba.clear();
            m.rgba.extend(cover[..n].iter().flat_map(|&c| [c, c, c, c]));
        } else {
            m.fill(1, 1, None, 0, false);
        }
        self.floor = None;
    }

    /// The floor under the text, in ripples from the shape's middle: one spot a device px.
    fn floor(&mut self, r: f32) -> Option<Arc<Floor>> {
        if !self.text {
            return None;
        }
        let key = (r, self.dpr);
        if let Some((k, f)) = &self.floor {
            if *k == key {
                return Some(f.clone());
            }
        }
        let m = &self.maps[4];
        let step = 1.0 / (key.0 * key.1);
        let f = Arc::new(Floor {
            x0: -(m.w as f32) / 2.0 * step,
            y0: -(m.h as f32) / 2.0 * step,
            step,
            cols: m.w as usize,
            rows: m.h as usize,
            cover: m.rgba.chunks(4).map(|p| p[3] as f32 / 255.0).collect(),
        });
        self.floor = Some((key, f.clone()));
        Some(f)
    }

    /// The engine's cells across its dot (5.2 ripples): Ripple, in cells, times 5.2.
    pub fn dot_cells(&self) -> i32 {
        (self.get(S::RIPPLE) * 2.0 * FluidCore::MIN_R)
            .round()
            .clamp(FluidCore::MIN_N as f32, FluidCore::MAX_N_SHAPE as f32) as i32
    }

    /// One cell, in ripples.
    fn cell_r(&self) -> f32 {
        2.0 * FluidCore::MIN_R / self.dot_cells() as f32
    }

    /// One ripple (the engine's radius), CSS px, from the grid: Cell size times Ripple's cells,
    /// bigger (cells and ripple together) when the shape would need more than Most cells.
    pub fn ripple(&self, b: &Shape) -> f32 {
        let most = self.get(S::MOST_CELLS).max(256.0);
        let h = self.cell_r();
        let mut r = (self.get(S::CELL) / h).clamp(0.5, b.half());
        while Self::cells_for(b.hx / r, b.hy / r, h) > most && r < b.half() {
            r = (r * 1.02).min(b.half());
        }
        r
    }

    /// The ripple the grid asks for, CSS px (Cell size times Ripple's cells), before the shape's
    /// size (at most half of it) and Most cells change it.
    pub fn ripple_asked(&self) -> f32 {
        self.get(S::CELL) / self.cell_r()
    }

    /// One grid cell, CSS px.
    pub fn cell(&self, b: &Shape) -> f32 {
        self.ripple(b) * self.cell_r()
    }

    /// The cells the engine's grid has for a shape this many ripples across (half width, half
    /// height) with cells `h` ripples big: `FluidCore::fit`'s, with its 2-cell margin and border.
    pub fn cells_for(hx: f32, hy: f32, h: f32) -> f32 {
        let n = |half: f32| (2.0 * (half + 2.0 * h) / h).ceil().max(4.0) + 2.0;
        n(hx) * n(hy)
    }

    /// The shape, in ripples, made anew when its size in ripples changed: a rounded rectangle
    /// (a circle when its corners are as round as it is big).
    fn domain(&mut self, b: &Shape, r: f32) -> Arc<Domain> {
        let key = [b.hx / r, b.hy / r, b.rc / r];
        match &self.domain {
            Some((was, d)) if was.iter().zip(&key).all(|(a, b)| (a - b).abs() < 1e-3) => d.clone(),
            _ => {
                let [hx, hy, rc] = key;
                let (ix, iy) = ((hx - rc).max(0.0), (hy - rc).max(0.0));
                let n = 40;
                let mut pts: Vec<(f32, f32)> = Vec::with_capacity(4 * n);
                for (q, (sx, sy)) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]
                    .into_iter()
                    .enumerate()
                {
                    for k in 0..n {
                        let a = (q as f32 + k as f32 / n as f32) * std::f32::consts::FRAC_PI_2;
                        let p = (sx * ix + rc * a.cos(), sy * iy + rc * a.sin());
                        if pts
                            .last()
                            .is_none_or(|l| (l.0 - p.0).hypot(l.1 - p.1) > 1e-4)
                        {
                            pts.push(p);
                        }
                    }
                }
                let d = Arc::new(Domain::polygon(&pts, 0.05));
                self.domain = Some((key, d.clone()));
                d
            }
        }
    }

    /// The water's own dye (sRGB): Liquid hue and saturation, as a swipely item's colour.
    pub fn body(&self) -> [f32; 3] {
        hsv(
            self.get(S::LIQUID_HUE) / 360.0,
            self.get(S::LIQUID_SATURATION),
        )
    }

    /// What the engine gave last step.
    pub fn out(&self) -> &FluidOutput {
        &self.out
    }

    /// The surface liquid as it is now.
    pub fn slosh(&self) -> &Slosh {
        &self.pushes
    }

    /// Whether the liquid runs in a loaded engine file.
    pub fn in_file(&self) -> bool {
        self.core.in_file()
    }

    fn liquid(&self) -> LiquidPhysics {
        LiquidPhysics {
            density: (self.get(S::DENSITY) * 100.0).round() as i32,
            viscosity: self.get(S::VISCOSITY).round() as i32,
            flow: (self.get(S::FLOW) * 100.0).round() as i32,
            temperature: self.get(S::TEMPERATURE).round() as i32,
            slip: (self.get(S::SLIP) * 100.0).round() as i32,
            grip: LiquidPhysics::GRIP,
            eddies: (self.get(S::EDDIES) * 100.0).round() as i32,
        }
    }

    fn lamp(&self) -> Lamp {
        let pct = self.get(S::LAMP).round() as i32;
        Lamp::of(
            Some(pct > 0),
            None,
            Some(pct),
            Some(self.get(S::LAMP_DIRECTION).round() as i32),
            Some(self.get(S::LAMP_HEIGHT).round() as i32),
            Some(self.get(S::AMBIENT).round() as i32),
        )
    }

    fn skin_glow(&self) -> glow::InnerFx {
        glow::InnerFx {
            thickness: self.get(S::GLOW_THICKNESS),
            strength: self.get(S::GLOW),
            clarity: self.get(S::GLOW_CLARITY),
            bloom: self.get(S::BLOOM),
            edge_focus: EDGE_FOCUS,
            ..glow::InnerFx::default()
        }
    }

    /// One step's length at Steps a second, s.
    pub fn step_len(&self) -> f32 {
        1.0 / self.get(S::RATE).clamp(15.0, 480.0)
    }

    /// The clock: `dt` seconds went by; how many steps to take now (at most a few: a longer gap
    /// jumps). Take them with [`Host::step`], then [`Host::make_maps`].
    pub fn due(&mut self, dt: f32) -> usize {
        const SLACK: f32 = 1e-4;
        let step = self.step_len();
        let mut left = self.left + dt.clamp(0.0, step * MOST_STEPS as f32);
        let mut n = 0;
        while left >= step - SLACK {
            left = (left - step).max(0.0);
            n += 1;
        }
        self.left = left;
        n
    }

    /// Moves on by `dt` seconds, a step at a time at Steps a second, in `shape`. True when it
    /// stepped (the maps are new).
    pub fn advance(&mut self, dt: f32, shape: &Shape) -> bool {
        let n = self.due(dt);
        for _ in 0..n {
            let step = self.step_len();
            self.step(step, shape, None);
        }
        if n > 0 {
            self.make_maps();
        }
        n > 0
    }

    /// One step of `dt` s in `b`. `finger`: a finger on the liquid (from the shape's middle,
    /// CSS px, and its speed, px/s), with an extra push `(jet)` along it, px/s.
    pub fn step(&mut self, dt: f32, b: &Shape, finger: Option<(Finger, (f32, f32))>) {
        let r = self.ripple(b);
        let domain = self.domain(b, r);
        let floor = self.floor(r);
        let lp = self.liquid();
        let mut motion = self.core.motion(&lp, 0.4, SQUASH);
        // What the shape's moving, a finger, a switch, typing and a burst do to the liquid.
        let feel = Feel {
            r,
            carry: self.get(S::CARRY),
            move_swirls: self.get(S::MOVE_SWIRLS),
            typing: self.get(S::TYPING),
            stirred: self.get(S::STIRRED),
        };
        self.input.cx = b.cx;
        self.input.cy = b.cy;
        self.input.r = r;
        self.pushes.step(
            dt,
            &feel,
            None,
            finger.map(|f| f.0),
            &mut motion,
            &self.grid,
            &mut self.input,
        );
        let body = self.body();
        let dot_cells = self.dot_cells();
        let i = &mut self.input;
        if let Some((_, (jx, jy))) = finger {
            i.finger_vx += jx;
            i.finger_vy += jy;
        }
        i.domain = Some(domain);
        // One grid: as many cells a ripple as Ripple asks, never coarsened by the engine; Most
        // cells is kept by growing the cells, and the ripple with them, instead (`ripple`).
        i.cells = dot_cells;
        i.most_cells = i32::MAX / 2;
        // The text: the floor rises under it so the water there is Shallows deep.
        i.floor = floor;
        i.shallow = self.vals[S::SHALLOW as usize].clamp(0.0, 1.0);
        i.shallow_drag = self.vals[S::SHALLOW_DRAG as usize].clamp(0.0, 1.0);
        i.shallow_soft = self.vals[S::SHALLOW_SOFT as usize].clamp(0.0, 1.0);
        i.shallow_rise = self.vals[S::SHALLOW_RISE as usize].max(0.0);
        i.base_color = argb(body, BODY_ALPHA);
        i.sparkles = 1.0;
        let v = |s: S| self.vals[s as usize];
        let lamp = self.lamp();
        // Sparkles' count over swipely's 260 a dot, for a shape as big as so many dots.
        let dots = b.area() / (std::f32::consts::PI * r * r);
        self.input.look = FluidLook {
            density: (v(S::SPARKLE_COUNT) / (260.0 * dots).max(1.0)).clamp(0.0, 400.0),
            brightness: v(S::SPARKLES),
            size: v(S::SPARKLE_SIZE),
            twinkle: v(S::TWINKLE).clamp(0.0, 1.0),
            motion,
            ink: 1.0,
            flake_gloss: FLAKE_GLOSS,
            flake_reflect: v(S::FLAKE_REFLECT),
            flake_glow: v(S::FLAKE_GLOW),
            ink_pour: (0.5 * v(S::INK_POUR)).clamp(0.0, 1.0),
            ink_diffusion: (0.3 * v(S::INK_SPREAD)).clamp(0.0, 1.0),
            compress: v(S::COMPRESS).clamp(0.0, 1.0),
            see_through: SEE_THROUGH,
            surface_from_liquid: 1.0,
            half_x: lamp.half_x(),
            half_y: lamp.half_y(),
            half_z: lamp.half_z(),
            depth_glow: v(S::LIQUID_GLOW) > 0.0,
            flow_glow: FLOW_GLOW > 0.0,
            flow_clear: v(S::FLOW_CLEAR) != 0.0,
            soft_edges: EDGE_SOFT,
            cloud: if v(S::FULLNESS) > 0.0 {
                v(S::CLOUD)
            } else {
                0.0
            },
            ..FluidLook::default()
        };
        if self.gpu {
            self.fed.push(self.input.clone());
        } else {
            self.core.step(&self.input, &mut self.out);
        }
        self.input.fresh = false;
        self.input.forget = false;
        self.grid = Pushes::measured(&self.out);
        self.steps += 1;
    }

    /// The steps' input since the last call, oldest first, for the liquid on the graphics chip
    /// ([`Host::gpu`]).
    pub fn take_fed(&mut self) -> Vec<FluidInput> {
        std::mem::take(&mut self.fed)
    }

    /// The engine's maps as swipely's goo shader reads them.
    pub fn make_maps(&mut self) {
        let o = &self.out;
        let (cx, cy) = (o.cells_x.max(1) as u32, o.cells_y.max(1) as u32);
        let (cols, rows) = (cx + 2, cy + 2);
        fn drawn(d: bool, m: &[i32], n: u32) -> Option<&[i32]> {
            (d && m.len() >= n as usize).then_some(m)
        }
        let n = cols * rows;
        let [liq, ink, hgt, glints, _] = &mut self.maps;
        liq.fill(
            cols,
            rows,
            drawn(o.liquid_drawn, &o.liquid, n),
            STILL,
            false,
        );
        ink.fill(cols, rows, drawn(o.ink_drawn, &o.ink, n), 0, true);
        hgt.fill(
            cols,
            rows,
            drawn(o.height_drawn, &o.height, n),
            STILL,
            false,
        );
        let (gc, gr) = (o.glint_cols.max(1) as u32, o.glint_rows.max(1) as u32);
        let g = (o.glints_drawn && o.glints.len() >= (gc * gr) as usize).then_some(&o.glints[..]);
        glints.fill(gc, gr, g, 0, false);
    }

    /// The look's uniforms, four floats each in `names`' order (`engine::look::wgsl_uniforms`),
    /// then the dot's own block (host.wgsl's `Dot`): what swipely's `GooPass.draw` sets.
    /// `b` is the shape, `at` where it's shown and what presses it.
    pub fn uniforms(&self, names: &[&str], b: &Shape, at: &Shown, out: &mut Vec<f32>) {
        let s = self.dpr;
        let v = |k: S| self.vals[k as usize];
        let fx = self.skin_glow();
        let look = &self.input.look;
        let half = b.half() * s;
        // The skin glow, as `innerGlow` and `put` set it.
        let inner = if fx.strength > 0.0 {
            fx.thickness.max(glow::MIN_SHELL)
        } else {
            0.0
        };
        let (sa, ia) = if inner > 0.0 {
            (
                fx.strength,
                (inner * half).max(0.25 * (inner / 0.01).min(1.0)),
            )
        } else {
            (0.0, 0.0)
        };
        let shallow = v(S::SHALLOW);
        let skin = v(S::SKIN_TIGHT).clamp(0.0, 1.0);
        // Swipely's surface pattern: none when its strength is 0; rings where the stream presses.
        let kind = if v(S::SURFACE_STRENGTH) > 0.0 {
            v(S::SURFACE).round().clamp(0.0, 7.0)
        } else {
            0.0
        };
        let step = self.step_len();
        let k = Ready {
            s,
            cx: at.x,
            cy: at.y,
            r: self.ripple(b),
            lamp: self.lamp(),
            tau: if inner > 0.0 { fx.tau() } else { 0.0 },
            fx,
            look,
            st: &self.pushes,
            flow_lit: if v(S::LIQUID_GLOW) > 0.0 && look.flow_glow {
                FLOW_GLOW
            } else {
                0.0
            },
            flow_clr: if look.flow_clear {
                v(S::FLOW_CLEAR).clamp(-1.0, 1.0)
            } else {
                0.0
            },
            shoal: if self.text && shallow < 1.0 {
                1.6 * (1.0 - shallow.clamp(0.15, 1.0))
            } else {
                0.0
            },
            skin,
            skin_reach: 0.25 * skin / (1.0 - skin).max(0.02),
            fin: at.pointer.unwrap_or((0.0, 0.0)),
            kind,
            ring: match at.pointer {
                Some(p) if kind > 0.0 && v(S::SURFACE_FINGER) > 0.5 => (p.0 * s, p.1 * s),
                _ => (-1e5, -1e5),
            },
            age: self.left.clamp(0.0, step.min(0.05)),
        };
        out.clear();
        for n in names {
            out.extend_from_slice(&self.uniform(n, &k));
        }
        for u in self.dot_block(b, &k, half, (sa, ia)) {
            out.extend_from_slice(&u);
        }
    }

    /// The look's uniform `n`, from what `k` has ready.
    fn uniform(&self, n: &str, k: &Ready) -> [f32; 4] {
        let v = |s: S| self.vals[s as usize];
        let col = |c: i32, sh: u32| ((c as u32 >> sh) & 0xFF) as f32 / 255.0;
        match n {
            "lightCol" => [
                col(k.lamp.color, 16),
                col(k.lamp.color, 8),
                col(k.lamp.color, 0),
                k.lamp.strength,
            ],
            "lamp" => [k.lamp.x, k.lamp.y, k.lamp.z, k.lamp.ambient],
            "emitCol" => [EMISSION, EMISSION, EMISSION, 0.0],
            "cloud" => [v(S::CLOUD).clamp(0.0, 1.0), 0.0, 0.0, 0.0],
            "clr" => [v(S::CLEAR_THIN).clamp(0.0, 3.0), 0.0, 0.0, 0.0],
            "thk" => [0.0, k.flow_clr, 0.0, 0.0],
            "lqG" => [
                v(S::LIQUID_GLOW).max(0.0),
                k.fx.thickness.clamp(glow::MIN_SHELL, 1.0),
                k.fx.tau(),
                k.flow_lit,
            ],
            "edgeN" => [k.fx.edge_focus, k.fx.edge_focus, 0.0, 0.0],
            "gelM" => [GLOSS, v(S::REFLECT).clamp(0.0, 1.0), 0.0, 0.0],
            "skinK" => [k.skin, k.skin_reach, 0.0, 0.0],
            "surf" => [
                k.kind,
                v(S::SURFACE_STRENGTH),
                v(S::SURFACE_SIZE).clamp(0.25, 3.0),
                k.st.time,
            ],
            "surfF" => [k.ring.0, k.ring.1, 0.0, 0.0],
            "surfM" => [k.st.offset_x, k.st.offset_y, k.st.warp, 0.0],
            "surfK" => [k.st.zoom, k.st.clock, 0.0, 0.0],
            "surfD" => [k.st.m00, k.st.m01, k.st.m10, k.st.m11],
            "surfW" => [k.st.w1x, k.st.w1y, k.st.w2x, k.st.w2y],
            "flowK" => [k.cx * k.s, k.cy * k.s, k.r * k.s, 0.0],
            "flowS" => [k.look.brightness, k.look.size, 0.0, 0.0],
            // The maps shown are this old (s): each sparkle is drawn carried on along the flow
            // since, as in swipely, so they glide between the liquid's steps.
            "flowAge" => [k.age, 0.0, 0.0, 0.0],
            "flake" => [
                k.look.flake_gloss,
                k.look.flake_reflect,
                k.look.flake_glow,
                0.0,
            ],
            "liqK" => [k.look.ink, k.look.pearl, 0.0, 0.0],
            "hgtK" => [k.look.surface_from_liquid, k.look.see_through, 0.0, 0.0],
            "fullness" => [v(S::FULLNESS).clamp(0.0, 1.0), 0.0, 0.0, 0.0],
            "fxA" => [k.tau, k.fx.bloom, 0.0, 0.0],
            "fxB" => [0.0; 4],
            "fxF" => [k.fin.0 * k.s, k.fin.1 * k.s, 0.0, 0.0],
            "glowOver" => [0.0; 4],
            // The maps read smooth: no crease at a cell's edge.
            "mapSmooth" => [1.0, 0.0, 0.0, 0.0],
            // Shallows to the pixel: how much thinner the water over the text is, in the
            // height map's depth (2 · its thickness, which moves 0.8 for each 1 of depth), as
            // Oryx has it.
            "shoal" => [k.shoal, 0.0, 0.0, 0.0],
            _ => [0.0; 4],
        }
    }

    /// The dot's own block of uniforms (host.wgsl's `Dot`): where it is, its grids, its body's
    /// colour, its skin glow (`glow`: strength and reach), and the page.
    fn dot_block(&self, b: &Shape, k: &Ready, half: f32, glow: (f32, f32)) -> [[f32; 4]; 8] {
        let (s, cx, cy) = (k.s, k.cx, k.cy);
        let (sa, ia) = glow;
        let body = self.body();
        let o = &self.out;
        let reach = if o.reach_x > 0.0 {
            (o.reach_x, o.reach_y)
        } else {
            (o.reach.max(1.0), o.reach.max(1.0))
        };
        let on = if self.steps > 0 { 1.0 } else { 0.0 };
        [
            [cx * s, cy * s, b.rc * s, 0.0],
            [
                reach.0,
                reach.1,
                o.cells_x.max(1) as f32,
                o.cells_y.max(1) as f32,
            ],
            [
                o.glint_cols.max(1) as f32,
                o.glint_rows.max(1) as f32,
                o.glint_cell,
                on,
            ],
            [body[0], body[1], body[2], BODY_ALPHA],
            [sa, ia, 1.0, 10.0 * s],
            [EMISSION, EMISSION, EMISSION, 1.0],
            [self.back[0], self.back[1], self.back[2], 0.0],
            [b.hx * s, b.hy * s, half, if self.text { 1.0 } else { 0.0 }],
        ]
    }
}
