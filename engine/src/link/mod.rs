//! The engine as a separate file an app loads, and swaps while it runs.
//!
//! An engine file (`engine.dll`, built from `engine/dll`) gives one table, [`Api`], from its
//! exported `engine_api`. Everything crosses it as values by name ([`crate::pack`]), so the app
//! and the file may come from different engine versions. The app has an engine built in as well,
//! and talks to it through the same table ([`Link::built_in`]): one way in, whichever runs.
//!
//! What an app has of the engine lives behind the table, each an object there with its app-side
//! part here:
//!  - [`liquid::Liquid`]: the liquid in its shape, on the graphics chip, and what draws it (its
//!    maps, the look's numbers, the text's zone);
//!  - `gas::Gas` (feature `share-vulkan`): an app's gases, on the app's own graphics device;
//!  - [`tools`]: the settings list and what the settings come to, and the look's shader;
//!  - [`motion`]: the tab's trail and the frame-rate governor;
//!  - [`sound`]: the sound's player and mixer.
//!
//! The platform code loads the file and calls [`install`]. Each part follows the installed engine
//! on its own ([`Part`]): at its next call after a swap it is made anew there and told again what
//! the app last told it, so the liquid starts from calm and nothing else changes. A file that
//! speaks another format ([`crate::pack::API`]) isn't taken, and one whose call fails is left for
//! the built-in engine. A file is never unloaded, so nothing can still be running in it.

#[cfg(feature = "share-vulkan")]
pub mod gas;
pub mod liquid;
pub mod maps;
pub mod motion;
pub mod sound;
pub mod tools;

use crate::pack::{self, Pack, Val};
#[cfg(feature = "share-vulkan")]
use maps::Freed;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// The engine release this crate is: `engine/VERSION` (a test keeps them the same).
pub const VERSION: &str = "0.57.0";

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
// The engine's side.

/// An object behind the table. Every kind takes "set" with whatever it is told once and keeps.
trait Serve: Send {
    fn call(&mut self, verb: &str, input: &[u8], out: &mut Pack) -> Result<(), String>;

    /// The mixer's commands, when that's what it carries ([`sound`]).
    fn mail(&mut self) -> Option<&mut Vec<crate::play::Cmd>> {
        None
    }
}

struct Obj {
    it: Box<dyn Serve>,
    out: Pack,
    /// The last call's error, handed out as its output.
    err: Vec<u8>,
}

impl Obj {
    fn raw(it: Box<dyn Serve>) -> *mut c_void {
        let o = Obj {
            it,
            out: Pack::new(),
            err: Vec::new(),
        };
        Box::into_raw(Box::new(o)) as *mut c_void
    }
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
    let kind = unsafe { bytes(kind, kind_len) };
    let made = std::panic::catch_unwind(|| -> Option<Box<dyn Serve>> {
        Some(match kind {
            b"liquid" => Box::new(liquid::Served::default()),
            #[cfg(feature = "share-vulkan")]
            b"gas" => Box::new(gas::Served::default()),
            b"tools" => Box::new(tools::Served),
            b"trail" => Box::new(motion::ServedTrail::default()),
            b"governor" => Box::new(motion::ServedGovernor::default()),
            b"player" => Box::new(sound::ServedPlayer::default()),
            b"mixer" => Box::new(sound::ServedMixer::default()),
            _ => return None,
        })
    });
    made.ok().flatten().map_or(std::ptr::null_mut(), Obj::raw)
}

unsafe extern "C" fn obj_free(obj: *mut c_void) {
    if !obj.is_null() {
        let o = unsafe { Box::from_raw(obj as *mut Obj) };
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(o)));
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
    let verb = std::str::from_utf8(unsafe { bytes(verb, verb_len) }).unwrap_or("");
    let input = unsafe { bytes(input, input_len) };
    o.out.clear();
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        o.it.call(verb, input, &mut o.out)
    }));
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

fn no_call(verb: &str) -> Result<(), String> {
    Err(format!("no call {verb} here"))
}

// ---------------------------------------------------------------------------------------------
// The app's side.

/// An engine the app can run: its table and what it says it is.
#[derive(Clone)]
pub struct Link {
    api: &'static Api,
    /// Its engine release and where it came from, for the debug box.
    pub name: Arc<str>,
}

impl Link {
    /// The engine this app was built with.
    pub fn built_in() -> Link {
        Link {
            api: &TABLE,
            name: Arc::from(VERSION),
        }
    }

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
        let mut version = String::new();
        pack::read(link.make("tools")?.call("info", &[])?, |n, v| {
            if n == "version" {
                version = v.text();
            }
        })?;
        Ok(Link {
            api,
            name: Arc::from(format!("{version} from {from}").as_str()),
        })
    }

    /// The engine file at `path` (a `.so`), named after `from` ([`Link::new`]).
    ///
    /// # Safety
    /// The file is an engine's, checked by the app: loading it runs it.
    #[cfg(unix)]
    pub unsafe fn load(path: &std::path::Path, from: &str) -> Result<Link, String> {
        use std::ffi::{c_char, c_int, CStr, CString};
        extern "C" {
            fn dlopen(path: *const c_char, how: c_int) -> *mut c_void;
            fn dlsym(lib: *mut c_void, name: *const c_char) -> *mut c_void;
            fn dlerror() -> *const c_char;
        }
        // Every symbol found at once, and none given to other libraries (the same in every libc).
        const RTLD_NOW: c_int = 2;
        let name = CString::new(path.as_os_str().as_encoded_bytes()).map_err(|e| e.to_string())?;
        unsafe {
            let lib = dlopen(name.as_ptr(), RTLD_NOW);
            if lib.is_null() {
                let why = dlerror();
                return Err(match why.is_null() {
                    true => "the engine file didn't load".into(),
                    false => CStr::from_ptr(why).to_string_lossy().into_owned(),
                });
            }
            let api = dlsym(lib, c"engine_api".as_ptr());
            if api.is_null() {
                return Err("the engine file has no table".into());
            }
            let api: extern "C" fn() -> *const Api = std::mem::transmute(api);
            Link::new(api(), from)
        }
    }

    /// An object of the engine's, by its kind.
    pub fn make(&self, kind: &str) -> Result<Remote, String> {
        let obj = unsafe { (self.api.make)(kind.as_ptr(), kind.len()) };
        if obj.is_null() {
            return Err(format!("the engine file can't make {kind}"));
        }
        Ok(Remote { api: self.api, obj })
    }
}

/// An object living in an engine.
pub struct Remote {
    api: &'static Api,
    obj: *mut c_void,
}

// One user at a time; the engine's objects hold nothing tied to a thread ([`Serve`] is Send).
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

/// What the app has of one of the engine's objects: made in the engine in use, and made anew
/// there when another is installed, told again all it was told to keep.
pub(crate) struct Part {
    kind: &'static str,
    generation: Option<u32>,
    obj: Option<Remote>,
    /// What it was told once and keeps, by name: the last of each, in the order first told.
    kept: Vec<(&'static str, Pack)>,
    /// Told since the last call, in order: what it keeps and what happened.
    told: Pack,
}

impl Part {
    pub(crate) const fn new(kind: &'static str) -> Part {
        Part {
            kind,
            generation: None,
            obj: None,
            kept: Vec::new(),
            told: Pack::new(),
        }
    }

    /// Something that happens once, `put` packing it; it goes with the next call.
    fn tell(&mut self, put: impl FnOnce(&mut Pack)) {
        put(&mut self.told);
    }

    /// Something the object keeps, `put` packing it under `name`: told with the next call, and
    /// again to each new engine's.
    fn keep(&mut self, name: &'static str, put: impl FnOnce(&mut Pack)) {
        let mut p = Pack::new();
        put(&mut p);
        self.told.append(&p);
        match self.kept.iter_mut().find(|(n, _)| *n == name) {
            Some((_, was)) => *was = p,
            None => self.kept.push((name, p)),
        }
    }

    /// Makes the object in the engine in use when that changed. True when it did.
    fn follow(&mut self) -> bool {
        let (generation, link) = current();
        if self.generation == Some(generation) {
            return false;
        }
        self.generation = Some(generation);
        self.obj = None;
        let mut all = Pack::new();
        for (_, p) in &self.kept {
            all.append(p);
        }
        let made = link.make(self.kind).and_then(|mut o| {
            o.call("set", all.bytes())?;
            Ok(o)
        });
        match made {
            Ok(o) => self.obj = Some(o),
            Err(e) => failed(generation, &e),
        }
        true
    }

    fn try_call(
        &mut self,
        verb: &str,
        input: &[u8],
        read: &mut dyn FnMut(&str, Val),
    ) -> Result<(), String> {
        let o = self.obj.as_mut().ok_or("the engine has no such part")?;
        pack::read(o.call(verb, input)?, read)
    }

    /// Calls `verb` with what was told since the last call, and gives `read` each value of its
    /// output. Whether the object is a new one, the engine having changed. A call an engine file
    /// fails is made again in the built-in engine.
    fn ask(&mut self, verb: &str, mut read: impl FnMut(&str, Val)) -> bool {
        let told = std::mem::take(&mut self.told);
        let mut new = self.follow();
        while let Err(e) = self.try_call(verb, told.bytes(), &mut read) {
            failed(self.generation.unwrap_or(0), &e);
            if !self.follow() {
                break;
            }
            new = true;
        }
        self.told = told;
        self.told.clear();
        new
    }

    /// The engine's generation it was last made in.
    fn generation(&self) -> u32 {
        self.generation.unwrap_or(0)
    }

    /// Whether the engine in use isn't the one it was made in.
    fn stale(&self) -> bool {
        self.generation != Some(GENERATION.load(Ordering::SeqCst))
    }
}

static CURRENT: Mutex<Option<Link>> = Mutex::new(None);
static GENERATION: AtomicU32 = AtomicU32::new(0);
static STATUS: Mutex<String> = Mutex::new(String::new());

/// Makes `link` the engine everything follows from its next step (None: the built-in one), which
/// starts the liquid again from calm; staying on the built-in engine changes nothing. `why` is said
/// in [`status`].
pub fn install(link: Option<Link>, why: &str) {
    // Tell the file where the app's tune file is, so live tuning keeps working in it.
    if let (Some(l), Some(path)) = (&link, crate::tune::watched()) {
        if let Ok(mut t) = l.make("tools") {
            let mut p = Pack::new();
            p.text("", "path", &path.to_string_lossy());
            let _ = t.call("tune.watch", p.bytes());
        }
    }
    if let Ok(mut c) = CURRENT.lock() {
        swap(&mut c, link, why);
    }
}

fn swap(now: &mut Option<Link>, link: Option<Link>, why: &str) {
    // Staying on the built-in engine changes nothing (only the reason said).
    let changed = now.is_some() || link.is_some();
    *now = link;
    if changed {
        GENERATION.fetch_add(1, Ordering::SeqCst);
    }
    if let Ok(mut s) = STATUS.lock() {
        *s = why.to_string();
    }
}

/// The engine in use, and its generation (another after each swap).
pub fn current() -> (u32, Link) {
    match CURRENT.lock() {
        Ok(c) => (
            GENERATION.load(Ordering::SeqCst),
            c.clone().unwrap_or_else(Link::built_in),
        ),
        Err(_) => (GENERATION.load(Ordering::SeqCst), Link::built_in()),
    }
}

/// Whether an engine file is in use, rather than the built-in engine.
pub fn in_file() -> bool {
    CURRENT.lock().is_ok_and(|c| c.is_some())
}

/// Which engine runs, in a line for the debug box.
pub fn status() -> String {
    let link = CURRENT.lock().ok().and_then(|c| c.clone());
    let why = STATUS.lock().map(|s| s.clone()).unwrap_or_default();
    match link {
        Some(l) => format!("engine file {}", l.name),
        None if why.is_empty() => format!("built-in engine {VERSION}"),
        None => format!("built-in engine {VERSION} ({why})"),
    }
}

/// A call into the engine of `generation` failed: back to the built-in engine for good (until a
/// new file comes), unless another was installed since.
pub(crate) fn failed(generation: u32, e: &str) {
    let Ok(mut c) = CURRENT.lock() else { return };
    if generation == GENERATION.load(Ordering::SeqCst) {
        let which = if c.is_some() { "file" } else { "built in" };
        swap(&mut c, None, &format!("the engine {which} failed: {e}"));
    }
}
