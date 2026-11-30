//! The frame-time governor: keeps the frame rate up by scaling the engine's fidelity to what the
//! device manages right now (engine/spec/governor). New in the engine, not a port: swipely's
//! `AnimQuality` gives the fixed settings it starts from (the base), and the governor only ever
//! lowers them, one rung of a ladder at a time.
//!
//! - A mode sets the frame rate to aim for: battery 30 fps, normal 60 up to the screen's rate,
//!   performance 120 (or the screen's, when lower). Custom aims at its own frame cap.
//! - The ladder runs from the base (rung 0) down: first the frame rate above what the mode keeps
//!   (normal drops 120 → 90 → 60 before anything looks worse), then fidelity at the kept rate,
//!   liquid grid first (cells, then the liquid's rate, sparkles, rim lobes), and last the frame rate
//!   below the kept one, never under [FLOOR_FPS].
//! - Every frame the app hands in how long its work took and the time since the last frame. A frame
//!   is over budget when its work takes more than [HEADROOM] of the frame period, or the frame came
//!   late (a missed vsync, so the GPU or the system was the slow part).
//! - Down fast: [DOWN_FRAMES] frames over budget in a row step down one rung, two when the recent
//!   average is far over. Up slowly: the work the next rung up is expected to take (the slow average
//!   times what that rung was seen to cost against this one, learned at each step) must stay under
//!   [UP_SHARE] of its budget for [UP_HOLD_MS]. A step up that has to be undone soon doubles that wait (up to
//!   [UP_HOLD_MAX_MS]), so the governor doesn't flicker between two rungs; a long calm halves it again.
//!
//! The same code runs on the PC and the phone, so their logs compare. Everything is deterministic:
//! the same frame times give the same rungs. A governor that is [Governor::fixed] stays at rung 0, so
//! bit-exact reference runs are untouched.

/// Never aim below this many frames a second.
pub const FLOOR_FPS: i32 = 24;
/// The frame rates the ladder uses between the top and the floor.
pub const RATES: [i32; 11] = [240, 165, 144, 120, 90, 72, 60, 45, 40, 30, 24];
/// The liquid grid's levels (cells across), each twice the area of the next: the levels a liquid
/// shape runs at (`fluid.rs`). A base between levels steps down to the next one.
pub const CELLS: [i32; 4] = [28, 40, 56, 80];
/// The liquid grid the ladder keeps until the liquid's rate, sparkles and rim lobes are down.
pub const LIQUID_CELLS_KEPT: i32 = 40;
/// The share of the frame period the work may take.
pub const HEADROOM: f32 = 0.85;
/// Frames over budget in a row that step down.
pub const DOWN_FRAMES: i32 = 3;
/// The recent average over the budget by this much steps down two rungs at once.
pub const FAR_OVER: f32 = 1.6;
/// A step up needs the next rung's expected work under this share of its budget.
pub const UP_SHARE: f32 = 0.9;
/// What a rung is expected to cost against the one below it, before the governor has seen both:
/// a frame-rate rung costs the same per frame; a fidelity rung is guessed at this much more.
pub const GUESS_RATIO: f32 = 1.5;
/// Frames after a step before the new rung's cost is read, to learn the two rungs' ratio.
pub const LEARN_FRAMES: i32 = 8;
/// How long it must stay so, ms, at first.
pub const UP_HOLD_MS: f32 = 1000.0;
/// The longest that wait grows to, ms.
pub const UP_HOLD_MAX_MS: f32 = 16000.0;
/// A step down this soon after a step up, ms, makes the next step up wait twice as long.
pub const BOUNCE_MS: f32 = 3000.0;
/// This long without a step down halves the wait again, ms.
pub const SETTLE_MS: f32 = 20000.0;
/// After a step down, frames ignored while the new rung takes hold (the grid resizes on the
/// liquid's thread, so its first frames are not yet the new cost).
pub const SETTLE_FRAMES: i32 = 4;
/// A gap between frames longer than this, ms, is a pause, not a slow frame: it is ignored.
pub const PAUSE_MS: f32 = 250.0;
/// A frame later than this many periods missed its vsync.
pub const LATE: f32 = 1.6;
/// The fast and slow averages' weights for the newest frame.
pub const FAST_W: f32 = 0.25;
pub const SLOW_W: f32 = 1.0 / 32.0;
/// The lowest liquid rate, sparkle share and rim lobes the ladder goes to.
pub const MIN_LIQUID_HZ: i32 = 30;
pub const MIN_SPARKLES: f32 = 0.5;
pub const MIN_RIM_LOBES: i32 = 2;

/// What the user picked. Battery 30 fps, normal 60 to the screen's rate, performance 120, custom
/// its own frame cap (fps).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Battery,
    Normal,
    Performance,
    Custom(i32),
}

impl Mode {
    /// Swipely's quality modes as numbers (frame::quality): battery, balanced (normal), smooth
    /// (performance), custom with `fps_cap`.
    pub fn of(quality_mode: i32, fps_cap: i32) -> Mode {
        match quality_mode {
            0 => Mode::Battery,
            2 => Mode::Performance,
            3 => Mode::Custom(fps_cap),
            _ => Mode::Normal,
        }
    }

    /// The frame rate at the top of the ladder and the one kept before fidelity drops, on a
    /// screen of `screen_hz`.
    pub fn targets(self, screen_hz: i32) -> (i32, i32) {
        let screen = screen_hz.max(FLOOR_FPS);
        let (top, keep) = match self {
            Mode::Battery => (30, 30),
            Mode::Normal => (screen, 60),
            Mode::Performance => (120, 120),
            Mode::Custom(cap) => (cap, cap),
        };
        let top = top.clamp(FLOOR_FPS, screen);
        (top, keep.clamp(FLOOR_FPS, top))
    }
}

/// How much the engine spends on a frame: the frame rate aimed at and each subsystem's fidelity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    /// Frames a second aimed at.
    pub fps: i32,
    /// The liquid grid's cells across.
    pub liquid_cells: i32,
    /// The liquid's steps a second (at or above `fps`: one every frame).
    pub liquid_hz: i32,
    /// The share of sparkles the liquid carries, 0..1.
    pub sparkles: f32,
    /// The most lobes the rim rings in.
    pub rim_lobes: i32,
}

impl Plan {
    /// The frame period, ms.
    pub fn period_ms(&self) -> f32 {
        1000.0 / self.fps as f32
    }
    /// The work a frame may take, ms.
    pub fn budget_ms(&self) -> f32 {
        self.period_ms() * HEADROOM
    }
}

/// The settings fidelity starts from (the user's, from `AnimQuality`): liquid cells, liquid rate
/// (Hz, at or above the frame rate: every frame), sparkle share, rim lobes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Base {
    pub liquid_cells: i32,
    pub liquid_hz: i32,
    pub sparkles: f32,
    pub rim_lobes: i32,
}

impl Base {
    pub fn of(q: &crate::frame::quality::AnimQuality) -> Base {
        Base {
            liquid_cells: q.liquid_cells,
            liquid_hz: q.liquid_hz,
            sparkles: q.sparkles,
            rim_lobes: q.rim_lobes,
        }
    }
}

/// The rungs for `mode` on a screen of `screen_hz` from `base`, best first. Each differs from the
/// one before in one thing.
pub fn ladder(mode: Mode, screen_hz: i32, base: Base) -> Vec<Plan> {
    let (top, keep) = mode.targets(screen_hz);
    let mut p = Plan {
        fps: top,
        liquid_cells: base.liquid_cells,
        // A liquid rate at or above the frame rate steps every frame: keep it as the frame rate.
        liquid_hz: base.liquid_hz,
        sparkles: base.sparkles,
        rim_lobes: base.rim_lobes,
    };
    let mut out = vec![p];
    // 1. The frame rate down to the kept one.
    for &r in RATES.iter().filter(|&&r| r < top && r >= keep) {
        p.fps = r;
        out.push(p);
    }
    // 2. Fidelity at the kept rate: the liquid grid down to LIQUID_CELLS_KEPT (a coarser grid loses
    // the small eddies), then the liquid's rate, sparkles and rim lobes, then the grid below it.
    let cells = p.liquid_cells;
    for &c in CELLS
        .iter()
        .rev()
        .filter(|&&c| c < cells && c >= LIQUID_CELLS_KEPT)
    {
        p.liquid_cells = c;
        out.push(p);
    }
    let mut hz = p.liquid_hz.min(p.fps);
    while hz > MIN_LIQUID_HZ {
        hz = (hz * 3 / 4).max(MIN_LIQUID_HZ);
        p.liquid_hz = hz;
        out.push(p);
    }
    let mut s = p.sparkles;
    while s > MIN_SPARKLES + 1e-4 {
        s = (s - 0.25).max(MIN_SPARKLES);
        p.sparkles = s;
        out.push(p);
    }
    while p.rim_lobes > MIN_RIM_LOBES {
        p.rim_lobes -= 1;
        out.push(p);
    }
    let cells = p.liquid_cells;
    for &c in CELLS.iter().rev().filter(|&&c| c < cells) {
        p.liquid_cells = c;
        out.push(p);
    }
    // 3. The frame rate below the kept one, to the floor.
    for &r in RATES.iter().filter(|&&r| r < keep && r >= FLOOR_FPS) {
        p.fps = r;
        out.push(p);
    }
    out
}

/// The first guess of each rung's work against the next one down: the same for a frame-rate rung,
/// [GUESS_RATIO] for a fidelity rung.
fn guesses(rungs: &[Plan]) -> Vec<f32> {
    let mut g: Vec<f32> = rungs
        .windows(2)
        .map(|w| {
            if w[0].fps != w[1].fps {
                1.0
            } else {
                GUESS_RATIO
            }
        })
        .collect();
    g.push(1.0);
    g
}

/// What a frame did to the governor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Stay,
    Down,
    Up,
}

#[derive(Clone, Debug)]
pub struct Governor {
    rungs: Vec<Plan>,
    rung: usize,
    /// Stays at rung 0 (bit-exact runs, or the debug switch).
    pub fixed: bool,
    fast: f32,
    slow: f32,
    over_run: i32,
    settle: i32,
    calm_ms: f32,
    hold_ms: f32,
    since_up_ms: f32,
    since_down_ms: f32,
    /// ratio[r]: rung r's work against rung r + 1's, as seen (or guessed).
    ratio: Vec<f32>,
    /// A step to learn from: (the upper rung, its work, frames left before reading the lower).
    learn: Option<(usize, f32, i32, bool)>,
    /// Frames seen, steps down and up so far (for the debug readout and logs).
    pub frames: u64,
    pub downs: u32,
    pub ups: u32,
}

impl Governor {
    pub fn new(mode: Mode, screen_hz: i32, base: Base) -> Governor {
        let rungs = ladder(mode, screen_hz, base);
        Governor {
            ratio: guesses(&rungs),
            learn: None,
            rungs,
            rung: 0,
            fixed: false,
            fast: 0.0,
            slow: 0.0,
            over_run: 0,
            settle: 0,
            calm_ms: 0.0,
            hold_ms: UP_HOLD_MS,
            since_up_ms: f32::INFINITY,
            since_down_ms: f32::INFINITY,
            frames: 0,
            downs: 0,
            ups: 0,
        }
    }

    /// New settings: the ladder is made again and the governor keeps the nearest rung with the
    /// same frame rate or lower, so a settings change doesn't throw away what it learned.
    pub fn set(&mut self, mode: Mode, screen_hz: i32, base: Base) {
        let old = self.plan();
        let rungs = ladder(mode, screen_hz, base);
        let at = if self.rung == 0 {
            0
        } else {
            rungs
                .iter()
                .position(|p| p.fps <= old.fps && p.liquid_cells <= old.liquid_cells)
                .unwrap_or(0)
        };
        self.ratio = guesses(&rungs);
        self.learn = None;
        self.rungs = rungs;
        self.rung = at;
        self.over_run = 0;
        self.calm_ms = 0.0;
    }

    /// The plan for the next frame.
    pub fn plan(&self) -> Plan {
        self.rungs[if self.fixed { 0 } else { self.rung }]
    }

    pub fn rung(&self) -> usize {
        if self.fixed {
            0
        } else {
            self.rung
        }
    }

    pub fn rungs(&self) -> &[Plan] {
        &self.rungs
    }

    /// The fast and slow averages of the frames' work, ms.
    pub fn averages(&self) -> (f32, f32) {
        (self.fast, self.slow)
    }

    /// The wait before a step up, ms.
    pub fn hold_ms(&self) -> f32 {
        self.hold_ms
    }

    /// What the rung above is expected to cost against this one (ratio of their work per frame).
    pub fn ratio_up(&self) -> f32 {
        if self.rung == 0 {
            1.0
        } else {
            self.ratio[self.rung - 1]
        }
    }

    /// A frame ended: its work took `work_ms` and it came `interval_ms` after the one before.
    pub fn frame(&mut self, work_ms: f32, interval_ms: f32) -> Step {
        if work_ms.is_nan() || interval_ms.is_nan() || work_ms < 0.0 || interval_ms < 0.0 {
            return Step::Stay;
        }
        if interval_ms > PAUSE_MS {
            // A pause: the averages restart from the next frame, nothing steps.
            self.over_run = 0;
            self.calm_ms = 0.0;
            self.fast = 0.0;
            self.learn = None;
            return Step::Stay;
        }
        self.frames += 1;
        if self.fast == 0.0 {
            self.fast = work_ms;
            if self.slow == 0.0 {
                self.slow = work_ms;
            }
        } else {
            self.fast += (work_ms - self.fast) * FAST_W;
        }
        self.slow += (work_ms - self.slow) * SLOW_W;
        self.since_up_ms += interval_ms;
        self.since_down_ms += interval_ms;
        if self.since_down_ms >= SETTLE_MS && self.hold_ms > UP_HOLD_MS {
            self.hold_ms = (self.hold_ms * 0.5).max(UP_HOLD_MS);
            self.since_down_ms = 0.0;
        }
        if self.fixed {
            return Step::Stay;
        }
        if self.settle > 0 {
            self.settle -= 1;
            if self.settle == 0 {
                // The new rung's cost starts from here.
                self.fast = 0.0;
                self.slow = 0.0;
            }
            return Step::Stay;
        }
        if let Some((upper, was, left, down)) = self.learn {
            if left > 1 {
                self.learn = Some((upper, was, left - 1, down));
            } else {
                self.learn = None;
                // Down: `was` is the upper rung's work, now the lower's is read. Up: the reverse.
                let r = if down {
                    was / self.fast
                } else {
                    self.fast / was
                };
                if r.is_finite() && r > 0.0 {
                    let r = r.clamp(1.0, 8.0);
                    self.ratio[upper] = 0.5 * (self.ratio[upper] + r);
                }
            }
        }

        let p = self.rungs[self.rung];
        let budget = p.budget_ms();
        let late = interval_ms > p.period_ms() * LATE;
        let over = work_ms > budget || late;
        self.over_run = if over { self.over_run + 1 } else { 0 };

        if self.over_run >= DOWN_FRAMES && self.rung + 1 < self.rungs.len() {
            let n = if self.fast > budget * FAR_OVER { 2 } else { 1 };
            let from = self.rung;
            self.rung = (self.rung + n).min(self.rungs.len() - 1);
            if self.since_up_ms < BOUNCE_MS {
                self.hold_ms = (self.hold_ms * 2.0).min(UP_HOLD_MAX_MS);
            }
            // A frame that was only late (the GPU, the system) says nothing about the work's ratio.
            self.learn =
                (self.rung == from + 1 && !late).then_some((from, self.fast, LEARN_FRAMES, true));
            self.over_run = 0;
            self.calm_ms = 0.0;
            self.settle = SETTLE_FRAMES;
            self.since_down_ms = 0.0;
            self.downs += 1;
            return Step::Down;
        }

        if self.rung > 0 && !over {
            let up = self.rungs[self.rung - 1];
            let ratio = self.ratio[self.rung - 1];
            let fits = up.budget_ms() * UP_SHARE;
            if self.slow * ratio < fits && self.fast * ratio < up.budget_ms() {
                self.calm_ms += interval_ms;
            } else {
                self.calm_ms = 0.0;
            }
            if self.calm_ms >= self.hold_ms {
                self.learn = Some((self.rung - 1, self.fast, LEARN_FRAMES, false));
                self.rung -= 1;
                self.calm_ms = 0.0;
                self.since_up_ms = 0.0;
                self.settle = SETTLE_FRAMES;
                self.ups += 1;
                return Step::Up;
            }
        } else {
            self.calm_ms = 0.0;
        }
        Step::Stay
    }
}
