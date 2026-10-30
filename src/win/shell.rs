//! The shell thread: a hidden window that owns the global hotkey, the tray icon and its menu, and
//! hears from a second Oryx instance. It only forwards events; the GPUI thread acts on them.

use futures::channel::mpsc::UnboundedSender;
use oryx_win::hotkey::Hotkey;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIM_SETVERSION, NIN_SELECT, NINF_KEY, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

/// What the shell thread tells the launcher.
#[derive(Debug)]
pub enum ShellEvent {
    /// The hotkey: show the launcher, or hide it when it's in front. Carries when it was heard.
    Toggle(Instant),
    /// Tray click, tray "Open", or a second instance started by the user.
    Show(Instant),
    OpenSettings,
    Rescan,
    SetAutostart(bool),
    /// The hotkey couldn't be registered: another app holds it.
    HotkeyTaken(Hotkey),
    Quit,
}

pub const CLASS_NAME: PCWSTR = w!("OryxWin.Shell");
/// Sent by a second instance: show the launcher.
pub const WM_APP_SHOW: u32 = WM_APP + 1;
/// Sent by `oryx-win --quit`, for example by the installer before it replaces the exe.
pub const WM_APP_QUIT: u32 = WM_APP + 2;
const WM_APP_TRAY: u32 = WM_APP + 3;
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
const HOTKEY_ID: i32 = 1;
const TRAY_ID: u32 = 1;

const MENU_OPEN: usize = 1;
const MENU_SETTINGS: usize = 2;
const MENU_RESCAN: usize = 3;
const MENU_AUTOSTART: usize = 4;
const MENU_QUIT: usize = 5;

struct Shared {
    events: UnboundedSender<ShellEvent>,
    autostart: AtomicBool,
}

static SHARED: OnceLock<Shared> = OnceLock::new();
static WINDOW: OnceLock<isize> = OnceLock::new();
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

fn send(event: ShellEvent) {
    if let Some(shared) = SHARED.get() {
        let _ = shared.events.unbounded_send(event);
    }
}

/// A Windows notification from any thread, for results that arrive after the launcher hid.
pub fn toast(text: &str) {
    notify_titled("Oryx", text, false);
}

pub fn notify_titled(title: &str, text: &str, warning: bool) {
    if let Some(&hwnd) = WINDOW.get() {
        Shell { hwnd }.notify(title, text, warning);
    }
}

/// The shell window, for calls from the GPUI thread.
#[derive(Clone, Copy)]
pub struct Shell {
    hwnd: isize,
}

impl Shell {
    /// Starts the thread and waits until its window and tray icon exist.
    pub fn start(events: UnboundedSender<ShellEvent>, hotkey: Hotkey, autostart: bool) -> Shell {
        let _ = SHARED.set(Shared { events, autostart: AtomicBool::new(autostart) });
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("oryx-shell".into())
            .spawn(move || run(hotkey, ready_tx))
            .expect("couldn't start the shell thread");
        let hwnd = ready_rx.recv().expect("the shell thread stopped");
        let _ = WINDOW.set(hwnd);
        Shell { hwnd }
    }

    fn hwnd(self) -> HWND {
        HWND(self.hwnd as _)
    }

    /// A Windows notification from the tray icon.
    pub fn notify(self, title: &str, text: &str, warning: bool) {
        let mut data = tray_data(self.hwnd());
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = if warning { NIIF_WARNING } else { NIIF_INFO };
        copy_wide(&mut data.szInfoTitle, title);
        copy_wide(&mut data.szInfo, text);
        unsafe { _ = Shell_NotifyIconW(NIM_MODIFY, &data) };
    }

    pub fn set_autostart_checked(self, on: bool) {
        if let Some(shared) = SHARED.get() {
            shared.autostart.store(on, Ordering::Relaxed);
        }
    }

    /// Takes the icon out of the tray before quitting, so no ghost icon stays behind.
    pub fn remove_icon(self) {
        unsafe { _ = Shell_NotifyIconW(NIM_DELETE, &tray_data(self.hwnd())) };
    }
}

fn run(hotkey: Hotkey, ready: std::sync::mpsc::Sender<isize>) {
    let hwnd = unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        RegisterClassW(&class);
        let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        // A hidden top-level window rather than a message-only one: only these hear the
        // TaskbarCreated broadcast, which says to re-add the tray icon after Explorer restarts.
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS_NAME,
            w!("Oryx"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .expect("couldn't create the shell window")
    };
    add_tray_icon(hwnd);
    register_hotkey(hwnd, hotkey);
    let _ = ready.send(hwnd.0 as isize);

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn register_hotkey(hwnd: HWND, hotkey: Hotkey) {
    let mut modifiers = HOT_KEY_MODIFIERS(0) | MOD_NOREPEAT;
    for (on, flag) in
        [(hotkey.alt, MOD_ALT), (hotkey.ctrl, MOD_CONTROL), (hotkey.shift, MOD_SHIFT), (hotkey.win, MOD_WIN)]
    {
        if on {
            modifiers |= flag;
        }
    }
    match unsafe { RegisterHotKey(Some(hwnd), HOTKEY_ID, modifiers, hotkey.vk as u32) } {
        Ok(()) => log::info!("hotkey: {hotkey} registered"),
        Err(err) => {
            log::warn!("hotkey: {hotkey} is taken: {err}");
            send(ShellEvent::HotkeyTaken(hotkey));
        }
    }
}

fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: TRAY_ID, ..Default::default() }
}

fn add_tray_icon(hwnd: HWND) {
    let mut data = tray_data(hwnd);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
    data.uCallbackMessage = WM_APP_TRAY;
    data.hIcon = unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        LoadImageW(
            Some(instance.into()),
            PCWSTR(1 as _),
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR,
        )
        .map(|handle| HICON(handle.0))
        .unwrap_or_default()
    };
    copy_wide(&mut data.szTip, "Oryx");
    unsafe {
        if !Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
            log::warn!("tray: couldn't add the icon");
        }
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
    }
}

fn show_menu(hwnd: HWND, x: i32, y: i32) {
    let autostart = SHARED.get().is_some_and(|s| s.autostart.load(Ordering::Relaxed));
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        _ = AppendMenuW(menu, MF_STRING, MENU_OPEN, w!("Open"));
        _ = AppendMenuW(menu, MF_STRING, MENU_SETTINGS, w!("Settings"));
        _ = AppendMenuW(menu, MF_STRING, MENU_RESCAN, w!("Rescan apps"));
        _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let check = if autostart { MF_CHECKED } else { MF_UNCHECKED };
        _ = AppendMenuW(menu, MF_STRING | check, MENU_AUTOSTART, w!("Start at login"));
        _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit"));
        _ = SetMenuDefaultItem(menu, MENU_OPEN as u32, 0);
        // Without this the menu doesn't close when the user clicks elsewhere.
        _ = SetForegroundWindow(hwnd);
        let flags = TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY | TPM_BOTTOMALIGN;
        let chosen = TrackPopupMenu(menu, flags, x, y, None, hwnd, None).0 as usize;
        _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        _ = DestroyMenu(menu);
        match chosen {
            MENU_OPEN => send(ShellEvent::Show(Instant::now())),
            MENU_SETTINGS => send(ShellEvent::OpenSettings),
            MENU_RESCAN => send(ShellEvent::Rescan),
            MENU_AUTOSTART => send(ShellEvent::SetAutostart(!autostart)),
            MENU_QUIT => send(ShellEvent::Quit),
            _ => {}
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY if wparam.0 == HOTKEY_ID as usize => send(ShellEvent::Toggle(Instant::now())),
        WM_APP_SHOW => send(ShellEvent::Show(Instant::now())),
        WM_APP_QUIT => send(ShellEvent::Quit),
        WM_APP_TRAY => {
            // NOTIFYICON_VERSION_4: the event is in the low word, the anchor point in wparam.
            let event = (lparam.0 & 0xFFFF) as u32;
            let x = (wparam.0 & 0xFFFF) as i16 as i32;
            let y = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            match event {
                NIN_SELECT | NIN_KEYSELECT => send(ShellEvent::Show(Instant::now())),
                WM_CONTEXTMENU => show_menu(hwnd, x, y),
                _ => {}
            }
        }
        _ if Some(&msg) == TASKBAR_CREATED.get() => add_tray_icon(hwnd),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

fn copy_wide(dest: &mut [u16], text: &str) {
    let len = dest.len() - 1;
    for (slot, unit) in dest.iter_mut().zip(text.encode_utf16().take(len).chain([0])) {
        *slot = unit;
    }
}
