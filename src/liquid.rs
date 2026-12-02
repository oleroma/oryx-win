//! The liquid in the chosen tab's frame on the shared engine (`engine::fluid`, swipely's goo dot's
//! liquid, bit for bit with swipely's Kotlin; `engine::slosh`, its surface liquid;
//! `engine::material`, its physics), filling the frame's own outline (`engine::fluid::Domain`).
//! This module only turns oryx-win's events and settings into the engine's inputs, and the
//! engine's maps into the [`Field`] the frame draws. One radius of swipely's dot is Ripple size.

use crate::goo::{BODY_DYE, Cell, Field, Physics};
use engine::blocks::shape::Shape;
use engine::fluid::{Domain, FluidInput, FluidOutput, Marks, Placed};
use engine::link::{Fluid, LinkedSlosh};
use engine::material::LiquidPhysics;
use engine::slosh::Grid;
use std::sync::Arc;

/// How solid the water's own dye is (as the old liquid's `BODY_ALPHA`).
const BODY_ALPHA: f32 = 0.46;
/// A switch throws the liquid as swipely's dot throws its liquid on a snap: an acceleration of
/// this many radii a second squared along the row, then a smaller one back as the tab lands.
const KICK: f32 = 600.0;
const LAND: f32 = 0.6;
/// A typed character pushes the liquid at the caret this fast, radii a second, for this long
/// (seconds, whatever the Liquid rate): a short jet that rolls up into a pair of swirls. Fast typing
/// keeps at most two characters' pushes waiting, so it never runs on after the typing stops.
const TYPE_PUSH: f32 = 60.0;
const TYPE_TIME: f32 = 1.0 / 30.0;

/// How hard opening the launcher stirs the liquid: one burst of random swirls (a hard jolt is 1).
const OPEN_BURST: f32 = 0.6;
/// How fast and how much the stir an answer being written keeps up adds to the drift.
const STIR_DRIFT: f32 = 2.0;
/// The liquid feels the box's motion where it's shown, critically damped at this rate (radians a
/// second, as the old liquid's `FEEL`): a window moves in steps, and the liquid feels the smooth
/// motion through them, lagging as a drag starts and running on as it stops. A move farther than
/// `JUMP` DIPs at once (another screen) isn't felt.
const FEEL: f32 = 30.0;
const JUMP: f32 = 1500.0;
/// The outline's distance is sampled every this many radii.
const SHAPE_STEP: f32 = 0.05;
/// The most steps it catches up at once (a longer gap jumps).
const MOST_STEPS: usize = 4;
/// How fast the liquid moves at the walls and in the middle at most, for drawing (as the old
/// liquid's `FAST` and `SHEAR`).
const FAST: f32 = 3.0;
const SHEAR: f32 = 20.0;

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
    slosh: LinkedSlosh,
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
    /// How far the box is shown from where the liquid feels it (DIPs), and the felt place's
    /// velocity (DIPs a second).
    moved: (f32, f32),
    vel: (f32, f32),
    /// Accelerations still to give the liquid (radii a second squared), one a step.
    kicks: Vec<(f32, f32)>,
    /// A typed character's push still to give: where (DIPs in the box) and which way.
    pushes: Vec<((f32, f32), bool)>,
    switches: i64,
    stirred: f32,
    /// A burst of random swirls still to give ([`EngineGoo::burst`]).
    burst: bool,
    pub steps: u64,
    pub left: f32,
    field: Arc<Field>,
}

impl Default for EngineGoo {
    fn default() -> Self {
        EngineGoo {
            core: Fluid::new(),
            ink_trace: std::collections::VecDeque::new(),
            ink_lost_logged: 0,
            input: FluidInput { fresh: true, ..FluidInput::default() },
            out: FluidOutput::default(),
            slosh: LinkedSlosh::new(11),
            grid: Grid::default(),
            physics: Physics::default(),
            gel: Gel::default(),
            shape: Vec::new(),
            size: (0.0, 0.0),
            at: None,
            half: 1.0,
            domain: None,
            marks: Vec::new(),
            floor: None,
            shoal: None,
            moved: (0.0, 0.0),
            vel: (0.0, 0.0),
            kicks: Vec::new(),
            pushes: Vec::new(),
            switches: 0,
            stirred: 0.0,
            burst: false,
            steps: 0,
            left: 0.0,
            field: Arc::new(Field::default()),
        }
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
                self.moved.0 += d.0;
                self.moved.1 += d.1;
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
        let steps = self.steps_for(TYPE_TIME);
        let most = 2 * steps;
        if self.pushes.len() + steps > most {
            self.pushes.drain(..(self.pushes.len() + steps - most).min(self.pushes.len()));
        }
        for _ in 0..steps {
            self.pushes.push((at, added));
        }
    }

    /// The launcher opened: one burst of random swirls all through the liquid.
    pub fn burst(&mut self) {
        self.burst = true;
    }

    /// The tab switched `forward` or back to the pill at `at` (DIPs in the box), whose icon's
    /// colour `colour` pours in as ink there.
    pub fn switch(&mut self, forward: bool, at: (f32, f32), colour: Option<[f32; 3]>) {
        self.switches += 1;
        let r = self.radius();
        self.input.pour_x = (at.0 - self.size.0 / 2.0) / r;
        self.input.pour_y = (at.1 - self.size.1 / 2.0) / r;
        let sat = self.physics.ink_saturation;
        self.input.ink_color = colour.map_or(0, |c| ink_adjust(argb(c, 1.0), sat));
        let way = if forward { 1.0 } else { -1.0 };
        let k = KICK * self.physics.shake;
        self.kicks.extend([(way * k, 0.0), (0.0, 0.0), (0.0, 0.0), (-way * k * LAND, 0.0)]);
    }

    /// How many of the liquid's steps (at Liquid rate) make `secs` seconds, at least one.
    fn steps_for(&self, secs: f32) -> usize {
        (secs * self.physics.rate.clamp(15.0, 480.0)).round().max(1.0) as usize
    }

    /// Something keeps it stirred (an answer being written): `level` 0..1.
    pub fn keep_stirred(&mut self, level: f32) {
        self.stirred = self.stirred.max(level.clamp(0.0, 1.0));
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
        motion.drift += STIR_DRIFT * self.stirred;
        self.stirred = 0.0;
        // The box's own motion as felt: its felt place follows where it's shown, critically
        // damped, and the liquid feels that place's velocity and acceleration.
        // In short enough sub-steps to stay stable at a slow Liquid rate; the liquid feels
        // their mean acceleration.
        let n = (dt * FEEL / 0.25).ceil().max(1.0) as usize;
        let h = dt / n as f32;
        let v0 = self.vel;
        for _ in 0..n {
            let pull = self.moved;
            let accel =
                (FEEL * FEEL * pull.0 - 2.0 * FEEL * self.vel.0, FEEL * FEEL * pull.1 - 2.0 * FEEL * self.vel.1);
            self.vel = (self.vel.0 + accel.0 * h, self.vel.1 + accel.1 * h);
            self.moved = (pull.0 - self.vel.0 * h, pull.1 - self.vel.1 * h);
        }
        let vel = (self.vel.0 * p.carry, self.vel.1 * p.carry);
        let acc = ((self.vel.0 - v0.0) / dt, (self.vel.1 - v0.1) / dt);
        let i = &mut self.input;
        i.tick_n = 0;
        let mut tick = |ax: f32, ay: f32| {
            if i.tick_n < FluidInput::TICKS && (ax != 0.0 || ay != 0.0) {
                i.tick_ax[i.tick_n] = ax;
                i.tick_ay[i.tick_n] = ay;
                i.tick_n += 1;
            }
        };
        // The engine's ticks are the box speeding up for a 60th of a second each (as swipely's
        // dot's are); this step's is that much of it.
        let share = dt * 60.0;
        tick(acc.0 * share, acc.1 * share);
        // A switch's kick is a tick of its own; it always swirls the liquid, as it did before
        // sloshing (Switch shake).
        let mut kicked = false;
        if !self.kicks.is_empty() {
            let (kx, ky) = self.kicks.remove(0);
            kicked = kx != 0.0 || ky != 0.0;
            tick(kx * r, ky * r);
        }
        // The slosh: the box's motion, a surface `2 r` big, and what the grid measured.
        let size = 2.0 * r;
        self.slosh.step(
            &motion,
            vel.0 / size,
            vel.1 / size,
            0.0,
            0.0,
            self.switches,
            dt * 1000.0,
            true,
            Some(&self.grid),
            0.0,
            0.0,
        );
        let i = &mut self.input;
        i.drift_x = self.slosh.drift_x;
        i.drift_y = self.slosh.drift_y;
        i.drift_way = self.slosh.drift_way;
        i.domain = Some(domain.clone());
        i.r = r;
        i.cx = self.size.0 / 2.0;
        i.cy = self.size.1 / 2.0;
        i.dt = dt;
        i.cells = p.detail.round() as i32;
        // Full detail up to an area in DIPs: as many of the engine's cells as fit in it.
        let cell = r * 2.0 * 2.6 / p.detail.max(1.0);
        i.most_cells = ((p.full_detail / cell).powi(2).round() as i32).max(16);
        i.body_vx = vel.0;
        i.body_vy = vel.1;
        i.want_push = true;
        i.base_color = argb(BODY_DYE, BODY_ALPHA);
        i.sparkles = 1.0;
        // Moving the box: real sloshing as strong as Slosh when moved asks (the engine takes up to
        // 3, harder and with more room before it eases off), and the random swirls as much as
        // Swirls when moved asks.
        i.move_slosh = p.carry.clamp(0.0, 3.0);
        i.move_swirls = if kicked { p.move_swirls.max(1.0) } else { p.move_swirls.max(0.0) };
        i.swirl_burst = if std::mem::take(&mut self.burst) { OPEN_BURST } else { 0.0 };
        // Shallows: the water under the letters and the tab's icon and label held thin.
        i.marks = self.floor.clone();
        i.shallow = p.shallow.clamp(0.0, 1.0);
        i.shallow_drag = p.shallow_drag.clamp(0.0, 1.0);
        i.shallow_soft = p.shallow_soft.clamp(0.0, 1.0);
        i.shallow_rise = p.shallow_rise.clamp(0.0, 2.0);
        // A typed character: a push at the caret, as a finger's.
        i.finger_x = f32::NAN;
        i.finger_y = f32::NAN;
        if !self.pushes.is_empty() {
            let ((x, y), added) = self.pushes.remove(0);
            let way = if added { 1.0 } else { -1.0 };
            i.finger_x = x;
            i.finger_y = y;
            i.finger_vx = way * TYPE_PUSH * p.typing * r * 0.6 + vel.0;
            i.finger_vy = -way * TYPE_PUSH * p.typing * r * 0.8 + vel.1;
        }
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
        let before = InkTrace::of(&self.input, &self.out, self.size, self.steps);
        self.core.step(&self.input, &mut self.out);
        self.trace_ink(before);
        // The engine took the new shape, and where it moved, with this step.
        self.input.shift_x = 0.0;
        self.input.shift_y = 0.0;
        self.input.fresh = false;
        self.input.forget = false;
        let o = &self.out;
        self.grid = Grid {
            on: true,
            flow_x: o.core_x / size,
            flow_y: o.core_y / size,
            spin: o.swirl,
            kinetic: o.kinetic / (size * size),
        };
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
                    if a > 0.0 { ([ch(16), ch(8), ch(0)], a) } else { (BODY_DYE, 0.0) }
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
            churn: [self.slosh.energy, self.slosh.flow_x, self.slosh.flow_y, o.curl, o.shear],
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
        let s = &self.slosh;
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
        }
    }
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
        assert_eq!(g.moved, (0.0, 0.0));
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
            speeds.push(g.vel.0);
        }
        // It never feels the liquid going back the other way, and it settles on the drag's speed.
        assert!(speeds.iter().all(|&v| v > -1.0), "{speeds:?}");
        let late = &speeds[40..];
        assert!(late.iter().all(|&v| (v - 300.0).abs() < 150.0), "{late:?}");
        // Onto another screen: not felt.
        let before = g.vel;
        g.fit(&frame(560.0, 40.0), (x + 3000.0, 100.0), 20.0);
        assert!(g.moved.0.abs() < 40.0);
        assert!(before.0.is_finite());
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
