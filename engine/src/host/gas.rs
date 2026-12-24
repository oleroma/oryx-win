//! Gas: the engine's fluid as a gas (Wall's smoke round its record), run the way every app's
//! liquid is, through one facade, on the engine's one settings list ([`SETTINGS`]): the same
//! settings mean the same in every app, and an app uses those that apply to it (a gas has no
//! layer: Wave speed for its Layer depth and Gravity; it rises along the screen; a solid moves
//! through it). An app sets them by name each frame, as its scene says, and steps each gas by its
//! key. The grid's cells are a Performance level's Cell size ([`cell_of`]). The source that pours it
//! is the app's WGSL.

use super::settings::{S, SETTINGS};
use crate::gpu::{Effects, Fluid, Step};
use std::collections::HashMap;

/// A free shear flow's mixing length over its width (Prandtl's, a round jet's).
pub const MIXING_LENGTH: f32 = 0.075;

/// The settings a gas runs on ([`effects_of`], [`fade_of`], [`Gases::step`]), in the order an
/// app shows them: every one that controls a fluid but what needs a layer under it (Layer depth,
/// Shallows) or a liquid's buckets and finger. An app with a gas shows these, with the engine's
/// names, units and ranges (Olex 2026-12-18: "nothing that controls simulation should be app
/// specific").
pub const USES: [S; 19] = [
    S::FEATURE_CELLS,
    S::NU,
    S::FLOW,
    S::WAVE,
    S::TURBULENCE,
    S::BACKSCATTER,
    S::DRAG,
    S::SWIRL,
    S::SWIRL_SIZE,
    S::SWIRL_ENERGY,
    S::RISE,
    S::RISE_X,
    S::RISE_Y,
    S::GRIP,
    S::CLING,
    S::SPIN,
    S::INK_SPREAD,
    S::INK_FADE,
    S::COLOUR_MIX,
];

/// Whether a gas runs on setting `name` ([`USES`]).
pub fn uses(name: &str) -> bool {
    USES.iter().any(|s| SETTINGS[*s as usize].name == name)
}

/// The settings at their defaults, in [`SETTINGS`]' order.
pub fn gas_defaults() -> Vec<f32> {
    SETTINGS.iter().map(|s| s.default).collect()
}

/// Where a gas lies and what pours it, a frame: the source's uniform block (binding 0, at most
/// [`crate::gpu::APP_UNIFORMS_MAX`] bytes), its grid's rectangle (design units), a ring's radii
/// round its middle, its cells across, the solid moving through it (centre and radius), how
/// many millimetres a design unit is on the screen (the settings are in mm and seconds), and
/// whether it carries colour.
pub struct GasPlace {
    pub uniforms: Vec<u8>,
    pub rect: [f32; 4],
    pub ring: Option<[f32; 2]>,
    pub cells: u32,
    pub body: Option<[f32; 3]>,
    pub mm: f32,
    /// Whether its source pours colour (`gas_colour`), mixed by Pouring › Colour mixing.
    pub colour: bool,
}

/// The design units a grid cell is at a Performance level's Cell size `detail` (CSS px a cell, as the
/// liquid's) on a screen of `mm` millimetres a design unit.
pub fn cell_of(detail: f32, mm: f32) -> f32 {
    detail.max(0.1) * crate::material::MM_PER_DIP / mm.max(1e-6)
}

/// The gases of one app, each by its key, on one graphics device.
pub struct Gases {
    fluid: Fluid,
    /// Each gas's settings ([`SETTINGS`]' order), as last set.
    vals: HashMap<String, Vec<f32>>,
}

impl Gases {
    pub fn new(device: &wgpu::Device) -> Gases {
        Gases {
            fluid: Fluid::new(device),
            vals: HashMap::new(),
        }
    }

    /// Sets gas `key`'s setting `name` ([`SETTINGS`]); false when there is none of that name.
    pub fn set(&mut self, key: &str, name: &str, v: f32) -> bool {
        let Some(k) = SETTINGS.iter().position(|s| s.name == name) else {
            return false;
        };
        self.vals.entry(key.to_owned()).or_insert_with(gas_defaults)[k] = v;
        true
    }

    /// Gas `key`'s setting `name`, as set (its default when not).
    pub fn get(&self, key: &str, name: &str) -> Option<f32> {
        let k = SETTINGS.iter().position(|s| s.name == name)?;
        Some(self.vals.get(key).map_or(SETTINGS[k].default, |v| v[k]))
    }

    /// What gas `key`'s settings make of the engine's fluid effects, on a screen of `mm`
    /// millimetres a design unit (the effects are in design units), its grid's cells `cell` design
    /// units big.
    pub fn effects(&self, key: &str, mm: f32, cell: f32, colour: bool) -> Effects {
        let d = gas_defaults();
        effects_of(self.vals.get(key).unwrap_or(&d), mm, cell, colour)
    }

    /// How fast gas `key` thins away, a share a second ([`fade_of`]).
    fn fade_rate(&self, key: &str) -> f32 {
        let d = gas_defaults();
        fade_of(self.vals.get(key).unwrap_or(&d))
    }

    /// Hands gas `key`'s source the picture it reads (straight rgba, rows top first), or none.
    pub fn picture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        picture: Option<([u32; 2], &[u8])>,
    ) {
        self.fluid.picture(device, queue, key, picture);
    }

    /// Steps gas `key` up to time `t` (s), poured by its source `wgsl`, where `at` says, as its
    /// settings say.
    pub fn step(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        wgsl: &str,
        at: &GasPlace,
        t: f64,
    ) -> Result<(), String> {
        let g = |s: S| self.get(key, SETTINGS[s as usize].name).unwrap_or(0.0);
        let step = Step {
            uniforms: at.uniforms.clone(),
            rect: at.rect,
            ring: at.ring,
            cells: at.cells,
            swirl: g(S::SWIRL),
            fade: self.fade_rate(key),
            drag: g(S::DRAG),
            body: at.body,
        };
        let e = self.effects(key, at.mm, step.cell_across(), at.colour);
        self.fluid.step_with(device, queue, key, wgsl, &step, &e, t)
    }

    /// The grid shaders read for gas `key`, once it has stepped.
    pub fn read(&self, key: &str) -> Option<&wgpu::Texture> {
        self.fluid.read(key)
    }

    /// The colour gas `key` carries for shaders to read, when it carries one.
    pub fn colour(&self, key: &str) -> Option<&wgpu::Texture> {
        self.fluid.colour(key)
    }

    /// Each gas's grid and steps so far.
    pub fn status(&self) -> String {
        self.fluid.status()
    }
}

/// What settings `v` ([`SETTINGS`]' order) make of the engine's fluid effects for a gas, on a
/// screen of `mm` millimetres a design unit (the effects are in design units), its grid's cells
/// `cell` design units big; `colour`: it carries the colour its source pours.
pub fn effects_of(v: &[f32], mm: f32, cell: f32, colour: bool) -> Effects {
    let g = |s: S| v[s as usize];
    let mm = mm.max(1e-6);
    // mm² a second as design units² a second; mm a second (and a second²) as design units.
    let area = |x: f32| x / (mm * mm);
    let length = |x: f32| x / mm;
    let way = [g(S::RISE_X), g(S::RISE_Y)];
    Effects {
        share: g(S::SWIRL_ENERGY),
        wave: length(crate::host::settings::wave_of(g(S::WAVE))),
        flow_index: g(S::FLOW),
        shear_time: crate::material::Layer::SHEAR_TIME,
        grip: g(S::GRIP),
        lift: length(g(S::RISE)),
        spread: area(g(S::INK_SPREAD).max(0.0)),
        spin: g(S::SPIN).to_radians(),
        viscosity: area(g(S::NU).max(0.0)),
        swirl_size: length(g(S::SWIRL_SIZE).max(0.0)),
        lift_way: (way.iter().all(|w| w.is_finite()) && way != [0.0, 0.0]).then_some(way),
        colour: colour.then(|| area(g(S::COLOUR_MIX).max(0.0))),
        cling: length(g(S::CLING)),
        // Prandtl's mixing length: a jet's eddies are 0.075 × its width.
        turbulence: g(S::TURBULENCE).max(0.0) * MIXING_LENGTH * g(S::FEATURE_CELLS).max(0.0) * cell,
        backscatter: g(S::BACKSCATTER).max(0.0),
        // What a layer has besides (a floor under it, its depth; shallows) stays off: a gas has
        // none.
        ..Default::default()
    }
}

/// How fast settings `v` thin a gas away, a share a second, from Pouring › Fade (seconds; 0 never).
pub fn fade_of(v: &[f32]) -> f32 {
    let f = v[S::INK_FADE as usize];
    if f > 0.0 {
        1.0 / f
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_a_gas_shows_does_something() {
        // Olex 2026-12-18: no do-nothing sliders. Each of USES moves the gas's effects, its fade
        // or (Swirl, Drag) its step.
        let base = gas_defaults();
        for s in USES {
            let d = &SETTINGS[s as usize];
            let mut v = base.clone();
            v[s as usize] = if d.default == d.max {
                d.min
            } else {
                (d.default + d.max) / 2.0
            };
            let moved = effects_of(&v, 0.2, 2.0, true) != effects_of(&base, 0.2, 2.0, true)
                || fade_of(&v) != fade_of(&base)
                || matches!(s, S::SWIRL | S::DRAG);
            assert!(moved, "{}", d.name);
        }
    }

    #[test]
    fn a_gas_takes_the_liquids_real_units_whatever_the_screen() {
        // Olex 2026-12-18: parity; the gas's settings in mm and seconds as the liquid's, not
        // Wall's own shares of its record's size.
        let mut v = gas_defaults();
        let mut set = |n: &str, x: f32| {
            let k = SETTINGS.iter().position(|s| s.name == n).expect(n);
            v[k] = x;
        };
        set("nu", 1.0);
        set("ink_spread", 2.0);
        set("ink_fade", 4.0);
        set("wave", 100.0);
        set("rise", 10.0);
        set("cling", 5.0);
        set("colour_mix", 3.0);
        set("swirl_size", 2.0);
        set("turbulence", 2.0);
        set("feature_cells", 10.0);
        let e = effects_of(&v, 0.05, 3.175, true);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3 * b.abs().max(1.0);
        assert!(near(e.viscosity, 400.0), "{}", e.viscosity);
        assert!(near(e.spread, 800.0));
        assert!(near(e.colour.unwrap(), 1200.0));
        assert!(near(e.wave, 2000.0) && near(e.lift, 200.0) && near(e.cling, 100.0));
        assert!(near(fade_of(&v), 0.25));
        assert!(near(e.swirl_size, 40.0), "swirls a size, not cells");
        // 2 × 0.075 × 10 cells of 3.175 (a px on this screen) = 4.76 design units.
        assert!(
            near(e.turbulence, 4.7625),
            "eddies a size: {}",
            e.turbulence
        );
        // Twice the design units a millimetre: twice as far, four times the area.
        assert!(near(effects_of(&v, 0.025, 6.35, true).viscosity, 1600.0));
        v[S::INK_FADE as usize] = 0.0;
        assert_eq!(fade_of(&v), 0.0, "0 never fades");
        // A Performance level's Cell size: 1 px (0.159 mm) on a 0.0565 mm a unit screen.
        assert!(near(cell_of(1.0, 0.0565), 2.81));
    }
}
