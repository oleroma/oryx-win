//! Dragging the answer's handle near the screen's bottom: there the answer's bottom edge and
//! the cursor stop, and the same mouse movement lifts the whole launcher instead, growing the
//! answer upward, until the panel's top is as near the screen's top as the limit allows.

/// What one mouse movement does to a drag. Lengths in DIPs from the top of the screen's work
/// area; `lift` is how far the launcher has been pushed up so far.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Push {
    /// How far the launcher is lifted now.
    pub lift: f32,
    /// Where the cursor counts as being: at most the limit.
    pub cursor: f32,
    /// Whether the cursor must be put back on the limit, because it moved past it or the
    /// launcher is lifted (moving up then lowers the launcher first).
    pub pin: bool,
}

/// `cursor` is where the mouse is now, `limit` the line near the bottom where the edge stops,
/// `max_lift` how far the launcher may rise. Past the limit the overshoot goes into the lift;
/// while lifted, movement back up comes off the lift before the cursor is free again.
pub fn push(cursor: f32, limit: f32, lift: f32, max_lift: f32) -> Push {
    let over = cursor - limit;
    if over <= 0.0 && lift <= 0.0 {
        return Push { lift: 0.0, cursor, pin: false };
    }
    let wanted = lift + over;
    if wanted <= 0.0 {
        // Back above the line with the lift used up: the rest moves the cursor.
        return Push { lift: 0.0, cursor: limit + wanted, pin: true };
    }
    Push { lift: wanted.min(max_lift.max(0.0)), cursor: limit, pin: true }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifts_past_the_limit_and_lowers_on_the_way_back() {
        // Above the line nothing is lifted and the cursor is free.
        assert_eq!(push(500.0, 900.0, 0.0, 200.0), Push { lift: 0.0, cursor: 500.0, pin: false });
        // Past it, the overshoot lifts and the cursor goes back to the line.
        assert_eq!(push(930.0, 900.0, 0.0, 200.0), Push { lift: 30.0, cursor: 900.0, pin: true });
        assert_eq!(push(950.0, 900.0, 30.0, 200.0), Push { lift: 80.0, cursor: 900.0, pin: true });
        // The lift stops at its limit.
        assert_eq!(push(1100.0, 900.0, 80.0, 200.0), Push { lift: 200.0, cursor: 900.0, pin: true });
        // Moving up lowers the launcher first...
        assert_eq!(push(860.0, 900.0, 200.0, 200.0), Push { lift: 160.0, cursor: 900.0, pin: true });
        // ...and what's left over moves the cursor.
        assert_eq!(push(700.0, 900.0, 160.0, 200.0), Push { lift: 0.0, cursor: 860.0, pin: true });
        // No room to lift: the edge just stops at the line.
        assert_eq!(push(950.0, 900.0, 0.0, 0.0), Push { lift: 0.0, cursor: 900.0, pin: true });
    }
}
