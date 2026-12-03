//! Oryx (Rune): Oryx's launcher on Rune, growing beside the GPUI Oryx so the two can be compared.
//!
//! Step 1 (the test build): a launcher window on its own hotkey (Alt+Shift+Space) with the input
//! box's goo, run by the engine's host part with Oryx's profile and drawn by the engine's WGSL look
//! inside Rune's frame. It answers the questions that could stop the move to Rune:
//! - how soon the window shows after the hotkey, and how long the first start takes;
//! - whether the window is see-through outside the box;
//! - whether a WebView2 page (the page popup's) shows over Rune's window (Ctrl+W);
//! - which graphics chip draws it.
//!
//! The readout under the box shows each, and `%LOCALAPPDATA%\Oryx (Rune)\oryx-rune.log` keeps them.

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod gfx;
mod gpu;
mod log;
#[cfg(windows)]
mod web;
mod words;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use engine::host::{Host, Shape};
use rune::tok::{self, type_};
use rune::{
    Align, App, AppHandle, AppSpec, Color, Cx, DisplayTarget, El, Key, KeyEvent, OverlayPlacement, ScreenEdge,
    TextEdit, Tx, WindowOptions, WindowsWindowOptions, col, el, text, text_input,
};

/// The input box, as the GPUI Oryx's launcher opens: 680 × 56 DIPs, its ends as round as can be.
pub const BOX: (f32, f32, f32) = (340.0, 28.0, 28.0);
/// The effect slot's room round the box for the edge's glow, points each side.
pub const GLOW: f32 = 12.0;
/// The window: the box with its glow, the readout, and the page test below.
const WINDOW: (f32, f32) = (2.0 * (BOX.0 + GLOW) + 16.0, 560.0);
const HOTKEY: &str = "alt+shift+space";

/// The box's shape in a picture `w` × `h` points: in its middle.
pub fn box_shape(w: f32, h: f32) -> Shape {
    Shape { cx: w / 2.0, cy: h / 2.0, hx: BOX.0, hy: BOX.1, rc: BOX.2 }
}

/// The liquid, with what the readout counts.
pub struct Liquid {
    pub host: Host,
    pub frames: u64,
    pub steps: u64,
    /// Seconds spent moving the liquid on and readying its maps.
    pub busy: f64,
}

impl Liquid {
    pub fn stepped(&mut self, n: u64) {
        self.steps += n;
    }
}

/// What the window's state and the compositor share.
pub struct Shared {
    pub goo: Mutex<Liquid>,
    pub words: Mutex<String>,
    pub showing: AtomicBool,
    /// The graphics chip that draws, once the first frame has.
    pub gpu: Mutex<Option<String>>,
    /// When the compositor last drew a frame.
    pub drawn: Mutex<Option<Instant>>,
    pub started: Instant,
}

fn shared() -> Arc<Shared> {
    static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();
    SHARED
        .get_or_init(|| {
            let mut host = Host::default();
            // Oryx's own settings: the engine's oryx-win profile (Goo lab's Oryx tab).
            if let Some(vals) = engine::link::profile("oryx-win")
                && vals.len() == host.vals.len()
            {
                host.vals = vals;
            }
            Arc::new(Shared {
                goo: Mutex::new(Liquid { host, frames: 0, steps: 0, busy: 0.0 }),
                words: Mutex::new(String::new()),
                showing: AtomicBool::new(false),
                gpu: Mutex::new(None),
                drawn: Mutex::new(None),
                started: Instant::now(),
            })
        })
        .clone()
}

pub struct State {
    shared: Arc<Shared>,
    query: TextEdit,
    me: Option<AppHandle<State>>,
    #[cfg(windows)]
    tray: Option<rune::Tray>,
    #[cfg(windows)]
    page: Option<web::Page>,
    /// When the hotkey last showed the window, until its first frame is drawn; how long that took.
    opened: Option<Instant>,
    open_ms: Option<f64>,
    /// From the process starting to its first frame drawn.
    start_ms: Option<f64>,
    readout: String,
    page_note: String,
    last: (Instant, u64, u64, f64),
}

impl State {
    fn new(shared: Arc<Shared>) -> State {
        let mut query = TextEdit::new("");
        query.focused = true;
        State {
            shared,
            query,
            me: None,
            #[cfg(windows)]
            tray: None,
            #[cfg(windows)]
            page: None,
            opened: None,
            open_ms: None,
            start_ms: None,
            readout: String::new(),
            page_note: "Ctrl+W: page test".into(),
            last: (Instant::now(), 0, 0, 0.0),
        }
    }

    /// The hotkey: the window shows at the top of the screen, the liquid bursts as Oryx's does.
    fn open(&mut self) {
        let Some(me) = &self.me else { return };
        self.opened = Some(Instant::now());
        self.shared.showing.store(true, Ordering::Relaxed);
        self.shared.goo.lock().unwrap().host.burst();
        me.place(
            DisplayTarget::Primary,
            OverlayPlacement::Edge { edge: ScreenEdge::Top, margin: 160.0, align: Align::Center, inset: 0.0 },
        );
        me.show();
        me.focus();
    }

    fn close(&mut self, tx: &mut Tx) {
        #[cfg(windows)]
        {
            self.page = None;
        }
        self.shared.showing.store(false, Ordering::Relaxed);
        if let Some(me) = &self.me {
            me.hide();
        }
        let _ = tx;
    }

    /// The text changed: the caret pushes the liquid, out as a character comes, in as one goes.
    fn typed(&mut self) {
        let text = self.query.text.clone();
        let mut w = self.shared.words.lock().unwrap();
        let added = text.chars().count() >= w.chars().count();
        let x = words::caret(&text, BOX.0);
        self.shared.goo.lock().unwrap().host.typed((x, 0.0), added);
        *w = text;
    }

    #[cfg(windows)]
    fn toggle_page(&mut self) {
        if self.page.take().is_some() {
            self.page_note = "Page closed".into();
            return;
        }
        let rect = (24.0, 2.0 * (BOX.1 + GLOW) + 60.0, 2.0 * BOX.0, 380.0);
        match web::Page::open(rect, "https://en.wikipedia.org/wiki/Liquid") {
            Ok(p) => {
                self.page_note = "Page open (Ctrl+W closes it)".into();
                log::line("page: WebView2 child made over Rune's window");
                self.page = Some(p);
            }
            Err(e) => {
                self.page_note = format!("Page failed: {e}");
                log::line(&format!("page: failed: {e}"));
            }
        }
    }
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    let field = text_input(&s.query, rune::TextStyle { size: words::SIZE, ..type_::BODY }.lh(28.0))
        .key("query")
        .label("Search")
        .single_line()
        .w(2.0 * BOX.0 - 2.0 * words::PAD)
        .color(Color::WHITE.alpha(0.92))
        .placeholder("Type here (Oryx on Rune)", Color::WHITE.alpha(0.45))
        .on_edit(|s: &mut State| &mut s.query)
        .on_input_change(|s: &mut State, _| s.typed())
        .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            if ev.key == Key::Escape {
                s.close(tx);
                return true;
            }
            #[cfg(windows)]
            if ev.is_command('w') {
                s.toggle_page();
                return true;
            }
            false
        });
    let slot = el()
        .key("goo")
        .effect(gfx::SLOT)
        .size(2.0 * (BOX.0 + GLOW), 2.0 * (BOX.1 + GLOW))
        .child(field.absolute(GLOW + words::PAD, GLOW + BOX.1 - 14.0));
    let line = |s: String| text(s).font(type_::MONO_CAPTION).color(t.text_secondary);
    let readout = col()
        .key("readout")
        .padding(8.0)
        .gap(2.0)
        .radius(8.0)
        .fill(Color::BLACK.alpha(0.6))
        .child(line(s.readout.clone()))
        .child(line(s.page_note.clone()));
    col().w_full().h_full().padding(8.0).gap(8.0).child(slot).child(readout)
}

/// Twice a second: the readout and the log's timings.
fn poll(s: &mut State, _: f64, tx: &mut Tx) -> bool {
    tx.wake_after(Duration::from_millis(250));
    let drawn = *s.shared.drawn.lock().unwrap();
    if s.start_ms.is_none()
        && let Some(d) = drawn
    {
        let ms = d.duration_since(s.shared.started).as_secs_f64() * 1000.0;
        s.start_ms = Some(ms);
        log::line(&format!("start: first frame {ms:.0} ms after the process began"));
    }
    if let (Some(o), Some(d)) = (s.opened, drawn)
        && d > o
    {
        let ms = d.duration_since(o).as_secs_f64() * 1000.0;
        s.open_ms = Some(ms);
        s.opened = None;
        log::line(&format!("open: first frame {ms:.1} ms after the hotkey"));
    }
    let now = Instant::now();
    let secs = now.duration_since(s.last.0).as_secs_f64();
    if secs < 0.5 {
        return false;
    }
    let g = s.shared.goo.lock().unwrap();
    let (frames, steps, busy) = (g.frames - s.last.1, g.steps - s.last.2, g.busy - s.last.3);
    s.last = (now, g.frames, g.steps, g.busy);
    drop(g);
    let gpu = s.shared.gpu.lock().unwrap().clone().unwrap_or_else(|| "?".into());
    let per = if frames > 0 { busy * 1000.0 / frames as f64 } else { 0.0 };
    let ms = |v: Option<f64>| v.map_or("-".into(), |v| format!("{v:.0} ms"));
    s.readout = format!(
        "{:.0} fps · {:.0} steps/s · {per:.2} ms a frame (engine) · GPU {gpu}\nopen {} after the hotkey · start {}",
        frames as f64 / secs,
        steps as f64 / secs,
        ms(s.open_ms),
        ms(s.start_ms)
    );
    true
}

/// The tray icon: Oryx's teal dot, drawn here (32 × 32).
#[cfg(windows)]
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

fn main() {
    let chip = gpu::follow_windows();
    let shared = shared();
    log::line(&format!("Oryx (Rune) {} starting; {chip}", env!("ORYX_VERSION")));
    gfx::warm();
    #[cfg(windows)]
    rune::set_app_icon_resource(1);
    let mut spec = AppSpec::new("Oryx (Rune)", WINDOW, || unreachable!(), view);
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
    let app = app
        .init({
            let (shared, me) = (shared.clone(), me.clone());
            move || {
                let mut s = State::new(shared);
                s.me = Some(me);
                s
            }
        })
        .window_options(options)
        .windows_window(WindowsWindowOptions::default().tool_window(true))
        .keep_running()
        .global_shortcut(HOTKEY, |s, _| s.open())
        .on_focus(|s, focused, tx| {
            #[cfg(windows)]
            let page = s.page.is_some();
            #[cfg(not(windows))]
            let page = false;
            // The page takes focus when clicked; the launcher stays while it's open.
            if !focused && !page {
                s.close(tx);
            }
        })
        .on_window(|w| {
            #[cfg(windows)]
            web::keep_window(w);
            let _ = w;
        })
        .compositor(gfx::GooPaint::new(shared.clone()));
    #[cfg(windows)]
    let app = {
        let me = me.clone();
        app.on_ready(move |_| {
            let tray = rune::Tray::new(
                rune::TraySpec::new("oryx-rune", "Oryx (Rune)", tray_icon())
                    .menu(vec![rune::TrayItem::action("quit", "Quit Oryx (Rune)")]),
                {
                    let me = me.clone();
                    move |ev| match ev {
                        rune::TrayEvent::Menu(id) if id == "quit" => me.quit(),
                        rune::TrayEvent::Activate { .. } => me.update(|s, _| s.open()),
                        _ => {}
                    }
                },
            );
            match tray {
                Ok(t) => me.update(move |s, _| s.tray = Some(t)),
                Err(e) => log::line(&format!("tray: failed: {e:?}")),
            }
        })
    };
    app.run();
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
    fn the_box_sits_in_the_middle_of_its_picture() {
        let b = box_shape(704.0, 80.0);
        assert_eq!((b.cx, b.cy, b.hx, b.hy, b.rc), (352.0, 40.0, 340.0, 28.0, 28.0));
    }

    #[test]
    fn oryx_profile_fits_the_host() {
        let vals = engine::host::profile::values("oryx-win").expect("an oryx-win profile");
        assert_eq!(vals.len(), Host::default().vals.len());
    }
}
