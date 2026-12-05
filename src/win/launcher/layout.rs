//! Where the launcher and its parts go, and how tall each is.

use super::*;

impl Launcher {
    /// The height the window wants for what it shows now, in DIPs.
    pub fn desired_height(&self) -> f32 {
        let answer = self.answer_height();
        let gap = if answer > 0.0 { reveal::popup_gap() + answer } else { 0.0 };
        (reveal::MARGIN_TOP + self.panel_height() + gap + reveal::MARGIN_BOTTOM).min(self.max_height)
    }

    /// How round each of the whole shape's corners is: the panel's, or the panel and the popup
    /// under it as one.
    pub(super) fn shape_radii(&self, cx: &App) -> [f32; 4] {
        let r = self.corner_radius(cx);
        if self.outline.popup > 0.0 || !self.popup_open() { [r; 4] } else { [r, r, 0.0, 0.0] }
    }

    /// The window's room across for what's drawn in the panel between `from` and `to` DIPs
    /// down it: its left and right, inside the shape's edge and border wherever a corner
    /// curves in between the two. See `shape::between`.
    pub(super) fn inside_shape(&self, from: f32, to: f32, cx: &App) -> (f32, f32) {
        let outline = self.outline;
        let (w, h) = (outline.width, outline.height());
        let smoothing = Store::get(cx).config.panel_smoothing();
        let (start, segments) = oryx_win::shape::outline_corners(w, h, self.shape_radii(cx), smoothing);
        let polygon = oryx_win::shape::points(start, &segments, 24);
        let (left, right) = (0..=8).fold((0.0f32, w), |(left, right), i| {
            match oryx_win::shape::span_at(&polygon, from + (to - from) * i as f32 / 8.0) {
                Some((a, b)) => (left.max(a), right.min(b)),
                None => (left, right),
            }
        });
        (outline.left + left + 1.0, outline.left + right - 1.0)
    }

    /// How far a corner's curve comes in from the shape's left and right sides between `from`
    /// and `to` DIPs down it: what's drawn there is moved in by as much, to stay inside the
    /// curve whole instead of being cut by it.
    pub(super) fn curve_inset(&self, from: f32, to: f32, cx: &App) -> (f32, f32) {
        let outline = self.outline;
        let (left, right) = self.inside_shape(from, to, cx);
        ((left - outline.left - 1.0).max(0.0), (outline.left + outline.width - 1.0 - right).max(0.0))
    }

    /// The sizes the prompt's row is worked out from.
    pub(super) fn prompt_sizes(&self, cx: &App) -> oryx_win::prompt::Sizes {
        let line = self.input.read(cx).line_height().map(f32::from).filter(|line| *line > 0.0).unwrap_or(24.0);
        oryx_win::prompt::Sizes { one: INPUT_HEIGHT, line, split_room: SPLIT_ROOM }
    }

    /// The prompt's lines as wrapped now, and how much taller than one line's they want the
    /// input row. The text is wrapped as it's typed, so this is known before the frame that
    /// shows it is laid out.
    pub(super) fn prompt_wanted(&self, cx: &App) -> (usize, f32) {
        let one = self.prompt_fit.input_one.get();
        if one <= 0.0 || !Store::get(cx).config.wrap_prompts() {
            return (1, 0.0);
        }
        let input = self.input.read(cx);
        let Some(line) = input.line_height().map(f32::from).filter(|line| *line > 0.0) else { return (1, 0.0) };
        let rows = input.display_map().wrap_row_count().clamp(1, INPUT_LINES);
        let field = INPUT_HEIGHT - INPUT_PAD * 2.0;
        (rows, (one + (rows - 1) as f32 * line + input_below(one)).max(field) - field)
    }

    /// Gives the input row the room the prompt's text wants in the frame about to be drawn,
    /// so the line being typed stays where it is: the launcher's top goes up inside the window
    /// by a new line's height and the deck lags as much, sliding up from where it was, up to
    /// the push zone's line near the screen's top; past it the row holds still and the earlier
    /// lines go on up under the deck, as a console's do. Beside a popup the row grows the same
    /// way and the popup keeps its size.
    pub(super) fn follow_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use oryx_win::prompt::Rows;
        let sizes = self.prompt_sizes(cx);
        if let Some((from, since)) = self.prompt_fit.lag_from {
            self.prompt_fit.input_lag = Rows::slide(from, since.elapsed().as_secs_f32(), INPUT_SLIDE.as_secs_f32());
            if self.prompt_fit.input_lag > 0.0 {
                window.request_animation_frame();
            } else {
                self.prompt_fit.lag_from = None;
            }
        }
        let mut rows = Rows {
            extra: self.prompt_fit.input_extra,
            split: self.split,
            raised: self.prompt_fit.input_raised,
            lag: self.prompt_fit.input_lag,
        };
        if self.popup_open() {
            rows.open_split(sizes);
        } else if self.drags.split_drag.is_none() {
            rows.close_split(sizes);
        }
        let (lines, wanted) = self.prompt_wanted(cx);
        let grew = wanted > self.prompt_fit.input_wanted + 0.5;
        self.prompt_fit.input_wanted = wanted;
        let grow = wanted - rows.room(sizes);
        let busy = self.drags.moving.is_some() || self.drags.resizing.is_some() || self.drags.split_drag.is_some();
        // Beside a popup the row follows the text only as it grows, so a split dragged up over
        // the prompt's first lines stays where it was put.
        if !self.visible() || busy || (rows.split > 0.0 && !grew) || grow.abs() <= 0.5 {
            self.prompt_fit.input_capped = grow > 0.5;
        } else {
            // The launcher only moves where the window stands still around it.
            let held =
                self.prompt_fit.tall && self.hold.held.is_some() && self.hold.frame.is_some() && !self.hold.framing;
            let spot = self.spot().filter(|_| held);
            let above = spot.as_ref().map_or(0.0, |spot| self.room_above(self.hold.frame_top, spot, cx));
            let lag = rows.lag;
            let followed = rows.follow(wanted, above, sizes);
            self.prompt_fit.input_capped = followed.capped;
            if followed.up != 0.0 {
                self.hold.frame_top -= followed.up;
                if let Some(spot) = spot {
                    let zone = spot.work_height * Store::get(cx).config.push_zone() as f32 / 100.0;
                    self.max_height =
                        reveal::max_height_for(self.hold.frame_top - self.drags.lift, spot.work_height, zone)
                            + self.drags.lift;
                }
            }
            if rows.lag != lag {
                self.prompt_fit.lag_from = (rows.lag > 0.0).then(|| (rows.lag, std::time::Instant::now()));
                if rows.lag > 0.0 {
                    window.request_animation_frame();
                }
            }
        }
        (self.prompt_fit.input_extra, self.split, self.prompt_fit.input_raised, self.prompt_fit.input_lag) =
            (rows.extra, rows.split, rows.raised, rows.lag);
        // Each change of the row's room, to tell from the log how a new line was followed.
        let settled = Rows { lag: 0.0, ..rows };
        if self.prompt_fit.prompt_logged != (lines, settled) {
            self.prompt_fit.prompt_logged = (lines, settled);
            log::info!(
                target: "oryx::prompt",
                "{lines} lines want {wanted}: row +{} split {} raised {} lag {} top {} capped {}",
                rows.extra,
                rows.split,
                rows.raised,
                rows.lag,
                self.hold.frame_top,
                self.prompt_fit.input_capped,
            );
        }
    }

    /// The part of the window its cut keeps: the launcher's own box in a window held around it,
    /// else all of it. More room is taken at once; room let go of only a moment later, since the
    /// cut takes effect before the frame drawn for it shows, which would cut that frame short.
    pub(super) fn clip_span(&mut self, cx: &mut Context<Self>) -> (f32, f32) {
        const SETTLE: Duration = Duration::from_millis(150);
        let span = match self.hold.frame {
            Some(_) => {
                let top = self.root_y();
                (top, top + self.desired_height())
            }
            None => (0.0, f32::MAX),
        };
        let (was, since) = self.prompt_fit.clip_span.get();
        if span == was {
            return span;
        }
        if (span.0 <= was.0 && span.1 >= was.1) || since.elapsed() >= SETTLE {
            self.prompt_fit.clip_span.set((span, std::time::Instant::now()));
            self.prompt_fit.clip_span_task = None;
            return span;
        }
        // Until it settles, both.
        let both = (span.0.min(was.0), span.1.max(was.1));
        self.prompt_fit.clip_span.set((both, since));
        if self.prompt_fit.clip_span_task.is_none() {
            self.prompt_fit.clip_span_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SETTLE).await;
                _ = this.update(cx, |this, cx| {
                    this.prompt_fit.clip_span_task = None;
                    cx.notify();
                });
            }));
        }
        both
    }

    /// Where the window is on its display, with the launcher's top for the window's when the
    /// window is tall: everything that moves the launcher goes by its own top.
    pub(super) fn spot(&self) -> Option<reveal::Spot> {
        let mut spot = reveal::spot(self.hwnd())?;
        if self.prompt_fit.tall && self.hold.held.is_some() {
            spot.top = self.hold.frame_top;
        }
        Some(spot)
    }

    /// The panel's shape from `from` down, in the shape's DIPs: what's under the input, the
    /// results or the popup's top, in the frame's colour.
    pub(super) fn below_input(&self, radii: [f32; 4], smoothing: f32, from: f32) -> Vec<(f32, f32)> {
        let outline = self.outline;
        let (w, h) = (outline.width, outline.height());
        if w <= 0.0 || h <= from + 0.5 {
            return Vec::new();
        }
        let (start, segments) = oryx_win::shape::outline_corners(w, h, radii, smoothing);
        oryx_win::shape::band(&oryx_win::shape::points(start, &segments, 32), from.max(0.0), h)
    }

    /// How far the panel's top may still rise from the launcher's `top` for a growing prompt:
    /// up to the top margin, the push zone's line near the screen's top (Settings → Look).
    pub(super) fn room_above(&self, top: f32, spot: &reveal::Spot, cx: &App) -> f32 {
        let zone = spot.work_height * Store::get(cx).config.push_zone() as f32 / 100.0;
        (top - (zone - reveal::MARGIN_TOP)).max(0.0)
    }

    /// Whether a popup shows under the panel, or is about to: an answer, a page, or the card.
    pub(super) fn popup_open(&self) -> bool {
        self.page.is_some() || self.reply.is_some() || self.card_height() > 0.0
    }

    /// The input row's height: the prompt's lines, or the room the split gives it beside a
    /// popup.
    pub(super) fn input_row(&self) -> f32 {
        let least = INPUT_HEIGHT;
        if self.split > 0.0 { self.split.max(least) } else { least + self.prompt_fit.input_extra }
    }

    /// The panel and popup's shape for this frame, from the same numbers the frame is laid out
    /// by, so everything drawn and cut to the shape is where the panels are in this very frame.
    /// Where the last frame wasn't laid out as planned (the window not yet the launcher's
    /// size, say), it goes by where the panels were really laid out then, a frame behind.
    pub(super) fn measure_outline(&mut self, window: &Window, cx: &App) -> Outline {
        let popup = self.answer_height();
        let [left, top, width, panel, popup_top, popup_height] = self.laid_out.get();
        let room = self.max_height - reveal::MARGIN_TOP - reveal::MARGIN_BOTTOM;
        let whole = self.panel_height().min(room);
        let lag = self.prompt_fit.input_lag;
        let mut outline = Outline {
            left: reveal::margin(),
            top: reveal::MARGIN_TOP + self.root_y() + lag,
            width: f32::from(window.viewport_size().width) - reveal::margin() * 2.0,
            panel: whole - lag,
            gap: reveal::popup_gap(),
            popup: if popup > 0.0 {
                (self.desired_height()
                    - reveal::MARGIN_TOP
                    - reveal::MARGIN_BOTTOM
                    - whole
                    - reveal::popup_gap()
                    - HANDLE_HEIGHT)
                    .max(0.0)
            } else {
                0.0
            },
            radius: self.corner_radius(cx),
            smoothing: Store::get(cx).config.panel_smoothing(),
        };
        // What the last frame was planned as, against how it came out.
        let near = |a: f32, b: f32| (a - b).abs() <= 0.5;
        let was = self.planned;
        let as_planned = self.hold.frame.is_some()
            && near(was.left, left)
            && near(was.top, top)
            && near(was.width, width)
            && near(was.panel, panel)
            && (was.popup <= 0.0 || (near(was.top + was.panel + was.gap, popup_top) && near(was.popup, popup_height)));
        self.planned = outline;
        if as_planned {
            return outline;
        }
        if self.hold.frame.is_some() && width > 0.0 && self.missed < 40 {
            self.missed += 1;
            log::info!(
                target: "oryx::outline",
                "planned {:?}, laid out {left} {top} {width} {panel} popup {popup_top} {popup_height}",
                (was.left, was.top, was.width, was.panel, was.popup),
            );
        }
        if width > 0.0 && panel > 0.0 {
            (outline.left, outline.top, outline.width, outline.panel) = (left, top, width, panel);
            if popup > 0.0 && popup_height > 0.0 {
                outline.gap = popup_top - (top + panel);
                outline.popup = popup_height;
            }
        }
        outline
    }

    /// How round the panels' corners are now: as a corner is being dragged, or as set.
    pub(super) fn corner_radius(&self, cx: &App) -> f32 {
        let config = &Store::get(cx).config;
        match self.drags.rounding {
            Some(round) => round.now,
            None if config.bevel_corners() => config.panel_radius(),
            // As round as nests the chosen tab: its corner and the panel's share one centre.
            None => self.deck_look.pill_round() + INPUT_WELL_INSET,
        }
    }

    /// The detached answer panel's height: an Ask item's reply, or the card once it has
    /// something to show; nothing while the answer is only on its way. It fits the text, up to
    /// the screen's bottom, or takes the height its handle was dragged to; a page takes it all.
    pub(super) fn answer_height(&self) -> f32 {
        let room =
            (self.max_height - reveal::MARGIN_TOP - reveal::MARGIN_BOTTOM - self.panel_height() - reveal::popup_gap())
                .max(ANSWER_MIN);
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
        let natural = natural.max(self.answer_hold);
        if natural <= 0.0 {
            return 0.0;
        }
        let wanted = if self.answer_size > 0.0 { self.answer_size } else { natural };
        wanted.clamp(ANSWER_MIN, room) + HANDLE_HEIGHT
    }

    /// The main panel's height: the input, the deck, and the results.
    pub(super) fn panel_height(&self) -> f32 {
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

    /// The deck's height above the input, with its padding; nothing without a deck.
    pub(super) fn deck_height(&self) -> f32 {
        let deck_rows = self.deck.rows().iter().filter(|row| !row.is_empty()).count();
        if deck_rows > 0 { deck_rows as f32 * self.deck_look.cell_height() + self.deck_look.pad * 2.0 } else { 0.0 }
    }

    /// Where the side buttons start: one input row tall, centred on the input's bottom line, the
    /// one the text starts on and the chip sits on, so a wrapped prompt growing upward leaves
    /// them where they are. The 1 is the panel's border above the deck.
    /// How far down the window the launcher's own box starts: moved while a drag holds the
    /// window still. What's placed in the box goes by it; what's measured is in the window.
    pub(super) fn root_y(&self) -> f32 {
        self.hold.frame.map_or(0.0, |frame| self.hold.frame_top - frame)
    }

    /// A side button's outline in the window, from where it's placed in the launcher's box.
    pub(super) fn in_window(&self, left: f32, top: f32, polygon: &[(f32, f32)]) -> Vec<(f32, f32)> {
        let top = top + self.root_y();
        polygon.iter().map(|&(x, y)| (x + left, y + top)).collect()
    }

    /// A side button ends where the input's frame does (see `well_bottom` in `render`), not at
    /// the split under it: the input row runs a DIP past the panel's bottom (the panel's top
    /// border is counted above it), and the frame's bottom is set in from there.
    pub(super) fn side_button_top(&self) -> f32 {
        let inset = if self.split > 0.0 { SPLIT_ROOM - 1.0 } else { INPUT_WELL_INSET };
        self.outline.top + self.deck_height() + self.input_row() - INPUT_HEIGHT - self.prompt_fit.input_lag - inset
    }

    /// Resizes the window to fit, when it shows. GPUI applies it before the next frame.
    pub(super) fn fit(&self, window: &mut Window) {
        // While a drag holds the window still, the launcher is only drawn inside it.
        if !self.visible() || self.hold.frame.is_some() || self.hold.held.is_some() || self.hold.framing {
            return;
        }
        let height = px(self.desired_height());
        let bounds = window.bounds();
        if (bounds.size.height - height).abs() > px(0.5) {
            window.resize(size(bounds.size.width, height));
        }
    }
}
