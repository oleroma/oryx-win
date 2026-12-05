//! Settings → Deck: the deck board, dragging items about, and the item editor.

use super::*;

impl SettingsWindow {
    pub(super) fn deck_page(&self, view: &View, cx: &App) -> SettingPage {
        let deck_view = view.clone();
        let board = SettingItem::render(move |_, _, cx| deck_board(&deck_view, cx));
        let reset_view = view.clone();
        let reset = SettingItem::render(move |_, _, _| {
            let reset_view = reset_view.clone();
            Button::new("reset-deck").label("Reset to the default deck").small().ghost().on_click(move |_, _, cx| {
                let deck = default_deck(cx);
                save_deck(cx, &deck);
                select(&reset_view, None, cx);
            })
        });
        let mut page = SettingPage::new("Deck").group(
            SettingGroup::new()
                .description(
                    "Click an item to change it, drag it to move it. The first item that takes text gets it when nothing else matches.",
                )
                .items([board, reset]),
        );
        if let Some(editor) = self.item_editor(view, cx) {
            page = page.group(editor);
        }
        page
    }

    pub(super) fn item_editor(&self, view: &View, cx: &App) -> Option<SettingGroup> {
        let id = self.selected.clone()?;
        let item = current_deck(cx).items.into_iter().find(|item| item.id == id)?;
        let kind = item.kind();
        let mut items = Vec::new();
        let kinds: Vec<(&str, &str)> = ItemKind::ALL.iter().map(|k| (k.name(), kind_label(*k))).collect();
        let v = view.clone();
        items.push(SettingItem::new(
            "Type",
            SettingField::dropdown(options(kinds), move |cx: &App| item_value(&v, cx, |item| item.kind.clone()), {
                let v = view.clone();
                move |value: SharedString, cx: &mut App| edit_selected(&v, cx, |item| item.kind = value.to_string())
            }),
        ));
        // Inputs keep their place whatever the type, so each one always edits the same field.
        items.push(text_field(
            view,
            "Name",
            "Shown under the icon.",
            |item| item.label.clone(),
            |item, text| item.label = text,
        ));
        items.extend(icon_fields(view, &item, cx));
        if let Some((title, description)) = kind.and_then(template_help) {
            items.push(text_field(
                view,
                title,
                description,
                |item| item.template.clone(),
                |item, text| item.template = text,
            ));
        }
        items.extend(match kind {
            Some(ItemKind::App) => app_fields(view, cx),
            Some(ItemKind::Link) => link_fields(view),
            Some(ItemKind::Text) => text_fields(view),
            Some(ItemKind::Terminal) => terminal_fields(view),
            Some(ItemKind::Ask) => ask_fields(view),
            Some(ItemKind::Settings) => settings_fields(view),
            _ => Vec::new(),
        });
        items.push(item_actions(view));
        Some(SettingGroup::new().title(format!("Edit \"{}\"", item.label)).items(items))
    }
}

/// The app that takes the text.
pub(super) fn app_fields(view: &View, cx: &App) -> Vec<SettingItem> {
    let apps: Vec<(SharedString, SharedString)> =
        std::iter::once((SharedString::default(), "Pick an app".into()))
            .chain(Store::get(cx).apps.iter().map(|(id, name)| (id.clone().into(), name.clone().into())))
            .collect();
    vec![pick(view, "App", "Text goes in through the link or command line above when there is one; otherwise it's copied and the app opens.", apps, |item| item.app.clone(), |item, value| {
        item.app = value
    })]
}

/// The website preset and where it opens.
pub(super) fn link_fields(view: &View) -> Vec<SettingItem> {
    let presets: Vec<(SharedString, SharedString)> =
        std::iter::once((SharedString::default(), "Your own link".into()))
            .chain(deck::web_presets().map(|p| (p.name.into(), preset_label(p).into())))
            .collect();
    vec![
        pick(
            view,
            "Website",
            "Sites are grouped by company. Picking one fills in the name, icon and link.",
            presets,
            |item| deck::web_preset_of(item).map(|p| p.name.to_string()).unwrap_or_default(),
            |item, value| {
                deck::apply_web_preset(item, &value);
            },
        ),
        pick_choice(
            view,
            "Opens",
            "In the answer popup: a light page to look through under the launcher, and what you click there opens in the browser. Return on the page opens it in the browser too. \"Like every website\" follows Settings → Look.",
            &[
                (Opens::Settings, "Like every website"),
                (Opens::Browser, "In the browser"),
                (Opens::Popup, "In the answer popup first"),
            ],
            DeckItem::opens,
            DeckItem::set_opens,
        ),
    ]
}

/// What happens to the text, and how typed text joins it.
pub(super) fn text_fields(view: &View) -> Vec<SettingItem> {
    vec![
        pick_choice(
            view,
            "Then",
            "What happens to the text.",
            &[(Then::Copy, "Copy it"), (Then::Share, "Share it"), (Then::Open, "Open it as a link")],
            |item| item.then,
            |item, then| item.then = then,
        ),
        pick_choice(
            view,
            "Typed text joins with",
            "How what you type is added to the saved text.",
            &[(Joiner::Space, "A space"), (Joiner::NewLine, "A new line"), (Joiner::Nothing, "Nothing")],
            |item| item.sep,
            |item, sep| item.sep = sep,
        ),
    ]
}

/// The shell the command runs in.
pub(super) fn terminal_fields(view: &View) -> Vec<SettingItem> {
    let mut shells = vec![("", "The shell from General")];
    shells.extend(CommandShell::ALL.iter().map(|s| (s.key(), s.label())));
    vec![pick(
        view,
        "Shell",
        "",
        options(shells),
        |item| item.app.clone(),
        |item, value| item.app = value,
    )]
}

/// The model an Ask item asks, and whether it searches the sources.
pub(super) fn ask_fields(view: &View) -> Vec<SettingItem> {
    let models: Vec<(SharedString, SharedString)> =
        std::iter::once((SharedString::default(), "The popup's model, from Settings → AI".into()))
            .chain(
                ai::info()
                    .models
                    .iter()
                    .filter(|m| m.status.usable() && !oryx_win::meaning::is_embedder(&m.id))
                    .map(|m| {
                        let memory = m.memory().map(|mem| format!(", needs {mem}")).unwrap_or_default();
                        (m.id.clone().into(), format!("{}{memory}", ai::short_name(&m.id)).into())
                    }),
            )
            .collect();
    vec![
        pick(
            view,
            "Model",
            "Which downloaded model this item asks. It keeps the graphics that model runs on in Settings → AI.",
            models,
            |item| item.model().unwrap_or_default().to_string(),
            |item, value| item.set_model(&value),
        ),
        pick_choice(
            view,
            "Sources",
            "Whether this item searches your sources before it answers.",
            &[
                (AskSources::Settings, "As in Settings → Sources"),
                (AskSources::On, "Use sources, else answer from the model"),
                (AskSources::Only, "Only answer from sources"),
                (AskSources::Off, "The model alone, no sources"),
            ],
            DeckItem::sources,
            DeckItem::set_sources,
        ),
    ]
}

/// The Windows Settings page it opens.
pub(super) fn settings_fields(view: &View) -> Vec<SettingItem> {
    let pages: Vec<(SharedString, SharedString)> =
        std::iter::once((SharedString::default(), "Settings home".into()))
            .chain(
                oryx_win::settings::PAGES
                    .iter()
                    .filter(|p| p.open.starts_with("ms-settings:"))
                    .map(|p| (p.open.into(), p.name.into())),
            )
            .collect();
    vec![pick(
        view,
        "Page",
        "",
        pages,
        |item| item.template.clone(),
        |item, value| item.template = value,
    )]
}

/// Duplicate, Remove and Done for the item being edited.
pub(super) fn item_actions(view: &View) -> SettingItem {
    let v = view.clone();
    SettingItem::render(move |_, _, _| {
        let (copy, remove, done) = (v.clone(), v.clone(), v.clone());
        h_flex()
            .gap_2()
            .child(Button::new("duplicate-item").label("Duplicate").small().outline().on_click(move |_, _, cx| {
                let Some(id) = selected(&copy, cx) else { return };
                let mut deck = current_deck(cx);
                if let Some(index) = deck.items.iter().position(|item| item.id == id) {
                    let at = deck.duplicate(index);
                    let new_id = deck.items[at].id.clone();
                    save_deck(cx, &deck);
                    select(&copy, Some(new_id), cx);
                }
            }))
            .child(Button::new("remove-item").label("Remove").small().danger().on_click(move |_, _, cx| {
                let Some(id) = selected(&remove, cx) else { return };
                let mut deck = current_deck(cx);
                deck.items.retain(|item| item.id != id);
                save_deck(cx, &deck);
                select(&remove, None, cx);
            }))
            .child(
                Button::new("done-item")
                    .label("Done")
                    .small()
                    .primary()
                    .on_click(move |_, _, cx| select(&done, None, cx)),
            )
    })
}

/// The icon's source: automatic, a letter or emoji, a file, or any app's icon; then the field
/// for the letter or the file.
pub(super) fn icon_fields(view: &View, item: &DeckItem, cx: &App) -> Vec<SettingItem> {
    let store = Store::get(cx);
    let choices: Vec<(SharedString, SharedString)> = [
        ("", "Automatic: the app's or the website's"),
        (ICON_GLYPH, "A letter or emoji"),
        (ICON_FILE, "A picture or icon file"),
    ]
    .into_iter()
    .map(|(value, label)| (value.into(), label.into()))
    .chain(store.apps.iter().map(|(id, name)| (format!("app:{id}").into(), format!("{name}'s icon").into())))
    .collect();
    let (read, write) = (view.clone(), view.clone());
    let source = SettingItem::new(
        "Icon",
        SettingField::scrollable_dropdown(
            choices,
            move |cx: &App| item_value(&read, cx, |item| icon_source(item).to_string()),
            move |value: SharedString, cx: &mut App| match value.as_ref() {
                ICON_FILE => choose_icon_file(&write, cx),
                ICON_GLYPH => edit_selected(&write, cx, |item| {
                    if icon_source(item) != ICON_GLYPH {
                        item.icon = deck::glyph(&DeckItem { icon: String::new(), ..item.clone() });
                    }
                }),
                other => edit_selected(&write, cx, |item| item.icon = other.to_string()),
            },
        ),
    )
    .description("Pick an app to use its icon.");
    let mut fields = vec![source];
    match icon_source(item) {
        ICON_GLYPH => fields.push(text_field(
            view,
            "Letter or emoji",
            "Up to three letters, or an emoji.",
            |item| item.icon.clone(),
            |item, text| item.icon = text,
        )),
        ICON_FILE => {
            let path = deck::icon_file(item).unwrap_or_default().to_string();
            let failed = store.file_icons_failed.contains(&path);
            let chooser = view.clone();
            let description = if failed {
                format!("{path}\nOryx couldn't read an icon from this file, so it shows the first letter.")
            } else {
                path
            };
            fields.push(
                SettingItem::new(
                    "Icon file",
                    SettingField::render(move |_, _, _| {
                        let chooser = chooser.clone();
                        Button::new("icon-file")
                            .label("Choose another")
                            .small()
                            .outline()
                            .on_click(move |_, _, cx| choose_icon_file(&chooser, cx))
                    }),
                )
                .description(SharedString::from(description)),
            );
        }
        _ => {}
    }
    fields
}

/// Which choice of the Icon dropdown the item's icon is.
pub(super) fn icon_source(item: &DeckItem) -> &str {
    if item.icon.is_empty() || item.icon.starts_with("app:") {
        &item.icon
    } else if item.icon.starts_with("file:") {
        ICON_FILE
    } else {
        ICON_GLYPH
    }
}

/// Asks for a picture or icon file (.png, .svg, .ico, .exe, .dll) and makes it the selected
/// item's icon. Cancelling keeps the icon as it was.
pub(super) fn choose_icon_file(view: &View, cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Use as icon".into()),
    });
    let view = view.clone();
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = picked.await else { return };
        let Some(path) = paths.into_iter().next() else { return };
        let path = path.to_string_lossy().to_string();
        cx.update(|cx| {
            crate::win::file_icon::reload(&path, cx);
            edit_selected(&view, cx, |item| item.icon = format!("file:{path}"));
        });
    })
    .detach();
}

/// Adds a new item of a type at the end of a row and opens its editor.
pub(super) fn add_item(view: &View, kind: ItemKind, row: usize, cx: &mut App) {
    let mut deck = current_deck(cx);
    let label = match kind {
        ItemKind::Link => "New link",
        ItemKind::App => "New app",
        ItemKind::Ask => "Ask",
        other => kind_label(other),
    };
    let mut item = DeckItem::new(kind, label);
    match kind {
        ItemKind::Link => item.template = "https://www.google.com/search?q={q}".into(),
        ItemKind::Timer => item.template = "5m".into(),
        _ => {}
    }
    item.row = row;
    let id = item.id.clone();
    deck.items.push(item);
    save_deck(cx, &deck);
    select(view, Some(id), cx);
}

/// "Google Maps", but "YouTube · Google", so each company's sites read as one group.
pub(super) fn preset_label(preset: &deck::Preset) -> String {
    if preset.name.starts_with(preset.provider) {
        preset.name.to_string()
    } else {
        format!("{}  ·  {}", preset.name, preset.provider)
    }
}

pub(super) fn kind_label(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::App => "App",
        ItemKind::Terminal => "Terminal command",
        ItemKind::Link => "Link",
        ItemKind::Copy => "Copy",
        ItemKind::Share => "Share",
        ItemKind::Text => "Saved text",
        ItemKind::Timer => "Timer",
        ItemKind::Settings => "Settings page",
        ItemKind::Screenshot => "Screenshot",
        ItemKind::Ask => "Ask the model",
    }
}

/// The template's name and help for each type that has one.
pub(super) fn template_help(kind: ItemKind) -> Option<(&'static str, &'static str)> {
    Some(match kind {
        ItemKind::Link => ("Link", "{q} is where the typed text goes; {amazon} is your Amazon store's domain."),
        ItemKind::App => {
            ("Link or command line", "Optional: a link like spotify:search:{q}, or arguments like -search \"{q}\".")
        }
        ItemKind::Copy => ("Text", "What's copied; {q} is the typed text. Empty copies just the typed text."),
        ItemKind::Share => ("Text", "What's shared; {q} is the typed text. Empty shares just the typed text."),
        ItemKind::Text => ("Saved text", "Typed text is added to it, or goes where {q} is."),
        ItemKind::Timer => ("Length", "Used when nothing is typed, like 5m or 1h30m."),
        ItemKind::Terminal => ("Command", "Runs with the typed text added, or where {q} is. Empty runs what's typed."),
        ItemKind::Ask => (
            "Extra instruction",
            "Optional: added to the instruction from AI for this item, like \"Answer in Italian.\"",
        ),
        ItemKind::Settings | ItemKind::Screenshot => return None,
    })
}

pub(super) fn text_field(
    view: &View,
    title: &'static str,
    description: &'static str,
    get: fn(&DeckItem) -> String,
    set: fn(&mut DeckItem, String),
) -> SettingItem {
    let (read, write) = (view.clone(), view.clone());
    SettingItem::new(
        title,
        SettingField::input(
            move |cx: &App| item_value(&read, cx, get),
            move |text: SharedString, cx: &mut App| edit_selected(&write, cx, |item| set(item, text.to_string())),
        ),
    )
    .description(description)
}

pub(super) fn pick(
    view: &View,
    title: &'static str,
    description: &'static str,
    choices: Vec<(SharedString, SharedString)>,
    get: fn(&DeckItem) -> String,
    set: fn(&mut DeckItem, String),
) -> SettingItem {
    let (read, write) = (view.clone(), view.clone());
    let item = SettingItem::new(
        title,
        SettingField::scrollable_dropdown(
            choices,
            move |cx: &App| item_value(&read, cx, get),
            move |value: SharedString, cx: &mut App| edit_selected(&write, cx, |item| set(item, value.to_string())),
        ),
    );
    if description.is_empty() { item } else { item.description(description) }
}

/// A setting of the selected item picked from a few `choices` (choice, label).
pub(super) fn pick_choice<C: Choice>(
    view: &View,
    title: &'static str,
    description: &'static str,
    choices: &[(C, &str)],
    get: fn(&DeckItem) -> C,
    set: fn(&mut DeckItem, C),
) -> SettingItem {
    let choices = options(choices.iter().map(|&(choice, label)| (choice.key(), label)));
    let (read, write) = (view.clone(), view.clone());
    let item = SettingItem::new(
        title,
        SettingField::scrollable_dropdown(
            choices,
            move |cx: &App| item_value(&read, cx, |item| get(item).key().to_string()),
            move |value: SharedString, cx: &mut App| edit_selected(&write, cx, |item| set(item, C::parse(&value))),
        ),
    );
    if description.is_empty() { item } else { item.description(description) }
}

/// A deck cell: just the icon; its name shows on hover.
pub(super) fn cell_face(icon: gpui::AnyElement) -> gpui::Div {
    v_flex().w(px(CELL_WIDTH)).h(px(CELL_HEIGHT)).flex_none().items_center().justify_center().child(icon)
}

/// The item's icon as the launcher shows it: the app's, the website's, or its glyph.
pub(super) fn item_icon(item: &DeckItem, cx: &App) -> gpui::AnyElement {
    let store = Store::get(cx);
    let tile = tile(cx.theme());
    if let Some(image) = deck::icon_file(item).and_then(|path| store.file_icons.get(path)) {
        return tile.child(gpui::img(image.clone()).size(px(CELL_ICON * 0.7))).into_any_element();
    }
    if let Some(image) = deck::icon_app(item).and_then(|id| store.app_icons.get(id)) {
        return tile.child(gpui::img(image.clone()).size(px(CELL_ICON * 0.7))).into_any_element();
    }
    if let Some(image) = deck::site_host(item).and_then(|host| store.site_icons.get(&host)) {
        return tile.child(gpui::img(image.clone()).size(px(CELL_ICON * 0.6))).into_any_element();
    }
    let badge = ai::ask_badge(item, &store.config);
    let face = match badge.as_ref().and_then(|(host, _)| store.site_icons.get(*host)) {
        Some(image) => tile.child(gpui::img(image.clone()).size(px(CELL_ICON * 0.6))).into_any_element(),
        None => glyph_icon(&deck::glyph(item), cx.theme()),
    };
    match badge {
        Some((_, version)) if !version.is_empty() => crate::win::launcher::badged(face, version, CELL_ICON, cx),
        _ => face,
    }
}

/// The rounded square every deck icon sits on.
/// Black, so the tiles stand out from the row behind them.
pub(super) fn tile(_theme: &gpui_component::Theme) -> gpui::Div {
    div()
        .size(px(CELL_ICON))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(CELL_ICON / 4.0))
        .bg(gpui::black())
        .text_color(gpui::white())
}

pub(super) fn glyph_icon(text: &str, theme: &gpui_component::Theme) -> gpui::AnyElement {
    tile(theme).text_size(px(CELL_ICON * 0.5)).child(text.to_string()).into_any_element()
}

/// Moves the dragged item into the gap shown at (row, place), counting the row's other items.
pub(super) fn drop_item(view: &View, dragged: &Dragged, cx: &mut App) {
    let slot = view.upgrade().and_then(|v| v.read(cx).slot);
    set_drag(view, None, None, cx);
    let Some((row, place)) = slot else { return };
    let mut deck = current_deck(cx);
    let Some(index) = deck.items.iter().position(|item| item.id == dragged.id) else { return };
    let others: Vec<usize> = deck.rows()[row].iter().copied().filter(|&i| i != index).collect();
    match others.get(place) {
        Some(&target) => {
            deck.move_before(index, target);
        }
        None => {
            deck.move_to_row(index, row);
        }
    }
    save_deck(cx, &deck);
}

pub(super) fn set_drag(view: &View, dragging: Option<String>, slot: Option<(usize, usize)>, cx: &mut App) {
    if let Some(view) = view.upgrade() {
        view.update(cx, |view, cx| {
            if view.dragging != dragging || view.slot != slot {
                view.dragging = dragging;
                view.slot = slot;
                cx.notify();
            }
        });
    }
}

pub(super) fn set_slot(view: &View, slot: (usize, usize), cx: &mut App) {
    if let Some(view) = view.upgrade() {
        view.update(cx, |view, cx| {
            if view.slot != Some(slot) {
                view.slot = Some(slot);
                cx.notify();
            }
        });
    }
}

/// The deck as the launcher shows it: rows of items, a + at the end of each row for a new
/// item, and a + under the last row for a new row. Items move by dragging.
pub(super) fn deck_board(view: &View, cx: &App) -> gpui::AnyElement {
    let deck = current_deck(cx);
    let chosen = selected(view, cx);
    let theme = cx.theme().clone();
    let rows = deck.rows();
    let row_count = rows.len();
    // While dragging, the dragged item leaves its place and a gap opens where it would land.
    let (dragging, slot) = match view.upgrade() {
        Some(v) if cx.has_active_drag() => (v.read(cx).dragging.clone(), v.read(cx).slot),
        _ => (None, None),
    };
    let gap = || {
        div()
            .w(px(CELL_WIDTH))
            .h(px(CELL_HEIGHT))
            .flex_none()
            .rounded(px(8.0))
            .border_2()
            .border_dashed()
            .border_color(theme.accent)
            .into_any_element()
    };
    let board = v_flex().gap_2().children(rows.into_iter().enumerate().map(|(row, indexes)| {
        let shown: Vec<usize> =
            indexes.into_iter().filter(|&i| dragging.as_deref() != Some(deck.items[i].id.as_str())).collect();
        let count = shown.len();
        let mut cells: Vec<gpui::AnyElement> = shown
            .into_iter()
            .enumerate()
            .map(|(place, index)| board_cell(view, &deck.items[index], (row, place), chosen.as_deref(), &theme, cx))
            .collect();
        if let Some((slot_row, place)) = slot
            && slot_row == row
        {
            cells.insert(place.min(count), gap());
        }
        let add = add_pill(view, row, &theme);
        let empty = deck.items.iter().all(|item| deck.row_of(item) != row);
        let remove_row = (empty && row_count > 1).then(|| {
            Button::new(SharedString::from(format!("remove-row-{row}"))).label("Remove row").xsmall().ghost().on_click(
                move |_, _, cx| {
                    let mut deck = current_deck(cx);
                    deck.remove_row(row);
                    save_deck(cx, &deck);
                },
            )
        });
        let (row_view, drop_view) = (view.clone(), view.clone());
        let (slot_row, row_count_now) = (slot.map(|(r, _)| r), count);
        h_flex()
            .id(SharedString::from(format!("row-{row}")))
            .w_full()
            .p_1()
            .gap_1()
            .flex_wrap()
            .rounded(px(10.0))
            .bg(theme.muted)
            .on_drag_move::<Dragged>(move |event, _, cx| {
                // Into another row: the gap starts at its end, then follows the items.
                if event.bounds.contains(&event.event.position) && slot_row != Some(row) {
                    set_slot(&row_view, (row, row_count_now), cx);
                }
            })
            .on_drop(move |dragged: &Dragged, _, cx| drop_item(&drop_view, dragged, cx))
            .children(cells)
            .child(add)
            .children(remove_row)
    }));
    let add_row = (row_count < deck::MAX_ROWS).then(|| {
        h_flex()
            .id("add-row")
            .w_full()
            .h(px(36.0))
            .items_center()
            .justify_center()
            .rounded(px(10.0))
            .border_1()
            .border_dashed()
            .border_color(theme.border)
            .text_color(theme.muted_foreground)
            .cursor_pointer()
            .hover(|style| style.bg(theme.secondary))
            .child("+ Add a row")
            .on_click(|_, _, cx| {
                let mut deck = current_deck(cx);
                deck.set_rows(deck.rows + 1);
                save_deck(cx, &deck);
            })
    });
    v_flex().w_full().gap_2().child(board).children(add_row).into_any_element()
}

/// One item on the deck board: click to edit it, drag to move it.
pub(super) fn board_cell(
    view: &View,
    item: &DeckItem,
    (row, place): (usize, usize),
    chosen: Option<&str>,
    theme: &gpui_component::Theme,
    cx: &App,
) -> gpui::AnyElement {
    let dragged = Dragged { id: item.id.clone(), icon: deck::glyph(item) };
    let on = chosen == Some(item.id.as_str());
    let (click_view, click_id) = (view.clone(), item.id.clone());
    let (start_view, move_view) = (view.clone(), view.clone());
    let hover = theme.secondary;
    let label = SharedString::from(item.label.clone());
    cell_face(item_icon(item, cx))
        .id(SharedString::from(format!("cell-{}", item.id)))
        .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(label.clone()).build(window, cx))
        .rounded(px(8.0))
        .cursor_pointer()
        .when(on, |cell| cell.bg(theme.accent).text_color(theme.accent_foreground))
        .when(!on, |cell| cell.hover(move |style| style.bg(hover)))
        .on_click(move |_, _, cx| select(&click_view, Some(click_id.clone()), cx))
        .on_drag(dragged, move |dragged, _, _, cx| {
            set_drag(&start_view, Some(dragged.id.clone()), Some((row, place)), cx);
            cx.new(|_| DragPreview(dragged.clone()))
        })
        .on_drag_move::<Dragged>(move |event, _, cx| {
            let at = event.event.position;
            if event.bounds.contains(&at) {
                // The left half opens the gap before this item, the right half after it.
                let after = at.x > event.bounds.center().x;
                set_slot(&move_view, (row, place + usize::from(after)), cx);
            }
        })
        .into_any_element()
}

/// One split pill at a row's end: + adds a link, the arrow lists every type to add.
pub(super) fn add_pill(view: &View, row: usize, theme: &gpui_component::Theme) -> gpui::Div {
    let add_view = view.clone();
    let menu_view = view.clone();
    let half = |button: Button| {
        button.ghost().small().rounded(gpui_component::button::ButtonRounded::None).h_full().w(px(28.0))
    };
    h_flex()
        .h(px(30.0))
        .flex_none()
        .items_center()
        .rounded_full()
        .overflow_hidden()
        .border_1()
        .border_color(theme.muted_foreground.opacity(0.35))
        .bg(theme.background)
        .child(
            half(Button::new(SharedString::from(format!("add-{row}"))).icon(IconName::Plus))
                .tooltip("Add a link to this row")
                .on_click(move |_, _, cx| add_item(&add_view, ItemKind::Link, row, cx)),
        )
        .child(div().w(px(1.0)).h(px(16.0)).bg(theme.muted_foreground.opacity(0.4)))
        .child(
            half(Button::new(SharedString::from(format!("add-kind-{row}"))).icon(IconName::ChevronDown))
                .tooltip("Add an item of a type")
                .dropdown_menu(move |mut menu, _, _| {
                    for kind in ItemKind::ALL {
                        let view = menu_view.clone();
                        menu = menu.item(
                            PopupMenuItem::new(kind_label(kind))
                                .on_click(move |_, _, cx| add_item(&view, kind, row, cx)),
                        );
                    }
                    menu
                }),
        )
}
