//! The goo dot's liquid: a real 2D fluid inside the dot, with its sparkles, ink, depth and maps.
//!
//! Port of swipely `menu/FluidSim.kt` (`FluidLook`, `FluidInput`, `FluidOutput`, `FluidCore`). Same
//! `f32` maths, order of operations and random numbers (`java.util.Random(7)`), so it gives swipely's
//! numbers (`engine/spec/fluid`). See swipely's comments for what each part does; they are kept short here.

#![allow(
    clippy::too_many_arguments,
    clippy::needless_range_loop,
    clippy::neg_cmp_op_on_partial_ord,
    // swipely's own literals (1.4142f, 3.14159f ...), kept so the numbers stay bit for bit.
    clippy::approx_constant,
    clippy::manual_range_contains
)]

use crate::blocks::field::{Depth, Ink, Liquid, Sparkles};
pub use crate::blocks::grid::Domain;
use crate::blocks::grid::{self, sample, Grid};
use crate::blocks::look::{picture, readings};
use crate::blocks::push::drift::Drift;
use crate::blocks::push::rim;
pub use crate::blocks::push::shallows::{self, Floor, Marks, Placed, Shallows};
use crate::blocks::push::{
    calm, carry, grip, pile, sparkle, splat, squeeze, swirl_keeper, tiles, walls,
};
use crate::blocks::shape::{self as dot_shape, DotShape};
use crate::jm::{self, coerce, coerce_i, JRandom};

const PI_F: f32 = std::f64::consts::PI as f32;

/// How the liquid moves ([swipely `SurfaceMotion`]): the parts the liquid reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceMotion {
    pub slosh: f32,
    pub settle_ms: f32,
    pub curve: f32,
    pub inertia_ms: f32,
    pub drift: f32,
    pub turbulence: f32,
    pub finer: f32,
    pub drive: f32,
    pub squash: f32,
}

impl Default for SurfaceMotion {
    fn default() -> Self {
        Self {
            slosh: 0.0,
            settle_ms: 3000.0,
            curve: 0.6,
            inertia_ms: 700.0,
            drift: 1.0,
            turbulence: 0.6,
            finer: 0.4,
            drive: 0.8,
            squash: 0.0,
        }
    }
}

impl SurfaceMotion {
    pub const CALM_CURVE: f32 = 8.0;
    pub const CALM_FLOOR: f32 = 0.15;

    pub fn calm_s(&self) -> f32 {
        jm::max(self.settle_ms, 50.0) / 1000.0
    }

    /// The liquid's one damping law: the rate its motion dies off at while stirred `stir` hard.
    pub fn calm_rate(&self, stir: f32) -> f32 {
        jm::max(1.0 + Self::CALM_CURVE * self.curve * stir, Self::CALM_FLOOR) / self.calm_s()
    }
}

/// Sparkles' and ink's look ([swipely `FluidLook`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FluidLook {
    pub density: f32,
    pub brightness: f32,
    pub size: f32,
    pub twinkle: f32,
    pub motion: SurfaceMotion,
    pub ink: f32,
    pub ink_pour: f32,
    pub ink_diffusion: f32,
    pub flake_gloss: f32,
    pub flake_reflect: f32,
    pub flake_glow: f32,
    pub half_x: f32,
    pub half_y: f32,
    pub half_z: f32,
    pub pearl: f32,
    pub surface_from_liquid: f32,
    pub compress: f32,
    pub see_through: f32,
    pub depth_glow: bool,
    pub flow_glow: bool,
    pub flow_clear: bool,
    pub cloud: f32,
    /// How softly what the shader is handed eases into its limits, 0..1 (`jm::soft_limit`): the
    /// flow's speed, the surface's dimples and tilt, and the liquid's depth. 0 cuts each off (the
    /// dot's look, its reference traces): fast swirls pressed against a limit show flat patches
    /// with hard edges. 1 bends them in from half the limit, so fast swirls stay smooth.
    pub soft_edges: f32,
}

impl Default for FluidLook {
    fn default() -> Self {
        Self {
            density: 1.0,
            brightness: 0.7,
            size: 1.0,
            twinkle: 0.6,
            motion: SurfaceMotion::default(),
            ink: 0.0,
            ink_pour: 0.5,
            ink_diffusion: 0.3,
            flake_gloss: -1.0,
            flake_reflect: -1.0,
            flake_glow: -1.0,
            half_x: -0.24716,
            half_y: -0.32954,
            half_z: 0.91122,
            pearl: 0.0,
            surface_from_liquid: 0.0,
            compress: 0.0,
            see_through: 0.0,
            depth_glow: false,
            flow_glow: false,
            flow_clear: false,
            cloud: 0.0,
            soft_edges: 0.0,
        }
    }
}

impl FluidLook {
    /// Whether any effect reads the flow and dye maps.
    pub fn reads(&self) -> bool {
        self.ink > 0.0 || self.pearl > 0.0
    }
}

/// What one step reads ([swipely `FluidInput`]).
#[derive(Clone, Debug)]
pub struct FluidInput {
    pub cx: f32,
    pub cy: f32,
    pub r: f32,
    pub shape: i32,
    pub squash: f32,
    pub angle: f32,
    pub look: FluidLook,
    pub parts: [f32; FluidCore::PARTS * 6],
    pub part_n: usize,
    pub base_color: i32,
    pub ink_color: i32,
    pub sparkles: f32,
    pub finger_x: f32,
    pub finger_y: f32,
    pub finger_vx: f32,
    pub finger_vy: f32,
    pub body_vx: f32,
    pub body_vy: f32,
    pub tick_ax: [f32; FluidInput::TICKS],
    pub tick_ay: [f32; FluidInput::TICKS],
    pub tick_n: usize,
    /// The surface liquid's drift ([swipely `Slosh.driftX`, `driftY`, `driftWay`]).
    pub drift_x: f32,
    pub drift_y: f32,
    pub drift_way: f32,
    /// The icon mask ([`FluidCore::MASK_N`] square), for an icon-shaped dot.
    pub region: Option<std::sync::Arc<Vec<bool>>>,
    pub dt: f32,
    pub slow: f32,
    pub cells: i32,
    pub fresh: bool,
    pub forget: bool,
    pub rim: [f32; 4],
    pub want_push: bool,
    /// The shape the liquid fills instead of the dot (`None`: the dot, as swipely's).
    pub domain: Option<std::sync::Arc<Domain>>,
    /// Where ink pours in and the flow is read for the body's push and the core (radii from the
    /// middle; the dot's middle in swipely).
    pub pour_x: f32,
    pub pour_y: f32,
    /// When the shape changes: where the new shape's middle is in the old one's (radii). A shape
    /// that grows or shrinks on one side keeps its liquid where it was, and its walls that moved
    /// push the liquid by them in or draw it out after them.
    pub shift_x: f32,
    pub shift_y: f32,
    /// The most cells a [`Domain`]'s grid has: up to this many its cells are as fine as `cells`
    /// makes the dot's, a bigger shape gets coarser ones (oryx-win's Most cells).
    pub most_cells: i32,
    /// How a [`Domain`]'s liquid feels its box speed up and slow down (`tick_ax`, `tick_ay`), each
    /// 0 none and 1 all. `move_swirls`: every dot-sized tile of it gets the dot's own push and
    /// random eddies (`tiles`): swirls everywhere that rush the same way. `move_slosh`: real
    /// sloshing. The liquid is pushed back against the box's speeding up, all of it alike, as the
    /// water in a carried tray is: its walls stop it, so it piles up against the back wall (with
    /// Compressibility) and rolls back as a wave, and swirls start where it shears past the walls.
    pub move_swirls: f32,
    pub move_slosh: f32,
    /// One burst of [`FluidInput::move_swirls`]' random eddies this step, all through a
    /// [`Domain`]'s liquid, toward a random way, this strong (1 as a hard jolt of the box); 0 none.
    pub swirl_burst: f32,
    /// What lies on a [`Domain`]'s liquid (letters, icons, labels: [`Floor`]); `None` nothing.
    /// The floor rises under it so the water there is `shallow` deep (1 its usual depth, off; 0
    /// as thin as it gets), the water it lifts piling round it. `shallow_drag` 0..1: how hard thin
    /// water rubs on the floor; `shallow_soft` 0..1: how blurred the shallows' edges are;
    /// `shallow_rise`: seconds the floor takes to rise. Needs `look.compress` above 0.
    pub floor: Option<std::sync::Arc<Floor>>,
    /// What lies on the liquid as shapes (a fast SDF: exact edges at any grid size), with or in
    /// place of `floor`.
    pub marks: Option<std::sync::Arc<Marks>>,
    pub shallow: f32,
    pub shallow_drag: f32,
    pub shallow_soft: f32,
    pub shallow_rise: f32,
}

impl Default for FluidInput {
    fn default() -> Self {
        Self {
            cx: 0.0,
            cy: 0.0,
            r: 0.0,
            shape: 0,
            squash: 0.0,
            angle: 0.0,
            look: FluidLook::default(),
            parts: [0.0; FluidCore::PARTS * 6],
            part_n: 0,
            base_color: 0,
            ink_color: 0,
            sparkles: 1.0,
            finger_x: f32::NAN,
            finger_y: f32::NAN,
            finger_vx: 0.0,
            finger_vy: 0.0,
            body_vx: 0.0,
            body_vy: 0.0,
            tick_ax: [0.0; Self::TICKS],
            tick_ay: [0.0; Self::TICKS],
            tick_n: 0,
            drift_x: 0.0,
            drift_y: 0.0,
            drift_way: 0.0,
            region: None,
            dt: 1.0 / 60.0,
            slow: 1.0,
            cells: FluidCore::CELLS as i32,
            fresh: false,
            forget: false,
            rim: [0.0; 4],
            want_push: false,
            domain: None,
            pour_x: 0.0,
            pour_y: 0.0,
            shift_x: 0.0,
            shift_y: 0.0,
            most_cells: 40_000,
            move_swirls: 1.0,
            move_slosh: 0.0,
            swirl_burst: 0.0,
            floor: None,
            marks: None,
            shallow: 1.0,
            shallow_drag: 0.5,
            shallow_soft: 0.3,
            shallow_rise: 0.15,
        }
    }
}

impl FluidInput {
    pub const TICKS: usize = 8;
}

/// What one step draws ([swipely `FluidOutput`]).
#[derive(Clone, Debug)]
pub struct FluidOutput {
    pub glints: Vec<i32>,
    pub height: Vec<i32>,
    pub liquid: Vec<i32>,
    pub ink: Vec<i32>,
    pub ink_unrest: f32,
    pub glints_drawn: bool,
    pub height_drawn: bool,
    pub liquid_drawn: bool,
    pub ink_drawn: bool,
    pub reach: f32,
    pub cells: i32,
    pub top: f32,
    pub swirl: f32,
    pub flow_x: f32,
    pub flow_y: f32,
    pub core_x: f32,
    pub core_y: f32,
    pub kinetic: f32,
    pub curl: f32,
    pub shear: f32,
    pub glint_ev: [f32; FluidCore::GLINT_EV * 2],
    pub glint_n: usize,
    pub wall_ev: [f32; FluidCore::GLINT_EV * 2],
    pub wall_n: usize,
    pub push: [f32; 6],
    /// The maps' cells across and down (both `cells` for the dot; rows are `cells_x + 2` long),
    /// and the glints' (rows `glint_cols` long, `glint_cell` radii a cell).
    pub cells_x: i32,
    pub cells_y: i32,
    pub glint_cols: i32,
    pub glint_rows: i32,
    pub glint_cell: f32,
    /// How far the grid reaches each way, radii.
    pub reach_x: f32,
    pub reach_y: f32,
}

impl Default for FluidOutput {
    fn default() -> Self {
        let mw = FluidCore::MAX_W * FluidCore::MAX_W;
        Self {
            glints: vec![0; FluidCore::G * FluidCore::G],
            height: vec![0; mw],
            liquid: vec![0; mw],
            ink: vec![0; mw],
            ink_unrest: 0.0,
            glints_drawn: false,
            height_drawn: false,
            liquid_drawn: false,
            ink_drawn: false,
            reach: FluidCore::MIN_R,
            cells: FluidCore::CELLS as i32,
            top: 0.0,
            swirl: 0.0,
            flow_x: 0.0,
            flow_y: 0.0,
            core_x: 0.0,
            core_y: 0.0,
            kinetic: 0.0,
            curl: 0.0,
            shear: 0.0,
            glint_ev: [0.0; FluidCore::GLINT_EV * 2],
            glint_n: 0,
            wall_ev: [0.0; FluidCore::GLINT_EV * 2],
            wall_n: 0,
            push: [0.0; 6],
            cells_x: FluidCore::CELLS as i32,
            cells_y: FluidCore::CELLS as i32,
            glint_cols: FluidCore::G as i32,
            glint_rows: FluidCore::G as i32,
            glint_cell: 2.0 * FluidCore::MIN_R / FluidCore::G as f32,
            reach_x: FluidCore::MIN_R,
            reach_y: FluidCore::MIN_R,
        }
    }
}

/// `java.lang.Float` from an argb colour's channel.
#[inline]
fn ch(color: i32, shift: u32) -> i32 {
    ((color as u32 >> shift) & 0xFF) as i32
}

#[inline]
fn argb(a: i32, r: i32, g: i32, b: i32) -> i32 {
    (((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32) as i32
}

/// The liquid itself ([swipely `FluidCore`]): one [`step`](Self::step) at a time.
#[derive(Clone, Debug)]
pub struct FluidCore {
    /// The cells over the dot or the shape, and which of them are walls.
    g: Grid,
    /// The shape the liquid fills, when it isn't the dot ([`FluidInput::domain`]), its open
    /// area (radii²), and where ink pours and the flow is read.
    domain: Option<std::sync::Arc<Domain>>,
    most: i32,
    area: f32,
    pour_x: f32,
    pour_y: f32,
    /// The glints' grid: columns, rows, cell (radii).
    gcols: usize,
    grows: usize,
    gcell: f32,
    sweeps: usize,
    omega: f32,
    resized: bool,
    region: Option<std::sync::Arc<Vec<bool>>>,
    prev_rim: [f32; 4],
    rim_rate: [f32; 4],
    rim_known: bool,
    random: JRandom,
    tmp: Vec<f32>,
    sparkle_share: f32,
    last_vx: f32,
    last_vy: f32,
    time: f32,
    /// Seconds since the shape last changed (how fast its walls moved).
    since_fit: f32,
    calm_loss: f32,
    drift: Drift,
    flow_acc: f32,
    top_now: f32,
    crowd_mean: f32,
    shed: Vec<f32>,
    count: Vec<f32>,
    next: [isize; 4],
    liquid: Liquid,
    depth: Depth,
    ink: Ink,
    sparkles: Sparkles,
    dot: DotShape,
    shallows: Shallows,
}

impl Default for FluidCore {
    fn default() -> Self {
        Self::new()
    }
}

impl FluidCore {
    pub const CELLS: usize = grid::CELLS;
    pub const MIN_N: usize = 16;
    pub const MAX_N: usize = 80;
    pub const MAX_W: usize = Self::MAX_N + 2;
    pub const PARTS: usize = dot_shape::PARTS;
    pub const WALL: f32 = 1.0;
    /// How hard a shape's wall moving in (or out) pushes the liquid by it: radii a second for
    /// each radius it moved (oryx-win's own liquid's `WALL_PUSH`).
    pub const WALL_PUSH: f32 = 12.0;
    /// How much of its box's acceleration a [`Domain`]'s sloshing liquid feels, and the most it
    /// feels (radii a second squared) however hard the box is thrown.
    pub const SLOSH_GAIN: f32 = 0.5;
    pub const SLOSH_MOST: f32 = 300.0;
    /// The fastest a [`Domain`]'s sloshing runs its liquid against its walls, radii a second (the
    /// flow map holds up to `VEL`).
    pub const SLOSH_RUN: f32 = 5.0;
    /// The most `move_slosh` takes: past 1 it scales the gain, the most and the run alike.
    pub const SLOSH_MOST_AMOUNT: f32 = 3.0;
    pub const MIN_R: f32 = 2.6;
    /// The dot's own cell spacing at rest (radii): what the look's gradients are read over on any grid.
    pub const H_REF: f32 = 2.0 * Self::MIN_R / Self::CELLS as f32;
    const MAX_R: f32 = 7.0;
    const MAX_DT: f32 = 0.07;
    pub const MASK_N: usize = dot_shape::MASK_N;
    pub const MASK_E: f32 = dot_shape::MASK_E;
    pub const SQUEEZE_S: f32 = squeeze::SQUEEZE_S;
    pub const SQUEEZE_DAMP: f32 = 0.25;
    pub const FLOW_S: f32 = 1.0 / 60.0;
    pub const SLOPE: f32 = 2.0;
    pub const JIGGLE: f32 = 0.0068;
    pub const INK_SWEEPS: usize = 3;
    /// A shape's ink moves every this many steps, by all their time at once: it drifts slowly, so
    /// it looks the same, at a fraction of the cost. The dot's moves every step, as swipely's.
    pub const INK_EVERY: f32 = 2.0;
    pub const DIFFUSION: f32 = 1.0;
    pub const POUR_R: f32 = 0.6;
    pub const POUR_FAST: f32 = 24.0;
    pub const SOLID: f32 = 6.0;
    pub const DARKEST: f32 = 0.0005;
    pub const GLINT_B: f32 = 0.983;
    pub const GLINT_EV: usize = 6;
    pub const WALL_FAST: f32 = 1.5;
    pub const WALL_MIN: f32 = 0.08;
    pub const WALL_AGAIN_S: f32 = 0.2;
    pub const TUMBLE: f32 = 2.0;
    pub const SHED_HALF: f32 = 400.0;
    pub const TUMBLE_REST: f32 = 0.003;
    const TWO_PI: f32 = 6.2831855;
    const PI_F: f32 = 3.1415927;
    const HALF_PI: f32 = 1.5707964;
    pub const VEL: f32 = 6.0;
    pub const G: usize = 128;
    const MAXP: usize = 1600;
    /// The most sparkles a [`Domain`] carries (the dot keeps swipely's [`MAXP`](Self::MAXP)).
    const DOMAIN_MAXP: usize = 8000;
    pub const WALL_GRIP: f32 = 6.0;
    pub const WALL_SLIP: f32 = 0.7;
    pub const TURBULENCE: f32 = 0.6;
    pub const EDDY_TURN: f32 = 0.5;
    pub const SWIRL_KEEP: f32 = 3.0;
    pub const SWIRL_SHARE: f32 = 0.5;
    pub const SWIRL_MORE: f32 = 0.1;
    pub const SWIRL_MOST: f32 = 0.8;
    /// The drift's usual size at Drift 100% ([swipely `Slosh.DRIFT`]).
    pub const SLOSH_DRIFT: f32 = 0.12;
    /// The body's ticks, s ([swipely `BodyDrive.TICK`]).
    const TICK: f32 = 1.0 / 60.0;

    pub fn solid_share() -> f32 {
        1.0 - jm::exp(-Self::SOLID)
    }
    pub fn absorb_top() -> f32 {
        -jm::ln(Self::DARKEST)
    }

    /// How much dye makes water `alpha` solid through the dot's middle.
    pub fn amount_of(alpha: f32) -> f32 {
        -jm::ln(1.0 - coerce(alpha, 0.0, 1.0) * Self::solid_share())
    }

    /// How solid water holding `amount` of dye is ([`amount_of`](Self::amount_of) back).
    pub fn alpha_of(amount: f32) -> f32 {
        coerce(
            (1.0 - jm::exp(-jm::max(amount, 0.0))) / Self::solid_share(),
            0.0,
            1.0,
        )
    }

    /// A colour channel (0..255, sRGB) as a dye's absorbance.
    pub fn absorb_of(channel: i32) -> f32 {
        let lin = (coerce_i(channel, 0, 255) as f64 / 255.0).powf(2.2) as f32;
        -jm::ln(jm::max(lin, Self::DARKEST))
    }

    const SHADE_N: usize = 2048;

    fn shade_steps() -> f32 {
        (Self::SHADE_N - 1) as f32 / Self::absorb_top()
    }

    fn shades() -> &'static [u8; 2048] {
        static SHADES: std::sync::OnceLock<[u8; 2048]> = std::sync::OnceLock::new();
        SHADES.get_or_init(|| {
            let steps = FluidCore::shade_steps() as f64;
            let mut t = [0u8; 2048];
            for (i, s) in t.iter_mut().enumerate() {
                let v = ((-(i as f64 + 0.5) / steps).exp().powf(1.0 / 2.2) * 255.0 + 0.5) as i32;
                *s = v.clamp(0, 255) as u8;
            }
            t
        })
    }

    /// The colour channel a dye of `absorb` shows, from a table.
    pub fn shade_of(absorb: f32) -> i32 {
        let t = Self::shades();
        t[coerce_i((absorb * Self::shade_steps()) as i32, 0, t.len() as i32 - 1) as usize] as i32
    }

    pub fn new() -> Self {
        let mw = Self::MAX_W * Self::MAX_W;
        let z = || vec![0f32; mw];
        let n = Self::CELLS;
        Self {
            g: Grid::square(Self::MIN_R, n, mw),
            domain: None,
            most: 0,
            area: 0.0,
            pour_x: 0.0,
            pour_y: 0.0,
            gcols: Self::G,
            grows: Self::G,
            gcell: 2.0 * Self::MIN_R / Self::G as f32,
            sweeps: 14,
            omega: 1.45,
            resized: false,
            region: None,
            prev_rim: [0.0; 4],
            rim_rate: [0.0; 4],
            rim_known: false,
            random: JRandom::new(7),
            tmp: z(),
            sparkle_share: 1.0,
            last_vx: 0.0,
            last_vy: 0.0,
            time: 0.0,
            since_fit: 0.0,
            calm_loss: 0.0,
            drift: Drift {
                size: Self::WALL,
                strength: crate::tune::get(crate::tune::K::JIGGLE) / Self::SLOSH_DRIFT,
                ref_step: Self::FLOW_S,
                jiggles: 0,
                seeds: Vec::new(),
            },
            flow_acc: 0.0,
            top_now: 0.0,
            crowd_mean: 0.0,
            shed: z(),
            count: z(),
            next: [
                -1,
                1,
                -((Self::CELLS + 2) as isize),
                (Self::CELLS + 2) as isize,
            ],
            liquid: Liquid::new(mw),
            depth: Depth::new(mw),
            ink: Ink::new(mw),
            sparkles: Sparkles::new(Self::DOMAIN_MAXP),
            dot: DotShape::new(),
            shallows: Shallows::default(),
        }
    }

    fn resize(&mut self, n: i32) {
        self.g.n = coerce_i(n, Self::MIN_N as i32, Self::MAX_N as i32) as usize;
        self.g.nx = self.g.n;
        self.g.ny = self.g.n;
        self.g.w = self.g.n + 2;
        self.g.wy = self.g.w;
        self.g.rx = self.g.r;
        self.g.ry = self.g.r;
        self.g.h = 2.0 * self.g.r / self.g.n as f32;
        let w = self.g.w as isize;
        self.next = [-1, 1, -w, w];
        self.sweeps = 8.max((14.0 * self.g.n as f32 / Self::CELLS as f32 + 0.5) as i32) as usize;
        self.omega = 2.0 / (1.0 + jm::sin(PI_F / (0.2 * self.g.n as f32)));
        for f in [
            &mut self.liquid.u,
            &mut self.liquid.v,
            &mut self.liquid.su,
            &mut self.liquid.sv,
            &mut self.liquid.flow_u,
            &mut self.liquid.flow_v,
            &mut self.liquid.u0,
            &mut self.liquid.v0,
            &mut self.liquid.p,
            &mut self.liquid.div,
            &mut self.liquid.curl,
        ] {
            f.fill(0.0);
        }
        self.g.solid.fill(true);
        self.depth.dep.fill(1.0);
        self.depth.dep_was.fill(1.0);
        self.depth.hgt.fill(0.0);
        self.depth.h_target.fill(0.0);
        self.count.fill(0.0);
        self.depth.deep = false;
        self.ink.ink_set = false;
        self.resized = true;
    }

    /// Fits the grid to `d`: cells as big as the dot's at rest (fewer when that would be more than
    /// the grid holds), reaching a little past the shape. The fields are carried over unless the
    /// grid was just made afresh.
    fn fit(&mut self, d: &std::sync::Arc<Domain>, most_cells: i32, shift: (f32, f32), slosh: f32) {
        let old = (self.g.rx, self.g.ry, self.g.h, self.g.w, self.g.wy);
        let was = self.domain.as_ref().map(|o| (o.half_x, o.half_y));
        let carry = !self.resized && self.domain.is_some();
        self.domain = Some(d.clone());
        self.most = most_cells;
        let most = jm::max(most_cells as f32, (Self::MIN_N * Self::MIN_N) as f32);
        // A shape's cells come in fixed levels, each twice the last's area (√2 the size, every
        // other level exactly twice it) round the dot's own (40 across it): 80, 56, 40, 28 …
        // It takes the finest level no finer than Liquid detail asks that keeps under Most cells,
        // so it is only ever on one of a few grids, each tuned like the dot's.
        let level_h = |k: i32| {
            let two = if k >= 0 {
                (1u32 << (k / 2)) as f32
            } else {
                1.0 / (1u32 << ((-k + 1) / 2)) as f32
            };
            let odd = if k.rem_euclid(2) == 1 {
                std::f32::consts::SQRT_2
            } else {
                1.0
            };
            Self::H_REF * two * odd
        };
        let want = 2.0 * Self::MIN_R / self.g.n as f32;
        let mut level = -8;
        while level < 20 && level_h(level) < want * 0.999 {
            level += 1;
        }
        let (mut h, mut nx, mut ny);
        loop {
            h = level_h(level);
            nx = (((2.0 * (d.half_x + 2.0 * h)) / h).ceil() as usize).max(4);
            ny = (((2.0 * (d.half_y + 2.0 * h)) / h).ceil() as usize).max(4);
            if ((nx + 2) * (ny + 2)) as f32 <= most || level >= 20 {
                break;
            }
            level += 1;
        }
        self.g.h = h;
        self.g.nx = nx;
        self.g.ny = ny;
        self.g.w = nx + 2;
        self.g.wy = ny + 2;
        self.g.rx = nx as f32 * h / 2.0;
        self.g.ry = ny as f32 * h / 2.0;
        self.g.r = self.g.n as f32 * h / 2.0;
        let w = self.g.w as isize;
        self.next = [-1, 1, -w, w];
        let g = Self::G as f32;
        self.gcell = 2.0 * jm::sqrt(self.g.rx * self.g.ry) / g;
        self.grows = ((2.0 * self.g.ry / self.gcell).ceil() as usize).clamp(1, Self::G * Self::G);
        self.gcols = ((2.0 * self.g.rx / self.gcell).ceil() as usize)
            .clamp(1, Self::G * Self::G / self.grows);
        self.ink.near_known = false;
        self.grow((nx + 2) * (ny + 2));
        if carry {
            self.rescale_at(old, true, shift);
            for k in 0..self.sparkles.gn {
                if self.sparkles.gx[k] <= 100.0 {
                    self.sparkles.gx[k] -= shift.0;
                    self.sparkles.gy[k] -= shift.1;
                }
            }
            if let Some(was) = was {
                self.walls_moved(was, (d.half_x, d.half_y), shift, slosh);
            }
        }
        self.since_fit = 0.0;
    }

    /// The mean flow over the open cells (its own and what is still to be added), radii a second.
    fn mean_flow(&self) -> (f32, f32) {
        let (mut u, mut v, mut n) = (0f32, 0f32, 0f32);
        for k in 0..self.g.w * self.g.wy {
            if !self.g.solid[k] {
                u += self.liquid.u[k] + self.liquid.flow_u[k];
                v += self.liquid.v[k] + self.liquid.flow_v[k];
                n += 1.0;
            }
        }
        if n > 0.0 {
            (u / n, v / n)
        } else {
            (0.0, 0.0)
        }
    }

    /// The walls of a shape that changed from `was` (half widths, radii) to `now`, its middle
    /// moved by `shift`: each wall that moved in pushes the liquid by it as it goes, one that moved
    /// out draws it after it (the cells within a radius of it, fading inward), as oryx-win's own
    /// liquid did.
    fn walls_moved(&mut self, was: (f32, f32), now: (f32, f32), shift: (f32, f32), slosh: f32) {
        let moved_in = [
            (shift.0 - now.0) + was.0,
            was.0 - (shift.0 + now.0),
            (shift.1 - now.1) + was.1,
            was.1 - (shift.1 + now.1),
        ];
        if moved_in.iter().all(|m| m.abs() < 1e-4) {
            return;
        }
        let (w, wy) = (self.g.w, self.g.wy);
        for j in 1..wy - 1 {
            for i in 1..w - 1 {
                let k = j * w + i;
                let (x, y) = (self.g.at(i), self.g.at_y(j));
                if self.domain.as_ref().is_some_and(|d| d.at(x, y) > 0.0) {
                    continue;
                }
                let fade = |d: f32| jm::exp(-jm::max(d, 0.0) / Self::WALL);
                // Sloshing: a wall moving in pushes the liquid in its way as fast as it goes (a
                // piston: the liquid piles up ahead of it and runs off as a wave), one moving out
                // draws it after it; the wall's speed is how far it went since the shape last
                // changed. Without, a set push for each move.
                // At most one flow step's worth: the flow carries a push on only that often, so
                // fits coming faster must not stack their pushes.
                let s = coerce(slosh, 0.0, 1.0);
                let push = crate::tune::get(crate::tune::K::WALL_PUSH) * (1.0 - s)
                    + s / coerce(self.since_fit, Self::FLOW_S, 0.1);
                self.liquid.u[k] +=
                    push * (moved_in[0] * fade(x + now.0) - moved_in[1] * fade(now.0 - x));
                self.liquid.v[k] +=
                    push * (moved_in[2] * fade(y + now.1) - moved_in[3] * fade(now.1 - y));
            }
        }
    }

    /// Makes every field hold at least `len` cells (new ones as a fresh grid has them).
    fn grow(&mut self, len: usize) {
        if self.liquid.u.len() >= len {
            return;
        }
        for f in [
            &mut self.liquid.u,
            &mut self.liquid.v,
            &mut self.liquid.su,
            &mut self.liquid.sv,
            &mut self.liquid.u0,
            &mut self.liquid.v0,
            &mut self.liquid.p,
            &mut self.liquid.div,
            &mut self.liquid.curl,
            &mut self.tmp,
            &mut self.liquid.flow_u,
            &mut self.liquid.flow_v,
            &mut self.shed,
            &mut self.depth.hgt,
            &mut self.depth.h_target,
            &mut self.count,
            &mut self.ink.ink_old,
            &mut self.ink.ink_fwd,
            &mut self.ink.ink_lo,
            &mut self.ink.ink_hi,
            &mut self.ink.dye_far,
            &mut self.liquid.u_back,
            &mut self.liquid.v_back,
            &mut self.liquid.u_lo,
            &mut self.liquid.u_hi,
            &mut self.liquid.v_lo,
            &mut self.liquid.v_hi,
        ] {
            f.resize(len, 0.0);
        }
        for f in self.ink.dye.iter_mut() {
            f.resize(len, 0.0);
        }
        self.depth.dep.resize(len, 1.0);
        self.depth.dep_was.resize(len, 1.0);
        self.g.solid.resize(len, true);
        self.ink.dye_near.resize(len, -1);
    }

    fn wall(
        &mut self,
        shape: i32,
        squash: f32,
        angle: f32,
        cx: f32,
        cy: f32,
        r: f32,
        parts: &[f32],
        n: usize,
    ) {
        self.dot.set(
            shape,
            self.region.clone(),
            squash,
            angle,
            cx,
            cy,
            r,
            parts,
            n,
        );
        let (w, wy) = (self.g.w, self.g.wy);
        let mut open = 0i32;
        for j in 0..wy {
            for i in 0..w {
                let x = self.g.at(i);
                let y = self.g.at_y(j);
                let inside = i > 0
                    && j > 0
                    && i < w - 1
                    && j < wy - 1
                    && (self.dot.in_head(self.domain.as_deref(), x, y, 0.0)
                        || self.dot.parts_sd(x, y) < 0.5 * self.g.h);
                self.g.solid[j * w + i] = !inside;
                if inside {
                    open += 1;
                }
                if !inside {
                    self.liquid.u[j * w + i] = 0.0;
                    self.liquid.v[j * w + i] = 0.0;
                }
            }
        }
        self.area = open as f32 * self.g.h * self.g.h;
    }

    /// The dot's grid reaches as far as its parts do (swipely's, unchanged).
    fn reach(&mut self, i: &FluidInput, dt: f32, ink: bool) {
        let (cx, cy, r, parts, part_n) = (i.cx, i.cy, i.r, &i.parts, i.part_n);
        let mut want = Self::MIN_R;
        let ir = 1.0 / jm::max(r, 1.0);
        for k in 0..part_n {
            let q = k * 6;
            want = jm::max(
                want,
                jm::max(
                    jm::hypot(parts[q] - cx, parts[q + 1] - cy) + parts[q + 2],
                    jm::hypot(parts[q + 3] - cx, parts[q + 4] - cy) + parts[q + 5],
                ) * ir
                    * 1.05,
            );
        }
        want = jm::min(want, Self::MAX_R);
        let old_r = self.g.r;
        self.g.r +=
            (want - self.g.r) * jm::min(1.0, dt * (if want > self.g.r { 14.0 } else { 3.0 }));
        self.g.h = 2.0 * self.g.r / self.g.n as f32;
        self.g.rx = self.g.r;
        self.g.ry = self.g.r;
        let g = 2.0 * self.g.r / Self::G as f32;
        (self.gcols, self.grows, self.gcell) = (Self::G, Self::G, g);
        if (self.g.r - old_r).abs() > 1e-4 {
            let old_h = 2.0 * old_r / self.g.n as f32;
            self.rescale((old_r, old_r, old_h, self.g.w, self.g.wy), ink);
        }
    }

    /// One step of `i`'s length for the goo dot as `i` has it, its maps drawn into `o`.
    pub fn step(&mut self, i: &FluidInput, o: &mut FluidOutput) {
        let f = i.look;
        let m = f.motion;
        let cx = i.cx;
        let cy = i.cy;
        let r = i.r;
        let parts = &i.parts;
        let part_n = i.part_n;
        o.glints_drawn = false;
        o.glint_n = 0;
        o.wall_n = 0;
        o.height_drawn = false;
        o.liquid_drawn = false;
        o.ink_drawn = false;
        self.region = i.region.clone();
        self.sparkle_share = i.sparkles;
        let dot_was = self.domain.is_none();
        if i.cells != self.g.n as i32 || dot_was != i.domain.is_none() {
            self.domain = None;
            self.resize(i.cells);
        }
        self.since_fit += i.dt;
        if let Some(d) = &i.domain {
            if !self
                .domain
                .as_ref()
                .is_some_and(|had| std::sync::Arc::ptr_eq(had, d))
                || self.most != i.most_cells
            {
                self.fit(d, i.most_cells, (i.shift_x, i.shift_y), i.move_slosh);
            }
            let len = self.g.w * self.g.wy;
            for map in [&mut o.height, &mut o.liquid, &mut o.ink] {
                if map.len() < len {
                    map.resize(len, 0);
                }
            }
        }
        self.pour_x = i.pour_x;
        self.pour_y = i.pour_y;
        o.cells = self.g.n as i32;
        let fresh = i.fresh || self.resized;
        self.resized = false;
        if fresh {
            for a in [
                &mut self.liquid.u,
                &mut self.liquid.v,
                &mut self.liquid.su,
                &mut self.liquid.sv,
                &mut self.liquid.flow_u,
                &mut self.liquid.flow_v,
            ] {
                a.fill(0.0);
            }
            self.depth.dep.fill(1.0);
            self.depth.hgt.fill(0.0);
        }
        let dt = coerce(i.dt, 0.001, Self::MAX_DT);
        if self.domain.is_none() {
            self.reach(i, dt, f.reads());
        }
        let mut rim_moves = false;
        self.dot.head_rimmed = false;
        for k in 0..4 {
            let a = i.rim[k];
            self.rim_rate[k] = if self.rim_known && !fresh && !i.forget {
                (a - self.prev_rim[k]) / dt
            } else {
                0.0
            };
            self.prev_rim[k] = a;
            self.dot.head_rim[k] = a;
            if a != 0.0 {
                self.dot.head_rimmed = true;
            }
            if self.rim_rate[k].abs() > 1e-3 {
                rim_moves = true;
            }
        }
        self.rim_known = true;
        self.wall(i.shape, i.squash, i.angle, cx, cy, r, parts, part_n);
        self.ink.near_known = false;
        self.time = (self.time + dt) % 600.0;
        let rr = jm::max(r, 1.0);
        self.last_vx = i.body_vx / rr;
        self.last_vy = i.body_vy / rr;
        let sheds = f.brightness > 0.0 && f.cloud > 0.0 && f.flake_glow != 0.0;
        if sheds {
            self.crowds(true);
        }
        let mut steps: i32 = 1;
        let mut h = dt;
        if fresh {
            self.flow_acc = dt % Self::FLOW_S;
            if self.flow_acc > Self::FLOW_S - 1e-4 {
                self.flow_acc = 0.0;
            }
        } else if i.slow > 1.0 {
            self.flow_acc = 0.0;
        } else {
            self.flow_acc += dt;
            steps = (((self.flow_acc + 1e-4) / Self::FLOW_S) as i32).min(4);
            self.flow_acc = jm::max(self.flow_acc - steps as f32 * Self::FLOW_S, 0.0);
            h = Self::FLOW_S;
        }
        let ww = self.g.w * self.g.wy;
        let tick_n = i.tick_n as i32;
        for s in 0..steps.max(1) {
            let lo = s.min(tick_n);
            let hi = if s >= steps - 1 {
                tick_n
            } else {
                (s + 1).min(tick_n)
            };
            self.liquid.u0.fill(0.0);
            self.liquid.v0.fill(0.0);
            if m.slosh > 0.0 {
                let share = Self::TICK / dt;
                let eddy = crate::tune::get(crate::tune::K::EDDY_TURN);
                let churn = (1.0 - eddy) + eddy * jm::max(m.turbulence, 0.0) / Self::TURBULENCE;
                // The liquid's mean flow, for how fast sloshing has it running.
                let lag = if i.move_slosh > 0.0 && self.domain.is_some() && hi > lo {
                    self.mean_flow()
                } else {
                    (0.0, 0.0)
                };
                for t in lo..hi {
                    let acc_x = i.tick_ax[t as usize] / rr;
                    let acc_y = i.tick_ay[t as usize] / rr;
                    if i.move_slosh > 0.0 && self.domain.is_some() {
                        // Sloshing: the whole liquid lags the box (radii a second squared
                        // against its speeding up), added to the flow like any push.
                        // A liquid this thin only takes so much: SLOSH_GAIN of the box's
                        // acceleration, easing into SLOSH_MOST, so a hard drag rocks it hard but
                        // never floods the maps.
                        // move_slosh past 1 makes it all stronger: more of the box's speeding
                        // up, a higher most, and a faster run.
                        let ms = coerce(i.move_slosh, 0.0, Self::SLOSH_MOST_AMOUNT);
                        let al = jm::hypot(acc_x, acc_y);
                        let felt = jm::soft_limit(
                            al * Self::SLOSH_GAIN * ms,
                            Self::SLOSH_MOST * jm::max(ms, 1.0),
                            1.0,
                        );
                        let (dx, dy) = if al > 0.0 {
                            (-acc_x / al, -acc_y / al)
                        } else {
                            (0.0, 0.0)
                        };
                        // And it runs only so fast against its walls: the push fades out as the
                        // liquid's mean flow that way nears SLOSH_RUN (radii a second).
                        let run = jm::max(lag.0 * dx + lag.1 * dy, 0.0);
                        let felt =
                            felt * jm::max(1.0 - run / (Self::SLOSH_RUN * jm::max(ms, 1.0)), 0.0);
                        // A tick is the box speeding up for TICK seconds (as the dot's are): its
                        // push, spread over this step.
                        let share = Self::TICK / dt;
                        let (sx, sy) = (dx * felt * share, dy * felt * share);
                        for k in 0..ww {
                            if !self.g.solid[k] {
                                self.liquid.u0[k] += sx;
                                self.liquid.v0[k] += sy;
                            }
                        }
                    }
                    let al = jm::hypot(acc_x, acc_y);
                    if al <= 1.0 {
                        continue;
                    }
                    let k = jm::min(al, 600.0) * m.slosh * 0.06 * share;
                    let dx = -acc_x / al;
                    let dy = -acc_y / al;
                    if let Some(d) = self.domain.clone() {
                        // A shape wider than the dot: the push is felt all through it, a dot's
                        // worth of liquid at a time (the dot's own push and eddies, tile by tile),
                        // not only round its middle.
                        if i.move_swirls > 0.0 {
                            self.carry_tiles(&d, dx, dy, k * i.move_swirls, al, churn);
                        }
                        continue;
                    }
                    self.splat(
                        dx * 0.45 * Self::WALL,
                        dy * 0.45 * Self::WALL,
                        0.5 * Self::WALL,
                        dx * k,
                        dy * k,
                    );
                    let eddies = 2 + (jm::min(al, 600.0) / 150.0) as i32;
                    for _ in 0..eddies {
                        let a = self.random.next_float() * 2.0 * PI_F;
                        let d = jm::sqrt(self.random.next_float()) * 0.7 * Self::WALL;
                        let turn = if self.random.next_boolean() {
                            1.0
                        } else {
                            -1.0
                        };
                        let ex = jm::cos(a) * d;
                        let ey = jm::sin(a) * d;
                        let es = (0.2 + self.random.next_float() * 0.2) * Self::WALL;
                        let ek = k * 0.8 * churn * turn * (0.5 + self.random.next_float());
                        self.vortex(ex, ey, es, ek);
                    }
                }
            }
            if s == 0 && i.swirl_burst > 0.0 && m.slosh > 0.0 {
                if let Some(d) = self.domain.clone() {
                    let churn = (1.0 - Self::EDDY_TURN)
                        + Self::EDDY_TURN * jm::max(m.turbulence, 0.0) / Self::TURBULENCE;
                    let a = self.random.next_float() * 2.0 * PI_F;
                    let k = 600.0 * m.slosh * 0.06 * (Self::TICK / dt) * i.swirl_burst;
                    self.carry_tiles(&d, jm::cos(a), jm::sin(a), k, 600.0, churn);
                }
            }
            let fx = i.finger_x;
            let fy = i.finger_y;
            if s == 0 && !fx.is_nan() && !fy.is_nan() && m.drive > 0.0 {
                let mut lx = (fx - cx) / rr;
                let mut ly = (fy - cy) / rr;
                let ll = jm::hypot(lx, ly);
                let near = if let Some(d) = &self.domain {
                    if d.at(lx, ly) > 0.0 {
                        0.4
                    } else {
                        1.0
                    }
                } else {
                    if ll > 0.9 * self.g.r {
                        lx *= 0.9 * self.g.r / ll;
                        ly *= 0.9 * self.g.r / ll;
                    }
                    if ll > self.g.r {
                        0.4
                    } else {
                        1.0
                    }
                };
                let mvx = i.finger_vx / rr - self.last_vx;
                let mvy = i.finger_vy / rr - self.last_vy;
                self.splat(
                    lx,
                    ly,
                    0.6,
                    mvx * m.drive * 0.8 * near,
                    mvy * m.drive * 0.8 * near,
                );
            }
            for k in 0..ww {
                self.liquid.flow_u[k] += self.liquid.u0[k] * dt;
                self.liquid.flow_v[k] += self.liquid.v0[k] * dt;
            }
            if s < steps {
                self.flow(i, h, dt, rim_moves);
            }
        }
        if f.compress <= 0.0 && self.depth.deep {
            self.depth.dep.fill(1.0);
            self.depth.deep = false;
        }
        if f.brightness > 0.0 {
            self.particles(dt, &f, o);
        }
        if f.reads() {
            let grid = (self.g.w, self.g.wy);
            self.ink.ink_wait += dt;
            if self.domain.is_none()
                || fresh
                || !self.ink.ink_set
                || grid != self.ink.ink_grid
                || self.ink.ink_wait >= Self::INK_EVERY * dt - 1e-6
            {
                let wait = if self.domain.is_none() {
                    dt
                } else {
                    self.ink.ink_wait
                };
                self.ink.ink_wait = 0.0;
                self.ink.ink_grid = grid;
                self.paint(wait, &f, i.base_color, i.ink_color, fresh, o);
            } else {
                // The picture drawn last step still stands.
                o.ink_drawn = f.ink > 0.0;
            }
        } else {
            o.ink_unrest = 0.0;
        }
        if f.reads() || f.brightness > 0.0 || f.flow_glow || f.flow_clear {
            self.flow_picture(if sheds { f.cloud } else { 0.0 }, f.soft_edges, o);
        }
        if f.surface_from_liquid > 0.0 || f.see_through > 0.0 || f.depth_glow {
            self.height(dt, &f, o);
        }
        let (nx, ny, w) = (self.g.nx, self.g.ny, self.g.w);
        let (u, v) = (&self.liquid.u, &self.liquid.v);
        let mut turn = 0f32;
        let mut sum_u = 0f32;
        let mut sum_v = 0f32;
        let mut open = 0i32;
        let mut core_u = 0f32;
        let mut core_v = 0f32;
        let mut core_n = 0i32;
        let mut kin = 0f32;
        let mut curl_sum = 0f32;
        let mut shear_sum = 0f32;
        for j in 1..=ny {
            for c0 in 1..=nx {
                let c = j * w + c0;
                if self.g.solid[c] {
                    continue;
                }
                let dvx = v[c + 1] - v[c - 1];
                let duy = u[c + w] - u[c - w];
                let dux = u[c + 1] - u[c - 1];
                let dvy = v[c + w] - v[c - w];
                turn += dvx - duy;
                curl_sum += (dvx - duy).abs();
                shear_sum += jm::hypot(dux - dvy, duy + dvx);
                sum_u += u[c];
                sum_v += v[c];
                kin += u[c] * u[c] + v[c] * v[c];
                open += 1;
                let x = self.g.at(c0) - self.pour_x;
                let y = self.g.at_y(j) - self.pour_y;
                if x * x + y * y < 0.25 {
                    core_u += u[c];
                    core_v += v[c];
                    core_n += 1;
                }
            }
        }
        let h2 = 2.0 * self.g.h;
        o.core_x = if core_n > 0 {
            core_u / core_n as f32
        } else {
            0.0
        };
        o.core_y = if core_n > 0 {
            core_v / core_n as f32
        } else {
            0.0
        };
        o.kinetic = if open > 0 { kin / open as f32 } else { 0.0 };
        o.curl = if open > 0 {
            curl_sum / h2 / open as f32
        } else {
            0.0
        };
        o.shear = if open > 0 {
            shear_sum / h2 / open as f32
        } else {
            0.0
        };
        o.top = self.top_now;
        o.swirl = if open > 0 {
            -0.5 * turn / h2 / open as f32
        } else {
            0.0
        };
        o.flow_x = if open > 0 { sum_u / open as f32 } else { 0.0 };
        o.flow_y = if open > 0 { sum_v / open as f32 } else { 0.0 };
        o.reach = self.g.r;
        o.reach_x = self.g.rx;
        o.reach_y = self.g.ry;
        o.cells_x = self.g.nx as i32;
        o.cells_y = self.g.ny as i32;
        o.glint_cols = self.gcols as i32;
        o.glint_rows = self.grows as i32;
        o.glint_cell = self.gcell;
        o.push = [0.0; 6];
        if i.want_push {
            self.measure_push(&mut o.push, i.angle);
        }
    }

    fn flow(&mut self, i: &FluidInput, dt: f32, frame_s: f32, rim_moves: bool) {
        let f = i.look;
        let m = f.motion;
        let ww = self.g.w * self.g.wy;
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
            self.weigh(dt, f.compress);
            self.shallows.lift(
                &self.g,
                &mut self.liquid,
                &self.depth,
                i.shallow,
                dt,
                f.compress,
            );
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
        let e = jm::min(top / 4.0, 1.0);
        let calm = jm::exp(-dt * m.calm_rate(e));
        self.calm_loss = 1.0 - calm * calm;
        calm::calm(&self.g, &mut self.liquid, calm);
        if f.compress > 0.0 {
            self.pile(dt);
            let take = 1.0 - jm::exp(-dt / jm::max(i.shallow_rise, shallows::RISE_MIN_S));
            self.shallows
                .hold(&self.g, &mut self.depth, &mut self.tmp, i.shallow, take);
        }
        self.top_now = top * calm;
    }

    fn measure_push(&self, push: &mut [f32; 6], angle: f32) {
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

    fn weigh(&mut self, dt: f32, c0: f32) {
        pile::weigh(&self.g, &mut self.liquid, &self.depth, dt, c0);
    }

    fn pile(&mut self, dt: f32) {
        pile::heap(&self.g, &self.liquid, &mut self.depth, &mut self.tmp, dt);
    }

    fn open_cell(&self, i: i32, j: i32) -> bool {
        (1..=self.g.nx as i32).contains(&i)
            && (1..=self.g.ny as i32).contains(&j)
            && !self.g.solid[j as usize * self.g.w + i as usize]
    }

    fn crowds(&mut self, sparkles: bool) {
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

    fn shed_light(&mut self, passes: i32) {
        let (nx, ny, w, wy) = (self.g.nx, self.g.ny, self.g.w, self.g.wy);
        for c in 0..w * wy {
            self.shed[c] = if self.g.solid[c] { 0.0 } else { self.count[c] };
        }
        for _ in 0..passes {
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
        let half = Self::SHED_HALF * self.g.h * self.g.h;
        for j in 1..=ny {
            for i in 1..=nx {
                let c = j * w + i;
                if !self.g.solid[c] {
                    self.shed[c] = self.shed[c] / (self.shed[c] + half);
                }
            }
        }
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

    fn flow_picture(&mut self, cloud: f32, soft: f32, o: &mut FluidOutput) {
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

    fn height(&mut self, dt: f32, f: &FluidLook, o: &mut FluidOutput) {
        let lift = f.surface_from_liquid > 0.0;
        let soft = f.soft_edges;
        let (nx, ny, w, wy) = (self.g.nx, self.g.ny, self.g.w, self.g.wy);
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
        let at = |f: &[f32], i: usize, j: usize, dx: f32, dy: f32| {
            sample(f, w, wy, i as f32 + dx * span, j as f32 + dy * span)
        };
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
                    ((at(v, i, j, 1.0, 0.0) - at(v, i, j, -1.0, 0.0))
                        - (at(u, i, j, 0.0, 1.0) - at(u, i, j, 0.0, -1.0)))
                        / h2
                };
                let swirl = -jm::soft_limit(cu.abs() / 12.0, 1.0, soft) * 0.5;
                let sp2 = u[c] * u[c] + v[c] * v[c];
                let fast = -jm::soft_limit(sp2 / 4.0, 1.0, soft) * 0.2;
                self.depth.h_target[c] = (self.depth.dep[c] - 1.0) * 0.6 + swirl + fast;
            }
        }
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
                        sum += at(t, i, j, dx, dy);
                        wt += 1.0;
                    }
                }
                self.depth.hgt[c] += (sum / wt - self.depth.hgt[c]) * ease;
            }
        }
        let e = 127.0 / Self::SLOPE;
        let k = 0.35 / h2;
        for j in 0..wy {
            for i in 0..w {
                let c = j * w + i;
                let inner = (1..=nx).contains(&i) && (1..=ny).contains(&j);
                let mut hx = 0f32;
                let mut hy = 0f32;
                if inner && !self.g.solid[c] {
                    let (hgt, solid) = (&self.depth.hgt, &self.g.solid);
                    if exact {
                        let h0 = hgt[c];
                        let xp = if solid[c + 1] { h0 } else { hgt[c + 1] };
                        let xm = if solid[c - 1] { h0 } else { hgt[c - 1] };
                        let yp = if solid[c + w] { h0 } else { hgt[c + w] };
                        let ym = if solid[c - w] { h0 } else { hgt[c - w] };
                        hx = (xp - xm) * k;
                        hy = (yp - ym) * k;
                    } else {
                        hx = (at(hgt, i, j, 1.0, 0.0) - at(hgt, i, j, -1.0, 0.0)) * k;
                        hy = (at(hgt, i, j, 0.0, 1.0) - at(hgt, i, j, 0.0, -1.0)) * k;
                    }
                }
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
                let open = inner && !self.g.solid[c];
                let thick = if open {
                    0.5 + jm::soft_limit((self.depth.dep[c] - 1.0) * 0.8, 0.5, soft)
                } else {
                    0.0
                };
                let b = if open {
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
                o.height[c] = if lift {
                    argb(a, r, g, b)
                } else {
                    argb(a, 128, 128, b)
                };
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

    fn dye_of(color: i32, alpha: f32, out: &mut [f32; 4]) {
        let q = Self::amount_of(alpha);
        out[0] = q * Self::absorb_of(ch(color, 16));
        out[1] = q * Self::absorb_of(ch(color, 8));
        out[2] = q * Self::absorb_of(ch(color, 0));
        out[3] = q;
    }

    /// How much dye the liquid holds: `c` 3 its amount, 0..2 that times its absorbance.
    pub fn ink_total(&self, c: usize) -> f32 {
        readings::total(&self.g, &self.ink.dye[c.min(3)], &self.depth.dep)
    }

    /// The liquid's mean swirl (|curl|).
    pub fn swirl_mean(&self) -> f32 {
        readings::swirl_mean(&self.g, &self.liquid)
    }

    /// How hard the flow squeezes and parts on average (|divergence|).
    pub fn squeeze_mean(&self) -> f32 {
        readings::squeeze_mean(&self.g, &self.liquid)
    }

    pub fn sparkle_count(&self) -> usize {
        self.sparkles.gn
    }
    pub fn sparkle_x(&self, k: usize) -> f32 {
        if self.sparkles.gx[k] > 100.0 {
            f32::NAN
        } else {
            self.sparkles.gx[k]
        }
    }
    pub fn sparkle_y(&self, k: usize) -> f32 {
        self.sparkles.gy[k]
    }
    pub fn sparkle_phase(&self, k: usize) -> f32 {
        self.sparkles.gph[k]
    }

    pub fn depth_top(&self) -> f32 {
        readings::top(&self.g, &self.depth.dep)
    }

    /// The liquid's depth at (`x`, `y`), radii from the middle (1 its usual depth).
    pub fn depth_at(&self, x: f32, y: f32) -> f32 {
        let gx = (x + self.g.rx) / self.g.h + 0.5;
        let gy = (y + self.g.ry) / self.g.h + 0.5;
        sample(&self.depth.dep, self.g.w, self.g.wy, gx, gy)
    }

    /// The grid's cells across.
    pub fn cells_across(&self) -> usize {
        self.g.nx
    }

    /// The grid's cells down (as across, for the dot).
    pub fn cells_down(&self) -> usize {
        self.g.ny
    }

    fn nearer(&mut self, k: usize, from: usize, step: f32) {
        let d = self.ink.dye_far[from] + step;
        if d < self.ink.dye_far[k] {
            self.ink.dye_far[k] = d;
            self.ink.dye_near[k] = self.ink.dye_near[from];
        }
    }

    fn dye_out(&mut self) {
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

    fn near(&mut self) {
        if self.ink.near_known {
            return;
        }
        self.nearest();
        self.ink.near_known = true;
    }

    fn nearest(&mut self) {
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

    fn paint(
        &mut self,
        dt: f32,
        f: &FluidLook,
        base: i32,
        ink: i32,
        fresh: bool,
        o: &mut FluidOutput,
    ) {
        let (nx, ny, w, wy) = (self.g.nx, self.g.ny, self.g.w, self.g.wy);
        let ww = w * wy;
        if f.ink > 0.0 {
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
            let d = dt / self.g.h;
            let blur = crate::tune::get(crate::tune::K::DIFFUSION)
                * f.ink_diffusion
                * f.ink_diffusion
                * dt
                / (self.g.h * self.g.h);
            for c in 0..4 {
                let mut src = std::mem::take(&mut self.ink.dye[c]);
                let mut old = std::mem::take(&mut self.ink.ink_old);
                let mut fwd = std::mem::take(&mut self.ink.ink_fwd);
                let mut tmp = std::mem::take(&mut self.tmp);
                let mut before = 0f32;
                for k in 0..ww {
                    if !self.g.solid[k] {
                        before += src[k] * self.depth.dep_was[k];
                    }
                }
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
                    let solid = &self.g.solid;
                    for _ in 0..Self::INK_SWEEPS {
                        for j in 1..=ny {
                            for i in 1..=nx {
                                let k = j * w + i;
                                if solid[k] {
                                    continue;
                                }
                                let x0 = src[k];
                                let sum = (if solid[k - 1] || i == 1 {
                                    x0
                                } else {
                                    src[k - 1]
                                }) + (if solid[k + 1] || i == nx {
                                    x0
                                } else {
                                    src[k + 1]
                                }) + (if solid[k - w] || j == 1 {
                                    x0
                                } else {
                                    src[k - w]
                                }) + (if solid[k + w] || j == ny {
                                    x0
                                } else {
                                    src[k + w]
                                });
                                src[k] = (old[k] + blur * sum) / (1.0 + 4.0 * blur);
                            }
                        }
                    }
                }
                let mut after = 0f32;
                for k in 0..ww {
                    if !self.g.solid[k] {
                        after += src[k] * self.depth.dep[k];
                    }
                }
                if after > 1e-9 && before != after {
                    let keep = before / after;
                    for k in 0..ww {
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
            self.depth.dep_was.copy_from_slice(&self.depth.dep);
            let rate = dt * Self::POUR_FAST * f.ink_pour * f.ink_pour;
            let r2 = Self::POUR_R * Self::POUR_R;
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
                        + ((ir - pd[0]).abs() + (ig - pd[1]).abs() + (ib - pd[2]).abs())
                            / (3.0 * at);
                    open += 1;
                }
            }
            far = if open > 0 {
                far / (open as f32 * Self::SOLID)
            } else {
                0.0
            };
            o.ink_unrest = if self.ink.ink_far < 0.0 {
                0.0
            } else {
                (far - self.ink.ink_far).abs() / dt
            };
            self.ink.ink_far = far;
            self.dye_out();
        } else {
            self.ink.ink_set = false;
            o.ink_unrest = 0.0;
        }
        if f.ink > 0.0 {
            for k in 0..ww {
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

    fn spawn(&mut self, k: usize) -> bool {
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

    fn particles(&mut self, dt: f32, f: &FluidLook, o: &mut FluidOutput) {
        let want = if self.domain.is_some() {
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

    fn bin(&mut self, k: usize, cell: f32, twk: f32, f: &FluidLook, o: &mut FluidOutput) {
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

    fn flash(&mut self, k: usize, b: f32, twk: f32, o: &mut FluidOutput) {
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

    fn wall_hit(&mut self, k: usize, speed: f32, o: &mut FluidOutput) {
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
    fn pan(&self, x: f32) -> f32 {
        match &self.domain {
            Some(d) => coerce(x / jm::max(d.half_x, 1.0), -1.0, 1.0),
            None => coerce(x, -1.0, 1.0),
        }
    }

    /// The fields carried onto the grid as it is now from one that reached `old.0` and `old.1`
    /// radii, `old.2` a cell, `old.3` by `old.4` rows and columns with their walls.
    fn rescale(&mut self, old: (f32, f32, f32, usize, usize), ink: bool) {
        self.rescale_at(old, ink, (0.0, 0.0));
    }

    /// [`rescale`](Self::rescale), this grid's middle at `shift` (radii) in the old one's.
    fn rescale_at(&mut self, old: (f32, f32, f32, usize, usize), ink: bool, shift: (f32, f32)) {
        let (old_rx, old_ry, old_h, old_w, old_wy) = old;
        let (w, wy) = (self.g.w, self.g.wy);
        let mut tmp = std::mem::take(&mut self.tmp);
        let mut one = |core: &Self, f: &mut Vec<f32>| {
            for j in 0..wy {
                for i in 0..w {
                    let x = core.g.at(i) + shift.0;
                    let y = core.g.at_y(j) + shift.1;
                    tmp[j * w + i] = sample(
                        f,
                        old_w,
                        old_wy,
                        coerce((x + old_rx) / old_h + 0.5, 0.0, old_w as f32 - 1.0),
                        coerce((y + old_ry) / old_h + 0.5, 0.0, old_wy as f32 - 1.0),
                    );
                }
            }
            f.copy_from_slice(&tmp);
        };
        let mut fields: Vec<Vec<f32>> = Vec::new();
        for f in [
            &mut self.liquid.u,
            &mut self.liquid.v,
            &mut self.liquid.su,
            &mut self.liquid.sv,
            &mut self.liquid.flow_u,
            &mut self.liquid.flow_v,
            &mut self.depth.dep,
            &mut self.depth.dep_was,
            &mut self.depth.hgt,
        ] {
            fields.push(std::mem::take(f));
        }
        if ink {
            for f in self.ink.dye.iter_mut() {
                fields.push(std::mem::take(f));
            }
        }
        for f in fields.iter_mut() {
            one(self, f);
        }
        let mut it = fields.into_iter();
        for f in [
            &mut self.liquid.u,
            &mut self.liquid.v,
            &mut self.liquid.su,
            &mut self.liquid.sv,
            &mut self.liquid.flow_u,
            &mut self.liquid.flow_v,
            &mut self.depth.dep,
            &mut self.depth.dep_was,
            &mut self.depth.hgt,
        ] {
            *f = it.next().unwrap();
        }
        if ink {
            for f in self.ink.dye.iter_mut() {
                *f = it.next().unwrap();
            }
        }
        self.tmp = tmp;
    }

    /// A move's push in a shape ([`Domain`]): the round dot's push (`k` the other way from the
    /// move, `dx`/`dy`, toward the side it lags to) and its eddies, in each dot-sized tile of
    /// the shape that liquid fills, so a wide frame feels the move everywhere at the strength
    /// a dot does.
    fn carry_tiles(&mut self, d: &Domain, dx: f32, dy: f32, k: f32, al: f32, churn: f32) {
        tiles::tiles(
            &self.g,
            &mut self.liquid,
            &mut self.random,
            d,
            Self::WALL,
            dx,
            dy,
            k,
            al,
            churn,
        );
    }

    fn splat(&mut self, x: f32, y: f32, s: f32, fx: f32, fy: f32) {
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

    fn vortex(&mut self, x: f32, y: f32, s: f32, k: f32) {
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

    fn confine(&mut self, eps: f32, share: f32, dt: f32) {
        swirl_keeper::swirl_keeper(&self.g, &mut self.liquid, eps, share, self.calm_loss, dt);
    }

    fn grip(&mut self, dt: f32, rate: f32) {
        grip::wall_grip(&self.g, &mut self.liquid, dt, rate);
    }

    fn damp(&mut self, k: f32) {
        pile::settle(&self.g, &mut self.liquid, k);
    }

    fn project(&mut self, f: &FluidLook, dt: f32) {
        squeeze::squeeze(
            &self.g,
            &mut self.liquid,
            self.sweeps,
            self.omega,
            f.compress,
            dt,
        );
    }

    fn advect(&mut self, dt: f32) {
        carry::carry(&self.g, &mut self.liquid, dt);
    }
}
