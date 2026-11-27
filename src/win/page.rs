//! The page view in the answer popup: a WebView2 window inside the launcher, under its panel.
//! It shows a website item's search, or an article from the offline sources with its pictures,
//! with no address bar, tabs or buttons: only the page, to look at and scroll.
//!
//! What's clicked on a web page opens in the browser. On an offline article, links to other
//! articles open in place, and links out of the book open in the browser.

use super::paths;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder, WebViewExtWindows};

/// What the page asks of the launcher.
pub enum PageEvent {
    /// Open this address in the browser.
    Open(String),
    /// Esc was pressed in the page.
    Close,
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

pub struct Page {
    pub url: String,
    view: WebView,
    bounds: Cell<Bounds>,
}

thread_local! {
    /// One WebView2 environment for every page Oryx shows, with its data in Oryx's own folder.
    static CONTEXT: RefCell<WebContext> = RefCell::new(WebContext::new(Some(paths::webview_dir())));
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

impl Page {
    /// Shows `url` in a page view at `bounds` in the launcher window. `local` pages (offline
    /// articles) keep their own links in place. `send` gets what the page asks of the launcher,
    /// on the UI thread.
    pub fn open(
        window: &impl wry::raw_window_handle::HasWindowHandle,
        url: &str,
        local: bool,
        bounds: Bounds,
        send: impl Fn(PageEvent) + 'static,
    ) -> Result<Page, String> {
        let send = Rc::new(send);
        let (ipc_send, nav_send, new_send) = (send.clone(), send.clone(), send);
        // Until the first page has loaded, its redirects go through; after that every move
        // away goes to the browser, unless it's a link within an offline book.
        let loaded = Rc::new(Cell::new(false));
        let (nav_loaded, load_loaded) = (loaded.clone(), loaded);
        let home = origin(url);
        let script = if local { format!("window.__oryxStay = true;\n{SCRIPT}") } else { SCRIPT.to_string() };
        let view = CONTEXT.with(|context| {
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
                .build_as_child(window)
                .map_err(|err| format!("Couldn't show the page: {err}"))
        })?;
        log::info!("page: showing {}", short(url));
        let page = Page { url: url.to_string(), view, bounds: Cell::new(bounds) };
        page.round(bounds);
        Ok(page)
    }

    /// Moves the page when the launcher's layout changes.
    pub fn place(&self, bounds: Bounds) {
        if self.bounds.get() != bounds {
            self.bounds.set(bounds);
            if let Err(err) = self.view.set_bounds(bounds.rect()) {
                log::warn!("page: couldn't move: {err}");
            }
            self.round(bounds);
        }
    }

    /// Clips the page's window to round corners, like the panel around it. The launcher draws
    /// over its child windows, so the panel can't cover the page's square corners itself.
    fn round(&self, bounds: Bounds) {
        let hwnd = self.view.hwnd();
        // SAFETY: plain calls on the page's own window; the region then belongs to the window.
        unsafe {
            let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
            let (w, h) = ((bounds.width * scale).round() as i32, (bounds.height * scale).round() as i32);
            let d = (2.0 * bounds.radius * scale).round() as i32;
            let region = CreateRoundRectRgn(0, 0, w + 1, h + 1, d, d);
            SetWindowRgn(hwnd, Some(region), true);
        }
    }

    /// Gives the keyboard back to the launcher.
    pub fn unfocus(&self) {
        _ = self.view.focus_parent();
    }
}

/// The scheme, host and port of an address, to tell one site from another.
fn origin(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let scheme = url.split_once("://").map_or("", |(scheme, _)| scheme);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    format!("{}://{}", scheme.to_ascii_lowercase(), host.to_ascii_lowercase())
}

/// An address for the log, without what was searched.
fn short(url: &str) -> String {
    origin(url)
}
