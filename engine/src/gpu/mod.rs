//! The fluid on the graphics card (feature `gpu`): a stable-fluids solver (Stam) as small fragment
//! passes over `Rgba16Float` grids, for grids far bigger than the processor could step each frame.
//!
//! Moved as is from Wall's gas (oleroma/Wall `core/wall/src/gas.rs`): each step adds the app's
//! sources and forces, keeps eddies spinning (vorticity confinement), carries the flow along
//! itself, makes it incompressible (a pressure solve by Jacobi iterations) and carries the gas
//! along the flow. A grid is a rectangle or a ring round a shape (log-polar: fine near the
//! inside, its cells growing outward, joined up round it).
//!
//! The app gives each fluid its WGSL: binding 0 (its own uniforms, whose bytes it hands over in
//! [`Step::uniforms`]) and `fn gas_source(p: vec2<f32>) -> vec4<f32>`, which at a point in design
//! units gives the gas added a second, the force (x, y, design units a second squared) and how
//! solid the point is (0 open to 1 wall). Shaders then read [`Fluid::read`]: density, flow in
//! design units a second, spin.

use std::collections::HashMap;

/// The grid's uniforms, bindings and full-grid triangle; the app's WGSL comes after it.
const HEAD: &str = include_str!("head.wgsl");
/// The passes.
const SOLVER: &str = include_str!("solver.wgsl");

/// The passes, in the order of [`Pass`].
const PASSES: [&str; 7] = [
    "sim_force",
    "sim_advect",
    "sim_div",
    "sim_jacobi",
    "sim_project",
    "sim_dye",
    "sim_out",
];

/// One of the solver's passes (its index in [`PASSES`]).
#[derive(Clone, Copy)]
enum Pass {
    Force,
    Advect,
    Div,
    Jacobi,
    Project,
    Dye,
    Out,
}

// The grids, by index.
const V: [usize; 2] = [0, 1];
const D: [usize; 2] = [2, 3];
const P: [usize; 2] = [4, 5];
const AUX: usize = 6;
const READ: usize = 7;
const GRIDS: usize = 8;

const GRID_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Pressure iterations a step.
const ITERATIONS: usize = 20;
/// At most this many steps a frame; a longer gap (the screen was off) skips ahead.
const MAX_STEPS: u32 = 4;
/// The app's uniforms go first in the buffer, up to this many bytes; the grid's own follow.
pub const APP_UNIFORMS_MAX: usize = 512;
/// The grid's own uniforms: four `vec4<f32>`.
const SIM_BYTES: usize = 64;
const BUFFER_BYTES: usize = APP_UNIFORMS_MAX + SIM_BYTES;
/// Cells across, at least and at most; rows out, the same.
const CELLS_MIN: u32 = 8;
const CELLS_MAX: u32 = 2048;
const ROWS_MAX: f32 = 1024.0;
/// A ring's outer radius is at least this much its inner one.
const RING_MIN_RATIO: f32 = 1.05;
/// Steps a second, at least and at most.
const RATE_MIN: f32 = 1.0;
const RATE_MAX: f32 = 120.0;
/// A gap this long (seconds) starts the clock again instead of catching up.
const GAP_S: f64 = 2.0;

/// How many steps to run at time `t`, and the time stepped to. The first step, and the one after
/// a gap or a jump back in time, always runs: working it out as `t - (t - dt)` lost it to rounding
/// once `t` grew, and then the gas never started.
fn plan(last: Option<f64>, t: f64, dt: f64) -> (u32, f64) {
    match last {
        Some(last) if t >= last && t - last < GAP_S => {
            let steps = ((t - last) / dt).floor() as u32;
            if steps > MAX_STEPS {
                (MAX_STEPS, t)
            } else {
                (steps, last + f64::from(steps) * dt)
            }
        }
        _ => (1, t),
    }
}

/// One step's settings, from the app.
pub struct Step {
    /// The bytes of the app's binding 0, at most [`APP_UNIFORMS_MAX`].
    pub uniforms: Vec<u8>,
    /// The grid's rectangle in design units.
    pub rect: [f32; 4],
    /// A ring's inner and outer radius, round the rectangle's centre.
    pub ring: Option<[f32; 2]>,
    pub cells: u32,
    pub rate: f32,
    pub swirl: f32,
    pub fade: f32,
    pub drag: f32,
}

impl Step {
    /// The ring's radii as stepped: the inner at least 1, the outer a little past it.
    fn ring(&self) -> Option<[f32; 2]> {
        self.ring.map(|[a, b]| {
            let inner = a.max(1.0);
            [inner, b.max(inner * RING_MIN_RATIO)]
        })
    }

    /// Cells across and rows out. A ring's cells are square: as many rows as a cell's width fits
    /// in the log of the radii's ratio.
    fn size(&self) -> [u32; 2] {
        let cells = self.cells.clamp(CELLS_MIN, CELLS_MAX);
        let rows = match self.ring() {
            Some([a, b]) => (b / a).ln() / std::f32::consts::TAU * cells as f32,
            None => self.rect[3] / self.rect[2].max(1e-3) * cells as f32,
        };
        [cells, rows.round().clamp(CELLS_MIN as f32, ROWS_MAX) as u32]
    }

    /// The grid's own uniforms for a grid `size` stepped every `dt` seconds.
    fn sim_block(&self, size: [u32; 2], dt: f32) -> [f32; 16] {
        let r = self.rect;
        let (corner, ring_k) = match self.ring() {
            Some([a, b]) => (
                [r[0] + r[2] / 2.0, r[1] + r[3] / 2.0],
                [1.0, a, b, (b / a).ln()],
            ),
            None => ([r[0], r[1]], [0.0; 4]),
        };
        [
            size[0] as f32,
            size[1] as f32,
            dt,
            r[2] / size[0] as f32,
            corner[0],
            corner[1],
            r[2],
            r[3],
            self.swirl.max(0.0),
            self.fade.max(0.0),
            self.drag.max(0.0),
            0.0,
            ring_k[0],
            ring_k[1],
            ring_k[2],
            ring_k[3],
        ]
    }
}

/// One fluid's grids and passes.
struct Sim {
    size: [u32; 2],
    ring: bool,
    views: Vec<wgpu::TextureView>,
    grids: Vec<wgpu::Texture>,
    pipelines: Vec<wgpu::RenderPipeline>,
    uniforms: wgpu::Buffer,
    /// The app's uniforms' size, bytes (its binding's size).
    app_bytes: u64,
    binds: HashMap<(usize, usize), wgpu::BindGroup>,
    v: usize,
    d: usize,
    p: usize,
    /// The time of the last step, seconds.
    last: Option<f64>,
    /// Steps taken, for the status.
    steps: u64,
}

/// A fluid made for a key: its grids, or why its WGSL didn't compile.
type Made = Result<Sim, String>;

/// The solver's shared parts, and each fluid by key.
pub struct Fluid {
    layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    sampler: wgpu::Sampler,
    /// For rings: across joins up.
    wrap: wgpu::Sampler,
    sims: HashMap<String, Made>,
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn grid_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

impl Fluid {
    pub fn new(device: &wgpu::Device) -> Fluid {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluid"),
            entries: &[
                uniform_entry(0),
                uniform_entry(1),
                grid_entry(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                grid_entry(4),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluid"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("fluid"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let wrap = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("fluid ring"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::Repeat,
            ..Default::default()
        });
        Fluid {
            layout,
            pipeline_layout,
            sampler,
            wrap,
            sims: HashMap::new(),
        }
    }

    /// Each fluid's grid and steps so far, one line each (the key up to its first `|`).
    pub fn status(&self) -> String {
        let mut out: Vec<String> = self
            .sims
            .iter()
            .map(|(key, sim)| {
                let name = key.split('|').next().unwrap_or(key);
                match sim {
                    Ok(s) => format!(
                        "Gas {name}: {}×{} cells{}, {} steps, at {:.1} s",
                        s.size[0],
                        s.size[1],
                        if s.ring { " (ring)" } else { "" },
                        s.steps,
                        s.last.unwrap_or(0.0)
                    ),
                    Err(_) => format!("Gas {name}: didn't compile"),
                }
            })
            .collect();
        out.sort();
        out.join("\n")
    }

    /// The grid shaders read for fluid `key` (density, flow, spin), once it has stepped.
    pub fn read(&self, key: &str) -> Option<&wgpu::Texture> {
        let sim = self.sims.get(key)?.as_ref().ok()?;
        sim.last.map(|_| &sim.grids[READ])
    }

    /// Steps fluid `key` up to time `t` (seconds). `wgsl` is the app's part of its shader. The
    /// error, the first time its shader doesn't compile.
    pub fn step(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        wgsl: &str,
        s: &Step,
        t: f64,
    ) -> Result<(), String> {
        let size = s.size();
        let ring = s.ring().is_some();
        let fresh = !matches!(self.sims.get(key),
            Some(Ok(sim)) if sim.size == size && sim.ring == ring);
        if fresh && !matches!(self.sims.get(key), Some(Err(_))) {
            let made = self.make(device, key, wgsl, size, ring, s.uniforms.len());
            let failed = made.as_ref().err().cloned();
            self.sims.insert(key.to_owned(), made);
            if let Some(e) = failed {
                return Err(e);
            }
        }
        let Some(Ok(sim)) = self.sims.get_mut(key) else {
            return Ok(());
        };
        let dt = 1.0 / f64::from(s.rate.clamp(RATE_MIN, RATE_MAX));
        let (steps, last) = plan(sim.last, t, dt);
        if steps == 0 {
            return Ok(());
        }
        sim.last = Some(last);
        sim.steps += u64::from(steps);

        let mut bytes = vec![0u8; BUFFER_BYTES];
        let n = s.uniforms.len().min(APP_UNIFORMS_MAX);
        bytes[..n].copy_from_slice(&s.uniforms[..n]);
        for (i, v) in s.sim_block(size, dt as f32).iter().enumerate() {
            let at = APP_UNIFORMS_MAX + i * 4;
            bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        queue.write_buffer(&sim.uniforms, 0, &bytes);

        let sampler = if sim.ring { &self.wrap } else { &self.sampler };
        let mut run = Run {
            device,
            layout: &self.layout,
            sampler,
            encoder: device.create_command_encoder(&Default::default()),
        };
        for _ in 0..steps {
            sim.step_once(&mut run);
        }
        run.pass(sim, Pass::Out, D[sim.d], V[sim.v], READ);
        queue.submit([run.encoder.finish()]);
        Ok(())
    }

    fn make(
        &self,
        device: &wgpu::Device,
        key: &str,
        wgsl: &str,
        size: [u32; 2],
        ring: bool,
        app_bytes: usize,
    ) -> Made {
        let code = format!("{HEAD}\n{wgsl}\n{SOLVER}");
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(key),
            source: wgpu::ShaderSource::Wgsl(code.into()),
        });
        let pipelines: Vec<wgpu::RenderPipeline> = PASSES
            .iter()
            .map(|fs| self.pipeline(device, &module, fs))
            .collect();
        if let Some(e) = pollster_block_on(scope.pop()) {
            return Err(format!("fluid {key} didn't compile: {e}"));
        }
        let grids: Vec<wgpu::Texture> = (0..GRIDS).map(|_| grid(device, size)).collect();
        let views = grids
            .iter()
            .map(|g| g.create_view(&Default::default()))
            .collect();
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluid"),
            size: BUFFER_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // A binding's size is a whole number of 16-byte rows.
        let app_bytes = (app_bytes.clamp(16, APP_UNIFORMS_MAX) as u64).div_ceil(16) * 16;
        Ok(Sim {
            size,
            ring,
            views,
            grids,
            pipelines,
            uniforms,
            app_bytes,
            binds: HashMap::new(),
            v: 0,
            d: 0,
            p: 0,
            last: None,
            steps: 0,
        })
    }

    fn pipeline(
        &self,
        device: &wgpu::Device,
        module: &wgpu::ShaderModule,
        fs: &str,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(fs),
            layout: Some(&self.pipeline_layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some("sim_vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: GRID_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        })
    }
}

fn grid(device: &wgpu::Device, size: [u32; 2]) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fluid grid"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: GRID_FORMAT,
        // Copied out too: tests read the grid back.
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// Waits for a future that is ready at once (wgpu's error scopes on native).
fn pollster_block_on<F: std::future::Future>(f: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut f = std::pin::pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = f.as_mut().poll(&mut cx) {
            return out;
        }
        std::thread::yield_now();
    }
}

/// What a frame's passes are recorded with.
struct Run<'a> {
    device: &'a wgpu::Device,
    layout: &'a wgpu::BindGroupLayout,
    sampler: &'a wgpu::Sampler,
    encoder: wgpu::CommandEncoder,
}

impl Sim {
    /// One step: forces, the flow carried, divergence, the pressure solved, the flow made
    /// incompressible, the gas carried.
    fn step_once(&mut self, run: &mut Run) {
        let (v, d) = (self.v, self.d);
        run.pass(self, Pass::Force, V[v], AUX, V[1 - v]);
        run.pass(self, Pass::Advect, V[1 - v], AUX, V[v]);
        run.pass(self, Pass::Div, V[v], P[self.p], AUX);
        for _ in 0..ITERATIONS {
            let p = self.p;
            run.pass(self, Pass::Jacobi, P[p], AUX, P[1 - p]);
            self.p = 1 - p;
        }
        run.pass(self, Pass::Project, V[v], P[self.p], V[1 - v]);
        self.v = 1 - v;
        run.pass(self, Pass::Dye, D[d], V[self.v], D[1 - d]);
        self.d = 1 - d;
    }
}

impl Run<'_> {
    /// Pass `which` from grids `a` and `b` into grid `into`.
    fn pass(&mut self, sim: &mut Sim, which: Pass, a: usize, b: usize, into: usize) {
        let (uniforms, views, app_bytes) = (&sim.uniforms, &sim.views, sim.app_bytes);
        let (device, layout, sampler) = (self.device, self.layout, self.sampler);
        let bind = sim.binds.entry((a, b)).or_insert_with(|| {
            let block = |offset, size| {
                wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: uniforms,
                    offset,
                    size: wgpu::BufferSize::new(size),
                })
            };
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fluid"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: block(0, app_bytes),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: block(APP_UNIFORMS_MAX as u64, SIM_BYTES as u64),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&views[a]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&views[b]),
                    },
                ],
            })
        });
        let mut pass = self.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(PASSES[which as usize]),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &sim.views[into],
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&sim.pipelines[which as usize]);
        pass.set_bind_group(0, &*bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gas_starts_whenever_it_is_first_stepped() {
        // Late in the wallpaper's life the first step was lost to rounding, every frame.
        for i in 0..10_000 {
            let t = 100.0 + f64::from(i) * 0.0137;
            assert_eq!(plan(None, t, 1.0 / 60.0), (1, t), "at {t} s");
            assert_eq!(
                plan(Some(t - 5.0), t, 1.0 / 60.0),
                (1, t),
                "after a gap, at {t} s"
            );
        }
    }

    #[test]
    fn the_gas_steps_at_its_own_rate_and_skips_ahead_after_a_stall() {
        let dt = 0.25;
        assert_eq!(plan(Some(10.0), 10.1, dt), (0, 10.0));
        assert_eq!(plan(Some(10.0), 10.6, dt), (2, 10.5));
        assert_eq!(plan(Some(10.0), 11.9, dt), (MAX_STEPS, 11.9));
        assert_eq!(
            plan(Some(10.0), 9.0, dt),
            (1, 9.0),
            "back in time starts again"
        );
    }
}
