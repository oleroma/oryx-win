//! The frame-time governor: keeps the frame rate up on what the device manages right now
//! (engine/spec/governor). New in the engine, not a port: swipely's `AnimQuality` gives the fixed
//! settings it starts from (the base). It changes the frame rate only, so the liquid looks and moves
//! the same at any frame rate; the one exception is an emergency brake, below.
//!
//! - A mode sets the frame rate to aim for: battery 30 fps, normal 60 up to the screen's rate,
//!   performance 120 (or the screen's, when lower). Custom aims at its own frame cap.
//! - The ladder runs from the base (rung 0) down: the frame rate, through what the mode keeps
//!   (normal drops 120 → 90 → 60 first), down to [FLOOR_FPS]; and last the brake, the liquid grid
//!   one level coarser at the floor, when even 24 fps can't be held.
//! - The brake sticks: once it's on, the liquid stays one level coarser for as long as the governor
//!   lives (the frame rate still comes back up), so the look changes at most once a session. The
//!   grid a device runs at is picked before, at launch ([pick_cells]), not by the governor.
//! - Every frame the app hands in how long its work took and the time since the last frame. A frame
//!   is over budget when its work takes more than [HEADROOM] of the frame period, or the frame came
//!   late (a missed vsync, so the GPU or the system was the slow part).
//! - Down fast: [DOWN_FRAMES] frames over budget in a row step down one rung, two when the recent
//!   average is far over. Up slowly: the work (its slow average: a frame's takes as long at any
//!   rate) must stay under [UP_SHARE] of the next rung up's budget for [UP_HOLD_MS] of frames, however
//!   many pauses lie between them. A step up that has to be undone soon doubles that wait (up to
//!   [UP_HOLD_MAX_MS]), so the governor doesn't flicker between two rungs; a long calm halves it again.
//!   (Until engine 0.50 it learned at each step what the upper rung cost against the lower: something
//!   else that loaded the device and went again left it reckoning a frame at a higher rate up to eight
//!   times dearer, and it never climbed back; and a pause started the wait again, so swipes shorter
//!   than the wait never climbed at all: Swipely at 40 fps after music, 2026-12-17.)
//!
//! The same code runs on the PC and the phone, so their logs compare. Everything is deterministic:
//! the same frame times give the same rungs. A governor that is [Governor::fixed] stays at rung 0, so
//! bit-exact reference runs are untouched.

/// Never aim below this many frames a second.
pub const FLOOR_FPS: i32 = 24;
/// The frame rates the ladder uses between the top and the floor.
pub const RATES: [i32; 11] = [240, 165, 144, 120, 90, 72, 60, 45, 40, 30, 24];
/// The liquid grid's levels (cells across), each twice the area of the next: the levels a liquid
/// shape runs at (`fluid/`). A base between levels steps down to the next one.
pub const CELLS: [i32; 4] = [28, 40, 56, 80];
/// The share of the kept frame period the liquid may take at launch ([pick_cells]).
pub const LIQUID_SHARE: f32 = 0.35;
/// The share of the frame period the work may take.
pub const HEADROOM: f32 = 0.85;
/// Frames over budget in a row that step down.
pub const DOWN_FRAMES: i32 = 3;
/// The recent average over the budget by this much steps down two rungs at once.
pub const FAR_OVER: f32 = 1.6;
/// A step up needs the next rung's expected work under this share of its budget.
pub const UP_SHARE: f32 = 0.9;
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
/// The lowest liquid rate, sparkle share and rim lobes 0.3.0's ladder went to. The ladder no longer
/// changes them.
#[deprecated(
    note = "the governor changes only the frame rate now (and the grid, once, as a brake)"
)]
pub const MIN_LIQUID_HZ: i32 = 30;
#[deprecated(
    note = "the governor changes only the frame rate now (and the grid, once, as a brake)"
)]
pub const MIN_SPARKLES: f32 = 0.5;
#[deprecated(
    note = "the governor changes only the frame rate now (and the grid, once, as a brake)"
)]
pub const MIN_RIM_LOBES: i32 = 2;

/// The level below `cells` in [CELLS], if any.
pub fn coarser(cells: i32) -> Option<i32> {
    CELLS.iter().rev().copied().find(|&c| c < cells)
}

/// The grid to run at, picked once at launch: the finest level at or under `base_cells` whose
/// liquid work a frame fits [LIQUID_SHARE] of the frame period `mode` keeps. `step_ms(cells)` is what
/// one liquid step takes at that grid (the app times a few, on its own liquid); `liquid_hz` is the
/// liquid's steps a second. Tried from the finest down; the coarsest level if none fits.
pub fn pick_cells(
    mode: Mode,
    screen_hz: i32,
    base_cells: i32,
    liquid_hz: i32,
    mut step_ms: impl FnMut(i32) -> f32,
) -> i32 {
    let (_, keep) = mode.targets(screen_hz);
    let budget = 1000.0 / keep as f32 * LIQUID_SHARE;
    let steps = liquid_hz.max(1) as f32 / keep as f32;
    for &c in CELLS.iter().rev().filter(|&&c| c <= base_cells) {
        if step_ms(c) * steps <= budget {
            return c;
        }
    }
    CELLS[0]
}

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
    /// The liquid's steps a second (at or above `fps`: one every frame). Always the base's.
    pub liquid_hz: i32,
    /// The share of sparkles the liquid carries, 0..1. Always the base's.
    pub sparkles: f32,
    /// The most lobes the rim rings in. Always the base's.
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
/// one before in one thing: the frame rate, or once, the brake (the grid one level coarser).
pub fn ladder(mode: Mode, screen_hz: i32, base: Base) -> Vec<Plan> {
    ladder_of(mode, screen_hz, base, true)
}

fn ladder_of(mode: Mode, screen_hz: i32, base: Base, brake: bool) -> Vec<Plan> {
    let (top, _) = mode.targets(screen_hz);
    let mut p = Plan {
        fps: top,
        liquid_cells: base.liquid_cells,
        liquid_hz: base.liquid_hz,
        sparkles: base.sparkles,
        rim_lobes: base.rim_lobes,
    };
    let mut out = vec![p];
    // 1. The frame rate down to the floor, through the kept one.
    for &r in RATES.iter().filter(|&&r| r < top && r >= FLOOR_FPS) {
        p.fps = r;
        out.push(p);
    }
    // 2. The brake, last: the grid one level coarser, at the floor.
    if let (true, Some(c)) = (brake, coarser(p.liquid_cells)) {
        p.liquid_cells = c;
        out.push(p);
    }
    out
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
    mode: Mode,
    screen_hz: i32,
    base: Base,
    /// The brake is on: the grid is one level coarser for good.
    pub braked: bool,
    /// Whether it may brake ([`Governor::may_brake`]).
    brakes: bool,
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
    /// Frames seen, steps down and up so far (for the debug readout and logs).
    pub frames: u64,
    pub downs: u32,
    pub ups: u32,
}

impl Governor {
    pub fn new(mode: Mode, screen_hz: i32, base: Base) -> Governor {
        let rungs = ladder(mode, screen_hz, base);
        Governor {
            mode,
            screen_hz,
            base,
            braked: false,
            brakes: true,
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
        self.mode = mode;
        self.screen_hz = screen_hz;
        self.base = base;
        let rungs = self.made();
        let at = if self.rung == 0 {
            0
        } else {
            rungs
                .iter()
                .position(|p| p.fps <= old.fps && p.liquid_cells <= old.liquid_cells)
                .unwrap_or(0)
        };
        self.rungs = rungs;
        self.rung = at;
        self.over_run = 0;
        self.calm_ms = 0.0;
    }

    /// The ladder for the settings as they stand: once braked, from the grid one level coarser,
    /// with no brake left.
    fn made(&self) -> Vec<Plan> {
        let mut base = self.base;
        if self.braked {
            base.liquid_cells = coarser(base.liquid_cells).unwrap_or(base.liquid_cells);
        }
        ladder_of(self.mode, self.screen_hz, base, self.brakes && !self.braked)
    }

    /// Whether it may brake (Performance › Bigger cells when slow). Off, a brake that is on comes
    /// off and the ladder ends at the frame rate's floor.
    pub fn may_brake(&mut self, on: bool) {
        if self.brakes == on {
            return;
        }
        self.brakes = on;
        self.braked = false;
        self.set(self.mode, self.screen_hz, self.base);
    }

    /// The brake went on: the ladder is made again without it, at the same frame rate.
    fn brake(&mut self) {
        let fps = self.rungs[self.rung].fps;
        self.braked = true;
        self.rungs = self.made();
        self.rung = self.rungs.iter().position(|p| p.fps <= fps).unwrap_or(0);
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

    /// A frame ended: its work took `work_ms` and it came `interval_ms` after the one before.
    pub fn frame(&mut self, work_ms: f32, interval_ms: f32) -> Step {
        if work_ms.is_nan() || interval_ms.is_nan() || work_ms < 0.0 || interval_ms < 0.0 {
            return Step::Stay;
        }
        if interval_ms > PAUSE_MS {
            // A pause: the averages restart from the next frame, nothing steps. The calm before it
            // still counts.
            self.over_run = 0;
            self.fast = 0.0;
            self.slow = 0.0;
            self.went_by(interval_ms);
            return Step::Stay;
        }
        self.average(work_ms, interval_ms);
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

        let p = self.rungs[self.rung];
        let budget = p.budget_ms();
        let late = interval_ms > p.period_ms() * LATE;
        let over = work_ms > budget || late;
        self.over_run = if over { self.over_run + 1 } else { 0 };

        if self.over_run >= DOWN_FRAMES && self.rung + 1 < self.rungs.len() {
            return self.down(budget);
        }
        if self.rung == 0 || over {
            self.calm_ms = 0.0;
            return Step::Stay;
        }
        self.up(interval_ms)
    }

    /// The frame's work into the fast and slow averages, and its time.
    fn average(&mut self, work_ms: f32, interval_ms: f32) {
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
        self.went_by(interval_ms);
    }

    /// `ms` went by since the last step up and down: the hold before stepping up again halves for
    /// each [SETTLE_MS] without a step down.
    fn went_by(&mut self, ms: f32) {
        self.since_up_ms += ms;
        self.since_down_ms += ms;
        while self.since_down_ms >= SETTLE_MS && self.hold_ms > UP_HOLD_MS {
            self.hold_ms = (self.hold_ms * 0.5).max(UP_HOLD_MS);
            self.since_down_ms -= SETTLE_MS;
        }
    }

    /// Down a rung, or two when far over `budget`.
    fn down(&mut self, budget: f32) -> Step {
        let n = if self.fast > budget * FAR_OVER { 2 } else { 1 };
        let from = self.rung;
        self.rung = (self.rung + n).min(self.rungs.len() - 1);
        let braked_now = !self.braked
            && (from + 1..=self.rung)
                .any(|r| self.rungs[r].liquid_cells < self.rungs[r - 1].liquid_cells);
        if self.since_up_ms < BOUNCE_MS {
            self.hold_ms = (self.hold_ms * 2.0).min(UP_HOLD_MAX_MS);
        }
        self.over_run = 0;
        self.calm_ms = 0.0;
        self.settle = SETTLE_FRAMES;
        self.since_down_ms = 0.0;
        self.downs += 1;
        if braked_now {
            self.brake();
        }
        Step::Down
    }

    /// Up a rung (always a frame rate: the brake never comes off) once the work has fit the rung
    /// above for the hold time.
    fn up(&mut self, interval_ms: f32) -> Step {
        let budget = self.rungs[self.rung - 1].budget_ms();
        if self.slow < budget * UP_SHARE && self.fast < budget {
            self.calm_ms += interval_ms;
        } else {
            self.calm_ms = 0.0;
        }
        if self.calm_ms < self.hold_ms {
            return Step::Stay;
        }
        self.rung -= 1;
        self.calm_ms = 0.0;
        self.since_up_ms = 0.0;
        self.settle = SETTLE_FRAMES;
        self.ups += 1;
        Step::Up
    }
}
