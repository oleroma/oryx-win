//! The host's pace: how many frames a second the app draws, kept up by the engine's governor
//! (`engine::governor`, the same on the phone and the PC) on what the device manages right now.
//! The app reads the system's power mode and the screen's rate (operating-system calls) and hands
//! them in ([`Host::set_power`]), then hands in each frame's work ([`Host::frame_time`]) and draws
//! at [`Host::fps`]. The governor drops the frame rate first, down to 24; only when even that
//! can't be held does it brake: the liquid's grid one level coarser for the rest of the session
//! ([`Host::braked`]), the liquid itself unchanged (Feature size and the liquid's settings stay).

use super::Host;
use crate::governor::{self, Base, Governor, Mode, Plan, Step};

/// The grid level the ladder starts from: the governor's finest. Its brake is the level below,
/// which the host turns into a coarser cell by the same ratio.
const TOP: i32 = governor::CELLS[governor::CELLS.len() - 1];

/// The governor as the host starts it: normal power on a 60 Hz screen, until the app says.
pub(super) fn new_governor() -> Governor {
    Governor::new(Mode::Normal, 60, base())
}

fn base() -> Base {
    Base {
        liquid_cells: TOP,
        liquid_hz: 60,
        sparkles: 1.0,
        rim_lobes: 4,
    }
}

/// The governor's start for a level's budget `b` (its frame rate and liquid steps; the grid from
/// the finest rung, braked from there).
fn base_of(b: &super::perf::Budget) -> Base {
    Base {
        liquid_cells: TOP,
        liquid_hz: b.steps,
        sparkles: b.sparkles,
        rim_lobes: crate::frame::quality::rim_lobes_of(b.level.quality_mode()),
    }
}

impl Host {
    /// The system's power mode (battery saver: `Mode::Battery`, normal, performance, or a frame
    /// cap of the app's own) and the screen's refresh rate, Hz: what the frame rate aims at
    /// (30, 60 up to the screen's, 120; never below 24). What the governor learnt is kept.
    /// The level the engine runs at follows it ([`Host::level`]: Power, or with Follow system
    /// this mode), and the level's frame rate is the top of the governor's ladder.
    pub fn set_power(&mut self, mode: Mode, screen_hz: i32) {
        self.power = (mode, screen_hz, None);
        self.follow_level();
    }

    /// A frame ended: its work took `work_ms` (the app's own and the engine's) and it came
    /// `interval_ms` after the one before. Whether the frame rate stepped down, up or stayed.
    pub fn frame_time(&mut self, work_ms: f32, interval_ms: f32) -> Step {
        self.follow_level();
        self.pace.frame(work_ms, interval_ms)
    }

    /// Sets the governor to the level's budget when it changed (Power or the level's settings).
    fn follow_level(&mut self) {
        let b = self.budget();
        if self.power.2 != Some(b) {
            self.power.2 = Some(b);
            self.pace
                .set(Mode::Custom(b.fps), self.power.1, base_of(&b));
        }
        self.pace.may_brake(self.get(super::S::BRAKE) > 0.5);
    }

    /// The frame rate to draw at now, frames a second.
    pub fn fps(&self) -> i32 {
        self.pace.plan().fps
    }

    /// Whether the brake is on: the liquid's grid one level coarser, for good.
    pub fn braked(&self) -> bool {
        self.pace.braked
    }

    /// The governor's plan and its state, for a readout.
    pub fn pace(&self) -> (&Governor, Plan) {
        (&self.pace, self.pace.plan())
    }

    /// The governor holds the first rung (bit-exact reference runs, a debug switch).
    pub fn hold_pace(&mut self, fixed: bool) {
        self.pace.fixed = fixed;
    }

    /// How much coarser the brake makes a cell: 1 without it.
    pub(super) fn brake_ratio(&self) -> f32 {
        let cells = self.pace.plan().liquid_cells;
        if cells < TOP {
            TOP as f32 / cells.max(1) as f32
        } else {
            1.0
        }
    }
}
