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
use oryx_win::config::Config;
use oryx_win::deck::{self, Deck, DeckItem, ItemKind};
use oryx_win::hotkey::Hotkey;
use oryx_win::remap::{IfRunning, RemapEntry};
use oryx_win::shellcmd::Shell as CommandShell;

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
    #[expect(clippy::too_many_lines, reason = "101 lines: split in cleanup step 3")]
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
        // The AI page shows the model server as it is: looked at every couple of seconds while open.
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
        let style = Store::get(cx).config.glow_style();
        let glow_sliders = GLOW_KNOBS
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
            .collect();
        let corner_sliders = CORNER_KNOBS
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
            .collect();
        let physics = Store::get(cx).config.goo_physics();
        let goo_sliders = oryx_win::goo::KNOBS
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
            .collect();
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

/// When and how the launcher answers while a question is typed.
fn as_you_type_items() -> Vec<SettingItem> {
    let mode = SettingItem::new(
        "Answers as you type",
        SettingField::dropdown(
            options([
                ("answer", "A short answer from the model"),
                ("cited", "Passages from your sources, then a short answer only from them"),
                ("sources", "Passages from your sources only"),
                ("off", "Off: only on request"),
            ]),
            |cx: &App| Store::get(cx).config.ai_as_you_type().to_string().into(),
            |value: SharedString, cx: &mut App| {
                save(cx, |config| config.set_text("aiAsYouType", if value == "answer" { "" } else { &value }))
            },
        ),
    )
    .description(
        "A panel under the launcher when typing pauses. Tab to an Ask item to have it answer there instead; Ctrl+Return opens the answer page.",
    );
    let words = SettingItem::new(
        "Answer from",
        SettingField::dropdown(
            options([
                ("1", "1 word"),
                ("2", "2 words"),
                ("3", "3 words"),
                ("4", "4 words"),
                ("5", "5 words"),
                ("6", "6 words"),
            ]),
            |cx: &App| Store::get(cx).config.ai_min_words().to_string().into(),
            |value: SharedString, cx: &mut App| {
                let words = value.parse().unwrap_or(2);
                save(cx, |config| config.set_ai_min_words(words))
            },
        ),
    )
    .description("Shorter text isn't answered, unless it ends with a question mark.");
    let no_matches = switch(
        "Only when no program matches",
        "Text that finds a program, like \"visual studio\", opens it instead of being answered.",
        Config::ai_only_without_matches,
        "aiOnlyWithoutMatches",
    );
    let wait = SettingItem::new(
        "Wait on Tab before an assistant answers",
        SettingField::dropdown(
            options([
                ("0", "No wait"),
                ("200", "0.2 seconds"),
                ("400", "0.4 seconds"),
                ("700", "0.7 seconds"),
                ("1000", "1 second"),
                ("1500", "1.5 seconds"),
            ]),
            |cx: &App| Store::get(cx).config.ask_delay().to_string().into(),
            |value: SharedString, cx: &mut App| {
                if let Ok(ms) = value.parse() {
                    save(cx, |config| config.set_number("askDelay", ms));
                }
            },
        ),
    )
    .description(
        "How long Tab stays on an assistant before it starts answering, so tabbing past it doesn't run its model. Website pages show at once.",
    );
    vec![mode, words, no_matches, wait]
}

/// How many models stay loaded, how much graphics memory stays free, when an unused model
/// sleeps, and what passes from one model to the next.
fn memory_items(info: &ai::Info) -> Vec<SettingItem> {
    let number = |title: &'static str,
                  key: &'static str,
                  pairs: &'static [(&'static str, &'static str)],
                  get: fn(&Config) -> u64| {
        SettingItem::new(
            title,
            SettingField::dropdown(
                options(pairs.iter().copied()),
                move |cx: &App| get(&Store::get(cx).config).to_string().into(),
                move |value: SharedString, cx: &mut App| {
                    if let Ok(value) = value.parse() {
                        save(cx, |config| config.set_number(key, value));
                    }
                },
            ),
        )
    };
    let max = number(
        "Models loaded at once",
        "aiModelsMax",
        &[("1", "1"), ("2", "2"), ("3", "3"), ("4", "4")],
        Config::ai_models_max,
    )
    .description("Loading one more unloads the one used least lately.");
    let margin = number(
        "Keep free on the graphics card",
        "aiMemoryMargin",
        &[("1024", "1 GB"), ("2048", "2 GB"), ("3072", "3 GB"), ("4096", "4 GB"), ("6144", "6 GB")],
        Config::ai_memory_margin,
    )
    .description("Before a model loads, models used least lately are unloaded until this much stays free for the desktop and games.");
    let sleep = number(
        "Put an unused model to sleep after",
        "aiSleepMinutes",
        &[("5", "5 minutes"), ("15", "15 minutes"), ("60", "1 hour"), ("0", "Never")],
        Config::ai_sleep_minutes,
    )
    .description("Sleeping gives back its memory; the next question wakes it. A game on the graphics card unloads its models either way.");
    let pass = switch(
        "Pass the answer on",
        "Tab from one Ask item to another, or from the answer as you type to an Ask item, and the next model gets the answer so far to check and build on.",
        Config::ai_pass_answer,
        "aiPassAnswer",
    );
    let (card, chip) = oryx_win::ai::pick_gpus(&info.devices);
    let found = match (card, chip) {
        _ if info.devices.is_empty() => "Shows once llama.cpp is here.".to_string(),
        (Some(card), Some(chip)) => {
            format!("Graphics card: {}\nIntegrated graphics: {}", card.description, chip.description)
        }
        (Some(card), None) if info.vulkan => {
            format!("Graphics card: {}\nNo integrated graphics found.", card.description)
        }
        (Some(card), None) => format!(
            "Graphics card: {}\nUpdate llama.cpp to run models on the integrated graphics too.",
            card.description
        ),
        (None, Some(chip)) => format!(
            "Integrated graphics: {}\nNo graphics card now (off, as in eco mode): models run on the integrated graphics, except those set to the graphics card only.",
            chip.description
        ),
        (None, None) => "No graphics found: models run on the processor.".to_string(),
    };
    let devices = SettingItem::render(move |_, _, cx| {
        div().text_sm().text_color(cx.theme().muted_foreground).child(found.clone())
    });
    let gpus = SettingItem::new(
        "Run models on",
        SettingField::dropdown(
            options([
                ("", "Where each model is set"),
                ("gpu", "Graphics card for all"),
                ("igpu", "Integrated graphics for all"),
            ]),
            |cx: &App| Store::get(cx).config.ai_gpus().to_string().into(),
            |value: SharedString, cx: &mut App| {
                save(cx, |config| config.set_text("aiGpus", &value));
                ai::apply_places(ai::Setup::from(&Store::get(cx).config));
            },
        ),
    )
    .description(
        "Integrated graphics for all keeps the graphics card free, even models set to it only; models set to the processor stay there. \
         Changing it closes llama-server at once, freeing the graphics it used; the next question starts it again.",
    );
    let busy = number(
        "Graphics card is busy from",
        "aiBusyLoad",
        &[("0", "Never"), ("15", "15% load"), ("30", "30% load"), ("50", "50% load"), ("70", "70% load")],
        Config::ai_busy_load,
    )
    .description(
        "When a game or another app loads the graphics card this much, in a window or full screen, the card's models are unloaded \
         and answers come from the integrated graphics until it lets go. Not for models set to the graphics card only.",
    );
    vec![devices, gpus, busy, max, margin, sleep, pass]
}

/// The two models that answer, the popup's and the answer window's, each with the graphics
/// it runs on.
fn main_model_items(info: &ai::Info, config: &Config) -> Vec<SettingItem> {
    let models: Vec<(SharedString, SharedString)> = info
        .models
        .iter()
        .filter(|m| m.status.usable() && !oryx_win::meaning::is_embedder(&m.id))
        .map(|m| (m.id.clone().into(), ai::short_name(&m.id).into()))
        .collect();
    let (card, chip) = oryx_win::ai::pick_gpus(&info.devices);
    let mut places = vec![
        ("", "Graphics card; integrated graphics when it's off or busy".to_string()),
        ("gpu-only", "Graphics card only".to_string()),
        ("igpu", "Integrated graphics".to_string()),
        ("cpu", "Processor".to_string()),
    ];
    if let Some(card) = card {
        places[1].1 = format!("Graphics card only ({})", card.description);
    }
    if let Some(chip) = chip {
        places[2].1 = format!("Integrated graphics ({})", chip.description);
    } else if !info.vulkan {
        places[2].1 = "Integrated graphics (needs Update llama.cpp)".into();
    }
    let devices = info.devices.clone();
    let places: Vec<(SharedString, SharedString)> =
        places.into_iter().map(|(k, l)| (SharedString::from(k), SharedString::from(l))).collect();
    let popup_model = |config: &Config| config.ai_quick_model().or_else(|| config.ai_model()).unwrap_or_default();
    let window_model = |config: &Config| config.ai_model().unwrap_or_default();
    let model_pick = |title: &'static str, description: &'static str, get: fn(&Config) -> String, key: &'static str| {
        SettingItem::new(
            title,
            SettingField::dropdown(
                models.clone(),
                move |cx: &App| get(&Store::get(cx).config).into(),
                move |value: SharedString, cx: &mut App| save(cx, |config| config.set_text(key, &value)),
            ),
        )
        .description(description)
    };
    let place_pick = |title: &'static str, get: fn(&Config) -> String, config: &Config| {
        use oryx_win::ai::Place;
        let setup = ai::Setup::from(config);
        let model = get(config);
        let card_off = !devices.is_empty() && oryx_win::ai::pick_gpus(&devices).0.is_none();
        let now = match setup.keep.runs_on(&model, &devices) {
            _ if devices.is_empty() || model.is_empty() => String::new(),
            None => "Won't answer now: the graphics card is off. ".into(),
            Some(Place::Card) if config.ai_place(&model) == Place::Card && ai::card_busy().is_some() => format!(
                "Answers from the integrated graphics now: the graphics card is busy with {}. ",
                ai::card_busy().unwrap_or_default()
            ),
            Some(Place::Chip) if card_off => "Runs on the integrated graphics now: the graphics card is off. ".into(),
            Some(Place::Chip) if config.ai_gpus() == "igpu" => {
                "Runs on the integrated graphics now, as Run models on says. ".into()
            }
            Some(Place::Card) if config.ai_gpus() == "gpu" && config.ai_place(&model) == Place::Chip => {
                "Runs on the graphics card now, as Run models on says. ".into()
            }
            _ => String::new(),
        };
        SettingItem::new(
            title,
            SettingField::dropdown(
                places.clone(),
                move |cx: &App| {
                    let config = &Store::get(cx).config;
                    config.ai_place(&get(config)).key().into()
                },
                move |value: SharedString, cx: &mut App| {
                    let model = get(&Store::get(cx).config);
                    if !model.is_empty() {
                        save(cx, |config| config.set_ai_place(&model, Place::parse(&value)));
                        ai::apply_places(ai::Setup::from(&Store::get(cx).config));
                    }
                },
            ),
        )
        .description(SharedString::from(format!(
            "{now}Graphics card only never falls back to the integrated graphics, for a big model that would crawl there. A model picked for both uses one place."
        )))
    };
    vec![
        model_pick(
            "Popup",
            "Answers under the launcher: as you type, and Ask items when you Tab to them, unless an item picks its own.",
            popup_model,
            "aiQuickModel",
        ),
        place_pick("Popup runs on", popup_model, config),
        model_pick(
            "Answer window",
            "Answers in the answer window (Ctrl+Return), with follow-ups and Deep answers.",
            window_model,
            "aiModel",
        ),
        place_pick("Answer window runs on", window_model, config),
    ]
}

/// Search by meaning: its model, where it runs, and what it finds.
fn meaning_items(info: &ai::Info) -> Vec<SettingItem> {
    use oryx_win::meaning::{EMBEDDERS, is_embedder};
    let has = |id: &str| info.models.iter().any(|m| m.id == id && m.status.usable());
    let mut models: Vec<(SharedString, SharedString)> = EMBEDDERS
        .iter()
        .map(|e| {
            let label = if has(e.id) { e.label.to_string() } else { format!("{} · download {}", e.label, e.size) };
            (e.id.into(), label.into())
        })
        .collect();
    for model in info.models.iter().filter(|m| is_embedder(&m.id) && !EMBEDDERS.iter().any(|e| e.id == m.id)) {
        models.push((model.id.clone().into(), ai::short_name(&model.id).into()));
    }
    let running = info.running == Some(true);
    let model = SettingItem::new(
        "Model",
        SettingField::dropdown(
            models,
            |cx: &App| Store::get(cx).config.meaning_model().into(),
            move |value: SharedString, cx: &mut App| {
                save(cx, |config| config.set_text("meaningModel", &value));
                if running && !ai::has_model(&value) {
                    ai::download_model(ai::Setup::from(&Store::get(cx).config), value.to_string());
                }
            },
        ),
    )
    .description("Turns text into its meaning. Small: it runs beside the answer models and doesn't count among them.");
    let (card, chip) = oryx_win::ai::pick_gpus(&info.devices);
    let card = card.map_or("Graphics card".to_string(), |c| format!("Graphics card ({})", c.description));
    let chip = chip.map_or("Integrated graphics".to_string(), |c| format!("Integrated graphics ({})", c.description));
    let place = SettingItem::new(
        "Runs on",
        SettingField::dropdown(
            vec![("igpu".into(), chip.into()), ("gpu".into(), card.into()), ("cpu".into(), "Processor".into())],
            |cx: &App| {
                match Store::get(cx).config.meaning_place() {
                    oryx_win::ai::Place::Card | oryx_win::ai::Place::CardOnly => "gpu",
                    oryx_win::ai::Place::Chip => "igpu",
                    oryx_win::ai::Place::Processor => "cpu",
                }
                .into()
            },
            |value: SharedString, cx: &mut App| {
                save(cx, |config| config.set_text("meaningPlace", &value));
                ai::apply_places(ai::Setup::from(&Store::get(cx).config));
            },
        ),
    )
    .description("The model server starts again with the next question.");
    let state = SettingItem::render(|_, _, cx| {
        let config = &Store::get(cx).config;
        let id = config.meaning_model();
        let info = ai::info();
        let found = info.models.iter().find(|m| m.id == id);
        let text = match found.map(|m| &m.status) {
            Some(status) if status.usable() => "Downloaded.".to_string(),
            Some(status @ oryx_win::ai::Status::Downloading { .. }) => format!("Downloading: {}.", status.label()),
            _ if info.running == Some(true) => "Not downloaded yet.".to_string(),
            _ => "Downloads once the model server runs.".to_string(),
        };
        let get = found.is_none() && info.running == Some(true);
        h_flex().gap_2().child(div().text_sm().text_color(cx.theme().muted_foreground).child(text)).when(get, |row| {
            row.child(button_item("meaning-get", "Download", |cx| {
                let setup = ai::Setup::from(&Store::get(cx).config);
                ai::download_model(setup, Store::get(cx).config.meaning_model())
            }))
        })
    });
    vec![
        state,
        model,
        place,
        switch(
            "Better offline answers",
            "Picks the passages from your sources that mean what you asked, not just those with its words.",
            Config::meaning_sources,
            "meaningSources",
        ),
        switch(
            "Apps and Settings pages",
            "Finds them by what you mean too, like \"change screen resolution\" for Display, under the matches.",
            Config::meaning_apps,
            "meaningApps",
        ),
    ]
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
                |cx: &App| Store::get(cx).config.tray_double_click().to_string().into(),
                |value: SharedString, cx: &mut App| {
                    save(cx, |config| config.set_text("trayDoubleClick", if value == "settings" { "" } else { &value }))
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

    fn keyboard_page(&self, view: &View) -> SettingPage {
        let on = SettingItem::new(
            "Shortcut remaps",
            SettingField::switch(
                |cx: &App| Store::get(cx).config.remaps_on(),
                |on, cx: &mut App| {
                    save(cx, |config| config.set_flag("remapsOn", on));
                    apply_remaps(cx);
                },
            ),
        )
        .description("Off turns them all off, such as for a game whose anti-cheat dislikes sent keys.");
        let (table_view, recording, search) = (view.clone(), self.recording, self.app_search.clone());
        let table = SettingItem::render(move |_, _, cx| remap_table(&table_view, recording, &search, cx));
        let mut remaps = SettingGroup::new()
            .description(
                "A shortcut can open an app or send other keys. Click a shortcut box, then press the keys; Esc cancels. The gear sets how the app opens.",
            )
            .item(table);
        if let Some(note) = self.remap_note {
            remaps = remaps.title(note);
        }
        let taps_do = SettingItem::new(
            "Tapping the hotkey quickly",
            SettingField::dropdown(
                options([("settings", "Opens settings"), ("off", "Does nothing")]),
                |cx: &App| Store::get(cx).config.space_taps().to_string().into(),
                |value: SharedString, cx: &mut App| {
                    save(cx, |config| config.set_text("spaceTaps", if value == "settings" { "" } else { &value }));
                    super::apply_taps(&Store::get(cx).config);
                },
            ),
        )
        .description("Hold the hotkey's modifier and tap its key, like Alt held and Space tapped for Alt+Space.");
        let taps_count = SettingItem::new(
            "Taps",
            SettingField::dropdown(
                options([("3", "3"), ("4", "4"), ("5", "5"), ("6", "6")]),
                |cx: &App| Store::get(cx).config.space_tap_count().to_string().into(),
                |value: SharedString, cx: &mut App| {
                    let count = value.parse().unwrap_or(4);
                    save(cx, |config| config.set_number("spaceTapCount", count));
                    super::apply_taps(&Store::get(cx).config);
                },
            ),
        )
        .description("How many taps in a row it takes.");
        let taps_gap = SettingItem::new(
            "Time between taps",
            SettingField::dropdown(
                options([
                    ("150", "150 ms"),
                    ("200", "200 ms"),
                    ("250", "250 ms"),
                    ("300", "300 ms"),
                    ("400", "400 ms"),
                    ("500", "500 ms"),
                ]),
                |cx: &App| Store::get(cx).config.space_tap_gap().to_string().into(),
                |value: SharedString, cx: &mut App| {
                    let gap = value.parse().unwrap_or(250);
                    save(cx, |config| config.set_number("spaceTapGap", gap));
                    super::apply_taps(&Store::get(cx).config);
                },
            ),
        )
        .description("Each tap must come at most this soon after the one before.");
        let taps = SettingGroup::new().title("Hotkey taps").items([taps_do, taps_count, taps_gap]);
        SettingPage::new("Keyboard").group(SettingGroup::new().item(on)).group(taps).group(remaps)
    }

    #[expect(clippy::too_many_lines, reason = "264 lines: split in cleanup step 3")]
    fn ai_page(&self, view: &View, cx: &App) -> SettingPage {
        let info = ai::info();
        let server = SettingItem::new(
            "Server address",
            SettingField::input(
                |cx: &App| Store::get(cx).config.ai_server().into(),
                |text: SharedString, cx: &mut App| {
                    let text = if text.trim() == oryx_win::ai::DEFAULT_SERVER { "" } else { text.as_ref() };
                    save(cx, |config| config.set_text("aiServer", text));
                },
            ),
        )
        .description(
            "llama.cpp's llama-server, or Ollama (http://127.0.0.1:11434) or LM Studio (http://127.0.0.1:1234). \
             Other apps can use the same server: in Zed, add an OpenAI-compatible provider with this address and /v1 after it.",
        );
        let running = match info.running {
            Some(true) => {
                "Running: models load when a question needs them. Stop closes llama-server and frees every GPU; it starts again with the next question."
            }
            Some(false) if ai::stopped() => "Stopped. It starts again with the next question you ask, or Start now.",
            Some(false) => "Not running. Oryx starts llama-server with the first question.",
            None => "Looking…",
        };
        let state = SettingItem::new(
            "Server",
            SettingField::render(move |_, _, _| {
                let start = Button::new("ai-start").label("Start now").small().outline().on_click(|_, _, cx| {
                    let setup = ai::Setup::from(&Store::get(cx).config);
                    std::thread::spawn(move || {
                        if let Err(err) = ai::ensure_server(&setup) {
                            log::warn!("ai: {err}");
                        }
                        ai::look(setup);
                    });
                });
                let stop = Button::new("ai-stop")
                    .label("Stop")
                    .small()
                    .outline()
                    .on_click(|_, _, cx| ai::stop_now(ai::Setup::from(&Store::get(cx).config), false));
                let running = ai::info().running;
                h_flex()
                    .gap_2()
                    .when(running == Some(false), |row| row.child(start))
                    .when(running == Some(true), |row| row.child(stop))
            }),
        )
        .description(running);
        let llama_text = match (&info.busy, &info.llama) {
            (Some(busy), _) => busy.clone(),
            (None, Some(version)) => format!("Oryx has llama.cpp {version}. Update gets the newest: the CUDA build on an NVIDIA card, else the Vulkan one for any GPU."),
            (None, None) => {
                "Oryx downloads llama.cpp from its GitHub releases: the CUDA build on an NVIDIA card (about 620 MB with its runtime), else the Vulkan one (about 40 MB). One on your PATH works too.".into()
            }
        };
        let has_llama = info.llama.is_some();
        let llama = SettingItem::new(
            "llama.cpp",
            SettingField::render(move |_, _, _| {
                button_item("ai-llama", if has_llama { "Update llama.cpp" } else { "Get llama.cpp" }, |cx| {
                    ai::install_llama(ai::Setup::from(&Store::get(cx).config))
                })
            }),
        )
        .description(SharedString::from(llama_text));
        let folder = ai::Setup::from(&Store::get(cx).config).models_dir.display().to_string();
        let models_dir = SettingItem::new(
            "Models folder",
            SettingField::render(|_, _, _| {
                h_flex()
                    .gap_2()
                    .child(button_item("ai-folder", "Choose folder", choose_models_dir))
                    .child(button_item("ai-open-folder", "Open", |cx| {
                        let dir = ai::Setup::from(&Store::get(cx).config).models_dir;
                        _ = std::fs::create_dir_all(&dir);
                        super::open_path(&dir);
                    }))
            }),
        )
        .description(SharedString::from(format!(
            "{folder}\nDownloads go here, and llama-server serves every model in it. Restart the server after changing it."
        )));
        let run = switch(
            "Start llama-server",
            "When nothing answers at a local address, Oryx starts its llama-server, which stays on for other apps.",
            Config::ai_run_server,
            "aiRunServer",
        );
        let load = SettingItem::new(
            "Load the model",
            SettingField::dropdown(
                options([
                    ("ask", "With the first question"),
                    ("show", "When the launcher opens"),
                    ("start", "When Oryx starts"),
                ]),
                |cx: &App| Store::get(cx).config.ai_load().to_string().into(),
                |value: SharedString, cx: &mut App| {
                    save(cx, |config| config.set_text("aiLoad", if value == "ask" { "" } else { &value }));
                },
            ),
        )
        .description("Loading first makes the first answer quicker; a loaded model holds GPU memory.");
        let show_version = switch(
            "Model version on Ask",
            "A picked Ask item says which model it asks, like \"Ask Alibaba Qwen 3.5\"; off leaves out the version.",
            Config::ai_show_version,
            "aiShowVersion",
        );

        let mut models = main_model_items(&info, &Store::get(cx).config);
        if info.models.is_empty() {
            let text = if info.running == Some(true) {
                "The server has no models yet: download one with +."
            } else {
                "Models show here while the server runs."
            };
            models.push(SettingItem::render(move |_, _, cx| {
                div().text_sm().text_color(cx.theme().muted_foreground).child(text)
            }));
        }
        let setup = ai::Setup::from(&Store::get(cx).config);
        for (index, model) in info.models.iter().filter(|m| !oryx_win::meaning::is_embedder(&m.id)).enumerate() {
            use oryx_win::ai::{Place, Status};
            let memory = model.memory().map(|m| format!("needs {m} · ")).unwrap_or_default();
            let held = matches!(model.status, Status::Loaded | Status::Loading | Status::Sleeping);
            // Where it runs, while it holds memory there.
            let on = match setup.keep.runs_on(&model.id, &info.devices) {
                _ if !held || info.devices.is_empty() => "",
                Some(Place::Card | Place::CardOnly) => " on the graphics card",
                Some(Place::Chip) => " on the integrated graphics",
                Some(Place::Processor) => " on the processor",
                None => "",
            };
            let text = format!("{memory}{}{on}\n{}", model.status.label(), model.id);
            let id = model.id.clone();
            models.push(
                SettingItem::new(
                    ai::short_name(&model.id),
                    SettingField::render(move |_, _, _| {
                        let id = id.clone();
                        h_flex().when(held, |row| {
                            row.child(Button::new(("ai-unload", index)).label("Unload").small().outline().on_click(
                                move |_, _, cx| ai::unload_model(ai::Setup::from(&Store::get(cx).config), id.clone()),
                            ))
                        })
                    }),
                )
                .description(SharedString::from(text)),
            );
        }
        let toggle = view.clone();
        let open = self.show_downloads || info.models.is_empty();
        models.push(SettingItem::render(move |_, _, _| {
            let toggle = toggle.clone();
            Button::new("ai-more")
                .label(if open { "− Hide models to download" } else { "+ Download more models" })
                .small()
                .outline()
                .on_click(move |_, _, cx| {
                    if let Some(view) = toggle.upgrade() {
                        view.update(cx, |view, cx| {
                            view.show_downloads = !view.show_downloads;
                            cx.notify();
                        });
                    }
                })
        }));
        let mut downloads = Vec::new();
        for (index, starter) in oryx_win::ai::STARTERS.iter().enumerate() {
            if info.models.iter().any(|m| m.id == starter.name) {
                continue;
            }
            downloads.push(
                SettingItem::new(
                    starter.label,
                    SettingField::render(move |_, _, _| {
                        Button::new(("ai-get", index))
                            .label(format!("Download {} · needs {} GPU", starter.size, starter.vram))
                            .small()
                            .outline()
                            .on_click(move |_, _, cx| {
                                ai::download_model(ai::Setup::from(&Store::get(cx).config), starter.name.to_string())
                            })
                    }),
                )
                .description(SharedString::from(format!("Needs {} of GPU memory\n{}", starter.vram, starter.name))),
            );
        }
        let (draft, typed, chosen) = (view.clone(), view.clone(), view.clone());
        downloads.push(
            SettingItem::new(
                "Another model",
                SettingField::input(
                    move |cx: &App| draft.upgrade().map(|v| v.read(cx).model_draft.clone().into()).unwrap_or_default(),
                    move |text: SharedString, cx: &mut App| {
                        if let Some(view) = typed.upgrade() {
                            view.update(cx, |view, _| view.model_draft = text.trim().to_string());
                        }
                    },
                ),
            )
            .description("A Hugging Face GGUF name like unsloth/Qwen3-8B-GGUF:Q4_K_M, then Download."),
        );
        downloads.push(SettingItem::render(move |_, _, _| {
            let chosen = chosen.clone();
            Button::new("ai-get-other").label("Download").small().outline().on_click(move |_, _, cx| {
                let Some(name) = chosen.upgrade().map(|v| v.read(cx).model_draft.clone()) else { return };
                if !name.is_empty() {
                    ai::download_model(ai::Setup::from(&Store::get(cx).config), name);
                }
            })
        }));
        let mut models_group = SettingGroup::new().title("Models").items(models);
        if let Some(problem) = info.problem.clone() {
            models_group = models_group.description(problem);
        }

        let instruction_on = switch(
            "Instruction",
            "Told to the model before every question. Off sends just the question.",
            Config::ai_instruction_on,
            "aiInstructionOn",
        );
        let instruction = SettingItem::new(
            "Instruction text",
            SettingField::input(
                |cx: &App| Store::get(cx).config.ai_instruction_text().into(),
                |text: SharedString, cx: &mut App| {
                    let text = if text.trim() == oryx_win::ai::DEFAULT_INSTRUCTION { "" } else { text.as_ref() };
                    save(cx, |config| config.set_text("aiInstruction", text));
                },
            ),
        )
        .description("Empty goes back to the default.");
        let add = SettingItem::render(|_, _, cx| {
            let on_deck = current_deck(cx).items.iter().any(|item| item.kind() == Some(ItemKind::Ask));
            button_item("ai-add-ask", "Add Ask to the deck", |cx| {
                let mut deck = current_deck(cx);
                // The automatic icon: the model maker's, with its version.
                deck.items.push(DeckItem::new(ItemKind::Ask, "Ask"));
                save_deck(cx, &deck);
            })
            .disabled(on_deck)
        });
        let downloads = SettingGroup::new()
            .title("Download a model")
            .description("Each of these runs whole on an 8 GB graphics card. Text only, at 4 bits.")
            .items(downloads);
        let page = SettingPage::new("AI")
            .group(
                SettingGroup::new()
                    .description(
                        "Answers from a model on this PC. Type a question, then click the Ask item on the deck (or Tab to it).",
                    )
                    .items([state, llama, server, run, models_dir, load, show_version, add]),
            )
            .group(models_group);
        let page = if open { page.group(downloads) } else { page };
        page.group(SettingGroup::new().title("Memory").items(memory_items(&info)))
            .group(
                SettingGroup::new()
                    .title("Search by meaning")
                    .description("A small model that finds by meaning, on this PC.")
                    .items(meaning_items(&info)),
            )
            .group(SettingGroup::new().title("Answers as you type").items(as_you_type_items()))
            .group(SettingGroup::new().title("Instruction").items([instruction_on, instruction]))
    }

    #[expect(clippy::too_many_lines, reason = "261 lines: split in cleanup step 3")]
    fn sources_page(&self, view: &View, cx: &App) -> SettingPage {
        let state = kiwix::state();
        let config = &Store::get(cx).config;
        let tools_text = match (&state.busy, &state.tools) {
            (Some(busy), _) => busy.clone(),
            (None, Some(version)) => format!("Oryx has kiwix-tools {version}, which searches the books on this PC."),
            (None, None) => "Oryx downloads kiwix-tools (about 18 MB) from kiwix.org to search the books.".into(),
        };
        let has_tools = state.tools.is_some();
        let tools = SettingItem::new(
            "kiwix-tools",
            SettingField::render(move |_, _, _| {
                button_item("kiwix-tools", if has_tools { "Update kiwix-tools" } else { "Get kiwix-tools" }, |_| {
                    kiwix::install_tools()
                })
            }),
        )
        .description(SharedString::from(tools_text));
        let folder = kiwix::sources_dir(config).display().to_string();
        let dir = SettingItem::new(
            "Sources folder",
            SettingField::render(|_, _, _| {
                h_flex().gap_2().child(button_item("kiwix-folder", "Choose folder", choose_sources_dir)).child(
                    button_item("kiwix-open-folder", "Open", |cx| {
                        let dir = kiwix::sources_dir(&Store::get(cx).config);
                        _ = std::fs::create_dir_all(&dir);
                        super::open_path(&dir);
                    }),
                )
            }),
        )
        .description(SharedString::from(format!("{folder}\nDownloads go here.")));
        let use_sources = switch(
            "Use sources for answers",
            "Ask items search the sources that are on and cite them. Off: the model answers alone. Each Ask item can change this.",
            Config::ai_use_sources,
            "aiUseSources",
        );
        let only_sources = SettingItem::new(
            "Only answer from sources",
            SettingField::switch(
                |cx: &App| !Store::get(cx).config.ai_from_memory(),
                |on, cx: &mut App| save(cx, |config| config.set_flag("aiFromMemory", !on)),
            ),
        )
        .description(
            "Off: when the sources don't have it, the model answers from what it knows, marked as unchecked. On: it says the sources don't cover it.",
        );

        let sources = config.sources();
        let count = sources.len();
        let mut yours = Vec::new();
        if sources.is_empty() {
            yours.push(SettingItem::render(|_, _, cx| {
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("No sources yet: download one below, or add a .zim file you have.")
            }));
        }
        for (index, source) in sources.iter().enumerate() {
            let path = std::path::Path::new(&source.file);
            let download = state.downloads.iter().find(|(p, _, _)| *p == source.file);
            let status = if let Some((_, done, total)) = download {
                let percent = if *total > 0 { done * 100 / total } else { 0 };
                format!("Downloading: {percent}%, {} of {}", kiwix_size(*done), kiwix_size(*total))
            } else if let Ok(meta) = std::fs::metadata(path) {
                format!("{} · {}", kiwix_size(meta.len()), if source.on { "used for answers" } else { "off" })
            } else if let Some(have) = kiwix::part_size(path) {
                format!("Download stopped at {}; Resume goes on from there", kiwix_size(have))
            } else {
                "The file isn't there".into()
            };
            let stopped = download.is_none() && !path.is_file() && kiwix::part_size(path).is_some();
            let resume_source = source.clone();
            let on = source.on;
            let whole = path.is_file();
            yours.push(
                SettingItem::new(
                    source.book(),
                    SettingField::render(move |_, _, _| {
                        let resume_source = resume_source.clone();
                        h_flex()
                            .gap_1()
                            .when(stopped, |row| {
                                row.child(
                                    Button::new(("source-resume", index)).label("Resume").small().outline().on_click(
                                        move |_, _, _| kiwix::resume_downloads(std::slice::from_ref(&resume_source)),
                                    ),
                                )
                            })
                            .child(
                                Checkbox::new(("source-on", index))
                                    .label("On")
                                    .checked(on)
                                    .on_click(move |on, _, cx| edit_sources(cx, |list| list[index].on = *on)),
                            )
                            .child(
                                Button::new(("source-up", index))
                                    .icon(IconName::ArrowUp)
                                    .small()
                                    .ghost()
                                    .tooltip("Search it before the ones above")
                                    .disabled(index == 0)
                                    .on_click(move |_, _, cx| edit_sources(cx, |list| list.swap(index, index - 1))),
                            )
                            .child(
                                Button::new(("source-down", index))
                                    .icon(IconName::ArrowDown)
                                    .small()
                                    .ghost()
                                    .tooltip("Search it after the ones below")
                                    .disabled(index + 1 == count)
                                    .on_click(move |_, _, cx| edit_sources(cx, |list| list.swap(index, index + 1))),
                            )
                            .child(
                                Button::new(("source-remove", index))
                                    .label("Remove")
                                    .small()
                                    .ghost()
                                    .tooltip(if whole {
                                        "Takes it off the list; the file stays"
                                    } else {
                                        "Stops the download and deletes the unfinished file"
                                    })
                                    .on_click(move |_, _, cx| {
                                        edit_sources(cx, |list| {
                                            let removed = list.remove(index);
                                            kiwix::forget(&removed.file);
                                        })
                                    }),
                            )
                    }),
                )
                .description(SharedString::from(format!("{status}\n{}", source.file))),
            );
        }
        yours.push(SettingItem::render(|_, _, _| button_item("source-add", "Add a .zim file", choose_zim_file)));

        let (draft, typed, searched) = (view.clone(), view.clone(), view.clone());
        let search_box = SettingItem::new(
            "Search the Kiwix library",
            SettingField::input(
                move |cx: &App| draft.upgrade().map(|v| v.read(cx).source_query.clone().into()).unwrap_or_default(),
                move |text: SharedString, cx: &mut App| {
                    if let Some(view) = typed.upgrade() {
                        view.update(cx, |view, _| view.source_query = text.trim().to_string());
                    }
                },
            ),
        )
        .description("Like wikipedia, medicine, dictionary, cooking, stack exchange. Empty lists the newest.");
        let (lang_get, lang_set) = (view.clone(), view.clone());
        let language = SettingItem::new(
            "Language",
            SettingField::dropdown(
                options([
                    ("eng", "English"),
                    ("ita", "Italian"),
                    ("ukr", "Ukrainian"),
                    ("rus", "Russian"),
                    ("deu", "German"),
                    ("fra", "French"),
                    ("spa", "Spanish"),
                    ("", "Any language"),
                ]),
                move |cx: &App| lang_get.upgrade().map(|v| v.read(cx).source_lang.clone().into()).unwrap_or_default(),
                move |value: SharedString, cx: &mut App| {
                    if let Some(view) = lang_set.upgrade() {
                        view.update(cx, |view, _| view.source_lang = value.to_string());
                    }
                },
            ),
        );
        let searching = state.searching;
        let search = SettingItem::render(move |_, _, _| {
            let searched = searched.clone();
            Button::new("kiwix-search")
                .label(if searching { "Searching…" } else { "Search" })
                .small()
                .outline()
                .disabled(searching)
                .on_click(move |_, _, cx| {
                    let Some(view) = searched.upgrade() else { return };
                    let (query, lang) = {
                        let view = view.read(cx);
                        (view.source_query.clone(), view.source_lang.clone())
                    };
                    kiwix::search_catalog(query, lang);
                })
        });
        let mut catalog_items = vec![search_box, language, search];
        if let Some((query, books, total)) = &state.catalog {
            let shown = books.len();
            catalog_items.push(SettingItem::render({
                let text = if books.is_empty() {
                    format!("Nothing found for \"{query}\".")
                } else {
                    format!("{total} found; showing {shown}.")
                };
                move |_, _, cx| div().text_sm().text_color(cx.theme().muted_foreground).child(text.clone())
            }));
            let dir = kiwix::sources_dir(config);
            for (index, book) in books.iter().enumerate() {
                let to = dir.join(book.file_name());
                let to_text = to.to_string_lossy().to_string();
                let have = sources.iter().any(|s| s.file.eq_ignore_ascii_case(&to_text)) || to.is_file();
                let flavour = oryx_win::kiwix::flavour_label(&book.flavour);
                let title = if flavour.is_empty() { book.title.clone() } else { format!("{} ({flavour})", book.title) };
                let book_owned = book.clone();
                catalog_items.push(
                    SettingItem::new(
                        title,
                        SettingField::render(move |_, _, _| {
                            let (book, to) = (book_owned.clone(), to.clone());
                            Button::new(("kiwix-get", index))
                                .label(if have { "Added".to_string() } else { format!("Download {}", book.size()) })
                                .small()
                                .outline()
                                .disabled(have)
                                .on_click(move |_, _, cx| {
                                    let file = to.to_string_lossy().to_string();
                                    edit_sources(cx, |list| {
                                        if !list.iter().any(|s| s.file.eq_ignore_ascii_case(&file)) {
                                            list.push(oryx_win::kiwix::Source {
                                                file: file.clone(),
                                                on: true,
                                                url: book.url.clone(),
                                                size: book.bytes,
                                            });
                                        }
                                    });
                                    kiwix::download(book.title.clone(), book.url.clone(), book.bytes, to.clone());
                                })
                        }),
                    )
                    .description(SharedString::from(format!(
                        "{} · {} articles · {}\n{}",
                        book.summary,
                        thousands(book.articles),
                        book.date,
                        book.file_name()
                    ))),
                );
            }
        }
        let mut first = SettingGroup::new()
            .description(
                "Answers search these offline books first and cite them like [1]; clicking a source opens the article. \
                 Without sources the model answers from what it knows. The books come from the Kiwix library: Wikipedia, medicine, dictionaries, recipes, Q&A sites and more.",
            )
            .items([tools, dir, use_sources, only_sources]);
        if let Some(problem) = state.problem.clone() {
            first = first.description(problem);
        }
        SettingPage::new("Sources")
            .group(first)
            .group(
                SettingGroup::new()
                    .title("Your sources")
                    .description("Searched in this order; the first one leads.")
                    .items(yours),
            )
            .group(SettingGroup::new().title("Get sources").items(catalog_items))
    }

    #[expect(clippy::too_many_lines, reason = "173 lines: split in cleanup step 3")]
    fn look_page(&self) -> SettingPage {
        let theme = SettingItem::new(
            "Theme",
            SettingField::dropdown(
                options([("system", "Follow Windows"), ("light", "Light"), ("dark", "Dark")]),
                |cx: &App| Store::get(cx).config.theme().to_string().into(),
                |value: SharedString, cx: &mut App| {
                    save(cx, |config| config.set_text("theme", if value == "system" { "" } else { &value }));
                    store::apply_theme(None, cx);
                    cx.refresh_windows();
                },
            ),
        );
        let labels = switch(
            "Names under deck icons",
            "Off shows just the icons; hovering still shows the name.",
            Config::deck_labels,
            "deckLabels",
        );
        let popup = switch(
            "Websites open in the answer popup",
            "Tab to a website item, or click it, and its page shows under the launcher first; what you click there opens in the browser. Each website item can say otherwise in its settings.",
            Config::page_popup,
            "pagePopup",
        );
        let mobile = SettingItem::new(
            "Phone pages in a narrow popup",
            SettingField::dropdown(
                options([
                    ("0", "Never"),
                    ("400", "Narrower than 400"),
                    ("480", "Narrower than 480"),
                    ("560", "Narrower than 560"),
                    ("640", "Narrower than 640"),
                    ("720", "Narrower than 720"),
                ]),
                |cx: &App| Store::get(cx).config.mobile_below().to_string().into(),
                |value: SharedString, cx: &mut App| {
                    if let Ok(value) = value.parse() {
                        save(cx, |config| config.set_number("mobileBelow", value));
                    }
                },
            ),
        )
        .description(
            "Made narrower than this, the page popup asks sites for the pages they make for phones, and reloads; \
             wider again, it goes back to the computer pages.",
        );
        let push = SettingItem::new(
            "Push the launcher up",
            SettingField::dropdown(
                options([
                    ("0", "Never"),
                    ("3", "3% from the edge"),
                    ("6", "6% from the edge (about 2 cm on 27\")"),
                    ("10", "10% from the edge"),
                    ("15", "15% from the edge"),
                ]),
                |cx: &App| Store::get(cx).config.push_zone().to_string().into(),
                |value: SharedString, cx: &mut App| {
                    if let Ok(value) = value.parse() {
                        save(cx, |config| config.set_number("pushZone", value));
                    }
                },
            ),
        )
        .description(
            "Dragging the handle under the answer down to this line stops its bottom edge and the cursor there; \
             dragging on lifts the whole launcher instead, so the answer grows upward, until its top is as near the \
             screen's top as the line is to the bottom. It's back in its place the next time it opens.",
        );
        let stay = SettingItem::new(
            "When you click elsewhere",
            SettingField::dropdown(
                options([
                    ("", "The launcher closes"),
                    ("display", "It stays open if the click is on another display"),
                    ("always", "It stays open until Esc"),
                ]),
                |cx: &App| Store::get(cx).config.stay_open().to_string().into(),
                |value: SharedString, cx: &mut App| save(cx, |config| config.set_text("stayOpen", &value)),
            ),
        )
        .description(
            "Staying open, the launcher keeps its place over other windows; click it or press the hotkey to type again. \
             Esc, or opening something from it, closes it. Staying open until Esc, a round esc button beside the input \
             does the same as the key.",
        );
        let show_on = SettingItem::new(
            "Show the launcher on",
            SettingField::dropdown(
                options([
                    ("", "The display with the cursor"),
                    ("window", "The display with the window in use"),
                    ("main", "The main display"),
                ]),
                |cx: &App| Store::get(cx).config.show_on().to_string().into(),
                |value: SharedString, cx: &mut App| save(cx, |config| config.set_text("showOn", &value)),
            ),
        )
        .description("With the desktop in front and no window in use, the cursor decides.");
        let open_button = switch(
            "Open button",
            "A round button outside the input row's end, while a page or an answer shows: it opens the page in the \
             browser, as Return does, or the answer in the answer window.",
            Config::open_button,
            "openButton",
        );
        let plates = switch(
            "Handle plates",
            "The handles above the launcher and under the popup sit on half pills, like the side buttons.",
            Config::handle_plates,
            "handlePlates",
        );
        let esc_anywhere = switch(
            "Esc works from any app",
            "While the launcher shows, Esc closes the popup, then the launcher, even when another app is in front; \
             that app doesn't get it. Esc is that app's again once the launcher hides.",
            Config::esc_anywhere,
            "escAnywhere",
        );
        let esc_stick = number_choice(
            "Side buttons stick out",
            "The esc button (staying open until Esc) and the open button sit beside the input row as half pills; this \
             is how far they reach out from the launcher's sides.",
            &[("28", "28 px"), ("36", "36 px"), ("44", "44 px"), ("56", "56 px"), ("72", "72 px")],
            |config| config.esc_stick_out() as u64,
            "escStickOut",
        );
        let wrap = switch(
            "Wrap long prompts",
            "A prompt longer than the input wraps onto more lines at the launcher's width, up to 8, instead of running \
             on along one line. The line you type on stays put: the launcher grows upward, moving the deck up, as far as \
             the push zone's line near the top of the screen.",
            Config::wrap_prompts,
            "wrapPrompts",
        );
        let wheel = switch(
            "Wheel steps through items",
            "Each notch of the mouse wheel moves to the next item instead of scrolling: over the deck as Tab does, \
             scrolling a long row once it gets to the row's end; over the results as the arrow keys do.",
            Config::wheel_steps,
            "wheelSteps",
        );
        let side = switch(
            "Drag the launcher sideways",
            "Dragging the handle under the answer left or right moves the launcher, and it opens there from then on. \
             Double-click the handle to put it back in the middle.",
            Config::side_drag,
            "sideDrag",
        );
        let keep_bottom = switch(
            "Moving sets the popup's length",
            "The handle above the launcher moves it with its popup. At the bottom margin, moving further down shortens \
             the popup. On: that shorter length is kept, so moving back up moves the shorter popup. Off: the popup \
             grows back to the length its own handle set.",
            Config::move_sets_height,
            "moveSetsHeight",
        );
        SettingPage::new("Look")
            .group(SettingGroup::new().items([theme, show_on, stay, esc_anywhere, esc_stick, wrap, wheel]))
            .group(SettingGroup::new().title("Answer popup").items([popup, mobile, open_button, push, side]))
            .group(
                SettingGroup::new()
                    .title("Moving the launcher")
                    .description(
                        "Drag the handle above the launcher to put it anywhere on its display; it opens there from then \
                         on. Double-click the handle to put it back.",
                    )
                    .items([keep_bottom]),
            )
            .group(self.deck_group(labels))
            .group(self.corners_group(plates))
            .group(self.glow_group())
    }

    /// Sliders for the knobs `from..to` of `CORNER_KNOBS`.
    fn knob_items(&self, from: usize, to: usize) -> Vec<SettingItem> {
        let mut items = Vec::new();
        for (knob, slider) in CORNER_KNOBS.iter().zip(&self.corner_sliders).take(to).skip(from) {
            let slider = slider.clone();
            let unit = knob.unit;
            let field = SettingField::render(move |_, _, cx| {
                let value = slider.read(cx).value().start().round();
                h_flex()
                    .w(px(260.0))
                    .gap_3()
                    .child(div().flex_1().child(Slider::new(&slider)))
                    .child(div().w(px(44.0)).text_sm().text_right().child(format!("{value:.0}{unit}")))
            });
            items.push(SettingItem::new(knob.title, field).description(knob.description));
        }
        items
    }

    /// The deck's icons: their tiles, and the names under them and in the chip.
    fn deck_group(&self, labels: SettingItem) -> SettingGroup {
        let mut items = vec![labels];
        items.push(switch(
            "Name in the chip",
            "The chosen item's chip in the input shows its name beside its icon; off, it's just the icon in a circle.",
            Config::chip_label,
            "chipLabel",
        ));
        items.extend(self.knob_items(4, 8));
        SettingGroup::new().title("Deck icons").items(items)
    }

    /// The corners' settings, as sliders.
    fn corners_group(&self, plates: SettingItem) -> SettingGroup {
        let mut items = vec![switch(
            "Corners rounded by hand",
            "Off: the panel's corners are as round as fits the chosen tab, which nests in them with the same room \
             all the way round. On: the panel's corners are as round as the slider below says, and each corner has \
             a handle to drag.",
            Config::bevel_corners,
            "bevelCorners",
        )];
        items.extend(self.knob_items(0, 4));
        items.extend(self.knob_items(8, 10));
        items.push(plates);
        let joined = [("0", "Joined"), ("2", "2 px"), ("4", "4 px"), ("6", "6 px"), ("10", "10 px"), ("16", "16 px")];
        items.push(number_choice(
            "Gaps",
            "Room between the panel and what sits beside it: the side buttons, the handles' plates, and the popup. \
             Joined puts them right against the panel, sharing its border.",
            &joined,
            |config| config.gap() as u64,
            "gap",
        ));
        let own = |title: &str, description: &str, key: &'static str, get: fn(&Config) -> u64| {
            let mut choices = vec![("1000", "Same as the gaps")];
            choices.extend(joined);
            number_choice(title, description, &choices, get, key)
        };
        items.push(own(
            "Side buttons' gap",
            "Room between the panel and the esc and open buttons.",
            "buttonGap",
            |config| own_gap(config, "buttonGap"),
        ));
        items.push(own("Handles' gap", "Room between the panels and the handles' plates.", "handleGap", |config| {
            own_gap(config, "handleGap")
        }));
        items.push(switch(
            "Square corners where parts meet",
            "With room between them, the panel's corner next to a side button is square. Joined parts always \
             meet square.",
            Config::square_joins,
            "squareJoins",
        ));
        SettingGroup::new().title("Corners and gaps").items(items)
    }

    /// The glow's settings, with a preview that shows it as it's set.
    fn glow_group(&self) -> SettingGroup {
        let sliders = self.glow_sliders.clone();
        let since = self.glow_since;
        let preview =
            SettingItem::render(move |_, window, cx| glow_preview(slider_style(&sliders, cx), since, window, cx));
        let mut items = vec![preview];
        for (knob, slider) in GLOW_KNOBS.iter().zip(&self.glow_sliders) {
            let slider = slider.clone();
            let unit = if knob.key == "glowDepth" { " px" } else { "%" };
            let field = SettingField::render(move |_, _, cx| {
                let value = slider.read(cx).value().start().round();
                h_flex()
                    .w(px(260.0))
                    .gap_3()
                    .child(div().flex_1().child(Slider::new(&slider)))
                    .child(div().w(px(44.0)).text_sm().text_right().child(format!("{value:.0}{unit}")))
            });
            items.push(SettingItem::new(knob.title, field).description(knob.description));
        }
        let sliders = self.glow_sliders.clone();
        items.push(SettingItem::render(move |_, _, _| {
            let sliders = sliders.clone();
            h_flex().child(Button::new("glow-reset").label("Back to the default glow").small().on_click(
                move |_, window, cx| {
                    save(cx, |config| config.reset_glow());
                    let style = Store::get(cx).config.glow_style();
                    for (knob, slider) in GLOW_KNOBS.iter().zip(&sliders) {
                        slider.update(cx, |slider, cx| slider.set_value((knob.get)(&style).round(), window, cx));
                    }
                },
            ))
        }));
        SettingGroup::new()
            .title("Glow")
            .description(
                "The light that shines in from the popup's rim while an answer comes, and flashes when you switch deck items.",
            )
            .items(items)
    }

    /// How the liquid in the chosen tab's frame moves, as swipely's Animation tab: the liquid
    /// itself, what moves it, and what floats in it.
    fn animation_page(&self) -> SettingPage {
        let mut page = SettingPage::new("Animation");
        let groups = [
            ("Body", "The gel the chosen tab is made of: how it's thrown from pill to pill, stretches and lands."),
            ("Liquid", "A real liquid, simulated inside the chosen tab's frame and held in by its outline."),
            (
                "Motion",
                "What else moves it: each switch shakes it, moving the launcher sloshes it, and typing pushes it.",
            ),
            (
                "Shallows",
                "The letters you type and the chosen tab's icon and label sit on the liquid: under them it runs \
                 shallow, and each new letter pushes it aside.",
            ),
            ("Sparkles and ink", "Flakes the liquid carries, and the ink each item pours in from its icon's colour."),
            (
                "Performance",
                "What the liquid may spend in Windows' Balanced mode: how fine it is, how often it steps, and how \
                 often it's drawn. Best performance uses the same detail at 120 fps.",
            ),
            (
                "Battery saver",
                "What the liquid may spend while Windows saves energy (Energy saver or Best power efficiency). \
                 Default keeps Oryx's own choice.",
            ),
        ];
        for (n, (group, description)) in groups.into_iter().enumerate() {
            let mut items = Vec::new();
            for (knob, slider) in oryx_win::goo::KNOBS.iter().zip(&self.goo_sliders).filter(|(k, _)| k.group == group) {
                if knob.exact {
                    let (key, min, max, get) = (knob.key, knob.min, knob.max, knob.get);
                    let field = SettingField::number_input(
                        NumberFieldOptions { min: min as f64, max: max as f64, step: 500.0 },
                        move |cx: &App| get(&Store::get(cx).config.goo_physics()).round() as f64,
                        move |value: f64, cx: &mut App| {
                            let value = value.round().clamp(min as f64, max as f64) as i64;
                            if Store::get(cx).config.signed_of(key) != Some(value) {
                                save(cx, |config| config.set_signed(key, value));
                            }
                        },
                    );
                    items.push(SettingItem::new(knob.title, field).description(knob.description));
                    continue;
                }
                let slider = slider.clone();
                let (unit, show) = (knob.unit, knob.show);
                let field = SettingField::render(move |_, _, cx| {
                    let value = slider.read(cx).value().start().round();
                    let text = show.map_or_else(|| format!("{value:.0}{unit}"), |show| show(value));
                    h_flex()
                        .w(px(340.0))
                        .gap_3()
                        .child(div().flex_1().child(Slider::new(&slider)))
                        .child(div().w(px(132.0)).text_sm().text_right().child(text))
                });
                items.push(SettingItem::new(knob.title, field).description(knob.description));
            }
            if n == groups.len() - 1 {
                let sliders = self.goo_sliders.clone();
                items.push(SettingItem::render(move |_, _, _| {
                    let sliders = sliders.clone();
                    h_flex().child(Button::new("goo-reset").label("Back to the default liquid").small().on_click(
                        move |_, window, cx| {
                            save(cx, |config| config.reset_goo());
                            let physics = Store::get(cx).config.goo_physics();
                            for (knob, slider) in oryx_win::goo::KNOBS.iter().zip(&sliders) {
                                slider.update(cx, |slider, cx| {
                                    slider.set_value((knob.get)(&physics).round(), window, cx)
                                });
                            }
                        },
                    ))
                }));
            }
            page = page.group(SettingGroup::new().title(group).description(description).items(items));
        }
        let engine_debug = switch(
            "Engine debug line",
            "Under the input, the frame-time governor as it runs (power mode, frame rate, step, liquid cells, the \
             frame's work against its budget) and how far the frame record has got. The record itself is always \
             kept, in %LOCALAPPDATA%\\Oryx\\engine-frames.csv.",
            Config::engine_debug,
            "engineDebug",
        );
        page.group(SettingGroup::new().title("Debug").item(engine_debug))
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

    fn deck_page(&self, view: &View, cx: &App) -> SettingPage {
        let deck_view = view.clone();
        let board = SettingItem::render(move |_, _, cx| deck_board(&deck_view, cx));
        let reset_view = view.clone();
        let reset = SettingItem::render(move |_, _, _| {
            let reset_view = reset_view.clone();
            Button::new("reset-deck").label("Reset to the default deck").small().ghost().on_click(move |_, _, cx| {
                let deck = default_deck(cx);
                save_deck(cx, &deck);
                select(&reset_view, None, cx);
            })
        });
        let mut page = SettingPage::new("Deck").group(
            SettingGroup::new()
                .description(
                    "Click an item to change it, drag it to move it. The first item that takes text gets it when nothing else matches.",
                )
                .items([board, reset]),
        );
        if let Some(editor) = self.item_editor(view, cx) {
            page = page.group(editor);
        }
        page
    }

    #[expect(clippy::too_many_lines, reason = "196 lines: split in cleanup step 3")]
    fn item_editor(&self, view: &View, cx: &App) -> Option<SettingGroup> {
        let id = self.selected.clone()?;
        let item = current_deck(cx).items.into_iter().find(|item| item.id == id)?;
        let kind = item.kind();
        let mut items = Vec::new();
        let kinds: Vec<(&str, &str)> = ItemKind::ALL.iter().map(|k| (k.name(), kind_label(*k))).collect();
        let v = view.clone();
        items.push(SettingItem::new(
            "Type",
            SettingField::dropdown(options(kinds), move |cx: &App| item_value(&v, cx, |item| item.kind.clone()), {
                let v = view.clone();
                move |value: SharedString, cx: &mut App| edit_selected(&v, cx, |item| item.kind = value.to_string())
            }),
        ));
        // Inputs keep their place whatever the type, so each one always edits the same field.
        items.push(text_field(
            view,
            "Name",
            "Shown under the icon.",
            |item| item.label.clone(),
            |item, text| item.label = text,
        ));
        items.extend(icon_fields(view, &item, cx));
        if let Some((title, description)) = kind.and_then(template_help) {
            items.push(text_field(
                view,
                title,
                description,
                |item| item.template.clone(),
                |item, text| item.template = text,
            ));
        }
        match kind {
            Some(ItemKind::App) => {
                let apps: Vec<(SharedString, SharedString)> =
                    std::iter::once((SharedString::default(), "Pick an app".into()))
                        .chain(Store::get(cx).apps.iter().map(|(id, name)| (id.clone().into(), name.clone().into())))
                        .collect();
                items.push(pick(view, "App", "Text goes in through the link or command line above when there is one; otherwise it's copied and the app opens.", apps, |item| item.app.clone(), |item, value| {
                    item.app = value
                }));
            }
            Some(ItemKind::Link) => {
                let presets: Vec<(SharedString, SharedString)> =
                    std::iter::once((SharedString::default(), "Your own link".into()))
                        .chain(deck::web_presets().map(|p| (p.name.into(), preset_label(p).into())))
                        .collect();
                items.push(pick(
                    view,
                    "Website",
                    "Sites are grouped by company. Picking one fills in the name, icon and link.",
                    presets,
                    |item| deck::web_preset_of(item).map(|p| p.name.to_string()).unwrap_or_default(),
                    |item, value| {
                        deck::apply_web_preset(item, &value);
                    },
                ));
                items.push(pick(
                    view,
                    "Opens",
                    "In the answer popup: a light page to look through under the launcher, and what you click there opens in the browser. Return on the page opens it in the browser too. \"Like every website\" follows Settings → Look.",
                    options([("", "Like every website"), ("browser", "In the browser"), ("popup", "In the answer popup first")]),
                    |item| match item.popup() {
                        Some(true) => "popup".into(),
                        Some(false) => "browser".into(),
                        None => String::new(),
                    },
                    |item, value| {
                        item.set_popup(match value.as_str() {
                            "popup" => Some(true),
                            "browser" => Some(false),
                            _ => None,
                        })
                    },
                ));
            }
            Some(ItemKind::Text) => {
                items.push(pick(
                    view,
                    "Then",
                    "What happens to the text.",
                    options([
                        (deck::THEN_COPY, "Copy it"),
                        (deck::THEN_SHARE, "Share it"),
                        (deck::THEN_OPEN, "Open it as a link"),
                    ]),
                    |item| item.then.clone(),
                    |item, value| item.then = value,
                ));
                items.push(pick(
                    view,
                    "Typed text joins with",
                    "How what you type is added to the saved text.",
                    options([("", "A space"), (deck::SEP_NEWLINE, "A new line"), (deck::SEP_NONE, "Nothing")]),
                    |item| item.sep.clone(),
                    |item, value| item.sep = value,
                ));
            }
            Some(ItemKind::Terminal) => {
                let mut shells = vec![("", "The shell from General")];
                shells.extend(CommandShell::ALL.iter().map(|s| (s.key(), s.label())));
                items.push(pick(
                    view,
                    "Shell",
                    "",
                    options(shells),
                    |item| item.app.clone(),
                    |item, value| item.app = value,
                ));
            }
            Some(ItemKind::Ask) => {
                let models: Vec<(SharedString, SharedString)> =
                    std::iter::once((SharedString::default(), "The popup's model, from Settings → AI".into()))
                        .chain(
                            ai::info()
                                .models
                                .iter()
                                .filter(|m| m.status.usable() && !oryx_win::meaning::is_embedder(&m.id))
                                .map(|m| {
                                    let memory = m.memory().map(|mem| format!(", needs {mem}")).unwrap_or_default();
                                    (m.id.clone().into(), format!("{}{memory}", ai::short_name(&m.id)).into())
                                }),
                        )
                        .collect();
                items.push(pick(
                    view,
                    "Model",
                    "Which downloaded model this item asks. It keeps the graphics that model runs on in Settings → AI.",
                    models,
                    |item| item.model().unwrap_or_default().to_string(),
                    |item, value| item.set_model(&value),
                ));
                items.push(pick(
                    view,
                    "Sources",
                    "Whether this item searches your sources before it answers.",
                    options([
                        ("", "As in Settings → Sources"),
                        ("on", "Use sources, else answer from the model"),
                        ("only", "Only answer from sources"),
                        ("off", "The model alone, no sources"),
                    ]),
                    |item| item.sources().to_string(),
                    |item, value| item.set_sources(&value),
                ));
            }
            Some(ItemKind::Settings) => {
                let pages: Vec<(SharedString, SharedString)> =
                    std::iter::once((SharedString::default(), "Settings home".into()))
                        .chain(
                            oryx_win::settings::PAGES
                                .iter()
                                .filter(|p| p.open.starts_with("ms-settings:"))
                                .map(|p| (p.open.into(), p.name.into())),
                        )
                        .collect();
                items.push(pick(
                    view,
                    "Page",
                    "",
                    pages,
                    |item| item.template.clone(),
                    |item, value| item.template = value,
                ));
            }
            _ => {}
        }
        let v = view.clone();
        items.push(SettingItem::render(move |_, _, _| {
            let (copy, remove, done) = (v.clone(), v.clone(), v.clone());
            h_flex()
                .gap_2()
                .child(Button::new("duplicate-item").label("Duplicate").small().outline().on_click(move |_, _, cx| {
                    let Some(id) = selected(&copy, cx) else { return };
                    let mut deck = current_deck(cx);
                    if let Some(index) = deck.items.iter().position(|item| item.id == id) {
                        let at = deck.duplicate(index);
                        let new_id = deck.items[at].id.clone();
                        save_deck(cx, &deck);
                        select(&copy, Some(new_id), cx);
                    }
                }))
                .child(Button::new("remove-item").label("Remove").small().danger().on_click(move |_, _, cx| {
                    let Some(id) = selected(&remove, cx) else { return };
                    let mut deck = current_deck(cx);
                    deck.items.retain(|item| item.id != id);
                    save_deck(cx, &deck);
                    select(&remove, None, cx);
                }))
                .child(
                    Button::new("done-item")
                        .label("Done")
                        .small()
                        .primary()
                        .on_click(move |_, _, cx| select(&done, None, cx)),
                )
        }));
        Some(SettingGroup::new().title(format!("Edit \"{}\"", item.label)).items(items))
    }
}

/// The icon's source: automatic, a letter or emoji, a file, or any app's icon; then the field
/// for the letter or the file.
fn icon_fields(view: &View, item: &DeckItem, cx: &App) -> Vec<SettingItem> {
    let store = Store::get(cx);
    let choices: Vec<(SharedString, SharedString)> = [
        ("", "Automatic: the app's or the website's"),
        (ICON_GLYPH, "A letter or emoji"),
        (ICON_FILE, "A picture or icon file"),
    ]
    .into_iter()
    .map(|(value, label)| (value.into(), label.into()))
    .chain(store.apps.iter().map(|(id, name)| (format!("app:{id}").into(), format!("{name}'s icon").into())))
    .collect();
    let (read, write) = (view.clone(), view.clone());
    let source = SettingItem::new(
        "Icon",
        SettingField::scrollable_dropdown(
            choices,
            move |cx: &App| item_value(&read, cx, |item| icon_source(item).to_string()),
            move |value: SharedString, cx: &mut App| match value.as_ref() {
                ICON_FILE => choose_icon_file(&write, cx),
                ICON_GLYPH => edit_selected(&write, cx, |item| {
                    if icon_source(item) != ICON_GLYPH {
                        item.icon = deck::glyph(&DeckItem { icon: String::new(), ..item.clone() });
                    }
                }),
                other => edit_selected(&write, cx, |item| item.icon = other.to_string()),
            },
        ),
    )
    .description("Pick an app to use its icon.");
    let mut fields = vec![source];
    match icon_source(item) {
        ICON_GLYPH => fields.push(text_field(
            view,
            "Letter or emoji",
            "Up to three letters, or an emoji.",
            |item| item.icon.clone(),
            |item, text| item.icon = text,
        )),
        ICON_FILE => {
            let path = deck::icon_file(item).unwrap_or_default().to_string();
            let failed = store.file_icons_failed.contains(&path);
            let chooser = view.clone();
            let description = if failed {
                format!("{path}\nOryx couldn't read an icon from this file, so it shows the first letter.")
            } else {
                path
            };
            fields.push(
                SettingItem::new(
                    "Icon file",
                    SettingField::render(move |_, _, _| {
                        let chooser = chooser.clone();
                        Button::new("icon-file")
                            .label("Choose another")
                            .small()
                            .outline()
                            .on_click(move |_, _, cx| choose_icon_file(&chooser, cx))
                    }),
                )
                .description(SharedString::from(description)),
            );
        }
        _ => {}
    }
    fields
}

const ICON_GLYPH: &str = "glyph";
const ICON_FILE: &str = "file";

/// Which choice of the Icon dropdown the item's icon is.
fn icon_source(item: &DeckItem) -> &str {
    if item.icon.is_empty() || item.icon.starts_with("app:") {
        &item.icon
    } else if item.icon.starts_with("file:") {
        ICON_FILE
    } else {
        ICON_GLYPH
    }
}

/// Asks for a picture or icon file (.png, .svg, .ico, .exe, .dll) and makes it the selected
/// item's icon. Cancelling keeps the icon as it was.
fn choose_icon_file(view: &View, cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Use as icon".into()),
    });
    let view = view.clone();
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = picked.await else { return };
        let Some(path) = paths.into_iter().next() else { return };
        let path = path.to_string_lossy().to_string();
        cx.update(|cx| {
            super::file_icon::reload(&path, cx);
            edit_selected(&view, cx, |item| item.icon = format!("file:{path}"));
        });
    })
    .detach();
}

/// Adds a new item of a type at the end of a row and opens its editor.
fn add_item(view: &View, kind: ItemKind, row: usize, cx: &mut App) {
    let mut deck = current_deck(cx);
    let label = match kind {
        ItemKind::Link => "New link",
        ItemKind::App => "New app",
        ItemKind::Ask => "Ask",
        other => kind_label(other),
    };
    let mut item = DeckItem::new(kind, label);
    match kind {
        ItemKind::Link => item.template = "https://www.google.com/search?q={q}".into(),
        ItemKind::Timer => item.template = "5m".into(),
        _ => {}
    }
    item.row = row;
    let id = item.id.clone();
    deck.items.push(item);
    save_deck(cx, &deck);
    select(view, Some(id), cx);
}

/// Asks for the models folder.
fn kiwix_size(bytes: u64) -> String {
    oryx_win::kiwix::size_label(bytes)
}

/// 19191219 → "19,191,219".
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn edit_sources(cx: &mut App, f: impl FnOnce(&mut Vec<oryx_win::kiwix::Source>)) {
    let mut list = Store::get(cx).config.sources();
    f(&mut list);
    save(cx, |config| config.set_sources(&list));
}

fn choose_sources_dir(cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Keep sources here".into()),
    });
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = picked.await else { return };
        let Some(path) = paths.into_iter().next() else { return };
        cx.update(|cx| save(cx, |config| config.set_text("sourcesDir", &path.to_string_lossy())));
    })
    .detach();
}

/// Asks for .zim files and adds them to the sources, on.
fn choose_zim_file(cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some("Add as source".into()),
    });
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = picked.await else { return };
        cx.update(|cx| {
            edit_sources(cx, |list| {
                for path in paths {
                    let file = path.to_string_lossy().to_string();
                    if file.to_lowercase().ends_with(".zim") && !list.iter().any(|s| s.file.eq_ignore_ascii_case(&file))
                    {
                        list.push(oryx_win::kiwix::Source { file, on: true, url: String::new(), size: 0 });
                    }
                }
            })
        });
    })
    .detach();
}

fn choose_models_dir(cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Keep models here".into()),
    });
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = picked.await else { return };
        let Some(path) = paths.into_iter().next() else { return };
        cx.update(|cx| save(cx, |config| config.set_text("aiModelsDir", &path.to_string_lossy())));
    })
    .detach();
}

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

/// "Google Maps", but "YouTube · Google", so each company's sites read as one group.
fn preset_label(preset: &deck::Preset) -> String {
    if preset.name.starts_with(preset.provider) {
        preset.name.to_string()
    } else {
        format!("{}  ·  {}", preset.name, preset.provider)
    }
}

fn kind_label(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::App => "App",
        ItemKind::Terminal => "Terminal command",
        ItemKind::Link => "Link",
        ItemKind::Copy => "Copy",
        ItemKind::Share => "Share",
        ItemKind::Text => "Saved text",
        ItemKind::Timer => "Timer",
        ItemKind::Settings => "Settings page",
        ItemKind::Screenshot => "Screenshot",
        ItemKind::Ask => "Ask the model",
    }
}

/// The template's name and help for each type that has one.
fn template_help(kind: ItemKind) -> Option<(&'static str, &'static str)> {
    Some(match kind {
        ItemKind::Link => ("Link", "{q} is where the typed text goes; {amazon} is your Amazon store's domain."),
        ItemKind::App => {
            ("Link or command line", "Optional: a link like spotify:search:{q}, or arguments like -search \"{q}\".")
        }
        ItemKind::Copy => ("Text", "What's copied; {q} is the typed text. Empty copies just the typed text."),
        ItemKind::Share => ("Text", "What's shared; {q} is the typed text. Empty shares just the typed text."),
        ItemKind::Text => ("Saved text", "Typed text is added to it, or goes where {q} is."),
        ItemKind::Timer => ("Length", "Used when nothing is typed, like 5m or 1h30m."),
        ItemKind::Terminal => ("Command", "Runs with the typed text added, or where {q} is. Empty runs what's typed."),
        ItemKind::Ask => (
            "Extra instruction",
            "Optional: added to the instruction from AI for this item, like \"Answer in Italian.\"",
        ),
        ItemKind::Settings | ItemKind::Screenshot => return None,
    })
}

fn text_field(
    view: &View,
    title: &'static str,
    description: &'static str,
    get: fn(&DeckItem) -> String,
    set: fn(&mut DeckItem, String),
) -> SettingItem {
    let (read, write) = (view.clone(), view.clone());
    SettingItem::new(
        title,
        SettingField::input(
            move |cx: &App| item_value(&read, cx, get),
            move |text: SharedString, cx: &mut App| edit_selected(&write, cx, |item| set(item, text.to_string())),
        ),
    )
    .description(description)
}

fn pick(
    view: &View,
    title: &'static str,
    description: &'static str,
    choices: Vec<(SharedString, SharedString)>,
    get: fn(&DeckItem) -> String,
    set: fn(&mut DeckItem, String),
) -> SettingItem {
    let (read, write) = (view.clone(), view.clone());
    let item = SettingItem::new(
        title,
        SettingField::scrollable_dropdown(
            choices,
            move |cx: &App| item_value(&read, cx, get),
            move |value: SharedString, cx: &mut App| edit_selected(&write, cx, |item| set(item, value.to_string())),
        ),
    );
    if description.is_empty() { item } else { item.description(description) }
}

/// Hands the saved remaps to the keyboard hook.
fn apply_remaps(cx: &App) {
    super::remapper::set(Store::get(cx).config.active_remaps());
}

fn save_remaps(cx: &mut App, entries: &[RemapEntry]) {
    save(cx, |config| config.set_remaps(entries));
    apply_remaps(cx);
}

/// Starts or stops waiting for a shortcut for one side of a remap.
fn set_recording(view: &View, recording: Option<(usize, bool)>, cx: &mut App) {
    if let Some(view) = view.upgrade() {
        view.update(cx, |view, cx| {
            view.recording = recording;
            view.remap_note = None;
            cx.notify();
        });
    }
    super::remapper::record(recording.is_some());
}

/// A shortcut pressed while settings was recording; None when cancelled or timed out.
pub fn recorded(keys: Option<Hotkey>, cx: &mut App) {
    let Some(OpenWindow(handle)) = cx.try_global::<OpenWindow>() else { return };
    let handle = *handle;
    let view = handle.update(cx, |root, _, _| root.view().clone().downcast::<SettingsWindow>().ok()).ok().flatten();
    let Some(view) = view else { return };
    let Some((index, to)) = view.read(cx).recording else { return };
    let mut note = None;
    if let Some(keys) = keys {
        if !to && !keys.has_modifier() {
            note = Some("A shortcut to remap needs Ctrl, Alt, Shift or Win.");
        } else {
            let mut entries = Store::get(cx).config.remaps();
            if let Some(entry) = entries.get_mut(index) {
                if to {
                    entry.to = keys.to_string();
                } else {
                    entry.from = keys.to_string();
                }
                let taken = !to && entries.iter().enumerate().any(|(i, e)| i != index && e.from == keys.to_string());
                if taken {
                    note = Some("That shortcut is remapped already; the first one wins.");
                }
                save_remaps(cx, &entries);
            }
        }
    }
    view.update(cx, |view, cx| {
        view.recording = None;
        view.remap_note = note;
        cx.notify();
    });
}

/// A box that shows one side of a remap and records it when clicked.
fn key_box(view: &View, side: (usize, bool), text: &str, waiting: bool) -> Button {
    let label = if waiting {
        "Press keys…".to_string()
    } else if text.is_empty() {
        "Click to set".to_string()
    } else {
        text.to_string()
    };
    let id = if side.1 { ("remap-to", side.0) } else { ("remap-from", side.0) };
    let button = Button::new(id).label(label).small().w(px(200.0));
    let button = if waiting { button.primary() } else { button.outline() };
    let view = view.clone();
    button.on_click(move |_, _, cx| {
        let now = view.upgrade().and_then(|v| v.read(cx).recording);
        set_recording(&view, if now == Some(side) { None } else { Some(side) }, cx);
    })
}

/// Changes the remap at `index` and saves.
fn edit_remap(cx: &mut App, index: usize, change: impl FnOnce(&mut RemapEntry)) {
    let mut entries = Store::get(cx).config.remaps();
    if let Some(entry) = entries.get_mut(index) {
        change(entry);
        save_remaps(cx, &entries);
    }
}

/// Whether a remap's app is a program added by its file rather than an app from the list.
fn is_program_path(app: &str) -> bool {
    app.contains('\\') || app.contains('/')
}

/// What a remap's app is called in its list.
fn app_name(app: &str, cx: &App) -> String {
    if is_program_path(app) {
        let name = std::path::Path::new(app).file_stem().map(|n| n.to_string_lossy().to_string());
        return name.unwrap_or_else(|| app.to_string());
    }
    let apps = &Store::get(cx).apps;
    apps.iter().find(|(id, _)| id == app).map(|(_, name)| name.clone()).unwrap_or_else(|| "An app that's gone".into())
}

/// Lets the user pick a program file: it joins every remap's list and is ticked for this one.
fn choose_program(index: usize, cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Open with this shortcut".into()),
    });
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = picked.await else { return };
        let Some(path) = paths.into_iter().next() else { return };
        let path = path.to_string_lossy().to_string();
        cx.update(|cx| {
            save(cx, |config| config.add_remap_program(&path));
            edit_remap(cx, index, |entry| {
                if !entry.apps.contains(&path) {
                    entry.toggle_app(&path);
                }
            });
        });
    })
    .detach();
}

/// The trigger of a remap's app checklist: the ticked apps' names, or "Send keys".
fn apps_summary(entry: &RemapEntry, cx: &App) -> String {
    if !entry.opens_app() {
        return "Send keys".into();
    }
    entry.apps.iter().map(|app| app_name(app, cx)).collect::<Vec<_>>().join(", ")
}

/// The checklist of what the remap at `index` opens: "Send keys", the added programs, then the
/// apps, filtered by the search box. A click ticks or unticks and leaves the list open.
fn app_checklist(index: usize, search: &gpui::Entity<InputState>, cx: &App) -> gpui::AnyElement {
    let theme = cx.theme().clone();
    let store = Store::get(cx);
    let entry = store.config.remaps().get(index).cloned().unwrap_or_default();
    let query = search.read(cx).value().trim().to_lowercase();
    let mut choices: Vec<(String, String)> = vec![(String::new(), "Send keys".into())];
    let programs = store.config.remap_programs();
    choices.extend(programs.iter().map(|p| (p.clone(), app_name(p, cx))));
    choices.extend(store.apps.iter().map(|(id, name)| (id.clone(), name.clone())));
    // A ticked app that's no longer installed still shows, so it can be unticked.
    for app in &entry.apps {
        if !choices.iter().any(|(id, _)| id == app) {
            choices.push((app.clone(), app_name(app, cx)));
        }
    }
    let rows = choices
        .into_iter()
        .filter(|(_, name)| query.is_empty() || name.to_lowercase().contains(&query))
        .enumerate()
        .map(|(row, (id, name))| {
            let ticked = if id.is_empty() { !entry.opens_app() } else { entry.apps.contains(&id) };
            h_flex()
                .id(("remap-app-choice", row))
                .w_full()
                .px_2()
                .py_1()
                .gap_2()
                .rounded(px(4.0))
                .cursor_pointer()
                .hover(|style| style.bg(theme.secondary))
                .child(div().flex_1().overflow_hidden().text_ellipsis().child(name))
                .children(ticked.then(|| Icon::new(IconName::Check).text_color(theme.primary)))
                .on_click(move |_, _, cx| {
                    edit_remap(cx, index, |entry| {
                        if id.is_empty() {
                            entry.apps.clear();
                        } else {
                            entry.toggle_app(&id);
                        }
                    })
                })
        });
    v_flex()
        .w(px(320.0))
        .gap_2()
        .child(Input::new(search).small())
        .child(div().id("remap-app-list").max_h(px(320.0)).overflow_y_scroll().child(v_flex().children(rows)))
        .into_any_element()
}

/// Removes the remap at `index`, after asking.
fn delete_remap(view: &View, index: usize, window: &mut Window, cx: &mut App) {
    let Some(entry) = Store::get(cx).config.remaps().get(index).cloned() else { return };
    let message = if entry.from.is_empty() {
        "Delete this remap?".to_string()
    } else {
        format!("Delete the {} remap?", entry.from)
    };
    let answer = window.prompt(gpui::PromptLevel::Warning, &message, None, &["Delete", "Cancel"], cx);
    let view = view.clone();
    cx.spawn(async move |cx| {
        if answer.await != Ok(0) {
            return;
        }
        cx.update(|cx| {
            set_recording(&view, None, cx);
            let mut entries = Store::get(cx).config.remaps();
            // Only if the list didn't change while the question was up.
            if entries.get(index) == Some(&entry) {
                entries.remove(index);
                save_remaps(cx, &entries);
            }
        });
    })
    .detach();
}

const SHORTCUT_WIDTH: f32 = 170.0;
const OPENS_WIDTH: f32 = 260.0;
const ICON_WIDTH: f32 = 28.0;

fn icon_button(id: (&'static str, usize), icon: gpui_component::Icon, tooltip: &'static str) -> Button {
    Button::new(id).icon(icon).ghost().small().tooltip(tooltip)
}

/// The remaps as a table: gear, shortcut, what it opens, then choose-a-program and delete.
fn remap_table(
    view: &View,
    recording: Option<(usize, bool)>,
    search: &gpui::Entity<InputState>,
    cx: &App,
) -> gpui::AnyElement {
    let theme = cx.theme().clone();
    let entries = Store::get(cx).config.remaps();
    let header = h_flex()
        .gap_2()
        .text_sm()
        .text_color(theme.muted_foreground)
        .child(div().w(px(ICON_WIDTH)))
        .child(div().w(px(SHORTCUT_WIDTH)).child("Shortcut"))
        .child(div().w(px(OPENS_WIDTH)).child("Does"));
    let rows = entries.iter().enumerate().map(|(i, entry)| {
        let gear: gpui::AnyElement = if entry.opens_app() {
            Popover::new(("remap-options", i))
                .trigger(icon_button(("remap-gear", i), Icon::new(IconName::Settings), "How it opens"))
                .content(move |_, _, cx| remap_options(i, cx))
                .into_any_element()
        } else {
            icon_button(("remap-gear", i), Icon::new(IconName::Settings), "Only for apps")
                .disabled(true)
                .into_any_element()
        };
        let (list_search, open_search) = (search.clone(), search.clone());
        let opens = Popover::new(("remap-apps", i))
            .trigger(
                Button::new(("remap-apps-button", i))
                    .label(apps_summary(entry, cx))
                    .small()
                    .outline()
                    .w(px(OPENS_WIDTH)),
            )
            .on_open_change(move |open, window, cx| {
                if *open {
                    open_search.update(cx, |search, cx| search.set_value("", window, cx));
                }
            })
            .content(move |_, _, cx| app_checklist(i, &list_search, cx));
        let sends = (!entry.opens_app())
            .then(|| key_box(view, (i, true), &entry.to, recording == Some((i, true))).w(px(SHORTCUT_WIDTH)));
        let (program_view, delete_view) = (view.clone(), view.clone());
        let broken = !entry.from.is_empty() && (entry.opens_app() || !entry.to.is_empty()) && entry.parse(i).is_none();
        h_flex()
            .gap_2()
            .items_center()
            .child(div().w(px(ICON_WIDTH)).child(gear))
            .child(key_box(view, (i, false), &entry.from, recording == Some((i, false))).w(px(SHORTCUT_WIDTH)))
            .child(opens)
            .children(sends)
            .child(icon_button(("remap-program", i), Icon::new(IconName::FolderOpen), "Choose a program").on_click(
                move |_, _, cx| {
                    set_recording(&program_view, None, cx);
                    choose_program(i, cx);
                },
            ))
            .child(
                icon_button(("remap-delete", i), Icon::empty().path("icons/trash.svg"), "Delete")
                    .on_click(move |_, window, cx| delete_remap(&delete_view, i, window, cx)),
            )
            .children(broken.then(|| div().text_sm().text_color(theme.danger).child("Can't read this one")))
    });
    let add_view = view.clone();
    let add = Button::new("remap-add").label("+ Add a remap").small().outline().on_click(move |_, _, cx| {
        let mut entries = Store::get(cx).config.remaps();
        entries.push(RemapEntry::default());
        let index = entries.len() - 1;
        save(cx, |config| config.set_remaps(&entries));
        set_recording(&add_view, Some((index, false)), cx);
    });
    let mut table = v_flex().w_full().gap_2();
    if !entries.is_empty() {
        table = table.child(header);
    }
    table.children(rows).child(h_flex().child(add)).into_any_element()
}

/// The gear's choices for the app remap at `index`.
fn remap_options(index: usize, cx: &App) -> gpui::AnyElement {
    let entry = Store::get(cx).config.remaps().get(index).cloned().unwrap_or_default();
    let theme = cx.theme().clone();
    let heading = |text: &'static str| div().text_sm().text_color(theme.muted_foreground).child(text);
    let running = match entry.if_running {
        IfRunning::Focus => 0,
        IfRunning::New => 1,
        IfRunning::Restart => 2,
    };
    v_flex()
        .gap_3()
        .p_1()
        .w(px(240.0))
        .child(heading("Opens it"))
        .child(
            RadioGroup::vertical(("remap-focus", index))
                .child(Radio::new("front").label("In front"))
                .child(Radio::new("background").label("In the background"))
                .selected_index(Some(entry.background as usize))
                .on_click(move |choice, _, cx| edit_remap(cx, index, |e| e.background = *choice == 1)),
        )
        .child(heading("If it's running"))
        .child(
            RadioGroup::vertical(("remap-running", index))
                .child(Radio::new("focus").label("Bring its window forward"))
                .child(Radio::new("new").label("Open a new one"))
                .child(Radio::new("restart").label("Restart it"))
                .selected_index(Some(running))
                .on_click(move |choice, _, cx| {
                    let choice = match choice {
                        1 => IfRunning::New,
                        2 => IfRunning::Restart,
                        _ => IfRunning::Focus,
                    };
                    edit_remap(cx, index, |e| e.if_running = choice)
                }),
        )
        .children((entry.if_running == IfRunning::Restart).then(|| {
            Checkbox::new(("remap-ask", index))
                .label("Ask before restarting")
                .checked(entry.ask_restart)
                .on_click(move |on, _, cx| edit_remap(cx, index, |e| e.ask_restart = *on))
        }))
        .into_any_element()
}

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

/// A deck cell: just the icon; its name shows on hover.
fn cell_face(icon: gpui::AnyElement) -> gpui::Div {
    v_flex().w(px(CELL_WIDTH)).h(px(CELL_HEIGHT)).flex_none().items_center().justify_center().child(icon)
}

/// The item's icon as the launcher shows it: the app's, the website's, or its glyph.
fn item_icon(item: &DeckItem, cx: &App) -> gpui::AnyElement {
    let store = Store::get(cx);
    let tile = tile(cx.theme());
    if let Some(image) = deck::icon_file(item).and_then(|path| store.file_icons.get(path)) {
        return tile.child(gpui::img(image.clone()).size(px(CELL_ICON * 0.7))).into_any_element();
    }
    if let Some(image) = deck::icon_app(item).and_then(|id| store.app_icons.get(id)) {
        return tile.child(gpui::img(image.clone()).size(px(CELL_ICON * 0.7))).into_any_element();
    }
    if let Some(image) = deck::site_host(item).and_then(|host| store.site_icons.get(&host)) {
        return tile.child(gpui::img(image.clone()).size(px(CELL_ICON * 0.6))).into_any_element();
    }
    let badge = ai::ask_badge(item, &store.config);
    let face = match badge.as_ref().and_then(|(host, _)| store.site_icons.get(*host)) {
        Some(image) => tile.child(gpui::img(image.clone()).size(px(CELL_ICON * 0.6))).into_any_element(),
        None => glyph_icon(&deck::glyph(item), cx.theme()),
    };
    match badge {
        Some((_, version)) if !version.is_empty() => super::launcher::badged(face, version, CELL_ICON, cx),
        _ => face,
    }
}

/// The rounded square every deck icon sits on.
/// Black, so the tiles stand out from the row behind them.
fn tile(_theme: &gpui_component::Theme) -> gpui::Div {
    div()
        .size(px(CELL_ICON))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(CELL_ICON / 4.0))
        .bg(gpui::black())
        .text_color(gpui::white())
}

fn glyph_icon(text: &str, theme: &gpui_component::Theme) -> gpui::AnyElement {
    tile(theme).text_size(px(CELL_ICON * 0.5)).child(text.to_string()).into_any_element()
}

/// Moves the dragged item into the gap shown at (row, place), counting the row's other items.
fn drop_item(view: &View, dragged: &Dragged, cx: &mut App) {
    let slot = view.upgrade().and_then(|v| v.read(cx).slot);
    set_drag(view, None, None, cx);
    let Some((row, place)) = slot else { return };
    let mut deck = current_deck(cx);
    let Some(index) = deck.items.iter().position(|item| item.id == dragged.id) else { return };
    let others: Vec<usize> = deck.rows()[row].iter().copied().filter(|&i| i != index).collect();
    match others.get(place) {
        Some(&target) => {
            deck.move_before(index, target);
        }
        None => {
            deck.move_to_row(index, row);
        }
    }
    save_deck(cx, &deck);
}

fn set_drag(view: &View, dragging: Option<String>, slot: Option<(usize, usize)>, cx: &mut App) {
    if let Some(view) = view.upgrade() {
        view.update(cx, |view, cx| {
            if view.dragging != dragging || view.slot != slot {
                view.dragging = dragging;
                view.slot = slot;
                cx.notify();
            }
        });
    }
}

fn set_slot(view: &View, slot: (usize, usize), cx: &mut App) {
    if let Some(view) = view.upgrade() {
        view.update(cx, |view, cx| {
            if view.slot != Some(slot) {
                view.slot = Some(slot);
                cx.notify();
            }
        });
    }
}

/// The deck as the launcher shows it: rows of items, a + at the end of each row for a new
/// item, and a + under the last row for a new row. Items move by dragging.
#[expect(clippy::too_many_lines, reason = "148 lines: split in cleanup step 3")]
fn deck_board(view: &View, cx: &App) -> gpui::AnyElement {
    let deck = current_deck(cx);
    let chosen = selected(view, cx);
    let theme = cx.theme().clone();
    let rows = deck.rows();
    let row_count = rows.len();
    // While dragging, the dragged item leaves its place and a gap opens where it would land.
    let (dragging, slot) = match view.upgrade() {
        Some(v) if cx.has_active_drag() => (v.read(cx).dragging.clone(), v.read(cx).slot),
        _ => (None, None),
    };
    let gap = || {
        div()
            .w(px(CELL_WIDTH))
            .h(px(CELL_HEIGHT))
            .flex_none()
            .rounded(px(8.0))
            .border_2()
            .border_dashed()
            .border_color(theme.accent)
            .into_any_element()
    };
    let board = v_flex().gap_2().children(rows.into_iter().enumerate().map(|(row, indexes)| {
        let shown: Vec<usize> =
            indexes.into_iter().filter(|&i| dragging.as_deref() != Some(deck.items[i].id.as_str())).collect();
        let count = shown.len();
        let mut cells: Vec<gpui::AnyElement> = shown
            .into_iter()
            .enumerate()
            .map(|(place, index)| {
                let item = &deck.items[index];
                let dragged = Dragged { id: item.id.clone(), icon: deck::glyph(item) };
                let on = chosen.as_deref() == Some(item.id.as_str());
                let (click_view, click_id) = (view.clone(), item.id.clone());
                let (start_view, move_view) = (view.clone(), view.clone());
                let hover = theme.secondary;
                let label = SharedString::from(item.label.clone());
                cell_face(item_icon(item, cx))
                    .id(SharedString::from(format!("cell-{}", item.id)))
                    .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(label.clone()).build(window, cx))
                    .rounded(px(8.0))
                    .cursor_pointer()
                    .when(on, |cell| cell.bg(theme.accent).text_color(theme.accent_foreground))
                    .when(!on, |cell| cell.hover(move |style| style.bg(hover)))
                    .on_click(move |_, _, cx| select(&click_view, Some(click_id.clone()), cx))
                    .on_drag(dragged, move |dragged, _, _, cx| {
                        set_drag(&start_view, Some(dragged.id.clone()), Some((row, place)), cx);
                        cx.new(|_| DragPreview(dragged.clone()))
                    })
                    .on_drag_move::<Dragged>(move |event, _, cx| {
                        let at = event.event.position;
                        if event.bounds.contains(&at) {
                            // The left half opens the gap before this item, the right half after it.
                            let after = at.x > event.bounds.center().x;
                            set_slot(&move_view, (row, place + usize::from(after)), cx);
                        }
                    })
                    .into_any_element()
            })
            .collect();
        if let Some((slot_row, place)) = slot
            && slot_row == row
        {
            cells.insert(place.min(count), gap());
        }
        let add_view = view.clone();
        let menu_view = view.clone();
        // One split pill: + adds a link, the arrow lists every type to add.
        let half = |button: Button| {
            button.ghost().small().rounded(gpui_component::button::ButtonRounded::None).h_full().w(px(28.0))
        };
        let add = h_flex()
            .h(px(30.0))
            .flex_none()
            .items_center()
            .rounded_full()
            .overflow_hidden()
            .border_1()
            .border_color(theme.muted_foreground.opacity(0.35))
            .bg(theme.background)
            .child(
                half(Button::new(SharedString::from(format!("add-{row}"))).icon(IconName::Plus))
                    .tooltip("Add a link to this row")
                    .on_click(move |_, _, cx| add_item(&add_view, ItemKind::Link, row, cx)),
            )
            .child(div().w(px(1.0)).h(px(16.0)).bg(theme.muted_foreground.opacity(0.4)))
            .child(
                half(Button::new(SharedString::from(format!("add-kind-{row}"))).icon(IconName::ChevronDown))
                    .tooltip("Add an item of a type")
                    .dropdown_menu(move |mut menu, _, _| {
                        for kind in ItemKind::ALL {
                            let view = menu_view.clone();
                            menu = menu.item(
                                PopupMenuItem::new(kind_label(kind))
                                    .on_click(move |_, _, cx| add_item(&view, kind, row, cx)),
                            );
                        }
                        menu
                    }),
            );
        let empty = deck.items.iter().all(|item| deck.row_of(item) != row);
        let remove_row = (empty && row_count > 1).then(|| {
            Button::new(SharedString::from(format!("remove-row-{row}"))).label("Remove row").xsmall().ghost().on_click(
                move |_, _, cx| {
                    let mut deck = current_deck(cx);
                    deck.remove_row(row);
                    save_deck(cx, &deck);
                },
            )
        });
        let (row_view, drop_view) = (view.clone(), view.clone());
        let (slot_row, row_count_now) = (slot.map(|(r, _)| r), count);
        h_flex()
            .id(SharedString::from(format!("row-{row}")))
            .w_full()
            .p_1()
            .gap_1()
            .flex_wrap()
            .rounded(px(10.0))
            .bg(theme.muted)
            .on_drag_move::<Dragged>(move |event, _, cx| {
                // Into another row: the gap starts at its end, then follows the items.
                if event.bounds.contains(&event.event.position) && slot_row != Some(row) {
                    set_slot(&row_view, (row, row_count_now), cx);
                }
            })
            .on_drop(move |dragged: &Dragged, _, cx| drop_item(&drop_view, dragged, cx))
            .children(cells)
            .child(add)
            .children(remove_row)
    }));
    let add_row = (row_count < deck::MAX_ROWS).then(|| {
        h_flex()
            .id("add-row")
            .w_full()
            .h(px(36.0))
            .items_center()
            .justify_center()
            .rounded(px(10.0))
            .border_1()
            .border_dashed()
            .border_color(theme.border)
            .text_color(theme.muted_foreground)
            .cursor_pointer()
            .hover(|style| style.bg(theme.secondary))
            .child("+ Add a row")
            .on_click(|_, _, cx| {
                let mut deck = current_deck(cx);
                deck.set_rows(deck.rows + 1);
                save_deck(cx, &deck);
            })
    });
    v_flex().w_full().gap_2().child(board).children(add_row).into_any_element()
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

/// A small panel with the glow inside it as set, going through what it shows in the popup:
/// the waiting light, the neon while an answer is written, and its fade.
fn glow_preview(
    style: oryx_win::glow::Style,
    since: std::time::Instant,
    window: &mut Window,
    cx: &mut App,
) -> gpui::AnyElement {
    use super::launcher::{Glow, PANEL_RADIUS, glow_layers, inner_light};
    use oryx_win::glow::blend;
    const WAIT: f32 = 3.0;
    const WRITE: f32 = 7.0;
    const FADE: f32 = 1.6;
    const REST: f32 = 1.0;
    const SHIFT: f32 = 0.45;
    let secs = since.elapsed().as_secs_f32();
    let t = secs % (WAIT + WRITE + FADE + REST);
    let now = std::time::Instant::now();
    let layers = if t < WAIT {
        glow_layers(Glow::Waiting, secs, style, None)
    } else if t < WAIT + WRITE {
        let writing = glow_layers(Glow::Writing, secs, style, None);
        let mix = (t - WAIT) / SHIFT;
        if mix < 1.0 { blend(glow_layers(Glow::Waiting, secs, style, None), writing, mix) } else { writing }
    } else if t < WAIT + WRITE + FADE {
        let at = now - std::time::Duration::from_secs_f32(t - WAIT - WRITE);
        glow_layers(Glow::Ending(at), secs, style, None)
    } else {
        Vec::new()
    };
    window.request_animation_frame();
    let theme = cx.theme();
    div()
        .w_full()
        .flex()
        .justify_center()
        .py_2()
        .child(
            div()
                .relative()
                .w(px(420.0))
                .h(px(120.0))
                .child(
                    div()
                        .size_full()
                        .rounded(px(PANEL_RADIUS))
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.background)
                        .p_4()
                        .text_sm()
                        .text_color(theme.foreground)
                        .child(
                            "The sky looks blue because air scatters short, blue wavelengths of sunlight \
                             much more than long, red ones.",
                        ),
                )
                .child(inner_light(&layers, [PANEL_RADIUS; 4])),
        )
        .into_any_element()
}
