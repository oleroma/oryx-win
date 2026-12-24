//! Performance levels: how much the engine may spend, the same five levels and settings in every
//! app (the Performance group: Power, then Light, Battery saver, Balanced, Smooth and Ultra, each
//! with its frame rate, liquid steps, detail and sparkles). Power picks the level, or follows the system's
//! power mode, which the app reads (an operating-system call) and hands in
//! ([`Host::set_power`]). The level is where the governor starts from: it drops the frame rate
//! from there when the device can't keep up, and only then brakes the grid.

use super::{Host, S};
use crate::frame::quality::{self, AnimQuality};
use crate::governor::Mode;

/// Power's choices, by its value (a new one goes last: the apps save the value).
pub const POWER_OPTIONS: &[&str] = &[
    "Follow system",
    "Battery saver",
    "Balanced",
    "Smooth",
    "Light",
    "Ultra",
];

/// A performance level, from the lightest to the finest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// For small panels on battery: only Power picks it.
    Light,
    Saver,
    Balanced,
    Smooth,
    /// For a device that needn't spare anything: only Power picks it.
    Ultra,
}

impl Level {
    /// The level the settings `vals` pick (Power), or with Follow system the one the system's
    /// power mode `system` means: battery saver Battery saver, performance Smooth, else Balanced.
    pub fn of(vals: &[f32], system: Mode) -> Level {
        match vals[S::POWER as usize].round() as i32 {
            1 => Level::Saver,
            2 => Level::Balanced,
            3 => Level::Smooth,
            4 => Level::Light,
            5 => Level::Ultra,
            _ => match system {
                Mode::Battery => Level::Saver,
                Mode::Performance => Level::Smooth,
                _ => Level::Balanced,
            },
        }
    }

    /// Its settings: frame rate, liquid steps, cell size, most cells, sparkles.
    fn settings(self) -> [S; 5] {
        match self {
            Level::Light => [
                S::LIGHT_FPS,
                S::LIGHT_STEPS,
                S::LIGHT_DETAIL,
                S::LIGHT_MOST_CELLS,
                S::LIGHT_SPARKLES,
            ],
            Level::Saver => [
                S::SAVER_FPS,
                S::SAVER_STEPS,
                S::SAVER_DETAIL,
                S::SAVER_MOST_CELLS,
                S::SAVER_SPARKLES,
            ],
            Level::Balanced => [
                S::BALANCED_FPS,
                S::BALANCED_STEPS,
                S::DETAIL,
                S::BALANCED_MOST_CELLS,
                S::BALANCED_SPARKLES,
            ],
            Level::Smooth => [
                S::SMOOTH_FPS,
                S::SMOOTH_STEPS,
                S::SMOOTH_DETAIL,
                S::SMOOTH_MOST_CELLS,
                S::SMOOTH_SPARKLES,
            ],
            Level::Ultra => [
                S::ULTRA_FPS,
                S::ULTRA_STEPS,
                S::ULTRA_DETAIL,
                S::ULTRA_MOST_CELLS,
                S::ULTRA_SPARKLES,
            ],
        }
    }

    /// The level's Cell size setting.
    pub fn cell_size(self) -> S {
        self.settings()[2]
    }

    /// The level as Swipely's animation quality modes number it (`frame::quality`).
    pub fn quality_mode(self) -> i32 {
        match self {
            Level::Light | Level::Saver => quality::BATTERY,
            Level::Balanced => quality::BALANCED,
            Level::Smooth | Level::Ultra => quality::SMOOTH,
        }
    }
}

/// The most sparkles a level may carry, times as many as the liquid has at a share of 1.
pub const MOST_SPARKLES: f32 = 3.0;

/// Swipely's goo dot's radius as made, px (its icon's 28 px): its cells are counted for a dot this
/// big, and the bridge makes them the real dot's from there.
pub const DOT_R: f32 = 14.0;

/// What a level may spend.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    pub level: Level,
    /// The most frames a second.
    pub fps: i32,
    /// The most liquid steps a second.
    pub steps: i32,
    /// Cell size, px a cell.
    pub detail: f32,
    /// The most cells its grid may have.
    pub most_cells: i32,
    /// The share of the sparkles carried, 0 to [`MOST_SPARKLES`].
    pub sparkles: f32,
}

/// Level `level`'s budget as the settings `vals` have it.
pub fn budget(vals: &[f32], level: Level) -> Budget {
    let [fps, steps, detail, most_cells, sparkles] = level.settings().map(|s| vals[s as usize]);
    Budget {
        level,
        fps: fps.round().max(24.0) as i32,
        steps: steps.round().max(10.0) as i32,
        detail: detail.max(0.05),
        most_cells: most_cells.round().max(256.0) as i32,
        sparkles: sparkles.clamp(0.0, MOST_SPARKLES),
    }
}

impl Budget {
    /// The engine's cells across a dot (5.2 radii) of radius `r` px at this Cell size, held to
    /// what a dot's grid takes.
    pub fn dot_cells(&self, r: f32) -> i32 {
        Host::dot_cells_of(r / self.detail)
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
            liquid_rim: mode != quality::BATTERY,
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
    fn only_power_picks_the_lightest_and_the_finest_level() {
        let mut vals: Vec<f32> = SETTINGS.iter().map(|s| s.default).collect();
        for system in [Mode::Battery, Mode::Normal, Mode::Performance] {
            assert!(!matches!(
                Level::of(&vals, system),
                Level::Light | Level::Ultra
            ));
        }
        vals[S::POWER as usize] = 4.0;
        assert_eq!(Level::of(&vals, Mode::Performance), Level::Light);
        vals[S::POWER as usize] = 5.0;
        assert_eq!(Level::of(&vals, Mode::Battery), Level::Ultra);
        assert_eq!(
            POWER_OPTIONS.len(),
            SETTINGS[S::POWER as usize].max as usize + 1
        );
    }

    #[test]
    fn the_levels_go_from_light_to_fine() {
        let vals: Vec<f32> = SETTINGS.iter().map(|s| s.default).collect();
        let levels = [
            Level::Light,
            Level::Saver,
            Level::Balanced,
            Level::Smooth,
            Level::Ultra,
        ]
        .map(|l| budget(&vals, l));
        for w in levels.windows(2) {
            assert!(w[0].detail > w[1].detail, "{w:?}");
            assert!(w[0].fps <= w[1].fps && w[0].steps <= w[1].steps, "{w:?}");
            assert!(w[0].sparkles <= w[1].sparkles, "{w:?}");
            assert!(w[0].most_cells <= w[1].most_cells);
        }
        assert_eq!(levels[0].sparkles, 0.0);
    }

    #[test]
    fn each_level_spends_by_its_own_settings() {
        let mut vals: Vec<f32> = SETTINGS.iter().map(|s| s.default).collect();
        vals[S::SAVER_FPS as usize] = 40.0;
        vals[S::SAVER_DETAIL as usize] = 3.0;
        let b = budget(&vals, Level::Saver);
        assert_eq!((b.fps, b.detail), (40, 3.0));
        // The balanced level's cell size is the one Goo lab has always had (1.82 px: 40 cells).
        assert_eq!(budget(&vals, Level::Balanced).dot_cells(DOT_R), 40);
        assert!(budget(&vals, Level::Smooth).dot_cells(DOT_R) > 40);
        assert!(b.dot_cells(DOT_R) < 40);
        let q = b.quality(b.dot_cells(DOT_R));
        assert_eq!((q.fps_cap, q.rim_lobes, q.liquid_rim), (40, 2, false));
    }
}
