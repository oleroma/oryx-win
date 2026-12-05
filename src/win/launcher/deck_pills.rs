//! The deck: its pills, the chip, Tab, pinning, and running an item.

use super::*;

impl Launcher {
    /// The deck from the config. A config without one gets the default deck, saved once the app
    /// list is known, so it can include the installed apps that have a preset.
    pub(super) fn load_deck(&mut self, cx: &mut Context<Self>) {
        self.deck_look = DeckLook::from(&Store::get(cx).config);
        match Store::get(cx).config.deck() {
            Some(deck) => self.deck = deck,
            None => {
                self.deck = deck::default_deck(|name| self.catalog.by_name(name).map(|app| app.id.clone()));
                if self.apps.loaded() {
                    let deck = self.deck.clone();
                    Store::update_config(cx, |config| config.set_deck(&deck));
                    log::info!("deck: saved the default deck, {} items", deck.items.len());
                }
            }
        }
        if self.chip.as_ref().is_some_and(|id| !self.deck.items.iter().any(|item| &item.id == id)) {
            self.chip = None;
        }
        self.load_site_icons(cx);
        let files: Vec<String> = self.deck.items.iter().filter_map(deck::icon_file).map(String::from).collect();
        crate::win::file_icon::ensure(files.iter().map(String::as_str), cx);
    }

    /// Fetches the icons of the deck's websites that aren't loaded yet.
    pub(super) fn load_site_icons(&mut self, cx: &mut Context<Self>) {
        let config = &Store::get(cx).config;
        let hosts: Vec<String> = self
            .deck
            .items
            .iter()
            .filter_map(|item| {
                deck::site_host(item).or_else(|| ai::ask_badge(item, config).map(|(h, _)| h.to_string()))
            })
            .collect();
        for host in hosts {
            if !self.site_icons_asked.insert(host.clone()) {
                continue;
            }
            cx.spawn(async move |this, cx| {
                let asked = host.clone();
                let Some(bytes) = cx.background_executor().spawn(async move { suggest::site_icon(&asked) }).await
                else {
                    return;
                };
                let image = Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes));
                _ = this.update(cx, |this, cx| {
                    this.site_icons.insert(host.clone(), image.clone());
                    cx.global_mut::<Store>().site_icons.insert(host, image);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    pub(super) fn chip_item(&self) -> Option<&DeckItem> {
        let id = self.chip.as_ref()?;
        self.deck.items.iter().find(|item| &item.id == id)
    }

    /// The Oryx pill's index among the deck's rows: one past the items. Chosen when no item is,
    /// so the text goes to Oryx's own search.
    pub(super) fn search_index(&self) -> usize {
        self.deck.items.len()
    }

    /// Whether the pill at deck `index` is the chosen one (the Oryx pill when no item is).
    pub(super) fn is_chosen(&self, index: usize) -> bool {
        match self.deck.items.get(index) {
            Some(item) => self.chip.as_ref() == Some(&item.id),
            None => index == self.search_index() && self.chip.is_none(),
        }
    }

    pub(super) fn set_chip(&mut self, chip: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if chip != self.chip {
            self.pulse_at = Some(std::time::Instant::now());
            // Switching stirs the liquid in the tab's frame and swirls it: forward one way,
            // back the other.
            self.liquid.goo_switch = Some(!self.deck_spots.cycled_back);
        }
        let changed = chip != self.chip;
        if changed && self.pinning.pinned {
            self.stash_pin(window, cx);
        }
        if chip != self.chip {
            // The popup stays when the new item shows one too: its page or answer replaces
            // what's shown once it comes. Otherwise it closes.
            let every = Store::get(cx).config.page_popup();
            let typed = !self.query(cx).is_empty();
            let next = chip.as_ref().and_then(|id| self.deck.items.iter().find(|item| &item.id == id));
            let pops = next.is_some_and(|item| item.opens_in_popup(every) || item.kind() == Some(ItemKind::Ask));
            let shown = self.answer_height();
            if typed && pops && shown > 0.0 {
                self.answer_hold = shown - HANDLE_HEIGHT;
            } else {
                self.answer_hold = 0.0;
                self.reply = None;
                self.close_page();
            }
        }
        self.chip = chip;
        self.pinning.pinned = self.chip.as_ref().is_some_and(|id| self.pinning.pins.contains_key(id));
        if changed && self.pinning.pinned {
            self.unstash_pin(window, cx);
        }
        self.scroll_to_chip();
        let placeholder = match self.chip_item() {
            Some(item) => format!("Text for {}", ai::chip_label(item, &Store::get(cx).config)),
            None => PLACEHOLDER.to_string(),
        };
        self.input.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx);
            input.focus(window, cx);
        });
        self.refresh_results(window, cx);
    }

    /// The deck's rows that have items, as item indexes.
    pub(super) fn deck_rows(&self) -> Vec<Vec<usize>> {
        let mut rows: Vec<Vec<usize>> = self.deck.rows().into_iter().filter(|row| !row.is_empty()).collect();
        // The Oryx pill leads the first row.
        if let Some(first) = rows.first_mut() {
            first.insert(0, self.search_index());
        }
        rows
    }

    /// Scrolls the chip's row so the chip is in view, as Tab moves along a long row.
    pub(super) fn scroll_to_chip(&mut self) {
        let rows = self.deck_rows();
        self.deck_scrolls.resize_with(rows.len(), ScrollHandle::new);
        let Some(id) = self.chip.clone() else {
            // No chip, as when the launcher opens: rows start at their beginning.
            self.deck_scrolls.iter().for_each(|scroll| scroll.scroll_to_item(0));
            return;
        };
        // The chosen item's row is put where it goes by the deck (see `render_deck`), not
        // scrolled.
        for (row, items) in rows.iter().enumerate() {
            if items.iter().any(|&index| self.deck.items.get(index).is_some_and(|item| item.id == id)) {
                self.deck_scrolls[row].scroll_to_item(0);
            }
        }
    }

    /// A click on a deck item, or Ctrl+1…9. With text typed it runs with it; with nothing typed
    /// it becomes the chip the text goes to. Items that take no text run at once.
    /// A click on the Oryx pill: the text goes to Oryx's own search, as before any Tab.
    pub(super) fn click_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chip.is_some() {
            self.deck_spots.cycled_back = true;
            self.set_chip(None, window, cx);
        }
    }

    pub(super) fn click_item(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.deck.items.get(index).cloned() else { return };
        let text = self.query(cx);
        let same = self.chip.as_ref() == Some(&item.id);
        if !self.apps.loaded() {
            // Rare: clicked in the first seconds after the very first start.
            self.show_status("Still reading the app list, try again in a moment", window, cx);
            return;
        }
        // A website shown in the popup, or an assistant, becomes the chip and shows its page or
        // answer at once, like Tab landing on it; a second click on a page shown opens it in
        // the browser.
        let popup = item.opens_in_popup(Store::get(cx).config.page_popup());
        let ask = item.kind() == Some(ItemKind::Ask);
        if !text.is_empty() && (popup || ask) && !(same && (self.page.is_some() || self.reply.is_some())) {
            if !same {
                self.set_chip(Some(item.id.clone()), window, cx);
            }
            self.page_wait = None;
            if ask {
                self.ask(item, text, window, cx);
            } else {
                self.run_item(item, text, window, cx);
            }
        } else if same || !item.takes_text() || (self.chip.is_none() && !text.is_empty()) {
            self.run_item(item, text, window, cx);
        } else {
            self.set_chip(Some(item.id), window, cx);
        }
    }

    pub(super) fn click_nth(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(&index) = self.deck.ordered().get(n) {
            self.click_item(index, window, cx);
        }
    }

    /// Ctrl+D: adds the highlighted app to the deck, or takes it off.
    pub(super) fn toggle_deck(&mut self, _: &ToggleDeck, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.highlighted(cx) else { return };
        let Some(Row::Entry(index) | Row::Meaning(index)) = self.rows.get(row).copied() else { return };
        let Some(app) = self.catalog.apps.get(index).cloned() else { return };
        let on_deck = |item: &DeckItem| item.kind() == Some(ItemKind::App) && item.app == app.id;
        let message = if let Some(at) = self.deck.items.iter().position(on_deck) {
            self.deck.items.remove(at);
            format!("Took {} off the deck", app.name)
        } else {
            let mut item = DeckItem::new(ItemKind::App, &app.name);
            item.app = app.id.clone();
            self.deck.items.push(item);
            format!("Added {} to the deck", app.name)
        };
        let deck = self.deck.clone();
        Store::update_config(cx, |config| config.set_deck(&deck));
        self.show_status(message, window, cx);
    }

    /// Right-click on a deck item: its editor in the settings window.
    pub(super) fn edit_item(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.deck.items.get(index).map(|item| item.id.clone());
        self.hide(window, cx);
        crate::win::settings_window::open(id, cx);
    }

    /// Tab and Shift+Tab aim the text at the next or previous deck item, shown as the chip.
    pub(super) fn cycle_target(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.chip.as_ref().and_then(|id| self.deck.items.iter().position(|item| &item.id == id));
        // Tab goes through every item, the first too, so its page shows like the others'.
        let next = self.deck.cycle(current, forward, true).map(|i| self.deck.items[i].id.clone());
        self.deck_spots.cycled_back = !forward;
        self.set_chip(next, window, cx);
        self.preview_chip(window, cx);
    }

    /// Shows what the chosen item gives for the text typed, as landing on it with Tab does.
    pub(super) fn preview_chip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A website shown in the popup shows its page as soon as Tab lands on it; a page is
        // cheap to start and to stop. An assistant answers what's typed, in the same panel, once
        // Tab stays on it a moment, so passing through doesn't run every model.
        let query = self.query(cx);
        let config = &Store::get(cx).config;
        let (every, delay) = (config.page_popup(), config.ask_delay());
        self.page_wait = None;
        if let Some(item) = self.chip_item().filter(|item| item.opens_in_popup(every)).cloned()
            && !query.is_empty()
        {
            // Only ever shown here: landing on an item whose page already shows (the wheel or
            // Tab coming back round to it) must not open it in the browser, as Return would.
            let amazon = handoff::amazon_domain(Store::get(cx).config.amazon());
            let url = deck::link_target(&item.template.replace("{amazon}", &amazon), &query);
            if url.is_some_and(|url| self.page.as_ref().is_none_or(|(shown, _)| *shown != url)) {
                self.run_item(item, query, window, cx);
            }
            return;
        }
        if let Some(item) = self.chip_item().filter(|item| item.kind() == Some(ItemKind::Ask)).cloned()
            && !query.is_empty()
        {
            self.page_wait = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(delay)).await;
                _ = this.update_in(cx, |this, window, cx| {
                    if this.chip.as_ref() == Some(&item.id) && this.query(cx) == query {
                        log::info!("deck: {} on Tab with {} characters", item.label, query.chars().count());
                        this.ask(item, query, window, cx);
                    }
                });
            }));
        }
    }

    /// Pins the chip, or unpins it (a right-click on it).
    /// Pins the chip, or unpins it (a right-click on it). Unpinned, what it kept goes once
    /// another item takes the chip, as for any item.
    pub(super) fn toggle_chip_pin(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.chip.clone() else { return };
        self.pinning.pinned = !self.pinning.pinned;
        if self.pinning.pinned {
            self.pinning.pins.insert(id, Pin { text: String::new(), reply: None, page: None });
        } else {
            self.pinning.pins.remove(&id);
            crate::win::page::unload(&id);
        }
        self.save_pin(cx);
        cx.notify();
    }

    /// Puts what the pinned chip shows aside as another item takes the chip: its text, its
    /// answer if finished, and its page, kept loaded out of sight. The input starts empty for
    /// the next item.
    pub(super) fn stash_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.chip.clone() else { return };
        let text = self.input.read(cx).value().to_string();
        // An answer still coming is asked again on the way back.
        let reply = self.reply.take().filter(|reply| reply.done);
        let page = self.page.take();
        if page.is_some() {
            self.page_task = None;
            crate::win::page::park(&id);
        }
        self.pinning.pins.insert(id, Pin { text, reply, page });
        self.input.update(cx, |input, cx| input.set_value("", window, cx));
        self.save_pin(cx);
    }

    /// Brings back what a pinned item kept, now it has the chip again.
    pub(super) fn unstash_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.chip.clone() else { return };
        let Some(pin) = self.pinning.pins.get_mut(&id) else { return };
        let (text, reply, page) = (pin.text.clone(), pin.reply.take(), pin.page.take());
        self.answer_hold = 0.0;
        if reply.is_some() {
            self.reply = reply;
        }
        if let Some(page) = page {
            self.close_page();
            self.reply = None;
            self.page = Some(page);
            let send = self.listen_to_page(window, cx);
            crate::win::page::unpark(&id, send);
        }
        self.input.update(cx, |input, cx| input.set_value(text, window, cx));
        self.fit(window);
        cx.notify();
    }

    /// Keeps the pinned items and their text in the settings, and which one has the chip.
    pub(super) fn save_pin(&self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        let mut pins: Vec<(String, String)> = self
            .pinning.pins
            .iter()
            .map(|(id, pin)| {
                let text = if self.chip.as_ref() == Some(id) { text.clone() } else { pin.text.clone() };
                (id.clone(), text)
            })
            .collect();
        pins.sort();
        let shown = self.chip.clone().filter(|_| self.pinning.pinned).map(|id| (id, text.clone()));
        let config = &Store::get(cx).config;
        if config.pinned_chips() != pins || config.pinned_chip() != shown {
            Store::update_config(cx, |config| {
                config.set_pinned_chips(&pins);
                config.set_pinned_chip(shown.as_ref().map(|(id, text)| (id.as_str(), text.as_str())));
            });
        }
    }

    /// After a restart, puts the pinned items back with their text, and the one that had the
    /// chip back in it, showing its page or answer again.
    pub(super) fn restore_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.pinning.pin_restored, true) {
            return;
        }
        let config = &Store::get(cx).config;
        let mut pins = config.pinned_chips();
        let shown = config.pinned_chip();
        // Pinned before items had pins of their own.
        if let Some(shown) = shown.clone().filter(|shown| !pins.iter().any(|(id, _)| *id == shown.0)) {
            pins.push(shown);
        }
        for (id, text) in pins {
            if self.deck.items.iter().any(|item| item.id == id) {
                self.pinning.pins.insert(id, Pin { text, reply: None, page: None });
            }
        }
        if let Some((id, _)) = shown.filter(|(id, _)| self.pinning.pins.contains_key(id)) {
            self.set_chip(Some(id), window, cx);
            self.preview_chip(window, cx);
        }
        self.save_pin(cx);
    }

    pub(super) fn backspace_chip(&mut self, _: &BackspaceChip, window: &mut Window, cx: &mut Context<Self>) {
        if self.chip.is_some() && self.input.read(cx).value().is_empty() {
            self.set_chip(None, window, cx);
        } else {
            cx.propagate();
        }
    }

    /// The item's icon on a rounded tile: its file's, the app's, the website's, or its glyph.
    /// Images sit inside the tile whole.
    pub(super) fn item_icon(&self, item: &DeckItem, size: f32, round: f32, cx: &App) -> gpui::AnyElement {
        let icon = self.item_face(item, size, round, cx);
        let icon = match ai::ask_badge(item, &Store::get(cx).config) {
            Some((_, version)) if !version.is_empty() => badged(icon, version, size, cx),
            _ => icon,
        };
        if self.pinning.pins.contains_key(&item.id) { pin_badged(icon, size, cx) } else { icon }
    }

    pub(super) fn item_face(&self, item: &DeckItem, size: f32, round: f32, cx: &App) -> gpui::AnyElement {
        let config = &Store::get(cx).config;
        let tile = div()
            .relative()
            .size(px(size))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(crate::win::shape::fill([round; 4], config.tile_smoothing(), cx.theme().border));
        if let Some(image) = deck::icon_file(item).and_then(|path| Store::get(cx).file_icons.get(path)) {
            return tile.child(img(image.clone()).size(px(size * 0.7))).into_any_element();
        }
        if let Some(image) = deck::icon_app(item).and_then(|id| self.icons.get(id)) {
            return tile.child(img(image.clone()).size(px(size * 0.7))).into_any_element();
        }
        if let Some(image) = deck::site_host(item).and_then(|host| self.site_icons.get(&host)) {
            // Favicons are small, so they stay a little smaller than app icons.
            return tile.child(img(image.clone()).size(px(size * 0.6))).into_any_element();
        }
        if let Some(image) = ai::ask_badge(item, &Store::get(cx).config).and_then(|(host, _)| self.site_icons.get(host))
        {
            return tile.child(img(image.clone()).size(px(size * 0.6))).into_any_element();
        }
        tile.text_size(px(size * 0.5)).child(deck::glyph(item)).into_any_element()
    }

    /// Each deck item's pill width, by its index: the icon, and its label as wide as its text,
    /// up to a limit past which it's cut short.
    pub(super) fn pill_widths(&self, window: &Window, cx: &App) -> Vec<f32> {
        let look = self.deck_look;
        let bare = look.tile + look.room * 2.0;
        if !look.labels {
            return vec![bare; self.deck.items.len() + 1];
        }
        let text = cx.text_system();
        let font = text.resolve_font(&gpui::font(cx.theme().font_family.clone()));
        let size = window.rem_size() * 0.875;
        // The items', then the Oryx pill's at its index (one past them).
        self.deck
            .items
            .iter()
            .map(|item| item.label.as_str())
            .chain([SEARCH_LABEL])
            .map(|label_text| {
                let label: f32 = label_text
                    .chars()
                    .map(|ch| text.advance(font, size, ch).map_or(f32::from(size) * 0.55, |a| f32::from(a.width)))
                    .sum();
                // The label ends on the centre of the pill's round end.
                look.room * 2.0 + look.tile + label.ceil().min(PILL_LABEL_MAX) + PILL_GAP / 2.0 + look.pill_round()
            })
            .collect()
    }

    pub(super) fn render_deck(&self, widths: &[f32], cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let rows = self.deck_rows();
        if rows.is_empty() {
            return None;
        }
        let theme = cx.theme().clone();
        let look = self.deck_look;
        let pad = look.pad;
        let outline = self.outline;
        // Pills further from the chosen tab fade, so the eye stays on it; at the panel's edge
        // they go on under the frame, into the shade along it, which is drawn over them.
        let width = |index: usize| widths.get(index).copied().unwrap_or(look.cell_height());
        let chosen_width = self.deck_rows().iter().flatten().find(|&&i| self.is_chosen(i)).map(|&i| width(i));
        // The chosen pill's row is always a loop, seen through the panel, its pills repeating to
        // fill it however wide it is: Tab lights the next pill on, the tab sliding to it, and
        // only once it would cross the margin (2 pills kept in view on the left, 2 and a share
        // of the third on the right) does the row slide under it instead, just enough. Round
        // past the last item it goes on to the first, the next pill along: the tab never jumps
        // back across the panel. Shift+Tab the same the other way.
        let room = outline.width - 2.0 - pad * 2.0;
        let rows = self.slide_rows(rows, &width, room);
        let place = |(row, cut, chosen): &DeckLine, at: usize| -> (Option<f32>, f32) {
            let length: f32 = row.iter().map(|&i| width(i)).sum();
            let before: f32 = row[..at].iter().map(|&i| width(i)).sum();
            let half = width(row[at]) / 2.0;
            if chosen.is_none() && length <= room + 0.5 {
                return (None, 1.0 + pad + ((room - length) / 2.0).max(0.0) + before + half);
            }
            (Some(-cut), 1.0 + pad + before + half - cut)
        };
        let tab_x = rows.iter().find_map(|line| Some(place(line, line.2?).1));
        self.deck_spots.tab_at.set(None);
        self.pinning.pin_spots.borrow_mut().clear();
        // Where a corner curves in beside the pills, they and the fade at the row's end stop
        // short of the curve; the chosen pill stands clear of it as it is.
        let inside = {
            let top = 1.0 + pad + PILL_GAP / 2.0;
            self.inside_shape(top, top + rows.len() as f32 * look.cell_height() - PILL_GAP, cx)
        };
        let rows = rows.into_iter().enumerate().map(|(row_index, laid)| {
            let mut line = div().id(("deck-row", row_index)).w_full().flex().flex_row().px(px(pad));
            let scrolled = self.deck_scrolls.get(row_index).map_or(0.0, |scroll| f32::from(scroll.offset().x));
            // Where the row's cells start in the panel, and its middle's height there: a row
            // shorter than the deck sits in its middle. The chosen item's row slides as
            // `place` says.
            // Where each pill starts along the row, and the row's whole length.
            let row = laid.0.clone();
            let mut lefts = Vec::with_capacity(row.len());
            let mut length = 0.0;
            for &index in &row {
                lefts.push(length);
                length += width(index);
            }
            let chosen_at = laid.2;
            let shift = chosen_at.and_then(|at| place(&laid, at).0);
            // The chosen item's row is slid by hand, exactly to where the tab is; a scroll
            // there would clamp it at the row's ends and part the pills from the tab.
            line = match (shift, self.deck_scrolls.get(row_index)) {
                (None, Some(scroll)) => line.overflow_x_scroll().track_scroll(scroll),
                (None, None) => line.overflow_x_scroll(),
                (Some(_), _) => line.overflow_hidden(),
            };
            let start = match shift {
                Some(shift) => 1.0 + pad + shift,
                None => 1.0 + pad + ((room - length) / 2.0).max(0.0) + scrolled,
            };
            let middle = 1.0 + pad + (row_index as f32 + 0.5) * look.cell_height();
            // A row shorter than the deck sits in its middle; a longer one scrolls.
            let cells = div().flex_none().flex().flex_row();
            let cells = match shift {
                Some(shift) => cells.ml(px(shift)),
                None => cells.mx_auto(),
            };
            let cells = cells.children(row.into_iter().enumerate().map(|(at, index)| {
                let cell = width(index);
                let spot = PillSpot {
                    index,
                    chosen: chosen_at == Some(at),
                    away: chosen_at.map(|chosen| at.abs_diff(chosen)),
                    centre: (start + lefts[at] + cell / 2.0, middle),
                    width: cell,
                    // Where this pill (this copy of it, round the loop) starts in its row.
                    copy_x: chosen_at.is_some().then_some(start - 1.0 - pad + lefts[at]),
                };
                self.deck_pill(&spot, tab_x, inside, &theme, cx)
            }));
            line.child(cells)
        });
        Some(
            div()
                .id("deck")
                .flex_none()
                .w_full()
                .py(px(pad))
                .relative()
                .child(div().w_full().flex().flex_col().children(rows))
                // The row fades away into the strip at each end, where the frame ends.
                .children([90.0, 270.0].map(|angle| {
                    let strip = deck_strip(cx);
                    let fade = gpui::linear_gradient(
                        angle,
                        gpui::linear_color_stop(strip, 0.0),
                        gpui::linear_color_stop(strip.opacity(0.0), 1.0),
                    );
                    // Not over the chosen tab, which stands at the left end on a round corner.
                    let room = match tab_x {
                        Some(tab_x) if angle < 180.0 => (tab_x - chosen_width.unwrap_or(0.0) / 2.0).max(0.0),
                        _ => f32::MAX,
                    };
                    // From the border's inner edge where the shape's side is clear of its
                    // corners, the same line the pills are cut at: no sliver of a pill shows
                    // between the fade and the border, and the border stays whole.
                    let (left, right) = (inside.0 - outline.left, outline.left + outline.width - inside.1);
                    // Only as tall as the pills: higher up a corner curves in further.
                    let side = div()
                        .absolute()
                        .top(px(pad + PILL_GAP / 2.0))
                        .bottom(px(pad + PILL_GAP / 2.0))
                        .w(px((look.cell_height() * ROW_FADE).min(room - left).max(0.0)))
                        .bg(fade);
                    if angle < 180.0 { side.left(px(left)) } else { side.right(px(right)) }
                }))
                .children(wheel_catcher(cx, Wheel::Deck))
                .into_any_element(),
        )
    }

    /// Lays the deck's rows out: the chosen pill's row slides as `deck_row::lay` says, the
    /// others start at their first pill.
    pub(super) fn slide_rows(&self, rows: Vec<Vec<usize>>, width: &impl Fn(usize) -> f32, room: f32) -> Vec<DeckLine> {
        let mut view = self.deck_spots.deck_view.get();
        let mut slid = 0.0;
        let tab_was = self.deck_spots.deck_tab_x.get();
        let mut tab_now = None;
        let rows: Vec<DeckLine> = rows
            .into_iter()
            .map(|row| {
                let Some(at) = row.iter().position(|&i| self.is_chosen(i)) else {
                    return (row, 0.0, None);
                };
                let widths: Vec<f32> = row.iter().map(|&i| width(i)).collect();
                let Some(laid) = oryx_win::deck_row::lay(&widths, at, view, tab_was, room, ROW_PEEK) else {
                    return (row, 0.0, None);
                };
                view = laid.view;
                slid = laid.slid;
                tab_now = Some(laid.x);
                let (laid, cut, chosen) = (laid.pills.iter().map(|&k| row[k]).collect(), laid.cut, laid.chosen);
                (laid, cut, chosen)
            })
            .collect();
        self.deck_spots.deck_view.set(view);
        self.deck_spots.deck_slid.set(slid);
        self.deck_spots.deck_tab_x.set(tab_now);
        rows
    }

    /// One pill on the deck: faded by how far it is from the tab, cut where a corner curves in,
    /// and noting where the chosen and pinned pills are.
    pub(super) fn deck_pill(
        &self,
        spot: &PillSpot,
        tab_x: Option<f32>,
        inside: (f32, f32),
        theme: &gpui_component::Theme,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let look = self.deck_look;
        let outline = self.outline;
        // None for the Oryx pill.
        let item = self.deck.items.get(spot.index);
        let centre = spot.centre;
        let half = spot.width / 2.0 - PILL_GAP / 2.0;
        let top = centre.1 - look.cell_height() / 2.0 + PILL_GAP / 2.0;
        if spot.chosen {
            self.deck_spots.tab_at.set(Some((centre.0 - half, centre.0 + half, top)));
        } else if item.is_some_and(|item| self.pinning.pins.contains_key(&item.id)) {
            self.pinning.pin_spots.borrow_mut().push((centre.0 - half, centre.0 + half, top));
        }
        let near_tab = tab_x.map_or(1.0, |tab_x| {
            // Pills away from the tab: counted along its row, else by how far off.
            let away = match spot.away {
                Some(away) => (away.max(1) - 1) as f32,
                None => ((centre.0 - tab_x).abs() / look.cell_height()).round().max(1.0) - 1.0,
            };
            (1.0 - PILL_FADE_STEP * away).max(PILL_FADE_LEAST)
        });
        let shown = if spot.chosen { 1.0 } else { near_tab };
        // Cut well inside where the end fades start: a fade's first screen pixels are
        // only partly covered, and so is a pill's last one at its cut, and where the
        // two met a pill showed through as a thin line.
        let cut = (inside.0 + FADE_CLEAR, inside.1 - FADE_CLEAR);
        let clear =
            spot.chosen || (outline.left + centre.0 - half >= cut.0 && outline.left + centre.0 + half <= cut.1);
        let (index, copy_x) = (spot.index, spot.copy_x);
        let cell = self
            .pill_face(item, spot, shown, theme, cx)
            .when(shown > 0.05, |cell| Self::pill_clicks(cell, index, copy_x, cx));
        if clear {
            cell.into_any_element()
        } else {
            crate::win::shape::between(cut.0, cut.1, cell).into_any_element()
        }
    }

    /// A pill: the icon, its label to the right; the chosen one is the tab's top, filled by the
    /// tab.
    pub(super) fn pill_face(
        &self,
        item: Option<&DeckItem>,
        spot: &PillSpot,
        shown: f32,
        theme: &gpui_component::Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let look = self.deck_look;
        let labels = look.labels;
        let pill = crate::win::shape::fill(
            [look.pill_round(); 4],
            look.smoothing,
            if spot.chosen { gpui::transparent_black() } else { theme.secondary },
        );
        div()
            .id(("deck", spot.index))
            .opacity(shown)
            .relative()
            .w(px(spot.width))
            .h(px(look.cell_height()))
            .flex_none()
            .p(px(PILL_GAP / 2.0))
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(look.room))
                    .px(px(look.room - PILL_GAP / 2.0))
                    .child(pill)
                    .child(match item {
                        Some(item) => self.item_icon(item, look.tile, look.tile_round(), cx),
                        None => search_icon(look.tile),
                    })
                    .when(labels, |this| {
                        let label = item.map_or(SEARCH_LABEL.to_string(), |item| item.label.clone());
                        this.child(div().flex_1().min_w_0().text_sm().truncate().child(label))
                    }),
            )
            .when(!labels, |cell| {
                let label = SharedString::from(item.map_or(SEARCH_LABEL.to_string(), |item| item.label.clone()));
                cell.tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(label.clone()).build(window, cx))
            })
    }

    /// A pill's clicks: left picks it, right pins the chosen one or edits another.
    pub(super) fn pill_clicks(
        cell: gpui::Stateful<gpui::Div>,
        index: usize,
        copy_x: Option<f32>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        cell.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                // The tab goes to the copy clicked, not another round the loop.
                if copy_x.is_some() {
                    this.deck_spots.deck_tab_x.set(copy_x);
                }
                if index == this.search_index() {
                    this.click_search(window, cx);
                } else {
                    this.click_item(index, window, cx);
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, _, window, cx| {
                // On the chosen pill it pins it, as the chip's did; elsewhere it
                // edits the item.
                if index == this.search_index() {
                    // The Oryx pill isn't an item: nothing to pin or edit.
                } else if this.chip.as_ref() == Some(&this.deck.items[index].id) {
                    this.toggle_chip_pin(cx);
                } else {
                    this.edit_item(index, window, cx);
                }
            }),
        )
    }
}

/// The Oryx pill's icon, `size` DIPs square: Oryx's own, which is its own tile.
pub(super) fn search_icon(size: f32) -> gpui::AnyElement {
    static IMAGE: std::sync::OnceLock<Arc<gpui::Image>> = std::sync::OnceLock::new();
    let image = IMAGE.get_or_init(|| Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, SEARCH_ICON.to_vec())));
    div().size(px(size)).flex_none().child(img(image.clone()).size(px(size))).into_any_element()
}

/// An icon with a small badge on its bottom-right corner, like an Ask item's model version.
pub fn badged(icon: gpui::AnyElement, text: String, size: f32, cx: &App) -> gpui::AnyElement {
    let theme = cx.theme();
    div()
        .relative()
        .flex_none()
        .child(icon)
        .child(
            div()
                .absolute()
                .bottom(px(-3.0))
                .right(px(-6.0))
                .px(px(3.0))
                .rounded(px(4.0))
                .bg(theme.primary)
                .text_color(theme.primary_foreground)
                .text_size(px((size * 0.3).max(8.0)))
                .line_height(px((size * 0.4).max(10.0)))
                .child(text),
        )
        .into_any_element()
}

/// An icon with a pin on its top-right corner: a pinned item, kept as it was left.
pub(super) fn pin_badged(icon: gpui::AnyElement, size: f32, cx: &App) -> gpui::AnyElement {
    let theme = cx.theme();
    let badge = (size * 0.42).max(12.0);
    div()
        .relative()
        .flex_none()
        .child(icon)
        .child(
            div()
                .absolute()
                .top(px(-badge * 0.3))
                .right(px(-badge * 0.3))
                .size(px(badge))
                .rounded_full()
                .bg(theme.background)
                .border_1()
                .border_color(theme.border)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(badge * 0.62))
                .line_height(px(badge))
                .child("📌"),
        )
        .into_any_element()
}
