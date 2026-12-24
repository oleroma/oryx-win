//! The launcher: what it holds and what each key, click and answer does. The same rules as the
//! GPUI Oryx's launcher (`src/win/launcher/`), on Oryx's shared library and its Windows parts
//! (`oryx_win::sys`); how it looks is in `view/`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use oryx_win::answers::CardPhase;
use oryx_win::apps::{AppEntry, Catalog, ListState};
use oryx_win::config::{AiLoad, AsYouType, EscNow, StayOpen};
use oryx_win::deck::{self, Deck, DeckItem, ItemKind, Then};
use oryx_win::icons::IconPixels;
use oryx_win::search::rank;
use oryx_win::shellcmd::{self, Shell};
use oryx_win::sys::catalog::{self, ScanResult};
use oryx_win::sys::handoff::{self, Job, Target};
use oryx_win::sys::page::PageSource;
use oryx_win::sys::reveal;
use oryx_win::sys::{ai, answers, command, kiwix, launch, meaning, page, rates, suggest, timers};
use oryx_win::system::SystemAction;
use oryx_win::{calc, duration, settings, units};
use rune::{AppHandle, Key, KeyEvent, Pixels, TextEdit, Tx};
use windows::Win32::Foundation::HWND;

use crate::frame::{GLOW_END, Glow, GlowState};
use crate::goo::{Shared, Stir};
use crate::store::Store;

mod deck_pills;
mod glow;
mod replies;
mod results;

/// The window's height while it shows only the input, and the results' rows.
pub const INPUT_HEIGHT: f32 = 56.0;
pub const ROW_HEIGHT: f32 = 40.0;
pub const ICON: f32 = 28.0;
pub const LIST_PADDING: f32 = 6.0;
pub const STATUS_HEIGHT: f32 = 30.0;
/// How often the open launcher looks at the settings file for changes another window saved.
const CONFIG_CHECK: Duration = Duration::from_millis(250);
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
    /// Still showing the last question's passages and answer, until the new ones come.
    pub stale: bool,
    pub phase: CardPhase,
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

impl Reply {
    /// Nothing more comes: what was said is kept for the answer page, with what went wrong if it
    /// isn't whole.
    fn finish(&mut self) {
        self.waiting = None;
        self.done = true;
        self.done_at = Some(Instant::now());
        if self.text.trim().is_empty() {
            return;
        }
        let sources = self.sources.clone().unwrap_or_default();
        let turn = oryx_win::answers::Turn {
            question: self.question.clone(),
            answer: self.text.clone(),
            unchecked: sources.is_empty(),
            sources,
            model: self.model.clone().unwrap_or_default(),
            deep: false,
            problem: self.error.clone(),
        };
        answers::keep(&self.conversation, turn);
    }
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
    pub apps: ListState,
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
    pub page_placed: Option<[f32; 8]>,
    /// The display the window was last placed on.
    placed_on: Option<reveal::Display>,
    /// Whether the window is out: on screen, or being readied to come.
    pub out: bool,
    /// When the hotkey asked for it, until its first frame lands; when it was hidden, until
    /// its fresh frame for the next time is drawn.
    opened: Option<Instant>,
    pub parked: Option<Instant>,
    /// Whether the launcher has been in front since it last showed, so another app coming in
    /// front afterwards is a click elsewhere.
    was_front: bool,
    /// The other app's window it stayed open for: asked once a window, as the mouse coming back
    /// to the launcher's display isn't a click elsewhere.
    stayed_for: isize,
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
    /// When the settings file was last looked at for changes, while it shows.
    config_checked: Option<Instant>,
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
        let apps = if cached.is_some() { ListState::Loaded } else { ListState::Loading };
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
            apps,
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
            placed_on: None,
            out: false,
            opened: None,
            parked: None,
            was_front: false,
            stayed_for: 0,
            gov: new_governor(),
            power: oryx_win::sys::power::Watch::default(),
            gov_clock: Instant::now(),
            gov_written: Instant::now(),
            debug_line: None,
            goo_cells: None,
            typed_len: 0,
            last_frame: None,
            config_checked: None,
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

    /// A click elsewhere: once the launcher has been in front since it showed, another app
    /// coming in front hides it, unless Settings → General keeps it open (on Esc or the hotkey
    /// only, or for a click on another display). Oryx's own windows (its settings, the page)
    /// don't count.
    fn follow_front(&mut self, tx: &mut Tx) {
        if !self.out || self.parked.is_some() || self.booting.is_some() || self.hwnd == 0 {
            return;
        }
        if crate::window::front_is_ours() {
            self.was_front = true;
            self.stayed_for = 0;
            return;
        }
        let front = crate::window::front();
        if !self.was_front || front == self.stayed_for {
            return;
        }
        if self.stays_open() {
            self.stayed_for = front;
        } else {
            self.hide(tx);
        }
    }

    /// Whether a click elsewhere leaves the launcher open (Settings → General).
    fn stays_open(&self) -> bool {
        match self.store.config.stay_open() {
            StayOpen::Always | StayOpen::Hotkey => true,
            StayOpen::OtherDisplay => reveal::cursor_on_other_monitor(self.hwnd()),
            StayOpen::Never => false,
        }
    }

    /// The window lost the keyboard: the launcher goes, unless a page has it (a click in the page
    /// takes it) or Settings keeps the launcher open.
    pub fn focus_lost(&mut self, tx: &mut Tx) {
        if self.page.is_none() && !self.stays_open() {
            self.hide(tx);
        }
    }

    /// The hotkey: shows the launcher, or hides it when it shows. Its frame is ready, drawn
    /// while it was away, so it comes in one frame: only the cloak lifts.
    pub fn toggle(&mut self, tx: &mut Tx) {
        if self.out && self.parked.is_none() {
            return self.hide(tx);
        }
        self.show(tx);
    }

    /// Takes in settings another window saved (Settings, the GPUI Oryx).
    fn settings_changed(&mut self) {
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

    pub fn show(&mut self, tx: &mut Tx) {
        let Some(me) = self.me.clone() else { return };
        self.opened = Some(Instant::now());
        self.parked = None;
        self.system_dark = crate::window::system_dark();
        // On another display than it was readied on, or one whose size or scale changed since, it
        // goes there now.
        if self.booting.take().is_some() || reveal::display_for(self.store.config.show_on()) != self.placed_on {
            self.place_window();
        }
        if self.store.reload_if_changed() {
            self.settings_changed();
        }
        self.restore_pin(tx);
        self.out = true;
        self.shared.showing.store(true, Ordering::Relaxed);
        // Esc pressed in another app while it shows closes it, when Settings → General says so.
        oryx_win::sys::shell::set_esc_anywhere(self.store.config.esc_anywhere());
        oryx_win::sys::shell::launcher_shown(true);
        self.was_front = false;
        self.stayed_for = 0;
        self.shared.stir(Stir::Burst);
        self.query.focused = true;
        // It comes first; what it readies for what's typed next follows.
        if self.hwnd != 0 {
            crate::window::come(self.hwnd);
        } else {
            me.show();
        }
        me.focus();
        tx.request_poll();
        self.ready_for_typing();
    }

    /// What the launcher readies once it shows: fresh rates, the AI and the meaning search
    /// looked at or loaded, and the page view warmed for website items.
    fn ready_for_typing(&mut self) {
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
        if config.ai_load() == AiLoad::Show || config.ai_as_you_type().answers() {
            // The popup's model: the launcher's questions go to it.
            ai::preload(ai::Setup::quick(config));
        }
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
        // Hidden in the middle of a drag, nothing else would let the cursor go.
        if let Some(crate::view::Grip::Answer { .. }) = self.grip.take() {
            oryx_win::sys::hold::stop();
        }
        if self.pinned {
            // Pinned: everything stays as it is for the next show; the text is kept for a restart.
            self.save_pin();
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
        self.apps.forget_submit();
        self.waits.clear();
        self.selected = None;
        self.apply_pending(tx);
        self.refresh();
        self.glow = GlowState::new();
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

    /// Esc, as Settings → Look says: the popup (a page, a card, an answer) first, then the
    /// launcher; both at once; or only the popup. A pinned chip keeps its popup: Esc hides the
    /// launcher, unless Esc only closes popups.
    pub fn dismiss(&mut self, tx: &mut Tx) {
        match self.esc_now() {
            EscNow::Nothing => {}
            EscNow::ClosePopup => self.close_popup(),
            EscNow::Hide => self.hide(tx),
        }
    }

    /// What Esc does now.
    fn esc_now(&self) -> EscNow {
        let popup = self.page.is_some() || self.card.is_some() || self.reply.is_some();
        EscNow::of(self.store.config.stay_open(), self.store.config.esc_closes(), self.pinned, popup)
    }

    /// Closes the page, card or answer under the input, and gives the input the keyboard.
    fn close_popup(&mut self) {
        self.close_page();
        if let Some(card) = self.card.take() {
            self.card_dismissed = Some(card.query.clone());
        }
        self.reply = None;
        self.query.focused = true;
    }

    /// Rune made the window: it shows once, far off screen, so Rune's own first showing is
    /// done with; then it's cloaked and put in its place, readied out of sight (in `poll`).
    pub fn window_made(&mut self, hwnd: isize, scale: f32, tx: &mut Tx) {
        self.hwnd = hwnd;
        crate::window::watch_page_mouse(hwnd);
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
        let stick_out = config.stay_open() == StayOpen::Always || config.open_button();
        reveal::set_stick_out(stick_out.then(|| config.esc_stick_out()));
        let at = reveal::Place {
            on: config.show_on(),
            shift: config.side_shift(),
            drop: config.top_shift(),
            width: config.panel_width(),
            zone: config.push_zone() as f32 / 100.0,
        };
        self.panel_width = config.panel_width().max(reveal::WIDTH_MIN);
        let height = self.desired_height();
        let (max_height, spot) = reveal::place_and_show(self.hwnd(), height, at);
        self.max_height = max_height;
        self.placed_on = reveal::display_for(at.on);
        if let Some((window, top)) = spot {
            self.frame = window;
            // As far up as it had risen for the prompt's lines, which are still there.
            self.input_raised = self.input_raised.min(top - window).max(0.0);
            self.frame_top = top - self.input_raised;
            self.max_height += self.input_raised;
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

    /// Hands the goo's painter where everything is now.
    pub fn publish(
        &mut self,
        frame: FrameAt,
        (text, caret): (crate::words::Lying, (f32, f32)),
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
        look.text = text;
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

    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        self.boot(tx);
        self.follow_front(tx);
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
        // Where Esc would do nothing, the app in front keeps it.
        oryx_win::sys::shell::set_esc_acts(self.esc_now() != EscNow::Nothing);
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
        // Settings changed in the Settings window while it shows take effect at once, as Goo
        // lab's do (Olex 2026-12-15: "margins and all other settings ... dont seem to work": they
        // were read only when the launcher opened). Its file is looked at a few times a second.
        if self.config_checked.is_none_or(|at| at.elapsed() >= CONFIG_CHECK) {
            self.config_checked = Some(Instant::now());
            if self.store.reload_if_changed() {
                self.settings_changed();
                self.restore_pin(tx);
                changed = true;
            }
        }
        // The governor's frame rate: one frame each step, never faster.
        let (power, hz) =
            if self.hwnd != 0 { self.power.now(self.hwnd()) } else { (oryx_win::frame_gov::Power::Balanced, 60) };
        let physics = self.governed(power, hz);
        let lobes = self.gov.plan().rim_lobes;
        {
            let mut look = self.shared.look.lock().unwrap();
            look.physics = physics;
            look.engine = self.store.config.engine_vals();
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
