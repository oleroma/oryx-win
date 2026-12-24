//! Dragging the launcher, its sides, its corners, the answer's handle and the split.

use super::*;

impl State {
    /// Opens an address in the browser, and hides.
    pub fn open_url(&mut self, url: String, tx: &mut Tx) {
        handoff::run(handoff::Job::Open(url), windows::Win32::Foundation::HWND(self.hwnd as _));
        self.hide(tx);
    }

    // ---- drags -----------------------------------------------------------------------------------

    pub(super) fn spot(&self) -> Option<reveal::Spot> {
        (self.hwnd != 0).then(|| reveal::spot(self.hwnd())).flatten()
    }

    /// The handle over the panel: the launcher follows the cursor; a double click puts it back.
    pub(super) fn drag_move(&mut self, d: &mut Drag, tx: &mut Tx) {
        let Some(spot) = self.spot() else { return };
        match d.phase {
            Phase::Down if d.clicks >= 2 => {
                self.grip = None;
                self.store.update(|config| {
                    config.set_side_shift(0.0);
                    config.set_top_shift(0.0);
                });
                self.place_window();
            }
            Phase::Down => {
                let popup = self.answer_height();
                let answer = (self.store.config.move_sets_height() && popup > 0.0).then_some(popup - HANDLE_HEIGHT);
                self.grip = Some(Grip::Move {
                    from: (spot.cursor_x, spot.cursor),
                    left: spot.left,
                    top: self.frame_top,
                    answer,
                })
            }
            Phase::Move => {
                if let Some(Grip::Move { from, left, top, answer }) = self.grip {
                    let x = oryx_win::drag::keep_in(left + spot.cursor_x - from.0, spot.width, spot.work_width, 0.0);
                    reveal::set_left(self.hwnd(), x);
                    // Up and down it moves inside the window held round it, no nearer the
                    // screen's top or bottom than the push zone; the answer has the room below.
                    let zone = spot.work_height * self.store.config.push_zone() as f32 / 100.0;
                    let wanted =
                        reveal::keep_top(top + spot.cursor - from.1, self.panel_height(), spot.work_height, zone);
                    let low = self.frame + (self.window_h - reveal::MARGIN_TOP - self.panel_height()).max(0.0);
                    self.frame_top = wanted.clamp(self.frame, low.max(self.frame));
                    let bottom = self.frame + self.window_h - self.frame_top;
                    self.max_height =
                        reveal::max_height_for(self.frame_top, spot.work_height, zone).min(bottom).max(0.0);
                    // Squeezed at the bottom, the popup keeps the shorter length when moving
                    // sets it, so moving back up moves it as it is.
                    if let Some(answer) = answer {
                        let shown = self.answer_height() - HANDLE_HEIGHT;
                        if shown < answer - 0.5 {
                            self.answer_size = shown.max(ANSWER_MIN);
                            self.grip = Some(Grip::Move { from, left, top, answer: Some(self.answer_size) });
                        }
                    }
                }
            }
            Phase::Up => {
                if let Some(Grip::Move { answer, .. }) = self.grip.take() {
                    let middle = spot.middle();
                    let home = spot.home_top();
                    // Where it sits with one line typed: it rises from there for the others.
                    let (left, top) = (spot.left, self.frame_top + self.input_raised);
                    // A length changed by the move is kept, as a drag of the bottom handle's is.
                    let height = answer
                        .map(|_| self.answer_size.min(self.answer_height() - HANDLE_HEIGHT).round().max(0.0) as u64);
                    if let Some(height) = height {
                        self.answer_size = height as f32;
                    }
                    self.store.update(|config| {
                        config.set_side_shift(left - middle);
                        config.set_top_shift(top - home);
                        if let Some(height) = height {
                            config.set_number("answerHeight", height);
                        }
                    });
                }
            }
        }
        tx.request_poll();
    }

    /// A side: the launcher widens or narrows about its middle; a double click puts the width back.
    pub(super) fn drag_side(&mut self, side: f32, d: &mut Drag, tx: &mut Tx) {
        let Some(spot) = self.spot() else { return };
        let margin = reveal::margin();
        match d.phase {
            Phase::Down if d.clicks >= 2 => {
                self.grip = None;
                self.store.update(|config| config.set_number("panelWidth", reveal::WIDTH as u64));
                self.set_width(reveal::WIDTH, spot.left + spot.width / 2.0);
            }
            Phase::Down => {
                self.grip = Some(Grip::Side {
                    from: spot.cursor_x,
                    width: spot.width - margin * 2.0,
                    middle: spot.left + spot.width / 2.0,
                    side,
                })
            }
            Phase::Move => {
                if let Some(Grip::Side { from, width, middle, side }) = self.grip {
                    let most = (spot.work_width - margin * 2.0).max(reveal::WIDTH_MIN);
                    let width = (width + (spot.cursor_x - from) * side * 2.0).clamp(reveal::WIDTH_MIN, most);
                    self.set_width(width, middle);
                }
            }
            Phase::Up => {
                if self.grip.take().is_some() {
                    let width = self.panel_width.round() as u64;
                    self.store.update(|config| config.set_number("panelWidth", width));
                }
            }
        }
        tx.request_poll();
    }

    /// The panel `width` wide about `middle` (DIPs across the work area).
    pub(super) fn set_width(&mut self, width: f32, middle: f32) {
        let Some(spot) = self.spot() else { return };
        let whole = width + reveal::margin() * 2.0;
        let left = oryx_win::drag::keep_in(middle - whole / 2.0, whole, spot.work_width, 0.0);
        self.panel_width = width;
        reveal::set_left_and_width(self.hwnd(), left, whole);
    }

    /// A corner: toward the panel's middle rounds every corner more, outward less; a double click
    /// puts the corners back.
    pub(super) fn drag_corner(&mut self, inward: (f32, f32), d: &mut Drag, tx: &mut Tx) {
        let Some(spot) = self.spot() else { return };
        match d.phase {
            Phase::Down if d.clicks >= 2 => {
                self.grip = None;
                self.rounding = None;
                self.store.update(|config| config.set_number("panelRadius", PANEL_RADIUS as u64));
            }
            Phase::Down => {
                let radius = self.corner_radius();
                self.grip = Some(Grip::Corner { from: (spot.cursor_x, spot.cursor), radius, inward });
                self.rounding = Some(radius);
            }
            Phase::Move => {
                if let Some(Grip::Corner { from, radius, inward }) = self.grip {
                    let toward = (spot.cursor_x - from.0) * inward.0 + (spot.cursor - from.1) * inward.1;
                    let g = &self.geo;
                    let pill = g.width.min(g.height()) / 2.0;
                    let least = oryx_win::config::PANEL_RADIUS_MIN as f32;
                    let most = if pill > 0.0 { pill } else { spot.work_height.min(spot.work_width) / 2.0 }.max(least);
                    self.rounding = Some((radius + toward / 2.0).clamp(least, most));
                }
            }
            Phase::Up => {
                self.grip = None;
                self.over = None;
                if let Some(now) = self.rounding.take() {
                    self.store.update(|config| config.set_number("panelRadius", now.round() as u64));
                }
            }
        }
        tx.request_poll();
    }

    /// The answer's handle: its bottom follows the cursor; a double click fits it to the text.
    pub(super) fn drag_answer(&mut self, d: &mut Drag, tx: &mut Tx) {
        let Some(spot) = self.spot() else { return };
        match d.phase {
            Phase::Down if d.clicks >= 2 => {
                self.grip = None;
                self.answer_size = 0.0;
                self.store.update(|config| config.set_number("answerHeight", 0));
            }
            Phase::Down => {
                oryx_win::sys::hold::start(0);
                self.grip = Some(Grip::Answer {
                    from: (spot.cursor_x, spot.cursor),
                    height: self.answer_height() - HANDLE_HEIGHT,
                    left: spot.left,
                    top: self.frame_top,
                    max_height: self.max_height,
                });
            }
            Phase::Move => {
                if let Some(Grip::Answer { from, height, left, top, max_height }) = self.grip {
                    self.follow_answer_drag(&spot, from, height, (left, top), max_height);
                }
            }
            Phase::Up => {
                if self.grip.take().is_some() {
                    oryx_win::sys::hold::stop();
                    let size = self.answer_size.min(self.answer_height() - HANDLE_HEIGHT).round().max(0.0) as u64;
                    self.answer_size = size as f32;
                    // Where it was dragged sideways is where it opens next.
                    let shift = spot.left - spot.middle();
                    self.store.update(|config| {
                        config.set_number("answerHeight", size);
                        if config.side_drag() {
                            config.set_side_shift(shift);
                        }
                    });
                }
            }
        }
        tx.request_poll();
    }

    /// The answer's bottom follows the cursor, down to a line near the screen's bottom (the push
    /// zone, Settings → Look), as the GPUI Oryx's. There the edge and the cursor stop, and the
    /// same mouse movement lifts the whole launcher instead, growing the answer upward, until
    /// the panel's top is as near the screen's top as the line is to its bottom. Moving back up
    /// lowers it again first. It's back in its place the next time it opens. Sideways the
    /// launcher follows the mouse when side dragging is on, and stays where it's left.
    pub(super) fn follow_answer_drag(
        &mut self,
        spot: &reveal::Spot,
        from: (f32, f32),
        height: f32,
        (left, top): (f32, f32),
        max_height: f32,
    ) {
        use oryx_win::sys::hold;
        let config = &self.store.config;
        let zone = spot.work_height * config.push_zone() as f32 / 100.0;
        let slides = config.side_drag();
        // On a whole pixel, where the cursor can stay; or sooner, where the answer has grown as
        // tall as the launcher may be.
        let room = (max_height - reveal::MARGIN_TOP - reveal::MARGIN_BOTTOM - self.panel_height()).max(ANSWER_MIN);
        let limit = (spot.work_height - zone).min(from.1 + room - height);
        let limit = (limit * spot.scale).round() / spot.scale;
        // The panel's top is MARGIN_TOP below the launcher's; never above the window's.
        let max_lift = (top + reveal::MARGIN_TOP - zone).min(top - self.frame).max(0.0);
        let pushes = zone > 0.0;
        hold::set_line(
            pushes.then(|| spot.origin + (limit * spot.scale).round() as i32),
            (max_lift * spot.scale).round() as i32,
        );
        // Where the mouse would be if the line didn't stop the cursor.
        let pointer = if pushes { spot.cursor + hold::past() as f32 / spot.scale } else { spot.cursor };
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
        if slides {
            let moved = oryx_win::drag::slide(spot.cursor_x - from.0, SIDE_SLACK);
            let x = oryx_win::drag::keep_in(left + moved, spot.width, spot.work_width, 0.0);
            if (x - spot.left).abs() > 0.5 / spot.scale {
                reveal::set_left(self.hwnd(), x);
            }
        }
        self.frame_top = top - push.lift;
        self.max_height = max_height + push.lift;
        self.answer_size = (height + push.cursor - from.1 + push.lift).max(ANSWER_MIN);
    }

    /// The split between the input and the popup: one takes the room the other gives up; a double
    /// click gives the input its one line again.
    pub(super) fn drag_split(&mut self, d: &mut Drag, tx: &mut Tx) {
        let Some(spot) = self.spot() else { return };
        let least = INPUT_HEIGHT + SPLIT_ROOM;
        match d.phase {
            Phase::Down if d.clicks >= 2 => {
                self.grip = None;
                let popup = self.answer_height() - HANDLE_HEIGHT;
                let most = (self.split + popup - ANSWER_MIN).max(least);
                let room = least.min(most);
                self.answer_size = (popup - (room - self.split)).max(ANSWER_MIN);
                self.split = room;
            }
            Phase::Down => {
                let popup = self.answer_height() - HANDLE_HEIGHT;
                self.grip = Some(Grip::Split { from: spot.cursor, room: self.input_row(), popup });
            }
            Phase::Move => {
                if let Some(Grip::Split { from, room, popup }) = self.grip {
                    let most = (room + popup - ANSWER_MIN).max(least);
                    let now = (room + spot.cursor - from).clamp(least, most);
                    self.split = now;
                    self.answer_size = (popup - (now - room)).max(ANSWER_MIN);
                }
            }
            Phase::Up => self.grip = None,
        }
        tx.request_poll();
    }
}
