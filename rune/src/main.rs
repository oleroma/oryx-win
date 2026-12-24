//! Oryx (Rune): Oryx's launcher on Rune, beside the GPUI Oryx so the two can be compared.
//!
//! The same launcher as the GPUI Oryx's, on Oryx's own library: search, the deck, answers as
//! you type, Ask items, the page popup, the answer page and Settings, with the input's goo, its
//! tab to the chosen pill and its glow drawn by the graphics card inside Rune's frame. It opens
//! on its own hotkey (Ctrl+Alt+Space unless set) and shares the GPUI Oryx's settings and caches. It runs
//! the GPUI Oryx's shell under its own name (tray, hotkey, Esc in other apps, one instance, start
//! at login); key remaps and Space taps are its own only while the GPUI Oryx isn't running, so
//! they never fire twice.
//!
//! `%LOCALAPPDATA%\Oryx (Rune)\oryx-rune.log` keeps the timings (how soon the launcher shows
//! after the hotkey, the first start) and which graphics chip draws.

#![cfg_attr(not(test), windows_subsystem = "windows")]
// Elsewhere only the tests run: the app's parts are there for them.
#![cfg_attr(not(windows), allow(dead_code))]

mod card;
mod frame;
mod gfx;
mod goo;
mod gpu;
mod liquid;
mod log;
mod words;

#[cfg(windows)]
mod answers;
#[cfg(windows)]
mod chrome;
#[cfg(windows)]
mod file_icon;
#[cfg(windows)]
mod launcher;
#[cfg(windows)]
mod notes;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod store;
#[cfg(windows)]
mod view;
#[cfg(windows)]
mod window;

#[cfg(windows)]
mod app {
    use std::sync::OnceLock;
    use std::time::Instant;

    use oryx_win::config::{AiLoad, SpaceTaps, TrayDoubleClick};
    use oryx_win::hotkey::{Hotkey, HotkeyFor};
    use oryx_win::sys::catalog::{self, Scanner};
    use oryx_win::sys::instance::{self, Start};
    use oryx_win::sys::shell::{Shell, ShellEvent};
    use oryx_win::sys::{ai, autostart, engine_file, kiwix, logger, open_app, remapper};
    use rune::{App, AppHandle, AppSpec, Tx, WindowOptions, WindowsWindowOptions};

    use crate::launcher::State;
    use crate::{gfx, goo, gpu, log};
    use oryx_win::sys::reveal;

    static SCANNER: OnceLock<Scanner> = OnceLock::new();

    /// Opens a file or folder as Explorer would, off the UI thread.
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

    /// Looks for new apps now.
    pub fn rescan() {
        if let Some(scanner) = SCANNER.get() {
            scanner.rescan();
        }
    }

    /// Each frame: the layout caught up with what changed, then the launcher's own ticks. The view
    /// is built again only when something it shows changed; the goo moves on in the compositor.
    fn poll(s: &mut State, _: f64, tx: &mut Tx) -> bool {
        let was = s.geo.clone();
        s.lay_out();
        let moved = s.geo != was;
        s.poll(tx) | moved
    }

    /// Oryx (Rune) apart from the GPUI Oryx: its own shell window, lock and login entry.
    const IDENTITY: oryx_win::sys::Identity = oryx_win::sys::Identity {
        name: "Oryx (Rune)",
        shell_class: "OryxRune.Shell",
        instance: "Local\\OryxRune.Instance",
        run_value: "Oryx (Rune)",
    };

    fn hotkey(config: &oryx_win::config::Config) -> Hotkey {
        config.hotkey(HotkeyFor::Rune)
    }

    /// What the shell hears (the hotkey, the tray, Esc in other apps, a remap, a second start),
    /// done in the launcher, as the GPUI Oryx's event loop does.
    fn follow_shell(me: AppHandle<State>, shell: Shell, events: futures::channel::mpsc::UnboundedReceiver<ShellEvent>) {
        std::thread::spawn(move || {
            // Every press of the hotkey shows or hides the launcher at once, however quick: taps
            // toward the taps shortcut do too, and the last one opens settings.
            for event in futures::executor::block_on_stream(events) {
                match event {
                    ShellEvent::Toggle(_) => me.update(|s, tx| s.toggle(tx)),
                    ShellEvent::Show(_) => me.update(|s, tx| {
                        if !s.out || s.parked.is_some() {
                            s.show(tx);
                        }
                    }),
                    ShellEvent::Escape => me.update(|s, tx| s.dismiss(tx)),
                    ShellEvent::SpaceTaps => me.update(|s, tx| {
                        s.hide(tx);
                        if s.store.config.space_taps() == SpaceTaps::Settings {
                            crate::settings::open(None, s.settings_icons());
                        }
                    }),
                    ShellEvent::OpenSettings => me.update(|s, _| crate::settings::open(None, s.settings_icons())),
                    ShellEvent::TrayDoubleClick => me.update(|s, tx| {
                        match s.store.config.tray_double_click() {
                            TrayDoubleClick::Launcher => s.show(tx),
                            TrayDoubleClick::Settings => crate::settings::open(None, s.settings_icons()),
                        }
                    }),
                    ShellEvent::Rescan => rescan(),
                    ShellEvent::UnloadModels => {
                        ai::unload_now(ai::Setup::from(&crate::store::Store::load().config));
                    }
                    ShellEvent::StopServer => {
                        ai::stop_now(ai::Setup::from(&crate::store::Store::load().config), true);
                    }
                    ShellEvent::SetAutostart(on) => me.update(move |s, _| {
                        s.store.update(|config| config.set_autostart(on));
                        autostart::sync(on);
                        shell.set_autostart_checked(on);
                    }),
                    ShellEvent::HotkeyTaken(hotkey) => {
                        shell.notify(
                            &format!("{hotkey} is taken"),
                            "Another app uses Oryx (Rune)'s hotkey, so it opens from the tray for now.",
                            true,
                        );
                    }
                    ShellEvent::OpenApp(entry) => me.update(move |s, _| open_apps(s, &entry)),
                    // Oryx (Rune) is installed by the PC's builds, not by the updater, and its
                    // settings record no shortcuts.
                    ShellEvent::Update | ShellEvent::Recorded(_) => {}
                    ShellEvent::Quit => {
                        crate::log::line("quitting");
                        oryx_win::sys::answers::quit();
                        shell.remove_icon();
                        me.quit();
                    }
                }
            }
        });
    }

    /// A remap's apps, opened as the GPUI Oryx opens them.
    fn open_apps(s: &State, entry: &oryx_win::remap::RemapEntry) {
        for app in &entry.apps {
            let known = s.catalog.apps.iter().find(|a| &a.id == app).map(|a| (a.open.clone(), a.exe.clone()));
            let (target, exe) = match known {
                Some(found) => found,
                // A program added by its file.
                None if std::path::Path::new(app).exists() => {
                    (app.clone(), app.to_lowercase().ends_with(".exe").then(|| app.clone()))
                }
                None => {
                    ::log::warn!("remapper: no app {app} to open");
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

    /// Whether the GPUI Oryx runs now. The key remaps and Space taps are Oryx (Rune)'s only while
    /// it doesn't, so they never fire twice.
    pub fn gpui_runs() -> bool {
        use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
        let gpui = windows::core::HSTRING::from(oryx_win::sys::GPUI.shell_class);
        unsafe { FindWindowW(&gpui, None) }.is_ok()
    }

    /// What `follow_keys` follows: whether the remaps and taps are ours, the remaps, the taps
    /// needed and their gap, and the hotkey.
    type Keys = (bool, Vec<oryx_win::remap::RemapEntry>, u32, u32, Hotkey);

    /// Takes the remaps and Space taps up when the GPUI Oryx quits, and gives them back when it
    /// starts; follows changes to them and to the hotkey in the settings too. Looks every couple
    /// of seconds.
    fn follow_keys(shell: Shell) {
        remapper::start(Vec::new());
        std::thread::spawn(move || {
            let mut was: Option<Keys> = None;
            loop {
                let ours = !gpui_runs();
                let config = crate::store::Store::load().config;
                oryx_win::sys::shell::set_esc_anywhere(config.esc_anywhere());
                let taps = if config.space_taps() == SpaceTaps::Off { 0 } else { config.space_tap_count() };
                let now = (ours, config.active_remaps(), taps, config.space_tap_gap(), hotkey(&config));
                if was.as_ref() != Some(&now) {
                    let (ours, remaps, taps, gap, hotkey) = now.clone();
                    if was.as_ref().is_some_and(|was| was.4 != hotkey) {
                        crate::log::line(&format!("keys: the hotkey is now {hotkey}"));
                        shell.set_hotkey(hotkey);
                    }
                    if was.as_ref().is_none_or(|was| was.0 != ours) {
                        crate::log::line(if ours {
                            "keys: remaps and Space taps are Oryx (Rune)'s"
                        } else {
                            "keys: the GPUI Oryx runs, so it keeps the remaps and Space taps"
                        });
                    }
                    remapper::set(if ours { remaps } else { Vec::new() });
                    remapper::set_taps(if ours { taps } else { 0 }, gap, hotkey);
                    was = Some(now);
                }
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
        });
    }

    /// How this start was asked for: to quit the running one, hidden, or shown.
    fn start_kind() -> Start {
        if std::env::args().any(|arg| arg == "--quit") {
            Start::Quit
        } else if std::env::args().any(|arg| arg == "--hidden") {
            Start::Hidden
        } else {
            Start::Show
        }
    }

    /// Once the launcher is up: downloads stopped by the last restart go on, and the AI starts
    /// watching for games and, when asked to, loads its model.
    fn resume_background_work() {
        let mut store = crate::store::Store::load();
        let orphans = kiwix::orphans(&kiwix::sources_dir(&store.config), &store.config.sources());
        if !orphans.is_empty() {
            crate::log::line(&format!("kiwix: {} unfinished downloads back on the list", orphans.len()));
            store.update(|config| {
                let mut list = config.sources();
                list.extend(orphans);
                config.set_sources(&list);
            });
        }
        let config = store.config;
        kiwix::resume_downloads(&config.sources());
        oryx_win::sys::timers::restore();
        ai::watch_games(ai::Setup::from(&config));
        if config.ai_load() == AiLoad::Start {
            ai::preload(ai::Setup::quick(&config));
        }
    }

    pub fn run() {
        if std::env::args().any(|arg| arg == "--scan") {
            logger::init(&crate::log::dir());
            catalog::scan_process();
            return;
        }
        oryx_win::sys::set_identity(IDENTITY);
        let start = start_kind();
        // One Oryx (Rune) at a time: a second start shows the running one's launcher.
        let Some(_instance) = instance::acquire(start) else { return };
        let chip = gpu::follow_windows();
        let started = Instant::now();
        logger::init(&crate::log::dir());
        crate::notes::start();
        let shared = goo::shared();
        log::line(&format!("Oryx (Rune) {} starting; {chip}", env!("ORYX_VERSION")));
        // The engine as a file of its own (engine.dll next to Oryx), swapped in while Oryx runs.
        let follows = shared.clone();
        engine_file::start(move || follows.goo.lock().unwrap().follow());
        gfx::warm(shared.clone());
        rune::set_app_icon_resource(1);

        let store = crate::store::Store::load();
        if store.readable() {
            autostart::sync(store.config.autostart());
        }
        let config = store.config;
        let (events_tx, events) = futures::channel::mpsc::unbounded();
        if start == Start::Show {
            let _ = events_tx.unbounded_send(ShellEvent::Show(Instant::now()));
        }
        let shell = Shell::start(events_tx, hotkey(&config), config.autostart());
        let events = std::sync::Mutex::new(Some(events));
        follow_keys(shell);

        let (cached, icons) = catalog::load_cached();
        let (scans_tx, scans) = futures::channel::mpsc::unbounded();
        let scans = std::sync::Mutex::new(Some(scans));
        let _ = SCANNER.set(Scanner::start(scans_tx));

        let state = State::new(shared.clone(), cached, icons);
        let width = state.panel_width + 2.0 * reveal::margin();
        let mut spec = AppSpec::new("Oryx (Rune)", (width, 400.0), || unreachable!(), crate::view::view);
        spec.poll = Some(poll);
        let app = App::new(spec);
        let me = app.handle();
        let options = WindowOptions {
            visible: false,
            borderless: true,
            transparent: true,
            resizable: false,
            always_on_top: true,
            ..Default::default()
        };
        let state = std::sync::Mutex::new(Some(state));
        let app = app
            .init({
                let me = me.clone();
                move || {
                    let mut s = state.lock().unwrap().take().expect("one launcher");
                    s.set_me(me.clone());
                    s
                }
            })
            .window_options(options)
            .windows_window(WindowsWindowOptions::default().tool_window(true))
            .keep_running()
            .on_focus(|s, focused, tx| {
                if !focused {
                    s.focus_lost(tx);
                }
            })
            .on_window({
                let me = me.clone();
                move |w| {
                    let hwnd = w.with_raw_handle(|h| match h.as_raw() {
                        rune::raw_window_handle::RawWindowHandle::Win32(h) => h.hwnd.get(),
                        _ => 0,
                    });
                    let scale = w.scale().unwrap_or(1.0) as f32;
                    if let Ok(hwnd) = hwnd {
                        me.update(move |s, tx| s.window_made(hwnd, scale, tx));
                    }
                }
            })
            .compositor(gfx::GooPaint::new(shared.clone()))
            .on_ready({
                let me = me.clone();
                move |_| {
                    if let Some(events) = events.lock().unwrap().take() {
                        follow_shell(me.clone(), shell, events);
                    }
                    // The scanner's findings, handed to the launcher as they come.
                    let scans_me = me.clone();
                    let Some(scans) = scans.lock().unwrap().take() else { return };
                    std::thread::spawn(move || {
                        for result in futures::executor::block_on_stream(scans) {
                            scans_me.update(move |s, tx| s.scanned(result, tx));
                        }
                    });
                    resume_background_work();
                    log::line(&format!("ready in {:.0} ms", started.elapsed().as_secs_f64() * 1000.0));
                }
            });
        app.run();
    }
}

#[cfg(windows)]
pub use app::{gpui_runs, open_path, rescan};

fn main() {
    #[cfg(windows)]
    app::run();
    #[cfg(not(windows))]
    eprintln!("Oryx (Rune) runs on Windows; elsewhere only its tests run.");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_goo_shader_is_valid_wgsl() {
        let code = card::shader(&engine::link::tools::look());
        assert!(code.contains("fn look("), "the look is spliced in");
        let module = naga::front::wgsl::parse_str(&code).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&code)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .expect("the goo shader validates");
        let entries: Vec<&str> = module.entry_points.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(entries, ["vs", "fs_plate", "fs_goo"], "a box quad, then the plate and the goo");
    }

    #[test]
    fn oryx_profile_fits_the_host() {
        let vals = engine::host::profile::values("oryx-win").expect("an oryx-win profile");
        assert_eq!(vals.len(), engine::host::Host::default().vals.len());
    }
}
