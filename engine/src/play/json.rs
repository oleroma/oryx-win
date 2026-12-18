//! The sound's settings as an app hands them over, as JSON (`spec/sound/SETUP.md`): the global
//! setup (the click, its effects, the goo's sounds), and an item's own overrides over it.

use super::Setup;
use crate::bank::json::Json;
use crate::click::{ClickSetup, ClickTuning, Goo, SoundFx};
use crate::sound::{curve, Effect, Instrument, Sound, SoundBank, State, Tone, Trigger};

/// The signals an effect reads, by name, in the order of their numbers ([`crate::sound::signal`]).
pub const SIGNALS: [&str; 22] = [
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
    "env_pick",
    "env_open",
    "env_run",
    "env_snap",
    "env_landing",
    "env_rim",
    "env_flash",
    "env_wall",
];

/// What an effect drives, by name ([`crate::sound::param`]).
pub const PARAMS: [&str; 7] = [
    "level",
    "pitch",
    "brightness",
    "decay",
    "hold",
    "pan",
    "reverb",
];

/// How an effect's driver is bent, by name ([`crate::sound::curve`]).
pub const CURVES: [&str; 4] = ["lin", "late", "early", "bell"];

/// The events that play a sound, by name, then the states ([`State`]); a state's start is
/// `<state>_on`, its end `<state>_off`.
const EVENTS: [&str; 9] = [
    "pick", "open", "run", "snap", "landing", "rim", "flash", "wall", "bubble",
];
const STATES: [&str; 6] = ["shear", "eddies", "flow", "stir", "wobble", "fast"];

/// The trigger named `name`, `None` for a name it doesn't know.
pub fn trigger_of(name: &str) -> Option<Trigger> {
    if let Some(i) = EVENTS.iter().position(|e| *e == name) {
        return Trigger::of(i as i32);
    }
    let (state, edge) = match name.rsplit_once('_') {
        Some((s, "on")) => (s, Edge::Starts),
        Some((s, "off")) => (s, Edge::Ends),
        _ => (name, Edge::While),
    };
    let s = State::ALL[STATES.iter().position(|x| *x == state)?];
    Some(match edge {
        Edge::While => Trigger::While(s),
        Edge::Starts => Trigger::Starts(s),
        Edge::Ends => Trigger::Ends(s),
    })
}

enum Edge {
    While,
    Starts,
    Ends,
}

/// The goo's parts that drive sound, each switched on or off as a whole in the editor: what each
/// plays (its triggers) and what each drives (its signals).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Menu,
    Body,
    Liquid,
    Flakes,
    Material,
}

impl Part {
    pub const ALL: [Part; 5] = [
        Part::Menu,
        Part::Body,
        Part::Liquid,
        Part::Flakes,
        Part::Material,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Part::Menu => "menu",
            Part::Body => "body",
            Part::Liquid => "liquid",
            Part::Flakes => "flakes",
            Part::Material => "material",
        }
    }

    /// The part whose moment `t` is.
    pub fn of_trigger(t: Trigger) -> Part {
        let state = |s: State| match s {
            State::Fast => Part::Menu,
            State::Wobble => Part::Body,
            State::Shear | State::Eddies | State::Flow | State::Stir => Part::Liquid,
        };
        match t {
            Trigger::Pick | Trigger::Open | Trigger::Run => Part::Menu,
            Trigger::Snap | Trigger::Landing | Trigger::Rim => Part::Body,
            Trigger::Bubble => Part::Liquid,
            Trigger::Flash | Trigger::Wall => Part::Flakes,
            Trigger::While(s) | Trigger::Starts(s) | Trigger::Ends(s) => state(s),
        }
    }

    /// The part that drives signal `s` (its number); `None` for a note's own (its size, its place).
    pub fn of_signal(s: i32) -> Option<Part> {
        use crate::sound::signal::*;
        match s {
            ENV_PICK | ENV_OPEN | ENV_RUN | FINGER => Some(Part::Menu),
            ENV_SNAP | ENV_LANDING | ENV_RIM | WOBBLE | KICK | SWING | RIM => Some(Part::Body),
            EDDIES | SHEAR | FLOW | STIR => Some(Part::Liquid),
            ENV_FLASH | ENV_WALL => Some(Part::Flakes),
            VISCOSITY | DAMPING | TENSION => Some(Part::Material),
            _ => None,
        }
    }
}

/// The global setup in `text`; `None` when it isn't JSON.
pub fn setup(text: &str) -> Option<Setup> {
    let o = Json::parse(text)?;
    let (bank, off) = bank(o.get("bank"));
    let click = ClickSetup {
        on: o.bool_or("on", false),
        volume_pct: o.int_or("volume", 70, 0, 100),
        on_pick: o.bool_or("pick", true),
        on_open: o.bool_or("open", true),
        on_run: o.bool_or("run", true),
        tuning: o
            .get("tuning")
            .map_or_else(ClickTuning::default, |t| tuning(t, &ClickTuning::default())),
        fx: o.get("fx").map_or_else(SoundFx::default, fx),
        wobble: o.get("goo").and_then(goo),
        menu_on: !off.contains(&Part::Menu),
        voices: o.int_or("voices", 6, 1, 16),
        stereo_pct: o.int_or("stereo", 0, 0, 100),
        reverb_pct: o.int_or("reverb", 0, 0, 100),
        room_pct: o.int_or("room", 50, 0, 100),
    };
    Some(Setup {
        click,
        bank,
        capture: o.bool_or("capture", false),
    })
}

/// An item's own sound settings in `text` over `global`, and its own note (semitones from the
/// plain pitch); `None` when it isn't JSON. What it leaves out it takes from `global`; its tuning
/// starts from the plain one, as swipely's `SoundLook.setup` makes it.
pub fn look(text: &str, global: &ClickSetup) -> Option<(ClickSetup, Option<i32>)> {
    let o = Json::parse(text)?;
    let g = global;
    let mut s = ClickSetup {
        on: o.bool_or("on", g.on),
        volume_pct: o.int_or("volume", g.volume_pct, 0, 100),
        on_pick: o.bool_or("pick", g.on_pick),
        on_open: o.bool_or("open", g.on_open),
        on_run: o.bool_or("run", g.on_run),
        ..g.clone()
    };
    let t = &g.tuning;
    let base = ClickTuning {
        pitch_pct: t.pitch_pct,
        pitch_note: t.pitch_note,
        sharpness_pct: t.sharpness_pct,
        ring_level: t.ring_level,
        body_pct: t.body_pct,
        double_pct: t.double_pct,
        instrument: t.instrument.clone(),
        tone: t.tone,
        attack_ms: t.attack_ms,
        hold_pct: t.hold_pct,
        release_ms: t.release_ms,
        repeat_count: t.repeat_count,
        repeat_gap_ms: t.repeat_gap_ms,
        repeat_fade_pct: t.repeat_fade_pct,
        ..ClickTuning::default()
    };
    s.tuning = o.get("tuning").map_or(base.clone(), |j| tuning(j, &base));
    let note = o.get("note").and_then(Json::int);
    Some((s, note))
}

/// A click's tuning: what `j` sets over `base`. An old Pitch % that is set stands over the note
/// `base` has.
fn tuning(j: &Json, base: &ClickTuning) -> ClickTuning {
    let i = |k: &str, def: i32| j.get(k).and_then(Json::int).unwrap_or(def);
    let pitch_pct = j.get("pitchPct").and_then(Json::int);
    let note_def = if pitch_pct.is_some() {
        0
    } else {
        base.pitch_note
    };
    ClickTuning {
        pitch_pct: pitch_pct.unwrap_or(base.pitch_pct),
        pitch_note: i("pitchNote", note_def),
        sharpness_pct: i("sharpness", base.sharpness_pct),
        ring_level: i("ring", base.ring_level),
        body_pct: i("body", base.body_pct),
        double_pct: i("double", base.double_pct),
        variation_pct: base.variation_pct,
        contrast_pct: base.contrast_pct,
        wobble_overshoot_pct: i("wobbleOvershoot", base.wobble_overshoot_pct),
        wobble_squash_pct: i("wobbleSquash", base.wobble_squash_pct),
        wobble_hz_tenths: i("wobbleHz", base.wobble_hz_tenths),
        wobble_settle_ms: i("wobbleSettle", base.wobble_settle_ms),
        wobble_depth_cents: i("wobbleDepth", base.wobble_depth_cents),
        wobble_alone: base.wobble_alone,
        octave: i("octave", base.octave),
        instrument: j.str_or("instrument", &base.instrument).to_string(),
        tone: j.get("tone").map_or(base.tone, tone),
        attack_ms: i("attack", base.attack_ms),
        hold_pct: i("hold", base.hold_pct),
        release_ms: i("release", base.release_ms),
        repeat_count: i("repeat", base.repeat_count),
        repeat_gap_ms: i("gap", base.repeat_gap_ms),
        repeat_fade_pct: i("fade", base.repeat_fade_pct),
    }
}

/// A built sound's tone: partials 1.. and every other number 0..100 (%).
fn tone(j: &Json) -> Tone {
    let pct = |k: &str| j.int_or(k, 0, 0, 100) as f32 / 100.0;
    Tone {
        partials: j.int_or("partials", 1, 1, Tone::MOST as i32),
        tilt: pct("tilt"),
        hollow: pct("hollow"),
        stretch: pct("stretch"),
        damping: pct("damping"),
        noise: pct("noise"),
    }
}

fn fx(j: &Json) -> SoundFx {
    let d = SoundFx::default();
    let i = |k: &str, def: i32| j.get(k).and_then(Json::int).unwrap_or(def);
    SoundFx {
        scale: j.str_or("scale", &d.scale).to_string(),
        direction: j.str_or("direction", &d.direction).to_string(),
        melody: j.str_or("melody", &d.melody).to_string(),
        melody_mode: j.str_or("melodyMode", &d.melody_mode).to_string(),
        wobble_depth_cents: i("wobbleDepth", d.wobble_depth_cents),
        step_cents: i("step", d.step_cents),
        glide_ms: i("glide", d.glide_ms),
        chord: j.str_or("chord", &d.chord).to_string(),
        character_pct: i("character", d.character_pct),
        speed_pct: i("speed", d.speed_pct),
        variation_pct: i("variation", d.variation_pct),
        contrast_pct: i("contrast", d.contrast_pct),
    }
}

/// The gel body the sound reads: its ring (Hz), settling (ms) and mode damping.
fn goo(j: &Json) -> Option<Goo> {
    let f = |k: &str| j.get(k).and_then(Json::num).map(|x| x as f32);
    Some(Goo {
        hz: f("hz")?,
        settle_ms: f("settle")?,
        mode_damp: f("damp").unwrap_or(0.0),
    })
}

/// The sound bank as swipely saves it (`click`, `sounds`, `off`), as it plays: without the sounds
/// of a part switched off, nor the effects such a part drives; and the parts that are off.
pub fn bank(j: Option<&Json>) -> (SoundBank, Vec<Part>) {
    let Some(j) = j else {
        return (SoundBank::default(), Vec::new());
    };
    let off: Vec<Part> = j
        .get("off")
        .and_then(Json::arr)
        .unwrap_or_default()
        .iter()
        .filter_map(|v| Part::ALL.iter().copied().find(|p| Some(p.id()) == v.str()))
        .collect();
    let on = |e: &Effect| Part::of_signal(e.signal).is_none_or(|p| !off.contains(&p));
    let effects = |a: Option<&Json>| -> Vec<Effect> {
        a.and_then(Json::arr)
            .unwrap_or_default()
            .iter()
            .filter_map(effect)
            .filter(on)
            .collect()
    };
    let sounds = j
        .get("sounds")
        .and_then(Json::arr)
        .unwrap_or_default()
        .iter()
        .filter_map(sound)
        .filter(|s| {
            s.trigger
                .is_none_or(|t| !off.contains(&Part::of_trigger(t)))
        })
        .map(|mut s| {
            s.effects.retain(on);
            s
        })
        .collect();
    let bank = SoundBank {
        click_effects: effects(j.get("click")),
        sounds,
    };
    (bank, off)
}

fn effect(o: &Json) -> Option<Effect> {
    let (signal, param) = (o.get("signal")?.str()?, o.get("param")?.str()?);
    let signal = SIGNALS.iter().position(|s| *s == signal)?;
    let param = PARAMS.iter().position(|s| *s == param)?;
    Some(Effect {
        signal: signal as i32,
        param: param as i32,
        amount_pct: o.int_or("amount", 0, -100, 100),
        curve: CURVES
            .iter()
            .position(|c| *c == o.str_or("curve", ""))
            .map_or(curve::LINEAR, |c| c as i32),
        smooth: o.int_or("smooth", 0, 0, 2),
        fade_ms: o.int_or("fade", 250, 20, 4_000),
    })
}

/// One goo sound as JSON (an entry of the bank's `sounds`).
pub fn sound_of(text: &str) -> Option<Sound> {
    sound(&Json::parse(text)?)
}

fn sound(o: &Json) -> Option<Sound> {
    let trigger = trigger_of(o.get("trigger")?.str()?)?;
    let inst = o.str_or("instrument", "");
    let instrument = if crate::click::INSTRUMENTS.contains(&inst) {
        crate::click::instrument_of(inst)
    } else {
        Instrument::Sine
    };
    Some(Sound {
        on: o.bool_or("on", true),
        trigger: Some(trigger),
        instrument,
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
        effects: o
            .get("effects")
            .and_then(Json::arr)
            .unwrap_or_default()
            .iter()
            .filter_map(effect)
            .collect(),
        gate_pct: o.int_or("gate", 3, 1, 95),
    })
}
