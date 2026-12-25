//! The engine's own graphics device, and its maps handed to an app that draws with another
//! ([`crate::link::maps`]): how an engine file runs the liquid on the graphics chip without a
//! `wgpu` in common with the app.
//!
//! Direct3D 12 gives a process one device for each graphics card, whoever asks: the engine's
//! `wgpu` and the app's stand on the same one, each with a queue of its own. A picture one made
//! the other can read as it is; a fence says when it's drawn. So each step's maps are copied
//! (on the card) into one of a few sets that the app reads, the fence raised after them, and a
//! set is drawn into again only once the app has let go of it. Where there is no such device to
//! share, the maps are read back and handed over as bytes.

use super::pollster_block_on;
use std::sync::{Arc, Mutex};

/// The graphics device the app draws with.
#[derive(Clone, Debug, PartialEq)]
pub enum On {
    /// One the engine can't share: it takes the default graphics card, and hands over bytes.
    Other,
    /// The Direct3D 12 device the maps are read on.
    #[cfg(all(feature = "share", windows))]
    Shared(windows::Win32::Graphics::Direct3D12::ID3D12Device),
}

impl On {
    /// The device `device` stands on.
    pub fn of(device: &wgpu::Device) -> On {
        #[cfg(all(feature = "share", windows))]
        if let Some(d) = unsafe { device.as_hal::<wgpu::hal::api::Dx12>() } {
            return On::Shared(d.raw_device().clone());
        }
        let _ = device;
        On::Other
    }
}

/// A map read back: RGBA, its size with it.
pub type Bytes = (u32, u32, Vec<u8>);

/// A step's maps, handed over.
#[derive(Debug)]
pub enum Handed {
    Bytes(Vec<Bytes>),
    #[cfg(all(feature = "share", windows))]
    Shared(Drawn),
}

#[cfg(all(feature = "share", windows))]
pub use d3d12::{texture_of, wait_for, Drawn};

/// The engine's device and queue.
pub struct Graphics {
    device: wgpu::Device,
    queue: wgpu::Queue,
    way: Way,
    /// What went wrong on the device, the first of it.
    error: Arc<Mutex<Option<String>>>,
}

enum Way {
    Bytes,
    #[cfg(all(feature = "share", windows))]
    Shared(d3d12::Sets),
}

impl Graphics {
    /// A device for the liquid whose maps are drawn on `on`.
    pub fn new(on: &On) -> Result<Graphics, String> {
        let adapter = adapter(on)?;
        let (device, queue) = pollster_block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("the engine"),
            required_limits: adapter.limits(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;
        let error = Arc::new(Mutex::new(None));
        let first = error.clone();
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
            if let Ok(mut f) = first.lock() {
                f.get_or_insert_with(|| e.to_string());
            }
        }));
        let way = way(on, &device)?;
        Ok(Graphics {
            device,
            queue,
            way,
            error,
        })
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().ok()?.clone()
    }

    /// The set of maps `slot` may be drawn into again.
    pub fn freed(&mut self, slot: i64) {
        match &mut self.way {
            Way::Bytes => {
                let _ = slot;
            }
            #[cfg(all(feature = "share", windows))]
            Way::Shared(s) => s.freed(slot),
        }
    }

    /// Hands `maps` over as they are after everything submitted so far; none while the app holds
    /// every set there is.
    pub fn hand(&mut self, maps: [&wgpu::Texture; 4]) -> Result<Option<Handed>, String> {
        match &mut self.way {
            Way::Bytes => read(&self.device, &self.queue, maps)
                .map(Handed::Bytes)
                .map(Some),
            #[cfg(all(feature = "share", windows))]
            Way::Shared(s) => s
                .hand(&self.device, &self.queue, maps)
                .map(|d| d.map(Handed::Shared)),
        }
    }
}

fn adapter(on: &On) -> Result<wgpu::Adapter, String> {
    match on {
        On::Other => {
            let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
            desc.backend_options.dx12.shader_compiler = compiler();
            let instance = wgpu::Instance::new(desc);
            pollster_block_on(instance.request_adapter(&Default::default()))
                .map_err(|e| e.to_string())
        }
        #[cfg(all(feature = "share", windows))]
        On::Shared(d) => d3d12::adapter_of(d),
    }
}

/// Microsoft's newer shader compiler when the app has it beside its program (named in full, so
/// no other program's is taken: `wgpu` left to itself takes any on the PATH), else the system's.
fn compiler() -> wgpu::Dx12Compiler {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("dxcompiler.dll")))
        .filter(|dll| dll.is_absolute() && dll.is_file());
    match beside {
        Some(dll) => wgpu::Dx12Compiler::DynamicDxc {
            dxc_path: dll.to_string_lossy().into_owned(),
        },
        None => wgpu::Dx12Compiler::Fxc,
    }
}

/// How maps go from `device` to `on`: shared when both stand on one Direct3D 12 device.
fn way(on: &On, device: &wgpu::Device) -> Result<Way, String> {
    #[cfg(all(feature = "share", windows))]
    if matches!(on, On::Shared(_)) && On::of(device) == *on {
        return d3d12::Sets::new(on).map(Way::Shared);
    }
    let _ = (on, device);
    Ok(Way::Bytes)
}

/// The maps read back.
fn read(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    maps: [&wgpu::Texture; 4],
) -> Result<Vec<Bytes>, String> {
    let mut encoder = device.create_command_encoder(&Default::default());
    let back = maps.map(|t| {
        let row = (4 * t.width()).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("a map read back"),
            size: u64::from(row * t.height()),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            t.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            t.size(),
        );
        (buffer, row, t.width(), t.height())
    });
    queue.submit([encoder.finish()]);
    for (b, ..) in &back {
        b.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    }
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| e.to_string())?;
    back.iter()
        .map(|(b, row, w, h)| {
            let bytes = b.slice(..).get_mapped_range().map_err(|e| e.to_string())?;
            let rgba = bytes
                .chunks(*row as usize)
                .flat_map(|r| &r[..4 * *w as usize])
                .copied()
                .collect();
            Ok((*w, *h, rgba))
        })
        .collect()
}

#[cfg(all(feature = "share", windows))]
mod d3d12 {
    use super::{compiler, pollster_block_on, On};
    use std::sync::atomic::{AtomicI64, Ordering};
    use wgpu::hal::{api::Dx12, dx12};
    use windows::Win32::Graphics::Direct3D12::{
        ID3D12Device, ID3D12Fence, ID3D12Resource, D3D12_FENCE_FLAG_NONE, D3D12_HEAP_FLAG_NONE,
        D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC,
        D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_STATE_COMMON,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory4};

    /// The most sets of maps: the one being drawn into, those of the frames the app's queue still
    /// draws, the newest waiting to be shown, and one spare.
    const SETS: usize = 6;

    /// Numbers the sets, never one twice: the app may let go of a set after its device is gone.
    static SLOTS: AtomicI64 = AtomicI64::new(1);

    /// A set's maps drawn: read them once `fence` is at `value`.
    #[derive(Debug)]
    pub struct Drawn {
        pub slot: i64,
        pub textures: Vec<(ID3D12Resource, u32, u32)>,
        pub fence: ID3D12Fence,
        pub value: u64,
    }

    /// One set of maps the app reads.
    struct Set {
        slot: i64,
        held: bool,
        maps: Vec<(ID3D12Resource, wgpu::Texture)>,
    }

    /// The sets, and the fence raised after each step's maps.
    pub(super) struct Sets {
        raw: ID3D12Device,
        fence: ID3D12Fence,
        value: u64,
        sets: Vec<Set>,
    }

    impl Sets {
        pub(super) fn new(on: &On) -> Result<Sets, String> {
            let On::Shared(raw) = on else {
                return Err("no Direct3D 12 device to share".into());
            };
            let fence = unsafe { raw.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE) };
            Ok(Sets {
                raw: raw.clone(),
                fence: fence.map_err(|e| e.to_string())?,
                value: 0,
                sets: Vec::new(),
            })
        }

        pub(super) fn freed(&mut self, slot: i64) {
            if let Some(s) = self.sets.iter_mut().find(|s| s.slot == slot) {
                s.held = false;
            }
        }

        /// A set no one holds, its maps of `maps`' sizes: a new one when there's none and room.
        fn free(
            &mut self,
            device: &wgpu::Device,
            maps: &[&wgpu::Texture; 4],
        ) -> Result<Option<usize>, String> {
            let fits = |s: &Set| {
                let sizes = maps.iter().map(|t| t.size());
                s.maps.iter().map(|(_, t)| t.size()).eq(sizes)
            };
            if let Some(k) = self.sets.iter().position(|s| !s.held && fits(s)) {
                return Ok(Some(k));
            }
            // (The app holds what it still draws of a set of another size by itself.)
            self.sets.retain(|s| s.held || fits(s));
            if self.sets.len() >= SETS {
                return Ok(None);
            }
            let maps = maps
                .iter()
                .map(|t| {
                    let r = resource(&self.raw, t.width(), t.height())?;
                    let own = own(device, &r, t);
                    Ok((r, own))
                })
                .collect::<Result<Vec<_>, String>>()?;
            self.sets.push(Set {
                slot: SLOTS.fetch_add(1, Ordering::Relaxed),
                held: false,
                maps,
            });
            Ok(Some(self.sets.len() - 1))
        }

        pub(super) fn hand(
            &mut self,
            device: &wgpu::Device,
            queue: &wgpu::Queue,
            maps: [&wgpu::Texture; 4],
        ) -> Result<Option<Drawn>, String> {
            let Some(k) = self.free(device, &maps)? else {
                return Ok(None);
            };
            let set = &mut self.sets[k];
            let mut encoder = device.create_command_encoder(&Default::default());
            for (from, (_, to)) in maps.iter().zip(&set.maps) {
                encoder.copy_texture_to_texture(
                    from.as_image_copy(),
                    to.as_image_copy(),
                    from.size(),
                );
            }
            // As the app's device takes them on ([`texture_of`]).
            let read = set.maps.iter().map(|(_, t)| wgpu::TextureTransition {
                texture: t,
                selector: None,
                state: wgpu::TextureUses::RESOURCE,
            });
            encoder.transition_resources(std::iter::empty(), read);
            self.value += 1;
            {
                let raw = unsafe { queue.as_hal::<Dx12>() }.ok_or("not a Direct3D 12 queue")?;
                raw.add_signal_fence(self.fence.clone(), self.value);
            }
            queue.submit([encoder.finish()]);
            set.held = true;
            Ok(Some(Drawn {
                slot: set.slot,
                textures: set
                    .maps
                    .iter()
                    .map(|(r, t)| (r.clone(), t.width(), t.height()))
                    .collect(),
                fence: self.fence.clone(),
                value: self.value,
            }))
        }
    }

    fn resource(raw: &ID3D12Device, w: u32, h: u32) -> Result<ID3D12Resource, String> {
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(w),
            Height: h,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            ..Default::default()
        };
        let mut made: Option<ID3D12Resource> = None;
        unsafe {
            raw.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut made,
            )
        }
        .map_err(|e| e.to_string())?;
        made.ok_or_else(|| "no picture made".into())
    }

    /// The engine's own texture on `r`, as big as `like`, to draw into.
    fn own(device: &wgpu::Device, r: &ID3D12Resource, like: &wgpu::Texture) -> wgpu::Texture {
        let desc = wgpu::TextureDescriptor {
            label: Some("a map handed over"),
            size: like.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        };
        on(device, r, &desc, wgpu::TextureUses::UNINITIALIZED)
    }

    fn on(
        device: &wgpu::Device,
        r: &ID3D12Resource,
        desc: &wgpu::TextureDescriptor,
        state: wgpu::TextureUses,
    ) -> wgpu::Texture {
        // SAFETY: `r` is a picture of `desc` on the device `device` stands on, in `state`.
        unsafe {
            let hal = dx12::Device::texture_from_raw(
                r.clone(),
                desc.format,
                desc.dimension,
                desc.size,
                desc.mip_level_count,
                desc.sample_count,
            );
            device.create_texture_from_hal::<Dx12>(hal, desc, state)
        }
    }

    /// The app's texture on a picture of the engine's, `desc` what it is there: only ever read.
    pub fn texture_of(
        device: &wgpu::Device,
        r: &ID3D12Resource,
        desc: &wgpu::TextureDescriptor,
    ) -> wgpu::Texture {
        on(device, r, desc, wgpu::TextureUses::RESOURCE)
    }

    /// What `queue` is given next waits, on the card, until `fence` is at `value`.
    pub fn wait_for(queue: &wgpu::Queue, fence: &ID3D12Fence, value: u64) -> Result<(), String> {
        let raw = unsafe { queue.as_hal::<Dx12>() }.ok_or("not a Direct3D 12 queue")?;
        raw.add_wait_fence(fence.clone(), value);
        Ok(())
    }

    /// The graphics card `on` is the device of, through an instance of the engine's own, which
    /// compiles its shaders as the app's does.
    /// The graphics card `on` stands on, and no other: `wgpu` asked for its list makes a device on
    /// every card to describe it, which on a laptop wakes the big one Oryx doesn't draw with.
    pub(super) fn adapter_of(on: &ID3D12Device) -> Result<wgpu::Adapter, String> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::DX12;
        desc.backend_options.dx12.shader_compiler = compiler();
        let instance = wgpu::Instance::new(desc);
        let luid = unsafe { on.GetAdapterLuid() };
        let factory: IDXGIFactory4 =
            unsafe { CreateDXGIFactory1() }.map_err(|e| format!("no list of cards: {e}"))?;
        let card: IDXGIAdapter1 = unsafe { factory.EnumAdapterByLuid(luid) }
            .map_err(|e| format!("the app's graphics card isn't there: {e}"))?;
        let exposed = {
            let hal = unsafe { instance.as_hal::<Dx12>() }.ok_or("no Direct3D 12")?;
            unsafe { hal.expose_adapter(&card) }
        };
        if let Some(exposed) = exposed {
            return Ok(unsafe { instance.create_adapter_from_hal(exposed) });
        }
        pollster_block_on(instance.enumerate_adapters(wgpu::Backends::DX12))
            .into_iter()
            .find(|a| {
                let raw = unsafe { a.as_hal::<Dx12>() };
                raw.and_then(|a| unsafe { a.raw_adapter().GetDesc() }.ok())
                    .is_some_and(|d| d.AdapterLuid == luid)
            })
            .ok_or_else(|| "the app's graphics card isn't there".into())
    }

    /// `expose_adapter` is in Rune's copy of wgpu-hal, which Oryx and engine.dll are built with
    /// (`[patch.crates-io]`); a method of its own wins over this one. Built with the published
    /// wgpu-hal (this repo's tests), there is none, and `wgpu`'s list is asked.
    #[allow(dead_code)]
    trait ExposeAdapter {
        unsafe fn expose_adapter(
            &self,
            _: &IDXGIAdapter1,
        ) -> Option<wgpu::hal::ExposedAdapter<Dx12>> {
            None
        }
    }
    impl ExposeAdapter for wgpu::hal::dx12::Instance {}
}
