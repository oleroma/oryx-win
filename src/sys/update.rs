//! Self-update: a new build waiting next to this exe as `oryx-win.exe.new` (put there by the
//! install hook, which never stops or starts Oryx) is swapped in and started, and this Oryx
//! quits. See `crate::update` for the file side.
//!
//! A thread looks for the file every couple of seconds and tells the app. The app waits while
//! the launcher is open, so an update never interrupts typing; an open settings window is
//! opened again by the new Oryx. A launcher kept open until Esc doesn't hold it off for good:
//! once nothing's been typed or clicked for a while, the new Oryx takes over and opens it again.
//! The new
//! Oryx starts hidden with `--after <pid>` and waits for this one to quit before it takes over.

use super::shell::{self, ShellEvent};
use crate::update::{self, Stamp};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};

const TICK: Duration = Duration::from_secs(2);
/// Passed to the new build when the settings window was open, so it opens it again.
pub const SETTINGS_ARG: &str = "--settings";
/// Passed to the new build when the launcher was kept open, so it shows it again.
pub const LAUNCHER_ARG: &str = "--launcher";
/// How long nothing must have been typed or clicked before an update replaces an Oryx whose
/// launcher is kept open until Esc.
pub const IDLE_FOR: Duration = Duration::from_secs(5);
/// Passed to the new build with this process's id.
pub const AFTER_ARG: &str = "--after";

/// This exe's path from when it started (after a swap, the same path holds the new build).
static EXE: OnceLock<PathBuf> = OnceLock::new();
/// The waiting build whose update failed: not tried again until it's installed again.
static FAILED: Mutex<Option<Stamp>> = Mutex::new(None);

/// Starts looking for a waiting build.
pub fn start() {
    let Ok(exe) = std::env::current_exe() else { return };
    log::info!("update: watching {}", update::new_path(&exe).display());
    let exe = EXE.get_or_init(|| exe).clone();
    std::thread::Builder::new()
        .name("oryx-update".into())
        .spawn(move || {
            let mut announced = None;
            loop {
                // Left by the update that started this Oryx, once the old one has exited.
                update::remove_old(&exe);
                let waiting = update::waiting(&exe);
                if waiting.is_some() && waiting != *FAILED.lock().unwrap() {
                    if waiting != announced {
                        log::info!("update: a new build waits at {}", update::new_path(&exe).display());
                        announced = waiting.clone();
                    }
                    shell::send(ShellEvent::Update);
                }
                std::thread::sleep(TICK);
            }
        })
        .expect("couldn't start the update thread");
}

/// At start, before anything else runs: a build left waiting (Oryx quit some other way than by
/// an update, say from the tray) is swapped in and started now, rather than this old one going
/// on. `show` passes the launcher on to it. Not for a build an update just started, so a
/// failed swap can't go round and round. True when this Oryx should quit now.
pub fn apply_at_start(show: bool) -> bool {
    if std::env::args().any(|a| a == AFTER_ARG) {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else { return false };
    let exe = EXE.get_or_init(|| exe);
    if update::waiting(exe).is_none() {
        return false;
    }
    log::info!("update: a new build waited at start, starting it instead");
    apply(Reopen {
        settings: std::env::args().any(|a| a == SETTINGS_ARG),
        launcher: show || std::env::args().any(|a| a == LAUNCHER_ARG),
    })
}

/// What the new build opens again as it starts: what this one had open.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reopen {
    pub settings: bool,
    pub launcher: bool,
}

/// Swaps the waiting build in and starts it. True when it runs, and this Oryx should quit now.
pub fn apply(reopen: Reopen) -> bool {
    let Some(exe) = EXE.get() else { return false };
    let Some(stamp) = update::waiting(exe) else { return false };
    let fail = |what: String| {
        log::warn!("update: {what}; staying on this build until a new one is installed");
        *FAILED.lock().unwrap() = Some(stamp.clone());
        false
    };
    let old = match update::swap(exe) {
        Ok(old) => old,
        Err(err) => return fail(format!("couldn't move the new build into place: {err}")),
    };
    match spawn(exe, reopen) {
        Ok(()) => {
            log::info!("update: new build started, quitting");
            true
        }
        Err(err) => {
            if let Some(old) = old
                && let Err(undo) = update::undo_swap(exe, &old)
            {
                log::error!("update: couldn't put this build back from {}: {undo}", old.display());
            }
            fail(format!("couldn't start the new build: {err}"))
        }
    }
}

/// Starts `exe` hidden, waiting for this process to quit. Started directly rather than through
/// the shell, and with no handles of ours, so it runs just like this Oryx did.
fn spawn(exe: &Path, reopen: Reopen) -> std::io::Result<()> {
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    std::process::Command::new(exe)
        .args(["--hidden", AFTER_ARG, &std::process::id().to_string()])
        .args(reopen.settings.then_some(SETTINGS_ARG))
        .args(reopen.launcher.then_some(LAUNCHER_ARG))
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(drop)
}

/// How long since the last key press or mouse input anywhere.
pub fn idle() -> Duration {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: plain queries into a local struct.
    unsafe {
        if !GetLastInputInfo(&mut info).as_bool() {
            return Duration::ZERO;
        }
        Duration::from_millis(u64::from(GetTickCount().wrapping_sub(info.dwTime)))
    }
}

/// For a build started by an update (`--after <pid>`): waits until the Oryx it replaces is gone,
/// so this one can take over as the one instance.
pub fn wait_for_previous() {
    let mut args = std::env::args();
    let Some(pid) = args.by_ref().position(|a| a == AFTER_ARG).and_then(|_| args.next()) else { return };
    let Ok(pid) = pid.parse::<u32>() else { return };
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(process, 15_000);
            _ = CloseHandle(process);
        }
    }
}
