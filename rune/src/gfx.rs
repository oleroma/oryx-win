//! The goo on the graphics card, inside Rune's own frame, as the GPUI Oryx draws it: the same
//! liquid (the GPUI Oryx's runner, `oryx_win::goo`, on the shared engine, filling the frame's own
//! outline), the same frame (`shape::inset_tab_frame`, its tab on `oryx_win::spring`), its
//! distance field worked out the same way (`tiles`, `raster::signed_field`, `smooth_depths`), and
//! the same numbers for the shader (`gel_shader::uniforms`). The shader (`host.wgsl`, the shared
//! look spliced in) is the GPUI Oryx's `goo.hlsl` with its pictures round the goo, drawn straight
//! into Rune's pass: the frame's plate under the deck's pills (slot `SLOT_PLATE`), and the goo with
//! its rim light and the tab's shadow over the panel (slot `SLOT_GOO`), in the GPUI Oryx's order.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use oryx_win::goo::Field;
use oryx_win::raster;
use oryx_win::shape::Point;
use oryx_win::tiles;
use rune::compose::{Compositor, Frame};

use crate::frame::LAYERS;
use crate::goo::{Look, Shared, Stir};

/// How early a frame may come before its step is up: a display's frame early rather than one late.
const SLACK: std::time::Duration = std::time::Duration::from_millis(4);

/// The effect slots' marks: the plate (under the pills) and the goo (over the panel).
pub const SLOT_PLATE: u32 = 7;
pub const SLOT_GOO: u32 = 8;

const HOST: &str = include_str!("host.wgsl");

/// The deepest the glow reaches in from the edge, and how far its depth is rounded where edges
/// meet, in points (the GPUI Oryx's `GLOW_REACH`, `GLOW_ROUNDING`).
const GLOW_REACH: f32 = 60.0;
const GLOW_ROUNDING: f32 = 6.0;

/// How many times a second the goo is drawn anew while it only drifts, and how fast it must move
/// (points a second) to be drawn at the full frame rate (the GPUI Oryx's `GLOW_RATE`, `GOO_QUICK`).
const GLOW_RATE: f32 = 30.0;
const GOO_QUICK: f32 = 24.0;

/// How many bytes of field tiles are kept at most.
const FIELD_TILE_BYTES: usize = 64 << 20;

/// The frame's block in the shader (host.wgsl's `Frame`), in floats.
const FRAME_FLOATS: usize = 7 * 4 + LAYERS * 8 + 7 * 4;

/// The box's place in the pass (host.wgsl's `Place`), in bytes.
const PLACE_BYTES: u32 = 32;

/// What the goo draws at one of its slots.
#[derive(Clone, Copy)]
enum Layer {
    /// The frame's fill, border and the deck's shade, under the pills.
    Plate,
    /// The goo, its rim light and the tab's shadow, over the panel.
    Goo,
}

impl Layer {
    fn at(mark: u32) -> Option<Layer> {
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

/// What lives on one device.
struct Card {
    device: wgpu::Device,
    module: wgpu::ShaderModule,
    goo_layout: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    /// The plate's and the goo's pipelines, per target format.
    draws: HashMap<wgpu::TextureFormat, [wgpu::RenderPipeline; 2]>,
    look_buf: wgpu::Buffer,
    frame_buf: wgpu::Buffer,
    linear: wgpu::Sampler,
    /// The liquid, the dye, the surface and the sparkles.
    maps: [Option<wgpu::Texture>; 4],
    /// The field with Shallows' cover, the depths, the flicker and the columns' tops.
    fields: [Option<wgpu::Texture>; 4],
    group: Option<wgpu::BindGroup>,
}

fn entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None }
}

fn tex_entry(binding: u32, filterable: bool) -> wgpu::BindGroupLayoutEntry {
    entry(
        binding,
        wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
    )
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    entry(
        binding,
        wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
    )
}

fn tex(binding: u32, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(view) }
}

/// The goo's shader: the look spliced in at the host's "// @look" line.
pub fn goo_shader() -> String {
    engine::look::splice(HOST, engine::look::WGSL)
}

impl Card {
    fn new(device: &wgpu::Device, look_floats: usize) -> Card {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("goo"),
            source: wgpu::ShaderSource::Wgsl(goo_shader().into()),
        });
        let goo_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("goo"),
            entries: &[
                uniform_entry(0),
                tex_entry(1, false),
                tex_entry(2, true),
                tex_entry(3, true),
                tex_entry(4, true),
                tex_entry(5, true),
                entry(6, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                tex_entry(7, false),
                uniform_entry(8),
                tex_entry(9, false),
                tex_entry(10, false),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&goo_layout)],
            immediate_size: PLACE_BYTES,
        });
        let buffer = |size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: (size.max(4) * 4) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let sampler = |f: wgpu::FilterMode| {
            device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: f, min_filter: f, ..Default::default() })
        };
        Card {
            device: device.clone(),
            module,
            goo_layout,
            layout,
            draws: HashMap::new(),
            look_buf: buffer(look_floats),
            frame_buf: buffer(FRAME_FLOATS),
            linear: sampler(wgpu::FilterMode::Linear),
            maps: Default::default(),
            fields: Default::default(),
            group: None,
        }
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

    /// Writes `bytes` (`w` × `h` texels of `format`) into `slot`, made anew when its size changed;
    /// true when it was.
    fn put(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        slot: &mut Option<wgpu::Texture>,
        format: wgpu::TextureFormat,
        (w, h): (u32, u32),
        bytes: &[u8],
    ) -> bool {
        let size = wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 };
        let remake = slot.as_ref().is_none_or(|t| t.width() != size.width || t.height() != size.height);
        if remake {
            *slot = Some(device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            }));
        }
        let texel = format.block_copy_size(None).unwrap_or(4);
        if let Some(texture) = slot.as_ref()
            && bytes.len() >= (size.width * size.height * texel) as usize
        {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(size.width * texel),
                    rows_per_image: None,
                },
                size,
            );
        }
        remake
    }

    /// The group binding everything, made again when a texture was.
    /// The group binding everything, made again when a texture was; `chip`: the liquid's maps
    /// on the graphics chip, in place of the ones sent (bound anew each frame: they change as it
    /// steps and regrids).
    fn bind(&mut self, fresh: bool, chip: Option<[&wgpu::Texture; 4]>) {
        if self.group.is_some() && !fresh && chip.is_none() {
            return;
        }
        let views = |all: &[Option<wgpu::Texture>]| -> Option<Vec<wgpu::TextureView>> {
            all.iter().map(|t| t.as_ref().map(|t| t.create_view(&Default::default()))).collect()
        };
        let maps = match chip {
            Some(c) => Some(c.iter().map(|t| t.create_view(&Default::default())).collect()),
            None => views(&self.maps),
        };
        let (Some(maps), Some(fields)) = (maps, views(&self.fields)) else {
            return;
        };
        self.group = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("goo"),
            layout: &self.goo_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.look_buf.as_entire_binding() },
                tex(1, &fields[0]),
                tex(2, &maps[0]),
                tex(3, &maps[1]),
                tex(4, &maps[2]),
                tex(5, &maps[3]),
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(&self.linear) },
                tex(7, &fields[1]),
                wgpu::BindGroupEntry { binding: 8, resource: self.frame_buf.as_entire_binding() },
                tex(9, &fields[2]),
                tex(10, &fields[3]),
            ],
        }));
    }
}

/// The window formats the goo is readied for ahead of the first frame: those Rune draws into
/// while it blends in sRGB, as Oryx keeps it. Any other is readied on its first frame.
const FORMATS: [wgpu::TextureFormat; 2] = [wgpu::TextureFormat::Bgra8Unorm, wgpu::TextureFormat::Rgba8Unorm];

/// A card made at start on the device the window will draw with, for its first frame to take.
static WARM: Mutex<Option<Card>> = Mutex::new(None);

/// At start, on Rune's GPU thread: makes the device a window would take and the goo's pipelines
/// on it, so the driver compiles the shaders now rather than on the first hotkey. A window shown
/// within half a minute takes them as they are; later, the driver's own cache of what it compiled
/// makes the next ones quick. Says how long it took in the log.
pub fn warm() {
    let t0 = Instant::now();
    rune::warm_gpu_with(wgpu::Features::IMMEDIATES, move |device| {
        let t1 = Instant::now();
        let mut card = Card::new(device, engine::look::wgsl_uniforms().len() * 4);
        for f in FORMATS {
            card.draws_for(f);
        }
        *WARM.lock().unwrap() = Some(card);
        // Rune lets an unclaimed warm device go after half a minute; this card goes with it.
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(35));
            WARM.lock().unwrap().take();
        });
        crate::log::line(&format!(
            "warm: device in {:.0} ms, goo shaders in {:.0} ms",
            t1.duration_since(t0).as_secs_f64() * 1000.0,
            t1.elapsed().as_secs_f64() * 1000.0
        ));
    });
}

/// A shape's distance field and its smoothed depths.
type Fields = Arc<(Vec<f32>, Vec<f32>)>;

/// What the field textures were made from: the fields, Shallows' cover, the picture's size, and
/// the line the deck's shade falls from (its bits).
type SentField = (Fields, Option<Arc<Vec<f32>>>, (u32, u32), u32);

/// The frame's distance field and depths in a picture, tile by tile, each tile made once per
/// shape near it, as the GPUI Oryx's `win::shape::fields`.
#[derive(Default)]
struct FieldCache {
    last: Option<(u64, Fields)>,
    tiles: HashMap<u64, (Arc<tiles::Fields>, u64)>,
    uses: u64,
}

impl FieldCache {
    fn fields(&mut self, size: (u32, u32), polygon: &[Point], reach: f32, rounding: u32) -> Fields {
        let parts: Vec<(tiles::Rect, u64)> = tiles::grid(size.0, size.1, (tiles::TILE, tiles::TILE))
            .into_iter()
            .map(|tile| (tile, tiles::field_key(polygon, size, tile, reach, rounding)))
            .collect();
        let key = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            size.hash(&mut hasher);
            for (_, k) in &parts {
                k.hash(&mut hasher);
            }
            hasher.finish()
        };
        if let Some((k, made)) = &self.last
            && *k == key
        {
            return made.clone();
        }
        self.uses += 1;
        let uses = self.uses;
        let n = (size.0 * size.1) as usize;
        let (mut field, mut depths) = (vec![0.0; n], vec![0.0; n]);
        for (tile, k) in &parts {
            let part = match self.tiles.get_mut(k) {
                Some((made, used)) => {
                    *used = uses;
                    made.clone()
                }
                None => {
                    let made = Arc::new(tiles::field_tile(polygon, size, *tile, reach, rounding));
                    self.tiles.insert(*k, (made.clone(), uses));
                    made
                }
            };
            tiles::place(&mut field, size.0, *tile, &part.field);
            tiles::place(&mut depths, size.0, *tile, &part.depths);
        }
        // Over the budget, the ones used longest ago go first.
        let bytes = |f: &tiles::Fields| (f.field.len() + f.depths.len()) * 4;
        let mut total: usize = self.tiles.values().map(|(f, _)| bytes(f)).sum();
        if total > FIELD_TILE_BYTES {
            let mut by_age: Vec<(u64, u64, usize)> =
                self.tiles.iter().map(|(k, (f, used))| (*used, *k, bytes(f))).collect();
            by_age.sort_unstable();
            for (used, k, size) in by_age {
                if total <= FIELD_TILE_BYTES || used == uses {
                    break;
                }
                self.tiles.remove(&k);
                total -= size;
            }
        }
        let made = Arc::new((field, depths));
        self.last = Some((key, made.clone()));
        made
    }
}

/// The left, top, right and bottom of `points`.
fn extent(points: &[Point]) -> (f32, f32, f32, f32) {
    points.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |(l, t, r, b), &(x, y)| {
        (l.min(x), t.min(y), r.max(x), b.max(y))
    })
}

/// The look's uniform block (the engine's WGSL `Goo`, by name) from the GPUI Oryx's numbers for
/// its HLSL shader (`gel_shader::uniforms`, in `goo.hlsl`'s order).
fn look_block(names: &[&str], h: &oryx_win::gel_shader::Uniforms, host: &[f32], out: &mut Vec<f32>) {
    out.clear();
    let of = |name: &str| names.iter().position(|n| *n == name).and_then(|k| host.get(k * 4..k * 4 + 2));
    // How far the liquid's middle in the picture is from where the host has it.
    let off = of("flowK").map_or((0.0, 0.0), |at| (h[14][0] - at[0], h[14][1] - at[1]));
    for (k, name) in names.iter().enumerate() {
        // As Goo lab sets them (`engine::host::Host::uniforms`, worked out with each step), but
        // where the frame is in the picture and what presses it: Oryx's own.
        let set = host.get(k * 4..k * 4 + 4).map(|v| [v[0], v[1], v[2], v[3]]);
        let v: [f32; 4] = match (*name, set) {
            ("flowK", _) => h[14],
            ("fxF", _) => [h[1][0], h[1][1], 0.0, 0.0],
            // Where the tab's pour falls, for Rings under the stream; far off when nothing pours.
            ("surfF", Some(v)) if v[0] > NOWHERE => [v[0] + off.0, v[1] + off.1, 0.0, 0.0],
            (_, Some(v)) => v,
            (n, None) => oryx_look(n, h),
        };
        out.extend_from_slice(&v);
    }
}

/// Left of this many pixels, the host means that nothing presses the liquid.
const NOWHERE: f32 = -1e4;

/// Look uniform `name` as Oryx worked it out itself, before the liquid's first step.
fn oryx_look(name: &str, h: &oryx_win::gel_shader::Uniforms) -> [f32; 4] {
    match name {
        "fxA" => [h[0][0], h[0][1], 0.0, 0.0],
        "fxB" => [h[0][2], 0.0, 0.0, 0.0],
        "fxF" => [h[1][0], h[1][1], 0.0, 0.0],
        "fullness" => [h[1][3], 0.0, 0.0, 0.0],
        "lightCol" => h[2],
        "lamp" => h[3],
        "emitCol" => [h[4][0], h[4][1], h[4][2], 0.0],
        "cloud" => [h[4][3], 0.0, 0.0, 0.0],
        "clr" => [h[5][0], 0.0, 0.0, 0.0],
        "thk" => [h[5][1], h[5][2], 0.0, 0.0],
        "glowOver" => [h[5][3], 0.0, 0.0, 0.0],
        "lqG" => h[6],
        "edgeN" => [h[7][0], h[7][1], 0.0, 0.0],
        "gelM" => [h[7][2], h[7][3], 0.0, 0.0],
        "skinK" => [h[8][0], h[8][1], 0.0, 0.0],
        "surfF" => [h[8][2], h[8][3], 0.0, 0.0],
        "surf" => h[9],
        "surfM" => [h[10][0], h[10][1], h[10][2], 0.0],
        "flowAge" => [h[10][3], 0.0, 0.0, 0.0],
        "surfK" => [h[11][0], h[11][1], 0.0, 0.0],
        "liqK" => [h[11][2], h[11][3], 0.0, 0.0],
        "surfD" => h[12],
        "surfW" => h[13],
        "flowK" => h[14],
        "flowS" => [h[15][0], h[15][1], 0.0, 0.0],
        "shoal" => [h[15][2], 0.0, 0.0, 0.0],
        "mapSmooth" => [h[15][3], 0.0, 0.0, 0.0],
        "flake" => [h[18][0], h[18][1], h[18][2], 0.0],
        "hgtK" => [h[19][0], h[19][1], 0.0, 0.0],
        "glw" => h[24],
        "wdy" => [h[25][0], 0.0, 0.0, 0.0],
        _ => [0.0; 4],
    }
}

/// The liquid's text as last drawn: its lines (text, left, middle), the frame's box (points)
/// and the scale.
type TextDrawn = (crate::words::Lying, (f32, f32), f32);

/// The frame's block (host.wgsl's `Frame`).
struct FrameBlock<'a> {
    numbers: &'a oryx_win::gel_shader::Uniforms,
    lights: &'a [raster::Light],
    reach: f32,
    furthest: f32,
    relief: bool,
    look: &'a Look,
    origin: (f32, f32),
    scale: f32,
}

impl FrameBlock<'_> {
    fn floats(&self) -> Vec<f32> {
        let h = self.numbers;
        let (s, o) = (self.scale, self.origin);
        let x = |v: f32| (v - o.0) * s;
        let y = |v: f32| (v - o.1) * s;
        let rim = &self.look.rim;
        let back = self.look.back;
        let mut out = Vec::with_capacity(FRAME_FLOATS);
        out.extend_from_slice(&h[23]);
        out.extend_from_slice(&[h[0][3], h[1][2], h[21][0], h[21][1]]);
        out.extend_from_slice(&[h[21][2], h[21][3], 0.0, 0.0]);
        out.extend_from_slice(&h[20]);
        out.extend_from_slice(&h[22]);
        out.extend_from_slice(&h[16]);
        out.extend_from_slice(&h[17]);
        let mut light = [0.0; LAYERS * 8];
        let n = self.lights.len().min(LAYERS);
        for (i, l) in self.lights.iter().take(n).enumerate() {
            light[i * 8..i * 8 + 4].copy_from_slice(&[l.color.r, l.color.g, l.color.b, l.color.a]);
            light[i * 8 + 4..i * 8 + 6].copy_from_slice(&[l.spread, l.blur]);
        }
        out.extend_from_slice(&light);
        out.extend_from_slice(&[n as f32, self.reach, self.furthest, if self.relief { 1.0 } else { 0.0 }]);
        out.extend_from_slice(&rim.line);
        out.extend_from_slice(&[back[0], back[1], back[2], 1.0]);
        out.extend_from_slice(&[y(rim.shade.0), rim.shade.1 * s, rim.shade.2, crate::frame::hairline(s)]);
        let on = rim.outer.1 > 0.0 && rim.outer.2 > 0.0;
        out.extend_from_slice(&[y(rim.outer.0), rim.outer.1, rim.outer.2 * s, if on { 1.0 } else { 0.0 }]);
        let [l, t, r, b] = rim.panel;
        out.extend_from_slice(&[x(l), y(t), x(r), y(b)]);
        out.extend_from_slice(&[rim.panel_radius * s, 0.0, 0.0, 0.0]);
        out
    }
}

/// Moves the tab on, fits the liquid to the frame, and draws it; Rune draws everything else.
pub struct GooPaint {
    shared: Arc<Shared>,
    names: Vec<&'static str>,
    look_u: Vec<f32>,
    card: Option<Card>,
    /// The tab's way from pill to pill, and the row it was last aimed in.
    spring: oryx_win::spring::TabSpring,
    tab_top: Option<f32>,
    /// The liquid as it's drawn now, and since when it has been drawn at its rate.
    shown: Arc<Field>,
    since: Instant,
    shown_secs: f32,
    fields: FieldCache,
    /// What the field textures were last made from, so unchanged ones aren't sent again.
    sent_field: Option<SentField>,
    sent_maps: Option<Arc<oryx_win::liquid::Maps>>,
    /// The liquid on the graphics chip, on the device the frame draws with.
    chip: Option<crate::chip::Chip>,
    /// The text last drawn as the liquid's text cover: its lines, the box (points) and scale.
    text_drawn: Option<TextDrawn>,
    /// The format and blending the goo last drew into, for the log.
    target: Option<(wgpu::TextureFormat, bool)>,
}

impl GooPaint {
    pub fn new(shared: Arc<Shared>) -> GooPaint {
        GooPaint {
            shared,
            names: engine::look::wgsl_uniforms(),
            look_u: Vec::new(),
            card: None,
            spring: Default::default(),
            tab_top: None,
            shown: Default::default(),
            since: Instant::now(),
            shown_secs: 0.0,
            fields: FieldCache::default(),
            sent_field: None,
            sent_maps: None,
            chip: None,
            text_drawn: None,
            target: None,
        }
    }

    /// The frame as the GPUI Oryx's `render_launcher` works it out this frame, in window points:
    /// the tab moved on by its spring, the liquid pushing back; and the liquid fitted to it and
    /// told what happened. None when there's no room for it.
    fn frame(&mut self, look: &Look, stirs: &[Stir], dt: f32, scale: f32) -> Option<Vec<Point>> {
        let [pl, pt, width] = look.panel;
        let (well_top, well_bottom) = look.well;
        let liquid = &look.physics;
        let body = liquid.body;
        let pill = look.pill.map(|(l, r, t)| (l - pl, r - pl, t - pt));
        let switched = stirs.iter().any(|s| matches!(s, Stir::Switched(..)));
        let top = pill.map(|(_, _, t)| t);
        self.spring.set_rim_lobes(look.lobes);
        let how = oryx_win::spring::TabMove::new(switched, top == self.tab_top);
        self.spring.aim(pill.map(|(l, r, _)| (l, r)), how, look.slid);
        self.tab_top = top;
        // The liquid inside pushes the tab back as it sloshes.
        let (along, flat) = self.shown.push;
        self.spring.liquid(along, flat, dt, &body, look.pill_height);
        self.spring.step(dt, &body);
        let inset = look.inset;
        let (radius, fillet, round) = (look.radius, look.fillet, look.round);
        let tab = pill.and_then(|(left, right, top)| {
            // A tab clear of the frame's corner stays clear of it, so its curve into the frame
            // never flips to a flush side and back as it lands.
            let clear = radius.min((well_bottom - well_top) / 2.0).max(0.0) + fillet;
            let (low, high) = (inset, width - inset);
            let bounds = (
                if left - low >= clear { low + clear } else { low },
                if high - right >= clear { high - clear } else { high },
            );
            let (left, right) = self.spring.drawn(&body, look.pill_height, round * 2.0, bounds)?;
            Some((left, right, top))
        });
        let well =
            oryx_win::shape::inset_tab_frame(width, (well_top, well_bottom), tab, (radius, fillet), round, inset);
        if well.len() < 3 {
            return None;
        }
        let (l, t, r, b) = extent(&well);
        let shape: Vec<Point> = well.iter().map(|&(x, y)| (x - l, y - t)).collect();
        let at = (look.screen.0 + pl + l, look.screen.1 + pt + t);
        let one_line = (b - t) - look.extra;
        let from = (pl + l, pt + t);
        let mut goo = self.shared.goo.lock().unwrap();
        goo.set_physics(look.physics);
        goo.set_engine(&look.engine);
        goo.fit(&shape, at, (one_line / 2.0).max(4.0));
        // The text on the liquid, from the frame's box's top left, drawn as Goo lab gives it.
        let lying = crate::words::Lying {
            lines: look.text.lines.iter().map(|(t, x, y, size)| (t.clone(), x - from.0, y - from.1, *size)).collect(),
            boxes: look.text.boxes.iter().map(|&[x, y, w, h]| [x - from.0, y - from.1, w, h]).collect(),
            parts: look.text.parts.iter().map(|&([x, y, w, h], c)| ([x - from.0, y - from.1, w, h], c)).collect(),
        };
        let key = (lying, (r - l, b - t), scale);
        if self.text_drawn.as_ref() != Some(&key) {
            let (tw, th, cover) = crate::words::cover(&key.0, key.1, scale);
            let parts = crate::words::parts(&key.0, scale);
            goo.text(tw, th, cover, scale, parts);
            self.text_drawn = Some(key);
        }
        for stir in stirs {
            match *stir {
                Stir::Typed(added) => goo.typed((look.caret.0 - from.0, look.caret.1 - from.1), added),
                Stir::Burst => goo.burst(),
                Stir::Switched(forward, tint) => {
                    let at = pill.map_or(((r - l) / 2.0, (b - t) / 2.0), |(left, right, top)| {
                        ((left + right) / 2.0 - l, top + look.pill_height / 2.0 - t)
                    });
                    goo.switch(forward, at, tint);
                }
            }
        }
        // While something's worked on or written, the liquid is kept stirred.
        match look.glow.now {
            crate::frame::Glow::Writing => goo.keep_stirred(0.35),
            crate::frame::Glow::Waiting => goo.keep_stirred(0.15),
            _ => {}
        }
        goo.keep_alive();
        // The liquid steps on its own thread; it's drawn anew at its frame rate while it runs fast,
        // and no more often than the glow while it only drifts.
        let fps = goo.physics().fps.max(GLOW_RATE);
        let rate = if self.shown.quick > GOO_QUICK { fps } else { GLOW_RATE };
        if self.shown_secs > 3600.0 {
            self.since = Instant::now();
            self.shown_secs = 0.0;
        }
        let secs = (self.since.elapsed().as_secs_f32() * rate).floor() / rate;
        let newest = goo.field();
        drop(goo);
        let regrid =
            (newest.width, newest.height, newest.cell) != (self.shown.width, self.shown.height, self.shown.cell);
        if secs > self.shown_secs || regrid || self.shown.maps.is_none() {
            self.shown = newest;
            self.shown_secs = secs;
            // The sound follows how the liquid churns (a click held on by its eddies).
            *self.shared.churn.lock().unwrap() = Some(self.shown.churn);
        }
        Some(well.into_iter().map(|(x, y)| (x + pl, y + pt)).collect())
    }

    /// Sends this frame's textures and numbers to the card; true when there's goo to draw.
    #[allow(clippy::too_many_arguments)]
    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        look: &Look,
        polygon: &[Point],
        origin: (f32, f32),
        scale: f32,
        (pw, ph): (u32, u32),
    ) -> bool {
        let shown = self.shown.clone();
        let Some(maps) = shown.maps.clone() else { return false };
        if shown.cells.is_empty() {
            return false;
        }
        // The frame in the picture's pixels, its field and depths, as the GPUI Oryx's.
        let placed: Vec<Point> =
            polygon.iter().map(|&(x, y)| ((x - origin.0) * scale, (y - origin.1) * scale)).collect();
        let rounding = (GLOW_ROUNDING * scale).round() as u32;
        let reach = GLOW_REACH * scale * raster::DEEPEST + rounding as f32 * 2.0 + 1.0;
        let made = self.fields.fields((pw, ph), &placed, reach, rounding);
        let (l, t, r, b) = extent(&placed);
        let cell = (shown.cell * scale, shown.cell * scale);
        let place = oryx_win::gel_shader::Place { bounds: (l, t, r, b), scale, half: shown.half * cell.1 };
        let mut numbers = oryx_win::gel_shader::uniforms(&maps, &maps.gel, place, (pw, ph));
        // On the graphics chip the look reads the chip's own maps: its grid as it is now.
        // Its 4th map is the sparkles' glints (engine 0.48.0: real ones, no longer a 1x1
        // placeholder), at the glint grid's cells and cell size.
        let chip = self.chip.as_ref().filter(|_| maps.chip).and_then(|c| c.maps().map(|m| (m, c.grid(), c.glint_grid())));
        if let Some((_, grid, [cols, rows, cell])) = chip {
            numbers[16] = grid;
            numbers[17] = [cols, rows, cell, 0.0];
        }
        let shoal = maps.shoal.as_ref().map(|s| oryx_win::shallows::pixels(s, pw, ph, (l, t), scale));
        // The rim's light: its layers, how far it reaches, and its flicker.
        let lights = lights_of(look, scale);
        let light_reach = lights.iter().map(raster::Light::reach).fold(0.0, f32::max).min(GLOW_REACH * scale);
        let relief = raster::Relief { amount: look.glow.style.flicker, field: shown.clone(), origin: (l, t), cell };
        let flicker = relief.amount > 0.0 && !lights.is_empty();
        let Some(card) = self.card.as_mut() else { return false };
        let mut fresh = false;
        // The maps, when the liquid stepped (the chip's are its own).
        if chip.is_none() && self.sent_maps.as_ref().is_none_or(|m| !Arc::ptr_eq(m, &maps)) {
            fresh |= put_maps(device, queue, card, &maps);
            self.sent_maps = Some(maps.clone());
        }
        // The field with Shallows' cover, the depths and the columns' tops, when the frame or
        // what lies on it changed.
        let from = (look.rim.shade.0 - origin.1) * scale;
        let same = self.sent_field.as_ref().is_some_and(|(was, cover, size, at)| {
            Arc::ptr_eq(was, &made)
                && *size == (pw, ph)
                && *at == from.to_bits()
                && match (cover, &shoal) {
                    (None, None) => true,
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    _ => false,
                }
        });
        if !same {
            let n = (pw * ph) as usize;
            let cover = shoal.as_deref().filter(|c| c.len() >= n);
            let field: Vec<f32> = (0..n).flat_map(|i| [made.0[i], cover.map_or(0.0, |c| c[i])]).collect();
            fresh |= Card::put(
                device,
                queue,
                &mut card.fields[0],
                wgpu::TextureFormat::Rg32Float,
                (pw, ph),
                bytemuck::cast_slice(&field),
            );
            fresh |= Card::put(
                device,
                queue,
                &mut card.fields[1],
                wgpu::TextureFormat::R32Float,
                (pw, ph),
                bytemuck::cast_slice(&made.1),
            );
            // Where the deck's shade falls from down each column: where the shape starts.
            let tops = column_tops(&made.0, (pw as usize, ph as usize));
            fresh |= Card::put(
                device,
                queue,
                &mut card.fields[3],
                wgpu::TextureFormat::Rg32Float,
                (pw, 1),
                bytemuck::cast_slice(&tops),
            );
            self.sent_field = Some((made.clone(), shoal.clone(), (pw, ph), from.to_bits()));
        }
        let ((across, down), relief_px, deepest) = relief_pixels(flicker.then_some(&relief), (pw, ph));
        fresh |= Card::put(
            device,
            queue,
            &mut card.fields[2],
            wgpu::TextureFormat::Rg32Float,
            (across as u32, down as u32),
            bytemuck::cast_slice(&relief_px),
        );
        card.bind(fresh, chip.map(|(m, _, _)| m));
        look_block(&self.names, &numbers, &shown.look, &mut self.look_u);
        let block = FrameBlock {
            numbers: &numbers,
            lights: &lights,
            reach: light_reach,
            furthest: light_reach * deepest,
            relief: flicker,
            look,
            origin,
            scale,
        };
        queue.write_buffer(&card.look_buf, 0, bytemuck::cast_slice(&self.look_u));
        queue.write_buffer(&card.frame_buf, 0, bytemuck::cast_slice(&block.floats()));
        card.group.is_some()
    }
}

/// The rim light's layers now that show, in the picture's pixels.
fn lights_of(look: &Look, scale: f32) -> Vec<raster::Light> {
    look.glow
        .layers(Instant::now())
        .iter()
        .filter(|l| l.color[3] > 0.0)
        .map(|l| raster::Light {
            spread: l.spread * scale,
            blur: l.blur * scale,
            color: raster::Rgba { r: l.color[0], g: l.color[1], b: l.color[2], a: l.color[3] },
        })
        .collect()
}

/// Sends the liquid's maps to the card, an empty one for any that's short; true when a texture
/// was made anew.
fn put_maps(device: &wgpu::Device, queue: &wgpu::Queue, card: &mut Card, maps: &oryx_win::liquid::Maps) -> bool {
    let still = oryx_win::gel_shader::STILL;
    let grid = (maps.cols.max(1), maps.rows.max(1));
    let glints = (maps.glint_cols.max(1), maps.glint_rows.max(1));
    let sources: [(&[u32], (u32, u32), u32); 4] =
        [(&maps.liquid, grid, still), (&maps.ink, grid, 0), (&maps.height, grid, still), (&maps.glints, glints, 0)];
    let mut fresh = false;
    for (k, (data, size, none)) in sources.into_iter().enumerate() {
        let n = (size.0 * size.1) as usize;
        let filled;
        let words: &[u32] = if data.len() >= n {
            &data[..n]
        } else {
            filled = vec![none; n];
            &filled
        };
        fresh |= Card::put(device, queue, &mut card.maps[k], wgpu::TextureFormat::Bgra8Unorm, size, bytemuck::cast_slice(words));
    }
    fresh
}

/// Where the deck's shade falls from down each column of a `w` × `h` field: where the shape
/// starts, the tab's top over the tab as the input's over the input, so the tab and the input
/// are one shape with no line where they meet (Olex 2026-12-17: "very very subtle line
/// separating tab area and input field ... we want completely seamless area"; the shade had
/// started again at the deck's line `from` across the tab, inside the shape); with the shape's
/// first row, or 0 and -1 for a column it misses.
fn column_tops(field: &[f32], (w, h): (usize, usize)) -> Vec<f32> {
    (0..w)
        .flat_map(|x| match (0..h).find(|&y| field[y * w + x] > -0.5) {
            Some(first) => {
                let top = first as f32 + 0.5 - field[first * w + x].clamp(-0.5, 1.0);
                [top, first as f32]
            }
            None => [0.0, -1.0],
        })
        .collect()
}

/// The light's flicker every 4 px (`raster::ReliefGrid`), none when it doesn't flicker: the
/// grid's size, its brightness and depth pairs, and the deepest it reaches.
fn relief_pixels(relief: Option<&raster::Relief>, (pw, ph): (u32, u32)) -> ((usize, usize), Vec<f32>, f32) {
    const STEP: usize = 4;
    let (across, down) = (pw as usize / STEP + 2, ph as usize / STEP + 2);
    let Some(relief) = relief else { return ((across, down), vec![1.0; across * down * 2], 1.0) };
    let mut deepest = 1.0f32;
    let pixels = (0..across * down)
        .flat_map(|i| {
            let (bright, deep) = relief.at(((i % across) * STEP) as f32, ((i / across) * STEP) as f32);
            deepest = deepest.max(deep);
            [bright, deep]
        })
        .collect();
    ((across, down), pixels, deepest)
}

impl<St: 'static> Compositor<St> for GooPaint {
    fn features(&self) -> wgpu::Features {
        wgpu::Features::IMMEDIATES
    }

    fn render(&mut self, f: &mut Frame<'_, St>) {
        let shared = self.shared.clone();
        if shared.gpu.lock().unwrap().is_none() {
            let info = f.device.adapter_info();
            let gpu = format!("{} ({:?})", info.name, info.backend);
            crate::log::line(&format!("gpu: {gpu}"));
            *shared.gpu.lock().unwrap() = Some(gpu);
        }
        let Some(slot) = f.effect_slot(SLOT_GOO) else { return f.draw_ui() };
        let [sx, sy, sw, sh] = slot.rect;
        let scale = slot.scale.max(0.5);
        let size = ((sw.ceil() as u32).max(1), (sh.ceil() as u32).max(1));
        let origin = (sx / scale, sy / scale);
        let t0 = Instant::now();
        // The row's slide is taken once: the next frame's is only what slid after this one.
        let look = {
            let mut look = shared.look.lock().unwrap();
            let now = look.clone();
            look.slid = 0.0;
            now
        };
        let stirs = std::mem::take(&mut *shared.stirs.lock().unwrap());
        let dt = (f.dt as f32).clamp(0.0, 0.1);
        let polygon = self.frame(&look, &stirs, dt, scale);
        let (device, queue) = (f.device, f.queue);
        if self.card.as_ref().is_none_or(|c| c.device != *device) {
            let warm = WARM.lock().unwrap().take().filter(|c| c.device == *device);
            crate::log::line(if warm.is_some() {
                "frame: took the goo made at start"
            } else {
                "frame: no goo from start on this device, making it now"
            });
            self.card = Some(warm.unwrap_or_else(|| Card::new(device, self.names.len() * 4)));
            self.sent_field = None;
            self.sent_maps = None;
        }
        // The liquid on the graphics chip: the steps the goo's thread made, run here, and what
        // they did handed back to it.
        if self.chip.as_ref().is_none_or(|c| c.device() != device) {
            self.chip = Some(crate::chip::Chip::new(device));
        }
        if let Some(chip) = self.chip.as_mut() {
            let mut goo = shared.goo.lock().unwrap();
            goo.set_chip(true);
            chip.set_vals(&look.engine);
            let fed = goo.take_fed();
            chip.run(queue, &fed, &goo);
        }
        let drawn = polygon.is_some_and(|p| self.upload(device, queue, &look, &p, origin, scale, size));
        let Some(card) = self.card.as_mut() else { return f.draw_ui() };
        let target = &mut self.target;
        let clear = f.rt.clear_color();
        f.ui.set_fade_stops(f.rt.fade_stops());
        f.ui.prepare(device, queue, &mut f.rt.text.atlas, &f.rt.instances, f.size);
        f.ui.draw_with(f.encoder, f.target, clear, &mut |pass, site| {
            let Some(layer) = Layer::at(site.mark) else { return };
            if !drawn {
                return;
            }
            if *target != Some((site.format, site.srgb_blend)) {
                *target = Some((site.format, site.srgb_blend));
                crate::log::line(&format!("frame: goo drawn into {:?}, sRGB blend {}", site.format, site.srgb_blend));
            }
            let [x, y, _, _] = site.instance.rect;
            let place = [
                x - site.origin[0],
                y - site.origin[1],
                size.0 as f32,
                size.1 as f32,
                site.size[0] as f32,
                site.size[1] as f32,
                if site.srgb_blend { 1.0 } else { 0.0 },
                0.0,
            ];
            pass.set_pipeline(&card.draws_for(site.format)[layer as usize]);
            pass.set_bind_group(0, card.group.as_ref(), &[]);
            pass.set_immediates(0, bytemuck::cast_slice(&place));
            pass.draw(0..4, 0..1);
        });
        *shared.work_ms.lock().unwrap() = t0.elapsed().as_secs_f32() * 1000.0;
        *shared.drawn.lock().unwrap() = Some(Instant::now());
    }

    fn release_gpu(&mut self) {
        self.card = None;
        self.chip = None;
    }

    fn animating(&self) -> bool {
        // While the launcher shows, a frame is drawn each governor's step, the view built again
        // only when it changed: the goo moves on here. Between steps the window rests; the
        // launcher's poll wakes it for the next.
        if !self.shared.showing.load(std::sync::atomic::Ordering::Relaxed) {
            return false;
        }
        let step = *self.shared.step.lock().unwrap();
        self.shared.drawn.lock().unwrap().is_none_or(|d| d.elapsed() + SLACK >= step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Settings → Animation's "Rings under the stream" did nothing: the place the tab pours at was
    /// always written over with "nowhere".
    #[test]
    fn rings_are_where_the_tab_pours() {
        let names = ["flowK", "surfF"];
        let mut h: oryx_win::gel_shader::Uniforms = [[0.0; 4]; _];
        (h[8][2], h[8][3]) = (-1e5, -1e5);
        h[14] = [120.0, 50.0, 20.0, 1.0];
        let mut out = Vec::new();
        let mut rings = |host: [f32; 8]| {
            look_block(&names, &h, &host, &mut out);
            [out[4], out[5]]
        };
        assert_eq!(rings([100.0, 40.0, 20.0, 0.0, 30.0, 35.0, 0.0, 0.0]), [50.0, 45.0]);
        assert_eq!(rings([100.0, 40.0, 20.0, 0.0, -1e5, -1e5, 0.0, 0.0]), [-1e5, -1e5], "nothing pours");
    }

    #[test]
    fn column_tops_start_where_the_shape_does() {
        // A 2 × 3 field: column 0 is inside from row 1 (half a pixel in), column 1 never.
        let outside = -1.0;
        let field = [outside, outside, 0.0, outside, 1.0, outside];
        assert_eq!(column_tops(&field, (2, 3)), vec![1.5, 1.0, 0.0, -1.0]);
    }

    #[test]
    fn the_shade_falls_from_the_tabs_top_with_no_line_where_it_meets_the_input() {
        // Olex 2026-12-17: "very very subtle line separating tab area and input field". A tab
        // (columns 1 and 2, from row 0) over an input (every column, from row 4): the shade
        // starts at each column's own top, so it runs on down the tab into the input unbroken.
        let (w, h) = (4usize, 8usize);
        let field: Vec<f32> = (0..w * h)
            .map(|k| {
                let (x, y) = (k % w, k / w);
                if y >= 4 || (1..3).contains(&x) { 1.0 } else { -1.0 }
            })
            .collect();
        let tops = column_tops(&field, (w, h));
        assert_eq!(tops[2], -0.5, "over the tab from its top");
        assert_eq!(tops[0], 3.5, "beside it from the input's");
    }
}
