//! Answers: the cards, Ask's reply, running items, and the page popup.

use super::*;

impl Launcher {
    /// The answer card's height now; nothing until it has something to show.
    pub(super) fn card_height(&self) -> f32 {
        let Some(card) = &self.card else { return 0.0 };
        let sources = if card.passages.is_empty() { 0.0 } else { CARD_SOURCES_HEIGHT };
        let answer = if card.phase == CardPhase::Waiting || !card.text.is_empty() {
            text_height(&card.text).max(CARD_ANSWER_HEIGHT)
        } else {
            0.0
        };
        if sources + answer == 0.0 { 0.0 } else { sources + answer + STATUS_HEIGHT + LIST_PADDING }
    }

    /// Starts the answer card for what's typed once typing pauses, or takes it away when the
    /// text isn't a question, a chip or calculation has it, or it's turned off.
    pub(super) fn update_card(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        let config = &Store::get(cx).config;
        let mode = config.ai_as_you_type();
        // After "Stop AI server", the card doesn't start it again; an asked question does.
        let wanted = mode != AsYouType::Off
            && !(ai::stopped() && mode.answers())
            && self.chip.is_none()
            && self.reply.is_none()
            && self.answer.is_none()
            && self.hint.is_none()
            && oryx_win::answers::worth_answering(query, config.ai_min_words())
            && !(config.ai_only_without_matches() && self.rows.iter().any(|row| matches!(row, Row::Entry(_))));
        if !wanted {
            if self.card.take().is_some() {
                log::info!("card: gone (a chip, a calculation, a program match, or too short)");
            }
            return;
        }
        if self.card.as_ref().is_some_and(|card| card.query == query) || self.card_dismissed.as_deref() == Some(query) {
            return;
        }
        self.card_dismissed = None;
        let mut setup = ai::Setup::quick(config);
        if mode == AsYouType::Sources {
            setup.sources = config.sources();
        }
        if kiwix::usable(&setup.sources).is_empty() && mode == AsYouType::Sources {
            self.card = None;
            return;
        }
        // The old card stays up until the new one has something, so the window doesn't jump.
        let (passages, text) = self
            .card
            .take()
            .map(|mut old| (std::mem::take(&mut old.passages), std::mem::take(&mut old.text)))
            .unwrap_or_default();
        let stop = Arc::new(AtomicBool::new(false));
        let (thread_stop, asked) = (stop.clone(), query.to_string());
        let answer = mode.answers();
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(CARD_DELAY).await;
            if thread_stop.load(Ordering::SeqCst) {
                return;
            }
            let (events_tx, mut events) = futures::channel::mpsc::unbounded();
            _ = events_tx.unbounded_send(CardEvent::Started);
            std::thread::spawn(move || {
                if answer {
                    let request = ai::Request {
                        question: asked,
                        extra: "Answer in two or three sentences.".into(),
                        earlier: Vec::new(),
                        reading: kiwix::CARD_READ,
                        quick: true,
                    };
                    log::info!("card: asking the model ({} characters)", request.question.chars().count());
                    ai::ask_with(&setup, &request, thread_stop, |event| match event {
                        ai::Event::Sources(passages) => _ = events_tx.unbounded_send(CardEvent::Passages(passages)),
                        ai::Event::Model(id) => _ = events_tx.unbounded_send(CardEvent::Model(id)),
                        ai::Event::Piece(oryx_win::ai::Piece::Text(text)) => {
                            _ = events_tx.unbounded_send(CardEvent::Text(text))
                        }
                        ai::Event::Piece(oryx_win::ai::Piece::Error(err)) => log::warn!("card: {err}"),
                        _ => {}
                    });
                } else {
                    match kiwix::find(&asked, &setup.sources, kiwix::CARD_READ, crate::win::meaning::for_sources(&setup)) {
                        Ok(passages) => _ = events_tx.unbounded_send(CardEvent::Passages(passages)),
                        Err(err) => log::warn!("kiwix: card: {err}"),
                    }
                }
                _ = events_tx.unbounded_send(CardEvent::Done);
            });
            while let Some(event) = events.next().await {
                if this.update_in(cx, |this, window, cx| this.card_event(event, window, cx)).is_err() {
                    break;
                }
            }
        });
        // In "answer" mode the answer's room stays while a new one comes, so the window doesn't jump.
        self.card = Some(Card {
            query: query.to_string(),
            passages,
            text,
            stale: true,
            // From the pause in typing on, so the glow shows every time.
            phase: CardPhase::Waiting,
            model: String::new(),
            stop,
            _task: task,
        });
    }

    pub(super) fn card_event(&mut self, event: CardEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.card.as_mut() else { return };
        match event {
            CardEvent::Started => card.phase = CardPhase::Waiting,
            CardEvent::Model(id) => card.model = id,
            CardEvent::Passages(passages) => {
                card.passages = passages;
                card.text.clear();
                card.stale = false;
            }
            CardEvent::Text(text) => {
                card.phase = CardPhase::Writing;
                if card.stale {
                    card.text.clear();
                    card.passages.clear();
                    card.stale = false;
                }
                card.text.push_str(&text);
            }
            CardEvent::Done => {
                card.phase = CardPhase::Done(std::time::Instant::now());
                redraw_after(GLOW_END, cx);
                if card.stale {
                    // Nothing for the new question: the old one's card goes.
                    card.text.clear();
                    card.passages.clear();
                }
            }
        }
        self.fit(window);
        cx.notify();
    }

    /// Ctrl+Return: the answer page. A finished answer opens in it; otherwise the typed text is
    /// asked there, as a new conversation.
    pub(super) fn open_answers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query(cx);
        if let Some(reply) = &self.reply
            && reply.question == query
            && reply.done
            && reply.error.is_none()
        {
            let id = reply.conversation.clone();
            self.hide(window, cx);
            answer_window::open(Some(id), cx);
            return;
        }
        let question = query.trim().to_string();
        if question.is_empty() {
            self.hide(window, cx);
            answer_window::open(None, cx);
            return;
        }
        // A finished quick answer to this question goes on the answer page as it is, so its
        // follow-ups build on it instead of asking again.
        if let Some(card) = &self.card
            && self.chip.is_none()
            && card.query == question
            && matches!(card.phase, CardPhase::Done(_))
            && !card.stale
            && !card.text.trim().is_empty()
        {
            let id = answers::new_id();
            answers::keep(
                &id,
                oryx_win::answers::Turn {
                    question: question.clone(),
                    answer: card.text.clone(),
                    unchecked: card.passages.is_empty(),
                    sources: card.passages.clone(),
                    model: ai::short_name(&card.model),
                    deep: false,
                },
            );
            self.hide(window, cx);
            answer_window::open(Some(id), cx);
            return;
        }
        let setup = ai::Setup::for_item(&Store::get(cx).config, self.chip_item());
        let id = answers::new_id();
        answers::ask(setup, id.clone(), question, false);
        self.hide(window, cx);
        answer_window::open(Some(id), cx);
    }

    pub(super) fn render_card(&self, card: &Card, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = cx.theme().clone();
        let rows =
            card.passages.iter().enumerate().map(|(n, passage)| {
                let (url, local) = (passage.url.clone(), passage.local.clone());
                let web = url.clone();
                let snippet: String = passage.text.split_whitespace().collect::<Vec<_>>().join(" ");
                div()
                    .id(("card-source", n))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .px_2()
                    .py_1()
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.secondary))
                    .child(div().flex().gap_2().text_sm().child(div().truncate().child(passage.title.clone())).child(
                        div().flex_none().text_xs().text_color(theme.muted_foreground).child(passage.book.clone()),
                    ))
                    .child(div().text_xs().text_color(theme.muted_foreground).truncate().child(snippet))
                    // Click shows the article from the offline book in the popup, with its pictures;
                    // right click opens it in the browser.
                    .on_click(cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                        if event.is_right_click() {
                            return;
                        }
                        if local.is_empty() {
                            handoff::run(Job::Open(url.clone()), this.hwnd());
                            this.hide(window, cx);
                        } else {
                            this.show_page(local.clone(), None, true, window, cx);
                        }
                    }))
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(move |this, _, window, cx| {
                            handoff::run(Job::Open(web.clone()), this.hwnd());
                            this.hide(window, cx);
                        }),
                    )
            });
        let answer = (card.phase == CardPhase::Waiting || !card.text.is_empty()).then(|| {
            let passages = card.passages.as_slice();
            let body = if card.text.is_empty() {
                div().text_sm().text_color(theme.muted_foreground).child(self.dots()).into_any_element()
            } else {
                let text = oryx_win::kiwix::link_citations(&card.text, passages);
                TextView::markdown("card-text", text).selectable(true).into_any_element()
            };
            div()
                .id("card-answer")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px_2()
                .py_1()
                .border_t_1()
                .border_color(theme.border)
                .text_sm()
                .child(body)
        });
        div()
            .id("card")
            .size_full()
            .flex()
            .flex_col()
            .px(px(LIST_PADDING))
            .pt(px(LIST_PADDING))
            .when(!card.passages.is_empty(), |this| {
                this.child(
                    div().id("card-sources").h(px(CARD_SOURCES_HEIGHT)).flex_none().overflow_y_scroll().children(rows),
                )
            })
            .children(answer)
            .child(
                div()
                    .h(px(STATUS_HEIGHT))
                    .flex_none()
                    .flex()
                    .items_center()
                    .px_2()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .truncate()
                    .child(if card.passages.is_empty() {
                        "From the model's own knowledge, unchecked  ·  Ctrl+Return opens the answer page"
                    } else {
                        "From your offline sources  ·  Ctrl+Return opens the answer page"
                    }),
            )
            .into_any_element()
    }

    /// Return: the first rule that applies, and exactly one thing.
    pub(super) fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query(cx);
        if let Some(reply) = &self.reply
            && reply.question == query
        {
            if reply.done && reply.error.is_none() && !reply.text.trim().is_empty() {
                handoff::run(Job::Copy(reply.text.trim().to_string()), self.hwnd());
                self.hide(window, cx);
            }
            return;
        }
        if let Some(item) = self.chip_item().cloned() {
            if !self.apps.ready_to_submit() {
                return;
            }
            return self.run_item(item, query, window, cx);
        }
        if let Some(command) = shellcmd::bang(&query) {
            if !command.is_empty() {
                command::run(command.to_string(), Store::get(cx).config.shell());
                self.hide(window, cx);
            }
            return;
        }
        if query.is_empty() {
            return;
        }
        let rates = rates_for(&Store::get(cx).config);
        if let Some(answer) = calc::answer(&query).or_else(|| units::convert(&query, rates.as_deref()).map(|c| c.value))
        {
            handoff::run(Job::Copy(answer), self.hwnd());
            return self.hide(window, cx);
        }
        // Never treat an app name as a sentence because the list was still loading.
        if !self.apps.ready_to_submit() {
            return;
        }
        match self.highlighted(cx) {
            Some(row) => self.open_row(row, window, cx),
            None => self.send_to_primary(query, window, cx),
        }
    }

    /// Return rule 7: the text goes to the first App, Link or Saved text item on the deck.
    pub(super) fn send_to_primary(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        match self.deck.primary() {
            Some(primary) => {
                let item = self.deck.items[primary].clone();
                self.run_item(item, text, window, cx);
            }
            None => self.show_status("Add an app to the deck in settings first", window, cx),
        }
    }

    /// Runs a deck item with the text, then hides. Problems that the user can fix right here
    /// show in the status line and keep the window up.
    pub(super) fn run_item(&mut self, item: DeckItem, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let amazon = handoff::amazon_domain(Store::get(cx).config.amazon());
        let typed = text.chars().count();
        let job = match item.kind() {
            Some(ItemKind::App) => {
                let Some(app) = self.catalog.by_id(&item.app).cloned() else {
                    let message = if item.app.is_empty() {
                        format!("Pick an app for {} in settings", item.label)
                    } else {
                        format!("{} isn't installed", item.label)
                    };
                    return self.show_status(message, window, cx);
                };
                Store::record_launch(cx, &app.id);
                if text.is_empty() {
                    Job::Open(app.open.clone())
                } else {
                    let handoffs = deck::app_handoffs(&item, &app.name, &amazon, &text);
                    Job::App { target: Target::of(&app), text, handoffs }
                }
            }
            Some(ItemKind::Link) => match deck::link_target(&item.template.replace("{amazon}", &amazon), &text) {
                // Shown in the answer popup first; Return on the page shown opens it in the browser.
                Some(url)
                    if item.opens_in_popup(Store::get(cx).config.page_popup())
                        && self.page.as_ref().is_none_or(|(shown, _)| *shown != url) =>
                {
                    log::info!("deck: {} in the page view with {typed} characters", item.label);
                    return self.show_page(url, Some(text), false, window, cx);
                }
                Some(url) => Job::Open(url),
                None => return self.show_status(format!("Type something for {}", item.label), window, cx),
            },
            Some(ItemKind::Copy) => {
                let value = deck::fill(&item.template, &text);
                if value.is_empty() {
                    return self.show_status("Type something to copy", window, cx);
                }
                Job::Copy(value)
            }
            Some(ItemKind::Text) => {
                let value = deck::stored_text(&item, &text);
                match item.then {
                    Then::Open => match deck::link_target("", &value) {
                        Some(url) if !(item.template.contains("{q}") && text.is_empty()) => Job::Open(url),
                        _ => return self.show_status(format!("Type something for {}", item.label), window, cx),
                    },
                    Then::Share if value.trim().is_empty() => {
                        return self.show_status("Type something to share", window, cx);
                    }
                    Then::Share => Job::Share(value),
                    Then::Copy if value.is_empty() => return self.show_status("Type something to copy", window, cx),
                    Then::Copy => Job::Copy(value),
                }
            }
            Some(ItemKind::Settings) => {
                let page = item.template.trim();
                Job::Open(if page.is_empty() { "ms-settings:".into() } else { page.to_string() })
            }
            Some(ItemKind::Screenshot) => Job::Open("ms-screenclip:".into()),
            Some(ItemKind::Ask) => {
                if text.trim().is_empty() {
                    return self.show_status("Type a question", window, cx);
                }
                log::info!("deck: {} ({}) with {typed} characters", item.label, item.kind);
                return self.ask(item, text, window, cx);
            }
            Some(ItemKind::Terminal) => {
                let picked = Shell::parse(&item.app).or_else(|| Store::get(cx).config.shell());
                Job::Terminal {
                    command: shellcmd::terminal_command(&item.template, &text),
                    shell: command::shell_for(picked),
                }
            }
            Some(ItemKind::Share) => {
                let value = deck::fill(&item.template, &text);
                if value.trim().is_empty() {
                    return self.show_status("Type something to share", window, cx);
                }
                Job::Share(value)
            }
            Some(ItemKind::Timer) => {
                let raw = if text.trim().is_empty() { item.template.clone() } else { text.clone() };
                let Some((seconds, words)) = duration::parse_duration(&raw, 60) else {
                    return self.show_status("Say how long, like 10m or 1h30m", window, cx);
                };
                if !(1..=24 * 3600).contains(&seconds) {
                    return self.show_status("A timer can run from 1 second to 24 hours", window, cx);
                }
                let label = if words.is_empty() { item.label.clone() } else { words };
                timers::start(seconds, label);
                log::info!("deck: {} ({}) with {typed} characters", item.label, item.kind);
                return self.hide(window, cx);
            }
            None => {
                return self.show_status(format!("{} has an unknown type \"{}\"", item.label, item.kind), window, cx);
            }
        };
        log::info!("deck: {} ({}) with {typed} characters", item.label, item.kind);
        handoff::run(job, self.hwnd());
        self.hide(window, cx);
    }

    /// An Ask item: the answer streams in under the deck, and the item stays as the chip, so
    /// changing the text and pressing Return asks again.
    pub(super) fn ask(&mut self, item: DeckItem, question: String, window: &mut Window, cx: &mut Context<Self>) {
        let config = &Store::get(cx).config;
        let mut setup = ai::Setup::for_item(config, Some(&item));
        // In the popup, an item without a model of its own asks the popup's.
        if item.model().is_none()
            && let Some(model) = config.ai_quick_model()
        {
            setup.model = Some(model);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (events_tx, mut events) = futures::channel::mpsc::unbounded();
        let mut extra = item.template.clone();
        // The answer takes the popup's place; it keeps its height until the answer comes.
        if self.page.is_some() {
            self.answer_hold = self.answer_hold.max(self.answer_height() - HANDLE_HEIGHT);
            self.close_page();
        }
        let next_model = ai::ask_model(&item, config).map(|id| ai::short_name(&id));
        if config.ai_pass_answer()
            && let Some((model, text)) = self.answer_so_far(&question)
            && next_model.as_deref() != Some(model.as_str())
        {
            log::info!("ask: passing on {model}'s answer");
            let passed = oryx_win::answers::passed_answer(&model, &text);
            extra = if extra.trim().is_empty() { passed } else { format!("{}\n\n{passed}", extra.trim()) };
        }
        let (thread_stop, asked) = (stop.clone(), question.clone());
        std::thread::spawn(move || {
            ai::ask(&setup, &asked, &extra, thread_stop, |event| _ = events_tx.unbounded_send(event));
        });
        let task = cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.next().await {
                if this.update_in(cx, |this, _, cx| this.reply_event(event, cx)).is_err() {
                    break;
                }
            }
        });
        if self.chip.as_ref() != Some(&item.id) {
            self.chip = Some(item.id.clone());
            self.scroll_to_chip();
            let placeholder = format!("Text for {}", ai::chip_label(&item, &Store::get(cx).config));
            self.input.update(cx, |input, cx| input.set_placeholder(placeholder, window, cx));
        }
        self.card = None;
        self.reply = Some(Reply {
            question,
            conversation: answers::new_id(),
            model: None,
            text: String::new(),
            waiting: Some("Asking…".into()),
            error: None,
            done: false,
            done_at: None,
            sources: None,
            stop,
            scroll: ScrollHandle::new(),
            _task: task,
        });
        self.rows.clear();
        self.answer = None;
        self.status = None;
        self.fit(window);
        cx.notify();
    }

    /// The answer already given to this question, by an Ask item or as it was typed, with the
    /// model that gave it: what the next model asked gets to build on.
    pub(super) fn answer_so_far(&self, question: &str) -> Option<(String, String)> {
        if let Some(reply) = &self.reply
            && reply.question.trim() == question.trim()
            && reply.error.is_none()
            && !reply.text.trim().is_empty()
        {
            return Some((reply.model.clone().unwrap_or_default(), reply.text.clone()));
        }
        let card = self.card.as_ref()?;
        (card.query.trim() == question.trim() && !card.stale && !card.text.trim().is_empty())
            .then(|| (ai::short_name(&card.model), card.text.clone()))
    }

    pub(super) fn reply_event(&mut self, event: ai::Event, cx: &mut Context<Self>) {
        let Some(reply) = self.reply.as_mut() else { return };
        match event {
            ai::Event::Waiting(text) => reply.waiting = Some(text),
            ai::Event::Model(id) => reply.model = Some(ai::short_name(&id)),
            ai::Event::Sources(passages) => reply.sources = Some(passages),
            ai::Event::Piece(ai_piece) => match ai_piece {
                oryx_win::ai::Piece::Text(text) => {
                    self.answer_hold = 0.0;
                    reply.waiting = None;
                    reply.text.push_str(&text);
                    reply.scroll.scroll_to_bottom();
                }
                oryx_win::ai::Piece::Thinking(_) => {
                    if reply.text.is_empty() {
                        reply.waiting = Some("Thinking…".into());
                    }
                }
                oryx_win::ai::Piece::Error(error) => {
                    self.answer_hold = 0.0;
                    reply.waiting = None;
                    reply.error = Some(error);
                    reply.done = true;
                    reply.done_at = Some(std::time::Instant::now());
                }
                oryx_win::ai::Piece::Done => {
                    reply.waiting = None;
                    reply.done = true;
                    reply.done_at = Some(std::time::Instant::now());
                    redraw_after(GLOW_END, cx);
                    if !reply.text.trim().is_empty() {
                        // Kept, so the answer page can show it and take follow-ups.
                        let sources = reply.sources.clone().unwrap_or_default();
                        answers::keep(
                            &reply.conversation,
                            oryx_win::answers::Turn {
                                question: reply.question.clone(),
                                answer: reply.text.clone(),
                                unchecked: sources.is_empty(),
                                sources,
                                model: reply.model.clone().unwrap_or_default(),
                                deep: false,
                            },
                        );
                    }
                }
            },
        }
        cx.notify();
    }

    pub(super) fn render_reply(&self, reply: &Reply, cx: &App) -> gpui::AnyElement {
        let theme = cx.theme();
        let body = if let Some(error) = &reply.error {
            div().text_color(theme.danger).child(error.clone()).into_any_element()
        } else if reply.text.is_empty() {
            div()
                .text_color(theme.muted_foreground)
                .child(reply.waiting.clone().unwrap_or_else(|| self.dots().into()))
                .into_any_element()
        } else {
            let passages = reply.sources.as_deref().unwrap_or_default();
            let mut text = oryx_win::kiwix::link_citations(&reply.text, passages);
            if reply.done && !passages.is_empty() {
                // The sources the answer cites, or all of them when it cites none; each opens its article.
                let cited = oryx_win::kiwix::citations(&reply.text);
                let shown: Vec<usize> = if cited.iter().any(|&n| n <= passages.len()) {
                    cited.into_iter().filter(|&n| n >= 1 && n <= passages.len()).collect()
                } else {
                    (1..=passages.len()).collect()
                };
                text.push_str("\n\n---\n");
                for n in shown {
                    let passage = &passages[n - 1];
                    let url = passage.url.replace(' ', "%20").replace(')', "%29");
                    text.push_str(&format!("\n\\[{n}\\] [{}]({url}) · {}  ", passage.title, passage.book));
                }
            }
            // A source link shows the article from the offline book in the popup; Ctrl+click
            // opens it in the browser.
            let locals: Vec<(String, String)> = passages
                .iter()
                .filter(|p| !p.local.is_empty())
                .map(|p| (p.url.replace(' ', "%20").replace(')', "%29"), p.local.clone()))
                .collect();
            let asks = self.page_requests.clone();
            TextView::markdown("reply-text", text)
                .selectable(true)
                .stream_fade(true)
                .on_link_click(move |link, event, _, cx| {
                    let local = locals.iter().find(|(url, _)| url.as_str() == link.as_ref()).map(|(_, l)| l.clone());
                    match local {
                        Some(local) if !event.modifiers().control => _ = asks.unbounded_send(local),
                        _ => cx.open_url(link),
                    }
                })
                .into_any_element()
        };
        let mut footer = Vec::new();
        if let Some(model) = &reply.model {
            footer.push(model.clone());
        }
        footer.push(match reply.sources.as_deref() {
            Some([]) => "Not in your sources: from the model's own knowledge, unchecked".to_string(),
            Some(_) => "From your offline sources".to_string(),
            None => "From the model's own knowledge, unchecked".to_string(),
        });
        if reply.done && reply.error.is_none() {
            footer.push("Return copies".into());
            footer.push("Ctrl+Return opens the answer page".into());
        }
        footer.push("Esc closes".into());
        div()
            .id("reply")
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("reply-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&reply.scroll)
                    .px_4()
                    .py_3()
                    .child(body),
            )
            .child(
                div()
                    .h(px(STATUS_HEIGHT))
                    .flex_none()
                    .flex()
                    .items_center()
                    .px_4()
                    .border_t_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .truncate()
                    .child(footer.join("  ·  ")),
            )
            .into_any_element()
    }

    /// Shows `url` in the answer popup's page view, for the text `typed` (what's typed now when
    /// None). `local` pages are articles from the offline sources.
    pub(super) fn show_page(
        &mut self,
        url: String,
        typed: Option<String>,
        local: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let typed = typed.unwrap_or_else(|| self.query(cx));
        // The page view stays up and loads the new page, so the popup doesn't close and open
        // again. An offline article's answer stays under it and shows again once it closes;
        // another item's answer goes.
        self.page_task = None;
        self.answer_hold = 0.0;
        if !local {
            self.reply = None;
        }
        self.rows.clear();
        self.answer = None;
        self.status = None;
        // The page goes where the answer panel will be, once the window has grown for it.
        self.page = Some((url.clone(), typed));
        // It's put in place once the panel is laid out (see the canvas in render).
        let unplaced = crate::win::page::Bounds {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
            radii: [0.0; 4],
            smoothing: 0.0,
            shape_top: 0.0,
            shape_height: 0.0,
            holes: [[0.0; 7]; 2],
        };
        let rgba = gpui::Rgba::from(cx.theme().background);
        let to = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let background = (to(rgba.r), to(rgba.g), to(rgba.b), 255);
        // Round the page's corners, it fades to the panel's border, drawn over the fill.
        let border = gpui::Rgba::from(cx.theme().border);
        let over = |b: f32, f: f32| b * border.a + f * (1.0 - border.a);
        crate::win::page::set_edge_colour((
            to(over(border.r, rgba.r)),
            to(over(border.g, rgba.g)),
            to(over(border.b, rgba.b)),
            255,
        ));
        let send = self.listen_to_page(window, cx);
        crate::win::page::show(self.hwnd, &url, local, unplaced, background, send);
        self.fit(window);
        cx.notify();
    }

    /// Hears what the page shown asks of the launcher, until another page is shown.
    pub(super) fn listen_to_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl Fn(crate::win::page::PageEvent) + 'static {
        let (events_tx, mut events) = futures::channel::mpsc::unbounded();
        self.page_task = Some(cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.next().await {
                let done = this.update_in(cx, |this, window, cx| match event {
                    crate::win::page::PageEvent::Open(url) | crate::win::page::PageEvent::Failed(url) => {
                        handoff::run(Job::Open(url), this.hwnd());
                        this.hide(window, cx);
                    }
                    crate::win::page::PageEvent::OpenBehind(url) => {
                        log::info!("page: a link opened in a browser tab behind");
                        crate::win::launch::open_behind(&url);
                    }
                    crate::win::page::PageEvent::Close => {
                        this.close_page();
                        this.input.update(cx, |input, cx| input.focus(window, cx));
                        this.fit(window);
                        cx.notify();
                    }
                });
                if done.is_err() {
                    break;
                }
            }
        }));
        move |event| {
            _ = events_tx.unbounded_send(event);
        }
    }

    pub(super) fn close_page(&mut self) {
        if self.page.take().is_some() {
            crate::win::page::close();
        }
        self.page_task = None;
    }
}

/// The answer, in its own panel under the main one. While it's on its way and being written,
/// the glow shines inside this panel instead of the main one.
/// About how tall `text` shows in the answer, in DIPs: lines wrapped at the panel's width.
pub(super) fn text_height(text: &str) -> f32 {
    const PER_LINE: usize = 84;
    const LINE: f32 = 21.0;
    let lines: f32 = text
        .lines()
        .map(|line| {
            let chars = line.trim().chars().count();
            if chars == 0 { 0.5 } else { chars.div_ceil(PER_LINE) as f32 }
        })
        .sum();
    lines * LINE + 16.0
}

impl Launcher {
    /// The popup under the panel: `content` in the frame's shape, with the edges' shade and
    /// `handle` under it. The glow shines in from the frame's edge, so its own light stays off.
    pub(super) fn answer_panel(
        &self,
        content: gpui::AnyElement,
        glow: GlowFrame,
        geo: &FrameGeometry,
        handle: gpui::AnyElement,
        cx: &App,
    ) -> gpui::AnyElement {
        // The launcher draws over the page view's window, so its panel stays see-through.
        let background = if self.page.is_some() { gpui::transparent_black() } else { cx.theme().background };
        let cut = self.outline.popup_cut();
        let part = crate::win::shape::part(geo.shape_radii, geo.smoothing, background, cx.theme().border, cut);
        div()
            .mt(px(reveal::popup_gap()))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("answer-panel")
                            .flex_1()
                            .min_h_0()
                            .relative()
                            .overflow_hidden()
                            // No border along its top, where it joins the panel as one shape.
                            .p(px(1.0))
                            .pt_0()
                            .child(part)
                            .child(content),
                    )
                    .child(self.edge_shade(geo, cut, cx))
                    .child(glow.off().light(geo.answer_radii))
                    .child(measure(self.laid_out.clone(), 4)),
            )
            .child(handle)
            .into_any_element()
    }
}

/// The exchange rates when currency conversion is on and they have been fetched.
pub(super) fn rates_for(config: &oryx_win::config::Config) -> Option<Arc<oryx_win::rates::Rates>> {
    if config.currency_conversion() { rates::current() } else { None }
}
