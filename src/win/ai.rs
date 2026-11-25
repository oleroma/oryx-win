//! The local model: finds or starts llama-server, keeps llama.cpp itself up to date, downloads
//! models through the server, and streams answers. See `oryx_win::ai` for the wire format.
//!
//! Oryx starts llama-server in router mode (no model named): it serves every model in the
//! models folder at one address, loads the one a request names, and can download more. The
//! server keeps running after Oryx quits, so Zed and other apps can use it too.

use super::http::{self, QUICK, SLOW};
use super::paths;
use oryx_win::ai::{self, Endpoint, Model, Piece, Status};
use oryx_win::config::Config;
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
}

impl Setup {
    pub fn from(config: &Config) -> Setup {
        Setup {
            server: config.ai_server(),
            model: config.ai_model(),
            models_dir: config.ai_models_dir().map(PathBuf::from).unwrap_or_else(paths::default_models_dir),
            run_server: config.ai_run_server(),
            instruction: config.ai_instruction(),
        }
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
}

static INFO: Mutex<Option<Info>> = Mutex::new(None);
static VERSION: AtomicU64 = AtomicU64::new(0);
static LOOKING: AtomicBool = AtomicBool::new(false);
static INSTALLING: AtomicBool = AtomicBool::new(false);
/// The llama-server this Oryx started, if any.
static SERVER: Mutex<Option<Child>> = Mutex::new(None);
/// Held while a server is being started, so two questions don't start two.
static STARTING: Mutex<()> = Mutex::new(());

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
        let found = setup.endpoint().and_then(|endpoint| models(&endpoint));
        let llama = installed_llama().map(|(tag, _)| tag);
        change(|info| {
            info.llama = llama;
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

/// The models the server has: the router's list with their status, else the OpenAI-style one.
fn models(endpoint: &Endpoint) -> Result<Vec<Model>, String> {
    let read = |path: &str| {
        let body = http::get(endpoint, &endpoint.path(path), QUICK, 8 << 20)?;
        ai::parse_models(&body).ok_or_else(|| "the server's model list doesn't read".to_string())
    };
    read("/models").or_else(|_| read("/v1/models"))
}

/// The server's address once it answers, starting llama-server first when it's local, not
/// running, and Oryx may start it.
pub fn ensure_server(setup: &Setup) -> Result<Endpoint, String> {
    let endpoint = setup.endpoint()?;
    if models(&endpoint).is_ok() {
        return Ok(endpoint);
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
    start_server(&exe, &endpoint, setup)?;
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(400));
        if models(&endpoint).is_ok() {
            log::info!("ai: llama-server is up");
            change(|info| info.running = Some(true));
            return Ok(endpoint);
        }
        if let Some(child) = SERVER.lock().unwrap().as_mut()
            && let Ok(Some(code)) = child.try_wait()
        {
            return Err(format!("llama-server stopped ({code}); see llama-server.log in the logs folder"));
        }
    }
    Err("llama-server didn't start in a minute; see llama-server.log in the logs folder".into())
}

fn start_server(exe: &Path, endpoint: &Endpoint, setup: &Setup) -> Result<(), String> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    _ = std::fs::create_dir_all(&setup.models_dir);
    _ = std::fs::create_dir_all(paths::log_dir());
    let log = std::fs::File::create(paths::log_dir().join("llama-server.log")).map_err(|e| e.to_string())?;
    let log_err = log.try_clone().map_err(|e| e.to_string())?;
    let host = if endpoint.host == "localhost" { "127.0.0.1" } else { endpoint.host.as_str() };
    log::info!("ai: starting {} on port {}, models in {}", exe.display(), endpoint.port, setup.models_dir.display());
    let child = Command::new(exe)
        .args(["--host", host, "--port", &endpoint.port.to_string(), "--models-max", "2", "--ctx-size", "16384"])
        // Downloads go to the models folder and the router serves what's there.
        .env("LLAMA_CACHE", &setup.models_dir)
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(log_err)
        .spawn()
        .map_err(|e| format!("couldn't start llama-server: {e}"))?;
    *SERVER.lock().unwrap() = Some(child);
    Ok(())
}

/// Loads the model ahead of the first question, for "when the launcher opens" and "when Oryx
/// starts". Quietly does nothing when there's no server or model.
pub fn preload(setup: Setup) {
    static PRELOADING: AtomicBool = AtomicBool::new(false);
    if PRELOADING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let loaded = ensure_server(&setup).and_then(|endpoint| {
            let list = models(&endpoint)?;
            let model = ai::pick_model(&list, setup.model.as_deref()).ok_or("no model")?;
            if matches!(model.status, Status::Unloaded | Status::Sleeping) {
                let body = serde_json::json!({ "model": model.id }).to_string();
                http::post(&endpoint, &endpoint.path("/models/load"), &body, QUICK)?;
                log::info!("ai: loading {} ahead", model.id);
            }
            Ok(())
        });
        if let Err(err) = loaded {
            log::info!("ai: nothing to load ahead: {err}");
        }
        PRELOADING.store(false, Ordering::SeqCst);
    });
}

/// Something for the launcher to show while an answer comes.
#[derive(Clone, Debug)]
pub enum Event {
    /// Starting the server or loading the model, before the first word.
    Waiting(String),
    /// Which model answers.
    Model(String),
    Piece(Piece),
}

/// Asks the model, streaming what it says to `send` until it's done or `stop` is set. Blocks.
pub fn ask(setup: &Setup, question: &str, extra: &str, stop: Arc<AtomicBool>, send: impl Fn(Event)) {
    match try_ask(setup, question, extra, &stop, &send) {
        Ok(()) => send(Event::Piece(Piece::Done)),
        Err(err) => {
            log::warn!("ai: {err}");
            send(Event::Piece(Piece::Error(err)));
        }
    }
}

fn try_ask(setup: &Setup, question: &str, extra: &str, stop: &AtomicBool, send: &impl Fn(Event)) -> Result<(), String> {
    let endpoint = setup.endpoint()?;
    let endpoint = if models(&endpoint).is_ok() {
        endpoint
    } else {
        send(Event::Waiting("Starting the model server…".into()));
        ensure_server(setup)?
    };
    let list = models(&endpoint)?;
    let model =
        ai::pick_model(&list, setup.model.as_deref()).ok_or("No model yet: download one in Settings → AI")?.clone();
    send(Event::Model(model.id.clone()));
    if model.status != Status::Loaded && model.status != Status::Unknown {
        send(Event::Waiting(format!("Loading {}…", short_name(&model.id))));
    }
    let instruction =
        [setup.instruction.trim(), extra.trim()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>();
    let body = ai::chat_body(&model.id, &ai::messages(&instruction.join("\n\n"), question));
    let started = Instant::now();
    let mut stream = ai::Stream::default();
    let mut raw = Vec::new();
    let mut ended = false;
    let status =
        http::request(&endpoint, "POST", &endpoint.path("/v1/chat/completions"), Some(&body), SLOW, |bytes| {
            if raw.len() < 64 * 1024 {
                raw.extend_from_slice(bytes);
            }
            for piece in stream.feed(bytes) {
                match piece {
                    Piece::Done => ended = true,
                    piece => send(Event::Piece(piece)),
                }
            }
            !ended && !stop.load(Ordering::SeqCst)
        })?;
    if status != 200 {
        let message = ai::error_message(&raw).unwrap_or_else(|| format!("the server answered {status}"));
        return Err(message);
    }
    log::info!("ai: {} answered in {:.1}s", model.id, started.elapsed().as_secs_f32());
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
            let body = serde_json::json!({ "model": name }).to_string();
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

/// The llama.cpp release Oryx has: its tag and folder.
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

/// Downloads the newest llama.cpp for Windows (its Vulkan build, for any GPU) next to Oryx's
/// other files, in the background. A server this Oryx started is stopped, so the next question
/// starts the new one.
pub fn install_llama(setup: Setup) {
    if INSTALLING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let result = try_install_llama();
        change(|info| {
            info.busy = None;
            match &result {
                Ok(tag) => {
                    info.llama = Some(tag.clone());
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

fn try_install_llama() -> Result<String, String> {
    set_busy(Some("Looking for the newest llama.cpp…".into()));
    let github = http::site("api.github.com");
    let releases = http::get(&github, "/repos/ggml-org/llama.cpp/releases?per_page=10", SLOW, 16 << 20)?;
    let (tag, name, url) = ai::llama_asset(&releases).ok_or("no Windows build in the latest releases")?;
    if installed_llama().is_some_and(|(have, _)| have == tag) {
        log::info!("ai: llama.cpp {tag} is the newest");
        return Ok(tag);
    }
    let (host, path) = ai::split_url(&url).ok_or("odd download link")?;
    let dir = paths::llama_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let zip = dir.join(&name);
    log::info!("ai: downloading {name}");
    http::download(&host, &path, &zip, |done| {
        set_busy(Some(format!("Downloading llama.cpp {tag}: {} MB", done >> 20)));
    })?;
    set_busy(Some(format!("Unpacking llama.cpp {tag}…")));
    let into = dir.join(&tag);
    std::fs::create_dir_all(&into).map_err(|e| e.to_string())?;
    // Windows' own tar unpacks zips.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let tar = std::env::var_os("SystemRoot")
        .map_or(PathBuf::from("tar.exe"), |root| PathBuf::from(root).join("System32").join("tar.exe"));
    let unpacked = Command::new(tar)
        .arg("-xf")
        .arg(&zip)
        .arg("-C")
        .arg(&into)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("couldn't unpack it: {e}"))?;
    _ = std::fs::remove_file(&zip);
    if !unpacked.success() {
        return Err("couldn't unpack it".into());
    }
    std::fs::write(dir.join("current.txt"), &tag).map_err(|e| e.to_string())?;
    if let Some(mut child) = SERVER.lock().unwrap().take() {
        _ = child.kill();
    }
    log::info!("ai: llama.cpp {tag} installed");
    Ok(tag)
}
