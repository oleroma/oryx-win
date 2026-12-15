//! The goo drawn on the graphics card (a Direct3D 11 compute shader, `goo.hlsl`): swipely's goo
//! shader ported line by line, reading the shared engine's maps as swipely's reads them, so the frame
//! shows the phone's picture. It runs on the integrated graphics when there is one (the least power,
//! and the picture comes back from memory the processor shares), else on whatever card there is;
//! with none that works, `draw` gives nothing and the processor draws it.

use oryx_win::gel_shader::{Place, STILL, Uniforms, uniforms};
use oryx_win::liquid::Maps;
use oryx_win::raster::Picture;
use std::cell::RefCell;
use std::sync::Arc;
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

/// The goo's shader: the frame's part (goo.hlsl) with the look, shared with swipely, put in at its
/// "// @look" line. The look is the running engine's (an engine.dll brings its own), with the
/// engine's generation it was made for.
fn shader_source() -> (u32, std::sync::Arc<String>) {
    use std::sync::{Arc, Mutex};
    static MADE: Mutex<Option<(u32, Arc<String>)>> = Mutex::new(None);
    let (generation, _) = engine::link::current();
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((g, s)) = made.as_ref()
        && *g == generation
    {
        return (*g, s.clone());
    }
    let source = Arc::new(engine::look::splice(include_str!("goo.hlsl"), &engine::link::look_hlsl()));
    *made = Some((generation, source.clone()));
    (generation, source)
}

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
    /// What's in `field`: the shape's field and Shallows' cover it was made from, at that size.
    /// Held, so the same ones are known again by their address: the field changes only with the
    /// frame's shape and the cover with the text, not with every frame of the liquid.
    field_from: Option<FieldFrom>,
    /// The glints, the flow, the dye and the surface.
    maps: [Option<Map>; 4],
    target: Option<Target>,
    name: String,
    /// The engine generation its shader's look came from (`engine::link`).
    look: u32,
}

thread_local! {
    /// The graphics card's state, made the first time, or why it couldn't be.
    static GPU: RefCell<Option<Result<Gpu, ()>>> = const { RefCell::new(None) };
}

/// The goo, as swipely's shader draws it, drawn on the graphics card; None where no card can, or
/// the liquid has no engine maps, and the processor draws it instead.
/// A shape's distance field and its smoothed depths (see `shape::fields`).
pub type Shape = Arc<(Vec<f32>, Vec<f32>)>;

/// What a field sent to the card was made from: the shape's field, Shallows' cover, the size.
type FieldFrom = (Shape, Option<Arc<Vec<f32>>>, (u32, u32));

pub fn draw(shape: &Shape, width: u32, height: u32, liquid: &oryx_win::goo::Field, place: Place) -> Option<Picture> {
    let field = &shape.0;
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
        // A swapped engine brings its own look: the shader is made again. A look that doesn't
        // compile against this Oryx's shader keeps the one it has.
        let now = engine::link::current().0;
        if matches!(gpu.as_ref(), Some(Ok(made)) if made.look != now) {
            match Gpu::new() {
                Ok(fresh) => {
                    log::info!("goo: the look made again for {}", engine::link::status());
                    *gpu = Some(Ok(fresh));
                }
                Err(err) => {
                    log::warn!("goo: the new engine's look doesn't fit this Oryx, kept the old one: {err}");
                    if let Some(Ok(made)) = gpu.as_mut() {
                        made.look = now;
                    }
                }
            }
        }
        let Some(Ok(made)) = gpu.as_mut() else { return None };
        match made.draw(shape, width, height, maps, place) {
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
            let (look, source) = shader_source();
            let main = shader(&device, &source, s!("main"))?;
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
                field_from: None,
                maps: Default::default(),
                target: None,
                name,
                look,
            })
        }
    }

    fn draw(
        &mut self,
        shape: &Shape,
        width: u32,
        height: u32,
        maps: &Maps,
        place: Place,
    ) -> windows::core::Result<Picture> {
        let numbers = uniforms(maps, &maps.gel, place, (width, height));
        let (cols, rows) = (maps.cols, maps.rows);
        let glint_size = (maps.glint_cols.max(1), maps.glint_rows.max(1));
        let sources: [(&[u32], (u32, u32), u32); 4] = [
            (&maps.glints, glint_size, 0),
            (&maps.liquid, (cols, rows), STILL),
            (&maps.ink, (cols, rows), 0),
            (&maps.height, (cols, rows), STILL),
        ];
        let shoal = maps
            .shoal
            .as_ref()
            .map(|s| oryx_win::shallows::pixels(s, width, height, (place.bounds.0, place.bounds.1), place.scale));
        let same = self.field_from.as_ref().is_some_and(|(was, cover, size)| {
            Arc::ptr_eq(was, shape)
                && *size == (width, height)
                && match (cover, &shoal) {
                    (None, None) => true,
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    _ => false,
                }
        });
        let field = (!same).then(|| (shape.0.as_slice(), shoal.as_deref().map(|v| v.as_slice())));
        // Forgotten while it's being sent, so a failed send is sent again next time.
        self.field_from = None;
        let picture = self.draw_with(&numbers, field, width, height, sources)?;
        self.field_from = Some((shape.clone(), shoal, (width, height)));
        Ok(picture)
    }

    /// Draws with these constants, field and maps (the glints, the flow, the dye and the
    /// surface: argb words, their size, and what an empty one holds). `field` None draws with
    /// the field sent before.
    fn draw_with(
        &mut self,
        numbers: &Uniforms,
        field: Option<(&[f32], Option<&[f32]>)>,
        width: u32,
        height: u32,
        sources: [(&[u32], (u32, u32), u32); 4],
    ) -> windows::core::Result<Picture> {
        let (w, h) = (width as usize, height as usize);
        // SAFETY: Direct3D calls on this thread's own device; each mapped buffer is written
        // within its size and unmapped before it's used.
        unsafe {
            write(&self.context, &self.uniforms, std::slice::from_ref(numbers))?;
            let field_view = match field {
                Some((field, shoal)) => {
                    // y: Shallows' cover at the pixel (shoalAt), 0 where there's none.
                    let shoal = shoal.filter(|c| c.len() >= w * h);
                    let field_data: Vec<[f32; 2]> =
                        (0..w * h).map(|i| [field[i], shoal.map_or(0.0, |c| c[i])]).collect();
                    fill(&self.device, &self.context, &mut self.field, &field_data)?
                }
                None => self.field.as_ref().map(|f| f.view.clone()).ok_or_else(windows::core::Error::empty)?,
            };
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
unsafe fn shader(device: &ID3D11Device, source: &str, entry: PCSTR) -> windows::core::Result<ID3D11ComputeShader> {
    // SAFETY: the source and the names live through the call; the blobs are read within
    // their sizes.
    unsafe {
        let mut code: Option<ID3DBlob> = None;
        let mut errors: Option<ID3DBlob> = None;
        let made = D3DCompile(
            source.as_ptr().cast(),
            source.len(),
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
            let (_, source) = shader_source();
            let made = D3DCompile(
                source.as_ptr().cast(),
                source.len(),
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

    /// The card draws the look's golden scenes (engine/spec/look) as the frame's shader, on a round
    /// frame: the pictures go to build/look-golden/pc, for modules' check
    /// (`LOOK_CHECK=<that folder> cargo test --test look_golden` in engine/rust).
    #[test]
    fn the_card_draws_the_golden_scenes() {
        use engine::look::golden::{self, SIZE, png};
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let text = std::fs::read_to_string(here.join("engine/spec/look/scenes.txt")).expect("scenes.txt");
        let out = here.join("build/look-golden/pc");
        std::fs::create_dir_all(&out).unwrap();
        let Ok(mut gpu) = Gpu::new() else {
            eprintln!("no graphics card: nothing drawn");
            return;
        };
        let n = SIZE as u32;
        let c = SIZE as f32 / 2.0;
        for scene in golden::scenes(&text) {
            let v = |k: &str, i: usize| scene.n(k, 4)[i];
            let r = scene.f("shape.r");
            let reach = v("flowS", 2);
            let cells = scene.f("cells");
            // The frame's distance inside its edge, a pixel each: a circle, its middle c.
            let field: Vec<f32> = (0..SIZE * SIZE)
                .map(|i| {
                    let (x, y) = ((i % SIZE) as f32 + 0.5 - c, (i / SIZE) as f32 + 0.5 - c);
                    r - (x * x + y * y).sqrt()
                })
                .collect();
            let four = |k: &str| [v(k, 0), v(k, 1), v(k, 2), v(k, 3)];
            let numbers: Uniforms = [
                [v("fxA", 0), v("fxA", 1), v("fxB", 0), 0.0],
                [v("fxF", 0), v("fxF", 1), 10.0, scene.f("fullness")],
                four("lightCol"),
                four("lamp"),
                [v("emitCol", 0), v("emitCol", 1), v("emitCol", 2), scene.f("cloud")],
                [scene.f("clr"), v("thk", 0), v("thk", 1), scene.f("glowOver")],
                four("lqG"),
                [v("edgeN", 0), v("edgeN", 1), v("gelM", 0), v("gelM", 1)],
                [v("skinK", 0), v("skinK", 1), v("surfF", 0), v("surfF", 1)],
                four("surf"),
                [v("surfM", 0), v("surfM", 1), v("surfM", 2), scene.f("flowAge")],
                [v("surfK", 0), v("surfK", 1), v("liqK", 0), v("liqK", 1)],
                four("surfD"),
                four("surfW"),
                [v("flowK", 0), v("flowK", 1), v("flowK", 2), 1.0],
                [v("flowS", 0), v("flowS", 1), 0.0, 0.0],
                [reach, reach, cells, cells],
                [128.0, 128.0, 2.0 * reach / 128.0, 0.0],
                [v("flake", 0), v("flake", 1), v("flake", 2), 0.0],
                [v("hgtK", 0), v("hgtK", 1), SIZE as f32, SIZE as f32],
                four("shape.ca"),
                [scene.f("shape.sa"), scene.f("shape.ia"), r, scene.f("shape.pa")],
                four("shape.ga"),
                [c, c, c, c],
                four("glw"),
                [0.0; 4],
            ];
            let maps = golden::maps(cells as usize, scene.f("maps.seed") as u32);
            let argb: Vec<Vec<u32>> = maps
                .iter()
                .map(|m| m.px.iter().map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]])).collect())
                .collect();
            let size = |m: &golden::Map| (m.w as u32, m.h as u32);
            let sources: [(&[u32], (u32, u32), u32); 4] = [
                (&argb[3], size(&maps[3]), 0),
                (&argb[0], size(&maps[0]), STILL),
                (&argb[1], size(&maps[1]), 0),
                (&argb[2], size(&maps[2]), STILL),
            ];
            let pic = gpu.draw_with(&numbers, Some((&field, None)), n, n, sources).expect("drawn");
            let rgba: Vec<u8> = pic.bgra.chunks(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
            std::fs::write(out.join(format!("{}.png", scene.name)), png::encode(SIZE, SIZE, &rgba)).unwrap();
        }
    }
}
