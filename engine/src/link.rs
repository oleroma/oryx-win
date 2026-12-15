//! The engine as a separate file an app loads, and swaps while it runs.
//!
//! An engine file (`engine.dll`, built from `engine/dll`) gives one table, [`Api`], from its
//! exported `engine_api`. Everything crosses it as values by name ([`crate::pack`]), so the app
//! and the file may come from different engine versions. The app keeps its own built-in engine as
//! well: with no file, a file that doesn't match ([`crate::pack::API`]), or a file whose call
//! fails, it runs the built-in one.
//!
//! The app's side: the platform code loads the file and calls [`install`]. The liquid's parts
//! ([`Fluid`], [`LinkedSlosh`]) follow the installed file on their own: at their next step after a
//! swap they start again in it, from calm. Swapping keeps the old file loaded (never unloaded),
//! so nothing can still be running in it.
//!
//! The file's side: [`api`] is the table, made from this crate, so the same code runs in an app
//! (built in) and in the file, and the tests run it in-process.

use crate::fluid::{FluidCore, FluidInput, FluidOutput, SurfaceMotion};
use crate::material::LiquidPhysics;
use crate::pack::{self, fields, Fields, Pack, Val};
use crate::pushes::{Body, Feel, Finger, Pushes};
use crate::slosh::{Grid, Slosh, SloshStep};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// The engine release this crate is: `engine/VERSION` (a test keeps them the same).
pub const VERSION: &str = "0.39.0";

/// The table an engine file gives. `call` returns 0 when it worked; its output stays valid until
/// the next call on the same object.
#[repr(C)]
pub struct Api {
    pub api: u32,
    pub make: unsafe extern "C" fn(kind: *const u8, kind_len: usize) -> *mut c_void,
    pub free: unsafe extern "C" fn(obj: *mut c_void),
    pub call: unsafe extern "C" fn(
        obj: *mut c_void,
        verb: *const u8,
        verb_len: usize,
        input: *const u8,
        input_len: usize,
        out: *mut *const u8,
        out_len: *mut usize,
    ) -> i32,
}

// ---------------------------------------------------------------------------------------------
// The file's side.

enum Kind {
    Fluid {
        core: Box<FluidCore>,
        input: Box<FluidInput>,
        output: Box<FluidOutput>,
    },
    Slosh(Option<Box<Slosh>>),
    /// What moves the liquid from outside and its surface liquid ([`LinkedPushes`]).
    Surface(Box<Pushes>, Option<Box<Slosh>>),
    Tools,
}

struct Obj {
    kind: Kind,
    out: Pack,
    /// The last call's error, handed out as its output.
    err: Vec<u8>,
}

static TABLE: Api = Api {
    api: pack::API,
    make: obj_make,
    free: obj_free,
    call: obj_call,
};

/// This engine's table, as an engine file exports it.
pub fn api() -> &'static Api {
    &TABLE
}

unsafe fn bytes<'a>(p: *const u8, n: usize) -> &'a [u8] {
    if p.is_null() || n == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(p, n) }
    }
}

unsafe extern "C" fn obj_make(kind: *const u8, kind_len: usize) -> *mut c_void {
    let kind = match unsafe { bytes(kind, kind_len) } {
        b"fluid" => Kind::Fluid {
            core: Box::new(FluidCore::new()),
            input: Box::new(FluidInput::default()),
            output: Box::new(FluidOutput::default()),
        },
        b"slosh" => Kind::Slosh(None),
        b"surface" => Kind::Surface(Box::default(), None),
        b"tools" => Kind::Tools,
        _ => return std::ptr::null_mut(),
    };
    Box::into_raw(Box::new(Obj {
        kind,
        out: Pack::new(),
        err: Vec::new(),
    })) as *mut c_void
}

unsafe extern "C" fn obj_free(obj: *mut c_void) {
    if !obj.is_null() {
        drop(unsafe { Box::from_raw(obj as *mut Obj) });
    }
}

unsafe extern "C" fn obj_call(
    obj: *mut c_void,
    verb: *const u8,
    verb_len: usize,
    input: *const u8,
    input_len: usize,
    out: *mut *const u8,
    out_len: *mut usize,
) -> i32 {
    if obj.is_null() || out.is_null() || out_len.is_null() {
        return -1;
    }
    let o = unsafe { &mut *(obj as *mut Obj) };
    let verb = String::from_utf8_lossy(unsafe { bytes(verb, verb_len) }).into_owned();
    let input = unsafe { bytes(input, input_len) };
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| serve(o, &verb, input)));
    let (code, data) = match done {
        Ok(Ok(())) => (0, o.out.bytes()),
        Ok(Err(e)) => {
            o.err = e.into_bytes();
            (1, &o.err[..])
        }
        Err(p) => {
            let why = p
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| p.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a panic".into());
            o.err = format!("the engine stopped: {why}").into_bytes();
            (2, &o.err[..])
        }
    };
    unsafe {
        *out = data.as_ptr();
        *out_len = data.len();
    }
    code
}

fn serve(o: &mut Obj, verb: &str, input: &[u8]) -> Result<(), String> {
    o.out.clear();
    match (&mut o.kind, verb) {
        (
            Kind::Fluid {
                core,
                input: i,
                output,
            },
            "step",
        ) => {
            pack::read(input, |n, v| {
                if !take_shared(i, n, &v) {
                    i.take(n, &v);
                }
            })?;
            core.step(i, output);
            output.put(&mut o.out, "");
            let mut flakes = Vec::with_capacity(core.sparkle_count() * 3);
            for k in 0..core.sparkle_count() {
                flakes.extend([core.sparkle_x(k), core.sparkle_y(k), core.sparkle_phase(k)]);
            }
            o.out.fs("", "sparkles", &flakes);
            Ok(())
        }
        (Kind::Fluid { .. } | Kind::Tools, "motion") => {
            let (mut lp, mut finer, mut squash) = (LiquidPhysics::default(), 0.0, 0.0);
            pack::read(input, |n, v| match n {
                "finer" => finer = v.f32().unwrap_or(0.0),
                "squash" => squash = v.f32().unwrap_or(0.0),
                _ => {
                    if let Some(rest) = n.strip_prefix("physics.") {
                        lp.take(rest, &v);
                    }
                }
            })?;
            lp.motion(finer, squash).put(&mut o.out, "");
            Ok(())
        }
        (Kind::Slosh(s), "step") => {
            let mut a = SloshCall::default();
            let mut seed = 11i64;
            pack::read(input, |n, v| {
                if n == "seed" {
                    seed = v.i64().unwrap_or(11);
                } else {
                    a.take(n, &v);
                }
            })?;
            let s = s.get_or_insert_with(|| Box::new(Slosh::new(seed)));
            s.step(&a.step());
            s.put(&mut o.out, "");
            Ok(())
        }
        (Kind::Surface(pushes, slosh), "step") => {
            let mut a = SurfaceStep::default();
            pack::read(input, |n, v| a.take(n, &v))?;
            let slosh = slosh.get_or_insert_with(|| Box::new(Slosh::new(a.seed)));
            let mut i = FluidInput::default();
            a.run(pushes, slosh, &mut i);
            put_pushed(&i, &mut o.out);
            o.out.f("", "drift", a.motion.drift);
            o.out.fs("", "lag", &[pushes.lag().0, pushes.lag().1]);
            o.out.i("", "switches", pushes.switches);
            slosh.put(&mut o.out, "slosh.");
            Ok(())
        }
        (Kind::Tools, "info") => {
            o.out.i("", "api", pack::API as i64);
            o.out.text("", "version", VERSION.trim());
            Ok(())
        }
        (Kind::Tools, "tune.watch") => {
            let mut path = String::new();
            pack::read(input, |n, v| {
                if n == "path" {
                    path = v.text();
                }
            })?;
            if !path.is_empty() {
                crate::tune::watch(std::path::Path::new(&path));
            }
            Ok(())
        }
        (Kind::Tools, "profile") => {
            let app = String::from_utf8_lossy(input);
            let vals = crate::host::profile::values(&app).ok_or("no such app")?;
            for (d, v) in crate::host::settings::SETTINGS.iter().zip(vals) {
                o.out.f("", d.name, v);
            }
            Ok(())
        }
        (Kind::Tools, "look.hlsl") => {
            o.out.text("", "hlsl", crate::look::HLSL);
            Ok(())
        }
        _ => Err(format!("no call {verb} here")),
    }
}

/// The input's shared shapes, sent only when they change: flat lists, an empty one for none.
fn take_shared(i: &mut FluidInput, name: &str, v: &Val) -> bool {
    use crate::blocks::grid::Domain;
    use crate::blocks::push::shallows::{Floor, Marks, Placed};
    use crate::blocks::shape::Shape;
    let f: Vec<f32> = match name {
        "domain" | "floor" | "marks" => v.f32s().collect(),
        "region" => {
            let r: Vec<bool> = v.i32s().map(|x| x != 0).collect();
            i.region = (!r.is_empty()).then(|| Arc::new(r));
            return true;
        }
        _ => return false,
    };
    match name {
        "domain" => {
            i.domain = (f.len() >= 4).then(|| {
                Arc::new(Domain {
                    half_x: f[0],
                    half_y: f[1],
                    cols: f[2] as usize,
                    rows: f[3] as usize,
                    sd: f[4..].to_vec(),
                })
            })
        }
        "floor" => {
            i.floor = (f.len() >= 5).then(|| {
                Arc::new(Floor {
                    x0: f[0],
                    y0: f[1],
                    step: f[2],
                    cols: f[3] as usize,
                    rows: f[4] as usize,
                    cover: f[5..].to_vec(),
                    parts: Vec::new(),
                })
            })
        }
        _ => {
            i.marks = (!f.is_empty()).then(|| {
                let shapes = f[1..]
                    .as_chunks::<6>()
                    .0
                    .iter()
                    .map(|c| Placed {
                        x: c[0],
                        y: c[1],
                        shape: if c[2] == 0.0 {
                            Shape::Circle { r: c[3] }
                        } else {
                            Shape::Box {
                                hx: c[3],
                                hy: c[4],
                                round: c[5],
                            }
                        },
                    })
                    .collect();
                Arc::new(Marks {
                    shapes,
                    blend: f[0],
                })
            })
        }
    }
    true
}

fn put_shared(i: &FluidInput, sent: &mut [usize; 4], p: &mut Pack) {
    let id = |a: Option<*const ()>| a.map_or(0, |p| p as usize);
    let now = [
        id(i.domain.as_ref().map(|a| Arc::as_ptr(a) as *const ())),
        id(i.floor.as_ref().map(|a| Arc::as_ptr(a) as *const ())),
        id(i.marks.as_ref().map(|a| Arc::as_ptr(a) as *const ())),
        id(i.region.as_ref().map(|a| Arc::as_ptr(a) as *const ())),
    ];
    if now[0] != sent[0] {
        let mut f = Vec::new();
        if let Some(d) = &i.domain {
            f.extend([d.half_x, d.half_y, d.cols as f32, d.rows as f32]);
            f.extend_from_slice(&d.sd);
        }
        p.fs("", "domain", &f);
    }
    if now[1] != sent[1] {
        let mut f = Vec::new();
        if let Some(d) = &i.floor {
            f.extend([d.x0, d.y0, d.step, d.cols as f32, d.rows as f32]);
            f.extend_from_slice(&d.cover);
        }
        p.fs("", "floor", &f);
    }
    if now[2] != sent[2] {
        let mut f = Vec::new();
        if let Some(m) = &i.marks {
            use crate::blocks::shape::Shape;
            f.push(m.blend);
            for s in &m.shapes {
                f.extend(match s.shape {
                    Shape::Circle { r } => [s.x, s.y, 0.0, r, 0.0, 0.0],
                    Shape::Box { hx, hy, round } => [s.x, s.y, 1.0, hx, hy, round],
                });
            }
        }
        p.fs("", "marks", &f);
    }
    if now[3] != sent[3] {
        let r: Vec<i32> = i
            .region
            .as_ref()
            .map_or(Vec::new(), |r| r.iter().map(|&b| b as i32).collect());
        p.is("", "region", &r);
    }
    *sent = now;
}

/// One call of [`Slosh::step`] as the link sends it, by name (`has_grid` says if `grid` counts).
#[derive(Clone, Copy, Debug)]
struct SloshCall {
    motion: SurfaceMotion,
    body_vx: f32,
    body_vy: f32,
    finger_vx: f32,
    finger_vy: f32,
    switches: i64,
    dt_ms: f32,
    with_noise: bool,
    has_grid: bool,
    grid: Grid,
    flat: f32,
    angle: f32,
}

impl Default for SloshCall {
    fn default() -> Self {
        SloshCall {
            motion: SurfaceMotion::default(),
            body_vx: 0.0,
            body_vy: 0.0,
            finger_vx: 0.0,
            finger_vy: 0.0,
            switches: 0,
            dt_ms: 0.0,
            with_noise: true,
            has_grid: false,
            grid: Grid::default(),
            flat: 0.0,
            angle: 0.0,
        }
    }
}

impl SloshCall {
    fn of(a: &SloshStep) -> Self {
        SloshCall {
            motion: a.motion,
            body_vx: a.body_vx,
            body_vy: a.body_vy,
            finger_vx: a.finger_vx,
            finger_vy: a.finger_vy,
            switches: a.switches,
            dt_ms: a.dt_ms,
            with_noise: a.with_noise,
            has_grid: a.grid.is_some(),
            grid: a.grid.unwrap_or_default(),
            flat: a.flat,
            angle: a.angle,
        }
    }

    fn step(&self) -> SloshStep {
        SloshStep {
            motion: self.motion,
            body_vx: self.body_vx,
            body_vy: self.body_vy,
            finger_vx: self.finger_vx,
            finger_vy: self.finger_vy,
            switches: self.switches,
            dt_ms: self.dt_ms,
            with_noise: self.with_noise,
            grid: self.has_grid.then_some(self.grid),
            flat: self.flat,
            angle: self.angle,
        }
    }
}

fields!(SloshCall {
    f body_vx, f body_vy, f finger_vx, f finger_vy, l switches, f dt_ms, b with_noise, b has_grid,
    f flat, f angle,
} nested { motion, grid });

/// What waits to push the liquid, given at its next step ([`LinkedPushes`]).
#[derive(Clone, Debug, Default)]
struct Events {
    moved: (f32, f32),
    /// Each kick: its way (x, y) and strength.
    kicks: Vec<f32>,
    /// Each character: where (x, y), added (1) or taken away (0), and the rate.
    typed: Vec<f32>,
    burst: bool,
}

impl Events {
    fn give(&self, p: &mut Pushes) {
        if self.moved != (0.0, 0.0) {
            p.moved(self.moved.0, self.moved.1);
        }
        for k in self.kicks.as_chunks::<3>().0 {
            p.kick((k[0], k[1]), k[2]);
        }
        for t in self.typed.as_chunks::<4>().0 {
            p.typed((t[0], t[1]), t[2] > 0.5, t[3]);
        }
        if self.burst {
            p.burst();
        }
    }
}

/// One call of [`Pushes::step`] with what waited for it, by name.
#[derive(Clone, Debug, Default)]
struct SurfaceStep {
    seed: i64,
    events: Events,
    dt: f32,
    cx: f32,
    cy: f32,
    feel: Feel,
    finger: Option<Finger>,
    body: Option<(f32, f32)>,
    ticks: Vec<(f32, f32)>,
    motion: SurfaceMotion,
    grid: Grid,
}

impl SurfaceStep {
    fn put(&self, p: &mut Pack) {
        p.i("", "seed", self.seed);
        let e = &self.events;
        p.fs("", "moved", &[e.moved.0, e.moved.1]);
        p.fs("", "kicks", &e.kicks);
        p.fs("", "typed", &e.typed);
        p.b("", "burst", e.burst);
        p.f("", "dt", self.dt);
        p.f("", "cx", self.cx);
        p.f("", "cy", self.cy);
        self.feel.put(p, "feel.");
        if let Some(f) = &self.finger {
            f.put(p, "finger.");
        }
        if let Some((vx, vy)) = self.body {
            p.fs("", "body", &[vx, vy]);
            let t: Vec<f32> = self.ticks.iter().flat_map(|&(x, y)| [x, y]).collect();
            p.fs("", "ticks", &t);
        }
        self.motion.put(p, "motion.");
        self.grid.put(p, "grid.");
    }

    fn take(&mut self, n: &str, v: &Val) {
        let fs = || v.f32s().collect::<Vec<f32>>();
        match n {
            "seed" => self.seed = v.i64().unwrap_or(11),
            "moved" => {
                let m = fs();
                if m.len() == 2 {
                    self.events.moved = (m[0], m[1]);
                }
            }
            "kicks" => self.events.kicks = fs(),
            "typed" => self.events.typed = fs(),
            "burst" => self.events.burst = v.bool().unwrap_or(false),
            "dt" => self.dt = v.f32().unwrap_or(0.0),
            "cx" => self.cx = v.f32().unwrap_or(0.0),
            "cy" => self.cy = v.f32().unwrap_or(0.0),
            "body" => {
                let b = fs();
                if b.len() == 2 {
                    self.body = Some((b[0], b[1]));
                }
            }
            "ticks" => {
                self.ticks = fs()
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|t| (t[0], t[1]))
                    .collect();
            }
            _ => {
                if let Some(rest) = n.strip_prefix("feel.") {
                    self.feel.take(rest, v);
                } else if let Some(rest) = n.strip_prefix("finger.") {
                    self.finger
                        .get_or_insert_with(Finger::default)
                        .take(rest, v);
                } else if let Some(rest) = n.strip_prefix("motion.") {
                    self.motion.take(rest, v);
                } else if let Some(rest) = n.strip_prefix("grid.") {
                    self.grid.take(rest, v);
                }
            }
        }
    }

    /// Gives the events, then steps (`i`'s cx and cy set from the call).
    fn run(&mut self, p: &mut Pushes, slosh: &mut Slosh, i: &mut FluidInput) {
        self.events.give(p);
        i.cx = self.cx;
        i.cy = self.cy;
        let body = self.body.map(|(vx, vy)| Body {
            vx,
            vy,
            ticks: &self.ticks,
        });
        p.step(
            self.dt,
            &self.feel,
            body,
            self.finger,
            &mut self.motion,
            slosh,
            &self.grid,
            i,
        );
    }
}

/// What [`Pushes::step`] sets in the liquid's input, packed as "i." names.
fn put_pushed(i: &FluidInput, p: &mut Pack) {
    let pre = "i.";
    p.fs(pre, "tick_ax", &i.tick_ax);
    p.fs(pre, "tick_ay", &i.tick_ay);
    p.i(pre, "tick_n", i.tick_n as i64);
    for (n, v) in [
        ("body_vx", i.body_vx),
        ("body_vy", i.body_vy),
        ("finger_x", i.finger_x),
        ("finger_y", i.finger_y),
        ("finger_vx", i.finger_vx),
        ("finger_vy", i.finger_vy),
        ("drift_x", i.drift_x),
        ("drift_y", i.drift_y),
        ("drift_way", i.drift_way),
        ("dt", i.dt),
        ("move_slosh", i.move_slosh),
        ("move_swirls", i.move_swirls),
        ("swirl_burst", i.swirl_burst),
    ] {
        p.f(pre, n, v);
    }
    p.b(pre, "want_push", i.want_push);
}

// ---------------------------------------------------------------------------------------------
// The app's side.

/// A loaded engine file: its table and what it says it is.
#[derive(Clone)]
pub struct Link {
    api: &'static Api,
    /// Its engine release and where it came from, for the debug box.
    pub name: Arc<str>,
}

impl Link {
    /// Takes the table an engine file's `engine_api` returned. Err when it's missing or speaks
    /// another format.
    ///
    /// # Safety
    /// `api` must point to an [`Api`] that stays valid for the rest of the run (the file is never
    /// unloaded).
    pub unsafe fn new(api: *const Api, from: &str) -> Result<Link, String> {
        if api.is_null() {
            return Err("the engine file has no table".into());
        }
        let api: &'static Api = unsafe { &*api };
        if api.api != pack::API {
            return Err(format!(
                "the engine file speaks version {}, this app {}",
                api.api,
                pack::API
            ));
        }
        let link = Link {
            api,
            name: Arc::from(from),
        };
        let mut tools = link.make("tools")?;
        let mut version = String::new();
        pack::read(tools.call("info", &[])?, |n, v| {
            if n == "version" {
                version = v.text();
            }
        })?;
        Ok(Link {
            api,
            name: Arc::from(format!("{version} from {from}").as_str()),
        })
    }

    /// An object in the file: "fluid", "slosh" or "tools".
    pub fn make(&self, kind: &str) -> Result<Remote, String> {
        let obj = unsafe { (self.api.make)(kind.as_ptr(), kind.len()) };
        if obj.is_null() {
            return Err(format!("the engine file can't make {kind}"));
        }
        Ok(Remote { api: self.api, obj })
    }
}

/// An object living in an engine file.
pub struct Remote {
    api: &'static Api,
    obj: *mut c_void,
}

// One user at a time; the file's objects hold nothing tied to a thread.
unsafe impl Send for Remote {}

impl Remote {
    /// Calls `verb` with packed `input`; the packed output.
    pub fn call(&mut self, verb: &str, input: &[u8]) -> Result<&[u8], String> {
        let (mut out, mut len) = (std::ptr::null(), 0usize);
        let code = unsafe {
            (self.api.call)(
                self.obj,
                verb.as_ptr(),
                verb.len(),
                input.as_ptr(),
                input.len(),
                &mut out,
                &mut len,
            )
        };
        let data = unsafe { bytes(out, len) };
        if code == 0 {
            Ok(data)
        } else {
            Err(String::from_utf8_lossy(data).into_owned())
        }
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        unsafe { (self.api.free)(self.obj) }
    }
}

static CURRENT: Mutex<Option<Link>> = Mutex::new(None);
static GENERATION: AtomicU32 = AtomicU32::new(0);
static STATUS: Mutex<String> = Mutex::new(String::new());

/// Makes `link` the engine everything follows from its next step (None: the built-in one), which
/// starts the liquid again from calm; staying on the built-in engine changes nothing. `why` is said
/// in [`status`].
pub fn install(link: Option<Link>, why: &str) {
    if let Ok(mut c) = CURRENT.lock() {
        // Tell the file where the app's tune file is, so live tuning keeps working in it.
        if let (Some(l), Some(path)) = (&link, crate::tune::watched()) {
            if let Ok(mut t) = l.make("tools") {
                let mut p = Pack::new();
                p.text("", "path", &path.to_string_lossy());
                let _ = t.call("tune.watch", p.bytes());
            }
        }
        // Staying on the built-in engine changes nothing (only the reason said).
        let changed = c.is_some() || link.is_some();
        *c = link;
        if changed {
            GENERATION.fetch_add(1, Ordering::SeqCst);
        }
    }
    if let Ok(mut s) = STATUS.lock() {
        *s = why.to_string();
    }
}

/// The engine file in use (None: the built-in engine), and its generation (changes on each
/// [`install`]).
pub fn current() -> (u32, Option<Link>) {
    let link = CURRENT.lock().ok().and_then(|c| c.clone());
    (GENERATION.load(Ordering::SeqCst), link)
}

/// Which engine runs, in a line for the debug box.
pub fn status() -> String {
    let (_, link) = current();
    let why = STATUS.lock().map(|s| s.clone()).unwrap_or_default();
    match link {
        Some(l) => format!("engine file {}", l.name),
        None if why.is_empty() => format!("built-in engine {}", VERSION.trim()),
        None => format!("built-in engine {} ({why})", VERSION.trim()),
    }
}

/// A call into the file failed: back to the built-in engine for good (until a new file comes).
fn failed(e: &str) {
    install(None, &format!("the engine file failed: {e}"));
}

/// The liquid ([`FluidCore`]), built in or in the installed engine file, following [`install`].
pub struct Fluid {
    generation: u32,
    remote: Option<RemoteFluid>,
    local: Box<FluidCore>,
}

struct RemoteFluid {
    obj: Remote,
    sent: [usize; 4],
    pack: Pack,
    sparkles: Vec<f32>,
}

impl Default for Fluid {
    fn default() -> Self {
        Fluid::new()
    }
}

impl Fluid {
    /// The built-in liquid; it moves to the installed file, if any, at its first step.
    pub fn new() -> Fluid {
        Fluid {
            generation: u32::MAX,
            remote: None,
            local: Box::new(FluidCore::new()),
        }
    }

    /// Whether this liquid runs in an engine file.
    pub fn in_file(&self) -> bool {
        self.remote.is_some()
    }

    /// Starts again in the installed engine when it changed. True when it did (from calm).
    fn follow(&mut self) -> bool {
        let (generation, link) = current();
        if generation == self.generation {
            return false;
        }
        let first = self.generation == u32::MAX;
        self.generation = generation;
        self.remote = link.and_then(|l| match l.make("fluid") {
            Ok(obj) => Some(RemoteFluid {
                obj,
                sent: [0; 4],
                pack: Pack::new(),
                sparkles: Vec::new(),
            }),
            Err(e) => {
                failed(&e);
                None
            }
        });
        if !first {
            *self.local = FluidCore::new();
        }
        !first
    }

    /// One step ([`FluidCore::step`]). After a swap the input is taken as fresh.
    pub fn step(&mut self, i: &FluidInput, o: &mut FluidOutput) {
        if self.follow() && !i.fresh {
            let fresh = FluidInput {
                fresh: true,
                ..i.clone()
            };
            return self.step(&fresh, o);
        }
        if let Some(r) = &mut self.remote {
            r.pack.clear();
            put_shared(i, &mut r.sent, &mut r.pack);
            i.put(&mut r.pack, "");
            let got = r.obj.call("step", r.pack.bytes()).and_then(|bytes| {
                let mut flakes = Vec::new();
                pack::read(bytes, |n, v| {
                    if n == "sparkles" {
                        flakes.extend(v.f32s());
                    } else {
                        o.take(n, &v);
                    }
                })?;
                Ok(flakes)
            });
            match got {
                Ok(flakes) => {
                    r.sparkles = flakes;
                    return;
                }
                Err(e) => {
                    failed(&e);
                    self.follow();
                    let fresh = FluidInput {
                        fresh: true,
                        ..i.clone()
                    };
                    return self.local.step(&fresh, o);
                }
            }
        }
        self.local.step(i, o);
    }

    /// The liquid's surface motion from its physics ([`LiquidPhysics::motion`]), as the engine
    /// in use has it.
    pub fn motion(&mut self, lp: &LiquidPhysics, finer: f32, squash: f32) -> SurfaceMotion {
        if let Some(r) = &mut self.remote {
            let mut p = Pack::new();
            lp.put(&mut p, "physics.");
            p.f("", "finer", finer);
            p.f("", "squash", squash);
            let mut m = lp.motion(finer, squash);
            match r
                .obj
                .call("motion", p.bytes())
                .and_then(|b| pack::unpack(&mut m, b))
            {
                Ok(_) => return m,
                Err(e) => failed(&e),
            }
        }
        lp.motion(finer, squash)
    }

    pub fn sparkle_count(&self) -> usize {
        match &self.remote {
            Some(r) => r.sparkles.len() / 3,
            None => self.local.sparkle_count(),
        }
    }
    pub fn sparkle_x(&self, k: usize) -> f32 {
        match &self.remote {
            Some(r) => r.sparkles[3 * k],
            None => self.local.sparkle_x(k),
        }
    }
    pub fn sparkle_y(&self, k: usize) -> f32 {
        match &self.remote {
            Some(r) => r.sparkles[3 * k + 1],
            None => self.local.sparkle_y(k),
        }
    }
    pub fn sparkle_phase(&self, k: usize) -> f32 {
        match &self.remote {
            Some(r) => r.sparkles[3 * k + 2],
            None => self.local.sparkle_phase(k),
        }
    }
}

/// The surface liquid ([`Slosh`]), built in or in the installed engine file. Read its state
/// through `Deref` as a [`Slosh`].
pub struct LinkedSlosh {
    seed: i64,
    generation: u32,
    remote: Option<Remote>,
    /// The built-in one, or the file's state as last read.
    now: Slosh,
}

impl LinkedSlosh {
    pub fn new(seed: i64) -> LinkedSlosh {
        LinkedSlosh {
            seed,
            generation: u32::MAX,
            remote: None,
            now: Slosh::new(seed),
        }
    }

    fn follow(&mut self) {
        let (generation, link) = current();
        if generation == self.generation {
            return;
        }
        let first = self.generation == u32::MAX;
        self.generation = generation;
        self.remote = link.and_then(|l| l.make("slosh").map_err(|e| failed(&e)).ok());
        if !first {
            self.now = Slosh::new(self.seed);
        }
    }

    /// One frame ([`Slosh::step`]).
    pub fn step(&mut self, a: &SloshStep) {
        self.follow();
        if let Some(r) = &mut self.remote {
            let mut p = Pack::new();
            p.i("", "seed", self.seed);
            SloshCall::of(a).put(&mut p, "");
            match r
                .call("step", p.bytes())
                .and_then(|b| pack::unpack(&mut self.now, b))
            {
                Ok(_) => return,
                Err(e) => {
                    failed(&e);
                    self.follow();
                }
            }
        }
        self.now.step(a);
    }
}

impl std::ops::Deref for LinkedSlosh {
    type Target = Slosh;
    fn deref(&self) -> &Slosh {
        &self.now
    }
}

/// What moves the liquid from outside ([`Pushes`]) with its surface liquid ([`Slosh`]), built in
/// or in the installed engine file, so a new engine file changes how drags, switches and typing
/// push the liquid with no app build. The app tells it what happens as it happens; each step
/// hands it all over. Read the surface liquid's state through `Deref` as a [`Slosh`].
pub struct LinkedPushes {
    seed: i64,
    generation: u32,
    remote: Option<Remote>,
    local: Pushes,
    /// The built-in surface liquid, or the file's state as last read.
    now: Slosh,
    events: Events,
    /// The file's felt-place lag and switch count as last read.
    lag: (f32, f32),
    switches: i64,
}

impl LinkedPushes {
    pub fn new(seed: i64) -> LinkedPushes {
        LinkedPushes {
            seed,
            generation: u32::MAX,
            remote: None,
            local: Pushes::default(),
            now: Slosh::new(seed),
            events: Events::default(),
            lag: (0.0, 0.0),
            switches: 0,
        }
    }

    fn follow(&mut self) {
        let (generation, link) = current();
        if generation == self.generation {
            return;
        }
        let first = self.generation == u32::MAX;
        self.generation = generation;
        self.remote = link.and_then(|l| l.make("surface").map_err(|e| failed(&e)).ok());
        if !first {
            self.local = Pushes::default();
            self.now = Slosh::new(self.seed);
            self.lag = (0.0, 0.0);
            self.switches = 0;
        }
    }

    /// [`Pushes::moved`].
    pub fn moved(&mut self, dx: f32, dy: f32) {
        self.events.moved = (self.events.moved.0 + dx, self.events.moved.1 + dy);
    }

    /// [`Pushes::lag`], counting what moved since the last step.
    pub fn lag(&self) -> (f32, f32) {
        let l = if self.remote.is_some() {
            self.lag
        } else {
            self.local.lag()
        };
        (l.0 + self.events.moved.0, l.1 + self.events.moved.1)
    }

    /// [`Pushes::switched`].
    pub fn switched(&mut self, forward: bool, strength: f32) {
        self.kick((if forward { 1.0 } else { -1.0 }, 0.0), strength);
    }

    /// [`Pushes::kick`].
    pub fn kick(&mut self, way: (f32, f32), strength: f32) {
        self.events.kicks.extend([way.0, way.1, strength]);
    }

    /// [`Pushes::typed`].
    pub fn typed(&mut self, at: (f32, f32), added: bool, rate: f32) {
        self.events
            .typed
            .extend([at.0, at.1, if added { 1.0 } else { 0.0 }, rate]);
    }

    /// [`Pushes::burst`].
    pub fn burst(&mut self) {
        self.events.burst = true;
    }

    /// Tab switches and kicks so far ([`Pushes::switches`]), counting those since the last step.
    pub fn switches(&self) -> i64 {
        let queued = (self.events.kicks.len() / 3) as i64;
        queued
            + if self.remote.is_some() {
                self.switches
            } else {
                self.local.switches
            }
    }

    /// One step ([`Pushes::step`]): what happened since the last one, then the step. `i.cx` and
    /// `i.cy` must be set.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        dt: f32,
        feel: &Feel,
        body: Option<Body>,
        finger: Option<Finger>,
        motion: &mut SurfaceMotion,
        grid: &Grid,
        i: &mut FluidInput,
    ) {
        self.follow();
        let events = std::mem::take(&mut self.events);
        if let Some(r) = &mut self.remote {
            let a = SurfaceStep {
                seed: self.seed,
                events: events.clone(),
                dt,
                cx: i.cx,
                cy: i.cy,
                feel: *feel,
                finger,
                body: body.map(|b| (b.vx, b.vy)),
                ticks: body.map_or(Vec::new(), |b| b.ticks.to_vec()),
                motion: *motion,
                grid: *grid,
            };
            let mut p = Pack::new();
            a.put(&mut p);
            let (now, lag, switches) = (&mut self.now, &mut self.lag, &mut self.switches);
            let got = r.call("step", p.bytes()).and_then(|b| {
                pack::read(b, |n, v| {
                    if let Some(rest) = n.strip_prefix("i.") {
                        i.take(rest, &v);
                    } else if let Some(rest) = n.strip_prefix("slosh.") {
                        now.take(rest, &v);
                    } else {
                        match n {
                            "drift" => motion.drift = v.f32().unwrap_or(motion.drift),
                            "lag" => {
                                let l: Vec<f32> = v.f32s().collect();
                                if l.len() == 2 {
                                    *lag = (l[0], l[1]);
                                }
                            }
                            "switches" => *switches = v.i64().unwrap_or(*switches),
                            _ => {}
                        }
                    }
                })
            });
            match got {
                Ok(()) => return,
                Err(e) => {
                    failed(&e);
                    self.follow();
                }
            }
        }
        events.give(&mut self.local);
        self.local
            .step(dt, feel, body, finger, motion, &mut self.now, grid, i);
    }
}

impl std::ops::Deref for LinkedPushes {
    type Target = Slosh;
    fn deref(&self) -> &Slosh {
        &self.now
    }
}

/// The look's shader source (HLSL) of the engine in use.
pub fn look_hlsl() -> String {
    let (_, link) = current();
    if let Some(l) = link {
        let got = l.make("tools").and_then(|mut t| {
            let mut text = String::new();
            pack::read(t.call("look.hlsl", &[])?, |n, v| {
                if n == "hlsl" {
                    text = v.text();
                }
            })?;
            Ok(text)
        });
        match got {
            Ok(t) if !t.is_empty() => return t,
            Ok(_) => {}
            Err(e) => failed(&e),
        }
    }
    crate::look::HLSL.to_string()
}

/// `app`'s profile ([`crate::host::profile::values`]) as the engine in use has it: a newer engine
/// file brings newer defaults with no app build. Settings this engine has and the file's lacks
/// keep this one's.
pub fn profile(app: &str) -> Option<Vec<f32>> {
    let mut vals = crate::host::profile::values(app)?;
    let (_, link) = current();
    if let Some(l) = link {
        let got = l.make("tools").and_then(|mut t| {
            let mut got = Vec::new();
            pack::read(t.call("profile", app.as_bytes())?, |n, v| {
                if let Some(x) = v.f32() {
                    got.push((n.to_string(), x));
                }
            })?;
            Ok(got)
        });
        // An older engine file has no profiles: this engine's stand.
        if let Ok(got) = got {
            for (n, x) in got {
                if let Some(k) = crate::host::settings::SETTINGS
                    .iter()
                    .position(|s| s.name == n)
                {
                    vals[k] = x;
                }
            }
        }
    }
    Some(vals)
}
