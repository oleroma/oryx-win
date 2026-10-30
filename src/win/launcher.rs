//! The launcher window: the input, the results under it, and showing and hiding.

use super::catalog::ScanResult;
use super::store::Store;
use super::{launch, reveal};
use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Entity, KeyBinding, MouseButton, RenderImage, ScrollHandle, SharedString, Subscription, Task,
    Window, WindowBounds, WindowHandle, WindowKind, WindowOptions, actions, div, img, point, px, size,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{ActiveTheme, Root, Sizable, Theme};
use oryx_win::apps::{AppEntry, Catalog};
use oryx_win::icons::IconPixels;
use oryx_win::latency::{LatencyStats, ms};
use oryx_win::search::rank;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::Foundation::HWND;

actions!(oryx, [Dismiss, SelectNext, SelectPrevious, TogglePin, OpenSettings]);

const CONTEXT: &str = "Launcher";
/// The window's height in DIPs while it shows only the input.
pub const INPUT_HEIGHT: f32 = 56.0;
const ROW_HEIGHT: f32 = 40.0;
const ICON: f32 = 28.0;
/// Space around the results list and the status line.
const LIST_PADDING: f32 = 6.0;
const STATUS_HEIGHT: f32 = 30.0;

pub struct Launcher {
    hwnd: isize,
    input: Entity<InputState>,
    /// Set from show until the first frame is on screen.
    cloaked: bool,
    stats: LatencyStats,
    catalog: Catalog,
    /// False until the app list is known (cache or first scan); Return waits for it.
    loaded: bool,
    icons: HashMap<String, Arc<RenderImage>>,
    /// Scan results that arrived while the window was up. Applied on hide, so nothing changes
    /// (no icon pops in) while the user looks.
    pending: Vec<ScanResult>,
    /// Results as indexes into the catalog.
    rows: Vec<usize>,
    /// Moved with the arrow keys; None highlights the top match.
    selected: Option<usize>,
    submit_when_loaded: bool,
    status: Option<SharedString>,
    status_timer: Option<Task<()>>,
    /// The tallest the window may be on its monitor, in DIPs.
    max_height: f32,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl Launcher {
    /// Creates the window, hidden, so the hotkey only has to show it.
    pub fn open(
        cached_apps: Option<Vec<AppEntry>>,
        cached_icons: HashMap<String, IconPixels>,
        cx: &mut App,
    ) -> anyhow::Result<(WindowHandle<Root>, Entity<Launcher>)> {
        let input_context = Some("Launcher > Input");
        cx.bind_keys([
            KeyBinding::new("escape", Dismiss, Some(CONTEXT)),
            KeyBinding::new("ctrl-,", OpenSettings, Some(CONTEXT)),
            // In the input's own context, so they win over its cursor keys.
            KeyBinding::new("down", SelectNext, input_context),
            KeyBinding::new("up", SelectPrevious, input_context),
            KeyBinding::new("ctrl-p", TogglePin, input_context),
        ]);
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
            let view = cx.new(|cx| Launcher::new(cached_apps, cached_icons, window, cx));
            launcher = Some(view.clone());
            cx.new(|cx| Root::new(view, window, cx))
        })?;
        Ok((handle, launcher.expect("the window builds its view")))
    }

    fn new(
        cached_apps: Option<Vec<AppEntry>>,
        cached_icons: HashMap<String, IconPixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hwnd = hwnd_of(window);
        reveal::round_corners(HWND(hwnd as _));
        Theme::sync_system_appearance(Some(window), cx);
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Type an app name"));
        let subscriptions = vec![
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.refresh_results(window, cx),
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                _ => {}
            }),
            // Clicking anywhere else hides it.
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.hide(window, cx);
                }
            }),
            cx.observe_window_appearance(window, |_, window, cx| Theme::sync_system_appearance(Some(window), cx)),
        ];
        let loaded = cached_apps.is_some();
        let icons = cached_icons.into_iter().map(|(id, icon)| (id, render_image(icon))).collect();
        let mut this = Launcher {
            hwnd,
            input,
            cloaked: false,
            stats: LatencyStats::default(),
            catalog: Catalog::new(cached_apps.unwrap_or_default()),
            loaded,
            icons,
            pending: Vec::new(),
            rows: Vec::new(),
            selected: None,
            submit_when_loaded: false,
            status: None,
            status_timer: None,
            max_height: 600.0,
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        this.refresh_results(window, cx);
        this
    }

    pub fn hwnd(&self) -> HWND {
        HWND(self.hwnd as _)
    }

    fn visible(&self) -> bool {
        reveal::is_visible(self.hwnd())
    }

    /// The height the window wants for what it shows now, in DIPs.
    pub fn desired_height(&self) -> f32 {
        let mut height = INPUT_HEIGHT;
        if !self.rows.is_empty() {
            height += self.rows.len() as f32 * ROW_HEIGHT + LIST_PADDING * 2.0;
        }
        if self.status.is_some() {
            height += STATUS_HEIGHT;
        }
        height.min(self.max_height)
    }

    /// Resizes the window to fit, when it shows. GPUI applies it before the next frame.
    fn fit(&self, window: &mut Window) {
        if !self.visible() {
            return;
        }
        let height = px(self.desired_height());
        let bounds = window.bounds();
        if (bounds.size.height - height).abs() > px(0.5) {
            window.resize(size(bounds.size.width, height));
        }
    }

    /// New apps or icons from a scan. Held back while the window is up.
    pub fn scanned(&mut self, result: ScanResult, window: &mut Window, cx: &mut Context<Self>) {
        self.pending.push(result);
        if !self.visible() {
            self.apply_pending(window, cx);
        }
    }

    fn apply_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending.is_empty() {
            return;
        }
        for result in std::mem::take(&mut self.pending) {
            match result {
                ScanResult::Apps(apps) => {
                    self.icons.retain(|id, _| apps.iter().any(|a| &a.id == id));
                    self.catalog = Catalog::new(apps);
                    self.loaded = true;
                }
                ScanResult::Icons(icons) => {
                    self.icons.extend(icons.into_iter().map(|(id, icon)| (id, render_image(icon))));
                }
            }
        }
        self.refresh_results(window, cx);
        if std::mem::take(&mut self.submit_when_loaded) {
            self.submit(window, cx);
        }
    }

    fn query(&self, cx: &App) -> String {
        self.input.read(cx).value().trim().to_string()
    }

    fn refresh_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query(cx);
        let store = Store::get(cx);
        self.rows = if query.is_empty() {
            let pins = store.config.pins();
            pins.iter().filter_map(|id| self.catalog.apps.iter().position(|a| &a.id == id)).collect()
        } else {
            let apps = &self.catalog.apps;
            rank(&query, &self.catalog.searchable, |i| store.launches.get(&apps[i].id))
        };
        self.selected = None;
        self.scroll.scroll_to_item(0);
        self.fit(window);
        cx.notify();
    }

    /// The row Return opens: the one picked with the arrows, or else the top match.
    fn highlighted(&self, cx: &App) -> Option<usize> {
        self.selected.or_else(|| (!self.rows.is_empty() && !self.query(cx).is_empty()).then_some(0))
    }

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(1, cx);
    }

    fn select_previous(&mut self, _: &SelectPrevious, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(-1, cx);
    }

    fn move_selection(&mut self, by: isize, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let next = match self.highlighted(cx) {
            Some(at) => (at as isize + by).clamp(0, self.rows.len() as isize - 1) as usize,
            None if by > 0 => 0,
            None => return,
        };
        self.selected = Some(next);
        self.scroll.scroll_to_item(next);
        cx.notify();
    }

    /// Return: the first rule that applies, and exactly one thing.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query(cx);
        if query.is_empty() {
            return;
        }
        // Never treat an app name as a sentence because the list was still loading.
        if !self.loaded {
            self.submit_when_loaded = true;
            return;
        }
        match self.highlighted(cx) {
            Some(row) => self.open_row(row, window, cx),
            None => self.show_status("Add an app to the deck in settings first", window, cx),
        }
    }

    fn open_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(app) = self.rows.get(row).and_then(|&i| self.catalog.apps.get(i)).cloned() else { return };
        // Passes the right to come to front on to the app while Oryx still has it, then hides.
        launch::open(&app.open);
        self.hide(window, cx);
        Store::record_launch(cx, &app.id);
    }

    fn toggle_pin(&mut self, _: &TogglePin, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.selected.or_else(|| self.highlighted(cx)) {
            self.toggle_pin_row(row, window, cx);
        }
    }

    fn toggle_pin_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(app) = self.rows.get(row).and_then(|&i| self.catalog.apps.get(i)).cloned() else { return };
        let pinned = Store::update_config(cx, |config| config.toggle_pin(&app.id));
        let message = if pinned { format!("Pinned {}", app.name) } else { format!("Unpinned {}", app.name) };
        let selected = self.selected;
        // Unpinning from the pins list takes the row away.
        if self.query(cx).is_empty() {
            self.refresh_results(window, cx);
        } else {
            self.selected = selected;
        }
        self.show_status(message, window, cx);
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// A short message under the results, like an Android toast.
    fn show_status(&mut self, text: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        self.status = Some(text.into());
        self.fit(window);
        cx.notify();
        self.status_timer = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            _ = this.update_in(cx, |this, window, cx| {
                this.status = None;
                this.fit(window);
                cx.notify();
            });
        }));
    }

    fn open_settings(&mut self, _: &OpenSettings, window: &mut Window, cx: &mut Context<Self>) {
        self.hide(window, cx);
        super::open_settings(cx);
    }

    /// Finishes a show that `reveal::begin_show` started outside any GPUI update: focuses the
    /// input and, when the window was shown cloaked, uncloaks it with the first frame drawn for
    /// this show, so the old frame never flashes.
    pub fn finish_show(&mut self, shown: reveal::Shown, window: &mut Window, cx: &mut Context<Self>) {
        self.max_height = shown.max_height;
        self.fit(window);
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
        self.status = None;
        self.status_timer = None;
        self.submit_when_loaded = false;
        self.apply_pending(window, cx);
        self.refresh_results(window, cx);
    }

    fn dismiss(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        self.hide(window, cx);
    }
}

impl Render for Launcher {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let highlighted = self.highlighted(cx);
        let pins = Store::get(cx).config.pins();
        let rows = self.rows.iter().enumerate().map(|(row, &index)| {
            let app = &self.catalog.apps[index];
            let on = highlighted == Some(row);
            let icon = match self.icons.get(&app.id) {
                Some(image) => img(image.clone()).size(px(ICON)).into_any_element(),
                None => div()
                    .size(px(ICON))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.0))
                    .bg(theme.border)
                    .child(app.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default())
                    .into_any_element(),
            };
            div()
                .id(row)
                .h(px(ROW_HEIGHT))
                .flex_none()
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .rounded(px(8.0))
                .when(on, |row| row.bg(theme.accent).text_color(theme.accent_foreground))
                .child(icon)
                .child(div().flex_1().truncate().child(app.name.clone()))
                .when(pins.contains(&app.id), |row| row.child(div().text_xs().opacity(0.7).child("📌")))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| this.open_row(row, window, cx)),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, window, cx| this.toggle_pin_row(row, window, cx)),
                )
        });
        div()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::dismiss))
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_previous))
            .on_action(cx.listener(Self::toggle_pin))
            .on_action(cx.listener(Self::open_settings))
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                div()
                    .h(px(INPUT_HEIGHT))
                    .flex_none()
                    .flex()
                    .items_center()
                    .px_3()
                    .child(Input::new(&self.input).appearance(false).large()),
            )
            .when(!self.rows.is_empty(), |this| {
                this.child(
                    div()
                        .id("results")
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .px(px(LIST_PADDING))
                        .py(px(LIST_PADDING))
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .children(rows),
                )
            })
            .when_some(self.status.clone(), |this, status| {
                this.child(
                    div()
                        .h(px(STATUS_HEIGHT))
                        .flex_none()
                        .flex()
                        .items_center()
                        .px_4()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(status),
                )
            })
    }
}

/// Wraps icon pixels for GPUI, which draws BGRA with straight alpha.
fn render_image(icon: IconPixels) -> Arc<RenderImage> {
    let buffer = image::RgbaImage::from_raw(icon.width, icon.height, icon.bgra).unwrap_or_default();
    Arc::new(RenderImage::new([image::Frame::new(buffer)]))
}

fn hwnd_of(window: &Window) -> isize {
    match HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
        _ => panic!("the launcher window has no Win32 handle"),
    }
}
