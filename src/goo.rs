//! The liquid inside the chosen tab's frame, as swipely's goo: a little physics that the glow
//! is lit by, so it never runs on a clock of its own and never looks like a loop.
//!
//! - **Stir energy** goes up when something happens (Tab, a click on an item, typing, an answer
//!   streaming in) and calms down by itself, faster the harder it was stirred, as a thickening
//!   liquid does. It's solved exactly, so it's the same at any frame rate.
//! - **Spin** is kicked one way or the other by each switch and dies away; it swirls the
//!   pattern round the frame's middle.
//! - **Drift** is the only randomness: Brownian (Ornstein-Uhlenbeck) motion of the liquid,
//!   wilder while it's stirred, that slides the pattern along.
//! - **The pattern's clock** runs with the liquid's motion, not with time: the relief changes
//!   quickly while stirred and almost stops when calm.
//!
//! The glow reads where its relief is from it (see `raster::Relief`).

// Olex's own swipely liquid (his settings of 2026-11-30), worked out as swipely's
// `LiquidPhysics` does: a thin, hot, slippery liquid with big eddies.
/// How long the stir energy takes to calm on its own, in seconds.
const SETTLE: f32 = 24.78;
/// How much faster hard stirring calms: the liquid thickens as it's stirred.
const CURVE: f32 = 1.5;
/// How far the liquid wanders on its own, and how wild its eddies are.
const DRIFT: f32 = 4.0;
const TURBULENCE: f32 = 3.0;
/// How much a switch slips the liquid against its frame: what kicks energy and spin in.
const SLOSH: f32 = 1.0;
/// How quickly a push's slip passes, in seconds.
const SLIP: f32 = 0.15;
/// How far round a turn of spin swirls the pattern: the frame is far wider than swipely's dot,
/// so its liquid goes round slower, or its ends would streak.
const SWIRL: f32 = 0.15;
/// The steps the liquid moves in, in seconds (swipely's `MAX_STEP`).
const STEP: f32 = 0.0095;
/// The most one frame moves it: after a stall it goes on, it doesn't catch up.
const MOST: f32 = 0.1;

/// Where the liquid's pattern is, for the glow (see `raster::Relief`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pattern {
    /// How far it has slid, in pattern sizes.
    pub offset: (f32, f32),
    /// How far it has swirled round the frame, in radians.
    pub turn: f32,
    /// How hard its warp layers churn it, and where they are.
    pub warp: f32,
    pub w1: (f32, f32),
    pub w2: (f32, f32),
    /// Its surface's time, swinging back and forth as the liquid sloshes.
    pub time: f32,
}

/// The liquid's state.
#[derive(Clone, Copy, Debug)]
pub struct Goo {
    /// How stirred it is, 0 (calm) to 1.
    energy: f32,
    /// What a push slips it by, passing quickly.
    slip: f32,
    /// Spin, in radians a second; plus one way, minus the other.
    spin: f32,
    turned: f32,
    /// The drift as it wanders (`nt`) and as it shows (`n`), in pattern sizes a second.
    wander: (f32, f32),
    drift: (f32, f32),
    offset: (f32, f32),
    w1: (f32, f32),
    w2: (f32, f32),
    rate: f32,
    time: f32,
    /// What's left of a step from the last frame.
    left: f32,
    random: u64,
}

impl Default for Goo {
    fn default() -> Self {
        Goo::new(0x9e37_79b9_7f4a_7c15)
    }
}

/// `x` eased toward `to` with time constant `t` over `dt`, as swipely's `lp`.
fn ease(x: f32, to: f32, t: f32, dt: f32) -> f32 {
    x + (to - x) * (1.0 - (-dt / t).exp())
}

impl Goo {
    pub fn new(seed: u64) -> Self {
        Goo {
            energy: 0.0,
            slip: 0.0,
            spin: 0.0,
            turned: 0.0,
            wander: (0.0, 0.0),
            drift: (0.0, 0.0),
            offset: (0.0, 0.0),
            w1: (0.0, 0.0),
            w2: (0.0, 0.0),
            rate: 0.0,
            time: 0.0,
            left: 0.0,
            random: seed | 1,
        }
    }

    /// Stirs it by `amount` (0 to 1), as a push slipping the liquid against its frame.
    pub fn stir(&mut self, amount: f32) {
        self.slip = self.slip.max(SLOSH * amount.max(0.0) * 6.0);
    }

    /// A switch to another item: a stir and a spin, forward one way and back the other, as
    /// swipely's item switch. Spins the same way build up; the other way they cancel.
    pub fn switch(&mut self, forward: bool, amount: f32) {
        self.stir(amount);
        let way = if forward { 1.0 } else { -1.0 };
        self.spin = (self.spin + way * 2.5 * TURBULENCE * SLOSH * amount).clamp(-3.0, 3.0);
    }

    /// Keeps it stirred at least at `level` while something goes on, such as an answer being
    /// written.
    pub fn keep_stirred(&mut self, level: f32) {
        self.energy = self.energy.max(level.clamp(0.0, 1.0));
    }

    /// Moves it on by `dt` seconds, in steps of at most swipely's.
    pub fn advance(&mut self, dt: f32) {
        let mut left = self.left + dt.clamp(0.0, MOST);
        while left >= STEP {
            self.step(STEP);
            left -= STEP;
        }
        self.left = left;
    }

    fn step(&mut self, dt: f32) {
        let tau = SETTLE;
        // Energy: the slip feeds it, and it calms by de/dt = -(a + b e) e, exact over the step.
        let sl = self.slip;
        self.slip *= (-dt / SLIP).exp();
        let q = sl * sl / (sl * sl + 9.0);
        let a = 1.0 / tau;
        let b = (8.0 * CURVE / tau).max(-0.85 * a);
        let fade = (-a * dt).exp();
        let e = self.energy;
        let decayed = a * e * fade / (a + b * e * (1.0 - fade));
        self.energy = if q > decayed { ease(decayed, q, 0.05, dt) } else { decayed };
        // Drift: Ornstein-Uhlenbeck, wilder while stirred, shown through a short low-pass.
        let spread = 0.12 * DRIFT * (1.0 + 6.0 * TURBULENCE * self.energy);
        let keep = (-dt / 1.2).exp();
        let kick = spread * (1.0 - keep * keep).sqrt();
        let (gx, gy) = (self.gauss(), self.gauss());
        self.wander = (self.wander.0 * keep + kick * gx, self.wander.1 * keep + kick * gy);
        self.drift = (ease(self.drift.0, self.wander.0, 0.15, dt), ease(self.drift.1, self.wander.1, 0.15, dt));
        let (nx, ny) = self.drift;
        // Spin dies away; it turns the pattern.
        self.spin = ease(self.spin, 0.0, 0.25 + 0.3 * tau, dt).clamp(-3.0, 3.0);
        self.turned = (self.turned + self.spin * SWIRL * dt).rem_euclid(std::f32::consts::TAU);
        let (s, c) = self.turned.sin_cos();
        self.offset = (
            (self.offset.0 + (c * nx - s * ny) * dt).rem_euclid(256.0),
            (self.offset.1 + (s * nx + c * ny) * dt).rem_euclid(256.0),
        );
        // The surface's time swings back and forth with the drift.
        let target = nx * 6.7 * (1.0 + 4.0 * self.energy) / (1.0 + 6.0 * TURBULENCE * self.energy);
        self.rate = ease(self.rate, target, 0.3, dt);
        self.time = (self.time + (self.rate - self.time / 20.0) * dt).clamp(-40.0, 40.0);
        // The warp layers, with no frame motion to carry them.
        let n1 = (-ny * 1.25, nx * 1.25);
        let n2 = (-nx * 1.25, -ny * 1.25);
        self.w1 = (
            (self.w1.0 + (0.6 * nx - 0.3 * ny + n1.0) * 1.7 * dt).rem_euclid(256.0),
            (self.w1.1 + (0.6 * ny + 0.3 * nx + n1.1) * 1.7 * dt).rem_euclid(256.0),
        );
        self.w2 = (
            (self.w2.0 + (-0.4 * nx + n2.0) * 3.9 * dt).rem_euclid(256.0),
            (self.w2.1 + (-0.4 * ny + n2.1) * 3.9 * dt).rem_euclid(256.0),
        );
    }

    /// A normal random number, by Box-Muller from a xorshift.
    fn gauss(&mut self) -> f32 {
        let mut next = || {
            self.random ^= self.random << 13;
            self.random ^= self.random >> 7;
            self.random ^= self.random << 17;
            ((self.random >> 40) as f32 + 0.5) / (1u64 << 24) as f32
        };
        let (u, v) = (next(), next());
        (-2.0 * u.ln()).sqrt() * (std::f32::consts::TAU * v).cos()
    }

    /// How stirred it is, 0 to 1.
    pub fn energy(&self) -> f32 {
        self.energy
    }

    /// Where the pattern is now.
    pub fn pattern(&self) -> Pattern {
        Pattern {
            offset: self.offset,
            turn: self.turned,
            warp: TURBULENCE * (0.06 * DRIFT + self.energy),
            w1: self.w1,
            w2: self.w2,
            time: self.time,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stir_calms_down_by_itself_and_the_same_at_any_frame_rate() {
        let mut fast = Goo::new(7);
        let mut slow = Goo::new(7);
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

    #[test]
    fn switches_one_way_build_up_spin_and_the_other_way_cancel_it() {
        let mut goo = Goo::default();
        goo.switch(true, 0.1);
        let one = goo.spin;
        goo.switch(true, 0.1);
        assert!(goo.spin > one);
        goo.switch(false, 0.1);
        goo.switch(false, 0.1);
        assert!(goo.spin.abs() < 1e-4);
    }

    #[test]
    fn a_switch_swirls_the_pattern() {
        let mut still = Goo::new(3);
        let mut swirled = Goo::new(3);
        swirled.switch(true, 1.0);
        for _ in 0..60 {
            still.advance(1.0 / 60.0);
            swirled.advance(1.0 / 60.0);
        }
        assert!(swirled.pattern().turn > 0.2);
        assert!(still.pattern().turn.abs() < 1e-6);
        assert!(swirled.pattern().warp > still.pattern().warp);
    }

    #[test]
    fn a_stall_moves_it_on_by_one_frame_at_most() {
        let mut goo = Goo::default();
        goo.keep_stirred(1.0);
        goo.advance(30.0);
        assert!(goo.energy() > 0.5);
    }
}
