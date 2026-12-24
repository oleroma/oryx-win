//! The launcher window's Windows side: how it comes and goes in one frame, and whether Windows
//! is in dark mode.
//!
//! Hiding cloaks the window at once (DWM keeps drawing nothing of it), and it stays on screen,
//! cloaked, while its frame for next time is drawn. The hotkey then only lifts the cloak: the
//! frame is there already, so the launcher shows on the very next screen refresh.

use oryx_win::config::{Config, Theme};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};

use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, HWND_TOPMOST, IsWindow, SPI_GETWHEELSCROLLLINES, SW_SHOWNA,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetWindowPos, ShowWindow, SystemParametersInfoW,
    WHEEL_DELTA, WM_LBUTTONDOWN, WM_MOUSEHWHEEL, WM_MOUSEWHEEL,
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

/// The window in front.
pub fn front() -> isize {
    // SAFETY: a plain query.
    unsafe { GetForegroundWindow() }.0 as isize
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

/// Whether Oryx's windows are dark, as Settings → Look says.
pub fn dark(config: &Config) -> bool {
    match config.theme() {
        Theme::Light => false,
        Theme::Dark => true,
        Theme::System => system_dark(),
    }
}

/// Where the page view lies in the launcher window, in its pixels (left, top, width, height),
/// with the window's scale; none while no page shows.
static PAGE_AREA: std::sync::Mutex<Option<([f32; 4], f32)>> = std::sync::Mutex::new(None);

/// How far one notch of the wheel scrolls a page per line Windows scrolls, in CSS pixels, as the
/// GPUI Oryx's page scrolled.
const WHEEL_LINE: f32 = 40.0;

/// Says where the page view is, or that none shows, for the wheel over it.
pub fn set_page_area(area: Option<([f32; 4], f32)>) {
    *PAGE_AREA.lock().unwrap() = area;
}

/// The wheel turned over the page view scrolls it at once, while the launcher keeps the keyboard.
/// Windows sends the wheel to the launcher, which has the focus, and Rune can't tell where the
/// pointer is over the page view's own window, so the launcher's window takes it first here. A
/// click in the launcher round the page takes the keyboard back from the page the same way: both
/// are parts of one window in front, so Windows leaves the keyboard where it is.
pub fn watch_page_mouse(hwnd: isize) {
    // SAFETY: a window of this thread; the procedure stays for the window's life.
    unsafe {
        let _ = SetWindowSubclass(HWND(hwnd as _), Some(page_mouse), 1, 0);
    }
}

unsafe extern "system" fn page_mouse(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == WM_LBUTTONDOWN && PAGE_AREA.lock().unwrap().is_some() {
        oryx_win::sys::page::focus_launcher();
    }
    if (msg == WM_MOUSEWHEEL || msg == WM_MOUSEHWHEEL)
        && let Some(([x, y, w, h], scale)) = *PAGE_AREA.lock().unwrap()
    {
        let mut at = POINT { x: (lparam.0 & 0xFFFF) as i16 as i32, y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32 };
        // SAFETY: the window is this one; `at` is a local.
        let _ = unsafe { ScreenToClient(hwnd, &mut at) };
        let (px, py) = (at.x as f32, at.y as f32);
        if px >= x && px < x + w && py >= y && py < y + h {
            let notches = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32 / WHEEL_DELTA as f32;
            let step = notches * wheel_lines() * WHEEL_LINE;
            // Away from you scrolls up; to the right scrolls right.
            let delta = if msg == WM_MOUSEWHEEL { (0.0, -step) } else { (step, 0.0) };
            let scale = scale.max(0.5);
            oryx_win::sys::page::scroll((px / scale, py / scale), delta, scale);
            return LRESULT(0);
        }
    }
    // SAFETY: passing the message on to the window's own procedure.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// How many lines one notch of the wheel scrolls (Windows' mouse settings), 3 unless set.
fn wheel_lines() -> f32 {
    let mut lines: u32 = 3;
    // SAFETY: reads a UINT into `lines`.
    let read = unsafe {
        SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, Some(&mut lines as *mut u32 as *mut _), Default::default())
    };
    if read.is_ok() && lines > 0 && lines <= 100 { lines as f32 } else { 3.0 }
}
