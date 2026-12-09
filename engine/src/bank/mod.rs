//! Sound bank v2 (`engine/spec/sound/SLOTS.md`): each sound is one **source**, one **envelope**
//! (ADSR) and a fixed set of **slots** that sim drivers plug into. Read from and written to JSON
//! here ([`Bank::from_json`], [`Bank::to_json`]), so both apps read the same presets; a bank v1
//! (swipely's `SoundBank`) is carried over once as it is read ([`carry`]). [`mixer::BankMixer`]
//! plays it.
//!
//! Names are numbers here: quantities are [`crate::sound::signal`]'s `KICK..=WOBBLE`, events
//! [`crate::sound::trigger`]'s one-shot triggers (`PICK..=BUBBLE` and each state's start and stop).

#![allow(clippy::needless_range_loop)]

pub mod carry;
pub mod json;
pub mod mixer;
pub mod presets;
pub mod sources;

use crate::sound::{signal, Instrument, State, Trigger};
use json::Json;

/// The slots a driver goes into (Strike and Hold are the sound's own fields).
pub mod slot {
    pub const SUSTAIN: usize = 0;
    pub const LEVEL: usize = 1;
    pub const PITCH: usize = 2;
    pub const BRIGHTNESS: usize = 3;
    pub const DECAY: usize = 4;
    pub const PAN: usize = 5;
    pub const REVERB: usize = 6;
    pub const N: usize = 7;
    pub const NAMES: [&str; N] = [
        "sustain",
        "level",
        "pitch",
        "brightness",
        "decay",
        "pan",
        "reverb",
    ];

    /// Whether a live quantity moves it while the sound rings; the rest are read at the strike.
    pub fn live(s: usize) -> bool {
        matches!(s, SUSTAIN | LEVEL | PITCH | BRIGHTNESS)
    }
}

/// The quantities by name (`GooSignal.IDS` without the `env_*` envelopes).
pub const QUANTITIES: [&str; 14] = [
    "kick",
    "size",
    "place",
    "viscosity",
    "damping",
    "tension",
    "stir",
    "flow",
    "eddies",
    "shear",
    "swing",
    "rim",
    "finger",
    "wobble",
];

/// Quantity `name`'s number, `None` for any other name.
pub fn quantity_of(name: &str) -> Option<i32> {
    QUANTITIES.iter().position(|n| *n == name).map(|i| i as i32)
}

/// Whether quantity `q` is read once, as a sound is struck, rather than every block.
pub fn quantity_static(q: i32) -> bool {
    q < signal::STIR
}

/// The quantities a Hold can follow: the v1 states (`fast` is `finger`).
pub fn holds(q: i32) -> bool {
    matches!(
        q,
        signal::STIR
            | signal::FLOW
            | signal::EDDIES
            | signal::SHEAR
            | signal::FINGER
            | signal::WOBBLE
    )
}

/// The v1 triggers by name (`GooTrigger.IDS`).
pub const TRIGGERS: [&str; 27] = [
    "pick",
    "open",
    "run",
    "snap",
    "landing",
    "rim",
    "flash",
    "wall",
    "bubble",
    "shear",
    "eddies",
    "flow",
    "stir",
    "wobble",
    "fast",
    "shear_on",
    "eddies_on",
    "flow_on",
    "stir_on",
    "wobble_on",
    "fast_on",
    "shear_off",
    "eddies_off",
    "flow_off",
    "stir_off",
    "wobble_off",
    "fast_off",
];

/// Trigger `name` ([`TRIGGERS`]), `None` for any other name.
pub fn trigger_of(name: &str) -> Option<Trigger> {
    TRIGGERS
        .iter()
        .position(|n| *n == name)
        .and_then(|i| Trigger::of(i as i32))
}

/// Trigger `t`'s name ([`TRIGGERS`]).
pub fn trigger_name(t: Trigger) -> &'static str {
    TRIGGERS[t.id() as usize]
}

/// Event `name` (a one-shot trigger: never a state itself), `None` for any other name.
pub fn event_of(name: &str) -> Option<Trigger> {
    trigger_of(name).filter(|t| !matches!(t, Trigger::While(_)))
}

/// The quantity a v1 state follows (`fast` is the finger).
pub fn state_quantity(state: State) -> i32 {
    match state {
        State::Shear => signal::SHEAR,
        State::Eddies => signal::EDDIES,
        State::Flow => signal::FLOW,
        State::Stir => signal::STIR,
        State::Wobble => signal::WOBBLE,
        State::Fast => signal::FINGER,
    }
}

/// One driver in a slot: quantity `d`, `amt` % of the slot's way (-100..100), over its range
/// `from`..`to` % (below `from` nothing, at `to` the whole amount, linear between).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drive {
    pub d: i32,
    pub amt: i32,
    pub from: i32,
    pub to: i32,
}

impl Drive {
    pub fn new(d: i32, amt: i32) -> Self {
        Self {
            d,
            amt,
            from: 0,
            to: 100,
        }
    }

    /// `x` (0..1, or for a shifting quantity its signed distance from neutral) through the range,
    /// its sign kept. With the whole range (0..100) it is `x` itself, past 1 too.
    pub fn range(&self, x: f32) -> f32 {
        let from = self.from as f32 / 100.0;
        let to = self.to as f32 / 100.0;
        let m = x.abs();
        let r = if self.to < 100 && m >= to {
            1.0
        } else if m <= from {
            0.0
        } else {
            (m - from) / (to - from)
        };
        if x < 0.0 {
            -r
        } else {
            r
        }
    }
}

/// The envelope: attack, decay and release ms, sustain %. Decay 0 is the source's own (a synth's
/// Ring; 120 ms for the other sources).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Env {
    pub a: i32,
    pub d: i32,
    pub s: i32,
    pub r: i32,
}

impl Default for Env {
    fn default() -> Self {
        Self {
            a: 2,
            d: 0,
            s: 0,
            r: 120,
        }
    }
}

/// Hold: the gate is on while quantity `d` is at `at` % or more, off under `at` × 0.7.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hold {
    pub d: i32,
    pub at: i32,
}

/// What a Synth source plays: the click's own notes (from the app's click settings), or one of
/// the v1 instruments.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Notes {
    Click,
    Instrument(Instrument),
}

/// The v1 instruments' wave as the Synth source plays it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Synth {
    pub notes: Notes,
    pub hz: i32,
    pub sharp: i32,
    pub ring: i32,
    pub body: i32,
    pub glide: i32,
    pub glide_ms: i32,
    pub vary: i32,
    pub penta: bool,
}

impl Default for Synth {
    fn default() -> Self {
        Self {
            notes: Notes::Instrument(Instrument::Sine),
            hz: 1_000,
            sharp: 50,
            ring: 20,
            body: 0,
            glide: 100,
            glide_ms: 0,
            vary: 50,
            penta: false,
        }
    }
}

/// The gel body's modes ringing as tones: each mode's amplitude drives a resonator at its own Hz ×
/// 2^`transpose`. `modes` is a mask of [`mode`]s; `balance` 0 all core, 100 all rim.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Modes {
    pub transpose: i32,
    pub modes: u8,
    pub balance: i32,
}

impl Default for Modes {
    fn default() -> Self {
        Self {
            transpose: 6,
            modes: 0b11111,
            balance: 50,
        }
    }
}

/// The gel body's modes, by place in [`mixer::BankMixer::modes`] and in [`Modes::modes`].
pub mod mode {
    pub const CORE: usize = 0;
    pub const RIM: usize = 1;
    pub const RIM3: usize = 2;
    pub const RIM4: usize = 3;
    pub const BREATH: usize = 4;
    pub const N: usize = 5;
    pub const NAMES: [&str; N] = ["core", "rim", "rim3", "rim4", "breath"];
}

/// Noise through a band-pass that follows the eddies and the shear, with bubbles as chirps.
/// `grain` 0 dark .. 100 fizzy, `bubbles` their rate, 0 none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Liquid {
    pub grain: i32,
    pub bubbles: i32,
}

impl Default for Liquid {
    fn default() -> Self {
        Self {
            grain: 50,
            bubbles: 30,
        }
    }
}

/// One Hann-windowed grain per event: `grain_ms` long at `hz` (a sine, or noise round it), at most
/// `density` grains a second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particles {
    pub grain_ms: i32,
    pub hz: i32,
    pub density: i32,
    pub noise: bool,
}

impl Default for Particles {
    fn default() -> Self {
        Self {
            grain_ms: 30,
            hz: 2_400,
            density: 40,
            noise: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    Synth(Synth),
    Modes(Modes),
    Liquid(Liquid),
    Particles(Particles),
}

/// One sound.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    pub id: String,
    pub name: String,
    pub on: bool,
    pub source: Source,
    pub env: Env,
    /// Its level, % of the click's volume; of its events `chance` % play, never closer than `gap` ms.
    pub level: i32,
    /// How much of it goes into the room, % (the Reverb slot moves it from there).
    pub reverb: i32,
    pub chance: i32,
    pub gap: i32,
    /// The events that strike it.
    pub strike: Vec<Trigger>,
    /// For a state's start or stop in Strike: how far its quantity must be for it to count as on, %.
    pub edge_at: i32,
    pub hold: Option<Hold>,
    pub slots: [Vec<Drive>; slot::N],
}

impl Sound {
    pub const DEFAULT_EDGE: i32 = 3;
    /// The most drivers one slot takes.
    pub const MAX_DRIVES: usize = 8;

    pub fn new(id: &str, name: &str, source: Source) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            on: true,
            source,
            env: Env::default(),
            level: 50,
            reverb: 0,
            chance: 100,
            gap: 0,
            strike: Vec::new(),
            edge_at: Self::DEFAULT_EDGE,
            hold: None,
            slots: Default::default(),
        }
    }

    /// Whether this is the click (its notes come from the app's click settings).
    pub fn is_click(&self) -> bool {
        matches!(self.source, Source::Synth(s) if s.notes == Notes::Click)
    }
}

/// A bank: its sounds, in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bank {
    pub sounds: Vec<Sound>,
}

/// The most sounds a bank holds.
pub const MAX_SOUNDS: usize = 32;

impl Bank {
    /// A bank as saved: v2 as it is, v1 carried over ([`carry::from_v1`], the click on every menu
    /// moment). `None` when it is neither.
    pub fn from_json(text: &str) -> Option<Bank> {
        let j = Json::parse(text)?;
        match j.get("v").and_then(Json::int) {
            Some(2) => Some(Self::read(&j)),
            None if j.get("sounds").is_some() || j.get("click").is_some() => {
                Some(carry::from_v1(&j, [true; 3]))
            }
            _ => None,
        }
    }

    fn read(j: &Json) -> Bank {
        let sounds = j
            .get("sounds")
            .and_then(Json::arr)
            .unwrap_or(&[])
            .iter()
            .enumerate()
            .filter_map(|(i, s)| read_sound(s, i))
            .take(MAX_SOUNDS)
            .collect();
        Bank { sounds }
    }

    /// The default bank ([`presets::presets`]).
    pub fn presets() -> Bank {
        presets::presets()
    }

    pub fn to_json(&self) -> String {
        Json::Obj(vec![
            ("v".into(), Json::Num(2.0)),
            (
                "sounds".into(),
                Json::Arr(self.sounds.iter().map(write_sound).collect()),
            ),
        ])
        .write()
    }
}

fn notes_name(n: Notes) -> &'static str {
    match n {
        Notes::Click => "click",
        Notes::Instrument(i) => crate::click::INSTRUMENTS[i.id() as usize],
    }
}

fn read_source(j: Option<&Json>) -> Source {
    let Some(j) = j else {
        return Source::Synth(Synth::default());
    };
    match j.str_or("kind", "synth") {
        "modes" => {
            let d = Modes::default();
            let mask = match j.get("modes").and_then(Json::arr) {
                Some(a) => a
                    .iter()
                    .filter_map(Json::str)
                    .filter_map(|n| mode::NAMES.iter().position(|m| *m == n))
                    .fold(0u8, |m, k| m | 1 << k),
                None => d.modes,
            };
            Source::Modes(Modes {
                transpose: j.int_or("transpose", d.transpose, 0, 8),
                modes: mask,
                balance: j.int_or("balance", d.balance, 0, 100),
            })
        }
        "liquid" => {
            let d = Liquid::default();
            Source::Liquid(Liquid {
                grain: j.int_or("grain", d.grain, 0, 100),
                bubbles: j.int_or("bubbles", d.bubbles, 0, 100),
            })
        }
        "particles" => {
            let d = Particles::default();
            Source::Particles(Particles {
                grain_ms: j.int_or("grainMs", d.grain_ms, 2, 200),
                hz: j.int_or("hz", d.hz, 60, 8_000),
                density: j.int_or("density", d.density, 1, 200),
                noise: j.str_or("wave", "sine") == "noise",
            })
        }
        _ => {
            let d = Synth::default();
            let inst = j.str_or("instrument", "sine");
            Source::Synth(Synth {
                notes: if inst == "click" {
                    Notes::Click
                } else if crate::click::INSTRUMENTS.contains(&inst) {
                    Notes::Instrument(crate::click::instrument_of(inst))
                } else {
                    d.notes
                },
                hz: j.int_or("hz", d.hz, 60, 8_000),
                sharp: j.int_or("sharp", d.sharp, 0, 100),
                ring: j.int_or("ring", d.ring, 0, 100),
                body: j.int_or("body", d.body, 0, 100),
                glide: j.int_or("glide", d.glide, 25, 400),
                glide_ms: j.int_or("glideMs", d.glide_ms, 0, 1_000),
                vary: j.int_or("vary", d.vary, 0, 100),
                penta: j.bool_or("penta", d.penta),
            })
        }
    }
}

fn write_source(s: &Source) -> Json {
    let n = |x: i32| Json::Num(x as f64);
    let kv = |k: &str, v: Json| (k.to_string(), v);
    Json::Obj(match s {
        Source::Synth(s) => vec![
            kv("kind", Json::Str("synth".into())),
            kv("instrument", Json::Str(notes_name(s.notes).into())),
            kv("hz", n(s.hz)),
            kv("sharp", n(s.sharp)),
            kv("ring", n(s.ring)),
            kv("body", n(s.body)),
            kv("glide", n(s.glide)),
            kv("glideMs", n(s.glide_ms)),
            kv("vary", n(s.vary)),
            kv("penta", Json::Bool(s.penta)),
        ],
        Source::Modes(m) => vec![
            kv("kind", Json::Str("modes".into())),
            kv("transpose", n(m.transpose)),
            kv(
                "modes",
                Json::Arr(
                    (0..mode::N)
                        .filter(|k| m.modes & (1 << k) != 0)
                        .map(|k| Json::Str(mode::NAMES[k].into()))
                        .collect(),
                ),
            ),
            kv("balance", n(m.balance)),
        ],
        Source::Liquid(l) => vec![
            kv("kind", Json::Str("liquid".into())),
            kv("grain", n(l.grain)),
            kv("bubbles", n(l.bubbles)),
        ],
        Source::Particles(p) => vec![
            kv("kind", Json::Str("particles".into())),
            kv("grainMs", n(p.grain_ms)),
            kv("hz", n(p.hz)),
            kv("density", n(p.density)),
            kv(
                "wave",
                Json::Str(if p.noise { "noise" } else { "sine" }.into()),
            ),
        ],
    })
}

fn read_drive(j: &Json) -> Option<Drive> {
    let d = quantity_of(j.get("d")?.str()?)?;
    let from = j.int_or("from", 0, 0, 99);
    Some(Drive {
        d,
        amt: j.int_or("amt", 0, -100, 100),
        from,
        to: j.int_or("to", 100, from + 1, 100),
    })
}

fn read_sound(j: &Json, i: usize) -> Option<Sound> {
    let source = read_source(j.get("source"));
    let mut s = Sound::new("", "", source);
    s.id = j.str_or("id", "").to_string();
    if s.id.is_empty() {
        s.id = format!("s{}", i + 1);
    }
    s.name = j.str_or("name", &s.id).to_string();
    s.on = j.bool_or("on", true);
    if let Some(e) = j.get("env") {
        let d = Env::default();
        s.env = Env {
            a: e.int_or("a", d.a, 0, 2_000),
            d: e.int_or("d", d.d, 0, 10_000),
            s: e.int_or("s", d.s, 0, 100),
            r: e.int_or("r", d.r, 5, 4_000),
        };
    }
    s.level = j.int_or("level", s.level, 0, 100);
    s.reverb = j.int_or("reverb", s.reverb, 0, 100);
    s.chance = j.int_or("chance", s.chance, 0, 100);
    s.gap = j.int_or("gap", s.gap, 0, 1_000);
    s.strike = j
        .get("strike")
        .and_then(Json::arr)
        .unwrap_or(&[])
        .iter()
        .filter_map(Json::str)
        .filter_map(event_of)
        .collect();
    s.strike.dedup();
    s.edge_at = j.int_or("edgeAt", Sound::DEFAULT_EDGE, 1, 95);
    s.hold = j.get("hold").and_then(|h| {
        let d = quantity_of(h.get("d")?.str()?).filter(|q| holds(*q))?;
        Some(Hold {
            d,
            at: h.int_or("at", Sound::DEFAULT_EDGE, 1, 95),
        })
    });
    if let Some(Json::Obj(m)) = j.get("slots") {
        for (k, v) in m {
            let Some(at) = slot::NAMES.iter().position(|n| n == k) else {
                continue;
            };
            s.slots[at] = v
                .arr()
                .unwrap_or(&[])
                .iter()
                .filter_map(read_drive)
                .take(Sound::MAX_DRIVES)
                .collect();
        }
    }
    Some(s)
}

fn write_sound(s: &Sound) -> Json {
    let n = |x: i32| Json::Num(x as f64);
    let mut m: Vec<(String, Json)> = vec![
        ("id".into(), Json::Str(s.id.clone())),
        ("name".into(), Json::Str(s.name.clone())),
        ("on".into(), Json::Bool(s.on)),
        ("source".into(), write_source(&s.source)),
        (
            "env".into(),
            Json::Obj(vec![
                ("a".into(), n(s.env.a)),
                ("d".into(), n(s.env.d)),
                ("s".into(), n(s.env.s)),
                ("r".into(), n(s.env.r)),
            ]),
        ),
        ("level".into(), n(s.level)),
        ("reverb".into(), n(s.reverb)),
        ("chance".into(), n(s.chance)),
        ("gap".into(), n(s.gap)),
        (
            "strike".into(),
            Json::Arr(
                s.strike
                    .iter()
                    .map(|t| Json::Str(trigger_name(*t).into()))
                    .collect(),
            ),
        ),
    ];
    if s.edge_at != Sound::DEFAULT_EDGE {
        m.push(("edgeAt".into(), n(s.edge_at)));
    }
    m.push((
        "hold".into(),
        match s.hold {
            Some(h) => Json::Obj(vec![
                ("d".into(), Json::Str(QUANTITIES[h.d as usize].into())),
                ("at".into(), n(h.at)),
            ]),
            None => Json::Null,
        },
    ));
    let slots = (0..slot::N)
        .filter(|k| !s.slots[*k].is_empty())
        .map(|k| {
            (
                slot::NAMES[k].to_string(),
                Json::Arr(
                    s.slots[k]
                        .iter()
                        .map(|d| {
                            let mut o = vec![
                                ("d".into(), Json::Str(QUANTITIES[d.d as usize].into())),
                                ("amt".into(), n(d.amt)),
                            ];
                            if d.from != 0 || d.to != 100 {
                                o.push(("from".into(), n(d.from)));
                                o.push(("to".into(), n(d.to)));
                            }
                            Json::Obj(o)
                        })
                        .collect(),
                ),
            )
        })
        .collect();
    m.push(("slots".into(), Json::Obj(slots)));
    Json::Obj(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spec_example_reads_and_writes_back() {
        let t = r#"{"v":2,"sounds":[{"id":"s1","name":"Plop","on":true,
          "source":{"kind":"synth","instrument":"sine","hz":420,"sharp":50,"ring":14,"body":0,"glide":60,"glideMs":75,"vary":50,"penta":false},
          "env":{"a":2,"d":60,"s":0,"r":60},
          "level":50,"chance":100,"gap":0,
          "strike":["rim"],
          "hold":null,
          "slots":{"level":[{"d":"size","amt":100,"from":0,"to":100}],"pitch":[{"d":"size","amt":-25},{"d":"tension","amt":100}]}}]}"#;
        let b = Bank::from_json(t).unwrap();
        let s = &b.sounds[0];
        assert_eq!(s.strike, vec![Trigger::Rim]);
        assert_eq!(s.slots[slot::PITCH].len(), 2);
        assert_eq!(s.slots[slot::PITCH][1], Drive::new(signal::TENSION, 100));
        assert_eq!(Bank::from_json(&b.to_json()).unwrap(), b);
    }

    #[test]
    fn every_source_writes_back() {
        let mut b = Bank::default();
        for (k, src) in [
            Source::Synth(Synth {
                notes: Notes::Click,
                ..Synth::default()
            }),
            Source::Modes(Modes {
                transpose: 5,
                modes: 0b10101,
                balance: 20,
            }),
            Source::Liquid(Liquid {
                grain: 80,
                bubbles: 10,
            }),
            Source::Particles(Particles {
                noise: true,
                ..Particles::default()
            }),
        ]
        .into_iter()
        .enumerate()
        {
            let mut s = Sound::new(&format!("x{k}"), "X", src);
            s.hold = Some(Hold {
                d: signal::EDDIES,
                at: 20,
            });
            s.edge_at = 30;
            s.strike = vec![Trigger::Flash, Trigger::Starts(State::Eddies)];
            s.slots[slot::BRIGHTNESS].push(Drive {
                d: signal::SHEAR,
                amt: -40,
                from: 30,
                to: 80,
            });
            b.sounds.push(s);
        }
        assert_eq!(Bank::from_json(&b.to_json()).unwrap(), b);
    }

    #[test]
    fn ranges_bend_the_driver() {
        let d = Drive {
            d: 0,
            amt: 100,
            from: 30,
            to: 100,
        };
        assert_eq!(d.range(0.2), 0.0);
        assert!((d.range(0.65) - 0.5).abs() < 1e-6);
        let whole = Drive::new(0, 100);
        assert_eq!(whole.range(1.4), 1.4);
        assert_eq!(whole.range(-0.3), -0.3);
        let early = Drive {
            d: 0,
            amt: 100,
            from: 0,
            to: 50,
        };
        assert_eq!(early.range(0.8), 1.0);
        assert_eq!(early.range(-0.8), -1.0);
    }

    #[test]
    fn junk_is_refused_or_kept_in_bounds() {
        assert_eq!(Bank::from_json("[]"), None);
        assert_eq!(Bank::from_json("{\"v\":3}"), None);
        let b = Bank::from_json(
            r#"{"v":2,"sounds":[{"level":900,"strike":["nope","shear","pick"],"hold":{"d":"kick"},
               "slots":{"pitch":[{"d":"zzz"},{"d":"flow","amt":-500,"from":90,"to":10}]}}]}"#,
        )
        .unwrap();
        let s = &b.sounds[0];
        assert_eq!(s.level, 100);
        assert_eq!(s.strike, vec![Trigger::Pick]);
        assert_eq!(s.hold, None);
        assert_eq!(
            s.slots[slot::PITCH],
            vec![Drive {
                d: signal::FLOW,
                amt: -100,
                from: 90,
                to: 91
            }]
        );
    }
}
