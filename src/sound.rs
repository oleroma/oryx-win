//! The goo's sound, as swipely's: each tab switch clicks as swipely's items do (the shared
//! engine's click maker, `engine::click`, a port of swipely's `ClickSound`), played on the
//! engine's synth (`engine::sound::SynthMixer`, swipely's `SynthMixer`), which follows how the
//! liquid churns. This module is platform-neutral: the app sends [`Cmd`]s, and its audio thread
//! renders [`Synth`] blocks into the sound card.

use engine::click::{Click, ClickAt, ClickMoment, ClickSetup, ClickTuning, SoundFx, kind};
use engine::physics::GooPhysics;
use engine::sound::{Effect, Patch, SoundBank, SynthMixer, param, signal};
use std::sync::mpsc::{Receiver, Sender};

/// Samples a block: 4 ms at the engine's 48 kHz, as swipely's `LiveSynth`.
pub const BLOCK: usize = 192;
/// The synth's rate, Hz.
pub const RATE: u32 = engine::sound::SR as u32;

/// What the app tells the audio thread.
pub enum Cmd {
    /// Notes to strike, after letting the held ones go when `release` is set.
    Notes(Vec<Patch>, bool),
    /// The mixer's settings: voices, room, stereo, volume, viscosity, settle ms.
    Settings(i32, f32, f32, f32, f32, f32),
    /// How the liquid moves: energy, flow, side (`SynthMixer::liquid`), eddies and shear (`churn`).
    Liquid(f32, f32, f32, f32, f32),
    /// A menu moment (0 a pick, 1 an open, 2 a run): effects that read it as a number rise with it.
    Pulse(i32),
}

/// Olex's swipely sound settings (Settings › Sound, from his phone on 2026-11-30): the Soft
/// instrument at note 42, sharpness 17 %, no body knock, the Music box tune by place, two pulses
/// 1 ms apart, firmer opens and runs (Contrast 100 %), full volume, 16 voices, no room or stereo.
pub fn olex_setup() -> ClickSetup {
    ClickSetup {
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
    }
}

/// The click's effects as swipely's presets make them from Olex's sliders (`SoundBank.presets`:
/// Impact 100 %, Thickness 100 %, Liquid ring 100 %, Slosh 0, no wobble): a harder snap clicks
/// louder and brighter, thicker liquid dulls and shortens it, and eddies hold it on.
pub fn olex_bank() -> SoundBank {
    let (impact, thickness, ring, slosh) = (100, 100, 100, 0);
    SoundBank {
        click_effects: vec![
            Effect::new(signal::KICK, param::LEVEL, impact),
            Effect::new(signal::KICK, param::BRIGHTNESS, impact),
            Effect::new(signal::VISCOSITY, param::DECAY, -thickness),
            Effect::new(signal::VISCOSITY, param::BRIGHTNESS, -thickness),
            Effect::new(signal::DAMPING, param::DECAY, -thickness),
            Effect::new(signal::EDDIES, param::HOLD, ring),
            Effect::new(signal::STIR, param::BRIGHTNESS, slosh),
        ],
        sounds: Vec::new(),
    }
}

/// How the liquid churns for the sound, 0..1, from its mean |curl| or strain rate (swipely
/// `FluidSim.churn`).
pub fn churn(x: f32) -> f32 {
    const DRIFT: f32 = 0.8;
    const REF: f32 = 6.0;
    if x > DRIFT { 1.0 - (-(x - DRIFT) / REF).exp() } else { 0.0 }
}

/// The app's side: turns tab switches into notes and sends them, with the liquid's motion.
pub struct Sound {
    pub setup: ClickSetup,
    click: Click,
    tx: Sender<Cmd>,
    sent: Option<(i32, f32, f32, f32, f32, f32)>,
    out: Vec<Patch>,
}

impl Sound {
    pub fn new(tx: Sender<Cmd>) -> Self {
        Sound { setup: olex_setup(), click: Click::new(), tx, sent: None, out: Vec::new() }
    }

    /// The tab switched to the pill at `index` of `count` (left to right); `kick` is how hard the
    /// switch threw the tab (1 a plain one), `x` where it is across the screen (0..1), `now_ms`
    /// the time. `physics` is the tab's gel body, if it has one.
    pub fn switch(
        &mut self,
        index: usize,
        count: usize,
        kick: f32,
        x: Option<f32>,
        physics: Option<GooPhysics>,
        now_ms: i64,
    ) {
        self.setup.wobble = physics;
        self.settings();
        let at = ClickAt { index: index as i32, count: count as i32, key: None, ys: None };
        let m = ClickMoment { kick, speed: 0.0, x, now_ms };
        let mut out = std::mem::take(&mut self.out);
        out.clear();
        let release = self.click.play(&self.setup, kind::TICK, Some(&at), m, &mut out);
        let _ = self.tx.send(Cmd::Pulse(0));
        if !out.is_empty() {
            let _ = self.tx.send(Cmd::Notes(out.clone(), release));
        }
        self.out = out;
    }

    /// How the liquid moves now: its surface's energy and flow (radii a second, across and down),
    /// and its mean |curl| and strain rate.
    pub fn liquid(&mut self, energy: f32, flow: (f32, f32), curl: f32, shear: f32) {
        let f = (flow.0.hypot(flow.1) / 6.0).min(1.0);
        let side = (flow.0 / 6.0).clamp(-1.0, 1.0);
        let _ = self.tx.send(Cmd::Liquid(energy, f, side, churn(curl), churn(shear)));
    }

    fn settings(&mut self) {
        let s = self.setup.mixer();
        if self.sent != Some(s) {
            self.sent = Some(s);
            let _ = self.tx.send(Cmd::Settings(s.0, s.1, s.2, s.3, s.4, s.5));
        }
    }
}

/// The audio thread's side: the engine's mixer, fed by the app's commands.
pub struct Synth {
    pub mixer: SynthMixer,
    rx: Receiver<Cmd>,
}

impl Synth {
    pub fn new(rx: Receiver<Cmd>) -> Self {
        let mut mixer = SynthMixer::new(BLOCK);
        mixer.set_bank(olex_bank());
        let (v, room, stereo, volume, visc, settle) = olex_setup().mixer();
        mixer.max_voices = v;
        mixer.room = room;
        mixer.stereo = stereo;
        mixer.volume = volume;
        mixer.viscosity = visc;
        mixer.settle_ms = settle;
        Synth { mixer, rx }
    }

    /// Waits for notes to play (the stream is shut while nothing sounds), taking the other
    /// commands meanwhile; false when the app is gone.
    pub fn wait(&mut self) -> bool {
        while let Ok(c) = self.rx.recv() {
            let notes = matches!(c, Cmd::Notes(..));
            self.take(c);
            if notes {
                return true;
            }
        }
        false
    }

    fn take(&mut self, c: Cmd) {
        let m = &mut self.mixer;
        match c {
            Cmd::Notes(notes, release) => {
                if release {
                    m.release_held();
                }
                for mut p in notes {
                    m.start(&mut p);
                }
            }
            Cmd::Settings(v, room, stereo, volume, visc, settle) => {
                m.max_voices = v;
                m.room = room;
                m.stereo = stereo;
                m.volume = volume;
                m.viscosity = visc;
                m.settle_ms = settle;
            }
            Cmd::Liquid(energy, flow, side, eddies, shear) => {
                m.liquid(energy, flow, side);
                m.churn(eddies, shear);
            }
            Cmd::Pulse(k) => m.pulse(k, 0.0, 1.0),
        }
    }

    /// Takes what the app sent since the last block and mixes the next one into
    /// `mixer.out` (stereo, interleaved); true while anything sounds.
    pub fn block(&mut self) -> bool {
        while let Ok(c) = self.rx.try_recv() {
            self.take(c);
        }
        self.mixer.render(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_sounds_and_then_falls_quiet() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut sound = Sound::new(tx);
        let mut synth = Synth::new(rx);
        sound.switch(2, 6, 1.0, None, None, 0);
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
            sound.switch(i, 6, 1.0, None, None, i as i64 * 100);
            for c in rx.try_iter() {
                if let Cmd::Notes(n, _) = c {
                    assert_eq!(n.len(), 2);
                    hz.push(n[0].hz);
                }
            }
        }
        // Music box: C4 E4 G4 up from note 42.
        assert!(hz[0] < hz[1] && hz[1] < hz[2], "{hz:?}");
    }
}
