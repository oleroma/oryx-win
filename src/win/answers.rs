//! The answers kept for the answer page, and the questions being answered. A question runs on
//! its own thread whether or not a window shows it, so a Deep answer goes on in the background
//! and lands in the history when done.

use super::ai::{self, Event, Request, Setup};
use super::paths;
use oryx_win::ai::Piece;
use oryx_win::answers::{Conversation, History, Turn};
use oryx_win::kiwix::Passage;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static HISTORY: Mutex<Option<History>> = Mutex::new(None);
static LIVE: Mutex<Vec<Live>> = Mutex::new(Vec::new());
static VERSION: AtomicU64 = AtomicU64::new(0);

/// A question being answered now.
#[derive(Clone)]
pub struct Live {
    pub conversation: String,
    pub question: String,
    pub text: String,
    pub waiting: Option<String>,
    pub sources: Option<Vec<Passage>>,
    pub model: String,
    pub deep: bool,
    pub error: Option<String>,
    stop: Arc<AtomicBool>,
}

/// Counts changes, so a window knows to draw again.
pub fn version() -> u64 {
    VERSION.load(Ordering::SeqCst)
}

fn bump() {
    VERSION.fetch_add(1, Ordering::SeqCst);
}

fn file() -> std::path::PathBuf {
    paths::log_dir().with_file_name("answers.json")
}

fn with_history<T>(f: impl FnOnce(&mut History) -> T) -> T {
    let mut history = HISTORY.lock().unwrap();
    let history = history.get_or_insert_with(|| History::parse(&std::fs::read_to_string(file()).unwrap_or_default()));
    f(history)
}

fn save() {
    let json = with_history(|h| h.to_json());
    std::thread::spawn(move || {
        if let Err(err) = std::fs::write(file(), json) {
            log::warn!("answers: couldn't save: {err}");
        }
    });
}

pub fn get(id: &str) -> Option<Conversation> {
    with_history(|h| h.get(id).cloned())
}

/// The kept conversations matching a search, newest first.
pub fn search(query: &str) -> Vec<Conversation> {
    with_history(|h| h.search(query).into_iter().cloned().collect())
}

pub fn remove(id: &str) {
    with_history(|h| h.remove(id));
    save();
    bump();
}

/// Keeps a finished question and answer, as a new conversation or a follow-up in one.
pub fn keep(conversation: &str, turn: Turn) {
    with_history(|h| {
        let mut c = h.get(conversation).cloned().unwrap_or_else(|| Conversation {
            id: conversation.to_string(),
            started: now(),
            turns: Vec::new(),
        });
        c.turns.push(turn);
        h.put(c);
    });
    save();
    bump();
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// A new conversation's id.
pub fn new_id() -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{nanos:x}")
}

/// The questions being answered in a conversation.
pub fn live(conversation: &str) -> Vec<Live> {
    LIVE.lock().unwrap().iter().filter(|l| l.conversation == conversation).cloned().collect()
}

/// Whether any Deep answer is being worked on.
pub fn deep_running() -> usize {
    LIVE.lock().unwrap().iter().filter(|l| l.deep).count()
}

/// Stops the questions being answered in a conversation.
pub fn stop(conversation: &str) {
    for live in LIVE.lock().unwrap().iter().filter(|l| l.conversation == conversation) {
        live.stop.store(true, Ordering::SeqCst);
    }
}

fn update(conversation: &str, question: &str, f: impl FnOnce(&mut Live)) {
    if let Some(live) =
        LIVE.lock().unwrap().iter_mut().find(|l| l.conversation == conversation && l.question == question)
    {
        f(live);
    }
    bump();
}

/// Asks a question in a conversation, as a follow-up to what's kept of it. A Deep answer reads
/// many sources and says so with a notification when it's done.
pub fn ask(setup: Setup, conversation: String, question: String, deep: bool) {
    let earlier = get(&conversation).map(|c| c.turns).unwrap_or_default();
    let stop = Arc::new(AtomicBool::new(false));
    LIVE.lock().unwrap().push(Live {
        conversation: conversation.clone(),
        question: question.clone(),
        text: String::new(),
        waiting: Some(if deep { "Reading many sources…".into() } else { "Asking…".into() }),
        sources: None,
        model: String::new(),
        deep,
        error: None,
        stop: stop.clone(),
    });
    bump();
    let request = Request {
        question: question.clone(),
        extra: String::new(),
        earlier,
        reading: if deep { super::kiwix::DEEP_READ } else { super::kiwix::QUICK_READ },
        quick: false,
    };
    std::thread::spawn(move || {
        let (c, q) = (conversation.clone(), question.clone());
        ai::ask_with(&setup, &request, stop, |event| match event {
            Event::Waiting(text) => update(&c, &q, |l| l.waiting = Some(text)),
            Event::Model(id) => update(&c, &q, |l| l.model = ai::short_name(&id)),
            Event::Sources(passages) => update(&c, &q, |l| l.sources = Some(passages)),
            Event::Piece(Piece::Text(text)) => update(&c, &q, |l| {
                l.waiting = None;
                l.text.push_str(&text);
            }),
            Event::Piece(Piece::Thinking(_)) => update(&c, &q, |l| {
                if l.text.is_empty() {
                    l.waiting = Some("Thinking…".into());
                }
            }),
            Event::Piece(Piece::Error(err)) => update(&c, &q, |l| l.error = Some(err)),
            Event::Piece(Piece::Done) => {}
        });
        let finished = {
            let mut list = LIVE.lock().unwrap();
            let at = list.iter().position(|l| l.conversation == conversation && l.question == question);
            at.map(|at| list.remove(at))
        };
        bump();
        let Some(live) = finished else { return };
        if live.error.is_some() && live.text.is_empty() {
            log::warn!("answers: {}", live.error.unwrap_or_default());
            return;
        }
        let sources = live.sources.unwrap_or_default();
        keep(
            &conversation,
            Turn {
                question: live.question.clone(),
                answer: live.text,
                unchecked: sources.is_empty(),
                sources,
                model: live.model,
                deep,
            },
        );
        if deep {
            super::toasts::show("Deep answer ready", &live.question);
        }
    });
}
