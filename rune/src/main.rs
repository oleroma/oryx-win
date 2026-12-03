//! Oryx (Rune): Oryx's launcher on Rune, beside the GPUI Oryx so the two can be compared.
//!
//! The same launcher as the GPUI Oryx's, on Oryx's own library: search, the deck, answers as
//! you type, Ask items, the page popup, the answer page and Settings, with the input's goo, its
//! tab to the chosen pill and its glow drawn by the graphics card inside Rune's frame. It opens
//! on its own hotkey (Ctrl+Alt+Space) and shares the GPUI Oryx's settings and caches; the tray,
//! the hotkey, remaps and toasts stay the GPUI Oryx's.
//!
//! `%LOCALAPPDATA%\Oryx (Rune)\oryx-rune.log` keeps the timings (how soon the launcher shows
//! after the hotkey, the first start) and which graphics chip draws.

#![cfg_attr(not(test), windows_subsystem = "windows")]
// Elsewhere only the tests run: the app's parts are there for them.
#![cfg_attr(not(windows), allow(dead_code))]

mod frame;
mod gfx;
mod goo;
mod gpu;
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

    use oryx_win::sys::catalog::{self, Scanner};
    use oryx_win::sys::{ai, kiwix, logger};
    use rune::{App, AppHandle, AppSpec, Tx, WindowOptions, WindowsWindowOptions};

    use crate::launcher::State;
    use crate::{gfx, goo, gpu, log};
    use oryx_win::sys::reveal;

    const HOTKEY: &str = "ctrl+alt+space";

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

    /// Oryx's teal dot for the tray (32 × 32).
    fn tray_icon() -> rune::TrayIcon {
        let n = 32u32;
        let mut px = vec![0u8; (n * n * 4) as usize];
        for y in 0..n {
            for x in 0..n {
                let (dx, dy) = (x as f32 + 0.5 - 16.0, y as f32 + 0.5 - 16.0);
                let a = (14.0 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
                let i = ((y * n + x) * 4) as usize;
                px[i..i + 4].copy_from_slice(&[40, 200, 190, (a * 255.0) as u8]);
            }
        }
        rune::TrayIcon::rgba(n, n, px)
    }

    fn tray(me: &AppHandle<State>) {
        let menu = vec![
            rune::TrayItem::action("open", "Open Oryx (Rune)"),
            rune::TrayItem::action("settings", "Settings"),
            rune::TrayItem::action("answers", "Answers"),
            rune::TrayItem::action("rescan", "Rescan apps"),
            rune::TrayItem::action("quit", "Quit Oryx (Rune)"),
        ];
        let handle = me.clone();
        let tray = rune::Tray::new(
            rune::TraySpec::new("oryx-rune", "Oryx (Rune)", tray_icon()).menu(menu),
            move |ev| match ev {
                rune::TrayEvent::Menu(id) => match id.as_str() {
                    "open" => handle.update(|s, tx| s.show(tx)),
                    "settings" => handle.update(|s, _| crate::settings::open(None, s.settings_icons())),
                    "answers" => handle.update(|_, _| crate::answers::open(None)),
                    "rescan" => rescan(),
                    "quit" => handle.quit(),
                    _ => {}
                },
                rune::TrayEvent::Activate { .. } => handle.update(|s, tx| s.show(tx)),
                _ => {}
            },
        );
        match tray {
            Ok(t) => me.update(move |s, _| s.tray = Some(t)),
            Err(e) => log::line(&format!("tray: failed: {e:?}")),
        }
    }

    pub fn run() {
        if std::env::args().any(|arg| arg == "--scan") {
            logger::init(&crate::log::dir());
            catalog::scan_process();
            return;
        }
        let chip = gpu::follow_windows();
        let started = Instant::now();
        logger::init(&crate::log::dir());
        crate::notes::start();
        let shared = goo::shared();
        log::line(&format!("Oryx (Rune) {} starting; {chip}", env!("ORYX_VERSION")));
        gfx::warm();
        rune::set_app_icon_resource(1);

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
            .global_shortcut(HOTKEY, |s, tx| s.toggle(tx))
            .on_focus(|s, focused, tx| {
                // The page takes the focus when clicked; the launcher stays while it's open.
                if !focused && s.page.is_none() {
                    s.hide(tx);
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
                    tray(&me);
                    // The scanner's findings, handed to the launcher as they come.
                    let scans_me = me.clone();
                    let Some(scans) = scans.lock().unwrap().take() else { return };
                    std::thread::spawn(move || {
                        for result in futures::executor::block_on_stream(scans) {
                            scans_me.update(move |s, tx| s.scanned(result, tx));
                        }
                    });
                    let config = crate::store::Store::load().config;
                    kiwix::resume_downloads(&config.sources());
                    ai::watch_games(ai::Setup::from(&config));
                    if config.ai_load() == "start" {
                        ai::preload(ai::Setup::from(&config));
                    }
                    log::line(&format!("ready in {:.0} ms", started.elapsed().as_secs_f64() * 1000.0));
                }
            });
        app.run();
    }
}

#[cfg(windows)]
pub use app::{open_path, rescan};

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
        let code = gfx::goo_shader();
        assert!(code.contains("fn look("), "the look is spliced in");
        let module = naga::front::wgsl::parse_str(&code).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&code)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .expect("the goo shader validates");
    }

    #[test]
    fn oryx_profile_fits_the_host() {
        let vals = engine::host::profile::values("oryx-win").expect("an oryx-win profile");
        assert_eq!(vals.len(), engine::host::Host::default().vals.len());
    }
}
