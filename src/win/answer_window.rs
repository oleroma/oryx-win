//! The answer page: a conversation with follow-up questions, Deep answers that read many
//! sources in the background, and the history of earlier answers to search, reopen and save
//! as Markdown.

use super::ai;
use super::answers;
use super::store::{self, Store};
use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Entity, Global, ScrollHandle, SharedString, Subscription, TitlebarOptions, Window,
    WindowBounds, WindowHandle, WindowKind, WindowOptions, div, px, size,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::text::TextView;
use gpui_component::{ActiveTheme, Disableable, Root, Sizable, h_flex, v_flex};
use oryx_win::answers::Turn;
use oryx_win::kiwix::{self, Passage};

struct OpenWindow(WindowHandle<Root>);

impl Global for OpenWindow {}

/// Opens the answer page on a conversation (the newest when None), or brings it to front.
pub fn open(conversation: Option<String>, cx: &mut App) {
    if let Some(OpenWindow(handle)) = cx.try_global::<OpenWindow>() {
        let handle = *handle;
        let shown = handle.update(cx, |root, window, cx| {
            if let Ok(view) = root.view().clone().downcast::<AnswerWindow>()
                && let Some(id) = conversation.clone()
            {
                view.update(cx, |view, cx| view.show(Some(id), window, cx));
            }
            window.activate_window();
        });
        if shown.is_ok() {
            return;
        }
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(980.0), px(700.0)), cx))),
        titlebar: Some(TitlebarOptions { title: Some("Oryx answers".into()), ..Default::default() }),
        focus: true,
        show: true,
        kind: WindowKind::Normal,
        app_id: Some("Oryx".into()),
        ..Default::default()
    };
    match cx.open_window(options, |window, cx| {
        store::apply_theme(Some(window), cx);
        let view = cx.new(|cx| AnswerWindow::new(conversation, window, cx));
        cx.new(|cx| Root::new(view, window, cx))
    }) {
        Ok(handle) => cx.set_global(OpenWindow(handle)),
        Err(err) => log::warn!("answers: couldn't open the window: {err:#}"),
    }
}

pub struct AnswerWindow {
    /// The conversation shown, by id; None is a new one.
    current: Option<String>,
    search: Entity<InputState>,
    input: Entity<InputState>,
    scroll: ScrollHandle,
    /// The answers version last drawn.
    seen: u64,
    _subscriptions: Vec<Subscription>,
}

impl AnswerWindow {
    fn new(conversation: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_appearance(window, |_, window, cx| store::apply_theme(Some(window), cx)).detach();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search answers"));
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Ask a question"));
        let subscriptions = vec![
            cx.subscribe_in(&search, window, |_, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.ask(false, window, cx);
                }
            }),
        ];
        // Answers come in on their own threads: drawn again while anything changes.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(120)).await;
                let Some(this) = this.upgrade() else { break };
                let now = answers::version();
                let changed = cx.update(|cx| this.read(cx).seen != now);
                if changed {
                    cx.update(|cx| {
                        this.update(cx, |view, cx| {
                            view.seen = now;
                            view.scroll.scroll_to_bottom();
                            cx.notify();
                        })
                    });
                }
            }
        })
        .detach();
        let current = conversation.or_else(|| answers::search("").first().map(|c| c.id.clone()));
        let mut view = AnswerWindow {
            current: None,
            search,
            input,
            scroll: ScrollHandle::new(),
            seen: answers::version(),
            _subscriptions: subscriptions,
        };
        view.show(current, window, cx);
        view
    }

    fn show(&mut self, conversation: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.current = conversation;
        let placeholder = if self.current.is_some() { "Ask a follow-up" } else { "Ask a question" };
        self.input.update(cx, |input, cx| input.set_placeholder(placeholder, window, cx));
        self.scroll.scroll_to_bottom();
        self.input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    /// Asks what's typed, as a follow-up in the conversation shown or as a new one.
    fn ask(&mut self, deep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.input.read(cx).value().trim().to_string();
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
        answers::ask(ai::Setup::from(&Store::get(cx).config), id.clone(), question, deep);
        self.input.update(cx, |input, cx| input.set_value("", window, cx));
        self.show(Some(id), window, cx);
    }

    fn save_markdown(&self, cx: &mut Context<Self>) {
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
        let picked = cx.prompt_for_new_path(&folder, Some(&format!("{name}.md")));
        let text = conversation.markdown();
        cx.spawn(async move |_, cx| {
            let Ok(Ok(Some(path))) = picked.await else { return };
            match std::fs::write(&path, text) {
                Ok(()) => cx.update(|cx| cx.reveal_path(&path)),
                Err(err) => log::warn!("answers: couldn't save {}: {err}", path.display()),
            }
        })
        .detach();
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let query = self.search.read(cx).value().to_string();
        let list = answers::search(&query);
        let current = self.current.clone();
        let rows = list.into_iter().map(|c| {
            let on = current.as_deref() == Some(c.id.as_str());
            let id = c.id.clone();
            let more = c.turns.len().saturating_sub(1);
            let detail = if more > 0 {
                format!("{} follow-up{}", more, if more == 1 { "" } else { "s" })
            } else {
                String::new()
            };
            div()
                .id(SharedString::from(format!("conv-{}", c.id)))
                .px_3()
                .py_2()
                .rounded(px(6.0))
                .cursor_pointer()
                .when(on, |row| row.bg(theme.accent).text_color(theme.accent_foreground))
                .when(!on, |row| row.hover(|s| s.bg(theme.secondary)))
                .child(div().text_sm().truncate().child(c.title()))
                .when(!detail.is_empty(), |row| {
                    row.child(div().text_xs().text_color(theme.muted_foreground).child(detail))
                })
                .on_click(cx.listener(move |this, _, window, cx| this.show(Some(id.clone()), window, cx)))
        });
        v_flex()
            .w(px(260.0))
            .flex_none()
            .h_full()
            .border_r_1()
            .border_color(theme.border)
            .p_2()
            .gap_2()
            .child(
                h_flex().gap_2().child(div().flex_1().child(Input::new(&self.search).small())).child(
                    Button::new("new-answer")
                        .label("New")
                        .small()
                        .outline()
                        .on_click(cx.listener(|this, _, window, cx| this.show(None, window, cx))),
                ),
            )
            .child(
                div().id("answer-list").flex_1().min_h_0().overflow_y_scroll().child(v_flex().gap_1().children(rows)),
            )
    }

    fn render_turn(&self, key: String, turn: &Turn, live: Option<&answers::Live>, cx: &App) -> gpui::AnyElement {
        let theme = cx.theme();
        let sources = turn.sources.as_slice();
        let mut text = kiwix::link_citations(&turn.answer, sources);
        if !sources.is_empty() && live.is_none() {
            text.push_str("\n\n---\n");
            for (n, passage) in sources.iter().enumerate() {
                let url = passage.url.replace(' ', "%20").replace(')', "%29");
                text.push_str(&format!("\n\\[{}\\] [{}]({url}) · {}  ", n + 1, passage.title, passage.book));
            }
        }
        let note = match (live, turn.deep, turn.unchecked) {
            (Some(l), _, _) if l.error.is_some() => l.error.clone().unwrap_or_default(),
            (Some(l), _, _) => l.waiting.clone().unwrap_or_default(),
            (None, true, _) => format!("Deep answer · {}", turn.model),
            (None, false, true) => format!("From the model's own knowledge, unchecked · {}", turn.model),
            (None, false, false) => format!("From your offline sources · {}", turn.model),
        };
        v_flex()
            .gap_2()
            .pb_4()
            .child(div().text_lg().font_weight(gpui::FontWeight::SEMIBOLD).child(turn.question.clone()))
            .when(!text.trim().is_empty(), |col| {
                col.child(
                    TextView::markdown(SharedString::from(key), text).selectable(true).stream_fade(live.is_some()),
                )
            })
            .child(div().text_xs().text_color(theme.muted_foreground).child(note))
            .into_any_element()
    }
}

/// A turn that's still being answered, shown like a finished one.
fn live_turn(live: &answers::Live) -> Turn {
    Turn {
        question: live.question.clone(),
        answer: live.text.clone(),
        sources: live.sources.clone().unwrap_or_default(),
        model: live.model.clone(),
        deep: live.deep,
        problem: None,
        unchecked: live.sources.as_ref().is_none_or(|s: &Vec<Passage>| s.is_empty()),
    }
}

impl Render for AnswerWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let conversation = self.current.as_deref().and_then(answers::get);
        let live = self.current.as_deref().map(answers::live).unwrap_or_default();
        let mut turns: Vec<gpui::AnyElement> = Vec::new();
        if let Some(c) = &conversation {
            for (i, turn) in c.turns.iter().enumerate() {
                turns.push(self.render_turn(format!("turn-{}-{i}", c.id), turn, None, cx));
            }
        }
        for (i, l) in live.iter().enumerate() {
            turns.push(self.render_turn(format!("live-{i}"), &live_turn(l), Some(l), cx));
        }
        let theme = cx.theme().clone();
        let empty = turns.is_empty();
        let running = !live.is_empty();
        let deep_note = match answers::deep_running() {
            0 => None,
            n => Some(format!("{n} Deep answer{} in the background", if n == 1 { "" } else { "s" })),
        };
        let has = conversation.is_some();
        let body =
            div()
                .id("answer-thread")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .px_6()
                .py_4()
                .when(empty, |d| {
                    d.child(div().text_color(theme.muted_foreground).child(
                        "Ask a question below. Answers search your offline sources first and cite them like [1].",
                    ))
                })
                .child(v_flex().gap_2().children(turns));
        let bar = v_flex().border_t_1().border_color(theme.border).p_3().gap_2().child(Input::new(&self.input)).child(
            h_flex()
                .gap_2()
                .child(
                    Button::new("ask")
                        .label("Ask")
                        .small()
                        .primary()
                        .on_click(cx.listener(|this, _, window, cx| this.ask(false, window, cx))),
                )
                .child(
                    Button::new("deep")
                        .label("Deep answer")
                        .small()
                        .outline()
                        .tooltip("Reads many sources in the background; Oryx tells you when it's ready")
                        .on_click(cx.listener(|this, _, window, cx| this.ask(true, window, cx))),
                )
                .when(running, |row| {
                    let id = self.current.clone().unwrap_or_default();
                    row.child(
                        Button::new("stop").label("Stop").small().ghost().on_click(move |_, _, _| answers::stop(&id)),
                    )
                })
                .child(div().flex_1())
                .children(deep_note.map(|note| div().text_xs().text_color(theme.muted_foreground).child(note)))
                .child(
                    Button::new("save-md")
                        .label("Save as Markdown")
                        .small()
                        .ghost()
                        .disabled(!has)
                        .on_click(cx.listener(|this, _, _, cx| this.save_markdown(cx))),
                )
                .child(
                    Button::new("forget")
                        .label("Delete")
                        .small()
                        .ghost()
                        .disabled(!has)
                        .tooltip("Removes this conversation from the history")
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(id) = this.current.clone() {
                                answers::remove(&id);
                                this.show(None, window, cx);
                            }
                        })),
                ),
        );
        h_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(self.render_sidebar(cx))
            .child(v_flex().flex_1().h_full().min_w_0().child(body).child(bar))
    }
}
