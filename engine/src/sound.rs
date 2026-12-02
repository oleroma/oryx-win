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

/// The goo dot's wobble as the sound has it (swipely's `WobbleFollower`).
#[derive(Clone, Debug)]
pub struct WobbleFollower {
    block_s: f32,
    pub s: f32,
    pub c: f32,
    pub core: f32,
    pub core_c: f32,
    pub ring_w: f32,
    pub core_w: f32,
    pub settle_s: f32,
    pub bend: f32,
    pub vib: f32,
    pub trem: f32,
    step_core: f32,
    step_rim: f32,
    step_settle: f32,
    e: f32,
    co: f32,
    si: f32,
    rco: f32,
    rsi: f32,
}

impl WobbleFollower {
    const DRIFT: f32 = 0.04;

    pub fn new(block_s: f32) -> Self {
        Self {
            block_s,
            s: 0.0,
            c: 0.0,
            core: 0.0,
            core_c: 0.0,
            ring_w: 2.0 * PI * 5.0,
            core_w: 2.0 * PI * 5.0,
            settle_s: 0.16,
            bend: 0.0,
            vib: 0.0,
            trem: 0.0,
            step_core: 0.0,
            step_rim: 0.0,
            step_settle: 0.0,
            e: 1.0,
            co: 1.0,
            si: 0.0,
            rco: 1.0,
            rsi: 0.0,
        }
    }

    fn ring(&mut self, core_hz: f32, rim_hz: f32, settle_ms: f32) {
        self.core_w = 2.0 * PI * jm::coerce(core_hz, 0.2, 60.0);
        self.ring_w = 2.0 * PI * jm::coerce(rim_hz, 0.2, 200.0);
        self.settle_s = jm::coerce(settle_ms, 5.0, 10_000.0) / 1000.0;
    }

    /// One plain snap of a body ringing at `hz`, settling over `settle_ms`, with no dot on screen.
    pub fn alone(&mut self, hz: f32, settle_ms: f32) {
        self.ring(hz, hz, settle_ms);
        let v = GelBody::after_kick(
            self.core,
            self.core_c * self.core_w - self.core / self.settle_s,
            self.core_w,
            1.0,
            GelBody::MAX_SWING,
        );
        let rim_v = self.c * self.ring_w - self.s / self.settle_s + self.ring_w;
        self.adopt(self.core, v, hz, self.s, rim_v, hz, settle_ms, 0.0, true);
    }

    /// The dot's body as of `age_s` seconds ago.
    pub fn adopt(
        &mut self,
        core_x: f32,
        core_v: f32,
        core_hz: f32,
        rim_x: f32,
        rim_v: f32,
        rim_hz: f32,
        settle_ms: f32,
        age_s: f32,
        kicked: bool,
    ) {
        self.ring(core_hz, rim_hz, settle_ms);
        let t = jm::coerce(age_s, 0.0, 0.1);
        let d = jm::exp(-t / self.settle_s);
        let q = (core_v + core_x / self.settle_s) / self.core_w;
        let mut cw = jm::cos(self.core_w * t);
        let mut sw = jm::sin(self.core_w * t);
        let nx = d * (core_x * cw + q * sw);
        let nq = d * (q * cw - core_x * sw);
        let rq = (rim_v + rim_x / self.settle_s) / self.ring_w;
        cw = jm::cos(self.ring_w * t);
        sw = jm::sin(self.ring_w * t);
        let ns = d * (rim_x * cw + rq * sw);
        let nc = d * (rq * cw - rim_x * sw);
        if !kicked
            && (nx - self.core).abs()
                + (nq - self.core_c).abs()
                + (ns - self.s).abs()
                + (nc - self.c).abs()
                < Self::DRIFT
        {
            return;
        }
        self.core = nx;
        self.core_c = nq;
        self.s = ns;
        self.c = nc;
    }

    pub fn shape(&mut self) {
        self.bend = self.core;
        self.trem = self.s;
        self.vib = self.c;
    }

    pub fn advance(&mut self) {
        if self.s == 0.0 && self.c == 0.0 && self.core == 0.0 && self.core_c == 0.0 {
            return;
        }
        if self.step_core != self.core_w
            || self.step_rim != self.ring_w
            || self.step_settle != self.settle_s
        {
            self.step_core = self.core_w;
            self.step_rim = self.ring_w;
            self.step_settle = self.settle_s;
            self.e = jm::exp(-self.block_s / self.settle_s);
            self.co = jm::cos(self.core_w * self.block_s);
            self.si = jm::sin(self.core_w * self.block_s);
            self.rco = jm::cos(self.ring_w * self.block_s);
            self.rsi = jm::sin(self.ring_w * self.block_s);
        }
        let nx = self.e * (self.core * self.co + self.core_c * self.si);
        self.core_c = self.e * (self.core_c * self.co - self.core * self.si);
        self.core = nx;
        let ns = self.e * (self.s * self.rco + self.c * self.rsi);
        self.c = self.e * (self.c * self.rco - self.s * self.rsi);
        self.s = ns;
        if self.s.abs() + self.c.abs() + self.core.abs() + self.core_c.abs() < 1e-5 {
            self.s = 0.0;
            self.c = 0.0;
            self.core = 0.0;
            self.core_c = 0.0;
        }
    }

    pub fn reset(&mut self) {
        self.s = 0.0;
        self.c = 0.0;
        self.core = 0.0;
        self.core_c = 0.0;
        self.bend = 0.0;
        self.vib = 0.0;
        self.trem = 0.0;
    }
}

const NP: usize = 10;

/// One sounding note (swipely's `Voice`).
#[derive(Clone, Debug)]
pub struct Voice {
    sr: f32,
    pub active: bool,
    pub order: i64,
    pub held: bool,
    pub fading: bool,
    f: [f32; NP],
    a0: [f32; NP],
    amp: [f32; NP],
    dec: [f32; NP],
    px: [f32; NP],
    py: [f32; NP],
    parts: usize,
    hold: f32,
    snap_amp: f32,
    snap_amp0: f32,
    snap_len: i32,
    snap_mul: f32,
    snap_k: f32,
    snap_k2: f32,
    sy1: f32,
    sy2: f32,
    rng: i32,
    snap_left: i32,
    wait: i32,
    wave: i32,
    osc_ph: f32,
    osc_hz: f32,
    osc_a0: f32,
    osc_amp: f32,
    osc_dec: f32,
    corner: f32,
    ic1: f32,
    ic2: f32,
    pos: i32,
    attack: i32,
    decay_from: i32,
    rel_mul: f32,
    rel_gain: f32,
    release_ms: f32,
    glide: f32,
    glide_mul: f32,
    wob_depth: f32,
    wob_o: f32,
    wob_s: f32,
    loud: f32,
    g_last: f32,
    bend_last: f32,
    lp: f32,
    lp_base: f32,
    gl: f32,
    gr: f32,
    send: f32,
    gain: f32,
    pub filter_k: f32,
    pub liquid_hold: f32,
    base_hold: f32,
    pub mod_level: f32,
    pub mod_cents: f32,
    pub source: i32,
    pub drone: bool,
    tmp: [f32; MAX_BLOCK],
    lh: f32,
    swell: f32,
    liquid_most: i32,
}

impl Default for Voice {
    fn default() -> Self {
        Self::new(SR as f32)
    }
}

impl Voice {
    pub const TOP_HZ: f32 = 12_000.0;
    pub const LIQUID_SWELL_MS: f32 = 15.0;
    pub const LIQUID_MOST_MS: f32 = 4_000.0;
    pub const MIN_ATTACK_MS: f32 = 0.5;
    pub const OVERTONES_BELOW_HZ: f32 = 300.0;
    const OVERTONES: [f32; 3] = [0.7, 0.45, 0.25];
    const LOW_SHARE: f32 = 0.7;
    pub const STEAL_MS: f32 = 6.0;
    pub const VIBRATO: f32 = 0.06;
    const BEND_STEP: usize = 32;
    const TONE_LEVELS: [f32; 4] = [1.0, 0.3, 0.12, 0.05];

    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            active: false,
            order: 0,
            held: false,
            fading: false,
            f: [0.0; NP],
            a0: [0.0; NP],
            amp: [0.0; NP],
            dec: [0.0; NP],
            px: [0.0; NP],
            py: [0.0; NP],
            parts: 0,
            hold: 0.0,
            snap_amp: 0.0,
            snap_amp0: 0.0,
            snap_len: 0,
            snap_mul: 0.0,
            snap_k: 0.0,
            snap_k2: 0.0,
            sy1: 0.0,
            sy2: 0.0,
            rng: 1,
            snap_left: 0,
            wait: 0,
            wave: 0,
            osc_ph: 0.0,
            osc_hz: 0.0,
            osc_a0: 0.0,
            osc_amp: 0.0,
            osc_dec: 1.0,
            corner: 1_000.0,
            ic1: 0.0,
            ic2: 0.0,
            pos: 0,
            attack: 1,
            decay_from: 0,
            rel_mul: 1.0,
            rel_gain: 1.0,
            release_ms: 150.0,
            glide: 1.0,
            glide_mul: 1.0,
            wob_depth: 0.0,
            wob_o: 0.0,
            wob_s: 0.0,
            loud: 1.0,
            g_last: -1.0,
            bend_last: -1.0,
            lp: 0.0,
            lp_base: 0.0,
            gl: 0.7,
            gr: 0.7,
            send: 0.0,
            gain: 1.0,
            filter_k: 1.0,
            liquid_hold: 0.0,
            base_hold: 0.0,
            mod_level: 1.0,
            mod_cents: 0.0,
            source: Patch::NONE,
            drone: false,
            tmp: [0.0; MAX_BLOCK],
            lh: 0.0,
            swell: 1.0
                - jm::exp(-1.0 / (crate::tune::get(crate::tune::K::LIQUID_SWELL_MS) / 1000.0 * sr)),
            liquid_most: (Self::LIQUID_MOST_MS / 1000.0 * sr) as i32,
        }
    }

    /// The highest it rings now before any bend but its glide, Hz: its wave's, or its top partial's.
    pub fn top_hz(&self) -> f32 {
        let mut top = if self.wave > 0 { self.osc_hz } else { 0.0 };
        for k in 0..self.parts {
            top = jm::max(top, self.f[k]);
        }
        top * jm::max(self.glide, 1.0)
    }

    /// Still waiting for its start.
    pub fn waiting(&self) -> bool {
        self.wait > 0
    }
    /// How far it has faded since it was let go, 1 to 0.
    pub fn fade(&self) -> f32 {
        self.rel_gain
    }
    /// Whether the note struck last wobbles.
    pub fn wobbles(&self) -> bool {
        self.wob_depth > 0.0 && (self.wob_o > 0.0 || self.wob_s > 0.0)
    }

    fn rand(&mut self) -> f32 {
        let mut r = self.rng;
        r ^= r << 13;
        r ^= ((r as u32) >> 17) as i32;
        r ^= r << 5;
        self.rng = r;
        ((r as u32) >> 8) as f32 / 16_777_216.0
    }

    fn add(&mut self, fq: f32, tau_ms: f32, a: f32) {
        let k = self.parts;
        self.parts += 1;
        self.f[k] = fq;
        self.a0[k] = a;
        self.amp[k] = a;
        self.dec[k] = jm::exp(-1.0 / (jm::max(tau_ms, 0.05) / 1000.0 * self.sr));
        let ph = self.rand() * 2.0 * PI;
        self.px[k] = jm::cos(ph);
        self.py[k] = jm::sin(ph);
    }

    pub fn start(&mut self, p: &Patch, order: i64) {
        use instrument::*;
        let sr = self.sr;
        self.order = order;
        self.source = p.source;
        self.drone = false;
        self.base_hold = p.liquid_hold;
        self.liquid_hold = 0.0;
        self.mod_level = 1.0;
        self.mod_cents = 0.0;
        let id = if (0..N).contains(&p.instrument) {
            p.instrument
        } else {
            RATCHET
        };
        let m = model(id);
        let ratchet = p.instrument == 0;
        let r = p.ring.clamp(0, 100);
        let sharp = jm::coerce(p.sharp, 0.0, 1.0);
        self.rng = p.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345) | 1;
        let vary = p.vary;
        let (ring_k, tone) = if ratchet {
            (
                p.ring_k * 0.2 * 15.0f64.powf(r.min(50) as f64 / 50.0) as f32,
                at_least((r - 50) as f32 / 50.0, 0.0),
            )
        } else {
            (p.ring_k * 2.0f64.powf((r - 50) as f64 / 25.0) as f32, 0.0)
        };
        self.parts = 0;
        let mut bound = 0.0f32;
        let mut f0 = 0.0f32;
        let mut tau0 = 0.0f32;
        let mut a0_main = 0.0f32;
        for k in 0..m.ratios.len() {
            if self.parts >= NP - 1 {
                break;
            }
            let ratio = m.ratios[k] + ((k + 1) as f32 - m.ratios[k]) * tone;
            let fq = p.hz * ratio * (1.0 + (self.rand() - 0.5) * 0.06 * vary);
            if fq >= Self::TOP_HZ {
                continue;
            }
            let mut tau_ms = m.decays_ms[k] * ring_k * (1.0 + 50.0 * tone / (k + 1) as f32);
            if p.wob_depth > 0.0 && k == 0 {
                tau_ms = jm::max(tau_ms, p.wob_ring_ms);
            }
            let lv = if ratchet {
                m.levels[k] + (Self::TONE_LEVELS[k.min(3)] - m.levels[k]) * tone
            } else {
                m.levels[k]
            };
            let bright = if k == 0 {
                1.0
            } else if ratchet {
                0.5 + 0.8 * sharp
            } else {
                0.3 + 1.4 * sharp
            };
            let a = lv
                * (1.0 + (self.rand() - 0.5) * 0.3 * vary)
                * bright
                * jm::min(1.0, (Self::TOP_HZ - fq) / 3_000.0);
            self.add(fq, tau_ms, a);
            bound += a;
            if k == 0 {
                f0 = fq;
                tau0 = tau_ms;
                a0_main = a;
            }
        }
        let wv = wave_of(id);
        let osc_hz0 = if wv == SINE || wv == TRIANGLE {
            p.hz
        } else {
            0.0
        };
        let low = if f0 > 0.0 { f0 } else { osc_hz0 };
        let mut low_w = 0.0f32;
        if low > 0.0 && low < Self::OVERTONES_BELOW_HZ && (wv == 0 || osc_hz0 > 0.0) {
            let w = jm::coerce(
                (Self::OVERTONES_BELOW_HZ - low) / (Self::OVERTONES_BELOW_HZ / 2.0),
                0.0,
                1.0,
            );
            low_w = w;
            bound -= a0_main * w * Self::LOW_SHARE;
            let tau_ms = if f0 > 0.0 {
                tau0
            } else {
                WAVE_DECAY_MS * ring_k
            };
            for h in 0..Self::OVERTONES.len() {
                if self.parts >= NP - 1 {
                    break;
                }
                let fq = low * (h + 2) as f32;
                if fq >= Self::TOP_HZ {
                    break;
                }
                let a = Self::OVERTONES[h] * w;
                self.add(
                    fq,
                    if p.wob_depth > 0.0 {
                        jm::max(tau_ms, p.wob_ring_ms)
                    } else {
                        tau_ms
                    },
                    a,
                );
                bound += a;
            }
        }
        let body_amp = p.body * p.body_k * 1.4;
        if body_amp > 0.0 {
            let fq = p.hz * m.body_ratio * (1.0 + (self.rand() - 0.5) * 0.06 * vary);
            let body_ms = m.body_ms * jm::sqrt(ring_k);
            self.add(fq, body_ms, body_amp);
            bound += body_amp;
        }
        let tau = (0.3 + (1.0 - sharp) * 0.4) / 1000.0 * sr;
        self.snap_mul = jm::exp(-1.0 / tau);
        self.snap_len = (tau * 6.0) as i32;
        self.snap_left = self.snap_len;
        self.snap_amp0 = m.snap * jm::min(0.6 + 1.2 * sharp, 1.0);
        self.snap_amp = self.snap_amp0;
        self.snap_k = 0.15 + 0.6 * sharp;
        self.snap_k2 = 1.0 - jm::exp(-2.0 * PI * 8_000.0 / sr);
        self.sy1 = 0.0;
        self.sy2 = 0.0;
        bound += self.snap_amp0 * 0.5;
        self.wave = wv;
        if self.wave > 0 {
            self.osc_hz = p.hz * (1.0 + (self.rand() - 0.5) * 0.02 * vary);
            self.osc_ph = 0.0;
            self.osc_a0 = (1.0 + (self.rand() - 0.5) * 0.2 * vary)
                * if self.wave == NOISE { 0.7 } else { 1.0 };
            self.osc_amp = self.osc_a0;
            let mut ms = WAVE_DECAY_MS * ring_k;
            if p.wob_depth > 0.0 {
                ms = jm::max(ms, p.wob_ring_ms);
            }
            self.osc_dec = jm::exp(-1.0 / (jm::max(ms, 0.5) / 1000.0 * sr));
            bound += self.osc_a0 * (1.0 - low_w * Self::LOW_SHARE);
        }
        self.ic1 = 0.0;
        self.ic2 = 0.0;
        self.wait = (at_least(p.delay_ms, 0.0) / 1000.0 * sr) as i32;
        let soft = at_least((0.5 - sharp) / 0.5, 0.0);
        let atk_ms = jm::max(
            jm::max(
                jm::max(Self::MIN_ATTACK_MS, soft * soft * 12.0),
                p.attack_ms,
            ),
            m.min_attack_ms,
        );
        self.attack = 1.max((atk_ms / 1000.0 * sr) as i32);
        self.decay_from = 0.max(
            ((jm::max(soft * soft * 12.0, p.attack_ms) - Self::MIN_ATTACK_MS) / 1000.0 * sr) as i32,
        );
        self.pos = 0;
        self.hold = jm::coerce(p.hold, 0.0, 1.0);
        self.held = self.hold > 0.0;
        self.fading = false;
        self.release_ms = at_least(p.release_ms, 5.0);
        self.rel_mul = 1.0;
        self.rel_gain = 1.0;
        if p.glide_from_hz > 0.0 && p.glide_ms > 0.0 {
            self.glide = p.glide_from_hz / p.hz;
            self.glide_mul = jm::exp(-1.0 / (p.glide_ms / 1000.0 * sr / 3.0));
        } else {
            self.glide = 1.0;
            self.glide_mul = 1.0;
        }
        self.wob_depth = p.wob_depth;
        self.wob_o = p.wob_overshoot;
        self.wob_s = p.wob_squash;
        self.loud = 1.0;
        self.g_last = -1.0;
        self.bend_last = -1.0;
        self.lp = 0.0;
        self.corner = if self.wave > 0 {
            jm::min(
                if self.wave == NOISE {
                    7_000.0
                } else {
                    11_000.0
                },
                jm::max(p.hz * 1.5, 400.0 + sharp * sharp * 10_000.0),
            )
        } else {
            jm::min(Self::TOP_HZ, 2_500.0 + sharp * 15_000.0)
        };
        self.lp_base = 1.0 - jm::exp(-2.0 * PI * self.corner / sr);
        let pan = jm::coerce(p.pan, -1.0, 1.0);
        self.gl = jm::cos((pan + 1.0) * PI / 4.0);
        self.gr = jm::sin((pan + 1.0) * PI / 4.0);
        self.send = p.reverb;
        self.gain = p.level / jm::max(bound, 0.3) * if self.wave > 0 { 1.0 } else { 1.4 };
        self.active = true;
    }

    /// Lets it go over `ms` (its release when `None`).
    pub fn release(&mut self, ms: Option<f32>) {
        let ms = ms.unwrap_or(self.release_ms);
        self.held = false;
        self.rel_mul = jm::exp(-1.0 / (jm::max(ms, 1.0) / 1000.0 * self.sr));
    }

    pub fn steal(&mut self) {
        if self.fading {
            return;
        }
        self.fading = true;
        self.release(Some(Self::STEAL_MS));
    }

    pub fn stop(&mut self) {
        self.active = false;
        self.held = false;
        self.fading = false;
        self.wait = 0;
    }

    /// Adds `frames` samples into `l`, `r` and the reverb's `rev`, from `off`.
    pub fn render(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        rev: &mut [f32],
        off: usize,
        frames: usize,
        follower: Option<&WobbleFollower>,
    ) {
        let sr = self.sr;
        let mut s0 = 0usize;
        if self.wait > 0 {
            if self.wait >= frames as i32 {
                self.wait -= frames as i32;
                return;
            }
            s0 = self.wait as usize;
            self.wait = 0;
        }
        let mut bend = self.glide;
        if let Some(fo) = follower {
            if self.wobbles() {
                let cents = jm::coerce(
                    self.wob_depth
                        * (self.wob_o * fo.bend
                            + crate::tune::get(crate::tune::K::VIBRATO) * self.wob_s * fo.vib),
                    -4_800.0,
                    4_800.0,
                );
                bend *= pow2(cents as f64 / 1200.0);
                self.loud = jm::coerce(
                    1.0 + self.wob_s * 0.6 * jm::min(1.0, self.wob_depth / 120.0) * fo.trem,
                    0.0,
                    2.0,
                );
            }
        }
        if self.mod_cents != 0.0 {
            bend *= pow2(self.mod_cents as f64 / 1200.0);
        }
        let bend0 = if self.bend_last < 0.0 {
            bend
        } else {
            self.bend_last
        };
        self.bend_last = bend;
        let moving = (bend - bend0).abs() > 1e-5;
        let span = ((frames - s0) as i32).max(1);
        let still = (frames as i64)
            .min(s0 as i64 + 0i64.max(self.decay_from as i64 - self.pos as i64))
            as usize;
        let mut total = 0.0f32;
        self.tmp[..frames].fill(0.0);
        self.lh = if self.pos > self.liquid_most || self.fading || self.rel_mul < 1.0 {
            0.0
        } else {
            jm::coerce(self.base_hold + self.liquid_hold, 0.0, fx::HOLD_K)
        };
        if self.wave > 0 {
            total += self.oscillate(s0, frames, bend0, bend, still, span);
        }
        let swell = self.swell;
        for k in 0..self.parts {
            let mut x = self.px[k];
            let mut y = self.py[k];
            let norm = 1.0 / jm::sqrt(x * x + y * y);
            x *= norm;
            y *= norm;
            let mut a = self.amp[k];
            let d = self.dec[k];
            let floor = if self.held {
                self.a0[k] * self.hold
            } else {
                0.0
            };
            let wet = self.a0[k] * self.lh;
            let fk = self.f[k];
            let mut i = s0;
            while i < frames {
                let end = if moving {
                    frames.min(i + Self::BEND_STEP)
                } else {
                    frames
                };
                let b = if moving {
                    bend0 + (bend - bend0) * (end - s0) as f32 / span as f32
                } else {
                    bend
                };
                let w = 2.0 * PI * fk * b / sr;
                let c = jm::cos(w);
                let s = jm::sin(w);
                let audible = jm::coerce((Self::TOP_HZ - fk * b) / 3_000.0, 0.0, 1.0);
                while i < end {
                    let nx = x * c - y * s;
                    y = x * s + y * c;
                    x = nx;
                    self.tmp[i] += a * y * audible;
                    if i >= still {
                        a *= d;
                        if a < floor {
                            a = floor;
                        }
                        if a < wet {
                            a += (wet - a) * swell;
                        }
                    }
                    i += 1;
                }
            }
            self.px[k] = x;
            self.py[k] = y;
            self.amp[k] = a;
            total += a;
        }
        if self.snap_left > 0 {
            for i in s0..frames {
                if self.snap_left > 0 {
                    let n = self.rand() * 2.0 - 1.0 - self.sy1;
                    self.sy1 += self.snap_k * n;
                    self.sy2 += self.snap_k2 * (self.sy1 - self.sy2);
                    self.tmp[i] += self.sy2 * self.snap_amp;
                    self.snap_amp *= self.snap_mul;
                    self.snap_left -= 1;
                }
            }
        }
        let k = jm::min(self.lp_base * self.filter_k, 1.0);
        let g = self.gain * self.loud * self.mod_level;
        let g0 = if self.g_last < 0.0 { g } else { self.g_last };
        let g_step = (g - g0) / span as f32;
        let mut gi = g0;
        self.g_last = g;
        let mut o = off + s0;
        let two = self.wave > 0;
        let fg = tan(PI * jm::min(self.corner * self.filter_k, sr * 0.45) / sr);
        let fa1 = 1.0 / (1.0 + fg * (fg + 1.4142));
        let fa2 = fg * fa1;
        let fa3 = fg * fa2;
        for i in s0..frames {
            let e = if self.pos < self.attack {
                0.5 - 0.5 * jm::cos(PI * self.pos as f32 / self.attack as f32)
            } else {
                1.0
            };
            self.rel_gain *= self.rel_mul;
            let y = if two {
                let v3 = self.tmp[i] - self.ic2;
                let v1 = fa1 * self.ic1 + fa2 * v3;
                let v2 = self.ic2 + fa2 * self.ic1 + fa3 * v3;
                self.ic1 = 2.0 * v1 - self.ic1;
                self.ic2 = 2.0 * v2 - self.ic2;
                v2
            } else {
                self.lp += k * (self.tmp[i] - self.lp);
                self.lp
            };
            gi += g_step;
            let v = y * e * self.rel_gain * gi;
            l[o] += v * self.gl;
            r[o] += v * self.gr;
            rev[o] += v * self.send;
            self.pos += 1;
            o += 1;
        }
        self.glide =
            1.0 + (self.glide - 1.0) * (self.glide_mul as f64).powf((frames - s0) as f64) as f32;
        if self.snap_left <= 0
            && (total * self.rel_gain * self.gain * self.mod_level < 1e-5 || self.rel_gain < 1e-5)
        {
            self.active = false;
        }
    }

    fn oscillate(
        &mut self,
        s0: usize,
        frames: usize,
        bend0: f32,
        bend: f32,
        still: usize,
        span: i32,
    ) -> f32 {
        use instrument::*;
        let sr = self.sr;
        let mut dt = jm::coerce(self.osc_hz * bend0 / sr, 1e-6, 0.45);
        let dt_step = (jm::coerce(self.osc_hz * bend / sr, 1e-6, 0.45) - dt) / span as f32;
        let mut ph = self.osc_ph;
        let mut a = self.osc_amp;
        let d = self.osc_dec;
        let floor = if self.held {
            self.osc_a0 * self.hold
        } else {
            0.0
        };
        let wet = self.osc_a0 * self.lh;
        let w = self.wave;
        let swell = self.swell;
        for i in s0..frames {
            let v = match w {
                SINE => jm::sin(2.0 * PI * ph),
                TRIANGLE => 1.0 - 4.0 * (ph - 0.5).abs(),
                SQUARE => {
                    let mut q = if ph < 0.5 { 1.0 } else { -1.0 };
                    q += blep(ph, dt);
                    let mut h = ph + 0.5;
                    if h >= 1.0 {
                        h -= 1.0;
                    }
                    q -= blep(h, dt);
                    q * 0.8
                }
                SAW => (2.0 * ph - 1.0 - blep(ph, dt)) * 0.8,
                _ => self.rand() * 2.0 - 1.0,
            };
            self.tmp[i] += a * v;
            ph += dt;
            if ph >= 1.0 {
                ph -= 1.0;
            }
            dt += dt_step;
            if i >= still {
                a *= d;
                if a < floor {
                    a = floor;
                }
                if a < wet {
                    a += (wet - a) * swell;
                }
            }
        }
        self.osc_ph = ph;
        self.osc_amp = a;
        a
    }

    /// How long, ms, it rings before it fades under hearing, unheld.
    pub fn length_ms(&self) -> f32 {
        let mut worst = 0.0f32;
        for k in 0..self.parts {
            let tau_ms = -1.0 / jm::ln(self.dec[k]) / self.sr * 1000.0;
            worst = jm::max(worst, tau_ms);
        }
        if self.wave > 0 {
            worst = jm::max(worst, -1.0 / jm::ln(self.osc_dec) / self.sr * 1000.0);
        }
        worst * 7.0 + 3.0
    }
}

fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// The speaker-safe low cut (swipely's `LowCut`): a fourth-order Butterworth high-pass.
#[derive(Clone, Debug)]
pub struct LowCut {
    c: [f32; 10],
    z: [f32; 4],
}

impl Default for LowCut {
    fn default() -> Self {
        Self::new(crate::tune::get(crate::tune::K::LOW_CUT_HZ), SR as f32)
    }
}

impl LowCut {
    pub const HZ: f32 = 140.0;

    pub fn new(hz: f32, sr: f32) -> Self {
        let qs = [0.5412f32, 1.3066];
        let w = 2.0 * std::f64::consts::PI * hz as f64 / sr as f64;
        let cw = w.cos() as f32;
        let sw = w.sin() as f32;
        let mut c = [0.0f32; 10];
        for s in 0..2 {
            let alpha = sw / (2.0 * qs[s]);
            let a0 = 1.0 + alpha;
            let b0 = (1.0 + cw) / 2.0 / a0;
            c[5 * s] = b0;
            c[5 * s + 1] = -2.0 * b0;
            c[5 * s + 2] = b0;
            c[5 * s + 3] = -2.0 * cw / a0;
            c[5 * s + 4] = (1.0 - alpha) / a0;
        }
        Self { c, z: [0.0; 4] }
    }

    pub fn process(&mut self, x: &mut [f32], frames: usize) {
        for s in 0..2 {
            let (b0, b1, b2, a1, a2) = (
                self.c[5 * s],
                self.c[5 * s + 1],
                self.c[5 * s + 2],
                self.c[5 * s + 3],
                self.c[5 * s + 4],
            );
            let mut z1 = self.z[2 * s];
            let mut z2 = self.z[2 * s + 1];
            for v in x.iter_mut().take(frames) {
                let i = *v;
                let y = b0 * i + z1;
                z1 = b1 * i - a1 * y + z2;
                z2 = b2 * i - a2 * y;
                *v = y;
            }
            self.z[2 * s] = if z1.abs() < 1e-20 { 0.0 } else { z1 };
            self.z[2 * s + 1] = if z2.abs() < 1e-20 { 0.0 } else { z2 };
        }
    }

    pub fn clear(&mut self) {
        self.z = [0.0; 4];
    }
}

/// A small room (swipely's `Reverb`).
#[derive(Clone, Debug)]
pub struct Reverb {
    buf_l: Vec<Vec<f32>>,
    buf_r: Vec<Vec<f32>>,
    idx_l: [usize; 4],
    idx_r: [usize; 4],
    st_l: [f32; 4],
    st_r: [f32; 4],
    ap_l: Vec<Vec<f32>>,
    ap_r: Vec<Vec<f32>>,
    ai_l: [usize; 2],
    ai_r: [usize; 2],
    pub room: f32,
    pub tail: f32,
}

impl Default for Reverb {
    fn default() -> Self {
        Self::new(SR)
    }
}

impl Reverb {
    pub fn new(sr: i32) -> Self {
        let combs: Vec<usize> = [1116, 1188, 1277, 1356]
            .iter()
            .map(|c| (c * sr / 44_100) as usize)
            .collect();
        let aps: Vec<usize> = [556, 441]
            .iter()
            .map(|a| (a * sr / 44_100) as usize)
            .collect();
        Self {
            buf_l: combs.iter().map(|&n| vec![0.0; n]).collect(),
            buf_r: combs.iter().map(|&n| vec![0.0; n + 23]).collect(),
            idx_l: [0; 4],
            idx_r: [0; 4],
            st_l: [0.0; 4],
            st_r: [0.0; 4],
            ap_l: aps.iter().map(|&n| vec![0.0; n]).collect(),
            ap_r: aps.iter().map(|&n| vec![0.0; n + 23]).collect(),
            ai_l: [0; 2],
            ai_r: [0; 2],
            room: 0.5,
            tail: 0.0,
        }
    }

    pub fn clear(&mut self) {
        for b in self
            .buf_l
            .iter_mut()
            .chain(self.buf_r.iter_mut())
            .chain(self.ap_l.iter_mut())
            .chain(self.ap_r.iter_mut())
        {
            b.fill(0.0);
        }
        self.st_l = [0.0; 4];
        self.st_r = [0.0; 4];
        self.tail = 0.0;
    }

    pub fn process(&mut self, input: &[f32], l: &mut [f32], r: &mut [f32], frames: usize) {
        let fb = 0.7 + 0.28 * jm::coerce(self.room, 0.0, 1.0);
        let damp = 0.3f32;
        let mut peak = 0.0f32;
        for i in 0..frames {
            let x = input[i] * 0.25;
            let mut ol = 0.0f32;
            let mut orr = 0.0f32;
            for c in 0..4 {
                let bl = &mut self.buf_l[c];
                let yl = bl[self.idx_l[c]];
                self.st_l[c] = yl * (1.0 - damp) + self.st_l[c] * damp;
                bl[self.idx_l[c]] = x + self.st_l[c] * fb;
                self.idx_l[c] = (self.idx_l[c] + 1) % bl.len();
                ol += yl;
                let br = &mut self.buf_r[c];
                let yr = br[self.idx_r[c]];
                self.st_r[c] = yr * (1.0 - damp) + self.st_r[c] * damp;
                br[self.idx_r[c]] = x + self.st_r[c] * fb;
                self.idx_r[c] = (self.idx_r[c] + 1) % br.len();
                orr += yr;
            }
            for a in 0..2 {
                let bl = &mut self.ap_l[a];
                let bv = bl[self.ai_l[a]];
                bl[self.ai_l[a]] = ol + bv * 0.5;
                ol = bv - ol;
                self.ai_l[a] = (self.ai_l[a] + 1) % bl.len();
                let br = &mut self.ap_r[a];
                let bw = br[self.ai_r[a]];
                br[self.ai_r[a]] = orr + bw * 0.5;
                orr = bw - orr;
                self.ai_r[a] = (self.ai_r[a] + 1) % br.len();
            }
            l[i] += ol;
            r[i] += orr;
            peak = jm::max(peak, ol.abs() + x.abs());
        }
        self.tail = peak;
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

/// The signals an effect reads (`GooSignal.IDS`).
pub mod signal {
    pub const KICK: i32 = 0;
    pub const SIZE: i32 = 1;
    pub const PLACE: i32 = 2;
    pub const VISCOSITY: i32 = 3;
    pub const DAMPING: i32 = 4;
    pub const TENSION: i32 = 5;
    pub const STIR: i32 = 6;
    pub const FLOW: i32 = 7;
    pub const EDDIES: i32 = 8;
    pub const SHEAR: i32 = 9;
    pub const SWING: i32 = 10;
    pub const RIM: i32 = 11;
    pub const FINGER: i32 = 12;
    pub const WOBBLE: i32 = 13;
    /// The events as numbers, `ENV_PICK` .. `ENV_WALL` (`GooSignal.ENVELOPES`).
    pub const ENV_PICK: i32 = 14;
    pub const ENV_OPEN: i32 = 15;
    pub const ENV_RUN: i32 = 16;
    pub const ENV_SNAP: i32 = 17;
    pub const ENV_LANDING: i32 = 18;
    pub const ENV_RIM: i32 = 19;
    pub const ENV_FLASH: i32 = 20;
    pub const ENV_WALL: i32 = 21;
    pub const N: i32 = 22;
    pub const ENVELOPES: usize = 8;

    pub fn envelope_index(s: i32) -> i32 {
        if (ENV_PICK..N).contains(&s) {
            s - ENV_PICK
        } else {
            -1
        }
    }
    pub fn live(s: i32) -> bool {
        (STIR..=WOBBLE).contains(&s) || envelope_index(s) >= 0
    }
    pub fn shifts(s: i32) -> bool {
        matches!(
            s,
            KICK | PLACE | VISCOSITY | DAMPING | TENSION | SWING | RIM
        )
    }
}

/// What an effect drives (`GooParam.IDS`).
pub mod param {
    pub const LEVEL: i32 = 0;
    pub const PITCH: i32 = 1;
    pub const BRIGHTNESS: i32 = 2;
    pub const DECAY: i32 = 3;
    pub const HOLD: i32 = 4;
    pub const PAN: i32 = 5;
    pub const REVERB: i32 = 6;
    pub const N: i32 = 7;

    pub fn live(p: i32) -> bool {
        matches!(p, LEVEL | PITCH | BRIGHTNESS | HOLD)
    }
}

/// What plays a sound (`GooTrigger.IDS`): events, the states (held while on), and each state's start and end.
pub mod trigger {
    pub const PICK: i32 = 0;
    pub const OPEN: i32 = 1;
    pub const RUN: i32 = 2;
    pub const SNAP: i32 = 3;
    pub const LANDING: i32 = 4;
    pub const RIM: i32 = 5;
    pub const FLASH: i32 = 6;
    pub const WALL: i32 = 7;
    pub const BUBBLE: i32 = 8;
    pub const SHEAR: i32 = 9;
    pub const EDDIES: i32 = 10;
    pub const FLOW: i32 = 11;
    pub const STIR: i32 = 12;
    pub const WOBBLE: i32 = 13;
    pub const FAST: i32 = 14;
    /// `<state>_on` is `ON + (state - SHEAR)`, `<state>_off` `OFF + (state - SHEAR)`.
    pub const ON: i32 = 15;
    pub const OFF: i32 = 21;
    pub const N: i32 = 27;

    pub fn continuous(t: i32) -> bool {
        (SHEAR..=FAST).contains(&t)
    }
    /// The state whose start or end `t` is; -1 for any other trigger.
    pub fn edge_of(t: i32) -> i32 {
        if (ON..OFF).contains(&t) {
            SHEAR + t - ON
        } else if (OFF..N).contains(&t) {
            SHEAR + t - OFF
        } else {
            -1
        }
    }
    pub fn starts(t: i32) -> bool {
        (ON..OFF).contains(&t)
    }
}

/// How an effect's driver is bent (`GooEffect.CURVES`).
pub mod curve {
    pub const LINEAR: i32 = 0;
    pub const LATE: i32 = 1;
    pub const EARLY: i32 = 2;
    pub const BELL: i32 = 3;
}

/// One effect (swipely's `GooEffect`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effect {
    pub signal: i32,
    pub param: i32,
    pub amount_pct: i32,
    pub curve: i32,
    pub smooth: i32,
    pub fade_ms: i32,
}

impl Effect {
    pub fn new(signal: i32, param: i32, amount_pct: i32) -> Self {
        Self {
            signal,
            param,
            amount_pct,
            curve: curve::LINEAR,
            smooth: 0,
            fade_ms: 250,
        }
    }
    pub fn amount(&self) -> f32 {
        self.amount_pct.clamp(-100, 100) as f32 / 100.0
    }
    /// `d` as `curve` bends it, its sign kept.
    pub fn shape(curve: i32, d: f32) -> f32 {
        let m = at_most(d.abs(), 1.0);
        let k = match curve {
            curve::LATE => m * m,
            curve::EARLY => jm::sqrt(m),
            curve::BELL => 4.0 * m * (1.0 - m),
            _ => return d,
        };
        if d < 0.0 {
            -k
        } else {
            k
        }
    }
}

/// One of the goo's sounds (swipely's `GooSound`).
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    pub on: bool,
    pub trigger: i32,
    pub instrument: i32,
    pub hz: i32,
    pub sharp_pct: i32,
    pub ring_level: i32,
    pub body_pct: i32,
    pub attack_ms: i32,
    pub release_ms: i32,
    pub glide_pct: i32,
    pub glide_ms: i32,
    pub level_pct: i32,
    pub reverb_pct: i32,
    pub vary_pct: i32,
    pub pentatonic: bool,
    pub chance_pct: i32,
    pub gap_ms: i32,
    pub effects: Vec<Effect>,
    pub gate_pct: i32,
}

/// The click's effects and the goo's sounds (swipely's `SoundBank`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundBank {
    pub click_effects: Vec<Effect>,
    pub sounds: Vec<Sound>,
}

/// What effects do (swipely's `GooFx`).
pub mod fx {
    use super::*;

    pub const WATER_VISCOSITY: f32 = 0.37;
    pub const DEFAULT_SETTLE_MS: f32 = 160.0;
    pub const LEVEL_K: f32 = 0.7;
    pub const SHIFT_CENTS: f32 = 600.0;
    pub const FOLLOW_CENTS: f32 = 1_200.0;
    pub const SHARP_K: f32 = 0.3;
    pub const DECAY_K: f32 = 0.8;
    pub const HOLD_K: f32 = 0.35;

    pub fn delta(s: i32, raw: f32) -> f32 {
        match s {
            signal::KICK => jm::coerce(raw - 1.0, -1.0, 1.5),
            signal::VISCOSITY => jm::coerce((raw - WATER_VISCOSITY) * 2.0, -1.0, 1.3),
            signal::DAMPING => jm::coerce(
                0.6 * jm::ln(DEFAULT_SETTLE_MS / at_least(raw, 1.0)),
                -1.5,
                1.5,
            ),
            signal::TENSION => jm::coerce(raw - 1.0, 0.0, 2.0),
            _ => jm::coerce(raw, -2.0, 2.0),
        }
    }

    pub fn follow(s: f32, a: f32, floor: f32) -> f32 {
        let k = at_most(a.abs(), 1.0);
        let g = if a >= 0.0 {
            jm::coerce(s, 0.0, 1.0)
        } else {
            1.0 - jm::coerce(s, 0.0, 1.0)
        };
        (1.0 - k) + k * (floor + (1.0 - floor) * g)
    }

    fn driver(e: &Effect, v: f32) -> (bool, f32) {
        let shift = signal::shifts(e.signal);
        (
            shift,
            Effect::shape(
                e.curve,
                if shift {
                    delta(e.signal, v)
                } else {
                    jm::coerce(v, 0.0, 1.0)
                },
            ),
        )
    }

    /// `p` shaped as it is struck by `e` with its signal at `v`.
    pub fn strike(p: &mut Patch, e: &Effect, v: f32) {
        let a = e.amount();
        if a == 0.0 {
            return;
        }
        let (shift, d) = driver(e, v);
        strike_by(p, e.param, a, shift, d);
    }

    /// Signal `s` at `v` as a driver reads it before its curve: whether it shifts, and how far it is
    /// (from neutral when it shifts, else 0..1).
    pub fn reading(s: i32, v: f32) -> (bool, f32) {
        let shift = signal::shifts(s);
        (
            shift,
            if shift {
                delta(s, v)
            } else {
                jm::coerce(v, 0.0, 1.0)
            },
        )
    }

    /// `p` shaped as it is struck by a driver `d` (curved already) moving param `prm` `a` of the way.
    pub fn strike_by(p: &mut Patch, prm: i32, a: f32, shift: bool, d: f32) {
        match prm {
            param::LEVEL => {
                p.level *= if shift {
                    jm::coerce(
                        1.0 + crate::tune::get(crate::tune::K::LEVEL_K) * a * d,
                        0.1,
                        2.0,
                    )
                } else {
                    follow(d, a, 0.0)
                }
            }
            param::PITCH => {
                p.hz *= pow2(
                    ((if shift {
                        crate::tune::get(crate::tune::K::SHIFT_CENTS)
                    } else {
                        crate::tune::get(crate::tune::K::FOLLOW_CENTS)
                    }) * a
                        * d) as f64
                        / 1200.0,
                )
            }
            param::BRIGHTNESS => {
                p.sharp = jm::coerce(
                    p.sharp
                        + if shift {
                            SHARP_K * a * d
                        } else {
                            SHARP_K * a * (d - 0.5) * 2.0
                        },
                    0.0,
                    1.0,
                )
            }
            param::DECAY => {
                p.ring_k *= jm::coerce(
                    if shift {
                        jm::exp(DECAY_K * a * d)
                    } else {
                        1.0 + 2.0 * a * d
                    },
                    0.25,
                    3.0,
                )
            }
            param::HOLD => p.liquid_hold = jm::coerce(p.liquid_hold + HOLD_K * a * d, 0.0, HOLD_K),
            param::PAN => {
                p.pan = jm::coerce(p.pan + a * if shift { d } else { 2.0 * d - 1.0 }, -1.0, 1.0)
            }
            param::REVERB => p.reverb = jm::coerce(p.reverb + 0.5 * a * d, 0.0, 1.0),
            _ => {}
        }
    }

    /// How live effect `e` with its signal at `v` moves a note now: into `out` (level ×, cents +, brightness ×, hold +).
    pub fn live(out: &mut [f32; 4], e: &Effect, v: f32) {
        let a = e.amount();
        if a == 0.0 {
            return;
        }
        let (shift, d) = driver(e, v);
        live_by(out, e.param, a, shift, d);
    }

    /// As [`live`], for a driver `d` (curved already) moving param `prm` `a` of the way.
    pub fn live_by(out: &mut [f32; 4], prm: i32, a: f32, shift: bool, d: f32) {
        match prm {
            param::LEVEL => {
                out[0] *= if shift {
                    jm::coerce(
                        1.0 + crate::tune::get(crate::tune::K::LEVEL_K) * a * d,
                        0.0,
                        2.0,
                    )
                } else {
                    follow(d, a, 0.0)
                }
            }
            param::PITCH => {
                out[1] += (if shift {
                    crate::tune::get(crate::tune::K::SHIFT_CENTS)
                } else {
                    crate::tune::get(crate::tune::K::FOLLOW_CENTS)
                }) * a
                    * d
            }
            param::BRIGHTNESS => {
                out[2] *= if shift {
                    jm::coerce(1.0 + 0.5 * a * d, 0.25, 2.0)
                } else {
                    follow(d, a, 0.25)
                }
            }
            param::HOLD => out[3] += HOLD_K * a * if shift { at_most(d.abs(), 1.0) } else { d },
            _ => {}
        }
    }
}

/// The pentatonic notes over a sound's pitch, cents.
const GOO_PENTA: [i32; 8] = [0, 200, 400, 700, 900, 1200, 1400, 1600];

/// `s`'s note into `p`, before its effects: `r` (0..1) picks its pentatonic note and seeds it.
pub fn fill_patch(p: &mut Patch, s: &Sound, r: f32) {
    p.instrument = s.instrument.max(0);
    let note = if s.pentatonic {
        GOO_PENTA
            [((r * GOO_PENTA.len() as f32) as i32).clamp(0, GOO_PENTA.len() as i32 - 1) as usize]
    } else {
        0
    };
    p.hz = s.hz as f32 * pow2(note as f64 / 1200.0);
    p.level =
        s.level_pct.clamp(0, 100) as f32 / 100.0 * crate::tune::get(crate::tune::K::GOO_LEVEL);
    p.pan = 0.0;
    p.sharp = s.sharp_pct as f32 / 100.0;
    p.ring = s.ring_level;
    p.body = s.body_pct as f32 / 100.0;
    p.delay_ms = 0.0;
    p.vary = s.vary_pct as f32 / 100.0;
    p.seed = (r * 65_536.0) as i32 + 1;
    p.attack_ms = s.attack_ms as f32;
    p.hold = 0.0;
    p.release_ms = s.release_ms as f32;
    p.glide_from_hz = if s.glide_pct != 100 {
        p.hz * s.glide_pct as f32 / 100.0
    } else {
        0.0
    };
    p.glide_ms = s.glide_ms as f32;
    p.wob_depth = 0.0;
    p.wob_alone = false;
    p.reverb = s.reverb_pct as f32 / 100.0;
    p.ring_k = 1.0;
    p.body_k = 1.0;
    p.liquid_hold = 0.0;
    p.source = Patch::NONE;
}

const LOOK: usize = 48;

/// The live synth's mixer (swipely's `SynthMixer`).
#[derive(Clone, Debug)]
pub struct SynthMixer {
    pub block: usize,
    pub wobble: WobbleFollower,
    pub voices: Vec<Voice>,
    order: i64,
    left: Vec<f32>,
    right: Vec<f32>,
    send: Vec<f32>,
    reverb: Reverb,
    cut_l: LowCut,
    cut_r: LowCut,
    /// The last block mixed: stereo, interleaved.
    pub out: Vec<f32>,
    pub max_voices: i32,
    pub room: f32,
    pub stereo: f32,
    pub volume: f32,
    bank: SoundBank,
    pub viscosity: f32,
    pub settle_ms: f32,
    clock: i64,
    last_at: [i64; Self::SOUNDS],
    drones: [Option<usize>; Self::SOUNDS],
    drone_order: [i64; Self::SOUNDS],
    drone_quiet: [i32; Self::SOUNDS],
    smooth1: [f32; Self::LIVE],
    smooth2: [f32; Self::LIVE],
    smooth_k1: f32,
    smooth_k2: f32,
    env_at: [i64; signal::ENVELOPES],
    env_size: [f32; signal::ENVELOPES],
    env_next_at: [i64; signal::ENVELOPES],
    env_next_size: [f32; signal::ENVELOPES],
    pub stir: f32,
    pub flow: f32,
    pub side: f32,
    pub eddies: f32,
    pub shear: f32,
    pub finger: f32,
    stir_to: f32,
    flow_to: f32,
    side_to: f32,
    eddies_to: f32,
    shear_to: f32,
    finger_to: f32,
    liquid_k: f32,
    seen_kicks: i32,
    tight: f32,
    strike_patch: Patch,
    rng: i32,
    edge_state: [i32; Self::SOUNDS],
    edge_peak: [f32; Self::SOUNDS],
    sway_last: f32,
    dl: [f32; LOOK],
    dr: [f32; LOOK],
    need: [f32; LOOK],
    mins: [f32; LOOK],
    min_sum: f32,
    li: usize,
    g_now: f32,
}

impl Default for SynthMixer {
    fn default() -> Self {
        Self::new(192)
    }
}

impl SynthMixer {
    pub const VOICES: usize = 24;
    pub const SOUNDS: usize = 32;
    pub const LIQUID_MS: f32 = 15.0;
    pub const GOO_LEVEL: f32 = 0.3;
    pub const FINGER_FAST: f32 = 4_000.0;
    pub const BUBBLES_HZ: f32 = 28.0;
    pub const BUBBLE_GATE: f32 = 0.02;
    pub const DRONE_ATTACK_MS: f32 = 30.0;
    pub const LIVE: usize = 8;
    pub const SMOOTH_SOFT_MS: f32 = 150.0;
    pub const SMOOTH_SLOW_MS: f32 = 600.0;
    pub const EDGE_BACK: f32 = 0.7;
    pub const ENV_RISE_MS: f32 = 6.0;
    pub const DRONE_QUIET: i32 = 25;
    pub const STEAL_FADE_MS: f32 = 40.0;
    pub const SWAY: f32 = 0.6;
    pub const CEIL: f32 = 0.9;

    pub fn new(block: usize) -> Self {
        let b = block as i32;
        Self {
            block,
            wobble: WobbleFollower::new(b as f32 / SR as f32),
            voices: vec![Voice::default(); Self::VOICES],
            order: 0,
            left: vec![0.0; block],
            right: vec![0.0; block],
            send: vec![0.0; block],
            reverb: Reverb::default(),
            cut_l: LowCut::default(),
            cut_r: LowCut::default(),
            out: vec![0.0; block * 2],
            max_voices: 6,
            room: 0.5,
            stereo: 0.0,
            volume: 0.5,
            bank: SoundBank::default(),
            viscosity: fx::WATER_VISCOSITY,
            settle_ms: fx::DEFAULT_SETTLE_MS,
            clock: 0,
            last_at: [i64::MIN / 2; Self::SOUNDS],
            drones: [None; Self::SOUNDS],
            drone_order: [0; Self::SOUNDS],
            drone_quiet: [0; Self::SOUNDS],
            smooth1: [0.0; Self::LIVE],
            smooth2: [0.0; Self::LIVE],
            smooth_k1: 1.0 - jm::exp((-b) as f32 * 1000.0 / SR as f32 / Self::SMOOTH_SOFT_MS),
            smooth_k2: 1.0 - jm::exp((-b) as f32 * 1000.0 / SR as f32 / Self::SMOOTH_SLOW_MS),
            env_at: [i64::MIN / 2; signal::ENVELOPES],
            env_size: [0.0; signal::ENVELOPES],
            env_next_at: [i64::MAX; signal::ENVELOPES],
            env_next_size: [0.0; signal::ENVELOPES],
            stir: 0.0,
            flow: 0.0,
            side: 0.0,
            eddies: 0.0,
            shear: 0.0,
            finger: 0.0,
            stir_to: 0.0,
            flow_to: 0.0,
            side_to: 0.0,
            eddies_to: 0.0,
            shear_to: 0.0,
            finger_to: 0.0,
            liquid_k: 1.0 - jm::exp((-b) as f32 * 1000.0 / SR as f32 / Self::LIQUID_MS),
            seen_kicks: -1,
            tight: 1.0,
            strike_patch: Patch::default(),
            rng: 0x1B873593,
            edge_state: [0; Self::SOUNDS],
            edge_peak: [0.0; Self::SOUNDS],
            sway_last: 0.0,
            dl: [0.0; LOOK],
            dr: [0.0; LOOK],
            need: [1.0; LOOK],
            mins: [1.0; LOOK],
            min_sum: LOOK as f32,
            li: 0,
            g_now: 1.0,
        }
    }

    fn now_ms(&self) -> i64 {
        self.clock * 1000 / SR as i64
    }

    pub fn bank(&self) -> &SoundBank {
        &self.bank
    }

    /// A new bank: what each sound was doing belonged to the old one.
    pub fn set_bank(&mut self, bank: SoundBank) {
        self.bank = bank;
        for v in self.voices.iter_mut() {
            if v.active && v.source >= 0 {
                v.drone = false;
                v.release(Some(Self::STEAL_FADE_MS));
            }
        }
        self.last_at = [i64::MIN / 2; Self::SOUNDS];
        self.drones = [None; Self::SOUNDS];
        self.drone_quiet = [0; Self::SOUNDS];
        self.edge_state = [0; Self::SOUNDS];
    }

    fn effects_of(&self, s: i32) -> Option<&[Effect]> {
        if s == Patch::CLICK {
            Some(&self.bank.click_effects)
        } else if s >= 0 {
            self.bank
                .sounds
                .get(s as usize)
                .map(|x| x.effects.as_slice())
        } else {
            None
        }
    }

    /// Strikes `p` on a free voice (or the faintest fading one, or the oldest); its struck effects shape it first.
    pub fn start(&mut self, p: &mut Patch) -> Option<usize> {
        let n = self.effects_of(p.source).map_or(0, |f| f.len());
        let mut wob_fx = false;
        for k in 0..n {
            let e = self.effects_of(p.source).unwrap()[k];
            if e.amount_pct != 0 && (e.signal == signal::SWING || e.signal == signal::RIM) {
                wob_fx = true;
            }
            if signal::live(e.signal) && param::live(e.param) {
                continue;
            }
            let v = self.strike_value(&e, p);
            fx::strike(p, &e, v);
        }
        let mut pick = None;
        let mut faintest: Option<usize> = None;
        let mut oldest: Option<usize> = None;
        for (i, v) in self.voices.iter().enumerate() {
            if !v.active {
                pick = Some(i);
                break;
            }
            if v.drone {
                continue;
            }
            if v.fading {
                if faintest.map_or(true, |f| v.fade() < self.voices[f].fade()) {
                    faintest = Some(i);
                }
            } else if oldest.map_or(true, |o| v.order < self.voices[o].order) {
                oldest = Some(i);
            }
        }
        let i = pick.or(faintest).or(oldest)?;
        self.order += 1;
        self.voices[i].start(p, self.order);
        if p.wob_alone && p.delay_ms <= 0.0 && (self.voices[i].wobbles() || (n > 0 && wob_fx)) {
            self.wobble.alone(p.wob_hz, p.wob_settle_ms);
        }
        Some(i)
    }

    fn strike_value(&mut self, e: &Effect, p: &Patch) -> f32 {
        match e.signal {
            signal::KICK => p.kick,
            signal::SIZE => p.size,
            signal::PLACE => p.place,
            signal::VISCOSITY => p.viscosity,
            signal::DAMPING => p.settle_ms,
            signal::TENSION => self.tight,
            _ => self.live_value(e),
        }
    }

    fn live_index(s: i32) -> i32 {
        if (signal::STIR..=signal::WOBBLE).contains(&s) {
            s - signal::STIR
        } else {
            -1
        }
    }

    fn raw_live(&self, i: usize) -> f32 {
        match i {
            0 => self.stir,
            1 => self.flow,
            2 => self.eddies,
            3 => self.shear,
            4 => self.wobble.bend,
            5 => self.wobble.trem,
            6 => self.finger,
            7 => self.wobble_amount(),
            _ => 0.0,
        }
    }

    fn wobble_amount(&self) -> f32 {
        jm::coerce(jm::hypot(self.wobble.core, self.wobble.core_c), 0.0, 1.0)
    }

    /// Event `k` of the envelopes happens in `delay_ms`, `size` big.
    pub fn pulse(&mut self, k: i32, delay_ms: f32, size: f32) {
        if !(0..signal::ENVELOPES as i32).contains(&k) {
            return;
        }
        let k = k as usize;
        let sz = if size.is_nan() {
            1.0
        } else {
            jm::coerce(size, 0.0, 1.5)
        };
        if delay_ms <= 1.0 {
            self.env_at[k] = self.now_ms();
            self.env_size[k] = sz;
        } else {
            self.env_next_at[k] = self.now_ms() + delay_ms as i64;
            self.env_next_size[k] = sz;
        }
    }

    fn live_value(&mut self, e: &Effect) -> f32 {
        let i = Self::live_index(e.signal);
        if i >= 0 {
            let i = i as usize;
            return match e.smooth {
                1 => self.smooth1[i],
                2 => self.smooth2[i],
                _ => self.raw_live(i),
            };
        }
        let k = signal::envelope_index(e.signal);
        if k < 0 {
            return 0.0;
        }
        let k = k as usize;
        let now = self.now_ms();
        if self.env_next_at[k] <= now {
            self.env_at[k] = self.env_next_at[k];
            self.env_size[k] = self.env_next_size[k];
            self.env_next_at[k] = i64::MAX;
        }
        let age = now - self.env_at[k];
        if age < 0 || age > 8 * e.fade_ms as i64 {
            return 0.0;
        }
        let rise = 1.0 - jm::exp(-(age as f32) / Self::ENV_RISE_MS);
        jm::coerce(
            self.env_size[k] * rise * jm::exp(-(age as f32) / e.fade_ms.max(20) as f32),
            0.0,
            1.0,
        )
    }

    pub fn liquid(&mut self, energy: f32, flow: f32, side: f32) {
        self.stir_to = if energy.is_nan() {
            0.0
        } else {
            jm::coerce(energy, 0.0, 1.0)
        };
        self.flow_to = if flow.is_nan() {
            0.0
        } else {
            jm::coerce(flow, 0.0, 1.0)
        };
        self.side_to = if side.is_nan() {
            0.0
        } else {
            jm::coerce(side, -1.0, 1.0)
        };
        if energy == 0.0 && flow == 0.0 {
            self.churn(0.0, 0.0);
            self.finger_to = 0.0;
        }
    }

    pub fn churn(&mut self, eddies: f32, shear: f32) {
        self.eddies_to = if eddies.is_nan() {
            0.0
        } else {
            jm::coerce(eddies, 0.0, 1.0)
        };
        self.shear_to = if shear.is_nan() {
            0.0
        } else {
            jm::coerce(shear, 0.0, 1.0)
        };
    }

    /// The engine's signals of a frame `age_s` seconds old ([`crate::feedback::signal`]'s places).
    pub fn follow(&mut self, s: &[f32], age_s: f32) {
        self.liquid(s[sig::ENERGY], s[sig::FLOW], s[sig::SIDE]);
        self.churn(s[sig::EDDIES], s[sig::SHEAR]);
        let fs = s[sig::FINGER] / Self::FINGER_FAST;
        self.finger_to = if fs.is_nan() {
            0.0
        } else {
            jm::coerce(fs, 0.0, 1.0)
        };
        if s[sig::AWAKE] > 0.5 {
            let kicks = s[sig::KICKS] as i32;
            let core_hz = if s[sig::CORE_HZ] > 0.0 {
                s[sig::CORE_HZ]
            } else {
                s[sig::HZ]
            };
            self.wobble.adopt(
                s[sig::CORE],
                s[sig::CORE_VEL],
                core_hz,
                s[sig::RIM],
                s[sig::RIM_VEL],
                s[sig::HZ],
                s[sig::SETTLE_MS],
                age_s,
                kicks != self.seen_kicks,
            );
            self.seen_kicks = kicks;
            self.tight = jm::coerce(s[sig::HZ] / core_hz, 1.0, 3.0);
        } else {
            self.seen_kicks = -1;
        }
    }

    /// One of the engine's events ([`crate::feedback::event`]).
    pub fn event(&mut self, kind: i32, delay_ms: f32, size: f32, way: f32) {
        let trig = match kind {
            ev::SNAP => trigger::SNAP,
            ev::LANDING => trigger::LANDING,
            ev::RIM => trigger::RIM,
            ev::GLINT => trigger::FLASH,
            ev::WALL => trigger::WALL,
            _ => return,
        };
        let env = match kind {
            ev::SNAP => signal::ENV_SNAP,
            ev::LANDING => signal::ENV_LANDING,
            ev::RIM => signal::ENV_RIM,
            ev::GLINT => signal::ENV_FLASH,
            _ => signal::ENV_WALL,
        };
        let snap = kind == ev::SNAP;
        self.pulse(
            signal::envelope_index(env),
            delay_ms,
            if snap { size / GelBody::MAX_GAIN } else { size },
        );
        if snap {
            for v in self.voices.iter_mut() {
                if !v.active || !v.waiting() || v.source < 0 {
                    continue;
                }
                let t = self.bank.sounds.get(v.source as usize).map(|s| s.trigger);
                if t == Some(trigger::LANDING) || t == Some(trigger::RIM) {
                    v.stop();
                }
            }
        }
        let n = self.bank.sounds.len().min(Self::SOUNDS);
        for i in 0..n {
            let s = &self.bank.sounds[i];
            if !s.on || s.trigger != trig {
                continue;
            }
            self.play(
                i,
                delay_ms,
                if snap { size / GelBody::MAX_GAIN } else { size },
                if snap { size } else { 1.0 },
                way,
                false,
            );
        }
    }

    fn random(&mut self) -> f32 {
        self.rng = self.rng.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (((self.rng as u32) >> 8) & 0xFFFF) as f32 / 65_536.0
    }

    fn play(
        &mut self,
        i: usize,
        delay_ms: f32,
        size: f32,
        kick: f32,
        place: f32,
        held: bool,
    ) -> Option<usize> {
        let due = self.now_ms() + delay_ms as i64;
        let (gap, chance) = (self.bank.sounds[i].gap_ms, self.bank.sounds[i].chance_pct);
        if !held {
            if due - self.last_at[i] < gap as i64 {
                return None;
            }
            if chance < 100 && self.random() * 100.0 >= chance as f32 {
                return None;
            }
        }
        self.last_at[i] = due;
        let mut p = self.strike_patch;
        let r = self.random();
        fill_patch(&mut p, &self.bank.sounds[i], r);
        p.source = i as i32;
        p.delay_ms = at_least(delay_ms, 0.0);
        p.size = jm::coerce(size, 0.0, 1.5);
        p.kick = kick;
        p.place = jm::coerce(place, -1.0, 1.0);
        p.viscosity = self.viscosity;
        p.settle_ms = self.settle_ms;
        p.level *= self.volume;
        if held {
            p.hold = 1.0;
            p.attack_ms = jm::max(p.attack_ms, Self::DRONE_ATTACK_MS);
            p.release_ms = jm::max(p.release_ms, Self::DRONE_ATTACK_MS);
        }
        let v = self.start(&mut p);
        self.strike_patch = p;
        let v = v?;
        self.voices[v].drone = held;
        Some(v)
    }

    fn bubbles(&mut self) {
        let e = self.eddies;
        if e < Self::BUBBLE_GATE {
            return;
        }
        let n = self.bank.sounds.len().min(Self::SOUNDS);
        for i in 0..n {
            let s = &self.bank.sounds[i];
            if !s.on || s.trigger != trigger::BUBBLE {
                continue;
            }
            if self.random()
                >= crate::tune::get(crate::tune::K::BUBBLES_HZ) * e * self.block as f32 / SR as f32
            {
                continue;
            }
            let size = self.random() * (0.5 + 0.5 * e);
            let place = self.random() * 2.0 - 1.0;
            self.play(i, 0.0, size, 1.0, place, false);
        }
    }

    fn drone_value(&self, t: i32) -> f32 {
        match t {
            trigger::SHEAR => {
                if self.shear > 0.0 {
                    self.shear
                } else {
                    self.stir
                }
            }
            trigger::EDDIES => self.eddies,
            trigger::FLOW => self.flow,
            trigger::STIR => self.stir,
            trigger::WOBBLE => self.wobble_amount(),
            trigger::FAST => self.finger,
            _ => 0.0,
        }
    }

    fn edges(&mut self) {
        let n = self.bank.sounds.len().min(Self::SOUNDS);
        for i in 0..n {
            let (on_, trig, gate_pct) = {
                let s = &self.bank.sounds[i];
                (s.on, s.trigger, s.gate_pct)
            };
            let state = trigger::edge_of(trig);
            if state < 0 || !on_ {
                self.edge_state[i] = 0;
                continue;
            }
            let x = self.drone_value(state);
            let gate = gate_pct.clamp(1, 95) as f32 / 100.0;
            let was = self.edge_state[i];
            let on = if was == 2 {
                x >= gate * Self::EDGE_BACK
            } else {
                x >= gate
            };
            if on {
                self.edge_peak[i] = if was == 2 {
                    jm::max(self.edge_peak[i], x)
                } else {
                    x
                };
            }
            self.edge_state[i] = if on { 2 } else { 1 };
            if was == 0 || (was == 2) == on {
                continue;
            }
            if trigger::starts(trig) == on {
                let size = if on { x } else { self.edge_peak[i] };
                self.play(i, 0.0, size, 1.0, self.side, false);
            }
        }
    }

    fn drones(&mut self) {
        let n = self.bank.sounds.len().min(Self::SOUNDS);
        for i in 0..n {
            let mut v = self.drones[i];
            if let Some(d) = v {
                let vd = &self.voices[d];
                if !vd.active || vd.order != self.drone_order[i] || vd.source != i as i32 {
                    self.drones[i] = None;
                    v = None;
                }
            }
            let (on_, trig, gate_pct) = {
                let s = &self.bank.sounds[i];
                (s.on, s.trigger, s.gate_pct)
            };
            let x = if on_ && trigger::continuous(trig) {
                self.drone_value(trig)
            } else {
                0.0
            };
            if x >= gate_pct.clamp(1, 95) as f32 / 100.0 {
                self.drone_quiet[i] = 0;
                if v.is_none() {
                    let side = self.side;
                    if let Some(nv) = self.play(i, 0.0, x, 1.0, side, true) {
                        self.drones[i] = Some(nv);
                        self.drone_order[i] = self.voices[nv].order;
                    }
                }
            } else if let Some(d) = v {
                self.drone_quiet[i] += 1;
                if self.drone_quiet[i] >= Self::DRONE_QUIET {
                    self.voices[d].drone = false;
                    self.voices[d].release(None);
                    self.drones[i] = None;
                }
            }
        }
    }

    fn modulate(&mut self, vi: usize, fk: f32) {
        let mut mods = [1.0f32, 0.0, 1.0, 0.0];
        let source = self.voices[vi].source;
        let n = self.effects_of(source).map_or(0, |f| f.len());
        for k in 0..n {
            let e = self.effects_of(source).unwrap()[k];
            if signal::live(e.signal) && param::live(e.param) {
                let v = self.live_value(&e);
                fx::live(&mut mods, &e, v);
            }
        }
        if self.voices[vi].drone {
            if let Some(t) = (source >= 0)
                .then(|| self.bank.sounds.get(source as usize).map(|s| s.trigger))
                .flatten()
            {
                let x = self.drone_value(t);
                mods[0] *= x * jm::sqrt(x);
            }
        }
        let v = &mut self.voices[vi];
        v.mod_level = mods[0];
        v.mod_cents = jm::coerce(mods[1], -2_400.0, 2_400.0);
        v.filter_k = fk * mods[2];
        v.liquid_hold = mods[3];
    }

    fn lean(&mut self) {
        let to =
            self.side * jm::coerce(self.stereo, 0.0, 1.0) * crate::tune::get(crate::tune::K::SWAY);
        let from = self.sway_last;
        if to == 0.0 && from == 0.0 {
            return;
        }
        self.sway_last = if to.abs() < 1e-4 { 0.0 } else { to };
        let step = (self.sway_last - from) / self.block as f32;
        let mut p = from;
        for i in 0..self.block {
            p += step;
            if p > 0.0 {
                self.left[i] *= 1.0 - p;
            } else {
                self.right[i] *= 1.0 + p;
            }
        }
    }

    /// Every held note lets go (the continuous sounds hold on).
    pub fn release_held(&mut self) {
        for v in self.voices.iter_mut() {
            if v.active && v.held && !v.drone {
                v.release(None);
            }
        }
    }

    /// Ends every note at once and empties the room and the limiter.
    pub fn reset(&mut self) {
        for v in self.voices.iter_mut() {
            v.stop();
        }
        self.wobble.reset();
        self.seen_kicks = -1;
        self.stir = 0.0;
        self.flow = 0.0;
        self.side = 0.0;
        self.eddies = 0.0;
        self.shear = 0.0;
        self.finger = 0.0;
        self.sway_last = 0.0;
        self.drones = [None; Self::SOUNDS];
        self.drone_quiet = [0; Self::SOUNDS];
        self.edge_state = [0; Self::SOUNDS];
        self.smooth1 = [0.0; Self::LIVE];
        self.smooth2 = [0.0; Self::LIVE];
        self.env_at = [i64::MIN / 2; signal::ENVELOPES];
        self.env_next_at = [i64::MAX; signal::ENVELOPES];
        self.reverb.clear();
        self.cut_l.clear();
        self.cut_r.clear();
        self.dl = [0.0; LOOK];
        self.dr = [0.0; LOOK];
        self.need = [1.0; LOOK];
        self.mins = [1.0; LOOK];
        self.min_sum = LOOK as f32;
        self.g_now = 1.0;
    }

    fn make_room(&mut self) {
        let cap = self.max_voices.clamp(1, Self::VOICES as i32 - 4);
        loop {
            let mut count = 0;
            let mut oldest: Option<usize> = None;
            for (i, v) in self.voices.iter().enumerate() {
                if !v.active || v.fading || v.waiting() || v.drone {
                    continue;
                }
                count += 1;
                if oldest.map_or(true, |o| v.order < self.voices[o].order) {
                    oldest = Some(i);
                }
            }
            match oldest {
                Some(o) if count > cap => self.voices[o].steal(),
                _ => return,
            }
        }
    }

    /// Mixes one block into [`out`](Self::out), the voices' brightness opened `filter_k` of the way; true while anything sounds.
    pub fn render(&mut self, filter_k: f32) -> bool {
        let k = self.liquid_k;
        self.stir += (self.stir_to - self.stir) * k;
        self.flow += (self.flow_to - self.flow) * k;
        self.side += (self.side_to - self.side) * k;
        self.eddies += (self.eddies_to - self.eddies) * k;
        self.shear += (self.shear_to - self.shear) * k;
        self.finger += (self.finger_to - self.finger) * k;
        if self.stir < 1e-5 {
            self.stir = 0.0;
        }
        if self.eddies < 1e-5 {
            self.eddies = 0.0;
        }
        if self.shear < 1e-5 {
            self.shear = 0.0;
        }
        for i in 0..Self::LIVE {
            let x = self.raw_live(i);
            self.smooth1[i] += (x - self.smooth1[i]) * self.smooth_k1;
            self.smooth2[i] += (x - self.smooth2[i]) * self.smooth_k2;
        }
        self.drones();
        self.edges();
        self.bubbles();
        self.make_room();
        self.left.fill(0.0);
        self.right.fill(0.0);
        self.send.fill(0.0);
        self.wobble.shape();
        let mut any = false;
        let block = self.block;
        for i in 0..Self::VOICES {
            if !self.voices[i].active {
                continue;
            }
            self.modulate(i, filter_k);
            let v = &mut self.voices[i];
            v.render(
                &mut self.left,
                &mut self.right,
                &mut self.send,
                0,
                block,
                Some(&self.wobble),
            );
            any = true;
        }
        self.wobble.advance();
        self.lean();
        self.reverb.room = self.room;
        self.reverb
            .process(&self.send, &mut self.left, &mut self.right, block);
        self.cut_l.process(&mut self.left, block);
        self.cut_r.process(&mut self.right, block);
        let mut sum = self.reverb.tail;
        for i in 0..block {
            sum += self.left[i] + self.right[i];
        }
        if sum.is_nan() || sum.is_infinite() {
            self.reset();
            self.left.fill(0.0);
            self.right.fill(0.0);
            any = false;
        }
        let tail = self.reverb.tail > 1e-4;
        self.limiter(block);
        self.clock += block as i64;
        any || tail
    }

    fn limiter(&mut self, frames: usize) {
        let rel = 1.0 / (0.08 * SR as f32);
        for i in 0..frames {
            let pk = jm::max(self.left[i].abs(), self.right[i].abs());
            self.need[self.li] = if pk > Self::CEIL {
                Self::CEIL / pk
            } else {
                1.0
            };
            let mut m = 1.0f32;
            for j in 0..LOOK {
                if self.need[j] < m {
                    m = self.need[j];
                }
            }
            self.min_sum += m - self.mins[self.li];
            self.mins[self.li] = m;
            if self.li == 0 {
                let mut sum = 0.0f32;
                for j in 0..LOOK {
                    sum += self.mins[j];
                }
                self.min_sum = sum;
            }
            let target = self.min_sum / LOOK as f32;
            self.g_now = if target < self.g_now {
                target
            } else {
                self.g_now + (target - self.g_now) * rel
            };
            let o = (self.li + 1) % LOOK;
            let ol = self.dl[o];
            let or2 = self.dr[o];
            self.dl[self.li] = self.left[i];
            self.dr[self.li] = self.right[i];
            self.out[2 * i] = jm::coerce(ol * self.g_now, -1.0, 1.0);
            self.out[2 * i + 1] = jm::coerce(or2 * self.g_now, -1.0, 1.0);
            self.li = o;
        }
    }
}
