//! The goo's sound, as swipely's: each tab switch clicks as swipely's items do, through the
//! engine's player (`engine::play::Player`, swipely's `ClickSound`), played on the engine's synth
//! (`engine::sound::SynthMixer`), which follows how the liquid churns. The app and its audio
//! thread speak the engine's mixer commands ([`Cmd`]), as every app's sound does. This module is
//! platform-neutral: the app sends [`Cmd`]s, and its audio thread renders [`Synth`] blocks into
//! the sound card.

use engine::click::{ClickAt, ClickMoment, ClickSetup, ClickTuning, Goo, GooAt, SoundFx, kind};
use engine::physics::GooPhysics;
use engine::play::{Do, NO_LOOK, Player, Setup};
use engine::sound::{Effect, SoundBank, SynthMixer, param, signal};
use std::sync::mpsc::{Receiver, Sender};

pub use engine::play::Cmd;

/// Samples a block: 4 ms at the engine's 48 kHz, as swipely's `LiveSynth`.
pub const BLOCK: usize = 192;
/// The synth's rate, Hz.
pub const RATE: u32 = engine::sound::SR as u32;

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

/// The app's side: turns tab switches into the mixer's commands and sends them, with the
/// liquid's motion.
pub struct Sound {
    player: Player,
    tx: Sender<Cmd>,
    dos: Vec<Do>,
    /// When the sound started, for each note's strike time (ns).
    epoch: std::time::Instant,
}

impl Sound {
    pub fn new(tx: Sender<Cmd>) -> Self {
        let mut player = Player::new();
        player.set(Setup { click: olex_setup(), bank: olex_bank(), capture: false });
        let sound = Sound { player, tx, dos: Vec::new(), epoch: std::time::Instant::now() };
        sound.send_settings();
        sound
    }

    /// The click's settings now.
    pub fn setup(&self) -> &ClickSetup {
        &self.player.setup().click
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
        let wobble = physics.as_ref().map(Goo::from);
        if self.player.setup().click.wobble != wobble {
            let mut s = self.player.setup().clone();
            s.click.wobble = wobble;
            self.player.set(s);
            self.send_settings();
        }
        let at =
            ClickAt { index: index as i32, count: count as i32, key: None, ys: None, note: None, goo: GooAt::Global };
        let m = ClickMoment { kick, speed: 0.0, x, now_ms };
        let mut dos = std::mem::take(&mut self.dos);
        self.player.play(kind::TICK, NO_LOOK, Some(&at), m, &mut dos);
        let at_ns = self.epoch.elapsed().as_nanos() as i64;
        for d in dos.drain(..) {
            let _ = self.tx.send(Cmd::of(d, at_ns));
        }
        self.dos = dos;
    }

    /// How the liquid moves now: its surface's energy and flow (radii a second, across and down),
    /// and its mean |curl| and strain rate (`engine::host::Host::sound_liquid` gives the same).
    pub fn liquid(&mut self, energy: f32, flow: (f32, f32), curl: f32, shear: f32) {
        for c in Cmd::liquid(energy, flow, curl, shear) {
            let _ = self.tx.send(c);
        }
    }

    fn send_settings(&self) {
        for c in self.player.settings() {
            let _ = self.tx.send(c);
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
        Synth { mixer: SynthMixer::new(BLOCK), rx }
    }

    /// Waits for a note to play (the stream is shut while nothing sounds), taking the other
    /// commands meanwhile; false when the app is gone.
    pub fn wait(&mut self) -> bool {
        while let Ok(c) = self.rx.recv() {
            let note = matches!(c, Cmd::Start(..));
            c.apply(&mut self.mixer);
            if note {
                return true;
            }
        }
        false
    }

    /// Takes what the app sent since the last block and mixes the next one into
    /// `mixer.out` (stereo, interleaved); true while anything sounds.
    pub fn block(&mut self) -> bool {
        while let Ok(c) = self.rx.try_recv() {
            c.apply(&mut self.mixer);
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
            let notes: Vec<_> =
                rx.try_iter().filter_map(|c| if let Cmd::Start(p, _) = c { Some(p.hz) } else { None }).collect();
            assert_eq!(notes.len(), 2);
            hz.push(notes[0]);
        }
        // Music box: C4 E4 G4 up from note 42.
        assert!(hz[0] < hz[1] && hz[1] < hz[2], "{hz:?}");
    }
}
