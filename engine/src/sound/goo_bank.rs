//! The v1 sound bank: the signals, parameters, triggers and curves effects use, each sound,
//! and what effects do to a note.

use super::*;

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

/// A state a sound can follow while it's on, or start or stop on (`GooTrigger.STATES`' order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Shear,
    Eddies,
    Flow,
    Stir,
    Wobble,
    Fast,
}

impl State {
    pub const ALL: [State; 6] = [
        State::Shear,
        State::Eddies,
        State::Flow,
        State::Stir,
        State::Wobble,
        State::Fast,
    ];
}

/// What plays a sound (`GooTrigger.IDS`): an event, a state (held while on), or a state's start
/// or end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    Pick,
    Open,
    Run,
    Snap,
    Landing,
    Rim,
    Flash,
    Wall,
    Bubble,
    While(State),
    Starts(State),
    Ends(State),
}

impl Trigger {
    const EVENTS: [Trigger; 9] = [
        Trigger::Pick,
        Trigger::Open,
        Trigger::Run,
        Trigger::Snap,
        Trigger::Landing,
        Trigger::Rim,
        Trigger::Flash,
        Trigger::Wall,
        Trigger::Bubble,
    ];
    const STATES: i32 = State::ALL.len() as i32;

    /// Its number, as swipely stores it (its place in `GooTrigger.IDS`).
    pub fn id(self) -> i32 {
        let n = Self::EVENTS.len() as i32;
        match self {
            Trigger::While(s) => n + s as i32,
            Trigger::Starts(s) => n + Self::STATES + s as i32,
            Trigger::Ends(s) => n + 2 * Self::STATES + s as i32,
            e => Self::EVENTS.iter().position(|x| *x == e).unwrap_or(0) as i32,
        }
    }

    /// The trigger numbered `id` ([`Self::id`]), `None` for any other number.
    pub fn of(id: i32) -> Option<Trigger> {
        let n = Self::EVENTS.len() as i32;
        let k = Self::STATES;
        let state = |i: i32| State::ALL[i as usize];
        match id {
            _ if id < 0 => None,
            _ if id < n => Some(Self::EVENTS[id as usize]),
            _ if id < n + k => Some(Trigger::While(state(id - n))),
            _ if id < n + 2 * k => Some(Trigger::Starts(state(id - n - k))),
            _ if id < n + 3 * k => Some(Trigger::Ends(state(id - n - 2 * k))),
            _ => None,
        }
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
    /// What plays it; `None` for a number swipely doesn't know.
    pub trigger: Option<Trigger>,
    pub instrument: Instrument,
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
    p.instrument = s.instrument;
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
