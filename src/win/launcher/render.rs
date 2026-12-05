//! Drawing a frame: the panel, the input's frame and its liquid, the results and the side buttons.

use super::*;

impl Launcher {
    /// Where a side button goes and its shape: esc and open are the two ends of one pill as
    /// tall as the input's first line and wider than the panel, with the panel's shape, grown
    /// by the gap, cut out of it. Each end keeps the pill's round outer end, and its inner side
    /// follows the panel's curve at the gap. Its left and top in the launcher, its size, and
    /// its outline from its own top left, in DIPs; None where the panel leaves nothing of it.
    pub(super) fn side_piece(&self, right: bool, stick: f32, round: f32, smoothing: f32) -> Option<SidePiece> {
        let outline = self.outline;
        let (w, h) = (outline.width, outline.height());
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let gap = reveal::button_gap();
        let top = self.side_button_top() - outline.top;
        let tall = INPUT_HEIGHT;
        let r = outline.round();
        let (start, segments) =
            oryx_win::shape::outline(w + gap * 2.0, h + gap * 2.0, r + gap.max(0.0), outline.smoothing);
        let grown: Vec<(f32, f32)> =
            oryx_win::shape::points(start, &segments, 32).into_iter().map(|(x, y)| (x - gap, y - gap)).collect();
        // The pill reaches past the panel's sides as far as they reach anywhere along the row,
        // so the curve never cuts into a button: as it comes in, the two come closer with it.
        let (from, to) = (0..=8)
            .filter_map(|i| oryx_win::shape::span_at(&grown, top + tall * i as f32 / 8.0))
            .fold(None, |all: Option<(f32, f32)>, (a, b)| Some(all.map_or((a, b), |(x, y)| (x.min(a), y.max(b)))))
            .unwrap_or((-gap, w + gap));
        let (start, segments) = oryx_win::shape::outline(to - from + stick * 2.0, tall, round, smoothing);
        let pill: Vec<(f32, f32)> = oryx_win::shape::points(start, &segments, 16)
            .into_iter()
            .map(|(x, y)| (x + from - stick, y + top))
            .collect();
        let (mut outer, mut inner) = (Vec::new(), Vec::new());
        // Four rows a DIP, so the round outer end stays round where it turns flat.
        let steps = (tall * 4.0).ceil() as usize;
        for step in 0..=steps {
            let y = top + tall * step as f32 / steps as f32;
            let Some((pill_left, pill_right)) = oryx_win::shape::span_at(&pill, y) else { continue };
            // Past the panel's top or bottom the button has nothing to sit beside: without this
            // a row there ran the pill's whole width, a line under the panel.
            let Some((cut_left, cut_right)) = oryx_win::shape::span_at(&grown, y) else { continue };
            let (from, to) = if right { (cut_right, pill_right) } else { (pill_left, cut_left) };
            if to - from > 0.5 {
                if right {
                    inner.push((from, y));
                    outer.push((to, y));
                } else {
                    outer.push((from, y));
                    inner.push((to, y));
                }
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
        Some((outline.left + left, outline.top + top - self.root_y(), right_edge - left, tall, polygon))
    }

    /// The button outside the input row's end, while a page or an answer shows: the esc button
    /// mirrored, a half pill round on the right. It opens the page in the browser, as Return
    /// does, or the answer in the answer window.
    pub(super) fn open_button(&self, cx: &mut Context<Self>) -> Option<(gpui::AnyElement, Vec<(f32, f32)>)> {
        let config = &Store::get(cx).config;
        let page = self.page.is_some();
        if !config.open_button() || !(page || self.reply.is_some() || self.card_height() > 0.0) {
            return None;
        }
        let stick = config.esc_stick_out().min(reveal::margin() - reveal::button_gap());
        let round = (INPUT_HEIGHT / 2.0).min(config.side_button_radius());
        let theme = cx.theme();
        let look = crate::win::shape::Look {
            smoothing: config.corner_smoothing(),
            fill: theme.background,
            hover: theme.secondary_hover,
            border: Some(theme.border),
        };
        let (left, top, width, height, polygon) = self.side_piece(true, stick, round, look.smoothing)?;
        let shape = self.in_window(left, top, &polygon);
        let (icon, tip) = if page {
            (IconName::ExternalLink, "Open in the browser")
        } else {
            (IconName::Maximize, "Open in the answer window")
        };
        let button = crate::win::shape::polygon_button("open-button", width, height, polygon, look)
            .cursor_pointer()
            .child(end_label(true, round, Icon::new(icon).small().text_color(theme.muted_foreground)))
            .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tip).build(window, cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.page.is_some() {
                    this.submit(window, cx);
                } else {
                    this.open_answers(window, cx);
                }
            }));
        Some((div().absolute().left(px(left)).top(px(top)).child(button).into_any_element(), shape))
    }

    /// The esc button, when the launcher stays open until Esc: a half pill as tall as the input
    /// row, detached from the panel's side by a small gap, its outer corners round and its inner
    /// side straight. A click does what Esc does, closing the popup first, then the launcher.
    pub(super) fn esc_button(&self, cx: &mut Context<Self>) -> Option<(gpui::AnyElement, Vec<(f32, f32)>)> {
        let config = &Store::get(cx).config;
        if config.stay_open() != StayOpen::Always {
            return None;
        }
        let stick = config.esc_stick_out().min(reveal::margin() - reveal::button_gap());
        let round = (INPUT_HEIGHT / 2.0).min(config.side_button_radius());
        let theme = cx.theme();
        let look = crate::win::shape::Look {
            smoothing: config.corner_smoothing(),
            fill: theme.background,
            hover: theme.secondary_hover,
            border: Some(theme.border),
        };
        let (left, top, width, height, polygon) = self.side_piece(false, stick, round, look.smoothing)?;
        let shape = self.in_window(left, top, &polygon);
        let button = crate::win::shape::polygon_button("esc-button", width, height, polygon, look)
            .cursor_pointer()
            .child(end_label(
                false,
                round,
                Icon::empty().path("icons/log-out.svg").small().text_color(theme.muted_foreground),
            ))
            .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Close (Esc)").build(window, cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, window, cx| this.dismiss(&Dismiss, window, cx)));
        Some((div().absolute().left(px(left)).top(px(top)).child(button).into_any_element(), shape))
    }

    /// One to three dots, stepping every 400 ms while the answer is on its way.
    pub(super) fn dots(&self) -> &'static str {
        match (self.glow.glow_since.elapsed().as_millis() / 400) % 3 {
            0 => ".",
            1 => "..",
            _ => "...",
        }
    }

    pub(super) fn render_launcher(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let (deck, reply, glow) = self.prepare_frame(window, cx);
        let geo = self.frame_geometry(window, cx);
        let outline = self.outline;
        let well = self.input_well(&geo, cx);
        let (frame_goo, frame_glow) = self.frame_liquid(&well, glow, window, cx);
        let halos = self.pin_halos(glow, geo.smoothing, cx);
        if self.page.is_some() {
            // No light over the page: only the tab and the input glow.
            let none = oryx_win::glow::css(&[]);
            crate::win::page::glow(none.clone(), none, geo.answer_radii.map(|r| (r - PAGE_INSET).max(0.0)));
        }
        let bevel = Store::get(cx).config.bevel_corners();
        let page = self.page_view(&geo, bevel);
        // The glow shines in from the frame's edge, drawn over both panels as one, so the
        // panels' own lights stay off.
        let panel_glow = glow.off();
        let card = match &self.card {
            Some(card) if self.reply.is_none() && self.card_height() > 0.0 => Some(self.render_card(card, cx)),
            _ => None,
        };
        let handles = self.handles(&geo, bevel, cx);
        let results_wheel = wheel_catcher(cx, Wheel::Results);
        let rows = self.result_rows(window, cx);
        let (answer_after_text, answer_beside) = self.typed_answer(window, cx);
        let input_row = self.input_row_element(&geo, answer_beside);
        let panel = self.panel_element(&geo, &well, deck, halos, input_row, cx);
        let panel = self.panel_bottom(panel, rows, results_wheel, cx);
        let theme = cx.theme();
        let root = self
            .with_actions(div(), cx)
            .children(answer_after_text)
            .child(handles.move_handle)
            .relative()
            .w_full()
            .when_some(self.hold.frame, |this, frame| {
                this.mt(px(self.hold.frame_top - frame)).h(px(self.desired_height()))
            })
            .when(self.hold.frame.is_none(), |this| this.h_full())
            .flex()
            .flex_col()
            .pt(px(reveal::MARGIN_TOP + geo.lag))
            .pb(px(reveal::MARGIN_BOTTOM))
            .px(px(reveal::margin()))
            .text_color(theme.foreground)
            .child(panel_with_glow(
                panel,
                panel_glow,
                geo.light_radii,
                self.edge_shade(&geo, outline.panel_cut(), cx),
                measure(self.laid_out.clone(), 0),
            ));
        let answer = page.or(card).or(reply).map(|answer| {
            // The launcher draws over the page view's window, so its panel stays see-through.
            let background = if self.page.is_some() { gpui::transparent_black() } else { cx.theme().background };
            // Over a page the page draws the light itself; drawn here too, it showed as a
            // second ring around the page's edge.
            answer_panel(
                answer,
                glow.off(),
                background,
                cx.theme().border,
                answer_handle(handles.bottom_plate, cx),
                (geo.shape_radii, geo.answer_radii),
                geo.smoothing,
                outline.popup_cut(),
                self.edge_shade(&geo, outline.popup_cut(), cx),
                measure(self.laid_out.clone(), 4),
            )
        });
        root.children(answer)
            .child(frame_goo)
            .child(frame_glow)
            .children(self.engine_debug_line(cx))
            .children(handles.open_button)
            .children(handles.esc_button)
            // Over the panels, which would otherwise take the clicks on the grips' inner halves.
            .children(handles.sides)
            .children(handles.split)
            .children(handles.corners)
            .into_any_element()
    }

    /// Takes in the settings for this frame and steps the glow: the deck, the reply and the
    /// glow as they'll be drawn.
    pub(super) fn prepare_frame(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<gpui::AnyElement>, Option<gpui::AnyElement>, GlowFrame) {
        // Gaps changed in Settings show at once.
        reveal::set_gaps(&Store::get(cx).config);
        self.deck_look = DeckLook::from(&Store::get(cx).config);
        self.follow_prompt(window, cx);
        self.outline = self.measure_outline(window, cx);
        let rows = self.deck_rows().len();
        self.deck_scrolls.resize_with(rows, ScrollHandle::new);
        let widths = self.pill_widths(window, cx);
        let deck = self.render_deck(&widths, cx);
        let reply = self.reply.as_ref().map(|reply| self.render_reply(reply, cx));
        let glow = self.glow();
        let physics = self.governed(Store::get(cx).config.goo_physics());
        self.goo.set_physics(physics);
        self.tick_glow(glow, window);
        let style = Store::get(cx).config.glow_style();
        let tint = self.chip_tint(cx);
        let glow = GlowFrame {
            now: glow,
            was: self.glow.glow_was,
            changed: self.glow.glow_changed,
            since: self.glow.glow_since,
            style,
            tint,
            on_light: !cx.theme().mode.is_dark(),
        };
        (deck, reply, glow)
    }

    /// The shape's corners and where the input's frame goes, for this frame.
    pub(super) fn frame_geometry(&self, window: &Window, cx: &App) -> FrameGeometry {
        // The glow lights the bottom panel from inside: the answer's when one shows. Over a web
        // page, which GPUI can't draw on, the page draws the same light itself.
        // The popup is one shape with the panel, so they always meet square.
        let popup_joins = self.reply.is_some() || self.page.is_some() || self.card_height() > 0.0;
        let r = self.corner_radius(cx);
        let smoothing = Store::get(cx).config.panel_smoothing();
        // A narrow popup asks sites for their phone pages, if set to.
        let (width, below) = (
            f32::from(window.viewport_size().width) - reveal::margin() * 2.0,
            Store::get(cx).config.mobile_below() as f32,
        );
        crate::win::page::set_width(width, below);
        // The side buttons follow the panel's curve, so its corners stay round beside them.
        let panel_radii = [r, r, if popup_joins { 0.0 } else { r }, if popup_joins { 0.0 } else { r }];
        let outline = self.outline;
        let popup_shows = outline.popup > 0.0;
        // With a popup, the panel and the popup are cut from one shape, rounded all round; the
        // radii below are only how their light and the page's glow follow it.
        let shape_radii = if popup_shows { [r; 4] } else { panel_radii };
        // The whole shape from the panel's top left: light and shadow drawn in the panel end
        // at it.
        let shape_polygon = {
            let (start, segments) =
                oryx_win::shape::outline_corners(outline.width, outline.height(), shape_radii, smoothing);
            oryx_win::shape::points(start, &segments, 24)
        };
        let round = outline.round();
        let lag = self.prompt_fit.input_lag;
        let split_room = self.split > 0.0;
        let light_radii = if popup_shows { [round, round, 0.0, 0.0] } else { panel_radii.map(|x| x.min(round)) };
        // The chosen tab and the input under it: one frame set in from the panel's edges, every
        // corner alike, lit from within along its whole edge; under it, the panel in the
        // frame's colour for the results.
        let body_top = 1.0 + self.deck_height();
        let input_bottom = body_top + self.input_row() - lag;
        // Under a deck, the frame starts as far below its pills as they are from each other
        // and from the panel's edge.
        let well_top = if self.deck_height() > 0.0 {
            body_top + PILL_GAP / 2.0 - self.deck_look.pad
        } else {
            body_top + INPUT_WELL_INSET
        };
        // The frame's bottom is as far in from the panel's bottom as its sides are from the
        // panel's sides, so its bottom corners nest in the panel's: the input row runs a DIP
        // past the panel's bottom, the panel's top border being counted in `body_top`.
        let well_bottom = input_bottom - if split_room { SPLIT_ROOM } else { INPUT_WELL_INSET + 1.0 };
        // The text stays in the frame's middle, on whole DIPs.
        let input_lift = ((body_top + INPUT_WELL_INSET - well_top + if split_room { 0.0 } else { 1.0 }) / 2.0)
            .floor()
            .clamp(0.0, INPUT_PAD);
        FrameGeometry {
            smoothing,
            shape_radii,
            answer_radii: [0.0, 0.0, round, round],
            light_radii,
            shape_polygon,
            popup_shows,
            lag,
            split_room,
            row_pad: self.row_pad(shape_radii, smoothing),
            body_top,
            input_bottom,
            well: (well_top, well_bottom),
            input_lift,
        }
    }

    /// Room at the input row's ends: enough that the chip and the text clear the curve beside
    /// the line they sit on, however round the corners are.
    pub(super) fn row_pad(&self, shape_radii: [f32; 4], smoothing: f32) -> (f32, f32) {
        let outline = self.outline;
        let (w, h) = (outline.width, outline.height());
        let (start, segments) = oryx_win::shape::outline_corners(w, h, shape_radii, smoothing);
        let polygon = oryx_win::shape::points(start, &segments, 24);
        let from = self.side_button_top() - outline.top;
        (0..=8).fold((ROW_END_PAD, ROW_END_PAD), |(left, right), i| {
            let y = from + INPUT_HEIGHT * i as f32 / 8.0;
            match oryx_win::shape::span_at(&polygon, y) {
                Some((a, b)) => (left.max(a + ROW_CLEAR), right.max(w - b + ROW_CLEAR)),
                None => (left, right),
            }
        })
    }

    /// The shadow along the shape's edges, and its border drawn again over what's in the panel,
    /// so pills going on past the edge go under it.
    pub(super) fn edge_shade(&self, geo: &FrameGeometry, cut: crate::win::shape::Cut, cx: &App) -> gpui::AnyElement {
        let config = &Store::get(cx).config;
        let (strength, depth) = (config.edge_shadow(), config.edge_shadow_depth());
        let border = cx.theme().border;
        let (shape_radii, smoothing) = (geo.shape_radii, geo.smoothing);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(crate::win::shape::shade(shape_radii, smoothing, cut, strength, depth, gpui::black()))
            .child(crate::win::shape::part(shape_radii, smoothing, gpui::transparent_black(), border, cut))
            .into_any_element()
    }

    /// The input's frame with the chosen pill's tab rising from it, the tab stepped along its
    /// spring as swipely's goo dot is: see `oryx_win::spring`.
    pub(super) fn input_well(&mut self, geo: &FrameGeometry, cx: &App) -> Vec<(f32, f32)> {
        let outline = self.outline;
        let (well_top, well_bottom) = geo.well;
        // The tab is the chosen pill's own shape at its top, round as the pill.
        let round = self.deck_look.pill_round();
        // The frame's other corners nest in the panel's the same way, never rounder than
        // the tab.
        let radius = (self.corner_radius(cx) - INPUT_WELL_INSET).clamp(2.0, round);
        // Where the tab meets the frame it bends round the pill beside it, the same gap
        // from it all the way: one centre with that pill's end.
        let fillet = round + PILL_GAP;
        let liquid = Store::get(cx).config.goo_physics();
        let body = liquid.body;
        let pill = self.deck_spots.tab_at.get();
        let top = pill.map(|(_, _, top)| top);
        self.liquid.tab_spring.aim(
            pill.map(|(left, right, _)| (left, right)),
            self.liquid.goo_switch.is_some(),
            top == self.tab_top,
            self.deck_spots.deck_slid.get(),
        );
        self.tab_top = top;
        let now = std::time::Instant::now();
        let dt = (now - std::mem::replace(&mut self.liquid.tab_spring_at, now)).as_secs_f32();
        // The liquid inside pushes the tab back as it sloshes.
        let pill_height = self.deck_look.cell_height() - PILL_GAP;
        let (along, flat) = self.liquid.goo_shown.push;
        self.liquid.tab_spring.liquid(along, flat, dt, &body, pill_height, liquid.viscosity, liquid.compress);
        self.liquid.tab_spring.step(dt, &body, liquid.viscosity, liquid.compress);
        let tab = pill.and_then(|(left, right, top)| {
            // A tab clear of the frame's corner stays clear of it, so its curve into the
            // frame never flips to a flush side and back as it lands.
            let clear = radius.min((well_bottom - well_top) / 2.0).max(0.0) + fillet;
            let (low, high) = (INPUT_WELL_INSET, outline.width - INPUT_WELL_INSET);
            let bounds = (
                if left - low >= clear { low + clear } else { low },
                if high - right >= clear { high - clear } else { high },
            );
            let height = self.deck_look.cell_height() - PILL_GAP;
            let (left, right) = self.liquid.tab_spring.drawn(&body, height, round * 2.0, bounds)?;
            Some((left, right, top))
        });
        oryx_win::shape::inset_tab_frame(
            outline.width,
            (well_top, well_bottom),
            tab,
            (radius, fillet),
            round,
            INPUT_WELL_INSET,
        )
    }

    /// The chosen tab and the input under it are one frame, lit from within along its whole
    /// edge; the popup and the tab's outside get none. The frame is filled with goo, as
    /// swipely's goo dot: see `oryx_win::goo`.
    pub(super) fn frame_liquid(
        &mut self,
        well: &[(f32, f32)],
        glow: GlowFrame,
        window: &Window,
        cx: &App,
    ) -> (gpui::AnyElement, gpui::AnyElement) {
        let outline = self.outline;
        let shift = (outline.left, outline.top - self.root_y());
        let placed: Vec<_> = well.iter().map(|&(x, y)| (x + shift.0, y + shift.1)).collect();
        let (l, t, r, b) = well.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |(l, t, r, b), &(x, y)| {
            (l.min(x), t.min(y), r.max(x), b.max(y))
        });
        if r > l && b > t {
            let shape: Vec<(f32, f32)> = well.iter().map(|&(x, y)| (x - l, y - t)).collect();
            // Placed on screen, so moving the frame (dragging the panel or the window)
            // sloshes the liquid, and growing it gives the liquid room without stretching
            // it. Its thickness is the frame's at one line.
            let origin = window.bounds().origin;
            let at = (f32::from(origin.x) + outline.left + l, f32::from(origin.y) + outline.top + t);
            let one_line = (b - t) - (self.input_row() - INPUT_HEIGHT);
            self.goo.fit(&shape, at, (one_line / 2.0).max(4.0));
            // What lies on the liquid: the water under it runs shallow (Shallows).
            let marks = self.shallow_marks((outline.left + l, outline.top + t), (l, t), window, cx);
            self.goo.marks(marks);
            self.feel_typing((l, t, r, b), cx);
            self.feel_switch((l, t, r, b), cx);
        }
        (
            crate::win::shape::polygon_goo(placed.clone(), self.liquid.goo_shown.clone()),
            crate::win::shape::polygon_glow(
                placed,
                None,
                glow.light_layers(),
                (glow.style.flicker, self.liquid.goo_shown.clone()),
            ),
        )
    }

    /// The liquid feels what was typed, at the caret: the input's caret is in the window's DIPs.
    pub(super) fn feel_typing(&mut self, (l, t, r, b): (f32, f32, f32, f32), cx: &App) {
        if self.liquid.goo_typed.is_empty() {
            return;
        }
        let outline = self.outline;
        let caret = self.input.read(cx).cursor_layout().map(|(caret, _)| {
            let middle = caret.center();
            (f32::from(middle.x) - outline.left - l, f32::from(middle.y) - outline.top - t)
        });
        let at = caret.unwrap_or(((r - l) / 2.0, (b - t) * 0.7));
        for added in std::mem::take(&mut self.liquid.goo_typed) {
            self.goo.typed(at, added);
        }
    }

    /// The liquid feels a switch to another tab, and it clicks on the pill's own note of the tune.
    pub(super) fn feel_switch(&mut self, (l, t, r, b): (f32, f32, f32, f32), cx: &App) {
        let Some(forward) = self.liquid.goo_switch.take() else { return };
        let pill = self.deck_look.cell_height() - PILL_GAP;
        let at = self
            .deck_spots
            .tab_at
            .get()
            .map_or(((l + r) / 2.0, (t + b) / 2.0), |(left, right, top)| ((left + right) / 2.0, top + pill / 2.0));
        let tint = self.chip_tint(cx);
        self.goo.switch(forward, (at.0 - l, at.1 - t), tint);
        let count = self.deck.items.len();
        let index =
            self.chip.as_ref().and_then(|id| self.deck.items.iter().position(|item| &item.id == id)).unwrap_or(0);
        let liquid = Store::get(cx).config.goo_physics();
        let physics = liquid.body.physics(liquid.viscosity, liquid.compress);
        let now = self.liquid.sound_epoch.elapsed().as_millis() as i64;
        self.sound.switch(index, count, 1.0, None, physics, now);
    }

    /// Neon light from behind pinned pills, where something is kept going: rainbow inside each,
    /// as the tab's own glow is, as it keeps its page. It moves with the glow while that's on,
    /// else stands still.
    pub(super) fn pin_halos(&self, glow: GlowFrame, smoothing: f32, cx: &App) -> gpui::Div {
        let config = &Store::get(cx).config;
        let style = config.glow_style();
        let secs = if glow.now == Glow::Off { 0.0 } else { glow_secs(glow.since) };
        let height = self.deck_look.cell_height() - PILL_GAP;
        let round = self.deck_look.pill_round();
        let pill = |(left, right, top): (f32, f32, f32)| {
            let (start, segments) = oryx_win::shape::outline(right - left, height, round, smoothing);
            oryx_win::shape::points(start, &segments, 12).into_iter().map(|(x, y)| (x + left, y + top)).collect()
        };
        let spots = self.pinning.pin_spots.borrow().clone();
        div().absolute().inset_0().children(spots.into_iter().map(|spot| {
            let layers = oryx_win::glow::layers(oryx_win::glow::Light::Writing, secs, PIN_HALO, style);
            crate::win::shape::polygon_glow(pill(spot), None, layers, (0.0, Default::default()))
        }))
    }

    /// The page view's window goes exactly where GPUI lays out the answer panel's inside, with
    /// holes for the bottom corners' handles. The wheel comes to the launcher, which keeps the
    /// keyboard; it goes on to the page.
    pub(super) fn page_view(&self, geo: &FrameGeometry, bevel: bool) -> Option<gpui::AnyElement> {
        self.page.as_ref()?;
        let outline = self.outline;
        let (shape_radii, smoothing) = (geo.shape_radii, geo.smoothing);
        let bottom_bars = bottom_bars(outline, shape_radii, smoothing, bevel);
        let canvas = gpui::canvas(
            move |bounds, window, _| {
                let scale = window.scale_factor();
                let inset = PAGE_INSET;
                crate::win::page::place(crate::win::page::Bounds {
                    x: f32::from(bounds.origin.x) * scale,
                    y: f32::from(bounds.origin.y) * scale,
                    width: f32::from(bounds.size.width) * scale,
                    height: f32::from(bounds.size.height) * scale,
                    radii: shape_radii.map(|r| (r - inset).max(0.0) * scale),
                    smoothing,
                    shape_top: (outline.panel + outline.gap - inset) * scale,
                    shape_height: (outline.height() - inset * 2.0) * scale,
                    holes: bottom_bars.map(|bar| {
                        let (x, y) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                        let Some([a, b, c]) = bar else { return [0.0; 7] };
                        let to = |p: (f32, f32)| ((p.0 - x) * scale, (p.1 - y) * scale);
                        let (a, b, c) = (to(a), to(b), to(c));
                        [a.0, a.1, b.0, b.1, c.0, c.1, CORNER_MARK_WIDTH / 2.0 * scale]
                    }),
                });
            },
            |_, _, _, _| {},
        )
        .size_full()
        .into_any_element();
        Some(
            div()
                .size_full()
                .on_scroll(|event, window, _| {
                    let delta = event.delta.pixel_delta(px(40.0));
                    crate::win::page::scroll(
                        (f32::from(event.position.x), f32::from(event.position.y)),
                        (-f32::from(delta.x), -f32::from(delta.y)),
                        window.scale_factor(),
                    );
                })
                .child(canvas)
                .into_any_element(),
        )
    }

    /// The handles around the launcher: moving it, the split, the side buttons, its sides and
    /// its corners (which also cut the window to the shape).
    pub(super) fn handles(&mut self, geo: &FrameGeometry, bevel: bool, cx: &mut Context<Self>) -> Handles {
        let outline = self.outline;
        // Made first: it takes the context, which the theme borrows from here on.
        let (border, muted) = (cx.theme().border, cx.theme().muted_foreground);
        let plate = |cx: &App, radii: [f32; 4]| {
            let config = &Store::get(cx).config;
            config.handle_plates().then(|| Plate {
                radii: radii.map(|r| r.min(config.side_button_radius())),
                smoothing: config.corner_smoothing(),
                fill: cx.theme().background,
                border: cx.theme().border,
            })
        };
        let top_plate = plate(cx, [f32::MAX, f32::MAX, 0.0, 0.0]);
        let bottom_plate = plate(cx, [0.0, 0.0, f32::MAX, f32::MAX]);
        let move_handle = move_handle(border, muted, top_plate, geo.lag, cx);
        let split = (geo.split_room && outline.popup > 0.0).then(|| {
            let middle =
                (outline.left + outline.width / 2.0, outline.top + outline.panel - SPLIT_ROOM / 2.0 - self.root_y());
            split_handle(middle, border, muted, cx)
        });
        // The side buttons may sit in the panel's box beside a round corner: the window keeps
        // their shapes when it's cut to the panels', and they're drawn over the panel.
        let (open_button, open_shape) = self.open_button(cx).unzip();
        let (esc_button, esc_shape) = self.esc_button(cx).unzip();
        let keep: Vec<Vec<(f32, f32)>> = open_shape.into_iter().chain(esc_shape).collect();
        // Along the panel and the popup under it both, so either side widens the whole shape.
        let (side_top, side_height) = (outline.top - self.root_y(), outline.height());
        let sides = [side_handle(-1.0, side_top, side_height, cx), side_handle(1.0, side_top, side_height, cx)];
        let corners = self.corner_handles(geo, bevel, &keep, cx);
        Handles { move_handle, bottom_plate, split, open_button, esc_button, sides, corners }
    }

    /// Each round corner is dragged by the bar drawn along its curve, and only there; a square
    /// corner has a grip on its point. The window is cut to the panels' shape here too.
    pub(super) fn corner_handles(
        &mut self,
        geo: &FrameGeometry,
        bevel: bool,
        keep: &[Vec<(f32, f32)>],
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let outline = self.outline;
        let (w, h) = (outline.width, outline.height());
        let (start, segments) = oryx_win::shape::outline_corners(w, h, geo.shape_radii, geo.smoothing);
        let polygon = oryx_win::shape::points(start, &segments, 24);
        // Only corners rounded by hand have handles.
        let bars = if bevel {
            oryx_win::shape::corner_marks(&polygon, w, h, CORNER_MARK_INSET, CORNER_MARK_LENGTH)
        } else {
            Default::default()
        };
        let along = if bevel { corner_grips(&bars, (w, h)) } else { Vec::new() };
        self.clip_to_shape(&polygon, geo.popup_shows, keep.to_vec(), cx);
        // A bar along the middle of each curve, as the other handles have: lit while the
        // cursor is on that corner's grips, or a corner is being dragged.
        let (dim, lit) = (cx.theme().border, cx.theme().muted_foreground);
        let (top, left) = (outline.top, outline.left);
        let shift = top - self.root_y();
        let marks = bars
            .into_iter()
            .enumerate()
            .filter(|(_, mark)| mark.len() >= 2)
            .map(|(corner, mark)| {
                let on = self.drags.rounding.is_some() || self.drags.corner_hover.iter().any(|&(_, c)| c == corner);
                (mark.into_iter().map(|(x, y)| (x + left, y + shift)).collect(), if on { lit } else { dim })
            })
            .collect::<Vec<_>>();
        std::iter::once(crate::win::shape::lines(marks, CORNER_MARK_WIDTH))
            .chain(along.into_iter().enumerate().map(|(n, (at, corner))| {
                let inward = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)][corner];
                corner_handle(inward, (at.0 + left, at.1 + shift), (n, corner), cx)
            }))
            .collect::<Vec<_>>()
    }

    /// The window is cut to the panels' shape, so what's in them ends at the curve; the grips
    /// and the side buttons' shapes in `keep` stay whole.
    pub(super) fn clip_to_shape(
        &mut self,
        polygon: &[(f32, f32)],
        popup_shows: bool,
        keep: Vec<Vec<(f32, f32)>>,
        cx: &mut Context<Self>,
    ) {
        let outline = self.outline;
        let (top, left, w, h) = (outline.top, outline.left, outline.width, outline.height());
        let placed: Vec<(f32, f32)> = polygon.iter().map(|&(x, y)| (x + left, y + top)).collect();
        let mut parts = vec![reveal::Clipped {
            left,
            top,
            width: w,
            height: outline.panel,
            outline: oryx_win::shape::band(&placed, top, top + outline.panel),
        }];
        if popup_shows {
            let from = top + outline.panel + outline.gap;
            parts.push(reveal::Clipped {
                left,
                top: from,
                width: w,
                height: outline.popup,
                outline: oryx_win::shape::band(&placed, from, top + h),
            });
        }
        let hwnd = self.hwnd;
        let span = self.clip_span(cx);
        let timers = cx.background_executor().clone();
        cx.foreground_executor()
            .spawn(async move {
                if reveal::clip(HWND(hwnd as _), &parts, &keep, span) {
                    timers.timer(reveal::CLIP_SETTLE + Duration::from_millis(10)).await;
                    reveal::tighten(HWND(hwnd as _));
                }
            })
            .detach();
    }

    /// The results' rows. A row beside a round corner is cut along the curve, in slices (see
    /// `shape::slice`): which rows, by where the list was last laid out; every row until it
    /// has been.
    pub(super) fn result_rows(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let list = self.scroll.bounds();
        let list_top = f32::from(list.top() + self.scroll.offset().y) - self.outline.top + LIST_PADDING;
        let row_slices: Vec<bool> = (0..self.rows.len())
            .map(|row| {
                if list.size.height <= px(0.0) {
                    return true;
                }
                let top = list_top + row as f32 * ROW_HEIGHT;
                let (left, right) = self.curve_inset(top - 4.0, top + ROW_HEIGHT + 4.0, cx);
                left > LIST_PADDING || right > LIST_PADDING
            })
            .collect();
        if !self.rows.is_empty() {
            // The list is laid out after this: where it lands differently, as when it first
            // shows, the rows are drawn again by where it is.
            let (scroll, used) = (self.scroll.clone(), (list.top(), list.size.height));
            let launcher = cx.entity().downgrade();
            window.on_next_frame(move |_, cx| {
                let now = scroll.bounds();
                if (now.top(), now.size.height) != used {
                    _ = launcher.update(cx, |_, cx| cx.notify());
                }
            });
        }
        // The panel's shape in the window, for the slices.
        let row_shape = {
            let outline = self.outline;
            let smoothing = Store::get(cx).config.panel_smoothing();
            let (start, segments) =
                oryx_win::shape::outline_corners(outline.width, outline.height(), self.shape_radii(cx), smoothing);
            std::rc::Rc::new(
                oryx_win::shape::points(start, &segments, 24)
                    .into_iter()
                    .map(|(x, y)| (x + outline.left, y + outline.top))
                    .collect::<Vec<_>>(),
            )
        };
        let slices = (ROW_HEIGHT * window.scale_factor()).ceil() as usize;
        let look = RowLook {
            highlighted: self.highlighted(cx),
            pins: Store::get(cx).config.pins(),
            query: self.query(cx),
            // A match's background nests in the panel's corner: one centre, as far in as the
            // list's padding and the border put it.
            round: (self.corner_radius(cx) - LIST_PADDING - 1.0).clamp(4.0, ROW_HEIGHT / 2.0),
        };
        (0..self.rows.len())
            .map(|row| {
                let shown = || self.row_face(row, &look, cx);
                let line = div().id(row).h(px(ROW_HEIGHT)).flex_none().relative();
                let line = if row_slices[row] {
                    line.children((0..slices).map(|slice| {
                        crate::win::shape::slice(
                            row_shape.clone(),
                            1.0,
                            slice,
                            slices,
                            shown().absolute().top_0().left_0(),
                        )
                    }))
                } else {
                    line.child(shown())
                };
                line.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| this.open_row(row, window, cx)),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, window, cx| this.toggle_pin_row(row, window, cx)),
                )
                .into_any_element()
            })
            .collect()
    }

    /// One result: its icon or sign, its name, and whether it was found by meaning or is pinned.
    pub(super) fn row_face(&self, row: usize, look: &RowLook, cx: &App) -> gpui::Div {
        let theme = cx.theme();
        let kind = self.rows[row];
        let on = look.highlighted == Some(row);
        let (image, sign, label, pinned) = match kind {
            Row::Entry(index) | Row::Meaning(index) => {
                let entry = self.catalog.entry(index).expect("rows point into the catalog");
                let image = self.icons.get(&entry.id).cloned();
                let sign = if entry.id.starts_with("shortcut:") {
                    "⚡".to_string()
                } else if self.catalog.is_setting(index) {
                    "⚙".to_string()
                } else {
                    entry.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()
                };
                (image, sign, entry.name.clone(), look.pins.contains(&entry.id))
            }
            Row::SearchSettings => (None, "⚙".to_string(), format!("Search Settings for \"{}\"", look.query), false),
            Row::Suggestion(i) => (None, "🔍".to_string(), self.suggestions[i].clone(), false),
        };
        let icon = match image {
            Some(image) => img(image).size(px(ICON)).flex_none().into_any_element(),
            None => div()
                .size(px(ICON))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.0))
                .bg(theme.border)
                .child(sign)
                .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .rounded(px(look.round))
            .when(on, |row| row.bg(theme.accent).text_color(theme.accent_foreground))
            .child(icon)
            .child(div().flex_1().truncate().child(label))
            .when(matches!(kind, Row::Meaning(_)), |row| row.child(div().text_xs().opacity(0.6).child("by meaning")))
            .when(pinned, |row| row.child(div().text_xs().opacity(0.7).child("📌")))
    }

    /// The math answer: right after the typed text, where the last frame laid its end out, or
    /// at the input's right edge when the text runs too long for it to fit. Returns it after the
    /// text, else beside the input.
    pub(super) fn typed_answer(
        &self,
        window: &mut Window,
        cx: &App,
    ) -> (Option<gpui::AnyElement>, Option<gpui::AnyElement>) {
        let Some(answer) = &self.answer else {
            self.answer_at.set(None);
            return (None, None);
        };
        let theme = cx.theme();
        let label = format!(" = {answer}");
        let state = self.input.read(cx);
        let end = state.value().len();
        let room = px(label.chars().count() as f32 * 11.0 + 24.0);
        match state.range_to_bounds(&(end..end)) {
            Some(at) if at.right() + room < state.input_bounds().right() => {
                let after = deferred(anchored().position(point(at.right(), at.top())).child(
                    div().h(at.size.height).flex().items_center().text_color(theme.muted_foreground).child(label),
                ))
                .into_any_element();
                if self.answer_at.replace(Some(at.right())) != Some(at.right()) {
                    // The text's end moved since the last frame: draw again where it is now.
                    window.refresh();
                }
                (Some(after), None)
            }
            _ => (
                None,
                Some(div().flex_none().text_lg().text_color(theme.muted_foreground).child(label).into_any_element()),
            ),
        }
    }

    /// The launcher's keys: Esc, the deck's shortcuts and Tab, moving through the results,
    /// pinning, and Settings; a click takes the keyboard back from the page.
    pub(super) fn with_actions(&self, root: gpui::Div, cx: &Context<Self>) -> gpui::Div {
        root.key_context(CONTEXT)
            .on_action(cx.listener(Self::dismiss))
            .on_action(cx.listener(Self::toggle_deck))
            .on_action(cx.listener(Self::backspace_chip))
            .on_action(cx.listener(|this, _: &NextTarget, window, cx| this.cycle_target(true, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousTarget, window, cx| this.cycle_target(false, window, cx)))
            .on_action(cx.listener(|this, _: &Deck1, window, cx| this.click_nth(0, window, cx)))
            .on_action(cx.listener(|this, _: &Deck2, window, cx| this.click_nth(1, window, cx)))
            .on_action(cx.listener(|this, _: &Deck3, window, cx| this.click_nth(2, window, cx)))
            .on_action(cx.listener(|this, _: &Deck4, window, cx| this.click_nth(3, window, cx)))
            .on_action(cx.listener(|this, _: &Deck5, window, cx| this.click_nth(4, window, cx)))
            .on_action(cx.listener(|this, _: &Deck6, window, cx| this.click_nth(5, window, cx)))
            .on_action(cx.listener(|this, _: &Deck7, window, cx| this.click_nth(6, window, cx)))
            .on_action(cx.listener(|this, _: &Deck8, window, cx| this.click_nth(7, window, cx)))
            .on_action(cx.listener(|this, _: &Deck9, window, cx| this.click_nth(8, window, cx)))
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_previous))
            .on_action(cx.listener(Self::toggle_pin))
            .on_action(cx.listener(Self::open_settings))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    // A click in the launcher takes the keyboard back from the page.
                    if this.page.is_some() {
                        crate::win::page::focus_launcher();
                        this.input.update(cx, |input, cx| input.focus(window, cx));
                    }
                }),
            )
    }

    /// The panel: the deck's strip, the input's frame with the tab, the deck, the pinned pills'
    /// halos and the input row.
    pub(super) fn panel_element(
        &self,
        geo: &FrameGeometry,
        well: &[(f32, f32)],
        deck: Option<gpui::AnyElement>,
        halos: gpui::Div,
        input_row: gpui::Div,
        cx: &App,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = cx.theme();
        let (lag, outline) = (geo.lag, self.outline);
        // The deck's shadow over the prompt's top, as deep as the edges' (Settings → Look).
        let input_shade = Store::get(cx).config.edge_shadow_depth().max(INPUT_SHADE);
        div()
            .id("panel")
            .flex_none()
            .h(px(self.panel_height().min(self.max_height - reveal::MARGIN_TOP - reveal::MARGIN_BOTTOM) - lag))
            .flex()
            .flex_col()
            .overflow_hidden()
            .relative()
            .p(px(1.0))
            .child(crate::win::shape::part(
                geo.shape_radii,
                geo.smoothing,
                deck_strip(cx),
                theme.border,
                outline.panel_cut(),
            ))
            // Under the input, the results in the frame's colour.
            .child(crate::win::shape::polygon_part(
                self.below_input(geo.shape_radii, geo.smoothing, geo.input_bottom),
                theme.background,
                theme.border,
            ))
            // The chosen item's tab with the input under it: one frame, set in from the
            // panel's edges, standing out of the deck's strip, the deck's shadow falling
            // into it from its top: deeper while a new line slides out from under the
            // deck or the prompt scrolls under it.
            .child(crate::win::shape::polygon_part(well.to_vec(), theme.background, theme.border))
            .child(crate::win::shape::polygon_well(
                well.to_vec(),
                gpui::transparent_black(),
                // From the input's top, under the deck: the tab rising above it stays clear.
                Some((if lag > 0.0 || self.prompt_fit.input_capped { 1.0 } else { 0.4 }, input_shade, geo.body_top)),
            ))
            // The deck sits above the input; results and the answer come right under it.
            .children(deck)
            .child(halos)
            // The chosen tab's shadow on the pills beside it.
            .when(self.deck_spots.tab_at.get().is_some(), |this| {
                let config = &Store::get(cx).config;
                this.child(crate::win::shape::outer_shadow(
                    well.to_vec(),
                    geo.well.0,
                    config.edge_shadow().max(0.2),
                    config.edge_shadow_depth().min(TAB_SHADOW_MAX),
                    geo.shape_polygon.clone(),
                ))
            })
            .child(input_row)
    }

    /// The input row: the prompt, held to the bottom as a console's is, and the math answer
    /// beside it when it doesn't fit after the text.
    pub(super) fn input_row_element(&self, geo: &FrameGeometry, answer_beside: Option<gpui::AnyElement>) -> gpui::Div {
        let input = Textarea::new(&self.input).appearance(false).large();
        let input_below = input_below(self.prompt_fit.input_one.get());
        let (lag, input_lift, row_pad) = (geo.lag, geo.input_lift, geo.row_pad);
        div()
            .relative()
            .min_h(px(INPUT_HEIGHT))
            .flex_none()
            .flex()
            // Held to the bottom, as a console's prompt is: the line being typed
            // stays put and the lines before it go up, under the deck.
            .items_end()
            .gap_2()
            .px_3()
            .pt(px(INPUT_PAD - input_lift))
            .pb(px(INPUT_PAD + input_lift))
            .pl(px(row_pad.0))
            .pr(px(row_pad.1))
            // Beside a popup, the split's bar has room of its own under the text.
            .when(geo.split_room, |row| row.pb(px(INPUT_PAD + input_lift + SPLIT_ROOM)))
            // Fixed to the lines it has room for, less what the deck still
            // covers while it slides up to a new line: the row's bottom, and
            // the line being typed on it, stay where they are, and a line there's
            // no room for goes up under the deck's shadow.
            .h(px(self.input_row() - lag))
            .overflow_hidden()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h(px(INPUT_HEIGHT - INPUT_PAD * 2.0))
                    .flex()
                    // One line sits in the row's middle; with more, the last
                    // keeps that place and the others stack above it.
                    .items_end()
                    .pb(px(input_below))
                    .child(div().relative().w_full().child(input).child(self.input_measure())),
            )
            .children(answer_beside.map(first_line))
    }

    /// The text box's height with one line, from how it's laid out with the lines it has.
    pub(super) fn input_measure(&self) -> impl IntoElement {
        let (one, input) = (self.prompt_fit.input_one.clone(), self.input.clone());
        gpui::canvas(
            move |bounds, window, cx| {
                let input = input.read(cx);
                let Some(line) = input.line_height().map(f32::from) else { return };
                let rows = input.display_map().wrap_row_count().clamp(1, INPUT_LINES);
                let height = f32::from(bounds.size.height) - (rows - 1) as f32 * line;
                if (one.get() - height).abs() > 0.5 {
                    one.set(height);
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// The panel's bottom: the results, a `!cmd` hint, or a status line.
    pub(super) fn panel_bottom(
        &self,
        panel: gpui::Stateful<gpui::Div>,
        rows: Vec<gpui::AnyElement>,
        results_wheel: Option<gpui::AnyElement>,
        cx: &App,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = cx.theme();
        panel
            .when(!self.rows.is_empty() && self.reply.is_none(), |this| {
                this.child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .id("results")
                                .border_t_1()
                                .border_color(theme.border)
                                .flex_1()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .px(px(LIST_PADDING))
                                .py(px(LIST_PADDING))
                                .overflow_y_scroll()
                                .track_scroll(&self.scroll)
                                .children(rows),
                        )
                        .children(results_wheel),
                )
            })
            .when_some(self.hint.clone(), |this, hint| {
                this.child(
                    div()
                        .h(px(ROW_HEIGHT + LIST_PADDING * 2.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .px_4()
                        .border_t_1()
                        .border_color(theme.border)
                        .text_color(theme.muted_foreground)
                        .child(hint),
                )
            })
            .when_some(self.status.clone(), |this, status| {
                this.child(
                    div()
                        .h(px(STATUS_HEIGHT))
                        .flex_none()
                        .flex()
                        .items_center()
                        .px_4()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(status),
                )
            })
    }
}

/// Notes where it's laid out into `laid_out` at `at` (see `Launcher::laid_out`): `at` 0 for
/// the panel's left, top, width and height, 4 for the popup's top and height. A change draws
/// again, so what follows the panels' shape catches up at once.
pub(super) fn measure(laid_out: std::rc::Rc<std::cell::Cell<[f32; 6]>>, at: usize) -> gpui::AnyElement {
    gpui::canvas(
        move |bounds, window, _| {
            let mut now = laid_out.get();
            let seen: &[f32] = if at == 0 {
                &[
                    f32::from(bounds.origin.x),
                    f32::from(bounds.origin.y),
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height),
                ]
            } else {
                &[f32::from(bounds.origin.y), f32::from(bounds.size.height)]
            };
            if now[at..at + seen.len()].iter().zip(seen).any(|(a, b)| (a - b).abs() > 0.25) {
                now[at..at + seen.len()].copy_from_slice(seen);
                laid_out.set(now);
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

/// The handle above the panel, in the see-through room over it: dragging it moves the whole
/// launcher, and a double click puts it back in its place.
/// Something beside the input, in the middle of a line's height at the row's bottom: where the
/// input's first line was, which stays put as a wrapped prompt grows upward.
pub(super) fn first_line(element: gpui::AnyElement) -> gpui::AnyElement {
    div().flex_none().h(px(INPUT_HEIGHT - INPUT_PAD * 2.0)).flex().items_center().child(element).into_any_element()
}

/// The room under the prompt's text box in its field, in DIPs: what centres a box `one` tall,
/// a single line's, in a one-line row. The box keeps it with more lines, so the last line
/// stays where the only one was.
pub(super) fn input_below(one: f32) -> f32 {
    if one <= 0.0 { 0.0 } else { ((INPUT_HEIGHT - INPUT_PAD * 2.0 - one) / 2.0).max(0.0) }
}

/// Where the bottom corners' handles' bars are, in the window: the page leaves them to the
/// launcher. Start, middle and end of each.
pub(super) fn bottom_bars(
    outline: Outline,
    shape_radii: [f32; 4],
    smoothing: f32,
    bevel: bool,
) -> [Option<[(f32, f32); 3]>; 2] {
    let (w, h) = (outline.width, outline.height());
    let (start, segments) = oryx_win::shape::outline_corners(w, h, shape_radii, smoothing);
    let polygon = oryx_win::shape::points(start, &segments, 24);
    // Only corners rounded by hand have handles.
    let bars = if bevel {
        oryx_win::shape::corner_marks(&polygon, w, h, CORNER_MARK_INSET, CORNER_MARK_LENGTH)
    } else {
        Default::default()
    };
    [&bars[3], &bars[2]].map(|bar| {
        let at = |p: (f32, f32)| (p.0 + outline.left, p.1 + outline.top);
        match bar.as_slice() {
            [first, .., last] => Some([at(*first), at(bar[bar.len() / 2]), at(*last)]),
            _ => None,
        }
    })
}
