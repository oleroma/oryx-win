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
const SEARCH_ICON: &[u8] = include_bytes!("../../assets/oryx-128.png");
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
                "always" => true,
                "display" => reveal::cursor_on_other_monitor(this.hwnd()),
                _ => false,
            };
            if !keep {
                this.hide(window, cx);
            }
        }),
        cx.observe_window_appearance(window, |_, window, cx| store::apply_theme(Some(window), cx)),
    ]
    }

    /// Asks from the answer's source links to show an article in the page view.
    fn listen_for_pages(window: &mut Window, cx: &mut Context<Self>) -> futures::channel::mpsc::UnboundedSender<String> {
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

    /// The height the window wants for what it shows now, in DIPs.
    pub fn desired_height(&self) -> f32 {
        let answer = self.answer_height();
        let gap = if answer > 0.0 { reveal::popup_gap() + answer } else { 0.0 };
        (reveal::MARGIN_TOP + self.panel_height() + gap + reveal::MARGIN_BOTTOM).min(self.max_height)
    }

    /// Follows a drag of the answer's handle: the answer's bottom stays under the cursor, down to
    /// a line near the screen's bottom (the push zone, Settings → Look). There the edge and the
    /// cursor stop, and the same mouse movement lifts the whole launcher instead, growing the
    /// answer upward, until the panel's top is as near the screen's top as the line is to its
    /// bottom. Moving back up lowers it again first. It's back in its place the next time it opens.
    ///
    /// Sideways the launcher follows the mouse and stays where it's left.
    fn drag_answer(&mut self, mut drag: Drag, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spot) = self.spot() else { return };
        let config = &Store::get(cx).config;
        let zone = spot.work_height * config.push_zone() as f32 / 100.0;
        let slides = config.side_drag();
        let was = self.desired_height();
        // On a whole pixel, where the cursor can stay.
        // Or sooner, where the answer has grown as tall as the window may be: the edge can't go
        // on from there either.
        let room =
            (drag.max_height - reveal::MARGIN_TOP - reveal::MARGIN_BOTTOM - self.panel_height() - reveal::popup_gap())
                .max(ANSWER_MIN)
                - HANDLE_HEIGHT
                + drag.lift_from;
        let limit = (spot.work_height - zone).min(drag.from + room - drag.height);
        let limit = (limit * spot.scale).round() / spot.scale;
        // A drag that starts with the launcher lifted starts on the line: moving up lowers it.
        let limit = if drag.lift_from > 0.0 { drag.from } else { limit };
        // The panel's top is MARGIN_TOP below the window's.
        let max_lift = (drag.top + reveal::MARGIN_TOP - zone).max(0.0);
        let pushes = zone > 0.0;
        let line = pushes.then(|| spot.origin + (limit * spot.scale).round() as i32);
        hold::set_line(line, (max_lift * spot.scale).round() as i32);
        // Where the mouse would be if the line didn't stop the cursor.
        let pointer = if pushes { spot.cursor + hold::past() as f32 / spot.scale } else { spot.cursor };
        if (pointer - drag.last).abs() < 0.01 && (spot.cursor_x - drag.last_x).abs() < 0.01 {
            return;
        }
        let push = if pushes {
            oryx_win::drag::push(pointer, limit, max_lift)
        } else {
            oryx_win::drag::Push { lift: 0.0, cursor: pointer }
        };
        if pushes && !hold::on() {
            // Nothing holds the cursor on the line, so it's put back there.
            hold::set_past((push.lift * spot.scale).round() as i32);
            if (spot.cursor - push.cursor).abs() > 0.01 {
                reveal::set_cursor_y(self.hwnd(), push.cursor);
            }
        }
        let mut left = spot.left;
        if slides {
            let moved = oryx_win::drag::slide(spot.cursor_x - drag.from_x, SIDE_SLACK);
            left = oryx_win::drag::keep_in(drag.left + moved, spot.width, spot.work_width, reveal::margin());
        }
        drag.last = pointer;
        drag.last_x = spot.cursor_x;
        self.drags.resizing = Some(drag);
        let top = drag.top - push.lift;
        self.max_height = drag.max_height + push.lift;
        self.drags.lift = push.lift;
        self.answer_size = (drag.height + push.cursor - drag.from + push.lift - drag.lift_from).max(ANSWER_MIN);
        // Less than a pixel is nothing to move for.
        let pixel = 0.5 / spot.scale;
        // The launcher lifted grows upward, which the window can't follow without a frame
        // drawn where it was: from then on the window holds still around it.
        if self.hold.held.is_none() && push.lift > 0.0 {
            self.open_frame(&spot, top, true, cx);
        }
        if self.hold.held.is_some() {
            // Only drawn: the window holds still around it.
            self.hold.frame_top = top;
            if (left - spot.left).abs() > pixel {
                self.slide_to(left, cx);
            }
        } else {
            if self.page.is_some() {
                super::page::stretch((self.desired_height() - was) * spot.scale);
            }
            if (top - spot.top).abs() > pixel || (left - spot.left).abs() > pixel {
                self.put(left, top, cx);
            } else {
                self.fit(window);
            }
        }
        cx.notify();
    }

    /// Follows a drag of the handle above the panel: the whole launcher, with its answer, goes
    /// where the mouse takes it on its display, and opens there from then on. A double click
    /// on the handle puts it back in its place. The answer's handle then works the same from wherever it is.
    fn move_launcher(&mut self, mut moving: Move, cx: &mut Context<Self>) {
        let Some(spot) = self.spot() else { return };
        if (spot.cursor - moving.last.1).abs() < 0.01 && (spot.cursor_x - moving.last.0).abs() < 0.01 {
            return;
        }
        moving.last = (spot.cursor_x, spot.cursor);
        let config = &Store::get(cx).config;
        let zone = spot.work_height * config.push_zone() as f32 / 100.0;
        let left = oryx_win::drag::keep_in(
            moving.left + spot.cursor_x - moving.from.0,
            spot.width,
            spot.work_width,
            reveal::margin(),
        );
        // No nearer the top or the bottom than the push zone.
        let top =
            reveal::keep_top(moving.top + spot.cursor - moving.from.1, self.panel_height(), spot.work_height, zone);
        // Where it is now is its place: nothing is lifted, and the answer has the room below it.
        self.drags.lift = 0.0;
        let was = self.desired_height();
        self.max_height = reveal::max_height_for(top, spot.work_height, zone);
        // Squeezed at the bottom margin, the popup keeps the shorter length when moving sets it,
        // so moving back up moves it as it is.
        if let Some(answer) = moving.answer {
            let shown = self.answer_height() - HANDLE_HEIGHT;
            if shown < answer - 0.5 {
                self.answer_size = shown.max(ANSWER_MIN);
                moving.answer = Some(self.answer_size);
            }
        }
        self.drags.moving = Some(moving);
        // Moving alone moves the window as it is. Only where the length changes, squeezed at
        // the bottom margin, does the window hold still from its top down to the margin while
        // the launcher is drawn inside it; and once the launcher is back up at that top, the
        // window takes it again. Both switches keep the window's top where it is, which is
        // where Windows keeps the last frame drawn until the next one comes: grown or shrunk
        // upward instead, the launcher showed for a frame at the screen's top.
        let pixel = 0.5 / spot.scale;
        if let Some(held) = self.hold.held {
            if top < held - pixel && !self.hold.framing {
                self.hold.frame_top = top;
                self.hold.held = None;
                self.prompt_fit.tall = false;
                self.reframe(None, left, top, self.desired_height(), cx);
            } else {
                self.hold.frame_top = top.max(held);
                if (left - spot.left).abs() > pixel {
                    self.slide_to(left, cx);
                }
            }
        } else if (self.desired_height() - was).abs() > pixel && top >= spot.top - pixel {
            self.open_frame(&spot, spot.top, false, cx);
            self.hold.frame_top = top.max(spot.top);
            if (left - spot.left).abs() > pixel {
                self.slide_to(left, cx);
            }
        } else {
            if self.page.is_some() {
                super::page::stretch((self.desired_height() - was) * spot.scale);
            }
            self.put(left, top, cx);
        }
        cx.notify();
    }

    /// How round each of the whole shape's corners is: the panel's, or the panel and the popup
    /// under it as one.
    fn shape_radii(&self, cx: &App) -> [f32; 4] {
        let r = self.corner_radius(cx);
        if self.outline.popup > 0.0 || !self.popup_open() { [r; 4] } else { [r, r, 0.0, 0.0] }
    }

    /// The window's room across for what's drawn in the panel between `from` and `to` DIPs
    /// down it: its left and right, inside the shape's edge and border wherever a corner
    /// curves in between the two. See `shape::between`.
    fn inside_shape(&self, from: f32, to: f32, cx: &App) -> (f32, f32) {
        let outline = self.outline;
        let (w, h) = (outline.width, outline.height());
        let smoothing = Store::get(cx).config.panel_smoothing();
        let (start, segments) = oryx_win::shape::outline_corners(w, h, self.shape_radii(cx), smoothing);
        let polygon = oryx_win::shape::points(start, &segments, 24);
        let (left, right) = (0..=8).fold((0.0f32, w), |(left, right), i| {
            match oryx_win::shape::span_at(&polygon, from + (to - from) * i as f32 / 8.0) {
                Some((a, b)) => (left.max(a), right.min(b)),
                None => (left, right),
            }
        });
        (outline.left + left + 1.0, outline.left + right - 1.0)
    }

    /// How far a corner's curve comes in from the shape's left and right sides between `from`
    /// and `to` DIPs down it: what's drawn there is moved in by as much, to stay inside the
    /// curve whole instead of being cut by it.
    fn curve_inset(&self, from: f32, to: f32, cx: &App) -> (f32, f32) {
        let outline = self.outline;
        let (left, right) = self.inside_shape(from, to, cx);
        ((left - outline.left - 1.0).max(0.0), (outline.left + outline.width - 1.0 - right).max(0.0))
    }

    /// The sizes the prompt's row is worked out from.
    fn prompt_sizes(&self, cx: &App) -> oryx_win::prompt::Sizes {
        let line = self.input.read(cx).line_height().map(f32::from).filter(|line| *line > 0.0).unwrap_or(24.0);
        oryx_win::prompt::Sizes { one: INPUT_HEIGHT, line, split_room: SPLIT_ROOM }
    }

    /// The prompt's lines as wrapped now, and how much taller than one line's they want the
    /// input row. The text is wrapped as it's typed, so this is known before the frame that
    /// shows it is laid out.
    fn prompt_wanted(&self, cx: &App) -> (usize, f32) {
        let one = self.prompt_fit.input_one.get();
        if one <= 0.0 || !Store::get(cx).config.wrap_prompts() {
            return (1, 0.0);
        }
        let input = self.input.read(cx);
        let Some(line) = input.line_height().map(f32::from).filter(|line| *line > 0.0) else { return (1, 0.0) };
        let rows = input.display_map().wrap_row_count().clamp(1, INPUT_LINES);
        let field = INPUT_HEIGHT - INPUT_PAD * 2.0;
        (rows, (one + (rows - 1) as f32 * line + input_below(one)).max(field) - field)
    }

    /// Gives the input row the room the prompt's text wants in the frame about to be drawn,
    /// so the line being typed stays where it is: the launcher's top goes up inside the window
    /// by a new line's height and the deck lags as much, sliding up from where it was, up to
    /// the push zone's line near the screen's top; past it the row holds still and the earlier
    /// lines go on up under the deck, as a console's do. Beside a popup the row grows the same
    /// way and the popup keeps its size.
    fn follow_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use oryx_win::prompt::Rows;
        let sizes = self.prompt_sizes(cx);
        if let Some((from, since)) = self.prompt_fit.lag_from {
            self.prompt_fit.input_lag = Rows::slide(from, since.elapsed().as_secs_f32(), INPUT_SLIDE.as_secs_f32());
            if self.prompt_fit.input_lag > 0.0 {
                window.request_animation_frame();
            } else {
                self.prompt_fit.lag_from = None;
            }
        }
        let mut rows =
            Rows { extra: self.prompt_fit.input_extra, split: self.split, raised: self.prompt_fit.input_raised, lag: self.prompt_fit.input_lag };
        if self.popup_open() {
            rows.open_split(sizes);
        } else if self.drags.split_drag.is_none() {
            rows.close_split(sizes);
        }
        let (lines, wanted) = self.prompt_wanted(cx);
        let grew = wanted > self.prompt_fit.input_wanted + 0.5;
        self.prompt_fit.input_wanted = wanted;
        let grow = wanted - rows.room(sizes);
        let busy = self.drags.moving.is_some() || self.drags.resizing.is_some() || self.drags.split_drag.is_some();
        // Beside a popup the row follows the text only as it grows, so a split dragged up over
        // the prompt's first lines stays where it was put.
        if !self.visible() || busy || (rows.split > 0.0 && !grew) || grow.abs() <= 0.5 {
            self.prompt_fit.input_capped = grow > 0.5;
        } else {
            // The launcher only moves where the window stands still around it.
            let held = self.prompt_fit.tall && self.hold.held.is_some() && self.hold.frame.is_some() && !self.hold.framing;
            let spot = self.spot().filter(|_| held);
            let above = spot.as_ref().map_or(0.0, |spot| self.room_above(self.hold.frame_top, spot, cx));
            let lag = rows.lag;
            let followed = rows.follow(wanted, above, sizes);
            self.prompt_fit.input_capped = followed.capped;
            if followed.up != 0.0 {
                self.hold.frame_top -= followed.up;
                if let Some(spot) = spot {
                    let zone = spot.work_height * Store::get(cx).config.push_zone() as f32 / 100.0;
                    self.max_height =
                        reveal::max_height_for(self.hold.frame_top - self.drags.lift, spot.work_height, zone) + self.drags.lift;
                }
            }
            if rows.lag != lag {
                self.prompt_fit.lag_from = (rows.lag > 0.0).then(|| (rows.lag, std::time::Instant::now()));
                if rows.lag > 0.0 {
                    window.request_animation_frame();
                }
            }
        }
        (self.prompt_fit.input_extra, self.split, self.prompt_fit.input_raised, self.prompt_fit.input_lag) =
            (rows.extra, rows.split, rows.raised, rows.lag);
        // Each change of the row's room, to tell from the log how a new line was followed.
        let settled = Rows { lag: 0.0, ..rows };
        if self.prompt_fit.prompt_logged != (lines, settled) {
            self.prompt_fit.prompt_logged = (lines, settled);
            log::info!(
                target: "oryx::prompt",
                "{lines} lines want {wanted}: row +{} split {} raised {} lag {} top {} capped {}",
                rows.extra,
                rows.split,
                rows.raised,
                rows.lag,
                self.hold.frame_top,
                self.prompt_fit.input_capped,
            );
        }
    }

    /// The part of the window its cut keeps: the launcher's own box in a window held around it,
    /// else all of it. More room is taken at once; room let go of only a moment later, since the
    /// cut takes effect before the frame drawn for it shows, which would cut that frame short.
    fn clip_span(&mut self, cx: &mut Context<Self>) -> (f32, f32) {
        const SETTLE: Duration = Duration::from_millis(150);
        let span = match self.hold.frame {
            Some(_) => {
                let top = self.root_y();
                (top, top + self.desired_height())
            }
            None => (0.0, f32::MAX),
        };
        let (was, since) = self.prompt_fit.clip_span.get();
        if span == was {
            return span;
        }
        if (span.0 <= was.0 && span.1 >= was.1) || since.elapsed() >= SETTLE {
            self.prompt_fit.clip_span.set((span, std::time::Instant::now()));
            self.prompt_fit.clip_span_task = None;
            return span;
        }
        // Until it settles, both.
        let both = (span.0.min(was.0), span.1.max(was.1));
        self.prompt_fit.clip_span.set((both, since));
        if self.prompt_fit.clip_span_task.is_none() {
            self.prompt_fit.clip_span_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SETTLE).await;
                _ = this.update(cx, |this, cx| {
                    this.prompt_fit.clip_span_task = None;
                    cx.notify();
                });
            }));
        }
        both
    }

    /// Where the window is on its display, with the launcher's top for the window's when the
    /// window is tall: everything that moves the launcher goes by its own top.
    fn spot(&self) -> Option<reveal::Spot> {
        let mut spot = reveal::spot(self.hwnd())?;
        if self.prompt_fit.tall && self.hold.held.is_some() {
            spot.top = self.hold.frame_top;
        }
        Some(spot)
    }

    /// The panel's shape from `from` down, in the shape's DIPs: what's under the input, the
    /// results or the popup's top, in the frame's colour.
    fn below_input(&self, radii: [f32; 4], smoothing: f32, from: f32) -> Vec<(f32, f32)> {
        let outline = self.outline;
        let (w, h) = (outline.width, outline.height());
        if w <= 0.0 || h <= from + 0.5 {
            return Vec::new();
        }
        let (start, segments) = oryx_win::shape::outline_corners(w, h, radii, smoothing);
        oryx_win::shape::band(&oryx_win::shape::points(start, &segments, 32), from.max(0.0), h)
    }

    /// How far the panel's top may still rise from the launcher's `top` for a growing prompt:
    /// up to the top margin, the push zone's line near the screen's top (Settings → Look).
    fn room_above(&self, top: f32, spot: &reveal::Spot, cx: &App) -> f32 {
        let zone = spot.work_height * Store::get(cx).config.push_zone() as f32 / 100.0;
        (top - (zone - reveal::MARGIN_TOP)).max(0.0)
    }

    /// Whether a popup shows under the panel, or is about to: an answer, a page, or the card.
    fn popup_open(&self) -> bool {
        self.page.is_some() || self.reply.is_some() || self.card_height() > 0.0
    }

    /// The input row's height: the prompt's lines, or the room the split gives it beside a
    /// popup.
    fn input_row(&self) -> f32 {
        let least = INPUT_HEIGHT;
        if self.split > 0.0 { self.split.max(least) } else { least + self.prompt_fit.input_extra }
    }

    /// Follows a drag of the split between the input and the popup: the split follows the
    /// cursor, the input row taking the room the popup gives up; the deck and the popup's
    /// bottom stay where they are.
    fn drag_split(&mut self, drag: SplitDrag, cx: &mut Context<Self>) {
        let Some(spot) = self.spot() else { return };
        let least = INPUT_HEIGHT + SPLIT_ROOM;
        let most = (drag.room + drag.popup - ANSWER_MIN).max(least);
        let room = (drag.room + spot.cursor - drag.from).clamp(least, most);
        if (room - self.split).abs() < 0.01 {
            return;
        }
        self.split = room;
        self.answer_size = (drag.popup - (room - drag.room)).max(ANSWER_MIN);
        cx.notify();
    }

    /// Moves the window's corner to `left` and `top` on its display and makes it as tall as
    /// what it shows. Done a moment later, outside GPUI's update: moved from inside one,
    /// Windows' word of the new size reached GPUI while it was busy and was lost, so the panels
    /// kept their old size, clipped or short of the window, until something else drew them.
    fn put(&mut self, left: f32, top: f32, cx: &App) {
        // In a tall window the launcher only moves inside it.
        if self.prompt_fit.tall && self.hold.held.is_some() {
            self.hold.frame_top = top;
            if let Some(spot) = self.spot()
                && (left - spot.left).abs() > 0.5 / spot.scale
            {
                self.slide_to(left, cx);
            }
            return;
        }
        let (hwnd, height) = (self.hwnd, self.desired_height());
        cx.foreground_executor().spawn(async move { reveal::set_spot(HWND(hwnd as _), left, top, height) }).detach();
    }

    /// Moves the window's left to `left` and makes it `width` wide, the same way.
    fn put_width(&self, left: f32, width: f32, cx: &App) {
        let hwnd = self.hwnd;
        cx.foreground_executor()
            .spawn(async move { reveal::set_left_and_width(HWND(hwnd as _), left, width) })
            .detach();
    }

    /// Follows a drag of one of the panel's sides: the other side moves as much the other way,
    /// so the launcher widens or narrows about its middle.
    fn widen(&mut self, mut widen: Widen, cx: &mut Context<Self>) {
        let Some(spot) = self.spot() else { return };
        if (spot.cursor_x - widen.last).abs() < 0.01 {
            return;
        }
        widen.last = spot.cursor_x;
        self.drags.widening = Some(widen);
        let most = (spot.work_width - reveal::margin() * 2.0).max(reveal::WIDTH_MIN);
        let panel = (widen.width + 2.0 * widen.side * (spot.cursor_x - widen.from)).clamp(reveal::WIDTH_MIN, most);
        let width = panel + reveal::margin() * 2.0;
        let left = oryx_win::drag::keep_in(widen.middle - width / 2.0, width, spot.work_width, reveal::margin());
        self.put_width(left, width, cx);
        cx.notify();
    }

    /// Holds the window still for a drag, down to the push zone's line, the lowest its bottom
    /// may go, with the launcher drawn at `top`: from the window's top, or with `up` from the
    /// highest the launcher's top may go.
    fn open_frame(&mut self, spot: &reveal::Spot, top: f32, up: bool, cx: &mut Context<Self>) {
        let zone = spot.work_height * Store::get(cx).config.push_zone() as f32 / 100.0;
        let highest =
            if up { reveal::keep_top(f32::MIN / 4.0, self.panel_height(), spot.work_height, zone) } else { spot.top };
        let frame = highest.min(top);
        let height = reveal::max_height_for(frame, spot.work_height, zone);
        self.hold.frame_top = top;
        self.hold.held = Some(frame);
        self.reframe(Some(frame), spot.left, frame, height, cx);
    }

    /// Lets the window go back to the launcher's own size, where it was drawn.
    fn close_frame(&mut self, cx: &mut Context<Self>) {
        // A tall window keeps holding still.
        if self.prompt_fit.tall {
            return;
        }
        if self.hold.held.take().is_some()
            && let Some(spot) = self.spot()
        {
            let height = self.desired_height();
            self.reframe(None, spot.left, self.hold.frame_top, height, cx);
        }
    }

    /// Switches the frame and puts the window at `top`, `height` tall, in one step, outside
    /// GPUI's update: the window draws itself while Windows moves it, with the frame already
    /// switched, so the launcher never shows a frame where it was drawn for the other size.
    fn reframe(&mut self, frame: Option<f32>, left: f32, top: f32, height: f32, cx: &mut Context<Self>) {
        let hwnd = self.hwnd;
        self.hold.framing = true;
        cx.spawn(async move |this, cx| {
            if this
                .update(cx, |this, cx| {
                    this.hold.frame = frame;
                    this.hold.framing = false;
                    cx.notify();
                })
                .is_ok()
            {
                reveal::set_spot(HWND(hwnd as _), left, top, height);
            }
        })
        .detach();
    }

    /// Moves the launcher sideways during a drag, the window with it, at once.
    fn slide_to(&self, left: f32, cx: &App) {
        let hwnd = self.hwnd;
        cx.foreground_executor().spawn(async move { reveal::set_left(HWND(hwnd as _), left) }).detach();
    }

    /// The panel and popup's shape for this frame, from the same numbers the frame is laid out
    /// by, so everything drawn and cut to the shape is where the panels are in this very frame.
    /// Where the last frame wasn't laid out as planned (the window not yet the launcher's
    /// size, say), it goes by where the panels were really laid out then, a frame behind.
    fn measure_outline(&mut self, window: &Window, cx: &App) -> Outline {
        let popup = self.answer_height();
        let [left, top, width, panel, popup_top, popup_height] = self.laid_out.get();
        let room = self.max_height - reveal::MARGIN_TOP - reveal::MARGIN_BOTTOM;
        let whole = self.panel_height().min(room);
        let lag = self.prompt_fit.input_lag;
        let mut outline = Outline {
            left: reveal::margin(),
            top: reveal::MARGIN_TOP + self.root_y() + lag,
            width: f32::from(window.viewport_size().width) - reveal::margin() * 2.0,
            panel: whole - lag,
            gap: reveal::popup_gap(),
            popup: if popup > 0.0 {
                (self.desired_height()
                    - reveal::MARGIN_TOP
                    - reveal::MARGIN_BOTTOM
                    - whole
                    - reveal::popup_gap()
                    - HANDLE_HEIGHT)
                    .max(0.0)
            } else {
                0.0
            },
            radius: self.corner_radius(cx),
            smoothing: Store::get(cx).config.panel_smoothing(),
        };
        // What the last frame was planned as, against how it came out.
        let near = |a: f32, b: f32| (a - b).abs() <= 0.5;
        let was = self.planned;
        let as_planned = self.hold.frame.is_some()
            && near(was.left, left)
            && near(was.top, top)
            && near(was.width, width)
            && near(was.panel, panel)
            && (was.popup <= 0.0 || (near(was.top + was.panel + was.gap, popup_top) && near(was.popup, popup_height)));
        self.planned = outline;
        if as_planned {
            return outline;
        }
        if self.hold.frame.is_some() && width > 0.0 && self.missed < 40 {
            self.missed += 1;
            log::info!(
                target: "oryx::outline",
                "planned {:?}, laid out {left} {top} {width} {panel} popup {popup_top} {popup_height}",
                (was.left, was.top, was.width, was.panel, was.popup),
            );
        }
        if width > 0.0 && panel > 0.0 {
            (outline.left, outline.top, outline.width, outline.panel) = (left, top, width, panel);
            if popup > 0.0 && popup_height > 0.0 {
                outline.gap = popup_top - (top + panel);
                outline.popup = popup_height;
            }
        }
        outline
    }

    /// How round the panels' corners are now: as a corner is being dragged, or as set.
    fn corner_radius(&self, cx: &App) -> f32 {
        let config = &Store::get(cx).config;
        match self.drags.rounding {
            Some(round) => round.now,
            None if config.bevel_corners() => config.panel_radius(),
            // As round as nests the chosen tab: its corner and the panel's share one centre.
            None => self.deck_look.pill_round() + INPUT_WELL_INSET,
        }
    }

    /// Follows a drag of a corner: toward the panel's middle rounds every corner more, outward
    /// less, never so little the corner is hard to grab, nor more than half the screen.
    fn round_corners(&mut self, mut round: Round, cx: &mut Context<Self>) {
        let Some(spot) = self.spot() else { return };
        if (spot.cursor_x - round.last.0).abs() < 0.01 && (spot.cursor - round.last.1).abs() < 0.01 {
            return;
        }
        round.last = (spot.cursor_x, spot.cursor);
        let inward = (spot.cursor_x - round.from.0) * round.inward.0 + (spot.cursor - round.from.1) * round.inward.1;
        // Round enough, the whole shape is a pill: rounder does nothing more.
        let pill = self.outline.width.min(self.outline.height()) / 2.0;
        let most = if pill > 0.0 { pill } else { spot.work_height.min(spot.work_width) / 2.0 }
            .max(oryx_win::config::PANEL_RADIUS_MIN as f32);
        round.now = (round.radius + inward / 2.0).clamp(oryx_win::config::PANEL_RADIUS_MIN as f32, most);
        self.drags.rounding = Some(round);
        cx.notify();
    }

    /// Ends a drag of a corner, keeping the radius.
    fn end_round(&mut self, cx: &mut Context<Self>) {
        // Grips come and go as the corners change, so one left under the cursor isn't lit.
        self.drags.corner_hover.clear();
        if let Some(round) = self.drags.rounding.take() {
            Store::update_config(cx, |config| config.set_number("panelRadius", round.now.round() as u64));
        }
    }

    /// Ends a drag of a side, keeping the width for the next time it opens.
    fn end_widen(&mut self, cx: &mut Context<Self>) {
        if self.drags.widening.take().is_some()
            && let Some(spot) = self.spot()
        {
            let width = (spot.width - reveal::margin() * 2.0).round().max(reveal::WIDTH_MIN) as u64;
            Store::update_config(cx, |config| {
                config.set_number("panelWidth", width);
                config.set_side_shift(spot.left - spot.middle());
            });
        }
    }

    /// Ends a move of the whole launcher, keeping where it went for the next time it opens.
    fn end_move(&mut self, cx: &mut Context<Self>) {
        if let Some(moving) = self.drags.moving.take()
            && let Some(spot) = self.spot()
        {
            // A length changed by the move is kept, as a drag of the bottom handle's is.
            let height = moving
                .answer
                .map(|_| self.answer_size.min(self.answer_height() - HANDLE_HEIGHT).round().max(0.0) as u64);
            if let Some(height) = height {
                self.answer_size = height as f32;
            }
            let top = if self.hold.held.is_some() { self.hold.frame_top } else { spot.top };
            Store::update_config(cx, |config| {
                config.set_side_shift(spot.left - spot.middle());
                config.set_top_shift(top - spot.home_top());
                if let Some(height) = height {
                    config.set_number("answerHeight", height);
                }
            });
            // Moved lower, a prompt that stopped growing at the top margin grows again into
            // the room the move made, as the next frame is drawn.
            self.close_frame(cx);
        }
    }

    /// Follows the mouse while the handle is held, by asking Windows where the cursor is and
    /// whether the button is still down. The window's own mouse events stop when the cursor
    /// outruns the window or crosses a page in the popup, which left the drag stuck.
    fn follow_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A drag started again takes over from the one before.
        self.drags.drag_run += 1;
        self.follow_drag_frame(self.drags.drag_run, window, cx);
    }

    /// One step of the drag before each of the display's frames, so what's dragged moves once
    /// a frame, in step with the screen, as long as the button is held.
    fn follow_drag_frame(&mut self, run: u64, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        window.on_next_frame(move |window, cx| {
            _ = this.update(cx, |this, cx| {
                if this.drags.drag_run == run && this.drag_step(window, cx) {
                    this.follow_drag_frame(run, window, cx);
                }
            });
        });
    }

    /// Moves what's being dragged to where the cursor is now; false once the drag is over.
    fn drag_step(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !reveal::main_button_down() || !self.visible() {
            self.end_resize(cx);
            self.end_move(cx);
            self.end_widen(cx);
            self.end_round(cx);
            self.drags.split_drag = None;
            return false;
        }
        if let Some(round) = self.drags.rounding {
            self.round_corners(round, cx);
        } else if let Some(widen) = self.drags.widening {
            self.widen(widen, cx);
        } else if let Some(moving) = self.drags.moving {
            self.move_launcher(moving, cx);
        } else if let Some(drag) = self.drags.resizing {
            self.drag_answer(drag, window, cx);
        } else if let Some(split) = self.drags.split_drag {
            self.drag_split(split, cx);
        } else {
            return false;
        }
        true
    }

    /// Ends a drag of the answer's handle, keeping the height it was dragged to.
    fn end_resize(&mut self, cx: &mut Context<Self>) {
        if self.drags.resizing.take().is_some() {
            hold::stop();
            let height = self.answer_size.min(self.answer_height() - HANDLE_HEIGHT).round() as u64;
            self.answer_size = height as f32;
            // Where it was dragged sideways is where it opens next.
            let shift = self.spot().map(|spot| spot.left - spot.middle());
            Store::update_config(cx, |config| {
                config.set_number("answerHeight", height);
                if let Some(shift) = shift.filter(|_| config.side_drag()) {
                    config.set_side_shift(shift);
                }
            });
            self.close_frame(cx);
        }
    }

    /// The detached answer panel's height: an Ask item's reply, or the card once it has
    /// something to show; nothing while the answer is only on its way. It fits the text, up to
    /// the screen's bottom, or takes the height its handle was dragged to; a page takes it all.
    fn answer_height(&self) -> f32 {
        let room =
            (self.max_height - reveal::MARGIN_TOP - reveal::MARGIN_BOTTOM - self.panel_height() - reveal::popup_gap())
                .max(ANSWER_MIN);
        let natural = if self.page.is_some() {
            room
        } else {
            match &self.reply {
                Some(reply) if !reply.text.is_empty() || reply.error.is_some() => {
                    let text = reply.error.as_deref().unwrap_or(&reply.text);
                    let sources = reply.sources.as_ref().map_or(0, |s| s.len()) as f32;
                    let sources = if reply.done && sources > 0.0 { 30.0 + sources * 22.0 } else { 0.0 };
                    text_height(text) + sources + 24.0 + STATUS_HEIGHT
                }
                Some(_) => 0.0,
                None => self.card_height(),
            }
        };
        let natural = natural.max(self.answer_hold);
        if natural <= 0.0 {
            return 0.0;
        }
        let wanted = if self.answer_size > 0.0 { self.answer_size } else { natural };
        wanted.clamp(ANSWER_MIN, room) + HANDLE_HEIGHT
    }

    /// The main panel's height: the input, the deck, and the results.
    fn panel_height(&self) -> f32 {
        let mut height = self.input_row();
        let lines = if self.reply.is_some() || self.page.is_some() {
            0
        } else if self.hint.is_some() {
            1
        } else {
            self.rows.len()
        };
        if lines > 0 {
            height += lines as f32 * ROW_HEIGHT + LIST_PADDING * 2.0;
        }
        height += self.deck_height();
        if self.status.is_some() {
            height += STATUS_HEIGHT;
        }
        height
    }

    /// The deck's height above the input, with its padding; nothing without a deck.
    fn deck_height(&self) -> f32 {
        let deck_rows = self.deck.rows().iter().filter(|row| !row.is_empty()).count();
        if deck_rows > 0 { deck_rows as f32 * self.deck_look.cell_height() + self.deck_look.pad * 2.0 } else { 0.0 }
    }

    /// Where the side buttons start: one input row tall, centred on the input's bottom line, the
    /// one the text starts on and the chip sits on, so a wrapped prompt growing upward leaves
    /// them where they are. The 1 is the panel's border above the deck.
    /// How far down the window the launcher's own box starts: moved while a drag holds the
    /// window still. What's placed in the box goes by it; what's measured is in the window.
    fn root_y(&self) -> f32 {
        self.hold.frame.map_or(0.0, |frame| self.hold.frame_top - frame)
    }

    /// A side button's outline in the window, from where it's placed in the launcher's box.
    fn in_window(&self, left: f32, top: f32, polygon: &[(f32, f32)]) -> Vec<(f32, f32)> {
        let top = top + self.root_y();
        polygon.iter().map(|&(x, y)| (x + left, y + top)).collect()
    }

    /// A side button ends where the input's frame does (see `well_bottom` in `render`), not at
    /// the split under it: the input row runs a DIP past the panel's bottom (the panel's top
    /// border is counted above it), and the frame's bottom is set in from there.
    fn side_button_top(&self) -> f32 {
        let inset = if self.split > 0.0 { SPLIT_ROOM - 1.0 } else { INPUT_WELL_INSET };
        self.outline.top + self.deck_height() + self.input_row() - INPUT_HEIGHT - self.prompt_fit.input_lag - inset
    }

    /// Where a side button goes and its shape: esc and open are the two ends of one pill as
    /// tall as the input's first line and wider than the panel, with the panel's shape, grown
    /// by the gap, cut out of it. Each end keeps the pill's round outer end, and its inner side
    /// follows the panel's curve at the gap. Its left and top in the launcher, its size, and
    /// its outline from its own top left, in DIPs; None where the panel leaves nothing of it.
    fn side_piece(&self, right: bool, stick: f32, round: f32, smoothing: f32) -> Option<SidePiece> {
        let outline = self.outline;
        let (w, h) = (outline.width, outline.height());
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let gap = reveal::button_gap();
        let top = self.side_button_top() - outline.top;
        let tall = INPUT_HEIGHT;
        let r = outline.round();
        let (start, segments) =
            oryx_win::shape::outline(w + gap * 2.0, h + gap * 2.0, r + gap.max(0.0), outline.smoothing);
        let grown: Vec<(f32, f32)> =
            oryx_win::shape::points(start, &segments, 32).into_iter().map(|(x, y)| (x - gap, y - gap)).collect();
        // The pill reaches past the panel's sides as far as they reach anywhere along the row,
        // so the curve never cuts into a button: as it comes in, the two come closer with it.
        let (from, to) = (0..=8)
            .filter_map(|i| oryx_win::shape::span_at(&grown, top + tall * i as f32 / 8.0))
            .fold(None, |all: Option<(f32, f32)>, (a, b)| Some(all.map_or((a, b), |(x, y)| (x.min(a), y.max(b)))))
            .unwrap_or((-gap, w + gap));
        let (start, segments) = oryx_win::shape::outline(to - from + stick * 2.0, tall, round, smoothing);
        let pill: Vec<(f32, f32)> = oryx_win::shape::points(start, &segments, 16)
            .into_iter()
            .map(|(x, y)| (x + from - stick, y + top))
            .collect();
        let (mut outer, mut inner) = (Vec::new(), Vec::new());
        // Four rows a DIP, so the round outer end stays round where it turns flat.
        let steps = (tall * 4.0).ceil() as usize;
        for step in 0..=steps {
            let y = top + tall * step as f32 / steps as f32;
            let Some((pill_left, pill_right)) = oryx_win::shape::span_at(&pill, y) else { continue };
            // Past the panel's top or bottom the button has nothing to sit beside: without this
            // a row there ran the pill's whole width, a line under the panel.
            let Some((cut_left, cut_right)) = oryx_win::shape::span_at(&grown, y) else { continue };
            let (from, to) = if right { (cut_right, pill_right) } else { (pill_left, cut_left) };
            if to - from > 0.5 {
                if right {
                    inner.push((from, y));
                    outer.push((to, y));
                } else {
                    outer.push((from, y));
                    inner.push((to, y));
                }
            }
        }
        if outer.len() < 2 {
            return None;
        }
        let mut polygon = outer;
        polygon.extend(inner.into_iter().rev());
        let left = polygon.iter().map(|p| p.0).fold(f32::MAX, f32::min);
        let right_edge = polygon.iter().map(|p| p.0).fold(f32::MIN, f32::max);
        let polygon = polygon.into_iter().map(|(x, y)| (x - left, y - top)).collect();
        Some((outline.left + left, outline.top + top - self.root_y(), right_edge - left, tall, polygon))
    }

    /// The button outside the input row's end, while a page or an answer shows: the esc button
    /// mirrored, a half pill round on the right. It opens the page in the browser, as Return
    /// does, or the answer in the answer window.
    fn open_button(&self, cx: &mut Context<Self>) -> Option<(gpui::AnyElement, Vec<(f32, f32)>)> {
        let config = &Store::get(cx).config;
        let page = self.page.is_some();
        if !config.open_button() || !(page || self.reply.is_some() || self.card_height() > 0.0) {
            return None;
        }
        let stick = config.esc_stick_out().min(reveal::margin() - reveal::button_gap());
        let round = (INPUT_HEIGHT / 2.0).min(config.side_button_radius());
        let theme = cx.theme();
        let look = super::shape::Look {
            smoothing: config.corner_smoothing(),
            fill: theme.background,
            hover: theme.secondary_hover,
            border: Some(theme.border),
        };
        let (left, top, width, height, polygon) = self.side_piece(true, stick, round, look.smoothing)?;
        let shape = self.in_window(left, top, &polygon);
        let (icon, tip) = if page {
            (IconName::ExternalLink, "Open in the browser")
        } else {
            (IconName::Maximize, "Open in the answer window")
        };
        let button = super::shape::polygon_button("open-button", width, height, polygon, look)
            .cursor_pointer()
            .child(end_label(true, round, Icon::new(icon).small().text_color(theme.muted_foreground)))
            .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tip).build(window, cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.page.is_some() {
                    this.submit(window, cx);
                } else {
                    this.open_answers(window, cx);
                }
            }));
        Some((div().absolute().left(px(left)).top(px(top)).child(button).into_any_element(), shape))
    }

    /// The esc button, when the launcher stays open until Esc: a half pill as tall as the input
    /// row, detached from the panel's side by a small gap, its outer corners round and its inner
    /// side straight. A click does what Esc does, closing the popup first, then the launcher.
    fn esc_button(&self, cx: &mut Context<Self>) -> Option<(gpui::AnyElement, Vec<(f32, f32)>)> {
        let config = &Store::get(cx).config;
        if config.stay_open() != "always" {
            return None;
        }
        let stick = config.esc_stick_out().min(reveal::margin() - reveal::button_gap());
        let round = (INPUT_HEIGHT / 2.0).min(config.side_button_radius());
        let theme = cx.theme();
        let look = super::shape::Look {
            smoothing: config.corner_smoothing(),
            fill: theme.background,
            hover: theme.secondary_hover,
            border: Some(theme.border),
        };
        let (left, top, width, height, polygon) = self.side_piece(false, stick, round, look.smoothing)?;
        let shape = self.in_window(left, top, &polygon);
        let button = super::shape::polygon_button("esc-button", width, height, polygon, look)
            .cursor_pointer()
            .child(end_label(
                false,
                round,
                Icon::empty().path("icons/log-out.svg").small().text_color(theme.muted_foreground),
            ))
            .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Close (Esc)").build(window, cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, window, cx| this.dismiss(&Dismiss, window, cx)));
        Some((div().absolute().left(px(left)).top(px(top)).child(button).into_any_element(), shape))
    }

    /// One to three dots, stepping every 400 ms while the answer is on its way.
    fn dots(&self) -> &'static str {
        match (self.glow.glow_since.elapsed().as_millis() / 400) % 3 {
            0 => ".",
            1 => "..",
            _ => "...",
        }
    }

    /// Notes the glow for this frame and keeps frames coming with the display's own while it
    /// shows; they stop once it's off.
    fn tick_glow(&mut self, glow: Glow, window: &mut Window) {
        if std::mem::discriminant(&glow) != std::mem::discriminant(&self.glow.glow_now) {
            // Ending to Off needs no easing: the fade has already gone to nothing.
            self.glow.glow_was = if matches!(glow, Glow::Off) { Glow::Off } else { self.glow.glow_now };
            self.glow.glow_changed = std::time::Instant::now();
        }
        self.glow.glow_now = glow;
        // The goo in the tab's frame is never quite still: it moves on all the while the
        // launcher shows, in the glow's own steps, so it's drawn no more often than that.
        match glow {
            Glow::Writing => self.goo.keep_stirred(0.35),
            Glow::Waiting => self.goo.keep_stirred(0.15),
            _ => {}
        }
        if self.liquid.goo_secs > 3600.0 {
            // Kept small, so its steps stay exact however long Oryx runs.
            self.liquid.goo_since = std::time::Instant::now();
            self.liquid.goo_secs = 0.0;
        }
        // The liquid steps on its own thread; it's drawn anew at its Frame rate while it runs
        // fast, so a shake or a swirl is smooth, and no more than the glow while it only drifts.
        self.goo.keep_alive();
        let fps = self.goo.physics().fps.max(GLOW_RATE);
        let rate = if self.liquid.goo_shown.quick > GOO_QUICK { fps } else { GLOW_RATE };
        let secs = (self.liquid.goo_since.elapsed().as_secs_f32() * rate).floor() / rate;
        let newest = self.goo.field();
        // A new grid (the frame grew or shrank) is taken at once, so the liquid fits its frame.
        let regrid = (newest.width, newest.height, newest.cell)
            != (self.liquid.goo_shown.width, self.liquid.goo_shown.height, self.liquid.goo_shown.cell);
        if secs > self.liquid.goo_secs || regrid {
            self.liquid.goo_shown = newest;
            self.liquid.goo_secs = secs;
            // The sound follows how the liquid churns (a click held on by its eddies).
            let [energy, fx, fy, curl, shear] = self.liquid.goo_shown.churn;
            self.sound.liquid(energy, (fx, fy), curl, shear);
            self.governor_frame(rate >= fps);
        }
        window.request_animation_frame();
        if glow == Glow::Off {
            self.glow.glow_running = false;
            return;
        }
        if !std::mem::replace(&mut self.glow.glow_running, true) {
            self.glow.glow_since = std::time::Instant::now();
        }
    }

    /// The Animation settings `physics` as the frame-time governor lets them run now: its frame
    /// rate, liquid cells, liquid rate, sparkles and rim lobes (see `oryx_win::frame_gov`).
    fn governed(&mut self, mut physics: oryx_win::goo::Physics) -> oryx_win::goo::Physics {
        let (power, screen_hz) = self.gov.power_watch.now(self.hwnd());
        // The grid this PC runs at, picked from the liquid's measured steps (once they are): the
        // finest level at or under Liquid detail that fits the frame. The governor only ever
        // brakes it one level lower.
        // Picked again only when those settings change, not as the frame grows or shrinks.
        // Each power mode's quality: Oryx's defaults, or what Settings → Animation sets for it.
        let (fps, detail, rate) = oryx_win::goo::quality_for(&physics, power.mode());
        let mode = fps.map_or(power.mode(), engine::governor::Mode::Custom);
        let detail = detail.round() as i32;
        let rate = rate.round() as i32;
        let key = (detail, rate, power, screen_hz, fps.unwrap_or(0));
        let cells = match self.liquid.goo_cells {
            Some((k, cells)) if k == key => cells,
            _ if self.goo.step_ms(engine::governor::CELLS[0]).is_some() => {
                let goo = &self.goo;
                let cells =
                    engine::governor::pick_cells(mode, screen_hz, detail, rate, |c| goo.step_ms(c).unwrap_or(f32::MAX));
                log::info!(
                    "Goo grid: {cells} cells (Liquid detail {detail}, rate {rate}, {power:?}, {mode:?}, {screen_hz} Hz)"
                );
                self.liquid.goo_cells = Some((key, cells));
                cells
            }
            _ => detail,
        };
        let base = engine::governor::Base {
            liquid_cells: cells,
            liquid_hz: rate,
            sparkles: 1.0,
            rim_lobes: oryx_win::spring::RIM_LOBES,
        };
        self.gov.frame_gov.set(power, fps, screen_hz, base);
        let plan = self.gov.frame_gov.plan();
        physics.fps = plan.fps as f32;
        physics.rate = plan.liquid_hz as f32;
        // The grid stays at the level picked for this PC: a busy PC slows the frame rate only, it
        // never makes the liquid coarser (Olex: no busy-PC brake).
        physics.detail = cells as f32;
        physics.sparkle_count = (physics.sparkle_count * plan.sparkles).round();
        self.liquid.tab_spring.set_rim_lobes(plan.rim_lobes);
        physics
    }

    /// The goo drew a new frame: at the governor's rate when `animated` (it moves fast), else at
    /// the glow's slow drift, which the governor doesn't judge. Its record is written at most
    /// once a second.
    fn governor_frame(&mut self, animated: bool) {
        let work = self.gov.render_ms + super::shape::take_goo_ms();
        let liquid = self.goo.take_work_ms();
        if !animated {
            self.gov.frame_gov.pause();
            return;
        }
        let now = self.gov.gov_clock.elapsed().as_secs_f64() * 1000.0;
        self.gov.frame_gov.frame(now, work, liquid);
        if self.gov.gov_written.elapsed() >= std::time::Duration::from_secs(1)
            && let Some(csv) = self.gov.frame_gov.recorder.take_csv()
        {
            self.gov.gov_written = std::time::Instant::now();
            std::thread::spawn(move || {
                let path = super::paths::engine_frames();
                if let Some(dir) = path.parent() {
                    _ = std::fs::create_dir_all(dir);
                }
                _ = std::fs::write(path, csv);
            });
        }
    }

    /// The engine's debug line (Settings → Animation → Debug), over the input's top left.
    fn engine_debug_line(&self, cx: &App) -> Option<gpui::AnyElement> {
        if !Store::get(cx).config.engine_debug() {
            return None;
        }
        let now = self.gov.gov_clock.elapsed().as_secs_f64() * 1000.0;
        let mut text = format!("{}   {}", self.gov.frame_gov.line(), self.gov.frame_gov.recorder.countdown(now));
        // What the last look at tune.json found, once there is a file.
        let tune = engine::tune::status();
        if !tune.is_empty() && !tune.contains("no file") {
            text = format!("{text}   {tune}");
        }
        // Which engine runs: the built-in one, or engine.dll (engine::link).
        text = format!("{text}   {}", engine::link::status());
        Some(
            div()
                .absolute()
                .left(px(self.outline.left + 14.0))
                .top(px(self.outline.top - self.root_y() + 2.0))
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(text)
                .into_any_element(),
        )
    }

    /// What the glow in the panel shows now.
    fn glow(&self) -> Glow {
        let glow = self.answer_glow();
        // A pinned item glows all the time it's chosen, under any answer's own light.
        let glow = if glow == Glow::Off && self.pinning.pinned { Glow::Pinned } else { glow };
        // Any chosen item's tab glows white all the while it's chosen; a pinned one in rainbow.
        let glow = if glow == Glow::Off && self.chip.is_some() { Glow::Chosen } else { glow };
        match self.pulse_at {
            Some(at)
                if at.elapsed() < PULSE
                    && matches!(glow, Glow::Off | Glow::Ending(_) | Glow::Pinned | Glow::Chosen) =>
            {
                Glow::Pulse(at)
            }
            _ => glow,
        }
    }

    /// The glow of the answer, under the pulse.
    fn answer_glow(&self) -> Glow {
        let ending = |at: Option<std::time::Instant>| match at {
            Some(at) if at.elapsed() < GLOW_END => Glow::Ending(at),
            _ => Glow::Off,
        };
        if let Some(reply) = &self.reply {
            return if !reply.done && reply.text.is_empty() {
                Glow::Waiting
            } else if !reply.done {
                Glow::Writing
            } else {
                ending(reply.done_at)
            };
        }
        match &self.card {
            Some(card) if card.busy => Glow::Waiting,
            Some(card) if card.done_at.is_none() && !card.text.is_empty() => Glow::Writing,
            Some(card) if !card.text.is_empty() || !card.passages.is_empty() => ending(card.done_at),
            _ if self.page.is_some() && super::page::loading() => Glow::Waiting,
            _ => Glow::Off,
        }
    }

    /// Resizes the window to fit, when it shows. GPUI applies it before the next frame.
    fn fit(&self, window: &mut Window) {
        // While a drag holds the window still, the launcher is only drawn inside it.
        if !self.visible() || self.hold.frame.is_some() || self.hold.held.is_some() || self.hold.framing {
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
                    let settings = std::mem::take(&mut self.catalog.settings);
                    self.catalog = Catalog::with_settings(apps, settings);
                    self.publish_apps(cx);
                    self.loaded = true;
                    self.load_deck(cx);
                }
                ScanResult::Icons(icons) => {
                    self.icons.extend(icons.into_iter().map(|(id, icon)| (id, render_image(icon))));
                    cx.global_mut::<Store>().app_icons = self.icons.clone();
                }
            }
        }
        self.refresh_results(window, cx);
        if std::mem::take(&mut self.submit_when_loaded) {
            self.submit(window, cx);
        }
    }

    /// The app list for the settings window's app pickers.
    fn publish_apps(&self, cx: &mut App) {
        let mut apps: Vec<(String, String)> =
            self.catalog.apps.iter().map(|a| (a.id.clone(), a.name.clone())).collect();
        apps.sort_by_key(|(_, name)| name.to_lowercase());
        let targets = self.catalog.apps.iter().map(|a| (a.id.clone(), (a.open.clone(), a.exe.clone()))).collect();
        let store = cx.global_mut::<Store>();
        store.apps = apps;
        store.app_targets = targets;
    }

    fn query(&self, cx: &App) -> String {
        self.input.read(cx).value().trim().to_string()
    }

    /// The deck from the config. A config without one gets the default deck, saved once the app
    /// list is known, so it can include the installed apps that have a preset.
    fn load_deck(&mut self, cx: &mut Context<Self>) {
        self.deck_look = DeckLook::from(&Store::get(cx).config);
        match Store::get(cx).config.deck() {
            Some(deck) => self.deck = deck,
            None => {
                self.deck = deck::default_deck(|name| self.catalog.by_name(name).map(|app| app.id.clone()));
                if self.loaded {
                    let deck = self.deck.clone();
                    Store::update_config(cx, |config| config.set_deck(&deck));
                    log::info!("deck: saved the default deck, {} items", deck.items.len());
                }
            }
        }
        if self.chip.as_ref().is_some_and(|id| !self.deck.items.iter().any(|item| &item.id == id)) {
            self.chip = None;
        }
        self.load_site_icons(cx);
        let files: Vec<String> = self.deck.items.iter().filter_map(deck::icon_file).map(String::from).collect();
        super::file_icon::ensure(files.iter().map(String::as_str), cx);
    }

    /// Fetches the icons of the deck's websites that aren't loaded yet.
    fn load_site_icons(&mut self, cx: &mut Context<Self>) {
        let config = &Store::get(cx).config;
        let hosts: Vec<String> = self
            .deck
            .items
            .iter()
            .filter_map(|item| {
                deck::site_host(item).or_else(|| ai::ask_badge(item, config).map(|(h, _)| h.to_string()))
            })
            .collect();
        for host in hosts {
            if !self.site_icons_asked.insert(host.clone()) {
                continue;
            }
            cx.spawn(async move |this, cx| {
                let asked = host.clone();
                let Some(bytes) = cx.background_executor().spawn(async move { suggest::site_icon(&asked) }).await
                else {
                    return;
                };
                let image = Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes));
                _ = this.update(cx, |this, cx| {
                    this.site_icons.insert(host.clone(), image.clone());
                    cx.global_mut::<Store>().site_icons.insert(host, image);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// What lies on the liquid, for Shallows, in DIPs in the frame's box: the letters typed (as
    /// the input lays them out) and the chosen tab's icon and label (as the deck sets them in
    /// its pill). `from_window` and `from_tab` are where the box's top left is in the window's
    /// and in the tab's own places. None while Shallows is off.
    fn shallow_marks(
        &self,
        from_window: (f32, f32),
        from_tab: (f32, f32),
        window: &Window,
        cx: &App,
    ) -> Vec<oryx_win::shallows::Mark> {
        use oryx_win::shallows::{Mark, glyph};
        let mut marks = Vec::new();
        if self.goo.physics().shallow >= 1.0 {
            return marks;
        }
        let input = self.input.read(cx);
        if let Some((_, line)) = input.cursor_layout() {
            let size = f32::from(line) * INPUT_GLYPH_EM;
            let text = input.value();
            for (at, ch) in text.char_indices().take(SHALLOW_MOST_LETTERS) {
                if ch.is_whitespace() {
                    continue;
                }
                let Some(b) = input.range_to_bounds(&(at..at + ch.len_utf8())) else { continue };
                let (left, right) = (f32::from(b.left()) - from_window.0, f32::from(b.right()) - from_window.0);
                let middle = f32::from(b.center().y) - from_window.1;
                marks.extend(glyph(ch, left, right, middle, size));
            }
        }
        if let Some((left, right, top)) = self.deck_spots.tab_at.get() {
            let label = self.chip_item().map_or(SEARCH_LABEL, |item| item.label.as_str());
            let look = self.deck_look;
            let middle = top + (look.cell_height() - PILL_GAP) / 2.0 - from_tab.1;
            let icon = left + look.room - PILL_GAP / 2.0 - from_tab.0;
            let half = look.tile / 2.0;
            marks.push(Mark {
                left: icon,
                top: middle - half,
                right: icon + look.tile,
                bottom: middle + half,
                round: look.tile_round(),
            });
            if look.labels {
                let text = cx.text_system();
                let font = text.resolve_font(&gpui::font(cx.theme().font_family.clone()));
                let size = window.rem_size() * 0.875;
                let end = right - (look.room - PILL_GAP / 2.0) - from_tab.0;
                let mut x = icon + look.tile + look.room;
                for ch in label.chars() {
                    let advance = text.advance(font, size, ch).map_or(f32::from(size) * 0.55, |a| f32::from(a.width));
                    if x + advance > end {
                        break;
                    }
                    marks.extend(glyph(ch, x, x + advance, middle, f32::from(size)));
                    x += advance;
                }
            }
        }
        marks
    }

    /// The colour of the chosen item's icon, for the glow's light, so it shows on white pages
    /// too. None while there's no chip, its icon hasn't loaded, or it has no colour.
    fn chip_tint(&mut self, cx: &App) -> Option<[f32; 3]> {
        use oryx_win::glow::icon_tint;
        let item = self.chip_item()?.clone();
        let store = Store::get(cx);
        let decoded = |image: &gpui::Image| -> Option<[f32; 3]> {
            let format = image::ImageFormat::from_extension(image.format.extension())?;
            let pixels = image::load_from_memory_with_format(&image.bytes, format).ok()?.into_rgba8();
            icon_tint(pixels.pixels().map(|p| p.0))
        };
        // Where the icon shows from, in the order the deck draws it.
        let file = deck::icon_file(&item).filter(|path| store.file_icons.contains_key(*path));
        let app = deck::icon_app(&item).filter(|id| self.icons.contains_key(*id));
        let host = deck::site_host(&item).or_else(|| ai::ask_badge(&item, &store.config).map(|(h, _)| h.to_string()));
        let key = match (file, app, &host) {
            (Some(path), _, _) => format!("file:{path}"),
            (None, Some(id), _) => format!("app:{id}"),
            (None, None, Some(host)) if self.site_icons.contains_key(host) => format!("site:{host}"),
            _ => return None,
        };
        if let Some(&tint) = self.tints.get(&key) {
            return tint;
        }
        let tint = match (file, app, &host) {
            (Some(path), _, _) => decoded(store.file_icons.get(path)?),
            (None, Some(id), _) => {
                let image = self.icons.get(id)?;
                icon_tint(image.as_bytes(0)?.as_chunks::<4>().0.iter().map(|p| [p[2], p[1], p[0], p[3]]))
            }
            (None, None, Some(host)) => decoded(self.site_icons.get(host)?),
            _ => None,
        };
        // Kept even when there's no colour, so a grey icon isn't looked at every frame.
        self.tints.insert(key, tint);
        tint
    }

    fn chip_item(&self) -> Option<&DeckItem> {
        let id = self.chip.as_ref()?;
        self.deck.items.iter().find(|item| &item.id == id)
    }

    /// The Oryx pill's index among the deck's rows: one past the items. Chosen when no item is,
    /// so the text goes to Oryx's own search.
    fn search_index(&self) -> usize {
        self.deck.items.len()
    }

    /// Whether the pill at deck `index` is the chosen one (the Oryx pill when no item is).
    fn is_chosen(&self, index: usize) -> bool {
        match self.deck.items.get(index) {
            Some(item) => self.chip.as_ref() == Some(&item.id),
            None => index == self.search_index() && self.chip.is_none(),
        }
    }

    fn set_chip(&mut self, chip: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if chip != self.chip {
            self.pulse_at = Some(std::time::Instant::now());
            // Switching stirs the liquid in the tab's frame and swirls it: forward one way,
            // back the other.
            self.liquid.goo_switch = Some(!self.deck_spots.cycled_back);
        }
        let changed = chip != self.chip;
        if changed && self.pinning.pinned {
            self.stash_pin(window, cx);
        }
        if chip != self.chip {
            // The popup stays when the new item shows one too: its page or answer replaces
            // what's shown once it comes. Otherwise it closes.
            let every = Store::get(cx).config.page_popup();
            let typed = !self.query(cx).is_empty();
            let next = chip.as_ref().and_then(|id| self.deck.items.iter().find(|item| &item.id == id));
            let pops = next.is_some_and(|item| item.opens_in_popup(every) || item.kind() == Some(ItemKind::Ask));
            let shown = self.answer_height();
            if typed && pops && shown > 0.0 {
                self.answer_hold = shown - HANDLE_HEIGHT;
            } else {
                self.answer_hold = 0.0;
                self.reply = None;
                self.close_page();
            }
        }
        self.chip = chip;
        self.pinning.pinned = self.chip.as_ref().is_some_and(|id| self.pinning.pins.contains_key(id));
        if changed && self.pinning.pinned {
            self.unstash_pin(window, cx);
        }
        self.scroll_to_chip();
        let placeholder = match self.chip_item() {
            Some(item) => format!("Text for {}", ai::chip_label(item, &Store::get(cx).config)),
            None => PLACEHOLDER.to_string(),
        };
        self.input.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx);
            input.focus(window, cx);
        });
        self.refresh_results(window, cx);
    }

    /// The deck's rows that have items, as item indexes.
    fn deck_rows(&self) -> Vec<Vec<usize>> {
        let mut rows: Vec<Vec<usize>> = self.deck.rows().into_iter().filter(|row| !row.is_empty()).collect();
        // The Oryx pill leads the first row.
        if let Some(first) = rows.first_mut() {
            first.insert(0, self.search_index());
        }
        rows
    }

    /// Scrolls the chip's row so the chip is in view, as Tab moves along a long row.
    fn scroll_to_chip(&mut self) {
        let rows = self.deck_rows();
        self.deck_scrolls.resize_with(rows.len(), ScrollHandle::new);
        let Some(id) = self.chip.clone() else {
            // No chip, as when the launcher opens: rows start at their beginning.
            self.deck_scrolls.iter().for_each(|scroll| scroll.scroll_to_item(0));
            return;
        };
        // The chosen item's row is put where it goes by the deck (see `render_deck`), not
        // scrolled.
        for (row, items) in rows.iter().enumerate() {
            if items.iter().any(|&index| self.deck.items.get(index).is_some_and(|item| item.id == id)) {
                self.deck_scrolls[row].scroll_to_item(0);
            }
        }
    }

    fn refresh_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query(cx);
        // A website item's page follows what's typed, once typing pauses: shown again after Esc
        // closed it, or when the text changed. Other pages close when the text changes.
        let every = Store::get(cx).config.page_popup();
        // A short pause in typing, so each key doesn't start a page.
        let delay = 300;
        let website = self.chip_item().filter(|item| item.opens_in_popup(every)).cloned();
        let stale = self.page.as_ref().is_some_and(|(_, typed)| *typed != query);
        match website {
            Some(item) if !query.trim().is_empty() && (stale || self.page.is_none()) => {
                let typed = query.clone();
                self.page_wait = Some(cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(delay)).await;
                    _ = this.update_in(cx, |this, window, cx| {
                        let shown = this.page.as_ref().is_some_and(|(_, shown)| *shown == typed);
                        if this.chip.as_ref() == Some(&item.id) && this.query(cx) == typed && !shown {
                            this.run_item(item, typed, window, cx);
                        }
                    });
                }));
                if self.page.is_some() {
                    return;
                }
            }
            _ if stale => self.close_page(),
            _ => {}
        }
        let store = Store::get(cx);
        let config = &store.config;
        self.answer = None;
        self.hint = None;
        let mut rows = Vec::new();
        let mut wants_suggestions = false;
        let mut wants_meaning = false;
        if self.chip.is_some() {
            // The text belongs to the chip's item.
        } else if shellcmd::bang(&query).is_some() {
            self.hint = Some(format!("Return runs this in {}", command::shell_for(config.shell()).label()));
        } else if let Some(answer) =
            calc::answer(&query).or_else(|| units::convert(&query, rates_for(config).as_deref()).map(|c| c.shown()))
        {
            self.answer = Some(answer);
        } else if query.is_empty() {
            rows = config.pins().iter().filter_map(|id| self.catalog.index_of(id)).map(Row::Entry).collect();
        } else {
            let catalog = &self.catalog;
            let launches = |i| catalog.entry(i).map_or(0, |e| store.launches.get(&e.id));
            rows = rank(&query, &catalog.searchable, launches).into_iter().map(Row::Entry).collect();
            if query.chars().count() >= 2 {
                wants_suggestions = config.suggestions() && (!config.suggestions_when_no_match() || rows.is_empty());
                if config.settings_search_row() {
                    rows.push(Row::SearchSettings);
                }
                if wants_suggestions && self.suggested_for == query {
                    rows.extend((0..self.suggestions.len()).map(Row::Suggestion));
                }
            }
            wants_meaning = oryx_win::answers::worth_answering(&query, 2) || query.chars().count() >= 5;
            if wants_meaning && self.meaning.0 == query {
                let at = rows.iter().take_while(|row| matches!(row, Row::Entry(_))).count();
                let found: Vec<Row> = self
                    .meaning
                    .1
                    .iter()
                    .filter(|&&i| !rows.iter().any(|row| matches!(row, Row::Entry(e) if *e == i)))
                    .map(|&i| Row::Meaning(i))
                    .collect();
                rows.splice(at..at, found);
            }
        }
        self.rows = rows;
        if !wants_meaning || super::meaning::for_apps(&ai::Setup::from(config)).is_none() {
            self.meaning_task = None;
        } else if self.meaning.0 != query {
            self.find_by_meaning(query.clone(), window, cx);
        }
        if !wants_suggestions {
            self.suggest_task = None;
            self.suggesting.clear();
        } else if self.suggested_for != query && self.suggesting != query {
            self.request_suggestions(query.clone(), window, cx);
        }
        self.selected = None;
        self.scroll.scroll_to_item(0);
        self.update_card(&query, window, cx);
        self.fit(window);
        cx.notify();
    }

    /// The answer card's height now; nothing until it has something to show.
    fn card_height(&self) -> f32 {
        let Some(card) = &self.card else { return 0.0 };
        let sources = if card.passages.is_empty() { 0.0 } else { CARD_SOURCES_HEIGHT };
        let answer = if card.busy || !card.text.is_empty() || (card.answering && !card.passages.is_empty()) {
            text_height(&card.text).max(CARD_ANSWER_HEIGHT)
        } else {
            0.0
        };
        if sources + answer == 0.0 { 0.0 } else { sources + answer + STATUS_HEIGHT + LIST_PADDING }
    }

    /// Starts the answer card for what's typed once typing pauses, or takes it away when the
    /// text isn't a question, a chip or calculation has it, or it's turned off.
    fn update_card(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        let config = &Store::get(cx).config;
        let mode = config.ai_as_you_type().to_string();
        // After "Stop AI server", the card doesn't start it again; an asked question does.
        let wanted = mode != "off"
            && !(ai::stopped() && matches!(mode.as_str(), "answer" | "cited"))
            && self.chip.is_none()
            && self.reply.is_none()
            && self.answer.is_none()
            && self.hint.is_none()
            && oryx_win::answers::worth_answering(query, config.ai_min_words())
            && !(config.ai_only_without_matches() && self.rows.iter().any(|row| matches!(row, Row::Entry(_))));
        if !wanted {
            if self.card.take().is_some() {
                log::info!("card: gone (a chip, a calculation, a program match, or too short)");
            }
            return;
        }
        if self.card.as_ref().is_some_and(|card| card.query == query) || self.card_dismissed.as_deref() == Some(query) {
            return;
        }
        self.card_dismissed = None;
        let mut setup = ai::Setup::quick(config);
        if mode == "sources" {
            setup.sources = config.sources();
        }
        if kiwix::usable(&setup.sources).is_empty() && mode == "sources" {
            self.card = None;
            return;
        }
        // The old card stays up until the new one has something, so the window doesn't jump.
        let (passages, text) = self
            .card
            .take()
            .map(|mut old| (std::mem::take(&mut old.passages), std::mem::take(&mut old.text)))
            .unwrap_or_default();
        let stop = Arc::new(AtomicBool::new(false));
        let (thread_stop, asked) = (stop.clone(), query.to_string());
        let answer = mode == "answer" || mode == "cited";
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(CARD_DELAY).await;
            if thread_stop.load(Ordering::SeqCst) {
                return;
            }
            let (events_tx, mut events) = futures::channel::mpsc::unbounded();
            _ = events_tx.unbounded_send(CardEvent::Started);
            std::thread::spawn(move || {
                if answer {
                    let request = ai::Request {
                        question: asked,
                        extra: "Answer in two or three sentences.".into(),
                        earlier: Vec::new(),
                        reading: kiwix::CARD_READ,
                        quick: true,
                    };
                    log::info!("card: asking the model ({} characters)", request.question.chars().count());
                    ai::ask_with(&setup, &request, thread_stop, |event| match event {
                        ai::Event::Sources(passages) => _ = events_tx.unbounded_send(CardEvent::Passages(passages)),
                        ai::Event::Model(id) => _ = events_tx.unbounded_send(CardEvent::Model(id)),
                        ai::Event::Piece(oryx_win::ai::Piece::Text(text)) => {
                            _ = events_tx.unbounded_send(CardEvent::Text(text))
                        }
                        ai::Event::Piece(oryx_win::ai::Piece::Error(err)) => log::warn!("card: {err}"),
                        _ => {}
                    });
                } else {
                    match kiwix::find(&asked, &setup.sources, kiwix::CARD_READ, super::meaning::for_sources(&setup)) {
                        Ok(passages) => _ = events_tx.unbounded_send(CardEvent::Passages(passages)),
                        Err(err) => log::warn!("kiwix: card: {err}"),
                    }
                }
                _ = events_tx.unbounded_send(CardEvent::Done);
            });
            while let Some(event) = events.next().await {
                if this.update_in(cx, |this, window, cx| this.card_event(event, window, cx)).is_err() {
                    break;
                }
            }
        });
        // In "answer" mode the answer's room stays while a new one comes, so the window doesn't jump.
        let answering = answer && (!passages.is_empty() || !text.is_empty());
        self.card = Some(Card {
            query: query.to_string(),
            passages,
            text,
            stale: true,
            // From the pause in typing on, so the glow shows every time.
            busy: true,
            done_at: None,
            answering,
            model: String::new(),
            stop,
            _task: task,
        });
    }

    fn card_event(&mut self, event: CardEvent, window: &mut Window, cx: &mut Context<Self>) {
        let mode = Store::get(cx).config.ai_as_you_type();
        let Some(card) = self.card.as_mut() else { return };
        match event {
            CardEvent::Started => card.busy = true,
            CardEvent::Model(id) => card.model = id,
            CardEvent::Passages(passages) => {
                card.passages = passages;
                card.text.clear();
                card.stale = false;
                card.answering = mode == "answer" || mode == "cited";
            }
            CardEvent::Text(text) => {
                card.busy = false;
                if card.stale {
                    card.text.clear();
                    card.passages.clear();
                    card.stale = false;
                }
                card.text.push_str(&text);
            }
            CardEvent::Done => {
                card.busy = false;
                card.done_at = Some(std::time::Instant::now());
                redraw_after(GLOW_END, cx);
                card.answering = false;
                if card.stale {
                    // Nothing for the new question: the old one's card goes.
                    card.text.clear();
                    card.passages.clear();
                }
            }
        }
        self.fit(window);
        cx.notify();
    }

    /// Ctrl+Return: the answer page. A finished answer opens in it; otherwise the typed text is
    /// asked there, as a new conversation.
    fn open_answers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query(cx);
        if let Some(reply) = &self.reply
            && reply.question == query
            && reply.done
            && reply.error.is_none()
        {
            let id = reply.conversation.clone();
            self.hide(window, cx);
            answer_window::open(Some(id), cx);
            return;
        }
        let question = query.trim().to_string();
        if question.is_empty() {
            self.hide(window, cx);
            answer_window::open(None, cx);
            return;
        }
        // A finished quick answer to this question goes on the answer page as it is, so its
        // follow-ups build on it instead of asking again.
        if let Some(card) = &self.card
            && self.chip.is_none()
            && card.query == question
            && card.done_at.is_some()
            && !card.stale
            && !card.text.trim().is_empty()
        {
            let id = answers::new_id();
            answers::keep(
                &id,
                oryx_win::answers::Turn {
                    question: question.clone(),
                    answer: card.text.clone(),
                    unchecked: card.passages.is_empty(),
                    sources: card.passages.clone(),
                    model: ai::short_name(&card.model),
                    deep: false,
                },
            );
            self.hide(window, cx);
            answer_window::open(Some(id), cx);
            return;
        }
        let setup = ai::Setup::for_item(&Store::get(cx).config, self.chip_item());
        let id = answers::new_id();
        answers::ask(setup, id.clone(), question, false);
        self.hide(window, cx);
        answer_window::open(Some(id), cx);
    }

    fn render_card(&self, card: &Card, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = cx.theme().clone();
        let rows =
            card.passages.iter().enumerate().map(|(n, passage)| {
                let (url, local) = (passage.url.clone(), passage.local.clone());
                let web = url.clone();
                let snippet: String = passage.text.split_whitespace().collect::<Vec<_>>().join(" ");
                div()
                    .id(("card-source", n))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .px_2()
                    .py_1()
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.secondary))
                    .child(div().flex().gap_2().text_sm().child(div().truncate().child(passage.title.clone())).child(
                        div().flex_none().text_xs().text_color(theme.muted_foreground).child(passage.book.clone()),
                    ))
                    .child(div().text_xs().text_color(theme.muted_foreground).truncate().child(snippet))
                    // Click shows the article from the offline book in the popup, with its pictures;
                    // right click opens it in the browser.
                    .on_click(cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                        if event.is_right_click() {
                            return;
                        }
                        if local.is_empty() {
                            handoff::run(Job::Open(url.clone()), this.hwnd());
                            this.hide(window, cx);
                        } else {
                            this.show_page(local.clone(), None, true, window, cx);
                        }
                    }))
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(move |this, _, window, cx| {
                            handoff::run(Job::Open(web.clone()), this.hwnd());
                            this.hide(window, cx);
                        }),
                    )
            });
        let answer = (card.busy || card.answering || !card.text.is_empty()).then(|| {
            let passages = card.passages.as_slice();
            let body = if card.text.is_empty() {
                div().text_sm().text_color(theme.muted_foreground).child(self.dots()).into_any_element()
            } else {
                let text = oryx_win::kiwix::link_citations(&card.text, passages);
                TextView::markdown("card-text", text).selectable(true).into_any_element()
            };
            div()
                .id("card-answer")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px_2()
                .py_1()
                .border_t_1()
                .border_color(theme.border)
                .text_sm()
                .child(body)
        });
        div()
            .id("card")
            .size_full()
            .flex()
            .flex_col()
            .px(px(LIST_PADDING))
            .pt(px(LIST_PADDING))
            .when(!card.passages.is_empty(), |this| {
                this.child(
                    div().id("card-sources").h(px(CARD_SOURCES_HEIGHT)).flex_none().overflow_y_scroll().children(rows),
                )
            })
            .children(answer)
            .child(
                div()
                    .h(px(STATUS_HEIGHT))
                    .flex_none()
                    .flex()
                    .items_center()
                    .px_2()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .truncate()
                    .child(if card.passages.is_empty() {
                        "From the model's own knowledge, unchecked  ·  Ctrl+Return opens the answer page"
                    } else {
                        "From your offline sources  ·  Ctrl+Return opens the answer page"
                    }),
            )
            .into_any_element()
    }

    /// Asks for suggestions a moment after typing stops; a newer keystroke drops the request.
    /// What search by meaning compares the query with: each catalog entry, by index.
    fn meaning_documents(&self, setup: &ai::Setup) -> Vec<String> {
        (0..self.catalog.searchable.len())
            .map(|i| {
                let name = self.catalog.entry(i).map(|e| e.name.as_str()).unwrap_or_default();
                let text = if self.catalog.is_setting(i) {
                    match settings::hints(name) {
                        "" => format!("Windows setting: {name}"),
                        hints => format!("Windows setting: {name}. For {hints}."),
                    }
                } else {
                    format!("App: {name}")
                };
                super::meaning::document_text(setup, name, &text)
            })
            .collect()
    }

    fn find_by_meaning(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        let setup = ai::Setup::from(&Store::get(cx).config);
        let documents = self.meaning_documents(&setup);
        self.meaning_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let text = query.clone();
            let found = cx
                .background_executor()
                .spawn(async move { super::meaning::nearest(&setup, &text, &documents, 4) })
                .await;
            let found = match found {
                Ok(found) => {
                    let scores: Vec<String> = found.iter().map(|(i, score)| format!("{i}:{score:.2}")).collect();
                    log::info!("meaning: {} found ({})", found.len(), scores.join(" "));
                    found.into_iter().map(|(i, _)| i).collect()
                }
                Err(err) => {
                    log::warn!("meaning: {err}");
                    Vec::new()
                }
            };
            _ = this.update_in(cx, |this, window, cx| {
                if this.query(cx) == query {
                    this.meaning = (query, found);
                    let selected = this.selected;
                    this.refresh_results(window, cx);
                    this.selected = selected;
                }
            });
        }));
    }

    fn request_suggestions(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        self.suggesting = query.clone();
        self.suggest_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            let text = query.clone();
            let list = cx.background_executor().spawn(async move { suggest::fetch(&text) }).await;
            _ = this.update_in(cx, |this, window, cx| {
                this.suggesting.clear();
                if this.query(cx) == query {
                    this.suggestions = list;
                    this.suggested_for = query;
                    let selected = this.selected;
                    this.refresh_results(window, cx);
                    this.selected = selected;
                }
            });
        }));
    }

    /// The row Return opens: the one picked with the arrows, or else the top match. The
    /// Settings search row and suggestions only when picked.
    fn highlighted(&self, cx: &App) -> Option<usize> {
        self.selected
            .or_else(|| (matches!(self.rows.first(), Some(Row::Entry(_))) && !self.query(cx).is_empty()).then_some(0))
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
        if let Some(reply) = &self.reply
            && reply.question == query
        {
            if reply.done && reply.error.is_none() && !reply.text.trim().is_empty() {
                handoff::run(Job::Copy(reply.text.trim().to_string()), self.hwnd());
                self.hide(window, cx);
            }
            return;
        }
        if let Some(item) = self.chip_item().cloned() {
            if !self.loaded {
                self.submit_when_loaded = true;
                return;
            }
            return self.run_item(item, query, window, cx);
        }
        if let Some(command) = shellcmd::bang(&query) {
            if !command.is_empty() {
                command::run(command.to_string(), Store::get(cx).config.shell());
                self.hide(window, cx);
            }
            return;
        }
        if query.is_empty() {
            return;
        }
        let rates = rates_for(&Store::get(cx).config);
        if let Some(answer) = calc::answer(&query).or_else(|| units::convert(&query, rates.as_deref()).map(|c| c.value))
        {
            handoff::run(Job::Copy(answer), self.hwnd());
            return self.hide(window, cx);
        }
        // Never treat an app name as a sentence because the list was still loading.
        if !self.loaded {
            self.submit_when_loaded = true;
            return;
        }
        match self.highlighted(cx) {
            Some(row) => self.open_row(row, window, cx),
            None => self.send_to_primary(query, window, cx),
        }
    }

    /// Return rule 7: the text goes to the first App, Link or Saved text item on the deck.
    fn send_to_primary(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        match self.deck.primary() {
            Some(primary) => {
                let item = self.deck.items[primary].clone();
                self.run_item(item, text, window, cx);
            }
            None => self.show_status("Add an app to the deck in settings first", window, cx),
        }
    }

    /// A click on a deck item, or Ctrl+1…9. With text typed it runs with it; with nothing typed
    /// it becomes the chip the text goes to. Items that take no text run at once.
    /// A click on the Oryx pill: the text goes to Oryx's own search, as before any Tab.
    fn click_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chip.is_some() {
            self.deck_spots.cycled_back = true;
            self.set_chip(None, window, cx);
        }
    }

    fn click_item(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.deck.items.get(index).cloned() else { return };
        let text = self.query(cx);
        let same = self.chip.as_ref() == Some(&item.id);
        if !self.loaded {
            // Rare: clicked in the first seconds after the very first start.
            self.show_status("Still reading the app list, try again in a moment", window, cx);
            return;
        }
        // A website shown in the popup, or an assistant, becomes the chip and shows its page or
        // answer at once, like Tab landing on it; a second click on a page shown opens it in
        // the browser.
        let popup = item.opens_in_popup(Store::get(cx).config.page_popup());
        let ask = item.kind() == Some(ItemKind::Ask);
        if !text.is_empty() && (popup || ask) && !(same && (self.page.is_some() || self.reply.is_some())) {
            if !same {
                self.set_chip(Some(item.id.clone()), window, cx);
            }
            self.page_wait = None;
            if ask {
                self.ask(item, text, window, cx);
            } else {
                self.run_item(item, text, window, cx);
            }
        } else if same || !item.takes_text() || (self.chip.is_none() && !text.is_empty()) {
            self.run_item(item, text, window, cx);
        } else {
            self.set_chip(Some(item.id), window, cx);
        }
    }

    fn click_nth(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(&index) = self.deck.ordered().get(n) {
            self.click_item(index, window, cx);
        }
    }

    /// Runs a deck item with the text, then hides. Problems that the user can fix right here
    /// show in the status line and keep the window up.
    fn run_item(&mut self, item: DeckItem, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let amazon = handoff::amazon_domain(Store::get(cx).config.amazon());
        let typed = text.chars().count();
        let job = match item.kind() {
            Some(ItemKind::App) => {
                let Some(app) = self.catalog.by_id(&item.app).cloned() else {
                    let message = if item.app.is_empty() {
                        format!("Pick an app for {} in settings", item.label)
                    } else {
                        format!("{} isn't installed", item.label)
                    };
                    return self.show_status(message, window, cx);
                };
                Store::record_launch(cx, &app.id);
                if text.is_empty() {
                    Job::Open(app.open.clone())
                } else {
                    let handoffs = deck::app_handoffs(&item, &app.name, &amazon, &text);
                    Job::App { target: Target::of(&app), text, handoffs }
                }
            }
            Some(ItemKind::Link) => match deck::link_target(&item.template.replace("{amazon}", &amazon), &text) {
                // Shown in the answer popup first; Return on the page shown opens it in the browser.
                Some(url)
                    if item.opens_in_popup(Store::get(cx).config.page_popup())
                        && self.page.as_ref().is_none_or(|(shown, _)| *shown != url) =>
                {
                    log::info!("deck: {} in the page view with {typed} characters", item.label);
                    return self.show_page(url, Some(text), false, window, cx);
                }
                Some(url) => Job::Open(url),
                None => return self.show_status(format!("Type something for {}", item.label), window, cx),
            },
            Some(ItemKind::Copy) => {
                let value = deck::fill(&item.template, &text);
                if value.is_empty() {
                    return self.show_status("Type something to copy", window, cx);
                }
                Job::Copy(value)
            }
            Some(ItemKind::Text) => {
                let value = deck::stored_text(&item, &text);
                match item.then.as_str() {
                    deck::THEN_OPEN => match deck::link_target("", &value) {
                        Some(url) if !(item.template.contains("{q}") && text.is_empty()) => Job::Open(url),
                        _ => return self.show_status(format!("Type something for {}", item.label), window, cx),
                    },
                    deck::THEN_SHARE if value.trim().is_empty() => {
                        return self.show_status("Type something to share", window, cx);
                    }
                    deck::THEN_SHARE => Job::Share(value),
                    _ if value.is_empty() => return self.show_status("Type something to copy", window, cx),
                    _ => Job::Copy(value),
                }
            }
            Some(ItemKind::Settings) => {
                let page = item.template.trim();
                Job::Open(if page.is_empty() { "ms-settings:".into() } else { page.to_string() })
            }
            Some(ItemKind::Screenshot) => Job::Open("ms-screenclip:".into()),
            Some(ItemKind::Ask) => {
                if text.trim().is_empty() {
                    return self.show_status("Type a question", window, cx);
                }
                log::info!("deck: {} ({}) with {typed} characters", item.label, item.kind);
                return self.ask(item, text, window, cx);
            }
            Some(ItemKind::Terminal) => {
                let picked = Shell::parse(&item.app).or_else(|| Store::get(cx).config.shell());
                Job::Terminal {
                    command: shellcmd::terminal_command(&item.template, &text),
                    shell: command::shell_for(picked),
                }
            }
            Some(ItemKind::Share) => {
                let value = deck::fill(&item.template, &text);
                if value.trim().is_empty() {
                    return self.show_status("Type something to share", window, cx);
                }
                Job::Share(value)
            }
            Some(ItemKind::Timer) => {
                let raw = if text.trim().is_empty() { item.template.clone() } else { text.clone() };
                let Some((seconds, words)) = duration::parse_duration(&raw, 60) else {
                    return self.show_status("Say how long, like 10m or 1h30m", window, cx);
                };
                if !(1..=24 * 3600).contains(&seconds) {
                    return self.show_status("A timer can run from 1 second to 24 hours", window, cx);
                }
                let label = if words.is_empty() { item.label.clone() } else { words };
                timers::start(seconds, label);
                log::info!("deck: {} ({}) with {typed} characters", item.label, item.kind);
                return self.hide(window, cx);
            }
            None => {
                return self.show_status(format!("{} has an unknown type \"{}\"", item.label, item.kind), window, cx);
            }
        };
        log::info!("deck: {} ({}) with {typed} characters", item.label, item.kind);
        handoff::run(job, self.hwnd());
        self.hide(window, cx);
    }

    /// An Ask item: the answer streams in under the deck, and the item stays as the chip, so
    /// changing the text and pressing Return asks again.
    fn ask(&mut self, item: DeckItem, question: String, window: &mut Window, cx: &mut Context<Self>) {
        let config = &Store::get(cx).config;
        let mut setup = ai::Setup::for_item(config, Some(&item));
        // In the popup, an item without a model of its own asks the popup's.
        if item.model().is_none()
            && let Some(model) = config.ai_quick_model()
        {
            setup.model = Some(model);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (events_tx, mut events) = futures::channel::mpsc::unbounded();
        let mut extra = item.template.clone();
        // The answer takes the popup's place; it keeps its height until the answer comes.
        if self.page.is_some() {
            self.answer_hold = self.answer_hold.max(self.answer_height() - HANDLE_HEIGHT);
            self.close_page();
        }
        let next_model = ai::ask_model(&item, config).map(|id| ai::short_name(&id));
        if config.ai_pass_answer()
            && let Some((model, text)) = self.answer_so_far(&question)
            && next_model.as_deref() != Some(model.as_str())
        {
            log::info!("ask: passing on {model}'s answer");
            let passed = oryx_win::answers::passed_answer(&model, &text);
            extra = if extra.trim().is_empty() { passed } else { format!("{}\n\n{passed}", extra.trim()) };
        }
        let (thread_stop, asked) = (stop.clone(), question.clone());
        std::thread::spawn(move || {
            ai::ask(&setup, &asked, &extra, thread_stop, |event| _ = events_tx.unbounded_send(event));
        });
        let task = cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.next().await {
                if this.update_in(cx, |this, _, cx| this.reply_event(event, cx)).is_err() {
                    break;
                }
            }
        });
        if self.chip.as_ref() != Some(&item.id) {
            self.chip = Some(item.id.clone());
            self.scroll_to_chip();
            let placeholder = format!("Text for {}", ai::chip_label(&item, &Store::get(cx).config));
            self.input.update(cx, |input, cx| input.set_placeholder(placeholder, window, cx));
        }
        self.card = None;
        self.reply = Some(Reply {
            question,
            conversation: answers::new_id(),
            model: None,
            text: String::new(),
            waiting: Some("Asking…".into()),
            error: None,
            done: false,
            done_at: None,
            sources: None,
            stop,
            scroll: ScrollHandle::new(),
            _task: task,
        });
        self.rows.clear();
        self.answer = None;
        self.status = None;
        self.fit(window);
        cx.notify();
    }

    /// The answer already given to this question, by an Ask item or as it was typed, with the
    /// model that gave it: what the next model asked gets to build on.
    fn answer_so_far(&self, question: &str) -> Option<(String, String)> {
        if let Some(reply) = &self.reply
            && reply.question.trim() == question.trim()
            && reply.error.is_none()
            && !reply.text.trim().is_empty()
        {
            return Some((reply.model.clone().unwrap_or_default(), reply.text.clone()));
        }
        let card = self.card.as_ref()?;
        (card.query.trim() == question.trim() && !card.stale && !card.text.trim().is_empty())
            .then(|| (ai::short_name(&card.model), card.text.clone()))
    }

    fn reply_event(&mut self, event: ai::Event, cx: &mut Context<Self>) {
        let Some(reply) = self.reply.as_mut() else { return };
        match event {
            ai::Event::Waiting(text) => reply.waiting = Some(text),
            ai::Event::Model(id) => reply.model = Some(ai::short_name(&id)),
            ai::Event::Sources(passages) => reply.sources = Some(passages),
            ai::Event::Piece(ai_piece) => match ai_piece {
                oryx_win::ai::Piece::Text(text) => {
                    self.answer_hold = 0.0;
                    reply.waiting = None;
                    reply.text.push_str(&text);
                    reply.scroll.scroll_to_bottom();
                }
                oryx_win::ai::Piece::Thinking(_) => {
                    if reply.text.is_empty() {
                        reply.waiting = Some("Thinking…".into());
                    }
                }
                oryx_win::ai::Piece::Error(error) => {
                    self.answer_hold = 0.0;
                    reply.waiting = None;
                    reply.error = Some(error);
                    reply.done = true;
                    reply.done_at = Some(std::time::Instant::now());
                }
                oryx_win::ai::Piece::Done => {
                    reply.waiting = None;
                    reply.done = true;
                    reply.done_at = Some(std::time::Instant::now());
                    redraw_after(GLOW_END, cx);
                    if !reply.text.trim().is_empty() {
                        // Kept, so the answer page can show it and take follow-ups.
                        let sources = reply.sources.clone().unwrap_or_default();
                        answers::keep(
                            &reply.conversation,
                            oryx_win::answers::Turn {
                                question: reply.question.clone(),
                                answer: reply.text.clone(),
                                unchecked: sources.is_empty(),
                                sources,
                                model: reply.model.clone().unwrap_or_default(),
                                deep: false,
                            },
                        );
                    }
                }
            },
        }
        cx.notify();
    }

    fn render_reply(&self, reply: &Reply, cx: &App) -> gpui::AnyElement {
        let theme = cx.theme();
        let body = if let Some(error) = &reply.error {
            div().text_color(theme.danger).child(error.clone()).into_any_element()
        } else if reply.text.is_empty() {
            div()
                .text_color(theme.muted_foreground)
                .child(reply.waiting.clone().unwrap_or_else(|| self.dots().into()))
                .into_any_element()
        } else {
            let passages = reply.sources.as_deref().unwrap_or_default();
            let mut text = oryx_win::kiwix::link_citations(&reply.text, passages);
            if reply.done && !passages.is_empty() {
                // The sources the answer cites, or all of them when it cites none; each opens its article.
                let cited = oryx_win::kiwix::citations(&reply.text);
                let shown: Vec<usize> = if cited.iter().any(|&n| n <= passages.len()) {
                    cited.into_iter().filter(|&n| n >= 1 && n <= passages.len()).collect()
                } else {
                    (1..=passages.len()).collect()
                };
                text.push_str("\n\n---\n");
                for n in shown {
                    let passage = &passages[n - 1];
                    let url = passage.url.replace(' ', "%20").replace(')', "%29");
                    text.push_str(&format!("\n\\[{n}\\] [{}]({url}) · {}  ", passage.title, passage.book));
                }
            }
            // A source link shows the article from the offline book in the popup; Ctrl+click
            // opens it in the browser.
            let locals: Vec<(String, String)> = passages
                .iter()
                .filter(|p| !p.local.is_empty())
                .map(|p| (p.url.replace(' ', "%20").replace(')', "%29"), p.local.clone()))
                .collect();
            let asks = self.page_requests.clone();
            TextView::markdown("reply-text", text)
                .selectable(true)
                .stream_fade(true)
                .on_link_click(move |link, event, _, cx| {
                    let local = locals.iter().find(|(url, _)| url.as_str() == link.as_ref()).map(|(_, l)| l.clone());
                    match local {
                        Some(local) if !event.modifiers().control => _ = asks.unbounded_send(local),
                        _ => cx.open_url(link),
                    }
                })
                .into_any_element()
        };
        let mut footer = Vec::new();
        if let Some(model) = &reply.model {
            footer.push(model.clone());
        }
        footer.push(match reply.sources.as_deref() {
            Some([]) => "Not in your sources: from the model's own knowledge, unchecked".to_string(),
            Some(_) => "From your offline sources".to_string(),
            None => "From the model's own knowledge, unchecked".to_string(),
        });
        if reply.done && reply.error.is_none() {
            footer.push("Return copies".into());
            footer.push("Ctrl+Return opens the answer page".into());
        }
        footer.push("Esc closes".into());
        div()
            .id("reply")
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("reply-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&reply.scroll)
                    .px_4()
                    .py_3()
                    .child(body),
            )
            .child(
                div()
                    .h(px(STATUS_HEIGHT))
                    .flex_none()
                    .flex()
                    .items_center()
                    .px_4()
                    .border_t_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .truncate()
                    .child(footer.join("  ·  ")),
            )
            .into_any_element()
    }

    /// Ctrl+D: adds the highlighted app to the deck, or takes it off.
    fn toggle_deck(&mut self, _: &ToggleDeck, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.highlighted(cx) else { return };
        let Some(Row::Entry(index) | Row::Meaning(index)) = self.rows.get(row).copied() else { return };
        let Some(app) = self.catalog.apps.get(index).cloned() else { return };
        let on_deck = |item: &DeckItem| item.kind() == Some(ItemKind::App) && item.app == app.id;
        let message = if let Some(at) = self.deck.items.iter().position(on_deck) {
            self.deck.items.remove(at);
            format!("Took {} off the deck", app.name)
        } else {
            let mut item = DeckItem::new(ItemKind::App, &app.name);
            item.app = app.id.clone();
            self.deck.items.push(item);
            format!("Added {} to the deck", app.name)
        };
        let deck = self.deck.clone();
        Store::update_config(cx, |config| config.set_deck(&deck));
        self.show_status(message, window, cx);
    }

    /// Right-click on a deck item: its editor in the settings window.
    fn edit_item(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.deck.items.get(index).map(|item| item.id.clone());
        self.hide(window, cx);
        super::settings_window::open(id, cx);
    }

    /// Tab and Shift+Tab aim the text at the next or previous deck item, shown as the chip.
    fn cycle_target(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.chip.as_ref().and_then(|id| self.deck.items.iter().position(|item| &item.id == id));
        // Tab goes through every item, the first too, so its page shows like the others'.
        let next = self.deck.cycle(current, forward, true).map(|i| self.deck.items[i].id.clone());
        self.deck_spots.cycled_back = !forward;
        self.set_chip(next, window, cx);
        self.preview_chip(window, cx);
    }

    /// Shows what the chosen item gives for the text typed, as landing on it with Tab does.
    fn preview_chip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A website shown in the popup shows its page as soon as Tab lands on it; a page is
        // cheap to start and to stop. An assistant answers what's typed, in the same panel, once
        // Tab stays on it a moment, so passing through doesn't run every model.
        let query = self.query(cx);
        let config = &Store::get(cx).config;
        let (every, delay) = (config.page_popup(), config.ask_delay());
        self.page_wait = None;
        if let Some(item) = self.chip_item().filter(|item| item.opens_in_popup(every)).cloned()
            && !query.is_empty()
        {
            // Only ever shown here: landing on an item whose page already shows (the wheel or
            // Tab coming back round to it) must not open it in the browser, as Return would.
            let amazon = handoff::amazon_domain(Store::get(cx).config.amazon());
            let url = deck::link_target(&item.template.replace("{amazon}", &amazon), &query);
            if url.is_some_and(|url| self.page.as_ref().is_none_or(|(shown, _)| *shown != url)) {
                self.run_item(item, query, window, cx);
            }
            return;
        }
        if let Some(item) = self.chip_item().filter(|item| item.kind() == Some(ItemKind::Ask)).cloned()
            && !query.is_empty()
        {
            self.page_wait = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(delay)).await;
                _ = this.update_in(cx, |this, window, cx| {
                    if this.chip.as_ref() == Some(&item.id) && this.query(cx) == query {
                        log::info!("deck: {} on Tab with {} characters", item.label, query.chars().count());
                        this.ask(item, query, window, cx);
                    }
                });
            }));
        }
    }

    /// Pins the chip, or unpins it (a right-click on it).
    /// Pins the chip, or unpins it (a right-click on it). Unpinned, what it kept goes once
    /// another item takes the chip, as for any item.
    fn toggle_chip_pin(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.chip.clone() else { return };
        self.pinning.pinned = !self.pinning.pinned;
        if self.pinning.pinned {
            self.pinning.pins.insert(id, Pin { text: String::new(), reply: None, page: None });
        } else {
            self.pinning.pins.remove(&id);
            super::page::unload(&id);
        }
        self.save_pin(cx);
        cx.notify();
    }

    /// Puts what the pinned chip shows aside as another item takes the chip: its text, its
    /// answer if finished, and its page, kept loaded out of sight. The input starts empty for
    /// the next item.
    fn stash_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.chip.clone() else { return };
        let text = self.input.read(cx).value().to_string();
        // An answer still coming is asked again on the way back.
        let reply = self.reply.take().filter(|reply| reply.done);
        let page = self.page.take();
        if page.is_some() {
            self.page_task = None;
            super::page::park(&id);
        }
        self.pinning.pins.insert(id, Pin { text, reply, page });
        self.input.update(cx, |input, cx| input.set_value("", window, cx));
        self.save_pin(cx);
    }

    /// Brings back what a pinned item kept, now it has the chip again.
    fn unstash_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.chip.clone() else { return };
        let Some(pin) = self.pinning.pins.get_mut(&id) else { return };
        let (text, reply, page) = (pin.text.clone(), pin.reply.take(), pin.page.take());
        self.answer_hold = 0.0;
        if reply.is_some() {
            self.reply = reply;
        }
        if let Some(page) = page {
            self.close_page();
            self.reply = None;
            self.page = Some(page);
            let send = self.listen_to_page(window, cx);
            super::page::unpark(&id, send);
        }
        self.input.update(cx, |input, cx| input.set_value(text, window, cx));
        self.fit(window);
        cx.notify();
    }

    /// Keeps the pinned items and their text in the settings, and which one has the chip.
    fn save_pin(&self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        let mut pins: Vec<(String, String)> = self
            .pinning.pins
            .iter()
            .map(|(id, pin)| {
                let text = if self.chip.as_ref() == Some(id) { text.clone() } else { pin.text.clone() };
                (id.clone(), text)
            })
            .collect();
        pins.sort();
        let shown = self.chip.clone().filter(|_| self.pinning.pinned).map(|id| (id, text.clone()));
        let config = &Store::get(cx).config;
        if config.pinned_chips() != pins || config.pinned_chip() != shown {
            Store::update_config(cx, |config| {
                config.set_pinned_chips(&pins);
                config.set_pinned_chip(shown.as_ref().map(|(id, text)| (id.as_str(), text.as_str())));
            });
        }
    }

    /// After a restart, puts the pinned items back with their text, and the one that had the
    /// chip back in it, showing its page or answer again.
    fn restore_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.pinning.pin_restored, true) {
            return;
        }
        let config = &Store::get(cx).config;
        let mut pins = config.pinned_chips();
        let shown = config.pinned_chip();
        // Pinned before items had pins of their own.
        if let Some(shown) = shown.clone().filter(|shown| !pins.iter().any(|(id, _)| *id == shown.0)) {
            pins.push(shown);
        }
        for (id, text) in pins {
            if self.deck.items.iter().any(|item| item.id == id) {
                self.pinning.pins.insert(id, Pin { text, reply: None, page: None });
            }
        }
        if let Some((id, _)) = shown.filter(|(id, _)| self.pinning.pins.contains_key(id)) {
            self.set_chip(Some(id), window, cx);
            self.preview_chip(window, cx);
        }
        self.save_pin(cx);
    }

    fn backspace_chip(&mut self, _: &BackspaceChip, window: &mut Window, cx: &mut Context<Self>) {
        if self.chip.is_some() && self.input.read(cx).value().is_empty() {
            self.set_chip(None, window, cx);
        } else {
            cx.propagate();
        }
    }

    fn open_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        match self.rows.get(row).copied() {
            Some(Row::Entry(index) | Row::Meaning(index)) => {
                let Some(entry) = self.catalog.entry(index).cloned() else { return };
                if entry.open == settings::ORYX_SETTINGS {
                    self.hide(window, cx);
                    super::open_settings(cx);
                } else if let Some(action) = SystemAction::from_open(&entry.open) {
                    handoff::run(Job::System(action), self.hwnd());
                    self.hide(window, cx);
                } else {
                    // Passes the right to come to front on to the app while Oryx still has it, then hides.
                    launch::open(&entry.open);
                    self.hide(window, cx);
                }
                Store::record_launch(cx, &entry.id);
            }
            Some(Row::SearchSettings) => {
                handoff::run(Job::SettingsSearch(self.query(cx)), self.hwnd());
                self.hide(window, cx);
            }
            Some(Row::Suggestion(i)) => {
                let Some(text) = self.suggestions.get(i).cloned() else { return };
                self.send_to_primary(text, window, cx);
            }
            None => {}
        }
    }

    fn toggle_pin(&mut self, _: &TogglePin, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.selected.or_else(|| self.highlighted(cx)) {
            self.toggle_pin_row(row, window, cx);
        }
    }

    fn toggle_pin_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let index = match self.rows.get(row).copied() {
            Some(Row::Entry(index) | Row::Meaning(index)) => index,
            // On a suggestion it puts the text in the input instead, to edit it.
            Some(Row::Suggestion(i)) => {
                let Some(text) = self.suggestions.get(i).cloned() else { return };
                self.input.update(cx, |input, cx| {
                    input.set_value(text, window, cx);
                    input.focus(window, cx);
                });
                return self.refresh_results(window, cx);
            }
            _ => return,
        };
        let Some(app) = self.catalog.entry(index).cloned() else { return };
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
        if config.ai_load() == "show" || matches!(config.ai_as_you_type(), "answer" | "cited") {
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

    /// Shows `url` in the answer popup's page view, for the text `typed` (what's typed now when
    /// None). `local` pages are articles from the offline sources.
    fn show_page(
        &mut self,
        url: String,
        typed: Option<String>,
        local: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let typed = typed.unwrap_or_else(|| self.query(cx));
        // The page view stays up and loads the new page, so the popup doesn't close and open
        // again. An offline article's answer stays under it and shows again once it closes;
        // another item's answer goes.
        self.page_task = None;
        self.answer_hold = 0.0;
        if !local {
            self.reply = None;
        }
        self.rows.clear();
        self.answer = None;
        self.status = None;
        // The page goes where the answer panel will be, once the window has grown for it.
        self.page = Some((url.clone(), typed));
        // It's put in place once the panel is laid out (see the canvas in render).
        let unplaced = super::page::Bounds {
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
        let rgba = gpui::Rgba::from(cx.theme().background);
        let to = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let background = (to(rgba.r), to(rgba.g), to(rgba.b), 255);
        // Round the page's corners, it fades to the panel's border, drawn over the fill.
        let border = gpui::Rgba::from(cx.theme().border);
        let over = |b: f32, f: f32| b * border.a + f * (1.0 - border.a);
        super::page::set_edge_colour((
            to(over(border.r, rgba.r)),
            to(over(border.g, rgba.g)),
            to(over(border.b, rgba.b)),
            255,
        ));
        let send = self.listen_to_page(window, cx);
        super::page::show(self.hwnd, &url, local, unplaced, background, send);
        self.fit(window);
        cx.notify();
    }

    /// Hears what the page shown asks of the launcher, until another page is shown.
    fn listen_to_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl Fn(super::page::PageEvent) + 'static {
        let (events_tx, mut events) = futures::channel::mpsc::unbounded();
        self.page_task = Some(cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.next().await {
                let done = this.update_in(cx, |this, window, cx| match event {
                    super::page::PageEvent::Open(url) | super::page::PageEvent::Failed(url) => {
                        handoff::run(Job::Open(url), this.hwnd());
                        this.hide(window, cx);
                    }
                    super::page::PageEvent::OpenBehind(url) => {
                        log::info!("page: a link opened in a browser tab behind");
                        super::launch::open_behind(&url);
                    }
                    super::page::PageEvent::Close => {
                        this.close_page();
                        this.input.update(cx, |input, cx| input.focus(window, cx));
                        this.fit(window);
                        cx.notify();
                    }
                });
                if done.is_err() {
                    break;
                }
            }
        }));
        move |event| {
            _ = events_tx.unbounded_send(event);
        }
    }

    fn close_page(&mut self) {
        if self.page.take().is_some() {
            super::page::close();
        }
        self.page_task = None;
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

    /// The item's icon on a rounded tile: its file's, the app's, the website's, or its glyph.
    /// Images sit inside the tile whole.
    fn item_icon(&self, item: &DeckItem, size: f32, round: f32, cx: &App) -> gpui::AnyElement {
        let icon = self.item_face(item, size, round, cx);
        let icon = match ai::ask_badge(item, &Store::get(cx).config) {
            Some((_, version)) if !version.is_empty() => badged(icon, version, size, cx),
            _ => icon,
        };
        if self.pinning.pins.contains_key(&item.id) { pin_badged(icon, size, cx) } else { icon }
    }

    fn item_face(&self, item: &DeckItem, size: f32, round: f32, cx: &App) -> gpui::AnyElement {
        let config = &Store::get(cx).config;
        let tile = div()
            .relative()
            .size(px(size))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(super::shape::fill([round; 4], config.tile_smoothing(), cx.theme().border));
        if let Some(image) = deck::icon_file(item).and_then(|path| Store::get(cx).file_icons.get(path)) {
            return tile.child(img(image.clone()).size(px(size * 0.7))).into_any_element();
        }
        if let Some(image) = deck::icon_app(item).and_then(|id| self.icons.get(id)) {
            return tile.child(img(image.clone()).size(px(size * 0.7))).into_any_element();
        }
        if let Some(image) = deck::site_host(item).and_then(|host| self.site_icons.get(&host)) {
            // Favicons are small, so they stay a little smaller than app icons.
            return tile.child(img(image.clone()).size(px(size * 0.6))).into_any_element();
        }
        if let Some(image) = ai::ask_badge(item, &Store::get(cx).config).and_then(|(host, _)| self.site_icons.get(host))
        {
            return tile.child(img(image.clone()).size(px(size * 0.6))).into_any_element();
        }
        tile.text_size(px(size * 0.5)).child(deck::glyph(item)).into_any_element()
    }

    /// Each deck item's pill width, by its index: the icon, and its label as wide as its text,
    /// up to a limit past which it's cut short.
    fn pill_widths(&self, window: &Window, cx: &App) -> Vec<f32> {
        let look = self.deck_look;
        let bare = look.tile + look.room * 2.0;
        if !look.labels {
            return vec![bare; self.deck.items.len() + 1];
        }
        let text = cx.text_system();
        let font = text.resolve_font(&gpui::font(cx.theme().font_family.clone()));
        let size = window.rem_size() * 0.875;
        // The items', then the Oryx pill's at its index (one past them).
        self.deck
            .items
            .iter()
            .map(|item| item.label.as_str())
            .chain([SEARCH_LABEL])
            .map(|label_text| {
                let label: f32 = label_text
                    .chars()
                    .map(|ch| text.advance(font, size, ch).map_or(f32::from(size) * 0.55, |a| f32::from(a.width)))
                    .sum();
                // The label ends on the centre of the pill's round end.
                look.room * 2.0 + look.tile + label.ceil().min(PILL_LABEL_MAX) + PILL_GAP / 2.0 + look.pill_round()
            })
            .collect()
    }

    fn render_deck(&self, widths: &[f32], cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let rows = self.deck_rows();
        if rows.is_empty() {
            return None;
        }
        let theme = cx.theme().clone();
        let look = self.deck_look;
        let pad = look.pad;
        let outline = self.outline;
        // Pills further from the chosen tab fade, so the eye stays on it; at the panel's edge
        // they go on under the frame, into the shade along it, which is drawn over them.
        let width = |index: usize| widths.get(index).copied().unwrap_or(look.cell_height());
        let chosen_width = self.deck_rows().iter().flatten().find(|&&i| self.is_chosen(i)).map(|&i| width(i));
        // The chosen pill's row is always a loop, seen through the panel, its pills repeating to
        // fill it however wide it is: Tab lights the next pill on, the tab sliding to it, and
        // only once it would cross the margin (2 pills kept in view on the left, 2 and a share
        // of the third on the right) does the row slide under it instead, just enough. Round
        // past the last item it goes on to the first, the next pill along: the tab never jumps
        // back across the panel. Shift+Tab the same the other way.
        let room = outline.width - 2.0 - pad * 2.0;
        let rows = self.slide_rows(rows, &width, room);
        let place = |(row, cut, chosen): &DeckLine, at: usize| -> (Option<f32>, f32) {
            let length: f32 = row.iter().map(|&i| width(i)).sum();
            let before: f32 = row[..at].iter().map(|&i| width(i)).sum();
            let half = width(row[at]) / 2.0;
            if chosen.is_none() && length <= room + 0.5 {
                return (None, 1.0 + pad + ((room - length) / 2.0).max(0.0) + before + half);
            }
            (Some(-cut), 1.0 + pad + before + half - cut)
        };
        let tab_x = rows.iter().find_map(|line| Some(place(line, line.2?).1));
        self.deck_spots.tab_at.set(None);
        self.pinning.pin_spots.borrow_mut().clear();
        // Where a corner curves in beside the pills, they and the fade at the row's end stop
        // short of the curve; the chosen pill stands clear of it as it is.
        let inside = {
            let top = 1.0 + pad + PILL_GAP / 2.0;
            self.inside_shape(top, top + rows.len() as f32 * look.cell_height() - PILL_GAP, cx)
        };
        let rows = rows.into_iter().enumerate().map(|(row_index, laid)| {
            let mut line = div().id(("deck-row", row_index)).w_full().flex().flex_row().px(px(pad));
            let scrolled = self.deck_scrolls.get(row_index).map_or(0.0, |scroll| f32::from(scroll.offset().x));
            // Where the row's cells start in the panel, and its middle's height there: a row
            // shorter than the deck sits in its middle. The chosen item's row slides as
            // `place` says.
            // Where each pill starts along the row, and the row's whole length.
            let row = laid.0.clone();
            let mut lefts = Vec::with_capacity(row.len());
            let mut length = 0.0;
            for &index in &row {
                lefts.push(length);
                length += width(index);
            }
            let chosen_at = laid.2;
            let shift = chosen_at.and_then(|at| place(&laid, at).0);
            // The chosen item's row is slid by hand, exactly to where the tab is; a scroll
            // there would clamp it at the row's ends and part the pills from the tab.
            line = match (shift, self.deck_scrolls.get(row_index)) {
                (None, Some(scroll)) => line.overflow_x_scroll().track_scroll(scroll),
                (None, None) => line.overflow_x_scroll(),
                (Some(_), _) => line.overflow_hidden(),
            };
            let start = match shift {
                Some(shift) => 1.0 + pad + shift,
                None => 1.0 + pad + ((room - length) / 2.0).max(0.0) + scrolled,
            };
            let middle = 1.0 + pad + (row_index as f32 + 0.5) * look.cell_height();
            // A row shorter than the deck sits in its middle; a longer one scrolls.
            let cells = div().flex_none().flex().flex_row();
            let cells = match shift {
                Some(shift) => cells.ml(px(shift)),
                None => cells.mx_auto(),
            };
            let cells = cells.children(row.into_iter().enumerate().map(|(at, index)| {
                let cell = width(index);
                let spot = PillSpot {
                    index,
                    chosen: chosen_at == Some(at),
                    away: chosen_at.map(|chosen| at.abs_diff(chosen)),
                    centre: (start + lefts[at] + cell / 2.0, middle),
                    width: cell,
                    // Where this pill (this copy of it, round the loop) starts in its row.
                    copy_x: chosen_at.is_some().then_some(start - 1.0 - pad + lefts[at]),
                };
                self.deck_pill(&spot, tab_x, inside, &theme, cx)
            }));
            line.child(cells)
        });
        Some(
            div()
                .id("deck")
                .flex_none()
                .w_full()
                .py(px(pad))
                .relative()
                .child(div().w_full().flex().flex_col().children(rows))
                // The row fades away into the strip at each end, where the frame ends.
                .children([90.0, 270.0].map(|angle| {
                    let strip = deck_strip(cx);
                    let fade = gpui::linear_gradient(
                        angle,
                        gpui::linear_color_stop(strip, 0.0),
                        gpui::linear_color_stop(strip.opacity(0.0), 1.0),
                    );
                    // Not over the chosen tab, which stands at the left end on a round corner.
                    let room = match tab_x {
                        Some(tab_x) if angle < 180.0 => (tab_x - chosen_width.unwrap_or(0.0) / 2.0).max(0.0),
                        _ => f32::MAX,
                    };
                    // From the border's inner edge where the shape's side is clear of its
                    // corners, the same line the pills are cut at: no sliver of a pill shows
                    // between the fade and the border, and the border stays whole.
                    let (left, right) = (inside.0 - outline.left, outline.left + outline.width - inside.1);
                    // Only as tall as the pills: higher up a corner curves in further.
                    let side = div()
                        .absolute()
                        .top(px(pad + PILL_GAP / 2.0))
                        .bottom(px(pad + PILL_GAP / 2.0))
                        .w(px((look.cell_height() * ROW_FADE).min(room - left).max(0.0)))
                        .bg(fade);
                    if angle < 180.0 { side.left(px(left)) } else { side.right(px(right)) }
                }))
                .children(wheel_catcher(cx, Wheel::Deck))
                .into_any_element(),
        )
    }

    /// Lays the deck's rows out: the chosen pill's row slides as `deck_row::lay` says, the
    /// others start at their first pill.
    fn slide_rows(&self, rows: Vec<Vec<usize>>, width: &impl Fn(usize) -> f32, room: f32) -> Vec<DeckLine> {
        let mut view = self.deck_spots.deck_view.get();
        let mut slid = 0.0;
        let tab_was = self.deck_spots.deck_tab_x.get();
        let mut tab_now = None;
        let rows: Vec<DeckLine> = rows
            .into_iter()
            .map(|row| {
                let Some(at) = row.iter().position(|&i| self.is_chosen(i)) else {
                    return (row, 0.0, None);
                };
                let widths: Vec<f32> = row.iter().map(|&i| width(i)).collect();
                let Some(laid) = oryx_win::deck_row::lay(&widths, at, view, tab_was, room, ROW_PEEK) else {
                    return (row, 0.0, None);
                };
                view = laid.view;
                slid = laid.slid;
                tab_now = Some(laid.x);
                let (laid, cut, chosen) = (laid.pills.iter().map(|&k| row[k]).collect(), laid.cut, laid.chosen);
                (laid, cut, chosen)
            })
            .collect();
        self.deck_spots.deck_view.set(view);
        self.deck_spots.deck_slid.set(slid);
        self.deck_spots.deck_tab_x.set(tab_now);
        rows
    }

    /// One pill on the deck: faded by how far it is from the tab, cut where a corner curves in,
    /// and noting where the chosen and pinned pills are.
    fn deck_pill(
        &self,
        spot: &PillSpot,
        tab_x: Option<f32>,
        inside: (f32, f32),
        theme: &gpui_component::Theme,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let look = self.deck_look;
        let outline = self.outline;
        // None for the Oryx pill.
        let item = self.deck.items.get(spot.index);
        let centre = spot.centre;
        let half = spot.width / 2.0 - PILL_GAP / 2.0;
        let top = centre.1 - look.cell_height() / 2.0 + PILL_GAP / 2.0;
        if spot.chosen {
            self.deck_spots.tab_at.set(Some((centre.0 - half, centre.0 + half, top)));
        } else if item.is_some_and(|item| self.pinning.pins.contains_key(&item.id)) {
            self.pinning.pin_spots.borrow_mut().push((centre.0 - half, centre.0 + half, top));
        }
        let near_tab = tab_x.map_or(1.0, |tab_x| {
            // Pills away from the tab: counted along its row, else by how far off.
            let away = match spot.away {
                Some(away) => (away.max(1) - 1) as f32,
                None => ((centre.0 - tab_x).abs() / look.cell_height()).round().max(1.0) - 1.0,
            };
            (1.0 - PILL_FADE_STEP * away).max(PILL_FADE_LEAST)
        });
        let shown = if spot.chosen { 1.0 } else { near_tab };
        // Cut well inside where the end fades start: a fade's first screen pixels are
        // only partly covered, and so is a pill's last one at its cut, and where the
        // two met a pill showed through as a thin line.
        let cut = (inside.0 + FADE_CLEAR, inside.1 - FADE_CLEAR);
        let clear =
            spot.chosen || (outline.left + centre.0 - half >= cut.0 && outline.left + centre.0 + half <= cut.1);
        let (index, copy_x) = (spot.index, spot.copy_x);
        let cell = self
            .pill_face(item, spot, shown, theme, cx)
            .when(shown > 0.05, |cell| Self::pill_clicks(cell, index, copy_x, cx));
        if clear {
            cell.into_any_element()
        } else {
            super::shape::between(cut.0, cut.1, cell).into_any_element()
        }
    }

    /// A pill: the icon, its label to the right; the chosen one is the tab's top, filled by the
    /// tab.
    fn pill_face(
        &self,
        item: Option<&DeckItem>,
        spot: &PillSpot,
        shown: f32,
        theme: &gpui_component::Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let look = self.deck_look;
        let labels = look.labels;
        let pill = super::shape::fill(
            [look.pill_round(); 4],
            look.smoothing,
            if spot.chosen { gpui::transparent_black() } else { theme.secondary },
        );
        div()
            .id(("deck", spot.index))
            .opacity(shown)
            .relative()
            .w(px(spot.width))
            .h(px(look.cell_height()))
            .flex_none()
            .p(px(PILL_GAP / 2.0))
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(look.room))
                    .px(px(look.room - PILL_GAP / 2.0))
                    .child(pill)
                    .child(match item {
                        Some(item) => self.item_icon(item, look.tile, look.tile_round(), cx),
                        None => search_icon(look.tile),
                    })
                    .when(labels, |this| {
                        let label = item.map_or(SEARCH_LABEL.to_string(), |item| item.label.clone());
                        this.child(div().flex_1().min_w_0().text_sm().truncate().child(label))
                    }),
            )
            .when(!labels, |cell| {
                let label = SharedString::from(item.map_or(SEARCH_LABEL.to_string(), |item| item.label.clone()));
                cell.tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(label.clone()).build(window, cx))
            })
    }

    /// A pill's clicks: left picks it, right pins the chosen one or edits another.
    fn pill_clicks(
        cell: gpui::Stateful<gpui::Div>,
        index: usize,
        copy_x: Option<f32>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        cell.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                // The tab goes to the copy clicked, not another round the loop.
                if copy_x.is_some() {
                    this.deck_spots.deck_tab_x.set(copy_x);
                }
                if index == this.search_index() {
                    this.click_search(window, cx);
                } else {
                    this.click_item(index, window, cx);
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, _, window, cx| {
                // On the chosen pill it pins it, as the chip's did; elsewhere it
                // edits the item.
                if index == this.search_index() {
                    // The Oryx pill isn't an item: nothing to pin or edit.
                } else if this.chip.as_ref() == Some(&this.deck.items[index].id) {
                    this.toggle_chip_pin(cx);
                } else {
                    this.edit_item(index, window, cx);
                }
            }),
        )
    }

    /// A wheel notch over the deck or the results, while the wheel steps through items
    /// (Settings → Look): the deck moves on an item as Tab does, scrolling its row when it gets
    /// to the row's end; the results move their selection as the arrow keys do.
    fn wheel(&mut self, over: Wheel, event: &gpui::ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (delta, per_step) = match event.delta {
            gpui::ScrollDelta::Lines(lines) => {
                let lines = if lines.y != 0.0 { lines.y } else { lines.x };
                (lines, reveal::wheel_lines())
            }
            gpui::ScrollDelta::Pixels(pixels) => {
                let pixels = if pixels.y != px(0.0) { pixels.y } else { pixels.x };
                (f32::from(pixels), 40.0)
            }
        };
        // Turning the wheel towards you is a move on.
        let steps = self.wheel_steps.take(-delta, per_step);
        if steps == 0 {
            return;
        }
        match over {
            Wheel::Deck => {
                for _ in 0..steps.unsigned_abs().min(20) {
                    self.cycle_target(steps > 0, window, cx);
                }
                self.scroll_to_chip();
            }
            Wheel::Results => self.move_selection(steps as isize, cx),
        }
        cx.notify();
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

impl Launcher {
    fn render_launcher(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let (deck, reply, glow) = self.prepare_frame(window, cx);
        let geo = self.frame_geometry(window, cx);
        let outline = self.outline;
        let well = self.input_well(&geo, cx);
        let (frame_goo, frame_glow) = self.frame_liquid(&well, glow, window, cx);
        let halos = self.pin_halos(glow, geo.smoothing, cx);
        if self.page.is_some() {
            // No light over the page: only the tab and the input glow.
            let none = oryx_win::glow::css(&[]);
            super::page::glow(none.clone(), none, geo.answer_radii.map(|r| (r - PAGE_INSET).max(0.0)));
        }
        let bevel = Store::get(cx).config.bevel_corners();
        let page = self.page_view(&geo, bevel);
        // The glow shines in from the frame's edge, drawn over both panels as one, so the
        // panels' own lights stay off.
        let panel_glow = glow.off();
        let card = match &self.card {
            Some(card) if self.reply.is_none() && self.card_height() > 0.0 => Some(self.render_card(card, cx)),
            _ => None,
        };
        let handles = self.handles(&geo, bevel, cx);
        let results_wheel = wheel_catcher(cx, Wheel::Results);
        let rows = self.result_rows(window, cx);
        let (answer_after_text, answer_beside) = self.typed_answer(window, cx);
        let input_row = self.input_row_element(&geo, answer_beside);
        let panel = self.panel_element(&geo, &well, deck, halos, input_row, cx);
        let panel = self.panel_bottom(panel, rows, results_wheel, cx);
        let theme = cx.theme();
        let root = self.with_actions(div(), cx)
            .children(answer_after_text)
            .child(handles.move_handle)
            .relative()
            .w_full()
            .when_some(self.hold.frame, |this, frame| this.mt(px(self.hold.frame_top - frame)).h(px(self.desired_height())))
            .when(self.hold.frame.is_none(), |this| this.h_full())
            .flex()
            .flex_col()
            .pt(px(reveal::MARGIN_TOP + geo.lag))
            .pb(px(reveal::MARGIN_BOTTOM))
            .px(px(reveal::margin()))
            .text_color(theme.foreground)
            .child(panel_with_glow(
                panel,
                panel_glow,
                geo.light_radii,
                self.edge_shade(&geo, outline.panel_cut(), cx),
                measure(self.laid_out.clone(), 0),
            ));
        let answer = page.or(card).or(reply).map(|answer| {
            // The launcher draws over the page view's window, so its panel stays see-through.
            let background = if self.page.is_some() { gpui::transparent_black() } else { cx.theme().background };
            // Over a page the page draws the light itself; drawn here too, it showed as a
            // second ring around the page's edge.
            answer_panel(
                answer,
                glow.off(),
                background,
                cx.theme().border,
                answer_handle(handles.bottom_plate, cx),
                (geo.shape_radii, geo.answer_radii),
                geo.smoothing,
                outline.popup_cut(),
                self.edge_shade(&geo, outline.popup_cut(), cx),
                measure(self.laid_out.clone(), 4),
            )
        });
        root.children(answer)
            .child(frame_goo)
            .child(frame_glow)
            .children(self.engine_debug_line(cx))
            .children(handles.open_button)
            .children(handles.esc_button)
            // Over the panels, which would otherwise take the clicks on the grips' inner halves.
            .children(handles.sides)
            .children(handles.split)
            .children(handles.corners)
            .into_any_element()
    }

    /// Takes in the settings for this frame and steps the glow: the deck, the reply and the
    /// glow as they'll be drawn.
    fn prepare_frame(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<gpui::AnyElement>, Option<gpui::AnyElement>, GlowFrame) {
        // Gaps changed in Settings show at once.
        reveal::set_gaps(&Store::get(cx).config);
        self.deck_look = DeckLook::from(&Store::get(cx).config);
        self.follow_prompt(window, cx);
        self.outline = self.measure_outline(window, cx);
        let rows = self.deck_rows().len();
        self.deck_scrolls.resize_with(rows, ScrollHandle::new);
        let widths = self.pill_widths(window, cx);
        let deck = self.render_deck(&widths, cx);
        let reply = self.reply.as_ref().map(|reply| self.render_reply(reply, cx));
        let glow = self.glow();
        let physics = self.governed(Store::get(cx).config.goo_physics());
        self.goo.set_physics(physics);
        self.tick_glow(glow, window);
        let style = Store::get(cx).config.glow_style();
        let tint = self.chip_tint(cx);
        let glow = GlowFrame {
            now: glow,
            was: self.glow.glow_was,
            changed: self.glow.glow_changed,
            since: self.glow.glow_since,
            style,
            tint,
            on_light: !cx.theme().mode.is_dark(),
        };
        (deck, reply, glow)
    }

    /// The shape's corners and where the input's frame goes, for this frame.
    fn frame_geometry(&self, window: &Window, cx: &App) -> FrameGeometry {
        // The glow lights the bottom panel from inside: the answer's when one shows. Over a web
        // page, which GPUI can't draw on, the page draws the same light itself.
        // The popup is one shape with the panel, so they always meet square.
        let popup_joins = self.reply.is_some() || self.page.is_some() || self.card_height() > 0.0;
        let r = self.corner_radius(cx);
        let smoothing = Store::get(cx).config.panel_smoothing();
        // A narrow popup asks sites for their phone pages, if set to.
        let (width, below) = (
            f32::from(window.viewport_size().width) - reveal::margin() * 2.0,
            Store::get(cx).config.mobile_below() as f32,
        );
        super::page::set_width(width, below);
        // The side buttons follow the panel's curve, so its corners stay round beside them.
        let panel_radii = [r, r, if popup_joins { 0.0 } else { r }, if popup_joins { 0.0 } else { r }];
        let outline = self.outline;
        let popup_shows = outline.popup > 0.0;
        // With a popup, the panel and the popup are cut from one shape, rounded all round; the
        // radii below are only how their light and the page's glow follow it.
        let shape_radii = if popup_shows { [r; 4] } else { panel_radii };
        // The whole shape from the panel's top left: light and shadow drawn in the panel end
        // at it.
        let shape_polygon = {
            let (start, segments) =
                oryx_win::shape::outline_corners(outline.width, outline.height(), shape_radii, smoothing);
            oryx_win::shape::points(start, &segments, 24)
        };
        let round = outline.round();
        let lag = self.prompt_fit.input_lag;
        let split_room = self.split > 0.0;
        let light_radii = if popup_shows { [round, round, 0.0, 0.0] } else { panel_radii.map(|x| x.min(round)) };
        // The chosen tab and the input under it: one frame set in from the panel's edges, every
        // corner alike, lit from within along its whole edge; under it, the panel in the
        // frame's colour for the results.
        let body_top = 1.0 + self.deck_height();
        let input_bottom = body_top + self.input_row() - lag;
        // Under a deck, the frame starts as far below its pills as they are from each other
        // and from the panel's edge.
        let well_top = if self.deck_height() > 0.0 {
            body_top + PILL_GAP / 2.0 - self.deck_look.pad
        } else {
            body_top + INPUT_WELL_INSET
        };
        // The frame's bottom is as far in from the panel's bottom as its sides are from the
        // panel's sides, so its bottom corners nest in the panel's: the input row runs a DIP
        // past the panel's bottom, the panel's top border being counted in `body_top`.
        let well_bottom = input_bottom - if split_room { SPLIT_ROOM } else { INPUT_WELL_INSET + 1.0 };
        // The text stays in the frame's middle, on whole DIPs.
        let input_lift = ((body_top + INPUT_WELL_INSET - well_top + if split_room { 0.0 } else { 1.0 }) / 2.0)
            .floor()
            .clamp(0.0, INPUT_PAD);
        FrameGeometry {
            smoothing,
            shape_radii,
            answer_radii: [0.0, 0.0, round, round],
            light_radii,
            shape_polygon,
            popup_shows,
            lag,
            split_room,
            row_pad: self.row_pad(shape_radii, smoothing),
            body_top,
            input_bottom,
            well: (well_top, well_bottom),
            input_lift,
        }
    }

    /// Room at the input row's ends: enough that the chip and the text clear the curve beside
    /// the line they sit on, however round the corners are.
    fn row_pad(&self, shape_radii: [f32; 4], smoothing: f32) -> (f32, f32) {
        let outline = self.outline;
        let (w, h) = (outline.width, outline.height());
        let (start, segments) = oryx_win::shape::outline_corners(w, h, shape_radii, smoothing);
        let polygon = oryx_win::shape::points(start, &segments, 24);
        let from = self.side_button_top() - outline.top;
        (0..=8).fold((ROW_END_PAD, ROW_END_PAD), |(left, right), i| {
            let y = from + INPUT_HEIGHT * i as f32 / 8.0;
            match oryx_win::shape::span_at(&polygon, y) {
                Some((a, b)) => (left.max(a + ROW_CLEAR), right.max(w - b + ROW_CLEAR)),
                None => (left, right),
            }
        })
    }

    /// The shadow along the shape's edges, and its border drawn again over what's in the panel,
    /// so pills going on past the edge go under it.
    fn edge_shade(&self, geo: &FrameGeometry, cut: super::shape::Cut, cx: &App) -> gpui::AnyElement {
        let config = &Store::get(cx).config;
        let (strength, depth) = (config.edge_shadow(), config.edge_shadow_depth());
        let border = cx.theme().border;
        let (shape_radii, smoothing) = (geo.shape_radii, geo.smoothing);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(super::shape::shade(shape_radii, smoothing, cut, strength, depth, gpui::black()))
            .child(super::shape::part(shape_radii, smoothing, gpui::transparent_black(), border, cut))
            .into_any_element()
    }

    /// The input's frame with the chosen pill's tab rising from it, the tab stepped along its
    /// spring as swipely's goo dot is: see `oryx_win::spring`.
    fn input_well(&mut self, geo: &FrameGeometry, cx: &App) -> Vec<(f32, f32)> {
        let outline = self.outline;
        let (well_top, well_bottom) = geo.well;
        // The tab is the chosen pill's own shape at its top, round as the pill.
        let round = self.deck_look.pill_round();
        // The frame's other corners nest in the panel's the same way, never rounder than
        // the tab.
        let radius = (self.corner_radius(cx) - INPUT_WELL_INSET).clamp(2.0, round);
        // Where the tab meets the frame it bends round the pill beside it, the same gap
        // from it all the way: one centre with that pill's end.
        let fillet = round + PILL_GAP;
        let liquid = Store::get(cx).config.goo_physics();
        let body = liquid.body;
        let pill = self.deck_spots.tab_at.get();
        let top = pill.map(|(_, _, top)| top);
        self.liquid.tab_spring.aim(
            pill.map(|(left, right, _)| (left, right)),
            self.liquid.goo_switch.is_some(),
            top == self.tab_top,
            self.deck_spots.deck_slid.get(),
        );
        self.tab_top = top;
        let now = std::time::Instant::now();
        let dt = (now - std::mem::replace(&mut self.liquid.tab_spring_at, now)).as_secs_f32();
        // The liquid inside pushes the tab back as it sloshes.
        let pill_height = self.deck_look.cell_height() - PILL_GAP;
        let (along, flat) = self.liquid.goo_shown.push;
        self.liquid.tab_spring.liquid(along, flat, dt, &body, pill_height, liquid.viscosity, liquid.compress);
        self.liquid.tab_spring.step(dt, &body, liquid.viscosity, liquid.compress);
        let tab = pill.and_then(|(left, right, top)| {
            // A tab clear of the frame's corner stays clear of it, so its curve into the
            // frame never flips to a flush side and back as it lands.
            let clear = radius.min((well_bottom - well_top) / 2.0).max(0.0) + fillet;
            let (low, high) = (INPUT_WELL_INSET, outline.width - INPUT_WELL_INSET);
            let bounds = (
                if left - low >= clear { low + clear } else { low },
                if high - right >= clear { high - clear } else { high },
            );
            let height = self.deck_look.cell_height() - PILL_GAP;
            let (left, right) = self.liquid.tab_spring.drawn(&body, height, round * 2.0, bounds)?;
            Some((left, right, top))
        });
        oryx_win::shape::inset_tab_frame(
            outline.width,
            (well_top, well_bottom),
            tab,
            (radius, fillet),
            round,
            INPUT_WELL_INSET,
        )
    }

    /// The chosen tab and the input under it are one frame, lit from within along its whole
    /// edge; the popup and the tab's outside get none. The frame is filled with goo, as
    /// swipely's goo dot: see `oryx_win::goo`.
    fn frame_liquid(
        &mut self,
        well: &[(f32, f32)],
        glow: GlowFrame,
        window: &Window,
        cx: &App,
    ) -> (gpui::AnyElement, gpui::AnyElement) {
        let outline = self.outline;
        let shift = (outline.left, outline.top - self.root_y());
        let placed: Vec<_> = well.iter().map(|&(x, y)| (x + shift.0, y + shift.1)).collect();
        let (l, t, r, b) = well.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |(l, t, r, b), &(x, y)| {
            (l.min(x), t.min(y), r.max(x), b.max(y))
        });
        if r > l && b > t {
            let shape: Vec<(f32, f32)> = well.iter().map(|&(x, y)| (x - l, y - t)).collect();
            // Placed on screen, so moving the frame (dragging the panel or the window)
            // sloshes the liquid, and growing it gives the liquid room without stretching
            // it. Its thickness is the frame's at one line.
            let origin = window.bounds().origin;
            let at = (f32::from(origin.x) + outline.left + l, f32::from(origin.y) + outline.top + t);
            let one_line = (b - t) - (self.input_row() - INPUT_HEIGHT);
            self.goo.fit(&shape, at, (one_line / 2.0).max(4.0));
            // What lies on the liquid: the water under it runs shallow (Shallows).
            let marks = self.shallow_marks((outline.left + l, outline.top + t), (l, t), window, cx);
            self.goo.marks(marks);
            self.feel_typing((l, t, r, b), cx);
            self.feel_switch((l, t, r, b), cx);
        }
        (
            super::shape::polygon_goo(placed.clone(), self.liquid.goo_shown.clone()),
            super::shape::polygon_glow(
                placed,
                None,
                glow.light_layers(),
                (glow.style.flicker, self.liquid.goo_shown.clone()),
            ),
        )
    }

    /// The liquid feels what was typed, at the caret: the input's caret is in the window's DIPs.
    fn feel_typing(&mut self, (l, t, r, b): (f32, f32, f32, f32), cx: &App) {
        if self.liquid.goo_typed.is_empty() {
            return;
        }
        let outline = self.outline;
        let caret = self.input.read(cx).cursor_layout().map(|(caret, _)| {
            let middle = caret.center();
            (f32::from(middle.x) - outline.left - l, f32::from(middle.y) - outline.top - t)
        });
        let at = caret.unwrap_or(((r - l) / 2.0, (b - t) * 0.7));
        for added in std::mem::take(&mut self.liquid.goo_typed) {
            self.goo.typed(at, added);
        }
    }

    /// The liquid feels a switch to another tab, and it clicks on the pill's own note of the tune.
    fn feel_switch(&mut self, (l, t, r, b): (f32, f32, f32, f32), cx: &App) {
        let Some(forward) = self.liquid.goo_switch.take() else { return };
        let pill = self.deck_look.cell_height() - PILL_GAP;
        let at = self
            .deck_spots
            .tab_at
            .get()
            .map_or(((l + r) / 2.0, (t + b) / 2.0), |(left, right, top)| ((left + right) / 2.0, top + pill / 2.0));
        let tint = self.chip_tint(cx);
        self.goo.switch(forward, (at.0 - l, at.1 - t), tint);
        let count = self.deck.items.len();
        let index =
            self.chip.as_ref().and_then(|id| self.deck.items.iter().position(|item| &item.id == id)).unwrap_or(0);
        let liquid = Store::get(cx).config.goo_physics();
        let physics = liquid.body.physics(liquid.viscosity, liquid.compress);
        let now = self.liquid.sound_epoch.elapsed().as_millis() as i64;
        self.sound.switch(index, count, 1.0, None, physics, now);
    }

    /// Neon light from behind pinned pills, where something is kept going: rainbow inside each,
    /// as the tab's own glow is, as it keeps its page. It moves with the glow while that's on,
    /// else stands still.
    fn pin_halos(&self, glow: GlowFrame, smoothing: f32, cx: &App) -> gpui::Div {
        let config = &Store::get(cx).config;
        let style = config.glow_style();
        let secs = if glow.now == Glow::Off { 0.0 } else { glow_secs(glow.since) };
        let height = self.deck_look.cell_height() - PILL_GAP;
        let round = self.deck_look.pill_round();
        let pill = |(left, right, top): (f32, f32, f32)| {
            let (start, segments) = oryx_win::shape::outline(right - left, height, round, smoothing);
            oryx_win::shape::points(start, &segments, 12).into_iter().map(|(x, y)| (x + left, y + top)).collect()
        };
        let spots = self.pinning.pin_spots.borrow().clone();
        div().absolute().inset_0().children(spots.into_iter().map(|spot| {
            let layers = oryx_win::glow::layers(oryx_win::glow::Light::Writing, secs, PIN_HALO, style);
            super::shape::polygon_glow(pill(spot), None, layers, (0.0, Default::default()))
        }))
    }

    /// The page view's window goes exactly where GPUI lays out the answer panel's inside, with
    /// holes for the bottom corners' handles. The wheel comes to the launcher, which keeps the
    /// keyboard; it goes on to the page.
    fn page_view(&self, geo: &FrameGeometry, bevel: bool) -> Option<gpui::AnyElement> {
        self.page.as_ref()?;
        let outline = self.outline;
        let (shape_radii, smoothing) = (geo.shape_radii, geo.smoothing);
        let bottom_bars = bottom_bars(outline, shape_radii, smoothing, bevel);
        let canvas = gpui::canvas(
            move |bounds, window, _| {
                let scale = window.scale_factor();
                let inset = PAGE_INSET;
                super::page::place(super::page::Bounds {
                    x: f32::from(bounds.origin.x) * scale,
                    y: f32::from(bounds.origin.y) * scale,
                    width: f32::from(bounds.size.width) * scale,
                    height: f32::from(bounds.size.height) * scale,
                    radii: shape_radii.map(|r| (r - inset).max(0.0) * scale),
                    smoothing,
                    shape_top: (outline.panel + outline.gap - inset) * scale,
                    shape_height: (outline.height() - inset * 2.0) * scale,
                    holes: bottom_bars.map(|bar| {
                        let (x, y) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                        let Some([a, b, c]) = bar else { return [0.0; 7] };
                        let to = |p: (f32, f32)| ((p.0 - x) * scale, (p.1 - y) * scale);
                        let (a, b, c) = (to(a), to(b), to(c));
                        [a.0, a.1, b.0, b.1, c.0, c.1, CORNER_MARK_WIDTH / 2.0 * scale]
                    }),
                });
            },
            |_, _, _, _| {},
        )
        .size_full()
        .into_any_element();
        Some(
            div()
                .size_full()
                .on_scroll(|event, window, _| {
                    let delta = event.delta.pixel_delta(px(40.0));
                    super::page::scroll(
                        (f32::from(event.position.x), f32::from(event.position.y)),
                        (-f32::from(delta.x), -f32::from(delta.y)),
                        window.scale_factor(),
                    );
                })
                .child(canvas)
                .into_any_element(),
        )
    }

    /// The handles around the launcher: moving it, the split, the side buttons, its sides and
    /// its corners (which also cut the window to the shape).
    fn handles(&mut self, geo: &FrameGeometry, bevel: bool, cx: &mut Context<Self>) -> Handles {
        let outline = self.outline;
        // Made first: it takes the context, which the theme borrows from here on.
        let (border, muted) = (cx.theme().border, cx.theme().muted_foreground);
        let plate = |cx: &App, radii: [f32; 4]| {
            let config = &Store::get(cx).config;
            config.handle_plates().then(|| Plate {
                radii: radii.map(|r| r.min(config.side_button_radius())),
                smoothing: config.corner_smoothing(),
                fill: cx.theme().background,
                border: cx.theme().border,
            })
        };
        let top_plate = plate(cx, [f32::MAX, f32::MAX, 0.0, 0.0]);
        let bottom_plate = plate(cx, [0.0, 0.0, f32::MAX, f32::MAX]);
        let move_handle = move_handle(border, muted, top_plate, geo.lag, cx);
        let split = (geo.split_room && outline.popup > 0.0).then(|| {
            let middle =
                (outline.left + outline.width / 2.0, outline.top + outline.panel - SPLIT_ROOM / 2.0 - self.root_y());
            split_handle(middle, border, muted, cx)
        });
        // The side buttons may sit in the panel's box beside a round corner: the window keeps
        // their shapes when it's cut to the panels', and they're drawn over the panel.
        let (open_button, open_shape) = self.open_button(cx).unzip();
        let (esc_button, esc_shape) = self.esc_button(cx).unzip();
        let keep: Vec<Vec<(f32, f32)>> = open_shape.into_iter().chain(esc_shape).collect();
        // Along the panel and the popup under it both, so either side widens the whole shape.
        let (side_top, side_height) = (outline.top - self.root_y(), outline.height());
        let sides = [side_handle(-1.0, side_top, side_height, cx), side_handle(1.0, side_top, side_height, cx)];
        let corners = self.corner_handles(geo, bevel, &keep, cx);
        Handles { move_handle, bottom_plate, split, open_button, esc_button, sides, corners }
    }

    /// Each round corner is dragged by the bar drawn along its curve, and only there; a square
    /// corner has a grip on its point. The window is cut to the panels' shape here too.
    fn corner_handles(
        &mut self,
        geo: &FrameGeometry,
        bevel: bool,
        keep: &[Vec<(f32, f32)>],
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let outline = self.outline;
        let (w, h) = (outline.width, outline.height());
        let (start, segments) = oryx_win::shape::outline_corners(w, h, geo.shape_radii, geo.smoothing);
        let polygon = oryx_win::shape::points(start, &segments, 24);
        // Only corners rounded by hand have handles.
        let bars = if bevel {
            oryx_win::shape::corner_marks(&polygon, w, h, CORNER_MARK_INSET, CORNER_MARK_LENGTH)
        } else {
            Default::default()
        };
        let along = if bevel { corner_grips(&bars, (w, h)) } else { Vec::new() };
        self.clip_to_shape(&polygon, geo.popup_shows, keep.to_vec(), cx);
        // A bar along the middle of each curve, as the other handles have: lit while the
        // cursor is on that corner's grips, or a corner is being dragged.
        let (dim, lit) = (cx.theme().border, cx.theme().muted_foreground);
        let (top, left) = (outline.top, outline.left);
        let shift = top - self.root_y();
        let marks = bars
            .into_iter()
            .enumerate()
            .filter(|(_, mark)| mark.len() >= 2)
            .map(|(corner, mark)| {
                let on = self.drags.rounding.is_some() || self.drags.corner_hover.iter().any(|&(_, c)| c == corner);
                (mark.into_iter().map(|(x, y)| (x + left, y + shift)).collect(), if on { lit } else { dim })
            })
            .collect::<Vec<_>>();
        std::iter::once(super::shape::lines(marks, CORNER_MARK_WIDTH))
            .chain(along.into_iter().enumerate().map(|(n, (at, corner))| {
                let inward = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)][corner];
                corner_handle(inward, (at.0 + left, at.1 + shift), (n, corner), cx)
            }))
            .collect::<Vec<_>>()
    }

    /// The window is cut to the panels' shape, so what's in them ends at the curve; the grips
    /// and the side buttons' shapes in `keep` stay whole.
    fn clip_to_shape(
        &mut self,
        polygon: &[(f32, f32)],
        popup_shows: bool,
        keep: Vec<Vec<(f32, f32)>>,
        cx: &mut Context<Self>,
    ) {
        let outline = self.outline;
        let (top, left, w, h) = (outline.top, outline.left, outline.width, outline.height());
        let placed: Vec<(f32, f32)> = polygon.iter().map(|&(x, y)| (x + left, y + top)).collect();
        let mut parts = vec![reveal::Clipped {
            left,
            top,
            width: w,
            height: outline.panel,
            outline: oryx_win::shape::band(&placed, top, top + outline.panel),
        }];
        if popup_shows {
            let from = top + outline.panel + outline.gap;
            parts.push(reveal::Clipped {
                left,
                top: from,
                width: w,
                height: outline.popup,
                outline: oryx_win::shape::band(&placed, from, top + h),
            });
        }
        let hwnd = self.hwnd;
        let span = self.clip_span(cx);
        let timers = cx.background_executor().clone();
        cx.foreground_executor()
            .spawn(async move {
                if reveal::clip(HWND(hwnd as _), &parts, &keep, span) {
                    timers.timer(reveal::CLIP_SETTLE + Duration::from_millis(10)).await;
                    reveal::tighten(HWND(hwnd as _));
                }
            })
            .detach();
    }

    /// The results' rows. A row beside a round corner is cut along the curve, in slices (see
    /// `shape::slice`): which rows, by where the list was last laid out; every row until it
    /// has been.
    fn result_rows(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let list = self.scroll.bounds();
        let list_top = f32::from(list.top() + self.scroll.offset().y) - self.outline.top + LIST_PADDING;
        let row_slices: Vec<bool> = (0..self.rows.len())
            .map(|row| {
                if list.size.height <= px(0.0) {
                    return true;
                }
                let top = list_top + row as f32 * ROW_HEIGHT;
                let (left, right) = self.curve_inset(top - 4.0, top + ROW_HEIGHT + 4.0, cx);
                left > LIST_PADDING || right > LIST_PADDING
            })
            .collect();
        if !self.rows.is_empty() {
            // The list is laid out after this: where it lands differently, as when it first
            // shows, the rows are drawn again by where it is.
            let (scroll, used) = (self.scroll.clone(), (list.top(), list.size.height));
            let launcher = cx.entity().downgrade();
            window.on_next_frame(move |_, cx| {
                let now = scroll.bounds();
                if (now.top(), now.size.height) != used {
                    _ = launcher.update(cx, |_, cx| cx.notify());
                }
            });
        }
        // The panel's shape in the window, for the slices.
        let row_shape = {
            let outline = self.outline;
            let smoothing = Store::get(cx).config.panel_smoothing();
            let (start, segments) =
                oryx_win::shape::outline_corners(outline.width, outline.height(), self.shape_radii(cx), smoothing);
            std::rc::Rc::new(
                oryx_win::shape::points(start, &segments, 24)
                    .into_iter()
                    .map(|(x, y)| (x + outline.left, y + outline.top))
                    .collect::<Vec<_>>(),
            )
        };
        let slices = (ROW_HEIGHT * window.scale_factor()).ceil() as usize;
        let look = RowLook {
            highlighted: self.highlighted(cx),
            pins: Store::get(cx).config.pins(),
            query: self.query(cx),
            // A match's background nests in the panel's corner: one centre, as far in as the
            // list's padding and the border put it.
            round: (self.corner_radius(cx) - LIST_PADDING - 1.0).clamp(4.0, ROW_HEIGHT / 2.0),
        };
        (0..self.rows.len())
            .map(|row| {
                let shown = || self.row_face(row, &look, cx);
                let line = div().id(row).h(px(ROW_HEIGHT)).flex_none().relative();
                let line = if row_slices[row] {
                    line.children((0..slices).map(|slice| {
                        super::shape::slice(row_shape.clone(), 1.0, slice, slices, shown().absolute().top_0().left_0())
                    }))
                } else {
                    line.child(shown())
                };
                line.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| this.open_row(row, window, cx)),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, window, cx| this.toggle_pin_row(row, window, cx)),
                )
                .into_any_element()
            })
            .collect()
    }

    /// One result: its icon or sign, its name, and whether it was found by meaning or is pinned.
    fn row_face(&self, row: usize, look: &RowLook, cx: &App) -> gpui::Div {
        let theme = cx.theme();
        let kind = self.rows[row];
        let on = look.highlighted == Some(row);
        let (image, sign, label, pinned) = match kind {
            Row::Entry(index) | Row::Meaning(index) => {
                let entry = self.catalog.entry(index).expect("rows point into the catalog");
                let image = self.icons.get(&entry.id).cloned();
                let sign = if entry.id.starts_with("shortcut:") {
                    "⚡".to_string()
                } else if self.catalog.is_setting(index) {
                    "⚙".to_string()
                } else {
                    entry.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()
                };
                (image, sign, entry.name.clone(), look.pins.contains(&entry.id))
            }
            Row::SearchSettings => (None, "⚙".to_string(), format!("Search Settings for \"{}\"", look.query), false),
            Row::Suggestion(i) => (None, "🔍".to_string(), self.suggestions[i].clone(), false),
        };
        let icon = match image {
            Some(image) => img(image).size(px(ICON)).flex_none().into_any_element(),
            None => div()
                .size(px(ICON))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.0))
                .bg(theme.border)
                .child(sign)
                .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .rounded(px(look.round))
            .when(on, |row| row.bg(theme.accent).text_color(theme.accent_foreground))
            .child(icon)
            .child(div().flex_1().truncate().child(label))
            .when(matches!(kind, Row::Meaning(_)), |row| row.child(div().text_xs().opacity(0.6).child("by meaning")))
            .when(pinned, |row| row.child(div().text_xs().opacity(0.7).child("📌")))
    }

    /// The math answer: right after the typed text, where the last frame laid its end out, or
    /// at the input's right edge when the text runs too long for it to fit. Returns it after the
    /// text, else beside the input.
    fn typed_answer(
        &self,
        window: &mut Window,
        cx: &App,
    ) -> (Option<gpui::AnyElement>, Option<gpui::AnyElement>) {
        let Some(answer) = &self.answer else {
            self.answer_at.set(None);
            return (None, None);
        };
        let theme = cx.theme();
        let label = format!(" = {answer}");
        let state = self.input.read(cx);
        let end = state.value().len();
        let room = px(label.chars().count() as f32 * 11.0 + 24.0);
        match state.range_to_bounds(&(end..end)) {
            Some(at) if at.right() + room < state.input_bounds().right() => {
                let after = deferred(
                    anchored().position(point(at.right(), at.top())).child(
                        div().h(at.size.height).flex().items_center().text_color(theme.muted_foreground).child(label),
                    ),
                )
                .into_any_element();
                if self.answer_at.replace(Some(at.right())) != Some(at.right()) {
                    // The text's end moved since the last frame: draw again where it is now.
                    window.refresh();
                }
                (Some(after), None)
            }
            _ => (
                None,
                Some(div().flex_none().text_lg().text_color(theme.muted_foreground).child(label).into_any_element()),
            ),
        }
    }

    /// The launcher's keys: Esc, the deck's shortcuts and Tab, moving through the results,
    /// pinning, and Settings; a click takes the keyboard back from the page.
    fn with_actions(&self, root: gpui::Div, cx: &Context<Self>) -> gpui::Div {
        root.key_context(CONTEXT)
            .on_action(cx.listener(Self::dismiss))
            .on_action(cx.listener(Self::toggle_deck))
            .on_action(cx.listener(Self::backspace_chip))
            .on_action(cx.listener(|this, _: &NextTarget, window, cx| this.cycle_target(true, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousTarget, window, cx| this.cycle_target(false, window, cx)))
            .on_action(cx.listener(|this, _: &Deck1, window, cx| this.click_nth(0, window, cx)))
            .on_action(cx.listener(|this, _: &Deck2, window, cx| this.click_nth(1, window, cx)))
            .on_action(cx.listener(|this, _: &Deck3, window, cx| this.click_nth(2, window, cx)))
            .on_action(cx.listener(|this, _: &Deck4, window, cx| this.click_nth(3, window, cx)))
            .on_action(cx.listener(|this, _: &Deck5, window, cx| this.click_nth(4, window, cx)))
            .on_action(cx.listener(|this, _: &Deck6, window, cx| this.click_nth(5, window, cx)))
            .on_action(cx.listener(|this, _: &Deck7, window, cx| this.click_nth(6, window, cx)))
            .on_action(cx.listener(|this, _: &Deck8, window, cx| this.click_nth(7, window, cx)))
            .on_action(cx.listener(|this, _: &Deck9, window, cx| this.click_nth(8, window, cx)))
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_previous))
            .on_action(cx.listener(Self::toggle_pin))
            .on_action(cx.listener(Self::open_settings))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    // A click in the launcher takes the keyboard back from the page.
                    if this.page.is_some() {
                        super::page::focus_launcher();
                        this.input.update(cx, |input, cx| input.focus(window, cx));
                    }
                }),
            )
    }

    /// The panel: the deck's strip, the input's frame with the tab, the deck, the pinned pills'
    /// halos and the input row.
    fn panel_element(
        &self,
        geo: &FrameGeometry,
        well: &[(f32, f32)],
        deck: Option<gpui::AnyElement>,
        halos: gpui::Div,
        input_row: gpui::Div,
        cx: &App,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = cx.theme();
        let (lag, outline) = (geo.lag, self.outline);
        // The deck's shadow over the prompt's top, as deep as the edges' (Settings → Look).
        let input_shade = Store::get(cx).config.edge_shadow_depth().max(INPUT_SHADE);
        div()
            .id("panel")
            .flex_none()
            .h(px(self.panel_height().min(self.max_height - reveal::MARGIN_TOP - reveal::MARGIN_BOTTOM) - lag))
            .flex()
            .flex_col()
            .overflow_hidden()
            .relative()
            .p(px(1.0))
            .child(super::shape::part(geo.shape_radii, geo.smoothing, deck_strip(cx), theme.border, outline.panel_cut()))
            // Under the input, the results in the frame's colour.
            .child(super::shape::polygon_part(
                self.below_input(geo.shape_radii, geo.smoothing, geo.input_bottom),
                theme.background,
                theme.border,
            ))
            // The chosen item's tab with the input under it: one frame, set in from the
            // panel's edges, standing out of the deck's strip, the deck's shadow falling
            // into it from its top: deeper while a new line slides out from under the
            // deck or the prompt scrolls under it.
            .child(super::shape::polygon_part(well.to_vec(), theme.background, theme.border))
            .child(super::shape::polygon_well(
                well.to_vec(),
                gpui::transparent_black(),
                // From the input's top, under the deck: the tab rising above it stays clear.
                Some((if lag > 0.0 || self.prompt_fit.input_capped { 1.0 } else { 0.4 }, input_shade, geo.body_top)),
            ))
            // The deck sits above the input; results and the answer come right under it.
            .children(deck)
            .child(halos)
            // The chosen tab's shadow on the pills beside it.
            .when(self.deck_spots.tab_at.get().is_some(), |this| {
                let config = &Store::get(cx).config;
                this.child(super::shape::outer_shadow(
                    well.to_vec(),
                    geo.well.0,
                    config.edge_shadow().max(0.2),
                    config.edge_shadow_depth().min(TAB_SHADOW_MAX),
                    geo.shape_polygon.clone(),
                ))
            })
            .child(input_row)
    }

    /// The input row: the prompt, held to the bottom as a console's is, and the math answer
    /// beside it when it doesn't fit after the text.
    fn input_row_element(&self, geo: &FrameGeometry, answer_beside: Option<gpui::AnyElement>) -> gpui::Div {
        let input = Textarea::new(&self.input).appearance(false).large();
        let input_below = input_below(self.prompt_fit.input_one.get());
        let (lag, input_lift, row_pad) = (geo.lag, geo.input_lift, geo.row_pad);
        div()
            .relative()
            .min_h(px(INPUT_HEIGHT))
            .flex_none()
            .flex()
            // Held to the bottom, as a console's prompt is: the line being typed
            // stays put and the lines before it go up, under the deck.
            .items_end()
            .gap_2()
            .px_3()
            .pt(px(INPUT_PAD - input_lift))
            .pb(px(INPUT_PAD + input_lift))
            .pl(px(row_pad.0))
            .pr(px(row_pad.1))
            // Beside a popup, the split's bar has room of its own under the text.
            .when(geo.split_room, |row| row.pb(px(INPUT_PAD + input_lift + SPLIT_ROOM)))
            // Fixed to the lines it has room for, less what the deck still
            // covers while it slides up to a new line: the row's bottom, and
            // the line being typed on it, stay where they are, and a line there's
            // no room for goes up under the deck's shadow.
            .h(px(self.input_row() - lag))
            .overflow_hidden()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h(px(INPUT_HEIGHT - INPUT_PAD * 2.0))
                    .flex()
                    // One line sits in the row's middle; with more, the last
                    // keeps that place and the others stack above it.
                    .items_end()
                    .pb(px(input_below))
                    .child(div().relative().w_full().child(input).child(self.input_measure())),
            )
            .children(answer_beside.map(first_line))
    }

    /// The text box's height with one line, from how it's laid out with the lines it has.
    fn input_measure(&self) -> impl IntoElement {
        let (one, input) = (self.prompt_fit.input_one.clone(), self.input.clone());
        gpui::canvas(
            move |bounds, window, cx| {
                let input = input.read(cx);
                let Some(line) = input.line_height().map(f32::from) else { return };
                let rows = input.display_map().wrap_row_count().clamp(1, INPUT_LINES);
                let height = f32::from(bounds.size.height) - (rows - 1) as f32 * line;
                if (one.get() - height).abs() > 0.5 {
                    one.set(height);
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// The panel's bottom: the results, a `!cmd` hint, or a status line.
    fn panel_bottom(
        &self,
        panel: gpui::Stateful<gpui::Div>,
        rows: Vec<gpui::AnyElement>,
        results_wheel: Option<gpui::AnyElement>,
        cx: &App,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = cx.theme();
        panel
            .when(!self.rows.is_empty() && self.reply.is_none(), |this| {
                this.child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .id("results")
                                .border_t_1()
                                .border_color(theme.border)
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
                        .children(results_wheel),
                )
            })
            .when_some(self.hint.clone(), |this, hint| {
                this.child(
                    div()
                        .h(px(ROW_HEIGHT + LIST_PADDING * 2.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .px_4()
                        .border_t_1()
                        .border_color(theme.border)
                        .text_color(theme.muted_foreground)
                        .child(hint),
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

    /// A double click on the answer's handle: the answer fits its text again, and the launcher
    /// goes back to its place if dragging lifted or moved it.
    fn fit_answer_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.drags.resizing.take().is_some() {
            hold::stop();
        }
        self.answer_size = 0.0;
        Store::update_config(cx, |config| {
            config.set_number("answerHeight", 0);
            config.set_side_shift(0.0);
        });
        let lift = std::mem::take(&mut self.drags.lift);
        self.max_height -= lift;
        if let Some(spot) = self.spot() {
            self.put(spot.middle(), spot.top + lift, cx);
        } else {
            self.fit(window);
        }
        cx.notify();
    }

    /// Starts a drag of the answer's handle.
    fn start_answer_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spot) = self.spot() else { return };
        let drag = Drag {
            from: spot.cursor,
            height: self.answer_height() - HANDLE_HEIGHT,
            top: spot.top + self.drags.lift,
            max_height: self.max_height - self.drags.lift,
            lift_from: self.drags.lift,
            // Not where the cursor is, so the first look sets the line.
            last: f32::MIN,
            from_x: spot.cursor_x,
            left: spot.left,
            last_x: spot.cursor_x,
        };
        hold::start((self.drags.lift * spot.scale).round() as i32);
        self.drags.resizing = Some(drag);
        // Lifted already, it's lowered as it's dragged: held from the start.
        if self.drags.lift > 0.0 {
            self.open_frame(&spot, spot.top, true, cx);
        }
        self.drag_answer(drag, window, cx);
        self.follow_drag(window, cx);
    }
}

/// Room between the main panel and the answer panel under it, and the panels' corners, in DIPs.
pub const PANEL_RADIUS: f32 = 12.0;
/// The Oryx pill's icon, `size` DIPs square: Oryx's own, which is its own tile.
fn search_icon(size: f32) -> gpui::AnyElement {
    static IMAGE: std::sync::OnceLock<Arc<gpui::Image>> = std::sync::OnceLock::new();
    let image = IMAGE.get_or_init(|| Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, SEARCH_ICON.to_vec())));
    div().size(px(size)).flex_none().child(img(image.clone()).size(px(size))).into_any_element()
}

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

/// Draws the launcher again once `wait` has passed, so a fading glow ends on time.
fn redraw_after(wait: Duration, cx: &mut Context<Launcher>) {
    cx.spawn(async move |this, cx| {
        cx.background_executor().timer(wait).await;
        _ = this.update(cx, |_, cx| cx.notify());
    })
    .detach();
}

/// How long one glow takes to give way to the next, such as the waiting light to the neon.
const GLOW_SHIFT: Duration = Duration::from_millis(450);

/// The glow's light at this frame, `secs` since it began, in `style`. The waiting light and
/// the pulse take the colour `tint` when there is one, else they're white.
pub fn glow_layers(
    glow: Glow,
    secs: f32,
    style: oryx_win::glow::Style,
    tint: Option<[f32; 3]>,
) -> Vec<oryx_win::glow::Layer> {
    use oryx_win::glow::{Light, fading, layers};
    let light = |light, strength| layers(light, secs, strength, style);
    match glow {
        Glow::Off => Vec::new(),
        // Something being worked on (a model loading, an answer on its way, a page loading)
        // glows rainbow; white is only for which item is chosen.
        Glow::Waiting => light(Light::Writing, WORKING_GLOW),
        Glow::Writing => light(Light::Writing, 1.0),
        Glow::Pinned => light(Light::Writing, PIN_GLOW),
        Glow::Chosen => light(Light::Waiting(None), CHOSEN_GLOW),
        Glow::Ending(at) => light(Light::Writing, fading(glow_secs(at) / GLOW_END.as_secs_f32())),
        Glow::Pulse(at) => {
            // Up quickly, then dies away.
            let t = (glow_secs(at) / PULSE.as_secs_f32()).clamp(0.0, 1.0);
            let strength = if t < 0.15 { t / 0.15 } else { 1.0 - (t - 0.15) / 0.85 };
            light(Light::Waiting(tint), strength * strength.max(0.0))
        }
    }
}

/// How many times a second the glow's light changes: it's drawn anew each time, so no more
/// often than the eye needs for its slow shimmer, however fast the display is.
const GLOW_RATE: f32 = 30.0;

/// The goo is drawn at its Frame rate (Settings → Animation → Performance) while its liquid
/// runs faster than this, DIPs a second, anywhere: slower than that, a step at the glow's rate
/// moves nothing a DIP.
const GOO_QUICK: f32 = 24.0;

/// The seconds since `since`, in the glow's steps.
fn glow_secs(since: std::time::Instant) -> f32 {
    (since.elapsed().as_secs_f32() * GLOW_RATE).floor() / GLOW_RATE
}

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

/// Light shining inward from the rim of a panel with corners of `radii` (top-left, top-right,
/// bottom-right, bottom-left): a layer over the
/// panel, its size and shape, that takes no clicks or wheel turns, so what's under it works.
pub fn inner_light(layers: &[oryx_win::glow::Layer], radii: [f32; 4]) -> gpui::AnyElement {
    let shadows = layers
        .iter()
        .map(|l| gpui::BoxShadow {
            color: gpui::Rgba { r: l.color[0], g: l.color[1], b: l.color[2], a: l.color[3] }.into(),
            offset: gpui::point(px(l.offset[0]), px(l.offset[1])),
            blur_radius: px(l.blur),
            spread_radius: px(l.spread),
            inset: true,
        })
        .collect::<Vec<_>>();
    div()
        .absolute()
        .inset_0()
        .rounded_tl(px(radii[0]))
        .rounded_tr(px(radii[1]))
        .rounded_br(px(radii[2]))
        .rounded_bl(px(radii[3]))
        .when(!shadows.is_empty(), |this| this.shadow(shadows))
        .into_any_element()
}

/// The main panel with its glow shining in from its rim, as it is at this frame.
fn panel_with_glow(
    panel: gpui::Stateful<gpui::Div>,
    glow: GlowFrame,
    radii: [f32; 4],
    shade: gpui::AnyElement,
    measure: gpui::AnyElement,
) -> gpui::AnyElement {
    div().flex_none().relative().child(panel).child(shade).child(glow.light(radii)).child(measure).into_any_element()
}

/// Notes where it's laid out into `laid_out` at `at` (see `Launcher::laid_out`): `at` 0 for
/// the panel's left, top, width and height, 4 for the popup's top and height. A change draws
/// again, so what follows the panels' shape catches up at once.
fn measure(laid_out: std::rc::Rc<std::cell::Cell<[f32; 6]>>, at: usize) -> gpui::AnyElement {
    gpui::canvas(
        move |bounds, window, _| {
            let mut now = laid_out.get();
            let seen: &[f32] = if at == 0 {
                &[
                    f32::from(bounds.origin.x),
                    f32::from(bounds.origin.y),
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height),
                ]
            } else {
                &[f32::from(bounds.origin.y), f32::from(bounds.size.height)]
            };
            if now[at..at + seen.len()].iter().zip(seen).any(|(a, b)| (a - b).abs() > 0.25) {
                now[at..at + seen.len()].copy_from_slice(seen);
                laid_out.set(now);
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

/// The answer, in its own panel under the main one. While it's on its way and being written,
/// the glow shines inside this panel instead of the main one.
/// About how tall `text` shows in the answer, in DIPs: lines wrapped at the panel's width.
fn text_height(text: &str) -> f32 {
    const PER_LINE: usize = 84;
    const LINE: f32 = 21.0;
    let lines: f32 = text
        .lines()
        .map(|line| {
            let chars = line.trim().chars().count();
            if chars == 0 { 0.5 } else { chars.div_ceil(PER_LINE) as f32 }
        })
        .sum();
    lines * LINE + 16.0
}

#[allow(clippy::too_many_arguments)]
fn answer_panel(
    content: gpui::AnyElement,
    glow: GlowFrame,
    background: gpui::Hsla,
    border: gpui::Hsla,
    handle: gpui::AnyElement,
    (shape_radii, radii): ([f32; 4], [f32; 4]),
    smoothing: f32,
    cut: super::shape::Cut,
    shade: gpui::AnyElement,
    measure: gpui::AnyElement,
) -> gpui::AnyElement {
    div()
        .mt(px(reveal::popup_gap()))
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            div()
                .flex_1()
                .min_h_0()
                .relative()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("answer-panel")
                        .flex_1()
                        .min_h_0()
                        .relative()
                        .overflow_hidden()
                        // No border along its top, where it joins the panel as one shape.
                        .p(px(1.0))
                        .pt_0()
                        .child(super::shape::part(shape_radii, smoothing, background, border, cut))
                        .child(content),
                )
                .child(shade)
                .child(glow.light(radii))
                .child(measure),
        )
        .child(handle)
        .into_any_element()
}

/// An icon with a small badge on its bottom-right corner, like an Ask item's model version.
pub fn badged(icon: gpui::AnyElement, text: String, size: f32, cx: &App) -> gpui::AnyElement {
    let theme = cx.theme();
    div()
        .relative()
        .flex_none()
        .child(icon)
        .child(
            div()
                .absolute()
                .bottom(px(-3.0))
                .right(px(-6.0))
                .px(px(3.0))
                .rounded(px(4.0))
                .bg(theme.primary)
                .text_color(theme.primary_foreground)
                .text_size(px((size * 0.3).max(8.0)))
                .line_height(px((size * 0.4).max(10.0)))
                .child(text),
        )
        .into_any_element()
}

/// An icon with a pin on its top-right corner: a pinned item, kept as it was left.
fn pin_badged(icon: gpui::AnyElement, size: f32, cx: &App) -> gpui::AnyElement {
    let theme = cx.theme();
    let badge = (size * 0.42).max(12.0);
    div()
        .relative()
        .flex_none()
        .child(icon)
        .child(
            div()
                .absolute()
                .top(px(-badge * 0.3))
                .right(px(-badge * 0.3))
                .size(px(badge))
                .rounded_full()
                .bg(theme.background)
                .border_1()
                .border_color(theme.border)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(badge * 0.62))
                .line_height(px(badge))
                .child("📌"),
        )
        .into_any_element()
}

/// Wraps icon pixels for GPUI, which draws BGRA with straight alpha.
fn render_image(icon: IconPixels) -> Arc<RenderImage> {
    let buffer = image::RgbaImage::from_raw(icon.width, icon.height, icon.bgra).unwrap_or_default();
    Arc::new(RenderImage::new([image::Frame::new(buffer)]))
}

/// The exchange rates when currency conversion is on and they have been fetched.
fn rates_for(config: &oryx_win::config::Config) -> Option<Arc<oryx_win::rates::Rates>> {
    if config.currency_conversion() { rates::current() } else { None }
}

/// The handle above the panel, in the see-through room over it: dragging it moves the whole
/// launcher, and a double click puts it back in its place.
/// Something beside the input, in the middle of a line's height at the row's bottom: where the
/// input's first line was, which stays put as a wrapped prompt grows upward.
fn first_line(element: gpui::AnyElement) -> gpui::AnyElement {
    div().flex_none().h(px(INPUT_HEIGHT - INPUT_PAD * 2.0)).flex().items_center().child(element).into_any_element()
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

/// A handle's bar, lighter under the mouse anywhere in `group`, on its plate if it has one; it
/// fills the handle's height then, its flat side toward the panel.
fn handle_bar(group: &'static str, color: gpui::Hsla, hover: gpui::Hsla, plate: Option<Plate>) -> gpui::AnyElement {
    let bar = div().w(px(48.0)).h(px(4.0)).rounded(px(2.0)).bg(color).group_hover(group, move |style| style.bg(hover));
    match plate {
        None => div().h_full().flex().items_center().child(bar).into_any_element(),
        Some(plate) => div()
            .relative()
            .w(px(PLATE_WIDTH))
            .h(px(reveal::MARGIN_TOP - reveal::handle_gap()))
            .flex()
            .items_center()
            .justify_center()
            .child(super::shape::surface(plate.radii, plate.smoothing, plate.fill, plate.border))
            .child(bar)
            .into_any_element(),
    }
}

fn move_handle(
    color: gpui::Hsla,
    hover: gpui::Hsla,
    plate: Option<Plate>,
    lag: f32,
    cx: &mut Context<Launcher>,
) -> gpui::AnyElement {
    div()
        .id("move-handle")
        .group("move-handle")
        .absolute()
        .top(px(lag))
        .left(px(reveal::margin()))
        .right(px(reveal::margin()))
        .h(px(reveal::MARGIN_TOP))
        .flex()
        .justify_center()
        .items_start()
        .cursor(gpui::CursorStyle::OpenHand)
        .child(handle_bar("move-handle", color, hover, plate))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                let Some(spot) = this.spot() else { return };
                if event.click_count >= 2 {
                    this.drags.moving = None;
                    this.drags.lift = 0.0;
                    Store::update_config(cx, |config| {
                        config.set_side_shift(0.0);
                        config.set_top_shift(0.0);
                    });
                    let zone = spot.work_height * Store::get(cx).config.push_zone() as f32 / 100.0;
                    let top = reveal::keep_top(spot.home_top(), this.panel_height(), spot.work_height, zone);
                    this.max_height = reveal::max_height_for(top, spot.work_height, zone);
                    this.put(spot.middle(), top, cx);
                    cx.notify();
                    return;
                }
                if this.drags.resizing.take().is_some() {
                    hold::stop();
                }
                this.drags.moving = Some(Move {
                    from: (spot.cursor_x, spot.cursor),
                    left: spot.left,
                    top: spot.top,
                    last: (spot.cursor_x, spot.cursor),
                    answer: (Store::get(cx).config.move_sets_height() && this.answer_height() > 0.0)
                        .then(|| this.answer_height() - HANDLE_HEIGHT),
                });
                this.follow_drag(window, cx);
            }),
        )
        .into_any_element()
}

/// A strip along one of the panel's sides, `side` -1 for the left and 1 for the right:
/// dragging it widens or narrows the launcher about its middle; a double click puts the width
/// back.
fn side_handle(side: f32, top: f32, height: f32, cx: &mut Context<Launcher>) -> gpui::AnyElement {
    let strip = div()
        .id(if side < 0.0 { "side-left" } else { "side-right" })
        .absolute()
        .top(px(top))
        .h(px(height))
        .w(px(SIDE_GRIP))
        .cursor(gpui::CursorStyle::ResizeLeftRight)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                let Some(spot) = this.spot() else { return };
                if event.click_count >= 2 {
                    this.drags.widening = None;
                    Store::update_config(cx, |config| config.set_number("panelWidth", reveal::WIDTH as u64));
                    let width = reveal::WIDTH + reveal::margin() * 2.0;
                    let left = oryx_win::drag::keep_in(
                        spot.left + spot.width / 2.0 - width / 2.0,
                        width,
                        spot.work_width,
                        reveal::margin(),
                    );
                    this.put_width(left, width, cx);
                    cx.notify();
                    return;
                }
                this.drags.widening = Some(Widen {
                    from: spot.cursor_x,
                    last: spot.cursor_x,
                    width: spot.width - reveal::margin() * 2.0,
                    middle: spot.left + spot.width / 2.0,
                    side,
                });
                this.follow_drag(window, cx);
            }),
        );
    let strip = if side < 0.0 {
        strip.left(px(reveal::margin() - SIDE_GRIP / 2.0))
    } else {
        strip.right(px(reveal::margin() - SIDE_GRIP / 2.0))
    };
    strip.into_any_element()
}

/// How wide the grip along each side of the panel is, in DIPs, half outside the panel.
const SIDE_GRIP: f32 = 6.0;

/// A side button's label, kept at the same place from the button's outer end however wide the
/// button gets: on the centre of the pill's round end, `round` in from the end.
fn end_label(right: bool, round: f32, label: impl IntoElement) -> gpui::AnyElement {
    let span = (round * 2.0).max(END_LABEL_MIN);
    let holder = div().absolute().top_0().bottom_0().w(px(span)).flex().items_center().justify_center().child(label);
    if right { holder.right_0() } else { holder.left_0() }.into_any_element()
}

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

/// The handle on the split between the input and the popup, centred on the gap at `middle`
/// (in the launcher's box): dragging it gives one the room the other gives up; a double click
/// fits the input to the prompt again.
fn split_handle(
    middle: (f32, f32),
    color: gpui::Hsla,
    hover: gpui::Hsla,
    cx: &mut Context<Launcher>,
) -> gpui::AnyElement {
    div()
        .id("split-handle")
        .group("split-handle")
        .absolute()
        .left(px(middle.0 - SPLIT_GRIP_WIDTH / 2.0))
        .top(px(middle.1 - SPLIT_GRIP_HEIGHT / 2.0))
        .w(px(SPLIT_GRIP_WIDTH))
        .h(px(SPLIT_GRIP_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .cursor(gpui::CursorStyle::ResizeUpDown)
        .child(
            div()
                .w(px(48.0))
                .h(px(4.0))
                .rounded(px(2.0))
                .bg(color)
                .group_hover("split-handle", move |style| style.bg(hover)),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                let popup = this.answer_height() - HANDLE_HEIGHT;
                if event.click_count >= 2 {
                    this.drags.split_drag = None;
                    let least = INPUT_HEIGHT + SPLIT_ROOM;
                    let room = least + this.prompt_fit.input_wanted;
                    let most = (this.split + popup - ANSWER_MIN).max(least);
                    let room = room.min(most);
                    this.answer_size = (popup - (room - this.split)).max(ANSWER_MIN);
                    this.split = room;
                    cx.notify();
                    return;
                }
                let Some(spot) = this.spot() else { return };
                this.drags.split_drag = Some(SplitDrag { from: spot.cursor, room: this.input_row(), popup });
                this.follow_drag(window, cx);
            }),
        )
        .into_any_element()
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

/// A square grip on one of the outer corners: `inward` points toward the panel's middle, and
/// `bottom` is how far above the window's bottom the corner is, for the bottom ones.
fn corner_handle(
    inward: (f32, f32),
    at: (f32, f32),
    (n, corner): (usize, usize),
    cx: &mut Context<Launcher>,
) -> gpui::AnyElement {
    let id = ("corner-grip", n);
    // A hand, as on the other drawn handles: the bar shows what's dragged.
    let cursor = gpui::CursorStyle::OpenHand;
    let grip = div()
        .id(id)
        .absolute()
        .size(px(CORNER_GRIP))
        .cursor(cursor)
        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
            let changed =
                if *hovered { this.drags.corner_hover.insert((n, corner)) } else { this.drags.corner_hover.remove(&(n, corner)) };
            if changed {
                cx.notify();
            }
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                if event.click_count >= 2 {
                    this.drags.rounding = None;
                    Store::update_config(cx, |config| config.set_number("panelRadius", PANEL_RADIUS as u64));
                    cx.notify();
                    return;
                }
                let Some(spot) = this.spot() else { return };
                let radius = this.corner_radius(cx);
                this.drags.rounding = Some(Round {
                    from: (spot.cursor_x, spot.cursor),
                    last: (spot.cursor_x, spot.cursor),
                    radius,
                    now: radius,
                    inward,
                });
                this.follow_drag(window, cx);
            }),
        );
    // `at` is on the shape's edge, in the window.
    grip.left(px(at.0 - CORNER_GRIP / 2.0)).top(px(at.1 - CORNER_GRIP / 2.0)).into_any_element()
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

/// Takes the wheel over its parent, while the wheel steps through items: it's caught before
/// the parent's own scrolling sees it, so the deck and the results move by items, not by lines.
fn wheel_catcher(cx: &mut Context<Launcher>, over: Wheel) -> Option<gpui::AnyElement> {
    if !Store::get(cx).config.wheel_steps() {
        return None;
    }
    let launcher = cx.entity().downgrade();
    Some(
        gpui::canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let launcher = launcher.clone();
                window.on_mouse_event(move |event: &gpui::ScrollEvent, phase, window, cx| {
                    if phase != gpui::DispatchPhase::Capture || !bounds.contains(&event.position) {
                        return;
                    }
                    cx.stop_propagation();
                    _ = launcher.update(cx, |this, cx| this.wheel(over, event, window, cx));
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element(),
    )
}

/// The most lines a wrapped prompt grows to before it scrolls, however much room is above.
const INPUT_LINES: usize = 60;

/// The room under the prompt's text box in its field, in DIPs: what centres a box `one` tall,
/// a single line's, in a one-line row. The box keeps it with more lines, so the last line
/// stays where the only one was.
fn input_below(one: f32) -> f32 {
    if one <= 0.0 { 0.0 } else { ((INPUT_HEIGHT - INPUT_PAD * 2.0 - one) / 2.0).max(0.0) }
}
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

/// Where the bottom corners' handles' bars are, in the window: the page leaves them to the
/// launcher. Start, middle and end of each.
fn bottom_bars(outline: Outline, shape_radii: [f32; 4], smoothing: f32, bevel: bool) -> [Option<[(f32, f32); 3]>; 2] {
    let (w, h) = (outline.width, outline.height());
    let (start, segments) = oryx_win::shape::outline_corners(w, h, shape_radii, smoothing);
    let polygon = oryx_win::shape::points(start, &segments, 24);
    // Only corners rounded by hand have handles.
    let bars = if bevel {
        oryx_win::shape::corner_marks(&polygon, w, h, CORNER_MARK_INSET, CORNER_MARK_LENGTH)
    } else {
        Default::default()
    };
    [&bars[3], &bars[2]].map(|bar| {
        let at = |p: (f32, f32)| (p.0 + outline.left, p.1 + outline.top);
        match bar.as_slice() {
            [first, .., last] => Some([at(*first), at(bar[bar.len() / 2]), at(*last)]),
            _ => None,
        }
    })
}

/// The corners' grips, each with its corner: along a round corner's bar, a grip's width apart
/// and one at its end; on a square corner's point, a little in.
fn corner_grips(bars: &[Vec<(f32, f32)>; 4], (w, h): (f32, f32)) -> Vec<((f32, f32), usize)> {
    let mut along: Vec<((f32, f32), usize)> = Vec::new();
    for (corner, bar) in bars.iter().enumerate() {
        if bar.len() < 2 {
            let point = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)][corner];
            let inward = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)][corner];
            along.push(((point.0 + inward.0 * CORNER_GRIP / 4.0, point.1 + inward.1 * CORNER_GRIP / 4.0), corner));
            continue;
        }
        for &point in bar {
            let far = along.iter().rev().find(|(_, c)| *c == corner).is_none_or(|&((x, y), _)| {
                ((x - point.0).powi(2) + (y - point.1).powi(2)).sqrt() >= CORNER_GRIP * 0.4
            });
            if far || Some(&point) == bar.last() {
                along.push((point, corner));
            }
        }
    }
    along
}

/// The handle under the answer: dragging it sets the answer's height; a double click fits it to
/// the text again.
fn answer_handle(plate: Option<Plate>, cx: &Context<Launcher>) -> gpui::AnyElement {
    let theme = cx.theme();
    div()
        .id("answer-handle")
        .group("answer-handle")
        .h(px(HANDLE_HEIGHT))
        .flex_none()
        .flex()
        .justify_center()
        .items_end()
        .cursor(gpui::CursorStyle::ResizeUpDown)
        .child(handle_bar("answer-handle", theme.border, theme.muted_foreground, plate))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                if event.click_count >= 2 {
                    this.fit_answer_again(window, cx);
                } else {
                    this.start_answer_drag(window, cx);
                }
            }),
        )
        .into_any_element()
}
