//! Performance levels: how much the engine may spend, the same three levels and settings in every
//! app (the Performance group: Power, then Battery saver, Balanced and Smooth, each with its
//! frame rate, liquid steps, detail and sparkles). Power picks the level, or follows the system's
//! power mode, which the app reads (an operating-system call) and hands in
//! ([`Host::set_power`]). The level is where the governor starts from: it drops the frame rate
//! from there when the device can't keep up, and only then brakes the grid.

use super::{Host, S};
use crate::frame::quality::{self, AnimQuality};
use crate::governor::Mode;

/// Power's choices, by its value.
pub const POWER_OPTIONS: &[&str] = &["Follow system", "Battery saver", "Balanced", "Smooth"];

/// A performance level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Saver,
    Balanced,
    Smooth,
}

impl Level {
    /// The level the settings `vals` pick (Power), or with Follow system the one the system's
    /// power mode `system` means: battery saver Battery saver, performance Smooth, else Balanced.
    pub fn of(vals: &[f32], system: Mode) -> Level {
        match vals[S::POWER as usize].round() as i32 {
            1 => Level::Saver,
            2 => Level::Balanced,
            3 => Level::Smooth,
            _ => match system {
                Mode::Battery => Level::Saver,
                Mode::Performance => Level::Smooth,
                _ => Level::Balanced,
            },
        }
    }

    /// Its settings: frame rate, liquid steps, detail, sparkles.
    fn settings(self) -> [S; 4] {
        match self {
            Level::Saver => [
                S::SAVER_FPS,
                S::SAVER_STEPS,
                S::SAVER_DETAIL,
                S::SAVER_SPARKLES,
            ],
            Level::Balanced => [
                S::BALANCED_FPS,
                S::BALANCED_STEPS,
                S::DETAIL,
                S::BALANCED_SPARKLES,
            ],
            Level::Smooth => [
                S::SMOOTH_FPS,
                S::SMOOTH_STEPS,
                S::SMOOTH_DETAIL,
                S::SMOOTH_SPARKLES,
            ],
        }
    }

    /// The level as Swipely's animation quality modes number it (`frame::quality`).
    pub fn quality_mode(self) -> i32 {
        match self {
            Level::Saver => quality::BATTERY,
            Level::Balanced => quality::BALANCED,
            Level::Smooth => quality::SMOOTH,
        }
    }
}

/// What a level may spend.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    pub level: Level,
    /// The most frames a second.
    pub fps: i32,
    /// The most liquid steps a second.
    pub steps: i32,
    /// The detail, px a cell.
    pub detail: f32,
    /// The share of the sparkles carried, 0..1.
    pub sparkles: f32,
}

/// Level `level`'s budget as the settings `vals` have it.
pub fn budget(vals: &[f32], level: Level) -> Budget {
    let [fps, steps, detail, sparkles] = level.settings().map(|s| vals[s as usize]);
    Budget {
        level,
        fps: fps.round().max(24.0) as i32,
        steps: steps.round().max(10.0) as i32,
        detail: detail.max(0.05),
        sparkles: sparkles.clamp(0.0, 1.0),
    }
}

impl Budget {
    /// The engine's cells across a dot (5.2 ripples) at this detail, for Feature size `feature`
    /// px: as many cells a ripple as Feature size holds cells of the detail (3.1 to 40).
    pub fn dot_cells(&self, feature: f32) -> i32 {
        Host::dot_cells_of(
            (feature / self.detail).clamp(super::CELLS_A_RIPPLE.0, super::CELLS_A_RIPPLE.1),
        )
    }

    /// The budget as Swipely's animation quality (`frame::quality::AnimQuality`), its liquid
    /// `liquid_cells` across: frame cap, liquid rate (each at or above the 120 a screen gives:
    /// every frame), sparkles, and the level's rim lobes and idle rate.
    pub fn quality(&self, liquid_cells: i32) -> AnimQuality {
        let mode = self.level.quality_mode();
        AnimQuality {
            fps_cap: self.fps.clamp(10, quality::SCREEN),
            liquid_hz: self.steps.clamp(10, quality::SCREEN),
            sparkles: self.sparkles,
            liquid_cells,
            rim_lobes: quality::rim_lobes_of(mode),
            liquid_rim: self.level != Level::Saver,
            idle_fps: quality::idle_fps_of(mode),
        }
    }
}

impl Host {
    /// The level the engine runs at now: Power's, or the system's power mode's.
    pub fn level(&self) -> Level {
        Level::of(&self.vals, self.power.0)
    }

    /// What the level the engine runs at may spend.
    pub fn budget(&self) -> Budget {
        budget(&self.vals, self.level())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::settings::SETTINGS;

    #[test]
    fn power_follows_the_system_unless_it_picks_a_level() {
        let mut vals: Vec<f32> = SETTINGS.iter().map(|s| s.default).collect();
        assert_eq!(Level::of(&vals, Mode::Battery), Level::Saver);
        assert_eq!(Level::of(&vals, Mode::Normal), Level::Balanced);
        assert_eq!(Level::of(&vals, Mode::Performance), Level::Smooth);
        vals[S::POWER as usize] = 1.0;
        assert_eq!(Level::of(&vals, Mode::Performance), Level::Saver);
        vals[S::POWER as usize] = 3.0;
        assert_eq!(Level::of(&vals, Mode::Battery), Level::Smooth);
    }

    #[test]
    fn each_level_spends_by_its_own_settings() {
        let mut vals: Vec<f32> = SETTINGS.iter().map(|s| s.default).collect();
        vals[S::SAVER_FPS as usize] = 40.0;
        vals[S::SAVER_DETAIL as usize] = 3.0;
        let b = budget(&vals, Level::Saver);
        assert_eq!((b.fps, b.detail), (40, 3.0));
        // The balanced level's detail is the one Goo lab has always had (Detail, 1.82: 40 cells).
        assert_eq!(budget(&vals, Level::Balanced).dot_cells(14.0), 40);
        assert!(budget(&vals, Level::Smooth).dot_cells(14.0) > 40);
        assert!(b.dot_cells(14.0) < 40);
        let q = b.quality(b.dot_cells(14.0));
        assert_eq!((q.fps_cap, q.rim_lobes, q.liquid_rim), (40, 2, false));
    }
}
