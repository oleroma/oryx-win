//! The General, Search, Keyboard, Look, Animation and Files pages, as the GPUI Oryx has them.

use oryx_win::config::{Config, EscCloses, GAP_MAX, PANEL_RADIUS_MIN, ShowOn, SpaceTaps, StayOpen, Theme, TrayDoubleClick};
use oryx_win::hotkey::{Hotkey, HotkeyFor};
use oryx_win::remap::{IfRunning, RemapEntry};
use oryx_win::shellcmd::Shell;
use oryx_win::sys::{paths, rates};
use rune::{El, FileDialogOptions, Key, KeyEvent, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, Kit, RadioItem};

use super::{BODY, Page, Recording, SMALL, Ui};

pub(super) fn general(ui: &mut Ui) -> Vec<El> {
    let config = ui.config().clone();
    let hotkey = ui.item(
        "Hotkey",
        "Shows Oryx (Rune), or hides it. Click and press the shortcut; Esc cancels. It takes over at once.",
        key_box(ui, Recording::Hotkey(HotkeyFor::Rune), &config.hotkey_text(HotkeyFor::Rune)),
    );
    let note = ui.p.key_note.unwrap_or("");
    let login = ui.switch_with(
        "Start at login",
        "Starts Oryx hidden in the tray when you sign in. The GPUI Oryx sets it up when it next starts.",
        config.autostart(),
        |p, on| p.save(|c| c.set_autostart(on)),
    );
    let tray = ui.pick(
        "Double-click on the tray icon",
        "A single click always opens the launcher.",
        &[(TrayDoubleClick::Settings, "Opens settings"), (TrayDoubleClick::Launcher, "Opens the launcher")],
    );
    let mut shells = vec![("", "Automatic: PowerShell 7, else Windows PowerShell")];
    shells.extend(Shell::ALL.iter().map(|s| (s.key(), s.label())));
    let now = config.shell().map(|s| s.key()).unwrap_or_default();
    let shell = ui.text_choice("Shell", "Runs !commands and Terminal items.", "shell", &shells, now);
    let stores: Vec<(String, String)> = std::iter::once((String::new(), "From your Windows region".to_string()))
        .chain(oryx_win::deck::amazon_stores().into_iter().map(|d| (d.to_string(), format!("amazon.{d}"))))
        .collect();
    let now = config.amazon().unwrap_or_default();
    let control = ui.dropdown("amazon", stores, &now, |p, v| p.save(|c| c.set_text("amazon", v)));
    let amazon = ui.item("Amazon store", "Where Amazon searches go.", control);
    let showing = showing_and_closing(ui);
    let typing = typing_and_scrolling(ui);
    let popup = popup_items(ui, &config);
    let moving = moving_items(ui, &config);
    vec![
        ui.group("", note, vec![hotkey, login, tray, shell, amazon]),
        ui.group("Showing and closing", "", showing),
        ui.group("Typing and scrolling", "", typing),
        ui.group("Answer popup", "", popup),
        ui.group(
            "Moving the launcher",
            "Drag the handle above the launcher to put it anywhere on its display; it opens there from then on. \
             Double-click the handle to put it back.",
            moving,
        ),
    ]
}

pub(super) fn search(ui: &mut Ui) -> Vec<El> {
    let currency = ui.switch_with(
        "Currency conversion",
        "Units always convert, like 5 km in mi or 70f to c. This adds currencies, like 20 usd eur or $15 in €, for \
         about 300 currencies and crypto, with rates fetched at most once a day from the free currency-api (the \
         European Central Bank's if it's down).",
        ui.config().currency_conversion(),
        |p, on| {
            p.save(|c| c.set_flag("currencyConversion", on));
            if on {
                rates::refresh_if_stale();
            }
        },
    );
    let rescan = ui.item(
        "Apps",
        "Oryx looks for new apps by itself; this looks now.",
        ui.button("Rescan apps", |_, _| crate::rescan()),
    );
    vec![ui.group(
        "",
        "",
        vec![
            ui.switch(
                "Shortcuts",
                "Lock, Sleep, Play/Pause, volume and other Windows buttons as matches.",
                Config::shortcuts,
                "shortcuts",
            ),
            ui.switch(
                "Search suggestions",
                "Google's suggestions under the matches. This sends what you type to Google.",
                Config::suggestions,
                "suggestions",
            ),
            ui.switch(
                "Suggestions only when nothing matches",
                "Keeps suggestions out of the way while apps match.",
                Config::suggestions_when_no_match,
                "suggestionsWhenNoMatch",
            ),
            ui.switch(
                "\"Search Settings for\" row",
                "A row that copies the text and opens Settings, to paste into its search box.",
                Config::settings_search_row,
                "settingsSearchRow",
            ),
            currency,
            rescan,
        ],
    )]
}

// Keyboard

pub(super) fn keyboard(ui: &mut Ui) -> Vec<El> {
    let config = ui.config().clone();
    let on = ui.switch(
        "Shortcut remaps",
        "Off turns them all off, such as for a game whose anti-cheat dislikes sent keys.",
        Config::remaps_on,
        "remapsOn",
    );
    let taps_do = ui.pick(
        "Tapping the hotkey quickly",
        "Hold the hotkey's modifier and tap its key, like Alt held and Space tapped for Alt+Space.",
        &[(SpaceTaps::Settings, "Opens settings"), (SpaceTaps::Off, "Does nothing")],
    );
    let taps_count = ui.number_choice(
        "Taps",
        "How many taps in a row it takes.",
        "spaceTapCount",
        &[("3", "3"), ("4", "4"), ("5", "5"), ("6", "6")],
        config.space_tap_count() as u64,
    );
    let taps_gap = ui.number_choice(
        "Time between taps",
        "Each tap must come at most this soon after the one before.",
        "spaceTapGap",
        &[
            ("150", "150 ms"),
            ("200", "200 ms"),
            ("250", "250 ms"),
            ("300", "300 ms"),
            ("400", "400 ms"),
            ("500", "500 ms"),
        ],
        config.space_tap_gap() as u64,
    );
    let table = remap_table(ui);
    let remaps_title = ui.p.key_note.unwrap_or("");
    vec![
        ui.group("", "", vec![on]),
        ui.group("Hotkey taps", "", vec![taps_do, taps_count, taps_gap]),
        ui.group(
            remaps_title,
            "A shortcut can open an app or send other keys. Click a shortcut box, then press the keys; Esc cancels. \
             The gear sets how the app opens. The GPUI Oryx, which watches the keyboard, takes changes up when its \
             launcher next shows.",
            vec![table],
        ),
    ]
}

const SHORTCUT_WIDTH: f32 = 170.0;
const OPENS_WIDTH: f32 = 260.0;

fn edit_remap(p: &mut Page, index: usize, change: impl FnOnce(&mut RemapEntry)) {
    let mut entries = p.config().remaps();
    if let Some(entry) = entries.get_mut(index) {
        change(entry);
        p.save(|c| c.set_remaps(&entries));
    }
}

/// Whether a remap's app is a program added by its file rather than an app from the list.
fn is_program_path(app: &str) -> bool {
    app.contains('\\') || app.contains('/')
}

/// What a remap's app is called in its list.
fn app_name(p: &Page, app: &str) -> String {
    if is_program_path(app) {
        let name = std::path::Path::new(app).file_stem().map(|n| n.to_string_lossy().to_string());
        return name.unwrap_or_else(|| app.to_string());
    }
    p.apps.iter().find(|(id, _)| id == app).map(|(_, name)| name.clone()).unwrap_or_else(|| "An app that's gone".into())
}

/// The trigger of a remap's app checklist: the ticked apps' names, or "Send keys".
fn apps_summary(p: &Page, entry: &RemapEntry) -> String {
    if !entry.opens_app() {
        return "Send keys".into();
    }
    entry.apps.iter().map(|app| app_name(p, app)).collect::<Vec<_>>().join(", ")
}

/// A box that shows a shortcut (a hotkey, or one side of a remap) and records it when clicked.
fn key_box(ui: &Ui, side: Recording, now: &str) -> El {
    let waiting = ui.p.recording == Some(side);
    let label = if waiting {
        "Press keys…".to_string()
    } else if now.is_empty() {
        "Click to set".to_string()
    } else {
        now.to_string()
    };
    let variant = if waiting { ButtonVariant::Contrast } else { ButtonVariant::Outline };
    el().w(SHORTCUT_WIDTH).child(
        Button::new(label)
            .variant(variant)
            .on_press(move |p: &mut Page| {
                p.recording = if p.recording == Some(side) { None } else { Some(side) };
                p.key_note = None;
            })
            .build(ui.k),
    )
}

/// A key pressed while a shortcut is recorded: it becomes that hotkey or side of a remap; Esc
/// cancels.
pub(super) fn record_key(p: &mut Page, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(recording) = p.recording else { return false };
    let mods = ev.mods;
    if ev.key == Key::Escape && !(mods.ctrl || mods.alt || mods.shift || mods.logo) {
        p.recording = None;
        return true;
    }
    let base = tx.key_base();
    let Some(name) = key_name(&ev.key, base) else { return true };
    let mut parts: Vec<String> = Vec::new();
    for (on, part) in [(mods.ctrl, "Ctrl"), (mods.alt, "Alt"), (mods.shift, "Shift"), (mods.logo, "Win")] {
        if on {
            parts.push(part.into());
        }
    }
    parts.push(name);
    p.recording = None;
    let Some(keys) = Hotkey::parse_key(&parts.join("+")) else {
        p.key_note = Some("Oryx can't use that key in a shortcut.");
        return true;
    };
    let (index, to) = match recording {
        Recording::Hotkey(of) => {
            save_hotkey(p, of, keys);
            return true;
        }
        Recording::Remap { index, to } => (index, to),
    };
    if !to && !keys.has_modifier() {
        p.key_note = Some("A shortcut to remap needs Ctrl, Alt, Shift or Win.");
        return true;
    }
    let mut entries = p.config().remaps();
    let Some(entry) = entries.get_mut(index) else { return true };
    if to {
        entry.to = keys.to_string();
    } else {
        entry.from = keys.to_string();
    }
    let taken = !to && entries.iter().enumerate().any(|(i, e)| i != index && e.from == keys.to_string());
    p.key_note = taken.then_some("That shortcut is remapped already; the first one wins.");
    p.save(|c| c.set_remaps(&entries));
    true
}

/// Saves a recorded hotkey for one Oryx, when it has a modifier and isn't the other Oryx's.
fn save_hotkey(p: &mut Page, of: HotkeyFor, keys: Hotkey) {
    let other = match of {
        HotkeyFor::Rune => HotkeyFor::Gpui,
        HotkeyFor::Gpui => HotkeyFor::Rune,
    };
    if !keys.has_modifier() {
        p.key_note = Some("A hotkey needs Ctrl, Alt, Shift or Win.");
    } else if keys == p.config().hotkey(other) {
        p.key_note = Some("The other Oryx has that hotkey: pick another, so both can run.");
    } else if keys != p.config().hotkey(of) {
        p.save(|c| c.set_hotkey_text(of, &keys.to_string()));
        log::info!("settings: {of:?} hotkey is now {keys}");
    }
}

/// A key's name as Oryx's shortcuts write it, like "K", "F5" or "PageUp".
fn key_name(key: &Key, base: Option<char>) -> Option<String> {
    let named = |name: &str| Some(name.to_string());
    if base == Some(' ') || matches!(key, Key::Text(t) if t == " ") {
        return named("Space");
    }
    match key {
        Key::Text(t) => base.or_else(|| t.chars().next()).map(|c| c.to_uppercase().to_string()),
        Key::Command(c) => Some(base.unwrap_or(*c).to_uppercase().to_string()),
        Key::Function(n) => Some(format!("F{n}")),
        Key::Enter => named("Enter"),
        Key::Tab => named("Tab"),
        Key::Backspace => named("Backspace"),
        Key::Escape => named("Escape"),
        Key::Insert => named("Insert"),
        Key::Delete => named("Delete"),
        Key::Home => named("Home"),
        Key::End => named("End"),
        Key::PageUp => named("PageUp"),
        Key::PageDown => named("PageDown"),
        Key::Left => named("Left"),
        Key::Up => named("Up"),
        Key::Right => named("Right"),
        Key::Down => named("Down"),
        Key::CapsLock => named("CapsLock"),
        Key::PrintScreen => named("PrintScreen"),
        Key::Pause => named("Pause"),
        Key::ScrollLock => named("ScrollLock"),
        Key::NumLock => named("NumLock"),
        Key::ContextMenu => named("Menu"),
        _ => None,
    }
}

/// The remaps as a table: gear, shortcut, what it does, then choose-a-program and delete.
fn remap_table(ui: &mut Ui) -> El {
    let k = ui.k;
    let entries = ui.config().remaps();
    let mut table = col().w_full().gap(8.0);
    if !entries.is_empty() {
        table = table.child(
            row()
                .gap(8.0)
                .child(el().w(32.0))
                .child(text("Shortcut").font(SMALL).color(k.c.text_muted).w(SHORTCUT_WIDTH))
                .child(text("Does").font(SMALL).color(k.c.text_muted).w(OPENS_WIDTH)),
        );
    }
    for (i, entry) in entries.iter().enumerate() {
        let gear_key = format!("remap-gear-{i}");
        let gear = el().key(gear_key.clone()).child(
            Button::new("⚙")
                .variant(ButtonVariant::Ghost)
                .help(if entry.opens_app() { "How it opens" } else { "Only for apps" })
                .disabled(!entry.opens_app())
                .on_press({
                    let gear_key = gear_key.clone();
                    move |p: &mut Page| p.toggle(&gear_key)
                })
                .build(k),
        );
        if ui.p.open.as_deref() == Some(gear_key.as_str()) && entry.opens_app() {
            let content = remap_options(ui, i, entry);
            ui.popover(&gear_key, content);
        }
        let apps_key = format!("remap-apps-{i}");
        let opens = el().key(apps_key.clone()).w(OPENS_WIDTH).child(
            Button::new(apps_summary(ui.p, entry))
                .variant(ButtonVariant::Outline)
                .on_press({
                    let apps_key = apps_key.clone();
                    move |p: &mut Page| {
                        p.app_search = rune::TextEdit::new("");
                        p.recording = None;
                        p.toggle(&apps_key);
                    }
                })
                .build(k),
        );
        if ui.p.open.as_deref() == Some(apps_key.as_str()) {
            let content = app_checklist(ui, i, entry);
            ui.popover(&apps_key, content);
        }
        let broken = !entry.from.is_empty() && (entry.opens_app() || !entry.to.is_empty()) && entry.parse(i).is_none();
        let mut line = row()
            .gap(8.0)
            .items_center()
            .child(el().w(32.0).child(gear))
            .child(key_box(ui, Recording::Remap { index: i, to: false }, &entry.from))
            .child(opens);
        if !entry.opens_app() {
            line = line.child(key_box(ui, Recording::Remap { index: i, to: true }, &entry.to));
        }
        line = line.child(
            Button::new("Program…")
                .variant(ButtonVariant::Ghost)
                .help("Choose a program")
                .on_press_tx(move |p: &mut Page, tx: &mut Tx| {
                    p.recording = None;
                    choose_program(i, tx);
                })
                .build(k),
        );
        line = with_delete(line, k, ui.p.deleting == Some(i), i, entry);
        if broken {
            line = line.child(text("Can't read this one").font(SMALL).color(k.c.danger.fg));
        }
        table = table.child(line);
    }
    let add = ui.button("+ Add a remap", |p, _| {
        let mut entries = p.config().remaps();
        entries.push(RemapEntry::default());
        let index = entries.len() - 1;
        p.save(|c| c.set_remaps(&entries));
        p.recording = Some(Recording::Remap { index, to: false });
        p.key_note = None;
    });
    table.child(row().child(add))
}

/// The remap's Delete button, or while it's asked for, the question with Delete and Cancel.
fn with_delete(mut line: El, k: &Kit, confirming: bool, i: usize, entry: &RemapEntry) -> El {
    if confirming {
        let what =
            if entry.from.is_empty() { "this remap".to_string() } else { format!("the {} remap", entry.from) };
        let from = entry.clone();
        line = line
            .child(text(format!("Delete {what}?")).font(SMALL).color(k.c.text_base))
            .child(
                Button::new("Delete")
                    .variant(ButtonVariant::Danger)
                    .on_press(move |p: &mut Page| {
                        p.deleting = None;
                        p.recording = None;
                        let mut entries = p.config().remaps();
                        // Only if the list didn't change while the question was up.
                        if entries.get(i) == Some(&from) {
                            entries.remove(i);
                            p.save(|c| c.set_remaps(&entries));
                        }
                    })
                    .build(k),
            )
            .child(
                Button::new("Cancel")
                    .variant(ButtonVariant::Ghost)
                    .on_press(|p: &mut Page| p.deleting = None)
                    .build(k),
            );
    } else {
        line = line.child(
            Button::new("Delete")
                .variant(ButtonVariant::Ghost)
                .on_press(move |p: &mut Page| p.deleting = Some(i))
                .build(k),
        );
    }
    line
}

/// The gear's choices for the app remap at `index`.
fn remap_options(ui: &Ui, index: usize, entry: &RemapEntry) -> El {
    let k = ui.k;
    let heading = |words: &str| text(words.to_string()).font(SMALL).color(k.c.text_muted);
    let radio = |label: &str, on: bool, set: fn(&mut RemapEntry)| {
        RadioItem::new(label.to_string(), on).on_select(move |p: &mut Page| edit_remap(p, index, set)).build(k)
    };
    let mut out = col()
        .w(240.0)
        .gap(6.0)
        .child(heading("Opens it"))
        .child(radio("In front", !entry.background, |e| e.background = false))
        .child(radio("In the background", entry.background, |e| e.background = true))
        .child(heading("If it's running"))
        .child(radio("Bring its window forward", entry.if_running == IfRunning::Focus, |e| {
            e.if_running = IfRunning::Focus
        }))
        .child(radio("Open a new one", entry.if_running == IfRunning::New, |e| e.if_running = IfRunning::New))
        .child(radio("Restart it", entry.if_running == IfRunning::Restart, |e| e.if_running = IfRunning::Restart));
    if entry.if_running == IfRunning::Restart {
        let ask = entry.ask_restart;
        out = out.child(
            Checkbox::new(ask)
                .label("Ask before restarting")
                .on_toggle(move |p: &mut Page| edit_remap(p, index, |e| e.ask_restart = !ask))
                .build(k),
        );
    }
    out
}

/// The checklist of what the remap at `index` opens: "Send keys", the added programs, then the
/// apps, filtered by the search box. A click ticks or unticks and leaves the list open.
fn app_checklist(ui: &Ui, index: usize, entry: &RemapEntry) -> El {
    let k = ui.k;
    let p = ui.p;
    let query = p.app_search.text.trim().to_lowercase();
    let mut choices: Vec<(String, String)> = vec![(String::new(), "Send keys".into())];
    choices.extend(p.config().remap_programs().iter().map(|path| (path.clone(), app_name(p, path))));
    choices.extend(p.apps.iter().cloned());
    // A ticked app that's no longer installed still shows, so it can be unticked.
    for app in &entry.apps {
        if !choices.iter().any(|(id, _)| id == app) {
            choices.push((app.clone(), app_name(p, app)));
        }
    }
    let mut list = col().w_full();
    for (id, name) in choices.into_iter().filter(|(_, name)| query.is_empty() || name.to_lowercase().contains(&query)) {
        let ticked = if id.is_empty() { !entry.opens_app() } else { entry.apps.contains(&id) };
        let mut line = row()
            .key(format!("remap-app-{id}"))
            .w_full()
            .px(8.0)
            .py(5.0)
            .gap(8.0)
            .radius(4.0)
            .child(text(name).font(BODY).color(k.c.text_base).grow(1.0).truncate())
            .on_press(move |p: &mut Page| {
                edit_remap(p, index, |entry| {
                    if id.is_empty() {
                        entry.apps.clear();
                    } else {
                        entry.toggle_app(&id);
                    }
                })
            });
        if ticked {
            line = line.child(text("✓").font(BODY).color(k.c.text_accent));
        }
        list = list.child(line);
    }
    col()
        .w(320.0)
        .gap(8.0)
        .child(ui.field(&p.app_search, "remap-app-search", "Search apps", 320.0, |p| &mut p.app_search, |_| {}))
        .child(col().key("remap-app-list").max_h(320.0).scroll(rune::ScrollSpec::default()).child(list))
}

/// Lets the user pick a program file: it joins every remap's list and is ticked for this one.
fn choose_program(index: usize, tx: &mut Tx) {
    let options = FileDialogOptions { title: "Open with this shortcut".into(), ..Default::default() }
        .filter("Programs", &["exe", "lnk", "bat", "cmd"]);
    tx.open_file(options, move |p: &mut Page, result, _| {
        let Ok(Some(path)) = result else { return };
        let path = path.to_string_lossy().to_string();
        p.save(|c| c.add_remap_program(&path));
        edit_remap(p, index, |entry| {
            if !entry.apps.contains(&path) {
                entry.toggle_app(&path);
            }
        });
    });
}

// Look

/// The corners' settings, as sliders: key, title, description, range, unit, and the setting now.
struct CornerKnob {
    key: &'static str,
    title: &'static str,
    description: &'static str,
    min: f32,
    max: f32,
    unit: &'static str,
    get: fn(&Config) -> f32,
}

/// The first four are the corners', the next four the deck icons', the last two the edge's
/// shadow.
const CORNER_KNOBS: [CornerKnob; 10] = [
    CornerKnob {
        key: "panelRadius",
        title: "Panel corners",
        description: "With corners rounded by hand: how round the launcher's and the popup's corners are. You can \
                      also drag a corner: toward the middle rounds it more. Double-click a corner to set it back.",
        min: PANEL_RADIUS_MIN as f32,
        max: 120.0,
        unit: " px",
        get: Config::panel_radius,
    },
    CornerKnob {
        key: "panelSmoothing",
        title: "Panel corner blend",
        description: "How the panels' corners blend into their sides: none is a plain quarter circle, more is a \
                      smoother curve with no visible seam where it begins.",
        min: 0.0,
        max: 100.0,
        unit: "%",
        get: |config| config.panel_smoothing() * 100.0,
    },
    CornerKnob {
        key: "sideButtonRadius",
        title: "Button corners",
        description: "How round the outer corners of the side buttons and the handles' plates are; half their height \
                      or more makes a half pill.",
        min: 0.0,
        max: 40.0,
        unit: " px",
        get: Config::side_button_radius,
    },
    CornerKnob {
        key: "cornerSmoothing",
        title: "Button corner blend",
        description: "How the buttons' and plates' corners blend into their sides.",
        min: 0.0,
        max: 100.0,
        unit: "%",
        get: |config| config.corner_smoothing() * 100.0,
    },
    CornerKnob {
        key: "tileSize",
        title: "Icon tiles",
        description: "How big the tiles behind the deck's icons are.",
        min: 20.0,
        max: 64.0,
        unit: " px",
        get: Config::tile_size,
    },
    CornerKnob {
        key: "tileRoom",
        title: "Room around tiles",
        description: "The room around each tile in its cell; the chosen item's highlight fills it, following the tile's \
                      shape.",
        min: 0.0,
        max: 24.0,
        unit: " px",
        get: Config::tile_room,
    },
    CornerKnob {
        key: "tileRadius",
        title: "Tile corners",
        description: "How round the tiles are, as a share of their side: all the way up makes circles.",
        min: 0.0,
        max: 50.0,
        unit: "%",
        get: |config| config.tile_radius() * 100.0,
    },
    CornerKnob {
        key: "tileSmoothing",
        title: "Tile corner blend",
        description: "How the tiles' corners blend into their sides.",
        min: 0.0,
        max: 100.0,
        unit: "%",
        get: |config| config.tile_smoothing() * 100.0,
    },
    CornerKnob {
        key: "edgeShadow",
        title: "Edge shadow",
        description: "How dark the shade inside the panels' edges is; deck icons near a round corner fade into it.",
        min: 0.0,
        max: 100.0,
        unit: "%",
        get: |config| config.edge_shadow() * 100.0,
    },
    CornerKnob {
        key: "edgeShadowDepth",
        title: "Edge shadow depth",
        description: "How far in from the edge the shade reaches, and how gradually icons fade into it.",
        min: 2.0,
        max: 60.0,
        unit: " px",
        get: |config| config.edge_shadow_depth(),
    },
];

/// The glow's settings: key, title, description, range, and how a style holds each (as the
/// setting's number, which is percent for all but the depth).
struct GlowKnob {
    key: &'static str,
    title: &'static str,
    description: &'static str,
    min: f32,
    max: f32,
    get: fn(&oryx_win::glow::Style) -> f32,
}

const GLOW_KNOBS: [GlowKnob; 5] = [
    GlowKnob {
        key: "glowBrightness",
        title: "Brightness",
        description: "How bright the light is; all the way down turns the glow off.",
        min: 0.0,
        max: 100.0,
        get: |s| s.brightness * 100.0,
    },
    GlowKnob {
        key: "glowDepth",
        title: "Depth",
        description: "How far the light reaches in from the rim, in pixels.",
        min: oryx_win::glow::Style::DEPTH_MIN,
        max: oryx_win::glow::Style::DEPTH_MAX,
        get: |s| s.depth,
    },
    GlowKnob {
        key: "glowShimmer",
        title: "Shimmer",
        description: "How unevenly the light burns in the chosen tab's frame, lit by a liquid that Tab and switching \
                      stir and swirl.",
        min: 0.0,
        max: 100.0,
        get: |s| s.shimmer * 100.0,
    },
    GlowKnob {
        key: "glowFlicker",
        title: "Flicker",
        description: "How unevenly the light burns along the rim: brighter and dimmer patches drifting slowly, like a low \
                      fire.",
        min: 0.0,
        max: 100.0,
        get: |s| s.flicker * 100.0,
    },
    GlowKnob {
        key: "glowBurn",
        title: "Edge burn",
        description: "How hot the line right at the rim burns, from none to white hot.",
        min: 0.0,
        max: 100.0,
        get: |s| s.burn * 100.0,
    },
];

/// Sliders for the knobs `from..to` of `CORNER_KNOBS`, saved as they move, so the launcher, if it
/// shows, follows.
fn corner_items(ui: &Ui, from: usize, to: usize) -> Vec<El> {
    CORNER_KNOBS[from..to]
        .iter()
        .map(|knob| {
            let (key, get, unit) = (knob.key, knob.get, knob.unit);
            let now = get(ui.config());
            let control =
                ui.slider(key, now, knob.min, knob.max, &|v| format!("{v:.0}{unit}"), 200.0, move |p, v, _| {
                    let value = v.max(0.0) as u64;
                    if get(p.config()).round() as u64 != value {
                        p.save(|c| c.set_number(key, value));
                    }
                });
            ui.item(knob.title, knob.description, control)
        })
        .collect()
}

/// A part's own gap as its dropdown shows it: 1000 when it takes the common one.
fn own_gap(config: &Config, key: &str) -> u64 {
    match config.number_of(key) {
        Some(gap) if gap <= GAP_MAX => gap,
        _ => 1000,
    }
}

pub(super) fn look(ui: &mut Ui) -> Vec<El> {
    let config = ui.config().clone();
    let theme =
        ui.pick("Theme", "", &[(Theme::System, "Follow Windows"), (Theme::Light, "Light"), (Theme::Dark, "Dark")]);
    let esc_stick = ui.number_choice(
        "Side buttons stick out",
        "The esc button (closing on Esc) and the open button sit beside the input row as half pills; this is how far \
         they reach out from the launcher's sides.",
        "escStickOut",
        &[("28", "28 px"), ("36", "36 px"), ("44", "44 px"), ("56", "56 px"), ("72", "72 px")],
        config.esc_stick_out() as u64,
    );
    let deck = deck_look(ui);
    let corners = corners_and_gaps(ui, &config);
    vec![
        ui.group("", "", vec![theme, esc_stick]),
        ui.group("Deck icons", "", deck),
        ui.group("Corners and gaps", "", corners),
        glow_group(ui),
    ]
}

/// Where the launcher shows, what closes it, and what Esc does.
fn showing_and_closing(ui: &mut Ui) -> Vec<El> {
    let show_on = ui.pick(
        "Show the launcher on",
        "With the desktop in front and no window in use, the cursor decides.",
        &[
            (ShowOn::Cursor, "The display with the cursor"),
            (ShowOn::Window, "The display with the window in use"),
            (ShowOn::Main, "The main display"),
        ],
    );
    let close_on = ui.pick(
        "Close on",
        "The hotkey always closes it, and opening something from it does too. Closing on Esc, a round esc button \
         beside the input does the same as the key.",
        &[
            (StayOpen::Never, "Click elsewhere or Esc"),
            (StayOpen::Always, "Esc"),
            (StayOpen::Hotkey, "Only the hotkey"),
        ],
    );
    let esc_closes = ui.pick(
        "Esc closes",
        "The popup is the page, card or answer under the input. A pinned item keeps its popup while the launcher \
         hides. Closing only on the hotkey, Esc closes only the popup.",
        &[
            (EscCloses::Steps, "The popup first, then the launcher"),
            (EscCloses::All, "The popup and the launcher at once"),
            (EscCloses::Popup, "Only the popup"),
        ],
    );
    let esc_anywhere = ui.switch(
        "Catch Esc in other apps",
        "While the launcher shows, Esc works as above even when another app is in front; that app doesn't get it. \
         Off, Esc in another app is that app's.",
        Config::esc_anywhere,
        "escAnywhere",
    );
    vec![show_on, close_on, esc_closes, esc_anywhere]
}

/// How long prompts wrap and what the mouse wheel does.
fn typing_and_scrolling(ui: &mut Ui) -> Vec<El> {
    let wrap = ui.switch(
        "Wrap long prompts",
        "A prompt longer than the input wraps onto more lines at the launcher's width, up to 8, instead of running on \
         along one line. The line you type on stays put: the launcher grows upward, moving the deck up, as far as the \
         push zone's line near the top of the screen.",
        Config::wrap_prompts,
        "wrapPrompts",
    );
    let wheel = ui.switch(
        "Wheel steps through items",
        "Each notch of the mouse wheel moves to the next item instead of scrolling: over the deck as Tab does, \
         scrolling a long row once it gets to the row's end; over the results as the arrow keys do.",
        Config::wheel_steps,
        "wheelSteps",
    );
    vec![wrap, wheel]
}

/// The answer popup: websites in it, phone pages and the open button.
fn popup_items(ui: &mut Ui, config: &Config) -> Vec<El> {
    let popup = ui.switch(
        "Websites open in the answer popup",
        "Tab to a website item, or click it, and its page shows under the launcher first; what you click there opens \
         in the browser. Each website item can say otherwise in its settings.",
        Config::page_popup,
        "pagePopup",
    );
    let mobile = ui.number_choice(
        "Phone pages in a narrow popup",
        "Made narrower than this, the page popup asks sites for the pages they make for phones, and reloads; wider \
         again, it goes back to the computer pages.",
        "mobileBelow",
        &[
            ("0", "Never"),
            ("400", "Narrower than 400"),
            ("480", "Narrower than 480"),
            ("560", "Narrower than 560"),
            ("640", "Narrower than 640"),
            ("720", "Narrower than 720"),
        ],
        config.mobile_below(),
    );
    let wait = ui.number_choice(
        "Wait after typing before a page loads",
        "How long typing has to pause before the page in the popup loads what's typed, so it doesn't reload on \
         every key. Tab to a website item and its page still shows at once.",
        "pageDelay",
        &[
            ("0", "No wait"),
            ("150", "0.15 seconds"),
            ("300", "0.3 seconds"),
            ("500", "0.5 seconds"),
            ("800", "0.8 seconds"),
            ("1200", "1.2 seconds"),
            ("2000", "2 seconds"),
        ],
        config.page_delay(),
    );
    let open_button = ui.switch(
        "Open button",
        "A round button outside the input row's end, while a page or an answer shows: it opens the page in the \
         browser, as Return does, or the answer in the answer window.",
        Config::open_button,
        "openButton",
    );
    vec![popup, wait, mobile, open_button]
}

/// Moving the launcher: what moving does to the popup, the push zone, and dragging it sideways.
fn moving_items(ui: &mut Ui, config: &Config) -> Vec<El> {
    let keep_bottom = ui.switch(
        "Moving sets the popup's length",
        "The handle above the launcher moves it with its popup. At the bottom margin, moving further down shortens the \
         popup. On: that shorter length is kept, so moving back up moves the shorter popup. Off: the popup grows back \
         to the length its own handle set.",
        Config::move_sets_height,
        "moveSetsHeight",
    );
    let push = ui.number_choice(
        "Push the launcher up",
        "Dragging the handle under the answer down to this line stops its bottom edge and the cursor there; dragging \
         on lifts the whole launcher instead, so the answer grows upward, until its top is as near the screen's top \
         as the line is to the bottom. It's back in its place the next time it opens.",
        "pushZone",
        &[
            ("0", "Never"),
            ("3", "3% from the edge"),
            ("6", "6% from the edge (about 2 cm on 27\")"),
            ("10", "10% from the edge"),
            ("15", "15% from the edge"),
        ],
        config.push_zone(),
    );
    let side = ui.switch(
        "Drag the launcher sideways",
        "Dragging the handle under the answer left or right moves the launcher, and it opens there from then on. \
         Double-click the handle to put it back in the middle.",
        Config::side_drag,
        "sideDrag",
    );
    vec![keep_bottom, push, side]
}

/// The deck's names and its pills' corners.
fn deck_look(ui: &mut Ui) -> Vec<El> {
    let mut deck = vec![
        ui.switch(
            "Names under deck icons",
            "Off shows just the icons; hovering still shows the name.",
            Config::deck_labels,
            "deckLabels",
        ),
        ui.switch(
            "Name in the chip",
            "The chosen item's chip in the input shows its name beside its icon; off, it's just the icon in a circle.",
            Config::chip_label,
            "chipLabel",
        ),
    ];
    deck.extend(corner_items(ui, 4, 8));
    deck
}

/// The panel's corners, the handles' plates and the gaps between the parts.
fn corners_and_gaps(ui: &mut Ui, config: &Config) -> Vec<El> {
    let mut corners = vec![ui.switch(
        "Corners rounded by hand",
        "Off: the panel's corners are as round as fits the chosen tab, which nests in them with the same room all the \
         way round. On: the panel's corners are as round as the slider below says, and each corner has a handle to \
         drag.",
        Config::bevel_corners,
        "bevelCorners",
    )];
    corners.extend(corner_items(ui, 0, 4));
    corners.extend(corner_items(ui, 8, 10));
    corners.push(ui.switch(
        "Handle plates",
        "The handles above the launcher and under the popup sit on half pills, like the side buttons.",
        Config::handle_plates,
        "handlePlates",
    ));
    let joined = [("0", "Joined"), ("2", "2 px"), ("4", "4 px"), ("6", "6 px"), ("10", "10 px"), ("16", "16 px")];
    corners.push(ui.number_choice(
        "Gaps",
        "Room between the panel and what sits beside it: the side buttons, the handles' plates, and the popup. Joined \
         puts them right against the panel, sharing its border.",
        "gap",
        &joined,
        config.gap() as u64,
    ));
    let mut own: Vec<(&str, &str)> = vec![("1000", "Same as the gaps")];
    own.extend(joined);
    corners.push(ui.number_choice(
        "Side buttons' gap",
        "Room between the panel and the esc and open buttons.",
        "buttonGap",
        &own,
        own_gap(config, "buttonGap"),
    ));
    corners.push(ui.number_choice(
        "Handles' gap",
        "Room between the panels and the handles' plates.",
        "handleGap",
        &own,
        own_gap(config, "handleGap"),
    ));
    corners.push(ui.switch(
        "Square corners where parts meet",
        "With room between them, the panel's corner next to a side button is square. Joined parts always meet square.",
        Config::square_joins,
        "squareJoins",
    ));
    corners
}

/// The glow's settings. Each is saved once its slider is let go; the launcher shows it as set.
fn glow_group(ui: &Ui) -> El {
    let style = ui.config().glow_style();
    let mut items: Vec<El> = GLOW_KNOBS
        .iter()
        .map(|knob| {
            let key = knob.key;
            let unit = if key == "glowDepth" { " px" } else { "%" };
            let control = ui.slider(
                key,
                (knob.get)(&style),
                knob.min,
                knob.max,
                &|v| format!("{v:.0}{unit}"),
                200.0,
                move |p, v, done| {
                    if done {
                        p.sliding = None;
                        p.save(|c| c.set_number(key, v.max(0.0) as u64));
                    } else {
                        p.sliding = Some((key, v));
                    }
                },
            );
            ui.item(knob.title, knob.description, control)
        })
        .collect();
    items.push(row().py(8.0).child(ui.button("Back to the default glow", |p, _| p.save(|c| c.reset_glow()))));
    ui.group(
        "Glow",
        "The light that shines in from the popup's rim while an answer comes, and flashes when you switch deck items.",
        items,
    )
}

// Animation

/// How many category buttons the Animation page puts in a row.
const TABS_A_ROW: usize = 5;

/// Oryx's own group after the engine's: the gel the chosen tab is made of.
const TAB_GROUP: &str = "Tab";

/// The category holding Goo lab's left panel: the base liquid and the buckets poured from.
const LIQUIDS_GROUP: &str = "Liquids";

/// Whether engine setting `d` has a row here, as in Goo lab: not Goo lab's own controls, nor how
/// many buckets there are and which one pours (the Liquids category's own controls), nor what a
/// liquid has no use for (the gas's own: `settings::liquid_uses`).
fn shown_here(d: &engine::host::settings::Setting) -> bool {
    !engine::host::settings::lab_only(d.name)
        && engine::host::settings::liquid_uses(d.name)
        && d.name != "buckets"
        && d.name != "ink_bucket"
}

/// The base liquid's and the buckets' groups: Goo lab's left panel, here the Liquids category.
fn liquid_group(g: &str) -> bool {
    g == "Base liquid" || g.starts_with("Bucket ")
}

/// The Animation page's categories: Goo lab's liquids panel, then its tabs (the engine's groups
/// in its order), then Oryx's own.
pub(super) fn liquid_groups() -> Vec<&'static str> {
    let mut groups: Vec<&'static str> = vec![LIQUIDS_GROUP];
    for d in engine::host::settings::SETTINGS {
        if shown_here(d) && !liquid_group(d.group) && !groups.contains(&d.group) {
            groups.push(d.group);
        }
    }
    groups.push(TAB_GROUP);
    groups
}

/// How many buckets there are (Pouring › Buckets).
fn bucket_count(vals: &[f32]) -> usize {
    use engine::host::settings::{MOST_BUCKETS, S};
    (vals[S::BUCKETS as usize].round() as usize).clamp(1, MOST_BUCKETS)
}

/// Changes the buckets as the engine does (`engine::host::Host::add_bucket`, `remove_bucket`)
/// and saves every setting that changed; the running liquid sees a bucket taken away
/// (`EngineGoo::set_engine`) and turns its liquid back into base liquid.
fn change_buckets(p: &mut Page, f: impl FnOnce(&mut engine::host::Host) -> bool) {
    let old = p.config().engine_vals();
    let mut host = engine::host::Host::default();
    host.vals = old.clone();
    if !f(&mut host) {
        return;
    }
    p.save(|c| {
        for (i, d) in engine::host::settings::SETTINGS.iter().enumerate() {
            if host.vals[i] != old[i] {
                c.set_engine(d.name, host.vals[i]);
            }
        }
    });
}

/// Goo lab's liquids panel: which bucket pours, the base liquid and every bucket with its
/// settings, a bucket taken away or added.
fn liquids_rows(ui: &mut Ui) -> Vec<El> {
    use engine::host::settings::{MOST_BUCKETS, S};
    let vals = ui.config().engine_vals();
    let n = bucket_count(&vals);
    let mut out = Vec::new();
    let from = (vals[S::INK_BUCKET as usize].round() as usize).clamp(1, n);
    let names: Vec<String> = (1..=n).map(|k| format!("Bucket {k}")).collect();
    let choices: Vec<(&str, &str)> = names.iter().map(|b| (b.as_str(), b.as_str())).collect();
    let pour = ui.choice(
        "Pour from",
        "The bucket a tab switch pours from, as Goo lab's \"Pour from\" over its liquid.",
        "ink_bucket",
        &choices,
        &names[from - 1],
        move |p, picked| {
            if let Some(k) = picked.strip_prefix("Bucket ").and_then(|k| k.parse::<f32>().ok()) {
                p.save(|c| c.set_engine("ink_bucket", k));
            }
        },
    );
    out.push(ui.group(
        "",
        "The base liquid the shape holds, and the buckets you pour from: each mixes into the water by its share.",
        vec![pour],
    ));
    let base = engine_rows(ui, "Base liquid");
    out.push(ui.group("Base liquid", "", base));
    for k in 1..=n {
        let title = format!("Bucket {k}");
        let mut rows = engine_rows(ui, &title);
        if n > 1 {
            rows.push(row().py(8.0).child(ui.button("Remove", move |p, _| change_buckets(p, |h| h.remove_bucket(k)))));
        }
        out.push(ui.group(&title, "", rows));
    }
    if n < MOST_BUCKETS {
        out.push(row().py(8.0).child(ui.button("Add bucket", |p, _| change_buckets(p, |h| h.add_bucket().is_some()))));
    }
    out
}

/// The liquid in the chosen tab's frame, laid out as Goo lab's settings: a tab for each of the
/// engine's categories (the same settings, names, units and steps, one list for both), and
/// Oryx's own gel body.
pub(super) fn animation(ui: &mut Ui) -> Vec<El> {
    let groups = liquid_groups();
    let group = groups.iter().copied().find(|g| *g == ui.p.liquid_group).unwrap_or(groups[0]);
    // The categories in rows of a few each, every one in view at any window width (a row that
    // was to wrap ran off the page's edge: Olex 2026-12-15, "where is text category i dont see").
    let mut tabs = col().w_full().gap(6.0).py(2.0);
    for line in groups.chunks(TABS_A_ROW) {
        let mut buttons = row().gap(6.0);
        for g in line {
            let g = *g;
            buttons = buttons.child(
                Button::new(g)
                    .variant(if g == group { ButtonVariant::Contrast } else { ButtonVariant::Ghost })
                    .on_press(move |p: &mut Page| p.liquid_group = g)
                    .build(ui.k),
            );
        }
        tabs = tabs.child(buttons);
    }
    let reset = row().py(8.0).child(ui.button("Back to the default liquid", |p, _| p.save(|c| c.reset_goo())));
    let shown = if group == LIQUIDS_GROUP {
        let mut out = liquids_rows(ui);
        out.push(reset);
        out
    } else {
        let mut items = if group == TAB_GROUP { tab_rows(ui) } else { engine_rows(ui, group) };
        items.push(reset);
        let about = if group == TAB_GROUP {
            "The gel the chosen tab is made of: how it's thrown from pill to pill, stretches and lands."
        } else {
            "The engine's settings, as Goo lab shows them: one list for both."
        };
        vec![ui.group(group, about, items)]
    };
    let mut out = vec![tabs];
    out.extend(shown);
    out.push(
        ui.group(
            "Debug",
            "",
            vec![ui.switch(
                "Engine debug line",
                "Under the input, Goo lab's readout of the liquid (frames and steps a second, a step's time, the grid, \
                 the Detail and Feature size it's drawn at), then the frame-time governor as it runs (power mode, frame \
                 rate, liquid cells, the frame's work against its budget) and how far the frame record has got. The \
                 record itself is always kept, in %LOCALAPPDATA%\\Oryx\\engine-frames.csv.",
                Config::engine_debug,
                "engineDebug",
            )],
        ),
    );
    out
}

/// Engine group `group`'s rows: a slider each (over the logarithm for those spanning decades),
/// a switch for an on/off one, a choice's list (the surface pattern, Power).
fn engine_rows(ui: &mut Ui, group: &str) -> Vec<El> {
    use engine::host::settings::{self, SETTINGS};
    let vals = ui.config().engine_vals();
    let mut items = Vec::new();
    for (i, d) in SETTINGS.iter().enumerate() {
        if d.group != group || !shown_here(d) || !settings::shown(i, &vals) {
            continue;
        }
        let (name, v) = (d.name, vals[i]);
        // A choice (the surface pattern, Performance › Power): the engine's list.
        if let Some(list) = settings::options(name) {
            let now = list[(v.round().max(0.0) as usize).min(list.len() - 1)];
            let choices: Vec<(&str, &str)> = list.iter().map(|s| (*s, *s)).collect();
            items.push(ui.choice(d.label, d.about, name, &choices, now, move |p, picked| {
                if let Some(k) = list.iter().position(|s| *s == picked) {
                    p.save(|c| c.set_engine(name, k as f32));
                }
            }));
            continue;
        }
        if d.min == 0.0 && d.max == 1.0 && d.step == 1.0 {
            items.push(ui.switch_with(d.label, d.about, v > 0.5, move |p, on| {
                p.save(|c| c.set_engine(name, if on { 1.0 } else { 0.0 }))
            }));
            continue;
        }
        let control = ui.fine_slider(name, v, (d.min, d.max, d.step), settings::log_scale(name), move |p, v| {
            p.save(|c| c.set_engine(name, v))
        });
        items.push(ui.item(d.label, d.about, control));
    }
    items
}

/// Oryx's own rows: the tab's (each a whole number in its units); its gel body is the engine's Gel body group.
fn tab_rows(ui: &mut Ui) -> Vec<El> {
    let physics = ui.config().goo_physics();
    let mut items = Vec::new();
    for knob in oryx_win::goo::KNOBS.iter().filter(|k| oryx_win::goo::oryx_own(k)) {
        let (key, unit) = (knob.key, knob.unit);
        let format = move |v: f32| format!("{v:.0}{unit}");
        let control = ui.slider(key, (knob.get)(&physics), knob.min, knob.max, &format, 200.0, move |p, v, _| {
            let value = v as i64;
            if p.config().signed_of(key) != Some(value) {
                p.save(|c| c.set_signed(key, value));
            }
        });
        items.push(ui.item(knob.title, knob.description, control));
    }
    items
}

// Files

pub(super) fn files(ui: &mut Ui) -> Vec<El> {
    let buttons = row()
        .gap(8.0)
        .py(8.0)
        .child(ui.button("Open the settings file", |p, _| crate::open_path(&p.store.path)))
        .child(ui.button("Open the settings folder", |_, _| crate::open_path(&paths::config_dir())))
        .child(ui.button("Open the logs folder", |_, _| crate::open_path(&paths::log_dir())))
        .child(ui.button("Export settings", |_, tx| export_settings(tx)));
    vec![ui.group(
        "",
        "Settings live in one JSON file; changes made there by hand show up the next time the launcher opens.",
        vec![buttons],
    )]
}

/// Saves a copy of the settings file where the user picks, then shows it in Explorer.
fn export_settings(tx: &mut Tx) {
    let home = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from).unwrap_or_else(paths::config_dir);
    let documents = home.join("Documents");
    let folder = if documents.is_dir() { documents } else { home };
    let options = FileDialogOptions {
        title: "Export settings".into(),
        directory: Some(folder),
        file_name: Some("oryx-settings.json".into()),
        ..Default::default()
    }
    .filter("Settings", &["json"]);
    tx.save_file(options, |p: &mut Page, result, _| {
        let Ok(Some(path)) = result else { return };
        match p.config().save(&path) {
            Ok(()) => {
                log::info!("config: exported");
                let _ = std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
            }
            Err(err) => log::warn!("config: couldn't export it: {err}"),
        }
    });
}
