//! The Deck page, as the GPUI Oryx has it: the deck as the launcher shows it, rows of icons that
//! move by dragging, a + at each row's end for a new item, and the chosen item's editor.

use oryx_win::deck::{self, Deck, DeckItem, ItemKind};
use oryx_win::shellcmd::Shell;
use oryx_win::sys::ai;
use rune::{Color, Drag, El, FileDialogOptions, Phase, SurfaceFit, TextEdit, TextStyle, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant};

use super::{BODY, CONTROL, Dragging, Page, Ui};

const CELL: f32 = 52.0;
const ICON: f32 = 32.0;
const GAP: f32 = 4.0;
const PAD: f32 = 4.0;
const ROW_GAP: f32 = 8.0;
const BOARD_W: f32 = 600.0;
/// Cells on a line of a row; more wrap onto the next line.
const PER_LINE: usize = ((BOARD_W - 2.0 * PAD + GAP) / (CELL + GAP)) as usize;
const ADD_H: f32 = 30.0;
const HALF_W: f32 = 28.0;

const ICON_GLYPH: &str = "glyph";
const ICON_FILE: &str = "file";

impl Page {
    /// The deck as saved, or the default one when the settings have none yet.
    pub(crate) fn deck(&self) -> Deck {
        self.store.config.deck().unwrap_or_else(|| self.default_deck())
    }

    fn default_deck(&self) -> Deck {
        deck::default_deck(|name| {
            self.apps.iter().find(|(_, n)| n.eq_ignore_ascii_case(name)).map(|(id, _)| id.clone())
        })
    }

    fn set_deck(&mut self, deck: &Deck) {
        self.save(|c| c.set_deck(deck));
    }

    /// Opens an item's editor, or closes it, with its fields as the item has them.
    pub(crate) fn select(&mut self, id: Option<String>) {
        let item = id.as_ref().and_then(|id| self.deck().items.into_iter().find(|item| &item.id == id));
        self.selected = item.as_ref().map(|item| item.id.clone());
        let field = |get: fn(&DeckItem) -> &str| TextEdit::new(item.as_ref().map(get).unwrap_or_default());
        self.label = field(|i| &i.label);
        self.template = field(|i| &i.template);
        self.glyph = field(|i| &i.icon);
        self.open = None;
    }

    /// Changes the item being edited and saves the deck.
    fn edit_selected(&mut self, change: impl FnOnce(&mut DeckItem)) {
        let Some(id) = self.selected.clone() else { return };
        let mut deck = self.deck();
        if let Some(item) = deck.items.iter_mut().find(|item| item.id == id) {
            change(item);
            self.set_deck(&deck);
        }
    }

    /// Adds a new item of a type at the end of a row and opens its editor.
    fn add_item(&mut self, kind: ItemKind, row: usize) {
        let mut deck = self.deck();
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
        self.set_deck(&deck);
        self.select(Some(id));
    }

    /// Moves the dragged item into the gap it was let go over.
    fn drop_item(&mut self, index: usize, slot: Option<(usize, usize)>) {
        let Some((row, place)) = slot else { return };
        let mut deck = self.deck();
        if index >= deck.items.len() {
            return;
        }
        let rows = deck.rows();
        let Some(line) = rows.get(row) else { return };
        let others: Vec<usize> = line.iter().copied().filter(|&i| i != index).collect();
        match others.get(place) {
            Some(&target) => {
                deck.move_before(index, target);
            }
            None => {
                deck.move_to_row(index, row);
            }
        }
        self.set_deck(&deck);
    }
}

fn kind_label(kind: ItemKind) -> &'static str {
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
fn template_help(kind: ItemKind) -> Option<(&'static str, &'static str)> {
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

/// "Google Maps", but "YouTube · Google", so each company's sites read as one group.
fn preset_label(preset: &deck::Preset) -> String {
    if preset.name.starts_with(preset.provider) {
        preset.name.to_string()
    } else {
        format!("{}  ·  {}", preset.name, preset.provider)
    }
}

/// Which choice of the Icon dropdown the item's icon is.
fn icon_source(item: &DeckItem) -> &str {
    if item.icon.is_empty() || item.icon.starts_with("app:") {
        &item.icon
    } else if item.icon.starts_with("file:") {
        ICON_FILE
    } else {
        ICON_GLYPH
    }
}

/// Asks for a picture or icon file and makes it the edited item's icon. Cancelling keeps the
/// icon as it was.
fn choose_icon_file(tx: &mut Tx) {
    let options = FileDialogOptions { title: "Use as icon".into(), ..Default::default() }
        .filter("Pictures and icons", &["png", "ico", "exe", "dll", "jpg", "jpeg", "bmp", "gif", "webp"]);
    tx.open_file(options, |p: &mut Page, result, _| {
        let Ok(Some(path)) = result else { return };
        let path = path.to_string_lossy().to_string();
        crate::file_icon::reload(&path);
        p.edit_selected(|item| item.icon = format!("file:{path}"));
    });
}

// The board

/// Where each part of the board sits, in points from its top left.
struct Board {
    /// Items as (index in the deck, x, y).
    cells: Vec<(usize, f32, f32)>,
    /// Rows as (top, height, where its + sits).
    rows: Vec<(f32, f32, (f32, f32))>,
    gap: Option<(f32, f32)>,
    height: f32,
}

/// The board with `skip` left out (the item being dragged) and the gap at `slot` (row, place).
fn layout(rows: &[Vec<usize>], skip: Option<usize>, slot: Option<(usize, usize)>) -> Board {
    let mut board = Board { cells: Vec::new(), rows: Vec::new(), gap: None, height: 0.0 };
    let mut top = 0.0;
    for (r, items) in rows.iter().enumerate() {
        let mut entries: Vec<Option<usize>> = items.iter().copied().filter(|&i| Some(i) != skip).map(Some).collect();
        if let Some((slot_row, place)) = slot
            && slot_row == r
        {
            entries.insert(place.min(entries.len()), None);
        }
        let at = |i: usize| {
            let (line, column) = (i / PER_LINE, i % PER_LINE);
            (PAD + column as f32 * (CELL + GAP), top + PAD + line as f32 * (CELL + GAP))
        };
        for (i, entry) in entries.iter().enumerate() {
            let (x, y) = at(i);
            match entry {
                Some(index) => board.cells.push((*index, x, y)),
                None => board.gap = Some((x, y)),
            }
        }
        // The + goes after the last item when there's room for it, else on a line of its own.
        let n = entries.len();
        let (mut line, column) = (n / PER_LINE, n % PER_LINE);
        let mut x = PAD + column as f32 * (CELL + GAP);
        if column > PER_LINE - 2 {
            line += 1;
            x = PAD;
        }
        let y = top + PAD + line as f32 * (CELL + GAP) + (CELL - ADD_H) / 2.0;
        let lines = line + 1;
        let height = 2.0 * PAD + lines as f32 * CELL + (lines - 1) as f32 * GAP;
        board.rows.push((top, height, (x, y)));
        top += height + ROW_GAP;
    }
    board.height = (top - ROW_GAP).max(0.0);
    board
}

/// The gap the pointer at (x, y) on the board points to: (row, place among the row's other items).
fn slot_at(rows: &[Vec<usize>], skip: usize, x: f32, y: f32) -> (usize, usize) {
    let board = layout(rows, Some(skip), None);
    let row = board
        .rows
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let off = |(top, h, _): &(f32, f32, (f32, f32))| (top - y).max(y - (top + h)).max(0.0);
            off(a).total_cmp(&off(b))
        })
        .map(|(r, _)| r)
        .unwrap_or(0);
    let (top, _, _) = board.rows[row];
    let line = ((y - top - PAD) / (CELL + GAP)).floor().max(0.0);
    let line_top = top + PAD + line * (CELL + GAP);
    let others = rows[row].iter().filter(|&&i| i != skip);
    let place =
        others
            .filter(|&&i| {
                board.cells.iter().find(|(index, _, _)| *index == i).is_some_and(|&(_, cx, cy)| {
                    cy < line_top - 0.5 || ((cy - line_top).abs() < 0.5 && cx + CELL / 2.0 < x)
                })
            })
            .count();
    (row, place)
}

/// The item's icon as the launcher shows it, on a black tile: the picked file's, the app's, the
/// website's, or its glyph; an Ask item's model version on a badge.
fn item_icon(p: &Page, item: &DeckItem) -> El {
    let tile = el().size(ICON, ICON).radius(ICON / 4.0).fill(Color::BLACK).center();
    let picture =
        |pixels: &rune::Pixels, share: f32| el().size(ICON * share, ICON * share).pixels_fit(pixels, SurfaceFit::Fit);
    if let Some(pixels) = deck::icon_file(item).and_then(crate::file_icon::get) {
        return tile.child(picture(&pixels, 0.7));
    }
    if let Some(pixels) = deck::icon_app(item).and_then(|id| p.icons.apps.get(id)) {
        return tile.child(picture(pixels, 0.7));
    }
    if let Some(pixels) = deck::site_host(item).and_then(|host| p.icons.sites.get(&host)) {
        return tile.child(picture(pixels, 0.6));
    }
    let badge = ai::ask_badge(item, p.config());
    let face = match badge.as_ref().and_then(|(host, _)| p.icons.sites.get(*host)) {
        Some(pixels) => tile.child(picture(pixels, 0.6)),
        None => tile.child(text(deck::glyph(item)).font(TextStyle::new(ICON * 0.5, 400.0)).color(Color::WHITE)),
    };
    match badge {
        Some((_, version)) if !version.is_empty() => el().size(ICON, ICON).child(face).child(
            el().absolute(ICON - 14.0, ICON - 10.0)
                .px(3.0)
                .radius(4.0)
                .fill(Color::WHITE)
                .child(text(version.to_string()).font(TextStyle::new(9.0, 500.0).lh(12.0)).color(Color::BLACK)),
        ),
        _ => face,
    }
}

/// The deck as the launcher shows it: rows of items, a + at the end of each row for a new item,
/// and a + under the last row for a new row. Items move by dragging.
#[expect(clippy::too_many_lines, reason = "112 lines: split in cleanup step 3")]
fn board(ui: &mut Ui) -> El {
    let k = ui.k;
    let p = ui.p;
    let deck = p.deck();
    let rows = deck.rows();
    let dragging = p.drag.filter(|d| d.live);
    let board = layout(&rows, dragging.map(|d| d.index), dragging.and_then(|d| d.slot));
    let mut out = el().key("deck-board").size(BOARD_W, board.height);
    for (r, &(top, height, _)) in board.rows.iter().enumerate() {
        out = out.child(
            el().key(format!("row-{r}")).absolute(0.0, top).size(BOARD_W, height).radius(10.0).fill(k.c.layer_02),
        );
    }
    if let Some((x, y)) = board.gap {
        out = out.child(
            el().key("drop-gap")
                .absolute(x, y)
                .size(CELL, CELL)
                .radius(8.0)
                .border(2.0, k.c.border_focus)
                .border_dash(4.0, 3.0),
        );
    }
    let cell = |index: usize, x: f32, y: f32| -> El {
        let item = &deck.items[index];
        let id = item.id.clone();
        let on = p.selected.as_deref() == Some(item.id.as_str());
        let mut cell = el()
            .key(format!("cell-{}", item.id))
            .absolute(x, y)
            .size(CELL, CELL)
            .radius(8.0)
            .center()
            .child(item_icon(p, item))
            .help(item.label.clone())
            .on_drag(move |p: &mut Page, d: &mut Drag, _: &mut Tx| match d.phase {
                Phase::Down => {
                    p.drag = Some(Dragging {
                        index,
                        from: (x + d.start_x, y + d.start_y),
                        cell: (x, y),
                        moved: (0.0, 0.0),
                        live: false,
                        slot: None,
                    });
                }
                Phase::Move => {
                    let rows = p.deck().rows();
                    if let Some(g) = &mut p.drag {
                        g.moved = (d.dx, d.dy);
                        if !g.live && d.dx.hypot(d.dy) > 4.0 {
                            g.live = true;
                            p.open = None;
                        }
                        if g.live {
                            g.slot = Some(slot_at(&rows, g.index, g.from.0 + d.dx, g.from.1 + d.dy));
                        }
                    }
                }
                Phase::Up => match p.drag.take() {
                    _ if d.cancelled() => {}
                    Some(g) if g.live => p.drop_item(g.index, g.slot),
                    _ => p.select(Some(id.clone())),
                },
            });
        if on {
            cell = cell.fill(k.c.border_focus.alpha(0.35));
        }
        cell
    };
    for &(index, x, y) in &board.cells {
        out = out.child(cell(index, x, y));
    }
    // The dragged item follows the pointer, over the rest.
    if let Some(g) = dragging {
        let (x, y) = (g.cell.0 + g.moved.0, g.cell.1 + g.moved.1);
        out = out.child(cell(g.index, x, y).fill(k.c.surface_hover).opacity(0.85));
    }
    for (r, &(_, _, (x, y))) in board.rows.iter().enumerate() {
        out = out.child(add_pill(ui, r, x, y));
        let empty = rows.get(r).is_none_or(|items| items.is_empty());
        if empty && rows.len() > 1 {
            out = out.child(
                el().key(format!("remove-row-{r}")).absolute(x + 2.0 * HALF_W + 16.0, y).child(
                    Button::new("Remove row")
                        .variant(ButtonVariant::Ghost)
                        .on_press(move |p: &mut Page| {
                            let mut deck = p.deck();
                            deck.remove_row(r);
                            p.set_deck(&deck);
                        })
                        .build(k),
                ),
            );
        }
    }
    let mut column = col().gap(8.0).child(out);
    if rows.len() < deck::MAX_ROWS {
        column = column.child(
            el().key("add-row")
                .size(BOARD_W, 36.0)
                .radius(10.0)
                .border(1.0, k.c.border_base)
                .border_dash(4.0, 3.0)
                .center()
                .child(text("+ Add a row").font(BODY).color(k.c.text_muted))
                .on_press(|p: &mut Page| {
                    let mut deck = p.deck();
                    deck.set_rows(deck.rows + 1);
                    p.set_deck(&deck);
                }),
        );
    }
    column
}

/// One split pill at a row's end: + adds a link, the arrow lists every type to add.
fn add_pill(ui: &mut Ui, row_index: usize, x: f32, y: f32) -> El {
    let k = ui.k;
    let menu_key = format!("add-kind-{row_index}");
    let half = |label: &str, key: String| {
        el().key(key).size(HALF_W, ADD_H).center().child(text(label.to_string()).font(BODY).color(k.c.text_base))
    };
    let plus = half("+", format!("add-{row_index}"))
        .help("Add a link to this row")
        .on_press(move |p: &mut Page| p.add_item(ItemKind::Link, row_index));
    let arrow = half("▾", menu_key.clone()).help("Add an item of a type").on_press({
        let menu_key = menu_key.clone();
        move |p: &mut Page| p.toggle(&menu_key)
    });
    if ui.p.open.as_deref() == Some(menu_key.as_str()) {
        let mut menu = col().w(200.0);
        for kind in ItemKind::ALL {
            menu = menu.child(
                row()
                    .key(format!("add-{row_index}-{}", kind.name()))
                    .w_full()
                    .px(8.0)
                    .py(6.0)
                    .radius(4.0)
                    .child(text(kind_label(kind)).font(BODY).color(k.c.text_base))
                    .on_press(move |p: &mut Page| {
                        p.open = None;
                        p.add_item(kind, row_index);
                    }),
            );
        }
        ui.popover(&menu_key, menu);
    }
    row()
        .key(format!("add-pill-{row_index}"))
        .absolute(x, y)
        .h(ADD_H)
        .radius(ADD_H / 2.0)
        .border(1.0, k.c.border_base)
        .fill(k.c.page)
        .items_center()
        .child(plus)
        .child(el().w(1.0).h(16.0).fill(k.c.border_base))
        .child(arrow)
}

pub(super) fn page(ui: &mut Ui) -> Vec<El> {
    let k = ui.k;
    let board = board(ui);
    let reset = Button::new("Reset to the default deck")
        .variant(ButtonVariant::Ghost)
        .on_press(|p: &mut Page| {
            let deck = p.default_deck();
            p.set_deck(&deck);
            p.select(None);
        })
        .build(k);
    let mut out = vec![ui.group(
        "",
        "Click an item to change it, drag it to move it. The first item that takes text gets it when nothing else \
         matches.",
        vec![col().gap(8.0).py(8.0).child(board).child(row().child(reset))],
    )];
    if let Some(editor) = editor(ui) {
        out.push(editor);
    }
    out
}

/// The edited item's settings.
#[expect(clippy::too_many_lines, reason = "209 lines: split in cleanup step 3")]
fn editor(ui: &mut Ui) -> Option<El> {
    let k = ui.k;
    let id = ui.p.selected.clone()?;
    let item = ui.p.deck().items.into_iter().find(|item| item.id == id)?;
    let kind = item.kind();
    let mut items = Vec::new();
    let kinds = ItemKind::ALL.iter().map(|k| (k.name().to_string(), kind_label(*k).to_string())).collect();
    let control = ui.dropdown("item-type", kinds, &item.kind, |p, v| p.edit_selected(|item| item.kind = v.to_string()));
    items.push(ui.item("Type", "", control));
    // Fields keep their place whatever the type, so each one always edits the same field.
    let name = ui.field(
        &ui.p.label,
        "item-label",
        "Name",
        CONTROL,
        |p| &mut p.label,
        |p| {
            let text = p.label.text.clone();
            p.edit_selected(|item| item.label = text);
        },
    );
    items.push(ui.item("Name", "Shown under the icon.", name));
    items.extend(icon_fields(ui, &item));
    if let Some((title, description)) = kind.and_then(template_help) {
        let field = ui.field(
            &ui.p.template,
            "item-template",
            title,
            CONTROL,
            |p| &mut p.template,
            |p| {
                let text = p.template.text.clone();
                p.edit_selected(|item| item.template = text);
            },
        );
        items.push(ui.item(title, description, field));
    }
    let pairs = |list: &[(&str, &str)]| list.iter().map(|(v, l)| (v.to_string(), l.to_string())).collect::<Vec<_>>();
    match kind {
        Some(ItemKind::App) => {
            let apps =
                std::iter::once((String::new(), "Pick an app".to_string())).chain(ui.p.apps.iter().cloned()).collect();
            items.push(pick(
                ui,
                "item-app",
                "App",
                "Text goes in through the link or command line above when there is one; otherwise it's copied and the \
                 app opens.",
                apps,
                &item.app,
                |item, v| item.app = v.to_string(),
            ));
        }
        Some(ItemKind::Link) => {
            let presets = std::iter::once((String::new(), "Your own link".to_string()))
                .chain(deck::web_presets().map(|p| (p.name.to_string(), preset_label(p))))
                .collect();
            let now = deck::web_preset_of(&item).map(|p| p.name.to_string()).unwrap_or_default();
            items.push(pick(
                ui,
                "item-preset",
                "Website",
                "Sites are grouped by company. Picking one fills in the name, icon and link.",
                presets,
                &now,
                |item, v| {
                    deck::apply_web_preset(item, v);
                },
            ));
            let now = match item.popup() {
                Some(true) => "popup",
                Some(false) => "browser",
                None => "",
            };
            items.push(pick(
                ui,
                "item-opens",
                "Opens",
                "In the answer popup: a light page to look through under the launcher, and what you click there opens \
                 in the browser. Return on the page opens it in the browser too. \"Like every website\" follows \
                 Settings → Look.",
                pairs(&[
                    ("", "Like every website"),
                    ("browser", "In the browser"),
                    ("popup", "In the answer popup first"),
                ]),
                now,
                |item, v| {
                    item.set_popup(match v {
                        "popup" => Some(true),
                        "browser" => Some(false),
                        _ => None,
                    })
                },
            ));
        }
        Some(ItemKind::Text) => {
            items.push(pick(
                ui,
                "item-then",
                "Then",
                "What happens to the text.",
                pairs(&[
                    (deck::THEN_COPY, "Copy it"),
                    (deck::THEN_SHARE, "Share it"),
                    (deck::THEN_OPEN, "Open it as a link"),
                ]),
                &item.then,
                |item, v| item.then = v.to_string(),
            ));
            items.push(pick(
                ui,
                "item-sep",
                "Typed text joins with",
                "How what you type is added to the saved text.",
                pairs(&[("", "A space"), (deck::SEP_NEWLINE, "A new line"), (deck::SEP_NONE, "Nothing")]),
                &item.sep,
                |item, v| item.sep = v.to_string(),
            ));
        }
        Some(ItemKind::Terminal) => {
            let mut shells = vec![(String::new(), "The shell from General".to_string())];
            shells.extend(Shell::ALL.iter().map(|s| (s.key().to_string(), s.label().to_string())));
            items.push(pick(ui, "item-shell", "Shell", "", shells, &item.app, |item, v| item.app = v.to_string()));
        }
        Some(ItemKind::Ask) => {
            let models = std::iter::once((String::new(), "The popup's model, from Settings → AI".to_string()))
                .chain(
                    ai::info()
                        .models
                        .iter()
                        .filter(|m| m.status.usable() && !oryx_win::meaning::is_embedder(&m.id))
                        .map(|m| {
                            let memory = m.memory().map(|mem| format!(", needs {mem}")).unwrap_or_default();
                            (m.id.clone(), format!("{}{memory}", ai::short_name(&m.id)))
                        }),
                )
                .collect();
            let now = item.model().unwrap_or_default().to_string();
            items.push(pick(
                ui,
                "item-model",
                "Model",
                "Which downloaded model this item asks. It keeps the graphics that model runs on in Settings → AI.",
                models,
                &now,
                |item, v| item.set_model(v),
            ));
            items.push(pick(
                ui,
                "item-sources",
                "Sources",
                "Whether this item searches your sources before it answers.",
                pairs(&[
                    ("", "As in Settings → Sources"),
                    ("on", "Use sources, else answer from the model"),
                    ("only", "Only answer from sources"),
                    ("off", "The model alone, no sources"),
                ]),
                item.sources(),
                |item, v| item.set_sources(v),
            ));
        }
        Some(ItemKind::Settings) => {
            let pages = std::iter::once((String::new(), "Settings home".to_string()))
                .chain(
                    oryx_win::settings::PAGES
                        .iter()
                        .filter(|p| p.open.starts_with("ms-settings:"))
                        .map(|p| (p.open.to_string(), p.name.to_string())),
                )
                .collect();
            items.push(pick(ui, "item-page", "Page", "", pages, &item.template, |item, v| {
                item.template = v.to_string()
            }));
        }
        _ => {}
    }
    let actions = row()
        .gap(8.0)
        .py(8.0)
        .child(
            Button::new("Duplicate")
                .variant(ButtonVariant::Outline)
                .on_press(|p: &mut Page| {
                    let Some(id) = p.selected.clone() else { return };
                    let mut deck = p.deck();
                    if let Some(index) = deck.items.iter().position(|item| item.id == id) {
                        let at = deck.duplicate(index);
                        let new_id = deck.items[at].id.clone();
                        p.set_deck(&deck);
                        p.select(Some(new_id));
                    }
                })
                .build(k),
        )
        .child(
            Button::new("Remove")
                .variant(ButtonVariant::Danger)
                .on_press(|p: &mut Page| {
                    let Some(id) = p.selected.clone() else { return };
                    let mut deck = p.deck();
                    deck.items.retain(|item| item.id != id);
                    p.set_deck(&deck);
                    p.select(None);
                })
                .build(k),
        )
        .child(Button::new("Done").variant(ButtonVariant::Contrast).on_press(|p: &mut Page| p.select(None)).build(k));
    items.push(actions);
    Some(ui.group(&format!("Edit \"{}\"", item.label), "", items))
}

/// A setting of the edited item picked from a dropdown.
fn pick(
    ui: &mut Ui,
    key: &str,
    title: &str,
    description: &str,
    choices: Vec<(String, String)>,
    now: &str,
    set: fn(&mut DeckItem, &str),
) -> El {
    let control = ui.dropdown(key, choices, now, move |p, v| p.edit_selected(|item| set(item, v)));
    ui.item(title, description, control)
}

/// The icon's source: automatic, a letter or emoji, a file, or any app's icon; then the field
/// for the letter or the file.
fn icon_fields(ui: &mut Ui, item: &DeckItem) -> Vec<El> {
    let choices: Vec<(String, String)> = [
        ("", "Automatic: the app's or the website's"),
        (ICON_GLYPH, "A letter or emoji"),
        (ICON_FILE, "A picture or icon file"),
    ]
    .into_iter()
    .map(|(v, l)| (v.to_string(), l.to_string()))
    .chain(ui.p.apps.iter().map(|(id, name)| (format!("app:{id}"), format!("{name}'s icon"))))
    .collect();
    let control = ui.dropdown_tx("item-icon", choices, icon_source(item), |p, v, tx| match v {
        ICON_FILE => choose_icon_file(tx),
        ICON_GLYPH => {
            p.edit_selected(|item| {
                if icon_source(item) != ICON_GLYPH {
                    item.icon = deck::glyph(&DeckItem { icon: String::new(), ..item.clone() });
                }
            });
            let glyph = p.deck().items.into_iter().find(|i| Some(&i.id) == p.selected.as_ref()).map(|i| i.icon);
            p.glyph = TextEdit::new(glyph.unwrap_or_default());
        }
        other => p.edit_selected(|item| item.icon = other.to_string()),
    });
    let mut fields = vec![ui.item("Icon", "Pick an app to use its icon.", control)];
    match icon_source(item) {
        ICON_GLYPH => {
            let field = ui.field(
                &ui.p.glyph,
                "item-glyph",
                "Letter or emoji",
                CONTROL,
                |p| &mut p.glyph,
                |p| {
                    let text = p.glyph.text.clone();
                    p.edit_selected(|item| item.icon = text);
                },
            );
            fields.push(ui.item("Letter or emoji", "Up to three letters, or an emoji.", field));
        }
        ICON_FILE => {
            let path = deck::icon_file(item).unwrap_or_default().to_string();
            let description = if crate::file_icon::failed(&path) {
                format!("{path}\nOryx couldn't read an icon from this file, so it shows the first letter.")
            } else {
                path
            };
            let button = ui.button("Choose another", |_, tx| choose_icon_file(tx));
            fields.push(ui.item("Icon file", &description, button));
        }
        _ => {}
    }
    fields
}
