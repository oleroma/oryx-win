//! The answers kept for the answer page, and the questions being answered. A question runs on
//! its own thread whether or not a window shows it, so a Deep answer goes on in the background
//! and lands in the history when done.

use super::ai::{self, Event, Request, Setup};
use super::paths;
use crate::ai::Piece;
use crate::answers::{Conversation, History, INTERRUPTED, STOPPED, Turn};
use crate::kiwix::Passage;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static HISTORY: Mutex<Option<History>> = Mutex::new(None);
static LIVE: Mutex<Vec<Live>> = Mutex::new(Vec::new());
static VERSION: AtomicU64 = AtomicU64::new(0);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
/// A backup or a virus scanner may hold the file for a moment.
const READ_TRIES: usize = 4;
const BETWEEN_TRIES: std::time::Duration = std::time::Duration::from_millis(30);
/// Held while the file is written, so an older history never lands over a newer one.
static SAVING: Mutex<()> = Mutex::new(());

/// A question being answered now.
#[derive(Clone)]
pub struct Live {
    /// This asking of it: the same question can be asked twice in a conversation.
    id: u64,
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

impl Live {
    /// The question as it's kept, with what was answered so far and why there's no more.
    fn turn(self, problem: Option<String>) -> Turn {
        let sources = self.sources.unwrap_or_default();
        Turn {
            question: self.question,
            answer: self.text,
            unchecked: sources.is_empty(),
            sources,
            model: self.model,
            deep: self.deep,
            problem,
        }
    }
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
    if history.is_none() {
        *history = read();
    }
    // Not to be read now: what's asked of it goes nowhere, and the file is left alone.
    f(history.as_mut().unwrap_or(&mut History::default()))
}

/// The history on disk. One that's broken is copied next to itself first, as the next save writes
/// over it. None while it can't be read, or that copy can't be made: it's looked at again later.
fn read() -> Option<History> {
    let mut tries = 1;
    let text = loop {
        match std::fs::read_to_string(file()) {
            Ok(text) => break text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Some(History::default()),
            // Not text at all: as broken as one that doesn't parse.
            Err(err) if err.kind() == std::io::ErrorKind::InvalidData => break String::new(),
            Err(err) if tries == READ_TRIES => {
                log::warn!("answers: couldn't read them: {err}");
                return None;
            }
            Err(_) => tries += 1,
        }
        std::thread::sleep(BETWEEN_TRIES);
    };
    let err = match History::parse(&text) {
        Ok(history) => return Some(history),
        Err(err) => err,
    };
    let copy = file().with_file_name(format!("answers.broken-{}.json", now()));
    match std::fs::copy(file(), &copy) {
        Ok(_) => log::warn!("answers: the file doesn't read ({err}); kept as {}", copy.display()),
        Err(copying) => {
            log::warn!("answers: the file doesn't read ({err}) and couldn't be copied: {copying}");
            return None;
        }
    }
    Some(History::default())
}

fn save() {
    std::thread::spawn(save_now);
}

/// Writes the history as it is now, whole or not at all.
fn save_now() {
    let _saving = SAVING.lock().unwrap();
    let Some(json) = HISTORY.lock().unwrap().as_ref().map(History::to_json) else { return };
    let temp = file().with_extension("json.tmp");
    if let Err(err) = std::fs::write(&temp, json).and_then(|()| std::fs::rename(&temp, file())) {
        log::warn!("answers: couldn't save: {err}");
    }
}

/// Keeps what the questions still being answered have so far, as Oryx quits.
pub fn quit() {
    for live in LIVE.lock().unwrap().drain(..) {
        live.stop.store(true, Ordering::SeqCst);
        put(&live.conversation.clone(), live.turn(Some(INTERRUPTED.into())));
    }
    // One that just finished may not be saved yet either.
    save_now();
}

pub fn get(id: &str) -> Option<Conversation> {
    with_history(|h| h.get(id).cloned())
}

/// The kept conversations matching a search, newest first.
pub fn search(query: &str) -> Vec<Conversation> {
    with_history(|h| h.search(query).into_iter().cloned().collect())
}

/// Deletes a conversation. What's still being answered in it stops, so it doesn't come back.
pub fn remove(id: &str) {
    stop(id);
    {
        let mut live = LIVE.lock().unwrap();
        live.retain(|l| l.conversation != id);
        with_history(|h| h.remove(id));
    }
    save();
    bump();
}

/// Keeps a finished question and answer, as a new conversation or a follow-up in one.
pub fn keep(conversation: &str, turn: Turn) {
    put(conversation, turn);
    save();
    bump();
}

fn put(conversation: &str, turn: Turn) {
    with_history(|h| {
        let mut c = h.get(conversation).cloned().unwrap_or_else(|| Conversation {
            id: conversation.to_string(),
            started: now(),
            turns: Vec::new(),
        });
        c.turns.push(turn);
        h.put(c);
    });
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

fn update(id: u64, f: impl FnOnce(&mut Live)) {
    if let Some(live) = LIVE.lock().unwrap().iter_mut().find(|l| l.id == id) {
        f(live);
    }
    bump();
}

/// Asks a question in a conversation, as a follow-up to what's kept of it. A Deep answer reads
/// many sources and says so with a notification when it's done. One being answered already isn't
/// asked again, unless it was stopped.
pub fn ask(setup: Setup, conversation: String, question: String, deep: bool) {
    let same = |l: &Live| {
        l.conversation == conversation
            && l.question == question
            && l.deep == deep
            && !l.stop.load(Ordering::SeqCst)
    };
    if LIVE.lock().unwrap().iter().any(same) {
        return;
    }
    let earlier = get(&conversation).map(|c| c.turns).unwrap_or_default();
    let stop = Arc::new(AtomicBool::new(false));
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    LIVE.lock().unwrap().push(Live {
        id,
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
        question,
        extra: String::new(),
        earlier,
        reading: if deep { super::kiwix::DEEP_READ } else { super::kiwix::QUICK_READ },
        quick: false,
    };
    std::thread::spawn(move || {
        ai::ask_with(&setup, &request, stop.clone(), |event| match event {
            Event::Waiting(text) => update(id, |l| l.waiting = Some(text)),
            Event::Model(model) => update(id, |l| l.model = ai::short_name(&model)),
            Event::Sources(passages) => update(id, |l| l.sources = Some(passages)),
            Event::Piece(Piece::Text(text)) => update(id, |l| {
                l.waiting = None;
                l.text.push_str(&text);
            }),
            Event::Piece(Piece::Thinking(_)) => update(id, |l| {
                if l.text.is_empty() {
                    l.waiting = Some("Thinking…".into());
                }
            }),
            Event::Piece(Piece::Error(err)) => update(id, |l| l.error = Some(err)),
            Event::Piece(Piece::Done) => {}
        });
        // Out of the running ones and into the history in one go: deleting the conversation or
        // quitting meanwhile finds it in one of the two.
        let (question, problem) = {
            let mut list = LIVE.lock().unwrap();
            // Deleted, or kept already as Oryx quits.
            let Some(at) = list.iter().position(|l| l.id == id) else { return };
            let live = list.remove(at);
            let problem = if stop.load(Ordering::SeqCst) { Some(STOPPED.to_string()) } else { live.error.clone() };
            let turn = live.turn(problem);
            let said = (turn.question.clone(), turn.problem.clone());
            if turn.worth_keeping() {
                put(&conversation, turn);
            }
            said
        };
        save();
        bump();
        match problem.as_deref() {
            None if deep => _ = super::toasts::show("Deep answer ready", &question),
            Some(err) if deep && err != STOPPED => _ = super::toasts::show("The Deep answer didn't finish", err),
            _ => {}
        }
    });
}
