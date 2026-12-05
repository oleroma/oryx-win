//! The launcher window: the deck, the input and results under it, and showing and hiding.

use super::catalog::{self, ScanResult};
use super::handoff::{self, Job, Target};
use super::store::{self, Store};
use super::{ai, answer_window, answers, command, kiwix, rates, suggest, timers};
use super::{hold, launch, reveal};
use futures::StreamExt;
use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Entity, KeyBinding, MouseButton, Pixels, RenderImage, ScrollHandle, SharedString,
    Subscription, Task, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions, actions, anchored, deferred,
    div, img, point, px, size,
};
use gpui_component::input::{InputEvent, Textarea, TextareaState};
use gpui_component::text::TextView;
use gpui_component::{ActiveTheme, Icon, IconName, Root, Sizable};
use oryx_win::apps::{AppEntry, Catalog};
use oryx_win::config::{AiLoad, AsYouType, StayOpen};
use oryx_win::deck::{self, Deck, DeckItem, ItemKind};
use oryx_win::icons::IconPixels;
use oryx_win::latency::{LatencyStats, ms};
use oryx_win::search::rank;
use oryx_win::shellcmd::Shell;
use oryx_win::system::SystemAction;
use oryx_win::{calc, duration, settings, shellcmd, units};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows::Win32::Foundation::HWND;

mod deck_pills;
mod drag;
mod glow;
mod layout;
mod render;
mod replies;
mod results;

pub use self::deck_pills::badged;
use self::drag::*;
use self::glow::*;
pub use self::glow::{glow_layers, inner_light};
use self::render::*;
use self::replies::*;
use self::results::*;

actions!(
    oryx,
    [
        Dismiss,
        SelectNext,
        SelectPrevious,
        TogglePin,
        ToggleDeck,
        OpenSettings,
        BackspaceChip,
        NextTarget,
        PreviousTarget,
        Deck1,
        Deck2,
        Deck3,
        Deck4,
        Deck5,
        Deck6,
        Deck7,
        Deck8,
        Deck9
    ]
);

const CONTEXT: &str = "Launcher";
/// The window's height in DIPs while it shows only the input.
pub const INPUT_HEIGHT: f32 = 56.0;
const ROW_HEIGHT: f32 = 40.0;
const ICON: f32 = 28.0;
/// Space around the results list and the status line.
const LIST_PADDING: f32 = 6.0;
const STATUS_HEIGHT: f32 = 30.0;
/// The colour of the deck's strip, darker than the frame standing out of it.
fn deck_strip(cx: &App) -> gpui::Hsla {
    let bg = cx.theme().background;
    if cx.theme().mode.is_dark() {
        gpui::Hsla { l: bg.l * 0.5, ..bg }
    } else {
        gpui::Hsla { l: (bg.l - 0.07).max(0.0), ..bg }
    }
}

/// How much dimmer each pill is, a pill further from the chosen tab, and the dimmest they get.
const PILL_FADE_STEP: f32 = 0.18;
const PILL_FADE_LEAST: f32 = 0.3;
/// How far in the deck's row fades from each end, in pill heights.
const ROW_FADE: f32 = 3.0;

/// The deepest the chosen tab's shadow on its neighbours reaches, in DIPs.
const TAB_SHADOW_MAX: f32 = 12.0;
/// The widest a deck pill's label gets, in DIPs; a longer one is cut short.
const PILL_LABEL_MAX: f32 = 160.0;
/// How far inside where the deck row's end fades start its pills are cut, in DIPs.
const FADE_CLEAR: f32 = 3.0;
/// Room between neighbouring deck pills, in DIPs, half each side.
const PILL_GAP: f32 = 4.0;
/// What the goo's grid was picked for: Liquid detail, Liquid rate, power mode, screen Hz and the
/// frame rate set for the mode (0 its own).
type GridKey = (i32, i32, oryx_win::frame_gov::Power, i32, i32);
/// The Oryx pill's label: the first pill of the deck, where the text goes to Oryx's own search.
const SEARCH_LABEL: &str = "Oryx";
/// The Oryx pill's icon (Oryx's own, from `assets/oryx.ico`).
const SEARCH_ICON: &[u8] = include_bytes!("../../../assets/oryx-128.png");
/// The share of the third pill past the chosen one a long row keeps in view at its right end.
const ROW_PEEK: f32 = 0.34;
/// A typed letter's font size, as a share of the input's line height (for Shallows).
const INPUT_GLYPH_EM: f32 = 0.72;
/// The most typed letters Shallows reads: beyond them a long text would only cost time.
const SHALLOW_MOST_LETTERS: usize = 400;
const DECK_PADDING: f32 = PILL_GAP / 2.0;

/// A side button's left and top in the launcher, its width and height, and its outline from
/// its own top left, in DIPs.
type SidePiece = (f32, f32, f32, f32, Vec<(f32, f32)>);

/// The panel and the popup under it are parts of one shape, cut across by the gap between
/// them (the pill split): its corners round the whole of it, so they can grow until it's a
/// pill standing up. In DIPs, as last laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Outline {
    /// The panel's top left in the window.
    left: f32,
    top: f32,
    width: f32,
    /// The panel's height, and the popup's under the gap, 0 with none.
    panel: f32,
    gap: f32,
    popup: f32,
    /// The corners asked for, and how they blend.
    radius: f32,
    smoothing: f32,
}

impl Outline {
    /// The whole shape's height, from the panel's top to the popup's bottom.
    fn height(self) -> f32 {
        if self.popup > 0.0 { self.panel + self.gap + self.popup } else { self.panel }
    }

    /// How round the corners are drawn: no rounder than half the shape's shorter side.
    fn round(self) -> f32 {
        self.radius.min(self.width.min(self.height()) / 2.0).max(0.0)
    }

    fn panel_cut(self) -> super::shape::Cut {
        super::shape::Cut { top: 0.0, height: self.height() }
    }

    fn popup_cut(self) -> super::shape::Cut {
        super::shape::Cut { top: self.panel + self.gap, height: self.height() }
    }
}

/// How the deck's cells are laid out (Settings → Look): each icon tile sits in the middle of
/// its cell, with the same room all round it, and the chosen item's highlight follows the
/// tile's shape that much further out, so everything lines up around the tiles.
#[derive(Clone, Copy, Debug, PartialEq)]
struct DeckLook {
    labels: bool,
    tile: f32,
    room: f32,
    /// The tile's corner radius as a share of its side.
    round: f32,
    smoothing: f32,
    /// The room between the deck's items and the panel's edge, which grows with the panel's
    /// corners so the items stay clear of their curve.
    pad: f32,
}

impl DeckLook {
    fn from(config: &oryx_win::config::Config) -> Self {
        DeckLook {
            labels: config.deck_labels(),
            tile: config.tile_size(),
            room: config.tile_room(),
            round: config.tile_radius(),
            smoothing: config.tile_smoothing(),
            pad: DECK_PADDING,
        }
    }

    fn cell_height(self) -> f32 {
        self.tile + self.room * 2.0
    }

    /// A pill's and the tab's corner radius: round ends.
    fn pill_round(self) -> f32 {
        self.cell_height() / 2.0 - PILL_GAP / 2.0
    }

    /// The icon tile's corner radius in a pill: the pill's, as far in as the tile is from the
    /// pill's edge, so the tile's corner and the pill's share one centre.
    fn tile_round(self) -> f32 {
        (self.pill_round() - (self.room - PILL_GAP / 2.0)).clamp(0.0, self.tile / 2.0)
    }
}
const PLACEHOLDER: &str = "Type an app name, or a sentence for the deck";
/// The least room an answer takes, in DIPs; it grows with its text up to the screen's bottom.
const ANSWER_MIN: f32 = 90.0;
/// The handle under the answer that drags its height.
const HANDLE_HEIGHT: f32 = reveal::MARGIN_TOP;
/// Room between the page view and its panel's edge: its border.
const PAGE_INSET: f32 = 1.0;
/// The room the answer card's passages take, and its answer, in DIPs.
const CARD_SOURCES_HEIGHT: f32 = 132.0;
const CARD_ANSWER_HEIGHT: f32 = 60.0;
/// How long typing pauses before the answer card looks in the sources.
const CARD_DELAY: Duration = Duration::from_millis(600);

/// The answer card above the results: passages from the offline sources for what's typed,
/// and in "answer" mode a short answer from them, as you type.
struct Card {
    query: String,
    passages: Vec<oryx_win::kiwix::Passage>,
    /// The answer, in "answer" mode.
    text: String,
    /// Still showing the last question's passages and answer, until the new ones come.
    stale: bool,
    /// Asked and waiting for the first words: the glow in the panel shimmers meanwhile.
    busy: bool,
    /// When it finished, for the glow's fade.
    done_at: Option<std::time::Instant>,
    answering: bool,
    /// The model that answered, for the answer page.
    model: String,
    stop: Arc<AtomicBool>,
    _task: Task<()>,
}

impl Drop for Card {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// What the card's thread sends back.
enum CardEvent {
    /// The question went out.
    Started,
    Model(String),
    Passages(Vec<oryx_win::kiwix::Passage>),
    Text(String),
    Done,
}

/// An Ask item's answer, which shows instead of the results while its chip stays.
struct Reply {
    question: String,
    /// Its conversation in the answers history, which it's kept in once done.
    conversation: String,
    /// The model answering, once known.
    model: Option<String>,
    text: String,
    /// Shown before the first word: starting the server, loading the model, thinking.
    waiting: Option<String>,
    error: Option<String>,
    done: bool,
    /// When it finished, for the glow's fade.
    done_at: Option<std::time::Instant>,
    /// The passages from the offline sources the answer cites as [n]; None when none were searched.
    sources: Option<Vec<oryx_win::kiwix::Passage>>,
    /// Tells the request's thread to stop reading.
    stop: Arc<AtomicBool>,
    scroll: ScrollHandle,
    _task: Task<()>,
}

/// What a pinned item keeps while another item has the chip: its text, its finished answer,
/// and its page, kept loaded out of sight.
struct Pin {
    text: String,
    reply: Option<Reply>,
    page: Option<(String, String)>,
}

impl Drop for Reply {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// One line in the results.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    /// An app or Settings page, by its catalog index.
    Entry(usize),
    /// Hands the text to the Settings app's own search.
    SearchSettings,
    /// One of Google's suggestions, by index.
    Suggestion(usize),
    /// An app or Settings page found by meaning, by its catalog index. Shown after the
    /// matches by name, and only opened when picked.
    Meaning(usize),
}

pub struct Launcher {
    hwnd: isize,
    input: Entity<TextareaState>,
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
    rows: Vec<Row>,
    /// The math answer shown after the text; it replaces the results.
    answer: Option<String>,
    /// Where the answer was drawn last frame, to redraw once the text's end has moved.
    answer_at: std::cell::Cell<Option<Pixels>>,
    /// The config version last shown, to pick up changes made elsewhere.
    config_version: u64,
    /// Whether deck cells show their names, from the config.
    deck_look: DeckLook,
    /// The panel and popup's shape, as last laid out.
    outline: Outline,
    /// Where GPUI last laid the panel and the popup out in the window, in DIPs: the panel's
    /// left, top, width and height, and the popup's top and height.
    laid_out: std::rc::Rc<std::cell::Cell<[f32; 6]>>,
    /// Shown instead of results while a `!cmd` is typed.
    hint: Option<String>,
    suggestions: Vec<String>,
    /// The text `suggestions` are for, so stale ones never show.
    suggested_for: String,
    /// The text a request is out for.
    suggesting: String,
    suggest_task: Option<Task<()>>,
    /// Apps and Settings pages found by meaning, and the text they're for.
    meaning: (String, Vec<usize>),
    meaning_task: Option<Task<()>>,
    /// Tab's wait on a website item before its page shows.
    page_wait: Option<Task<()>>,
    /// Moved with the arrow keys; None highlights the top match.
    selected: Option<usize>,
    submit_when_loaded: bool,
    status: Option<SharedString>,
    status_timer: Option<Task<()>>,
    /// The tallest the window may be on its monitor, in DIPs.
    max_height: f32,
    /// The drags under way: the popup's handle, the launcher, its sides and corners, and the split.
    drags: Drags,
    /// The window held still while a handle is dragged, the launcher drawn inside it.
    hold: Hold,
    /// Pinned deck items.
    pinning: Pinning,
    /// How the prompt's lines fit: the input row's height, the launcher raised for it, and the window's cut.
    prompt_fit: PromptFit,
    /// Where the deck's rows and the chosen pill were last drawn.
    deck_spots: DeckSpots,
    /// The shape the last frame was planned with, and how many times a frame came out
    /// otherwise, for the log.
    planned: Outline,
    missed: u32,
    /// How tall the input row is while a popup shows, in DIPs: set as the popup opens to what
    /// the prompt took then, and by dragging the split between them; the prompt scrolls inside
    /// it instead of taking room from the popup. 0 while no popup shows.
    split: f32,
    /// The wheel's movement counted out into item steps.
    wheel_steps: oryx_win::wheel::Steps,
    /// The answer's height its handle was dragged to, from the settings; 0 fits the text.
    answer_size: f32,
    /// While Tab or a click moves between items that each show a popup, the popup keeps its
    /// height until the next one has something to show, so it doesn't close and open again.
    answer_hold: f32,
    /// When a deck item was last chosen, for the glow's pulse.
    pulse_at: Option<std::time::Instant>,
    /// The neon colour of each deck icon worked out so far, by where the icon comes from.
    tints: HashMap<String, Option<[f32; 3]>>,
    /// A page shown in the answer popup, and the text it was opened for: typing something else
    /// closes it.
    page: Option<(String, String)>,
    page_task: Option<Task<()>>,
    /// Asks from the answer's source links to show an article in the page view.
    page_requests: futures::channel::mpsc::UnboundedSender<String>,
    scroll: ScrollHandle,
    deck: Deck,
    /// One per deck row that has items, so each row scrolls sideways on its own.
    deck_scrolls: Vec<ScrollHandle>,
    /// Website icons for Link items by host; a host is asked for once per run.
    site_icons: HashMap<String, Arc<gpui::Image>>,
    site_icons_asked: std::collections::HashSet<String>,
    /// The deck item the typed text goes to, by id, shown as a chip before the input.
    chip: Option<String>,
    reply: Option<Reply>,
    card: Option<Card>,
    /// The text whose card Esc took away, so it doesn't come back for the same text.
    card_dismissed: Option<String>,
    /// The glow's clock and the glow shown now and before.
    glow: GlowClock,
    /// The liquid filling the chosen tab's frame, and how far it has run, in the glow's steps
    /// since `goo_since`.
    goo: oryx_win::goo::Runner,
    /// The goo's sound: each switch clicks as swipely's items do, on the engine's synth.
    sound: oryx_win::sound::Sound,
    /// The liquid's clock and what it is still to feel, and the chosen tab's spring.
    liquid: Liquid,
    /// The frame-time governor and what it follows.
    gov: Governor,
    tab_top: Option<f32>,
    _subscriptions: Vec<Subscription>,
}

/// The drags under way: the popup's handle, the launcher, its sides and corners, and the split.
#[derive(Default)]
struct Drags {
    /// A drag of the answer's handle.
    resizing: Option<Drag>,
    /// Follows the mouse while the handle is dragged.
    /// Counts the drags followed, so a new one takes over from the one before.
    drag_run: u64,
    /// How far dragging the handle has lifted the launcher above its place, until it shows again.
    lift: f32,
    /// A drag of the handle above the panel, which moves the whole launcher.
    moving: Option<Move>,
    /// A drag of one of the panel's sides, which widens or narrows it about its middle.
    widening: Option<Widen>,
    /// A drag of one of the corners, changing how round they all are.
    rounding: Option<Round>,
    /// The corner grips the cursor is over, each as (grip, corner): their corner's mark lights.
    corner_hover: std::collections::HashSet<(usize, usize)>,
    /// A drag of the split between the input and the popup.
    split_drag: Option<SplitDrag>,
}

/// The window held still while a handle is dragged, the launcher drawn inside it.
#[derive(Default)]
struct Hold {
    /// While a handle is dragged, the window stays put, as tall as the launcher could reach,
    /// and the launcher is drawn inside it from `frame_top`: moving and resizing are then only
    /// drawing, with no window moved or resized a frame before it's drawn again, which made
    /// the bottom jump. The window's top, in DIPs from the work area's top.
    frame: Option<f32>,
    /// A frame is on its way in or out: drags only note where they are until it's there.
    framing: bool,
    /// Where the launcher's top is drawn while the frame holds, in the same DIPs.
    frame_top: f32,
    /// The frame's top from when it's asked for until it's let go, while `frame` may still be
    /// on its way.
    held: Option<f32>,
}

/// Pinned deck items.
#[derive(Default)]
struct Pinning {
    /// The chip is pinned (right-click it): hiding keeps it, its text, and its page or answer,
    /// and they come back after a restart.
    pinned: bool,
    /// Every pinned item, by id, with what it keeps while another has the chip: Tab back to
    /// it and it's as it was left.
    pins: HashMap<String, Pin>,
    /// The pinned chip from the settings has been put back since Oryx started.
    pin_restored: bool,
    /// Where the pinned items' pills other than the chosen one are, the same way.
    pin_spots: std::cell::RefCell<Vec<(f32, f32, f32)>>,
}

/// How the prompt's lines fit: the input row's height, the launcher raised for it, and the window's cut.
struct PromptFit {
    /// How tall the prompt's text box is with one line, as laid out: what the text needs is
    /// worked out from it and the text's lines before each frame, never a frame behind.
    input_one: std::rc::Rc<std::cell::Cell<f32>>,
    /// How much taller than one line the prompt's text wants the input row now.
    input_wanted: f32,
    /// How much taller than one line the input row is: a wrapped prompt grows the launcher
    /// upward.
    input_extra: f32,
    /// How far the launcher has gone up for the prompt's extra lines.
    input_raised: f32,
    /// How far the panel's top still lags below where a new line of the prompt put it, in
    /// DIPs: it slides up to it, and the deck with it, uncovering the new line from under the
    /// deck's shade. 0 when settled.
    input_lag: f32,
    /// Whether the prompt has more lines than the row has room for, the first ones under the
    /// deck.
    input_capped: bool,
    /// Whether the window was opened tall, from the push zone's line near the screen's top to
    /// the one near its bottom, and holds still around the launcher until it hides: it grows,
    /// shrinks and moves up and down only drawn inside it.
    tall: bool,
    /// The part of the window its cut keeps, top and bottom in DIPs, and since when: it takes
    /// in more at once, but lets go of room only a moment later, once the launcher is drawn
    /// where it went.
    clip_span: std::cell::Cell<((f32, f32), std::time::Instant)>,
    clip_span_task: Option<Task<()>>,
    /// The lag the deck started sliding up from, and when.
    lag_from: Option<(f32, std::time::Instant)>,
    /// The prompt's row as last noted in the log.
    prompt_logged: (usize, oryx_win::prompt::Rows),
}

impl Default for PromptFit {
    fn default() -> Self {
        PromptFit {
            input_one: Default::default(),
            input_wanted: 0.0,
            input_extra: 0.0,
            input_raised: 0.0,
            input_lag: 0.0,
            input_capped: false,
            tall: false,
            clip_span: std::cell::Cell::new(((0.0, f32::MAX), std::time::Instant::now())),
            clip_span_task: None,
            lag_from: None,
            prompt_logged: Default::default(),
        }
    }
}

/// Where the deck's rows and the chosen pill were last drawn.
#[derive(Default)]
struct DeckSpots {
    /// Where the chosen item's pill is in the panel, as last laid out: its left, right and top,
    /// in DIPs from the panel's top-left. Its tab rises from the input to there.
    tab_at: std::cell::Cell<Option<(f32, f32, f32)>>,
    /// The last Tab went back (Shift+Tab): a long row then shows the chosen pill at its right.
    cycled_back: bool,
    /// Where a long deck row is seen from, round its loop: its length along from its first
    /// item's start to the panel's left end, in DIPs.
    deck_view: std::cell::Cell<f32>,
    /// How far the chosen pill's row slid in the last frame drawn, DIPs (right positive).
    deck_slid: std::cell::Cell<f32>,
    /// Where the chosen pill's left end was in the last frame drawn, DIPs from the row's start
    /// in the panel: the next pill is the copy round the loop beside it.
    deck_tab_x: std::cell::Cell<Option<f32>>,
}

/// The liquid's clock and what it is still to feel, and the chosen tab's spring.
struct Liquid {
    /// The liquid as drawn now: the newest the goo's thread had when it was last due.
    goo_shown: std::sync::Arc<oryx_win::goo::Field>,
    goo_secs: f32,
    goo_since: std::time::Instant,
    /// A switch the liquid is still to feel, forward or back: once the new tab is laid out,
    /// so it sloshes and pours where that tab is.
    goo_switch: Option<bool>,
    /// When the sound's clock started (its glide and tune timing count from it).
    sound_epoch: std::time::Instant,
    /// Characters typed (or taken away) that the liquid is still to feel, and how long the
    /// text was, to tell which.
    goo_typed: Vec<bool>,
    /// The chosen tab's way from pill to pill, when it last moved on, and the row it's on.
    tab_spring: oryx_win::spring::TabSpring,
    tab_spring_at: std::time::Instant,
    /// The liquid grid picked for this PC, and the settings it was picked for (Liquid detail and
    /// rate, power mode, screen Hz).
    goo_cells: Option<(GridKey, i32)>,
    typed_len: usize,
}

impl Default for Liquid {
    fn default() -> Self {
        Liquid {
            goo_shown: Default::default(),
            goo_secs: 0.0,
            goo_since: std::time::Instant::now(),
            goo_switch: None,
            sound_epoch: std::time::Instant::now(),
            goo_typed: Vec::new(),
            tab_spring: Default::default(),
            tab_spring_at: std::time::Instant::now(),
            goo_cells: None,
            typed_len: 0,
        }
    }
}

/// The frame-time governor and what it follows.
struct Governor {
    /// The shared engine's frame-time governor, what it follows (Windows' power mode, the
    /// screen's rate), how long the last render took, ms, and the clock its frames are timed on.
    frame_gov: oryx_win::frame_gov::FrameGov,
    power_watch: super::power::Watch,
    render_ms: f32,
    gov_clock: std::time::Instant,
    gov_written: std::time::Instant,
}

impl Default for Governor {
    fn default() -> Self {
        Governor {
            frame_gov: oryx_win::frame_gov::FrameGov::new(
                oryx_win::frame_gov::Power::Balanced,
                60,
                engine::governor::Base { liquid_cells: 40, liquid_hz: 120, sparkles: 1.0, rim_lobes: 4 },
            ),
            power_watch: Default::default(),
            render_ms: 0.0,
            gov_clock: std::time::Instant::now(),
            gov_written: std::time::Instant::now(),
        }
    }
}

/// The glow's clock and the glow shown now and before.
struct GlowClock {
    /// When the glow's loops began, so each frame knows how far along they are.
    glow_since: std::time::Instant,
    /// The glow shown now and the one before it, and when it changed, so one eases into the other.
    glow_now: Glow,
    glow_was: Glow,
    glow_changed: std::time::Instant,
    /// Draws a frame every 16 ms while the glow shows, so it moves smoothly.
    /// Whether the glow shows, its frames following the display's.
    glow_running: bool,
}

impl Default for GlowClock {
    fn default() -> Self {
        GlowClock {
            glow_since: std::time::Instant::now(),
            glow_now: Glow::Off,
            glow_was: Glow::Off,
            glow_changed: std::time::Instant::now(),
            glow_running: false,
        }
    }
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
            KeyBinding::new("ctrl-d", ToggleDeck, input_context),
            KeyBinding::new("backspace", BackspaceChip, input_context),
            KeyBinding::new("tab", NextTarget, input_context),
            KeyBinding::new("shift-tab", PreviousTarget, input_context),
            KeyBinding::new("ctrl-1", Deck1, input_context),
            KeyBinding::new("ctrl-2", Deck2, input_context),
            KeyBinding::new("ctrl-3", Deck3, input_context),
            KeyBinding::new("ctrl-4", Deck4, input_context),
            KeyBinding::new("ctrl-5", Deck5, input_context),
            KeyBinding::new("ctrl-6", Deck6, input_context),
            KeyBinding::new("ctrl-7", Deck7, input_context),
            KeyBinding::new("ctrl-8", Deck8, input_context),
            KeyBinding::new("ctrl-9", Deck9, input_context),
        ]);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.0), px(0.0)),
                size(px(680.0 + reveal::margin() * 2.0), px(INPUT_HEIGHT)),
            ))),
            titlebar: None,
            focus: false,
            show: false,
            kind: WindowKind::PopUp,
            // See-through around the panels, where the glow spreads.
            window_background: gpui::WindowBackgroundAppearance::Transparent,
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
            // The component root paints the theme's background over the whole window; the
            // launcher's window is see-through around its panels, so it paints none.
            cx.new(|cx| Root::new(view, window, cx).bg(gpui::transparent_black()))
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
        reveal::clear_accent(HWND(hwnd as _));
        store::apply_theme(Some(window), cx);
        let input = Self::new_input(window, cx);
        let subscriptions = Self::subscribe(&input, window, cx);
        let page_requests = Self::listen_for_pages(window, cx);
        let loaded = cached_apps.is_some();
        let icons = cached_icons.into_iter().map(|(id, icon)| (id, render_image(icon))).collect();
        let mut this = Launcher {
            hwnd,
            input,
            cloaked: false,
            stats: LatencyStats::default(),
            catalog: Catalog::with_settings(
                cached_apps.unwrap_or_default(),
                catalog::settings_entries(Store::get(cx).config.shortcuts()),
            ),
            loaded,
            icons,
            pending: Vec::new(),
            rows: Vec::new(),
            answer: None,
            answer_at: Default::default(),
            config_version: 0,
            deck_look: DeckLook::from(&oryx_win::config::Config::default()),
            outline: Outline::default(),
            laid_out: Default::default(),
            hint: None,
            suggestions: Vec::new(),
            suggested_for: String::new(),
            suggesting: String::new(),
            suggest_task: None,
            meaning: (String::new(), Vec::new()),
            meaning_task: None,
            page_wait: None,
            selected: None,
            submit_when_loaded: false,
            status: None,
            status_timer: None,
            max_height: 600.0,
            drags: Drags::default(),
            hold: Hold::default(),
            pinning: Pinning::default(),
            prompt_fit: PromptFit::default(),
            deck_spots: DeckSpots::default(),
            planned: Outline::default(),
            missed: 0,
            split: 0.0,
            wheel_steps: Default::default(),
            answer_size: 0.0,
            answer_hold: 0.0,
            pulse_at: None,
            tints: HashMap::new(),
            page: None,
            page_task: None,
            page_requests,
            scroll: ScrollHandle::new(),
            deck: Deck::default(),
            deck_scrolls: Vec::new(),
            site_icons: HashMap::new(),
            site_icons_asked: Default::default(),
            chip: None,
            reply: None,
            card: None,
            card_dismissed: None,
            glow: GlowClock::default(),
            goo: Default::default(),
            sound: oryx_win::sound::Sound::new(super::audio::start()),
            liquid: Liquid::default(),
            gov: Governor::default(),
            tab_top: None,
            _subscriptions: subscriptions,
        };
        this.load_deck(cx);
        this.publish_apps(cx);
        cx.global_mut::<Store>().app_icons = this.icons.clone();
        this.config_version = Store::get(cx).version;
        this.refresh_results(window, cx);
        this
    }

    /// A text area that sends on Return, one line tall, or growing a line at a time as a long
    /// prompt wraps (Settings → Look).
    fn new_input(window: &mut Window, cx: &mut Context<Self>) -> Entity<TextareaState> {
        let wrap = Store::get(cx).config.wrap_prompts();
        cx.new(|cx| {
            let input = TextareaState::new(window, cx).placeholder(PLACEHOLDER).submit_on_enter(true);
            let mut input = if wrap { input.auto_grow(1, INPUT_LINES) } else { input.rows(1).soft_wrap(false) };
            // No scrollbar: a long prompt scrolls under the deck's shadow instead.
            input.set_scrollbar_renderer(Some(std::rc::Rc::new(|_, _, _| div().into_any_element())));
            input
        })
    }

    /// Typing, Return, the window losing focus and the theme changing.
    fn subscribe(input: &Entity<TextareaState>, window: &mut Window, cx: &mut Context<Self>) -> Vec<Subscription> {
        vec![
            cx.subscribe_in(input, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    // Each character typed or taken away pushes the liquid at the caret, once
                    // it's laid out (see `frame_goo`); a few at a time, as a paste is one push.
                    let len = this.input.read(cx).value().chars().count();
                    let added = len >= this.liquid.typed_len;
                    let count = len.abs_diff(this.liquid.typed_len).clamp(1, 3);
                    this.liquid.typed_len = len;
                    this.liquid.goo_typed.extend(std::iter::repeat_n(added, count));
                    this.refresh_results(window, cx)
                }
                InputEvent::PressEnter { secondary: true, .. } => this.open_answers(window, cx),
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                _ => {}
            }),
            // Clicking anywhere else hides it, unless the settings keep it open: always (Esc
            // closes it), or when the click is on another display.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    return;
                }
                let keep = match Store::get(cx).config.stay_open() {
                    StayOpen::Always => true,
                    StayOpen::OtherDisplay => reveal::cursor_on_other_monitor(this.hwnd()),
                    StayOpen::Never => false,
                };
                if !keep {
                    this.hide(window, cx);
                }
            }),
            cx.observe_window_appearance(window, |_, window, cx| store::apply_theme(Some(window), cx)),
        ]
    }

    /// Asks from the answer's source links to show an article in the page view.
    fn listen_for_pages(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> futures::channel::mpsc::UnboundedSender<String> {
        let (page_requests, mut page_asked) = futures::channel::mpsc::unbounded::<String>();
        cx.spawn_in(window, async move |this, cx| {
            while let Some(url) = page_asked.next().await {
                if this.update_in(cx, |this, window, cx| this.show_page(url, None, true, window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        page_requests
    }

    pub fn hwnd(&self) -> HWND {
        HWND(self.hwnd as _)
    }

    fn visible(&self) -> bool {
        reveal::is_visible(self.hwnd())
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
        super::shell::launcher_shown(Store::get(cx).config.esc_anywhere());
        self.max_height = shown.max_height;
        self.drags.lift = 0.0;
        self.drags.moving = None;
        self.place_in_frame(shown.frame, cx);
        self.drags.widening = None;
        self.prompt_fit.input_raised = 0.0;
        self.prompt_fit.input_lag = 0.0;
        self.prompt_fit.lag_from = None;
        if self.drags.resizing.take().is_some() {
            hold::stop();
        }
        self.answer_size = Store::get(cx).config.answer_height() as f32;
        self.answer_hold = 0.0;
        self.pick_up_config(window, cx);
        self.restore_pin(window, cx);
        self.warm_up(cx);
        // Opening it stirs the liquid: one burst of random swirls.
        self.goo.burst();
        self.fit(window);
        self.input.update(cx, |input, cx| input.focus(window, cx));
        if !shown.cloaked {
            return;
        }
        self.cloaked = true;
        let this = cx.entity().downgrade();
        window.refresh();
        // The next frame's callbacks run before that frame is drawn: the one after it comes
        // once this show's first frame, and the window's cut for it, are on the screen.
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |_, cx| {
                _ = this.update(cx, |this, _| this.uncloak(shown, "first frame"));
            });
        });
        // Never stay invisible if no frame comes.
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            _ = this.update(cx, |this, _| this.uncloak(shown, "fallback timer"));
        })
        .detach();
    }

    /// Where the launcher is drawn in the window: a window shown from hidden stands tall around it.
    fn place_in_frame(&mut self, frame: Option<(f32, f32)>, cx: &mut Context<Self>) {
        match frame {
            // Shown from hidden: the window stands tall around the launcher until it hides.
            Some((frame, top)) => {
                self.hold.frame = Some(frame);
                self.hold.held = Some(frame);
                self.hold.frame_top = top;
                self.prompt_fit.tall = true;
                self.hold.framing = false;
            }
            // Shown again while open: a tall window stays as it is, with the launcher where it is.
            None if self.prompt_fit.tall && self.hold.held.is_some() => {
                if let Some(spot) = self.spot() {
                    let zone = spot.work_height * Store::get(cx).config.push_zone() as f32 / 100.0;
                    self.max_height = reveal::max_height_for(self.hold.frame_top, spot.work_height, zone);
                }
            }
            None => {
                self.hold.frame = None;
                self.hold.held = None;
                self.prompt_fit.tall = false;
            }
        }
    }

    /// Takes in the config file's changes, by hand or in the settings window, since the last show.
    fn pick_up_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match Store::reload_if_changed(cx) {
            Ok(true) => {
                super::remapper::set(Store::get(cx).config.active_remaps());
                super::apply_taps(&Store::get(cx).config);
            }
            Ok(false) => {}
            Err(error) => {
                log::warn!("config: the edited file doesn't parse: {error}");
                self.show_status("Settings file has an error; Oryx keeps the last good settings", window, cx);
            }
        }
        // Changed by hand or in the settings window since the last show.
        let version = Store::get(cx).version;
        if version != self.config_version {
            self.config_version = version;
            let wrap = Store::get(cx).config.wrap_prompts();
            self.input.update(cx, |input, cx| {
                input.set_soft_wrap(wrap, window, cx);
                if wrap {
                    input.set_auto_grow(1, INPUT_LINES, cx);
                } else {
                    input.set_rows(1, cx);
                }
            });
            let settings = catalog::settings_entries(Store::get(cx).config.shortcuts());
            if settings.len() != self.catalog.settings.len() {
                let apps = std::mem::take(&mut self.catalog.apps);
                self.catalog = Catalog::with_settings(apps, settings);
            }
            self.load_deck(cx);
            store::apply_theme(Some(window), cx);
            self.refresh_results(window, cx);
        }
    }

    /// Rates, the model list, website icons, the page view, meanings and the model, made ready
    /// while the text is typed.
    fn warm_up(&mut self, cx: &mut Context<Self>) {
        if Store::get(cx).config.currency_conversion() {
            rates::refresh_if_stale();
        }
        // Ask items show their model's maker and version, so keep the model list fresh.
        let config = &Store::get(cx).config;
        let asks = self.deck.items.iter().any(|item| item.kind() == Some(ItemKind::Ask));
        if asks || config.meaning_sources() || config.meaning_apps() {
            ai::look(ai::Setup::from(config));
        }
        if asks {
            self.load_site_icons(cx);
        }
        // The page view made ahead, so a website's page shows quicker.
        let every = Store::get(cx).config.page_popup();
        if self.deck.items.iter().any(|item| item.opens_in_popup(every)) {
            super::page::warm(self.hwnd);
            // Their sites' connections are opened now, while the text is typed, so a page
            // starts loading at once instead of first looking up and connecting to its site.
            let amazon = handoff::amazon_domain(Store::get(cx).config.amazon());
            let sites = self
                .deck
                .items
                .iter()
                .filter(|item| item.opens_in_popup(every))
                .filter_map(|item| deck::link_target(&item.template.replace("{amazon}", &amazon), "a"))
                .collect();
            super::page::preconnect(sites);
        }
        // New apps get their meaning in the background.
        let setup = ai::Setup::from(&Store::get(cx).config);
        let documents = self.meaning_documents(&setup);
        super::meaning::prepare(setup, documents);
        // Woken while the question is typed, so the answer as you type doesn't wait for loading.
        let config = &Store::get(cx).config;
        if config.ai_load() == AiLoad::Show || config.ai_as_you_type().answers() {
            ai::preload(ai::Setup::from(config));
        }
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
        super::shell::launcher_shown(false);
        self.glow.glow_running = false;
        if self.pinning.pinned {
            // Pinned: everything stays as it is for the next show; the text is kept for a restart.
            self.save_pin(cx);
            return;
        }
        self.input.update(cx, |input, cx| input.set_value("", window, cx));
        if self.chip.is_some() {
            self.chip = None;
            self.input.update(cx, |input, cx| input.set_placeholder(PLACEHOLDER, window, cx));
        }
        self.reply = None;
        self.card = None;
        self.close_page();
        self.status = None;
        self.status_timer = None;
        self.submit_when_loaded = false;
        self.apply_pending(window, cx);
        self.refresh_results(window, cx);
    }

    /// Esc closes the answer popup, whatever it shows (a page, an answer on its way or done),
    /// and the next Esc hides the launcher. It never steps back through what was shown before.
    /// Esc pressed in another app while the launcher shows: what Esc does in the launcher.
    pub fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss(&Dismiss, window, cx);
    }

    fn dismiss(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        // A pinned chip keeps its page or answer: Esc only hides the launcher.
        if self.pinning.pinned {
            return self.hide(window, cx);
        }
        let page = self.page.is_some();
        if page {
            self.close_page();
        }
        // A card stays away for what's typed, so it doesn't come straight back.
        let card = self.card.take().inspect(|card| self.card_dismissed = Some(card.query.clone())).is_some();
        let reply = self.reply.take().is_some();
        if page || card || reply {
            self.fit(window);
            cx.notify();
        } else {
            self.hide(window, cx);
        }
    }
}

impl Render for Launcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Timed for the frame-time governor: the next animated frame hands it in.
        let started = std::time::Instant::now();
        let element = self.render_launcher(window, cx);
        self.gov.render_ms = started.elapsed().as_secs_f32() * 1000.0;
        element
    }
}

/// Room between the main panel and the answer panel under it, and the panels' corners, in DIPs.
pub const PANEL_RADIUS: f32 = 12.0;

/// How long the glow lingers once an answer is written, then fades.
const GLOW_END: Duration = Duration::from_millis(1600);

/// The glow inside the panel: off; a soft white shimmer while the answer is on its way (Esc
/// stops it); shifting neon colours while the model writes; and a short fade once it's done.
#[derive(Clone, Copy, PartialEq)]
pub enum Glow {
    Off,
    Waiting,
    Writing,
    Ending(std::time::Instant),
    /// The chosen item is pinned: its neon burns on, softer than while an answer is written.
    Pinned,
    /// An item is chosen: its tab glows a steady white.
    Chosen,

    /// A short white pulse when a deck item is chosen, by Tab or a click, so the switch shows.
    Pulse(std::time::Instant),
}

/// How bright the light behind the chosen tab and behind pinned pills is.
const PIN_HALO: f32 = 0.5;

/// How bright a pinned item's own glow in the frame is, while it's chosen.
const PIN_GLOW: f32 = 0.7;

/// How bright the rainbow glow is while something is being worked on, before an answer writes.
const WORKING_GLOW: f32 = 0.8;

/// How bright the chosen item's white glow in the frame is.
const CHOSEN_GLOW: f32 = 0.6;

/// How long the pulse on choosing a deck item lasts.
const PULSE: Duration = Duration::from_millis(650);

/// The states the snapshot build draws, to check the launcher's look without showing it.
#[cfg(feature = "snapshot")]
#[derive(Clone, Copy, Debug)]
pub enum Scene {
    Typed,
    Waiting,
    Writing,
    Ending,
    Reply,
}

#[cfg(feature = "snapshot")]
impl Launcher {
    /// Puts the launcher in a state for a picture: a typed question and an answer at some stage.
    pub fn stage(&mut self, scene: Scene, window: &mut Window, cx: &mut Context<Self>) {
        const QUESTION: &str = "why is the sky blue?";
        const ANSWER: &str = "The sky looks blue because air scatters short, blue wavelengths of \
            sunlight much more than long, red ones (Rayleigh scattering). At sunset the light \
            crosses more air, so the blue is scattered away and reds and oranges remain.";
        self.input.update(cx, |input, cx| input.set_value(QUESTION, window, cx));
        self.reply = None;
        let card = |busy: bool, text: &str, done_at: Option<std::time::Instant>| Card {
            query: QUESTION.into(),
            passages: Vec::new(),
            text: text.into(),
            stale: false,
            busy,
            done_at,
            answering: false,
            model: String::new(),
            stop: Arc::new(AtomicBool::new(false)),
            _task: Task::ready(()),
        };
        self.card = match scene {
            Scene::Typed | Scene::Reply => None,
            Scene::Waiting => Some(card(true, "", None)),
            Scene::Writing => Some(card(false, &ANSWER[..90], None)),
            Scene::Ending => Some(card(false, ANSWER, Some(std::time::Instant::now()))),
        };
        if let Scene::Reply = scene {
            self.reply = Some(Reply {
                question: QUESTION.into(),
                conversation: String::new(),
                model: Some("gemma-4-E4B-it-GGUF".into()),
                text: format!("{ANSWER}\n\n{ANSWER}"),
                waiting: None,
                error: None,
                done: false,
                done_at: None,
                sources: None,
                stop: Arc::new(AtomicBool::new(false)),
                scroll: ScrollHandle::new(),
                _task: Task::ready(()),
            });
        }
        cx.notify();
    }
}

/// How long one glow takes to give way to the next, such as the waiting light to the neon.
const GLOW_SHIFT: Duration = Duration::from_millis(450);

/// How many times a second the glow's light changes: it's drawn anew each time, so no more
/// often than the eye needs for its slow shimmer, however fast the display is.
const GLOW_RATE: f32 = 30.0;

/// The goo is drawn at its Frame rate (Settings → Animation → Performance) while its liquid
/// runs faster than this, DIPs a second, anywhere: slower than that, a step at the glow's rate
/// moves nothing a DIP.
const GOO_QUICK: f32 = 24.0;

/// What the glow looks like now: while it changes, the old light eases into the new one.
#[derive(Clone, Copy)]
struct GlowFrame {
    now: Glow,
    was: Glow,
    changed: std::time::Instant,
    since: std::time::Instant,
    style: oryx_win::glow::Style,
    /// The chosen item's icon colour, for the white lights.
    tint: Option<[f32; 3]>,
    /// The panels are light, as in the light theme.
    on_light: bool,
}

impl GlowFrame {
    fn layers(self) -> Vec<oryx_win::glow::Layer> {
        let secs = glow_secs(self.since);
        let mix = glow_secs(self.changed) / GLOW_SHIFT.as_secs_f32();
        // A pulse starts at once; easing it in would swallow it.
        if mix >= 1.0 || matches!(self.now, Glow::Pulse(_)) {
            glow_layers(self.now, secs, self.style, self.tint)
        } else {
            let (was, now) = (
                glow_layers(self.was, secs, self.style, self.tint),
                glow_layers(self.now, secs, self.style, self.tint),
            );
            oryx_win::glow::blend(was, now, mix)
        }
    }

    /// The light, drawn over the panel it shines into: deep colour in the light theme, where
    /// pale light would wash out.
    fn light(self, radii: [f32; 4]) -> gpui::AnyElement {
        let layers = self.layers();
        let layers = if self.on_light { oryx_win::glow::on_light(&layers) } else { layers };
        inner_light(&layers, radii)
    }

    /// The light's layers as `light` draws them: deep colour in the light theme.
    fn light_layers(self) -> Vec<oryx_win::glow::Layer> {
        let layers = self.layers();
        if self.on_light { oryx_win::glow::on_light(&layers) } else { layers }
    }

    fn off(self) -> GlowFrame {
        GlowFrame { now: Glow::Off, was: Glow::Off, ..self }
    }
}

/// Wraps icon pixels for GPUI, which draws BGRA with straight alpha.
fn render_image(icon: IconPixels) -> Arc<RenderImage> {
    let buffer = image::RgbaImage::from_raw(icon.width, icon.height, icon.bgra).unwrap_or_default();
    Arc::new(RenderImage::new([image::Frame::new(buffer)]))
}

/// A half-pill plate under a handle, its flat side toward the panel.
#[derive(Clone, Copy)]
struct Plate {
    radii: [f32; 4],
    smoothing: f32,
    fill: gpui::Hsla,
    border: gpui::Hsla,
}

/// How wide a handle's plate is, in DIPs; it's as tall as the room the handle's gap leaves.
const PLATE_WIDTH: f32 = 96.0;

/// How wide the grip along each side of the panel is, in DIPs, half outside the panel.
const SIDE_GRIP: f32 = 6.0;

/// The least room a side button's label is centred in, in DIPs, so a short stick doesn't
/// crowd it against the end.
const END_LABEL_MIN: f32 = 28.0;

/// A drag of the split between the input and the popup, in DIPs: where the cursor started, and
/// the input row's and the popup's heights then.
#[derive(Clone, Copy, Debug)]
struct SplitDrag {
    from: f32,
    room: f32,
    popup: f32,
}

/// The room between the input's frame and a popup under it, in DIPs: the split's bar with
/// room above and below it.
const SPLIT_ROOM: f32 = 16.0;

/// The split handle's grip, in DIPs: wide, and taller than the gap so it's easy to catch.
const SPLIT_GRIP_WIDTH: f32 = 96.0;
const SPLIT_GRIP_HEIGHT: f32 = 12.0;

/// A drag of one of the panel's sides, in DIPs from the work area's left: where the cursor
/// started and was last, the panel's width and the window's middle then, and which side.
#[derive(Clone, Copy, Debug)]
struct Widen {
    from: f32,
    last: f32,
    width: f32,
    middle: f32,
    side: f32,
}

/// A drag of a corner, in DIPs from the top left of the work area: where the cursor started
/// and was last, the radius then and now, and which way is toward the panel's middle.
#[derive(Clone, Copy, Debug)]
struct Round {
    from: (f32, f32),
    last: (f32, f32),
    radius: f32,
    now: f32,
    inward: (f32, f32),
}

/// How big the grips along each corner's drawn bar are, in DIPs: well past the bar, so it's easy
/// to catch.
const CORNER_GRIP: f32 = 26.0;
/// The bar drawn along each corner's curve: how far inside the edge, how long and how thick,
/// in DIPs, as thick as the other handles' bars.
const CORNER_MARK_INSET: f32 = 5.0;
const CORNER_MARK_LENGTH: f32 = 18.0;
const CORNER_MARK_WIDTH: f32 = 4.0;

/// A drag of the handle above the panel, in DIPs from the top left of the work area: where the
/// cursor and the window started, and where the cursor was last.
#[derive(Clone, Copy, Debug)]
struct Move {
    from: (f32, f32),
    left: f32,
    top: f32,
    last: (f32, f32),
    /// The popup's length, while one shows and moving sets it (Settings → Look): it only gets
    /// shorter, as the bottom margin squeezes it.
    answer: Option<f32>,
}

/// Where a wheel notch lands, while the wheel steps through items.
#[derive(Clone, Copy, Debug)]
enum Wheel {
    Deck,
    Results,
}

/// The most lines a wrapped prompt grows to before it scrolls, however much room is above.
const INPUT_LINES: usize = 60;

/// How long the panel's top takes to slide up to a new line of the prompt.
const INPUT_SLIDE: Duration = Duration::from_millis(320);
/// Room above and below the prompt's lines in the input row, in DIPs; one line still fits in
/// `INPUT_HEIGHT`.
const INPUT_PAD: f32 = 4.0;
/// Room at the input row's ends, in DIPs, and the least room between the curve of a round
/// corner and the chip or text beside it.
const ROW_END_PAD: f32 = 12.0;
const ROW_CLEAR: f32 = 6.0;
/// How far the tab and input's frame is set in from the panel's edges, in DIPs: as far as the
/// deck's pills are, past the panel's border, so a pill at the row's start lines up with it.
const INPUT_WELL_INSET: f32 = 1.0 + DECK_PADDING + PILL_GAP / 2.0;

/// How deep the shade at the prompt's top is, under the deck, in DIPs: a new line slides out
/// of it, and a prompt too long to fit scrolls into it.
const INPUT_SHADE: f32 = 14.0;

/// How far the mouse moves sideways in a drag of the handle before the launcher follows, in
/// DIPs, so a drag meant up or down doesn't nudge it.
const SIDE_SLACK: f32 = 16.0;

/// A drag of the answer's handle, in DIPs from the top left of the screen's work area: where
/// the cursor started, the answer's height then, and the window's top and height limit in its
/// own place (not lifted).
#[derive(Clone, Copy, Debug)]
struct Drag {
    from: f32,
    height: f32,
    top: f32,
    max_height: f32,
    /// How far it was lifted when the drag started.
    lift_from: f32,
    /// Where the mouse was when the drag was last followed: down, counting what it moved past
    /// the line that stops the cursor, and sideways.
    last: f32,
    last_x: f32,
    /// Where the cursor and the window's left started sideways.
    from_x: f32,
    left: f32,
}

fn hwnd_of(window: &Window) -> isize {
    match HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
        _ => panic!("the launcher window has no Win32 handle"),
    }
}

/// Each row's pills from the one at the panel's left end on, how far that one is cut off at
/// the left, and which of them is the chosen pill (in its row only).
type DeckLine = (Vec<usize>, f32, Option<usize>);

/// Where one deck pill is drawn, for `Launcher::deck_pill`.
struct PillSpot {
    index: usize,
    chosen: bool,
    /// How many pills along its row the chosen one is, when the row has it.
    away: Option<usize>,
    /// Its middle, in DIPs from the panel's top-left.
    centre: (f32, f32),
    width: f32,
    /// Where this copy of it round the loop starts in its row, in the chosen pill's row.
    copy_x: Option<f32>,
}

/// The shape's corners and where the input's frame goes, worked out once per frame.
struct FrameGeometry {
    smoothing: f32,
    /// The whole shape's corners, and the answer panel's and the panel's light's.
    shape_radii: [f32; 4],
    answer_radii: [f32; 4],
    light_radii: [f32; 4],
    /// The whole shape from the panel's top left: light and shadow drawn in the panel end at it.
    shape_polygon: Vec<(f32, f32)>,
    popup_shows: bool,
    /// How far the panel's top still lags below a new line of the prompt.
    lag: f32,
    /// The input row has room under it for the split's bar.
    split_room: bool,
    /// Room at the input row's ends, left and right.
    row_pad: (f32, f32),
    /// The panel's body under the deck, and the input row's bottom.
    body_top: f32,
    input_bottom: f32,
    /// The input's frame's top and bottom.
    well: (f32, f32),
    /// How far the text is raised to stay in the frame's middle.
    input_lift: f32,
}

/// The handles around the launcher, made for one frame.
struct Handles {
    move_handle: gpui::AnyElement,
    /// The plate under the answer's handle, when handles have plates.
    bottom_plate: Option<Plate>,
    split: Option<gpui::AnyElement>,
    open_button: Option<gpui::AnyElement>,
    esc_button: Option<gpui::AnyElement>,
    sides: [gpui::AnyElement; 2],
    corners: Vec<gpui::AnyElement>,
}

/// What every result row is drawn with.
struct RowLook {
    highlighted: Option<usize>,
    pins: Vec<String>,
    query: String,
    /// How round a match's background is.
    round: f32,
}
