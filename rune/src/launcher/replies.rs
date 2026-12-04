//! Answers: the cards, Ask's reply, running items, and the page popup.

use super::*;

impl State {
    // ---- the card as you type -------------------------------------------------------------------

    pub(super) fn update_card(&mut self, query: &str) {
        let config = &self.store.config;
        let mode = config.ai_as_you_type().to_string();
        let wanted = mode != "off"
            && !(ai::stopped() && matches!(mode.as_str(), "answer" | "cited"))
            && self.chip.is_none()
            && self.reply.is_none()
            && self.answer.is_none()
            && self.hint.is_none()
            && oryx_win::answers::worth_answering(query, config.ai_min_words())
            && !(config.ai_only_without_matches() && self.rows.iter().any(|row| matches!(row, Row::Entry(_))));
        self.waits.retain(|(_, w)| !matches!(w, Wait::Card(_)));
        if !wanted {
            self.card = None;
            return;
        }
        if self.card.as_ref().is_some_and(|card| card.query == query) || self.card_dismissed.as_deref() == Some(query) {
            return;
        }
        self.card_dismissed = None;
        // The old card stays until the new one has something, so the window doesn't jump.
        if let Some(card) = &mut self.card {
            card.stale = true;
            card.busy = true;
            card.query = query.to_string();
            card.run = u64::MAX;
        }
        self.wait(CARD_DELAY, Wait::Card(query.to_string()));
    }

    pub(super) fn start_card(&mut self, query: String) {
        let Some(me) = self.me.clone() else { return };
        let config = &self.store.config;
        let mode = config.ai_as_you_type().to_string();
        let mut setup = ai::Setup::quick(config);
        if mode == "sources" {
            setup.sources = config.sources();
            if kiwix::usable(&setup.sources).is_empty() {
                self.card = None;
                return;
            }
        }
        let (passages, text) = self
            .card
            .take()
            .map(|mut old| (std::mem::take(&mut old.passages), std::mem::take(&mut old.text)))
            .unwrap_or_default();
        let answer = mode == "answer" || mode == "cited";
        self.runs += 1;
        let run = self.runs;
        let stop = Arc::new(AtomicBool::new(false));
        let (thread_stop, asked) = (stop.clone(), query.clone());
        let send = move |event: CardEvent| me.update(move |s, _| s.card_event(run, event));
        send(CardEvent::Started);
        std::thread::spawn(move || {
            if answer {
                let request = ai::Request {
                    question: asked,
                    extra: "Answer in two or three sentences.".into(),
                    earlier: Vec::new(),
                    reading: kiwix::CARD_READ,
                    quick: true,
                };
                ai::ask_with(&setup, &request, thread_stop, |event| match event {
                    ai::Event::Sources(passages) => send(CardEvent::Passages(passages)),
                    ai::Event::Model(id) => send(CardEvent::Model(id)),
                    ai::Event::Piece(oryx_win::ai::Piece::Text(text)) => send(CardEvent::Text(text)),
                    ai::Event::Piece(oryx_win::ai::Piece::Error(err)) => log::warn!("card: {err}"),
                    _ => {}
                });
            } else {
                match kiwix::find(&asked, &setup.sources, kiwix::CARD_READ, meaning::for_sources(&setup)) {
                    Ok(passages) => send(CardEvent::Passages(passages)),
                    Err(err) => log::warn!("kiwix: card: {err}"),
                }
            }
            send(CardEvent::Done);
        });
        let answering = answer && (!passages.is_empty() || !text.is_empty());
        self.card = Some(Card {
            query,
            passages,
            text,
            stale: true,
            busy: true,
            done_at: None,
            answering,
            model: String::new(),
            run,
            stop,
        });
    }

    pub(super) fn card_event(&mut self, run: u64, event: CardEvent) {
        let mode = self.store.config.ai_as_you_type().to_string();
        let Some(card) = self.card.as_mut().filter(|card| card.run == run) else { return };
        match event {
            CardEvent::Started => card.busy = true,
            CardEvent::Model(id) => card.model = id,
            CardEvent::Passages(passages) => {
                card.passages = passages;
                card.text.clear();
                card.stale = false;
                card.answering = mode == "answer" || mode == "cited";
            }
            CardEvent::Text(text) => {
                card.busy = false;
                if card.stale {
                    card.text.clear();
                    card.passages.clear();
                    card.stale = false;
                }
                card.text.push_str(&text);
            }
            CardEvent::Done => {
                card.busy = false;
                card.done_at = Some(Instant::now());
                card.answering = false;
                if card.stale {
                    card.text.clear();
                    card.passages.clear();
                }
            }
        }
    }

    /// Whether the card has anything to show yet.
    pub fn card_shows(&self) -> bool {
        self.reply.is_none()
            && self
                .card
                .as_ref()
                .is_some_and(|card| !card.passages.is_empty() || card.busy || !card.text.is_empty() || card.answering)
    }

    /// Return: the first rule that applies, and exactly one thing.
    pub fn submit(&mut self, tx: &mut Tx) {
        let query = self.text();
        if let Some(reply) = &self.reply
            && reply.question == query
        {
            if reply.done && reply.error.is_none() && !reply.text.trim().is_empty() {
                let text = reply.text.trim().to_string();
                self.handoff(Job::Copy(text), tx);
            }
            return;
        }
        if let Some(item) = self.chip_item().cloned() {
            if !self.loaded {
                self.submit_when_loaded = true;
                return;
            }
            return self.run_item(item, query, tx);
        }
        if let Some(cmd) = shellcmd::bang(&query) {
            if !cmd.is_empty() {
                command::run(cmd.to_string(), self.store.config.shell());
                self.hide(tx);
            }
            return;
        }
        if query.is_empty() {
            return;
        }
        let rates = rates_for(&self.store.config);
        if let Some(answer) = calc::answer(&query).or_else(|| units::convert(&query, rates.as_deref()).map(|c| c.value))
        {
            return self.handoff(Job::Copy(answer), tx);
        }
        if !self.loaded {
            self.submit_when_loaded = true;
            return;
        }
        match self.highlighted() {
            Some(row) => self.open_row(row, tx),
            None => self.send_to_primary(query, tx),
        }
    }

    pub(super) fn handoff(&mut self, job: Job, tx: &mut Tx) {
        // The share dialog belongs in front, so it opens once the launcher is gone.
        match job {
            Job::Share(text) => {
                self.hide(tx);
                crate::notes::share(text);
            }
            job => {
                handoff::run(job, self.hwnd());
                self.hide(tx);
            }
        }
    }

    pub(super) fn send_to_primary(&mut self, text: String, tx: &mut Tx) {
        match self.deck.primary() {
            Some(primary) => {
                let item = self.deck.items[primary].clone();
                self.run_item(item, text, tx);
            }
            None => self.status("Add an app to the deck in settings first"),
        }
    }

    pub fn status(&mut self, text: impl Into<String>) {
        self.status = Some((text.into(), Instant::now()));
    }

    /// Runs a deck item with the text, then hides. What the user can fix here shows in the
    /// status line and keeps the launcher up.
    pub fn run_item(&mut self, item: DeckItem, text: String, tx: &mut Tx) {
        let amazon = handoff::amazon_domain(self.store.config.amazon());
        let job = match item.kind() {
            Some(ItemKind::App) => {
                let Some(app) = self.catalog.by_id(&item.app).cloned() else {
                    return self.status(if item.app.is_empty() {
                        format!("Pick an app for {} in settings", item.label)
                    } else {
                        format!("{} isn't installed", item.label)
                    });
                };
                self.store.record_launch(&app.id);
                if text.is_empty() {
                    Job::Open(app.open.clone())
                } else {
                    let handoffs = deck::app_handoffs(&item, &app.name, &amazon, &text);
                    Job::App { target: Target::of(&app), text, handoffs }
                }
            }
            Some(ItemKind::Link) => match deck::link_target(&item.template.replace("{amazon}", &amazon), &text) {
                Some(url)
                    if item.opens_in_popup(self.store.config.page_popup())
                        && self.page.as_ref().is_none_or(|(shown, _)| *shown != url) =>
                {
                    return self.show_page(url, text, false);
                }
                Some(url) => Job::Open(url),
                None => return self.status(format!("Type something for {}", item.label)),
            },
            Some(ItemKind::Copy) => {
                let value = deck::fill(&item.template, &text);
                if value.is_empty() {
                    return self.status("Type something to copy");
                }
                Job::Copy(value)
            }
            Some(ItemKind::Text) => {
                let value = deck::stored_text(&item, &text);
                match item.then.as_str() {
                    deck::THEN_OPEN => match deck::link_target("", &value) {
                        Some(url) if !(item.template.contains("{q}") && text.is_empty()) => Job::Open(url),
                        _ => return self.status(format!("Type something for {}", item.label)),
                    },
                    deck::THEN_SHARE if value.trim().is_empty() => return self.status("Type something to share"),
                    deck::THEN_SHARE => Job::Share(value),
                    _ if value.is_empty() => return self.status("Type something to copy"),
                    _ => Job::Copy(value),
                }
            }
            Some(ItemKind::Settings) => {
                let page = item.template.trim();
                Job::Open(if page.is_empty() { "ms-settings:".into() } else { page.to_string() })
            }
            Some(ItemKind::Screenshot) => Job::Open("ms-screenclip:".into()),
            Some(ItemKind::Ask) => {
                if text.trim().is_empty() {
                    return self.status("Type a question");
                }
                return self.ask(item, text);
            }
            Some(ItemKind::Terminal) => {
                let picked = Shell::parse(&item.app).or_else(|| self.store.config.shell());
                Job::Terminal {
                    command: shellcmd::terminal_command(&item.template, &text),
                    shell: command::shell_for(picked),
                }
            }
            Some(ItemKind::Share) => {
                let value = deck::fill(&item.template, &text);
                if value.trim().is_empty() {
                    return self.status("Type something to share");
                }
                Job::Share(value)
            }
            Some(ItemKind::Timer) => {
                let raw = if text.trim().is_empty() { item.template.clone() } else { text.clone() };
                let Some((seconds, words)) = duration::parse_duration(&raw, 60) else {
                    return self.status("Say how long, like 10m or 1h30m");
                };
                if !(1..=24 * 3600).contains(&seconds) {
                    return self.status("A timer can run from 1 second to 24 hours");
                }
                let label = if words.is_empty() { item.label.clone() } else { words };
                timers::start(seconds, label);
                return self.hide(tx);
            }
            None => return self.status(format!("{} has an unknown type \"{}\"", item.label, item.kind)),
        };
        log::info!("deck: {} ({}) with {} characters", item.label, item.kind, text_len(&self.query.text));
        self.handoff(job, tx);
    }

    // ---- answers -------------------------------------------------------------------------------

    /// An Ask item: its answer streams in under the input, and the item stays chosen.
    pub fn ask(&mut self, item: DeckItem, question: String) {
        let Some(me) = self.me.clone() else { return };
        let config = &self.store.config;
        let mut setup = ai::Setup::for_item(config, Some(&item));
        if item.model().is_none()
            && let Some(model) = config.ai_quick_model()
        {
            setup.model = Some(model);
        }
        let mut extra = item.template.clone();
        let next_model = ai::ask_model(&item, config).map(|id| ai::short_name(&id));
        if config.ai_pass_answer()
            && let Some((model, text)) = self.answer_so_far(&question)
            && next_model.as_deref() != Some(model.as_str())
        {
            let passed = oryx_win::answers::passed_answer(&model, &text);
            extra = if extra.trim().is_empty() { passed } else { format!("{}\n\n{passed}", extra.trim()) };
        }
        self.close_page();
        self.runs += 1;
        let run = self.runs;
        let stop = Arc::new(AtomicBool::new(false));
        let (thread_stop, asked) = (stop.clone(), question.clone());
        std::thread::spawn(move || {
            ai::ask(&setup, &asked, &extra, thread_stop, |event| {
                me.update(move |s, _| s.reply_event(run, event));
            });
        });
        if self.chip.as_ref() != Some(&item.id) {
            self.chip = Some(item.id.clone());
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
            run,
            stop,
        });
        self.rows.clear();
        self.answer = None;
        self.status = None;
    }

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

    pub(super) fn reply_event(&mut self, run: u64, event: ai::Event) {
        let Some(reply) = self.reply.as_mut().filter(|r| r.run == run) else { return };
        match event {
            ai::Event::Waiting(text) => reply.waiting = Some(text),
            ai::Event::Model(id) => reply.model = Some(ai::short_name(&id)),
            ai::Event::Sources(passages) => reply.sources = Some(passages),
            ai::Event::Piece(piece) => match piece {
                oryx_win::ai::Piece::Text(text) => {
                    reply.waiting = None;
                    reply.text.push_str(&text);
                }
                oryx_win::ai::Piece::Thinking(_) => {
                    if reply.text.is_empty() {
                        reply.waiting = Some("Thinking…".into());
                    }
                }
                oryx_win::ai::Piece::Error(error) => {
                    reply.waiting = None;
                    reply.error = Some(error);
                    reply.done = true;
                    reply.done_at = Some(Instant::now());
                }
                oryx_win::ai::Piece::Done => {
                    reply.waiting = None;
                    reply.done = true;
                    reply.done_at = Some(Instant::now());
                    if !reply.text.trim().is_empty() {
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
    }

    /// Ctrl+Return: the answer page, with this answer or the question asked there.
    pub fn open_answers_now(&mut self, tx: &mut Tx) {
        let query = self.text();
        if let Some(reply) = &self.reply
            && reply.question == query
            && reply.done
            && reply.error.is_none()
        {
            let id = reply.conversation.clone();
            self.hide(tx);
            return crate::answers::open(Some(id));
        }
        if query.is_empty() {
            self.hide(tx);
            return crate::answers::open(None);
        }
        if let Some(card) = &self.card
            && self.chip.is_none()
            && card.query == query
            && card.done_at.is_some()
            && !card.stale
            && !card.text.trim().is_empty()
        {
            let id = answers::new_id();
            answers::keep(
                &id,
                oryx_win::answers::Turn {
                    question: query.clone(),
                    answer: card.text.clone(),
                    unchecked: card.passages.is_empty(),
                    sources: card.passages.clone(),
                    model: ai::short_name(&card.model),
                    deep: false,
                },
            );
            self.hide(tx);
            return crate::answers::open(Some(id));
        }
        let setup = ai::Setup::for_item(&self.store.config, self.chip_item());
        let id = answers::new_id();
        answers::ask(setup, id.clone(), query, false);
        self.hide(tx);
        crate::answers::open(Some(id));
    }

    // ---- the page view -------------------------------------------------------------------------

    pub fn show_page(&mut self, url: String, typed: String, local: bool) {
        if !local {
            self.reply = None;
        }
        self.rows.clear();
        self.answer = None;
        self.status = None;
        self.page = Some((url.clone(), typed));
        self.page_placed = None;
        let unplaced = page::Bounds {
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
        let back = crate::view::Palette::of(self).background;
        let to = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let background = (to(back.r), to(back.g), to(back.b), 255);
        page::set_edge_colour(background);
        page::show(self.hwnd, &url, local, unplaced, background, self.page_events());
    }

    /// What the page view tells the launcher.
    pub(super) fn page_events(&self) -> impl Fn(page::PageEvent) + 'static {
        let me = self.me.clone();
        move |event| {
            let Some(me) = &me else { return };
            me.update(move |s, tx| match event {
                page::PageEvent::Open(url) | page::PageEvent::Failed(url) => s.handoff(Job::Open(url), tx),
                page::PageEvent::OpenBehind(url) => launch::open_behind(&url),
                page::PageEvent::Close => {
                    s.close_page();
                    s.query.focused = true;
                }
            });
        }
    }

    pub fn close_page(&mut self) {
        if self.page.take().is_some() {
            page::close();
        }
        self.page_placed = None;
    }
}
