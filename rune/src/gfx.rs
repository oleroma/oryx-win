//! The goo on the graphics card, inside Rune's own frame: each frame the engine's host part moves
//! the liquid on, its maps go to textures, the shared look (`engine::look::WGSL`, spliced into
//! `host.wgsl`) draws the input's frame (the well and the chosen pill's tab, `frame.rs`) with its
//! glow into a texture of its own, and the compositor paints that texture at the effect slot. No
//! copy back to the processor, no second device. The tab goes from pill to pill on the GPUI Oryx's
//! spring (`oryx_win::spring`), stepped here, a frame at a time.
//!
//! The same pattern as Goo lab's `gfx.rs` (oleroma/modules engine/lab): drawing stays in each app.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use engine::host::Shown;
use rune::compose::{Compositor, Frame};

use crate::frame::{self, Frame as Shell};
use crate::goo::{Shared, Stir};

/// How early a frame may come before its step is up: a display's frame early rather than one late.
const SLACK: std::time::Duration = std::time::Duration::from_millis(4);

/// The effect slot's mark.
pub const SLOT: u32 = 7;

const HOST: &str = include_str!("host.wgsl");

/// Paints the picture (premultiplied, sRGB-encoded) over what Rune drew under the slot.
const PAINT: &str = r#"
struct Place { rect: vec4<f32>, viewport: vec2<f32>, encoded: f32, pad: f32 }
var<immediate> place: Place;
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var nearest: sampler;

struct Out { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }

@vertex
fn vs(@builtin(vertex_index) i: u32) -> Out {
    let corner = vec2<f32>(f32(i & 1u), f32(i >> 1u));
    let at = (place.rect.xy + corner * place.rect.zw) / place.viewport * 2.0 - 1.0;
    return Out(vec4<f32>(at.x, -at.y, 0.0, 1.0), corner);
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    let c = textureSample(image, nearest, in.uv);
    if (place.encoded > 0.5) { return c; }
    // A linear target encodes on write: decode the colour, keeping it premultiplied.
    let a = max(c.a, 1e-4);
    return vec4<f32>(pow(c.rgb / a, vec3<f32>(2.2)) * c.a, c.a);
}
"#;

/// What lives on one device.
struct Card {
    device: wgpu::Device,
    goo: wgpu::RenderPipeline,
    goo_layout: wgpu::BindGroupLayout,
    look_buf: wgpu::Buffer,
    dot_buf: wgpu::Buffer,
    frame_buf: wgpu::Buffer,
    linear: wgpu::Sampler,
    nearest: wgpu::Sampler,
    maps: [Option<wgpu::Texture>; 5],
    goo_group: Option<wgpu::BindGroup>,
    picture: Option<(wgpu::Texture, wgpu::TextureView, wgpu::BindGroup)>,
    paint_module: wgpu::ShaderModule,
    paint_layout: wgpu::BindGroupLayout,
    paint: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
}

const PICTURE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The frame's block in the shader: the frame, then the glow's layers and their count.
const FRAME_FLOATS: usize = frame::FLOATS + frame::LAYERS * 8 + 4 + frame::RIM_FLOATS;

fn entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None }
}

fn tex_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    entry(
        binding,
        wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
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
    fn new(device: &wgpu::Device, look_floats: usize, dot_floats: usize) -> Card {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("goo"),
            source: wgpu::ShaderSource::Wgsl(goo_shader().into()),
        });
        let goo_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("goo"),
            entries: &[
                uniform_entry(0),
                uniform_entry(1),
                tex_entry(2),
                tex_entry(3),
                tex_entry(4),
                tex_entry(5),
                entry(6, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                tex_entry(7),
                uniform_entry(8),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&goo_layout)],
            immediate_size: 0,
        });
        let goo = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("goo"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(PICTURE.into())],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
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
        let paint_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("paint"),
            entries: &[tex_entry(0), entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering))],
        });
        Card {
            device: device.clone(),
            goo,
            goo_layout,
            look_buf: buffer(look_floats),
            dot_buf: buffer(dot_floats),
            frame_buf: buffer(FRAME_FLOATS),
            linear: sampler(wgpu::FilterMode::Linear),
            nearest: sampler(wgpu::FilterMode::Nearest),
            maps: Default::default(),
            goo_group: None,
            picture: None,
            paint_module: device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("paint"),
                source: wgpu::ShaderSource::Wgsl(PAINT.into()),
            }),
            paint_layout,
            paint: HashMap::new(),
        }
    }

    fn paint_for(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> &wgpu::RenderPipeline {
        let (module, bgl) = (&self.paint_module, &self.paint_layout);
        self.paint.entry(format).or_insert_with(|| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(bgl)],
                immediate_size: 32,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("paint"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs"),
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
    }

    /// The engine's maps onto the card, the textures made anew when a size changed.
    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, maps: &[engine::host::Map; 5]) {
        let mut fresh = self.goo_group.is_none();
        for (k, m) in maps.iter().enumerate() {
            let size = wgpu::Extent3d { width: m.w.max(1), height: m.h.max(1), depth_or_array_layers: 1 };
            let remake = self.maps[k].as_ref().is_none_or(|t| t.width() != size.width || t.height() != size.height);
            if remake {
                self.maps[k] = Some(device.create_texture(&wgpu::TextureDescriptor {
                    label: None,
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                }));
                fresh = true;
            }
            if m.rgba.len() >= (size.width * size.height * 4) as usize {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: self.maps[k].as_ref().unwrap(),
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &m.rgba,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(size.width * 4),
                        rows_per_image: None,
                    },
                    size,
                );
            }
        }
        if fresh {
            let views: Vec<wgpu::TextureView> =
                (0..5).map(|k| self.maps[k].as_ref().unwrap().create_view(&Default::default())).collect();
            self.goo_group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("goo"),
                layout: &self.goo_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.look_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: self.dot_buf.as_entire_binding() },
                    tex(2, &views[0]),
                    tex(3, &views[1]),
                    tex(4, &views[2]),
                    tex(5, &views[3]),
                    wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(&self.linear) },
                    tex(7, &views[4]),
                    wgpu::BindGroupEntry { binding: 8, resource: self.frame_buf.as_entire_binding() },
                ],
            }));
        }
    }

    /// The picture's texture, `w` × `h` device px, and the group that paints it.
    fn picture(&mut self, device: &wgpu::Device, w: u32, h: u32) {
        if self.picture.as_ref().is_some_and(|(t, _, _)| t.width() == w && t.height() == h) {
            return;
        }
        let t = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("picture"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: PICTURE,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = t.create_view(&Default::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.paint_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.nearest) },
            ],
        });
        self.picture = Some((t, view, group));
    }
}

/// The surface formats the paint is readied for ahead of the first frame.
const FORMATS: [wgpu::TextureFormat; 4] = [
    wgpu::TextureFormat::Bgra8Unorm,
    wgpu::TextureFormat::Bgra8UnormSrgb,
    wgpu::TextureFormat::Rgba8Unorm,
    wgpu::TextureFormat::Rgba8UnormSrgb,
];

/// A card made at start on the device the window will draw with, for its first frame to take.
static WARM: Mutex<Option<Card>> = Mutex::new(None);

/// At start, on Rune's GPU thread: makes the device a window would take and the goo's pipelines
/// on it, so the driver compiles the shaders now rather than on the first hotkey. A window shown
/// within half a minute takes them as they are; later, the driver's own cache of what it compiled
/// makes the next ones quick. Says how long it took in the log.
pub fn warm() {
    let t0 = Instant::now();
    rune::warm_gpu_with(wgpu::Features::IMMEDIATES, move |device| {
        let names = engine::look::wgsl_uniforms();
        let host = engine::host::Host::default();
        let shape = engine::host::Shape { cx: 352.0, cy: 40.0, hx: 340.0, hy: 28.0, rc: 12.0 };
        let mut u = Vec::new();
        host.uniforms(&names, &shape, &Shown { x: shape.cx, y: shape.cy, pointer: None }, &mut u);
        let look = names.len() * 4;
        let t1 = Instant::now();
        let mut card = Card::new(device, look, u.len() - look);
        for f in FORMATS {
            card.paint_for(device, f);
        }
        *WARM.lock().unwrap() = Some(card);
        // Rune lets an unclaimed warm device go after half a minute; this card goes with it. The
        // driver keeps what it compiled on disk for this exe, so a later first frame still finds
        // the shaders compiled.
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

/// The dot's block (host.wgsl's `Dot`) made for a box whose half is `was` (device px), set to a
/// dome over `half` instead: the well's thickness, as the GPUI Oryx's goo rises over, while the
/// liquid fills the box with the tab (its half the box's). The skin's shell keeps its share.
fn patch_half(dot: &mut [f32], was: f32, half: f32) {
    if dot.len() < 32 || was <= 0.0 {
        return;
    }
    dot[17] *= half / was;
    dot[30] = half;
}

/// Moves the liquid on, draws it, and paints it at the slot; Rune draws everything else.
pub struct GooPaint {
    shared: Arc<Shared>,
    names: Vec<&'static str>,
    uniforms: Vec<f32>,
    card: Option<Card>,
    /// What the text's cover picture was made for: the text, the pixel density and the well.
    words: Option<(String, u32, (u32, u32))>,
    /// The tab's way from pill to pill, and the pill it was last aimed at.
    spring: oryx_win::spring::TabSpring,
    aimed: Option<(f32, f32, f32)>,
    /// Where the well was, for the liquid to feel it move.
    was: Option<(f32, f32)>,
}

impl GooPaint {
    pub fn new(shared: Arc<Shared>) -> GooPaint {
        GooPaint {
            shared,
            names: engine::look::wgsl_uniforms(),
            uniforms: Vec::new(),
            card: None,
            words: None,
            spring: Default::default(),
            aimed: None,
            was: None,
        }
    }

    /// Where the tab is drawn this frame: its spring stepped on by `dt`.
    fn tab(&mut self, look: &crate::goo::Look, switched: bool, dt: f32) -> Option<(f32, f32, f32)> {
        let liquid = &look.physics;
        let body = liquid.body;
        let top = look.pill.map(|(_, _, t)| t);
        let same_row = top == self.aimed.map(|(_, _, t)| t);
        self.spring.aim(look.pill.map(|(l, r, _)| (l, r)), switched, same_row, look.slid);
        self.aimed = look.pill;
        self.spring.step(dt, &body, liquid.viscosity, liquid.compress);
        let [left, wt, right, wb] = look.well;
        let r = look.radius.min((wb - wt) / 2.0).max(0.0);
        let clear = r + look.fillet;
        look.pill.and_then(|(pl, pr, top)| {
            let bounds = (
                if pl - left >= clear { left + clear } else { left },
                if right - pr >= clear { right - clear } else { right },
            );
            let (l, r) = self.spring.drawn(&body, look.pill_height, look.round * 2.0, bounds)?;
            Some((l, r, top))
        })
    }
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
        let Some(slot) = f.effect_slot(SLOT) else { return f.draw_ui() };
        let [sx, sy, sw, sh] = slot.rect;
        let scale = slot.scale.max(0.5);
        let (pw, ph) = ((sw.ceil() as u32).max(1), (sh.ceil() as u32).max(1));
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
        let switched = stirs.iter().any(|s| matches!(s, Stir::Switched(..)));
        let tab = self.tab(&look, switched, dt);
        let fr = Shell { well: look.well, radius: look.radius, tab, round: look.round, fillet: look.fillet };
        let (cx, cy, hx, hy) = fr.middle();
        // The liquid fills the frame's box, the tab's height and all, as the GPUI Oryx's does,
        // in the picture's points; its dome rises over the well's thickness (`patch_half`).
        let [_, well_top, _, well_bottom] = look.well;
        let top = fr.tab().map_or(well_top, |(_, _, t, ..)| t.min(well_top));
        let (bcy, bhy) = ((top + well_bottom) / 2.0, (well_bottom - top) / 2.0);
        let shape = engine::host::Shape { cx: cx - origin.0, cy: bcy - origin.1, hx, hy: bhy, rc: fr.corner() };
        let mut goo = shared.goo.lock().unwrap();
        goo.host.dpr = scale;
        goo.host.back = look.back;
        if let Some((x, y)) = self.was
            && ((x - cx).abs() > 0.5 || (y - cy).abs() > 0.5)
        {
            goo.host.moved(cx - x, cy - y);
        }
        self.was = Some((cx, cy));
        let well_px = ((2.0 * hx * scale).ceil() as u32, (2.0 * bhy * scale).ceil() as u32);
        if self.words.as_ref().is_none_or(|(t, d, w)| *t != look.text || *d != scale.to_bits() || *w != well_px) {
            let (w, h, cover) =
                crate::words::cover(&look.text, (hx, bhy), scale, (look.text_from, cy - top), look.text_size);
            goo.host.set_text(w, h, &cover);
            self.words = Some((look.text.clone(), scale.to_bits(), well_px));
        }
        for stir in stirs {
            match stir {
                Stir::Typed(added) => {
                    let x = crate::words::caret(&look.text, hx, look.text_from, look.text_size);
                    goo.host.typed((x, cy - bcy), added);
                }
                Stir::Burst => goo.host.burst(),
                Stir::Switched(forward, tint) => {
                    goo.host.switched(forward);
                    if let (Some(c), Some((l, r, t))) = (tint, look.pill) {
                        let at = ((l + r) / 2.0 - cx, t + look.pill_height / 2.0 - bcy);
                        goo.host.pour(&shape, at, engine::host::argb(c, 1.0));
                    }
                }
            }
        }
        let n = goo.host.steps;
        if goo.host.advance(dt, &shape) {
            let d = goo.host.steps - n;
            goo.steps += d;
        }
        let at = Shown { x: shape.cx, y: shape.cy, pointer: None };
        goo.host.uniforms(&self.names, &shape, &at, &mut self.uniforms);
        let look_floats = self.names.len() * 4;
        patch_half(&mut self.uniforms[look_floats..], shape.half() * scale, hx.min(hy) * scale);
        let (device, queue) = (f.device, f.queue);
        if self.card.as_ref().is_none_or(|c| c.device != *device) {
            let warm = WARM.lock().unwrap().take().filter(|c| c.device == *device);
            crate::log::line(if warm.is_some() {
                "frame: took the goo made at start"
            } else {
                "frame: no goo from start on this device, making it now"
            });
            self.card = Some(warm.unwrap_or_else(|| Card::new(device, look_floats, self.uniforms.len() - look_floats)));
        }
        let card = self.card.as_mut().unwrap();
        card.upload(device, queue, &goo.host.maps);
        goo.busy += t0.elapsed().as_secs_f64();
        goo.frames += 1;
        drop(goo);
        let mut frame_u = Vec::with_capacity(FRAME_FLOATS);
        frame_u.extend_from_slice(&fr.uniforms(origin, scale));
        frame_u.extend_from_slice(&frame::glow_uniforms(&look.glow.layers(Instant::now()), scale, look.glow.style.flicker));
        frame_u.extend_from_slice(&look.rim.uniforms(origin, scale));
        card.picture(device, pw, ph);
        queue.write_buffer(&card.look_buf, 0, bytemuck::cast_slice(&self.uniforms[..look_floats]));
        queue.write_buffer(&card.dot_buf, 0, bytemuck::cast_slice(&self.uniforms[look_floats..]));
        queue.write_buffer(&card.frame_buf, 0, bytemuck::cast_slice(&frame_u));
        {
            let (_, view, _) = card.picture.as_ref().unwrap();
            let mut pass = f.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("goo"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&card.goo);
            pass.set_bind_group(0, card.goo_group.as_ref(), &[]);
            pass.draw(0..3, 0..1);
        }
        let clear = f.rt.clear_color();
        f.ui.set_fade_stops(f.rt.fade_stops());
        f.ui.prepare(device, queue, &mut f.rt.text.atlas, &f.rt.instances, f.size);
        f.ui.draw_with(f.encoder, f.target, clear, &mut |pass, site| {
            if site.mark != SLOT {
                return;
            }
            let [x, y, _, _] = site.instance.rect;
            let place = [
                x - site.origin[0],
                y - site.origin[1],
                pw as f32,
                ph as f32,
                site.size[0] as f32,
                site.size[1] as f32,
                if site.srgb_blend { 1.0 } else { 0.0 },
                0.0,
            ];
            pass.set_pipeline(card.paint_for(device, site.format));
            pass.set_bind_group(0, &card.picture.as_ref().unwrap().2, &[]);
            pass.set_immediates(0, bytemuck::cast_slice(&place));
            pass.draw(0..4, 0..1);
        });
        *shared.work_ms.lock().unwrap() = t0.elapsed().as_secs_f32() * 1000.0;
        *shared.drawn.lock().unwrap() = Some(Instant::now());
    }

    fn release_gpu(&mut self) {
        self.card = None;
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
