//! Google's search suggestions for typed text, the list its search box shows. Only asked when
//! turned on in settings. Same endpoint as Android Oryx's `Suggestions.kt`.

use windows::Win32::Networking::WinHttp::*;
use windows::core::{HSTRING, PCWSTR, w};

const MAX: usize = 8;

/// Suggestions for `text`, or an empty list when offline or the request fails. Blocks for at
/// most a couple of seconds, so call it off the UI thread.
pub fn fetch(text: &str) -> Vec<String> {
    let path = format!(
        "/complete/search?client=firefox&ie=utf-8&oe=utf-8&hl={}&q={}",
        oryx_win::deck::encode(&language()),
        oryx_win::deck::encode(text)
    );
    let Some(body) = get("suggestqueries.google.com", &path) else { return Vec::new() };
    // The "firefox" client answers with plain JSON: ["text", ["suggestion", ...]].
    let Ok(serde_json::Value::Array(parts)) = serde_json::from_slice(&body) else { return Vec::new() };
    let Some(serde_json::Value::Array(list)) = parts.get(1) else { return Vec::new() };
    list.iter()
        .filter_map(|s| s.as_str())
        .filter(|s| !s.eq_ignore_ascii_case(text.trim()))
        .take(MAX)
        .map(String::from)
        .collect()
}

fn language() -> String {
    let mut buf = [0u16; 85];
    let len = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut buf) };
    String::from_utf16_lossy(&buf[..(len.max(1) - 1) as usize])
}

/// A website's icon as PNG, from Google's favicon service, kept in the cache folder so each
/// site is asked once. Blocks, so call it off the UI thread.
pub fn site_icon(host: &str) -> Option<Vec<u8>> {
    let path = super::paths::site_icons_dir().join(format!("{host}.png"));
    if let Ok(bytes) = std::fs::read(&path) {
        return Some(bytes);
    }
    let bytes = get("www.google.com", &format!("/s2/favicons?domain={host}&sz=64"))?;
    if !bytes.starts_with(b"\x89PNG") {
        return None;
    }
    _ = std::fs::create_dir_all(super::paths::site_icons_dir());
    if let Err(err) = std::fs::write(&path, &bytes) {
        log::warn!("icons: couldn't keep {host}'s icon: {err}");
    }
    Some(bytes)
}

/// A GET over HTTPS through the system's proxy settings; the body when the answer is 200.
pub(super) fn get(host: &str, path: &str) -> Option<Vec<u8>> {
    struct Handle(*mut core::ffi::c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { _ = WinHttpCloseHandle(self.0) };
            }
        }
    }
    let live = |h: *mut core::ffi::c_void| (!h.is_null()).then_some(Handle(h));
    unsafe {
        let session =
            live(WinHttpOpen(w!("Oryx"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(session.0, 2000, 2000, 2000, 2000).ok()?;
        let connect = live(WinHttpConnect(session.0, &HSTRING::from(host), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let request = live(WinHttpOpenRequest(
            connect.0,
            w!("GET"),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).ok()?;
        let mut status = 0u32;
        let mut size = 4u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as _),
            &mut size,
            std::ptr::null_mut(),
        )
        .ok()?;
        if status != 200 {
            return None;
        }
        let mut body = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let mut read = 0u32;
            WinHttpReadData(request.0, chunk.as_mut_ptr() as _, chunk.len() as u32, &mut read).ok()?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > 1 << 20 {
                return None;
            }
        }
        Some(body)
    }
}
