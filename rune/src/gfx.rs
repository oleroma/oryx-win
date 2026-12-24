//! The goo on the graphics card, inside Rune's own frame, as the GPUI Oryx drew it: the liquid of
//! the engine in use (`liquid.rs`) in the frame's own outline (`shape::inset_tab_frame`, its tab on
//! `oryx_win::spring`), its distance field worked out from it (`tiles`, `raster::signed_field`,
//! `smooth_depths`), and the engine's look (`card.rs`) drawn straight into Rune's pass: the frame's
//! plate under the deck's pills (slot `SLOT_PLATE`), and the goo with its rim light and the tab's
//! shadow over the panel (slot `SLOT_GOO`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use engine::link;
use oryx_win::raster;
use oryx_win::shape::Point;
use oryx_win::tiles;
use rune::compose::{Compositor, Frame};

use crate::card::{Card, FORMATS, FRAME_FLOATS, Layer, Next, SLOT_GOO, Slot};
use crate::frame::LAYERS;
use crate::goo::{Look, Shared, Stir};
use crate::liquid::{Flow, Text};

/// How early a frame may come before its step is up: a display's frame early rather than one late.
const SLACK: std::time::Duration = std::time::Duration::from_millis(4);

/// The deepest the glow reaches in from the edge, and how far its depth is rounded where edges
/// meet, in points (the GPUI Oryx's `GLOW_REACH`, `GLOW_ROUNDING`).
const GLOW_REACH: f32 = 60.0;
const GLOW_ROUNDING: f32 = 6.0;

/// How many times a second the goo is drawn anew while it only drifts, and how fast it must move
/// (points a second) to be drawn at the full frame rate (the GPUI Oryx's `GLOW_RATE`, `GOO_QUICK`).
const GLOW_RATE: f32 = 30.0;
const GOO_QUICK: f32 = 24.0;

/// How many bytes of field tiles are kept at most.
const FIELD_TILE_BYTES: usize = 64 << 20;

/// The water's own colour (sRGB) and how solid it is, before any ink: Olex's goo dot (#FF6AF7 at
/// 46 %).
const BODY: [f32; 4] = [1.0, 0.416, 0.969, 0.46];
/// How far shapes melt together, points.
const MELT: f32 = 10.0;

/// A card made at start on the device the window will draw with, for its first frame to take.
static WARM: Mutex<Option<Card>> = Mutex::new(None);

/// How long the goo readied at start waits for a window: a little longer than Rune's device does.
const WARM_FOR: std::time::Duration = std::time::Duration::from_secs(35);

/// The longest a frame on a new device waits for the liquid to be ready on it.
const READY_FOR: std::time::Duration = std::time::Duration::from_secs(3);

/// At start, on Rune's GPU thread: makes the device a window would take, the goo's pipelines on it
/// and the liquid beside it, so the driver compiles the shaders now rather than on the first
/// hotkey. A window shown within half a minute takes them as they are; later, the driver's own
/// cache of what it compiled makes the next ones quick. Says how long it took in the log.
pub fn warm(shared: Arc<Shared>) {
    let t0 = Instant::now();
    rune::warm_gpu_with(wgpu::Features::IMMEDIATES, move |device| {
        let t1 = Instant::now();
        // (Nothing is shown yet, so nothing waits for the liquid.)
        drop(shared.goo.lock().unwrap().draw_on(device));
        *WARM.lock().unwrap() = made_now(device);
        // Rune lets an unclaimed warm device go after half a minute; all that's on it goes too.
        std::thread::spawn(move || {
            std::thread::sleep(WARM_FOR);
            if WARM.lock().unwrap().take().is_some() {
                shared.goo.lock().unwrap().let_go();
            }
        });
        crate::log::line(&format!(
            "warm: device in {:.0} ms, goo shaders in {:.0} ms",
            t1.duration_since(t0).as_secs_f64() * 1000.0,
            t1.elapsed().as_secs_f64() * 1000.0
        ));
    });
}

/// The goo on `device`, compiled here and now: as the engine in use looks, or when that doesn't
/// draw, as the one built in.
fn made_now(device: &wgpu::Device) -> Option<Card> {
    for _ in 0..2 {
        let generation = link::current().0;
        match Card::new(device, &FORMATS) {
            Ok(card) => return Some(card),
            Err(e) => crate::card::refuse(generation, &e),
        }
    }
    None
}

/// A shape's distance field and its smoothed depths.
type Fields = Arc<(Vec<f32>, Vec<f32>)>;

/// What the field textures were made from: the fields, Shallows' cover, the picture's size, and
/// the line the deck's shade falls from (its bits).
type SentField = (Fields, Option<Arc<Vec<f32>>>, (u32, u32), u32);

/// The frame's distance field and depths in a picture, tile by tile, each tile made once per
/// shape near it, as the GPUI Oryx's `win::shape::fields`.
#[derive(Default)]
struct FieldCache {
    last: Option<(u64, Fields)>,
    tiles: HashMap<u64, (Arc<tiles::Fields>, u64)>,
    uses: u64,
}

impl FieldCache {
    fn fields(&mut self, size: (u32, u32), polygon: &[Point], reach: f32, rounding: u32) -> Fields {
        let parts: Vec<(tiles::Rect, u64)> = tiles::grid(size.0, size.1, (tiles::TILE, tiles::TILE))
            .into_iter()
            .map(|tile| (tile, tiles::field_key(polygon, size, tile, reach, rounding)))
            .collect();
        let key = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            size.hash(&mut hasher);
            for (_, k) in &parts {
                k.hash(&mut hasher);
            }
            hasher.finish()
        };
        if let Some((k, made)) = &self.last
            && *k == key
        {
            return made.clone();
        }
        self.uses += 1;
        let uses = self.uses;
        let n = (size.0 * size.1) as usize;
        let (mut field, mut depths) = (vec![0.0; n], vec![0.0; n]);
        for (tile, k) in &parts {
            let part = match self.tiles.get_mut(k) {
                Some((made, used)) => {
                    *used = uses;
                    made.clone()
                }
                None => {
                    let made = Arc::new(tiles::field_tile(polygon, size, *tile, reach, rounding));
                    self.tiles.insert(*k, (made.clone(), uses));
                    made
                }
            };
            tiles::place(&mut field, size.0, *tile, &part.field);
            tiles::place(&mut depths, size.0, *tile, &part.depths);
        }
        // Over the budget, the ones used longest ago go first.
        let bytes = |f: &tiles::Fields| (f.field.len() + f.depths.len()) * 4;
        let mut total: usize = self.tiles.values().map(|(f, _)| bytes(f)).sum();
        if total > FIELD_TILE_BYTES {
            let mut by_age: Vec<(u64, u64, usize)> =
                self.tiles.iter().map(|(k, (f, used))| (*used, *k, bytes(f))).collect();
            by_age.sort_unstable();
            for (used, k, size) in by_age {
                if total <= FIELD_TILE_BYTES || used == uses {
                    break;
                }
                self.tiles.remove(&k);
                total -= size;
            }
        }
        let made = Arc::new((field, depths));
        self.last = Some((key, made.clone()));
        made
    }
}

/// The left, top, right and bottom of `points`.
fn extent(points: &[Point]) -> (f32, f32, f32, f32) {
    points.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |(l, t, r, b), &(x, y)| {
        (l.min(x), t.min(y), r.max(x), b.max(y))
    })
}

/// Left of this many pixels, the engine means that nothing presses the liquid.
const NOWHERE: f32 = -1e4;

/// The look's uniform block: the engine's numbers `flow` (four floats for each of `names`), but
/// where the liquid is in the picture, its box's top left at (`left`, `top`) pixels, and what
/// presses it, which is nothing here.
fn look_block(names: &[String], flow: &[f32], (left, top): Point, out: &mut Vec<f32>) {
    out.clear();
    out.extend_from_slice(&flow[..flow.len().min(names.len() * 4)]);
    out.resize(names.len() * 4, 0.0);
    for (name, v) in names.iter().zip(out.as_chunks_mut::<4>().0) {
        *v = match name.as_str() {
            // (With its last 1: there are maps to read.)
            "flowK" => [v[0] + left, v[1] + top, v[2], 1.0],
            "fxF" => [0.0; 4],
            // Where the tab's pour falls, for Rings under the stream; far off when nothing pours.
            "surfF" if v[0] > NOWHERE => [v[0] + left, v[1] + top, 0.0, 0.0],
            _ => *v,
        };
    }
}

/// The liquid's text as last drawn: its lines (text, left, middle), the frame's box (points)
/// and the scale.
type TextDrawn = (crate::words::Lying, (f32, f32), f32);

/// The frame's block (host.wgsl's `Frame`).
struct FrameBlock<'a> {
    flow: &'a Flow,
    /// The frame's box in the picture: left, top, right, bottom, pixels.
    bounds: (f32, f32, f32, f32),
    lights: &'a [raster::Light],
    reach: f32,
    furthest: f32,
    relief: bool,
    look: &'a Look,
    origin: (f32, f32),
    scale: f32,
}

impl FrameBlock<'_> {
    /// The goo's own numbers: `spine`, `dome`, `skin`, `accent` and `glowCol`.
    fn goo(&self) -> [f32; 20] {
        let (l, t, r, b) = self.bounds;
        let half = (self.flow.half * self.scale).max(1.0);
        // The spine its round ends are drawn round: the box, its half width in from each side.
        let (mx, my) = ((l + r) / 2.0, (t + b) / 2.0);
        let seen = &self.flow.seen;
        let (skin, shell) = match seen.skin > 0.0 {
            true => {
                let shell = seen.shell.max(engine::frame::glow::MIN_SHELL);
                (seen.skin, (shell * half).max(0.25 * (shell / 0.01).min(1.0)))
            }
            false => (0.0, 0.0),
        };
        let glow = seen.emission;
        let rows = [
            [(l + half).min(mx), (t + half).min(my), (r - half).max(mx), (b - half).max(my)],
            [0.0, MELT * self.scale, skin, shell],
            [half, 1.0, 0.0, 0.0],
            BODY,
            [glow, glow, glow, 1.0],
        ];
        std::array::from_fn(|k| rows[k / 4][k % 4])
    }

    fn floats(&self) -> Vec<f32> {
        let (s, o) = (self.scale, self.origin);
        let x = |v: f32| (v - o.0) * s;
        let y = |v: f32| (v - o.1) * s;
        let rim = &self.look.rim;
        let back = self.look.back;
        let mut out = Vec::with_capacity(FRAME_FLOATS);
        out.extend_from_slice(&self.goo());
        let mut light = [0.0; LAYERS * 8];
        let n = self.lights.len().min(LAYERS);
        for (i, l) in self.lights.iter().take(n).enumerate() {
            light[i * 8..i * 8 + 4].copy_from_slice(&[l.color.r, l.color.g, l.color.b, l.color.a]);
            light[i * 8 + 4..i * 8 + 6].copy_from_slice(&[l.spread, l.blur]);
        }
        out.extend_from_slice(&light);
        out.extend_from_slice(&[n as f32, self.reach, self.furthest, if self.relief { 1.0 } else { 0.0 }]);
        out.extend_from_slice(&rim.line);
        out.extend_from_slice(&[back[0], back[1], back[2], 1.0]);
        out.extend_from_slice(&[y(rim.shade.0), rim.shade.1 * s, rim.shade.2, crate::frame::hairline(s)]);
        let on = rim.outer.1 > 0.0 && rim.outer.2 > 0.0;
        out.extend_from_slice(&[y(rim.outer.0), rim.outer.1, rim.outer.2 * s, if on { 1.0 } else { 0.0 }]);
        let [l, t, r, b] = rim.panel;
        out.extend_from_slice(&[x(l), y(t), x(r), y(b)]);
        out.extend_from_slice(&[rim.panel_radius * s, 0.0, 0.0, 0.0]);
        out
    }
}

/// Moves the tab on, fits the liquid to the frame, and draws it; Rune draws everything else.
pub struct GooPaint {
    shared: Arc<Shared>,
    look_u: Vec<f32>,
    card: Option<Card>,
    /// The card of an engine swapped in since, being compiled.
    next: Option<Next>,
    /// The tab's way from pill to pill, and the row it was last aimed in.
    spring: oryx_win::spring::TabSpring,
    tab_top: Option<f32>,
    /// The liquid as it's drawn now, and since when it has been drawn at its rate.
    shown: Arc<Flow>,
    since: Instant,
    shown_secs: f32,
    fields: FieldCache,
    /// What the field textures were last made from, so unchanged ones aren't sent again.
    sent_field: Option<SentField>,
    /// The text last drawn as the liquid's text cover: its lines, the box (points) and scale.
    text_drawn: Option<TextDrawn>,
    /// The format and blending the goo last drew into, for the log.
    target: Option<(wgpu::TextureFormat, bool)>,
}

impl GooPaint {
    pub fn new(shared: Arc<Shared>) -> GooPaint {
        GooPaint {
            shared,
            look_u: Vec::new(),
            card: None,
            next: None,
            spring: Default::default(),
            tab_top: None,
            shown: Default::default(),
            since: Instant::now(),
            shown_secs: 0.0,
            fields: FieldCache::default(),
            sent_field: None,
            text_drawn: None,
            target: None,
        }
    }

    /// The frame as the GPUI Oryx's `render_launcher` works it out this frame, in window points:
    /// the tab moved on by its spring, the liquid pushing back; and the liquid fitted to it and
    /// told what happened. None when there's no room for it.
    fn frame(&mut self, look: &Look, stirs: &[Stir], dt: f32, scale: f32) -> Option<Vec<Point>> {
        let [pl, pt, width] = look.panel;
        let (well_top, well_bottom) = look.well;
        let pill = look.pill.map(|(l, r, t)| (l - pl, r - pl, t - pt));
        let switched = stirs.iter().any(|s| matches!(s, Stir::Switched(..)));
        let top = pill.map(|(_, _, t)| t);
        self.spring.set(&look.engine);
        self.spring.set_rim_lobes(look.lobes);
        let how = oryx_win::spring::TabMove::new(switched, top == self.tab_top);
        self.spring.aim(pill.map(|(l, r, _)| (l, r)), how, look.slid);
        self.tab_top = top;
        // The liquid inside pushes the tab back as it sloshes.
        let (along, flat) = self.shown.push();
        self.spring.liquid(along, flat, dt, look.pill_height);
        self.spring.step(dt);
        let inset = look.inset;
        let (radius, fillet, round) = (look.radius, look.fillet, look.round);
        let tab = pill.and_then(|(left, right, top)| {
            // A tab clear of the frame's corner stays clear of it, so its curve into the frame
            // never flips to a flush side and back as it lands.
            let clear = radius.min((well_bottom - well_top) / 2.0).max(0.0) + fillet;
            let (low, high) = (inset, width - inset);
            let bounds = (
                if left - low >= clear { low + clear } else { low },
                if high - right >= clear { high - clear } else { high },
            );
            let (left, right) = self.spring.drawn(look.pill_height, round * 2.0, bounds)?;
            Some((left, right, top))
        });
        let well =
            oryx_win::shape::inset_tab_frame(width, (well_top, well_bottom), tab, (radius, fillet), round, inset);
        if well.len() < 3 {
            return None;
        }
        let (l, t, r, b) = extent(&well);
        let shape: Vec<Point> = well.iter().map(|&(x, y)| (x - l, y - t)).collect();
        let at = (look.screen.0 + pl + l, look.screen.1 + pt + t);
        let one_line = (b - t) - look.extra;
        let from = (pl + l, pt + t);
        let mut goo = self.shared.goo.lock().unwrap();
        goo.set(&look.engine);
        goo.power(look.power, look.fps);
        goo.fit(shape, at, (one_line / 2.0).max(4.0));
        // The text on the liquid, from the frame's box's top left, drawn as Goo lab gives it.
        let lying = crate::words::Lying {
            lines: look.text.lines.iter().map(|(t, x, y, size)| (t.clone(), x - from.0, y - from.1, *size)).collect(),
            boxes: look.text.boxes.iter().map(|&[x, y, w, h]| [x - from.0, y - from.1, w, h]).collect(),
            parts: look.text.parts.iter().map(|&([x, y, w, h], c)| ([x - from.0, y - from.1, w, h], c)).collect(),
        };
        let key = (lying, (r - l, b - t), scale);
        if self.text_drawn.as_ref() != Some(&key) {
            let (w, h, cover) = crate::words::cover(&key.0, key.1, scale);
            goo.text(Text { w, h, cover, scale, parts: crate::words::parts(&key.0, scale) });
            self.text_drawn = Some(key);
        }
        for stir in stirs {
            match *stir {
                Stir::Typed(added) => goo.typed((look.caret.0 - from.0, look.caret.1 - from.1), added),
                Stir::Burst => goo.burst(),
                Stir::Switched(forward, tint) => {
                    let at = pill.map_or(((r - l) / 2.0, (b - t) / 2.0), |(left, right, top)| {
                        ((left + right) / 2.0 - l, top + look.pill_height / 2.0 - t)
                    });
                    goo.switch(forward, at, tint);
                }
            }
        }
        // While something's worked on or written, the liquid is kept stirred.
        match look.glow.now {
            crate::frame::Glow::Writing => goo.keep_stirred(0.35),
            crate::frame::Glow::Waiting => goo.keep_stirred(0.15),
            _ => {}
        }
        goo.keep_alive();
        // The liquid steps on its own thread; it's drawn anew at its frame rate while it runs fast,
        // and no more often than the glow while it only drifts.
        let fps = (look.fps as f32).max(GLOW_RATE);
        let rate = if self.shown.quick > GOO_QUICK { fps } else { GLOW_RATE };
        if self.shown_secs > 3600.0 {
            self.since = Instant::now();
            self.shown_secs = 0.0;
        }
        let secs = (self.since.elapsed().as_secs_f32() * rate).floor() / rate;
        let newest = goo.flow();
        drop(goo);
        let was = &self.shown;
        let regrid = (newest.generation, newest.size, &newest.grid) != (was.generation, was.size, &was.grid);
        // (An engine's liquid is drawn only with its own look: until that's ready, the one before.)
        let ready = self.card.as_ref().is_some_and(|c| c.look.generation == newest.generation);
        if ready && (secs > self.shown_secs || regrid || was.maps.is_none()) {
            self.shown = newest;
            self.shown_secs = secs;
            // The sound follows how the liquid churns (a click held on by its eddies).
            *self.shared.churn.lock().unwrap() = Some(self.shown.churn());
        }
        Some(well.into_iter().map(|(x, y)| (x + pl, y + pt)).collect())
    }

    /// Has the goo made for `device` and the engine in use: the one made at start, or made now;
    /// and the next one's look, once compiled, in place of an engine's swapped out since.
    fn follow(&mut self, device: &wgpu::Device) {
        if self.card.as_ref().is_none_or(|c| c.device != *device) {
            self.drop_card();
            let warm = WARM.lock().unwrap().take().filter(|c| c.device == *device);
            crate::log::line(if warm.is_some() {
                "frame: took the goo made at start"
            } else {
                "frame: no goo from start on this device, making it now"
            });
            // The liquid and its look are compiled side by side, and this frame waits for both.
            let ready = self.shared.goo.lock().unwrap().draw_on(device);
            self.card = warm.or_else(|| made_now(device));
            if ready.recv_timeout(READY_FOR).is_err() {
                crate::log::line("frame: the liquid isn't ready on this device yet");
            }
            let flow = self.shared.goo.lock().unwrap().flow();
            if self.card.as_ref().is_some_and(|c| c.look.generation == flow.generation) {
                self.shown = flow;
            }
            return;
        }
        // (Once its engine's liquid is there too: each is drawn only with its own.)
        let flow = self.shared.goo.lock().unwrap().flow();
        let theirs = |n: &Next| n.generation == flow.generation && flow.maps.is_some();
        if self.next.as_ref().is_some_and(|n| n.done() && (n.stale() || theirs(n)))
            && let Some(next) = self.next.take()
            && !next.stale()
            && let Some(card) = next.take()
        {
            crate::log::line(&format!("goo: drawn by {}", link::status()));
            (self.card, self.shown) = (Some(card), flow);
            self.sent_field = None;
        }
        let Some(card) = &self.card else { return };
        if card.look.generation != link::current().0 && self.next.is_none() {
            self.next = Next::after(card);
        }
    }

    /// Lets go of everything on the graphics device but the liquid's.
    fn drop_card(&mut self) {
        self.next.take().map(Next::take);
        self.card = None;
        self.sent_field = None;
        self.shown = Arc::default();
    }

    /// Sends this frame's textures and numbers to the card; true when there's goo to draw.
    fn upload(&mut self, gpu: Gpu<'_>, look: &Look, polygon: &[Point], view: View) -> bool {
        let flow = self.shown.clone();
        let Some(card) = self.card.as_mut() else { return false };
        if flow.look.is_empty() {
            return false;
        }
        if let Err(e) = card.show(gpu.queue, gpu.encoder, flow.maps.as_ref()) {
            crate::card::refuse(flow.generation, &e);
            return false;
        }
        // The frame in the picture's pixels, its field and depths.
        let View { origin, scale, size: (pw, ph) } = view;
        let placed: Vec<Point> =
            polygon.iter().map(|&(x, y)| ((x - origin.0) * scale, (y - origin.1) * scale)).collect();
        let rounding = (GLOW_ROUNDING * scale).round() as u32;
        let reach = GLOW_REACH * scale * raster::DEEPEST + rounding as f32 * 2.0 + 1.0;
        let made = self.fields.fields((pw, ph), &placed, reach, rounding);
        let bounds = extent(&placed);
        let (l, t, r, b) = bounds;
        let shoal = flow.shoal.as_ref().map(|s| oryx_win::shallows::pixels(s, pw, ph, (l, t), scale));
        // The field with Shallows' cover, the depths and the columns' tops, when the frame or
        // what lies on it changed.
        let from = (look.rim.shade.0 - origin.1) * scale;
        let same = self.sent_field.as_ref().is_some_and(|(was, cover, size, at)| {
            Arc::ptr_eq(was, &made)
                && *size == (pw, ph)
                && *at == from.to_bits()
                && match (cover, &shoal) {
                    (None, None) => true,
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    _ => false,
                }
        });
        if !same {
            let n = (pw * ph) as usize;
            let cover = shoal.as_deref().filter(|c| c.len() >= n);
            let field: Vec<f32> = (0..n).flat_map(|i| [made.0[i], cover.map_or(0.0, |c| c[i])]).collect();
            card.put(gpu.queue, Slot::Field, (pw, ph), &field);
            card.put(gpu.queue, Slot::Depths, (pw, ph), &made.1);
            card.put(gpu.queue, Slot::Tops, (pw, 1), &column_tops(&made.0, (pw as usize, ph as usize)));
            self.sent_field = Some((made, shoal, (pw, ph), from.to_bits()));
        }
        // The rim's light: its layers, how far it reaches, and its flicker.
        let lights = lights_of(look, scale);
        let light_reach = lights.iter().map(raster::Light::reach).fold(0.0, f32::max).min(GLOW_REACH * scale);
        let cell = (r - l, b - t);
        let relief = raster::Relief { amount: look.glow.style.flicker, field: flow.stir.clone(), origin: (l, t), cell };
        let flicker = relief.amount > 0.0 && !lights.is_empty();
        let ((across, down), relief_px, deepest) = relief_pixels(flicker.then_some(&relief), (pw, ph));
        card.put(gpu.queue, Slot::Relief, (across as u32, down as u32), &relief_px);
        look_block(&card.look.uniforms, &flow.look, (l, t), &mut self.look_u);
        let block = FrameBlock {
            flow: &flow,
            bounds,
            lights: &lights,
            reach: light_reach,
            furthest: light_reach * deepest,
            relief: flicker,
            look,
            origin,
            scale,
        };
        card.put_numbers(gpu.queue, &self.look_u, &block.floats());
        card.bind()
    }
}

/// Where a frame's work goes.
#[derive(Clone, Copy)]
struct Gpu<'a> {
    queue: &'a wgpu::Queue,
    encoder: &'a wgpu::CommandEncoder,
}

/// The picture the goo is drawn in: its top left in the window (points), pixels a point, and its
/// size, pixels.
#[derive(Clone, Copy)]
struct View {
    origin: (f32, f32),
    scale: f32,
    size: (u32, u32),
}

/// The rim light's layers now that show, in the picture's pixels.
fn lights_of(look: &Look, scale: f32) -> Vec<raster::Light> {
    look.glow
        .layers(Instant::now())
        .iter()
        .filter(|l| l.color[3] > 0.0)
        .map(|l| raster::Light {
            spread: l.spread * scale,
            blur: l.blur * scale,
            color: raster::Rgba { r: l.color[0], g: l.color[1], b: l.color[2], a: l.color[3] },
        })
        .collect()
}

/// Where the deck's shade falls from down each column of a `w` × `h` field: where the shape
/// starts, the tab's top over the tab as the input's over the input, so the tab and the input
/// are one shape with no line where they meet (Olex 2026-12-17: "very very subtle line
/// separating tab area and input field ... we want completely seamless area"; the shade had
/// started again at the deck's line `from` across the tab, inside the shape); with the shape's
/// first row, or 0 and -1 for a column it misses.
fn column_tops(field: &[f32], (w, h): (usize, usize)) -> Vec<f32> {
    (0..w)
        .flat_map(|x| match (0..h).find(|&y| field[y * w + x] > -0.5) {
            Some(first) => {
                let top = first as f32 + 0.5 - field[first * w + x].clamp(-0.5, 1.0);
                [top, first as f32]
            }
            None => [0.0, -1.0],
        })
        .collect()
}

/// The light's flicker every 4 px (`raster::ReliefGrid`), none when it doesn't flicker: the
/// grid's size, its brightness and depth pairs, and the deepest it reaches.
fn relief_pixels(relief: Option<&raster::Relief>, (pw, ph): (u32, u32)) -> ((usize, usize), Vec<f32>, f32) {
    const STEP: usize = 4;
    let (across, down) = (pw as usize / STEP + 2, ph as usize / STEP + 2);
    let Some(relief) = relief else { return ((across, down), vec![1.0; across * down * 2], 1.0) };
    let mut deepest = 1.0f32;
    let pixels = (0..across * down)
        .flat_map(|i| {
            let (bright, deep) = relief.at(((i % across) * STEP) as f32, ((i / across) * STEP) as f32);
            deepest = deepest.max(deep);
            [bright, deep]
        })
        .collect();
    ((across, down), pixels, deepest)
}

impl<St: 'static> Compositor<St> for GooPaint {
    fn features(&self) -> wgpu::Features {
        wgpu::Features::IMMEDIATES
    }

    fn render(&mut self, f: &mut Frame<'_, St>) {
        let shared = self.shared.clone();
        if shared.gpu.lock().unwrap().is_none() {
            let info = f.device.adapter_info();
            let gpu = format!("{} ({:?})", info.name, info.backend);
            crate::log::line(&format!("gpu: {gpu}"));
            *shared.gpu.lock().unwrap() = Some(gpu);
        }
        let Some(slot) = f.effect_slot(SLOT_GOO) else { return f.draw_ui() };
        let [sx, sy, sw, sh] = slot.rect;
        let scale = slot.scale.max(0.5);
        let size = ((sw.ceil() as u32).max(1), (sh.ceil() as u32).max(1));
        let origin = (sx / scale, sy / scale);
        let t0 = Instant::now();
        // The row's slide is taken once: the next frame's is only what slid after this one.
        let look = {
            let mut look = shared.look.lock().unwrap();
            let now = look.clone();
            look.slid = 0.0;
            now
        };
        let stirs = std::mem::take(&mut *shared.stirs.lock().unwrap());
        let dt = (f.dt as f32).clamp(0.0, 0.1);
        let (device, queue) = (f.device, f.queue);
        let polygon = self.frame(&look, &stirs, dt, scale);
        // (After the liquid was told where it is, which a new device's start needs.)
        self.follow(device);
        // The liquid moves on for the next frame while this one is drawn.
        shared.goo.lock().unwrap().shown();
        let gpu = Gpu { queue, encoder: &*f.encoder };
        let drawn = polygon.is_some_and(|p| self.upload(gpu, &look, &p, View { origin, scale, size }));
        let Some(card) = self.card.as_mut() else { return f.draw_ui() };
        let target = &mut self.target;
        let clear = f.rt.clear_color();
        f.ui.set_fade_stops(f.rt.fade_stops());
        f.ui.prepare(device, queue, &mut f.rt.text.atlas, &f.rt.instances, f.size);
        f.ui.draw_with(f.encoder, f.target, clear, &mut |pass, site| {
            let Some(layer) = Layer::at(site.mark) else { return };
            if !drawn {
                return;
            }
            if *target != Some((site.format, site.srgb_blend)) {
                *target = Some((site.format, site.srgb_blend));
                crate::log::line(&format!("frame: goo drawn into {:?}, sRGB blend {}", site.format, site.srgb_blend));
            }
            let [x, y, _, _] = site.instance.rect;
            let place = [
                x - site.origin[0],
                y - site.origin[1],
                size.0 as f32,
                size.1 as f32,
                site.size[0] as f32,
                site.size[1] as f32,
                if site.srgb_blend { 1.0 } else { 0.0 },
                0.0,
            ];
            card.draw(pass, site.format, layer, &place);
        });
        *shared.work_ms.lock().unwrap() = t0.elapsed().as_secs_f32() * 1000.0;
        *shared.drawn.lock().unwrap() = Some(Instant::now());
    }

    fn release_gpu(&mut self) {
        self.drop_card();
        self.shared.goo.lock().unwrap().let_go();
    }

    fn animating(&self) -> bool {
        // While the launcher shows, a frame is drawn each governor's step, the view built again
        // only when it changed: the goo moves on here. Between steps the window rests; the
        // launcher's poll wakes it for the next.
        if !self.shared.showing.load(std::sync::atomic::Ordering::Relaxed) {
            return false;
        }
        let step = *self.shared.step.lock().unwrap();
        self.shared.drawn.lock().unwrap().is_none_or(|d| d.elapsed() + SLACK >= step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Settings → Animation's "Rings under the stream" did nothing: the place the tab pours at was
    /// always written over with "nowhere".
    #[test]
    fn rings_are_where_the_tab_pours() {
        let names = ["flowK", "surfF"].map(String::from);
        let mut out = Vec::new();
        let mut rings = |flow: [f32; 8]| {
            look_block(&names, &flow, (20.0, 10.0), &mut out);
            assert_eq!(out[..4], [120.0, 50.0, 20.0, 1.0], "the liquid's middle in the picture");
            [out[4], out[5]]
        };
        assert_eq!(rings([100.0, 40.0, 20.0, 0.0, 30.0, 35.0, 0.0, 0.0]), [50.0, 45.0]);
        assert_eq!(rings([100.0, 40.0, 20.0, 0.0, -1e5, -1e5, 0.0, 0.0]), [-1e5, -1e5], "nothing pours");
    }

    #[test]
    fn column_tops_start_where_the_shape_does() {
        // A 2 × 3 field: column 0 is inside from row 1 (half a pixel in), column 1 never.
        let outside = -1.0;
        let field = [outside, outside, 0.0, outside, 1.0, outside];
        assert_eq!(column_tops(&field, (2, 3)), vec![1.5, 1.0, 0.0, -1.0]);
    }

    #[test]
    fn the_shade_falls_from_the_tabs_top_with_no_line_where_it_meets_the_input() {
        // Olex 2026-12-17: "very very subtle line separating tab area and input field". A tab
        // (columns 1 and 2, from row 0) over an input (every column, from row 4): the shade
        // starts at each column's own top, so it runs on down the tab into the input unbroken.
        let (w, h) = (4usize, 8usize);
        let field: Vec<f32> = (0..w * h)
            .map(|k| {
                let (x, y) = (k % w, k / w);
                if y >= 4 || (1..3).contains(&x) { 1.0 } else { -1.0 }
            })
            .collect();
        let tops = column_tops(&field, (w, h));
        assert_eq!(tops[2], -0.5, "over the tab from its top");
        assert_eq!(tops[0], 3.5, "beside it from the input's");
    }
}
