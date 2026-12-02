//! The shared engine's frame-time governor (`engine::governor`, the same code swipely runs on the
//! phone) as the launcher uses it: it keeps the goo's frame rate up by lowering its fidelity to
//! what this PC manages right now, liquid grid first, and raising it again when there's room.
//! Windows' power mode sets the frame rate it aims at, as Android's does on the phone: Energy saver
//! or Best power efficiency 30 fps, Balanced 60 up to the screen's rate, Best performance 120, never
//! below 24. The Animation settings set the quality it starts from.
//!
//! Every frame the goo animates hands in its work and the time since the last one ([`FrameGov::frame`]).
//! [`Recorder`] keeps those frames like swipely's EngineRecorder, so the PC's numbers and the phone's
//! compare directly. Plain numbers; the launcher reads the power mode and writes the file.

use engine::governor::{Base, Governor, Mode, Plan, Step};

/// Windows' power mode, as Settings → Power shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    /// Energy saver (battery saver) on, whatever the mode.
    Saver,
    /// Best power efficiency.
    Efficiency,
    /// Balanced (or a mode it doesn't know).
    Balanced,
    /// Better performance (Windows 10's middle step): still Balanced's aim.
    Better,
    /// Best performance.
    Best,
}

impl Power {
    /// The governor's mode for it.
    pub fn mode(self) -> Mode {
        match self {
            Power::Saver | Power::Efficiency => Mode::Battery,
            Power::Balanced | Power::Better => Mode::Normal,
            Power::Best => Mode::Performance,
        }
    }

    /// One letter for the debug line, as swipely's (S saver, P performance, N normal), E efficiency.
    pub fn letter(self) -> char {
        match self {
            Power::Saver => 'S',
            Power::Efficiency => 'E',
            Power::Balanced | Power::Better => 'N',
            Power::Best => 'P',
        }
    }
}

/// The governor, what it's set from, and its record.
#[derive(Clone, Debug)]
pub struct FrameGov {
    gov: Governor,
    power: Power,
    /// The governor's mode: the power mode's own, or a frame rate set for it (Settings).
    mode: Mode,
    screen_hz: i32,
    base: Base,
    /// When the last animated frame was, ms on the caller's clock.
    last_ms: Option<f64>,
    /// The liquid's area (DIPs²) when the governor's brake went on.
    braked_at: Option<f32>,
    pub recorder: Recorder,
}

impl FrameGov {
    pub fn new(power: Power, screen_hz: i32, base: Base) -> FrameGov {
        FrameGov {
            gov: Governor::new(power.mode(), screen_hz, base),
            power,
            mode: power.mode(),
            screen_hz,
            base,
            last_ms: None,
            braked_at: None,
            recorder: Recorder::default(),
        }
    }

    /// The power mode, the screen's rate or the settings changed (or not: then nothing happens).
    /// `fps`: a frame rate set for this power mode (Settings), else None for the mode's own.
    pub fn set(&mut self, power: Power, fps: Option<i32>, screen_hz: i32, base: Base) {
        let mode = fps.map_or(power.mode(), Mode::Custom);
        if (power, mode, screen_hz, base) == (self.power, self.mode, self.screen_hz, self.base) {
            return;
        }
        (self.power, self.mode, self.screen_hz, self.base) = (power, mode, screen_hz, base);
        self.gov.set(mode, screen_hz, base);
    }

    /// The liquid is `area` DIPs² now. The brake (the grid one level coarser) stays on only while
    /// the liquid is about as big as when it went on: once it's a fifth smaller, the governor
    /// starts afresh at the full grid, so a moment at a huge size doesn't leave it coarse.
    /// True when the brake came off just now.
    pub fn sized(&mut self, area: f32) -> bool {
        if !area.is_finite() {
            return false;
        }
        let braked = self.gov.plan().liquid_cells < self.base.liquid_cells;
        match self.braked_at {
            None if braked => self.braked_at = Some(area),
            Some(at) if area < at * 0.8 => {
                self.gov = Governor::new(self.mode, self.screen_hz, self.base);
                self.braked_at = None;
                return true;
            }
            _ => {}
        }
        false
    }

    /// What to spend on frames now.
    pub fn plan(&self) -> Plan {
        self.gov.plan()
    }

    pub fn power(&self) -> Power {
        self.power
    }

    /// The goo stopped animating by itself (it only drifts, at the glow's slow rate): the next
    /// animated frame starts afresh, its gap not judged.
    pub fn pause(&mut self) {
        self.last_ms = None;
    }

    /// An animated frame at `now_ms` whose work took `work_ms` on the main thread and `liquid_ms` on
    /// the liquid's (the slower of the two is what holds a frame up).
    pub fn frame(&mut self, now_ms: f64, work_ms: f32, liquid_ms: f32) -> Step {
        let gap = self.last_ms.map_or(f32::NAN, |last| (now_ms - last) as f32);
        self.last_ms = Some(now_ms);
        let plan = self.gov.plan();
        let step = if gap.is_nan() { Step::Stay } else { self.gov.frame(work_ms.max(liquid_ms), gap) };
        self.recorder.frame(now_ms, if gap.is_nan() { 0.0 } else { gap }, work_ms, liquid_ms, self.gov.rung(), &plan);
        step
    }

    /// For the debug line: power mode, frame rate, rung, liquid cells, and the work against its
    /// budget, ms (swipely's Gov line).
    pub fn line(&self) -> String {
        let p = self.gov.plan();
        format!(
            "Gov{} {}fps r{} c{} {:.1}/{:.1}",
            self.power.letter(),
            p.fps,
            self.gov.rung(),
            p.liquid_cells,
            self.gov.averages().0,
            p.budget_ms()
        )
    }
}

/// The goo's frames, always on: each frame's time, gap, work, liquid work and the governor's plan.
/// A run of frames (none more than [`Recorder::PAUSE_MS`] apart) lasting [`Recorder::MIN_MS`] or more
/// is kept, its last [`Recorder::WINDOW_MS`]; a shorter run is dropped, so what's kept is always the
/// latest run of at least `MIN_MS` (swipely keeps the latest swipe the same way).
#[derive(Clone, Debug, Default)]
pub struct Recorder {
    run: std::collections::VecDeque<Row>,
    start_ms: Option<f64>,
    kept: Vec<Row>,
    /// A new kept run that hasn't been written yet.
    pub unsaved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Row {
    at_ms: f64,
    gap_ms: f32,
    work_ms: f32,
    liquid_ms: f32,
    rung: usize,
    fps: i32,
    cells: i32,
    liquid_hz: i32,
}

impl Recorder {
    pub const MIN_MS: f64 = 2000.0;
    pub const WINDOW_MS: f64 = 6000.0;
    pub const PAUSE_MS: f32 = 250.0;
    pub const HEADER: &str = "t_ms,gap_ms,frame_us,liquid_us,gov_rung,gov_fps,liquid_cells,liquid_hz";

    fn frame(&mut self, at_ms: f64, gap_ms: f32, work_ms: f32, liquid_ms: f32, rung: usize, plan: &Plan) {
        if self.start_ms.is_none() || gap_ms > Self::PAUSE_MS {
            self.end();
            self.start_ms = Some(at_ms);
        }
        let row = Row {
            at_ms,
            gap_ms,
            work_ms,
            liquid_ms,
            rung,
            fps: plan.fps,
            cells: plan.liquid_cells,
            liquid_hz: plan.liquid_hz,
        };
        self.run.push_back(row);
        while self.run.front().is_some_and(|r| at_ms - r.at_ms > Self::WINDOW_MS) {
            self.run.pop_front();
        }
        if self.long(at_ms) {
            // Kept as it goes, so a long run is on record while it lasts.
            self.kept = self.run.iter().copied().collect();
            self.unsaved = true;
        }
    }

    fn long(&self, now_ms: f64) -> bool {
        self.start_ms.is_some_and(|s| now_ms - s >= Self::MIN_MS)
    }

    /// The run so far ends (the goo went still): kept if long enough, else dropped.
    pub fn end(&mut self) {
        self.run.clear();
        self.start_ms = None;
    }

    /// For the debug line: how long until this run is kept, then until it fills the window.
    pub fn countdown(&self, now_ms: f64) -> String {
        let Some(start) = self.start_ms else { return "Record –".into() };
        let t = now_ms - start;
        if t < Self::MIN_MS {
            format!("Record keep in {:.1} s", (Self::MIN_MS - t) / 1000.0)
        } else if t < Self::WINDOW_MS {
            format!("Record ✓ full in {:.1} s", (Self::WINDOW_MS - t) / 1000.0)
        } else {
            format!("Record ✓ full, last {} s", Self::WINDOW_MS / 1000.0)
        }
    }

    /// The kept run as CSV (times from its first frame), and marks it written.
    pub fn take_csv(&mut self) -> Option<String> {
        if !self.unsaved || self.kept.is_empty() {
            return None;
        }
        self.unsaved = false;
        let t0 = self.kept[0].at_ms;
        let mut csv = String::from(Self::HEADER);
        csv.push('\n');
        for r in &self.kept {
            csv.push_str(&format!(
                "{:.1},{:.2},{:.0},{:.0},{},{},{},{}\n",
                r.at_ms - t0,
                r.gap_ms,
                r.work_ms * 1000.0,
                r.liquid_ms * 1000.0,
                r.rung,
                r.fps,
                r.cells,
                r.liquid_hz
            ));
        }
        Some(csv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Base {
        Base { liquid_cells: 40, liquid_hz: 120, sparkles: 1.0, rim_lobes: 4 }
    }

    #[test]
    fn power_modes_aim_as_on_the_phone() {
        let fps = |p: Power, hz: i32| FrameGov::new(p, hz, base()).plan().fps;
        assert_eq!(fps(Power::Saver, 144), 30);
        assert_eq!(fps(Power::Efficiency, 60), 30);
        assert_eq!(fps(Power::Balanced, 144), 144);
        assert_eq!(fps(Power::Better, 60), 60);
        assert_eq!(fps(Power::Best, 144), 120);
        assert_eq!(fps(Power::Best, 60), 60);
    }

    #[test]
    fn slow_frames_step_down_and_never_below_24() {
        let mut g = FrameGov::new(Power::Balanced, 60, base());
        let mut t = 0.0;
        for _ in 0..2000 {
            t += 1000.0 / 24.0;
            g.frame(t, 60.0, 0.0);
        }
        assert!(g.plan().fps >= 24);
        assert!(g.plan().liquid_cells < 40);
        assert!(g.line().starts_with("GovN 24fps"), "{}", g.line());
    }

    #[test]
    fn the_recorder_keeps_the_last_long_run_only() {
        let mut g = FrameGov::new(Power::Balanced, 60, base());
        let mut t = 0.0;
        // A long run of 7 s at 60 fps: kept, its last 6 s.
        for _ in 0..420 {
            t += 1000.0 / 60.0;
            g.frame(t, 4.0, 2.0);
        }
        let csv = g.recorder.take_csv().unwrap();
        let rows = csv.lines().count() - 1;
        assert!((355..=362).contains(&rows), "{rows}");
        assert!(csv.starts_with(Recorder::HEADER));
        assert!(g.recorder.take_csv().is_none());
        // A pause, then a short run: dropped, the long one stays.
        t += 1000.0;
        for _ in 0..30 {
            t += 1000.0 / 60.0;
            g.frame(t, 4.0, 2.0);
        }
        assert!(g.recorder.take_csv().is_none());
        assert!(g.recorder.countdown(t).starts_with("Record keep in"));
    }
}
