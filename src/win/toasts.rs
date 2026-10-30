//! Windows notifications for timers: one per running timer, with time left and a Cancel
//! button, then one when it ends. Oryx isn't packaged, so it registers its own app id under
//! HKCU at start; when that fails, timers fall back to the tray's balloon notifications.

use std::collections::HashMap;
use std::sync::Mutex;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{
    NotificationData, ToastActivatedEventArgs, ToastNotification, ToastNotificationManager, ToastNotifier,
};
use windows::core::{HSTRING, IInspectable, Interface};

const AUMID: &str = "Oleroma.Oryx";
const GROUP: &str = "timers";

/// Live timer notifications by timer id; kept so their Cancel button still reaches Oryx.
static LIVE: Mutex<Option<HashMap<u32, ToastNotification>>> = Mutex::new(None);

/// Registers Oryx's app id so Windows shows its notifications under "Oryx". Call once at start.
/// Windows only shows notifications from an unpackaged app whose Start menu shortcut carries
/// that id, so the shortcut gets it too (and is made when it's missing), on its own thread.
pub fn register() {
    std::thread::spawn(|| {
        super::scan::init_com();
        match stamp_shortcut() {
            Ok(path) => log::info!("notifications: app id set on {}", path.display()),
            Err(err) => log::warn!("notifications: couldn't set the app id on the Start menu shortcut: {err}"),
        }
    });
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    let key = HSTRING::from(format!("Software\\Classes\\AppUserModelId\\{AUMID}"));
    let name: Vec<u16> = "Oryx".encode_utf16().chain(Some(0)).collect();
    unsafe {
        let set = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &key,
            windows::core::w!("DisplayName"),
            REG_SZ.0,
            Some(name.as_ptr() as _),
            (name.len() * 2) as u32,
        );
        if set.is_err() {
            log::warn!("notifications: couldn't register the app id: {set:?}");
        }
        if let Err(err) = SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(AUMID)) {
            log::warn!("notifications: couldn't set the app id: {err}");
        }
    }
}

fn stamp_shortcut() -> windows::core::Result<std::path::PathBuf> {
    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantClear, PropVariantToStringAlloc};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemAlloc, CoTaskMemFree, IPersistFile, STGM_READWRITE,
    };
    use windows::Win32::System::Variant::VT_LPWSTR;
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    let appdata =
        std::env::var_os("APPDATA").ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
    let path = std::path::PathBuf::from(appdata).join("Microsoft\\Windows\\Start Menu\\Programs\\Oryx.lnk");
    let path_w = HSTRING::from(path.as_os_str());
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = link.cast()?;
        if path.exists() {
            file.Load(&path_w, STGM_READWRITE)?;
        } else {
            let exe =
                std::env::current_exe().map_err(|_| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
            link.SetPath(&HSTRING::from(exe.as_os_str()))?;
            link.SetDescription(windows::core::w!("Oryx launcher"))?;
        }
        let store: IPropertyStore = link.cast()?;
        if let Ok(value) = store.GetValue(&PKEY_AppUserModel_ID)
            && let Ok(text) = PropVariantToStringAlloc(&value)
        {
            let same = text.to_string().ok().as_deref() == Some(AUMID);
            CoTaskMemFree(Some(text.0 as _));
            if same {
                return Ok(path);
            }
        }
        // A VT_LPWSTR value; PropVariantClear frees the copied string.
        let wide: Vec<u16> = AUMID.encode_utf16().chain(Some(0)).collect();
        let copy = CoTaskMemAlloc(wide.len() * 2) as *mut u16;
        std::ptr::copy_nonoverlapping(wide.as_ptr(), copy, wide.len());
        let mut value = PROPVARIANT::default();
        (*value.Anonymous.Anonymous).vt = VT_LPWSTR;
        (*value.Anonymous.Anonymous).Anonymous.pwszVal = windows::core::PWSTR(copy);
        let set = store.SetValue(&PKEY_AppUserModel_ID, &value);
        _ = PropVariantClear(&mut value);
        set?;
        store.Commit()?;
        file.Save(&path_w, true)?;
    }
    Ok(path)
}

fn notifier() -> windows::core::Result<ToastNotifier> {
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn document(xml: &str) -> windows::core::Result<XmlDocument> {
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    Ok(doc)
}

/// Shows a running timer: its name, when it ends, a bar with time left and a Cancel button.
/// `on_cancel` runs when the button is pressed. False when notifications aren't available.
pub fn show_timer(id: u32, title: &str, ends_at: &str, left: &str, on_cancel: fn(u32)) -> bool {
    let result = (|| -> windows::core::Result<()> {
        let xml = format!(
            r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>Ends at {}</text><progress value="{{progress}}" valueStringOverride="{{left}}" status="Timer"/></binding></visual><actions><action content="Cancel" arguments="cancel" activationType="foreground"/></actions><audio silent="true"/></toast>"#,
            escape(title),
            escape(ends_at)
        );
        let toast = ToastNotification::CreateToastNotification(&document(&xml)?)?;
        toast.SetTag(&HSTRING::from(id.to_string()))?;
        toast.SetGroup(&HSTRING::from(GROUP))?;
        toast.SetData(&data(0.0, left, 0)?)?;
        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, args| {
            let pressed = args
                .as_ref()
                .and_then(|a| a.cast::<ToastActivatedEventArgs>().ok())
                .and_then(|a| a.Arguments().ok())
                .is_some_and(|a| a == "cancel");
            if pressed {
                on_cancel(id);
            }
            Ok(())
        }))?;
        notifier()?.Show(&toast)?;
        log::info!("notifications: timer {id} shown");
        LIVE.lock().unwrap().get_or_insert_with(HashMap::new).insert(id, toast);
        Ok(())
    })();
    if let Err(err) = &result {
        log::warn!("notifications: couldn't show timer {id}: {err}");
    }
    result.is_ok()
}

fn data(progress: f64, left: &str, sequence: u32) -> windows::core::Result<NotificationData> {
    let data = NotificationData::new()?;
    let values = data.Values()?;
    values.Insert(&HSTRING::from("progress"), &HSTRING::from(format!("{progress:.3}")))?;
    values.Insert(&HSTRING::from("left"), &HSTRING::from(format!("{left} left")))?;
    data.SetSequenceNumber(sequence)?;
    Ok(data)
}

/// Moves a running timer's bar; `progress` goes from 0 to 1.
pub fn update_timer(id: u32, progress: f64, left: &str, sequence: u32) {
    let result = (|| -> windows::core::Result<()> {
        notifier()?.UpdateWithTagAndGroup(
            &data(progress, left, sequence)?,
            &HSTRING::from(id.to_string()),
            &HSTRING::from(GROUP),
        )?;
        Ok(())
    })();
    if let Err(err) = result {
        log::debug!("notifications: couldn't update timer {id}: {err}");
    }
}

/// Takes a timer's notification away, when it ends or is cancelled.
pub fn remove_timer(id: u32) {
    if let Some(live) = LIVE.lock().unwrap().as_mut() {
        live.remove(&id);
    }
    let removed = ToastNotificationManager::History().and_then(|history| {
        history.RemoveGroupedTagWithId(&HSTRING::from(id.to_string()), &HSTRING::from(GROUP), &HSTRING::from(AUMID))
    });
    if let Err(err) = removed {
        log::debug!("notifications: couldn't remove timer {id}: {err}");
    }
}

/// A plain notification; false when notifications aren't available.
pub fn show(title: &str, text: &str) -> bool {
    let result = (|| -> windows::core::Result<()> {
        let xml = format!(
            r#"<toast scenario="reminder"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual><actions><action content="Dismiss" arguments="dismiss" activationType="system"/></actions><audio silent="true"/></toast>"#,
            escape(title),
            escape(text)
        );
        notifier()?.Show(&ToastNotification::CreateToastNotification(&document(&xml)?)?)
    })();
    if let Err(err) = &result {
        log::warn!("notifications: couldn't show \"{title}\": {err}");
    }
    result.is_ok()
}
