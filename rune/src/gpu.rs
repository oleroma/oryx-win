//! Which graphics chip draws: the one Windows' own setting names for this exe (Settings → System
//! → Display → Graphics: "Power saving" or "High performance"). Rune alone picks the chip the
//! screen is plugged into and never reads that setting, so it's read here and handed to wgpu as
//! `WGPU_POWER_PREF` before the GPU starts. With no setting ("Let Windows decide" or none), Rune
//! picks as it does.

/// Windows' choice for this exe: 1 power saving, 2 high performance, `None` for none.
#[cfg(windows)]
fn windows_choice() -> Option<u8> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let exe = std::env::current_exe().ok()?;
    let out = std::process::Command::new("reg")
        .args(["query", r"HKCU\Software\Microsoft\DirectX\UserGpuPreferences", "/v"])
        .arg(&exe)
        .creation_flags(NO_WINDOW)
        .output()
        .ok()?;
    preference(&String::from_utf8_lossy(&out.stdout))
}

#[cfg_attr(not(windows), allow(dead_code))]
/// The `GpuPreference=N;` number in `reg query`'s output; 0 ("let Windows decide") is none.
fn preference(reg: &str) -> Option<u8> {
    let at = reg.find("GpuPreference=")? + "GpuPreference=".len();
    match reg[at..].chars().next()? {
        '1' => Some(1),
        '2' => Some(2),
        _ => None,
    }
}

/// Follows Windows' setting; says what it did, for the log. Call first in `main`, before any thread.
pub fn follow_windows() -> String {
    #[cfg(windows)]
    let choice = windows_choice();
    #[cfg(not(windows))]
    let choice: Option<u8> = None;
    let (value, words) = match choice {
        Some(1) => ("low", "Windows setting: Power saving"),
        Some(2) => ("high", "Windows setting: High performance"),
        _ => return "Windows setting: none (Rune picks the chip the screen is on)".into(),
    };
    // SAFETY: first thing in `main`, before any other thread exists.
    unsafe { std::env::set_var("WGPU_POWER_PREF", value) };
    words.into()
}

#[cfg(test)]
mod tests {
    use super::preference;

    #[test]
    fn reads_the_number_from_reg_query() {
        let out = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\DirectX\\UserGpuPreferences\r\n    C:\\Users\\a\\AppData\\Local\\Programs\\Oryx (Rune)\\oryx-rune.exe    REG_SZ    GpuPreference=1;\r\n";
        assert_eq!(preference(out), Some(1));
        assert_eq!(preference("x REG_SZ GpuPreference=2;"), Some(2));
        assert_eq!(preference("x REG_SZ GpuPreference=0;"), None);
        assert_eq!(preference("ERROR: The system was unable to find the specified registry key or value."), None);
    }
}
