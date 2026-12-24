//! The goo's sound, as swipely's: each tab switch clicks as swipely's items do, through the
//! engine's player, played on the engine's synth, which follows how the liquid churns
//! (`engine::link::sound`, so an engine swapped in while Oryx runs brings its own of both). This
//! module is platform-neutral: the app sends the player's [`Mail`], and its audio thread renders
//! [`Synth`] blocks into the sound card.

pub use engine::link::sound::{Mail, RATE};
use engine::link::sound::{Mixer, Pick, Sounds};
use engine::link::tools::Values;
use std::sync::mpsc::{Receiver, Sender};

/// Samples a block: 4 ms at the engine's 48 kHz, as swipely's `LiveSynth`.
pub const BLOCK: usize = 192;

/// Olex's swipely sound settings (Settings › Sound, from his phone on 2026-11-30): the Soft
/// instrument at note 42, sharpness 17 %, no body knock, the Music box tune by place, two pulses
/// 1 ms apart, firmer opens and runs (Contrast 100 %), full volume, 16 voices, no room or stereo;
/// and the click's effects as swipely's presets make them from his sliders (Impact, Thickness and
/// Liquid ring 100 %, Slosh 0, no wobble): a harder snap clicks louder and brighter, thicker liquid
/// dulls and shortens it, and eddies hold it on.
const SETUP: &str = r#"{
  "on": true, "volume": 100, "voices": 16, "stereo": 0, "reverb": 0,
  "tuning": {
    "pitchPct": 10, "pitchNote": 42, "sharpness": 17, "ring": 13, "body": 0,
    "instrument": "soft", "repeat": 2, "gap": 1
  },
  "fx": { "melody": "music_box", "melodyMode": "place", "step": 5, "contrast": 100 },
  "bank": { "click": [
    { "signal": "kick", "param": "level", "amount": 100 },
    { "signal": "kick", "param": "brightness", "amount": 100 },
    { "signal": "viscosity", "param": "decay", "amount": -100 },
    { "signal": "viscosity", "param": "brightness", "amount": -100 },
    { "signal": "damping", "param": "decay", "amount": -100 },
    { "signal": "eddies", "param": "hold", "amount": 100 },
    { "signal": "stir", "param": "brightness", "amount": 0 }
  ] }
}"#;

/// The app's side: turns tab switches and the liquid's motion into mail for the audio thread.
pub struct Sound {
    sounds: Sounds,
    tx: Sender<Mail>,
    /// When the sound started, for each note's strike time (ns).
    epoch: std::time::Instant,
}

impl Sound {
    pub fn new(tx: Sender<Mail>) -> Self {
        Sound { sounds: Sounds::new(SETUP), tx, epoch: std::time::Instant::now() }
    }

    /// The engine's settings: the click wobbles as the tab's gel body does.
    pub fn set(&mut self, vals: &Values) {
        self.sounds.set(vals);
    }

    /// The tab switched to the pill at `index` of `count` (left to right); `kick` is how hard the
    /// switch threw the tab (1 a plain one), `x` where it is across the screen (0..1), `now_ms`
    /// the time.
    pub fn switch(&mut self, index: usize, count: usize, kick: f32, x: Option<f32>, now_ms: i64) {
        let mail = self.sounds.pick(&Pick {
            index: index as i32,
            count: count as i32,
            kick,
            x: x.unwrap_or(f32::NAN),
            now_ms,
            at_ns: self.epoch.elapsed().as_nanos() as i64,
        });
        self.post(mail);
    }

    /// How the liquid moves now: its surface's energy and flow (radii a second, across and down),
    /// and its mean |curl| and strain rate.
    pub fn liquid(&mut self, churn: [f32; 5]) {
        let mail = self.sounds.liquid(churn);
        self.post(mail);
    }

    fn post(&self, mail: Option<Mail>) {
        if let Some(mail) = mail {
            // (With no audio thread there's nobody to tell.)
            let _ = self.tx.send(mail);
        }
    }
}

/// The audio thread's side: the engine's mixer, fed by the app's mail.
pub struct Synth {
    pub mixer: Mixer,
    rx: Receiver<Mail>,
}

impl Synth {
    pub fn new(rx: Receiver<Mail>) -> Self {
        Synth { mixer: Mixer::new(BLOCK), rx }
    }

    /// Waits for a note to play (the stream is shut while nothing sounds), taking the other
    /// mail meanwhile; false when the app is gone.
    pub fn wait(&mut self) -> bool {
        while let Ok(mail) = self.rx.recv() {
            self.mixer.take(&mail);
            if !mail.notes.is_empty() {
                return true;
            }
        }
        false
    }

    /// Takes what the app sent since the last block and mixes the next one into
    /// `mixer.out` (stereo, interleaved); true while anything sounds.
    pub fn block(&mut self) -> bool {
        while let Ok(mail) = self.rx.try_recv() {
            self.mixer.take(&mail);
        }
        self.mixer.render()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::click::{ClickSetup, ClickTuning, SoundFx};
    use engine::sound::{Effect, SoundBank, param, signal};

    /// The sound Oryx had before its settings became JSON for the engine in use.
    #[test]
    fn the_setup_is_olexs_swipely_sound() {
        let click = ClickSetup {
            on: true,
            volume_pct: 100,
            tuning: ClickTuning {
                pitch_pct: 10,
                pitch_note: 42,
                sharpness_pct: 17,
                ring_level: 13,
                body_pct: 0,
                instrument: "soft".into(),
                repeat_count: 2,
                repeat_gap_ms: 1,
                ..ClickTuning::default()
            },
            fx: SoundFx {
                melody: "music_box".into(),
                melody_mode: SoundFx::MELODY_PLACE.into(),
                step_cents: 5,
                contrast_pct: 100,
                ..SoundFx::default()
            },
            voices: 16,
            stereo_pct: 0,
            reverb_pct: 0,
            ..ClickSetup::default()
        };
        let click_effects = vec![
            Effect::new(signal::KICK, param::LEVEL, 100),
            Effect::new(signal::KICK, param::BRIGHTNESS, 100),
            Effect::new(signal::VISCOSITY, param::DECAY, -100),
            Effect::new(signal::VISCOSITY, param::BRIGHTNESS, -100),
            Effect::new(signal::DAMPING, param::DECAY, -100),
            Effect::new(signal::EDDIES, param::HOLD, 100),
            Effect::new(signal::STIR, param::BRIGHTNESS, 0),
        ];
        let setup = engine::play::json::setup(SETUP).expect("JSON");
        assert_eq!(setup.click, click);
        assert_eq!(setup.bank, SoundBank { click_effects, sounds: Vec::new() });
        assert!(!setup.capture);
    }

    #[test]
    fn a_switch_sounds_and_then_falls_quiet() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut sound = Sound::new(tx);
        let mut synth = Synth::new(rx);
        sound.switch(2, 6, 1.0, None, 0);
        let mut peak = 0f32;
        let mut busy = true;
        let mut blocks = 0;
        while busy && blocks < 2_000 {
            busy = synth.block();
            peak = synth.mixer.out.iter().fold(peak, |p, x| p.max(x.abs()));
            assert!(synth.mixer.out.iter().all(|x| x.is_finite()));
            blocks += 1;
        }
        assert!(peak > 0.01 && peak <= 1.0, "{peak}");
        assert!(!busy, "still sounding after {blocks} blocks");
    }

    #[test]
    fn each_pill_has_its_own_note_of_the_tune() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut sound = Sound::new(tx);
        let mut hz = vec![];
        for i in 0..3 {
            sound.switch(i, 6, 1.0, None, i as i64 * 100);
            let notes: Vec<f32> = rx.try_iter().flat_map(|mail| mail.notes.clone()).collect();
            assert_eq!(notes.len(), 2);
            hz.push(notes[0]);
        }
        // Music box: C4 E4 G4 up from note 42.
        assert!(hz[0] < hz[1] && hz[1] < hz[2], "{hz:?}");
    }
}
