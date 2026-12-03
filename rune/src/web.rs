//! The page test: a WebView2 child window over Rune's window, as the GPUI Oryx's page popup is.
//! It checks that a web page shows over a window the graphics card draws (DirectX 12, flip model).

use std::cell::RefCell;

use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{Rect, WebView, WebViewBuilder};

thread_local! {
    /// The launcher's window, kept when Rune makes it, for the page to be its child.
    static WINDOW: RefCell<Option<rune::WindowHandle>> = const { RefCell::new(None) };
}

pub fn keep_window(w: &rune::WindowHandle) {
    WINDOW.with(|k| *k.borrow_mut() = Some(w.clone()));
}

/// An open page; it closes when dropped.
pub struct Page {
    _view: WebView,
}

impl Page {
    /// A page at `rect` (x, y, width, height, points in the window) showing `url`.
    pub fn open(rect: (f32, f32, f32, f32), url: &str) -> Result<Page, String> {
        let window = WINDOW.with(|k| k.borrow().clone()).ok_or("no window yet")?;
        let bounds = Rect {
            position: LogicalPosition::new(rect.0, rect.1).into(),
            size: LogicalSize::new(rect.2, rect.3).into(),
        };
        let view = window.with_raw_handle(|handle| {
            WebViewBuilder::new().with_url(url).with_bounds(bounds).build_as_child(&handle).map_err(|e| e.to_string())
        })??;
        Ok(Page { _view: view })
    }
}
