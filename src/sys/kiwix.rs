//! Offline sources: kiwix-tools' `kiwix-serve` serves the ZIM files on a local port with
//! full-text search, the way llama-server serves models. Oryx downloads kiwix-tools and the
//! books, starts the server with the books that are on, and finds passages for a question.

use super::ai::unpack;
use super::http::{self, QUICK, SLOW};
use super::paths;
use crate::ai::{Endpoint, split_url};
use crate::kiwix::{self, Book, Passage, Source};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// How much is read for a question: how many articles, and how much of each in characters.
#[derive(Clone, Copy)]
pub struct Reading {
    pub articles: usize,
    pub chars: usize,
}

/// For a usual answer.
pub const QUICK_READ: Reading = Reading { articles: 4, chars: 1400 };
/// For a Deep answer, which reads many sources in the background.
pub const DEEP_READ: Reading = Reading { articles: 10, chars: 2400 };
/// For the card while typing: the passages show, so short ones.
pub const CARD_READ: Reading = Reading { articles: 3, chars: 600 };

/// What the settings window shows.
#[derive(Clone, Default)]
pub struct State {
    /// The kiwix-tools version Oryx has.
    pub tools: Option<String>,
    /// What's being done, such as "Downloading kiwix-tools…".
    pub busy: Option<String>,
    pub problem: Option<String>,
    /// Downloads going on: the file's path, bytes done and the whole size.
    pub downloads: Vec<(String, u64, u64)>,
    /// The last catalog search: what was asked, the books and how many match in all.
    pub catalog: Option<(String, Vec<Book>, usize)>,
    pub searching: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static VERSION: AtomicU64 = AtomicU64::new(0);
static INSTALLING: AtomicBool = AtomicBool::new(false);
/// The kiwix-serve this Oryx started, and the books it serves.
static SERVER: Mutex<Option<(Child, Vec<String>)>> = Mutex::new(None);
/// Downloads asked to stop, by the book's path.
static CANCELLED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Stops a book's download, keeping what's done so a later Download goes on from there.
pub fn cancel(file: &str) {
    if state().downloads.iter().any(|(p, _, _)| p == file) {
        CANCELLED.lock().unwrap().push(file.to_string());
    }
}

fn cancelled(file: &str) -> bool {
    CANCELLED.lock().unwrap().iter().any(|p| p == file)
}

pub fn state() -> State {
    let mut state = STATE.lock().unwrap();
    state.get_or_insert_with(|| State { tools: installed_tools().map(|(v, _)| v), ..Default::default() }).clone()
}

pub fn version() -> u64 {
    VERSION.load(Ordering::SeqCst)
}

fn change(f: impl FnOnce(&mut State)) {
    let mut state = STATE.lock().unwrap();
    f(state.get_or_insert_with(|| State { tools: installed_tools().map(|(v, _)| v), ..Default::default() }));
    VERSION.fetch_add(1, Ordering::SeqCst);
}

fn tools_dir() -> PathBuf {
    paths::llama_dir().with_file_name("kiwix")
}

/// The default folder for books: `D:\kiwix` on a PC with a D: drive, else `kiwix` in the user's folder.
pub fn default_dir() -> PathBuf {
    paths::default_models_dir().with_file_name("kiwix")
}

/// The folder books download to.
pub fn sources_dir(config: &crate::config::Config) -> PathBuf {
    config.sources_dir().map(PathBuf::from).unwrap_or_else(default_dir)
}

/// The installed kiwix-tools version and its kiwix-serve.exe.
fn installed_tools() -> Option<(String, PathBuf)> {
    let dir = tools_dir();
    let version = std::fs::read_to_string(dir.join("current.txt")).ok()?.trim().to_string();
    let exe = find_file(&dir.join(&version), "kiwix-serve.exe", 3)?;
    Some((version, exe))
}

fn find_file(dir: &Path, name: &str, depth: usize) -> Option<PathBuf> {
    let direct = dir.join(name);
    if direct.is_file() {
        return Some(direct);
    }
    if depth == 0 {
        return None;
    }
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().is_dir())
        .find_map(|e| find_file(&e.path(), name, depth - 1))
}

/// Downloads the newest kiwix-tools for Windows, in the background.
pub fn install_tools() {
    if INSTALLING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        let result = try_install_tools();
        change(|state| {
            state.busy = None;
            match &result {
                Ok(version) => {
                    state.tools = Some(version.clone());
                    state.problem = None;
                }
                Err(err) => state.problem = Some(format!("Couldn't get kiwix-tools: {err}")),
            }
        });
        if let Err(err) = &result {
            log::warn!("kiwix: couldn't get kiwix-tools: {err}");
        }
        INSTALLING.store(false, Ordering::SeqCst);
    });
}

fn try_install_tools() -> Result<String, String> {
    change(|state| state.busy = Some("Looking for the newest kiwix-tools…".into()));
    const HOST: &str = "download.kiwix.org";
    const DIR: &str = "/release/kiwix-tools/";
    let listing = http::get(&http::site(HOST), DIR, SLOW, 4 << 20)?;
    let name = kiwix::newest_tools(&String::from_utf8_lossy(&listing)).ok_or("no Windows build listed")?;
    let version = name.trim_start_matches("kiwix-tools_win-x86_64-").trim_end_matches(".zip").to_string();
    if installed_tools().is_some_and(|(have, _)| have == version) {
        return Ok(version);
    }
    let dir = tools_dir();
    let into = dir.join(&version);
    std::fs::create_dir_all(&into).map_err(|e| e.to_string())?;
    let zip = dir.join(&name);
    log::info!("kiwix: downloading {name}");
    http::download(HOST, &format!("{DIR}{name}"), &zip, |done| {
        change(|state| state.busy = Some(format!("Downloading kiwix-tools {version}: {} MB", done >> 20)));
    })?;
    change(|state| state.busy = Some("Unpacking kiwix-tools…".into()));
    let unpacked = unpack(&zip, &into);
    _ = std::fs::remove_file(&zip);
    unpacked?;
    find_file(&into, "kiwix-serve.exe", 3).ok_or("kiwix-serve.exe isn't in the download")?;
    std::fs::write(dir.join("current.txt"), &version).map_err(|e| e.to_string())?;
    log::info!("kiwix: kiwix-tools {version} installed");
    Ok(version)
}

fn endpoint() -> Endpoint {
    Endpoint { secure: false, host: "127.0.0.1".into(), port: kiwix::PORT, base: String::new() }
}

/// The sources that are on and whose file is there, in priority order.
pub fn usable(sources: &[Source]) -> Vec<Source> {
    sources.iter().filter(|s| s.on && Path::new(&s.file).is_file()).cloned().collect()
}

/// Makes sure kiwix-serve runs with these books, starting or restarting it.
fn ensure_server(files: &[String]) -> Result<Endpoint, String> {
    let mut server = SERVER.lock().unwrap();
    if let Some((child, served)) = server.as_mut() {
        if served.as_slice() == files && matches!(child.try_wait(), Ok(None)) {
            return Ok(endpoint());
        }
        _ = child.kill();
        _ = child.wait();
    }
    *server = None;
    let (_, exe) = installed_tools().ok_or("Get kiwix-tools in Settings → Sources first")?;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    _ = std::fs::create_dir_all(paths::log_dir());
    let log = std::fs::File::create(paths::log_dir().join("kiwix-serve.log")).map_err(|e| e.to_string())?;
    let log_err = log.try_clone().map_err(|e| e.to_string())?;
    log::info!("kiwix: starting kiwix-serve with {} books", files.len());
    let mut child = Command::new(&exe)
        // Only this PC can reach it, and it ends with Oryx.
        .args(["-i", "127.0.0.1", "-p", &kiwix::PORT.to_string(), "-a", &std::process::id().to_string()])
        .args(files)
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(log_err)
        .spawn()
        .map_err(|e| format!("couldn't start kiwix-serve: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if http::get(&endpoint(), "/catalog/v2/entries?count=1", QUICK, 1 << 20).is_ok() {
            break;
        }
        if let Ok(Some(code)) = child.try_wait() {
            return Err(format!("kiwix-serve stopped ({code}); see kiwix-serve.log in the logs folder"));
        }
        if Instant::now() > deadline {
            _ = child.kill();
            return Err("kiwix-serve didn't start".into());
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    *server = Some((child, files.to_vec()));
    Ok(endpoint())
}

/// Articles whose titles match the question or its words, first: a full-text search finds
/// pages that use a word, such as "WW2" in small articles, while the title "WW2" leads to World
/// War II. Each comes with its page's title and first paragraph, read through redirects.
fn title_hits(endpoint: &Endpoint, book: &str, question: &str) -> Vec<kiwix::Hit> {
    let mut found: Vec<kiwix::Hit> = Vec::new();
    for term in kiwix::title_terms(question) {
        let Ok(json) = http::get(endpoint, &kiwix::suggest_path(book, &term, 2), SLOW, 1 << 20) else { continue };
        for hit in kiwix::parse_suggest(&String::from_utf8_lossy(&json)) {
            // Only the title that is the term itself, not every title it starts.
            if !hit.title.eq_ignore_ascii_case(term.trim()) || found.iter().any(|h| h.path == hit.path) {
                continue;
            }
            found.push(hit);
        }
    }
    let mut hits: Vec<kiwix::Hit> = Vec::new();
    for mut hit in found.into_iter().take(4) {
        let Ok(page) = http::get(endpoint, &kiwix::raw_path(book, &hit.path), SLOW, 8 << 20) else { continue };
        let html = String::from_utf8_lossy(&page);
        if let Some(title) = kiwix::page_title(&html) {
            hit.title = title;
        }
        if hits.iter().any(|h| h.title == hit.title) {
            continue;
        }
        hit.snippet = kiwix::html_text(&html).into_iter().find(|p| p.len() > 80).unwrap_or_default();
        hit.snippet = hit.snippet.chars().take(400).collect();
        hits.push(hit);
    }
    if !hits.is_empty() {
        // How many, never which: the log says nothing of what's asked.
        log::info!("kiwix: {} articles by their titles", hits.len());
    }
    hits
}

/// Passages for a question from the sources that are on: a few articles, the best of them
/// first, taken from the books in their order. Blocks.
/// With `meaning`, search by meaning picks the articles: each book's hits, by how near their
/// title and snippet come to what's asked.
pub fn find(
    question: &str,
    sources: &[Source],
    reading: Reading,
    meaning: Option<&super::ai::Setup>,
) -> Result<Vec<Passage>, String> {
    let sources = usable(sources);
    if sources.is_empty() {
        return Ok(Vec::new());
    }
    let files: Vec<String> = sources.iter().map(|s| s.file.clone()).collect();
    let endpoint = ensure_server(&files)?;
    let query = kiwix::search_query(question);
    let started = Instant::now();
    // Each book's best hits, then taken in turns so the first book leads and others still count.
    let mut lists: Vec<(Source, Vec<kiwix::Hit>)> = Vec::new();
    for source in &sources {
        let book = source.book();
        let per_book = if meaning.is_some() { 12 } else { reading.articles.clamp(3, 8) };
        let mut hits = title_hits(&endpoint, &book, question);
        match http::get(&endpoint, &kiwix::search_path(&book, &query, per_book), SLOW, 4 << 20) {
            Ok(xml) => {
                for hit in kiwix::parse_search(&String::from_utf8_lossy(&xml), &book) {
                    if !hits.iter().any(|h| h.title.eq_ignore_ascii_case(&hit.title)) {
                        hits.push(hit);
                    }
                }
            }
            Err(err) => log::warn!("kiwix: searching {book}: {err}"),
        }
        lists.push((source.clone(), hits));
    }
    let mut picked = Vec::new();
    if let Some(setup) = meaning {
        let all: Vec<(Source, kiwix::Hit)> =
            lists.iter().flat_map(|(source, hits)| hits.iter().map(move |hit| (source.clone(), hit.clone()))).collect();
        let texts: Vec<String> =
            all.iter().map(|(_, hit)| super::meaning::document_text(setup, &hit.title, &hit.snippet)).collect();
        match super::meaning::scores(setup, question, &texts) {
            Ok(scores) => {
                let mut ranked: Vec<(f32, (Source, kiwix::Hit))> = scores.into_iter().zip(all).collect();
                ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
                picked = ranked.into_iter().take(reading.articles).map(|(_, hit)| hit).collect();
            }
            Err(err) => log::warn!("kiwix: no search by meaning: {err}"),
        }
    }
    let ranked = !picked.is_empty();
    for round in (0..8).filter(|_| !ranked) {
        for (source, hits) in &lists {
            if let Some(hit) = hits.get(round)
                && picked.len() < reading.articles
            {
                picked.push((source.clone(), hit.clone()));
            }
        }
    }
    let mut passages = Vec::new();
    for (source, hit) in picked {
        let book = source.book();
        let Ok(page) = http::get(&endpoint, &kiwix::raw_path(&book, &hit.path), SLOW, 8 << 20) else { continue };
        let html = String::from_utf8_lossy(&page);
        let text = kiwix::best_paragraphs(&kiwix::html_text(&html), question, reading.chars);
        let text = if text.is_empty() { hit.snippet.clone() } else { text };
        if text.is_empty() {
            continue;
        }
        let local = format!("http://127.0.0.1:{}/content/{book}/{}", kiwix::PORT, hit.path).replace(' ', "%20");
        let url =
            kiwix::canonical_url(&html).or_else(|| kiwix::web_url(&source.name(), &hit.path)).unwrap_or(local.clone());
        let book_title = if hit.book.is_empty() { source.name() } else { hit.book.clone() };
        passages.push(Passage { book: book_title, title: hit.title.clone(), url, text, local });
    }
    log::info!("kiwix: {} passages in {:.1}s", passages.len(), started.elapsed().as_secs_f32());
    Ok(passages)
}

/// Searches the online catalog, in the background; the settings window shows the result.
pub fn search_catalog(query: String, lang: String) {
    change(|state| state.searching = true);
    std::thread::spawn(move || {
        let path = kiwix::catalog_path(&query, &lang, 0, 40);
        let result = http::get(&http::site(kiwix::CATALOG_HOST), &path, SLOW, 16 << 20)
            .and_then(|xml| kiwix::parse_catalog(&String::from_utf8_lossy(&xml)));
        change(|state| {
            state.searching = false;
            match result {
                Ok((books, total)) => {
                    state.catalog = Some((query, books, total));
                    state.problem = None;
                }
                Err(err) => state.problem = Some(format!("Couldn't search the Kiwix catalog: {err}")),
            }
        });
    });
}

/// Downloads a book into `to` in the background, as a .part file renamed when done. A
/// .part file from an earlier try goes on from where it stopped.
pub fn download(title: String, url: String, bytes: u64, to: PathBuf) {
    let path = to.to_string_lossy().to_string();
    // Asked again before a stop took effect: it just goes on.
    CANCELLED.lock().unwrap().retain(|p| *p != path);
    {
        let mut state = STATE.lock().unwrap();
        let state =
            state.get_or_insert_with(|| State { tools: installed_tools().map(|(v, _)| v), ..Default::default() });
        if state.downloads.iter().any(|(p, _, _)| *p == path) {
            return;
        }
        state.downloads.push((path.clone(), 0, bytes));
    }
    VERSION.fetch_add(1, Ordering::SeqCst);
    std::thread::spawn(move || {
        let result = (|| {
            let (host, url_path) = split_url(&url).ok_or("odd download link")?;
            if let Some(dir) = to.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            let part = part_file(&to);
            log::info!("kiwix: downloading {url}");
            // Big downloads lose their connection now and then: go on from where it stopped.
            let mut tries = 0;
            let mut server_total = None;
            loop {
                let had = part_size(&to);
                let mut last = Instant::now();
                let result = http::download_resume(&host, &url_path, &part, |done, total| {
                    if cancelled(&path) {
                        return false;
                    }
                    if total.is_some() {
                        server_total = total;
                    }
                    if last.elapsed() > Duration::from_millis(500) {
                        last = Instant::now();
                        change(|state| {
                            if let Some(d) = state.downloads.iter_mut().find(|(p, _, _)| *p == path) {
                                d.1 = done;
                                if let Some(total) = total {
                                    d.2 = total;
                                }
                            }
                        });
                    }
                    true
                });
                match result {
                    Ok(()) => break,
                    Err(err) if err == http::STOPPED => return Err(err),
                    // Taken off the list while the connection was down.
                    Err(_) if cancelled(&path) => return Err(http::STOPPED.to_string()),
                    Err(err) if tries < 20 && !err.contains("answered 4") => {
                        // Tries in a row that got nothing: a big book may lose its connection
                        // any number of times.
                        tries = if part_size(&to) > had { 1 } else { tries + 1 };
                        log::warn!("kiwix: {err}; going on in a moment (try {tries})");
                        let until = Instant::now() + Duration::from_secs(5 * tries.min(6));
                        while Instant::now() < until {
                            if cancelled(&path) {
                                return Err(http::STOPPED.to_string());
                            }
                            std::thread::sleep(LOOK_AGAIN);
                        }
                    }
                    Err(err) => return Err(err),
                }
            }
            let got = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
            // The server's size is the truth; the catalog's can be off by a little.
            let expected = server_total.unwrap_or(bytes.saturating_sub(CATALOG_SLACK));
            if got < expected {
                return Err(format!("it stopped at {} of {}", kiwix::size_label(got), kiwix::size_label(bytes)));
            }
            std::fs::rename(&part, &to).map_err(|e| e.to_string())
        })();
        change(|state| {
            state.downloads.retain(|(p, _, _)| *p != path);
            if let Err(err) = &result
                && err != http::STOPPED
            {
                state.problem = Some(format!("Couldn't download {title}: {err}"));
            }
        });
        match result {
            Ok(()) => log::info!("kiwix: downloaded {}", to.display()),
            Err(err) => log::warn!("kiwix: download of {url} stopped: {err}"),
        }
    });
}

/// How often a stopped download is looked at again.
const LOOK_AGAIN: Duration = Duration::from_millis(250);

/// How long a download may take to stop: a connection that hangs gives up after 5 minutes.
const STOPS_WITHIN: Duration = Duration::from_secs(330);

/// How far the catalog's size for a book may be off from the real file, in bytes. Wikipedia's
/// 127 GB book is listed 800 bytes bigger than the server sends.
const CATALOG_SLACK: u64 = 1 << 20;

/// Where a book downloads to before it's whole.
pub fn part_file(to: &Path) -> PathBuf {
    to.with_extension("zim.part")
}

/// Bytes downloaded so far of a book that isn't whole yet.
pub fn part_size(to: &Path) -> Option<u64> {
    std::fs::metadata(part_file(to)).ok().map(|m| m.len())
}

/// Unfinished downloads in the sources folder that aren't on the list, such as one whose
/// entry was lost: back on the list, so they go on.
pub fn orphans(dir: &Path, sources: &[Source]) -> Vec<Source> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<Source> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            let book = name.strip_suffix(".part").filter(|b| b.ends_with(".zim"))?;
            let file = dir.join(book).to_string_lossy().to_string();
            let listed = sources.iter().any(|s| Path::new(&s.file) == Path::new(&file));
            (!listed).then(|| Source { file, on: true, url: kiwix::guess_url(book), size: 0 })
        })
        .collect();
    found.sort_by(|a, b| a.file.cmp(&b.file));
    found
}

/// Takes a book off for good: stops its download and deletes what's downloaded so far, so it
/// doesn't come back on the next start. A whole book's file stays.
pub fn forget(file: &str) {
    cancel(file);
    let part = part_file(Path::new(file));
    let file = file.to_string();
    std::thread::spawn(move || {
        // The download stops at its next chunk; then its file can go. Not before: it's the
        // download's own, or another's, asked for again meanwhile.
        let downloading = || state().downloads.iter().any(|(p, _, _)| *p == file);
        let until = Instant::now() + STOPS_WITHIN;
        while downloading() && Instant::now() < until {
            std::thread::sleep(LOOK_AGAIN);
        }
        if part.is_file() && !downloading() {
            match std::fs::remove_file(&part) {
                Ok(()) => log::info!("kiwix: deleted {}", part.display()),
                Err(err) => log::warn!("kiwix: couldn't delete {}: {err}", part.display()),
            }
        }
        VERSION.fetch_add(1, Ordering::SeqCst);
    });
}

/// Goes on with the downloads that stopped, such as when Oryx restarted for an update.
pub fn resume_downloads(sources: &[Source]) {
    for source in sources {
        let to = PathBuf::from(&source.file);
        // A file shorter than the book is a download that was cut: it goes on.
        let short = source.size > 0 && std::fs::metadata(&to).is_ok_and(|m| m.len() + CATALOG_SLACK < source.size);
        if short && part_size(&to).is_none() && std::fs::rename(&to, part_file(&to)).is_ok() {
            log::info!("kiwix: {} is cut short", to.display());
        }
        if to.is_file() || part_size(&to).is_none() {
            continue;
        }
        let file_name = to.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let url = if source.url.is_empty() { kiwix::guess_url(&file_name) } else { source.url.clone() };
        log::info!("kiwix: going on with {file_name}");
        download(source.book(), url, source.size, to);
    }
}
