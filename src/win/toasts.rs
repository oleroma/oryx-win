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
pub fn register() {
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
