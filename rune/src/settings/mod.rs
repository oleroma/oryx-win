//! Oryx (Rune)'s Settings, as the GPUI Oryx's Settings window has them: the same pages, in the
//! same order, with the same settings. They save to the same settings file, so a change in either
//! shows in both.
//!
//! While the GPUI Oryx runs, it has the keyboard hook: Oryx (Rune) saves shortcut remaps and hotkey
//! taps, and the GPUI Oryx takes them up when its launcher next shows, as it does for a change made
//! to the file by hand.

mod deck;
mod pages;
mod sources;

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use oryx_win::config::{Choice, Config};
use oryx_win::hotkey::HotkeyFor;
use oryx_win::sys::{ai, engine_update, kiwix};
use rune::{
    App, AppHandle, AppSpec, Cx, El, KeyEvent, Pixels, ScrollSpec, TextEdit, TextStyle, Tx, WindowSpec, col, el, row,
    text, text_input,
};
use rune_kit::{Button, ButtonVariant, Kit, Placement, Select, SelectAppearance, Slider, Switch, popover};

use crate::store::Store;

thread_local! {
    static OPEN: RefCell<Option<(AppHandle<Page>, rune::WindowHandle)>> = const { RefCell::new(None) };
}

/// The launcher's icons, for the deck board: apps' by id and websites' by host.
#[derive(Clone, Default)]
pub struct Icons {
    pub apps: HashMap<String, Pixels>,
    pub sites: HashMap<String, Pixels>,
}

/// Opens Settings, or brings them to front; `item` opens that deck item's editor.
pub fn open(item: Option<String>, icons: Icons) {
    if let Some((me, window)) = OPEN.with(|o| o.borrow().clone()) {
        me.update(move |page, _| {
            page.store.reload_if_changed();
            page.icons = icons;
            if item.is_some() {
                page.tab = Tab::Deck;
                page.select(item);
            }
        });
        window.focus();
        return;
    }
    let mut spec = AppSpec::new("Oryx (Rune) settings", (900.0, 660.0), || unreachable!(), view);
    spec.poll = Some(poll);
    let app = App::new(spec);
    let me = app.handle();
    let app = app
        .init(move || {
            let mut page = Page::new(icons.clone());
            page.select(item.clone());
            page
        })
        .on_window_released(|_| OPEN.with(|o| *o.borrow_mut() = None));
    let window = rune::open_window(WindowSpec::from_app("settings", app));
    window.focus();
    OPEN.with(|o| *o.borrow_mut() = Some((me, window)));
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Deck,
    General,
    Search,
    Keyboard,
    Ai,
    Sources,
    Look,
    Animation,
    Files,
}

/// The deck first: it's what Settings are opened for most, and right-click on an item lands there.
const TABS: [(Tab, &str); 9] = [
    (Tab::Deck, "Deck"),
    (Tab::General, "General"),
    (Tab::Search, "Search"),
    (Tab::Keyboard, "Keyboard"),
    (Tab::Ai, "AI"),
    (Tab::Sources, "Sources"),
    (Tab::Look, "Look"),
    (Tab::Animation, "Animation"),
    (Tab::Files, "Files"),
];

/// A deck item being dragged on the board: which, where the pointer took hold of it on the board,
/// how far it has moved, whether it has moved enough to be a drag, and the gap it would drop into
/// (row, place among the row's other items).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Dragging {
    pub index: usize,
    pub from: (f32, f32),
    pub cell: (f32, f32),
    pub moved: (f32, f32),
    pub live: bool,
    pub slot: Option<(usize, usize)>,
}


/// What a shortcut pressed in Settings is recorded for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Recording {
    /// One side of a remap: its place in the list, and whether it's the "to" side.
    Remap { index: usize, to: bool },
    /// One Oryx's launcher hotkey.
    Hotkey(HotkeyFor),
}

pub struct Page {
    pub(crate) store: Store,
    pub(crate) tab: Tab,
    pub(crate) icons: Icons,
    /// The apps as the launcher found them: (id, name), by name.
    pub(crate) apps: Vec<(String, String)>,
    /// The deck item being edited, by id.
    pub(crate) selected: Option<String>,
    /// The dropdown or popover that's open, by key.
    pub(crate) open: Option<String>,
    pub(crate) server: TextEdit,
    pub(crate) instruction: TextEdit,
    /// A Hugging Face model name typed to download, like `unsloth/Qwen3-8B-GGUF:Q4_K_M`.
    pub(crate) model_draft: TextEdit,
    /// The AI page's list of models to download, opened with its + button.
    pub(crate) show_downloads: bool,
    /// What's typed to search the Kiwix catalog, and the language to search in ("" for all).
    pub(crate) source_query: TextEdit,
    pub(crate) source_lang: String,
    /// The edited item's fields.
    pub(crate) label: TextEdit,
    pub(crate) template: TextEdit,
    pub(crate) glyph: TextEdit,
    /// The Animation page's category shown (its tab, as Goo lab's).
    pub(crate) liquid_group: &'static str,
    /// The search box of the remap app checklist that's open.
    pub(crate) app_search: TextEdit,
    /// What waits for a shortcut to be pressed.
    pub(crate) recording: Option<Recording>,
    /// Says why the last recorded shortcut wasn't taken.
    pub(crate) key_note: Option<&'static str>,
    /// The remap whose Delete is waiting to be confirmed.
    pub(crate) deleting: Option<usize>,
    /// A slider being moved whose setting is saved once it's let go: its key and value.
    pub(crate) sliding: Option<(&'static str, f32)>,
    pub(crate) drag: Option<Dragging>,
    /// The model server's, the sources', the file icons' and the engine update's versions last drawn.
    seen: (u64, u64, u64, u64),
    looked: Option<Instant>,
}

impl Page {
    fn new(icons: Icons) -> Page {
        let mut apps: Vec<(String, String)> = oryx_win::sys::catalog::load_cached()
            .0
            .map(|apps| apps.into_iter().map(|a| (a.id, a.name)).collect())
            .unwrap_or_default();
        apps.sort_by_key(|(_, name)| name.to_lowercase());
        let store = Store::load();
        // The Sources page opens on the newest English books, until something else is searched.
        if kiwix::state().catalog.is_none() {
            kiwix::search_catalog(String::new(), "eng".into());
        }
        Page {
            server: TextEdit::new(store.config.ai_server()),
            instruction: TextEdit::new(store.config.ai_instruction_text()),
            store,
            tab: Tab::Deck,
            icons,
            apps,
            selected: None,
            open: None,
            model_draft: TextEdit::new(""),
            show_downloads: false,
            source_query: TextEdit::new(""),
            source_lang: "eng".into(),
            label: TextEdit::new(""),
            template: TextEdit::new(""),
            glyph: TextEdit::new(""),
            liquid_group: "Performance",
            app_search: TextEdit::new(""),
            recording: None,
            key_note: None,
            deleting: None,
            sliding: None,
            drag: None,
            seen: (0, 0, 0, 0),
            looked: None,
        }
    }

    /// Saves a change to the settings, over any change the GPUI Oryx made meanwhile.
    pub(crate) fn save(&mut self, f: impl FnOnce(&mut Config)) {
        self.store.reload_if_changed();
        self.store.update(f);
    }

    pub(crate) fn config(&self) -> &Config {
        &self.store.config
    }

    pub(crate) fn dark(&self) -> bool {
        crate::window::dark(&self.store.config)
    }

    pub(crate) fn toggle(&mut self, key: &str) {
        self.open = if self.open.as_deref() == Some(key) { None } else { Some(key.to_string()) };
    }
}

/// Settings follow the model server, the sources' downloads and the settings file as they change.
fn poll(page: &mut Page, _: f64, tx: &mut Tx) -> bool {
    tx.wake_after(Duration::from_millis(250));
    let mut changed = page.store.reload_if_changed();
    if page.looked.is_none_or(|at| at.elapsed() >= Duration::from_millis(1500)) {
        page.looked = Some(Instant::now());
        ai::look(ai::Setup::from(&page.store.config));
    }
    let now = (ai::version(), kiwix::version(), crate::file_icon::version(), engine_update::version());
    if now != page.seen {
        page.seen = now;
        changed = true;
    }
    changed
}

pub(crate) const BODY: TextStyle = TextStyle::new(14.0, 400.0);
pub(crate) const SMALL: TextStyle = TextStyle::new(12.0, 400.0);
const HEADING: TextStyle = TextStyle::new(20.0, 600.0);
const GROUP: TextStyle = TextStyle::new(13.0, 600.0);
/// How wide the controls on the right are.
pub(crate) const CONTROL: f32 = 280.0;
/// The widest a dropdown grows to show its longest choice whole, and roughly how wide a letter
/// of `BODY` and the room round the text and its arrow are, in points.
const DROPDOWN_MAX: f32 = 460.0;
const BODY_LETTER: f32 = 7.4;
const DROPDOWN_ROOM: f32 = 56.0;

/// A dropdown's width: enough for its longest choice, between `CONTROL` and `DROPDOWN_MAX`.
/// `v` as Goo lab writes it: with as many decimals as `step` needs, or (None: a log slider's) to
/// three figures, as 0.0082, 1.25, 340.
fn fine_text(v: f32, step: Option<f32>) -> String {
    let places = match step {
        None => (2 - v.abs().max(1e-9).log10().floor() as i32).clamp(0, 4) as usize,
        Some(s) if s < 0.01 => 3,
        Some(s) if s < 0.1 => 2,
        Some(s) if s < 1.0 => 1,
        Some(_) => 0,
    };
    format!("{v:.places$}")
}

fn dropdown_width(labels: &[&str]) -> f32 {
    let longest = labels.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    (longest as f32 * BODY_LETTER + DROPDOWN_ROOM).clamp(CONTROL, DROPDOWN_MAX)
}

/// What a page is built with: the page, the kit, and the popups that open over it.
pub(crate) struct Ui<'a> {
    pub p: &'a Page,
    pub k: &'a Kit,
    pub layer: Vec<El>,
}

impl Ui<'_> {
    pub fn config(&self) -> &Config {
        &self.p.store.config
    }

    /// One setting: its name and what it does on the left, its control on the right.
    pub fn item(&self, title: &str, description: &str, control: El) -> El {
        let k = self.k;
        let mut words =
            col().grow(1.0).gap(2.0).child(text(title.to_string()).font(BODY).color(k.c.text_base).wrap());
        if !description.is_empty() {
            words = words.child(text(description.to_string()).font(SMALL).color(k.c.text_muted).wrap());
        }
        row().w_full().py(10.0).gap(24.0).items_center().child(words).child(control)
    }

    /// Muted text across the page.
    pub fn note(&self, words: &str) -> El {
        text(words.to_string()).font(SMALL).color(self.k.c.text_muted).wrap().py(6.0)
    }

    /// Settings under a title and what they're about, with a line between each.
    pub fn group(&self, title: &str, description: &str, items: Vec<El>) -> El {
        let k = self.k;
        let mut out = col().w_full();
        if !title.is_empty() {
            out = out.child(text(title.to_string()).font(GROUP).color(k.c.text_base).pt(12.0).pb(2.0));
        }
        if !description.is_empty() {
            out = out.child(text(description.to_string()).font(SMALL).color(k.c.text_muted).wrap().pb(4.0));
        }
        for (n, item) in items.into_iter().enumerate() {
            if n > 0 {
                out = out.child(el().w_full().h(1.0).fill(k.c.border_muted));
            }
            out = out.child(item);
        }
        out.pb(12.0)
    }

    pub fn switch(&self, title: &str, description: &str, get: fn(&Config) -> bool, key: &'static str) -> El {
        let on = get(self.config());
        let control = Switch::new(on)
            .label(title.to_string())
            .hide_label()
            .on_toggle(move |p: &mut Page| p.save(|c| c.set_flag(key, !on)))
            .build(self.k);
        self.item(title, description, control)
    }

    /// A switch that does more than save its setting.
    pub fn switch_with(&self, title: &str, description: &str, on: bool, set: impl Fn(&mut Page, bool) + 'static) -> El {
        let control = Switch::new(on)
            .label(title.to_string())
            .hide_label()
            .on_toggle(move |p: &mut Page| set(p, !on))
            .build(self.k);
        self.item(title, description, control)
    }

    /// A dropdown of `choices` (value, label), showing `now`'s label; `set` gets the value picked.
    pub fn dropdown(
        &mut self,
        key: &str,
        choices: Vec<(String, String)>,
        now: &str,
        set: impl Fn(&mut Page, &str) + Clone + 'static,
    ) -> El {
        self.dropdown_tx(key, choices, now, move |p, v, _| set(p, v))
    }

    /// A dropdown whose choice can open a file picker or the like.
    pub fn dropdown_tx(
        &mut self,
        key: &str,
        choices: Vec<(String, String)>,
        now: &str,
        set: impl Fn(&mut Page, &str, &mut Tx) + Clone + 'static,
    ) -> El {
        // The kit hands back the label picked, so no two may be the same.
        let choices = oryx_win::labels::distinct(choices);
        let labels: Vec<&str> = choices.iter().map(|(_, l)| l.as_str()).collect();
        let current = choices.iter().find(|(v, _)| v == now).map(|(_, l)| l.as_str());
        let open = self.p.open.as_deref() == Some(key);
        let toggle_key = key.to_string();
        let pick = choices.clone();
        let width = dropdown_width(&labels);
        Select::new(key.to_string(), &labels)
            .appearance(SelectAppearance::Field)
            .width(width)
            .menu_width(width)
            .current(current)
            .placeholder(now.to_string())
            .open(open)
            .on_toggle(move |p: &mut Page| p.toggle(&toggle_key))
            .on_close(|p: &mut Page| p.open = None)
            .on_choose(move |p: &mut Page, label: &str, tx: &mut Tx| {
                p.open = None;
                if let Some((value, _)) = pick.iter().find(|(_, l)| l == label) {
                    set(p, value, tx);
                }
            })
            .build(self.k, &mut self.layer)
    }

    /// A setting picked from a dropdown.
    pub fn choice(
        &mut self,
        title: &str,
        description: &str,
        key: &str,
        choices: &[(&str, &str)],
        now: &str,
        set: impl Fn(&mut Page, &str) + Clone + 'static,
    ) -> El {
        let choices = choices.iter().map(|(v, l)| (v.to_string(), l.to_string())).collect();
        let control = self.dropdown(key, choices, now, set);
        self.item(title, description, control)
    }

    /// A setting picked from a few `choices` (choice, label), saved as it's picked.
    pub fn pick<C: Choice>(&mut self, title: &str, description: &str, choices: &[(C, &str)]) -> El {
        self.pick_then(title, description, choices, |_| {})
    }

    /// A choice that does more once it's saved.
    pub fn pick_then<C: Choice>(
        &mut self,
        title: &str,
        description: &str,
        choices: &[(C, &str)],
        then: impl Fn(&mut Page) + Clone + 'static,
    ) -> El {
        let now = self.config().choice::<C>().key();
        let choices: Vec<(&str, &str)> = choices.iter().map(|&(choice, label)| (choice.key(), label)).collect();
        self.choice(title, description, C::NAME, &choices, now, move |p, v| {
            p.save(|c| c.set_choice(C::parse(v)));
            then(p);
        })
    }

    /// A text setting saved as it's typed.
    pub fn text_choice(
        &mut self,
        title: &str,
        description: &str,
        key: &'static str,
        choices: &[(&str, &str)],
        now: &str,
    ) -> El {
        self.choice(title, description, key, choices, now, move |p, v| p.save(|c| c.set_text(key, v)))
    }

    /// A number setting picked from a dropdown.
    pub fn number_choice(
        &mut self,
        title: &str,
        description: &str,
        key: &'static str,
        choices: &[(&str, &str)],
        now: u64,
    ) -> El {
        self.choice(title, description, key, choices, &now.to_string(), move |p, v| {
            if let Ok(v) = v.parse() {
                p.save(|c| c.set_number(key, v));
            }
        })
    }

    pub fn button(&self, label: &str, f: impl Fn(&mut Page, &mut Tx) + 'static) -> El {
        Button::new(label.to_string()).variant(ButtonVariant::Outline).on_press_tx(f).build(self.k)
    }

    pub fn button_off(&self, label: &str, off: bool, f: impl Fn(&mut Page, &mut Tx) + 'static) -> El {
        Button::new(label.to_string()).variant(ButtonVariant::Outline).disabled(off).on_press_tx(f).build(self.k)
    }

    /// A text field: `pick` finds its text, `changed` runs as it's typed.
    pub fn field(
        &self,
        edit: &TextEdit,
        key: &str,
        placeholder: &str,
        width: f32,
        pick: fn(&mut Page) -> &mut TextEdit,
        changed: fn(&mut Page),
    ) -> El {
        let k = self.k;
        text_input(edit, BODY)
            .key(key.to_string())
            .label(placeholder.to_string())
            .single_line()
            .w(width)
            .px(8.0)
            .py(6.0)
            .radius(6.0)
            .border(1.0, k.c.border_base)
            .color(k.c.text_base)
            .placeholder(placeholder.to_string(), k.c.text_faint)
            .on_edit(pick)
            .on_input_change(move |p: &mut Page, _| changed(p))
    }

    /// A slider with its value beside it. `save` runs as it moves (`done` once it's let go).
    #[allow(clippy::too_many_arguments)]
    pub fn slider(
        &self,
        key: &'static str,
        now: f32,
        min: f32,
        max: f32,
        show: &dyn Fn(f32) -> String,
        width: f32,
        save: impl Fn(&mut Page, f32, bool) + 'static,
    ) -> El {
        let k = self.k;
        let value = match self.p.sliding {
            Some((sliding, value)) if sliding == key => value,
            _ => now.round(),
        };
        let shown = show(value);
        let slider = Slider::new(format!("slider-{key}"), value)
            .range(min..=max)
            .step(1.0)
            .label(key.to_string())
            .hide_label()
            .value_text(shown.clone())
            .width(width)
            .on_change(move |p: &mut Page, v: f32, done: bool| save(p, v.round(), done))
            .build(k);
        row().gap(12.0).items_center().child(slider).child(text(shown).font(SMALL).color(k.c.text_muted).w(132.0))
    }

    /// A slider over `lo..=hi` in steps of `step` (0: smooth), as Goo lab's: over the value's
    /// logarithm when `log` (a hundredth of a tenfold a step), its value written with as many
    /// decimals as the step needs. `save` runs as it moves.
    pub fn fine_slider(
        &self,
        key: &'static str,
        now: f32,
        (lo, hi, step): (f32, f32, f32),
        log: bool,
        save: impl Fn(&mut Page, f32) + 'static,
    ) -> El {
        let k = self.k;
        let fine = if step > 0.0 { step } else { (hi - lo) / 1000.0 };
        let shown = fine_text(now, if log { None } else { Some(fine) });
        let (at, from, to, by) =
            if log { (now.max(lo).log10(), lo.log10(), hi.log10(), 0.01) } else { (now, lo, hi, fine) };
        let slider = Slider::new(format!("slider-{key}"), at)
            .range(from..=to)
            .step(by)
            .label(key.to_string())
            .hide_label()
            .value_text(shown.clone())
            .width(200.0)
            .on_change(move |p: &mut Page, v: f32, _| {
                save(p, if log { 10f32.powf(v).clamp(lo, hi) } else { v.clamp(lo, hi) })
            })
            .build(k);
        row().gap(12.0).items_center().child(slider).child(text(shown).font(SMALL).color(k.c.text_muted).w(132.0))
    }

    /// A popover under the element keyed `anchor`, closed by a press outside it.
    pub fn popover(&mut self, anchor: &str, content: El) {
        let k = self.k;
        self.layer.push(rune_kit::scrim(format!("{anchor}-scrim"), |p: &mut Page| p.open = None));
        let surface = popover::raised(k, content.padding(8.0), k.radius.md);
        self.layer.push(popover::anchored(k, surface, anchor, Placement::BottomStart, 4.0));
    }
}

fn view(page: &Page, cx: &mut Cx<Page>) -> El {
    let _ = cx;
    let k = Kit::neutral(page.dark());
    let c = &k.c;
    let mut tabs = col().w(200.0).h_full().padding(8.0).gap(2.0);
    for (tab, name) in TABS {
        let on = page.tab == tab;
        let mut line = el()
            .key(format!("tab-{name}"))
            .w_full()
            .px(12.0)
            .py(8.0)
            .radius(6.0)
            .child(text(name).font(BODY).color(if on { c.text_base } else { c.text_muted }))
            .on_press(move |p: &mut Page| {
                p.tab = tab;
                p.open = None;
                p.recording = None;
                p.key_note = None;
                p.deleting = None;
            });
        if on {
            line = line.fill(c.surface_hover);
        }
        tabs = tabs.child(line);
    }
    let mut ui = Ui { p: page, k: &k, layer: Vec::new() };
    let (title, parts) = match page.tab {
        Tab::Deck => ("Deck", deck::page(&mut ui)),
        Tab::General => ("General", pages::general(&mut ui)),
        Tab::Search => ("Search", pages::search(&mut ui)),
        Tab::Keyboard => ("Keyboard", pages::keyboard(&mut ui)),
        Tab::Ai => ("AI", sources::ai(&mut ui)),
        Tab::Sources => ("Sources", sources::sources(&mut ui)),
        Tab::Look => ("Look", pages::look(&mut ui)),
        Tab::Animation => ("Animation", pages::animation(&mut ui)),
        Tab::Files => ("Files", pages::files(&mut ui)),
    };
    let mut body = col().w_full().px(28.0).py(20.0).gap(4.0).child(text(title).font(HEADING).color(c.text_base));
    for part in parts {
        body = body.child(part);
    }
    let mut layer = std::mem::take(&mut ui.layer);
    // While a shortcut is recorded, keys go to it first, whatever has focus.
    if page.recording.is_some() {
        layer.push(el().key("recorder").absolute(0.0, 0.0).size(1.0, 1.0).key_layer(pages::record_key));
    }
    let base = row()
        .w_full()
        .h_full()
        .fill(c.page)
        .key_layer(|p: &mut Page, ev: &KeyEvent, tx: &mut Tx| {
            if ev.is_command('w') {
                tx.close_window();
                return true;
            }
            if ev.key == rune::Key::Escape && p.open.is_some() {
                p.open = None;
                return true;
            }
            false
        })
        .child(tabs)
        .child(el().w(1.0).h_full().fill(c.border_muted))
        .child(col().key(format!("page-{title}")).grow(1.0).h_full().scroll(ScrollSpec::default()).child(body));
    rune_kit::root(base, layer)
}
