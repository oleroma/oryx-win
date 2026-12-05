//! The settings window: Oryx's options and the deck editor. Every change is saved at once.

use super::shell::{Shell, ShellEvent};
use super::store::{self, Store};
use super::{ai, autostart, kiwix, paths};
use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Global, PathPromptOptions, SharedString, TitlebarOptions, WeakEntity, Window, WindowBounds,
    WindowHandle, WindowKind, WindowOptions, div, px, size,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::popover::Popover;
use gpui_component::radio::{Radio, RadioGroup};
use gpui_component::setting::{NumberFieldOptions, SettingField, SettingGroup, SettingItem, SettingPage, Settings};
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use gpui_component::{ActiveTheme, Root, Sizable, h_flex, v_flex};
use gpui_component::{Disableable, Icon, IconName};
use oryx_win::config::{
    AiGpus, AiLoad, AsYouType, Choice, Config, ShowOn, SpaceTaps, StayOpen, Theme, TrayDoubleClick,
};
use oryx_win::deck::{self, Deck, DeckItem, ItemKind};
use oryx_win::hotkey::Hotkey;
use oryx_win::remap::{IfRunning, RemapEntry};
use oryx_win::shellcmd::Shell as CommandShell;

mod ai_page;
mod deck_page;
mod keyboard_page;
mod look_page;
mod sources_page;

use self::deck_page::*;
pub use self::keyboard_page::recorded;

/// The open settings window, so a second open brings it to front.
struct OpenWindow(WindowHandle<Root>);

impl Global for OpenWindow {}

/// Whether the settings window is open.
pub fn is_open(cx: &mut App) -> bool {
    let Some(OpenWindow(handle)) = cx.try_global::<OpenWindow>() else { return false };
    let handle = *handle;
    handle.update(cx, |_, _, _| ()).is_ok()
}

/// Opens the settings window, or brings it to front; `item` opens that deck item's editor.
pub fn open(item: Option<String>, cx: &mut App) {
    if let Some(OpenWindow(handle)) = cx.try_global::<OpenWindow>() {
        let handle = *handle;
        let shown = handle.update(cx, |root, window, cx| {
            if let Some(view) = root.view().clone().downcast::<SettingsWindow>().ok()
                && item.is_some()
            {
                view.update(cx, |view, cx| {
                    view.selected = item.clone();
                    cx.notify();
                });
            }
            window.activate_window();
        });
        if shown.is_ok() {
            return;
        }
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(900.0), px(660.0)), cx))),
        titlebar: Some(TitlebarOptions { title: Some("Oryx settings".into()), ..Default::default() }),
        focus: true,
        show: true,
        kind: WindowKind::Normal,
        app_id: Some("Oryx".into()),
        ..Default::default()
    };
    match cx.open_window(options, |window, cx| {
        store::apply_theme(Some(window), cx);
        let view = cx.new(|cx| SettingsWindow::new(item, window, cx));
        cx.new(|cx| Root::new(view, window, cx))
    }) {
        Ok(handle) => cx.set_global(OpenWindow(handle)),
        Err(err) => log::warn!("settings: couldn't open the window: {err:#}"),
    }
}

pub struct SettingsWindow {
    /// The deck item being edited, by id.
    selected: Option<String>,
    /// The hotkey as typed so far; saved once it reads as a hotkey.
    hotkey_draft: String,
    /// While an item is dragged: its id, and the gap it would drop into (row, place in the row).
    dragging: Option<String>,
    slot: Option<(usize, usize)>,
    /// The remap side waiting for a shortcut to be pressed: (place in the list, the "to" side).
    recording: Option<(usize, bool)>,
    /// Says why the last recorded shortcut wasn't taken.
    remap_note: Option<&'static str>,
    /// The search box of the app checklist that's open; one is open at a time.
    app_search: gpui::Entity<InputState>,
    /// A Hugging Face model name typed to download, like `unsloth/Qwen3-8B-GGUF:Q4_K_M`.
    model_draft: String,
    /// The AI page's list of models to download, opened with its + button.
    show_downloads: bool,
    /// What's typed to search the Kiwix catalog, and the language to search in ("" for all).
    source_query: String,
    source_lang: String,
    /// The glow's sliders on the Look page, in `GLOW_KNOBS` order, and when its preview began.
    glow_sliders: Vec<gpui::Entity<SliderState>>,
    corner_sliders: Vec<gpui::Entity<SliderState>>,
    /// The liquid's sliders on the Animation page, in `goo::KNOBS` order.
    goo_sliders: Vec<gpui::Entity<SliderState>>,
    glow_since: std::time::Instant,
}

/// The glow's settings: key, title, description, range and step, and how a style holds each
/// (as the setting's number, which is percent for all but the depth).
struct GlowKnob {
    key: &'static str,
    title: &'static str,
    description: &'static str,
    min: f32,
    max: f32,
    get: fn(&oryx_win::glow::Style) -> f32,
    set: fn(&mut oryx_win::glow::Style, f32),
}

/// The corners' settings, as sliders: key, title, description, range, unit, and the setting now.
struct CornerKnob {
    key: &'static str,
    title: &'static str,
    description: &'static str,
    min: f32,
    max: f32,
    unit: &'static str,
    get: fn(&Config) -> f32,
}

/// The first four are the corners', the next four the deck icons', the last two the edge's
/// shadow.
const CORNER_KNOBS: [CornerKnob; 10] = [
    CornerKnob {
        key: "panelRadius",
        title: "Panel corners",
        description: "With corners rounded by hand: how round the launcher's and the popup's corners are. You can \
                      also drag a corner: toward the middle rounds it more. Double-click a corner to set it back.",
        min: oryx_win::config::PANEL_RADIUS_MIN as f32,
        max: 120.0,
        unit: " px",
        get: Config::panel_radius,
    },
    CornerKnob {
        key: "panelSmoothing",
        title: "Panel corner blend",
        description: "How the panels' corners blend into their sides: none is a plain quarter circle, more is a \
                      smoother curve with no visible seam where it begins.",
        min: 0.0,
        max: 100.0,
        unit: "%",
        get: |config| config.panel_smoothing() * 100.0,
    },
    CornerKnob {
        key: "sideButtonRadius",
        title: "Button corners",
        description: "How round the outer corners of the side buttons and the handles' plates are; half their height \
                      or more makes a half pill.",
        min: 0.0,
        max: 40.0,
        unit: " px",
        get: Config::side_button_radius,
    },
    CornerKnob {
        key: "cornerSmoothing",
        title: "Button corner blend",
        description: "How the buttons' and plates' corners blend into their sides.",
        min: 0.0,
        max: 100.0,
        unit: "%",
        get: |config| config.corner_smoothing() * 100.0,
    },
    CornerKnob {
        key: "tileSize",
        title: "Icon tiles",
        description: "How big the tiles behind the deck's icons are.",
        min: 20.0,
        max: 64.0,
        unit: " px",
        get: Config::tile_size,
    },
    CornerKnob {
        key: "tileRoom",
        title: "Room around tiles",
        description: "The room around each tile in its cell; the chosen item's highlight fills it, following the tile's \
                      shape.",
        min: 0.0,
        max: 24.0,
        unit: " px",
        get: Config::tile_room,
    },
    CornerKnob {
        key: "tileRadius",
        title: "Tile corners",
        description: "How round the tiles are, as a share of their side: all the way up makes circles.",
        min: 0.0,
        max: 50.0,
        unit: "%",
        get: |config| config.tile_radius() * 100.0,
    },
    CornerKnob {
        key: "tileSmoothing",
        title: "Tile corner blend",
        description: "How the tiles' corners blend into their sides.",
        min: 0.0,
        max: 100.0,
        unit: "%",
        get: |config| config.tile_smoothing() * 100.0,
    },
    CornerKnob {
        key: "edgeShadow",
        title: "Edge shadow",
        description: "How dark the shade inside the panels' edges is; deck icons near a round corner fade into it.",
        min: 0.0,
        max: 100.0,
        unit: "%",
        get: |config| config.edge_shadow() * 100.0,
    },
    CornerKnob {
        key: "edgeShadowDepth",
        title: "Edge shadow depth",
        description: "How far in from the edge the shade reaches, and how gradually icons fade into it.",
        min: 2.0,
        max: 60.0,
        unit: " px",
        get: |config| config.edge_shadow_depth(),
    },
];

const GLOW_KNOBS: [GlowKnob; 5] = [
    GlowKnob {
        key: "glowBrightness",
        title: "Brightness",
        description: "How bright the light is; all the way down turns the glow off.",
        min: 0.0,
        max: 100.0,
        get: |s| s.brightness * 100.0,
        set: |s, v| s.brightness = v / 100.0,
    },
    GlowKnob {
        key: "glowDepth",
        title: "Depth",
        description: "How far the light reaches in from the rim, in pixels.",
        min: oryx_win::glow::Style::DEPTH_MIN,
        max: oryx_win::glow::Style::DEPTH_MAX,
        get: |s| s.depth,
        set: |s, v| s.depth = v,
    },
    GlowKnob {
        key: "glowShimmer",
        title: "Shimmer",
        description: "How unevenly the light burns in the chosen tab's frame, lit by a liquid that Tab and switching stir and swirl.",
        min: 0.0,
        max: 100.0,
        get: |s| s.shimmer * 100.0,
        set: |s, v| s.shimmer = v / 100.0,
    },
    GlowKnob {
        key: "glowFlicker",
        title: "Flicker",
        description: "How unevenly the light burns along the rim: brighter and dimmer patches drifting slowly, like a low \
                      fire.",
        min: 0.0,
        max: 100.0,
        get: |s| s.flicker * 100.0,
        set: |s, v| s.flicker = v / 100.0,
    },
    GlowKnob {
        key: "glowBurn",
        title: "Edge burn",
        description: "How hot the line right at the rim burns, from none to white hot.",
        min: 0.0,
        max: 100.0,
        get: |s| s.burn * 100.0,
        set: |s, v| s.burn = v / 100.0,
    },
];

/// The glow as its sliders stand now, moved or not yet saved.
fn slider_style(sliders: &[gpui::Entity<SliderState>], cx: &App) -> oryx_win::glow::Style {
    let mut style = Store::get(cx).config.glow_style();
    for (knob, slider) in GLOW_KNOBS.iter().zip(sliders) {
        (knob.set)(&mut style, slider.read(cx).value().start());
    }
    style.clamped()
}

impl SettingsWindow {
    fn new(selected: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_appearance(window, |_, window, cx| store::apply_theme(Some(window), cx)).detach();
        let app_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search apps"));
        // The list under the search box filters as you type.
        cx.subscribe(&app_search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.refresh_windows();
            }
        })
        .detach();
        // The Sources page opens on the newest English books, until something else is searched.
        if kiwix::state().catalog.is_none() {
            kiwix::search_catalog(String::new(), "eng".into());
        }
        Self::watch_server(cx);
        let glow_sliders = Self::glow_sliders(cx);
        let corner_sliders = Self::corner_sliders(cx);
        let goo_sliders = Self::goo_sliders(cx);
        SettingsWindow {
            glow_sliders,
            corner_sliders,
            goo_sliders,
            glow_since: std::time::Instant::now(),
            model_draft: String::new(),
            show_downloads: false,
            source_query: String::new(),
            source_lang: "eng".into(),
            selected,
            hotkey_draft: Store::get(cx).config.hotkey_text(),
            dragging: None,
            slot: None,
            recording: None,
            remap_note: None,
            app_search,
        }
    }

    /// The AI page shows the model server as it is: looked at every couple of seconds while open.
    fn watch_server(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut seen = (ai::version(), kiwix::version());
            loop {
                let setup = cx.update(|cx| ai::Setup::from(&Store::get(cx).config));
                ai::look(setup);
                cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
                if this.upgrade().is_none() {
                    break;
                }
                let now = (ai::version(), kiwix::version());
                if now != seen {
                    seen = now;
                    cx.update(|cx| cx.refresh_windows());
                }
            }
        })
        .detach();
    }

    /// The glow's sliders: the preview follows a slider as it moves; the setting is saved once it's let go.
    fn glow_sliders(cx: &mut Context<Self>) -> Vec<gpui::Entity<SliderState>> {
        let style = Store::get(cx).config.glow_style();
        GLOW_KNOBS
            .iter()
            .map(|knob| {
                let slider = cx.new(|_| {
                    SliderState::new().max(knob.max).min(knob.min).step(1.0).default_value((knob.get)(&style).round())
                });
                // The preview follows the slider as it moves; the setting is saved once it's let go.
                let key = knob.key;
                cx.subscribe(&slider, move |_, _, event: &SliderEvent, cx| match event {
                    SliderEvent::Change(_) => cx.notify(),
                    SliderEvent::Release(value) => {
                        let value = value.start().round().max(0.0) as u64;
                        save(cx, |config| config.set_number(key, value));
                    }
                })
                .detach();
                slider
            })
            .collect()
    }

    /// The corners' sliders, saved as they move so the launcher, if it shows, follows.
    fn corner_sliders(cx: &mut Context<Self>) -> Vec<gpui::Entity<SliderState>> {
        CORNER_KNOBS
            .iter()
            .map(|knob| {
                let now = (knob.get)(&Store::get(cx).config).round();
                let slider = cx.new(|_| SliderState::new().max(knob.max).min(knob.min).step(1.0).default_value(now));
                // Saved as it moves, so the launcher, if it shows, follows.
                let (key, get) = (knob.key, knob.get);
                cx.subscribe(&slider, move |_, _, event: &SliderEvent, cx| {
                    let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                    let value = value.start().round().max(0.0) as u64;
                    if get(&Store::get(cx).config).round() as u64 != value {
                        save(cx, |config| config.set_number(key, value));
                    }
                    cx.notify();
                })
                .detach();
                slider
            })
            .collect()
    }

    /// The liquid's sliders, saved as they move so the launcher's liquid, if it shows, follows.
    fn goo_sliders(cx: &mut Context<Self>) -> Vec<gpui::Entity<SliderState>> {
        let physics = Store::get(cx).config.goo_physics();
        oryx_win::goo::KNOBS
            .iter()
            .map(|knob| {
                let now = (knob.get)(&physics).round();
                let slider = cx.new(|_| SliderState::new().max(knob.max).min(knob.min).step(1.0).default_value(now));
                // Saved as it moves, so the launcher's liquid, if it shows, follows.
                let key = knob.key;
                cx.subscribe(&slider, move |_, _, event: &SliderEvent, cx| {
                    let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                    let value = value.start().round() as i64;
                    if Store::get(cx).config.signed_of(key) != Some(value) {
                        save(cx, |config| config.set_signed(key, value));
                    }
                    cx.notify();
                })
                .detach();
                slider
            })
            .collect()
    }
}

/// Saves a config change and redraws the windows that show it.
fn save(cx: &mut App, f: impl FnOnce(&mut Config)) {
    Store::update_config(cx, f);
    cx.refresh_windows();
}

/// The deck as saved, or the default one when the config has none yet.
fn current_deck(cx: &App) -> Deck {
    let store = Store::get(cx);
    store.config.deck().unwrap_or_else(|| default_deck(cx))
}

fn default_deck(cx: &App) -> Deck {
    let apps = &Store::get(cx).apps;
    deck::default_deck(|name| apps.iter().find(|(_, n)| n.eq_ignore_ascii_case(name)).map(|(id, _)| id.clone()))
}

fn save_deck(cx: &mut App, deck: &Deck) {
    save(cx, |config| config.set_deck(deck));
}

type View = WeakEntity<SettingsWindow>;

fn selected(view: &View, cx: &App) -> Option<String> {
    view.upgrade().and_then(|view| view.read(cx).selected.clone())
}

fn select(view: &View, id: Option<String>, cx: &mut App) {
    if let Some(view) = view.upgrade() {
        view.update(cx, |view, cx| {
            view.selected = id;
            cx.notify();
        });
    }
}

/// A field of the selected item, for showing in the editor.
fn item_value(view: &View, cx: &App, get: impl Fn(&DeckItem) -> String) -> SharedString {
    let Some(id) = selected(view, cx) else { return SharedString::default() };
    current_deck(cx).items.iter().find(|item| item.id == id).map(|item| get(item).into()).unwrap_or_default()
}

/// Changes the selected item and saves the deck.
fn edit_selected(view: &View, cx: &mut App, change: impl FnOnce(&mut DeckItem)) {
    let Some(id) = selected(view, cx) else { return };
    let mut deck = current_deck(cx);
    if let Some(item) = deck.items.iter_mut().find(|item| item.id == id) {
        change(item);
        save_deck(cx, &deck);
    }
}

fn options<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<(SharedString, SharedString)> {
    pairs
        .into_iter()
        .map(|(value, label)| (SharedString::from(value.to_string()), SharedString::from(label.to_string())))
        .collect()
}

fn switch(title: &str, description: &str, get: fn(&Config) -> bool, key: &'static str) -> SettingItem {
    SettingItem::new(
        title.to_string(),
        SettingField::switch(
            move |cx: &App| get(&Store::get(cx).config),
            move |on, cx: &mut App| save(cx, |config| config.set_flag(key, on)),
        ),
    )
    .description(description.to_string())
}

/// A dropdown of numbers for the setting `key`, shown with their labels.
fn number_choice(
    title: &str,
    description: &str,
    choices: &[(&'static str, &'static str)],
    get: fn(&Config) -> u64,
    key: &'static str,
) -> SettingItem {
    SettingItem::new(
        title.to_string(),
        SettingField::dropdown(
            options(choices.iter().copied()),
            move |cx: &App| get(&Store::get(cx).config).to_string().into(),
            move |value: SharedString, cx: &mut App| {
                if let Ok(value) = value.parse() {
                    save(cx, |config| config.set_number(key, value));
                }
            },
        ),
    )
    .description(description.to_string())
}

/// A part's own gap as its dropdown shows it: 1000 when it takes the common one.
fn own_gap(config: &Config, key: &str) -> u64 {
    match config.number_of(key) {
        Some(gap) if gap <= oryx_win::config::GAP_MAX => gap,
        _ => 1000,
    }
}

fn button_item(id: &'static str, label: &'static str, on_click: fn(&mut App)) -> Button {
    Button::new(id).label(label).small().outline().on_click(move |_, _, cx| on_click(cx))
}

impl SettingsWindow {
    fn general_page(&self, view: &View) -> SettingPage {
        let draft = view.clone();
        let typed = view.clone();
        let hotkey = SettingItem::new(
            "Hotkey",
            SettingField::input(
                move |cx: &App| draft.upgrade().map(|v| v.read(cx).hotkey_draft.clone().into()).unwrap_or_default(),
                move |text: SharedString, cx: &mut App| {
                    if let Some(view) = typed.upgrade() {
                        view.update(cx, |view, _| view.hotkey_draft = text.to_string());
                    }
                    if let Some(hotkey) = Hotkey::parse(&text)
                        && hotkey != Store::get(cx).config.hotkey()
                    {
                        save(cx, |config| config.set_hotkey_text(&text));
                        cx.global::<Shell>().set_hotkey(hotkey);
                        log::info!("settings: hotkey is now {hotkey}");
                    }
                },
            ),
        )
        .description(
            "Shows the launcher. Type it like Alt+Space or Ctrl+Shift+K; it applies as soon as it reads as one.",
        );
        let login = SettingItem::new(
            "Start at login",
            SettingField::switch(
                |cx: &App| Store::get(cx).config.autostart(),
                |on, cx: &mut App| {
                    save(cx, |config| config.set_autostart(on));
                    autostart::sync(on);
                    cx.global::<Shell>().set_autostart_checked(on);
                },
            ),
        )
        .description("Starts Oryx hidden in the tray when you sign in.");
        let mut shells = vec![("", "Automatic: PowerShell 7, else Windows PowerShell")];
        shells.extend(CommandShell::ALL.iter().map(|s| (s.key(), s.label())));
        let shell = SettingItem::new(
            "Shell",
            SettingField::dropdown(
                options(shells),
                |cx: &App| Store::get(cx).config.shell().map(|s| s.key()).unwrap_or_default().into(),
                |value: SharedString, cx: &mut App| save(cx, |config| config.set_text("shell", &value)),
            ),
        )
        .description("Runs !commands and Terminal items.");
        let stores: Vec<(String, String)> = std::iter::once((String::new(), "From your Windows region".to_string()))
            .chain(deck::amazon_stores().into_iter().map(|d| (d.to_string(), format!("amazon.{d}"))))
            .collect();
        let amazon = SettingItem::new(
            "Amazon store",
            SettingField::scrollable_dropdown(
                stores.iter().map(|(v, l)| (v.clone().into(), l.clone().into())).collect(),
                |cx: &App| Store::get(cx).config.amazon().unwrap_or_default().into(),
                |value: SharedString, cx: &mut App| save(cx, |config| config.set_text("amazon", &value)),
            ),
        )
        .description("Where Amazon searches go.");
        let tray = SettingItem::new(
            "Double-click on the tray icon",
            SettingField::dropdown(
                options([("settings", "Opens settings"), ("launcher", "Opens the launcher")]),
                |cx: &App| Store::get(cx).config.tray_double_click().key().into(),
                |value: SharedString, cx: &mut App| {
                    save(cx, |config| config.set_choice(TrayDoubleClick::parse(&value)))
                },
            ),
        )
        .description("A single click always opens the launcher.");
        SettingPage::new("General").group(SettingGroup::new().items([hotkey, login, tray, shell, amazon]))
    }

    fn search_page(&self) -> SettingPage {
        let rescan = SettingItem::new(
            "Apps",
            SettingField::render(|_, _, _| {
                button_item("rescan", "Rescan apps", |_| super::shell::send(ShellEvent::Rescan))
            }),
        )
        .description("Oryx looks for new apps by itself; this looks now.");
        SettingPage::new("Search").group(SettingGroup::new().items([
            switch(
                "Shortcuts",
                "Lock, Sleep, Play/Pause, volume and other Windows buttons as matches.",
                Config::shortcuts,
                "shortcuts",
            ),
            switch(
                "Search suggestions",
                "Google's suggestions under the matches. This sends what you type to Google.",
                Config::suggestions,
                "suggestions",
            ),
            switch(
                "Suggestions only when nothing matches",
                "Keeps suggestions out of the way while apps match.",
                Config::suggestions_when_no_match,
                "suggestionsWhenNoMatch",
            ),
            switch(
                "\"Search Settings for\" row",
                "A row that copies the text and opens Settings, to paste into its search box.",
                Config::settings_search_row,
                "settingsSearchRow",
            ),
            SettingItem::new(
                "Currency conversion",
                SettingField::switch(
                    |cx: &App| Store::get(cx).config.currency_conversion(),
                    |on, cx: &mut App| {
                        save(cx, |config| config.set_flag("currencyConversion", on));
                        if on {
                            super::rates::refresh_if_stale();
                        }
                    },
                ),
            )
            .description(
                "Units always convert, like 5 km in mi or 70f to c. This adds currencies, like 20 usd eur or $15 in €, \
                 for about 300 currencies and crypto, with rates fetched at most once a day from the free currency-api \
                 (the European Central Bank's if it's down).",
            ),
            rescan,
        ]))
    }

    fn files_page(&self) -> SettingPage {
        let buttons = SettingItem::render(|_, _, _| {
            h_flex()
                .gap_2()
                .child(button_item("config-file", "Open the settings file", |cx| {
                    super::open_path(&Store::get(cx).config_path.clone())
                }))
                .child(button_item("config-folder", "Open the settings folder", |_| {
                    super::open_path(&paths::config_dir())
                }))
                .child(button_item("logs-folder", "Open the logs folder", |_| super::open_path(&paths::log_dir())))
                .child(button_item("export-settings", "Export settings", export_settings))
        });
        SettingPage::new("Files").group(
            SettingGroup::new()
                .description("Settings live in one JSON file; changes made there by hand show up the next time the launcher opens.")
                .item(buttons),
        )
    }
}

const ICON_GLYPH: &str = "glyph";
const ICON_FILE: &str = "file";

/// Saves a copy of the settings file where the user picks, then shows it in Explorer.
fn export_settings(cx: &mut App) {
    let home = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from).unwrap_or_else(paths::config_dir);
    let documents = home.join("Documents");
    let folder = if documents.is_dir() { documents } else { home };
    let picked = cx.prompt_for_new_path(&folder, Some("oryx-settings.json"));
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(path))) = picked.await else { return };
        cx.update(|cx| match Store::get(cx).config.save(&path) {
            Ok(()) => {
                log::info!("config: exported");
                cx.reveal_path(&path);
            }
            Err(err) => log::warn!("config: couldn't export it: {err}"),
        });
    })
    .detach();
}

const SHORTCUT_WIDTH: f32 = 170.0;
const OPENS_WIDTH: f32 = 260.0;
const ICON_WIDTH: f32 = 28.0;

const CELL_WIDTH: f32 = 52.0;
const CELL_HEIGHT: f32 = 52.0;
const CELL_ICON: f32 = 32.0;

/// An item being dragged, by id.
#[derive(Clone)]
struct Dragged {
    id: String,
    icon: String,
}

/// What follows the mouse while an item is dragged.
struct DragPreview(Dragged);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        cell_face(glyph_icon(&self.0.icon, cx.theme())).opacity(0.85).bg(cx.theme().secondary).rounded(px(8.0))
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().downgrade();
        // The deck first: it's what settings are opened for most, and right-click on an item lands there.
        let pages = [
            self.deck_page(&view, cx),
            self.general_page(&view),
            self.search_page(),
            self.keyboard_page(&view),
            self.ai_page(&view, cx),
            self.sources_page(&view, cx),
            self.look_page(),
            self.animation_page(),
            self.files_page(),
        ];
        div()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(Settings::new("oryx-settings").sidebar_width(px(200.0)).pages(pages))
    }
}
