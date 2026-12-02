//! What the sound, the haptics and the liquid read of the engine each frame: the finger, the frame
//! clock, the signals and the snap events ([`Feedback`]), and how the goo dot's body moves on screen
//! ([`BodyDrive`]).
//!
//! Port of swipely `menu/FeedbackEngine.kt` (`BodyDrive`, `FingerState`, `FeedbackEngine` with its
//! `FeedbackSignals` and `FeedbackEvents`). Same `f32` maths and order of operations
//! (`engine/spec/feedback`). swipely hands the signals and events to its audio thread lock-free; here
//! they are plain values, and the app hands them on.

use crate::body::GelBody;
use crate::taps::SwingAhead;

/// `Math.PI.toFloat()`.
const PI_F: f32 = std::f64::consts::PI as f32;

/// `Math.min(float, float)`: NaN if either is.
#[inline]
fn jmin(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() {
        f32::NAN
    } else if a < b {
        a
    } else {
        b
    }
}

/// `Math.round(float)`: the nearest whole number, halves up.
#[inline]
pub fn jround(x: f32) -> i32 {
    if x.is_nan() {
        return 0;
    }
    let f = x.floor();
    (if x - f >= 0.5 { f + 1.0 } else { f }) as i32
}

/// How the goo dot's body moves on screen, for the liquid inside it: its velocity, and its
/// accelerations on a fixed clock ([`Self::TICK`]) whatever the frames' lengths.
#[derive(Clone, Debug)]
pub struct BodyDrive {
    /// Px to one of the dot's radii, set by the goo pass drawing it.
    pub unit: f32,
    /// The body's squash as drawn and the way it lies, radians.
    pub flat: f32,
    pub angle: f32,
    vel_x: f32,
    vel_y: f32,
    frame: i64,
    t_acc: f32,
    dx: f32,
    dy: f32,
    pvx: f32,
    pvy: f32,
    ax: [f32; Self::CAP],
    ay: [f32; Self::CAP],
    first: usize,
    count: usize,
}

impl Default for BodyDrive {
    fn default() -> Self {
        Self {
            unit: 0.0,
            flat: 0.0,
            angle: 0.0,
            vel_x: 0.0,
            vel_y: 0.0,
            frame: i64::MIN,
            t_acc: 0.0,
            dx: 0.0,
            dy: 0.0,
            pvx: 0.0,
            pvy: 0.0,
            ax: [0.0; Self::CAP],
            ay: [0.0; Self::CAP],
            first: 0,
            count: 0,
        }
    }
}

impl BodyDrive {
    /// The clock its accelerations are worked out on, s: the liquid's default step.
    pub const TICK: f32 = 1.0 / 60.0;
    const CAP: usize = 8;
    const MAX_MOVE: f32 = 0.1;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn vel_x(&self) -> f32 {
        self.vel_x
    }
    pub fn vel_y(&self) -> f32 {
        self.vel_y
    }
    /// The frame it last moved in.
    pub fn frame(&self) -> i64 {
        self.frame
    }
    /// Ticks waiting to be read.
    pub fn pending(&self) -> usize {
        self.count
    }

    /// Forgets its motion: the dot is somewhere else.
    pub fn reset(&mut self) {
        self.vel_x = 0.0;
        self.vel_y = 0.0;
        self.t_acc = 0.0;
        self.dx = 0.0;
        self.dy = 0.0;
        self.pvx = 0.0;
        self.pvy = 0.0;
        self.count = 0;
    }

    /// The body moved (`mx`, `my`) px over `dt` s in frame `frame_id`; a frame missed forgets what came before.
    pub fn move_by(&mut self, mx: f32, my: f32, dt: f32, frame_id: i64) {
        if frame_id == self.frame {
            return;
        }
        if frame_id != self.frame.wrapping_add(1) {
            self.reset();
        }
        self.frame = frame_id;
        if dt <= 0.0 {
            return;
        }
        self.vel_x = mx / dt;
        self.vel_y = my / dt;
        let mut rest = jmin(dt, Self::MAX_MOVE);
        let whole = rest;
        while rest > 1e-6 {
            let take = jmin(rest, Self::TICK - self.t_acc);
            let f = take / whole;
            self.dx += mx * f;
            self.dy += my * f;
            self.t_acc += take;
            rest -= take;
            if self.t_acc >= Self::TICK - 1e-6 {
                self.close();
            }
        }
    }

    fn close(&mut self) {
        let vx = self.dx / Self::TICK;
        let vy = self.dy / Self::TICK;
        let x = (vx - self.pvx) / Self::TICK;
        let y = (vy - self.pvy) / Self::TICK;
        self.pvx = vx;
        self.pvy = vy;
        self.dx = 0.0;
        self.dy = 0.0;
        self.t_acc = 0.0;
        if x.abs() + y.abs() < 1e-3 {
            return;
        }
        if self.count == Self::CAP {
            self.first = (self.first + 1) % Self::CAP;
            self.count -= 1;
        }
        let k = (self.first + self.count) % Self::CAP;
        self.ax[k] = x;
        self.ay[k] = y;
        self.count += 1;
    }

    /// Throws the waiting ticks away.
    pub fn drop_ticks(&mut self) {
        self.count = 0;
    }

    /// Moves the waiting ticks' accelerations (px/s²) into `out_x`, `out_y` from index `n`, up to
    /// their size; the new count.
    pub fn take(&mut self, out_x: &mut [f32], out_y: &mut [f32], n: usize) -> usize {
        let mut k = n;
        let size = out_x.len().min(out_y.len());
        while self.count > 0 && k < size {
            out_x[k] = self.ax[self.first];
            out_y[k] = self.ay[self.first];
            self.first = (self.first + 1) % Self::CAP;
            self.count -= 1;
            k += 1;
        }
        k
    }
}

/// The finger as the touch events report it: where it is and how fast it moves, a least-squares
/// fit over the last [`Self::WINDOW_MS`].
#[derive(Clone, Debug)]
pub struct FingerState {
    ts: [i64; Self::SAMPLES],
    xs: [f32; Self::SAMPLES],
    ys: [f32; Self::SAMPLES],
    count: i32,
    down: bool,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    /// Its contact's size as the screen reports it; nothing reads it yet.
    pub contact: f32,
}

impl Default for FingerState {
    fn default() -> Self {
        Self {
            ts: [0; Self::SAMPLES],
            xs: [0.0; Self::SAMPLES],
            ys: [0.0; Self::SAMPLES],
            count: 0,
            down: false,
            x: f32::NAN,
            y: f32::NAN,
            vx: 0.0,
            vy: 0.0,
            contact: 0.0,
        }
    }
}

impl FingerState {
    const SAMPLES: usize = 16;
    pub const WINDOW_MS: i64 = 40;
    pub const STALE_MS: i64 = 60;

    pub fn new() -> Self {
        Self::default()
    }
    pub fn down(&self) -> bool {
        self.down
    }
    pub fn x(&self) -> f32 {
        self.x
    }
    pub fn y(&self) -> f32 {
        self.y
    }
    pub fn vx(&self) -> f32 {
        self.vx
    }
    pub fn vy(&self) -> f32 {
        self.vy
    }
    pub fn speed(&self) -> f32 {
        (self.vx as f64).hypot(self.vy as f64) as f32
    }

    /// The finger lifted, or a new one is about to touch.
    pub fn reset(&mut self) {
        self.count = 0;
        self.down = false;
        self.x = f32::NAN;
        self.y = f32::NAN;
        self.vx = 0.0;
        self.vy = 0.0;
        self.contact = 0.0;
    }

    /// A sample at `t`, ms: the finger at (`px`, `py`).
    pub fn add(&mut self, t: i64, px: f32, py: f32) {
        let i = self.count.rem_euclid(Self::SAMPLES as i32) as usize;
        self.ts[i] = t;
        self.xs[i] = px;
        self.ys[i] = py;
        self.count = self.count.wrapping_add(1);
        self.down = true;
        self.x = px;
        self.y = py;
    }

    /// Works its velocity out for the frame at `now`, ms.
    pub fn update(&mut self, now: i64) {
        self.vx = 0.0;
        self.vy = 0.0;
        let n = self.count.min(Self::SAMPLES as i32);
        if !self.down || n < 2 {
            return;
        }
        let s = Self::SAMPLES as i32;
        let last = ((self.count - 1) % s) as usize;
        let t1 = self.ts[last];
        if now - t1 > Self::STALE_MS {
            return;
        }
        let at = |k: i32| ((last as i32 - k + s) % s) as usize;
        let mut m = 0;
        let mut st = 0f32;
        let mut sx = 0f32;
        let mut sy = 0f32;
        for k in 0..n {
            let i = at(k);
            let age = t1 - self.ts[i];
            if !(0..=Self::WINDOW_MS).contains(&age) {
                break;
            }
            st += (-age) as f32 / 1000.0;
            sx += self.xs[i] - self.xs[last];
            sy += self.ys[i] - self.ys[last];
            m += 1;
        }
        if m < 2 {
            return;
        }
        let mt = st / m as f32;
        let mx = sx / m as f32;
        let my = sy / m as f32;
        let mut stt = 0f32;
        let mut stx = 0f32;
        let mut sty = 0f32;
        for k in 0..m {
            let i = at(k);
            let dt = (-(t1 - self.ts[i])) as f32 / 1000.0 - mt;
            stt += dt * dt;
            stx += dt * (self.xs[i] - self.xs[last] - mx);
            sty += dt * (self.ys[i] - self.ys[last] - my);
        }
        if stt < 1e-7 {
            return;
        }
        self.vx = stx / stt;
        self.vy = sty / stt;
    }
}

/// The signals' places ([`Feedback::signals`]), as swipely's `FeedbackSignals`.
pub mod signal {
    pub const TIME: usize = 0;
    pub const AWAKE: usize = 1;
    pub const CORE: usize = 2;
    pub const CORE_VEL: usize = 3;
    pub const RIM: usize = 4;
    pub const RIM_VEL: usize = 5;
    pub const HZ: usize = 6;
    pub const SETTLE_MS: usize = 7;
    pub const KICKS: usize = 8;
    pub const WAY: usize = 9;
    pub const GAIN: usize = 10;
    pub const ENERGY: usize = 11;
    pub const FLOW: usize = 12;
    pub const SPIN: usize = 13;
    pub const SIDE: usize = 14;
    pub const FINGER: usize = 15;
    pub const DOT_X: usize = 16;
    pub const CORE_HZ: usize = 17;
    pub const EDDIES: usize = 18;
    pub const SHEAR: usize = 19;
    pub const N: usize = 20;
    pub const TIME_WRAP: i64 = 1 << 20;
}

/// The kinds of [`Event`], as swipely's `FeedbackEvents`.
pub mod event {
    pub const SNAP: i32 = 1;
    pub const LANDING: i32 = 2;
    pub const RIM: i32 = 3;
    pub const GLINT: i32 = 4;
    pub const WALL: i32 = 5;
}

/// One of the engine's events: a snap, the core landing after it, the rim's impacts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub kind: i32,
    pub time_ms: i64,
    pub size: f32,
    pub way: f32,
}

/// swipely's `FeedbackEngine`: the frame clock, the finger, the signals the sound reads and the
/// snap events, from the gel body each frame binds. Bodies are named by an id the app gives (it
/// passes the body itself where its values are read).
#[derive(Clone, Debug)]
pub struct Feedback {
    pub finger: FingerState,
    frame_ms: i64,
    dt_ms: f32,
    frame_id: i64,
    body: Option<u64>,
    shown: Option<u64>,
    /// Where the frame's goo dot is across the screen, px (NaN none).
    pub dot_x: f32,
    row_dx: f32,
    row_dy: f32,
    signals: [f32; signal::N],
    writes: u32,
    events: Vec<Event>,
    written: u64,
    event_body: Option<u64>,
    event_kicks: u32,
}

impl Default for Feedback {
    fn default() -> Self {
        Self {
            finger: FingerState::new(),
            frame_ms: 0,
            dt_ms: 16.0,
            frame_id: 0,
            body: None,
            shown: None,
            dot_x: f32::NAN,
            row_dx: 0.0,
            row_dy: 0.0,
            signals: [0.0; signal::N],
            writes: 0,
            events: Vec::with_capacity(16),
            written: 0,
            event_body: None,
            event_kicks: 0,
        }
    }
}

impl Feedback {
    /// A landing or a rim impact under this many swings is no event; how many rim impacts a snap foretells.
    pub const EVENT_MIN: f32 = 0.05;
    pub const RIM_EVENTS: usize = 3;

    pub fn new() -> Self {
        Self::default()
    }
    pub fn frame_ms(&self) -> i64 {
        self.frame_ms
    }
    pub fn dt_ms(&self) -> f32 {
        self.dt_ms
    }
    pub fn frame_id(&self) -> i64 {
        self.frame_id
    }
    pub fn signals(&self) -> &[f32; signal::N] {
        &self.signals
    }
    /// How many times the signals were written.
    pub fn writes(&self) -> u32 {
        self.writes
    }
    /// How many events were ever written.
    pub fn written(&self) -> u64 {
        self.written
    }

    /// One item's step along the row the goo dot snaps along, px.
    pub fn row_step(&mut self, dx: f32, dy: f32) {
        self.row_dx = dx;
        self.row_dy = dy;
    }

    /// How fast the finger moves along the goo dot's row, items a second; NaN when not known.
    pub fn finger_items(&self) -> f32 {
        let f = &self.finger;
        let d2 = self.row_dx * self.row_dx + self.row_dy * self.row_dy;
        if !f.down || d2 < 1.0 {
            return f32::NAN;
        }
        (f.vx * self.row_dx + f.vy * self.row_dy).abs() / d2
    }

    /// A new frame at `now`, ms.
    pub fn begin_frame(&mut self, now: i64) {
        self.dt_ms = (now - self.frame_ms).clamp(1, 100) as f32;
        self.frame_ms = now;
        self.frame_id += 1;
        self.shown = self.body;
        self.body = None;
        self.dot_x = f32::NAN;
        self.finger.update(now);
    }

    /// The gel body the frame's liquid rides in: the first one bound a frame.
    pub fn bind(&mut self, id: u64) {
        if self.body.is_none() {
            self.body = Some(id);
        }
    }

    /// The body bound this frame, whose values [`end_frame`](Self::end_frame) reads.
    pub fn frame_body(&self) -> Option<u64> {
        self.body
    }

    /// The body this frame (or the last one) drew: what [`snap_level`](Self::snap_level) and
    /// [`snap_gain`](Self::snap_gain) read.
    pub fn bound_body(&self) -> Option<u64> {
        self.body.or(self.shown)
    }

    /// How hard a body rings from its snaps; 0 with none.
    pub fn snap_level(b: Option<&GelBody>) -> f32 {
        b.map_or(0.0, |b| b.level())
    }

    /// How hard the last snap kicked a body; NaN when none took one.
    pub fn snap_gain(b: Option<&GelBody>) -> f32 {
        match b {
            Some(b) if b.awake() && b.kicks() > 0 => b.gain(),
            _ => f32::NAN,
        }
    }

    /// The frame is drawn. `b` is the body [`frame_body`](Self::frame_body) names (None with none).
    #[allow(clippy::too_many_arguments)]
    pub fn end_frame(
        &mut self,
        b: Option<&GelBody>,
        energy: f32,
        flow: f32,
        spin: f32,
        side: f32,
        eddies: f32,
        shear: f32,
    ) {
        use signal::*;
        let b = if self.body.is_some() { b } else { None };
        let s = &mut self.signals;
        s[TIME] = (self.frame_ms & (TIME_WRAP - 1)) as f32;
        let ringing = b.is_some_and(|b| b.awake());
        s[AWAKE] = if ringing { 1.0 } else { 0.0 };
        let rb = if ringing { b } else { None };
        s[CORE] = rb.map_or(0.0, |b| b.swing());
        s[CORE_VEL] = rb.map_or(0.0, |b| b.swing_vel());
        s[RIM] = rb.map_or(0.0, |b| b.flat());
        s[RIM_VEL] = rb.map_or(0.0, |b| b.flat_vel());
        s[HZ] = b.map_or(crate::tune::get(crate::tune::K::RING_HZ), |b| b.rim_hz());
        s[SETTLE_MS] = b.map_or(crate::tune::get(crate::tune::K::SETTLE_MS), |b| {
            b.settle_ms()
        });
        s[KICKS] = (b.map_or(0, |b| b.kicks()) & 0xFFFF) as f32;
        s[WAY] = b.map_or(0.0, |b| b.way());
        s[GAIN] = b.map_or(0.0, |b| b.gain());
        s[ENERGY] = if energy.is_nan() {
            0.0
        } else {
            energy.clamp(0.0, 1.0)
        };
        s[FLOW] = if flow.is_nan() {
            0.0
        } else {
            flow.clamp(0.0, 1.0)
        };
        s[SPIN] = if spin.is_nan() { 0.0 } else { spin };
        s[SIDE] = if side.is_nan() {
            0.0
        } else {
            side.clamp(-1.0, 1.0)
        };
        s[FINGER] = self.finger.speed();
        s[DOT_X] = if self.dot_x.is_nan() { 0.0 } else { self.dot_x };
        s[CORE_HZ] = b.map_or(crate::tune::get(crate::tune::K::RING_HZ), |b| b.hz());
        s[EDDIES] = if eddies.is_nan() {
            0.0
        } else {
            eddies.clamp(0.0, 1.0)
        };
        s[SHEAR] = if shear.is_nan() {
            0.0
        } else {
            shear.clamp(0.0, 1.0)
        };
        self.writes = self.writes.wrapping_add(1);
        if let (Some(id), Some(b)) = (self.body, b) {
            if self.event_body == Some(id)
                && b.kicks() != self.event_kicks
                && b.awake()
                && b.gain() > 0.0
            {
                self.snap_events(b);
            }
            self.event_body = Some(id);
            self.event_kicks = b.kicks();
        }
    }

    fn put(&mut self, kind: i32, time_ms: i64, size: f32, way: f32) {
        self.events.push(Event {
            kind,
            time_ms,
            size,
            way,
        });
        self.written += 1;
    }

    /// The snap `b` just took, and what it foretells: the core's landing and the rim's impacts.
    fn snap_events(&mut self, b: &GelBody) {
        let now = self.frame_ms;
        self.put(event::SNAP, now, b.gain(), b.way());
        let sigma = 1000.0 / b.settle_ms();
        let w = 2.0 * PI_F * b.hz();
        let x = b.swing();
        let v = b.swing_vel();
        let t = SwingAhead::zero_in(x, v, w, sigma);
        let size = SwingAhead::swing_at(x, v, w, sigma, t);
        let side = if x.abs() > 1e-4 { x } else { v };
        if size >= Self::EVENT_MIN {
            self.put(
                event::LANDING,
                now + jround(t * 1000.0) as i64,
                size,
                if side > 0.0 { -1.0 } else { 1.0 },
            );
        }
        let rw = 2.0 * PI_F * b.rim_hz();
        let mut rt = SwingAhead::peak_in(b.flat(), b.flat_vel(), rw, sigma);
        for _ in 0..Self::RIM_EVENTS {
            let flat = SwingAhead::place_at(b.flat(), b.flat_vel(), rw, sigma, rt);
            if flat < Self::EVENT_MIN {
                break;
            }
            self.put(event::RIM, now + jround(rt * 1000.0) as i64, flat, 0.0);
            rt += 2.0 * PI_F / rw;
        }
    }

    /// The events written since they were last taken, oldest first.
    pub fn take_events(&mut self) -> std::vec::Drain<'_, Event> {
        self.events.drain(..)
    }

    /// The events waiting to be taken.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// The menu is gone: nothing rings, the liquid is calm, no finger.
    pub fn sleep(&mut self) {
        self.body = None;
        self.finger.reset();
        self.dot_x = f32::NAN;
        self.end_frame(None, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    }
}
