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

use oryx_win::shape::{self, PanelOutline, Point, SideButton, SideLook};
use oryx_win::answers::CardPhase;
use oryx_win::config::{StayOpen, Theme};
use oryx_win::sys::reveal;
use oryx_win::sys::page::PageSource;
use oryx_win::sys::{handoff, launch, page};

use crate::chrome;
use crate::launcher::{
    DECK_PADDING, ICON, INPUT_HEIGHT, LIST_PADDING, PILL_GAP, PILL_LABEL_MAX, ROW_HEIGHT, Row, SEARCH_LABEL,
    STATUS_HEIGHT, State, WELL_INSET,
};

mod drag;
mod layout;
mod parts;

use self::parts::*;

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
            Theme::Light => false,
            Theme::Dark => true,
            Theme::System => s.system_dark,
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

// ---- the parts -----------------------------------------------------------------------------------

/// How far the mouse goes sideways before an answer's drag moves the launcher with it.
const SIDE_SLACK: f32 = 16.0;

/// How bright the light inside pinned pills is.
const PIN_HALO: f32 = 0.8;
/// How wide the ring round pinned pills is, in points.
const PIN_RING: f32 = 2.0;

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
        side_button(s, &p, side, SideButton::Open, &mut out);
    }
    if let Some(side) = &g.esc {
        side_button(s, &p, side, SideButton::Esc, &mut out);
    }
    layer("sides", std::mem::take(&mut out));
    grips(s, &p, &mut out);
    layer("grips", std::mem::take(&mut out));
    s.pics.end_frame();
    // Everything lands in the frame it changes in, as in the GPUI Oryx: Rune would otherwise fade
    // what comes and goes and slide what moves.
    layers.into_iter().fold(el().w_full().h_full().instant_changes(), |root, child| root.child(child))
}

