//! Settings → AI: the model server, llama.cpp, the models and what they're used for.

use super::*;

impl SettingsWindow {
    pub(super) fn ai_page(&self, view: &View, cx: &App) -> SettingPage {
        let info = ai::info();
        let [state, llama, server] = server_items(&info);
        let [models_dir, run, load, show_version, add] = setup_items(cx);
        let mut models = main_model_items(&info, &Store::get(cx).config);
        if info.models.is_empty() {
            let text = if info.running == Some(true) {
                "The server has no models yet: download one with +."
            } else {
                "Models show here while the server runs."
            };
            models.push(SettingItem::render(move |_, _, cx| {
                div().text_sm().text_color(cx.theme().muted_foreground).child(text)
            }));
        }
        models.extend(installed_model_items(&info, cx));
        let open = self.show_downloads || info.models.is_empty();
        models.push(downloads_toggle(view, open));
        let downloads = download_items(view, &info);
        let mut models_group = SettingGroup::new().title("Models").items(models);
        if let Some(problem) = info.problem.clone() {
            models_group = models_group.description(problem);
        }
        let downloads = SettingGroup::new()
            .title("Download a model")
            .description("Each of these runs whole on an 8 GB graphics card. Text only, at 4 bits.")
            .items(downloads);
        let page = SettingPage::new("AI")
            .group(
                SettingGroup::new()
                    .description(
                        "Answers from a model on this PC. Type a question, then click the Ask item on the deck (or Tab to it).",
                    )
                    .items([state, llama, server, run, models_dir, load, show_version, add]),
            )
            .group(models_group);
        let page = if open { page.group(downloads) } else { page };
        page.group(SettingGroup::new().title("Memory").items(memory_items(&info)))
            .group(
                SettingGroup::new()
                    .title("Search by meaning")
                    .description("A small model that finds by meaning, on this PC.")
                    .items(meaning_items(&info)),
            )
            .group(SettingGroup::new().title("Answers as you type").items(as_you_type_items()))
            .group(SettingGroup::new().title("Instruction").items(instruction_items()))
    }
}

/// When and how the launcher answers while a question is typed.
pub(super) fn as_you_type_items() -> Vec<SettingItem> {
    let mode = SettingItem::new(
        "Answers as you type",
        SettingField::dropdown(
            options([
                ("answer", "A short answer from the model"),
                ("cited", "Passages from your sources, then a short answer only from them"),
                ("sources", "Passages from your sources only"),
                ("off", "Off: only on request"),
            ]),
            |cx: &App| Store::get(cx).config.ai_as_you_type().to_string().into(),
            |value: SharedString, cx: &mut App| {
                save(cx, |config| config.set_text("aiAsYouType", if value == "answer" { "" } else { &value }))
            },
        ),
    )
    .description(
        "A panel under the launcher when typing pauses. Tab to an Ask item to have it answer there instead; Ctrl+Return opens the answer page.",
    );
    let words = SettingItem::new(
        "Answer from",
        SettingField::dropdown(
            options([
                ("1", "1 word"),
                ("2", "2 words"),
                ("3", "3 words"),
                ("4", "4 words"),
                ("5", "5 words"),
                ("6", "6 words"),
            ]),
            |cx: &App| Store::get(cx).config.ai_min_words().to_string().into(),
            |value: SharedString, cx: &mut App| {
                let words = value.parse().unwrap_or(2);
                save(cx, |config| config.set_ai_min_words(words))
            },
        ),
    )
    .description("Shorter text isn't answered, unless it ends with a question mark.");
    let no_matches = switch(
        "Only when no program matches",
        "Text that finds a program, like \"visual studio\", opens it instead of being answered.",
        Config::ai_only_without_matches,
        "aiOnlyWithoutMatches",
    );
    let wait = SettingItem::new(
        "Wait on Tab before an assistant answers",
        SettingField::dropdown(
            options([
                ("0", "No wait"),
                ("200", "0.2 seconds"),
                ("400", "0.4 seconds"),
                ("700", "0.7 seconds"),
                ("1000", "1 second"),
                ("1500", "1.5 seconds"),
            ]),
            |cx: &App| Store::get(cx).config.ask_delay().to_string().into(),
            |value: SharedString, cx: &mut App| {
                if let Ok(ms) = value.parse() {
                    save(cx, |config| config.set_number("askDelay", ms));
                }
            },
        ),
    )
    .description(
        "How long Tab stays on an assistant before it starts answering, so tabbing past it doesn't run its model. Website pages show at once.",
    );
    vec![mode, words, no_matches, wait]
}

/// How many models stay loaded, how much graphics memory stays free, when an unused model
/// sleeps, and what passes from one model to the next.
pub(super) fn memory_items(info: &ai::Info) -> Vec<SettingItem> {
    let number = |title: &'static str,
                  key: &'static str,
                  pairs: &'static [(&'static str, &'static str)],
                  get: fn(&Config) -> u64| {
        SettingItem::new(
            title,
            SettingField::dropdown(
                options(pairs.iter().copied()),
                move |cx: &App| get(&Store::get(cx).config).to_string().into(),
                move |value: SharedString, cx: &mut App| {
                    if let Ok(value) = value.parse() {
                        save(cx, |config| config.set_number(key, value));
                    }
                },
            ),
        )
    };
    let max = number(
        "Models loaded at once",
        "aiModelsMax",
        &[("1", "1"), ("2", "2"), ("3", "3"), ("4", "4")],
        Config::ai_models_max,
    )
    .description("Loading one more unloads the one used least lately.");
    let margin = number(
        "Keep free on the graphics card",
        "aiMemoryMargin",
        &[("1024", "1 GB"), ("2048", "2 GB"), ("3072", "3 GB"), ("4096", "4 GB"), ("6144", "6 GB")],
        Config::ai_memory_margin,
    )
    .description("Before a model loads, models used least lately are unloaded until this much stays free for the desktop and games.");
    let sleep = number(
        "Put an unused model to sleep after",
        "aiSleepMinutes",
        &[("5", "5 minutes"), ("15", "15 minutes"), ("60", "1 hour"), ("0", "Never")],
        Config::ai_sleep_minutes,
    )
    .description("Sleeping gives back its memory; the next question wakes it. A game on the graphics card unloads its models either way.");
    let pass = switch(
        "Pass the answer on",
        "Tab from one Ask item to another, or from the answer as you type to an Ask item, and the next model gets the answer so far to check and build on.",
        Config::ai_pass_answer,
        "aiPassAnswer",
    );
    let (card, chip) = oryx_win::ai::pick_gpus(&info.devices);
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
            "Integrated graphics: {}\nNo graphics card now (off, as in eco mode): models run on the integrated graphics, except those set to the graphics card only.",
            chip.description
        ),
        (None, None) => "No graphics found: models run on the processor.".to_string(),
    };
    let devices = SettingItem::render(move |_, _, cx| {
        div().text_sm().text_color(cx.theme().muted_foreground).child(found.clone())
    });
    let gpus = SettingItem::new(
        "Run models on",
        SettingField::dropdown(
            options([
                ("", "Where each model is set"),
                ("gpu", "Graphics card for all"),
                ("igpu", "Integrated graphics for all"),
            ]),
            |cx: &App| Store::get(cx).config.ai_gpus().to_string().into(),
            |value: SharedString, cx: &mut App| {
                save(cx, |config| config.set_text("aiGpus", &value));
                ai::apply_places(ai::Setup::from(&Store::get(cx).config));
            },
        ),
    )
    .description(
        "Integrated graphics for all keeps the graphics card free, even models set to it only; models set to the processor stay there. \
         Changing it closes llama-server at once, freeing the graphics it used; the next question starts it again.",
    );
    let busy = number(
        "Graphics card is busy from",
        "aiBusyLoad",
        &[("0", "Never"), ("15", "15% load"), ("30", "30% load"), ("50", "50% load"), ("70", "70% load")],
        Config::ai_busy_load,
    )
    .description(
        "When a game or another app loads the graphics card this much, in a window or full screen, the card's models are unloaded \
         and answers come from the integrated graphics until it lets go. Not for models set to the graphics card only.",
    );
    vec![devices, gpus, busy, max, margin, sleep, pass]
}

/// The two models that answer, the popup's and the answer window's, each with the graphics
/// it runs on.
pub(super) fn main_model_items(info: &ai::Info, config: &Config) -> Vec<SettingItem> {
    let models: Vec<(SharedString, SharedString)> = info
        .models
        .iter()
        .filter(|m| m.status.usable() && !oryx_win::meaning::is_embedder(&m.id))
        .map(|m| (m.id.clone().into(), ai::short_name(&m.id).into()))
        .collect();
    let (card, chip) = oryx_win::ai::pick_gpus(&info.devices);
    let mut places = vec![
        ("", "Graphics card; integrated graphics when it's off or busy".to_string()),
        ("gpu-only", "Graphics card only".to_string()),
        ("igpu", "Integrated graphics".to_string()),
        ("cpu", "Processor".to_string()),
    ];
    if let Some(card) = card {
        places[1].1 = format!("Graphics card only ({})", card.description);
    }
    if let Some(chip) = chip {
        places[2].1 = format!("Integrated graphics ({})", chip.description);
    } else if !info.vulkan {
        places[2].1 = "Integrated graphics (needs Update llama.cpp)".into();
    }
    let devices = info.devices.clone();
    let places: Vec<(SharedString, SharedString)> =
        places.into_iter().map(|(k, l)| (SharedString::from(k), SharedString::from(l))).collect();
    let popup_model = |config: &Config| config.ai_quick_model().or_else(|| config.ai_model()).unwrap_or_default();
    let window_model = |config: &Config| config.ai_model().unwrap_or_default();
    let model_pick = |title: &'static str, description: &'static str, get: fn(&Config) -> String, key: &'static str| {
        SettingItem::new(
            title,
            SettingField::dropdown(
                models.clone(),
                move |cx: &App| get(&Store::get(cx).config).into(),
                move |value: SharedString, cx: &mut App| save(cx, |config| config.set_text(key, &value)),
            ),
        )
        .description(description)
    };
    let place_pick = |title: &'static str, get: fn(&Config) -> String, config: &Config| {
        use oryx_win::ai::Place;
        let setup = ai::Setup::from(config);
        let model = get(config);
        let card_off = !devices.is_empty() && oryx_win::ai::pick_gpus(&devices).0.is_none();
        let now = match setup.keep.runs_on(&model, &devices) {
            _ if devices.is_empty() || model.is_empty() => String::new(),
            None => "Won't answer now: the graphics card is off. ".into(),
            Some(Place::Card) if config.ai_place(&model) == Place::Card && ai::card_busy().is_some() => format!(
                "Answers from the integrated graphics now: the graphics card is busy with {}. ",
                ai::card_busy().unwrap_or_default()
            ),
            Some(Place::Chip) if card_off => "Runs on the integrated graphics now: the graphics card is off. ".into(),
            Some(Place::Chip) if config.ai_gpus() == "igpu" => {
                "Runs on the integrated graphics now, as Run models on says. ".into()
            }
            Some(Place::Card) if config.ai_gpus() == "gpu" && config.ai_place(&model) == Place::Chip => {
                "Runs on the graphics card now, as Run models on says. ".into()
            }
            _ => String::new(),
        };
        SettingItem::new(
            title,
            SettingField::dropdown(
                places.clone(),
                move |cx: &App| {
                    let config = &Store::get(cx).config;
                    config.ai_place(&get(config)).key().into()
                },
                move |value: SharedString, cx: &mut App| {
                    let model = get(&Store::get(cx).config);
                    if !model.is_empty() {
                        save(cx, |config| config.set_ai_place(&model, Place::parse(&value)));
                        ai::apply_places(ai::Setup::from(&Store::get(cx).config));
                    }
                },
            ),
        )
        .description(SharedString::from(format!(
            "{now}Graphics card only never falls back to the integrated graphics, for a big model that would crawl there. A model picked for both uses one place."
        )))
    };
    vec![
        model_pick(
            "Popup",
            "Answers under the launcher: as you type, and Ask items when you Tab to them, unless an item picks its own.",
            popup_model,
            "aiQuickModel",
        ),
        place_pick("Popup runs on", popup_model, config),
        model_pick(
            "Answer window",
            "Answers in the answer window (Ctrl+Return), with follow-ups and Deep answers.",
            window_model,
            "aiModel",
        ),
        place_pick("Answer window runs on", window_model, config),
    ]
}

/// Search by meaning: its model, where it runs, and what it finds.
pub(super) fn meaning_items(info: &ai::Info) -> Vec<SettingItem> {
    use oryx_win::meaning::{EMBEDDERS, is_embedder};
    let has = |id: &str| info.models.iter().any(|m| m.id == id && m.status.usable());
    let mut models: Vec<(SharedString, SharedString)> = EMBEDDERS
        .iter()
        .map(|e| {
            let label = if has(e.id) { e.label.to_string() } else { format!("{} · download {}", e.label, e.size) };
            (e.id.into(), label.into())
        })
        .collect();
    for model in info.models.iter().filter(|m| is_embedder(&m.id) && !EMBEDDERS.iter().any(|e| e.id == m.id)) {
        models.push((model.id.clone().into(), ai::short_name(&model.id).into()));
    }
    let running = info.running == Some(true);
    let model = SettingItem::new(
        "Model",
        SettingField::dropdown(
            models,
            |cx: &App| Store::get(cx).config.meaning_model().into(),
            move |value: SharedString, cx: &mut App| {
                save(cx, |config| config.set_text("meaningModel", &value));
                if running && !ai::has_model(&value) {
                    ai::download_model(ai::Setup::from(&Store::get(cx).config), value.to_string());
                }
            },
        ),
    )
    .description("Turns text into its meaning. Small: it runs beside the answer models and doesn't count among them.");
    let (card, chip) = oryx_win::ai::pick_gpus(&info.devices);
    let card = card.map_or("Graphics card".to_string(), |c| format!("Graphics card ({})", c.description));
    let chip = chip.map_or("Integrated graphics".to_string(), |c| format!("Integrated graphics ({})", c.description));
    let place = SettingItem::new(
        "Runs on",
        SettingField::dropdown(
            vec![("igpu".into(), chip.into()), ("gpu".into(), card.into()), ("cpu".into(), "Processor".into())],
            |cx: &App| {
                match Store::get(cx).config.meaning_place() {
                    oryx_win::ai::Place::Card | oryx_win::ai::Place::CardOnly => "gpu",
                    oryx_win::ai::Place::Chip => "igpu",
                    oryx_win::ai::Place::Processor => "cpu",
                }
                .into()
            },
            |value: SharedString, cx: &mut App| {
                save(cx, |config| config.set_text("meaningPlace", &value));
                ai::apply_places(ai::Setup::from(&Store::get(cx).config));
            },
        ),
    )
    .description("The model server starts again with the next question.");
    let state = SettingItem::render(|_, _, cx| {
        let config = &Store::get(cx).config;
        let id = config.meaning_model();
        let info = ai::info();
        let found = info.models.iter().find(|m| m.id == id);
        let text = match found.map(|m| &m.status) {
            Some(status) if status.usable() => "Downloaded.".to_string(),
            Some(status @ oryx_win::ai::Status::Downloading { .. }) => format!("Downloading: {}.", status.label()),
            _ if info.running == Some(true) => "Not downloaded yet.".to_string(),
            _ => "Downloads once the model server runs.".to_string(),
        };
        let get = found.is_none() && info.running == Some(true);
        h_flex().gap_2().child(div().text_sm().text_color(cx.theme().muted_foreground).child(text)).when(get, |row| {
            row.child(button_item("meaning-get", "Download", |cx| {
                let setup = ai::Setup::from(&Store::get(cx).config);
                ai::download_model(setup, Store::get(cx).config.meaning_model())
            }))
        })
    });
    vec![
        state,
        model,
        place,
        switch(
            "Better offline answers",
            "Picks the passages from your sources that mean what you asked, not just those with its words.",
            Config::meaning_sources,
            "meaningSources",
        ),
        switch(
            "Apps and Settings pages",
            "Finds them by what you mean too, like \"change screen resolution\" for Display, under the matches.",
            Config::meaning_apps,
            "meaningApps",
        ),
    ]
}

/// The model server's address and state, and llama.cpp.
pub(super) fn server_items(info: &ai::Info) -> [SettingItem; 3] {
    let server = SettingItem::new(
        "Server address",
        SettingField::input(
            |cx: &App| Store::get(cx).config.ai_server().into(),
            |text: SharedString, cx: &mut App| {
                let text = if text.trim() == oryx_win::ai::DEFAULT_SERVER { "" } else { text.as_ref() };
                save(cx, |config| config.set_text("aiServer", text));
            },
        ),
    )
    .description(
        "llama.cpp's llama-server, or Ollama (http://127.0.0.1:11434) or LM Studio (http://127.0.0.1:1234). \
         Other apps can use the same server: in Zed, add an OpenAI-compatible provider with this address and /v1 after it.",
    );
    let running = match info.running {
        Some(true) => {
            "Running: models load when a question needs them. Stop closes llama-server and frees every GPU; it starts again with the next question."
        }
        Some(false) if ai::stopped() => "Stopped. It starts again with the next question you ask, or Start now.",
        Some(false) => "Not running. Oryx starts llama-server with the first question.",
        None => "Looking…",
    };
    let state = SettingItem::new(
        "Server",
        SettingField::render(move |_, _, _| {
            let start = Button::new("ai-start").label("Start now").small().outline().on_click(|_, _, cx| {
                let setup = ai::Setup::from(&Store::get(cx).config);
                std::thread::spawn(move || {
                    if let Err(err) = ai::ensure_server(&setup) {
                        log::warn!("ai: {err}");
                    }
                    ai::look(setup);
                });
            });
            let stop = Button::new("ai-stop")
                .label("Stop")
                .small()
                .outline()
                .on_click(|_, _, cx| ai::stop_now(ai::Setup::from(&Store::get(cx).config), false));
            let running = ai::info().running;
            h_flex()
                .gap_2()
                .when(running == Some(false), |row| row.child(start))
                .when(running == Some(true), |row| row.child(stop))
        }),
    )
    .description(running);
    let llama_text = match (&info.busy, &info.llama) {
        (Some(busy), _) => busy.clone(),
        (None, Some(version)) => format!("Oryx has llama.cpp {version}. Update gets the newest: the CUDA build on an NVIDIA card, else the Vulkan one for any GPU."),
        (None, None) => {
            "Oryx downloads llama.cpp from its GitHub releases: the CUDA build on an NVIDIA card (about 620 MB with its runtime), else the Vulkan one (about 40 MB). One on your PATH works too.".into()
        }
    };
    let has_llama = info.llama.is_some();
    let llama = SettingItem::new(
        "llama.cpp",
        SettingField::render(move |_, _, _| {
            button_item("ai-llama", if has_llama { "Update llama.cpp" } else { "Get llama.cpp" }, |cx| {
                ai::install_llama(ai::Setup::from(&Store::get(cx).config))
            })
        }),
    )
    .description(SharedString::from(llama_text));
    [state, llama, server]
}

/// The models folder, starting the server, when the model loads, the version on Ask, and adding Ask to the deck.
pub(super) fn setup_items(cx: &App) -> [SettingItem; 5] {
    let folder = ai::Setup::from(&Store::get(cx).config).models_dir.display().to_string();
    let models_dir = SettingItem::new(
        "Models folder",
        SettingField::render(|_, _, _| {
            h_flex()
                .gap_2()
                .child(button_item("ai-folder", "Choose folder", choose_models_dir))
                .child(button_item("ai-open-folder", "Open", |cx| {
                    let dir = ai::Setup::from(&Store::get(cx).config).models_dir;
                    _ = std::fs::create_dir_all(&dir);
                    crate::win::open_path(&dir);
                }))
        }),
    )
    .description(SharedString::from(format!(
        "{folder}\nDownloads go here, and llama-server serves every model in it. Restart the server after changing it."
    )));
    let run = switch(
        "Start llama-server",
        "When nothing answers at a local address, Oryx starts its llama-server, which stays on for other apps.",
        Config::ai_run_server,
        "aiRunServer",
    );
    let load = SettingItem::new(
        "Load the model",
        SettingField::dropdown(
            options([
                ("ask", "With the first question"),
                ("show", "When the launcher opens"),
                ("start", "When Oryx starts"),
            ]),
            |cx: &App| Store::get(cx).config.ai_load().to_string().into(),
            |value: SharedString, cx: &mut App| {
                save(cx, |config| config.set_text("aiLoad", if value == "ask" { "" } else { &value }));
            },
        ),
    )
    .description("Loading first makes the first answer quicker; a loaded model holds GPU memory.");
    let show_version = switch(
        "Model version on Ask",
        "A picked Ask item says which model it asks, like \"Ask Alibaba Qwen 3.5\"; off leaves out the version.",
        Config::ai_show_version,
        "aiShowVersion",
    );

    let add = SettingItem::render(|_, _, cx| {
        let on_deck = current_deck(cx).items.iter().any(|item| item.kind() == Some(ItemKind::Ask));
        button_item("ai-add-ask", "Add Ask to the deck", |cx| {
            let mut deck = current_deck(cx);
            // The automatic icon: the model maker's, with its version.
            deck.items.push(DeckItem::new(ItemKind::Ask, "Ask"));
            save_deck(cx, &deck);
        })
        .disabled(on_deck)
    });
    [models_dir, run, load, show_version, add]
}

/// The models the server has, each with Unload while it holds memory.
pub(super) fn installed_model_items(info: &ai::Info, cx: &App) -> Vec<SettingItem> {
    let mut models = Vec::new();
    let setup = ai::Setup::from(&Store::get(cx).config);
    for (index, model) in info.models.iter().filter(|m| !oryx_win::meaning::is_embedder(&m.id)).enumerate() {
        use oryx_win::ai::{Place, Status};
        let memory = model.memory().map(|m| format!("needs {m} · ")).unwrap_or_default();
        let held = matches!(model.status, Status::Loaded | Status::Loading | Status::Sleeping);
        // Where it runs, while it holds memory there.
        let on = match setup.keep.runs_on(&model.id, &info.devices) {
            _ if !held || info.devices.is_empty() => "",
            Some(Place::Card | Place::CardOnly) => " on the graphics card",
            Some(Place::Chip) => " on the integrated graphics",
            Some(Place::Processor) => " on the processor",
            None => "",
        };
        let text = format!("{memory}{}{on}\n{}", model.status.label(), model.id);
        let id = model.id.clone();
        models.push(
            SettingItem::new(
                ai::short_name(&model.id),
                SettingField::render(move |_, _, _| {
                    let id = id.clone();
                    h_flex().when(held, |row| {
                        row.child(Button::new(("ai-unload", index)).label("Unload").small().outline().on_click(
                            move |_, _, cx| ai::unload_model(ai::Setup::from(&Store::get(cx).config), id.clone()),
                        ))
                    })
                }),
            )
            .description(SharedString::from(text)),
        );
    }
    models
}

/// The button that shows or hides the models to download.
pub(super) fn downloads_toggle(view: &View, open: bool) -> SettingItem {
    let toggle = view.clone();
    SettingItem::render(move |_, _, _| {
        let toggle = toggle.clone();
        Button::new("ai-more")
            .label(if open { "− Hide models to download" } else { "+ Download more models" })
            .small()
            .outline()
            .on_click(move |_, _, cx| {
                if let Some(view) = toggle.upgrade() {
                    view.update(cx, |view, cx| {
                        view.show_downloads = !view.show_downloads;
                        cx.notify();
                    });
                }
            })
    })
}

/// The models to download: the starters the server doesn't have, and any other by name.
pub(super) fn download_items(view: &View, info: &ai::Info) -> Vec<SettingItem> {
    let mut downloads = Vec::new();
    for (index, starter) in oryx_win::ai::STARTERS.iter().enumerate() {
        if info.models.iter().any(|m| m.id == starter.name) {
            continue;
        }
        downloads.push(
            SettingItem::new(
                starter.label,
                SettingField::render(move |_, _, _| {
                    Button::new(("ai-get", index))
                        .label(format!("Download {} · needs {} GPU", starter.size, starter.vram))
                        .small()
                        .outline()
                        .on_click(move |_, _, cx| {
                            ai::download_model(ai::Setup::from(&Store::get(cx).config), starter.name.to_string())
                        })
                }),
            )
            .description(SharedString::from(format!("Needs {} of GPU memory\n{}", starter.vram, starter.name))),
        );
    }
    let (draft, typed, chosen) = (view.clone(), view.clone(), view.clone());
    downloads.push(
        SettingItem::new(
            "Another model",
            SettingField::input(
                move |cx: &App| draft.upgrade().map(|v| v.read(cx).model_draft.clone().into()).unwrap_or_default(),
                move |text: SharedString, cx: &mut App| {
                    if let Some(view) = typed.upgrade() {
                        view.update(cx, |view, _| view.model_draft = text.trim().to_string());
                    }
                },
            ),
        )
        .description("A Hugging Face GGUF name like unsloth/Qwen3-8B-GGUF:Q4_K_M, then Download."),
    );
    downloads.push(SettingItem::render(move |_, _, _| {
        let chosen = chosen.clone();
        Button::new("ai-get-other").label("Download").small().outline().on_click(move |_, _, cx| {
            let Some(name) = chosen.upgrade().map(|v| v.read(cx).model_draft.clone()) else { return };
            if !name.is_empty() {
                ai::download_model(ai::Setup::from(&Store::get(cx).config), name);
            }
        })
    }));
    downloads
}

/// The instruction told to the model before every question.
pub(super) fn instruction_items() -> [SettingItem; 2] {
    let instruction_on = switch(
        "Instruction",
        "Told to the model before every question. Off sends just the question.",
        Config::ai_instruction_on,
        "aiInstructionOn",
    );
    let instruction = SettingItem::new(
        "Instruction text",
        SettingField::input(
            |cx: &App| Store::get(cx).config.ai_instruction_text().into(),
            |text: SharedString, cx: &mut App| {
                let text = if text.trim() == oryx_win::ai::DEFAULT_INSTRUCTION { "" } else { text.as_ref() };
                save(cx, |config| config.set_text("aiInstruction", text));
            },
        ),
    )
    .description("Empty goes back to the default.");
    [instruction_on, instruction]
}

pub(super) fn choose_models_dir(cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Keep models here".into()),
    });
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = picked.await else { return };
        let Some(path) = paths.into_iter().next() else { return };
        cx.update(|cx| save(cx, |config| config.set_text("aiModelsDir", &path.to_string_lossy())));
    })
    .detach();
}
