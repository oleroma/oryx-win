//! Live tuning: the hidden numbers behind the goo's physics, liquid, look and sound, changeable
//! while an app runs, with no build.
//!
//! Every tunable number is one [`Knob`] in [`KNOBS`]: its part (`physics`, `liquid`, `look`,
//! `sound`), its name, its built-in value, the range it may take and what it does in plain words.
//! Engine code reads a knob with [`get`]; until a tune file sets it, that is its built-in value, so
//! nothing changes for an app that never tunes.
//!
//! A tune file is JSON with one object per part, each naming only the knobs it changes:
//!
//! ```json
//! { "physics": { "ring_hz": 6.0 }, "liquid": { "wall_grip": 8.0 } }
//! ```
//!
//! [`watch`] starts a thread that looks at the file about twice a second; when it changes, the new
//! values take over at once and [`generation`] goes up. Apps poll `generation` once a frame and,
//! when it moved, redo whatever they worked out from their settings (a knob read only when settings
//! are applied, such as `physics.ring_hz`, takes effect then). A file with a mistake changes
//! nothing: the last good values stay and [`status`] says what was wrong. No file means every
//! knob is at its built-in value. Next to the file the watcher writes `tune-knobs.json`, the list
//! of every knob with its value, range and description, rewritten after each change of the file
//! with the values now and a `status` line.

use crate::bank::json::Json;
use crate::fluid::FluidCore;
use crate::physics::GooPhysics;
use crate::slosh::Slosh;
use crate::sound::{fx, LowCut, SynthMixer, Voice};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// One tunable number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knob {
    /// Which part of the engine it belongs to: `physics`, `liquid`, `look` or `sound`.
    pub part: &'static str,
    /// Its name in a tune file, within its part.
    pub name: &'static str,
    /// Its built-in value.
    pub default: f32,
    /// The least and most a tune file may set (a value outside is held inside, and reported).
    pub min: f32,
    pub max: f32,
    /// What it does, in plain words.
    pub about: &'static str,
}

/// The parts a tune file may hold, in the order the knob list shows them.
pub const PARTS: [&str; 4] = ["physics", "liquid", "look", "sound"];

macro_rules! knobs {
    ($( $id:ident = $part:literal $name:literal $def:expr, $lo:expr, $hi:expr, $about:literal; )*) => {
        /// Each knob's place in [`KNOBS`], named as in the code it replaces.
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(usize)]
        pub enum K { $($id),* }

        /// Every tunable number.
        pub static KNOBS: &[Knob] = &[
            $( Knob { part: $part, name: $name, default: $def, min: $lo, max: $hi, about: $about } ),*
        ];

        const COUNT: usize = [$(stringify!($id)),*].len();
        const ALL: [K; COUNT] = [$(K::$id),*];
    };
}

knobs! {
    // The gel body's spring and its rim (read when an app applies its settings).
    RING_HZ = "physics" "ring_hz" GooPhysics::HZ, 1.0, 20.0,
        "How fast the gel rings at 100% Stiffness, times a second. Higher is a tighter, quicker wobble.";
    SETTLE_MS = "physics" "settle_ms" GooPhysics::SETTLE_MS, 20.0, 2000.0,
        "How long a wobble takes to settle at 100% Damping, ms. Higher wobbles longer.";
    THROW_REF = "physics" "throw_speed" GooPhysics::THROW_REF, 0.5, 40.0,
        "The finger speed that counts as a plain snap, items a second. Lower makes slow swipes throw harder.";
    THROW_TOP = "physics" "throw_most" GooPhysics::THROW_TOP, 1.0, 10.0,
        "How many times a plain snap's kick the fastest swipe may give.";
    TENSION_TOP = "physics" "tension_most" GooPhysics::TENSION_TOP, 1.0, 4.0,
        "At full Surface tension, how many times faster the squash rings than the gel alone.";
    SKIN_TOP = "physics" "skin_most" GooPhysics::SKIN_TOP, 1.0, 5.0,
        "At full Skin tightness, how many times faster the squash rings.";
    RIM3_K = "physics" "rim_wobble_3" GooPhysics::RIM3_K, 0.0, 0.5,
        "How far the rim bends in its three-lobed wobble, as a share of the radius.";
    RIM4_K = "physics" "rim_wobble_4" GooPhysics::RIM4_K, 0.0, 0.5,
        "How far the rim bends in its four-lobed wobble, as a share of the radius.";
    BREATH_K = "physics" "breath" GooPhysics::BREATH_K, 0.0, 0.5,
        "How much the gel's size breathes in and out, as a share of the radius.";

    // The liquid inside (read every step).
    WALL_PUSH = "liquid" "wall_push" FluidCore::WALL_PUSH, 0.0, 60.0,
        "How hard a moving wall pushes the liquid next to it.";
    SQUEEZE_DAMP = "liquid" "squeeze_damp" FluidCore::SQUEEZE_DAMP, 0.0, 2.0,
        "How quickly the liquid calms after the shape is squeezed.";
    JIGGLE = "liquid" "jiggle" FluidCore::JIGGLE, 0.0, 0.05,
        "Tiny random stirring that keeps the liquid alive when nothing touches it.";
    DIFFUSION = "liquid" "ink_spread" FluidCore::DIFFUSION, 0.0, 5.0,
        "How fast the ink blurs into the liquid around it.";
    EDDY_TURN = "liquid" "eddy_turn" FluidCore::EDDY_TURN, 0.0, 3.0,
        "How much the Turbulence setting changes the swirling: 0 not at all, 1 fully.";
    SWIRL_KEEP = "liquid" "swirl_keep" FluidCore::SWIRL_KEEP, 0.0, 20.0,
        "How strongly small swirls are kept from fading. Higher keeps fine patterns alive longer.";
    SWIRL_SHARE = "liquid" "swirl_share" FluidCore::SWIRL_SHARE, 0.0, 1.0,
        "How much of a push turns into swirling rather than straight flow.";
    WALL_GRIP = "liquid" "wall_grip" FluidCore::WALL_GRIP, 0.0, 30.0,
        "How much the walls drag on the liquid next to them.";
    WALL_SLIP = "liquid" "wall_slip" FluidCore::WALL_SLIP, 0.0, 1.0,
        "How freely the liquid slides along the walls (1 = no grip at all).";
    TUMBLE = "liquid" "sparkle_spin_speed" FluidCore::TUMBLE, 0.0, 10.0,
        "The liquid speed at which sparkles spin their fastest. Lower makes them spin sooner.";
    SLOSH_RIM_STRAIN = "liquid" "rim_strain" Slosh::RIM_STRAIN, 0.0, 3.0,
        "How much a bending rim stirs the liquid.";

    // Drawn on the processor (the shader's own numbers come with shader reloading).
    GLINT_B = "look" "sparkle_flash_at" FluidCore::GLINT_B, 0.5, 1.0,
        "How bright a sparkle must turn to flash. Lower makes more sparkles flash.";

    // Sound (read as each sound plays).
    VOICE_LEVEL = "sound" "voice_level" crate::sound::VOICE_LEVEL, 0.0, 1.0,
        "How loud the click sounds are.";
    GOO_LEVEL = "sound" "goo_level" SynthMixer::GOO_LEVEL, 0.0, 1.0,
        "How loud each goo sound is at its 100% level.";
    VIBRATO = "sound" "vibrato" Voice::VIBRATO, 0.0, 0.5,
        "How much a held sound's pitch wavers.";
    SWAY = "sound" "sway" SynthMixer::SWAY, 0.0, 1.0,
        "How far sounds move left and right with the finger.";
    BUBBLES_HZ = "sound" "bubbles_hz" SynthMixer::BUBBLES_HZ, 1.0, 200.0,
        "How many bubbles a second the liquid's bubbling makes at most.";
    LIQUID_SWELL_MS = "sound" "liquid_swell_ms" Voice::LIQUID_SWELL_MS, 1.0, 500.0,
        "How quickly the liquid sound swells when the liquid starts moving, ms.";
    LOW_CUT_HZ = "sound" "low_cut_hz" LowCut::HZ, 20.0, 1000.0,
        "Sounds below this pitch are cut, Hz. Lower lets more bass through.";
    LEVEL_K = "sound" "effect_loudness" fx::LEVEL_K, 0.0, 2.0,
        "How much a sound effect (squash, wobble) can change loudness.";
    SHIFT_CENTS = "sound" "effect_pitch_shift" fx::SHIFT_CENTS, 0.0, 2400.0,
        "How far a pitch-shift effect moves the pitch, cents (100 = a semitone).";
    FOLLOW_CENTS = "sound" "effect_pitch_follow" fx::FOLLOW_CENTS, 0.0, 2400.0,
        "How far a pitch-follow effect moves the pitch, cents.";
}

/// Set values, as `f32` bits; [`UNSET`] means the built-in value.
static VALUES: [AtomicU32; COUNT] = [const { AtomicU32::new(UNSET) }; COUNT];
const UNSET: u32 = u32::MAX;
static GENERATION: AtomicU32 = AtomicU32::new(0);
static STATUS: Mutex<String> = Mutex::new(String::new());

/// The knob's value now: what the tune file set, or its built-in value.
#[inline]
pub fn get(k: K) -> f32 {
    let i = k as usize;
    match VALUES[i].load(Ordering::Relaxed) {
        UNSET => KNOBS[i].default,
        bits => f32::from_bits(bits),
    }
}

/// Goes up by one each time the tuned values change. An app polls it once a frame and, when it
/// moved, applies its settings again.
pub fn generation() -> u32 {
    GENERATION.load(Ordering::Relaxed)
}

/// What the last look at the tune file found, one line for a debug box ("" before [`watch`]).
pub fn status() -> String {
    STATUS.lock().map(|s| s.clone()).unwrap_or_default()
}

/// The knob called `name` in `part`.
pub fn find(part: &str, name: &str) -> Option<K> {
    KNOBS
        .iter()
        .position(|k| k.part == part && k.name == name)
        .map(|i| ALL[i])
}

/// What reading a tune file's text found.
#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    /// The value for each knob, `None` for its built-in value.
    pub values: Vec<Option<f32>>,
    /// Parts or names it doesn't know (`part.name`), left out.
    pub unknown: Vec<String>,
    /// Knobs given a value outside their range, held inside it.
    pub held: Vec<String>,
}

/// Reads a tune file's text: `Err` with what's wrong when it isn't a tune file at all.
pub fn read(text: &str) -> Result<Read, String> {
    let json = Json::parse(text).ok_or("isn't valid JSON (a missing comma or quote?)")?;
    let Json::Obj(parts) = json else {
        return Err("should be one { } object with physics, liquid, look and sound inside".into());
    };
    let mut out = Read {
        values: vec![None; COUNT],
        unknown: Vec::new(),
        held: Vec::new(),
    };
    for (part, body) in &parts {
        let Json::Obj(members) = body else {
            out.unknown.push(part.clone());
            continue;
        };
        if !PARTS.contains(&part.as_str()) {
            out.unknown.push(part.clone());
            continue;
        }
        for (name, v) in members {
            let (Some(k), Some(x)) = (find(part, name), v.num()) else {
                out.unknown.push(format!("{part}.{name}"));
                continue;
            };
            let knob = KNOBS[k as usize];
            let x = x as f32;
            if !x.is_finite() {
                out.unknown.push(format!("{part}.{name}"));
                continue;
            }
            let held = x.clamp(knob.min, knob.max);
            if held != x {
                out.held.push(format!("{part}.{name}"));
            }
            out.values[k as usize] = Some(held);
        }
    }
    Ok(out)
}

/// Makes `values` the tuned values (`None`: built-in) and moves [`generation`] on.
pub fn set(values: &[Option<f32>]) {
    for (i, slot) in VALUES.iter().enumerate() {
        let bits = values.get(i).copied().flatten().map_or(UNSET, f32::to_bits);
        slot.store(bits, Ordering::Relaxed);
    }
    GENERATION.fetch_add(1, Ordering::Release);
}

/// Every knob back at its built-in value.
pub fn reset() {
    set(&[]);
}

/// The list of every knob, as JSON: what the last look at the tune file found (`status`), then each
/// part, each name with its value now, built-in value, range and description.
pub fn knobs_json() -> String {
    let num = |x: f32| Json::Num((x as f64 * 1e6).round() / 1e6);
    let parts: Vec<(String, Json)> = PARTS
        .iter()
        .map(|&part| {
            let members = KNOBS
                .iter()
                .enumerate()
                .filter(|(_, k)| k.part == part)
                .map(|(i, k)| {
                    let now = match VALUES[i].load(Ordering::Relaxed) {
                        UNSET => k.default,
                        bits => f32::from_bits(bits),
                    };
                    let o = Json::Obj(vec![
                        ("value".into(), num(now)),
                        ("built_in".into(), num(k.default)),
                        ("min".into(), num(k.min)),
                        ("max".into(), num(k.max)),
                        ("about".into(), Json::Str(k.about.into())),
                    ]);
                    (k.name.to_string(), o)
                })
                .collect();
            (part.to_string(), Json::Obj(members))
        })
        .collect();
    let mut all = vec![("status".to_string(), Json::Str(status()))];
    all.extend(parts);
    Json::Obj(all).write()
}

/// The file `watch` is looking at, so a second call only moves it.
static WATCHED: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The tune file being watched, if any (an engine loaded as a file is told it: `link::install`).
pub fn watched() -> Option<PathBuf> {
    WATCHED.lock().ok().and_then(|w| w.clone())
}

/// How often the watcher looks at the file.
pub const LOOK_EVERY: Duration = Duration::from_millis(500);

/// Starts looking at the tune file at `path` about twice a second, on a thread of its own, and
/// writes the knob list next to it. Calling it again only changes the file it looks at.
pub fn watch(path: &Path) {
    let first = {
        let Ok(mut w) = WATCHED.lock() else { return };
        let first = w.is_none();
        *w = Some(path.to_path_buf());
        first
    };
    if first {
        let _ = std::thread::Builder::new()
            .name("engine-tune".into())
            .spawn(|| {
                let mut seen: Option<(Option<SystemTime>, u64)> = None;
                let mut path: Option<PathBuf> = None;
                loop {
                    let now = WATCHED.lock().ok().and_then(|w| w.clone());
                    if now != path {
                        path = now;
                        seen = None;
                        if let Some(p) = &path {
                            write_knobs(p);
                        }
                    }
                    if let Some(p) = &path {
                        look(p, &mut seen);
                    }
                    std::thread::sleep(LOOK_EVERY);
                }
            });
    }
}

/// Writes `tune-knobs.json` next to the tune file at `path` (when watching starts, and after each
/// change of the file).
pub fn write_knobs(path: &Path) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::write(dir.join("tune-knobs.json"), knobs_json());
    }
}

/// One look at the file: when its time or size moved since `seen`, read it and apply it.
fn look(path: &Path, seen: &mut Option<(Option<SystemTime>, u64)>) {
    let meta = std::fs::metadata(path).ok();
    let stamp = meta.as_ref().map(|m| (m.modified().ok(), m.len()));
    if stamp.is_some() && stamp == *seen {
        return;
    }
    if stamp.is_none() && seen.is_some_and(|s| s.1 == u64::MAX) {
        return;
    }
    let Some(stamp) = stamp else {
        // No file: everything at its built-in value.
        *seen = Some((None, u64::MAX));
        if (0..COUNT).any(|i| VALUES[i].load(Ordering::Relaxed) != UNSET) {
            reset();
        }
        say("tune: no file, built-in values".into());
        return;
    };
    *seen = Some(stamp);
    let line = match std::fs::read_to_string(path) {
        Err(e) => format!("tune: can't read the file ({e}), kept last values"),
        Ok(text) => apply_text(&text),
    };
    say(line);
    // The knob list again, with the values now and this status, so a check needs no screen.
    write_knobs(path);
}

/// Reads and applies a tune file's text; the one-line report for the debug box.
pub fn apply_text(text: &str) -> String {
    match read(text) {
        Err(e) => format!("tune: file {e}, kept last values"),
        Ok(r) => {
            set(&r.values);
            let n = r.values.iter().filter(|v| v.is_some()).count();
            let mut line = format!("tune: {n} tuned (#{})", generation());
            if !r.unknown.is_empty() {
                line += &format!(", unknown: {}", r.unknown.join(" "));
            }
            if !r.held.is_empty() {
                line += &format!(", held in range: {}", r.held.join(" "));
            }
            line
        }
    }
}

fn say(line: String) {
    if let Ok(mut s) = STATUS.lock() {
        *s = line;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_knob_is_found_by_its_part_and_name_and_starts_in_range() {
        for (i, k) in KNOBS.iter().enumerate() {
            assert!(PARTS.contains(&k.part), "{}", k.name);
            assert_eq!(
                find(k.part, k.name).map(|k| k as usize),
                Some(i),
                "{}",
                k.name
            );
            assert!(
                k.min <= k.default && k.default <= k.max,
                "{}.{}",
                k.part,
                k.name
            );
        }
    }

    #[test]
    fn a_file_sets_only_what_it_names_and_holds_values_in_range() {
        let r = read(r#"{"physics":{"ring_hz":7,"nope":1},"liquid":{"wall_slip":99},"what":{}}"#)
            .unwrap();
        assert_eq!(r.values[K::RING_HZ as usize], Some(7.0));
        assert_eq!(r.values[K::WALL_SLIP as usize], Some(1.0));
        assert_eq!(r.values.iter().filter(|v| v.is_some()).count(), 2);
        assert_eq!(
            r.unknown,
            vec!["physics.nope".to_string(), "what".to_string()]
        );
        assert_eq!(r.held, vec!["liquid.wall_slip".to_string()]);
    }

    #[test]
    fn a_broken_file_is_refused() {
        assert!(read(r#"{"physics":{"ring_hz":7,}"#).is_err());
        assert!(read("[1]").is_err());
    }

    #[test]
    fn the_knob_list_is_json_with_every_knob() {
        let j = Json::parse(&knobs_json()).unwrap();
        for k in KNOBS {
            assert!(
                j.get(k.part).and_then(|p| p.get(k.name)).is_some(),
                "{}",
                k.name
            );
        }
    }
}
