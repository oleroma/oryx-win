//! "Update engine" on the Windows side: gets the engine modules' CI published, checks it
//! (`crate::engine_update`) and puts it next to Oryx as `engine.dll`, where `engine_file` finds it
//! and swaps it in while Oryx runs. `engine.txt` beside it keeps what was downloaded.

use super::engine_file;
use super::http::{self, SLOW};
use crate::engine_update::{KEY, Manifest, Running};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const HOST: &str = "github.com";
/// modules' release that always holds the newest engines.
const RELEASE: &str = "/oleroma/modules/releases/download/engine-live/";
const MANIFEST: &str = "engine-windows.txt";
const MOST_MANIFEST_BYTES: usize = 64 << 10;
/// How long the swap may take: Oryx looks at the file twice a second.
const SWAP_WAIT: Duration = Duration::from_secs(10);

/// What the Settings page shows.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Not asked since Oryx started.
    Idle,
    /// What's being done.
    Busy(String),
    /// How it ended.
    Done(String),
    /// Why it didn't work.
    Failed(String),
}

static STATE: Mutex<State> = Mutex::new(State::Idle);
static VERSION: AtomicU64 = AtomicU64::new(0);

pub fn state() -> State {
    STATE.lock().unwrap().clone()
}

/// Goes up with each change of [`state`].
pub fn version() -> u64 {
    VERSION.load(Ordering::SeqCst)
}

fn say(state: State) {
    let mut now = STATE.lock().unwrap();
    if *now != state {
        *now = state;
        VERSION.fetch_add(1, Ordering::SeqCst);
    }
}

/// Gets the newest engine in the background, unless that's going on already.
pub fn start() {
    let looking = State::Busy("Looking for a newer engine…".into());
    {
        let mut now = STATE.lock().unwrap();
        if matches!(*now, State::Busy(_)) {
            return;
        }
        *now = looking;
    }
    VERSION.fetch_add(1, Ordering::SeqCst);
    std::thread::spawn(|| {
        let ended = update();
        match &ended {
            Ok(words) => log::info!("engine update: {words}"),
            Err(why) => log::warn!("engine update: {why}"),
        }
        say(ended.map_or_else(State::Failed, State::Done));
    });
}

fn update() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let file = exe.with_file_name(engine_file::NAME);
    let text = http::get(&http::site(HOST), &format!("{RELEASE}{MANIFEST}"), SLOW, MOST_MANIFEST_BYTES)?;
    let text = String::from_utf8(text).map_err(|_| "its description can't be read")?;
    let manifest = Manifest::read(&text, KEY)?;
    if !manifest.replaces(running(&file)) {
        return Ok("Oryx has the newest engine.".into());
    }
    let library = download(&manifest)?;
    if !manifest.names(&library) {
        return Err("the download isn't whole, try again".into());
    }
    let before = engine::link::current().0;
    put(&file, &library, &text).map_err(|e| format!("it couldn't be saved: {e}"))?;
    swapped(before, &manifest.version)
}

/// The engine that runs now, `file` being the one next to Oryx.
fn running(file: &Path) -> Running<'static> {
    if !engine::link::in_file() {
        return Running::BuiltIn(engine::link::VERSION);
    }
    match downloaded(file) {
        Some(manifest) => Running::Downloaded(manifest.build),
        None => Running::ByHand,
    }
}

/// What the engine next to Oryx was published as, unless it was put there by hand.
fn downloaded(file: &Path) -> Option<Manifest> {
    let manifest = Manifest::read(&std::fs::read_to_string(note(file)).ok()?, KEY).ok()?;
    manifest.names(&std::fs::read(file).ok()?).then_some(manifest)
}

fn note(file: &Path) -> PathBuf {
    file.with_extension("txt")
}

fn download(manifest: &Manifest) -> Result<Vec<u8>, String> {
    let mut library = Vec::new();
    let path = format!("{RELEASE}{}", manifest.file);
    let status = http::request(&http::site(HOST), "GET", &path, None, SLOW, |bytes| {
        library.extend_from_slice(bytes);
        let percent = library.len() as u64 * 100 / manifest.size.max(1);
        say(State::Busy(format!("Downloading engine {}: {}%", manifest.version, percent.min(100))));
        library.len() as u64 <= manifest.size
    })?;
    match status {
        200 => Ok(library),
        // A newer one is being put in its place.
        404 => Err("a new one is being published, try again in a minute".into()),
        other => Err(format!("the download answered {other}")),
    }
}

/// Puts `library` at `file`, whole at once, and what it was published as (`text`) beside it.
fn put(file: &Path, library: &[u8], text: &str) -> std::io::Result<()> {
    let part = file.with_extension("part");
    std::fs::write(&part, library)?;
    std::fs::write(note(file), text)?;
    std::fs::rename(&part, file)
}

/// Waits until Oryx has gone over from the engine of generation `before`, and says how that went.
fn swapped(before: u32, version: &str) -> Result<String, String> {
    say(State::Busy(format!("Going over to engine {version}…")));
    let asked = Instant::now();
    while engine::link::current().0 == before && asked.elapsed() < SWAP_WAIT {
        std::thread::sleep(Duration::from_millis(100));
    }
    if engine::link::current().0 != before && engine::link::in_file() {
        Ok(format!("Updated to engine {version}."))
    } else {
        Err(format!("Oryx runs its {}", engine::link::status()))
    }
}
