//! The one-time carry-over from bank v1 (swipely's `SoundBank`: sounds on triggers, effects
//! `signal → param` with a curve, and the click's effects) to bank v2 (`SLOTS.md`, "Carry-over"):
//!
//! - a sound on an event is struck by it; on a state, it holds while the state is on (sustain 100 %,
//!   as v1's drones); on a state's start or stop, it is struck by that, at the sound's gate;
//! - an effect becomes a driver in its param's slot with the same amount (Hold is the Sustain slot),
//!   its curve a range (straight 0–100, only when strong 30–100, quickly 0–50, up then down 0–100);
//!   smoothing and fades are dropped, and so are the `env_*` signals;
//! - the click's effects become a "Click" sound whose notes are the click's own, struck by the menu
//!   moments the click is on for (swipely's `sound_on_pick`, `_open`, `_run`).

use super::json::Json;
use super::*;
use crate::sound::{self, curve, param, Effect, SoundBank, Trigger};

/// The click's id in a carried-over bank.
pub const CLICK_ID: &str = "click";

/// A v1 sound's id and name, which [`sound::Sound`] does not keep.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Names {
    pub id: String,
    pub name: String,
}

/// A v1 bank as saved (`SoundBank.toJson`), read as swipely's `SoundBank.parse` does, with each
/// sound's id and name.
pub fn read_v1(j: &Json) -> (SoundBank, Vec<Names>) {
    let effects = |a: Option<&Json>| -> Vec<Effect> {
        a.and_then(Json::arr)
            .unwrap_or(&[])
            .iter()
            .filter_map(|o| {
                let s = sound_signal(o.get("signal")?.str()?)?;
                let p = PARAMS.iter().position(|n| *n == o.str_or("param", ""))?;
                Some(Effect {
                    signal: s,
                    param: p as i32,
                    amount_pct: o.int_or("amount", 0, -100, 100),
                    curve: CURVES
                        .iter()
                        .position(|c| *c == o.str_or("curve", "lin"))
                        .unwrap_or(0) as i32,
                    smooth: o.int_or("smooth", 0, 0, 2),
                    fade_ms: o.int_or("fade", 250, 20, 4_000),
                })
            })
            .collect()
    };
    let mut bank = SoundBank {
        click_effects: effects(j.get("click")),
        sounds: Vec::new(),
    };
    let mut names = Vec::new();
    for (i, o) in j
        .get("sounds")
        .and_then(Json::arr)
        .unwrap_or(&[])
        .iter()
        .enumerate()
    {
        let Some(trig) = o.get("trigger").and_then(Json::str).and_then(trigger_of) else {
            continue;
        };
        let inst = o.str_or("instrument", "sine");
        bank.sounds.push(sound::Sound {
            on: o.bool_or("on", true),
            trigger: Some(trig),
            instrument: if crate::click::INSTRUMENTS.contains(&inst) {
                crate::click::instrument_of(inst)
            } else {
                sound::Instrument::Sine
            },
            hz: o.int_or("hz", 1_000, 60, 8_000),
            sharp_pct: o.int_or("sharp", 50, 0, 100),
            ring_level: o.int_or("ring", 20, 0, 100),
            body_pct: o.int_or("body", 0, 0, 100),
            attack_ms: o.int_or("attack", 0, 0, 500),
            release_ms: o.int_or("release", 120, 5, 2_000),
            glide_pct: o.int_or("glide", 100, 25, 400),
            glide_ms: o.int_or("glideMs", 0, 0, 1_000),
            level_pct: o.int_or("level", 50, 0, 100),
            reverb_pct: o.int_or("reverb", 0, 0, 100),
            vary_pct: o.int_or("vary", 50, 0, 100),
            pentatonic: o.bool_or("penta", false),
            chance_pct: o.int_or("chance", 100, 0, 100),
            gap_ms: o.int_or("gap", 0, 0, 1_000),
            effects: effects(o.get("effects")),
            gate_pct: o.int_or("gate", 3, 1, 95),
        });
        let id = o.str_or("id", "").to_string();
        let id = if id.is_empty() {
            format!("s{}", i + 1)
        } else {
            id
        };
        let name = o.str_or("name", "").to_string();
        names.push(Names {
            name: if name.is_empty() {
                trigger_name(trig).to_string()
            } else {
                name
            },
            id,
        });
    }
    (bank, names)
}

const PARAMS: [&str; 7] = [
    "level",
    "pitch",
    "brightness",
    "decay",
    "hold",
    "pan",
    "reverb",
];
const CURVES: [&str; 4] = ["lin", "late", "early", "bell"];

fn sound_signal(name: &str) -> Option<i32> {
    quantity_of(name).or(match name {
        "env_pick" => Some(signal::ENV_PICK),
        "env_open" => Some(signal::ENV_OPEN),
        "env_run" => Some(signal::ENV_RUN),
        "env_snap" => Some(signal::ENV_SNAP),
        "env_landing" => Some(signal::ENV_LANDING),
        "env_rim" => Some(signal::ENV_RIM),
        "env_flash" => Some(signal::ENV_FLASH),
        "env_wall" => Some(signal::ENV_WALL),
        _ => None,
    })
}

/// A v1 bank as saved, carried over; `click_on` is whether the click plays on pick, open, run.
pub fn from_v1(j: &Json, click_on: [bool; 3]) -> Bank {
    let (b, names) = read_v1(j);
    from_v1_bank(&b, &names, click_on)
}

/// v1 param `p`'s slot.
fn slot_of(p: i32) -> Option<usize> {
    Some(match p {
        param::LEVEL => slot::LEVEL,
        param::PITCH => slot::PITCH,
        param::BRIGHTNESS => slot::BRIGHTNESS,
        param::DECAY => slot::DECAY,
        param::HOLD => slot::SUSTAIN,
        param::PAN => slot::PAN,
        param::REVERB => slot::REVERB,
        _ => return None,
    })
}

fn slots_of(fx: &[Effect]) -> [Vec<Drive>; slot::N] {
    let mut s: [Vec<Drive>; slot::N] = Default::default();
    for e in fx {
        if e.signal >= signal::ENV_PICK || e.signal < 0 {
            continue;
        }
        let Some(k) = slot_of(e.param) else { continue };
        if s[k].len() >= Sound::MAX_DRIVES {
            continue;
        }
        let (from, to) = match e.curve {
            curve::LATE => (30, 100),
            curve::EARLY => (0, 50),
            _ => (0, 100),
        };
        s[k].push(Drive {
            d: e.signal,
            amt: e.amount_pct.clamp(-100, 100),
            from,
            to,
        });
    }
    s
}

/// A v1 bank carried over: the click first (when it has effects or plays at all), then each sound
/// in order. `names` gives each sound's id and name (missing: `s<n>` and its trigger).
pub fn from_v1_bank(b: &SoundBank, names: &[Names], click_on: [bool; 3]) -> Bank {
    let mut out = Bank::default();
    let mut click = Sound::new(
        CLICK_ID,
        "Click",
        Source::Synth(Synth {
            notes: Notes::Click,
            ..Synth::default()
        }),
    );
    click.level = 100;
    click.strike = [Trigger::Pick, Trigger::Open, Trigger::Run]
        .into_iter()
        .zip(click_on)
        .filter_map(|(t, on)| on.then_some(t))
        .collect();
    click.slots = slots_of(&b.click_effects);
    out.sounds.push(click);
    for (i, s) in b.sounds.iter().enumerate() {
        if out.sounds.len() >= MAX_SOUNDS {
            break;
        }
        let n = names.get(i).cloned().unwrap_or_else(|| Names {
            id: format!("s{}", i + 1),
            name: s.trigger.map_or("sound", trigger_name).into(),
        });
        let mut v = Sound::new(
            &n.id,
            &n.name,
            Source::Synth(Synth {
                notes: Notes::Instrument(s.instrument),
                hz: s.hz,
                sharp: s.sharp_pct,
                ring: s.ring_level,
                body: s.body_pct,
                glide: s.glide_pct,
                glide_ms: s.glide_ms,
                vary: s.vary_pct,
                penta: s.pentatonic,
            }),
        );
        v.on = s.on;
        v.level = s.level_pct;
        v.reverb = s.reverb_pct;
        v.chance = s.chance_pct;
        v.gap = s.gap_ms;
        let held = matches!(s.trigger, Some(Trigger::While(_)));
        v.env = Env {
            a: s.attack_ms,
            d: 0,
            s: if held { 100 } else { 0 },
            r: s.release_ms,
        };
        match s.trigger {
            Some(Trigger::While(state)) => {
                v.hold = Some(Hold {
                    d: state_quantity(state),
                    at: s.gate_pct.clamp(1, 95),
                });
            }
            Some(t) => {
                v.strike = vec![t];
                if matches!(t, Trigger::Starts(_) | Trigger::Ends(_)) {
                    v.edge_at = s.gate_pct.clamp(1, 95);
                }
            }
            None => {}
        }
        v.slots = slots_of(&s.effects);
        out.sounds.push(v);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::State;

    #[test]
    fn the_v1_presets_carry_over() {
        let v1 = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../spec/sound/v2/presets-v1.json"),
        )
        .unwrap();
        let want = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../spec/sound/v2/presets-v2.json"),
        )
        .unwrap();
        let b = Bank::from_json(&v1).unwrap();
        assert_eq!(
            Json::parse(&b.to_json()).unwrap(),
            Json::parse(&want).unwrap(),
            "got {}",
            b.to_json()
        );
    }

    #[test]
    fn a_state_holds_and_its_edges_strike() {
        let j = Json::parse(
            r#"{"click":[{"signal":"env_snap","param":"level","amount":50},{"signal":"swing","param":"hold","amount":100,"curve":"late"}],
               "sounds":[{"id":"a","name":"A","trigger":"fast","gate":40},{"id":"b","name":"B","trigger":"eddies_off","gate":20}]}"#,
        )
        .unwrap();
        let b = from_v1(&j, [true, false, true]);
        let click = &b.sounds[0];
        assert!(click.is_click());
        assert_eq!(click.strike, vec![Trigger::Pick, Trigger::Run]);
        assert_eq!(
            click.slots[slot::SUSTAIN],
            vec![Drive {
                d: signal::SWING,
                amt: 100,
                from: 30,
                to: 100
            }]
        );
        assert!(click.slots[slot::LEVEL].is_empty());
        let a = &b.sounds[1];
        assert_eq!(
            a.hold,
            Some(Hold {
                d: signal::FINGER,
                at: 40
            })
        );
        assert_eq!(a.env.s, 100);
        assert!(a.strike.is_empty());
        let e = &b.sounds[2];
        assert_eq!(e.strike, vec![Trigger::Ends(State::Eddies)]);
        assert_eq!(e.edge_at, 20);
    }
}
