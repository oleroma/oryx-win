//! Settings → Sources: the offline books answers search, and getting more from the Kiwix library.

use super::*;

impl SettingsWindow {
    pub(super) fn sources_page(&self, view: &View, cx: &App) -> SettingPage {
        let state = kiwix::state();
        let config = &Store::get(cx).config;
        let [tools, dir, use_sources, only_sources] = sources_setup(&state, config);
        let sources = config.sources();
        let yours = your_sources(&state, &sources);
        let mut catalog_items = Vec::from(search_items(view, &state));
        catalog_items.extend(catalog_books(&state, &sources, config));
        let mut first = SettingGroup::new()
            .description(
                "Answers search these offline books first and cite them like [1]; clicking a source opens the article. \
                 Without sources the model answers from what it knows. The books come from the Kiwix library: Wikipedia, medicine, dictionaries, recipes, Q&A sites and more.",
            )
            .items([tools, dir, use_sources, only_sources]);
        if let Some(problem) = state.problem.clone() {
            first = first.description(problem);
        }
        SettingPage::new("Sources")
            .group(first)
            .group(
                SettingGroup::new()
                    .title("Your sources")
                    .description("Searched in this order; the first one leads.")
                    .items(yours),
            )
            .group(SettingGroup::new().title("Get sources").items(catalog_items))
    }
}

/// kiwix-tools, the sources folder, and whether answers use the sources.
pub(super) fn sources_setup(state: &kiwix::State, config: &Config) -> [SettingItem; 4] {
    let tools_text = match (&state.busy, &state.tools) {
        (Some(busy), _) => busy.clone(),
        (None, Some(version)) => format!("Oryx has kiwix-tools {version}, which searches the books on this PC."),
        (None, None) => "Oryx downloads kiwix-tools (about 18 MB) from kiwix.org to search the books.".into(),
    };
    let has_tools = state.tools.is_some();
    let tools = SettingItem::new(
        "kiwix-tools",
        SettingField::render(move |_, _, _| {
            button_item("kiwix-tools", if has_tools { "Update kiwix-tools" } else { "Get kiwix-tools" }, |_| {
                kiwix::install_tools()
            })
        }),
    )
    .description(SharedString::from(tools_text));
    let folder = kiwix::sources_dir(config).display().to_string();
    let dir =
        SettingItem::new(
            "Sources folder",
            SettingField::render(|_, _, _| {
                h_flex().gap_2().child(button_item("kiwix-folder", "Choose folder", choose_sources_dir)).child(
                    button_item("kiwix-open-folder", "Open", |cx| {
                        let dir = kiwix::sources_dir(&Store::get(cx).config);
                        _ = std::fs::create_dir_all(&dir);
                        crate::win::open_path(&dir);
                    }),
                )
            }),
        )
        .description(SharedString::from(format!("{folder}\nDownloads go here.")));
    let use_sources = switch(
        "Use sources for answers",
        "Ask items search the sources that are on and cite them. Off: the model answers alone. Each Ask item can change this.",
        Config::ai_use_sources,
        "aiUseSources",
    );
    let only_sources = SettingItem::new(
        "Only answer from sources",
        SettingField::switch(
            |cx: &App| !Store::get(cx).config.ai_from_memory(),
            |on, cx: &mut App| save(cx, |config| config.set_flag("aiFromMemory", !on)),
        ),
    )
    .description(
        "Off: when the sources don't have it, the model answers from what it knows, marked as unchecked. On: it says the sources don't cover it.",
    );

    [tools, dir, use_sources, only_sources]
}

/// The sources on the list, in the order they're searched, then a button to add a file.
pub(super) fn your_sources(state: &kiwix::State, sources: &[oryx_win::kiwix::Source]) -> Vec<SettingItem> {
    let count = sources.len();
    let mut yours = Vec::new();
    if sources.is_empty() {
        yours.push(SettingItem::render(|_, _, cx| {
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("No sources yet: download one below, or add a .zim file you have.")
        }));
    }
    for (index, source) in sources.iter().enumerate() {
        yours.push(source_row(state, source, index, count));
    }
    yours.push(SettingItem::render(|_, _, _| button_item("source-add", "Add a .zim file", choose_zim_file)));
    yours
}

/// One source: how far it is, and buttons to resume, turn on, move and remove it.
pub(super) fn source_row(
    state: &kiwix::State,
    source: &oryx_win::kiwix::Source,
    index: usize,
    count: usize,
) -> SettingItem {
    let path = std::path::Path::new(&source.file);
    let download = state.downloads.iter().find(|(p, _, _)| *p == source.file);
    let status = if let Some((_, done, total)) = download {
        let percent = if *total > 0 { done * 100 / total } else { 0 };
        format!("Downloading: {percent}%, {} of {}", kiwix_size(*done), kiwix_size(*total))
    } else if let Ok(meta) = std::fs::metadata(path) {
        format!("{} · {}", kiwix_size(meta.len()), if source.on { "used for answers" } else { "off" })
    } else if let Some(have) = kiwix::part_size(path) {
        format!("Download stopped at {}; Resume goes on from there", kiwix_size(have))
    } else {
        "The file isn't there".into()
    };
    let stopped = download.is_none() && !path.is_file() && kiwix::part_size(path).is_some();
    let resume_source = source.clone();
    let on = source.on;
    let whole = path.is_file();
    SettingItem::new(
        source.book(),
        SettingField::render(move |_, _, _| {
            let resume_source = resume_source.clone();
            h_flex()
                .gap_1()
                .when(stopped, |row| {
                    row.child(
                        Button::new(("source-resume", index))
                            .label("Resume")
                            .small()
                            .outline()
                            .on_click(move |_, _, _| kiwix::resume_downloads(std::slice::from_ref(&resume_source))),
                    )
                })
                .child(
                    Checkbox::new(("source-on", index))
                        .label("On")
                        .checked(on)
                        .on_click(move |on, _, cx| edit_sources(cx, |list| list[index].on = *on)),
                )
                .child(
                    Button::new(("source-up", index))
                        .icon(IconName::ArrowUp)
                        .small()
                        .ghost()
                        .tooltip("Search it before the ones above")
                        .disabled(index == 0)
                        .on_click(move |_, _, cx| edit_sources(cx, |list| list.swap(index, index - 1))),
                )
                .child(
                    Button::new(("source-down", index))
                        .icon(IconName::ArrowDown)
                        .small()
                        .ghost()
                        .tooltip("Search it after the ones below")
                        .disabled(index + 1 == count)
                        .on_click(move |_, _, cx| edit_sources(cx, |list| list.swap(index, index + 1))),
                )
                .child(
                    Button::new(("source-remove", index))
                        .label("Remove")
                        .small()
                        .ghost()
                        .tooltip(if whole {
                            "Takes it off the list; the file stays"
                        } else {
                            "Stops the download and deletes the unfinished file"
                        })
                        .on_click(move |_, _, cx| {
                            edit_sources(cx, |list| {
                                let removed = list.remove(index);
                                kiwix::forget(&removed.file);
                            })
                        }),
                )
        }),
    )
    .description(SharedString::from(format!("{status}\n{}", source.file)))
}

/// The search box, language and Search button for the Kiwix library.
pub(super) fn search_items(view: &View, state: &kiwix::State) -> [SettingItem; 3] {
    let (draft, typed, searched) = (view.clone(), view.clone(), view.clone());
    let search_box = SettingItem::new(
        "Search the Kiwix library",
        SettingField::input(
            move |cx: &App| draft.upgrade().map(|v| v.read(cx).source_query.clone().into()).unwrap_or_default(),
            move |text: SharedString, cx: &mut App| {
                if let Some(view) = typed.upgrade() {
                    view.update(cx, |view, _| view.source_query = text.trim().to_string());
                }
            },
        ),
    )
    .description("Like wikipedia, medicine, dictionary, cooking, stack exchange. Empty lists the newest.");
    let (lang_get, lang_set) = (view.clone(), view.clone());
    let language = SettingItem::new(
        "Language",
        SettingField::dropdown(
            options([
                ("eng", "English"),
                ("ita", "Italian"),
                ("ukr", "Ukrainian"),
                ("rus", "Russian"),
                ("deu", "German"),
                ("fra", "French"),
                ("spa", "Spanish"),
                ("", "Any language"),
            ]),
            move |cx: &App| lang_get.upgrade().map(|v| v.read(cx).source_lang.clone().into()).unwrap_or_default(),
            move |value: SharedString, cx: &mut App| {
                if let Some(view) = lang_set.upgrade() {
                    view.update(cx, |view, _| view.source_lang = value.to_string());
                }
            },
        ),
    );
    let searching = state.searching;
    let search = SettingItem::render(move |_, _, _| {
        let searched = searched.clone();
        Button::new("kiwix-search")
            .label(if searching { "Searching…" } else { "Search" })
            .small()
            .outline()
            .disabled(searching)
            .on_click(move |_, _, cx| {
                let Some(view) = searched.upgrade() else { return };
                let (query, lang) = {
                    let view = view.read(cx);
                    (view.source_query.clone(), view.source_lang.clone())
                };
                kiwix::search_catalog(query, lang);
            })
    });
    [search_box, language, search]
}

/// The books the last library search found, each with Download.
pub(super) fn catalog_books(
    state: &kiwix::State,
    sources: &[oryx_win::kiwix::Source],
    config: &Config,
) -> Vec<SettingItem> {
    let mut catalog_items = Vec::new();
    if let Some((query, books, total)) = &state.catalog {
        let shown = books.len();
        catalog_items.push(SettingItem::render({
            let text = if books.is_empty() {
                format!("Nothing found for \"{query}\".")
            } else {
                format!("{total} found; showing {shown}.")
            };
            move |_, _, cx| div().text_sm().text_color(cx.theme().muted_foreground).child(text.clone())
        }));
        let dir = kiwix::sources_dir(config);
        for (index, book) in books.iter().enumerate() {
            let to = dir.join(book.file_name());
            let to_text = to.to_string_lossy().to_string();
            let have = sources.iter().any(|s| s.file.eq_ignore_ascii_case(&to_text)) || to.is_file();
            let flavour = oryx_win::kiwix::flavour_label(&book.flavour);
            let title = if flavour.is_empty() { book.title.clone() } else { format!("{} ({flavour})", book.title) };
            let book_owned = book.clone();
            catalog_items.push(
                SettingItem::new(
                    title,
                    SettingField::render(move |_, _, _| {
                        let (book, to) = (book_owned.clone(), to.clone());
                        Button::new(("kiwix-get", index))
                            .label(if have { "Added".to_string() } else { format!("Download {}", book.size()) })
                            .small()
                            .outline()
                            .disabled(have)
                            .on_click(move |_, _, cx| {
                                let file = to.to_string_lossy().to_string();
                                edit_sources(cx, |list| {
                                    if !list.iter().any(|s| s.file.eq_ignore_ascii_case(&file)) {
                                        list.push(oryx_win::kiwix::Source {
                                            file: file.clone(),
                                            on: true,
                                            url: book.url.clone(),
                                            size: book.bytes,
                                        });
                                    }
                                });
                                kiwix::download(book.title.clone(), book.url.clone(), book.bytes, to.clone());
                            })
                    }),
                )
                .description(SharedString::from(format!(
                    "{} · {} articles · {}\n{}",
                    book.summary,
                    thousands(book.articles),
                    book.date,
                    book.file_name()
                ))),
            );
        }
    }
    catalog_items
}

/// Asks for the models folder.
pub(super) fn kiwix_size(bytes: u64) -> String {
    oryx_win::kiwix::size_label(bytes)
}

/// 19191219 → "19,191,219".
pub(super) fn thousands(n: u64) -> String {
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

pub(super) fn edit_sources(cx: &mut App, f: impl FnOnce(&mut Vec<oryx_win::kiwix::Source>)) {
    let mut list = Store::get(cx).config.sources();
    f(&mut list);
    save(cx, |config| config.set_sources(&list));
}

pub(super) fn choose_sources_dir(cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Keep sources here".into()),
    });
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = picked.await else { return };
        let Some(path) = paths.into_iter().next() else { return };
        cx.update(|cx| save(cx, |config| config.set_text("sourcesDir", &path.to_string_lossy())));
    })
    .detach();
}

/// Asks for .zim files and adds them to the sources, on.
pub(super) fn choose_zim_file(cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some("Add as source".into()),
    });
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = picked.await else { return };
        cx.update(|cx| {
            edit_sources(cx, |list| {
                for path in paths {
                    let file = path.to_string_lossy().to_string();
                    if file.to_lowercase().ends_with(".zim") && !list.iter().any(|s| s.file.eq_ignore_ascii_case(&file))
                    {
                        list.push(oryx_win::kiwix::Source { file, on: true, url: String::new(), size: 0 });
                    }
                }
            })
        });
    })
    .detach();
}
