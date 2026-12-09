//! The Windows app: a tray app with a launcher window shown by a global hotkey.

use oryx_win::hotkey::HotkeyFor;
use oryx_win::sys::ai;
mod answer_window;
use oryx_win::sys::answers;
mod assets;
use oryx_win::sys::audio;
use oryx_win::sys::autostart;
use oryx_win::sys::catalog;
use oryx_win::sys::command;
use oryx_win::sys::engine_file;
mod file_icon;
mod gpu_goo;
use oryx_win::sys::handoff;
use oryx_win::sys::hold;
use oryx_win::sys::instance;
use oryx_win::sys::kiwix;
use oryx_win::sys::launch;
mod launcher;
use oryx_win::sys::logger;
use oryx_win::sys::meaning;
use oryx_win::sys::open_app;
use oryx_win::sys::page;
use oryx_win::sys::paths;
use oryx_win::sys::power;
use oryx_win::sys::rates;
use oryx_win::sys::remapper;
use oryx_win::sys::reveal;
mod settings_window;
mod shape;
use oryx_win::sys::shell;
#[cfg(feature = "snapshot")]
mod snapshot;
mod store;
use oryx_win::sys::suggest;
use oryx_win::sys::timers;
use oryx_win::sys::toasts;
use oryx_win::sys::update;

use catalog::Scanner;
use futures::StreamExt;
use catalog::ScanResult;
use oryx_win::apps::AppEntry;
use oryx_win::config::{AiLoad, SpaceTaps, StayOpen, TrayDoubleClick};
use oryx_win::icons::IconPixels;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::{App, AsyncApp, Entity, QuitMode, WindowHandle};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HWND;
use gpui_component::Root;
use instance::Start;
use launcher::Launcher;
use oryx_win::config::{Config, Loaded};
use shell::{Shell, ShellEvent};
use std::time::{Duration, Instant};
use store::Store;

pub fn run() {
    let started = Instant::now();
    if run_other_mode() {
        return;
    }
    let start = start_kind();
    // A build started by an update waits for the Oryx it replaces to quit.
    update::wait_for_previous();
    let Some(_instance) = instance::acquire(start) else { return };
    logger::init(&paths::log_dir());
    log::info!("oryx {} starting", env!("ORYX_VERSION"));
    if start != Start::Quit && update::apply_at_start(start == Start::Show) {
        return;
    }
    reveal::opt_out_of_power_throttling();
    toasts::register();

    let config_path = paths::config_file();
    let loaded = load_config(&config_path);
    let config = loaded.config;
    autostart::sync(config.autostart());
    // Live tuning: the engine looks at tune.json about twice a second, so a change shows with no build.
    engine::tune::watch(&paths::tune_file());
    // The engine as a file of its own (engine.dll next to Oryx), swapped in while Oryx runs.
    engine_file::start();

    let (events_tx, events) = futures::channel::mpsc::unbounded();
    if start == Start::Show || std::env::args().any(|arg| arg == update::LAUNCHER_ARG) {
        let _ = events_tx.unbounded_send(ShellEvent::Show(Instant::now()));
    }
    let shell = Shell::start(events_tx, config.hotkey(HotkeyFor::Gpui), config.autostart());
    remapper::start(config.active_remaps());
    apply_taps(&config);
    if loaded.error.is_some() {
        shell.notify("Oryx settings were broken", "Oryx started with defaults and kept a copy of the old file.", true);
    }

    let (cached_apps, cached_icons) = catalog::load_cached();
    log::info!("cache: {} apps, {} icons", cached_apps.as_ref().map_or(0, Vec::len), cached_icons.len());
    let (scans_tx, scans) = futures::channel::mpsc::unbounded();
    let scanner = Scanner::start(scans_tx);
    let parts = Parts { started, config, config_path, shell, scanner, cached_apps, cached_icons, scans, events };

    gpui_platform::application()
        .with_assets(assets::Assets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| launch(parts, cx));
}

/// Runs `--scan` or `--snapshot` instead of the app; true when it did.
fn run_other_mode() -> bool {
    if std::env::args().any(|arg| arg == "--scan") {
        logger::init(&paths::log_dir());
        catalog::scan_process();
        return true;
    }
    #[cfg(feature = "snapshot")]
    if let Some(at) = std::env::args().position(|arg| arg == "--snapshot") {
        let dir = std::env::args().nth(at + 1).unwrap_or_else(|| "snapshots".into());
        snapshot::run(std::path::PathBuf::from(dir));
        return true;
    }
    false
}

/// How this start was asked for: to quit the running Oryx, to start hidden, or to show the launcher.
fn start_kind() -> Start {
    if std::env::args().any(|arg| arg == "--quit") {
        Start::Quit
    } else if std::env::args().any(|arg| arg == "--hidden") {
        Start::Hidden
    } else {
        Start::Show
    }
}

/// Loads the config, logging a broken file.
fn load_config(config_path: &Path) -> Loaded {
    let loaded = Config::load(config_path);
    if let Some(error) = &loaded.error {
        log::warn!(
            "config: {} is broken ({error}); using defaults, copy at {:?}",
            config_path.display(),
            loaded.broken_copy
        );
    }
    loaded
}

/// What `run` made before GPUI started, for `launch`.
struct Parts {
    started: Instant,
    config: Config,
    config_path: PathBuf,
    shell: Shell,
    scanner: Scanner,
    cached_apps: Option<Vec<AppEntry>>,
    cached_icons: HashMap<String, IconPixels>,
    scans: UnboundedReceiver<ScanResult>,
    events: UnboundedReceiver<ShellEvent>,
}

/// Opens the launcher once GPUI runs, and starts listening to scans and the shell's events.
fn launch(parts: Parts, cx: &mut App) {
    let Parts { started, config, config_path, shell, scanner, cached_apps, cached_icons, mut scans, events } = parts;
    gpui_component::init(cx);
    cx.set_global(Store::new(config, config_path));
    cx.set_global(shell);
    let (window, launcher) = match Launcher::open(cached_apps, cached_icons, cx) {
        Ok(opened) => opened,
        Err(err) => {
            log::error!("couldn't create the launcher window: {err:#}");
            shell.remove_icon();
            cx.quit();
            return;
        }
    };
    log::info!("ready in {}", oryx_win::latency::ms(started.elapsed()));
    let hwnd = launcher.read(cx).hwnd();
    let scans_launcher = launcher.clone();
    cx.spawn(async move |cx| {
        while let Some(result) = scans.next().await {
            cx.update(|cx| with_launcher(cx, window, &scans_launcher, |l, w, cx| l.scanned(result, w, cx)));
        }
    })
    .detach();
    let app = AppState { shell, scanner, last_scan: Instant::now() };
    update::start();
    resume_sources(cx);
    if std::env::args().any(|arg| arg == update::SETTINGS_ARG) {
        open_settings(cx);
    }
    ai::watch_games(ai::Setup::from(&Store::get(cx).config));
    if Store::get(cx).config.ai_load() == AiLoad::Start {
        ai::preload(ai::Setup::from(&Store::get(cx).config));
    }
    let mut listener = Listener { window, launcher, hwnd, app, last_toggle: None };
    cx.spawn(async move |cx| {
        let mut events = events;
        while let Some(event) = events.next().await {
            listener.heard(event, cx);
        }
    })
    .detach();
}

/// Downloads stopped by the last restart go on.
fn resume_sources(cx: &mut App) {
    let config = &Store::get(cx).config;
    let orphans = kiwix::orphans(&kiwix::sources_dir(config), &config.sources());
    if !orphans.is_empty() {
        log::info!("kiwix: {} unfinished downloads back on the list", orphans.len());
        Store::update_config(cx, |config| {
            let mut list = config.sources();
            list.extend(orphans);
            config.set_sources(&list);
        });
    }
    kiwix::resume_downloads(&Store::get(cx).config.sources());
}

/// Acts on the shell's events: the hotkey, the tray, updates and Esc.
struct Listener {
    window: WindowHandle<Root>,
    launcher: Entity<Launcher>,
    hwnd: HWND,
    app: AppState,
    /// The hotkey's last press: presses that follow within the taps' gap are taps
    /// toward the taps shortcut, so they don't hide the launcher again.
    last_toggle: Option<Instant>,
}

impl Listener {
    fn heard(&mut self, event: ShellEvent, cx: &mut AsyncApp) {
        if let ShellEvent::Toggle(heard) = event
            && self.is_tap(heard, cx)
        {
            return;
        }
        if let ShellEvent::Escape = event {
            self.with_launcher(cx, |l, w, cx| l.escape(w, cx));
            return;
        }
        if let ShellEvent::SpaceTaps = event {
            self.with_launcher(cx, |l, w, cx| l.hide(w, cx));
        }
        // Showing is done here, between GPUI updates: the Win32 calls make Windows send
        // GPUI's window messages synchronously, which must find GPUI's state free.
        let hwnd = self.hwnd;
        let shown = match event {
            ShellEvent::Toggle(_) if reveal::is_visible(hwnd) && reveal::is_foreground(hwnd) => {
                self.with_launcher(cx, |l, w, cx| l.hide(w, cx));
                return;
            }
            ShellEvent::Toggle(heard) | ShellEvent::Show(heard) => {
                let by = if matches!(event, ShellEvent::Toggle(_)) { "hotkey" } else { "tray or start" };
                let launcher = &self.launcher;
                let (height, at) = cx.update(|cx| {
                    let at = show_place(cx);
                    (launcher.read(cx).desired_height(), at)
                });
                let shown = reveal::begin_show(hwnd, height, at, heard, by);
                self.app.rescan_if_stale();
                shown
            }
            ShellEvent::Update => {
                self.update_if_free(cx);
                return;
            }
            event => {
                cx.update(|cx| self.app.handle(event, cx));
                return;
            }
        };
        self.with_launcher(cx, |l, w, cx| l.finish_show(shown, w, cx));
    }

    /// Whether this hotkey press is one of the taps toward the taps shortcut.
    fn is_tap(&mut self, heard: Instant, cx: &mut AsyncApp) -> bool {
        let (taps, gap) = cx.update(|cx| {
            let config = &Store::get(cx).config;
            (config.space_taps() == SpaceTaps::Settings, config.space_tap_gap())
        });
        let tapping =
            taps && self.last_toggle.is_some_and(|last| heard.duration_since(last).as_millis() <= u128::from(gap));
        self.last_toggle = Some(heard);
        tapping
    }

    /// Not while the launcher is open (asked again in a couple of seconds),
    /// unless it's kept open until Esc and left alone a while: then the new
    /// Oryx opens it again, as it does an open settings window.
    fn update_if_free(&mut self, cx: &mut AsyncApp) {
        let (settings, pinned) =
            cx.update(|cx| (settings_window::is_open(cx), Store::get(cx).config.stay_open() == StayOpen::Always));
        let visible = reveal::is_visible(self.hwnd);
        let idle = pinned && update::idle() >= update::IDLE_FOR && !reveal::main_button_down();
        if (!visible || idle) && update::apply(update::Reopen { settings, launcher: visible }) {
            cx.update(|cx| self.app.handle(ShellEvent::Quit, cx));
        }
    }

    fn with_launcher(
        &self,
        cx: &mut AsyncApp,
        f: impl FnOnce(&mut Launcher, &mut gpui::Window, &mut gpui::Context<Launcher>),
    ) {
        cx.update(|cx| with_launcher(cx, self.window, &self.launcher, f));
    }
}

/// Sets the launcher's gaps and stick-out from the config, and says where it shows.
fn show_place(cx: &App) -> reveal::Place {
    let config = &Store::get(cx).config;
    reveal::set_gaps(config);
    let stick_out = config.stay_open() == StayOpen::Always || config.open_button();
    reveal::set_stick_out(stick_out.then(|| config.esc_stick_out()));
    reveal::Place {
        on: config.show_on(),
        shift: config.side_shift(),
        drop: config.top_shift(),
        width: config.panel_width(),
        zone: config.push_zone() as f32 / 100.0,
    }
}

struct AppState {
    shell: Shell,
    scanner: Scanner,
    last_scan: Instant,
}

impl AppState {
    fn handle(&mut self, event: ShellEvent, cx: &mut App) {
        match event {
            // Handled by the event loop.
            ShellEvent::Toggle(_) | ShellEvent::Show(_) | ShellEvent::Update | ShellEvent::Escape => {}
            ShellEvent::OpenSettings => open_settings(cx),
            ShellEvent::SpaceTaps => {
                if Store::get(cx).config.space_taps() == SpaceTaps::Settings {
                    open_settings(cx);
                }
            }
            ShellEvent::TrayDoubleClick => match Store::get(cx).config.tray_double_click() {
                TrayDoubleClick::Launcher => shell::send(ShellEvent::Show(Instant::now())),
                TrayDoubleClick::Settings => open_settings(cx),
            },
            ShellEvent::Recorded(keys) => settings_window::recorded(keys, cx),
            ShellEvent::OpenApp(entry) => {
                for app in &entry.apps {
                    let known = Store::get(cx).app_targets.get(app).cloned();
                    let (target, exe) = match known {
                        Some(found) => found,
                        // A program added by its file.
                        None if std::path::Path::new(app).exists() => {
                            (app.clone(), app.to_lowercase().ends_with(".exe").then(|| app.clone()))
                        }
                        None => {
                            log::warn!("remapper: no app {app} to open");
                            continue;
                        }
                    };
                    open_app::open(open_app::Request {
                        target,
                        exe,
                        background: entry.background,
                        if_running: entry.if_running,
                        ask_restart: entry.ask_restart,
                    });
                }
            }
            ShellEvent::UnloadModels => ai::unload_now(ai::Setup::from(&Store::get(cx).config)),
            ShellEvent::StopServer => ai::stop_now(ai::Setup::from(&Store::get(cx).config), true),
            ShellEvent::Rescan => {
                self.last_scan = Instant::now();
                self.scanner.rescan();
            }
            ShellEvent::SetAutostart(on) => {
                Store::update_config(cx, |config| config.set_autostart(on));
                autostart::sync(on);
                self.shell.set_autostart_checked(on);
            }
            ShellEvent::HotkeyTaken(hotkey) => {
                self.shell.notify(
                    &format!("{hotkey} is taken"),
                    "Another app uses this hotkey (PowerToys Run often holds Alt+Space). Set another one under \"hotkey\" in the settings.",
                    true,
                );
                open_settings(cx);
            }
            ShellEvent::Quit => {
                log::info!("quitting");
                self.shell.remove_icon();
                cx.quit();
            }
        }
    }

    /// Store apps can come and go without touching the Start menu folders, so a show after a
    /// while also rescans, in the background.
    fn rescan_if_stale(&mut self) {
        if self.last_scan.elapsed() > Duration::from_secs(600) {
            self.last_scan = Instant::now();
            self.scanner.rescan();
        }
    }
}

/// Opens the settings window, or brings it to front.
pub fn open_settings(cx: &mut App) {
    settings_window::open(None, cx);
}

fn with_launcher(
    cx: &mut App,
    window: WindowHandle<Root>,
    launcher: &Entity<Launcher>,
    f: impl FnOnce(&mut Launcher, &mut gpui::Window, &mut gpui::Context<Launcher>),
) {
    let launcher = launcher.clone();
    if let Err(err) = window.update(cx, |_, window, cx| launcher.update(cx, |l, cx| f(l, window, cx))) {
        log::warn!("launcher window is gone: {err}");
    }
}

/// Opens a file with its default app, without blocking the UI thread.
pub fn open_path(path: &std::path::Path) {
    let path = path.to_owned();
    std::thread::spawn(move || {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::HSTRING;
        unsafe {
            ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(path.as_os_str()), None, None, SW_SHOWNORMAL)
        };
    });
}

/// Turns the shortcut of rapid Space taps on, off or to new counts, as the config says.
pub fn apply_taps(config: &oryx_win::config::Config) {
    let needed = if config.space_taps() == SpaceTaps::Off { 0 } else { config.space_tap_count() };
    remapper::set_taps(needed, config.space_tap_gap(), config.hotkey(HotkeyFor::Gpui));
}
