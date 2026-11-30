//! What a ringing spring will do, and the haptic taps that follow a snap.
//!
//! Port of swipely `menu/FeedbackEngine.kt` (`SwingAhead`) and `menu/BounceTaps.kt`. Same `f32`
//! maths and order of operations (`engine/spec/taps`).

// Kept as swipely writes them: `!(a > b)` is true for NaN; index loops mirror swipely's.
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::needless_range_loop)]

use crate::body::GelBody;

/// Kotlin's maths on a `Float` goes through `double`; so do these.
#[inline]
fn exp(x: f32) -> f32 {
    (x as f64).exp() as f32
}
#[inline]
fn cos(x: f32) -> f32 {
    (x as f64).cos() as f32
}
#[inline]
fn sin(x: f32) -> f32 {
    (x as f64).sin() as f32
}
#[inline]
fn atan2(y: f32, x: f32) -> f32 {
    (y as f64).atan2(x as f64) as f32
}
#[inline]
fn hypot(x: f32, y: f32) -> f32 {
    (x as f64).hypot(y as f64) as f32
}

/// `Math.PI.toFloat()`.
const PI_F: f32 = std::f64::consts::PI as f32;

/// What a ringing spring will do, worked out from where it is: `x(t) = e^(-sigma t) (x cos wd t +
/// q sin wd t)`, with `x` its place, `v` its speed, `wd` its ring (radians a second) and `sigma` its
/// decay (a second). The gel body's core and rim are such springs, so the moment it lands is known
/// as it is kicked. Only what the springs do by themselves. Plain maths, no state.
pub struct SwingAhead;

impl SwingAhead {
    /// Nothing sooner than this much of a turn ahead counts: it is happening now.
    const SOON: f32 = 0.05;

    fn quad(x: f32, v: f32, wd: f32, sigma: f32) -> f32 {
        (v + sigma * x) / wd
    }

    /// Seconds until it next passes through zero.
    pub fn zero_in(x: f32, v: f32, wd: f32, sigma: f32) -> f32 {
        let mut th = atan2(-x, Self::quad(x, v, wd, sigma));
        while th < Self::SOON {
            th += PI_F;
        }
        th / wd
    }

    /// Seconds until its next peak on the side above zero.
    pub fn peak_in(x: f32, v: f32, wd: f32, sigma: f32) -> f32 {
        let mut th = atan2(wd, sigma) - atan2(x, Self::quad(x, v, wd, sigma));
        while th < Self::SOON {
            th += 2.0 * PI_F;
        }
        while th >= 2.0 * PI_F + Self::SOON {
            th -= 2.0 * PI_F;
        }
        th / wd
    }

    /// How far it still swings `t` seconds on: its envelope.
    pub fn swing_at(x: f32, v: f32, wd: f32, sigma: f32, t: f32) -> f32 {
        hypot(x, Self::quad(x, v, wd, sigma)) * exp(-sigma * t)
    }

    /// Where it is `t` seconds on.
    pub fn place_at(x: f32, v: f32, wd: f32, sigma: f32, t: f32) -> f32 {
        exp(-sigma * t) * (x * cos(wd * t) + Self::quad(x, v, wd, sigma) * sin(wd * t))
    }
}

/// Bounce taps: the goo dot's bounce, felt. After the tick of a snap come up to [`Self::MAX`] taps,
/// one each time the core swings back through the item, each as strong as the core is fast there.
///
/// The tick plays from the touch event, a frame before the body is kicked, so the level being
/// ticked says what is about to happen to its body ([`cue`](Self::cue)) and the haptics take it
/// ([`take`](Self::take)). swipely's is one object for the app; here it is a value the app holds one of.
#[derive(Clone, Debug)]
pub struct BounceTaps {
    cue_at: i64,
    cue_x: f32,
    cue_v: f32,
    cue_hz: f32,
    cue_settle: f32,
    cue_snap: bool,
}

impl Default for BounceTaps {
    fn default() -> Self {
        Self {
            cue_at: i64::MIN / 2,
            cue_x: 0.0,
            cue_v: 0.0,
            cue_hz: 0.0,
            cue_settle: 0.0,
            cue_snap: false,
        }
    }
}

impl BounceTaps {
    /// The most taps after a tick.
    pub const MAX: usize = 3;
    /// A tap weaker than this, of the tick's own strength, isn't felt.
    pub const FELT: f32 = 0.06;
    /// A swing back sooner than this after the tick, ms, is the tick's; none is waited for past `LAST_MS`.
    pub const FIRST_MS: f32 = 30.0;
    pub const LAST_MS: f32 = 900.0;
    /// The strongest a tap is, of the tick's own strength, however hard the snap.
    pub const TOP: f32 = 1.5;
    /// How long a cue waits for its tick, ms.
    pub const CUE_MS: i64 = 50;

    pub fn new() -> Self {
        Self::default()
    }

    /// The core's speed, swings a second, right after a snap `kick` on a core at `x` swings moving
    /// at `v`, ringing at `hz`: never so fast that it would swing past `top`.
    pub fn kicked(x: f32, v: f32, hz: f32, kick: f32, top: f32) -> f32 {
        GelBody::after_kick(x, v, 2.0 * PI_F * hz, kick, top)
    }

    /// The taps of a core at `x` swings moving at `v`, ringing at `hz` and settling over
    /// `settle_ms`: when it next swings back through its item, ms from now, into `out_ms`, and how
    /// hard, into `out_level`, the soonest first; how many (up to [`Self::MAX`] and the slices' size).
    /// `follow` 0..1: how much a tap's strength is the body's own swing; a body that was not
    /// `snapped` now always taps as it swings.
    #[allow(clippy::too_many_arguments)]
    pub fn plan(
        x: f32,
        v: f32,
        hz: f32,
        settle_ms: f32,
        follow: f32,
        snapped: bool,
        out_ms: &mut [f32],
        out_level: &mut [f32],
    ) -> usize {
        if !(hz > 0.0) || !(settle_ms > 0.0) || !x.is_finite() || !v.is_finite() {
            return 0;
        }
        let wd = 2.0 * PI_F * hz;
        let sigma = 1000.0 / settle_ms;
        let r = SwingAhead::swing_at(x, v, wd, sigma, 0.0);
        if r < GelBody::REST {
            return 0;
        }
        let f = follow.clamp(0.0, 1.0);
        let share = if snapped {
            (1.0 + f * (r - 1.0)) / r
        } else {
            1.0
        };
        let most = Self::MAX.min(out_ms.len().min(out_level.len()));
        let mut n = 0;
        let mut ts = SwingAhead::zero_in(x, v, wd, sigma);
        while n < most {
            let t = ts * 1000.0;
            let at = ts;
            ts += PI_F / wd;
            if t < Self::FIRST_MS {
                continue;
            }
            if t > Self::LAST_MS {
                break;
            }
            let level = (share * SwingAhead::swing_at(x, v, wd, sigma, at)).min(Self::TOP);
            if level < Self::FELT {
                break;
            }
            out_ms[n] = t;
            out_level[n] = level;
            n += 1;
        }
        n
    }

    /// How long a waveform has to be for `n` taps at `at_ms`, each `each_ms` long, ms.
    pub fn length_ms(n: usize, at_ms: &[f32], each_ms: f32) -> f32 {
        if n == 0 {
            0.0
        } else {
            at_ms[n - 1] + each_ms
        }
    }

    /// Puts `n` taps at `at_ms`, of `level`, into the waveform `amps` (0..255 a step of `step_ms`),
    /// each a burst `each_ms` long rising over `attack_ms` and fading by `decay_ms`, `k` (0..1)
    /// strong at level 1. A tap only ever raises a step.
    #[allow(clippy::too_many_arguments)]
    pub fn mix(
        amps: &mut [i32],
        step_ms: i32,
        n: usize,
        at_ms: &[f32],
        level: &[f32],
        each_ms: f32,
        attack_ms: f32,
        decay_ms: f32,
        k: f32,
    ) {
        for i in 0..n {
            let from = ((at_ms[i] / step_ms as f32) as i32).max(0);
            let to = (((at_ms[i] + each_ms) / step_ms as f32) as i32)
                .wrapping_add(1)
                .min(amps.len() as i32);
            for j in from..to {
                let u = (j * step_ms) as f32 + step_ms as f32 / 2.0 - at_ms[i];
                if u < 0.0 || u >= each_ms + step_ms as f32 {
                    continue;
                }
                let e = if u < attack_ms {
                    (u / attack_ms).max(0.3)
                } else {
                    exp(-(u - attack_ms) / decay_ms.max(1.0))
                };
                let a = (((e * level[i]).min(1.0) * k * 255.0) as i32).clamp(0, 255);
                if a > amps[j as usize] {
                    amps[j as usize] = a;
                }
            }
        }
    }

    /// The tick about to play is for a goo dot whose body is at `x` swings moving at `v` (0 and 0
    /// at rest), ringing at `hz` and settling over `settle_ms`, and which the next frame kicks by
    /// `kick` (its way times its strength; 0: no snap), keeping `carry` of what it does and never
    /// past `top` swings. At `now`, ms.
    #[allow(clippy::too_many_arguments)]
    pub fn cue(
        &mut self,
        now: i64,
        x: f32,
        v: f32,
        hz: f32,
        settle_ms: f32,
        kick: f32,
        carry: f32,
        top: f32,
    ) {
        self.cue_snap = kick != 0.0;
        let keep = if self.cue_snap {
            carry.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.cue_x = x * keep;
        self.cue_v = if self.cue_snap {
            Self::kicked(self.cue_x, v * keep, hz, kick, top)
        } else {
            v
        };
        self.cue_hz = hz;
        self.cue_settle = settle_ms;
        self.cue_at = now;
    }

    /// No taps go with the next tick.
    pub fn clear(&mut self) {
        self.cue_at = i64::MIN / 2;
    }

    /// The taps for the tick playing at `now`, ms, as [`plan`](Self::plan) gives them; how many:
    /// none without a cue in the last [`Self::CUE_MS`]. The cue is used up.
    pub fn take(
        &mut self,
        now: i64,
        follow: f32,
        out_ms: &mut [f32],
        out_level: &mut [f32],
    ) -> usize {
        let age = now.wrapping_sub(self.cue_at);
        let fresh = (0..=Self::CUE_MS).contains(&age);
        self.clear();
        if !fresh {
            return 0;
        }
        Self::plan(
            self.cue_x,
            self.cue_v,
            self.cue_hz,
            self.cue_settle,
            follow,
            self.cue_snap,
            out_ms,
            out_level,
        )
    }
}
