//! The liquid in the chosen tab's frame, run by the engine's host part (`engine::host::Host`)
//! exactly as Goo lab runs it, in the frame's own outline. This module only turns oryx-win's
//! events into the host's, and the engine's maps into the [`Field`] the frame draws.

use crate::goo::{BODY_DYE, Cell, Field, Physics};
use engine::fluid::{Bucket, FluidInput, FluidOutput};
use engine::host::settings::{S, SETTINGS};
use engine::host::{Host, Shape as HostShape, hue_of};
use std::sync::Arc;

/// How solid the water's own dye is (as the old liquid's `BODY_ALPHA`), for the processor's
/// liquid's undrawn dye map.
const BODY_ALPHA: f32 = 0.46;
/// A move farther than this many DIPs at once (another screen) isn't felt.
const JUMP: f32 = 1500.0;
/// How fast the liquid moves at the walls and in the middle at most, for drawing (as the old
/// liquid's `FAST` and `SHEAR`).
const FAST: f32 = 3.0;
const SHEAR: f32 = 20.0;
/// The look's uniforms' names, as the engine's WGSL look has them.
static LOOK_NAMES: std::sync::LazyLock<Vec<&'static str>> = std::sync::LazyLock::new(engine::look::wgsl_uniforms);
/// The golden angle round the colour wheel, turns: each Random colours pour unlike the last
/// (as Goo lab's).
const GOLDEN: f32 = 0.381_966;

/// The liquid's state: the engine's host part (`engine::host::Host`, exactly as Goo lab runs it:
/// its steps, text shallows, pours, buckets and look), in the frame's own outline; and the
/// field the frame draws, made from its maps.
pub struct EngineGoo {
    /// The liquid, its settings (`host.vals`, Settings → Animation) and what moves it.
    pub host: Host,
    /// The maps the field is made from: the processor's liquid's, or the graphics chip's read
    /// back ([`EngineGoo::read_back`]).
    out: FluidOutput,
    pub physics: Physics,
    /// How it's lit and what its skin and water do to the light.
    pub gel: Gel,
    /// The outline (DIPs from its box's top left), its box's size, where the box is on screen,
    /// and the goo's half thickness (DIPs).
    shape: Vec<(f32, f32)>,
    size: (f32, f32),
    at: Option<(f32, f32)>,
    half: f32,
    pub steps: u64,
    field: Arc<Field>,
    /// The liquid runs on the graphics chip (`engine::gpu::liquid`, as Goo lab's): a step here
    /// only makes its input, kept for [`EngineGoo::take_fed`], and the chip's maps, read back
    /// ([`EngineGoo::read_back`]), make the field.
    pub chip: bool,
    /// The next pour's hue, for a bucket with Random colours when the tab has none (as Goo lab's).
    hue: f32,
    /// The text's shallows' zone as the look draws it to the pixel, and the host's zone it was
    /// made from (`Host::zones_made`): new only when the host made a new one.
    shoal: Option<(u64, Arc<crate::shallows::Shoal>)>,
}

impl Default for EngineGoo {
    fn default() -> Self {
        let mut host = Host::default();
        host.vals = engine_settings();
        EngineGoo {
            host,
            out: FluidOutput::default(),
            physics: Physics::default(),
            gel: Gel::profiled(),
            shape: Vec::new(),
            size: (0.0, 0.0),
            at: None,
            half: 1.0,
            steps: 0,
            field: Arc::new(Field::default()),
            chip: false,
            hue: 0.12,
            shoal: None,
        }
    }
}

/// The engine's settings for Oryx: its "oryx-win" profile (Goo lab's Oryx tab), each setting
/// the profile lacks as made.
pub fn engine_settings() -> Vec<f32> {
    engine::link::profile("oryx-win")
        .filter(|v| v.len() == SETTINGS.len())
        .unwrap_or_else(|| SETTINGS.iter().map(|s| s.default).collect())
}

/// Setting `s` of `vals`, held to its range.
pub fn setting(vals: &[f32], s: S) -> f32 {
    let d = &SETTINGS[s as usize];
    vals.get(s as usize).copied().unwrap_or(d.default).clamp(d.min, d.max)
}

/// The base liquid as the engine's settings make it (Base liquid › Hue, Vividness, Dye, Glow).
pub fn base_liquid(vals: &[f32]) -> Bucket {
    Bucket {
        colour: engine::host::hsv(setting(vals, S::LIQUID_HUE) / 360.0, setting(vals, S::LIQUID_SATURATION)),
        dye: setting(vals, S::LIQUID_DYE) / 100.0,
        glow: setting(vals, S::GLOW_LIQUID),
    }
}

/// The bucket that settings `old` lost to become `new`: one fewer bucket, and the rest as
/// `engine::host::Host::remove_bucket` leaves them when that one is taken away.
fn removed_bucket(old: &[f32], new: &[f32]) -> Option<usize> {
    let buckets = |vals: &[f32]| setting(vals, S::BUCKETS).round() as usize;
    let n = buckets(old);
    if n < 2 || buckets(new) != n - 1 {
        return None;
    }
    let all = S::B1_HUE as usize..S::B1_HUE as usize + Host::BUCKETS * engine::host::settings::BUCKET_SETTINGS;
    (1..=n).find(|&k| {
        let mut host = Host::default();
        host.vals = old.to_vec();
        host.remove_bucket(k) && host.vals[all.clone()] == new[all.clone()]
    })
}

/// What the engine's Performance level spends with settings `vals` and Windows' power mode
/// `power` (Power: Follow system): its frame rate, liquid steps, detail and sparkles.
pub fn budget(vals: &[f32], power: engine::governor::Mode) -> engine::host::perf::Budget {
    engine::host::perf::budget(vals, engine::host::perf::Level::of(vals, power))
}

/// The engine's cells across its dot (5.2 ripples) as Goo lab's (`engine::host::Host::dot_cells`):
/// as many cells a ripple as Feature size holds cells of the level's detail (px a cell), 3.1 to 40.
pub fn grid_cells(vals: &[f32], power: engine::governor::Mode) -> i32 {
    budget(vals, power).dot_cells(setting(vals, S::FEATURE))
}

/// The look's Liquid glow (`glw`) as the engine's settings make it (Glow › From depth, From
/// speed; Base liquid › Glow), as Goo lab's.
pub fn glw(vals: &[f32]) -> [f32; 4] {
    let g = setting(vals, S::GLOW_LIQUID) - 1.0;
    [1.0 - setting(vals, S::GLOW_DEPTH), setting(vals, S::GLOW_SPEED), g, g]
}

/// The liquid layer (Liquid › Viscosity, Flow, Depth, Gravity, Turbulence, Backscatter).
pub fn layer(vals: &[f32]) -> engine::material::Layer {
    let mut host = Host::default();
    host.vals = vals.to_vec();
    host.layer()
}

/// A shape and settings to time the liquid's steps on ([`EngineGoo::costing`]).
pub struct Costing {
    shape: Vec<(f32, f32)>,
    at: (f32, f32),
    half: f32,
    size: (f32, f32),
    vals: Vec<f32>,
}

impl Costing {
    /// See [`EngineGoo::step_costs`]: each level's cells across 5.2 ripples, as Detail makes them.
    pub fn measure(&self) -> Vec<(i32, f32)> {
        const WARM: usize = 3;
        const TIMED: usize = 6;
        let mut out = Vec::new();
        let step = 1.0 / 120.0;
        for &cells in engine::governor::CELLS.iter() {
            let mut g = EngineGoo::default();
            let mut vals = self.vals.clone();
            // The level the goo runs at (Balanced: Windows' power mode as it is on a plugged-in PC).
            vals[S::DETAIL as usize] =
                setting(&vals, S::FEATURE) * 2.0 * engine::fluid::FluidCore::MIN_R / cells as f32;
            vals[S::POWER as usize] = 2.0;
            g.set_engine(&vals);
            g.fit(&self.shape, self.at, self.half);
            g.switch(true, (self.size.0 * 0.3, self.size.1 * 0.5), Some([0.0, 0.8, 0.2]));
            for _ in 0..WARM {
                g.advance(step);
            }
            let t = std::time::Instant::now();
            for _ in 0..TIMED {
                g.advance(step);
            }
            out.push((cells, t.elapsed().as_secs_f32() * 1000.0 / TIMED as f32));
        }
        out
    }
}

impl EngineGoo {
    /// The engine's settings it runs at (Settings → Animation, Goo lab's).
    pub fn vals(&self) -> &[f32] {
        &self.host.vals
    }

    /// The frame's box as the engine's shape: its middle, half its width and height (DIPs); the
    /// outline itself is set apart ([`Host::set_outline`]).
    fn shape_box(&self) -> HostShape {
        HostShape {
            cx: self.size.0 / 2.0,
            cy: self.size.1 / 2.0,
            hx: self.size.0 / 2.0,
            hy: self.size.1 / 2.0,
            rc: 0.0,
        }
    }

    /// DIPs to one of the engine's radii (a ripple): Feature size, at most half the box, as Goo
    /// lab's.
    fn radius(&self) -> f32 {
        self.host.ripple(&self.shape_box()).max(1e-3)
    }

    /// See `goo::Goo::fit`: the outline `shape` (DIPs from its box's top left), the box's top
    /// left `at` on screen, and the goo's half thickness `half` (DIPs).
    pub fn fit(&mut self, shape: &[(f32, f32)], at: (f32, f32), half: f32) {
        // A resize that moves the box's corner moves the liquid with it, so it isn't felt; nor
        // is a jump to another screen.
        let resized = shape != self.shape || half != self.half;
        let size = shape.iter().fold((0.0f32, 0.0f32), |(w, h), &(x, y)| (w.max(x), h.max(y)));
        if let Some(was) = self.at {
            // Each way, how far its two sides moved; what both moved alike is the box moving (felt:
            // the liquid sloshes), the rest is a resize (the walls that moved push the liquid or
            // draw it after them, and it stays where it is on screen). A box that moves while its
            // size wobbles by a pixel is still a box moving.
            let way =
                |near: f32, far: f32| if near * far > 0.0 { near.signum() * near.abs().min(far.abs()) } else { 0.0 };
            let (l, t) = (at.0 - was.0, at.1 - was.1);
            let (rr, bb) = (l + size.0 - self.size.0, t + size.1 - self.size.1);
            let d = if resized { (way(l, rr), way(t, bb)) } else { (l, t) };
            if d.0.hypot(d.1) < JUMP {
                self.host.moved(d.0, d.1);
            }
            if resized {
                // Where the new box's middle is in the old one's, past what it moved.
                self.host.shifted((l + rr) / 2.0 - d.0, (t + bb) / 2.0 - d.1);
            }
        }
        self.at = Some(at);
        if !resized {
            return;
        }
        self.shape = shape.to_vec();
        self.half = half.max(1.0);
        self.size = size;
        let (cx, cy) = (size.0 / 2.0, size.1 / 2.0);
        let outline: Vec<(f32, f32)> = shape.iter().map(|&(x, y)| (x - cx, y - cy)).collect();
        self.host.set_outline((outline.len() >= 3).then_some(&outline[..]));
    }

    /// The text on the liquid, as Goo lab's: `w` × `h` device px of cover (0..255), centred on
    /// the frame's box, `scale` device px a DIP. The water over it is held Text depth deep.
    pub fn set_text(&mut self, w: u32, h: u32, cover: &[u8], scale: f32, parts: &[engine::host::Part]) {
        self.host.dpr = scale.max(0.1);
        self.host.set_text(w, h, cover);
        self.host.set_text_parts(parts);
    }

    /// A character typed (`added`) or taken away at `at` (DIPs in the box): it pushes the liquid
    /// there, out and up as the text goes, back in as it's taken away.
    pub fn typed(&mut self, at: (f32, f32), added: bool) {
        self.host.typed((at.0 - self.size.0 / 2.0, at.1 - self.size.1 / 2.0), added);
    }

    /// The launcher opened: one burst of random swirls all through the liquid.
    pub fn burst(&mut self) {
        self.host.burst();
    }

    /// The tab switched `forward` or back to the pill at `at` (DIPs in the box): as Goo lab's tab
    /// switch, the liquid thrown and Pouring › From bucket's liquid poured in there; with that
    /// bucket's Random colours on, in the tab's icon's hue `colour` (Goo lab's stand-in for it:
    /// a new hue each pour).
    pub fn switch(&mut self, forward: bool, at: (f32, f32), colour: Option<[f32; 3]>) {
        let b = self.shape_box();
        let at = (at.0 - b.cx, at.1 - b.cy);
        let k = setting(&self.host.vals, S::INK_BUCKET).round().max(1.0) as usize;
        let hue = self.host.random_colours(k).then(|| {
            self.hue = (self.hue + GOLDEN) % 1.0;
            colour.and_then(hue_of).unwrap_or(self.hue)
        });
        self.host.pour_from(&b, at, k, hue);
        self.host.switched(forward);
    }

    /// Something keeps it stirred (an answer being written): `level` 0..1.
    pub fn keep_stirred(&mut self, level: f32) {
        self.host.stir(level);
    }

    /// The engine's settings (Settings → Animation, Goo lab's).
    pub fn set_engine(&mut self, vals: &[f32]) {
        if vals.len() == SETTINGS.len() && vals != self.host.vals.as_slice() {
            // A bucket taken away (Settings → Animation → Liquids, as in Goo lab): its liquid in
            // the water turns back into base liquid, as Goo lab's Remove does.
            if let Some(k) = removed_bucket(&self.host.vals, vals) {
                self.host.remove_bucket(k);
            }
            self.host.vals = vals.to_vec();
            self.gel = Gel::from_engine(vals);
        }
    }

    /// Oryx's own settings: the gel body the tab is made of, and how often it's drawn.
    pub fn set_physics(&mut self, physics: Physics) {
        // The engine's Performance level follows Windows' power mode (Power: Follow system);
        // the host starts at the normal one, as Physics does.
        if physics.power != self.physics.power {
            self.host.set_power(physics.power, 60);
        }
        self.physics = physics;
    }

    /// The shape's area, DIPs².
    pub fn area(&self) -> f32 {
        polygon_area(&self.shape)
    }

    /// What a step (with its picture) takes at each of the grid's levels on this shape, ms: a few
    /// steps of a fresh, stirred liquid at each, timed here. For `engine::governor::pick_cells`
    /// (the GPUI Oryx's), which picks the grid once at launch. Empty before the first fit.
    pub fn step_costs(&self) -> Vec<(i32, f32)> {
        self.costing().map(|c| c.measure()).unwrap_or_default()
    }

    /// What [`EngineGoo::step_costs`] needs, to measure on another thread. None before the first fit.
    pub fn costing(&self) -> Option<Costing> {
        let at = self.at?;
        (self.shape.len() >= 3).then(|| Costing {
            shape: self.shape.clone(),
            at,
            half: self.half,
            size: self.size,
            vals: self.host.vals.clone(),
        })
    }

    /// Moves on by `dt` seconds, as Goo lab's (`Host::due`): on the processor at its steps a
    /// second, on the graphics chip one step a frame.
    pub fn advance(&mut self, dt: f32) {
        self.host.gpu = self.chip;
        if self.shape.len() < 3 {
            return;
        }
        let b = self.shape_box();
        let n = self.host.due(dt);
        for _ in 0..n {
            let step = self.host.step_len();
            self.host.step(step, &b, None);
        }
        if n > 0 && !self.chip {
            self.out = self.host.out().clone();
            self.steps += n as u64;
            self.make_field();
        }
    }

    /// How long to wait before the next step may be due, seconds.
    pub fn wait(&self) -> f32 {
        self.host.step_len().max(0.001)
    }

    /// The steps' input since the last call, oldest first, for the liquid on the graphics chip
    /// ([`EngineGoo::chip`]).
    pub fn take_fed(&mut self) -> Vec<FluidInput> {
        self.host.take_fed()
    }

    /// The liquid layer the graphics chip steps (`Host::layer`, as Goo lab's).
    pub fn layer(&self) -> engine::material::Layer {
        self.host.layer()
    }

    /// What the graphics chip's liquid did in its last step, read back
    /// (`engine::host::Chip::run`): the host takes it as its own (`Host::take_out`: how the liquid
    /// moves, for the tab's push back, the sound and how often it's drawn) and the field is made
    /// from its maps.
    pub fn read_back(&mut self, out: FluidOutput) {
        if out.cells_x < 1 || out.cells_y < 1 {
            return;
        }
        self.host.take_out(out);
        self.out = self.host.out().clone();
        self.steps += 1;
        self.make_field();
    }

    /// The liquid as the frame draws it, made anew after each step.
    pub fn field(&self) -> Arc<Field> {
        self.field.clone()
    }

    /// The look's uniforms as Goo lab's (`Host::uniforms`), four floats each in `names`' order.
    pub fn uniforms(&self, names: &[&str]) -> Vec<f32> {
        let b = self.shape_box();
        // No finger on the liquid: Rings under the stream ring where the tab's pour falls.
        let at = engine::host::Shown { x: b.cx, y: b.cy, pointer: self.host.stream(&b) };
        let mut out = Vec::new();
        self.host.uniforms(names, &b, &at, &mut out);
        out.truncate(names.len() * 4);
        out
    }

    /// Makes the [`Field`] from the engine's maps: on the frame's box, its cells as big as the
    /// engine's.
    pub fn make_field(&mut self) {
        self.shoal_now();
        let o = &self.out;
        let r = self.radius();
        let (cx, cy) = (o.cells_x.max(1) as usize, o.cells_y.max(1) as usize);
        let stride = cx + 2;
        // On the graphics chip the maps stay there (engine 0.48.0, GPU maps): its report holds
        // none, only the grid's geometry and readings, and Rune draws the chip's own maps; the
        // field is still made anew every step (Oryx 303: on a grid past the report's empty
        // buffers it never was again, so a resize left a strip and a tab switch the old shallows).
        let maps_here = !self.chip;
        if self.shape.len() < 3 || self.steps == 0 || (maps_here && o.height.len() < stride * (cy + 2)) {
            return;
        }
        // One engine cell, radii and DIPs.
        let h = 2.0 * o.reach_x / cx as f32;
        let cell = h * r;
        let width = ((self.size.0 / cell).ceil() as usize).max(1);
        let height = ((self.size.1 / cell).ceil() as usize).max(1);
        let grid = |x: f32, y: f32| -> (usize, usize) {
            // DIPs in the box to the engine's cell (with its walls, 0..cells + 1).
            let gx = ((x - self.size.0 / 2.0) / r + o.reach_x) / h + 0.5;
            let gy = ((y - self.size.1 / 2.0) / r + o.reach_y) / h + 0.5;
            ((gx.max(0.0) as usize).min(cx + 1), (gy.max(0.0) as usize).min(cy + 1))
        };
        let ev = 6.0 / 127.0;
        let flow = |k: usize| {
            let c = o.liquid[k] as u32;
            ((((c >> 16) & 0xFF) as f32 - 128.0) * ev, (((c >> 8) & 0xFF) as f32 - 128.0) * ev)
        };
        let mut cells = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                let (i, j) = grid((x as f32 + 0.5) * cell, (y as f32 + 0.5) * cell);
                let k = j * stride + i;
                if !maps_here {
                    // How stirred it is, the chip's readings (the rim light's flicker).
                    let stir = 0.75 * o.shear / SHEAR + 0.25 * o.top / FAST;
                    cells.push(Cell { colour: BODY_DYE, amount: BODY_ALPHA, depth: 1.0, tilt: (0.0, 0.0), stir });
                    continue;
                }
                let (colour, amount) = if o.ink_drawn {
                    let c = o.ink[k] as u32;
                    let a = ((c >> 24) & 0xFF) as f32 / 255.0;
                    let ch = |s: u32| ((c >> s) & 0xFF) as f32 / 255.0;
                    // (The chip's map holds the liquids mixed: their colours times their dye.)
                    let un = if self.chip { 1.0 / a.max(1e-3) } else { 1.0 };
                    let c3 = [ch(16) * un, ch(8) * un, ch(0) * un].map(|x| x.min(1.0));
                    if a > 0.0 { (c3, a) } else { (BODY_DYE, 0.0) }
                } else {
                    (BODY_DYE, BODY_ALPHA)
                };
                let (depth, tilt) = if o.height_drawn {
                    let c = o.height[k] as u32;
                    let b = (c & 0xFF) as f32;
                    let thick = ((b - 64.0) / 191.0).clamp(0.0, 1.0);
                    let slope = |s: u32| (((c >> s) & 0xFF) as f32 - 128.0) * 2.0 / 127.0;
                    ((thick - 0.5) / 0.8 + 1.0, (slope(16), slope(8)))
                } else {
                    (1.0, (0.0, 0.0))
                };
                let stir = if o.liquid_drawn {
                    let (u, v) = flow(k);
                    let (l, rr) = (flow(j * stride + i.saturating_sub(1)), flow(j * stride + (i + 1).min(cx + 1)));
                    let (t, b) = (flow(j.saturating_sub(1) * stride + i), flow((j + 1).min(cy + 1) * stride + i));
                    let (ux, vx) = ((rr.0 - l.0) / (2.0 * h), (rr.1 - l.1) / (2.0 * h));
                    let (uy, vy) = ((b.0 - t.0) / (2.0 * h), (b.1 - t.1) / (2.0 * h));
                    let shear = (ux * ux + vx * vx + uy * uy + vy * vy).sqrt();
                    0.75 * shear / SHEAR + 0.25 * (u * u + v * v).sqrt() / FAST
                } else {
                    0.0
                };
                cells.push(Cell { colour, amount, depth, tilt, stir });
            }
        }
        // (Sparkles: none on the graphics chip yet, as in Goo lab.)
        let flakes = Vec::new();
        let push = (o.core_x, o.push[5]);
        let maps = Some(Arc::new(self.maps()));
        self.field = Arc::new(Field {
            width,
            height,
            cells,
            flakes,
            step: self.steps,
            physics: self.physics,
            cell,
            half: self.half / cell,
            quick: o.top * r,
            push,
            maps,
            churn: {
                let st = self.host.slosh();
                [st.energy, st.flow_x, st.flow_y, o.curl, o.shear]
            },
            look: self.uniforms(&LOOK_NAMES[..]),
        });
    }

    /// The text's zone for the look (the host's text map's alpha, device px, on the frame's box
    /// as the text was drawn), made again only when the host made a new zone.
    fn shoal_now(&mut self) {
        let made = self.host.zones_made;
        let amount = self.uniforms(&["shoal"]).first().copied().unwrap_or(0.0);
        let m = &self.host.maps[4];
        let text = m.w * m.h > 1;
        match &mut self.shoal {
            Some((was, s)) if *was == made => {
                if s.amount != amount {
                    Arc::make_mut(s).amount = amount;
                }
            }
            _ => {
                self.shoal = text.then(|| {
                    let zone: Vec<u8> = m.rgba.chunks(4).map(|p| p[3]).collect();
                    let picture = Some((m.w, m.h, Arc::new(zone)));
                    (made, Arc::new(crate::shallows::Shoal { picture, amount, ..Default::default() }))
                });
            }
        }
    }

    /// The engine's maps as swipely's goo shader reads them.
    fn maps(&self) -> Maps {
        let o = &self.out;
        let (cx, cy) = (o.cells_x.max(1) as u32, o.cells_y.max(1) as u32);
        let (cols, rows) = (cx + 2, cy + 2);
        let n = (cols * rows) as usize;
        let take = |m: &[i32]| m[..n.min(m.len())].iter().map(|&c| c as u32).collect::<Vec<u32>>();
        let (gc, gr) = (o.glint_cols.max(0) as u32, o.glint_rows.max(0) as u32);
        let s = self.host.slosh();
        Maps {
            cols,
            rows,
            liquid: if o.liquid_drawn { take(&o.liquid) } else { Vec::new() },
            ink: if o.ink_drawn {
                o.ink[..n.min(o.ink.len())].iter().map(|&c| premultiplied(c as u32)).collect()
            } else {
                Vec::new()
            },
            height: if o.height_drawn { take(&o.height) } else { Vec::new() },
            glint_cols: gc,
            glint_rows: gr,
            glint_cell: o.glint_cell,
            glints: if o.glints_drawn {
                o.glints[..((gc * gr) as usize).min(o.glints.len())].iter().map(|&c| c as u32).collect()
            } else {
                Vec::new()
            },
            reach: (o.reach_x, o.reach_y),
            cells: (cx as f32, cy as f32),
            radius: self.radius(),
            middle: (self.size.0 / 2.0, self.size.1 / 2.0),
            look: self.host.input().look,
            surface: SurfaceState {
                time: s.time,
                offset: (s.offset_x, s.offset_y),
                warp: s.warp,
                zoom: s.zoom,
                clock: s.clock,
                turn: [s.m00, s.m01, s.m10, s.m11],
                waves: [s.w1x, s.w1y, s.w2x, s.w2y],
            },
            base: (BODY_DYE, BODY_ALPHA),
            gel: self.gel,
            shoal: self.shoal.as_ref().map(|(_, s)| s.clone()),
            glw: glw(&self.host.vals),
            chip: self.chip,
        }
    }
}

/// An argb colour premultiplied by its alpha, as Android's bitmaps hold it (Skia's rounding),
/// so the dye map is read as swipely's shader reads it.
fn premultiplied(c: u32) -> u32 {
    let a = c >> 24;
    let mul = |v: u32| {
        let x = v * a + 128;
        (x + (x >> 8)) >> 8
    };
    (a << 24) | (mul((c >> 16) & 0xFF) << 16) | (mul((c >> 8) & 0xFF) << 8) | mul(c & 0xFF)
}

/// The surface liquid's state as swipely's shader takes it (its surfM, surfK, surfD, surfW).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SurfaceState {
    pub time: f32,
    pub offset: (f32, f32),
    pub warp: f32,
    pub zoom: f32,
    pub clock: f32,
    pub turn: [f32; 4],
    pub waves: [f32; 4],
}

/// The engine's maps, as swipely's goo shader reads them: the flow, the dye (premultiplied) and
/// the surface, `cols` by `rows` (the grid's cells and a wall each side), each argb; the
/// sparkles' glints, `glint_cols` by `glint_rows`; an empty map isn't drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Maps {
    pub cols: u32,
    pub rows: u32,
    pub liquid: Vec<u32>,
    pub ink: Vec<u32>,
    pub height: Vec<u32>,
    pub glint_cols: u32,
    pub glint_rows: u32,
    pub glint_cell: f32,
    pub glints: Vec<u32>,
    /// How far the grid reaches each way, radii, and its cells across and down.
    pub reach: (f32, f32),
    pub cells: (f32, f32),
    /// One radius, DIPs, and the liquid's middle, DIPs from its box's top left.
    pub radius: f32,
    pub middle: (f32, f32),
    /// Its sparkles' and ink's look, as the engine had it.
    pub look: engine::fluid::FluidLook,
    pub surface: SurfaceState,
    /// The water's own dye (sRGB) and how solid it is.
    pub base: ([f32; 3], f32),
    pub gel: Gel,
    /// What lies on the liquid, for the look to draw the shallows' edge to the pixel.
    pub shoal: Option<Arc<crate::shallows::Shoal>>,
    /// The look's Liquid glow (its `glw`: 1 less Glow from depth, Glow from speed, and the base
    /// liquid's and the pours' Glow less 1).
    pub glw: [f32; 4],
    /// The liquid runs on the graphics chip: the dye map holds the liquids mixed (the look's
    /// `wdy`), and the chip's own maps are drawn.
    pub chip: bool,
}

/// How the goo is lit and what its skin and water do to the light: swipely's Goo and Lamp
/// settings, as its `GooPass.gel` and `innerGlow` take them. The defaults are Olex's, from his swipely settings of 2026-11-30
/// (build/scratch/swipely-settings-2026-11-30.json on the PC).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gel {
    pub fullness: f32,
    pub gloss: f32,
    pub reflect: f32,
    pub cloud: f32,
    pub clear_thin: f32,
    pub clear_thick: bool,
    pub skin_tight: f32,
    pub liquid_glow: f32,
    pub flow_glow: f32,
    pub flow_clear: f32,
    /// The surface pattern (0 none, 1 ripples … 7 bubbles), its strength and size.
    pub surface: i32,
    pub surface_strength: f32,
    pub surface_size: f32,
    pub lamp: engine::frame::lamp::Lamp,
    /// The Emission colour (sRGB): the skin's glow and the sparkles' own light.
    pub emission: [f32; 3],
    /// Skin glow on, and its shell.
    pub inner: bool,
    pub glow: engine::frame::glow::InnerFx,
    /// How soft the goo's edge is, DIPs (0 crisp).
    pub soft: f32,
    /// The sparkles' own gloss, reflection and glow (less than 0: the skin's).
    pub flake_gloss: f32,
    pub flake_reflect: f32,
    pub flake_glow: f32,
}

impl Default for Gel {
    fn default() -> Self {
        use engine::frame::{glow::InnerFx, lamp};
        let grey = 0x9d as f32 / 255.0;
        Gel {
            fullness: 1.0,
            gloss: 0.0,
            reflect: 1.0,
            cloud: 0.0,
            clear_thin: 3.0,
            clear_thick: false,
            skin_tight: 0.5,
            liquid_glow: 1.29,
            flow_glow: 3.0,
            flow_clear: -1.0,
            surface: 0,
            surface_strength: 0.0,
            surface_size: 1.0,
            // The lamp off and the room dark: the goo shows only its own light.
            lamp: lamp::Lamp::of(Some(false), None, Some(100), Some(359), Some(13), Some(0)),
            emission: [grey; 3],
            inner: true,
            glow: InnerFx { thickness: 0.005, strength: 0.88, clarity: 1.0, edge_focus: 3.37, ..InnerFx::default() },
            soft: 0.0,
            flake_gloss: 0.72,
            flake_reflect: 1.0,
            flake_glow: 3.0,
        }
    }
}

impl Gel {
    /// The look as the engine's Oryx profile has it (Goo lab's Look and Lamp settings), the rest
    /// as [`Gel::default`].
    pub fn profiled() -> Gel {
        match engine::link::profile("oryx-win") {
            Some(vals) if vals.len() == SETTINGS.len() => Gel::from_engine(&vals),
            _ => Gel::default(),
        }
    }

    /// The look as the engine's settings `vals` make it (Body, Skin, Light, Glow, Sparkles), the
    /// rest as [`Gel::default`].
    pub fn from_engine(vals: &[f32]) -> Gel {
        let v =
            |name: &str| engine::host::settings::SETTINGS.iter().position(|s| s.name == name).map_or(0.0, |i| vals[i]);
        let d = Gel::default();
        let pct = v("lamp").round() as i32;
        Gel {
            fullness: v("fullness"),
            reflect: v("reflect"),
            cloud: v("cloud"),
            clear_thin: v("clear_thin"),
            skin_tight: v("skin_tight"),
            // Liquid glow is the base liquid's Glow (Base liquid › Glow) since engine 0.37.0.
            liquid_glow: v("glow_liquid"),
            flow_glow: v("glow_stir"),
            flow_clear: v("flow_clear"),
            surface: v("surface").round() as i32,
            surface_strength: v("surface_strength"),
            surface_size: v("surface_size"),
            lamp: engine::frame::lamp::Lamp::of(
                Some(pct > 0),
                None,
                Some(pct),
                Some(v("lamp_direction").round() as i32),
                Some(v("lamp_height").round() as i32),
                Some(v("ambient").round() as i32),
            ),
            glow: engine::frame::glow::InnerFx {
                thickness: v("glow_thickness"),
                strength: v("glow"),
                clarity: v("glow_clarity"),
                bloom: v("bloom"),
                ..d.glow
            },
            flake_reflect: v("flake_reflect"),
            flake_glow: v("flake_glow"),
            ..d
        }
    }
}

/// The area inside `points` (shoelace), in their units squared.
fn polygon_area(points: &[(f32, f32)]) -> f32 {
    let n = points.len();
    let mut a = 0.0;
    for k in 0..n {
        let (x0, y0) = points[k];
        let (x1, y1) = points[(k + 1) % n];
        a += x0 * y1 - x1 * y0;
    }
    (a / 2.0).abs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::governor::Mode;

    /// The frame: a rounded rectangle `w` by `h` DIPs.
    fn frame(w: f32, h: f32) -> Vec<(f32, f32)> {
        let round = h * 0.45;
        let mut p = Vec::new();
        for (cx, cy, a0) in
            [(w - round, h - round, 0.0f32), (round, h - round, 90.0), (round, round, 180.0), (w - round, round, 270.0)]
        {
            for k in 0..=6 {
                let a = (a0 + 15.0 * k as f32).to_radians();
                p.push((cx + round * a.cos(), cy + round * a.sin()));
            }
        }
        p
    }

    /// Oryx's liquid and Goo lab's (`engine::host::Host`, as `engine/playground`'s `Goo` runs it),
    /// given the same settings and the same things happening, are given the same steps and draw
    /// with the same look: no difference but the shape's own outline and where it's shown
    /// (Olex 2026-12-15: "There should be 0 difference between how goolab and oryx win work!").
    #[test]
    fn oryx_runs_its_liquid_exactly_as_goo_lab_does() {
        for chip in [false, true] {
            runs_as_goo_lab_does(chip);
        }
    }

    fn runs_as_goo_lab_does(chip: bool) {
        let mut vals = engine_settings();
        vals[S::BUCKETS as usize] = 2.0;
        vals[S::INK_BUCKET as usize] = 2.0;
        vals[S::SHALLOW as usize] = 0.0;
        let (w, h) = (560.0, 40.0);
        let mut oryx = EngineGoo { chip, ..EngineGoo::default() };
        oryx.set_engine(&vals);
        oryx.fit(&frame(w, h), (100.0, 100.0), h / 2.0);
        // Goo lab's shape, given Oryx's outline.
        let mut lab = Host::default();
        lab.gpu = chip;
        lab.vals = vals.clone();
        let outline: Vec<_> = frame(w, h).iter().map(|p| (p.0 - w / 2.0, p.1 - h / 2.0)).collect();
        lab.set_outline(Some(&outline));
        let shape = HostShape { cx: w / 2.0, cy: h / 2.0, hx: w / 2.0, hy: h / 2.0, rc: 0.0 };
        let cover: Vec<u8> = (0..(w * h) as usize).map(|k| if (k % w as usize) < 120 { 255 } else { 0 }).collect();
        oryx.set_text(w as u32, h as u32, &cover, 1.0, &[]);
        lab.set_text(w as u32, h as u32, &cover);
        let same = |oryx: &EngineGoo, lab: &Host, when: &str| {
            let strip = |i: &FluidInput| format!("{:?}", FluidInput { domain: None, ..i.clone() });
            let (a, b) = (strip(oryx.host.input()), strip(lab.input()));
            if let Some(k) = a.split(", ").zip(b.split(", ")).position(|(x, y)| x != y) {
                let near = |s: &str| s.split(", ").skip(k.saturating_sub(3)).take(6).collect::<Vec<_>>().join(", ");
                panic!("the steps' input {when}: oryx …{}… lab …{}…", near(&a), near(&b));
            }
            assert_eq!(a.len(), b.len(), "the steps' input {when}");
            let names = engine::look::wgsl_uniforms();
            let at = engine::host::Shown { x: shape.cx, y: shape.cy, pointer: None };
            let mut theirs = Vec::new();
            lab.uniforms(&names, &shape, &at, &mut theirs);
            let ours = oryx.uniforms(&names);
            for (k, n) in names.iter().enumerate().filter(|(_, n)| !["flowK", "fxF", "surfF"].contains(n)) {
                assert_eq!(ours[k * 4..k * 4 + 4], theirs[k * 4..k * 4 + 4], "look uniform {n} {when}");
            }
        };
        for (n, dt) in [1.0 / 60.0, 1.0 / 144.0, 1.0 / 30.0].into_iter().cycle().take(40).enumerate() {
            if n == 3 {
                oryx.typed((200.0, 20.0), true);
                lab.typed((200.0 - w / 2.0, 0.0), true);
            }
            if n == 5 {
                // Bucket 2's colours as made aren't random: both pour its own colour.
                oryx.switch(true, (400.0, 20.0), Some([0.1, 0.5, 0.9]));
                lab.pour_from(&shape, (400.0 - w / 2.0, 0.0), 2, None);
                lab.switched(true);
            }
            if n == 9 {
                oryx.burst();
                lab.burst();
            }
            oryx.advance(dt);
            // Goo lab's frame (engine/playground goo.rs `advance`).
            for _ in 0..lab.due(dt) {
                let step = lab.step_len();
                lab.step(step, &shape, None);
            }
            same(&oryx, &lab, &format!("after frame {n} (chip {chip})"));
            if chip {
                let strip = |f: Vec<FluidInput>| {
                    format!("{:?}", f.into_iter().map(|i| FluidInput { domain: None, ..i }).collect::<Vec<_>>())
                };
                assert!(strip(oryx.take_fed()) == strip(lab.take_fed()), "the chip's steps after frame {n}");
            }
        }
    }

    /// The text's zone the engine makes (its letters grown, merged and shrunk) is what the look
    /// draws its shallows from at every pixel, new each time the text changes (Olex 2026-12-16:
    /// "our mask can follow our letters precisely").
    #[test]
    fn the_look_draws_the_shallows_from_the_engines_zone_of_the_text() {
        let (w, h) = (300.0, 40.0);
        let mut g = EngineGoo::default();
        g.fit(&frame(w, h), (0.0, 0.0), h / 2.0);
        // Two letters 4 px apart.
        let cover = |gap: usize| -> Vec<u8> {
            (0..(w * h) as usize)
                .map(|k| {
                    let (x, y) = (k % w as usize, k / w as usize);
                    let letter = (100..110).contains(&x) || (110 + gap..120 + gap).contains(&x);
                    if letter && (12..28).contains(&y) { 255 } else { 0 }
                })
                .collect()
        };
        g.set_text(w as u32, h as u32, &cover(4), 1.0, &[]);
        g.advance(0.05);
        g.make_field();
        let maps = g.field.maps.clone().expect("maps");
        let shoal = maps.shoal.clone().expect("the zone reaches the look");
        assert!(shoal.amount > 0.0, "the look thins the water to it");
        let (zw, zh, zone) = shoal.picture.clone().expect("as a picture");
        assert_eq!((zw, zh), (w as u32, h as u32));
        let m = &g.host.maps[4];
        assert!(zone.iter().zip(m.rgba.chunks(4)).all(|(&z, p)| z == p[3]), "the engine's own zone");
        assert_eq!(zone[20 * w as usize + 112], 255, "the gap between the letters closed");
        g.advance(0.05);
        g.make_field();
        let again = g.field.maps.clone().and_then(|m| m.shoal.clone()).expect("still there");
        assert!(Arc::ptr_eq(&shoal, &again), "the same zone kept while the text stays");
        g.set_text(w as u32, h as u32, &cover(30), 1.0, &[]);
        g.advance(0.05);
        g.make_field();
        let new = g.field.maps.clone().and_then(|m| m.shoal.clone()).expect("new text");
        assert!(!Arc::ptr_eq(&shoal, &new), "a new zone for new text");
    }

    /// A bucket taken away in Settings turns its liquid in the water back into base liquid, as
    /// Goo lab's Remove does: the running liquid is told which one went.
    #[test]
    fn a_bucket_taken_away_in_settings_is_taken_away_from_the_running_liquid() {
        let mut vals = engine_settings();
        let mut made = Host::default();
        made.vals = vals.clone();
        made.add_bucket();
        made.add_bucket();
        vals = made.vals.clone();
        let mut g = EngineGoo { chip: true, ..EngineGoo::default() };
        g.set_engine(&vals);
        g.fit(&frame(300.0, 40.0), (0.0, 0.0), 20.0);
        // As the Liquids category's Remove: bucket 2 of 3.
        made.remove_bucket(2);
        g.set_engine(&made.vals);
        g.advance(0.05);
        let fed = g.take_fed();
        assert_eq!(fed.first().and_then(|i| i.removed), Some(2), "the chip's first step after takes bucket 2 away");
        assert_eq!(removed_bucket(&made.vals, &made.vals), None, "no bucket went when none did");
    }

    /// Every engine setting Settings → Animation shows reaches Oryx's running liquid: changed,
    /// the steps the chip runs, the look or the layer change (Olex 2026-12-15: "make sure margins
    /// and all other settings are working").
    #[test]
    fn every_setting_oryx_shows_reaches_its_liquid() {
        let (w, h) = (560.0, 40.0);
        let cover: Vec<u8> = (0..(w * h) as usize)
            .map(
                |k| if (40..160).contains(&(k % w as usize)) && (10..30).contains(&(k / w as usize)) { 255 } else { 0 },
            )
            .collect();
        let run = |vals: &[f32]| {
            let mut g = EngineGoo { chip: true, ..EngineGoo::default() };
            g.set_engine(vals);
            g.fit(&frame(w, h), (0.0, 0.0), h / 2.0);
            g.set_text(w as u32, h as u32, &cover, 1.0, &[]);
            let mut out = String::new();
            for n in 0..12 {
                if n == 2 {
                    g.typed((150.0, 20.0), true);
                    g.switch(true, (400.0, 20.0), Some([0.1, 0.5, 0.9]));
                }
                g.advance(1.0 / 60.0);
                for i in g.take_fed() {
                    out += &format!("{:?}", FluidInput { domain: None, ..i });
                }
            }
            out += &format!("{:?}{:?}{:?}", g.uniforms(&LOOK_NAMES[..]), g.layer(), g.gel);
            // The text's zone, which the look draws its dip from (the text's settings work there).
            out += &format!("{:?}", g.host.maps[4].rgba);
            // The tab's gel body (the Gel body group), as the frame's spring takes it.
            out += &format!("{:?}", crate::goo::Physics::from_engine(vals).body);
            // What the Performance level spends (the launcher's governor aims at its frame rate).
            out += &format!("{:?}", g.host.budget());
            out
        };
        // A surface pattern on, so its own settings do something.
        let mut base = engine_settings();
        base[S::SURFACE as usize] = 1.0;
        base[S::SURFACE_STRENGTH as usize] = 0.5;
        let mut dead = Vec::new();
        for (i, d) in SETTINGS.iter().enumerate() {
            if engine::host::settings::lab_only(d.name) || !engine::host::settings::shown(i, &base) {
                continue;
            }
            // A bucket's setting, poured from that bucket.
            let mut from = base.clone();
            let first = S::B1_HUE as usize;
            if i >= first && i < first + Host::BUCKETS * engine::host::settings::BUCKET_SETTINGS {
                from[S::INK_BUCKET as usize] = ((i - first) / engine::host::settings::BUCKET_SETTINGS + 1) as f32;
            }
            // A Performance level's setting, at that level.
            if d.group == "Performance" && i != S::POWER as usize {
                from[S::POWER as usize] = if d.name.starts_with("saver") {
                    1.0
                } else if d.name.starts_with("smooth") {
                    3.0
                } else {
                    2.0
                };
            }
            let mut vals = from.clone();
            let far = if from[i] - d.min > d.max - from[i] { d.min } else { d.max };
            // Halfway; a switch (step 1, a checkbox) all the way.
            vals[i] = if d.step >= 1.0 { far } else { from[i] + (far - from[i]) * 0.5 };
            if run(&vals) == run(&from) {
                dead.push(d.name);
            }
        }
        assert!(dead.is_empty(), "settings that change nothing in Oryx's liquid: {dead:?}");
    }

    fn goo() -> EngineGoo {
        let mut g = EngineGoo::default();
        g.fit(&frame(560.0, 40.0), (100.0, 100.0), 20.0);
        g
    }

    #[test]
    fn it_fills_the_frame_and_draws_it() {
        let mut g = goo();
        g.advance(0.2);
        let f = g.field();
        assert!(f.width > 5 * f.height && f.width * f.height > 100, "{} {}", f.width, f.height);
        assert!((f.width as f32 * f.cell - 560.0).abs() <= f.cell + 0.01);
        assert!(f.cells.iter().all(|c| c.depth.is_finite() && c.stir.is_finite() && c.amount >= 0.0));
    }

    #[test]
    fn a_switch_pours_its_colour_where_the_tab_is_and_sloshes() {
        let mut g = goo();
        g.advance(0.1);
        let calm = g.field().quick;
        g.switch(true, (80.0, 20.0), Some([0.0, 0.8, 0.2]));
        for _ in 0..60 {
            g.advance(1.0 / 60.0);
        }
        let f = g.field();
        assert!(f.quick > calm, "{} {calm}", f.quick);
        let at = |x: f32| f.at(x / f.cell, 20.0 / f.cell);
        // Greener at the new tab than at the far end.
        assert!(at(80.0).colour[1] > at(500.0).colour[1] + 0.1, "{:?} {:?}", at(80.0), at(500.0));
        assert!(f.push.0.is_finite() && f.push.1.is_finite());
    }

    #[test]
    fn a_frame_grown_to_the_right_keeps_its_liquid_on_screen() {
        let mut g = goo();
        g.advance(0.2);
        // The left edge stays, the right goes out 100 DIPs: the box's middle moves 50 right.
        g.fit(&frame(660.0, 40.0), (100.0, 100.0), 20.0);
        let r = g.radius();
        // It isn't felt as the window moving.
        assert_eq!(g.host.lag(), (0.0, 0.0));
        g.advance(1.0 / 120.0);
        let i = g.host.input();
        assert!((i.shift_x - 50.0 / r).abs() < 1e-4 && i.shift_y.abs() < 1e-4, "{} {}", i.shift_x, i.shift_y);
        g.advance(1.0 / 120.0);
        assert_eq!((g.host.input().shift_x, g.host.input().shift_y), (0.0, 0.0));
        assert!(g.field().quick > 0.0);
    }

    #[test]
    fn it_times_its_steps_at_each_grid_level() {
        assert!(EngineGoo::default().step_costs().is_empty());
        let costs = goo().step_costs();
        let levels: Vec<i32> = costs.iter().map(|c| c.0).collect();
        assert_eq!(levels, engine::governor::CELLS);
        assert!(costs.iter().all(|c| c.1 > 0.0 && c.1.is_finite()), "{costs:?}");
        // The finest grid costs more than the coarsest.
        assert!(costs[3].1 > costs[0].1, "{costs:?}");
    }

    #[test]
    fn idle_it_rests_unless_drift_keeps_it_moving() {
        // Engine 0.48 (Olex 2026-12-18: "get rid of breaking parameters or uncontrollable
        // behaviors"): the idle wander was a hidden drift, always on, that kept a thin liquid
        // moving faster and faster. It is Moving › Drift now, a cheat, 0 by default: left alone
        // the liquid comes to rest, and Drift keeps it moving.
        let idle = |drift: f32| {
            let mut g = goo();
            let mut vals = g.host.vals.clone();
            vals[S::DRIFT as usize] = drift;
            g.set_engine(&vals);
            for _ in 0..600 {
                g.advance(1.0 / 60.0);
            }
            let mut least = f32::MAX;
            for _ in 0..600 {
                g.advance(1.0 / 60.0);
                least = least.min(g.field().quick);
            }
            least
        };
        let (rest, drifting) = (idle(0.0), idle(4.0));
        assert!(rest < 0.1, "left alone it kept moving: {rest}");
        assert!(drifting > 1.0, "Drift moved nothing: {drifting}");
    }

    #[test]
    fn a_window_moving_in_steps_is_felt_smoothly_and_a_jump_isnt() {
        let mut g = goo();
        g.advance(0.2);
        // Dragged right 300 DIPs a second, in 20 DIP steps every 4 liquid steps.
        let mut x = 100.0;
        let mut speeds = vec![];
        for s in 0..60 {
            if s % 4 == 0 {
                x += 20.0;
                g.fit(&frame(560.0, 40.0), (x, 100.0), 20.0);
            }
            g.advance(1.0 / 60.0);
            speeds.push(g.host.input().body_vx / setting(g.vals(), S::CARRY));
        }
        // It never feels the liquid going back the other way, and it settles on the drag's speed.
        assert!(speeds.iter().all(|&v| v > -1.0), "{speeds:?}");
        let late = &speeds[40..];
        assert!(late.iter().all(|&v| (v - 300.0).abs() < 150.0), "{late:?}");
        // Onto another screen: not felt.
        let before = g.host.input().body_vx;
        g.fit(&frame(560.0, 40.0), (x + 3000.0, 100.0), 20.0);
        assert!(g.host.lag().0.abs() < 40.0);
        assert!(before.is_finite());
    }

    #[test]
    fn typing_and_moving_stir_it_and_it_calms() {
        let mut g = goo();
        g.advance(0.5);
        g.typed((300.0, 25.0), true);
        g.fit(&frame(560.0, 40.0), (140.0, 100.0), 20.0);
        g.advance(1.0 / 60.0);
        g.fit(&frame(560.0, 40.0), (140.0, 100.0), 20.0);
        for _ in 0..10 {
            g.advance(1.0 / 60.0);
        }
        let stirred = g.field().quick;
        assert!(stirred > 0.0);
        for _ in 0..600 {
            g.advance(1.0 / 60.0);
        }
        assert!(g.field().quick < stirred, "{} {stirred}", g.field().quick);
    }

    #[test]
    fn opening_bursts_the_still_liquid_into_swirls() {
        let mut g = goo();
        for _ in 0..300 {
            g.advance(1.0 / 60.0);
        }
        let still = g.field().quick;
        g.burst();
        for _ in 0..6 {
            g.advance(1.0 / 60.0);
        }
        assert!(g.field().quick > 5.0 * still.max(0.5), "{still} {}", g.field().quick);
    }

    #[test]
    fn a_drag_piles_the_liquid_against_the_back_wall() {
        let mut g = goo();
        g.physics.move_swirls = 0.0;
        for _ in 0..120 {
            g.advance(1.0 / 60.0);
        }
        // Dragged right, speeding up.
        let mut x = 100.0;
        for s in 0..12 {
            x += 4.0 * s as f32;
            g.fit(&frame(560.0, 40.0), (x, 100.0), 20.0);
            g.advance(1.0 / 60.0);
        }
        let f = g.field();
        let third = |a: usize, b: usize| {
            let mut d = 0.0;
            for y in 0..f.height {
                for x in a..b {
                    d += f.cells[y * f.width + x].depth;
                }
            }
            d / ((b - a) * f.height) as f32
        };
        let (left, right) = (third(0, f.width / 3), third(2 * f.width / 3, f.width));
        assert!(left > right + 0.05, "{left} {right}");
    }

    #[test]
    fn on_the_graphics_chip_a_switch_pours_the_base_liquid_in_the_tabs_colour() {
        // 2026-12-15: Oryx on engine 0.38 showed no ink: the chip's liquids are the base liquid
        // and buckets, and Oryx gave neither, so its pours were clear water. Its steps now carry
        // the base liquid and buckets as Goo lab's do, a switch pouring from Pouring › From
        // bucket as Goo lab's tab switch does, in the tab's hue when that bucket's colours are
        // random.
        let mut g = goo();
        g.chip = true;
        g.switch(true, (80.0, 20.0), Some([0.0, 0.8, 0.2]));
        g.advance(1.0 / 60.0);
        let fed = g.take_fed();
        let i = fed.last().expect("a step for the chip");
        let base = base_liquid(&engine_settings());
        assert!(i.base.dye > 0.3 && i.base == base, "{:?}", i.base);
        let k = setting(g.vals(), S::INK_BUCKET).round().max(1.0) as usize;
        assert_eq!(i.pour_from, k);
        assert_eq!((i.ink_color as u32) >> 24, 0xFF, "the pour is solid");
        if g.host.random_colours(k) {
            let c = i.ink_color as u32;
            let rgb = [(c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF].map(|v| v as f32 / 255.0);
            let hue = hue_of(rgb).expect("a coloured pour");
            assert!((hue - hue_of([0.0, 0.8, 0.2]).unwrap()).abs() < 0.02, "in the tab's hue: {hue}");
        }
        // What it did, read back, makes the field the frame draws. The chip keeps its maps
        // (engine 0.48.0): the report has none, and the field is still made, every step.
        let report = |cols: i32, rows: i32| FluidOutput {
            cells_x: cols,
            cells_y: rows,
            reach_x: 6.0,
            reach_y: 3.0,
            reach: 6.0,
            ..FluidOutput::default()
        };
        g.read_back(report(10, 4));
        let f = g.field();
        assert_eq!(f.step, g.steps, "the field made after the step");
        assert!(f.maps.as_ref().is_some_and(|m| m.chip), "the field's maps say they're the chip's");
        assert!(!f.cells.is_empty(), "a field made without the processor's maps");
        assert!(f.cells.iter().all(|c| c.amount == BODY_ALPHA && c.depth == 1.0));
    }

    #[test]
    fn on_the_graphics_chip_a_grid_bigger_than_the_reports_buffers_still_makes_the_field() {
        // Oryx 303 (Olex 2026-12-18): the chip's report keeps its maps on the chip, its buffers
        // only as big as an 82-cell grid; a field never made past that kept the old grid (a strip
        // left bare once the input grew) and the old tab's shallows.
        let mut g = goo();
        g.chip = true;
        g.switch(true, (80.0, 20.0), Some([0.0, 0.8, 0.2]));
        g.advance(1.0 / 60.0);
        for (k, cols) in [(1, 334), (2, 380)] {
            g.read_back(FluidOutput {
                cells_x: cols,
                cells_y: 50,
                reach_x: 16.7,
                reach_y: 2.5,
                reach: 16.7,
                ..FluidOutput::default()
            });
            let f = g.field();
            assert_eq!(f.step, k, "the field made anew after step {k}");
            assert_eq!(f.cells.len(), f.width * f.height);
        }
    }

    #[test]
    fn the_engines_oryx_profile_is_oryxs_look_and_liquid() {
        assert_eq!(Gel::profiled(), Gel::default());
        // All but the grid, which is now Feature size over the level's detail (as Goo lab's).
        let vals = engine_settings();
        assert_eq!(
            Physics::profiled(),
            Physics { detail: grid_cells(&vals, Mode::Normal) as f32, ..Physics::default() }
        );
    }

    #[test]
    fn the_grid_is_feature_size_over_the_levels_detail_as_in_goo_lab() {
        let mut vals = engine_settings();
        vals[S::FEATURE as usize] = 14.0;
        vals[S::DETAIL as usize] = 1.82;
        // Balanced's detail (Windows' normal power mode): 14 / 1.82 cells a ripple, across the dot's 5.2 ripples.
        assert_eq!(grid_cells(&vals, Mode::Normal), 40);
        vals[S::DETAIL as usize] = 0.91;
        assert_eq!(grid_cells(&vals, Mode::Normal), 80, "half the px a cell, twice the cells");
        vals[S::DETAIL as usize] = 8.0;
        assert_eq!(grid_cells(&vals, Mode::Normal), 16, "held at 3.1 cells a ripple");
        let p = Physics::from_engine(&vals);
        assert_eq!((p.ripple, p.detail), (14.0, 16.0));
        // Energy saver: the Battery saver level's own detail; Power can pick a level whatever the mode.
        vals[S::SAVER_DETAIL as usize] = 3.64;
        assert_eq!(grid_cells(&vals, Mode::Battery), 20);
        vals[S::POWER as usize] = 1.0;
        assert_eq!(grid_cells(&vals, Mode::Normal), 20);
    }

    #[test]
    fn the_hosts_level_follows_windows_power_mode() {
        let mut g = EngineGoo::default();
        g.set_physics(Physics { power: Mode::Battery, ..Physics::default() });
        assert_eq!(g.host.level(), engine::host::perf::Level::Saver);
        g.set_physics(Physics::default());
        assert_eq!(g.host.level(), engine::host::perf::Level::Balanced);
    }

    #[test]
    fn engine_settings_saved_in_oryx_reach_its_liquid() {
        let mut config = crate::config::Config::default();
        config.set_engine("detail", 0.91);
        config.set_engine("feature", 20.0);
        config.set_engine("nu", 1e9);
        let vals = config.engine_vals();
        assert_eq!(vals[S::DETAIL as usize], 0.91);
        assert_eq!(vals[S::NU as usize], SETTINGS[S::NU as usize].max, "held to its range");
        let p = config.goo_physics();
        assert_eq!(p.ripple, 20.0);
        assert_eq!(p.detail, grid_cells(&vals, Mode::Normal) as f32);
        let mut g = EngineGoo { chip: true, ..EngineGoo::default() };
        g.set_engine(&vals);
        assert_eq!(g.vals(), vals.as_slice());
        config.reset_goo();
        assert_eq!(config.engine_vals(), engine_settings());
    }

    #[test]
    fn a_taller_frame_keeps_its_liquid() {
        let mut g = goo();
        g.switch(true, (80.0, 20.0), Some([0.0, 0.8, 0.2]));
        for _ in 0..30 {
            g.advance(1.0 / 60.0);
        }
        g.fit(&frame(560.0, 80.0), (100.0, 60.0), 20.0);
        g.advance(1.0 / 60.0);
        let f = g.field();
        assert!((f.height as f32 * f.cell - 80.0).abs() <= f.cell + 0.01);
        assert!(f.cells.iter().all(|c| c.depth.is_finite()));
    }
}
