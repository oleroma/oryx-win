//! Offline sources from Kiwix: ZIM files of Wikipedia, medical, dictionary, recipe and Q&A
//! sites. The catalog (library.kiwix.org, OPDS) lists what can be downloaded; `kiwix-serve`
//! from kiwix-tools serves the downloaded files on a local port with full-text search, the same
//! way llama-server serves models. This part reads the catalog; `win/kiwix.rs` runs the server.

/// Where the catalog lives.
pub const CATALOG_HOST: &str = "library.kiwix.org";

/// An offline source in settings: a ZIM file, switched on or off. Their order is the priority.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Source {
    pub file: String,
    #[serde(default = "on")]
    pub on: bool,
    /// Where it downloads from, for books from the catalog, so a stopped download can go on.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// Its whole size in bytes, from the catalog, to tell a finished download from a cut one.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub size: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

fn on() -> bool {
    true
}

impl Source {
    /// The book's file name without the folder or `.zim`, such as `wikipedia_en_all_nopic_2026-06`.
    pub fn book(&self) -> String {
        let name = self.file.rsplit(['\\', '/']).next().unwrap_or_default();
        name.strip_suffix(".zim").unwrap_or(name).to_string()
    }

    /// The book's name without flavour or date, such as `wikipedia_en_all`: what the catalog
    /// and the site links go by.
    pub fn name(&self) -> String {
        book_name(&self.book())
    }
}

/// Where a book downloads from, by its file name: download.kiwix.org keeps books in a folder
/// named for the first part of their name, such as `zim/wikipedia/`.
pub fn guess_url(file_name: &str) -> String {
    let folder = file_name.split('_').next().unwrap_or_default();
    format!("https://download.kiwix.org/zim/{folder}/{file_name}")
}

/// `wikipedia_en_all_nopic_2026-06` → `wikipedia_en_all`.
pub fn book_name(book: &str) -> String {
    let mut parts: Vec<&str> = book.split('_').collect();
    if parts.last().is_some_and(|p| p.len() == 7 && p.as_bytes()[4] == b'-') {
        parts.pop();
    }
    if parts.last().is_some_and(|p| matches!(*p, "maxi" | "nopic" | "mini" | "full")) {
        parts.pop();
    }
    parts.join("_")
}

/// One downloadable book in the catalog.
#[derive(Clone, Debug, PartialEq)]
pub struct Book {
    /// Stable name without flavour or date, such as `wikipedia_en_all`.
    pub name: String,
    pub title: String,
    pub summary: String,
    pub language: String,
    pub category: String,
    /// `maxi`, `nopic`, `mini` or empty.
    pub flavour: String,
    pub articles: u64,
    /// Download size in bytes.
    pub bytes: u64,
    /// Direct download address of the .zim (the catalog gives a metalink; this drops `.meta4`).
    pub url: String,
    /// When it was made, `YYYY-MM-DD`.
    pub date: String,
}

impl Book {
    /// The file name it's saved as, such as `wikipedia_en_all_nopic_2026-06.zim`.
    pub fn file_name(&self) -> String {
        self.url.rsplit('/').next().unwrap_or_default().to_string()
    }

    /// "52.7 GB", "743 KB".
    pub fn size(&self) -> String {
        size_label(self.bytes)
    }
}

pub fn size_label(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.0} MB", b / 1e6)
    } else {
        format!("{:.0} KB", (b / 1e3).max(1.0))
    }
}

/// The catalog page for a search, `count` books from `start`. `lang` is a 3-letter code such
/// as `eng`; empty means every language.
pub fn catalog_path(query: &str, lang: &str, start: usize, count: usize) -> String {
    let mut path = format!("/catalog/v2/entries?start={start}&count={count}");
    if !lang.is_empty() {
        path.push_str(&format!("&lang={}", encode(lang)));
    }
    if !query.trim().is_empty() {
        path.push_str(&format!("&q={}", encode(query.trim())));
    }
    path
}

/// Percent-encodes a query value.
pub fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The books on a catalog page, and how many match in all.
pub fn parse_catalog(xml: &str) -> Result<(Vec<Book>, usize), String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| format!("the catalog isn't readable: {e}"))?;
    let root = doc.root_element();
    let child_text = |node: roxmltree::Node, name: &str| {
        node.children()
            .find(|n| n.is_element() && n.tag_name().name() == name)
            .and_then(|n| n.text())
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let total = child_text(root, "totalResults").parse().unwrap_or(0);
    let mut books = Vec::new();
    for entry in root.children().filter(|n| n.is_element() && n.tag_name().name() == "entry") {
        let Some(link) = entry.children().find(|n| {
            n.is_element() && n.tag_name().name() == "link" && n.attribute("type") == Some("application/x-zim")
        }) else {
            continue;
        };
        let href = link.attribute("href").unwrap_or_default();
        let url = href.strip_suffix(".meta4").unwrap_or(href).to_string();
        let date = {
            let issued = child_text(entry, "issued");
            let updated = child_text(entry, "updated");
            let when = if issued.is_empty() { updated } else { issued };
            when.get(..10).unwrap_or_default().to_string()
        };
        books.push(Book {
            name: child_text(entry, "name"),
            title: child_text(entry, "title"),
            summary: child_text(entry, "summary"),
            language: child_text(entry, "language"),
            category: child_text(entry, "category"),
            flavour: child_text(entry, "flavour"),
            articles: child_text(entry, "articleCount").parse().unwrap_or(0),
            bytes: link.attribute("length").and_then(|l| l.parse().ok()).unwrap_or(0),
            url,
            date,
        });
    }
    Ok((books, total))
}

/// A book's flavour in words.
pub fn flavour_label(flavour: &str) -> &'static str {
    match flavour {
        "maxi" => "with pictures",
        "nopic" => "no pictures",
        "mini" => "intros only",
        _ => "",
    }
}

/// A passage from a source article, numbered in the answer as [n].
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Passage {
    /// The book's title, such as "Wikipedia".
    pub book: String,
    pub title: String,
    /// Where the article opens: the real site when known, else the local server.
    pub url: String,
    pub text: String,
    /// The article on the local server, with its pictures, for the page view.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub local: String,
}

/// The real web page for an article of a known site, so a source opens the live article.
/// Wikipedia books are named `wikipedia_<lang>_…`, Wiktionary `wiktionary_<lang>_…`, and so on.
pub fn web_url(book_name: &str, article_path: &str) -> Option<String> {
    let mut parts = book_name.split('_');
    let site = parts.next()?;
    let lang = parts.next()?;
    let host = match site {
        "wikipedia" | "wiktionary" | "wikibooks" | "wikivoyage" | "wikiquote" | "wikisource" | "wikiversity"
        | "wikinews" => format!("{lang}.{site}.org"),
        _ => return None,
    };
    let path = article_path.trim_start_matches('/').trim_start_matches("A/");
    Some(format!("https://{host}/wiki/{path}"))
}

/// The readable text of an article page: paragraphs and list items, without scripts, styles,
/// navigation, tables of contents or references.
pub fn html_text(html: &str) -> Vec<String> {
    let mut paragraphs = Vec::new();
    let mut current = String::new();
    let mut skip_depth: Vec<String> = Vec::new();
    // Where a raised part (`<sup>`) begins in the text.
    let mut raised = None;
    let mut rest = html;
    let flush = |current: &mut String, paragraphs: &mut Vec<String>| {
        let text = current.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.chars().count() > 1 {
            paragraphs.push(text);
        }
        current.clear();
    };
    while let Some(lt) = rest.find('<') {
        if skip_depth.is_empty() {
            current.push_str(&decode_entities(&rest[..lt]));
        }
        let Some(gt) = rest[lt..].find('>') else { break };
        let tag = &rest[lt + 1..lt + gt];
        rest = &rest[lt + gt + 1..];
        if tag.starts_with('!') {
            // A comment may hold '>': skip to its end.
            if tag.starts_with("!--")
                && !tag.ends_with("--")
                && let Some(end) = rest.find("-->")
            {
                rest = &rest[end + 3..];
            }
            continue;
        }
        let closing = tag.starts_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        let lower = tag.to_ascii_lowercase();
        // What's in a script or a style isn't HTML: a "<" in it starts no tag.
        if !closing && !tag.ends_with('/') && matches!(name.as_str(), "script" | "style") {
            rest = after_closing(rest, &name);
            continue;
        }
        let hidden = matches!(name.as_str(), "head" | "nav" | "math" | "figure" | "table")
            || (!closing && name == "sup" && lower.contains("reference"))
            || (!closing
                && ["reflist", "references", "navbox", "toc\"", "mw-editsection", "infobox", "hatnote", "noprint"]
                    .iter()
                    .any(|class| lower.contains(class)));
        if !closing && hidden && !tag.ends_with('/') && !is_void(&name) {
            skip_depth.push(name.clone());
            continue;
        }
        if closing && skip_depth.last() == Some(&name) {
            skip_depth.pop();
            continue;
        }
        if !skip_depth.is_empty()
            && !closing
            && !tag.ends_with('/')
            && !is_void(&name)
            && skip_depth.last() == Some(&name)
        {
            // The same tag nested inside a hidden one.
            skip_depth.push(name);
            continue;
        }
        if skip_depth.is_empty() && name == "sup" {
            if !closing {
                raised = Some(current.len());
            } else if let Some(part) = raised.take().and_then(|at| current.get(at..).map(str::to_string)) {
                current.truncate(current.len() - part.len());
                current.push_str(&raise(&part));
            }
            continue;
        }
        if skip_depth.is_empty()
            && matches!(
                name.as_str(),
                "p" | "li" | "h1" | "h2" | "h3" | "h4" | "dd" | "dt" | "br" | "div" | "blockquote" | "pre"
            )
        {
            flush(&mut current, &mut paragraphs);
        }
    }
    if skip_depth.is_empty() {
        current.push_str(&decode_entities(rest));
    }
    flush(&mut current, &mut paragraphs);
    paragraphs
}

/// What follows the closing tag of `name`; nothing when it never closes.
fn after_closing<'a>(html: &'a str, name: &str) -> &'a str {
    let tag = format!("</{name}");
    let at = html.as_bytes().windows(tag.len()).position(|w| w.eq_ignore_ascii_case(tag.as_bytes()));
    at.and_then(|at| html[at..].find('>').map(|end| &html[at + end + 1..])).unwrap_or_default()
}

/// Raised text as plain text: 10 and a raised 6 read 10⁶, not 106. Words such as the "st" of 1st
/// stay as they are, and a footnote's [1] goes.
fn raise(text: &str) -> String {
    const RAISED: [(char, char); 16] = [
        ('0', '⁰'),
        ('1', '¹'),
        ('2', '²'),
        ('3', '³'),
        ('4', '⁴'),
        ('5', '⁵'),
        ('6', '⁶'),
        ('7', '⁷'),
        ('8', '⁸'),
        ('9', '⁹'),
        ('+', '⁺'),
        ('-', '⁻'),
        ('−', '⁻'),
        ('n', 'ⁿ'),
        ('(', '⁽'),
        (')', '⁾'),
    ];
    let text = text.trim();
    if text.is_empty() || text.starts_with('[') {
        return String::new();
    }
    let raised: Option<String> =
        text.chars().map(|c| RAISED.iter().find(|(plain, _)| *plain == c).map(|(_, up)| *up)).collect();
    match raised {
        Some(raised) => raised,
        None if text.chars().count() > 1 && text.chars().all(char::is_alphabetic) => text.to_string(),
        None => format!("^{text}"),
    }
}

fn is_void(name: &str) -> bool {
    matches!(name, "br" | "img" | "hr" | "meta" | "link" | "input" | "source" | "wbr" | "col" | "area")
}

/// Decodes the HTML entities that show up in articles.
pub fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        // An entity is short and plain: look in the next 12 bytes, whatever characters they hold.
        let Some(semi) = rest.bytes().take(12).position(|b| b == b';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            "ndash" => Some('–'),
            "mdash" => Some('—'),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16).ok().and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => entity[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The port kiwix-serve listens on, on this PC only.
pub const PORT: u16 = 8095;

/// A full-text search in one book, `count` hits.
pub fn search_path(book: &str, query: &str, count: usize) -> String {
    format!("/search?books.name={}&pattern={}&format=xml&pageLength={count}", encode(book), encode(query))
}

/// An article's page without kiwix-serve's top bar.
pub fn raw_path(book: &str, article: &str) -> String {
    format!("/raw/{}/content/{}", book, article.trim_start_matches('/'))
}

/// Articles whose titles start like `term`, `count` of them: catches what a full-text search
/// misses, such as "WW2", which leads to World War II.
pub fn suggest_path(book: &str, term: &str, count: usize) -> String {
    // kiwix-serve's suggestions take the book by `content`, not `books.name`.
    format!("/suggest?content={}&term={}&count={count}", encode(book), encode(term))
}

/// The articles of a title suggestion answer, without the "containing …" search it ends with.
pub fn parse_suggest(json: &str) -> Vec<Hit> {
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    items
        .iter()
        .filter(|item| item.get("kind").and_then(|k| k.as_str()) == Some("path"))
        .filter_map(|item| {
            let path = item.get("path")?.as_str()?.trim_start_matches('/').to_string();
            let title = item.get("value").and_then(|v| v.as_str()).unwrap_or(&path);
            Some(Hit {
                title: decode_entities(&strip_tags(title)).trim().to_string(),
                path,
                snippet: String::new(),
                book: String::new(),
            })
        })
        .collect()
}

/// The terms worth looking up as article titles: the whole question, and its words that look
/// like names or abbreviations (with a capital or a digit, such as "WW2" or "Rome"), not plain
/// words such as "dates", whose titles are about something else.
pub fn title_terms(question: &str) -> Vec<String> {
    let mut terms = vec![question.trim().to_string()];
    for word in question.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 2) {
        let lower = word.to_lowercase();
        let named = word.chars().any(|c| c.is_ascii_digit() || c.is_uppercase());
        if named && !STOP.contains(&lower.as_str()) && !terms.iter().any(|t| t.to_lowercase() == lower) {
            terms.push(word.to_string());
        }
    }
    terms.truncate(5);
    terms
}

/// A search hit: the article's title and its path in the book.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub title: String,
    /// The article's path inside the book, such as `Ray_Charles`.
    pub path: String,
    pub snippet: String,
    /// The book's title, such as "Wikipedia".
    pub book: String,
}

/// The hits of a search answer. Read leniently: snippets hold raw `<b>` tags.
pub fn parse_search(xml: &str, book: &str) -> Vec<Hit> {
    let prefix = format!("/content/{book}/");
    xml.split("<item>")
        .skip(1)
        .filter_map(|item| {
            let item = item.split("</item>").next()?;
            let between = |tag: &str| {
                let start = item.find(&format!("<{tag}>"))? + tag.len() + 2;
                let end = item[start..].find(&format!("</{tag}>"))? + start;
                Some(&item[start..end])
            };
            let link = decode_entities(between("link")?.trim());
            let path = link.strip_prefix(&prefix).unwrap_or(link.rsplit('/').next()?).to_string();
            let title = decode_entities(&strip_tags(between("title")?)).trim().to_string();
            let snippet = between("description").map(|d| decode_entities(&strip_tags(d))).unwrap_or_default();
            let snippet = snippet.trim().trim_matches('.').trim().to_string();
            let book = item
                .split("<book>")
                .nth(1)
                .and_then(|b| b.split("<title>").nth(1))
                .and_then(|t| t.split("</title>").next())
                .map(|t| decode_entities(t).trim().to_string())
                .unwrap_or_default();
            Some(Hit { title, path, snippet, book })
        })
        .collect()
}

fn strip_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut inside = false;
    for c in text.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

/// The article's address on the real site, which Wikipedia pages carry.
pub fn canonical_url(html: &str) -> Option<String> {
    let at = html.find("rel=\"canonical\"")?;
    let tag_start = html[..at].rfind('<')?;
    let tag_end = at + html[at..].find('>')?;
    let tag = &html[tag_start..tag_end];
    let href = tag.find("href=\"")? + 6;
    let end = tag[href..].find('"')? + href;
    let url = decode_entities(&tag[href..end]);
    url.starts_with("http").then_some(url)
}

/// The article's title from its page.
pub fn page_title(html: &str) -> Option<String> {
    let start = html.find("<title>")? + 7;
    let end = html[start..].find("</title>")? + start;
    let title = decode_entities(html[start..end].trim());
    (!title.is_empty()).then_some(title)
}

/// The search words for a question: its key words, or the question itself when it has none.
pub fn search_query(question: &str) -> String {
    let words = key_words(question);
    if words.is_empty() { question.trim().to_string() } else { words.join(" ") }
}

/// The newest Windows kiwix-tools in a listing of download.kiwix.org/release/kiwix-tools/.
pub fn newest_tools(listing: &str) -> Option<String> {
    let mut found: Vec<(Vec<u32>, String)> = listing
        .split('"')
        .filter(|part| part.starts_with("kiwix-tools_win-x86_64-") && part.ends_with(".zip"))
        .filter_map(|name| {
            let version = name.strip_prefix("kiwix-tools_win-x86_64-")?.strip_suffix(".zip")?;
            let numbers: Option<Vec<u32>> = version.split('.').map(|n| n.parse().ok()).collect();
            Some((numbers?, name.to_string()))
        })
        .collect();
    found.sort();
    found.pop().map(|(_, name)| name)
}

/// Words that say little about what's asked.
const STOP: &[&str] = &[
    "a", "an", "the", "is", "are", "was", "were", "be", "of", "in", "on", "at", "to", "for", "and", "or", "what",
    "who", "whom", "which", "when", "where", "why", "how", "does", "do", "did", "can", "could", "should", "would",
    "it", "its", "this", "that", "these", "those", "with", "from", "by", "as", "about", "i", "me", "my", "you", "your",
    "tell", "explain", "much", "many", "there", "their", "has", "have", "had", "not", "no", "yes", "if",
];

/// The words of a question worth searching for.
pub fn key_words(question: &str) -> Vec<String> {
    question
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| !w.is_empty() && !STOP.contains(&w.as_str()))
        .collect()
}

/// The paragraphs of an article that best fit the question, in their own order, up to
/// `budget` characters. The first paragraph (the article's summary) counts a little extra.
pub fn best_paragraphs(paragraphs: &[String], question: &str, budget: usize) -> String {
    let words = key_words(question);
    let mut scored: Vec<(usize, f32)> = paragraphs
        .iter()
        .enumerate()
        .filter(|(_, p)| p.chars().count() >= 40)
        .map(|(i, p)| {
            let lower = p.to_lowercase();
            let hits = words.iter().filter(|w| lower.contains(w.as_str())).count() as f32;
            let lead = if i < 3 { 0.6 } else { 0.0 };
            (i, hits + lead)
        })
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut picked = Vec::new();
    let mut used = 0;
    for (i, _) in scored {
        let len = paragraphs[i].chars().count();
        if used > 0 && used + len > budget {
            continue;
        }
        picked.push(i);
        used += len.min(budget);
        if used >= budget {
            break;
        }
    }
    picked.sort();
    picked.iter().map(|&i| paragraphs[i].chars().take(budget).collect::<String>()).collect::<Vec<_>>().join("\n")
}

/// What the model is told along with the sources: answer from them and cite them.
pub fn source_rules(from_memory: bool) -> String {
    let fallback = if from_memory {
        "If the sources don't answer the question, say so in one short line, then answer from your own \
         knowledge and start that part with \"From memory:\"."
    } else {
        "If the sources don't answer the question, say that the sources don't cover it, and don't answer \
         from your own knowledge."
    };
    format!(
        "Answer using the numbered sources below. After each fact taken from a source, cite it like [1] \
         or [2][3]. Cite only sources you used. {fallback}"
    )
}

/// The messages for a question with sources: the instruction and the rules, then the sources
/// and the question.
pub fn grounded_messages(
    instruction: &str,
    question: &str,
    passages: &[Passage],
    from_memory: bool,
) -> Vec<crate::ai::Message> {
    let system = [instruction.trim(), &source_rules(from_memory)]
        .iter()
        .filter(|s| !s.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join("\n\n");
    let mut user = String::from("Sources:\n");
    for (n, passage) in passages.iter().enumerate() {
        user.push_str(&format!("\n[{}] {} ({})\n{}\n", n + 1, passage.title, passage.book, passage.text));
    }
    user.push_str(&format!("\nQuestion: {}", question.trim()));
    vec![crate::ai::Message { role: "system", content: system }, crate::ai::Message { role: "user", content: user }]
}

/// The source numbers an answer cites, in order of first use.
pub fn citations(answer: &str) -> Vec<usize> {
    let mut found = Vec::new();
    let bytes = answer.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'['
            && let Some(len) = bytes[i + 1..].iter().position(|&b| b == b']')
            && len > 0
            && len <= 3
            && let Ok(n) = answer[i + 1..i + 1 + len].parse::<usize>()
        {
            if n > 0 && !found.contains(&n) {
                found.push(n);
            }
            i += len + 2;
            continue;
        }
        i += 1;
    }
    found
}

/// Turns [n] in an answer into Markdown links to its source, so a click opens the article.
pub fn link_citations(answer: &str, passages: &[Passage]) -> String {
    let mut out = String::with_capacity(answer.len());
    let mut rest = answer;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        rest = &rest[open..];
        let close = rest[1..].find(']').map(|c| c + 1);
        let number = close.and_then(|c| rest[1..c].parse::<usize>().ok());
        // Already a link (`[1](…)`) stays as it is.
        let linked = close.is_some_and(|c| rest[c + 1..].starts_with('('));
        match (close, number) {
            (Some(c), Some(n)) if !linked && n >= 1 && n <= passages.len() => {
                out.push_str(&format!("[\\[{n}\\]]({})", passages[n - 1].url.replace(' ', "%20").replace(')', "%29")));
                rest = &rest[c + 1..];
            }
            _ => {
                out.push('[');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:dc="http://purl.org/dc/terms/">
  <title>Filtered Entries</title>
  <totalResults>65</totalResults>
  <startIndex>0</startIndex>
  <entry>
    <id>urn:uuid:c22094d0</id>
    <title>Wikipedia</title>
    <updated>2026-06-17T00:00:00Z</updated>
    <summary>The free encyclopedia</summary>
    <language>eng</language>
    <name>wikipedia_en_all</name>
    <flavour>nopic</flavour>
    <category>wikipedia</category>
    <articleCount>19191219</articleCount>
    <link type="text/html" href="https://browse.library.kiwix.org/content/wikipedia_en_all_nopic_2026-06" />
    <dc:issued>2026-06-17T00:00:00Z</dc:issued>
    <link rel="http://opds-spec.org/acquisition/open-access" type="application/x-zim" href="https://lb.download.kiwix.org/zim/wikipedia/wikipedia_en_all_nopic_2026-06.zim.meta4" length="52690707456" />
  </entry>
  <entry><title>No file</title></entry>
</feed>"#;

    #[test]
    fn decodes_entities_before_wide_characters() {
        // The 12-byte look ahead may end inside a character.
        assert_eq!(decode_entities("a &『東京物語』 b"), "a &『東京物語』 b");
        assert_eq!(decode_entities("&amp;『東京』"), "&『東京』");
    }

    #[test]
    fn looks_up_names_as_titles() {
        assert_eq!(title_terms(" ww2 dates "), ["ww2 dates", "ww2"]);
        assert_eq!(title_terms("when did Rome fall"), ["when did Rome fall", "Rome"]);
        assert_eq!(title_terms("I like it"), ["I like it"]);
    }

    #[test]
    fn reads_title_suggestions() {
        let json = r#"[{"value":"WW2","label":"<b>WW2</b>","kind":"path","path":"WW2"},
            {"value":"ww2 ","label":"containing 'ww2'...","kind":"pattern"}]"#;
        let hits = parse_suggest(json);
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].title.as_str(), hits[0].path.as_str()), ("WW2", "WW2"));
        assert!(parse_suggest("not json").is_empty());
        assert_eq!(suggest_path("wikipedia_en", "ww 2", 3), "/suggest?content=wikipedia_en&term=ww+2&count=3");
    }

    #[test]
    fn reads_the_catalog() {
        let (books, total) = parse_catalog(SAMPLE).unwrap();
        assert_eq!(total, 65);
        assert_eq!(books.len(), 1);
        let book = &books[0];
        assert_eq!(book.name, "wikipedia_en_all");
        assert_eq!(book.flavour, "nopic");
        assert_eq!(book.articles, 19_191_219);
        assert_eq!(book.url, "https://lb.download.kiwix.org/zim/wikipedia/wikipedia_en_all_nopic_2026-06.zim");
        assert_eq!(book.file_name(), "wikipedia_en_all_nopic_2026-06.zim");
        assert_eq!(book.size(), "52.7 GB");
        assert_eq!(book.date, "2026-06-17");
    }

    #[test]
    fn reads_article_text() {
        let html = r#"<html><head><title>T</title><style>p{}</style></head><body>
<div class="hatnote">See also X</div>
<p>Ray Charles was an American <b>singer</b>&nbsp;and pianist.<sup>[1]</sup></p>
<table class="infobox"><tr><td>Born 1930</td></tr></table>
<ul><li>Soul</li><li>R&amp;B</li></ul>
<!-- a > comment -->
<div class="references"><ol><li>Ref</li></ol></div>
<p>He was blind from age 7.</p></body></html>"#;
        assert_eq!(
            html_text(html),
            vec!["Ray Charles was an American singer and pianist.", "Soul", "R&B", "He was blind from age 7."]
        );
    }

    #[test]
    fn raised_numbers_and_scripts_read_right() {
        let html = "<p>About 10<sup>6</sup> people<sup class=\"reference\">[2]</sup>, 5 m<SUP>−2</SUP>, the \
                    1<sup>st</sup>, x<sup>y</sup><sup>[3]</sup>.</p>";
        assert_eq!(html_text(html), ["About 10⁶ people, 5 m⁻², the 1st, x^y."]);
        let html = "<p>Before</p><script>if (a<b) { x = \"<table>\" }</SCRIPT><p>After</p><style>a<b{}</style>";
        assert_eq!(html_text(html), ["Before", "After"]);
        assert!(html_text("<script>never closed <p>text</p>").is_empty());
    }

    #[test]
    fn picks_fitting_paragraphs() {
        let paragraphs: Vec<String> = [
            "Ray Charles Robinson was an American singer, songwriter and pianist, born in Albany, Georgia.",
            "He began losing his sight at the age of five and was fully blind by seven, from glaucoma.",
            "He recorded many albums for Atlantic Records in the fifties, mixing gospel and blues styles.",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let text = best_paragraphs(&paragraphs, "When did Ray Charles go blind?", 200);
        assert!(text.contains("blind by seven"));
        assert!(!text.contains("Atlantic"));
        assert_eq!(key_words("What is the capital of Australia?"), vec!["capital", "australia"]);
    }

    #[test]
    fn handles_citations() {
        let passages = vec![
            Passage {
                book: "Wikipedia".into(),
                title: "Ray Charles".into(),
                url: "https://en.wikipedia.org/wiki/Ray_Charles".into(),
                text: String::new(),
                local: String::new(),
            },
            Passage {
                book: "Wikipedia".into(),
                title: "Soul".into(),
                url: "http://127.0.0.1:8095/content/x/Soul (music)".into(),
                text: String::new(),
                local: String::new(),
            },
        ];
        let answer = "He was blind by seven [1]. Soul music [2][1] came later [3]. See [note].";
        assert_eq!(citations(answer), vec![1, 2, 3]);
        assert_eq!(
            link_citations(answer, &passages),
            "He was blind by seven [\\[1\\]](https://en.wikipedia.org/wiki/Ray_Charles). Soul music \
[\\[2\\]](http://127.0.0.1:8095/content/x/Soul%20(music%29)[\\[1\\]](https://en.wikipedia.org/wiki/Ray_Charles) came later [3]. See [note]."
        );
        assert_eq!(
            web_url("wikipedia_en_all", "A/Ray_Charles").as_deref(),
            Some("https://en.wikipedia.org/wiki/Ray_Charles")
        );
        assert_eq!(web_url("wikem_en_all", "A/Fever"), None);
        let messages = grounded_messages("Be brief.", "Who?", &passages, false);
        assert!(messages[0].content.starts_with("Be brief.\n\nAnswer using"));
        assert!(messages[1].content.contains("[2] Soul (Wikipedia)"));
        assert!(messages[1].content.ends_with("Question: Who?"));
    }

    #[test]
    fn names_books() {
        let source = Source {
            file: r"D:\kiwix\wikipedia_en_all_nopic_2026-06.zim".into(),
            on: true,
            url: String::new(),
            size: 0,
        };
        assert_eq!(
            guess_url("wikipedia_en_all_maxi_2026-08.zim"),
            "https://download.kiwix.org/zim/wikipedia/wikipedia_en_all_maxi_2026-08.zim"
        );
        assert_eq!(source.book(), "wikipedia_en_all_nopic_2026-06");
        assert_eq!(source.name(), "wikipedia_en_all");
        assert_eq!(book_name("my_notes"), "my_notes");
    }

    #[test]
    fn reads_search_answers() {
        let xml = r#"<rss version="2.0"><channel><title>Search: water</title>
<opensearch:totalResults>24</opensearch:totalResults>
<item>
  <title>Together Again (Buck Owens song)</title>
  <link>/content/wikipedia_en_ray-charles_nopic_2026-08/Together_Again_(Buck_Owens_song)</link>
    <description>...<b>Water</b>" "Rollin' in My Sweet Baby&apos;s Arms" ...</description>
    <book><title>Ray Charles</title></book>
    <wordCount>2,441</wordCount>
</item>
<item><title>Ray Charles</title><link>/content/wikipedia_en_ray-charles_nopic_2026-08/Ray_Charles</link></item>
</channel></rss>"#;
        let hits = parse_search(xml, "wikipedia_en_ray-charles_nopic_2026-08");
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].title, "Together Again (Buck Owens song)");
        assert_eq!(hits[0].path, "Together_Again_(Buck_Owens_song)");
        assert_eq!(hits[0].snippet, "Water\" \"Rollin' in My Sweet Baby's Arms\"");
        assert_eq!(hits[1].path, "Ray_Charles");
        assert_eq!(hits[0].book, "Ray Charles");
        assert_eq!(hits[1].book, "");
        assert_eq!(
            search_path("wikipedia_en_ray-charles_nopic_2026-08", "ray charles piano", 3),
            "/search?books.name=wikipedia_en_ray-charles_nopic_2026-08&pattern=ray+charles+piano&format=xml&pageLength=3"
        );
        assert_eq!(raw_path("b", "Ray_Charles"), "/raw/b/content/Ray_Charles");
    }

    #[test]
    fn reads_article_pages() {
        let html = r#"<html><head><title>Ray Charles</title><link rel="canonical" href="https://en.wikipedia.org/wiki/Ray_Charles"></head></html>"#;
        assert_eq!(canonical_url(html).as_deref(), Some("https://en.wikipedia.org/wiki/Ray_Charles"));
        assert_eq!(page_title(html).as_deref(), Some("Ray Charles"));
        assert_eq!(search_query("When did Ray Charles go blind?"), "ray charles go blind");
        let listing = r#"<a href="kiwix-tools_win-x86_64-3.7.0.zip">x</a> <a href="kiwix-tools_win-x86_64-3.8.1.zip">y</a> <a href="kiwix-tools_win-x86_64-3.10.0.zip.md5">z</a> <a href="kiwix-tools_win-i686-3.9.0.zip">w</a>"#;
        assert_eq!(newest_tools(listing).as_deref(), Some("kiwix-tools_win-x86_64-3.8.1.zip"));
    }

    #[test]
    fn builds_catalog_paths() {
        assert_eq!(
            catalog_path("first aid", "eng", 0, 20),
            "/catalog/v2/entries?start=0&count=20&lang=eng&q=first+aid"
        );
        assert_eq!(catalog_path(" ", "", 20, 20), "/catalog/v2/entries?start=20&count=20");
        assert_eq!(size_label(743_000), "743 KB");
        assert_eq!(size_label(364_603_392), "365 MB");
    }
}
