//! Laying the launcher out: the panel's and popup's heights, the deck's rows and pills, the window's cut and the side buttons' places.

use super::*;

impl State {
    /// How round the panels' corners are now: as a corner is being dragged, or as set.
    pub fn corner_radius(&self) -> f32 {
        let config = &self.store.config;
        match self.rounding {
            Some(now) => now,
            None if config.bevel_corners() => config.panel_radius(),
            None => self.look.pill_round() + WELL_INSET,
        }
    }

    /// The deck's height above the input, with its padding; nothing without a deck.
    pub fn deck_height(&self) -> f32 {
        if self.deck.items.is_empty() {
            return 0.0;
        }
        self.deck_rows().len() as f32 * self.look.cell_height() + DECK_PADDING * 2.0
    }

    /// The answer card's height now; nothing until it has something to show.
    pub fn card_height(&self) -> f32 {
        if !self.card_shows() {
            return 0.0;
        }
        let Some(card) = &self.card else { return 0.0 };
        let sources = if card.passages.is_empty() { 0.0 } else { CARD_SOURCES_HEIGHT };
        let answer = if card.phase == CardPhase::Waiting || !card.text.is_empty() {
            text_height(&card.text).max(CARD_ANSWER_HEIGHT)
        } else {
            0.0
        };
        if sources + answer == 0.0 { 0.0 } else { sources + answer + STATUS_HEIGHT + LIST_PADDING }
    }

    /// Whether a popup shows under the panel, or is about to: an answer, a page, or the card.
    pub fn popup_open(&self) -> bool {
        self.page.is_some() || self.reply.is_some() || self.card_height() > 0.0
    }

    /// The input row's height: the prompt's lines, or the room the split gives it beside a
    /// popup.
    pub(super) fn input_row(&self) -> f32 {
        self.prompt_rows().row(PROMPT)
    }

    pub(super) fn prompt_rows(&self) -> oryx_win::prompt::Rows {
        oryx_win::prompt::Rows {
            extra: self.input_extra,
            split: self.split,
            raised: self.input_raised,
            lag: self.input_lag,
        }
    }

    /// The prompt's lines as wrapped in its field: each one's text, at most `INPUT_LINES`.
    pub(super) fn prompt_lines(&self, width: f32) -> Vec<std::ops::Range<usize>> {
        let text = &self.query.text;
        if let Some((was, at, lines)) = &*self.prompt_cache.borrow()
            && was == text
            && *at == width
        {
            return lines.clone();
        }
        let lines = wrap_prompt(text, width);
        *self.prompt_cache.borrow_mut() = Some((text.clone(), width, lines.clone()));
        lines
    }

    /// The prompt field's width, as last laid out.
    pub(super) fn field_width(&self) -> f32 {
        (self.geo.width - self.geo.row_pad.0 - self.geo.row_pad.1).max(10.0)
    }

    /// How much taller than one line's the prompt's lines want the input row.
    pub(super) fn prompt_wanted(&self) -> f32 {
        if !self.store.config.wrap_prompts() || self.query.text.is_empty() || self.geo.width <= 0.0 {
            return 0.0;
        }
        (self.prompt_lines(self.field_width()).len() - 1) as f32 * INPUT_LINE
    }

    /// Gives the input row the room the prompt's text wants in the frame about to be drawn, as
    /// the GPUI Oryx's `follow_prompt`, so the line being typed stays where it is: the
    /// launcher's top goes up by a new line's height and the deck lags as much, sliding up from
    /// where it was, up to the push zone's line near the screen's top; past it the row holds and
    /// the earlier lines go on up under the deck. Beside a popup the row grows the same way and
    /// the popup keeps its size.
    pub(super) fn follow_prompt(&mut self) {
        use oryx_win::prompt::Rows;
        if let Some((from, since)) = self.lag_from {
            self.input_lag = Rows::slide(from, since.elapsed().as_secs_f32(), INPUT_SLIDE);
            if self.input_lag <= 0.0 {
                self.lag_from = None;
            }
        }
        let mut rows = self.prompt_rows();
        let splitting = matches!(self.grip, Some(Grip::Split { .. }));
        if self.popup_open() {
            rows.open_split(PROMPT);
        } else if !splitting {
            rows.close_split(PROMPT);
        }
        let wanted = self.prompt_wanted();
        let grew = wanted > self.input_wanted + 0.5;
        self.input_wanted = wanted;
        let grow = wanted - rows.room(PROMPT);
        if !self.out || self.grip.is_some() || (rows.split > 0.0 && !grew) || grow.abs() <= 0.5 {
            self.input_capped = grow > 0.5;
        } else {
            let spot = (self.hwnd != 0).then(|| reveal::spot(self.hwnd())).flatten();
            let zone = spot.map(|spot| spot.work_height * self.store.config.push_zone() as f32 / 100.0);
            // Up to the push zone's line, and never past the window's own top.
            let above = zone.map_or(0.0, |zone| {
                (self.frame_top - (zone - reveal::MARGIN_TOP)).min(self.frame_top - self.frame).max(0.0)
            });
            let lag = rows.lag;
            let followed = rows.follow(wanted, above, PROMPT);
            self.input_capped = followed.capped;
            if followed.up != 0.0 {
                self.frame_top -= followed.up;
                if let (Some(spot), Some(zone)) = (spot, zone) {
                    self.max_height = reveal::max_height_for(self.frame_top, spot.work_height, zone);
                }
            }
            if rows.lag != lag {
                self.lag_from = (rows.lag > 0.0).then(|| (rows.lag, std::time::Instant::now()));
            }
        }
        // Each change of the row's room, to tell from the log how a new line was followed.
        let was = (self.input_extra, self.split, self.input_raised, self.input_capped);
        (self.input_extra, self.split, self.input_raised, self.input_lag) =
            (rows.extra, rows.split, rows.raised, rows.lag);
        if was != (rows.extra, rows.split, rows.raised, self.input_capped) || grew {
            crate::log::line(&format!(
                "prompt: wants {wanted}: row +{} split {} raised {} lag {} top {} window {} capped {}",
                rows.extra, rows.split, rows.raised, rows.lag, self.frame_top, self.frame, self.input_capped
            ));
        }
    }

    /// The main panel's height: the deck, the input and the results.
    pub fn panel_height(&self) -> f32 {
        let mut height = self.input_row();
        let lines = if self.reply.is_some() || self.page.is_some() {
            0
        } else if self.hint.is_some() {
            1
        } else {
            self.rows.len()
        };
        if lines > 0 {
            height += lines as f32 * ROW_HEIGHT + LIST_PADDING * 2.0;
        }
        height += self.deck_height();
        if self.status.is_some() {
            height += STATUS_HEIGHT;
        }
        height
    }

    /// The answer's height with its handle; nothing without one.
    pub fn answer_height(&self) -> f32 {
        let room = (self.max_height - reveal::MARGIN_TOP - reveal::MARGIN_BOTTOM - self.panel_height()).max(ANSWER_MIN);
        let natural = if self.page.is_some() {
            room
        } else {
            match &self.reply {
                Some(reply) if !reply.text.is_empty() || reply.error.is_some() => {
                    let text = reply.error.as_deref().unwrap_or(&reply.text);
                    let sources = reply.sources.as_ref().map_or(0, |s| s.len()) as f32;
                    let sources = if reply.done && sources > 0.0 { 30.0 + sources * 22.0 } else { 0.0 };
                    text_height(text) + sources + 24.0 + STATUS_HEIGHT
                }
                Some(_) => 0.0,
                None => self.card_height(),
            }
        };
        if natural <= 0.0 {
            return 0.0;
        }
        let wanted = if self.answer_size > 0.0 { self.answer_size } else { natural };
        wanted.clamp(ANSWER_MIN, room) + HANDLE_HEIGHT
    }

    /// The height the launcher wants for what it shows now.
    pub fn desired_height(&self) -> f32 {
        (reveal::MARGIN_TOP + self.panel_height() + self.answer_height() + reveal::MARGIN_BOTTOM).min(self.max_height)
    }

    /// A deck item's pill width: the icon, and its label as wide as its text up to a limit.
    pub(super) fn pill_width(&self, index: usize) -> f32 {
        let look = self.look;
        let bare = look.tile + look.room * 2.0;
        if !look.labels {
            return bare;
        }
        let label = crate::words::text_width(&self.pill_label(index), SMALL.size).ceil().min(PILL_LABEL_MAX);
        look.room * 2.0 + look.tile + label + PILL_GAP / 2.0 + look.pill_round()
    }

    /// Lays the launcher out for this frame (see `Geo`), hands the goo its frame and the window
    /// its cut, and puts the page view in its place.
    pub fn lay_out(&mut self) {
        let config = self.store.config.clone();
        reveal::set_gaps(&config);
        let stick_out = config.stay_open() == StayOpen::Always || config.open_button();
        reveal::set_stick_out(stick_out.then(|| config.esc_stick_out()));
        let margin = reveal::margin();
        let spot = (self.hwnd != 0).then(|| reveal::spot(self.hwnd())).flatten();
        let window_w = spot.map_or(self.panel_width + margin * 2.0, |spot| spot.width);
        let width = (window_w - margin * 2.0).max(1.0);
        // The prompt's lines, and beside a popup the split's room under them for its bar.
        self.follow_prompt();
        let split = self.split > 0.0;
        let split_room = if split { SPLIT_ROOM } else { 0.0 };
        // While the deck slides up to a new line it's drawn that much lower, the input row as
        // much shorter, so the line being typed stays put.
        let lag = self.input_lag;
        let deck = self.deck_height();
        let room = self.max_height - reveal::MARGIN_TOP - reveal::MARGIN_BOTTOM;
        let full = self.panel_height().min(room);
        let answer = self.answer_height();
        let desired = self.desired_height();
        let popup = if answer > 0.0 {
            (desired - reveal::MARGIN_TOP - reveal::MARGIN_BOTTOM - full - HANDLE_HEIGHT).max(0.0)
        } else {
            0.0
        };
        let whole = (full - lag).max(1.0);
        let root = self.frame_top - self.frame;
        let (left, top) = (margin, root + reveal::MARGIN_TOP + lag);
        let radius = self.corner_radius();
        let smoothing = config.panel_smoothing();
        let popup_open = self.popup_open();
        let height = if popup > 0.0 { whole + popup } else { whole };
        let round = radius.min(width.min(height) / 2.0).max(0.0);
        let radii = if popup > 0.0 || !popup_open { [radius; 4] } else { [radius, radius, 0.0, 0.0] };
        let local = placed(width, height, radii, smoothing, 24, (0.0, 0.0));
        let input_row = self.input_row() - lag;
        // Where the side buttons go: one input row tall, ending where the input's frame does.
        let button_top = deck + input_row - INPUT_HEIGHT - if split { SPLIT_ROOM - 1.0 } else { WELL_INSET };
        let body_top = 1.0 + deck;
        let input_bottom = body_top + input_row;
        let well_top = if deck > 0.0 { body_top + PILL_GAP / 2.0 - DECK_PADDING } else { body_top + WELL_INSET };
        let well_bottom = input_bottom - if split { SPLIT_ROOM } else { WELL_INSET + 1.0 };
        let lift =
            ((body_top + WELL_INSET - well_top + if split { 0.0 } else { 1.0 }) / 2.0).floor().clamp(0.0, INPUT_PAD);
        let decked = self.lay_deck(&local, width, (left, top), deck);
        let (marks, grips) = corner_grips(&local, (width, height), config.bevel_corners(), (left, top));
        let outline = (width, height, round, smoothing);
        let (esc, open) = side_buttons(&config, outline, button_top, margin, popup_open, (left, top));
        let status = if self.status.is_some() { STATUS_HEIGHT } else { 0.0 };
        let geo = Geo {
            scale: self.scale.max(0.5),
            root,
            left,
            top,
            width,
            panel: whole,
            popup,
            answer,
            desired,
            radius,
            smoothing,
            radii,
            shape: local.iter().map(|&(x, y)| (x + left, y + top)).collect(),
            deck,
            split,
            body_top,
            input_bottom,
            lift,
            field_extra: (input_row - INPUT_HEIGHT - split_room).max(0.0),
            row_pad: row_pads(&local, width, button_top),
            pills: decked.pills,
            tab: decked.tab,
            cut: decked.cut,
            fades: decked.fades,
            marks,
            grips,
            esc,
            open,
            list: (top + input_bottom, (whole - 1.0 - status - input_bottom).max(0.0)),
            match_round: (radius - LIST_PADDING - 1.0).clamp(4.0, ROW_HEIGHT / 2.0),
        };
        let palette = Palette::of(self);
        let rim = self.rim(&config, &palette, geo.tab.is_some(), (top + body_top, top + well_top), [left, top, left + width, top + height], round);
        let chosen = geo.pills.iter().find(|p| p.chosen).map(|p| p.index);
        let frame = crate::launcher::FrameAt {
            panel: [left, top, width],
            well: (well_top, well_bottom),
            pill: geo.tab,
            extra: input_row - INPUT_HEIGHT,
        };
        self.geo = geo;
        let (marks, caret) = self.shallow_marks(chosen);
        self.publish(frame, (marks, caret), rim, &palette);
        self.clip();
        self.place_page_view();
    }

    /// The input frame's rim: its line, the shade under the input and, with a tab, the shadow
    /// around it. `tops` are the shade's and the frame's tops in the window.
    pub(super) fn rim(
        &self,
        config: &oryx_win::config::Config,
        palette: &Palette,
        tab: bool,
        (shade_top, well_top): (f32, f32),
        panel: [f32; 4],
        round: f32,
    ) -> crate::frame::Rim {
        crate::frame::Rim {
            line: [palette.border.r, palette.border.g, palette.border.b, 1.0],
            shade: (
                shade_top,
                config.edge_shadow_depth().max(INPUT_SHADE),
                if self.input_capped { 1.0 } else { 0.4 },
            ),
            outer: if tab {
                (well_top, config.edge_shadow().max(0.2), config.edge_shadow_depth().min(TAB_SHADOW_MAX))
            } else {
                (0.0, 0.0, 0.0)
            },
            panel,
            panel_radius: round,
        }
    }

    /// The deck: the chosen pill's row a loop, slid just enough to keep it in view. `at` is the
    /// panel's top left in the window.
    pub(super) fn lay_deck(&mut self, local: &[Point], width: f32, at: (f32, f32), deck: f32) -> DeckLaid {
        let cell = self.look.cell_height();
        let sizes = DeckSizes {
            widths: (0..=self.deck.items.len()).map(|i| self.pill_width(i)).collect(),
            cell,
            room: width - 2.0 - DECK_PADDING * 2.0,
        };
        let rows = if self.deck.items.is_empty() { Vec::new() } else { self.deck_rows() };
        let chosen_width = rows.iter().flatten().find(|&&i| self.is_chosen(i)).map(|&i| sizes.w(i));
        let laid = self.slide_rows(rows, &sizes);
        let tab_x = laid.iter().find_map(|line| Some(sizes.place(line, line.2?).1));
        let pills_top = 1.0 + DECK_PADDING + PILL_GAP / 2.0;
        let inner = inside(local, width, pills_top, pills_top + laid.len() as f32 * cell - PILL_GAP);
        let (pills, tab) = self.place_pills(&laid, &sizes, tab_x, at);
        // The row fades away into the strip at each end, where the frame ends.
        let fades = if laid.is_empty() {
            [None, None]
        } else {
            let room_left = tab_x.map_or(f32::MAX, |tab_x| (tab_x - chosen_width.unwrap_or(0.0) / 2.0).max(0.0));
            deck_fades(cell, deck, (inner.0, width - inner.1), width, room_left, at)
        };
        DeckLaid { pills, tab, cut: (at.0 + inner.0 + FADE_CLEAR, at.0 + inner.1 - FADE_CLEAR), fades }
    }

    /// Slides the row with the chosen pill round its loop to keep it in view, remembering where
    /// it went; the other rows stay as they are.
    pub(super) fn slide_rows(&mut self, rows: Vec<Vec<usize>>, sizes: &DeckSizes) -> Vec<DeckLine> {
        let mut view = self.deck_view;
        let tab_was = self.deck_tab_x;
        let mut tab_now = None;
        let mut slid = 0.0;
        let laid = rows
            .into_iter()
            .map(|row| {
                let Some(at) = row.iter().position(|&i| self.is_chosen(i)) else { return (row, 0.0, None) };
                let ws: Vec<f32> = row.iter().map(|&i| sizes.w(i)).collect();
                let Some(l) = oryx_win::deck_row::lay(&ws, at, view, tab_was, sizes.room, ROW_PEEK) else {
                    return (row, 0.0, None);
                };
                view = l.view;
                slid = l.slid;
                tab_now = Some(l.x);
                (l.pills.iter().map(|&k| row[k]).collect(), l.cut, l.chosen)
            })
            .collect();
        self.deck_view = view;
        self.deck_tab_x = tab_now;
        self.slid += slid;
        laid
    }

    /// The deck's pills in the window, and the chosen one's box (left, right, top).
    pub(super) fn place_pills(
        &self,
        laid: &[DeckLine],
        sizes: &DeckSizes,
        tab_x: Option<f32>,
        (left, top): (f32, f32),
    ) -> (Vec<Pill>, Option<(f32, f32, f32)>) {
        let cell = sizes.cell;
        let mut pills = Vec::new();
        let mut tab = None;
        for (row_index, line) in laid.iter().enumerate() {
            let (row, _, chosen_at) = line;
            let mut lefts = Vec::with_capacity(row.len());
            let mut length = 0.0;
            for &index in row {
                lefts.push(length);
                length += sizes.w(index);
            }
            let start = match chosen_at.and_then(|at| sizes.place(line, at).0) {
                Some(shift) => 1.0 + DECK_PADDING + shift,
                None => 1.0 + DECK_PADDING + ((sizes.room - length) / 2.0).max(0.0),
            };
            let middle = 1.0 + DECK_PADDING + (row_index as f32 + 0.5) * cell;
            for (at, &index) in row.iter().enumerate() {
                let chosen = *chosen_at == Some(at);
                let w = sizes.w(index);
                let centre = start + lefts[at] + w / 2.0;
                let half = w / 2.0 - PILL_GAP / 2.0;
                let ptop = middle - cell / 2.0 + PILL_GAP / 2.0;
                if chosen {
                    tab = Some((left + centre - half, left + centre + half, top + ptop));
                }
                let near_tab = tab_x.map_or(1.0, |tab_x| {
                    let away = match chosen_at {
                        Some(c) => (at.abs_diff(*c).max(1) - 1) as f32,
                        None => ((centre - tab_x).abs() / cell).round().max(1.0) - 1.0,
                    };
                    (1.0 - PILL_FADE_STEP * away).max(PILL_FADE_LEAST)
                });
                pills.push(Pill {
                    index,
                    x: left + centre - half,
                    y: top + ptop,
                    w: half * 2.0,
                    h: cell - PILL_GAP,
                    chosen,
                    shown: if chosen { 1.0 } else { near_tab },
                    copy_x: chosen_at.is_some().then_some(start - 1.0 - DECK_PADDING + lefts[at]),
                });
            }
        }
        (pills, tab)
    }

    /// Cuts the window to the panels' shapes, keeping the side buttons and the launcher's box.
    pub(super) fn clip(&mut self) {
        if self.hwnd == 0 || self.booting.is_some() {
            return;
        }
        let g = &self.geo;
        let mut parts = vec![reveal::Clipped {
            left: g.left,
            top: g.top,
            width: g.width,
            height: g.panel,
            outline: shape::band(&g.shape, g.top, g.top + g.panel),
        }];
        if g.popup > 0.0 {
            let from = g.top + g.panel;
            parts.push(reveal::Clipped {
                left: g.left,
                top: from,
                width: g.width,
                height: g.popup,
                outline: shape::band(&g.shape, from, g.top + g.height()),
            });
        }
        let keep: Vec<Vec<Point>> = g.esc.iter().chain(&g.open).map(|side| side.outline.clone()).collect();
        let span = (g.root, g.root + g.desired);
        if reveal::clip(self.hwnd(), &parts, &keep, span) {
            self.tighten_at =
                Some(std::time::Instant::now() + reveal::CLIP_SETTLE + std::time::Duration::from_millis(10));
        }
    }

    /// The page view goes exactly where the answer panel's inside is.
    pub(super) fn place_page_view(&mut self) {
        if self.page.is_none() {
            return;
        }
        // A narrow popup asks sites for their phone pages, if set to.
        page::set_width(self.geo.width, self.store.config.mobile_below() as f32);
        let g = &self.geo;
        let s = g.scale;
        let (x, y, w, h) = (g.left + 1.0, g.top + g.panel, g.width - 2.0, (g.popup - 1.0).max(1.0));
        let bars = [&g.marks[3], &g.marks[2]].map(|bar| match bar.as_slice() {
            [first, .., last] => {
                let to = |p: Point| ((p.0 - x) * s, (p.1 - y) * s);
                let (a, b, c) = (to(*first), to(bar[bar.len() / 2]), to(*last));
                [a.0, a.1, b.0, b.1, c.0, c.1, CORNER_MARK_WIDTH / 2.0 * s]
            }
            _ => [0.0; 7],
        });
        let bounds = page::Bounds {
            x: x * s,
            y: y * s,
            width: w * s,
            height: h * s,
            radii: g.radii.map(|r| (r - PAGE_INSET).max(0.0) * s),
            smoothing: g.smoothing,
            shape_top: (g.panel - PAGE_INSET) * s,
            shape_height: (g.height() - PAGE_INSET * 2.0) * s,
            holes: bars,
        };
        let key = [x, y, w, h, g.radius, g.smoothing, g.panel];
        if self.page_placed != Some(key) {
            self.page_placed = Some(key);
            page::place(bounds);
        }
    }

    /// What lies on the liquid, for Shallows, in window points, as the GPUI Oryx's
    /// `shallow_marks`: the letters typed (where the input sets them) and the chosen tab's icon and
    /// label (where its pill sets them); and where the caret is.
    pub(super) fn shallow_marks(&self, chosen: Option<usize>) -> (Vec<oryx_win::shallows::Mark>, (f32, f32)) {
        use oryx_win::shallows::{Mark, glyph};
        let g = &self.geo;
        let x = g.left + g.row_pad.0;
        // The typed line is the last, at the row's bottom; the earlier ones above it, as far
        // as the field shows them.
        let bottom = g.top + g.body_top + INPUT_HEIGHT / 2.0 - g.lift + g.field_extra;
        let text = &self.query.text;
        let lines = if g.field_extra > 0.0 || text.contains('\n') {
            self.prompt_lines(self.field_width())
        } else {
            std::iter::once(0..text.len()).collect()
        };
        let last = lines.last().cloned().unwrap_or(0..0);
        let caret = (x + crate::words::text_width(&text[last], INPUT_SIZE), bottom);
        let mut marks = Vec::new();
        if self.store.config.goo_physics().shallow >= 1.0 {
            return (marks, caret);
        }
        let size = INPUT_LINE * INPUT_GLYPH_EM;
        let shown = (g.field_extra / INPUT_LINE).round() as usize + 1;
        let mut left_to_lay = SHALLOW_MOST_LETTERS;
        for (n, range) in lines.iter().rev().take(shown).enumerate() {
            let middle = bottom - n as f32 * INPUT_LINE;
            for (ch, left, right) in crate::words::letters(&text[range.clone()], INPUT_SIZE) {
                if left_to_lay == 0 {
                    break;
                }
                left_to_lay -= 1;
                if !ch.is_whitespace() {
                    marks.extend(glyph(ch, x + left, x + right, middle, size));
                }
            }
        }
        if let Some((left, right, top)) = g.tab {
            let look = self.look;
            let middle = top + look.pill_height() / 2.0;
            let icon = left + look.room - PILL_GAP / 2.0;
            let half = look.tile / 2.0;
            marks.push(Mark {
                left: icon,
                top: middle - half,
                right: icon + look.tile,
                bottom: middle + half,
                round: look.tile_round(),
            });
            if look.labels {
                let label = chosen.map_or_else(|| SEARCH_LABEL.to_string(), |i| self.pill_label(i));
                let end = right - (look.room - PILL_GAP / 2.0);
                let from = icon + look.tile + look.room;
                for (ch, l, r) in crate::words::letters(&label, SMALL.size) {
                    if from + r > end {
                        break;
                    }
                    marks.extend(glyph(ch, from + l, from + r, middle, SMALL.size));
                }
            }
        }
        (marks, caret)
    }

    pub fn pill_label(&self, index: usize) -> String {
        match self.deck.items.get(index) {
            Some(item) => oryx_win::sys::ai::chip_label(item, &self.store.config),
            None => SEARCH_LABEL.to_string(),
        }
    }
}

impl DeckSizes {
    pub(super) fn w(&self, index: usize) -> f32 {
        self.widths.get(index).copied().unwrap_or(self.cell)
    }

    /// Where `line`'s pill `at` sits: its row's shift (none for a centred row) and its centre.
    pub(super) fn place(&self, (row, cut, chosen): &DeckLine, at: usize) -> (Option<f32>, f32) {
        let length: f32 = row.iter().map(|&i| self.w(i)).sum();
        let before: f32 = row[..at].iter().map(|&i| self.w(i)).sum();
        let half = self.w(row[at]) / 2.0;
        if chosen.is_none() && length <= self.room + 0.5 {
            return (None, 1.0 + DECK_PADDING + ((self.room - length) / 2.0).max(0.0) + before + half);
        }
        (Some(-cut), 1.0 + DECK_PADDING + before + half - cut)
    }
}

/// How far the shape's sides are in between two heights in the panel, inside its border.
pub(super) fn inside(local: &[Point], width: f32, from: f32, to: f32) -> (f32, f32) {
    let (l, r) = (0..=8).fold((0.0f32, width), |(l, r), i| match shape::span_at(local, from + (to - from) * i as f32 / 8.0) {
        Some((a, b)) => (l.max(a), r.min(b)),
        None => (l, r),
    });
    (l + 1.0, r - 1.0)
}

/// How far the input row's contents keep from the shape's sides, left and right.
pub(super) fn row_pads(local: &[Point], width: f32, button_top: f32) -> (f32, f32) {
    (0..=8).fold((ROW_END_PAD, ROW_END_PAD), |(l, r), i| {
        let y = button_top + INPUT_HEIGHT * i as f32 / 8.0;
        match shape::span_at(local, y) {
            Some((a, b)) => (l.max(a + ROW_CLEAR), r.max(width - b + ROW_CLEAR)),
            None => (l, r),
        }
    })
}

/// The fades at the deck row's ends (left, top, width, height), where the frame ends: `ends`
/// are how far the shape is in at each side, `room_left` how much room the left one has before
/// the chosen pill.
pub(super) fn deck_fades(
    cell: f32,
    deck: f32,
    (fl, fr): (f32, f32),
    width: f32,
    room_left: f32,
    (left, top): (f32, f32),
) -> [Option<(f32, f32, f32, f32)>; 2] {
    let (ftop, fh) =
        (top + 1.0 + DECK_PADDING + PILL_GAP / 2.0, deck - (DECK_PADDING + PILL_GAP / 2.0) * 2.0);
    let lw = (cell * ROW_FADE).min(room_left - fl).max(0.0);
    let rw = cell * ROW_FADE;
    [(lw > 0.0).then_some((left + 1.0 + fl, ftop, lw, fh)), Some((left + 1.0 + width - 2.0 - fr - rw, ftop, rw, fh))]
}

/// The corners' bars and grips, in the window: only corners rounded by hand have them.
pub(super) fn corner_grips(
    local: &[Point],
    (width, height): (f32, f32),
    bevel: bool,
    (left, top): (f32, f32),
) -> ([Vec<Point>; 4], Vec<(Point, usize)>) {
    if !bevel {
        return (Default::default(), Vec::new());
    }
    let bars = shape::corner_marks(local, width, height, CORNER_MARK_INSET, CORNER_MARK_LENGTH);
    let mut grips: Vec<(Point, usize)> = Vec::new();
    for (corner, bar) in bars.iter().enumerate() {
        if bar.len() < 2 {
            let point = [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)][corner];
            let inward = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)][corner];
            grips.push(((point.0 + inward.0 * CORNER_GRIP / 4.0, point.1 + inward.1 * CORNER_GRIP / 4.0), corner));
            continue;
        }
        for &point in bar {
            let far = grips.iter().rev().find(|(_, c)| *c == corner).is_none_or(|&((x, y), _)| {
                ((x - point.0).powi(2) + (y - point.1).powi(2)).sqrt() >= CORNER_GRIP * 0.4
            });
            if far || Some(&point) == bar.last() {
                grips.push((point, corner));
            }
        }
    }
    let marks = bars.map(|bar| bar.into_iter().map(|(x, y)| (x + left, y + top)).collect::<Vec<_>>());
    let grips = grips.into_iter().map(|((x, y), c)| ((x + left, y + top), c)).collect();
    (marks, grips)
}

/// The esc and open buttons at the input row's ends, when they show.
pub(super) fn side_buttons(
    config: &oryx_win::config::Config,
    outline: (f32, f32, f32, f32),
    button_top: f32,
    margin: f32,
    popup_open: bool,
    (left, top): (f32, f32),
) -> (Option<Side>, Option<Side>) {
    let stick = config.esc_stick_out().min(margin - reveal::button_gap());
    let side_round = (INPUT_HEIGHT / 2.0).min(config.side_button_radius());
    let piece = |button: SideButton| {
        side_piece(outline, button_top, button, stick, side_round, config.corner_smoothing()).map(|(l, t, w, h, polygon)| {
            Side {
                left: left + l,
                top: top + t,
                width: w,
                height: h,
                outline: polygon.into_iter().map(|(x, y)| (x + left + l, y + top + t)).collect(),
                round: side_round,
            }
        })
    };
    let esc = (config.stay_open() == StayOpen::Always).then(|| piece(SideButton::Esc)).flatten();
    let open = (config.open_button() && popup_open).then(|| piece(SideButton::Open)).flatten();
    (esc, open)
}

/// A side button's place and shape: esc and open are the two ends of one pill as tall as the
/// input's first line and wider than the panel, with the panel's shape, grown by the gap, cut out
/// of it. Its left and top in the panel, its size, and its outline from its own top left.
pub(super) fn side_piece(
    (w, h, r, outline_smoothing): (f32, f32, f32, f32),
    top: f32,
    button: SideButton,
    stick: f32,
    round: f32,
    smoothing: f32,
) -> Option<(f32, f32, f32, f32, Vec<Point>)> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let gap = reveal::button_gap();
    let tall = INPUT_HEIGHT;
    let (start, segments) = shape::outline(w + gap * 2.0, h + gap * 2.0, r + gap.max(0.0), outline_smoothing);
    let grown: Vec<Point> = shape::points(start, &segments, 32).into_iter().map(|(x, y)| (x - gap, y - gap)).collect();
    let (from, to) = (0..=8)
        .filter_map(|i| shape::span_at(&grown, top + tall * i as f32 / 8.0))
        .fold(None, |all: Option<(f32, f32)>, (a, b)| Some(all.map_or((a, b), |(x, y)| (x.min(a), y.max(b)))))
        .unwrap_or((-gap, w + gap));
    let (start, segments) = shape::outline(to - from + stick * 2.0, tall, round, smoothing);
    let pill: Vec<Point> =
        shape::points(start, &segments, 16).into_iter().map(|(x, y)| (x + from - stick, y + top)).collect();
    let (mut outer, mut inner) = (Vec::new(), Vec::new());
    let steps = (tall * 4.0).ceil() as usize;
    for step in 0..=steps {
        let y = top + tall * step as f32 / steps as f32;
        let Some((pill_left, pill_right)) = shape::span_at(&pill, y) else { continue };
        let Some((cut_left, cut_right)) = shape::span_at(&grown, y) else { continue };
        let (a, b) = match button {
            SideButton::Esc => (pill_left, cut_left),
            SideButton::Open => (cut_right, pill_right),
        };
        if b - a > 0.5 {
            let (out_x, in_x) = match button {
                SideButton::Esc => (a, b),
                SideButton::Open => (b, a),
            };
            outer.push((out_x, y));
            inner.push((in_x, y));
        }
    }
    if outer.len() < 2 {
        return None;
    }
    let mut polygon = outer;
    polygon.extend(inner.into_iter().rev());
    let left = polygon.iter().map(|p| p.0).fold(f32::MAX, f32::min);
    let right_edge = polygon.iter().map(|p| p.0).fold(f32::MIN, f32::max);
    let polygon = polygon.into_iter().map(|(x, y)| (x - left, y - top)).collect();
    Some((left, top, right_edge - left, tall, polygon))
}
