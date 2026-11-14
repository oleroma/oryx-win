//! Icons from files picked for a deck item: pictures as they are, and the first icon in an
//! .ico, .exe or .dll. Loaded off the UI thread and kept in the [Store] by path.

use super::store::Store;
use gpui::{App, Image, ImageFormat};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::Arc;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    GetDIBits, GetObjectW, HBITMAP, HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW};

/// Icons from .ico, .exe and .dll files are taken at this size in pixels.
const SIZE: u32 = 64;
/// Bigger pictures aren't icons, and would only slow the deck down.
const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// Loads the icons of these files that aren't loaded or loading yet, then redraws.
pub fn ensure<'a>(paths: impl IntoIterator<Item = &'a str>, cx: &mut App) {
    for path in paths {
        if cx.global_mut::<Store>().file_icons_asked.insert(path.to_string()) {
            spawn_load(path.to_string(), cx);
        }
    }
}

/// Loads the file's icon again, for a file just picked, which may have changed since.
pub fn reload(path: &str, cx: &mut App) {
    cx.global_mut::<Store>().file_icons_asked.insert(path.to_string());
    spawn_load(path.to_string(), cx);
}

fn spawn_load(path: String, cx: &mut App) {
    cx.spawn(async move |cx| {
        let file = path.clone();
        let image = cx.background_executor().spawn(async move { load(Path::new(&file)) }).await;
        cx.update(|cx| {
            let store = cx.global_mut::<Store>();
            match image {
                Some(image) => {
                    store.file_icons.insert(path.clone(), image);
                    store.file_icons_failed.remove(&path);
                }
                None => {
                    log::warn!("deck: no icon in the picked file");
                    store.file_icons.remove(&path);
                    store.file_icons_failed.insert(path);
                }
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

/// The file's picture, or the first icon in it. None when it has none or can't be read.
pub fn load(path: &Path) -> Option<Arc<Image>> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    let format = match extension.as_str() {
        "png" => ImageFormat::Png,
        "svg" => ImageFormat::Svg,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "bmp" => ImageFormat::Bmp,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        _ => return extracted(path),
    };
    if std::fs::metadata(path).ok()?.len() > MAX_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Some(Arc::new(Image::from_bytes(format, bytes)))
}

/// The first icon in an .ico, .exe or .dll (or any file Windows can take icons from), as a PNG.
fn extracted(path: &Path) -> Option<Arc<Image>> {
    let (width, height, mut pixels) = unsafe { first_icon(path)? };
    pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    let mut png = Vec::new();
    use image::ImageEncoder;
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&pixels, width, height, image::ExtendedColorType::Rgba8)
        .ok()?;
    Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
}

/// The file's first icon as straight-alpha BGRA.
unsafe fn first_icon(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    let mut name = [0u16; 260];
    if wide.len() >= name.len() {
        return None;
    }
    name[..wide.len()].copy_from_slice(&wide);
    let mut icons = [HICON::default()];
    let mut id = 0u32;
    let found = unsafe { PrivateExtractIconsW(&name, 0, SIZE as i32, SIZE as i32, Some(&mut icons), Some(&mut id), 0) };
    if found == 0 || found == u32::MAX || icons[0].is_invalid() {
        return None;
    }
    let pixels = unsafe { icon_pixels(icons[0]) };
    unsafe { _ = DestroyIcon(icons[0]) };
    pixels
}

/// An icon's pixels. Icons with no alpha of their own take it from their mask.
unsafe fn icon_pixels(icon: HICON) -> Option<(u32, u32, Vec<u8>)> {
    let mut info = ICONINFO::default();
    unsafe { GetIconInfo(icon, &mut info).ok()? };
    let color = if info.hbmColor.is_invalid() { None } else { unsafe { bitmap_bits(info.hbmColor) } };
    let mask = unsafe { bitmap_bits(info.hbmMask) };
    unsafe {
        _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
        _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
    }
    // Monochrome icons have no color bitmap; they're rare enough to skip.
    let (width, height, mut bgra) = color?;
    if !bgra.as_chunks::<4>().0.iter().any(|p| p[3] != 0) {
        match mask {
            // A set mask bit is see-through.
            Some((w, h, mask)) if w == width && h >= height => {
                for (p, m) in bgra.as_chunks_mut::<4>().0.iter_mut().zip(mask.as_chunks::<4>().0) {
                    p[3] = if m[0] == 0 { 255 } else { 0 };
                }
            }
            _ => bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255),
        }
    }
    Some((width, height, bgra))
}

/// A bitmap's pixels as 32-bit BGRA, rows top-down.
unsafe fn bitmap_bits(bitmap: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let mut info = BITMAP::default();
        if GetObjectW(HGDIOBJ(bitmap.0), size_of::<BITMAP>() as i32, Some((&mut info as *mut BITMAP).cast())) == 0 {
            return None;
        }
        let (width, height) = (info.bmWidth.unsigned_abs(), info.bmHeight.unsigned_abs());
        if width == 0 || height == 0 || width > 1024 || height > 2048 {
            return None;
        }
        let mut bgra = vec![0u8; (width * height * 4) as usize];
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = CreateCompatibleDC(None);
        let lines = GetDIBits(dc, bitmap, 0, height, Some(bgra.as_mut_ptr().cast()), &mut header, DIB_RGB_COLORS);
        _ = DeleteDC(dc);
        (lines != 0).then_some((width, height, bgra))
    }
}
