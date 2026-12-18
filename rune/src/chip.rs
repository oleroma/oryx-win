//! The liquid on the graphics chip (the engine's `engine::host::Chip`, as Goo lab runs it) for
//! the launcher's goo: the goo's thread works out each step's input (`EngineGoo::chip`), the
//! frame runs those steps here on Rune's device and draws the chip's own maps, and what the last
//! step did comes back (a step late) for the goo's thread to make its field from (the tab's push
//! back, the sound, the rim light's flicker), as the engine's host takes it (`Host::take_out`).

use engine::fluid::{FluidInput, FluidOutput};
use engine::host::settings::S;
use std::sync::Mutex;
use std::time::Instant;

/// What the liquid did since the readout was last made, and the readout: as Goo lab's under its
/// liquid, made twice a second.
struct Counts {
    since: Option<Instant>,
    frames: u32,
    steps: usize,
    busy: f64,
    line: String,
}

static COUNTS: Mutex<Counts> = Mutex::new(Counts { since: None, frames: 0, steps: 0, busy: 0.0, line: String::new() });

/// Goo lab's readout of the liquid: frames and steps a second, a step's time, the grid and the
/// Detail and Feature size it's drawn at (and why, when not the ones asked for). Empty until the
/// liquid has run half a second.
pub fn readout() -> String {
    COUNTS.lock().map(|c| c.line.clone()).unwrap_or_default()
}

/// The liquid on one device (the engine's), and the settings it runs with.
pub struct Chip {
    chip: engine::host::Chip,
    /// The liquid layer it steps (`engine::host::Host::layer`, as Goo lab's), and the settings
    /// it was worked out from.
    layer: (Vec<f32>, engine::material::Layer),
    /// Whether its first error was logged.
    failed: bool,
}

impl Chip {
    pub fn new(device: &wgpu::Device) -> Chip {
        Chip {
            chip: engine::host::Chip::new(device),
            layer: {
                let vals = oryx_win::liquid::engine_settings();
                let layer = oryx_win::liquid::layer(&vals);
                (vals, layer)
            },
            failed: false,
        }
    }

    /// The device it runs on.
    pub fn device(&self) -> &wgpu::Device {
        self.chip.device()
    }

    /// Runs the steps `fed` (oldest first) and hands what the last did to `goo`. True when it
    /// stepped.
    pub fn run(&mut self, queue: &wgpu::Queue, fed: &[FluidInput], goo: &oryx_win::goo::Runner) -> bool {
        let t0 = Instant::now();
        let mut out = FluidOutput::default();
        let n = self.chip.run(queue, fed, &self.layer.1, Some(&mut out));
        if let Some(e) = self.chip.error()
            && !self.failed
        {
            self.failed = true;
            crate::log::line(&format!("goo: the liquid on the graphics chip failed: {e}"));
        }
        if n > 0 && out.cells_x > 0 {
            goo.read_back(out);
        }
        // The detail asked for: the Performance level's, for the power mode the launcher is in.
        let asked = oryx_win::liquid::budget(&self.layer.0, goo.physics().power).detail;
        self.count(fed, t0.elapsed().as_secs_f64(), asked);
        n > 0
    }
    /// Counts a frame that ran `fed` in `busy` seconds, and twice a second makes the readout
    /// (`asked`: the detail asked for, px a cell).
    fn count(&self, fed: &[FluidInput], busy: f64, asked: f32) {
        let Ok(mut c) = COUNTS.lock() else { return };
        let now = Instant::now();
        let since = *c.since.get_or_insert(now);
        c.frames += 1;
        c.steps += fed.len();
        c.busy += busy;
        let secs = now.duration_since(since).as_secs_f64();
        if secs < 0.5 {
            return;
        }
        let vals = &self.layer.0;
        let get = |s: S| vals.get(s as usize).copied().unwrap_or(0.0);
        let [_, _, nx, ny] = self.chip.liquid().grid();
        let ripple = fed.last().map_or(0.0, |i| i.r);
        let cell = self.chip.liquid().cell() * ripple;
        let coarser = if cell > asked * 1.01 && nx > 0.0 {
            format!(" (asked {asked:.2}: at most {} cells)", engine::host::CHIP_MOST_CELLS)
        } else {
            String::new()
        };
        let why = if ripple > 0.0 && ripple < get(S::FEATURE) * 0.99 { " (capped: half the shape)" } else { "" };
        let per =
            if c.steps > 0 { format!(" · {:.2} ms a step", c.busy * 1000.0 / c.steps as f64) } else { String::new() };
        c.line = format!(
            "{:.0} fps · {:.0} steps/s{per} · grid {}×{} · detail {cell:.2} px a cell{coarser} · feature {ripple:.1} px{why}",
            c.frames as f64 / secs,
            c.steps as f64 / secs,
            nx as i32,
            ny as i32
        );
        (c.since, c.frames, c.steps, c.busy) = (Some(now), 0, 0, 0.0);
    }

    /// The engine's settings it runs with (Settings → Animation).
    pub fn set_vals(&mut self, vals: &[f32]) {
        if vals != self.layer.0.as_slice() {
            self.layer = (vals.to_vec(), oryx_win::liquid::layer(vals));
        }
    }

    /// The flow, dye, surface and sparkles' maps, once it stepped.
    pub fn maps(&self) -> Option<[&wgpu::Texture; 4]> {
        self.chip.liquid().maps()
    }

    /// The glints map's cells across and down and a cell's size (radii): the sparkles' grid.
    pub fn glint_grid(&self) -> [f32; 3] {
        self.chip.liquid().glint_grid()
    }

    /// How far its grid reaches each way (radii), and its cells across and down.
    pub fn grid(&self) -> [f32; 4] {
        self.chip.liquid().grid()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oryx_win::liquid::EngineGoo;

    /// Olex 2026-12-15: the tab's shallows "completely misaligned"; the icon "should have
    /// separate shallow zone that goes all around its circle backplate", the label its own, with
    /// Shallows › Margin. Oryx's own chain, as the frame runs it: its frame with a tab, the
    /// cover and parts drawn from what lies on it, the steps the goo's thread works out, run on
    /// the chip, and the land read where the look reads it (the frame's middle and one radius,
    /// the chip's grid): at Text depth 0 a circle of land round the icon, a box round the label,
    /// water between them and round them inside the tab.
    #[test]
    fn the_tabs_icon_and_label_lie_on_their_own_shallows() {
        let mut vals = oryx_win::liquid::engine_settings();
        // One margin, the text's and the tab's parts' alike.
        for (s, v) in [(S::SHALLOW, 0.0), (S::SHALLOW_MARGIN, 3.0), (S::SHALLOW_SOFT, 0.0)] {
            vals[s as usize] = v;
        }
        // An input 600 × 70 points with a tab 140 wide, 34 tall over its left part.
        let well =
            oryx_win::shape::inset_tab_frame(600.0, (34.0, 104.0), Some((60.0, 200.0, 0.0)), (20.0, 6.0), 12.0, 0.0);
        let (l, t) = well.iter().fold((f32::MAX, f32::MAX), |(l, t), &(x, y)| (l.min(x), t.min(y)));
        let shape: Vec<(f32, f32)> = well.iter().map(|&(x, y)| (x - l, y - t)).collect();
        let size = shape.iter().fold((0.0f32, 0.0f32), |(w, h), &(x, y)| (w.max(x), h.max(y)));
        let mut goo = EngineGoo::default();
        goo.chip = true;
        goo.set_engine(&vals);
        goo.fit(&shape, (0.0, 0.0), 35.0);
        // The icon's backplate 20 points square, its middle at (90, 17); the label 50 × 10 from
        // x 112, in its part's box from 106 to 190 (in the frame's box).
        let icon = (90.0 - l, 17.0 - t);
        let label = (112.0 - l, 17.0 - t);
        let lying = crate::words::Lying {
            lines: Vec::new(),
            boxes: vec![[icon.0 - 10.0, icon.1 - 10.0, 20.0, 20.0], [label.0, label.1 - 5.0, 50.0, 10.0]],
            parts: vec![
                ([icon.0 - 10.0, icon.1 - 10.0, 20.0, 20.0], true),
                ([label.0 - 6.0, icon.1 - 15.0, 84.0, 30.0], false),
            ],
        };
        let scale = 1.0;
        let (tw, th, cover) = crate::words::cover(&lying, size, scale);
        goo.set_text(tw, th, &cover, scale, &crate::words::parts(&lying, scale));
        // In the text's zone (the look's dip, whole there) at (x, y) points in the frame's box.
        let zone = goo.host.maps[4].clone();
        let dry = |x: f32, y: f32| {
            let (i, j) = ((x * scale) as usize, (y * scale) as usize);
            zone.rgba[(j * zone.w as usize + i) * 4 + 3] >= 128
        };
        let cell = 1.0;
        let (ix, iy) = icon;
        assert!(dry(ix, iy) && dry(ix + 10.0, iy) && dry(ix, iy - 10.0), "land round the icon");
        assert!(!dry(ix + 10.0, iy + 10.0 + 2.0 * cell) || !dry(ix - 11.0, iy + 11.0), "a circle, not a box");
        assert!(!dry(ix - 17.0, iy), "water past the icon's 3 points");
        assert!(
            dry(label.0 + 25.0, label.1) && dry(label.0 - 2.0, label.1) && dry(label.0 + 50.0, label.1),
            "land round the label"
        );
        assert!(!dry(label.0 + 25.0, label.1 + 10.0), "water below the label, past its 3 points");
        assert!(!dry(label.0 + 25.0, label.1 - 10.0), "water above the label, inside the tab");
    }
}
