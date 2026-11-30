//! The goo drawn on the graphics card (a Direct3D 11 compute shader, `goo.hlsl`): swipely's goo
//! shader ported line by line, reading the shared engine's maps as swipely's reads them, so the frame
//! shows the phone's picture. It runs on the integrated graphics when there is one (the least power,
//! and the picture comes back from memory the processor shares), else on whatever card there is;
//! with none that works, `draw` gives nothing and the processor draws it.

use oryx_win::liquid::{Gel, Maps};
use oryx_win::raster::Picture;
use std::cell::RefCell;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0, ID3DBlob};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_SHADER_RESOURCE, D3D11_BIND_UNORDERED_ACCESS, D3D11_BUFFER_DESC,
    D3D11_COMPARISON_NEVER, D3D11_CPU_ACCESS_READ, D3D11_CPU_ACCESS_WRITE, D3D11_CREATE_DEVICE_FLAG,
    D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_MAP_READ, D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE,
    D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, D3D11_SAMPLER_DESC, D3D11_SDK_VERSION, D3D11_TEXTURE_ADDRESS_CLAMP,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11_USAGE_STAGING, D3D11CreateDevice,
    ID3D11Buffer, ID3D11ComputeShader, ID3D11Device, ID3D11DeviceContext, ID3D11Resource, ID3D11SamplerState,
    ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11UnorderedAccessView,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_GPU_PREFERENCE_MINIMUM_POWER, IDXGIAdapter, IDXGIAdapter1, IDXGIFactory6,
};
use windows::core::{Interface, PCSTR, s};

const SHADER: &str = include_str!("goo.hlsl");

/// The shader's `Goo` constants: 24 float4s, in its order.
type Uniforms = [[f32; 4]; 24];

/// What a map holds where the engine drew none: no flow, a flat surface outside the liquid, no
/// dye, no glint.
const STILL: u32 = 0xFF80_8000;

/// A buffer the processor writes each picture, and the shader's view of it.
struct Input {
    buffer: ID3D11Buffer,
    view: ID3D11ShaderResourceView,
    /// How many elements it holds.
    room: usize,
}

/// One of the engine's maps on the card: a texture the processor writes, and the shader's view.
struct Map {
    size: (u32, u32),
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
}

/// The pictures' own textures, for one size.
struct Target {
    size: (u32, u32),
    out: ID3D11Texture2D,
    out_view: ID3D11UnorderedAccessView,
    staging: ID3D11Texture2D,
}

struct Gpu {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    main: ID3D11ComputeShader,
    uniforms: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    /// The distance field (two floats a pixel).
    field: Option<Input>,
    /// The glints, the flow, the dye and the surface.
    maps: [Option<Map>; 4],
    target: Option<Target>,
    name: String,
}

thread_local! {
    /// The graphics card's state, made the first time, or why it couldn't be.
    static GPU: RefCell<Option<Result<Gpu, ()>>> = const { RefCell::new(None) };
}

/// Where the goo is in its picture: its box (left, top, right, bottom, pixels), pixels a DIP, and
/// its half width (pixels).
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub bounds: (f32, f32, f32, f32),
    pub scale: f32,
    pub half: f32,
}

/// The goo, as swipely's shader draws it, drawn on the graphics card; None where no card can, or
/// the liquid has no engine maps, and the processor draws it instead.
pub fn draw(field: &[f32], width: u32, height: u32, liquid: &oryx_win::goo::Field, place: Place) -> Option<Picture> {
    let maps = liquid.maps.as_ref()?;
    let (w, h) = (width as usize, height as usize);
    if w * h == 0 || field.len() < w * h || maps.cols * maps.rows == 0 {
        return None;
    }
    GPU.with(|gpu| {
        let mut gpu = gpu.borrow_mut();
        if gpu.is_none() {
            *gpu = Some(
                Gpu::new().map_err(|err| log::warn!("goo: no graphics card to draw on, the processor will: {err}")),
            );
            if let Some(Ok(made)) = gpu.as_ref() {
                log::info!("goo: drawn on {}", made.name);
            }
        }
        let Some(Ok(made)) = gpu.as_mut() else { return None };
        match made.draw(field, width, height, maps, place) {
            Ok(picture) => Some(picture),
            Err(err) => {
                // A lost device (a driver update, the card switched off): made again next time.
                log::warn!("goo: the graphics card couldn't draw it: {err}");
                *gpu = None;
                None
            }
        }
    })
}

/// The shader's constants for the goo `place`d in its picture, with the engine's `maps` and the
/// look `gel`: what swipely's `GooPass.draw` sets.
fn uniforms(maps: &Maps, gel: &Gel, place: Place, size: (u32, u32)) -> Uniforms {
    let (l, t, r, b) = place.bounds;
    let s = place.scale;
    let half = place.half.max(1.0);
    let look = &maps.look;
    let glow = &gel.glow;
    let lamp = &gel.lamp;
    let col = |c: i32, sh: u32| ((c as u32 >> sh) & 0xFF) as f32 / 255.0;
    // The skin glow, as `innerGlow` and `put` set it (no flare: Skin glow motion isn't read here).
    let inner = if gel.inner && glow.strength > 0.0 { glow.thickness.max(engine::frame::glow::MIN_SHELL) } else { 0.0 };
    let (sa, ia) =
        if inner > 0.0 { (glow.strength, (inner * half).max(0.25 * (inner / 0.01).min(1.0))) } else { (0.0, 0.0) };
    let tau = if inner > 0.0 { glow.tau() } else { 0.0 };
    let flow_lit = if gel.liquid_glow > 0.0 && look.flow_glow { gel.flow_glow } else { 0.0 };
    let flow_clr = if look.flow_clear { gel.flow_clear.clamp(-1.0, 1.0) } else { 0.0 };
    let flake_glow = if look.flake_glow >= 0.0 { look.flake_glow } else { sa };
    let surface = if gel.surface_strength > 0.0 { gel.surface } else { 0 };
    let st = &maps.surface;
    let (cx, cy) = (l + maps.middle.0 * s, t + maps.middle.1 * s);
    // The spine its round ends are drawn round: the box, its half width in from each side.
    let (mx, my) = ((l + r) / 2.0, (t + b) / 2.0);
    let spine = [(l + half).min(mx), (t + half).min(my), (r - half).max(mx), (b - half).max(my)];
    let (dye, solid) = maps.base;
    [
        [tau, glow.bloom, 0.0, gel.soft * s],
        [0.0, 0.0, 10.0 * s, gel.fullness.clamp(0.0, 1.0)],
        [col(lamp.color, 16), col(lamp.color, 8), col(lamp.color, 0), lamp.strength],
        [lamp.x, lamp.y, lamp.z, lamp.ambient],
        [gel.emission[0], gel.emission[1], gel.emission[2], gel.cloud.clamp(0.0, 1.0)],
        [gel.clear_thin.clamp(0.0, 3.0), if gel.clear_thick { 1.0 } else { 0.0 }, flow_clr, 0.0],
        [gel.liquid_glow.max(0.0), glow.thickness.clamp(engine::frame::glow::MIN_SHELL, 1.0), glow.tau(), flow_lit],
        [glow.edge_focus, glow.edge_focus, gel.gloss.clamp(0.0, 1.0), gel.reflect.clamp(0.0, 1.0)],
        [gel.skin_tight.clamp(0.0, 1.0), skin_reach(gel.skin_tight), -1e5, -1e5],
        [surface as f32, gel.surface_strength, gel.surface_size, st.time],
        [st.offset.0, st.offset.1, st.warp, 0.0],
        [st.zoom, st.clock, look.ink, look.pearl],
        st.turn,
        st.waves,
        [cx, cy, maps.radius * s, 1.0],
        [look.brightness, look.size, 0.0, 0.0],
        [maps.reach.0, maps.reach.1, maps.cells.0, maps.cells.1],
        [maps.glint_cols as f32, maps.glint_rows as f32, maps.glint_cell, 0.0],
        [
            if look.flake_gloss >= 0.0 { look.flake_gloss } else { gel.gloss },
            if look.flake_reflect >= 0.0 { look.flake_reflect } else { gel.reflect },
            flake_glow,
            0.0,
        ],
        [look.surface_from_liquid, look.see_through, size.0 as f32, size.1 as f32],
        [dye[0], dye[1], dye[2], solid],
        [sa, ia, half, 1.0],
        [gel.emission[0], gel.emission[1], gel.emission[2], 1.0],
        spine,
    ]
}

/// Skin tightness as the membrane's screening length, radii (swipely's `GooPass.skinReach`).
fn skin_reach(skin: f32) -> f32 {
    let t = skin.clamp(0.0, 1.0);
    0.25 * t / (1.0 - t).max(0.02)
}

impl Gpu {
    fn new() -> windows::core::Result<Self> {
        // SAFETY: plain Direct3D and DXGI calls; every pointer handed over lives through its call.
        unsafe {
            // The integrated graphics first: it draws this for the least power, and its memory
            // is the processor's, so the picture comes back for free.
            let factory: IDXGIFactory6 = CreateDXGIFactory1()?;
            let adapter: IDXGIAdapter1 = factory.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_MINIMUM_POWER)?;
            let desc = adapter.GetDesc1()?;
            let len = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..len]);
            let mut device = None;
            let mut context = None;
            D3D11CreateDevice(
                &adapter.cast::<IDXGIAdapter>()?,
                D3D_DRIVER_TYPE_UNKNOWN,
                Default::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let (device, context): (ID3D11Device, ID3D11DeviceContext) =
                (device.ok_or_else(windows::core::Error::empty)?, context.ok_or_else(windows::core::Error::empty)?);
            let main = shader(&device, s!("main"))?;
            let uniforms = {
                let desc = D3D11_BUFFER_DESC {
                    ByteWidth: std::mem::size_of::<Uniforms>() as u32,
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    ..Default::default()
                };
                let mut buffer = None;
                device.CreateBuffer(&desc, None, Some(&mut buffer))?;
                buffer.ok_or_else(windows::core::Error::empty)?
            };
            // Linear and clamped, as swipely's maps are read (its glints are read texel by texel).
            let sampler = {
                let desc = D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                };
                let mut sampler = None;
                device.CreateSamplerState(&desc, Some(&mut sampler))?;
                sampler.ok_or_else(windows::core::Error::empty)?
            };
            Ok(Gpu {
                device,
                context,
                main,
                uniforms,
                sampler,
                field: None,
                maps: Default::default(),
                target: None,
                name,
            })
        }
    }

    fn draw(
        &mut self,
        field: &[f32],
        width: u32,
        height: u32,
        maps: &Maps,
        place: Place,
    ) -> windows::core::Result<Picture> {
        let (w, h) = (width as usize, height as usize);
        let numbers = uniforms(maps, &maps.gel, place, (width, height));
        let (cols, rows) = (maps.cols, maps.rows);
        let glint_size = (maps.glint_cols.max(1), maps.glint_rows.max(1));
        // SAFETY: Direct3D calls on this thread's own device; each mapped buffer is written
        // within its size and unmapped before it's used.
        unsafe {
            write(&self.context, &self.uniforms, std::slice::from_ref(&numbers))?;
            let field_data: Vec<[f32; 2]> = (0..w * h).map(|i| [field[i], 0.0]).collect();
            let field_view = fill(&self.device, &self.context, &mut self.field, &field_data)?;
            let sources: [(&[u32], (u32, u32), u32); 4] = [
                (&maps.glints, glint_size, 0),
                (&maps.liquid, (cols, rows), STILL),
                (&maps.ink, (cols, rows), 0),
                (&maps.height, (cols, rows), STILL),
            ];
            let mut views: Vec<Option<ID3D11ShaderResourceView>> = vec![Some(field_view)];
            for (slot, (data, size, none)) in self.maps.iter_mut().zip(sources) {
                views.push(Some(upload(&self.device, &self.context, slot, data, size, none)?));
            }
            if self.target.as_ref().is_none_or(|t| t.size != (width, height)) {
                self.target = None;
                self.target = Some(target(&self.device, width, height)?);
            }
            let Some(target) = self.target.as_ref() else { return Err(windows::core::Error::empty()) };
            let c = &self.context;
            c.CSSetConstantBuffers(0, Some(&[Some(self.uniforms.clone())]));
            c.CSSetShaderResources(0, Some(&views));
            c.CSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            let uavs = [Some(target.out_view.clone())];
            c.CSSetUnorderedAccessViews(0, uavs.len() as u32, Some(uavs.as_ptr()), None);
            c.CSSetShader(&self.main, None);
            c.Dispatch(width.div_ceil(8), height.div_ceil(8), 1);
            let none: [Option<ID3D11UnorderedAccessView>; 1] = Default::default();
            c.CSSetUnorderedAccessViews(0, none.len() as u32, Some(none.as_ptr()), None);
            c.CopyResource(&target.staging, &target.out);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            c.Map(&target.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let mut bgra = vec![0u8; w * h * 4];
            for y in 0..h {
                let from =
                    std::slice::from_raw_parts((mapped.pData as *const u8).add(y * mapped.RowPitch as usize), w * 4);
                bgra[y * w * 4..(y + 1) * w * 4].copy_from_slice(from);
            }
            c.Unmap(&target.staging, 0);
            Ok(Picture { width, height, bgra })
        }
    }
}

/// Puts one of the engine's maps (argb, `size` texels; empty: all `none`) in `slot`, made anew when
/// its size changes, and gives the shader's view of it. An argb word is blue, green, red, alpha
/// in memory: the texture's own order.
///
/// # Safety
/// `device` and `context` are one working device's.
unsafe fn upload(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    slot: &mut Option<Map>,
    data: &[u32],
    size: (u32, u32),
    none: u32,
) -> windows::core::Result<ID3D11ShaderResourceView> {
    // SAFETY: as the function says; rows are written within the mapped pitch.
    unsafe {
        if slot.as_ref().is_none_or(|m| m.size != size) {
            *slot = None;
            let desc = D3D11_TEXTURE2D_DESC {
                Width: size.0,
                Height: size.1,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                MiscFlags: 0,
            };
            let mut texture = None;
            device.CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture = texture.ok_or_else(windows::core::Error::empty)?;
            let mut view = None;
            device.CreateShaderResourceView(&texture.cast::<ID3D11Resource>()?, None, Some(&mut view))?;
            let view = view.ok_or_else(windows::core::Error::empty)?;
            *slot = Some(Map { size, texture, view });
        }
        let Some(map) = slot.as_ref() else { return Err(windows::core::Error::empty()) };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(&map.texture, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
        let (w, h) = (size.0 as usize, size.1 as usize);
        let full = data.len() >= w * h;
        for y in 0..h {
            let row = (mapped.pData as *mut u8).add(y * mapped.RowPitch as usize) as *mut u32;
            let row = std::slice::from_raw_parts_mut(row, w);
            if full {
                row.copy_from_slice(&data[y * w..(y + 1) * w]);
            } else {
                row.fill(none);
            }
        }
        context.Unmap(&map.texture, 0);
        Ok(map.view.clone())
    }
}

/// Compiles `entry` in the goo's shader.
///
/// # Safety
/// `device` is a working Direct3D device.
unsafe fn shader(device: &ID3D11Device, entry: PCSTR) -> windows::core::Result<ID3D11ComputeShader> {
    // SAFETY: the source and the names live through the call; the blobs are read within
    // their sizes.
    unsafe {
        let mut code: Option<ID3DBlob> = None;
        let mut errors: Option<ID3DBlob> = None;
        let made = D3DCompile(
            SHADER.as_ptr().cast(),
            SHADER.len(),
            s!("goo.hlsl"),
            None,
            None,
            entry,
            s!("cs_5_0"),
            0,
            0,
            &mut code,
            Some(&mut errors),
        );
        if let Some(errors) = errors {
            let text = std::slice::from_raw_parts(errors.GetBufferPointer() as *const u8, errors.GetBufferSize());
            log::warn!("goo: shader: {}", String::from_utf8_lossy(text).trim());
        }
        made?;
        let code = code.ok_or_else(windows::core::Error::empty)?;
        let bytes = std::slice::from_raw_parts(code.GetBufferPointer() as *const u8, code.GetBufferSize());
        let mut shader = None;
        device.CreateComputeShader(bytes, None, Some(&mut shader))?;
        shader.ok_or_else(windows::core::Error::empty)
    }
}

/// Writes `data` into the processor-written buffer `buffer`.
///
/// # Safety
/// `buffer` is a dynamic buffer at least as big as `data`.
unsafe fn write<T: Copy>(
    context: &ID3D11DeviceContext,
    buffer: &ID3D11Buffer,
    data: &[T],
) -> windows::core::Result<()> {
    // SAFETY: as the function says; the mapping is written within the data's size.
    unsafe {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
        std::ptr::copy_nonoverlapping(data.as_ptr() as *const u8, mapped.pData as *mut u8, std::mem::size_of_val(data));
        context.Unmap(buffer, 0);
        Ok(())
    }
}

/// Puts `data` in `input`, made (or made bigger) as it needs, and gives the shader's view of it.
///
/// # Safety
/// `device` and `context` are one working device's.
unsafe fn fill<T: Copy>(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    input: &mut Option<Input>,
    data: &[T],
) -> windows::core::Result<ID3D11ShaderResourceView> {
    // SAFETY: as the function says.
    unsafe {
        let need = data.len().max(1);
        if input.as_ref().is_none_or(|i| i.room < need) {
            // Room to grow, so a frame a little bigger doesn't make it again.
            let room = need + need / 4;
            let stride = std::mem::size_of::<T>() as u32;
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: stride * room as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                MiscFlags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32,
                StructureByteStride: stride,
            };
            let mut buffer = None;
            device.CreateBuffer(&desc, None, Some(&mut buffer))?;
            let buffer = buffer.ok_or_else(windows::core::Error::empty)?;
            let mut view = None;
            device.CreateShaderResourceView(&buffer, None, Some(&mut view))?;
            let view = view.ok_or_else(windows::core::Error::empty)?;
            *input = Some(Input { buffer, view, room });
        }
        let Some(input) = input.as_ref() else { return Err(windows::core::Error::empty()) };
        if !data.is_empty() {
            write(context, &input.buffer, data)?;
        }
        Ok(input.view.clone())
    }
}

/// The picture's textures at `width` by `height`.
///
/// # Safety
/// `device` is a working Direct3D device.
unsafe fn target(device: &ID3D11Device, width: u32, height: u32) -> windows::core::Result<Target> {
    // SAFETY: as the function says.
    unsafe {
        let texture = |format: DXGI_FORMAT, bind: u32, usage, cpu: u32| -> windows::core::Result<ID3D11Texture2D> {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: usage,
                BindFlags: bind,
                CPUAccessFlags: cpu,
                MiscFlags: 0,
            };
            let mut texture = None;
            device.CreateTexture2D(&desc, None, Some(&mut texture))?;
            texture.ok_or_else(windows::core::Error::empty)
        };
        let uav = |texture: &ID3D11Texture2D| -> windows::core::Result<ID3D11UnorderedAccessView> {
            let mut view = None;
            device.CreateUnorderedAccessView(&texture.cast::<ID3D11Resource>()?, None, Some(&mut view))?;
            view.ok_or_else(windows::core::Error::empty)
        };
        let bind = D3D11_BIND_UNORDERED_ACCESS.0 as u32;
        let out = texture(DXGI_FORMAT_R8G8B8A8_UNORM, bind, D3D11_USAGE_DEFAULT, 0)?;
        let staging = texture(DXGI_FORMAT_R8G8B8A8_UNORM, 0, D3D11_USAGE_STAGING, D3D11_CPU_ACCESS_READ.0 as u32)?;
        Ok(Target { size: (width, height), out_view: uav(&out)?, out, staging })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shader compiles (Direct3D compiles it when the goo is first drawn; a mistake in it
    /// would only show as the processor drawing the goo instead).
    #[test]
    fn the_shader_compiles() {
        // SAFETY: the source and names live through the call; the error blob is read within its size.
        unsafe {
            let mut code: Option<ID3DBlob> = None;
            let mut errors: Option<ID3DBlob> = None;
            let made = D3DCompile(
                SHADER.as_ptr().cast(),
                SHADER.len(),
                s!("goo.hlsl"),
                None,
                None,
                s!("main"),
                s!("cs_5_0"),
                0,
                0,
                &mut code,
                Some(&mut errors),
            );
            let text = errors
                .map(|e| {
                    String::from_utf8_lossy(std::slice::from_raw_parts(
                        e.GetBufferPointer() as *const u8,
                        e.GetBufferSize(),
                    ))
                    .into_owned()
                })
                .unwrap_or_default();
            assert!(made.is_ok() && code.is_some(), "{text}");
        }
    }
}
