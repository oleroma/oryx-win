//! Presence: whether you're at the PC, from a camera that looks for your face, and what Oryx
//! does about it: dims the screen soon after you leave, locks it a little later, and takes the
//! dim away as soon as you're back. While you type or move the mouse you're plainly there, so
//! the camera stays off; it looks only after a few quiet seconds, and once it has seen you it
//! rests a few seconds before looking again.
//!
//! This is the logic only, fed with times and what the camera saw, so it's tested on any OS. The
//! camera and the screen are in `src/win/presence.rs`. Later detectors (hands, gestures) take
//! frames from the same camera; this module doesn't depend on how a face was found.

/// What presence is set to do. Times are in milliseconds; 0 means never.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// Dim the screen once you've been gone this long.
    pub dim_after: u64,
    /// Lock the PC once you've been gone this long.
    pub lock_after: u64,
    /// Start looking after this long with no typing or mouse moves.
    pub look_after_idle: u64,
    /// Once you're seen, look again after this long.
    pub rest: u64,
}

impl Default for Rules {
    fn default() -> Self {
        Rules { dim_after: 15_000, lock_after: 30_000, look_after_idle: 5_000, rest: 4_000 }
    }
}

/// How long Windows gets to lock after Oryx asks.
const LOCK_WAIT: u64 = 3_000;

/// What the PC is told to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Dim,
    Undim,
    Lock,
}

/// Where things stand, for Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Typing or moving the mouse: no need to look.
    Active,
    /// Seen by the camera (or not yet looked).
    Here,
    /// Not seen for a while, the screen dimmed.
    Dimmed,
    /// Oryx locked the PC, or it's locked anyway.
    Locked,
}

/// One step's answer: whether the camera should be on, and what to do now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub camera: bool,
    pub action: Option<Action>,
}

/// What the camera saw since the last step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// Nothing looked at: the camera was off, starting, or failed.
    Nothing,
    Face,
    NoFace,
}

#[derive(Debug)]
pub struct Presence {
    state: State,
    /// When you were last known to be there: a face, a key, a mouse move.
    last_here: u64,
    /// When the camera last saw a face.
    last_face: Option<u64>,
    /// When Oryx asked Windows to lock; until it has, the PC isn't taken as unlocked.
    lock_asked: Option<u64>,
}

impl Default for Presence {
    fn default() -> Self {
        Presence { state: State::Active, last_here: 0, last_face: None, lock_asked: None }
    }
}

impl Presence {
    pub fn state(&self) -> State {
        self.state
    }

    /// Takes the time now, how long since the last key or mouse move, whether the PC is locked,
    /// and what the camera saw; says whether the camera should be on and what to do.
    pub fn step(&mut self, now: u64, idle: u64, locked: bool, seen: Seen, rules: &Rules) -> Step {
        let dimmed = self.state == State::Dimmed;
        let undim = if dimmed { Some(Action::Undim) } else { None };
        if locked {
            // Windows Hello takes it from here; the camera is free for it.
            self.state = State::Locked;
            self.last_face = None;
            self.lock_asked = None;
            return Step { camera: false, action: undim };
        }
        if let Some(at) = self.lock_asked {
            if now.saturating_sub(at) < LOCK_WAIT {
                return Step { camera: false, action: None };
            }
            self.lock_asked = None;
        }
        let input_at = now.saturating_sub(idle);
        if self.state == State::Locked {
            // Just unlocked: you're back.
            self.state = State::Active;
            self.last_here = now;
            return Step { camera: false, action: None };
        }
        self.last_here = self.last_here.max(input_at);
        if idle < rules.look_after_idle {
            self.state = State::Active;
            self.last_face = None;
            return Step { camera: false, action: undim };
        }
        if self.state == State::Active {
            self.state = State::Here;
        }
        match seen {
            Seen::Face => {
                self.last_here = now;
                self.last_face = Some(now);
                self.state = State::Here;
                return Step { camera: false, action: undim };
            }
            Seen::Nothing => {
                // Not looked yet, or the camera failed: never act on what wasn't seen.
                let camera = self.last_face.is_none_or(|at| now.saturating_sub(at) >= rules.rest);
                return Step { camera, action: None };
            }
            Seen::NoFace => {}
        }
        let gone = now.saturating_sub(self.last_here);
        if rules.lock_after > 0 && gone >= rules.lock_after {
            self.state = State::Locked;
            self.last_face = None;
            self.lock_asked = Some(now);
            return Step { camera: false, action: Some(Action::Lock) };
        }
        if rules.dim_after > 0 && gone >= rules.dim_after && !dimmed {
            self.state = State::Dimmed;
            return Step { camera: true, action: Some(Action::Dim) };
        }
        Step { camera: true, action: None }
    }

    /// Whether you were seen lately, so the screen should stay on.
    pub fn keep_awake(&self, now: u64, rules: &Rules) -> bool {
        self.state == State::Here && self.last_face.is_some_and(|at| now.saturating_sub(at) <= rules.rest * 3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Rules = Rules { dim_after: 15_000, lock_after: 30_000, look_after_idle: 5_000, rest: 4_000 };

    /// Runs steps every 250 ms from `from` to `to` with the user gone (last input at `input`),
    /// seeing `seen` whenever the camera is on, and gives back the actions with their times.
    fn run(p: &mut Presence, from: u64, to: u64, input: u64, seen: Seen) -> Vec<(u64, Action)> {
        let mut actions = Vec::new();
        let mut camera = false;
        let mut now = from;
        while now <= to {
            let saw = if camera { seen } else { Seen::Nothing };
            let step = p.step(now, now - input, false, saw, &RULES);
            camera = step.camera;
            if let Some(action) = step.action {
                actions.push((now, action));
            }
            now += 250;
        }
        actions
    }

    #[test]
    fn typing_keeps_the_camera_off() {
        let mut p = Presence::default();
        for now in (0..20_000).step_by(250) {
            let step = p.step(now, 100, false, Seen::Nothing, &RULES);
            assert_eq!(step, Step { camera: false, action: None });
        }
        assert_eq!(p.state(), State::Active);
    }

    #[test]
    fn looks_after_a_quiet_while() {
        let mut p = Presence::default();
        assert!(!p.step(10_000, 4_000, false, Seen::Nothing, &RULES).camera);
        assert!(p.step(11_000, 5_000, false, Seen::Nothing, &RULES).camera);
    }

    #[test]
    fn leaving_dims_then_locks() {
        let mut p = Presence::default();
        let actions = run(&mut p, 0, 40_000, 0, Seen::NoFace);
        assert_eq!(actions, vec![(15_000, Action::Dim), (30_000, Action::Lock)]);
    }

    #[test]
    fn being_there_does_nothing_and_rests_the_camera() {
        let mut p = Presence::default();
        assert!(run(&mut p, 0, 120_000, 0, Seen::Face).is_empty());
        // Right after a face, the camera rests.
        assert!(!p.step(120_250, 120_250, false, Seen::Face, &RULES).camera);
        assert!(!p.step(121_000, 121_000, false, Seen::Nothing, &RULES).camera);
        assert!(p.step(124_250, 124_250, false, Seen::Nothing, &RULES).camera);
        assert!(p.keep_awake(124_250, &RULES));
    }

    #[test]
    fn coming_back_undims() {
        let mut p = Presence::default();
        run(&mut p, 0, 20_000, 0, Seen::NoFace);
        assert_eq!(p.state(), State::Dimmed);
        let step = p.step(20_250, 20_250, false, Seen::Face, &RULES);
        assert_eq!(step.action, Some(Action::Undim));
        assert_eq!(p.state(), State::Here);
        // And the away time starts over.
        let actions = run(&mut p, 20_500, 34_000, 0, Seen::NoFace);
        assert!(actions.is_empty(), "{actions:?}");
    }

    #[test]
    fn a_key_undims() {
        let mut p = Presence::default();
        run(&mut p, 0, 20_000, 0, Seen::NoFace);
        let step = p.step(20_250, 10, false, Seen::Nothing, &RULES);
        assert_eq!(step, Step { camera: false, action: Some(Action::Undim) });
    }

    #[test]
    fn a_broken_camera_never_acts() {
        let mut p = Presence::default();
        assert!(run(&mut p, 0, 120_000, 0, Seen::Nothing).is_empty());
    }

    #[test]
    fn never_means_never() {
        let rules = Rules { dim_after: 0, lock_after: 0, ..RULES };
        let mut p = Presence::default();
        for now in (0..100_000).step_by(250) {
            assert_eq!(p.step(now, now, false, Seen::NoFace, &rules).action, None);
        }
    }

    #[test]
    fn locked_turns_the_camera_off_until_unlocked() {
        let mut p = Presence::default();
        run(&mut p, 0, 30_000, 0, Seen::NoFace);
        assert_eq!(p.state(), State::Locked);
        // Windows takes a moment to lock.
        assert!(!p.step(30_250, 30_250, false, Seen::Nothing, &RULES).camera);
        for now in (30_500..90_000).step_by(250) {
            assert!(!p.step(now, now, true, Seen::Nothing, &RULES).camera);
        }
        // Unlocked: back, and the camera waits for the next quiet spell.
        let step = p.step(90_250, 90_250, false, Seen::Nothing, &RULES);
        assert_eq!(step, Step { camera: false, action: None });
        let actions = run(&mut p, 90_500, 100_000, 0, Seen::NoFace);
        assert!(actions.is_empty(), "{actions:?}");
        let actions = run(&mut p, 100_250, 106_000, 0, Seen::NoFace);
        assert_eq!(actions, vec![(105_250, Action::Dim)]);
    }

    #[test]
    fn locked_by_windows_while_dimmed_takes_the_dim_away() {
        let mut p = Presence::default();
        run(&mut p, 0, 20_000, 0, Seen::NoFace);
        let step = p.step(20_250, 20_250, true, Seen::Nothing, &RULES);
        assert_eq!(step, Step { camera: false, action: Some(Action::Undim) });
    }
}
