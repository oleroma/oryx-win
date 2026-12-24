//! The answer page: a conversation with follow-up questions, Deep answers that read many
//! sources in the background, and the history of earlier answers to search, reopen and save as
//! Markdown. The same page as the GPUI Oryx's (`src/win/answer_window.rs`), on the same history.

use std::cell::RefCell;
use std::time::Duration;

use oryx_win::answers::Turn;
use oryx_win::kiwix;
use oryx_win::sys::{ai, answers, launch};
use rune::{
    App, AppHandle, AppSpec, Cx, El, KeyEvent, ScrollSpec, TextEdit, TextStyle, Tx, WindowSpec, col, el, row, text,
    text_input,
};
use rune_kit::markdown::Markdown;
use rune_kit::{Button, ButtonVariant, Kit};

use crate::store::Store;

thread_local! {
    /// The open page, to show another conversation in and bring to front.
    static OPEN: RefCell<Option<(AppHandle<Page>, rune::WindowHandle)>> = const { RefCell::new(None) };
}

/// Opens the answer page on a conversation (the newest when None), or brings it to front.
pub fn open(conversation: Option<String>) {
    let open = OPEN.with(|o| o.borrow().clone());
    if let Some((me, window)) = open {
        me.update(move |page, tx| {
            if conversation.is_some() {
                page.show(conversation, tx);
            }
        });
        window.focus();
        return;
    }
    let mut spec = AppSpec::new("Oryx answers", (980.0, 700.0), || unreachable!(), view);
    spec.poll = Some(poll);
    let app = App::new(spec);
    let me = app.handle();
    let first = conversation.or_else(|| answers::search("").first().map(|c| c.id.clone()));
    let app = app
        .init(move || {
            let mut page = Page::new();
            page.current = first.clone();
            page
        })
        .on_window_released(|_| OPEN.with(|o| *o.borrow_mut() = None));
    let window = rune::open_window(WindowSpec::from_app("answers", app));
    window.focus();
    OPEN.with(|o| *o.borrow_mut() = Some((me, window)));
}

pub struct Page {
    /// The conversation shown, by id; None is a new one.
    current: Option<String>,
    search: TextEdit,
    input: TextEdit,
    /// The answers' version last drawn, and whether that was dark.
    seen: u64,
    dark: bool,
    store: Store,
}

impl Page {
    fn new() -> Page {
        let mut input = TextEdit::new("");
        input.focused = true;
        let store = Store::load();
        Page {
            current: None,
            search: TextEdit::new(""),
            input,
            seen: answers::version(),
            dark: crate::window::dark(&store.config),
            store,
        }
    }

    fn show(&mut self, conversation: Option<String>, tx: &mut Tx) {
        self.current = conversation;
        self.input.focused = true;
        self.search.focused = false;
        tx.scroll_into_view("thread-end");
    }

    /// Asks what's typed, as a follow-up in the conversation shown or as a new one.
    fn ask(&mut self, deep: bool, tx: &mut Tx) {
        let typed = self.input.text.trim().to_string();
        // A Deep answer with nothing typed reads more for the last question.
        let question = if typed.is_empty() && deep {
            match self.current.as_deref().and_then(answers::get).and_then(|c| c.turns.last().cloned()) {
                Some(last) => last.question,
                None => return,
            }
        } else {
            typed
        };
        if question.is_empty() {
            return;
        }
        let id = self.current.clone().unwrap_or_else(answers::new_id);
        answers::ask(ai::Setup::from(&Store::load().config), id.clone(), question, deep);
        let mut input = TextEdit::new("");
        input.focused = true;
        self.input = input;
        self.show(Some(id), tx);
    }

    /// Saves the conversation as Markdown in Documents, and shows it in Explorer.
    fn save_markdown(&self) {
        let Some(conversation) = self.current.as_deref().and_then(answers::get) else { return };
        let home = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from).unwrap_or_default();
        let documents = home.join("Documents");
        let folder = if documents.is_dir() { documents } else { home };
        let name: String = conversation
            .title()
            .chars()
            .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { ' ' })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let name = if name.is_empty() { "Answer".to_string() } else { name.chars().take(60).collect() };
        let mut path = folder.join(format!("{name}.md"));
        let mut n = 2;
        while path.exists() {
            path = folder.join(format!("{name} ({n}).md"));
            n += 1;
        }
        match std::fs::write(&path, conversation.markdown()) {
            Ok(()) => {
                let _ = std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
            }
            Err(err) => log::warn!("answers: couldn't save {}: {err}", path.display()),
        }
    }
}

/// Answers come in on their own threads: drawn again while anything changes.
fn poll(page: &mut Page, _: f64, tx: &mut Tx) -> bool {
    tx.wake_after(Duration::from_millis(120));
    page.store.reload_if_changed();
    // The thread stays at its end by itself while it's there; scrolled up to read, it stays put.
    let now = (answers::version(), crate::window::dark(&page.store.config));
    let changed = now != (page.seen, page.dark);
    (page.seen, page.dark) = now;
    changed
}

const BODY: TextStyle = TextStyle::new(14.0, 400.0);
const SMALL: TextStyle = TextStyle::new(12.0, 400.0);
const QUESTION: TextStyle = TextStyle::new(17.0, 600.0);

fn sidebar(page: &Page, k: &Kit) -> El {
    let c = &k.c;
    let list = answers::search(page.search.text.trim());
    let mut rows = col().w_full().gap(2.0);
    for conversation in list {
        let on = page.current.as_deref() == Some(conversation.id.as_str());
        let id = conversation.id.clone();
        let more = conversation.turns.len().saturating_sub(1);
        let mut line = col().key(format!("conv/{}", conversation.id)).w_full().px(12.0).py(8.0).radius(6.0).child(
            text(conversation.title()).font(BODY).color(if on { c.text_inverse } else { c.text_base }).truncate(),
        );
        if more > 0 {
            let s = if more == 1 { "" } else { "s" };
            line = line.child(text(format!("{more} follow-up{s}")).font(SMALL).color(c.text_muted));
        }
        if on {
            line = line.fill(c.bg_inverse);
        }
        rows = rows.child(line.on_press_tx(move |page: &mut Page, tx: &mut Tx| page.show(Some(id.clone()), tx)));
    }
    let search = text_input(&page.search, BODY)
        .key("search")
        .label("Search answers")
        .single_line()
        .grow(1.0)
        .px(8.0)
        .py(6.0)
        .radius(6.0)
        .border(1.0, c.border_muted)
        .placeholder("Search answers", c.text_faint)
        .on_edit(|page: &mut Page| &mut page.search);
    col()
        .w(260.0)
        .h_full()
        .padding(8.0)
        .gap(8.0)
        .child(
            row().w_full().gap(8.0).items_center().child(search).child(
                Button::new("New")
                    .variant(ButtonVariant::Outline)
                    .on_press_tx(|page: &mut Page, tx: &mut Tx| page.show(None, tx))
                    .build(k),
            ),
        )
        .child(col().w_full().grow(1.0).scroll(ScrollSpec::default()).child(rows))
}

fn turn(key: String, turn: &Turn, live: Option<&answers::Live>, k: &Kit) -> El {
    let sources = turn.sources.as_slice();
    let mut source = kiwix::link_citations(&turn.answer, sources);
    if !sources.is_empty() && live.is_none() {
        source.push_str("\n\n---\n");
        for (n, passage) in sources.iter().enumerate() {
            let url = passage.url.replace(' ', "%20").replace(')', "%29");
            source.push_str(&format!("\n\\[{}\\] [{}]({url}) · {}  ", n + 1, passage.title, passage.book));
        }
    }
    let mut note = match (live, turn.deep, turn.unchecked) {
        (Some(l), _, _) if l.error.is_some() => l.error.clone().unwrap_or_default(),
        (Some(l), _, _) => l.waiting.clone().unwrap_or_default(),
        (None, true, _) => format!("Deep answer · {}", turn.model),
        (None, false, true) => format!("From the model's own knowledge, unchecked · {}", turn.model),
        (None, false, false) => format!("From your offline sources · {}", turn.model),
    };
    if let Some(problem) = &turn.problem {
        note = if turn.answer.trim().is_empty() { problem.clone() } else { format!("{problem} · {}", turn.model) };
    }
    let mut out = col()
        .key(key)
        .w_full()
        .gap(8.0)
        .px(0.0)
        .py(8.0)
        .child(text(turn.question.clone()).font(QUESTION).color(k.c.text_base).wrap());
    if !source.trim().is_empty() {
        out = out.child(
            Markdown::new(source)
                .selectable(true)
                .streaming(live.is_some())
                .on_link(|_: &mut Page, url: &str| launch::open_link(url))
                .build(k),
        );
    }
    out.child(text(note).font(SMALL).color(k.c.text_muted))
}

/// A turn that's still being answered, shown like a finished one.
fn live_turn(live: &answers::Live) -> Turn {
    Turn {
        question: live.question.clone(),
        answer: live.text.clone(),
        sources: live.sources.clone().unwrap_or_default(),
        model: live.model.clone(),
        deep: live.deep,
        unchecked: live.sources.as_ref().is_none_or(|s| s.is_empty()),
        problem: None,
    }
}

fn view(page: &Page, cx: &mut Cx<Page>) -> El {
    let _ = cx;
    let k = Kit::neutral(page.dark);
    let c = &k.c;
    let conversation = page.current.as_deref().and_then(answers::get);
    let live = page.current.as_deref().map(answers::live).unwrap_or_default();
    let mut turns = col().w_full().gap(8.0);
    let mut empty = true;
    if let Some(conv) = &conversation {
        for (i, t) in conv.turns.iter().enumerate() {
            turns = turns.child(turn(format!("turn/{}/{i}", conv.id), t, None, &k));
            empty = false;
        }
    }
    for (i, l) in live.iter().enumerate() {
        turns = turns.child(turn(format!("live/{i}"), &live_turn(l), Some(l), &k));
        empty = false;
    }
    let mut thread = col().w_full().px(24.0).py(16.0);
    if empty {
        thread = thread.child(
            text("Ask a question below. Answers search your offline sources first and cite them like [1].")
                .font(BODY)
                .color(c.text_muted)
                .wrap(),
        );
    }
    thread = thread.child(turns).child(el().key("thread-end").h(1.0).w_full());
    let bar = ask_bar(page, conversation.is_some(), !live.is_empty(), &k);
    let main = col()
        .grow(1.0)
        .h_full()
        .child(col().w_full().grow(1.0).scroll(ScrollSpec { stick_bottom: true }).child(thread))
        .child(el().w_full().h(1.0).fill(c.border_muted))
        .child(bar);
    row()
        .w_full()
        .h_full()
        .fill(c.page)
        .child(sidebar(page, &k))
        .child(el().w(1.0).h_full().fill(c.border_muted))
        .child(main)
}

/// The bar under the conversation: the question box, Ask and Deep answer, Stop while it runs,
/// and Save and Delete for a conversation kept (`has`).
fn ask_bar(page: &Page, has: bool, running: bool, k: &Kit) -> El {
    let c = &k.c;
    let placeholder = if page.current.is_some() { "Ask a follow-up" } else { "Ask a question" };
    let input = text_input(&page.input, BODY)
        .key("ask")
        .label(placeholder)
        .single_line()
        .w_full()
        .px(10.0)
        .py(8.0)
        .radius(6.0)
        .border(1.0, c.border_muted)
        .placeholder(placeholder, c.text_faint)
        .on_edit(|page: &mut Page| &mut page.input)
        .on_submit(|page: &mut Page, tx: &mut Tx| page.ask(false, tx))
        .on_input_key(|_: &mut Page, ev: &KeyEvent, tx: &mut Tx| {
            if ev.is_command('w') {
                tx.close_window();
                return true;
            }
            false
        });
    let mut buttons = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(
            Button::new("Ask")
                .variant(ButtonVariant::Submit)
                .on_press_tx(|p: &mut Page, tx: &mut Tx| p.ask(false, tx))
                .build(k),
        )
        .child(
            Button::new("Deep answer")
                .variant(ButtonVariant::Outline)
                .help("Reads many sources in the background")
                .on_press_tx(|p: &mut Page, tx: &mut Tx| p.ask(true, tx))
                .build(k),
        );
    if running {
        let id = page.current.clone().unwrap_or_default();
        buttons = buttons.child(
            Button::new("Stop")
                .variant(ButtonVariant::Ghost)
                .on_press(move |_: &mut Page| answers::stop(&id))
                .build(k),
        );
    }
    buttons = buttons.child(el().grow(1.0));
    if let n @ 1.. = answers::deep_running() {
        let s = if n == 1 { "" } else { "s" };
        buttons = buttons.child(text(format!("{n} Deep answer{s} in the background")).font(SMALL).color(c.text_muted));
    }
    if has {
        buttons = buttons
            .child(
                Button::new("Save as Markdown")
                    .variant(ButtonVariant::Ghost)
                    .on_press(|p: &mut Page| p.save_markdown())
                    .build(k),
            )
            .child(
                Button::new("Delete")
                    .variant(ButtonVariant::Ghost)
                    .help("Removes this conversation from the history")
                    .on_press_tx(|p: &mut Page, tx: &mut Tx| {
                        if let Some(id) = p.current.clone() {
                            answers::remove(&id);
                            p.show(None, tx);
                        }
                    })
                    .build(k),
            );
    }
    col().w_full().padding(12.0).gap(8.0).child(input).child(buttons)
}
