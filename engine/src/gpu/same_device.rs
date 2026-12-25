//! The engine's own `wgpu` on the very Vulkan device an app draws with, so an engine file
//! ([`crate::link`]) can work on it with nothing of the app's `wgpu` in common but Vulkan's own
//! handles ([`Handles`]).
//!
//! Both sides submit to the one queue, which runs what it is given in the order it is given: what
//! the engine drew before, a frame of the app's drawn after can read where it is, uncopied. Vulkan
//! allows one user of a queue at a time, so an app calls the engine on the thread it draws on.

use ash::vk::{self, Handle};
use std::ffi::{CStr, CString};
use wgpu::hal::{api::Vulkan, vulkan};

/// An app's Vulkan device, as the numbers another `wgpu` takes it up by.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Handles {
    pub instance: u64,
    pub physical: u64,
    pub device: u64,
    /// The queue the app submits to: its family, and which of it.
    pub queue: [u32; 2],
    /// The Vulkan version the instance was made for.
    pub version: u32,
    /// The extensions the instance and the device were made with.
    pub instance_extensions: Vec<String>,
    pub device_extensions: Vec<String>,
}

impl Handles {
    /// Those of `device`; none when it doesn't stand on Vulkan.
    pub fn of(device: &wgpu::Device) -> Option<Handles> {
        // SAFETY: only read, and the app keeps its device while they're used ([`open`]).
        let hal = unsafe { device.as_hal::<Vulkan>() }?;
        let shared = hal.shared_instance();
        let names = |all: &[&CStr]| {
            all.iter()
                .map(|n| n.to_string_lossy().into_owned())
                .collect()
        };
        Some(Handles {
            instance: shared.raw_instance().handle().as_raw(),
            physical: hal.raw_physical_device().as_raw(),
            device: hal.raw_device().handle().as_raw(),
            queue: [hal.queue_family_index(), hal.queue_index()],
            version: shared.instance_api_version(),
            instance_extensions: names(shared.extensions()),
            device_extensions: names(hal.enabled_device_extensions()),
        })
    }
}

/// Extension names as `wgpu` holds them: for the rest of the run (a few hundred bytes for each
/// device an app opens).
fn kept(names: &[String]) -> Result<Vec<&'static CStr>, String> {
    names
        .iter()
        .map(|n| {
            let name = CString::new(n.as_str()).map_err(|e| e.to_string())?;
            Ok(&*Box::leak(name.into_boxed_c_str()))
        })
        .collect()
}

/// A device and queue of this `wgpu`'s on `on`, which they leave standing when they go.
///
/// # Safety
/// `on` is a live Vulkan device's ([`Handles::of`]), made by a `wgpu` with no more than its default
/// limits asked, and outlives the device and all that is made on it; its queue is used by one
/// thread at a time.
pub unsafe fn open(on: &Handles) -> Result<(wgpu::Device, wgpu::Queue), String> {
    let left = || -> Option<wgpu::hal::DropCallback> { Some(Box::new(|| {})) };
    let said = |e: &dyn std::fmt::Display| e.to_string();
    // SAFETY: the handles are live (the caller's word), and what is made on them owns none.
    unsafe {
        let entry = ash::Entry::load().map_err(|e| said(&e))?;
        let raw = ash::Instance::load(entry.static_fn(), vk::Instance::from_raw(on.instance));
        let device = ash::Device::load(raw.fp_v1_0(), vk::Device::from_raw(on.device));
        let hal = vulkan::Instance::from_raw(
            entry,
            raw,
            on.version,
            // (Only a window's pictures go by Android's version, and the engine draws to none.)
            0,
            None,
            kept(&on.instance_extensions)?,
            wgpu::InstanceFlags::empty(),
            Default::default(),
            false,
            left(),
        )
        .map_err(|e| said(&e))?;
        let exposed = hal
            .expose_adapter(vk::PhysicalDevice::from_raw(on.physical))
            .ok_or("the app's graphics chip can't run the engine")?;
        let desc = wgpu::DeviceDescriptor {
            label: Some("the engine, on the app's device"),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        };
        let opened = exposed
            .adapter
            .device_from_raw(
                device,
                left(),
                &kept(&on.device_extensions)?,
                desc.required_features,
                &desc.required_limits,
                &desc.memory_hints,
                on.queue[0],
                on.queue[1],
            )
            .map_err(|e| said(&e))?;
        let instance = wgpu::Instance::from_hal::<Vulkan>(hal);
        instance
            .create_adapter_from_hal(exposed)
            .create_device_from_hal(opened, &desc)
            .map_err(|e| said(&e))
    }
}

/// `t`'s Vulkan image, for [`borrowed`].
pub fn image_of(t: &wgpu::Texture) -> Option<u64> {
    // SAFETY: the image is only named, never destroyed.
    unsafe { t.as_hal::<Vulkan>().map(|t| t.raw_handle().as_raw()) }
}

/// The other side's `image`, `w` by `h`, as a texture of `device` to read. `gone` is called once
/// `device` has finished with it for good.
///
/// # Safety
/// `image` is a plain picture of that size and format on the Vulkan device `device` stands on,
/// left ready to be read (`TextureUses::RESOURCE`) by all submitted before what reads it, and it
/// lives until `gone`.
pub unsafe fn borrowed(
    device: &wgpu::Device,
    image: u64,
    [w, h]: [u32; 2],
    format: wgpu::TextureFormat,
    gone: impl FnOnce() + Send + Sync + 'static,
) -> Result<wgpu::Texture, String> {
    let size = wgpu::Extent3d {
        width: w,
        height: h,
        depth_or_array_layers: 1,
    };
    let desc = wgpu::TextureDescriptor {
        label: Some("a grid of the engine's"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    };
    let hal_desc = wgpu::hal::TextureDescriptor {
        label: desc.label,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: desc.dimension,
        format,
        usage: wgpu::TextureUses::RESOURCE,
        memory_flags: wgpu::hal::MemoryFlags::empty(),
        view_formats: vec![],
    };
    // SAFETY: the picture is as described (the caller's word); with a callback, `wgpu` never
    // destroys it.
    unsafe {
        let hal = {
            let on = device.as_hal::<Vulkan>().ok_or("not a Vulkan device")?;
            on.texture_from_raw(
                vk::Image::from_raw(image),
                &hal_desc,
                Some(Box::new(gone)),
                vulkan::TextureMemory::External,
            )
        };
        Ok(device.create_texture_from_hal::<Vulkan>(hal, &desc, wgpu::TextureUses::RESOURCE))
    }
}
