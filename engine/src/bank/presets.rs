//! The default bank v2 (Olex, 2026-12-01: rebuilt around Body modes and Liquid noise rather than
//! carried over from the v1 presets). The goo rings with its own modes, the liquid hisses and
//! bubbles with its eddies, flakes sparkle as grains, and the click keeps its effects from Olex's
//! v1 bank. Written out in `engine/spec/sound/v2/presets.json`.

use super::*;
use crate::sound::{signal as q, State, Trigger as T};

fn drive(d: i32, amt: i32) -> Drive {
    Drive::new(d, amt)
}

fn ranged(d: i32, amt: i32, from: i32, to: i32) -> Drive {
    Drive { d, amt, from, to }
}

fn env(a: i32, d: i32, s: i32, r: i32) -> Env {
    Env { a, d, s, r }
}

fn sound(id: &str, name: &str, source: Source, level: i32, e: Env) -> Sound {
    let mut s = Sound::new(id, name, source);
    s.level = level;
    s.env = e;
    s
}

fn modes(transpose: i32, which: &[usize], balance: i32) -> Source {
    Source::Modes(Modes {
        transpose,
        modes: which.iter().fold(0u8, |m, k| m | 1 << k),
        balance,
    })
}

/// The default bank.
pub fn presets() -> Bank {
    Bank {
        sounds: vec![
            click(),
            gel_ring(),
            wobble_hum(),
            landing(),
            plop(),
            swirl(),
            bubbles(),
            splash(),
            sparkle(),
            wall_tap(),
        ],
    }
}

/// The click, as Olex's v1 bank shapes it.
fn click() -> Sound {
    let mut c = sound(
        carry::CLICK_ID,
        "Click",
        Source::Synth(Synth {
            notes: Notes::Click,
            ..Synth::default()
        }),
        100,
        Env::default(),
    );
    c.strike = vec![T::Pick, T::Open, T::Run];
    c.slots[slot::SUSTAIN] = vec![drive(q::SWING, 100), drive(q::EDDIES, 50)];
    c.slots[slot::LEVEL] = vec![drive(q::RIM, 86), drive(q::KICK, 60)];
    c.slots[slot::PITCH] = vec![drive(q::SWING, 20)];
    c.slots[slot::BRIGHTNESS] = vec![
        drive(q::KICK, 60),
        drive(q::VISCOSITY, -30),
        drive(q::STIR, 40),
    ];
    c.slots[slot::DECAY] = vec![drive(q::VISCOSITY, -30), drive(q::DAMPING, -30)];
    c
}

/// The gel rings: every mode, six octaves up, struck by the snap.
fn gel_ring() -> Sound {
    let mut s = sound(
        "ring",
        "Gel ring",
        modes(6, &[0, 1, 2, 3, 4], 50),
        30,
        env(3, 600, 0, 200),
    );
    s.strike = vec![T::Snap];
    s.reverb = 25;
    s.slots[slot::LEVEL] = vec![drive(q::KICK, 60)];
    s.slots[slot::BRIGHTNESS] = vec![drive(q::KICK, 40)];
    s.slots[slot::DECAY] = vec![drive(q::VISCOSITY, -50)];
    s.slots[slot::SUSTAIN] = vec![drive(q::WOBBLE, 30)];
    s
}

/// While it wobbles: the core and rim, six octaves up (a phone plays little lower), soft.
fn wobble_hum() -> Sound {
    let mut s = sound(
        "hum",
        "Wobble hum",
        modes(6, &[mode::CORE, mode::RIM], 30),
        25,
        env(20, 0, 60, 250),
    );
    s.hold = Some(Hold {
        d: q::WOBBLE,
        at: 8,
    });
    s.slots[slot::PITCH] = vec![drive(q::SWING, 15)];
    s
}

/// The core landing: its own mode, a thump.
fn landing() -> Sound {
    let mut s = sound(
        "landing",
        "Landing",
        modes(6, &[mode::CORE], 0),
        80,
        env(2, 250, 0, 120),
    );
    s.strike = vec![T::Landing];
    s.slots[slot::LEVEL] = vec![drive(q::SIZE, 100)];
    s
}

/// The rim at its flattest: the rim's modes, a plop that rises with surface tension.
fn plop() -> Sound {
    let mut s = sound(
        "plop",
        "Plop",
        modes(6, &[mode::RIM, mode::RIM3, mode::RIM4], 100),
        50,
        env(2, 180, 0, 100),
    );
    s.strike = vec![T::Rim];
    s.slots[slot::LEVEL] = vec![drive(q::SIZE, 100)];
    s.slots[slot::PITCH] = vec![drive(q::TENSION, 50)];
    s
}

/// The liquid swirling: a hiss that brightens with the shear.
fn swirl() -> Sound {
    let mut s = sound(
        "swirl",
        "Swirl",
        Source::Liquid(Liquid {
            grain: 45,
            bubbles: 0,
        }),
        35,
        env(40, 0, 80, 300),
    );
    s.hold = Some(Hold {
        d: q::EDDIES,
        at: 10,
    });
    s.slots[slot::LEVEL] = vec![drive(q::FLOW, 50)];
    s.slots[slot::BRIGHTNESS] = vec![drive(q::SHEAR, 60)];
    s
}

/// Deep eddies: dark water full of bubbles.
fn bubbles() -> Sound {
    let mut s = sound(
        "bubbles",
        "Bubbles",
        Source::Liquid(Liquid {
            grain: 20,
            bubbles: 70,
        }),
        25,
        env(30, 0, 70, 200),
    );
    s.hold = Some(Hold {
        d: q::EDDIES,
        at: 25,
    });
    s.slots[slot::LEVEL] = vec![ranged(q::EDDIES, 60, 25, 100)];
    s.slots[slot::BRIGHTNESS] = vec![drive(q::STIR, 30)];
    s
}

/// A shear starting: a splash.
fn splash() -> Sound {
    let mut s = sound(
        "splash",
        "Splash",
        Source::Liquid(Liquid {
            grain: 80,
            bubbles: 40,
        }),
        40,
        env(2, 250, 0, 150),
    );
    s.strike = vec![T::Starts(State::Shear)];
    s.edge_at = 30;
    s.gap = 120;
    s.slots[slot::LEVEL] = vec![drive(q::SIZE, 80)];
    s.slots[slot::BRIGHTNESS] = vec![drive(q::FLOW, 50)];
    s
}

/// Flakes flashing: bright sine grains across the room.
fn sparkle() -> Sound {
    let mut s = sound(
        "sparkle",
        "Sparkle",
        Source::Particles(Particles {
            grain_ms: 40,
            hz: 2_600,
            density: 30,
            noise: false,
        }),
        35,
        Env::default(),
    );
    s.strike = vec![T::Flash];
    s.reverb = 60;
    s.slots[slot::LEVEL] = vec![drive(q::SIZE, 50)];
    s.slots[slot::PITCH] = vec![drive(q::SIZE, 30)];
    s.slots[slot::PAN] = vec![drive(q::PLACE, 70)];
    s
}

/// Flakes hitting the wall: short noise ticks, off until wanted.
fn wall_tap() -> Sound {
    let mut s = sound(
        "wall",
        "Wall tap",
        Source::Particles(Particles {
            grain_ms: 12,
            hz: 3_200,
            density: 40,
            noise: true,
        }),
        25,
        Env::default(),
    );
    s.on = false;
    s.strike = vec![T::Wall];
    s.slots[slot::LEVEL] = vec![drive(q::SIZE, 100), drive(q::VISCOSITY, -60)];
    s.slots[slot::PAN] = vec![drive(q::PLACE, 80)];
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::json::Json;

    #[test]
    fn the_presets_are_as_the_spec_writes_them() {
        let want = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../spec/sound/v2/presets.json"),
        )
        .unwrap();
        let got = presets();
        assert_eq!(
            Json::parse(&got.to_json()).unwrap(),
            Json::parse(&want).unwrap(),
            "got {}",
            got.to_json()
        );
        assert_eq!(Bank::from_json(&want).unwrap(), got);
    }
}
