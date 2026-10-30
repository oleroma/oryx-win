//! The Windows app: a tray app with a launcher window shown by a global hotkey.

mod autostart;
mod instance;
mod launcher;
mod logger;
mod paths;
mod reveal;
mod shell;

use futures::StreamExt;
use gpui::{App, Entity, QuitMode, WindowHandle};
use gpui_component::Root;
use instance::Start;
use launcher::Launcher;
use oryx_win::config::Config;
use shell::{Shell, ShellEvent};
use std::time::Instant;

pub fn run() {
    let started = Instant::now();
    let start = if std::env::args().any(|arg| arg == "--quit") {
        Start::Quit
    } else if std::env::args().any(|arg| arg == "--hidden") {
        Start::Hidden
    } else {
        Start::Show
    };
    let Some(_instance) = instance::acquire(start) else { return };
    logger::init(&paths::log_dir());
    log::info!("oryx {} starting", env!("CARGO_PKG_VERSION"));
    reveal::opt_out_of_power_throttling();

    let config_path = paths::config_file();
    let loaded = Config::load(&config_path);
    let config = loaded.config;
    if let Some(error) = &loaded.error {
        log::warn!(
            "config: {} is broken ({error}); using defaults, copy at {:?}",
            config_path.display(),
            loaded.broken_copy
        );
    }
    autostart::sync(config.autostart());

    let (events_tx, mut events) = futures::channel::mpsc::unbounded();
    let shell = Shell::start(events_tx, config.hotkey(), config.autostart());
    if loaded.error.is_some() {
        shell.notify("Oryx settings were broken", "Oryx started with defaults and kept a copy of the old file.", true);
    }

    gpui_platform::application().with_quit_mode(QuitMode::Explicit).run(move |cx: &mut App| {
        gpui_component::init(cx);
        let (window, launcher) = match Launcher::open(cx) {
            Ok(opened) => opened,
            Err(err) => {
                log::error!("couldn't create the launcher window: {err:#}");
                shell.remove_icon();
                cx.quit();
                return;
            }
        };
        log::info!("ready in {}", oryx_win::latency::ms(started.elapsed()));
        if start == Start::Show {
            with_launcher(cx, window, &launcher, |l, w, cx| l.show(Instant::now(), w, cx));
        }
        let mut app = AppState { config, config_path, shell };
        cx.spawn(async move |cx| {
            while let Some(event) = events.next().await {
                cx.update(|cx| app.handle(event, cx, window, &launcher));
            }
        })
        .detach();
    });
}

struct AppState {
    config: Config,
    config_path: std::path::PathBuf,
    shell: Shell,
}

impl AppState {
    fn handle(&mut self, event: ShellEvent, cx: &mut App, window: WindowHandle<Root>, launcher: &Entity<Launcher>) {
        match event {
            ShellEvent::Toggle(heard) => with_launcher(cx, window, launcher, |l, w, cx| l.toggle(heard, w, cx)),
            ShellEvent::Show(heard) => with_launcher(cx, window, launcher, |l, w, cx| l.show(heard, w, cx)),
            ShellEvent::OpenSettings => self.open_settings(),
            ShellEvent::SetAutostart(on) => {
                self.config.set_autostart(on);
                self.save();
                autostart::sync(on);
                self.shell.set_autostart_checked(on);
            }
            ShellEvent::HotkeyTaken(hotkey) => {
                self.shell.notify(
                    &format!("{hotkey} is taken"),
                    "Another app uses this hotkey (PowerToys Run often holds Alt+Space). Set another one under \"hotkey\" in the settings.",
                    true,
                );
                self.open_settings();
            }
            ShellEvent::Quit => {
                log::info!("quitting");
                self.shell.remove_icon();
                cx.quit();
            }
        }
    }

    /// Until the settings window exists, settings means the config file in the default editor.
    fn open_settings(&mut self) {
        if !self.config_path.exists() {
            self.save();
        }
        open_path(&self.config_path);
    }

    fn save(&self) {
        if let Err(err) = self.config.save(&self.config_path) {
            log::warn!("config: couldn't save {}: {err}", self.config_path.display());
        }
    }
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
fn open_path(path: &std::path::Path) {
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
