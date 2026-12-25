//! The liquid's sparkles and readings on the graphics card (sparkles.wgsl), after its maps: the
//! flakes the flow carries, binned into the glints map the look reads, their flashes and wall
//! taps, and the flow's readings an app's sound and push follow (how fast it flows, how it turns
//! and shears, where it pushes the rim, how fast its dye still changes). What comes back to the
//! processor is a few numbers a step, read a step late: the maps stay on the card, for the look
//! to read there (Goo lab, Oryx) or for the app to draw from as they are (Swipely's goo shader,
//! through a buffer Android's renderer shares).

use crate::fluid::{FluidCore, FluidOutput};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

const SOURCE: &str = include_str!("sparkles.wgsl");
const UNIFORM_BYTES: u64 = 8 * 16;
/// The most flakes: a shape's ([`FluidCore`]'s `DOMAIN_MAXP`) at the finest level
/// ([`MOST_SPARKLES`](crate::host::perf::MOST_SPARKLES) times as many).
pub const MOST: usize = 24_000;
const FLAKE_BYTES: u64 = 32;
/// The glints map's most cells (G × G).
const MOST_GLINTS: usize = FluidCore::G * FluidCore::G;
/// Out: two counts, six flashes and six taps (two floats each), twenty readings.
const OUT_BYTES: u64 = 8 + 2 * 6 * 8 + 20 * 4;
const GROUP: u32 = 8;

/// What a step's sparkles are, from its input as the processor works it out
/// ([`FluidCore::chip_sparkles`]).
pub use crate::fluid::SparklePlan as Plan;

/// The readings of the last step that came back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Readings {
    pub core: [f32; 2],
    pub kinetic: f32,
    pub curl: f32,
    pub shear: f32,
    pub swirl: f32,
    pub flow: [f32; 2],
    pub top: f32,
    pub unrest: f32,
    pub push: [f32; 6],
    pub glints: Vec<[f32; 2]>,
    pub walls: Vec<[f32; 2]>,
}

pub struct Sparkles {
    layout: wgpu::BindGroupLayout,
    /// The squeeze taken out of the flow the flakes ride, in one dispatch.
    project: wgpu::ComputePipeline,
    sparkle: wgpu::ComputePipeline,
    glints_pass: wgpu::ComputePipeline,
    read: wgpu::ComputePipeline,
    uniforms: wgpu::Buffer,
    flakes: wgpu::Buffer,
    bins: wgpu::Buffer,
    out: wgpu::Buffer,
    back: wgpu::Buffer,
    /// 0: none asked, 1: copied this step, 3: on its way, 2: back (mapped).
    state: Arc<AtomicU8>,
    /// Each cell's buffers (divergence, pressure, which cells are open, the flow without squeeze, the dye last
    /// step), for `cells` cells.
    cells: usize,
    grid_bufs: Option<[wgpu::Buffer; 5]>,
    /// The glints map, `glint_size` cells.
    glints: wgpu::Texture,
    glint_size: [u32; 2],
    /// Counts the glints maps made anew.
    made: u64,
    /// Whether the glints map was ever drawn (an empty one too).
    drawn: bool,
    /// How many flakes there were last step.
    had: usize,
    /// The liquid's clock (seconds, wrapped at 600) and steps.
    time: f32,
    steps: u32,
    /// The grid's size last step: a new one starts the dye's unrest afresh.
    size: [u32; 2],
    /// How the grid moved over the liquid since the last step ([`Sparkles::moved`]): its middle's
    /// shift, and a design unit's size before over now. `None`: not at all.
    moved: Option<([f32; 2], f32)>,
    last: Readings,
}

fn storage(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: false },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn buffer(device: &wgpu::Device, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("liquid sparkles"),
        size: size.max(16),
        usage,
        mapped_at_creation: false,
    })
}

fn glint_texture(device: &wgpu::Device, size: [u32; 2]) -> wgpu::Texture {
    super::liquid::texture(
        device,
        size,
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
    )
}

impl Sparkles {
    pub fn new(device: &wgpu::Device) -> Sparkles {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("liquid sparkles"),
            source: wgpu::ShaderSource::Wgsl(SOURCE.into()),
        });
        use super::liquid::{read_entry, uniform_entry, write_entry};
        let mut entries = vec![uniform_entry(), read_entry(1), read_entry(2), read_entry(3)];
        entries.extend((4..=11).map(storage));
        entries.push(write_entry(12, wgpu::TextureFormat::Rgba8Unorm));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("liquid sparkles"),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("liquid sparkles"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry: &&str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(*entry),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(*entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let [project, sparkle, glints_pass, read] = super::all_of(
            ["cs_project", "cs_sparkle", "cs_glints", "cs_read"],
            pipeline,
        );
        let rw = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        Sparkles {
            project,
            sparkle,
            glints_pass,
            read,
            layout,
            uniforms: buffer(
                device,
                UNIFORM_BYTES,
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            ),
            flakes: buffer(device, MOST as u64 * FLAKE_BYTES, rw),
            bins: buffer(device, MOST_GLINTS as u64 * 4, rw),
            out: buffer(device, OUT_BYTES, rw | wgpu::BufferUsages::COPY_SRC),
            back: buffer(
                device,
                OUT_BYTES,
                wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            ),
            state: Arc::new(AtomicU8::new(0)),
            cells: 0,
            grid_bufs: None,
            glints: glint_texture(device, [1, 1]),
            glint_size: [1, 1],
            made: 0,
            drawn: false,
            had: 0,
            time: 0.0,
            steps: 0,
            size: [0, 0],
            moved: None,
            last: Readings::default(),
        }
    }

    /// The glints map (the look's fourth), and its cells across and down.
    pub fn glints(&self) -> &wgpu::Texture {
        &self.glints
    }

    /// How many sparkles ride the liquid now.
    pub fn count(&self) -> usize {
        self.had
    }

    /// Counts the glints maps made anew (a new size): bind it again when it changes.
    pub fn made(&self) -> u64 {
        self.made
    }

    /// The next step scatters every flake anew, over all of its liquid.
    pub(super) fn start_over(&mut self) {
        self.had = 0;
        self.last = Readings::default();
    }

    /// The grid moved over the liquid (`m`), its middle by `shift`: the flakes stay where they
    /// were in it, and its dye's unrest starts afresh.
    pub(super) fn moved(&mut self, shift: [f32; 2], m: &super::regrid::Move) {
        self.moved = Some((shift, m.scale));
    }

    /// The readings, taking in the last step's when they have come back: what the liquid did
    /// a step ago.
    pub fn read(&mut self) -> &Readings {
        if self.state.load(Ordering::Acquire) == 2 {
            if let Ok(bytes) = self.back.slice(..).get_mapped_range() {
                let f = |k: usize| {
                    let v = f32::from_le_bytes([
                        bytes[4 * k],
                        bytes[4 * k + 1],
                        bytes[4 * k + 2],
                        bytes[4 * k + 3],
                    ]);
                    if v.is_finite() {
                        v
                    } else {
                        0.0
                    }
                };
                let count = |k: usize| {
                    u32::from_le_bytes([
                        bytes[4 * k],
                        bytes[4 * k + 1],
                        bytes[4 * k + 2],
                        bytes[4 * k + 3],
                    ])
                    .min(6) as usize
                };
                let r = &mut self.last;
                // (With those no one has taken yet: a step reads its flow before the app reads
                // the rest.)
                r.glints
                    .extend((0..count(0)).map(|e| [f(2 + 2 * e), f(3 + 2 * e)]));
                r.walls
                    .extend((0..count(1)).map(|e| [f(14 + 2 * e), f(15 + 2 * e)]));
                r.glints.truncate(FluidCore::GLINT_EV);
                r.walls.truncate(FluidCore::GLINT_EV);
                let read = |q: usize| f(26 + q);
                r.core = [read(0), read(1)];
                r.kinetic = read(2);
                r.curl = read(3);
                r.shear = read(4);
                r.swirl = read(5);
                r.flow = [read(6), read(7)];
                r.top = read(8);
                r.unrest = read(9);
                r.push = [read(10), read(11), read(12), read(13), read(14), read(15)];
            }
            self.back.unmap();
            self.state.store(0, Ordering::Release);
        }
        &self.last
    }

    /// The last readings into `o` as the processor's liquid gives them (`want_push`: the rim's
    /// push too; `ink`: the look draws the dye, so how fast it still changes counts). Its flashes
    /// and taps go once.
    pub fn read_into(&mut self, o: &mut FluidOutput, want_push: bool, ink: bool) {
        let r = self.read();
        o.core_x = r.core[0];
        o.core_y = r.core[1];
        o.kinetic = r.kinetic;
        o.curl = r.curl;
        o.shear = r.shear;
        o.swirl = r.swirl;
        o.flow_x = r.flow[0];
        o.flow_y = r.flow[1];
        o.top = r.top;
        o.ink_unrest = if ink { r.unrest } else { 0.0 };
        o.push = if want_push { r.push } else { [0.0; 6] };
        o.glint_n = r.glints.len().min(FluidCore::GLINT_EV);
        for (e, g) in r.glints.iter().take(o.glint_n).enumerate() {
            o.glint_ev[2 * e] = g[0];
            o.glint_ev[2 * e + 1] = g[1];
        }
        o.wall_n = r.walls.len().min(FluidCore::GLINT_EV);
        for (e, w) in r.walls.iter().take(o.wall_n).enumerate() {
            o.wall_ev[2 * e] = w[0];
            o.wall_ev[2 * e + 1] = w[1];
        }
        self.last.glints.clear();
        self.last.walls.clear();
    }

    /// Its buffers for a grid `size` cells and the glints map `plan` asks for, made anew when
    /// they grow or change; true when the grid's size changed.
    fn fit(&mut self, device: &wgpu::Device, size: [u32; 2], plan: &Plan) -> bool {
        let cells = (size[0] * size[1]) as usize;
        if cells > self.cells || self.grid_bufs.is_none() {
            self.cells = cells.max(64 * 64);
            let n = self.cells as u64;
            let rw = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
            self.grid_bufs = Some([
                buffer(device, n * 4, rw),
                buffer(device, n * 4, rw),
                buffer(device, n * 4, rw),
                buffer(device, n * 8, rw),
                buffer(device, n * 4, rw),
            ]);
        }
        let glint_size = [plan.cols.max(1) as u32, plan.rows.max(1) as u32];
        if glint_size != self.glint_size {
            self.glints = glint_texture(device, glint_size);
            self.glint_size = glint_size;
            self.made += 1;
        }
        let fresh = size != self.size || self.moved.is_some();
        self.size = size;
        fresh
    }

    /// This step's uniforms; the sparkles it keeps.
    #[allow(clippy::too_many_arguments)]
    fn write_uniforms(
        &mut self,
        queue: &wgpu::Queue,
        size: [u32; 2],
        h: f32,
        reach: [f32; 2],
        dt: f32,
        plan: &Plan,
        fresh: bool,
    ) -> usize {
        let glint_size = self.glint_size;
        self.time = (self.time + dt) % 600.0;
        self.steps = self.steps.wrapping_add(1);
        let want = plan.want.min(MOST);
        let (shift, scale) = self.moved.take().unwrap_or(([0.0; 2], 1.0));
        let u: [[f32; 4]; 8] = [
            [size[0] as f32, size[1] as f32, h, dt.max(1e-4)],
            [reach[0], reach[1], self.time, f32::from_bits(self.steps)],
            [
                glint_size[0] as f32,
                glint_size[1] as f32,
                plan.cell.max(1e-6),
                want as f32,
            ],
            [
                plan.twinkle,
                plan.room,
                crate::tune::get(crate::tune::K::GLINT_B),
                crate::tune::get(crate::tune::K::TUMBLE).max(1e-6),
            ],
            [
                plan.half[0],
                plan.half[1],
                plan.half[2],
                self.had.min(want) as f32,
            ],
            [
                plan.pour[0],
                plan.pour[1],
                if plan.want_push { 1.0 } else { 0.0 },
                plan.angle,
            ],
            [
                plan.pan,
                if plan.shape { 1.0 } else { 0.0 },
                plan.edge,
                if fresh { 1.0 } else { 0.0 },
            ],
            [shift[0], shift[1], scale, 0.0],
        ];
        self.had = want;
        let bytes: Vec<u8> = u.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        queue.write_buffer(&self.uniforms, 0, &bytes);
        want
    }

    /// This step's sparkles and readings into `encoder`, from the flow `read` and walls `fed`
    /// (the fluid's grids) and the ink map `ink`, on a grid `size` cells of `h` radii, reaching
    /// `reach` radii each way, `dt` seconds long, as `plan` has them.
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        views: [&wgpu::TextureView; 3],
        size: [u32; 2],
        h: f32,
        reach: [f32; 2],
        dt: f32,
        plan: &Plan,
    ) {
        let had = (self.had, self.made);
        let fresh = self.fit(device, size, plan);
        let want = self.write_uniforms(queue, size, h, reach, dt, plan, fresh);
        let glint_size = self.glint_size;
        let Some(g) = &self.grid_bufs else { return };
        let glint_view = self.glints.create_view(&Default::default());
        fn tex(binding: u32, v: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(v),
            }
        }
        fn buf(binding: u32, b: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry {
                binding,
                resource: b.as_entire_binding(),
            }
        }
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("liquid sparkles"),
            layout: &self.layout,
            entries: &[
                buf(0, &self.uniforms),
                tex(1, views[0]),
                tex(2, views[1]),
                tex(3, views[2]),
                buf(4, &g[0]),
                buf(5, &g[1]),
                buf(6, &g[2]),
                buf(7, &g[3]),
                buf(8, &self.flakes),
                buf(9, &self.bins),
                buf(10, &self.out),
                buf(11, &g[4]),
                tex(12, &glint_view),
            ],
        });
        // The counts start at none; the readings are written whole.
        encoder.clear_buffer(&self.out, 0, Some(8));
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("liquid sparkles"),
                timestamp_writes: None,
            });
            pass.set_bind_group(0, &group, &[]);
            if want > 0 {
                pass.set_pipeline(&self.project);
                pass.dispatch_workgroups(1, 1, 1);
                pass.set_pipeline(&self.sparkle);
                pass.dispatch_workgroups((want as u32).div_ceil(64), 1, 1);
            }
            // With no sparkles now nor before, the map is as empty as it was.
            if want > 0 || had.0 > 0 || had.1 != self.made || !self.drawn {
                pass.set_pipeline(&self.glints_pass);
                pass.dispatch_workgroups(
                    glint_size[0].div_ceil(GROUP),
                    glint_size[1].div_ceil(GROUP),
                    1,
                );
                self.drawn = true;
            }
            pass.set_pipeline(&self.read);
            pass.dispatch_workgroups(1, 1, 1);
        }
        // Back to the processor, one reading at a time: a step whose last one hasn't come
        // back leaves its own on the card (its flashes are the next one's).
        if self.state.load(Ordering::Acquire) == 0 {
            self.state.store(1, Ordering::Release);
            encoder.copy_buffer_to_buffer(&self.out, 0, &self.back, 0, OUT_BYTES);
        }
    }

    /// Asks for the readings once this step is on its way to the card (after `queue.submit`).
    pub fn ask(&self) {
        if self.state.load(Ordering::Acquire) != 1 {
            return;
        }
        self.state.store(3, Ordering::Release);
        let state = self.state.clone();
        self.back
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| {
                state.store(if r.is_ok() { 2 } else { 0 }, Ordering::Release);
            });
    }
}
