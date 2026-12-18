//! Gas: the engine's fluid as a gas (Wall's smoke round its record), run the way every app's
//! liquid is, through one facade. Its settings are named and grouped as the liquid's where they
//! mean the same (Liquid › Viscosity, Pouring › Spread and Fade), in the same real units (mm,
//! seconds), and in a Gas group where only a gas has them (its waves are sound, not a layer's: it
//! rises, swirls, clings to a body); an app sets them by name each frame, as its scene says, and
//! steps each gas by its key. The grid's cells are a Performance level's Detail ([`cell_of`]).
//! The source that pours it is the app's WGSL.

use super::settings::Setting;
use crate::gpu::{Effects, Fluid, Step};
use std::collections::HashMap;

macro_rules! gas_settings {
    ($( $id:ident = $group:literal $name:literal $label:literal $def:expr, $about:literal; )*) => {
        /// Each gas setting's place in [`GAS_SETTINGS`].
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(usize)]
        pub enum G { $($id),* }
        /// A gas's settings: name, group and label as the liquid's where they mean the same.
        pub static GAS_SETTINGS: &[Setting] = &[
            $( Setting { group: $group, name: $name, label: $label, default: $def, min: f32::MIN,
                max: f32::MAX, step: 0.0, about: $about } ),*
        ];
    };
}

gas_settings! {
    NU = "Liquid" "nu" "Viscosity" 0.0,
        "How thick the flow is, mm² a second, as the liquid's (air 15): neighbouring flow drags itself alike, so fine swirls smooth out first (0 none).";
    WAVE = "Gas" "wave" "Wave speed" 0.0,
        "How fast its pressure waves run, mm a second (a gas's speed of sound; a liquid's come from its Layer depth and Gravity): where the flow gathers, gas piles up and pushes back, higher the slower they run. 0: never piles up.";
    SPREAD = "Pouring" "ink_spread" "Spread" 0.0,
        "How fast the gas blurs into the air, mm² a second.";
    FADE = "Pouring" "ink_fade" "Fade" 0.0,
        "How long the gas takes to thin away, seconds, as what the liquid pours takes to turn back (0 never).";
    COLOUR_MIX = "Pouring" "colour_mix" "Colour mixing" f32::NAN,
        "Whether the gas carries the colour its source pours, and how fast colours mix besides its spread, mm² a second (not a number: no colour).";
    RISE = "Gas" "rise" "Rise" 0.0,
        "How fast the gas rises along the grid's y (a ring: outward), or along Rise across and down, mm a second² for each unit of gas (below 0 it sinks).";
    RISE_X = "Gas" "rise_x" "Rise across" f32::NAN,
        "Which way it rises on the screen, across (with Rise down; not a number: the grid's y).";
    RISE_Y = "Gas" "rise_y" "Rise down" f32::NAN,
        "Which way it rises on the screen, down (with Rise across).";
    SWIRL = "Gas" "swirl" "Swirl" 0.0,
        "How hard the flow's own whirls are kept spinning.";
    SWIRL_SIZE = "Gas" "swirl_size" "Swirl size" 1.0,
        "How wide the eddies kept spinning are, cells (1 the finest the grid holds).";
    SWIRL_ENERGY = "Gas" "swirl_energy" "Swirl energy" 1.0,
        "How much of the energy drag takes the swirl may put back, 0 to 1.";
    DRAG = "Gas" "drag" "Drag" 0.0,
        "How fast the flow slows, a second.";
    GRIP = "Gas" "grip" "Grip" 0.0,
        "How fast flow along a body's edge slows, a second (0 it slides freely).";
    CLING = "Gas" "cling" "Cling" 0.0,
        "How fast it settles toward the body through the air, as fog does, mm a second at its edge.";
    SPIN = "Gas" "spin" "Spin" 0.0,
        "How fast the body spins round the grid's middle, degrees a second (above 0 clockwise), dragging the gas by Grip.";
}

/// A gas's settings at their defaults, in [`GAS_SETTINGS`]' order.
pub fn gas_defaults() -> Vec<f32> {
    GAS_SETTINGS.iter().map(|s| s.default).collect()
}

/// Where a gas lies and what pours it, a frame: the source's uniform block (binding 0, at most
/// [`crate::gpu::APP_UNIFORMS_MAX`] bytes), its grid's rectangle (design units), a ring's radii
/// round its middle, its cells across, the body moving through it (centre and radius), and how
/// many millimetres a design unit is on the screen (the settings are in mm and seconds, as the
/// liquid's).
pub struct GasPlace {
    pub uniforms: Vec<u8>,
    pub rect: [f32; 4],
    pub ring: Option<[f32; 2]>,
    pub cells: u32,
    pub body: Option<[f32; 3]>,
    pub mm: f32,
}

/// The design units a grid cell is at a Performance level's Detail `detail` (CSS px a cell, as the
/// liquid's) on a screen of `mm` millimetres a design unit.
pub fn cell_of(detail: f32, mm: f32) -> f32 {
    detail.max(0.1) * crate::material::MM_PER_DIP / mm.max(1e-6)
}

/// The gases of one app, each by its key, on one graphics device.
pub struct Gases {
    fluid: Fluid,
    /// Each gas's settings ([`GAS_SETTINGS`]' order), as last set.
    vals: HashMap<String, Vec<f32>>,
}

impl Gases {
    pub fn new(device: &wgpu::Device) -> Gases {
        Gases {
            fluid: Fluid::new(device),
            vals: HashMap::new(),
        }
    }

    /// Sets gas `key`'s setting `name` ([`GAS_SETTINGS`]); false when there is none of that name.
    pub fn set(&mut self, key: &str, name: &str, v: f32) -> bool {
        let Some(k) = GAS_SETTINGS.iter().position(|s| s.name == name) else {
            return false;
        };
        self.vals.entry(key.to_owned()).or_insert_with(gas_defaults)[k] = v;
        true
    }

    /// Gas `key`'s setting `name`, as set (its default when not).
    pub fn get(&self, key: &str, name: &str) -> Option<f32> {
        let k = GAS_SETTINGS.iter().position(|s| s.name == name)?;
        Some(self.vals.get(key).map_or(GAS_SETTINGS[k].default, |v| v[k]))
    }

    /// What gas `key`'s settings make of the engine's fluid effects, on a screen of `mm`
    /// millimetres a design unit (the effects are in design units).
    pub fn effects(&self, key: &str, mm: f32) -> Effects {
        let d = gas_defaults();
        effects_of(self.vals.get(key).unwrap_or(&d), mm)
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
        let g = |s: G| self.get(key, GAS_SETTINGS[s as usize].name).unwrap_or(0.0);
        let step = Step {
            uniforms: at.uniforms.clone(),
            rect: at.rect,
            ring: at.ring,
            cells: at.cells,
            swirl: g(G::SWIRL),
            fade: self.fade_rate(key),
            drag: g(G::DRAG),
            body: at.body,
        };
        let e = self.effects(key, at.mm);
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

/// What gas settings `v` ([`GAS_SETTINGS`]' order) make of the engine's fluid effects, on a screen
/// of `mm` millimetres a design unit (the effects are in design units).
pub fn effects_of(v: &[f32], mm: f32) -> Effects {
    let g = |s: G| v[s as usize];
    let num = |x: f32| x.is_finite().then_some(x);
    let mm = mm.max(1e-6);
    // mm² a second as design units² a second; mm a second (and a second²) as design units.
    let area = |x: f32| x / (mm * mm);
    let length = |x: f32| x / mm;
    Effects {
        share: g(G::SWIRL_ENERGY),
        wave: length(g(G::WAVE).max(0.0)),
        grip: g(G::GRIP),
        lift: length(g(G::RISE)),
        spread: area(g(G::SPREAD)),
        spin: g(G::SPIN).to_radians(),
        viscosity: area(g(G::NU)),
        swirl_size: g(G::SWIRL_SIZE),
        lift_way: num(g(G::RISE_X))
            .zip(num(g(G::RISE_Y)))
            .map(|(x, y)| [x, y]),
        colour: num(g(G::COLOUR_MIX)).map(area),
        cling: length(g(G::CLING)),
        // What a liquid has besides (a layer's depth and gravity, turbulence, shallows)
        // stays off: a gas.
        ..Default::default()
    }
}

/// How fast gas settings `v` thin it away, a share a second, from its Fade (seconds; 0 never).
pub fn fade_of(v: &[f32]) -> f32 {
    let f = v[G::FADE as usize];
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
    fn a_gas_shares_the_liquids_names_where_they_mean_the_same() {
        // #25 Single entry point (Olex 2026-12-17: "Wall's gas as a Host preset, same groups and
        // names").
        for name in ["nu", "ink_spread", "ink_fade"] {
            let gas = GAS_SETTINGS.iter().find(|s| s.name == name).unwrap();
            let liquid = super::super::settings::SETTINGS
                .iter()
                .find(|s| s.name == name)
                .unwrap();
            assert_eq!(
                (gas.group, gas.label),
                (liquid.group, liquid.label),
                "{name}"
            );
        }
        let names: Vec<_> = GAS_SETTINGS.iter().map(|s| s.name).collect();
        let mut unique = names.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), names.len(), "each name once");
    }

    #[test]
    fn a_gas_takes_the_liquids_real_units_whatever_the_screen() {
        // Olex 2026-12-18: parity; the gas's settings in mm and seconds as the liquid's, not
        // Wall's own shares of its record's size.
        let mut v = gas_defaults();
        let mut set = |n: &str, x: f32| {
            let k = GAS_SETTINGS.iter().position(|s| s.name == n).expect(n);
            v[k] = x;
        };
        set("nu", 1.0);
        set("ink_spread", 2.0);
        set("ink_fade", 4.0);
        set("wave", 100.0);
        set("rise", 10.0);
        set("cling", 5.0);
        set("colour_mix", 3.0);
        let e = effects_of(&v, 0.05);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3 * b.abs().max(1.0);
        assert!(near(e.viscosity, 400.0), "{}", e.viscosity);
        assert!(near(e.spread, 800.0));
        assert!(near(e.colour.unwrap(), 1200.0));
        assert!(near(e.wave, 2000.0) && near(e.lift, 200.0) && near(e.cling, 100.0));
        assert!(near(fade_of(&v), 0.25));
        // Twice the design units a millimetre: twice as far, four times the area.
        assert!(near(effects_of(&v, 0.025).viscosity, 1600.0));
        v[G::FADE as usize] = 0.0;
        assert_eq!(fade_of(&v), 0.0, "0 never fades");
        // A Performance level's Detail as cells: 1 px (0.159 mm) on a 0.0565 mm a unit screen.
        assert!(near(cell_of(1.0, 0.0565), 2.81));
    }
}
