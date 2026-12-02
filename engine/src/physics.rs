//! The goo dot's physics settings as it snaps to the next item.
//!
//! Port of swipely `menu/GooPhysics.kt`. Same `f32` maths in the same order, so the settings give
//! swipely's numbers (`engine/spec/trail/physics.csv`).

use std::f32::consts::PI;

/// The goo dot's physics as it snaps to the next item: a damped spring ([`GelBody`](crate::body::GelBody)) kicked by
/// each snap, each part 0..1 (0 off). `overshoot` carries it past the item and back; `squash`
/// draws it out along its path while it moves and flattens it on landing. It rings at `hz` and
/// settles over `settle_ms`. `throw_k` (0..1) is how much of a snap's kick comes from the finger's
/// speed ([`GooPhysics::throw_gain`]). `carry` (0..1) is how much of the swing still going a new
/// snap keeps (Momentum), and `build_top` the most, in swings of one plain snap, that snaps in a
/// row may build it up to (Max build-up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GooPhysics {
    pub overshoot: f32,
    pub squash: f32,
    pub hz: f32,
    pub settle_ms: f32,
    pub throw_k: f32,
    pub carry: f32,
    pub build_top: f32,
    /// Surface tension's part of the rim's frequencies ([`GelBody::rim_springs`](crate::body::GelBody::rim_springs)), radians a second squared; 0 none.
    pub tension: f32,
    /// How much sooner the liquid's viscosity settles the rim's lobes ([`GelBody::rim_springs`](crate::body::GelBody::rim_springs)).
    pub mode_damp: f32,
    /// Rim wobble, 0..1: how much its three- and four-lobed shapes show.
    pub rim: f32,
    /// How much its size breathes, 0..1 (the liquid's Compressibility).
    pub breath: f32,
    /// Liquid pushes rim, 0..1.
    pub liquid_rim: f32,
    /// Skin tightness as a membrane's tension over the gel ([`GooPhysics::skin_tension_of`]), radians a second squared; 0 none.
    pub skin_tension: f32,
}

/// The settings as swipely saves them (percent, or a log step for viscosity); `None` is unset,
/// which takes swipely's default.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Settings {
    pub elasticity: Option<i32>,
    pub softness: Option<i32>,
    pub stiffness: Option<i32>,
    pub damping: Option<i32>,
    pub density: Option<i32>,
    pub throw_pct: Option<i32>,
    pub carry_pct: Option<i32>,
    pub build_pct: Option<i32>,
    pub tension_pct: Option<i32>,
    pub viscosity_step: Option<i32>,
    pub rim_pct: Option<i32>,
    pub compress_pct: Option<i32>,
    pub liquid_rim_pct: Option<i32>,
    pub skin_pct: Option<i32>,
}

impl GooPhysics {
    /// Its default ring, Hz, and settling, ms, at 100% Stiffness and Damping with a liquid as heavy as water.
    pub const HZ: f32 = 5.0;
    pub const SETTLE_MS: f32 = 160.0;
    /// Throw from finger speed: its default, %; the finger's speed a plain snap stands for, items a
    /// second; and how many times that speed still kicks harder.
    pub const THROW_PCT: i32 = 50;
    pub const THROW_REF: f32 = 6.0;
    pub const THROW_TOP: f32 = 2.5;
    /// Momentum and Max build-up: defaults, %.
    pub const CARRY_PCT: i32 = 100;
    pub const BUILD_PCT: i32 = 400;
    /// At full Surface tension (water) the squash rings this many times as fast as the default gel alone.
    pub const TENSION_TOP: f32 = 1.6;
    /// At full Skin tightness, with water and no surface tension, the squash rings this many times as fast.
    pub const SKIN_TOP: f32 = 2.0;
    /// The least of the liquid's push the tightest skin lets through ([`GooPhysics::skin_yield`]).
    pub const SKIN_YIELD_LEAST: f32 = 0.2;
    /// How far full Rim wobble and Softness bend the rim at one swing, of its radius: three lobes, four, and its size breathing.
    pub const RIM3_K: f32 = 0.16;
    pub const RIM4_K: f32 = 0.10;
    pub const BREATH_K: f32 = 0.12;
    /// Liquid pushes rim: its default, %.
    pub const LIQUID_RIM_PCT: i32 = 40;

    /// How much of the liquid's push a skin this tight lets through, 1 with no skin down to
    /// [`Self::SKIN_YIELD_LEAST`].
    pub fn skin_yield(&self) -> f32 {
        if self.skin_tension <= 0.0 {
            return 1.0;
        }
        let w = 2.0 * PI * self.hz;
        let free = w * w + 6.0 * self.tension;
        (free / (free + 6.0 * self.skin_tension))
            .sqrt()
            .clamp(Self::SKIN_YIELD_LEAST, 1.0)
    }

    /// How many lobes a snap rings the rim in at most (2: only its squash), as the animation quality allows.
    pub fn lobes(&self, most: i32) -> i32 {
        if self.rim > 0.0 && self.squash > 0.0 {
            most.clamp(2, 4)
        } else {
            2
        }
    }

    /// How hard a snap kicks the body next to a plain one (1), the finger moving `items_per_s`
    /// items a second along the row (NaN unknown: plain).
    pub fn throw_gain(&self, items_per_s: f32) -> f32 {
        if self.throw_k <= 0.0 || items_per_s.is_nan() {
            return 1.0;
        }
        1.0 + self.throw_k
            * ((items_per_s / crate::tune::get(crate::tune::K::THROW_REF))
                .clamp(0.0, crate::tune::get(crate::tune::K::THROW_TOP))
                - 1.0)
    }

    /// The gel body of these settings (swipely `GooPhysics.of`). `None` when it neither swings nor squashes.
    pub fn of(s: &Settings) -> Option<GooPhysics> {
        let o = pct(s.elasticity.unwrap_or(0), 0, 100);
        let q = pct(s.softness.unwrap_or(0), 0, 100);
        if o <= 0.0 && q <= 0.0 {
            return None;
        }
        Some(GooPhysics {
            overshoot: o,
            squash: q,
            hz: Self::hz_of(s.stiffness, s.density),
            settle_ms: Self::settle_of(s.damping),
            throw_k: pct(s.throw_pct.unwrap_or(Self::THROW_PCT), 0, 100),
            carry: pct(s.carry_pct.unwrap_or(Self::CARRY_PCT), 0, 100),
            build_top: pct(s.build_pct.unwrap_or(Self::BUILD_PCT), 100, 400),
            tension: Self::tension_of(s.tension_pct, s.density),
            mode_damp: Self::mode_damp_of(s.viscosity_step),
            rim: pct(s.rim_pct.unwrap_or(0), 0, 100),
            breath: pct(s.compress_pct.unwrap_or(0), 0, 100),
            liquid_rim: pct(s.liquid_rim_pct.unwrap_or(Self::LIQUID_RIM_PCT), 0, 100),
            skin_tension: Self::skin_tension_of(s.skin_pct, s.density),
        })
    }

    /// Skin tightness `pct` (0 to 100, unset 0) as a share, 0..1.
    pub fn skin_of(pct_: Option<i32>) -> f32 {
        pct(pct_.unwrap_or(0), 0, 100)
    }

    /// Skin tightness over the liquid's density as a membrane's tension, radians a second squared, for n = 1.
    pub fn skin_tension_of(skin_pct: Option<i32>, density: Option<i32>) -> f32 {
        let t = Self::skin_of(skin_pct);
        if t <= 0.0 {
            return 0.0;
        }
        let w = 2.0 * PI * crate::tune::get(crate::tune::K::RING_HZ);
        (crate::tune::get(crate::tune::K::SKIN_TOP).powi(2) - 1.0) / 6.0 * w * w * t
            / density_of(density)
    }

    /// Surface tension over the liquid's density, as its part of the rim's frequencies for n = 1, radians a second squared.
    pub fn tension_of(tension_pct: Option<i32>, density: Option<i32>) -> f32 {
        let t = pct(tension_pct.unwrap_or(0), 0, 100);
        if t <= 0.0 {
            return 0.0;
        }
        let w = 2.0 * PI * crate::tune::get(crate::tune::K::RING_HZ);
        (crate::tune::get(crate::tune::K::TENSION_TOP).powi(2) - 1.0) / 6.0 * w * w * t
            / density_of(density)
    }

    /// How much sooner the rim's lobes settle in a liquid of viscosity `step` (10^(step/25) cP), per n² - 4.
    pub fn mode_damp_of(step: Option<i32>) -> f32 {
        let cp = 10f64.powf(step.unwrap_or(37).clamp(0, 100) as f64 / 25.0) as f32;
        (0.1 / 12.0 * cp / 30.0).min(2.0)
    }

    /// The ring, Hz: the root of its stiffness (%) over the mass of its liquid (density, % of water).
    pub fn hz_of(stiffness: Option<i32>, density: Option<i32>) -> f32 {
        crate::tune::get(crate::tune::K::RING_HZ)
            * (stiffness.unwrap_or(100).clamp(25, 400) as f32 / 100.0 / density_of(density)).sqrt()
    }

    /// The settling, ms, at Wobble damping `damping` %.
    pub fn settle_of(damping: Option<i32>) -> f32 {
        crate::tune::get(crate::tune::K::SETTLE_MS) * 100.0
            / damping.unwrap_or(100).clamp(10, 300) as f32
    }
}

fn pct(v: i32, lo: i32, hi: i32) -> f32 {
    v.clamp(lo, hi) as f32 / 100.0
}

fn density_of(density: Option<i32>) -> f32 {
    density.unwrap_or(100).clamp(30, 300) as f32 / 100.0
}
