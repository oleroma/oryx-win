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
mod speaker;
mod voice;
mod wobble;

pub use goo_bank::{
    curve, fill_patch, fx, param, signal, Effect, Sound, SoundBank, State, Trigger,
};
pub(crate) use mixer::Edge;
pub use mixer::{Play, SynthMixer};
pub use room::{LowCut, Reverb};
pub use speaker::{Output, SpeakerCut};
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

/// The instruments (`Instruments.IDS`' order).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Instrument {
    #[default]
    Ratchet,
    Sine,
    Triangle,
    Square,
    Saw,
    Noise,
    Pluck,
    Wood,
    Bell,
    Glass,
    Soft,
    /// Built from the ground up: its partials from a [`Tone`].
    Built,
}

/// The plain waves an instrument can be, beside partials.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wave {
    Sine,
    Triangle,
    Square,
    Saw,
    Noise,
}

impl Instrument {
    pub const ALL: [Instrument; 12] = [
        Instrument::Ratchet,
        Instrument::Sine,
        Instrument::Triangle,
        Instrument::Square,
        Instrument::Saw,
        Instrument::Noise,
        Instrument::Pluck,
        Instrument::Wood,
        Instrument::Bell,
        Instrument::Glass,
        Instrument::Soft,
        Instrument::Built,
    ];
    /// A wave's decay at Decay 50, ms.
    pub const WAVE_DECAY_MS: f32 = 90.0;

    /// The instrument numbered `id`, as swipely stores it; any other number is the ratchet.
    pub fn of(id: i32) -> Instrument {
        Self::ALL
            .get(usize::try_from(id).unwrap_or(usize::MAX))
            .copied()
            .unwrap_or_default()
    }

    /// Its number, as swipely stores it.
    pub fn id(self) -> i32 {
        self as i32
    }

    /// The plain wave it plays, `None` for partials.
    pub fn wave(self) -> Option<Wave> {
        match self {
            Instrument::Sine => Some(Wave::Sine),
            Instrument::Triangle => Some(Wave::Triangle),
            Instrument::Square => Some(Wave::Square),
            Instrument::Saw => Some(Wave::Saw),
            Instrument::Noise => Some(Wave::Noise),
            _ => None,
        }
    }
}

struct Model<'a> {
    ratios: &'a [f32],
    levels: &'a [f32],
    decays_ms: &'a [f32],
    snap: f32,
    body_ratio: f32,
    body_ms: f32,
    min_attack_ms: f32,
}

const RATCHET_MODEL: Model<'static> = Model {
    ratios: &[1.0, 1.71, 2.53, 3.9],
    levels: &[1.0, 0.6, 0.4, 0.25],
    decays_ms: &[2.4, 1.7, 1.25, 0.9],
    snap: 1.0,
    body_ratio: 0.42,
    body_ms: 2.6,
    min_attack_ms: 0.0,
};
const PLUCK_MODEL: Model<'static> = Model {
    ratios: &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
    levels: &[1.0, 0.5, 0.33, 0.22, 0.15, 0.1],
    decays_ms: &[260.0, 170.0, 120.0, 90.0, 70.0, 55.0],
    snap: 0.25,
    body_ratio: 0.5,
    body_ms: 40.0,
    min_attack_ms: 0.0,
};
const WOOD_MODEL: Model<'static> = Model {
    ratios: &[1.0, 3.99, 9.2],
    levels: &[1.0, 0.32, 0.1],
    decays_ms: &[70.0, 18.0, 6.0],
    snap: 0.2,
    body_ratio: 0.5,
    body_ms: 25.0,
    min_attack_ms: 0.0,
};
const BELL_MODEL: Model<'static> = Model {
    ratios: &[0.5, 1.0, 1.19, 1.56, 2.0, 2.51, 3.01],
    levels: &[0.55, 1.0, 0.5, 0.4, 0.35, 0.25, 0.18],
    decays_ms: &[900.0, 650.0, 450.0, 350.0, 300.0, 200.0, 150.0],
    snap: 0.05,
    body_ratio: 0.25,
    body_ms: 60.0,
    min_attack_ms: 0.0,
};
const GLASS_MODEL: Model<'static> = Model {
    ratios: &[1.0, 2.76, 5.4, 8.93],
    levels: &[1.0, 0.4, 0.22, 0.1],
    decays_ms: &[600.0, 260.0, 130.0, 70.0],
    snap: 0.08,
    body_ratio: 0.5,
    body_ms: 20.0,
    min_attack_ms: 0.0,
};
const SOFT_MODEL: Model<'static> = Model {
    ratios: &[1.0, 2.0, 3.0],
    levels: &[1.0, 0.1, 0.03],
    decays_ms: &[280.0, 150.0, 90.0],
    snap: 0.0,
    body_ratio: 0.5,
    body_ms: 60.0,
    min_attack_ms: 6.0,
};
const WAVE_MODEL: Model<'static> = Model {
    ratios: &[],
    levels: &[],
    decays_ms: &[],
    snap: 0.0,
    body_ratio: 0.5,
    body_ms: 60.0,
    min_attack_ms: 0.0,
};

/// A built sound's model before its [`Tone`] fills it in: what stands for it where only the
/// instrument is known (its main decay).
const BUILT_MODEL: Model<'static> = Model {
    ratios: &[1.0],
    levels: &[1.0],
    decays_ms: &[Tone::DECAY_MS],
    snap: 0.0,
    body_ratio: Tone::BODY_RATIO,
    body_ms: Tone::BODY_MS,
    min_attack_ms: 0.0,
};

/// A sound built from the ground up ([`Instrument::Built`]): a tone of up to [`MOST`](Self::MOST)
/// partials and a noise strike, every number 0..1 but `partials`. Harmonic `n` (1 the note) is at
/// `n·√(1 + B(n²−1))` times the note, B = 0.3·`stretch`² (0: in tune, a string; 1: a bar or glass),
/// `n^−(2.5 − 2.3·tilt)` loud (0: a near-pure tone, 0.65 a saw's 1/n, 1: nearly flat), its even
/// ones `1 − hollow` as loud (1: odd only, a square's or a clarinet's), and dies `n^(2·damping)`
/// times as fast as the note (a pluck's or a piano's high overtones going first). `noise`: the
/// strike's burst of noise, as loud as the metal click's at 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    pub partials: i32,
    pub tilt: f32,
    pub hollow: f32,
    pub stretch: f32,
    pub damping: f32,
    pub noise: f32,
}

impl Default for Tone {
    fn default() -> Self {
        Self {
            partials: 1,
            tilt: 0.0,
            hollow: 0.0,
            stretch: 0.0,
            damping: 0.0,
            noise: 0.0,
        }
    }
}

/// A [`Tone`]'s partials, worked out: its model's numbers.
pub(crate) struct Built {
    n: usize,
    ratios: [f32; Tone::MOST],
    levels: [f32; Tone::MOST],
    decays_ms: [f32; Tone::MOST],
    snap: f32,
}

impl Tone {
    /// The most partials: with the body, all a voice has room for on any output.
    pub const MOST: usize = 8;
    /// The note's own decay at Decay 50, ms.
    pub const DECAY_MS: f32 = 200.0;
    pub const BODY_RATIO: f32 = 0.5;
    pub const BODY_MS: f32 = 40.0;

    pub(crate) fn built(&self) -> Built {
        let count = self.partials.clamp(1, Self::MOST as i32) as usize;
        let tilt = jm::coerce(self.tilt, 0.0, 1.0);
        let hollow = jm::coerce(self.hollow, 0.0, 1.0);
        let stretch = jm::coerce(self.stretch, 0.0, 1.0);
        let damping = jm::coerce(self.damping, 0.0, 1.0);
        let b = 0.3 * stretch * stretch;
        let slope = 2.5 - 2.3 * tilt;
        let mut out = Built {
            n: 0,
            ratios: [0.0; Self::MOST],
            levels: [0.0; Self::MOST],
            decays_ms: [0.0; Self::MOST],
            snap: jm::coerce(self.noise, 0.0, 1.0),
        };
        for h in 1..=count {
            let n = h as f64;
            let mut level = n.powf(-(slope as f64)) as f32;
            if h % 2 == 0 {
                level *= 1.0 - hollow;
            }
            if level <= 0.0 {
                continue;
            }
            let k = out.n;
            out.ratios[k] = (n * (1.0 + b as f64 * (n * n - 1.0)).sqrt()) as f32;
            out.levels[k] = level;
            out.decays_ms[k] = (Self::DECAY_MS as f64 * n.powf(-((2.0 * damping) as f64))) as f32;
            out.n += 1;
        }
        out
    }
}

impl Built {
    fn model(&self) -> Model<'_> {
        Model {
            ratios: &self.ratios[..self.n],
            levels: &self.levels[..self.n],
            decays_ms: &self.decays_ms[..self.n],
            snap: self.snap,
            body_ratio: Tone::BODY_RATIO,
            body_ms: Tone::BODY_MS,
            min_attack_ms: 0.0,
        }
    }
}

/// Instrument `i`'s model.
fn model(i: Instrument) -> &'static Model<'static> {
    match i {
        Instrument::Ratchet => &RATCHET_MODEL,
        Instrument::Sine
        | Instrument::Triangle
        | Instrument::Square
        | Instrument::Saw
        | Instrument::Noise => &WAVE_MODEL,
        Instrument::Pluck => &PLUCK_MODEL,
        Instrument::Wood => &WOOD_MODEL,
        Instrument::Bell => &BELL_MODEL,
        Instrument::Glass => &GLASS_MODEL,
        Instrument::Soft => &SOFT_MODEL,
        Instrument::Built => &BUILT_MODEL,
    }
}

/// The time constant, ms, of instrument `i`'s main tone at ring `ring` (0..100), before a patch's
/// `ring_k`: what [`Voice::start`] gives its first partial (or its wave).
pub fn main_decay_ms(i: Instrument, ring: i32) -> f32 {
    let r = ring.clamp(0, 100);
    let m = model(i);
    if i == Instrument::Ratchet {
        let k = 0.2 * 15.0f64.powf(r.min(50) as f64 / 50.0) as f32;
        let tone = at_least((r - 50) as f32 / 50.0, 0.0);
        return RATCHET_MODEL.decays_ms[0] * k * (1.0 + 50.0 * tone);
    }
    let k = 2.0f64.powf((r - 50) as f64 / 25.0) as f32;
    match m.decays_ms.first() {
        Some(d) => d * k,
        None => Instrument::WAVE_DECAY_MS * k,
    }
}

/// One struck note (swipely's `Patch`): levels 0..1, times ms, pan -1..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    pub instrument: Instrument,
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
    /// What a built sound is made of ([`Instrument::Built`]); nothing for the others.
    pub tone: Tone,
}

impl Patch {
    pub const NONE: i32 = -2;
    pub const CLICK: i32 = -1;
}

impl Default for Patch {
    fn default() -> Self {
        Self {
            instrument: Instrument::Ratchet,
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
            tone: Tone::default(),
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
