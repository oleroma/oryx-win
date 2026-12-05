//! The deck: rows of items that take the typed text somewhere, and the recipes that hand text to
//! apps. Ported from Android Oryx (`model/DeckItem.kt`, `Actions.kt`), keeping its semantics.

use crate::config::{Choice, as_text};
use crate::search::fold;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const MAX_ROWS: usize = 6;
pub const DEFAULT_ROWS: usize = 2;

/// What a deck item does when it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    /// Opens an app, or hands it the text through its recipe.
    App,
    /// Runs a command in Windows Terminal.
    Terminal,
    /// Opens a link; `{q}` in the template takes the encoded text.
    Link,
    /// Copies the text.
    Copy,
    /// Offers the text to the Windows share dialog.
    Share,
    /// Saved text with the typed text added, then copied, shared, sent to an app or opened as a link.
    Text,
    /// Starts a timer; the template (or typed text) is its length.
    Timer,
    /// Opens an `ms-settings:` page.
    Settings,
    /// Starts a screen snip.
    Screenshot,
    /// Answers the text with the local model; the template is extra instruction for it.
    Ask,
}

impl ItemKind {
    pub const ALL: [ItemKind; 10] = [
        ItemKind::App,
        ItemKind::Terminal,
        ItemKind::Link,
        ItemKind::Copy,
        ItemKind::Share,
        ItemKind::Text,
        ItemKind::Timer,
        ItemKind::Settings,
        ItemKind::Screenshot,
        ItemKind::Ask,
    ];

    /// The name kept in the config file.
    pub fn name(self) -> &'static str {
        match self {
            ItemKind::App => "app",
            ItemKind::Terminal => "terminal",
            ItemKind::Link => "link",
            ItemKind::Copy => "copy",
            ItemKind::Share => "share",
            ItemKind::Text => "text",
            ItemKind::Timer => "timer",
            ItemKind::Settings => "settings",
            ItemKind::Screenshot => "screenshot",
            ItemKind::Ask => "ask",
        }
    }

    pub fn parse(name: &str) -> Option<ItemKind> {
        ItemKind::ALL.into_iter().find(|kind| kind.name().eq_ignore_ascii_case(name.trim()))
    }

    /// False for items that ignore typed text: clicking them with nothing typed runs them at once.
    pub fn takes_text(self) -> bool {
        !matches!(self, ItemKind::Settings | ItemKind::Screenshot)
    }

    /// Kinds a sentence that matches no app can go to (Return rule 7).
    pub fn receives_sentences(self) -> bool {
        matches!(self, ItemKind::App | ItemKind::Link | ItemKind::Text)
    }
}

/// An icon on the deck. Fields this version doesn't know are kept in `extra`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeckItem {
    pub id: String,
    /// An [ItemKind] name; kept as written so an unknown kind survives a save.
    pub kind: String,
    pub label: String,
    /// App and Text items: the app's id in the app list.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub app: String,
    /// Depends on the kind: an app's recipe template, a link, a command, the saved text, a timer
    /// length, or the system action or Settings page it names.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub template: String,
    /// App items: how the text is handed over; empty picks one ([Method]).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub method: String,
    pub row: usize,
    /// Empty for the app's own icon or the kind's glyph; `app:<id>` for an app's icon;
    /// `file:<path>` for a picture or the first icon in an .ico, .exe or .dll; anything else is
    /// drawn as an emoji or up to three letters.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// Text items: what happens to the text.
    #[serde(with = "as_text", skip_serializing_if = "Choice::is_default")]
    pub then: Then,
    /// Text items: how typed text joins the saved text.
    #[serde(with = "as_text", skip_serializing_if = "Choice::is_default")]
    pub sep: Joiner,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Text items: what happens to the text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Then {
    #[default]
    Copy,
    Share,
    /// Opened as a link.
    Open,
}

impl Choice for Then {
    const NAME: &'static str = "then";
    const ALL: &'static [Self] = &[Then::Copy, Then::Share, Then::Open];

    fn key(self) -> &'static str {
        match self {
            Then::Copy => "",
            Then::Share => "share",
            Then::Open => "open",
        }
    }
}

/// Text items: how typed text joins the saved text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Joiner {
    #[default]
    Space,
    NewLine,
    Nothing,
}

impl Choice for Joiner {
    const NAME: &'static str = "sep";
    const ALL: &'static [Self] = &[Joiner::Space, Joiner::NewLine, Joiner::Nothing];

    fn key(self) -> &'static str {
        match self {
            Joiner::Space => "",
            Joiner::NewLine => "newline",
            Joiner::Nothing => "none",
        }
    }
}

/// Ask items: how this item uses the sources.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AskSources {
    /// As Settings → Sources says.
    #[default]
    Settings,
    /// Searches them and may still answer from the model's own knowledge.
    On,
    /// Answers only from them.
    Only,
    /// Asks the model alone.
    Off,
}

impl Choice for AskSources {
    const NAME: &'static str = "sources";
    const ALL: &'static [Self] = &[AskSources::Settings, AskSources::On, AskSources::Only, AskSources::Off];

    fn key(self) -> &'static str {
        match self {
            AskSources::Settings => "",
            AskSources::On => "on",
            AskSources::Only => "only",
            AskSources::Off => "off",
        }
    }
}

/// Link items: where the page opens. Kept in the item as `popup`: true, false, or none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Opens {
    /// As Settings → Look says for every website.
    #[default]
    Settings,
    /// In the answer popup first.
    Popup,
    Browser,
}

impl Choice for Opens {
    const NAME: &'static str = "popup";
    const ALL: &'static [Self] = &[Opens::Settings, Opens::Popup, Opens::Browser];

    fn key(self) -> &'static str {
        match self {
            Opens::Settings => "",
            Opens::Popup => "popup",
            Opens::Browser => "browser",
        }
    }
}

impl DeckItem {
    pub fn new(kind: ItemKind, label: &str) -> DeckItem {
        DeckItem { id: new_id(label), kind: kind.name().into(), label: label.into(), ..Default::default() }
    }

    pub fn kind(&self) -> Option<ItemKind> {
        ItemKind::parse(&self.kind)
    }

    pub fn takes_text(&self) -> bool {
        self.kind().is_none_or(ItemKind::takes_text)
    }

    /// Ask items: the model this item asks, by the server's name; None follows Settings → AI.
    pub fn model(&self) -> Option<&str> {
        self.extra.get("model").and_then(Value::as_str).filter(|m| !m.trim().is_empty())
    }

    pub fn set_model(&mut self, model: &str) {
        if model.trim().is_empty() {
            self.extra.remove("model");
        } else {
            self.extra.insert("model".into(), Value::from(model.trim()));
        }
    }

    /// Link items: where this one opens.
    pub fn opens(&self) -> Opens {
        match self.extra.get(Opens::NAME).and_then(Value::as_bool) {
            Some(true) => Opens::Popup,
            Some(false) => Opens::Browser,
            None => Opens::Settings,
        }
    }

    pub fn set_opens(&mut self, opens: Opens) {
        match opens {
            Opens::Popup => _ = self.extra.insert(Opens::NAME.into(), Value::Bool(true)),
            Opens::Browser => _ = self.extra.insert(Opens::NAME.into(), Value::Bool(false)),
            Opens::Settings => _ = self.extra.remove(Opens::NAME),
        }
    }

    /// Whether this item opens in the answer popup first, given the setting for every website.
    pub fn opens_in_popup(&self, every: bool) -> bool {
        let popup = match self.opens() {
            Opens::Popup => true,
            Opens::Browser => false,
            Opens::Settings => every,
        };
        self.kind() == Some(ItemKind::Link) && popup
    }

    /// Ask items: how this item uses the sources.
    pub fn sources(&self) -> AskSources {
        self.extra.get(AskSources::NAME).and_then(Value::as_str).map(AskSources::parse).unwrap_or_default()
    }

    pub fn set_sources(&mut self, sources: AskSources) {
        if sources.is_default() {
            self.extra.remove(AskSources::NAME);
        } else {
            self.extra.insert(AskSources::NAME.into(), Value::from(sources.key()));
        }
    }
}

/// A fresh item id: the label made safe, plus the time, so ids stay readable in the config file.
pub fn new_id(label: &str) -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let base: String = fold(label).chars().filter(|c| c.is_ascii_alphanumeric()).take(16).collect();
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    format!("{}-{:x}", if base.is_empty() { "item" } else { &base }, (nanos as u64) ^ u64::from(n))
}

/// The deck as configured: items and how many rows they spread over.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Deck {
    pub rows: usize,
    pub items: Vec<DeckItem>,
}

impl Deck {
    pub fn row_of(&self, item: &DeckItem) -> usize {
        item.row.min(self.rows.max(1) - 1)
    }

    /// Item indexes row by row, each row left to right.
    pub fn rows(&self) -> Vec<Vec<usize>> {
        let mut rows = vec![Vec::new(); self.rows.max(1)];
        for (i, item) in self.items.iter().enumerate() {
            rows[self.row_of(item)].push(i);
        }
        rows
    }

    /// Swaps the item with its neighbour in the same row, left (`-1`) or right (`1`). Returns its
    /// new index, or None when it's already at that end of its row.
    pub fn shift(&mut self, index: usize, step: isize) -> Option<usize> {
        let row = self.rows().into_iter().find(|r| r.contains(&index))?;
        let at = row.iter().position(|&i| i == index)?;
        let other = *row.get(at.checked_add_signed(step)?)?;
        self.items.swap(index, other);
        Some(other)
    }

    /// Moves the item to the end of another row. Returns its new index.
    pub fn move_to_row(&mut self, index: usize, row: usize) -> usize {
        let mut item = self.items.remove(index);
        item.row = row.min(self.rows.max(1) - 1);
        self.items.push(item);
        self.items.len() - 1
    }

    /// Moves the item in front of another one, into that one's row. Returns its new index.
    pub fn move_before(&mut self, index: usize, target: usize) -> usize {
        if index == target {
            return index;
        }
        let row = self.row_of(&self.items[target]);
        let mut item = self.items.remove(index);
        item.row = row;
        let at = if index < target { target - 1 } else { target };
        self.items.insert(at, item);
        at
    }

    /// Takes a row away; the rows below move up, and its items join the row above (or below,
    /// for the first row).
    pub fn remove_row(&mut self, row: usize) {
        if self.rows <= 1 {
            return;
        }
        for item in &mut self.items {
            if item.row > row || (item.row == row && row > 0) {
                item.row -= 1;
            }
        }
        self.rows -= 1;
    }

    /// A copy of the item with its own id, right after it. Returns the copy's index.
    pub fn duplicate(&mut self, index: usize) -> usize {
        let mut copy = self.items[index].clone();
        copy.id = new_id(&copy.label);
        self.items.insert(index + 1, copy);
        index + 1
    }

    /// Sets how many rows the deck has; items on rows that go away move to the last one.
    pub fn set_rows(&mut self, rows: usize) {
        self.rows = rows.clamp(1, MAX_ROWS);
        for item in &mut self.items {
            item.row = item.row.min(self.rows - 1);
        }
    }

    /// Item indexes in display order, which Ctrl+1…9 follow.
    pub fn ordered(&self) -> Vec<usize> {
        self.rows().concat()
    }

    /// Tab and Shift+Tab: the next item to aim the text at, in deck order. The primary item is
    /// skipped, since Return already sends there, unless `with_primary` (Return opens a matching
    /// program instead); past either end it comes back to None.
    pub fn cycle(&self, current: Option<usize>, forward: bool, with_primary: bool) -> Option<usize> {
        let primary = if with_primary { None } else { self.primary() };
        let mut targets: Vec<usize> =
            self.ordered().into_iter().filter(|&i| Some(i) != primary && self.items[i].takes_text()).collect();
        if !forward {
            targets.reverse();
        }
        match current.and_then(|c| targets.iter().position(|&t| t == c)) {
            Some(at) => targets.get(at + 1).copied(),
            None => targets.first().copied(),
        }
    }

    /// The first App, Link or Saved text item in deck order: it receives sentences that match no app.
    pub fn primary(&self) -> Option<usize> {
        self.ordered().into_iter().find(|&i| self.items[i].kind().is_some_and(ItemKind::receives_sentences))
    }
}

/// Encodes text for a URL as Android's `Uri.encode` does: everything but letters, digits and
/// `_-!.~'()*` becomes `%XX` of its UTF-8 bytes, spaces included.
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"_-!.~'()*".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// A Copy item's text: the template with `{q}` filled in, or the typed text when there's no template.
pub fn fill(template: &str, text: &str) -> String {
    if template.trim().is_empty() { text.to_string() } else { template.replace("{q}", text).trim().to_string() }
}

/// A Saved text item's text: what was typed goes where `{q}` is, or is added at the end, joined
/// as `sep` says. For links the typed part is encoded and goes straight after, so
/// `https://x.com/add?item=` + "oat milk" opens `...item=oat%20milk`. With no saved part (empty,
/// or just `{q}`) the typed text is the whole link and is used as typed, like a Link item.
pub fn stored_text(item: &DeckItem, typed: &str) -> String {
    let saved = item.template.as_str(); // never trimmed: a trailing space or new line is the user's choice
    let link = item.then == Then::Open;
    let whole = saved.trim().is_empty() || saved.trim() == "{q}";
    let add = if link && !whole { encode(typed) } else { typed.to_string() };
    if saved.contains("{q}") {
        saved.replace("{q}", &add)
    } else if typed.is_empty() {
        saved.to_string()
    } else if saved.is_empty() {
        typed.to_string()
    } else if link || item.sep == Joiner::Nothing {
        format!("{saved}{add}")
    } else if item.sep == Joiner::NewLine {
        if saved.ends_with('\n') { format!("{saved}{add}") } else { format!("{saved}\n{add}") }
    } else if saved.ends_with(char::is_whitespace) {
        format!("{saved}{add}")
    } else {
        format!("{saved} {add}")
    }
}

/// What a Link item opens, or None when there's nothing to open: a `{q}` link with nothing typed
/// is skipped, as on Android. With no template, the typed text is the link.
pub fn link_target(template: &str, text: &str) -> Option<String> {
    let template = template.trim();
    let text = text.trim();
    let url = if template.is_empty() {
        as_url(text)
    } else if template.contains("{q}") {
        if text.is_empty() {
            return None;
        }
        template.replace("{q}", &encode(text))
    } else {
        template.to_string()
    };
    (!url.is_empty()).then_some(url)
}

/// The file an item's icon comes from, when it has one.
pub fn icon_file(item: &DeckItem) -> Option<&str> {
    item.icon.strip_prefix("file:").filter(|path| !path.is_empty())
}

/// The app whose icon the item shows: the one picked as its icon, else its own app's, unless
/// the icon is a glyph.
pub fn icon_app(item: &DeckItem) -> Option<&str> {
    match item.icon.strip_prefix("app:") {
        Some(id) => Some(id),
        None if (item.icon.is_empty() || item.icon.starts_with("file:")) && !item.app.is_empty() => {
            Some(item.app.as_str())
        }
        None => None,
    }
}

/// The text drawn when no picture shows: the item's glyph, or its name's first letter.
pub fn glyph(item: &DeckItem) -> String {
    if item.icon.is_empty() && item.kind() == Some(ItemKind::Ask) {
        "✨".into()
    } else if item.icon.is_empty() || item.icon.starts_with("app:") || item.icon.starts_with("file:") {
        item.label.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()
    } else {
        item.icon.clone()
    }
}

/// The website a Link item opens, for its icon: `www.google.com` for a Google search. None for
/// links that aren't web pages. The site's icon shows instead of the item's glyph, which stays
/// for when the site's icon can't be had.
pub fn site_host(item: &DeckItem) -> Option<String> {
    if item.kind() != Some(ItemKind::Link) {
        return None;
    }
    let url = item.template.trim().replace("amazon.{amazon}", "{amazon}").replace("{amazon}", "amazon.com");
    // Services that live under another site's address have their own icon elsewhere.
    if let Some((_, host)) = ICON_HOSTS.iter().find(|(prefix, _)| url.starts_with(prefix)) {
        return Some(host.to_string());
    }
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?.split(':').next()?.to_ascii_lowercase();
    let valid = host.contains('.') && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    valid.then_some(host)
}

/// Links whose icon is a service's own rather than its address's: Google Maps is on
/// www.google.com but has its own icon at maps.google.com.
const ICON_HOSTS: &[(&str, &str)] = &[
    ("https://www.google.com/maps", "maps.google.com"),
    ("https://www.google.com/travel/flights", "flights.google.com"),
    ("https://www.google.com/search?udm=28&", "shopping.google.com"),
    ("https://www.google.com/search?udm=2&", "images.google.com"),
    ("https://www.google.com/search?udm=50&", "gemini.google.com"),
];

/// Typed text as a link: kept when it names a scheme (`https:`, `mailto:`), else `https://` is
/// added, so "example.com" opens in the browser rather than failing as a file name.
pub fn as_url(text: &str) -> String {
    let text = text.trim();
    let scheme = text.split_once(':').is_some_and(|(scheme, _)| {
        scheme.len() > 1 && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    });
    if text.is_empty() || scheme { text.to_string() } else { format!("https://{text}") }
}

/// One way to hand text to an app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// Open a web link with the text in it.
    Url,
    /// Open the app's own link scheme, like `spotify:search:{q}`.
    Protocol,
    /// Start the app with the text on its command line.
    Args,
    /// Copy the text, open the app and say so.
    Copy,
}

impl Method {
    pub fn name(self) -> &'static str {
        match self {
            Method::Url => "url",
            Method::Protocol => "protocol",
            Method::Args => "args",
            Method::Copy => "copy",
        }
    }

    pub fn parse(name: &str) -> Option<Method> {
        [Method::Url, Method::Protocol, Method::Args, Method::Copy]
            .into_iter()
            .find(|m| m.name().eq_ignore_ascii_case(name.trim()))
    }
}

/// One step of an app handoff: the method and what it opens or passes (empty for copy).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handoff {
    pub method: Method,
    pub value: String,
}

/// How an App item hands over `text`, in the order to try. The item's own method and template
/// come first; otherwise the app's preset. Copy (copy the text, open the app) always ends the
/// list, and is all an app without a link or command line gets: Oryx never types into other apps.
pub fn app_handoffs(item: &DeckItem, app_name: &str, amazon: &str, text: &str) -> Vec<Handoff> {
    let picked = Method::parse(&item.method);
    let template = item.template.trim();
    let (method, template) = match (picked, template.is_empty()) {
        (Some(method), false) => (method, template.to_string()),
        (Some(Method::Copy), true) => (Method::Copy, String::new()),
        // A method that needs a template but has none: the preset's, if it uses the same method.
        (picked, true) => match preset_for_app(app_name, amazon) {
            Some((method, template)) if picked.is_none_or(|p| p == method) => (method, template),
            _ => (Method::Copy, String::new()),
        },
        (None, false) => (method_of_template(template), template.to_string()),
    };
    let mut handoffs = vec![Handoff { method, value: fill_template(method, &template, text) }];
    if method != Method::Copy {
        handoffs.push(Handoff { method: Method::Copy, value: String::new() });
    }
    handoffs
}

/// Guesses the method of a template written without one: web links are URLs, other schemes are
/// protocols, anything else is command-line arguments.
pub fn method_of_template(template: &str) -> Method {
    let lower = template.trim().to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        Method::Url
    } else if lower.split_once(':').is_some_and(|(s, _)| s.len() > 1 && s.chars().all(|c| c.is_ascii_alphanumeric())) {
        Method::Protocol
    } else {
        Method::Args
    }
}

/// Puts the text into a template: encoded in links, quoted in command lines unless the template
/// quotes `{q}` itself. A template without `{q}` gets the text added at its end.
pub fn fill_template(method: Method, template: &str, text: &str) -> String {
    match method {
        Method::Url | Method::Protocol => {
            if template.contains("{q}") {
                template.replace("{q}", &encode(text))
            } else {
                format!("{template}{}", encode(text))
            }
        }
        Method::Args => {
            let quoted = template.contains("\"{q}\"");
            let value = if quoted { text.replace('"', "\\\"") } else { quote_arg(text) };
            if template.contains("{q}") {
                template.replace("{q}", &value)
            } else {
                format!("{template} {value}").trim().to_string()
            }
        }
        Method::Copy => String::new(),
    }
}

/// Quotes one command-line argument the way Windows programs split them.
pub fn quote_arg(text: &str) -> String {
    if !text.is_empty() && !text.contains([' ', '\t', '"']) {
        return text.to_string();
    }
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in text.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(slashes * 2 + 1));
                out.push('"');
                slashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(slashes));
                out.push(c);
                slashes = 0;
            }
        }
    }
    out.push_str(&"\\".repeat(slashes * 2));
    out.push('"');
    out
}

/// A well-known target: a web search (Link items) or an app's own way to take text.
#[derive(Clone, Copy, Debug)]
pub struct Preset {
    /// Who runs it, to group presets when picking one.
    pub provider: &'static str,
    pub name: &'static str,
    /// Other app names it matches, folded.
    pub aliases: &'static [&'static str],
    pub method: Method,
    /// `{amazon}` stands for the Amazon store's domain.
    pub template: &'static str,
    /// Empty uses the website's own icon.
    pub icon: &'static str,
}

/// A website search, shown with the site's own icon.
const fn web(provider: &'static str, name: &'static str, template: &'static str) -> Preset {
    Preset { provider, name, aliases: &[], method: Method::Url, template, icon: "" }
}

/// A website search with a glyph and the app names it also stands for.
const fn site(
    provider: &'static str,
    name: &'static str,
    aliases: &'static [&'static str],
    template: &'static str,
    icon: &'static str,
) -> Preset {
    Preset { provider, name, aliases, method: Method::Url, template, icon }
}

/// Grouped by company: Google, then Microsoft, then the rest by name.
pub const PRESETS: &[Preset] = &[
    site("Google", "Google", &["google search"], "https://www.google.com/search?q={q}", "G"),
    web("Google", "Gmail", "https://mail.google.com/mail/u/0/#search/{q}"),
    web("Google", "Google AI Mode", "https://www.google.com/search?udm=50&q={q}"),
    web("Google", "Google Drive", "https://drive.google.com/drive/search?q={q}"),
    web("Google", "Google Flights", "https://www.google.com/travel/flights?q={q}"),
    web("Google", "Google Images", "https://www.google.com/search?udm=2&q={q}"),
    site("Google", "Google Maps", &["maps"], "https://www.google.com/maps/search/?api=1&query={q}", "🗺"),
    web("Google", "Google News", "https://news.google.com/search?q={q}"),
    web("Google", "Google Scholar", "https://scholar.google.com/scholar?q={q}"),
    web("Google", "Google Shopping", "https://www.google.com/search?udm=28&q={q}"),
    site(
        "Google",
        "Google Translate",
        &["translate"],
        "https://translate.google.com/?sl=auto&text={q}&op=translate",
        "🌐",
    ),
    site(
        "Google",
        "Play Store",
        &["google play", "google play store"],
        "https://play.google.com/store/search?q={q}&c=apps",
        "▷",
    ),
    site("Google", "YouTube", &[], "https://www.youtube.com/results?search_query={q}", "▶"),
    site("Google", "YouTube Music", &[], "https://music.youtube.com/search?q={q}", "🎵"),
    web("Microsoft", "Bing", "https://www.bing.com/search?q={q}"),
    web("Microsoft", "Bing Maps", "https://www.bing.com/maps?q={q}"),
    web("Microsoft", "Bing Translator", "https://www.bing.com/translator?text={q}"),
    web("Microsoft", "Copilot", "https://copilot.microsoft.com/?q={q}"),
    web("Microsoft", "GitHub", "https://github.com/search?q={q}"),
    web("Microsoft", "LinkedIn", "https://www.linkedin.com/search/results/all/?keywords={q}"),
    web("Microsoft", "Microsoft Learn", "https://learn.microsoft.com/en-us/search/?terms={q}"),
    web("Microsoft", "Microsoft Store", "https://apps.microsoft.com/search?query={q}"),
    web("Airbnb", "Airbnb", "https://www.airbnb.com/s/{q}/homes"),
    web("AliExpress", "AliExpress", "https://www.aliexpress.com/wholesale?SearchText={q}"),
    site("Amazon", "Amazon", &["amazon shopping"], "https://www.amazon.{amazon}/s?k={q}", "🛒"),
    web("Amazon", "Goodreads", "https://www.goodreads.com/search?q={q}"),
    web("Amazon", "IMDb", "https://www.imdb.com/find/?q={q}"),
    web("Amazon", "Twitch", "https://www.twitch.tv/search?term={q}"),
    site("Anthropic", "Claude", &[], "https://claude.ai/new?q={q}", "✳"),
    web("Apple", "Apple Music", "https://music.apple.com/search?term={q}"),
    web("Bluesky", "Bluesky", "https://bsky.app/search?q={q}"),
    web("Booking.com", "Booking.com", "https://www.booking.com/searchresults.html?ss={q}"),
    web("Brave", "Brave Search", "https://search.brave.com/search?q={q}"),
    web(
        "Cambridge Dictionary",
        "Cambridge Dictionary",
        "https://dictionary.cambridge.org/search/english/direct/?q={q}",
    ),
    web("Can I use", "Can I use", "https://caniuse.com/?search={q}"),
    web("crates.io", "crates.io", "https://crates.io/search?q={q}"),
    web("DeepL", "DeepL", "https://www.deepl.com/translator#auto/en/{q}"),
    web("Dictionary.com", "Thesaurus", "https://www.thesaurus.com/browse/{q}"),
    web("Docker Hub", "Docker Hub", "https://hub.docker.com/search?q={q}"),
    web("DuckDuckGo", "DuckDuckGo", "https://duckduckgo.com/?q={q}"),
    web("eBay", "eBay", "https://www.ebay.com/sch/i.html?_nkw={q}"),
    web("Ecosia", "Ecosia", "https://www.ecosia.org/search?q={q}"),
    web("Etsy", "Etsy", "https://www.etsy.com/search?q={q}"),
    web("Genius", "Genius", "https://genius.com/search?q={q}"),
    web("Hacker News", "Hacker News", "https://hn.algolia.com/?q={q}"),
    web("Internet Archive", "Internet Archive", "https://archive.org/search?query={q}"),
    web("Letterboxd", "Letterboxd", "https://letterboxd.com/search/{q}/"),
    web("Merriam-Webster", "Merriam-Webster", "https://www.merriam-webster.com/dictionary/{q}"),
    web("Meta", "Facebook", "https://www.facebook.com/search/top?q={q}"),
    web("Meta", "Threads", "https://www.threads.com/search?q={q}"),
    web("Mistral", "Le Chat", "https://chat.mistral.ai/chat?q={q}"),
    web("Mozilla", "MDN", "https://developer.mozilla.org/en-US/search?q={q}"),
    web("Netflix", "Netflix", "https://www.netflix.com/search?q={q}"),
    web("npm", "npm", "https://www.npmjs.com/search?q={q}"),
    site("OpenAI", "ChatGPT", &[], "https://chatgpt.com/?q={q}", "💬"),
    web("OpenStreetMap", "OpenStreetMap", "https://www.openstreetmap.org/search?query={q}"),
    site("Perplexity", "Perplexity", &[], "https://www.perplexity.ai/search?q={q}", "🔎"),
    web("Pinterest", "Pinterest", "https://www.pinterest.com/search/pins/?q={q}"),
    web("PyPI", "PyPI", "https://pypi.org/search/?q={q}"),
    web("Quora", "Quora", "https://www.quora.com/search?q={q}"),
    web("Reddit", "Reddit", "https://www.reddit.com/search/?q={q}"),
    web("SoundCloud", "SoundCloud", "https://soundcloud.com/search?q={q}"),
    web("Spotify", "Spotify Web", "https://open.spotify.com/search/{q}"),
    web("Stack Overflow", "Stack Overflow", "https://stackoverflow.com/search?q={q}"),
    web("Startpage", "Startpage", "https://www.startpage.com/do/search?q={q}"),
    web("Steam", "Steam", "https://store.steampowered.com/search/?term={q}"),
    web("TikTok", "TikTok", "https://www.tiktok.com/search?q={q}"),
    web("Tripadvisor", "Tripadvisor", "https://www.tripadvisor.com/Search?q={q}"),
    web("Unsplash", "Unsplash", "https://unsplash.com/s/photos/{q}"),
    web("Urban Dictionary", "Urban Dictionary", "https://www.urbandictionary.com/define.php?term={q}"),
    web("Vimeo", "Vimeo", "https://vimeo.com/search?q={q}"),
    web("Walmart", "Walmart", "https://www.walmart.com/search?q={q}"),
    site("Wikimedia", "Wikipedia", &[], "https://en.wikipedia.org/w/index.php?search={q}", "W"),
    web("Wikimedia", "Wiktionary", "https://en.wiktionary.org/w/index.php?search={q}"),
    web("Wolfram Alpha", "Wolfram Alpha", "https://www.wolframalpha.com/input?i={q}"),
    web("X", "X", "https://x.com/search?q={q}"),
    web("xAI", "Grok", "https://grok.com/?q={q}"),
    web("Yahoo", "Yahoo Finance", "https://finance.yahoo.com/lookup?s={q}"),
    web("Yelp", "Yelp", "https://www.yelp.com/search?find_desc={q}"),
    // Apps that take text their own way
    Preset {
        provider: "Spotify",
        name: "Spotify",
        aliases: &[],
        method: Method::Protocol,
        template: "spotify:search:{q}",
        icon: "",
    },
    Preset {
        provider: "voidtools",
        name: "Everything",
        aliases: &[],
        method: Method::Args,
        template: "-search \"{q}\"",
        icon: "",
    },
];

/// Presets that are web searches, offered as Link items.
pub fn web_presets() -> impl Iterator<Item = &'static Preset> {
    PRESETS.iter().filter(|p| p.method == Method::Url)
}

/// The web preset a Link item was made from, by its link.
pub fn web_preset_of(item: &DeckItem) -> Option<&'static Preset> {
    web_presets().find(|p| p.template == item.template.trim())
}

/// Makes a Link item search the named web preset: its link, icon and short name.
pub fn apply_web_preset(item: &mut DeckItem, name: &str) -> bool {
    let Some(preset) = web_presets().find(|p| p.name == name) else { return false };
    item.kind = ItemKind::Link.name().into();
    item.template = preset.template.into();
    item.icon = preset.icon.into();
    item.label = short_name(preset.name).into();
    true
}

/// "Google Maps" shows as "Maps" under its icon.
fn short_name(name: &str) -> &str {
    name.strip_prefix("Google ").unwrap_or(name)
}

/// The preset for an app by its name, as a method and a ready template.
pub fn preset_for_app(app_name: &str, amazon: &str) -> Option<(Method, String)> {
    let name = fold(app_name.trim());
    let preset = PRESETS.iter().find(|p| fold(p.name) == name || p.aliases.contains(&name.as_str()))?;
    Some((preset.method, preset.template.replace("{amazon}", amazon)))
}

/// Amazon store domains by country. A link must name the local store.
const AMAZON_DOMAINS: &[(&str, &str)] = &[
    ("us", "com"),
    ("gb", "co.uk"),
    ("uk", "co.uk"),
    ("ie", "ie"),
    ("de", "de"),
    ("at", "de"),
    ("ch", "de"),
    ("fr", "fr"),
    ("it", "it"),
    ("es", "es"),
    ("nl", "nl"),
    ("be", "com.be"),
    ("se", "se"),
    ("pl", "pl"),
    ("tr", "com.tr"),
    ("ca", "ca"),
    ("mx", "com.mx"),
    ("br", "com.br"),
    ("jp", "co.jp"),
    ("in", "in"),
    ("au", "com.au"),
    ("sg", "sg"),
    ("ae", "ae"),
    ("sa", "sa"),
    ("eg", "eg"),
];

/// The Amazon stores, by domain, for picking one in settings.
pub fn amazon_stores() -> Vec<&'static str> {
    let mut stores: Vec<&str> = AMAZON_DOMAINS.iter().map(|(_, domain)| *domain).collect();
    stores.dedup();
    stores
}

/// The Amazon domain for the first country in `countries` that has a store, else `com`.
pub fn amazon_domain<'a>(countries: impl IntoIterator<Item = &'a str>) -> &'static str {
    countries
        .into_iter()
        .find_map(|c| {
            let c = c.trim().to_ascii_lowercase();
            AMAZON_DOMAINS.iter().find(|(country, _)| *country == c).map(|(_, domain)| *domain)
        })
        .unwrap_or("com")
}

/// The deck a new config starts with: web searches, then the installed apps that have a preset.
/// `find_app` looks an app up by name and gives its id.
pub fn default_deck(find_app: impl Fn(&str) -> Option<String>) -> Deck {
    let mut items = Vec::new();
    for name in ["Google", "ChatGPT", "Claude", "YouTube", "Google Translate", "Google Maps"] {
        items.push(link_item(name, 0));
    }
    for name in ["Amazon", "Wikipedia", "Perplexity"] {
        items.push(link_item(name, 1));
    }
    for name in ["Spotify", "Everything"] {
        if let Some(id) = find_app(name) {
            let mut item = DeckItem::new(ItemKind::App, name);
            item.app = id;
            item.row = 1;
            items.push(item);
        }
    }
    Deck { rows: DEFAULT_ROWS, items }
}

fn link_item(name: &str, row: usize) -> DeckItem {
    let mut item = DeckItem::new(ItemKind::Link, name);
    assert!(apply_web_preset(&mut item, name), "a known preset");
    item.row = row;
    item
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_move_items_within_and_between_rows() {
        let mut deck =
            Deck { rows: 2, items: vec![item(ItemKind::Link, 0), item(ItemKind::App, 1), item(ItemKind::Copy, 0)] };
        assert_eq!(deck.shift(0, 1), Some(2));
        assert_eq!(deck.items[2].kind(), Some(ItemKind::Link));
        assert_eq!(deck.shift(2, 1), None);
        assert_eq!(deck.shift(1, -1), None);
        let moved = deck.move_to_row(0, 1);
        assert_eq!(deck.rows(), [vec![1], vec![0, 2]]);
        assert_eq!(deck.items[moved].kind(), Some(ItemKind::Copy));
        let mut order =
            Deck { rows: 2, items: vec![item(ItemKind::Link, 0), item(ItemKind::App, 0), item(ItemKind::Copy, 1)] };
        let at = order.move_before(2, 0);
        assert_eq!((at, order.items[0].kind(), order.items[0].row), (0, Some(ItemKind::Copy), 0));
        let at = order.move_before(0, 2);
        assert_eq!((at, order.items[at].kind()), (1, Some(ItemKind::Copy)));
        assert_eq!(order.rows()[0], [0, 1, 2]);
        order.items[0].row = 1;
        order.remove_row(0);
        assert_eq!((order.rows, order.items[0].row), (1, 0));
        let copy = deck.duplicate(0);
        assert_ne!(deck.items[copy].id, deck.items[0].id);
        deck.set_rows(1);
        assert!(deck.items.iter().all(|i| i.row == 0));
    }

    #[test]
    fn finds_the_site_of_a_link() {
        let mut item = DeckItem::new(ItemKind::Link, "Google");
        item.template = "https://www.Google.com/search?q={q}".into();
        assert_eq!(site_host(&item).as_deref(), Some("www.google.com"));
        item.template = "https://www.{amazon}/s?k={q}".into();
        assert_eq!(site_host(&item).as_deref(), Some("www.amazon.com"));
        item.template = "spotify:search:{q}".into();
        assert_eq!(site_host(&item), None);
        item.template = "https://user@maps.google.com:443".into();
        assert_eq!(site_host(&item).as_deref(), Some("maps.google.com"));
    }

    fn item(kind: ItemKind, row: usize) -> DeckItem {
        DeckItem { row, ..DeckItem::new(kind, kind.name()) }
    }

    #[test]
    fn icon_sources() {
        let mut app = DeckItem { app: "code".into(), ..DeckItem::new(ItemKind::App, "vs code") };
        assert_eq!((icon_app(&app), icon_file(&app), glyph(&app)), (Some("code"), None, "V".to_string()));
        app.icon = "file:C:\\icons\\code.ico".into();
        assert_eq!(
            (icon_app(&app), icon_file(&app), glyph(&app)),
            (Some("code"), Some("C:\\icons\\code.ico"), "V".into())
        );
        app.icon = "app:other".into();
        assert_eq!((icon_app(&app), icon_file(&app)), (Some("other"), None));
        app.icon = "★".into();
        assert_eq!((icon_app(&app), icon_file(&app), glyph(&app)), (None, None, "★".to_string()));
    }

    #[test]
    fn item_choices_keep_their_stored_text() {
        let text = r#"{"kind":"text","label":"t","then":"share","sep":"newline","sources":"only","popup":false}"#;
        let item: DeckItem = serde_json::from_str(text).unwrap();
        assert_eq!((item.then, item.sep), (Then::Share, Joiner::NewLine));
        assert_eq!((item.sources(), item.opens()), (AskSources::Only, Opens::Browser));
        let back = serde_json::to_value(&item).unwrap();
        assert_eq!((back["then"].as_str(), back["sep"].as_str()), (Some("share"), Some("newline")));
        assert_eq!((back["sources"].as_str(), back["popup"].as_bool()), (Some("only"), Some(false)));
        let plain = serde_json::to_value(DeckItem::new(ItemKind::Text, "t")).unwrap();
        assert!(plain.get("then").is_none() && plain.get("sep").is_none());
        let mut ask = DeckItem::new(ItemKind::Ask, "a");
        ask.set_sources(AskSources::Off);
        assert_eq!(ask.extra.get("sources").and_then(Value::as_str), Some("off"));
        ask.set_sources(AskSources::Settings);
        assert!(ask.extra.get("sources").is_none());
    }

    fn text_item(saved: &str, then: Then, sep: Joiner) -> DeckItem {
        DeckItem { template: saved.into(), then, sep, ..DeckItem::new(ItemKind::Text, "t") }
    }

    #[test]
    fn primary_is_the_first_receiver_in_deck_order() {
        let deck = Deck {
            rows: 2,
            items: vec![item(ItemKind::Link, 1), item(ItemKind::Screenshot, 0), item(ItemKind::App, 0)],
        };
        assert_eq!(deck.ordered(), [1, 2, 0]);
        assert_eq!(deck.primary(), Some(2));
        let none = Deck { rows: 1, items: vec![item(ItemKind::Copy, 0), item(ItemKind::Timer, 0)] };
        assert_eq!(none.primary(), None);
    }

    #[test]
    fn tab_cycles_past_the_primary_and_back_to_none() {
        let deck = Deck {
            rows: 2,
            items: vec![
                item(ItemKind::Link, 0),
                item(ItemKind::Screenshot, 0),
                item(ItemKind::App, 0),
                item(ItemKind::Copy, 1),
            ],
        };
        assert_eq!(deck.cycle(None, true, false), Some(2));
        assert_eq!(deck.cycle(Some(2), true, false), Some(3));
        assert_eq!(deck.cycle(Some(3), true, false), None);
        assert_eq!(deck.cycle(None, false, false), Some(3));
        assert_eq!(deck.cycle(Some(2), false, false), None);
        // When Return would open a matching program, Tab starts at the first item.
        assert_eq!(deck.cycle(None, true, true), Some(0));
        assert_eq!(deck.cycle(Some(0), true, true), Some(2));
        assert_eq!(deck.cycle(Some(2), false, true), Some(0));
    }

    #[test]
    fn rows_beyond_the_count_go_to_the_last_row() {
        let deck = Deck { rows: 2, items: vec![item(ItemKind::App, 5), item(ItemKind::App, 0)] };
        assert_eq!(deck.rows(), [vec![1], vec![0]]);
    }

    #[test]
    fn encodes_like_android() {
        assert_eq!(encode("oat milk & tea"), "oat%20milk%20%26%20tea");
        assert_eq!(encode("é!*'()~._-"), "%C3%A9!*'()~._-");
    }

    #[test]
    fn stored_text_joins_as_android() {
        assert_eq!(stored_text(&text_item("Buy", Then::Copy, Joiner::Space), "milk"), "Buy milk");
        assert_eq!(stored_text(&text_item("Buy ", Then::Copy, Joiner::Space), "milk"), "Buy milk");
        assert_eq!(stored_text(&text_item("List", Then::Copy, Joiner::NewLine), "milk"), "List\nmilk");
        assert_eq!(stored_text(&text_item("a", Then::Copy, Joiner::Nothing), "b"), "ab");
        assert_eq!(stored_text(&text_item("Hi {q}!", Then::Copy, Joiner::Space), "Bo"), "Hi Bo!");
        assert_eq!(stored_text(&text_item("Saved", Then::Copy, Joiner::Space), ""), "Saved");
        assert_eq!(
            stored_text(&text_item("https://x.com/add?item=", Then::Open, Joiner::Space), "oat milk"),
            "https://x.com/add?item=oat%20milk"
        );
        assert_eq!(stored_text(&text_item("{q}", Then::Open, Joiner::Space), "a b"), "a b");
    }

    #[test]
    fn links_skip_an_empty_query_and_add_a_scheme() {
        assert_eq!(link_target("https://g.co/?q={q}", ""), None);
        assert_eq!(link_target("https://g.co/?q={q}", "a b").unwrap(), "https://g.co/?q=a%20b");
        assert_eq!(link_target("https://news.site", "").unwrap(), "https://news.site");
        assert_eq!(link_target("", "example.com").unwrap(), "https://example.com");
        assert_eq!(link_target("", "mailto:a@b.c").unwrap(), "mailto:a@b.c");
        assert_eq!(link_target("", ""), None);
    }

    #[test]
    fn app_handoffs_follow_item_preset_then_copy() {
        let app = DeckItem::new(ItemKind::App, "Spotify");
        assert_eq!(
            app_handoffs(&app, "Spotify", "it", "daft punk"),
            [
                Handoff { method: Method::Protocol, value: "spotify:search:daft%20punk".into() },
                Handoff { method: Method::Copy, value: String::new() },
            ]
        );
        let amazon = app_handoffs(&app, "Amazon", "it", "usb c")[0].value.clone();
        assert_eq!(amazon, "https://www.amazon.it/s?k=usb%20c");
        assert_eq!(app_handoffs(&app, "Notepad", "it", "hi"), [Handoff { method: Method::Copy, value: String::new() }]);
        let everything = app_handoffs(&app, "Everything", "it", "my \"file\"")[0].clone();
        assert_eq!(everything, Handoff { method: Method::Args, value: "-search \"my \\\"file\\\"\"".into() });
        let custom = DeckItem { template: "--new {q}".into(), ..app.clone() };
        assert_eq!(app_handoffs(&custom, "Spotify", "it", "a b")[0].value, "--new \"a b\"");
        let copy = DeckItem { method: "copy".into(), ..app };
        assert_eq!(app_handoffs(&copy, "Spotify", "it", "a"), [Handoff { method: Method::Copy, value: String::new() }]);
    }

    #[test]
    fn quotes_arguments_for_windows() {
        assert_eq!(quote_arg("plain"), "plain");
        assert_eq!(quote_arg("two words"), "\"two words\"");
        assert_eq!(quote_arg("say \"hi\""), "\"say \\\"hi\\\"\"");
        assert_eq!(quote_arg("C:\\dir with space\\"), "\"C:\\dir with space\\\\\"");
        assert_eq!(quote_arg(""), "\"\"");
    }

    #[test]
    fn amazon_follows_the_first_known_country() {
        assert_eq!(amazon_domain(["xx", "IT"]), "it");
        assert_eq!(amazon_domain(["gb"]), "co.uk");
        assert_eq!(amazon_domain([]), "com");
    }

    #[test]
    fn web_presets_are_unique_searches_with_an_icon() {
        let mut names = std::collections::HashSet::new();
        for preset in web_presets() {
            assert!(names.insert(preset.name), "{} twice", preset.name);
            assert!(preset.template.starts_with("https://") && preset.template.contains("{q}"), "{}", preset.name);
            let mut item = DeckItem::new(ItemKind::Link, "x");
            assert!(apply_web_preset(&mut item, preset.name));
            assert!(site_host(&item).is_some(), "{}", preset.name);
            assert_eq!(web_preset_of(&item).map(|p| p.name), Some(preset.name));
        }
        assert!(web_presets().count() > 70);
        let mut maps = DeckItem::new(ItemKind::Link, "x");
        apply_web_preset(&mut maps, "Google Maps");
        assert_eq!(site_host(&maps).as_deref(), Some("maps.google.com"));
        apply_web_preset(&mut maps, "Google Images");
        assert_eq!(site_host(&maps).as_deref(), Some("images.google.com"));
        apply_web_preset(&mut maps, "Google");
        assert_eq!(site_host(&maps).as_deref(), Some("www.google.com"));
        apply_web_preset(&mut maps, "Amazon");
        assert_eq!(site_host(&maps).as_deref(), Some("www.amazon.com"));
        let mut item = DeckItem::new(ItemKind::Link, "x");
        apply_web_preset(&mut item, "Google Maps");
        assert_eq!(item.label, "Maps");
    }

    #[test]
    fn default_deck_adds_installed_preset_apps() {
        let deck = default_deck(|name| (name == "Spotify").then(|| "sp".to_string()));
        assert_eq!(deck.items[0].label, "Google");
        assert_eq!(deck.items[4].label, "Translate");
        assert!(deck.items.iter().any(|i| i.app == "sp" && i.kind() == Some(ItemKind::App)));
        assert_eq!(deck.primary(), Some(0));
    }

    #[test]
    fn items_keep_unknown_fields_and_kinds() {
        let json = r#"{"id":"a","kind":"future","label":"A","row":1,"color":"red"}"#;
        let item: DeckItem = serde_json::from_str(json).unwrap();
        assert_eq!(item.kind(), None);
        let back: Value = serde_json::to_value(&item).unwrap();
        assert_eq!(back["color"], "red");
        assert_eq!(back["kind"], "future");
    }
}
