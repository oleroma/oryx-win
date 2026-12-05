//! The sources bank v1 did not have: the gel body's modes as tones, the liquid's noise and bubbles,
//! and particle grains. Built never to crackle (`SLOTS.md`, "Never crackle"): every level, pitch
//! and filter moves sample by sample from where it was to where a block wants it, the envelope's
//! gate opens and closes over at least [`GATE_MS`], grains are Hann-windowed, and nothing reaches
//! [`TOP_HZ`].

use super::{Liquid, Modes, Particles};
use crate::jm;
use crate::sound::Play;

const PI: f32 = std::f32::consts::PI;
const SR: f32 = crate::sound::SR as f32;
/// Nothing these sources make goes above this (the synth's `Voice::TOP_HZ`, less a margin).
pub const TOP_HZ: f32 = 11_000.0;
/// The shortest gate edge: a hold opening or closing, a stolen sound fading.
pub const GATE_MS: f32 = 5.0;
/// The shortest attack of a struck sound.
pub const STRIKE_MS: f32 = 1.0;
/// A struck sound's decay when its envelope leaves it to the source.
pub const DEFAULT_DECAY_MS: f32 = 120.0;

/// A small, fast noise (xorshift).
#[derive(Clone, Debug)]
pub struct Noise(u32);

impl Noise {
    pub fn new(seed: u32) -> Self {
        Self(seed | 1)
    }
    /// -1..1.
    pub fn sample(&mut self) -> f32 {
        let mut r = self.0;
        r ^= r << 13;
        r ^= r >> 17;
        r ^= r << 5;
        self.0 = r;
        (r >> 8) as f32 / 8_388_608.0 - 1.0
    }
    /// 0..1.
    pub fn unit(&mut self) -> f32 {
        self.sample() * 0.5 + 0.5
    }
}

/// Attack, decay to a sustain level, release; levels 0..1 of the strike.
#[derive(Clone, Debug)]
pub struct Adsr {
    pub level: f32,
    attack: i32,
    pos: i32,
    from: f32,
    d_mul: f32,
    r_mul: f32,
    released: bool,
    /// The level it settles on after its decay while held or carried (0: it decays away).
    pub sustain: f32,
    swell: f32,
}

impl Default for Adsr {
    fn default() -> Self {
        Self {
            level: 0.0,
            attack: 1,
            pos: 0,
            from: 0.0,
            d_mul: 0.0,
            r_mul: 0.0,
            released: true,
            sustain: 0.0,
            swell: 1.0 - jm::exp(-1.0 / (0.015 * SR)),
        }
    }
}

fn mul(ms: f32) -> f32 {
    jm::exp(-1.0 / (ms.max(0.05) / 1000.0 * SR))
}

impl Adsr {
    /// Starts it again from where it is (a stolen voice's level fades up, never jumps).
    pub fn start(&mut self, attack_ms: f32, decay_ms: f32, release_ms: f32) {
        self.from = self.level;
        self.attack = 1.max((attack_ms / 1000.0 * SR) as i32);
        self.pos = 0;
        self.d_mul = mul(decay_ms);
        self.r_mul = mul(release_ms.max(GATE_MS));
        self.released = false;
    }

    pub fn release(&mut self, ms: Option<f32>) {
        if let Some(ms) = ms {
            self.r_mul = mul(ms.max(GATE_MS));
        }
        self.released = true;
    }

    pub fn released(&self) -> bool {
        self.released
    }

    /// The next sample's level.
    #[inline]
    pub fn step(&mut self) -> f32 {
        if self.released {
            self.level *= self.r_mul;
        } else if self.pos < self.attack {
            self.pos += 1;
            let t = self.pos as f32 / self.attack as f32;
            self.level = self.from + (1.0 - self.from) * (0.5 - 0.5 * jm::cos(PI * t));
        } else {
            let s = jm::coerce(self.sustain, 0.0, 1.0);
            if self.level > s {
                self.level = s + (self.level - s) * self.d_mul;
            } else {
                self.level += (s - self.level) * self.swell;
            }
        }
        self.level
    }

    /// Whether it has faded under hearing for good.
    pub fn done(&self) -> bool {
        self.level < 1e-5 && (self.released || (self.pos >= self.attack && self.sustain <= 0.0))
    }
}

/// A topology-preserving state-variable filter (stable however fast its corner moves).
#[derive(Clone, Debug, Default)]
pub struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    /// One sample through it at `g` (`tan(pi fc / sr)`) and damping `k` (1/Q): its band-pass.
    #[inline]
    pub fn band(&mut self, x: f32, g: f32, k: f32) -> f32 {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        v1
    }
    /// One sample through it: its low-pass.
    #[inline]
    pub fn low(&mut self, x: f32, g: f32, k: f32) -> f32 {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        v2
    }

    pub fn clear(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }
}

/// `g` of the low-pass every noise goes through: 7 kHz.
const NOISE_LP_G: f32 = 0.493_145_4;

fn g_of(hz: f32) -> f32 {
    (PI * jm::coerce(hz, 20.0, TOP_HZ) / SR).tan()
}

/// What a source reads from the sim, each block.
#[derive(Clone, Copy, Debug, Default)]
pub struct World {
    /// The gel body's modes: amplitude, Hz, five times ([`super::mode`]).
    pub modes: [f32; 10],
    pub eddies: f32,
    pub shear: f32,
    pub flow: f32,
}

/// One bubble's chirp: a sine rising as it rings, Hann-windowed.
#[derive(Clone, Copy, Debug, Default)]
pub struct Chirp {
    left: i32,
    len: i32,
    ph: f32,
    hz: f32,
    amp: f32,
}

impl Chirp {
    /// Its next sample, rising as it goes, in a raised-cosine window (none once it has ended).
    fn next(&mut self) -> Option<f32> {
        if self.left <= 0 {
            return None;
        }
        let t = 1.0 - self.left as f32 / self.len as f32;
        let win = 0.5 - 0.5 * jm::cos(2.0 * PI * t);
        self.ph += self.hz * (1.0 + 0.3 * t) / SR;
        if self.ph >= 1.0 {
            self.ph -= 1.0;
        }
        self.left -= 1;
        Some(self.amp * win * jm::sin(2.0 * PI * self.ph))
    }
}

#[derive(Clone, Debug)]
pub enum Kind {
    Modes {
        src: Modes,
        ph: [f32; 5],
        amp: [f32; 5],
        dt: [f32; 5],
    },
    Liquid {
        src: Liquid,
        svf: Svf,
        /// Noise is everywhere: a low-pass keeps it under the top.
        lp: Svf,
        g: f32,
        k: f32,
        chirps: [Chirp; 4],
    },
}

/// A sounding Body modes or Liquid noise sound.
#[derive(Clone, Debug)]
pub struct Tone {
    pub active: bool,
    pub order: i64,
    pub source: i32,
    pub drone: bool,
    pub fading: bool,
    pub env: Adsr,
    pub kind: Kind,
    wait: i32,
    noise: Noise,
    gain: f32,
    g_last: f32,
    gl: f32,
    gr: f32,
    send: f32,
    /// Moved every block by its live slots: level ×, cents +, brightness ×; and its own pitch × and
    /// brightness × from the strike.
    pub mod_level: f32,
    pub mod_cents: f32,
    pub mod_bright: f32,
    pitch: f32,
    bright: f32,
}

impl Tone {
    /// The liquid's band never centres higher than this.
    pub const LIQUID_TOP_HZ: f32 = 6_000.0;

    pub fn new() -> Self {
        Self {
            active: false,
            order: 0,
            source: -1,
            drone: false,
            fading: false,
            env: Adsr::default(),
            kind: Kind::Liquid {
                src: Liquid::default(),
                svf: Svf::default(),
                lp: Svf::default(),
                g: 0.0,
                k: 1.0,
                chirps: [Chirp::default(); 4],
            },
            wait: 0,
            noise: Noise::new(0x2545_F491),
            gain: 0.0,
            g_last: -1.0,
            gl: 0.7,
            gr: 0.7,
            send: 0.0,
            mod_level: 1.0,
            mod_cents: 0.0,
            mod_bright: 1.0,
            pitch: 1.0,
            bright: 1.0,
        }
    }

    pub fn waiting(&self) -> bool {
        self.wait > 0
    }

    /// Starts it: `level` 0..1, `pan` -1..1, `send` into the room, `pitch` and `bright` as ratios,
    /// its envelope in ms; `how` Hold makes it a drone (it rings on at `sustain` while held).
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        &mut self,
        kind: Kind,
        order: i64,
        source: i32,
        level: f32,
        pan: f32,
        send: f32,
        pitch: f32,
        bright: f32,
        env: (f32, f32, f32, f32),
        how: Play,
        delay_ms: f32,
        seed: u32,
    ) {
        let was = self.active && !self.fading;
        self.kind = kind;
        self.order = order;
        self.source = source;
        self.drone = how == Play::Hold;
        self.fading = false;
        self.wait = (delay_ms.max(0.0) / 1000.0 * SR) as i32;
        self.noise = Noise::new(seed.wrapping_mul(2_654_435_761));
        self.gain = level;
        if !was {
            self.g_last = -1.0;
            self.env.level = 0.0;
        }
        let p = jm::coerce(pan, -1.0, 1.0);
        self.gl = jm::cos((p + 1.0) * PI / 4.0);
        self.gr = jm::sin((p + 1.0) * PI / 4.0);
        self.send = jm::coerce(send, 0.0, 1.0);
        self.pitch = pitch;
        self.bright = bright;
        self.mod_level = 1.0;
        self.mod_cents = 0.0;
        self.mod_bright = 1.0;
        let (a, d, s, r) = env;
        let (sustain, attack) = match how {
            Play::Hold => (s, a.max(GATE_MS)),
            Play::Strike => (0.0, a.max(STRIKE_MS)),
        };
        self.env.sustain = sustain;
        self.env.start(attack, d, r);
        self.active = true;
    }

    pub fn release(&mut self, ms: Option<f32>) {
        self.drone = false;
        self.env.release(ms);
    }

    /// Fades it out over [`GATE_MS`] to make room.
    pub fn steal(&mut self) {
        if !self.fading {
            self.fading = true;
            self.env.release(Some(GATE_MS));
        }
    }

    pub fn stop(&mut self) {
        self.active = false;
        self.fading = false;
        self.wait = 0;
        self.env.level = 0.0;
        if let Kind::Liquid { svf, lp, .. } = &mut self.kind {
            svf.clear();
            lp.clear();
        }
    }

    /// Adds a block into `l`, `r` and the room's `rev`.
    pub fn render(&mut self, w: &World, l: &mut [f32], r: &mut [f32], rev: &mut [f32]) {
        let frames = l.len();
        let mut s0 = 0usize;
        if self.wait > 0 {
            if self.wait >= frames as i32 {
                self.wait -= frames as i32;
                return;
            }
            s0 = self.wait as usize;
            self.wait = 0;
        }
        let span = (frames - s0).max(1) as f32;
        let g = self.gain * jm::coerce(self.mod_level, 0.0, 2.0);
        let g0 = if self.g_last < 0.0 { g } else { self.g_last };
        self.g_last = g;
        let g_step = (g - g0) / span;
        let bend = self.pitch * 2f32.powf(jm::coerce(self.mod_cents, -2_400.0, 2_400.0) / 1200.0);
        let bright = jm::coerce(self.bright * self.mod_bright, 0.25, 4.0);
        let mut gi = g0;
        let (gl, gr, send) = (self.gl, self.gr, self.send);
        match &mut self.kind {
            Kind::Modes { src, ph, amp, dt } => {
                // A brighter tone takes on its second harmonic.
                let h2 = jm::coerce((bright - 1.0) * 0.4, 0.0, 0.5);
                let (to_amp, to_dt) = mode_targets(src, w, bend, dt);
                for i in s0..frames {
                    let e = self.env.step();
                    gi += g_step;
                    let f = (i - s0 + 1) as f32 / span;
                    let mut y = 0.0f32;
                    for k in 0..5 {
                        let a = amp[k] + (to_amp[k] - amp[k]) * f;
                        if a <= 0.0 && to_amp[k] <= 0.0 {
                            continue;
                        }
                        let d = dt[k] + (to_dt[k] - dt[k]) * f;
                        ph[k] += d;
                        if ph[k] >= 1.0 {
                            ph[k] -= 1.0;
                        }
                        let x = 2.0 * PI * ph[k];
                        y += a * (jm::sin(x) + h2 * jm::sin(2.0 * x));
                    }
                    let v = 0.5 * y * e * gi;
                    l[i] += v * gl;
                    r[i] += v * gr;
                    rev[i] += v * send;
                }
                *amp = to_amp;
                *dt = to_dt;
            }
            Kind::Liquid {
                src,
                svf,
                lp,
                g: gf,
                k: kf,
                chirps,
            } => {
                // Its band: higher with more eddies and a fizzier grain, wider with more shear.
                let base = 220.0 * 2f32.powf(src.grain as f32 / 100.0 * 4.0);
                let hz = base * 2f32.powf(2.0 * jm::coerce(w.eddies, 0.0, 1.0)) * bend * bright;
                // Kept low enough that the band's skirt stays under the top.
                let to_g = g_of(jm::min(hz, Self::LIQUID_TOP_HZ));
                let q = 6.0 - 5.0 * jm::coerce(w.shear, 0.0, 1.0);
                let to_k = 1.0 / q;
                if *gf <= 0.0 {
                    *gf = to_g;
                    *kf = to_k;
                }
                // Narrow bands pass less noise: bring them back up.
                let make_up = jm::sqrt(q) * 0.8;
                // Bubbles: each block's chance of one more, from the eddies.
                let rate =
                    src.bubbles as f32 / 100.0 * 30.0 * (0.15 + jm::coerce(w.eddies, 0.0, 1.0));
                if self.noise.unit() < rate * frames as f32 / SR {
                    bubble(&mut self.noise, chirps, bend);
                }
                for i in s0..frames {
                    let e = self.env.step();
                    gi += g_step;
                    let f = (i - s0 + 1) as f32 / span;
                    let gg = *gf + (to_g - *gf) * f;
                    let kk = *kf + (to_k - *kf) * f;
                    let n = self.noise.sample();
                    let mut y = lp.low(svf.band(n, gg, kk), NOISE_LP_G, 1.414) * kk * make_up * 3.0;
                    for x in chirps.iter_mut().filter_map(Chirp::next) {
                        y += x;
                    }
                    let v = y * e * gi;
                    l[i] += v * gl;
                    r[i] += v * gr;
                    rev[i] += v * send;
                }
                *gf = to_g;
                *kf = to_k;
            }
        }
        if self.env.done() {
            self.stop();
        }
    }
}

impl Default for Tone {
    fn default() -> Self {
        Self::new()
    }
}

/// One particle grain: a Hann-windowed sine, or noise round its pitch.
#[derive(Clone, Debug, Default)]
pub struct Grain {
    pub active: bool,
    wait: i32,
    pos: i32,
    len: i32,
    ph: f32,
    dt: f32,
    noise: bool,
    rng: u32,
    svf: Svf,
    lp: Svf,
    g: f32,
    gain: f32,
    gl: f32,
    gr: f32,
    send: f32,
}

impl Grain {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        &mut self,
        src: &Particles,
        hz: f32,
        level: f32,
        pan: f32,
        send: f32,
        delay_ms: f32,
        seed: u32,
    ) -> bool {
        let hz = jm::coerce(hz, 40.0, TOP_HZ / 2.0);
        self.active = true;
        self.wait = (delay_ms.max(0.0) / 1000.0 * SR) as i32;
        self.pos = 0;
        self.len = 2.max((src.grain_ms.clamp(2, 200) as f32 / 1000.0 * SR) as i32);
        self.ph = 0.0;
        self.dt = hz / SR;
        self.noise = src.noise;
        self.rng = seed | 1;
        self.svf.clear();
        self.lp.clear();
        self.g = g_of(jm::min(hz, Tone::LIQUID_TOP_HZ));
        self.gain = level * if src.noise { 2.0 } else { 1.0 };
        let p = jm::coerce(pan, -1.0, 1.0);
        self.gl = jm::cos((p + 1.0) * PI / 4.0);
        self.gr = jm::sin((p + 1.0) * PI / 4.0);
        self.send = jm::coerce(send, 0.0, 1.0);
        true
    }

    pub fn render(&mut self, l: &mut [f32], r: &mut [f32], rev: &mut [f32]) {
        let frames = l.len();
        let mut s0 = 0usize;
        if self.wait > 0 {
            if self.wait >= frames as i32 {
                self.wait -= frames as i32;
                return;
            }
            s0 = self.wait as usize;
            self.wait = 0;
        }
        for i in s0..frames {
            if self.pos >= self.len {
                self.active = false;
                return;
            }
            let t = self.pos as f32 / self.len as f32;
            let win = 0.5 - 0.5 * jm::cos(2.0 * PI * t);
            let y = if self.noise {
                let mut x = self.rng;
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                self.rng = x;
                let n = (x >> 8) as f32 / 8_388_608.0 - 1.0;
                let b = self.svf.band(n, self.g, 0.25);
                self.lp.low(b, NOISE_LP_G, 1.414) * 0.25
            } else {
                self.ph += self.dt;
                if self.ph >= 1.0 {
                    self.ph -= 1.0;
                }
                jm::sin(2.0 * PI * self.ph)
            };
            let v = y * win * self.gain;
            l[i] += v * self.gl;
            r[i] += v * self.gr;
            rev[i] += v * self.send;
            self.pos += 1;
        }
    }
}

/// Where each of the modes' five tones heads this block (level, and phase step a sample) from
/// the body's modes in `w`, bent `bend`; a tone with no step yet (`dt`) starts there.
fn mode_targets(src: &Modes, w: &World, bend: f32, dt: &mut [f32; 5]) -> ([f32; 5], [f32; 5]) {
    let up = 2f32.powi(src.transpose.clamp(0, 8));
    let rim_w = jm::min(1.0, src.balance as f32 / 50.0);
    let core_w = jm::min(1.0, (100 - src.balance) as f32 / 50.0);
    let mut to_amp = [0f32; 5];
    let mut to_dt = [0f32; 5];
    for k in 0..5 {
        let hz = w.modes[2 * k + 1] * up * bend;
        let on = src.modes & (1 << k) != 0 && hz > 20.0 && hz * 2.0 < TOP_HZ;
        let weight = if k == 0 { core_w } else { rim_w };
        to_amp[k] = if on {
            jm::coerce(w.modes[2 * k].abs(), 0.0, 1.0) * weight
        } else {
            0.0
        };
        to_dt[k] = if hz > 20.0 {
            jm::min(hz, TOP_HZ / 2.0) / SR
        } else {
            dt[k]
        };
        if dt[k] <= 0.0 {
            dt[k] = to_dt[k];
        }
    }
    (to_amp, to_dt)
}

/// One more bubble in a free chirp, a random size: a bigger one longer and lower.
fn bubble(noise: &mut Noise, chirps: &mut [Chirp], bend: f32) {
    let Some(c) = chirps.iter_mut().find(|c| c.left <= 0) else {
        return;
    };
    let size = noise.unit();
    let len = ((6.0 + 22.0 * size) / 1000.0 * SR) as i32;
    let hz0 = (500.0 + 2_600.0 * (1.0 - size)) * bend;
    if hz0 * 1.3 < TOP_HZ {
        *c = Chirp {
            left: len,
            len,
            ph: 0.0,
            hz: hz0,
            amp: 0.5 * (0.4 + 0.6 * size),
        };
    }
}
