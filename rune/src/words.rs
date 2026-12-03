//! The typed text as the liquid feels it: a picture of its cover (0..255) at device pixels, the
//! size of the input box, the letters where the box shows them (left, after `PAD`, on the box's
//! middle line). The engine holds the water over it shallow. Drawn with Inter Medium, as Goo lab's.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};

pub const FONT: &[u8] = include_bytes!("../assets/Inter-Medium.ttf");

/// Points from the well's left end to the text, and its size, for the tests.
#[cfg(test)]
pub const PAD: f32 = 20.0;
#[cfg(test)]
pub const SIZE: f32 = 20.0;

fn width<F: Font>(font: &impl ScaleFont<F>, text: &str) -> f32 {
    let mut x = 0.0;
    let mut last = None;
    for c in text.chars() {
        let g = font.glyph_id(c);
        if let Some(l) = last {
            x += font.kern(l, g);
        }
        x += font.h_advance(g);
        last = Some(g);
    }
    x
}

fn font() -> FontRef<'static> {
    FontRef::try_from_slice(FONT).expect("Inter Medium reads")
}

/// The cover picture, `w` × `h`, for `text` in a box `2 hx` × `2 hy` points at `dpr` device pixels
/// a point, `pad` points in from its left on the line `middle` points down from its top.
pub fn cover(text: &str, (hx, hy): (f32, f32), dpr: f32, (pad, middle): (f32, f32), size: f32) -> (u32, u32, Vec<u8>) {
    let font = font();
    let w = (2.0 * hx * dpr).ceil().max(1.0) as u32;
    let h = (2.0 * hy * dpr).ceil().max(1.0) as u32;
    let mut out = vec![0u8; (w * h) as usize];
    let px = size * dpr;
    let f = font.as_scaled(PxScale::from(px));
    let base = middle * dpr + (f.ascent() + f.descent()) / 2.0;
    let mut x = pad * dpr;
    let mut last = None;
    for c in text.chars() {
        let id = f.glyph_id(c);
        if let Some(l) = last {
            x += f.kern(l, id);
        }
        let g = id.with_scale_and_position(PxScale::from(px), point(x, base));
        if let Some(o) = font.outline_glyph(g) {
            let b = o.px_bounds();
            o.draw(|gx, gy, a| {
                let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                if px >= 0 && py >= 0 && (px as u32) < w && (py as u32) < h {
                    let i = (py as u32 * w + px as u32) as usize;
                    out[i] = out[i].max((a.clamp(0.0, 1.0) * 255.0).round() as u8);
                }
            });
        }
        x += f.h_advance(id);
        last = Some(id);
    }
    (w, h, out)
}

/// Where the text ends (the caret), points right of the box's middle.
pub fn caret(text: &str, hx: f32, pad: f32, size: f32) -> f32 {
    let font = font();
    let f = font.as_scaled(PxScale::from(size));
    (pad + width(&f, text)).min(2.0 * hx) - hx
}

/// How wide `text` is at `size` points.
pub fn text_width(text: &str, size: f32) -> f32 {
    let font = font();
    let f = font.as_scaled(PxScale::from(size));
    width(&f, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cover_holds_the_letters_after_the_pad() {
        let (w, h, c) = cover("oryx", (340.0, 28.0), 1.0, (PAD, 28.0), SIZE);
        assert_eq!((w, h), (680, 56));
        let col = |x: u32| (0..h).map(|y| c[(y * w + x) as usize] as u32).sum::<u32>();
        assert_eq!((0..PAD as u32 - 2).map(col).sum::<u32>(), 0, "nothing before the pad");
        assert!((PAD as u32..PAD as u32 + 40).map(col).sum::<u32>() > 0, "letters right after it");
    }

    #[test]
    fn the_caret_moves_right_as_text_is_typed() {
        assert!((caret("", 340.0, PAD, SIZE) - (PAD - 340.0)).abs() < 1e-3);
        assert!(caret("oryx", 340.0, PAD, SIZE) > caret("or", 340.0, PAD, SIZE));
    }
}
