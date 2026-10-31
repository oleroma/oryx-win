//! The deck: rows of items that take the typed text somewhere, and the recipes that hand text to
//! apps. Ported from Android Oryx (`model/DeckItem.kt`, `Actions.kt`), keeping its semantics.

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
}

impl ItemKind {
    pub const ALL: [ItemKind; 9] = [
        ItemKind::App,
        ItemKind::Terminal,
        ItemKind::Link,
        ItemKind::Copy,
        ItemKind::Share,
        ItemKind::Text,
        ItemKind::Timer,
        ItemKind::Settings,
        ItemKind::Screenshot,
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
    /// Empty for the app's own icon or the kind's glyph; `app:<id>` for an app's icon; anything
    /// else is drawn as an emoji or up to three letters.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// Text items: what happens to the text: empty copies it, `share`, `open` as a link.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub then: String,
    /// Text items: how typed text joins the saved text: empty adds a space, `newline`, `none`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sep: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

pub const THEN_COPY: &str = "";
pub const THEN_SHARE: &str = "share";
pub const THEN_OPEN: &str = "open";
pub const SEP_NEWLINE: &str = "newline";
pub const SEP_NONE: &str = "none";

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
    /// skipped, since Return already sends there; past either end it comes back to None.
    pub fn cycle(&self, current: Option<usize>, forward: bool) -> Option<usize> {
        let primary = self.primary();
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
    let link = item.then == THEN_OPEN;
    let whole = saved.trim().is_empty() || saved.trim() == "{q}";
    let add = if link && !whole { encode(typed) } else { typed.to_string() };
    if saved.contains("{q}") {
        saved.replace("{q}", &add)
    } else if typed.is_empty() {
        saved.to_string()
    } else if saved.is_empty() {
        typed.to_string()
    } else if link || item.sep == SEP_NONE {
        format!("{saved}{add}")
    } else if item.sep == SEP_NEWLINE {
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

/// The website a Link item opens, for its icon: `www.google.com` for a Google search. None for
/// links that aren't web pages. The site's icon shows instead of the item's glyph, which stays
/// for when the site's icon can't be had.
pub fn site_host(item: &DeckItem) -> Option<String> {
    if item.kind() != Some(ItemKind::Link) {
        return None;
    }
    let url = item.template.trim().replace("{amazon}", "amazon.com");
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?.split(':').next()?.to_ascii_lowercase();
    let valid = host.contains('.') && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    valid.then_some(host)
}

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
    pub name: &'static str,
    /// Other app names it matches, folded.
    pub aliases: &'static [&'static str],
    pub method: Method,
    /// `{amazon}` stands for the Amazon store's domain.
    pub template: &'static str,
    pub icon: &'static str,
}

pub const PRESETS: &[Preset] = &[
    Preset {
        name: "Google",
        aliases: &["google search"],
        method: Method::Url,
        template: "https://www.google.com/search?q={q}",
        icon: "G",
    },
    Preset {
        name: "YouTube",
        aliases: &[],
        method: Method::Url,
        template: "https://www.youtube.com/results?search_query={q}",
        icon: "▶",
    },
    Preset {
        name: "YouTube Music",
        aliases: &[],
        method: Method::Url,
        template: "https://music.youtube.com/search?q={q}",
        icon: "🎵",
    },
    Preset {
        name: "Google Translate",
        aliases: &["translate"],
        method: Method::Url,
        template: "https://translate.google.com/?sl=auto&text={q}&op=translate",
        icon: "🌐",
    },
    Preset {
        name: "Google Maps",
        aliases: &["maps"],
        method: Method::Url,
        template: "https://www.google.com/maps/search/?api=1&query={q}",
        icon: "🗺",
    },
    Preset {
        name: "Amazon",
        aliases: &["amazon shopping"],
        method: Method::Url,
        template: "https://www.amazon.{amazon}/s?k={q}",
        icon: "🛒",
    },
    Preset {
        name: "Wikipedia",
        aliases: &[],
        method: Method::Url,
        template: "https://en.wikipedia.org/w/index.php?search={q}",
        icon: "W",
    },
    Preset {
        name: "Play Store",
        aliases: &["google play", "google play store"],
        method: Method::Url,
        template: "https://play.google.com/store/search?q={q}&c=apps",
        icon: "▷",
    },
    Preset { name: "ChatGPT", aliases: &[], method: Method::Url, template: "https://chatgpt.com/?q={q}", icon: "💬" },
    Preset { name: "Claude", aliases: &[], method: Method::Url, template: "https://claude.ai/new?q={q}", icon: "✳" },
    Preset {
        name: "Perplexity",
        aliases: &[],
        method: Method::Url,
        template: "https://www.perplexity.ai/search?q={q}",
        icon: "🔎",
    },
    Preset { name: "Spotify", aliases: &[], method: Method::Protocol, template: "spotify:search:{q}", icon: "" },
    Preset { name: "Everything", aliases: &[], method: Method::Args, template: "-search \"{q}\"", icon: "" },
];

/// Presets that are web searches, offered as Link items.
pub fn web_presets() -> impl Iterator<Item = &'static Preset> {
    PRESETS.iter().filter(|p| p.method == Method::Url)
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
    let preset = PRESETS.iter().find(|p| p.name == name).expect("a known preset");
    let mut item = DeckItem::new(ItemKind::Link, name.strip_prefix("Google ").unwrap_or(name));
    item.template = preset.template.into();
    item.icon = preset.icon.into();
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

    fn text_item(saved: &str, then: &str, sep: &str) -> DeckItem {
        DeckItem { template: saved.into(), then: then.into(), sep: sep.into(), ..DeckItem::new(ItemKind::Text, "t") }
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
        assert_eq!(deck.cycle(None, true), Some(2));
        assert_eq!(deck.cycle(Some(2), true), Some(3));
        assert_eq!(deck.cycle(Some(3), true), None);
        assert_eq!(deck.cycle(None, false), Some(3));
        assert_eq!(deck.cycle(Some(2), false), None);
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
        assert_eq!(stored_text(&text_item("Buy", "", ""), "milk"), "Buy milk");
        assert_eq!(stored_text(&text_item("Buy ", "", ""), "milk"), "Buy milk");
        assert_eq!(stored_text(&text_item("List", "", SEP_NEWLINE), "milk"), "List\nmilk");
        assert_eq!(stored_text(&text_item("a", "", SEP_NONE), "b"), "ab");
        assert_eq!(stored_text(&text_item("Hi {q}!", "", ""), "Bo"), "Hi Bo!");
        assert_eq!(stored_text(&text_item("Saved", "", ""), ""), "Saved");
        assert_eq!(
            stored_text(&text_item("https://x.com/add?item=", THEN_OPEN, ""), "oat milk"),
            "https://x.com/add?item=oat%20milk"
        );
        assert_eq!(stored_text(&text_item("{q}", THEN_OPEN, ""), "a b"), "a b");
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
