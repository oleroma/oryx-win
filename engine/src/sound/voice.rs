//! One sounding note: its partials, overtones, body, snap and wave, and their envelope.

use super::*;

/// Room for partials: a note's model and overtones, and on the phone's speaker its longer overtone series.
const NP: usize = 18;
/// The partials a note gets on any output but the phone's speaker (as swipely's Kotlin).
const NP_FULL: usize = 10;

/// The slice of a block a note draws: samples `s0..frames`, its pitch bent from `bend0` to `bend`
/// over `span` samples, holding still until `still` and decaying from there.
#[derive(Clone, Copy)]
struct Slice {
    s0: usize,
    frames: usize,
    bend0: f32,
    bend: f32,
    still: usize,
    span: i32,
}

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
    wave: Option<Wave>,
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
    /// Where it plays: on the phone's speaker a low note gets a fuller overtone series.
    pub output: Output,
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
    /// On the phone's speaker: a note under this gets overtones, Hz. The speaker plays a near-pure
    /// tone under about 600 Hz only with its own distortion (a grainy edge); a fuller series of the
    /// note's own overtones, up to [`SPEAKER_TOP_HZ`](Self::SPEAKER_TOP_HZ), carries it where the
    /// speaker plays cleanly, at the same pitch.
    pub const SPEAKER_BELOW_HZ: f32 = 600.0;
    pub const SPEAKER_TOP_HZ: f32 = 1_600.0;
    const SPEAKER_OVERTONES: [f32; 12] = [
        0.5, 0.45, 0.45, 0.42, 0.4, 0.37, 0.34, 0.31, 0.28, 0.25, 0.22, 0.2,
    ];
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
            wave: None,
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
            output: Output::FullRange,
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
        let mut top = if self.wave.is_some() {
            self.osc_hz
        } else {
            0.0
        };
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
        self.order = order;
        self.source = p.source;
        self.drone = false;
        self.base_hold = p.liquid_hold;
        self.liquid_hold = 0.0;
        self.mod_level = 1.0;
        self.mod_cents = 0.0;
        let built = (p.instrument == Instrument::Built).then(|| p.tone.built());
        let built_model = built.as_ref().map(Built::model);
        let m = built_model.as_ref().unwrap_or(model(p.instrument));
        let ratchet = p.instrument == Instrument::Ratchet;
        let r = p.ring.clamp(0, 100);
        let sharp = jm::coerce(p.sharp, 0.0, 1.0);
        self.rng = p.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345) | 1;
        let (ring_k, tone) = if ratchet {
            (
                p.ring_k * 0.2 * 15.0f64.powf(r.min(50) as f64 / 50.0) as f32,
                at_least((r - 50) as f32 / 50.0, 0.0),
            )
        } else {
            (p.ring_k * 2.0f64.powf((r - 50) as f64 / 25.0) as f32, 0.0)
        };
        // How loud it can get at most, so `level` sets its peak.
        let mut bound = 0.0f32;
        let first = self.partials(p, m, ratchet, ring_k, tone, &mut bound);
        let wv = p.instrument.wave();
        let low_w = self.overtones(p, wv, ring_k, first, &mut bound);
        self.body_partial(p, m, ring_k, &mut bound);
        self.snap(m, sharp, &mut bound);
        self.oscillator(p, wv, ring_k, low_w, &mut bound);
        self.envelope(p, m, sharp);
        self.filter(p, sharp);
        self.gain = p.level / jm::max(bound, 0.3) * if self.wave.is_some() { 1.0 } else { 1.4 };
        self.active = true;
    }

    /// The model's partials, each a little off at random (`vary`) and dying off `ring_k` as
    /// fast; `tone` moves a ratchet's toward a tone's. The first's pitch, decay and level.
    #[allow(clippy::too_many_arguments)]
    fn partials(
        &mut self,
        p: &Patch,
        m: &Model,
        ratchet: bool,
        ring_k: f32,
        tone: f32,
        bound: &mut f32,
    ) -> (f32, f32, f32) {
        let sharp = jm::coerce(p.sharp, 0.0, 1.0);
        let vary = p.vary;
        self.parts = 0;
        let mut f0 = 0.0f32;
        let mut tau0 = 0.0f32;
        let mut a0_main = 0.0f32;
        for k in 0..m.ratios.len() {
            if self.parts >= NP_FULL - 1 {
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
            *bound += a;
            if k == 0 {
                f0 = fq;
                tau0 = tau_ms;
                a0_main = a;
            }
        }
        (f0, tau0, a0_main)
    }

    /// Overtones of a low note (below OVERTONES_BELOW_HZ) the model's own partials or its wave
    /// `wv` lack, from the `first` partial's pitch, decay and level. How much they take over.
    fn overtones(
        &mut self,
        p: &Patch,
        wv: Option<Wave>,
        ring_k: f32,
        first: (f32, f32, f32),
        bound: &mut f32,
    ) -> f32 {
        let (f0, tau0, a0_main) = first;
        let osc_hz0 = if matches!(wv, Some(Wave::Sine | Wave::Triangle)) {
            p.hz
        } else {
            0.0
        };
        let low = if f0 > 0.0 { f0 } else { osc_hz0 };
        let (below, series, top, room): (f32, &[f32], f32, usize) = match self.output {
            Output::FullRange => (
                Self::OVERTONES_BELOW_HZ,
                &Self::OVERTONES,
                Self::TOP_HZ,
                NP_FULL,
            ),
            Output::PhoneSpeaker => (
                Self::SPEAKER_BELOW_HZ,
                &Self::SPEAKER_OVERTONES,
                Self::SPEAKER_TOP_HZ,
                NP,
            ),
        };
        let mut low_w = 0.0f32;
        // A built sound has the overtones it is given, and no others.
        let own = p.instrument == Instrument::Built;
        if !own && low > 0.0 && low < below && (wv.is_none() || osc_hz0 > 0.0) {
            let w = jm::coerce((below - low) / (below / 2.0), 0.0, 1.0);
            low_w = w;
            *bound -= a0_main * w * Self::LOW_SHARE;
            let tau_ms = if f0 > 0.0 {
                tau0
            } else {
                Instrument::WAVE_DECAY_MS * ring_k
            };
            for (h, level) in series.iter().enumerate() {
                if self.parts >= room - 1 {
                    break;
                }
                let fq = low * (h + 2) as f32;
                if fq >= top {
                    break;
                }
                let a = level * w;
                self.add(
                    fq,
                    if p.wob_depth > 0.0 {
                        jm::max(tau_ms, p.wob_ring_ms)
                    } else {
                        tau_ms
                    },
                    a,
                );
                *bound += a;
            }
        }
        low_w
    }

    /// The model's body: one low partial, `p.body` loud.
    fn body_partial(&mut self, p: &Patch, m: &Model, ring_k: f32, bound: &mut f32) {
        let vary = p.vary;
        let body_amp = p.body * p.body_k * 1.4;
        if body_amp > 0.0 {
            let fq = p.hz * m.body_ratio * (1.0 + (self.rand() - 0.5) * 0.06 * vary);
            let body_ms = m.body_ms * jm::sqrt(ring_k);
            self.add(fq, body_ms, body_amp);
            *bound += body_amp;
        }
    }

    /// The strike's snap: a short burst, shorter and brighter the sharper.
    fn snap(&mut self, m: &Model, sharp: f32, bound: &mut f32) {
        let sr = self.sr;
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
        *bound += self.snap_amp0 * 0.5;
    }

    /// The wave `wv` played beside the partials, when the instrument has one.
    fn oscillator(
        &mut self,
        p: &Patch,
        wv: Option<Wave>,
        ring_k: f32,
        low_w: f32,
        bound: &mut f32,
    ) {
        let sr = self.sr;
        let vary = p.vary;
        self.wave = wv;
        if self.wave.is_some() {
            self.osc_hz = p.hz * (1.0 + (self.rand() - 0.5) * 0.02 * vary);
            self.osc_ph = 0.0;
            self.osc_a0 = (1.0 + (self.rand() - 0.5) * 0.2 * vary)
                * if self.wave == Some(Wave::Noise) {
                    0.7
                } else {
                    1.0
                };
            self.osc_amp = self.osc_a0;
            let mut ms = Instrument::WAVE_DECAY_MS * ring_k;
            if p.wob_depth > 0.0 {
                ms = jm::max(ms, p.wob_ring_ms);
            }
            self.osc_dec = jm::exp(-1.0 / (jm::max(ms, 0.5) / 1000.0 * sr));
            *bound += self.osc_a0 * (1.0 - low_w * Self::LOW_SHARE);
        }
    }

    /// Its delay, attack, hold and release, glide and wobble.
    fn envelope(&mut self, p: &Patch, m: &Model, sharp: f32) {
        let sr = self.sr;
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
    }

    /// Its low-pass corner, brighter the sharper, and its place left to right.
    fn filter(&mut self, p: &Patch, sharp: f32) {
        let sr = self.sr;
        self.loud = 1.0;
        self.g_last = -1.0;
        self.bend_last = -1.0;
        self.lp = 0.0;
        self.corner = if self.wave.is_some() {
            jm::min(
                if self.wave == Some(Wave::Noise) {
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
        let mut s0 = 0usize;
        if self.wait > 0 {
            if self.wait >= frames as i32 {
                self.wait -= frames as i32;
                return;
            }
            s0 = self.wait as usize;
            self.wait = 0;
        }
        let bend = self.bend(follower);
        let bend0 = if self.bend_last < 0.0 {
            bend
        } else {
            self.bend_last
        };
        self.bend_last = bend;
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
        let b = Slice {
            s0,
            frames,
            bend0,
            bend,
            still,
            span,
        };
        if let Some(w) = self.wave {
            total += self.oscillate(w, b);
        }
        for k in 0..self.parts {
            total += self.ring(k, b);
        }
        if self.snap_left > 0 {
            self.snap_noise(s0, frames);
        }
        self.mix(l, r, rev, off, b);
        self.glide =
            1.0 + (self.glide - 1.0) * (self.glide_mul as f64).powf((frames - s0) as f64) as f32;
        if self.snap_left <= 0
            && (total * self.rel_gain * self.gain * self.mod_level < 1e-5 || self.rel_gain < 1e-5)
        {
            self.active = false;
        }
    }

    /// How far its pitch is bent this block: its glide, the wobble `follower`'s bend and
    /// vibrato (and its tremolo into `loud`), and the cents it's modulated by.
    fn bend(&mut self, follower: Option<&WobbleFollower>) -> f32 {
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
        bend
    }

    /// Partial `k` rung into `tmp` over the slice `b`; it decays from `b.still` on (to its hold, and swelling toward the
    /// liquid's). Its level at the end.
    fn ring(&mut self, k: usize, b: Slice) -> f32 {
        let Slice {
            s0,
            frames,
            bend0,
            bend,
            still,
            span,
        } = b;
        let sr = self.sr;
        let moving = (bend - bend0).abs() > 1e-5;
        let swell = self.swell;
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
        a
    }

    /// The strike's snap into `tmp`: noise, filtered and dying away.
    fn snap_noise(&mut self, s0: usize, frames: usize) {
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

    /// `tmp` filtered (a wave's two-pole, the partials' one-pole), shaped by the attack and
    /// release, its gain eased over the block, into `l`, `r` and `rev` from `off`.
    fn mix(&mut self, l: &mut [f32], r: &mut [f32], rev: &mut [f32], off: usize, b: Slice) {
        let Slice {
            s0, frames, span, ..
        } = b;
        let sr = self.sr;
        let k = jm::min(self.lp_base * self.filter_k, 1.0);
        let g = self.gain * self.loud * self.mod_level;
        let g0 = if self.g_last < 0.0 { g } else { self.g_last };
        let g_step = (g - g0) / span as f32;
        let mut gi = g0;
        self.g_last = g;
        let mut o = off + s0;
        let two = self.wave.is_some();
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
    }

    /// The plain wave `w` into `tmp` over the slice `b`. Its level at the end.
    fn oscillate(&mut self, w: Wave, b: Slice) -> f32 {
        let Slice {
            s0,
            frames,
            bend0,
            bend,
            still,
            span,
        } = b;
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
        let swell = self.swell;
        for i in s0..frames {
            let v = match w {
                Wave::Sine => jm::sin(2.0 * PI * ph),
                Wave::Triangle => 1.0 - 4.0 * (ph - 0.5).abs(),
                Wave::Square => {
                    let mut q = if ph < 0.5 { 1.0 } else { -1.0 };
                    q += blep(ph, dt);
                    let mut h = ph + 0.5;
                    if h >= 1.0 {
                        h -= 1.0;
                    }
                    q -= blep(h, dt);
                    q * 0.8
                }
                Wave::Saw => (2.0 * ph - 1.0 - blep(ph, dt)) * 0.8,
                Wave::Noise => self.rand() * 2.0 - 1.0,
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
        if self.wave.is_some() {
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
