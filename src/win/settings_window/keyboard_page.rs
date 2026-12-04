//! Settings → Keyboard: the key remapper and its table.

use super::*;

impl SettingsWindow {
    pub(super) fn keyboard_page(&self, view: &View) -> SettingPage {
        let on = SettingItem::new(
            "Shortcut remaps",
            SettingField::switch(
                |cx: &App| Store::get(cx).config.remaps_on(),
                |on, cx: &mut App| {
                    save(cx, |config| config.set_flag("remapsOn", on));
                    apply_remaps(cx);
                },
            ),
        )
        .description("Off turns them all off, such as for a game whose anti-cheat dislikes sent keys.");
        let (table_view, recording, search) = (view.clone(), self.recording, self.app_search.clone());
        let table = SettingItem::render(move |_, _, cx| remap_table(&table_view, recording, &search, cx));
        let mut remaps = SettingGroup::new()
            .description(
                "A shortcut can open an app or send other keys. Click a shortcut box, then press the keys; Esc cancels. The gear sets how the app opens.",
            )
            .item(table);
        if let Some(note) = self.remap_note {
            remaps = remaps.title(note);
        }
        let taps_do = SettingItem::new(
            "Tapping the hotkey quickly",
            SettingField::dropdown(
                options([("settings", "Opens settings"), ("off", "Does nothing")]),
                |cx: &App| Store::get(cx).config.space_taps().to_string().into(),
                |value: SharedString, cx: &mut App| {
                    save(cx, |config| config.set_text("spaceTaps", if value == "settings" { "" } else { &value }));
                    crate::win::apply_taps(&Store::get(cx).config);
                },
            ),
        )
        .description("Hold the hotkey's modifier and tap its key, like Alt held and Space tapped for Alt+Space.");
        let taps_count = SettingItem::new(
            "Taps",
            SettingField::dropdown(
                options([("3", "3"), ("4", "4"), ("5", "5"), ("6", "6")]),
                |cx: &App| Store::get(cx).config.space_tap_count().to_string().into(),
                |value: SharedString, cx: &mut App| {
                    let count = value.parse().unwrap_or(4);
                    save(cx, |config| config.set_number("spaceTapCount", count));
                    crate::win::apply_taps(&Store::get(cx).config);
                },
            ),
        )
        .description("How many taps in a row it takes.");
        let taps_gap = SettingItem::new(
            "Time between taps",
            SettingField::dropdown(
                options([
                    ("150", "150 ms"),
                    ("200", "200 ms"),
                    ("250", "250 ms"),
                    ("300", "300 ms"),
                    ("400", "400 ms"),
                    ("500", "500 ms"),
                ]),
                |cx: &App| Store::get(cx).config.space_tap_gap().to_string().into(),
                |value: SharedString, cx: &mut App| {
                    let gap = value.parse().unwrap_or(250);
                    save(cx, |config| config.set_number("spaceTapGap", gap));
                    crate::win::apply_taps(&Store::get(cx).config);
                },
            ),
        )
        .description("Each tap must come at most this soon after the one before.");
        let taps = SettingGroup::new().title("Hotkey taps").items([taps_do, taps_count, taps_gap]);
        SettingPage::new("Keyboard").group(SettingGroup::new().item(on)).group(taps).group(remaps)
    }
}

/// Hands the saved remaps to the keyboard hook.
pub(super) fn apply_remaps(cx: &App) {
    crate::win::remapper::set(Store::get(cx).config.active_remaps());
}

pub(super) fn save_remaps(cx: &mut App, entries: &[RemapEntry]) {
    save(cx, |config| config.set_remaps(entries));
    apply_remaps(cx);
}

/// Starts or stops waiting for a shortcut for one side of a remap.
pub(super) fn set_recording(view: &View, recording: Option<(usize, bool)>, cx: &mut App) {
    if let Some(view) = view.upgrade() {
        view.update(cx, |view, cx| {
            view.recording = recording;
            view.remap_note = None;
            cx.notify();
        });
    }
    crate::win::remapper::record(recording.is_some());
}

/// A shortcut pressed while settings was recording; None when cancelled or timed out.
pub fn recorded(keys: Option<Hotkey>, cx: &mut App) {
    let Some(OpenWindow(handle)) = cx.try_global::<OpenWindow>() else { return };
    let handle = *handle;
    let view = handle.update(cx, |root, _, _| root.view().clone().downcast::<SettingsWindow>().ok()).ok().flatten();
    let Some(view) = view else { return };
    let Some((index, to)) = view.read(cx).recording else { return };
    let mut note = None;
    if let Some(keys) = keys {
        if !to && !keys.has_modifier() {
            note = Some("A shortcut to remap needs Ctrl, Alt, Shift or Win.");
        } else {
            let mut entries = Store::get(cx).config.remaps();
            if let Some(entry) = entries.get_mut(index) {
                if to {
                    entry.to = keys.to_string();
                } else {
                    entry.from = keys.to_string();
                }
                let taken = !to && entries.iter().enumerate().any(|(i, e)| i != index && e.from == keys.to_string());
                if taken {
                    note = Some("That shortcut is remapped already; the first one wins.");
                }
                save_remaps(cx, &entries);
            }
        }
    }
    view.update(cx, |view, cx| {
        view.recording = None;
        view.remap_note = note;
        cx.notify();
    });
}

/// A box that shows one side of a remap and records it when clicked.
pub(super) fn key_box(view: &View, side: (usize, bool), text: &str, waiting: bool) -> Button {
    let label = if waiting {
        "Press keys…".to_string()
    } else if text.is_empty() {
        "Click to set".to_string()
    } else {
        text.to_string()
    };
    let id = if side.1 { ("remap-to", side.0) } else { ("remap-from", side.0) };
    let button = Button::new(id).label(label).small().w(px(200.0));
    let button = if waiting { button.primary() } else { button.outline() };
    let view = view.clone();
    button.on_click(move |_, _, cx| {
        let now = view.upgrade().and_then(|v| v.read(cx).recording);
        set_recording(&view, if now == Some(side) { None } else { Some(side) }, cx);
    })
}

/// Changes the remap at `index` and saves.
pub(super) fn edit_remap(cx: &mut App, index: usize, change: impl FnOnce(&mut RemapEntry)) {
    let mut entries = Store::get(cx).config.remaps();
    if let Some(entry) = entries.get_mut(index) {
        change(entry);
        save_remaps(cx, &entries);
    }
}

/// Whether a remap's app is a program added by its file rather than an app from the list.
pub(super) fn is_program_path(app: &str) -> bool {
    app.contains('\\') || app.contains('/')
}

/// What a remap's app is called in its list.
pub(super) fn app_name(app: &str, cx: &App) -> String {
    if is_program_path(app) {
        let name = std::path::Path::new(app).file_stem().map(|n| n.to_string_lossy().to_string());
        return name.unwrap_or_else(|| app.to_string());
    }
    let apps = &Store::get(cx).apps;
    apps.iter().find(|(id, _)| id == app).map(|(_, name)| name.clone()).unwrap_or_else(|| "An app that's gone".into())
}

/// Lets the user pick a program file: it joins every remap's list and is ticked for this one.
pub(super) fn choose_program(index: usize, cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Open with this shortcut".into()),
    });
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = picked.await else { return };
        let Some(path) = paths.into_iter().next() else { return };
        let path = path.to_string_lossy().to_string();
        cx.update(|cx| {
            save(cx, |config| config.add_remap_program(&path));
            edit_remap(cx, index, |entry| {
                if !entry.apps.contains(&path) {
                    entry.toggle_app(&path);
                }
            });
        });
    })
    .detach();
}

/// The trigger of a remap's app checklist: the ticked apps' names, or "Send keys".
pub(super) fn apps_summary(entry: &RemapEntry, cx: &App) -> String {
    if !entry.opens_app() {
        return "Send keys".into();
    }
    entry.apps.iter().map(|app| app_name(app, cx)).collect::<Vec<_>>().join(", ")
}

/// The checklist of what the remap at `index` opens: "Send keys", the added programs, then the
/// apps, filtered by the search box. A click ticks or unticks and leaves the list open.
pub(super) fn app_checklist(index: usize, search: &gpui::Entity<InputState>, cx: &App) -> gpui::AnyElement {
    let theme = cx.theme().clone();
    let store = Store::get(cx);
    let entry = store.config.remaps().get(index).cloned().unwrap_or_default();
    let query = search.read(cx).value().trim().to_lowercase();
    let mut choices: Vec<(String, String)> = vec![(String::new(), "Send keys".into())];
    let programs = store.config.remap_programs();
    choices.extend(programs.iter().map(|p| (p.clone(), app_name(p, cx))));
    choices.extend(store.apps.iter().map(|(id, name)| (id.clone(), name.clone())));
    // A ticked app that's no longer installed still shows, so it can be unticked.
    for app in &entry.apps {
        if !choices.iter().any(|(id, _)| id == app) {
            choices.push((app.clone(), app_name(app, cx)));
        }
    }
    let rows = choices
        .into_iter()
        .filter(|(_, name)| query.is_empty() || name.to_lowercase().contains(&query))
        .enumerate()
        .map(|(row, (id, name))| {
            let ticked = if id.is_empty() { !entry.opens_app() } else { entry.apps.contains(&id) };
            h_flex()
                .id(("remap-app-choice", row))
                .w_full()
                .px_2()
                .py_1()
                .gap_2()
                .rounded(px(4.0))
                .cursor_pointer()
                .hover(|style| style.bg(theme.secondary))
                .child(div().flex_1().overflow_hidden().text_ellipsis().child(name))
                .children(ticked.then(|| Icon::new(IconName::Check).text_color(theme.primary)))
                .on_click(move |_, _, cx| {
                    edit_remap(cx, index, |entry| {
                        if id.is_empty() {
                            entry.apps.clear();
                        } else {
                            entry.toggle_app(&id);
                        }
                    })
                })
        });
    v_flex()
        .w(px(320.0))
        .gap_2()
        .child(Input::new(search).small())
        .child(div().id("remap-app-list").max_h(px(320.0)).overflow_y_scroll().child(v_flex().children(rows)))
        .into_any_element()
}

/// Removes the remap at `index`, after asking.
pub(super) fn delete_remap(view: &View, index: usize, window: &mut Window, cx: &mut App) {
    let Some(entry) = Store::get(cx).config.remaps().get(index).cloned() else { return };
    let message = if entry.from.is_empty() {
        "Delete this remap?".to_string()
    } else {
        format!("Delete the {} remap?", entry.from)
    };
    let answer = window.prompt(gpui::PromptLevel::Warning, &message, None, &["Delete", "Cancel"], cx);
    let view = view.clone();
    cx.spawn(async move |cx| {
        if answer.await != Ok(0) {
            return;
        }
        cx.update(|cx| {
            set_recording(&view, None, cx);
            let mut entries = Store::get(cx).config.remaps();
            // Only if the list didn't change while the question was up.
            if entries.get(index) == Some(&entry) {
                entries.remove(index);
                save_remaps(cx, &entries);
            }
        });
    })
    .detach();
}

pub(super) fn icon_button(id: (&'static str, usize), icon: gpui_component::Icon, tooltip: &'static str) -> Button {
    Button::new(id).icon(icon).ghost().small().tooltip(tooltip)
}

/// The remaps as a table: gear, shortcut, what it opens, then choose-a-program and delete.
pub(super) fn remap_table(
    view: &View,
    recording: Option<(usize, bool)>,
    search: &gpui::Entity<InputState>,
    cx: &App,
) -> gpui::AnyElement {
    let theme = cx.theme().clone();
    let entries = Store::get(cx).config.remaps();
    let header = h_flex()
        .gap_2()
        .text_sm()
        .text_color(theme.muted_foreground)
        .child(div().w(px(ICON_WIDTH)))
        .child(div().w(px(SHORTCUT_WIDTH)).child("Shortcut"))
        .child(div().w(px(OPENS_WIDTH)).child("Does"));
    let rows = entries.iter().enumerate().map(|(i, entry)| {
        let gear: gpui::AnyElement = if entry.opens_app() {
            Popover::new(("remap-options", i))
                .trigger(icon_button(("remap-gear", i), Icon::new(IconName::Settings), "How it opens"))
                .content(move |_, _, cx| remap_options(i, cx))
                .into_any_element()
        } else {
            icon_button(("remap-gear", i), Icon::new(IconName::Settings), "Only for apps")
                .disabled(true)
                .into_any_element()
        };
        let (list_search, open_search) = (search.clone(), search.clone());
        let opens = Popover::new(("remap-apps", i))
            .trigger(
                Button::new(("remap-apps-button", i))
                    .label(apps_summary(entry, cx))
                    .small()
                    .outline()
                    .w(px(OPENS_WIDTH)),
            )
            .on_open_change(move |open, window, cx| {
                if *open {
                    open_search.update(cx, |search, cx| search.set_value("", window, cx));
                }
            })
            .content(move |_, _, cx| app_checklist(i, &list_search, cx));
        let sends = (!entry.opens_app())
            .then(|| key_box(view, (i, true), &entry.to, recording == Some((i, true))).w(px(SHORTCUT_WIDTH)));
        let (program_view, delete_view) = (view.clone(), view.clone());
        let broken = !entry.from.is_empty() && (entry.opens_app() || !entry.to.is_empty()) && entry.parse(i).is_none();
        h_flex()
            .gap_2()
            .items_center()
            .child(div().w(px(ICON_WIDTH)).child(gear))
            .child(key_box(view, (i, false), &entry.from, recording == Some((i, false))).w(px(SHORTCUT_WIDTH)))
            .child(opens)
            .children(sends)
            .child(icon_button(("remap-program", i), Icon::new(IconName::FolderOpen), "Choose a program").on_click(
                move |_, _, cx| {
                    set_recording(&program_view, None, cx);
                    choose_program(i, cx);
                },
            ))
            .child(
                icon_button(("remap-delete", i), Icon::empty().path("icons/trash.svg"), "Delete")
                    .on_click(move |_, window, cx| delete_remap(&delete_view, i, window, cx)),
            )
            .children(broken.then(|| div().text_sm().text_color(theme.danger).child("Can't read this one")))
    });
    let add_view = view.clone();
    let add = Button::new("remap-add").label("+ Add a remap").small().outline().on_click(move |_, _, cx| {
        let mut entries = Store::get(cx).config.remaps();
        entries.push(RemapEntry::default());
        let index = entries.len() - 1;
        save(cx, |config| config.set_remaps(&entries));
        set_recording(&add_view, Some((index, false)), cx);
    });
    let mut table = v_flex().w_full().gap_2();
    if !entries.is_empty() {
        table = table.child(header);
    }
    table.children(rows).child(h_flex().child(add)).into_any_element()
}

/// The gear's choices for the app remap at `index`.
pub(super) fn remap_options(index: usize, cx: &App) -> gpui::AnyElement {
    let entry = Store::get(cx).config.remaps().get(index).cloned().unwrap_or_default();
    let theme = cx.theme().clone();
    let heading = |text: &'static str| div().text_sm().text_color(theme.muted_foreground).child(text);
    let running = match entry.if_running {
        IfRunning::Focus => 0,
        IfRunning::New => 1,
        IfRunning::Restart => 2,
    };
    v_flex()
        .gap_3()
        .p_1()
        .w(px(240.0))
        .child(heading("Opens it"))
        .child(
            RadioGroup::vertical(("remap-focus", index))
                .child(Radio::new("front").label("In front"))
                .child(Radio::new("background").label("In the background"))
                .selected_index(Some(entry.background as usize))
                .on_click(move |choice, _, cx| edit_remap(cx, index, |e| e.background = *choice == 1)),
        )
        .child(heading("If it's running"))
        .child(
            RadioGroup::vertical(("remap-running", index))
                .child(Radio::new("focus").label("Bring its window forward"))
                .child(Radio::new("new").label("Open a new one"))
                .child(Radio::new("restart").label("Restart it"))
                .selected_index(Some(running))
                .on_click(move |choice, _, cx| {
                    let choice = match choice {
                        1 => IfRunning::New,
                        2 => IfRunning::Restart,
                        _ => IfRunning::Focus,
                    };
                    edit_remap(cx, index, |e| e.if_running = choice)
                }),
        )
        .children((entry.if_running == IfRunning::Restart).then(|| {
            Checkbox::new(("remap-ask", index))
                .label("Ask before restarting")
                .checked(entry.ask_restart)
                .on_click(move |on, _, cx| edit_remap(cx, index, |e| e.ask_restart = *on))
        }))
        .into_any_element()
}
