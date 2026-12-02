//! What lies on the liquid, for the engine's Shallows: the letters typed in the input, and the
//! chosen tab's icon and label. Each is a rounded box (a [`Mark`]) in DIPs from the frame's box's
//! top left; [`cover`] draws them into the cover the engine reads ([`engine::fluid::Floor`]).
//!
//! A letter's box is its body as the font draws it, near enough: lowercase letters from the
//! x-height down to the baseline, capitals, digits and tall letters from the cap height, and
//! letters with a tail below the baseline. The liquid's cells are a few DIPs, so a letter is only
//! a few cells: finer shapes than these boxes wouldn't show.

/// A rounded box, DIPs from the frame's box's top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub round: f32,
}

impl Mark {
    /// Its signed distance at (`x`, `y`): negative inside.
    fn distance(&self, x: f32, y: f32) -> f32 {
        let (cx, cy) = ((self.left + self.right) / 2.0, (self.top + self.bottom) / 2.0);
        let (hx, hy) = ((self.right - self.left) / 2.0, (self.bottom - self.top) / 2.0);
        let r = self.round.clamp(0.0, hx.min(hy));
        let (qx, qy) = ((x - cx).abs() - hx + r, (y - cy).abs() - hy + r);
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
    }
}

/// Where a font's letters sit, in ems from the middle of their line: the baseline, the
/// x-height's and the cap height's tops above it, a tail's bottom below it, and the side
/// bearing kept clear on each side.
const BASELINE: f32 = 0.3;
const X_HEIGHT: f32 = 0.52;
const CAP_HEIGHT: f32 = 0.72;
const TAIL: f32 = 0.22;
const SIDE: f32 = 0.06;

/// The body of letter `ch` set from `left` to `right` (its advance) on a line whose middle is
/// at `middle`, at font size `size` (all DIPs). None for a space or anything with no ink.
pub fn glyph(ch: char, left: f32, right: f32, middle: f32, size: f32) -> Option<Mark> {
    if ch.is_whitespace() || ch.is_control() || right - left <= 0.0 || size <= 0.0 {
        return None;
    }
    let base = middle + BASELINE * size;
    let tall =
        ch.is_uppercase() || ch.is_ascii_digit() || "bdfhklt|/\\()[]{}!?'\"#$%&@^*".contains(ch) || !ch.is_ascii();
    let low = "gjpqy,;()[]{}|".contains(ch);
    let (top, bottom) = match ch {
        '.' | ',' | '_' => (base - 0.14 * size, if ch == ',' { base + 0.12 * size } else { base }),
        '-' | '~' | '=' | '+' => (base - 0.4 * size, base - 0.16 * size),
        _ => (base - if tall { CAP_HEIGHT } else { X_HEIGHT } * size, if low { base + TAIL * size } else { base }),
    };
    let side = (SIDE * size).min((right - left) * 0.25);
    Some(Mark { left: left + side, top, right: right - side, bottom, round: 0.12 * size })
}

/// The marks drawn as cover, 0 to 1, a spot every `step` DIPs over a `size` box (DIPs), rows
/// downward: (columns, rows, cover). Each spot's edge is smoothed over one spot.
pub fn cover(marks: &[Mark], size: (f32, f32), step: f32) -> (usize, usize, Vec<f32>) {
    let step = step.max(0.25);
    let cols = ((size.0 / step).ceil() as usize).clamp(1, 4096);
    let rows = ((size.1 / step).ceil() as usize).clamp(1, 4096);
    let mut cover = vec![0f32; cols * rows];
    for m in marks {
        if m.right <= m.left || m.bottom <= m.top {
            continue;
        }
        let c0 = ((m.left / step).floor() as isize - 1).max(0) as usize;
        let c1 = (((m.right / step).ceil() as isize + 1).max(0) as usize).min(cols);
        let r0 = ((m.top / step).floor() as isize - 1).max(0) as usize;
        let r1 = (((m.bottom / step).ceil() as isize + 1).max(0) as usize).min(rows);
        for r in r0..r1 {
            for c in c0..c1 {
                let (x, y) = ((c as f32 + 0.5) * step, (r as f32 + 0.5) * step);
                let a = (0.5 - m.distance(x, y) / step).clamp(0.0, 1.0);
                let k = r * cols + c;
                cover[k] = cover[k].max(a);
            }
        }
    }
    (cols, rows, cover)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_sit_on_the_baseline() {
        let x = glyph('x', 0.0, 10.0, 50.0, 20.0).unwrap();
        let h = glyph('H', 0.0, 10.0, 50.0, 20.0).unwrap();
        let g = glyph('g', 0.0, 10.0, 50.0, 20.0).unwrap();
        assert_eq!(x.bottom, h.bottom);
        assert!(h.top < x.top);
        assert!(g.bottom > x.bottom);
        assert!(glyph(' ', 0.0, 10.0, 50.0, 20.0).is_none());
    }

    #[test]
    fn cover_fills_inside_and_smooths_the_edge() {
        let m = Mark { left: 10.0, top: 10.0, right: 30.0, bottom: 20.0, round: 0.0 };
        let (cols, rows, c) = cover(&[m], (40.0, 30.0), 1.0);
        assert_eq!((cols, rows), (40, 30));
        assert_eq!(c[15 * cols + 20], 1.0);
        assert_eq!(c[2 * cols + 2], 0.0);
        // On the edge, half.
        let m2 = Mark { left: 10.5, ..m };
        let (_, _, c2) = cover(&[m2], (40.0, 30.0), 1.0);
        assert!((c2[15 * cols + 10] - 0.5).abs() < 1e-4);
    }
}
