//! One Oryx at a time. A second start hands over to the running one and exits.

use super::shell::{WM_APP_QUIT, WM_APP_SHOW, class_name};
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, LPARAM, WPARAM};
use windows::Win32::System::Threading::{CreateMutexW, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW,
};

/// Held for the life of the process.
pub struct Instance(#[allow(dead_code)] HANDLE);

/// What a start was asked to do, from its command line.
#[derive(Clone, Copy, PartialEq)]
pub enum Start {
    /// Started by the user: show the launcher.
    Show,
    /// `--hidden`, from autostart: stay in the tray.
    Hidden,
    /// `--quit`: stop the running Oryx and wait until it's gone.
    Quit,
}

/// Becomes the one instance, or hands `start` to the running one and returns None.
pub fn acquire(start: Start) -> Option<Instance> {
    let name = windows::core::HSTRING::from(super::identity().instance);
    let mutex = unsafe { CreateMutexW(None, false, &name) }.ok()?;
    let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if !already && start != Start::Quit {
        return Some(Instance(mutex));
    }
    unsafe { _ = CloseHandle(mutex) };
    if !already {
        return None;
    }
    let Ok(hwnd) = (unsafe { FindWindowW(&class_name(), None) }) else {
        log::warn!("instance: another Oryx holds the lock but has no window yet");
        return None;
    };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    match start {
        Start::Show => unsafe {
            // This process was started by the user, so it may pass on the right to come to front.
            _ = AllowSetForegroundWindow(pid);
            _ = PostMessageW(Some(hwnd), WM_APP_SHOW, WPARAM(0), LPARAM(0));
        },
        Start::Hidden => {}
        Start::Quit => unsafe {
            let process = OpenProcess(PROCESS_SYNCHRONIZE, false, pid);
            _ = PostMessageW(Some(hwnd), WM_APP_QUIT, WPARAM(0), LPARAM(0));
            if let Ok(process) = process {
                WaitForSingleObject(process, 5000);
                _ = CloseHandle(process);
            }
        },
    }
    None
}
