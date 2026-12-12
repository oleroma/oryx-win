//! The liquid on the graphics chip: the goo's liquid as [`super::Fluid`] runs it, from the same
//! input as the liquid on the processor ([`FluidInput`]), drawn into the same maps the look reads
//! (flow, ink, height and glints, as `engine::host` lays them out), so the look's shader takes it
//! unchanged.
//!
//! What the step's input says (the shape, its walls, what pushes the liquid) is worked out on the
//! processor ([`FluidCore::feed`]: cheap, and the same as the processor's liquid) and handed to the
//! card cell by cell ([`Fluid::feed`]). The flow, its depth, the ink and the surface move on the card.
//! Not here yet: sparkles (the glints map is empty), the shallows under text, and readings for
//! sound.

use super::{Effects, Fluid, Step};
use crate::fluid::{FluidCore, FluidInput};
use crate::tune::{self, K};

const KEY: &str = "liquid";
/// The liquid's part of the fluid's shader.
const SOURCE: &str = include_str!("liquid.wgsl");
/// Its ink, surface and maps.
const MAPS: &str = include_str!("maps.wgsl");
/// The gas the fluid carries fades at once and is topped up to one unit a step: it reads the
/// liquid's depth.
const TOP_UP: f32 = 1e4;
const GROUP: u32 = 8;
const MAPS_BYTES: u64 = 6 * 16;

const DYE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const HEIGHT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const MAP_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The liquid, its card's parts and what it was last stepped with.
pub struct Liquid {
    fluid: Fluid,
    feeder: FluidCore,
    passes: Passes,
    grids: Option<Grids>,
    /// Seconds of steps so far.
    t: f64,
    /// The grid's reach each way (radii) and its open cells across and down: the look's `grid`.
    grid: [f32; 4],
    /// The liquid's own colour the ink last started from.
    base: Option<i32>,
    /// Counts the maps made anew, so a user binds them again.
    made: u64,
    error: Option<String>,
}

/// The ink's, surface's and maps' passes.
struct Passes {
    step_layout: wgpu::BindGroupLayout,
    maps_layout: wgpu::BindGroupLayout,
    step: wgpu::ComputePipeline,
    maps: wgpu::ComputePipeline,
    uniforms: wgpu::Buffer,
    /// The glints map: nothing yet.
    glints: wgpu::Texture,
}

/// The ink and surface (each twice: the last step's and this one's) and the maps, one cell a texel.
struct Grids {
    size: [u32; 2],
    dye: [wgpu::Texture; 2],
    height: [wgpu::Texture; 2],
    /// Flow, ink, height.
    maps: [wgpu::Texture; 3],
    /// Which of each pair the last step left.
    now: usize,
}

fn texture(
    device: &wgpu::Device,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("liquid"),
        size: wgpu::Extent3d {
            width: size[0].max(1),
            height: size[1].max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

fn read_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn write_entry(binding: u32, format: wgpu::TextureFormat) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format,
            view_dimension: wgpu::TextureViewDimension::D2,
        },
        count: None,
    }
}

impl Passes {
    fn new(device: &wgpu::Device) -> Passes {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("liquid maps"),
            source: wgpu::ShaderSource::Wgsl(MAPS.into()),
        });
        let uniform = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let reads = [
            uniform,
            read_entry(1),
            read_entry(2),
            read_entry(3),
            read_entry(4),
        ];
        let layout = |label, writes: &[wgpu::BindGroupLayoutEntry]| {
            let entries: Vec<_> = reads.iter().chain(writes).cloned().collect();
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &entries,
            })
        };
        let step_layout = layout(
            "liquid step",
            &[write_entry(5, DYE_FORMAT), write_entry(6, HEIGHT_FORMAT)],
        );
        let maps_layout = layout(
            "liquid maps",
            &[
                write_entry(7, MAP_FORMAT),
                write_entry(8, MAP_FORMAT),
                write_entry(9, MAP_FORMAT),
            ],
        );
        let pipeline = |bgl: &wgpu::BindGroupLayout, entry: &str| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("liquid"),
                bind_group_layouts: &[Some(bgl)],
                immediate_size: 0,
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&layout),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Passes {
            step: pipeline(&step_layout, "cs_step"),
            maps: pipeline(&maps_layout, "cs_maps"),
            step_layout,
            maps_layout,
            uniforms: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("liquid maps"),
                size: MAPS_BYTES,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            glints: texture(
                device,
                [1, 1],
                MAP_FORMAT,
                wgpu::TextureUsages::TEXTURE_BINDING,
            ),
        }
    }
}

impl Grids {
    fn new(device: &wgpu::Device, size: [u32; 2]) -> Grids {
        let grid = wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING;
        let map = grid | wgpu::TextureUsages::COPY_SRC;
        Grids {
            size,
            dye: [0, 1].map(|_| texture(device, size, DYE_FORMAT, grid)),
            height: [0, 1].map(|_| texture(device, size, HEIGHT_FORMAT, grid)),
            maps: [0, 1, 2].map(|_| texture(device, size, MAP_FORMAT, map)),
            now: 0,
        }
    }
}

/// The step's settings for the fluid from the liquid's look, as the processor's liquid has them.
fn effects(i: &FluidInput) -> Effects {
    let m = i.look.motion;
    let turb = m.turbulence.max(0.0);
    Effects {
        share: (tune::get(K::SWIRL_SHARE) + FluidCore::SWIRL_MORE * turb)
            .min(FluidCore::SWIRL_MOST),
        squeeze: i.look.compress.clamp(0.0, 1.0),
        grip: tune::get(K::WALL_GRIP) * (1.0 - tune::get(K::WALL_SLIP) * m.slosh.clamp(0.0, 1.0)),
        ..Effects::default()
    }
}

impl Liquid {
    pub fn new(device: &wgpu::Device) -> Liquid {
        Liquid {
            fluid: Fluid::new(device),
            feeder: FluidCore::new(),
            passes: Passes::new(device),
            grids: None,
            t: 0.0,
            grid: [FluidCore::MIN_R, FluidCore::MIN_R, 1.0, 1.0],
            base: None,
            made: 0,
            error: None,
        }
    }

    /// One step of `i`'s length (`i.dt`), its maps drawn. The error, the first time a shader
    /// doesn't compile.
    pub fn step(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        i: &FluidInput,
    ) -> Result<(), String> {
        let feed = self.feeder.feed(i);
        let (cols, rows, h) = (feed.cols, feed.rows, feed.h);
        let (rx, ry, dt, fresh) = (feed.rx, feed.ry, feed.dt, feed.fresh);
        let mut cells = Vec::with_capacity(cols * rows * 4);
        for k in 0..cols * rows {
            let wall = if feed.solid[k] { 1.0 } else { 0.0 };
            cells.extend([wall, feed.push_u[k], feed.push_v[k], 0.0]);
        }
        let size = [cols as u32, rows as u32];
        self.fluid.feed(KEY, size, cells);
        self.grid = [rx, ry, (cols - 2) as f32, (rows - 2) as f32];
        let m = i.look.motion;
        let step = Step {
            uniforms: vec![0; 16],
            rect: [-(rx + h), -(ry + h), cols as f32 * h, rows as f32 * h],
            ring: None,
            cells: size[0],
            swirl: tune::get(K::SWIRL_KEEP) + m.turbulence.max(0.0) * 2.5,
            fade: TOP_UP,
            drag: m.calm_rate(0.0),
            body: None,
        };
        self.t += f64::from(dt);
        let stepped = self
            .fluid
            .step_with(device, queue, KEY, SOURCE, &step, &effects(i), self.t);
        if let Err(e) = stepped {
            self.error = Some(e.clone());
            return Err(e);
        }
        let again = fresh || self.base != Some(i.base_color);
        self.base = Some(i.base_color);
        self.draw(device, queue, i, size, h, dt, again);
        Ok(())
    }

    /// The ink and surface stepped and the maps drawn, on a grid `size` cells of `h` radii.
    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        i: &FluidInput,
        size: [u32; 2],
        h: f32,
        dt: f32,
        mut fresh: bool,
    ) {
        if self.grids.as_ref().is_none_or(|g| g.size != size) {
            self.grids = Some(Grids::new(device, size));
            self.made += 1;
            fresh = true;
        }
        let (Some(read), Some(fed), Some(g)) = (
            self.fluid.read(KEY),
            self.fluid.fed(KEY),
            self.grids.as_mut(),
        ) else {
            return;
        };
        queue.write_buffer(&self.passes.uniforms, 0, &uniforms(i, size, h, dt, fresh));
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let (was, now) = (g.now, 1 - g.now);
        let bind = |layout, views: &[(u32, wgpu::TextureView)]| {
            let mut entries = vec![wgpu::BindGroupEntry {
                binding: 0,
                resource: self.passes.uniforms.as_entire_binding(),
            }];
            entries.extend(views.iter().map(|(b, v)| wgpu::BindGroupEntry {
                binding: *b,
                resource: wgpu::BindingResource::TextureView(v),
            }));
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("liquid"),
                layout,
                entries: &entries,
            })
        };
        let step = bind(
            &self.passes.step_layout,
            &[
                (1, view(read)),
                (2, view(fed)),
                (3, view(&g.dye[was])),
                (4, view(&g.height[was])),
                (5, view(&g.dye[now])),
                (6, view(&g.height[now])),
            ],
        );
        let maps = bind(
            &self.passes.maps_layout,
            &[
                (1, view(read)),
                (2, view(fed)),
                (3, view(&g.dye[now])),
                (4, view(&g.height[now])),
                (7, view(&g.maps[0])),
                (8, view(&g.maps[1])),
                (9, view(&g.maps[2])),
            ],
        );
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("liquid"),
                timestamp_writes: None,
            });
            let groups = [size[0].div_ceil(GROUP), size[1].div_ceil(GROUP)];
            for (pipeline, group) in [(&self.passes.step, &step), (&self.passes.maps, &maps)] {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, group, &[]);
                pass.dispatch_workgroups(groups[0], groups[1], 1);
            }
        }
        queue.submit([encoder.finish()]);
        g.now = now;
    }

    /// The maps the look reads, as `engine::host` lays them out: flow, ink (premultiplied),
    /// height and glints. `None` until the first step.
    pub fn maps(&self) -> Option<[&wgpu::Texture; 4]> {
        let g = self.grids.as_ref()?;
        Some([&g.maps[0], &g.maps[1], &g.maps[2], &self.passes.glints])
    }

    /// Counts the maps made anew (a new grid size): bind them again when it changes.
    pub fn made(&self) -> u64 {
        self.made
    }

    /// The grid as the look's `grid` takes it: its reach each way (radii) and its open cells
    /// across and down.
    pub fn grid(&self) -> [f32; 4] {
        self.grid
    }

    /// The grid and steps, or why it didn't compile.
    pub fn status(&self) -> String {
        match &self.error {
            Some(e) => e.clone(),
            None => self.fluid.status().replacen("Gas", "Liquid", 1),
        }
    }
}

/// The maps' uniforms (maps.wgsl's `Maps`) for step `i` on a grid `size` cells of `h` radii.
fn uniforms(i: &FluidInput, size: [u32; 2], h: f32, dt: f32, fresh: bool) -> Vec<u8> {
    let f = i.look;
    let mut base = [0f32; 4];
    FluidCore::dye_of(i.base_color, alpha(i.base_color), &mut base);
    let mut pour = base;
    if i.ink_color != 0 {
        FluidCore::dye_of(i.ink_color, f.ink * alpha(i.ink_color), &mut pour);
        for c in 0..4 {
            pour[c] += base[c] * (1.0 - f.ink);
        }
    }
    let blur = tune::get(K::DIFFUSION) * f.ink_diffusion * f.ink_diffusion * dt / (h * h);
    let (rx, ry) = (
        (size[0] as f32 - 2.0) * h / 2.0,
        (size[1] as f32 - 2.0) * h / 2.0,
    );
    let on = |b: bool| if b { 1.0 } else { 0.0 };
    let floats: [f32; 24] = [
        size[0] as f32,
        size[1] as f32,
        h,
        dt,
        i.pour_x,
        i.pour_y,
        FluidCore::POUR_FAST * f.ink_pour * f.ink_pour,
        FluidCore::POUR_R * FluidCore::POUR_R,
        pour[0],
        pour[1],
        pour[2],
        pour[3],
        base[0],
        base[1],
        base[2],
        base[3],
        on(fresh),
        blur,
        f.soft_edges,
        on(f.ink > 0.0),
        rx,
        ry,
        FluidCore::H_REF / h,
        on(f.surface_from_liquid > 0.0),
    ];
    floats.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// A colour's alpha, 0 to 1.
fn alpha(argb: i32) -> f32 {
    (argb as u32 >> 24) as f32 / 255.0
}
