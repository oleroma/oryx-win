//! Timers from Timer items: each one waits on its own thread and ends with a notification and
//! a sound. Running ones show in the tray menu, where a click cancels them.

use super::{paths, shell, toasts};
use crate::duration::clock_text;
use crate::timers::{Back, Kept};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};
use windows::core::{HSTRING, w};

struct Timer {
    id: u32,
    label: String,
    ends: Instant,
    /// How it's kept on disk, to go on after a restart.
    kept: Kept,
}

static TIMERS: Mutex<Vec<Timer>> = Mutex::new(Vec::new());
static NEXT_ID: AtomicU32 = AtomicU32::new(1);
/// Whether the running timers are kept on disk: only by the Oryx that goes on with them.
static KEPT: AtomicBool = AtomicBool::new(false);

fn file() -> std::path::PathBuf {
    paths::log_dir().with_file_name("timers.json")
}

/// Now, in seconds since 1970.
fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Changes the running timers, and keeps them on disk as they are then.
fn change(f: impl FnOnce(&mut Vec<Timer>)) {
    let mut timers = TIMERS.lock().unwrap();
    f(&mut timers);
    if !KEPT.load(Ordering::SeqCst) {
        return;
    }
    let kept: Vec<Kept> = timers.iter().map(|t| t.kept.clone()).collect();
    let temp = file().with_extension("json.tmp");
    let saved = std::fs::write(&temp, crate::timers::to_json(&kept)).and_then(|()| std::fs::rename(&temp, file()));
    if let Err(err) = saved {
        log::warn!("timers: couldn't save them: {err}");
    }
}

/// Goes on with the timers that ran when Oryx last closed, and says which ended meanwhile. Call
/// once at start.
pub fn restore() {
    let kept = crate::timers::parse(&std::fs::read_to_string(file()).unwrap_or_default());
    KEPT.store(true, Ordering::SeqCst);
    let mut over = Vec::new();
    for timer in kept {
        match timer.back(now()) {
            Back::Running(left) => run(timer, left),
            Back::Over => over.push(timer),
        }
    }
    if over.is_empty() {
        return;
    }
    change(|_| {});
    std::thread::spawn(move || {
        super::scan::init_com();
        for timer in over {
            let total = clock_text(u64::from(timer.seconds));
            tell_done(&timer.label, &format!("The {total} timer ended while Oryx was closed"));
        }
        ring();
    });
}

/// Starts a timer of `seconds`, named `label` (may be empty).
pub fn start(seconds: u32, label: String) {
    run(Kept { label, seconds, ends: now() + u64::from(seconds) }, seconds);
}

/// Says that a timer is over.
fn tell_done(label: &str, text: &str) {
    let title = if label.is_empty() { "Timer done".to_string() } else { format!("{label}: time's up") };
    if !toasts::show(&title, text) {
        shell::notify_titled(&title, text, false);
    }
}

/// Runs a timer with `left` seconds to go.
fn run(kept: Kept, left: u32) {
    let (seconds, label) = (kept.seconds, kept.label.clone());
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let ends = Instant::now() + Duration::from_secs(u64::from(left));
    change(|timers| timers.push(Timer { id, label: label.clone(), ends, kept }));
    log::info!("timer {id}: {seconds} s, label of {} characters", label.chars().count());
    let total = clock_text(u64::from(seconds));
    std::thread::Builder::new()
        .name("oryx-timer".into())
        .spawn(move || {
            super::scan::init_com();
            let name = if label.is_empty() { format!("{total} timer") } else { format!("{label} ({total})") };
            let shown = toasts::show_timer(id, &name, &local_time_after(left), &clock_text(u64::from(left)), cancel);
            if !shown {
                shell::toast(&format!("Timer for {total}: {label}"));
            }
            let mut sequence = 1;
            loop {
                let left = ends.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                std::thread::sleep(left.min(Duration::from_secs(1)));
                // Cancelled from the tray menu or the notification.
                if !TIMERS.lock().unwrap().iter().any(|t| t.id == id) {
                    toasts::remove_timer(id);
                    return;
                }
                if shown {
                    let left = ends.saturating_duration_since(Instant::now());
                    let done = 1.0 - left.as_secs_f64() / f64::from(seconds.max(1));
                    sequence += 1;
                    toasts::update_timer(id, done, &clock_text(left.as_secs()), sequence);
                }
            }
            change(|timers| timers.retain(|t| t.id != id));
            toasts::remove_timer(id);
            tell_done(&label, &format!("{total} timer finished"));
            ring();
        })
        .expect("couldn't start a timer thread");
}

/// The wall-clock time `seconds` from now, like "19:35".
fn local_time_after(seconds: u32) -> String {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime};
    unsafe {
        let now = windows::Win32::System::SystemInformation::GetSystemTime();
        let mut file = FILETIME::default();
        if SystemTimeToFileTime(&now, &mut file).is_err() {
            return String::new();
        }
        let ticks =
            ((u64::from(file.dwHighDateTime) << 32) | u64::from(file.dwLowDateTime)) + u64::from(seconds) * 10_000_000;
        let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
        let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        if FileTimeToSystemTime(&file, &mut utc).is_err()
            || SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err()
        {
            return String::new();
        }
        format!("{}:{:02}", local.wHour, local.wMinute)
    }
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
    change(|timers| timers.retain(|t| t.id != id));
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
