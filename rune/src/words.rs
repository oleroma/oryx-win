//! The typed text and the tab's label as the launcher sets them (Inter Medium, laid out by
//! Rune's own text system): how wide they are, where each letter goes, and the cover of their
//! letters the liquid feels lying on it (Shallows).

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use rune::tok::TextStyle;

pub const FONT: &[u8] = include_bytes!("../assets/Inter-Medium.ttf");

/// The prompt's text size, points, and weight.
pub const INPUT_SIZE: f32 = 18.0;
pub const INPUT_WEIGHT: f32 = 500.0;

fn font() -> FontRef<'static> {
    FontRef::try_from_slice(FONT).expect("Inter Medium reads")
}

/// How wide `text` is set in `style`, points: as Rune lays it out and draws it.
pub fn text_width(text: &str, style: TextStyle) -> f32 {
    rune::text::advance(text, style)
}

/// Where each of `text`'s letters starts, points from its left, set in `style`: as Rune lays it
/// out (its kerning and spacing), so the letters drawn here land on the ones it draws.
pub fn positions(text: &str, style: TextStyle) -> Vec<f32> {
    text.char_indices().map(|(at, _)| if at == 0 { 0.0 } else { text_width(&text[..at], style) }).collect()
}

/// `font`'s scale for text `size` px: an em `size` px (ab_glyph's `PxScale` is the font's
/// height, ascent to descent).
fn em(font: &FontRef<'_>, size: f32) -> PxScale {
    let height = font.height_unscaled();
    let per_em = font.units_per_em().unwrap_or(height);
    PxScale::from(size * height / per_em)
}

/// What lies on the liquid, as Goo lab gives the engine its text (`engine::host::Host::set_text`):
/// lines of text and boxes, points from the frame box's top left.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lying {
    /// Each line: its text, its left, the middle of its line, and its size, points.
    pub lines: Vec<(String, f32, f32, f32)>,
    /// Boxes (an icon's tile): left, top, width, height, points.
    pub boxes: Vec<[f32; 4]>,
    /// Parts with shallow zones of their own (`engine::host::Host::set_text_parts`): the box
    /// holding each (left, top, width, height, points), and whether its zone is a circle round
    /// that box (an icon's round backplate) or a box round what the cover holds there (a label).
    pub parts: Vec<([f32; 4], bool)>,
}

/// The cover of what lies on the liquid: its letters (as Rune sets them) and boxes drawn at
/// `scale` device px a point into a picture of the box (`size_of`, points) a device px a texel:
/// 0..255 how much of each they cover.
pub fn cover(lying: &Lying, size_of: (f32, f32), scale: f32) -> (u32, u32, Vec<u8>) {
    let (w, h) = ((size_of.0 * scale).ceil().max(1.0) as u32, (size_of.1 * scale).ceil().max(1.0) as u32);
    let mut out = vec![0u8; (w * h) as usize];
    for &[x, y, bw, bh] in &lying.boxes {
        let (x0, y0) = ((x * scale).max(0.0) as u32, (y * scale).max(0.0) as u32);
        let (x1, y1) = (((x + bw) * scale).ceil().min(w as f32) as u32, ((y + bh) * scale).ceil().min(h as f32) as u32);
        for py in y0..y1 {
            out[(py * w + x0) as usize..(py * w + x1.max(x0)) as usize].fill(255);
        }
    }
    let font = font();
    for (text, left, middle, size) in &lying.lines {
        letters(&font, (text, *left, *middle, *size), scale, (w, h), &mut out);
    }
    (w, h, out)
}

/// The parts of what lies on the liquid with zones of their own, in the cover's device px
/// (`scale` a point), each kept `margin` points round.
pub fn parts(lying: &Lying, scale: f32, margin: f32) -> Vec<engine::host::Part> {
    lying
        .parts
        .iter()
        .map(|&([x, y, w, h], circle)| engine::host::Part {
            x0: x * scale,
            y0: y * scale,
            x1: (x + w) * scale,
            y1: (y + h) * scale,
            circle,
            margin,
        })
        .collect()
}

/// One line's letters (its text, left, middle and size, points) drawn into `out` (`w` × `h`).
fn letters(
    font: &FontRef<'_>,
    (text, left, middle, size): (&str, f32, f32, f32),
    scale: f32,
    (w, h): (u32, u32),
    out: &mut [u8],
) {
    let f = font.as_scaled(em(font, size * scale));
    let style = TextStyle::new(size, INPUT_WEIGHT);
    // The line's letters sit with their ascent and descent round its middle, each where
    // Rune sets it.
    let base = middle * scale + (f.ascent() + f.descent()) / 2.0;
    for (c, at) in text.chars().zip(positions(text, style)) {
        let id = f.glyph_id(c);
        let glyph = id.with_scale_and_position(f.scale(), ab_glyph::point((left + at) * scale, base));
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Rune's text system with Oryx's font, as the launcher has it.
    fn fonts() -> rune::text::FontsGuard {
        rune::text::with_fonts(&[FONT], ("Inter", "Inter"))
    }

    #[test]
    fn the_texts_cover_is_its_letters_in_the_boxs_device_px() {
        let _fonts = fonts();
        let lying = Lying { lines: vec![("oryx".into(), 10.0, 20.0, 18.0)], ..Lying::default() };
        let (w, h, c) = cover(&lying, (100.0, 40.0), 1.5);
        assert_eq!((w, h), (150, 60));
        let covered = |x0: u32, x1: u32| (x0..x1).any(|x| (0..h).any(|y| c[(y * w + x) as usize] > 128));
        let end = ((10.0 + text_width("oryx", TextStyle::new(18.0, INPUT_WEIGHT))) * 1.5) as u32;
        assert!(covered(15, end), "the letters are drawn");
        assert!(!covered(end + 2, w), "nothing past the text");
        let rows: Vec<u32> = (0..h).filter(|&y| (0..w).any(|x| c[(y * w + x) as usize] > 0)).collect();
        let mid = (rows[0] + rows[rows.len() - 1]) as f32 / 2.0;
        assert!((mid - 30.0).abs() < 6.0, "round the line's middle: {mid}");
    }

    /// Olex 2026-12-15 (build 276): "text and its shallow frame are misaligned. after some length,
    /// carret goes far past shallow area". The cover set its letters a fifth narrower than Rune
    /// draws them (ab_glyph's scale is the font's height, not its em): a long line's cover ended
    /// far short of the caret. It ends where the drawn text does, however long.
    #[test]
    fn a_long_lines_cover_ends_where_the_drawn_text_does() {
        let _fonts = fonts();
        let text = "how far does a long prompt typed into oryx reach before its shallows stop";
        let style = TextStyle::new(INPUT_SIZE, INPUT_WEIGHT);
        let drawn = text_width(text, style);
        let lying = Lying { lines: vec![(text.into(), 0.0, 20.0, INPUT_SIZE)], ..Lying::default() };
        let (w, h, c) = cover(&lying, (drawn + 40.0, 40.0), 1.0);
        let last = (0..w).rev().find(|&x| (0..h).any(|y| c[(y * w + x) as usize] > 64)).unwrap() as f32;
        assert!((last - drawn).abs() < 3.0, "the cover ends at {last}, the text at {drawn}");
        let at = positions(text, style);
        assert_eq!(at.len(), text.chars().count());
        assert!(at.windows(2).all(|p| p[1] > p[0]), "each letter after the last");
    }
}
