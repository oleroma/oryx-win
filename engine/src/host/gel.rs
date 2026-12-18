//! The gel body: the springy bag of liquid an app's goo is (Swipely's dot, Oryx's tab), as it
//! snaps from item to item ([`crate::trail::GooTrail`], [`crate::body::GelBody`]). Its settings
//! are the engine's Gel body group, the same names in every app; the liquid's own settings say
//! how thick and heavy what is in it is (Viscosity, Gravity, Skin › Tightness).

use super::profile::{heaps, thick};
use super::{Host, S};
use crate::physics::{GooPhysics, Settings};

impl Host {
    /// The gel body's settings as the Gel body group has them, with the liquid's (its Viscosity
    /// as a step, its Gravity as how much it breathes, Skin › Tightness), each one an app gives
    /// in `over` (Swipely's item's own) standing over the group's.
    pub fn gel_settings(&self, over: &Settings) -> Settings {
        gel_settings(&self.vals, over)
    }

    /// The gel body these settings make ([`Host::gel_settings`]): `None` when it neither swings
    /// nor squashes.
    pub fn physics(&self, over: &Settings) -> Option<GooPhysics> {
        physics(&self.vals, over)
    }
}

/// [`Host::physics`] from the settings' values alone (`vals` in [`super::settings::SETTINGS`]' order), for
/// a caller that keeps no [`Host`] (the Android bridge, which builds nothing per call).
pub fn physics(vals: &[f32], over: &Settings) -> Option<GooPhysics> {
    GooPhysics::of(&gel_settings(vals, over))
}

/// [`Host::gel_settings`] from the settings' values alone.
pub fn gel_settings(vals: &[f32], over: &Settings) -> Settings {
    let get = |s: S| vals[s as usize];
    let pct = |s: S| Some(get(s).round() as i32);
    let density = get(S::GEL_DENSITY).round() as i32;
    let base = Settings {
        elasticity: pct(S::GEL_ELASTICITY),
        softness: pct(S::GEL_SOFTNESS),
        stiffness: pct(S::GEL_STIFFNESS),
        damping: pct(S::GEL_DAMPING),
        density: Some(density),
        throw_pct: pct(S::GEL_THROW),
        carry_pct: pct(S::GEL_MOMENTUM),
        build_pct: pct(S::GEL_BUILD),
        tension_pct: pct(S::GEL_TENSION),
        viscosity_step: Some(thick::step(get(S::NU), density) as i32),
        rim_pct: pct(S::GEL_RIM),
        compress_pct: Some((100.0 * heaps::compress(get(S::GRAVITY))).round() as i32),
        liquid_rim_pct: pct(S::GEL_LIQUID_RIM),
        skin_pct: Some((100.0 * get(S::SKIN_TIGHT)).round() as i32),
    };
    Settings {
        elasticity: over.elasticity.or(base.elasticity),
        softness: over.softness.or(base.softness),
        stiffness: over.stiffness.or(base.stiffness),
        damping: over.damping.or(base.damping),
        density: over.density.or(base.density),
        throw_pct: over.throw_pct.or(base.throw_pct),
        carry_pct: over.carry_pct.or(base.carry_pct),
        build_pct: over.build_pct.or(base.build_pct),
        tension_pct: over.tension_pct.or(base.tension_pct),
        viscosity_step: over.viscosity_step.or(base.viscosity_step),
        rim_pct: over.rim_pct.or(base.rim_pct),
        compress_pct: over.compress_pct.or(base.compress_pct),
        liquid_rim_pct: over.liquid_rim_pct.or(base.liquid_rim_pct),
        skin_pct: over.skin_pct.or(base.skin_pct),
    }
}
