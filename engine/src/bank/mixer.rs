//! The bank v2 mixer: plays a [`Bank`] from the sim's events and quantities. Synth sounds are the
//! v1 [`Voice`]s (so a carried-over bank sounds as v1 did), the other sources are [`Tone`]s and
//! [`Grain`]s; all of it through the same room, low cut and limiter as v1's [`SynthMixer`].
//!
//! The app feeds it as it feeds v1 (`follow`, `liquid`, `churn`, `event`), plus the gel body's modes
//! ([`BankMixer::modes`]), the menu moments ([`BankMixer::menu`]) and the click's notes
//! ([`BankMixer::click`], from [`crate::click`]).

use super::sources::{Grain, Kind, Tone, World};
use super::*;
use crate::body::GelBody;
use crate::feedback::{event as ev, signal as sig};
use crate::jm;
use crate::sound::{
    fill_patch, fx, param, Edge, LowCut, Patch, Play, Reverb, State, SynthMixer, Trigger, Voice,
    WobbleFollower, MAX_BLOCK, SR,
};

const LOOK: usize = 48;
const SOUNDS: usize = MAX_SOUNDS;
/// The states whose start and stop can strike.
const STATES: usize = State::ALL.len();

/// v2 slot `k`'s v1 param.
fn param_of(k: usize) -> i32 {
    match k {
        slot::SUSTAIN => param::HOLD,
        slot::LEVEL => param::LEVEL,
        slot::PITCH => param::PITCH,
        slot::BRIGHTNESS => param::BRIGHTNESS,
        slot::DECAY => param::DECAY,
        slot::PAN => param::PAN,
        _ => param::REVERB,
    }
}

/// A sound's drone: the voice or the tone that holds it, by its start order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drone {
    Voice { v: usize, order: i64 },
    Tone { t: usize, order: i64 },
}

/// A sound `play` starts: which one, what of it plays, how loud, when, and how.
struct Start {
    i: usize,
    source: Source,
    level_pct: i32,
    reverb_pct: i32,
    env: Env,
    /// How loud, 0..1 (the sound's level, the goo's level and the volume).
    level: f32,
    delay_ms: f32,
    /// A random number for this start, 0..1.
    r: f32,
    how: Play,
}

/// The bank v2 mixer.
#[derive(Clone, Debug)]
pub struct BankMixer {
    pub block: usize,
    pub wobble: WobbleFollower,
    pub voices: Vec<Voice>,
    pub tones: Vec<Tone>,
    pub grains: Vec<Grain>,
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
    pub viscosity: f32,
    pub settle_ms: f32,
    bank: Bank,
    clock: i64,
    last_at: [i64; SOUNDS],
    drones: [Option<Drone>; SOUNDS],
    gate: [bool; SOUNDS],
    quiet: [i32; SOUNDS],
    edge_state: [[Edge; STATES]; SOUNDS],
    edge_peak: [[f32; STATES]; SOUNDS],
    grain_tokens: [f32; SOUNDS],
    smooth: [f32; SynthMixer::LIVE],
    smooth_k: f32,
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
    modes_to: [f32; 10],
    modes: [f32; 10],
    seen_kicks: i32,
    tight: f32,
    rng: i32,
    sway_last: f32,
    dl: [f32; LOOK],
    dr: [f32; LOOK],
    need: [f32; LOOK],
    mins: [f32; LOOK],
    min_sum: f32,
    li: usize,
    g_now: f32,
}

impl Default for BankMixer {
    fn default() -> Self {
        Self::new(192)
    }
}

impl BankMixer {
    pub const VOICES: usize = SynthMixer::VOICES;
    pub const TONES: usize = 8;
    pub const GRAINS: usize = 32;
    pub const CEIL: f32 = SynthMixer::CEIL;
    /// A synth sound's plain wave (sine .. saw) is never struck or bent above this, Hz.
    pub const TOP_HZ: f32 = 11_000.0;
    /// Blocks a hold's quantity stays off before its drone lets go (v1's `DRONE_QUIET`).
    pub const QUIET: i32 = SynthMixer::DRONE_QUIET;
    /// A new bank's old sounds, and a stolen tone, fade over this.
    pub const STEAL_FADE_MS: f32 = SynthMixer::STEAL_FADE_MS;

    pub fn new(block: usize) -> Self {
        let block = block.clamp(1, MAX_BLOCK);
        let b = block as i32;
        Self {
            block,
            wobble: WobbleFollower::new(b as f32 / SR as f32),
            voices: vec![Voice::default(); Self::VOICES],
            tones: vec![Tone::new(); Self::TONES],
            grains: vec![Grain::default(); Self::GRAINS],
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
            viscosity: fx::WATER_VISCOSITY,
            settle_ms: fx::DEFAULT_SETTLE_MS,
            bank: Bank::default(),
            clock: 0,
            last_at: [i64::MIN / 2; SOUNDS],
            drones: [None; SOUNDS],
            gate: [false; SOUNDS],
            quiet: [0; SOUNDS],
            edge_state: [[Edge::Unknown; STATES]; SOUNDS],
            edge_peak: [[0.0; STATES]; SOUNDS],
            grain_tokens: [0.0; SOUNDS],
            smooth: [0.0; SynthMixer::LIVE],
            smooth_k: 1.0 - jm::exp((-b) as f32 * 1000.0 / SR as f32 / SynthMixer::SMOOTH_SOFT_MS),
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
            liquid_k: 1.0 - jm::exp((-b) as f32 * 1000.0 / SR as f32 / SynthMixer::LIQUID_MS),
            modes_to: [0.0; 10],
            modes: [0.0; 10],
            seen_kicks: -1,
            tight: 1.0,
            rng: 0x1B87_3593,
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

    pub fn bank(&self) -> &Bank {
        &self.bank
    }

    /// A new bank: what each sound was doing belonged to the old one, so it fades out.
    pub fn set_bank(&mut self, mut bank: Bank) {
        bank.sounds.truncate(SOUNDS);
        self.bank = bank;
        for v in self.voices.iter_mut() {
            if v.active && v.source >= 0 {
                v.drone = false;
                v.release(Some(Self::STEAL_FADE_MS));
            }
        }
        for t in self.tones.iter_mut() {
            if t.active {
                t.release(Some(Self::STEAL_FADE_MS));
            }
        }
        self.last_at = [i64::MIN / 2; SOUNDS];
        self.drones = [None; SOUNDS];
        self.gate = [false; SOUNDS];
        self.quiet = [0; SOUNDS];
        self.edge_state = [[Edge::Unknown; STATES]; SOUNDS];
        self.grain_tokens = [0.0; SOUNDS];
    }

    /// A bank as saved (v2, or v1 carried over); false, and the bank kept, when it can't be read.
    pub fn set_bank_json(&mut self, text: &str) -> bool {
        match Bank::from_json(text) {
            Some(b) => {
                self.set_bank(b);
                true
            }
            None => false,
        }
    }

    fn random(&mut self) -> f32 {
        self.rng = self.rng.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (((self.rng as u32) >> 8) & 0xFFFF) as f32 / 65_536.0
    }

    // ---- What the sim says ----

    pub fn liquid(&mut self, energy: f32, flow: f32, side: f32) {
        let c = |x: f32, lo: f32| {
            if x.is_nan() {
                0.0
            } else {
                jm::coerce(x, lo, 1.0)
            }
        };
        self.stir_to = c(energy, 0.0);
        self.flow_to = c(flow, 0.0);
        self.side_to = c(side, -1.0);
        if energy == 0.0 && flow == 0.0 {
            self.churn(0.0, 0.0);
            self.finger_to = 0.0;
        }
    }

    pub fn churn(&mut self, eddies: f32, shear: f32) {
        let c = |x: f32| {
            if x.is_nan() {
                0.0
            } else {
                jm::coerce(x, 0.0, 1.0)
            }
        };
        self.eddies_to = c(eddies);
        self.shear_to = c(shear);
    }

    /// The engine's signals of a frame `age_s` seconds old ([`crate::feedback::signal`]'s places).
    pub fn follow(&mut self, s: &[f32], age_s: f32) {
        if s.len() < sig::N {
            return;
        }
        self.liquid(s[sig::ENERGY], s[sig::FLOW], s[sig::SIDE]);
        self.churn(s[sig::EDDIES], s[sig::SHEAR]);
        let fs = s[sig::FINGER] / SynthMixer::FINGER_FAST;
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

    /// The gel body's modes now ([`GelBody::modes`]: amplitude, Hz, for core, rim, three lobes,
    /// four lobes, breathing).
    pub fn modes(&mut self, m: &[f32; 10]) {
        for (k, x) in m.iter().enumerate() {
            self.modes_to[k] = if x.is_finite() {
                jm::coerce(*x, 0.0, if k % 2 == 0 { 4.0 } else { 2_000.0 })
            } else {
                0.0
            };
        }
    }

    /// One of the engine's events ([`crate::feedback::event`]).
    pub fn event(&mut self, kind: i32, delay_ms: f32, size: f32, way: f32) {
        let trig = match kind {
            ev::SNAP => Trigger::Snap,
            ev::LANDING => Trigger::Landing,
            ev::RIM => Trigger::Rim,
            ev::GLINT => Trigger::Flash,
            ev::WALL => Trigger::Wall,
            _ => return,
        };
        let snap = kind == ev::SNAP;
        if snap {
            // A new snap foretells its own landing and rim: the old ones not yet sounding go.
            for v in self.voices.iter_mut() {
                if !v.active || !v.waiting() || v.source < 0 {
                    continue;
                }
                if let Some(s) = self.bank.sounds.get(v.source as usize) {
                    if s.strike.contains(&Trigger::Landing) || s.strike.contains(&Trigger::Rim) {
                        v.stop();
                    }
                }
            }
        }
        let size = if size.is_nan() { 1.0 } else { size };
        let (sz, kick) = if snap {
            (size / GelBody::MAX_GAIN, size)
        } else {
            (size, 1.0)
        };
        let way = if way.is_nan() { 0.0 } else { way };
        self.strike_all(trig, delay_ms, sz, kick, way);
    }

    /// A menu moment: 0 an item picked, 1 into an item, 2 an action runs; `size` how fast (0..1),
    /// `kick` the snap's, `place` where across the screen (-1..1). The click's own notes come
    /// through [`Self::click`].
    pub fn menu(&mut self, kind: i32, size: f32, kick: f32, place: f32) {
        let trig = match kind {
            0 => Trigger::Pick,
            1 => Trigger::Open,
            2 => Trigger::Run,
            _ => return,
        };
        self.strike_all(trig, 0.0, size, kick, place);
    }

    fn strike_all(&mut self, trig: Trigger, delay_ms: f32, size: f32, kick: f32, place: f32) {
        let n = self.bank.sounds.len();
        for i in 0..n {
            let s = &self.bank.sounds[i];
            if !s.on || s.is_click() || !s.strike.contains(&trig) {
                continue;
            }
            self.play(i, delay_ms, size, kick, place, Play::Strike);
        }
    }

    /// One of the click's notes (`p` as [`crate::click`] makes it) on menu moment `kind` (0 pick, 1
    /// open, 2 run): played as the bank's click sound, shaped by its slots. `None` when the bank's
    /// click is off for that moment (or it has none).
    pub fn click(&mut self, p: &mut Patch, kind: i32) -> Option<usize> {
        let trig = match kind {
            0 => Trigger::Pick,
            1 => Trigger::Open,
            2 => Trigger::Run,
            _ => return None,
        };
        let i = self
            .bank
            .sounds
            .iter()
            .position(|s| s.on && s.is_click() && s.strike.contains(&trig))?;
        p.source = i as i32;
        p.level *= self.bank.sounds[i].level.clamp(0, 100) as f32 / 100.0;
        self.start_synth(p, i)
    }

    // ---- Playing ----

    /// The raw value of quantity `q` for a note being struck as `p`.
    fn strike_value(&self, q: i32, p: &Patch) -> f32 {
        match q {
            signal::KICK => p.kick,
            signal::SIZE => p.size,
            signal::PLACE => p.place,
            signal::VISCOSITY => p.viscosity,
            signal::DAMPING => p.settle_ms,
            signal::TENSION => self.tight,
            _ => self.live_value(q),
        }
    }

    /// The raw live values, as v1's (`SynthMixer::raw_live`): stir, flow, eddies, shear, swing,
    /// rim, finger, wobble.
    fn raw_live(&self, i: usize) -> f32 {
        match i {
            0 => self.stir,
            1 => self.flow,
            2 => self.eddies,
            3 => self.shear,
            4 => self.wobble.bend,
            5 => self.wobble.trem,
            6 => self.finger,
            _ => jm::coerce(jm::hypot(self.wobble.core, self.wobble.core_c), 0.0, 1.0),
        }
    }

    /// Live quantity `q` as a slot reads it: the liquid's and the finger's with v1's soft lag, the
    /// body's as they are (they move smoothly already).
    fn live_value(&self, q: i32) -> f32 {
        let i = (q - signal::STIR) as usize;
        match q {
            signal::STIR | signal::FLOW | signal::EDDIES | signal::SHEAR | signal::FINGER => {
                self.smooth[i]
            }
            signal::SWING | signal::RIM | signal::WOBBLE => self.raw_live(i),
            _ => 0.0,
        }
    }

    /// A hold's quantity (v1's `drone_value`: the shear falls back on the stir).
    fn hold_value(&self, q: i32) -> f32 {
        match q {
            signal::SHEAR => {
                if self.shear > 0.0 {
                    self.shear
                } else {
                    self.stir
                }
            }
            signal::EDDIES => self.eddies,
            signal::FLOW => self.flow,
            signal::STIR => self.stir,
            signal::WOBBLE => self.raw_live(7),
            signal::FINGER => self.finger,
            _ => 0.0,
        }
    }

    /// `p` shaped as sound `i`'s strike-time drivers say.
    fn shape_strike(&self, p: &mut Patch, i: usize) {
        let s = &self.bank.sounds[i];
        for k in 0..slot::N {
            for d in &s.slots[k] {
                if slot::live(k) && !quantity_static(d.d) {
                    continue;
                }
                if d.amt == 0 {
                    continue;
                }
                let v = self.strike_value(d.d, p);
                let (shift, x) = fx::reading(d.d, v);
                fx::strike_by(p, param_of(k), d.amt as f32 / 100.0, shift, d.range(x));
            }
        }
    }

    /// Sound `i`'s live drivers now: level ×, cents +, brightness ×, sustain +.
    fn live_mods(&self, i: usize) -> [f32; 4] {
        let mut m = [1.0f32, 0.0, 1.0, 0.0];
        let Some(s) = self.bank.sounds.get(i) else {
            return m;
        };
        for k in 0..slot::N {
            if !slot::live(k) {
                continue;
            }
            for d in &s.slots[k] {
                if quantity_static(d.d) || d.amt == 0 {
                    continue;
                }
                let (shift, x) = fx::reading(d.d, self.live_value(d.d));
                fx::live_by(&mut m, param_of(k), d.amt as f32 / 100.0, shift, d.range(x));
            }
        }
        m
    }

    /// Strikes `p` on a free voice (or the faintest fading one, or the oldest), its sound's
    /// strike-time drivers first; as v1's `SynthMixer::start`.
    fn start_synth(&mut self, p: &mut Patch, i: usize) -> Option<usize> {
        self.shape_strike(p, i);
        if p.instrument.wave().is_some() {
            let from = if p.glide_from_hz > p.hz {
                p.glide_from_hz / p.hz
            } else {
                1.0
            };
            let most = Self::TOP_HZ / from;
            if p.hz > most {
                p.glide_from_hz *= most / p.hz;
                p.hz = most;
            }
        }
        let wob_fx = self.bank.sounds[i]
            .slots
            .iter()
            .flatten()
            .any(|d| d.amt != 0 && (d.d == signal::SWING || d.d == signal::RIM));
        let mut pick = None;
        let mut faintest: Option<usize> = None;
        let mut oldest: Option<usize> = None;
        for (k, v) in self.voices.iter().enumerate() {
            if !v.active {
                pick = Some(k);
                break;
            }
            if v.drone {
                continue;
            }
            if v.fading {
                if faintest.is_none_or(|f| v.fade() < self.voices[f].fade()) {
                    faintest = Some(k);
                }
            } else if oldest.is_none_or(|o| v.order < self.voices[o].order) {
                oldest = Some(k);
            }
        }
        let k = pick.or(faintest).or(oldest)?;
        self.order += 1;
        self.voices[k].start(p, self.order);
        if p.wob_alone && p.delay_ms <= 0.0 && (self.voices[k].wobbles() || wob_fx) {
            self.wobble.alone(p.wob_hz, p.wob_settle_ms);
        }
        Some(k)
    }

    /// Plays sound `i`, struck or held as its hold's drone. Returns whether it sounds.
    fn play(
        &mut self,
        i: usize,
        delay_ms: f32,
        size: f32,
        kick: f32,
        place: f32,
        how: Play,
    ) -> bool {
        let due = self.now_ms() + delay_ms as i64;
        let (gap, chance) = (self.bank.sounds[i].gap, self.bank.sounds[i].chance);
        if how == Play::Strike {
            if due - self.last_at[i] < gap as i64 {
                return false;
            }
            if chance < 100 && self.random() * 100.0 >= chance as f32 {
                return false;
            }
        }
        self.last_at[i] = due;
        let r = self.random();
        let x = &self.bank.sounds[i];
        let start = Start {
            i,
            source: x.source,
            level_pct: x.level,
            reverb_pct: x.reverb,
            env: x.env,
            level: x.level.clamp(0, 100) as f32 / 100.0
                * crate::tune::get(crate::tune::K::GOO_LEVEL)
                * self.volume,
            delay_ms,
            r,
            how,
        };
        let p = Patch {
            source: i as i32,
            delay_ms: delay_ms.max(0.0),
            size: jm::coerce(size, 0.0, 1.5),
            kick,
            place: jm::coerce(place, -1.0, 1.0),
            viscosity: self.viscosity,
            settle_ms: self.settle_ms,
            ..Patch::default()
        };
        match start.source {
            Source::Synth(syn) => self.play_synth(p, syn, &start),
            Source::Particles(src) => self.play_grain(p, src, &start),
            Source::Modes(_) | Source::Liquid(_) => self.play_tone(p, &start),
        }
    }

    /// A sound as a synth voice (v1's): `p` filled from its settings, and its drone held.
    fn play_synth(&mut self, mut p: Patch, syn: Synth, s: &Start) -> bool {
        let Notes::Instrument(instrument) = syn.notes else {
            return false;
        };
        let env = s.env;
        let v1 = crate::sound::Sound {
            on: true,
            trigger: Some(Trigger::Pick),
            instrument,
            hz: syn.hz,
            sharp_pct: syn.sharp,
            ring_level: syn.ring,
            body_pct: syn.body,
            attack_ms: env.a,
            release_ms: env.r,
            glide_pct: syn.glide,
            glide_ms: syn.glide_ms,
            level_pct: s.level_pct,
            reverb_pct: s.reverb_pct,
            vary_pct: syn.vary,
            pentatonic: syn.penta,
            chance_pct: 100,
            gap_ms: 0,
            effects: Vec::new(),
            gate_pct: 3,
        };
        let keep = p;
        fill_patch(&mut p, &v1, s.r);
        p.source = keep.source;
        p.delay_ms = keep.delay_ms;
        p.size = keep.size;
        p.kick = keep.kick;
        p.place = keep.place;
        p.viscosity = keep.viscosity;
        p.settle_ms = keep.settle_ms;
        p.level *= self.volume;
        if env.d > 0 {
            p.ring_k = env.d as f32 / crate::sound::main_decay_ms(instrument, syn.ring);
        }
        let held = s.how == Play::Hold;
        if held {
            p.hold = env.s.clamp(0, 100) as f32 / 100.0;
            p.attack_ms = jm::max(p.attack_ms, SynthMixer::DRONE_ATTACK_MS);
            p.release_ms = jm::max(p.release_ms, SynthMixer::DRONE_ATTACK_MS);
        }
        let Some(v) = self.start_synth(&mut p, s.i) else {
            return false;
        };
        self.voices[v].drone = held;
        if held {
            let order = self.voices[v].order;
            self.drones[s.i] = Some(Drone::Voice { v, order });
        }
        true
    }

    /// A sound as grains, at most as many a second as its density. Grains are only struck.
    fn play_grain(&mut self, mut p: Patch, src: Particles, s: &Start) -> bool {
        if s.how == Play::Hold {
            return false;
        }
        let i = s.i;
        // Grains a second, at most: a bucket that fills at the density.
        if self.grain_tokens[i] < 1.0 {
            return false;
        }
        self.grain_tokens[i] -= 1.0;
        p.level = s.level;
        p.hz = src.hz as f32;
        p.pan = 0.0;
        p.reverb = s.reverb_pct as f32 / 100.0;
        self.shape_strike(&mut p, i);
        let m = self.live_mods(i);
        let hz = p.hz * 2f32.powf(m[1] / 1200.0);
        let lv = p.level * jm::coerce(m[0], 0.0, 2.0);
        let seed = (s.r * 65_536.0) as u32 + 1;
        match self.grains.iter_mut().find(|g| !g.active) {
            Some(g) => g.start(&src, hz, lv, p.pan, p.reverb, s.delay_ms, seed),
            None => false,
        }
    }

    /// A sound as a tone (modes or liquid), struck or held as a drone.
    fn play_tone(&mut self, mut p: Patch, s: &Start) -> bool {
        let (i, env) = (s.i, s.env);
        p.level = s.level;
        p.hz = 1.0;
        p.sharp = 0.5;
        p.pan = 0.0;
        p.reverb = s.reverb_pct as f32 / 100.0;
        self.shape_strike(&mut p, i);
        let kind = match s.source {
            Source::Modes(m) => Kind::Modes {
                src: m,
                ph: [0.0; 5],
                amp: [0.0; 5],
                dt: [0.0; 5],
            },
            Source::Liquid(l) => Kind::Liquid {
                src: l,
                svf: Default::default(),
                lp: Default::default(),
                g: 0.0,
                k: 1.0,
                chirps: Default::default(),
            },
            _ => unreachable!(),
        };
        let decay = if env.d > 0 {
            env.d as f32
        } else {
            super::sources::DEFAULT_DECAY_MS
        } * p.ring_k;
        let sustain = match s.how {
            Play::Hold => env.s.clamp(0, 100) as f32 / 100.0,
            Play::Strike => 0.0,
        };
        let carry = p.liquid_hold / fx::HOLD_K;
        let Some(t) = self.free_tone() else {
            return false;
        };
        self.order += 1;
        let order = self.order;
        let tone = &mut self.tones[t];
        tone.start(
            kind,
            order,
            i as i32,
            p.level,
            p.pan,
            p.reverb,
            p.hz,
            1.0 + (p.sharp - 0.5) * 2.0,
            (env.a as f32, decay, sustain, env.r as f32),
            s.how,
            s.delay_ms,
            (s.r * 65_536.0) as u32 + 7,
        );
        match s.how {
            Play::Strike => tone.env.sustain = jm::coerce(carry, 0.0, 1.0),
            Play::Hold => self.drones[i] = Some(Drone::Tone { t, order }),
        }
        true
    }

    /// A tone to start: a free one, else the faintest fading one, else the oldest struck one.
    fn free_tone(&mut self) -> Option<usize> {
        if let Some(k) = self.tones.iter().position(|t| !t.active) {
            return Some(k);
        }
        let mut best: Option<usize> = None;
        for (k, t) in self.tones.iter().enumerate() {
            if t.drone {
                continue;
            }
            if best.is_none_or(|b| {
                let o = &self.tones[b];
                (t.fading, -t.env.level, -t.order) > (o.fading, -o.env.level, -o.order)
            }) {
                best = Some(k);
            }
        }
        best
    }

    /// Whether sound `i`'s drone still sounds.
    fn drone_alive(&self, i: usize) -> bool {
        match self.drones[i] {
            Some(Drone::Voice { v, order }) => {
                let x = &self.voices[v];
                x.active && x.order == order && x.source == i as i32 && x.drone
            }
            Some(Drone::Tone { t, order }) => {
                let x = &self.tones[t];
                x.active && x.order == order && x.source == i as i32 && x.drone
            }
            None => false,
        }
    }

    fn release_drone(&mut self, i: usize) {
        match self.drones[i] {
            Some(Drone::Voice { v, .. }) => {
                self.voices[v].drone = false;
                self.voices[v].release(None);
            }
            Some(Drone::Tone { t, .. }) => self.tones[t].release(None),
            None => {}
        }
        self.drones[i] = None;
    }

    /// Each sound's hold: its gate on at its Starts at, off under 0.7 of it (and then, as v1's
    /// drones, only after [`Self::QUIET`] blocks off).
    fn holds(&mut self) {
        let n = self.bank.sounds.len();
        for i in 0..n {
            if self.drones[i].is_some() && !self.drone_alive(i) {
                self.drones[i] = None;
            }
            let (on_, hold) = (self.bank.sounds[i].on, self.bank.sounds[i].hold);
            let Some(h) = hold.filter(|_| on_) else {
                if self.drones[i].is_some() {
                    self.release_drone(i);
                }
                self.gate[i] = false;
                continue;
            };
            let x = self.hold_value(h.d);
            let at = h.at.clamp(1, 95) as f32 / 100.0;
            let on = if self.gate[i] {
                x >= at * SynthMixer::EDGE_BACK
            } else {
                x >= at
            };
            self.gate[i] = on;
            if on {
                self.quiet[i] = 0;
                if self.drones[i].is_none() {
                    let side = self.side;
                    self.play(i, 0.0, x, 1.0, side, Play::Hold);
                }
            } else if self.drones[i].is_some() {
                self.quiet[i] += 1;
                if self.quiet[i] >= Self::QUIET {
                    self.release_drone(i);
                }
            }
        }
    }

    /// The states' starts and stops in each sound's Strike (as v1's `edges`).
    fn edges(&mut self) {
        let n = self.bank.sounds.len();
        for i in 0..n {
            for (st, state) in State::ALL.into_iter().enumerate() {
                let (on_, starts, stops, at) = {
                    let s = &self.bank.sounds[i];
                    (
                        s.on,
                        s.strike.contains(&Trigger::Starts(state)),
                        s.strike.contains(&Trigger::Ends(state)),
                        s.edge_at,
                    )
                };
                if !on_ || !(starts || stops) {
                    self.edge_state[i][st] = Edge::Unknown;
                    continue;
                }
                let x = self.hold_value(state_quantity(state));
                let gate = at.clamp(1, 95) as f32 / 100.0;
                let was = self.edge_state[i][st];
                let on = if was == Edge::On {
                    x >= gate * SynthMixer::EDGE_BACK
                } else {
                    x >= gate
                };
                if on {
                    self.edge_peak[i][st] = if was == Edge::On {
                        jm::max(self.edge_peak[i][st], x)
                    } else {
                        x
                    };
                }
                self.edge_state[i][st] = if on { Edge::On } else { Edge::Off };
                if was == Edge::Unknown || (was == Edge::On) == on {
                    continue;
                }
                if (on && starts) || (!on && stops) {
                    let size = if on { x } else { self.edge_peak[i][st] };
                    let side = self.side;
                    self.play(i, 0.0, size, 1.0, side, Play::Strike);
                }
            }
        }
    }

    /// Bubbles in the eddies strike the sounds on `bubble` (as v1's).
    fn bubbles(&mut self) {
        let e = self.eddies;
        if e < SynthMixer::BUBBLE_GATE {
            return;
        }
        let n = self.bank.sounds.len();
        for i in 0..n {
            let s = &self.bank.sounds[i];
            if !s.on || s.is_click() || !s.strike.contains(&Trigger::Bubble) {
                continue;
            }
            if self.random()
                >= crate::tune::get(crate::tune::K::BUBBLES_HZ) * e * self.block as f32 / SR as f32
            {
                continue;
            }
            let size = self.random() * (0.5 + 0.5 * e);
            let place = self.random() * 2.0 - 1.0;
            self.play(i, 0.0, size, 1.0, place, Play::Strike);
        }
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
                if oldest.is_none_or(|o| v.order < self.voices[o].order) {
                    oldest = Some(i);
                }
            }
            match oldest {
                Some(o) if count > cap => self.voices[o].steal(),
                _ => break,
            }
        }
        let cap = (self.max_voices.clamp(1, Self::TONES as i32 - 2)) as usize;
        loop {
            let live: Vec<usize> = (0..Self::TONES)
                .filter(|k| {
                    let t = &self.tones[*k];
                    t.active && !t.fading && !t.waiting() && !t.drone && !t.env.released()
                })
                .collect();
            if live.len() <= cap {
                break;
            }
            let o = *live.iter().min_by_key(|k| self.tones[**k].order).unwrap();
            self.tones[o].steal();
        }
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

    /// Every held click note lets go (the holds hold on).
    pub fn release_held(&mut self) {
        for v in self.voices.iter_mut() {
            if v.active && v.held && !v.drone {
                v.release(None);
            }
        }
    }

    /// Ends every sound at once and empties the room and the limiter.
    pub fn reset(&mut self) {
        for v in self.voices.iter_mut() {
            v.stop();
        }
        for t in self.tones.iter_mut() {
            t.stop();
        }
        for g in self.grains.iter_mut() {
            g.active = false;
        }
        self.wobble.reset();
        self.seen_kicks = -1;
        self.stir = 0.0;
        self.flow = 0.0;
        self.side = 0.0;
        self.eddies = 0.0;
        self.shear = 0.0;
        self.finger = 0.0;
        self.modes = [0.0; 10];
        self.modes_to = [0.0; 10];
        self.sway_last = 0.0;
        self.drones = [None; SOUNDS];
        self.gate = [false; SOUNDS];
        self.quiet = [0; SOUNDS];
        self.edge_state = [[Edge::Unknown; STATES]; SOUNDS];
        self.smooth = [0.0; SynthMixer::LIVE];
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

    /// Mixes one block into [`out`](Self::out), the synth voices' brightness opened `filter_k` of
    /// the way; true while anything sounds.
    pub fn render(&mut self, filter_k: f32) -> bool {
        self.ease();
        self.holds();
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
            if self.voices[i].active {
                self.render_voice(i, filter_k);
                any = true;
            }
        }
        let world = World {
            modes: self.modes,
            eddies: self.eddies,
            shear: self.shear,
            flow: self.flow,
        };
        for i in 0..Self::TONES {
            if self.tones[i].active {
                self.render_tone(i, &world);
                any = true;
            }
        }
        for g in self.grains.iter_mut() {
            if g.active {
                g.render(
                    &mut self.left[..block],
                    &mut self.right[..block],
                    &mut self.send[..block],
                );
                any = true;
            }
        }
        self.finish(any)
    }

    /// The liquid's and the body's signals eased toward where they head, and the grains'
    /// buckets filled.
    fn ease(&mut self) {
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
        for i in 0..SynthMixer::LIVE {
            let x = self.raw_live(i);
            self.smooth[i] += (x - self.smooth[i]) * self.smooth_k;
        }
        for i in 0..10 {
            // The modes come at the frame rate: a soft lag so a frame's step is no step here.
            self.modes[i] += (self.modes_to[i] - self.modes[i]) * k;
        }
        let dt_s = self.block as f32 / SR as f32;
        for (i, s) in self.bank.sounds.iter().enumerate() {
            if let Source::Particles(p) = s.source {
                let cap = p.density.clamp(1, 200) as f32;
                self.grain_tokens[i] = jm::min(self.grain_tokens[i] + cap * dt_s, 1.0 + cap / 10.0);
            }
        }
    }

    /// What a drone of sound `source` is at now (its hold's level), into its `mods`.
    fn drone_mods(&self, source: i32, mods: &mut [f32; 4]) {
        if let Some(h) = self.bank.sounds.get(source as usize).and_then(|s| s.hold) {
            let x = self.hold_value(h.d);
            mods[0] *= x * jm::sqrt(x);
        }
    }

    /// Synth voice `i` into the block, as its sound's live settings move it.
    fn render_voice(&mut self, i: usize, filter_k: f32) {
        let block = self.block;
        let source = self.voices[i].source;
        let mut mods = if source >= 0 {
            self.live_mods(source as usize)
        } else {
            [1.0, 0.0, 1.0, 0.0]
        };
        if self.voices[i].drone && source >= 0 {
            self.drone_mods(source, &mut mods);
        }
        let v = &mut self.voices[i];
        // Never bent past the top: a plain wave there would fold back down (partials fade).
        let room = 1200.0 * (Self::TOP_HZ / jm::max(v.top_hz(), 1.0)).log2();
        v.mod_level = mods[0];
        v.mod_cents = jm::coerce(mods[1], -2_400.0, jm::max(jm::min(2_400.0, room), 0.0));
        v.filter_k = filter_k * mods[2];
        v.liquid_hold = mods[3];
        v.render(
            &mut self.left,
            &mut self.right,
            &mut self.send,
            0,
            block,
            Some(&self.wobble),
        );
    }

    /// Tone `i` into the block, as its sound's live settings move it.
    fn render_tone(&mut self, i: usize, world: &World) {
        let block = self.block;
        let source = self.tones[i].source;
        let mut mods = self.live_mods(source.max(0) as usize);
        let drone = self.tones[i].drone;
        if drone {
            self.drone_mods(source, &mut mods);
        }
        let t = &mut self.tones[i];
        t.mod_level = mods[0];
        t.mod_cents = mods[1];
        t.mod_bright = mods[2];
        if !drone && !t.env.released() && mods[3] != 0.0 {
            t.env.sustain = jm::coerce(t.env.sustain + mods[3] / fx::HOLD_K, 0.0, 1.0);
        }
        t.render(
            world,
            &mut self.left[..block],
            &mut self.right[..block],
            &mut self.send[..block],
        );
        if !drone && mods[3] != 0.0 {
            t.env.sustain = jm::coerce(t.env.sustain - mods[3] / fx::HOLD_K, 0.0, 1.0);
        }
    }

    /// The block finished: reverb, low cut, the limiter. Whether anything still sounds (`any`
    /// played, or the reverb's tail rings); a block gone bad (not finite) resets it all.
    fn finish(&mut self, mut any: bool) -> bool {
        let block = self.block;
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
        if !sum.is_finite() {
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

    /// v1's look-ahead limiter (`SynthMixer::limiter`).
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
