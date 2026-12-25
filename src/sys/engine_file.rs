//! The engine as a file of its own next to Oryx: `engine.dll`, which modules' `engine/dev.sh
//! oryx-win` builds and puts there, or "Update engine" downloads (`sys::engine_update`), so an engine change needs no Oryx build. Oryx looks at the file
//! about twice a second and swaps to a new one while it runs: the liquid starts again from calm in
//! it, and the goo's look comes from it too (`engine::link`).
//!
//! Oryx runs its own built-in engine whenever there is no file, the file is older than Oryx itself
//! (a newer Oryx build always wins), speaks another `engine::pack::API`, or fails a call; also when
//! Oryx ended right after taking that file twice in a row, so an engine that crashes Oryx can't keep
//! it from starting. The debug line says which engine runs, and why.
//!
//! A file is loaded from a copy in the temp folder, so the file itself is never locked and can be
//! replaced; a loaded copy is never unloaded (nothing can still be running in it).

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::engine_update::{tries, tries_text};

pub const NAME: &str = "engine.dll";
const LOOK_EVERY: Duration = Duration::from_millis(500);
/// An engine file Oryx ran this long with doesn't crash it.
const PROVEN_AFTER: Duration = Duration::from_secs(20);
/// How often Oryx may end sooner than that before it leaves the file alone.
const MOST_TRIES: u32 = 2;

/// Takes the `engine.dll` next to the running exe, if there is one, and from then on looks at it on
/// a thread of its own, saying each time that the engine `changed`. Call it after live tuning
/// starts, so a loaded file is told where tune.json is.
pub fn start(changed: impl Fn() + Send + 'static) {
    let Ok(exe) = std::env::current_exe() else { return };
    let Some(file) = exe.parent().map(|d| d.join(NAME)) else { return };
    let built = modified(&exe);
    clean_copies();
    let mut seen = modified(&file);
    take(&file, seen, built);
    let mut proving = Some(Instant::now());
    let looking = std::thread::Builder::new().name("engine-file".into()).spawn(move || {
        loop {
            std::thread::sleep(LOOK_EVERY);
            if proving.is_some_and(|since| since.elapsed() >= PROVEN_AFTER) {
                proving = None;
                if engine::link::in_file() {
                    let _ = std::fs::remove_file(tries_file(&file));
                }
            }
            let now = modified(&file);
            if seen != now {
                seen = now;
                proving = Some(Instant::now());
                take(&file, now, built);
                changed();
            }
        }
    });
    if let Err(e) = looking {
        log::warn!("engine: engine.dll isn't looked at again: {e}");
    }
}

fn modified(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Acts on the file as it is now (`at`: its time, None when there's none).
fn take(file: &Path, at: Option<SystemTime>, built: Option<SystemTime>) {
    match at {
        None => engine::link::install(None, ""),
        Some(t) if built.is_some_and(|b| t <= b) => {
            engine::link::install(None, "engine.dll is older than Oryx");
        }
        Some(t) => match load(file, t) {
            Ok(link) => {
                log::info!("engine: running {}", link.name);
                engine::link::install(Some(link), "");
            }
            Err(e) => {
                log::warn!("engine: engine.dll not used: {e}");
                engine::link::install(None, &format!("engine.dll not used: {e}"));
            }
        },
    }
}

fn tries_file(file: &Path) -> PathBuf {
    file.with_extension("tries")
}

/// Counts this try of the file of time `stamp`; Err when it has had its last.
fn count_try(file: &Path, stamp: u128) -> Result<(), String> {
    let kept = tries_file(file);
    let so_far = tries(&std::fs::read_to_string(&kept).unwrap_or_default(), stamp);
    if so_far >= MOST_TRIES {
        return Err(format!("Oryx ended right after taking it, {so_far} times"));
    }
    std::fs::write(&kept, tries_text(stamp, so_far + 1)).map_err(|e| format!("can't write {}: {e}", kept.display()))
}

fn copies() -> PathBuf {
    std::env::temp_dir().join("oryx-engine")
}

/// Loads a copy of the file and takes its table.
fn load(file: &Path, at: SystemTime) -> Result<engine::link::Link, String> {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    let stamp = at.duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    count_try(file, stamp)?;
    let dir = copies();
    std::fs::create_dir_all(&dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
    let copy = dir.join(format!("engine-{stamp}.dll"));
    if !copy.exists() {
        let part = dir.join(format!("engine-{stamp}.part"));
        std::fs::copy(file, &part).map_err(|e| format!("can't copy it: {e}"))?;
        std::fs::rename(&part, &copy).map_err(|e| format!("can't copy it: {e}"))?;
    }
    let wide: Vec<u16> = copy.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    type Table = unsafe extern "C" fn() -> *const engine::link::Api;
    // SAFETY: the path lives through the call. The table comes from a library that is never
    // unloaded, as Link::new asks; its format is checked there before any other call.
    unsafe {
        let module = LoadLibraryW(windows::core::PCWSTR(wide.as_ptr())).map_err(|e| format!("can't load it: {e}"))?;
        let raw = GetProcAddress(module, windows::core::s!("engine_api")).ok_or("it has no engine_api")?;
        let table: Table = std::mem::transmute(raw);
        engine::link::Link::new(table(), NAME)
    }
}

/// Removes the copies earlier runs left (one still loaded by a running Oryx stays: it's locked).
fn clean_copies() {
    let Ok(dir) = std::fs::read_dir(copies()) else { return };
    for e in dir.flatten() {
        let _ = std::fs::remove_file(e.path());
    }
}
