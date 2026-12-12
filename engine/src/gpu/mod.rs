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

/// The grid's uniforms, bindings and full-grid triangle; the app's WGSL comes after it.
pub mod liquid;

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
    Div,
    Hold,
    Red,
    Black,
    Rest,
    Red2,
    Black2,
    Rest2,
    Lift,
    Project,
    Dye,
    Pack,
    Out,
    Clear,
    Tint,
    Hue,
    Sink,
    SinkTint,
}

impl Pass {
    const ALL: [Pass; 22] = [
        Pass::WhirlX,
        Pass::WhirlY,
        Pass::Force,
        Pass::Advect,
        Pass::Div,
        Pass::Hold,
        Pass::Red,
        Pass::Black,
        Pass::Rest,
        Pass::Red2,
        Pass::Black2,
        Pass::Rest2,
        Pass::Lift,
        Pass::Project,
        Pass::Dye,
        Pass::Pack,
        Pass::Out,
        Pass::Clear,
        Pass::Tint,
        Pass::Hue,
        Pass::Sink,
        Pass::SinkTint,
    ];

    /// Its function in the solver's WGSL; its entry point is `cs_` and this.
    fn name(self) -> &'static str {
        match self {
            Pass::WhirlX => "sim_whirl_x",
            Pass::WhirlY => "sim_whirl_y",
            Pass::Force => "sim_force",
            Pass::Advect => "sim_advect",
            Pass::Div => "sim_div",
            Pass::Hold => "sim_hold",
            Pass::Red => "sim_red",
            Pass::Black => "sim_black",
            Pass::Rest => "sim_rest",
            Pass::Red2 => "sim_red2",
            Pass::Black2 => "sim_black2",
            Pass::Rest2 => "sim_rest2",
            Pass::Lift => "sim_lift",
            Pass::Project => "sim_project",
            Pass::Dye => "sim_dye",
            Pass::Pack => "sim_pack",
            Pass::Out => "sim_out",
            Pass::Clear => "sim_clear",
            Pass::Tint => "sim_tint",
            Pass::Hue => "sim_hue",
            Pass::Sink => "sim_sink",
            Pass::SinkTint => "sim_sink_tint",
        }
    }

    /// The kind of grid the pass writes.
    fn writes(self) -> Out {
        match self {
            Pass::Out | Pass::Hue => Out::Read,
            Pass::Hold
            | Pass::Red
            | Pass::Black
            | Pass::Red2
            | Pass::Black2
            | Pass::Lift
            | Pass::Clear => Out::Pressure,
            Pass::Dye | Pass::Pack | Pass::WhirlX | Pass::WhirlY | Pass::Sink => Out::Gas,
            Pass::Force
            | Pass::Advect
            | Pass::Div
            | Pass::Rest
            | Pass::Rest2
            | Pass::Project
            | Pass::Tint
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
    for pass in Pass::ALL {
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
const GRIDS: usize = 13;

/// The solver's grids: full floats, so nothing it holds overflows or drifts by rounding. The
/// pressure (now and as the step started) and the gas take only the channels they use: the
/// sweeps read and write the pressure many times a step.
const GRID_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
const PRESSURE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg32Float;
const GAS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
/// The grid shaders read: half floats, which every device filters.
const READ_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// The pressure solve, a multigrid cycle a step: sweeps (each a red and a black half) on each
/// grid on the way down and on the way up, and on the coarsest. One each way is enough with a
/// cycle every step (the last step's pressure is where it starts), and each pass costs.
const SWEEPS: [usize; 2] = [1, 1];
const BOTTOM_SWEEPS: usize = 6;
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
/// The grid's own uniforms: eight `vec4<f32>`.
const SIM_BYTES: usize = 160;
const BUFFER_BYTES: usize = APP_UNIFORMS_MAX + SIM_BYTES;
/// Where in the buffer the step's length over the last step's goes (`k5.z`).
const RESCALE: usize = APP_UNIFORMS_MAX + 30 * 4;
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
    /// How much of the energy drag and the carry's smoothing took that swirl may put back, 0 to 1.
    pub share: f32,
    /// How much the flow can be squeezed, 0 (never: the gas can't pile up) to 1 (as soft as it
    /// goes: its pressure waves move two cells a step). Crushed gas pushes back, the
    /// softer the slower.
    pub squeeze: f32,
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
    /// How wide the eddies kept spinning are, cells (1 the finest the grid holds): swirl turns
    /// the flow round whirls this wide, so the gas curls in bigger rolls.
    pub swirl_size: f32,
    /// Whether the gas carries the colour its source pours (`gas_colour`), and how fast colours
    /// mix besides the gas's own spread, design units² a second. `None`: no colour (and no cost).
    pub colour: Option<f32>,
    /// How fast the gas settles toward the body ([`Step::body`]) through the air, as fog settles:
    /// design units a second at its edge, slower as 1 / r² further out, at most a fifth of a cell
    /// a step. It is moved across cell sides (never made or lost), comes to rest against the
    /// edge and gathers there in a layer that clings to it. 0: none.
    pub cling: f32,
}

impl Default for Effects {
    fn default() -> Effects {
        Effects {
            share: 1.0,
            squeeze: 0.0,
            grip: 0.0,
            lift: 0.0,
            lift_way: None,
            spread: 0.0,
            spin: 0.0,
            viscosity: 0.0,
            swirl_size: 1.0,
            colour: None,
            cling: 0.0,
        }
    }
}

/// How soft the flow is to squeeze, 1 / (c dt)² with c its pressure waves' speed in cells a step:
/// 0 at no squeeze; at full, waves two cells a step of [`STEP_REF`] (1/4). Waves run as fast in
/// a shorter step `dt`, so fewer cells a step: the gas squeezes the same at any frame rate.
fn softness(squeeze: f32, dt: f32) -> f32 {
    let s = squeeze.clamp(0.0, 1.0);
    let r = STEP_REF as f32 / dt.max(1e-6);
    0.25 * s * s * r * r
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

    /// The grid's own uniforms for a grid `size` stepped `dt` seconds, its steps at most `most`.
    fn sim_block(&self, e: &Effects, m: &Motion, size: [u32; 2], dt: f32) -> [f32; 40] {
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
            softness(e.squeeze, dt),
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
            e.swirl_size.clamp(1.0, SWIRL_SIZE_MAX),
            e.lift_way.map_or(0.0, |w| w[0]),
            e.lift_way.map_or(0.0, |w| w[1]),
            if e.lift_way.is_some() { 1.0 } else { 0.0 },
            e.colour.unwrap_or(0.0).max(0.0),
            e.cling.max(0.0),
            self.body.map_or(0.0, |b| b[2].max(0.0)),
            0.0,
            0.0,
        ]
    }
}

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
    /// Bind groups by the grids a pass reads and the one it writes.
    binds: HashMap<([usize; 3], usize), wgpu::BindGroup>,
    v: usize,
    d: usize,
    p: usize,
    /// The time of the last step, seconds.
    last: Option<f64>,
    /// How long the last step was, seconds.
    dt: Option<f64>,
    /// Steps taken, for the status.
    steps: u64,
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
}

/// The sizes of the pressure solve's coarser grids for a grid of `size`, finest first: each half
/// the one before, down to a few cells. An odd grid's last row or column (at an open edge, where
/// the pressure is pinned and sweeps settle it at once) has no coarser cell: one that reached
/// past the edge would take the edge for further off than it is and push too hard. A ring's
/// cells join up round it, so its grids stop halving at an odd count across.
fn coarser(size: [u32; 2], ring: bool) -> Vec<[u32; 2]> {
    let mut out = Vec::new();
    let mut s = size;
    while s[0] >= COARSEN_MIN[0] && s[1] >= COARSEN_MIN[1] && !(ring && s[0] % 2 == 1) {
        s = [s[0] / 2, s[1] / 2];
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
    /// What each fluid is fed next step ([`Fluid::feed`]): the grid's size and its cells' four
    /// floats, row by row.
    feeds: HashMap<String, ([u32; 2], Vec<f32>)>,
    /// The picture each fluid's source reads ([`Fluid::picture`]), and one empty one for the rest.
    pictures: HashMap<String, wgpu::TextureView>,
    no_picture: wgpu::TextureView,
    sampler: wgpu::Sampler,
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
            feeds: HashMap::new(),
            pictures: HashMap::new(),
            no_picture,
            sampler,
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
            let made = self.make(device, key, wgsl, size, ring, s.uniforms.len());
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
        // A squeezable gas's pressure is held from step to step in the step's own units (its push
        // over a step): a step of another length reads it scaled to its own.
        let rescale = sim.dt.map_or(1.0, |was| dt / was) as f32;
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

        let mut bytes = vec![0u8; BUFFER_BYTES];
        let n = s.uniforms.len().min(APP_UNIFORMS_MAX);
        bytes[..n].copy_from_slice(&s.uniforms[..n]);
        for (i, v) in s.sim_block(e, &motion, size, dt as f32).iter().enumerate() {
            let at = APP_UNIFORMS_MAX + i * 4;
            bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        bytes[RESCALE..RESCALE + 4].copy_from_slice(&rescale.to_le_bytes());
        queue.write_buffer(&sim.uniforms, 0, &bytes);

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
        let mut run = Run::new(device, &self.layouts, picture, &self.sampler);
        let soft = e.squeeze > 0.0;
        sim.step_once(&mut run, soft, e.cling > 0.0 && s.body.is_some());
        sim.passes = run.passes;
        run.pass(sim, Pass::Out, sim.gas(soft), V[sim.v], READ);
        queue.submit([run.finish()]);
        Ok(())
    }

    fn make(
        &self,
        device: &wgpu::Device,
        key: &str,
        wgsl: &str,
        size: [u32; 2],
        ring: bool,
        app_bytes: usize,
    ) -> Made {
        let no_colour = if wgsl.contains("fn gas_colour(") {
            ""
        } else {
            NO_COLOUR
        };
        let code = format!("{HEAD}\n{wgsl}\n{no_colour}\n{SOLVER}\n{}", entry_points());
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(key),
            source: wgpu::ShaderSource::Wgsl(code.into()),
        });
        let pipelines: Vec<wgpu::ComputePipeline> = Pass::ALL
            .iter()
            .map(|&pass| self.pipeline(device, &module, pass))
            .collect();
        if let Some(e) = pollster_block_on(scope.pop()) {
            return Err(format!("fluid {key} didn't compile: {e}"));
        }
        let mut grids: Vec<wgpu::Texture> = (0..GRIDS)
            .map(|i| {
                grid(
                    device,
                    size,
                    match i {
                        READ | HUE => READ_FORMAT,
                        _ if P.contains(&i) => PRESSURE_FORMAT,
                        _ if D.contains(&i) || WHIRL.contains(&i) => GAS_FORMAT,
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
            levels.push(Level {
                p: [at, at + 1],
                aux: at + 2,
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
            last: None,
            dt: None,
            steps: 0,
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

    /// One step: forces, the flow carried, divergence, the pressure solved, the flow made
    /// incompressible (or pushed by its pressure), the gas carried, and (squeezable) made as
    /// thick as its pressure packs it. `sink`: the gas settles toward the body ([`Effects::cling`]).
    fn step_once(&mut self, run: &mut Run, soft: bool, sink: bool) {
        let (v, d) = (self.v, self.d);
        // The pressure the step starts with, carried along by the flow the last step ended
        // with (the one that carried the gas), is only for a gas that can be squeezed.
        if soft {
            run.pass(self, Pass::Hold, P[self.p], V[v], P[1 - self.p]);
            self.p = 1 - self.p;
        }
        run.pass(self, Pass::WhirlX, AUX, AUX, WHIRL[0]);
        run.pass(self, Pass::WhirlY, WHIRL[0], AUX, WHIRL[1]);
        run.pass_with(self, Pass::Force, [V[v], AUX, WHIRL[1]], V[1 - v]);
        run.pass(self, Pass::Advect, V[1 - v], AUX, V[v]);
        run.pass(self, Pass::Div, V[v], self.gas(soft), AUX);
        self.settle(run);
        run.pass(self, Pass::Project, V[v], P[self.p], V[1 - v]);
        self.v = 1 - v;
        run.pass(self, Pass::Dye, D[d], V[self.v], D[1 - d]);
        self.d = 1 - d;
        // Settling, a step of its own after the carry (worked out from the gas before it was
        // carried, it moved gas that had already gone and made bright blobs and stripes).
        if sink {
            run.pass(self, Pass::Sink, D[self.d], V[self.v], D[1 - self.d]);
            self.d = 1 - self.d;
        }
        // The colour, carried as the gas is, and what shaders read of it (by the gas carried,
        // before any packing: packing thickens the gas, not its colour).
        if self.coloured {
            let t = self.t;
            run.pass(self, Pass::Tint, TINT[t], V[self.v], TINT[1 - t]);
            self.t = 1 - t;
            if sink {
                let t = self.t;
                run.pass(self, Pass::SinkTint, TINT[t], V[self.v], TINT[1 - t]);
                self.t = 1 - t;
            }
            run.pass(self, Pass::Hue, TINT[self.t], D[self.d], HUE);
        }
        if soft {
            run.pass(self, Pass::Pack, D[self.d], P[self.p], D[1 - self.d]);
        }
    }

    /// The grid of the gas as thick as it is: the gas carried, or (`soft`, squeezable) that
    /// packed by its pressure, which the last step left in the gas's other grid (the next
    /// step's carry writes over it).
    fn gas(&self, soft: bool) -> usize {
        if soft {
            D[1 - self.d]
        } else {
            D[self.d]
        }
    }
}

impl Sim {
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
        self.sweeps(
            run,
            fine,
            [P[p], P[1 - p], AUX],
            if levels.is_empty() { bottom } else { pre },
        );
        // Down: each level's pressure ends in its first grid.
        let (mut from, mut aux) = (P[p], AUX);
        for (k, l) in levels.iter().enumerate() {
            let rest = if k == 0 { Pass::Rest } else { Pass::Rest2 };
            run.pass(self, rest, from, aux, l.aux);
            run.clear(self, l.p[0]);
            let n = if k + 1 == levels.len() { bottom } else { pre };
            self.sweeps(run, coarse, [l.p[0], l.p[1], l.aux], n);
            (from, aux) = (l.p[0], l.aux);
        }
        // Up: each level's pressure, with the coarser answer added, lands in its other grid.
        let mut at = 0;
        for k in (0..levels.len()).rev() {
            let answer = levels[k].p[at];
            let (passes, from, to, aux) = match k {
                0 => (fine, P[p], P[1 - p], AUX),
                _ => {
                    let l = levels[k - 1];
                    (coarse, l.p[0], l.p[1], l.aux)
                }
            };
            run.pass(self, Pass::Lift, from, answer, to);
            self.sweeps(run, passes, [to, from, aux], post);
            at = 1;
        }
        if !levels.is_empty() {
            self.p = 1 - p;
        }
    }

    /// `n` sweeps (`passes`: the red half and the black) of the pressure in grid `g[0]`, with
    /// `g[1]` to work in, for the aux grid `g[2]`.
    fn sweeps(&mut self, run: &mut Run, passes: [Pass; 2], g: [usize; 3], n: usize) {
        for _ in 0..n {
            run.pass(self, passes[0], g[0], g[2], g[1]);
            run.pass(self, passes[1], g[1], g[2], g[0]);
        }
    }
}

impl<'a> Run<'a> {
    fn new(
        device: &'a wgpu::Device,
        layouts: &'a [(wgpu::BindGroupLayout, wgpu::PipelineLayout)],
        picture: &'a wgpu::TextureView,
        sampler: &'a wgpu::Sampler,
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
        self.passes += 1;
        let (uniforms, views, app_bytes) = (&sim.uniforms, &sim.views, sim.app_bytes);
        let feed = &sim.feed_view;
        let (picture, sampler) = (self.picture, self.sampler);
        let (device, out) = (self.device, which.writes());
        let layout = &self.layouts[out as usize].0;
        let [a, b, c] = reads;
        let bind = sim.binds.entry((reads, into)).or_insert_with(|| {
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
                        resource: block(APP_UNIFORMS_MAX as u64, SIM_BYTES as u64),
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
                ],
            })
        });
        let size = sim.grids[into].size();
        self.compute.set_pipeline(&sim.pipelines[which as usize]);
        self.compute.set_bind_group(0, &*bind, &[]);
        self.compute.dispatch_workgroups(
            size.width.div_ceil(GROUP),
            size.height.div_ceil(GROUP),
            1,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        // Vinyl's ring, and the tests': an odd grid's last row has no coarser cell.
        assert_eq!(
            coarser([640, 81], true),
            [[320, 40], [160, 20], [80, 10], [40, 5], [20, 2]]
        );
        assert_eq!(
            coarser([256, 33], true),
            [[128, 16], [64, 8], [32, 4], [16, 2]]
        );
        // A ring joins up round it: an odd count across can't be halved.
        assert_eq!(coarser([100, 16], true), [[50, 8], [25, 4]]);
        assert_eq!(coarser([100, 100], false), [[50, 50], [25, 25], [12, 12]]);
        // Vinyl's screen at Medium: four coarser grids, not five (a pass each costs as much on a
        // phone as a big one, and a 6 × 13 grid settles nothing a 12 × 26 one doesn't).
        assert_eq!(
            coarser([192, 418], false),
            [[96, 209], [48, 104], [24, 52], [12, 26]]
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
