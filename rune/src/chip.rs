//! The liquid on the graphics chip (the engine's `engine::gpu::liquid`, as Goo lab runs it) for
//! the launcher's goo: the goo's thread works out each step's input (`EngineGoo::chip`), the
//! frame runs those steps here on Rune's device and draws the chip's own maps, and reads them
//! back a frame later for the goo's thread to make its field from (the tab's push back, the
//! sound, the rim light's flicker).

use engine::fluid::FluidInput;
use engine::gpu::liquid::Liquid;
use engine::host::settings::S;
use oryx_win::liquid::ChipMaps;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The flow, dye and surface maps (the chip's first three), read back.
const READ: usize = 3;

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

/// The liquid on one device, and a read-back of its maps on its way.
pub struct Chip {
    pub device: wgpu::Device,
    liquid: Liquid,
    /// The liquid layer it steps (`engine::host::Host::layer`, as Goo lab's), and the settings
    /// it was worked out from.
    layer: (Vec<f32>, engine::material::Layer),
    back: Option<Back>,
    /// Whether it stepped since the last read-back was asked.
    stepped: bool,
    /// The first error a step gave, logged once.
    failed: bool,
}

/// The maps copied into buffers: their size, each row's bytes (padded as a copy needs), how far
/// the grid reached, whether a copy is on its way, and its state: 0 waiting, 1 mapped, 2 failed.
struct Back {
    buffers: Vec<wgpu::Buffer>,
    cols: u32,
    rows: u32,
    row: u32,
    reach: (f32, f32),
    state: Arc<AtomicU8>,
    pending: bool,
}

impl Chip {
    pub fn new(device: &wgpu::Device) -> Chip {
        Chip {
            device: device.clone(),
            liquid: Liquid::new(device),
            layer: {
                let vals = oryx_win::liquid::engine_settings();
                let layer = oryx_win::liquid::layer(&vals);
                (vals, layer)
            },
            back: None,
            stepped: false,
            failed: false,
        }
    }

    /// Runs the steps `fed` (oldest first). True when it stepped.
    pub fn run(&mut self, queue: &wgpu::Queue, fed: &[FluidInput]) -> bool {
        let (layer, t0) = (self.layer.1, Instant::now());
        for i in fed {
            if let Err(e) = self.liquid.step(&self.device, queue, i, &layer)
                && !self.failed
            {
                self.failed = true;
                crate::log::line(&format!("goo: the liquid on the graphics chip failed: {e}"));
            }
        }
        self.stepped |= !fed.is_empty();
        self.count(fed, t0.elapsed().as_secs_f64());
        !fed.is_empty()
    }

    /// Counts a frame that ran `fed` in `busy` seconds, and twice a second makes the readout.
    fn count(&self, fed: &[FluidInput], busy: f64) {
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
        let [_, _, nx, ny] = self.liquid.grid();
        let ripple = fed.last().map_or(0.0, |i| i.r);
        let (cell, asked) = (self.liquid.cell() * ripple, get(S::DETAIL));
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
        self.liquid.maps()
    }

    /// How far its grid reaches each way (radii), and its cells across and down.
    pub fn grid(&self) -> [f32; 4] {
        self.liquid.grid()
    }

    /// Hands a read-back that came in to `goo`, and asks for the next one after a step.
    pub fn read(&mut self, queue: &wgpu::Queue, goo: &oryx_win::goo::Runner) {
        _ = self.device.poll(wgpu::PollType::Poll);
        if let Some(b) = self.back.as_ref().filter(|b| b.pending) {
            match b.state.load(Ordering::Acquire) {
                0 => return,
                1 => {
                    let n = (b.cols * b.rows) as usize;
                    let mut maps = [Vec::new(), Vec::new(), Vec::new()];
                    for (k, buffer) in b.buffers.iter().enumerate() {
                        let Ok(bytes) = buffer.slice(..).get_mapped_range() else {
                            buffer.unmap();
                            continue;
                        };
                        let mut words = Vec::with_capacity(n);
                        for y in 0..b.rows as usize {
                            let at = y * b.row as usize;
                            for x in 0..b.cols as usize {
                                let p = &bytes[at + x * 4..at + x * 4 + 4];
                                // rgba bytes as the processor's argb.
                                words.push(u32::from_be_bytes([p[3], p[0], p[1], p[2]]));
                            }
                        }
                        drop(bytes);
                        buffer.unmap();
                        maps[k] = words;
                    }
                    let [liquid, ink, height] = maps;
                    goo.read_back(ChipMaps { cols: b.cols, rows: b.rows, liquid, ink, height, reach: b.reach });
                }
                _ => {}
            }
            // Buffers that read back are kept for the next one; a failed read-back's are dropped.
            let spare = self.back.take();
            self.back = spare.filter(|b| b.state.load(Ordering::Acquire) == 1).map(|mut b| {
                b.state.store(0, Ordering::Release);
                b.pending = false;
                b
            });
        }
        if !self.stepped {
            return;
        }
        let Some(maps) = self.liquid.maps() else { return };
        let (cols, rows) = (maps[0].width(), maps[0].height());
        let row = (cols * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let fits = self.back.as_ref().is_some_and(|b| b.cols == cols && b.rows == rows);
        if !fits {
            let buffers = (0..READ)
                .map(|_| {
                    self.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("goo read-back"),
                        size: (row * rows) as u64,
                        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                        mapped_at_creation: false,
                    })
                })
                .collect();
            self.back = Some(Back {
                buffers,
                cols,
                rows,
                row,
                reach: (0.0, 0.0),
                state: Arc::new(AtomicU8::new(0)),
                pending: false,
            });
        }
        let grid = self.liquid.grid();
        let Some(b) = self.back.as_mut() else { return };
        b.reach = (grid[0], grid[1]);
        let mut encoder =
            self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("goo read-back") });
        for (k, buffer) in b.buffers.iter().enumerate() {
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: maps[k],
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer,
                    layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
                },
                wgpu::Extent3d { width: cols, height: rows, depth_or_array_layers: 1 },
            );
        }
        queue.submit([encoder.finish()]);
        b.state.store(0, Ordering::Release);
        b.pending = true;
        let left = Arc::new(std::sync::atomic::AtomicUsize::new(READ));
        for buffer in &b.buffers {
            let (state, left) = (b.state.clone(), left.clone());
            buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                if r.is_err() {
                    state.store(2, Ordering::Release);
                } else if left.fetch_sub(1, Ordering::AcqRel) == 1 {
                    _ = state.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire);
                }
            });
        }
        self.stepped = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oryx_win::liquid::EngineGoo;

    fn pollster<F: std::future::Future>(f: F) -> F::Output {
        let mut f = std::pin::pin!(f);
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        loop {
            if let std::task::Poll::Ready(out) = f.as_mut().poll(&mut cx) {
                return out;
            }
            std::thread::yield_now();
        }
    }

    fn device() -> (wgpu::Device, wgpu::Queue) {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster(instance.request_adapter(&Default::default()))
            .expect("a graphics device (on Linux without one, Mesa's lavapipe)");
        pollster(adapter.request_device(&Default::default())).expect("a device")
    }

    /// Texture `tex`'s texels, row by row.
    fn texels(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture) -> Vec<Vec<[u8; 4]>> {
        let (w, h) = (tex.width(), tex.height());
        let row = (w * 4).div_ceil(256) * 256;
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row * h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
            },
            tex.size(),
        );
        queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let data = buf.slice(..).get_mapped_range().unwrap();
        (0..h as usize)
            .map(|j| {
                (0..w as usize)
                    .map(|i| {
                        let k = j * row as usize + i * 4;
                        [data[k], data[k + 1], data[k + 2], data[k + 3]]
                    })
                    .collect()
            })
            .collect()
    }

    /// Olex 2026-12-15: the tab's shallows "completely misaligned"; the icon "should have
    /// separate shallow zone that goes all around its circle backplate", the label its own, with
    /// the tab's own margin. Oryx's own chain, as the frame runs it: its frame with a tab, the
    /// cover and parts drawn from what lies on it, the steps the goo's thread works out, run on
    /// the chip, and the land read where the look reads it (the frame's middle and one radius,
    /// the chip's grid): at Text depth 0 a circle of land round the icon, a box round the label,
    /// water between them and round them inside the tab.
    #[test]
    fn the_tabs_icon_and_label_lie_on_their_own_shallows() {
        let (device, queue) = device();
        let mut vals = oryx_win::liquid::engine_settings();
        // The input's text margin is wide; the tab's parts keep their own.
        for (s, v) in [(S::SHALLOW, 0.0), (S::SHALLOW_MARGIN, 14.0), (S::SHALLOW_SOFT, 0.0)] {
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
        goo.set_text(tw, th, &cover, scale, &crate::words::parts(&lying, scale, 3.0));
        let mut chip = Chip::new(&device);
        chip.set_vals(&vals);
        let mut ripple = 0.0;
        for _ in 0..18 {
            goo.advance(1.0 / 60.0);
            let fed = goo.take_fed();
            ripple = fed.last().map_or(ripple, |i| i.r);
            chip.run(&queue, &fed);
        }
        let height = texels(&device, &queue, chip.maps().expect("maps")[2]);
        let [rx, ry, nx, ny] = chip.grid();
        // As the look reads the maps (host.wgsl's gridAt, gel_shader's middle and radius).
        let middle = (size.0 / 2.0, size.1 / 2.0);
        let dry = |x: f32, y: f32| {
            let i = (((x - middle.0) / ripple / rx + 1.0) / 2.0 * nx + 0.5).round() as usize;
            let j = (((y - middle.1) / ripple / ry + 1.0) / 2.0 * ny + 0.5).round() as usize;
            // Land: the zone whole there (the height map's alpha, what of the cell it leaves; its
            // blue is the surface, the floor's top over land).
            height[j][i][3] == 0
        };
        let cell = 2.0 * rx * ripple / nx;
        assert!(cell < 2.5, "{cell} points a cell");
        let (ix, iy) = icon;
        // (Land to within a cell of the zone's edge: the cells it crosses are only part covered.)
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
