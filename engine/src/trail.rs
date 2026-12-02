//! The goo accent's motion along a row of items: where it is drawn, as a fractional item index.
//!
//! Port of swipely `menu/GooTrail.kt` (all but the `BodyDrive` it holds for the liquid, which is
//! the app's to feed: see `drive.rs`). Same `f32` state and the
//! same order of operations, so a scene gives swipely's numbers (`engine/spec/trail`).

// `!(a > b)` is kept as swipely writes it: true for NaN, which `a <= b` is not.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::body::GelBody;
use crate::physics::GooPhysics;
use crate::taps::BounceTaps;

/// Kotlin's `exp`, `cos` and `sin` on a `Float` go through `double`; so do these.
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

/// The goo accent's motion along a row of items (swipely's goo dot): its head runs quickly to the
/// hovered item and its tail follows more slowly; drawn as two melting blobs, the accent stretches
/// from one item to the next and snaps together there. `size` grows it in when something is
/// hovered and shrinks it away when nothing is.
///
/// Where the head is going is the frame its gel [`body`](GooTrail::body) swings in: each snap kicks
/// the body, which carries the head past the item and back and flattens it on landing.
#[derive(Clone, Debug)]
pub struct GooTrail {
    pos: f32,
    tail: f32,
    size: f32,
    time: i64,
    moving: bool,
    target: i32,
    snapped: bool,
    way: f32,
    offset: f32,
    bounce: f32,
    squash: f32,
    rim3x: f32,
    rim3y: f32,
    rim4x: f32,
    rim4y: f32,
    pushed: [f32; GelBody::RIMS + 1],
    /// Its gel body: kicked by each snap, it keeps its momentum from one snap to the next.
    pub body: GelBody,
    head_before: f32,
    step_ms: f32,
    jumped: bool,
    finger_speed: f32,
}

impl Default for GooTrail {
    fn default() -> Self {
        Self {
            pos: 0.0,
            tail: 0.0,
            size: 0.0,
            time: 0,
            moving: false,
            target: -1,
            snapped: false,
            way: 0.0,
            offset: 0.0,
            bounce: 1.0,
            squash: 0.0,
            rim3x: 0.0,
            rim3y: 0.0,
            rim4x: 0.0,
            rim4y: 0.0,
            pushed: [0.0; GelBody::RIMS + 1],
            body: GelBody::new(),
            head_before: 0.0,
            step_ms: 0.0,
            jumped: false,
            finger_speed: f32::NAN,
        }
    }
}

impl GooTrail {
    /// Time constants, ms: the head is nearly there in three frames.
    pub const HEAD_MS: f32 = 16.0;
    pub const TAIL_MS: f32 = 42.0;
    pub const SIZE_MS: f32 = 22.0;
    const FRAME_MS: f32 = 8.3;
    /// A frame older than this, ms, no longer says what the body does or how fast the finger moves (`cue`).
    pub const CUE_FRAME_MS: i64 = 100;
    /// The longest frame the accent steps over at once, ms: a stall doesn't jump it.
    pub const MAX_STEP_MS: f32 = 50.0;
    /// How far full Elasticity throws the head past the item at one swing, in items, and how much
    /// one swing of the rim flattens it at full Softness.
    pub const OVERSHOOT: f32 = 0.35;
    pub const FLATTEN: f32 = 0.35;
    /// The head's overshoot is as the body has it up to `OFFSET_KNEE` items, never past `OFFSET_TOP`.
    pub const OFFSET_KNEE: f32 = 0.4;
    pub const OFFSET_TOP: f32 = 0.6;
    /// The rim's swing as it is up to `FLAT_KNEE`, never past `FLAT_TOP`.
    pub const FLAT_KNEE: f32 = 1.0;
    pub const FLAT_TOP: f32 = 1.5;
    /// The rim's lobes and its breathing as they are up to `RIM_KNEE` swings, never past `RIM_TOP`.
    pub const RIM_KNEE: f32 = 0.7;
    pub const RIM_TOP: f32 = 1.0;
    /// The most the lobes bend the rim by, of its radius, all told.
    pub const RIM_MOST: f32 = 0.37;
    /// How fast the liquid's flow tugs the core, and its motion at the wall drives the rim, a second.
    pub const TUG_RATE: f32 = 6.0;
    pub const RIM_RATE: f32 = 10.0;

    pub fn new() -> Self {
        Self::default()
    }

    /// Where the head is drawn: on its way, plus its overshoot.
    pub fn head(&self) -> f32 {
        self.pos + self.offset
    }
    pub fn tail(&self) -> f32 {
        self.tail
    }
    pub fn size(&self) -> f32 {
        self.size
    }
    /// Its size, per its own (breathing).
    pub fn bounce(&self) -> f32 {
        self.bounce
    }
    /// Its squash along its path (0 round, more stretched, less flattened).
    pub fn squash(&self) -> f32 {
        self.squash
    }
    /// Its rim's lobes as shares of its radius: three along its path and a quarter of a lobe round, and four.
    pub fn rim3x(&self) -> f32 {
        self.rim3x
    }
    pub fn rim3y(&self) -> f32 {
        self.rim3y
    }
    pub fn rim4x(&self) -> f32 {
        self.rim4x
    }
    pub fn rim4y(&self) -> f32 {
        self.rim4y
    }
    pub fn rimmed(&self) -> bool {
        self.rim3x != 0.0 || self.rim3y != 0.0 || self.rim4x != 0.0 || self.rim4y != 0.0
    }
    /// How much smaller its radius is drawn so its lobes keep its area.
    pub fn rim_size(&self) -> f32 {
        1.0 / (1.0
            + 0.5
                * (self.rim3x * self.rim3x
                    + self.rim3y * self.rim3y
                    + self.rim4x * self.rim4x
                    + self.rim4y * self.rim4y))
            .sqrt()
    }
    /// Which way along the row it last moved: -1 back, 1 on, 0 not yet.
    pub fn direction(&self) -> f32 {
        self.way
    }
    /// Where the head was before the last step, and how long that step was, ms.
    pub fn head_before(&self) -> f32 {
        self.head_before
    }
    pub fn step_ms(&self) -> f32 {
        self.step_ms
    }
    /// How fast the finger moved along the row at the last step, items a second (NaN unknown).
    pub fn finger_speed(&self) -> f32 {
        self.finger_speed
    }

    fn no_rim(&mut self) {
        self.rim3x = 0.0;
        self.rim3y = 0.0;
        self.rim4x = 0.0;
        self.rim4y = 0.0;
    }

    /// The liquid inside pushes the body back over `dt_s` seconds: `flow_along` is how fast it flows
    /// along the dot's path next to the dot, radii a second (`per_item` radii to an item); `push` how
    /// it moves at the wall, shape by shape, in screen axes, the path at `angle` (`None`: not known).
    #[allow(clippy::too_many_arguments)]
    pub fn liquid_push(
        &mut self,
        physics: &GooPhysics,
        flow_along: f32,
        per_item: f32,
        push: Option<&[f32; 6]>,
        angle: f32,
        dt_s: f32,
        lobes: i32,
    ) {
        let l = physics.liquid_rim;
        if l <= 0.0 || !self.snapped || !(dt_s > 0.0) {
            return;
        }
        let dt = dt_s.min(0.05);
        if physics.overshoot > 0.0 && per_item > 0.05 && flow_along.is_finite() {
            self.body.tug(
                l * Self::TUG_RATE * dt * flow_along
                    / (Self::OVERSHOOT * physics.overshoot * per_item),
            );
        }
        let Some(push) = push else { return };
        if physics.squash <= 0.0 {
            return;
        }
        let k = l * physics.skin_yield() * 1f32.min(Self::RIM_RATE * dt);
        self.pushed = [0.0; GelBody::RIMS + 1];
        let gain = physics.squash * physics.rim;
        if gain > 0.02 {
            if lobes >= 3 {
                let c = cos(3.0 * angle);
                let s = sin(3.0 * angle);
                self.pushed[GelBody::RIM3] = k * (push[0] * c + push[1] * s)
                    / (gain * crate::tune::get(crate::tune::K::RIM3_K));
                self.pushed[GelBody::RIM3 + 1] = k * (-push[0] * s + push[1] * c)
                    / (gain * crate::tune::get(crate::tune::K::RIM3_K));
            }
            if lobes >= 4 {
                let c = cos(4.0 * angle);
                let s = sin(4.0 * angle);
                self.pushed[GelBody::RIM4] = k * (push[2] * c + push[3] * s)
                    / (gain * crate::tune::get(crate::tune::K::RIM4_K));
                self.pushed[GelBody::RIM4 + 1] = k * (-push[2] * s + push[3] * c)
                    / (gain * crate::tune::get(crate::tune::K::RIM4_K));
            }
        }
        let breath = physics.squash * physics.breath;
        if breath > 0.02 {
            self.pushed[GelBody::BREATH] =
                k * push[4] / (breath * crate::tune::get(crate::tune::K::BREATH_K));
        }
        // Drawn out along its path is flat the other way.
        if physics.squash > 0.02 {
            self.pushed[GelBody::RIMS] = -k * push[5] / (Self::FLATTEN * physics.squash);
        }
        for q in self.pushed.iter_mut() {
            if !q.is_finite() {
                *q = 0.0;
            }
        }
        let pushed = self.pushed;
        self.body.push(&pushed);
    }

    /// A tick is about to play for item `to` (-1: none), at `now`, ms: tells the haptics (`taps`)
    /// what the next [`step`](Self::step) does to the body, the snap it makes of it and how hard, by
    /// the finger's speed as the last frame had it. Without `physics` there is no body, and no taps.
    pub fn cue(&self, to: i32, physics: Option<&GooPhysics>, now: i64, taps: &mut BounceTaps) {
        let Some(physics) = physics else {
            taps.clear();
            return;
        };
        let snap = to >= 0 && self.target >= 0 && to != self.target && self.size > 0.5;
        let recent = (0..=Self::CUE_FRAME_MS).contains(&now.wrapping_sub(self.time));
        let kick = if snap {
            (if to > self.target { 1.0 } else { -1.0 })
                * physics.throw_gain(if recent { self.finger_speed } else { f32::NAN })
        } else {
            0.0
        };
        let ringing = self.body.awake() && recent;
        taps.cue(
            now,
            if ringing { self.body.swing() } else { 0.0 },
            if ringing { self.body.swing_vel() } else { 0.0 },
            physics.hz,
            physics.settle_ms,
            kick,
            physics.carry,
            physics.build_top,
        );
    }

    /// Forgets the motion: the next step puts the accent straight where it belongs.
    pub fn reset(&mut self) {
        self.finger_speed = f32::NAN;
        self.time = 0;
        self.size = 0.0;
        self.moving = false;
        self.target = -1;
        self.snapped = false;
        self.offset = 0.0;
        self.bounce = 1.0;
        self.squash = 0.0;
        self.no_rim();
        self.body.reset();
        self.head_before = self.head();
        self.step_ms = 0.0;
    }

    /// Moves toward item `to` (-1: none) for the frame at `now`, ms, its body ringing with `physics`
    /// (`None`: none) as it snaps to the next item, kicked harder the faster the finger moves along
    /// the row (`finger_items`, items a second; NaN unknown). `rim_lobes` is the animation
    /// quality's most lobes (swipely `AnimQuality.rimLobes`). True while it still moves.
    pub fn step(
        &mut self,
        to: i32,
        now: i64,
        physics: Option<&GooPhysics>,
        finger_items: f32,
        rim_lobes: i32,
    ) -> bool {
        let before = self.head();
        self.jumped = false;
        self.finger_speed = finger_items;
        let moved = self.step_to(to, now);
        let mut snap = false;
        if to >= 0 && to != self.target {
            if self.target >= 0 && self.size > 0.5 {
                snap = true;
                self.snapped = true;
                self.way = if to > self.target { 1.0 } else { -1.0 };
            }
            self.target = to;
        }
        self.offset = 0.0;
        self.bounce = 1.0;
        self.squash = 0.0;
        self.no_rim();
        let Some(physics) = physics else {
            self.body.reset();
            self.head_before = if self.jumped { self.head() } else { before };
            return moved;
        };
        self.body.configure(physics.hz, physics.settle_ms);
        self.body
            .rim_springs(physics.tension, physics.mode_damp, physics.skin_tension);
        self.body.advance_to(now);
        let breathes = physics.breath > 0.0 && physics.squash > 0.0;
        if snap {
            self.body.kick(
                self.way,
                physics.throw_gain(finger_items),
                physics.carry,
                physics.build_top,
                physics.lobes(rim_lobes),
                breathes,
            );
        }
        if to < 0 || !self.snapped {
            self.head_before = if self.jumped { self.head() } else { before };
            return moved;
        }
        // Its rim's lobes and its size, as Softness and Rim wobble show them.
        let lobes = physics.squash * physics.rim;
        if lobes > 0.0 {
            let r = &self.body.rim;
            let lim = |x: f32| GelBody::limit(x, Self::RIM_KNEE, Self::RIM_TOP);
            self.rim3x = lobes * crate::tune::get(crate::tune::K::RIM3_K) * lim(r[GelBody::RIM3]);
            self.rim3y =
                lobes * crate::tune::get(crate::tune::K::RIM3_K) * lim(r[GelBody::RIM3 + 1]);
            self.rim4x = lobes * crate::tune::get(crate::tune::K::RIM4_K) * lim(r[GelBody::RIM4]);
            self.rim4y =
                lobes * crate::tune::get(crate::tune::K::RIM4_K) * lim(r[GelBody::RIM4 + 1]);
        }
        if breathes {
            self.bounce = 1.0
                + physics.squash
                    * physics.breath
                    * crate::tune::get(crate::tune::K::BREATH_K)
                    * GelBody::limit(
                        self.body.rim[GelBody::BREATH],
                        Self::RIM_KNEE,
                        Self::RIM_TOP,
                    );
        }
        // Thrown past the item and back; never so far it reads as the next item.
        self.offset = GelBody::limit(
            physics.overshoot * Self::OVERSHOOT * self.body.swing(),
            Self::OFFSET_KNEE,
            Self::OFFSET_TOP,
        );
        // Drawn out along its path while the tail lags, flattened as it lands.
        self.squash = physics.squash
            * (((self.pos - self.tail).abs() * 0.8).min(0.7)
                - Self::FLATTEN
                    * GelBody::limit(self.body.flat(), Self::FLAT_KNEE, Self::FLAT_TOP));
        self.head_before = if self.jumped { self.head() } else { before };
        moved || self.body.awake()
    }

    fn step_to(&mut self, to: i32, now: i64) -> bool {
        if self.time == 0 {
            if to >= 0 {
                self.pos = to as f32;
                self.tail = self.pos;
            }
            self.size = if to >= 0 { 1.0 } else { 0.0 };
            self.time = now;
            self.moving = false;
            self.jumped = true;
            self.step_ms = 0.0;
            return false;
        }
        // After a rest the first step is one frame's, not the whole pause's.
        let mut dt = ((now - self.time) as f32).clamp(0.0, Self::MAX_STEP_MS);
        if !self.moving {
            dt = dt.min(Self::FRAME_MS);
        }
        self.time = now;
        self.step_ms = dt;
        if to >= 0 {
            // From nothing it grows in where it is going.
            if self.size < 0.05 {
                self.pos = to as f32;
                self.tail = self.pos;
                self.jumped = true;
            }
            let t = to as f32;
            self.pos = approach(self.pos, t, dt, Self::HEAD_MS);
            self.tail = approach(self.tail, t, dt, Self::TAIL_MS);
            self.size = approach(self.size, 1.0, dt, Self::SIZE_MS);
            self.moving =
                (self.pos - t).abs() > 0.002 || (self.tail - t).abs() > 0.002 || self.size < 0.998;
        } else {
            self.size = approach(self.size, 0.0, dt, Self::SIZE_MS);
            self.moving = self.size > 0.002;
        }
        if !self.moving {
            if to >= 0 {
                self.pos = to as f32;
                self.tail = self.pos;
                self.size = 1.0;
            } else {
                self.size = 0.0;
            }
        }
        self.moving
    }

    /// Radius of the tail's blob for a head of radius `r`: none once it caught up.
    pub fn tail_r(&self, r: f32) -> f32 {
        r * 1f32.min((self.head() - self.tail).abs() * 1.5) * 0.9
    }

    /// `xs`' value at fractional index `f` of `n`, straight between its neighbours.
    pub fn at(xs: &[f32], n: usize, f: f32) -> f32 {
        if n == 0 {
            return 0.0;
        }
        let i0 = (f.floor() as i32).clamp(0, n as i32 - 1) as usize;
        let i1 = (i0 + 1).min(n - 1);
        let t = (f - i0 as f32).clamp(0.0, 1.0);
        xs[i0] + (xs[i1] - xs[i0]) * t
    }
}

fn approach(v: f32, to: f32, dt: f32, tau: f32) -> f32 {
    to + (v - to) * exp(-dt / tau)
}
