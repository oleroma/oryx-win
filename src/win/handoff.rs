//! Running deck items: opening links, handing text to apps through their links or command
//! lines, the clipboard. Oryx never types into other apps. Jobs wait for the launcher to hide and
//! for keys to come up, so they run on their own thread.

use super::reveal;
use super::shell::toast;
use oryx_win::deck::{Handoff, Method};
use oryx_win::shellcmd::Shell;
use oryx_win::system::SystemAction;
use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows::Win32::Globalization::{GetUserDefaultGeoName, GetUserDefaultLocaleName};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY, VK_CONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_N, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, CreateWindowExW, HWND_MESSAGE, SW_SHOWNORMAL, WINDOW_EX_STYLE,
};
use windows::core::{HSTRING, PCWSTR, w};

/// The app a handoff goes to.
#[derive(Clone, Debug)]
pub struct Target {
    pub name: String,
    /// What the shell opens to start it.
    pub open: String,
    pub exe: Option<String>,
}

impl Target {
    pub fn of(app: &oryx_win::apps::AppEntry) -> Target {
        Target { name: app.name.clone(), open: app.open.clone(), exe: app.exe.clone() }
    }
}

pub enum Job {
    /// Opens a link, a protocol, a file or an app.
    Open(String),
    /// Copies the text and says so.
    Copy(String),
    /// Opens Settings and types the text into its search box.
    SettingsSearch(String),
    /// Hands the text to an app, trying each handoff in turn: its link or command line, else
    /// copying the text and opening the app. Oryx never types into other apps.
    App { target: Target, text: String, handoffs: Vec<Handoff> },
    /// Runs a command in a visible terminal that stays open.
    Terminal { command: String, shell: Shell },
    /// Opens the Windows share dialog with the text.
    Share(String),
    /// Presses a Windows button: lock, sleep, media keys and the like.
    System(SystemAction),
}

static WORKER: OnceLock<Sender<(Job, isize)>> = OnceLock::new();

/// Runs a job once Oryx's window `launcher` has hidden. Call while Oryx is still in front: it
/// passes the right to come to front on to the app.
pub fn run(job: Job, launcher: HWND) {
    unsafe { _ = AllowSetForegroundWindow(ASFW_ANY) };
    let sender = WORKER.get_or_init(|| {
        let (sender, receiver) = channel::<(Job, isize)>();
        std::thread::Builder::new()
            .name("oryx-handoff".into())
            .spawn(move || {
                super::scan::init_com();
                let owner = unsafe {
                    CreateWindowExW(
                        WINDOW_EX_STYLE(0),
                        w!("STATIC"),
                        w!("Oryx clipboard"),
                        Default::default(),
                        0,
                        0,
                        0,
                        0,
                        Some(HWND_MESSAGE),
                        None,
                        None,
                        None,
                    )
                    .unwrap_or_default()
                };
                for (job, launcher) in receiver {
                    perform(job, HWND(launcher as _), owner);
                }
            })
            .expect("couldn't start the handoff thread");
        sender
    });
    let _ = sender.send((job, launcher.0 as isize));
}

fn perform(job: Job, launcher: HWND, owner: HWND) {
    match job {
        Job::Open(target) => {
            if let Err(err) = shell_open(&target, None) {
                toast(&format!("Couldn't open {target}: {}", err.message()));
            }
        }
        Job::Copy(text) => {
            if copy(owner, &text) {
                let short: String = text.chars().take(60).collect();
                toast(&format!("Copied {short}"));
            } else {
                toast("Couldn't copy: another app holds the clipboard");
            }
        }
        // Settings doesn't put the cursor in its search box when it opens, so pasting there
        // can't be done reliably: the text is copied for the user to paste.
        Job::SettingsSearch(text) => {
            let copied = copy(owner, &text);
            let opened = shell_open("ms-settings:", None).is_ok();
            toast(match (copied, opened) {
                (true, true) => "Text copied, paste it into the Settings search box.",
                (true, false) => "Text copied, but Settings didn't open.",
                _ => "Couldn't copy the text: another app holds the clipboard",
            });
        }
        Job::Terminal { command, shell } => terminal(&command, shell),
        Job::Share(text) => {
            // The dialog belongs in front, so it waits until the launcher is gone.
            wait_until(Duration::from_millis(500), || !reveal::is_visible(launcher));
            super::shell::share(text);
        }
        Job::System(action) => system(action, launcher),
        Job::App { target, text, handoffs } => {
            for handoff in handoffs {
                let started = Instant::now();
                let result = match handoff.method {
                    Method::Url | Method::Protocol => shell_open(&handoff.value, None).map_err(|e| e.message()),
                    Method::Args => match &target.exe {
                        Some(exe) => shell_open(exe, Some(&handoff.value)).map_err(|e| e.message()),
                        None => Err("its program isn't known".into()),
                    },
                    Method::Copy => {
                        let copied = copy(owner, &text);
                        let opened = shell_open(&target.open, None);
                        toast(match (copied, opened.is_ok()) {
                            (true, true) => "Text copied, paste it.",
                            (true, false) => "Text copied, but the app didn't open.",
                            _ => "Couldn't copy the text: another app holds the clipboard",
                        });
                        Ok(())
                    }
                };
                match result {
                    Ok(()) => {
                        log::info!(
                            "handoff: {} to {} in {}",
                            handoff.method.name(),
                            target.name,
                            oryx_win::latency::ms(started.elapsed())
                        );
                        return;
                    }
                    Err(err) => log::warn!("handoff: {} to {} failed: {err}", handoff.method.name(), target.name),
                }
            }
        }
    }
}

/// Opens the shell in Windows Terminal, in the home folder, running the command; in a plain
/// console window when Windows Terminal isn't installed.
fn terminal(command: &str, shell: Shell) {
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let arguments = shell.interactive_arguments(command);
    // Windows Terminal reads `;` as "open another tab" unless it's escaped.
    let wt = format!("-d {} {} {}", oryx_win::deck::quote_arg(&home), shell.program(), arguments.replace(';', "\\;"));
    if shell_open("wt.exe", Some(&wt)).is_ok() {
        return;
    }
    if let Err(err) = shell_open(shell.program(), Some(&arguments)) {
        toast(&format!("Couldn't open {}: {}", shell.label(), err.message()));
    }
}

/// Runs a system action once the launcher is gone and the hotkey's keys are up, so the keys
/// pressed here don't mix with the user's.
fn system(action: SystemAction, launcher: HWND) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        VK_A, VK_D, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_TAB, VK_VOLUME_DOWN,
        VK_VOLUME_MUTE, VK_VOLUME_UP,
    };
    wait_until(Duration::from_millis(500), || !reveal::is_visible(launcher));
    if !wait_until(Duration::from_secs(3), modifiers_up) {
        toast("Let go of the keys and try again");
        return;
    }
    let ok = match action {
        SystemAction::Lock => unsafe { windows::Win32::System::Shutdown::LockWorkStation().is_ok() },
        // Sleep, not hibernate; wake events stay on.
        SystemAction::Sleep => unsafe { windows::Win32::System::Power::SetSuspendState(false, false, false) },
        SystemAction::ShowDesktop => press(&[VK_LWIN, VK_D]),
        SystemAction::TaskView => press(&[VK_LWIN, VK_TAB]),
        SystemAction::ActionCenter => press(&[VK_LWIN, VK_A]),
        SystemAction::Notifications => press(&[VK_LWIN, VK_N]),
        SystemAction::VolumeUp => press(&[VK_VOLUME_UP]),
        SystemAction::VolumeDown => press(&[VK_VOLUME_DOWN]),
        SystemAction::Mute => press(&[VK_VOLUME_MUTE]),
        SystemAction::PlayPause => press(&[VK_MEDIA_PLAY_PAUSE]),
        SystemAction::NextTrack => press(&[VK_MEDIA_NEXT_TRACK]),
        SystemAction::PreviousTrack => press(&[VK_MEDIA_PREV_TRACK]),
    };
    log::info!("system: {} {}", action.name(), if ok { "done" } else { "failed" });
    if !ok {
        toast(&format!("Windows didn't take \"{}\"", action.name()));
    }
}

/// ShellExecute, as Explorer opens things. `params` go on the command line.
fn shell_open(file: &str, params: Option<&str>) -> windows::core::Result<()> {
    let file_w = HSTRING::from(file);
    let params_w = params.map(HSTRING::from);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file_w.as_ptr()),
        lpParameters: params_w.as_ref().map_or(PCWSTR::null(), |p| PCWSTR(p.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    let result = unsafe { ShellExecuteExW(&mut info) };
    match &result {
        Ok(()) => log::info!("open: {}{}", loggable(file), arguments_note(params)),
        Err(err) => log::warn!("open: {}{} failed: {err}", loggable(file), arguments_note(params)),
    }
    result
}

/// What the log may say about a file `shell_open` opens: a URL holds the typed text, so only
/// its scheme and host are kept; a program or file path is kept whole.
fn loggable(file: &str) -> String {
    match file.split_once(':') {
        // One letter before the colon is a drive, as in C:\.
        Some((scheme, rest)) if scheme.len() > 1 => {
            // A host may carry a user and password before `@`; only what follows is kept.
            let host = rest.strip_prefix("//").map(|r| {
                let authority = r.split(['/', '?', '#']).next().unwrap_or("");
                authority.rsplit('@').next().unwrap_or("")
            });
            match host {
                Some(host) => format!("{scheme}://{host}/… ({} characters)", file.chars().count()),
                None => format!("{scheme}:… ({} characters)", file.chars().count()),
            }
        }
        _ => file.to_string(),
    }
}

/// The arguments' length, never their text: they can hold typed text or a command.
fn arguments_note(params: Option<&str>) -> String {
    params.map(|p| format!(" with {} characters of arguments", p.chars().count())).unwrap_or_default()
}

fn wait_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    loop {
        if done() {
            return true;
        }
        if start.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// True when no modifier is physically down, so Ctrl+V doesn't become Alt+Ctrl+V.
fn modifiers_up() -> bool {
    [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN, VK_LMENU, VK_RMENU, VK_LSHIFT, VK_RSHIFT]
        .iter()
        .all(|&key| unsafe { GetAsyncKeyState(key.0 as i32) } as u16 & 0x8000 == 0)
}

/// Presses the keys in order, lets go in reverse, and always lets go of all of them.
fn press(keys: &[VIRTUAL_KEY]) -> bool {
    let key = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                ..Default::default()
            },
        },
    };
    let inputs: Vec<INPUT> =
        keys.iter().map(|&k| key(k, false)).chain(keys.iter().rev().map(|&k| key(k, true))).collect();
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        log::warn!("keys: only {sent} of {} key events went through; releasing the keys", inputs.len());
        let ups: Vec<INPUT> = keys.iter().rev().map(|&k| key(k, true)).collect();
        unsafe { SendInput(&ups, size_of::<INPUT>() as i32) };
        return false;
    }
    true
}

/// Puts text on the clipboard. Retries a little, since other apps hold it briefly.
pub fn copy(owner: HWND, text: &str) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    for _ in 0..10 {
        unsafe {
            if OpenClipboard(Some(owner)).is_err() {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            let ok = EmptyClipboard().is_ok() && set_text(&wide);
            _ = CloseClipboard();
            return ok;
        }
    }
    false
}

unsafe fn set_text(wide: &[u16]) -> bool {
    unsafe {
        let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) else { return false };
        let pointer = GlobalLock(memory) as *mut u16;
        if pointer.is_null() {
            _ = GlobalFree(Some(memory));
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), pointer, wide.len());
        _ = GlobalUnlock(memory);
        // The clipboard owns the memory once this succeeds.
        if SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(memory.0))).is_err() {
            _ = GlobalFree(Some(memory));
            return false;
        }
        true
    }
}

/// The Amazon store domain: the user's pick, else the Windows region's store, else `com`.
pub fn amazon_domain(picked: Option<String>) -> String {
    if let Some(domain) = picked {
        return domain;
    }
    static REGION: OnceLock<&'static str> = OnceLock::new();
    REGION
        .get_or_init(|| {
            let mut geo = [0u16; 16];
            let mut locale = [0u16; 85];
            let geo_len = unsafe { GetUserDefaultGeoName(&mut geo) }.max(1) as usize - 1;
            let locale_len = unsafe { GetUserDefaultLocaleName(&mut locale) }.max(1) as usize - 1;
            let geo = String::from_utf16_lossy(&geo[..geo_len]);
            let locale = String::from_utf16_lossy(&locale[..locale_len]);
            // "it-IT" names Italy last.
            let from_locale = locale.rsplit('-').next().unwrap_or("").to_string();
            oryx_win::deck::amazon_domain([geo.as_str(), from_locale.as_str()])
        })
        .to_string()
}
