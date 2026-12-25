//! The engine's host part: what every app does around the engine to show its liquid, so each app
//! only draws. The one settings list ([`settings`]), the liquid in a rounded shape stepped on a
//! fixed clock, text held shallow under the water, what moves it from outside, and what the look's
//! shader takes: its four maps and its uniforms (`engine::look::WGSL`, swipely's `GooPass`). Goo lab, the web playground and Oryx
//! use it; how the picture is put on the screen (wgpu, a window, a UI) stays in each app.
//!
//! Units: CSS px (DIPs), `dpr` device px each. A point is given from the shape's middle.

#[cfg(feature = "gpu")]
mod chip;
#[cfg(feature = "gpu")]
pub mod gas;
pub mod gel;
mod icons;
mod pace;
pub mod perf;
pub mod profile;
pub mod settings;

pub use crate::governor::{Mode, Step};
#[cfg(feature = "gpu")]
pub use chip::Chip;
pub use icons::{Dip, Icon, Mask, DIP_MOST, ICONS_MOST};

use crate::fluid::FluidCore;
use crate::fluid::{Bucket, Domain, Floor, FluidInput, FluidLook, FluidOutput};
use crate::frame::{glow, lamp::Lamp};
use crate::material::LiquidPhysics;
use crate::pushes::{Body, Feel, Finger, Pushes};
use crate::slosh::{Grid, Slosh};
use settings::{BUCKET_SETTINGS, IN_CELLS, S, SETTINGS};
use std::sync::Arc;

/// Settings the slider audit (tests/audit.rs) found doing what another does, or nothing seen,
/// held at Olex's values: Edge focus (as Skin glow), See-through where thin (as Liquid glow), Soft
/// swirls, the skin's Gloss and the sparkles' Gloss. (Flow glow came back as Glow › From stirring,
/// Olex 2026-12-13.)
const EDGE_FOCUS: f32 = 3.37;
const SEE_THROUGH: f32 = 1.0;
const EDGE_SOFT: f32 = 1.0;
const GLOSS: f32 = 0.0;
const FLAKE_GLOSS: f32 = 0.72;
/// The Emission colour: the skin's glow and the sparkles' own light.
pub const EMISSION: f32 = 0x9d as f32 / 255.0;
/// The gel body's squash (oryx-win's `Body` default): how the surface slosh feels it.
const SQUASH: f32 = 0.32;
/// What a map holds where the engine drew none: no flow, a flat surface.
const STILL: u32 = 0xFF80_8000;
/// The most steps it catches up at once (a longer gap jumps).
const MOST_STEPS: usize = 4;
/// The graphics chip's liquid steps once a frame shown, as long as the frame took: between the
/// shortest step and the longest a frame counts for, seconds (a faster screen's frames are stepped
/// together, a stalled frame counts as the longest, as `engine::gpu` does).
const CHIP_STEP: (f32, f32) = (1.0 / 500.0, 1.0 / 20.0);
/// The longest step the graphics chip's liquid takes: a frame longer than this (a screen below
/// 50 frames a second) is stepped in two or three equal parts. One long step carried a fast stir
/// too far at once: stirred with a wide reach at 20 steps a second the layer emptied patches of
/// cells and ran away, at 60 it stayed whole.
const CHIP_LONGEST_STEP: f32 = 1.0 / 50.0;
/// The processor's own cost limit, under the level's Most cells: a shape that at Cell size would need more cells gets
/// coarser ones. (The processor steps every cell itself: a 240 × 120 px pill at Cell size 0.9 is
/// 37,000 cells; Oryx's input, 680 × 56 px, would be 51,000 there and is drawn at about 1 px.)
pub const PROCESSOR_MOST_CELLS: i32 = 40_000;
/// How many times a second the processor's liquid is stepped (its flow moves on 60 times a
/// second inside, whatever this is).
const PROCESSOR_RATE: f32 = 120.0;
/// The liquid's look rules, the same on the processor and the graphics chip and no setting (but
/// the finger's grip, Moving › Finger grip): how much a shake churns, its Calm and its swirl keeper. Oryx's liquid
/// as it was set (Density 1.37, Viscosity step -35, Flow index 2, Temperature 100, Slip 1,
/// Eddies 2). What the six settings say is the layer's own ([`Host::layer`]).
const RULES: LiquidPhysics = LiquidPhysics {
    density: 137,
    viscosity: -35,
    flow: 200,
    temperature: 100,
    slip: 100,
    grip: LiquidPhysics::GRIP,
    eddies: 200,
};
/// How fast the processor's waves run, as a share of the layer's own (√(g × Gravity × depth)).
/// The processor's liquid is also held up by its squeeze (squeezed, it takes a tenth of a second
/// to push back), which the graphics chip's has none of: with its weight at the layer's full
/// wave speed it heaped two thirds as high as the chip's. At this share it heaps as high, at
/// the default Gravity and at ten times it (measured: the thickness map's spread 2 to 4 s into
/// a 2 s stir, within a tenth).
const PROCESSOR_WAVE: f32 = 0.68;
/// The page's background (sRGB), Goo lab's: the look blends the thin edge into it.
pub const BACK: [f32; 3] = [0.035, 0.035, 0.045];
/// One map as the shader takes it: `w` by `h` texels, RGBA bytes.
#[derive(Clone, Default)]
pub struct Map {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

impl Map {
    fn fill(&mut self, w: u32, h: u32, argb: Option<&[i32]>, none: u32, premultiply: bool) {
        self.w = w.max(1);
        self.h = h.max(1);
        let n = (self.w * self.h) as usize;
        self.rgba.clear();
        self.rgba.reserve(n * 4);
        for k in 0..n {
            let mut c = argb.and_then(|m| m.get(k)).map_or(none, |&c| c as u32);
            if premultiply {
                c = premultiplied(c);
            }
            self.rgba.extend_from_slice(&[
                (c >> 16) as u8,
                (c >> 8) as u8,
                c as u8,
                (c >> 24) as u8,
            ]);
        }
    }
}

/// An argb colour premultiplied by its alpha, as Android's bitmaps hold it (Skia's rounding), so
/// the dye map is read as swipely's shader reads it.
fn premultiplied(c: u32) -> u32 {
    let a = c >> 24;
    let mul = |v: u32| {
        let x = v * a + 128;
        (x + (x >> 8)) >> 8
    };
    (a << 24) | (mul((c >> 16) & 0xFF) << 16) | (mul((c >> 8) & 0xFF) << 8) | mul(c & 0xFF)
}

/// An sRGB colour as the engine's argb, `alpha` 0..1.
pub fn argb(colour: [f32; 3], alpha: f32) -> i32 {
    let c = |x: f32| ((x.clamp(0.0, 1.0) * 255.0).round() as u32) & 0xFF;
    ((c(alpha) << 24) | (c(colour[0]) << 16) | (c(colour[1]) << 8) | c(colour[2])) as i32
}

/// The hue (0..1 round the wheel) of sRGB colour `c`, if it has one (a grey has none).
pub fn hue_of(c: [f32; 3]) -> Option<f32> {
    let (hi, lo) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let d = hi - lo;
    if d < 1e-3 {
        return None;
    }
    let h = if hi == c[0] {
        ((c[1] - c[2]) / d).rem_euclid(6.0)
    } else if hi == c[1] {
        (c[2] - c[0]) / d + 2.0
    } else {
        (c[0] - c[1]) / d + 4.0
    };
    Some(h / 6.0)
}

/// A bright colour of hue `h` (0..1) and saturation `s` (0..1), as HSV with value 1.
pub fn hsv(h: f32, s: f32) -> [f32; 3] {
    let f = |n: f32| {
        let k = (n + h * 6.0) % 6.0;
        1.0 - s.clamp(0.0, 1.0) * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [f(5.0), f(3.0), f(1.0)]
}

/// A colour of hue `h` (0..1), full and bright, as swipely's `InkColor.adjust` makes it at
/// Ink saturation `sat`.
pub fn ink_of(h: f32, sat: f32) -> i32 {
    let f = |n: f32| {
        let k = (n + h * 6.0) % 6.0;
        1.0 - (k.min(4.0 - k).clamp(0.0, 1.0))
    };
    let (r, g, b) = (f(5.0), f(3.0), f(1.0));
    let grey = 0.299 * r + 0.587 * g + 0.114 * b;
    let s = sat.clamp(0.0, 2.0);
    let t = |c: f32| grey + (c - grey) * s;
    argb([t(r), t(g), t(b)], 1.0)
}

/// The shape, CSS px: its middle in the engine's frame (the page's middle; it's drawn moved by the
/// offset), half its width and height, and its corners' radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub cx: f32,
    pub cy: f32,
    pub hx: f32,
    pub hy: f32,
    pub rc: f32,
}

impl Shape {
    /// Half its smaller side: how far its middle is from its nearest edge.
    pub fn half(&self) -> f32 {
        self.hx.min(self.hy)
    }

    /// Its area, px².
    pub fn area(&self) -> f32 {
        4.0 * self.hx * self.hy - (4.0 - std::f32::consts::PI) * self.rc * self.rc
    }

    /// Whether the place (`x`, `y`), px from its middle, is on it (NaN, a lifted finger's, never).
    pub fn holds(&self, x: f32, y: f32) -> bool {
        if x.is_nan() || y.is_nan() {
            return false;
        }
        let rc = self.rc.min(self.half());
        let (qx, qy) = (x.abs() - self.hx + rc, y.abs() - self.hy + rc);
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) <= rc
    }
}

/// Where the shape is drawn and what points at it, for the look's uniforms: its middle as shown
/// (CSS px in the picture), and the finger or pointer pressing it there, if any.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shown {
    pub x: f32,
    pub y: f32,
    pub pointer: Option<(f32, f32)>,
}

/// What the look's uniforms are worked out from, once a frame ([`Host::uniforms`]).
struct Ready<'a> {
    /// Device px a CSS px, where the shape is shown (CSS px) and its ripple size.
    s: f32,
    cx: f32,
    cy: f32,
    r: f32,
    lamp: Lamp,
    fx: glow::InnerFx,
    tau: f32,
    look: &'a FluidLook,
    st: &'a Slosh,
    flow_lit: f32,
    flow_clr: f32,
    shoal: f32,
    skin: f32,
    skin_reach: f32,
    fin: (f32, f32),
    kind: f32,
    ring: (f32, f32),
    age: f32,
}

/// The liquid in its shape and what it needs to be drawn. Settings are by [`S`] in `vals`.
pub struct Host {
    core: Box<FluidCore>,
    input: FluidInput,
    out: FluidOutput,
    pushes: Pushes,
    /// The surface liquid the pushes slosh.
    slosh: Slosh,
    grid: Grid,
    /// Every setting's value, in [`SETTINGS`]' order.
    pub vals: Vec<f32>,
    /// Device pixels a CSS px.
    pub dpr: f32,
    /// What's behind the shape (sRGB).
    pub back: [f32; 3],
    /// The shape as the engine has it, and its size in ripples (half width, half height, corner)
    /// it was made for.
    domain: Option<([f32; 4], Arc<Domain>)>,
    /// Steps taken, and the time since the last one (s).
    pub steps: u64,
    left: f32,
    /// On the graphics chip at fewer liquid steps than frames: how far into the wait for the next
    /// step, s (below 0 when the last came a little early: [`Host::due`]).
    waited: f32,
    /// The maps: flow, dye, surface, sparkles, and the text (device px, centred on the shape; 1 by
    /// 1 and empty with no text): its cover in red, green and blue, 0..255, and its shallows'
    /// zone in alpha ([`Host::set_text`]).
    /// The last is the shape's dome ([`Host::shape_dome`]).
    pub maps: [Map; 6],
    /// The shape its dome was made for: its half width, half height and corner over its half.
    dome_for: Option<[f32; 3]>,
    /// Whether there's any text, and the floor it lays under the liquid, with the ripple and
    /// device px it was made for.
    text: bool,
    floor: Option<((f32, f32), Arc<Floor>)>,
    /// Parts of the text with zones of their own ([`Host::set_text_parts`]).
    parts: Vec<Part>,
    /// The text's cover as the app drew it (`w`, `h`, 0..255), and what its zone was last made
    /// for (Margin, Depth slope, Merge, device px a px), none once anything changed.
    cover: (u32, u32, Vec<u8>),
    zone_for: Option<[u32; 4]>,
    /// What the zone was last made of: each layer's distance from its shape (device px, below 0
    /// inside), with its margin and soft edge (the text's, then each part's), and how far grown
    /// in it was last drawn (thousandths: Rise time).
    zone_layers: Vec<(Vec<f32>, f32, f32)>,
    zone_grown: i32,
    /// Zones made so far: the text map's alpha is new when this changes ([`Host::zone`]).
    pub zones_made: u64,
    /// The liquid runs on the graphics chip (`engine::gpu::liquid`): a step only works out its
    /// input, kept for [`Host::take_fed`], and the processor's liquid stands still.
    pub gpu: bool,
    fed: Vec<FluidInput>,
    /// The graphics chip's last step's length, seconds.
    chip_step: f32,
    /// The buckets taken away since the last step, in order (for the next step's input).
    removed: Vec<usize>,
    /// The shape's own outline, if it isn't the rounded box (CSS px from the shape's middle,
    /// clockwise), and the engine's shape made of it for a ripple.
    outline: Option<Vec<(f32, f32)>>,
    outline_domain: Option<([f32; 2], Arc<Domain>)>,
    /// How far the shape's middle moved through the liquid since the last step, CSS px.
    shift: (f32, f32),
    /// How much the app keeps the liquid stirred now (0..1, as Kept stirred), till the next step.
    stir: f32,
    /// The graphics chip the liquid runs on, once the app hands one ([`Host::attach_chip`]).
    #[cfg(feature = "gpu")]
    chip: Option<Chip>,
    /// Whether [`Host::run_chip`] reads what the chip's liquid did back into `out`.
    #[cfg(feature = "gpu")]
    reads_back: bool,
    /// The frame-rate governor ([`Host::set_power`], [`Host::frame_time`]).
    pace: crate::governor::Governor,
    /// The system's power mode and the screen's rate, as the app last handed them in
    /// ([`Host::set_power`]), and the budget the governor was last set to.
    power: (crate::governor::Mode, i32, Option<perf::Budget>),
    /// The icons lying on the liquid and the dip they make ([`Host::set_icons`]).
    icons: icons::Icons,
    /// How far the shallows have come in since the liquid started, 0..1 (Shallows › Rise time:
    /// [`Host::shallow_now`]).
    risen: f32,
}

impl Default for Host {
    fn default() -> Self {
        let mut h = Host {
            core: Box::new(FluidCore::new()),
            input: FluidInput {
                fresh: true,
                ..FluidInput::default()
            },
            out: FluidOutput::default(),
            pushes: Pushes::default(),
            slosh: Slosh::new(11),
            grid: Grid::default(),
            vals: SETTINGS.iter().map(|s| s.default).collect(),
            dpr: 1.0,
            back: BACK,
            domain: None,
            steps: 0,
            left: 0.0,
            waited: 0.0,
            maps: Default::default(),
            dome_for: None,
            text: false,
            floor: None,
            parts: Vec::new(),
            cover: (0, 0, Vec::new()),
            zone_for: None,
            zone_layers: Vec::new(),
            zone_grown: -1,
            zones_made: 0,
            gpu: false,
            fed: Vec::new(),
            chip_step: 1.0 / 60.0,
            removed: Vec::new(),
            outline: None,
            outline_domain: None,
            stir: 0.0,
            shift: (0.0, 0.0),
            #[cfg(feature = "gpu")]
            chip: None,
            #[cfg(feature = "gpu")]
            reads_back: false,
            pace: pace::new_governor(),
            power: (crate::governor::Mode::Normal, 60, None),
            icons: icons::Icons::default(),
            risen: 0.0,
        };
        h.maps[4].fill(1, 1, None, 0, false);
        h.make_maps();
        h
    }
}

impl Host {
    pub fn get(&self, s: S) -> f32 {
        self.vals[s as usize]
    }

    /// Sets a setting by its name (`settings::Setting::name`); false when there's none.
    pub fn set(&mut self, name: &str, v: f32) -> bool {
        match SETTINGS.iter().position(|s| s.name == name) {
            Some(k) => {
                self.vals[k] = v;
                true
            }
            None => false,
        }
    }

    /// The liquid anew: the settings, the text and the pace kept (the screen's rate, the system's
    /// power mode and what the governor learnt), and whether the app reads the liquid back.
    pub fn reset(&mut self) {
        let vals = std::mem::take(&mut self.vals);
        let (dpr, back, text, gpu) = (self.dpr, self.back, self.text, self.gpu);
        let (pace, power) = (self.pace.clone(), self.power);
        #[cfg(feature = "gpu")]
        let reads_back = self.reads_back;
        let mask = std::mem::take(&mut self.maps[4]);
        let outline = self.outline.take();
        let layers = std::mem::take(&mut self.zone_layers);
        let (cover, zone_for, parts, zones_made) = (
            std::mem::take(&mut self.cover),
            self.zone_for,
            std::mem::take(&mut self.parts),
            self.zones_made,
        );
        *self = Host {
            vals,
            dpr,
            back,
            text,
            gpu,
            outline,
            cover,
            zone_for,
            zone_layers: layers,
            parts,
            zones_made,
            ..Host::default()
        };
        self.maps[4] = mask;
        self.pace = pace;
        self.power = power;
        #[cfg(feature = "gpu")]
        self.read_back(reads_back);
    }

    /// A character typed (`added`) or taken away at `at` (the caret, from the shape's middle): it
    /// pushes the liquid there, out and up as the text goes, back in as it's taken away.
    pub fn typed(&mut self, at: (f32, f32), added: bool) {
        let rate = 1.0 / self.step_len();
        self.pushes.typed(at, added, rate);
    }

    /// The shape's outline when it isn't the rounded box (an app's own frame, as Oryx's tab and
    /// input): CSS px from the shape's middle, clockwise; `None` the box again. The shape's box
    /// still sizes the ripple (at most half its smaller side) and the sparkles' count.
    pub fn set_outline(&mut self, outline: Option<&[(f32, f32)]>) {
        if self.outline.as_deref() != outline {
            self.outline = outline.map(<[_]>::to_vec);
            self.outline_domain = None;
        }
    }

    /// The shape's middle moved (dx, dy) CSS px through the liquid without the liquid feeling it
    /// (an app's frame resized round it: the liquid stays where it is on the screen).
    pub fn shifted(&mut self, dx: f32, dy: f32) {
        self.shift.0 += dx;
        self.shift.1 += dy;
    }

    /// The app keeps the liquid stirred at `level` (0..1) till the next step (as an answer being
    /// written in Oryx), on top of Kept stirred.
    pub fn stir(&mut self, level: f32) {
        self.stir = self.stir.max(level.clamp(0.0, 1.0));
    }

    /// One burst of random swirls all through the liquid (a launcher opening).
    pub fn burst(&mut self) {
        self.pushes.burst();
    }

    /// The shape moved by (dx, dy) on the screen: the liquid feels it, carried and sloshing.
    pub fn moved(&mut self, dx: f32, dy: f32) {
        self.pushes.moved(dx, dy);
    }

    /// The liquid thrown along `way` (a unit vector) as hard as Shake asks.
    pub fn kick(&mut self, way: (f32, f32)) {
        let shake = self.get(S::SHAKE);
        self.pushes.kick(way, shake);
    }

    /// A tab switch `forward` or back: the liquid thrown sideways and landing, as hard as Shake
    /// asks.
    pub fn switched(&mut self, forward: bool) {
        let shake = self.get(S::SHAKE);
        self.pushes.switched(forward, shake);
    }

    /// Tab switches so far.
    pub fn switches(&self) -> i64 {
        self.pushes.switches
    }

    /// How far the shape is shown from where the liquid feels it, CSS px.
    pub fn lag(&self) -> (f32, f32) {
        self.pushes.lag()
    }

    /// The base liquid in colour `argb` pours in at `at` (from the shape's middle) from the next
    /// step on (as much of it as the alpha says; 0 none): one liquid, only its colour differs.
    pub fn pour(&mut self, shape: &Shape, at: (f32, f32), argb: i32) {
        let r = self.ripple(shape);
        self.input.pour_x = at.0 / r;
        self.input.pour_y = at.1 / r;
        self.input.ink_color = argb;
        self.input.pour_from = 0;
    }

    /// Where the pour's stream falls now, if anything pours, in the picture (CSS px, as
    /// [`Shown`]'s) with the shape's middle shown at `shown` there: the pointer for the look
    /// ([`Shown::pointer`]) in an app with no finger on its liquid, so Surface › Rings under the
    /// stream rings there (Oryx's tab, as under Goo lab's pour).
    pub fn stream(&self, shape: &Shape, shown: (f32, f32)) -> Option<(f32, f32)> {
        let r = self.ripple(shape);
        (self.input.ink_color != 0).then_some((
            shown.0 + self.input.pour_x * r,
            shown.1 + self.input.pour_y * r,
        ))
    }

    /// The colour the next pour takes (argb).
    pub fn ink(&self) -> i32 {
        self.input.ink_color
    }

    /// The text in the shape, as the app draws it: `w` × `h` device px of cover (0..255), centred
    /// on the shape. The water over it is held shallow (Shallows) in its zone ([`Host::zone`]),
    /// made at once, and the look thins it there to the pixel.
    pub fn set_text(&mut self, w: u32, h: u32, cover: &[u8]) {
        let n = (w * h) as usize;
        self.text = cover.len() >= n && cover[..n].iter().any(|&c| c > 0);
        self.cover.2.clear();
        if self.text {
            self.cover.0 = w;
            self.cover.1 = h;
            self.cover.2.extend_from_slice(&cover[..n]);
        } else {
            self.cover.0 = 0;
            self.cover.1 = 0;
            self.maps[4].fill(1, 1, None, 0, false);
            self.zones_made += 1;
        }
        self.zone_for = None;
        self.zone();
    }

    /// Parts of the text that keep a zone of their own rather than joining the lines round them
    /// (an app's icon and its label), in the text's device px ([`Host::set_text`]).
    pub fn set_text_parts(&mut self, parts: &[Part]) {
        if parts != self.parts.as_slice() {
            self.parts = parts.to_vec();
            self.zone_for = None;
            self.zone();
        }
    }

    /// The text's shallows' zone, made again when the text, its parts or the settings that shape
    /// it changed: the letters as drawn, grown by Shallows › Merge so they merge and their holes
    /// close, shrunk back by as much (`sdf::closed`), out to Margin round that, easing off past
    /// it over Depth slope of the letters' radius (`sdf::eased`, as Swipely's icons), to the
    /// pixel. An icon's part is the circle round its box; a
    /// part keeps its own margin. Into the text map's alpha (the look's `shoalAt`).
    pub fn zone(&mut self) {
        if !self.text {
            return;
        }
        let v = |s: S| self.vals[s as usize].max(0.0);
        let key = [
            v(S::SHALLOW_MARGIN).to_bits(),
            v(S::SHALLOW_SOFT).min(1.0).to_bits(),
            v(S::SHALLOW_MERGE).to_bits(),
            self.dpr.to_bits(),
        ];
        let grown = (self.grown() * 1000.0).round() as i32;
        if self.zone_for == Some(key) {
            if grown != self.zone_grown {
                self.paint_zone(grown);
            }
            return;
        }
        let dpr = self.dpr.max(0.1);
        let (margin, soft) = (v(S::SHALLOW_MARGIN) * dpr, v(S::SHALLOW_SOFT).min(1.0));
        // Merge: grown and shrunk back by as much (a closing).
        let (grow, shrink) = (v(S::SHALLOW_MERGE) * dpr, v(S::SHALLOW_MERGE) * dpr);
        let (w, h) = (self.cover.0 as usize, self.cover.1 as usize);
        let mut cover = self.cover.2.clone();
        // An icon's part: the circle round its box, in place of whatever lies in the box.
        for p in self.parts.iter().filter(|p| p.circle) {
            let (cx, cy) = (0.5 * (p.x0 + p.x1) - 0.5, 0.5 * (p.y0 + p.y1) - 0.5);
            let r = 0.5 * (p.x1 - p.x0).max(p.y1 - p.y0);
            let (x0, y0) = (
                (p.x0.floor().max(0.0) as usize).min(w),
                (p.y0.floor().max(0.0) as usize).min(h),
            );
            let (x1, y1) = (
                (p.x1.ceil().max(0.0) as usize).min(w),
                (p.y1.ceil().max(0.0) as usize).min(h),
            );
            for y in y0..y1 {
                for x in x0..x1 {
                    let d = (x as f32 - cx).hypot(y as f32 - cy) - r;
                    cover[y * w + x] = ((0.5 - d).clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            }
        }
        // Which part, if any, each pixel of what's drawn belongs to (in its box).
        let part_of = |x: usize, y: usize| {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            self.parts
                .iter()
                .position(|p| fx >= p.x0 && fx < p.x1 && fy >= p.y0 && fy < p.y1)
        };
        // The text less its parts: its own zone, with the text's margin and soft edge.
        let mut text = cover.clone();
        if !self.parts.is_empty() {
            for (k, c) in text.iter_mut().enumerate() {
                if part_of(k % w, k / w).is_some() {
                    *c = 0;
                }
            }
        }
        // The soft edge, as an icon's in Swipely (`sdf::eased`): Depth slope of the shape's
        // radius, the letters' being half their line's height (Olex 2026-12-17: "edge softness
        // does not work", "it must work like swipely").
        let rows = text
            .chunks(w.max(1))
            .enumerate()
            .filter(|(_, r)| r.iter().any(|&c| c >= 128))
            .map(|(j, _)| j);
        let (top, bottom) = rows.fold((usize::MAX, 0), |(a, b), j| (a.min(j), b.max(j + 1)));
        let letters = 0.5 * bottom.saturating_sub(top) as f32;
        let ease = soft * crate::sdf::SOFT_R * letters;
        let d = crate::sdf::closed(&text, w, h, grow, shrink, margin + ease + 2.0);
        let mut layers = vec![(d, margin, ease)];
        // Each part its own zone, with the margin and its own soft edge, from its own distance; the
        // zones melt into one where they meet (the most of them), so there is no edge but the
        // zones' own (Olex 2026-12-17: lines between the tab and the input, "they must be one
        // shape": a part's margin was taken inside a box round it, its edges straight steps).
        for (i, p) in self.parts.iter().enumerate() {
            let m = margin;
            let r = if p.circle {
                0.5 * (p.x1 - p.x0).max(p.y1 - p.y0)
            } else {
                0.5 * (p.y1 - p.y0)
            };
            let e = soft * crate::sdf::SOFT_R * r;
            let mut own = vec![0u8; w * h];
            for (k, c) in own.iter_mut().enumerate() {
                if part_of(k % w, k / w) == Some(i) {
                    *c = cover[k];
                }
            }
            let d = crate::sdf::closed(&own, w, h, grow, shrink, m + e + 2.0);
            layers.push((d, m, e));
        }
        self.zone_layers = layers;
        self.zone_for = Some(key);
        self.paint_zone(grown);
    }

    /// The text map ([`Host::zone`]) drawn from the zone's layers, grown `grown` thousandths of
    /// the way in (Shallows › Rise time; Olex 2026-12-18: "shallow area actually grows and not
    /// spawns all together", from the shape shrunk to nothing out to its Margin, along the same
    /// distance): each layer's soft edge where its reach lies now, the layers melted into one
    /// (the most of them).
    fn paint_zone(&mut self, grown: i32) {
        let (w, h) = (self.cover.0 as usize, self.cover.1 as usize);
        let g = grown as f32 / 1000.0;
        let mut zone = vec![0f32; w * h];
        for (d, margin, ease) in &self.zone_layers {
            let reach = icons::grown_reach(d, *margin, *ease, g);
            for (z, &d) in zone.iter_mut().zip(d) {
                *z = z.max(crate::sdf::eased(d - reach, *ease, 1.0));
            }
        }
        let m = &mut self.maps[4];
        m.w = w as u32;
        m.h = h as u32;
        m.rgba.clear();
        m.rgba.reserve(4 * w * h);
        for (&c, &z) in self.cover.2.iter().zip(&zone) {
            m.rgba.extend([c, c, c, (z * 255.0).round() as u8]);
        }
        self.zone_grown = grown;
        self.zones_made += 1;
        self.floor = None;
    }

    /// Shallows › Rise time: the shallows come in over it once the liquid starts (`fresh`: a new
    /// swipe, the launcher opening), so the liquid first sloshes over everything and is then
    /// squeezed off the text or icons as the floor rises (Olex 2026-12-18: "on initial swipe
    /// liquid sloshes all around our dot and then our depth around icon or text gets applied
    /// gradually squeezing out the liquid"). Only while there are shallows (`on`); once in, they
    /// stay in, so they move with the text at once. Icons start again with each new icon
    /// ([`Host::lay_icons`]: `fresh` set then).
    fn rise_shallows(&mut self, on: bool, fresh: bool, dt: f32) {
        if fresh {
            self.risen = 0.0;
        }
        if !on {
            return;
        }
        let rise = self.vals[S::SHALLOW_RISE as usize];
        self.risen = if rise > 0.0 {
            let left = (1.0 - self.risen) * (-dt.max(0.0) / rise).exp();
            if left < 1e-3 {
                1.0
            } else {
                1.0 - left
            }
        } else {
            1.0
        };
    }

    /// How deep the water over the shallows is now, of its full depth: from 1 (none yet) to
    /// Shallows › Depth as they come in ([`Host::rise_shallows`]), for the flow and the drawn
    /// dip alike.
    pub fn shallow_now(&self) -> f32 {
        let depth = self.vals[S::SHALLOW as usize].clamp(0.0, 1.0);
        let g = self.grown();
        if g >= 1.0 {
            depth
        } else {
            1.0 - (1.0 - depth) * g
        }
    }

    /// How far the shallows have come in, 0..1 ([`Host::rise_shallows`]): all the way with no
    /// Rise time.
    fn grown(&self) -> f32 {
        if self.vals[S::SHALLOW_RISE as usize] > 0.0 {
            self.risen.clamp(0.0, 1.0)
        } else {
            1.0
        }
    }

    /// The floor the text lays under the liquid, in ripples from the shape's middle: its zone
    /// as is, one spot a device px (the same per-pixel distance the look's dip is drawn from,
    /// so the flow's edge and the drawn edge lie together); each liquid cell takes the share of
    /// it it covers.
    fn floor(&mut self, r: f32) -> Option<Arc<Floor>> {
        self.zone();
        if !self.text {
            return None;
        }
        let key = (r, self.dpr);
        if let Some((k, f)) = &self.floor {
            if *k == key {
                return Some(f.clone());
            }
        }
        let m = &self.maps[4];
        let step = 1.0 / (key.0 * key.1);
        let f = Arc::new(Floor {
            x0: -(m.w as f32) / 2.0 * step,
            y0: -(m.h as f32) / 2.0 * step,
            step,
            cols: m.w as usize,
            rows: m.h as usize,
            cover: m.rgba.chunks(4).map(|p| p[3] as f32 / 255.0).collect(),
        });
        self.floor = Some((key, f.clone()));
        Some(f)
    }

    /// The engine's cells across its dot (5.2 radii) for so many cells a radius.
    pub(super) fn dot_cells_of(cells_a_ripple: f32) -> i32 {
        (cells_a_ripple * 2.0 * FluidCore::MIN_R)
            .round()
            .clamp(FluidCore::MIN_N as f32, FluidCore::MAX_N_SHAPE as f32) as i32
    }

    /// The engine's cells across its dot (5.2 ripples) in shape `b`, whole and held to what its
    /// dot takes: how many sweeps the processor's pressure takes goes by it. A cell is
    /// [`Host::cell`], whatever this is.
    pub fn dot_cells(&self, b: &Shape) -> i32 {
        Self::dot_cells_of(self.ripple(b) / self.cell(b))
    }

    /// One ripple (the engine's radius, what its lengths are reckoned in), CSS px, in shape `b`:
    /// [`UNIT`](crate::pushes::UNIT), whatever the settings are (at most half the shape). The
    /// sparkles and the shine go by it.
    pub fn ripple(&self, b: &Shape) -> f32 {
        crate::pushes::UNIT.clamp(0.5, b.half().max(0.5))
    }

    /// How wide what stirs the liquid is, into its input `i`: Finger width, Pour width and Snap
    /// swirl size, each so many cells of `cell` radii. An app that steps the liquid itself runs
    /// it too, after [`Host::settled`].
    pub fn widths(&self, i: &mut FluidInput, cell: f32) {
        i.finger_width = self.get(S::FINGER_WIDTH) * cell;
        i.pour_width = self.get(S::POUR_WIDTH) * cell;
        i.swirl_width = self.get(S::SNAP_SWIRL) * cell;
    }

    /// The cost limit: the grid never has more cells than this, the level's Most cells (on the
    /// processor at most [`PROCESSOR_MOST_CELLS`]).
    pub fn most_cells(&self) -> i32 {
        let most = self.budget().most_cells;
        if self.gpu {
            most
        } else {
            most.min(PROCESSOR_MOST_CELLS)
        }
    }

    /// One grid cell, CSS px, as asked: the performance level's Cell size, whatever else
    /// is set (Olex 2026-12-24: the "engine should not change one parameter silently depending on
    /// other"), coarser only by the
    /// governor's brake, when even 24 frames a second can't be held. (The cost limit may coarsen it: the cell in use is
    /// [`Host::cell_in_use`] on the processor, `engine::gpu::liquid::Liquid::cell` on the chip.)
    pub fn cell(&self, _b: &Shape) -> f32 {
        self.budget().detail * self.brake_ratio()
    }

    /// One grid cell in shape `b`, CSS px, with the cost limit counted, as the grid is fitted
    /// (`FluidCore::fit`): bigger than [`Host::cell`] only where Most cells says so.
    pub fn cell_in_use(&self, b: &Shape) -> f32 {
        let most = self.most_cells() as f32;
        let mut h = self.cell(b);
        while Self::cells_for(b.hx, b.hy, h) > most && h < 1e4 {
            h *= 1.01;
        }
        h
    }

    /// What setting `s` comes to in shape `b` where that isn't the number set, for the app to
    /// show beside it: the running level's Cell size when the cells in use are bigger, the widths
    /// counted in cells ([`IN_CELLS`]) in px, and How many sparkles the level carries.
    pub fn note(&self, s: S, b: &Shape) -> Option<String> {
        let budget = self.budget();
        if s == self.level().cell_size() {
            let cell = self.cell_in_use(b);
            let why = if cell > self.cell(b) * 1.001 {
                "most cells"
            } else {
                "slow device"
            };
            return (cell > budget.detail * 1.001).then(|| format!("{cell:.2} px now: {why}"));
        }
        match s {
            s if IN_CELLS.contains(&s) => Some(format!("{:.1} px", self.get(s) * budget.detail)),
            S::SPARKLE_COUNT => {
                let n = self.get(s) * budget.sparkles;
                (budget.sparkles != 1.0).then(|| format!("{n:.0} at this level"))
            }
            _ => None,
        }
    }

    /// The cells the engine's grid has for a shape this many ripples across (half width, half
    /// height) with cells `h` ripples big: `FluidCore::fit`'s, with its 2-cell margin and border.
    pub fn cells_for(hx: f32, hy: f32, h: f32) -> f32 {
        let n = |half: f32| (2.0 * (half + 2.0 * h) / h).ceil().max(4.0) + 2.0;
        n(hx) * n(hy)
    }

    /// The shape, in ripples, made anew when its size in ripples changed: a rounded rectangle
    /// (a circle when its corners are as round as it is big).
    fn domain(&mut self, b: &Shape, r: f32) -> Arc<Domain> {
        // Its distances are sampled 2.6 a cell or finer, in ripples.
        let step = (0.385 * self.cell(b) / r).max(0.05);
        if let Some(outline) = &self.outline {
            if let Some((was, d)) = &self.outline_domain {
                if (was[0] - r).abs() < 1e-4 && (was[1] - step).abs() < 1e-4 {
                    return d.clone();
                }
            }
            let pts: Vec<(f32, f32)> = outline.iter().map(|&(x, y)| (x / r, y / r)).collect();
            let d = Arc::new(Domain::polygon(&pts, step));
            self.outline_domain = Some(([r, step], d.clone()));
            return d;
        }
        let key = [b.hx / r, b.hy / r, b.rc / r, step];
        match &self.domain {
            Some((was, d)) if was.iter().zip(&key).all(|(a, b)| (a - b).abs() < 1e-3) => d.clone(),
            _ => {
                let [hx, hy, rc, _] = key;
                let (ix, iy) = ((hx - rc).max(0.0), (hy - rc).max(0.0));
                let n = 40;
                let mut pts: Vec<(f32, f32)> = Vec::with_capacity(4 * n);
                for (q, (sx, sy)) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]
                    .into_iter()
                    .enumerate()
                {
                    for k in 0..n {
                        let a = (q as f32 + k as f32 / n as f32) * std::f32::consts::FRAC_PI_2;
                        let p = (sx * ix + rc * a.cos(), sy * iy + rc * a.sin());
                        if pts
                            .last()
                            .is_none_or(|l| (l.0 - p.0).hypot(l.1 - p.1) > 1e-4)
                        {
                            pts.push(p);
                        }
                    }
                }
                let d = Arc::new(Domain::polygon(&pts, step));
                self.domain = Some((key, d.clone()));
                d
            }
        }
    }

    /// The water's own dye (sRGB): Liquid hue and saturation, as a swipely item's colour.
    pub fn body(&self) -> [f32; 3] {
        hsv(
            self.get(S::LIQUID_HUE) / 360.0,
            self.get(S::LIQUID_SATURATION),
        )
    }

    /// How much dye the base liquid holds, 0 (clear water) to 1 (full ink).
    pub fn dye(&self) -> f32 {
        (self.get(S::LIQUID_DYE) / 100.0).clamp(0.0, 1.0)
    }

    /// The base liquid, as a bucket.
    pub fn base_bucket(&self) -> Bucket {
        Bucket {
            colour: self.body(),
            dye: self.dye(),
            glow: self.get(S::GLOW_LIQUID).max(0.0),
        }
    }

    /// Bucket `k` (1 to [`Host::BUCKETS`]), its hue `hue` (0..1 round the wheel) if given.
    pub fn bucket(&self, k: usize, hue: Option<f32>) -> Bucket {
        let k = k.clamp(1, Self::BUCKETS) - 1;
        let at = |j: usize| {
            let i = S::B1_HUE as usize + k * BUCKET_SETTINGS + j;
            let d = &SETTINGS[i];
            self.vals[i].clamp(d.min, d.max)
        };
        let hue = hue.unwrap_or(at(0) / 360.0);
        Bucket {
            colour: hsv(hue, at(1)),
            dye: at(2) / 100.0,
            glow: at(3),
        }
    }

    /// Whether bucket `k`'s pours each take a new hue (its Random colours).
    pub fn random_colours(&self, k: usize) -> bool {
        let k = k.clamp(1, Self::BUCKETS) - 1;
        self.vals[S::B1_HUE as usize + k * BUCKET_SETTINGS + settings::RANDOM] > 0.5
    }

    /// The most buckets there may be.
    pub const BUCKETS: usize = FluidInput::BUCKETS;

    /// How many buckets there are (Pouring › Buckets).
    pub fn buckets(&self) -> usize {
        (self.get(S::BUCKETS).round() as usize).clamp(1, Self::BUCKETS)
    }

    /// One bucket more, as its settings are made, unless there are as many as can be: the new
    /// one's number.
    pub fn add_bucket(&mut self) -> Option<usize> {
        let n = self.buckets();
        if n >= Self::BUCKETS {
            return None;
        }
        self.made_bucket(n + 1);
        self.vals[S::BUCKETS as usize] = (n + 1) as f32;
        Some(n + 1)
    }

    /// Bucket `k`'s settings (1 on) as made.
    fn made_bucket(&mut self, k: usize) {
        let first = S::B1_HUE as usize + (k - 1) * BUCKET_SETTINGS;
        let made = &SETTINGS[first..first + BUCKET_SETTINGS];
        for (v, d) in self.vals[first..first + BUCKET_SETTINGS]
            .iter_mut()
            .zip(made)
        {
            *v = d.default;
        }
    }

    /// Bucket `k` (1 on) taken away, unless it's the only one: its liquid in the water turns back
    /// into base liquid, and the buckets after it move down one (their settings and their liquid
    /// in the water). Pouring › From bucket keeps to the bucket it was.
    pub fn remove_bucket(&mut self, k: usize) -> bool {
        let n = self.buckets();
        if n <= 1 || k < 1 || k > n {
            return false;
        }
        let first = S::B1_HUE as usize;
        let at = |j: usize| first + (j - 1) * BUCKET_SETTINGS;
        self.vals.copy_within(at(k + 1)..at(n + 1), at(k));
        self.made_bucket(n);
        self.vals[S::BUCKETS as usize] = (n - 1) as f32;
        let from = self.get(S::INK_BUCKET).round() as usize;
        let from = if from > k { from - 1 } else { from.min(n - 1) };
        self.vals[S::INK_BUCKET as usize] = from.max(1) as f32;
        self.removed.push(k);
        true
    }

    /// Every setting at once (`vals`, in [`SETTINGS`]' order), as an app's settings page saved
    /// them. When they are the old ones with one bucket taken away (as [`Host::remove_bucket`]
    /// leaves them), that bucket's liquid in the water turns back into base liquid, as Goo lab's
    /// Remove does; any other change only changes the settings.
    pub fn set_vals(&mut self, vals: &[f32]) {
        if vals.len() != self.vals.len() {
            return;
        }
        let n = self.buckets();
        let all = S::B1_HUE as usize..S::B1_HUE as usize + Self::BUCKETS * BUCKET_SETTINGS;
        let fewer = (vals[S::BUCKETS as usize].round() as usize) + 1 == n;
        let removed = (1..=n).filter(|_| fewer).find(|&k| {
            let mut was = Host {
                vals: self.vals.clone(),
                ..Host::default()
            };
            was.remove_bucket(k) && was.vals[all.clone()] == vals[all.clone()]
        });
        self.vals.copy_from_slice(vals);
        self.removed.extend(removed);
    }

    /// Bucket `k` pours in at `at` (from the shape's middle) from the next step on, its hue `hue`
    /// (0..1) if given.
    pub fn pour_from(&mut self, shape: &Shape, at: (f32, f32), k: usize, hue: Option<f32>) {
        let b = self.bucket(k, hue);
        self.pour(shape, at, argb(b.colour, 1.0));
        self.input.pour_from = k.clamp(1, self.buckets());
    }

    /// The liquids into the next step's input: the base liquid, the buckets, and the buckets taken
    /// away since the last step.
    fn liquids_in(&mut self) {
        let mut i = std::mem::take(&mut self.input);
        self.liquids(&mut i);
        self.input = i;
    }

    /// The liquids into input `i` for an app that steps the liquid itself (Swipely's bridge): the
    /// base liquid, the buckets, and the buckets taken away since the last time.
    pub fn liquids(&mut self, i: &mut FluidInput) {
        i.base = self.base_bucket();
        i.buckets = std::array::from_fn(|k| self.bucket(k + 1, None));
        i.bucket_count = self.buckets();
        i.removed = std::mem::take(&mut self.removed);
    }

    /// What the engine was given last step.
    pub fn input(&self) -> &FluidInput {
        &self.input
    }

    /// What the engine gave last step.
    pub fn out(&self) -> &FluidOutput {
        &self.out
    }

    /// The surface liquid as it is now.
    pub fn slosh(&self) -> &Slosh {
        &self.slosh
    }

    /// How the liquid sounds now, for the app's mixer ([`crate::play::Cmd::liquid`]): its
    /// surface's energy and flow, and the curl and shear of what the liquid last gave back
    /// ([`Host::out`]).
    pub fn sound_liquid(&self) -> [crate::play::Cmd; 2] {
        let st = &self.slosh;
        crate::play::Cmd::liquid(
            st.energy,
            (st.flow_x, st.flow_y),
            self.out.curl,
            self.out.shear,
        )
    }

    /// The liquid's look rules ([`RULES`]): the same wherever it runs, but how firmly a finger
    /// grips it, Moving › Finger grip (Olex 2026-12-18: "nothing that controls simulation should
    /// be app specific": it was a rule here and Swipely's own slider besides).
    fn liquid(&self) -> LiquidPhysics {
        LiquidPhysics {
            grip: (self.get(S::FINGER_GRIP).clamp(0.0, 2.0) * 100.0).round() as i32,
            ..RULES
        }
    }

    /// The liquid as a real layer, in real units: what the liquid steps by, on the graphics chip
    /// and on the processor (every Liquid, Rise and Solid setting it uses, each held in its
    /// range).
    pub fn layer(&self) -> crate::material::Layer {
        let held = |s: S| {
            let d = &SETTINGS[s as usize];
            self.get(s).clamp(d.min, d.max)
        };
        crate::material::Layer {
            nu: held(S::NU),
            flow_index: held(S::FLOW),
            depth: held(S::DEPTH),
            wave: crate::host::settings::wave_of(held(S::WAVE)),
            rise: held(S::RISE),
            rise_way: [held(S::RISE_X), held(S::RISE_Y)],
            grip: held(S::GRIP),
            spin: held(S::SPIN),
            turbulence: held(S::TURBULENCE),
            backscatter: held(S::BACKSCATTER),
            air_drag: held(S::DRAG),
            swirl: held(S::SWIRL),
            swirl_size: held(S::SWIRL_SIZE),
            swirl_energy: held(S::SWIRL_ENERGY),
        }
    }

    fn lamp(&self) -> Lamp {
        let pct = self.get(S::LAMP).round() as i32;
        Lamp::of(
            Some(pct > 0),
            None,
            Some(pct),
            Some(self.get(S::LAMP_DIRECTION).round() as i32),
            Some(self.get(S::LAMP_HEIGHT).round() as i32),
            Some(self.get(S::AMBIENT).round() as i32),
        )
    }

    /// The skin's glow as the settings make it (Skin glow, its thickness, clarity and bloom).
    pub fn skin_glow(&self) -> glow::InnerFx {
        glow::InnerFx {
            thickness: self.get(S::GLOW_THICKNESS),
            strength: self.get(S::GLOW),
            clarity: self.get(S::GLOW_CLARITY),
            bloom: self.get(S::BLOOM),
            edge_focus: EDGE_FOCUS,
            ..glow::InnerFx::default()
        }
    }

    /// One step's length, s: on the processor, 1/120; on the graphics chip, the last frame's
    /// ([`Host::due`]).
    pub fn step_len(&self) -> f32 {
        if self.gpu {
            return self.chip_step;
        }
        1.0 / PROCESSOR_RATE
    }

    /// The clock: `dt` seconds went by; how many steps to take now, each [`Host::step_len`] long.
    /// Take them with [`Host::step`], then [`Host::make_maps`]. On the processor, 120 steps a
    /// second (at most a few: a longer gap jumps). On the graphics chip, one step a frame
    /// shown, as long as the frame took, so the liquid moves in step with the screen (a frame
    /// longer than [`CHIP_LONGEST_STEP`]: equal parts of at most that); with fewer liquid steps
    /// a second than frames, on the frame nearest to when each falls due, all the time since the
    /// last one.
    pub fn due(&mut self, dt: f32) -> usize {
        const SLACK: f32 = 1e-4;
        if self.gpu {
            // A stalled frame counts as the longest; the time gathered over frames counts whole.
            let dt = dt.clamp(0.0, CHIP_STEP.1);
            self.left += dt;
            if !self.step_falls_due(dt) {
                return 0;
            }
            let left = std::mem::take(&mut self.left);
            // (A frame of just the longest step is one step, however its length rounds.)
            let n = (left / CHIP_LONGEST_STEP - 1e-3).ceil().max(1.0);
            self.chip_step = left / n;
            return n as usize;
        }
        let step = self.step_len();
        let mut left = self.left + dt.clamp(0.0, step * MOST_STEPS as f32);
        let mut n = 0;
        while left >= step - SLACK {
            left = (left - step).max(0.0);
            n += 1;
        }
        self.left = left;
        n
    }

    /// Whether the graphics chip's liquid steps this frame, `dt` s after the last. At or above the
    /// frame rate, the level's liquid steps are every frame, however early or late it comes
    /// (only frames shorter than the shortest step are stepped together). Below it, the frame
    /// nearest to when the step falls due takes it, and what it was early or late counts towards
    /// the next, so the steps keep their rate.
    fn step_falls_due(&mut self, dt: f32) -> bool {
        let steps = self.budget().steps;
        if steps >= self.fps() {
            self.waited = 0.0;
            return self.left >= CHIP_STEP.0;
        }
        let every = 1.0 / steps as f32;
        self.waited += dt;
        if self.waited + 0.5 * dt < every {
            return false;
        }
        // (Frames slower than the steps leave none to catch up on.)
        self.waited = (self.waited - every).min(0.5 * every);
        true
    }

    /// Moves on by `dt` seconds, a step at a time, in `shape`. True when it
    /// stepped (the maps are new).
    pub fn advance(&mut self, dt: f32, shape: &Shape) -> bool {
        let n = self.due(dt);
        for _ in 0..n {
            let step = self.step_len();
            self.step(step, shape, None);
        }
        if n > 0 {
            self.make_maps();
        }
        n > 0
    }

    /// One step of `dt` s in `b`. `finger`: the finger (from the shape's middle, CSS px, and its
    /// speed, px/s), with an extra push `(jet)` along it, px/s. It pushes only while it's on `b`:
    /// beside the liquid it touches nothing.
    pub fn step(&mut self, dt: f32, b: &Shape, finger: Option<(Finger, (f32, f32))>) {
        let finger = finger.filter(|(f, _)| b.holds(f.x, f.y));
        let r = self.ripple(b);
        let domain = self.domain(b, r);
        let floor = self.floor(r);
        self.input.cx = b.cx;
        self.input.cy = b.cy;
        self.input.r = r;
        let mut i = std::mem::take(&mut self.input);
        self.push(dt, crate::pushes::UNIT, None, finger.map(|f| f.0), &mut i);
        self.input = i;
        let (dot_cells, cell) = (self.dot_cells(b), self.cell(b) / r);
        let most_cells = self.most_cells();
        // Millimetres a grid unit: a ripple is `r` px on the screen.
        let mm = r.max(1e-3) * crate::material::MM_PER_DIP;
        self.liquids_in();
        let sparkles = self.budget().sparkles;
        let i = &mut self.input;
        if let Some((_, (jx, jy))) = finger {
            i.finger_vx += jx;
            i.finger_vy += jy;
        }
        i.domain = Some(domain);
        let shift = std::mem::take(&mut self.shift);
        (i.shift_x, i.shift_y) = (shift.0 / r, shift.1 / r);
        // One grid: cells of Cell size, coarsened (the ripple kept) only past the cost limit.
        i.cells = dot_cells;
        i.cell = cell;
        i.most_cells = most_cells;
        i.push_unit = crate::pushes::UNIT / r;
        // The text's floor (Shallows › Depth): the water over its zone is that deep, so it
        // passes there only as much as that depth lets it (none at 0: it goes round) and rubs
        // on the floor as thin water does; its dip is drawn at every pixel from the same zone
        // (`shoal`). No other knobs: no extra drag, and it is there at once (Olex 2026-12-17:
        // "where depth is 0, water cant pass there"; "if depth is 1 ... disabled completely").
        i.floor = floor;
        let fresh = i.fresh;
        self.rise_shallows(self.text, fresh, dt);
        let shallow = self.shallow_now();
        let i = &mut self.input;
        i.shallow = shallow;
        i.shallow_drag = 0.0;
        i.shallow_rise = 0.0;
        i.sparkles = sparkles;
        // Sparkles' count over swipely's 260 a dot, for a shape as big as so many dots.
        let dots = b.area() / (std::f32::consts::PI * r * r);
        let mut i = std::mem::take(&mut self.input);
        self.settled(&mut i, dots, mm);
        // The cells as set: the governor's brake coarsens the grid, not what stirs the liquid.
        self.widths(&mut i, self.budget().detail / r);
        self.input = i;
        if self.gpu {
            self.fed.push(self.input.clone());
        } else {
            self.core.step(&self.input, &mut self.out);
        }
        self.input.fresh = false;
        self.input.forget = false;
        self.grid = Pushes::measured(&self.out);
        self.steps += 1;
    }

    /// What moves the liquid this step of `dt` s, into its input `i` (`i.cx`, `i.cy` set first):
    /// the shape's moving (or `body`'s, a body that moves by itself, as swipely's dot), `finger`
    /// (px from the shape's middle; one beside the shape is no finger: [`Shape::holds`]), a switch, typing, a burst and being kept stirred, as the
    /// settings say; and the liquid's surface motion (`i.look.motion`). `r`: one
    /// [`UNIT`](crate::pushes::UNIT) on the screen, px (`i.r`, a ripple, set first).
    /// [`Host::step`] runs it; an app that steps its liquid itself runs it too, then hands
    /// [`Host::measured`] what the step gave, so its liquid is pushed as every app's is.
    pub fn push(
        &mut self,
        dt: f32,
        r: f32,
        body: Option<Body>,
        finger: Option<Finger>,
        i: &mut FluidInput,
    ) {
        let lp = self.liquid();
        let mut motion = lp.motion(0.4, SQUASH);
        // Moving › Drift: the wander at rest is a setting, a cheat, 0 by default (Olex 2026-12-18:
        // a thin liquid wobbled on by itself and never stopped: the old rules' Temperature drove
        // a hidden drift at its most, 4, into every liquid).
        motion.drift = self.get(S::DRIFT).clamp(0.0, 4.0);
        let feel = Feel {
            r,
            carry: self.get(S::CARRY),
            move_swirls: self.get(S::MOVE_SWIRLS),
            typing: self.get(S::TYPING),
            stirred: self.get(S::STIRRED).max(std::mem::take(&mut self.stir)),
        };
        // Moving › Snap kick: how hard each snap throws the liquid, for a body that snaps by
        // itself (Swipely's dot: its snaps' kicks) as for a tab switch ([`Host::kick`]) (Olex
        // 2026-12-18: "we don't hide any settings or keep some hidden parameters").
        let shake = self.get(S::SHAKE).max(0.0);
        let kicks: Vec<(f32, f32)>;
        let body = match body {
            Some(b) => {
                kicks = b
                    .ticks
                    .iter()
                    .map(|&(x, y)| (x * shake, y * shake))
                    .collect();
                Some(Body { ticks: &kicks, ..b })
            }
            None => None,
        };
        // What the liquid measured, ripples a second, in the pushes' own unit.
        let k = i.r / r.max(1e-3);
        let grid = Grid {
            flow_x: self.grid.flow_x * k,
            flow_y: self.grid.flow_y * k,
            kinetic: self.grid.kinetic * k * k,
            ..self.grid
        };
        self.pushes.step(
            dt,
            &feel,
            body,
            finger,
            &mut motion,
            &mut self.slosh,
            &grid,
            i,
        );
        i.look.motion = motion;
    }

    /// What the liquid did, read back from a chip the app runs itself (`Chip::run`): it
    /// becomes [`Host::out`], and the surface liquid follows it ([`Host::measured`]).
    pub fn take_out(&mut self, out: FluidOutput) {
        self.measured(&out);
        self.out = out;
    }

    /// What the liquid measured in a step the app took itself ([`Host::push`]): the surface
    /// liquid follows it from the next step on.
    pub fn measured(&mut self, out: &FluidOutput) {
        self.grid = Pushes::measured(out);
    }

    /// What the settings make of the liquid's `i`nput, wherever it runs: the base liquid (its
    /// colour and dye), Pouring's Fade, and its look (Sparkles, Pouring, Glow, Body, Light),
    /// keeping `i`'s own motion. `dots`: how many swipely dots the shape is as big as (sparkles
    /// are counted a dot); `mm`: millimetres a grid unit (a ripple). An app that steps the
    /// liquid itself (swipely's goo dot) runs its input through this, as [`Host::step`] does.
    pub fn settled(&self, i: &mut FluidInput, dots: f32, mm: f32) {
        let v = |s: S| self.vals[s as usize];
        let layer = self.layer();
        let lamp = self.lamp();
        i.ink_fade = v(S::INK_FADE).max(0.0);
        i.base_color = argb(self.body(), self.dye());
        let motion = std::mem::take(&mut i.look.motion);
        i.look = FluidLook {
            density: (v(S::SPARKLE_COUNT) / (260.0 * dots).max(1.0)).clamp(0.0, 400.0),
            brightness: v(S::SPARKLES),
            size: v(S::SPARKLE_SIZE),
            twinkle: v(S::TWINKLE).clamp(0.0, 1.0),
            motion,
            ink: 1.0,
            flake_gloss: FLAKE_GLOSS,
            flake_reflect: v(S::FLAKE_REFLECT),
            flake_glow: v(S::FLAKE_GLOW),
            ink_pour: (0.5 * v(S::INK_POUR)).clamp(0.0, 1.0),
            // Spread (mm² a second) in grid units (ripples) of `mm`: blur = ink_diffusion² ×
            // DIFFUSION (1).
            ink_diffusion: v(S::INK_SPREAD).max(0.0).sqrt() / mm.max(1e-3),
            // The liquid heaps where pushed, as softly as the processor's lets it; how fast its
            // waves run, how the glass holds it and how thick it is are the layer's, as on the
            // graphics chip (which reads them from `layer` itself).
            compress: 1.0,
            wave: PROCESSOR_WAVE * layer.wave() / mm,
            drag: layer.drag(),
            viscosity: layer.nu.max(0.0) / (mm * mm),
            flow_index: layer.flow_index,
            shear: 3.0 * mm / layer.depth.max(0.05),
            shear_time: crate::material::Layer::SHEAR_TIME,
            see_through: SEE_THROUGH,
            surface_from_liquid: 1.0,
            half_x: lamp.half_x(),
            half_y: lamp.half_y(),
            half_z: lamp.half_z(),
            depth_glow: (self.gpu || v(S::GLOW_LIQUID) > 0.0),
            flow_glow: v(S::GLOW_STIR) > 0.0 || v(S::GLOW_SPEED) > 0.0,
            flow_clear: v(S::FLOW_CLEAR) != 0.0,
            soft_edges: EDGE_SOFT,
            cloud: if v(S::FULLNESS) > 0.0 {
                v(S::CLOUD)
            } else {
                0.0
            },
            ..FluidLook::default()
        };
    }

    /// The input the look's uniforms are worked out from ([`Host::uniforms`]): an app that
    /// steps the liquid itself puts its last step's in here.
    pub fn input_mut(&mut self) -> &mut FluidInput {
        &mut self.input
    }

    /// The steps' input since the last call, oldest first, for the liquid on the graphics chip
    /// ([`Host::gpu`]).
    pub fn take_fed(&mut self) -> Vec<FluidInput> {
        std::mem::take(&mut self.fed)
    }

    /// The dome over the shape, for the look (`engine::look::dome`, `maps[5]`): made when its
    /// proportions change, never by its size. Take it before [`Host::uniforms`].
    pub fn shape_dome(&mut self, b: &Shape) {
        let half = b.half().max(1e-3);
        let made = [b.hx / half, b.hy / half, b.rc / half];
        if self.dome_for == Some(made) {
            return;
        }
        let (w, h, rgba) = crate::look::dome::of_box(made[0], made[1], made[2]);
        self.maps[5] = Map {
            w: w as u32,
            h: h as u32,
            rgba,
        };
        self.dome_for = Some(made);
    }

    /// The engine's maps as swipely's goo shader reads them.
    pub fn make_maps(&mut self) {
        let o = &self.out;
        let (cx, cy) = (o.cells_x.max(1) as u32, o.cells_y.max(1) as u32);
        let (cols, rows) = (cx + 2, cy + 2);
        fn drawn(d: bool, m: &[i32], n: u32) -> Option<&[i32]> {
            (d && m.len() >= n as usize).then_some(m)
        }
        let n = cols * rows;
        let [liq, ink, hgt, glints, _, _] = &mut self.maps;
        liq.fill(
            cols,
            rows,
            drawn(o.liquid_drawn, &o.liquid, n),
            STILL,
            false,
        );
        ink.fill(cols, rows, drawn(o.ink_drawn, &o.ink, n), 0, true);
        hgt.fill(
            cols,
            rows,
            drawn(o.height_drawn, &o.height, n),
            STILL,
            false,
        );
        let (gc, gr) = (o.glint_cols.max(1) as u32, o.glint_rows.max(1) as u32);
        let g = (o.glints_drawn && o.glints.len() >= (gc * gr) as usize).then_some(&o.glints[..]);
        glints.fill(gc, gr, g, 0, false);
    }

    /// The look's uniforms, four floats each in `names`' order (`engine::look::wgsl_uniforms`),
    /// then the dot's own block (host.wgsl's `Dot`): what swipely's `GooPass.draw` sets.
    /// `b` is the shape, `at` where it's shown and what presses it.
    pub fn uniforms(&self, names: &[&str], b: &Shape, at: &Shown, out: &mut Vec<f32>) {
        let s = self.dpr;
        let v = |k: S| self.vals[k as usize];
        let fx = self.skin_glow();
        let look = &self.input.look;
        let half = b.half() * s;
        // The skin glow, as `innerGlow` and `put` set it.
        let inner = if fx.strength > 0.0 {
            fx.thickness.max(glow::MIN_SHELL)
        } else {
            0.0
        };
        let (sa, ia) = if inner > 0.0 {
            (
                fx.strength,
                (inner * half).max(0.25 * (inner / 0.01).min(1.0)),
            )
        } else {
            (0.0, 0.0)
        };
        let shallow = self.shallow_now();
        let skin = v(S::SKIN_TIGHT).clamp(0.0, 1.0);
        // Swipely's surface pattern: none when its strength is 0; rings where the stream presses.
        let kind = if v(S::SURFACE_STRENGTH) > 0.0 {
            v(S::SURFACE).round().clamp(0.0, 7.0)
        } else {
            0.0
        };
        let step = self.step_len();
        let k = Ready {
            s,
            cx: at.x,
            cy: at.y,
            r: self.ripple(b),
            lamp: self.lamp(),
            tau: if inner > 0.0 { fx.tau() } else { 0.0 },
            fx,
            look,
            st: &self.slosh,
            flow_lit: if (self.gpu || v(S::GLOW_LIQUID) > 0.0) && look.flow_glow {
                v(S::GLOW_STIR).max(0.0)
            } else {
                0.0
            },
            flow_clr: if look.flow_clear {
                v(S::FLOW_CLEAR).clamp(-1.0, 1.0)
            } else {
                0.0
            },
            // The look thins the water to the text's zone at every pixel (the text map's alpha),
            // the liquid's cells being far coarser than a letter (Olex 2026-12-16: "our mask can
            // follow our letters precisely").
            shoal: if self.text && shallow < 1.0 {
                // The dip, as Swipely's icons' (`sdf::shoal`).
                crate::sdf::shoal(shallow)
            } else {
                0.0
            },
            skin,
            skin_reach: 0.25 * skin / (1.0 - skin).max(0.02),
            fin: at.pointer.unwrap_or((0.0, 0.0)),
            kind,
            ring: match at.pointer {
                Some(p) if kind > 0.0 && v(S::SURFACE_FINGER) > 0.5 => (p.0 * s, p.1 * s),
                _ => (-1e5, -1e5),
            },
            age: self.left.clamp(0.0, step.min(0.05)),
        };
        out.clear();
        for n in names {
            out.extend_from_slice(&self.uniform(n, &k));
        }
        for u in self.dot_block(b, &k, half, (sa, ia)) {
            out.extend_from_slice(&u);
        }
    }

    /// The look's uniform `n`, from what `k` has ready.
    fn uniform(&self, n: &str, k: &Ready) -> [f32; 4] {
        let v = |s: S| self.vals[s as usize];
        let col = |c: i32, sh: u32| ((c as u32 >> sh) & 0xFF) as f32 / 255.0;
        match n {
            "lightCol" => [
                col(k.lamp.color, 16),
                col(k.lamp.color, 8),
                col(k.lamp.color, 0),
                k.lamp.strength,
            ],
            "lamp" => [k.lamp.x, k.lamp.y, k.lamp.z, k.lamp.ambient],
            "emitCol" => [EMISSION, EMISSION, EMISSION, 0.0],
            "cloud" => [v(S::CLOUD).clamp(0.0, 1.0), 0.0, 0.0, 0.0],
            "clr" => [v(S::CLEAR_THIN).clamp(0.0, 3.0), 0.0, 0.0, 0.0],
            "thk" => [0.0, k.flow_clr, 0.0, 0.0],
            // One liquid, poured or not, glows by Liquid colour › Glow: the look's Liquid glow is
            // 1 when it does, and glw.zw (the base's and the poured fluid's) both that less 1.
            "lqG" => [
                if self.gpu || v(S::GLOW_LIQUID) > 0.0 {
                    1.0
                } else {
                    0.0
                },
                k.fx.thickness.clamp(glow::MIN_SHELL, 1.0),
                k.fx.tau(),
                k.flow_lit,
            ],
            "glw" => [
                1.0 - v(S::GLOW_DEPTH).clamp(0.0, 1.0),
                v(S::GLOW_SPEED).max(0.0),
                v(S::GLOW_LIQUID).max(0.0) - 1.0,
                v(S::GLOW_LIQUID).max(0.0) - 1.0,
            ],
            "edgeN" => [k.fx.edge_focus, k.fx.edge_focus, 0.0, 0.0],
            "gelM" => [GLOSS, v(S::REFLECT).clamp(0.0, 1.0), 0.0, 0.0],
            "skinK" => [k.skin, k.skin_reach, 0.0, 0.0],
            "surf" => [
                k.kind,
                v(S::SURFACE_STRENGTH),
                // The look takes it in ripples (a dot an app steps itself: in the dot's radius).
                v(S::SURFACE_SIZE).clamp(0.25, 3.0) * self.input.push_unit,
                k.st.time,
            ],
            "surfF" => [k.ring.0, k.ring.1, 0.0, 0.0],
            "surfM" => [k.st.offset_x, k.st.offset_y, k.st.warp, 0.0],
            "surfK" => [k.st.zoom, k.st.clock, 0.0, 0.0],
            "surfD" => [k.st.m00, k.st.m01, k.st.m10, k.st.m11],
            "surfW" => [k.st.w1x, k.st.w1y, k.st.w2x, k.st.w2y],
            "flowK" => [k.cx * k.s, k.cy * k.s, k.r * k.s, 0.0],
            "flowS" => [k.look.brightness, k.look.size, 0.0, 0.0],
            // The maps shown are this old (s): each sparkle is drawn carried on along the flow
            // since, as in swipely, so they glide between the liquid's steps.
            // (The chip's flow map is in the pushes' own unit, the sparkles' places in ripples.)
            "flowAge" => {
                let unit = if self.gpu { self.input.push_unit } else { 1.0 };
                [k.age * unit, 0.0, 0.0, 0.0]
            }
            "flake" => [
                k.look.flake_gloss,
                k.look.flake_reflect,
                k.look.flake_glow,
                0.0,
            ],
            "liqK" => [k.look.ink, k.look.pearl, 0.0, 0.0],
            "hgtK" => [k.look.surface_from_liquid, k.look.see_through, 0.0, 0.0],
            "fullness" => [v(S::FULLNESS).clamp(0.0, 1.0), 0.0, 0.0, 0.0],
            "fxA" => [k.tau, k.fx.bloom, 0.0, 0.0],
            "fxB" => [0.0; 4],
            "fxF" => [k.fin.0 * k.s, k.fin.1 * k.s, 0.0, 0.0],
            "glowOver" => [0.0; 4],
            // The maps read smooth: no crease at a cell's edge.
            "mapSmooth" => [1.0, 0.0, 0.0, 0.0],
            // Shallows to the pixel: how much thinner the water over the text is, in the
            // height map's depth (2 · its thickness, which moves 0.8 for each 1 of depth), as
            // Oryx has it.
            "shoal" => [k.shoal, 0.0, 0.0, 0.0],
            // On the graphics chip the ink map holds the water's liquids mixed (their colour and
            // dye, straight-blended) and the flow map's blue how much they glow.
            "wdy" => [if self.gpu { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
            _ => [0.0; 4],
        }
    }

    /// The dot's own block of uniforms (host.wgsl's `Dot`): where it is, its grids, its body's
    /// colour, its skin glow (`glow`: strength and reach), and the page.
    fn dot_block(&self, b: &Shape, k: &Ready, half: f32, glow: (f32, f32)) -> [[f32; 4]; 8] {
        let (s, cx, cy) = (k.s, k.cx, k.cy);
        let (sa, ia) = glow;
        let body = self.body();
        let o = &self.out;
        let reach = if o.reach_x > 0.0 {
            (o.reach_x, o.reach_y)
        } else {
            (o.reach.max(1.0), o.reach.max(1.0))
        };
        let on = if self.steps > 0 { 1.0 } else { 0.0 };
        let grid = [
            reach.0,
            reach.1,
            o.cells_x.max(1) as f32,
            o.cells_y.max(1) as f32,
        ];
        let glints = [
            o.glint_cols.max(1) as f32,
            o.glint_rows.max(1) as f32,
            o.glint_cell,
            on,
        ];
        // On the graphics chip, the look reads the chip's own grid and maps, its sparkles'
        // glints map as the chip's step reported it, once it has drawn them.
        #[cfg(feature = "gpu")]
        let (grid, glints) = match self.chip_grid() {
            Some((g, [c, r, cell])) => (g, [c, r, cell, 1.0]),
            None => (grid, glints),
        };
        [
            [cx * s, cy * s, b.rc * s, 0.0],
            grid,
            glints,
            [body[0], body[1], body[2], self.dye()],
            [sa, ia, 1.0, 10.0 * s],
            [EMISSION, EMISSION, EMISSION, 1.0],
            [self.back[0], self.back[1], self.back[2], 0.0],
            [b.hx * s, b.hy * s, half, if self.text { 1.0 } else { 0.0 }],
        ]
    }
}

/// A part of the text with a zone of its own ([`Host::set_text_parts`]): the box `x0..x1`,
/// `y0..y1` (the text's device px) holding it, the circle round that box in place of what lies
/// in it (`circle`: an icon's round backplate) or the letters in it as they are (a label), out to
/// Shallows › Margin, as the text (one setting for both: Olex 2026-12-18, "nothing that
/// controls simulation should be app specific").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub circle: bool,
}
