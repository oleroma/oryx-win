//! Gas: the engine's fluid as a gas (Wall's smoke round its record), run the way every app's
//! liquid is, through one facade. Its settings are named and grouped as the liquid's where they
//! mean the same (Liquid › Viscosity, Pouring › Spread and Fade) and in a Gas group where only a
//! gas has them (it rises, swirls, clings to a body); an app sets them by name each frame, as its
//! scene says, and steps each gas by its key. The source that pours it is the app's WGSL.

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
        "How thick the flow is, design units² a second: neighbouring flow drags itself alike, so fine swirls smooth out first (0 none).";
    SPREAD = "Pouring" "ink_spread" "Spread" 0.0,
        "How fast the gas blurs, design units² a second.";
    FADE = "Pouring" "ink_fade" "Fade" 0.0,
        "How fast the gas thins away, a second.";
    COLOUR_MIX = "Pouring" "colour_mix" "Colour mixing" f32::NAN,
        "Whether the gas carries the colour its source pours, and how fast colours mix besides its spread, design units² a second (not a number: no colour).";
    RISE = "Gas" "rise" "Rise" 0.0,
        "How fast the gas rises along the grid's y (a ring: outward), or along Rise across and down, design units a second² for each unit of gas.";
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
    SQUEEZE = "Gas" "squeeze" "Squeeze" 0.0,
        "How much it piles where the flow gathers: 0 none, 1 waves two cells a step, 4 half a cell.";
    DRAG = "Gas" "drag" "Drag" 0.0,
        "How fast the flow slows, a second.";
    GRIP = "Gas" "grip" "Grip" 0.0,
        "How fast flow along a wall slows, a second.";
    CLING = "Gas" "cling" "Cling" 0.0,
        "How fast it settles toward the body through the air, as fog does, design units a second at its edge.";
    SPIN = "Gas" "spin" "Spin" 0.0,
        "How fast the body spins round the grid's middle, degrees a second (above 0 clockwise), dragging the gas by Grip.";
}

/// A gas's settings at their defaults, in [`GAS_SETTINGS`]' order.
pub fn gas_defaults() -> Vec<f32> {
    GAS_SETTINGS.iter().map(|s| s.default).collect()
}

/// Where a gas lies and what pours it, a frame: the source's uniform block (binding 0, at most
/// [`crate::gpu::APP_UNIFORMS_MAX`] bytes), its grid's rectangle (design units), a ring's radii
/// round its middle, its cells across, and the body moving through it (centre and radius).
pub struct GasPlace {
    pub uniforms: Vec<u8>,
    pub rect: [f32; 4],
    pub ring: Option<[f32; 2]>,
    pub cells: u32,
    pub body: Option<[f32; 3]>,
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

    /// What gas `key`'s settings make of the engine's fluid effects.
    pub fn effects(&self, key: &str) -> Effects {
        let d = gas_defaults();
        let v = self.vals.get(key).unwrap_or(&d);
        let g = |s: G| v[s as usize];
        let num = |x: f32| x.is_finite().then_some(x);
        Effects {
            share: g(G::SWIRL_ENERGY),
            squeeze: g(G::SQUEEZE),
            grip: g(G::GRIP),
            lift: g(G::RISE),
            spread: g(G::SPREAD),
            spin: g(G::SPIN).to_radians(),
            viscosity: g(G::NU),
            swirl_size: g(G::SWIRL_SIZE),
            lift_way: num(g(G::RISE_X))
                .zip(num(g(G::RISE_Y)))
                .map(|(x, y)| [x, y]),
            colour: num(g(G::COLOUR_MIX)),
            cling: g(G::CLING),
            // What a liquid has besides (waves, depth, turbulence, shallows) stays off: a gas.
            ..Default::default()
        }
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
            fade: g(G::FADE),
            drag: g(G::DRAG),
            body: at.body,
        };
        let e = self.effects(key);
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
}
