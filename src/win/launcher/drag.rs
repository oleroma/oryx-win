//! Dragging the launcher, its popup's handle, its sides, corners and split, and the handles themselves.

use super::*;

impl Launcher {
    /// Follows a drag of the answer's handle: the answer's bottom stays under the cursor, down to
    /// a line near the screen's bottom (the push zone, Settings → Look). There the edge and the
    /// cursor stop, and the same mouse movement lifts the whole launcher instead, growing the
    /// answer upward, until the panel's top is as near the screen's top as the line is to its
    /// bottom. Moving back up lowers it again first. It's back in its place the next time it opens.
    ///
    /// Sideways the launcher follows the mouse and stays where it's left.
    pub(super) fn drag_answer(&mut self, mut drag: Drag, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spot) = self.spot() else { return };
        let config = &Store::get(cx).config;
        let zone = spot.work_height * config.push_zone() as f32 / 100.0;
        let slides = config.side_drag();
        let was = self.desired_height();
        // On a whole pixel, where the cursor can stay.
        // Or sooner, where the answer has grown as tall as the window may be: the edge can't go
        // on from there either.
        let room =
            (drag.max_height - reveal::MARGIN_TOP - reveal::MARGIN_BOTTOM - self.panel_height() - reveal::popup_gap())
                .max(ANSWER_MIN)
                - HANDLE_HEIGHT
                + drag.lift_from;
        let limit = (spot.work_height - zone).min(drag.from + room - drag.height);
        let limit = (limit * spot.scale).round() / spot.scale;
        // A drag that starts with the launcher lifted starts on the line: moving up lowers it.
        let limit = if drag.lift_from > 0.0 { drag.from } else { limit };
        // The panel's top is MARGIN_TOP below the window's.
        let max_lift = (drag.top + reveal::MARGIN_TOP - zone).max(0.0);
        let pushes = zone > 0.0;
        let line = pushes.then(|| spot.origin + (limit * spot.scale).round() as i32);
        hold::set_line(line, (max_lift * spot.scale).round() as i32);
        // Where the mouse would be if the line didn't stop the cursor.
        let pointer = if pushes { spot.cursor + hold::past() as f32 / spot.scale } else { spot.cursor };
        if (pointer - drag.last).abs() < 0.01 && (spot.cursor_x - drag.last_x).abs() < 0.01 {
            return;
        }
        let push = if pushes {
            oryx_win::drag::push(pointer, limit, max_lift)
        } else {
            oryx_win::drag::Push { lift: 0.0, cursor: pointer }
        };
        if pushes && !hold::on() {
            // Nothing holds the cursor on the line, so it's put back there.
            hold::set_past((push.lift * spot.scale).round() as i32);
            if (spot.cursor - push.cursor).abs() > 0.01 {
                reveal::set_cursor_y(self.hwnd(), push.cursor);
            }
        }
        let mut left = spot.left;
        if slides {
            let moved = oryx_win::drag::slide(spot.cursor_x - drag.from_x, SIDE_SLACK);
            left = oryx_win::drag::keep_in(drag.left + moved, spot.width, spot.work_width, reveal::margin());
        }
        drag.last = pointer;
        drag.last_x = spot.cursor_x;
        self.drags.resizing = Some(drag);
        let top = drag.top - push.lift;
        self.max_height = drag.max_height + push.lift;
        self.drags.lift = push.lift;
        self.answer_size = (drag.height + push.cursor - drag.from + push.lift - drag.lift_from).max(ANSWER_MIN);
        // Less than a pixel is nothing to move for.
        let pixel = 0.5 / spot.scale;
        // The launcher lifted grows upward, which the window can't follow without a frame
        // drawn where it was: from then on the window holds still around it.
        if self.hold.held.is_none() && push.lift > 0.0 {
            self.open_frame(&spot, top, true, cx);
        }
        if self.hold.held.is_some() {
            // Only drawn: the window holds still around it.
            self.hold.frame_top = top;
            if (left - spot.left).abs() > pixel {
                self.slide_to(left, cx);
            }
        } else {
            if self.page.is_some() {
                crate::win::page::stretch((self.desired_height() - was) * spot.scale);
            }
            if (top - spot.top).abs() > pixel || (left - spot.left).abs() > pixel {
                self.put(left, top, cx);
            } else {
                self.fit(window);
            }
        }
        cx.notify();
    }

    /// Follows a drag of the handle above the panel: the whole launcher, with its answer, goes
    /// where the mouse takes it on its display, and opens there from then on. A double click
    /// on the handle puts it back in its place. The answer's handle then works the same from wherever it is.
    pub(super) fn move_launcher(&mut self, mut moving: Move, cx: &mut Context<Self>) {
        let Some(spot) = self.spot() else { return };
        if (spot.cursor - moving.last.1).abs() < 0.01 && (spot.cursor_x - moving.last.0).abs() < 0.01 {
            return;
        }
        moving.last = (spot.cursor_x, spot.cursor);
        let config = &Store::get(cx).config;
        let zone = spot.work_height * config.push_zone() as f32 / 100.0;
        let left = oryx_win::drag::keep_in(
            moving.left + spot.cursor_x - moving.from.0,
            spot.width,
            spot.work_width,
            reveal::margin(),
        );
        // No nearer the top or the bottom than the push zone.
        let top =
            reveal::keep_top(moving.top + spot.cursor - moving.from.1, self.panel_height(), spot.work_height, zone);
        // Where it is now is its place: nothing is lifted, and the answer has the room below it.
        self.drags.lift = 0.0;
        let was = self.desired_height();
        self.max_height = reveal::max_height_for(top, spot.work_height, zone);
        // Squeezed at the bottom margin, the popup keeps the shorter length when moving sets it,
        // so moving back up moves it as it is.
        if let Some(answer) = moving.answer {
            let shown = self.answer_height() - HANDLE_HEIGHT;
            if shown < answer - 0.5 {
                self.answer_size = shown.max(ANSWER_MIN);
                moving.answer = Some(self.answer_size);
            }
        }
        self.drags.moving = Some(moving);
        // Moving alone moves the window as it is. Only where the length changes, squeezed at
        // the bottom margin, does the window hold still from its top down to the margin while
        // the launcher is drawn inside it; and once the launcher is back up at that top, the
        // window takes it again. Both switches keep the window's top where it is, which is
        // where Windows keeps the last frame drawn until the next one comes: grown or shrunk
        // upward instead, the launcher showed for a frame at the screen's top.
        let pixel = 0.5 / spot.scale;
        if let Some(held) = self.hold.held {
            if top < held - pixel && !self.hold.framing {
                self.hold.frame_top = top;
                self.hold.held = None;
                self.prompt_fit.tall = false;
                self.reframe(None, left, top, self.desired_height(), cx);
            } else {
                self.hold.frame_top = top.max(held);
                if (left - spot.left).abs() > pixel {
                    self.slide_to(left, cx);
                }
            }
        } else if (self.desired_height() - was).abs() > pixel && top >= spot.top - pixel {
            self.open_frame(&spot, spot.top, false, cx);
            self.hold.frame_top = top.max(spot.top);
            if (left - spot.left).abs() > pixel {
                self.slide_to(left, cx);
            }
        } else {
            if self.page.is_some() {
                crate::win::page::stretch((self.desired_height() - was) * spot.scale);
            }
            self.put(left, top, cx);
        }
        cx.notify();
    }

    /// Follows a drag of the split between the input and the popup: the split follows the
    /// cursor, the input row taking the room the popup gives up; the deck and the popup's
    /// bottom stay where they are.
    pub(super) fn drag_split(&mut self, drag: SplitDrag, cx: &mut Context<Self>) {
        let Some(spot) = self.spot() else { return };
        let least = INPUT_HEIGHT + SPLIT_ROOM;
        let most = (drag.room + drag.popup - ANSWER_MIN).max(least);
        let room = (drag.room + spot.cursor - drag.from).clamp(least, most);
        if (room - self.split).abs() < 0.01 {
            return;
        }
        self.split = room;
        self.answer_size = (drag.popup - (room - drag.room)).max(ANSWER_MIN);
        cx.notify();
    }

    /// Moves the window's corner to `left` and `top` on its display and makes it as tall as
    /// what it shows. Done a moment later, outside GPUI's update: moved from inside one,
    /// Windows' word of the new size reached GPUI while it was busy and was lost, so the panels
    /// kept their old size, clipped or short of the window, until something else drew them.
    pub(super) fn put(&mut self, left: f32, top: f32, cx: &App) {
        // In a tall window the launcher only moves inside it.
        if self.prompt_fit.tall && self.hold.held.is_some() {
            self.hold.frame_top = top;
            if let Some(spot) = self.spot()
                && (left - spot.left).abs() > 0.5 / spot.scale
            {
                self.slide_to(left, cx);
            }
            return;
        }
        let (hwnd, height) = (self.hwnd, self.desired_height());
        cx.foreground_executor().spawn(async move { reveal::set_spot(HWND(hwnd as _), left, top, height) }).detach();
    }

    /// Moves the window's left to `left` and makes it `width` wide, the same way.
    pub(super) fn put_width(&self, left: f32, width: f32, cx: &App) {
        let hwnd = self.hwnd;
        cx.foreground_executor()
            .spawn(async move { reveal::set_left_and_width(HWND(hwnd as _), left, width) })
            .detach();
    }

    /// Follows a drag of one of the panel's sides: the other side moves as much the other way,
    /// so the launcher widens or narrows about its middle.
    pub(super) fn widen(&mut self, mut widen: Widen, cx: &mut Context<Self>) {
        let Some(spot) = self.spot() else { return };
        if (spot.cursor_x - widen.last).abs() < 0.01 {
            return;
        }
        widen.last = spot.cursor_x;
        self.drags.widening = Some(widen);
        let most = (spot.work_width - reveal::margin() * 2.0).max(reveal::WIDTH_MIN);
        let panel = (widen.width + 2.0 * widen.side * (spot.cursor_x - widen.from)).clamp(reveal::WIDTH_MIN, most);
        let width = panel + reveal::margin() * 2.0;
        let left = oryx_win::drag::keep_in(widen.middle - width / 2.0, width, spot.work_width, reveal::margin());
        self.put_width(left, width, cx);
        cx.notify();
    }

    /// Holds the window still for a drag, down to the push zone's line, the lowest its bottom
    /// may go, with the launcher drawn at `top`: from the window's top, or with `up` from the
    /// highest the launcher's top may go.
    pub(super) fn open_frame(&mut self, spot: &reveal::Spot, top: f32, up: bool, cx: &mut Context<Self>) {
        let zone = spot.work_height * Store::get(cx).config.push_zone() as f32 / 100.0;
        let highest =
            if up { reveal::keep_top(f32::MIN / 4.0, self.panel_height(), spot.work_height, zone) } else { spot.top };
        let frame = highest.min(top);
        let height = reveal::max_height_for(frame, spot.work_height, zone);
        self.hold.frame_top = top;
        self.hold.held = Some(frame);
        self.reframe(Some(frame), spot.left, frame, height, cx);
    }

    /// Lets the window go back to the launcher's own size, where it was drawn.
    pub(super) fn close_frame(&mut self, cx: &mut Context<Self>) {
        // A tall window keeps holding still.
        if self.prompt_fit.tall {
            return;
        }
        if self.hold.held.take().is_some()
            && let Some(spot) = self.spot()
        {
            let height = self.desired_height();
            self.reframe(None, spot.left, self.hold.frame_top, height, cx);
        }
    }

    /// Switches the frame and puts the window at `top`, `height` tall, in one step, outside
    /// GPUI's update: the window draws itself while Windows moves it, with the frame already
    /// switched, so the launcher never shows a frame where it was drawn for the other size.
    pub(super) fn reframe(&mut self, frame: Option<f32>, left: f32, top: f32, height: f32, cx: &mut Context<Self>) {
        let hwnd = self.hwnd;
        self.hold.framing = true;
        cx.spawn(async move |this, cx| {
            if this
                .update(cx, |this, cx| {
                    this.hold.frame = frame;
                    this.hold.framing = false;
                    cx.notify();
                })
                .is_ok()
            {
                reveal::set_spot(HWND(hwnd as _), left, top, height);
            }
        })
        .detach();
    }

    /// Moves the launcher sideways during a drag, the window with it, at once.
    pub(super) fn slide_to(&self, left: f32, cx: &App) {
        let hwnd = self.hwnd;
        cx.foreground_executor().spawn(async move { reveal::set_left(HWND(hwnd as _), left) }).detach();
    }

    /// Follows a drag of a corner: toward the panel's middle rounds every corner more, outward
    /// less, never so little the corner is hard to grab, nor more than half the screen.
    pub(super) fn round_corners(&mut self, mut round: Round, cx: &mut Context<Self>) {
        let Some(spot) = self.spot() else { return };
        if (spot.cursor_x - round.last.0).abs() < 0.01 && (spot.cursor - round.last.1).abs() < 0.01 {
            return;
        }
        round.last = (spot.cursor_x, spot.cursor);
        let inward = (spot.cursor_x - round.from.0) * round.inward.0 + (spot.cursor - round.from.1) * round.inward.1;
        // Round enough, the whole shape is a pill: rounder does nothing more.
        let pill = self.outline.width.min(self.outline.height()) / 2.0;
        let most = if pill > 0.0 { pill } else { spot.work_height.min(spot.work_width) / 2.0 }
            .max(oryx_win::config::PANEL_RADIUS_MIN as f32);
        round.now = (round.radius + inward / 2.0).clamp(oryx_win::config::PANEL_RADIUS_MIN as f32, most);
        self.drags.rounding = Some(round);
        cx.notify();
    }

    /// Ends a drag of a corner, keeping the radius.
    pub(super) fn end_round(&mut self, cx: &mut Context<Self>) {
        // Grips come and go as the corners change, so one left under the cursor isn't lit.
        self.drags.corner_hover.clear();
        if let Some(round) = self.drags.rounding.take() {
            Store::update_config(cx, |config| config.set_number("panelRadius", round.now.round() as u64));
        }
    }

    /// Ends a drag of a side, keeping the width for the next time it opens.
    pub(super) fn end_widen(&mut self, cx: &mut Context<Self>) {
        if self.drags.widening.take().is_some()
            && let Some(spot) = self.spot()
        {
            let width = (spot.width - reveal::margin() * 2.0).round().max(reveal::WIDTH_MIN) as u64;
            Store::update_config(cx, |config| {
                config.set_number("panelWidth", width);
                config.set_side_shift(spot.left - spot.middle());
            });
        }
    }

    /// Ends a move of the whole launcher, keeping where it went for the next time it opens.
    pub(super) fn end_move(&mut self, cx: &mut Context<Self>) {
        if let Some(moving) = self.drags.moving.take()
            && let Some(spot) = self.spot()
        {
            // A length changed by the move is kept, as a drag of the bottom handle's is.
            let height = moving
                .answer
                .map(|_| self.answer_size.min(self.answer_height() - HANDLE_HEIGHT).round().max(0.0) as u64);
            if let Some(height) = height {
                self.answer_size = height as f32;
            }
            let top = if self.hold.held.is_some() { self.hold.frame_top } else { spot.top };
            Store::update_config(cx, |config| {
                config.set_side_shift(spot.left - spot.middle());
                config.set_top_shift(top - spot.home_top());
                if let Some(height) = height {
                    config.set_number("answerHeight", height);
                }
            });
            // Moved lower, a prompt that stopped growing at the top margin grows again into
            // the room the move made, as the next frame is drawn.
            self.close_frame(cx);
        }
    }

    /// Follows the mouse while the handle is held, by asking Windows where the cursor is and
    /// whether the button is still down. The window's own mouse events stop when the cursor
    /// outruns the window or crosses a page in the popup, which left the drag stuck.
    pub(super) fn follow_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A drag started again takes over from the one before.
        self.drags.drag_run += 1;
        self.follow_drag_frame(self.drags.drag_run, window, cx);
    }

    /// One step of the drag before each of the display's frames, so what's dragged moves once
    /// a frame, in step with the screen, as long as the button is held.
    pub(super) fn follow_drag_frame(&mut self, run: u64, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        window.on_next_frame(move |window, cx| {
            _ = this.update(cx, |this, cx| {
                if this.drags.drag_run == run && this.drag_step(window, cx) {
                    this.follow_drag_frame(run, window, cx);
                }
            });
        });
    }

    /// Moves what's being dragged to where the cursor is now; false once the drag is over.
    pub(super) fn drag_step(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !reveal::main_button_down() || !self.visible() {
            self.end_resize(cx);
            self.end_move(cx);
            self.end_widen(cx);
            self.end_round(cx);
            self.drags.split_drag = None;
            return false;
        }
        if let Some(round) = self.drags.rounding {
            self.round_corners(round, cx);
        } else if let Some(widen) = self.drags.widening {
            self.widen(widen, cx);
        } else if let Some(moving) = self.drags.moving {
            self.move_launcher(moving, cx);
        } else if let Some(drag) = self.drags.resizing {
            self.drag_answer(drag, window, cx);
        } else if let Some(split) = self.drags.split_drag {
            self.drag_split(split, cx);
        } else {
            return false;
        }
        true
    }

    /// Ends a drag of the answer's handle, keeping the height it was dragged to.
    pub(super) fn end_resize(&mut self, cx: &mut Context<Self>) {
        if self.drags.resizing.take().is_some() {
            hold::stop();
            let height = self.answer_size.min(self.answer_height() - HANDLE_HEIGHT).round() as u64;
            self.answer_size = height as f32;
            // Where it was dragged sideways is where it opens next.
            let shift = self.spot().map(|spot| spot.left - spot.middle());
            Store::update_config(cx, |config| {
                config.set_number("answerHeight", height);
                if let Some(shift) = shift.filter(|_| config.side_drag()) {
                    config.set_side_shift(shift);
                }
            });
            self.close_frame(cx);
        }
    }

    /// A double click on the answer's handle: the answer fits its text again, and the launcher
    /// goes back to its place if dragging lifted or moved it.
    pub(super) fn fit_answer_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.drags.resizing.take().is_some() {
            hold::stop();
        }
        self.answer_size = 0.0;
        Store::update_config(cx, |config| {
            config.set_number("answerHeight", 0);
            config.set_side_shift(0.0);
        });
        let lift = std::mem::take(&mut self.drags.lift);
        self.max_height -= lift;
        if let Some(spot) = self.spot() {
            self.put(spot.middle(), spot.top + lift, cx);
        } else {
            self.fit(window);
        }
        cx.notify();
    }

    /// Starts a drag of the answer's handle.
    pub(super) fn start_answer_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spot) = self.spot() else { return };
        let drag = Drag {
            from: spot.cursor,
            height: self.answer_height() - HANDLE_HEIGHT,
            top: spot.top + self.drags.lift,
            max_height: self.max_height - self.drags.lift,
            lift_from: self.drags.lift,
            // Not where the cursor is, so the first look sets the line.
            last: f32::MIN,
            from_x: spot.cursor_x,
            left: spot.left,
            last_x: spot.cursor_x,
        };
        hold::start((self.drags.lift * spot.scale).round() as i32);
        self.drags.resizing = Some(drag);
        // Lifted already, it's lowered as it's dragged: held from the start.
        if self.drags.lift > 0.0 {
            self.open_frame(&spot, spot.top, true, cx);
        }
        self.drag_answer(drag, window, cx);
        self.follow_drag(window, cx);
    }
}

/// A handle's bar, lighter under the mouse anywhere in `group`, on its plate if it has one; it
/// fills the handle's height then, its flat side toward the panel.
pub(super) fn handle_bar(
    group: &'static str,
    color: gpui::Hsla,
    hover: gpui::Hsla,
    plate: Option<Plate>,
) -> gpui::AnyElement {
    let bar = div().w(px(48.0)).h(px(4.0)).rounded(px(2.0)).bg(color).group_hover(group, move |style| style.bg(hover));
    match plate {
        None => div().h_full().flex().items_center().child(bar).into_any_element(),
        Some(plate) => div()
            .relative()
            .w(px(PLATE_WIDTH))
            .h(px(reveal::MARGIN_TOP - reveal::handle_gap()))
            .flex()
            .items_center()
            .justify_center()
            .child(crate::win::shape::surface(plate.radii, plate.smoothing, plate.fill, plate.border))
            .child(bar)
            .into_any_element(),
    }
}

pub(super) fn move_handle(
    color: gpui::Hsla,
    hover: gpui::Hsla,
    plate: Option<Plate>,
    lag: f32,
    cx: &mut Context<Launcher>,
) -> gpui::AnyElement {
    div()
        .id("move-handle")
        .group("move-handle")
        .absolute()
        .top(px(lag))
        .left(px(reveal::margin()))
        .right(px(reveal::margin()))
        .h(px(reveal::MARGIN_TOP))
        .flex()
        .justify_center()
        .items_start()
        .cursor(gpui::CursorStyle::OpenHand)
        .child(handle_bar("move-handle", color, hover, plate))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                let Some(spot) = this.spot() else { return };
                if event.click_count >= 2 {
                    this.drags.moving = None;
                    this.drags.lift = 0.0;
                    Store::update_config(cx, |config| {
                        config.set_side_shift(0.0);
                        config.set_top_shift(0.0);
                    });
                    let zone = spot.work_height * Store::get(cx).config.push_zone() as f32 / 100.0;
                    let top = reveal::keep_top(spot.home_top(), this.panel_height(), spot.work_height, zone);
                    this.max_height = reveal::max_height_for(top, spot.work_height, zone);
                    this.put(spot.middle(), top, cx);
                    cx.notify();
                    return;
                }
                if this.drags.resizing.take().is_some() {
                    hold::stop();
                }
                this.drags.moving = Some(Move {
                    from: (spot.cursor_x, spot.cursor),
                    left: spot.left,
                    top: spot.top,
                    last: (spot.cursor_x, spot.cursor),
                    answer: (Store::get(cx).config.move_sets_height() && this.answer_height() > 0.0)
                        .then(|| this.answer_height() - HANDLE_HEIGHT),
                });
                this.follow_drag(window, cx);
            }),
        )
        .into_any_element()
}

/// A strip along one of the panel's sides, `side` -1 for the left and 1 for the right:
/// dragging it widens or narrows the launcher about its middle; a double click puts the width
/// back.
pub(super) fn side_handle(side: f32, top: f32, height: f32, cx: &mut Context<Launcher>) -> gpui::AnyElement {
    let strip = div()
        .id(if side < 0.0 { "side-left" } else { "side-right" })
        .absolute()
        .top(px(top))
        .h(px(height))
        .w(px(SIDE_GRIP))
        .cursor(gpui::CursorStyle::ResizeLeftRight)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                let Some(spot) = this.spot() else { return };
                if event.click_count >= 2 {
                    this.drags.widening = None;
                    Store::update_config(cx, |config| config.set_number("panelWidth", reveal::WIDTH as u64));
                    let width = reveal::WIDTH + reveal::margin() * 2.0;
                    let left = oryx_win::drag::keep_in(
                        spot.left + spot.width / 2.0 - width / 2.0,
                        width,
                        spot.work_width,
                        reveal::margin(),
                    );
                    this.put_width(left, width, cx);
                    cx.notify();
                    return;
                }
                this.drags.widening = Some(Widen {
                    from: spot.cursor_x,
                    last: spot.cursor_x,
                    width: spot.width - reveal::margin() * 2.0,
                    middle: spot.left + spot.width / 2.0,
                    side,
                });
                this.follow_drag(window, cx);
            }),
        );
    let strip = if side < 0.0 {
        strip.left(px(reveal::margin() - SIDE_GRIP / 2.0))
    } else {
        strip.right(px(reveal::margin() - SIDE_GRIP / 2.0))
    };
    strip.into_any_element()
}

/// A side button's label, kept at the same place from the button's outer end however wide the
/// button gets: on the centre of the pill's round end, `round` in from the end.
pub(super) fn end_label(right: bool, round: f32, label: impl IntoElement) -> gpui::AnyElement {
    let span = (round * 2.0).max(END_LABEL_MIN);
    let holder = div().absolute().top_0().bottom_0().w(px(span)).flex().items_center().justify_center().child(label);
    if right { holder.right_0() } else { holder.left_0() }.into_any_element()
}

/// The handle on the split between the input and the popup, centred on the gap at `middle`
/// (in the launcher's box): dragging it gives one the room the other gives up; a double click
/// fits the input to the prompt again.
pub(super) fn split_handle(
    middle: (f32, f32),
    color: gpui::Hsla,
    hover: gpui::Hsla,
    cx: &mut Context<Launcher>,
) -> gpui::AnyElement {
    div()
        .id("split-handle")
        .group("split-handle")
        .absolute()
        .left(px(middle.0 - SPLIT_GRIP_WIDTH / 2.0))
        .top(px(middle.1 - SPLIT_GRIP_HEIGHT / 2.0))
        .w(px(SPLIT_GRIP_WIDTH))
        .h(px(SPLIT_GRIP_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .cursor(gpui::CursorStyle::ResizeUpDown)
        .child(
            div()
                .w(px(48.0))
                .h(px(4.0))
                .rounded(px(2.0))
                .bg(color)
                .group_hover("split-handle", move |style| style.bg(hover)),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                let popup = this.answer_height() - HANDLE_HEIGHT;
                if event.click_count >= 2 {
                    this.drags.split_drag = None;
                    let least = INPUT_HEIGHT + SPLIT_ROOM;
                    let room = least + this.prompt_fit.input_wanted;
                    let most = (this.split + popup - ANSWER_MIN).max(least);
                    let room = room.min(most);
                    this.answer_size = (popup - (room - this.split)).max(ANSWER_MIN);
                    this.split = room;
                    cx.notify();
                    return;
                }
                let Some(spot) = this.spot() else { return };
                this.drags.split_drag = Some(SplitDrag { from: spot.cursor, room: this.input_row(), popup });
                this.follow_drag(window, cx);
            }),
        )
        .into_any_element()
}

/// A square grip on one of the outer corners: `inward` points toward the panel's middle, and
/// `bottom` is how far above the window's bottom the corner is, for the bottom ones.
pub(super) fn corner_handle(
    inward: (f32, f32),
    at: (f32, f32),
    (n, corner): (usize, usize),
    cx: &mut Context<Launcher>,
) -> gpui::AnyElement {
    let id = ("corner-grip", n);
    // A hand, as on the other drawn handles: the bar shows what's dragged.
    let cursor = gpui::CursorStyle::OpenHand;
    let grip = div()
        .id(id)
        .absolute()
        .size(px(CORNER_GRIP))
        .cursor(cursor)
        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
            let changed = if *hovered {
                this.drags.corner_hover.insert((n, corner))
            } else {
                this.drags.corner_hover.remove(&(n, corner))
            };
            if changed {
                cx.notify();
            }
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                if event.click_count >= 2 {
                    this.drags.rounding = None;
                    Store::update_config(cx, |config| config.set_number("panelRadius", PANEL_RADIUS as u64));
                    cx.notify();
                    return;
                }
                let Some(spot) = this.spot() else { return };
                let radius = this.corner_radius(cx);
                this.drags.rounding = Some(Round {
                    from: (spot.cursor_x, spot.cursor),
                    last: (spot.cursor_x, spot.cursor),
                    radius,
                    now: radius,
                    inward,
                });
                this.follow_drag(window, cx);
            }),
        );
    // `at` is on the shape's edge, in the window.
    grip.left(px(at.0 - CORNER_GRIP / 2.0)).top(px(at.1 - CORNER_GRIP / 2.0)).into_any_element()
}

/// The corners' grips, each with its corner: along a round corner's bar, a grip's width apart
/// and one at its end; on a square corner's point, a little in.
pub(super) fn corner_grips(bars: &[Vec<(f32, f32)>; 4], (w, h): (f32, f32)) -> Vec<((f32, f32), usize)> {
    let mut along: Vec<((f32, f32), usize)> = Vec::new();
    for (corner, bar) in bars.iter().enumerate() {
        if bar.len() < 2 {
            let point = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)][corner];
            let inward = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)][corner];
            along.push(((point.0 + inward.0 * CORNER_GRIP / 4.0, point.1 + inward.1 * CORNER_GRIP / 4.0), corner));
            continue;
        }
        for &point in bar {
            let far =
                along.iter().rev().find(|(_, c)| *c == corner).is_none_or(|&((x, y), _)| {
                    ((x - point.0).powi(2) + (y - point.1).powi(2)).sqrt() >= CORNER_GRIP * 0.4
                });
            if far || Some(&point) == bar.last() {
                along.push((point, corner));
            }
        }
    }
    along
}

/// The handle under the answer: dragging it sets the answer's height; a double click fits it to
/// the text again.
pub(super) fn answer_handle(plate: Option<Plate>, cx: &Context<Launcher>) -> gpui::AnyElement {
    let theme = cx.theme();
    div()
        .id("answer-handle")
        .group("answer-handle")
        .h(px(HANDLE_HEIGHT))
        .flex_none()
        .flex()
        .justify_center()
        .items_end()
        .cursor(gpui::CursorStyle::ResizeUpDown)
        .child(handle_bar("answer-handle", theme.border, theme.muted_foreground, plate))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                if event.click_count >= 2 {
                    this.fit_answer_again(window, cx);
                } else {
                    this.start_answer_drag(window, cx);
                }
            }),
        )
        .into_any_element()
}
