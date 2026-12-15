//! The liquid on the graphics chip (the engine's `engine::gpu::liquid`, as Goo lab runs it) for
//! the launcher's goo: the goo's thread works out each step's input (`EngineGoo::chip`), the
//! frame runs those steps here on Rune's device and draws the chip's own maps, and reads them
//! back a frame later for the goo's thread to make its field from (the tab's push back, the
//! sound, the rim light's flicker).

use engine::fluid::FluidInput;
use engine::gpu::liquid::Liquid;
use oryx_win::liquid::ChipMaps;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// The flow, dye and surface maps (the chip's first three), read back.
const READ: usize = 3;

/// The liquid on one device, and a read-back of its maps on its way.
pub struct Chip {
    pub device: wgpu::Device,
    liquid: Liquid,
    /// The engine's settings it runs with (Goo lab's Oryx profile).
    pub vals: Vec<f32>,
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
            vals: oryx_win::liquid::engine_settings(),
            back: None,
            stepped: false,
            failed: false,
        }
    }

    /// Runs the steps `fed` (oldest first). True when it stepped.
    pub fn run(&mut self, queue: &wgpu::Queue, fed: &[FluidInput]) -> bool {
        let layer = oryx_win::liquid::layer(&self.vals);
        for i in fed {
            if let Err(e) = self.liquid.step(&self.device, queue, i, &layer)
                && !self.failed
            {
                self.failed = true;
                crate::log::line(&format!("goo: the liquid on the graphics chip failed: {e}"));
            }
        }
        self.stepped |= !fed.is_empty();
        !fed.is_empty()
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
