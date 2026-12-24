//! The results under the input: apps, Settings pages, suggestions and meanings, and moving through them.

use super::*;

impl State {
    // ---- the app list ---------------------------------------------------------------------------

    pub fn scanned(&mut self, result: ScanResult, tx: &mut Tx) {
        self.pending.push(result);
        if !self.out || self.parked.is_some() || !self.apps.loaded() {
            self.apply_pending(tx);
            self.refresh();
        }
    }

    pub(super) fn apply_pending(&mut self, tx: &mut Tx) {
        let mut submit = false;
        for result in std::mem::take(&mut self.pending) {
            match result {
                ScanResult::Apps(apps) => {
                    self.icons.retain(|id, _| apps.iter().any(|a| &a.id == id));
                    let settings = std::mem::take(&mut self.catalog.settings);
                    self.catalog = Catalog::with_settings(apps, settings);
                    submit |= self.apps.arrive();
                    self.load_deck();
                }
                ScanResult::Icons(icons) => {
                    for (id, icon) in icons {
                        self.tints.retain(|_, _| false);
                        self.icon_tints.insert(id.clone(), tint_of_icon(&icon));
                        self.icons.insert(id, icon_pixels(&icon));
                    }
                }
            }
        }
        if submit {
            // Return was pressed before the apps were known: the rows are only now theirs.
            self.refresh();
            self.submit(tx);
        }
    }

    /// Lists the rows again with what's just been found, keeping the row chosen though it may
    /// have moved.
    fn refresh_keeping_row(&mut self) {
        let chosen = self.selected.and_then(|at| self.rows.get(at).copied());
        self.refresh();
        self.selected = chosen.and_then(|chosen| self.rows.iter().position(|row| *row == chosen));
    }

    pub fn placeholder(&self) -> String {
        match self.chip_item() {
            Some(item) => format!("Text for {}", ai::chip_label(item, &self.store.config)),
            None => PLACEHOLDER.to_string(),
        }
    }

    /// What's typed changed.
    pub fn typed(&mut self) {
        let len = self.query.text.chars().count();
        let added = len >= std::mem::replace(&mut self.typed_len, len);
        self.shared.stir(Stir::Typed(added));
        self.refresh();
    }

    pub fn refresh(&mut self) {
        let query = self.text();
        let config = &self.store.config;
        let every = config.page_popup();
        let website = self.chip_item().filter(|item| item.opens_in_popup(every)).cloned();
        let stale = self.page.as_ref().is_some_and(|(_, typed)| *typed != query);
        self.waits.retain(|(_, w)| !matches!(w, Wait::Page(..)));
        match website {
            Some(item) if !query.is_empty() && (stale || self.page.is_none()) => {
                self.wait(Duration::from_millis(config.page_delay()), Wait::Page(item.id.clone(), query.clone()));
                if self.page.is_some() {
                    return;
                }
            }
            _ if stale => self.close_page(),
            _ => {}
        }
        let config = &self.store.config;
        self.answer = None;
        self.hint = None;
        let mut rows = Vec::new();
        let mut wants_suggestions = false;
        let mut wants_meaning = false;
        if self.chip.is_some() {
        } else if shellcmd::bang(&query).is_some() {
            self.hint = Some(format!("Return runs this in {}", command::shell_for(config.shell()).label()));
        } else if let Some(answer) =
            calc::answer(&query).or_else(|| units::convert(&query, rates_for(config).as_deref()).map(|c| c.shown()))
        {
            self.answer = Some(answer);
        } else if query.is_empty() {
            rows = config.pins().iter().filter_map(|id| self.catalog.index_of(id)).map(Row::Entry).collect();
        } else {
            let catalog = &self.catalog;
            let launches = &self.store.launches;
            let count = |i| catalog.entry(i).map_or(0, |e| launches.get(&e.id));
            rows = rank(&query, &catalog.searchable, count).into_iter().map(Row::Entry).collect();
            if query.chars().count() >= 2 {
                wants_suggestions = config.suggestions() && (!config.suggestions_when_no_match() || rows.is_empty());
                if config.settings_search_row() {
                    rows.push(Row::SearchSettings);
                }
                if wants_suggestions && self.suggested_for == query {
                    rows.extend((0..self.suggestions.len()).map(Row::Suggestion));
                }
            }
            wants_meaning = oryx_win::answers::worth_answering(&query, 2) || query.chars().count() >= 5;
            if wants_meaning && self.meaning.0 == query {
                let at = rows.iter().take_while(|row| matches!(row, Row::Entry(_))).count();
                let found: Vec<Row> = self
                    .meaning
                    .1
                    .iter()
                    .filter(|&&i| !rows.iter().any(|row| matches!(row, Row::Entry(e) if *e == i)))
                    .map(|&i| Row::Meaning(i))
                    .collect();
                rows.splice(at..at, found);
            }
        }
        self.rows = rows;
        let config = &self.store.config;
        self.waits.retain(|(_, w)| !matches!(w, Wait::Meaning(_) | Wait::Suggest(_)));
        if wants_meaning && meaning::for_apps(&ai::Setup::from(config)).is_some() && self.meaning.0 != query {
            self.wait(Duration::from_millis(250), Wait::Meaning(query.clone()));
        }
        if wants_suggestions && self.suggested_for != query {
            self.wait(Duration::from_millis(200), Wait::Suggest(query.clone()));
        }
        self.selected = None;
        self.update_card(&query);
    }

    pub(super) fn wait(&mut self, after: Duration, what: Wait) {
        self.waits.retain(|(_, w)| std::mem::discriminant(w) != std::mem::discriminant(&what));
        self.waits.push((Instant::now() + after, what));
    }

    /// Does what's waited for once its moment has come. True when something happened.
    pub(super) fn run_waits(&mut self, tx: &mut Tx) -> bool {
        let now = Instant::now();
        let (due, later): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.waits).into_iter().partition(|(at, _)| *at <= now);
        self.waits = later;
        if let Some(next) = self.waits.iter().map(|(at, _)| *at).min() {
            tx.wake_after(next.saturating_duration_since(now));
        }
        let query = self.text();
        let mut any = false;
        for (_, what) in due {
            any = true;
            match what {
                Wait::Page(id, typed) => {
                    let shown = self.page.as_ref().is_some_and(|(_, t)| *t == typed);
                    if self.chip.as_ref() == Some(&id)
                        && query == typed
                        && !shown
                        && let Some(item) = self.chip_item().cloned()
                    {
                        let url = self.page_url(&item, &typed);
                        match &mut self.page {
                            // Another text for the same page, such as a space more: it stays, as
                            // running the item again would open it in the browser.
                            Some((shown, text)) if url.as_ref() == Some(shown) => *text = typed,
                            _ => self.run_item(item, typed, tx),
                        }
                    }
                }
                Wait::Ask(id, typed) => {
                    if self.chip.as_ref() == Some(&id)
                        && query == typed
                        && let Some(item) = self.chip_item().cloned()
                    {
                        self.ask(item, typed);
                    }
                }
                Wait::Card(asked) if asked == query => self.start_card(asked),
                Wait::Suggest(asked) if asked == query => self.fetch_suggestions(asked),
                Wait::Meaning(asked) if asked == query => self.find_by_meaning(asked),
                _ => {}
            }
        }
        any
    }

    pub(super) fn fetch_suggestions(&mut self, query: String) {
        let Some(me) = self.me.clone() else { return };
        std::thread::spawn(move || {
            let list = suggest::fetch(&query);
            me.update(move |s, _| {
                if s.text() == query {
                    s.suggestions = list;
                    s.suggested_for = query;
                    s.refresh_keeping_row();
                }
            });
        });
    }

    pub(super) fn meaning_documents(&self, setup: &ai::Setup) -> Vec<String> {
        (0..self.catalog.searchable.len())
            .map(|i| {
                let name = self.catalog.entry(i).map(|e| e.name.as_str()).unwrap_or_default();
                let text = if self.catalog.is_setting(i) {
                    match settings::hints(name) {
                        "" => format!("Windows setting: {name}"),
                        hints => format!("Windows setting: {name}. For {hints}."),
                    }
                } else {
                    format!("App: {name}")
                };
                meaning::document_text(setup, name, &text)
            })
            .collect()
    }

    pub(super) fn find_by_meaning(&mut self, query: String) {
        let Some(me) = self.me.clone() else { return };
        let setup = ai::Setup::from(&self.store.config);
        let documents = self.meaning_documents(&setup);
        std::thread::spawn(move || {
            let found = match meaning::nearest(&setup, &query, &documents, 4) {
                Ok(found) => found.into_iter().map(|(i, _)| i).collect(),
                Err(err) => {
                    log::warn!("meaning: {err}");
                    Vec::new()
                }
            };
            me.update(move |s, _| {
                if s.text() == query {
                    s.meaning = (query, found);
                    s.refresh_keeping_row();
                }
            });
        });
    }

    // ---- choosing ----------------------------------------------------------------------------------

    pub fn highlighted(&self) -> Option<usize> {
        self.selected
            .or_else(|| (matches!(self.rows.first(), Some(Row::Entry(_))) && !self.text().is_empty()).then_some(0))
    }

    /// A wheel turn over the deck (`deck`) or the results, while the wheel steps through items
    /// (Settings → Look), as the GPUI Oryx's: turning it towards you moves on an item, the deck as
    /// Tab does, the results as the arrow keys do. A notched wheel moves an item a notch; a free
    /// wheel or a touchpad, one each 40 points. Not taken otherwise, so the results scroll.
    pub fn wheel(&mut self, deck: bool, e: rune::WheelEvent, tx: &mut Tx) -> bool {
        if !self.store.config.wheel_steps() || e.touch {
            return false;
        }
        let delta = if e.dy != 0.0 { e.dy } else { e.dx };
        let steps = if e.notch || !e.precise {
            if delta == 0.0 { 0 } else { -delta.signum() as i32 }
        } else {
            self.wheel_steps.take(-delta, 40.0)
        };
        if steps == 0 {
            return true;
        }
        if deck {
            if self.deck.items.is_empty() {
                return false;
            }
            for _ in 0..steps.unsigned_abs().min(20) {
                self.cycle(steps > 0, tx);
            }
        } else {
            self.move_selection(steps as isize, tx);
        }
        true
    }

    pub(super) fn move_selection(&mut self, by: isize, tx: &mut Tx) {
        if self.rows.is_empty() {
            return;
        }
        let next = match self.highlighted() {
            Some(at) => (at as isize + by).clamp(0, self.rows.len() as isize - 1) as usize,
            None if by > 0 => 0,
            None => return,
        };
        self.selected = Some(next);
        tx.scroll_into_view(format!("row/{next}"));
    }

    pub fn open_row(&mut self, row: usize, tx: &mut Tx) {
        match self.rows.get(row).copied() {
            Some(Row::Entry(index) | Row::Meaning(index)) => {
                let Some(entry) = self.catalog.entry(index).cloned() else { return };
                if entry.open == settings::ORYX_SETTINGS {
                    self.hide(tx);
                    crate::settings::open(None, self.settings_icons());
                } else if let Some(action) = SystemAction::from_open(&entry.open) {
                    handoff::run(Job::System(action), self.hwnd());
                    self.hide(tx);
                } else {
                    launch::open(&entry.open);
                    self.hide(tx);
                }
                self.store.record_launch(&entry.id);
            }
            Some(Row::SearchSettings) => {
                let text = self.text();
                self.handoff(Job::SettingsSearch(text), tx);
            }
            Some(Row::Suggestion(i)) => {
                let Some(text) = self.suggestions.get(i).cloned() else { return };
                self.send_to_primary(text, tx);
            }
            None => {}
        }
    }

    /// Right click on a row, or Ctrl+P: pins the app to the empty launcher's list, or unpins it;
    /// on a suggestion it puts the text in the input to edit.
    pub fn toggle_pin_row(&mut self, row: usize) {
        let index = match self.rows.get(row).copied() {
            Some(Row::Entry(index) | Row::Meaning(index)) => index,
            Some(Row::Suggestion(i)) => {
                let Some(text) = self.suggestions.get(i).cloned() else { return };
                self.set_text(&text);
                return self.typed();
            }
            _ => return,
        };
        let Some(app) = self.catalog.entry(index).cloned() else { return };
        let pinned = self.store.update(|config| config.toggle_pin(&app.id));
        let selected = self.selected;
        if self.text().is_empty() {
            self.refresh();
        } else {
            self.selected = selected;
        }
        self.status(if pinned { format!("Pinned {}", app.name) } else { format!("Unpinned {}", app.name) });
    }
}
