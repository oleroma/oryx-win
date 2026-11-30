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

use std::rc::Rc;

/// How long the stir energy, and the flow, take to calm on their own, in seconds.
const SETTLE: f32 = 24.78;
/// How much faster hard stirring calms: the liquid thickens as it's stirred.
const CURVE: f32 = 1.5;
/// How far the liquid wanders on its own, and how wild its eddies are.
const DRIFT: f32 = 4.0;
const TURBULENCE: f32 = 3.0;
/// How much a switch slips the liquid against its frame: what kicks energy in.
const SLOSH: f32 = 1.0;
/// How quickly a push's slip passes, in seconds.
const SLIP: f32 = 0.15;
/// The steps the liquid moves in, in seconds.
const STEP: f32 = 1.0 / 60.0;
/// The most one frame moves it: after a stall it goes on, it doesn't catch up.
const MOST: f32 = 0.1;

/// How big a cell of the liquid is, in DIPs, and the most cells it has each way.
pub const CELL: f32 = 4.0;
const MOST_CELLS: (usize, usize) = (200, 48);
/// A switch's slosh, and its eddies' spin at their middle, in cells a second.
const SNAP_PUSH: f32 = 26.0;
const SNAP_SPIN: f32 = 22.0;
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
/// How many rounds the pressure is worked out in, each step.
const ROUNDS: usize = 20;
/// How many spots drift through it.
const DRIFTERS: usize = 3;
/// How quickly ink pours in where it's poured, a second, and how far round it, in cells.
const POUR: f32 = 24.0;
/// How quickly dye spreads into its neighbours, a second.
const SPREAD: f32 = 0.6;
/// The body's own dye, before any ink: Olex's goo dot colour (#FF6AF7 at 46 %).
pub const BODY_DYE: [f32; 3] = [1.0, 0.416, 0.969];
const BODY_AMOUNT: f32 = 0.46;
/// What a flow is called fast and sheared at, for the light: cells a second, and a second.
const FAST: f32 = 18.0;
const SHEAR: f32 = 4.0;
/// How many flakes a cell holds, and the most there are.
const FLAKES_PER_CELL: f32 = 0.6;
const MOST_FLAKES: usize = 1600;

/// One cell of the liquid, for drawing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cell {
    /// The dye's colour (sRGB, 0 to 1) and how much there is (0 none to 1 solid).
    pub colour: [f32; 3],
    pub amount: f32,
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
    pressure: Vec<f32>,
    dye: Vec<[f32; 4]>,
    flakes: Vec<Flake>,
    /// Where the last switch's tab was, in cells: the next one kicks as hard as its tab moved.
    tab: Option<(f32, f32)>,
    /// Ink being poured: where (in cells), its colour, and for how much longer, in seconds.
    pour: Option<((f32, f32), [f32; 3], f32)>,
    /// Scratch room for each step.
    spare: (Vec<f32>, Vec<f32>, Vec<f32>),
    spare_dye: Vec<[f32; 4]>,
    field: Rc<Field>,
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

impl Goo {
    pub fn new(seed: u64) -> Self {
        let mut goo = Goo {
            energy: 0.0,
            slip: 0.0,
            drifters: [Drifter::default(); DRIFTERS],
            width: 0,
            height: 0,
            flow: (Vec::new(), Vec::new()),
            pressure: Vec::new(),
            dye: Vec::new(),
            flakes: Vec::new(),
            pour: None,
            tab: None,
            spare: (Vec::new(), Vec::new(), Vec::new()),
            spare_dye: Vec::new(),
            field: Rc::default(),
            steps: 0,
            left: 0.0,
            random: seed | 1,
        };
        for (i, drifter) in goo.drifters.iter_mut().enumerate() {
            drifter.at = ((i as f32 + 0.5) / DRIFTERS as f32, 0.3 + 0.4 * (i % 2) as f32);
        }
        goo
    }

    /// Fits the liquid to a frame `width` by `height` DIPs. A new size starts it afresh.
    pub fn fit(&mut self, width: f32, height: f32) {
        let cells = |dips: f32, most: usize| ((dips / CELL).round() as usize).clamp(3, most);
        let (w, h) = (cells(width, MOST_CELLS.0), cells(height, MOST_CELLS.1));
        if (w, h) == (self.width, self.height) {
            return;
        }
        let n = w * h;
        (self.width, self.height) = (w, h);
        self.flow = (vec![0.0; n], vec![0.0; n]);
        self.pressure = vec![0.0; n];
        let body = [BODY_DYE[0] * BODY_AMOUNT, BODY_DYE[1] * BODY_AMOUNT, BODY_DYE[2] * BODY_AMOUNT, BODY_AMOUNT];
        self.dye = vec![body; n];
        self.spare = (vec![0.0; n], vec![0.0; n], vec![0.0; n]);
        self.spare_dye = vec![[0.0; 4]; n];
        let count = ((n as f32 * FLAKES_PER_CELL) as usize).clamp(20, MOST_FLAKES);
        self.flakes = (0..count)
            .map(|_| {
                let at = (self.uniform() * w as f32, self.uniform() * h as f32);
                let turn = self.uniform() * std::f32::consts::TAU;
                let tilt = self.uniform() * 0.9;
                Flake {
                    at,
                    phase: self.uniform() * std::f32::consts::TAU,
                    rate: 1.2 + self.uniform() * 3.0,
                    facing: (turn, tilt),
                }
            })
            .collect();
        self.make_field();
    }

    /// Stirs it by `amount` (0 to 1), as a push slipping the liquid against its frame.
    pub fn stir(&mut self, amount: f32) {
        self.slip = self.slip.max(SLOSH * amount.max(0.0) * 6.0);
    }

    /// A switch to the item whose tab is at `at` (in DIPs from the frame's top left), with its
    /// icon's `colour`: forward (Tab) or back. The liquid sloshes back against the move, eddies
    /// spin up round the tab, and its colour pours in there. The further the tab went, the
    /// harder it all kicks, as swipely's snap follows the dot's acceleration.
    pub fn switch(&mut self, forward: bool, at: (f32, f32), colour: Option<[f32; 3]>) {
        if self.width == 0 {
            self.stir(1.0);
            return;
        }
        let (w, h) = (self.width as f32, self.height as f32);
        let at = ((at.0 / CELL).clamp(0.0, w), (at.1 / CELL).clamp(0.0, h));
        let moved = self.tab.map_or(h * 2.0, |was: (f32, f32)| (at.0 - was.0).hypot(at.1 - was.1));
        self.tab = Some(at);
        // A pill's width or so is an ordinary kick; a long jump kicks harder, a tab staying in
        // place (the row scrolled instead) softer.
        let kick = (moved / (h * 2.0)).clamp(0.35, 1.6);
        self.stir(kick.min(1.0));
        let way = if forward { 1.0 } else { -1.0 };
        let size = h * 0.45;
        // The slosh: the liquid lags behind the tab's move.
        self.splat(at, size * 1.6, (-way * SNAP_PUSH * SLOSH * kick, 0.0));
        // Two to six eddies round the tab, mostly turning the way it went.
        let count = 2 + (self.uniform() * 4.99) as usize;
        for _ in 0..count {
            let spot = (at.0 + (self.uniform() - 0.5) * size * 5.0, at.1 + (self.uniform() - 0.5) * size * 1.5);
            let turn = if self.uniform() < 0.75 { way } else { -way };
            let strength = SNAP_SPIN * kick * (0.5 + self.uniform()) * TURBULENCE / 3.0;
            let wide = size * (0.5 + 0.5 * self.uniform());
            self.vortex(spot, wide, turn * strength);
        }
        let colour = colour.unwrap_or(BODY_DYE);
        self.pour = Some((at, colour, 0.35));
    }

    /// Keeps it stirred at least at `level` while something goes on, such as an answer being
    /// written.
    pub fn keep_stirred(&mut self, level: f32) {
        self.energy = self.energy.max(level.clamp(0.0, 1.0));
    }

    /// Moves it on by `dt` seconds, in fixed steps.
    pub fn advance(&mut self, dt: f32) {
        let mut left = self.left + dt.clamp(0.0, MOST);
        let moved = left >= STEP;
        while left >= STEP {
            self.step(STEP);
            left -= STEP;
        }
        self.left = left;
        if moved {
            self.make_field();
        }
    }

    fn step(&mut self, dt: f32) {
        // Energy: the slip feeds it, and it calms by de/dt = -(a + b e) e, exact over the step.
        let sl = self.slip;
        self.slip *= (-dt / SLIP).exp();
        let q = sl * sl / (sl * sl + 9.0);
        let a = 1.0 / SETTLE;
        let b = (8.0 * CURVE / SETTLE).max(-0.85 * a);
        let fade = (-a * dt).exp();
        let e = self.energy;
        let decayed = a * e * fade / (a + b * e * (1.0 - fade));
        self.energy = if q > decayed { ease(decayed, q, 0.05, dt) } else { decayed };
        // The drifters wander, wilder while stirred, and bounce off the frame's walls.
        let spread = 0.12 * DRIFT * (1.0 + 6.0 * TURBULENCE * self.energy);
        let keep = (-dt / 1.2).exp();
        let kick = spread * (1.0 - keep * keep).sqrt();
        for i in 0..DRIFTERS {
            let (gx, gy) = (self.gauss(), self.gauss());
            let d = &mut self.drifters[i];
            d.wander = (d.wander.0 * keep + kick * gx, d.wander.1 * keep + kick * gy);
            d.nudge = (ease(d.nudge.0, d.wander.0, 0.15, dt), ease(d.nudge.1, d.wander.1, 0.15, dt));
            // Across the frame in its own sizes, so a wide frame's drift roams its length.
            let mut at = (d.at.0 + d.nudge.0 * 0.08 * dt, d.at.1 + d.nudge.1 * 0.25 * dt);
            for (p, w) in [(&mut at.0, &mut d.wander.0), (&mut at.1, &mut d.wander.1)] {
                if !(0.05..=0.95).contains(p) {
                    *p = p.clamp(0.05, 0.95);
                    *w = -*w;
                }
            }
            d.at = at;
        }
        if self.width == 0 {
            return;
        }
        let (w, h) = (self.width as f32, self.height as f32);
        for d in self.drifters {
            let push = (d.nudge.0 * DRIFT_PUSH * dt, d.nudge.1 * DRIFT_PUSH * dt);
            self.splat((d.at.0 * w, d.at.1 * h), DRIFT_SIZE, push);
        }
        self.confine(dt);
        self.flow_step(dt);
        self.dye_step(dt);
        self.flake_step(dt);
        self.steps += 1;
    }

    /// Pushes the liquid by `push` (cells a second) round `at`, `size` cells wide.
    fn splat(&mut self, at: (f32, f32), size: f32, push: (f32, f32)) {
        self.each_near(at, size, |goo, i, _, near| {
            goo.flow.0[i] += push.0 * near;
            goo.flow.1[i] += push.1 * near;
        });
    }

    /// Spins the liquid round `at`, `size` cells wide, at `spin` cells a second at its middle;
    /// plus is clockwise on screen.
    fn vortex(&mut self, at: (f32, f32), size: f32, spin: f32) {
        self.each_near(at, size, |goo, i, (dx, dy), near| {
            let r = (dx * dx + dy * dy).sqrt().max(0.5);
            let speed = spin * near * (r / size).min(1.0);
            goo.flow.0[i] += -dy / r * speed;
            goo.flow.1[i] += dx / r * speed;
        });
    }

    /// Runs `with` on every cell round `at`, with how far off it is and how near (1 at the
    /// middle, a Gaussian `size` cells wide).
    fn each_near(&mut self, at: (f32, f32), size: f32, mut with: impl FnMut(&mut Self, usize, (f32, f32), f32)) {
        let (w, h) = (self.width as isize, self.height as isize);
        let reach = (size * 2.5) as isize + 1;
        for y in (at.1 as isize - reach).max(0)..(at.1 as isize + reach + 1).min(h) {
            for x in (at.0 as isize - reach).max(0)..(at.0 as isize + reach + 1).min(w) {
                let (dx, dy) = (x as f32 + 0.5 - at.0, y as f32 + 0.5 - at.1);
                let near = (-(dx * dx + dy * dy) / (2.0 * size * size)).exp();
                with(self, (y * w + x) as usize, (dx, dy), near);
            }
        }
    }

    /// Keeps eddies tight: pushes the liquid round where it already turns (vorticity
    /// confinement), harder the wilder it is.
    fn confine(&mut self, dt: f32) {
        let (w, h) = (self.width, self.height);
        if w < 3 || h < 3 {
            return;
        }
        let (u, v) = (&self.flow.0, &self.flow.1);
        let at = |x: usize, y: usize| y * w + x;
        let curl = &mut self.spare.2;
        for y in 0..h {
            for x in 0..w {
                let dv = v[at((x + 1).min(w - 1), y)] - v[at(x.saturating_sub(1), y)];
                let du = u[at(x, (y + 1).min(h - 1))] - u[at(x, y.saturating_sub(1))];
                curl[at(x, y)] = 0.5 * (dv - du);
            }
        }
        let eps = CONFINE * (1.0 + 2.5 * TURBULENCE) / 3.0;
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let gx = curl[at(x + 1, y)].abs() - curl[at(x - 1, y)].abs();
                let gy = curl[at(x, y + 1)].abs() - curl[at(x, y - 1)].abs();
                let length = (gx * gx + gy * gy).sqrt() + 1e-5;
                let (nx, ny) = (gx / length, gy / length);
                let c = curl[at(x, y)];
                self.flow.0[at(x, y)] += eps * ny * c * dt * 10.0;
                self.flow.1[at(x, y)] -= eps * nx * c * dt * 10.0;
            }
        }
    }

    /// The flow carries itself along, slows by its thickness, and is kept from piling up.
    fn flow_step(&mut self, dt: f32) {
        let (w, h) = (self.width, self.height);
        // Calmer liquid is thinner and keeps going; stirred, it thickens and stops sooner.
        let slow = (-dt * (1.0 + 8.0 * CURVE * self.energy).max(0.15) / SETTLE).exp();
        let grip = (-dt * GRIP).exp();
        let (u, v) = (&self.flow.0, &self.flow.1);
        let (nu, nv) = (&mut self.spare.0, &mut self.spare.1);
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let (bx, by) = (x as f32 - u[i] * dt, y as f32 - v[i] * dt);
                let wall = if x == 0 || y == 0 || x == w - 1 || y == h - 1 { grip } else { 1.0 };
                nu[i] = (sample(u, w, h, bx, by) * slow * wall).clamp(-FASTEST, FASTEST);
                nv[i] = (sample(v, w, h, bx, by) * slow * wall).clamp(-FASTEST, FASTEST);
            }
        }
        std::mem::swap(&mut self.flow.0, &mut self.spare.0);
        std::mem::swap(&mut self.flow.1, &mut self.spare.1);
        walls(&mut self.flow, w, h);
        // Pressure: the flow made free of divergence, from where it was last step.
        let (u, v) = (&self.flow.0, &self.flow.1);
        let at = |x: usize, y: usize| y * w + x;
        let div = &mut self.spare.2;
        for y in 0..h {
            for x in 0..w {
                let du = u[at((x + 1).min(w - 1), y)] - u[at(x.saturating_sub(1), y)];
                let dv = v[at(x, (y + 1).min(h - 1))] - v[at(x, y.saturating_sub(1))];
                div[at(x, y)] = -0.5 * (du + dv);
            }
        }
        let p = &mut self.pressure;
        for _ in 0..ROUNDS {
            for y in 0..h {
                for x in 0..w {
                    let around = p[at(x.saturating_sub(1), y)]
                        + p[at((x + 1).min(w - 1), y)]
                        + p[at(x, y.saturating_sub(1))]
                        + p[at(x, (y + 1).min(h - 1))];
                    // Over-relaxed, as swipely's solve.
                    let next = (div[at(x, y)] + around) / 4.0;
                    p[at(x, y)] += 1.6 * (next - p[at(x, y)]);
                }
            }
        }
        for y in 0..h {
            for x in 0..w {
                let i = at(x, y);
                self.flow.0[i] -= 0.5 * (p[at((x + 1).min(w - 1), y)] - p[at(x.saturating_sub(1), y)]);
                self.flow.1[i] -= 0.5 * (p[at(x, (y + 1).min(h - 1))] - p[at(x, y.saturating_sub(1))]);
            }
        }
        walls(&mut self.flow, w, h);
    }

    /// The dye: ink poured in, carried by the flow, spreading a little into its neighbours.
    fn dye_step(&mut self, dt: f32) {
        let (w, h) = (self.width, self.height);
        if let Some((at, colour, left)) = self.pour {
            let rate = dt * POUR;
            let size = self.height as f32 * 0.35;
            self.each_near(at, size, |goo, i, _, near| {
                let k = 1.0 - (-rate * near * near).exp();
                let to = [colour[0], colour[1], colour[2], 1.0];
                for (c, t) in goo.dye[i].iter_mut().zip(to) {
                    *c += (t - *c) * k;
                }
            });
            self.pour = (left > dt).then_some((at, colour, left - dt));
        }
        let out = &mut self.spare_dye;
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let (bx, by) = (x as f32 - self.flow.0[i] * dt, y as f32 - self.flow.1[i] * dt);
                out[i] = std::array::from_fn(|c| sample_dye(&self.dye, c, w, h, bx, by));
            }
        }
        // Spreads into its neighbours, keeping how much there is.
        let blur = SPREAD * dt;
        let at = |x: usize, y: usize| y * w + x;
        for y in 0..h {
            for x in 0..w {
                let i = at(x, y);
                let around = [
                    out[at(x.saturating_sub(1), y)],
                    out[at((x + 1).min(w - 1), y)],
                    out[at(x, y.saturating_sub(1))],
                    out[at(x, (y + 1).min(h - 1))],
                ];
                self.dye[i] = std::array::from_fn(|c| {
                    let sum: f32 = around.iter().map(|a| a[c]).sum();
                    ((out[i][c] + blur * sum) / (1.0 + 4.0 * blur)).clamp(0.0, 1.0)
                });
            }
        }
    }

    /// The flakes ride the flow, midpoint by midpoint, and tumble faster where it's quick.
    fn flake_step(&mut self, dt: f32) {
        let (w, h) = (self.width, self.height);
        let (u, v) = (&self.flow.0, &self.flow.1);
        let at = |p: (f32, f32)| (sample(u, w, h, p.0 - 0.5, p.1 - 0.5), sample(v, w, h, p.0 - 0.5, p.1 - 0.5));
        let edge = 0.3;
        for flake in &mut self.flakes {
            let (u0, v0) = at(flake.at);
            let (u1, v1) = at((flake.at.0 + u0 * dt * 0.5, flake.at.1 + v0 * dt * 0.5));
            flake.at = (
                (flake.at.0 + u1 * dt).clamp(edge, w as f32 - edge),
                (flake.at.1 + v1 * dt).clamp(edge, h as f32 - edge),
            );
            let speed = (u1 * u1 + v1 * v1).sqrt() / FAST;
            flake.phase = (flake.phase
                + flake.rate * dt * 1.5 * (speed / (speed + 0.003) * 0.3 + (speed / 2.0).min(1.0)))
            .rem_euclid(std::f32::consts::TAU);
        }
    }

    fn make_field(&mut self) {
        let (w, h) = (self.width, self.height);
        let at = |x: usize, y: usize| y * w + x;
        let (u, v) = (&self.flow.0, &self.flow.1);
        let cells = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let d = self.dye[i];
                let amount = d[3];
                let colour = if amount > 1e-4 {
                    [(d[0] / amount).min(1.0), (d[1] / amount).min(1.0), (d[2] / amount).min(1.0)]
                } else {
                    BODY_DYE
                };
                // Shear (how the flow changes across) and speed, as swipely's flow glow reads.
                let (l, r) = (at(x.saturating_sub(1), y), at((x + 1).min(w - 1), y));
                let (t, b) = (at(x, y.saturating_sub(1)), at(x, (y + 1).min(h - 1)));
                let (ux, vx) = ((u[r] - u[l]) * 0.5, (v[r] - v[l]) * 0.5);
                let (uy, vy) = ((u[b] - u[t]) * 0.5, (v[b] - v[t]) * 0.5);
                let shear = (ux * ux + vx * vx + uy * uy + vy * vy).sqrt();
                let speed = (u[i] * u[i] + v[i] * v[i]).sqrt();
                Cell { colour, amount, stir: 0.75 * shear / SHEAR + 0.25 * speed / FAST }
            })
            .collect();
        let flakes = self
            .flakes
            .iter()
            .map(|f| {
                // Tilting as it tumbles: how much it faces the eye.
                let tilt = std::f32::consts::FRAC_PI_2 * f.phase.sin();
                let (st, ct) = f.facing.1.sin_cos();
                let facing = (st * f.facing.0.cos() * tilt.sin() + ct * tilt.cos()).clamp(-1.0, 1.0);
                (f.at.0, f.at.1, 1.0 - facing.acos() / std::f32::consts::PI)
            })
            .collect();
        self.field = Rc::new(Field { width: w, height: h, cells, flakes, step: self.steps });
    }

    /// A random number from 0 to 1, from a xorshift.
    fn uniform(&mut self) -> f32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        ((self.random >> 40) as f32 + 0.5) / (1u64 << 24) as f32
    }

    /// A normal random number, by Box-Muller.
    fn gauss(&mut self) -> f32 {
        let (u, v) = (self.uniform(), self.uniform());
        (-2.0 * u.ln()).sqrt() * (std::f32::consts::TAU * v).cos()
    }

    /// How stirred it is, 0 to 1.
    pub fn energy(&self) -> f32 {
        self.energy
    }

    /// The liquid as the frame draws it.
    pub fn field(&self) -> Rc<Field> {
        self.field.clone()
    }
}

/// `values` at `x`, `y` (cell centres at whole numbers), blended, held inside the grid.
fn sample(values: &[f32], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (gx, gy) = (x as usize, y as usize);
    let (nx, ny) = ((gx + 1).min(w - 1), (gy + 1).min(h - 1));
    let (tx, ty) = (x - gx as f32, y - gy as f32);
    let at = |x: usize, y: usize| values[y * w + x];
    let top = at(gx, gy) + (at(nx, gy) - at(gx, gy)) * tx;
    let bottom = at(gx, ny) + (at(nx, ny) - at(gx, ny)) * tx;
    top + (bottom - top) * ty
}

/// The same for one part `c` of the dye.
fn sample_dye(values: &[[f32; 4]], c: usize, w: usize, h: usize, x: f32, y: f32) -> f32 {
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (gx, gy) = (x as usize, y as usize);
    let (nx, ny) = ((gx + 1).min(w - 1), (gy + 1).min(h - 1));
    let (tx, ty) = (x - gx as f32, y - gy as f32);
    let at = |x: usize, y: usize| values[y * w + x][c];
    let top = at(gx, gy) + (at(nx, gy) - at(gx, gy)) * tx;
    let bottom = at(gx, ny) + (at(nx, ny) - at(gx, ny)) * tx;
    top + (bottom - top) * ty
}

/// The frame's walls: no flow through them.
fn walls((u, v): &mut (Vec<f32>, Vec<f32>), w: usize, h: usize) {
    for y in 0..h {
        u[y * w] = u[y * w].max(0.0);
        u[y * w + w - 1] = u[y * w + w - 1].min(0.0);
    }
    for x in 0..w {
        v[x] = v[x].max(0.0);
        v[(h - 1) * w + x] = v[(h - 1) * w + x].min(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn liquid() -> Goo {
        let mut goo = Goo::new(7);
        goo.fit(400.0, 60.0);
        goo
    }

    #[test]
    fn a_stir_calms_down_by_itself_and_the_same_at_any_frame_rate() {
        let mut fast = liquid();
        let mut slow = liquid();
        fast.stir(1.0);
        slow.stir(1.0);
        for _ in 0..30 {
            fast.advance(1.0 / 240.0);
        }
        for _ in 0..4 {
            slow.advance(1.0 / 32.0);
        }
        assert!(fast.energy() > 0.5, "{}", fast.energy());
        for _ in 0..450 {
            fast.advance(1.0 / 120.0);
        }
        for _ in 0..120 {
            slow.advance(1.0 / 30.0);
        }
        assert!((fast.energy() - slow.energy()).abs() < 0.03);
        assert!(fast.energy() < 0.35, "{}", fast.energy());
    }

    /// How the liquid turns overall: plus clockwise on screen.
    fn turning(goo: &Goo) -> f32 {
        let (w, h) = (goo.width, goo.height);
        let mut sum = 0.0;
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let dv = goo.flow.1[y * w + x + 1] - goo.flow.1[y * w + x - 1];
                let du = goo.flow.0[(y + 1) * w + x] - goo.flow.0[(y - 1) * w + x];
                sum += dv - du;
            }
        }
        sum
    }

    #[test]
    fn a_switch_swirls_the_liquid_one_way_forward_and_the_other_way_back() {
        let (mut forward, mut back) = (liquid(), liquid());
        forward.switch(true, (200.0, 20.0), None);
        back.switch(false, (200.0, 20.0), None);
        for _ in 0..6 {
            forward.advance(1.0 / 60.0);
            back.advance(1.0 / 60.0);
        }
        assert!(turning(&forward) > 0.0 && turning(&back) < 0.0, "{} {}", turning(&forward), turning(&back));
    }

    #[test]
    fn a_switch_pours_its_colour_in_at_the_tab() {
        let mut goo = liquid();
        goo.switch(true, (100.0, 20.0), Some([0.0, 0.8, 1.0]));
        for _ in 0..20 {
            goo.advance(1.0 / 60.0);
        }
        let field = goo.field();
        let near = field.at(25.0, 5.0);
        let far = field.at(95.0, 10.0);
        assert!(near.colour[1] > near.colour[0] && near.amount > far.amount, "{near:?} {far:?}");
        assert!((far.colour[0] - BODY_DYE[0]).abs() < 0.05);
    }

    #[test]
    fn a_switch_stirs_up_light_and_it_stays_sane() {
        let mut goo = liquid();
        let calm: f32 = goo.field().cells.iter().map(|c| c.stir).sum();
        goo.switch(true, (200.0, 20.0), None);
        for _ in 0..30 {
            goo.advance(1.0 / 60.0);
        }
        let field = goo.field();
        let stirred: f32 = field.cells.iter().map(|c| c.stir).sum();
        assert!(stirred > calm + 1.0);
        assert!(field.cells.iter().all(|c| c.stir.is_finite() && c.amount.is_finite()));
        assert!(!field.flakes.is_empty());
        assert!(field.flakes.iter().all(|f| f.0.is_finite() && (0.0..=1.0).contains(&f.2)));
        // Left for a while, it doesn't run away.
        for _ in 0..600 {
            goo.advance(1.0 / 30.0);
        }
        assert!(goo.flow.0.iter().chain(&goo.flow.1).all(|v| v.abs() <= FASTEST));
    }

    #[test]
    fn a_stall_moves_it_on_by_one_frame_at_most() {
        let mut goo = liquid();
        goo.keep_stirred(1.0);
        goo.advance(30.0);
        assert!(goo.energy() > 0.5);
    }
}
