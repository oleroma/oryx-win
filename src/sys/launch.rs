//! Opening apps. ShellExecute can block for seconds (network shortcuts, slow handlers), so it
//! runs on its own thread and the launcher is already gone when it starts.

use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};
use windows::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL};
use windows::core::{HSTRING, PCWSTR, w};

static LAUNCHER: OnceLock<Sender<String>> = OnceLock::new();

/// Opens `target` (a `shell:AppsFolder\…` path, a shortcut, a file or a URL) as Explorer would.
/// Call while Oryx is still in front: it passes the right to come to front on to the app.
pub fn open(target: &str) {
    unsafe { _ = AllowSetForegroundWindow(ASFW_ANY) };
    let sender = LAUNCHER.get_or_init(|| {
        let (sender, receiver) = channel::<String>();
        std::thread::Builder::new()
            .name("oryx-launch".into())
            .spawn(move || {
                super::scan::init_com();
                for target in receiver {
                    shell_execute(&target);
                }
            })
            .expect("couldn't start the launch thread");
        sender
    });
    let _ = sender.send(target.to_string());
}

/// Opens a link from an answer or a page in the browser: web addresses only, as the rest could
/// start a program.
pub fn open_link(url: &str) {
    match crate::links::web(url) {
        Some(url) => open(url),
        None => log::warn!("open: kept a link that isn't a web address from opening"),
    }
}

/// Opens `target` behind Oryx: the app it goes to (a browser, for a new tab) may not take the
/// front for a moment, so the launcher stays up. Any click or Alt undoes the lock early.
pub fn open_behind(target: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{LSFW_LOCK, LSFW_UNLOCK, LockSetForegroundWindow};
    unsafe { _ = LockSetForegroundWindow(LSFW_LOCK) };
    let target = target.to_string();
    let spawned = std::thread::Builder::new().name("oryx-open-behind".into()).spawn(move || {
        super::scan::init_com();
        shell_execute(&target);
        std::thread::sleep(std::time::Duration::from_millis(2500));
        unsafe { _ = LockSetForegroundWindow(LSFW_UNLOCK) };
    });
    if spawned.is_err() {
        unsafe { _ = LockSetForegroundWindow(LSFW_UNLOCK) };
    }
}

fn shell_execute(target: &str) {
    let file = HSTRING::from(target);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    match unsafe { ShellExecuteExW(&mut info) } {
        Ok(()) => log::info!("open: {target}"),
        Err(err) => log::warn!("open: {target} failed: {err}"),
    }
}
