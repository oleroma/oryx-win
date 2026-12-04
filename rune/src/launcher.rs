//! The launcher: what it holds and what each key, click and answer does. The same rules as the
//! GPUI Oryx's launcher (`src/win/launcher.rs`), on Oryx's shared library and its Windows parts
//! (`oryx_win::sys`); how it looks is in `view.rs`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use oryx_win::apps::{AppEntry, Catalog};
use oryx_win::deck::{self, Deck, DeckItem, ItemKind};
use oryx_win::icons::IconPixels;
use oryx_win::search::rank;
use oryx_win::shellcmd::{self, Shell};
use oryx_win::sys::catalog::{self, ScanResult};
use oryx_win::sys::handoff::{self, Job, Target};
use oryx_win::sys::reveal;
use oryx_win::sys::{ai, answers, command, kiwix, launch, meaning, page, rates, suggest, timers};
use oryx_win::system::SystemAction;
use oryx_win::{calc, duration, settings, units};
use rune::{AppHandle, Key, KeyEvent, Pixels, TextEdit, Tx};
use windows::Win32::Foundation::HWND;

use crate::frame::{GLOW_END, Glow, GlowState};
use crate::goo::{Shared, Stir};
use crate::store::Store;

/// The window's height while it shows only the input, and the results' rows.
pub const INPUT_HEIGHT: f32 = 56.0;
pub const ROW_HEIGHT: f32 = 40.0;
pub const ICON: f32 = 28.0;
pub const LIST_PADDING: f32 = 6.0;
pub const STATUS_HEIGHT: f32 = 30.0;
/// Room between neighbouring deck pills, half each side, and round the deck.
pub const PILL_GAP: f32 = 4.0;
pub const DECK_PADDING: f32 = PILL_GAP / 2.0;
/// How far the input's frame sits in from the panel's sides.
pub const WELL_INSET: f32 = 1.0 + DECK_PADDING + PILL_GAP / 2.0;
/// The widest a pill's label gets.
pub const PILL_LABEL_MAX: f32 = 160.0;
pub const SEARCH_LABEL: &str = "Oryx";
pub const PLACEHOLDER: &str = "Type an app name, or a sentence for the deck";
const CARD_DELAY: Duration = Duration::from_millis(600);
const STATUS_FOR: Duration = Duration::from_secs(2);
/// How long the window stays off screen at the start, while Rune shows it the first time.
const BOOT: Duration = Duration::from_millis(1500);

/// How the deck's cells are laid out (Settings → Look).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeckLook {
    pub labels: bool,
    pub tile: f32,
    pub room: f32,
    pub round: f32,
}

impl DeckLook {
    pub fn from(config: &oryx_win::config::Config) -> DeckLook {
        DeckLook {
            labels: config.deck_labels(),
            tile: config.tile_size(),
            room: config.tile_room(),
            round: config.tile_radius(),
        }
    }

    pub fn cell_height(self) -> f32 {
        self.tile + self.room * 2.0
    }

    pub fn pill_height(self) -> f32 {
        self.cell_height() - PILL_GAP
    }

    /// A pill's and the tab's corner radius: round ends.
    pub fn pill_round(self) -> f32 {
        self.cell_height() / 2.0 - PILL_GAP / 2.0
    }

    /// The icon tile's corner radius in a pill: one centre with the pill's.
    pub fn tile_round(self) -> f32 {
        (self.pill_round() - (self.room - PILL_GAP / 2.0)).clamp(0.0, self.tile / 2.0)
    }
}

/// One line in the results.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    Entry(usize),
    SearchSettings,
    Suggestion(usize),
    Meaning(usize),
}

/// The answer card as you type: passages from the offline sources, and a short answer.
pub struct Card {
    pub query: String,
    pub passages: Vec<oryx_win::kiwix::Passage>,
    pub text: String,
    pub stale: bool,
    pub busy: bool,
    pub done_at: Option<Instant>,
    pub answering: bool,
    pub model: String,
    /// Which card the events are for: a newer card's events never reach an older one.
    pub run: u64,
    stop: Arc<AtomicBool>,
}

impl Drop for Card {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

pub enum CardEvent {
    Started,
    Model(String),
    Passages(Vec<oryx_win::kiwix::Passage>),
    Text(String),
    Done,
}

/// A prompt's wrapped lines, with the text and the field's width they were worked out for.
pub type PromptLines = (String, f32, Vec<std::ops::Range<usize>>);

/// What a pinned item keeps while another item has the chip: its text, its finished answer,
/// and its page, kept loaded out of sight.
pub struct Pin {
    text: String,
    reply: Option<Reply>,
    page: Option<(String, String)>,
}

/// An Ask item's answer, shown instead of the results while its item stays chosen.
pub struct Reply {
    pub question: String,
    pub conversation: String,
    pub model: Option<String>,
    pub text: String,
    pub waiting: Option<String>,
    pub error: Option<String>,
    pub done: bool,
    pub done_at: Option<Instant>,
    pub sources: Option<Vec<oryx_win::kiwix::Passage>>,
    pub run: u64,
    stop: Arc<AtomicBool>,
}

impl Drop for Reply {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// Something to do once a moment has passed with nothing changed.
#[derive(Clone, Debug, PartialEq)]
enum Wait {
    /// A website item's page, for this text.
    Page(String, String),
    /// An Ask item's answer, for this text.
    Ask(String, String),
    /// The card as you type, for this text.
    Card(String),
    Suggest(String),
    Meaning(String),
}

pub struct State {
    pub me: Option<AppHandle<State>>,
    pub hwnd: isize,
    pub shared: Arc<Shared>,
    pub store: Store,
    pub query: TextEdit,
    pub catalog: Catalog,
    pub loaded: bool,
    pub icons: HashMap<String, Pixels>,
    pub site_icons: HashMap<String, Pixels>,
    site_asked: HashSet<String>,
    pending: Vec<ScanResult>,
    pub rows: Vec<Row>,
    pub answer: Option<String>,
    pub hint: Option<String>,
    pub suggestions: Vec<String>,
    suggested_for: String,
    pub meaning: (String, Vec<usize>),
    pub selected: Option<usize>,
    submit_when_loaded: bool,
    pub status: Option<(String, Instant)>,
    pub deck: Deck,
    pub look: DeckLook,
    pub chip: Option<String>,
    /// The chip is pinned (right-click its pill): hiding keeps it, its text, and its page or
    /// answer, and Esc only hides.
    pub pinned: bool,
    /// Every pinned item, by id, with what it keeps while another has the chip.
    pub pins: HashMap<String, Pin>,
    /// The pinned chip from the settings has been put back since Oryx started.
    pin_restored: bool,
    cycled_back: bool,
    pub reply: Option<Reply>,
    pub card: Option<Card>,
    card_dismissed: Option<String>,
    pub page: Option<(String, String)>,
    waits: Vec<(Instant, Wait)>,
    runs: u64,
    pub glow: GlowState,
    pulse_at: Option<Instant>,
    tints: HashMap<String, Option<[f32; 3]>>,
    /// Each icon's colour: by app id, and "site:<host>" for sites.
    icon_tints: HashMap<String, Option<[f32; 3]>>,
    /// Whether Windows is in dark mode, read as the launcher shows.
    pub system_dark: bool,
    /// From the window's making until it's readied out of sight.
    pub booting: Option<Instant>,
    /// Where each deck row is seen from (how far it's slid left), and the chosen pill's row's
    /// slide since the last frame.
    pub deck_view: f32,
    pub deck_tab_x: Option<f32>,
    pub slid: f32,
    /// The wheel's movement counted out into item steps.
    wheel_steps: oryx_win::wheel::Steps,
    /// Which 400 ms step the waiting dots were last drawn at.
    dots_at: u128,
    /// The panel as laid out now: its width and the deck's pills.
    pub panel_width: f32,
    /// Where everything is this frame, and the pictures it's drawn with.
    pub geo: crate::view::Geo,
    pub pics: crate::chrome::Pictures,
    /// The window's top, the launcher's top in it (DIPs down the work area), the window's height
    /// and the tallest the launcher may be there.
    pub frame: f32,
    pub frame_top: f32,
    pub window_h: f32,
    pub max_height: f32,
    /// The answer's height as dragged (0: as tall as its text), the input row's beside a popup.
    pub answer_size: f32,
    pub split: f32,
    /// What's being dragged, what's under the mouse, the corners' radius as dragged.
    pub grip: Option<crate::view::Grip>,
    pub over: Option<crate::view::Over>,
    pub rounding: Option<f32>,
    pub input_capped: bool,
    /// The prompt's lines, as `oryx_win::prompt::Rows` follows them: how much taller than one
    /// line the input row is, how far the launcher rose for them, how far the deck still lags
    /// below where a new line put it (and since when it slides up), and what the text wanted
    /// last frame.
    pub input_extra: f32,
    pub input_raised: f32,
    pub input_lag: f32,
    pub lag_from: Option<(f32, Instant)>,
    pub input_wanted: f32,
    /// The prompt's wrapped lines, for the text and the field's width they were worked out for.
    pub prompt_cache: std::cell::RefCell<Option<PromptLines>>,
    /// When the window's cut, loose while the shapes change, is tightened.
    pub tighten_at: Option<Instant>,
    pub page_placed: Option<[f32; 7]>,
    /// Whether the window is out: on screen, or being readied to come.
    pub out: bool,
    /// When the hotkey asked for it, until its first frame lands; when it was hidden, until
    /// its fresh frame for the next time is drawn.
    opened: Option<Instant>,
    pub parked: Option<Instant>,
    gov: oryx_win::frame_gov::FrameGov,
    power: oryx_win::sys::power::Watch,
    gov_clock: Instant,
    /// When the frame record was last written, and the engine debug line as last drawn.
    gov_written: Instant,
    pub debug_line: Option<String>,
    /// The liquid's grid picked for this PC, and what it was picked for.
    goo_cells: Option<(GridKey, i32)>,
    /// How many letters were typed, for the liquid to feel one added or taken away.
    typed_len: usize,
    last_frame: Option<Instant>,
    fonts: bool,
    /// The goo's sound: each switch clicks as swipely's items do, on the engine's synth, and the
    /// liquid's churn holds it on; and when its clock started.
    sound: oryx_win::sound::Sound,
    sound_epoch: Instant,
    pub scale: f32,
}

impl State {
    /// The icons Settings' deck board shows, as the launcher has them.
    pub fn settings_icons(&self) -> crate::settings::Icons {
        crate::settings::Icons { apps: self.icons.clone(), sites: self.site_icons.clone() }
    }
}

/// Rgba pixels from Oryx's cached icon (bgra).
pub fn icon_pixels(icon: &IconPixels) -> Pixels {
    let mut rgba = icon.bgra.clone();
    for px in rgba.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    Pixels::from_rgba(icon.width, icon.height, rgba)
}

/// Pixels from a PNG's bytes, and the colour they're mostly.
pub fn png_pixels(bytes: &[u8]) -> Option<(Pixels, Option<[f32; 3]>)> {
    let image = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (w, h) = image.dimensions();
    let rgba = image.into_raw();
    let tint = oryx_win::glow::icon_tint(rgba.as_chunks::<4>().0.iter().copied());
    Some((Pixels::from_rgba(w, h, rgba), tint))
}

/// The colour a cached icon (bgra) is mostly.
fn tint_of_icon(icon: &IconPixels) -> Option<[f32; 3]> {
    oryx_win::glow::icon_tint(icon.bgra.as_chunks::<4>().0.iter().map(|p| [p[2], p[1], p[0], p[3]]))
}

fn rates_for(config: &oryx_win::config::Config) -> Option<Arc<oryx_win::rates::Rates>> {
    if config.currency_conversion() { rates::current() } else { None }
}

/// The frame governor, starting balanced at 60 frames a second with the liquid's finest cells.
fn new_governor() -> oryx_win::frame_gov::FrameGov {
    oryx_win::frame_gov::FrameGov::new(
        oryx_win::frame_gov::Power::Balanced,
        60,
        engine::governor::Base {
            liquid_cells: engine::governor::CELLS[0],
            liquid_hz: 60,
            sparkles: 1.0,
            rim_lobes: oryx_win::spring::RIM_LOBES,
        },
    )
}

impl State {
    pub fn new(shared: Arc<Shared>, cached: Option<Vec<AppEntry>>, icons: HashMap<String, IconPixels>) -> State {
        let store = Store::load();
        let loaded = cached.is_some();
        let catalog =
            Catalog::with_settings(cached.unwrap_or_default(), catalog::settings_entries(store.config.shortcuts()));
        let look = DeckLook::from(&store.config);
        let mut query = TextEdit::new("");
        query.focused = true;
        let mut s = State {
            me: None,
            hwnd: 0,
            shared,
            catalog,
            loaded,
            icons: icons.iter().map(|(id, icon)| (id.clone(), icon_pixels(icon))).collect(),
            site_icons: HashMap::new(),
            site_asked: HashSet::new(),
            pending: Vec::new(),
            rows: Vec::new(),
            answer: None,
            hint: None,
            suggestions: Vec::new(),
            suggested_for: String::new(),
            meaning: (String::new(), Vec::new()),
            selected: None,
            submit_when_loaded: false,
            status: None,
            deck: Deck::default(),
            look,
            chip: None,
            pinned: false,
            pins: HashMap::new(),
            pin_restored: false,
            cycled_back: false,
            reply: None,
            card: None,
            card_dismissed: None,
            page: None,
            waits: Vec::new(),
            runs: 0,
            glow: GlowState::new(),
            pulse_at: None,
            tints: HashMap::new(),
            icon_tints: icons.iter().map(|(id, icon)| (id.clone(), tint_of_icon(icon))).collect(),
            system_dark: crate::window::system_dark(),
            booting: None,
            deck_view: 0.0,
            deck_tab_x: None,
            slid: 0.0,
            wheel_steps: Default::default(),
            dots_at: 0,
            panel_width: store.config.panel_width(),
            geo: Default::default(),
            pics: Default::default(),
            frame: 0.0,
            frame_top: 0.0,
            window_h: 600.0,
            max_height: 600.0,
            answer_size: store.config.answer_height() as f32,
            split: 0.0,
            grip: None,
            over: None,
            rounding: None,
            input_capped: false,
            input_extra: 0.0,
            input_raised: 0.0,
            input_lag: 0.0,
            lag_from: None,
            input_wanted: 0.0,
            prompt_cache: Default::default(),
            tighten_at: None,
            page_placed: None,
            out: false,
            opened: None,
            parked: None,
            gov: new_governor(),
            power: oryx_win::sys::power::Watch::default(),
            gov_clock: Instant::now(),
            gov_written: Instant::now(),
            debug_line: None,
            goo_cells: None,
            typed_len: 0,
            last_frame: None,
            fonts: false,
            sound: oryx_win::sound::Sound::new(oryx_win::sys::audio::start()),
            sound_epoch: Instant::now(),
            scale: 1.0,
            store,
            query,
        };
        s.load_deck();
        s.refresh();
        s
    }

    pub fn hwnd(&self) -> HWND {
        HWND(self.hwnd as _)
    }

    pub fn text(&self) -> String {
        self.query.text.trim().to_string()
    }

    fn set_text(&mut self, text: &str) {
        let mut edit = TextEdit::new(text);
        edit.focused = true;
        edit.set_caret(text.len());
        self.query = edit;
    }

    // ---- showing and hiding ------------------------------------------------------------------

    /// The hotkey: shows the launcher, or hides it when it shows. Its frame is ready, drawn
    /// while it was away, so it comes in one frame: only the cloak lifts.
    pub fn toggle(&mut self, tx: &mut Tx) {
        if self.out && self.parked.is_none() {
            return self.hide(tx);
        }
        self.show(tx);
    }

    pub fn show(&mut self, tx: &mut Tx) {
        let Some(me) = self.me.clone() else { return };
        self.opened = Some(Instant::now());
        self.parked = None;
        self.system_dark = crate::window::system_dark();
        // On another display than it was readied on, it goes there now.
        if self.booting.take().is_some()
            || (self.store.config.show_on() != "main" && reveal::cursor_on_other_monitor(self.hwnd()))
        {
            self.place_window();
        }
        if self.store.reload_if_changed() {
            self.look = DeckLook::from(&self.store.config);
            self.answer_size = self.store.config.answer_height() as f32;
            self.place_window();
            let settings = catalog::settings_entries(self.store.config.shortcuts());
            if settings.len() != self.catalog.settings.len() {
                let apps = std::mem::take(&mut self.catalog.apps);
                self.catalog = Catalog::with_settings(apps, settings);
            }
            self.load_deck();
            self.refresh();
        }
        self.restore_pin(tx);
        let config = &self.store.config;
        if config.currency_conversion() {
            rates::refresh_if_stale();
        }
        let asks = self.deck.items.iter().any(|item| item.kind() == Some(ItemKind::Ask));
        if asks || config.meaning_sources() || config.meaning_apps() {
            ai::look(ai::Setup::from(config));
        }
        let every = config.page_popup();
        if self.deck.items.iter().any(|item| item.opens_in_popup(every)) && self.hwnd != 0 {
            page::warm(self.hwnd);
        }
        let setup = ai::Setup::from(config);
        let documents = self.meaning_documents(&setup);
        meaning::prepare(setup, documents);
        if config.ai_load() == "show" || matches!(config.ai_as_you_type(), "answer" | "cited") {
            ai::preload(ai::Setup::from(config));
        }
        self.out = true;
        self.shared.showing.store(true, Ordering::Relaxed);
        // Esc pressed in another app while it shows closes it, when Settings → Look says so.
        oryx_win::sys::shell::launcher_shown(self.store.config.esc_anywhere());
        self.shared.stir(Stir::Burst);
        self.query.focused = true;
        if self.hwnd != 0 {
            crate::window::come(self.hwnd);
        } else {
            me.show();
        }
        me.focus();
        tx.request_poll();
    }

    /// Hides the launcher at once (cloaked), then readies it for next time: empty, its frame
    /// drawn out of sight.
    pub fn hide(&mut self, tx: &mut Tx) {
        if !self.out {
            return;
        }
        if self.hwnd != 0 {
            crate::window::go(self.hwnd);
        } else if let Some(me) = &self.me {
            me.hide();
        }
        oryx_win::sys::shell::launcher_shown(false);
        if self.pinned {
            // Pinned: everything stays as it is for the next show; the text is kept for a restart.
            self.save_pin();
            self.grip = None;
            self.over = None;
            self.parked = Some(Instant::now());
            tx.request_poll();
            return;
        }
        self.set_text("");
        self.pics.clear();
        self.typed_len = 0;
        self.chip = None;
        self.reply = None;
        self.card = None;
        self.close_page();
        self.status = None;
        self.submit_when_loaded = false;
        self.waits.clear();
        self.selected = None;
        self.apply_pending(tx);
        self.refresh();
        self.glow = GlowState::new();
        self.grip = None;
        self.over = None;
        self.rounding = None;
        self.split = 0.0;
        (self.input_extra, self.input_raised, self.input_lag, self.lag_from, self.input_wanted) =
            (0.0, 0.0, 0.0, None, 0.0);
        self.answer_size = self.store.config.answer_height() as f32;
        // Readied where it opens next, out of sight.
        self.place_window();
        self.parked = Some(Instant::now());
        tx.request_poll();
    }

    /// Esc: the popup closes first (a page, a card, an answer), then the launcher hides.
    pub fn dismiss(&mut self, tx: &mut Tx) {
        // A pinned chip keeps its page or answer: Esc only hides the launcher.
        if self.pinned {
            return self.hide(tx);
        }
        let page = self.page.is_some();
        self.close_page();
        let card = self.card.take().inspect(|card| self.card_dismissed = Some(card.query.clone())).is_some();
        let reply = self.reply.take().is_some();
        if !(page || card || reply) {
            self.hide(tx);
        }
    }

    // ---- the app list ---------------------------------------------------------------------------

    pub fn scanned(&mut self, result: ScanResult, tx: &mut Tx) {
        self.pending.push(result);
        if !self.out || self.parked.is_some() || !self.loaded {
            self.apply_pending(tx);
            self.refresh();
        }
    }

    fn apply_pending(&mut self, tx: &mut Tx) {
        for result in std::mem::take(&mut self.pending) {
            match result {
                ScanResult::Apps(apps) => {
                    self.icons.retain(|id, _| apps.iter().any(|a| &a.id == id));
                    let settings = std::mem::take(&mut self.catalog.settings);
                    self.catalog = Catalog::with_settings(apps, settings);
                    self.loaded = true;
                    self.load_deck();
                }
                ScanResult::Icons(icons) => {
                    for (id, icon) in icons {
                        self.tints.retain(|_, _| false);
                        self.icon_tints.insert(id.clone(), tint_of_icon(&icon));
                        self.icons.insert(id, icon_pixels(&icon));
                    }
                }
            }
        }
        if std::mem::take(&mut self.submit_when_loaded) && self.loaded {
            self.submit(tx);
        }
    }

    /// The deck from the settings; a settings file without one gets the default deck, saved once
    /// the app list is known.
    fn load_deck(&mut self) {
        self.look = DeckLook::from(&self.store.config);
        match self.store.config.deck() {
            Some(deck) => self.deck = deck,
            None => {
                self.deck = deck::default_deck(|name| self.catalog.by_name(name).map(|app| app.id.clone()));
                if self.loaded {
                    let deck = self.deck.clone();
                    self.store.update(|config| config.set_deck(&deck));
                }
            }
        }
        if self.chip.as_ref().is_some_and(|id| !self.deck.items.iter().any(|item| &item.id == id)) {
            self.chip = None;
        }
        self.load_site_icons();
    }

    fn load_site_icons(&mut self) {
        let config = &self.store.config;
        let hosts: Vec<String> = self
            .deck
            .items
            .iter()
            .filter_map(|item| {
                deck::site_host(item).or_else(|| ai::ask_badge(item, config).map(|(h, _)| h.to_string()))
            })
            .collect();
        for host in hosts {
            if !self.site_asked.insert(host.clone()) {
                continue;
            }
            let Some(me) = self.me.clone() else {
                self.site_asked.remove(&host);
                continue;
            };
            std::thread::spawn(move || {
                let Some((pixels, tint)) = suggest::site_icon(&host).and_then(|bytes| png_pixels(&bytes)) else {
                    return;
                };
                me.update(move |s, _| {
                    s.tints.clear();
                    s.icon_tints.insert(format!("site:{host}"), tint);
                    s.site_icons.insert(host, pixels);
                });
            });
        }
    }

    /// Rune made the window: it shows once, far off screen, so Rune's own first showing is
    /// done with; then it's cloaked and put in its place, readied out of sight (in `poll`).
    pub fn window_made(&mut self, hwnd: isize, scale: f32, tx: &mut Tx) {
        self.hwnd = hwnd;
        self.scale = scale;
        if let Some(me) = &self.me {
            me.set_position((-32000, -32000));
            me.show();
        }
        self.booting = Some(Instant::now());
        tx.wake_after(BOOT);
    }

    fn boot(&mut self, tx: &mut Tx) {
        let Some(at) = self.booting else { return };
        if at.elapsed() < BOOT {
            tx.wake_after(BOOT - at.elapsed());
            return;
        }
        self.booting = None;
        crate::window::go(self.hwnd);
        self.place_window();
        self.lay_out();
        // Its first frame drawn now, out of sight, for the hotkey.
        self.out = true;
        self.parked = Some(Instant::now());
        self.shared.showing.store(true, Ordering::Relaxed);
        tx.request_poll();
    }

    /// The launcher's place, as the GPUI Oryx's: on the display Settings → Look names, near its
    /// top and in its middle, or as far from there as it was dragged. The window is held tall
    /// round it, from as high as it may rise to as low as it may reach, so it never moves or
    /// resizes while open; the launcher is drawn inside it and the window is cut to its shapes.
    pub fn place_window(&mut self) {
        if self.hwnd == 0 {
            return;
        }
        let config = &self.store.config;
        reveal::set_gaps(config);
        reveal::set_stick_out((config.stay_open() == "always" || config.open_button()).then(|| config.esc_stick_out()));
        let at = reveal::Place {
            on: reveal::Screen::named(config.show_on()),
            shift: config.side_shift(),
            drop: config.top_shift(),
            width: config.panel_width(),
            zone: config.push_zone() as f32 / 100.0,
        };
        self.panel_width = config.panel_width().max(reveal::WIDTH_MIN);
        let height = self.desired_height();
        let (max_height, spot) = reveal::place_and_show(self.hwnd(), height, at);
        self.max_height = max_height;
        if let Some((window, top)) = spot {
            self.frame = window;
            self.frame_top = top;
        }
        if let Some(spot) = reveal::spot(self.hwnd()) {
            self.window_h = {
                let mut rect = windows::Win32::Foundation::RECT::default();
                // SAFETY: reads the window's own rectangle.
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(self.hwnd(), &mut rect);
                }
                (rect.bottom - rect.top) as f32 / spot.scale
            };
            self.scale = spot.scale;
        }
    }

    pub fn set_me(&mut self, me: AppHandle<State>) {
        self.me = Some(me);
        self.load_site_icons();
    }

    // ---- results ------------------------------------------------------------------------------

    pub fn chip_item(&self) -> Option<&DeckItem> {
        let id = self.chip.as_ref()?;
        self.deck.items.iter().find(|item| &item.id == id)
    }

    pub fn search_index(&self) -> usize {
        self.deck.items.len()
    }

    pub fn is_chosen(&self, index: usize) -> bool {
        match self.deck.items.get(index) {
            Some(item) => self.chip.as_ref() == Some(&item.id),
            None => index == self.search_index() && self.chip.is_none(),
        }
    }

    /// The deck's rows that have items, as item indexes, the Oryx pill first.
    pub fn deck_rows(&self) -> Vec<Vec<usize>> {
        let mut rows: Vec<Vec<usize>> = self.deck.rows().into_iter().filter(|row| !row.is_empty()).collect();
        match rows.first_mut() {
            Some(first) => first.insert(0, self.search_index()),
            None => rows.push(vec![self.search_index()]),
        }
        rows
    }

    pub fn placeholder(&self) -> String {
        match self.chip_item() {
            Some(item) => format!("Text for {}", ai::chip_label(item, &self.store.config)),
            None => PLACEHOLDER.to_string(),
        }
    }

    /// What's typed changed.
    pub fn typed(&mut self) {
        let len = self.query.text.chars().count();
        let added = len >= std::mem::replace(&mut self.typed_len, len);
        self.shared.stir(Stir::Typed(added));
        self.refresh();
    }

    pub fn refresh(&mut self) {
        let query = self.text();
        let config = &self.store.config;
        let every = config.page_popup();
        let website = self.chip_item().filter(|item| item.opens_in_popup(every)).cloned();
        let stale = self.page.as_ref().is_some_and(|(_, typed)| *typed != query);
        self.waits.retain(|(_, w)| !matches!(w, Wait::Page(..)));
        match website {
            Some(item) if !query.is_empty() && (stale || self.page.is_none()) => {
                self.wait(Duration::from_millis(300), Wait::Page(item.id.clone(), query.clone()));
                if self.page.is_some() {
                    return;
                }
            }
            _ if stale => self.close_page(),
            _ => {}
        }
        let config = &self.store.config;
        self.answer = None;
        self.hint = None;
        let mut rows = Vec::new();
        let mut wants_suggestions = false;
        let mut wants_meaning = false;
        if self.chip.is_some() {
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
            let launches = &self.store.launches;
            let count = |i| catalog.entry(i).map_or(0, |e| launches.get(&e.id));
            rows = rank(&query, &catalog.searchable, count).into_iter().map(Row::Entry).collect();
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
        let config = &self.store.config;
        self.waits.retain(|(_, w)| !matches!(w, Wait::Meaning(_) | Wait::Suggest(_)));
        if wants_meaning && meaning::for_apps(&ai::Setup::from(config)).is_some() && self.meaning.0 != query {
            self.wait(Duration::from_millis(250), Wait::Meaning(query.clone()));
        }
        if wants_suggestions && self.suggested_for != query {
            self.wait(Duration::from_millis(200), Wait::Suggest(query.clone()));
        }
        self.selected = None;
        self.update_card(&query);
    }

    fn wait(&mut self, after: Duration, what: Wait) {
        self.waits.retain(|(_, w)| std::mem::discriminant(w) != std::mem::discriminant(&what));
        self.waits.push((Instant::now() + after, what));
    }

    /// Does what's waited for once its moment has come. True when something happened.
    fn run_waits(&mut self, tx: &mut Tx) -> bool {
        let now = Instant::now();
        let (due, later): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.waits).into_iter().partition(|(at, _)| *at <= now);
        self.waits = later;
        if let Some(next) = self.waits.iter().map(|(at, _)| *at).min() {
            tx.wake_after(next.saturating_duration_since(now));
        }
        let query = self.text();
        let mut any = false;
        for (_, what) in due {
            any = true;
            match what {
                Wait::Page(id, typed) => {
                    let shown = self.page.as_ref().is_some_and(|(_, t)| *t == typed);
                    if self.chip.as_ref() == Some(&id)
                        && query == typed
                        && !shown
                        && let Some(item) = self.chip_item().cloned()
                    {
                        self.run_item(item, typed, tx);
                    }
                }
                Wait::Ask(id, typed) => {
                    if self.chip.as_ref() == Some(&id)
                        && query == typed
                        && let Some(item) = self.chip_item().cloned()
                    {
                        self.ask(item, typed);
                    }
                }
                Wait::Card(asked) if asked == query => self.start_card(asked),
                Wait::Suggest(asked) if asked == query => self.fetch_suggestions(asked),
                Wait::Meaning(asked) if asked == query => self.find_by_meaning(asked),
                _ => {}
            }
        }
        any
    }

    fn fetch_suggestions(&mut self, query: String) {
        let Some(me) = self.me.clone() else { return };
        std::thread::spawn(move || {
            let list = suggest::fetch(&query);
            me.update(move |s, _| {
                if s.text() == query {
                    s.suggestions = list;
                    s.suggested_for = query;
                    let selected = s.selected;
                    s.refresh();
                    s.selected = selected;
                }
            });
        });
    }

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
                meaning::document_text(setup, name, &text)
            })
            .collect()
    }

    fn find_by_meaning(&mut self, query: String) {
        let Some(me) = self.me.clone() else { return };
        let setup = ai::Setup::from(&self.store.config);
        let documents = self.meaning_documents(&setup);
        std::thread::spawn(move || {
            let found = match meaning::nearest(&setup, &query, &documents, 4) {
                Ok(found) => found.into_iter().map(|(i, _)| i).collect(),
                Err(err) => {
                    log::warn!("meaning: {err}");
                    Vec::new()
                }
            };
            me.update(move |s, _| {
                if s.text() == query {
                    s.meaning = (query, found);
                    let selected = s.selected;
                    s.refresh();
                    s.selected = selected;
                }
            });
        });
    }

    // ---- the card as you type -------------------------------------------------------------------

    fn update_card(&mut self, query: &str) {
        let config = &self.store.config;
        let mode = config.ai_as_you_type().to_string();
        let wanted = mode != "off"
            && !(ai::stopped() && matches!(mode.as_str(), "answer" | "cited"))
            && self.chip.is_none()
            && self.reply.is_none()
            && self.answer.is_none()
            && self.hint.is_none()
            && oryx_win::answers::worth_answering(query, config.ai_min_words())
            && !(config.ai_only_without_matches() && self.rows.iter().any(|row| matches!(row, Row::Entry(_))));
        self.waits.retain(|(_, w)| !matches!(w, Wait::Card(_)));
        if !wanted {
            self.card = None;
            return;
        }
        if self.card.as_ref().is_some_and(|card| card.query == query) || self.card_dismissed.as_deref() == Some(query) {
            return;
        }
        self.card_dismissed = None;
        // The old card stays until the new one has something, so the window doesn't jump.
        if let Some(card) = &mut self.card {
            card.stale = true;
            card.busy = true;
            card.query = query.to_string();
            card.run = u64::MAX;
        }
        self.wait(CARD_DELAY, Wait::Card(query.to_string()));
    }

    fn start_card(&mut self, query: String) {
        let Some(me) = self.me.clone() else { return };
        let config = &self.store.config;
        let mode = config.ai_as_you_type().to_string();
        let mut setup = ai::Setup::quick(config);
        if mode == "sources" {
            setup.sources = config.sources();
            if kiwix::usable(&setup.sources).is_empty() {
                self.card = None;
                return;
            }
        }
        let (passages, text) = self
            .card
            .take()
            .map(|mut old| (std::mem::take(&mut old.passages), std::mem::take(&mut old.text)))
            .unwrap_or_default();
        let answer = mode == "answer" || mode == "cited";
        self.runs += 1;
        let run = self.runs;
        let stop = Arc::new(AtomicBool::new(false));
        let (thread_stop, asked) = (stop.clone(), query.clone());
        let send = move |event: CardEvent| me.update(move |s, _| s.card_event(run, event));
        send(CardEvent::Started);
        std::thread::spawn(move || {
            if answer {
                let request = ai::Request {
                    question: asked,
                    extra: "Answer in two or three sentences.".into(),
                    earlier: Vec::new(),
                    reading: kiwix::CARD_READ,
                    quick: true,
                };
                ai::ask_with(&setup, &request, thread_stop, |event| match event {
                    ai::Event::Sources(passages) => send(CardEvent::Passages(passages)),
                    ai::Event::Model(id) => send(CardEvent::Model(id)),
                    ai::Event::Piece(oryx_win::ai::Piece::Text(text)) => send(CardEvent::Text(text)),
                    ai::Event::Piece(oryx_win::ai::Piece::Error(err)) => log::warn!("card: {err}"),
                    _ => {}
                });
            } else {
                match kiwix::find(&asked, &setup.sources, kiwix::CARD_READ, meaning::for_sources(&setup)) {
                    Ok(passages) => send(CardEvent::Passages(passages)),
                    Err(err) => log::warn!("kiwix: card: {err}"),
                }
            }
            send(CardEvent::Done);
        });
        let answering = answer && (!passages.is_empty() || !text.is_empty());
        self.card = Some(Card {
            query,
            passages,
            text,
            stale: true,
            busy: true,
            done_at: None,
            answering,
            model: String::new(),
            run,
            stop,
        });
    }

    fn card_event(&mut self, run: u64, event: CardEvent) {
        let mode = self.store.config.ai_as_you_type().to_string();
        let Some(card) = self.card.as_mut().filter(|card| card.run == run) else { return };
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
                card.done_at = Some(Instant::now());
                card.answering = false;
                if card.stale {
                    card.text.clear();
                    card.passages.clear();
                }
            }
        }
    }

    /// Whether the card has anything to show yet.
    pub fn card_shows(&self) -> bool {
        self.reply.is_none()
            && self
                .card
                .as_ref()
                .is_some_and(|card| !card.passages.is_empty() || card.busy || !card.text.is_empty() || card.answering)
    }

    // ---- choosing ----------------------------------------------------------------------------------

    pub fn highlighted(&self) -> Option<usize> {
        self.selected
            .or_else(|| (matches!(self.rows.first(), Some(Row::Entry(_))) && !self.text().is_empty()).then_some(0))
    }

    /// A wheel turn over the deck (`deck`) or the results, while the wheel steps through items
    /// (Settings → Look), as the GPUI Oryx's: turning it towards you moves on an item, the deck as
    /// Tab does, the results as the arrow keys do. A notched wheel moves an item a notch; a free
    /// wheel or a touchpad, one each 40 points. Not taken otherwise, so the results scroll.
    pub fn wheel(&mut self, deck: bool, e: rune::WheelEvent, tx: &mut Tx) -> bool {
        if !self.store.config.wheel_steps() || e.touch {
            return false;
        }
        let delta = if e.dy != 0.0 { e.dy } else { e.dx };
        let steps = if e.notch || !e.precise {
            if delta == 0.0 { 0 } else { -delta.signum() as i32 }
        } else {
            self.wheel_steps.take(-delta, 40.0)
        };
        if steps == 0 {
            return true;
        }
        if deck {
            if self.deck.items.is_empty() {
                return false;
            }
            for _ in 0..steps.unsigned_abs().min(20) {
                self.cycle(steps > 0, tx);
            }
        } else {
            self.move_selection(steps as isize, tx);
        }
        true
    }

    fn move_selection(&mut self, by: isize, tx: &mut Tx) {
        if self.rows.is_empty() {
            return;
        }
        let next = match self.highlighted() {
            Some(at) => (at as isize + by).clamp(0, self.rows.len() as isize - 1) as usize,
            None if by > 0 => 0,
            None => return,
        };
        self.selected = Some(next);
        tx.scroll_into_view(format!("row/{next}"));
    }

    /// Return: the first rule that applies, and exactly one thing.
    pub fn submit(&mut self, tx: &mut Tx) {
        let query = self.text();
        if let Some(reply) = &self.reply
            && reply.question == query
        {
            if reply.done && reply.error.is_none() && !reply.text.trim().is_empty() {
                let text = reply.text.trim().to_string();
                self.handoff(Job::Copy(text), tx);
            }
            return;
        }
        if let Some(item) = self.chip_item().cloned() {
            if !self.loaded {
                self.submit_when_loaded = true;
                return;
            }
            return self.run_item(item, query, tx);
        }
        if let Some(cmd) = shellcmd::bang(&query) {
            if !cmd.is_empty() {
                command::run(cmd.to_string(), self.store.config.shell());
                self.hide(tx);
            }
            return;
        }
        if query.is_empty() {
            return;
        }
        let rates = rates_for(&self.store.config);
        if let Some(answer) = calc::answer(&query).or_else(|| units::convert(&query, rates.as_deref()).map(|c| c.value))
        {
            return self.handoff(Job::Copy(answer), tx);
        }
        if !self.loaded {
            self.submit_when_loaded = true;
            return;
        }
        match self.highlighted() {
            Some(row) => self.open_row(row, tx),
            None => self.send_to_primary(query, tx),
        }
    }

    fn handoff(&mut self, job: Job, tx: &mut Tx) {
        // The share dialog belongs in front, so it opens once the launcher is gone.
        match job {
            Job::Share(text) => {
                self.hide(tx);
                crate::notes::share(text);
            }
            job => {
                handoff::run(job, self.hwnd());
                self.hide(tx);
            }
        }
    }

    fn send_to_primary(&mut self, text: String, tx: &mut Tx) {
        match self.deck.primary() {
            Some(primary) => {
                let item = self.deck.items[primary].clone();
                self.run_item(item, text, tx);
            }
            None => self.status("Add an app to the deck in settings first"),
        }
    }

    pub fn status(&mut self, text: impl Into<String>) {
        self.status = Some((text.into(), Instant::now()));
    }

    pub fn open_row(&mut self, row: usize, tx: &mut Tx) {
        match self.rows.get(row).copied() {
            Some(Row::Entry(index) | Row::Meaning(index)) => {
                let Some(entry) = self.catalog.entry(index).cloned() else { return };
                if entry.open == settings::ORYX_SETTINGS {
                    self.hide(tx);
                    crate::settings::open(None, self.settings_icons());
                } else if let Some(action) = SystemAction::from_open(&entry.open) {
                    handoff::run(Job::System(action), self.hwnd());
                    self.hide(tx);
                } else {
                    launch::open(&entry.open);
                    self.hide(tx);
                }
                self.store.record_launch(&entry.id);
            }
            Some(Row::SearchSettings) => {
                let text = self.text();
                self.handoff(Job::SettingsSearch(text), tx);
            }
            Some(Row::Suggestion(i)) => {
                let Some(text) = self.suggestions.get(i).cloned() else { return };
                self.send_to_primary(text, tx);
            }
            None => {}
        }
    }

    /// Right click on a row, or Ctrl+P: pins the app to the empty launcher's list, or unpins it;
    /// on a suggestion it puts the text in the input to edit.
    pub fn toggle_pin_row(&mut self, row: usize) {
        let index = match self.rows.get(row).copied() {
            Some(Row::Entry(index) | Row::Meaning(index)) => index,
            Some(Row::Suggestion(i)) => {
                let Some(text) = self.suggestions.get(i).cloned() else { return };
                self.set_text(&text);
                return self.typed();
            }
            _ => return,
        };
        let Some(app) = self.catalog.entry(index).cloned() else { return };
        let pinned = self.store.update(|config| config.toggle_pin(&app.id));
        let selected = self.selected;
        if self.text().is_empty() {
            self.refresh();
        } else {
            self.selected = selected;
        }
        self.status(if pinned { format!("Pinned {}", app.name) } else { format!("Unpinned {}", app.name) });
    }

    /// Ctrl+D: adds the highlighted app to the deck, or takes it off.
    fn toggle_deck(&mut self) {
        let Some(row) = self.highlighted() else { return };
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
        self.store.update(|config| config.set_deck(&deck));
        self.status(message);
    }

    // ---- the deck --------------------------------------------------------------------------------

    pub fn set_chip(&mut self, chip: Option<String>) {
        let changed = chip != self.chip;
        if changed && self.pinned {
            self.stash_pin();
        }
        if changed {
            self.pulse_at = Some(Instant::now());
            let tint = chip.as_ref().and_then(|id| self.tint_of(id));
            self.shared.stir(Stir::Switched(!self.cycled_back, tint));
            // The click, on the pill's own note of the tune.
            let count = self.deck.items.len();
            let index = chip.as_ref().and_then(|id| self.deck.items.iter().position(|item| &item.id == id));
            let liquid = self.store.config.goo_physics();
            let physics = liquid.body.physics(liquid.viscosity, liquid.compress);
            let now = self.sound_epoch.elapsed().as_millis() as i64;
            self.sound.switch(index.unwrap_or(0), count, 1.0, None, physics, now);
            let every = self.store.config.page_popup();
            let typed = !self.text().is_empty();
            let next = chip.as_ref().and_then(|id| self.deck.items.iter().find(|item| &item.id == id));
            let pops = next.is_some_and(|item| item.opens_in_popup(every) || item.kind() == Some(ItemKind::Ask));
            if !(typed && pops) {
                self.reply = None;
                self.close_page();
            }
        }
        self.chip = chip;
        self.pinned = self.chip.as_ref().is_some_and(|id| self.pins.contains_key(id));
        if changed && self.pinned {
            self.unstash_pin();
        }
        self.query.focused = true;
        self.refresh();
    }

    /// Pins the chip, or unpins it (a right-click on its pill). Unpinned, what it kept goes
    /// once another item takes the chip, as for any item.
    pub fn toggle_chip_pin(&mut self) {
        let Some(id) = self.chip.clone() else { return };
        self.pinned = !self.pinned;
        if self.pinned {
            self.pins.insert(id, Pin { text: String::new(), reply: None, page: None });
        } else {
            self.pins.remove(&id);
            page::unload(&id);
        }
        self.save_pin();
    }

    /// Puts what the pinned chip shows aside as another item takes the chip: its text, its
    /// answer if finished, and its page, kept loaded out of sight. The input starts empty for
    /// the next item.
    fn stash_pin(&mut self) {
        let Some(id) = self.chip.clone() else { return };
        let text = self.query.text.clone();
        // An answer still coming is asked again on the way back.
        let reply = self.reply.take().filter(|reply| reply.done);
        let page = self.page.take();
        if page.is_some() {
            self.page_placed = None;
            page::park(&id);
        }
        self.pins.insert(id, Pin { text, reply, page });
        self.set_text("");
        self.typed_len = 0;
        self.save_pin();
    }

    /// Brings back what a pinned item kept, now it has the chip again.
    fn unstash_pin(&mut self) {
        let Some(id) = self.chip.clone() else { return };
        let Some(pin) = self.pins.get_mut(&id) else { return };
        let (text, reply, kept) = (pin.text.clone(), pin.reply.take(), pin.page.take());
        if reply.is_some() {
            self.reply = reply;
        }
        if let Some(kept) = kept {
            self.close_page();
            self.reply = None;
            self.page = Some(kept);
            self.page_placed = None;
            page::unpark(&id, self.page_events());
        }
        self.set_text(&text);
        self.typed_len = text.chars().count();
    }

    /// Keeps the pinned items and their text in the settings, and which one has the chip.
    fn save_pin(&mut self) {
        let text = self.query.text.clone();
        let mut pins: Vec<(String, String)> = self
            .pins
            .iter()
            .map(|(id, pin)| {
                let text = if self.chip.as_ref() == Some(id) { text.clone() } else { pin.text.clone() };
                (id.clone(), text)
            })
            .collect();
        pins.sort();
        let shown = self.chip.clone().filter(|_| self.pinned).map(|id| (id, text));
        let config = &self.store.config;
        if config.pinned_chips() != pins || config.pinned_chip() != shown {
            self.store.update(|config| {
                config.set_pinned_chips(&pins);
                config.set_pinned_chip(shown.as_ref().map(|(id, text)| (id.as_str(), text.as_str())));
            });
        }
    }

    /// After a restart, puts the pinned items back with their text, and the one that had the
    /// chip back in it, showing its page or answer again.
    fn restore_pin(&mut self, tx: &mut Tx) {
        if !self.loaded || std::mem::replace(&mut self.pin_restored, true) {
            return;
        }
        let config = &self.store.config;
        let mut pins = config.pinned_chips();
        let shown = config.pinned_chip();
        // Pinned before items had pins of their own.
        if let Some(shown) = shown.clone().filter(|shown| !pins.iter().any(|(id, _)| *id == shown.0)) {
            pins.push(shown);
        }
        for (id, text) in pins {
            if self.deck.items.iter().any(|item| item.id == id) {
                self.pins.insert(id, Pin { text, reply: None, page: None });
            }
        }
        if let Some((id, _)) = shown.filter(|(id, _)| self.pins.contains_key(id)) {
            self.set_chip(Some(id));
            self.preview_chip(tx);
        }
        self.save_pin();
    }

    /// The Oryx pill clicked: the text goes to Oryx's own search again.
    pub fn click_search(&mut self) {
        if self.chip.is_some() {
            self.cycled_back = true;
            self.set_chip(None);
        }
    }

    pub fn click_item(&mut self, index: usize, tx: &mut Tx) {
        let Some(item) = self.deck.items.get(index).cloned() else { return self.click_search() };
        let text = self.text();
        let same = self.chip.as_ref() == Some(&item.id);
        if !self.loaded {
            return self.status("Still reading the app list, try again in a moment");
        }
        let popup = item.opens_in_popup(self.store.config.page_popup());
        let ask = item.kind() == Some(ItemKind::Ask);
        if !text.is_empty() && (popup || ask) && !(same && (self.page.is_some() || self.reply.is_some())) {
            if !same {
                self.cycled_back = self.chosen_index().is_some_and(|i| i > index);
                self.set_chip(Some(item.id.clone()));
            }
            if ask {
                self.ask(item, text);
            } else {
                self.run_item(item, text, tx);
            }
        } else if same || !item.takes_text() || (self.chip.is_none() && !text.is_empty()) {
            self.run_item(item, text, tx);
        } else {
            self.cycled_back = self.chosen_index().is_some_and(|i| i > index);
            self.set_chip(Some(item.id));
        }
    }

    fn chosen_index(&self) -> Option<usize> {
        let id = self.chip.as_ref()?;
        self.deck.items.iter().position(|item| &item.id == id)
    }

    fn click_nth(&mut self, n: usize, tx: &mut Tx) {
        if let Some(&index) = self.deck.ordered().get(n) {
            self.click_item(index, tx);
        }
    }

    /// Tab and Shift+Tab: the text goes to the next or previous deck item.
    fn cycle(&mut self, forward: bool, tx: &mut Tx) {
        let next = self.deck.cycle(self.chosen_index(), forward, true).map(|i| self.deck.items[i].id.clone());
        self.cycled_back = !forward;
        self.set_chip(next);
        self.preview_chip(tx);
    }

    /// Shows what the chosen item gives for the text typed: a website's page at once, an
    /// assistant's answer once Tab rests on it a moment.
    fn preview_chip(&mut self, tx: &mut Tx) {
        let query = self.text();
        let (every, delay) = (self.store.config.page_popup(), self.store.config.ask_delay());
        self.waits.retain(|(_, w)| !matches!(w, Wait::Page(..) | Wait::Ask(..)));
        if query.is_empty() {
            return;
        }
        if let Some(item) = self.chip_item().filter(|item| item.opens_in_popup(every)).cloned() {
            let amazon = handoff::amazon_domain(self.store.config.amazon());
            let url = deck::link_target(&item.template.replace("{amazon}", &amazon), &query);
            if url.is_some_and(|url| self.page.as_ref().is_none_or(|(shown, _)| *shown != url)) {
                self.run_item(item, query, tx);
            }
            return;
        }
        if let Some(item) = self.chip_item().filter(|item| item.kind() == Some(ItemKind::Ask)).cloned() {
            self.wait(Duration::from_millis(delay), Wait::Ask(item.id, query));
        }
    }

    /// Runs a deck item with the text, then hides. What the user can fix here shows in the
    /// status line and keeps the launcher up.
    pub fn run_item(&mut self, item: DeckItem, text: String, tx: &mut Tx) {
        let amazon = handoff::amazon_domain(self.store.config.amazon());
        let job = match item.kind() {
            Some(ItemKind::App) => {
                let Some(app) = self.catalog.by_id(&item.app).cloned() else {
                    return self.status(if item.app.is_empty() {
                        format!("Pick an app for {} in settings", item.label)
                    } else {
                        format!("{} isn't installed", item.label)
                    });
                };
                self.store.record_launch(&app.id);
                if text.is_empty() {
                    Job::Open(app.open.clone())
                } else {
                    let handoffs = deck::app_handoffs(&item, &app.name, &amazon, &text);
                    Job::App { target: Target::of(&app), text, handoffs }
                }
            }
            Some(ItemKind::Link) => match deck::link_target(&item.template.replace("{amazon}", &amazon), &text) {
                Some(url)
                    if item.opens_in_popup(self.store.config.page_popup())
                        && self.page.as_ref().is_none_or(|(shown, _)| *shown != url) =>
                {
                    return self.show_page(url, text, false);
                }
                Some(url) => Job::Open(url),
                None => return self.status(format!("Type something for {}", item.label)),
            },
            Some(ItemKind::Copy) => {
                let value = deck::fill(&item.template, &text);
                if value.is_empty() {
                    return self.status("Type something to copy");
                }
                Job::Copy(value)
            }
            Some(ItemKind::Text) => {
                let value = deck::stored_text(&item, &text);
                match item.then.as_str() {
                    deck::THEN_OPEN => match deck::link_target("", &value) {
                        Some(url) if !(item.template.contains("{q}") && text.is_empty()) => Job::Open(url),
                        _ => return self.status(format!("Type something for {}", item.label)),
                    },
                    deck::THEN_SHARE if value.trim().is_empty() => return self.status("Type something to share"),
                    deck::THEN_SHARE => Job::Share(value),
                    _ if value.is_empty() => return self.status("Type something to copy"),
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
                    return self.status("Type a question");
                }
                return self.ask(item, text);
            }
            Some(ItemKind::Terminal) => {
                let picked = Shell::parse(&item.app).or_else(|| self.store.config.shell());
                Job::Terminal {
                    command: shellcmd::terminal_command(&item.template, &text),
                    shell: command::shell_for(picked),
                }
            }
            Some(ItemKind::Share) => {
                let value = deck::fill(&item.template, &text);
                if value.trim().is_empty() {
                    return self.status("Type something to share");
                }
                Job::Share(value)
            }
            Some(ItemKind::Timer) => {
                let raw = if text.trim().is_empty() { item.template.clone() } else { text.clone() };
                let Some((seconds, words)) = duration::parse_duration(&raw, 60) else {
                    return self.status("Say how long, like 10m or 1h30m");
                };
                if !(1..=24 * 3600).contains(&seconds) {
                    return self.status("A timer can run from 1 second to 24 hours");
                }
                let label = if words.is_empty() { item.label.clone() } else { words };
                timers::start(seconds, label);
                return self.hide(tx);
            }
            None => return self.status(format!("{} has an unknown type \"{}\"", item.label, item.kind)),
        };
        log::info!("deck: {} ({}) with {} characters", item.label, item.kind, text_len(&self.query.text));
        self.handoff(job, tx);
    }

    // ---- answers -------------------------------------------------------------------------------

    /// An Ask item: its answer streams in under the input, and the item stays chosen.
    pub fn ask(&mut self, item: DeckItem, question: String) {
        let Some(me) = self.me.clone() else { return };
        let config = &self.store.config;
        let mut setup = ai::Setup::for_item(config, Some(&item));
        if item.model().is_none()
            && let Some(model) = config.ai_quick_model()
        {
            setup.model = Some(model);
        }
        let mut extra = item.template.clone();
        let next_model = ai::ask_model(&item, config).map(|id| ai::short_name(&id));
        if config.ai_pass_answer()
            && let Some((model, text)) = self.answer_so_far(&question)
            && next_model.as_deref() != Some(model.as_str())
        {
            let passed = oryx_win::answers::passed_answer(&model, &text);
            extra = if extra.trim().is_empty() { passed } else { format!("{}\n\n{passed}", extra.trim()) };
        }
        self.close_page();
        self.runs += 1;
        let run = self.runs;
        let stop = Arc::new(AtomicBool::new(false));
        let (thread_stop, asked) = (stop.clone(), question.clone());
        std::thread::spawn(move || {
            ai::ask(&setup, &asked, &extra, thread_stop, |event| {
                me.update(move |s, _| s.reply_event(run, event));
            });
        });
        if self.chip.as_ref() != Some(&item.id) {
            self.chip = Some(item.id.clone());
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
            run,
            stop,
        });
        self.rows.clear();
        self.answer = None;
        self.status = None;
    }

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

    fn reply_event(&mut self, run: u64, event: ai::Event) {
        let Some(reply) = self.reply.as_mut().filter(|r| r.run == run) else { return };
        match event {
            ai::Event::Waiting(text) => reply.waiting = Some(text),
            ai::Event::Model(id) => reply.model = Some(ai::short_name(&id)),
            ai::Event::Sources(passages) => reply.sources = Some(passages),
            ai::Event::Piece(piece) => match piece {
                oryx_win::ai::Piece::Text(text) => {
                    reply.waiting = None;
                    reply.text.push_str(&text);
                }
                oryx_win::ai::Piece::Thinking(_) => {
                    if reply.text.is_empty() {
                        reply.waiting = Some("Thinking…".into());
                    }
                }
                oryx_win::ai::Piece::Error(error) => {
                    reply.waiting = None;
                    reply.error = Some(error);
                    reply.done = true;
                    reply.done_at = Some(Instant::now());
                }
                oryx_win::ai::Piece::Done => {
                    reply.waiting = None;
                    reply.done = true;
                    reply.done_at = Some(Instant::now());
                    if !reply.text.trim().is_empty() {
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
    }

    /// Ctrl+Return: the answer page, with this answer or the question asked there.
    pub fn open_answers_now(&mut self, tx: &mut Tx) {
        let query = self.text();
        if let Some(reply) = &self.reply
            && reply.question == query
            && reply.done
            && reply.error.is_none()
        {
            let id = reply.conversation.clone();
            self.hide(tx);
            return crate::answers::open(Some(id));
        }
        if query.is_empty() {
            self.hide(tx);
            return crate::answers::open(None);
        }
        if let Some(card) = &self.card
            && self.chip.is_none()
            && card.query == query
            && card.done_at.is_some()
            && !card.stale
            && !card.text.trim().is_empty()
        {
            let id = answers::new_id();
            answers::keep(
                &id,
                oryx_win::answers::Turn {
                    question: query.clone(),
                    answer: card.text.clone(),
                    unchecked: card.passages.is_empty(),
                    sources: card.passages.clone(),
                    model: ai::short_name(&card.model),
                    deep: false,
                },
            );
            self.hide(tx);
            return crate::answers::open(Some(id));
        }
        let setup = ai::Setup::for_item(&self.store.config, self.chip_item());
        let id = answers::new_id();
        answers::ask(setup, id.clone(), query, false);
        self.hide(tx);
        crate::answers::open(Some(id));
    }

    // ---- the page view -------------------------------------------------------------------------

    pub fn show_page(&mut self, url: String, typed: String, local: bool) {
        if !local {
            self.reply = None;
        }
        self.rows.clear();
        self.answer = None;
        self.status = None;
        self.page = Some((url.clone(), typed));
        self.page_placed = None;
        let unplaced = page::Bounds {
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
        let back = crate::view::Palette::of(self).background;
        let to = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let background = (to(back.r), to(back.g), to(back.b), 255);
        page::set_edge_colour(background);
        page::show(self.hwnd, &url, local, unplaced, background, self.page_events());
    }

    /// What the page view tells the launcher.
    fn page_events(&self) -> impl Fn(page::PageEvent) + 'static {
        let me = self.me.clone();
        move |event| {
            let Some(me) = &me else { return };
            me.update(move |s, tx| match event {
                page::PageEvent::Open(url) | page::PageEvent::Failed(url) => s.handoff(Job::Open(url), tx),
                page::PageEvent::OpenBehind(url) => launch::open_behind(&url),
                page::PageEvent::Close => {
                    s.close_page();
                    s.query.focused = true;
                }
            });
        }
    }

    pub fn close_page(&mut self) {
        if self.page.take().is_some() {
            page::close();
        }
        self.page_placed = None;
    }

    // ---- keys ------------------------------------------------------------------------------------

    /// The input's keys, ahead of its own editing. True when taken.
    pub fn key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        match &ev.key {
            Key::Escape => self.dismiss(tx),
            Key::Tab => self.cycle(!ev.mods.shift, tx),
            Key::Up if !self.rows.is_empty() => self.move_selection(-1, tx),
            Key::Down if !self.rows.is_empty() => self.move_selection(1, tx),
            Key::Enter if ev.mods.ctrl => self.open_answers_now(tx),
            Key::Enter if !ev.mods.shift => self.submit(tx),
            Key::Backspace if self.chip.is_some() && self.query.text.is_empty() => {
                self.cycled_back = true;
                self.set_chip(None);
            }
            _ if ev.is_command('p') => {
                if let Some(row) = self.selected.or_else(|| self.highlighted()) {
                    self.toggle_pin_row(row);
                }
            }
            _ if ev.is_command('d') => self.toggle_deck(),
            _ if ev.is_command(',') => {
                self.hide(tx);
                crate::settings::open(None, self.settings_icons());
            }
            _ => {
                let digit = ('1'..='9').find(|&c| ev.is_command(c));
                match digit {
                    Some(c) => self.click_nth(c as usize - '1' as usize, tx),
                    None => return false,
                }
            }
        }
        true
    }

    // ---- frames ----------------------------------------------------------------------------------

    /// The glow for what's going on now.
    fn glow_now(&self) -> Glow {
        let config = &self.store.config;
        let working = |done_at: Option<Instant>, busy: bool, writing: bool| match done_at {
            Some(at) if at.elapsed() < GLOW_END => Some(Glow::Ending(at)),
            Some(_) => None,
            None if writing => Some(Glow::Writing),
            None if busy => Some(Glow::Waiting),
            None => None,
        };
        if let Some(reply) = &self.reply
            && let Some(glow) = working(reply.done_at, !reply.done, !reply.text.is_empty())
        {
            return glow;
        }
        if self.card_shows()
            && let Some(card) = &self.card
            && let Some(glow) = working(card.done_at, card.busy, !card.text.is_empty())
        {
            return glow;
        }
        if self.page.is_some() && page::loading() {
            return Glow::Waiting;
        }
        if let Some(at) = self.pulse_at
            && at.elapsed() < Duration::from_millis(650)
        {
            return Glow::Pulse(at);
        }
        // A pinned item glows all the time it's chosen.
        if self.pinned {
            return Glow::Pinned;
        }
        if self.chip.is_some() && config.glow_style().brightness > 0.0 {
            return Glow::Chosen;
        }
        Glow::Off
    }

    /// The colour of an item's icon, for the glow and the colour poured in on choosing it.
    fn tint_of(&mut self, id: &str) -> Option<[f32; 3]> {
        if let Some(&tint) = self.tints.get(id) {
            return tint;
        }
        let item = self.deck.items.iter().find(|item| item.id == id)?.clone();
        let host =
            deck::site_host(&item).or_else(|| ai::ask_badge(&item, &self.store.config).map(|(h, _)| h.to_string()));
        let tint = deck::icon_app(&item)
            .and_then(|app| self.icon_tints.get(app))
            .or_else(|| host.as_ref().and_then(|h| self.icon_tints.get(&format!("site:{h}"))))
            .copied()
            .flatten();
        self.tints.insert(id.to_string(), tint);
        tint
    }

    /// Hands the goo's painter where everything is now.
    pub fn publish(
        &mut self,
        frame: FrameAt,
        (marks, caret): (Vec<oryx_win::shallows::Mark>, (f32, f32)),
        rim: crate::frame::Rim,
        palette: &crate::view::Palette,
    ) {
        let tint = self.chip.clone().and_then(|id| self.tint_of(&id));
        let config = &self.store.config;
        let glow = self.glow_now();
        self.glow.set(glow);
        self.glow.style = config.glow_style();
        self.glow.on_light = !palette.dark;
        self.glow.tint = tint;
        let screen = self.screen();
        let mut look = self.shared.look.lock().unwrap();
        look.panel = frame.panel;
        look.well = frame.well;
        look.inset = WELL_INSET;
        look.pill = frame.pill;
        look.extra = frame.extra;
        // The tab is the chosen pill's own shape at its top, round as the pill; the frame's other
        // corners nest in the panel's, never rounder than the tab; where the tab meets the frame
        // it bends round the pill beside it, the same gap from it all the way.
        look.round = self.look.pill_round();
        look.radius = (self.corner_radius() - WELL_INSET).clamp(2.0, look.round);
        look.fillet = look.round + PILL_GAP;
        look.pill_height = self.look.pill_height();
        look.slid += std::mem::take(&mut self.slid);
        look.screen = screen;
        look.marks = marks;
        look.caret = caret;
        look.back = [palette.background.r, palette.background.g, palette.background.b];
        look.rim = rim;
        look.glow = self.glow;
    }

    /// The window's top left on the screen, in points.
    fn screen(&self) -> (f32, f32) {
        if self.hwnd == 0 {
            return (0.0, 0.0);
        }
        let mut rect = windows::Win32::Foundation::RECT::default();
        // SAFETY: reads the window's own rectangle.
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(self.hwnd(), &mut rect);
        }
        let scale = self.scale.max(0.5);
        (rect.left as f32 / scale, rect.top as f32 / scale)
    }

    /// The Animation settings as the frame-time governor lets them run now, as the GPUI Oryx's
    /// `governed`: its frame rate and liquid rate, the grid picked for this PC from the liquid's
    /// measured steps (never coarser on a busy PC), and its sparkles.
    fn governed(&mut self, power: oryx_win::frame_gov::Power, hz: i32) -> oryx_win::goo::Physics {
        let mut physics = self.store.config.goo_physics();
        let (fps, detail, rate) = oryx_win::goo::quality_for(&physics, power.mode());
        let mode = fps.map_or(power.mode(), engine::governor::Mode::Custom);
        let detail = detail.round() as i32;
        let rate = rate.round() as i32;
        let key = (detail, rate, power, hz, fps.unwrap_or(0));
        let cells = match self.goo_cells {
            Some((k, cells)) if k == key => cells,
            _ => {
                let goo = self.shared.goo.lock().unwrap();
                if goo.step_ms(engine::governor::CELLS[0]).is_some() {
                    let cells =
                        engine::governor::pick_cells(mode, hz, detail, rate, |c| goo.step_ms(c).unwrap_or(f32::MAX));
                    crate::log::line(&format!(
                        "goo grid: {cells} cells (Liquid detail {detail}, rate {rate}, {power:?}, {mode:?}, {hz} Hz)"
                    ));
                    self.goo_cells = Some((key, cells));
                    cells
                } else {
                    detail
                }
            }
        };
        let base = engine::governor::Base {
            liquid_cells: cells,
            liquid_hz: rate,
            sparkles: 1.0,
            rim_lobes: oryx_win::spring::RIM_LOBES,
        };
        self.gov.set(power, fps, hz, base);
        let plan = self.gov.plan();
        physics.fps = plan.fps as f32;
        physics.rate = plan.liquid_hz as f32;
        physics.detail = cells as f32;
        physics.sparkle_count = (physics.sparkle_count * plan.sparkles).round();
        physics
    }

    /// Each tick: things waited for, the frame rate's brake, and the readied frame's landing.
    /// The frame record, kept always, written once a second.
    fn write_frame_record(&mut self) {
        if self.gov_written.elapsed() < Duration::from_secs(1) {
            return;
        }
        let Some(csv) = self.gov.recorder.take_csv() else { return };
        self.gov_written = Instant::now();
        std::thread::spawn(move || {
            let path = oryx_win::sys::paths::engine_frames();
            if let Some(dir) = path.parent() {
                _ = std::fs::create_dir_all(dir);
            }
            _ = std::fs::write(path, csv);
        });
    }

    /// The engine's debug line (Settings → Animation → Debug), as the GPUI Oryx has it.
    fn engine_debug_line(&self, clock: f64) -> String {
        let mut line = format!("{}   {}", self.gov.line(), self.gov.recorder.countdown(clock));
        let tune = engine::tune::status();
        if !tune.is_empty() && !tune.contains("no file") {
            line = format!("{line}   {tune}");
        }
        format!("{line}   {}", engine::link::status())
    }

    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        self.boot(tx);
        if let Some(at) = self.tighten_at {
            let now = Instant::now();
            if now >= at {
                self.tighten_at = None;
                reveal::tighten(self.hwnd());
            } else {
                tx.wake_after(at - now);
            }
        }
        if !self.fonts {
            self.fonts = true;
            let families = tx.add_font(crate::words::FONT);
            if let Some(family) = families.first() {
                tx.set_font_families(family, "ui-monospace");
            }
        }
        let mut changed = self.run_waits(tx);
        if let Some([energy, fx, fy, curl, shear]) = self.shared.churn.lock().unwrap().take() {
            self.sound.liquid(energy, (fx, fy), curl, shear);
        }
        if let Some((_, at)) = &self.status
            && at.elapsed() >= STATUS_FOR
        {
            self.status = None;
            changed = true;
        }
        let drawn = *self.shared.drawn.lock().unwrap();
        // Shown: the time from the hotkey to its first frame, for the log.
        if let (Some(o), Some(d)) = (self.opened, drawn)
            && d > o
        {
            crate::log::line(&format!(
                "open: first frame {:.1} ms after the hotkey",
                d.duration_since(o).as_secs_f64() * 1000.0
            ));
            self.opened = None;
        }
        // Hidden: once its fresh frame is drawn out of sight, nothing more is drawn.
        if let (Some(p), Some(d)) = (self.parked, drawn)
            && d > p + Duration::from_millis(40)
        {
            self.out = false;
            self.parked = None;
            self.shared.showing.store(false, Ordering::Relaxed);
            self.gov.pause();
        }
        // The deck still sliding up to a new line of the prompt.
        if self.lag_from.is_some() {
            tx.request_poll();
            changed = true;
        }
        if !self.shared.showing.load(Ordering::Relaxed) {
            return changed;
        }
        // The governor's frame rate: one frame each step, never faster.
        let (power, hz) =
            if self.hwnd != 0 { self.power.now(self.hwnd()) } else { (oryx_win::frame_gov::Power::Balanced, 60) };
        let physics = self.governed(power, hz);
        let lobes = self.gov.plan().rim_lobes;
        {
            let mut look = self.shared.look.lock().unwrap();
            look.physics = physics;
            look.lobes = lobes;
        }
        let plan_fps = self.gov.plan().fps.max(24) as f32;
        let step = Duration::from_secs_f32(1.0 / plan_fps);
        *self.shared.step.lock().unwrap() = step;
        let now = Instant::now();
        if let Some(last) = self.last_frame
            && now.duration_since(last) < step
        {
            tx.wake_after(step - now.duration_since(last));
            return changed;
        }
        let work = *self.shared.work_ms.lock().unwrap();
        let liquid = self.shared.goo.lock().unwrap().take_work_ms();
        let clock = self.gov_clock.elapsed().as_secs_f64() * 1000.0;
        self.gov.frame(clock, work, liquid);
        self.last_frame = Some(now);
        self.write_frame_record();
        let line = self.store.config.engine_debug().then(|| self.engine_debug_line(clock));
        let debug_changed = line != self.debug_line;
        self.debug_line = line;
        tx.wake_after(step);
        // The waiting dots step every 400 ms.
        let dots = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() / 400);
        changed | debug_changed | (std::mem::replace(&mut self.dots_at, dots) != dots)
    }
}

/// Where the input's frame is, in window points: the panel's left, top and width, the frame's top
/// and bottom in the panel, the chosen pill (left, right, top), and how much taller the input row
/// is than one line.
pub struct FrameAt {
    pub panel: [f32; 3],
    pub well: (f32, f32),
    pub pill: Option<(f32, f32, f32)>,
    pub extra: f32,
}

/// What the liquid's grid was picked for: Liquid detail, its rate, the power mode, the screen's
/// refresh rate and a set frame rate.
type GridKey = (i32, i32, oryx_win::frame_gov::Power, i32, i32);

fn text_len(text: &str) -> usize {
    text.chars().count()
}
