//! The item click: how a click's settings become the notes the mixer plays.
//!
//! Port of swipely `gesture/RatchetSynth.kt` (`ClickTuning`, `Pitch`, `RatchetSynth.fill`),
//! `gesture/Melodies.kt`, `SoundFx` and the sound parts of `ClickSound` (`play`, `strike`,
//! `melodyNote`, `withFx`, `voiced`). Same `f32` maths in the same order
//! (`engine/spec/click/patches.csv`). The app says when a click happens and where; the notes it
//! gets back go to [`SynthMixer::start`](crate::sound::SynthMixer::start).

use crate::physics::GooPhysics;
use crate::sound::{fx, Instrument, Patch, Tone};

/// Which feedback a click is (swipely's `Haptic`, in its order).
pub mod kind {
    /// Onto an item: the lightest click.
    pub const TICK: i32 = 0;
    /// An action ran.
    pub const CLICK: i32 = 1;
    /// Into an item: a level opened.
    pub const HEAVY: i32 = 2;
}

/// Pitch in Hz as note numbers (MIDI: 69 is A4, 440 Hz).
pub mod pitch {
    pub const LOW: i32 = 16;
    pub const HIGH: i32 = 126;
    pub const DEFAULT: i32 = 88;

    pub fn hz(note: i32) -> f32 {
        (440.0 * 2f64.powf((note - 69) as f64 / 12.0)) as f32
    }

    pub fn nearest(hz: f32) -> i32 {
        let l = ((hz.max(1.0) / 440.0) as f64).ln() as f32 / (2f32 as f64).ln() as f32;
        crate::jm::round(69.0 + 12.0 * l).clamp(LOW, HIGH)
    }
}

/// The instruments by name, as swipely stores them (`Instruments.IDS`).
pub const INSTRUMENTS: [&str; 12] = [
    "ratchet", "sine", "triangle", "square", "saw", "noise", "pluck", "wood", "bell", "glass",
    "soft", "built",
];

/// `Instruments.indexOf`: an unknown name is the ratchet.
pub fn instrument_of(id: &str) -> Instrument {
    INSTRUMENTS
        .iter()
        .position(|n| *n == id)
        .map_or(Instrument::Ratchet, |i| Instrument::ALL[i])
}

/// How the click sounds; every value as its settings slider shows it (swipely `ClickTuning`).
#[derive(Clone, Debug, PartialEq)]
pub struct ClickTuning {
    pub pitch_pct: i32,
    pub pitch_note: i32,
    pub sharpness_pct: i32,
    pub ring_level: i32,
    pub body_pct: i32,
    pub double_pct: i32,
    pub variation_pct: i32,
    pub contrast_pct: i32,
    pub wobble_overshoot_pct: i32,
    pub wobble_squash_pct: i32,
    pub wobble_hz_tenths: i32,
    pub wobble_settle_ms: i32,
    pub wobble_depth_cents: i32,
    pub wobble_alone: bool,
    pub octave: i32,
    pub instrument: String,
    /// What a built sound is made of (instrument `built`).
    pub tone: Tone,
    pub attack_ms: i32,
    pub hold_pct: i32,
    pub release_ms: i32,
    pub repeat_count: i32,
    pub repeat_gap_ms: i32,
    pub repeat_fade_pct: i32,
}

impl Default for ClickTuning {
    fn default() -> Self {
        Self {
            pitch_pct: 115,
            pitch_note: 0,
            sharpness_pct: 65,
            ring_level: 13,
            body_pct: 35,
            double_pct: 0,
            variation_pct: 0,
            contrast_pct: 0,
            wobble_overshoot_pct: 0,
            wobble_squash_pct: 0,
            wobble_hz_tenths: 50,
            wobble_settle_ms: 160,
            wobble_depth_cents: 0,
            wobble_alone: false,
            octave: 0,
            instrument: "ratchet".into(),
            tone: Tone::default(),
            attack_ms: 0,
            hold_pct: 0,
            release_ms: 150,
            repeat_count: 1,
            repeat_gap_ms: 60,
            repeat_fade_pct: 30,
        }
    }
}

/// The plain click's pitch at 100 %, Hz.
pub const BASE_HZ: f32 = 1_150.0;
/// Ring level up to which the Ratchet only rings longer.
pub const RING_TUNED: i32 = 50;

impl ClickTuning {
    pub fn base_hz(&self) -> f32 {
        if self.pitch_note > 0 {
            pitch::hz(self.pitch_note.clamp(pitch::LOW, pitch::HIGH))
        } else {
            BASE_HZ * self.pitch_pct.clamp(10, 400) as f32 / 100.0
        }
    }

    pub fn note(&self) -> i32 {
        if self.pitch_note > 0 {
            self.pitch_note.clamp(pitch::LOW, pitch::HIGH)
        } else {
            pitch::nearest(self.base_hz())
        }
    }

    /// The pulses it plays: count, gap (ms) and each one's level against the one before.
    pub fn pulses(&self) -> (i32, f32, f32) {
        if self.repeat_count <= 1 && self.double_pct > 0 {
            return (2, 1.8, self.double_pct.clamp(0, 100) as f32 / 200.0);
        }
        (
            self.repeat_count.clamp(1, 5),
            self.repeat_gap_ms.clamp(1, 1_000) as f32,
            1.0 - self.repeat_fade_pct.clamp(0, 100) as f32 / 100.0,
        )
    }
}

const PICK: [f32; 4] = [1.0, 1.0, 1.0, 0.8];

fn shape(k: i32) -> [f32; 4] {
    match k {
        kind::HEAVY => [0.85, 1.25, 1.4, 0.9],
        kind::CLICK => [0.92, 1.1, 1.2, 1.0],
        _ => PICK,
    }
}

/// `RatchetSynth.fill`: `p` set to play `t` as a `k` click, `variant` of its renders, `cents` from its plain pitch.
pub fn fill(p: &mut Patch, t: &ClickTuning, k: i32, variant: i32, cents: f32) {
    let vary = t.variation_pct.clamp(0, 100) as f32 / 100.0;
    let c = t.contrast_pct.clamp(0, 100) as f32 / 100.0;
    let s = shape(k);
    let pitch_k = PICK[0] + (s[0] - PICK[0]) * c;
    p.instrument = instrument_of(&t.instrument);
    p.tone = t.tone;
    p.hz = t.base_hz()
        * pitch_k
        * 2f64.powf((cents / 1200.0 + t.octave.clamp(-4, 4) as f32) as f64) as f32;
    p.ring_k = PICK[1] + (s[1] - PICK[1]) * c;
    p.body_k = PICK[2] + (s[2] - PICK[2]) * c;
    p.level = PICK[3] + (s[3] - PICK[3]) * c;
    p.pan = 0.0;
    p.sharp = t.sharpness_pct.clamp(0, 100) as f32 / 100.0;
    p.ring = t.ring_level.clamp(0, 100);
    p.body = t.body_pct.clamp(0, 100) as f32 / 100.0;
    p.delay_ms = 0.0;
    p.vary = vary;
    p.seed = (if vary > 0.0 { variant } else { 0 })
        .wrapping_mul(7919)
        .wrapping_add((if c > 0.0 { k } else { 0 }).wrapping_mul(104_729))
        .wrapping_add(1);
    p.attack_ms = t.attack_ms.clamp(0, 2_000) as f32;
    p.hold = t.hold_pct.clamp(0, 100) as f32 / 100.0;
    p.release_ms = t.release_ms.clamp(5, 3_000) as f32;
    p.glide_from_hz = 0.0;
    p.glide_ms = 0.0;
    let moves = t.wobble_overshoot_pct > 0 || t.wobble_squash_pct > 0;
    if t.wobble_depth_cents > 0 && moves {
        p.wob_depth = t.wobble_depth_cents.clamp(0, 1_200) as f32;
        p.wob_hz = t.wobble_hz_tenths.clamp(5, 300) as f32 / 10.0;
        p.wob_settle_ms = t.wobble_settle_ms.clamp(10, 3_000) as f32;
        p.wob_overshoot = t.wobble_overshoot_pct.clamp(0, 100) as f32 / 100.0;
        p.wob_squash = t.wobble_squash_pct.clamp(0, 100) as f32 / 100.0;
        p.wob_ring_ms = t.wobble_settle_ms.clamp(10, 3_000) as f32 * 1.2;
        p.wob_alone = t.wobble_alone;
    } else {
        p.wob_depth = 0.0;
        p.wob_ring_ms = 0.0;
        p.wob_alone = false;
        p.wob_overshoot = 0.0;
        p.wob_squash = 0.0;
    }
    p.reverb = 0.0;
}

/// The tunes a click can play, one note per click (swipely `Melodies`). All public domain.
pub mod melodies {
    pub const OFF: &str = "off";

    /// (id, label, score).
    pub const TUNES: &[(&str, &str, &str)] = &[
        ("ode_to_joy", "Ode to Joy", "E E F G G F E D C C D E E D D E E F G G F E D C C D E D C C"),
        ("fur_elise", "Für Elise", "E5 D#5 E5 D#5 E5 B4 D5 C5 A4 C4 E4 A4 B4 E4 G#4 B4 C5"),
        ("morning_mood", "Morning Mood", "G E D C D E G E D C D E D E G E G A E A G E D C"),
        ("mountain_king", "In the Hall of the Mountain King", "B3 C#4 D4 E4 F#4 D4 F#4 F4 C#4 F4 E4 C4 E4 B3 C#4 D4 E4 F#4 D4 F#4 B4 A4 F#4 D4 F#4 A4"),
        ("nachtmusik", "Eine kleine Nachtmusik", "G4 D4 G4 D4 G4 D4 G4 B4 D5 C5 A4 C5 A4 C5 A4 F#4 A4 D4"),
        ("canon", "Canon in D", "F#5 E5 D5 C#5 B4 A4 B4 C#5 D5 C#5 B4 A4 G4 F#4 G4 E4"),
        ("swan_lake", "Swan Lake", "F#4 B3 C#4 D4 E4 F#4 D4 F#4 D4 F#4 B3 D4 B3 G3 D4 B3"),
        ("william_tell", "William Tell finale", "E4 E4 E4 E4 E4 E4 A4 B4 C5 E4 E4 E4 C5 A4 B4 G4"),
        ("valkyries", "Ride of the Valkyries", "F#3 B3 F#3 B3 D4 B3 D4 F#4 D4 F#4 A4 F#4 A4 C#5"),
        ("habanera", "Habanera", "D5 C#5 C5 C5 B4 Bb4 A4 A4 Ab4 G4 F4 E4 F4 E4"),
        ("toreador", "Toreador Song", "C5 D5 C5 A4 A4 A4 G4 A4 Bb4 A4 Bb4 G4 C5 A4 F4"),
        ("blue_danube", "The Blue Danube", "D4 F#4 A4 A4 A5 F#5 D4 F#4 A4 A4 A5 G5 C#4 E4 B4 B4 B5 G5"),
        ("spring", "Spring (Vivaldi)", "E5 G#5 G#5 G#5 F#5 E5 B5 B5 A5 G#5 G#5 G#5 F#5 E5 B5"),
        ("turkish_march", "Turkish March", "B4 A4 G#4 A4 C5 D5 C5 B4 C5 E5 F5 E5 D#5 E5 B5 A5 G#5 A5 B5 A5 G#5 A5 C6"),
        ("gymnopedie", "Gymnopédie No. 1", "F#5 A5 G5 F#5 C#5 B4 C#5 D5 A4"),
        ("new_world", "New World Largo", "E4 G4 G4 E4 D4 C4 D4 E4 G4 E4 D4 E4 G4 G4 E4 D4 C4 D4 E4 D4 C4 C4"),
        ("lullaby", "Brahms' Lullaby", "E4 E4 G4 E4 E4 G4 E4 G4 C5 B4 A4 A4 G4 D4 E4 F4 D4 D4 E4 F4 D4 F4 B4 A4 G4 B4 C5"),
        ("can_can", "Can-can", "C4 D4 F4 E4 D4 G4 G4 G4 A4 E4 F4 D4 A4 A4 A4 C5 B4 A4 G4 F4"),
        ("twinkle", "Twinkle Twinkle", "C C G G A A G F F E E D D C"),
        ("frere_jacques", "Frère Jacques", "C D E C C D E C E F G E F G G A G F E C G A G F E C C G3 C C G3 C"),
        ("greensleeves", "Greensleeves", "A4 C5 D5 E5 F5 E5 D5 B4 G4 A4 B4 C5 A4 A4 G#4 A4 B4 G#4 E4"),
        ("scarborough", "Scarborough Fair", "D4 D4 A4 A4 E4 F4 E4 D4 A4 C5 D5 C5 A4 B4 G4 A4"),
        ("amazing_grace", "Amazing Grace", "D4 G4 B4 G4 B4 A4 G4 E4 D4 D4 G4 B4 G4 B4 A4 D5"),
        ("auld_lang_syne", "Auld Lang Syne", "C4 F4 F4 F4 A4 G4 F4 G4 A4 F4 F4 A4 C5 D5"),
        ("oh_susanna", "Oh Susanna", "C4 D4 E4 G4 G4 A4 G4 E4 C4 D4 E4 E4 D4 C4 D4"),
        ("saints", "When the Saints", "C4 E4 F4 G4 C4 E4 F4 G4 C4 E4 F4 G4 E4 C4 E4 D4"),
        ("korobeiniki", "Korobeiniki", "E5 B4 C5 D5 C5 B4 A4 A4 C5 E5 D5 C5 B4 C5 D5 E5 C5 A4 A4"),
        ("sakura", "Sakura Sakura", "A4 A4 B4 A4 A4 B4 A4 B4 C5 B4 A4 B4 A4 F4 E4 C4 E4 F4 E4 E4 C4 B3"),
        ("arirang", "Arirang", "G4 A4 G4 A4 C5 D5 C5 A4 G4 A4 C5 A4 G4 E4 D4"),
        ("cucaracha", "La Cucaracha", "C4 C4 C4 F4 A4 C4 C4 C4 F4 A4 F4 F4 E4 E4 D4 D4 C4"),
        ("jingle_bells", "Jingle Bells", "E E E E E E E G C D E F F F F F E E E E D D E D G"),
        ("silent_night", "Silent Night", "G4 A4 G4 E4 G4 A4 G4 E4 D5 D5 B4 C5 C5 G4"),
        ("deck_the_halls", "Deck the Halls", "G4 F4 E4 D4 C4 D4 E4 C4 D4 E4 F4 D4 E4 D4 C4 B3 C4"),
        ("merry_christmas", "We Wish You a Merry Christmas", "D4 G4 G4 A4 G4 F#4 E4 E4 E4 A4 A4 B4 A4 G4 F#4 D4 D4 B4 B4 C5 B4 A4 G4 E4"),
        ("carol_bells", "Carol of the Bells", "Bb4 A4 Bb4 G4 Bb4 A4 Bb4 G4 D5 C5 D5 Bb4 D5 C5 D5 Bb4"),
        ("westminster", "Westminster chimes", "G#4 F#4 E4 B3 E4 G#4 F#4 B3 E4 F#4 G#4 E4 G#4 E4 F#4 B3 B3 F#4 G#4 E4"),
        ("music_box", "Music box", "C4 E4 G4 C5 E5 G5 E5 C5 G4 E4"),
        ("major_arpeggio", "Major arpeggio", "C4 E4 G4 C5 E5 G5"),
        ("minor_arpeggio", "Minor arpeggio", "A3 C4 E4 A4 C5 E5"),
        ("seventh_arpeggio", "Seventh arpeggio", "C4 E4 G4 Bb4 C5 E5 G5 Bb5"),
        ("octave_run", "Rising octave run", "C4 D4 E4 F4 G4 A4 B4 C5"),
    ];

    /// `id`'s notes as cents around the middle of its range; `None` for Off or an unknown tune.
    pub fn notes(id: &str) -> Option<Vec<i32>> {
        if id == OFF {
            return None;
        }
        let (_, _, score) = TUNES.iter().find(|t| t.0 == id)?;
        let semis = parse(score);
        let (lo, hi) = (*semis.iter().min()?, *semis.iter().max()?);
        let mid = (lo + hi) / 2;
        Some(semis.iter().map(|s| (s - mid) * 100).collect())
    }

    /// "C#4 Bb3 E" as semitones from middle C; a note without an octave is in octave 4.
    pub fn parse(score: &str) -> Vec<i32> {
        score
            .split(' ')
            .filter(|n| !n.trim().is_empty())
            .map(|n| {
                let b = n.as_bytes();
                let base = match b[0] {
                    b'C' => 0,
                    b'D' => 2,
                    b'E' => 4,
                    b'F' => 5,
                    b'G' => 7,
                    b'A' => 9,
                    _ => 11,
                };
                let mut i = 1;
                let mut acc = 0;
                while i < b.len() && (b[i] == b'#' || b[i] == b'b') {
                    acc += if b[i] == b'#' { 1 } else { -1 };
                    i += 1;
                }
                let octave = if i < b.len() {
                    n[i..].parse().unwrap_or(4)
                } else {
                    4
                };
                (octave - 4) * 12 + base + acc
            })
            .collect()
    }
}

/// The global sound effects that make each item click a little differently (swipely `SoundFx`).
#[derive(Clone, Debug, PartialEq)]
pub struct SoundFx {
    pub scale: String,
    pub direction: String,
    pub melody: String,
    pub melody_mode: String,
    pub wobble_depth_cents: i32,
    pub step_cents: i32,
    pub glide_ms: i32,
    pub chord: String,
    pub character_pct: i32,
    pub speed_pct: i32,
    pub variation_pct: i32,
    pub contrast_pct: i32,
}

impl Default for SoundFx {
    fn default() -> Self {
        Self {
            scale: Self::SCALE_OFF.into(),
            direction: Self::DIR_UP.into(),
            melody: melodies::OFF.into(),
            melody_mode: Self::MELODY_PLACE.into(),
            wobble_depth_cents: 0,
            step_cents: 40,
            glide_ms: 0,
            chord: Self::CHORD_OFF.into(),
            character_pct: 0,
            speed_pct: 0,
            variation_pct: 0,
            contrast_pct: 0,
        }
    }
}

impl SoundFx {
    pub const RANGE_CENTS: f32 = 3_600.0;
    pub const CHORD_OFF: &'static str = "off";
    pub const CHORD_FIFTH: &'static str = "fifth";
    pub const CHORD_OCTAVE: &'static str = "octave";
    pub const MELODY_PLACE: &'static str = "place";
    pub const MELODY_SEQUENCE: &'static str = "sequence";
    pub const DIR_UP: &'static str = "up";
    pub const DIR_DOWN: &'static str = "down";
    pub const DIR_SWIPE: &'static str = "swipe";
    pub const SCALE_OFF: &'static str = "off";
    pub const SCALE_SMOOTH: &'static str = "smooth";

    /// Each scale's notes within an octave, cents from its root.
    pub fn scale_notes(scale: &str) -> Option<&'static [i32]> {
        Some(match scale {
            "major" => &[0, 200, 400, 500, 700, 900, 1100],
            "pentatonic" => &[0, 200, 400, 700, 900],
            "lydian" => &[0, 200, 400, 600, 700, 900, 1100],
            "minor" => &[0, 200, 300, 500, 700, 800, 1000],
            "pentatonic_minor" => &[0, 300, 500, 700, 1000],
            "harmonic_minor" => &[0, 200, 300, 500, 700, 800, 1100],
            "dorian" => &[0, 200, 300, 500, 700, 900, 1000],
            "blues" => &[0, 300, 500, 600, 700, 1000],
            "hirajoshi" => &[0, 200, 300, 700, 800],
            "double_harmonic" => &[0, 100, 400, 500, 700, 800, 1100],
            "whole_tone" => &[0, 200, 400, 600, 800, 1000],
            "semitones" => &[0, 100, 200, 300, 400, 500, 600, 700, 800, 900, 1000, 1100],
            "fifths" => &[0, 700],
            "octaves" => &[0],
            _ => return None,
        })
    }

    /// The note, cents from the plain pitch, the item at `place` of `count` gets; `None` when a tune plays by sequence.
    pub fn note_at(&self, place: i32, count: i32) -> Option<f32> {
        if let Some(tune) = melodies::notes(&self.melody) {
            if self.melody_mode == Self::MELODY_SEQUENCE || place < 0 {
                return None;
            }
            let n = tune.len() as i32;
            return Some(
                (tune[place.rem_euclid(n) as usize] + repeat_octave(place.div_euclid(n)) * 1200)
                    as f32,
            );
        }
        Some(fold(
            self.step_of(place, count),
            self.scale != Self::SCALE_SMOOTH,
        ))
    }

    /// Cents above the level's middle for item `index` of `count`, as the scale steps them.
    pub fn step_of(&self, index: i32, count: i32) -> f32 {
        if index < 0 || count < 2 {
            return 0.0;
        }
        let rel = index as f32 - (count - 1) as f32 / 2.0;
        if self.scale == Self::SCALE_SMOOTH {
            return rel * self.step_cents as f32;
        }
        let Some(notes) = Self::scale_notes(&self.scale) else {
            return 0.0;
        };
        let d = crate::jm::round(rel);
        let n = notes.len() as i32;
        (d.div_euclid(n) * 1200 + notes[d.rem_euclid(n) as usize]) as f32
    }
}

/// `cents` brought into the range a click can go: a scale's note moves by whole octaves, anything else is clamped.
pub fn fold(cents: f32, by_octave: bool) -> f32 {
    if !by_octave {
        return cents.clamp(-SoundFx::RANGE_CENTS, SoundFx::RANGE_CENTS);
    }
    let mut c = cents;
    while c > SoundFx::RANGE_CENTS {
        c -= 1200.0;
    }
    while c < -SoundFx::RANGE_CENTS {
        c += 1200.0;
    }
    c
}

/// The octave the `r`th repeat of a tune plays in: 0, up 1, down 1, up 2, down 2, then round again.
pub fn repeat_octave(r: i32) -> i32 {
    let k = r.rem_euclid(5);
    if k == 0 {
        0
    } else if k % 2 == 1 {
        (k + 1) / 2
    } else {
        -(k / 2)
    }
}

/// `GooFx.viscosityOf`: the liquid's viscosity as the sound reads it, from the body's mode damping.
pub fn viscosity_of(mode_damp: f32) -> f32 {
    if mode_damp > 0.0 {
        (((mode_damp * 3_600.0) as f64).log10() as f32 / 4.0).clamp(0.0, 1.0)
    } else {
        fx::WATER_VISCOSITY
    }
}

/// What the sound reads of the goo dot's gel body: its ring (Hz), its settling (ms) and how much
/// sooner the liquid's viscosity settles it ([`GooPhysics::mode_damp`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Goo {
    pub hz: f32,
    pub settle_ms: f32,
    pub mode_damp: f32,
}

impl From<&GooPhysics> for Goo {
    fn from(p: &GooPhysics) -> Self {
        Self {
            hz: p.hz,
            settle_ms: p.settle_ms,
            mode_damp: p.mode_damp,
        }
    }
}

impl Goo {
    /// The goo's viscosity as the sound reads it (its step, 0..1), and its settling, ms; with no
    /// goo, water and the default gel.
    pub fn of(g: Option<&Goo>) -> (f32, f32) {
        match g {
            Some(w) => (viscosity_of(w.mode_damp), w.settle_ms),
            None => (fx::WATER_VISCOSITY, fx::DEFAULT_SETTLE_MS),
        }
    }
}

/// Which feedback the click plays on, how loud and how it sounds (swipely `SoundSetup`, less its bank).
#[derive(Clone, Debug, PartialEq)]
pub struct ClickSetup {
    pub on: bool,
    pub volume_pct: i32,
    pub on_pick: bool,
    pub on_open: bool,
    pub on_run: bool,
    pub tuning: ClickTuning,
    pub fx: SoundFx,
    /// The goo's gel body, when it has one: the click's wobble and the goo it is in.
    pub wobble: Option<Goo>,
    /// Whether the menu drives sound at all (the sound bank's Menu part is on).
    pub menu_on: bool,
    pub voices: i32,
    pub stereo_pct: i32,
    pub reverb_pct: i32,
    pub room_pct: i32,
}

impl Default for ClickSetup {
    fn default() -> Self {
        Self {
            on: false,
            volume_pct: 70,
            on_pick: true,
            on_open: true,
            on_run: true,
            tuning: ClickTuning::default(),
            fx: SoundFx::default(),
            wobble: None,
            menu_on: true,
            voices: 6,
            stereo_pct: 0,
            reverb_pct: 0,
            room_pct: 50,
        }
    }
}

impl ClickSetup {
    /// Whether it plays for `k`.
    pub fn wants(&self, k: i32) -> bool {
        self.on
            && self.menu_on
            && match k {
                kind::TICK => self.on_pick,
                kind::HEAVY => self.on_open,
                _ => self.on_run,
            }
    }

    /// The mixer's own settings from these: (max voices, room, stereo, volume, viscosity, settle ms).
    pub fn mixer(&self) -> (i32, f32, f32, f32, f32, f32) {
        let (v, s) = Goo::of(self.wobble.as_ref());
        (
            self.voices.clamp(1, 16),
            self.room_pct.clamp(0, 100) as f32 / 100.0,
            self.stereo_pct.clamp(0, 100) as f32 / 100.0,
            self.volume_pct.clamp(0, 100) as f32 / 100.0,
            v,
            s,
        )
    }

    /// The goo a click or a goo's sound at `at` is in: its level's own body, or the global one.
    pub fn goo_at<'a>(&'a self, at: &'a GooAt) -> Option<&'a Goo> {
        match at {
            GooAt::Global => self.wobble.as_ref(),
            GooAt::Own(g) => g.as_ref(),
        }
    }

    /// The tuning with the effects that shape each note (`ClickSound.withFx`).
    pub fn with_fx(&self, wobble: Option<&Goo>) -> ClickTuning {
        let mut t = self.tuning.clone();
        t.variation_pct = self.fx.variation_pct;
        t.contrast_pct = self.fx.contrast_pct;
        if let Some(w) = wobble {
            t.wobble_hz_tenths = crate::jm::round(w.hz * 10.0);
            t.wobble_settle_ms = crate::jm::round(w.settle_ms);
        }
        t
    }
}

/// Where a click happens: its place `index` among `count` in its level, a stable hash of what it
/// is (`key`), each item's screen y (`ys`), for pitch that follows the screen (it follows the
/// list's order when they aren't all there), the item's own note
/// (`note`: semitones from the plain pitch, in place of any scale or tune), and the gel body of the
/// level it is in when that level has its own (`goo`).
#[derive(Clone, Copy, Debug, Default)]
pub struct ClickAt<'a> {
    pub index: i32,
    pub count: i32,
    pub key: Option<i32>,
    pub ys: Option<&'a [f32]>,
    pub note: Option<i32>,
    pub goo: GooAt,
}

/// Which gel body a click's wobble and goo come from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum GooAt {
    /// The global one ([`ClickSetup::wobble`]).
    #[default]
    Global,
    /// Its level's own: a body, or none.
    Own(Option<Goo>),
}

impl ClickAt<'_> {
    /// Its place counted the way `direction` says the pitch rises: 0 is the lowest.
    pub fn place(&self, direction: &str) -> i32 {
        let Some(ys) = self
            .ys
            .filter(|ys| ys.len() as i64 >= i64::from(self.count))
        else {
            return self.index;
        };
        if direction == SoundFx::DIR_SWIPE || !(0..self.count).contains(&self.index) {
            return self.index;
        }
        let mine = ys[self.index as usize];
        let up = direction == SoundFx::DIR_UP;
        ys.iter()
            .take(self.count as usize)
            .filter(|&&o| if up { o > mine } else { o < mine })
            .count() as i32
    }
}

/// How the app's moment sounds as it is struck: the kick the snap gives the body (1 a plain snap),
/// the finger's speed (0 slow to 1 fast) and where it is across the screen (0 left to 1 right, `None` unknown).
#[derive(Clone, Copy, Debug)]
pub struct ClickMoment {
    pub kick: f32,
    pub speed: f32,
    pub x: Option<f32>,
    pub now_ms: i64,
}

/// The click player (the sound parts of swipely `ClickSound`): turns each click into its notes.
#[derive(Clone, Debug, Default)]
pub struct Click {
    last_hz: f32,
    last_at: i64,
    turn: i32,
    melody_at: i32,
    melody_time: i64,
}

impl Click {
    pub const VOICES: i32 = 4;
    pub const MELODY_RESET_MS: i64 = 1_500;
    pub const CHARACTER_CENTS: f32 = 300.0;
    pub const SPEED_CENTS: f32 = 400.0;
    pub const GLIDE_WITHIN_MS: i64 = 1_500;

    pub fn new() -> Self {
        Self::default()
    }

    /// The notes `k`'s click at `at` plays with `s`, added to `out`; nothing when `s` doesn't want one.
    /// The first item of the result says whether a pick lets the held notes go first.
    pub fn play(
        &mut self,
        s: &ClickSetup,
        k: i32,
        at: Option<&ClickAt>,
        m: ClickMoment,
        out: &mut Vec<Patch>,
    ) -> bool {
        if !s.wants(k) {
            return false;
        }
        let fx = &s.fx;
        let hash = at.and_then(|a| a.key).unwrap_or(0);
        let ch = if at.and_then(|a| a.key).is_none() {
            0.0
        } else {
            fx.character_pct.clamp(0, 100) as f32 / 100.0
        };
        // On a scale the notes stay its own: character and speed then change tone and loudness, not pitch.
        let own = at.and_then(|a| a.note);
        let tune = if own.is_none() {
            melodies::notes(&fx.melody)
        } else {
            None
        };
        let tuned = own.is_some()
            || tune.is_some()
            || (fx.scale != SoundFx::SCALE_OFF && fx.scale != SoundFx::SCALE_SMOOTH);
        let mut cents = match (own, &tune) {
            (Some(n), _) => n as f32 * 100.0,
            (None, Some(t)) => self.melody_note(t, fx, at, m.now_ms) as f32,
            (None, None) => at.map_or(0.0, |a| fx.step_of(a.place(&fx.direction), a.count)),
        };
        if !tuned {
            cents += ch * Self::CHARACTER_CENTS * unit(hash);
        }
        let mut vol = s.volume_pct.clamp(0, 100) as f32 / 100.0;
        let mut bright = 0.0;
        if k == kind::TICK {
            let sp = m.speed * fx.speed_pct.clamp(0, 100) as f32 / 100.0;
            if !tuned {
                cents += sp * Self::SPEED_CENTS;
            }
            vol *= 1.0 - 0.4 * sp;
            bright = 0.3 * sp;
        }
        cents = cents.clamp(-SoundFx::RANGE_CENTS, SoundFx::RANGE_CENTS);
        let goo_at = at.map_or(GooAt::Global, |a| a.goo);
        let physics = s.goo_at(&goo_at);
        let kick = if k == kind::TICK && physics.is_some() {
            m.kick
        } else {
            1.0
        };
        let (viscosity, settle_ms) = Goo::of(physics);
        let voice = if ch > 0.0 {
            ((hash as u32 >> 8) as i32).rem_euclid(Self::VOICES)
        } else {
            0
        };
        let tuning = voiced(s.with_fx(physics), voice, ch);
        let pan = pan_at(s, m.x);
        let variant = self.turn % 4;
        self.turn = self.turn.wrapping_add(1);
        let glide = if k == kind::TICK
            && fx.glide_ms > 0
            && m.now_ms - self.last_at < Self::GLIDE_WITHIN_MS
        {
            self.last_hz
        } else {
            0.0
        };
        let n = Note {
            vol,
            pan,
            bright,
            kick,
            viscosity,
            settle_ms,
        };
        self.strike(&tuning, s, k, variant, cents, n, glide, m.now_ms, out);
        if k == kind::HEAVY && fx.chord != SoundFx::CHORD_OFF {
            let n = Note {
                vol: vol * 0.7,
                ..n
            };
            for iv in chord_of(fx) {
                self.strike(
                    &tuning,
                    s,
                    k,
                    variant + 1,
                    cents + iv,
                    n,
                    0.0,
                    m.now_ms,
                    out,
                );
            }
        }
        k == kind::TICK
    }

    /// `k`'s click with `s` as the settings play it on their own: at its plain pitch, never held,
    /// its wobble swinging as one plain snap leaves the body (`ClickSound.preview`).
    pub fn preview(&mut self, s: &ClickSetup, k: i32, out: &mut Vec<Patch>) {
        if !s.on {
            return;
        }
        let mut t = s.with_fx(s.wobble.as_ref());
        t.hold_pct = 0;
        t.wobble_alone = true;
        let (viscosity, settle_ms) = Goo::of(s.wobble.as_ref());
        let n = Note {
            vol: s.volume_pct.clamp(0, 100) as f32 / 100.0,
            pan: 0.0,
            bright: 0.0,
            kick: 1.0,
            viscosity,
            settle_ms,
        };
        self.strike(&t, s, k, -1, 0.0, n, 0.0, 0, out);
    }

    #[allow(clippy::too_many_arguments)]
    fn strike(
        &mut self,
        t: &ClickTuning,
        s: &ClickSetup,
        k: i32,
        variant: i32,
        cents: f32,
        n: Note,
        glide_from: f32,
        now_ms: i64,
        out: &mut Vec<Patch>,
    ) {
        let (count, gap, fade) = t.pulses();
        let mut lv = 1.0f32;
        for i in 0..count {
            let last = i == count - 1;
            let mut p = Patch::default();
            fill(&mut p, t, k, variant, cents);
            p.level *= n.vol * crate::tune::get(crate::tune::K::VOICE_LEVEL) * lv;
            p.pan = n.pan;
            p.sharp = (p.sharp + n.bright).clamp(0.0, 1.0);
            p.source = Patch::CLICK;
            if t.wobble_alone {
                p.wob_alone = true;
                p.wob_hz = t.wobble_hz_tenths.clamp(5, 300) as f32 / 10.0;
                p.wob_settle_ms = t.wobble_settle_ms.clamp(10, 3_000) as f32;
            }
            p.kick = n.kick;
            p.place = n.pan;
            p.viscosity = n.viscosity;
            p.settle_ms = n.settle_ms;
            p.delay_ms = gap * i as f32;
            if i > 0 && p.vary > 0.0 {
                p.seed = p.seed.wrapping_add(i * 31);
            }
            if k != kind::TICK || !last {
                p.hold = 0.0;
            }
            p.glide_from_hz = if i == 0 { glide_from } else { 0.0 };
            p.glide_ms = s.fx.glide_ms as f32;
            p.reverb = s.reverb_pct.clamp(0, 100) as f32 / 100.0;
            if i == 0 && k == kind::TICK && variant >= 0 {
                self.last_hz = p.hz;
                self.last_at = now_ms;
            }
            out.push(p);
            lv *= fade;
        }
    }

    fn melody_note(
        &mut self,
        tune: &[i32],
        fx: &SoundFx,
        at: Option<&ClickAt>,
        now_ms: i64,
    ) -> i32 {
        match at {
            Some(a) if fx.melody_mode != SoundFx::MELODY_SEQUENCE && a.index >= 0 => fx
                .note_at(a.place(&fx.direction), a.count)
                .map_or(0, |c| c as i32),
            _ => {
                if now_ms - self.melody_time > Self::MELODY_RESET_MS {
                    self.melody_at = 0;
                }
                self.melody_time = now_ms;
                let k = self.melody_at;
                self.melody_at += 1;
                let n = tune.len() as i32;
                tune[(k % n) as usize] + repeat_octave(k / n) * 1200
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Note {
    vol: f32,
    pan: f32,
    bright: f32,
    kick: f32,
    viscosity: f32,
    settle_ms: f32,
}

/// `hash` as a stable number from -1 to 1.
fn unit(hash: i32) -> f32 {
    (hash.wrapping_mul(31).wrapping_add(7).rem_euclid(2001) - 1000) as f32 / 1000.0
}

/// `t` as one of [`Click::VOICES`] timbres, `k` of the way.
fn voiced(t: ClickTuning, voice: i32, k: f32) -> ClickTuning {
    if voice == 0 || k <= 0.0 {
        return t;
    }
    let q = crate::jm::round(k * 10.0) as f32 / 10.0;
    let mut t = t;
    match voice {
        1 => t.ring_level = ((t.ring_level as f32 + 12.0 * q) as i32).min(RING_TUNED),
        2 => t.body_pct = ((t.body_pct as f32 + 40.0 * q) as i32).min(100),
        _ => {
            t.sharpness_pct = ((t.sharpness_pct as f32 + 30.0 * q) as i32).min(100);
            t.ring_level = ((t.ring_level as f32 - 5.0 * q) as i32).max(0);
        }
    }
    t
}

/// The chord's notes above the root, cents.
fn chord_of(fx: &SoundFx) -> Vec<f32> {
    match fx.chord.as_str() {
        SoundFx::CHORD_FIFTH => vec![700.0],
        SoundFx::CHORD_OCTAVE => vec![1200.0],
        _ => {
            let n = SoundFx::scale_notes(&fx.scale);
            let minor = n.is_some_and(|n| n.contains(&300) && !n.contains(&400));
            vec![if minor { 300.0 } else { 400.0 }, 700.0]
        }
    }
}

/// Left or right by where the finger is across the screen (0..1), as far as Stereo says.
fn pan_at(s: &ClickSetup, x: Option<f32>) -> f32 {
    let k = s.stereo_pct.clamp(0, 100) as f32 / 100.0;
    match x {
        Some(x) if k > 0.0 && !x.is_nan() => (x * 2.0 - 1.0).clamp(-1.0, 1.0) * k,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn music_box_notes_are_cents_around_its_middle() {
        // C4 E4 G4 C5 E5 G5 E5 C5 G4 E4: 0..19 semitones, middle 9.
        assert_eq!(
            melodies::notes("music_box").unwrap(),
            vec![-900, -500, -200, 300, 700, 1000, 700, 300, -200, -500]
        );
        assert_eq!(melodies::parse("C#4 Bb3 E"), vec![1, -2, 4]);
        assert!(melodies::notes("off").is_none());
    }

    #[test]
    fn repeats_fade_and_wait_their_gap() {
        let s = ClickSetup {
            on: true,
            volume_pct: 100,
            tuning: ClickTuning {
                instrument: "soft".into(),
                repeat_count: 2,
                repeat_gap_ms: 1,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut out = vec![];
        let m = ClickMoment {
            kick: 1.0,
            speed: 0.0,
            x: None,
            now_ms: 0,
        };
        Click::new().play(&s, kind::TICK, None, m, &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].instrument, Instrument::Soft);
        assert_eq!(out[1].delay_ms, 1.0);
        assert!((out[1].level / out[0].level - 0.7).abs() < 1e-6);
        assert!((out[0].level - 0.8 * crate::sound::VOICE_LEVEL).abs() < 1e-6);
    }

    #[test]
    fn a_place_in_the_tune_sets_the_pitch() {
        let s = ClickSetup {
            on: true,
            tuning: ClickTuning {
                pitch_note: 42,
                ..Default::default()
            },
            fx: SoundFx {
                melody: "music_box".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let m = ClickMoment {
            kick: 1.0,
            speed: 0.0,
            x: None,
            now_ms: 0,
        };
        let mut out = vec![];
        let at = ClickAt {
            index: 3,
            count: 5,
            key: None,
            ys: None,
            ..Default::default()
        };
        Click::new().play(&s, kind::TICK, Some(&at), m, &mut out);
        // C5 is 300 cents over the tune's middle: 3 semitones over note 42.
        assert!((out[0].hz - pitch::hz(45)).abs() < 0.01);
    }

    #[test]
    fn an_item_past_the_places_given_plays_by_its_place_in_the_list() {
        // Swipely 2026-12-23: a pick past the 64 places it could hand over closed the app.
        let ys: Vec<f32> = (0..64).map(|k| 40.0 * k as f32).collect();
        let at = |index| ClickAt {
            index,
            count: 200,
            ys: Some(&ys),
            ..Default::default()
        };
        assert_eq!(at(64).place(SoundFx::DIR_UP), 64);
        // The ones before it too: counted among only some places they would be out of tune.
        assert_eq!(at(10).place(SoundFx::DIR_UP), 10);
        let all = ClickAt {
            count: 64,
            ..at(10)
        };
        assert_eq!(all.place(SoundFx::DIR_UP), 53, "all there: by the screen");
    }

    #[test]
    fn pitch_names() {
        assert_eq!(pitch::nearest(440.0), 69);
        assert_eq!(ClickTuning::default().note(), pitch::nearest(1322.5));
    }
}
