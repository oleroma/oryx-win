//! Dragging the answer's handle. Near the screen's bottom the answer's bottom edge and the
//! cursor stop, and the same mouse movement lifts the whole launcher instead, growing the
//! answer upward, until the panel's top is as near the screen's top as the limit allows.
//! Sideways the launcher follows the mouse.

/// What a place of the pointer does to a drag. Lengths in DIPs from the top of the screen's
/// work area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Push {
    /// How far the launcher is lifted.
    pub lift: f32,
    /// Where the cursor shows: at most the limit.
    pub cursor: f32,
}

/// `pointer` is where the mouse would be if nothing stopped it, `limit` the line near the
/// bottom where the edge and the cursor stop, `max_lift` how far the launcher may rise. What
/// the pointer is past the line goes into the lift.
pub fn push(pointer: f32, limit: f32, max_lift: f32) -> Push {
    Push { lift: (pointer - limit).clamp(0.0, max_lift.max(0.0)), cursor: pointer.min(limit) }
}

/// How far the launcher goes sideways when the mouse has `moved` that way since the drag
/// began. The first `slack` moves nothing, so a drag meant up or down doesn't nudge it, and
/// past the slack it follows without a jump.
pub fn slide(moved: f32, slack: f32) -> f32 {
    if moved.abs() <= slack { 0.0 } else { moved - slack * moved.signum() }
}

/// The window's `left` kept where its panel, `margin` inside the window's `width`, stays on a
/// display `work_width` wide. All in DIPs from the display's left.
pub fn keep_in(left: f32, width: f32, work_width: f32, margin: f32) -> f32 {
    between(left, width, work_width, margin, margin)
}

/// The window's start, `size` long, kept where the panel inside it stays in `room`: the
/// window may stick out `before` its start and `after` its end.
pub fn between(start: f32, size: f32, room: f32, before: f32, after: f32) -> f32 {
    start.clamp(-before, (room - size + after).max(-before))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifts_past_the_limit_and_lowers_on_the_way_back() {
        // Above the line nothing is lifted and the cursor is free.
        assert_eq!(push(500.0, 900.0, 200.0), Push { lift: 0.0, cursor: 500.0 });
        // Past it, the overshoot lifts and the cursor stays on the line.
        assert_eq!(push(930.0, 900.0, 200.0), Push { lift: 30.0, cursor: 900.0 });
        // The lift stops at its limit.
        assert_eq!(push(1200.0, 900.0, 200.0), Push { lift: 200.0, cursor: 900.0 });
        // No room to lift: the edge just stops at the line.
        assert_eq!(push(950.0, 900.0, 0.0), Push { lift: 0.0, cursor: 900.0 });
        assert_eq!(push(950.0, 900.0, -40.0), Push { lift: 0.0, cursor: 900.0 });
    }

    #[test]
    fn slides_sideways_past_the_slack() {
        assert_eq!(slide(10.0, 16.0), 0.0);
        assert_eq!(slide(-16.0, 16.0), 0.0);
        assert_eq!(slide(20.0, 16.0), 4.0);
        assert_eq!(slide(-50.0, 16.0), -34.0);
    }

    #[test]
    fn keeps_the_panel_on_its_display() {
        // A 744 wide window with 32 of margin each side, on a 1920 wide display.
        assert_eq!(keep_in(588.0, 744.0, 1920.0, 32.0), 588.0);
        assert_eq!(keep_in(-200.0, 744.0, 1920.0, 32.0), -32.0);
        assert_eq!(keep_in(1500.0, 744.0, 1920.0, 32.0), 1208.0);
        // A display narrower than the panel: at its left.
        assert_eq!(keep_in(50.0, 744.0, 600.0, 32.0), -32.0);
        // Up and down: the top margin may go off the top, nothing off the bottom.
        assert_eq!(between(-100.0, 200.0, 1000.0, 24.0, 0.0), -24.0);
        assert_eq!(between(900.0, 200.0, 1000.0, 24.0, 0.0), 800.0);
    }
}
