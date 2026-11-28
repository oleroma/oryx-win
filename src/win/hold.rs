//! Holds the cursor on a line while the answer's handle is dragged past it.
//!
//! Putting the cursor back after it has crossed the line shows it jumping there and back. A
//! low-level mouse hook sees each movement before the cursor makes it, so the cursor stops on
//! the line with no jump, and what the mouse moves past it is counted here for the launcher to
//! lift itself by. The hook is installed only for the length of a drag, on a thread of its
//! own that does nothing else, because Windows makes every mouse movement wait for it. If the
//! hook can't be installed, the launcher puts the cursor back itself, as before.

use super::reveal;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows::Win32::UI::WindowsAndMessaging::*;

/// No line: the cursor is free.
const NONE: i32 = i32::MAX;
/// Install or remove the hook, as `WANTED` says.
const WM_APP_SYNC: u32 = WM_APP + 1;
/// The flag on movements that programs sent, such as this hook's own.
const INJECTED: u32 = 1;

/// The line the cursor stops on, in physical pixels down the screen.
static LINE: AtomicI32 = AtomicI32::new(NONE);
/// How far past the line the mouse may count, and how far it is now, in physical pixels.
static REACH: AtomicI32 = AtomicI32::new(0);
static PAST: AtomicI32 = AtomicI32::new(0);
static WANTED: AtomicBool = AtomicBool::new(false);
static ON: AtomicBool = AtomicBool::new(false);
/// Set while the hook moves the cursor itself.
static MOVING: AtomicBool = AtomicBool::new(false);
static THREAD: AtomicU32 = AtomicU32::new(0);
static STARTED: Once = Once::new();

/// Starts holding for a drag, with the mouse `past` pixels beyond the line already.
pub fn start(past: i32) {
    LINE.store(NONE, Ordering::SeqCst);
    PAST.store(past.max(0), Ordering::SeqCst);
    WANTED.store(true, Ordering::SeqCst);
    STARTED.call_once(|| {
        if std::thread::Builder::new().name("oryx-drag".into()).spawn(run).is_err() {
            log::warn!("drag: couldn't start the thread that holds the cursor");
        }
    });
    sync();
}

/// The drag is over: the cursor is free again.
pub fn stop() {
    LINE.store(NONE, Ordering::SeqCst);
    PAST.store(0, Ordering::SeqCst);
    WANTED.store(false, Ordering::SeqCst);
    sync();
}

/// Whether the hook holds the cursor; if not, the launcher has to.
pub fn on() -> bool {
    ON.load(Ordering::Acquire)
}

/// Sets the line, or none, and how far past it the mouse may count.
pub fn set_line(line: Option<i32>, reach: i32) {
    REACH.store(reach.max(0), Ordering::Release);
    LINE.store(line.unwrap_or(NONE), Ordering::Release);
}

/// How far past the line the mouse is.
pub fn past() -> i32 {
    PAST.load(Ordering::Acquire)
}

/// For the launcher to keep the count itself while the hook isn't on.
pub fn set_past(past: i32) {
    PAST.store(past.max(0), Ordering::Release);
}

fn sync() {
    let id = THREAD.load(Ordering::SeqCst);
    if id != 0 {
        unsafe { _ = PostThreadMessageW(id, WM_APP_SYNC, WPARAM(0), LPARAM(0)) };
    }
}

fn run() {
    unsafe {
        if SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL).is_err() {
            log::warn!("drag: couldn't raise the thread's priority");
        }
        // Makes the thread's message queue, so messages posted from now on arrive.
        let mut msg = MSG::default();
        _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
    }
    let mut hooked: Option<HHOOK> = None;
    let mut msg = MSG::default();
    loop {
        // Also before the first message: a drag that began before this thread was ready.
        match (WANTED.load(Ordering::SeqCst), hooked) {
            (true, None) => {
                let instance = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
                match unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(hook), Some(instance.into()), 0) } {
                    Ok(handle) => {
                        hooked = Some(handle);
                        ON.store(true, Ordering::Release);
                    }
                    Err(err) => log::warn!("drag: couldn't install the mouse hook: {err}"),
                }
            }
            (false, Some(handle)) => {
                ON.store(false, Ordering::Release);
                unsafe { _ = UnhookWindowsHookEx(handle) };
                hooked = None;
            }
            _ => {}
        }
        if !unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
            break;
        }
    }
}

/// Runs for every mouse event on the system while a drag is on, before the cursor moves. Keep
/// it short: no allocation, no lock, no logging.
unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && wparam.0 as u32 == WM_MOUSEMOVE {
        // SAFETY: for a mouse event Windows passes a valid MSLLHOOKSTRUCT.
        let moved = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let line = LINE.load(Ordering::Acquire);
        // Only while the button is held, so a drag that ended unnoticed can't keep the cursor.
        if line != NONE && moved.flags & INJECTED == 0 && !MOVING.load(Ordering::Acquire) && reveal::main_button_down()
        {
            let mut at = POINT::default();
            if unsafe { GetCursorPos(&mut at) }.is_ok() {
                let past = PAST.load(Ordering::Acquire);
                // Where the mouse would be if nothing had stopped it.
                let pointer = if past > 0 { line + past } else { at.y } + (moved.pt.y - at.y);
                if past > 0 || pointer > line {
                    PAST.store((pointer - line).clamp(0, REACH.load(Ordering::Acquire).max(0)), Ordering::Release);
                    MOVING.store(true, Ordering::Release);
                    unsafe { _ = SetCursorPos(moved.pt.x, pointer.min(line)) };
                    MOVING.store(false, Ordering::Release);
                    return LRESULT(1);
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}
