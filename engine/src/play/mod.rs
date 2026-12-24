//! The app's sound, whole: what the app's moments play (swipely's `ClickSound`). The app says what
//! happened (an item picked, a level opened, an action run) and where; the player turns it into
//! what the mixer ([`crate::sound::SynthMixer`]) does: the click's notes as its settings make them,
//! the goo's sounds put on that moment, a menu pulse, and held notes let go. It also gives the
//! click's shape for the vibration to follow ([`Player::pulses`]) and the click rendered offline,
//! for a settings graph ([`Player::wave`]). The settings come in as JSON ([`json`],
//! `spec/sound/SETUP.md`), the global ones and each item's own.

pub mod json;

use crate::click::{fill, kind, Click, ClickAt, ClickMoment, ClickSetup, Goo, GooAt};
use crate::feedback::signal;
use crate::sound::{fill_patch, offline, Output, Patch, SoundBank, SynthMixer, Trigger, Voice, SR};

/// What the app tells its mixer ([`SynthMixer`]), from its own thread: every app's sound speaks to
/// the mixer in these (the audio thread takes them before each block, so it never waits).
pub enum Cmd {
    /// A note, and when it was struck (ns, the app's clock), from which the stream measures how
    /// late it reaches the speaker.
    Start(Patch, i64),
    /// The frame's signals ([`crate::feedback::signal`]) and how old they are (s).
    Follow([f32; signal::N], f32),
    /// The mixer's settings ([`ClickSetup::mixer`]).
    Settings {
        max_voices: i32,
        room: f32,
        stereo: f32,
        volume: f32,
        viscosity: f32,
        settle_ms: f32,
    },
    Event(i32, f32, f32, f32),
    /// A menu moment (0 a pick, 1 an open, 2 a run), its delay (ms) and size.
    Pulse(i32, f32, f32),
    /// How the liquid moves: its energy, flow and side (`SynthMixer::liquid`).
    Liquid(f32, f32, f32),
    /// How it churns: eddies and shear, 0..1 (`SynthMixer::churn`).
    Churn(f32, f32),
    ReleaseHeld,
    Reset,
    Output(Output),
    Bank(Box<SoundBank>),
}

impl Cmd {
    /// What a [`Do`] of the player is to the mixer, struck at `at` ns.
    pub fn of(d: Do, at: i64) -> Cmd {
        match d {
            Do::Pulse(k) => Cmd::Pulse(k, 0.0, 1.0),
            Do::ReleaseHeld => Cmd::ReleaseHeld,
            Do::Start(p) => Cmd::Start(p, at),
        }
    }

    /// Does it to `m`; the strike time of a note.
    pub fn apply(self, m: &mut SynthMixer) -> Option<i64> {
        match self {
            Cmd::Start(mut p, at) => {
                m.start(&mut p);
                return Some(at);
            }
            Cmd::Follow(s, age_s) => m.follow(&s, age_s),
            Cmd::Settings {
                max_voices,
                room,
                stereo,
                volume,
                viscosity,
                settle_ms,
            } => {
                m.max_voices = max_voices;
                m.room = room;
                m.stereo = stereo;
                m.volume = volume;
                m.viscosity = viscosity;
                m.settle_ms = settle_ms;
            }
            Cmd::Event(kind, delay_ms, size, way) => m.event(kind, delay_ms, size, way),
            Cmd::Pulse(k, delay_ms, size) => m.pulse(k, delay_ms, size),
            Cmd::Liquid(energy, flow, side) => m.liquid(energy, flow, side),
            Cmd::Churn(eddies, shear) => m.churn(eddies, shear),
            Cmd::ReleaseHeld => m.release_held(),
            Cmd::Reset => m.reset(),
            Cmd::Output(o) => m.output = o,
            Cmd::Bank(b) => m.set_bank(*b),
        }
        None
    }

    /// The mixer's commands for the liquid as it moves: its surface's `energy` and `flow` (radii
    /// a second, across and down), and its mean |curl| and strain rate (`shear`), as Oryx's tab
    /// sounds ([`crate::host::Host::sound_liquid`] gives them from the host).
    pub fn liquid(energy: f32, flow: (f32, f32), curl: f32, shear: f32) -> [Cmd; 2] {
        let f = (flow.0.hypot(flow.1) / 6.0).min(1.0);
        let side = (flow.0 / 6.0).clamp(-1.0, 1.0);
        [
            Cmd::Liquid(energy, f, side),
            Cmd::Churn(churn(curl), churn(shear)),
        ]
    }
}

/// How the liquid churns for the sound, 0..1, from its mean |curl| or strain rate (swipely
/// `FluidSim.churn`).
pub fn churn(x: f32) -> f32 {
    const DRIFT: f32 = 0.8;
    const REF: f32 = 6.0;
    if x > DRIFT {
        1.0 - (-(x - DRIFT) / REF).exp()
    } else {
        0.0
    }
}

/// The global sound settings: the click's, the goo's sounds (as they play), and whether the app
/// keeps what it plays ("Record sound").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Setup {
    pub click: ClickSetup,
    pub bank: SoundBank,
    pub capture: bool,
}

/// What a moment makes the mixer do, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// A menu moment happened (0 a pick, 1 into an item, 2 an action ran): effects that read it rise.
    Pulse(i32),
    /// A new pick: held notes let go.
    ReleaseHeld,
    /// A note.
    Start(Patch),
}

/// The click's shape for the vibration to follow: its pulses (count, gap ms, each one's level
/// against the one before), its attack and decay, ms, and its loudness by kind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pulses {
    pub count: i32,
    pub gap_ms: f32,
    pub fade: f32,
    pub attack_ms: f32,
    pub decay_ms: f32,
    pub level: f32,
}

/// An item's own sound settings, over the global ones, and its own note.
#[derive(Clone, Debug)]
struct Look {
    setup: ClickSetup,
    note: Option<i32>,
}

/// The app's sound player: settings, each item's own, and what it remembers between clicks.
#[derive(Clone, Debug, Default)]
pub struct Player {
    setup: Setup,
    looks: Vec<Option<Look>>,
    click: Click,
    /// When each goo sound on a menu moment last played, ms, by its place in the bank: its Gap keeps them apart.
    menu_last: Vec<i64>,
    /// The goo sounds' dice (xorshift).
    dice: u64,
    notes: Vec<Patch>,
}

/// A look number for a click with no item settings of its own.
pub const NO_LOOK: i32 = -1;

impl Player {
    pub fn new() -> Self {
        Self {
            dice: 0x9E37_79B9_7F4A_7C15,
            ..Self::default()
        }
    }

    /// The mixer's settings and goo sounds as the player's settings have them: for the mixer
    /// each time they change.
    pub fn settings(&self) -> [Cmd; 2] {
        let (max_voices, room, stereo, volume, viscosity, settle_ms) = self.setup.click.mixer();
        [
            Cmd::Settings {
                max_voices,
                room,
                stereo,
                volume,
                viscosity,
                settle_ms,
            },
            Cmd::Bank(Box::new(self.setup.bank.clone())),
        ]
    }

    pub fn setup(&self) -> &Setup {
        &self.setup
    }

    /// New global settings. Every item's own is dropped: the app hands them again.
    pub fn set(&mut self, s: Setup) {
        self.menu_last = vec![i64::MIN / 2; s.bank.sounds.len()];
        self.setup = s;
        self.looks.clear();
    }

    /// Item settings numbered `id` (0..), as `json` over the global ones; `None` drops them.
    pub fn look(&mut self, id: i32, text: Option<&str>) {
        let Ok(i) = usize::try_from(id) else { return };
        if self.looks.len() <= i {
            self.looks.resize(i + 1, None);
        }
        self.looks[i] = text
            .and_then(|t| json::look(t, &self.setup.click))
            .map(|(setup, note)| Look { setup, note });
    }

    fn setup_at(&self, look: i32) -> (&ClickSetup, Option<i32>) {
        match usize::try_from(look).ok().and_then(|i| self.looks.get(i)) {
            Some(Some(l)) => (&l.setup, l.note),
            _ => (&self.setup.click, None),
        }
    }

    /// The app's moment `k` (a [`kind`]) at `at`, with item settings `look` ([`NO_LOOK`] none):
    /// what the mixer does, into `out` (emptied first).
    pub fn play(
        &mut self,
        k: i32,
        look: i32,
        at: Option<&ClickAt>,
        m: ClickMoment,
        out: &mut Vec<Do>,
    ) {
        out.clear();
        self.menu_sounds(k, look, at.map_or(GooAt::Global, |a| a.goo), m, out);
        let (s, note) = match usize::try_from(look).ok().and_then(|i| self.looks.get(i)) {
            Some(Some(l)) => (&l.setup, l.note),
            _ => (&self.setup.click, None),
        };
        let at = at.map(|a| ClickAt {
            note: note.or(a.note),
            ..*a
        });
        self.notes.clear();
        if self.click.play(s, k, at.as_ref(), m, &mut self.notes) {
            out.push(Do::ReleaseHeld);
        }
        out.extend(self.notes.drain(..).map(Do::Start));
    }

    /// The goo sounds put on menu moment `k`, each as its chance and gap let it, from where the
    /// finger is across the screen, in the goo `goo` says; and the moment's pulse.
    fn menu_sounds(&mut self, k: i32, look: i32, goo: GooAt, m: ClickMoment, out: &mut Vec<Do>) {
        let s = self.setup_at(look).0;
        if !s.on {
            return;
        }
        let volume = s.volume_pct.clamp(0, 100) as f32 / 100.0;
        let (viscosity, settle_ms) = Goo::of(s.goo_at(&goo));
        let place = match m.x {
            Some(x) if !x.is_nan() => (x * 2.0 - 1.0).clamp(-1.0, 1.0),
            _ => 0.0,
        };
        let (trigger, pulse) = match k {
            kind::TICK => (Trigger::Pick, 0),
            kind::HEAVY => (Trigger::Open, 1),
            _ => (Trigger::Run, 2),
        };
        out.push(Do::Pulse(pulse));
        for i in 0..self.setup.bank.sounds.len() {
            let g = &self.setup.bank.sounds[i];
            if !g.on || g.trigger != Some(trigger) || m.now_ms - self.menu_last[i] < g.gap_ms as i64
            {
                continue;
            }
            let chance = g.chance_pct;
            if chance < 100 && self.roll() * 100.0 >= chance as f32 {
                continue;
            }
            self.menu_last[i] = m.now_ms;
            let r = self.roll();
            let g = &self.setup.bank.sounds[i];
            let mut p = Patch::default();
            fill_patch(&mut p, g, r);
            p.source = i as i32;
            p.kick = m.kick;
            p.size = if k == kind::TICK {
                m.speed.clamp(0.0, 1.0)
            } else {
                1.0
            };
            p.place = place;
            (p.viscosity, p.settle_ms) = (viscosity, settle_ms);
            p.level *= volume;
            out.push(Do::Start(p));
        }
    }

    /// A number 0..1 off the dice.
    fn roll(&mut self) -> f32 {
        let mut x = self.dice;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.dice = x;
        (x >> 40) as f32 / (1u64 << 24) as f32
    }

    /// What `k`'s click with item settings `look` sounds like, for the vibration to follow.
    pub fn pulses(&self, k: i32, look: i32) -> Pulses {
        pulses_of(self.setup_at(look).0, k)
    }

    /// `k`'s click with item settings `look`, rendered alone as 16-bit mono, peaking at its level
    /// (0.8 to 1 of [`PEAK`]): the settings' graph.
    pub fn wave(&self, k: i32, look: i32) -> Vec<i16> {
        let s = self.setup_at(look).0;
        wave(&s.with_fx(s.wobble.as_ref()), k)
    }

    /// `k`'s click's pitch with item settings `look`, Hz.
    pub fn pitch(&self, k: i32, look: i32) -> f32 {
        let mut p = Patch::default();
        fill(&mut p, &self.setup_at(look).0.with_fx(None), k, 0, 0.0);
        p.hz
    }

    /// `k`'s click with item settings `look` as the settings play it, whatever it is set to play
    /// on: at its plain pitch, never held. Into `out` (emptied first).
    pub fn preview(&mut self, k: i32, look: i32, out: &mut Vec<Do>) {
        out.clear();
        let s = match usize::try_from(look).ok().and_then(|i| self.looks.get(i)) {
            Some(Some(l)) => &l.setup,
            _ => &self.setup.click,
        };
        self.notes.clear();
        self.click.preview(s, k, &mut self.notes);
        out.extend(self.notes.drain(..).map(Do::Start));
    }

    /// Goo sound `text` (one of the bank's, as JSON) struck once, as an event of `size` with a
    /// snap of `kick` would; `source` its place among the sounds that play (its effects then
    /// shape it; -1 none); `held` holds it a moment, as a state's sound is. `None` when it isn't
    /// a sound. At the global volume.
    pub fn audition(
        &mut self,
        text: &str,
        source: i32,
        size: f32,
        kick: f32,
        held: bool,
    ) -> Option<Patch> {
        let s = json::sound_of(text)?;
        let mut p = Patch::default();
        let r = self.roll();
        fill_patch(&mut p, &s, r);
        p.source = if source < 0 { Patch::NONE } else { source };
        p.size = size;
        p.kick = kick;
        p.place = 0.0;
        (p.viscosity, p.settle_ms) = Goo::of(self.setup.click.wobble.as_ref());
        p.level *= self.setup.click.volume_pct.clamp(0, 100) as f32 / 100.0;
        if held {
            p.hold = HELD;
            p.attack_ms = p.attack_ms.max(HELD_ATTACK_MS);
        }
        Some(p)
    }
}

/// An auditioned state's sound: how much of its strike it holds, and its softest attack, ms.
const HELD: f32 = 0.8;
const HELD_ATTACK_MS: f32 = 30.0;

/// `k`'s click with `s`: its pulses, attack, decay and loudness, for the vibration.
pub fn pulses_of(s: &ClickSetup, k: i32) -> Pulses {
    let t = s.with_fx(None);
    let mut p = Patch::default();
    fill(&mut p, &t, k, 0, 0.0);
    p.hold = 0.0;
    let mut v = Voice::default();
    v.start(&p, 0);
    let (count, gap_ms, fade) = t.pulses();
    // Firmer for openings and runs, as their sound is.
    let level = match k {
        kind::TICK => 0.75,
        kind::CLICK => 0.9,
        _ => 1.0,
    };
    Pulses {
        count,
        gap_ms,
        fade,
        attack_ms: (t.attack_ms as f32).max(Voice::MIN_ATTACK_MS),
        decay_ms: (v.length_ms() - 3.0) / 7.0,
        level,
    }
}

/// A rendered click's peak, of 32 767.
pub const PEAK: f32 = 30_000.0;
/// The longest a rendered click is, ms.
const WAVE_MS: f32 = 4_000.0;

/// `k`'s click of tuning `t` with its repeats, rendered alone as 16-bit mono at its level of
/// [`PEAK`] (swipely's `RatchetSynth.render`): no DC, and a short fade at the end.
pub fn wave(t: &crate::click::ClickTuning, k: i32) -> Vec<i16> {
    let mut p = Patch::default();
    fill(&mut p, t, k, 0, 0.0);
    let level = p.level;
    // Held notes don't hold offline: it plays as a tap.
    p.hold = 0.0;
    p.level = 1.0;
    let (count, gap, fade) = t.pulses();
    let total = (offline::length_ms(&p) + gap * (count - 1) as f32).min(WAVE_MS);
    let mut out = vec![0.0f32; ((total * SR as f32 / 1000.0) as usize).max(1)];
    let mut lv = 1.0f32;
    for i in 0..count {
        let mut q = p;
        q.delay_ms = gap * i as f32;
        q.level = lv;
        if i > 0 && q.vary > 0.0 {
            q.seed = p.seed.wrapping_add(i * 31);
        }
        for (o, v) in out.iter_mut().zip(offline::render(&q, total)) {
            *o += v;
        }
        lv *= fade;
    }
    // A one-pole high-pass near 40 Hz: a phone speaker can't play below, it only thumps.
    let (mut px, mut py) = (0.0f32, 0.0f32);
    for x in out.iter_mut() {
        py = *x - px + 0.995 * py;
        px = *x;
        *x = py;
    }
    let n = out.len();
    let fade_n = n.min(SR as usize / 500);
    for i in 0..fade_n {
        out[n - 1 - i] *= i as f32 / fade_n as f32;
    }
    let peak = out.iter().fold(1e-6f32, |m, v| m.max(v.abs()));
    let gain = level * PEAK / peak;
    out.iter()
        .map(|v| (v * gain).round().clamp(-32_767.0, 32_767.0) as i16)
        .collect()
}

#[cfg(test)]
mod tests;
