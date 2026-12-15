//! The liquid on the graphics chip: the goo's liquid as [`super::Fluid`] runs it, from the same
//! input as the liquid on the processor ([`FluidInput`]), drawn into the same maps the look reads
//! (flow, ink, height and glints, as `engine::host` lays them out), so the look's shader takes it
//! unchanged.
//!
//! What the step's input says (the shape, its walls, what pushes the liquid) is worked out on the
//! processor ([`FluidCore::feed`]: cheap, and the same as the processor's liquid) and handed to the
//! card cell by cell ([`Fluid::feed`]), with the shallows under the text: the floor rises there
//! ([`Effects::shallow`]), the water runs off it and piles round it, and what's left over it is
//! thin and rubs on the floor. The flow, its depth, the ink and the surface move on the card.
//! Not here yet: sparkles (the glints map is empty), and readings for sound.

use super::{Effects, Fluid, Step};
use crate::blocks::push::shallows::DRAG_RATE;
use crate::fluid::{Bucket, FluidCore, FluidInput};
use crate::material::{Layer, MM_PER_DIP};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

const KEY: &str = "liquid";
/// The liquid's part of the fluid's shader.
const SOURCE: &str = include_str!("liquid.wgsl");
/// Its ink, surface and maps.
const MAPS: &str = include_str!("maps.wgsl");
/// The fluid's gas is how much of the layer is liquid: all of it, everywhere (it fades at once
/// and is poured back to 1 each step). What the picture reads, gas times mass, is then the
/// liquid's depth over its rest depth.
const TOP_UP: f32 = 1e4;
const GROUP: u32 = 8;
const MAPS_BYTES: u64 = 19 * 16;
/// The most liquids that pour (maps.wgsl's fields 0 on): the base liquid in a colour of its own,
/// and each bucket there may be.
const POURED: usize = 1 + FluidInput::BUCKETS;
/// The fields the water's liquids are carried in (maps.wgsl), a layer each of one texture
/// array: each poured liquid's share of the water times the water, and last the water.
const FIELDS: usize = POURED + 1;
const WATER: usize = POURED;
/// The most cells the flow sweeps through a side of a cell in one substep of the ink's carry
/// (maps.wgsl's `through`): a quarter, so a cell gives at most half its water in a substep and its
/// liquids' shares stay within those they came from (at two cells a cell could give all its
/// water, and its shares over the crumb left ran away: Olex's "grainy glitch", 2026-12-14). The
/// room left for the flow to have sped up since it was read (a frame late), and the most
/// substeps a frame.
const SWEPT_STEP: f32 = 0.25;
const CARRY_SPARE: f32 = 1.5;
const MOST_SUBSTEPS: usize = 64;

const DYE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
const HEIGHT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg32Float;
/// How long the water remembers the shear it went through, seconds: about a swirl's own spin
/// across the spots where its shear and a neighbour's cancel, so the stretch the ink shows stays
/// smooth through them, short enough that a stirred liquid settles as it does.
const STIR_MEMORY: f32 = 0.5;
const MAP_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// The most cells the flow may cross in a step: a frame in which the liquid ran faster is
/// stepped in parts. (Olex 2026-12-13: a strong stream "rips into bursts where high velocity
/// areas meet". At 60 frames a second the flow crossed about 25 cells a step there, past what
/// carrying the mass across cells and pushing it back by pressure hold: spots emptied and others
/// heaped a hundred times deep. Crossing 6 or fewer, they stay within the layer.)
const MOST_CELLS_A_STEP: f32 = 4.0;
/// The most parts a frame is stepped in (the cost: each is a whole step).
const MOST_PARTS: usize = 8;
/// The thinnest the water over the text's zone gets, of the rest depth (Text depth 0: next to
/// none, so the water keeps out). (Olex
/// 2026-12-14: the zone is no hard island, "just zone where water never gets too deep, its
/// shallow and it does not allow too much stirring there": thin water rubs hard on its floor,
/// as one over its depth squared and Drag as one over it, so swirls die down over the text.)
const THINNEST: f32 = 0.02;
/// At Text depth 0, how much of a cell the text's zone covers for it to be dry land.
const LAND: f32 = 0.999;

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
    /// Counts the maps made anew, so a user binds them again.
    made: u64,
    error: Option<String>,
    fastest: Fastest,
    /// The text's zone, a cell each: a rounded box round each line, out to the margin, softened.
    zone: Vec<f32>,
    /// Frames the ink has been carried (which way it goes first takes turns).
    carries: u64,
    /// How many liquids poured last step (the fields in use: a new one starts from none).
    pouring: usize,
}

/// The fastest the liquid flows (cells a second), read back from the card a frame late: each
/// frame's reading is asked for once the last one has come back.
struct Fastest {
    /// The card's reading, and the copy the processor maps.
    on_card: wgpu::Buffer,
    back: wgpu::Buffer,
    /// 0: none asked, 1: on its way, 2: back (mapped).
    state: Arc<AtomicU8>,
    /// The last reading.
    cells_a_second: f32,
}

impl Fastest {
    fn new(device: &wgpu::Device) -> Fastest {
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("liquid fastest"),
                size: 4,
                usage,
                mapped_at_creation: false,
            })
        };
        Fastest {
            on_card: buffer(
                wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_SRC
                    | wgpu::BufferUsages::COPY_DST,
            ),
            back: buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST),
            state: Arc::new(AtomicU8::new(0)),
            cells_a_second: 0.0,
        }
    }

    /// The last reading, taking in one that has come back.
    fn read(&mut self) -> f32 {
        if self.state.load(Ordering::Acquire) == 2 {
            let v = match self.back.slice(..).get_mapped_range() {
                Ok(bytes) => f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
                Err(_) => 0.0,
            };
            self.back.unmap();
            self.cells_a_second = if v.is_finite() { v } else { 0.0 };
            self.state.store(0, Ordering::Release);
        }
        self.cells_a_second
    }

    /// The reading taken on the card into `encoder`, from the flow and walls `views` (the
    /// fluid's read and fed grids) of a grid `size` cells.
    fn record(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        passes: &Passes,
        views: [&wgpu::TextureView; 2],
        size: [u32; 2],
    ) {
        self.state.store(1, Ordering::Release);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("liquid fastest"),
            layout: &passes.fastest_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: passes.uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(views[0]),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(views[1]),
                },
                wgpu::BindGroupEntry {
                    binding: 11,
                    resource: self.on_card.as_entire_binding(),
                },
            ],
        });
        encoder.clear_buffer(&self.on_card, 0, None);
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("liquid fastest"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&passes.fastest);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(size[0].div_ceil(GROUP), size[1].div_ceil(GROUP), 1);
        }
        encoder.copy_buffer_to_buffer(&self.on_card, 0, &self.back, 0, 4);
    }

    /// Asks for this frame's reading once it is on its way to the card (after `queue.submit`).
    fn ask(&self) {
        let state = self.state.clone();
        self.back
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| {
                state.store(if r.is_ok() { 2 } else { 0 }, Ordering::Release);
            });
    }
}

/// The ink's, surface's and maps' passes.
struct Passes {
    step_layout: wgpu::BindGroupLayout,
    ink_layout: wgpu::BindGroupLayout,
    maps_layout: wgpu::BindGroupLayout,
    fastest_layout: wgpu::BindGroupLayout,
    step: wgpu::ComputePipeline,
    ink: wgpu::ComputePipeline,
    maps: wgpu::ComputePipeline,
    fastest: wgpu::ComputePipeline,
    /// The maps' uniforms (every pass's).
    uniforms: wgpu::Buffer,
    /// The glints map: nothing yet.
    glints: wgpu::Texture,
}

/// The water's liquids' fields and the surface (each twice: the last step's and this one's; each
/// field's third, carried forward before it's corrected) and the maps, one
/// cell a texel.
struct Grids {
    size: [u32; 2],
    dye: [wgpu::Texture; 3],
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

/// Where cs_maps reads every field (maps.wgsl's t_f), and where the carry reads those it
/// carries from (t_src).
const EVERY_FIELD: u32 = 20;
const SOURCE_FIELDS: u32 = 21;

/// Every field, as cs_maps reads them (maps.wgsl's t_f).
fn every_entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        },
        ..read_entry(EVERY_FIELD)
    }
}

/// A texture array `size` cells of `layers` layers, for the fields.
fn layered(
    device: &wgpu::Device,
    size: [u32; 2],
    layers: u32,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("liquid fields"),
        size: wgpu::Extent3d {
            width: size[0].max(1),
            height: size[1].max(1),
            depth_or_array_layers: layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DYE_FORMAT,
        usage,
        view_formats: &[],
    })
}

/// Layer `k` of texture array `t`, as one texture.
fn layer(t: &wgpu::Texture, k: usize) -> wgpu::TextureView {
    t.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2),
        base_array_layer: k as u32,
        array_layer_count: Some(1),
        ..Default::default()
    })
}

/// All of texture array `t`.
fn layers(t: &wgpu::Texture) -> wgpu::TextureView {
    t.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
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

fn uniform_entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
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

/// A texture array a pass writes every layer of, at `binding`.
fn write_array_entry(binding: u32, format: wgpu::TextureFormat) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format,
            view_dimension: wgpu::TextureViewDimension::D2Array,
        },
        ..write_entry(binding, format)
    }
}

impl Passes {
    fn new(device: &wgpu::Device) -> Passes {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("liquid maps"),
            source: wgpu::ShaderSource::Wgsl(MAPS.into()),
        });
        let reads = [uniform_entry(), read_entry(1), read_entry(2)]
            .into_iter()
            .chain([3, 4].map(read_entry));
        let layout = |label, writes: &[wgpu::BindGroupLayoutEntry]| {
            let entries: Vec<_> = reads.clone().chain(writes.iter().cloned()).collect();
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &entries,
            })
        };
        let every = every_entry();
        let source = wgpu::BindGroupLayoutEntry {
            binding: SOURCE_FIELDS,
            ..every
        };
        let step_layout = layout(
            "liquid step",
            &[
                source,
                write_array_entry(5, DYE_FORMAT),
                write_entry(6, HEIGHT_FORMAT),
            ],
        );
        let ink_layout = layout("liquid ink", &[source, write_array_entry(5, DYE_FORMAT)]);
        let maps_layout = layout(
            "liquid maps",
            &[
                every,
                write_entry(7, MAP_FORMAT),
                write_entry(8, MAP_FORMAT),
                write_entry(9, MAP_FORMAT),
            ],
        );
        let fastest_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("liquid fastest"),
            entries: &[
                uniform_entry(),
                read_entry(1),
                read_entry(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 11,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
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
            ink: pipeline(&ink_layout, "cs_ink"),
            ink_layout,
            maps: pipeline(&maps_layout, "cs_maps"),
            fastest: pipeline(&fastest_layout, "cs_fastest"),
            fastest_layout,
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
            dye: [0, 1, 2].map(|_| {
                layered(
                    device,
                    size,
                    FIELDS as u32,
                    grid | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
                )
            }),
            height: [0, 1].map(|_| texture(device, size, HEIGHT_FORMAT, grid)),
            maps: [0, 1, 2].map(|_| texture(device, size, MAP_FORMAT, map)),
            now: 0,
        }
    }
}

/// The step's settings for the fluid from the layer it is (real units), on a grid whose design
/// unit is `mm` millimetres, of cells `h` design units: its waves, viscosity, flow index, depth
/// and its own 3D eddies (turbulence and their backscatter, swirls as wide as it is deep).
fn effects(layer: &Layer, mm: f32, h: f32) -> Effects {
    Effects {
        share: 1.0,
        wave: layer.wave() / mm,
        viscosity: layer.nu.max(0.0) / (mm * mm),
        flow_index: layer.flow_index,
        depth: layer.depth / mm,
        shear_time: Layer::SHEAR_TIME,
        turbulence: layer.eddy_mix() / mm,
        backscatter: layer.backscatter,
        backscatter_size: (layer.depth / mm / h.max(1e-6)).max(3.0),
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
            made: 0,
            error: None,
            fastest: Fastest::new(device),
            zone: Vec::new(),
            carries: 0,
            pouring: 0,
        }
    }

    /// One step of `i`'s length (`i.dt`) of a liquid layer `layer` (real units), its maps drawn.
    /// The error, the first time a shader doesn't compile.
    pub fn step(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        i: &FluidInput,
        layer: &Layer,
    ) -> Result<(), String> {
        // One design unit (a ripple) is `i.r` px on the screen.
        let mm = i.r.max(1e-3) * MM_PER_DIP;
        let feed = self.feeder.feed(i);
        let (cols, rows, h) = (feed.cols, feed.rows, feed.h);
        let (rx, ry, dt, fresh) = (feed.rx, feed.ry, feed.dt, feed.fresh);
        // How far the floor rises under the text (of the rest depth), and the text's zone: a box
        // round each line of it and its margin round them (lines near each other merge into one
        // zone), softened at the edge.
        let shallow = if feed.cover.is_some() {
            1.0 - i.shallow.clamp(THINNEST, 1.0)
        } else {
            0.0
        };
        text_zone(
            &mut self.zone,
            feed.cover,
            feed.solid,
            i,
            (cols, rows),
            (rx, ry, h),
        );
        let zone = &self.zone;
        // Each cell: whether it's a wall, what pushes it, and how much of it the text's zone
        // covers. At Text depth 0 the zone's floor stands at the water's surface: no layer, so
        // nothing flows across it, dry land the liquid goes round (Olex 2026-12-15: "if that spot
        // is 0 depth, how liquid pass there?"); its soft rim is a beach.
        let cover = |k: usize| zone.get(k).copied().unwrap_or(0.0);
        let dry = feed.cover.is_some() && i.shallow <= 0.0;
        let wall = |k: usize| {
            if feed.solid[k] || (dry && cover(k) >= LAND) {
                1.0
            } else {
                0.0
            }
        };
        let mut cells = Vec::with_capacity(cols * rows * 4);
        for k in 0..cols * rows {
            cells.extend([wall(k), feed.push_u[k], feed.push_v[k], cover(k)]);
        }
        let size = [cols as u32, rows as u32];
        self.fluid.feed(KEY, size, cells);
        self.grid = [rx, ry, (cols - 2) as f32, (rows - 2) as f32];
        let step = Step {
            uniforms: [TOP_UP, 0.0, 0.0, 0.0]
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect(),
            rect: [-(rx + h), -(ry + h), cols as f32 * h, rows as f32 * h],
            ring: None,
            cells: size[0],
            swirl: 0.0,
            fade: TOP_UP,
            drag: layer.drag(),
            body: None,
        };
        // In parts, if the flow ran fast enough last frame to cross more than
        // MOST_CELLS_A_STEP cells: the pushes go in with the first.
        let crossed = self.fastest.read() * dt / MOST_CELLS_A_STEP;
        let parts = (crossed.ceil() as usize).clamp(1, MOST_PARTS);
        for k in 0..parts {
            if k > 0 {
                let still = (0..cols * rows)
                    .flat_map(|k| [wall(k), 0.0, 0.0, cover(k)])
                    .collect();
                self.fluid.feed(KEY, size, still);
            }
            self.t += f64::from(dt) / parts as f64;
            let stepped = self.fluid.step_with(
                device,
                queue,
                KEY,
                SOURCE,
                &step,
                &Effects {
                    shallow,
                    shallow_drag: DRAG_RATE * i.shallow_drag.clamp(0.0, 1.0),
                    ..effects(layer, mm, h)
                },
                self.t,
            );
            if let Err(e) = stepped {
                self.error = Some(e.clone());
                return Err(e);
            }
        }
        self.draw(
            device,
            queue,
            i,
            size,
            h,
            layer.depth / mm,
            shallow,
            dt,
            fresh,
        );
        Ok(())
    }

    /// The ink and surface stepped and the maps drawn, on a grid `size` cells of `h` radii, of a
    /// layer `depth` radii deep at rest, its floor risen `shallow` of that under the text.
    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        i: &FluidInput,
        size: [u32; 2],
        h: f32,
        depth: f32,
        shallow: f32,
        dt: f32,
        mut fresh: bool,
    ) {
        if self.grids.as_ref().is_none_or(|g| g.size != size) {
            let g = Grids::new(device, size);
            self.grids = Some(g);
            self.made += 1;
            fresh = true;
        }
        // The liquids that pour: the base liquid and each bucket there is. A bucket taken away
        // takes its liquid out of the water (it's the base liquid again), and those after it move
        // down a field; a new one starts from none.
        let pouring = 1 + i.bucket_count.min(FluidInput::BUCKETS);
        let gone = i.removed.filter(|&k| k >= 1 && k < self.pouring && !fresh);
        let (Some(read), Some(fed), Some(g)) = (
            self.fluid.read(KEY),
            self.fluid.fed(KEY),
            self.grids.as_mut(),
        ) else {
            return;
        };
        if let Some(k) = gone {
            remove(device, queue, g, k, self.pouring);
        }
        // The ink carried in substeps, each sweeping at most SWEPT_STEP cells through a side (the
        // fastest flow read a frame late, so with room to spare).
        let sweeps = self.fastest.read() * dt * CARRY_SPARE / SWEPT_STEP;
        let substeps = (sweeps.ceil() as usize).clamp(1, MOST_SUBSTEPS);
        self.carries += 1;
        let k = Fields {
            pouring,
            fresh,
            fresh_from: self.pouring,
            substeps,
            down_first: self.carries % 2 == 1,
        };
        queue.write_buffer(
            &self.passes.uniforms,
            0,
            &uniforms(i, size, h, dt, depth, shallow, k),
        );
        self.pouring = pouring;
        let now = 1 - g.now;
        let (steps, at) = record(device, &self.passes, g, [read, fed], substeps);
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let groups = [size[0].div_ceil(GROUP), size[1].div_ceil(GROUP)];
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("liquid"),
                timestamp_writes: None,
            });
            for (pipeline, group) in &steps {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, group, &[]);
                pass.dispatch_workgroups(groups[0], groups[1], 1);
            }
        }
        drop(steps);
        // The fields this step left are where the last substep carried them.
        if at != now {
            g.dye.swap(now, at);
        }
        // The fastest it flows, read back for the next frame's parts (one reading at a time).
        let asking = self.fastest.state.load(Ordering::Acquire) == 0;
        if asking {
            self.fastest.record(
                device,
                &mut encoder,
                &self.passes,
                [&view(read), &view(fed)],
                size,
            );
        }
        queue.submit([encoder.finish()]);
        if asking {
            self.fastest.ask();
        }
        g.now = now;
    }

    /// The maps the look reads, as `engine::host` lays them out: flow, ink (premultiplied),
    /// height and glints. `None` until the first step.
    pub fn maps(&self) -> Option<[&wgpu::Texture; 4]> {
        let g = self.grids.as_ref()?;
        Some([&g.maps[0], &g.maps[1], &g.maps[2], &self.passes.glints])
    }

    /// The mass each cell holds past its rest, ρ − 1: the liquid's depth over its rest depth,
    /// less 1 (see [`Fluid::mass`]). `None` until the first step.
    pub fn mass(&self) -> Option<&wgpu::Texture> {
        self.fluid.mass(KEY)
    }

    /// The liquids each cell holds, a layer each (Rgba32Float): the base liquid and the
    /// buckets as their amount (rgb premultiplied, alpha the amount), the last layer the
    /// water's amount. `None` until the first step.
    pub fn fields(&self) -> Option<&wgpu::Texture> {
        let g = self.grids.as_ref()?;
        Some(&g.dye[g.now])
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

    /// One of its cells, radii (the step's `FluidInput::r` each): what the grid in use is, the
    /// cost limit counted.
    pub fn cell(&self) -> f32 {
        2.0 * self.grid[0] / self.grid[2].max(1.0)
    }

    /// The grid and steps, or why it didn't compile.
    pub fn status(&self) -> String {
        match &self.error {
            Some(e) => e.clone(),
            None => self.fluid.status().replacen("Gas", "Liquid", 1),
        }
    }
}

/// Each pass of a step of the maps, and the bind group it runs with: on grids `g`, the fluid's
/// flow and walls `fluid`, the ink carried in `substeps`. And which of each field's textures the
/// step leaves its fields in.
fn record<'a>(
    device: &wgpu::Device,
    passes: &'a Passes,
    g: &Grids,
    fluid: [&wgpu::Texture; 2],
    substeps: usize,
) -> (Vec<(&'a wgpu::ComputePipeline, wgpu::BindGroup)>, usize) {
    let [read, fed] = fluid;
    let view = |t: &wgpu::Texture| t.create_view(&Default::default());
    let (was, now) = (g.now, 1 - g.now);
    let bind = |layout, views: &[(u32, wgpu::TextureView)]| {
        bind_group(device, layout, &passes.uniforms, views)
    };
    // Every field carried a substep along one way into the spare (which also steps the surface,
    // the same each substep), then along the other back, spread, faded and poured: from the last
    // step's fields into this one's, then to and fro between them. Each pass carries every field
    // (a pass a field made Goo lab lag), and the substeps take turns between two ways round.
    let ways: Vec<_> = [(was, now), (now, was)]
        .into_iter()
        .map(|(from, into)| {
            let step = bind(
                &passes.step_layout,
                &[
                    (1, view(read)),
                    (2, view(fed)),
                    (3, layer(&g.dye[from], 0)),
                    (4, view(&g.height[was])),
                    (SOURCE_FIELDS, layers(&g.dye[from])),
                    (5, layers(&g.dye[2])),
                    (6, view(&g.height[now])),
                ],
            );
            let ink = bind(
                &passes.ink_layout,
                &[
                    (1, view(read)),
                    (2, view(fed)),
                    (3, layer(&g.dye[from], 0)),
                    (4, view(&g.height[was])),
                    (SOURCE_FIELDS, layers(&g.dye[2])),
                    (5, layers(&g.dye[into])),
                ],
            );
            (step, ink)
        })
        .collect();
    let mut steps = Vec::new();
    for n in 0..substeps {
        let (step, ink) = &ways[n % 2];
        steps.push((&passes.step, step.clone()));
        steps.push((&passes.ink, ink.clone()));
    }
    let from = if substeps % 2 == 1 { now } else { was };
    // The maps, from every field where the carry left them, and the fluid and surface.
    let at = from;
    let mut views = vec![
        (1, view(read)),
        (2, view(fed)),
        (3, layer(&g.dye[at], 0)),
        (4, view(&g.height[now])),
        (EVERY_FIELD, layers(&g.dye[at])),
    ];
    views.extend([
        (7, view(&g.maps[0])),
        (8, view(&g.maps[1])),
        (9, view(&g.maps[2])),
    ]);
    steps.push((&passes.maps, bind(&passes.maps_layout, &views)));
    (steps, at)
}

/// A bind group of `layout`: uniforms `buffer` at 0, and `views` each at its binding.
fn bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
    views: &[(u32, wgpu::TextureView)],
) -> wgpu::BindGroup {
    let mut entries = vec![wgpu::BindGroupEntry {
        binding: 0,
        resource: buffer.as_entire_binding(),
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
}

/// How the maps' passes carry the fields this step: how many liquids pour (the fields 0 to
/// that less 1 in use), whether every field starts afresh (a new grid: all base liquid), from
/// which field on they start afresh (a new bucket's), in how many substeps, and whether down
/// first this frame.
#[derive(Clone, Copy)]
struct Fields {
    pouring: usize,
    fresh: bool,
    fresh_from: usize,
    substeps: usize,
    down_first: bool,
}

/// Bucket `k`'s field taken out of the fields `g` last stepped (of `pouring` liquids), those
/// after it moved down one, by way of the spare.
fn remove(device: &wgpu::Device, queue: &wgpu::Queue, g: &mut Grids, k: usize, pouring: usize) {
    let mut encoder = device.create_command_encoder(&Default::default());
    let copy = |encoder: &mut wgpu::CommandEncoder, from: usize, to: usize| {
        let at = |t, z| wgpu::TexelCopyTextureInfo {
            texture: t,
            mip_level: 0,
            origin: wgpu::Origin3d { x: 0, y: 0, z },
            aspect: wgpu::TextureAspect::All,
        };
        encoder.copy_texture_to_texture(
            at(&g.dye[g.now], from as u32),
            at(&g.dye[2], to as u32),
            wgpu::Extent3d {
                width: g.size[0].max(1),
                height: g.size[1].max(1),
                depth_or_array_layers: 1,
            },
        );
    };
    for f in (0..pouring).chain([WATER]) {
        if f < k || f == WATER {
            copy(&mut encoder, f, f);
        } else if f > k {
            copy(&mut encoder, f, f - 1);
        }
    }
    queue.submit([encoder.finish()]);
    g.dye.swap(g.now, 2);
}

/// The liquid of field `k` (maps.wgsl): 0 the base liquid (poured in a colour of its own), 1 to
/// 4 that bucket.
fn liquid(i: &FluidInput, k: usize) -> &Bucket {
    match k {
        0 => &i.base,
        k => &i.buckets[(k - 1).min(FluidInput::BUCKETS - 1)],
    }
}

/// What the maps read of liquid `b`: its dye, dye times glow.
fn looks(b: &Bucket) -> [f32; 4] {
    let dye = b.dye.clamp(0.0, 1.0);
    [dye, dye * b.glow.max(0.0), 0.0, 0.0]
}

/// The maps' uniforms (maps.wgsl's `Maps`) for step `i` on a grid `size` cells of `h` radii, of
/// a layer `depth` radii deep at rest, its floor risen `shallow` of that under the text, for
/// field `k`.
#[allow(clippy::too_many_arguments)]
fn uniforms(
    i: &FluidInput,
    size: [u32; 2],
    h: f32,
    dt: f32,
    depth: f32,
    shallow: f32,
    k: Fields,
) -> Vec<u8> {
    let f = i.look;
    // A pour brings in as much of its liquid as the colour's alpha says, in place of what was
    // there (in the field `pour_from` says): its share toward that, in its colour, every
    // other's toward none.
    let mut pour = [0f32; 4];
    if i.ink_color != 0 {
        let a = alpha(i.ink_color);
        let c = i.ink_color as u32;
        let ch = |shift: u32| ((c >> shift) & 0xFF) as f32 / 255.0;
        pour = [a * ch(16), a * ch(8), a * ch(0), a];
    }
    let pouring = if i.ink_color != 0 { 1.0 } else { 0.0 };
    // How fast the inks fade, a share a second (0: never).
    let fade = if i.ink_fade > 0.0 {
        1.0 / i.ink_fade
    } else {
        0.0
    };
    let blur = FluidCore::DIFFUSION * f.ink_diffusion * f.ink_diffusion * dt / (h * h);
    let (rx, ry) = (
        (size[0] as f32 - 2.0) * h / 2.0,
        (size[1] as f32 - 2.0) * h / 2.0,
    );
    let on = |b: bool| if b { 1.0 } else { 0.0 };
    let base = &i.base;
    let dye = base.dye.clamp(0.0, 1.0);
    let mut floats: Vec<f32> = vec![
        size[0] as f32,
        size[1] as f32,
        h,
        dt,
        i.pour_x,
        i.pour_y,
        pouring * FluidCore::POUR_FAST * f.ink_pour * f.ink_pour,
        FluidCore::POUR_R * FluidCore::POUR_R,
        pour[0],
        pour[1],
        pour[2],
        pour[3],
        on(k.fresh),
        blur,
        f.soft_edges,
        on(f.ink > 0.0),
        rx,
        ry,
        FluidCore::H_REF / h,
        on(f.surface_from_liquid > 0.0),
        depth,
        STIR_MEMORY,
        shallow,
        fade,
        0.0,
        0.0,
        k.fresh_from as f32,
        i.pour_from.min(POURED - 1) as f32,
        k.pouring as f32,
        k.substeps as f32,
        on(k.down_first),
        0.0,
    ];
    floats.extend(base.colour.map(|v| v.clamp(0.0, 1.0) * dye));
    floats.push(0.0);
    floats.extend(looks(base));
    for j in 0..POURED {
        floats.extend(looks(liquid(i, j)));
    }
    debug_assert_eq!(floats.len() * 4, MAPS_BYTES as usize);
    floats.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// A colour's alpha, 0 to 1.
fn alpha(argb: i32) -> f32 {
    (argb as u32 >> 24) as f32 / 255.0
}

/// A line of text's box on the grid: its first and last covered columns and rows, and how fully
/// its most covered cell is covered.
struct LineBox {
    cols: (usize, usize),
    rows: (usize, usize),
    most: f32,
}

impl LineBox {
    /// Lays the line's zone on `grid` (`cols` × `rows`, keeping the most where zones meet): its
    /// box out to `reach` cells round it, the corners rounded `round` cells (at most the zone's
    /// half), full within `ease` cells of the edge and easing off to none at it.
    fn lay(
        &self,
        grid: &mut [f32],
        cols: usize,
        rows: usize,
        (reach, round, ease): (f32, f32, f32),
    ) {
        let middle = (
            (self.cols.0 + self.cols.1) as f32 / 2.0,
            (self.rows.0 + self.rows.1) as f32 / 2.0,
        );
        let half = (
            (self.cols.1 - self.cols.0) as f32 / 2.0 + 0.5 + reach,
            (self.rows.1 - self.rows.0) as f32 / 2.0 + 0.5 + reach,
        );
        let round = round.min(half.0).min(half.1);
        let span = reach.ceil() as usize + 1;
        let (x0, x1) = (
            self.cols.0.saturating_sub(span),
            (self.cols.1 + span).min(cols - 1),
        );
        let (y0, y1) = (
            self.rows.0.saturating_sub(span),
            (self.rows.1 + span).min(rows - 1),
        );
        for y in y0..=y1 {
            for x in x0..=x1 {
                // How far inside the rounded box's edge the cell is (negative outside).
                let q = (
                    (x as f32 - middle.0).abs() - half.0 + round,
                    (y as f32 - middle.1).abs() - half.1 + round,
                );
                let out = q.0.max(0.0).hypot(q.1.max(0.0)) + q.0.max(q.1).min(0.0) - round;
                let inside = -out;
                let v = if ease > 0.0 {
                    let t = (inside / ease).clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t)
                } else if inside >= 0.0 {
                    1.0
                } else {
                    0.0
                };
                let k = y * cols + x;
                grid[k] = grid[k].max(v * self.most);
            }
        }
    }
}

/// The text's zone on the grid (`cols` × `rows`, cells `h` radii, reaching `rx`, `ry` radii from
/// the middle) from its `cover` there: a box round each line of it and its margin round them
/// (lines near each other merge into one zone), its parts' zones apart
/// ([`crate::fluid::TextPart`]), softened at the edge; none on the shape's walls (`solid`).
fn text_zone(
    zone: &mut Vec<f32>,
    cover: Option<&[f32]>,
    solid: &[bool],
    i: &FluidInput,
    (cols, rows): (usize, usize),
    (rx, ry, h): (f32, f32, f32),
) {
    zone.clear();
    let Some(c) = cover else { return };
    zone.extend_from_slice(c);
    let cell = h.max(1e-6);
    // The parts with zones of their own (an app's icon and its label) are taken out of
    // the cover before the lines are found, each to be laid apart.
    let parts: Vec<(PartZone, f32)> = i
        .floor
        .iter()
        .flat_map(|f| f.parts.iter())
        .filter_map(|p| {
            // Radii from the middle to the grid's cells (a cell's middle at a whole
            // number), as `rect` lays them.
            let at = |x: f32, r: f32| (x + r + cell) / cell - 0.5;
            let (x0, x1) = (at(p.x0, rx), at(p.x1, rx));
            let (y0, y1) = (at(p.y0, ry), at(p.y1, ry));
            let part = PartZone::take(zone, cols, rows, (x0, y0, x1, y1), p.circle)?;
            Some((part, p.margin / cell))
        })
        .collect();
    let boxes = lines(zone, cols, rows);
    // Out to the margin, round its corners (Text › Corner radius), eased across Softness
    // of the margin (0 a hard edge at the margin; 1 easing off all the way from the text to
    // the margin's end).
    let soft = i.shallow_soft.clamp(0.0, 1.0);
    let reach = i.shallow_margin / cell;
    let round = i.shallow_round.max(0.0) / cell;
    zone.fill(0.0);
    for b in &boxes {
        b.lay(zone, cols, rows, (reach, round, soft * reach));
    }
    for (part, reach) in &parts {
        part.lay(zone, cols, rows, (*reach, round, soft * reach));
    }
    for (k, z) in zone.iter_mut().enumerate() {
        if solid[k] {
            *z = 0.0;
        }
    }
}

/// A part of the text with a zone of its own on the grid ([`crate::fluid::TextPart`]): a circle
/// round its box, or a box round what the cover holds in it.
enum PartZone {
    Circle {
        middle: (f32, f32),
        radius: f32,
        most: f32,
    },
    Box(LineBox),
}

impl PartZone {
    /// The part in the box `x0..x1`, `y0..y1` (cells, a cell's middle at a whole number) of
    /// `grid`'s cover, taken out of it; `None` when the cover holds nothing there.
    fn take(
        grid: &mut [f32],
        cols: usize,
        rows: usize,
        (x0, y0, x1, y1): (f32, f32, f32, f32),
        circle: bool,
    ) -> Option<PartZone> {
        let last = |v: f32, n: usize| (v.max(0.0) as usize).min(n - 1);
        let (c0, c1) = (last(x0.round(), cols), last(x1.round(), cols));
        let (r0, r1) = (last(y0.round(), rows), last(y1.round(), rows));
        let (mut lo, mut hi, mut most) = ((cols, rows), (0, 0), 0f32);
        for y in r0..=r1 {
            for x in c0..=c1 {
                let c = &mut grid[y * cols + x];
                if *c > 1e-3 {
                    lo = (lo.0.min(x), lo.1.min(y));
                    hi = (hi.0.max(x), hi.1.max(y));
                    most = most.max(*c);
                }
                *c = 0.0;
            }
        }
        if most <= 0.0 {
            return None;
        }
        Some(if circle {
            PartZone::Circle {
                middle: ((x0 + x1) / 2.0, (y0 + y1) / 2.0),
                radius: (x1 - x0).max(y1 - y0) / 2.0,
                most,
            }
        } else {
            PartZone::Box(LineBox {
                cols: (lo.0, hi.0),
                rows: (lo.1, hi.1),
                most,
            })
        })
    }

    /// Lays the part's zone on `grid` as [`LineBox::lay`] does: out to `reach` cells, a box's
    /// corners rounded `round` cells, eased over `ease` cells.
    fn lay(
        &self,
        grid: &mut [f32],
        cols: usize,
        rows: usize,
        (reach, round, ease): (f32, f32, f32),
    ) {
        match self {
            PartZone::Box(b) => b.lay(grid, cols, rows, (reach, round, ease)),
            PartZone::Circle {
                middle,
                radius,
                most,
            } => {
                let r = radius + reach;
                let span = r.ceil() as i64 + 1;
                let (cx, cy) = (middle.0.round() as i64, middle.1.round() as i64);
                for y in (cy - span).max(0)..=(cy + span).min(rows as i64 - 1) {
                    for x in (cx - span).max(0)..=(cx + span).min(cols as i64 - 1) {
                        let inside = r - (x as f32 - middle.0).hypot(y as f32 - middle.1);
                        let v = if ease > 0.0 {
                            let t = (inside / ease).clamp(0.0, 1.0);
                            t * t * (3.0 - 2.0 * t)
                        } else if inside >= 0.0 {
                            1.0
                        } else {
                            0.0
                        };
                        let k = y as usize * cols + x as usize;
                        grid[k] = grid[k].max(v * most);
                    }
                }
            }
        }
    }
}

/// `grid`'s cover (`cols` × `rows`) made whole lines: each run of rows with any cover is a line,
/// its box from the first covered cell across to the last, covered as fully as the most any of
/// its cells is. (Olex 2026-12-14: "area around each text line, and then next row merges with
/// previous", "we dont need exact outlines of text".)
fn lines(grid: &[f32], cols: usize, rows: usize) -> Vec<LineBox> {
    let mut boxes = Vec::new();
    let mut j = 0;
    while j < rows {
        let row = |j: usize| &grid[j * cols..(j + 1) * cols];
        if row(j).iter().all(|&c| c <= 1e-3) {
            j += 1;
            continue;
        }
        let top = j;
        let (mut lo, mut hi, mut most) = (cols, 0, 0f32);
        while j < rows && row(j).iter().any(|&c| c > 1e-3) {
            for (i, &c) in row(j).iter().enumerate() {
                if c > 1e-3 {
                    (lo, hi, most) = (lo.min(i), hi.max(i), most.max(c));
                }
            }
            j += 1;
        }
        boxes.push(LineBox {
            cols: (lo, hi),
            rows: (top, j - 1),
            most,
        });
    }
    boxes
}
