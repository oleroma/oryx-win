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
        }
    }
}

impl FluidLook {
    /// Whether any effect reads the flow and dye maps.
    pub fn reads(&self) -> bool {
        self.ink > 0.0 || self.pearl > 0.0
    }
}

/// A shape for the liquid to fill in place of the dot (oryx-win's frame): its signed distance,
/// radii (negative inside), sampled on `cols` × `rows` points spread evenly over `half_x` and
/// `half_y` radii each way from the shape's middle, which is the input's (`cx`, `cy`). Not in
/// swipely: the dot's own shapes stay as they are, and give swipely's numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct Domain {
    pub half_x: f32,
    pub half_y: f32,
    pub cols: usize,
    pub rows: usize,
    pub sd: Vec<f32>,
}

impl Domain {
    /// The shape inside the closed polygon `points` (radii from its middle; any winding), its
    /// distance sampled every `step` radii or so.
    pub fn polygon(points: &[(f32, f32)], step: f32) -> Domain {
        let (mut hx, mut hy) = (0f32, 0f32);
        for &(x, y) in points {
            hx = hx.max(x.abs());
            hy = hy.max(y.abs());
        }
        let step = step.max(1e-3);
        let cols = ((2.0 * hx / step).ceil() as usize + 1).clamp(2, 4096);
        let rows = ((2.0 * hy / step).ceil() as usize + 1).clamp(2, 4096);
        let mut sd = vec![0f32; cols * rows];
        let n = points.len();
        for r in 0..rows {
            let y = -hy + 2.0 * hy * r as f32 / (rows - 1) as f32;
            for c in 0..cols {
                let x = -hx + 2.0 * hx * c as f32 / (cols - 1) as f32;
                let mut d2 = f32::MAX;
                let mut inside = false;
                for k in 0..n {
                    let (ax, ay) = points[k];
                    let (bx, by) = points[(k + 1) % n];
                    let (ex, ey) = (bx - ax, by - ay);
                    let (px, py) = (x - ax, y - ay);
                    let l2 = ex * ex + ey * ey;
                    let t = if l2 > 0.0 {
                        ((px * ex + py * ey) / l2).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let (qx, qy) = (px - ex * t, py - ey * t);
                    d2 = d2.min(qx * qx + qy * qy);
                    if (ay > y) != (by > y) && x < ax + (y - ay) * ex / ey {
                        inside = !inside;
                    }
                }
                let d = d2.sqrt();
                sd[r * cols + c] = if inside { -d } else { d };
            }
        }
        Domain {
            half_x: hx,
            half_y: hy,
            cols,
            rows,
            sd,
        }
    }

    /// The signed distance at (`x`, `y`), radii from the middle: bilinear between the samples,
    /// and past them the nearest edge sample's plus how far out it is.
    pub fn at(&self, x: f32, y: f32) -> f32 {
        let fx = (x + self.half_x) / (2.0 * self.half_x).max(1e-6) * (self.cols - 1) as f32;
        let fy = (y + self.half_y) / (2.0 * self.half_y).max(1e-6) * (self.rows - 1) as f32;
        let cx = fx.clamp(0.0, (self.cols - 1) as f32);
        let cy = fy.clamp(0.0, (self.rows - 1) as f32);
        let out = jm::hypot(
            (fx - cx) * 2.0 * self.half_x / (self.cols - 1) as f32,
            (fy - cy) * 2.0 * self.half_y / (self.rows - 1) as f32,
        );
        let i0 = (cx as usize).min(self.cols - 2);
        let j0 = (cy as usize).min(self.rows - 2);
        let (s, t) = (cx - i0 as f32, cy - j0 as f32);
        let q = |i: usize, j: usize| self.sd[j * self.cols + i];
        let d = (1.0 - s) * ((1.0 - t) * q(i0, j0) + t * q(i0, j0 + 1))
            + s * ((1.0 - t) * q(i0 + 1, j0) + t * q(i0 + 1, j0 + 1));
        d + out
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

/// Bilinear `f` at grid position (`x`, `y`) on a grid `w` across.
#[inline]
fn sample(f: &[f32], w: usize, wy: usize, x: f32, y: f32) -> f32 {
    let i0 = coerce_i(x as i32, 0, w as i32 - 2) as usize;
    let j0 = coerce_i(y as i32, 0, wy as i32 - 2) as usize;
    let s = coerce(x - i0 as f32, 0.0, 1.0);
    let t = coerce(y - j0 as f32, 0.0, 1.0);
    (1.0 - s) * ((1.0 - t) * f[j0 * w + i0] + t * f[(j0 + 1) * w + i0])
        + s * ((1.0 - t) * f[j0 * w + i0 + 1] + t * f[(j0 + 1) * w + i0 + 1])
}

/// A round cone's distance: from (`ax`, `ay`) `r1` wide to (`bx`, `by`) `r2` wide.
fn round_cone(px: f32, py: f32, ax: f32, ay: f32, r1: f32, bx: f32, by: f32, r2: f32) -> f32 {
    let bax = bx - ax;
    let bay = by - ay;
    let l2 = bax * bax + bay * bay;
    let rr = r1 - r2;
    if l2 < 1e-6 || l2 <= rr * rr {
        return if r1 >= r2 {
            jm::hypot(px - ax, py - ay) - r1
        } else {
            jm::hypot(px - bx, py - by) - r2
        };
    }
    let a2 = l2 - rr * rr;
    let il2 = 1.0 / l2;
    let pax = px - ax;
    let pay = py - ay;
    let yy = pax * bax + pay * bay;
    let z = yy - l2;
    let xvx = pax * l2 - bax * yy;
    let xvy = pay * l2 - bay * yy;
    let x2 = xvx * xvx + xvy * xvy;
    let y2 = yy * yy * l2;
    let z2 = z * z * l2;
    let k = jm::sign(rr) * rr * rr * x2;
    if jm::sign(z) * a2 * z2 > k {
        return jm::sqrt(x2 + z2) * il2 - r2;
    }
    if jm::sign(yy) * a2 * y2 < k {
        return jm::sqrt(x2 + y2) * il2 - r1;
    }
    (jm::sqrt(x2 * a2 * il2) + yy * rr) * il2 - r1
}

/// The lobes' height the way of the unit vector (`ex`, `ey`).
#[inline]
fn lobes_at(ex: f32, ey: f32, a: &[f32; 4]) -> f32 {
    let c2 = ex * ex - ey * ey;
    let s2 = 2.0 * ex * ey;
    a[0] * (c2 * ex - s2 * ey)
        + a[1] * (s2 * ex + c2 * ey)
        + a[2] * (c2 * c2 - s2 * s2)
        + a[3] * (2.0 * s2 * c2)
}

/// The liquid itself ([swipely `FluidCore`]): one [`step`](Self::step) at a time.
#[derive(Clone, Debug)]
pub struct FluidCore {
    /// The dot's grid reaches `r` radii each way (`rx` = `ry` = `r`); a [`Domain`]'s grid reaches
    /// `rx` and `ry`, and `r` is then its cells' size as the dot's grid would have them at rest.
    r: f32,
    rx: f32,
    ry: f32,
    /// The cells setting, the cells across and down, and the rows' stride and count (cells + 2).
    n: usize,
    nx: usize,
    ny: usize,
    w: usize,
    wy: usize,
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
    h: f32,
    sweeps: usize,
    omega: f32,
    resized: bool,
    u: Vec<f32>,
    v: Vec<f32>,
    su: Vec<f32>,
    sv: Vec<f32>,
    u0: Vec<f32>,
    v0: Vec<f32>,
    p: Vec<f32>,
    div: Vec<f32>,
    curl: Vec<f32>,
    solid: Vec<bool>,
    region: Option<std::sync::Arc<Vec<bool>>>,
    head_rim: [f32; 4],
    prev_rim: [f32; 4],
    rim_rate: [f32; 4],
    head_rimmed: bool,
    rim_known: bool,
    head_shape: i32,
    head_region: Option<std::sync::Arc<Vec<bool>>>,
    head_squash: f32,
    head_k: f32,
    head_cos: f32,
    head_sin: f32,
    pn: [f32; Self::PARTS * 6],
    pp: [f32; Self::PARTS * 6],
    part_count: usize,
    prev_count: usize,
    kx: f32,
    ky: f32,
    random: JRandom,
    tmp: Vec<f32>,
    sparkle_share: f32,
    last_vx: f32,
    last_vy: f32,
    time: f32,
    calm_loss: f32,
    jiggles: i32,
    flow_u: Vec<f32>,
    flow_v: Vec<f32>,
    flow_acc: f32,
    top_now: f32,
    dep: Vec<f32>,
    deep: bool,
    crowd_mean: f32,
    shed: Vec<f32>,
    hgt: Vec<f32>,
    h_target: Vec<f32>,
    count: Vec<f32>,
    next: [isize; 4],
    /// The dye: red, green, blue absorbance times amount, and the amount ([swipely `ir`, `ig`, `ib`, `iq`]).
    dye: [Vec<f32>; 4],
    ink_set: bool,
    ink_base: i32,
    pour_dye: [f32; 4],
    base_dye: [f32; 4],
    ink_far: f32,
    /// A shape's ink time not yet carried, and the grid its picture was drawn on.
    ink_wait: f32,
    ink_grid: (usize, usize),
    ink_old: Vec<f32>,
    dep_was: Vec<f32>,
    ink_fwd: Vec<f32>,
    ink_lo: Vec<f32>,
    ink_hi: Vec<f32>,
    dye_near: Vec<i32>,
    dye_far: Vec<f32>,
    near_known: bool,
    gx: Vec<f32>,
    gy: Vec<f32>,
    gph: Vec<f32>,
    grate: Vec<f32>,
    gaz: Vec<f32>,
    gb: Vec<f32>,
    gp_prev: Vec<f32>,
    gwall: Vec<f32>,
    bounced: f32,
    gn: usize,
    u_back: Vec<f32>,
    v_back: Vec<f32>,
    u_lo: Vec<f32>,
    u_hi: Vec<f32>,
    v_lo: Vec<f32>,
    v_hi: Vec<f32>,
}

impl Default for FluidCore {
    fn default() -> Self {
        Self::new()
    }
}

impl FluidCore {
    pub const CELLS: usize = 40;
    pub const MIN_N: usize = 16;
    pub const MAX_N: usize = 80;
    pub const MAX_W: usize = Self::MAX_N + 2;
    pub const PARTS: usize = 8;
    pub const WALL: f32 = 1.0;
    /// How hard a shape's wall moving in (or out) pushes the liquid by it: radii a second for
    /// each radius it moved (oryx-win's own liquid's `WALL_PUSH`).
    pub const WALL_PUSH: f32 = 12.0;
    pub const MIN_R: f32 = 2.6;
    /// The dot's own cell spacing at rest (radii): what the look's gradients are read over on any grid.
    pub const H_REF: f32 = 2.0 * Self::MIN_R / Self::CELLS as f32;
    const MAX_R: f32 = 7.0;
    const MAX_DT: f32 = 0.07;
    pub const MASK_N: usize = 256;
    pub const MASK_E: f32 = 2.0;
    pub const SQUEEZE_S: f32 = 0.1;
    pub const SQUEEZE_DAMP: f32 = 0.25;
    pub const FLOW_S: f32 = 1.0 / 60.0;
    const GRAVITY: f32 = 10.0;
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
            r: Self::MIN_R,
            rx: Self::MIN_R,
            ry: Self::MIN_R,
            n,
            nx: n,
            ny: n,
            w: n + 2,
            wy: n + 2,
            domain: None,
            most: 0,
            area: 0.0,
            pour_x: 0.0,
            pour_y: 0.0,
            gcols: Self::G,
            grows: Self::G,
            gcell: 2.0 * Self::MIN_R / Self::G as f32,
            h: 2.0 * Self::MIN_R / n as f32,
            sweeps: 14,
            omega: 1.45,
            resized: false,
            u: z(),
            v: z(),
            su: z(),
            sv: z(),
            u0: z(),
            v0: z(),
            p: z(),
            div: z(),
            curl: z(),
            solid: vec![false; mw],
            region: None,
            head_rim: [0.0; 4],
            prev_rim: [0.0; 4],
            rim_rate: [0.0; 4],
            head_rimmed: false,
            rim_known: false,
            head_shape: 0,
            head_region: None,
            head_squash: 0.0,
            head_k: 1.0,
            head_cos: 1.0,
            head_sin: 0.0,
            pn: [0.0; Self::PARTS * 6],
            pp: [0.0; Self::PARTS * 6],
            part_count: 0,
            prev_count: 0,
            kx: 0.0,
            ky: 0.0,
            random: JRandom::new(7),
            tmp: z(),
            sparkle_share: 1.0,
            last_vx: 0.0,
            last_vy: 0.0,
            time: 0.0,
            calm_loss: 0.0,
            jiggles: 0,
            flow_u: z(),
            flow_v: z(),
            flow_acc: 0.0,
            top_now: 0.0,
            dep: vec![1.0; mw],
            deep: false,
            crowd_mean: 0.0,
            shed: z(),
            hgt: z(),
            h_target: z(),
            count: z(),
            next: [
                -1,
                1,
                -((Self::CELLS + 2) as isize),
                (Self::CELLS + 2) as isize,
            ],
            dye: [z(), z(), z(), z()],
            ink_set: false,
            ink_base: 0,
            pour_dye: [0.0; 4],
            base_dye: [0.0; 4],
            ink_far: -1.0,
            ink_wait: 0.0,
            ink_grid: (0, 0),
            ink_old: z(),
            dep_was: vec![1.0; mw],
            ink_fwd: z(),
            ink_lo: z(),
            ink_hi: z(),
            dye_near: vec![0; mw],
            dye_far: z(),
            near_known: false,
            gx: vec![0.0; Self::DOMAIN_MAXP],
            gy: vec![0.0; Self::DOMAIN_MAXP],
            gph: vec![0.0; Self::DOMAIN_MAXP],
            grate: vec![0.0; Self::DOMAIN_MAXP],
            gaz: vec![0.0; Self::DOMAIN_MAXP],
            gb: vec![0.0; Self::DOMAIN_MAXP],
            gp_prev: vec![0.0; Self::DOMAIN_MAXP],
            gwall: vec![-10.0; Self::DOMAIN_MAXP],
            bounced: 0.0,
            gn: 0,
            u_back: z(),
            v_back: z(),
            u_lo: z(),
            u_hi: z(),
            v_lo: z(),
            v_hi: z(),
        }
    }

    #[inline]
    fn ix(&self, i: usize, j: usize) -> usize {
        j * self.w + i
    }

    /// A column's centre, radii from the middle.
    #[inline]
    fn at(&self, i: usize) -> f32 {
        (i as f32 - 0.5) * self.h - self.rx
    }

    /// A row's centre, radii from the middle.
    #[inline]
    fn at_y(&self, j: usize) -> f32 {
        (j as f32 - 0.5) * self.h - self.ry
    }

    fn resize(&mut self, n: i32) {
        self.n = coerce_i(n, Self::MIN_N as i32, Self::MAX_N as i32) as usize;
        self.nx = self.n;
        self.ny = self.n;
        self.w = self.n + 2;
        self.wy = self.w;
        self.rx = self.r;
        self.ry = self.r;
        self.h = 2.0 * self.r / self.n as f32;
        let w = self.w as isize;
        self.next = [-1, 1, -w, w];
        self.sweeps = 8.max((14.0 * self.n as f32 / Self::CELLS as f32 + 0.5) as i32) as usize;
        self.omega = 2.0 / (1.0 + jm::sin(PI_F / (0.2 * self.n as f32)));
        for f in [
            &mut self.u,
            &mut self.v,
            &mut self.su,
            &mut self.sv,
            &mut self.flow_u,
            &mut self.flow_v,
            &mut self.u0,
            &mut self.v0,
            &mut self.p,
            &mut self.div,
            &mut self.curl,
        ] {
            f.fill(0.0);
        }
        self.solid.fill(true);
        self.dep.fill(1.0);
        self.dep_was.fill(1.0);
        self.hgt.fill(0.0);
        self.h_target.fill(0.0);
        self.count.fill(0.0);
        self.deep = false;
        self.ink_set = false;
        self.resized = true;
    }

    /// Fits the grid to `d`: cells as big as the dot's at rest (fewer when that would be more than
    /// the grid holds), reaching a little past the shape. The fields are carried over unless the
    /// grid was just made afresh.
    fn fit(&mut self, d: &std::sync::Arc<Domain>, most_cells: i32, shift: (f32, f32)) {
        let old = (self.rx, self.ry, self.h, self.w, self.wy);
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
        let want = 2.0 * Self::MIN_R / self.n as f32;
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
        self.h = h;
        self.nx = nx;
        self.ny = ny;
        self.w = nx + 2;
        self.wy = ny + 2;
        self.rx = nx as f32 * h / 2.0;
        self.ry = ny as f32 * h / 2.0;
        self.r = self.n as f32 * h / 2.0;
        let w = self.w as isize;
        self.next = [-1, 1, -w, w];
        let g = Self::G as f32;
        self.gcell = 2.0 * jm::sqrt(self.rx * self.ry) / g;
        self.grows = ((2.0 * self.ry / self.gcell).ceil() as usize).clamp(1, Self::G * Self::G);
        self.gcols =
            ((2.0 * self.rx / self.gcell).ceil() as usize).clamp(1, Self::G * Self::G / self.grows);
        self.near_known = false;
        self.grow((nx + 2) * (ny + 2));
        if carry {
            self.rescale_at(old, true, shift);
            for k in 0..self.gn {
                if self.gx[k] <= 100.0 {
                    self.gx[k] -= shift.0;
                    self.gy[k] -= shift.1;
                }
            }
            if let Some(was) = was {
                self.walls_moved(was, (d.half_x, d.half_y), shift);
            }
        }
    }

    /// The walls of a shape that changed from `was` (half widths, radii) to `now`, its middle
    /// moved by `shift`: each wall that moved in pushes the liquid by it as it goes, one that moved
    /// out draws it after it (the cells within a radius of it, fading inward), as oryx-win's own
    /// liquid did.
    fn walls_moved(&mut self, was: (f32, f32), now: (f32, f32), shift: (f32, f32)) {
        let moved_in = [
            (shift.0 - now.0) + was.0,
            was.0 - (shift.0 + now.0),
            (shift.1 - now.1) + was.1,
            was.1 - (shift.1 + now.1),
        ];
        if moved_in.iter().all(|m| m.abs() < 1e-4) {
            return;
        }
        let (w, wy) = (self.w, self.wy);
        for j in 1..wy - 1 {
            for i in 1..w - 1 {
                let k = j * w + i;
                let (x, y) = (self.at(i), self.at_y(j));
                if self.domain.as_ref().is_some_and(|d| d.at(x, y) > 0.0) {
                    continue;
                }
                let fade = |d: f32| jm::exp(-jm::max(d, 0.0) / Self::WALL);
                self.u[k] += Self::WALL_PUSH
                    * (moved_in[0] * fade(x + now.0) - moved_in[1] * fade(now.0 - x));
                self.v[k] += Self::WALL_PUSH
                    * (moved_in[2] * fade(y + now.1) - moved_in[3] * fade(now.1 - y));
            }
        }
    }

    /// Makes every field hold at least `len` cells (new ones as a fresh grid has them).
    fn grow(&mut self, len: usize) {
        if self.u.len() >= len {
            return;
        }
        for f in [
            &mut self.u,
            &mut self.v,
            &mut self.su,
            &mut self.sv,
            &mut self.u0,
            &mut self.v0,
            &mut self.p,
            &mut self.div,
            &mut self.curl,
            &mut self.tmp,
            &mut self.flow_u,
            &mut self.flow_v,
            &mut self.shed,
            &mut self.hgt,
            &mut self.h_target,
            &mut self.count,
            &mut self.ink_old,
            &mut self.ink_fwd,
            &mut self.ink_lo,
            &mut self.ink_hi,
            &mut self.dye_far,
            &mut self.u_back,
            &mut self.v_back,
            &mut self.u_lo,
            &mut self.u_hi,
            &mut self.v_lo,
            &mut self.v_hi,
        ] {
            f.resize(len, 0.0);
        }
        for f in self.dye.iter_mut() {
            f.resize(len, 0.0);
        }
        self.dep.resize(len, 1.0);
        self.dep_was.resize(len, 1.0);
        self.solid.resize(len, true);
        self.dye_near.resize(len, -1);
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
        self.head_shape = shape;
        self.head_region = if shape == 3 {
            self.region.clone()
        } else {
            None
        };
        self.head_squash = squash;
        self.head_k = if squash > 0.0 {
            1.0 + squash
        } else {
            1.0 / (1.0 - squash)
        };
        self.head_cos = jm::cos(angle);
        self.head_sin = jm::sin(angle);
        let inv = 1.0 / jm::max(r, 1.0);
        self.prev_count = if n == self.part_count { n } else { 0 };
        self.pp = self.pn;
        self.part_count = n;
        for k in 0..n {
            let o = k * 6;
            self.pn[o] = (parts[o] - cx) * inv;
            self.pn[o + 1] = (parts[o + 1] - cy) * inv;
            self.pn[o + 2] = parts[o + 2] * inv;
            self.pn[o + 3] = (parts[o + 3] - cx) * inv;
            self.pn[o + 4] = (parts[o + 4] - cy) * inv;
            self.pn[o + 5] = parts[o + 5] * inv;
        }
        let (w, wy) = (self.w, self.wy);
        let mut open = 0i32;
        for j in 0..wy {
            for i in 0..w {
                let x = self.at(i);
                let y = self.at_y(j);
                let inside = i > 0
                    && j > 0
                    && i < w - 1
                    && j < wy - 1
                    && (self.in_head(x, y, 0.0) || self.parts_sd(x, y) < 0.5 * self.h);
                self.solid[j * w + i] = !inside;
                if inside {
                    open += 1;
                }
                if !inside {
                    self.u[j * w + i] = 0.0;
                    self.v[j * w + i] = 0.0;
                }
            }
        }
        self.area = open as f32 * self.h * self.h;
    }

    fn part_move(&mut self, x: f32, y: f32) -> bool {
        if self.prev_count == 0 || self.in_head(x, y, 0.0) {
            return false;
        }
        let pn = &self.pn;
        let mut best = 0f32;
        let mut found: i32 = -1;
        let mut bt = 0f32;
        for k in 0..self.part_count {
            let o = k * 6;
            let dx = pn[o + 3] - pn[o];
            let dy = pn[o + 4] - pn[o + 1];
            let l2 = dx * dx + dy * dy;
            let t = if l2 < 1e-6 {
                0.0
            } else {
                coerce(((x - pn[o]) * dx + (y - pn[o + 1]) * dy) / l2, 0.0, 1.0)
            };
            let d = round_cone(
                x,
                y,
                pn[o],
                pn[o + 1],
                pn[o + 2],
                pn[o + 3],
                pn[o + 4],
                pn[o + 5],
            );
            if d < best {
                best = d;
                found = k as i32;
                bt = t;
            }
        }
        if found < 0 {
            return false;
        }
        let o = found as usize * 6;
        let pp = &self.pp;
        let mx = (pn[o] - pp[o]) * (1.0 - bt) + (pn[o + 3] - pp[o + 3]) * bt;
        let my = (pn[o + 1] - pp[o + 1]) * (1.0 - bt) + (pn[o + 4] - pp[o + 4]) * bt;
        if jm::hypot(mx, my) > 1.5 {
            return false;
        }
        self.kx = mx;
        self.ky = my;
        true
    }

    fn inside(&self, x: f32, y: f32, m: f32) -> bool {
        if self.in_head(x, y, m) {
            return true;
        }
        self.parts_sd(x, y) < -m
    }

    fn in_head(&self, x: f32, y: f32, m: f32) -> bool {
        if let Some(d) = &self.domain {
            return d.at(x, y) < -m;
        }
        let mut dx0 = x;
        let mut dy0 = y;
        if self.head_squash != 0.0 {
            let rx = (self.head_cos * x + self.head_sin * y) / self.head_k;
            let ry = (-self.head_sin * x + self.head_cos * y) * self.head_k;
            dx0 = self.head_cos * rx - self.head_sin * ry;
            dy0 = self.head_sin * rx + self.head_cos * ry;
        }
        let mut g = 1.0 / jm::max(1.0 - m, 0.05);
        if self.head_rimmed {
            let l2 = dx0 * dx0 + dy0 * dy0;
            if l2 > 1e-8 {
                let il = 1.0 / jm::sqrt(l2);
                g /= jm::max(1.0 + lobes_at(dx0 * il, dy0 * il, &self.head_rim), 0.2);
            }
        }
        dx0 *= g;
        dy0 *= g;
        if let Some(rg) = &self.head_region {
            let mn = Self::MASK_N as f32;
            let k = mn / (2.0 * Self::MASK_E);
            let mi = (dx0 * k + mn / 2.0) as i32;
            let mj = (dy0 * k + mn / 2.0) as i32;
            let n = Self::MASK_N as i32;
            return (0..n).contains(&mi) && (0..n).contains(&mj) && rg[(mj * n + mi) as usize];
        }
        match self.head_shape {
            1 => {
                let qx = dx0.abs() - 0.4;
                let qy = dy0.abs() - 0.4;
                jm::hypot(jm::max(qx, 0.0), jm::max(qy, 0.0)) + jm::min(jm::max(qx, qy), 0.0) < 0.6
            }
            2 => dx0 * dx0 * dx0 * dx0 + dy0 * dy0 * dy0 * dy0 < 1.0,
            _ => jm::hypot(dx0, dy0) < 1.0,
        }
    }

    fn parts_sd(&self, x: f32, y: f32) -> f32 {
        let mut d = 1e5f32;
        let pn = &self.pn;
        for k in 0..self.part_count {
            let o = k * 6;
            d = jm::min(
                d,
                round_cone(
                    x,
                    y,
                    pn[o],
                    pn[o + 1],
                    pn[o + 2],
                    pn[o + 3],
                    pn[o + 4],
                    pn[o + 5],
                ),
            );
        }
        d
    }

    fn keep(&mut self, ox: f32, oy: f32, nx: f32, ny: f32, m: f32) -> bool {
        self.bounced = 0.0;
        if self.inside(nx, ny, m) {
            self.kx = nx;
            self.ky = ny;
            return true;
        }
        if self.inside(ox, oy, m) {
            if self.inside(nx, oy, m) {
                self.kx = nx;
                self.ky = oy;
                self.bounced = (ny - oy).abs();
            } else if self.inside(ox, ny, m) {
                self.kx = ox;
                self.ky = ny;
                self.bounced = (nx - ox).abs();
            } else {
                self.kx = ox;
                self.ky = oy;
                self.bounced = jm::hypot(nx - ox, ny - oy);
            }
            return true;
        }
        let mut x = nx;
        let mut y = ny;
        if let Some(dm) = self.domain.clone() {
            // Back in along the shape's own slope.
            for _ in 0..8 {
                let d = dm.at(x, y);
                let e = 0.02;
                let gx = dm.at(x + e, y) - dm.at(x - e, y);
                let gy = dm.at(x, y + e) - dm.at(x, y - e);
                let gl = jm::hypot(gx, gy);
                if gl < 1e-6 {
                    break;
                }
                let step = d + m + 0.01;
                x -= gx / gl * step;
                y -= gy / gl * step;
                if self.inside(x, y, m) {
                    self.kx = x;
                    self.ky = y;
                    return true;
                }
            }
            return false;
        }
        for _ in 0..4 {
            let d = self.parts_sd(x, y);
            let hd = jm::hypot(x, y);
            if d < hd - 0.9 {
                let e = 0.02;
                let gx = self.parts_sd(x + e, y) - self.parts_sd(x - e, y);
                let gy = self.parts_sd(x, y + e) - self.parts_sd(x, y - e);
                let gl = jm::hypot(gx, gy);
                if gl < 1e-6 {
                    break;
                }
                let step = d + m + 0.01;
                x -= gx / gl * step;
                y -= gy / gl * step;
            } else {
                if hd < 1e-4 {
                    break;
                }
                let step = jm::min(0.2, hd);
                x -= x / hd * step;
                y -= y / hd * step;
            }
            if self.inside(x, y, m) {
                self.kx = x;
                self.ky = y;
                return true;
            }
        }
        for _ in 0..48 {
            let hd = jm::hypot(x, y);
            if hd < 1e-4 {
                break;
            }
            let step = jm::min(0.15, hd);
            x -= x / hd * step;
            y -= y / hd * step;
            if self.inside(x, y, m) {
                self.kx = x;
                self.ky = y;
                return true;
            }
        }
        false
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
        let old_r = self.r;
        self.r += (want - self.r) * jm::min(1.0, dt * (if want > self.r { 14.0 } else { 3.0 }));
        self.h = 2.0 * self.r / self.n as f32;
        self.rx = self.r;
        self.ry = self.r;
        let g = 2.0 * self.r / Self::G as f32;
        (self.gcols, self.grows, self.gcell) = (Self::G, Self::G, g);
        if (self.r - old_r).abs() > 1e-4 {
            let old_h = 2.0 * old_r / self.n as f32;
            self.rescale((old_r, old_r, old_h, self.w, self.wy), ink);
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
        if i.cells != self.n as i32 || dot_was != i.domain.is_none() {
            self.domain = None;
            self.resize(i.cells);
        }
        if let Some(d) = &i.domain {
            if !self
                .domain
                .as_ref()
                .is_some_and(|had| std::sync::Arc::ptr_eq(had, d))
                || self.most != i.most_cells
            {
                self.fit(d, i.most_cells, (i.shift_x, i.shift_y));
            }
            let len = self.w * self.wy;
            for map in [&mut o.height, &mut o.liquid, &mut o.ink] {
                if map.len() < len {
                    map.resize(len, 0);
                }
            }
        }
        self.pour_x = i.pour_x;
        self.pour_y = i.pour_y;
        o.cells = self.n as i32;
        let fresh = i.fresh || self.resized;
        self.resized = false;
        if fresh {
            for a in [
                &mut self.u,
                &mut self.v,
                &mut self.su,
                &mut self.sv,
                &mut self.flow_u,
                &mut self.flow_v,
            ] {
                a.fill(0.0);
            }
            self.dep.fill(1.0);
            self.hgt.fill(0.0);
        }
        let dt = coerce(i.dt, 0.001, Self::MAX_DT);
        if self.domain.is_none() {
            self.reach(i, dt, f.reads());
        }
        let mut rim_moves = false;
        self.head_rimmed = false;
        for k in 0..4 {
            let a = i.rim[k];
            self.rim_rate[k] = if self.rim_known && !fresh && !i.forget {
                (a - self.prev_rim[k]) / dt
            } else {
                0.0
            };
            self.prev_rim[k] = a;
            self.head_rim[k] = a;
            if a != 0.0 {
                self.head_rimmed = true;
            }
            if self.rim_rate[k].abs() > 1e-3 {
                rim_moves = true;
            }
        }
        self.rim_known = true;
        self.wall(i.shape, i.squash, i.angle, cx, cy, r, parts, part_n);
        self.near_known = false;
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
        let ww = self.w * self.wy;
        let tick_n = i.tick_n as i32;
        for s in 0..steps.max(1) {
            let lo = s.min(tick_n);
            let hi = if s >= steps - 1 {
                tick_n
            } else {
                (s + 1).min(tick_n)
            };
            self.u0.fill(0.0);
            self.v0.fill(0.0);
            if m.slosh > 0.0 {
                let share = Self::TICK / dt;
                let churn = (1.0 - Self::EDDY_TURN)
                    + Self::EDDY_TURN * jm::max(m.turbulence, 0.0) / Self::TURBULENCE;
                for t in lo..hi {
                    let acc_x = i.tick_ax[t as usize] / rr;
                    let acc_y = i.tick_ay[t as usize] / rr;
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
                        self.carry_tiles(&d, dx, dy, k, al, churn);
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
                    if ll > 0.9 * self.r {
                        lx *= 0.9 * self.r / ll;
                        ly *= 0.9 * self.r / ll;
                    }
                    if ll > self.r {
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
                self.flow_u[k] += self.u0[k] * dt;
                self.flow_v[k] += self.v0[k] * dt;
            }
            if s < steps {
                self.flow(i, h, dt, rim_moves);
            }
        }
        if f.compress <= 0.0 && self.deep {
            self.dep.fill(1.0);
            self.deep = false;
        }
        if f.brightness > 0.0 {
            self.particles(dt, &f, o);
        }
        if f.reads() {
            let grid = (self.w, self.wy);
            self.ink_wait += dt;
            if self.domain.is_none()
                || fresh
                || !self.ink_set
                || grid != self.ink_grid
                || self.ink_wait >= Self::INK_EVERY * dt - 1e-6
            {
                let wait = if self.domain.is_none() {
                    dt
                } else {
                    self.ink_wait
                };
                self.ink_wait = 0.0;
                self.ink_grid = grid;
                self.paint(wait, &f, i.base_color, i.ink_color, fresh, o);
            } else {
                // The picture drawn last step still stands.
                o.ink_drawn = f.ink > 0.0;
            }
        } else {
            o.ink_unrest = 0.0;
        }
        if f.reads() || f.brightness > 0.0 || f.flow_glow || f.flow_clear {
            self.flow_picture(if sheds { f.cloud } else { 0.0 }, o);
        }
        if f.surface_from_liquid > 0.0 || f.see_through > 0.0 || f.depth_glow {
            self.height(dt, &f, o);
        }
        let (nx, ny, w) = (self.nx, self.ny, self.w);
        let (u, v) = (&self.u, &self.v);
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
                if self.solid[c] {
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
                let x = self.at(c0) - self.pour_x;
                let y = self.at_y(j) - self.pour_y;
                if x * x + y * y < 0.25 {
                    core_u += u[c];
                    core_v += v[c];
                    core_n += 1;
                }
            }
        }
        let h2 = 2.0 * self.h;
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
        o.reach = self.r;
        o.reach_x = self.rx;
        o.reach_y = self.ry;
        o.cells_x = self.nx as i32;
        o.cells_y = self.ny as i32;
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
        let ww = self.w * self.wy;
        for k in 0..ww {
            self.u[k] += self.flow_u[k];
            self.v[k] += self.flow_v[k];
            self.flow_u[k] = 0.0;
            self.flow_v[k] = 0.0;
        }
        if i.drift_x != 0.0 || i.drift_y != 0.0 {
            self.jiggles += 1;
            let a = i.drift_way + self.jiggles as f32 * 2.3999631;
            let d = jm::sqrt(self.jiggles as f32 * 0.618034 % 1.0) * 0.8 * Self::WALL;
            let jig = Self::JIGGLE / Self::SLOSH_DRIFT / jm::sqrt(jm::max(dt / Self::FLOW_S, 1.0));
            self.u0.fill(0.0);
            self.v0.fill(0.0);
            match self.domain.clone() {
                // A shape wider than the dot: the dot's drift in each dot-sized tile of it, so
                // the whole of it wanders as the dot's liquid does, never still.
                Some(dm) => {
                    let tile = 2.0 * Self::WALL;
                    let nx = (jm::ceil(2.0 * dm.half_x / tile) as i32).clamp(1, 64);
                    let ny = (jm::ceil(2.0 * dm.half_y / tile) as i32).clamp(1, 64);
                    let (tx, ty) = (2.0 * dm.half_x / nx as f32, 2.0 * dm.half_y / ny as f32);
                    for n in 0..nx * ny {
                        let cx = -dm.half_x + ((n % nx) as f32 + 0.5) * tx;
                        let cy = -dm.half_y + ((n / nx) as f32 + 0.5) * ty;
                        // Each tile wanders its own way (golden-angle apart).
                        let b = a + n as f32 * 2.3999631;
                        let (x, y) = (
                            cx + jm::cos(b) * d * 0.5 * tx,
                            cy + jm::sin(b) * d * 0.5 * ty,
                        );
                        if dm.at(x, y) > 0.0 {
                            continue;
                        }
                        let turn = if n % 2 == 0 { 1.0 } else { -1.0 };
                        self.splat(
                            x,
                            y,
                            0.4 * Self::WALL,
                            -i.drift_y * jig * turn,
                            i.drift_x * jig * turn,
                        );
                    }
                }
                None => self.splat(
                    jm::cos(a) * d,
                    jm::sin(a) * d,
                    0.4 * Self::WALL,
                    -i.drift_y * jig,
                    i.drift_x * jig,
                ),
            }
            for k in 0..ww {
                self.u[k] += self.u0[k] * dt;
                self.v[k] += self.v0[k] * dt;
            }
        }
        let turb = jm::max(m.turbulence, 0.0);
        self.confine(
            Self::SWIRL_KEEP + turb * 2.5,
            jm::min(
                Self::SWIRL_SHARE + Self::SWIRL_MORE * turb,
                Self::SWIRL_MOST,
            ),
            dt,
        );
        let (nx, ny, w) = (self.nx, self.ny, self.w);
        if self.prev_count > 0 {
            let idt = 1.0 / jm::max(frame_s, 0.004);
            for j in 1..=ny {
                for c0 in 1..=nx {
                    let c = j * w + c0;
                    if self.solid[c] {
                        continue;
                    }
                    if self.part_move(self.at(c0), self.at_y(j)) {
                        self.u[c] += (self.kx * idt - self.u[c]) * 0.35;
                        self.v[c] += (self.ky * idt - self.v[c]) * 0.35;
                    }
                }
            }
        }
        if rim_moves && m.slosh > 0.0 {
            let take = m.slosh * jm::min(1.0, dt * 12.0);
            for j in 1..=ny {
                for c0 in 1..=nx {
                    let c = j * w + c0;
                    if self.solid[c] {
                        continue;
                    }
                    let x = self.at(c0);
                    let y = self.at_y(j);
                    let l2 = x * x + y * y;
                    if l2 < 0.25 || l2 > 2.25 {
                        continue;
                    }
                    let l = jm::sqrt(l2);
                    let ex = x / l;
                    let ey = y / l;
                    let wgt = jm::min((l - 0.5) * 2.0, 1.0) * take;
                    let wall = lobes_at(ex, ey, &self.rim_rate) * l;
                    let has = self.u[c] * ex + self.v[c] * ey;
                    self.u[c] += (wall - has) * wgt * ex;
                    self.v[c] += (wall - has) * wgt * ey;
                }
            }
        }
        self.grip(
            dt,
            Self::WALL_GRIP * (1.0 - Self::WALL_SLIP * coerce(m.slosh, 0.0, 1.0)),
        );
        if f.compress > 0.0 {
            self.weigh(dt, f.compress);
        }
        self.project(&f, dt);
        self.advect(dt);
        if f.compress > 0.0 {
            self.damp(Self::SQUEEZE_DAMP * coerce(f.compress, 0.0, 1.0));
        }
        self.project(&f, dt);
        let mut top = 0f32;
        let span = Self::H_REF / self.h;
        if self.domain.is_none() || (span - 1.0).abs() < 1e-4 {
            for c in 0..ww {
                top = jm::max(top, self.u[c].abs() + self.v[c].abs());
            }
        } else {
            // A shape on a finer or coarser grid: its peak speed as the dot's cells would see it
            // (averaged over the dot's cell spacing), so its liquid calms at the same pace.
            // Only round the fastest cells: an average is never above the fastest of the cells it
            // reads, and the peak sits where they are.
            let (w, wy) = (self.w, self.wy);
            let mut raw = 0f32;
            for c in 0..ww {
                raw = jm::max(raw, self.u[c].abs() + self.v[c].abs());
            }
            let near = 0.5 * raw;
            for j in 1..wy - 1 {
                for i in 1..w - 1 {
                    let c = j * w + i;
                    if self.u[c].abs() + self.v[c].abs() < near {
                        continue;
                    }
                    let mut su = 0f32;
                    let mut sv = 0f32;
                    for (dx, dy) in [(0.0, 0.0), (-0.5, 0.0), (0.5, 0.0), (0.0, -0.5), (0.0, 0.5)] {
                        let (x, y) = (i as f32 + dx * span, j as f32 + dy * span);
                        su += sample(&self.u, w, wy, x, y);
                        sv += sample(&self.v, w, wy, x, y);
                    }
                    top = jm::max(top, (su.abs() + sv.abs()) / 5.0);
                }
            }
        }
        let e = jm::min(top / 4.0, 1.0);
        let calm = jm::exp(-dt * m.calm_rate(e));
        self.calm_loss = 1.0 - calm * calm;
        for k in 0..ww {
            if self.solid[k] {
                self.u[k] = 0.0;
                self.v[k] = 0.0;
                self.su[k] = 0.0;
                self.sv[k] = 0.0;
            } else {
                self.u[k] *= calm;
                self.v[k] *= calm;
                self.su[k] *= calm;
                self.sv[k] *= calm;
            }
        }
        if f.compress > 0.0 {
            self.pile(dt);
        }
        self.top_now = top * calm;
    }

    fn measure_push(&self, push: &mut [f32; 6], angle: f32) {
        let mut n = 0i32;
        let pc = jm::cos(angle);
        let ps = jm::sin(angle);
        let w = self.w;
        for j in 1..=self.ny {
            for c0 in 1..=self.nx {
                let c = j * w + c0;
                if self.solid[c] {
                    continue;
                }
                let x = self.at(c0) - self.pour_x;
                let y = self.at_y(j) - self.pour_y;
                let l2 = x * x + y * y;
                if l2 < 0.36 || l2 > 1.44 || !self.in_head(x + self.pour_x, y + self.pour_y, 0.0) {
                    continue;
                }
                let il = 1.0 / jm::sqrt(l2);
                let ex = x * il;
                let ey = y * il;
                let go = self.u[c] * ex + self.v[c] * ey;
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
        let c = 1.5 - coerce(c0, 0.0, 1.0);
        let k = dt / (2.0 * self.h);
        let most = 0.25 * self.h * self.h / (dt * dt);
        let w = self.w;
        for j in 1..=self.ny {
            for i in 1..=self.nx {
                let q = j * w + i;
                if self.solid[q] {
                    continue;
                }
                let dep = &self.dep;
                let solid = &self.solid;
                let h0 = dep[q];
                let xp = if solid[q + 1] { h0 } else { dep[q + 1] };
                let xm = if solid[q - 1] { h0 } else { dep[q - 1] };
                let yp = if solid[q + w] { h0 } else { dep[q + w] };
                let ym = if solid[q - w] { h0 } else { dep[q - w] };
                let stiff = jm::min(
                    Self::GRAVITY * c * (1.0 + 3.0 * (h0 - 1.0) * (h0 - 1.0)),
                    most,
                ) * k;
                self.u[q] -= (xp - xm) * stiff;
                self.v[q] -= (yp - ym) * stiff;
            }
        }
    }

    fn pile(&mut self, dt: f32) {
        self.deep = true;
        let d = dt / self.h;
        let (nx, ny, w, wy) = (self.nx, self.ny, self.w, self.wy);
        let (nfx, nfy) = (nx as f32, ny as f32);
        for j in 0..wy {
            for i in 0..w {
                let q = j * w + i;
                if self.solid[q] || i == 0 || j == 0 || i == w - 1 || j == wy - 1 {
                    self.tmp[q] = 1.0;
                    continue;
                }
                let (u, v, solid) = (&self.u, &self.v, &self.solid);
                let x = coerce(i as f32 - d * u[q], 0.5, nfx + 0.5);
                let y = coerce(j as f32 - d * v[q], 0.5, nfy + 0.5);
                let ur = if solid[q + 1] { -u[q] } else { u[q + 1] };
                let ul = if solid[q - 1] { -u[q] } else { u[q - 1] };
                let vu = if solid[q + w] { -v[q] } else { v[q + w] };
                let vd = if solid[q - w] { -v[q] } else { v[q - w] };
                let dv = (ur - ul + vu - vd) / (2.0 * self.h);
                self.tmp[q] = coerce(sample(&self.dep, w, wy, x, y) * (1.0 - dv * dt), 0.15, 3.0);
            }
        }
        let mut sum = 0f32;
        let mut cnt = 0i32;
        for q in 0..w * wy {
            if !self.solid[q] {
                sum += self.tmp[q];
                cnt += 1;
            }
        }
        let back = if sum > 0.0 { cnt as f32 / sum } else { 1.0 };
        for q in 0..w * wy {
            self.dep[q] = if self.solid[q] {
                1.0
            } else {
                coerce(self.tmp[q] * back, 0.15, 3.0)
            };
        }
    }

    fn open_cell(&self, i: i32, j: i32) -> bool {
        (1..=self.nx as i32).contains(&i)
            && (1..=self.ny as i32).contains(&j)
            && !self.solid[j as usize * self.w + i as usize]
    }

    fn crowds(&mut self, sparkles: bool) {
        self.count.fill(0.0);
        let mut total = 0f32;
        let (nx, ny) = (self.nx as i32, self.ny as i32);
        if sparkles {
            for k in 0..self.gn {
                if self.gx[k] > 100.0 {
                    continue;
                }
                let sx = (self.gx[k] + self.rx) / self.h + 0.5;
                let sy = (self.gy[k] + self.ry) / self.h + 0.5;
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
                    let q = self.ix(iu, ju);
                    self.count[q] += a / wsum;
                }
                if b > 0.0 {
                    let q = self.ix(iu + 1, ju);
                    self.count[q] += b / wsum;
                }
                if c > 0.0 {
                    let q = self.ix(iu, ju + 1);
                    self.count[q] += c / wsum;
                }
                if d > 0.0 {
                    let q = self.ix(iu + 1, ju + 1);
                    self.count[q] += d / wsum;
                }
                total += 1.0;
            }
        }
        let mut open = 0i32;
        for c in 0..self.w * self.wy {
            if !self.solid[c] {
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
        let (nx, ny, w, wy) = (self.nx, self.ny, self.w, self.wy);
        for c in 0..w * wy {
            self.shed[c] = if self.solid[c] { 0.0 } else { self.count[c] };
        }
        for _ in 0..passes {
            for j in 1..=ny {
                for i in 1..=nx {
                    let c = j * w + i;
                    if self.solid[c] {
                        continue;
                    }
                    let mut sum = self.shed[c] * 2.0;
                    let mut wt = 2.0f32;
                    for d in self.next {
                        let q = (c as isize + d) as usize;
                        if !self.solid[q] {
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
                    if !self.solid[c] {
                        self.shed[c] = self.tmp[c];
                    }
                }
            }
        }
        let half = Self::SHED_HALF * self.h * self.h;
        for j in 1..=ny {
            for i in 1..=nx {
                let c = j * w + i;
                if !self.solid[c] {
                    self.shed[c] = self.shed[c] / (self.shed[c] + half);
                }
            }
        }
        for j in 0..wy {
            for i in 0..w {
                let c = j * w + i;
                if !self.solid[c] {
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
            if self.solid[c] {
                self.shed[c] = self.tmp[c];
            }
        }
    }

    fn flow_picture(&mut self, cloud: f32, o: &mut FluidOutput) {
        let glow = cloud > 0.0;
        if glow {
            self.shed_light(2 + jm::round(4.0 * (1.0 - coerce(cloud, 0.0, 1.0))));
        }
        let ev = 127.0 / Self::VEL;
        self.near();
        for k in 0..self.w * self.wy {
            let s = if self.dye_near[k] < 0 {
                k
            } else {
                self.dye_near[k] as usize
            };
            let r = coerce_i((128.0 + self.u[s] * ev) as i32, 1, 255);
            let g = coerce_i((128.0 + self.v[s] * ev) as i32, 1, 255);
            let b = if glow {
                coerce_i((self.shed[s] * 255.0 + 0.5) as i32, 0, 255)
            } else {
                0
            };
            o.liquid[k] = argb(0xFF, r, g, b);
        }
        o.liquid_drawn = true;
    }

    fn height(&mut self, dt: f32, f: &FluidLook, o: &mut FluidOutput) {
        let lift = f.surface_from_liquid > 0.0;
        let (nx, ny, w, wy) = (self.nx, self.ny, self.w, self.wy);
        // A shape's surface reads the flow over the dot's own cell spacing whatever its grid's
        // cells are, so a finer or coarser grid (Liquid detail, the governor) gives the same
        // look. The dot reads its own cells, as swipely's Kotlin does (its reference traces).
        let span = Self::H_REF / self.h;
        let exact = self.domain.is_none() || (span - 1.0).abs() < 1e-4;
        let h2 = if exact {
            2.0 * self.h
        } else {
            2.0 * Self::H_REF
        };
        let at = |f: &[f32], i: usize, j: usize, dx: f32, dy: f32| {
            sample(f, w, wy, i as f32 + dx * span, j as f32 + dy * span)
        };
        for j in 1..=ny {
            for i in 1..=nx {
                let c = j * w + i;
                if self.solid[c] {
                    self.h_target[c] = 0.0;
                    continue;
                }
                let (u, v) = (&self.u, &self.v);
                let cu = if exact {
                    ((v[c + 1] - v[c - 1]) - (u[c + w] - u[c - w])) / h2
                } else {
                    ((at(v, i, j, 1.0, 0.0) - at(v, i, j, -1.0, 0.0))
                        - (at(u, i, j, 0.0, 1.0) - at(u, i, j, 0.0, -1.0)))
                        / h2
                };
                let swirl = -jm::min(cu.abs() / 12.0, 1.0) * 0.5;
                let sp2 = u[c] * u[c] + v[c] * v[c];
                let fast = -jm::min(sp2 / 4.0, 1.0) * 0.2;
                self.h_target[c] = (self.dep[c] - 1.0) * 0.6 + swirl + fast;
            }
        }
        let ease = jm::min(1.0, dt * 10.0);
        for j in 1..=ny {
            for i in 1..=nx {
                let c = j * w + i;
                if self.solid[c] {
                    self.hgt[c] += (0.0 - self.hgt[c]) * ease;
                    continue;
                }
                let mut sum = self.h_target[c] * 2.0;
                let mut wt = 2.0f32;
                if exact {
                    for d in self.next {
                        let q = (c as isize + d) as usize;
                        if !self.solid[q] {
                            sum += self.h_target[q];
                            wt += 1.0;
                        }
                    }
                } else {
                    let t = &self.h_target;
                    for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
                        sum += at(t, i, j, dx, dy);
                        wt += 1.0;
                    }
                }
                self.hgt[c] += (sum / wt - self.hgt[c]) * ease;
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
                if inner && !self.solid[c] {
                    let (hgt, solid) = (&self.hgt, &self.solid);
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
                let r = coerce_i((128.0 + hx * e) as i32, 1, 255);
                let g = coerce_i((128.0 + hy * e) as i32, 1, 255);
                let open = inner && !self.solid[c];
                let thick = if open {
                    coerce(0.5 + (self.dep[c] - 1.0) * 0.8, 0.0, 1.0)
                } else {
                    0.0
                };
                let b = if open {
                    coerce_i((64.0 + 191.0 * thick) as i32, 64, 255)
                } else {
                    0
                };
                o.height[c] = if lift {
                    argb(0xFF, r, g, b)
                } else {
                    argb(0xFF, 128, 128, b)
                };
            }
        }
        self.near();
        for c in 0..w * wy {
            let s = self.dye_near[c];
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
        let src = &self.dye[c.min(3)];
        let mut sum = 0f32;
        for k in 0..self.w * self.wy {
            if !self.solid[k] {
                sum += src[k] * self.dep[k];
            }
        }
        sum
    }

    /// The liquid's mean swirl (|curl|).
    pub fn swirl_mean(&self) -> f32 {
        let (nx, ny, w) = (self.nx, self.ny, self.w);
        let (u, v) = (&self.u, &self.v);
        let mut sum = 0f32;
        let mut cnt = 0i32;
        for j in 1..=ny {
            for i in 1..=nx {
                let c = j * w + i;
                if self.solid[c] {
                    continue;
                }
                sum += ((v[c + 1] - v[c - 1]) - (u[c + w] - u[c - w])).abs() / (2.0 * self.h);
                cnt += 1;
            }
        }
        if cnt > 0 {
            sum / cnt as f32
        } else {
            0.0
        }
    }

    /// How hard the flow squeezes and parts on average (|divergence|).
    pub fn squeeze_mean(&self) -> f32 {
        let (nx, ny, w) = (self.nx, self.ny, self.w);
        let (u, v, solid) = (&self.u, &self.v, &self.solid);
        let mut sum = 0f32;
        let mut cnt = 0i32;
        for j in 1..=ny {
            for i in 1..=nx {
                let c = j * w + i;
                if solid[c] {
                    continue;
                }
                let ur = if solid[c + 1] { -u[c] } else { u[c + 1] };
                let ul = if solid[c - 1] { -u[c] } else { u[c - 1] };
                let vu = if solid[c + w] { -v[c] } else { v[c + w] };
                let vd = if solid[c - w] { -v[c] } else { v[c - w] };
                sum += (ur - ul + vu - vd).abs() / (2.0 * self.h);
                cnt += 1;
            }
        }
        if cnt > 0 {
            sum / cnt as f32
        } else {
            0.0
        }
    }

    pub fn sparkle_count(&self) -> usize {
        self.gn
    }
    pub fn sparkle_x(&self, k: usize) -> f32 {
        if self.gx[k] > 100.0 {
            f32::NAN
        } else {
            self.gx[k]
        }
    }
    pub fn sparkle_y(&self, k: usize) -> f32 {
        self.gy[k]
    }
    pub fn sparkle_phase(&self, k: usize) -> f32 {
        self.gph[k]
    }

    pub fn depth_top(&self) -> f32 {
        let mut top = 0f32;
        for c in 0..self.w * self.wy {
            if !self.solid[c] {
                top = jm::max(top, self.dep[c]);
            }
        }
        top
    }

    /// The grid's cells across.
    pub fn cells_across(&self) -> usize {
        self.nx
    }

    /// The grid's cells down (as across, for the dot).
    pub fn cells_down(&self) -> usize {
        self.ny
    }

    fn ink_carry(&mut self, dst: &mut [f32], src: &[f32], d: f32, bound: bool) {
        let (nx, ny, w, wy) = (self.nx, self.ny, self.w, self.wy);
        let (nfx, nfy) = (nx as f32, ny as f32);
        for j in 1..=ny {
            for i in 1..=nx {
                let k = j * w + i;
                if self.solid[k] {
                    continue;
                }
                let x = coerce(i as f32 - d * self.u[k], 0.5, nfx + 0.5);
                let y = coerce(j as f32 - d * self.v[k], 0.5, nfy + 0.5);
                dst[k] = sample(src, w, wy, x, y);
                if bound {
                    let i0 = coerce_i(x as i32, 0, w as i32 - 2) as usize;
                    let j0 = coerce_i(y as i32, 0, wy as i32 - 2) as usize;
                    let a = src[j0 * w + i0];
                    let b = src[j0 * w + i0 + 1];
                    let c = src[(j0 + 1) * w + i0];
                    let e = src[(j0 + 1) * w + i0 + 1];
                    self.ink_lo[k] = jm::min(jm::min(a, b), jm::min(c, e));
                    self.ink_hi[k] = jm::max(jm::max(a, b), jm::max(c, e));
                }
            }
        }
    }

    fn nearer(&mut self, k: usize, from: usize, step: f32) {
        let d = self.dye_far[from] + step;
        if d < self.dye_far[k] {
            self.dye_far[k] = d;
            self.dye_near[k] = self.dye_near[from];
        }
    }

    fn dye_out(&mut self) {
        self.near();
        for k in 0..self.w * self.wy {
            let s = self.dye_near[k];
            if s < 0 || s as usize == k {
                continue;
            }
            let s = s as usize;
            for c in 0..4 {
                self.dye[c][k] = self.dye[c][s];
            }
        }
    }

    fn near(&mut self) {
        if self.near_known {
            return;
        }
        self.nearest();
        self.near_known = true;
    }

    fn nearest(&mut self) {
        let (nx, ny, w, wy) = (self.nx, self.ny, self.w, self.wy);
        for j in 0..wy {
            for i in 0..w {
                let k = j * w + i;
                let open = (1..=nx).contains(&i) && (1..=ny).contains(&j) && !self.solid[k];
                self.dye_near[k] = if open { k as i32 } else { -1 };
                self.dye_far[k] = if open { 0.0 } else { 1e9 };
            }
        }
        for j in 0..wy {
            for i in 0..w {
                let k = j * w + i;
                if self.dye_far[k] == 0.0 {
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
                if self.dye_far[k] == 0.0 {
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

    fn ink_wall(&self, f: &mut [f32]) {
        let (nx, ny, w, wy) = (self.nx, self.ny, self.w, self.wy);
        let solid = &self.solid;
        for j in 0..wy {
            for i in 0..w {
                let k = j * w + i;
                let edge = i == 0 || j == 0 || i == w - 1 || j == wy - 1;
                if !edge && !solid[k] {
                    continue;
                }
                let mut sum = 0f32;
                let mut cnt = 0i32;
                if i > 0 && !solid[k - 1] && i >= 2 {
                    sum += f[k - 1];
                    cnt += 1;
                }
                if i < w - 1 && !solid[k + 1] && i < nx {
                    sum += f[k + 1];
                    cnt += 1;
                }
                if j > 0 && !solid[k - w] && j >= 2 {
                    sum += f[k - w];
                    cnt += 1;
                }
                if j < wy - 1 && !solid[k + w] && j < ny {
                    sum += f[k + w];
                    cnt += 1;
                }
                if cnt > 0 {
                    f[k] = sum / cnt as f32;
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
        let (nx, ny, w, wy) = (self.nx, self.ny, self.w, self.wy);
        let ww = w * wy;
        if f.ink > 0.0 {
            Self::dye_of(base, (base as u32 >> 24) as f32 / 255.0, &mut self.base_dye);
            if ink != 0 {
                Self::dye_of(
                    ink,
                    f.ink * (ink as u32 >> 24) as f32 / 255.0,
                    &mut self.pour_dye,
                );
                for c in 0..4 {
                    self.pour_dye[c] += self.base_dye[c] * (1.0 - f.ink);
                }
            } else {
                self.pour_dye = self.base_dye;
            }
            if fresh || !self.ink_set || base != self.ink_base {
                for c in 0..4 {
                    self.dye[c].fill(self.base_dye[c]);
                }
                self.dep_was.copy_from_slice(&self.dep);
                self.ink_set = true;
                self.ink_base = base;
                self.ink_far = -1.0;
            }
            let d = dt / self.h;
            let blur = Self::DIFFUSION * f.ink_diffusion * f.ink_diffusion * dt / (self.h * self.h);
            for c in 0..4 {
                let mut src = std::mem::take(&mut self.dye[c]);
                let mut old = std::mem::take(&mut self.ink_old);
                let mut fwd = std::mem::take(&mut self.ink_fwd);
                let mut tmp = std::mem::take(&mut self.tmp);
                let mut before = 0f32;
                for k in 0..ww {
                    if !self.solid[k] {
                        before += src[k] * self.dep_was[k];
                    }
                }
                self.ink_wall(&mut src);
                old.copy_from_slice(&src);
                fwd.copy_from_slice(&src);
                self.ink_carry(&mut fwd, &old, d, true);
                self.ink_wall(&mut fwd);
                tmp.copy_from_slice(&fwd);
                self.ink_carry(&mut tmp, &fwd, -d, false);
                for j in 1..=ny {
                    for i in 1..=nx {
                        let k = j * w + i;
                        if self.solid[k] {
                            continue;
                        }
                        src[k] = coerce(
                            fwd[k] + 0.5 * (old[k] - tmp[k]),
                            self.ink_lo[k],
                            self.ink_hi[k],
                        );
                    }
                }
                if blur > 0.0 {
                    old.copy_from_slice(&src);
                    let solid = &self.solid;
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
                    if !self.solid[k] {
                        after += src[k] * self.dep[k];
                    }
                }
                if after > 1e-9 && before != after {
                    let keep = before / after;
                    for k in 0..ww {
                        if !self.solid[k] {
                            src[k] = jm::max(src[k] * keep, 0.0);
                        }
                    }
                }
                self.dye[c] = src;
                self.ink_old = old;
                self.ink_fwd = fwd;
                self.tmp = tmp;
            }
            self.dep_was.copy_from_slice(&self.dep);
            let rate = dt * Self::POUR_FAST * f.ink_pour * f.ink_pour;
            let r2 = Self::POUR_R * Self::POUR_R;
            let mut far = 0f32;
            let mut open = 0i32;
            let pd = self.pour_dye;
            let at = Self::absorb_top();
            for j in 1..=ny {
                for i in 1..=nx {
                    let k = j * w + i;
                    if self.solid[k] {
                        continue;
                    }
                    let x = self.at(i) - self.pour_x;
                    let y = self.at_y(j) - self.pour_y;
                    let s = 1.0 - (x * x + y * y) / r2;
                    if s > 0.0 {
                        let wgt = 1.0 - jm::exp(-rate * s * s);
                        for c in 0..4 {
                            self.dye[c][k] += (pd[c] - self.dye[c][k]) * wgt;
                        }
                    }
                    let [ir, ig, ib, iq] = [
                        self.dye[0][k],
                        self.dye[1][k],
                        self.dye[2][k],
                        self.dye[3][k],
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
            o.ink_unrest = if self.ink_far < 0.0 {
                0.0
            } else {
                (far - self.ink_far).abs() / dt
            };
            self.ink_far = far;
            self.dye_out();
        } else {
            self.ink_set = false;
            o.ink_unrest = 0.0;
        }
        if f.ink > 0.0 {
            for k in 0..ww {
                let q = self.dye[3][k];
                o.ink[k] = if q > 1e-5 {
                    let a = coerce_i((Self::alpha_of(q) * 255.0 + 0.5) as i32, 0, 255);
                    argb(
                        a,
                        Self::shade_of(self.dye[0][k] / q),
                        Self::shade_of(self.dye[1][k] / q),
                        Self::shade_of(self.dye[2][k] / q),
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
            if self.in_head(x, y, 0.03) {
                self.gx[k] = x;
                self.gy[k] = y;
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
        while self.gn < want {
            let g = self.gn;
            self.gph[g] = self.random.next_float() * 6.283;
            self.grate[g] = 1.2 + self.random.next_float() * 3.0;
            self.gaz[g] = self.random.next_float() * Self::TWO_PI;
            self.gb[g] = 2.0;
            if !self.spawn(g) {
                self.gx[g] = 1e3;
            }
            self.gn += 1;
        }
        self.gn = want;
        o.glints.fill(0xFF000000u32 as i32);
        let cell = self.gcell;
        let twk = f.twinkle;
        let pm = 0.03 * f.size;
        let soft = f.compress > 0.0;
        let w = self.w;
        for k in 0..self.gn {
            if self.gx[k] > 100.0 && !self.spawn(k) {
                continue;
            }
            let sx = (self.gx[k] + self.rx) / self.h + 0.5;
            let sy = (self.gy[k] + self.ry) / self.h + 0.5;
            let hx = 0.5 * dt / self.h;
            let (pu, pv) = if soft {
                (&self.su, &self.sv)
            } else {
                (&self.u, &self.v)
            };
            let lu0 = sample(pu, w, self.wy, sx, sy);
            let lv0 = sample(pv, w, self.wy, sx, sy);
            let lu = sample(pu, w, self.wy, sx + lu0 * hx, sy + lv0 * hx);
            let lv = sample(pv, w, self.wy, sx + lu0 * hx, sy + lv0 * hx);
            let mut nx = self.gx[k] + lu * dt;
            let mut ny = self.gy[k] + lv * dt;
            let gs = jm::hypot(lu, lv);
            self.gp_prev[k] = self.gph[k];
            self.gph[k] = (self.gph[k]
                + self.grate[k]
                    * dt
                    * 1.5
                    * (gs / (gs + Self::TUMBLE_REST) + jm::min(gs / Self::TUMBLE, 1.0)))
                % Self::TWO_PI;
            if self.part_move(self.gx[k], self.gy[k]) {
                nx += self.kx;
                ny += self.ky;
            }
            if self.keep(self.gx[k], self.gy[k], nx, ny, pm) {
                self.gx[k] = self.kx;
                self.gy[k] = self.ky;
                if self.bounced > 0.0 {
                    self.wall_hit(k, self.bounced / dt, o);
                }
            }
            self.bin(k, cell, twk, f, o);
        }
        o.glints_drawn = true;
    }

    fn bin(&mut self, k: usize, cell: f32, twk: f32, f: &FluidLook, o: &mut FluidOutput) {
        let tilt = twk * Self::HALF_PI * jm::sin(self.gph[k]);
        let az = self.gaz[k];
        let st = jm::sin(tilt);
        let nh = coerce(
            st * jm::cos(az) * f.half_x + st * jm::sin(az) * f.half_y + jm::cos(tilt) * f.half_z,
            -1.0,
            1.0,
        );
        let b = 1.0 - jm::acos(nh) / Self::PI_F;
        self.flash(k, b, twk, o);
        let cx = (self.gx[k] + self.rx) / cell;
        let cy = (self.gy[k] + self.ry) / cell;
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
        let was = self.gb[k];
        self.gb[k] = b;
        if was > 1.0 || was >= Self::GLINT_B || b < Self::GLINT_B || twk <= 0.0 {
            return;
        }
        if o.glint_n >= Self::GLINT_EV {
            return;
        }
        if self.domain.is_none() && (self.gx[k].abs() > 1.2 || self.gy[k].abs() > 1.2) {
            return;
        }
        let mut turned = (self.gph[k] - self.gp_prev[k]).abs();
        if turned > Self::PI_F {
            turned = Self::TWO_PI - turned;
        }
        o.glint_ev[o.glint_n * 2] = self.pan(self.gx[k]);
        o.glint_ev[o.glint_n * 2 + 1] = jm::min(turned * twk / 0.3, 1.0);
        o.glint_n += 1;
    }

    fn wall_hit(&mut self, k: usize, speed: f32, o: &mut FluidOutput) {
        if speed < Self::WALL_MIN {
            return;
        }
        let mut since = self.time - self.gwall[k];
        if since < 0.0 {
            since += 600.0;
        }
        if since < Self::WALL_AGAIN_S {
            return;
        }
        self.gwall[k] = self.time;
        if o.wall_n >= Self::GLINT_EV {
            return;
        }
        o.wall_ev[o.wall_n * 2] = self.pan(self.gx[k]);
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

    /// The cells along one axis within 3 `s` of `c` (radii): across, or down when `down`.
    fn near_range(&self, c: f32, s: f32, down: bool) -> std::ops::RangeInclusive<usize> {
        let (n, r) = if down {
            (self.ny as i32, self.ry)
        } else {
            (self.nx as i32, self.rx)
        };
        let lo = coerce_i(jm::floor((c - 3.0 * s + r) / self.h + 0.5) as i32, 1, n);
        let hi = coerce_i(jm::ceil((c + 3.0 * s + r) / self.h + 0.5) as i32, 1, n);
        lo as usize..=hi as usize
    }

    /// The fields carried onto the grid as it is now from one that reached `old.0` and `old.1`
    /// radii, `old.2` a cell, `old.3` by `old.4` rows and columns with their walls.
    fn rescale(&mut self, old: (f32, f32, f32, usize, usize), ink: bool) {
        self.rescale_at(old, ink, (0.0, 0.0));
    }

    /// [`rescale`](Self::rescale), this grid's middle at `shift` (radii) in the old one's.
    fn rescale_at(&mut self, old: (f32, f32, f32, usize, usize), ink: bool, shift: (f32, f32)) {
        let (old_rx, old_ry, old_h, old_w, old_wy) = old;
        let (w, wy) = (self.w, self.wy);
        let mut tmp = std::mem::take(&mut self.tmp);
        let mut one = |core: &Self, f: &mut Vec<f32>| {
            for j in 0..wy {
                for i in 0..w {
                    let x = core.at(i) + shift.0;
                    let y = core.at_y(j) + shift.1;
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
            &mut self.u,
            &mut self.v,
            &mut self.su,
            &mut self.sv,
            &mut self.flow_u,
            &mut self.flow_v,
            &mut self.dep,
            &mut self.hgt,
        ] {
            fields.push(std::mem::take(f));
        }
        if ink {
            for f in self.dye.iter_mut() {
                fields.push(std::mem::take(f));
            }
        }
        for f in fields.iter_mut() {
            one(self, f);
        }
        let mut it = fields.into_iter();
        for f in [
            &mut self.u,
            &mut self.v,
            &mut self.su,
            &mut self.sv,
            &mut self.flow_u,
            &mut self.flow_v,
            &mut self.dep,
            &mut self.hgt,
        ] {
            *f = it.next().unwrap();
        }
        if ink {
            for f in self.dye.iter_mut() {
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
        let tile = 2.0 * Self::WALL;
        let nx = (jm::ceil(2.0 * d.half_x / tile) as i32).clamp(1, 64);
        let ny = (jm::ceil(2.0 * d.half_y / tile) as i32).clamp(1, 64);
        let (sx, sy) = (2.0 * d.half_x / nx as f32, 2.0 * d.half_y / ny as f32);
        let eddies = 1 + (jm::min(al, 600.0) / 300.0) as i32;
        for ty in 0..ny {
            for tx in 0..nx {
                let cx = -d.half_x + (tx as f32 + 0.5) * sx;
                let cy = -d.half_y + (ty as f32 + 0.5) * sy;
                if d.at(cx, cy) > 0.0 {
                    continue;
                }
                self.splat(
                    cx + dx * 0.45 * Self::WALL,
                    cy + dy * 0.45 * Self::WALL,
                    0.5 * Self::WALL,
                    dx * k,
                    dy * k,
                );
                for _ in 0..eddies {
                    let ex = cx + (self.random.next_float() - 0.5) * sx;
                    let ey = cy + (self.random.next_float() - 0.5) * sy;
                    let turn = if self.random.next_boolean() {
                        1.0
                    } else {
                        -1.0
                    };
                    let es = (0.2 + self.random.next_float() * 0.2) * Self::WALL;
                    let ek = k * 0.8 * churn * turn * (0.5 + self.random.next_float());
                    self.vortex(ex, ey, es, ek);
                }
            }
        }
    }

    fn splat(&mut self, x: f32, y: f32, s: f32, fx: f32, fy: f32) {
        let s2 = s * s;
        let w = self.w;
        for j in self.near_range(y, s, true) {
            for i in self.near_range(x, s, false) {
                let k = j * w + i;
                if self.solid[k] {
                    continue;
                }
                let dx = self.at(i) - x;
                let dy = self.at_y(j) - y;
                let wgt = jm::exp(-(dx * dx + dy * dy) / s2);
                self.u0[k] += fx * wgt * 15.0;
                self.v0[k] += fy * wgt * 15.0;
            }
        }
    }

    fn vortex(&mut self, x: f32, y: f32, s: f32, k: f32) {
        let s2 = s * s;
        let w = self.w;
        for j in self.near_range(y, s, true) {
            for i in self.near_range(x, s, false) {
                let c = j * w + i;
                if self.solid[c] {
                    continue;
                }
                let dx = self.at(i) - x;
                let dy = self.at_y(j) - y;
                let wgt = jm::exp(-(dx * dx + dy * dy) / s2);
                self.u0[c] += -dy / s * k * wgt * 15.0;
                self.v0[c] += dx / s * k * wgt * 15.0;
            }
        }
    }

    fn confine(&mut self, eps: f32, share: f32, dt: f32) {
        if eps <= 0.0 || self.calm_loss <= 0.0 {
            return;
        }
        let (nx, ny, w) = (self.nx, self.ny, self.w);
        let ih = 1.0 / (2.0 * self.h);
        let mut e0 = 0f32;
        for j in 1..=ny {
            for i in 1..=nx {
                let k = j * w + i;
                self.curl[k] =
                    ((self.v[k + 1] - self.v[k - 1]) - (self.u[k + w] - self.u[k - w])) * ih;
                e0 += self.u[k] * self.u[k] + self.v[k] * self.v[k];
            }
        }
        if e0 < 1e-9 {
            return;
        }
        let f = eps * (2.0 * self.r / Self::CELLS as f32) * dt;
        let mut cross = 0f32;
        let mut own = 0f32;
        for j in 2..ny {
            for i in 2..nx {
                let k = j * w + i;
                if self.solid[k] {
                    self.u0[k] = 0.0;
                    self.v0[k] = 0.0;
                    continue;
                }
                let curl = &self.curl;
                let gx = curl[k + 1].abs() - curl[k - 1].abs();
                let gy = curl[k + w].abs() - curl[k - w].abs();
                let c = curl[k] * f / (jm::sqrt(gx * gx + gy * gy) + 1e-5);
                let du = gy * c;
                let dv = -gx * c;
                self.u0[k] = du;
                self.v0[k] = dv;
                cross += self.u[k] * du + self.v[k] * dv;
                own += du * du + dv * dv;
            }
        }
        if own < 1e-12 {
            return;
        }
        let allowed = share * self.calm_loss * e0;
        let much = if 2.0 * cross + own <= allowed {
            1.0
        } else {
            coerce(
                (jm::sqrt(jm::max(cross * cross + own * allowed, 0.0)) - cross) / own,
                0.0,
                1.0,
            )
        };
        if much <= 0.0 {
            return;
        }
        for j in 2..ny {
            for i in 2..nx {
                let k = j * w + i;
                self.u[k] += self.u0[k] * much;
                self.v[k] += self.v0[k] * much;
            }
        }
    }

    fn grip(&mut self, dt: f32, rate: f32) {
        if rate <= 0.0 {
            return;
        }
        let (nx, ny, w) = (self.nx, self.ny, self.w);
        let take = 1.0 - jm::exp(-rate * dt * self.n as f32 / Self::CELLS as f32);
        for j in 1..=ny {
            for i in 1..=nx {
                let k = j * w + i;
                let solid = &self.solid;
                if solid[k] {
                    continue;
                }
                let mut nx = 0f32;
                let mut ny = 0f32;
                if solid[k - 1] {
                    nx -= 1.0;
                }
                if solid[k + 1] {
                    nx += 1.0;
                }
                if solid[k - w] {
                    ny -= 1.0;
                }
                if solid[k + w] {
                    ny += 1.0;
                }
                let n2 = nx * nx + ny * ny;
                if n2 == 0.0 {
                    if !(solid[k - w - 1]
                        || solid[k - w + 1]
                        || solid[k + w - 1]
                        || solid[k + w + 1])
                    {
                        continue;
                    }
                    self.u[k] -= self.u[k] * take * 0.5;
                    self.v[k] -= self.v[k] * take * 0.5;
                    continue;
                }
                let along = (self.u[k] * nx + self.v[k] * ny) / n2;
                self.u[k] -= (self.u[k] - along * nx) * take;
                self.v[k] -= (self.v[k] - along * ny) * take;
            }
        }
    }

    fn damp(&mut self, k: f32) {
        let (nx, ny, w) = (self.nx, self.ny, self.w);
        for j in 0..=ny {
            for i in 0..=nx {
                let c = j * w + i;
                let (u, v, solid) = (&self.u, &self.v, &self.solid);
                self.div[c] = if solid[c] || solid[c + 1] || solid[c + w] || solid[c + w + 1] {
                    0.0
                } else {
                    (u[c + 1] + u[c + w + 1]) - (u[c] + u[c + w]) + (v[c + w] + v[c + w + 1])
                        - (v[c] + v[c + 1])
                };
            }
        }
        let q = 0.25 * k;
        for j in 1..=ny {
            for i in 1..=nx {
                let c = j * w + i;
                if self.solid[c] {
                    continue;
                }
                let div = &self.div;
                let du = q * ((div[c - w] + div[c]) - (div[c - w - 1] + div[c - 1]));
                let dv = q * ((div[c - 1] + div[c]) - (div[c - w - 1] + div[c - w]));
                self.u[c] += du;
                self.v[c] += dv;
            }
        }
    }

    fn project(&mut self, f: &FluidLook, dt: f32) {
        let (nx, ny, w) = (self.nx, self.ny, self.w);
        let h = self.h;
        for j in 1..=ny {
            for i in 1..=nx {
                let k = j * w + i;
                self.p[k] = 0.0;
                if self.solid[k] {
                    self.div[k] = 0.0;
                    continue;
                }
                let (u, v, solid) = (&self.u, &self.v, &self.solid);
                let ur = if solid[k + 1] { -u[k] } else { u[k + 1] };
                let ul = if solid[k - 1] { -u[k] } else { u[k - 1] };
                let vu = if solid[k + w] { -v[k] } else { v[k + w] };
                let vd = if solid[k - w] { -v[k] } else { v[k - w] };
                self.div[k] = -0.5 * h * (ur - ul + vu - vd);
            }
        }
        let omega = self.omega;
        for _ in 0..self.sweeps {
            for j in 1..=ny {
                for i in 1..=nx {
                    let k = j * w + i;
                    let (solid, p) = (&self.solid, &self.p);
                    if solid[k] {
                        continue;
                    }
                    let mut cnt = 0i32;
                    let mut sum = 0f32;
                    let l = !solid[k - 1];
                    let r = !solid[k + 1];
                    let d = !solid[k - w];
                    let t = !solid[k + w];
                    if l {
                        sum += if solid[k - 2] { p[k - 1] } else { p[k - 2] };
                    }
                    if r {
                        sum += if solid[k + 2] { p[k + 1] } else { p[k + 2] };
                    }
                    if l != r {
                        sum += if l { p[k - 1] } else { p[k + 1] };
                    }
                    if l || r {
                        cnt += 2;
                    }
                    if d {
                        sum += if solid[k - 2 * w] {
                            p[k - w]
                        } else {
                            p[k - 2 * w]
                        };
                    }
                    if t {
                        sum += if solid[k + 2 * w] {
                            p[k + w]
                        } else {
                            p[k + 2 * w]
                        };
                    }
                    if d != t {
                        sum += if d { p[k - w] } else { p[k + w] };
                    }
                    if d || t {
                        cnt += 2;
                    }
                    if cnt == 0 {
                        continue;
                    }
                    let gs = (4.0 * self.div[k] + sum) / cnt as f32;
                    self.p[k] += omega * (gs - self.p[k]);
                }
            }
        }
        let soft = coerce(f.compress, 0.0, 1.0);
        let keep = if soft > 0.0 {
            jm::exp(-0.5 * dt / (soft * Self::SQUEEZE_S))
        } else {
            0.0
        };
        for j in 1..=ny {
            for i in 1..=nx {
                let k = j * w + i;
                let (solid, p) = (&self.solid, &self.p);
                if solid[k] {
                    continue;
                }
                let pl = if solid[k - 1] { p[k] } else { p[k - 1] };
                let pr = if solid[k + 1] { p[k] } else { p[k + 1] };
                let pd = if solid[k - w] { p[k] } else { p[k - w] };
                let pu = if solid[k + w] { p[k] } else { p[k + w] };
                let gx = 0.5 * (pr - pl) / h;
                let gy = 0.5 * (pu - pd) / h;
                if soft > 0.0 {
                    self.su[k] = self.u[k] - gx;
                    self.sv[k] = self.v[k] - gy;
                }
                self.u[k] -= (1.0 - keep) * gx;
                self.v[k] -= (1.0 - keep) * gy;
            }
        }
    }

    fn advect(&mut self, dt: f32) {
        let (nx, ny, w) = (self.nx, self.ny, self.w);
        let (nfx, nfy) = (nx as f32, ny as f32);
        let d = dt / self.h;
        let mut e0 = 0f32;
        let mut e1 = 0f32;
        for j in 1..=ny {
            for i in 1..=nx {
                let k = j * w + i;
                if self.solid[k] {
                    self.u0[k] = 0.0;
                    self.v0[k] = 0.0;
                    continue;
                }
                let (u, v) = (&self.u, &self.v);
                e0 += u[k] * u[k] + v[k] * v[k];
                let x = coerce(i as f32 - d * u[k], 0.5, nfx + 0.5);
                let y = coerce(j as f32 - d * v[k], 0.5, nfy + 0.5);
                let i0 = x as usize;
                let j0 = y as usize;
                let s = x - i0 as f32;
                let t = y - j0 as f32;
                let q = j0 * w + i0;
                let (a, b, c, e) = (u[q], u[q + 1], u[q + w], u[q + w + 1]);
                let nu = (1.0 - s) * ((1.0 - t) * a + t * c) + s * ((1.0 - t) * b + t * e);
                let (lo, hi) = (
                    jm::min(jm::min(a, b), jm::min(c, e)),
                    jm::max(jm::max(a, b), jm::max(c, e)),
                );
                let (a2, b2, c2, e2) = (v[q], v[q + 1], v[q + w], v[q + w + 1]);
                let nv = (1.0 - s) * ((1.0 - t) * a2 + t * c2) + s * ((1.0 - t) * b2 + t * e2);
                let (lo2, hi2) = (
                    jm::min(jm::min(a2, b2), jm::min(c2, e2)),
                    jm::max(jm::max(a2, b2), jm::max(c2, e2)),
                );
                self.u0[k] = nu;
                self.u_lo[k] = lo;
                self.u_hi[k] = hi;
                self.v0[k] = nv;
                self.v_lo[k] = lo2;
                self.v_hi[k] = hi2;
            }
        }
        for j in 1..=ny {
            for i in 1..=nx {
                let k = j * w + i;
                if self.solid[k] {
                    self.u_back[k] = 0.0;
                    self.v_back[k] = 0.0;
                    continue;
                }
                let (u, v, u0, v0) = (&self.u, &self.v, &self.u0, &self.v0);
                let x = coerce(i as f32 + d * u[k], 0.5, nfx + 0.5);
                let y = coerce(j as f32 + d * v[k], 0.5, nfy + 0.5);
                let i0 = x as usize;
                let j0 = y as usize;
                let s = x - i0 as f32;
                let t = y - j0 as f32;
                let q = j0 * w + i0;
                let ub = (1.0 - s) * ((1.0 - t) * u0[q] + t * u0[q + w])
                    + s * ((1.0 - t) * u0[q + 1] + t * u0[q + w + 1]);
                let vb = (1.0 - s) * ((1.0 - t) * v0[q] + t * v0[q + w])
                    + s * ((1.0 - t) * v0[q + 1] + t * v0[q + w + 1]);
                let nu = coerce(u0[k] + 0.5 * (u[k] - ub), self.u_lo[k], self.u_hi[k]);
                let nv = coerce(v0[k] + 0.5 * (v[k] - vb), self.v_lo[k], self.v_hi[k]);
                self.u_back[k] = nu;
                self.v_back[k] = nv;
                e1 += nu * nu + nv * nv;
            }
        }
        let keep = if e1 > e0 && e1 > 0.0 {
            jm::sqrt(e0 / e1)
        } else {
            1.0
        };
        for j in 1..=ny {
            for i in 1..=nx {
                let k = j * w + i;
                self.u[k] = self.u_back[k] * keep;
                self.v[k] = self.v_back[k] * keep;
            }
        }
    }
}
