//! What the GPUI Oryx does through its shell window, done Oryx (Rune)'s own way: notes (a timer
//! that ended, a command's output, "Copied …") as Windows toasts, and the Windows share dialog.

use std::sync::atomic::{AtomicU64, Ordering};

use oryx_win::sys::shell;

/// Oryx (Rune)'s identity for its toasts, apart from the GPUI Oryx's.
const APP_ID: &str = "Oryx.Rune";

/// Gives the process its identity for toasts and sends the library's notes to them. First thing,
/// before any window opens.
pub fn start() {
    if let Err(err) = rune_notify::register(&rune_notify::Identity::new(APP_ID, "Oryx (Rune)")) {
        log::warn!("notes: no identity for toasts: {err}");
    }
    shell::set_notifier(toast);
}

fn toast(title: &str, text: &str, _warning: bool) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = format!("note-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    if !rune_notify::post(&rune_notify::Notification::new(id, title).body(text)) {
        log::warn!("notes: Windows didn't take the toast");
    }
}

/// Offers `text` to the Windows share dialog, on a thread of its own with a 1-pixel window in the
/// middle of the screen for the dialog to belong to (Windows shows it only for a visible window in
/// front). Falls back to copying when sharing isn't there.
pub fn share(text: String) {
    std::thread::spawn(move || {
        if let Err(err) = unsafe { show_share(&text) } {
            log::warn!("share: the share dialog failed: {err}");
            let copied = oryx_win::sys::handoff::copy(Default::default(), &text);
            shell::toast(if copied {
                "Sharing isn't available, so the text was copied."
            } else {
                "Couldn't share or copy the text"
            });
        }
    });
}

unsafe fn show_share(text: &str) -> windows::core::Result<()> {
    use windows::ApplicationModel::DataTransfer::{DataRequestedEventArgs, DataTransferManager};
    use windows::Foundation::TypedEventHandler;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows::Win32::UI::Shell::IDataTransferManagerInterop;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, GetSystemMetrics, KillTimer, LWA_ALPHA, MSG,
        SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SetForegroundWindow, SetLayeredWindowAttributes, SetTimer, ShowWindow,
        TranslateMessage, WM_TIMER, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };
    use windows::core::{HSTRING, w};
    unsafe {
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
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
        let shown = (|| -> windows::core::Result<()> {
            let interop = windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>()?;
            let manager: DataTransferManager = interop.GetForWindow(hwnd)?;
            let text = text.to_string();
            manager.DataRequested(&TypedEventHandler::<DataTransferManager, DataRequestedEventArgs>::new(
                move |_, args| {
                    if let Some(args) = args.as_ref() {
                        let data = args.Request()?.Data()?;
                        data.Properties()?.SetTitle(&HSTRING::from("Oryx"))?;
                        data.SetText(&HSTRING::from(text.as_str()))?;
                    }
                    Ok(())
                },
            ))?;
            interop.ShowShareUIForWindow(hwnd)
        })();
        if let Err(err) = shown {
            _ = DestroyWindow(hwnd);
            return Err(err);
        }
        log::info!("share: the share dialog is open");
        // The dialog lives on this thread's messages; its window goes after two minutes.
        let timer = SetTimer(Some(hwnd), 1, 120_000, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_TIMER && msg.hwnd == hwnd {
                break;
            }
            _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        _ = KillTimer(Some(hwnd), timer);
        _ = DestroyWindow(hwnd);
        Ok(())
    }
}
