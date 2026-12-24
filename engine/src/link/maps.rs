//! The liquid's maps on their way from the engine to the app's shader ([`crate::look::MAPS_WGSL`]).
//!
//! The engine steps the liquid on a graphics device of its own, so an engine file needs nothing of
//! the app's `wgpu`. On Windows both devices are the one Direct3D 12 device of the graphics card,
//! and the maps stay there: the app is given the pictures themselves and a fence that says when
//! they are drawn, which its own queue waits for. Anywhere else, and on the processor, they come
//! as bytes.
//!
//! The engine draws each step's maps into a set of its few, and leaves a set alone while the app
//! holds the [`Maps`] of it.

#[cfg(feature = "gpu")]
use crate::gpu::handoff::Handed;
use crate::pack::{self, Pack, Val};
use std::sync::{Arc, Mutex};

/// A set of maps the app let go of, by its number, for the engine to draw into again.
pub type Freed = Arc<Mutex<Vec<i64>>>;

/// One map as bytes: RGBA, `w` by `h`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picture {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// One step's maps, held until dropped.
#[derive(Debug)]
pub struct Maps {
    /// The shader's `MAPS` block.
    pub uniform: Vec<f32>,
    pub pictures: Pictures,
    slot: Option<(i64, Freed)>,
}

/// Where the maps are.
#[derive(Debug)]
pub enum Pictures {
    Bytes(Vec<Picture>),
    /// Pictures on the graphics card, drawn once the fence is at its value.
    #[cfg(all(feature = "share", windows))]
    Shared(shared::Pictures),
}

impl Drop for Maps {
    fn drop(&mut self) {
        if let Some((slot, freed)) = self.slot.take() {
            if let Ok(mut f) = freed.lock() {
                f.push(slot);
            }
        }
    }
}

/// One map as the engine packs it.
#[derive(Default)]
struct Taken {
    picture: Picture,
    texture: i64,
}

impl Maps {
    /// The maps an engine packed ([`put_bytes`], [`shared::put`]).
    pub(super) fn read(v: &Val, freed: &Freed) -> Result<Maps, String> {
        let (mut uniform, mut taken) = (Vec::new(), Vec::new());
        let (mut fence, mut value, mut slot) = (0, 0, None);
        pack::read(v.bytes(), |n, v| match n {
            "uniform" => uniform = v.f32s().collect(),
            "map" => taken.push(read_map(&v)),
            "fence" => fence = v.i64().unwrap_or(0),
            "value" => value = v.i64().unwrap_or(0),
            "slot" => slot = v.i64(),
            _ => {}
        })?;
        let taken: Vec<Taken> = taken.into_iter().collect::<Result<_, _>>()?;
        // (Made first, so its set is given back whatever comes of the pictures.)
        let mut maps = Maps {
            uniform,
            pictures: Pictures::Bytes(Vec::new()),
            slot: slot.map(|s| (s, freed.clone())),
        };
        maps.pictures = pictures(taken, fence, value)?;
        Ok(maps)
    }

    /// The maps an engine's device handed over, as an app gets them.
    #[cfg(feature = "gpu")]
    pub fn handed(handed: &Handed, uniform: &[f32], freed: &Freed) -> Result<Maps, String> {
        let (mut out, mut maps) = (Pack::new(), Err("no maps".to_string()));
        put(&mut out, uniform, handed);
        pack::read(out.bytes(), |_, v| maps = Maps::read(&v, freed))?;
        maps
    }

    /// Its set is let go of to `freed` instead: another engine's than thought.
    pub(super) fn now_freed_to(&mut self, freed: &Freed) {
        if let Some((_, f)) = &mut self.slot {
            *f = freed.clone();
        }
    }
}

fn read_map(v: &Val) -> Result<Taken, String> {
    let mut t = Taken::default();
    pack::read(v.bytes(), |n, v| match n {
        "w" => t.picture.w = v.i64().unwrap_or(0) as u32,
        "h" => t.picture.h = v.i64().unwrap_or(0) as u32,
        "rgba" => t.picture.rgba = v.bytes().to_vec(),
        "texture" => t.texture = v.i64().unwrap_or(0),
        _ => {}
    })?;
    Ok(t)
}

fn pictures(taken: Vec<Taken>, fence: i64, value: i64) -> Result<Pictures, String> {
    if taken.iter().any(|t| t.texture != 0) {
        #[cfg(all(feature = "share", windows))]
        return shared::Pictures::of(&taken, fence, value).map(Pictures::Shared);
        #[cfg(not(all(feature = "share", windows)))]
        return Err(format!("maps on a card (fence {fence} at {value})"));
    }
    let whole = |p: &Picture| p.rgba.len() == p.w as usize * p.h as usize * 4 && p.w * p.h > 0;
    let all: Vec<Picture> = taken.into_iter().map(|t| t.picture).collect();
    if all.iter().all(whole) {
        Ok(Pictures::Bytes(all))
    } else {
        Err("a map came short".into())
    }
}

/// Packs a map's size, with what `more` adds, as the next "map".
fn put_map(out: &mut Pack, w: u32, h: u32, more: impl FnOnce(&mut Pack)) {
    let mut p = Pack::new();
    p.i("", "w", i64::from(w));
    p.i("", "h", i64::from(h));
    more(&mut p);
    out.bs("", "map", p.bytes());
}

/// Packs the maps the engine's own device handed over.
#[cfg(feature = "gpu")]
pub(super) fn put(out: &mut Pack, uniform: &[f32], handed: &Handed) {
    match handed {
        Handed::Bytes(b) => put_bytes(out, uniform, b.iter().map(|(w, h, m)| (*w, *h, &m[..]))),
        #[cfg(all(feature = "share", windows))]
        Handed::Shared(d) => shared::put(out, uniform, d),
    }
}

/// Packs maps as bytes (each its size and RGBA).
pub(super) fn put_bytes<'a>(
    out: &mut Pack,
    uniform: &[f32],
    maps: impl Iterator<Item = (u32, u32, &'a [u8])>,
) {
    let mut p = Pack::new();
    p.fs("", "uniform", uniform);
    for (w, h, rgba) in maps {
        put_map(&mut p, w, h, |m| m.bs("", "rgba", rgba));
    }
    out.bs("", "maps", p.bytes());
}

/// Pictures on the Direct3D 12 device the engine and the app share.
#[cfg(all(feature = "share", windows))]
pub mod shared {
    use super::{put_map, Taken};
    use crate::gpu::handoff::Drawn;
    use crate::pack::Pack;
    use windows::core::Interface;
    use windows::Win32::Graphics::Direct3D12::{ID3D12Fence, ID3D12Resource};

    /// The maps' pictures (their sizes with them) and when they're drawn.
    #[derive(Debug)]
    pub struct Pictures {
        pub textures: Vec<(ID3D12Resource, u32, u32)>,
        pub fence: ID3D12Fence,
        pub value: u64,
    }

    /// Packs the maps `drawn` as the pointers to them, which stay good for as long as the
    /// engine's call's output does: the app takes its own hold of them meanwhile.
    pub(in crate::link) fn put(out: &mut Pack, uniform: &[f32], drawn: &Drawn) {
        let mut p = Pack::new();
        p.fs("", "uniform", uniform);
        for (t, w, h) in &drawn.textures {
            put_map(&mut p, *w, *h, |m| {
                m.i("", "texture", t.as_raw() as i64);
            });
        }
        p.i("", "fence", drawn.fence.as_raw() as i64);
        p.i("", "value", drawn.value as i64);
        p.i("", "slot", drawn.slot);
        out.bs("", "maps", p.bytes());
    }

    impl Pictures {
        /// Takes hold of what the engine packed ([`put`]).
        pub(super) fn of(taken: &[Taken], fence: i64, value: i64) -> Result<Pictures, String> {
            // SAFETY: the pointers are the engine's own objects, alive while its output is read.
            let held = |raw: i64| -> Option<ID3D12Resource> {
                let raw = raw as *mut std::ffi::c_void;
                unsafe { ID3D12Resource::from_raw_borrowed(&raw) }.cloned()
            };
            let textures = taken
                .iter()
                .map(|t| held(t.texture).map(|r| (r, t.picture.w, t.picture.h)))
                .collect::<Option<Vec<_>>>()
                .ok_or("a map has no picture")?;
            let raw = fence as *mut std::ffi::c_void;
            let fence = unsafe { ID3D12Fence::from_raw_borrowed(&raw) }.cloned();
            Ok(Pictures {
                textures,
                fence: fence.ok_or("the maps have no fence")?,
                value: value as u64,
            })
        }
    }
}

#[cfg(feature = "gpu")]
pub use bound::{layout, Bound};

#[cfg(feature = "gpu")]
mod bound {
    use super::{Maps, Picture, Pictures};
    use crate::link::tools::Look;
    use std::sync::Arc;

    /// How many pictures of the engine's are kept as the app's textures: a few sets of maps, those
    /// of the size before going as new ones come.
    #[cfg(all(feature = "share", windows))]
    const KEPT: usize = 32;

    /// The maps as the shader's second group ([`crate::look::MAPS_WGSL`]) on the app's device.
    pub struct Bound {
        device: wgpu::Device,
        layout: wgpu::BindGroupLayout,
        uniform: wgpu::Buffer,
        sampler: wgpu::Sampler,
        group: wgpu::BindGroup,
        /// The maps the group is of.
        shown: Option<Arc<Maps>>,
        /// The pictures sent as bytes, one texture a map.
        sent: Vec<wgpu::Texture>,
        /// The engine's own pictures as this device's textures, the last used last.
        #[cfg(all(feature = "share", windows))]
        taken: Vec<(*mut std::ffi::c_void, wgpu::Texture)>,
    }

    // (The pointers only tell pictures apart.)
    #[cfg(all(feature = "share", windows))]
    unsafe impl Send for Bound {}

    fn texture(device: &wgpu::Device, w: u32, h: u32) -> wgpu::Texture {
        device.create_texture(&described(w, h, wgpu::TextureUsages::COPY_DST))
    }

    fn described(w: u32, h: u32, more: wgpu::TextureUsages) -> wgpu::TextureDescriptor<'static> {
        wgpu::TextureDescriptor {
            label: Some("a map"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | more,
            view_formats: &[],
        }
    }

    fn write(queue: &wgpu::Queue, t: &wgpu::Texture, rgba: &[u8]) {
        queue.write_texture(
            t.as_image_copy(),
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * t.width()),
                rows_per_image: None,
            },
            t.size(),
        );
    }

    fn entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
        wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        }
    }

    /// The layout of `look`'s group of maps, for an app that compiles its shader before it has a
    /// [`Bound`]: theirs is the same.
    pub fn layout(device: &wgpu::Device, look: &Look) -> wgpu::BindGroupLayout {
        let mut entries = vec![
            entry(
                0,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ),
            entry(
                1,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            ),
        ];
        let picture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        entries.extend((0..look.empty.len()).map(|k| entry(2 + k as u32, picture)));
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("maps"),
            entries: &entries,
        })
    }

    impl Bound {
        /// The group for `look`, its maps empty until the first are shown.
        pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, look: &Look) -> Bound {
            let layout = layout(device, look);
            let uniform = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("maps"),
                size: (4 * look.maps_uniform.len()) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            write_floats(queue, &uniform, &look.maps_uniform);
            let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            });
            let sent: Vec<_> = look
                .empty
                .iter()
                .map(|rgba| {
                    let t = texture(device, 1, 1);
                    write(queue, &t, rgba);
                    t
                })
                .collect();
            let group = group(device, &layout, &uniform, &sampler, &sent);
            Bound {
                device: device.clone(),
                layout,
                uniform,
                sampler,
                group,
                shown: None,
                sent,
                #[cfg(all(feature = "share", windows))]
                taken: Vec::new(),
            }
        }

        pub fn layout(&self) -> &wgpu::BindGroupLayout {
            &self.layout
        }

        pub fn group(&self) -> &wgpu::BindGroup {
            &self.group
        }

        /// Shows `maps` from now on, in what is drawn with `encoder` (submitted to `queue` next,
        /// with whatever else): they are held until the card is done with it.
        pub fn show(
            &mut self,
            queue: &wgpu::Queue,
            encoder: &wgpu::CommandEncoder,
            maps: &Arc<Maps>,
        ) -> Result<(), String> {
            let held = maps.clone();
            encoder.on_submitted_work_done(move || drop(held));
            let new = !self.shown.as_ref().is_some_and(|s| Arc::ptr_eq(s, maps));
            if new {
                self.take(queue, maps)?;
                write_floats(queue, &self.uniform, &maps.uniform);
                self.shown = Some(maps.clone());
            }
            Ok(())
        }

        fn take(&mut self, queue: &wgpu::Queue, maps: &Maps) -> Result<(), String> {
            let count = match &maps.pictures {
                Pictures::Bytes(all) => all.len(),
                #[cfg(all(feature = "share", windows))]
                Pictures::Shared(s) => s.textures.len(),
            };
            if count != self.sent.len() || 4 * maps.uniform.len() as u64 != self.uniform.size() {
                return Err("the maps aren't the look's".into());
            }
            match &maps.pictures {
                Pictures::Bytes(all) => self.send(queue, all),
                #[cfg(all(feature = "share", windows))]
                Pictures::Shared(s) => self.share(queue, s)?,
            }
            Ok(())
        }

        fn send(&mut self, queue: &wgpu::Queue, all: &[Picture]) {
            for (t, p) in self.sent.iter_mut().zip(all) {
                if (t.width(), t.height()) != (p.w, p.h) {
                    *t = texture(&self.device, p.w, p.h);
                }
                write(queue, t, &p.rgba);
            }
            self.group = group(
                &self.device,
                &self.layout,
                &self.uniform,
                &self.sampler,
                &self.sent,
            );
        }

        /// The engine's pictures bound as they are, `queue` waiting until they're drawn.
        #[cfg(all(feature = "share", windows))]
        fn share(
            &mut self,
            queue: &wgpu::Queue,
            s: &super::shared::Pictures,
        ) -> Result<(), String> {
            use windows::core::Interface;
            let mut all = Vec::with_capacity(s.textures.len());
            for (resource, w, h) in &s.textures {
                let raw = resource.as_raw();
                let known = self.taken.iter().position(|(r, _)| *r == raw);
                let t = match known {
                    Some(k) => self.taken.remove(k).1,
                    None => {
                        let to = described(*w, *h, wgpu::TextureUsages::empty());
                        crate::gpu::handoff::texture_of(&self.device, resource, &to)
                    }
                };
                // (Its texture holds the picture, so no other can have its pointer meanwhile.)
                self.taken.push((raw, t.clone()));
                all.push(t);
            }
            let over = self.taken.len().saturating_sub(KEPT);
            self.taken.drain(..over);
            crate::gpu::handoff::wait_for(queue, &s.fence, s.value)?;
            self.group = group(
                &self.device,
                &self.layout,
                &self.uniform,
                &self.sampler,
                &all,
            );
            Ok(())
        }
    }

    fn write_floats(queue: &wgpu::Queue, b: &wgpu::Buffer, floats: &[f32]) {
        let bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
        queue.write_buffer(b, 0, &bytes);
    }

    fn group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniform: &wgpu::Buffer,
        sampler: &wgpu::Sampler,
        maps: &[wgpu::Texture],
    ) -> wgpu::BindGroup {
        let views: Vec<_> = maps
            .iter()
            .map(|t| t.create_view(&Default::default()))
            .collect();
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ];
        entries.extend(views.iter().enumerate().map(|(k, v)| wgpu::BindGroupEntry {
            binding: 2 + k as u32,
            resource: wgpu::BindingResource::TextureView(v),
        }));
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("maps"),
            layout,
            entries: &entries,
        })
    }
}
