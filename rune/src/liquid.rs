//! The liquid in the chosen tab's frame, run by the engine in use (`engine::link::liquid`) on a
//! thread and a graphics device of its own, so neither a step nor an engine swapped in while Oryx
//! runs ever holds up a frame. The launcher and the frame's painter say what happens to it
//! ([`Runner`]); the painter draws the newest [`Flow`]. This module only turns Oryx's events into
//! the engine's.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use engine::governor::Mode;
use engine::gpu::handoff::On;
use engine::host::Part;
use engine::link::liquid::{Liquid, Seen, Zone};
use engine::link::maps::Maps;
use engine::link::tools::Values;
use oryx_win::goo::{Cell, Field};
use oryx_win::shallows::Shoal;
use oryx_win::shape::Point;

/// The engine's name for Oryx: whose profile its settings start from.
pub const APP: &str = "oryx-win";

/// A move farther than this many points at once (another screen) isn't felt.
const JUMP: f32 = 1500.0;
/// The golden angle round the colour wheel, turns: each pour with no colour of its own is unlike
/// the last (as Goo lab's).
const GOLDEN: f32 = 0.381_966;
/// How stirred the liquid counts as, for the rim light's flicker: what is sheared (a second) and
/// fast (radii a second), and how much each of the two says.
const SHEARED: f32 = 20.0;
const FAST: f32 = 3.0;
const BY_SHEAR: f32 = 0.75;
/// How long it still moves on after the last frame that showed it.
const SHOWN_FOR: Duration = Duration::from_millis(300);
/// "Bigger cells when slow", which Settings leaves out: the liquid here keeps its cells on a slow
/// PC, and only the frame rate drops.
pub const NO_BRAKE: &str = "brake";
/// How long the readout counts before it's made anew.
const COUNTED_FOR: Duration = Duration::from_millis(500);
/// The longest wait for the liquid to let go of a graphics device.
const LET_GO: Duration = Duration::from_secs(5);
/// How long it moves on by for its first maps on a new graphics device, s.
const FIRST_STEP: f32 = 1.0 / 60.0;

/// The liquid as a frame draws it.
#[derive(Clone, Debug, Default)]
pub struct Flow {
    /// The engine it's from (`engine::link::tools::Look::generation`).
    pub generation: u32,
    /// The frame's box and the goo's half thickness, points.
    pub size: (f32, f32),
    pub half: f32,
    pub seen: Seen,
    /// The fastest it moves anywhere, points a second.
    pub quick: f32,
    /// The look's uniforms, as the engine has them, and its maps: none before the first step.
    pub look: Vec<f32>,
    pub maps: Option<Arc<Maps>>,
    /// The text's zone, for the look to draw the shallows' edge to the pixel.
    pub shoal: Option<Arc<Shoal>>,
    /// How stirred it is, for the rim light's flicker.
    pub stir: Arc<Field>,
    /// Its grid, and Goo lab's readout of it: frames and steps a second and a step's time with it.
    pub grid: String,
    pub readout: String,
}

impl Flow {
    /// How the liquid pushes the tab back: how fast it flows along the row and how it moves at
    /// the walls, radii a second.
    pub fn push(&self) -> (f32, f32) {
        (self.seen.core_x, self.seen.flat)
    }

    /// How it churns, for its sound.
    pub fn churn(&self) -> [f32; 5] {
        let s = &self.seen;
        [s.energy, s.flow_x, s.flow_y, s.curl, s.shear]
    }
}

/// The liquid and where it is.
struct Goo {
    liquid: Liquid,
    vals: Values,
    /// The outline (points from its box's top left), its box's size and where the box is on
    /// screen, and the goo's half thickness.
    shape: Vec<Point>,
    size: (f32, f32),
    at: Option<Point>,
    half: f32,
    /// The next pour's hue when the tab has none.
    hue: f32,
    zone: Option<(Arc<Zone>, Arc<Shoal>)>,
    /// The last trouble logged.
    error: Option<String>,
    counts: Counts,
}

impl Default for Goo {
    fn default() -> Self {
        Goo {
            liquid: Liquid::default(),
            vals: Values::of(APP),
            shape: Vec::new(),
            size: (0.0, 0.0),
            at: None,
            half: 1.0,
            hue: 0.12,
            zone: None,
            error: None,
            counts: Counts::default(),
        }
    }
}

impl Goo {
    /// The frame's outline (points from its box's top left), the box's top left `at` on screen
    /// and the goo's half thickness.
    fn fit(&mut self, shape: &[Point], at: Point, half: f32) {
        let resized = shape != self.shape || half != self.half;
        let size = size_of(shape);
        if let Some(was) = self.at {
            self.moved(was, at, resized.then_some(size));
        }
        self.at = Some(at);
        if !resized {
            return;
        }
        (self.shape, self.half, self.size) = (shape.to_vec(), half.max(1.0), size);
        let outline: Vec<Point> = shape.iter().map(|&p| self.off_middle(p)).collect();
        self.liquid.set_shape(size, &outline);
    }

    /// The box went from `was` to `at` on screen, and to `resized` if its size changed: how far
    /// each way both its sides moved alike is the box moving (felt: the liquid sloshes), the rest
    /// a resize (the walls that moved push the liquid or draw it after them, and it stays where it
    /// is on screen). A box that moves while its size wobbles by a pixel is still a box moving.
    fn moved(&mut self, was: Point, at: Point, resized: Option<(f32, f32)>) {
        let (l, t) = (at.0 - was.0, at.1 - was.1);
        let size = resized.unwrap_or(self.size);
        let (r, b) = (l + size.0 - self.size.0, t + size.1 - self.size.1);
        let alike = |near: f32, far: f32| match near * far > 0.0 {
            true => near.signum() * near.abs().min(far.abs()),
            false => 0.0,
        };
        let by = if resized.is_some() { (alike(l, r), alike(t, b)) } else { (l, t) };
        if by.0.hypot(by.1) < JUMP {
            self.liquid.moved(by);
        }
        if resized.is_some() {
            // Where the new box's middle is in the old one's, past what it moved.
            self.liquid.shifted(((l + r) / 2.0 - by.0, (t + b) / 2.0 - by.1));
        }
    }

    /// A point of the frame's box from its middle, as the engine has its points.
    fn off_middle(&self, (x, y): Point) -> Point {
        (x - self.size.0 / 2.0, y - self.size.1 / 2.0)
    }

    /// The tab switched `forward` or back to the pill at `at` (points in the box): as Goo lab's tab
    /// switch, the liquid thrown and poured in there in the tab's icon's colour (with none, a new
    /// hue each pour, as vivid as the liquid). Oryx has its one liquid: buckets are Goo lab's alone
    /// (Olex 2026-12-18: "leave buckets for goolab only").
    fn switch(&mut self, forward: bool, at: Point, colour: Option<[f32; 3]>) {
        let rgb = colour.unwrap_or_else(|| {
            self.hue = (self.hue + GOLDEN) % 1.0;
            engine::host::hsv(self.hue, self.vals.get("liquid_saturation").unwrap_or(1.0))
        });
        self.liquid.pour(self.off_middle(at), rgb);
        self.liquid.switched(forward);
    }

    /// Does what was asked, but the graphics device ([`Ask::On`]).
    fn feel(&mut self, ask: Ask) {
        match ask {
            Ask::Set(vals) => {
                self.liquid.set(&vals);
                self.vals = vals;
            }
            Ask::Power(mode, fps) => self.liquid.set_power(mode, fps),
            Ask::Fit((shape, at, half)) => self.fit(&shape, at, half),
            Ask::Text(t) => self.liquid.set_text(t.w, t.h, &t.cover, t.scale, &t.parts),
            Ask::Typed(at, added) => self.liquid.typed(self.off_middle(at), added),
            Ask::Switch(forward, at, colour) => self.switch(forward, at, colour),
            Ask::Stir(level) => self.liquid.stir(level),
            Ask::Burst => self.liquid.burst(),
            Ask::Follow | Ask::On(..) => {}
        }
    }

    /// Moves on by `dt` seconds (none: only takes what was asked), and the liquid as it is then.
    fn advance(&mut self, dt: Option<f32>) -> Flow {
        let t = Instant::now();
        let steps = self.liquid.advance(dt);
        self.counts.add(dt.is_some(), steps, t.elapsed());
        self.flow()
    }

    fn flow(&mut self) -> Flow {
        let shot = self.liquid.shot();
        if shot.error != self.error {
            self.error = shot.error.clone();
            if let Some(e) = &self.error {
                crate::log::line(&format!("goo: the liquid isn't on the graphics chip: {e}"));
            }
        }
        let kept = |z: &Arc<Zone>| self.zone.as_ref().is_some_and(|(was, _)| Arc::ptr_eq(was, z));
        if !shot.zone.as_ref().map_or(self.zone.is_none(), kept) {
            self.zone = shot.zone.as_ref().map(|z| {
                let picture = Some((z.w, z.h, Arc::new(z.cover.clone())));
                (z.clone(), Arc::new(Shoal { picture, ..Shoal::default() }))
            });
        }
        let s = &shot.seen;
        let stir = BY_SHEAR * s.shear / SHEARED + (1.0 - BY_SHEAR) * s.top / FAST;
        let cells = vec![Cell { stir, ..Cell::default() }];
        Flow {
            generation: shot.generation,
            size: self.size,
            half: self.half,
            seen: *s,
            quick: s.top * s.ripple,
            look: shot.look.clone(),
            maps: shot.maps.clone(),
            shoal: self.zone.as_ref().map(|(_, s)| s.clone()),
            stir: Arc::new(Field { width: 1, height: 1, cells, ..Field::default() }),
            grid: shot.grid.clone(),
            readout: format!("{}{}", self.counts.line, shot.grid),
        }
    }
}

/// What the liquid did since the readout was last made, and the readout's part of it: as Goo
/// lab's under its liquid, made twice a second.
struct Counts {
    since: Instant,
    frames: u32,
    steps: usize,
    busy: Duration,
    line: String,
}

impl Default for Counts {
    fn default() -> Self {
        Counts { since: Instant::now(), frames: 0, steps: 0, busy: Duration::ZERO, line: String::new() }
    }
}

impl Counts {
    fn add(&mut self, frame: bool, steps: usize, busy: Duration) {
        self.frames += u32::from(frame);
        self.steps += steps;
        self.busy += busy;
        let secs = self.since.elapsed();
        if secs < COUNTED_FOR {
            return;
        }
        let a_second = |n: f64| n / secs.as_secs_f64();
        let per = match self.steps {
            0 => String::new(),
            n => format!(" · {:.2} ms a step", self.busy.as_secs_f64() * 1000.0 / n as f64),
        };
        let line =
            format!("{:.0} fps · {:.0} steps/s{per} · ", a_second(self.frames.into()), a_second(self.steps as f64));
        *self = Counts { line, ..Counts::default() };
    }
}

/// A frame's outline, where it is on screen and its half thickness (see [`Runner::fit`]).
type Fitted = (Vec<Point>, Point, f32);

/// The text on the liquid: `w` × `h` device px of cover (0..255), centred on the frame's box,
/// `scale` device px a point, and the parts of it with shallows of their own.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub w: u32,
    pub h: u32,
    pub cover: Vec<u8>,
    pub scale: f32,
    pub parts: Vec<Part>,
}

/// What is asked of the liquid's thread.
enum Ask {
    Set(Values),
    Power(Mode, i32),
    Fit(Fitted),
    Text(Text),
    Typed(Point, bool),
    Switch(bool, Point, Option<[f32; 3]>),
    Stir(f32),
    Burst,
    /// Another engine was installed: go over to it now, shown or not.
    Follow,
    /// The graphics device the frame draws with (none: let go of it), and who waits for that.
    On(Option<On>, Option<SyncSender<()>>),
}

impl Ask {
    /// Whether it's done even while nothing shows.
    fn at_once(&self) -> bool {
        matches!(self, Ask::Follow | Ask::On(..))
    }
}

struct Inbox {
    asks: Vec<Ask>,
    /// Until when it's shown and so moves on; then its thread sleeps until asked again.
    until: Instant,
    /// A frame was shown then, and the liquid hasn't moved on for it yet.
    frame: Option<Instant>,
    /// It's shown again after a rest, which isn't time the liquid moves on by.
    rested: bool,
    stop: bool,
}

impl Inbox {
    /// Whether there's something to do now.
    fn due(&self) -> bool {
        let shown = Instant::now() < self.until && (self.frame.is_some() || !self.asks.is_empty());
        shown || self.asks.iter().any(Ask::at_once)
    }
}

struct Shared {
    inbox: Mutex<Inbox>,
    wake: Condvar,
    flow: Mutex<Arc<Flow>>,
    /// The time its steps took since last asked, ns (for the frame-time governor).
    work_ns: AtomicU64,
}

/// The liquid on its own thread: told what happens (a fit, a key, a switch) and that a frame was
/// shown, for which it moves on once the frame is out of the way.
pub struct Runner {
    shared: Arc<Shared>,
    /// What was last sent, so only what changed is sent again.
    vals: Option<Values>,
    power: Option<(Mode, i32)>,
    fitted: Option<Fitted>,
}

impl Default for Runner {
    fn default() -> Self {
        let shared = Arc::new(Shared {
            inbox: Mutex::new(Inbox {
                asks: Vec::new(),
                until: Instant::now(),
                frame: None,
                rested: false,
                stop: false,
            }),
            wake: Condvar::new(),
            flow: Mutex::default(),
            work_ns: AtomicU64::new(0),
        });
        let work = shared.clone();
        if let Err(e) = std::thread::Builder::new().name("goo".into()).spawn(move || run(Goo::default(), &work)) {
            crate::log::line(&format!("goo: no thread for the liquid: {e}"));
        }
        Runner { shared, vals: None, power: None, fitted: None }
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        if let Ok(mut inbox) = self.shared.inbox.lock() {
            inbox.stop = true;
        }
        self.shared.wake.notify_one();
    }
}

/// Windows' power mode and the size of the box the liquid was last in, for [`notes`].
static LAST: Mutex<Option<(Mode, Point)>> = Mutex::new(None);

/// What a setting comes to in the frame as it was last shown, where that isn't the number set, by
/// its name ([`Values::notes`]); none before a frame was shown.
pub fn notes(vals: &Values) -> Vec<(String, String)> {
    let last = LAST.lock().ok().and_then(|l| *l);
    last.map_or(Vec::new(), |(mode, size)| vals.notes(mode, size))
}

/// The size of the box `shape` (points from its top left) lies in.
fn size_of(shape: &[Point]) -> Point {
    shape.iter().fold((0.0f32, 0.0f32), |(w, h), &(x, y)| (w.max(x), h.max(y)))
}

impl Runner {
    fn ask(&self, ask: Ask) {
        let at_once = ask.at_once();
        if let Ok(mut inbox) = self.shared.inbox.lock() {
            inbox.asks.push(ask);
        }
        if at_once {
            self.shared.wake.notify_one();
        }
    }

    /// The engine's settings (Settings → Animation).
    pub fn set(&mut self, vals: &Values) {
        if self.vals.as_ref() != Some(vals) {
            self.vals = Some(vals.clone());
            self.ask(Ask::Set(vals.clone()));
        }
    }

    /// Windows' power mode and how many frames a second are shown.
    pub fn power(&mut self, mode: Mode, fps: i32) {
        if self.power != Some((mode, fps)) {
            self.power = Some((mode, fps));
            self.ask(Ask::Power(mode, fps));
        }
    }

    /// The frame's outline (points from its box's top left), the box's top left `at` on screen,
    /// and the goo's half thickness.
    pub fn fit(&mut self, shape: Vec<Point>, at: Point, half: f32) {
        let now = (shape, at, half);
        if self.fitted.as_ref() != Some(&now) {
            if let Ok(mut last) = LAST.lock() {
                *last = Some((self.power.map_or(Mode::Normal, |p| p.0), size_of(&now.0)));
            }
            self.ask(Ask::Fit(now.clone()));
            self.fitted = Some(now);
        }
    }

    pub fn text(&self, text: Text) {
        self.ask(Ask::Text(text));
    }

    /// A character typed (`added`) or taken away at `at` (points in the box).
    pub fn typed(&self, at: Point, added: bool) {
        self.ask(Ask::Typed(at, added));
    }

    /// The tab switched `forward` or back to the pill at `at` (points in the box), whose colour
    /// pours in.
    pub fn switch(&self, forward: bool, at: Point, colour: Option<[f32; 3]>) {
        self.ask(Ask::Switch(forward, at, colour));
    }

    /// Something keeps it stirred (an answer being written): `level` 0..1.
    pub fn keep_stirred(&self, level: f32) {
        self.ask(Ask::Stir(level));
    }

    /// The launcher opened: one burst of random swirls all through the liquid.
    pub fn burst(&self) {
        self.ask(Ask::Burst);
    }

    /// Goes over to the engine installed now, ahead of the next frame.
    pub fn follow(&self) {
        self.ask(Ask::Follow);
    }

    /// The liquid runs for a frame drawn on `device` from now on, its passes compiled ahead of
    /// the first step: what's given back hears once they are.
    pub fn draw_on(&self, device: &wgpu::Device) -> Receiver<()> {
        let (done, wait) = sync_channel(1);
        self.ask(Ask::On(Some(On::of(device)), Some(done)));
        wait
    }

    /// Lets go of the frame's graphics device, and returns once it has: on Direct3D 12 nothing may
    /// hold a lost device when Rune asks for the next.
    pub fn let_go(&self) {
        let (done, wait) = sync_channel(1);
        self.ask(Ask::On(None, Some(done)));
        if wait.recv_timeout(LET_GO).is_err() {
            crate::log::line("goo: the liquid didn't let go of the graphics device");
        }
    }

    /// Keeps it moving for a while yet: called every frame that shows it.
    pub fn keep_alive(&self) {
        let Ok(mut inbox) = self.shared.inbox.lock() else { return };
        let now = Instant::now();
        inbox.rested |= inbox.until <= now;
        inbox.until = now + SHOWN_FOR;
    }

    /// A frame took the newest liquid: it moves on for the next.
    pub fn shown(&self) {
        if let Ok(mut inbox) = self.shared.inbox.lock() {
            inbox.frame = Some(Instant::now());
        }
        self.shared.wake.notify_one();
    }

    /// The newest liquid.
    pub fn flow(&self) -> Arc<Flow> {
        self.shared.flow.lock().map(|f| f.clone()).unwrap_or_default()
    }

    /// How long its steps took since this was last asked, ms.
    pub fn take_work_ms(&self) -> f32 {
        self.shared.work_ns.swap(0, Ordering::Relaxed) as f32 / 1e6
    }
}

/// The liquid's thread: takes what was asked, moves the liquid on with each frame shown, and sleeps
/// while none is.
fn run(mut goo: Goo, shared: &Shared) {
    let mut last = Instant::now();
    loop {
        let (asks, frame, rested) = {
            let Ok(mut inbox) = shared.inbox.lock() else { return };
            while !inbox.stop && !inbox.due() {
                let Ok(woken) = shared.wake.wait(inbox) else { return };
                inbox = woken;
            }
            if inbox.stop {
                return;
            }
            (std::mem::take(&mut inbox.asks), inbox.frame.take(), std::mem::take(&mut inbox.rested))
        };
        let began = Instant::now();
        if rested {
            last = began;
        }
        let publish = |flow: Flow| {
            if let Ok(mut f) = shared.flow.lock() {
                *f = Arc::new(flow);
            }
        };
        let mut devices = Vec::new();
        for ask in asks {
            match ask {
                Ask::On(on, done) => devices.push((on, done)),
                ask => goo.feel(ask),
            }
        }
        for (on, done) in devices {
            // (The frame has something to draw while the passes compile.)
            publish(goo.advance(None));
            // A first step at once, so it's never drawn before it has maps.
            let first = on.is_some().then_some(FIRST_STEP);
            goo.liquid.on(on);
            publish(goo.advance(first));
            if let Some(done) = done {
                // (Whoever waited may have given up.)
                let _ = done.try_send(());
            }
        }
        let dt = frame.map(|at| at.saturating_duration_since(last).as_secs_f32());
        last = last.max(frame.unwrap_or(last));
        publish(goo.advance(dt));
        shared.work_ns.fetch_add(began.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests;
