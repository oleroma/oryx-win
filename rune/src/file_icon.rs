//! Icons from files picked for a deck item, as the GPUI Oryx has them: pictures as they are, and
//! the first icon in an .ico, .exe or .dll. Read off the UI thread; the launcher and Settings
//! both show them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use rune::Pixels;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    GetDIBits, GetObjectW, HBITMAP, HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW};

/// Icons from .ico, .exe and .dll files are taken at this size in pixels.
const SIZE: u32 = 64;
/// Bigger pictures aren't icons, and would only slow the deck down.
const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// A file's icon as read: straight RGBA, or None when it has none.
type Read = Option<(u32, u32, Vec<u8>)>;

/// What the loading threads read, by path, until the UI thread takes it.
static READ: Mutex<Vec<(String, Read)>> = Mutex::new(Vec::new());
/// Goes up each time an icon is read, so windows know to draw again.
static VERSION: AtomicU64 = AtomicU64::new(0);

enum Slot {
    Loading,
    Ready(Pixels),
    Failed,
}

thread_local! {
    static ICONS: RefCell<HashMap<String, Slot>> = RefCell::new(HashMap::new());
}

/// Goes up each time an icon arrives.
pub fn version() -> u64 {
    VERSION.load(Ordering::Relaxed)
}

/// The file's icon, once read; asking starts reading it.
pub fn get(path: &str) -> Option<Pixels> {
    take_read();
    ICONS.with(|icons| {
        let mut icons = icons.borrow_mut();
        match icons.get(path) {
            Some(Slot::Ready(pixels)) => Some(pixels.clone()),
            Some(_) => None,
            None => {
                icons.insert(path.to_string(), Slot::Loading);
                spawn(path.to_string());
                None
            }
        }
    })
}

/// Whether the file had no icon Oryx could read.
pub fn failed(path: &str) -> bool {
    take_read();
    ICONS.with(|icons| matches!(icons.borrow().get(path), Some(Slot::Failed)))
}

/// Reads the file's icon again, for a file just picked, which may have changed since.
pub fn reload(path: &str) {
    ICONS.with(|icons| icons.borrow_mut().insert(path.to_string(), Slot::Loading));
    spawn(path.to_string());
}

fn take_read() {
    let read = std::mem::take(&mut *READ.lock().unwrap_or_else(|e| e.into_inner()));
    if read.is_empty() {
        return;
    }
    ICONS.with(|icons| {
        let mut icons = icons.borrow_mut();
        for (path, read) in read {
            let slot = match read {
                Some((w, h, rgba)) => Slot::Ready(Pixels::from_rgba(w, h, rgba)),
                None => {
                    log::warn!("deck: no icon in the picked file");
                    Slot::Failed
                }
            };
            icons.insert(path, slot);
        }
    });
}

fn spawn(path: String) {
    std::thread::spawn(move || {
        let read = load(Path::new(&path));
        READ.lock().unwrap_or_else(|e| e.into_inner()).push((path, read));
        VERSION.fetch_add(1, Ordering::Relaxed);
    });
}

/// The file's picture, or the first icon in it.
fn load(path: &Path) -> Read {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp" | "svg") {
        if std::fs::metadata(path).ok()?.len() > MAX_BYTES {
            return None;
        }
        let image = image::load_from_memory(&std::fs::read(path).ok()?).ok()?.into_rgba8();
        let (w, h) = image.dimensions();
        return Some((w, h, image.into_raw()));
    }
    let (width, height, mut pixels) = unsafe { first_icon(path)? };
    pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    Some((width, height, pixels))
}

/// The file's first icon as straight-alpha BGRA.
unsafe fn first_icon(path: &Path) -> Read {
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
unsafe fn icon_pixels(icon: HICON) -> Read {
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
unsafe fn bitmap_bits(bitmap: HBITMAP) -> Read {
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
