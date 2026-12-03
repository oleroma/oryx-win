//! The typed text as the launcher sets it, in Inter Medium: how wide it is, and where each letter
//! goes, for the liquid to feel the letters lying on it (Shallows).

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};

pub const FONT: &[u8] = include_bytes!("../assets/Inter-Medium.ttf");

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

/// Each of `text`'s letters with where it starts and ends, points from the text's left, at `size`
/// points: where the input sets them.
pub fn letters(text: &str, size: f32) -> Vec<(char, f32, f32)> {
    let font = font();
    let f = font.as_scaled(PxScale::from(size));
    let mut x = 0.0;
    let mut last = None;
    text.chars()
        .map(|c| {
            let g = f.glyph_id(c);
            if let Some(l) = last {
                x += f.kern(l, g);
            }
            let left = x;
            x += f.h_advance(g);
            last = Some(g);
            (c, left, x)
        })
        .collect()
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
    fn the_letters_follow_each_other_as_wide_as_the_text() {
        let letters = letters("oryx", 18.0);
        assert_eq!(letters.len(), 4);
        assert!(letters.windows(2).all(|w| w[1].1 >= w[0].1 && w[0].2 > w[0].1));
        assert!((letters[3].2 - text_width("oryx", 18.0)).abs() < 1e-3);
    }
}
