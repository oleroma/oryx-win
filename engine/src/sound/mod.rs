//! swipely's sound (`Synth.kt`, `SynthMixer.kt`, `SoundBank.kt`): the struck notes ([`Voice`]), the
//! goo dot's wobble they bend with ([`WobbleFollower`]), the room ([`Reverb`]), the speaker's low cut
//! ([`LowCut`]), the mixer with its limiter ([`SynthMixer`]), and the goo's sounds and effects
//! ([`SoundBank`], [`fx`]). Bit for bit as swipely's Kotlin. Signals, parameters, triggers, curves and
//! instruments are numbers here, in the order of swipely's `IDS` lists ([`signal`], [`param`],
//! [`trigger`], [`curve`], [`instrument`]).
#![allow(
    clippy::excessive_precision,
    clippy::too_many_arguments,
    clippy::needless_range_loop,
    clippy::approx_constant,
    clippy::explicit_counter_loop,
    clippy::unnecessary_map_or
)]

mod goo_bank;
mod mixer;
mod room;
mod voice;
mod wobble;

pub use goo_bank::{curve, fill_patch, fx, param, signal, trigger, Effect, Sound, SoundBank};
pub use mixer::SynthMixer;
pub use room::{LowCut, Reverb};
pub use voice::Voice;
pub use wobble::WobbleFollower;

use crate::body::GelBody;
use crate::feedback::{event as ev, signal as sig};
use crate::jm;

const PI: f32 = std::f32::consts::PI;

#[inline]
fn at_least(x: f32, lo: f32) -> f32 {
    if x < lo {
        lo
    } else {
        x
    }
}
#[inline]
fn at_most(x: f32, hi: f32) -> f32 {
    if x > hi {
        hi
    } else {
        x
    }
}
#[inline]
fn pow2(cents_over_1200: f64) -> f32 {
    2.0f64.powf(cents_over_1200) as f32
}
#[inline]
fn tan(x: f32) -> f32 {
    (x as f64).tan() as f32
}

/// The sample rate, the longest block, and a click's level at full volume.
pub const SR: i32 = 48_000;
pub const MAX_BLOCK: usize = 256;
pub const VOICE_LEVEL: f32 = 0.3;

/// The instruments, by number (`Instruments.IDS`).
pub mod instrument {
    pub const RATCHET: i32 = 0;
    pub const SINE: i32 = 1;
    pub const TRIANGLE: i32 = 2;
    pub const SQUARE: i32 = 3;
    pub const SAW: i32 = 4;
    pub const NOISE: i32 = 5;
    pub const PLUCK: i32 = 6;
    pub const WOOD: i32 = 7;
    pub const BELL: i32 = 8;
    pub const GLASS: i32 = 9;
    pub const SOFT: i32 = 10;
    pub const N: i32 = 11;
    /// A wave's decay at Decay 50, ms.
    pub const WAVE_DECAY_MS: f32 = 90.0;

    /// The plain wave instrument `i` plays (1 sine .. 5 noise), 0 for partials.
    pub fn wave_of(i: i32) -> i32 {
        if (SINE..=NOISE).contains(&i) {
            i
        } else {
            0
        }
    }
}

struct Model {
    ratios: &'static [f32],
    levels: &'static [f32],
    decays_ms: &'static [f32],
    snap: f32,
    body_ratio: f32,
    body_ms: f32,
    min_attack_ms: f32,
}

const RATCHET_MODEL: Model = Model {
    ratios: &[1.0, 1.71, 2.53, 3.9],
    levels: &[1.0, 0.6, 0.4, 0.25],
    decays_ms: &[2.4, 1.7, 1.25, 0.9],
    snap: 1.0,
    body_ratio: 0.42,
    body_ms: 2.6,
    min_attack_ms: 0.0,
};
const PLUCK_MODEL: Model = Model {
    ratios: &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
    levels: &[1.0, 0.5, 0.33, 0.22, 0.15, 0.1],
    decays_ms: &[260.0, 170.0, 120.0, 90.0, 70.0, 55.0],
    snap: 0.25,
    body_ratio: 0.5,
    body_ms: 40.0,
    min_attack_ms: 0.0,
};
const WOOD_MODEL: Model = Model {
    ratios: &[1.0, 3.99, 9.2],
    levels: &[1.0, 0.32, 0.1],
    decays_ms: &[70.0, 18.0, 6.0],
    snap: 0.2,
    body_ratio: 0.5,
    body_ms: 25.0,
    min_attack_ms: 0.0,
};
const BELL_MODEL: Model = Model {
    ratios: &[0.5, 1.0, 1.19, 1.56, 2.0, 2.51, 3.01],
    levels: &[0.55, 1.0, 0.5, 0.4, 0.35, 0.25, 0.18],
    decays_ms: &[900.0, 650.0, 450.0, 350.0, 300.0, 200.0, 150.0],
    snap: 0.05,
    body_ratio: 0.25,
    body_ms: 60.0,
    min_attack_ms: 0.0,
};
const GLASS_MODEL: Model = Model {
    ratios: &[1.0, 2.76, 5.4, 8.93],
    levels: &[1.0, 0.4, 0.22, 0.1],
    decays_ms: &[600.0, 260.0, 130.0, 70.0],
    snap: 0.08,
    body_ratio: 0.5,
    body_ms: 20.0,
    min_attack_ms: 0.0,
};
const SOFT_MODEL: Model = Model {
    ratios: &[1.0, 2.0, 3.0],
    levels: &[1.0, 0.1, 0.03],
    decays_ms: &[280.0, 150.0, 90.0],
    snap: 0.0,
    body_ratio: 0.5,
    body_ms: 60.0,
    min_attack_ms: 6.0,
};
const WAVE_MODEL: Model = Model {
    ratios: &[],
    levels: &[],
    decays_ms: &[],
    snap: 0.0,
    body_ratio: 0.5,
    body_ms: 60.0,
    min_attack_ms: 0.0,
};

/// Instrument `i`'s model (out of range: the Ratchet's).
fn model(i: i32) -> &'static Model {
    use instrument::*;
    if !(0..N).contains(&i) {
        return &RATCHET_MODEL;
    }
    if wave_of(i) > 0 {
        return &WAVE_MODEL;
    }
    match i {
        PLUCK => &PLUCK_MODEL,
        WOOD => &WOOD_MODEL,
        BELL => &BELL_MODEL,
        GLASS => &GLASS_MODEL,
        SOFT => &SOFT_MODEL,
        _ => &RATCHET_MODEL,
    }
}

/// The time constant, ms, of instrument `i`'s main tone at ring `ring` (0..100), before a patch's
/// `ring_k`: what [`Voice::start`] gives its first partial (or its wave).
pub fn main_decay_ms(i: i32, ring: i32) -> f32 {
    let r = ring.clamp(0, 100);
    let m = model(i);
    if i == instrument::RATCHET || !(0..instrument::N).contains(&i) {
        let k = 0.2 * 15.0f64.powf(r.min(50) as f64 / 50.0) as f32;
        let tone = at_least((r - 50) as f32 / 50.0, 0.0);
        return RATCHET_MODEL.decays_ms[0] * k * (1.0 + 50.0 * tone);
    }
    let k = 2.0f64.powf((r - 50) as f64 / 25.0) as f32;
    match m.decays_ms.first() {
        Some(d) => d * k,
        None => instrument::WAVE_DECAY_MS * k,
    }
}

/// One struck note (swipely's `Patch`): levels 0..1, times ms, pan -1..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    pub instrument: i32,
    pub hz: f32,
    pub level: f32,
    pub pan: f32,
    pub sharp: f32,
    pub ring: i32,
    pub body: f32,
    pub delay_ms: f32,
    pub vary: f32,
    pub seed: i32,
    pub attack_ms: f32,
    pub hold: f32,
    pub release_ms: f32,
    pub glide_from_hz: f32,
    pub glide_ms: f32,
    pub wob_depth: f32,
    pub wob_hz: f32,
    pub wob_settle_ms: f32,
    pub wob_overshoot: f32,
    pub wob_squash: f32,
    pub wob_ring_ms: f32,
    pub wob_alone: bool,
    pub reverb: f32,
    pub ring_k: f32,
    pub body_k: f32,
    pub source: i32,
    pub kick: f32,
    pub size: f32,
    pub place: f32,
    pub viscosity: f32,
    pub settle_ms: f32,
    pub liquid_hold: f32,
}

impl Patch {
    pub const NONE: i32 = -2;
    pub const CLICK: i32 = -1;
}

impl Default for Patch {
    fn default() -> Self {
        Self {
            instrument: 0,
            hz: 1000.0,
            level: 0.5,
            pan: 0.0,
            sharp: 0.65,
            ring: 13,
            body: 0.35,
            delay_ms: 0.0,
            vary: 0.0,
            seed: 1,
            attack_ms: 0.0,
            hold: 0.0,
            release_ms: 150.0,
            glide_from_hz: 0.0,
            glide_ms: 0.0,
            wob_depth: 0.0,
            wob_hz: 5.0,
            wob_settle_ms: 160.0,
            wob_overshoot: 0.0,
            wob_squash: 0.0,
            wob_ring_ms: 0.0,
            wob_alone: false,
            reverb: 0.0,
            ring_k: 1.0,
            body_k: 1.0,
            source: Patch::NONE,
            kick: 1.0,
            size: 0.0,
            place: 0.0,
            viscosity: fx::WATER_VISCOSITY,
            settle_ms: fx::DEFAULT_SETTLE_MS,
            liquid_hold: 0.0,
        }
    }
}

/// A [`Patch`] rendered alone, offline (swipely's `VoiceRender`).
pub mod offline {
    use super::*;

    /// `p` alone, mono, `ms` long, unnormalised.
    pub fn render(p: &Patch, ms: f32) -> Vec<f32> {
        let mut v = Voice::default();
        v.start(p, 0);
        let mut wobble = WobbleFollower::new(MAX_BLOCK as f32 / SR as f32);
        let wobbles = v.wobbles();
        if wobbles {
            wobble.alone(p.wob_hz, p.wob_settle_ms);
        }
        let n = 1.max((ms * SR as f32 / 1000.0) as i32) as usize;
        let mut out = vec![0.0f32; n];
        let mut l = [0.0f32; MAX_BLOCK];
        let mut r = [0.0f32; MAX_BLOCK];
        let mut s = [0.0f32; MAX_BLOCK];
        let mut at = 0;
        while at < n {
            let k = MAX_BLOCK.min(n - at);
            l.fill(0.0);
            r.fill(0.0);
            wobble.shape();
            if v.active {
                v.render(
                    &mut l,
                    &mut r,
                    &mut s,
                    0,
                    k,
                    if wobbles { Some(&wobble) } else { None },
                );
            }
            wobble.advance();
            for i in 0..k {
                out[at + i] = (l[i] + r[i]) * 0.7071;
            }
            at += k;
        }
        out
    }

    /// How long `p` rings, ms, unheld.
    pub fn length_ms(p: &Patch) -> f32 {
        let mut v = Voice::default();
        v.start(p, 0);
        v.length_ms()
    }
}
