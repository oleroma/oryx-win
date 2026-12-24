//! The local model: finds or starts llama-server, keeps llama.cpp itself up to date, downloads
//! models through the server, and streams answers. See `crate::ai` for the wire format.
//!
//! Oryx starts llama-server in router mode (no model named): it serves every model in the
//! models folder at one address, loads the one a request names, and can download more. The
//! server keeps running after Oryx quits, so Zed and other apps can use it too.

use super::http::{self, QUICK, SLOW};
use super::paths;
use crate::ai::{self, Endpoint, Model, Piece, Status};
use crate::config::{AiGpus, AsYouType, Config};
use crate::deck::AskSources;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What the AI settings need from the config, taken on the UI thread for the work threads.
#[derive(Clone, Debug)]
pub struct Setup {
    pub server: String,
    pub model: Option<String>,
    pub models_dir: PathBuf,
    pub run_server: bool,
    pub instruction: String,
    /// Offline sources searched before the model answers, in priority order.
    pub sources: Vec<crate::kiwix::Source>,
    /// Whether the model answers from its own knowledge when the sources don't have it.
    pub from_memory: bool,
    /// How the server Oryx starts keeps its models.
    pub keep: Keep,
}

/// How llama-server keeps models: how many at once, how much graphics memory stays free, when
/// an unused one sleeps, and where each one runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Keep {
    pub models_max: u64,
    pub memory_margin: u64,
    pub sleep_minutes: u64,
    pub places: Vec<(String, ai::Place)>,
    /// Where every model runs, over each one's place: see `Config::ai_gpus`.
    pub gpus: AiGpus,
    /// How much another app must load the graphics card for it to count as busy, in percent;
    /// 0 never. While busy, answers come from a model's twin on the integrated graphics.
    pub busy_load: u64,
    /// Where the models' files are, for the twins.
    pub models_dir: PathBuf,
    /// Search by meaning, when any of it is on, which keeps its embedding model too.
    pub meaning: Option<Meaning>,
}

/// Search by meaning: its model, where it runs, and what it's used for.
#[derive(Clone, Debug, PartialEq)]
pub struct Meaning {
    pub model: String,
    pub place: ai::Place,
    /// Picks the passages from the offline sources.
    pub sources: bool,
    /// Finds apps and Settings pages.
    pub apps: bool,
}

impl Keep {
    fn from(config: &Config) -> Keep {
        Keep {
            models_max: config.ai_models_max(),
            memory_margin: config.ai_memory_margin(),
            sleep_minutes: config.ai_sleep_minutes(),
            places: config.ai_places(),
            gpus: config.ai_gpus(),
            busy_load: config.ai_busy_load(),
            models_dir: config.ai_models_dir().map(PathBuf::from).unwrap_or_else(paths::default_models_dir),
            meaning: (config.meaning_sources() || config.meaning_apps()).then(|| Meaning {
                model: config.meaning_model(),
                place: config.meaning_place(),
                sources: config.meaning_sources(),
                apps: config.meaning_apps(),
            }),
        }
    }

    /// What llama-server is started with besides the address and the presets.
    fn args(&self) -> Vec<String> {
        let mut args: Vec<String> = [
            "--models-max",
            // The embedding model for search by meaning is small and doesn't count.
            &(self.models_max + u64::from(self.meaning.is_some())).to_string(),
            "--models-memory-margin",
            &self.memory_margin.to_string(),
            "--cache-type-k",
            "q8_0",
            "--no-mmproj",
        ]
        .map(String::from)
        .into();
        if self.sleep_minutes > 0 {
            args.extend(["--sleep-idle-seconds".to_string(), (self.sleep_minutes * 60).to_string()]);
        }
        args
    }

    /// The presets for llama-server: for the models it has (a preset for one it doesn't have
    /// would stop it starting), with the devices this llama.cpp finds.
    fn presets(&self, exe: &Path) -> String {
        let source = |m: String| {
            let source = twin_source(&self.models_dir, &m);
            (m, source)
        };
        let twins: Vec<(String, String)> = self.with_twins().into_iter().map(source).collect();
        self.presets_with(exe, &twins)
    }

    /// The models that get a twin on the integrated graphics, to answer while a game has the card:
    /// each that runs on the card with a fallback.
    fn with_twins(&self) -> Vec<String> {
        known_models()
            .into_iter()
            .filter(|m| self.busy_load > 0 && !crate::meaning::is_embedder(m))
            .filter(|m| self.place(m) == ai::Place::Card)
            .collect()
    }

    /// The presets with these `twins`.
    fn presets_with(&self, exe: &Path, twins: &[(String, String)]) -> String {
        let known = known_models();
        let places: Vec<(String, ai::Place)> = self
            .places
            .iter()
            .filter(|(m, _)| known.contains(m))
            .map(|(m, p)| (m.clone(), p.with_mode(self.gpus)))
            .collect();
        let embedder = self
            .meaning
            .as_ref()
            .filter(|m| known.contains(&m.model))
            .map(|m| (m.model.as_str(), m.place.with_mode(self.gpus)));
        ai::presets(&ai::for_mode(&devices(exe), self.gpus), &places, embedder, twins)
    }

    /// Where a model is placed, with the setting for every model.
    fn place(&self, model: &str) -> ai::Place {
        let place = self.places.iter().find(|(m, _)| m == model).map(|(_, p)| *p).unwrap_or_default();
        place.with_mode(self.gpus)
    }

    /// Where a model runs now, with the devices there are and the setting for every model;
    /// None when it's card-only and the card is off.
    pub fn runs_on(&self, model: &str, devices: &[ai::Device]) -> Option<ai::Place> {
        ai::runs_on(self.place(model), &ai::for_mode(devices, self.gpus))
    }

    /// What tells one way of starting the server from another, to notice a change. The twins are
    /// left out: each model that arrives brings one, and starting the server again for it would
    /// cut off whatever it does for others; they wait until it holds no model (`lacks_twins`).
    fn summary(&self, exe: &Path) -> String {
        let twins = if self.busy_load > 0 { "with twins" } else { "no twins" };
        let origins = format!("{ORIGINS_SETTING}={OWN_PAGES_ONLY}");
        format!("{}\n{origins}\n{twins}\n{}", self.args().join(" "), self.presets_with(exe, &[]))
    }
}

impl Setup {
    pub fn from(config: &Config) -> Setup {
        let setup = Setup::read(config);
        // Kept for the watcher, which has no settings of its own.
        *LATEST.lock().unwrap() = Some(setup.clone());
        setup
    }

    fn read(config: &Config) -> Setup {
        Setup {
            server: config.ai_server(),
            model: config.ai_model(),
            models_dir: config.ai_models_dir().map(PathBuf::from).unwrap_or_else(paths::default_models_dir),
            run_server: config.ai_run_server(),
            instruction: config.ai_instruction(),
            sources: if config.ai_use_sources() { config.sources() } else { Vec::new() },
            from_memory: config.ai_from_memory(),
            keep: Keep::from(config),
        }
    }

    /// For an Ask item, or the default answers when there's none: the item's own model and its
    /// way with the sources.
    pub fn for_item(config: &Config, item: Option<&crate::deck::DeckItem>) -> Setup {
        let mut setup = Setup::from(config);
        let Some(item) = item else { return setup };
        if let Some(model) = item.model() {
            setup.model = Some(model.to_string());
        }
        match item.sources() {
            AskSources::Off => {
                setup.sources.clear();
                setup.from_memory = true;
            }
            AskSources::On => {
                setup.sources = config.sources();
                setup.from_memory = true;
            }
            AskSources::Only => {
                setup.sources = config.sources();
                setup.from_memory = false;
            }
            AskSources::Settings => {}
        }
        setup
    }

    /// For the answers as you type: straight from the model, or in "cited" mode only from
    /// what the sources that are on say.
    pub fn quick(config: &Config) -> Setup {
        let mut setup = Setup::from(config);
        if let Some(model) = config.ai_quick_model() {
            setup.model = Some(model);
        }
        if config.ai_as_you_type() == AsYouType::Cited {
            setup.sources = config.sources();
            setup.from_memory = false;
        } else {
            setup.sources.clear();
            setup.from_memory = true;
        }
        setup
    }

    fn endpoint(&self) -> Result<Endpoint, String> {
        Endpoint::parse(&self.server).ok_or_else(|| format!("\"{}\" isn't a server address", self.server))
    }
}

/// What the settings page shows. Changed by the work threads; `version` counts changes.
#[derive(Clone, Debug, Default)]
pub struct Info {
    /// None until the first look.
    pub running: Option<bool>,
    pub models: Vec<Model>,
    /// The llama.cpp release Oryx has, like "b11669".
    pub llama: Option<String>,
    /// What's going on now, like "Downloading llama.cpp: 40 MB".
    pub busy: Option<String>,
    /// The last thing that went wrong.
    pub problem: Option<String>,
    /// What llama.cpp can run models on, once looked at.
    pub devices: Vec<ai::Device>,
    /// Whether Oryx's llama.cpp can use the integrated graphics (has its Vulkan part).
    pub vulkan: bool,
}

static INFO: Mutex<Option<Info>> = Mutex::new(None);
/// The setup as the settings last said.
static LATEST: Mutex<Option<Setup>> = Mutex::new(None);
static VERSION: AtomicU64 = AtomicU64::new(0);
static LOOKING: AtomicBool = AtomicBool::new(false);
static INSTALLING: AtomicBool = AtomicBool::new(false);
/// The llama-server this Oryx started, if any.
static SERVER: Mutex<Option<Child>> = Mutex::new(None);
/// Held while a server is being started, so two questions don't start two.
static STARTING: Mutex<()> = Mutex::new(());
/// Set by "Stop AI server": nothing starts the server again on its own (loading ahead, answers
/// as you type, search by meaning) until a question or "Start now" asks for it.
static STOPPED: AtomicBool = AtomicBool::new(false);

/// Whether the AI server was stopped and nothing has asked for it since.
pub fn stopped() -> bool {
    STOPPED.load(Ordering::SeqCst)
}

pub fn info() -> Info {
    let mut info = INFO.lock().unwrap();
    info.get_or_insert_with(|| Info { llama: installed_llama().map(|(tag, _)| tag), ..Default::default() }).clone()
}

pub fn version() -> u64 {
    VERSION.load(Ordering::SeqCst)
}

fn change(f: impl FnOnce(&mut Info)) {
    let mut info = INFO.lock().unwrap();
    let info = info.get_or_insert_with(Info::default);
    f(info);
    VERSION.fetch_add(1, Ordering::SeqCst);
}

fn set_busy(busy: Option<String>) {
    change(|info| info.busy = busy);
}

/// Looks at the server and its models again, in the background. Never starts it.
pub fn look(setup: Setup) {
    if LOOKING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let mut found = setup.endpoint().and_then(|endpoint| models(&endpoint));
        // File sizes, for how much memory each model needs.
        for model in found.iter_mut().flatten() {
            model.bytes = model.path.as_ref().and_then(|path| std::fs::metadata(path).ok()).map(|m| m.len());
        }
        let llama = installed_llama().map(|(tag, _)| tag);
        let devices = llama_server_exe().map(|exe| devices(&exe)).unwrap_or_default();
        let vulkan = has_vulkan();
        change(|info| {
            info.llama = llama;
            info.devices = devices;
            info.vulkan = vulkan;
            match found {
                Ok(models) => {
                    info.running = Some(true);
                    info.models = models;
                }
                Err(_) => {
                    info.running = Some(false);
                    info.models.clear();
                }
            }
        });
        LOOKING.store(false, Ordering::SeqCst);
    });
}

/// The models the server has, without the twins on the integrated graphics Oryx adds.
fn models(endpoint: &Endpoint) -> Result<Vec<Model>, String> {
    all_models(endpoint).map(|list| list.into_iter().filter(|m| !ai::is_twin(&m.id)).collect())
}

/// A model's twin on the integrated graphics, when it has one: placed on the card with a
/// fallback, and the server lists the twin.
fn twin_of<'a>(setup: &Setup, model: &Model, list: &'a [Model]) -> Option<&'a Model> {
    if setup.keep.busy_load == 0 || setup.keep.place(&model.id) != ai::Place::Card {
        return None;
    }
    let twin = ai::twin_name(&model.id);
    list.iter().find(|m| m.id == twin && m.status.usable())
}

/// What a twin's preset says for its file: the file in the models folder (a Hugging Face
/// cache), else the name to get it by.
fn twin_source(models_dir: &Path, model: &str) -> String {
    let file = ai::cache_place(model).and_then(|(folder, quant)| {
        let snapshots = std::fs::read_dir(models_dir.join(folder).join("snapshots")).ok()?;
        let mut files: Vec<PathBuf> = snapshots
            .flatten()
            .filter_map(|snapshot| std::fs::read_dir(snapshot.path()).ok())
            .flat_map(|files| files.flatten().map(|f| f.path()))
            .filter(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
                name.ends_with(".gguf") && name.contains(&quant) && !name.starts_with("mmproj")
            })
            .collect();
        // A model in parts is named by its first part.
        files.sort();
        files.into_iter().next()
    });
    match file {
        Some(file) => format!("model = {}", file.display()),
        None => format!("hf-repo = {model}"),
    }
}

/// The models the server has: the router's list with their status, else the OpenAI-style one.
fn all_models(endpoint: &Endpoint) -> Result<Vec<Model>, String> {
    let read = |path: &str| {
        let body = http::get(endpoint, &endpoint.path(path), QUICK, 8 << 20)?;
        ai::parse_models(&body).ok_or_else(|| "the server's model list doesn't read".to_string())
    };
    let list = read("/models").or_else(|_| read("/v1/models"));
    if let Ok(list) = &list
        && endpoint.is_local()
    {
        remember_models(list);
    }
    list
}

/// The server's address once it answers, starting llama-server first when it's local, not
/// running, and Oryx may start it.
pub fn ensure_server(setup: &Setup) -> Result<Endpoint, String> {
    STOPPED.store(false, Ordering::SeqCst);
    let endpoint = setup.endpoint()?;
    if let Ok(list) = models(&endpoint) {
        // Started by an earlier Oryx with other options: start it again with these. A server
        // that isn't Oryx's own stays as it is.
        if !(needs_restart(setup, &list) && stop_old_servers() > 0) {
            return Ok(endpoint);
        }
        log::info!("ai: restarted llama-server for new options");
        std::thread::sleep(Duration::from_millis(500));
    }
    if !endpoint.is_local() {
        return Err(format!("{} doesn't answer", setup.server));
    }
    if !setup.run_server {
        return Err(format!("Nothing answers at {}; start your model server", setup.server));
    }
    let _starting = STARTING.lock().unwrap();
    if models(&endpoint).is_ok() {
        return Ok(endpoint);
    }
    let exe = llama_server_exe().ok_or("Get llama.cpp in Settings → AI first")?;
    start_server(&exe, &endpoint, setup, false)?;
    let mut bare = false;
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(400));
        if models(&endpoint).is_ok() {
            log::info!("ai: llama-server is up");
            change(|info| info.running = Some(true));
            return Ok(endpoint);
        }
        let stopped = SERVER.lock().unwrap().as_mut().and_then(|child| child.try_wait().ok().flatten());
        if let Some(code) = stopped {
            if bare {
                return Err(format!("llama-server stopped ({code}); see llama-server.log in the logs folder"));
            }
            // Maybe a preset it didn't take: once more with none.
            log::warn!("ai: llama-server stopped ({code}) with the presets; starting it without them");
            bare = true;
            start_server(&exe, &endpoint, setup, true)?;
        }
    }
    Err("llama-server didn't start in a minute; see llama-server.log in the logs folder".into())
}

// What Oryx starts llama-server with (see `Keep::args`): the K cache in 8 bits halves its
// memory. Loading a model unloads the least used one when less than the margin of a GPU would
// stay free, so the desktop always has room, and an unused model is put to sleep, giving its
// memory back to games. Oryx asks in text only, so the image and audio part isn't loaded.

/// llama-server's setting for which web pages may use it, and its value for only its own. Any
/// website open in a browser could ask it otherwise. Zed and other apps aren't web pages, so
/// they're not affected. Set as an environment variable, which a llama.cpp from before the
/// setting passes over; as an argument it would stop that one starting.
const ORIGINS_SETTING: &str = "LLAMA_ARG_CORS_ORIGINS";
const OWN_PAGES_ONLY: &str = "localhost";

/// Where the options of the server Oryx started last are kept, to notice when they change.
fn options_file() -> std::path::PathBuf {
    paths::llama_dir().join("server-options.txt")
}

/// Where the models with a twin at the server's last start are kept.
fn twins_file() -> std::path::PathBuf {
    paths::llama_dir().join("server-twins.txt")
}

/// Whether a model that should have a twin came after the server started, and starting it again
/// for that disturbs nobody: it holds no model now.
fn lacks_twins(setup: &Setup, list: &[Model]) -> bool {
    let held = |m: &Model| matches!(m.status, Status::Loaded | Status::Loading | Status::Sleeping);
    if list.iter().any(held) {
        return false;
    }
    let had = std::fs::read_to_string(twins_file()).unwrap_or_default();
    setup.keep.with_twins().iter().any(|m| !had.lines().any(|line| line == m))
}

fn started_with_old_options(setup: &Setup) -> bool {
    let Some(exe) = llama_server_exe() else { return false };
    std::fs::read_to_string(options_file()).ok().as_deref() != Some(&setup.keep.summary(&exe))
}

/// The models the server listed last, kept for the next start's presets.
fn known_models() -> Vec<String> {
    std::fs::read_to_string(paths::llama_dir().join("known-models.txt"))
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

fn remember_models(list: &[Model]) {
    let text: Vec<&str> =
        list.iter().filter(|m| m.status.usable() && !ai::is_twin(&m.id)).map(|m| m.id.as_str()).collect();
    let text = text.join("\n");
    let file = paths::llama_dir().join("known-models.txt");
    if std::fs::read_to_string(&file).ok().as_deref() != Some(&text) {
        _ = std::fs::create_dir_all(paths::llama_dir());
        _ = std::fs::write(file, text);
    }
}

/// Whether the server Oryx started, with the models in `list`, runs with other options than the
/// settings now say, so the next question starts it again. Not in the middle of a download.
fn needs_restart(setup: &Setup, list: &[Model]) -> bool {
    setup.run_server
        && !downloading(list)
        && setup.endpoint().is_ok_and(|e| e.is_local())
        && (started_with_old_options(setup) || lacks_twins(setup, list))
}

/// Whether the server is getting a model, which stopping it would cut off.
fn downloading(list: &[Model]) -> bool {
    list.iter().any(|m| matches!(m.status, Status::Downloading { .. }))
}

/// Settings' "Start now": starts the server, and says in Settings when it couldn't.
pub fn start_now(setup: &Setup) {
    change(|info| info.problem = None);
    if let Err(err) = ensure_server(setup) {
        log::warn!("ai: {err}");
        change(|info| info.problem = Some(err));
    }
}

/// Where Oryx writes llama-server's model presets: which device each model runs on.
fn presets_file() -> PathBuf {
    paths::llama_dir().join("oryx-models.ini")
}

/// The devices llama.cpp finds, asked once per llama-server and again when Windows' graphics
/// adapters change, as when the graphics card is switched off for an iGPU-only mode or back on.
/// A changed device list changes the presets, so the next question restarts Oryx's server
/// with models placed on what's there now.
fn devices(exe: &Path) -> Vec<ai::Device> {
    /// The devices found last: for which llama-server, and with which graphics adapters.
    struct Found {
        exe: PathBuf,
        adapters: Vec<String>,
        devices: Vec<ai::Device>,
    }
    static FOUND: Mutex<Option<Found>> = Mutex::new(None);
    let adapters = adapters();
    let mut found = FOUND.lock().unwrap();
    if let Some(found) = found.as_ref()
        && found.exe == exe
        && found.adapters == adapters
    {
        return found.devices.clone();
    }
    if found.is_some() {
        log::info!("ai: graphics adapters now: {}", adapters.join(", "));
    }
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = Command::new(exe)
        .arg("--list-devices")
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output();
    let devices = match output {
        Ok(output) => {
            let text =
                format!("{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
            ai::parse_devices(&text)
        }
        Err(err) => {
            log::warn!("ai: couldn't list the devices: {err}");
            Vec::new()
        }
    };
    let names: Vec<String> = devices.iter().map(|d| format!("{} ({})", d.name, d.description)).collect();
    log::info!("ai: devices: {}", names.join(", "));
    *found = Some(Found { exe: exe.to_path_buf(), adapters, devices: devices.clone() });
    devices
}

/// The graphics adapters Windows has now, by name.
fn adapters() -> Vec<String> {
    let mut names: Vec<String> = super::gpu_load::adapters().into_iter().map(|a| a.name).collect();
    names.sort();
    names
}

/// Whether Oryx's llama.cpp has its Vulkan part, which runs models on integrated graphics.
fn has_vulkan() -> bool {
    llama_server_exe().is_some_and(|exe| exe.with_file_name("ggml-vulkan.dll").is_file())
}

fn start_server(exe: &Path, endpoint: &Endpoint, setup: &Setup, bare: bool) -> Result<(), String> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    _ = std::fs::create_dir_all(&setup.models_dir);
    _ = std::fs::create_dir_all(paths::log_dir());
    let log = std::fs::File::create(paths::log_dir().join("llama-server.log")).map_err(|e| e.to_string())?;
    let log_err = log.try_clone().map_err(|e| e.to_string())?;
    let host = if endpoint.host == "localhost" { "127.0.0.1" } else { endpoint.host.as_str() };
    log::info!("ai: starting {} on port {}, models in {}", exe.display(), endpoint.port, setup.models_dir.display());
    let presets = if bare { ai::presets(&[], &[], None, &[]) } else { setup.keep.presets(exe) };
    std::fs::write(presets_file(), &presets).map_err(|e| format!("couldn't write the model presets: {e}"))?;
    let child = Command::new(exe)
        .args(["--host", host, "--port", &endpoint.port.to_string()])
        .args(setup.keep.args())
        .arg("--models-preset")
        .arg(presets_file())
        // Downloads go to the models folder and the router serves what's there.
        .env("LLAMA_CACHE", &setup.models_dir)
        .env(ORIGINS_SETTING, OWN_PAGES_ONLY)
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(log_err)
        .spawn()
        .map_err(|e| format!("couldn't start llama-server: {e}"))?;
    *SERVER.lock().unwrap() = Some(child);
    _ = std::fs::write(options_file(), setup.keep.summary(exe));
    _ = std::fs::write(twins_file(), setup.keep.with_twins().join("\n"));
    Ok(())
}

/// Loads the model ahead of the first question, for "when the launcher opens" and "when Oryx
/// starts". Quietly does nothing when there's no server or model.
pub fn preload(setup: Setup) {
    static PRELOADING: AtomicBool = AtomicBool::new(false);
    if PRELOADING.swap(true, Ordering::SeqCst) {
        return;
    }
    if stopped() {
        // Loaded only when asked after the server was stopped.
        PRELOADING.store(false, Ordering::SeqCst);
        return;
    }
    std::thread::spawn(move || {
        let loaded = ensure_server(&setup).and_then(|endpoint| {
            let list = all_models(&endpoint)?;
            let model = ai::pick_model(&list, setup.model.as_deref()).ok_or("no model")?;
            // While a game has the card: the twin on the integrated graphics, or nothing.
            let model = if card_busy().is_some() || game_running() {
                twin_of(&setup, model, &list).ok_or("the graphics card is busy")?
            } else {
                model
            };
            if model.status == Status::Unloaded {
                let body = serde_json::json!({ "model": model.id }).to_string();
                http::post(&endpoint, &endpoint.path("/models/load"), &body, QUICK)?;
                log::info!("ai: loading {} ahead", model.id);
            } else if model.status == Status::Sleeping {
                // Any question wakes it: a one-word one, answered in one token.
                let body = serde_json::json!({
                    "model": model.id,
                    "messages": [{ "role": "user", "content": "hi" }],
                    "max_tokens": 1,
                    "chat_template_kwargs": { "enable_thinking": false },
                })
                .to_string();
                http::post(&endpoint, &endpoint.path("/v1/chat/completions"), &body, SLOW)?;
                log::info!("ai: woke {}", model.id);
            }
            Ok(())
        });
        if let Err(err) = loaded {
            log::info!("ai: nothing to load ahead: {err}");
        }
        PRELOADING.store(false, Ordering::SeqCst);
    });
}

/// Whether a full-screen game (or anything else full screen that wants quiet, such as a
/// presentation) is in front, as Windows tells apps so they keep notifications away.
pub fn game_running() -> bool {
    use windows::Win32::UI::Shell::{QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
    // SAFETY: a plain query with no arguments.
    let full_screen = unsafe { SHQueryUserNotificationState() }
        .is_ok_and(|state| state == QUNS_BUSY || state == QUNS_RUNNING_D3D_FULL_SCREEN);
    full_screen || borderless_in_front()
}

/// Whether the window in front covers its whole monitor, as a game in a borderless window does,
/// which Windows doesn't always count as full screen. The desktop, the taskbar and maximized
/// apps don't count.
fn borderless_in_front() -> bool {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow};
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowRect, WS_CAPTION,
    };
    // SAFETY: plain queries on the foreground window, with buffers that outlive the calls.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() {
            return false;
        }
        let mut buffer = [0u16; 64];
        let length = GetClassNameW(hwnd, &mut buffer).max(0) as usize;
        let class = String::from_utf16_lossy(&buffer[..length]);
        if ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"].contains(&class.as_str()) {
            return false;
        }
        // A maximized app keeps its title bar; a borderless game has none.
        if GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0 {
            return false;
        }
        let mut window = RECT::default();
        if GetWindowRect(hwnd, &mut window).is_err() {
            return false;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if monitor.is_invalid() || !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return false;
        }
        let screen = info.rcMonitor;
        window.left <= screen.left
            && window.top <= screen.top
            && window.right >= screen.right
            && window.bottom >= screen.bottom
    }
}

/// Watches for a full-screen game starting and unloads the server's models when one does, so the
/// game gets the GPU's memory. They load again on the next question. Also watches the graphics
/// adapters: when the card is switched off (eco mode) or on again, Oryx's llama-server is closed,
/// so it doesn't hold a card that's going away, and the next question starts it on what's there.
pub fn watch_games(setup: Setup) {
    use super::gpu_load;
    std::thread::spawn(move || {
        let mut playing = false;
        let mut had = adapters();
        let sampler = gpu_load::Sampler::new();
        if sampler.is_none() {
            log::warn!("ai: can't read the GPU load counters; only full-screen games are noticed");
        }
        let mut busy = ai::Busy::default();
        loop {
            std::thread::sleep(Duration::from_secs(5));
            // The settings as they are now.
            let setup = LATEST.lock().unwrap().clone().unwrap_or_else(|| setup.clone());
            let now = game_running();
            if now && !playing && !busy.on {
                log::info!("ai: a full-screen game is on: unloading the models on the graphics card");
                unload_card(&setup);
            }
            playing = now;
            let adapters = adapters();
            if adapters != had {
                log::info!("ai: graphics changed from {} to {}", had.join(", "), adapters.join(", "));
                had = adapters;
                restart_for_gpus(&setup);
            }
            // Another app loading the card, in a window or full screen: answers move to the
            // integrated graphics until it lets go.
            let list = gpu_load::adapters();
            let top = match (&sampler, gpu_load::card(&list)) {
                (Some(sampler), Some(card)) if setup.keep.busy_load > 0 && list.len() > 1 => {
                    gpu_load::top_app(&sampler.sample(), card)
                }
                _ => None,
            };
            let over = top.as_ref().is_some_and(|(_, load)| *load >= setup.keep.busy_load as f64);
            if busy.sample(over) {
                if busy.on {
                    let (name, load) = top.clone().unwrap_or_default();
                    log::info!("ai: the graphics card is busy with {name} ({load:.0}%): unloading its models");
                    gpu_load::set_busy(Some(name));
                    unload_card(&setup);
                } else {
                    log::info!("ai: the graphics card is free again");
                    gpu_load::set_busy(None);
                }
            } else if busy.on
                && over
                && let Some((name, _)) = top
            {
                gpu_load::set_busy(Some(name));
            }
        }
    });
}

/// The app keeping the graphics card busy, when answers should stay off the card.
pub fn card_busy() -> Option<String> {
    super::gpu_load::busy()
}

/// For a change of where models run: frees the graphics at once, in the background.
pub fn apply_places(setup: Setup) {
    std::thread::spawn(move || restart_for_gpus(&setup));
}

/// Closes Oryx's llama-server so the next question starts it with the graphics there are now
/// and the places the settings say. Unlike "Stop AI server", loading ahead may start it again.
/// While it downloads a model it only lets go of the graphics; it closes for a later question.
pub fn restart_for_gpus(setup: &Setup) {
    if setup.endpoint().and_then(|endpoint| models(&endpoint)).is_ok_and(|list| downloading(&list)) {
        log::info!("ai: llama-server is downloading a model, so it only unloads the others for now");
        unload_all(setup);
        return look(setup.clone());
    }
    let starting = STARTING.lock().unwrap();
    let stopped = stop_old_servers();
    drop(starting);
    if stopped > 0 {
        log::info!("ai: closed llama-server for the new graphics; it starts again with the next question");
        change(|info| {
            info.running = Some(false);
            info.models.clear();
        });
    }
    look(setup.clone());
}

/// Unloads every model the server holds, asleep or awake; how many went.
fn unload_all(setup: &Setup) -> usize {
    unload_where(setup, |_| true)
}

/// Unloads the models on the graphics card, leaving those on the integrated graphics and the
/// processor (the twins too) to go on answering.
fn unload_card(setup: &Setup) -> usize {
    let devices = llama_server_exe().map(|exe| devices(&exe)).unwrap_or_default();
    unload_where(setup, |id| {
        let place = if crate::meaning::is_embedder(id) {
            setup.keep.meaning.as_ref().map(|m| ai::runs_on(m.place.with_mode(setup.keep.gpus), &devices))
        } else {
            Some(setup.keep.runs_on(id, &devices))
        };
        !ai::is_twin(id) && place.flatten() == Some(ai::Place::Card)
    })
}

fn unload_where(setup: &Setup, which: impl Fn(&str) -> bool) -> usize {
    let Ok(endpoint) = setup.endpoint() else { return 0 };
    let Ok(list) = all_models(&endpoint) else { return 0 };
    let mut gone = 0;
    let held = |m: &&Model| matches!(m.status, Status::Loaded | Status::Loading | Status::Sleeping);
    for model in list.iter().filter(held).filter(|m| which(&m.id)) {
        let body = serde_json::json!({ "model": model.id }).to_string();
        match http::post(&endpoint, &endpoint.path("/models/unload"), &body, QUICK) {
            Ok(_) => {
                gone += 1;
                log::info!("ai: unloaded {}", model.id);
            }
            Err(err) => log::warn!("ai: couldn't unload {}: {err}", model.id),
        }
    }
    gone
}

/// The tray's "Unload AI models": frees their memory now, and says so. They load again with
/// the next question.
pub fn unload_now(setup: Setup) {
    std::thread::spawn(move || {
        let gone = unload_all(&setup);
        let text = match gone {
            0 => "No model was loaded.".to_string(),
            1 => "1 model unloaded; its memory is free. It loads again with the next question.".to_string(),
            n => format!("{n} models unloaded; their memory is free. They load again with the next question."),
        };
        super::shell::notify_titled("Oryx", &text, false);
        look(setup);
    });
}

/// The tray's and Settings' "Stop AI server": unloads the models and closes every llama-server
/// Oryx started (this Oryx or an earlier one), so nothing holds the graphics card or the
/// integrated graphics. Nothing starts it again until a question asks for it.
pub fn stop_now(setup: Setup, tell: bool) {
    std::thread::spawn(move || {
        STOPPED.store(true, Ordering::SeqCst);
        let starting = STARTING.lock().unwrap();
        let stopped = stop_old_servers();
        log::info!("ai: stopped {stopped} llama-server processes");
        // Still answering once the stopped ones are gone: not Oryx's own, such as Ollama or a
        // llama-server started by hand.
        let answers = || setup.endpoint().is_ok_and(|endpoint| models(&endpoint).is_ok());
        let deadline = Instant::now() + Duration::from_secs(3);
        while answers() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(200));
        }
        let other = answers();
        change(|info| {
            info.running = Some(other);
            if !other {
                info.models.clear();
            }
        });
        drop(starting);
        if tell {
            let text = match (stopped, other) {
                (_, true) => {
                    "Oryx stopped its llama-server, but another server still answers at the AI address; stop it in its own app."
                }
                (0, false) => "The AI server wasn't running.",
                _ => "AI server stopped; the GPUs are free. It starts again with the next question.",
            };
            super::shell::notify_titled("Oryx", text, false);
        }
        look(setup);
    });
}

/// Unloads one model, from its row in Settings.
pub fn unload_model(setup: Setup, id: String) {
    std::thread::spawn(move || {
        let result = setup.endpoint().and_then(|endpoint| {
            let body = serde_json::json!({ "model": id }).to_string();
            http::post(&endpoint, &endpoint.path("/models/unload"), &body, QUICK).map(|_| ())
        });
        match result {
            Ok(()) => log::info!("ai: unloaded {id}"),
            Err(err) => log::warn!("ai: couldn't unload {id}: {err}"),
        }
        look(setup);
    });
}

/// The model an Ask item uses in the popup: its own, else the popup's, else the answer
/// window's, else the one the server would take.
pub fn ask_model(item: &crate::deck::DeckItem, config: &Config) -> Option<String> {
    item.model()
        .map(String::from)
        .or_else(|| config.ai_quick_model())
        .or_else(|| config.ai_model())
        .or_else(|| ai::pick_model(&info().models, None).map(|m| m.id.clone()))
}

/// For an Ask item with the automatic icon: its model maker's website, for the icon, and the
/// model's version for the badge on it. "✨", what the first Ask items got as their icon,
/// counts as automatic too.
pub fn ask_badge(item: &crate::deck::DeckItem, config: &Config) -> Option<(&'static str, String)> {
    if item.kind() != Some(crate::deck::ItemKind::Ask) || !(item.icon.is_empty() || item.icon == "✨") {
        return None;
    }
    ai::model_badge(&ask_model(item, config)?)
}

/// What an Ask item's chip says: "Ask Alibaba Qwen 3.5", its name and the model it asks.
pub fn chip_label(item: &crate::deck::DeckItem, config: &Config) -> String {
    let title = (item.kind() == Some(crate::deck::ItemKind::Ask))
        .then(|| ask_model(item, config))
        .flatten()
        .and_then(|model| ai::model_title(&model, config.ai_show_version()));
    match title {
        Some(title) => format!("{} {title}", item.label),
        None => item.label.clone(),
    }
}

/// Something for the launcher to show while an answer comes.
#[derive(Clone, Debug)]
pub enum Event {
    /// Starting the server or loading the model, before the first word.
    Waiting(String),
    /// Which model answers.
    Model(String),
    /// The passages found in the sources, numbered as the answer cites them; sent before
    /// the answer, empty when nothing fit.
    Sources(Vec<crate::kiwix::Passage>),
    Piece(Piece),
}

/// Asks the model, streaming what it says to `send` until it's done or `stop` is set. Blocks.
pub fn ask(setup: &Setup, question: &str, extra: &str, stop: Arc<AtomicBool>, send: impl Fn(Event)) {
    let request = Request {
        question: question.to_string(),
        extra: extra.to_string(),
        earlier: Vec::new(),
        reading: super::kiwix::QUICK_READ,
        quick: false,
    };
    ask_with(setup, &request, stop, send)
}

/// A question with what goes with it: the item's own instruction, the conversation so far
/// and how much to read in the sources.
#[derive(Clone)]
pub struct Request {
    pub question: String,
    pub extra: String,
    pub earlier: Vec<crate::answers::Turn>,
    pub reading: super::kiwix::Reading,
    /// Answers straight away, without the model thinking first.
    pub quick: bool,
}

/// The server's address, starting it first (or again, for new options) when it's Oryx's own;
/// `starting` is told when that happens.
pub fn server(setup: &Setup, starting: impl FnOnce()) -> Result<Endpoint, String> {
    let endpoint = setup.endpoint()?;
    if models(&endpoint).is_ok_and(|list| !needs_restart(setup, &list)) {
        return Ok(endpoint);
    }
    starting();
    ensure_server(setup)
}

/// Whether the server has this model, ready or downloading done.
pub fn has_model(id: &str) -> bool {
    info().models.iter().any(|m| m.id == id && m.status.usable())
}

/// `ask` for a follow-up or a Deep answer.
pub fn ask_with(setup: &Setup, request: &Request, stop: Arc<AtomicBool>, send: impl Fn(Event)) {
    match try_ask(setup, request, &stop, &send) {
        Ok(()) => send(Event::Piece(Piece::Done)),
        Err(err) => {
            log::warn!("ai: {err}");
            send(Event::Piece(Piece::Error(err)));
        }
    }
}

/// How much of the server's answer is kept to read an error from.
const RAW_KEPT: usize = 64 * 1024;

fn try_ask(setup: &Setup, request: &Request, stop: &AtomicBool, send: &impl Fn(Event)) -> Result<(), String> {
    let endpoint = server(setup, || send(Event::Waiting("Starting the model server…".into())))?;
    let (model, shown) = answering_model(setup, &endpoint, send)?;
    let Some(messages) = messages_with_sources(setup, request, &model, &shown, send)? else { return Ok(()) };
    if stop.load(Ordering::SeqCst) {
        return Ok(());
    }
    let body =
        if request.quick { ai::quick_chat_body(&model.id, &messages) } else { ai::chat_body(&model.id, &messages) };
    stream_answer(&endpoint, &model.id, &body, stop, send)
}

/// Whether the model has to load before it answers.
fn needs_loading(model: &Model) -> bool {
    model.status != Status::Loaded && model.status != Status::Unknown
}

/// The model that answers: the one picked, or its twin on the integrated graphics while another
/// app has the card, and the picked one's short name. Says so when it has to load first.
fn answering_model(setup: &Setup, endpoint: &Endpoint, send: &impl Fn(Event)) -> Result<(Model, String), String> {
    let list = all_models(endpoint)?;
    let model =
        ai::pick_model(&list, setup.model.as_deref()).ok_or("No model yet: download one in Settings → AI")?.clone();
    let shown = short_name(&model.id);
    send(Event::Model(model.id.clone()));
    let on = llama_server_exe().filter(|_| endpoint.is_local()).map(|exe| {
        let devices = devices(&exe);
        let (card, _) = ai::pick_gpus(&devices);
        (setup.keep.runs_on(&model.id, &devices), card.is_none() && !devices.is_empty())
    });
    if let Some((None, _)) = on {
        return Err(format!(
            "{} runs on the graphics card only, and the card is off now. Let it use the integrated graphics in Settings → AI, or pick another model.",
            shown
        ));
    }
    let busy = card_busy().filter(|_| endpoint.is_local());
    let twin = busy.as_ref().and_then(|_| twin_of(setup, &model, &list)).cloned();
    let moved = twin.is_some();
    let model = twin.unwrap_or(model);
    if moved {
        log::info!("ai: the graphics card is busy: {} answers", model.id);
    }
    if needs_loading(&model) {
        let where_ = match (on, &busy) {
            (_, Some(app)) if moved => format!(" on the integrated graphics: the graphics card is busy with {app}"),
            (Some((Some(ai::Place::Chip), true)), _) => " on the integrated graphics: the graphics card is off".to_string(),
            _ => String::new(),
        };
        send(Event::Waiting(format!("Loading {shown}{where_}…")));
    }
    Ok((model, shown))
}

/// The messages to send, with passages from the sources when any are on. None when there's
/// nothing to ask: the answer was given already (no sources, or nothing in them).
fn messages_with_sources(
    setup: &Setup,
    request: &Request,
    model: &Model,
    shown: &str,
    send: &impl Fn(Event),
) -> Result<Option<Vec<ai::Message>>, String> {
    let question = request.question.as_str();
    let instruction = [setup.instruction.trim(), request.extra.trim()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    let without = || crate::answers::follow_up_messages(&instruction, &request.earlier, question, &[], true);
    let sources_on = !super::kiwix::usable(&setup.sources).is_empty();
    if !sources_on {
        if setup.from_memory {
            return Ok(Some(without()));
        }
        send(Event::Sources(Vec::new()));
        send(Event::Piece(Piece::Text(
            "This answers only from your sources, and none is on: add or turn one on in Settings → Sources.".into(),
        )));
        return Ok(None);
    }
    send(Event::Waiting("Searching your sources…".into()));
    let passages = match super::kiwix::find(question, &setup.sources, request.reading, super::meaning::for_sources(setup)) {
        Ok(passages) => passages,
        Err(err) => {
            log::warn!("kiwix: {err}");
            if !setup.from_memory {
                return Err(format!("Couldn't search the sources: {err}"));
            }
            Vec::new()
        }
    };
    send(Event::Sources(passages.clone()));
    if passages.is_empty() && !setup.from_memory {
        send(Event::Piece(Piece::Text("Nothing in your sources about this.".into())));
        return Ok(None);
    }
    if needs_loading(model) {
        send(Event::Waiting(format!("Loading {shown}…")));
    }
    if passages.is_empty() {
        return Ok(Some(without()));
    }
    Ok(Some(crate::answers::follow_up_messages(&instruction, &request.earlier, question, &passages, setup.from_memory)))
}

/// Sends the chat (`body`, for `model`) to the server and passes its answer on as it comes,
/// until it ends or `stop`.
fn stream_answer(
    endpoint: &Endpoint,
    model: &str,
    body: &str,
    stop: &AtomicBool,
    send: &impl Fn(Event),
) -> Result<(), String> {
    let started = Instant::now();
    let mut stream = ai::Stream::default();
    let mut raw = Vec::new();
    let mut ended = false;
    let mut failed = None;
    let status = http::request(endpoint, "POST", &endpoint.path("/v1/chat/completions"), Some(body), SLOW, |bytes| {
        if raw.len() < RAW_KEPT {
            raw.extend_from_slice(bytes);
        }
        for piece in stream.feed(bytes) {
            match piece {
                Piece::Done => ended = true,
                Piece::Error(err) => failed = Some(err),
                piece => send(Event::Piece(piece)),
            }
        }
        !ended && failed.is_none() && !stop.load(Ordering::SeqCst)
    })?;
    if status != 200 {
        return Err(ai::error_message(&raw).unwrap_or_else(|| format!("the server answered {status}")));
    }
    if let Some(err) = failed {
        return Err(err);
    }
    if !ended && !stream.finished && !stop.load(Ordering::SeqCst) {
        return Err("The answer broke off: the model server stopped".into());
    }
    log::info!("ai: {model} answered in {:.1}s", started.elapsed().as_secs_f32());
    Ok(())
}

/// "Qwen3-4B-Instruct-2507-GGUF" for "unsloth/Qwen3-4B-Instruct-2507-GGUF:Q4_K_M".
pub fn short_name(id: &str) -> String {
    let name = id.rsplit(['/', '\\']).next().unwrap_or(id);
    let name = name.split(':').next().unwrap_or(name);
    name.trim_end_matches(".gguf").to_string()
}

/// Asks the server to download a model into the models folder; it shows in the list with its
/// progress. Starts the server when needed.
pub fn download_model(setup: Setup, name: String) {
    std::thread::spawn(move || {
        set_busy(Some(format!("Asking the server for {}…", short_name(&name))));
        let result = ensure_server(&setup).and_then(|endpoint| {
            // Text only: no picture reader (mmproj), which would take more memory and download.
            let body = serde_json::json!({ "model": name, "sidecars": [] }).to_string();
            let (status, answer) = http::post(&endpoint, &endpoint.path("/models"), &body, QUICK)?;
            match status {
                200 => Ok(()),
                404 | 405 => Err("This server can't download models; use its own app to get them".to_string()),
                _ => Err(ai::error_message(&answer).unwrap_or_else(|| format!("the server answered {status}"))),
            }
        });
        change(|info| {
            info.busy = None;
            info.problem = result.err();
        });
        log::info!("ai: download of {name} asked");
        look(setup);
    });
}

/// The llama.cpp build Oryx has, like "b11669-cuda", and its folder.
fn installed_llama() -> Option<(String, PathBuf)> {
    let tag = std::fs::read_to_string(paths::llama_dir().join("current.txt")).ok()?;
    let tag = tag.trim().to_string();
    let dir = paths::llama_dir().join(&tag);
    dir.is_dir().then_some((tag, dir))
}

/// llama-server from the llama.cpp Oryx downloaded, else one on the PATH (like winget's).
fn llama_server_exe() -> Option<PathBuf> {
    const EXE: &str = "llama-server.exe";
    if let Some((_, dir)) = installed_llama() {
        let direct = dir.join(EXE);
        if direct.is_file() {
            return Some(direct);
        }
        // A zip that keeps its files in a folder.
        let nested = std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.path().join(EXE)).find(|p| p.is_file());
        if nested.is_some() {
            return nested;
        }
    }
    std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join(EXE)).find(|p| p.is_file())
}

/// Downloads the newest llama.cpp for Windows next to Oryx's other files, in the background:
/// the CUDA build on a PC with an NVIDIA card, else the Vulkan one. The llama-server Oryx
/// started from an older one is stopped, so the next question starts the new one.
pub fn install_llama(setup: Setup) {
    if INSTALLING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let result = try_install_llama();
        change(|info| {
            info.busy = None;
            match &result {
                Ok(version) => {
                    info.llama = Some(version.clone());
                    info.problem = None;
                }
                Err(err) => info.problem = Some(format!("Couldn't get llama.cpp: {err}")),
            }
        });
        if let Err(err) = &result {
            log::warn!("ai: couldn't get llama.cpp: {err}");
        }
        INSTALLING.store(false, Ordering::SeqCst);
        look(setup);
    });
}

/// Whether the PC has an NVIDIA card: its driver puts the CUDA driver library in System32.
fn has_nvidia() -> bool {
    std::env::var_os("SystemRoot").is_some_and(|root| PathBuf::from(root).join("System32").join("nvcuda.dll").is_file())
}

fn try_install_llama() -> Result<String, String> {
    set_busy(Some("Looking for the newest llama.cpp…".into()));
    let github = http::site("api.github.com");
    let releases = http::get(&github, "/repos/ggml-org/llama.cpp/releases?per_page=10", SLOW, 16 << 20)?;
    let nvidia = has_nvidia();
    let build = ai::llama_build(&releases, nvidia).ok_or("no Windows build in the latest releases")?;
    let version = build.version();
    if installed_llama().is_some_and(|(have, _)| have == version) {
        log::info!("ai: llama.cpp {version} is the newest");
        remove_old_builds(&version);
        return Ok(version);
    }
    let dir = paths::llama_dir();
    let into = dir.join(&version);
    std::fs::create_dir_all(&into).map_err(|e| e.to_string())?;
    log::info!("ai: getting llama.cpp {version} (NVIDIA card: {nvidia})");
    for (name, url) in &build.files {
        let (host, path) = ai::split_url(url).ok_or("odd download link")?;
        let zip = dir.join(name);
        log::info!("ai: downloading {name}");
        http::download(&host, &path, &zip, |done| {
            set_busy(Some(format!("Downloading llama.cpp {version}: {name}, {} MB", done >> 20)));
        })?;
        set_busy(Some(format!("Unpacking {name}…")));
        let unpacked = unpack(&zip, &into);
        _ = std::fs::remove_file(&zip);
        unpacked?;
    }
    stop_old_servers();
    std::fs::write(dir.join("current.txt"), &version).map_err(|e| e.to_string())?;
    log::info!("ai: llama.cpp {version} installed");
    remove_old_builds(&version);
    Ok(version)
}

/// Deletes the llama.cpp builds from before `current`, a gigabyte or more each. One still in use
/// goes after a later update.
fn remove_old_builds(current: &str) {
    let Ok(entries) = std::fs::read_dir(paths::llama_dir()) else { return };
    for entry in entries.flatten().filter(|e| e.path().is_dir()) {
        let name = entry.file_name().to_string_lossy().to_string();
        if name == current || !ai::is_build_folder(&name) {
            continue;
        }
        match std::fs::remove_dir_all(entry.path()) {
            Ok(()) => log::info!("ai: deleted llama.cpp {name}"),
            Err(err) => log::warn!("ai: couldn't delete llama.cpp {name}: {err}"),
        }
    }
}

/// Unpacks a zip with Windows' own tar.
pub fn unpack(zip: &Path, into: &Path) -> Result<(), String> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let tar = std::env::var_os("SystemRoot")
        .map_or(PathBuf::from("tar.exe"), |root| PathBuf::from(root).join("System32").join("tar.exe"));
    let status = Command::new(tar)
        .arg("-xf")
        .arg(zip)
        .arg("-C")
        .arg(into)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("couldn't unpack it: {e}"))?;
    if status.success() { Ok(()) } else { Err("couldn't unpack it".into()) }
}

/// Stops the llama-servers that run from Oryx's own llama.cpp folder (or the one on the PATH
/// Oryx uses), started by this Oryx or an earlier one, with the model processes a router
/// server runs. Servers from elsewhere stay.
fn stop_old_servers() -> usize {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
        QueryFullProcessImageNameW, TerminateProcess,
    };
    let mut stopped = 0;
    if let Some(mut child) = SERVER.lock().unwrap().take() {
        stopped += usize::from(child.kill().is_ok());
    }
    let mut ours = vec![paths::llama_dir().to_string_lossy().to_lowercase()];
    if let Some(dir) = llama_server_exe().as_deref().and_then(Path::parent) {
        ours.push(dir.to_string_lossy().to_lowercase());
    }
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return stopped };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            if name.eq_ignore_ascii_case("llama-server.exe")
                && let Ok(process) =
                    OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, false, entry.th32ProcessID)
            {
                let mut buf = [0u16; 1024];
                let mut size = buf.len() as u32;
                if QueryFullProcessImageNameW(
                    process,
                    PROCESS_NAME_WIN32,
                    windows::core::PWSTR(buf.as_mut_ptr()),
                    &mut size,
                )
                .is_ok()
                {
                    let path = String::from_utf16_lossy(&buf[..size as usize]).to_lowercase();
                    if ours.iter().any(|dir| path.starts_with(dir.as_str())) {
                        log::info!("ai: stopping the old llama-server {}", entry.th32ProcessID);
                        stopped += usize::from(TerminateProcess(process, 0).is_ok());
                    }
                }
                _ = CloseHandle(process);
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        _ = CloseHandle(snapshot);
    }
    stopped
}
