//! The shortcut remapper's thread: a low-level keyboard hook that runs the remap engine.
//!
//! Windows makes every keystroke wait for this hook, so it lives on its own thread that does
//! nothing else, at the highest priority, and the hook only reads a small table. The GPUI thread
//! never touches it: new remaps arrive as a thread message and are swapped in between keys. The
//! hook is only installed while there are key remaps (or settings is recording a shortcut), so
//! with none Oryx adds nothing to typing at all.
//!
//! Remaps that open an app are registered as Windows hotkeys from this thread instead, which
//! costs typing nothing either; only one Windows won't give out (such as one it keeps for
//! itself) falls back to the hook.
//!
//! The same hook counts rapid taps of the launcher hotkey, a shortcut of their own (see
//! `crate::taps`); it's on while that shortcut is.

use super::shell::{self, ShellEvent};
use crate::remap::{Action, Engine, Out, RemapEntry, Signal, Verdict};
use crate::taps::TapKey;
use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC_EX, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, MapVirtualKeyW,
    RegisterHotKey, SendInput, UnregisterHotKey, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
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
/// Taps of the hotkey that make a shortcut: how many (0 when off), how soon each must follow,
/// the key, and the modifiers held meanwhile (1 Alt, 2 Ctrl, 4 Shift, 8 Win).
static TAPS_NEEDED: AtomicU32 = AtomicU32::new(0);
static TAPS_GAP: AtomicU32 = AtomicU32::new(250);
static TAPS_KEY: AtomicU32 = AtomicU32::new(0x20);
static TAPS_MODS: AtomicU32 = AtomicU32::new(1);
/// Turn the tap shortcut's hook on or off as `TAPS_NEEDED` says.
const WM_APP_TAPS: u32 = WM_APP + 3;
static PENDING: Mutex<Option<Vec<RemapEntry>>> = Mutex::new(None);

struct State {
    engine: Engine,
    /// The config's remaps, which app remaps point into by place.
    entries: Vec<RemapEntry>,
    /// Ids of the Windows hotkeys registered for app remaps: the entry's place plus one.
    hotkeys: Vec<i32>,
    hook: Option<HHOOK>,
    /// Each key's scan code, and whether it's an extended key, for the keys sent.
    scan: [(u16, bool); 256],
    record_timer: usize,
    taps: crate::taps::Taps,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State {
        engine: Engine::default(),
        entries: Vec::new(),
        hotkeys: Vec::new(),
        hook: None,
        scan: [(0, false); 256],
        record_timer: 0,
        taps: crate::taps::Taps::default(),
    });
}

/// Starts the thread with the config's remaps.
pub fn start(entries: Vec<RemapEntry>) {
    *PENDING.lock().unwrap() = Some(entries);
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
pub fn set(entries: Vec<RemapEntry>) {
    *PENDING.lock().unwrap() = Some(entries);
    post(WM_APP_TABLE, 0);
}

/// Sets the shortcut of rapid taps of the hotkey's key with its modifiers held: `needed` taps
/// (0 turns it off), each within `gap` milliseconds of the last. It arrives as
/// `ShellEvent::SpaceTaps`.
pub fn set_taps(needed: u32, gap: u32, hotkey: crate::hotkey::Hotkey) {
    let mods =
        u32::from(hotkey.alt) | u32::from(hotkey.ctrl) << 1 | u32::from(hotkey.shift) << 2 | u32::from(hotkey.win) << 3;
    TAPS_KEY.store(u32::from(hotkey.vk), Ordering::Release);
    TAPS_MODS.store(mods, Ordering::Release);
    TAPS_NEEDED.store(needed, Ordering::Release);
    TAPS_GAP.store(gap, Ordering::Release);
    post(WM_APP_TAPS, 0);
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
            WM_APP_TAPS => sync_hook(),
            WM_HOTKEY => open_app(msg.wParam.0.wrapping_sub(1)),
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
    let Some(entries) = PENDING.lock().unwrap().take() else { return };
    STATE.with_borrow_mut(|state| {
        for id in state.hotkeys.drain(..) {
            unsafe { _ = UnregisterHotKey(None, id) };
        }
        let mut table = crate::remap::table(&entries);
        // App remaps become Windows hotkeys where Windows allows; the rest stay with the hook.
        table.retain(|remap| {
            let Action::Open(index) = remap.action else { return true };
            let id = index as i32 + 1;
            let from = remap.from;
            let mut modifiers = MOD_NOREPEAT;
            for (on, flag) in
                [(from.alt, MOD_ALT), (from.ctrl, MOD_CONTROL), (from.shift, MOD_SHIFT), (from.win, MOD_WIN)]
            {
                if on {
                    modifiers |= flag;
                }
            }
            match unsafe { RegisterHotKey(None, id, modifiers, from.vk as u32) } {
                Ok(()) => {
                    state.hotkeys.push(id);
                    false
                }
                Err(err) => {
                    log::info!("remapper: {from} isn't free as a hotkey ({err}), so the keyboard hook takes it");
                    true
                }
            }
        });
        log::info!("remapper: {} remaps, {} as hotkeys", table.len() + state.hotkeys.len(), state.hotkeys.len());
        state.engine.set_table(table);
        state.entries = entries;
    });
    sync_hook();
}

/// Asks the app to open the app of the remap at `index`.
fn open_app(index: usize) {
    let entry = STATE.with_borrow(|state| state.entries.get(index).cloned());
    if let Some(entry) = entry.filter(|entry| entry.opens_app()) {
        shell::send(ShellEvent::OpenApp(entry));
    }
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
        let needed = state.engine.has_remaps()
            || state.engine.recording()
            || state.engine.busy()
            || TAPS_NEEDED.load(Ordering::Acquire) > 0;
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
            let mut signal = None;
            let mut tapped = false;
            let verdict = STATE.with(|state| {
                let Ok(mut state) = state.try_borrow_mut() else { return Verdict::Pass };
                let needed = TAPS_NEEDED.load(Ordering::Relaxed);
                if needed > 0 {
                    let vk = key.vkCode;
                    let modifier = matches!(vk, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5);
                    let ours =
                        vk == TAPS_KEY.load(Ordering::Relaxed) && modifiers_held(TAPS_MODS.load(Ordering::Relaxed));
                    let kind = match (modifier, ours) {
                        (true, _) => TapKey::Modifier,
                        (false, true) => TapKey::Ours,
                        (false, false) => TapKey::Other,
                    };
                    let gap = TAPS_GAP.load(Ordering::Relaxed);
                    tapped = state.taps.on_key(kind, down, key.time, needed, gap);
                }
                let verdict = state.engine.on_key(key.vkCode as u16, down, &mut out, &mut signal);
                if !out.keys().is_empty() {
                    send(&out, &state.scan);
                }
                verdict
            });
            if tapped {
                shell::send(ShellEvent::SpaceTaps);
            }
            match signal {
                Some(Signal::Recorded(keys)) => shell::send(ShellEvent::Recorded(Some(keys))),
                Some(Signal::Cancelled) => shell::send(ShellEvent::Recorded(None)),
                Some(Signal::Open(index)) => open_app(index),
                None => {}
            }
            if verdict == Verdict::Swallow {
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Whether exactly these modifiers are held (1 Alt, 2 Ctrl, 4 Shift, 8 Win).
fn modifiers_held(mods: u32) -> bool {
    let held = |vk: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(vk.0)) } < 0;
    let now = u32::from(held(VK_MENU))
        | u32::from(held(VK_CONTROL)) << 1
        | u32::from(held(VK_SHIFT)) << 2
        | u32::from(held(VK_LWIN) || held(VK_RWIN)) << 3;
    now == mods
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
