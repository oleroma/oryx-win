//! What lies on the liquid, for the engine's Shallows: the letters typed in the input, and the
//! chosen tab's icon and label. Each is a rounded box (a [`Mark`]) in DIPs from the frame's box's
//! top left; the liquid hands them to the engine as its shapes ([`engine::fluid::Marks`]).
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
    pub fn distance(&self, x: f32, y: f32) -> f32 {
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

/// What lies on the liquid as the look draws it to the pixel (the look's `shoal`): the marks,
/// joined by a smooth min `blend` DIPs round, their edge smoothed over `soft` DIPs more, and how
/// much thinner the water over them is (`amount`, in the height map's depth; 0 off). Or, with a
/// `picture`, the engine's zone itself (`engine::host::Host::zone`: `w` × `h` pixels of 0..255,
/// on the frame's box from its top left, as the text was drawn).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shoal {
    pub marks: Vec<Mark>,
    pub blend: f32,
    pub soft: f32,
    pub amount: f32,
    pub picture: Option<(u32, u32, std::sync::Arc<Vec<u8>>)>,
}

impl Shoal {
    /// The signed distance to the marks at (`x`, `y`) DIPs, joined as the engine joins them,
    /// looking only `reach` DIPs out.
    pub fn distance(&self, x: f32, y: f32, reach: f32) -> f32 {
        let k = self.blend.max(0.0);
        let mut d = reach + k;
        for m in &self.marks {
            if x < m.left - d - k || x > m.right + d + k || y < m.top - d - k || y > m.bottom + d + k {
                continue;
            }
            d = engine::fluid::shallows::smooth_min(d, m.distance(x, y), k);
        }
        d.min(reach)
    }

    /// The cover (0 to 1) at each pixel of a picture `width` × `height` pixels whose box's top
    /// left is at (`left`, `top`) pixels, `scale` pixels a DIP: antialiased over a pixel and
    /// the softness more. Rows downward.
    pub fn pixels(&self, width: u32, height: u32, (left, top): (f32, f32), scale: f32) -> Vec<f32> {
        let (w, h) = (width as usize, height as usize);
        let mut out = vec![0f32; w * h];
        if let Some((zw, zh, zone)) = &self.picture {
            placed(&mut out, (w, h), (*zw as usize, *zh as usize, zone), (left, top));
            return out;
        }
        if self.marks.is_empty() || scale <= 0.0 {
            return out;
        }
        let edge = 1.0 / scale + 2.0 * self.soft.max(0.0);
        let reach = edge + self.blend.max(0.0);
        // Only where the marks (and their reach) are.
        let (l, t, r, b) = self.marks.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |(l, t, r, b), m| {
            (l.min(m.left), t.min(m.top), r.max(m.right), b.max(m.bottom))
        });
        let px = |d: f32, o: f32| (d * scale + o).floor().max(0.0) as usize;
        let (x0, x1) = (px(l - reach, left).min(w), (px(r + reach, left) + 1).min(w));
        let (y0, y1) = (px(t - reach, top).min(h), (px(b + reach, top) + 1).min(h));
        for y in y0..y1 {
            let dy = (y as f32 + 0.5 - top) / scale;
            for x in x0..x1 {
                let dx = (x as f32 + 0.5 - left) / scale;
                let d = self.distance(dx, dy, reach);
                out[y * w + x] = (0.5 - d / edge).clamp(0.0, 1.0);
            }
        }
        out
    }
}

/// The `zone` picture (`zw` × `zh`, 0..255) laid on `out` (`w` × `h`, 0..1) with its top left at
/// (`left`, `top`) pixels, read between its pixels where it falls between them.
fn placed(out: &mut [f32], (w, h): (usize, usize), (zw, zh, zone): (usize, usize, &[u8]), (left, top): (f32, f32)) {
    if zw == 0 || zh == 0 || zone.len() < zw * zh {
        return;
    }
    let at = |i: isize, j: isize| -> f32 {
        if i < 0 || j < 0 || i >= zw as isize || j >= zh as isize {
            0.0
        } else {
            f32::from(zone[j as usize * zw + i as usize]) / 255.0
        }
    };
    let (x0, y0) = ((left.floor().max(0.0) as usize).min(w), (top.floor().max(0.0) as usize).min(h));
    let (x1, y1) = (
        ((left + zw as f32).ceil().max(0.0) as usize + 1).min(w),
        ((top + zh as f32).ceil().max(0.0) as usize + 1).min(h),
    );
    for y in y0..y1 {
        let fy = y as f32 - top;
        let (j, ty) = (fy.floor() as isize, fy - fy.floor());
        for x in x0..x1 {
            let fx = x as f32 - left;
            let (i, tx) = (fx.floor() as isize, fx - fx.floor());
            let top_row = at(i, j) + (at(i + 1, j) - at(i, j)) * tx;
            let low_row = at(i, j + 1) + (at(i + 1, j + 1) - at(i, j + 1)) * tx;
            out[y * w + x] = top_row + (low_row - top_row) * ty;
        }
    }
}

thread_local! {
    /// The last pixels made (each drawing thread its own), and what they were made for.
    static PIXELS: std::cell::RefCell<Option<(PixelKey, std::sync::Arc<Vec<f32>>)>> = const { std::cell::RefCell::new(None) };
}

type PixelKey = (usize, u32, u32, u32, u32, u32);

/// [`Shoal::pixels`], made again only when the shoal or the picture changed: the liquid is drawn
/// every frame, its marks change only as the text or the tab does.
pub fn pixels(
    shoal: &std::sync::Arc<Shoal>,
    width: u32,
    height: u32,
    at: (f32, f32),
    scale: f32,
) -> std::sync::Arc<Vec<f32>> {
    let key = (std::sync::Arc::as_ptr(shoal) as usize, width, height, at.0.to_bits(), at.1.to_bits(), scale.to_bits());
    PIXELS.with(|last| {
        let mut last = last.borrow_mut();
        if let Some((k, made)) = last.as_ref()
            && *k == key
        {
            return made.clone();
        }
        let made = std::sync::Arc::new(shoal.pixels(width, height, at, scale));
        *last = Some((key, made.clone()));
        made
    })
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
    fn pixels_cover_a_mark_sharply_and_nothing_else() {
        let m = Mark { left: 10.0, top: 10.0, right: 30.0, bottom: 20.0, round: 0.0 };
        let s = Shoal { marks: vec![m], blend: 0.0, soft: 0.0, amount: 1.0, ..Default::default() };
        // 2 pixels a DIP, the box at (4, 6) pixels.
        let c = s.pixels(100, 60, (4.0, 6.0), 2.0);
        let at = |x: f32, y: f32| c[((y * 2.0 + 6.0) as usize) * 100 + (x * 2.0 + 4.0) as usize];
        assert_eq!(at(20.0, 15.0), 1.0);
        assert_eq!(at(5.0, 5.0), 0.0);
        // Sharp: a pixel in, all; a pixel out, none.
        assert_eq!(at(10.5, 15.0), 1.0);
        assert_eq!(at(9.0, 15.0), 0.0);
    }

    #[test]
    fn close_marks_melt_together() {
        let a = Mark { left: 0.0, top: 0.0, right: 10.0, bottom: 20.0, round: 0.0 };
        let b = Mark { left: 12.0, ..a };
        let b = Mark { right: 22.0, ..b };
        let hard = Shoal { marks: vec![a, b], blend: 0.0, soft: 0.0, amount: 1.0, ..Default::default() };
        let soft = Shoal { blend: 6.0, ..hard.clone() };
        assert!(hard.distance(11.0, 10.0, 50.0) > 0.0);
        assert!(soft.distance(11.0, 10.0, 50.0) < 0.0);
    }

    #[test]
    fn the_engines_zone_lies_on_the_picture_where_the_text_was_drawn() {
        // The engine's zone (its text map's alpha) is laid on the liquid's picture from the
        // frame's box's top left, a pixel for a pixel: the look's edge sits on the letters.
        let zone: Vec<u8> = (0..6 * 4).map(|k| if k % 6 >= 2 && k / 6 >= 1 { 255 } else { 0 }).collect();
        let s = Shoal { picture: Some((6, 4, std::sync::Arc::new(zone))), amount: 1.0, ..Default::default() };
        let px = s.pixels(20, 10, (3.0, 2.0), 1.0);
        let at = |x: usize, y: usize| px[y * 20 + x];
        assert_eq!(at(3, 2), 0.0, "the box's top left: the zone's first pixel");
        assert_eq!(at(5, 3), 1.0, "covered where the zone is");
        assert_eq!(at(8, 5), 1.0);
        assert_eq!(at(9, 5), 0.0, "and nothing past the box");
        assert_eq!(at(0, 0), 0.0);
        let half = s.pixels(20, 10, (3.5, 2.0), 1.0);
        assert!((half[3 * 20 + 5] - 0.5).abs() < 1e-6, "between its pixels, read between them");
    }
}
