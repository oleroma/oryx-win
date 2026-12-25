//! The liquid on the graphics chip: the goo's liquid as [`super::Fluid`] runs it, from the same
//! input as the liquid on the processor ([`FluidInput`]), drawn into the same maps the look reads
//! (flow, ink, height and glints, as `engine::host` lays them out), so the look's shader takes it
//! unchanged.
//!
//! What the step's input says (the shape, its walls, what pushes the liquid) is worked out on the
//! processor ([`FluidCore::feed`]: cheap, and the same as the processor's liquid) and handed to the
//! card cell by cell ([`Fluid::feed`]), with the shallows under the text: the floor rises there
//! ([`Effects::shallow`]), the water over it thinner, passing only as much as its depth, and what's over it is
//! thin and rubs on the floor. The flow, its depth, the ink and the surface move on the card.
//! Its sparkles and the readings an app's sound and push follow are worked out on the card
//! too ([`super::sparkles`]): only those few numbers come back.

use super::regrid::{Carried, Move, Place, Regrid};
use super::rest::{Asked, Rest};
use super::{Effects, Fluid, Step};
use crate::fluid::{Bucket, Feed, FluidCore, FluidInput, FluidOutput};
use crate::material::{Layer, MM_PER_DIP};
use std::collections::HashMap;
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
/// The most of a cell the flow takes out of it in one substep of the ink's carry (maps.wgsl's
/// `taken`), so its liquids' shares stay within those they came from (at two cells a cell could
/// give all its water, and its shares over the crumb left ran away: Olex's "grainy glitch",
/// 2026-12-14). Well under a whole cell: the flow may have sped up since it was read (a frame
/// late), and the water levels out and the inks spread out of the cell besides. (A quarter, of the
/// flow's full speed and half as much again, until 2026-12-23: 2.4 times the substeps for the same
/// picture within a hundredth.) And the most substeps a frame.
const TAKEN_STEP: f32 = 0.35;
const MOST_SUBSTEPS: usize = 64;
/// How much the ink's water levels out, of the difference across a side, for each cell the flow
/// goes; the least of it a step (a still liquid's), and the most a substep (past it, with what the
/// flow takes, a cell would give more than it holds).
const LEVEL_A_CELL: f32 = 0.6;
const LEVEL_LEAST: f32 = 0.1;
const LEVEL_MOST: f32 = 0.25;
/// How many times over its fade's time what was poured is gone, its share under what a map's
/// eighth bit holds.
const FADED: f32 = 7.0;
/// The most the inks spread across a side in one substep, cells² (about a quarter: past it a cell
/// would pass on more than it holds of a liquid).
const SPREAD_STEP: f32 = 0.24;

const DYE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
const WATER_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const SIDES_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg32Float;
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
/// How many times faster than it was last read the flow is reckoned to run at most.
const FASTER: f32 = 1.5;
/// The most parts a frame is stepped in (the cost: each is a whole step).
const MOST_PARTS: usize = 8;
/// The liquid, its card's parts and what it was last stepped with.
pub struct Liquid {
    fluid: Fluid,
    feeder: FluidCore,
    passes: Passes,
    grids: Option<Grids>,
    /// What carries the liquid from one grid onto the next, and where the last step's lay.
    regrid: Regrid,
    placed: Option<Place>,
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
    /// Seconds since anything poured into the water, while anything poured is in it: with none
    /// there is no ink to carry.
    inked: Option<f32>,
    /// How many liquids poured last step (the fields in use: a new one starts from none).
    pouring: usize,
    /// Px a dp of the app's input ([`Liquid::set_px_per_dp`]).
    px_per_dp: f32,
    /// The maps' bind groups, kept from frame to frame.
    binds: Binds,
    /// Its sparkles and readings, and their glints map's cells across and down and a cell's
    /// size (radii).
    sparkles: super::sparkles::Sparkles,
    glint_grid: [f32; 3],
    /// Whether it lies still, with nothing new asked of it: then it takes no steps.
    rest: Rest,
    rests: bool,
    /// Each step's last commands are left for the app to add its own to ([`Liquid::held`]) and
    /// submit ([`Liquid::submit_held`]), and whether that step asks for its fastest flow.
    hold: bool,
    held: Option<(wgpu::CommandEncoder, bool)>,
}

/// The fastest the liquid flows and the most of a cell it takes out of it one way (both cells a
/// second), read back from the card a frame late: each frame's reading is asked for once the last
/// one has come back.
struct Fastest {
    /// The card's reading, and the copy the processor maps.
    on_card: wgpu::Buffer,
    back: wgpu::Buffer,
    /// 0: none asked, 1: on its way, 2: back (mapped).
    state: Arc<AtomicU8>,
    /// The last reading.
    last: Speeds,
}

/// What [`Fastest`] reads (maps.wgsl's cs_fastest), cells a second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Speeds {
    /// The fastest flow.
    flow: f32,
    /// The most of a cell the flow takes out of it through its two sides one way.
    taken: f32,
}

const SPEEDS_BYTES: u64 = 8;

impl Fastest {
    fn new(device: &wgpu::Device) -> Fastest {
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("liquid fastest"),
                size: SPEEDS_BYTES,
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
            last: Speeds::default(),
        }
    }

    /// The last reading, taking in one that has come back.
    fn read(&mut self) -> Speeds {
        if self.state.load(Ordering::Acquire) == 2 {
            self.last = match self.back.slice(..).get_mapped_range() {
                Ok(bytes) => {
                    let at = |k: usize| {
                        let v = f32::from_le_bytes(std::array::from_fn(|b| bytes[4 * k + b]));
                        if v.is_finite() {
                            v
                        } else {
                            0.0
                        }
                    };
                    Speeds {
                        flow: at(0),
                        taken: at(1),
                    }
                }
                Err(_) => Speeds::default(),
            };
            self.back.unmap();
            self.state.store(0, Ordering::Release);
        }
        self.last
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
        encoder.copy_buffer_to_buffer(&self.on_card, 0, &self.back, 0, SPEEDS_BYTES);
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
    surface_layout: wgpu::BindGroupLayout,
    carry_layout: wgpu::BindGroupLayout,
    maps_layout: wgpu::BindGroupLayout,
    fastest_layout: wgpu::BindGroupLayout,
    surface: wgpu::ComputePipeline,
    step: wgpu::ComputePipeline,
    ink: wgpu::ComputePipeline,
    maps: wgpu::ComputePipeline,
    fastest: wgpu::ComputePipeline,
    /// The maps' uniforms (every pass's).
    uniforms: wgpu::Buffer,
}

/// The water's liquids' fields, a layer each (maps.wgsl), the water, and the surface (each twice:
/// the last step's and this one's; the fields' and the water's third, carried one way before they
/// are carried the other), what passes each cell's sides (`t_sides`), and the maps, one cell a
/// texel.
#[derive(Clone)]
struct Grids {
    size: [u32; 2],
    dye: [wgpu::Texture; 3],
    water: [wgpu::Texture; 3],
    sides: wgpu::Texture,
    height: [wgpu::Texture; 2],
    /// Flow, ink, height.
    maps: [wgpu::Texture; 3],
    /// Which of each pair the last step left.
    now: usize,
}

pub(super) fn texture(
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
/// The water it carries, and where to; the sides it carries through, and where cs_surface works
/// them out.
const SOURCE_WATER: u32 = 22;
const INTO_WATER: u32 = 23;
const SIDES: u32 = 24;
const INTO_SIDES: u32 = 25;

/// Every layer of a texture array, as a pass reads it at `binding`.
fn layers_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        },
        ..read_entry(binding)
    }
}

/// A texture array `size` cells of `layers` layers, for the fields and the sides.
fn layered(
    device: &wgpu::Device,
    size: [u32; 2],
    layers: u32,
    format: wgpu::TextureFormat,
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
        format,
        usage,
        view_formats: &[],
    })
}

/// All of texture array `t`.
fn layers(t: &wgpu::Texture) -> wgpu::TextureView {
    t.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}

pub(super) fn read_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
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

pub(super) fn uniform_entry() -> wgpu::BindGroupLayoutEntry {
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

pub(super) fn uniform_buffer(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

pub(super) fn write_entry(binding: u32, format: wgpu::TextureFormat) -> wgpu::BindGroupLayoutEntry {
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
            .chain([read_entry(4)]);
        let layout = |label, writes: &[wgpu::BindGroupLayoutEntry]| {
            let entries: Vec<_> = reads.clone().chain(writes.iter().cloned()).collect();
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &entries,
            })
        };
        let surface_layout = layout(
            "liquid surface",
            &[
                write_entry(6, HEIGHT_FORMAT),
                write_array_entry(INTO_SIDES, SIDES_FORMAT),
            ],
        );
        // The carry's two passes bind alike.
        let carry_layout = layout(
            "liquid carry",
            &[
                layers_entry(SOURCE_FIELDS),
                read_entry(SOURCE_WATER),
                layers_entry(SIDES),
                write_array_entry(5, DYE_FORMAT),
                write_entry(INTO_WATER, WATER_FORMAT),
            ],
        );
        let maps_layout = layout(
            "liquid maps",
            &[
                layers_entry(EVERY_FIELD),
                read_entry(SOURCE_WATER),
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
        let pipeline = |&(bgl, entry): &(&wgpu::BindGroupLayout, &str)| {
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
        let entries = [
            (&surface_layout, "cs_surface"),
            (&carry_layout, "cs_step"),
            (&carry_layout, "cs_ink"),
            (&maps_layout, "cs_maps"),
            (&fastest_layout, "cs_fastest"),
        ];
        let [surface, step, ink, maps, fastest] = super::all_of(entries, pipeline);
        Passes {
            surface,
            surface_layout,
            step,
            ink,
            carry_layout,
            maps,
            fastest,
            fastest_layout,
            maps_layout,
            uniforms: uniform_buffer(device, "liquid maps", MAPS_BYTES),
        }
    }
}

impl Grids {
    fn new(device: &wgpu::Device, size: [u32; 2]) -> Grids {
        let grid = wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING;
        let map = grid | wgpu::TextureUsages::COPY_SRC;
        let kept = grid | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST;
        Grids {
            size,
            dye: [0, 1, 2].map(|_| layered(device, size, POURED as u32, DYE_FORMAT, kept)),
            water: [0, 1, 2].map(|_| texture(device, size, WATER_FORMAT, kept)),
            sides: layered(device, size, 2, SIDES_FORMAT, grid),
            height: [0, 1].map(|_| texture(device, size, HEIGHT_FORMAT, grid)),
            maps: [0, 1, 2].map(|_| texture(device, size, MAP_FORMAT, map)),
            now: 0,
        }
    }
}

/// The step's settings for the fluid from the layer it is (real units), on a grid whose design
/// unit is `mm` millimetres, of cells `h` design units: its waves, viscosity, flow index, depth
/// and its own 3D eddies (turbulence and their backscatter, swirls as wide as it is deep).
/// Each wall cell's way back to the open liquid, a cell across or down ([`Effects::walls_give_back`]):
/// toward its neighbour nearest the open liquid, counted in steps through the walls (none where
/// no open liquid is: `wall(k)` above 0.5 everywhere). Open cells: none.
fn ways_back(wall: &impl Fn(usize) -> f32, cols: usize, rows: usize) -> Vec<[f32; 2]> {
    let mut way = vec![[0.0f32; 2]; cols * rows];
    let mut known: Vec<bool> = (0..cols * rows).map(|k| wall(k) <= 0.5).collect();
    let mut now: Vec<usize> = (0..cols * rows).filter(|&k| known[k]).collect();
    let steps: [(isize, isize); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    while !now.is_empty() {
        let mut next = Vec::new();
        for &k in &now {
            let (x, y) = ((k % cols) as isize, (k / cols) as isize);
            for (dx, dy) in steps {
                let (qx, qy) = (x + dx, y + dy);
                if qx < 0 || qy < 0 || qx >= cols as isize || qy >= rows as isize {
                    continue;
                }
                let q = qy as usize * cols + qx as usize;
                if !known[q] {
                    known[q] = true;
                    way[q] = [-dx as f32, -dy as f32];
                    next.push(q);
                }
            }
        }
        now = next;
    }
    way
}

/// What the fluid is fed, four floats a cell: whether it's a wall, what pushes it (`pushed`; a
/// wall's way back, `back`), and how much of it the text's zone covers: the floor there
/// (`sim_floor`), which narrows the water and holds it back smoothly across the zone's edge, a
/// wall to the flow only where Depth is 0 and the zone is whole (no cells made walls: their edge
/// stepped with the grid).
fn fed_cells(feed: &Feed<'_>, zone: &[f32], back: &[[f32; 2]], pushed: bool) -> Vec<f32> {
    (0..feed.cols * feed.rows)
        .flat_map(|k| {
            let cover = zone.get(k).copied().unwrap_or(0.0);
            let [u, v] = if feed.solid[k] {
                back[k]
            } else if pushed {
                [feed.push_u[k], feed.push_v[k]]
            } else {
                [0.0; 2]
            };
            [f32::from(feed.solid[k]), u, v, cover]
        })
        .collect()
}

/// Whether step `i` pours anything into the water.
fn pours(i: &FluidInput) -> bool {
    alpha(i.ink_color) > 0.0 && i.look.ink_pour > 0.0
}

/// How fast at most a step's pushes set the liquid flowing, radii a second.
fn fastest_push(feed: &Feed<'_>) -> f32 {
    let cells = feed.push_u.iter().zip(feed.push_v).zip(feed.solid);
    cells
        .filter(|(_, &solid)| !solid)
        .map(|((u, v), _)| u.hypot(*v))
        .fold(0.0, f32::max)
}

/// A step of `layer` on the grid `place`, as the fluid takes it.
fn stepped_by(layer: &Layer, place: &Place) -> Step {
    let ([cols, rows], [rx, ry], h) = (place.size, place.reach, place.h);
    Step {
        uniforms: [TOP_UP, 0.0, 0.0, 0.0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect(),
        rect: [-(rx + h), -(ry + h), cols as f32 * h, rows as f32 * h],
        ring: None,
        cells: cols,
        swirl: layer.swirl.max(0.0),
        fade: TOP_UP,
        drag: layer.drag(),
        body: None,
    }
}

fn effects(layer: &Layer, mm: f32, h: f32) -> Effects {
    Effects {
        share: layer.swirl_energy,
        swirl_size: layer.swirl_size.max(0.0) / mm,
        wave: layer.wave() / mm,
        viscosity: layer.nu.max(0.0) / (mm * mm),
        flow_index: layer.flow_index,
        depth: layer.depth / mm,
        shear_time: Layer::SHEAR_TIME,
        turbulence: layer.eddy_mix() / mm,
        backscatter: layer.backscatter,
        backscatter_size: (layer.depth / mm / h.max(1e-6)).max(3.0),
        // Rise, Grip and Spin as a gas takes them (`host::gas::effects_of`): the glass tilting,
        // the vessel's walls holding the flow along them and turning.
        lift: layer.rise / mm,
        lift_way: (layer.rise_way.iter().all(|w| w.is_finite()) && layer.rise_way != [0.0, 0.0])
            .then_some(layer.rise_way),
        grip: layer.grip.max(0.0),
        spin: layer.spin.to_radians(),
        walls_give_back: true,
        lift_tilts: true,
        unread_swirl: true,
        ..Effects::default()
    }
}

/// The grid the liquid goes onto: its cells, its middle on the one before (design units), and how
/// many fields hold a poured liquid.
struct Onto {
    size: [u32; 2],
    shift: [f32; 2],
    poured: usize,
}

/// The fluid, dyes and surface carried onto grid `onto`, which lies on the one they are on as `m`
/// says, and sent to the card before anything of this step is (the walls they lay between are
/// still the ones fed last).
fn carry_over(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    regrid: &Regrid,
    (fluid, grids): (&mut Fluid, &mut Option<Grids>),
    onto: &Onto,
    m: &Move,
) {
    let Some(was) = grids.take() else { return };
    let Some(fed) = fluid.fed(KEY).cloned() else {
        *grids = Some(was);
        return;
    };
    regrid.set(queue, m, onto.poured);
    let mut encoder = device.create_command_encoder(&Default::default());
    let (now, mut g) = if was.size == onto.size {
        let now = was.now;
        (now, was.clone())
    } else {
        (1, Grids::new(device, onto.size))
    };
    let into = 1 - now;
    regrid.fields(
        device,
        &mut encoder,
        &fed,
        [&was.dye[was.now], &was.water[was.now]],
        [&g.dye[into], &g.water[into]],
    );
    let height = [&was.height[was.now], &fed, &g.height[into]];
    regrid.carry(device, &mut encoder, Carried::Height, height);
    g.now = into;
    fluid.regrid(device, &mut encoder, regrid, KEY, onto.size, m);
    queue.submit([encoder.finish()]);
    *grids = Some(g);
}

impl Liquid {
    pub fn new(device: &wgpu::Device) -> Liquid {
        Liquid {
            fluid: Fluid::new(device),
            feeder: FluidCore::new(),
            passes: Passes::new(device),
            grids: None,
            regrid: Regrid::new(device),
            placed: None,
            t: 0.0,
            grid: [FluidCore::MIN_R, FluidCore::MIN_R, 1.0, 1.0],
            made: 0,
            error: None,
            fastest: Fastest::new(device),
            zone: Vec::new(),
            carries: 0,
            inked: None,
            pouring: 0,
            px_per_dp: 1.0,
            binds: Binds::default(),
            sparkles: super::sparkles::Sparkles::new(device),
            glint_grid: [1.0, 1.0, 1.0],
            rest: Rest::default(),
            rests: false,
            hold: false,
            held: None,
        }
    }

    /// The app's input is in device px, `d` of them a dp (CSS px, as Goo lab's and Oryx's are):
    /// the layer's millimetres are reckoned in dp.
    pub fn set_px_per_dp(&mut self, d: f32) {
        self.px_per_dp = d.max(0.1);
    }

    /// Leaves the liquid there is: the next step starts another, whatever its shape.
    pub(crate) fn start_over(&mut self) {
        self.grids = None;
        self.placed = None;
        self.rest = Rest::default();
        self.sparkles.start_over();
    }

    /// How many sparkles ride the liquid (on the graphics chip, drawn in the glints map).
    pub fn sparkle_count(&self) -> usize {
        self.sparkles.count()
    }

    /// How many times its fluid's passes were compiled ([`Fluid::compiled`]).
    pub fn compiled(&self) -> u32 {
        self.fluid.compiled()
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
        // The last step's held commands go before this step's.
        self.submit_held(queue);
        // One design unit (a ripple) is `i.r` px on the screen.
        let mm = (i.r / self.px_per_dp).max(1e-3) * MM_PER_DIP;
        // How the whole liquid flows, as last read back: what its sloshing is held to.
        self.feeder.flows(self.sparkles.read().flow);
        let feed = self.feeder.feed(i);
        let (cols, rows, h) = (feed.cols, feed.rows, feed.h);
        let (rx, ry, dt, fresh) = (feed.rx, feed.ry, feed.dt, feed.fresh);
        let place = Place {
            size: [cols as u32, rows as u32],
            h,
            reach: [rx, ry],
            r: i.r,
            shape: i.domain.is_some(),
        };
        let was = self.placed.replace(place);
        let moved = place.after(was, feed.shift, fresh);
        if let Some(m) = moved {
            let onto = Onto {
                size: place.size,
                shift: feed.shift,
                poured: self.pouring,
            };
            carry_over(
                device,
                queue,
                &self.regrid,
                (&mut self.fluid, &mut self.grids),
                &onto,
                &m,
            );
            self.sparkles.moved(onto.shift, &m);
            if was.is_some_and(|was| was.size != place.size) {
                self.binds = Binds::default();
                self.made += 1;
            }
        }
        // How far the floor rises under the text (of the rest depth), and the text's zone as the
        // host made it (its letters grown and shrunk, its margin, its soft edge: Host::zone).
        let shallow = if feed.cover.is_some() {
            1.0 - i.shallow.clamp(0.0, 1.0)
        } else {
            0.0
        };
        text_zone(&mut self.zone, feed.cover, feed.solid);
        let zone = &self.zone;
        // A wall cell's two pushes are the way it gives its liquid back instead (the flow in a
        // wall is the wall's own): a part of the shape that closes hands its liquid back to
        // the liquid that stays.
        let back = ways_back(&|k| f32::from(feed.solid[k]), cols, rows);
        let cells = fed_cells(&feed, zone, &back, true);
        let pushed = fastest_push(&feed) / h;
        // In parts, if the flow ran fast enough last frame to cross more than
        // MOST_CELLS_A_STEP cells: the pushes go in with the first.
        let flow = self.fastest.read().flow;
        let crossed = flow * dt / MOST_CELLS_A_STEP;
        let parts = (crossed.ceil() as usize).clamp(1, MOST_PARTS);
        let unpushed = (parts > 1).then(|| fed_cells(&feed, zone, &back, false));
        let size = place.size;
        self.grid = [rx, ry, (cols - 2) as f32, (rows - 2) as f32];
        let depth = layer.depth / mm;
        let asked = Asked {
            cells,
            maps: uniforms(i, size, h, 1.0, depth, shallow, Fields::default()),
            layer: *layer,
            plan: self.feeder.chip_sparkles(i),
        };
        let stirred = fresh || moved.is_some() || !i.removed.is_empty() || pours(i);
        self.rests = self.rest.rests(&asked, self.sparkles.read(), dt, stirred);
        if self.rests {
            return Ok(());
        }
        self.fluid.feed(KEY, size, asked.cells);
        let step = stepped_by(layer, &place);
        // One part's commands go with the maps' in one submission ([`Liquid::submit_held`]);
        // several parts each write the fluid's uniforms, so each goes on its own.
        self.fluid.hold(parts == 1);
        for k in 0..parts {
            if let Some(cells) = unpushed.as_ref().filter(|_| k > 0) {
                self.fluid.feed(KEY, size, cells.clone());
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
                    fastest: Some((flow + pushed) * FASTER),
                    ..effects(layer, mm, h)
                },
                self.t,
            );
            if let Err(e) = stepped {
                self.error = Some(e.clone());
                return Err(e);
            }
        }
        self.draw(device, queue, i, size, h, depth, shallow, dt, fresh);
        Ok(())
    }

    /// One step of `i` as [`Liquid::step`], and what the liquid did read back into `o` as the
    /// processor's liquid gives it: its readings (how fast it flows, how it turns and shears,
    /// where it pushes the rim, how fast its dye still changes) and its sparkles' flashes and
    /// wall taps, worked out on the card ([`super::sparkles`]) and come back a step late: nothing
    /// waits for the graphics chip. Its maps stay on the card ([`Liquid::maps`]): an app draws
    /// from them there.
    pub fn step_out(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        i: &FluidInput,
        layer: &Layer,
        o: &mut FluidOutput,
    ) -> Result<(), String> {
        self.step(device, queue, i, layer)?;
        self.feeder.report_chip(o);
        self.sparkles.read_into(o, i.want_push, i.look.ink > 0.0);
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
            self.binds = Binds::default();
            self.made += 1;
            fresh = true;
        }
        // The liquids that pour: the base liquid and each bucket there is. A bucket taken away
        // takes its liquid out of the water (it's the base liquid again), and those after it move
        // down a field; a new one starts from none.
        let pouring = 1 + i.bucket_count.min(FluidInput::BUCKETS);
        let gone = !fresh && i.removed.iter().any(|k| (1..self.pouring).contains(k));
        if gone {
            // A bucket taken out after this step's flow, as it always went.
            let fluid: Vec<_> = self.fluid.take_held().collect();
            if !fluid.is_empty() {
                queue.submit(fluid);
            }
        }
        let faded = self.ink_in(i, dt, fresh);
        let (Some(read), Some(fed), Some(g)) = (
            self.fluid.read(KEY),
            self.fluid.fed(KEY),
            self.grids.as_mut(),
        ) else {
            return;
        };
        if gone {
            // A bucket added after them takes a field past those left, which starts from none
            // (`fresh_from`).
            self.pouring = remove_all(device, queue, g, &i.removed, self.pouring);
        }
        // The ink carried in substeps, each taking at most TAKEN_STEP out of a cell, and as many
        // as Spread takes, each spreading at most SPREAD_STEP. None while the water holds nothing
        // poured, but to clear what a new field held.
        let flow = self.fastest.read();
        let sweeps = (flow.taken * dt / TAKEN_STEP).ceil() as usize;
        let spreads = (blur_of(i, h, dt) / SPREAD_STEP).ceil() as usize;
        let substeps = if self.inked.is_some() {
            sweeps.clamp(1, MOST_SUBSTEPS).max(spreads)
        } else {
            usize::from(fresh || faded || pouring > self.pouring)
        };
        let level = (LEVEL_A_CELL * flow.flow * dt).max(LEVEL_LEAST) / substeps.max(1) as f32;
        self.carries += 1;
        let k = Fields {
            pouring,
            fresh,
            fresh_from: if faded { 0 } else { self.pouring },
            substeps,
            down_first: self.carries % 2 == 1,
            level: level.min(LEVEL_MOST),
        };
        queue.write_buffer(
            &self.passes.uniforms,
            0,
            &uniforms(i, size, h, dt, depth, shallow, k),
        );
        self.pouring = pouring;
        let now = 1 - g.now;
        let (steps, at) = record(
            device,
            &self.passes,
            &mut self.binds,
            g,
            [read, fed],
            substeps,
        );
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        run(&mut encoder, &steps, size);
        drop(steps);
        // The fields this step left are where the last substep carried them.
        if at != now {
            g.dye.swap(now, at);
            g.water.swap(now, at);
        }
        // Its sparkles and readings, from the flow, walls and ink this step left.
        let plan = self.feeder.chip_sparkles(i);
        self.glint_grid = [plan.cols.max(1) as f32, plan.rows.max(1) as f32, plan.cell];
        self.sparkles.record(
            device,
            queue,
            &mut encoder,
            [&view(read), &view(fed), &view(&g.maps[1])],
            size,
            h,
            [self.grid[0], self.grid[1]],
            dt,
            &plan,
        );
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
        g.now = now;
        self.held = Some((encoder, asking));
        if !self.hold {
            self.submit_held(queue);
        }
    }

    /// Keeps count of what is poured into the water by step `i` of `dt` seconds (none is left once
    /// the liquid is `fresh`): whether the last of it has just faded out.
    fn ink_in(&mut self, i: &FluidInput, dt: f32, fresh: bool) -> bool {
        if fresh {
            self.inked = None;
        }
        if pours(i) {
            self.inked = Some(0.0);
            return false;
        }
        let since = self.inked.map(|s| s + dt);
        let faded = i.ink_fade > 0.0 && since.is_some_and(|s| s > FADED * i.ink_fade);
        self.inked = since.filter(|_| !faded);
        faded
    }

    /// Leaves each step's last commands for the app to add its own to, drawing from this
    /// step's maps in the same submission: [`Liquid::held`], then [`Liquid::submit_held`]
    /// (the next step submits them first if the app didn't).
    pub fn hold(&mut self, on: bool) {
        self.hold = on;
    }

    /// The last step's commands, not yet submitted, and its maps as [`Liquid::maps`] has them
    /// (with what counts them made anew, [`Liquid::made`]): the app records into them.
    pub fn held(&mut self) -> Option<(&mut wgpu::CommandEncoder, [&wgpu::Texture; 4], u64)> {
        let made = self.made + self.sparkles.made();
        let (encoder, _) = self.held.as_mut()?;
        let g = self.grids.as_ref()?;
        Some((
            encoder,
            [&g.maps[0], &g.maps[1], &g.maps[2], self.sparkles.glints()],
            made,
        ))
    }

    /// Submits the last step's commands, if held, and asks for what it reads back.
    pub fn submit_held(&mut self, queue: &wgpu::Queue) {
        let Some((encoder, asking)) = self.held.take() else {
            let fluid: Vec<_> = self.fluid.take_held().collect();
            if !fluid.is_empty() {
                queue.submit(fluid);
            }
            return;
        };
        queue.submit(self.fluid.take_held().chain([encoder.finish()]));
        if asking {
            self.fastest.ask();
        }
        self.sparkles.ask();
    }

    /// The maps the look reads, as `engine::host` lays them out: flow, ink (premultiplied),
    /// height and glints. `None` until the first step.
    pub fn maps(&self) -> Option<[&wgpu::Texture; 4]> {
        let g = self.grids.as_ref()?;
        Some([&g.maps[0], &g.maps[1], &g.maps[2], self.sparkles.glints()])
    }

    /// Its depth over the rest depth and its flow (radii a second), each cell ([`Fluid::read`]).
    /// `None` until the first step.
    pub fn read(&self) -> Option<&wgpu::Texture> {
        self.fluid.read(KEY)
    }

    /// The mass each cell holds past its rest, ρ − 1: the liquid's depth over its rest depth,
    /// less 1 (see [`Fluid::mass`]). `None` until the first step.
    pub fn mass(&self) -> Option<&wgpu::Texture> {
        self.fluid.mass(KEY)
    }

    /// The liquids each cell holds, a layer each (Rgba32Float): the base liquid and the
    /// buckets as their amount (rgb premultiplied, alpha the amount) of the water there
    /// ([`Liquid::water`]). `None` until the first step.
    pub fn fields(&self) -> Option<&wgpu::Texture> {
        let g = self.grids.as_ref()?;
        Some(&g.dye[g.now])
    }

    /// How much water each cell holds as the ink's carry moves it (R32Float; 1 at rest). `None`
    /// until the first step.
    pub fn water(&self) -> Option<&wgpu::Texture> {
        let g = self.grids.as_ref()?;
        Some(&g.water[g.now])
    }

    /// Counts the maps made anew (a new grid size): bind them again when it changes.
    pub fn made(&self) -> u64 {
        self.made + self.sparkles.made()
    }

    /// The grid as the look's `grid` takes it: its reach each way (radii) and its open cells
    /// across and down.
    pub fn grid(&self) -> [f32; 4] {
        self.grid
    }

    /// The glints map as the look's `glints` block takes it: its cells across and down, a
    /// cell's size (radii).
    pub fn glint_grid(&self) -> [f32; 3] {
        self.glint_grid
    }

    /// One of its cells, radii (the step's `FluidInput::r` each): what the grid in use is, the
    /// cost limit counted.
    pub fn cell(&self) -> f32 {
        2.0 * self.grid[0] / self.grid[2].max(1.0)
    }

    /// Whether the last step was left out, the liquid at rest: still, and nothing new asked of it.
    /// Its maps are as they were, so what is drawn from them needn't be drawn again.
    pub fn rests(&self) -> bool {
        self.rests
    }

    /// The grid and steps, or why it didn't compile.
    pub fn status(&self) -> String {
        match &self.error {
            Some(e) => e.clone(),
            None => self.fluid.status().replacen("Gas", "Liquid", 1),
        }
    }
}

/// Passes `steps` recorded into `encoder`, each over a grid `size` cells.
fn run(
    encoder: &mut wgpu::CommandEncoder,
    steps: &[(&wgpu::ComputePipeline, wgpu::BindGroup)],
    size: [u32; 2],
) {
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some("liquid"),
        timestamp_writes: None,
    });
    for (pipeline, group) in steps {
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, group, &[]);
        pass.dispatch_workgroups(size[0].div_ceil(GROUP), size[1].div_ceil(GROUP), 1);
    }
}

/// Each pass of a step of the maps, and the bind group it runs with: on grids `g`, the fluid's
/// flow and walls `fluid`, the ink carried in `substeps`. And which of each field's textures the
/// step leaves its fields in. The bind groups come from `binds`, made the first time.
fn record<'a>(
    device: &wgpu::Device,
    passes: &'a Passes,
    binds: &mut Binds,
    g: &Grids,
    fluid: [&wgpu::Texture; 2],
    substeps: usize,
) -> (Vec<(&'a wgpu::ComputePipeline, wgpu::BindGroup)>, usize) {
    let [read, fed] = fluid;
    let (was, now) = (g.now, 1 - g.now);
    let mut bind =
        |kind, views: &[(u32, &wgpu::Texture, Seen)]| binds.get(device, passes, kind, views);
    use Seen::{Layers, Whole};
    // Every field carried a substep along one way into the spare, then along the other back,
    // spread, faded and poured: from the last step's fields into this one's, then to and fro
    // between them. Each pass carries every field (a pass a field made Goo lab lag), and the
    // substeps take turns between two ways round.
    let ways: Vec<_> = [(was, now), (now, was)]
        .into_iter()
        .map(|(from, into)| {
            [(from, 2), (2, into)].map(|(from, into)| {
                bind(
                    Kind::Carry,
                    &[
                        (1, read, Whole),
                        (2, fed, Whole),
                        (4, &g.height[was], Whole),
                        (SOURCE_FIELDS, &g.dye[from], Layers),
                        (SOURCE_WATER, &g.water[from], Whole),
                        (SIDES, &g.sides, Layers),
                        (5, &g.dye[into], Layers),
                        (INTO_WATER, &g.water[into], Whole),
                    ],
                )
            })
        })
        .collect();
    // The surface, once, from the last step's into this one's.
    let surface = bind(
        Kind::Surface,
        &[
            (1, read, Whole),
            (2, fed, Whole),
            (4, &g.height[was], Whole),
            (6, &g.height[now], Whole),
            (INTO_SIDES, &g.sides, Layers),
        ],
    );
    let mut steps = vec![(&passes.surface, surface)];
    for n in 0..substeps {
        let [step, ink] = &ways[n % 2];
        steps.push((&passes.step, step.clone()));
        steps.push((&passes.ink, ink.clone()));
    }
    // The maps, from every field where the carry left them, and the fluid and surface.
    let at = if substeps % 2 == 1 { now } else { was };
    let maps = bind(
        Kind::Maps,
        &[
            (1, read, Whole),
            (2, fed, Whole),
            (4, &g.height[now], Whole),
            (EVERY_FIELD, &g.dye[at], Layers),
            (SOURCE_WATER, &g.water[at], Whole),
            (7, &g.maps[0], Whole),
            (8, &g.maps[1], Whole),
            (9, &g.maps[2], Whole),
        ],
    );
    steps.push((&passes.maps, maps));
    (steps, at)
}

/// How a bind group sees a texture: whole, or all its layers.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Seen {
    Whole,
    Layers,
}

impl Seen {
    fn view(self, t: &wgpu::Texture) -> wgpu::TextureView {
        match self {
            Seen::Whole => t.create_view(&Default::default()),
            Seen::Layers => layers(t),
        }
    }
}

/// Which of the maps' passes a bind group is for (its layout).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Surface,
    Carry,
    Maps,
}

/// What a bind group binds: its pass, and each texture at its binding as it sees it.
type Bound = (Kind, Vec<(u32, wgpu::Texture, Seen)>);

/// The maps' bind groups, each made the first time it is asked for (made anew each frame, the
/// bind groups and their views cost the processor more than the rest of the step). The fields
/// trade places between frames, so a handful of them come round again and again.
#[derive(Default)]
struct Binds {
    made: HashMap<Bound, wgpu::BindGroup>,
}

/// The most bind groups kept: past it (textures made anew), they are made afresh.
const MOST_BINDS: usize = 64;

impl Binds {
    fn get(
        &mut self,
        device: &wgpu::Device,
        passes: &Passes,
        kind: Kind,
        views: &[(u32, &wgpu::Texture, Seen)],
    ) -> wgpu::BindGroup {
        let key: Bound = (
            kind,
            views.iter().map(|&(b, t, s)| (b, t.clone(), s)).collect(),
        );
        if let Some(group) = self.made.get(&key) {
            return group.clone();
        }
        if self.made.len() >= MOST_BINDS {
            self.made.clear();
        }
        let layout = match kind {
            Kind::Surface => &passes.surface_layout,
            Kind::Carry => &passes.carry_layout,
            Kind::Maps => &passes.maps_layout,
        };
        let views: Vec<_> = views.iter().map(|&(b, t, s)| (b, s.view(t))).collect();
        let group = bind_group(device, layout, &passes.uniforms, &views);
        self.made.insert(key, group.clone());
        group
    }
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
/// which field on they start afresh (a new bucket's), in how many substeps, whether down
/// first this frame, and how much the water levels out across a side in each.
#[derive(Clone, Copy, Default)]
struct Fields {
    pouring: usize,
    fresh: bool,
    fresh_from: usize,
    substeps: usize,
    down_first: bool,
    level: f32,
}

/// The fields of the buckets `removed` (in that order) taken out of the fields `g` last stepped
/// (of `pouring` liquids): how many are left. A bucket that never reached the water has none.
fn remove_all(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    g: &mut Grids,
    removed: &[usize],
    mut pouring: usize,
) -> usize {
    for &k in removed {
        if (1..pouring).contains(&k) {
            remove(device, queue, g, k, pouring);
            pouring -= 1;
        }
    }
    pouring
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
    for f in 0..pouring {
        if f < k {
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

/// How far the inks spread in a step of `dt` seconds on cells of `h` radii, cells².
fn blur_of(i: &FluidInput, h: f32, dt: f32) -> f32 {
    let d = i.look.ink_diffusion;
    FluidCore::DIFFUSION * d * d * dt / (h * h)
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
    let pour_r = FluidCore::POUR_R * i.pour_width;
    // How fast the inks fade, a share a second (0: never).
    let fade = if i.ink_fade > 0.0 {
        1.0 / i.ink_fade
    } else {
        0.0
    };
    let blur = blur_of(i, h, dt);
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
        pour_r * pour_r,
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
        i.push_unit.max(1e-3),
        0.0,
        k.fresh_from as f32,
        i.pour_from.min(POURED - 1) as f32,
        k.pouring as f32,
        k.substeps as f32,
        on(k.down_first),
        k.level,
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

/// The text's zone on the grid from its `cover` there (the zone as the host made it, each
/// cell's share of it); none on the shape's walls (`solid`).
fn text_zone(zone: &mut Vec<f32>, cover: Option<&[f32]>, solid: &[bool]) {
    zone.clear();
    let Some(c) = cover else { return };
    zone.extend(c.iter().zip(solid).map(|(&c, &s)| if s { 0.0 } else { c }));
}
