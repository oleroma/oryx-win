//! How the launcher's input row follows a prompt that wraps onto more lines, as a console
//! does: the line being typed never moves. The row grows upward, the launcher's top and the
//! deck rising with it while there's room above; past that the row holds and the earlier lines
//! go on up under the deck.
//!
//! Everything here is worked out from what the text needs now, before the frame is laid out,
//! so the frame a new line first shows in is already drawn where it stays.

/// The input row's room and how far the launcher has moved for it, in DIPs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rows {
    /// How much taller than one line the row is, without a popup.
    pub extra: f32,
    /// The row's height beside a popup, with the split bar's room; 0 without a popup.
    pub split: f32,
    /// How far the launcher's top has gone up for the prompt's lines.
    pub raised: f32,
    /// How far the deck is still drawn below where it's going, sliding up to it. The row
    /// shows that much shorter from its top, so its bottom line stays where it is.
    pub lag: f32,
}

/// What following the prompt did.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Followed {
    /// How far the launcher's top went up; down when negative.
    pub up: f32,
    /// Whether the prompt has more lines than the row has room for, the first ones under the
    /// deck.
    pub capped: bool,
}

/// The row's sizes that don't change with the text.
#[derive(Clone, Copy, Debug)]
pub struct Sizes {
    /// One line's row.
    pub one: f32,
    /// A line of text.
    pub line: f32,
    /// The split bar's room under the text, beside a popup.
    pub split_room: f32,
}

impl Rows {
    /// The row's height as laid out.
    pub fn row(&self, sizes: Sizes) -> f32 {
        if self.split > 0.0 { self.split.max(sizes.one) } else { sizes.one + self.extra }
    }

    /// The row's height as shown, while the deck slides up.
    pub fn shown(&self, sizes: Sizes) -> f32 {
        self.row(sizes) - self.lag
    }

    /// The room the row has for lines past the first.
    pub fn room(&self, sizes: Sizes) -> f32 {
        if self.split > 0.0 { (self.split - sizes.one - sizes.split_room).max(0.0) } else { self.extra }
    }

    /// Takes the room the prompt wants now, `wanted` DIPs past one line, with `above` DIPs
    /// left for the launcher's top to rise into. Growing, the row takes what it can rise for,
    /// in whole lines, and the deck lags by as much, to slide up from where it was; a paste
    /// of several lines goes there at once. Shrinking, it comes back down as far as it rose.
    /// Beside a popup the row only grows.
    pub fn follow(&mut self, wanted: f32, above: f32, sizes: Sizes) -> Followed {
        let wanted = wanted.max(0.0);
        let grow = wanted - self.room(sizes);
        let mut up = 0.0;
        if grow > 0.5 {
            up = if grow <= above + 0.5 { grow } else { ((above / sizes.line).floor() * sizes.line).max(0.0) };
            if up > 0.5 {
                if self.split > 0.0 {
                    self.split = self.split.max(sizes.one) + up;
                } else {
                    self.extra += up;
                }
                self.raised += up;
                self.lag = if grow > sizes.line * 1.5 { 0.0 } else { self.lag + up };
            } else {
                up = 0.0;
            }
        } else if grow < -0.5 && self.split <= 0.0 {
            let down = (-grow).min(self.raised);
            self.extra = wanted;
            self.raised -= down;
            up = -down;
        }
        // The row never shows shorter than one line.
        self.lag = self.lag.clamp(0.0, (self.row(sizes) - sizes.one).max(0.0));
        Followed { up, capped: wanted > self.room(sizes) + 0.5 }
    }

    /// A popup opened under the row: the row keeps its lines and gets the split bar's room.
    pub fn open_split(&mut self, sizes: Sizes) {
        if self.split <= 0.0 {
            self.split = sizes.one + self.extra + sizes.split_room;
        }
    }

    /// The popup closed: the row keeps the lines it had room for.
    pub fn close_split(&mut self, sizes: Sizes) {
        if self.split > 0.0 {
            self.extra = self.room(sizes);
            self.split = 0.0;
        }
    }

    /// The deck's lag `since` seconds after it started sliding from `from`, over `over`
    /// seconds: quick at first, settling gently.
    pub fn slide(from: f32, since: f32, over: f32) -> f32 {
        let left = (1.0 - since / over).clamp(0.0, 1.0);
        from * left * left * left
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: Sizes = Sizes { one: 56.0, line: 20.0, split_room: 16.0 };
    const DECK: f32 = 50.0;

    /// The launcher as drawn: its top, and from it where the deck and the row's bottom show.
    struct Drawn {
        top: f32,
        rows: Rows,
    }

    impl Drawn {
        fn follow(&mut self, wanted: f32, margin: f32) -> Followed {
            let followed = self.rows.follow(wanted, self.top - margin, SIZES);
            self.top -= followed.up;
            followed
        }

        fn deck_top(&self) -> f32 {
            self.top + self.rows.lag
        }

        /// Where the typed line sits: the text is held to the row's bottom, above the split
        /// bar's room.
        fn typed_line(&self) -> f32 {
            let bar = if self.rows.split > 0.0 { SIZES.split_room } else { 0.0 };
            self.deck_top() + DECK + self.rows.shown(SIZES) - bar
        }
    }

    #[test]
    fn the_typed_line_stays_while_lines_are_added_and_the_deck_slides() {
        for split in [false, true] {
            let mut drawn = Drawn { top: 300.0, rows: Rows::default() };
            if split {
                drawn.rows.open_split(SIZES);
            }
            let line = drawn.typed_line();
            for lines in 1..=30 {
                let deck = drawn.deck_top();
                let followed = drawn.follow(lines as f32 * SIZES.line, 100.0);
                // The frame the line shows in: nothing has moved yet.
                assert_eq!(drawn.typed_line(), line, "line {lines}, split {split}");
                assert_eq!(drawn.deck_top(), deck, "line {lines}, split {split}");
                assert!(drawn.top >= 100.0);
                // Then the deck slides up, the line still where it was.
                for step in 1..=4 {
                    drawn.rows.lag = Rows::slide(drawn.rows.lag, step as f32 * 0.08, 0.32);
                    assert!((drawn.typed_line() - line).abs() < 0.001, "line {lines}, split {split}");
                }
                assert_eq!(drawn.rows.lag, 0.0);
                assert_eq!(followed.capped, lines > 10, "line {lines}, split {split}");
            }
            // 200 DIPs of room above: ten lines' rise, then the row holds at the margin.
            assert_eq!(drawn.top, 100.0);
            assert_eq!(drawn.rows.raised, 200.0);
        }
    }

    #[test]
    fn a_line_typed_while_the_deck_still_slides_keeps_the_line_too() {
        let mut drawn = Drawn { top: 300.0, rows: Rows::default() };
        let line = drawn.typed_line();
        drawn.follow(20.0, 100.0);
        drawn.rows.lag = 12.0;
        let deck = drawn.deck_top();
        drawn.follow(40.0, 100.0);
        assert_eq!(drawn.typed_line(), line);
        assert_eq!(drawn.deck_top(), deck);
        assert_eq!(drawn.rows.lag, 32.0);
    }

    #[test]
    fn room_left_short_of_a_line_is_not_risen_for() {
        let mut drawn = Drawn { top: 110.0, rows: Rows::default() };
        let line = drawn.typed_line();
        let followed = drawn.follow(20.0, 100.0);
        assert_eq!(followed, Followed { up: 0.0, capped: true });
        assert_eq!(drawn.typed_line(), line);
        assert_eq!(drawn.top, 110.0);
    }

    #[test]
    fn a_paste_goes_there_at_once() {
        let mut drawn = Drawn { top: 300.0, rows: Rows::default() };
        let line = drawn.typed_line();
        let followed = drawn.follow(100.0, 100.0);
        assert_eq!(followed, Followed { up: 100.0, capped: false });
        assert_eq!(drawn.rows.lag, 0.0);
        assert_eq!(drawn.typed_line(), line);
    }

    #[test]
    fn deleted_lines_bring_it_back_down_with_the_line_in_place() {
        let mut drawn = Drawn { top: 300.0, rows: Rows::default() };
        let line = drawn.typed_line();
        drawn.follow(60.0, 100.0);
        drawn.rows.lag = 0.0;
        let followed = drawn.follow(20.0, 100.0);
        assert_eq!(followed, Followed { up: -40.0, capped: false });
        assert_eq!(drawn.typed_line(), line);
        drawn.follow(0.0, 100.0);
        assert_eq!((drawn.top, drawn.rows), (300.0, Rows::default()));
    }

    #[test]
    fn lines_under_the_deck_come_back_before_the_row_shrinks() {
        let mut drawn = Drawn { top: 140.0, rows: Rows::default() };
        // Room for two lines' rise; five wanted.
        drawn.follow(40.0, 100.0);
        assert!(drawn.follow(100.0, 100.0).capped);
        drawn.rows.lag = 0.0;
        let (line, top) = (drawn.typed_line(), drawn.top);
        // Down to three lines: still more than the row holds, so nothing moves.
        let followed = drawn.follow(60.0, 100.0);
        assert_eq!(followed, Followed { up: 0.0, capped: true });
        assert_eq!((drawn.typed_line(), drawn.top), (line, top));
        assert!(!drawn.follow(40.0, 100.0).capped);
    }

    #[test]
    fn closing_the_popup_keeps_the_rows_room() {
        let mut rows = Rows { extra: 20.0, raised: 20.0, ..Rows::default() };
        rows.open_split(SIZES);
        assert_eq!(rows.split, 92.0);
        rows.follow(40.0, 100.0, SIZES);
        assert_eq!(rows.split, 112.0);
        rows.lag = 0.0;
        rows.close_split(SIZES);
        assert_eq!(rows, Rows { extra: 40.0, split: 0.0, raised: 40.0, lag: 0.0 });
    }
}
