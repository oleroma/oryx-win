//! The goo drawn on the graphics card (Direct3D 11 compute shaders, `goo.hlsl`): the same
//! picture `oryx_win::raster::goo` draws on the processor, at a fraction of the cost. It runs on
//! the integrated graphics when there is one (the least power, and the picture comes back
//! from memory the processor shares), else on whatever card there is; with none that works,
//! `draw` gives nothing and the processor draws it.

use oryx_win::raster::{GooLook, Picture, Point};
use std::cell::RefCell;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0, ID3DBlob};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_SHADER_RESOURCE, D3D11_BIND_UNORDERED_ACCESS, D3D11_BUFFER_DESC,
    D3D11_CPU_ACCESS_READ, D3D11_CPU_ACCESS_WRITE, D3D11_CREATE_DEVICE_FLAG, D3D11_MAP_READ, D3D11_MAP_WRITE_DISCARD,
    D3D11_MAPPED_SUBRESOURCE, D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Buffer,
    ID3D11ComputeShader, ID3D11Device, ID3D11DeviceContext, ID3D11Resource, ID3D11ShaderResourceView, ID3D11Texture2D,
    ID3D11UnorderedAccessView,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R32_UINT, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_GPU_PREFERENCE_MINIMUM_POWER, IDXGIAdapter, IDXGIAdapter1, IDXGIFactory6,
};
use windows::core::{Interface, PCSTR, s};

const SHADER: &str = include_str!("goo.hlsl");

/// The look's numbers as the shader's `Look` takes them, in its order.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Look {
    emission: [f32; 3],
    skin: f32,
    body: [f32; 3],
    sh: f32,
    edge_focus: f32,
    liquid_glow: f32,
    flow_glow: f32,
    flow_clear: f32,
    clear_thin: f32,
    f0: f32,
    flakes: f32,
    glint: f32,
    half_px: f32,
    see: f32,
    inner: f32,
    flake_count: f32,
    origin: [f32; 2],
    cell: [f32; 2],
    grid: [u32; 2],
    size: [u32; 2],
    spot_r: f32,
    spot_rho: f32,
    spot_dim: f32,
    pad: f32,
}

/// A buffer the processor writes each picture, and the shader's view of it.
struct Input {
    buffer: ID3D11Buffer,
    view: ID3D11ShaderResourceView,
    /// How many elements it holds.
    room: usize,
}

/// The pictures' own textures, for one size.
struct Target {
    size: (u32, u32),
    out: ID3D11Texture2D,
    out_view: ID3D11UnorderedAccessView,
    staging: ID3D11Texture2D,
    specks: [ID3D11UnorderedAccessView; 2],
}

struct Gpu {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    specks: ID3D11ComputeShader,
    main: ID3D11ComputeShader,
    look: ID3D11Buffer,
    /// The distance field (two floats a pixel), the liquid's cells (two float4s each) and the
    /// flakes (a float4 each).
    field: Option<Input>,
    cells: Option<Input>,
    flakes: Option<Input>,
    target: Option<Target>,
    name: String,
}

thread_local! {
    /// The graphics card's state, made the first time, or why it couldn't be.
    static GPU: RefCell<Option<Result<Gpu, ()>>> = const { RefCell::new(None) };
}

/// The goo, as `oryx_win::raster::goo` draws it, drawn on the graphics card; None where no card
/// can, and the processor draws it instead.
pub fn draw(
    (field, depths): (&[f32], &[f32]),
    width: u32,
    height: u32,
    liquid: &oryx_win::goo::Field,
    origin: Point,
    cell: Point,
    look: GooLook,
) -> Option<Picture> {
    let (w, h) = (width as usize, height as usize);
    if liquid.cells.is_empty() || w * h == 0 || field.len().min(depths.len()) < w * h {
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
        match made.draw((field, depths), width, height, liquid, origin, cell, look) {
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

/// To linear light (swipely's 2.2 power).
fn lin(c: [f32; 3]) -> [f32; 3] {
    c.map(|v| v.max(0.0).powf(2.2))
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
            let specks = shader(&device, s!("specks"))?;
            let main = shader(&device, s!("main"))?;
            let look = {
                let desc = D3D11_BUFFER_DESC {
                    ByteWidth: std::mem::size_of::<Look>() as u32,
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    ..Default::default()
                };
                let mut buffer = None;
                device.CreateBuffer(&desc, None, Some(&mut buffer))?;
                buffer.ok_or_else(windows::core::Error::empty)?
            };
            Ok(Gpu { device, context, specks, main, look, field: None, cells: None, flakes: None, target: None, name })
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        (field, depths): (&[f32], &[f32]),
        width: u32,
        height: u32,
        liquid: &oryx_win::goo::Field,
        origin: Point,
        cell: Point,
        look: GooLook,
    ) -> windows::core::Result<Picture> {
        let (w, h) = (width as usize, height as usize);
        let physics = &liquid.physics;
        let look = GooLook { flakes: physics.sparkles, flake_size: physics.sparkle_size, glint: physics.glint, ..look };
        let sh = look.skin_thickness.clamp(0.001, 1.0);
        let half = look.half.max(1.0);
        let r0 = 0.035 * look.flake_size * half;
        let r = r0.max(1.5);
        let flakes = if look.flakes > 0.0 { liquid.flakes.len() } else { 0 };
        let numbers = Look {
            emission: lin(look.emission),
            skin: look.skin,
            body: lin(oryx_win::goo::BODY_DYE),
            sh,
            edge_focus: look.edge_focus,
            liquid_glow: look.liquid_glow,
            flow_glow: look.flow_glow,
            flow_clear: look.flow_clear,
            clear_thin: look.clear_thin,
            f0: 0.02 + 0.9 * look.reflect * look.reflect,
            flakes: look.flakes,
            glint: look.glint,
            half_px: half,
            see: physics.see_through.clamp(0.0, 1.0),
            inner: (sh * (2.0 - sh)).sqrt(),
            flake_count: flakes as f32,
            origin: [origin.0, origin.1],
            cell: [cell.0, cell.1],
            grid: [liquid.width as u32, liquid.height as u32],
            size: [width, height],
            spot_r: r,
            spot_rho: 1.7 * r,
            spot_dim: r0 * r0 / (r * r),
            pad: 0.0,
        };
        // SAFETY: Direct3D calls on this thread's own device; each mapped buffer is written
        // within its size and unmapped before it's used.
        unsafe {
            write(&self.context, &self.look, std::slice::from_ref(&numbers))?;
            let field_data: Vec<[f32; 2]> = (0..w * h).map(|i| [field[i], depths[i]]).collect();
            let cell_data: Vec<[f32; 4]> = liquid
                .cells
                .iter()
                .flat_map(|c| {
                    let l = lin(c.colour);
                    [
                        [l[0] * c.amount, l[1] * c.amount, l[2] * c.amount, c.amount],
                        [c.depth, c.tilt.0, c.tilt.1, c.stir],
                    ]
                })
                .collect();
            let flake_data: Vec<[f32; 4]> = liquid.flakes.iter().map(|&(x, y, catch)| [x, y, catch, 0.0]).collect();
            let field_view = fill(&self.device, &self.context, &mut self.field, &field_data)?;
            let cell_view = fill(&self.device, &self.context, &mut self.cells, &cell_data)?;
            let flake_view = fill(&self.device, &self.context, &mut self.flakes, &flake_data)?;
            if self.target.as_ref().is_none_or(|t| t.size != (width, height)) {
                self.target = None;
                self.target = Some(target(&self.device, width, height)?);
            }
            let Some(target) = self.target.as_ref() else { return Err(windows::core::Error::empty()) };
            let c = &self.context;
            for speck in &target.specks {
                c.ClearUnorderedAccessViewUint(speck, &[0; 4]);
            }
            c.CSSetConstantBuffers(0, Some(&[Some(self.look.clone())]));
            c.CSSetShaderResources(0, Some(&[Some(field_view), Some(cell_view), Some(flake_view)]));
            let uavs = [Some(target.out_view.clone()), Some(target.specks[0].clone()), Some(target.specks[1].clone())];
            c.CSSetUnorderedAccessViews(0, uavs.len() as u32, Some(uavs.as_ptr()), None);
            if flakes > 0 {
                c.CSSetShader(&self.specks, None);
                c.Dispatch((flakes as u32).div_ceil(64), 1, 1);
            }
            c.CSSetShader(&self.main, None);
            c.Dispatch(width.div_ceil(8), height.div_ceil(8), 1);
            let none: [Option<ID3D11UnorderedAccessView>; 3] = Default::default();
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
        let a = texture(DXGI_FORMAT_R32_UINT, bind, D3D11_USAGE_DEFAULT, 0)?;
        let b = texture(DXGI_FORMAT_R32_UINT, bind, D3D11_USAGE_DEFAULT, 0)?;
        Ok(Target { size: (width, height), out_view: uav(&out)?, out, staging, specks: [uav(&a)?, uav(&b)?] })
    }
}
