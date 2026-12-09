//! The launcher window's Windows side: how it comes and goes in one frame, and whether Windows
//! is in dark mode.
//!
//! Hiding cloaks the window at once (DWM keeps drawing nothing of it), and it stays on screen,
//! cloaked, while its frame for next time is drawn. The hotkey then only lifts the cloak: the
//! frame is there already, so the launcher shows on the very next screen refresh.

use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, HWND_TOPMOST, IsWindow, SW_SHOWNA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SetForegroundWindow, SetWindowPos, ShowWindow,
};

/// The window that had the focus before the launcher came, to hand it back as it goes.
static BEFORE: AtomicIsize = AtomicIsize::new(0);
use windows::core::w;

fn cloak(hwnd: isize, on: bool) {
    let value: i32 = on as i32;
    // SAFETY: a window of this process; the value is a BOOL of the size given.
    let result = unsafe {
        DwmSetWindowAttribute(
            HWND(hwnd as _),
            DWMWA_CLOAK,
            &value as *const i32 as *const _,
            std::mem::size_of::<i32>() as u32,
        )
    };
    if let Err(err) = result {
        crate::log::line(&format!("window: cloak {on} failed: {err}"));
    }
}

/// The launcher comes: shown (still cloaked if it was), on top, then uncloaked and focused.
pub fn come(hwnd: isize) {
    let h = HWND(hwnd as _);
    // SAFETY: plain calls on a window of this process.
    unsafe {
        let before = GetForegroundWindow();
        if before != h {
            BEFORE.store(before.0 as isize, Ordering::Relaxed);
        }
        let _ = ShowWindow(h, SW_SHOWNA);
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    cloak(hwnd, false);
    // SAFETY: as above.
    unsafe {
        let _ = SetForegroundWindow(h);
    }
}

/// The launcher goes at once: cloaked, so nothing of it shows and it takes no clicks, while it
/// stays where it is to draw its next frame.
pub fn go(hwnd: isize) {
    cloak(hwnd, true);
    // A cloaked window keeps the focus: it goes back to where it was, unless the user has
    // already clicked somewhere else.
    let before = HWND(BEFORE.load(Ordering::Relaxed) as _);
    // SAFETY: plain calls; `before` is checked to still be a window.
    unsafe {
        if GetForegroundWindow() == HWND(hwnd as _) && !before.0.is_null() && IsWindow(Some(before)).as_bool() {
            let _ = SetForegroundWindow(before);
        }
    }
}

/// Whether the window in front is one of Oryx (Rune)'s own: the launcher or its settings.
pub fn front_is_ours() -> bool {
    // SAFETY: plain calls; the id is written into a local.
    unsafe {
        let front = GetForegroundWindow();
        if front.0.is_null() {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(front, Some(&mut pid));
        pid == std::process::id()
    }
}

/// Whether Windows' apps are in dark mode (Settings → Personalisation → Colours).
pub fn system_dark() -> bool {
    let mut value: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: reads a DWORD into `value`, whose size is given.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    result.is_ok() && value == 0
}
