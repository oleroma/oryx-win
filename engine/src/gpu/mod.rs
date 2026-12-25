//! The fluid on the graphics card (feature `gpu`): a stable-fluids solver (Stam) as small compute
//! passes over full-float grids, for grids far bigger than the processor could step each frame.
//! A frame's passes are dispatches in one compute pass: each render pass cost the phone's
//! processor a render pass's setup and hand-over (about 45 a step took 25 to 45 ms a frame while
//! the graphics chip needed 5), where a dispatch costs little more than its bind group.
//!
//! Each step slows the flow by drag, keeps eddies spinning with the energy smoothing and drag took
//! (never more), adds the app's sources and forces, lets gas rise, slows the flow along walls,
//! carries the flow along itself (sharp, fast gas traced in short hops), makes it incompressible
//! or, with [`Effects::squeeze`], a gas whose pressure rises as it is crushed (one pressure solve,
//! a multigrid cycle of Gauss-Seidel sweeps, implicit so stable at any squeeze) and carries the
//! gas along the flow; a squeezable gas is as thick as its pressure packs it.
//! Started as Wall's gas (oleroma/Wall `core/wall/src/gas.rs`). A grid is a rectangle or a ring round a shape (log-polar: fine near the
//! inside, its cells growing outward, joined up round it).
//!
//! The app gives each fluid its WGSL: binding 0 (its own uniforms, whose bytes it hands over in
//! [`Step::uniforms`]) and `fn gas_source(p: vec2<f32>) -> vec4<f32>`, which at a point in design
//! units gives the gas added a second, the force (x, y, design units a second squared) and how
//! solid the point is (0 open to 1 wall). Shaders then read [`Fluid::read`]: density, flow in
//! design units a second, spin.
//!
//! The gas can carry colour ([`Effects::colour`]): the app's WGSL may add
//! `fn gas_colour(p: vec2<f32>) -> vec4<f32>`, the colour of the gas poured at `p` (linear rgb)
//! and how much of it is coloured (0 to 1). The colours ride the flow with the gas and mix where
//! gases meet; shaders read them in [`Fluid::colour`]. A source can read a picture the app hands
//! over ([`Fluid::picture`]) with `sim_picture(uv)`, a cover's colours, say.

use std::collections::HashMap;

pub mod handoff;
pub mod liquid;
/// The grid's uniforms, bindings and full-grid triangle; the app's WGSL comes after it.
/// The liquid carried from one grid onto the next.
mod regrid;
mod rest;
#[cfg(feature = "share-vulkan")]
pub mod same_device;
/// The liquid's sparkles and readings on the card.
pub mod sparkles;

const HEAD: &str = include_str!("head.wgsl");
/// The passes.
const SOLVER: &str = include_str!("solver.wgsl");

/// One of the solver's passes.
#[derive(Clone, Copy)]
enum Pass {
    WhirlX,
    WhirlY,
    Force,
    Advect,
    ThickBy,
    ThickSet,
    ThickRed,
    ThickBlack,
    ThickRest,
    ThickLift,
    ThickAdd,
    Div,
    Red,
    Black,
    Rest,
    Red2,
    Black2,
    Rest2,
    Lift,
    Project,
    Dye,
    Reaches,
    UncrossX,
    UncrossY,
    Uncross2X,
    Uncross2Y,
    CarryX,
    CarryY,
    Carry2X,
    Carry2Y,
    Mass,
    Rescale,
    Out,
    Clear,
    Tint,
    Hue,
    Sink,
    SinkTint,
    Bottom,
    Taken,
    Spread,
    SpreadTint,
}

impl Pass {
    const ALL: [Pass; 42] = [
        Pass::WhirlX,
        Pass::WhirlY,
        Pass::Force,
        Pass::Advect,
        Pass::ThickBy,
        Pass::ThickSet,
        Pass::ThickRed,
        Pass::ThickBlack,
        Pass::ThickRest,
        Pass::ThickLift,
        Pass::ThickAdd,
        Pass::Div,
        Pass::Red,
        Pass::Black,
        Pass::Rest,
        Pass::Red2,
        Pass::Black2,
        Pass::Rest2,
        Pass::Lift,
        Pass::Project,
        Pass::Dye,
        Pass::Reaches,
        Pass::UncrossX,
        Pass::UncrossY,
        Pass::Uncross2X,
        Pass::Uncross2Y,
        Pass::CarryX,
        Pass::CarryY,
        Pass::Carry2X,
        Pass::Carry2Y,
        Pass::Mass,
        Pass::Rescale,
        Pass::Out,
        Pass::Clear,
        Pass::Tint,
        Pass::Hue,
        Pass::Sink,
        Pass::SinkTint,
        Pass::Bottom,
        Pass::Taken,
        Pass::Spread,
        Pass::SpreadTint,
    ];

    /// Its function in the solver's WGSL; its entry point is `cs_` and this.
    fn name(self) -> &'static str {
        match self {
            Pass::WhirlX => "sim_whirl_x",
            Pass::WhirlY => "sim_whirl_y",
            Pass::Force => "sim_force",
            Pass::Advect => "sim_advect",
            Pass::ThickBy => "sim_thick_by",
            Pass::ThickSet => "sim_thick_set",
            Pass::ThickRed => "sim_thick_red",
            Pass::ThickBlack => "sim_thick_black",
            Pass::ThickRest => "sim_thick_rest",
            Pass::ThickLift => "sim_thick_lift",
            Pass::ThickAdd => "sim_thick_add",
            Pass::Div => "sim_div",
            Pass::Red => "sim_red",
            Pass::Black => "sim_black",
            Pass::Rest => "sim_rest",
            Pass::Red2 => "sim_red2",
            Pass::Black2 => "sim_black2",
            Pass::Rest2 => "sim_rest2",
            Pass::Lift => "sim_lift",
            Pass::Project => "sim_project",
            Pass::Dye => "sim_dye",
            Pass::Reaches => "sim_reaches",
            Pass::UncrossX => "sim_uncross_x",
            Pass::UncrossY => "sim_uncross_y",
            Pass::Uncross2X => "sim_uncross2_x",
            Pass::Uncross2Y => "sim_uncross2_y",
            Pass::CarryX => "sim_carry_x",
            Pass::CarryY => "sim_carry_y",
            Pass::Carry2X => "sim_carry2_x",
            Pass::Carry2Y => "sim_carry2_y",
            Pass::Rescale => "sim_rescale",
            Pass::Mass => "sim_mass",
            Pass::Out => "sim_out",
            Pass::Clear => "sim_clear",
            Pass::Tint => "sim_tint",
            Pass::Hue => "sim_hue",
            Pass::Sink => "sim_sink",
            Pass::SinkTint => "sim_sink_tint",
            Pass::Bottom => "sim_bottom",
            Pass::Taken => "sim_taken",
            Pass::Spread => "sim_spread",
            Pass::SpreadTint => "sim_spread_tint",
        }
    }

    /// The kind of grid the pass writes.
    fn writes(self) -> Out {
        match self {
            Pass::Out | Pass::Hue => Out::Read,
            Pass::Red
            | Pass::Black
            | Pass::Red2
            | Pass::Black2
            | Pass::Lift
            | Pass::Rescale
            | Pass::Clear
            | Pass::ThickRed
            | Pass::ThickBlack
            | Pass::ThickLift
            | Pass::CarryX
            | Pass::CarryY
            | Pass::WhirlY
            | Pass::Bottom => Out::Pressure,
            Pass::Dye
            | Pass::Carry2X
            | Pass::Carry2Y
            | Pass::Mass
            | Pass::WhirlX
            | Pass::ThickBy
            | Pass::Taken
            | Pass::Spread
            | Pass::Sink => Out::Gas,
            Pass::Force
            | Pass::Advect
            | Pass::ThickSet
            | Pass::ThickRest
            | Pass::ThickAdd
            | Pass::Div
            | Pass::Rest
            | Pass::Rest2
            | Pass::Project
            | Pass::Reaches
            | Pass::UncrossX
            | Pass::UncrossY
            | Pass::Uncross2X
            | Pass::Uncross2Y
            | Pass::Tint
            | Pass::SpreadTint
            | Pass::SinkTint => Out::Grid,
        }
    }
}

/// A kind of grid a pass writes: its format, and the binding its WGSL writes through (each
/// pass's entry point writes one).
#[derive(Clone, Copy)]
enum Out {
    Grid,
    Pressure,
    Gas,
    Read,
}

impl Out {
    const ALL: [Out; 4] = [Out::Grid, Out::Pressure, Out::Gas, Out::Read];

    fn format(self) -> wgpu::TextureFormat {
        match self {
            Out::Grid => GRID_FORMAT,
            Out::Pressure => PRESSURE_FORMAT,
            Out::Gas => GAS_FORMAT,
            Out::Read => READ_FORMAT,
        }
    }

    fn binding(self) -> u32 {
        OUT_BINDING + self as u32
    }

    fn wgsl_format(self) -> &'static str {
        match self {
            Out::Grid => "rgba32float",
            Out::Pressure => "rg32float",
            Out::Gas => "r32float",
            Out::Read => "rgba16float",
        }
    }
}

/// The first binding a pass writes its grid through ([`Out`] picks which).
const OUT_BINDING: u32 = 5;
/// The binding of what the app feeds the fluid cell by cell ([`Fluid::feed`]).
const FEED_BINDING: u32 = 9;
/// The bindings of the picture the app hands over ([`Fluid::picture`]) and its sampler.
const PICTURE_BINDING: u32 = 10;
const PICTURE_SAMPLER_BINDING: u32 = 11;
/// The binding of what the app's fluid is made of, cell by cell ([`Fluid::mixture`]).
const MIXTURE_BINDING: u32 = 12;
/// What `gas_thickness` is where the app's WGSL has none: as thick as the fluid's viscosity says.
const NO_THICKNESS: &str = "fn gas_thickness(c: vec2<i32>) -> f32 {\n    return 1.0;\n}\n";
/// What `gas_colour` is where the app's WGSL has none: no colour.
const NO_COLOUR: &str =
    "fn gas_colour(p: vec2<f32>) -> vec4<f32> {\n    return vec4<f32>(0.0);\n}\n";
/// A dispatch's group of cells, square.
const GROUP: u32 = 8;

/// The WGSL that writes the grids: their bindings, and each pass's entry point (`cs_` and its
/// name), which runs the solver's function of the same name at the middle of each cell of the
/// grid it writes.
fn entry_points() -> String {
    let mut out = String::new();
    for o in Out::ALL {
        out += &format!(
            "@group(0) @binding({}) var o_{}: texture_storage_2d<{}, write>;\n",
            o.binding(),
            o as u32,
            o.wgsl_format()
        );
    }
    // The coarsest grid's sweeps, all in one pass (solver.wgsl's own entry point).
    out += &format!(
        "const SIM_BOTTOM_SWEEPS: i32 = {BOTTOM_SWEEPS};\n\
         const SIM_BOTTOM_MOST: i32 = {BOTTOM_MOST};\n"
    );
    for pass in Pass::ALL.into_iter().filter(|p| !matches!(p, Pass::Bottom)) {
        let (name, o) = (pass.name(), pass.writes() as u32);
        out += &format!(
            "@compute @workgroup_size({GROUP}, {GROUP})\n\
             fn cs_{name}(@builtin(global_invocation_id) id: vec3<u32>) {{\n\
             \x20   let n = textureDimensions(o_{o});\n\
             \x20   if (id.x >= n.x || id.y >= n.y) {{\n\
             \x20       return;\n\
             \x20   }}\n\
             \x20   textureStore(o_{o}, vec2<i32>(id.xy), \
             {name}(vec4<f32>(vec2<f32>(id.xy) + 0.5, 0.0, 1.0)));\n\
             }}\n"
        );
    }
    out
}

// The grids, by index.
const V: [usize; 2] = [0, 1];
const D: [usize; 2] = [2, 3];
const P: [usize; 2] = [4, 5];
const AUX: usize = 6;
const READ: usize = 7;
/// The spin averaged across x, then down y too: the whirls the force pass keeps spinning.
const WHIRL: [usize; 2] = [8, 9];
/// The colour the gas carries ([`Effects::colour`]): red, green and blue times the gas that is
/// coloured, and that gas.
const TINT: [usize; 2] = [10, 11];
/// The colour shaders read ([`Fluid::colour`]).
const HUE: usize = 12;
/// The mass each cell holds, ρ − 1 (0 at rest): the liquid's depth over its rest depth, or the
/// air's density. Carried as a flux, so its total is kept.
const MASS: [usize; 2] = [13, 14];
/// What friction changes of the flow this step ([`Sim::thicken`]), and a grid to sweep into.
const THICK: [usize; 2] = [15, 16];
/// How far the flow on each cell's sides reaches this step, for the mass's carry.
const REACH: usize = 17;
/// A grid that stays empty: what friction's sweeps start from ([`Sim::sweeps_from_none`]).
const NONE: usize = 18;
/// What the small eddies took, when Swirl and Backscatter are both on (else nothing).
const TAKEN: usize = 19;
const GRIDS: usize = 20;

/// The solver's grids: full floats, so nothing it holds overflows or drifts by rounding. The
/// pressure (now and as the step started) and the gas take only the channels they use: the
/// sweeps read and write the pressure many times a step.
const GRID_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
const PRESSURE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg32Float;
const GAS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
/// The grid shaders read: half floats, which every device filters.
pub(crate) const READ_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// The pressure solve, a multigrid cycle a step: sweeps (each a red and a black half) on each
/// grid on the way down and on the way up, and on the coarsest. One each way is enough with a
/// cycle every step (the last step's pressure is where it starts), and each pass costs.
const SWEEPS: [usize; 2] = [1, 1];
const BOTTOM_SWEEPS: usize = 6;
/// The most cells a coarsest grid has to be swept in one pass ([`Pass::Bottom`], by one
/// workgroup, its pressure twice in the workgroup's memory); a bigger one is swept pass by pass.
const BOTTOM_MOST: u32 = 1024;
/// How far each cell moves past what its neighbours ask: 1, plain Gauss-Seidel, smooths best (the
/// coarser grids settle what spans more than a few cells). The coarsest grid has no coarser one
/// for what spans it (a ring's pressure as a whole, held only by the gas far outside): there the
/// sweeps over-relax.
const OVER_RELAX: f32 = 1.0;
const BOTTOM_OVER_RELAX: f32 = 1.5;
/// A grid gets a coarser one of half the cells while it is at least this many cells across and
/// rows out: the coarsest is about 8 across, where a few sweeps settle it.
const COARSEN_MIN: [u32; 2] = [16, 4];
/// The step squeeze is tuned at, and the first step's length, seconds.
const STEP_REF: f64 = 1.0 / 60.0;
/// The longest step, seconds: a frame slower than this steps this far, and the gas runs a touch
/// slower for it.
const LONGEST_STEP: f64 = 1.0 / 20.0;
/// The app's uniforms go first in the buffer, up to this many bytes; the grid's own follow.
pub const APP_UNIFORMS_MAX: usize = 512;
/// The grid's own uniforms: fourteen `vec4<f32>`, the last a stage's of the gas's blur.
const SIM_BYTES: usize = 224;
/// The buffer holds them once for every pass, and once again for each stage of the gas's blur
/// ([`spread_stages`]), this far apart (what a binding's offset is a multiple of).
const BLOCK_BYTES: usize = 256;
const BUFFER_BYTES: usize = APP_UNIFORMS_MAX + BLOCK_BYTES * (1 + SPREAD_STAGES_MOST);
/// The most a stage may blur by, cells² (a quarter is the edge of what stays smooth), and the most
/// stages: enough for the widest blur a second there is a setting for on the finest grid, a
/// twentieth of a second long.
const SPREAD_A_STAGE: f32 = 0.24;
const SPREAD_STAGES_MOST: usize = 48;
/// Where the step's length over the last step's goes (`k5.z`), for [`Pass::Rescale`].
const RESCALE: usize = APP_UNIFORMS_MAX + 30 * 4;
/// What the uniform buffer holds for a step: the app's own (`app`), the grid's (`block`), and the
/// grid's again for each of the `stages` of the gas's blur, with what that stage does.
fn uniforms(app: &[u8], block: &[f32], stages: usize) -> Vec<u8> {
    let mut bytes = vec![0u8; APP_UNIFORMS_MAX + BLOCK_BYTES * (1 + stages)];
    let n = app.len().min(APP_UNIFORMS_MAX);
    bytes[..n].copy_from_slice(&app[..n]);
    let mut put = |at: usize, v: &[f32]| {
        let v = f32_bytes(v);
        bytes[at..at + v.len()].copy_from_slice(&v);
    };
    put(APP_UNIFORMS_MAX, block);
    for j in 1..=stages {
        let at = APP_UNIFORMS_MAX + j * BLOCK_BYTES;
        put(at, block);
        put(at + STAGE_AT, &spread_stage(j, stages));
    }
    bytes
}

/// Where a stage of the gas's blur goes in the grid's uniforms (`k11`).
const STAGE_AT: usize = 13 * 16;
/// The widest eddies [`Effects::swirl_size`] keeps, cells.
const SWIRL_SIZE_MAX: f32 = 128.0;
/// Cells across, at least and at most; rows out, the same.
const CELLS_MIN: u32 = 8;
const CELLS_MAX: u32 = 2048;
const ROWS_MAX: f32 = 1024.0;
/// A ring's outer radius is at least this much its inner one.
const RING_MIN_RATIO: f32 = 1.05;
/// A gap this long (seconds) starts the clock again instead of catching up.
const GAP_S: f64 = 2.0;

/// How long a step to run at time `t`, if any: one step a frame, as long as the time since the
/// last frame (at most [`LONGEST_STEP`]), so the gas moves in step with the screen and the body
/// drawn on it, and every frame costs the graphics chip the same. (With as many steps a frame as
/// a set rate asked, a chip that couldn't keep up ran one step on a frame and two on the next,
/// each slow frame asked for more, and the frame rate waved.) The first step, and the one after
/// a gap or a jump back in time, is [`STEP_REF`] long: working it out as `t - (t - dt)` lost it
/// to rounding once `t` grew, and then the gas never started.
fn plan(last: Option<f64>, t: f64) -> Option<f64> {
    match last {
        Some(last) if t >= last && t - last < GAP_S => {
            let gap = t - last;
            (gap > 0.0).then(|| gap.min(LONGEST_STEP))
        }
        _ => Some(STEP_REF),
    }
}

/// What the gas does besides flowing: each 0 is off. [`Fluid::step`] steps with these all off but
/// [`Effects::share`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effects {
    /// How fast the flow runs at most, cells a second, where the app knows it (a liquid's, read
    /// back): friction is solved as hard as that needs. `None`: as the fastest flow would.
    pub fastest: Option<f32>,
    /// Nothing reads how fast the fluid swirls (the read grid's w): it is left at 0.
    pub unread_swirl: bool,
    /// How much of the energy drag and the carry's smoothing took that swirl may put back, 0 to 1.
    pub share: f32,
    /// How fast the fluid's pressure waves run, design units a second (the material's: a liquid
    /// layer's √(g d), a gas's speed of sound): where the flow gathers, mass piles up and pushes
    /// back, and the slower the waves, the higher it piles. 0: sealed (waves at once: no cell
    /// ever holds more than it does at rest).
    pub wave: f32,
    /// The same as a share of the gas's old Squeeze, for apps that still set it: 0 none, 1 waves
    /// two cells a step of 1/60 s, 4 half a cell. Used only when [`Effects::wave`] is 0.
    pub squeeze: f32,
    /// How the fluid thins (below 1) or thickens (above) as it is stirred: [`Effects::viscosity`]
    /// times (shear rate / 1 s⁻¹)^(n − 1), a power-law fluid. 1: plain (Newtonian).
    pub flow_index: f32,
    /// How fast flow along a wall slows, a second.
    pub grip: f32,
    /// How fast gas rises along the grid's y (a ring: outward), design units a second² for each
    /// unit of gas, or along [`Effects::lift_way`].
    pub lift: f32,
    /// Which way the gas rises on the screen instead of the grid's y (x right, y down): the way
    /// gravity pulls, say, its length the share of [`Effects::lift`] that way (gravity along the
    /// screen: a phone held up 1, lying flat 0). `None`: the grid's y.
    pub lift_way: Option<[f32; 2]>,
    /// How fast the gas blurs, design units² a second.
    pub spread: f32,
    /// How fast the solid spins round the grid's middle, radians a second (above 0 clockwise on
    /// a screen whose y runs down): it drags the gas along its edge by [`Effects::grip`].
    pub spin: f32,
    /// How thick the flow is, design units² a second: neighbouring flow drags itself alike, so
    /// fine swirls smooth out first (0 none).
    pub viscosity: f32,
    /// How wide the eddies kept spinning are, design units (at least a cell, the finest the grid
    /// holds; 0 that): swirl turns the flow round whirls this wide, so the gas curls in bigger
    /// rolls. A size, not cells: a finer grid draws the same whirls sharper.
    pub swirl_size: f32,
    /// Whether the gas carries the colour its source pours (`gas_colour`), and how fast colours
    /// mix besides the gas's own spread, design units² a second. `None`: no colour (and no cost).
    pub colour: Option<f32>,
    /// How fast the gas settles toward the body ([`Step::body`]) through the air, as fog settles:
    /// design units a second at its edge, slower as 1 / r² further out, at most a fifth of a cell
    /// a step. It is moved across cell sides (never made or lost), comes to rest against the
    /// edge and gathers there in a layer that clings to it. 0: none.
    pub cling: f32,
    /// How deep the layer is over the floor it lies on, design units (0: no floor under it).
    /// The flow is sheared through its depth, 3 × speed / depth at the floor (the flow
    /// parabolic), and a fluid that thickens or thins when sheared ([`Effects::flow_index`])
    /// does so by that too: its viscosity and [`Step::drag`] both, so the floor holds a
    /// thickening layer harder the faster it slides.
    pub depth: f32,
    /// The shear rate a thickening or thinning fluid starts to do so at, as its inverse,
    /// seconds (a Carreau fluid's time): its viscosity is times
    /// (1 + (this × shear rate)²)^((n − 1) / 2), n [`Effects::flow_index`].
    pub shear_time: f32,
    /// The eddy viscosity of a layer's own 3D eddies, too small for the grid, as a length,
    /// design units: a cell's viscosity grows by this × its speed (Elder's depth-averaged
    /// model, [`crate::material::Layer::eddy_mix`]). 0: none.
    pub turbulence: f32,
    /// How much of what [`Effects::turbulence`] takes from the flow comes back as small swirls
    /// where it shears, 0 to 1 (stochastic backscatter: random kicks free of divergence, their
    /// energy that share of the eddies' take).
    pub backscatter: f32,
    /// How wide the swirls the backscatter makes are, cells (at least 3).
    pub backscatter_size: f32,
    /// How far a floor the app feeds rises under a layer, as a share of its rest depth where the
    /// floor is fully up (what the fed grid's fourth float says of each cell, 0 to 1): the
    /// water over it is that much thinner, so a side between cells passes only as much as the
    /// water's depth across it (1: none, a wall to the flow) and it rubs on the floor harder (a
    /// layer's floor drag goes as one over its depth squared). It pushes no water off. 0: no
    /// floor fed.
    pub shallow: f32,
    /// Whether the walls give back what they hold (a liquid's vessel): each wall cell hands the
    /// mass it holds a cell along the way the fed grid's second and third floats say there (a
    /// whole cell across or down, toward the open fluid; none: it keeps it), a cell a step,
    /// until it reaches the open fluid. So a part of the shape that closes gives its fluid back
    /// to the fluid that stays, and a cell that opens starts at rest. Off, a wall holds the mean
    /// of its open neighbours, so a cell a wall leaves starts as the fluid round it.
    pub walls_give_back: bool,
    /// Whether the lift is a tilt: one liquid, as heavy everywhere (a glass tilting), whose
    /// level slopes under the pull until the pressure holds it, the pull going in with the
    /// pressure's push across each cell's sides (sealed: it moves nothing). Off, the lift pulls
    /// each cell by the gas it holds (gas rising where there is more of it).
    pub lift_tilts: bool,
}

impl Default for Effects {
    fn default() -> Effects {
        Effects {
            fastest: None,
            unread_swirl: false,
            share: 1.0,
            wave: 0.0,
            squeeze: 0.0,
            flow_index: 1.0,
            grip: 0.0,
            lift: 0.0,
            lift_way: None,
            spread: 0.0,
            spin: 0.0,
            viscosity: 0.0,
            swirl_size: 0.0,
            colour: None,
            cling: 0.0,
            depth: 0.0,
            shear_time: 1.0,
            turbulence: 0.0,
            backscatter: 0.0,
            backscatter_size: 3.0,
            shallow: 0.0,
            walls_give_back: false,
            lift_tilts: false,
        }
    }
}

/// The most [`Effects::squeeze`] takes.
pub const SQUEEZE_MOST: f32 = 4.0;

/// How soft the flow is to squeeze on a grid of cells `size` design units, stepped `dt`: (h /
/// c dt)², c the speed of its pressure waves ([`Effects::wave`], or the old Squeeze's: two cells a
/// step of [`STEP_REF`] at 1, half a cell at 4). 0: sealed.
/// As stiff as the material is: nothing holds it softer. (A floor here, waves crossing at
/// most ten cells a step, once hid long steps running away: a stiff layer stirred fast in steps
/// of 1/30 s and longer emptied patches of cells, the sides between two empty cells carry
/// nothing, so the pressure couldn't refill the patch within the step and what it asked there
/// was as large as the layer is stiff. The cure is the step's length, the host's to keep: at
/// 1/50 s and shorter a layer whose waves cross 170 cells a step (Gravity 1, 30 mm deep),
/// stays whole.)
fn softness(e: &Effects, size: f32, dt: f32) -> f32 {
    let wave = if e.wave > 0.0 {
        e.wave
    } else if e.squeeze > 0.0 {
        2.0 * size / (e.squeeze.min(SQUEEZE_MOST) * STEP_REF as f32)
    } else {
        return 0.0;
    };
    let cells = wave * dt / size.max(1e-9);
    1.0 / (cells * cells).max(1e-12)
}

/// How friction (the flow's viscosity and drag, solved together for the end of the step) is
/// solved this step: sweeps on the grid, and for a thick fluid on coarser grids too.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Friction {
    /// Sweeps on the grid each time it is visited.
    sweeps: usize,
    /// How many of the pressure solve's coarser grids it goes down to (0: the grid alone).
    levels: usize,
    /// Multigrid cycles.
    cycles: usize,
}

/// The shear rate a thickening fluid's ([`Effects::flow_index`] above 1) friction solve is
/// planned for, a second: about a finger's stir. (How thick each cell is comes from its own
/// shear, whatever it is; this only sets how many sweeps settle it.)
const SHEAR_PLANNED: f32 = 100.0;
/// The fastest flow a friction solve is planned for where the app doesn't say
/// ([`Effects::fastest`]), cells a step: what the eddies' viscosity
/// ([`Effects::turbulence`] × speed) reaches at most is planned at this.
const CARRY_MOST_CELLS: f32 = 16.0;
/// What a friction solve leaves of the error it starts with, at most.
const FRICTION_LEFT: f32 = 0.01;
/// The same where the flow's speed is known ([`Effects::fastest`]): a twentieth of what friction
/// changes in a step is far less than an eighth-bit map shows.
const FRICTION_LEFT_KNOWN: f32 = 0.05;
/// A friction solve's multigrid cycles (each leaves about a tenth), and the sweeps on its
/// coarsest grid.
const FRICTION_CYCLES: usize = 2;
const FRICTION_BOTTOM_SWEEPS: usize = 4;

/// The friction solve for a fluid of viscosity `nu` (design units² a second) and drag `drag` (a
/// second) on cells `cell` design units big, stepped `dt`, with `coarser` coarser grids to use.
/// `None`: no viscosity (drag alone is taken by the forces).
///
/// A sweep settles what spans a cell or two. How far friction reaches in a step is √(ν dt), in
/// cells √a, a = ν dt / h²: a thin fluid's (a well under 1) is settled by a sweep or two; a
/// thick one's reaches many cells and is settled on coarser grids, each with cells twice as big
/// (a quarter the a), down to where a sweep settles it.
fn friction(e: &Effects, drag: f32, cell: f32, dt: f32, coarser: usize) -> Option<Friction> {
    if e.viscosity <= 0.0 && e.turbulence <= 0.0 {
        return None;
    }
    let n = e.flow_index.clamp(0.2, 3.0);
    let thickens = if n > 1.0 {
        let shear = e.shear_time.max(0.0) * SHEAR_PLANNED;
        (1.0 + shear * shear).powf(0.5 * (n - 1.0))
    } else {
        1.0
    };
    // The eddies' viscosity (length × speed) at the fastest a step carries the flow.
    let crossed = e.fastest.map_or(CARRY_MOST_CELLS, |v| {
        (v.max(0.0) * dt).min(CARRY_MOST_CELLS)
    });
    let eddies = e.turbulence.max(0.0) * crossed * cell / dt.max(1e-6);
    let a = (e.viscosity.max(0.0) * thickens + eddies) * dt / (cell * cell).max(1e-12);
    // (A layer on a floor: the forces take its drag, `sim_force`.)
    let solved = if e.depth > 0.0 { 0.0 } else { drag.max(0.0) };
    let hold = 1.0 + solved * dt;
    // What a sweep leaves of the error: the square of what its neighbours give a cell.
    let left = (4.0 * a / (hold + 4.0 * a)).powi(2);
    let sweeps = if left < 1e-6 {
        1.0
    } else {
        let most = if e.fastest.is_some() {
            FRICTION_LEFT_KNOWN
        } else {
            FRICTION_LEFT
        };
        (most.ln() / left.ln()).ceil().max(1.0)
    };
    if sweeps <= 3.0 || coarser == 0 {
        return Some(Friction {
            sweeps: sweeps.min(FRICTION_BOTTOM_SWEEPS as f32) as usize,
            levels: 0,
            cycles: 1,
        });
    }
    // Coarser grids until a cell's neighbours give it less than it holds itself.
    let levels = ((4.0 * a / hold).ln() / 4f32.ln()).ceil().max(1.0) as usize;
    Some(Friction {
        sweeps: 1,
        levels: levels.min(coarser),
        cycles: FRICTION_CYCLES,
    })
}

/// How many stages the gas's blur takes to go as wide as `e` asks in a step of `dt` seconds on
/// cells `cell` wide: `s` of them reach (s² + s) / 2 times what one does. None where nothing
/// blurs, or where the gas is made anew each step (`fade` a second: a liquid's, the same
/// everywhere).
fn spread_stages(e: &Effects, fade: f32, cell: f32, dt: f32) -> usize {
    let eddies = if e.turbulence > 0.0 { EDDIES_MOST } else { 0.0 };
    let spread = e.spread.max(0.0) + e.colour.unwrap_or(0.0).max(0.0);
    let wide = spread * dt / (cell * cell).max(1e-12) + eddies;
    if wide <= 0.0 || fade * dt > MADE_ANEW {
        return 0;
    }
    let s = (0.25 + 2.0 * wide / SPREAD_A_STAGE).sqrt() - 0.5;
    let s = (s - 1e-3).ceil().max(1.0) as usize;
    // Three grids take turns: one that ends in the borrowed one goes on for a stage.
    (s + usize::from(s % 3 == 2)).min(SPREAD_STAGES_MOST)
}

/// The most of a cell the gas's small eddies blur in a step (solver.wgsl's SIM_EDDIES_MOST).
const EDDIES_MOST: f32 = 0.24;
/// How many times over a gas fades in a step to be made anew each step (e^−16: nothing left).
const MADE_ANEW: f32 = 16.0;

/// Stage `j` of `s` (from 1) of the gas's blur: what it keeps of the stage before and of the one
/// before that, and the share of the step it blurs by (the first-order Runge-Kutta-Legendre
/// scheme, Meyer, Balsara and Aslam 2012).
fn spread_stage(j: usize, s: usize) -> [f32; 3] {
    let (j, s) = (j as f32, s as f32);
    let mu = (2.0 * j - 1.0) / j;
    [mu, (1.0 - j) / j, mu * 2.0 / (s * s + s)]
}

/// Cells across a grid `w` by `h` design units with cells `cell` big, at most `most` cells in
/// all: the liquid's grid rule (too many, and the cells grow). For [`Step::cells`].
pub fn cells_across(w: f32, h: f32, cell: f32, most: f32) -> u32 {
    let wanted = w / cell.max(0.1);
    let fit = (most.max(1.0) * w / h.max(1.0)).sqrt();
    wanted.min(fit).round().max(1.0) as u32
}

/// One step's settings, from the app.
pub struct Step {
    /// The bytes of the app's binding 0, at most [`APP_UNIFORMS_MAX`].
    pub uniforms: Vec<u8>,
    /// The grid's rectangle in design units.
    pub rect: [f32; 4],
    /// A ring's inner and outer radius, round the rectangle's centre.
    pub ring: Option<[f32; 2]>,
    pub cells: u32,
    pub swirl: f32,
    pub fade: f32,
    pub drag: f32,
    /// The solid body in the gas, if it moves: its centre and radius in design units, frame by
    /// frame. The grid stays where it is, like the air; the engine tells from frame to frame how
    /// the body slides and grows, and its edge pushes the gas by that (and spins by
    /// [`Effects::spin`]). Where it is solid is the app's to say, in `gas_source`.
    pub body: Option<[f32; 3]>,
}

impl Step {
    /// The ring's radii as stepped: the inner at least 1, the outer a little past it.
    fn ring(&self) -> Option<[f32; 2]> {
        self.ring.map(|[a, b]| {
            let inner = a.max(1.0);
            [inner, b.max(inner * RING_MIN_RATIO)]
        })
    }

    /// Cells across and rows out. A ring's cells are square: as many rows as a cell's width fits
    /// in the log of the radii's ratio.
    /// The cells stay square: a grid too tall for [`ROWS_MAX`] rows gets fewer cells across. (Its
    /// rows cut short, the cells were squashed: the gas no longer lined up with what it is round,
    /// a tall stage's at its bottom by a sixth at Goo lab's finest detail.)
    fn size(&self) -> [u32; 2] {
        let tall = match self.ring() {
            Some([a, b]) => (b / a).ln() / std::f32::consts::TAU,
            None => self.rect[3] / self.rect[2].max(1e-3),
        };
        let most = (ROWS_MAX / tall.max(1e-6)).floor().max(CELLS_MIN as f32) as u32;
        let cells = self.cells.clamp(CELLS_MIN, CELLS_MAX).min(most);
        let rows = tall * cells as f32;
        [cells, rows.round().clamp(CELLS_MIN as f32, ROWS_MAX) as u32]
    }

    /// The smallest cell of a grid `size`, design units (a ring's are smallest at its inner edge).
    fn cell(&self, size: [u32; 2]) -> f32 {
        match self.ring() {
            Some([a, _]) => a * std::f32::consts::TAU / size[0] as f32,
            None => self.rect[2] / size[0] as f32,
        }
    }

    /// How many cells of a grid `size` wide the eddies [`Effects::swirl_size`] keeps spinning are.
    fn swirl_cells(&self, e: &Effects, size: [u32; 2]) -> f32 {
        (e.swirl_size / self.cell(size).max(1e-6)).clamp(1.0, SWIRL_SIZE_MAX)
    }

    /// Whether what the small eddies take is kept apart from what the carry smooths away: where
    /// both are put back, the one by Backscatter and the other by Swirl.
    fn keeps_taken(&self, e: &Effects) -> bool {
        self.swirl > 0.0 && e.backscatter > 0.0 && e.turbulence > 0.0
    }

    /// The grid's own uniforms for a grid `size` stepped `dt` seconds; `friction`: drag is
    /// solved with the viscosity ([`friction`]).
    fn sim_block(
        &self,
        e: &Effects,
        m: &Motion,
        size: [u32; 2],
        dt: f32,
        friction: bool,
    ) -> [f32; 56] {
        let r = self.rect;
        let (corner, ring_k) = match self.ring() {
            Some([a, b]) => (
                [r[0] + r[2] / 2.0, r[1] + r[3] / 2.0],
                [1.0, a, b, (b / a).ln()],
            ),
            None => ([r[0], r[1]], [0.0; 4]),
        };
        [
            size[0] as f32,
            size[1] as f32,
            dt,
            r[2] / size[0] as f32,
            corner[0],
            corner[1],
            r[2],
            r[3],
            self.swirl.max(0.0),
            self.fade.max(0.0),
            self.drag.max(0.0),
            e.share.clamp(0.0, 1.0),
            ring_k[0],
            ring_k[1],
            ring_k[2],
            ring_k[3],
            softness(e, r[2] / size[0] as f32, dt),
            m.grow,
            e.grip.max(0.0),
            e.lift,
            e.spread.max(0.0),
            OVER_RELAX,
            m.moving[0],
            m.moving[1],
            e.spin,
            BOTTOM_OVER_RELAX,
            coarser(size, self.ring().is_some())
                .last()
                .map_or(0.0, |s| s[0] as f32),
            e.viscosity.max(0.0),
            m.centre[0],
            m.centre[1],
            0.0,
            self.swirl_cells(e, size),
            e.lift_way.map_or(0.0, |w| w[0]),
            e.lift_way.map_or(0.0, |w| w[1]),
            if e.lift_way.is_some() { 1.0 } else { 0.0 },
            e.colour.unwrap_or(0.0).max(0.0),
            e.cling.max(0.0),
            self.body.map_or(0.0, |b| b[2].max(0.0)),
            e.flow_index.clamp(0.2, 3.0),
            if friction { 1.0 } else { 0.0 },
            if e.depth > 0.0 { 3.0 / e.depth } else { 0.0 },
            e.shear_time.max(0.0),
            e.turbulence.max(0.0),
            e.backscatter.clamp(0.0, 2.0),
            e.backscatter_size.max(3.0),
            0.0,
            0.0,
            0.0,
            e.shallow.clamp(0.0, 1.0),
            if self.keeps_taken(e) { 1.0 } else { 0.0 },
            if e.walls_give_back { 1.0 } else { 0.0 },
            if e.lift_tilts { 1.0 } else { 0.0 },
            1.0,
            0.0,
            1.0,
            if e.unread_swirl { 1.0 } else { 0.0 },
        ]
    }
}

/// How long the backscatter's small swirls keep their way, seconds: its noise drifts from one
/// to a new one over this, as an eddy a layer's depth across turns over (a few millimetres at a
/// few centimetres a second). A noise new every step flickered, and kicked hard enough to rip a
/// deep layer.
const SCATTER_TIME: f32 = 0.2;

/// One fluid's grids and passes.
struct Sim {
    size: [u32; 2],
    ring: bool,
    views: Vec<wgpu::TextureView>,
    grids: Vec<wgpu::Texture>,
    pipelines: Vec<wgpu::ComputePipeline>,
    uniforms: wgpu::Buffer,
    /// The app's uniforms' size, bytes (its binding's size).
    app_bytes: u64,
    /// Bind groups by the grids a pass reads, the one it writes and its stage (0, or the gas's
    /// blur's).
    binds: HashMap<([usize; 3], usize, usize), wgpu::BindGroup>,
    v: usize,
    d: usize,
    p: usize,
    /// Which of [`MASS`] holds the mass now.
    m: usize,
    /// The time of the last step, seconds.
    last: Option<f64>,
    /// How long the last step was, seconds.
    dt: Option<f64>,
    /// Whether the last step's fluid could be packed ([`Effects::wave`] above 0).
    squeezable: bool,
    /// The last step's softness times its length (what its pressure was scaled by).
    soft_dt: f32,
    /// Steps taken, for the status.
    steps: u64,
    /// How far the backscatter's noise has drifted, in [`SCATTER_TIME`]s.
    scatter: f64,
    /// When the fluid last stepped and where its body was then ([`Step::body`]), to tell how
    /// the body moves.
    was: Option<(f64, [f32; 3])>,
    /// The pressure solve's coarser grids, finest first.
    levels: Vec<Level>,
    /// Passes in its last step (see [`Run::passes`]).
    passes: u32,
    /// What the app fed it ([`Fluid::feed`]): one texel a cell, or one empty texel.
    feed: wgpu::Texture,
    feed_view: wgpu::TextureView,
    /// Whether the last step carried colour ([`Effects::colour`]).
    coloured: bool,
    /// Which of [`TINT`] holds the colour now.
    t: usize,
}

/// One of the pressure solve's coarser grids: its pressure (and a grid to sweep into) and its
/// aux (what the finer grid left unsettled, and how solid), by index.
#[derive(Clone, Copy)]
struct Level {
    p: [usize; 2],
    aux: usize,
    /// A grid of its size that stays empty: what its sweeps start from
    /// ([`Sim::sweeps_from_none`]).
    none: usize,
}

/// The sizes of the pressure solve's coarser grids for a grid of `size`, finest first: each half
/// the one before, down to a few cells. An odd count's last row or column is a coarser cell of
/// its own (half inside the grid), so every cell has a coarser one: left with none, what the
/// sweeps left unsettled there reached no coarser grid, and a sealed liquid ran away beside its
/// wall. A ring's cells join up round it, so its grids stop halving at an odd count across.
fn coarser(size: [u32; 2], ring: bool) -> Vec<[u32; 2]> {
    let mut out = Vec::new();
    let mut s = size;
    while s[0] >= COARSEN_MIN[0] && s[1] >= COARSEN_MIN[1] && !(ring && s[0] % 2 == 1) {
        s = [s[0].div_ceil(2), s[1].div_ceil(2)];
        out.push(s);
    }
    out
}

/// How the body in the gas moves between frames.
#[derive(Default)]
struct Motion {
    /// Its centre now, design units.
    centre: [f32; 2],
    /// Its centre's velocity, design units a second.
    moving: [f32; 2],
    /// How fast it grows: its radius's log, a second.
    grow: f32,
}

impl Motion {
    /// From where the body was (`was`, at a time) to where it is (`now`, at `t`), over `ran`
    /// seconds of steps: the time the gas runs for, not the clock's, so the gas feels the body
    /// move exactly as far as it did (frames and steps don't line up: at 120 Hz a frame runs 0 or
    /// 1 steps). A gap (the first frame, the screen off) counts as still: the body jumped, it
    /// didn't sweep through the gas.
    fn between(was: Option<(f64, [f32; 3])>, t: f64, now: [f32; 3], ran: f32) -> Motion {
        let centre = [now[0], now[1]];
        match was {
            Some((then, p)) if t > then && t - then < GAP_S && ran > 0.0 => Motion {
                centre,
                moving: [(now[0] - p[0]) / ran, (now[1] - p[1]) / ran],
                grow: (now[2] / p[2].max(1e-6)).max(1e-6).ln() / ran,
            },
            _ => Motion {
                centre,
                ..Motion::default()
            },
        }
    }
}

/// A fluid made for a key: its grids, or why its WGSL didn't compile.
type Made = Result<Sim, String>;

/// The solver's shared parts, and each fluid by key.
pub struct Fluid {
    /// The bindings and pipeline layout of the passes that write each kind of grid, by [`Out`].
    layouts: Vec<(wgpu::BindGroupLayout, wgpu::PipelineLayout)>,
    sims: HashMap<String, Made>,
    /// Each fluid's passes, compiled once for its source: a new grid size makes only new grids
    /// (a phone's graphics chip takes seconds to compile them all, Swipely 2026-12-15).
    programs: HashMap<String, (String, Vec<wgpu::ComputePipeline>)>,
    /// How many times a fluid's passes were compiled ([`Fluid::compiled`]).
    compiled: u32,
    /// What each fluid is fed next step ([`Fluid::feed`]): the grid's size and its cells' four
    /// floats, row by row.
    feeds: HashMap<String, ([u32; 2], Vec<f32>)>,
    /// The picture each fluid's source reads ([`Fluid::picture`]), and one empty one for the rest.
    pictures: HashMap<String, wgpu::TextureView>,
    no_picture: wgpu::TextureView,
    sampler: wgpu::Sampler,
    /// What each fluid is made of, a texel a cell ([`Fluid::mixture`]), and one empty one for the
    /// rest.
    mixtures: HashMap<String, wgpu::TextureView>,
    no_mixture: wgpu::TextureView,
    /// Its steps' commands are kept for the caller to submit with its own ([`Fluid::hold`]).
    hold: bool,
    held: Vec<wgpu::CommandBuffer>,
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn grid_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn out_entry(o: Out) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: o.binding(),
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format: o.format(),
            view_dimension: wgpu::TextureViewDimension::D2,
        },
        count: None,
    }
}

impl Fluid {
    pub fn new(device: &wgpu::Device) -> Fluid {
        let layouts = Out::ALL
            .iter()
            .map(|&o| {
                let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("fluid"),
                    entries: &[
                        uniform_entry(0),
                        uniform_entry(1),
                        grid_entry(2),
                        grid_entry(3),
                        grid_entry(4),
                        out_entry(o),
                        grid_entry(FEED_BINDING),
                        wgpu::BindGroupLayoutEntry {
                            binding: PICTURE_BINDING,
                            visibility: wgpu::ShaderStages::COMPUTE,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: PICTURE_SAMPLER_BINDING,
                            visibility: wgpu::ShaderStages::COMPUTE,
                            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                            count: None,
                        },
                        grid_entry(MIXTURE_BINDING),
                    ],
                });
                let pipeline = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("fluid"),
                    bind_group_layouts: &[Some(&layout)],
                    immediate_size: 0,
                });
                (layout, pipeline)
            })
            .collect();
        let no_picture = picture_texture(device, [1, 1]).create_view(&Default::default());
        let no_mixture =
            grid(device, [1, 1], wgpu::TextureFormat::Rgba16Float).create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("fluid picture"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Fluid {
            layouts,
            sims: HashMap::new(),
            programs: HashMap::new(),
            compiled: 0,
            feeds: HashMap::new(),
            pictures: HashMap::new(),
            no_picture,
            sampler,
            mixtures: HashMap::new(),
            no_mixture,
            hold: false,
            held: Vec::new(),
        }
    }

    /// Keeps each step's commands ([`Fluid::take_held`]) instead of submitting them, so a caller
    /// submits them with its own after them: one submission a step. Only for a step whose
    /// uniforms nothing else writes before that submission (one step of a fluid at a time).
    pub fn hold(&mut self, on: bool) {
        self.hold = on;
    }

    /// The steps' commands kept since the last call, oldest first.
    pub fn take_held(&mut self) -> std::vec::Drain<'_, wgpu::CommandBuffer> {
        self.held.drain(..)
    }

    /// Hands fluid `key` what it is made of, a texel a cell of its box grid (any float format),
    /// which its WGSL reads with `sim_mixture(c)` and may use in `gas_source` and
    /// `fn gas_thickness(c: vec2<i32>) -> f32` (how many times thicker than its viscosity the
    /// fluid is in cell `c`: both its viscosity and the floor's drag). Kept until handed another;
    /// `None` takes it away (reads 0).
    pub fn mixture(&mut self, key: &str, mixture: Option<&wgpu::Texture>) {
        match mixture {
            Some(t) => {
                self.mixtures
                    .insert(key.to_owned(), t.create_view(&Default::default()));
            }
            None => {
                self.mixtures.remove(key);
            }
        }
        if let Some(Ok(sim)) = self.sims.get_mut(key) {
            sim.binds.clear();
        }
    }

    /// Hands fluid `key`'s source a picture, `size` pixels of sRGB rgba bytes row by row, which
    /// its WGSL reads with `sim_picture(uv)` (uv 0 to 1 across and down; linear colour, straight
    /// alpha; outside it the edge's). Kept until handed another; `None` takes it away (reads
    /// nothing: 0).
    pub fn picture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        picture: Option<([u32; 2], &[u8])>,
    ) {
        match picture {
            Some((size, rgba)) if size[0] > 0 && size[1] > 0 => {
                let need = (size[0] * size[1] * 4) as usize;
                if rgba.len() < need {
                    return;
                }
                let tex = picture_texture(device, size);
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &rgba[..need],
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(size[0] * 4),
                        rows_per_image: None,
                    },
                    wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                );
                self.pictures
                    .insert(key.to_owned(), tex.create_view(&Default::default()));
            }
            _ => {
                self.pictures.remove(key);
            }
        }
        if let Some(Ok(sim)) = self.sims.get_mut(key) {
            sim.binds.clear();
        }
    }

    /// The colour fluid `key`'s gas carries, for shaders, once a step has carried it
    /// ([`Effects::colour`]): red, green, blue (linear, the gas's colours mixed where they met)
    /// and how much of the gas there is coloured, 0 to 1 (the rest is the gas's own).
    pub fn colour(&self, key: &str) -> Option<&wgpu::Texture> {
        let sim = self.sims.get(key)?.as_ref().ok()?;
        (sim.last.is_some() && sim.coloured).then(|| &sim.grids[HUE])
    }

    /// Each fluid's grid and steps so far, one line each (the key up to its first `|`).
    pub fn status(&self) -> String {
        let mut out: Vec<String> = self
            .sims
            .iter()
            .map(|(key, sim)| {
                let name = key.split('|').next().unwrap_or(key);
                match sim {
                    Ok(s) => format!(
                        "Gas {name}: {}×{} cells{}, {} steps of {} passes, at {:.1} s",
                        s.size[0],
                        s.size[1],
                        if s.ring { " (ring)" } else { "" },
                        s.steps,
                        s.passes,
                        s.last.unwrap_or(0.0)
                    ),
                    Err(_) => format!("Gas {name}: didn't compile"),
                }
            })
            .collect();
        out.sort();
        out.join("\n")
    }

    /// The grid shaders read for fluid `key` (density, flow, and how fast it swirls either way
    /// round, over each cell and the four beside it), once it has stepped.
    pub fn read(&self, key: &str) -> Option<&wgpu::Texture> {
        let sim = self.sims.get(key)?.as_ref().ok()?;
        sim.last.map(|_| &sim.grids[READ])
    }

    /// The mass each cell of fluid `key` holds past its rest, ρ − 1 (R32Float; a wall holds its
    /// open neighbours' mean), once it has stepped: the total over open cells is what the fluid
    /// keeps.
    pub fn mass(&self, key: &str) -> Option<&wgpu::Texture> {
        let sim = self.sims.get(key)?.as_ref().ok()?;
        sim.last.map(|_| &sim.grids[MASS[sim.m]])
    }

    /// What fluid `key` was last fed ([`Fluid::feed`]), on the card: one texel a cell, or one
    /// empty texel.
    pub fn fed(&self, key: &str) -> Option<&wgpu::Texture> {
        Some(&self.sims.get(key)?.as_ref().ok()?.feed)
    }

    /// Feeds fluid `key` for its next step: four floats a cell (`size` its grid's cells across and
    /// down, row by row), read in its WGSL by `sim_feed` (what pushes it, where it is solid, ...:
    /// the app's to say). Kept until fed again; a grid of another size reads nothing.
    pub fn feed(&mut self, key: &str, size: [u32; 2], cells: Vec<f32>) {
        self.feeds.insert(key.to_owned(), (size, cells));
    }

    /// Steps fluid `key` up to time `t` (seconds) with no [`Effects`] but swirl's. `wgsl` is the
    /// app's part of its shader. The error, the first time its shader doesn't compile.
    pub fn step(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        wgsl: &str,
        s: &Step,
        t: f64,
    ) -> Result<(), String> {
        self.step_with(device, queue, key, wgsl, s, &Effects::default(), t)
    }

    /// [`Fluid::step`] with effects `e`.
    #[allow(clippy::too_many_arguments)]
    pub fn step_with(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        wgsl: &str,
        s: &Step,
        e: &Effects,
        t: f64,
    ) -> Result<(), String> {
        let size = s.size();
        let ring = s.ring().is_some();
        let fresh = !matches!(self.sims.get(key),
            Some(Ok(sim)) if sim.size == size && sim.ring == ring);
        if fresh && !matches!(self.sims.get(key), Some(Err(_))) {
            let made = self
                .program(device, key, wgsl)
                .and_then(|p| self.make(device, p, size, ring, s.uniforms.len()));
            let failed = made.as_ref().err().cloned();
            self.sims.insert(key.to_owned(), made);
            if let Some(e) = failed {
                return Err(e);
            }
        }
        let Some(Ok(sim)) = self.sims.get_mut(key) else {
            return Ok(());
        };
        if let Some((at, cells)) = self.feeds.remove(key) {
            sim.take_feed(device, queue, at, &cells);
        }
        let Some(dt) = plan(sim.last, t) else {
            return Ok(());
        };
        sim.last = Some(t);
        // The pressure is a push over a step: the sweeps start from the last step's, scaled to
        // this step's length. (Read as it was, a step a tenth as long took a push ten times too
        // big, and the fluid packed without bound and vanished.)
        // Sealed, the pressure is what takes the flow's packing away, whatever the step; a fluid
        // that turns from sealed to squeezable or back starts its pressure afresh. Squeezable, it
        // is how packed the fluid is, ρ' c² dt (`softness` is (h / c dt)², so c² dt = h² /
        // (softness dt)): a step of another length, or at another softness, rescales it. That
        // holds for what spans many cells; what spans a cell or two the sweeps settle as the
        // packing's own push, ρ' h² / dt, which scales the other way (dt before over dt now). Each
        // part of the pressure lies between those two scalings, so it starts from the smaller of
        // them: never more than it will come to anywhere, so a short step's pressure is never
        // read as a long one's push. (Started from the first alone, a step of 25 ms after one of
        // 0.2 ms took 125 times the pressure its cell-sized parts come to, and in near-empty
        // cells beside a swiped record the push threw the gas at 15,000 units a second; at times
        // it never came back.)
        let soft = softness(e, s.rect[2] / size[0] as f32, dt as f32);
        let squeezable = soft > 0.0;
        let soft_dt = soft * dt as f32;
        let rescale = match sim.dt {
            Some(_) if squeezable != sim.squeezable => 0.0,
            Some(last) if squeezable => (sim.soft_dt / soft_dt).min(last as f32 / dt as f32),
            _ => 1.0,
        };
        // A fluid that starts, or starts afresh: its eddies have taken nothing yet to give back.
        let starts = sim.dt.is_none();
        sim.soft_dt = soft_dt;
        sim.squeezable = squeezable;
        sim.dt = Some(dt);
        sim.steps += 1;
        let motion = match s.body {
            Some(body) => {
                let m = Motion::between(sim.was, t, body, dt as f32);
                sim.was = Some((t, body));
                m
            }
            None => {
                // No body: a solid the app draws stays put, and spins round the grid's middle.
                sim.was = None;
                let r = s.rect;
                Motion {
                    centre: [r[0] + r[2] / 2.0, r[1] + r[3] / 2.0],
                    ..Motion::default()
                }
            }
        };

        let stages = spread_stages(e, s.fade, s.cell(size), dt as f32);
        let friction = friction(e, s.drag, s.cell(size), dt as f32, sim.levels.len());
        let mut block = s.sim_block(e, &motion, size, dt as f32, friction.is_some());
        // The backscatter's noise drifts on smoothly in time: it is two noises' blend, a new
        // noise every SCATTER_TIME (their dice), and the share of that time this step is.
        sim.scatter = (sim.scatter + f64::from(dt as f32) / f64::from(SCATTER_TIME)) % 65_536.0;
        block[45] = sim.scatter.floor() as f32;
        block[46] = sim.scatter.fract() as f32;
        block[47] = dt as f32 / SCATTER_TIME;
        if starts && s.keeps_taken(e) {
            block[43] = 0.0;
        }
        block[(RESCALE - APP_UNIFORMS_MAX) / 4] = rescale;
        queue.write_buffer(&sim.uniforms, 0, &uniforms(&s.uniforms, &block, stages));

        // Colour starts afresh each time it is turned on: what it held is long gone with the gas.
        let colour = e.colour.is_some();
        if colour && !sim.coloured {
            for i in TINT {
                sim.grids[i] = grid(device, size, GRID_FORMAT);
                sim.views[i] = sim.grids[i].create_view(&Default::default());
            }
            sim.binds.clear();
        }
        sim.coloured = colour;
        let picture = self.pictures.get(key).unwrap_or(&self.no_picture);
        let mixture = self.mixtures.get(key).unwrap_or(&self.no_mixture);
        let mut run = Run::new(device, &self.layouts, picture, &self.sampler, mixture);
        let does = Does {
            sink: e.cling > 0.0 && s.body.is_some(),
            friction,
            taken: s.keeps_taken(e),
            stages,
        };
        sim.step_once(&mut run, &does);
        sim.passes = run.passes;
        run.pass_with(sim, Pass::Out, [D[sim.d], V[sim.v], MASS[sim.m]], READ);
        if self.hold {
            self.held.push(run.finish());
        } else {
            queue.submit([run.finish()]);
        }
        Ok(())
    }

    /// Fluid `key` carried by place from the grid it lies on onto one of `size` cells that lies on
    /// it as `m` says (`with` set to it): its flow, mass and pressure go on where they were, or
    /// all come to rest ([`regrid::Move::still`]). Recorded into `encoder`, which goes to the card
    /// before the fluid's next feed. Nothing to do before its first step.
    fn regrid(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        with: &regrid::Regrid,
        key: &str,
        size: [u32; 2],
        m: &regrid::Move,
    ) {
        use regrid::Carried;
        let Some(Ok(was)) = self.sims.get(key) else {
            return;
        };
        let mut new = if was.size == size {
            None
        } else {
            match self.make(
                device,
                was.pipelines.clone(),
                size,
                was.ring,
                was.app_bytes as usize,
            ) {
                Ok(sim) => Some(sim),
                Err(_) => return,
            }
        };
        // On a grid of the same size, into the other grid of each pair (and by way of a spare).
        let to = new.as_ref().unwrap_or(was);
        let (v, p, mass) = match &new {
            Some(_) => (0, 0, 0),
            None => (1 - was.v, 1 - was.p, 1 - was.m),
        };
        for (what, from, into) in [
            (Carried::Flow, V[was.v], V[v]),
            (Carried::Push, P[was.p], P[p]),
            (Carried::Mass, MASS[was.m], MASS[mass]),
            (Carried::Aux, AUX, REACH),
        ] {
            let grids = [&was.grids[from], &was.feed, &to.grids[into]];
            with.carry(device, encoder, what, grids);
        }
        encoder.copy_texture_to_texture(
            to.grids[REACH].as_image_copy(),
            to.grids[AUX].as_image_copy(),
            to.grids[AUX].size(),
        );
        if let Some(sim) = &mut new {
            sim.last = was.last;
            sim.dt = was.dt;
            sim.squeezable = was.squeezable;
            sim.soft_dt = was.soft_dt;
            sim.steps = was.steps;
            sim.scatter = was.scatter;
        }
        if let Some(sim) = new {
            self.sims.insert(key.to_owned(), Ok(sim));
        }
        let Some(Ok(sim)) = self.sims.get_mut(key) else {
            return;
        };
        (sim.v, sim.p, sim.m) = (v, p, mass);
        // The softness goes by a cell's size: the same fluid's on this grid.
        sim.soft_dt *= m.ratio * m.ratio;
        if m.still {
            sim.dt = None;
        }
    }

    /// How many times a fluid's passes were compiled: once a fluid, whatever sizes it runs at.
    pub fn compiled(&self) -> u32 {
        self.compiled
    }

    /// Fluid `key`'s passes for source `wgsl`: compiled the first time, and again only when its
    /// source changes.
    fn program(
        &mut self,
        device: &wgpu::Device,
        key: &str,
        wgsl: &str,
    ) -> Result<Vec<wgpu::ComputePipeline>, String> {
        if let Some((src, pipelines)) = self.programs.get(key) {
            if src == wgsl {
                return Ok(pipelines.clone());
            }
        }
        let no_colour = if wgsl.contains("fn gas_colour(") {
            ""
        } else {
            NO_COLOUR
        };
        let no_thickness = if wgsl.contains("fn gas_thickness(") {
            ""
        } else {
            NO_THICKNESS
        };
        let code = format!(
            "{HEAD}\n{wgsl}\n{no_colour}\n{no_thickness}\n{SOLVER}\n{}",
            entry_points()
        );
        let checked = |make: &dyn Fn() -> wgpu::ComputePipeline| {
            let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let made = make();
            match pollster_block_on(scope.pop()) {
                Some(e) => Err(format!("fluid {key} didn't compile: {e}")),
                None => Ok(made),
            }
        };
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(key),
            source: wgpu::ShaderSource::Wgsl(code.into()),
        });
        if let Some(e) = pollster_block_on(scope.pop()) {
            return Err(format!("fluid {key} didn't compile: {e}"));
        }
        let pipelines = side_by_side(&Pass::ALL, |&pass| {
            checked(&|| self.pipeline(device, &module, pass))
        });
        let pipelines = pipelines.into_iter().collect::<Result<Vec<_>, _>>()?;
        self.compiled += 1;
        self.programs
            .insert(key.to_owned(), (wgsl.to_owned(), pipelines.clone()));
        Ok(pipelines)
    }

    /// A fluid of `size` (a ring or not) running passes `pipelines`: its grids, all fresh.
    fn make(
        &self,
        device: &wgpu::Device,
        pipelines: Vec<wgpu::ComputePipeline>,
        size: [u32; 2],
        ring: bool,
        app_bytes: usize,
    ) -> Made {
        let mut grids: Vec<wgpu::Texture> = (0..GRIDS)
            .map(|i| {
                grid(
                    device,
                    size,
                    match i {
                        READ | HUE => READ_FORMAT,
                        _ if P.contains(&i) || THICK.contains(&i) || i == NONE || i == WHIRL[1] => {
                            PRESSURE_FORMAT
                        }
                        _ if D.contains(&i) || MASS.contains(&i) || i == WHIRL[0] || i == TAKEN => {
                            GAS_FORMAT
                        }
                        _ => GRID_FORMAT,
                    },
                )
            })
            .collect();
        let mut levels = Vec::new();
        for s in coarser(size, ring) {
            let at = grids.len();
            grids.push(grid(device, s, PRESSURE_FORMAT));
            grids.push(grid(device, s, PRESSURE_FORMAT));
            grids.push(grid(device, s, GRID_FORMAT));
            grids.push(grid(device, s, PRESSURE_FORMAT));
            levels.push(Level {
                p: [at, at + 1],
                aux: at + 2,
                none: at + 3,
            });
        }
        let views = grids
            .iter()
            .map(|g| g.create_view(&Default::default()))
            .collect();
        let feed = grid(device, [1, 1], GRID_FORMAT);
        let feed_view = feed.create_view(&Default::default());
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluid"),
            size: BUFFER_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // A binding's size is a whole number of 16-byte rows.
        let app_bytes = (app_bytes.clamp(16, APP_UNIFORMS_MAX) as u64).div_ceil(16) * 16;
        Ok(Sim {
            size,
            ring,
            views,
            grids,
            pipelines,
            uniforms,
            app_bytes,
            binds: HashMap::new(),
            v: 0,
            d: 0,
            p: 0,
            m: 0,
            last: None,
            dt: None,
            squeezable: false,
            soft_dt: 0.0,
            steps: 0,
            scatter: 0.0,
            was: None,
            levels,
            passes: 0,
            feed,
            feed_view,
            coloured: false,
            t: 0,
        })
    }

    fn pipeline(
        &self,
        device: &wgpu::Device,
        module: &wgpu::ShaderModule,
        pass: Pass,
    ) -> wgpu::ComputePipeline {
        device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(pass.name()),
            layout: Some(&self.layouts[pass.writes() as usize].1),
            module,
            entry_point: Some(&format!("cs_{}", pass.name())),
            compilation_options: Default::default(),
            cache: None,
        })
    }
}

fn grid(device: &wgpu::Device, size: [u32; 2], format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fluid grid"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        // Copied out too: tests read the grid back.
        usage: wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// A picture for a source to read: sRGB bytes, read as linear colour.
fn picture_texture(device: &wgpu::Device, size: [u32; 2]) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fluid picture"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// Floats as their bytes, little-endian as the card reads them.
fn f32_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// What `make` makes of each of `items`, in their order, made on as many threads as there are
/// cores: a pass takes Windows' shader compilers a tenth of a second and more, and the liquid has
/// some fifty (one after another they took 7 s of every start of Oryx's goo).
fn side_by_side<T: Sync, M: Send>(items: &[T], make: impl Fn(&T) -> M + Sync) -> Vec<M> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        let mut made = Vec::new();
        loop {
            let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(item) = items.get(k) else {
                return made;
            };
            made.push((k, make(item)));
        }
    };
    let mut made = std::thread::scope(|s| {
        let others: Vec<_> = (1..cores.min(items.len())).map(|_| s.spawn(work)).collect();
        let mut made = work();
        for o in others {
            match o.join() {
                Ok(m) => made.extend(m),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        made
    });
    made.sort_by_key(|m| m.0);
    made.into_iter().map(|m| m.1).collect()
}

/// `side_by_side`, for as many as the array holds.
fn all_of<T: Sync, M: Send, const N: usize>(
    items: [T; N],
    make: impl Fn(&T) -> M + Sync,
) -> [M; N] {
    let made = side_by_side(&items, make);
    made.try_into()
        .unwrap_or_else(|_| unreachable!("one for each"))
}

/// Waits for a future that is ready at once (wgpu's error scopes on native).
fn pollster_block_on<F: std::future::Future>(f: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut f = std::pin::pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = f.as_mut().poll(&mut cx) {
            return out;
        }
        std::thread::yield_now();
    }
}

/// What a frame's passes are recorded with: one compute pass, each of the solver's passes a
/// dispatch in it.
struct Run<'a> {
    device: &'a wgpu::Device,
    layouts: &'a [(wgpu::BindGroupLayout, wgpu::PipelineLayout)],
    /// The picture the source reads, and how.
    picture: &'a wgpu::TextureView,
    sampler: &'a wgpu::Sampler,
    /// What the fluid is made of ([`Fluid::mixture`]).
    mixture: &'a wgpu::TextureView,
    encoder: wgpu::CommandEncoder,
    compute: wgpu::ComputePass<'static>,
    /// Passes recorded so far: each costs the graphics chip a pause until the last has finished,
    /// whatever its size, so a step's count is its cost on a phone as much as its cells.
    passes: u32,
}

impl Sim {
    /// What the app fed ([`Fluid::feed`]) onto the card: a grid of another size than the fluid's
    /// is left out (one empty texel).
    fn take_feed(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        at: [u32; 2],
        cells: &[f32],
    ) {
        let fits = at == self.size && cells.len() >= (at[0] * at[1] * 4) as usize;
        let size = if fits { at } else { [1, 1] };
        let had = self.feed.size();
        if had.width != size[0] || had.height != size[1] {
            self.feed = grid(device, size, GRID_FORMAT);
            self.feed_view = self.feed.create_view(&Default::default());
            self.binds.clear();
        }
        let zero = [0f32; 4];
        let data: &[f32] = if fits {
            &cells[..(at[0] * at[1] * 4) as usize]
        } else {
            &zero
        };
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.feed,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &f32_bytes(data),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size[0] * 16),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
        );
    }

    /// One step: forces, the flow carried, friction (`does.friction`: how it is solved, for a flow
    /// with viscosity), divergence (less what the mass past its rest asks), the pressure solved,
    /// the flow pushed by it, the mass moved by the flow, and the gas carried and blurred.
    fn step_once(&mut self, run: &mut Run, does: &Does) {
        run.pass(self, Pass::WhirlX, AUX, AUX, WHIRL[0]);
        run.pass_with(self, Pass::WhirlY, [WHIRL[0], AUX, TAKEN], WHIRL[1]);
        let v = self.v;
        run.pass_with(self, Pass::Force, [V[v], AUX, WHIRL[1]], V[1 - v]);
        run.pass(self, Pass::Advect, V[1 - v], AUX, V[v]);
        if let Some(f) = does.friction {
            self.thicken(run, f, does.taken);
        }
        let v = self.v;
        // The mass moves by the flow before the pressure's push, then the pressure undoes what
        // that packed (all of it, unsqueezable), and its push moves the mass back.
        if self.squeezable {
            self.carry(run);
        }
        run.pass_with(self, Pass::Div, [V[v], D[self.d], MASS[self.m]], AUX);
        run.pass(self, Pass::Rescale, P[self.p], AUX, P[1 - self.p]);
        self.p = 1 - self.p;
        self.settle(run);
        run.pass_with(
            self,
            Pass::Project,
            [MASS[self.m], V[v], P[self.p]],
            V[1 - v],
        );
        self.v = 1 - v;
        run.pass_with(
            self,
            Pass::Mass,
            [MASS[self.m], V[v], P[self.p]],
            MASS[1 - self.m],
        );
        self.m = 1 - self.m;
        let d = self.d;
        run.pass(self, Pass::Dye, D[d], V[self.v], D[1 - d]);
        self.d = 1 - d;
        let blurred = self.blur(
            run,
            Pass::Spread,
            [D[self.d], D[1 - self.d], WHIRL[0]],
            does.stages,
        );
        self.d = if blurred == D[0] { 0 } else { 1 };
        // Settling, a step of its own after the carry (worked out from the gas before it was
        // carried, it moved gas that had already gone and made bright blobs and stripes).
        if does.sink {
            run.pass(self, Pass::Sink, D[self.d], V[self.v], D[1 - self.d]);
            self.d = 1 - self.d;
        }
        // The colour, carried as the gas is, and what shaders read of it.
        if self.coloured {
            let t = self.t;
            run.pass(self, Pass::Tint, TINT[t], V[self.v], TINT[1 - t]);
            self.t = 1 - t;
            let grids = [TINT[self.t], TINT[1 - self.t], REACH];
            let blurred = self.blur(run, Pass::SpreadTint, grids, does.stages);
            self.t = if blurred == TINT[0] { 0 } else { 1 };
            if does.sink {
                let t = self.t;
                run.pass(self, Pass::SinkTint, TINT[t], V[self.v], TINT[1 - t]);
                self.t = 1 - t;
            }
            run.pass(self, Pass::Hue, TINT[self.t], D[self.d], HUE);
        }
    }
}

/// What a step does besides ([`Sim::step_once`]).
struct Does {
    /// The gas settles toward the body ([`Effects::cling`]).
    sink: bool,
    friction: Option<Friction>,
    /// What the small eddies take is kept in its own grid ([`Step::keeps_taken`]).
    taken: bool,
    /// How many stages its blur takes ([`spread_stages`]).
    stages: usize,
}

impl Sim {
    /// The gas in grid `g[0]` (or its colour) blurred in `stages`, `g[1]` and `g[2]` to work in:
    /// the grid it ends in (one of the first two, as many stages as [`spread_stages`] says).
    fn blur(&mut self, run: &mut Run, pass: Pass, g: [usize; 3], stages: usize) -> usize {
        for j in 1..=stages {
            // (The first stage keeps nothing of one before the last.)
            let before = if j == 1 { g[0] } else { g[(j - 2) % 3] };
            let reads = [g[(j - 1) % 3], V[self.v], before];
            run.pass_stage(self, pass, j, reads, g[j % 3]);
        }
        g[stages % 3]
    }

    /// The mass carried by the flow before the pressure's push (in `V[self.v]`): how far each
    /// side's flow reaches; then, along one way and along the other (across first, and down
    /// first every other step, so neither comes first for good), the reaches uncrossed (so no
    /// cell gives more than it holds) and the mass swept. The second sweep goes by the volume
    /// of fluid the first left each cell. (In grids free from the friction to the divergence:
    /// the reaches in their own, uncrossed in the aux, the first sweep's mass and volume in
    /// friction's.)
    fn carry(&mut self, run: &mut Run) {
        let v = self.v;
        run.pass(self, Pass::Reaches, V[v], V[v], REACH);
        let [first, second] = if self.steps.is_multiple_of(2) {
            [
                [Pass::UncrossX, Pass::CarryX],
                [Pass::Uncross2Y, Pass::Carry2Y],
            ]
        } else {
            [
                [Pass::UncrossY, Pass::CarryY],
                [Pass::Uncross2X, Pass::Carry2X],
            ]
        };
        run.pass(self, first[0], REACH, V[v], AUX);
        run.pass_with(self, first[1], [MASS[self.m], V[v], AUX], THICK[0]);
        run.pass_with(self, second[0], [REACH, V[v], THICK[0]], AUX);
        run.pass_with(self, second[1], [THICK[0], V[v], AUX], MASS[1 - self.m]);
        self.m = 1 - self.m;
    }

    /// Friction: the flow as carried (in `V[self.v]`) slowed by its viscosity and drag, solved
    /// for the end of the step as `f` says: the change in the flow swept on the grid, and for a
    /// thick fluid on the pressure solve's coarser grids too (free until the pressure is
    /// solved), each coarser answer added back and swept again.
    fn thicken(&mut self, run: &mut Run, f: Friction, taken: bool) {
        let v = self.v;
        // How thick each cell is (in a whirl grid, free once the forces have read them).
        // (The aux grid is free from the forces to the divergence.)
        run.pass(self, Pass::ThickBy, V[v], V[v], WHIRL[0]);
        run.pass(self, Pass::ThickSet, V[v], WHIRL[0], AUX);
        let levels: Vec<Level> = self.levels[..f.levels.min(self.levels.len())].to_vec();
        let sweep = [Pass::ThickRed, Pass::ThickBlack];
        // Which of THICK holds the change (none, the first cycle).
        let mut now = 0;
        for cycle in 0..f.cycles {
            let g = [THICK[now], THICK[1 - now], AUX, AUX];
            if cycle == 0 {
                self.sweeps_from_none(run, sweep, NONE, g, f.sweeps);
            } else {
                self.sweeps(run, sweep, g, f.sweeps);
            }
            // Down: each level's change ends in its first grid.
            let (mut from, mut aux) = (THICK[now], AUX);
            for (k, l) in levels.iter().enumerate() {
                run.pass(self, Pass::ThickRest, from, aux, l.aux);
                let n = if k + 1 == levels.len() {
                    FRICTION_BOTTOM_SWEEPS
                } else {
                    f.sweeps
                };
                self.sweeps_from_none(run, sweep, l.none, [l.p[0], l.p[1], l.aux, l.aux], n);
                (from, aux) = (l.p[0], l.aux);
            }
            // Up: each level's change, with the coarser answer added, lands in its other grid.
            let mut at = 0;
            for k in (0..levels.len()).rev() {
                let answer = levels[k].p[at];
                let (from, to, aux) = match k {
                    0 => (THICK[now], THICK[1 - now], AUX),
                    _ => {
                        let l = levels[k - 1];
                        (l.p[0], l.p[1], l.aux)
                    }
                };
                run.pass_with(self, Pass::ThickLift, [from, answer, aux], to);
                self.sweeps(run, sweep, [to, from, aux, aux], f.sweeps);
                at = 1;
            }
            if !levels.is_empty() {
                now = 1 - now;
            }
        }
        if taken {
            run.pass(self, Pass::Taken, V[v], THICK[now], TAKEN);
        }
        run.pass(self, Pass::ThickAdd, V[v], THICK[now], V[1 - v]);
        self.v = 1 - v;
    }

    /// The pressure solved: one multigrid cycle. A sweep on the grid, what it left unsettled
    /// handed to the next coarser grid and solved there the same way, down to the coarsest, and
    /// each coarser answer added back and swept again. Sweeps alone settle only what spans a few
    /// cells: a push that spans the grid (a record's) stayed in the pressure for a second and
    /// more, and the gas rang with it.
    fn settle(&mut self, run: &mut Run) {
        let ([pre, post], bottom) = (SWEEPS, BOTTOM_SWEEPS);
        let levels = self.levels.clone();
        let p = self.p;
        let fine = [Pass::Red, Pass::Black];
        let coarse = [Pass::Red2, Pass::Black2];
        // The grid's sweeps weigh each side by the mass it holds.
        let mass = MASS[self.m];
        self.sweeps(
            run,
            fine,
            [P[p], P[1 - p], AUX, mass],
            if levels.is_empty() { bottom } else { pre },
        );
        // Down: each level's pressure ends in its first grid.
        let (mut from, mut aux) = (P[p], AUX);
        for (k, l) in levels.iter().enumerate() {
            let rest = if k == 0 { Pass::Rest } else { Pass::Rest2 };
            run.pass_with(
                self,
                rest,
                [from, aux, if k == 0 { mass } else { aux }],
                l.aux,
            );
            let size = self.grids[l.p[0]].size();
            if k + 1 == levels.len() && size.width * size.height <= BOTTOM_MOST {
                run.pass_with(self, Pass::Bottom, [l.none, l.aux, l.aux], l.p[0]);
            } else {
                let n = if k + 1 == levels.len() { bottom } else { pre };
                self.sweeps_from_none(run, coarse, l.none, [l.p[0], l.p[1], l.aux, l.aux], n);
            }
            (from, aux) = (l.p[0], l.aux);
        }
        // Up: each level's pressure, with the coarser answer added, lands in its other grid.
        let mut at = 0;
        for k in (0..levels.len()).rev() {
            let answer = levels[k].p[at];
            let (passes, from, to, aux, weights) = match k {
                0 => (fine, P[p], P[1 - p], AUX, mass),
                _ => {
                    let l = levels[k - 1];
                    (coarse, l.p[0], l.p[1], l.aux, l.aux)
                }
            };
            run.pass(self, Pass::Lift, from, answer, to);
            self.sweeps(run, passes, [to, from, aux, weights], post);
            at = 1;
        }
        if !levels.is_empty() {
            self.p = 1 - p;
        }
    }

    /// `n` sweeps (`passes`: the red half and the black) of the pressure in grid `g[0]`, with
    /// `g[1]` to work in, for the aux grid `g[2]` (and the mass `g[3]`, on the grid itself).
    fn sweeps(&mut self, run: &mut Run, passes: [Pass; 2], g: [usize; 4], n: usize) {
        for _ in 0..n {
            run.pass_with(self, passes[0], [g[0], g[2], g[3]], g[1]);
            run.pass_with(self, passes[1], [g[1], g[2], g[3]], g[0]);
        }
    }

    /// `n` sweeps (as `sweeps`) of the pressure in grid `g[0]` started from none: the first half
    /// reads `none`, a grid that stays empty, as it read `g[0]` emptied (the black half writes
    /// every cell of it): a pass less each time.
    fn sweeps_from_none(
        &mut self,
        run: &mut Run,
        passes: [Pass; 2],
        none: usize,
        g: [usize; 4],
        n: usize,
    ) {
        if n == 0 {
            run.clear(self, g[0]);
            return;
        }
        run.pass_with(self, passes[0], [none, g[2], g[3]], g[1]);
        run.pass_with(self, passes[1], [g[1], g[2], g[3]], g[0]);
        self.sweeps(run, passes, g, n - 1);
    }
}

impl<'a> Run<'a> {
    fn new(
        device: &'a wgpu::Device,
        layouts: &'a [(wgpu::BindGroupLayout, wgpu::PipelineLayout)],
        picture: &'a wgpu::TextureView,
        sampler: &'a wgpu::Sampler,
        mixture: &'a wgpu::TextureView,
    ) -> Run<'a> {
        let mut encoder = device.create_command_encoder(&Default::default());
        let compute = encoder
            .begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fluid"),
                timestamp_writes: None,
            })
            .forget_lifetime();
        Run {
            device,
            layouts,
            picture,
            sampler,
            mixture,
            encoder,
            compute,
            passes: 0,
        }
    }

    /// The passes recorded, to submit.
    fn finish(self) -> wgpu::CommandBuffer {
        drop(self.compute);
        self.encoder.finish()
    }

    /// Grid `into` emptied.
    fn clear(&mut self, sim: &mut Sim, into: usize) {
        self.pass(sim, Pass::Clear, AUX, AUX, into);
    }

    /// Pass `which` from grids `a` and `b` into grid `into`.
    fn pass(&mut self, sim: &mut Sim, which: Pass, a: usize, b: usize, into: usize) {
        self.pass_with(sim, which, [a, b, b], into);
    }

    /// Pass `which` from grids `reads` (its a, b and c) into grid `into`.
    fn pass_with(&mut self, sim: &mut Sim, which: Pass, reads: [usize; 3], into: usize) {
        self.pass_stage(sim, which, 0, reads, into);
    }

    /// Pass `which` as [`Run::pass_with`], stage `stage` of the gas's blur (0: no stage's).
    fn pass_stage(
        &mut self,
        sim: &mut Sim,
        which: Pass,
        stage: usize,
        reads: [usize; 3],
        into: usize,
    ) {
        self.passes += 1;
        let (uniforms, views, app_bytes) = (&sim.uniforms, &sim.views, sim.app_bytes);
        let feed = &sim.feed_view;
        let (picture, sampler, mixture) = (self.picture, self.sampler, self.mixture);
        let (device, out) = (self.device, which.writes());
        let layout = &self.layouts[out as usize].0;
        let [a, b, c] = reads;
        let bind = sim.binds.entry((reads, into, stage)).or_insert_with(|| {
            let block = |offset, size| {
                wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: uniforms,
                    offset,
                    size: wgpu::BufferSize::new(size),
                })
            };
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fluid"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: block(0, app_bytes),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: block(
                            (APP_UNIFORMS_MAX + stage * BLOCK_BYTES) as u64,
                            SIM_BYTES as u64,
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&views[a]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&views[c]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&views[b]),
                    },
                    wgpu::BindGroupEntry {
                        binding: out.binding(),
                        resource: wgpu::BindingResource::TextureView(&views[into]),
                    },
                    wgpu::BindGroupEntry {
                        binding: FEED_BINDING,
                        resource: wgpu::BindingResource::TextureView(feed),
                    },
                    wgpu::BindGroupEntry {
                        binding: PICTURE_BINDING,
                        resource: wgpu::BindingResource::TextureView(picture),
                    },
                    wgpu::BindGroupEntry {
                        binding: PICTURE_SAMPLER_BINDING,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: MIXTURE_BINDING,
                        resource: wgpu::BindingResource::TextureView(mixture),
                    },
                ],
            })
        });
        let size = sim.grids[into].size();
        let groups = match which {
            Pass::Bottom => [1, 1],
            _ => [size.width.div_ceil(GROUP), size.height.div_ceil(GROUP)],
        };
        self.compute.set_pipeline(&sim.pipelines[which as usize]);
        self.compute.set_bind_group(0, &*bind, &[]);
        self.compute.dispatch_workgroups(groups[0], groups[1], 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_by_side_keeps_the_order_and_makes_each_once() {
        let made = std::sync::atomic::AtomicUsize::new(0);
        let items: Vec<usize> = (0..100).collect();
        let doubled = side_by_side(&items, |&k| {
            made.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            2 * k
        });
        assert_eq!(doubled, (0..100).map(|k| 2 * k).collect::<Vec<_>>());
        assert_eq!(made.into_inner(), 100);
        assert_eq!(side_by_side(&[] as &[usize], |&k| k), Vec::<usize>::new());
    }

    #[test]
    fn the_grid_is_cells_of_the_size_asked_unless_too_many() {
        assert_eq!(cells_across(1272.0, 2800.0, 6.6, 100_000.0), 193);
        // 400 × 880 would be 352 000 cells: fewer, bigger ones.
        assert_eq!(cells_across(1272.0, 2800.0, 3.18, 100_000.0), 213);
    }

    #[test]
    fn the_gas_starts_whenever_it_is_first_stepped() {
        // Late in the wallpaper's life the first step was lost to rounding, every frame.
        for i in 0..10_000 {
            let t = 100.0 + f64::from(i) * 0.0137;
            assert_eq!(plan(None, t), Some(STEP_REF), "at {t} s");
            assert_eq!(
                plan(Some(t - 5.0), t),
                Some(STEP_REF),
                "after a gap, at {t} s"
            );
        }
    }

    #[test]
    fn the_pressure_solve_gets_coarser_grids_down_to_a_few_cells() {
        // Vinyl's ring, and the tests': an odd grid's last row is a coarser cell too.
        assert_eq!(
            coarser([640, 81], true),
            [[320, 41], [160, 21], [80, 11], [40, 6], [20, 3]]
        );
        assert_eq!(
            coarser([256, 33], true),
            [[128, 17], [64, 9], [32, 5], [16, 3]]
        );
        // A ring joins up round it: an odd count across can't be halved.
        assert_eq!(coarser([100, 16], true), [[50, 8], [25, 4]]);
        assert_eq!(coarser([100, 100], false), [[50, 50], [25, 25], [13, 13]]);
        // Vinyl's screen at Medium: four coarser grids, not five (a pass each costs as much on a
        // phone as a big one, and a 6 × 13 grid settles nothing a 12 × 26 one doesn't).
        assert_eq!(
            coarser([192, 418], false),
            [[96, 209], [48, 105], [24, 53], [12, 27]]
        );
        assert!(coarser([15, 30], false).is_empty());
    }

    #[test]
    fn a_grid_too_tall_for_its_rows_keeps_square_cells() {
        // Goo lab's phone screen at its finest detail, 512 across: 1127 rows asked, 1024 at most.
        let s = Step {
            uniforms: Vec::new(),
            rect: [0.0, 0.0, 1272.0, 2800.0],
            ring: None,
            cells: 512,
            swirl: 0.0,
            fade: 0.0,
            drag: 0.0,
            body: None,
        };
        let [w, h] = s.size();
        let (cell_w, cell_h) = (1272.0 / w as f32, 2800.0 / h as f32);
        assert!(
            h <= ROWS_MAX as u32 && (cell_w / cell_h - 1.0).abs() < 0.01,
            "{w} × {h}"
        );
        // Vinyl's High (288 across) fits as asked.
        assert_eq!(Step { cells: 288, ..s }.size(), [288, 634]);
    }

    #[test]
    fn a_gas_with_eddies_and_no_viscosity_still_has_them_solved() {
        // Olex 2026-12-18, Wall build 84: strands curdled at the finest Cell size; a gas's small
        // eddies (Eddy size) mix its flow with no viscosity of its own.
        let e = Effects {
            turbulence: 5.0,
            ..Effects::default()
        };
        assert!(friction(&Effects::default(), 0.0, 2.0, 1.0 / 60.0, 4).is_none());
        let f = friction(&e, 0.0, 2.0, 1.0 / 60.0, 4).expect("eddies solved");
        assert!(
            f.levels > 0,
            "a fast flow's eddies reach far: solved on coarser grids"
        );
    }

    #[test]
    fn a_swirl_is_as_wide_whatever_the_grid_and_detail_only_sharpens_it() {
        // Olex 2026-12-18, Wall build 80: "granular". Swirl size counted cells, so a finer
        // grid (his phone's screen scale, a smaller Cell size) rolled the gas into finer whirls.
        let s = Step {
            uniforms: Vec::new(),
            rect: [0.0, 0.0, 1272.0, 2772.0],
            ring: None,
            cells: 200,
            swirl: 0.0,
            fade: 0.0,
            drag: 0.0,
            body: None,
        };
        let e = Effects {
            swirl_size: 63.6,
            ..Effects::default()
        };
        let width = |s: &Step| {
            let size = s.size();
            s.swirl_cells(&e, size) * s.cell(size)
        };
        let coarse = width(&s);
        // At least a cell: 0 is the finest the grid holds.
        assert_eq!(s.swirl_cells(&Effects::default(), s.size()), 1.0);
        let fine = Step { cells: 400, ..s };
        assert!((coarse - 63.6).abs() < 0.01 && (width(&fine) - 63.6).abs() < 0.01);
        assert!((fine.swirl_cells(&e, fine.size()) - 20.0).abs() < 0.01);
    }

    #[test]
    fn every_frame_steps_once_through_the_time_since_the_last() {
        let near = |dt: Option<f64>, want: f64| dt.is_some_and(|dt| (dt - want).abs() < 1e-9);
        // A 120 Hz screen: one short step every frame, never none.
        assert!(near(plan(Some(10.0), 10.0 + 1.0 / 120.0), 1.0 / 120.0));
        // A 60 Hz frame a touch late or early: one step, as long as the frame.
        assert!(near(plan(Some(10.0), 10.018), 0.018));
        assert!(near(plan(Some(10.0), 10.015), 0.015));
        // A slow frame: still one step, as long as the frame, so every frame costs the same.
        assert!(near(plan(Some(10.0), 10.0 + 1.0 / 30.0), 1.0 / 30.0));
        // A stall: one of the longest steps.
        assert!(near(plan(Some(10.0), 11.0), LONGEST_STEP));
        // The same moment twice: nothing.
        assert_eq!(plan(Some(10.0), 10.0), None);
        assert!(
            near(plan(Some(10.0), 9.0), STEP_REF),
            "back in time starts again"
        );
    }
}
