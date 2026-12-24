//! The liquid on the graphics chip, run by the host: the app hands [`Host`] a [`Chip`] (its
//! graphics device and the liquid made on it, which may be made ahead on a thread of its own so
//! no frame waits for its shaders) and runs [`Host::run_chip`] once a frame after the steps; the
//! host feeds the chip each step's input and fills the look's grid from the chip's own
//! ([`Host::uniforms`]). Every app's liquid runs here the same way; the app only draws the
//! chip's maps ([`Chip::liquid`]).

use super::Host;
use crate::gpu::liquid::Liquid;

/// The liquid on one graphics device.
pub struct Chip {
    device: wgpu::Device,
    liquid: Liquid,
    /// The first error a step gave, kept until the chip is made again.
    error: Option<String>,
}

impl Chip {
    /// The liquid on `device` (its passes compiled the first time it steps, or by
    /// [`Chip::warm`]).
    pub fn new(device: &wgpu::Device) -> Chip {
        Chip {
            device: device.clone(),
            liquid: Liquid::new(device),
            error: None,
        }
    }

    /// Takes one step of a still liquid so every pass is compiled before the first frame needs
    /// it (call it on the thread that made the chip, then hand the chip to the host).
    pub fn warm(&mut self, queue: &wgpu::Queue) -> Result<(), String> {
        let mut host = Host {
            gpu: true,
            ..Host::default()
        };
        let r = 24.0;
        let shape = super::Shape {
            cx: 0.0,
            cy: 0.0,
            hx: r,
            hy: r,
            rc: r,
        };
        host.step(host.step_len(), &shape, None);
        let layer = host.layer();
        for i in host.take_fed() {
            self.liquid.step(&self.device, queue, &i, &layer)?;
        }
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        self.liquid.start_over();
        Ok(())
    }

    /// The device it runs on.
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// The liquid: its maps for the look ([`Liquid::maps`]), its grid and cell, its status.
    pub fn liquid(&self) -> &Liquid {
        &self.liquid
    }

    /// The liquid, to change: hold its steps' commands for the app's own ([`Liquid::hold`]).
    pub fn liquid_mut(&mut self) -> &mut Liquid {
        &mut self.liquid
    }

    /// The first error a step gave, if one did.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Runs the steps `fed` (oldest first, [`Host::take_fed`]) of `layer` ([`Host::layer`]), for
    /// an app whose host works on another thread than its graphics device (Oryx's goo thread):
    /// with `out`, what the last step gave is read back into it (a step late, as
    /// [`Host::run_chip`]'s), for that host's [`Host::take_out`]. How many it ran.
    pub fn run(
        &mut self,
        queue: &wgpu::Queue,
        fed: &[crate::fluid::FluidInput],
        layer: &crate::material::Layer,
        mut out: Option<&mut crate::fluid::FluidOutput>,
    ) -> usize {
        for (k, i) in fed.iter().enumerate() {
            let back = if k + 1 == fed.len() {
                out.as_deref_mut()
            } else {
                None
            };
            self.step(queue, i, layer, back, 1.0);
        }
        fed.len()
    }

    /// One step of `i`, read back into `out` when given; its error kept.
    fn step(
        &mut self,
        queue: &wgpu::Queue,
        i: &crate::fluid::FluidInput,
        layer: &crate::material::Layer,
        out: Option<&mut crate::fluid::FluidOutput>,
        px_per_dp: f32,
    ) {
        self.liquid.set_px_per_dp(px_per_dp);
        let stepped = match out {
            Some(o) => self.liquid.step_out(&self.device, queue, i, layer, o),
            None => self.liquid.step(&self.device, queue, i, layer),
        };
        if let Err(e) = stepped {
            self.error.get_or_insert(e);
        }
    }
}

impl Host {
    /// The liquid runs on `chip` from now on (and the host only works out each step's input).
    pub fn attach_chip(&mut self, chip: Chip) {
        self.gpu = true;
        self.chip = Some(chip);
    }

    /// The liquid on the graphics chip of `device`, made now when the host has none on it.
    pub fn use_device(&mut self, device: &wgpu::Device) {
        if self.chip.as_ref().is_none_or(|c| c.device != *device) {
            self.attach_chip(Chip::new(device));
        }
    }

    /// Takes the chip away (its device is going): the host keeps its settings and input, and the
    /// next chip starts its liquid anew.
    pub fn detach_chip(&mut self) -> Option<Chip> {
        self.chip.take()
    }

    /// The chip the liquid runs on, if any.
    pub fn chip(&self) -> Option<&Chip> {
        self.chip.as_ref()
    }

    /// The chip the liquid runs on, if any, to change.
    pub fn chip_mut(&mut self) -> Option<&mut Chip> {
        self.chip.as_mut()
    }

    /// Runs on the chip every step taken since the last call, oldest first: how many. A step's
    /// error is kept ([`Chip::error`]) and the rest still run. With [`Host::read_back`] on, what
    /// the last of them gave comes back into [`Host::out`] (a step late: nothing waits for the
    /// chip but the first), and the surface liquid follows it ([`Host::measured`]).
    pub fn run_chip(&mut self, queue: &wgpu::Queue) -> usize {
        let fed = self.take_fed();
        let n = fed.len();
        for (k, i) in fed.iter().enumerate() {
            self.chip_step(queue, i, self.reads_back && k + 1 == n, 1.0);
        }
        n
    }

    /// From now on [`Host::run_chip`] reads what the liquid did back into [`Host::out`] (its
    /// flow, push, swirl and the rest: what an app's sound, haptics or push-back follow, as the
    /// processor's liquid gives them). Off by default: an app that only draws needs none.
    pub fn read_back(&mut self, on: bool) {
        self.reads_back = on;
    }

    /// One step of the app's own input `i` on the chip (an app that works out its input itself,
    /// as Swipely's dot, in device px, `px_per_dp` of them a dp; the host's own input is in dp),
    /// what it gave read back into [`Host::out`]. False without a chip.
    pub fn run_chip_input(
        &mut self,
        queue: &wgpu::Queue,
        i: &crate::fluid::FluidInput,
        px_per_dp: f32,
    ) -> bool {
        self.chip_step(queue, i, true, px_per_dp)
    }

    fn chip_step(
        &mut self,
        queue: &wgpu::Queue,
        i: &crate::fluid::FluidInput,
        back: bool,
        px: f32,
    ) -> bool {
        let layer = self.layer();
        let Some(chip) = self.chip.as_mut() else {
            return false;
        };
        if back {
            let mut out = std::mem::take(&mut self.out);
            chip.step(queue, i, &layer, Some(&mut out), px);
            self.take_out(out);
        } else {
            chip.step(queue, i, &layer, None, px);
        }
        true
    }

    /// The look's grid and glints blocks from the chip's own grid, once it has maps: its reach
    /// and cells, and its glints map's cells and a cell's size.
    pub(super) fn chip_grid(&self) -> Option<([f32; 4], [f32; 3])> {
        let l = self.chip.as_ref()?.liquid();
        l.maps().map(|_| (l.grid(), l.glint_grid()))
    }
}
