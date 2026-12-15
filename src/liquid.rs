//! The liquid in the chosen tab's frame on the shared engine (`engine::fluid`, swipely's goo dot's
//! liquid, bit for bit with swipely's Kotlin; `engine::slosh`, its surface liquid;
//! `engine::material`, its physics), filling the frame's own outline (`engine::fluid::Domain`).
//! This module only turns oryx-win's events and settings into the engine's inputs, and the
//! engine's maps into the [`Field`] the frame draws. One radius of swipely's dot is Ripple size.

use crate::goo::{BODY_DYE, Cell, Field, Physics};
use engine::blocks::shape::Shape;
use engine::fluid::{Bucket, Domain, FluidInput, FluidOutput, Marks, Placed};
use engine::host::settings::{S, SETTINGS};
use engine::link::{Fluid, LinkedPushes};
use engine::material::LiquidPhysics;
use engine::pushes::{Feel, Pushes};
use engine::slosh::Grid;
use std::sync::Arc;

/// How solid the water's own dye is (as the old liquid's `BODY_ALPHA`).
const BODY_ALPHA: f32 = 0.46;
/// A move farther than this many DIPs at once (another screen) isn't felt. How the liquid feels
/// the box moving, a tab switch, typing, opening and being kept stirred is the engine's
/// (`engine::pushes`), in the engine file when one is loaded.
const JUMP: f32 = 1500.0;
/// The outline's distance is sampled every this many radii.
const SHAPE_STEP: f32 = 0.05;
/// The most steps it catches up at once (a longer gap jumps).
const MOST_STEPS: usize = 4;
/// How fast the liquid moves at the walls and in the middle at most, for drawing (as the old
/// liquid's `FAST` and `SHEAR`).
const FAST: f32 = 3.0;
const SHEAR: f32 = 20.0;

/// The graphics chip's steps (as `engine::host`'s): frames shorter than the first are stepped
/// together, a step is at most the second long, and a gap longer than the third jumps.
const CHIP_SHORTEST: f32 = 1.0 / 500.0;
const CHIP_LONGEST: f32 = 1.0 / 50.0;
const CHIP_FRAME: f32 = 1.0 / 20.0;

/// The liquid's state: the engine's, and what it was last told.
pub struct EngineGoo {
    /// The liquid and its surface: the built-in engine's, or an engine file's once one is loaded
    /// (`engine::link`; a swap starts them again from calm).
    core: Fluid,
    /// The last few steps, for a log when the dye goes empty (see `trace_ink`).
    ink_trace: std::collections::VecDeque<InkTrace>,
    ink_lost_logged: u32,
    input: FluidInput,
    out: FluidOutput,
    /// What moves the liquid from outside, and its surface liquid (`engine::pushes`).
    pushes: LinkedPushes,
    grid: Grid,
    pub physics: Physics,
    /// How it's lit and what its skin and water do to the light.
    pub gel: Gel,
    /// The outline (DIPs from its box's top left), its box's size, where the box is on screen,
    /// the goo's half thickness (DIPs), and the outline in radii as the engine has it.
    shape: Vec<(f32, f32)>,
    size: (f32, f32),
    at: Option<(f32, f32)>,
    half: f32,
    domain: Option<Arc<Domain>>,
    /// What lies on the liquid (DIPs in the box), and it as the engine's shapes (radii).
    marks: Vec<crate::shallows::Mark>,
    floor: Option<Arc<Marks>>,
    /// The same, as the look draws it to the pixel.
    shoal: Option<Arc<crate::shallows::Shoal>>,
    /// How much something keeps it stirred now (0..1), given at the next step.
    stirred: f32,
    pub steps: u64,
    pub left: f32,
    field: Arc<Field>,
    /// The liquid runs on the graphics chip (`engine::gpu::liquid`, as Goo lab's): a step here
    /// only makes its input, kept for [`EngineGoo::take_fed`], and the chip's maps, read back
    /// ([`EngineGoo::read_back`]), make the field.
    pub chip: bool,
    fed: Vec<FluidInput>,
    /// The engine's settings as Goo lab sets them for Oryx (its "oryx-win" profile): the
    /// liquid layer, the base liquid's colour, dye and glow, pouring and the glow.
    pub vals: Vec<f32>,
}

impl Default for EngineGoo {
    fn default() -> Self {
        EngineGoo {
            core: Fluid::new(),
            ink_trace: std::collections::VecDeque::new(),
            ink_lost_logged: 0,
            input: FluidInput { fresh: true, ..FluidInput::default() },
            out: FluidOutput::default(),
            pushes: LinkedPushes::new(11),
            grid: Grid::default(),
            physics: Physics::default(),
            gel: Gel::profiled(),
            shape: Vec::new(),
            size: (0.0, 0.0),
            at: None,
            half: 1.0,
            domain: None,
            marks: Vec::new(),
            floor: None,
            shoal: None,
            stirred: 0.0,
            steps: 0,
            left: 0.0,
            field: Arc::new(Field::default()),
            chip: false,
            fed: Vec::new(),
            vals: engine_settings(),
        }
    }
}

/// The engine's settings for Oryx: its "oryx-win" profile (Goo lab's Oryx tab), each setting
/// the profile lacks as made.
pub fn engine_settings() -> Vec<f32> {
    engine::link::profile("oryx-win")
        .filter(|v| v.len() == SETTINGS.len())
        .unwrap_or_else(|| SETTINGS.iter().map(|s| s.default).collect())
}

/// Setting `s` of `vals`, held to its range.
pub fn setting(vals: &[f32], s: S) -> f32 {
    let d = &SETTINGS[s as usize];
    vals.get(s as usize).copied().unwrap_or(d.default).clamp(d.min, d.max)
}

/// The base liquid as the engine's settings make it (Base liquid › Hue, Vividness, Dye, Glow).
pub fn base_liquid(vals: &[f32]) -> Bucket {
    Bucket {
        colour: engine::host::hsv(setting(vals, S::LIQUID_HUE) / 360.0, setting(vals, S::LIQUID_SATURATION)),
        dye: setting(vals, S::LIQUID_DYE) / 100.0,
        glow: setting(vals, S::GLOW_LIQUID),
    }
}

/// The engine's cells across its dot (5.2 ripples) as Goo lab's (`engine::host::Host::dot_cells`):
/// as many cells a ripple as Feature size holds cells of Detail (px a cell), 3.1 to 40.
pub fn grid_cells(vals: &[f32]) -> i32 {
    let a_ripple = (setting(vals, S::FEATURE) / setting(vals, S::DETAIL).max(0.05)).clamp(3.1, 40.0);
    (a_ripple * 2.0 * engine::fluid::FluidCore::MIN_R)
        .round()
        .clamp(engine::fluid::FluidCore::MIN_N as f32, engine::fluid::FluidCore::MAX_N_SHAPE as f32) as i32
}

/// The look's Liquid glow (`glw`) as the engine's settings make it (Glow › From depth, From
/// speed; Base liquid › Glow), as Goo lab's.
pub fn glw(vals: &[f32]) -> [f32; 4] {
    let g = setting(vals, S::GLOW_LIQUID) - 1.0;
    [1.0 - setting(vals, S::GLOW_DEPTH), setting(vals, S::GLOW_SPEED), g, g]
}

/// The liquid layer (Liquid › Viscosity, Flow, Depth, Gravity, Turbulence, Backscatter).
pub fn layer(vals: &[f32]) -> engine::material::Layer {
    engine::material::Layer {
        nu: setting(vals, S::NU),
        flow_index: setting(vals, S::FLOW),
        depth: setting(vals, S::DEPTH),
        gravity: setting(vals, S::GRAVITY),
        turbulence: setting(vals, S::TURBULENCE),
        backscatter: setting(vals, S::BACKSCATTER),
    }
}

/// An sRGB colour as the engine's argb, `alpha` 0..1.
fn argb(colour: [f32; 3], alpha: f32) -> i32 {
    let c = |x: f32| ((x.clamp(0.0, 1.0) * 255.0).round() as u32) & 0xFF;
    ((c(alpha) << 24) | (c(colour[0]) << 16) | (c(colour[1]) << 8) | c(colour[2])) as i32
}

impl EngineGoo {
    /// DIPs to one of the engine's radii: Ripple size, never more than the goo's half thickness.
    fn radius(&self) -> f32 {
        self.physics.ripple.min(self.half).max(1.0)
    }

    /// See `goo::Goo::fit`: the outline `shape` (DIPs from its box's top left), the box's top
    /// left `at` on screen, and the goo's half thickness `half` (DIPs).
    pub fn fit(&mut self, shape: &[(f32, f32)], at: (f32, f32), half: f32) {
        // A resize that moves the box's corner moves the liquid with it, so it isn't felt; nor
        // is a jump to another screen.
        let resized = shape != self.shape || half != self.half;
        if let Some(was) = self.at {
            let size = shape.iter().fold((0.0f32, 0.0f32), |(w, h), &(x, y)| (w.max(x), h.max(y)));
            // Each way, how far its two sides moved; what both moved alike is the box moving (felt:
            // the liquid sloshes), the rest is a resize (the walls that moved push the liquid or
            // draw it after them, and it stays where it is on screen). A box that moves while its
            // size wobbles by a pixel is still a box moving.
            let way =
                |near: f32, far: f32| if near * far > 0.0 { near.signum() * near.abs().min(far.abs()) } else { 0.0 };
            let (l, t) = (at.0 - was.0, at.1 - was.1);
            let (rr, bb) = (l + size.0 - self.size.0, t + size.1 - self.size.1);
            let d = if resized { (way(l, rr), way(t, bb)) } else { (l, t) };
            if d.0.hypot(d.1) < JUMP {
                self.pushes.moved(d.0, d.1);
            }
            if resized && self.domain.is_some() {
                // Where the new box's middle is in the old one's, in radii, past what it moved.
                let r = self.radius();
                self.input.shift_x += ((l + rr) / 2.0 - d.0) / r;
                self.input.shift_y += ((t + bb) / 2.0 - d.1) / r;
            }
        }
        self.at = Some(at);
        if shape == self.shape && half == self.half {
            return;
        }
        self.shape = shape.to_vec();
        self.half = half.max(1.0);
        self.size = shape.iter().fold((0.0f32, 0.0f32), |(w, h), &(x, y)| (w.max(x), h.max(y)));
        self.remake_domain();
    }

    fn remake_domain(&mut self) {
        if self.shape.len() < 3 {
            self.domain = None;
            return;
        }
        let r = self.radius();
        let (cx, cy) = (self.size.0 / 2.0, self.size.1 / 2.0);
        let points: Vec<(f32, f32)> = self.shape.iter().map(|&(x, y)| ((x - cx) / r, (y - cy) / r)).collect();
        self.domain = Some(Arc::new(Domain::polygon(&points, SHAPE_STEP)));
        self.remake_floor();
    }

    /// What lies on the liquid now: the letters typed, the chosen tab's icon and label (DIPs in
    /// the box). The water under them is held shallow (Shallows).
    pub fn set_marks(&mut self, marks: Vec<crate::shallows::Mark>) {
        if marks != self.marks {
            self.marks = marks;
            self.remake_floor();
        }
    }

    fn remake_floor(&mut self) {
        if self.marks.is_empty() || self.size.0 <= 0.0 || self.size.1 <= 0.0 {
            self.floor = None;
            self.shoal = None;
            return;
        }
        let r = self.radius();
        let (mx, my) = (self.size.0 / 2.0, self.size.1 / 2.0);
        // Each grown (or shrunk) round its middle by Shallow size: a rounded box grown by g is
        // the box g bigger each way with its corners g rounder, exactly.
        let grow = self.physics.shallow_size;
        let marks: Vec<crate::shallows::Mark> = self
            .marks
            .iter()
            .filter_map(|m| {
                let (cx, cy) = ((m.left + m.right) / 2.0, (m.top + m.bottom) / 2.0);
                let hx = (m.right - m.left) / 2.0 + grow;
                let hy = (m.bottom - m.top) / 2.0 + grow;
                (hx > 0.25 && hy > 0.25).then(|| crate::shallows::Mark {
                    left: cx - hx,
                    top: cy - hy,
                    right: cx + hx,
                    bottom: cy + hy,
                    round: (m.round + grow).clamp(0.0, hx.min(hy)),
                })
            })
            .collect();
        let shapes = marks
            .iter()
            .filter(|m| m.right > m.left && m.bottom > m.top)
            .map(|m| Placed {
                x: ((m.left + m.right) / 2.0 - mx) / r,
                y: ((m.top + m.bottom) / 2.0 - my) / r,
                shape: Shape::Box {
                    hx: (m.right - m.left) / 2.0 / r,
                    hy: (m.bottom - m.top) / 2.0 / r,
                    round: m.round / r,
                },
            })
            .collect();
        let blend = self.physics.shallow_blend.max(0.0) / r;
        self.floor = Some(Arc::new(Marks { shapes, blend }));
        // How much thinner the water over a mark is, in the height map's depth (2 · its
        // thickness, which moves 0.8 for each 1 of depth): it's held at `shallow` deep there.
        let p = &self.physics;
        let amount = if p.shallow < 1.0 { 1.6 * (1.0 - p.shallow.clamp(0.15, 1.0)) } else { 0.0 };
        self.shoal = Some(Arc::new(crate::shallows::Shoal {
            marks,
            blend: p.shallow_blend.max(0.0),
            soft: p.shallow_soft.clamp(0.0, 1.0) * engine::fluid::shallows::SOFT_R * r,
            amount,
        }));
    }

    /// A character typed (`added`) or taken away at `at` (DIPs in the box): it pushes the liquid
    /// there, out and up as the text goes, back in as it's taken away.
    pub fn typed(&mut self, at: (f32, f32), added: bool) {
        let at = (at.0 - self.size.0 / 2.0, at.1 - self.size.1 / 2.0);
        self.pushes.typed(at, added, self.physics.rate);
    }

    /// The launcher opened: one burst of random swirls all through the liquid.
    pub fn burst(&mut self) {
        self.pushes.burst();
    }

    /// The tab switched `forward` or back to the pill at `at` (DIPs in the box), whose icon's
    /// colour `colour` pours in as ink there.
    pub fn switch(&mut self, forward: bool, at: (f32, f32), colour: Option<[f32; 3]>) {
        let r = self.radius();
        self.input.pour_x = (at.0 - self.size.0 / 2.0) / r;
        self.input.pour_y = (at.1 - self.size.1 / 2.0) / r;
        let sat = self.physics.ink_saturation;
        self.input.ink_color = colour.map_or(0, |c| ink_adjust(argb(c, 1.0), sat));
        self.pushes.switched(forward, self.physics.shake);
    }

    /// Something keeps it stirred (an answer being written): `level` 0..1.
    pub fn keep_stirred(&mut self, level: f32) {
        self.stirred = self.stirred.max(level.clamp(0.0, 1.0));
    }

    /// The engine's settings (Settings → Animation, Goo lab's): the liquid layer, colours,
    /// pouring, glow and the look.
    pub fn set_engine(&mut self, vals: &[f32]) {
        if vals.len() == SETTINGS.len() && vals != self.vals.as_slice() {
            self.vals = vals.to_vec();
            self.gel = Gel::from_engine(vals);
        }
    }

    pub fn set_physics(&mut self, physics: Physics) {
        let regrid = physics.ripple != self.physics.ripple;
        let reblend = physics.shallow_blend != self.physics.shallow_blend
            || physics.shallow != self.physics.shallow
            || physics.shallow_soft != self.physics.shallow_soft
            || physics.shallow_size != self.physics.shallow_size;
        self.physics = physics;
        if regrid {
            self.remake_domain();
        } else if reblend {
            self.remake_floor();
        }
    }

    /// The shape's area, DIPs².
    pub fn area(&self) -> f32 {
        polygon_area(&self.shape)
    }

    /// What a step (with its picture) takes at each of the grid's levels on this shape, ms: a few
    /// steps of a fresh, stirred liquid at each, timed here. For `engine::governor::pick_cells`,
    /// which picks the grid once at launch. Empty before the first fit.
    pub fn step_costs(&self) -> Vec<(i32, f32)> {
        self.costing().map(|c| c.measure()).unwrap_or_default()
    }

    /// What [`EngineGoo::step_costs`] needs, to measure on another thread. None before the first fit.
    pub fn costing(&self) -> Option<Costing> {
        let at = self.at?;
        (self.shape.len() >= 3).then(|| Costing {
            shape: self.shape.clone(),
            at,
            half: self.half,
            size: self.size,
            physics: self.physics,
            gel: self.gel,
        })
    }
}

/// A shape and settings to time the liquid's steps on ([`EngineGoo::costing`]).
pub struct Costing {
    shape: Vec<(f32, f32)>,
    at: (f32, f32),
    half: f32,
    size: (f32, f32),
    physics: Physics,
    gel: Gel,
}

impl Costing {
    /// See [`EngineGoo::step_costs`].
    pub fn measure(&self) -> Vec<(i32, f32)> {
        const WARM: usize = 3;
        const TIMED: usize = 6;
        let mut out = Vec::new();
        let step = 1.0 / self.physics.rate.clamp(15.0, 480.0);
        for &cells in engine::governor::CELLS.iter() {
            let mut g = EngineGoo { gel: self.gel, ..EngineGoo::default() };
            g.set_physics(Physics { detail: cells as f32, ..self.physics });
            g.fit(&self.shape, self.at, self.half);
            g.switch(true, (self.size.0 * 0.3, self.size.1 * 0.5), Some([0.0, 0.8, 0.2]));
            for _ in 0..WARM {
                g.advance(step);
            }
            let t = std::time::Instant::now();
            for _ in 0..TIMED {
                g.advance(step);
            }
            out.push((cells, t.elapsed().as_secs_f32() * 1000.0 / TIMED as f32));
        }
        out
    }
}

impl EngineGoo {
    /// The liquid's physics as swipely's settings have them.
    fn liquid(&self) -> LiquidPhysics {
        let p = &self.physics;
        LiquidPhysics {
            density: (p.density * 100.0).round() as i32,
            viscosity: p.viscosity.round() as i32,
            flow: (p.flow * 100.0).round() as i32,
            temperature: p.temperature.round() as i32,
            slip: (p.slip * 100.0).round() as i32,
            grip: LiquidPhysics::GRIP,
            eddies: (p.eddies * 100.0).round() as i32,
        }
    }

    /// Moves on by `dt` seconds, a step at a time at Liquid rate.
    pub fn advance(&mut self, dt: f32) {
        const SLACK: f32 = 1e-4;
        if self.chip {
            // On the graphics chip, as Goo lab's (`engine::host::Host::due`): one step a frame,
            // as long as the frame took (frames quicker than CHIP_SHORTEST together; one longer
            // than CHIP_LONGEST in equal parts, at most CHIP_FRAME of it).
            let left = self.left + dt.max(0.0);
            if left < CHIP_SHORTEST {
                self.left = left;
                return;
            }
            self.left = 0.0;
            let frame = left.min(CHIP_FRAME);
            let n = (frame / CHIP_LONGEST - 1e-3).ceil().max(1.0);
            for _ in 0..n as usize {
                self.step(frame / n);
            }
            return;
        }
        let step = 1.0 / self.physics.rate.clamp(15.0, 480.0);
        let mut left = self.left + dt.clamp(0.0, step * MOST_STEPS as f32);
        let mut moved = false;
        while left >= step - SLACK {
            self.step(step);
            left = (left - step).max(0.0);
            moved = true;
        }
        self.left = left;
        if moved {
            self.make_field();
        }
    }

    fn step(&mut self, dt: f32) {
        let Some(domain) = self.domain.clone() else { return };
        let p = self.physics;
        let r = self.radius();
        let lp = self.liquid();
        let mut motion = self.core.motion(&lp, 0.4, p.body.squash);
        // What moves it from outside, and its surface liquid, one surface size a ripple: the
        // box's motion as felt, a switch's kick, a typed character's push, a burst, the stir.
        let i = &mut self.input;
        i.domain = Some(domain.clone());
        i.r = r;
        i.cx = self.size.0 / 2.0;
        i.cy = self.size.1 / 2.0;
        let feel = Feel {
            r,
            carry: p.carry,
            move_swirls: p.move_swirls,
            typing: p.typing,
            stirred: std::mem::take(&mut self.stirred),
        };
        self.pushes.step(dt, &feel, None, None, &mut motion, &self.grid, &mut self.input);
        let i = &mut self.input;
        if self.chip {
            // As Goo lab's: the cells Feature size and Detail make, held only by the chip's cost limit.
            i.cells = grid_cells(&self.vals);
            i.most_cells = engine::host::CHIP_MOST_CELLS;
        } else {
            i.cells = p.detail.round() as i32;
            // Full detail up to an area in DIPs: as many of the engine's cells as fit in it.
            let cell = r * 2.0 * 2.6 / p.detail.max(1.0);
            i.most_cells = ((p.full_detail / cell).powi(2).round() as i32).max(16);
        }
        i.base_color = argb(BODY_DYE, BODY_ALPHA);
        // The liquids, as Goo lab's: the base liquid, and pours of it in the tab's colour.
        i.base = base_liquid(&self.vals);
        i.bucket_count = 0;
        i.pour_from = 0;
        i.ink_fade = setting(&self.vals, S::INK_FADE);
        i.shallow_margin = setting(&self.vals, S::SHALLOW_MARGIN) / r.max(1e-3);
        i.sparkles = 1.0;
        // Shallows: the water under the letters and the tab's icon and label held thin.
        i.marks = self.floor.clone();
        i.shallow = p.shallow.clamp(0.0, 1.0);
        i.shallow_drag = p.shallow_drag.clamp(0.0, 1.0);
        i.shallow_soft = p.shallow_soft.clamp(0.0, 1.0);
        i.shallow_rise = p.shallow_rise.clamp(0.0, 2.0);
        let area = polygon_area(&self.shape) / (r * r);
        i.look = engine::fluid::FluidLook {
            density: (p.sparkle_count / (260.0 * area / std::f32::consts::PI).max(1.0)).clamp(0.0, 400.0),
            brightness: p.sparkles,
            size: p.sparkle_size,
            twinkle: p.twinkle.clamp(0.0, 1.0),
            motion,
            ink: 1.0,
            flake_gloss: self.gel.flake_gloss,
            flake_reflect: self.gel.flake_reflect,
            flake_glow: self.gel.flake_glow,
            ink_pour: (0.5 * p.ink_pour).clamp(0.0, 1.0),
            ink_diffusion: (0.3 * p.ink_spread).clamp(0.0, 1.0),
            compress: p.compress.clamp(0.0, 1.0),
            see_through: p.see_through.clamp(0.0, 1.0),
            surface_from_liquid: 1.0,
            half_x: self.gel.lamp.half_x(),
            half_y: self.gel.lamp.half_y(),
            half_z: self.gel.lamp.half_z(),
            depth_glow: self.gel.liquid_glow > 0.0,
            flow_glow: self.gel.flow_glow > 0.0,
            flow_clear: self.gel.flow_clear != 0.0,
            soft_edges: p.edge_soft.clamp(0.0, 1.0),
            cloud: if self.gel.fullness > 0.0 { self.gel.cloud } else { 0.0 },
            ..engine::fluid::FluidLook::default()
        };
        if self.chip {
            self.input.dt = dt;
            self.fed.push(self.input.clone());
        } else {
            let before = InkTrace::of(&self.input, &self.out, self.size, self.steps);
            self.core.step(&self.input, &mut self.out);
            self.trace_ink(before);
        }
        // The engine took the new shape, and where it moved, with this step.
        self.input.shift_x = 0.0;
        self.input.shift_y = 0.0;
        self.input.fresh = false;
        self.input.forget = false;
        self.grid = Pushes::measured(&self.out);
        self.steps += 1;
    }

    /// Diagnostic: when the dye map goes from coloured to empty in one step, logs that step and
    /// the few before it (what the engine was given and what it had), so the cause can be found.
    fn trace_ink(&mut self, mut now: InkTrace) {
        now.ink_after = ink_alpha(&self.out);
        now.cells_after = (self.out.cells_x, self.out.cells_y);
        now.kinetic = self.out.kinetic;
        let lost = now.ink_before > 20.0 && now.ink_after < 2.0;
        self.ink_trace.push_back(now);
        if self.ink_trace.len() > 12 {
            self.ink_trace.pop_front();
        }
        if lost && self.ink_lost_logged < 3 {
            self.ink_lost_logged += 1;
            let steps: Vec<String> = self.ink_trace.iter().map(|t| format!("{t:?}")).collect();
            let text =
                format!("goo: the dye went from coloured to empty in one step; last steps:\n  {}", steps.join("\n  "));
            #[cfg(windows)]
            log::warn!("{text}");
            #[cfg(not(windows))]
            eprintln!("{text}");
        }
    }

    /// The steps' input since the last call, oldest first, for the liquid on the graphics chip
    /// ([`EngineGoo::chip`]).
    pub fn take_fed(&mut self) -> Vec<FluidInput> {
        std::mem::take(&mut self.fed)
    }

    /// The graphics chip's maps, read back after its last step, as the processor's liquid would
    /// have drawn them: the field is made from them, and how the liquid moves (for the tab's
    /// push back, the sound and how often it's drawn) measured from its flow.
    pub fn read_back(&mut self, maps: ChipMaps) {
        let (cols, rows) = (maps.cols as usize, maps.rows as usize);
        let n = cols * rows;
        if cols < 3 || rows < 3 || maps.liquid.len() < n || maps.ink.len() < n || maps.height.len() < n {
            return;
        }
        let o = &mut self.out;
        o.cells_x = cols as i32 - 2;
        o.cells_y = rows as i32 - 2;
        o.reach_x = maps.reach.0;
        o.reach_y = maps.reach.1;
        o.reach = maps.reach.0.max(maps.reach.1);
        let put = |to: &mut Vec<i32>, from: &[u32]| {
            to.clear();
            to.extend(from[..n].iter().map(|&c| c as i32));
        };
        put(&mut o.liquid, &maps.liquid);
        put(&mut o.ink, &maps.ink);
        put(&mut o.height, &maps.height);
        o.liquid_drawn = true;
        o.ink_drawn = true;
        o.height_drawn = true;
        o.glints_drawn = false;
        measure(o, (self.input.pour_x, self.input.pour_y));
        self.grid = Pushes::measured(&self.out);
        self.steps += 1;
        self.make_field();
    }

    /// The liquid as the frame draws it, made anew after each step.
    pub fn field(&self) -> Arc<Field> {
        self.field.clone()
    }

    /// Makes the [`Field`] from the engine's maps: on the frame's box, its cells as big as the
    /// engine's.
    pub fn make_field(&mut self) {
        let o = &self.out;
        let r = self.radius();
        let (cx, cy) = (o.cells_x.max(1) as usize, o.cells_y.max(1) as usize);
        let stride = cx + 2;
        if self.domain.is_none() || self.steps == 0 || o.height.len() < stride * (cy + 2) {
            return;
        }
        // One engine cell, radii and DIPs.
        let h = 2.0 * o.reach_x / cx as f32;
        let cell = h * r;
        let width = ((self.size.0 / cell).ceil() as usize).max(1);
        let height = ((self.size.1 / cell).ceil() as usize).max(1);
        let grid = |x: f32, y: f32| -> (usize, usize) {
            // DIPs in the box to the engine's cell (with its walls, 0..cells + 1).
            let gx = ((x - self.size.0 / 2.0) / r + o.reach_x) / h + 0.5;
            let gy = ((y - self.size.1 / 2.0) / r + o.reach_y) / h + 0.5;
            ((gx.max(0.0) as usize).min(cx + 1), (gy.max(0.0) as usize).min(cy + 1))
        };
        let ev = 6.0 / 127.0;
        let flow = |k: usize| {
            let c = o.liquid[k] as u32;
            ((((c >> 16) & 0xFF) as f32 - 128.0) * ev, (((c >> 8) & 0xFF) as f32 - 128.0) * ev)
        };
        let mut cells = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                let (i, j) = grid((x as f32 + 0.5) * cell, (y as f32 + 0.5) * cell);
                let k = j * stride + i;
                let (colour, amount) = if o.ink_drawn {
                    let c = o.ink[k] as u32;
                    let a = ((c >> 24) & 0xFF) as f32 / 255.0;
                    let ch = |s: u32| ((c >> s) & 0xFF) as f32 / 255.0;
                    // (The chip's map holds the liquids mixed: their colours times their dye.)
                    let un = if self.chip { 1.0 / a.max(1e-3) } else { 1.0 };
                    let c3 = [ch(16) * un, ch(8) * un, ch(0) * un].map(|x| x.min(1.0));
                    if a > 0.0 { (c3, a) } else { (BODY_DYE, 0.0) }
                } else {
                    (BODY_DYE, BODY_ALPHA)
                };
                let (depth, tilt) = if o.height_drawn {
                    let c = o.height[k] as u32;
                    let b = (c & 0xFF) as f32;
                    let thick = ((b - 64.0) / 191.0).clamp(0.0, 1.0);
                    let slope = |s: u32| (((c >> s) & 0xFF) as f32 - 128.0) * 2.0 / 127.0;
                    ((thick - 0.5) / 0.8 + 1.0, (slope(16), slope(8)))
                } else {
                    (1.0, (0.0, 0.0))
                };
                let stir = if o.liquid_drawn {
                    let (u, v) = flow(k);
                    let (l, rr) = (flow(j * stride + i.saturating_sub(1)), flow(j * stride + (i + 1).min(cx + 1)));
                    let (t, b) = (flow(j.saturating_sub(1) * stride + i), flow((j + 1).min(cy + 1) * stride + i));
                    let (ux, vx) = ((rr.0 - l.0) / (2.0 * h), (rr.1 - l.1) / (2.0 * h));
                    let (uy, vy) = ((b.0 - t.0) / (2.0 * h), (b.1 - t.1) / (2.0 * h));
                    let shear = (ux * ux + vx * vx + uy * uy + vy * vy).sqrt();
                    0.75 * shear / SHEAR + 0.25 * (u * u + v * v).sqrt() / FAST
                } else {
                    0.0
                };
                cells.push(Cell { colour, amount, depth, tilt, stir });
            }
        }
        let mut flakes = Vec::with_capacity(self.core.sparkle_count());
        for k in 0..self.core.sparkle_count() {
            let sx = self.core.sparkle_x(k);
            if sx.is_nan() {
                continue;
            }
            let sy = self.core.sparkle_y(k);
            let x = (sx * r + self.size.0 / 2.0) / cell;
            let y = (sy * r + self.size.1 / 2.0) / cell;
            let turn = 0.5 + 0.5 * self.core.sparkle_phase(k).sin();
            flakes.push((x, y, (0.15 + 0.85 * turn.powi(4)) * self.physics.glint.max(0.3)));
        }
        let push = (o.core_x, o.push[5]);
        let maps = Some(Arc::new(self.maps()));
        self.field = Arc::new(Field {
            width,
            height,
            cells,
            flakes,
            step: self.steps,
            physics: self.physics,
            cell,
            half: self.half / cell,
            quick: o.top * r,
            push,
            maps,
            churn: [self.pushes.energy, self.pushes.flow_x, self.pushes.flow_y, o.curl, o.shear],
        });
    }

    /// The engine's maps as swipely's goo shader reads them.
    fn maps(&self) -> Maps {
        let o = &self.out;
        let (cx, cy) = (o.cells_x.max(1) as u32, o.cells_y.max(1) as u32);
        let (cols, rows) = (cx + 2, cy + 2);
        let n = (cols * rows) as usize;
        let take = |m: &[i32]| m[..n.min(m.len())].iter().map(|&c| c as u32).collect::<Vec<u32>>();
        let (gc, gr) = (o.glint_cols.max(0) as u32, o.glint_rows.max(0) as u32);
        let s = &*self.pushes;
        Maps {
            cols,
            rows,
            liquid: if o.liquid_drawn { take(&o.liquid) } else { Vec::new() },
            ink: if o.ink_drawn {
                o.ink[..n.min(o.ink.len())].iter().map(|&c| premultiplied(c as u32)).collect()
            } else {
                Vec::new()
            },
            height: if o.height_drawn { take(&o.height) } else { Vec::new() },
            glint_cols: gc,
            glint_rows: gr,
            glint_cell: o.glint_cell,
            glints: if o.glints_drawn {
                o.glints[..((gc * gr) as usize).min(o.glints.len())].iter().map(|&c| c as u32).collect()
            } else {
                Vec::new()
            },
            reach: (o.reach_x, o.reach_y),
            cells: (cx as f32, cy as f32),
            radius: self.radius(),
            middle: (self.size.0 / 2.0, self.size.1 / 2.0),
            look: self.input.look,
            surface: SurfaceState {
                time: s.time,
                offset: (s.offset_x, s.offset_y),
                warp: s.warp,
                zoom: s.zoom,
                clock: s.clock,
                turn: [s.m00, s.m01, s.m10, s.m11],
                waves: [s.w1x, s.w1y, s.w2x, s.w2y],
            },
            base: (BODY_DYE, BODY_ALPHA),
            gel: self.gel,
            shoal: self.shoal.clone(),
            glw: glw(&self.vals),
            chip: self.chip,
        }
    }
}

/// The graphics chip's maps, read back (each texel as the processor's argb), and how far its
/// grid reaches each way (radii): see [`EngineGoo::read_back`].
#[derive(Clone, Debug, Default)]
pub struct ChipMaps {
    pub cols: u32,
    pub rows: u32,
    pub liquid: Vec<u32>,
    pub ink: Vec<u32>,
    pub height: Vec<u32>,
    pub reach: (f32, f32),
}

/// How the liquid in `o`'s maps moves, as the processor's liquid reports it (`FluidCore`'s
/// measures): its fastest speed, its mean |curl| and strain rate, its flow on the whole, the
/// flow at the pour (`pour`, radii from the middle) and the push out and in round it. Only the
/// cells the liquid stands in (the height map's depth) count.
fn measure(o: &mut FluidOutput, pour: (f32, f32)) {
    let (nx, ny) = (o.cells_x.max(1) as usize, o.cells_y.max(1) as usize);
    let w = nx + 2;
    let h = 2.0 * o.reach_x / nx as f32;
    let ev = 6.0 / 127.0;
    let flow = |k: usize| {
        let c = o.liquid[k] as u32;
        ((((c >> 16) & 0xFF) as f32 - 128.0) * ev, (((c >> 8) & 0xFF) as f32 - 128.0) * ev)
    };
    let open = |k: usize| (o.height[k] as u32 & 0xFF) as f32 / 255.0 >= 0.1;
    let (mut top, mut curl, mut shear, mut kin) = (0f32, 0f32, 0f32, 0f32);
    let (mut sum, mut core, mut push) = ((0f32, 0f32), (0f32, 0f32, 0i32), (0f32, 0i32));
    let mut count = 0i32;
    for j in 1..=ny {
        for i in 1..=nx {
            let c = j * w + i;
            if !open(c) {
                continue;
            }
            let (u, v) = flow(c);
            let (l, r, t, b) = (flow(c - 1), flow(c + 1), flow(c - w), flow(c + w));
            let (dvx, duy) = (r.1 - l.1, b.0 - t.0);
            let (dux, dvy) = (r.0 - l.0, b.1 - t.1);
            curl += (dvx - duy).abs();
            shear += (dux - dvy).hypot(duy + dvx);
            kin += u * u + v * v;
            top = top.max(u.hypot(v));
            sum = (sum.0 + u, sum.1 + v);
            count += 1;
            let x = (i as f32 - 0.5) * h - o.reach_x - pour.0;
            let y = (j as f32 - 0.5) * h - o.reach_y - pour.1;
            let l2 = x * x + y * y;
            if l2 < 0.25 {
                core = (core.0 + u, core.1 + v, core.2 + 1);
            }
            if (0.36..=1.44).contains(&l2) {
                let il = 1.0 / l2.sqrt();
                let (ex, ey) = (x * il, y * il);
                push = (push.0 + (u * ex + v * ey) * (ex * ex - ey * ey), push.1 + 1);
            }
        }
    }
    let per = |s: f32, n: i32| if n > 0 { s / n as f32 } else { 0.0 };
    o.top = top;
    o.curl = per(curl / (2.0 * h), count);
    o.shear = per(shear / (2.0 * h), count);
    o.kinetic = per(kin, count);
    o.flow_x = per(sum.0, count);
    o.flow_y = per(sum.1, count);
    o.core_x = per(core.0, core.2);
    o.core_y = per(core.1, core.2);
    o.push[5] = per(2.0 * push.0, push.1);
}

/// An icon's ink as Ink saturation (`saturation`, 1 as it is) makes it: swipely's `InkColor.adjust`
/// at Ink brightness 100 %.
fn ink_adjust(color: i32, saturation: f32) -> i32 {
    let pct = (saturation * 100.0).round() as i32;
    if color == 0 || pct == 100 {
        return color;
    }
    let s = pct.clamp(0, 200) as f32 / 100.0;
    let ch = |sh: u32| ((color as u32 >> sh) & 0xFF) as f32;
    let (r, g, b) = (ch(16), ch(8), ch(0));
    let grey = 0.299 * r + 0.587 * g + 0.114 * b;
    let tone = |c: f32| ((c.clamp(0.0, 255.0) + 0.5) as i32).clamp(0, 255) as u32;
    ((color as u32 & 0xFF00_0000)
        | (tone(grey + (r - grey) * s) << 16)
        | (tone(grey + (g - grey) * s) << 8)
        | tone(grey + (b - grey) * s)) as i32
}

/// An argb colour premultiplied by its alpha, as Android's bitmaps hold it (Skia's rounding),
/// so the dye map is read as swipely's shader reads it.
fn premultiplied(c: u32) -> u32 {
    let a = c >> 24;
    let mul = |v: u32| {
        let x = v * a + 128;
        (x + (x >> 8)) >> 8
    };
    (a << 24) | (mul((c >> 16) & 0xFF) << 16) | (mul((c >> 8) & 0xFF) << 8) | mul(c & 0xFF)
}

/// The surface liquid's state as swipely's shader takes it (its surfM, surfK, surfD, surfW).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SurfaceState {
    pub time: f32,
    pub offset: (f32, f32),
    pub warp: f32,
    pub zoom: f32,
    pub clock: f32,
    pub turn: [f32; 4],
    pub waves: [f32; 4],
}

/// One liquid step as [`EngineGoo::trace_ink`] keeps it. Its fields are only read by printing it
/// (Debug) into the log.
#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
struct InkTrace {
    step: u64,
    dt: f32,
    cells: i32,
    most_cells: i32,
    fresh: bool,
    forget: bool,
    shift: (f32, f32),
    size: (f32, f32),
    r: f32,
    cells_before: (i32, i32),
    cells_after: (i32, i32),
    ink_before: f32,
    ink_after: f32,
    kinetic: f32,
    floor: bool,
}

impl InkTrace {
    fn of(i: &FluidInput, o: &FluidOutput, size: (f32, f32), step: u64) -> Self {
        InkTrace {
            step,
            dt: i.dt,
            cells: i.cells,
            most_cells: i.most_cells,
            fresh: i.fresh,
            forget: i.forget,
            shift: (i.shift_x, i.shift_y),
            size,
            r: i.r,
            cells_before: (o.cells_x, o.cells_y),
            ink_before: ink_alpha(o),
            floor: i.floor.is_some(),
            ..InkTrace::default()
        }
    }
}

/// The dye map's mean alpha (0 to 255) over its cells, as the engine drew it last.
fn ink_alpha(o: &FluidOutput) -> f32 {
    if !o.ink_drawn {
        return -1.0;
    }
    let n = ((o.cells_x.max(1) + 2) * (o.cells_y.max(1) + 2)) as usize;
    let n = n.min(o.ink.len());
    o.ink[..n].iter().map(|&c| ((c as u32) >> 24) as f32).sum::<f32>() / n.max(1) as f32
}

/// The engine's maps, as swipely's goo shader reads them: the flow, the dye (premultiplied) and
/// the surface, `cols` by `rows` (the grid's cells and a wall each side), each argb; the
/// sparkles' glints, `glint_cols` by `glint_rows`; an empty map isn't drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Maps {
    pub cols: u32,
    pub rows: u32,
    pub liquid: Vec<u32>,
    pub ink: Vec<u32>,
    pub height: Vec<u32>,
    pub glint_cols: u32,
    pub glint_rows: u32,
    pub glint_cell: f32,
    pub glints: Vec<u32>,
    /// How far the grid reaches each way, radii, and its cells across and down.
    pub reach: (f32, f32),
    pub cells: (f32, f32),
    /// One radius, DIPs, and the liquid's middle, DIPs from its box's top left.
    pub radius: f32,
    pub middle: (f32, f32),
    /// Its sparkles' and ink's look, as the engine had it.
    pub look: engine::fluid::FluidLook,
    pub surface: SurfaceState,
    /// The water's own dye (sRGB) and how solid it is.
    pub base: ([f32; 3], f32),
    pub gel: Gel,
    /// What lies on the liquid, for the look to draw the shallows' edge to the pixel.
    pub shoal: Option<Arc<crate::shallows::Shoal>>,
    /// The look's Liquid glow (its `glw`: 1 less Glow from depth, Glow from speed, and the base
    /// liquid's and the pours' Glow less 1).
    pub glw: [f32; 4],
    /// The liquid runs on the graphics chip: the dye map holds the liquids mixed (the look's
    /// `wdy`), and the chip's own maps are drawn.
    pub chip: bool,
}

/// How the goo is lit and what its skin and water do to the light: swipely's Goo and Lamp
/// settings, as its `GooPass.gel` and `innerGlow` take them. The defaults are Olex's, from his swipely settings of 2026-11-30
/// (build/scratch/swipely-settings-2026-11-30.json on the PC).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gel {
    pub fullness: f32,
    pub gloss: f32,
    pub reflect: f32,
    pub cloud: f32,
    pub clear_thin: f32,
    pub clear_thick: bool,
    pub skin_tight: f32,
    pub liquid_glow: f32,
    pub flow_glow: f32,
    pub flow_clear: f32,
    /// The surface pattern (0 none, 1 ripples … 7 bubbles), its strength and size.
    pub surface: i32,
    pub surface_strength: f32,
    pub surface_size: f32,
    pub lamp: engine::frame::lamp::Lamp,
    /// The Emission colour (sRGB): the skin's glow and the sparkles' own light.
    pub emission: [f32; 3],
    /// Skin glow on, and its shell.
    pub inner: bool,
    pub glow: engine::frame::glow::InnerFx,
    /// How soft the goo's edge is, DIPs (0 crisp).
    pub soft: f32,
    /// The sparkles' own gloss, reflection and glow (less than 0: the skin's).
    pub flake_gloss: f32,
    pub flake_reflect: f32,
    pub flake_glow: f32,
}

impl Default for Gel {
    fn default() -> Self {
        use engine::frame::{glow::InnerFx, lamp};
        let grey = 0x9d as f32 / 255.0;
        Gel {
            fullness: 1.0,
            gloss: 0.0,
            reflect: 1.0,
            cloud: 0.0,
            clear_thin: 3.0,
            clear_thick: false,
            skin_tight: 0.5,
            liquid_glow: 1.29,
            flow_glow: 3.0,
            flow_clear: -1.0,
            surface: 0,
            surface_strength: 0.0,
            surface_size: 1.0,
            // The lamp off and the room dark: the goo shows only its own light.
            lamp: lamp::Lamp::of(Some(false), None, Some(100), Some(359), Some(13), Some(0)),
            emission: [grey; 3],
            inner: true,
            glow: InnerFx { thickness: 0.005, strength: 0.88, clarity: 1.0, edge_focus: 3.37, ..InnerFx::default() },
            soft: 0.0,
            flake_gloss: 0.72,
            flake_reflect: 1.0,
            flake_glow: 3.0,
        }
    }
}

impl Gel {
    /// The look as the engine's Oryx profile has it (Goo lab's Look and Lamp settings), the rest
    /// as [`Gel::default`].
    pub fn profiled() -> Gel {
        match engine::link::profile("oryx-win") {
            Some(vals) if vals.len() == SETTINGS.len() => Gel::from_engine(&vals),
            _ => Gel::default(),
        }
    }

    /// The look as the engine's settings `vals` make it (Body, Skin, Light, Glow, Sparkles), the
    /// rest as [`Gel::default`].
    pub fn from_engine(vals: &[f32]) -> Gel {
        let v =
            |name: &str| engine::host::settings::SETTINGS.iter().position(|s| s.name == name).map_or(0.0, |i| vals[i]);
        let d = Gel::default();
        let pct = v("lamp").round() as i32;
        Gel {
            fullness: v("fullness"),
            reflect: v("reflect"),
            cloud: v("cloud"),
            clear_thin: v("clear_thin"),
            skin_tight: v("skin_tight"),
            // Liquid glow is the base liquid's Glow (Base liquid › Glow) since engine 0.37.0.
            liquid_glow: v("glow_liquid"),
            flow_glow: v("glow_stir"),
            flow_clear: v("flow_clear"),
            surface: v("surface").round() as i32,
            surface_strength: v("surface_strength"),
            surface_size: v("surface_size"),
            lamp: engine::frame::lamp::Lamp::of(
                Some(pct > 0),
                None,
                Some(pct),
                Some(v("lamp_direction").round() as i32),
                Some(v("lamp_height").round() as i32),
                Some(v("ambient").round() as i32),
            ),
            glow: engine::frame::glow::InnerFx {
                thickness: v("glow_thickness"),
                strength: v("glow"),
                clarity: v("glow_clarity"),
                bloom: v("bloom"),
                ..d.glow
            },
            flake_reflect: v("flake_reflect"),
            flake_glow: v("flake_glow"),
            ..d
        }
    }
}

/// The area inside `points` (shoelace), in their units squared.
fn polygon_area(points: &[(f32, f32)]) -> f32 {
    let n = points.len();
    let mut a = 0.0;
    for k in 0..n {
        let (x0, y0) = points[k];
        let (x1, y1) = points[(k + 1) % n];
        a += x0 * y1 - x1 * y0;
    }
    (a / 2.0).abs()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The frame: a rounded rectangle `w` by `h` DIPs.
    fn frame(w: f32, h: f32) -> Vec<(f32, f32)> {
        let round = h * 0.45;
        let mut p = Vec::new();
        for (cx, cy, a0) in
            [(w - round, h - round, 0.0f32), (round, h - round, 90.0), (round, round, 180.0), (w - round, round, 270.0)]
        {
            for k in 0..=6 {
                let a = (a0 + 15.0 * k as f32).to_radians();
                p.push((cx + round * a.cos(), cy + round * a.sin()));
            }
        }
        p
    }

    /// A window shaken hard while its size wobbles by a pixel (rounding) is moved, not resized: its
    /// sparkles stay spread all through it instead of being swept into one corner.
    #[test]
    fn a_shake_with_a_wobbling_size_keeps_the_sparkles_spread() {
        let spread = |g: &EngineGoo| {
            let f = g.field();
            let mut cells = std::collections::HashSet::new();
            for &(x, y, _) in f.flakes.iter() {
                cells.insert(((x / f.width.max(1) as f32 * 20.0) as i32, (y / f.height.max(1) as f32 * 4.0) as i32));
            }
            cells.len()
        };
        let mut g = EngineGoo::default();
        let pts = frame(492.0, 60.0);
        g.fit(&pts, (500.0, 300.0), 25.0);
        for _ in 0..60 {
            g.advance(1.0 / 60.0);
        }
        assert!(spread(&g) >= 76, "spread before: {}", spread(&g));
        let mut t = 0.0f32;
        for k in 0..120 {
            t += 1.0 / 60.0;
            let at = (500.0 + 400.0 * (t * 25.0).sin(), 300.0 + 200.0 * (t * 16.0).cos());
            g.fit(&frame(492.0 + (k % 2) as f32, 60.0 + ((k / 2) % 2) as f32), at, 25.0);
            g.advance(1.0 / 60.0);
        }
        assert!(spread(&g) >= 70, "spread after the shake: {}", spread(&g));
    }

    fn goo() -> EngineGoo {
        let mut g = EngineGoo::default();
        g.fit(&frame(560.0, 40.0), (100.0, 100.0), 20.0);
        g
    }

    #[test]
    fn it_fills_the_frame_and_draws_it() {
        let mut g = goo();
        g.advance(0.2);
        let f = g.field();
        assert!(f.width > 5 * f.height && f.width * f.height > 100, "{} {}", f.width, f.height);
        assert!((f.width as f32 * f.cell - 560.0).abs() <= f.cell + 0.01);
        assert!(f.flakes.len() > 500, "{}", f.flakes.len());
        assert!(f.flakes.iter().all(|&(x, y, b)| x >= -1.0
            && y >= -1.0
            && x <= f.width as f32 + 1.0
            && y <= f.height as f32 + 1.0
            && (0.0..=1.5).contains(&b)));
        assert!(f.cells.iter().all(|c| c.depth.is_finite() && c.stir.is_finite() && c.amount >= 0.0));
    }

    #[test]
    fn a_switch_pours_its_colour_where_the_tab_is_and_sloshes() {
        let mut g = goo();
        g.advance(0.1);
        let calm = g.field().quick;
        g.switch(true, (80.0, 20.0), Some([0.0, 0.8, 0.2]));
        for _ in 0..60 {
            g.advance(1.0 / 60.0);
        }
        let f = g.field();
        assert!(f.quick > calm, "{} {calm}", f.quick);
        let at = |x: f32| f.at(x / f.cell, 20.0 / f.cell);
        // Greener at the new tab than at the far end.
        assert!(at(80.0).colour[1] > at(500.0).colour[1] + 0.1, "{:?} {:?}", at(80.0), at(500.0));
        assert!(f.push.0.is_finite() && f.push.1.is_finite());
    }

    #[test]
    fn a_frame_grown_to_the_right_keeps_its_liquid_on_screen() {
        let mut g = goo();
        g.advance(0.2);
        // The left edge stays, the right goes out 100 DIPs: the box's middle moves 50 right.
        g.fit(&frame(660.0, 40.0), (100.0, 100.0), 20.0);
        let r = g.radius();
        assert!((g.input.shift_x - 50.0 / r).abs() < 1e-4 && g.input.shift_y.abs() < 1e-4);
        // It isn't felt as the window moving.
        assert_eq!(g.pushes.lag(), (0.0, 0.0));
        g.advance(1.0 / 60.0);
        assert_eq!((g.input.shift_x, g.input.shift_y), (0.0, 0.0));
        assert!(g.field().quick > 0.0);
    }

    #[test]
    fn it_times_its_steps_at_each_grid_level() {
        assert!(EngineGoo::default().step_costs().is_empty());
        let costs = goo().step_costs();
        let levels: Vec<i32> = costs.iter().map(|c| c.0).collect();
        assert_eq!(levels, engine::governor::CELLS);
        assert!(costs.iter().all(|c| c.1 > 0.0 && c.1.is_finite()), "{costs:?}");
        // The finest grid costs more than the coarsest.
        assert!(costs[3].1 > costs[0].1, "{costs:?}");
    }

    #[test]
    fn idle_it_keeps_moving() {
        let mut g = goo();
        for _ in 0..600 {
            g.advance(1.0 / 60.0);
        }
        let mut least = f32::MAX;
        for _ in 0..600 {
            g.advance(1.0 / 60.0);
            least = least.min(g.field().quick);
        }
        assert!(least > 1.0, "{least}");
    }

    #[test]
    fn a_window_moving_in_steps_is_felt_smoothly_and_a_jump_isnt() {
        let mut g = goo();
        g.advance(0.2);
        // Dragged right 300 DIPs a second, in 20 DIP steps every 4 liquid steps.
        let mut x = 100.0;
        let mut speeds = vec![];
        for s in 0..60 {
            if s % 4 == 0 {
                x += 20.0;
                g.fit(&frame(560.0, 40.0), (x, 100.0), 20.0);
            }
            g.advance(1.0 / 60.0);
            speeds.push(g.input.body_vx / g.physics.carry);
        }
        // It never feels the liquid going back the other way, and it settles on the drag's speed.
        assert!(speeds.iter().all(|&v| v > -1.0), "{speeds:?}");
        let late = &speeds[40..];
        assert!(late.iter().all(|&v| (v - 300.0).abs() < 150.0), "{late:?}");
        // Onto another screen: not felt.
        let before = g.input.body_vx;
        g.fit(&frame(560.0, 40.0), (x + 3000.0, 100.0), 20.0);
        assert!(g.pushes.lag().0.abs() < 40.0);
        assert!(before.is_finite());
    }

    #[test]
    fn typing_and_moving_stir_it_and_it_calms() {
        let mut g = goo();
        g.advance(0.5);
        g.typed((300.0, 25.0), true);
        g.fit(&frame(560.0, 40.0), (140.0, 100.0), 20.0);
        g.advance(1.0 / 60.0);
        g.fit(&frame(560.0, 40.0), (140.0, 100.0), 20.0);
        for _ in 0..10 {
            g.advance(1.0 / 60.0);
        }
        let stirred = g.field().quick;
        assert!(stirred > 0.0);
        for _ in 0..600 {
            g.advance(1.0 / 60.0);
        }
        assert!(g.field().quick < stirred, "{} {stirred}", g.field().quick);
    }

    #[test]
    fn opening_bursts_the_still_liquid_into_swirls() {
        let mut g = goo();
        for _ in 0..300 {
            g.advance(1.0 / 60.0);
        }
        let still = g.field().quick;
        g.burst();
        for _ in 0..6 {
            g.advance(1.0 / 60.0);
        }
        assert!(g.field().quick > 5.0 * still.max(0.5), "{still} {}", g.field().quick);
    }

    #[test]
    fn a_drag_piles_the_liquid_against_the_back_wall() {
        let mut g = goo();
        g.physics.move_swirls = 0.0;
        for _ in 0..120 {
            g.advance(1.0 / 60.0);
        }
        // Dragged right, speeding up.
        let mut x = 100.0;
        for s in 0..12 {
            x += 4.0 * s as f32;
            g.fit(&frame(560.0, 40.0), (x, 100.0), 20.0);
            g.advance(1.0 / 60.0);
        }
        let f = g.field();
        let third = |a: usize, b: usize| {
            let mut d = 0.0;
            for y in 0..f.height {
                for x in a..b {
                    d += f.cells[y * f.width + x].depth;
                }
            }
            d / ((b - a) * f.height) as f32
        };
        let (left, right) = (third(0, f.width / 3), third(2 * f.width / 3, f.width));
        assert!(left > right + 0.05, "{left} {right}");
    }

    #[test]
    fn on_the_graphics_chip_a_switch_pours_the_base_liquid_in_the_tabs_colour() {
        // 2026-12-15: Oryx on engine 0.38 showed no ink: the chip's liquids are the base liquid
        // and buckets, and Oryx gave neither, so its pours were clear water. Its steps now carry
        // the base liquid as Goo lab's Oryx settings make it, its pours in the tab's colour.
        let mut g = goo();
        g.chip = true;
        g.switch(true, (80.0, 20.0), Some([0.0, 0.8, 0.2]));
        g.advance(1.0 / 60.0);
        let fed = g.take_fed();
        let i = fed.last().expect("a step for the chip");
        let base = base_liquid(&engine_settings());
        assert!(i.base.dye > 0.3 && i.base == base, "{:?}", i.base);
        assert_eq!(i.pour_from, 0);
        assert_eq!((i.ink_color as u32) >> 24, 0xFF, "the pour is the tab's colour, solid");
        // Its maps read back make the field the frame draws.
        let (cols, rows) = (12u32, 6u32);
        let n = (cols * rows) as usize;
        g.read_back(ChipMaps {
            cols,
            rows,
            liquid: vec![0xFF80_8000; n],
            ink: vec![0x7500_CC33; n],
            height: vec![0xFF80_80C0; n],
            reach: (6.0, 3.0),
        });
        let f = g.field();
        assert!(f.maps.as_ref().is_some_and(|m| m.chip), "the field's maps say they're the chip's");
        assert!(f.cells.iter().all(|c| (c.amount - 0x75 as f32 / 255.0).abs() < 1e-3));
    }

    #[test]
    fn the_engines_oryx_profile_is_oryxs_look_and_liquid() {
        assert_eq!(Gel::profiled(), Gel::default());
        // All but the grid, which is now Feature size over Detail (as Goo lab's).
        let vals = engine_settings();
        assert_eq!(Physics::profiled(), Physics { detail: grid_cells(&vals) as f32, ..Physics::default() });
    }

    #[test]
    fn the_grid_is_feature_size_over_detail_as_in_goo_lab() {
        let mut vals = engine_settings();
        vals[S::FEATURE as usize] = 14.0;
        vals[S::DETAIL as usize] = 1.82;
        // 14 / 1.82 cells a ripple, across the dot's 5.2 ripples.
        assert_eq!(grid_cells(&vals), 40);
        vals[S::DETAIL as usize] = 0.91;
        assert_eq!(grid_cells(&vals), 80, "half the px a cell, twice the cells");
        vals[S::DETAIL as usize] = 8.0;
        assert_eq!(grid_cells(&vals), 16, "held at 3.1 cells a ripple");
        let p = Physics::from_engine(&vals);
        assert_eq!((p.ripple, p.detail), (14.0, 16.0));
    }

    #[test]
    fn engine_settings_saved_in_oryx_reach_its_liquid() {
        let mut config = crate::config::Config::default();
        config.set_engine("detail", 0.91);
        config.set_engine("feature", 20.0);
        config.set_engine("nu", 1e9);
        let vals = config.engine_vals();
        assert_eq!(vals[S::DETAIL as usize], 0.91);
        assert_eq!(vals[S::NU as usize], SETTINGS[S::NU as usize].max, "held to its range");
        let p = config.goo_physics();
        assert_eq!(p.ripple, 20.0);
        assert_eq!(p.detail, grid_cells(&vals) as f32);
        let mut g = EngineGoo { chip: true, ..EngineGoo::default() };
        g.set_engine(&vals);
        assert_eq!(g.vals, vals);
        config.reset_goo();
        assert_eq!(config.engine_vals(), engine_settings());
    }

    #[test]
    fn a_taller_frame_keeps_its_liquid() {
        let mut g = goo();
        g.switch(true, (80.0, 20.0), Some([0.0, 0.8, 0.2]));
        for _ in 0..30 {
            g.advance(1.0 / 60.0);
        }
        g.fit(&frame(560.0, 80.0), (100.0, 60.0), 20.0);
        g.advance(1.0 / 60.0);
        let f = g.field();
        assert!((f.height as f32 * f.cell - 80.0).abs() <= f.cell + 0.01);
        assert!(f.cells.iter().all(|c| c.depth.is_finite()));
    }
}
