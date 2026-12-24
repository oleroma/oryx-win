//! The shell thread: a hidden window that owns the global hotkey, the tray icon and its menu, and
//! hears from a second Oryx instance. It only forwards events; the GPUI thread acts on them.

use futures::channel::mpsc::UnboundedSender;
use crate::hotkey::Hotkey;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, UnregisterHotKey,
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
    /// Space was tapped quickly the set number of times.
    SpaceTaps,
    /// The hotkey: show the launcher, or hide it when it's in front. Carries when it was heard.
    Toggle(Instant),
    /// Tray click, tray "Open", or a second instance started by the user.
    Show(Instant),
    OpenSettings,
    /// The tray icon was double-clicked: open what the settings say.
    TrayDoubleClick,
    Rescan,
    /// Tray "Unload AI models": frees the memory the models hold.
    UnloadModels,
    /// Tray "Stop AI server": closes llama-server, freeing the GPUs.
    StopServer,
    SetAutostart(bool),
    /// The hotkey couldn't be registered: another app holds it.
    HotkeyTaken(Hotkey),
    /// A new build waits next to the exe (from the update thread).
    Update,
    /// Esc pressed in another app while the launcher shows: Oryx took it, to close the popup
    /// or the launcher.
    Escape,
    /// A shortcut pressed for the settings page; None when recording was cancelled or timed out.
    Recorded(Option<Hotkey>),
    /// A remap's shortcut was pressed: open its app.
    OpenApp(crate::remap::RemapEntry),
    Quit,
}

/// The shell window's class: the GPUI Oryx's `OryxWin.Shell`, or this Oryx's own.
pub fn class_name() -> windows::core::HSTRING {
    windows::core::HSTRING::from(super::identity().shell_class)
}
/// Sent by a second instance: show the launcher.
pub const WM_APP_SHOW: u32 = WM_APP + 1;
/// Sent by `oryx-win --quit`.
pub const WM_APP_QUIT: u32 = WM_APP + 2;
const WM_APP_TRAY: u32 = WM_APP + 3;
/// Opens the Windows share dialog for the text in `SHARE_TEXT`; sharing must run on a thread
/// with a window and a message loop, which this one has.
const WM_APP_SHARE: u32 = WM_APP + 4;
/// Registers the hotkey in `NEW_HOTKEY` in place of the current one.
const WM_APP_HOTKEY: u32 = WM_APP + 5;
/// The launcher showed or hid: Esc is taken or let go.
const WM_APP_LAUNCHER: u32 = WM_APP + 6;
const ESC_ID: i32 = 2;
/// Checks which window is in front while the launcher shows.
const ESC_TIMER: usize = 3;
static LAUNCHER_SHOWN: AtomicBool = AtomicBool::new(false);
static ESC_TAKEN: AtomicBool = AtomicBool::new(false);
/// Whether Esc pressed in other apps is Oryx's while the launcher shows (Settings: "Catch Esc in
/// other apps"); followed as it changes, also while the launcher shows.
static ESC_ANYWHERE: AtomicBool = AtomicBool::new(true);
/// Whether Esc would close anything in the launcher now; if not, the app in front keeps it.
static ESC_ACTS: AtomicBool = AtomicBool::new(true);
static NEW_HOTKEY: std::sync::Mutex<Option<Hotkey>> = std::sync::Mutex::new(None);
/// When the tray icon was last double-clicked; the click that ends a double-click doesn't also
/// count as a click.
static TRAY_DOUBLE: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
const HOTKEY_ID: i32 = 1;
const TRAY_ID: u32 = 1;

const MENU_OPEN: usize = 1;
const MENU_SETTINGS: usize = 2;
const MENU_RESCAN: usize = 3;
const MENU_AUTOSTART: usize = 4;
const MENU_QUIT: usize = 5;
const MENU_UNLOAD: usize = 6;
const MENU_STOP_AI: usize = 7;
/// Running timers take the ids from here up.
const MENU_TIMERS: usize = 100;

struct Shared {
    events: UnboundedSender<ShellEvent>,
    autostart: AtomicBool,
}

static SHARED: OnceLock<Shared> = OnceLock::new();
static WINDOW: OnceLock<isize> = OnceLock::new();
static SHARE_TEXT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

/// Tells the shell the launcher showed or hid, and whether Esc pressed in other apps meanwhile
/// is Oryx's (Settings → Look): taken only while the launcher shows and another app is in
/// front, and let go as soon as it hides.
pub fn launcher_shown(shown: bool) {
    LAUNCHER_SHOWN.store(shown, Ordering::Relaxed);
    if let Some(&hwnd) = WINDOW.get() {
        unsafe { _ = PostMessageW(Some(HWND(hwnd as _)), WM_APP_LAUNCHER, WPARAM(0), LPARAM(0)) };
    }
}

/// Says whether Esc pressed in other apps is Oryx's while the launcher shows; taken up within a
/// moment, even while it shows.
pub fn set_esc_anywhere(on: bool) {
    ESC_ANYWHERE.store(on, Ordering::Relaxed);
}

/// Says whether Esc would close anything in the launcher now; taken up as `set_esc_anywhere` is.
pub fn set_esc_acts(acts: bool) {
    ESC_ACTS.store(acts, Ordering::Relaxed);
}

/// Takes Esc while the launcher shows behind another app's window, and lets it go otherwise.
fn follow_esc(hwnd: HWND) {
    let shown = LAUNCHER_SHOWN.load(Ordering::Relaxed);
    let ours = ESC_ANYWHERE.load(Ordering::Relaxed) && ESC_ACTS.load(Ordering::Relaxed);
    let want = shown && ours && !front_is_ours();
    if want != ESC_TAKEN.load(Ordering::Relaxed) {
        if want {
            match unsafe { RegisterHotKey(Some(hwnd), ESC_ID, MOD_NOREPEAT, 0x1B) } {
                Ok(()) => {
                    ESC_TAKEN.store(true, Ordering::Relaxed);
                    log::info!("esc: taken from other apps while the launcher shows");
                }
                Err(err) => log::warn!("esc: couldn't take it: {err}"),
            }
        } else {
            unsafe { _ = UnregisterHotKey(Some(hwnd), ESC_ID) };
            ESC_TAKEN.store(false, Ordering::Relaxed);
        }
    }
    unsafe {
        if shown {
            _ = SetTimer(Some(hwnd), ESC_TIMER, 150, None);
        } else {
            _ = KillTimer(Some(hwnd), ESC_TIMER);
        }
    }
}

/// Whether the window in front is one of Oryx's own, which hear Esc themselves.
fn front_is_ours() -> bool {
    let front = unsafe { GetForegroundWindow() };
    if front.0.is_null() {
        return false;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
    pid == std::process::id()
}

/// Sends an event to the app as if the tray had, from any thread.
pub fn send(event: ShellEvent) {
    if let Some(shared) = SHARED.get() {
        let _ = shared.events.unbounded_send(event);
    }
}

/// A Windows notification from any thread, for results that arrive after the launcher hid.
pub fn toast(text: &str) {
    notify_titled(super::identity().name, text, false);
}

pub fn notify_titled(title: &str, text: &str, warning: bool) {
    if let Some(&hwnd) = WINDOW.get() {
        Shell { hwnd }.notify(title, text, warning);
    } else if let Some(notify) = NOTIFIER.get() {
        notify(title, text, warning);
    }
}

/// Where notes go in an app with no shell window of its own (Oryx (Rune) shows them as toasts).
static NOTIFIER: OnceLock<fn(&str, &str, bool)> = OnceLock::new();

/// Sends notes to `notify` when there's no shell window.
pub fn set_notifier(notify: fn(&str, &str, bool)) {
    let _ = NOTIFIER.set(notify);
}

/// Offers `text` to the Windows share dialog. Falls back to copying when sharing isn't there.
pub fn share(text: String) {
    *SHARE_TEXT.lock().unwrap() = Some(text);
    if let Some(&hwnd) = WINDOW.get() {
        unsafe { _ = PostMessageW(Some(HWND(hwnd as _)), WM_APP_SHARE, WPARAM(0), LPARAM(0)) };
    }
}

/// The window the share dialog belongs to. Windows only shows the dialog for a visible window
/// that is in front, and the shell window never is, so each share gets a 1-pixel, see-through
/// window in the middle of the screen; it closes on the next share or after two minutes.
static SHARE_WINDOW: std::sync::Mutex<isize> = std::sync::Mutex::new(0);
const SHARE_TIMER: usize = 2;

fn show_share(shell: HWND) {
    use windows::ApplicationModel::DataTransfer::{DataRequestedEventArgs, DataTransferManager};
    use windows::Foundation::TypedEventHandler;
    use windows::Win32::UI::Shell::IDataTransferManagerInterop;
    use windows::core::HSTRING;
    close_share_window();
    let result = (|| -> windows::core::Result<()> {
        let hwnd = unsafe {
            let (x, y) = (GetSystemMetrics(SM_CXSCREEN) / 2, GetSystemMetrics(SM_CYSCREEN) / 2);
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST,
                w!("STATIC"),
                w!("Oryx share"),
                WS_POPUP,
                x,
                y,
                1,
                1,
                None,
                None,
                None,
                None,
            )?;
            _ = SetLayeredWindowAttributes(hwnd, Default::default(), 1, LWA_ALPHA);
            _ = ShowWindow(hwnd, SW_SHOW);
            _ = SetForegroundWindow(hwnd);
            hwnd
        };
        *SHARE_WINDOW.lock().unwrap() = hwnd.0 as isize;
        unsafe { _ = SetTimer(Some(shell), SHARE_TIMER, 120_000, None) };
        let interop = windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>()?;
        let manager: DataTransferManager = unsafe { interop.GetForWindow(hwnd)? };
        manager.DataRequested(&TypedEventHandler::<DataTransferManager, DataRequestedEventArgs>::new(|_, args| {
            let text = SHARE_TEXT.lock().unwrap().clone().unwrap_or_default();
            if let Some(args) = args.as_ref() {
                let data = args.Request()?.Data()?;
                data.Properties()?.SetTitle(&HSTRING::from("Oryx"))?;
                data.SetText(&HSTRING::from(text))?;
            }
            Ok(())
        }))?;
        unsafe { interop.ShowShareUIForWindow(hwnd) }?;
        log::info!("share: the share dialog is open");
        Ok(())
    })();
    if let Err(err) = result {
        log::warn!("share: the share dialog failed: {err}");
        close_share_window();
        let text = SHARE_TEXT.lock().unwrap().clone().unwrap_or_default();
        let copied = super::handoff::copy(shell, &text);
        toast(if copied {
            "Sharing isn't available, so the text was copied."
        } else {
            "Couldn't share or copy the text"
        });
    }
}

fn close_share_window() {
    let mut window = SHARE_WINDOW.lock().unwrap();
    if *window != 0 {
        unsafe { _ = DestroyWindow(HWND(*window as _)) };
        *window = 0;
    }
}

/// The shell window, for calls from the GPUI thread.
#[derive(Clone, Copy)]
pub struct Shell {
    hwnd: isize,
}

#[cfg(feature = "app")]
impl gpui::Global for Shell {}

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

    /// Swaps the launcher hotkey; a taken one is reported as at start.
    pub fn set_hotkey(self, hotkey: Hotkey) {
        *NEW_HOTKEY.lock().unwrap() = Some(hotkey);
        unsafe { _ = PostMessageW(Some(self.hwnd()), WM_APP_HOTKEY, WPARAM(0), LPARAM(0)) };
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
    // The share dialog is a WinRT object, so this thread needs COM.
    super::scan::init_com();
    let class_name = class_name();
    let title = windows::core::HSTRING::from(super::identity().name);
    let hwnd = unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&class);
        let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        // A hidden top-level window rather than a message-only one: only these hear the
        // TaskbarCreated broadcast, which says to re-add the tray icon after Explorer restarts.
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            &class_name,
            &title,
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
    copy_wide(&mut data.szTip, super::identity().name);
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
        _ = AppendMenuW(menu, MF_STRING, MENU_UNLOAD, w!("Unload AI models"));
        _ = AppendMenuW(menu, MF_STRING, MENU_STOP_AI, w!("Stop AI server"));
        _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let timers = super::timers::running();
        for (i, (_, text)) in timers.iter().enumerate() {
            _ = AppendMenuW(menu, MF_STRING, MENU_TIMERS + i, &windows::core::HSTRING::from(text.as_str()));
        }
        if !timers.is_empty() {
            _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        }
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
            MENU_UNLOAD => send(ShellEvent::UnloadModels),
            MENU_STOP_AI => send(ShellEvent::StopServer),
            MENU_AUTOSTART => send(ShellEvent::SetAutostart(!autostart)),
            MENU_QUIT => send(ShellEvent::Quit),
            n if n >= MENU_TIMERS => {
                if let Some((id, _)) = timers.get(n - MENU_TIMERS) {
                    super::timers::cancel(*id);
                }
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY if wparam.0 == HOTKEY_ID as usize => send(ShellEvent::Toggle(Instant::now())),
        WM_HOTKEY if wparam.0 == ESC_ID as usize => send(ShellEvent::Escape),
        WM_APP_LAUNCHER => follow_esc(hwnd),
        WM_TIMER if wparam.0 == ESC_TIMER => follow_esc(hwnd),
        WM_APP_SHOW => send(ShellEvent::Show(Instant::now())),
        WM_APP_QUIT => send(ShellEvent::Quit),
        WM_APP_SHARE => show_share(hwnd),
        WM_APP_HOTKEY => {
            if let Some(hotkey) = NEW_HOTKEY.lock().unwrap().take() {
                unsafe { _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID) };
                register_hotkey(hwnd, hotkey);
            }
        }
        WM_TIMER if wparam.0 == SHARE_TIMER => {
            unsafe { _ = KillTimer(Some(hwnd), SHARE_TIMER) };
            close_share_window();
        }
        WM_APP_TRAY => {
            // NOTIFYICON_VERSION_4: the event is in the low word, the anchor point in wparam.
            let event = (lparam.0 & 0xFFFF) as u32;
            let x = (wparam.0 & 0xFFFF) as i16 as i32;
            let y = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            match event {
                NIN_SELECT | NIN_KEYSELECT => {
                    let after_double = TRAY_DOUBLE.lock().unwrap().is_some_and(|at| at.elapsed().as_millis() < 700);
                    if !after_double {
                        send(ShellEvent::Show(Instant::now()));
                    }
                }
                WM_LBUTTONDBLCLK => {
                    *TRAY_DOUBLE.lock().unwrap() = Some(Instant::now());
                    send(ShellEvent::TrayDoubleClick);
                }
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
