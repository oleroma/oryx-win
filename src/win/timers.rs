//! Timers from Timer items: each one waits on its own thread and ends with a notification and
//! a sound. Running ones show in the tray menu, where a click cancels them.

use super::shell;
use oryx_win::duration::clock_text;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};
use windows::core::{HSTRING, w};

struct Timer {
    id: u32,
    label: String,
    ends: Instant,
}

static TIMERS: Mutex<Vec<Timer>> = Mutex::new(Vec::new());
static NEXT_ID: AtomicU32 = AtomicU32::new(1);

/// Starts a timer of `seconds`, named `label` (may be empty).
pub fn start(seconds: u32, label: String) {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let ends = Instant::now() + Duration::from_secs(u64::from(seconds));
    TIMERS.lock().unwrap().push(Timer { id, label: label.clone(), ends });
    log::info!("timer {id}: {seconds} s {label}");
    std::thread::Builder::new()
        .name("oryx-timer".into())
        .spawn(move || {
            loop {
                let left = ends.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                std::thread::sleep(left.min(Duration::from_millis(500)));
                // Cancelled from the tray menu.
                if !TIMERS.lock().unwrap().iter().any(|t| t.id == id) {
                    return;
                }
            }
            TIMERS.lock().unwrap().retain(|t| t.id != id);
            let title = if label.is_empty() { "Timer done".to_string() } else { format!("{label}: time's up") };
            shell::notify_titled(&title, &format!("{} timer finished", clock_text(u64::from(seconds))), false);
            ring();
        })
        .expect("couldn't start a timer thread");
}

/// Running timers as (id, menu text), soonest first.
pub fn running() -> Vec<(u32, String)> {
    let mut timers: Vec<(Instant, u32, String)> = TIMERS
        .lock()
        .unwrap()
        .iter()
        .map(|t| {
            let left = clock_text(t.ends.saturating_duration_since(Instant::now()).as_secs());
            let name = if t.label.is_empty() { "Timer".to_string() } else { t.label.clone() };
            (t.ends, t.id, format!("{name}: {left} left (click to cancel)"))
        })
        .collect();
    timers.sort();
    timers.into_iter().map(|(_, id, text)| (id, text)).collect()
}

pub fn cancel(id: u32) {
    TIMERS.lock().unwrap().retain(|t| t.id != id);
    log::info!("timer {id}: cancelled");
}

/// The Windows alarm sound, or the notification sound when it's missing.
fn ring() {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let alarm = HSTRING::from(format!("{windir}\\Media\\Alarm01.wav"));
    unsafe {
        if !PlaySoundW(&alarm, None, SND_FILENAME | SND_ASYNC | SND_NODEFAULT).as_bool() {
            _ = PlaySoundW(w!("SystemNotification"), None, SND_ALIAS | SND_ASYNC);
        }
    }
}
