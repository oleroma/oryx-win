//! Finding apps and their icons through the shell. Everything here is slow COM work, so it runs
//! on the scan thread, never on the UI thread.

use oryx_win::apps::Found;
use oryx_win::icons::IconPixels;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{PROPERTYKEY, SIZE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    GetDIBits, GetObjectW, HBITMAP, HGDIOBJ,
};
use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItem2, IShellItemImageFactory, IShellLinkW,
    KF_FLAG_DEFAULT, SHCreateItemFromParsingName, SHGetKnownFolderItem, SIGDN, SIGDN_NORMALDISPLAY,
    SIGDN_PARENTRELATIVEPARSING, SIIGBF_ICONONLY, ShellLink,
};
use windows::core::{GUID, HSTRING, Interface, PWSTR};

/// Icons are kept at this size in pixels: sharp up to about 170% scale for 28 DIP icons.
pub const ICON_SIZE: u32 = 48;

/// COM set up for the shell on the calling thread. Call once per thread.
pub fn init_com() {
    unsafe { _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
}

/// Everything in the Start menu: `shell:AppsFolder` (Store and desktop apps alike) and the
/// shortcut files in both Start menu folders.
pub fn scan() -> Vec<Found> {
    let mut found = apps_folder().unwrap_or_else(|err| {
        log::warn!("scan: shell:AppsFolder failed: {err}");
        Vec::new()
    });
    for dir in start_menu_dirs() {
        shortcuts(&dir, &mut found);
    }
    found
}

fn start_menu_dirs() -> Vec<PathBuf> {
    ["APPDATA", "ProgramData"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|base| PathBuf::from(base).join("Microsoft\\Windows\\Start Menu\\Programs"))
        .collect()
}

/// The Start menu folders, for watching them for changes.
pub fn watched_dirs() -> Vec<PathBuf> {
    start_menu_dirs()
}

fn apps_folder() -> windows::core::Result<Vec<Found>> {
    let mut found = Vec::new();
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut batch = [None];
            let mut fetched = 0;
            items.Next(&mut batch, Some(&mut fetched))?;
            let Some(item) = batch[0].take().filter(|_| fetched == 1) else { break };
            let (Some(name), Some(parsing)) =
                (display_name(&item, SIGDN_NORMALDISPLAY), display_name(&item, SIGDN_PARENTRELATIVEPARSING))
            else {
                continue;
            };
            let target =
                item.cast::<IShellItem2>().ok().and_then(|item| string_property(&item, &PKEY_Link_TargetParsingPath));
            let target_exists = target.as_deref().is_none_or(local_file_exists);
            let open = format!("shell:AppsFolder\\{parsing}");
            found.push(Found { name, id: open.clone(), open, apps_folder: true, target, target_exists });
        }
    }
    Ok(found)
}

/// `.lnk` and `.url` files under `dir`, for apps `shell:AppsFolder` doesn't list.
fn shortcuts(dir: &Path, found: &mut Vec<Found>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            shortcuts(&path, found);
            continue;
        }
        let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
        let target = match ext.as_deref() {
            Some("lnk") => shortcut_target(&path),
            Some("url") => None,
            _ => continue,
        };
        let Some(name) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        let target_exists = target.as_deref().is_none_or(local_file_exists);
        let open = path.to_string_lossy().into_owned();
        found.push(Found { name: name.to_string(), id: open.clone(), open, apps_folder: false, target, target_exists });
    }
}

fn shortcut_target(path: &Path) -> Option<String> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(path.as_os_str()), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        // Flags 0: the raw path, without asking the shell to resolve (which can hit the network).
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        (len > 0).then(|| String::from_utf16_lossy(&buf[..len]))
    }
}

/// False only for a local path that is missing. Network paths count as present: checking them
/// could block for seconds.
fn local_file_exists(path: &str) -> bool {
    let local = path.len() > 2 && path.as_bytes()[1] == b':' && !path.starts_with("\\\\");
    !local || Path::new(path).exists()
}

unsafe fn display_name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    unsafe { item.GetDisplayName(kind).ok().map(|text| take_string(text)) }
}

unsafe fn string_property(item: &IShellItem2, key: &PROPERTYKEY) -> Option<String> {
    unsafe { item.GetString(key).ok().map(|text| take_string(text)).filter(|s| !s.is_empty()) }
}

/// Copies and frees a string the shell allocated.
unsafe fn take_string(text: PWSTR) -> String {
    unsafe {
        let string = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0 as _));
        string
    }
}

/// The app's icon from the shell. Store apps whose icon comes back blank fall back to the logo
/// in their package.
pub fn icon(open: &str) -> Option<IconPixels> {
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(open), None).ok()?;
        let size = SIZE { cx: ICON_SIZE as i32, cy: ICON_SIZE as i32 };
        let bitmap = factory.GetImage(size, SIIGBF_ICONONLY).ok();
        if let Some(pixels) = bitmap.and_then(|bitmap| bitmap_pixels(bitmap)) {
            return Some(pixels);
        }
        let item: IShellItem2 = factory.cast().ok()?;
        package_logo(&item)
    }
}

/// Reads a 32-bit bitmap from the shell (premultiplied BGRA) as straight BGRA, then frees it.
/// None when it's fully transparent.
unsafe fn bitmap_pixels(bitmap: HBITMAP) -> Option<IconPixels> {
    unsafe {
        let mut info = BITMAP::default();
        let ok = GetObjectW(HGDIOBJ(bitmap.0), size_of::<BITMAP>() as i32, Some((&mut info as *mut BITMAP).cast()));
        let (width, height) = (info.bmWidth.unsigned_abs(), info.bmHeight.unsigned_abs());
        let mut bgra = vec![0u8; (width * height * 4) as usize];
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                // Negative: rows top-down.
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
        _ = DeleteObject(HGDIOBJ(bitmap.0));
        if ok == 0 || lines == 0 || width == 0 {
            return None;
        }
        straighten(&mut bgra)?;
        Some(IconPixels { width, height, bgra })
    }
}

/// Undoes premultiplied alpha in place. An icon with color but no alpha at all is an old
/// opaque icon and gets full alpha; one with neither is blank (None).
fn straighten(bgra: &mut [u8]) -> Option<()> {
    let has_alpha = bgra.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
    if !has_alpha {
        if bgra.as_chunks::<4>().0.iter().all(|p| p[..3] == [0, 0, 0]) {
            return None;
        }
        bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
        return Some(());
    }
    for p in bgra.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a != 0 && a != 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Some(())
}

/// System.Tile.SmallLogoPath: a Store app's logo, relative to its package.
const PKEY_TILE_SMALL_LOGO_PATH: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0x86d40b4d_9069_443c_819a_2a54090dccec), pid: 2 };
/// System.AppUserModel.PackageInstallPath.
const PKEY_PACKAGE_INSTALL_PATH: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 15 };

/// The best-fitting PNG of a Store app's logo. The manifest names "Assets\Logo.png", but the
/// files on disk carry qualifiers such as "Logo.targetsize-48.png" or "Logo.scale-200.png".
unsafe fn package_logo(item: &IShellItem2) -> Option<IconPixels> {
    let (logo, package) = unsafe {
        (string_property(item, &PKEY_TILE_SMALL_LOGO_PATH)?, string_property(item, &PKEY_PACKAGE_INSTALL_PATH)?)
    };
    let logo = Path::new(&package).join(logo);
    let stem = logo.file_stem()?.to_str()?.to_ascii_lowercase();
    let mut candidates: Vec<(u32, PathBuf)> = std::fs::read_dir(logo.parent()?)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter_map(|path| {
            let name = path.file_name()?.to_str()?.to_ascii_lowercase();
            let rest = name.strip_prefix(&stem)?.strip_suffix(".png")?;
            Some((logo_preference(rest), path))
        })
        .collect();
    candidates.sort();
    let (_, best) = candidates.first()?;
    let image = image::open(best).ok()?.into_rgba8();
    let image = image::imageops::resize(&image, ICON_SIZE, ICON_SIZE, image::imageops::FilterType::Triangle);
    let mut bgra = image.into_raw();
    bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    bgra.as_chunks::<4>().0.iter().any(|p| p[3] != 0).then_some(IconPixels {
        width: ICON_SIZE,
        height: ICON_SIZE,
        bgra,
    })
}

/// Lower is better: an unplated 48 px, then other target sizes near 48, then scales near 200%.
fn logo_preference(qualifiers: &str) -> u32 {
    let unplated = if qualifiers.contains("altform-unplated") { 0 } else { 1 };
    if let Some(size) = number_after(qualifiers, "targetsize-") {
        return unplated + 2 * size.abs_diff(ICON_SIZE);
    }
    if let Some(scale) = number_after(qualifiers, "scale-") {
        return 1000 + unplated + scale.abs_diff(200);
    }
    2000 + unplated
}

fn number_after(text: &str, prefix: &str) -> Option<u32> {
    let rest = &text[text.find(prefix)? + prefix.len()..];
    rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}
