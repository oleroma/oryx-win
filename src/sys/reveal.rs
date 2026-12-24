//! The Win32 side of showing and hiding the launcher window, done directly for speed.

use crate::config::ShowOn;
use std::time::Instant;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DWM_WINDOW_CORNER_PREFERENCE, DWMWA_CLOAK, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
    MonitorFromWindow, RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentProcess, GetCurrentThreadId, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling,
    SetProcessInformation,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId,
    HWND_TOPMOST, IsWindowVisible, SW_HIDE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW, SetCursorPos,
    SetForegroundWindow, SetWindowPos, ShowWindow, ShowWindowAsync,
};
use windows::core::BOOL;

/// The panel's width in DIPs, and how far down the work area the window's top sits.
pub const WIDTH: f32 = 680.0;
/// The narrowest the panel may be dragged, in DIPs.
pub const WIDTH_MIN: f32 = 420.0;
/// See-through room around the panel, in DIPs, where its glow spreads: at the sides, above and
/// below. The window is that much bigger than the panel.
const MARGIN: f32 = 32.0;
/// The see-through room at the sides now: wider when a button sticks out from the panel.
static SIDE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(MARGIN.to_bits());
/// Room between the panel and the side buttons and the handles' plates, in DIPs, as laid out:
/// a part joined to the panel (a gap of 0) overlaps it by its border, so the two share one line.
static GAPS: [std::sync::atomic::AtomicU32; 2] =
    [std::sync::atomic::AtomicU32::new(0x40c0_0000), std::sync::atomic::AtomicU32::new(0x40c0_0000)];

/// Takes the gaps from the settings.
pub fn set_gaps(config: &crate::config::Config) {
    for (slot, key) in GAPS.iter().zip(["buttonGap", "handleGap"]) {
        let gap = config.gap_for(key);
        let laid = if gap <= 0.0 { -1.0f32 } else { gap };
        slot.store(laid.to_bits(), std::sync::atomic::Ordering::Relaxed);
    }
}

fn gap(i: usize) -> f32 {
    f32::from_bits(GAPS[i].load(std::sync::atomic::Ordering::Relaxed))
}

/// Room between the panel and a side button; -1 when joined.
pub fn button_gap() -> f32 {
    gap(0)
}

/// Room between the panel and a handle's plate; -1 when joined.
pub fn handle_gap() -> f32 {
    gap(1)
}

/// Room between the panel and the popup: none, as the two are one shape, one window drawn
/// round both.
pub fn popup_gap() -> f32 {
    0.0
}

/// The see-through room at each side of the panel, in DIPs.
pub fn margin() -> f32 {
    f32::from_bits(SIDE.load(std::sync::atomic::Ordering::Relaxed))
}

/// Makes room at the sides for a button sticking out `stick` DIPs from the panel, or none.
pub fn set_stick_out(stick: Option<f32>) {
    let side = stick.map_or(MARGIN, |stick| MARGIN.max(button_gap().max(0.0) + stick + 8.0));
    SIDE.store(side.to_bits(), std::sync::atomic::Ordering::Relaxed);
}
pub const MARGIN_TOP: f32 = 24.0;
pub const MARGIN_BOTTOM: f32 = 32.0;
const TOP: f32 = 0.25;
/// The tallest the window may grow, as a share of the work area.
pub const MAX_HEIGHT: f32 = 0.74;

/// Windows 11 throttles background processes (EcoQoS), which can slow the first frame after
/// the hotkey. Oryx is idle while hidden anyway, so it opts out.
pub fn opt_out_of_power_throttling() {
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    let result = unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            (&state as *const PROCESS_POWER_THROTTLING_STATE).cast(),
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    };
    if let Err(err) = result {
        log::warn!("power throttling: couldn't opt out: {err}");
    }
}

pub fn round_corners(hwnd: HWND) {
    // The window is see-through and its panels round their own corners: Windows adds no
    // corners or border of its own.
    let preference = DWMWCP_DONOTROUND;
    let no_border: u32 = 0xFFFF_FFFE; // DWMWA_COLOR_NONE
    // Windows also draws its frame's shadow around the whole see-through window, a grey haze
    // where only the glow should be. Turning off frame drawing takes the shadow away.
    let no_frame: u32 = 1; // DWMNCRP_DISABLED
    unsafe {
        _ = DwmSetWindowAttribute(
            hwnd,
            windows::Win32::Graphics::Dwm::DWMWA_NCRENDERING_POLICY,
            (&no_frame as *const u32).cast(),
            size_of_val(&no_frame) as u32,
        );
    }
    unsafe {
        _ = DwmSetWindowAttribute(
            hwnd,
            windows::Win32::Graphics::Dwm::DWMWA_BORDER_COLOR,
            (&no_border as *const u32).cast(),
            size_of_val(&no_border) as u32,
        );
    }
    unsafe {
        _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&preference as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
            size_of_val(&preference) as u32,
        );
    }
}

/// GPUI asks Windows for a "transparent gradient" accent on see-through windows, which some
/// Windows versions draw as a faint tint behind the whole window. The window's pixels already
/// carry their own transparency, so the accent is switched off.
pub fn clear_accent(hwnd: HWND) {
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    #[repr(C)]
    struct AccentPolicy {
        accent_state: u32,
        accent_flags: u32,
        gradient_color: u32,
        animation_id: u32,
    }
    #[repr(C)]
    struct CompositionData {
        attrib: u32,
        data: *mut std::ffi::c_void,
        size: usize,
    }
    type SetAttribute = unsafe extern "system" fn(HWND, *mut CompositionData) -> BOOL;
    unsafe {
        let Ok(user32) = GetModuleHandleW(windows::core::w!("user32.dll")) else {
            return;
        };
        let Some(raw) = GetProcAddress(user32, windows::core::s!("SetWindowCompositionAttribute")) else {
            return;
        };
        let set: SetAttribute = std::mem::transmute(raw);
        let mut accent = AccentPolicy { accent_state: 0, accent_flags: 0, gradient_color: 0, animation_id: 0 };
        let mut data = CompositionData {
            attrib: 0x13, // WCA_ACCENT_POLICY
            data: (&mut accent as *mut AccentPolicy).cast(),
            size: size_of::<AccentPolicy>(),
        };
        _ = set(hwnd, &mut data);
    }
}

/// A cloaked window is shown and drawn, but DWM doesn't put it on screen. Showing cloaked and
/// uncloaking after the first frame means no stale frame from the last time ever flashes.
pub fn set_cloaked(hwnd: HWND, cloaked: bool) {
    let value = BOOL::from(cloaked);
    unsafe {
        _ = DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, (&value as *const BOOL).cast(), size_of::<BOOL>() as u32);
    }
}

pub fn is_visible(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd).as_bool() }
}

/// Whether nothing of the window is on screen: hidden, or cloaked, as Oryx (Rune) hides.
pub fn is_gone(hwnd: HWND) -> bool {
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    let mut cloaked = 0u32;
    // SAFETY: reads a DWORD into `cloaked`, whose size is given.
    let read = unsafe {
        DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), size_of::<u32>() as u32)
    };
    !is_visible(hwnd) || (read.is_ok() && cloaked != 0)
}

pub fn is_foreground(hwnd: HWND) -> bool {
    unsafe { GetForegroundWindow() == hwnd }
}

/// Where the launcher opens: on which display, and how far sideways from its middle and down
/// from its place, in DIPs.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub on: ShowOn,
    pub shift: f32,
    pub drop: f32,
    /// The panel's width, in DIPs.
    pub width: f32,
    /// The push zone, as a share of the display's height: the panels keep this far from its
    /// top and bottom.
    pub zone: f32,
}

/// The tallest the window may be with its top `top` DIPs down a work area `work_height` tall:
/// its panels reach no lower than `zone` DIPs above the bottom (the push zone, Settings →
/// Look). Moved up, it has the room down to there, so a popup shortened near the bottom grows
/// back to its length.
pub fn max_height_for(top: f32, work_height: f32, zone: f32) -> f32 {
    let zone = zone.max(work_height * (1.0 - TOP - MAX_HEIGHT));
    (work_height - zone - top + MARGIN_BOTTOM).max(MARGIN_TOP + MARGIN_BOTTOM + 60.0)
}

/// The window's top kept where its panel, `panel` DIPs tall, stays at least `zone` DIPs from
/// the work area's top and bottom.
pub fn keep_top(top: f32, panel: f32, work_height: f32, zone: f32) -> f32 {
    crate::drag::between(top, MARGIN_TOP + panel, work_height, MARGIN_TOP - zone, -zone)
}

fn monitor_at_cursor() -> Option<HMONITOR> {
    let mut cursor = POINT::default();
    unsafe {
        GetCursorPos(&mut cursor).ok()?;
        Some(MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST))
    }
}

/// A display as the launcher was placed on it: which, its work area in physical pixels, and its
/// DPI. Another one means the launcher has to be placed again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Display {
    monitor: isize,
    work: (i32, i32, i32, i32),
    dpi: u32,
}

/// The display the launcher opens on now.
pub fn display_for(on: ShowOn) -> Option<Display> {
    let monitor = monitor_on(on)?;
    let (work, _, dpi) = monitor_for(on)?;
    Some(Display { monitor: monitor.0 as isize, work: (work.left, work.top, work.right, work.bottom), dpi })
}

/// Which monitor to open on.
fn monitor_on(on: ShowOn) -> Option<HMONITOR> {
    // SAFETY: plain queries.
    unsafe {
        match on {
            ShowOn::Cursor => monitor_at_cursor(),
            ShowOn::Main => Some(MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY)),
            ShowOn::Window => {
                let front = GetForegroundWindow();
                // The desktop is on every display, so it says nothing: the cursor decides.
                if front.is_invalid() || matches!(class_name(front).as_str(), "Progman" | "WorkerW") {
                    monitor_at_cursor()
                } else {
                    Some(MonitorFromWindow(front, MONITOR_DEFAULTTONEAREST))
                }
            }
        }
    }
}

/// The display to open on: its work area in physical pixels and its scale factor.
fn monitor_for(on: ShowOn) -> Option<(RECT, f32, u32)> {
    let monitor = monitor_on(on)?;
    unsafe {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(monitor, &mut info).ok().ok()?;
        let (mut dpi_x, mut dpi_y) = (96, 96);
        _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        Some((info.rcWork, dpi_x as f32 / 96.0, dpi_x))
    }
}

/// The height limit for the window where it is now, in DIPs.
pub fn current_max_height(hwnd: HWND, zone: f32) -> f32 {
    spot(hwnd).map_or(600.0, |spot| max_height_for(spot.top, spot.work_height, spot.work_height * zone))
}

/// Whether the cursor is on another monitor than the window.
pub fn cursor_on_other_monitor(hwnd: HWND) -> bool {
    unsafe {
        let mut cursor = POINT::default();
        if GetCursorPos(&mut cursor).is_err() {
            return false;
        }
        MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST) != MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)
    }
}

/// Where the window is on its monitor, in DIPs from the work area's top left corner: its top
/// and left, its width, the cursor, and the work area's size.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub top: f32,
    pub left: f32,
    pub width: f32,
    pub cursor: f32,
    pub cursor_x: f32,
    pub work_height: f32,
    pub work_width: f32,
    /// Physical pixels per DIP.
    pub scale: f32,
    /// The work area's top on the whole screen, in physical pixels.
    pub origin: i32,
}

impl Spot {
    /// The window's left when it's in the middle of its display.
    pub fn middle(&self) -> f32 {
        (self.work_width - self.width) / 2.0
    }

    /// The window's top in its own place on its display.
    pub fn home_top(&self) -> f32 {
        self.work_height * TOP - MARGIN_TOP
    }
}

/// How many lines Windows scrolls for one notch of the wheel: 3 unless set otherwise.
pub fn wheel_lines() -> f32 {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETWHEELSCROLLLINES, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    let mut lines: u32 = 3;
    // SAFETY: reads one number into `lines`.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETWHEELSCROLLLINES,
            0,
            Some((&mut lines as *mut u32).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    // A page a notch (u32::MAX) or nothing: a notch is a notch.
    if read.is_err() || lines == 0 || lines > 100 { 3.0 } else { lines as f32 }
}

/// Whether the main mouse button is held now, wherever the cursor is.
pub fn main_button_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};
    // SAFETY: plain queries. With the buttons swapped, the main one is the physical right one.
    unsafe {
        let button = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
        GetAsyncKeyState(i32::from(button.0)) as u16 & 0x8000 != 0
    }
}

/// Puts the cursor `y` DIPs from the top of the window's work area, keeping it where it is
/// sideways.
pub fn set_cursor_y(hwnd: HWND, y: f32) {
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let mut cursor = POINT::default();
        if !GetMonitorInfoW(monitor, &mut info).as_bool() || GetCursorPos(&mut cursor).is_err() {
            return;
        }
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        _ = SetCursorPos(cursor.x, info.rcWork.top + (y * scale).round() as i32);
    }
}

pub fn spot(hwnd: HWND) -> Option<Spot> {
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        let mut window = RECT::default();
        GetWindowRect(hwnd, &mut window).ok()?;
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor).ok()?;
        let work = info.rcWork;
        Some(Spot {
            top: (window.top - work.top) as f32 / scale,
            left: (window.left - work.left) as f32 / scale,
            width: (window.right - window.left) as f32 / scale,
            cursor: (cursor.y - work.top) as f32 / scale,
            cursor_x: (cursor.x - work.left) as f32 / scale,
            work_height: (work.bottom - work.top) as f32 / scale,
            work_width: (work.right - work.left) as f32 / scale,
            scale,
            origin: work.top,
        })
    }
}

/// Moves the window's left to `left` DIPs from its work area's left and makes it `width` DIPs
/// wide, keeping its top and height.
pub fn set_left_and_width(hwnd: HWND, left: f32, width: f32) {
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let mut window = RECT::default();
        if !GetMonitorInfoW(monitor, &mut info).as_bool() || GetWindowRect(hwnd, &mut window).is_err() {
            return;
        }
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        let x = info.rcWork.left + (left * scale).round() as i32;
        let w = (width * scale).round() as i32;
        _ = SetWindowPos(
            hwnd,
            None,
            x,
            window.top,
            w,
            window.bottom - window.top,
            SWP_NOACTIVATE | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER,
        );
        _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_UPDATENOW);
    }
}

/// Moves the window sideways to `left` DIPs from its work area's left, keeping its size and its
/// height on the screen: a plain move, which Windows shows at once, with nothing to redraw.
pub fn set_left(hwnd: HWND, left: f32) {
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let mut window = RECT::default();
        if !GetMonitorInfoW(monitor, &mut info).as_bool() || GetWindowRect(hwnd, &mut window).is_err() {
            return;
        }
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        let x = info.rcWork.left + (left * scale).round() as i32;
        if x != window.left {
            _ = SetWindowPos(
                hwnd,
                None,
                x,
                window.top,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOSIZE | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER,
            );
        }
    }
}

/// Moves the window's corner to `left` and `top` DIPs from its work area's corner and makes it
/// `height` DIPs tall, in one step, so its bottom doesn't jump: the bottom is rounded to its
/// own pixel, not the top's plus the height's, and the window draws its new layout at once,
/// before Windows shows the old one at the new size.
pub fn set_spot(hwnd: HWND, left: f32, top: f32, height: f32) {
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let mut window = RECT::default();
        if !GetMonitorInfoW(monitor, &mut info).as_bool() || GetWindowRect(hwnd, &mut window).is_err() {
            return;
        }
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        let x = info.rcWork.left + (left * scale).round() as i32;
        let y = info.rcWork.top + (top * scale).round() as i32;
        let h = info.rcWork.top + ((top + height) * scale).round() as i32 - y;
        if (x, y, h) == (window.left, window.top, window.bottom - window.top) {
            return;
        }
        shift_clip(hwnd, window.left - x, window.top - y);
        _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            window.right - window.left,
            h,
            SWP_NOACTIVATE | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER,
        );
        _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_UPDATENOW);
    }
}

/// Places the window on its display and shows it without activating it: from as high as the
/// launcher may ever rise, the push zone's line near the screen's top, down to as low as it may
/// reach, so the launcher grows and shrinks inside it, only drawn, and the window never moves
/// or resizes under it while it's open: each time it did, Windows showed the last frame where
/// the window went for a moment, and the whole launcher blipped. The window's cut keeps the
/// room around the launcher see-through and lets the mouse through it.
/// Returns the launcher's height limit for that display, in DIPs, and where the window's top
/// and the launcher's are.
pub fn place_and_show(hwnd: HWND, height: f32, at: Place) -> (f32, Option<(f32, f32)>) {
    let Some((work, scale, dpi)) = monitor_for(at.on) else {
        unsafe { _ = ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_SHOWNA) };
        return (600.0, None);
    };
    let work_w = (work.right - work.left) as f32;
    let work_h = (work.bottom - work.top) as f32;
    let w = ((at.width.max(WIDTH_MIN) + margin() * 2.0) * scale).round().min(work_w) as i32;
    // Its place, or as far down or up from it as it was dragged, as far as this display has
    // room for the panel.
    let home = work_h / scale * TOP - MARGIN_TOP;
    let zone = work_h / scale * at.zone;
    let top = keep_top(home + at.drop, (height - MARGIN_TOP - MARGIN_BOTTOM).max(0.0), work_h / scale, zone);
    let max_height = max_height_for(top, work_h / scale, zone);
    let highest =
        keep_top(f32::MIN / 4.0, (height - MARGIN_TOP - MARGIN_BOTTOM).max(0.0), work_h / scale, zone).min(top);
    let h = (max_height_for(highest, work_h / scale, zone) * scale).round() as i32;
    // In the middle, or as far from it as it was dragged, as far as this display has room.
    let width = w as f32 / scale;
    let left = crate::drag::keep_in((work_w / scale - width) / 2.0 + at.shift, width, work_w / scale, margin());
    let x = work.left + (left * scale).round() as i32;
    let y = work.top + (highest * scale).round() as i32;
    unsafe {
        // Moving onto a monitor with another scale makes GPUI resize for the new DPI first;
        // the second call then sets the exact size.
        if GetDpiForWindow(hwnd) != dpi {
            _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
        }
        _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_SHOWWINDOW | SWP_NOACTIVATE);
    }
    // Where it lands in whole pixels.
    let highest = (highest * scale).round() / scale;
    (max_height, Some((highest, top)))
}

/// Brings the window to the front with keyboard focus. Windows may refuse, so this checks, tries
/// once more through the foreground window's input queue, and logs who kept the front.
pub fn bring_to_front(hwnd: HWND) -> bool {
    unsafe {
        if SetForegroundWindow(hwnd).as_bool() && GetForegroundWindow() == hwnd {
            // The keyboard goes to the launcher itself: Windows would give it back to the
            // child window that had it last, such as the page view, hidden by now, and typing
            // would only beep.
            _ = SetFocus(Some(hwnd));
            return true;
        }
        let foreground = GetForegroundWindow();
        let their_thread = GetWindowThreadProcessId(foreground, None);
        let our_thread = GetCurrentThreadId();
        let attached = their_thread != 0
            && their_thread != our_thread
            && AttachThreadInput(our_thread, their_thread, true).as_bool();
        _ = BringWindowToTop(hwnd);
        _ = SetForegroundWindow(hwnd);
        _ = SetFocus(Some(hwnd));
        if attached {
            _ = AttachThreadInput(our_thread, their_thread, false);
        }
        let ok = GetForegroundWindow() == hwnd;
        if !ok {
            log::warn!(
                "show: Windows refused the foreground; it stays with a {} window",
                class_name(GetForegroundWindow())
            );
        } else {
            log::info!(
                "show: needed the input-queue fallback to come to front over a {} window",
                class_name(foreground)
            );
        }
        ok
    }
}

/// Hides the window. Posted rather than sent, because it's called from inside GPUI updates,
/// where a synchronous WM_SHOWWINDOW/WM_ACTIVATE would find GPUI's state already borrowed.
/// It still takes effect before the next frame.
pub fn hide(hwnd: HWND) {
    unsafe { _ = ShowWindowAsync(hwnd, SW_HIDE) };
}

/// How a show went, for the launcher to finish it and log its latency.
#[derive(Clone, Copy)]
pub struct Shown {
    pub heard: Instant,
    pub by: &'static str,
    /// Shown cloaked from hidden; the launcher uncloaks it with the first frame.
    pub cloaked: bool,
    pub in_front: bool,
    /// The tallest the window may be on its monitor, in DIPs.
    pub max_height: f32,
    /// Shown from hidden: the window's top and the launcher's in it, in DIPs from the work
    /// area's top.
    pub frame: Option<(f32, f32)>,
}

/// The Win32 half of showing: place, show cloaked, bring to front. Must run outside any GPUI
/// update, because Windows delivers the resulting messages to GPUI's window synchronously.
pub fn begin_show(hwnd: HWND, height: f32, at: Place, heard: Instant, by: &'static str) -> Shown {
    let cloaked = !is_visible(hwnd);
    let (max_height, frame) = if cloaked {
        set_cloaked(hwnd, true);
        place_and_show(hwnd, height, at)
    } else {
        (current_max_height(hwnd, at.zone), None)
    };
    let in_front = bring_to_front(hwnd);
    Shown { heard, by, cloaked, in_front, max_height, frame }
}

fn class_name(hwnd: HWND) -> String {
    if hwnd.is_invalid() {
        return "(none)".into();
    }
    let mut buf = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..len.max(0) as usize])
}

/// A part of the launcher cut to its shape: the box it's laid out in, and its outline, in
/// DIPs from the window's top left.
#[derive(Clone, Debug, PartialEq)]
pub struct Clipped {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub outline: Vec<(f32, f32)>,
}

thread_local! {
    /// The clip last given to the window, in its own pixels, so the same one isn't set again.
    static CLIP: std::cell::RefCell<Vec<i32>> = const { std::cell::RefCell::new(Vec::new()) };
    /// A copy of the cut the shapes last asked for, and since when the window's own cut is
    /// looser than it: that cut and the one before it together, while the shapes change.
    static TIGHT: std::cell::Cell<Option<windows::Win32::Graphics::Gdi::HRGN>> = const { std::cell::Cell::new(None) };
    static LOOSE: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// How long the window's cut stays loose after the shapes last changed.
pub const CLIP_SETTLE: std::time::Duration = std::time::Duration::from_millis(150);

/// Cuts the window to just the shapes it was last given, once they've held still for
/// `CLIP_SETTLE`: see `clip`.
pub fn tighten(hwnd: HWND) {
    use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, RGN_COPY, SetWindowRgn};
    if LOOSE.get().is_none_or(|since| since.elapsed() < CLIP_SETTLE) {
        return;
    }
    LOOSE.set(None);
    let tight = TIGHT.get();
    if let Some(tight) = tight {
        // SAFETY: plain region calls; the copy belongs to the window once it's set.
        unsafe {
            let copy = CreateRectRgn(0, 0, 0, 0);
            CombineRgn(Some(copy), Some(tight), None, RGN_COPY);
            SetWindowRgn(hwnd, Some(copy), true);
        }
    }
}

/// Moves the window's cut by `dx`, `dy` pixels before the window itself moves the other way,
/// so the cut stays on what's drawn, which keeps its place on the screen: otherwise, until the
/// next clip, the cut sits where the panels were in the window and chops them for a frame.
fn shift_clip(hwnd: HWND, dx: i32, dy: i32) {
    use windows::Win32::Graphics::Gdi::{
        CreateRectRgn, DeleteObject, GetWindowRgn, OffsetRgn, RGN_ERROR, SetWindowRgn,
    };
    if (dx, dy) == (0, 0) {
        return;
    }
    unsafe {
        let region = CreateRectRgn(0, 0, 0, 0);
        if GetWindowRgn(hwnd, region) == RGN_ERROR {
            _ = DeleteObject(region.into());
            return;
        }
        OffsetRgn(region, dx, dy);
        // The window owns the region from here on.
        SetWindowRgn(hwnd, Some(region), false);
        if let Some(tight) = TIGHT.get() {
            OffsetRgn(tight, dx, dy);
        }
    }
    // The next clip sets the cut again even if it's the same as before, now in the moved window.
    CLIP.with(|c| c.borrow_mut().clear());
}

/// Cuts the window to its parts' shapes: whatever lies in a part's box but outside its
/// outline isn't drawn and lets the mouse through, so the panels' contents end at their round
/// corners. The rest of the window stays as it is, and so do the `keep` shapes (outlines in
/// DIPs in the window), even where they're in a part's box.
/// How far outside the panels' drawn edge the window's cut runs, in DIPs.
// One DIP: past half a pixel out, nothing of the edge's smoothing is drawn, and what goes on
// under the edge (the deck's pills) shows past it no further.
const EDGE_ROOM: f32 = 1.0;

/// Only the launcher's own box, `span` (its top and bottom in DIPs in the window), is kept: the
/// window around it lets the mouse through to what's under it.
///
/// The cut and the frame drawn for it don't reach the screen in the same instant, so a cut
/// that changes is first set together with the one before it, which chops neither frame, and
/// only tightened to the new one by `tighten` once it has held still. Says whether the cut is
/// loose now, for the caller to tighten it later.
pub fn clip(hwnd: HWND, parts: &[Clipped], keep: &[Vec<(f32, f32)>], span: (f32, f32)) -> bool {
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::Graphics::Gdi::{
        CombineRgn, CreatePolygonRgn, CreateRectRgn, DeleteObject, RGN_COPY, RGN_DIFF, RGN_OR, SetWindowRgn, WINDING,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
    unsafe {
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        let mut client = RECT::default();
        if GetClientRect(hwnd, &mut client).is_err() {
            return false;
        }
        // A window's region is placed from the window's corner, not its client area's: where
        // the client area starts inside the window shifts everything, or the cut sits up and
        // left of what's drawn and eats the right and bottom edges.
        let (mut corner, mut origin) = (RECT::default(), POINT::default());
        if GetWindowRect(hwnd, &mut corner).is_err() || !ClientToScreen(hwnd, &mut origin).as_bool() {
            return false;
        }
        let (dx, dy) = (origin.x - corner.left, origin.y - corner.top);
        let px = |v: f32| (v * scale).round() as i32;
        let mut key = vec![client.right, client.bottom, dx, dy, px(span.0), px(span.1)];
        let polygons: Vec<(RECT, Vec<POINT>)> = parts
            .iter()
            .filter(|part| part.outline.len() >= 3 && part.width > 0.0 && part.height > 0.0)
            .map(|part| {
                let rect = RECT {
                    left: px(part.left) + dx,
                    top: px(part.top) + dy,
                    right: px(part.left + part.width) + dx,
                    bottom: px(part.top + part.height) + dy,
                };
                // A polygon's region leaves out its right and bottom edges' pixels: those sides
                // go one further, so the border there isn't cut off.
                let (mid_x, mid_y) = ((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2);
                // Just outside the drawn edge: the cut is whole pixels, so on the curve it would
                // chop the edge's soft last pixel into steps; out here it only cuts what's clear.
                let points = crate::shape::grow(&part.outline, EDGE_ROOM)
                    .iter()
                    .map(|&(x, y)| {
                        let (x, y) = (px(x) + dx, px(y) + dy);
                        POINT { x: x + i32::from(x > mid_x), y: y + i32::from(y > mid_y) }
                    })
                    .collect();
                (rect, points)
            })
            .collect();
        for (rect, points) in &polygons {
            key.extend([rect.left, rect.top, rect.right, rect.bottom]);
            key.extend(points.iter().flat_map(|p| [p.x, p.y]));
        }
        let keep: Vec<Vec<POINT>> = keep
            .iter()
            .filter(|shape| shape.len() >= 3)
            .map(|shape| shape.iter().map(|&(x, y)| POINT { x: px(x) + dx, y: px(y) + dy }).collect())
            .collect();
        for shape in &keep {
            key.push(-1);
            key.extend(shape.iter().flat_map(|p| [p.x, p.y]));
        }
        if CLIP.with(|c| *c.borrow() == key) {
            return LOOSE.get().is_some();
        }
        CLIP.with(|c| *c.borrow_mut() = key);
        let all = CreateRectRgn(
            0,
            (px(span.0) + dy).max(0),
            corner.right - corner.left,
            (px(span.1) + dy).min(corner.bottom - corner.top),
        );
        for (rect, points) in &polygons {
            let outside = CreateRectRgn(rect.left, rect.top, rect.right, rect.bottom);
            let inside = CreatePolygonRgn(points, WINDING);
            CombineRgn(Some(outside), Some(outside), Some(inside), RGN_DIFF);
            CombineRgn(Some(all), Some(all), Some(outside), RGN_DIFF);
            _ = DeleteObject(outside.into());
            _ = DeleteObject(inside.into());
        }
        for shape in &keep {
            let back = CreatePolygonRgn(shape, WINDING);
            CombineRgn(Some(all), Some(all), Some(back), RGN_OR);
            _ = DeleteObject(back.into());
        }
        let tight = CreateRectRgn(0, 0, 0, 0);
        CombineRgn(Some(tight), Some(all), None, RGN_COPY);
        if let Some(before) = TIGHT.replace(Some(tight)) {
            CombineRgn(Some(all), Some(all), Some(before), RGN_OR);
            _ = DeleteObject(before.into());
            LOOSE.set(Some(std::time::Instant::now()));
        }
        // The window owns the region from here on.
        SetWindowRgn(hwnd, Some(all), true);
        LOOSE.get().is_some()
    }
}
