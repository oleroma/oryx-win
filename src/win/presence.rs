//! Presence on Windows: a thread that looks through the camera for a face when nobody has typed
//! or moved the mouse for a few seconds, dims the screen soon after you've gone, locks the PC a
//! little later, and takes the dim away when you're back. The deciding is in
//! `oryx_win::presence`; this is the camera, Windows' own face detector, and the screen.

use super::camera::{Camera, Kind};
use oryx_win::presence::{Action, Presence, Rules, Seen, State};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::FaceAnalysis::FaceDetector;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_SWITCHDESKTOP, OpenInputDesktop, SwitchDesktop,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::INFINITE;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

/// What presence is set to: its rules, the camera, and whether to keep the screen on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setup {
    pub rules: Rules,
    pub camera: Kind,
    pub awake: bool,
}

impl Setup {
    pub fn from(config: &oryx_win::config::Config) -> Option<Setup> {
        Some(Setup {
            rules: config.presence()?,
            camera: Kind::parse(config.presence_camera()),
            awake: config.presence_awake(),
        })
    }
}

static SETUP: Mutex<Option<Setup>> = Mutex::new(None);
static STARTED: std::sync::Once = std::sync::Once::new();
static STATUS: Mutex<String> = Mutex::new(String::new());
static VERSION: AtomicU64 = AtomicU64::new(0);

/// How often the camera's newest frame is looked at while it's on.
const LOOK_EVERY: Duration = Duration::from_millis(250);
/// How often the thread wakes while the camera is off.
const IDLE_EVERY: Duration = Duration::from_millis(1000);
/// After the camera fails, how long before trying again.
const RETRY_AFTER: Duration = Duration::from_secs(30);

/// Turns presence on, off, or to new settings. The thread starts with the first call that turns
/// it on, and sleeps once a second while it's off.
pub fn set(setup: Option<Setup>) {
    *SETUP.lock().unwrap() = setup;
    if setup.is_some() {
        STARTED.call_once(|| {
            std::thread::Builder::new().name("presence".into()).spawn(run).expect("presence thread");
        });
    } else {
        set_status(String::new());
    }
}

/// What presence is doing now, for Settings; empty while it's off.
pub fn status() -> String {
    STATUS.lock().unwrap().clone()
}

/// Goes up each time the status changes.
pub fn version() -> u64 {
    VERSION.load(Ordering::Relaxed)
}

fn set_status(text: String) {
    let mut status = STATUS.lock().unwrap();
    if *status != text {
        *status = text;
        VERSION.fetch_add(1, Ordering::Relaxed);
    }
}

/// Milliseconds since the last key press or mouse move, anywhere in this session.
fn idle_ms() -> u64 {
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        return 0;
    }
    unsafe { GetTickCount() }.wrapping_sub(info.dwTime) as u64
}

/// Whether the PC is locked (or on another secure screen): the desktop that gets input then
/// isn't one this session can switch to.
fn locked() -> bool {
    match unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_SWITCHDESKTOP) } {
        Ok(desk) => {
            let switchable = unsafe { SwitchDesktop(desk) }.is_ok();
            unsafe { _ = CloseDesktop(desk) };
            !switchable
        }
        Err(_) => true,
    }
}

/// Windows' own face detector, on a frame in a format it takes.
fn has_face(detector: &FaceDetector, frame: &SoftwareBitmap) -> windows::core::Result<bool> {
    let format = frame.BitmapPixelFormat()?;
    let frame = if FaceDetector::IsBitmapPixelFormatSupported(format)? {
        frame.clone()
    } else {
        SoftwareBitmap::Convert(frame, BitmapPixelFormat::Gray8)?
    };
    Ok(detector.DetectFacesAsync(&frame)?.join()?.Size()? > 0)
}

fn run() {
    unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) };
    let started = Instant::now();
    let mut presence = Presence::default();
    let mut camera: Option<Camera> = None;
    let mut detector: Option<FaceDetector> = None;
    let mut failed: Option<(Instant, String)> = None;
    let mut dim = Dim::default();
    let mut last_seen: Option<bool> = None;
    loop {
        let Some(setup) = *SETUP.lock().unwrap() else {
            camera = None;
            dim.clear();
            presence = Presence::default();
            failed = None;
            pump(IDLE_EVERY);
            continue;
        };
        if camera.as_ref().is_some_and(|cam| cam.kind != setup.camera) {
            camera = None;
        }
        let now = started.elapsed().as_millis() as u64;
        let seen = match (&camera, &detector) {
            (Some(cam), Some(detector)) => match cam.latest() {
                Some(frame) => match has_face(detector, &frame) {
                    Ok(true) => Seen::Face,
                    Ok(false) => Seen::NoFace,
                    Err(err) => {
                        log::warn!("presence: face detector: {err}");
                        Seen::Nothing
                    }
                },
                None => Seen::Nothing,
            },
            _ => Seen::Nothing,
        };
        if seen != Seen::Nothing && last_seen != Some(seen == Seen::Face) {
            last_seen = Some(seen == Seen::Face);
            log::info!("presence: {}", if seen == Seen::Face { "face" } else { "no face" });
        }
        let step = presence.step(now, idle_ms(), locked(), seen, &setup.rules);
        match step.action {
            Some(Action::Dim) => {
                log::info!("presence: away, dimming");
                dim.show();
            }
            Some(Action::Undim) => {
                log::info!("presence: back");
                dim.clear();
            }
            Some(Action::Lock) => {
                log::info!("presence: away, locking");
                dim.clear();
                if let Err(err) = unsafe { LockWorkStation() } {
                    log::warn!("presence: couldn't lock: {err}");
                }
            }
            None => {}
        }
        if setup.awake && presence.keep_awake(now, &setup.rules) {
            // Counts as use for the screen's own off timer, like a video playing.
            unsafe { SetThreadExecutionState(ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED) };
        }
        if step.camera && camera.is_none() && failed.as_ref().is_none_or(|(at, _)| at.elapsed() >= RETRY_AFTER) {
            if detector.is_none() {
                detector = FaceDetector::CreateAsync()
                    .and_then(|op| op.join())
                    .inspect_err(|err| {
                        log::warn!("presence: no face detector: {err}");
                    })
                    .ok();
            }
            match Camera::open(setup.camera) {
                Ok(cam) => {
                    camera = Some(cam);
                    failed = None;
                }
                Err(err) => {
                    log::warn!("presence: {err:#}");
                    failed = Some((Instant::now(), format!("{err:#}")));
                }
            }
        } else if !step.camera && camera.is_some() {
            camera = None;
            last_seen = None;
        }
        set_status(match (&failed, presence.state()) {
            (Some((_, err)), _) => format!("Camera not available: {err}. Trying again soon."),
            (None, State::Active) => "On. You're using the PC, so the camera is off.".into(),
            (None, State::Here) if camera.is_some() => "Looking for you.".into(),
            (None, State::Here) => "Sees you. The camera rests a few seconds between looks.".into(),
            (None, State::Dimmed) => "Can't see you, so the screen is dimmed.".into(),
            (None, State::Locked) => "Locked. The camera is off until you unlock.".into(),
        });
        pump(if camera.is_some() || dim.fading() { LOOK_EVERY } else { IDLE_EVERY });
    }
}

/// Waits this long while handling the dim window's messages.
fn pump(wait: Duration) {
    let until = Instant::now() + wait;
    loop {
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe {
                _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        let ms = (left.as_millis() as u32).min(INFINITE - 1);
        unsafe { MsgWaitForMultipleObjects(None, false, ms, QS_ALLINPUT) };
    }
}

/// The dim: a black, see-through window over every screen that clicks and keys pass through.
#[derive(Default)]
struct Dim {
    hwnd: Option<HWND>,
    shown: Option<Instant>,
}

/// How dark the dim gets, out of 255.
const DIM_ALPHA: u8 = 190;
/// How long it takes to darken.
const DIM_FADE: Duration = Duration::from_millis(1500);

unsafe extern "system" fn dim_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            fade_step(hwnd);
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

static FADE_START: Mutex<Option<Instant>> = Mutex::new(None);

fn fade_step(hwnd: HWND) {
    let Some(start) = *FADE_START.lock().unwrap() else { return };
    let t = (start.elapsed().as_secs_f32() / DIM_FADE.as_secs_f32()).min(1.0);
    let alpha = (DIM_ALPHA as f32 * t) as u8;
    unsafe { _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA) };
    if t >= 1.0 {
        unsafe { _ = KillTimer(Some(hwnd), 1) };
    }
}

impl Dim {
    fn window(&mut self) -> Option<HWND> {
        if let Some(hwnd) = self.hwnd {
            return Some(hwnd);
        }
        let instance = unsafe { GetModuleHandleW(None) }.ok()?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(dim_proc),
            hInstance: instance.into(),
            lpszClassName: w!("OryxWin.Dim"),
            hbrBackground: HBRUSH(unsafe { GetStockObject(BLACK_BRUSH) }.0),
            ..Default::default()
        };
        unsafe { RegisterClassW(&class) };
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("OryxWin.Dim"),
                w!("Oryx dim"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance.into()),
                None,
            )
        }
        .inspect_err(|err| log::warn!("presence: no dim window: {err}"))
        .ok()?;
        self.hwnd = Some(hwnd);
        Some(hwnd)
    }

    fn show(&mut self) {
        let Some(hwnd) = self.window() else { return };
        let (x, y, w, h) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )
        };
        *FADE_START.lock().unwrap() = Some(Instant::now());
        self.shown = Some(Instant::now());
        unsafe {
            _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA);
            _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            SetTimer(Some(hwnd), 1, 30, None);
        }
    }

    fn clear(&mut self) {
        if let Some(hwnd) = self.hwnd
            && self.shown.take().is_some()
        {
            *FADE_START.lock().unwrap() = None;
            unsafe {
                _ = KillTimer(Some(hwnd), 1);
                _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    fn fading(&self) -> bool {
        self.shown.is_some_and(|at| at.elapsed() < DIM_FADE)
    }
}
