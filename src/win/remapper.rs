//! The shortcut remapper's thread: a low-level keyboard hook that runs the remap engine.
//!
//! Windows makes every keystroke wait for this hook, so it lives on its own thread that does
//! nothing else, at the highest priority, and the hook only reads a small table. The GPUI thread
//! never touches it: new remaps arrive as a thread message and are swapped in between keys. The
//! hook is only installed while there are remaps (or settings is recording a shortcut), so with
//! none Oryx adds nothing to typing at all.

use super::shell::{self, ShellEvent};
use oryx_win::remap::{Engine, Out, Recorded, Remap, Verdict};
use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
    MAPVK_VK_TO_VSC_EX, MapVirtualKeyW, SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Marks the keys this hook sends, so it lets them through instead of remapping them again.
const SENT_BY_ORYX: usize = 0x4F52_5958; // "ORYX"
/// Swap in the remaps waiting in `PENDING`.
const WM_APP_TABLE: u32 = WM_APP + 1;
/// Start (wparam 1) or stop (0) recording a shortcut for settings.
const WM_APP_RECORD: u32 = WM_APP + 2;
/// Recording gives up after this long, so a closed settings window can't leave keys eaten.
const RECORD_TIMEOUT_MS: u32 = 15_000;

static THREAD: AtomicU32 = AtomicU32::new(0);
static PENDING: Mutex<Option<Vec<Remap>>> = Mutex::new(None);

struct State {
    engine: Engine,
    hook: Option<HHOOK>,
    /// Each key's scan code, and whether it's an extended key, for the keys sent.
    scan: [(u16, bool); 256],
    record_timer: usize,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State {
        engine: Engine::default(),
        hook: None,
        scan: [(0, false); 256],
        record_timer: 0,
    });
}

/// Starts the thread with the config's remaps.
pub fn start(table: Vec<Remap>) {
    *PENDING.lock().unwrap() = Some(table);
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("oryx-remapper".into()).spawn(move || run(ready_tx));
    if spawned.is_err() {
        log::warn!("remapper: couldn't start its thread");
        return;
    }
    if let Ok(id) = ready_rx.recv() {
        THREAD.store(id, Ordering::Release);
    }
}

/// Replaces the remaps; they apply from the next key.
pub fn set(table: Vec<Remap>) {
    *PENDING.lock().unwrap() = Some(table);
    post(WM_APP_TABLE, 0);
}

/// Takes the next shortcut pressed for settings instead of passing it on; it arrives as
/// `ShellEvent::Recorded`.
pub fn record(on: bool) {
    post(WM_APP_RECORD, on as usize);
}

fn post(msg: u32, wparam: usize) {
    let id = THREAD.load(Ordering::Acquire);
    if id != 0 {
        unsafe { _ = PostThreadMessageW(id, msg, WPARAM(wparam), LPARAM(0)) };
    }
}

fn run(ready: std::sync::mpsc::Sender<u32>) {
    unsafe {
        if SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL).is_err() {
            log::warn!("remapper: couldn't raise the thread's priority");
        }
        // Makes the thread's message queue, so messages posted from now on arrive.
        let mut msg = MSG::default();
        _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
    }
    STATE.with_borrow_mut(|state| {
        for vk in 0..256u32 {
            let code = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_VSC_EX) };
            state.scan[vk as usize] = ((code & 0xFF) as u16, code & 0xFF00 == 0xE000);
        }
    });
    let _ = ready.send(unsafe { GetCurrentThreadId() });
    swap_table();

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        match msg.message {
            WM_APP_TABLE => swap_table(),
            WM_APP_RECORD => set_recording(msg.wParam.0 != 0),
            WM_TIMER => {
                let ours = STATE.with_borrow(|s| s.record_timer == msg.wParam.0 && s.engine.recording());
                if ours {
                    set_recording(false);
                    shell::send(ShellEvent::Recorded(None));
                }
            }
            _ => {}
        }
    }
}

fn swap_table() {
    let Some(table) = PENDING.lock().unwrap().take() else { return };
    log::info!("remapper: {} remaps", table.len());
    STATE.with_borrow_mut(|state| state.engine.set_table(table));
    sync_hook();
}

fn set_recording(on: bool) {
    STATE.with_borrow_mut(|state| {
        state.engine.set_recording(on);
        if state.record_timer != 0 {
            unsafe { _ = KillTimer(None, state.record_timer) };
            state.record_timer = 0;
        }
        if on {
            state.record_timer = unsafe { SetTimer(None, 0, RECORD_TIMEOUT_MS, None) };
        }
    });
    sync_hook();
}

/// Installs the hook when there's work for it and removes it when there's none.
fn sync_hook() {
    STATE.with_borrow_mut(|state| {
        let needed = state.engine.has_remaps() || state.engine.recording() || state.engine.busy();
        match (needed, state.hook) {
            (true, None) => {
                let instance = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
                match unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), Some(instance.into()), 0) } {
                    Ok(hook) => {
                        state.hook = Some(hook);
                        log::info!("remapper: keyboard hook on");
                    }
                    Err(err) => log::warn!("remapper: couldn't install the keyboard hook: {err}"),
                }
            }
            (false, Some(hook)) => {
                unsafe { _ = UnhookWindowsHookEx(hook) };
                state.hook = None;
                log::info!("remapper: keyboard hook off");
            }
            _ => {}
        }
    });
}

/// Runs for every key on the system, before any app sees it. Keep it short: no allocation, no
/// lock, no logging on the way through.
unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let key = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if key.dwExtraInfo != SENT_BY_ORYX {
            let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let mut out = Out::new();
            let mut recorded = None;
            let verdict = STATE.with(|state| {
                let Ok(mut state) = state.try_borrow_mut() else { return Verdict::Pass };
                let verdict = state.engine.on_key(key.vkCode as u16, down, &mut out, &mut recorded);
                if !out.keys().is_empty() {
                    send(&out, &state.scan);
                }
                verdict
            });
            if let Some(recorded) = recorded {
                shell::send(ShellEvent::Recorded(match recorded {
                    Recorded::Keys(keys) => Some(keys),
                    Recorded::Cancelled => None,
                }));
            }
            if verdict == Verdict::Swallow {
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Sends the engine's keys in one go, with scan codes, so games that read those get them too.
fn send(out: &Out, scan: &[(u16, bool); 256]) {
    let mut inputs = [INPUT::default(); Out::CAPACITY];
    let keys = out.keys();
    for (input, key) in inputs.iter_mut().zip(keys) {
        let (scan_code, extended) = scan[(key.vk & 0xFF) as usize];
        let mut flags = KEYBD_EVENT_FLAGS(0);
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if !key.down {
            flags |= KEYEVENTF_KEYUP;
        }
        *input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(key.vk),
                    wScan: scan_code,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: SENT_BY_ORYX,
                },
            },
        };
    }
    unsafe { SendInput(&inputs[..keys.len()], size_of::<INPUT>() as i32) };
}
