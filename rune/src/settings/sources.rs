//! The AI and Sources pages, as the GPUI Oryx has them: the model server, the models and where
//! they run, search by meaning, answers as you type, and the offline books answers cite.

use oryx_win::ai::{DEFAULT_INSTRUCTION, DEFAULT_SERVER, Place, STARTERS, Status, pick_gpus, pick_model};
use oryx_win::config::{AiGpus, AiLoad, AsYouType, Config};
use oryx_win::deck::{DeckItem, ItemKind};
use oryx_win::kiwix::{Source, flavour_label, size_label};
use oryx_win::meaning::{EMBEDDERS, is_embedder};
use oryx_win::sys::{ai, kiwix};
use rune::{El, FileDialogOptions, Tx, el, row};
use rune_kit::{Button, ButtonVariant, Checkbox};

use super::{CONTROL, Page, Ui};

fn setup(p: &Page) -> ai::Setup {
    ai::Setup::from(p.config())
}

pub(super) fn ai(ui: &mut Ui) -> Vec<El> {
    let info = ai::info();
    let config = ui.config().clone();
    let general = server_items(ui, &info);
    let models = installed_models(ui, &info, &config);
    let open = ui.p.show_downloads || info.models.is_empty();
    let downloads = download_items(ui, &info);
    let mut out = vec![
        ui.group(
            "",
            "Answers from a model on this PC. Type a question, then click the Ask item on the deck (or Tab to it).",
            general,
        ),
        ui.group("Models", info.problem.as_deref().filter(|_| info.running == Some(true)).unwrap_or(""), models),
    ];
    if open {
        out.push(ui.group(
            "Download a model",
            "Each of these runs whole on an 8 GB graphics card. Text only, at 4 bits.",
            downloads,
        ));
    }
    let memory = memory_items(ui, &info, &config);
    out.push(ui.group("Memory", "", memory));
    let meaning = meaning_items(ui, &info, &config);
    out.push(ui.group("Search by meaning", "A small model that finds by meaning, on this PC.", meaning));
    let as_you_type = as_you_type_items(ui, &config);
    out.push(ui.group("Answers as you type", "", as_you_type));
    let instruction = instruction_items(ui);
    out.push(ui.group("Instruction", "", instruction));
    out
}

/// The server: whether it runs, llama.cpp, its address, the models folder, when the model
/// loads, and the Ask item.
fn server_items(ui: &mut Ui, info: &ai::Info) -> Vec<El> {
    let running = match info.running {
        Some(true) => {
            "Running: models load when a question needs them. Stop closes llama-server and frees every GPU; it starts \
             again with the next question."
        }
        Some(false) if ai::stopped() => "Stopped. It starts again with the next question you ask, or Start now.",
        Some(false) => "Not running. Oryx starts llama-server with the first question.",
        None => "Looking…",
    };
    let control = match info.running {
        Some(false) => ui.button("Start now", |p, _| {
            let setup = setup(p);
            std::thread::spawn(move || {
                ai::start_now(&setup);
                ai::look(setup);
            });
        }),
        Some(true) => ui.button("Stop", |p, _| ai::stop_now(setup(p), false)),
        None => el(),
    };
    // What went wrong shows here while there are no models for it to show over.
    let problem = info.problem.as_ref().filter(|_| info.running != Some(true));
    let running = problem.map_or(running.to_string(), |problem| format!("{problem}\n{running}"));
    let state = ui.item("Server", &running, control);
    let llama_text = match (&info.busy, &info.llama) {
        (Some(busy), _) => busy.clone(),
        (None, Some(version)) => format!(
            "Oryx has llama.cpp {version}. Update gets the newest: the CUDA build on an NVIDIA card, else the Vulkan \
             one for any GPU."
        ),
        (None, None) => {
            "Oryx downloads llama.cpp from its GitHub releases: the CUDA build on an NVIDIA card (about 620 \
                         MB with its runtime), else the Vulkan one (about 40 MB). One on your PATH works too."
                .into()
        }
    };
    let get = if info.llama.is_some() { "Update llama.cpp" } else { "Get llama.cpp" };
    let llama = ui.item("llama.cpp", &llama_text, ui.button(get, |p, _| ai::install_llama(setup(p))));
    let server = ui.item(
        "Server address",
        "llama.cpp's llama-server, or Ollama (http://127.0.0.1:11434) or LM Studio (http://127.0.0.1:1234). Other \
         apps can use the same server: in Zed, add an OpenAI-compatible provider with this address and /v1 after it.",
        ui.field(
            &ui.p.server,
            "ai-server",
            DEFAULT_SERVER,
            CONTROL,
            |p| &mut p.server,
            |p| {
                let typed = p.server.text.trim().to_string();
                let typed = if typed == DEFAULT_SERVER { String::new() } else { typed };
                p.save(|c| c.set_text("aiServer", &typed));
            },
        ),
    );
    let run = ui.switch(
        "Start llama-server",
        "When nothing answers at a local address, Oryx starts its llama-server, which stays on for other apps.",
        Config::ai_run_server,
        "aiRunServer",
    );
    let folder = setup(ui.p).models_dir.display().to_string();
    let models_dir = ui.item(
        "Models folder",
        &format!(
            "{folder}\nDownloads go here, and llama-server serves every model in it. Restart the server after \
             changing it."
        ),
        row()
            .gap(8.0)
            .child(ui.button("Choose folder", |_, tx| choose_folder(tx, "Keep models here", "aiModelsDir")))
            .child(ui.button("Open", |p, _| {
                let dir = setup(p).models_dir;
                _ = std::fs::create_dir_all(&dir);
                crate::open_path(&dir);
            })),
    );
    let load = ui.pick(
        "Load the model",
        "Loading first makes the first answer quicker; a loaded model holds GPU memory.",
        &[
            (AiLoad::Ask, "With the first question"),
            (AiLoad::Show, "When the launcher opens"),
            (AiLoad::Start, "When Oryx starts"),
        ],
    );
    let show_version = ui.switch(
        "Model version on Ask",
        "A picked Ask item says which model it asks, like \"Ask Alibaba Qwen 3.5\"; off leaves out the version.",
        Config::ai_show_version,
        "aiShowVersion",
    );
    let on_deck = ui.p.deck().items.iter().any(|item| item.kind() == Some(ItemKind::Ask));
    let add = row().py(8.0).child(ui.button_off("Add Ask to the deck", on_deck, |p, _| {
        let mut deck = p.deck();
        // The automatic icon: the model maker's, with its version.
        deck.items.push(DeckItem::new(ItemKind::Ask, "Ask"));
        p.save(|c| c.set_deck(&deck));
    }));

    vec![state, llama, server, run, models_dir, load, show_version, add]
}

/// The models the server has, each with where it runs and Unload while it's loaded, and the
/// button that shows the ones to download.
fn installed_models(ui: &mut Ui, info: &ai::Info, config: &Config) -> Vec<El> {
    let mut models = main_models(ui, info, config);
    if info.models.is_empty() {
        models.push(ui.note(if info.running == Some(true) {
            "The server has no models yet: download one with +."
        } else {
            "Models show here while the server runs."
        }));
    }
    let keep = setup(ui.p);
    for model in info.models.iter().filter(|m| !is_embedder(&m.id)) {
        let memory = model.memory().map(|m| format!("needs {m} · ")).unwrap_or_default();
        let held = matches!(model.status, Status::Loaded | Status::Loading | Status::Sleeping);
        // Where it runs, while it holds memory there.
        let on = match keep.keep.runs_on(&model.id, &info.devices) {
            _ if !held || info.devices.is_empty() => "",
            Some(Place::Card | Place::CardOnly) => " on the graphics card",
            Some(Place::Chip) => " on the integrated graphics",
            Some(Place::Processor) => " on the processor",
            None => "",
        };
        let words = format!("{memory}{}{on}\n{}", model.status.label(), model.id);
        let id = model.id.clone();
        let control = if held { ui.button("Unload", move |p, _| ai::unload_model(setup(p), id.clone())) } else { el() };
        models.push(ui.item(&ai::short_name(&model.id), &words, control));
    }
    let open = ui.p.show_downloads || info.models.is_empty();
    models.push(row().py(8.0).child(
        ui.button(if open { "− Hide models to download" } else { "+ Download more models" }, |p, _| {
            p.show_downloads = !p.show_downloads
        }),
    ));
    models
}

/// The starter models not downloaded yet, and a box for any other.
fn download_items(ui: &mut Ui, info: &ai::Info) -> Vec<El> {
    let mut downloads = Vec::new();
    for starter in STARTERS.iter().filter(|s| !info.models.iter().any(|m| m.id == s.name)) {
        let name = starter.name;
        downloads.push(ui.item(
            starter.label,
            &format!("Needs {} of GPU memory\n{}", starter.vram, starter.name),
            ui.button(&format!("Download {} · needs {} GPU", starter.size, starter.vram), move |p, _| {
                ai::download_model(setup(p), name.to_string())
            }),
        ));
    }
    downloads.push(
        ui.item(
            "Another model",
            "A Hugging Face GGUF name like unsloth/Qwen3-8B-GGUF:Q4_K_M, then Download.",
            row()
                .gap(8.0)
                .child(ui.field(
                    &ui.p.model_draft,
                    "model-draft",
                    "owner/name-GGUF:Q4_K_M",
                    260.0,
                    |p| &mut p.model_draft,
                    |_| {},
                ))
                .child(ui.button("Download", |p, _| {
                    let name = p.model_draft.text.trim().to_string();
                    if !name.is_empty() {
                        ai::download_model(setup(p), name);
                    }
                })),
        ),
    );

    downloads
}

/// The instruction told to the model before every question.
fn instruction_items(ui: &mut Ui) -> Vec<El> {
    let instruction_on = ui.switch(
        "Instruction",
        "Told to the model before every question. Off sends just the question.",
        Config::ai_instruction_on,
        "aiInstructionOn",
    );
    let instruction = ui.item(
        "Instruction text",
        "Empty goes back to the default.",
        ui.field(
            &ui.p.instruction,
            "ai-instruction",
            "The default instruction",
            420.0,
            |p| &mut p.instruction,
            |p| {
                let typed = p.instruction.text.clone();
                let typed = if typed.trim() == DEFAULT_INSTRUCTION { String::new() } else { typed };
                p.save(|c| c.set_text("aiInstruction", &typed));
            },
        ),
    );
    vec![instruction_on, instruction]
}

/// The two models that answer, the popup's and the answer window's, each with the graphics it
/// runs on.
fn main_models(ui: &mut Ui, info: &ai::Info, config: &Config) -> Vec<El> {
    let models: Vec<(String, String)> = info
        .models
        .iter()
        .filter(|m| m.status.usable() && !is_embedder(&m.id))
        .map(|m| (m.id.clone(), ai::short_name(&m.id)))
        .collect();
    let (card, chip) = pick_gpus(&info.devices);
    let mut places = vec![
        ("".to_string(), "Graphics card; integrated graphics when it's off or busy".to_string()),
        ("gpu-only".to_string(), "Graphics card only".to_string()),
        ("igpu".to_string(), "Integrated graphics".to_string()),
        ("cpu".to_string(), "Processor".to_string()),
    ];
    if let Some(card) = card {
        places[1].1 = format!("Graphics card only ({})", card.description);
    }
    if let Some(chip) = chip {
        places[2].1 = format!("Integrated graphics ({})", chip.description);
    } else if !info.vulkan {
        places[2].1 = "Integrated graphics (needs Update llama.cpp)".into();
    }
    let popup_model = |c: &Config| c.ai_quick_model().or_else(|| c.ai_model()).unwrap_or_default();
    let window_model = |c: &Config| c.ai_model().unwrap_or_default();
    let devices = info.devices.clone();
    let place_words = |model: &str| {
        let setup = ai::Setup::from(config);
        let card_off = !devices.is_empty() && pick_gpus(&devices).0.is_none();
        let now = match setup.keep.runs_on(model, &devices) {
            _ if devices.is_empty() || model.is_empty() => String::new(),
            None => "Won't answer now: the graphics card is off. ".into(),
            Some(Place::Card) if config.ai_place(model) == Place::Card && ai::card_busy().is_some() => format!(
                "Answers from the integrated graphics now: the graphics card is busy with {}. ",
                ai::card_busy().unwrap_or_default()
            ),
            Some(Place::Chip) if card_off => "Runs on the integrated graphics now: the graphics card is off. ".into(),
            Some(Place::Chip) if config.ai_gpus() == AiGpus::Chip => {
                "Runs on the integrated graphics now, as Run models on says. ".into()
            }
            Some(Place::Card) if config.ai_gpus() == AiGpus::Card && config.ai_place(model) == Place::Chip => {
                "Runs on the graphics card now, as Run models on says. ".into()
            }
            _ => String::new(),
        };
        format!(
            "{now}Graphics card only never falls back to the integrated graphics, for a big model that would crawl \
             there. A model picked for both uses one place."
        )
    };
    let mut out = Vec::new();
    // With none picked, the one the server's list gives a question.
    let automatic = pick_model(&info.models, None).map(|m| m.id.clone()).unwrap_or_default();
    type ModelOf = fn(&Config) -> String;
    let sets: [(&str, &str, &str, ModelOf, &'static str); 2] = [
        (
            "Popup",
            "Popup runs on",
            "Answers under the launcher: as you type, and Ask items when you Tab to them, unless an item picks its own.",
            popup_model,
            "aiQuickModel",
        ),
        (
            "Answer window",
            "Answer window runs on",
            "Answers in the answer window (Ctrl+Return), with follow-ups and Deep answers.",
            window_model,
            "aiModel",
        ),
    ];
    for (title, place_title, description, get, key) in sets {
        let picked = get(config);
        let model = if picked.is_empty() { automatic.clone() } else { picked };
        let control = ui.dropdown(key, models.clone(), &model, move |p, v| p.save(|c| c.set_text(key, v)));
        out.push(ui.item(title, description, control));
        let words = place_words(&model);
        let place = config.ai_place(&model).key();
        // With no model there's nothing to place.
        let control = if model.is_empty() {
            ui.note("Get a model first")
        } else {
            ui.dropdown(&format!("{key}-place"), places.clone(), place, move |p, v| {
                p.save(|c| c.set_ai_place(&model, Place::parse(v)));
                ai::apply_places(setup(p));
            })
        };
        out.push(ui.item(place_title, &words, control));
    }
    out
}

/// How many models stay loaded, how much graphics memory stays free, when an unused model
/// sleeps, and what passes from one model to the next.
fn memory_items(ui: &mut Ui, info: &ai::Info, config: &Config) -> Vec<El> {
    let (card, chip) = pick_gpus(&info.devices);
    let found = match (card, chip) {
        _ if info.devices.is_empty() => "Shows once llama.cpp is here.".to_string(),
        (Some(card), Some(chip)) => {
            format!("Graphics card: {}\nIntegrated graphics: {}", card.description, chip.description)
        }
        (Some(card), None) if info.vulkan => {
            format!("Graphics card: {}\nNo integrated graphics found.", card.description)
        }
        (Some(card), None) => format!(
            "Graphics card: {}\nUpdate llama.cpp to run models on the integrated graphics too.",
            card.description
        ),
        (None, Some(chip)) => format!(
            "Integrated graphics: {}\nNo graphics card now (off, as in eco mode): models run on the integrated \
             graphics, except those set to the graphics card only.",
            chip.description
        ),
        (None, None) => "No graphics found: models run on the processor.".to_string(),
    };
    let devices = ui.note(&found);
    let gpus = ui.pick_then(
        "Run models on",
        "Integrated graphics for all keeps the graphics card free, even models set to it only; models set to the \
         processor stay there. Changing it closes llama-server at once, freeing the graphics it used; the next \
         question starts it again.",
        &[
            (AiGpus::Placed, "Where each model is set"),
            (AiGpus::Card, "Graphics card for all"),
            (AiGpus::Chip, "Integrated graphics for all"),
        ],
        |p| ai::apply_places(setup(p)),
    );
    let busy = ui.number_choice(
        "Graphics card is busy from",
        "When a game or another app loads the graphics card this much, in a window or full screen, the card's models \
         are unloaded and answers come from the integrated graphics until it lets go. Not for models set to the \
         graphics card only.",
        "aiBusyLoad",
        &[("0", "Never"), ("15", "15% load"), ("30", "30% load"), ("50", "50% load"), ("70", "70% load")],
        config.ai_busy_load(),
    );
    let max = ui.number_choice(
        "Models loaded at once",
        "Loading one more unloads the one used least lately.",
        "aiModelsMax",
        &[("1", "1"), ("2", "2"), ("3", "3"), ("4", "4")],
        config.ai_models_max(),
    );
    let margin = ui.number_choice(
        "Keep free on the graphics card",
        "Before a model loads, models used least lately are unloaded until this much stays free for the desktop and \
         games.",
        "aiMemoryMargin",
        &[("1024", "1 GB"), ("2048", "2 GB"), ("3072", "3 GB"), ("4096", "4 GB"), ("6144", "6 GB")],
        config.ai_memory_margin(),
    );
    let sleep = ui.number_choice(
        "Put an unused model to sleep after",
        "Sleeping gives back its memory; the next question wakes it. A game on the graphics card unloads its models \
         either way.",
        "aiSleepMinutes",
        &[("5", "5 minutes"), ("15", "15 minutes"), ("60", "1 hour"), ("0", "Never")],
        config.ai_sleep_minutes(),
    );
    let pass = ui.switch(
        "Pass the answer on",
        "Tab from one Ask item to another, or from the answer as you type to an Ask item, and the next model gets the \
         answer so far to check and build on.",
        Config::ai_pass_answer,
        "aiPassAnswer",
    );
    vec![devices, gpus, busy, max, margin, sleep, pass]
}

/// Search by meaning: its model, where it runs, and what it finds.
fn meaning_items(ui: &mut Ui, info: &ai::Info, config: &Config) -> Vec<El> {
    let has = |id: &str| info.models.iter().any(|m| m.id == id && m.status.usable());
    let mut models: Vec<(String, String)> = EMBEDDERS
        .iter()
        .map(|e| {
            let label = if has(e.id) { e.label.to_string() } else { format!("{} · download {}", e.label, e.size) };
            (e.id.to_string(), label)
        })
        .collect();
    for model in info.models.iter().filter(|m| is_embedder(&m.id) && !EMBEDDERS.iter().any(|e| e.id == m.id)) {
        models.push((model.id.clone(), ai::short_name(&model.id)));
    }
    let running = info.running == Some(true);
    let id = config.meaning_model();
    let found = info.models.iter().find(|m| m.id == id);
    let words = match found.map(|m| &m.status) {
        Some(status) if status.usable() => "Downloaded.".to_string(),
        Some(status @ Status::Downloading { .. }) => format!("Downloading: {}.", status.label()),
        _ if running => "Not downloaded yet.".to_string(),
        _ => "Downloads once the model server runs.".to_string(),
    };
    let state = if found.is_none() && running {
        ui.item(&words, "", ui.button("Download", |p, _| ai::download_model(setup(p), p.config().meaning_model())))
    } else {
        ui.note(&words)
    };
    let control = ui.dropdown("meaningModel", models, &id, move |p, v| {
        p.save(|c| c.set_text("meaningModel", v));
        if running && !ai::has_model(v) {
            ai::download_model(setup(p), v.to_string());
        }
    });
    let model = ui.item(
        "Model",
        "Turns text into its meaning. Small: it runs beside the answer models and doesn't count among them.",
        control,
    );
    let (card, chip) = pick_gpus(&info.devices);
    let card = card.map_or("Graphics card".to_string(), |c| format!("Graphics card ({})", c.description));
    let chip = chip.map_or("Integrated graphics".to_string(), |c| format!("Integrated graphics ({})", c.description));
    let now = match config.meaning_place() {
        Place::Card | Place::CardOnly => "gpu",
        Place::Chip => "igpu",
        Place::Processor => "cpu",
    };
    let control = ui.dropdown(
        "meaningPlace",
        vec![("igpu".into(), chip), ("gpu".into(), card), ("cpu".into(), "Processor".into())],
        now,
        |p, v| {
            p.save(|c| c.set_text("meaningPlace", v));
            ai::apply_places(setup(p));
        },
    );
    let place = ui.item("Runs on", "The model server starts again with the next question.", control);
    vec![
        state,
        model,
        place,
        ui.switch(
            "Better offline answers",
            "Picks the passages from your sources that mean what you asked, not just those with its words.",
            Config::meaning_sources,
            "meaningSources",
        ),
        ui.switch(
            "Apps and Settings pages",
            "Finds them by what you mean too, like \"change screen resolution\" for Display, under the matches.",
            Config::meaning_apps,
            "meaningApps",
        ),
    ]
}

/// When and how the launcher answers while a question is typed.
fn as_you_type_items(ui: &mut Ui, config: &Config) -> Vec<El> {
    let mode = ui.pick(
        "Answers as you type",
        "A panel under the launcher when typing pauses. Tab to an Ask item to have it answer there instead; \
         Ctrl+Return opens the answer page.",
        &[
            (AsYouType::Answer, "A short answer from the model"),
            (AsYouType::Cited, "Passages from your sources, then a short answer only from them"),
            (AsYouType::Sources, "Passages from your sources only"),
            (AsYouType::Off, "Off: only on request"),
        ],
    );
    let words = ui.choice(
        "Answer from",
        "Shorter text isn't answered, unless it ends with a question mark.",
        "aiMinWords",
        &[("1", "1 word"), ("2", "2 words"), ("3", "3 words"), ("4", "4 words"), ("5", "5 words"), ("6", "6 words")],
        &config.ai_min_words().to_string(),
        |p, v| {
            let words = v.parse().unwrap_or(2);
            p.save(|c| c.set_ai_min_words(words));
        },
    );
    let no_matches = ui.switch(
        "Only when no program matches",
        "Text that finds a program, like \"visual studio\", opens it instead of being answered.",
        Config::ai_only_without_matches,
        "aiOnlyWithoutMatches",
    );
    let wait = ui.number_choice(
        "Wait on Tab before an assistant answers",
        "How long Tab stays on an assistant before it starts answering, so tabbing past it doesn't run its model. \
         Website pages show at once.",
        "askDelay",
        &[
            ("0", "No wait"),
            ("200", "0.2 seconds"),
            ("400", "0.4 seconds"),
            ("700", "0.7 seconds"),
            ("1000", "1 second"),
            ("1500", "1.5 seconds"),
        ],
        config.ask_delay(),
    );
    vec![mode, words, no_matches, wait]
}

/// Asks for a folder and saves it as the setting `key`.
fn choose_folder(tx: &mut Tx, title: &str, key: &'static str) {
    let options = FileDialogOptions { title: title.into(), ..Default::default() };
    tx.open_folder(options, move |p: &mut Page, result, _| {
        if let Ok(Some(path)) = result {
            p.save(|c| c.set_text(key, &path.to_string_lossy()));
        }
    });
}

fn edit_sources(p: &mut Page, f: impl FnOnce(&mut Vec<Source>)) {
    let mut list = p.config().sources();
    f(&mut list);
    p.save(|c| c.set_sources(&list));
}

/// 19191219 → "19,191,219".
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Asks for .zim files and adds them to the sources, on.
fn choose_zim_files(tx: &mut Tx) {
    let options =
        FileDialogOptions { title: "Add as source".into(), ..Default::default() }.filter("Kiwix books", &["zim"]);
    tx.open_files(options, |p: &mut Page, result, _| {
        let Ok(Some(paths)) = result else { return };
        edit_sources(p, |list| {
            for path in paths {
                let file = path.to_string_lossy().to_string();
                if file.to_lowercase().ends_with(".zim") && !list.iter().any(|s| s.file.eq_ignore_ascii_case(&file)) {
                    list.push(Source { file, on: true, url: String::new(), size: 0 });
                }
            }
        })
    });
}

pub(super) fn sources(ui: &mut Ui) -> Vec<El> {
    let state = kiwix::state();
    let config = ui.config().clone();
    let sources = config.sources();
    let first = setup_items(ui, &state, &config);
    let yours = your_sources(ui, &state, &sources);
    let catalog = catalog_items(ui, &state, &config, &sources);
    let about = "Answers search these offline books first and cite them like [1]; clicking a source opens the article. \
                 Without sources the model answers from what it knows. The books come from the Kiwix library: \
                 Wikipedia, medicine, dictionaries, recipes, Q&A sites and more.";
    let first_words = state.problem.clone().unwrap_or_else(|| about.to_string());
    vec![
        ui.group("", &first_words, first),
        ui.group("Your sources", "Searched in this order; the first one leads.", yours),
        ui.group("Get sources", "", catalog),
    ]
}

/// kiwix-tools, the sources folder, and whether answers use the sources.
fn setup_items(ui: &mut Ui, state: &kiwix::State, config: &Config) -> Vec<El> {
    let tools_text = match (&state.busy, &state.tools) {
        (Some(busy), _) => busy.clone(),
        (None, Some(version)) => format!("Oryx has kiwix-tools {version}, which searches the books on this PC."),
        (None, None) => "Oryx downloads kiwix-tools (about 18 MB) from kiwix.org to search the books.".into(),
    };
    let get = if state.tools.is_some() { "Update kiwix-tools" } else { "Get kiwix-tools" };
    let tools = ui.item("kiwix-tools", &tools_text, ui.button(get, |_, _| kiwix::install_tools()));
    let folder = kiwix::sources_dir(config).display().to_string();
    let dir = ui.item(
        "Sources folder",
        &format!("{folder}\nDownloads go here."),
        row()
            .gap(8.0)
            .child(ui.button("Choose folder", |_, tx| choose_folder(tx, "Keep sources here", "sourcesDir")))
            .child(ui.button("Open", |p, _| {
                let dir = kiwix::sources_dir(p.config());
                _ = std::fs::create_dir_all(&dir);
                crate::open_path(&dir);
            })),
    );
    let use_sources = ui.switch(
        "Use sources for answers",
        "Ask items search the sources that are on and cite them. Off: the model answers alone. Each Ask item can \
         change this.",
        Config::ai_use_sources,
        "aiUseSources",
    );
    let only_sources = ui.switch_with(
        "Only answer from sources",
        "Off: when the sources don't have it, the model answers from what it knows, marked as unchecked. On: it says \
         the sources don't cover it.",
        !config.ai_from_memory(),
        |p, on| p.save(|c| c.set_flag("aiFromMemory", !on)),
    );

    vec![tools, dir, use_sources, only_sources]
}

/// The sources on the list, in the order they're searched, each with how it is and its controls.
fn your_sources(ui: &mut Ui, state: &kiwix::State, sources: &[Source]) -> Vec<El> {
    let k = ui.k;
    let count = sources.len();
    let mut yours = Vec::new();
    if sources.is_empty() {
        yours.push(ui.note("No sources yet: download one below, or add a .zim file you have."));
    }
    for (index, source) in sources.iter().enumerate() {
        let path = std::path::Path::new(&source.file);
        let download = state.downloads.iter().find(|(p, _, _)| *p == source.file);
        let status = if let Some((_, done, total)) = download {
            let percent = if *total > 0 { done * 100 / total } else { 0 };
            format!("Downloading: {percent}%, {} of {}", size_label(*done), size_label(*total))
        } else if let Ok(meta) = std::fs::metadata(path) {
            format!("{} · {}", size_label(meta.len()), if source.on { "used for answers" } else { "off" })
        } else if let Some(have) = kiwix::part_size(path) {
            format!("Download stopped at {}; Resume goes on from there", size_label(have))
        } else {
            "The file isn't there".into()
        };
        let stopped = download.is_none() && !path.is_file() && kiwix::part_size(path).is_some();
        let whole = path.is_file();
        let on = source.on;
        let mut controls = row().gap(4.0).items_center();
        if stopped {
            let resume = source.clone();
            controls =
                controls.child(ui.button("Resume", move |_, _| kiwix::resume_downloads(std::slice::from_ref(&resume))));
        }
        controls = controls
            .child(
                Checkbox::new(on)
                    .label("On")
                    .on_toggle(move |p: &mut Page| edit_sources(p, |list| list[index].on = !on))
                    .build(k),
            )
            .child(
                Button::new("↑")
                    .variant(ButtonVariant::Ghost)
                    .help("Search it before the ones above")
                    .disabled(index == 0)
                    .on_press(move |p: &mut Page| edit_sources(p, |list| list.swap(index, index - 1)))
                    .build(k),
            )
            .child(
                Button::new("↓")
                    .variant(ButtonVariant::Ghost)
                    .help("Search it after the ones below")
                    .disabled(index + 1 == count)
                    .on_press(move |p: &mut Page| edit_sources(p, |list| list.swap(index, index + 1)))
                    .build(k),
            )
            .child(
                Button::new("Remove")
                    .variant(ButtonVariant::Ghost)
                    .help(if whole {
                        "Takes it off the list; the file stays"
                    } else {
                        "Stops the download and deletes the unfinished file"
                    })
                    .on_press(move |p: &mut Page| {
                        edit_sources(p, |list| {
                            let removed = list.remove(index);
                            kiwix::forget(&removed.file);
                        })
                    })
                    .build(k),
            );
        yours.push(ui.item(&source.book(), &format!("{status}\n{}", source.file), controls));
    }
    yours.push(row().py(8.0).child(ui.button("Add a .zim file", |_, tx| choose_zim_files(tx))));

    yours
}

/// The Kiwix library search: its box, language and button, and the books it found.
fn catalog_items(ui: &mut Ui, state: &kiwix::State, config: &Config, sources: &[Source]) -> Vec<El> {
    let search_box = ui.item(
        "Search the Kiwix library",
        "Like wikipedia, medicine, dictionary, cooking, stack exchange. Empty lists the newest.",
        ui.field(&ui.p.source_query, "source-query", "wikipedia", CONTROL, |p| &mut p.source_query, |_| {}),
    );
    let lang = ui.p.source_lang.clone();
    let language = ui.choice(
        "Language",
        "",
        "source-lang",
        &[
            ("eng", "English"),
            ("ita", "Italian"),
            ("ukr", "Ukrainian"),
            ("rus", "Russian"),
            ("deu", "German"),
            ("fra", "French"),
            ("spa", "Spanish"),
            ("", "Any language"),
        ],
        &lang,
        |p, v| p.source_lang = v.to_string(),
    );
    let search = row().py(8.0).child(ui.button_off(
        if state.searching { "Searching…" } else { "Search" },
        state.searching,
        |p, _| kiwix::search_catalog(p.source_query.text.trim().to_string(), p.source_lang.clone()),
    ));
    let mut catalog = vec![search_box, language, search];
    if let Some((query, books, total)) = &state.catalog {
        catalog.push(ui.note(&if books.is_empty() {
            format!("Nothing found for \"{query}\".")
        } else {
            format!("{total} found; showing {}.", books.len())
        }));
        let dir = kiwix::sources_dir(config);
        for book in books {
            let to = dir.join(book.file_name());
            let to_text = to.to_string_lossy().to_string();
            let have = sources.iter().any(|s| s.file.eq_ignore_ascii_case(&to_text)) || to.is_file();
            let flavour = flavour_label(&book.flavour);
            let title = if flavour.is_empty() { book.title.clone() } else { format!("{} ({flavour})", book.title) };
            let label = if have { "Added".to_string() } else { format!("Download {}", book.size()) };
            let book_owned = book.clone();
            let get = ui.button_off(&label, have, move |p, _| {
                let file = to.to_string_lossy().to_string();
                let book = book_owned.clone();
                edit_sources(p, |list| {
                    if !list.iter().any(|s| s.file.eq_ignore_ascii_case(&file)) {
                        list.push(Source { file: file.clone(), on: true, url: book.url.clone(), size: book.bytes });
                    }
                });
                kiwix::download(book.title.clone(), book.url.clone(), book.bytes, to.clone());
            });
            let words = format!(
                "{} · {} articles · {}\n{}",
                book.summary,
                thousands(book.articles),
                book.date,
                book.file_name()
            );
            catalog.push(ui.item(&title, &words, get));
        }
    }
    catalog
}
