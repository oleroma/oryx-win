//! HTTP for the model server and downloads: any port, plain or secure, with the body read as
//! it arrives. Blocks, so call it off the UI thread.

use oryx_win::ai::Endpoint;
use windows::Win32::Networking::WinHttp::*;
use windows::core::{HSTRING, PCWSTR, w};

struct Handle(*mut core::ffi::c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { _ = WinHttpCloseHandle(self.0) };
        }
    }
}

fn live(h: *mut core::ffi::c_void) -> Option<Handle> {
    (!h.is_null()).then_some(Handle(h))
}

/// How long to wait to connect, and for each part of the answer, in milliseconds.
#[derive(Clone, Copy)]
pub struct Timeouts {
    pub connect: i32,
    pub receive: i32,
}

/// For a server that should answer at once.
pub const QUICK: Timeouts = Timeouts { connect: 1500, receive: 3000 };
/// For questions: loading a model can take a minute before the first word.
pub const SLOW: Timeouts = Timeouts { connect: 3000, receive: 300_000 };

/// Sends a request and hands the answer's body to `chunk` as it comes, until it returns false.
/// Returns the status code, or an error when the server can't be reached.
pub fn request(
    endpoint: &Endpoint,
    method: &str,
    path: &str,
    body: Option<&str>,
    timeouts: Timeouts,
    mut chunk: impl FnMut(&[u8]) -> bool,
) -> Result<u32, String> {
    send(endpoint, method, path, body, "", timeouts, |_, bytes| chunk(bytes))
}

/// The answer's status and, when the server says, how many bytes its body has.
#[derive(Clone, Copy)]
pub struct Head {
    pub status: u32,
    pub length: Option<u64>,
}

/// Like `request`, with extra header lines (each ending in `\r\n`) and the answer's head
/// handed to `chunk` with each part of the body.
#[allow(clippy::too_many_arguments)]
fn send(
    endpoint: &Endpoint,
    method: &str,
    path: &str,
    body: Option<&str>,
    extra_headers: &str,
    timeouts: Timeouts,
    mut chunk: impl FnMut(Head, &[u8]) -> bool,
) -> Result<u32, String> {
    unsafe {
        let session =
            live(WinHttpOpen(w!("Oryx"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))
                .ok_or("no network")?;
        WinHttpSetTimeouts(session.0, 0, timeouts.connect, timeouts.receive, timeouts.receive)
            .map_err(|e| e.to_string())?;
        let connect = live(WinHttpConnect(session.0, &HSTRING::from(endpoint.host.as_str()), endpoint.port, 0))
            .ok_or("bad server address")?;
        let flags = if endpoint.secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let request = live(WinHttpOpenRequest(
            connect.0,
            &HSTRING::from(method),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        ))
        .ok_or("couldn't make the request")?;
        let body = body.unwrap_or("").as_bytes();
        let headers = if body.is_empty() { String::new() } else { "Content-Type: application/json\r\n".to_string() };
        let headers: Vec<u16> = (headers + extra_headers).encode_utf16().collect();
        WinHttpSendRequest(
            request.0,
            if headers.is_empty() { None } else { Some(&headers) },
            (!body.is_empty()).then_some(body.as_ptr() as *const core::ffi::c_void),
            body.len() as u32,
            body.len() as u32,
            0,
        )
        .map_err(|_| "the server doesn't answer".to_string())?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|_| "the server doesn't answer".to_string())?;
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
        .map_err(|e| e.to_string())?;
        let mut length_text = [0u16; 32];
        let mut length_size = (length_text.len() * 2) as u32;
        let length = WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_CONTENT_LENGTH,
            PCWSTR::null(),
            Some(length_text.as_mut_ptr() as _),
            &mut length_size,
            std::ptr::null_mut(),
        )
        .ok()
        .and_then(|_| String::from_utf16_lossy(&length_text[..length_size as usize / 2]).trim().parse().ok());
        let head = Head { status, length };
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0u32;
            WinHttpReadData(request.0, buffer.as_mut_ptr() as _, buffer.len() as u32, &mut read)
                .map_err(|_| "the answer was cut off".to_string())?;
            if read == 0 || !chunk(head, &buffer[..read as usize]) {
                break;
            }
        }
        Ok(status)
    }
}

/// A whole answer's body when the status is 200, up to `limit` bytes.
pub fn get(endpoint: &Endpoint, path: &str, timeouts: Timeouts, limit: usize) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    let status = request(endpoint, "GET", path, None, timeouts, |bytes| {
        body.extend_from_slice(bytes);
        body.len() <= limit
    })?;
    if status != 200 {
        return Err(format!("the server answered {status}"));
    }
    Ok(body)
}

/// A POST with a JSON body: the status and the answer's body.
pub fn post(endpoint: &Endpoint, path: &str, body: &str, timeouts: Timeouts) -> Result<(u32, Vec<u8>), String> {
    let mut answer = Vec::new();
    let status = request(endpoint, "POST", path, Some(body), timeouts, |bytes| {
        answer.extend_from_slice(bytes);
        answer.len() <= 1 << 20
    })?;
    Ok((status, answer))
}

/// An https site, for downloads.
pub fn site(host: &str) -> Endpoint {
    Endpoint { secure: true, host: host.to_string(), port: 443, base: String::new() }
}

/// What `download_resume` says when its `progress` stopped it.
pub const STOPPED: &str = "stopped";

/// Downloads to a file, going on from where an earlier try stopped when the file is there
/// already. Reports the bytes done and the whole size when known; `progress` returning false
/// stops it, keeping what's done. Follows redirects.
pub fn download_resume(
    host: &str,
    path: &str,
    to: &std::path::Path,
    mut progress: impl FnMut(u64, Option<u64>) -> bool,
) -> Result<(), String> {
    use std::io::Write;
    let have = std::fs::metadata(to).map(|m| m.len()).unwrap_or(0);
    let range = if have > 0 { format!("Range: bytes={have}-\r\n") } else { String::new() };
    let mut file: Option<std::fs::File> = None;
    let mut done = 0u64;
    let mut total = None;
    let mut failed = None;
    let mut stopped = false;
    let status = send(&site(host), "GET", path, None, &range, SLOW, |head, bytes| {
        if file.is_none() {
            // 206 goes on from the end of the file; anything else starts it over.
            let resume = head.status == 206;
            if head.status != 200 && !resume {
                return false;
            }
            done = if resume { have } else { 0 };
            total = head.length.map(|len| len + done);
            let opened =
                if resume { std::fs::OpenOptions::new().append(true).open(to) } else { std::fs::File::create(to) };
            match opened {
                Ok(f) => file = Some(f),
                Err(err) => {
                    failed = Some(err.to_string());
                    return false;
                }
            }
        }
        if let Err(err) = file.as_mut().map_or(Ok(()), |f| f.write_all(bytes)) {
            failed = Some(err.to_string());
            return false;
        }
        done += bytes.len() as u64;
        stopped = !progress(done, total);
        !stopped
    })?;
    if stopped {
        _ = file.map(|mut f| f.flush());
        return Err(STOPPED.into());
    }
    if let Some(err) = failed {
        return Err(err);
    }
    // 416: nothing left to get, the file is whole.
    if status == 416 && have > 0 {
        return Ok(());
    }
    if status != 200 && status != 206 {
        return Err(format!("the download answered {status}"));
    }
    file.map_or(Ok(()), |mut f| f.flush().map_err(|e| e.to_string()))?;
    // A connection that ends early reads as the end: only the whole size counts as done.
    match total {
        Some(total) if done < total => Err(format!("the connection ended at {done} of {total} bytes")),
        _ => Ok(()),
    }
}

/// Downloads to a file, following redirects, reporting the bytes done so far.
pub fn download(host: &str, path: &str, to: &std::path::Path, mut progress: impl FnMut(u64)) -> Result<(), String> {
    use std::io::Write;
    let mut file = std::fs::File::create(to).map_err(|e| e.to_string())?;
    let mut done = 0u64;
    let mut failed = None;
    let status = request(&site(host), "GET", path, None, SLOW, |bytes| {
        if let Err(err) = file.write_all(bytes) {
            failed = Some(err.to_string());
            return false;
        }
        done += bytes.len() as u64;
        progress(done);
        true
    })?;
    if let Some(err) = failed {
        return Err(err);
    }
    if status != 200 {
        return Err(format!("the download answered {status}"));
    }
    file.flush().map_err(|e| e.to_string())
}
