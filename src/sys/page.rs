//! The page view in the answer popup: a WebView2 window inside the launcher, under its panel.
//! It shows a website item's search, or an article from the offline sources with its pictures,
//! with no address bar, tabs or buttons: only the page, to look at and scroll.
//!
//! What's clicked on a web page opens in the browser. Moves the page makes by itself within
//! its own site stay in place, such as Google's cookie consent page and its answer. On an
//! offline article, links to other articles open in place, and links out of the book open in
//! the browser.
//!
//! The page view is made once and kept, hidden, when the popup closes, so the next page shows
//! without starting WebView2 again, and the same page shows again at once, where it was left.
//! WebView2 keeps each site's files in Oryx's own browser cache as well.
//!
//! While a page shows, the next one loads in a second view behind it and the two swap once it
//! has loaded, so moving between website items never shows a blank page.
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
use windows::Win32::Foundation::SIZE;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CombineRgn, CreateCompatibleDC,
    CreateDIBSection, CreatePolygonRgn, CreateRectRgn, DIB_RGB_COLORS, DeleteDC, DeleteObject, HGDIOBJ, RGN_DIFF,
    RGN_OR, SelectObject, SetWindowRgn, WINDING,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetParent, HTTRANSPARENT, HWND_MESSAGE, HWND_TOP, KillTimer,
    PostMessageW, RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetTimer,
    SetWindowPos, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WINDOW_EX_STYLE, WM_APP, WM_NCHITTEST, WM_TIMER,
    WNDCLASSW, WS_CHILD, WS_CLIPSIBLINGS, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT, WS_OVERLAPPED,
};
use windows::core::w;
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
use wry::{
    NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows,
    WebViewExtWindows,
};

/// What the page asks of the launcher.
pub enum PageEvent {
    /// Open this web address in a new browser tab behind the popup, which stays (a middle click).
    OpenBehind(String),
    /// Esc was pressed in the page.
    Close,
    /// The page view couldn't be made; the address goes to the browser instead.
    Failed(String),
}

/// Where the page sits in the launcher window, in physical pixels from its client area's
/// top-left corner, as GPUI laid out the panel it goes in, and how round its corners are.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Bounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// Top-left, top-right, bottom-right and bottom-left; 0 is square.
    pub radii: [f32; 4],
    /// How the corners blend into the sides, as the panel's do.
    pub smoothing: f32,
    /// Where the page sits in the shape it's cut from, when its panel is part of a taller one:
    /// how far below that shape's top, and the shape's height; 0 and 0 for a shape of its own.
    pub shape_top: f32,
    pub shape_height: f32,
    /// Bars left out of the page, each its start, middle and end points (x then y, from the
    /// page's own top-left) and its half width, round-ended: where the launcher's corner
    /// handles' bars are, so they show and take their clicks there. A width of 0 leaves
    /// nothing out.
    pub holes: [[f32; 7]; 2],
}

impl Bounds {
    fn rect(self) -> Rect {
        Rect {
            position: PhysicalPosition::new(self.x.round() as i32, self.y.round() as i32).into(),
            size: PhysicalSize::new(self.width.round().max(1.0) as u32, self.height.round().max(1.0) as u32).into(),
        }
    }
}

/// Where a page comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageSource {
    #[default]
    Web,
    /// An article from the offline sources: its own links stay in the view.
    Offline,
}

/// A page to show, as the launcher asked for it.
struct ShowAsk {
    /// The launcher window the page view is in.
    parent: isize,
    url: String,
    source: PageSource,
    /// The panel's colour, shown until the page draws its own, so it doesn't flash white.
    background: (u8, u8, u8, u8),
    /// Gets what the page asks of the launcher.
    send: Rc<dyn Fn(PageEvent)>,
}

/// What the launcher asks for, done later by the hidden window.
enum Ask {
    Show(ShowAsk),
    /// Makes the page view ahead, hidden, so the first page shows quicker.
    Warm {
        parent: isize,
    },
    /// Goes to a link within an offline book.
    Load(String),
    Place(Bounds),
    /// The mouse wheel over the page, which goes to the launcher while it has the keyboard:
    /// where, in DIPs from the page's corner, and by how much.
    Scroll {
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
    },
    Close,
    /// Gives the keyboard back to the launcher, keeping the page.
    FocusParent,
    /// The page loading behind has loaded, or took too long: show it.
    Swap,
    /// Draw the glow's latest light over the page.
    Glow,
    /// Open connections to these sites ahead, while no page shows.
    Preconnect(Vec<String>),
    /// The popup's width has rested past the phone line: the page reloads as a phone's or a
    /// computer's.
    Agent,
    /// Keeps the page shown, loaded, out of sight, for a pinned item to come back to; its sound
    /// and video play on.
    Park(String),
    /// Shows a page kept for a pinned item again, as it was.
    Unpark {
        key: String,
        send: Rc<dyn Fn(PageEvent)>,
    },
    /// Lets a kept page go.
    Unload(String),
}

/// A page kept loaded out of sight for a pinned item, and what its handlers go by.
struct Parked {
    shown: Shown,
    source: PageSource,
    home: String,
    /// It finished loading: until then it may still redirect.
    loaded: bool,
}

struct Shown {
    view: WebView,
    /// Which view this is, for its handlers: see `FRONT`.
    id: u32,
    bounds: Bounds,
    /// What it shows or showed last, and whether that finished loading.
    url: String,
    visible: bool,
}

/// The page shown now, which the page view's handlers go by.
#[derive(Default)]
struct Current {
    send: Option<Rc<dyn Fn(PageEvent)>>,
    source: PageSource,
    home: String,
    /// Until it has loaded, its redirects go through.
    loaded: bool,
}

/// A second page view, where the next page loads out of sight while one is shown, and the
/// address it's loading; once that page has loaded the two swap, so the popup never shows a
/// blank page between two sites.
struct Back {
    view: WebView,
    id: u32,
    loading: Option<String>,
    /// Whether that page has finished loading; until then, it may still be redirecting.
    finished: bool,
}

/// Web apps whose search runs inside the app shown, through its own search box.
const IN_APP: [&str; 2] = ["https://www.youtube.com", "https://music.youtube.com"];

/// How long a page loading behind may take before it's shown anyway, in milliseconds.
const SWAP_WAIT: u32 = 1500;
const SWAP_TIMER: usize = 1;
/// How long the popup's width rests past the phone line before the page reloads for it.
const AGENT_WAIT: u32 = 400;
const AGENT_TIMER: usize = 2;
/// How far past the line, in DIPs, a phone page widens before it goes back to the computer's.
const AGENT_SLACK: f32 = 24.0;

fn tell(event: PageEvent) {
    if let Some(send) = CURRENT.with(|c| c.borrow().send.clone()) {
        send(event);
    }
}

thread_local! {
    /// One WebView2 environment for every page Oryx shows, with its data in Oryx's own folder.
    static CONTEXT: RefCell<WebContext> = RefCell::new(WebContext::new(Some(paths::webview_dir())));
    static ASKS: RefCell<VecDeque<Ask>> = const { RefCell::new(VecDeque::new()) };
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
    static HOST: Cell<isize> = const { Cell::new(0) };
    static SCALE: Cell<f32> = const { Cell::new(1.0) };
    static CURRENT: RefCell<Current> = RefCell::new(Current::default());
    static BACK: RefCell<Option<Back>> = const { RefCell::new(None) };
    /// Pages kept loaded for pinned items, by item.
    static PARKED: RefCell<std::collections::HashMap<String, Parked>> = RefCell::new(std::collections::HashMap::new());
    /// The id of the view in front, whose page the launcher hears from.
    static FRONT: Cell<u32> = const { Cell::new(0) };
    static NEXT_ID: Cell<u32> = const { Cell::new(1) };
    /// The glow's light last drawn over the page, so the same frame isn't sent twice.
    static GLOW: RefCell<(String, String, [f32; 4])> = RefCell::new((String::from("none"), String::from("none"), [0.0; 4]));
}

fn is_front(id: u32) -> bool {
    FRONT.with(Cell::get) == id
}

/// Shows `url` in a page view in the launcher window `parent`, replacing any page shown; it's
/// put in place once the panel is laid out (`place`). `send` gets what the page asks of the
/// launcher. `background` is the panel's colour, shown until the page draws its own, so it
/// doesn't flash white.
pub fn show(
    parent: isize,
    url: &str,
    source: PageSource,
    background: (u8, u8, u8, u8),
    send: impl Fn(PageEvent) + 'static,
) {
    ask(Ask::Show(ShowAsk { parent, url: url.to_string(), source, background, send: Rc::new(send) }));
}

/// Makes the page view ahead, hidden, in the launcher window `parent`.
pub fn warm(parent: isize) {
    ask(Ask::Warm { parent });
}

/// Keeps the page shown loaded, out of sight and silent, under `key`, for a pinned item: the
/// next page gets a view of its own.
pub fn park(key: &str) {
    ask(Ask::Park(key.to_string()));
}

/// Shows the page kept under `key` again, as it was left, replacing any page shown. `send`
/// gets what the page asks of the launcher, as with `show`.
pub fn unpark(key: &str, send: impl Fn(PageEvent) + 'static) {
    ask(Ask::Unpark { key: key.to_string(), send: Rc::new(send) });
}

/// Lets the page kept under `key` go, unloading it.
pub fn unload(key: &str) {
    ask(Ask::Unload(key.to_string()));
}

/// Moves the page when the launcher's layout changes.
pub fn place(bounds: Bounds) {
    PLACED.with(|placed| placed.set(Some(bounds)));
    ask(Ask::Place(bounds));
}

thread_local! {
    /// Where the page was last asked to go.
    static PLACED: Cell<Option<Bounds>> = const { Cell::new(None) };
}

/// Makes the page `by` physical pixels taller at once, ahead of the launcher's next frame, when
/// the window grows by that much under it: a handle dragged fast otherwise leaves the page a
/// frame or two behind its panel. The frame then places it exactly.
pub fn stretch(by: f32) {
    if let Some(bounds) = PLACED.with(Cell::get)
        && by.abs() >= 1.0
    {
        place(Bounds { height: (bounds.height + by).max(1.0), ..bounds });
    }
}

/// Scrolls the page by the mouse wheel turned at `position` in the launcher window, both in
/// DIPs, with the window's `scale`.
pub fn scroll(position: (f32, f32), delta: (f32, f32), scale: f32) {
    let (x, y) = position;
    let (dx, dy) = delta;
    ask(Ask::Scroll { x: x * scale, y: y * scale, dx, dy });
    SCALE.with(|s| s.set(scale));
}

/// Gives the keyboard back to the launcher after a click in the page, keeping the page.
pub fn focus_launcher() {
    ask(Ask::FocusParent);
}

/// Draws the glow's light, a CSS `box-shadow` value, inside the page's edge, over the page,
/// where GPUI can't draw: the same light the launcher draws inside its panels. `radii` are the
/// page's corners, in DIPs, which are the page's own CSS pixels. `dark` is the light for a
/// dark page, `light` for a light one; the page picks by its own background.
pub fn glow(dark: String, light: String, radii: [f32; 4]) {
    let now = (dark, light, radii);
    if GLOW.with(|g| *g.borrow() == now) {
        return;
    }
    GLOW.with(|g| *g.borrow_mut() = now);
    ask(Ask::Glow);
}

thread_local! {
    /// Whether pages ask for their phone versions now, and the popup's width and the line
    /// below which they do, in DIPs.
    static MOBILE: Cell<bool> = const { Cell::new(false) };
    static WIDTH: Cell<(f32, f32)> = const { Cell::new((0.0, 0.0)) };
    /// The browser's own user agent, before any was set.
    static DESKTOP_AGENT: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The launcher's panel is `width` DIPs wide, and pages narrower than `below` (0 never) show
/// their phone versions: crossing the line, the page reloads once the width has rested.
pub fn set_width(width: f32, below: f32) {
    if WIDTH.with(Cell::get) == (width, below) {
        return;
    }
    WIDTH.with(|w| w.set((width, below)));
    let now = MOBILE.with(Cell::get);
    if crate::agent::wants_mobile(width, below, AGENT_SLACK, now) != now {
        let host = host();
        // SAFETY: a timer on Oryx's own hidden window; set again, it starts over.
        unsafe {
            SetTimer(Some(HWND(host as _)), AGENT_TIMER, AGENT_WAIT, None);
        }
    } else {
        // Back on the side it's on: nothing to reload.
        // SAFETY: Oryx's own timer on its own window.
        unsafe {
            _ = KillTimer(Some(HWND(host() as _)), AGENT_TIMER);
        }
    }
}

/// Gives a page view the user agent for phones or for computers, as `MOBILE` says.
fn set_agent(view: &WebView) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings2;
    use windows::core::{HSTRING, Interface, PWSTR};
    let mobile = MOBILE.with(Cell::get);
    // SAFETY: plain WebView2 calls on the page's own view, on the thread that made it.
    unsafe {
        let Ok(settings) = view.webview().Settings().and_then(|s| s.cast::<ICoreWebView2Settings2>()) else {
            return;
        };
        let desktop = DESKTOP_AGENT.with(|d| d.borrow().clone()).or_else(|| {
            let mut agent = PWSTR::null();
            settings.UserAgent(&mut agent).ok()?;
            let agent = webview2_com::take_pwstr(agent);
            DESKTOP_AGENT.with(|d| *d.borrow_mut() = Some(agent.clone()));
            Some(agent)
        });
        let Some(desktop) = desktop else { return };
        let agent = if mobile { crate::agent::mobile(&desktop) } else { desktop };
        if let Err(err) = settings.SetUserAgent(&HSTRING::from(agent)) {
            log::warn!("page: couldn't set the user agent: {err}");
        }
    }
}

/// Opens connections to the sites at these addresses ahead, in the hidden page view, so their
/// pages start loading at once: the browser looks up and connects to each site now, and keeps
/// the connections for the next few seconds.
pub fn preconnect(urls: Vec<String>) {
    ask(Ask::Preconnect(urls));
}

/// Closes the page, giving the keyboard back to the launcher.
/// Whether a page is still loading for the popup: the one shown, or the next one behind it.
pub fn loading() -> bool {
    let front = CURRENT.with(|c| {
        let c = c.borrow();
        c.send.is_some() && !c.loaded
    });
    front || BACK.with(|b| b.borrow().as_ref().is_some_and(|back| back.loading.is_some() && !back.finished))
}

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
        if let Ask::Glow = what {
            asks.retain(|a| !matches!(a, Ask::Glow));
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
    if msg == WM_TIMER && wparam.0 == SWAP_TIMER {
        // SAFETY: Oryx's own timer on its own window.
        unsafe {
            _ = KillTimer(Some(hwnd), SWAP_TIMER);
        }
        ask(Ask::Swap);
        return LRESULT(0);
    }
    if msg == WM_TIMER && wparam.0 == AGENT_TIMER {
        // SAFETY: Oryx's own timer on its own window.
        unsafe {
            _ = KillTimer(Some(hwnd), AGENT_TIMER);
        }
        ask(Ask::Agent);
        return LRESULT(0);
    }
    // SAFETY: the default handling of every other message.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// A page view's bounds before it has a place: one pixel at the corner.
const NO_BOUNDS: Bounds = Bounds {
    x: 0.0,
    y: 0.0,
    width: 1.0,
    height: 1.0,
    radii: [0.0; 4],
    smoothing: 0.0,
    shape_top: 0.0,
    shape_height: 0.0,
    holes: [[0.0; 7]; 2],
};

/// Does what was asked, in order. Making a page view runs Windows' message loop while it
/// waits, which can deliver the next ask's message: that one waits for the loop below instead
/// of starting a second page view inside the first, whose state is still borrowed.
fn work() {
    thread_local! {
        static WORKING: Cell<bool> = const { Cell::new(false) };
    }
    if WORKING.with(|w| w.replace(true)) {
        return;
    }
    struct Done;
    impl Drop for Done {
        fn drop(&mut self) {
            WORKING.with(|w| w.set(false));
        }
    }
    let _done = Done;
    while let Some(what) = ASKS.with(|asks| asks.borrow_mut().pop_front()) {
        handle(what);
    }
    smooth_edge();
}

/// Does one ask.
fn handle(what: Ask) {
    match what {
        Ask::Show(page) => show_page(page),
        Ask::Warm { parent } => warm_up(parent),
        Ask::Load(url) => go_to(url),
        Ask::Place(bounds) => move_to(bounds),
        Ask::Scroll { x, y, dx, dy } => scroll_page(x, y, dx, dy),
        Ask::Close => {
            cancel_behind();
            hide();
        }
        Ask::Swap => {
            swap();
            draw_glow();
        }
        Ask::Glow => draw_glow(),
        Ask::Park(key) => park_page(key),
        Ask::Unpark { key, send } => unpark_page(&key, send),
        Ask::Unload(key) => {
            if PARKED.with(|p| p.borrow_mut().remove(&key)).is_some() {
                log::info!("page: let a pinned page go");
            }
        }
        Ask::Agent => switch_agent(),
        Ask::Preconnect(urls) => preconnect_sites(&urls),
        Ask::FocusParent => SHOWN.with(|shown| {
            if let Some(shown) = shown.borrow().as_ref() {
                _ = shown.view.focus_parent();
            }
        }),
    }
}

/// Shows `url` in the popup: inside the web app shown already, behind the page shown already,
/// or in the front view.
fn show_page(ShowAsk { parent, url, source, background, send }: ShowAsk) {
    let bounds = NO_BOUNDS;
    untouched();
    if source == PageSource::Web && search_in_app(&url, &send) {
        return;
    }
    // A page shown already, of a website: the new one loads behind it and swaps in once it's
    // drawn.
    let front_shown =
        SHOWN.with(|shown| shown.borrow().as_ref().is_some_and(|s| s.visible && s.url != url && !s.url.is_empty()));
    if front_shown && source == PageSource::Web {
        CURRENT.with(|c| *c.borrow_mut() = Current { send: Some(send), source, home: origin(&url), loaded: false });
        load_behind(parent, &url, bounds, background);
        return;
    }
    cancel_behind();
    let again = SHOWN.with(|shown| shown.borrow().as_ref().is_some_and(|s| s.url == url));
    let loaded = again && CURRENT.with(|c| c.borrow().loaded);
    CURRENT.with(|c| *c.borrow_mut() = Current { send: Some(send.clone()), source, home: origin(&url), loaded });
    if !SHOWN.with(|shown| shown.borrow().is_some())
        && let Err(err) = make_front(parent, bounds)
    {
        log::warn!("page: {err}");
        send(PageEvent::Failed(url));
        return;
    }
    SHOWN.with(|shown| {
        let mut shown = shown.borrow_mut();
        let Some(shown) = shown.as_mut() else { return };
        _ = shown.view.set_background_color(background);
        if !(again && loaded) {
            set_agent(&shown.view);
            if let Err(err) = shown.view.load_url(&url) {
                log::warn!("page: {err}");
            }
            shown.url = url.clone();
        }
        shown.bounds = bounds;
        _ = shown.view.set_bounds(bounds.rect());
        round(&shown.view, bounds);
        mute(&shown.view, false);
        _ = shown.view.set_visible(true);
        shown.visible = true;
        log::info!("page: showing {}{}", origin(&url), if again && loaded { " again" } else { "" });
    });
}

/// A new search on a heavy web app shown already, like YouTube, runs inside it, as typing in
/// its own search box would, instead of loading the whole app again. True when it did.
fn search_in_app(url: &str, send: &Rc<dyn Fn(PageEvent)>) -> bool {
    // `home` follows a link clicked to another site, where there's no search box to use.
    let in_app = IN_APP.contains(&origin(url).as_str())
        && CURRENT.with(|c| c.borrow().loaded && c.borrow().home == origin(url))
        && SHOWN.with(|shown| {
            shown.borrow().as_ref().is_some_and(|s| s.visible && s.url != url && origin(&s.url) == origin(url))
        });
    if !in_app {
        return false;
    }
    cancel_behind();
    CURRENT.with(|c| c.borrow_mut().send = Some(send.clone()));
    SHOWN.with(|shown| {
        if let Some(shown) = shown.borrow_mut().as_mut() {
            let script =
                format!("if (!(window.__oryxInApp && window.__oryxInApp({url:?}))) location.href = {url:?};");
            _ = shown.view.evaluate_script(&script);
            shown.url = url.to_string();
        }
    });
    log::info!("page: searching inside {}", origin(url));
    true
}

/// Makes the front page view, hidden and blank.
fn make_front(parent: isize, bounds: Bounds) -> Result<(), String> {
    let (view, id) = make(parent, "about:blank", bounds)?;
    FRONT.with(|f| f.set(id));
    SHOWN.with(|shown| *shown.borrow_mut() = Some(Shown { view, id, bounds, url: String::new(), visible: false }));
    Ok(())
}

/// Makes the page view ahead, hidden, so the first page shows quicker.
fn warm_up(parent: isize) {
    if SHOWN.with(|shown| shown.borrow().is_some()) {
        return;
    }
    match make_front(parent, NO_BOUNDS) {
        Ok(()) => log::info!("page: page view made ahead"),
        Err(err) => log::warn!("page: {err}"),
    }
}

/// Goes to a link within an offline book.
fn go_to(url: String) {
    untouched();
    SHOWN.with(|shown| {
        if let Some(shown) = shown.borrow_mut().as_mut() {
            _ = shown.view.load_url(&url);
            shown.url = url;
        }
    });
}

fn move_to(bounds: Bounds) {
    SHOWN.with(|shown| {
        if let Some(shown) = shown.borrow_mut().as_mut()
            && shown.bounds != bounds
        {
            shown.bounds = bounds;
            if let Err(err) = shown.view.set_bounds(bounds.rect()) {
                log::warn!("page: couldn't move: {err}");
            }
            round(&shown.view, bounds);
        }
    });
}

fn scroll_page(x: f32, y: f32, dx: f32, dy: f32) {
    /// The smallest page scale, so a bad one can't blow the wheel's place up.
    const MIN_SCALE: f32 = 0.5;
    SHOWN.with(|shown| {
        if let Some(shown) = shown.borrow().as_ref() {
            let scale = SCALE.with(Cell::get).max(MIN_SCALE);
            // From the window's physical pixels to the page's own CSS pixels.
            let (x, y) = ((x - shown.bounds.x) / scale, (y - shown.bounds.y) / scale);
            let script = format!("window.__oryxScroll && window.__oryxScroll({x:.0}, {y:.0}, {dx:.1}, {dy:.1})");
            _ = shown.view.evaluate_script(&script);
        }
    });
}

/// Keeps the page shown out of sight but still playing: a pinned item's music or video goes on
/// in the background until it's unpinned.
fn park_page(key: String) {
    // The pinned item's page may still be loading behind the one before it: that's the one to
    // keep, not the other item's in front.
    swap();
    let Some(front) = SHOWN.with(|shown| shown.borrow_mut().take()) else { return };
    if !front.visible || front.url.is_empty() {
        SHOWN.with(|shown| *shown.borrow_mut() = Some(front));
        return;
    }
    _ = front.view.focus_parent();
    _ = front.view.set_visible(false);
    let (source, home, loaded) = CURRENT.with(|c| {
        let mut c = c.borrow_mut();
        c.send = None;
        (c.source, c.home.clone(), c.loaded)
    });
    log::info!("page: kept {} for its pin", origin(&front.url));
    PARKED.with(|p| p.borrow_mut().insert(key, Parked { shown: front, source, home, loaded }));
    // The view behind, if any, shows the next page.
    let Some(back) = BACK.with(|b| b.borrow_mut().take()) else {
        FRONT.with(|f| f.set(0));
        return;
    };
    FRONT.with(|f| f.set(back.id));
    let bounds = PLACED.with(Cell::get).unwrap_or(NO_BOUNDS);
    SHOWN.with(|shown| {
        *shown.borrow_mut() = Some(Shown { view: back.view, id: back.id, bounds, url: String::new(), visible: false })
    });
}

/// Shows a page kept for a pinned item again, as it was.
fn unpark_page(key: &str, send: Rc<dyn Fn(PageEvent)>) {
    let Some(parked) = PARKED.with(|p| p.borrow_mut().remove(key)) else {
        log::warn!("page: no page kept for a pin");
        return;
    };
    untouched();
    cancel_behind();
    hide();
    // The view shown goes behind, for the next page to load in.
    if let Some(old) = SHOWN.with(|shown| shown.borrow_mut().take())
        && BACK.with(|b| b.borrow().is_none())
    {
        BACK.with(|b| *b.borrow_mut() = Some(Back { view: old.view, id: old.id, loading: None, finished: false }));
    }
    let Parked { shown: mut front, source, home, loaded } = parked;
    CURRENT.with(|c| *c.borrow_mut() = Current { send: Some(send), source, home, loaded });
    FRONT.with(|f| f.set(front.id));
    if let Some(bounds) = PLACED.with(Cell::get) {
        front.bounds = bounds;
    }
    _ = front.view.set_bounds(front.bounds.rect());
    round(&front.view, front.bounds);
    mute(&front.view, false);
    _ = front.view.set_visible(true);
    front.visible = true;
    log::info!("page: showing {} again, kept for its pin", origin(&front.url));
    SHOWN.with(|shown| *shown.borrow_mut() = Some(front));
    draw_glow();
}

/// The popup's width has rested past the phone line: pages load as a phone's or a computer's
/// from now on, and the page shown loads again as the other kind.
fn switch_agent() {
    let (width, below) = WIDTH.with(Cell::get);
    let now = MOBILE.with(Cell::get);
    let mobile = crate::agent::wants_mobile(width, below, AGENT_SLACK, now);
    if mobile == now {
        return;
    }
    MOBILE.with(|m| m.set(mobile));
    log::info!("page: {} pages from now", if mobile { "phone" } else { "computer" });
    SHOWN.with(|shown| {
        if let Some(shown) = shown.borrow().as_ref() {
            set_agent(&shown.view);
            if shown.visible && !shown.url.is_empty() {
                _ = shown.view.reload();
            }
        }
    });
    BACK.with(|back| {
        if let Some(back) = back.borrow().as_ref() {
            set_agent(&back.view);
        }
    });
}

/// Opens connections to these sites ahead, while no page shows.
fn preconnect_sites(urls: &[String]) {
    SHOWN.with(|shown| {
        if let Some(shown) = shown.borrow_mut().as_mut()
            && !shown.visible
        {
            _ = shown.view.load_html(&preconnect_html(urls));
            // Shown next time, it loads its page anew.
            shown.url.clear();
        }
    });
}

/// A blank page whose head opens connections to these links' sites: each web site once, and
/// none whose name could break out of the tag.
fn preconnect_html(urls: &[String]) -> String {
    let mut sites: Vec<String> = urls.iter().map(|url| origin(url)).collect();
    sites.sort();
    sites.dedup();
    let links: String = sites
        .iter()
        .filter(|site| site.starts_with("https://") || site.starts_with("http://"))
        .filter(|site| !site.contains(['"', '<', '>']))
        .map(|site| format!("<link rel=\"preconnect\" href=\"{site}\" crossorigin><link rel=\"preconnect\" href=\"{site}\">"))
        .collect();
    format!("<!doctype html><html><head>{links}</head></html>")
}

/// Draws the latest glow over the page shown.
fn draw_glow() {
    let (dark, light, radii) = GLOW.with(|g| g.borrow().clone());
    let radius = format!("{:.1}px {:.1}px {:.1}px {:.1}px", radii[0], radii[1], radii[2], radii[3]);
    SHOWN.with(|shown| {
        if let Some(shown) = shown.borrow().as_ref() {
            let script = format!("window.__oryxGlow && window.__oryxGlow({dark:?}, {light:?}, {radius:?})");
            _ = shown.view.evaluate_script(&script);
        }
    });
}

/// Hides the page view and gives the keyboard back. The view stays for next time, but its page
/// goes, so nothing plays or runs behind; what it loaded stays in the browser's disk cache, so
/// it shows again quickly.
fn hide() {
    CURRENT.with(|c| c.borrow_mut().send = None);
    GLOW.with(|g| {
        let mut g = g.borrow_mut();
        g.0 = String::from("none");
        g.1 = String::from("none");
    });
    SHOWN.with(|shown| {
        if let Some(shown) = shown.borrow_mut().as_mut()
            && shown.visible
        {
            // Silent at once, even if the page holds on to its sound while it unloads.
            mute(&shown.view, true);
            _ = shown.view.set_visible(false);
            _ = shown.view.focus_parent();
            _ = shown.view.load_url("about:blank");
            shown.url.clear();
            shown.visible = false;
        }
    });
}

/// Clicks on links go to Oryx instead of navigating, and Esc closes the page. On an offline
/// article, links within the same book still navigate there. A page can send messages as this
/// script does, so each starts with `ORYX_SECRET`, filled in anew each run: it's kept where the
/// page can't read it, and sent by the browser's own function, taken before the page can change it.
const SCRIPT: &str = r#"
(function () {
  'use strict';
  var webview = window.chrome && window.chrome.webview;
  var post = webview ? webview.postMessage.bind(webview) : function () {};
  function tell(message) { post('ORYX_SECRET ' + message); }
  // No scrollbars: the page scrolls by the wheel, the keys or touch, and looks like part of
  // the popup.
  var css = 'html, body, * { scrollbar-width: none !important; } ' +
    '*::-webkit-scrollbar { display: none !important; width: 0 !important; height: 0 !important; }';
  function hideBars() {
    var root = document.head || document.documentElement;
    if (!root) { setTimeout(hideBars, 0); return; }
    var style = document.createElement('style');
    style.textContent = css;
    root.appendChild(style);
  }
  hideBars();
  // A new search inside the app shown: its own search box takes the text and searches, so the
  // app doesn't load again. If the app didn't go to the results, the page loads them itself.
  window.__oryxInApp = function (url) {
    try {
      var to = new URL(url);
      if (to.origin !== location.origin) return false;
      var key = to.searchParams.has('search_query') ? 'search_query' : 'q';
      var q = to.searchParams.get(key);
      if (q === null) return false;
      var box = document.querySelector('input[name="search_query"], yt-searchbox input, ' +
        'ytmusic-search-box input#input, ytmusic-search-box input');
      if (!box) return false;
      var setValue = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
      setValue.call(box, q);
      box.dispatchEvent(new Event('input', { bubbles: true }));
      if (box.form && box.form.requestSubmit) {
        box.form.requestSubmit();
      } else {
        ['keydown', 'keypress', 'keyup'].forEach(function (type) {
          box.dispatchEvent(new KeyboardEvent(type, { key: 'Enter', code: 'Enter', keyCode: 13, which: 13, bubbles: true }));
        });
      }
      window.__oryxInAppLast = url;
      setTimeout(function () {
        if (window.__oryxInAppLast !== url) return;
        if (new URL(location.href).searchParams.get(key) !== q) location.href = url;
      }, 1500);
      return true;
    } catch (e) {
      return false;
    }
  };
  // Tells Oryx once the page has drawn its first content, so a page loading out of sight
  // shows as soon as there's something to see.
  if (location.protocol !== 'about:') {
    var told = false;
    var painted = function () {
      if (told) return;
      told = true;
      tell('painted');
    };
    try {
      new PerformanceObserver(function (list) {
        if (list.getEntriesByName('first-contentful-paint').length) painted();
      }).observe({ type: 'paint', buffered: true });
    } catch (e) {}
    document.addEventListener('DOMContentLoaded', function () { setTimeout(painted, 400); });
  }
  // The popup's glow, shining in from the page's edge over everything on it, taking no clicks.
  // On a dark page it adds light; on a light one, which light can't brighten, it tints like
  // coloured glass. Whether the page is light is looked at now and then, not every frame.
  var glow = null, light = null, lookedAt = 0;
  function background(el) {
    for (; el && el.nodeType === 1; el = el.parentElement) {
      var c = getComputedStyle(el).backgroundColor.match(/[\d.]+/g);
      if (c && (c.length < 4 || +c[3] > 0.5)) return c;
    }
    return null;
  }
  function pageIsLight() {
    var w = innerWidth, h = innerHeight, sum = 0, n = 0;
    var spots = [[0.5, 0.5], [0.1, 0.1], [0.9, 0.1], [0.1, 0.9], [0.9, 0.9], [0.5, 0.1], [0.5, 0.9]];
    for (var i = 0; i < spots.length; i++) {
      var c = background(document.elementFromPoint(w * spots[i][0], h * spots[i][1]));
      // A page with no colour of its own shows white.
      var rgb = c ? [+c[0], +c[1], +c[2]] : [255, 255, 255];
      sum += 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
      n++;
    }
    return sum / n > 140;
  }
  window.__oryxGlow = function (dark, lightShadow, radius) {
    var root = document.documentElement;
    if (!root) return;
    if (!glow) {
      glow = document.createElement('div');
      glow.setAttribute('aria-hidden', 'true');
      // Its top runs on above the page, where the popup joins the panel: no light along it.
      glow.style.cssText = 'position:fixed;top:-120px;left:0;right:0;bottom:0;pointer-events:none;' +
        'z-index:2147483647;' +
        'margin:0;padding:0;border:0;background:none;';
    }
    if (glow.parentNode !== root) root.appendChild(glow);
    var now = Date.now();
    if (light === null || now - lookedAt > 700) {
      lookedAt = now;
      try { light = pageIsLight(); } catch (e) { light = true; }
    }
    var shadow = light ? lightShadow : dark;
    glow.style.borderRadius = typeof radius === 'number' ? radius + 'px' : radius;
    glow.style.mixBlendMode = light ? 'multiply' : 'screen';
    glow.style.boxShadow = shadow;
    glow.style.display = shadow === 'none' ? 'none' : 'block';
  };
  // A click on a link goes there in the popup, a link meant for a new window too; only a
  // middle click opens the browser.
  document.addEventListener('click', function (e) {
    if (e.button !== 0) return;
    var a = e.target && e.target.closest ? e.target.closest('a[href]') : null;
    if (a && a.target && a.target !== '_self') a.target = '_self';
  }, true);
  // The wheel turned over the page while the launcher has the keyboard: scroll what's under
  // the pointer that can scroll, else the page.
  window.__oryxScroll = function (x, y, dx, dy) {
    var el = document.elementFromPoint(x, y);
    while (el && el !== document.body && el !== document.documentElement) {
      var style = getComputedStyle(el);
      var canY = /(auto|scroll|overlay)/.test(style.overflowY) && el.scrollHeight > el.clientHeight;
      var canX = /(auto|scroll|overlay)/.test(style.overflowX) && el.scrollWidth > el.clientWidth;
      if ((dy && canY) || (dx && canX)) { el.scrollBy({ left: dx, top: dy, behavior: 'instant' }); return; }
      el = el.parentElement;
    }
    window.scrollBy({ left: dx, top: dy, behavior: 'instant' });
  };
  // A middle click on a link opens it in a new browser tab, and the popup stays.
  document.addEventListener('auxclick', function (e) {
    if (e.button !== 1 || !e.isTrusted) return;
    var a = e.target && e.target.closest ? e.target.closest('a[href]') : null;
    if (!a) return;
    var raw = a.getAttribute('href') || '';
    if (raw.charAt(0) === '#' || raw.indexOf('javascript:') === 0) return;
    e.preventDefault();
    e.stopPropagation();
    tell('tab ' + a.href);
  }, true);
  document.addEventListener('mousedown', function (e) {
    // No autoscroll circle on a middle click over a link.
    if (e.button === 1 && e.target && e.target.closest && e.target.closest('a[href]')) e.preventDefault();
  }, true);
  document.addEventListener('keydown', function (e) {
    if (e.key === 'Escape' && e.isTrusted) { e.preventDefault(); tell('close'); }
  }, true);
  // A real click or key in the page: what follows it may open the browser. A page that
  // leaves or opens a window by itself, with nobody touching it, is kept from doing so.
  ['pointerdown', 'keydown'].forEach(function (type) {
    document.addEventListener(type, function (e) {
      if (e.isTrusted && e.key !== 'Tab' && e.key !== 'Escape') tell('gesture');
    }, true);
  });
})();
"#;

thread_local! {
    /// When the person last clicked or typed in the page in front.
    static GESTURE: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
}

/// How long after a click or key in the page what the page does counts as the person's doing.
const GESTURE_LASTS: std::time::Duration = std::time::Duration::from_millis(2000);

/// Whether the person clicked or typed in the page just now.
fn touched() -> bool {
    GESTURE.with(Cell::get).is_some_and(|at| at.elapsed() <= GESTURE_LASTS)
}

/// Whether an address is one the page view loads itself, rather than a link to an app.
fn is_web(url: &str) -> bool {
    let lower = url.trim_start().to_ascii_lowercase();
    ["http:", "https:", "about:", "data:", "blob:", "file:"].iter().any(|scheme| lower.starts_with(scheme))
}

/// A new page in front starts untouched.
fn untouched() {
    GESTURE.with(|g| g.set(None));
}

/// What Oryx's script in the pages starts its messages with: made up anew each run.
fn secret() -> &'static str {
    use std::hash::{BuildHasher, RandomState};
    static SECRET: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    // Windows' own randomness seeds each `RandomState`.
    SECRET.get_or_init(|| (0..4).map(|n| format!("{:016x}", RandomState::new().hash_one(n))).collect())
}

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

/// wry's own browser arguments, which these replace, and then: a page out of sight, kept for a
/// pin, plays on as if it showed. Chromium otherwise pauses or slows a hidden page's video,
/// timers and work, and a pinned item's music or video stops in the background. Unpinned pages
/// are emptied when hidden, so nothing else runs there.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion \
     --disable-background-media-suspend --disable-background-timer-throttling \
     --disable-renderer-backgrounding --disable-backgrounding-occluded-windows";

/// Makes the page view, its handlers going by the page shown now.
fn make(parent: isize, url: &str, bounds: Bounds) -> Result<(WebView, u32), String> {
    let id = NEXT_ID.with(|n| {
        let id = n.get();
        n.set(id + 1);
        id
    });
    CONTEXT.with(|context| {
        let mut context = context.borrow_mut();
        WebViewBuilder::new_with_web_context(&mut context)
            .with_additional_browser_args(BROWSER_ARGS)
            .with_url(url)
            .with_bounds(bounds.rect())
            .with_visible(false)
            .with_focused(false)
            .with_initialization_script(SCRIPT.replace("ORYX_SECRET", secret()))
            .with_ipc_handler(move |request| on_message(id, request.body()))
            .with_navigation_handler(move |to| may_navigate(id, &to))
            .with_on_page_load_handler(move |event, url| on_page_load(id, &event, &url))
            .with_new_window_req_handler(move |to, _| on_new_window(id, to))
            .build_as_child(&Parent(parent))
            .map(|view| {
                quiet_dialogs(&view);
                forget_sign_ins(&view);
                (view, id)
            })
            .map_err(|err| format!("Couldn't show the page: {err}"))
    })
}

/// Forgets what earlier runs signed in to, once a run: cookies, what sites stored, and passwords
/// and forms typed. The files sites load stay, so pages open as quickly. Also keeps the browser
/// from saving passwords and forms at all.
fn forget_sign_ins(view: &WebView) {
    use webview2_com::ClearBrowsingDataCompletedHandler;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE, COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES,
        COREWEBVIEW2_BROWSING_DATA_KINDS_GENERAL_AUTOFILL, COREWEBVIEW2_BROWSING_DATA_KINDS_PASSWORD_AUTOSAVE,
        ICoreWebView2_13, ICoreWebView2Profile2, ICoreWebView2Settings4,
    };
    use windows::core::Interface;
    thread_local! {
        static DONE: Cell<bool> = const { Cell::new(false) };
    }
    // SAFETY: plain WebView2 calls on the page's own view, on the thread that made it.
    let cleared = unsafe {
        if let Ok(settings) = view.webview().Settings().and_then(|s| s.cast::<ICoreWebView2Settings4>()) {
            _ = settings.SetIsPasswordAutosaveEnabled(false);
            _ = settings.SetIsGeneralAutofillEnabled(false);
        }
        if DONE.with(|done| done.replace(true)) {
            return;
        }
        let kinds = COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES
            | COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE
            | COREWEBVIEW2_BROWSING_DATA_KINDS_GENERAL_AUTOFILL
            | COREWEBVIEW2_BROWSING_DATA_KINDS_PASSWORD_AUTOSAVE;
        let handler = ClearBrowsingDataCompletedHandler::create(Box::new(|result| {
            if let Err(err) = result {
                log::warn!("page: couldn't forget the last run's sign-ins: {err}");
            }
            Ok(())
        }));
        view.webview()
            .cast::<ICoreWebView2_13>()
            .and_then(|core| core.Profile())
            .and_then(|profile| profile.cast::<ICoreWebView2Profile2>())
            .and_then(|profile| profile.ClearBrowsingData(kinds, &handler))
    };
    if let Err(err) = cleared {
        log::warn!("page: couldn't forget the last run's sign-ins: {err}");
    }
}

/// A message from page view `id`: Oryx's script's, or one the page made up, which goes nowhere.
fn on_message(id: u32, message: &str) {
    let Some(body) = crate::links::own_message(secret(), message) else { return };
    // A page loading behind has drawn its first content: it shows now, without waiting for
    // the rest of it (pictures, ads, scripts) to finish loading.
    if body == "painted" {
        if !is_front(id) && BACK.with(|b| b.borrow().as_ref().is_some_and(|b| b.id == id && b.loading.is_some())) {
            ask(Ask::Swap);
        }
        return;
    }
    if !is_front(id) {
        return;
    }
    if body == "gesture" {
        GESTURE.with(|g| g.set(Some(std::time::Instant::now())));
    } else if body == "close" {
        tell(PageEvent::Close);
    } else if let Some(href) = body.strip_prefix("tab ").and_then(crate::links::web) {
        tell(PageEvent::OpenBehind(href.to_string()));
    }
}

/// Whether page view `id` may go to `to`.
fn may_navigate(id: u32, to: &str) -> bool {
    // Only web pages load in the view; a link to an app is never followed.
    if !is_web(to) {
        log::info!("page: kept a page from going to an app link");
        return false;
    }
    // A page loading behind goes where it leads; it's checked once it's in front.
    if !is_front(id) {
        return true;
    }
    // Links clicked go through the script; what's left are moves the page makes itself, which
    // stay when they're on its own site.
    let (stays, loaded, shown) = CURRENT.with(|c| {
        let c = c.borrow();
        let stays = match c.source {
            PageSource::Offline => origin(to) == c.home,
            PageSource::Web => site(to) == site(&c.home),
        };
        (stays, c.loaded, c.send.is_some())
    });
    if !shown || !loaded || stays || to.starts_with("about:") {
        return true;
    }
    // Leaving its site by itself, as a sign-in page does, it stays where it is; what the person
    // clicked goes there in the popup, and that site is the page's own from then on.
    if touched() {
        CURRENT.with(|c| c.borrow_mut().home = origin(to));
        return true;
    }
    log::info!("page: kept a page from leaving for {} by itself", origin(to));
    false
}

/// Page view `id` has started or finished loading `url`.
fn on_page_load(id: u32, event: &PageLoadEvent, url: &str) {
    if !matches!(event, PageLoadEvent::Finished) || url.starts_with("about:") {
        return;
    }
    if is_front(id) {
        CURRENT.with(|c| c.borrow_mut().loaded = true);
        // A new page has no glow of its own yet.
        ask(Ask::Glow);
        return;
    }
    PARKED.with(|p| {
        if let Some(parked) = p.borrow_mut().values_mut().find(|parked| parked.shown.id == id) {
            parked.loaded = true;
        }
    });
    let behind_done = BACK.with(|b| match b.borrow_mut().as_mut() {
        Some(back) if back.id == id && back.loading.is_some() => {
            back.finished = true;
            true
        }
        _ => false,
    });
    if behind_done {
        ask(Ask::Swap);
    }
}

/// Page view `id` wants to open `to` in a new window. Pages that open links in a new window
/// themselves go there in the popup; a middle click comes through the script instead. Only
/// after a click or key in the page: passing an item with Tab must never take a page anywhere.
fn on_new_window(id: u32, to: String) -> NewWindowResponse {
    if !is_front(id) {
        return NewWindowResponse::Deny;
    }
    if touched() && crate::links::web(&to).is_some() {
        CURRENT.with(|c| c.borrow_mut().home = origin(&to));
        ask(Ask::Load(to));
    } else {
        log::info!("page: kept a page from opening {} by itself", origin(&to));
    }
    NewWindowResponse::Deny
}

/// Loads `url` in the view behind, made the first time, and swaps it in once it has loaded or
/// `SWAP_WAIT` has passed.
fn load_behind(parent: isize, url: &str, bounds: Bounds, background: (u8, u8, u8, u8)) {
    let bounds = SHOWN.with(|s| s.borrow().as_ref().map_or(bounds, |s| s.bounds));
    if BACK.with(|b| b.borrow().is_none()) {
        match make(parent, "about:blank", bounds) {
            Ok((view, id)) => BACK.with(|b| *b.borrow_mut() = Some(Back { view, id, loading: None, finished: false })),
            Err(err) => {
                log::warn!("page: {err}");
                return;
            }
        }
    }
    BACK.with(|back| {
        let mut back = back.borrow_mut();
        let Some(back) = back.as_mut() else { return };
        // A page loading out of sight makes no sound until it's shown.
        mute(&back.view, true);
        _ = back.view.set_background_color(background);
        _ = back.view.set_bounds(bounds.rect());
        round(&back.view, bounds);
        set_agent(&back.view);
        if let Err(err) = back.view.load_url(url) {
            log::warn!("page: {err}");
        }
        back.loading = Some(url.to_string());
        back.finished = false;
    });
    log::info!("page: loading {} behind", origin(url));
    // SAFETY: a timer on Oryx's own hidden window.
    unsafe {
        SetTimer(Some(HWND(host() as _)), SWAP_TIMER, SWAP_WAIT, None);
    }
}

/// Stops a page loading behind.
fn cancel_behind() {
    BACK.with(|back| {
        if let Some(back) = back.borrow_mut().as_mut()
            && back.loading.take().is_some()
        {
            mute(&back.view, true);
            _ = back.view.load_url("about:blank");
        }
    });
}

/// Puts the page loaded behind in front, and the one shown behind, emptied.
fn swap() {
    let Some(mut back) = BACK.with(|b| b.borrow_mut().take()) else { return };
    // Shown on its first paint, it may still redirect within its site until it has loaded.
    let finished = back.finished;
    let Some(url) = back.loading.take() else {
        BACK.with(|b| *b.borrow_mut() = Some(back));
        return;
    };
    SHOWN.with(|shown| {
        let mut shown = shown.borrow_mut();
        let Some(front) = shown.as_mut() else { return };
        _ = back.view.set_bounds(front.bounds.rect());
        round(&back.view, front.bounds);
        mute(&front.view, true);
        if front.visible {
            mute(&back.view, false);
            _ = back.view.set_visible(true);
            // The keyboard doesn't stay in the page going out of sight.
            _ = front.view.focus_parent();
            _ = front.view.set_visible(false);
        }
        _ = front.view.load_url("about:blank");
        untouched();
        std::mem::swap(&mut front.view, &mut back.view);
        std::mem::swap(&mut front.id, &mut back.id);
        front.url = url.clone();
        FRONT.with(|f| f.set(front.id));
    });
    CURRENT.with(|c| c.borrow_mut().loaded = finished);
    BACK.with(|b| *b.borrow_mut() = Some(back));
    log::info!("page: showing {}", origin(&url));
}

/// Pages can't open their own dialogs (alerts, confirms, "leave this site?"): such a dialog
/// is modal to the launcher, so it blocked every click with an error sound while it waited,
/// unseen, and a page asking before it unloads kept playing after the popup closed. Leaving a
/// page always goes ahead; other dialogs are dismissed.
fn quiet_dialogs(view: &WebView) {
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD;
    use webview2_com::ScriptDialogOpeningEventHandler;
    let core = view.webview();
    // SAFETY: plain WebView2 calls on the page's own view, on the thread that made it.
    unsafe {
        if let Ok(settings) = core.Settings() {
            _ = settings.SetAreDefaultScriptDialogsEnabled(false);
        }
        let handler = ScriptDialogOpeningEventHandler::create(Box::new(|_, args| {
            if let Some(args) = args {
                let mut kind = Default::default();
                args.Kind(&mut kind)?;
                if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD {
                    args.Accept()?;
                }
            }
            Ok(())
        }));
        let mut token = 0;
        if let Err(err) = core.add_ScriptDialogOpening(&handler, &mut token) {
            log::warn!("page: page dialogs stay on: {err}");
        }
        // Links to apps (steam:, zoommtg:, ms-...:) never start the app or ask to: a page in
        // the popup can't reach outside it.
        use webview2_com::LaunchingExternalUriSchemeEventHandler;
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_18;
        use windows::core::Interface;
        if let Ok(core) = core.cast::<ICoreWebView2_18>() {
            let handler = LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    args.SetCancel(true)?;
                    log::info!("page: kept a page from opening an app");
                }
                Ok(())
            }));
            let mut token = 0;
            if let Err(err) = core.add_LaunchingExternalUriScheme(&handler, &mut token) {
                log::warn!("page: pages may open apps: {err}");
            }
        }
    }
}

/// Mutes or unmutes a page, so only the page shown, and pinned pages, make sound.
fn mute(view: &WebView, muted: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_8;
    use windows::core::Interface;
    if let Ok(core) = view.webview().cast::<ICoreWebView2_8>() {
        // SAFETY: a plain WebView2 call on the page's own view.
        unsafe {
            _ = core.SetIsMuted(muted);
        }
    }
}

/// Clips the page's window to round corners, like the panel around it. The launcher draws over
/// its child windows, so the panel can't cover the page's square corners itself. A window is
/// cut along whole pixels, so it keeps every pixel its shape touches, and `smooth_edge` lays the
/// panel's border over the part of each that's outside the curve.
fn round(view: &WebView, bounds: Bounds) {
    let hwnd = view.hwnd();
    let edge = edge_of(bounds);
    // SAFETY: plain calls on the page's own window; the region then belongs to the window.
    unsafe {
        let region = CreateRectRgn(0, 0, 0, 0);
        for &[left, top, right, bottom] in &edge.rects {
            let rect = CreateRectRgn(left as i32, top as i32, right as i32, bottom as i32);
            CombineRgn(Some(region), Some(region), Some(rect), RGN_OR);
            _ = DeleteObject(rect.into());
        }
        // Only the bars themselves: a box round them would show the panel behind the page.
        for [x0, y0, x1, y1, x2, y2, half] in bounds.holes {
            if half > 0.0 {
                let points: Vec<POINT> = crate::shape::capsule(&[(x0, y0), (x1, y1), (x2, y2)], half)
                    .into_iter()
                    .map(|(x, y)| POINT { x: x.round() as i32, y: y.round() as i32 })
                    .collect();
                let hole = CreatePolygonRgn(&points, WINDING);
                CombineRgn(Some(region), Some(region), Some(hole), RGN_DIFF);
                _ = DeleteObject(hole.into());
            }
        }
        SetWindowRgn(hwnd, Some(region), true);
    }
}

/// The page's outline at `bounds`, in its own pixels: the same outline the panel is drawn with,
/// and where it's cut from a taller shape, the band of that shape where the page is.
fn outline(bounds: Bounds) -> (u32, u32, Vec<(f32, f32)>) {
    let (w, h) = (bounds.width.round().max(1.0), bounds.height.round().max(1.0));
    let tall = bounds.shape_height > h + 0.5;
    let (shape_h, top) = if tall { (bounds.shape_height.round(), bounds.shape_top.round()) } else { (h, 0.0) };
    let (start, segments) = crate::shape::outline_corners(w, shape_h, bounds.radii, bounds.smoothing);
    let polygon: Vec<(f32, f32)> =
        crate::shape::points(start, &segments, 24).into_iter().map(|(x, y)| (x, y - top)).collect();
    let polygon = if tall { crate::shape::band(&polygon, 0.0, h) } else { polygon };
    (w as u32, h as u32, polygon)
}

thread_local! {
    /// The last page edge worked out, by where it was, for the views and the corners over them.
    static EDGE: RefCell<Option<EdgeFor>> = const { RefCell::new(None) };
    /// The colour round the page: the panel's border over its fill.
    static EDGE_COLOUR: Cell<(u8, u8, u8, u8)> = const { Cell::new((0, 0, 0, 0)) };
    /// The four windows over the page's corners, their launcher window, and what they show.
    static CORNERS: RefCell<Corners> = RefCell::new(Corners::default());
}

/// A page edge and the place and colour it was worked out for.
type EdgeFor = (Bounds, (u8, u8, u8, u8), Rc<crate::raster::Edge>);

#[derive(Default)]
struct Corners {
    parent: isize,
    windows: Vec<isize>,
    drawn: Option<(Bounds, (u8, u8, u8, u8))>,
}

/// The colour round the page, which its corners' smooth edge fades to: the panel's border
/// where the page meets it.
pub fn set_edge_colour(colour: (u8, u8, u8, u8)) {
    if EDGE_COLOUR.with(|c| c.replace(colour)) != colour {
        ask(Ask::Glow);
    }
}

fn edge_of(bounds: Bounds) -> Rc<crate::raster::Edge> {
    let colour = EDGE_COLOUR.with(Cell::get);
    if let Some(edge) =
        EDGE.with(|e| e.borrow().as_ref().filter(|(b, c, _)| *b == bounds && *c == colour).map(|(_, _, e)| e.clone()))
    {
        return edge;
    }
    let (w, h, polygon) = outline(bounds);
    let (r, g, b, a) = colour;
    let to = |v: u8| f32::from(v) / 255.0;
    let edge = Rc::new(crate::raster::edge(
        &polygon,
        w,
        h,
        crate::raster::Rgba { r: to(r), g: to(g), b: to(b), a: to(a) },
    ));
    EDGE.with(|e| *e.borrow_mut() = Some((bounds, colour, edge.clone())));
    edge
}

/// Lays the page's smooth corners over the page shown, in small see-through windows above it:
/// the page's own window can only be cut along whole pixels, so its curve would show steps.
fn smooth_edge() {
    let shown = SHOWN.with(|s| s.borrow().as_ref().filter(|s| s.visible).map(|s| (s.view.hwnd(), s.bounds)));
    let colour = EDGE_COLOUR.with(Cell::get);
    CORNERS.with(|corners| {
        let mut corners = corners.borrow_mut();
        let Some((view, bounds)) = shown.filter(|_| colour.3 > 0) else {
            if corners.drawn.take().is_some() {
                for &window in &corners.windows {
                    // SAFETY: hiding Oryx's own window.
                    unsafe {
                        _ = ShowWindow(HWND(window as _), SW_HIDE);
                    }
                }
            }
            return;
        };
        // SAFETY: plain calls on the page's own window and Oryx's corner windows over it.
        unsafe {
            let parent = GetParent(view).map(|p| p.0 as isize).unwrap_or_default();
            if parent == 0 {
                return;
            }
            if corners.parent != parent {
                for window in corners.windows.drain(..) {
                    _ = DestroyWindow(HWND(window as _));
                }
                corners.parent = parent;
                corners.drawn = None;
                for _ in 0..4 {
                    match corner_window(parent) {
                        Some(window) => corners.windows.push(window),
                        None => return,
                    }
                }
            }
            if corners.drawn != Some((bounds, colour)) {
                corners.drawn = Some((bounds, colour));
                let edge = edge_of(bounds);
                let (x, y) = (bounds.x.round() as i32, bounds.y.round() as i32);
                for (i, &window) in corners.windows.iter().enumerate() {
                    let window = HWND(window as _);
                    match edge.corners.get(i) {
                        Some((left, top, picture)) => draw_corner(window, x + *left as i32, y + *top as i32, picture),
                        None => _ = ShowWindow(window, SW_HIDE),
                    }
                }
            }
            // Above the page, which may be a view made or swapped in since.
            let count = edge_of(bounds).corners.len();
            for (i, &window) in corners.windows.iter().enumerate() {
                if i < count {
                    _ = SetWindowPos(
                        HWND(window as _),
                        Some(HWND_TOP),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                    );
                }
            }
        }
    });
}

/// A see-through window in the launcher window `parent`, which clicks go through.
fn corner_window(parent: isize) -> Option<isize> {
    thread_local! {
        static REGISTERED: Cell<bool> = const { Cell::new(false) };
    }
    // SAFETY: registering and making a window of Oryx's own.
    unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        if !REGISTERED.with(|r| r.replace(true)) {
            let class = WNDCLASSW {
                lpfnWndProc: Some(corner_proc),
                hInstance: instance.into(),
                lpszClassName: w!("OryxPageCorner"),
                ..Default::default()
            };
            RegisterClassW(&class);
        }
        match CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
            w!("OryxPageCorner"),
            w!(""),
            WS_CHILD | WS_CLIPSIBLINGS,
            0,
            0,
            1,
            1,
            Some(HWND(parent as _)),
            None,
            Some(instance.into()),
            None,
        ) {
            Ok(hwnd) => Some(hwnd.0 as isize),
            Err(err) => {
                log::warn!("page: no corner window: {err}");
                None
            }
        }
    }
}

unsafe extern "system" fn corner_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_NCHITTEST {
        return LRESULT(HTTRANSPARENT as isize);
    }
    // SAFETY: the default handling of every other message.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Puts `picture` in the corner window at `x`, `y` in its launcher window, and shows it.
///
/// # Safety
/// `window` is one of Oryx's corner windows.
unsafe fn draw_corner(window: HWND, x: i32, y: i32, picture: &crate::raster::Picture) {
    let (w, h) = (picture.width as i32, picture.height as i32);
    // SAFETY: a bitmap of Oryx's own, filled within its size, given to its own window.
    unsafe {
        _ = SetWindowPos(window, Some(HWND_TOP), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = CreateCompatibleDC(None);
        let mut bits = std::ptr::null_mut();
        let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
            _ = DeleteDC(dc);
            return;
        };
        // Layered windows take colour already times its alpha.
        let out = std::slice::from_raw_parts_mut(bits as *mut u8, picture.bgra.len());
        for (to, from) in out.as_chunks_mut::<4>().0.iter_mut().zip(picture.bgra.as_chunks::<4>().0) {
            let a = u16::from(from[3]);
            let times = |v: u8| ((u16::from(v) * a + 127) / 255) as u8;
            to.copy_from_slice(&[times(from[0]), times(from[1]), times(from[2]), from[3]]);
        }
        let old = SelectObject(dc, HGDIOBJ(bitmap.0));
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let size = SIZE { cx: w, cy: h };
        let from = POINT { x: 0, y: 0 };
        if let Err(err) = UpdateLayeredWindow(
            window,
            None,
            None,
            Some(&size),
            Some(dc),
            Some(&from),
            Default::default(),
            Some(&blend),
            ULW_ALPHA,
        ) {
            log::warn!("page: couldn't draw a corner: {err}");
        }
        SelectObject(dc, old);
        _ = DeleteObject(bitmap.into());
        _ = DeleteDC(dc);
    }
}

/// The site an address is on: the host's last two labels, or three for names like
/// "bbc.co.uk", so "consent.google.com" and "maps.google.com" are one site.
fn site(url: &str) -> String {
    let host = origin(url).split_once("://").map(|(_, h)| h.to_string()).unwrap_or_default();
    let host = host.split(':').next().unwrap_or_default();
    let labels: Vec<&str> = host.split('.').collect();
    let take = match labels.as_slice() {
        [.., second, last] if last.len() == 2 && second.len() <= 3 && labels.len() >= 3 => 3,
        _ => 2,
    };
    labels[labels.len().saturating_sub(take)..].join(".")
}

/// The scheme, host and port of an address, to tell one site from another (and for the log,
/// without what was searched).
fn origin(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    format!("{}://{}", scheme.to_ascii_lowercase(), host.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preconnects_each_web_site_once() {
        let urls = ["https://www.google.com/search?q=a", "https://WWW.Google.com/maps", "http://example.org/x"]
            .map(String::from);
        let html = preconnect_html(&urls);
        assert_eq!(html.matches("href=\"https://www.google.com\"").count(), 2, "{html}");
        assert_eq!(html.matches("href=\"http://example.org\"").count(), 2, "{html}");
        assert!(html.starts_with("<!doctype html><html><head><link"));
    }

    #[test]
    fn preconnect_skips_other_schemes_and_tag_breakers() {
        let urls = ["file:///C:/x", "kiwix://book/a", "https://evil.com\"><script>"].map(String::from);
        assert_eq!(preconnect_html(&urls), "<!doctype html><html><head></head></html>");
    }
}
