//! Oryx (Rune)'s Settings: the main switches and choices, the look, and the deck. They save to
//! the same settings file as the GPUI Oryx's Settings, so a change in either shows in both.
//! Shortcut remaps and the offline sources' downloads stay in the GPUI Oryx's Settings for now.

use std::cell::RefCell;

use oryx_win::config::Config;
use oryx_win::deck::{Deck, DeckItem, ItemKind};
use oryx_win::sys::catalog;
use rune::{
    App, AppHandle, AppSpec, Cx, El, KeyEvent, ScrollSpec, TextEdit, TextStyle, Tx, WindowSpec, col, el, row, text,
    text_input,
};
use rune_kit::{Button, ButtonVariant, Kit, Switch};

use crate::store::Store;

thread_local! {
    static OPEN: RefCell<Option<(AppHandle<Page>, rune::WindowHandle)>> = const { RefCell::new(None) };
}

/// Opens Settings, or brings them to front.
pub fn open() {
    if let Some((me, window)) = OPEN.with(|o| o.borrow().clone()) {
        me.update(|page, _| {
            page.store.reload_if_changed();
        });
        window.focus();
        return;
    }
    let app = App::new(AppSpec::new("Oryx (Rune) settings", (880.0, 680.0), || unreachable!(), view));
    let me = app.handle();
    let app = app.init(Page::new).on_window_released(|_| OPEN.with(|o| *o.borrow_mut() = None));
    let window = rune::open_window(WindowSpec::from_app("settings", app));
    window.focus();
    OPEN.with(|o| *o.borrow_mut() = Some((me, window)));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    General,
    Search,
    Ai,
    Look,
    Deck,
}

const TABS: [(Tab, &str); 5] =
    [(Tab::General, "General"), (Tab::Search, "Search"), (Tab::Ai, "AI"), (Tab::Look, "Look"), (Tab::Deck, "Deck")];

pub struct Page {
    store: Store,
    tab: Tab,
    dark: bool,
    /// The deck item being edited, and its fields.
    editing: Option<usize>,
    label: TextEdit,
    template: TextEdit,
    app_search: TextEdit,
    apps: Vec<(String, String)>,
}

impl Page {
    fn new() -> Page {
        let apps =
            catalog::load_cached().0.map(|apps| apps.into_iter().map(|a| (a.id, a.name)).collect()).unwrap_or_default();
        Page {
            store: Store::load(),
            tab: Tab::General,
            dark: crate::window::system_dark(),
            editing: None,
            label: TextEdit::new(""),
            template: TextEdit::new(""),
            app_search: TextEdit::new(""),
            apps,
        }
    }

    fn save(&mut self, f: impl FnOnce(&mut Config)) {
        self.store.reload_if_changed();
        self.store.update(f);
    }

    fn deck(&self) -> Deck {
        self.store.config.deck().unwrap_or_default()
    }

    fn set_deck(&mut self, deck: Deck) {
        self.save(|config| config.set_deck(&deck));
    }

    fn edit(&mut self, index: Option<usize>) {
        self.editing = index;
        let item = index.and_then(|i| self.deck().items.get(i).cloned());
        self.label = TextEdit::new(item.as_ref().map(|i| i.label.as_str()).unwrap_or_default());
        self.template = TextEdit::new(item.as_ref().map(|i| i.template.as_str()).unwrap_or_default());
        self.app_search = TextEdit::new("");
    }

    fn change_item(&mut self, f: impl FnOnce(&mut DeckItem)) {
        let Some(index) = self.editing else { return };
        let mut deck = self.deck();
        let Some(item) = deck.items.get_mut(index) else { return };
        f(item);
        self.set_deck(deck);
    }

    fn add(&mut self, kind: ItemKind, label: &str, template: &str) {
        let mut deck = self.deck();
        let mut item = DeckItem::new(kind, label);
        item.template = template.to_string();
        deck.items.push(item);
        let index = deck.items.len() - 1;
        self.set_deck(deck);
        self.edit(Some(index));
    }
}

const BODY: TextStyle = TextStyle::new(14.0, 400.0);
const SMALL: TextStyle = TextStyle::new(12.0, 400.0);
const HEADING: TextStyle = TextStyle::new(20.0, 600.0);
const GROUP: TextStyle = TextStyle::new(13.0, 600.0);

/// One setting: its name and what it does on the left, its control on the right.
fn item(k: &Kit, title: &str, description: &str, control: El) -> El {
    let mut words = col().grow(1.0).gap(2.0).child(text(title.to_string()).font(BODY).color(k.c.text_base));
    if !description.is_empty() {
        words = words.child(text(description.to_string()).font(SMALL).color(k.c.text_muted).wrap());
    }
    row().w_full().px(0.0).py(10.0).gap(24.0).items_center().child(words).child(control)
}

fn switch(k: &Kit, page: &Page, title: &str, description: &str, get: fn(&Config) -> bool, key: &'static str) -> El {
    let on = get(&page.store.config);
    let control = Switch::new(on)
        .label(title.to_string())
        .hide_label()
        .on_toggle(move |page: &mut Page| page.save(|config| config.set_flag(key, !on)))
        .build(k);
    item(k, title, description, control)
}

/// A choice of a few: one button each, the chosen one filled.
fn choice(
    k: &Kit,
    title: &str,
    description: &str,
    now: &str,
    options: &[(&str, &str)],
    set: fn(&mut Config, &str),
) -> El {
    let mut buttons = row().gap(4.0);
    for &(value, label) in options {
        let variant = if value == now { ButtonVariant::Contrast } else { ButtonVariant::Outline };
        let value = value.to_string();
        buttons = buttons.child(
            Button::new(label.to_string())
                .variant(variant)
                .on_press(move |page: &mut Page| page.save(|config| set(config, &value)))
                .build(k),
        );
    }
    item(k, title, description, buttons)
}

/// A number with − and + buttons.
fn stepper(k: &Kit, title: &str, description: &str, now: f32, step: f32, unit: &str, set: fn(&mut Config, f32)) -> El {
    let control = row()
        .gap(6.0)
        .items_center()
        .child(
            Button::new("−")
                .variant(ButtonVariant::Outline)
                .on_press(move |p: &mut Page| p.save(|c| set(c, now - step)))
                .build(k),
        )
        .child(el().w(64.0).center().child(text(format!("{now:.0}{unit}")).font(BODY).color(k.c.text_base)))
        .child(
            Button::new("+")
                .variant(ButtonVariant::Outline)
                .on_press(move |p: &mut Page| p.save(|c| set(c, now + step)))
                .build(k),
        );
    item(k, title, description, control)
}

fn group(k: &Kit, title: &str, items: Vec<El>) -> El {
    let mut out = col().w_full().gap(0.0);
    if !title.is_empty() {
        out = out.child(text(title.to_string()).font(GROUP).color(k.c.text_muted).px(0.0).py(8.0));
    }
    for (n, i) in items.into_iter().enumerate() {
        if n > 0 {
            out = out.child(el().w_full().h(1.0).fill(k.c.border_muted));
        }
        out = out.child(i);
    }
    out.px(0.0).py(8.0)
}

fn general(page: &Page, k: &Kit) -> Vec<El> {
    let config = &page.store.config;
    let shell = config.shell().map(|s| s.key()).unwrap_or_default().to_string();
    let mut shells: Vec<(&str, &str)> = vec![("", "Automatic")];
    shells.extend(oryx_win::shellcmd::Shell::ALL.iter().map(|s| (s.key(), s.label())));
    vec![
        group(
            k,
            "",
            vec![
                item(
                    k,
                    "Hotkey",
                    "Oryx (Rune) opens with Ctrl+Alt+Space while it runs beside the GPUI Oryx.",
                    text("Ctrl+Alt+Space").font(BODY).color(k.c.text_muted),
                ),
                choice(k, "Shell", "Runs !commands and Terminal items.", &shell, &shells, |c, v| c.set_text("shell", v)),
            ],
        ),
        group(
            k,
            "In the GPUI Oryx's Settings for now",
            vec![text(
                "Shortcut remaps, hotkey taps, start at login, offline source downloads, the Animation page and per-item \
                 AI models. Changes made there show here too: both use the same settings file.",
            )
            .font(SMALL)
            .color(k.c.text_muted)
            .wrap()],
        ),
    ]
}

fn search(page: &Page, k: &Kit) -> Vec<El> {
    vec![group(
        k,
        "",
        vec![
            switch(
                k,
                page,
                "Shortcuts",
                "Lock, Sleep, Play/Pause, volume and other Windows buttons as matches.",
                Config::shortcuts,
                "shortcuts",
            ),
            switch(
                k,
                page,
                "Search suggestions",
                "Google's suggestions under the matches. This sends what you type to Google.",
                Config::suggestions,
                "suggestions",
            ),
            switch(
                k,
                page,
                "Suggestions only when nothing matches",
                "Keeps suggestions out of the way while apps match.",
                Config::suggestions_when_no_match,
                "suggestionsWhenNoMatch",
            ),
            switch(
                k,
                page,
                "\"Search Settings for\" row",
                "A row that copies the text and opens Settings, to paste into its search box.",
                Config::settings_search_row,
                "settingsSearchRow",
            ),
            switch(
                k,
                page,
                "Currency conversion",
                "Adds currencies to unit conversion, like 20 usd eur, with rates fetched at most once a day.",
                Config::currency_conversion,
                "currencyConversion",
            ),
            item(
                k,
                "Apps",
                "Oryx looks for new apps by itself; this looks now.",
                Button::new("Rescan apps")
                    .variant(ButtonVariant::Outline)
                    .on_press(|_: &mut Page| crate::rescan())
                    .build(k),
            ),
        ],
    )]
}

fn ai(page: &Page, k: &Kit) -> Vec<El> {
    let config = &page.store.config;
    vec![group(
        k,
        "",
        vec![
            choice(
                k,
                "Answers as you type",
                "A panel under the launcher when typing pauses. Ctrl+Return opens the answer page.",
                config.ai_as_you_type(),
                &[
                    ("answer", "Short answer"),
                    ("cited", "Sources, then answer"),
                    ("sources", "Sources only"),
                    ("off", "Off"),
                ],
                |c, v| c.set_text("aiAsYouType", if v == "answer" { "" } else { v }),
            ),
            stepper(
                k,
                "Answer from",
                "How many words the text needs before it's answered as you type.",
                config.ai_min_words() as f32,
                1.0,
                " words",
                |c, v| c.set_ai_min_words(v.max(1.0) as usize),
            ),
            switch(
                k,
                page,
                "Only when no app matches",
                "Answers as you type stay away while apps match.",
                Config::ai_only_without_matches,
                "aiOnlyWithoutMatches",
            ),
            switch(
                k,
                page,
                "Pass the answer on",
                "Tabbing from one assistant to another hands it the answer so far.",
                Config::ai_pass_answer,
                "aiPassAnswer",
            ),
            stepper(
                k,
                "Ask after",
                "How long Tab rests on an Ask item before it answers.",
                config.ask_delay() as f32,
                100.0,
                " ms",
                |c, v| c.set_number("askDelay", v.clamp(0.0, 3000.0) as u64),
            ),
            switch(
                k,
                page,
                "Search apps by meaning",
                "Finds apps by what they do, not only their name.",
                Config::meaning_apps,
                "meaningApps",
            ),
            switch(
                k,
                page,
                "Search sources by meaning",
                "Finds passages by what they say.",
                Config::meaning_sources,
                "meaningSources",
            ),
        ],
    )]
}

fn look(page: &Page, k: &Kit) -> Vec<El> {
    let config = &page.store.config;
    vec![
        group(
            k,
            "",
            vec![
                choice(
                    k,
                    "Theme",
                    "",
                    config.theme(),
                    &[("system", "Follow Windows"), ("light", "Light"), ("dark", "Dark")],
                    |c, v| c.set_text("theme", if v == "system" { "" } else { v }),
                ),
                switch(
                    k,
                    page,
                    "Websites open in the answer popup",
                    "Tab to a website item and its page shows under the launcher first.",
                    Config::page_popup,
                    "pagePopup",
                ),
                stepper(k, "Launcher width", "", config.panel_width(), 20.0, " px", |c, v| {
                    c.set_number("panelWidth", v.clamp(420.0, 4000.0) as u64)
                }),
                stepper(
                    k,
                    "Popup height",
                    "How tall answers and pages under the launcher are.",
                    config.answer_height() as f32,
                    20.0,
                    " px",
                    |c, v| c.set_number("answerHeight", v.max(120.0) as u64),
                ),
                stepper(k, "Panel corners", "", config.panel_radius(), 1.0, " px", |c, v| {
                    c.set_number("panelRadius", v.max(0.0) as u64)
                }),
            ],
        ),
        group(
            k,
            "Deck",
            vec![
                switch(
                    k,
                    page,
                    "Names under deck icons",
                    "Off shows just the icons.",
                    Config::deck_labels,
                    "deckLabels",
                ),
                stepper(
                    k,
                    "Icon tiles",
                    "How big the deck's icon tiles are.",
                    config.tile_size(),
                    2.0,
                    " px",
                    |c, v| c.set_number("tileSize", v.clamp(20.0, 64.0) as u64),
                ),
                stepper(
                    k,
                    "Room around tiles",
                    "The room around each tile in its pill.",
                    config.tile_room(),
                    1.0,
                    " px",
                    |c, v| c.set_number("tileRoom", v.clamp(0.0, 24.0) as u64),
                ),
            ],
        ),
    ]
}

fn kind_name(item: &DeckItem) -> &'static str {
    match item.kind() {
        Some(ItemKind::App) => "App",
        Some(ItemKind::Terminal) => "Terminal",
        Some(ItemKind::Link) => "Website",
        Some(ItemKind::Copy) => "Copy",
        Some(ItemKind::Share) => "Share",
        Some(ItemKind::Text) => "Saved text",
        Some(ItemKind::Timer) => "Timer",
        Some(ItemKind::Settings) => "Windows Settings",
        Some(ItemKind::Screenshot) => "Screenshot",
        Some(ItemKind::Ask) => "Ask",
        None => "Unknown",
    }
}

fn field(
    k: &Kit,
    edit: &TextEdit,
    key: &str,
    placeholder: &str,
    pick: fn(&mut Page) -> &mut TextEdit,
    changed: fn(&mut Page),
) -> El {
    text_input(edit, BODY)
        .key(key.to_string())
        .label(placeholder.to_string())
        .single_line()
        .w(360.0)
        .px(8.0)
        .py(6.0)
        .radius(6.0)
        .border(1.0, k.c.border_muted)
        .placeholder(placeholder.to_string(), k.c.text_faint)
        .on_edit(pick)
        .on_input_change(move |p: &mut Page, _| changed(p))
}

fn deck_page(page: &Page, k: &Kit) -> Vec<El> {
    let deck = page.deck();
    let mut list = col().w_full();
    for (index, it) in deck.items.iter().enumerate() {
        let on = page.editing == Some(index);
        let mut line = row()
            .key(format!("item/{index}"))
            .w_full()
            .px(8.0)
            .py(6.0)
            .gap(8.0)
            .radius(6.0)
            .items_center()
            .child(text(it.label.clone()).font(BODY).color(k.c.text_base).grow(1.0).truncate())
            .child(text(kind_name(it)).font(SMALL).color(k.c.text_muted))
            .child(
                Button::new("↑")
                    .variant(ButtonVariant::Ghost)
                    .on_press(move |p: &mut Page| {
                        let mut deck = p.deck();
                        if let Some(to) = deck.shift(index, -1) {
                            p.set_deck(deck);
                            p.edit(Some(to));
                        }
                    })
                    .build(k),
            )
            .child(
                Button::new("↓")
                    .variant(ButtonVariant::Ghost)
                    .on_press(move |p: &mut Page| {
                        let mut deck = p.deck();
                        if let Some(to) = deck.shift(index, 1) {
                            p.set_deck(deck);
                            p.edit(Some(to));
                        }
                    })
                    .build(k),
            )
            .child(
                Button::new("Remove")
                    .variant(ButtonVariant::Ghost)
                    .on_press(move |p: &mut Page| {
                        let mut deck = p.deck();
                        if index < deck.items.len() {
                            deck.items.remove(index);
                            p.set_deck(deck);
                            p.edit(None);
                        }
                    })
                    .build(k),
            )
            .on_press(move |p: &mut Page| p.edit(Some(index)));
        if on {
            line = line.fill(k.c.surface_hover);
        }
        list = list.child(line);
    }
    let adds = row()
        .gap(6.0)
        .child(
            Button::new("Add app")
                .variant(ButtonVariant::Outline)
                .on_press(|p: &mut Page| p.add(ItemKind::App, "App", ""))
                .build(k),
        )
        .child(
            Button::new("Add website")
                .variant(ButtonVariant::Outline)
                .on_press(|p: &mut Page| p.add(ItemKind::Link, "Website", "https://www.google.com/search?q={q}"))
                .build(k),
        )
        .child(
            Button::new("Add Ask")
                .variant(ButtonVariant::Outline)
                .on_press(|p: &mut Page| p.add(ItemKind::Ask, "Ask", ""))
                .build(k),
        )
        .child(
            Button::new("Add copy")
                .variant(ButtonVariant::Outline)
                .on_press(|p: &mut Page| p.add(ItemKind::Copy, "Copy", "{q}"))
                .build(k),
        );
    let mut out = vec![group(
        k,
        "",
        vec![
            text("Tab sends what you type to the next item; Ctrl+1 to Ctrl+9 run them. The first item is the one Return uses.")
                .font(SMALL)
                .color(k.c.text_muted)
                .wrap(),
            list,
            adds,
        ],
    )];
    let Some(edited) = page.editing.and_then(|i| deck.items.get(i)) else { return out };
    let mut editor = vec![item(
        k,
        "Name",
        "",
        field(
            k,
            &page.label,
            "label",
            "Name",
            |p| &mut p.label,
            |p| {
                let label = p.label.text.clone();
                p.change_item(|item| item.label = label);
            },
        ),
    )];
    match edited.kind() {
        Some(ItemKind::App) => {
            let chosen =
                page.apps.iter().find(|(id, _)| *id == edited.app).map(|(_, n)| n.clone()).unwrap_or("None".into());
            editor.push(item(
                k,
                "App",
                &format!("Now: {chosen}"),
                field(k, &page.app_search, "app-search", "Search apps", |p| &mut p.app_search, |_| {}),
            ));
            let query = page.app_search.text.trim().to_lowercase();
            if !query.is_empty() {
                let mut found = col().w_full();
                for (id, name) in page.apps.iter().filter(|(_, n)| n.to_lowercase().contains(&query)).take(8) {
                    let (id, name) = (id.clone(), name.clone());
                    found = found.child(
                        row()
                            .w_full()
                            .px(8.0)
                            .py(6.0)
                            .radius(6.0)
                            .child(text(name.clone()).font(BODY).color(k.c.text_base))
                            .on_press(move |p: &mut Page| {
                                let (id, name) = (id.clone(), name.clone());
                                p.change_item(|item| {
                                    item.app = id;
                                    if item.label == "App" || item.label.is_empty() {
                                        item.label = name;
                                    }
                                });
                                let index = p.editing;
                                p.edit(index);
                            }),
                    );
                }
                editor.push(found);
            }
        }
        Some(kind) if !matches!(kind, ItemKind::Screenshot) => {
            let (title, hint) = match kind {
                ItemKind::Link => ("Address", "{q} takes the text typed, like https://example.com/search?q={q}"),
                ItemKind::Ask => ("Instruction", "Extra instruction for the model, like Answer in one sentence."),
                ItemKind::Terminal => ("Command", "{q} takes the text typed."),
                ItemKind::Timer => ("Length", "Used when nothing is typed, like 10m."),
                ItemKind::Settings => ("Page", "An ms-settings: page, like ms-settings:bluetooth."),
                _ => ("Text", "{q} takes the text typed."),
            };
            editor.push(item(
                k,
                title,
                hint,
                field(
                    k,
                    &page.template,
                    "template",
                    title,
                    |p| &mut p.template,
                    |p| {
                        let template = p.template.text.clone();
                        p.change_item(|item| item.template = template);
                    },
                ),
            ));
        }
        _ => {}
    }
    out.push(group(k, &format!("{} ({})", edited.label, kind_name(edited)), editor));
    out
}

fn view(page: &Page, cx: &mut Cx<Page>) -> El {
    let _ = cx;
    let k = Kit::neutral(page.dark);
    let c = &k.c;
    let mut tabs = col().w(180.0).h_full().padding(8.0).gap(2.0);
    for (tab, name) in TABS {
        let on = page.tab == tab;
        let mut line = el()
            .w_full()
            .px(12.0)
            .py(8.0)
            .radius(6.0)
            .child(text(name).font(BODY).color(if on { c.text_base } else { c.text_muted }))
            .on_press(move |p: &mut Page| p.tab = tab);
        if on {
            line = line.fill(c.surface_hover);
        }
        tabs = tabs.child(line);
    }
    let (title, parts) = match page.tab {
        Tab::General => ("General", general(page, &k)),
        Tab::Search => ("Search", search(page, &k)),
        Tab::Ai => ("AI", ai(page, &k)),
        Tab::Look => ("Look", look(page, &k)),
        Tab::Deck => ("Deck", deck_page(page, &k)),
    };
    let mut body = col().w_full().px(28.0).py(20.0).gap(8.0).child(text(title).font(HEADING).color(c.text_base));
    for part in parts {
        body = body.child(part);
    }
    row()
        .w_full()
        .h_full()
        .fill(c.page)
        .key_layer(|_: &mut Page, ev: &KeyEvent, tx: &mut Tx| {
            if ev.is_command('w') {
                tx.close_window();
                return true;
            }
            false
        })
        .child(tabs)
        .child(el().w(1.0).h_full().fill(c.border_muted))
        .child(col().grow(1.0).h_full().scroll(ScrollSpec::default()).child(body))
}
