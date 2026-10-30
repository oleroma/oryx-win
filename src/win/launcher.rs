//! The launcher window: an input that appears under the hotkey and hides again.

use super::reveal;
use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Entity, KeyBinding, Subscription, Window, WindowBounds, WindowHandle, WindowKind,
    WindowOptions, actions, div, point, px, size,
};
use gpui_component::input::{Input, InputState};
use gpui_component::{ActiveTheme, Root, Sizable, Theme};
use oryx_win::latency::{LatencyStats, ms};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::time::Duration;
use windows::Win32::Foundation::HWND;

actions!(oryx, [Dismiss]);

const CONTEXT: &str = "Launcher";
/// The window's height in DIPs while it shows only the input.
pub const INPUT_HEIGHT: f32 = 56.0;

pub struct Launcher {
    hwnd: isize,
    input: Entity<InputState>,
    /// Set from show until the first frame is on screen.
    cloaked: bool,
    stats: LatencyStats,
    _subscriptions: Vec<Subscription>,
}

impl Launcher {
    /// Creates the window, hidden, so the hotkey only has to show it.
    pub fn open(cx: &mut App) -> anyhow::Result<(WindowHandle<Root>, Entity<Launcher>)> {
        cx.bind_keys([KeyBinding::new("escape", Dismiss, Some(CONTEXT))]);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.0), px(0.0)),
                size(px(680.0), px(INPUT_HEIGHT)),
            ))),
            titlebar: None,
            focus: false,
            show: false,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            // Never throttle: the window is only ever on screen while the user types into it.
            inactive_frame_interval: None,
            app_id: Some("Oryx".into()),
            ..Default::default()
        };
        let mut launcher = None;
        let handle = cx.open_window(options, |window, cx| {
            let view = cx.new(|cx| Launcher::new(window, cx));
            launcher = Some(view.clone());
            cx.new(|cx| Root::new(view, window, cx))
        })?;
        Ok((handle, launcher.expect("the window builds its view")))
    }

    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hwnd = hwnd_of(window);
        reveal::round_corners(HWND(hwnd as _));
        Theme::sync_system_appearance(Some(window), cx);
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Type an app name"));
        let subscriptions = vec![
            // Clicking anywhere else hides it.
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.hide(window, cx);
                }
            }),
            cx.observe_window_appearance(window, |_, window, cx| Theme::sync_system_appearance(Some(window), cx)),
        ];
        Launcher { hwnd, input, cloaked: false, stats: LatencyStats::default(), _subscriptions: subscriptions }
    }

    pub fn hwnd(&self) -> HWND {
        HWND(self.hwnd as _)
    }

    /// Finishes a show that `reveal::begin_show` started outside any GPUI update: focuses the
    /// input and, when the window was shown cloaked, uncloaks it with the first frame drawn for
    /// this show, so the old frame never flashes.
    pub fn finish_show(&mut self, shown: reveal::Shown, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
        if !shown.cloaked {
            return;
        }
        self.cloaked = true;
        let this = cx.entity().downgrade();
        window.refresh();
        window.on_next_frame(move |_, cx| {
            _ = this.update(cx, |this, _| this.uncloak(shown, "first frame"));
        });
        // Never stay invisible if no frame comes.
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            _ = this.update(cx, |this, _| this.uncloak(shown, "fallback timer"));
        })
        .detach();
    }

    fn uncloak(&mut self, shown: reveal::Shown, by: &str) {
        if !self.cloaked {
            return;
        }
        self.cloaked = false;
        reveal::set_cloaked(self.hwnd(), false);
        let latency = shown.heard.elapsed();
        self.stats.record(latency);
        log::info!(
            "show ({}): {} to visible ({by}), focused: {}; last {}",
            shown.by,
            ms(latency),
            shown.in_front,
            self.stats.summary()
        );
    }

    /// Hides, then resets the input for the next show.
    pub fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !reveal::is_visible(self.hwnd()) {
            return;
        }
        reveal::hide(self.hwnd());
        self.input.update(cx, |input, cx| input.set_value("", window, cx));
    }

    fn dismiss(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        self.hide(window, cx);
    }
}

impl Render for Launcher {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::dismiss))
            .size_full()
            .flex()
            .items_center()
            .px_3()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(Input::new(&self.input).appearance(false).large())
    }
}

fn hwnd_of(window: &Window) -> isize {
    match HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
        _ => panic!("the launcher window has no Win32 handle"),
    }
}
