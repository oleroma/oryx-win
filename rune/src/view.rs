//! How the launcher looks: the GPUI Oryx's launcher (`src/win/launcher/render.rs`, `render_launcher`),
//! copied part for part. The window is held tall around the launcher, which is drawn inside it
//! at `State::frame_top`: the move handle and its plate above the panel; the panel, one shape
//! with the popup under it, its deck's strip with the pills, the input's frame (the goo, its tab
//! up to the chosen pill), the results and the status; the answer panel with its handle and
//! plate; the esc and open buttons at the input's ends; the grips along the sides, on the split
//! and on the corners. Everything is placed by the numbers `State::lay_out` works out each frame
//! (`Geo`), from the same shapes (`oryx_win::shape`) and pictures (`oryx_win::raster`, through
//! `chrome.rs`) the GPUI Oryx draws with. The window is cut to the shapes (`reveal::clip`), so
//! the room around them lets the mouse through.

use rune::{
    Color, Cursor, Cx, Drag, El, Icon, KeyEvent, Phase, PointerPress, ScrollSpec, SurfaceFit, TextStyle, Tx,
    WheelEvent, col, el, icon, row, text, text_input,
};
use rune_kit::Kit;
use rune_kit::markdown::Markdown;

use oryx_win::shape::{self, Point};
use oryx_win::sys::reveal;
use oryx_win::sys::{handoff, launch, page};

use crate::chrome;
use crate::launcher::{
    DECK_PADDING, ICON, INPUT_HEIGHT, LIST_PADDING, PILL_GAP, PILL_LABEL_MAX, ROW_HEIGHT, Row, SEARCH_LABEL,
    STATUS_HEIGHT, State, WELL_INSET,
};

/// The handle under the answer that drags its height, as tall as the room over the panel.
pub const HANDLE_HEIGHT: f32 = reveal::MARGIN_TOP;
/// The least room an answer takes.
pub const ANSWER_MIN: f32 = 90.0;
/// Room between the page view and its panel's edge: its border.
const PAGE_INSET: f32 = 1.0;
/// The room between the input's frame and a popup under it: the split's bar with room round it.
pub const SPLIT_ROOM: f32 = 16.0;
const SPLIT_GRIP_WIDTH: f32 = 96.0;
const SPLIT_GRIP_HEIGHT: f32 = 12.0;
/// How wide a handle's plate is.
const PLATE_WIDTH: f32 = 96.0;
/// How wide the grip along each side of the panel is, half outside it.
const SIDE_GRIP: f32 = 6.0;
/// The corners' grips, and the bar drawn along each corner's curve.
const CORNER_GRIP: f32 = 26.0;
const CORNER_MARK_INSET: f32 = 5.0;
const CORNER_MARK_LENGTH: f32 = 18.0;
const CORNER_MARK_WIDTH: f32 = 4.0;
/// Room above and below the prompt's line in the input row.
const INPUT_PAD: f32 = 4.0;
/// Room at the input row's ends, and the least room between a round corner's curve and the text.
const ROW_END_PAD: f32 = 12.0;
const ROW_CLEAR: f32 = 6.0;
/// How deep the deck's shade over the prompt's top is, at least.
const INPUT_SHADE: f32 = 14.0;
/// The deepest the chosen tab's shadow on its neighbours reaches.
const TAB_SHADOW_MAX: f32 = 12.0;
/// How much dimmer each pill further from the chosen tab is, and the dimmest they get.
const PILL_FADE_STEP: f32 = 0.18;
const PILL_FADE_LEAST: f32 = 0.3;
/// How far in the deck's row fades from each end, in pill heights.
const ROW_FADE: f32 = 3.0;
/// How far inside where the row's end fades start its pills are cut.
const FADE_CLEAR: f32 = 3.0;
/// The share of the third pill past the chosen one a long row keeps in view at its right end.
const ROW_PEEK: f32 = 0.34;
/// The least room a side button's label is centred in.
const END_LABEL_MIN: f32 = 28.0;
/// The panels' corners when reset.
pub const PANEL_RADIUS: f32 = 12.0;
/// The room the answer card's passages take, and its answer.
const CARD_SOURCES_HEIGHT: f32 = 132.0;
const CARD_ANSWER_HEIGHT: f32 = 60.0;

/// The launcher's colours: gpui-component's default theme, as the GPUI Oryx has them.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub background: Color,
    pub border: Color,
    pub secondary: Color,
    pub secondary_hover: Color,
    pub muted: Color,
    pub accent: Color,
    pub accent_text: Color,
    pub text: Color,
    pub primary: Color,
    pub primary_text: Color,
    pub danger: Color,
}

const fn hex(rgb: u32) -> Color {
    Color {
        r: ((rgb >> 16) & 0xff) as f32 / 255.0,
        g: ((rgb >> 8) & 0xff) as f32 / 255.0,
        b: (rgb & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

const CLEAR: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
const BLACK: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };

impl Palette {
    pub fn of(s: &State) -> Palette {
        let dark = match s.store.config.theme() {
            "light" => false,
            "dark" => true,
            _ => s.system_dark,
        };
        Palette::new(dark)
    }

    pub fn new(dark: bool) -> Palette {
        if dark {
            Palette {
                dark,
                background: hex(0x0a0a0a),
                border: hex(0x262626),
                secondary: hex(0x262626),
                secondary_hover: hex(0x292929),
                muted: hex(0xa3a3a3),
                accent: hex(0x262626),
                accent_text: hex(0xfafafa),
                text: hex(0xfafafa),
                primary: hex(0xfafafa),
                primary_text: hex(0x171717),
                danger: hex(0xff7369),
            }
        } else {
            Palette {
                dark,
                background: hex(0xffffff),
                border: hex(0xe5e5e5),
                secondary: hex(0xe5e5e5),
                secondary_hover: hex(0xe5e5e5),
                muted: hex(0x737373),
                accent: hex(0xf5f5f5),
                accent_text: hex(0x171717),
                text: hex(0x0a0a0a),
                primary: hex(0x171717),
                primary_text: hex(0xfafafa),
                danger: hex(0xc81e19),
            }
        }
    }

    /// The deck's strip, darker than the frame standing out of it.
    pub fn strip(&self) -> Color {
        let b = self.background;
        let f = |v: f32| if self.dark { v * 0.5 } else { (v - 0.07).max(0.0) };
        Color { r: f(b.r), g: f(b.g), b: f(b.b), a: 1.0 }
    }
}

/// Text sizes: the prompt's (`text_lg`), the rows' (the default), a pill's label and the status
/// (`text_sm`).
pub const INPUT_SIZE: f32 = 18.0;
/// The input's line height, and how big a letter's mark on the liquid is in it (the GPUI Oryx's
/// `INPUT_GLYPH_EM`); at most how many letters lie on it.
const INPUT_LINE: f32 = 28.0;
const INPUT_GLYPH_EM: f32 = 0.72;
/// A wrapping prompt: at most how many lines it follows, how long the deck slides up to a new
/// line, in seconds, and the input row's sizes (`oryx_win::prompt`).
const INPUT_LINES: usize = 60;
const INPUT_SLIDE: f32 = 0.32;
const PROMPT: oryx_win::prompt::Sizes =
    oryx_win::prompt::Sizes { one: INPUT_HEIGHT, line: INPUT_LINE, split_room: SPLIT_ROOM };
/// The prompt's text style.
const INPUT_STYLE: TextStyle = TextStyle::new(INPUT_SIZE, 500.0).lh(INPUT_LINE);
const SHALLOW_MOST_LETTERS: usize = 400;
const BODY: TextStyle = TextStyle::new(16.0, 400.0);
const SMALL: TextStyle = TextStyle::new(14.0, 400.0);
const TINY: TextStyle = TextStyle::new(12.0, 400.0);

/// What's being dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grip {
    /// The handle over the panel: the cursor and the window's left and the launcher's top
    /// where it started.
    /// The handle over the panel: where the cursor and the launcher started, and the popup's
    /// length when moving sets it (Settings → Look).
    Move { from: (f32, f32), left: f32, top: f32, answer: Option<f32> },
    /// A side: the cursor's x, the panel's width and the window's middle where it started.
    Side { from: f32, width: f32, middle: f32, side: f32 },
    /// A corner: where the cursor started, the radius then and which way is in.
    Corner { from: (f32, f32), radius: f32, inward: (f32, f32) },
    /// The answer's handle: where the cursor, the answer's height, the launcher's left and top
    /// and its most height were where it started.
    Answer { from: (f32, f32), height: f32, left: f32, top: f32, max_height: f32 },
    /// The split: the cursor's y, the input row's and the popup's heights where it started.
    Split { from: f32, room: f32, popup: f32 },
}

/// What the mouse is over, for what lights up under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    Move,
    Answer,
    Split,
    Esc,
    Open,
    Corner(usize),
}

/// A deck pill as laid out, in the window's points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pill {
    pub index: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub chosen: bool,
    pub shown: f32,
    /// Where this copy of it starts in its row, round the loop, for the tab to go to it.
    pub copy_x: Option<f32>,
}

/// A side button: its box and outline in the window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Side {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub outline: Vec<Point>,
    pub round: f32,
}

/// Where everything is this frame, in the window's points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Geo {
    pub scale: f32,
    /// The launcher's top in the window.
    pub root: f32,
    /// The panel's left, top and width; its height and the popup's (0 for none); the answer's
    /// with its handle; the launcher's whole height.
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub panel: f32,
    pub popup: f32,
    pub answer: f32,
    pub desired: f32,
    pub radius: f32,
    pub smoothing: f32,
    pub radii: [f32; 4],
    /// The whole shape, panel and popup, in the window.
    pub shape: Vec<Point>,
    pub deck: f32,
    pub split: bool,
    /// In the panel: the input row's top and bottom, the frame's top and bottom.
    pub body_top: f32,
    pub input_bottom: f32,
    pub lift: f32,
    /// How much taller than one line the prompt's field shows, for its lines past the first.
    pub field_extra: f32,
    pub row_pad: (f32, f32),
    pub pills: Vec<Pill>,
    /// The chosen pill's box (left, right, top), in the window.
    pub tab: Option<(f32, f32, f32)>,
    /// Where the pills are cut, and the end fades (left, top, width, height).
    pub cut: (f32, f32),
    pub fades: [Option<(f32, f32, f32, f32)>; 2],
    /// The corners' bars and grips.
    pub marks: [Vec<Point>; 4],
    pub grips: Vec<((f32, f32), usize)>,
    pub esc: Option<Side>,
    pub open: Option<Side>,
    /// The results' top and height.
    pub list: (f32, f32),
    pub match_round: f32,
}

impl Geo {
    fn height(&self) -> f32 {
        if self.popup > 0.0 { self.panel + self.popup } else { self.panel }
    }
}

/// About how tall `text` shows in the answer: lines wrapped at the panel's width.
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

/// The polygon of `shape` from `start` and `segments`, `per` points a curve, moved by `by`.
fn placed(width: f32, height: f32, radii: [f32; 4], smoothing: f32, per: usize, by: (f32, f32)) -> Vec<Point> {
    let (start, segments) = shape::outline_corners(width, height, radii, smoothing);
    shape::points(start, &segments, per).into_iter().map(|(x, y)| (x + by.0, y + by.1)).collect()
}

impl State {
    /// How round the panels' corners are now: as a corner is being dragged, or as set.
    pub fn corner_radius(&self) -> f32 {
        let config = &self.store.config;
        match self.rounding {
            Some(now) => now,
            None if config.bevel_corners() => config.panel_radius(),
            None => self.look.pill_round() + WELL_INSET,
        }
    }

    /// The deck's height above the input, with its padding; nothing without a deck.
    pub fn deck_height(&self) -> f32 {
        if self.deck.items.is_empty() {
            return 0.0;
        }
        self.deck_rows().len() as f32 * self.look.cell_height() + DECK_PADDING * 2.0
    }

    /// The answer card's height now; nothing until it has something to show.
    pub fn card_height(&self) -> f32 {
        if !self.card_shows() {
            return 0.0;
        }
        let Some(card) = &self.card else { return 0.0 };
        let sources = if card.passages.is_empty() { 0.0 } else { CARD_SOURCES_HEIGHT };
        let answer = if card.busy || !card.text.is_empty() || (card.answering && !card.passages.is_empty()) {
            text_height(&card.text).max(CARD_ANSWER_HEIGHT)
        } else {
            0.0
        };
        if sources + answer == 0.0 { 0.0 } else { sources + answer + STATUS_HEIGHT + LIST_PADDING }
    }

    /// Whether a popup shows under the panel, or is about to: an answer, a page, or the card.
    pub fn popup_open(&self) -> bool {
        self.page.is_some() || self.reply.is_some() || self.card_height() > 0.0
    }

    /// The input row's height: the prompt's lines, or the room the split gives it beside a
    /// popup.
    fn input_row(&self) -> f32 {
        self.prompt_rows().row(PROMPT)
    }

    fn prompt_rows(&self) -> oryx_win::prompt::Rows {
        oryx_win::prompt::Rows {
            extra: self.input_extra,
            split: self.split,
            raised: self.input_raised,
            lag: self.input_lag,
        }
    }

    /// The prompt's lines as wrapped in its field: each one's text, at most `INPUT_LINES`.
    fn prompt_lines(&self, width: f32) -> Vec<std::ops::Range<usize>> {
        let text = &self.query.text;
        if let Some((was, at, lines)) = &*self.prompt_cache.borrow()
            && was == text
            && *at == width
        {
            return lines.clone();
        }
        let lines = wrap_prompt(text, width);
        *self.prompt_cache.borrow_mut() = Some((text.clone(), width, lines.clone()));
        lines
    }

    /// The prompt field's width, as last laid out.
    fn field_width(&self) -> f32 {
        (self.geo.width - self.geo.row_pad.0 - self.geo.row_pad.1).max(10.0)
    }

    /// How much taller than one line's the prompt's lines want the input row.
    fn prompt_wanted(&self) -> f32 {
        if !self.store.config.wrap_prompts() || self.query.text.is_empty() || self.geo.width <= 0.0 {
            return 0.0;
        }
        (self.prompt_lines(self.field_width()).len() - 1) as f32 * INPUT_LINE
    }

    /// Gives the input row the room the prompt's text wants in the frame about to be drawn, as
    /// the GPUI Oryx's `follow_prompt`, so the line being typed stays where it is: the
    /// launcher's top goes up by a new line's height and the deck lags as much, sliding up from
    /// where it was, up to the push zone's line near the screen's top; past it the row holds and
    /// the earlier lines go on up under the deck. Beside a popup the row grows the same way and
    /// the popup keeps its size.
    fn follow_prompt(&mut self) {
        use oryx_win::prompt::Rows;
        if let Some((from, since)) = self.lag_from {
            self.input_lag = Rows::slide(from, since.elapsed().as_secs_f32(), INPUT_SLIDE);
            if self.input_lag <= 0.0 {
                self.lag_from = None;
            }
        }
        let mut rows = self.prompt_rows();
        let splitting = matches!(self.grip, Some(Grip::Split { .. }));
        if self.popup_open() {
            rows.open_split(PROMPT);
        } else if !splitting {
            rows.close_split(PROMPT);
        }
        let wanted = self.prompt_wanted();
        let grew = wanted > self.input_wanted + 0.5;
        self.input_wanted = wanted;
        let grow = wanted - rows.room(PROMPT);
        if !self.out || self.grip.is_some() || (rows.split > 0.0 && !grew) || grow.abs() <= 0.5 {
            self.input_capped = grow > 0.5;
        } else {
            let spot = (self.hwnd != 0).then(|| reveal::spot(self.hwnd())).flatten();
            let zone = spot.map(|spot| spot.work_height * self.store.config.push_zone() as f32 / 100.0);
            // Up to the push zone's line, and never past the window's own top.
            let above = zone.map_or(0.0, |zone| {
                (self.frame_top - (zone - reveal::MARGIN_TOP)).min(self.frame_top - self.frame).max(0.0)
            });
            let lag = rows.lag;
            let followed = rows.follow(wanted, above, PROMPT);
            self.input_capped = followed.capped;
            if followed.up != 0.0 {
                self.frame_top -= followed.up;
                if let (Some(spot), Some(zone)) = (spot, zone) {
                    self.max_height = reveal::max_height_for(self.frame_top, spot.work_height, zone);
                }
            }
            if rows.lag != lag {
                self.lag_from = (rows.lag > 0.0).then(|| (rows.lag, std::time::Instant::now()));
            }
        }
        // Each change of the row's room, to tell from the log how a new line was followed.
        let was = (self.input_extra, self.split, self.input_raised, self.input_capped);
        (self.input_extra, self.split, self.input_raised, self.input_lag) =
            (rows.extra, rows.split, rows.raised, rows.lag);
        if was != (rows.extra, rows.split, rows.raised, self.input_capped) || grew {
            crate::log::line(&format!(
                "prompt: wants {wanted}: row +{} split {} raised {} lag {} top {} window {} capped {}",
                rows.extra, rows.split, rows.raised, rows.lag, self.frame_top, self.frame, self.input_capped
            ));
        }
    }

    /// The main panel's height: the deck, the input and the results.
    pub fn panel_height(&self) -> f32 {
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

    /// The answer's height with its handle; nothing without one.
    pub fn answer_height(&self) -> f32 {
        let room = (self.max_height - reveal::MARGIN_TOP - reveal::MARGIN_BOTTOM - self.panel_height()).max(ANSWER_MIN);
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
        if natural <= 0.0 {
            return 0.0;
        }
        let wanted = if self.answer_size > 0.0 { self.answer_size } else { natural };
        wanted.clamp(ANSWER_MIN, room) + HANDLE_HEIGHT
    }

    /// The height the launcher wants for what it shows now.
    pub fn desired_height(&self) -> f32 {
        (reveal::MARGIN_TOP + self.panel_height() + self.answer_height() + reveal::MARGIN_BOTTOM).min(self.max_height)
    }

    /// A deck item's pill width: the icon, and its label as wide as its text up to a limit.
    fn pill_width(&self, index: usize) -> f32 {
        let look = self.look;
        let bare = look.tile + look.room * 2.0;
        if !look.labels {
            return bare;
        }
        let label = crate::words::text_width(&self.pill_label(index), SMALL.size).ceil().min(PILL_LABEL_MAX);
        look.room * 2.0 + look.tile + label + PILL_GAP / 2.0 + look.pill_round()
    }

    /// Lays the launcher out for this frame (see `Geo`), hands the goo its frame and the window
    /// its cut, and puts the page view in its place.
    pub fn lay_out(&mut self) {
        let config = self.store.config.clone();
        reveal::set_gaps(&config);
        reveal::set_stick_out((config.stay_open() == "always" || config.open_button()).then(|| config.esc_stick_out()));
        let margin = reveal::margin();
        let spot = (self.hwnd != 0).then(|| reveal::spot(self.hwnd())).flatten();
        let window_w = spot.map_or(self.panel_width + margin * 2.0, |spot| spot.width);
        let width = (window_w - margin * 2.0).max(1.0);
        // The prompt's lines, and beside a popup the split's room under them for its bar.
        self.follow_prompt();
        let split = self.split > 0.0;
        let split_room = if split { SPLIT_ROOM } else { 0.0 };
        // While the deck slides up to a new line it's drawn that much lower, the input row as
        // much shorter, so the line being typed stays put.
        let lag = self.input_lag;
        let deck = self.deck_height();
        let room = self.max_height - reveal::MARGIN_TOP - reveal::MARGIN_BOTTOM;
        let full = self.panel_height().min(room);
        let answer = self.answer_height();
        let desired = self.desired_height();
        let popup = if answer > 0.0 {
            (desired - reveal::MARGIN_TOP - reveal::MARGIN_BOTTOM - full - HANDLE_HEIGHT).max(0.0)
        } else {
            0.0
        };
        let whole = (full - lag).max(1.0);
        let root = self.frame_top - self.frame;
        let (left, top) = (margin, root + reveal::MARGIN_TOP + lag);
        let radius = self.corner_radius();
        let smoothing = config.panel_smoothing();
        let popup_open = self.popup_open();
        let height = if popup > 0.0 { whole + popup } else { whole };
        let round = radius.min(width.min(height) / 2.0).max(0.0);
        let radii = if popup > 0.0 || !popup_open { [radius; 4] } else { [radius, radius, 0.0, 0.0] };
        let local = placed(width, height, radii, smoothing, 24, (0.0, 0.0));
        let input_row = self.input_row() - lag;
        // Where the side buttons go: one input row tall, ending where the input's frame does.
        let button_top = deck + input_row - INPUT_HEIGHT - if split { SPLIT_ROOM - 1.0 } else { WELL_INSET };
        let body_top = 1.0 + deck;
        let input_bottom = body_top + input_row;
        let well_top = if deck > 0.0 { body_top + PILL_GAP / 2.0 - DECK_PADDING } else { body_top + WELL_INSET };
        let well_bottom = input_bottom - if split { SPLIT_ROOM } else { WELL_INSET + 1.0 };
        let lift =
            ((body_top + WELL_INSET - well_top + if split { 0.0 } else { 1.0 }) / 2.0).floor().clamp(0.0, INPUT_PAD);
        let decked = self.lay_deck(&local, width, (left, top), deck);
        let (marks, grips) = corner_grips(&local, (width, height), config.bevel_corners(), (left, top));
        let outline = (width, height, round, smoothing);
        let (esc, open) = side_buttons(&config, outline, button_top, margin, popup_open, (left, top));
        let status = if self.status.is_some() { STATUS_HEIGHT } else { 0.0 };
        let geo = Geo {
            scale: self.scale.max(0.5),
            root,
            left,
            top,
            width,
            panel: whole,
            popup,
            answer,
            desired,
            radius,
            smoothing,
            radii,
            shape: local.iter().map(|&(x, y)| (x + left, y + top)).collect(),
            deck,
            split,
            body_top,
            input_bottom,
            lift,
            field_extra: (input_row - INPUT_HEIGHT - split_room).max(0.0),
            row_pad: row_pads(&local, width, button_top),
            pills: decked.pills,
            tab: decked.tab,
            cut: decked.cut,
            fades: decked.fades,
            marks,
            grips,
            esc,
            open,
            list: (top + input_bottom, (whole - 1.0 - status - input_bottom).max(0.0)),
            match_round: (radius - LIST_PADDING - 1.0).clamp(4.0, ROW_HEIGHT / 2.0),
        };
        let palette = Palette::of(self);
        let rim = self.rim(&config, &palette, geo.tab.is_some(), (top + body_top, top + well_top), [left, top, left + width, top + height], round);
        let chosen = geo.pills.iter().find(|p| p.chosen).map(|p| p.index);
        let frame = crate::launcher::FrameAt {
            panel: [left, top, width],
            well: (well_top, well_bottom),
            pill: geo.tab,
            extra: input_row - INPUT_HEIGHT,
        };
        self.geo = geo;
        let (marks, caret) = self.shallow_marks(chosen);
        self.publish(frame, (marks, caret), rim, &palette);
        self.clip();
        self.place_page_view();
    }

    /// The input frame's rim: its line, the shade under the input and, with a tab, the shadow
    /// around it. `tops` are the shade's and the frame's tops in the window.
    fn rim(
        &self,
        config: &oryx_win::config::Config,
        palette: &Palette,
        tab: bool,
        (shade_top, well_top): (f32, f32),
        panel: [f32; 4],
        round: f32,
    ) -> crate::frame::Rim {
        crate::frame::Rim {
            line: [palette.border.r, palette.border.g, palette.border.b, 1.0],
            shade: (
                shade_top,
                config.edge_shadow_depth().max(INPUT_SHADE),
                if self.input_capped { 1.0 } else { 0.4 },
            ),
            outer: if tab {
                (well_top, config.edge_shadow().max(0.2), config.edge_shadow_depth().min(TAB_SHADOW_MAX))
            } else {
                (0.0, 0.0, 0.0)
            },
            panel,
            panel_radius: round,
        }
    }

    /// The deck: the chosen pill's row a loop, slid just enough to keep it in view. `at` is the
    /// panel's top left in the window.
    fn lay_deck(&mut self, local: &[Point], width: f32, at: (f32, f32), deck: f32) -> DeckLaid {
        let cell = self.look.cell_height();
        let sizes = DeckSizes {
            widths: (0..=self.deck.items.len()).map(|i| self.pill_width(i)).collect(),
            cell,
            room: width - 2.0 - DECK_PADDING * 2.0,
        };
        let rows = if self.deck.items.is_empty() { Vec::new() } else { self.deck_rows() };
        let chosen_width = rows.iter().flatten().find(|&&i| self.is_chosen(i)).map(|&i| sizes.w(i));
        let laid = self.slide_rows(rows, &sizes);
        let tab_x = laid.iter().find_map(|line| Some(sizes.place(line, line.2?).1));
        let pills_top = 1.0 + DECK_PADDING + PILL_GAP / 2.0;
        let inner = inside(local, width, pills_top, pills_top + laid.len() as f32 * cell - PILL_GAP);
        let (pills, tab) = self.place_pills(&laid, &sizes, tab_x, at);
        // The row fades away into the strip at each end, where the frame ends.
        let fades = if laid.is_empty() {
            [None, None]
        } else {
            let room_left = tab_x.map_or(f32::MAX, |tab_x| (tab_x - chosen_width.unwrap_or(0.0) / 2.0).max(0.0));
            deck_fades(cell, deck, (inner.0, width - inner.1), width, room_left, at)
        };
        DeckLaid { pills, tab, cut: (at.0 + inner.0 + FADE_CLEAR, at.0 + inner.1 - FADE_CLEAR), fades }
    }

    /// Slides the row with the chosen pill round its loop to keep it in view, remembering where
    /// it went; the other rows stay as they are.
    fn slide_rows(&mut self, rows: Vec<Vec<usize>>, sizes: &DeckSizes) -> Vec<DeckLine> {
        let mut view = self.deck_view;
        let tab_was = self.deck_tab_x;
        let mut tab_now = None;
        let mut slid = 0.0;
        let laid = rows
            .into_iter()
            .map(|row| {
                let Some(at) = row.iter().position(|&i| self.is_chosen(i)) else { return (row, 0.0, None) };
                let ws: Vec<f32> = row.iter().map(|&i| sizes.w(i)).collect();
                let Some(l) = oryx_win::deck_row::lay(&ws, at, view, tab_was, sizes.room, ROW_PEEK) else {
                    return (row, 0.0, None);
                };
                view = l.view;
                slid = l.slid;
                tab_now = Some(l.x);
                (l.pills.iter().map(|&k| row[k]).collect(), l.cut, l.chosen)
            })
            .collect();
        self.deck_view = view;
        self.deck_tab_x = tab_now;
        self.slid += slid;
        laid
    }

    /// The deck's pills in the window, and the chosen one's box (left, right, top).
    fn place_pills(
        &self,
        laid: &[DeckLine],
        sizes: &DeckSizes,
        tab_x: Option<f32>,
        (left, top): (f32, f32),
    ) -> (Vec<Pill>, Option<(f32, f32, f32)>) {
        let cell = sizes.cell;
        let mut pills = Vec::new();
        let mut tab = None;
        for (row_index, line) in laid.iter().enumerate() {
            let (row, _, chosen_at) = line;
            let mut lefts = Vec::with_capacity(row.len());
            let mut length = 0.0;
            for &index in row {
                lefts.push(length);
                length += sizes.w(index);
            }
            let start = match chosen_at.and_then(|at| sizes.place(line, at).0) {
                Some(shift) => 1.0 + DECK_PADDING + shift,
                None => 1.0 + DECK_PADDING + ((sizes.room - length) / 2.0).max(0.0),
            };
            let middle = 1.0 + DECK_PADDING + (row_index as f32 + 0.5) * cell;
            for (at, &index) in row.iter().enumerate() {
                let chosen = *chosen_at == Some(at);
                let w = sizes.w(index);
                let centre = start + lefts[at] + w / 2.0;
                let half = w / 2.0 - PILL_GAP / 2.0;
                let ptop = middle - cell / 2.0 + PILL_GAP / 2.0;
                if chosen {
                    tab = Some((left + centre - half, left + centre + half, top + ptop));
                }
                let near_tab = tab_x.map_or(1.0, |tab_x| {
                    let away = match chosen_at {
                        Some(c) => (at.abs_diff(*c).max(1) - 1) as f32,
                        None => ((centre - tab_x).abs() / cell).round().max(1.0) - 1.0,
                    };
                    (1.0 - PILL_FADE_STEP * away).max(PILL_FADE_LEAST)
                });
                pills.push(Pill {
                    index,
                    x: left + centre - half,
                    y: top + ptop,
                    w: half * 2.0,
                    h: cell - PILL_GAP,
                    chosen,
                    shown: if chosen { 1.0 } else { near_tab },
                    copy_x: chosen_at.is_some().then_some(start - 1.0 - DECK_PADDING + lefts[at]),
                });
            }
        }
        (pills, tab)
    }

    /// Cuts the window to the panels' shapes, keeping the side buttons and the launcher's box.
    fn clip(&mut self) {
        if self.hwnd == 0 || self.booting.is_some() {
            return;
        }
        let g = &self.geo;
        let mut parts = vec![reveal::Clipped {
            left: g.left,
            top: g.top,
            width: g.width,
            height: g.panel,
            outline: shape::band(&g.shape, g.top, g.top + g.panel),
        }];
        if g.popup > 0.0 {
            let from = g.top + g.panel;
            parts.push(reveal::Clipped {
                left: g.left,
                top: from,
                width: g.width,
                height: g.popup,
                outline: shape::band(&g.shape, from, g.top + g.height()),
            });
        }
        let keep: Vec<Vec<Point>> = g.esc.iter().chain(&g.open).map(|side| side.outline.clone()).collect();
        let span = (g.root, g.root + g.desired);
        if reveal::clip(self.hwnd(), &parts, &keep, span) {
            self.tighten_at =
                Some(std::time::Instant::now() + reveal::CLIP_SETTLE + std::time::Duration::from_millis(10));
        }
    }

    /// The page view goes exactly where the answer panel's inside is.
    fn place_page_view(&mut self) {
        if self.page.is_none() {
            return;
        }
        // A narrow popup asks sites for their phone pages, if set to.
        page::set_width(self.geo.width, self.store.config.mobile_below() as f32);
        let g = &self.geo;
        let s = g.scale;
        let (x, y, w, h) = (g.left + 1.0, g.top + g.panel, g.width - 2.0, (g.popup - 1.0).max(1.0));
        let bars = [&g.marks[3], &g.marks[2]].map(|bar| match bar.as_slice() {
            [first, .., last] => {
                let to = |p: Point| ((p.0 - x) * s, (p.1 - y) * s);
                let (a, b, c) = (to(*first), to(bar[bar.len() / 2]), to(*last));
                [a.0, a.1, b.0, b.1, c.0, c.1, CORNER_MARK_WIDTH / 2.0 * s]
            }
            _ => [0.0; 7],
        });
        let bounds = page::Bounds {
            x: x * s,
            y: y * s,
            width: w * s,
            height: h * s,
            radii: g.radii.map(|r| (r - PAGE_INSET).max(0.0) * s),
            smoothing: g.smoothing,
            shape_top: (g.panel - PAGE_INSET) * s,
            shape_height: (g.height() - PAGE_INSET * 2.0) * s,
            holes: bars,
        };
        let key = [x, y, w, h, g.radius, g.smoothing, g.panel];
        if self.page_placed != Some(key) {
            self.page_placed = Some(key);
            page::place(bounds);
        }
    }

    /// What lies on the liquid, for Shallows, in window points, as the GPUI Oryx's
    /// `shallow_marks`: the letters typed (where the input sets them) and the chosen tab's icon and
    /// label (where its pill sets them); and where the caret is.
    fn shallow_marks(&self, chosen: Option<usize>) -> (Vec<oryx_win::shallows::Mark>, (f32, f32)) {
        use oryx_win::shallows::{Mark, glyph};
        let g = &self.geo;
        let x = g.left + g.row_pad.0;
        // The typed line is the last, at the row's bottom; the earlier ones above it, as far
        // as the field shows them.
        let bottom = g.top + g.body_top + INPUT_HEIGHT / 2.0 - g.lift + g.field_extra;
        let text = &self.query.text;
        let lines = if g.field_extra > 0.0 || text.contains('\n') {
            self.prompt_lines(self.field_width())
        } else {
            std::iter::once(0..text.len()).collect()
        };
        let last = lines.last().cloned().unwrap_or(0..0);
        let caret = (x + crate::words::text_width(&text[last], INPUT_SIZE), bottom);
        let mut marks = Vec::new();
        if self.store.config.goo_physics().shallow >= 1.0 {
            return (marks, caret);
        }
        let size = INPUT_LINE * INPUT_GLYPH_EM;
        let shown = (g.field_extra / INPUT_LINE).round() as usize + 1;
        let mut left_to_lay = SHALLOW_MOST_LETTERS;
        for (n, range) in lines.iter().rev().take(shown).enumerate() {
            let middle = bottom - n as f32 * INPUT_LINE;
            for (ch, left, right) in crate::words::letters(&text[range.clone()], INPUT_SIZE) {
                if left_to_lay == 0 {
                    break;
                }
                left_to_lay -= 1;
                if !ch.is_whitespace() {
                    marks.extend(glyph(ch, x + left, x + right, middle, size));
                }
            }
        }
        if let Some((left, right, top)) = g.tab {
            let look = self.look;
            let middle = top + look.pill_height() / 2.0;
            let icon = left + look.room - PILL_GAP / 2.0;
            let half = look.tile / 2.0;
            marks.push(Mark {
                left: icon,
                top: middle - half,
                right: icon + look.tile,
                bottom: middle + half,
                round: look.tile_round(),
            });
            if look.labels {
                let label = chosen.map_or_else(|| SEARCH_LABEL.to_string(), |i| self.pill_label(i));
                let end = right - (look.room - PILL_GAP / 2.0);
                let from = icon + look.tile + look.room;
                for (ch, l, r) in crate::words::letters(&label, SMALL.size) {
                    if from + r > end {
                        break;
                    }
                    marks.extend(glyph(ch, from + l, from + r, middle, SMALL.size));
                }
            }
        }
        (marks, caret)
    }

    pub fn pill_label(&self, index: usize) -> String {
        match self.deck.items.get(index) {
            Some(item) => oryx_win::sys::ai::chip_label(item, &self.store.config),
            None => SEARCH_LABEL.to_string(),
        }
    }
}

/// A deck row as laid: its pills, how far it's cut at the left, and which of them is chosen.
type DeckLine = (Vec<usize>, f32, Option<usize>);

/// The deck laid out for `Geo`.
struct DeckLaid {
    pills: Vec<Pill>,
    tab: Option<(f32, f32, f32)>,
    cut: (f32, f32),
    fades: [Option<(f32, f32, f32, f32)>; 2],
}

/// The deck's pill widths, its cell height and the room a row has.
struct DeckSizes {
    widths: Vec<f32>,
    cell: f32,
    room: f32,
}

impl DeckSizes {
    fn w(&self, index: usize) -> f32 {
        self.widths.get(index).copied().unwrap_or(self.cell)
    }

    /// Where `line`'s pill `at` sits: its row's shift (none for a centred row) and its centre.
    fn place(&self, (row, cut, chosen): &DeckLine, at: usize) -> (Option<f32>, f32) {
        let length: f32 = row.iter().map(|&i| self.w(i)).sum();
        let before: f32 = row[..at].iter().map(|&i| self.w(i)).sum();
        let half = self.w(row[at]) / 2.0;
        if chosen.is_none() && length <= self.room + 0.5 {
            return (None, 1.0 + DECK_PADDING + ((self.room - length) / 2.0).max(0.0) + before + half);
        }
        (Some(-cut), 1.0 + DECK_PADDING + before + half - cut)
    }
}

/// How far the shape's sides are in between two heights in the panel, inside its border.
fn inside(local: &[Point], width: f32, from: f32, to: f32) -> (f32, f32) {
    let (l, r) = (0..=8).fold((0.0f32, width), |(l, r), i| match shape::span_at(local, from + (to - from) * i as f32 / 8.0) {
        Some((a, b)) => (l.max(a), r.min(b)),
        None => (l, r),
    });
    (l + 1.0, r - 1.0)
}

/// How far the input row's contents keep from the shape's sides, left and right.
fn row_pads(local: &[Point], width: f32, button_top: f32) -> (f32, f32) {
    (0..=8).fold((ROW_END_PAD, ROW_END_PAD), |(l, r), i| {
        let y = button_top + INPUT_HEIGHT * i as f32 / 8.0;
        match shape::span_at(local, y) {
            Some((a, b)) => (l.max(a + ROW_CLEAR), r.max(width - b + ROW_CLEAR)),
            None => (l, r),
        }
    })
}

/// The fades at the deck row's ends (left, top, width, height), where the frame ends: `ends`
/// are how far the shape is in at each side, `room_left` how much room the left one has before
/// the chosen pill.
fn deck_fades(
    cell: f32,
    deck: f32,
    (fl, fr): (f32, f32),
    width: f32,
    room_left: f32,
    (left, top): (f32, f32),
) -> [Option<(f32, f32, f32, f32)>; 2] {
    let (ftop, fh) =
        (top + 1.0 + DECK_PADDING + PILL_GAP / 2.0, deck - (DECK_PADDING + PILL_GAP / 2.0) * 2.0);
    let lw = (cell * ROW_FADE).min(room_left - fl).max(0.0);
    let rw = cell * ROW_FADE;
    [(lw > 0.0).then_some((left + 1.0 + fl, ftop, lw, fh)), Some((left + 1.0 + width - 2.0 - fr - rw, ftop, rw, fh))]
}

/// The corners' bars and grips, in the window: only corners rounded by hand have them.
fn corner_grips(
    local: &[Point],
    (width, height): (f32, f32),
    bevel: bool,
    (left, top): (f32, f32),
) -> ([Vec<Point>; 4], Vec<(Point, usize)>) {
    if !bevel {
        return (Default::default(), Vec::new());
    }
    let bars = shape::corner_marks(local, width, height, CORNER_MARK_INSET, CORNER_MARK_LENGTH);
    let mut grips: Vec<(Point, usize)> = Vec::new();
    for (corner, bar) in bars.iter().enumerate() {
        if bar.len() < 2 {
            let point = [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)][corner];
            let inward = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)][corner];
            grips.push(((point.0 + inward.0 * CORNER_GRIP / 4.0, point.1 + inward.1 * CORNER_GRIP / 4.0), corner));
            continue;
        }
        for &point in bar {
            let far = grips.iter().rev().find(|(_, c)| *c == corner).is_none_or(|&((x, y), _)| {
                ((x - point.0).powi(2) + (y - point.1).powi(2)).sqrt() >= CORNER_GRIP * 0.4
            });
            if far || Some(&point) == bar.last() {
                grips.push((point, corner));
            }
        }
    }
    let marks = bars.map(|bar| bar.into_iter().map(|(x, y)| (x + left, y + top)).collect::<Vec<_>>());
    let grips = grips.into_iter().map(|((x, y), c)| ((x + left, y + top), c)).collect();
    (marks, grips)
}

/// The esc and open buttons at the input row's ends, when they show.
fn side_buttons(
    config: &oryx_win::config::Config,
    outline: (f32, f32, f32, f32),
    button_top: f32,
    margin: f32,
    popup_open: bool,
    (left, top): (f32, f32),
) -> (Option<Side>, Option<Side>) {
    let stick = config.esc_stick_out().min(margin - reveal::button_gap());
    let side_round = (INPUT_HEIGHT / 2.0).min(config.side_button_radius());
    let piece = |right: bool| {
        side_piece(outline, button_top, right, stick, side_round, config.corner_smoothing()).map(|(l, t, w, h, polygon)| {
            Side {
                left: left + l,
                top: top + t,
                width: w,
                height: h,
                outline: polygon.into_iter().map(|(x, y)| (x + left + l, y + top + t)).collect(),
                round: side_round,
            }
        })
    };
    let esc = (config.stay_open() == "always").then(|| piece(false)).flatten();
    let open = (config.open_button() && popup_open).then(|| piece(true)).flatten();
    (esc, open)
}

/// A side button's place and shape: esc and open are the two ends of one pill as tall as the
/// input's first line and wider than the panel, with the panel's shape, grown by the gap, cut out
/// of it. Its left and top in the panel, its size, and its outline from its own top left.
fn side_piece(
    (w, h, r, outline_smoothing): (f32, f32, f32, f32),
    top: f32,
    right: bool,
    stick: f32,
    round: f32,
    smoothing: f32,
) -> Option<(f32, f32, f32, f32, Vec<Point>)> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let gap = reveal::button_gap();
    let tall = INPUT_HEIGHT;
    let (start, segments) = shape::outline(w + gap * 2.0, h + gap * 2.0, r + gap.max(0.0), outline_smoothing);
    let grown: Vec<Point> = shape::points(start, &segments, 32).into_iter().map(|(x, y)| (x - gap, y - gap)).collect();
    let (from, to) = (0..=8)
        .filter_map(|i| shape::span_at(&grown, top + tall * i as f32 / 8.0))
        .fold(None, |all: Option<(f32, f32)>, (a, b)| Some(all.map_or((a, b), |(x, y)| (x.min(a), y.max(b)))))
        .unwrap_or((-gap, w + gap));
    let (start, segments) = shape::outline(to - from + stick * 2.0, tall, round, smoothing);
    let pill: Vec<Point> =
        shape::points(start, &segments, 16).into_iter().map(|(x, y)| (x + from - stick, y + top)).collect();
    let (mut outer, mut inner) = (Vec::new(), Vec::new());
    let steps = (tall * 4.0).ceil() as usize;
    for step in 0..=steps {
        let y = top + tall * step as f32 / steps as f32;
        let Some((pill_left, pill_right)) = shape::span_at(&pill, y) else { continue };
        let Some((cut_left, cut_right)) = shape::span_at(&grown, y) else { continue };
        let (a, b) = if right { (cut_right, pill_right) } else { (pill_left, cut_left) };
        if b - a > 0.5 {
            if right {
                inner.push((a, y));
                outer.push((b, y));
            } else {
                outer.push((a, y));
                inner.push((b, y));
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
    Some((left, top, right_edge - left, tall, polygon))
}

// ---- icons -------------------------------------------------------------------------------------

/// Lucide's log-out, as the GPUI Oryx's esc button has it.
static LOG_OUT: Icon = Icon {
    name: "oryx-log-out",
    view: 24.0,
    body: r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m16 17 5-5-5-5"/><path d="M21 12H9"/><path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4"/></g>"#,
};
/// Lucide's external-link, for opening the page in the browser.
static EXTERNAL_LINK: Icon = Icon {
    name: "oryx-external-link",
    view: 24.0,
    body: r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M15 3h6v6"/><path d="M10 14 21 3"/><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/></g>"#,
};
/// Lucide's maximize, for opening the answer in the answer window.
static MAXIMIZE: Icon = Icon {
    name: "oryx-maximize",
    view: 24.0,
    body: r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M8 3H5a2 2 0 0 0-2 2v3"/><path d="M21 8V5a2 2 0 0 0-2-2h-3"/><path d="M3 16v3a2 2 0 0 0 2 2h3"/><path d="M16 21h3a2 2 0 0 0 2-2v-3"/></g>"#,
};

/// Oryx's own icon, for the Oryx pill.
fn search_icon() -> &'static rune::Pixels {
    static ICON: std::sync::OnceLock<rune::Pixels> = std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        crate::launcher::png_pixels(include_bytes!("../../assets/oryx-128.png"))
            .map(|(pixels, _)| pixels)
            .unwrap_or_default()
    })
}

// ---- the parts -----------------------------------------------------------------------------------

/// What an element under the mouse lights: `over` while the pointer is in it.
fn hover(e: El, over: Over) -> El {
    e.on_hover_change(move |s: &mut State, inside: bool, _: &mut Tx| {
        if inside {
            s.over = Some(over);
        } else if s.over == Some(over) {
            s.over = None;
        }
    })
}

/// A handle's bar, 48 by 4, lighter while its handle is under the mouse.
fn bar(x: f32, y: f32, lit: bool, p: &Palette) -> El {
    el().absolute(x, y).size(48.0, 4.0).radius(2.0).fill(if lit { p.muted } else { p.border })
}

/// A handle's plate: a half pill `radii`, `PLATE_WIDTH` wide, its flat side toward the panel.
fn plate(s: &State, p: &Palette, at: (f32, f32), radii: [f32; 4]) -> Vec<El> {
    let config = &s.store.config;
    if !config.handle_plates() {
        return Vec::new();
    }
    let h = reveal::MARGIN_TOP - reveal::handle_gap();
    let radii = radii.map(|r| r.min(config.side_button_radius()));
    chrome::surface(
        &s.pics,
        (at.0, at.1, PLATE_WIDTH, h),
        (radii, config.corner_smoothing()),
        (p.background, Some(p.border)),
        s.geo.scale,
        (0.0, 0.0),
    )
}

/// The handle over the panel: dragging it moves the launcher; a double click puts it back.
fn move_handle(s: &State, p: &Palette, out: &mut Vec<El>) {
    let g = &s.geo;
    let lit = s.over == Some(Over::Move) || matches!(s.grip, Some(Grip::Move { .. }));
    let middle = g.left + g.width / 2.0;
    if s.store.config.handle_plates() {
        let h = reveal::MARGIN_TOP - reveal::handle_gap();
        out.extend(plate(s, p, (middle - PLATE_WIDTH / 2.0, g.root), [f32::MAX, f32::MAX, 0.0, 0.0]));
        out.push(bar(middle - 24.0, g.root + (h - 4.0) / 2.0, lit, p));
    } else {
        out.push(bar(middle - 24.0, g.root + (reveal::MARGIN_TOP - 4.0) / 2.0, lit, p));
    }
    let grip = el()
        .key("move-handle")
        .absolute(g.left, g.root)
        .size(g.width, reveal::MARGIN_TOP)
        .cursor(Cursor::Grab)
        .on_drag(|s: &mut State, d: &mut Drag, tx: &mut Tx| s.drag_move(d, tx));
    out.push(hover(grip, Over::Move));
}

/// The deck's pills, but the chosen one: filled, faded further from the tab, cut short of the
/// panel's curve.
fn deck_pills(s: &State, p: &Palette, out: &mut Vec<El>) {
    let g = &s.geo;
    if g.pills.is_empty() {
        return;
    }
    let (cl, cr) = g.cut;
    let (ct, ch) = (g.top + 1.0, g.deck);
    let mut holder = el().absolute(cl, ct).size((cr - cl).max(0.0), ch).clip_rounded(0.0);
    for pill in g.pills.iter().filter(|pill| !pill.chosen) {
        for image in chrome::surface(
            &s.pics,
            (pill.x, pill.y, pill.w, pill.h),
            ([s.look.pill_round(); 4], s.store.config.tile_smoothing()),
            (p.secondary, None),
            g.scale,
            (cl, ct),
        ) {
            holder = holder.child(image.opacity(pill.shown));
        }
        if let Some(halo) = pin_halo(s, pill, (cl, ct)) {
            holder = holder.child(halo.opacity(pill.shown));
        }
        holder = holder.child(pill_face(s, p, pill, (cl, ct)).opacity(pill.shown));
    }
    out.push(holder.on_wheel(|s: &mut State, e: WheelEvent, tx: &mut Tx| s.wheel(true, e, tx)));
    for (fade, from_left) in g.fades.iter().zip([true, false]) {
        if let Some(bounds) = fade
            && let Some(e) = chrome::fade(&s.pics, *bounds, p.strip(), from_left, g.scale)
        {
            out.push(e);
        }
    }
}

/// Neon light inside a pinned pill that isn't chosen, where something is kept going, as the
/// tab's own glow is: the GPUI Oryx's halo, standing still.
fn pin_halo(s: &State, pill: &Pill, origin: (f32, f32)) -> Option<El> {
    let item = s.deck.items.get(pill.index)?;
    if !s.pins.contains_key(&item.id) {
        return None;
    }
    let layers = oryx_win::glow::layers(oryx_win::glow::Light::Writing, 0.0, PIN_HALO, s.store.config.glow_style());
    if layers.is_empty() {
        return None;
    }
    let halo = layers.into_iter().fold(
        el().absolute(pill.x - origin.0, pill.y - origin.1).size(pill.w, pill.h).radius(s.look.pill_round()),
        |halo, layer| {
            let [r, g, b, a] = layer.color;
            halo.box_shadow(rune::Shadow {
                x: layer.offset[0],
                y: layer.offset[1],
                blur: layer.blur,
                spread: layer.spread,
                color: Color { r, g, b, a },
                inset: true,
            })
        },
    );
    Some(halo)
}

/// How far the mouse goes sideways before an answer's drag moves the launcher with it.
const SIDE_SLACK: f32 = 16.0;

/// How bright the light inside pinned pills is.
const PIN_HALO: f32 = 0.5;

/// A pill's face: its icon and its label, clicked to choose it; placed in a parent at `origin`.
fn pill_face(s: &State, p: &Palette, pill: &Pill, origin: (f32, f32)) -> El {
    let look = s.look;
    let index = pill.index;
    let icon = if index == s.search_index() {
        el().size(look.tile, look.tile).pixels_fit(search_icon(), SurfaceFit::Fit)
    } else {
        item_icon(s, p, index)
    };
    let mut body = row()
        .absolute(pill.x - origin.0, pill.y - origin.1)
        .size(pill.w, pill.h)
        .px(look.room - PILL_GAP / 2.0)
        .py(0.0)
        .gap(look.room)
        .items_center()
        .child(icon);
    if look.labels {
        body = body.child(text(s.pill_label(index)).font(SMALL).color(p.text).truncate().grow(1.0));
    } else {
        body = body.help(s.pill_label(index));
    }
    if pill.shown > 0.05 {
        let copy_x = pill.copy_x;
        body = body
            .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                if copy_x.is_some() {
                    s.deck_tab_x = copy_x;
                }
                if index == s.search_index() {
                    s.click_search();
                } else {
                    s.click_item(index, tx);
                }
            })
            .on_secondary_press(move |s: &mut State, _: PointerPress, _: &mut Tx| {
                // On the chosen pill it pins it; elsewhere it edits the item. The Oryx pill
                // isn't an item: nothing to pin or edit.
                if index == s.search_index() {
                } else if s.is_chosen(index) {
                    s.toggle_chip_pin();
                } else {
                    let item = s.deck.items.get(index).map(|item| item.id.clone());
                    crate::settings::open(item, s.settings_icons());
                }
            });
    }
    body
}

/// A deck item's icon on its rounded tile: the app's, the site's, or its glyph; an Ask item's
/// model version on a badge.
fn item_icon(s: &State, p: &Palette, index: usize) -> El {
    let look = s.look;
    let size = look.tile;
    let Some(item) = s.deck.items.get(index) else { return el().size(size, size) };
    let config = &s.store.config;
    let file = oryx_win::deck::icon_file(item).and_then(crate::file_icon::get);
    let app = file.as_ref().or_else(|| oryx_win::deck::icon_app(item).and_then(|app| s.icons.get(app)));
    let site = oryx_win::deck::site_host(item).and_then(|host| s.site_icons.get(&host));
    let badge = oryx_win::sys::ai::ask_badge(item, config);
    let ask = badge.as_ref().and_then(|(host, _)| s.site_icons.get(*host));
    let mut tile = el().size(size, size).radius(look.tile_round()).fill(p.border).center();
    tile = if let Some(pixels) = app {
        tile.child(el().size(size * 0.7, size * 0.7).pixels_fit(pixels, SurfaceFit::Fit))
    } else if let Some(pixels) = site.or(ask) {
        tile.child(el().size(size * 0.6, size * 0.6).pixels_fit(pixels, SurfaceFit::Fit))
    } else {
        tile.child(text(oryx_win::deck::glyph(item)).font(TextStyle::new(size * 0.5, 400.0)).color(p.text))
    };
    let icon = match badge {
        Some((_, version)) if !version.is_empty() => {
            let lh = (size * 0.4).max(10.0);
            el().size(size, size).child(tile).child(
                el().absolute(size - 14.0, size - lh + 3.0).px(3.0).py(0.0).radius(4.0).fill(p.primary).child(
                    text(version.to_string())
                        .font(TextStyle::new((size * 0.3).max(8.0), 400.0).lh(lh))
                        .color(p.primary_text),
                ),
            )
        }
        _ => tile,
    };
    if !s.pins.contains_key(&item.id) {
        return icon;
    }
    // A pin on its top-right corner: a pinned item, kept as it was left.
    let pin = (size * 0.42).max(12.0);
    el().size(size, size).child(icon).child(
        el().absolute(size - pin * 0.7, -pin * 0.3)
            .size(pin, pin)
            .radius(pin / 2.0)
            .fill(p.background)
            .border(1.0, p.border)
            .center()
            .child(text("📌").font(TextStyle::new(pin * 0.62, 400.0).lh(pin))),
    )
}

/// The input's line: the prompt, and the answer as you type after its text or at its end.
fn input(s: &State, p: &Palette, out: &mut Vec<El>) {
    let g = &s.geo;
    let line = INPUT_LINE;
    let x = g.left + g.row_pad.0;
    let w = (g.width - g.row_pad.0 - g.row_pad.1).max(10.0);
    let middle = g.top + g.body_top + INPUT_HEIGHT / 2.0 - g.lift;
    let style = INPUT_STYLE;
    // Lines past the first go on down from the first's place: the row grew upward for them.
    let field = text_input(&s.query, style)
        .key("query")
        .label("Search")
        .wrap_anywhere()
        .w(w)
        .h(line + g.field_extra)
        .color(p.text)
        .placeholder(s.placeholder(), p.muted)
        .on_edit(|s: &mut State| &mut s.query)
        .on_input_change(|s: &mut State, _| s.typed())
        .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| s.key(ev, tx));
    out.push(field.absolute(x, middle - line / 2.0));
    if let Some(answer) = &s.answer
        && g.field_extra <= 0.0
        && !s.query.text.contains('\n')
    {
        let label = format!(" = {answer}");
        let typed = crate::words::text_width(&s.query.text, INPUT_SIZE);
        let width = crate::words::text_width(&label, INPUT_SIZE);
        let after = x + typed;
        let at = if after + width + 24.0 < x + w { after } else { x + w - width };
        out.push(text(label).font(style).color(p.muted).absolute(at, middle - line / 2.0));
    }
}

/// The prompt's lines in a field `width` wide, as the field wraps them: at spaces, and inside a
/// word only where the word alone is wider than the line. At most `INPUT_LINES`, the last ones.
fn wrap_prompt(text: &str, width: f32) -> Vec<std::ops::Range<usize>> {
    let wide = |range: std::ops::Range<usize>| rune::text::measure(&text[range], &[], INPUT_STYLE, None).0;
    let mut lines = Vec::new();
    for (line, _) in rune::text::measure_lines(text, INPUT_STYLE, Some(width)) {
        // A word wider than the line breaks where it reaches the line's end.
        let mut start = line.start;
        while start < line.end && wide(start..line.end) > width + 0.5 {
            let cuts: Vec<usize> = text[start..line.end].char_indices().skip(1).map(|(i, _)| start + i).collect();
            let fits = cuts.partition_point(|&cut| wide(start..cut) <= width + 0.5);
            let cut = if fits == 0 { cuts.first().copied().unwrap_or(line.end) } else { cuts[fits - 1] };
            lines.push(start..cut);
            start = cut;
        }
        lines.push(start..line.end);
    }
    // A line break at the end starts a line with nothing on it yet.
    if text.ends_with('\n') && lines.last().is_none_or(|r| r.start < text.len()) {
        lines.push(text.len()..text.len());
    }
    if lines.is_empty() {
        lines.push(0..0);
    }
    let skip = lines.len().saturating_sub(INPUT_LINES);
    lines.drain(..skip);
    lines
}

/// The results, under the input: rows that open on a click and pin on a right click.
fn results(s: &State, p: &Palette, out: &mut Vec<El>) {
    let g = &s.geo;
    if s.rows.is_empty() || s.reply.is_some() || s.page.is_some() {
        return;
    }
    let (x, w) = (g.left + 1.0, g.width - 2.0);
    out.push(el().absolute(x, g.list.0).size(w, 1.0).fill(p.border));
    let pins = s.store.config.pins();
    let query = s.text();
    let on = s.highlighted();
    let mut list = col().w(w - LIST_PADDING * 2.0);
    for (n, kind) in s.rows.iter().copied().enumerate() {
        let (image, sign, label, pinned) = match kind {
            Row::Entry(index) | Row::Meaning(index) => {
                let Some(entry) = s.catalog.entry(index) else { continue };
                let sign = if entry.id.starts_with("shortcut:") {
                    "⚡".to_string()
                } else if s.catalog.is_setting(index) {
                    "⚙".to_string()
                } else {
                    entry.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()
                };
                (s.icons.get(&entry.id), sign, entry.name.clone(), pins.contains(&entry.id))
            }
            Row::SearchSettings => (None, "⚙".to_string(), format!("Search Settings for \"{query}\""), false),
            Row::Suggestion(i) => (None, "🔍".to_string(), s.suggestions.get(i).cloned().unwrap_or_default(), false),
        };
        let lit = on == Some(n);
        let fg = if lit { p.accent_text } else { p.text };
        let icon = match image {
            Some(pixels) => el().size(ICON, ICON).pixels_fit(pixels, SurfaceFit::Fit),
            None => el().size(ICON, ICON).radius(6.0).fill(p.border).center().child(text(sign).font(BODY).color(fg)),
        };
        let mut line = row()
            .key(format!("row/{n}"))
            .w_full()
            .h(ROW_HEIGHT)
            .px(12.0)
            .py(0.0)
            .gap(12.0)
            .items_center()
            .radius(g.match_round)
            .child(icon)
            .child(text(label).font(BODY).color(fg).truncate().grow(1.0));
        if matches!(kind, Row::Meaning(_)) {
            line = line.child(text("by meaning").font(TINY).color(fg).opacity(0.6));
        }
        if pinned {
            line = line.child(text("📌").font(TINY).opacity(0.7));
        }
        if lit {
            line = line.fill(p.accent);
        }
        list = list.child(
            line.on_press_tx(move |s: &mut State, tx: &mut Tx| s.open_row(n, tx))
                .on_secondary_press(move |s: &mut State, _: PointerPress, _: &mut Tx| s.toggle_pin_row(n)),
        );
    }
    let inner = (g.list.1 - 1.0 - LIST_PADDING * 2.0).max(0.0);
    out.push(
        col()
            .key("rows")
            .absolute(x + LIST_PADDING, g.list.0 + 1.0 + LIST_PADDING)
            .size(w - LIST_PADDING * 2.0, inner)
            .scroll(ScrollSpec::default())
            .on_wheel(|s: &mut State, e: WheelEvent, tx: &mut Tx| s.wheel(false, e, tx))
            .child(list),
    );
}

/// The hint where there are no results, and the status line at the panel's bottom.
fn notes(s: &State, p: &Palette, out: &mut Vec<El>) {
    let g = &s.geo;
    let (x, w) = (g.left + 1.0, g.width - 2.0);
    if let Some(hint) = &s.hint
        && s.rows.is_empty()
        && s.reply.is_none()
        && s.page.is_none()
    {
        out.push(el().absolute(x, g.list.0).size(w, 1.0).fill(p.border));
        out.push(
            row()
                .absolute(x, g.list.0 + 1.0)
                .size(w, ROW_HEIGHT + LIST_PADDING * 2.0 - 1.0)
                .px(16.0)
                .py(0.0)
                .items_center()
                .child(text(hint.clone()).font(BODY).color(p.muted).truncate()),
        );
    }
    if let Some(line) = &s.debug_line {
        out.push(text(line.clone()).font(TINY).color(p.muted).absolute(g.left + 14.0, g.top + 2.0));
    }
    if let Some((status, _)) = &s.status {
        out.push(
            row()
                .absolute(x, g.top + g.panel - 1.0 - STATUS_HEIGHT)
                .size(w, STATUS_HEIGHT)
                .px(16.0)
                .py(0.0)
                .items_center()
                .child(text(status.clone()).font(SMALL).color(p.muted).truncate()),
        );
    }
}

fn markdown(k: &Kit, source: String, streaming: bool) -> El {
    Markdown::new(source)
        .selectable(true)
        .streaming(streaming)
        .on_link(|s: &mut State, url: &str| {
            let local = s
                .reply
                .as_ref()
                .and_then(|r| r.sources.as_ref())
                .into_iter()
                .flatten()
                .chain(s.card.as_ref().map(|c| c.passages.iter()).into_iter().flatten())
                .find(|p| p.url.replace(' ', "%20").replace(')', "%29") == url && !p.local.is_empty())
                .map(|p| p.local.clone());
            match local {
                Some(local) => s.show_page(local, s.text(), true),
                None => launch::open(url),
            }
        })
        .build(k)
}

fn dots() -> String {
    let n = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()) / 400) % 3;
    ".".repeat(n as usize + 1)
}

fn footer(words: String, p: &Palette) -> El {
    row()
        .w_full()
        .h(STATUS_HEIGHT)
        .px(16.0)
        .py(0.0)
        .items_center()
        .child(text(words).font(SMALL).color(p.muted).truncate())
}

/// The answer card: the passages found, and the answer from them as it's written.
fn card(s: &State, p: &Palette, k: &Kit, height: f32) -> Option<El> {
    let card = s.card.as_ref()?;
    let mut out = col().key("card").w_full().h(height).padding(LIST_PADDING);
    if !card.passages.is_empty() {
        let mut list = col().w_full();
        for (n, passage) in card.passages.iter().enumerate() {
            let snippet: String = passage.text.split_whitespace().collect::<Vec<_>>().join(" ");
            let (url, local) = (passage.url.clone(), passage.local.clone());
            let web = url.clone();
            list = list.child(
                col()
                    .key(format!("source/{n}"))
                    .w_full()
                    .px(8.0)
                    .py(4.0)
                    .radius(6.0)
                    .child(
                        row()
                            .gap(8.0)
                            .child(text(passage.title.clone()).font(SMALL).color(p.text).truncate().grow(1.0))
                            .child(text(passage.book.clone()).font(TINY).color(p.muted)),
                    )
                    .child(text(snippet).font(TINY).color(p.muted).truncate())
                    .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                        if local.is_empty() {
                            s.open_url(url.clone(), tx);
                        } else {
                            s.show_page(local.clone(), s.text(), true);
                        }
                    })
                    .on_secondary_press(move |s: &mut State, _: PointerPress, tx: &mut Tx| s.open_url(web.clone(), tx)),
            );
        }
        out = out.child(col().w_full().h(CARD_SOURCES_HEIGHT).scroll(ScrollSpec::default()).child(list));
    }
    if card.busy || card.answering || !card.text.is_empty() {
        let body = if card.text.is_empty() {
            text(dots()).font(BODY).color(p.muted)
        } else {
            markdown(k, oryx_win::kiwix::link_citations(&card.text, &card.passages), card.done_at.is_none())
        };
        out = out.child(col().w_full().grow(1.0).scroll(ScrollSpec { stick_bottom: true }).px(8.0).py(4.0).child(body));
    }
    let words = if card.passages.is_empty() {
        "From the model's own knowledge, unchecked  ·  Ctrl+Return opens the answer page"
    } else {
        "From your offline sources  ·  Ctrl+Return opens the answer page"
    };
    Some(out.child(footer(words.into(), p)))
}

/// The answer from an Ask item, as it's written, with where it's from.
fn reply(s: &State, p: &Palette, k: &Kit, height: f32) -> Option<El> {
    let reply = s.reply.as_ref()?;
    let body = if let Some(error) = &reply.error {
        text(error.clone()).font(BODY).color(p.danger).wrap()
    } else if reply.text.is_empty() {
        text(reply.waiting.clone().unwrap_or_else(dots)).font(BODY).color(p.muted)
    } else {
        let passages = reply.sources.as_deref().unwrap_or_default();
        let mut source = oryx_win::kiwix::link_citations(&reply.text, passages);
        if reply.done && !passages.is_empty() {
            let cited = oryx_win::kiwix::citations(&reply.text);
            let shown: Vec<usize> = if cited.iter().any(|&n| n <= passages.len()) {
                cited.into_iter().filter(|&n| n >= 1 && n <= passages.len()).collect()
            } else {
                (1..=passages.len()).collect()
            };
            source.push_str("\n\n---\n");
            for n in shown {
                let passage = &passages[n - 1];
                let url = passage.url.replace(' ', "%20").replace(')', "%29");
                source.push_str(&format!("\n\\[{n}\\] [{}]({url}) · {}  ", passage.title, passage.book));
            }
        }
        markdown(k, source, !reply.done)
    };
    let mut words = Vec::new();
    if let Some(model) = &reply.model {
        words.push(model.clone());
    }
    words.push(match reply.sources.as_deref() {
        Some([]) => "Not in your sources: from the model's own knowledge, unchecked".to_string(),
        Some(_) => "From your offline sources".to_string(),
        None => "From the model's own knowledge, unchecked".to_string(),
    });
    if reply.done && reply.error.is_none() {
        words.push("Return copies".into());
        words.push("Ctrl+Return opens the answer page".into());
    }
    words.push("Esc closes".into());
    Some(
        col()
            .key("reply")
            .w_full()
            .h(height)
            .child(col().w_full().grow(1.0).scroll(ScrollSpec { stick_bottom: true }).px(16.0).py(12.0).child(body))
            .child(el().w_full().h(1.0).fill(p.border))
            .child(footer(words.join("  ·  "), p)),
    )
}

/// The answer panel under the main one, one shape with it, and its handle under it.
fn answer_panel(s: &State, p: &Palette, k: &Kit, out: &mut Vec<El>) {
    let g = &s.geo;
    if g.answer <= 0.0 || g.popup <= 0.0 {
        return;
    }
    let from = g.top + g.panel;
    let bounds = (g.left, from, g.width, g.popup);
    // The launcher draws over the page view's window, so its panel stays see-through there.
    let fill = if s.page.is_some() { CLEAR } else { p.background };
    out.extend(chrome::panel(&s.pics, bounds, &g.shape, fill, Some(p.border), g.scale));
    let inner = (g.left + 1.0, from, g.width - 2.0, (g.popup - 1.0).max(0.0));
    let content = if s.page.is_some() {
        None
    } else if s.reply.is_some() {
        reply(s, p, k, inner.3)
    } else {
        card(s, p, k, inner.3)
    };
    if let Some(content) = content {
        out.push(el().absolute(inner.0, inner.1).size(inner.2, inner.3).clip_rounded(0.0).child(content));
    }
    let config = &s.store.config;
    out.extend(chrome::shade(
        &s.pics,
        bounds,
        &g.shape,
        (config.edge_shadow(), config.edge_shadow_depth()),
        BLACK,
        g.scale,
    ));
    out.extend(chrome::panel(&s.pics, bounds, &g.shape, CLEAR, Some(p.border), g.scale));
    // Dragging the handle under it sets its height; a double click fits it to the text again.
    let top = from + g.popup;
    let middle = g.left + g.width / 2.0;
    let lit = s.over == Some(Over::Answer) || matches!(s.grip, Some(Grip::Answer { .. }));
    if config.handle_plates() {
        let h = reveal::MARGIN_TOP - reveal::handle_gap();
        let plate_top = top + HANDLE_HEIGHT - h;
        out.extend(plate(s, p, (middle - PLATE_WIDTH / 2.0, plate_top), [0.0, 0.0, f32::MAX, f32::MAX]));
        out.push(bar(middle - 24.0, plate_top + (h - 4.0) / 2.0, lit, p));
    } else {
        out.push(bar(middle - 24.0, top + (HANDLE_HEIGHT - 4.0) / 2.0, lit, p));
    }
    let grip = el()
        .key("answer-handle")
        .absolute(g.left, top)
        .size(g.width, HANDLE_HEIGHT)
        .cursor(Cursor::ResizeNs)
        .on_drag(|s: &mut State, d: &mut Drag, tx: &mut Tx| s.drag_answer(d, tx));
    out.push(hover(grip, Over::Answer));
}

/// A side button: the esc button closes as Esc does, the open button opens the page in the
/// browser or the answer in the answer window.
fn side_button(s: &State, p: &Palette, side: &Side, right: bool, out: &mut Vec<El>) {
    let over = if right { Over::Open } else { Over::Esc };
    let fill = if s.over == Some(over) { p.secondary_hover } else { p.background };
    let g = &s.geo;
    out.extend(chrome::panel(
        &s.pics,
        (side.left, side.top, side.width, side.height),
        &side.outline,
        fill,
        Some(p.border),
        g.scale,
    ));
    let span = (side.round * 2.0).max(END_LABEL_MIN);
    let x = if right { side.left + side.width - span } else { side.left };
    let (glyph, tip) = match (right, s.page.is_some()) {
        (false, _) => (&LOG_OUT, "Close (Esc)"),
        (true, true) => (&EXTERNAL_LINK, "Open in the browser"),
        (true, false) => (&MAXIMIZE, "Open in the answer window"),
    };
    out.push(el().absolute(x, side.top).size(span, side.height).center().child(icon(glyph, 14.0).color(p.muted)));
    let button = el()
        .key(if right { "open-button" } else { "esc-button" })
        .absolute(side.left, side.top)
        .size(side.width, side.height)
        .cursor(Cursor::Pointer)
        .help(tip)
        .on_press_tx(move |s: &mut State, tx: &mut Tx| {
            if !right {
                s.dismiss(tx);
            } else if s.page.is_some() {
                s.submit(tx);
            } else {
                s.open_answers_now(tx);
            }
        });
    out.push(hover(button, over));
}

/// The grips: along the sides, on the split, and the corners' bars and grips.
fn grips(s: &State, p: &Palette, out: &mut Vec<El>) {
    let g = &s.geo;
    let height = g.height();
    for side in [-1.0f32, 1.0] {
        let x = if side < 0.0 { g.left - SIDE_GRIP / 2.0 } else { g.left + g.width - SIDE_GRIP / 2.0 };
        out.push(
            el().key(if side < 0.0 { "side-left" } else { "side-right" })
                .absolute(x, g.top)
                .size(SIDE_GRIP, height)
                .cursor(Cursor::ResizeEw)
                .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| s.drag_side(side, d, tx)),
        );
    }
    if g.split && g.popup > 0.0 {
        let middle = (g.left + g.width / 2.0, g.top + g.panel - SPLIT_ROOM / 2.0);
        let lit = s.over == Some(Over::Split) || matches!(s.grip, Some(Grip::Split { .. }));
        out.push(bar(middle.0 - 24.0, middle.1 - 2.0, lit, p));
        let grip = el()
            .key("split-handle")
            .absolute(middle.0 - SPLIT_GRIP_WIDTH / 2.0, middle.1 - SPLIT_GRIP_HEIGHT / 2.0)
            .size(SPLIT_GRIP_WIDTH, SPLIT_GRIP_HEIGHT)
            .cursor(Cursor::ResizeNs)
            .on_drag(|s: &mut State, d: &mut Drag, tx: &mut Tx| s.drag_split(d, tx));
        out.push(hover(grip, Over::Split));
    }
    let lines: Vec<(Vec<Point>, Color)> = g
        .marks
        .iter()
        .enumerate()
        .filter(|(_, mark)| mark.len() >= 2)
        .map(|(corner, mark)| {
            let on = s.rounding.is_some() || s.over == Some(Over::Corner(corner));
            (mark.clone(), if on { p.muted } else { p.border })
        })
        .collect();
    out.extend(chrome::lines(&s.pics, &lines, CORNER_MARK_WIDTH, g.scale));
    for (n, &(at, corner)) in g.grips.iter().enumerate() {
        let inward = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)][corner];
        let grip = el()
            .key(format!("corner/{n}"))
            .absolute(at.0 - CORNER_GRIP / 2.0, at.1 - CORNER_GRIP / 2.0)
            .size(CORNER_GRIP, CORNER_GRIP)
            .cursor(Cursor::Grab)
            .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| s.drag_corner(inward, d, tx));
        out.push(hover(grip, Over::Corner(corner)));
    }
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let _ = cx;
    let p = Palette::of(s);
    let k = Kit::neutral(p.dark);
    let g = &s.geo;
    let config = &s.store.config;
    // Each part of the launcher goes in its own keyed layer, so Rune matches every element with
    // itself from frame to frame: unkeyed, the elements are matched by their place in one list,
    // and when the results come or go every later part (the panel's tiles, the deck's fades)
    // would be taken for another and drawn in its place for a frame.
    let mut layers: Vec<El> = Vec::new();
    let mut layer = |name: &'static str, els: Vec<El>| {
        layers.push(els.into_iter().fold(el().key(name).absolute(0.0, 0.0).w_full().h_full(), |l, e| l.child(e)));
    };
    let mut out: Vec<El> = Vec::new();
    move_handle(s, &p, &mut out);
    layer("handle", std::mem::take(&mut out));
    let bounds = (g.left, g.top, g.width, g.panel);
    // The panel: the deck's strip, under the input the frame's colour for the results.
    layer("strip", chrome::panel(&s.pics, bounds, &g.shape, p.strip(), Some(p.border), g.scale));
    let below = shape::band(&g.shape, g.top + g.input_bottom, g.top + g.height());
    layer("below", chrome::panel(&s.pics, bounds, &below, p.background, Some(p.border), g.scale));
    // The input's frame with the chosen pill's tab: its plate, the deck's shade falling into it
    // from its top, drawn by the graphics card under the deck's pills.
    let goo_box = |e: El| e.absolute(g.left, g.top).size(g.width, g.input_bottom);
    layer("plate", vec![goo_box(el().key("goo-plate").effect(crate::gfx::SLOT_PLATE))]);
    deck_pills(s, &p, &mut out);
    layer("deck", std::mem::take(&mut out));
    if let Some(pill) = g.pills.iter().find(|pill| pill.chosen) {
        out.push(
            pill_face(s, &p, pill, (0.0, 0.0))
                .on_wheel(|s: &mut State, e: WheelEvent, tx: &mut Tx| s.wheel(true, e, tx)),
        );
    }
    layer("chosen", std::mem::take(&mut out));
    input(s, &p, &mut out);
    layer("input", std::mem::take(&mut out));
    results(s, &p, &mut out);
    layer("results", std::mem::take(&mut out));
    notes(s, &p, &mut out);
    layer("notes", std::mem::take(&mut out));
    // The shade inside the panel's edge, and its border again over what's in it.
    layer(
        "shade",
        chrome::shade(&s.pics, bounds, &g.shape, (config.edge_shadow(), config.edge_shadow_depth()), BLACK, g.scale),
    );
    layer("border", chrome::panel(&s.pics, bounds, &g.shape, CLEAR, Some(p.border), g.scale));
    answer_panel(s, &p, &k, &mut out);
    layer("answer", std::mem::take(&mut out));
    // The goo filling the frame, lit from within along its edge, and the tab's shadow on the
    // pills beside it: over everything in the panel, as the GPUI Oryx draws it.
    layer("goo", vec![goo_box(el().key("goo").effect(crate::gfx::SLOT_GOO))]);
    if let Some(side) = &g.open {
        side_button(s, &p, side, true, &mut out);
    }
    if let Some(side) = &g.esc {
        side_button(s, &p, side, false, &mut out);
    }
    layer("sides", std::mem::take(&mut out));
    grips(s, &p, &mut out);
    layer("grips", std::mem::take(&mut out));
    s.pics.end_frame();
    // Everything lands in the frame it changes in, as in the GPUI Oryx: Rune would otherwise fade
    // what comes and goes and slide what moves.
    layers.into_iter().fold(el().w_full().h_full().instant_changes(), |root, child| root.child(child))
}

impl State {
    /// Opens an address in the browser, and hides.
    pub fn open_url(&mut self, url: String, tx: &mut Tx) {
        handoff::run(handoff::Job::Open(url), windows::Win32::Foundation::HWND(self.hwnd as _));
        self.hide(tx);
    }

    // ---- drags -----------------------------------------------------------------------------------

    fn spot(&self) -> Option<reveal::Spot> {
        (self.hwnd != 0).then(|| reveal::spot(self.hwnd())).flatten()
    }

    /// The handle over the panel: the launcher follows the cursor; a double click puts it back.
    fn drag_move(&mut self, d: &mut Drag, tx: &mut Tx) {
        let Some(spot) = self.spot() else { return };
        match d.phase {
            Phase::Down if d.clicks >= 2 => {
                self.grip = None;
                self.store.update(|config| {
                    config.set_side_shift(0.0);
                    config.set_top_shift(0.0);
                });
                self.place_window();
            }
            Phase::Down => {
                let popup = self.answer_height();
                let answer = (self.store.config.move_sets_height() && popup > 0.0).then_some(popup - HANDLE_HEIGHT);
                self.grip = Some(Grip::Move {
                    from: (spot.cursor_x, spot.cursor),
                    left: spot.left,
                    top: self.frame_top,
                    answer,
                })
            }
            Phase::Move => {
                if let Some(Grip::Move { from, left, top, answer }) = self.grip {
                    let x = oryx_win::drag::keep_in(left + spot.cursor_x - from.0, spot.width, spot.work_width, 0.0);
                    reveal::set_left(self.hwnd(), x);
                    // Up and down it moves inside the window held round it, no nearer the
                    // screen's top or bottom than the push zone; the answer has the room below.
                    let zone = spot.work_height * self.store.config.push_zone() as f32 / 100.0;
                    let wanted =
                        reveal::keep_top(top + spot.cursor - from.1, self.panel_height(), spot.work_height, zone);
                    let low = self.frame + (self.window_h - reveal::MARGIN_TOP - self.panel_height()).max(0.0);
                    self.frame_top = wanted.clamp(self.frame, low.max(self.frame));
                    let bottom = self.frame + self.window_h - self.frame_top;
                    self.max_height =
                        reveal::max_height_for(self.frame_top, spot.work_height, zone).min(bottom).max(0.0);
                    // Squeezed at the bottom, the popup keeps the shorter length when moving
                    // sets it, so moving back up moves it as it is.
                    if let Some(answer) = answer {
                        let shown = self.answer_height() - HANDLE_HEIGHT;
                        if shown < answer - 0.5 {
                            self.answer_size = shown.max(ANSWER_MIN);
                            self.grip = Some(Grip::Move { from, left, top, answer: Some(self.answer_size) });
                        }
                    }
                }
            }
            Phase::Up => {
                if let Some(Grip::Move { answer, .. }) = self.grip.take() {
                    let middle = spot.middle();
                    let home = spot.home_top();
                    let (left, top) = (spot.left, self.frame_top);
                    // A length changed by the move is kept, as a drag of the bottom handle's is.
                    let height = answer
                        .map(|_| self.answer_size.min(self.answer_height() - HANDLE_HEIGHT).round().max(0.0) as u64);
                    if let Some(height) = height {
                        self.answer_size = height as f32;
                    }
                    self.store.update(|config| {
                        config.set_side_shift(left - middle);
                        config.set_top_shift(top - home);
                        if let Some(height) = height {
                            config.set_number("answerHeight", height);
                        }
                    });
                }
            }
        }
        tx.request_poll();
    }

    /// A side: the launcher widens or narrows about its middle; a double click puts the width back.
    fn drag_side(&mut self, side: f32, d: &mut Drag, tx: &mut Tx) {
        let Some(spot) = self.spot() else { return };
        let margin = reveal::margin();
        match d.phase {
            Phase::Down if d.clicks >= 2 => {
                self.grip = None;
                self.store.update(|config| config.set_number("panelWidth", reveal::WIDTH as u64));
                self.set_width(reveal::WIDTH, spot.left + spot.width / 2.0);
            }
            Phase::Down => {
                self.grip = Some(Grip::Side {
                    from: spot.cursor_x,
                    width: spot.width - margin * 2.0,
                    middle: spot.left + spot.width / 2.0,
                    side,
                })
            }
            Phase::Move => {
                if let Some(Grip::Side { from, width, middle, side }) = self.grip {
                    let most = (spot.work_width - margin * 2.0).max(reveal::WIDTH_MIN);
                    let width = (width + (spot.cursor_x - from) * side * 2.0).clamp(reveal::WIDTH_MIN, most);
                    self.set_width(width, middle);
                }
            }
            Phase::Up => {
                if self.grip.take().is_some() {
                    let width = self.panel_width.round() as u64;
                    self.store.update(|config| config.set_number("panelWidth", width));
                }
            }
        }
        tx.request_poll();
    }

    /// The panel `width` wide about `middle` (DIPs across the work area).
    fn set_width(&mut self, width: f32, middle: f32) {
        let Some(spot) = self.spot() else { return };
        let whole = width + reveal::margin() * 2.0;
        let left = oryx_win::drag::keep_in(middle - whole / 2.0, whole, spot.work_width, 0.0);
        self.panel_width = width;
        reveal::set_left_and_width(self.hwnd(), left, whole);
    }

    /// A corner: toward the panel's middle rounds every corner more, outward less; a double click
    /// puts the corners back.
    fn drag_corner(&mut self, inward: (f32, f32), d: &mut Drag, tx: &mut Tx) {
        let Some(spot) = self.spot() else { return };
        match d.phase {
            Phase::Down if d.clicks >= 2 => {
                self.grip = None;
                self.rounding = None;
                self.store.update(|config| config.set_number("panelRadius", PANEL_RADIUS as u64));
            }
            Phase::Down => {
                let radius = self.corner_radius();
                self.grip = Some(Grip::Corner { from: (spot.cursor_x, spot.cursor), radius, inward });
                self.rounding = Some(radius);
            }
            Phase::Move => {
                if let Some(Grip::Corner { from, radius, inward }) = self.grip {
                    let toward = (spot.cursor_x - from.0) * inward.0 + (spot.cursor - from.1) * inward.1;
                    let g = &self.geo;
                    let pill = g.width.min(g.height()) / 2.0;
                    let least = oryx_win::config::PANEL_RADIUS_MIN as f32;
                    let most = if pill > 0.0 { pill } else { spot.work_height.min(spot.work_width) / 2.0 }.max(least);
                    self.rounding = Some((radius + toward / 2.0).clamp(least, most));
                }
            }
            Phase::Up => {
                self.grip = None;
                self.over = None;
                if let Some(now) = self.rounding.take() {
                    self.store.update(|config| config.set_number("panelRadius", now.round() as u64));
                }
            }
        }
        tx.request_poll();
    }

    /// The answer's handle: its bottom follows the cursor; a double click fits it to the text.
    fn drag_answer(&mut self, d: &mut Drag, tx: &mut Tx) {
        let Some(spot) = self.spot() else { return };
        match d.phase {
            Phase::Down if d.clicks >= 2 => {
                self.grip = None;
                self.answer_size = 0.0;
                self.store.update(|config| config.set_number("answerHeight", 0));
            }
            Phase::Down => {
                oryx_win::sys::hold::start(0);
                self.grip = Some(Grip::Answer {
                    from: (spot.cursor_x, spot.cursor),
                    height: self.answer_height() - HANDLE_HEIGHT,
                    left: spot.left,
                    top: self.frame_top,
                    max_height: self.max_height,
                });
            }
            Phase::Move => {
                if let Some(Grip::Answer { from, height, left, top, max_height }) = self.grip {
                    self.follow_answer_drag(&spot, from, height, (left, top), max_height);
                }
            }
            Phase::Up => {
                if self.grip.take().is_some() {
                    oryx_win::sys::hold::stop();
                    let size = self.answer_size.min(self.answer_height() - HANDLE_HEIGHT).round().max(0.0) as u64;
                    self.answer_size = size as f32;
                    // Where it was dragged sideways is where it opens next.
                    let shift = spot.left - spot.middle();
                    self.store.update(|config| {
                        config.set_number("answerHeight", size);
                        if config.side_drag() {
                            config.set_side_shift(shift);
                        }
                    });
                }
            }
        }
        tx.request_poll();
    }

    /// The answer's bottom follows the cursor, down to a line near the screen's bottom (the push
    /// zone, Settings → Look), as the GPUI Oryx's. There the edge and the cursor stop, and the
    /// same mouse movement lifts the whole launcher instead, growing the answer upward, until
    /// the panel's top is as near the screen's top as the line is to its bottom. Moving back up
    /// lowers it again first. It's back in its place the next time it opens. Sideways the
    /// launcher follows the mouse when side dragging is on, and stays where it's left.
    fn follow_answer_drag(
        &mut self,
        spot: &reveal::Spot,
        from: (f32, f32),
        height: f32,
        (left, top): (f32, f32),
        max_height: f32,
    ) {
        use oryx_win::sys::hold;
        let config = &self.store.config;
        let zone = spot.work_height * config.push_zone() as f32 / 100.0;
        let slides = config.side_drag();
        // On a whole pixel, where the cursor can stay; or sooner, where the answer has grown as
        // tall as the launcher may be.
        let room = (max_height - reveal::MARGIN_TOP - reveal::MARGIN_BOTTOM - self.panel_height()).max(ANSWER_MIN);
        let limit = (spot.work_height - zone).min(from.1 + room - height);
        let limit = (limit * spot.scale).round() / spot.scale;
        // The panel's top is MARGIN_TOP below the launcher's; never above the window's.
        let max_lift = (top + reveal::MARGIN_TOP - zone).min(top - self.frame).max(0.0);
        let pushes = zone > 0.0;
        hold::set_line(
            pushes.then(|| spot.origin + (limit * spot.scale).round() as i32),
            (max_lift * spot.scale).round() as i32,
        );
        // Where the mouse would be if the line didn't stop the cursor.
        let pointer = if pushes { spot.cursor + hold::past() as f32 / spot.scale } else { spot.cursor };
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
        if slides {
            let moved = oryx_win::drag::slide(spot.cursor_x - from.0, SIDE_SLACK);
            let x = oryx_win::drag::keep_in(left + moved, spot.width, spot.work_width, 0.0);
            if (x - spot.left).abs() > 0.5 / spot.scale {
                reveal::set_left(self.hwnd(), x);
            }
        }
        self.frame_top = top - push.lift;
        self.max_height = max_height + push.lift;
        self.answer_size = (height + push.cursor - from.1 + push.lift).max(ANSWER_MIN);
    }

    /// The split between the input and the popup: one takes the room the other gives up; a double
    /// click gives the input its one line again.
    fn drag_split(&mut self, d: &mut Drag, tx: &mut Tx) {
        let Some(spot) = self.spot() else { return };
        let least = INPUT_HEIGHT + SPLIT_ROOM;
        match d.phase {
            Phase::Down if d.clicks >= 2 => {
                self.grip = None;
                let popup = self.answer_height() - HANDLE_HEIGHT;
                let most = (self.split + popup - ANSWER_MIN).max(least);
                let room = least.min(most);
                self.answer_size = (popup - (room - self.split)).max(ANSWER_MIN);
                self.split = room;
            }
            Phase::Down => {
                let popup = self.answer_height() - HANDLE_HEIGHT;
                self.grip = Some(Grip::Split { from: spot.cursor, room: self.input_row(), popup });
            }
            Phase::Move => {
                if let Some(Grip::Split { from, room, popup }) = self.grip {
                    let most = (room + popup - ANSWER_MIN).max(least);
                    let now = (room + spot.cursor - from).clamp(least, most);
                    self.split = now;
                    self.answer_size = (popup - (now - room)).max(ANSWER_MIN);
                }
            }
            Phase::Up => self.grip = None,
        }
        tx.request_poll();
    }
}
