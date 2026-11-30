//! What the frame-time governor follows on Windows: the power mode (Settings → System → Power) and
//! the refresh rate of the screen the launcher is on. Read at most once a second.

use oryx_win::frame_gov::Power;
use windows::Win32::Foundation::HWND;

/// The power mode and screen rate, re-read when a second has passed.
pub struct Watch {
    read: Option<std::time::Instant>,
    power: Power,
    screen_hz: i32,
}

impl Default for Watch {
    fn default() -> Self {
        Watch { read: None, power: Power::Balanced, screen_hz: 60 }
    }
}

impl Watch {
    /// The power mode and the rate of the screen `hwnd` is on, Hz.
    pub fn now(&mut self, hwnd: HWND) -> (Power, i32) {
        if self.read.is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(1)) {
            self.read = Some(std::time::Instant::now());
            self.power = power();
            self.screen_hz = screen_hz(hwnd).unwrap_or(self.screen_hz);
        }
        (self.power, self.screen_hz)
    }
}

/// Windows' power mode: Energy saver (battery saver) when it's on, else the mode's overlay
/// (`PowerGetEffectiveOverlayScheme`, Windows 10 1809 and later); Balanced when it can't tell.
pub fn power() -> Power {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut status) }.is_ok() && status.SystemStatusFlag == 1 {
        return Power::Saver;
    }
    match overlay() {
        Some(g) if g == windows::core::GUID::from_u128(0x961cc777_2547_4f9d_8174_7d86181b8a7a) => Power::Efficiency,
        Some(g) if g == windows::core::GUID::from_u128(0x3af9b8d9_7c97_431d_ad78_34a8bfea439f) => Power::Better,
        Some(g) if g == windows::core::GUID::from_u128(0xded574b5_45a0_4f42_8737_46345c09c238) => Power::Best,
        _ => Power::Balanced,
    }
}

/// The power mode's overlay scheme; not in the windows crate, so found in powrprof.dll.
fn overlay() -> Option<windows::core::GUID> {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    type Overlay = unsafe extern "system" fn(*mut windows::core::GUID) -> u32;
    unsafe {
        let dll = LoadLibraryW(windows::core::w!("powrprof.dll")).ok()?;
        let raw = GetProcAddress(dll, windows::core::s!("PowerGetEffectiveOverlayScheme"))?;
        let get: Overlay = std::mem::transmute(raw);
        let mut guid = windows::core::GUID::zeroed();
        (get(&mut guid) == 0).then_some(guid)
    }
}

/// The refresh rate of the screen `hwnd` is on, Hz.
pub fn screen_hz(hwnd: HWND) -> Option<i32> {
    use windows::Win32::Graphics::Gdi::{
        DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST,
        MONITORINFOEXW, MonitorFromWindow,
    };
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool() {
            return None;
        }
        let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        if !EnumDisplaySettingsW(windows::core::PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode)
            .as_bool()
        {
            return None;
        }
        // 0 and 1 mean the hardware's default.
        let hz = mode.dmDisplayFrequency as i32;
        (hz > 1).then_some(hz.max(24))
    }
}
