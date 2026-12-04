//! Start at login, through the user's `Run` key (no admin rights needed).

use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegDeleteValueW,
    RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows::core::w;

const RUN_KEY: windows::core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// This Oryx's entry under the `Run` key.
fn value() -> windows::core::HSTRING {
    windows::core::HSTRING::from(super::identity().run_value)
}

/// The command Windows runs at login: this exe, started hidden.
fn command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" --hidden", exe.display()))
}

/// Makes the `Run` entry match the setting. Points it at this exe, so it follows a moved install.
pub fn sync(on: bool) {
    let result = if on { enable() } else { disable() };
    if let Err(err) = result {
        log::warn!("autostart: couldn't {} it: {err}", if on { "turn on" } else { "turn off" });
    }
}

fn open() -> windows::core::Result<HKEY> {
    let mut key = HKEY::default();
    unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, None, KEY_QUERY_VALUE | KEY_SET_VALUE, &mut key).ok()? };
    Ok(key)
}

fn current() -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let found = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            &value(),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    found.is_ok().then(|| String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]))
}

fn enable() -> windows::core::Result<()> {
    let Some(command) = command() else { return Ok(()) };
    if current().as_deref() == Some(command.as_str()) {
        return Ok(());
    }
    let key = open()?;
    let wide: Vec<u16> = command.encode_utf16().chain([0]).collect();
    let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2) };
    let result = unsafe { RegSetValueExW(key, &value(), None, REG_SZ, Some(bytes)).ok() };
    unsafe { _ = RegCloseKey(key) };
    if result.is_ok() {
        log::info!("autostart: on, {command}");
    }
    result
}

fn disable() -> windows::core::Result<()> {
    if current().is_none() {
        return Ok(());
    }
    let key = open()?;
    let result = unsafe { RegDeleteValueW(key, &value()) };
    unsafe { _ = RegCloseKey(key) };
    if result == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    result.ok()?;
    log::info!("autostart: off");
    Ok(())
}
