//! The results under the input: apps, Settings pages, suggestions and meanings, and moving through them.

use super::*;

impl Launcher {
    /// New apps or icons from a scan. Held back while the window is up.
    pub fn scanned(&mut self, result: ScanResult, window: &mut Window, cx: &mut Context<Self>) {
        self.pending.push(result);
        if !self.visible() {
            self.apply_pending(window, cx);
        }
    }

    pub(super) fn apply_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending.is_empty() {
            return;
        }
        for result in std::mem::take(&mut self.pending) {
            match result {
                ScanResult::Apps(apps) => {
                    self.icons.retain(|id, _| apps.iter().any(|a| &a.id == id));
                    let settings = std::mem::take(&mut self.catalog.settings);
                    self.catalog = Catalog::with_settings(apps, settings);
                    self.publish_apps(cx);
                    self.loaded = true;
                    self.load_deck(cx);
                }
                ScanResult::Icons(icons) => {
                    self.icons.extend(icons.into_iter().map(|(id, icon)| (id, render_image(icon))));
                    cx.global_mut::<Store>().app_icons = self.icons.clone();
                }
            }
        }
        self.refresh_results(window, cx);
        if std::mem::take(&mut self.submit_when_loaded) {
            self.submit(window, cx);
        }
    }

    /// The app list for the settings window's app pickers.
    pub(super) fn publish_apps(&self, cx: &mut App) {
        let mut apps: Vec<(String, String)> =
            self.catalog.apps.iter().map(|a| (a.id.clone(), a.name.clone())).collect();
        apps.sort_by_key(|(_, name)| name.to_lowercase());
        let targets = self.catalog.apps.iter().map(|a| (a.id.clone(), (a.open.clone(), a.exe.clone()))).collect();
        let store = cx.global_mut::<Store>();
        store.apps = apps;
        store.app_targets = targets;
    }

    pub(super) fn query(&self, cx: &App) -> String {
        self.input.read(cx).value().trim().to_string()
    }

    pub(super) fn refresh_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query(cx);
        // A website item's page follows what's typed, once typing pauses: shown again after Esc
        // closed it, or when the text changed. Other pages close when the text changes.
        let every = Store::get(cx).config.page_popup();
        // A short pause in typing, so each key doesn't start a page.
        let delay = 300;
        let website = self.chip_item().filter(|item| item.opens_in_popup(every)).cloned();
        let stale = self.page.as_ref().is_some_and(|(_, typed)| *typed != query);
        match website {
            Some(item) if !query.trim().is_empty() && (stale || self.page.is_none()) => {
                let typed = query.clone();
                self.page_wait = Some(cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(delay)).await;
                    _ = this.update_in(cx, |this, window, cx| {
                        let shown = this.page.as_ref().is_some_and(|(_, shown)| *shown == typed);
                        if this.chip.as_ref() == Some(&item.id) && this.query(cx) == typed && !shown {
                            this.run_item(item, typed, window, cx);
                        }
                    });
                }));
                if self.page.is_some() {
                    return;
                }
            }
            _ if stale => self.close_page(),
            _ => {}
        }
        let store = Store::get(cx);
        let config = &store.config;
        self.answer = None;
        self.hint = None;
        let mut rows = Vec::new();
        let mut wants_suggestions = false;
        let mut wants_meaning = false;
        if self.chip.is_some() {
            // The text belongs to the chip's item.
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
            let launches = |i| catalog.entry(i).map_or(0, |e| store.launches.get(&e.id));
            rows = rank(&query, &catalog.searchable, launches).into_iter().map(Row::Entry).collect();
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
        if !wants_meaning || crate::win::meaning::for_apps(&ai::Setup::from(config)).is_none() {
            self.meaning_task = None;
        } else if self.meaning.0 != query {
            self.find_by_meaning(query.clone(), window, cx);
        }
        if !wants_suggestions {
            self.suggest_task = None;
            self.suggesting.clear();
        } else if self.suggested_for != query && self.suggesting != query {
            self.request_suggestions(query.clone(), window, cx);
        }
        self.selected = None;
        self.scroll.scroll_to_item(0);
        self.update_card(&query, window, cx);
        self.fit(window);
        cx.notify();
    }

    /// Asks for suggestions a moment after typing stops; a newer keystroke drops the request.
    /// What search by meaning compares the query with: each catalog entry, by index.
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
                crate::win::meaning::document_text(setup, name, &text)
            })
            .collect()
    }

    pub(super) fn find_by_meaning(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        let setup = ai::Setup::from(&Store::get(cx).config);
        let documents = self.meaning_documents(&setup);
        self.meaning_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let text = query.clone();
            let found = cx
                .background_executor()
                .spawn(async move { crate::win::meaning::nearest(&setup, &text, &documents, 4) })
                .await;
            let found = match found {
                Ok(found) => {
                    let scores: Vec<String> = found.iter().map(|(i, score)| format!("{i}:{score:.2}")).collect();
                    log::info!("meaning: {} found ({})", found.len(), scores.join(" "));
                    found.into_iter().map(|(i, _)| i).collect()
                }
                Err(err) => {
                    log::warn!("meaning: {err}");
                    Vec::new()
                }
            };
            _ = this.update_in(cx, |this, window, cx| {
                if this.query(cx) == query {
                    this.meaning = (query, found);
                    let selected = this.selected;
                    this.refresh_results(window, cx);
                    this.selected = selected;
                }
            });
        }));
    }

    pub(super) fn request_suggestions(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        self.suggesting = query.clone();
        self.suggest_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            let text = query.clone();
            let list = cx.background_executor().spawn(async move { suggest::fetch(&text) }).await;
            _ = this.update_in(cx, |this, window, cx| {
                this.suggesting.clear();
                if this.query(cx) == query {
                    this.suggestions = list;
                    this.suggested_for = query;
                    let selected = this.selected;
                    this.refresh_results(window, cx);
                    this.selected = selected;
                }
            });
        }));
    }

    /// The row Return opens: the one picked with the arrows, or else the top match. The
    /// Settings search row and suggestions only when picked.
    pub(super) fn highlighted(&self, cx: &App) -> Option<usize> {
        self.selected
            .or_else(|| (matches!(self.rows.first(), Some(Row::Entry(_))) && !self.query(cx).is_empty()).then_some(0))
    }

    pub(super) fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(1, cx);
    }

    pub(super) fn select_previous(&mut self, _: &SelectPrevious, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(-1, cx);
    }

    pub(super) fn move_selection(&mut self, by: isize, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let next = match self.highlighted(cx) {
            Some(at) => (at as isize + by).clamp(0, self.rows.len() as isize - 1) as usize,
            None if by > 0 => 0,
            None => return,
        };
        self.selected = Some(next);
        self.scroll.scroll_to_item(next);
        cx.notify();
    }

    pub(super) fn open_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        match self.rows.get(row).copied() {
            Some(Row::Entry(index) | Row::Meaning(index)) => {
                let Some(entry) = self.catalog.entry(index).cloned() else { return };
                if entry.open == settings::ORYX_SETTINGS {
                    self.hide(window, cx);
                    crate::win::open_settings(cx);
                } else if let Some(action) = SystemAction::from_open(&entry.open) {
                    handoff::run(Job::System(action), self.hwnd());
                    self.hide(window, cx);
                } else {
                    // Passes the right to come to front on to the app while Oryx still has it, then hides.
                    launch::open(&entry.open);
                    self.hide(window, cx);
                }
                Store::record_launch(cx, &entry.id);
            }
            Some(Row::SearchSettings) => {
                handoff::run(Job::SettingsSearch(self.query(cx)), self.hwnd());
                self.hide(window, cx);
            }
            Some(Row::Suggestion(i)) => {
                let Some(text) = self.suggestions.get(i).cloned() else { return };
                self.send_to_primary(text, window, cx);
            }
            None => {}
        }
    }

    pub(super) fn toggle_pin(&mut self, _: &TogglePin, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.selected.or_else(|| self.highlighted(cx)) {
            self.toggle_pin_row(row, window, cx);
        }
    }

    pub(super) fn toggle_pin_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let index = match self.rows.get(row).copied() {
            Some(Row::Entry(index) | Row::Meaning(index)) => index,
            // On a suggestion it puts the text in the input instead, to edit it.
            Some(Row::Suggestion(i)) => {
                let Some(text) = self.suggestions.get(i).cloned() else { return };
                self.input.update(cx, |input, cx| {
                    input.set_value(text, window, cx);
                    input.focus(window, cx);
                });
                return self.refresh_results(window, cx);
            }
            _ => return,
        };
        let Some(app) = self.catalog.entry(index).cloned() else { return };
        let pinned = Store::update_config(cx, |config| config.toggle_pin(&app.id));
        let message = if pinned { format!("Pinned {}", app.name) } else { format!("Unpinned {}", app.name) };
        let selected = self.selected;
        // Unpinning from the pins list takes the row away.
        if self.query(cx).is_empty() {
            self.refresh_results(window, cx);
        } else {
            self.selected = selected;
        }
        self.show_status(message, window, cx);
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// A wheel notch over the deck or the results, while the wheel steps through items
    /// (Settings → Look): the deck moves on an item as Tab does, scrolling its row when it gets
    /// to the row's end; the results move their selection as the arrow keys do.
    pub(super) fn wheel(
        &mut self,
        over: Wheel,
        event: &gpui::ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (delta, per_step) = match event.delta {
            gpui::ScrollDelta::Lines(lines) => {
                let lines = if lines.y != 0.0 { lines.y } else { lines.x };
                (lines, reveal::wheel_lines())
            }
            gpui::ScrollDelta::Pixels(pixels) => {
                let pixels = if pixels.y != px(0.0) { pixels.y } else { pixels.x };
                (f32::from(pixels), 40.0)
            }
        };
        // Turning the wheel towards you is a move on.
        let steps = self.wheel_steps.take(-delta, per_step);
        if steps == 0 {
            return;
        }
        match over {
            Wheel::Deck => {
                for _ in 0..steps.unsigned_abs().min(20) {
                    self.cycle_target(steps > 0, window, cx);
                }
                self.scroll_to_chip();
            }
            Wheel::Results => self.move_selection(steps as isize, cx),
        }
        cx.notify();
    }
}

/// Takes the wheel over its parent, while the wheel steps through items: it's caught before
/// the parent's own scrolling sees it, so the deck and the results move by items, not by lines.
pub(super) fn wheel_catcher(cx: &mut Context<Launcher>, over: Wheel) -> Option<gpui::AnyElement> {
    if !Store::get(cx).config.wheel_steps() {
        return None;
    }
    let launcher = cx.entity().downgrade();
    Some(
        gpui::canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let launcher = launcher.clone();
                window.on_mouse_event(move |event: &gpui::ScrollEvent, phase, window, cx| {
                    if phase != gpui::DispatchPhase::Capture || !bounds.contains(&event.position) {
                        return;
                    }
                    cx.stop_propagation();
                    _ = launcher.update(cx, |this, cx| this.wheel(over, event, window, cx));
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element(),
    )
}
