//! The liquid that fills the chosen tab's frame, as swipely's goo dot: a small fluid simulation,
//! and everything the frame shows of it comes from it. No textures and no clock: the colour is
//! dye the liquid carries, the light is where it flows and shears, and the sparkles are flakes
//! it carries round.
//!
//! It's swipely's goo, with Olex's own swipely liquid (his settings of 2026-11-30):
//! - **Stir energy** goes up when something happens (Tab, a click on an item, typing, an answer
//!   being written) and calms down by itself, faster the harder it was stirred, as a
//!   thickening liquid does. It's solved exactly, so it's the same at any frame rate.
//! - **A switch** snaps the liquid: it sloshes back against the way the tab went, and a few
//!   strong eddies spin up round the new tab, mostly one way going forward and the other going
//!   back. The new item's icon colour pours in there as ink and gets marbled into the old.
//! - **Drift**: a few spots wander through the liquid (Ornstein-Uhlenbeck), each nudging it its
//!   own way, wilder while it's stirred, so it's never quite still.
//! - **The liquid** is an incompressible flow on a grid (Stam's stable fluids): pushed, carried
//!   along by itself, kept from piling up, held by the frame's walls, its eddies kept tight
//!   (vorticity confinement), and slowed by its own thickness, slower the calmer it is.
//! - **Flakes** ride the flow and tumble faster where it's quick, so they twinkle.
//!
//! The frame reads it as a [`Field`] (see `raster::goo`).

use std::sync::Arc;

mod grid;
mod physics;
mod runner;
mod sim;
#[cfg(test)]
mod tests;

use self::grid::*;
use self::physics::*;
pub use self::physics::{KNOBS, Knob, Physics, quality_for};

/// How quickly a push's slip passes, in seconds.
const SLIP: f32 = 0.15;
/// The most one frame moves it: after a stall it goes on, it doesn't catch up.
const MOST: f32 = 0.1;

/// The cell its forces are tuned on, in DIPs (11 across a line's thickness), and the most cells
/// it has.
pub const CELL: f32 = 4.0;
/// Liquid detail as it starts: swipely's finest (Olex's own). The tests' forces are tuned on
/// coarse cells, so they run on its coarsest.
#[cfg(not(test))]
const DETAIL: f32 = 80.0;
#[cfg(test)]
const DETAIL: f32 = 24.0;
/// How far swipely's grid reaches from its dot's middle, in the dot's radii (its `MIN_R`).
const GRID_REACH: f32 = 2.6;
/// A switch's slosh, and its eddies' spin at their middle, in cells a second.
const SNAP_PUSH: f32 = 26.0;
const SNAP_SPIN: f32 = 40.0;
/// How hard the drift nudges, in cells a second squared, per its wander speed.
const DRIFT_PUSH: f32 = 2.5;
/// How wide a drift nudge is, in cells.
const DRIFT_SIZE: f32 = 2.5;
/// How hard eddies are kept tight (vorticity confinement), per cell.
const CONFINE: f32 = 0.3;
/// How much faster the liquid stops right at the walls, a second (swipely's wall grip).
const GRIP: f32 = 1.8;
/// The fastest the liquid goes, in cells a second.
const FASTEST: f32 = 60.0;
/// How many spots drift through it.
const DRIFTERS: usize = 3;
/// The pour (swipely's `POUR_FAST`, `POUR_R`): how quickly ink exchanges the water at its
/// middle, a second, and how far round it reaches, in the goo's half widths.
const POUR: f32 = 24.0;
const POUR_REACH: f32 = 0.6;
/// How quickly dye spreads, in the goo's half widths squared a second (swipely's `DIFFUSION`).
const DIFFUSION: f32 = 1.0;
/// The body's own dye, before any ink: Olex's goo dot colour (#FF6AF7 at 46 %), sRGB.
pub const BODY_DYE: [f32; 3] = [1.0, 0.416, 0.969];
const BODY_ALPHA: f32 = 0.46;
/// The amount of dye in solid water (swipely's `SOLID`), and the darkest a dye's channel counts.
const SOLID: f32 = 6.0;
const DARKEST: f32 = 0.0005;
/// What a flow is called fast and sheared at, for the light (swipely's `FLOW_FAST`,
/// `FLOW_SHEAR`): half widths a second, and a second.
const FAST: f32 = 3.0;
const SHEAR: f32 = 20.0;
/// How many flakes a square half width holds, and the most there are.
/// Liquid thinning, as swipely's compressible depth with its compress at 1: how much of the
/// squeeze a step leaves in the flow (its squeeze time, seconds), how quickly the depth pushes
/// back (waves cross half the goo in about this share of a second) and how thin or deep it may
/// get.
const SQUEEZE: f32 = 0.1;
/// How much of the sharpest squeeze bulk viscosity takes a step, at full compressibility.
const SQUEEZE_DAMP: f32 = 0.25;
/// (Its weight as swipely's: waves run at √(10·(1.5 − compressibility)) half widths a second.)
const WAVE: f32 = 0.447;
const SHALLOWEST: f32 = 0.15;
const DEEPEST: f32 = 3.0;
/// The liquid's surface as the skin's light reads it (swipely's height map): how steep a slope
/// of one height a half width reads as, the steepest it holds, and the skin membrane's screening
/// length at swipely's skin tightness of 50 %, in half widths.
const SLOPE: f32 = 0.35;
const MOST_SLOPE: f32 = 2.0;
const SKIN_REACH: f32 = 0.25;
/// A switch's shake: how long it lasts (seconds), how often it shakes (a second), and how hard
/// (half widths a second).
const SHAKE_TIME: f32 = 0.45;
const SHAKE_RATE: f32 = 11.0;
const SHAKE_PUSH: f32 = 9.0;
/// Moving the frame: the liquid feels the frame's acceleration, as in a glass that's carried
/// (in the frame, a push the other way): how much of it reaches the liquid at full settings,
/// how fast the frame's felt motion follows where it is shown (radians a second: smooths the
/// steps the window moves in), and the most a single step adds to the flow (cells a second).
/// A move farther than `JUMP` DIPs at once (another screen) isn't felt.
const CARRY: f32 = 0.2;
const FEEL: f32 = 30.0;
const MOST_CARRY: f32 = 20.0;
const JUMP: f32 = 1500.0;
/// Eddies shed off the walls as the frame is moved: how hard each turns for the flow past the
/// wall (at the default liquid's eddies), and how many a step.
const SHED: f32 = 6.0;
const SHED_EDDIES: usize = 3;
/// How hard a frame's wall moving in (or out) pushes the liquid by it, cells a second for each
/// cell it moved.
const WALL_PUSH: f32 = 12.0;
/// The finest cell (DIPs), however high Liquid detail goes.
const FINEST_CELL: f32 = 0.5;
/// The least Full detail up to counts as (DIPs), so a tiny setting can't make huge cells.
const LEAST_FULL_DETAIL: f32 = 10.0;
/// The fewest cells across or down.
const FEWEST_CELLS: usize = 3;
/// How deep the liquid starts in room a growing frame adds: thin, so the liquid runs out into it.
const NEW_ROOM_DEPTH: f32 = SHALLOWEST * 2.0;
/// How hard a resize stirs the liquid for each factor of e its area changed by, and the
/// least and most stir a resize gives.
const RESIZE_STIR: f32 = 3.0;
const RESIZE_STIR_RANGE: (f32, f32) = (0.2, 1.0);
/// How hard a typed character pushes the liquid out from the caret (half widths a second),
/// and how hard the eddies beside it spin.
const TYPE_PUSH: f32 = 2.2;
const TYPE_SPIN: f32 = 3.0;
const MOST_FLAKES: usize = 100_000;
/// The flakes' glint: the face that mirrors the light to the eye (the half way between them),
/// for a light from the top of the screen 13° over it (swipely's lamp, as Olex has it set), and
/// how sharp the flash is: GGX's α² for a flake as glossy as swipely's (sparkle roughness 28 %).
const GLINT_HALF: (f32, f32, f32) = (0.0, -0.6223, 0.7828);
const GLINT_A2: f32 = 0.01654;

/// One cell of the liquid, for drawing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cell {
    /// The dye's colour (sRGB, 0 to 1) and how solid it makes the water (0 clear to 1 solid).
    pub colour: [f32; 3],
    pub amount: f32,
    /// How deep the liquid is here, 1 even: it thins where the flow spreads and piles where it
    /// meets (swipely's compressible depth).
    pub depth: f32,
    /// How the liquid's own surface slopes here, as the skin over it takes it up (swipely's
    /// surface from liquid, under a membrane): raised where the liquid is deep, hollowed in its
    /// eddies and fast streams. The skin's light dims where it tilts.
    pub tilt: (f32, f32),
    /// How stirred the liquid is here: its shear and speed, 0 calm, around 1 churning.
    pub stir: f32,
}

/// The liquid as it's drawn: its cells, row by row from the top, and its flakes.
#[derive(Debug, Default, PartialEq)]
pub struct Field {
    pub width: usize,
    pub height: usize,
    pub cells: Vec<Cell>,
    /// Each flake: where it is, in cells (0, 0 the top left cell's corner), and how brightly it
    /// catches the light now, 0 to 1.
    pub flakes: Vec<(f32, f32, f32)>,
    /// Counts up with every step, so a frame drawn from it is drawn anew only when it changed.
    pub step: u64,
    /// How the liquid looks, as set.
    pub physics: Physics,
    /// How big a cell is (DIPs, square), and the goo's thickness: half of it, in cells.
    pub cell: f32,
    pub half: f32,
    /// The fastest the liquid moves anywhere, in DIPs a second: how often it's worth drawing.
    pub quick: f32,
    /// How the liquid pushes its body back, as swipely's (`measurePush`), in its thickness
    /// (half of it) a second: how fast it flows along the row on the whole, and how it moves
    /// out and in at the walls, drawn out along the row against flattened.
    pub push: (f32, f32),
    /// The shared engine's own maps, as swipely's goo shader reads them (the liquid on the engine
    /// gives them; the old liquid none).
    pub maps: Option<std::sync::Arc<crate::liquid::Maps>>,
    /// How the liquid moves, for its sound: its surface's energy, its flow (radii a second,
    /// across and down), and its mean |curl| and strain rate (the liquid on the engine; the old one none).
    pub churn: [f32; 5],
    /// The look's uniforms as Goo lab sets them (`engine::host::Host::uniforms`), four floats
    /// each in the engine's WGSL look's order.
    pub look: Vec<f32>,
}

impl Field {
    /// The cell at `x`, `y`, in cells, blended between cells.
    pub fn at(&self, x: f32, y: f32) -> Cell {
        if self.cells.is_empty() {
            return Cell::default();
        }
        let x = (x - 0.5).clamp(0.0, (self.width - 1) as f32);
        let y = (y - 0.5).clamp(0.0, (self.height - 1) as f32);
        let (gx, gy) = (x as usize, y as usize);
        let (nx, ny) = ((gx + 1).min(self.width - 1), (gy + 1).min(self.height - 1));
        let (tx, ty) = (x - gx as f32, y - gy as f32);
        let cell = |x: usize, y: usize| self.cells[y * self.width + x];
        let mix = |a: Cell, b: Cell, t: f32| {
            let (wa, wb) = (a.amount * (1.0 - t), b.amount * t);
            let sum = (wa + wb).max(1e-6);
            Cell {
                colour: std::array::from_fn(|i| (a.colour[i] * wa + b.colour[i] * wb) / sum),
                amount: a.amount + (b.amount - a.amount) * t,
                depth: a.depth + (b.depth - a.depth) * t,
                tilt: (a.tilt.0 + (b.tilt.0 - a.tilt.0) * t, a.tilt.1 + (b.tilt.1 - a.tilt.1) * t),
                stir: a.stir + (b.stir - a.stir) * t,
            }
        };
        mix(mix(cell(gx, gy), cell(nx, gy), tx), mix(cell(gx, ny), cell(nx, ny), tx), ty)
    }
}

/// A spot drifting through the liquid.
#[derive(Clone, Copy, Debug, Default)]
struct Drifter {
    /// Where it is, as a share of the frame's width and height.
    at: (f32, f32),
    /// Its wander, and its nudge as shown (eased), in frames a second.
    wander: (f32, f32),
    nudge: (f32, f32),
}

/// A flake the liquid carries.
#[derive(Clone, Copy, Debug, Default)]
struct Flake {
    at: (f32, f32),
    /// How far it has tumbled, how quickly it tumbles, and which way it faces.
    phase: f32,
    rate: f32,
    facing: (f32, f32),
}

/// The liquid's state.
#[derive(Clone, Debug)]
pub struct Goo {
    /// How stirred it is, 0 (calm) to 1.
    energy: f32,
    /// What a push slips it by, passing quickly.
    slip: f32,
    drifters: [Drifter; DRIFTERS],
    /// The grid: its size in cells, the flow (cells a second), the pressure, and the dye: its
    /// amount and its colour times its amount.
    width: usize,
    height: usize,
    flow: (Vec<f32>, Vec<f32>),
    /// Which cells are inside the goo's own shape: the rest are its walls.
    open: Vec<bool>,
    /// Each cell's neighbours (left, right, up, down), itself where that is a wall or past the
    /// grid; worked out when the walls move.
    near: Vec<[usize; 4]>,
    /// The shape that was, to tell when it changes.
    shape: Vec<(f32, f32)>,
    pressure: Vec<f32>,
    /// How deep it is, cell by cell, 1 even (see `Cell::depth`), and the flow made wholly free
    /// of squeeze, which carries the flakes.
    depth: Vec<f32>,
    still: (Vec<f32>, Vec<f32>),
    /// The liquid's own surface: how high it stands, cell by cell, 0 even (see `Cell::tilt`).
    surface: Vec<f32>,
    dye: Vec<[f32; 4]>,
    flakes: Vec<Flake>,
    /// A switch's shake: how long it has left (seconds), how hard it is, and how far along.
    shake: (f32, f32, f32),
    /// Where the frame was on screen (DIPs), and the slosh its moves since the last step give.
    place: Option<(f32, f32)>,
    carried: (f32, f32),
    /// Where the frame is felt to be on screen and how fast it moves, in DIPs and DIPs a
    /// second, following where it's shown (`place`).
    felt: Option<((f32, f32), (f32, f32))>,
    /// The cells by its walls and which way is in from each.
    rim: Vec<(usize, (f32, f32))>,
    /// How big a cell is (DIPs), and the goo's thickness (half of it, in cells).
    cell: f32,
    half_cells: f32,
    physics: Physics,
    /// Where the last switch's tab was, in cells: the next one kicks as hard as its tab moved.
    tab: Option<(f32, f32)>,
    /// Ink pouring in: where (in cells), and the dye it is (see `dye_of`).
    pour: Option<((f32, f32), [f32; 4])>,
    /// Scratch room for each step.
    spare: (Vec<f32>, Vec<f32>, Vec<f32>),
    spare_dye: Vec<[f32; 4]>,
    field: Arc<Field>,
    steps: u64,
    /// What's left of a step from the last frame.
    left: f32,
    random: u64,
}

impl Default for Goo {
    fn default() -> Self {
        Goo::new(0x9e37_79b9_7f4a_7c15)
    }
}

/// `x` eased toward `to` with time constant `t` over `dt`.
fn ease(x: f32, to: f32, t: f32, dt: f32) -> f32 {
    x + (to - x) * (1.0 - (-dt / t).exp())
}

/// Whether `p` is inside `polygon` (even-odd).
/// A slice chessboard rounds write from many threads at once, each cell by one.
struct SharedSlice<T>(*mut T, usize);

// SAFETY: only used where each element is written by one thread and read by none meanwhile
// (see the pressure rounds).
unsafe impl<T> Sync for SharedSlice<T> {}

impl<T: Copy> SharedSlice<T> {
    /// # Safety
    /// `i` is in the slice, and no thread writes it now.
    unsafe fn get(&self, i: usize) -> T {
        debug_assert!(i < self.1);
        unsafe { *self.0.add(i) }
    }

    /// # Safety
    /// `i` is in the slice, and only this thread reads or writes it now.
    unsafe fn set(&self, i: usize, v: T) {
        debug_assert!(i < self.1);
        unsafe { *self.0.add(i) = v }
    }
}

/// A colour (sRGB) as dye `alpha` solid: its amount, then that times its absorbance in red,
/// green and blue, last the amount (swipely's `dyeOf`).
/// A move of the liquid from the grid it was on to a new one: the old box's top left `was`
/// (DIPs), cell size `old` (DIPs) and `ow` by `oh` cells; the new box's `at`, `cell` and `w` by `h`.
#[derive(Clone, Copy, Debug)]
struct Regrid {
    was: (f32, f32),
    old: f32,
    ow: usize,
    oh: usize,
    at: (f32, f32),
    cell: f32,
    w: usize,
    h: usize,
}

/// The liquid's fields on a grid it moves to.
struct Fields {
    flow: (Vec<f32>, Vec<f32>),
    pressure: Vec<f32>,
    depth: Vec<f32>,
    dye: Vec<[f32; 4]>,
}

/// A frame's shape, where it is on screen and its half thickness (see [`Goo::fit`]).
type Fitted = (Vec<(f32, f32)>, (f32, f32), f32);

/// What the launcher asks of the liquid, for its own thread.
enum Ask {
    Fit(Fitted),
    Typed((f32, f32), bool),
    Switch(bool, (f32, f32), Option<[f32; 3]>),
    Physics(Physics),
    /// The engine's settings (see `EngineGoo::set_engine`).
    Engine(Vec<f32>),
    KeepStirred(f32),
    Burst,
    /// The text on the liquid: device px of cover, its size, device px a DIP, and its parts
    /// with zones of their own (the tab's icon and label).
    Text(u32, u32, Vec<u8>, f32, Vec<engine::host::Part>),
    /// Run on the graphics chip (see `EngineGoo::chip`), or on the processor.
    Chip(bool),
    /// The graphics chip's maps, read back after a step.
    ReadBack(engine::fluid::FluidOutput),
}

struct Inbox {
    asks: Vec<Ask>,
    /// Until when it's shown and so moves on; then its thread sleeps until asked again.
    until: std::time::Instant,
    /// A frame was shown then, and the graphics chip's liquid hasn't moved on for it yet.
    frame: Option<std::time::Instant>,
    /// It's shown again after a rest, which isn't time the liquid moves on by.
    rested: bool,
    stop: bool,
}

/// What a step takes at each grid level (ms), the area that was measured on, and the area now.
type Costs = (Vec<(i32, f32)>, f32, f32);

struct Shared {
    inbox: std::sync::Mutex<Inbox>,
    wake: std::sync::Condvar,
    field: std::sync::Mutex<Arc<Field>>,
    /// The time its steps took since the launcher last asked, ns (for the frame-time governor).
    work_ns: std::sync::atomic::AtomicU64,
    /// What a step takes at each grid level (ms, measured once on the first shape), the area it
    /// was measured on and the shape's area now (DIPs²).
    costs: std::sync::Mutex<Costs>,
    /// The steps' input for the liquid on the graphics chip, oldest first, for the frame to run.
    fed: std::sync::Mutex<Vec<engine::fluid::FluidInput>>,
}

/// A [`Goo`] stepped on its own thread, at its own rate, so a step never holds up a frame:
/// the launcher hands it what happens (a fit, a key, a switch) and draws the newest liquid
/// there is.
/// Text sent to the liquid: its size, device px a DIP (bits), cover and parts with zones of
/// their own.
type SentText = (u32, u32, u32, Vec<u8>, Vec<engine::host::Part>);

pub struct Runner {
    shared: Arc<Shared>,
    physics: Physics,
    engine: Vec<f32>,
    sent: Option<Fitted>,
    /// The text last sent.
    text: Option<SentText>,
    chip: bool,
}
