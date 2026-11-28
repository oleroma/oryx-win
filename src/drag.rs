//! Dragging the answer's handle. Near the screen's bottom the answer's bottom edge and the
//! cursor stop, and the same mouse movement lifts the whole launcher instead, growing the
//! answer upward, until the panel's top is as near the screen's top as the limit allows.
//! Sideways the launcher follows the mouse, and a quick shake puts it back in the middle.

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
    left.clamp(-margin, (work_width - width + margin).max(-margin))
}

/// A swing counts once the mouse has come back this far from where it turned, in DIPs.
const SWING: f32 = 30.0;
/// This many turns...
const TURNS: usize = 4;
/// ...within this many milliseconds is a shake.
const WITHIN: u64 = 900;

/// Watches the mouse's sideways movement for a quick shake: left, right, left, right.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shake {
    /// The furthest the mouse has got in the direction it's going, and that direction.
    far: f32,
    going: f32,
    /// When it last turned, oldest first; 0 is none.
    turned: [u64; TURNS],
}

impl Shake {
    /// Takes the mouse's sideways place `x`, in DIPs, at `now` milliseconds. True on a shake.
    pub fn moved(&mut self, x: f32, now: u64) -> bool {
        if self.going == 0.0 {
            if x != self.far {
                self.going = (x - self.far).signum();
                self.far = x;
            }
            return false;
        }
        if (x - self.far) * self.going >= 0.0 {
            self.far = x;
            return false;
        }
        if (x - self.far).abs() < SWING {
            return false;
        }
        self.going = -self.going;
        self.far = x;
        self.turned.rotate_left(1);
        self.turned[TURNS - 1] = now.max(1);
        let first = self.turned[0];
        if first != 0 && now.saturating_sub(first) <= WITHIN {
            self.turned = [0; TURNS];
            return true;
        }
        false
    }

    /// Starts watching from `x`.
    pub fn from(x: f32) -> Self {
        Self { far: x, ..Self::default() }
    }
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
    }

    #[test]
    fn a_quick_shake_counts_and_a_slow_one_does_not() {
        // Left, right, left, right, 80 DIPs each way, 100 ms apart.
        let mut shake = Shake::from(500.0);
        let quick = [(420.0, 100), (500.0, 200), (420.0, 300), (500.0, 400), (420.0, 500), (500.0, 600)];
        let found: Vec<bool> = quick.iter().map(|&(x, at)| shake.moved(x, at)).collect();
        assert_eq!(found, [false, false, false, false, true, false]);
        // The same swings half a second apart are just moving about.
        let mut shake = Shake::from(500.0);
        assert!(!quick.iter().any(|&(x, at)| shake.moved(x, at * 5)));
        // A steady drag one way, with a hand's tremble, never counts.
        let mut shake = Shake::from(500.0);
        assert!(
            !(0..200u16).any(|i| shake.moved(500.0 + f32::from(i) * 3.0 - f32::from(i % 2) * 5.0, u64::from(i) * 8))
        );
    }
}
