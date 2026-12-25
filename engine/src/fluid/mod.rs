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

mod feed;
mod flow;
mod ink;
mod sparkles;
mod step;
mod surface;

pub use feed::{ChipBack, Feed, SparklePlan};

use crate::blocks::field::{Depth, Ink, Liquid, Sparkles};
pub use crate::blocks::grid::Domain;
use crate::blocks::grid::{self, sample, Grid};
use crate::blocks::look::{picture, readings};
use crate::blocks::push::drift::Drift;
use crate::blocks::push::rim;
pub use crate::blocks::push::shallows::{self, Floor, Marks, Placed, Shallows};
use crate::blocks::push::{
    calm, carry, friction, grip, pile, sparkle, splat, squeeze, swirl_keeper, tiles, walls,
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
    /// The liquid as a real layer, each in the grid's units (radii, seconds), as `engine::host`
    /// works them out from Viscosity, Flow index, Layer depth and Gravity. All 0: none, the
    /// liquid is as its `motion` and `compress` have it (the apps' own, their reference traces).
    ///
    /// How fast its waves run, radii a second: the pile's weight, in place of `compress`'s own
    /// (√(10 × (1.5 − compress))). Waves too fast for the grid are stepped in parts
    /// ([`FluidCore::WAVE_PARTS`] at most; past that they run as fast as the grid carries).
    pub wave: f32,
    /// How fast the glass under the layer slows it, a second (3 × viscosity / depth²).
    pub drag: f32,
    /// Its viscosity, radii² a second.
    pub viscosity: f32,
    /// Its flow index for `drag` and `viscosity`: 1 plain, more thickens when sheared.
    pub flow_index: f32,
    /// 3 / its depth, a radius⁻¹: times the speed, how hard the layer is sheared at the glass.
    pub shear: f32,
    /// The time of a liquid that thickens or thins, seconds.
    pub shear_time: f32,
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
            wave: 0.0,
            drag: 0.0,
            viscosity: 0.0,
            flow_index: 1.0,
            shear: 0.0,
            shear_time: 0.0,
        }
    }
}

impl FluidLook {
    /// How hard the pile's weight pushes the flow down the depth's slope: its waves' speed
    /// squared, `wave`'s when given, else `compress`'s own.
    pub fn stiffness(&self) -> f32 {
        if self.wave > 0.0 {
            self.wave * self.wave
        } else {
            crate::blocks::push::pile::stiffness(self.compress)
        }
    }

    /// Whether any effect reads the flow and dye maps.
    pub fn reads(&self) -> bool {
        self.ink > 0.0 || self.pearl > 0.0
    }
}

/// One liquid you can pour (a bucket of it), or the base liquid the shape holds: every liquid is
/// described alike, so the base is a bucket too. Liquids mix by their shares of the water: each
/// cell's colour, dye and glow are its liquids' shares' (linear in the shares, so any number of
/// liquids costs the same), as real mixtures' are. Every liquid moves as the base does.
/// Read by the liquid on the graphics chip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bucket {
    /// Its dye's colour, sRGB 0..1.
    pub colour: [f32; 3],
    /// How much dye it holds, 0 (clear water) to 1 (full ink: its colour, solid).
    pub dye: f32,
    /// How much its dye glows (fluorescent), 0 none.
    pub glow: f32,
}

impl Bucket {
    /// Clear water.
    pub const WATER: Bucket = Bucket {
        colour: [1.0, 1.0, 1.0],
        dye: 0.0,
        glow: 0.0,
    };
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
    /// One cell of a [`Domain`]'s grid, radii: exactly this big, however few of them a radius holds
    /// (0: as `cells` across the dot make it).
    pub cell: f32,
    /// How wide what stirs the liquid is, radii, each its own setting ([`crate::host::Host::widths`]):
    /// a push at a spot (a finger's, a typed character's, a stream's) across at half its
    /// strength, a pour, and the random swirls a throw leaves, on average.
    pub finger_width: f32,
    pub pour_width: f32,
    pub swirl_width: f32,
    /// The length the pushes are measured in ([`crate::pushes::UNIT`]) in radii: how hard and how
    /// fast a [`Domain`]'s liquid may slosh goes by it, not by the radius (1: the radius).
    pub push_unit: f32,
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
    /// water rubs on the floor; `shallow_soft` 0..1: how blurred the marks' edges are (a floor
    /// comes with its zone's soft edge already);
    /// `shallow_rise`: seconds the floor takes to rise. Needs `look.compress` above 0.
    pub floor: Option<std::sync::Arc<Floor>>,
    /// What lies on the liquid as shapes (a fast SDF: exact edges at any grid size), with or in
    /// place of `floor`.
    pub marks: Option<std::sync::Arc<Marks>>,
    pub shallow: f32,
    pub shallow_drag: f32,
    pub shallow_soft: f32,
    pub shallow_rise: f32,
    /// How long the inks take to fade back to clear water, seconds (the liquid on the graphics
    /// chip; 0 never).
    pub ink_fade: f32,
    /// The base liquid and the buckets (the liquid on the graphics chip). The
    /// water carries how much of each bucket each spot holds; what the liquids are is read from
    /// these each step, so a change to one changes all of it in the water.
    pub base: Bucket,
    pub buckets: [Bucket; FluidInput::BUCKETS],
    /// How many of `buckets` there are (the first so many), up to [`FluidInput::BUCKETS`].
    pub bucket_count: usize,
    /// Which liquid pours in (in `ink_color`'s colour, as much of it as its alpha says): 0 the
    /// base liquid, 1 to `bucket_count` that bucket.
    pub pour_from: usize,
    /// The buckets taken away since the last step, in the order they were (1 on, each numbered as
    /// the ones before it left them): its liquid in the water turns into the base liquid, and
    /// those after it move down one.
    pub removed: Vec<usize>,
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
            cell: 0.0,
            finger_width: 1.0,
            pour_width: 1.0,
            swirl_width: Self::SWIRL_WIDTH,
            push_unit: 1.0,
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
            ink_fade: 0.0,
            base: Bucket::WATER,
            buckets: [Bucket::WATER; FluidInput::BUCKETS],
            bucket_count: 0,
            pour_from: 0,
            removed: Vec::new(),
        }
    }
}

impl FluidInput {
    pub const TICKS: usize = 8;
    /// How wide a throw's random swirls are as made, radii ([`FluidInput::swirl_width`]).
    pub const SWIRL_WIDTH: f32 = 0.5;
    /// The most buckets you may pour from.
    pub const BUCKETS: usize = 8;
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
/// Field `f` at cell (`i`, `j`) moved (`dx`, `dy`) of `span` cells: read over the dot's cell
/// spacing on a finer or coarser grid.
fn spaced(g: &Grid, f: &[f32], i: usize, j: usize, dx: f32, dy: f32, span: f32) -> f32 {
    sample(f, g.w, g.wy, i as f32 + dx * span, j as f32 + dy * span)
}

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
    /// One cell as last asked for ([`FluidInput::cell`]).
    cell: f32,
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
    /// The mean flow of the liquid on the graphics chip, radii a second ([`FluidCore::flows`];
    /// none on the processor, whose flow is its own).
    chip_flow: (f32, f32),
    /// How far the dot's parts reach, easing back in ([`FluidCore::feed`]'s grid follows it).
    eased_reach: f32,
    /// A radius's size, px, when the grid was last fitted to a shape.
    fit_r: f32,
    calm_loss: f32,
    drift: Drift,
    flow_acc: f32,
    top_now: f32,
    /// Each cell's dye as the graphics chip's liquid last gave it back ([`FluidCore::read_chip`]),
    /// for how fast it still changes.
    chip_dye: Vec<f32>,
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
    /// [`FluidCore::feed`]'s own output, which it only sizes.
    feed_out: FluidOutput,
}

impl Default for FluidCore {
    fn default() -> Self {
        Self::new()
    }
}

impl FluidCore {
    pub const CELLS: usize = grid::CELLS;
    /// The fewest and the most cells across the dot's grid (the most: what a map in the phone's
    /// picture of them holds beside the others, [`FluidCore::G`] high).
    pub const MIN_N: usize = 8;
    pub const MAX_N: usize = 124;
    /// The most cells across the dot's span a shape's grid takes (40 a ripple): a shape's
    /// fields grow to its grid, so it isn't held to the dot's own [`MAX_N`](Self::MAX_N).
    pub const MAX_N_SHAPE: usize = 208;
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
    /// The most parts one flow step is taken in for waves too fast for the grid
    /// ([`FluidLook::wave`]: they may cross half a cell a part).
    pub const WAVE_PARTS: usize = 6;
    pub const SLOPE: f32 = 2.0;
    pub const JIGGLE: f32 = 0.0068;
    pub const INK_SWEEPS: usize = 3;
    /// A shape's ink moves every this many steps, by all their time at once: it drifts slowly, so
    /// it looks the same, at a fraction of the cost. The dot's moves every step, as swipely's.
    pub const INK_EVERY: f32 = 2.0;
    pub const DIFFUSION: f32 = 1.0;
    /// How far a pour reaches, of its width.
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
    /// How far a finger's push reaches (to 1/e), of its width at half strength.
    pub const FINGER_REACH: f32 = 0.6;
    pub const EDDY_TURN: f32 = 0.5;
    pub const SWIRL_KEEP: f32 = 3.0;
    pub const SWIRL_SHARE: f32 = 0.5;
    pub const SWIRL_MORE: f32 = 0.1;
    pub const SWIRL_MOST: f32 = 0.8;
    /// The drift's usual size at Drift 100% ([swipely `Slosh.DRIFT`]).
    pub const SLOSH_DRIFT: f32 = 0.12;
    /// The body's ticks, s ([swipely `BodyDrive.TICK`]).
    const TICK: f32 = 1.0 / 60.0;
    /// The most a tick's speeding up counts for (radii a second squared), and how much of it
    /// pushes the liquid.
    const MOST_ACC: f32 = 600.0;
    const SHAKE: f32 = 0.06;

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
            cell: 0.0,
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
            chip_flow: (0.0, 0.0),
            eased_reach: Self::MIN_R,
            fit_r: 0.0,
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
            chip_dye: Vec::new(),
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
            feed_out: FluidOutput::default(),
        }
    }

    fn resize(&mut self, n: i32, shape: bool) {
        let most = if shape {
            Self::MAX_N_SHAPE
        } else {
            Self::MAX_N
        };
        self.g.n = coerce_i(n, Self::MIN_N as i32, most as i32) as usize;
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
    fn fit(&mut self, d: &std::sync::Arc<Domain>, i: &FluidInput) {
        let (most_cells, shift, slosh) = (i.most_cells, (i.shift_x, i.shift_y), i.move_slosh);
        // The old grid and shape in the radii of now: a radius that changed (a ripple, at most
        // half a shape's smaller side) moves no liquid and no wall.
        let k = if self.fit_r > 0.0 {
            self.fit_r / jm::max(i.r, 1e-6)
        } else {
            1.0
        };
        self.fit_r = i.r;
        let old = (
            self.g.rx * k,
            self.g.ry * k,
            self.g.h * k,
            self.g.w,
            self.g.wy,
        );
        let was = self.domain.as_ref().map(|o| (o.half_x * k, o.half_y * k));
        let carry = !self.resized && self.domain.is_some();
        self.domain = Some(d.clone());
        self.most = most_cells;
        self.cell = i.cell;
        let most = jm::max(most_cells as f32, 256.0);
        // A shape's cells are as fine as Cell size asks (the dot's own at the same size,
        // any size: the grid is the one scale), and coarser, a little at a time, only as far as
        // keeps under Most cells.
        let asked = if i.cell > 0.0 {
            i.cell
        } else {
            2.0 * Self::MIN_R / self.g.n as f32
        };
        let mut h = asked;
        let (mut nx, mut ny);
        loop {
            nx = (((2.0 * (d.half_x + 2.0 * h)) / h).ceil() as usize).max(4);
            ny = (((2.0 * (d.half_y + 2.0 * h)) / h).ceil() as usize).max(4);
            if ((nx + 2) * (ny + 2)) as f32 <= most || h > 1e3 {
                break;
            }
            h *= 1.01;
        }
        self.g.h = h;
        self.g.nx = nx;
        self.g.ny = ny;
        self.g.w = nx + 2;
        self.g.wy = ny + 2;
        self.g.rx = nx as f32 * h / 2.0;
        self.g.ry = ny as f32 * h / 2.0;
        self.g.r = if i.cell > 0.0 {
            Self::MIN_R * h / asked
        } else {
            self.g.n as f32 * h / 2.0
        };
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
            (u / n + self.chip_flow.0, v / n + self.chip_flow.1)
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
        let want = self.wanted_reach(i);
        let r = self.g.r
            + (want - self.g.r) * jm::min(1.0, dt * (if want > self.g.r { 14.0 } else { 3.0 }));
        self.reaches(r, ink);
    }

    /// How far the dot's parts reach, radii.
    fn wanted_reach(&self, i: &FluidInput) -> f32 {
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
        jm::min(want, Self::MAX_R)
    }

    /// The dot's grid reaching `r` radii each way, its fields carried onto it (`ink`: the dyes').
    fn reaches(&mut self, r: f32, ink: bool) {
        let old_r = self.g.r;
        self.g.r = r;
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
}
