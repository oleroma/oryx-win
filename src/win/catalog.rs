//! Keeping the app list current: the scan thread, the Start menu watcher, and the caches that
//! let a fresh start search at once.

use super::{paths, scan};
use futures::channel::mpsc::UnboundedSender;
use oryx_win::apps::{AppEntry, Catalog, clean};
use oryx_win::icons::{self, IconPixels};
use oryx_win::latency::ms;
use oryx_win::system::SystemAction;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::Win32::System::Threading::{INFINITE, WaitForMultipleObjects};
use windows::core::HSTRING;

/// What a scan found, for the launcher.
pub enum ScanResult {
    Apps(Vec<AppEntry>),
    /// Icons for apps the cache didn't have yet.
    Icons(Vec<(String, IconPixels)>),
}

/// The last scan's apps and icons, read at start so search and icons work before any scan.
pub fn load_cached() -> (Option<Vec<AppEntry>>, HashMap<String, IconPixels>) {
    (Catalog::load(&paths::apps_cache()), icons::read(&paths::icons_cache()))
}

/// The Settings pages and tools that exist on this Windows build, then the shortcuts (Lock,
/// Play/Pause and the like) when they're on, as search entries.
pub fn settings_entries(shortcuts: bool) -> Vec<AppEntry> {
    let build = windows_build();
    let pages = oryx_win::settings::pages_for(build).map(|page| AppEntry {
        id: format!("setting:{}", page.name),
        name: page.name.to_string(),
        open: page.open.to_string(),
        exe: None,
    });
    let shortcuts = SystemAction::ALL.into_iter().filter(move |_| shortcuts).map(|action| AppEntry {
        id: format!("shortcut:{}", action.name()),
        name: action.label().to_string(),
        open: action.open(),
        exe: None,
    });
    pages.chain(shortcuts).collect()
}

/// The Windows build number, like 26100; 0 when unknown, which lists only pages every build has.
fn windows_build() -> u32 {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::w;
    let mut buf = [0u16; 32];
    let mut size = (buf.len() * 2) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as _),
            Some(&mut size),
        )
    };
    if result.is_err() {
        return 0;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).trim().parse().unwrap_or(0)
}

/// Asks the scan thread for a fresh scan.
#[derive(Clone)]
pub struct Scanner {
    requests: Sender<()>,
}

impl Scanner {
    /// Starts the scan thread and the Start menu watcher. The first scan runs a little after
    /// start, so it doesn't compete with the first show.
    pub fn start(results: UnboundedSender<ScanResult>) -> Scanner {
        let (requests, receiver) = channel();
        std::thread::Builder::new()
            .name("oryx-scan".into())
            .spawn(move || run(receiver, results))
            .expect("couldn't start the scan thread");
        let scanner = Scanner { requests };
        let watcher = scanner.clone();
        std::thread::Builder::new()
            .name("oryx-watch".into())
            .spawn(move || watch(watcher))
            .expect("couldn't start the Start menu watcher");
        scanner
    }

    pub fn rescan(&self) {
        let _ = self.requests.send(());
    }
}

fn run(requests: Receiver<()>, results: UnboundedSender<ScanResult>) {
    std::thread::sleep(Duration::from_secs(3));
    loop {
        if let Err(err) = scan_in_child(&results) {
            log::warn!("scan: the scan process failed: {err}");
        }
        // Wait for the next request; several queued up make one scan.
        if requests.recv().is_err() {
            return;
        }
        while requests.try_recv().is_ok() {}
    }
}

/// Runs a scan in a short-lived `--scan` process. Shell icon extraction loads shell extensions
/// and their caches into the process that asks, and they never leave; in a child process they
/// go away with it, which keeps resident Oryx small. The child writes the caches and names
/// what changed on its output.
fn scan_in_child(results: &UnboundedSender<ScanResult>) -> std::io::Result<()> {
    use std::io::{BufRead, BufReader};
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let started = Instant::now();
    let mut child = std::process::Command::new(std::env::current_exe()?)
        .arg("--scan")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    let mut new_icons = Vec::new();
    for line in BufReader::new(child.stdout.take().expect("piped")).lines() {
        let line = line?;
        if line == "apps" {
            match Catalog::load(&paths::apps_cache()) {
                Some(apps) => _ = results.unbounded_send(ScanResult::Apps(apps)),
                None => log::warn!("scan: the new app cache doesn't read back"),
            }
        } else if let Some(id) = line.strip_prefix("icon ") {
            new_icons.push(id.to_string());
        }
    }
    let status = child.wait()?;
    if !new_icons.is_empty() {
        let mut cached = icons::read(&paths::icons_cache());
        let icons = new_icons.into_iter().filter_map(|id| cached.remove(&id).map(|icon| (id, icon))).collect();
        let _ = results.unbounded_send(ScanResult::Icons(icons));
    }
    log::info!("scan: the scan process ended ({status}) after {}", ms(started.elapsed()));
    Ok(())
}

/// The `--scan` process: scans, writes the caches and prints what changed, then exits.
pub fn scan_process() {
    use std::io::Write;
    scan::init_com();
    let started = Instant::now();
    let apps = clean(scan::scan());
    log::info!("scan: {} apps in {}", apps.len(), ms(started.elapsed()));
    let mut out = std::io::stdout().lock();
    match Catalog::save(&apps, &paths::apps_cache()) {
        Ok(()) => _ = writeln!(out, "apps").and_then(|_| out.flush()),
        Err(err) => log::warn!("scan: couldn't save the app cache: {err}"),
    }
    for id in update_icons(&apps) {
        let _ = writeln!(out, "icon {id}");
    }
    let _ = out.flush();
}

/// Extracts icons for apps the cache lacks, then rewrites the cache with just the current apps.
/// Returns the ids of the new icons.
fn update_icons(apps: &[AppEntry]) -> Vec<String> {
    let started = Instant::now();
    let mut cached = icons::read(&paths::icons_cache());
    let before = cached.len();
    cached.retain(|id, _| apps.iter().any(|a| &a.id == id));
    let mut new = Vec::new();
    for app in apps.iter().filter(|a| !cached.contains_key(&a.id)) {
        match scan::icon(&app.open) {
            Some(icon) => new.push((app.id.clone(), icon)),
            None => log::info!("scan: no icon for {}", app.name),
        }
    }
    if new.is_empty() && cached.len() == before {
        return Vec::new();
    }
    log::info!("scan: {} new icons in {}", new.len(), ms(started.elapsed()));
    let ids = new.iter().map(|(id, _)| id.clone()).collect();
    cached.extend(new);
    if let Err(err) = icons::write(&paths::icons_cache(), &cached) {
        log::warn!("scan: couldn't save the icon cache: {err}");
        return Vec::new();
    }
    ids
}

/// Waits for files to come and go in the Start menu folders, then asks for a scan once they've
/// been quiet for a moment. Blocked in the kernel otherwise, so it costs nothing while idle.
fn watch(scanner: Scanner) {
    let handles: Vec<HANDLE> = scan::watched_dirs()
        .iter()
        .filter_map(|dir| unsafe {
            FindFirstChangeNotificationW(
                &HSTRING::from(dir.as_os_str()),
                true,
                FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME,
            )
            .ok()
        })
        .collect();
    if handles.is_empty() {
        log::warn!("watch: can't watch the Start menu folders");
        return;
    }
    loop {
        let signalled = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        let index = signalled.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
        let Some(&handle) = handles.get(index) else { return };
        unsafe { _ = FindNextChangeNotification(handle) };
        // Installers write several files; wait until they're done.
        loop {
            let more = unsafe { WaitForMultipleObjects(&handles, false, 2000) };
            let index = more.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
            match handles.get(index) {
                Some(&handle) => unsafe { _ = FindNextChangeNotification(handle) },
                None => break,
            }
        }
        log::info!("watch: the Start menu changed");
        scanner.rescan();
    }
}
