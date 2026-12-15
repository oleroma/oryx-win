//! The typed text as the launcher sets it, in Inter Medium: how wide it is, and where each letter
//! goes, for the liquid to feel the letters lying on it (Shallows).

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};

pub const FONT: &[u8] = include_bytes!("../assets/Inter-Medium.ttf");

/// The prompt's text size, points.
pub const INPUT_SIZE: f32 = 18.0;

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

/// The text's cover as Goo lab gives the engine its text (`engine::host::Host::set_text`): the
/// `lines` (each its text, its left and the middle of its line, points from the frame box's top
/// left) drawn at `size` points, `scale` device px a point, into a picture of the box (`size_of`,
/// points) a device px a texel: 0..255 how much of each the letters cover.
pub fn cover(lines: &[(String, f32, f32)], size: f32, size_of: (f32, f32), scale: f32) -> (u32, u32, Vec<u8>) {
    let (w, h) = ((size_of.0 * scale).ceil().max(1.0) as u32, (size_of.1 * scale).ceil().max(1.0) as u32);
    let mut out = vec![0u8; (w * h) as usize];
    let font = font();
    let f = font.as_scaled(PxScale::from(size * scale));
    for (text, left, middle) in lines {
        // The line's letters sit with their ascent and descent round its middle.
        let base = middle * scale + (f.ascent() + f.descent()) / 2.0;
        let mut x = left * scale;
        let mut last = None;
        for c in text.chars() {
            let id = f.glyph_id(c);
            if let Some(l) = last {
                x += f.kern(l, id);
            }
            let glyph = id.with_scale_and_position(f.scale(), ab_glyph::point(x, base));
            x += f.h_advance(id);
            last = Some(id);
            let Some(outlined) = font.outline_glyph(glyph) else { continue };
            let b = outlined.px_bounds();
            outlined.draw(|gx, gy, v| {
                let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                if px >= 0 && py >= 0 && (px as u32) < w && (py as u32) < h {
                    let k = (py as u32 * w + px as u32) as usize;
                    out[k] = out[k].max((v.clamp(0.0, 1.0) * 255.0).round() as u8);
                }
            });
        }
    }
    (w, h, out)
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
    fn the_texts_cover_is_its_letters_in_the_boxs_device_px() {
        let (w, h, c) = cover(&[("oryx".into(), 10.0, 20.0)], 18.0, (100.0, 40.0), 1.5);
        assert_eq!((w, h), (150, 60));
        let covered = |x0: u32, x1: u32| (x0..x1).any(|x| (0..h).any(|y| c[(y * w + x) as usize] > 128));
        let end = ((10.0 + text_width("oryx", 18.0)) * 1.5) as u32;
        assert!(covered(15, end), "the letters are drawn");
        assert!(!covered(end + 2, w), "nothing past the text");
        let rows: Vec<u32> = (0..h).filter(|&y| (0..w).any(|x| c[(y * w + x) as usize] > 0)).collect();
        let mid = (rows[0] + rows[rows.len() - 1]) as f32 / 2.0;
        assert!((mid - 30.0).abs() < 6.0, "round the line's middle: {mid}");
    }

    #[test]
    fn the_letters_follow_each_other_as_wide_as_the_text() {
        let letters = letters("oryx", 18.0);
        assert_eq!(letters.len(), 4);
        assert!(letters.windows(2).all(|w| w[1].1 >= w[0].1 && w[0].2 > w[0].1));
        assert!((letters[3].2 - text_width("oryx", 18.0)).abs() < 1e-3);
    }
}
