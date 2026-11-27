//! The page view in the answer popup: a WebView2 window inside the launcher, under its panel.
//! It shows a website item's search, or an article from the offline sources with its pictures,
//! with no address bar, tabs or buttons: only the page, to look at and scroll.
//!
//! What's clicked on a web page opens in the browser. On an offline article, links to other
//! articles open in place, and links out of the book open in the browser.
//!
//! Making, moving and closing a WebView2 window runs Windows' message loop or sends messages to
//! the launcher window, which GPUI can't take while it's in the middle of an update. So the
//! launcher only asks for these, and a hidden window of Oryx's own does them on a later turn of
//! the message loop, outside any update.

use super::paths;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::num::NonZeroIsize;
use std::rc::Rc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, HWND_MESSAGE, PostMessageW, RegisterClassW, WINDOW_EX_STYLE, WM_APP, WNDCLASSW,
    WS_OVERLAPPED,
};
use windows::core::w;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
use wry::{NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder, WebViewExtWindows};

/// What the page asks of the launcher.
pub enum PageEvent {
    /// Open this address in the browser.
    Open(String),
    /// Esc was pressed in the page.
    Close,
    /// The page view couldn't be made; the address goes to the browser instead.
    Failed(String),
}

/// Where the page sits in the launcher window, in DIPs from its top-left corner, and how round
/// its corners are.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Bounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub radius: f32,
}

impl Bounds {
    fn rect(self) -> Rect {
        Rect {
            position: LogicalPosition::new(self.x as f64, self.y as f64).into(),
            size: LogicalSize::new(self.width.max(1.0) as f64, self.height.max(1.0) as f64).into(),
        }
    }
}

/// What the launcher asks for, done later by the hidden window.
enum Ask {
    Show { parent: isize, url: String, local: bool, bounds: Bounds, send: Rc<dyn Fn(PageEvent)> },
    Place(Bounds),
    Close,
}

struct Shown {
    view: WebView,
    bounds: Bounds,
}

thread_local! {
    /// One WebView2 environment for every page Oryx shows, with its data in Oryx's own folder.
    static CONTEXT: RefCell<WebContext> = RefCell::new(WebContext::new(Some(paths::webview_dir())));
    static ASKS: RefCell<VecDeque<Ask>> = const { RefCell::new(VecDeque::new()) };
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
    static HOST: Cell<isize> = const { Cell::new(0) };
}

/// Shows `url` in a page view at `bounds` in the launcher window `parent`, replacing any page
/// shown. `local` pages (offline articles) keep their own links in place. `send` gets what the
/// page asks of the launcher.
pub fn show(parent: isize, url: &str, local: bool, bounds: Bounds, send: impl Fn(PageEvent) + 'static) {
    ask(Ask::Show { parent, url: url.to_string(), local, bounds, send: Rc::new(send) });
}

/// Moves the page when the launcher's layout changes.
pub fn place(bounds: Bounds) {
    ask(Ask::Place(bounds));
}

/// Closes the page, giving the keyboard back to the launcher.
pub fn close() {
    ask(Ask::Close);
}

fn ask(what: Ask) {
    ASKS.with(|asks| {
        let mut asks = asks.borrow_mut();
        // Only the latest place counts.
        if let Ask::Place(_) = what {
            asks.retain(|a| !matches!(a, Ask::Place(_)));
        }
        asks.push_back(what);
    });
    let host = host();
    if host != 0 {
        // SAFETY: posting to Oryx's own hidden window.
        unsafe {
            _ = PostMessageW(Some(HWND(host as _)), WM_APP, WPARAM(0), LPARAM(0));
        }
    }
}

/// The hidden window that does the work, made the first time.
fn host() -> isize {
    HOST.with(|host| {
        if host.get() == 0 {
            // SAFETY: registering and making a message-only window of Oryx's own.
            unsafe {
                let instance = GetModuleHandleW(None).unwrap_or_default();
                let class = WNDCLASSW {
                    lpfnWndProc: Some(host_proc),
                    hInstance: instance.into(),
                    lpszClassName: w!("OryxPageHost"),
                    ..Default::default()
                };
                RegisterClassW(&class);
                match CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("OryxPageHost"),
                    w!(""),
                    WS_OVERLAPPED,
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    Some(instance.into()),
                    None,
                ) {
                    Ok(hwnd) => host.set(hwnd.0 as isize),
                    Err(err) => log::error!("page: no host window: {err}"),
                }
            }
        }
        host.get()
    })
}

unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_APP {
        work();
        return LRESULT(0);
    }
    // SAFETY: the default handling of every other message.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Does what was asked, in order.
fn work() {
    while let Some(what) = ASKS.with(|asks| asks.borrow_mut().pop_front()) {
        match what {
            Ask::Show { parent, url, local, bounds, send } => {
                drop_shown();
                match make(parent, &url, local, bounds, send.clone()) {
                    Ok(view) => {
                        log::info!("page: showing {}", origin(&url));
                        round(&view, bounds);
                        SHOWN.with(|shown| *shown.borrow_mut() = Some(Shown { view, bounds }));
                    }
                    Err(err) => {
                        log::warn!("page: {err}");
                        send(PageEvent::Failed(url));
                    }
                }
            }
            Ask::Place(bounds) => SHOWN.with(|shown| {
                if let Some(shown) = shown.borrow_mut().as_mut()
                    && shown.bounds != bounds
                {
                    shown.bounds = bounds;
                    if let Err(err) = shown.view.set_bounds(bounds.rect()) {
                        log::warn!("page: couldn't move: {err}");
                    }
                    round(&shown.view, bounds);
                }
            }),
            Ask::Close => drop_shown(),
        }
    }
}

fn drop_shown() {
    if let Some(shown) = SHOWN.with(|shown| shown.borrow_mut().take()) {
        _ = shown.view.focus_parent();
        drop(shown);
    }
}

/// Clicks on links go to Oryx instead of navigating, and Esc closes the page. On an offline
/// article, links within the same book still navigate there.
const SCRIPT: &str = r#"
(function () {
  document.addEventListener('click', function (e) {
    if (e.button !== 0 || e.defaultPrevented) return;
    var a = e.target && e.target.closest ? e.target.closest('a[href]') : null;
    if (!a) return;
    var raw = a.getAttribute('href') || '';
    if (raw.charAt(0) === '#' || raw.indexOf('javascript:') === 0) return;
    if (window.__oryxStay && a.origin === location.origin) return;
    e.preventDefault();
    e.stopPropagation();
    window.ipc.postMessage('open ' + a.href);
  }, true);
  document.addEventListener('keydown', function (e) {
    if (e.key === 'Escape') { e.preventDefault(); window.ipc.postMessage('close'); }
  }, true);
})();
"#;

/// The launcher window, as the page view's parent.
struct Parent(isize);

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let hwnd = NonZeroIsize::new(self.0).ok_or(HandleError::Unavailable)?;
        let raw = RawWindowHandle::Win32(Win32WindowHandle::new(hwnd));
        // SAFETY: the launcher window lives as long as Oryx runs.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

fn make(parent: isize, url: &str, local: bool, bounds: Bounds, send: Rc<dyn Fn(PageEvent)>) -> Result<WebView, String> {
    let (ipc_send, nav_send, new_send) = (send.clone(), send.clone(), send);
    // Until the first page has loaded, its redirects go through; after that every move away
    // goes to the browser, unless it's a link within an offline book.
    let loaded = Rc::new(Cell::new(false));
    let (nav_loaded, load_loaded) = (loaded.clone(), loaded);
    let home = origin(url);
    let script = if local { format!("window.__oryxStay = true;\n{SCRIPT}") } else { SCRIPT.to_string() };
    CONTEXT.with(|context| {
        let mut context = context.borrow_mut();
        WebViewBuilder::new_with_web_context(&mut context)
            .with_url(url)
            .with_bounds(bounds.rect())
            .with_focused(false)
            .with_initialization_script(script)
            .with_ipc_handler(move |request| {
                let body = request.body();
                if body == "close" {
                    ipc_send(PageEvent::Close);
                } else if let Some(href) = body.strip_prefix("open ") {
                    ipc_send(PageEvent::Open(href.to_string()));
                }
            })
            .with_navigation_handler(move |to| {
                if !nav_loaded.get() || (local && origin(&to) == home) || to.starts_with("about:") {
                    return true;
                }
                nav_send(PageEvent::Open(to));
                false
            })
            .with_on_page_load_handler(move |event, _| {
                if let PageLoadEvent::Finished = event {
                    load_loaded.set(true);
                }
            })
            .with_new_window_req_handler(move |to, _| {
                new_send(PageEvent::Open(to));
                NewWindowResponse::Deny
            })
            .build_as_child(&Parent(parent))
            .map_err(|err| format!("Couldn't show the page: {err}"))
    })
}

/// Clips the page's window to round corners, like the panel around it. The launcher draws over
/// its child windows, so the panel can't cover the page's square corners itself.
fn round(view: &WebView, bounds: Bounds) {
    let hwnd = view.hwnd();
    // SAFETY: plain calls on the page's own window; the region then belongs to the window.
    unsafe {
        let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        let (w, h) = ((bounds.width * scale).round() as i32, (bounds.height * scale).round() as i32);
        let d = (2.0 * bounds.radius * scale).round() as i32;
        let region = CreateRoundRectRgn(0, 0, w + 1, h + 1, d, d);
        SetWindowRgn(hwnd, Some(region), true);
    }
}

/// The scheme, host and port of an address, to tell one site from another (and for the log,
/// without what was searched).
fn origin(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    format!("{}://{}", scheme.to_ascii_lowercase(), host.to_ascii_lowercase())
}
