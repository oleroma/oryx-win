//! Answers from a local model, the way Zed uses one: Oryx talks to a model server over the
//! OpenAI-style API, llama.cpp's `llama-server` first (Ollama and LM Studio speak it too), so one
//! installed model serves Oryx, Zed and any other app at the same address. This part reads and
//! writes what goes over the wire; `win/ai.rs` runs the server and the requests.

use crate::config::AiGpus;
use serde_json::{Value, json};

/// Where llama-server listens unless set otherwise: the address Zed and other apps point at too.
pub const DEFAULT_SERVER: &str = "http://127.0.0.1:8080";

/// What the model is told before every question, unless the user writes their own.
pub const DEFAULT_INSTRUCTION: &str = "Answer the question directly and briefly, in plain words. \
Lead with the answer, then only the detail that helps. Use short lists when they make it clearer. \
If you aren't sure, say so rather than guess.";

/// Models offered for download in settings, smallest first: a llama.cpp Hugging Face name
/// (`user/repo:quant`), what it's good for, its download size and the GPU memory it needs.
/// All run whole on an 8 GB card, the most common size. The memory is for the model at 4 bits
/// plus Oryx's 32K-token context, rounded up.
pub struct Starter {
    pub name: &'static str,
    pub label: &'static str,
    pub size: &'static str,
    pub vram: &'static str,
}

pub const STARTERS: &[Starter] = &[
    Starter {
        name: "unsloth/Qwen3.5-2B-GGUF:Q4_K_M",
        label: "Qwen3.5 2B: tiny and very quick, for short facts",
        size: "1.3 GB",
        vram: "2 GB",
    },
    Starter {
        name: "unsloth/gemma-4-E2B-it-GGUF:Q4_K_M",
        label: "Gemma 4 E2B: small and quick, good with languages",
        size: "3.1 GB",
        vram: "4 GB",
    },
    Starter {
        name: "unsloth/Qwen3.5-4B-GGUF:Q4_K_M",
        label: "Qwen3.5 4B: quick all-rounder, thinks before hard answers",
        size: "2.7 GB",
        vram: "4 GB",
    },
    Starter {
        name: "unsloth/Qwen3-4B-Instruct-2507-GGUF:Q4_K_M",
        label: "Qwen3 4B Instruct: quick, answers straight away",
        size: "2.5 GB",
        vram: "5 GB",
    },
    Starter {
        name: "unsloth/gemma-4-E4B-it-GGUF:Q4_K_M",
        label: "Gemma 4 E4B: smarter, good with languages and writing",
        size: "5.0 GB",
        vram: "6 GB",
    },
    Starter {
        name: "unsloth/Qwen3.5-9B-GGUF:Q4_K_M",
        label: "Qwen3.5 9B: the smartest that fits 8 GB, a bit slower",
        size: "5.7 GB",
        vram: "7 GB",
    },
];

/// Model families by how their names start: the name as written in files, the maker's
/// website (for its icon), the maker, and the family as the maker writes it.
const MAKERS: &[(&str, &str, &str, &str)] = &[
    ("qwen", "qwen.ai", "Alibaba", "Qwen"),
    ("gemma", "deepmind.google", "Google", "Gemma"),
    ("gpt-oss", "openai.com", "OpenAI", "gpt-oss"),
    ("llama", "www.llama.com", "Meta", "Llama"),
    ("ministral", "mistral.ai", "Mistral", "Ministral"),
    ("mistral", "mistral.ai", "Mistral", "Mistral"),
    ("phi", "www.microsoft.com", "Microsoft", "Phi"),
    ("deepseek", "www.deepseek.com", "DeepSeek", "DeepSeek"),
    ("smollm", "huggingface.co", "Hugging Face", "SmolLM"),
    ("granite", "www.ibm.com", "IBM", "Granite"),
];

/// What an Ask item says it asks: "Alibaba Qwen 3.5", or "Alibaba Qwen" without the version.
/// The maker is left out where the family carries its name ("Mistral 3"). None for models
/// Oryx doesn't know.
pub fn model_title(id: &str, with_version: bool) -> Option<String> {
    let lower = id.to_lowercase();
    let (_, _, maker, family) = MAKERS.iter().find(|(name, ..)| lower.contains(name))?;
    let mut title = if maker == family { family.to_string() } else { format!("{maker} {family}") };
    if with_version
        && let Some((_, version)) = model_badge(id)
        && !version.is_empty()
    {
        title = format!("{title} {version}");
    }
    Some(title)
}

/// The website whose icon stands for a model's maker, and the version (or, without one, the
/// size) for the badge on an Ask item: ("qwen.ai", "3.5") for Qwen3.5 9B.
pub fn model_badge(id: &str) -> Option<(&'static str, String)> {
    let name = id.rsplit(['/', '\\']).next().unwrap_or(id).split(':').next().unwrap_or(id).to_lowercase();
    let (family, host, _, _) = MAKERS.iter().find(|(family, ..)| name.contains(family))?;
    let after = &name[name.find(family)? + family.len()..];
    let version: String =
        after.trim_start_matches(['-', '_']).chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let rest = after.trim_start_matches(['-', '_']);
    // "gpt-oss-20b": the number right after the name is its size, not a version.
    if !version.is_empty() && rest[version.len()..].starts_with('b') {
        return Some((host, format!("{version}B")));
    }
    let version = version.trim_end_matches('.').to_string();
    if !version.is_empty() {
        return Some((host, version));
    }
    // No version in the name, like gpt-oss-20b: its size instead.
    let size = name.split(['-', '_']).find(|part| {
        part.len() >= 2 && part.ends_with('b') && part[..part.len() - 1].chars().all(|c| c.is_ascii_digit() || c == '.')
    });
    Some((host, size.map(|s| s.to_uppercase()).unwrap_or_default()))
}

/// A server address split up for the HTTP client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub secure: bool,
    pub host: String,
    pub port: u16,
    /// Any path before the API's own, without a trailing slash: "" for llama-server.
    pub base: String,
}

impl Endpoint {
    /// Reads `http://127.0.0.1:8080`, `localhost:11434`, `https://example.com/api`… A `/v1` at
    /// the end is dropped, since Oryx adds it where needed.
    pub fn parse(text: &str) -> Option<Endpoint> {
        let text = text.trim();
        let (secure, rest) = if let Some(rest) = text.strip_prefix("https://") {
            (true, rest)
        } else {
            (false, text.strip_prefix("http://").unwrap_or(text))
        };
        let (authority, path) = rest.split_once('/').map_or((rest, ""), |(a, p)| (a, p));
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => (host, port.parse().ok()?),
            None => (authority, if secure { 443 } else { 80 }),
        };
        if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c)) {
            return None;
        }
        let path = path.trim_end_matches('/');
        let path = path.strip_suffix("v1").unwrap_or(path).trim_end_matches('/');
        let base = if path.is_empty() { String::new() } else { format!("/{path}") };
        Some(Endpoint { secure, host: host.to_string(), port, base })
    }

    /// Whether the server is on this PC, so Oryx may start one there.
    pub fn is_local(&self) -> bool {
        matches!(self.host.as_str(), "127.0.0.1" | "localhost" | "::1")
    }

    pub fn path(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }
}

/// One message of a conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub role: &'static str,
    pub content: String,
}

/// The messages for a question: the instruction, and the question.
pub fn messages(instruction: &str, question: &str) -> Vec<Message> {
    let mut list = Vec::new();
    if !instruction.trim().is_empty() {
        list.push(Message { role: "system", content: instruction.trim().to_string() });
    }
    list.push(Message { role: "user", content: question.trim().to_string() });
    list
}

/// The body of a streamed chat request.
pub fn chat_body(model: &str, messages: &[Message]) -> String {
    let messages: Vec<Value> = messages.iter().map(|m| json!({ "role": m.role, "content": m.content })).collect();
    json!({ "model": model, "messages": messages, "stream": true }).to_string()
}

/// `chat_body` for a quick answer: models that think first (Qwen3.5, Gemma 4) skip it.
pub fn quick_chat_body(model: &str, messages: &[Message]) -> String {
    let mut body: Value = serde_json::from_str(&chat_body(model, messages)).unwrap_or_default();
    body["chat_template_kwargs"] = json!({ "enable_thinking": false });
    body.to_string()
}

/// A model the server offers.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub id: String,
    pub status: Status,
    /// Where the server keeps its file, when it says (llama-server's router does).
    pub path: Option<String>,
    /// The file's size, filled in by whoever can look at the file.
    pub bytes: Option<u64>,
}

impl Model {
    /// How much GPU memory it takes to run whole on the GPU, like "4 GB": the known figure
    /// for the models Oryx offers, else an estimate from the file's size (while downloading,
    /// the download's size). None when nothing says how big it is.
    pub fn memory(&self) -> Option<String> {
        if let Some(starter) = STARTERS.iter().find(|s| s.name == self.id) {
            return Some(starter.vram.to_string());
        }
        let bytes = match self.status {
            Status::Downloading { total, .. } if total > 0 => total,
            _ => self.bytes?,
        };
        Some(memory_for(bytes))
    }
}

/// GPU memory for a model file of this size: the file, plus about a tenth and a gigabyte for
/// the 16K-token context and llama.cpp's working space, rounded up to whole gigabytes.
pub fn memory_for(bytes: u64) -> String {
    let gb = (bytes as f64 * 1.1 / 1e9 + 1.0).ceil();
    format!("about {gb} GB")
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// Listed by a server that doesn't say (Ollama, LM Studio, llama-server with one model).
    Unknown,
    Unloaded,
    Loading,
    Loaded,
    Sleeping,
    /// Bytes done and in all, over every file of the download.
    Downloading {
        done: u64,
        total: u64,
    },
    /// A download that stopped before it finished.
    Incomplete,
    Failed,
}

impl Status {
    pub fn label(&self) -> String {
        match self {
            Status::Unknown | Status::Unloaded => "ready".into(),
            Status::Loading => "loading".into(),
            Status::Loaded => "loaded".into(),
            Status::Sleeping => "asleep".into(),
            Status::Downloading { done, total } if *total > 0 => {
                format!("downloading {}%", done * 100 / total)
            }
            Status::Downloading { .. } => "downloading".into(),
            Status::Incomplete => "download stopped".into(),
            Status::Failed => "failed to load".into(),
        }
    }

    /// Whether a question can go to it now or once it loads.
    pub fn usable(&self) -> bool {
        !matches!(self, Status::Downloading { .. } | Status::Incomplete)
    }
}

/// Reads a model list: llama-server's router `/models` with each model's status, or the
/// OpenAI-style `/v1/models` that every server has.
pub fn parse_models(body: &[u8]) -> Option<Vec<Model>> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let list = value.get("data").or_else(|| value.get("models"))?.as_array()?;
    Some(
        list.iter()
            .filter_map(|entry| {
                let id = entry.get("id").or_else(|| entry.get("model")).or_else(|| entry.get("name"))?.as_str()?;
                let path = entry.get("path").and_then(Value::as_str).map(String::from);
                Some(Model { id: id.to_string(), status: parse_status(entry.get("status")), path, bytes: None })
            })
            .collect(),
    )
}

fn parse_status(status: Option<&Value>) -> Status {
    let Some(status) = status else { return Status::Unknown };
    let failed = status.get("failed").and_then(Value::as_bool).unwrap_or(false);
    match status.get("value").and_then(Value::as_str) {
        Some("loaded") => Status::Loaded,
        Some("loading") => Status::Loading,
        Some("sleeping") => Status::Sleeping,
        Some("incomplete") => Status::Incomplete,
        Some("downloading") => {
            let files = status.get("progress").and_then(Value::as_object);
            let (done, total) = files.into_iter().flatten().fold((0, 0), |(done, total), (_, file)| {
                let get = |key| file.get(key).and_then(Value::as_u64).unwrap_or(0);
                (done + get("done"), total + get("total"))
            });
            Status::Downloading { done, total }
        }
        Some("unloaded") if failed => Status::Failed,
        Some("unloaded") => Status::Unloaded,
        _ => Status::Unknown,
    }
}

/// The model a question goes to: the picked one when the server has it, else one already
/// loaded, else the first that can be used.
pub fn pick_model<'a>(models: &'a [Model], picked: Option<&str>) -> Option<&'a Model> {
    // The embedding model for search by meaning doesn't chat.
    let usable =
        || models.iter().filter(|m| m.status.usable() && !crate::meaning::is_embedder(&m.id) && !is_twin(&m.id));
    picked
        .and_then(|name| usable().find(|m| m.id == name))
        .or_else(|| usable().find(|m| m.status == Status::Loaded))
        .or_else(|| usable().next())
}

/// A piece of a streamed answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    /// More of the answer.
    Text(String),
    /// More of a thinking model's reasoning, shown only as a sign of life.
    Thinking(String),
    Error(String),
    Done,
}

/// Reads a server-sent event stream as it arrives, in whatever chunks the network gives.
#[derive(Default)]
pub struct Stream {
    pending: Vec<u8>,
    /// The model said that its answer is whole. Not every server ends with "[DONE]" too.
    pub finished: bool,
}

impl Stream {
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Piece> {
        self.pending.extend_from_slice(bytes);
        let mut pieces = Vec::new();
        while let Some(end) = self.pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            self.finished |= says_finished(line.trim());
            pieces.extend(read_line(line.trim()));
        }
        pieces
    }
}

fn says_finished(line: &str) -> bool {
    let Some(data) = line.strip_prefix("data:").filter(|data| data.contains("finish_reason")) else { return false };
    serde_json::from_str::<Value>(data)
        .is_ok_and(|value| value.pointer("/choices/0/finish_reason").is_some_and(|reason| !reason.is_null()))
}

fn read_line(line: &str) -> Option<Piece> {
    let data = line.strip_prefix("data:")?.trim();
    if data == "[DONE]" {
        return Some(Piece::Done);
    }
    let value: Value = serde_json::from_str(data).ok()?;
    if let Some(error) = value.get("error") {
        let message = error.get("message").and_then(Value::as_str).map(String::from);
        return Some(Piece::Error(message.unwrap_or_else(|| error.to_string())));
    }
    let delta = value.get("choices")?.get(0)?.get("delta")?;
    let text = |key| delta.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from);
    text("content")
        .map(Piece::Text)
        .or_else(|| text("reasoning_content").or_else(|| text("reasoning")).map(Piece::Thinking))
}

/// The error a server answered with instead of a stream, readable for the status line.
pub fn error_message(body: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let error = value.get("error")?;
    error.get("message").and_then(Value::as_str).or_else(|| error.as_str()).map(String::from)
}

/// A llama.cpp build for Windows: the release, which kind, and the zips that make it up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LlamaBuild {
    pub tag: String,
    /// "cuda", "cuda-vulkan" (both, for a PC with integrated graphics too) or "vulkan".
    pub kind: &'static str,
    /// (file name, download URL) of each zip, unpacked into one folder.
    pub files: Vec<(String, String)>,
}

impl LlamaBuild {
    /// The folder it goes in and the name Oryx shows, like "b11669-cuda".
    pub fn version(&self) -> String {
        format!("{}-{}", self.tag, self.kind)
    }
}

/// Whether a folder is named as a llama.cpp build of Oryx's, like "b11669-cuda-vulkan".
pub fn is_build_folder(name: &str) -> bool {
    let Some((tag, kind)) = name.split_once('-') else { return false };
    let number = tag.strip_prefix('b').unwrap_or_default();
    !number.is_empty()
        && number.bytes().all(|b| b.is_ascii_digit())
        && ["cuda", "cuda-vulkan", "vulkan"].contains(&kind)
}

/// The llama.cpp build to install on this PC. With an NVIDIA card, the CUDA 13 build with
/// its CUDA runtime, the fastest there (and the one that knows the newest cards); otherwise
/// the Vulkan build, which uses any GPU (AMD, Intel) and falls back to the CPU. The CUDA build
/// comes with the Vulkan one under it, so a model can also run on the integrated graphics:
/// each zip is the same llama.cpp with one more GPU library. Releases with no Windows builds
/// are skipped.
pub fn llama_build(releases: &[u8], nvidia: bool) -> Option<LlamaBuild> {
    let releases: Value = serde_json::from_slice(releases).ok()?;
    let releases = releases.as_array()?;
    let assets = |release: &Value| -> Option<Vec<(String, String)>> {
        let list = release.get("assets")?.as_array()?;
        Some(
            list.iter()
                .filter_map(|asset| {
                    let name = asset.get("name")?.as_str()?;
                    let url = asset.get("browser_download_url")?.as_str()?;
                    Some((name.to_string(), url.to_string()))
                })
                .collect(),
        )
    };
    let find = |want_cuda: bool| {
        releases.iter().find_map(|release| {
            let tag = release.get("tag_name")?.as_str()?.to_string();
            let assets = assets(release)?;
            if want_cuda {
                // llama-<tag>-bin-win-cuda-13.4-x64.zip, and cudart-llama-bin-win-cuda-13.4-x64.zip.
                let main = assets.iter().find(|(name, _)| {
                    name.starts_with("llama-") && name.contains("-bin-win-cuda-13") && name.ends_with("-x64.zip")
                })?;
                let cuda = main.0.split("-bin-win-").nth(1)?;
                let runtime = assets.iter().find(|(name, _)| name == &format!("cudart-llama-bin-win-{cuda}"))?;
                let vulkan = assets
                    .iter()
                    .find(|(name, _)| name.starts_with("llama-") && name.ends_with("-bin-win-vulkan-x64.zip"));
                Some(match vulkan {
                    Some(vulkan) => LlamaBuild {
                        tag,
                        kind: "cuda-vulkan",
                        files: vec![vulkan.clone(), main.clone(), runtime.clone()],
                    },
                    None => LlamaBuild { tag, kind: "cuda", files: vec![main.clone(), runtime.clone()] },
                })
            } else {
                let main = assets
                    .iter()
                    .find(|(name, _)| name.starts_with("llama-") && name.ends_with("-bin-win-vulkan-x64.zip"))?;
                Some(LlamaBuild { tag, kind: "vulkan", files: vec![main.clone()] })
            }
        })
    };
    if nvidia { find(true).or_else(|| find(false)) } else { find(false) }
}

/// A device llama.cpp can run a model on, as `llama-server --list-devices` lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    /// The name llama.cpp takes, like "CUDA0" or "Vulkan1".
    pub name: String,
    /// What it is, like "NVIDIA GeForce RTX 5060".
    pub description: String,
    /// Its memory in MiB, when listed.
    pub memory: u64,
}

/// Reads `llama-server --list-devices`: lines like
/// "  Vulkan1: AMD Radeon(TM) 780M Graphics (16384 MiB, 15000 MiB free)".
pub fn parse_devices(text: &str) -> Vec<Device> {
    text.lines()
        .filter_map(|line| {
            let (name, rest) = line.trim().split_once(": ")?;
            if name.is_empty() || name.contains(' ') || !name.ends_with(|c: char| c.is_ascii_digit()) {
                return None;
            }
            let (description, memory) = match rest.rsplit_once(" (") {
                Some((description, memory)) => {
                    (description, memory.split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(0))
                }
                None => (rest, 0),
            };
            Some(Device { name: name.to_string(), description: description.trim().to_string(), memory })
        })
        .collect()
}

/// Whether a device is a graphics chip built into the processor, by its name: AMD's Radeon
/// "Graphics" or "xxxM" chips and Intel's (U)HD, Iris and Arc ones that come with the CPU.
fn integrated(device: &Device) -> bool {
    integrated_name(&device.description)
}

/// The same from a graphics adapter's name, as Windows or llama.cpp gives it.
pub fn integrated_name(description: &str) -> bool {
    let name = description.to_ascii_lowercase();
    if name.contains("nvidia") {
        return false;
    }
    let amd = name.contains("radeon")
        && (name.ends_with("radeon(tm) graphics")
            || name.split_whitespace().any(|word| {
                word.len() >= 3 && word.ends_with('m') && word[..word.len() - 1].chars().all(|c| c.is_ascii_digit())
            }));
    let intel = name.contains("intel")
        && (name.contains("uhd")
            || name.contains("hd graphics")
            || name.contains("iris")
            || name == "intel(r) arc(tm) graphics");
    amd || intel
}

/// The graphics card and the integrated graphics among the devices, by name. The card is
/// the first CUDA device, else the first Vulkan one that isn't integrated; the integrated
/// graphics is a Vulkan device built into the processor.
pub fn pick_gpus(devices: &[Device]) -> (Option<&Device>, Option<&Device>) {
    let vulkan = || devices.iter().filter(|d| d.name.starts_with("Vulkan"));
    let card = devices
        .iter()
        .find(|d| d.name.starts_with("CUDA"))
        .or_else(|| vulkan().find(|d| !integrated(d)))
        .or_else(|| devices.iter().find(|d| !d.name.starts_with("Vulkan") && !integrated(d)));
    let chip = vulkan().find(|d| integrated(d));
    (card, chip)
}

/// Where a model runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Place {
    /// The graphics card, else the integrated graphics when the card is off (such as a
    /// laptop's eco mode), else what llama.cpp picks.
    #[default]
    Card,
    /// The graphics card only: while it's off the model doesn't answer, for a big model that
    /// would crawl on the integrated graphics.
    CardOnly,
    /// The graphics built into the processor: slower, but keeps the card free.
    Chip,
    /// The processor alone.
    Processor,
}

impl Place {
    pub fn parse(text: &str) -> Place {
        match text {
            "gpu-only" => Place::CardOnly,
            "igpu" => Place::Chip,
            "cpu" => Place::Processor,
            _ => Place::Card,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Place::Card => "",
            Place::CardOnly => "gpu-only",
            Place::Chip => "igpu",
            Place::Processor => "cpu",
        }
    }

    /// The place once the setting for every model has
    /// its say. The processor stays the processor.
    pub fn with_mode(self, mode: AiGpus) -> Place {
        match (mode, self) {
            (_, Place::Processor) => Place::Processor,
            (AiGpus::Chip, _) => Place::Chip,
            (AiGpus::Card, Place::Chip) => Place::Card,
            (AiGpus::Placed | AiGpus::Card, _) => self,
        }
    }
}

/// The devices models may use with the setting for every model: Chip leaves only the
/// integrated graphics, so the graphics card stays free as if it were off. The card can be
/// listed twice, as CUDA0 and as a Vulkan device, and both go.
pub fn for_mode(devices: &[Device], mode: AiGpus) -> Vec<Device> {
    let chip = pick_gpus(devices).1.map(|d| d.name.clone());
    match (mode, chip) {
        (AiGpus::Chip, Some(chip)) => devices.iter().filter(|d| d.name == chip).cloned().collect(),
        _ => devices.to_vec(),
    }
}

/// Where a model placed at `place` runs with these devices: on the card, the integrated
/// graphics or the processor, or nowhere (None) when it's card-only and the card is off.
/// Without a card or integrated graphics found at all, a model runs where llama.cpp picks,
/// told here as the place it asked for.
pub fn runs_on(place: Place, devices: &[Device]) -> Option<Place> {
    let (card, chip) = pick_gpus(devices);
    match place {
        Place::Processor => Some(Place::Processor),
        Place::CardOnly if card.is_some() || devices.is_empty() => Some(Place::Card),
        Place::CardOnly => None,
        Place::Card if card.is_none() && chip.is_some() => Some(Place::Chip),
        Place::Chip if chip.is_none() && card.is_some() => Some(Place::Card),
        other => Some(other),
    }
}

/// llama-server's model presets: every model on the graphics card unless placed elsewhere,
/// and on the integrated graphics while the card is off. The `embedder` makes embeddings for
/// search by meaning, where it's placed. Section names are the model names the server lists.
///
/// Each of `twins` (a model's name and its source line, like "model = D:\\…\\x.gguf") gets a
/// second entry on the integrated graphics, named by `twin_name`, which answers while the
/// card is busy with a game. Only with both a card and integrated graphics.
pub fn presets(
    devices: &[Device],
    places: &[(String, Place)],
    embedder: Option<(&str, Place)>,
    twins: &[(String, String)],
) -> String {
    let (card, chip) = pick_gpus(devices);
    // Room for long prompts such as a code editor's agent (Zed sends about 18k). Set here, not
    // on the command line, so the embedder can have its own.
    let mut text = String::from("version = 1\n\n[*]\nctx-size = 32768\n");
    if let Some(default) = card.or(chip) {
        text.push_str(&format!("device = {}\n", default.name));
    }
    let mut sections: Vec<(String, Place, bool)> = places.iter().map(|(m, p)| (m.clone(), *p, false)).collect();
    if let Some((embedder, place)) = embedder {
        sections.retain(|(m, _, _)| m != embedder);
        sections.push((embedder.to_string(), place, true));
    }
    for (model, place, embeds) in sections {
        let mut lines = match (place, chip) {
            (Place::Chip, Some(chip)) => format!("device = {}\n", chip.name),
            (Place::Processor, _) => "device = none\nn-gpu-layers = 0\n".to_string(),
            _ => String::new(),
        };
        if embeds {
            lines.push_str("embeddings = true\nctx-size = 2048\n");
        }
        if !lines.is_empty() {
            text.push_str(&format!("\n[{model}]\n{lines}"));
        }
    }
    if let (Some(_), Some(chip)) = (card, chip) {
        for (model, source) in twins {
            text.push_str(&format!("\n[{}]\n{source}\ndevice = {}\n", twin_name(model), chip.name));
        }
    }
    text
}

const TWIN: &str = "igpu--";

/// The name of a model's second entry on the integrated graphics. Plain letters only, so the
/// server doesn't take it for a model to download.
pub fn twin_name(model: &str) -> String {
    format!("{TWIN}{}", model.replace(['/', ':'], "--"))
}

pub fn is_twin(model: &str) -> bool {
    model.starts_with(TWIN)
}

/// Where a model's file is in a Hugging Face cache folder, as the pieces to look for: the
/// model's folder name there, and the quantization its file name carries. From a name like
/// "unsloth/gemma-4-E4B-it-GGUF:Q4_K_M".
pub fn cache_place(model: &str) -> Option<(String, String)> {
    let (repo, quant) = model.split_once(':')?;
    let (org, name) = repo.split_once('/')?;
    (!org.is_empty() && !name.is_empty() && !quant.is_empty())
        .then(|| (format!("models--{org}--{name}"), quant.to_ascii_lowercase()))
}

/// One "GPU Engine" performance counter instance, as Windows names it:
/// "pid_1234_luid_0x00000000_0x00017B80_phys_0_eng_0_engtype_3D". Gives the process, the
/// adapter (high and low part of its id) and the engine type.
pub fn parse_gpu_engine(instance: &str) -> Option<(u32, (u32, u32), &str)> {
    let rest = instance.strip_prefix("pid_")?;
    let (pid, rest) = rest.split_once("_luid_0x")?;
    let (high, rest) = rest.split_once("_0x")?;
    let (low, rest) = rest.split_once('_')?;
    let kind = rest.split_once("engtype_")?.1;
    Some((pid.parse().ok()?, (u32::from_str_radix(high, 16).ok()?, u32::from_str_radix(low, 16).ok()?), kind))
}

/// How much each process loads an adapter's 3D engines, in percent, busiest first, from the
/// "GPU Engine" counters. Games draw there; a model computing through CUDA doesn't count.
pub fn gpu_loads(samples: &[(String, f64)], adapter: (u32, u32)) -> Vec<(u32, f64)> {
    let mut loads: Vec<(u32, f64)> = Vec::new();
    for (instance, percent) in samples {
        let Some((pid, luid, kind)) = parse_gpu_engine(instance) else { continue };
        if luid != adapter || kind != "3D" {
            continue;
        }
        match loads.iter_mut().find(|(p, _)| *p == pid) {
            Some(load) => load.1 += percent,
            None => loads.push((pid, *percent)),
        }
    }
    loads.sort_by(|a, b| b.1.total_cmp(&a.1));
    loads
}

/// Whether the graphics card is busy, from samples taken every few seconds: on after two
/// in a row over the limit, off again after six in a row under it, so a short spike or a
/// loading screen doesn't flip it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Busy {
    pub on: bool,
    run: u32,
}

impl Busy {
    /// Takes one sample; true when `on` changed.
    pub fn sample(&mut self, over: bool) -> bool {
        if over == self.on {
            self.run = 0;
            return false;
        }
        self.run += 1;
        if self.run >= if over { 2 } else { 6 } {
            self.on = over;
            self.run = 0;
            return true;
        }
        false
    }
}

/// Splits an https URL into host and path, for the HTTP client.
pub fn split_url(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    Some((host.to_string(), format!("/{path}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_a_whole_answer_from_one_that_broke_off() {
        let word = br#"data: {"choices":[{"delta":{"content":"Hi"},"finish_reason":null}]}"#;
        let last = br#"data: {"choices":[{"delta":{},"finish_reason":"stop"}]}"#;
        let mut stream = Stream::default();
        assert_eq!(stream.feed(&[word.as_slice(), b"\n\n"].concat()), [Piece::Text("Hi".into())]);
        assert!(!stream.finished, "the server went away here");
        stream.feed(&[last.as_slice(), b"\n\n"].concat());
        assert!(stream.finished);
    }

    #[test]
    fn knows_its_own_llama_builds_from_other_folders() {
        for ours in ["b11669-cuda", "b11669-vulkan", "b1-cuda-vulkan"] {
            assert!(is_build_folder(ours), "{ours}");
        }
        for other in ["", "models", "b-cuda", "b11669", "b11669-cuda-old", "backup-cuda", "b12x-vulkan"] {
            assert!(!is_build_folder(other), "{other}");
        }
    }

    #[test]
    fn reads_server_addresses() {
        let local = Endpoint::parse("http://127.0.0.1:8080").unwrap();
        assert_eq!(local, Endpoint { secure: false, host: "127.0.0.1".into(), port: 8080, base: String::new() });
        assert!(local.is_local());
        let ollama = Endpoint::parse("localhost:11434/v1/").unwrap();
        assert_eq!((ollama.port, ollama.base.as_str()), (11434, ""));
        let remote = Endpoint::parse("https://example.com/api/v1").unwrap();
        assert_eq!((remote.secure, remote.port, remote.path("/v1/models")), (true, 443, "/api/v1/models".into()));
        assert!(!remote.is_local());
        assert_eq!(Endpoint::parse("http://:80"), None);
        assert_eq!(Endpoint::parse("http://a b:80"), None);
        assert_eq!(Endpoint::parse("localhost:port"), None);
    }

    #[test]
    fn builds_a_chat_request() {
        let body = chat_body("m", &messages(" Be brief. ", " what is a pangolin? "));
        let value: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(value["model"], "m");
        assert_eq!(value["stream"], true);
        assert_eq!(value["messages"][0]["role"], "system");
        assert_eq!(value["messages"][1]["content"], "what is a pangolin?");
        assert_eq!(messages("", "hi").len(), 1);
        let quick: Value = serde_json::from_str(&quick_chat_body("m", &messages("", "hi"))).unwrap();
        assert_eq!(quick["chat_template_kwargs"]["enable_thinking"], false);
        assert_eq!(quick["stream"], true);
    }

    #[test]
    fn reads_router_and_openai_model_lists() {
        let router = br#"{"data":[
            {"id":"a:Q4","status":{"value":"loaded"}},
            {"id":"b","status":{"value":"downloading","progress":{"x":{"done":25,"total":100},"y":{"done":25,"total":100}}}},
            {"id":"c","status":{"value":"unloaded","failed":true,"exit_code":1}},
            {"id":"d","status":{"value":"unloaded"}}
        ]}"#;
        let models = parse_models(router).unwrap();
        assert_eq!(models[0].status, Status::Loaded);
        assert_eq!(models[1].status, Status::Downloading { done: 50, total: 200 });
        assert_eq!(models[1].status.label(), "downloading 25%");
        assert_eq!(models[2].status, Status::Failed);
        assert_eq!(models[3].status, Status::Unloaded);
        let openai = br#"{"object":"list","data":[{"id":"llama3.2:latest","object":"model"}]}"#;
        assert_eq!(
            parse_models(openai).unwrap()[0],
            Model { id: "llama3.2:latest".into(), status: Status::Unknown, path: None, bytes: None }
        );
        assert_eq!(parse_models(b"<html>"), None);
    }

    #[test]
    fn says_how_much_gpu_memory_a_model_needs() {
        let model = |id: &str, status, bytes| Model { id: id.into(), status, path: None, bytes };
        assert_eq!(model("unsloth/Qwen3.5-4B-GGUF:Q4_K_M", Status::Unloaded, None).memory().as_deref(), Some("4 GB"));
        assert_eq!(model("mine", Status::Unloaded, Some(5_000_000_000)).memory().as_deref(), Some("about 7 GB"));
        let downloading = Status::Downloading { done: 1, total: 2_700_000_000 };
        assert_eq!(model("x", downloading, None).memory().as_deref(), Some("about 4 GB"));
        assert_eq!(model("x", Status::Unknown, None).memory(), None);
        let router = br#"{"data":[{"id":"a","path":"D:\\models\\a.gguf","status":{"value":"loaded"}}]}"#;
        assert_eq!(parse_models(router).unwrap()[0].path.as_deref(), Some(r"D:\models\a.gguf"));
    }

    #[test]
    fn names_the_maker_and_version() {
        assert_eq!(model_badge("unsloth/Qwen3.5-9B-GGUF:Q4_K_M"), Some(("qwen.ai", "3.5".into())));
        assert_eq!(model_badge("unsloth/Qwen3-4B-Instruct-2507-GGUF:Q4_K_M"), Some(("qwen.ai", "3".into())));
        assert_eq!(model_badge("unsloth/gemma-4-E4B-it-GGUF:Q4_K_M"), Some(("deepmind.google", "4".into())));
        assert_eq!(model_badge("ggml-org/gpt-oss-20b-GGUF"), Some(("openai.com", "20B".into())));
        assert_eq!(model_badge("llama3.2:latest"), Some(("www.llama.com", "3.2".into())));
        assert_eq!(model_badge(r"D:\models\Phi-4-mini-Q4_K_M.gguf"), Some(("www.microsoft.com", "4".into())));
        assert_eq!(model_badge("my-own-model"), None);
    }

    #[test]
    fn titles_a_model() {
        assert_eq!(model_title("unsloth/Qwen3.5-9B-GGUF:Q4_K_M", true).as_deref(), Some("Alibaba Qwen 3.5"));
        assert_eq!(model_title("unsloth/Qwen3.5-9B-GGUF:Q4_K_M", false).as_deref(), Some("Alibaba Qwen"));
        assert_eq!(model_title("unsloth/gemma-4-E2B-it-GGUF:Q4_K_M", true).as_deref(), Some("Google Gemma 4"));
        assert_eq!(model_title("ggml-org/gpt-oss-20b-GGUF", true).as_deref(), Some("OpenAI gpt-oss 20B"));
        assert_eq!(model_title("mistral-small-3.2", true).as_deref(), Some("Mistral"));
        assert_eq!(model_title("other", true), None);
    }

    #[test]
    fn picks_a_model() {
        let model = |id: &str, status| Model { id: id.into(), status, path: None, bytes: None };
        let models = [
            model("a", Status::Downloading { done: 1, total: 2 }),
            model("b", Status::Unloaded),
            model("c", Status::Loaded),
        ];
        assert_eq!(pick_model(&models, Some("b")).unwrap().id, "b");
        assert_eq!(pick_model(&models, Some("a")).unwrap().id, "c");
        assert_eq!(pick_model(&models, Some("gone")).unwrap().id, "c");
        assert_eq!(pick_model(&models[..2], None).unwrap().id, "b");
        assert_eq!(pick_model(&models[..1], None), None);
    }

    #[test]
    fn reads_a_stream_in_any_chunks() {
        let text = "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"hm\"}}]}\n\n\
                    data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n\
                    : keep-alive\n\
                    data: {\"choices\":[{\"delta\":{\"content\":\"lo ✓\"}}]}\n\n\
                    data: {\"choices\":[{\"delta\":{}}]}\n\n\
                    data: [DONE]\n\n";
        let mut stream = Stream::default();
        let mut pieces = Vec::new();
        // Split mid-line and mid-character.
        for chunk in text.as_bytes().chunks(7) {
            pieces.extend(stream.feed(chunk));
        }
        assert_eq!(
            pieces,
            [Piece::Thinking("hm".into()), Piece::Text("Hel".into()), Piece::Text("lo ✓".into()), Piece::Done]
        );
        let mut stream = Stream::default();
        assert_eq!(
            stream.feed(b"data: {\"error\":{\"message\":\"model not found\"}}\n"),
            [Piece::Error("model not found".into())]
        );
        assert_eq!(error_message(br#"{"error":{"code":400,"message":"no model"}}"#).as_deref(), Some("no model"));
    }

    #[test]
    fn finds_the_windows_build() {
        let releases = br#"[
            {"tag_name":"v0.7.0","assets":[{"name":"nightly-tag.txt","browser_download_url":"https://x/n"}]},
            {"tag_name":"b11669","assets":[
                {"name":"llama-b11669-bin-win-cpu-x64.zip","browser_download_url":"https://x/cpu"},
                {"name":"llama-b11669-bin-win-vulkan-x64.zip","browser_download_url":"https://github.com/a/b.zip"}
            ]}
        ]"#;
        let vulkan = llama_build(releases, false).unwrap();
        assert_eq!(vulkan.version(), "b11669-vulkan");
        assert_eq!(vulkan.files, [("llama-b11669-bin-win-vulkan-x64.zip".into(), "https://github.com/a/b.zip".into())]);
        assert_eq!(split_url(&vulkan.files[0].1), Some(("github.com".into(), "/a/b.zip".into())));
        // No CUDA build there: Vulkan it is.
        assert_eq!(llama_build(releases, true).unwrap().kind, "vulkan");
        let with_cuda = br#"[{"tag_name":"b11670","assets":[
            {"name":"llama-b11670-bin-win-cuda-12.4-x64.zip","browser_download_url":"https://x/c12"},
            {"name":"llama-b11670-bin-win-cuda-13.4-x64.zip","browser_download_url":"https://x/c13"},
            {"name":"cudart-llama-bin-win-cuda-12.4-x64.zip","browser_download_url":"https://x/r12"},
            {"name":"cudart-llama-bin-win-cuda-13.4-x64.zip","browser_download_url":"https://x/r13"},
            {"name":"llama-b11670-bin-win-vulkan-x64.zip","browser_download_url":"https://x/v"}
        ]}]"#;
        let cuda = llama_build(with_cuda, true).unwrap();
        assert_eq!(cuda.version(), "b11670-cuda-vulkan");
        let urls: Vec<&str> = cuda.files.iter().map(|(_, url)| url.as_str()).collect();
        assert_eq!(urls, ["https://x/v", "https://x/c13", "https://x/r13"]);
        assert_eq!(llama_build(with_cuda, false).unwrap().files[0].1, "https://x/v");
        assert_eq!(llama_build(b"[]", true), None);
    }

    #[test]
    fn reads_devices_and_picks_gpus() {
        let text = "ggml_cuda_init: found 1 CUDA devices:\nAvailable devices:\n  CUDA0: NVIDIA GeForce RTX 5060 (8151 MiB, 7300 MiB free)\n  Vulkan0: NVIDIA GeForce RTX 5060 (8151 MiB, 7300 MiB free)\n  Vulkan1: AMD Radeon(TM) 780M Graphics (16384 MiB, 15800 MiB free)\n";
        let devices = parse_devices(text);
        assert_eq!(devices.len(), 3);
        assert_eq!(
            devices[2],
            Device { name: "Vulkan1".into(), description: "AMD Radeon(TM) 780M Graphics".into(), memory: 16384 }
        );
        let (card, chip) = pick_gpus(&devices);
        assert_eq!(card.map(|d| d.name.as_str()), Some("CUDA0"));
        assert_eq!(chip.map(|d| d.name.as_str()), Some("Vulkan1"));
        let vulkan_only = parse_devices(
            "  Vulkan0: AMD Radeon(TM) Graphics (512 MiB, 400 MiB free)\n  Vulkan1: AMD Radeon RX 7600 (8176 MiB, 8000 MiB free)",
        );
        let (card, chip) = pick_gpus(&vulkan_only);
        assert_eq!(card.map(|d| d.name.as_str()), Some("Vulkan1"));
        assert_eq!(chip.map(|d| d.name.as_str()), Some("Vulkan0"));
        assert_eq!(pick_gpus(&parse_devices("  Vulkan0: Intel(R) UHD Graphics 770 (1 MiB, 1 MiB free)")).0, None);
    }

    #[test]
    fn writes_presets() {
        let devices = parse_devices(
            "  CUDA0: NVIDIA GeForce RTX 5060 (8151 MiB, 7300 MiB free)\n  Vulkan1: AMD Radeon(TM) 780M Graphics (16384 MiB, 1 MiB free)",
        );
        let places = vec![
            ("a/Small:Q4_K_M".to_string(), Place::Chip),
            ("b/Big:Q4_K_M".to_string(), Place::Card),
            ("c/Cpu:Q4_K_M".to_string(), Place::Processor),
        ];
        assert_eq!(
            presets(&devices, &places, None, &[]),
            "version = 1\n\n[*]\nctx-size = 32768\ndevice = CUDA0\n\n[a/Small:Q4_K_M]\ndevice = Vulkan1\n\n[c/Cpu:Q4_K_M]\ndevice = none\nn-gpu-layers = 0\n"
        );
        assert_eq!(presets(&[], &places[..2], None, &[]), "version = 1\n\n[*]\nctx-size = 32768\n");
        assert_eq!(
            presets(&devices, &[], Some(("e/Embed:Q8_0", Place::Chip)), &[]),
            "version = 1\n\n[*]\nctx-size = 32768\ndevice = CUDA0\n\n[e/Embed:Q8_0]\ndevice = Vulkan1\nembeddings = true\nctx-size = 2048\n"
        );
        assert_eq!(
            presets(&devices, &[("e/Embed:Q8_0".into(), Place::Processor)], Some(("e/Embed:Q8_0", Place::Card)), &[]),
            "version = 1\n\n[*]\nctx-size = 32768\ndevice = CUDA0\n\n[e/Embed:Q8_0]\nembeddings = true\nctx-size = 2048\n"
        );
        // The card switched off (eco mode): everything that isn't on the processor goes to
        // the integrated graphics.
        let chip_only = parse_devices("  Vulkan0: AMD Radeon(TM) 780M Graphics (16384 MiB, 1 MiB free)");
        assert_eq!(
            presets(&chip_only, &places, None, &[]),
            "version = 1\n\n[*]\nctx-size = 32768\ndevice = Vulkan0\n\n[a/Small:Q4_K_M]\ndevice = Vulkan0\n\n[c/Cpu:Q4_K_M]\ndevice = none\nn-gpu-layers = 0\n"
        );
    }

    #[test]
    fn falls_back_while_the_card_is_off() {
        let both = parse_devices(
            "  CUDA0: NVIDIA GeForce RTX 5060 (8151 MiB, 7300 MiB free)\n  Vulkan1: AMD Radeon(TM) 780M Graphics (16384 MiB, 1 MiB free)",
        );
        let chip_only = parse_devices("  Vulkan0: AMD Radeon(TM) 780M Graphics (16384 MiB, 1 MiB free)");
        let card_only = parse_devices("  CUDA0: NVIDIA GeForce RTX 5060 (8151 MiB, 7300 MiB free)");
        assert_eq!(runs_on(Place::Card, &both), Some(Place::Card));
        assert_eq!(runs_on(Place::Card, &chip_only), Some(Place::Chip));
        assert_eq!(runs_on(Place::CardOnly, &both), Some(Place::Card));
        assert_eq!(runs_on(Place::CardOnly, &chip_only), None);
        assert_eq!(runs_on(Place::Chip, &card_only), Some(Place::Card));
        assert_eq!(runs_on(Place::Processor, &chip_only), Some(Place::Processor));
        assert_eq!(runs_on(Place::CardOnly, &[]), Some(Place::Card));
        assert_eq!(Place::Card.with_mode(AiGpus::Chip), Place::Chip);
        assert_eq!(Place::CardOnly.with_mode(AiGpus::Chip), Place::Chip);
        assert_eq!(Place::Chip.with_mode(AiGpus::Card), Place::Card);
        assert_eq!(Place::CardOnly.with_mode(AiGpus::Card), Place::CardOnly);
        assert_eq!(Place::Processor.with_mode(AiGpus::Chip), Place::Processor);
        assert_eq!(Place::Chip.with_mode(AiGpus::Placed), Place::Chip);
        assert_eq!(Place::parse(Place::CardOnly.key()), Place::CardOnly);
        assert_eq!(
            for_mode(&both, AiGpus::Chip),
            chip_only.iter().map(|d| Device { name: "Vulkan1".into(), ..d.clone() }).collect::<Vec<_>>()
        );
        assert_eq!(for_mode(&both, AiGpus::Placed), both);
        let listed_twice = parse_devices(
            "  CUDA0: NVIDIA GeForce RTX 5060 (8151 MiB, 7300 MiB free)\n  Vulkan0: NVIDIA GeForce RTX 5060 (8151 MiB, 7300 MiB free)\n  Vulkan1: AMD Radeon(TM) 780M Graphics (16384 MiB, 1 MiB free)",
        );
        let only: Vec<String> = for_mode(&listed_twice, AiGpus::Chip).into_iter().map(|d| d.name).collect();
        assert_eq!(only, ["Vulkan1"]);
        assert_eq!(for_mode(&card_only, AiGpus::Chip), card_only);
    }

    #[test]
    fn gives_card_models_a_twin_on_the_integrated_graphics() {
        let devices = parse_devices(
            "  CUDA0: NVIDIA GeForce RTX 5060 (8151 MiB, 7300 MiB free)\n  Vulkan0: NVIDIA GeForce RTX 5060 (8151 MiB, 7300 MiB free)\n  Vulkan1: AMD Radeon(TM) 780M Graphics (16384 MiB, 1 MiB free)",
        );
        let twins = [("u/Gemma-GGUF:Q4_K_M".to_string(), "model = D:\\m\\g.gguf".to_string())];
        assert_eq!(
            presets(&devices, &[], None, &twins),
            "version = 1\n\n[*]\nctx-size = 32768\ndevice = CUDA0\n\n[igpu--u--Gemma-GGUF--Q4_K_M]\nmodel = D:\\m\\g.gguf\ndevice = Vulkan1\n"
        );
        // No twin without both graphics.
        let chip_only = parse_devices("  Vulkan0: AMD Radeon(TM) 780M Graphics (16384 MiB, 1 MiB free)");
        assert!(!presets(&chip_only, &[], None, &twins).contains("igpu--"));
        assert!(is_twin(&twin_name("u/Gemma-GGUF:Q4_K_M")));
        assert!(!is_twin("u/Gemma-GGUF:Q4_K_M"));
        assert_eq!(cache_place("u/Gemma-GGUF:Q4_K_M"), Some(("models--u--Gemma-GGUF".into(), "q4_k_m".into())));
        assert_eq!(cache_place("local-model"), None);
    }

    #[test]
    fn reads_gpu_load_and_settles_on_busy() {
        let card = (0, 0x17B80);
        assert_eq!(
            parse_gpu_engine("pid_22116_luid_0x00000000_0x00017B80_phys_0_eng_0_engtype_3D"),
            Some((22116, card, "3D"))
        );
        assert_eq!(parse_gpu_engine("total"), None);
        let samples = [
            ("pid_22116_luid_0x00000000_0x00017B80_phys_0_eng_0_engtype_3D".to_string(), 60.0),
            ("pid_22116_luid_0x00000000_0x00017B80_phys_0_eng_5_engtype_3D".to_string(), 11.0),
            ("pid_18928_luid_0x00000000_0x00017B80_phys_0_eng_0_engtype_3D".to_string(), 3.5),
            ("pid_11804_luid_0x00000000_0x00017B80_phys_0_eng_9_engtype_Cuda".to_string(), 95.0),
            ("pid_2240_luid_0x00000000_0x00015A23_phys_0_eng_0_engtype_3D".to_string(), 40.0),
        ];
        assert_eq!(gpu_loads(&samples, card), [(22116, 71.0), (18928, 3.5)]);
        let mut busy = Busy::default();
        assert!(!busy.sample(true));
        assert!(busy.sample(true) && busy.on);
        // A dip doesn't end it; six quiet samples in a row do.
        for _ in 0..5 {
            assert!(!busy.sample(false));
        }
        assert!(!busy.sample(true));
        for _ in 0..5 {
            assert!(!busy.sample(false));
        }
        assert!(busy.sample(false) && !busy.on);
    }
}
