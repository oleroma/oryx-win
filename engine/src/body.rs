//! Bodies: the exact damped-spring step and the goo dot's gel body.
//!
//! Port of swipely `menu/FeedbackEngine.kt` (`OscStep`, `GooBody`). Same `f32` state and the same
//! order of operations, so a scene gives swipely's numbers (`engine/spec/body`).

// `!(a > b)` is kept as swipely writes it: it is true for NaN, which `a <= b` is not. Index loops
// mirror swipely's so the two stay easy to compare line by line.
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::needless_range_loop)]

use std::f32::consts::PI;

/// One exact step of a damped spring, `x'' = -w0² x - 2 z w0 x'`, over a fixed time: the closed
/// form as a 2x2 matrix, so it is stable at any stiffness and gives the same trace however the time
/// is cut into steps. [`OscStep::set`] works the matrix out once per spring and step length;
/// [`OscStep::x`] and [`OscStep::v`] apply it.
#[derive(Clone, Debug)]
pub struct OscStep {
    w0: f32,
    z: f32,
    h: f32,
    a11: f32,
    a12: f32,
    a21: f32,
    a22: f32,
}

impl Default for OscStep {
    fn default() -> Self {
        Self {
            w0: -1.0,
            z: -1.0,
            h: -1.0,
            a11: 1.0,
            a12: 0.0,
            a21: 0.0,
            a22: 1.0,
        }
    }
}

impl OscStep {
    pub fn new() -> Self {
        Self::default()
    }

    /// For a spring of natural frequency `w0` (radians a second) and damping ratio `z`, over `h` seconds.
    pub fn set(&mut self, w0: f32, z: f32, h: f32) {
        if w0 == self.w0 && z == self.z && h == self.h {
            return;
        }
        self.w0 = w0;
        self.z = z;
        self.h = h;
        let w = w0 as f64;
        let s = z as f64 * w;
        let t = h as f64;
        let e = (-s * t).exp();
        // c: the cosine part; k: the sine part over its rate (sin(wd t)/wd, t at critical, sinh(q t)/q past it).
        let d = 1.0 - z as f64 * z as f64;
        let (c, k) = if d > 1e-6 {
            let wd = w * d.sqrt();
            ((wd * t).cos(), (wd * t).sin() / wd)
        } else if d < -1e-6 {
            let q = w * (-d).sqrt();
            ((q * t).cosh(), (q * t).sinh() / q)
        } else {
            (1.0, t)
        };
        self.a11 = (e * (c + s * k)) as f32;
        self.a12 = (e * k) as f32;
        self.a21 = (-e * w * w * k) as f32;
        self.a22 = (e * (c - s * k)) as f32;
    }

    /// For a spring that rings at `wd` radians a second and decays at `sigma` a second (its swing falls to 1/e in 1/sigma).
    pub fn set_ring(&mut self, wd: f32, sigma: f32, h: f32) {
        let w = (wd * wd + sigma * sigma).sqrt();
        self.set(w, if w > 0.0 { sigma / w } else { 1.0 }, h);
    }

    #[inline]
    pub fn x(&self, x: f32, v: f32) -> f32 {
        self.a11 * x + self.a12 * v
    }

    #[inline]
    pub fn v(&self, x: f32, v: f32) -> f32 {
        self.a21 * x + self.a22 * v
    }
}

/// Default ring, Hz, and settling, ms (swipely `GooPhysics.HZ`, `GooPhysics.SETTLE_MS`).
pub const DEFAULT_HZ: f32 = 5.0;
pub const DEFAULT_SETTLE_MS: f32 = 160.0;

/// The goo dot's gel body: a real mass on a spring in the frame of where the dot is going. Each
/// snap to the next item is a kick ([`GelBody::kick`]), never a restart, so snaps in a row carry
/// their momentum: the same way near its period they build up, opposite ways they cancel.
///
/// Two springs ring together at the body's own frequency and damping ([`GelBody::configure`]): the
/// core, kicked the way the dot went (`swing`: how far it is thrown past the item), and the rim,
/// kicked the same way every time (`flat`: how much it flattens on landing). Both in swings: one
/// kick of 1 from rest swings to `sin(wd t) * exp(-t / settle)`.
///
/// The rim has more shapes than flat (`rim`, set up by [`GelBody::rim_springs`]): three and four
/// lobes round its edge, each a pair (along the dot's path and a quarter of a lobe round from it),
/// and its size breathing. Surface tension rings them faster the more lobes they have,
/// `w² = w_gel² + n (n² - 1) tension` (n = 2 is flat). A snap kicks them, and so can the liquid
/// inside ([`GelBody::push`]).
///
/// Stepped in fixed [`GelBody::STEP`]s with the closed form; what is drawn is the stepped state
/// carried on over the rest of the frame's time, so nothing waits for a whole step.
#[derive(Clone, Debug)]
pub struct GelBody {
    x: f32,
    v: f32,
    q: f32,
    qv: f32,
    /// Time not yet stepped, s, and the clock of the last `advance_to`, ms.
    left: f32,
    at: i64,
    wd: f32,
    sigma: f32,
    fixed: OscStep,
    part: OscStep,
    tension: f32,
    mode_damp: f32,
    skin: f32,
    rx: [f32; Self::RIMS],
    rv: [f32; Self::RIMS],
    rim_fixed: [OscStep; 4],
    rim_live: bool,

    /// The rim's other shapes as drawn now, in swings, and their speeds: three lobes
    /// ([`Self::RIM3`], along the path, and `RIM3 + 1`, a quarter of a lobe round), four
    /// ([`Self::RIM4`], `RIM4 + 1`), and its size ([`Self::BREATH`]: more than 0 swollen).
    pub rim: [f32; Self::RIMS],
    pub rim_vel: [f32; Self::RIMS],
    swing: f32,
    swing_vel: f32,
    flat: f32,
    flat_vel: f32,
    awake: bool,
    kicks: u32,
    way: f32,
    gain: f32,
}

impl Default for GelBody {
    fn default() -> Self {
        Self::new()
    }
}

impl GelBody {
    /// The fixed step, s: 240 a second.
    pub const STEP: f32 = 1.0 / 240.0;
    /// The most steps a frame takes: 50 ms.
    pub const MAX_STEPS: i32 = 12;
    /// Under this swing it is at rest.
    pub const REST: f32 = 0.004;
    /// The hardest kick, and the most a spring may swing however many kicks pile up.
    pub const MAX_GAIN: f32 = 3.0;
    pub const MAX_SWING: f32 = 4.0;
    /// The rim's shapes: three lobes (a pair), four (a pair), its size.
    pub const RIM3: usize = 0;
    pub const RIM4: usize = 2;
    pub const BREATH: usize = 4;
    pub const RIMS: usize = 5;
    /// Its size breathes this many times as fast as the gel rings.
    pub const BREATH_HZ: f32 = 1.5;
    /// The most surface tension adds to a shape's frequency, radians a second squared, for n = 1.
    pub const MAX_TENSION: f32 = 4000.0;
    /// The most the liquid's push drives a shape to, swings, and changes its speed by at once, swings a second.
    pub const PUSH_TOP: f32 = 1.0;
    pub const MAX_PUSH: f32 = 60.0;

    pub fn new() -> Self {
        Self {
            x: 0.0,
            v: 0.0,
            q: 0.0,
            qv: 0.0,
            left: 0.0,
            at: 0,
            wd: 2.0 * PI * DEFAULT_HZ,
            sigma: 1000.0 / DEFAULT_SETTLE_MS,
            fixed: OscStep::new(),
            part: OscStep::new(),
            tension: 0.0,
            mode_damp: 0.0,
            skin: 0.0,
            rx: [0.0; Self::RIMS],
            rv: [0.0; Self::RIMS],
            rim_fixed: Default::default(),
            rim_live: false,
            rim: [0.0; Self::RIMS],
            rim_vel: [0.0; Self::RIMS],
            swing: 0.0,
            swing_vel: 0.0,
            flat: 0.0,
            flat_vel: 0.0,
            awake: false,
            kicks: 0,
            way: 0.0,
            gain: 0.0,
        }
    }

    /// The core as drawn now, in swings, and its speed, swings a second.
    pub fn swing(&self) -> f32 {
        self.swing
    }
    pub fn swing_vel(&self) -> f32 {
        self.swing_vel
    }
    /// The rim as drawn now, in swings (more than 0 flattened), and its speed.
    pub fn flat(&self) -> f32 {
        self.flat
    }
    pub fn flat_vel(&self) -> f32 {
        self.flat_vel
    }
    /// Whether it still rings; at rest nothing is stepped.
    pub fn awake(&self) -> bool {
        self.awake
    }
    /// Kicks so far, the last one's way (-1, 1) and strength.
    pub fn kicks(&self) -> u32 {
        self.kicks
    }
    pub fn way(&self) -> f32 {
        self.way
    }
    pub fn gain(&self) -> f32 {
        self.gain
    }

    /// Its ring, Hz, and settling, ms (the time its swing takes to fall to 1/e).
    pub fn hz(&self) -> f32 {
        self.wd / (2.0 * PI)
    }
    pub fn settle_ms(&self) -> f32 {
        1000.0 / self.sigma
    }

    /// The ring of `flat`, Hz: the gel's, faster with surface tension.
    pub fn rim_hz(&self) -> f32 {
        (self.natural2(2) - self.sigma * self.sigma).max(1.0).sqrt() / (2.0 * PI)
    }

    /// Its modes as the sound's Body modes source hears them ([`crate::bank::mode`]'s order: core,
    /// rim, three lobes, four lobes, breathing): each one's amplitude, swings (how far it would
    /// swing at most now, from where it is and how fast it moves), then its ring, Hz. Interleaved:
    /// amplitude, Hz, amplitude, Hz...
    pub fn modes(&self) -> [f32; 10] {
        let amp = |x: f32, v: f32, w: f32| (x * x + v * v / (w * w).max(1e-6)).sqrt();
        let hz = |n2: f32| n2.max(1e-6).sqrt() / (2.0 * PI);
        let pair = |k: usize, n: i32| {
            let w2 = self.natural2(n);
            (self.rim[k] * self.rim[k]
                + self.rim[k + 1] * self.rim[k + 1]
                + (self.rim_vel[k] * self.rim_vel[k] + self.rim_vel[k + 1] * self.rim_vel[k + 1])
                    / w2.max(1e-6))
            .sqrt()
        };
        let rim_w = 2.0 * PI * self.rim_hz();
        let n0 = self.natural2(0);
        [
            amp(self.swing, self.swing_vel, self.wd),
            self.hz(),
            amp(self.flat, self.flat_vel, rim_w),
            self.rim_hz(),
            pair(Self::RIM3, 3),
            hz(self.natural2(3)),
            pair(Self::RIM4, 4),
            hz(self.natural2(4)),
            amp(
                self.rim[Self::BREATH],
                self.rim_vel[Self::BREATH],
                n0.sqrt(),
            ),
            hz(n0),
        ]
    }

    /// The rim's springs: `tension` is surface tension's part of their frequency, radians a second
    /// squared (0 none), `mode_damp` how much sooner the liquid's viscosity settles the lobes, per
    /// n² - 4 (0 none), `skin` a taut skin's tension over the gel (Skin tightness), which also makes
    /// a kick bend the rim less. Together at most [`Self::MAX_TENSION`].
    pub fn rim_springs(&mut self, tension: f32, mode_damp: f32, skin: f32) {
        let s = skin.clamp(0.0, Self::MAX_TENSION);
        self.tension = (tension.clamp(0.0, Self::MAX_TENSION) + s).min(Self::MAX_TENSION);
        self.skin = s.min(self.tension);
        self.mode_damp = mode_damp.clamp(0.0, 10.0);
    }

    /// How much smaller the skin makes shape n's swing from one kick, 0..1 (1 with no skin).
    fn ease(&self, n: i32) -> f32 {
        if self.skin <= 0.0 {
            return 1.0;
        }
        let all = self.natural2(n);
        ((all - (n * (n * n - 1)) as f32 * self.skin).max(0.0) / all).sqrt()
    }

    /// Shape n's natural frequency, radians a second, squared (0: its breathing).
    fn natural2(&self, n: i32) -> f32 {
        let gel = self.wd * self.wd + self.sigma * self.sigma;
        if n == 0 {
            Self::BREATH_HZ * Self::BREATH_HZ * gel
        } else {
            gel + (n * (n * n - 1)) as f32 * self.tension
        }
    }

    /// Shape n's decay, a second: the gel's, the lobes sooner in a thicker liquid.
    fn decay(&self, n: i32) -> f32 {
        if n <= 2 {
            self.sigma
        } else {
            self.sigma * (1.0 + self.mode_damp * (n * n - 4) as f32)
        }
    }

    /// The step for shape n over `h` seconds.
    fn spring(natural2: f32, decay: f32, o: &mut OscStep, h: f32) {
        let w = natural2.sqrt();
        o.set(w, (decay / w).min(4.0), h);
    }

    fn spring_n(&self, n: i32) -> (f32, f32) {
        (self.natural2(n), self.decay(n))
    }

    fn shape_of(k: usize) -> i32 {
        if k == Self::BREATH {
            0
        } else if k >= Self::RIM4 {
            4
        } else {
            3
        }
    }

    /// What is left of spring (`x`, `v`) of shape n: it only ever falls between kicks.
    fn left2(&self, x: f32, v: f32, n: i32) -> f32 {
        x * x + v * v / self.natural2(n)
    }

    /// Rings at `hz`, settling over `settle_ms`. What it is doing carries on at the new spring.
    pub fn configure(&mut self, hz: f32, settle_ms: f32) {
        self.wd = 2.0 * PI * hz.clamp(0.2, 60.0);
        self.sigma = 1000.0 / settle_ms.clamp(5.0, 10_000.0);
    }

    /// Back to rest.
    pub fn reset(&mut self) {
        self.x = 0.0;
        self.v = 0.0;
        self.q = 0.0;
        self.qv = 0.0;
        self.left = 0.0;
        self.awake = false;
        self.rx = [0.0; Self::RIMS];
        self.rv = [0.0; Self::RIMS];
        self.rim = [0.0; Self::RIMS];
        self.rim_vel = [0.0; Self::RIMS];
        self.rim_live = false;
        self.show(0.0, 0.0, 0.0, 0.0);
    }

    fn show(&mut self, x: f32, v: f32, q: f32, qv: f32) {
        self.swing = x;
        self.swing_vel = v;
        self.flat = q;
        self.flat_vel = qv;
    }

    /// How far one of the springs still swings, squared: its envelope.
    fn amp2(&self, x: f32, v: f32) -> f32 {
        let c = (v + self.sigma * x) / self.wd;
        x * x + c * c
    }

    /// How far `flat` still swings, squared.
    fn flat2(&self, q: f32, qv: f32) -> f32 {
        if self.tension > 0.0 {
            self.left2(q, qv, 2)
        } else {
            self.amp2(q, qv)
        }
    }

    /// How hard it still rings, in snaps: 1 right after one snap of gain 1, dying away as it settles.
    pub fn level(&self) -> f32 {
        (self.energy() * 0.5).sqrt()
    }

    /// What is left of its ring, 0 at rest: its springs' envelopes, squared.
    pub fn energy(&self) -> f32 {
        if !self.awake {
            return 0.0;
        }
        let mut e = self.amp2(self.swing, self.swing_vel) + self.flat2(self.flat, self.flat_vel);
        if self.rim_live {
            for k in 0..Self::RIMS {
                e += self.left2(self.rim[k], self.rim_vel[k], Self::shape_of(k));
            }
        }
        e
    }

    /// The core's quadrature, in swings: with `swing` as the sine of its ring, this is the cosine.
    pub fn swing_quad(&self) -> f32 {
        (self.swing_vel + self.sigma * self.swing) / self.wd
    }
    pub fn flat_quad(&self) -> f32 {
        (self.flat_vel + self.sigma * self.flat) / self.wd
    }

    /// Steps it to the frame at `now`, ms. At most [`Self::MAX_STEPS`] steps: time past that (a
    /// stall) is dropped, not caught up, so it never jumps.
    pub fn advance_to(&mut self, now: i64) {
        let dt = (now - self.at).clamp(0, 1000) as f32 / 1000.0;
        self.at = now;
        if !self.awake {
            return;
        }
        self.left += dt;
        let mut n = (self.left / Self::STEP + 1e-3) as i32;
        if n > Self::MAX_STEPS {
            n = Self::MAX_STEPS;
            self.left = n as f32 * Self::STEP;
        }
        if n > 0 {
            self.steps(n);
        }
        self.rims_rest();
        if !self.rim_live
            && self.amp2(self.x, self.v) < Self::REST * Self::REST
            && self.flat2(self.q, self.qv) < Self::REST * Self::REST
        {
            self.reset();
            return;
        }
        self.show_between();
    }

    /// `n` fixed steps of the core, the surface and the rim's lobes.
    fn steps(&mut self, n: i32) {
        self.fixed.set_ring(self.wd, self.sigma, Self::STEP);
        // Flat rings as the core does until surface tension tightens it.
        let tense = self.tension > 0.0;
        if tense {
            let (a, d) = self.spring_n(2);
            Self::spring(a, d, &mut self.rim_fixed[0], Self::STEP);
        }
        for _ in 0..n {
            let f = &self.fixed;
            let nx = f.x(self.x, self.v);
            self.v = f.v(self.x, self.v);
            self.x = nx;
            let f2 = if tense {
                &self.rim_fixed[0]
            } else {
                &self.fixed
            };
            let nq = f2.x(self.q, self.qv);
            self.qv = f2.v(self.q, self.qv);
            self.q = nq;
        }
        if self.rim_live {
            self.step_rims(n);
        }
        self.left = (self.left - n as f32 * Self::STEP).max(0.0);
    }

    /// `n` fixed steps of the rim's lobes, each on its shape's spring.
    fn step_rims(&mut self, n: i32) {
        for k in 0..Self::RIMS {
            // The two of a pair share a spring.
            if k == Self::RIM3 + 1 || k == Self::RIM4 + 1 {
                continue;
            }
            let slot = match k {
                Self::BREATH => 3,
                Self::RIM3 => 1,
                _ => 2,
            };
            let pair = k != Self::BREATH;
            let (a, d) = self.spring_n(Self::shape_of(k));
            Self::spring(a, d, &mut self.rim_fixed[slot], Self::STEP);
            let o = &self.rim_fixed[slot];
            for _ in 0..n {
                let nx = o.x(self.rx[k], self.rv[k]);
                self.rv[k] = o.v(self.rx[k], self.rv[k]);
                self.rx[k] = nx;
                if pair {
                    let ny = o.x(self.rx[k + 1], self.rv[k + 1]);
                    self.rv[k + 1] = o.v(self.rx[k + 1], self.rv[k + 1]);
                    self.rx[k + 1] = ny;
                }
            }
        }
    }

    /// The rim's lobes stopped once all of them are still.
    fn rims_rest(&mut self) {
        if !self.rim_live {
            return;
        }
        let mut e = 0.0f32;
        for k in 0..Self::RIMS {
            e = e.max(self.left2(self.rx[k], self.rv[k], Self::shape_of(k)));
        }
        if e < Self::REST * Self::REST {
            self.rx = [0.0; Self::RIMS];
            self.rv = [0.0; Self::RIMS];
            self.rim = [0.0; Self::RIMS];
            self.rim_vel = [0.0; Self::RIMS];
            self.rim_live = false;
        }
    }

    /// What's shown: where the body is the time left over past its last step.
    fn show_between(&mut self) {
        if self.left > 1e-5 {
            let left = self.left;
            self.part.set_ring(self.wd, self.sigma, left);
            let sx = self.part.x(self.x, self.v);
            let sv = self.part.v(self.x, self.v);
            if self.tension > 0.0 {
                let (a, d) = self.spring_n(2);
                Self::spring(a, d, &mut self.part, left);
            }
            let fq = self.part.x(self.q, self.qv);
            let fqv = self.part.v(self.q, self.qv);
            self.show(sx, sv, fq, fqv);
            if self.rim_live {
                for k in 0..Self::RIMS {
                    let (a, d) = self.spring_n(Self::shape_of(k));
                    Self::spring(a, d, &mut self.part, left);
                    self.rim[k] = self.part.x(self.rx[k], self.rv[k]);
                    self.rim_vel[k] = self.part.v(self.rx[k], self.rv[k]);
                }
            }
        } else {
            self.show(self.x, self.v, self.q, self.qv);
            if self.rim_live {
                self.rim = self.rx;
                self.rim_vel = self.rv;
            }
        }
    }

    /// A snap, at the time of the last `advance_to`: thrown `way` (-1, 1) along the row, `gain`
    /// times as hard as a plain snap. It adds to `carry` (0..1) of whatever the body is doing, and
    /// never swings past `top` swings however the kicks pile up. The rim's lobes are kicked too, up
    /// to `lobes` of them (2: only flat; 3; 4), and its size when it `breathes`.
    pub fn kick(&mut self, way: f32, gain: f32, carry: f32, top: f32, lobes: i32, breathes: bool) {
        // The steps start again at the kick: what was drawn is where it is.
        self.x = self.swing;
        self.v = self.swing_vel;
        self.q = self.flat;
        self.qv = self.flat_vel;
        self.left = 0.0;
        if self.rim_live {
            self.rx = self.rim;
            self.rv = self.rim_vel;
        }
        if !self.awake {
            self.x = 0.0;
            self.v = 0.0;
            self.q = 0.0;
            self.qv = 0.0;
            self.rx = [0.0; Self::RIMS];
            self.rv = [0.0; Self::RIMS];
        } else if carry < 1.0 {
            let k = carry.clamp(0.0, 1.0);
            self.x *= k;
            self.v *= k;
            self.q *= k;
            self.qv *= k;
            for i in 0..Self::RIMS {
                self.rx[i] *= k;
                self.rv[i] *= k;
            }
        }
        let g = gain.clamp(0.0, Self::MAX_GAIN);
        let most = top.clamp(1.0, Self::MAX_SWING);
        self.v = Self::after_kick(self.x, self.v, self.wd, way * g, most);
        // Flat's kick is the gel's whatever its ring: one snap flattens as much with surface tension, only sooner.
        let w2 = if self.tension > 0.0 {
            (self.natural2(2) - self.sigma * self.sigma).max(1.0).sqrt()
        } else {
            self.wd
        };
        let q_top = w2 * (most * most - self.q * self.q).max(0.0).sqrt();
        self.qv = (self.qv + g * w2 * self.ease(2)).clamp(-q_top, q_top);
        if g > 0.0 {
            // Three lobes point the way it went; four, and its size, are the same either way: it lands squeezed.
            if lobes >= 3 {
                self.rim_kick(Self::RIM3, way * g, most);
            }
            if lobes >= 4 {
                self.rim_kick(Self::RIM4, g, most);
            }
            if breathes {
                self.rim_kick(Self::BREATH, -g, most);
            }
        }
        self.kicks += 1;
        self.way = way;
        self.gain = g;
        self.awake = g > 0.0 || self.awake;
        self.show(self.x, self.v, self.q, self.qv);
        if self.rim_live {
            self.rim = self.rx;
            self.rim_vel = self.rv;
        }
    }

    /// Adds `g` swings' worth of speed to rim spring `k`, its swing kept under `most`.
    fn rim_kick(&mut self, k: usize, g: f32, most: f32) {
        let n = Self::shape_of(k);
        let w = self.natural2(n).sqrt();
        let top = w * (most * most - self.rx[k] * self.rx[k]).max(0.0).sqrt();
        self.rv[k] = (self.rv[k] + g * w * self.ease(n)).clamp(-top, top);
        self.rim_live = true;
    }

    /// The liquid pushes the rim: `dv` holds a change of speed for each of `rim`'s shapes, then
    /// for flat (index [`Self::RIMS`]), swings a second. A push only ever adds up to
    /// [`Self::PUSH_TOP`] swings: past that it can still slow a shape, never drive it.
    pub fn push(&mut self, dv: &[f32; Self::RIMS + 1]) {
        let mut any = false;
        for k in 0..Self::RIMS {
            let d = dv[k];
            if !(d.abs() > 1e-4) {
                continue;
            }
            let n = Self::shape_of(k);
            if !self.awake && d.abs() < Self::REST * self.natural2(n).sqrt() {
                continue;
            }
            let w2 = self.natural2(n);
            let nv = self.rv[k] + d.clamp(-Self::MAX_PUSH, Self::MAX_PUSH);
            if self.rx[k] * self.rx[k] + nv * nv / w2 > Self::PUSH_TOP * Self::PUSH_TOP
                && nv.abs() > self.rv[k].abs()
            {
                continue;
            }
            self.rv[k] = nv;
            any = true;
        }
        let d = dv[Self::RIMS];
        if d.abs() > 1e-4 && (self.awake || d.abs() >= Self::REST * self.wd) {
            let nv = self.qv + d.clamp(-Self::MAX_PUSH, Self::MAX_PUSH);
            if !(self.q * self.q + nv * nv / self.natural2(2) > Self::PUSH_TOP * Self::PUSH_TOP
                && nv.abs() > self.qv.abs())
            {
                self.qv = nv;
                self.awake = true;
            }
        }
        if any {
            self.rim_live = true;
            self.awake = true;
        }
    }

    /// The liquid tugs the core: `dv` is a change of its speed, swings a second. As [`Self::push`].
    pub fn tug(&mut self, dv: f32) {
        if !(dv.abs() > 1e-4) {
            return;
        }
        if !self.awake && dv.abs() < Self::REST * self.wd {
            return;
        }
        let nv = self.v + dv.clamp(-Self::MAX_PUSH, Self::MAX_PUSH);
        if self.amp2(self.x, nv) > Self::PUSH_TOP * Self::PUSH_TOP && nv.abs() > self.v.abs() {
            return;
        }
        self.v = nv;
        self.awake = true;
    }

    /// The core's speed, swings a second, right after a snap kick (its way times its strength) on
    /// a core at `x` swings moving at `v`, ringing at `wd` radians a second: never a swing past
    /// `top`. The one place a kick is worked out; what foretells it (haptic taps) reads it here.
    pub fn after_kick(x: f32, v: f32, wd: f32, kick: f32, top: f32) -> f32 {
        let g = kick.clamp(-Self::MAX_GAIN, Self::MAX_GAIN);
        let most = top.clamp(1.0, Self::MAX_SWING);
        let v_top = wd * (most * most - x * x).max(0.0).sqrt();
        (v + g * wd).clamp(-v_top, v_top)
    }

    /// `x` as it is up to `knee`, then bending over to never pass `top` (either way).
    pub fn limit(x: f32, knee: f32, top: f32) -> f32 {
        let a = x.abs();
        if a <= knee {
            return x;
        }
        let r = top - knee;
        let y = knee + r * ((a - knee) / r).tanh();
        if x < 0.0 {
            -y
        } else {
            y
        }
    }
}
