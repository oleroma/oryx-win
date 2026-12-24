//! The live synth's mixer: voices started by the goo's events, mixed a block at a time.

use super::*;

/// How a sound plays: struck once, or held as its drone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Play {
    Strike,
    Hold,
}

/// Where a state a sound starts or stops on stands, as of the last block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    /// Not watched yet (or the sound doesn't listen to it).
    Unknown,
    Off,
    On,
}

const LOOK: usize = 48;

/// What a voice's note was struck as, for as long as it sounds.
#[derive(Clone, Copy, Debug)]
struct Struck {
    /// How loud its state makes it: a held sound's follows the state, and stays as it was once
    /// the sound is let go (its release alone fades it); 1 for a note.
    state_level: f32,
    /// When its sound had last played before it, ms: if it is called off while it still waits,
    /// that is when its sound last played.
    after: i64,
    /// Its sound belongs to a bank taken away: its effects stay as they last were.
    bank_gone: bool,
}

impl Default for Struck {
    fn default() -> Self {
        Self {
            state_level: 1.0,
            after: i64::MIN / 2,
            bank_gone: false,
        }
    }
}

/// The events of one envelope still to come, soonest first or not: when (ms) and how big.
#[derive(Clone, Copy, Debug, Default)]
struct Coming {
    at: [i64; Self::MOST],
    size: [f32; Self::MOST],
    n: usize,
}

impl Coming {
    /// More than one snap foretells (its landing, or its rim's [`crate::taps::BounceTaps::MAX`]
    /// hits); the next snap calls them off.
    const MOST: usize = 8;

    fn add(&mut self, at: i64, size: f32) {
        if self.n < Self::MOST {
            self.at[self.n] = at;
            self.size[self.n] = size;
            self.n += 1;
        }
    }

    /// The last that is due by `now`, those due before it gone with it.
    fn due(&mut self, now: i64) -> Option<(i64, f32)> {
        let mut last: Option<(i64, f32)> = None;
        let mut left = Self::default();
        for k in 0..self.n {
            let (at, size) = (self.at[k], self.size[k]);
            if at > now {
                left.add(at, size);
            } else if last.is_none_or(|l| at >= l.0) {
                last = Some((at, size));
            }
        }
        *self = left;
        last
    }
}

/// The live synth's mixer (swipely's `SynthMixer`).
#[derive(Clone, Debug)]
pub struct SynthMixer {
    pub block: usize,
    pub wobble: WobbleFollower,
    pub voices: Vec<Voice>,
    /// What each voice's note was struck as.
    struck: Vec<Struck>,
    order: i64,
    left: Vec<f32>,
    right: Vec<f32>,
    send: Vec<f32>,
    reverb: Reverb,
    cut_l: LowCut,
    cut_r: LowCut,
    /// Where the mix plays: on the phone's speaker what it can't play is cut.
    pub output: Output,
    speaker: SpeakerCut,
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
    env_coming: [Coming; signal::ENVELOPES],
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
    edge_state: [Edge; Self::SOUNDS],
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
    /// Room for notes, sounding or waiting for their start: a click's repeats wait up to four
    /// seconds, five at a time, while the next clicks strike theirs.
    pub const VOICES: usize = 256;
    /// The most that sound at once ([`max_voices`](Self::max_voices) at its highest).
    pub const MOST_SOUNDING: i32 = 20;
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
            struck: vec![Struck::default(); Self::VOICES],
            order: 0,
            left: vec![0.0; block],
            right: vec![0.0; block],
            send: vec![0.0; block],
            reverb: Reverb::default(),
            cut_l: LowCut::default(),
            cut_r: LowCut::default(),
            output: Output::FullRange,
            speaker: SpeakerCut::new(),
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
            env_coming: [Coming::default(); signal::ENVELOPES],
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
            edge_state: [Edge::Unknown; Self::SOUNDS],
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

    /// Time that passed with nothing mixed, in `frames`: gaps and events' envelopes count it.
    pub fn rest(&mut self, frames: i64) {
        self.clock += frames.max(0);
    }

    /// Whether anything is there to be heard: a note, sounding or waiting, or a state a sound
    /// listens to ([`listens`](Self::listens)). While it is, the mixer has to be played.
    pub fn calls(&mut self) -> bool {
        self.listens() || self.voices.iter().any(|v| v.active)
    }

    /// Whether a sound that starts, ends or holds on a state has it past its gate, now or as
    /// soon as the liquid's levels ease there.
    pub fn listens(&mut self) -> bool {
        let n = self.bank.sounds.len().min(Self::SOUNDS);
        let mut any = false;
        for i in 0..n {
            let s = &self.bank.sounds[i];
            if !s.on {
                continue;
            }
            any |= match s.trigger {
                Some(Trigger::Bubble) => jm::max(self.eddies, self.eddies_to) >= Self::BUBBLE_GATE,
                Some(Trigger::While(st) | Trigger::Starts(st) | Trigger::Ends(st)) => {
                    let gate = s.gate_pct.clamp(1, 95) as f32 / 100.0;
                    let past = jm::max(self.drone_value(st), self.state_to(st)) >= gate;
                    if !past && self.edge_state[i] == Edge::Unknown {
                        self.edge_state[i] = Edge::Off;
                    }
                    past || self.edge_state[i] == Edge::On
                }
                _ => false,
            };
        }
        any
    }

    /// A new bank: what each sound was doing belonged to the old one.
    pub fn set_bank(&mut self, bank: SoundBank) {
        self.bank = bank;
        for (v, struck) in self.voices.iter_mut().zip(&mut self.struck) {
            if !v.active || v.source < 0 {
                continue;
            }
            if v.waiting() {
                v.stop();
                continue;
            }
            v.drone = false;
            v.release(Some(Self::STEAL_FADE_MS));
            struck.bank_gone = true;
        }
        self.last_at = [i64::MIN / 2; Self::SOUNDS];
        self.drones = [None; Self::SOUNDS];
        self.drone_quiet = [0; Self::SOUNDS];
        self.edge_state = [Edge::Unknown; Self::SOUNDS];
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
        self.voices[i].output = self.output;
        self.voices[i].start(p, self.order);
        self.struck[i] = Struck::default();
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
        self.events_due(k);
        if delay_ms <= 1.0 {
            self.env_at[k] = self.now_ms();
            self.env_size[k] = sz;
        } else {
            self.env_coming[k].add(self.now_ms() + delay_ms as i64, sz);
        }
    }

    /// Envelope `k`'s events whose time has come happen.
    fn events_due(&mut self, k: usize) {
        if let Some((at, size)) = self.env_coming[k].due(self.now_ms()) {
            self.env_at[k] = at;
            self.env_size[k] = size;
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
        self.events_due(k);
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
            ev::SNAP => Trigger::Snap,
            ev::LANDING => Trigger::Landing,
            ev::RIM => Trigger::Rim,
            ev::GLINT => Trigger::Flash,
            ev::WALL => Trigger::Wall,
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
            self.call_off();
        }
        let n = self.bank.sounds.len().min(Self::SOUNDS);
        for i in 0..n {
            let s = &self.bank.sounds[i];
            if !s.on || s.trigger != Some(trig) {
                continue;
            }
            self.play(
                i,
                delay_ms,
                if snap { size / GelBody::MAX_GAIN } else { size },
                if snap { size } else { 1.0 },
                way,
                Play::Strike,
            );
        }
    }

    /// The landings and rim hits the last snap foretold and that haven't come are called off: a
    /// new snap has its own. They never played, so they hold no later one back by their gap.
    fn call_off(&mut self) {
        for (v, struck) in self.voices.iter_mut().zip(&self.struck) {
            if !v.active || !v.waiting() || v.source < 0 {
                continue;
            }
            let i = v.source as usize;
            let t = self.bank.sounds.get(i).and_then(|s| s.trigger);
            if matches!(t, Some(Trigger::Landing | Trigger::Rim)) {
                v.stop();
                self.last_at[i] = self.last_at[i].min(struck.after);
            }
        }
        for env in [signal::ENV_LANDING, signal::ENV_RIM] {
            let k = signal::envelope_index(env) as usize;
            self.events_due(k);
            self.env_coming[k] = Coming::default();
        }
    }

    fn random(&mut self) -> f32 {
        self.rng = self.rng.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (((self.rng as u32) >> 8) & 0xFFFF) as f32 / 65_536.0
    }

    /// Plays sound `i`, struck or held as its drone. Returns the voice it plays on.
    fn play(
        &mut self,
        i: usize,
        delay_ms: f32,
        size: f32,
        kick: f32,
        place: f32,
        how: Play,
    ) -> Option<usize> {
        let due = self.now_ms() + delay_ms as i64;
        let (gap, chance) = (self.bank.sounds[i].gap_ms, self.bank.sounds[i].chance_pct);
        if how == Play::Strike {
            if due - self.last_at[i] < gap as i64 {
                return None;
            }
            if chance < 100 && self.random() * 100.0 >= chance as f32 {
                return None;
            }
        }
        let after = std::mem::replace(&mut self.last_at[i], due);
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
        if how == Play::Hold {
            p.hold = 1.0;
            p.attack_ms = jm::max(p.attack_ms, Self::DRONE_ATTACK_MS);
            p.release_ms = jm::max(p.release_ms, Self::DRONE_ATTACK_MS);
        }
        let v = self.start(&mut p);
        self.strike_patch = p;
        let v = v?;
        self.voices[v].drone = how == Play::Hold;
        self.struck[v].after = after;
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
            if !s.on || s.trigger != Some(Trigger::Bubble) {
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

    /// Where the liquid's levels and the finger's ease to for state `s`, 0..1
    /// ([`drone_value`](Self::drone_value) is where they are).
    fn state_to(&self, s: State) -> f32 {
        match s {
            State::Shear if self.shear_to > 0.0 => self.shear_to,
            State::Shear | State::Stir => self.stir_to,
            State::Eddies => self.eddies_to,
            State::Flow => self.flow_to,
            State::Wobble => self.wobble_amount(),
            State::Fast => self.finger_to,
        }
    }

    /// How far state `s` is, 0..1.
    fn drone_value(&self, s: State) -> f32 {
        match s {
            State::Shear => {
                if self.shear > 0.0 {
                    self.shear
                } else {
                    self.stir
                }
            }
            State::Eddies => self.eddies,
            State::Flow => self.flow,
            State::Stir => self.stir,
            State::Wobble => self.wobble_amount(),
            State::Fast => self.finger,
        }
    }

    fn edges(&mut self) {
        let n = self.bank.sounds.len().min(Self::SOUNDS);
        for i in 0..n {
            let (on_, trig, gate_pct) = {
                let s = &self.bank.sounds[i];
                (s.on, s.trigger, s.gate_pct)
            };
            let (state, starts) = match trig {
                Some(Trigger::Starts(st)) if on_ => (st, true),
                Some(Trigger::Ends(st)) if on_ => (st, false),
                _ => {
                    self.edge_state[i] = Edge::Unknown;
                    continue;
                }
            };
            let x = self.drone_value(state);
            let gate = gate_pct.clamp(1, 95) as f32 / 100.0;
            let was = self.edge_state[i];
            let on = if was == Edge::On {
                x >= gate * Self::EDGE_BACK
            } else {
                x >= gate
            };
            if on {
                self.edge_peak[i] = if was == Edge::On {
                    jm::max(self.edge_peak[i], x)
                } else {
                    x
                };
            }
            self.edge_state[i] = if on { Edge::On } else { Edge::Off };
            if was == Edge::Unknown || (was == Edge::On) == on {
                continue;
            }
            if starts == on {
                let size = if on { x } else { self.edge_peak[i] };
                self.play(i, 0.0, size, 1.0, self.side, Play::Strike);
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
            let x = match trig {
                Some(Trigger::While(st)) if on_ => self.drone_value(st),
                _ => 0.0,
            };
            if x >= gate_pct.clamp(1, 95) as f32 / 100.0 {
                self.drone_quiet[i] = 0;
                if v.is_none() {
                    let side = self.side;
                    if let Some(nv) = self.play(i, 0.0, x, 1.0, side, Play::Hold) {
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
        if self.struck[vi].bank_gone {
            return;
        }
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
            if let Some(s) = (source >= 0)
                .then(|| self.bank.sounds.get(source as usize))
                .flatten()
            {
                let x = match s.trigger {
                    Some(Trigger::While(st)) => self.drone_value(st),
                    _ => 0.0,
                };
                self.struck[vi].state_level = x * jm::sqrt(x);
            }
        }
        mods[0] *= self.struck[vi].state_level;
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
        self.edge_state = [Edge::Unknown; Self::SOUNDS];
        self.smooth1 = [0.0; Self::LIVE];
        self.smooth2 = [0.0; Self::LIVE];
        self.env_at = [i64::MIN / 2; signal::ENVELOPES];
        self.env_coming = [Coming::default(); signal::ENVELOPES];
        self.reverb.clear();
        self.cut_l.clear();
        self.cut_r.clear();
        self.speaker.clear();
        self.dl = [0.0; LOOK];
        self.dr = [0.0; LOOK];
        self.need = [1.0; LOOK];
        self.mins = [1.0; LOOK];
        self.min_sum = LOOK as f32;
        self.g_now = 1.0;
    }

    fn make_room(&mut self) {
        let cap = self.max_voices.clamp(1, Self::MOST_SOUNDING);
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
        match self.output {
            Output::FullRange => {}
            Output::PhoneSpeaker => self.speaker.process(&mut self.left, &mut self.right, block),
        }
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
