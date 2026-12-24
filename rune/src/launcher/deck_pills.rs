//! The deck: the chip, Tab, clicks on pills and pinning.

use super::*;

impl State {
    /// The deck from the settings; a settings file without one gets the default deck, saved once
    /// the app list is known.
    pub(super) fn load_deck(&mut self) {
        self.look = DeckLook::from(&self.store.config);
        match self.store.config.deck() {
            Some(deck) => self.deck = deck,
            None => {
                self.deck = deck::default_deck(|name| self.catalog.by_name(name).map(|app| app.id.clone()));
                if self.apps.loaded() {
                    let deck = self.deck.clone();
                    self.store.update(|config| config.set_deck(&deck));
                }
            }
        }
        self.forget_removed();
        self.load_site_icons();
    }

    /// Lets go of items taken off the deck: their pins and pages, and the chip with what it shows.
    fn forget_removed(&mut self) {
        let items = &self.deck.items;
        let gone = |id: &String| !items.iter().any(|item| &item.id == id);
        let pins: Vec<String> = self.pins.keys().filter(|id| gone(id)).cloned().collect();
        let chip_gone = self.chip.as_ref().is_some_and(gone);
        for id in pins {
            self.pins.remove(&id);
            page::unload(&id);
        }
        if chip_gone {
            self.chip = None;
            self.pinned = false;
            self.reply = None;
            self.close_page();
        }
    }

    pub(super) fn load_site_icons(&mut self) {
        let config = &self.store.config;
        let hosts: Vec<String> = self
            .deck
            .items
            .iter()
            .filter_map(|item| {
                deck::site_host(item).or_else(|| ai::ask_badge(item, config).map(|(h, _)| h.to_string()))
            })
            .collect();
        for host in hosts {
            if !self.site_asked.insert(host.clone()) {
                continue;
            }
            let Some(me) = self.me.clone() else {
                self.site_asked.remove(&host);
                continue;
            };
            std::thread::spawn(move || {
                let Some((pixels, tint)) = suggest::site_icon(&host).and_then(|bytes| png_pixels(&bytes)) else {
                    return;
                };
                me.update(move |s, _| {
                    s.tints.clear();
                    s.icon_tints.insert(format!("site:{host}"), tint);
                    s.site_icons.insert(host, pixels);
                });
            });
        }
    }

    // ---- results ------------------------------------------------------------------------------

    pub fn chip_item(&self) -> Option<&DeckItem> {
        let id = self.chip.as_ref()?;
        self.deck.items.iter().find(|item| &item.id == id)
    }

    pub fn search_index(&self) -> usize {
        self.deck.items.len()
    }

    pub fn is_chosen(&self, index: usize) -> bool {
        match self.deck.items.get(index) {
            Some(item) => self.chip.as_ref() == Some(&item.id),
            None => index == self.search_index() && self.chip.is_none(),
        }
    }

    /// The deck's rows that have items, as item indexes, the Oryx pill first.
    pub fn deck_rows(&self) -> Vec<Vec<usize>> {
        let mut rows: Vec<Vec<usize>> = self.deck.rows().into_iter().filter(|row| !row.is_empty()).collect();
        match rows.first_mut() {
            Some(first) => first.insert(0, self.search_index()),
            None => rows.push(vec![self.search_index()]),
        }
        rows
    }

    /// Ctrl+D: adds the highlighted app to the deck, or takes it off.
    pub(super) fn toggle_deck(&mut self) {
        let Some(row) = self.highlighted() else { return };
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
        self.store.update(|config| config.set_deck(&deck));
        self.status(message);
    }

    // ---- the deck --------------------------------------------------------------------------------

    pub fn set_chip(&mut self, chip: Option<String>) {
        let changed = chip != self.chip;
        if changed && self.pinned {
            self.stash_pin();
        }
        if changed {
            self.pulse_at = Some(Instant::now());
            let tint = chip.as_ref().and_then(|id| self.tint_of(id));
            self.shared.stir(Stir::Switched(!self.cycled_back, tint));
            // The click, on the pill's own note of the tune.
            let count = self.deck.items.len();
            let index = chip.as_ref().and_then(|id| self.deck.items.iter().position(|item| &item.id == id));
            let liquid = self.store.config.goo_physics();
            let physics = liquid.body.physics;
            let now = self.sound_epoch.elapsed().as_millis() as i64;
            self.sound.switch(index.unwrap_or(0), count, 1.0, None, physics, now);
            let every = self.store.config.page_popup();
            let typed = !self.text().is_empty();
            let next = chip.as_ref().and_then(|id| self.deck.items.iter().find(|item| &item.id == id));
            let pops = next.is_some_and(|item| item.opens_in_popup(every) || item.kind() == Some(ItemKind::Ask));
            if !(typed && pops) {
                self.reply = None;
                self.close_page();
            }
        }
        self.chip = chip;
        self.pinned = self.chip.as_ref().is_some_and(|id| self.pins.contains_key(id));
        if changed && self.pinned {
            self.unstash_pin();
        }
        self.query.focused = true;
        self.refresh();
    }

    /// Pins the chip, or unpins it (a right-click on its pill). Unpinned, what it kept goes
    /// once another item takes the chip, as for any item.
    pub fn toggle_chip_pin(&mut self) {
        let Some(id) = self.chip.clone() else { return };
        self.pinned = !self.pinned;
        if self.pinned {
            self.pins.insert(id, Pin { text: String::new(), reply: None, page: None });
        } else {
            self.pins.remove(&id);
            page::unload(&id);
        }
        self.save_pin();
    }

    /// Puts what the pinned chip shows aside as another item takes the chip: its text, its
    /// answer if finished, and its page, kept loaded out of sight. The input starts empty for
    /// the next item.
    pub(super) fn stash_pin(&mut self) {
        let Some(id) = self.chip.clone() else { return };
        let text = self.query.text.clone();
        // An answer still coming is asked again on the way back.
        let reply = self.reply.take().filter(|reply| reply.done);
        let page = self.page.take();
        if page.is_some() {
            self.page_placed = None;
            page::park(&id);
        }
        self.pins.insert(id, Pin { text, reply, page });
        // Saved before the input empties, as the settings take the chosen item's text from there.
        self.save_pin();
        self.set_text("");
        self.typed_len = 0;
    }

    /// Brings back what a pinned item kept, now it has the chip again.
    pub(super) fn unstash_pin(&mut self) {
        let Some(id) = self.chip.clone() else { return };
        let Some(pin) = self.pins.get_mut(&id) else { return };
        let (text, reply, kept) = (pin.text.clone(), pin.reply.take(), pin.page.take());
        // What the item before it showed goes, unless this one's own text is about to replace it.
        if reply.is_some() || kept.is_some() || text.trim().is_empty() {
            self.close_page();
            self.reply = reply;
        }
        if let Some(kept) = kept {
            self.reply = None;
            self.page = Some(kept);
            self.page_placed = None;
            page::unpark(&id, self.page_events());
        }
        self.set_text(&text);
        self.typed_len = text.chars().count();
    }

    /// Keeps the pinned items and their text in the settings, and which one has the chip.
    pub(super) fn save_pin(&mut self) {
        let text = self.query.text.clone();
        let mut pins: Vec<(String, String)> = self
            .pins
            .iter()
            .map(|(id, pin)| {
                let text = if self.chip.as_ref() == Some(id) { text.clone() } else { pin.text.clone() };
                (id.clone(), text)
            })
            .collect();
        pins.sort();
        let shown = self.chip.clone().filter(|_| self.pinned).map(|id| (id, text));
        let config = &self.store.config;
        if config.pinned_chips() != pins || config.pinned_chip() != shown {
            self.store.update(|config| {
                config.set_pinned_chips(&pins);
                config.set_pinned_chip(shown.as_ref().map(|(id, text)| (id.as_str(), text.as_str())));
            });
        }
    }

    /// After a restart, puts the pinned items back with their text, and the one that had the
    /// chip back in it, showing its page or answer again.
    pub(super) fn restore_pin(&mut self, tx: &mut Tx) {
        // Settings that don't read have no pins to put back, and the next save would forget them.
        if !self.apps.loaded() || !self.store.readable() || std::mem::replace(&mut self.pin_restored, true) {
            return;
        }
        let config = &self.store.config;
        let mut pins = config.pinned_chips();
        let shown = config.pinned_chip();
        // Pinned before items had pins of their own.
        if let Some(shown) = shown.clone().filter(|shown| !pins.iter().any(|(id, _)| *id == shown.0)) {
            pins.push(shown);
        }
        for (id, text) in pins {
            if self.deck.items.iter().any(|item| item.id == id) {
                self.pins.insert(id, Pin { text, reply: None, page: None });
            }
        }
        if let Some((id, _)) = shown.filter(|(id, _)| self.pins.contains_key(id)) {
            self.set_chip(Some(id));
            self.preview_chip(tx);
        }
        self.save_pin();
    }

    /// The Oryx pill clicked: the text goes to Oryx's own search again.
    pub fn click_search(&mut self) {
        if self.chip.is_some() {
            self.cycled_back = true;
            self.set_chip(None);
        }
    }

    pub fn click_item(&mut self, index: usize, tx: &mut Tx) {
        let Some(item) = self.deck.items.get(index).cloned() else { return self.click_search() };
        let text = self.text();
        let same = self.chip.as_ref() == Some(&item.id);
        if !self.apps.loaded() {
            return self.status("Still reading the app list, try again in a moment");
        }
        let popup = item.opens_in_popup(self.store.config.page_popup());
        let ask = item.kind() == Some(ItemKind::Ask);
        if !text.is_empty() && (popup || ask) && !(same && (self.page.is_some() || self.reply.is_some())) {
            if !same {
                self.cycled_back = self.chosen_index().is_some_and(|i| i > index);
                // A pinned item keeps its text: the next one starts empty, or with its own.
                let carried = !self.pinned;
                let kept = self.pins.get(&item.id).is_some_and(|pin| pin.reply.is_some() || pin.page.is_some());
                self.set_chip(Some(item.id.clone()));
                if kept {
                    return;
                }
                if self.text().is_empty() {
                    if !carried {
                        return;
                    }
                    self.set_text(&text);
                    self.typed_len = text.chars().count();
                }
            }
            let text = self.text();
            if ask {
                self.ask(item, text);
            } else {
                self.run_item(item, text, tx);
            }
        } else if same || !item.takes_text() || (self.chip.is_none() && !text.is_empty()) {
            self.run_item(item, text, tx);
        } else {
            self.cycled_back = self.chosen_index().is_some_and(|i| i > index);
            self.set_chip(Some(item.id));
        }
    }

    pub(super) fn chosen_index(&self) -> Option<usize> {
        let id = self.chip.as_ref()?;
        self.deck.items.iter().position(|item| &item.id == id)
    }

    pub(super) fn click_nth(&mut self, n: usize, tx: &mut Tx) {
        if let Some(&index) = self.deck.ordered().get(n) {
            self.click_item(index, tx);
        }
    }

    /// Tab and Shift+Tab: the text goes to the next or previous deck item.
    pub(super) fn cycle(&mut self, forward: bool, tx: &mut Tx) {
        let next = self.deck.cycle(self.chosen_index(), forward).map(|i| self.deck.items[i].id.clone());
        self.cycled_back = !forward;
        self.set_chip(next);
        self.preview_chip(tx);
    }

    /// The page a website item opens for a text.
    pub(super) fn page_url(&self, item: &DeckItem, text: &str) -> Option<String> {
        let amazon = handoff::amazon_domain(self.store.config.amazon());
        deck::link_target(&item.template.replace("{amazon}", &amazon), text)
    }

    /// Shows what the chosen item gives for the text typed: a website's page at once, an
    /// assistant's answer once Tab rests on it a moment.
    pub(super) fn preview_chip(&mut self, tx: &mut Tx) {
        let query = self.text();
        let (every, delay) = (self.store.config.page_popup(), self.store.config.ask_delay());
        self.waits.retain(|(_, w)| !matches!(w, Wait::Page(..) | Wait::Ask(..)));
        if query.is_empty() {
            return;
        }
        if let Some(item) = self.chip_item().filter(|item| item.opens_in_popup(every)).cloned() {
            let url = self.page_url(&item, &query);
            if url.is_some_and(|url| self.page.as_ref().is_none_or(|(shown, _)| *shown != url)) {
                self.run_item(item, query, tx);
            }
            return;
        }
        if let Some(item) = self.chip_item().filter(|item| item.kind() == Some(ItemKind::Ask)).cloned() {
            self.wait(Duration::from_millis(delay), Wait::Ask(item.id, query));
        }
    }
}
