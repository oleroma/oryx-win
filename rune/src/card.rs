//! The goo's shader on one graphics device: Oryx's own part of it (`host.wgsl`) with the look and
//! the maps of one engine spliced in (`engine::link::tools::Look`), its pipelines, and the textures
//! it reads. Each engine swapped in while Oryx runs gets a [`Card`] of its own, compiled on a
//! thread ([`Next`]) while the one before draws on.

use std::collections::HashMap;
use std::sync::Arc;
use std::thread::JoinHandle;

use engine::link;
use engine::link::maps::{self, Bound, Maps};
use engine::link::tools::{self, Look};

use crate::frame::LAYERS;

const HOST: &str = include_str!("host.wgsl");

/// The frame's block in the shader (host.wgsl's `Frame`), in floats.
pub const FRAME_FLOATS: usize = 5 * 4 + LAYERS * 8 + 7 * 4;

/// The box's place in the pass (host.wgsl's `Place`), in bytes.
const PLACE_BYTES: u32 = 32;

/// The effect slots' marks: the plate (under the pills) and the goo (over the panel).
pub const SLOT_PLATE: u32 = 7;
pub const SLOT_GOO: u32 = 8;

/// The window formats the goo is readied for ahead of the first frame: those Rune draws into
/// while it blends in sRGB, as Oryx keeps it. Any other is readied on its first frame.
pub const FORMATS: [wgpu::TextureFormat; 2] = [wgpu::TextureFormat::Bgra8Unorm, wgpu::TextureFormat::Rgba8Unorm];

/// What the goo draws at one of its slots.
#[derive(Clone, Copy)]
pub enum Layer {
    /// The frame's fill, border and the deck's shade, under the pills.
    Plate,
    /// The goo, its rim light and the tab's shadow, over the panel.
    Goo,
}

impl Layer {
    pub fn at(mark: u32) -> Option<Layer> {
        match mark {
            SLOT_PLATE => Some(Layer::Plate),
            SLOT_GOO => Some(Layer::Goo),
            _ => None,
        }
    }

    fn entry_point(self) -> &'static str {
        match self {
            Layer::Plate => "fs_plate",
            Layer::Goo => "fs_goo",
        }
    }
}

/// The textures the frame itself makes, by their place in [`Card::put`].
#[derive(Clone, Copy)]
pub enum Slot {
    /// How far inside the edge each pixel is, with Shallows' cover.
    Field,
    /// How deep inside, its creases rounded.
    Depths,
    /// The light's flicker, every few pixels.
    Relief,
    /// Where the deck's shade falls from down each column.
    Tops,
}

impl Slot {
    const ALL: [Slot; 4] = [Slot::Field, Slot::Depths, Slot::Relief, Slot::Tops];

    fn binding(self) -> u32 {
        match self {
            Slot::Field => 1,
            Slot::Depths => 7,
            Slot::Relief => 9,
            Slot::Tops => 10,
        }
    }

    fn format(self) -> wgpu::TextureFormat {
        match self {
            Slot::Depths => wgpu::TextureFormat::R32Float,
            Slot::Field | Slot::Relief | Slot::Tops => wgpu::TextureFormat::Rg32Float,
        }
    }
}

const LOOK_BINDING: u32 = 0;
const FRAME_BINDING: u32 = 8;

/// What lives on one device, for one engine's look.
pub struct Card {
    pub device: wgpu::Device,
    pub look: Look,
    module: wgpu::ShaderModule,
    group_layout: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    /// The plate's and the goo's pipelines, per target format.
    draws: HashMap<wgpu::TextureFormat, [wgpu::RenderPipeline; 2]>,
    look_buf: wgpu::Buffer,
    frame_buf: wgpu::Buffer,
    /// The liquid's maps, once there's a queue to send the first with.
    maps: Option<Bound>,
    fields: [Option<wgpu::Texture>; 4],
    /// The group binding all but the maps; none when a texture was made anew since.
    group: Option<wgpu::BindGroup>,
}

fn entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None }
}

fn group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let uniform = wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Uniform,
        has_dynamic_offset: false,
        min_binding_size: None,
    };
    let texture = wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: false },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    };
    let mut entries = vec![entry(LOOK_BINDING, uniform), entry(FRAME_BINDING, uniform)];
    entries.extend(Slot::ALL.map(|s| entry(s.binding(), texture)));
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("goo"), entries: &entries })
}

/// The goo's shader: `look` and the maps it reads spliced in at the host's "// @look" line.
pub fn shader(look: &Look) -> String {
    look.splice(HOST)
}

/// What a wgpu error scope caught (its future is ready at once, but on the web).
fn caught(scope: wgpu::ErrorScopeGuard) -> Option<wgpu::Error> {
    use std::task::{Context, Poll, Waker};
    let mut popped = std::pin::pin!(scope.pop());
    match popped.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(error) => error,
        Poll::Pending => None,
    }
}

impl Card {
    /// The goo on `device` as the engine in use looks, its pipelines for `formats` compiled.
    pub fn new(device: &wgpu::Device, formats: &[wgpu::TextureFormat]) -> Result<Card, String> {
        Card::of(device, tools::look(), formats)
    }

    fn of(device: &wgpu::Device, look: Look, formats: &[wgpu::TextureFormat]) -> Result<Card, String> {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut card = Card::unchecked(device, look);
        for &f in formats {
            card.draws_for(f);
        }
        match caught(scope) {
            None => Ok(card),
            Some(e) => Err(e.to_string()),
        }
    }

    fn unchecked(device: &wgpu::Device, look: Look) -> Card {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("goo"),
            source: wgpu::ShaderSource::Wgsl(shader(&look).into()),
        });
        let group_layout = group_layout(device);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&group_layout), Some(&maps::layout(device, &look))],
            immediate_size: PLACE_BYTES,
        });
        let buffer = |floats: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: (floats.max(4) * 4) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Card {
            device: device.clone(),
            module,
            group_layout,
            layout,
            draws: HashMap::new(),
            look_buf: buffer(look.uniforms.len() * 4),
            frame_buf: buffer(FRAME_FLOATS),
            maps: None,
            fields: Default::default(),
            group: None,
            look,
        }
    }

    /// The formats it has drawn into, or was readied for.
    pub fn formats(&self) -> Vec<wgpu::TextureFormat> {
        self.draws.keys().copied().collect()
    }

    /// The plate's and the goo's pipelines for a target of `format`, made on first use: each
    /// blends its premultiplied colour over what Rune drew before its slot.
    fn draws_for(&mut self, format: wgpu::TextureFormat) -> &[wgpu::RenderPipeline; 2] {
        let (device, module, layout) = (&self.device, &self.module, &self.layout);
        self.draws.entry(format).or_insert_with(|| {
            [Layer::Plate, Layer::Goo].map(|layer| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(layer.entry_point()),
                    layout: Some(layout),
                    vertex: wgpu::VertexState {
                        module,
                        entry_point: Some("vs"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module,
                        entry_point: Some(layer.entry_point()),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleStrip,
                        ..Default::default()
                    },
                    depth_stencil: None,
                    multisample: Default::default(),
                    multiview_mask: None,
                    cache: None,
                })
            })
        })
    }

    /// Writes `floats` (`w` × `h` texels) into `slot`, its texture made anew when its size changed.
    pub fn put(&mut self, queue: &wgpu::Queue, slot: Slot, (w, h): (u32, u32), floats: &[f32]) {
        let size = wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 };
        let texture = &mut self.fields[slot as usize];
        if texture.as_ref().is_none_or(|t| t.size() != size) {
            self.group = None;
            *texture = Some(self.device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: slot.format(),
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            }));
        }
        let row = size.width * slot.format().block_copy_size(None).unwrap_or(4);
        let bytes: &[u8] = bytemuck::cast_slice(floats);
        if let Some(texture) = texture.as_ref()
            && bytes.len() >= (row * size.height) as usize
        {
            let laid = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None };
            queue.write_texture(texture.as_image_copy(), bytes, laid, size);
        }
    }

    /// Writes the look's uniforms and the frame's block.
    pub fn put_numbers(&self, queue: &wgpu::Queue, look: &[f32], frame: &[f32]) {
        queue.write_buffer(&self.look_buf, 0, bytemuck::cast_slice(look));
        queue.write_buffer(&self.frame_buf, 0, bytemuck::cast_slice(frame));
    }

    /// Draws `maps` from now on, in what `encoder` draws; with none yet, the liquid as it is
    /// before its first step.
    pub fn show(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &wgpu::CommandEncoder,
        maps: Option<&Arc<Maps>>,
    ) -> Result<(), String> {
        let bound = self.maps.get_or_insert_with(|| Bound::new(&self.device, queue, &self.look));
        maps.map_or(Ok(()), |m| bound.show(queue, encoder, m))
    }

    /// Binds what the frame sent; true when all of it is there.
    pub fn bind(&mut self) -> bool {
        if self.group.is_some() {
            return true;
        }
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let Some(views) = self.fields.iter().map(|t| t.as_ref().map(view)).collect::<Option<Vec<_>>>() else {
            return false;
        };
        let mut entries = vec![
            wgpu::BindGroupEntry { binding: LOOK_BINDING, resource: self.look_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: FRAME_BINDING, resource: self.frame_buf.as_entire_binding() },
        ];
        entries.extend(Slot::ALL.iter().zip(&views).map(|(s, v)| wgpu::BindGroupEntry {
            binding: s.binding(),
            resource: wgpu::BindingResource::TextureView(v),
        }));
        self.group = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("goo"),
            layout: &self.group_layout,
            entries: &entries,
        }));
        true
    }

    /// Draws `layer` into `pass` at `place` (host.wgsl's `Place`).
    pub fn draw(
        &mut self,
        pass: &mut wgpu::RenderPass<'_>,
        format: wgpu::TextureFormat,
        layer: Layer,
        place: &[f32; PLACE_BYTES as usize / 4],
    ) {
        pass.set_pipeline(&self.draws_for(format)[layer as usize]);
        let (Some(group), Some(maps)) = (&self.group, &self.maps) else { return };
        pass.set_bind_group(0, group, &[]);
        pass.set_bind_group(1, maps.group(), &[]);
        pass.set_immediates(0, bytemuck::cast_slice(place));
        pass.draw(0..4, 0..1);
    }
}

/// The card of an engine swapped in, being compiled on a thread.
pub struct Next {
    pub generation: u32,
    made: JoinHandle<Result<Card, String>>,
}

impl Next {
    /// Starts on the engine in use, for the device `card` draws on and the formats it drew into.
    pub fn after(card: &Card) -> Option<Next> {
        let (device, formats) = (card.device.clone(), card.formats());
        let made = std::thread::Builder::new().name("goo-look".into()).spawn(move || Card::new(&device, &formats));
        made.ok().map(|made| Next { generation: link::current().0, made })
    }

    /// Whether it's for an engine that has been swapped again since.
    pub fn stale(&self) -> bool {
        self.generation != link::current().0
    }

    pub fn done(&self) -> bool {
        self.made.is_finished()
    }

    /// The card, waited for. An engine whose look doesn't compile is left for the built-in one.
    pub fn take(self) -> Option<Card> {
        let made = self.made.join().unwrap_or_else(|_| Err("its look's compiling panicked".into()));
        made.inspect_err(|e| refuse(self.generation, e)).ok()
    }
}

/// Leaves the engine of `generation` for the one built in, unless it was swapped since: its look
/// failed with `why`.
pub fn refuse(generation: u32, why: &str) {
    crate::log::line(&format!("goo: the look of engine {generation} doesn't draw: {why}"));
    if link::in_file() && link::current().0 == generation {
        let first = why.lines().next().unwrap_or_default();
        link::install(None, &format!("engine.dll's look doesn't draw: {first}"));
    }
}
