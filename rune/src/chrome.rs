//! The launcher's drawn parts, as the GPUI Oryx draws them: its panels, their borders and the
//! shade inside their edges, the handles' plates and bars, the corners' marks and the side
//! buttons. Each is drawn on the processor by `oryx_win::raster` from the shapes
//! `oryx_win::shape` makes, the same code the GPUI Oryx draws with, in tiles kept by what they
//! show (`oryx_win::tiles`), so a change redraws only the tiles it reaches. The tiles go on screen
//! as images on whole pixels.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use oryx_win::raster::{self, Picture, Rgba};
use oryx_win::shape::Point;
use oryx_win::tiles;
use rune::{Color, El, Pixels, el};

/// Pictures drawn lately, by what they show, with their size in bytes.
#[derive(Default)]
pub struct Pictures {
    kept: RefCell<HashMap<u64, (Pixels, u64, usize)>>,
    bytes: Cell<usize>,
    frame: Cell<u64>,
}

/// How many frames a picture not drawn is kept for.
const KEEP_FRAMES: u64 = 240;

/// How many bytes of pictures are kept at most: past it, the ones not drawn this frame go, the
/// longest unused first. The tab moves every frame and the tiles round it with it, so without a
/// bound these would pile up (each tile up to 256 KB, on the processor and on the card).
const KEEP_BYTES: usize = 24 << 20;

impl Pictures {
    /// The picture kept for `key`, else drawn now.
    fn get(&self, key: u64, draw: impl FnOnce() -> Picture) -> Pixels {
        let frame = self.frame.get();
        let mut kept = self.kept.borrow_mut();
        if let Some((pixels, used, _)) = kept.get_mut(&key) {
            *used = frame;
            return pixels.clone();
        }
        let picture = draw();
        let size = picture.bgra.len();
        let pixels = to_pixels(&picture);
        kept.insert(key, (pixels.clone(), frame, size));
        self.bytes.set(self.bytes.get() + size);
        pixels
    }

    /// A frame is done: pictures long unused go, and any not drawn this frame while over the
    /// budget.
    pub fn end_frame(&self) {
        let frame = self.frame.get();
        self.frame.set(frame + 1);
        let mut kept = self.kept.borrow_mut();
        if self.bytes.get() > KEEP_BYTES {
            let mut old: Vec<(u64, u64, usize)> =
                kept.iter().filter(|(_, v)| v.1 < frame).map(|(k, v)| (v.1, *k, v.2)).collect();
            old.sort_unstable();
            for (_, key, size) in old {
                if self.bytes.get() <= KEEP_BYTES {
                    break;
                }
                kept.remove(&key);
                self.bytes.set(self.bytes.get() - size);
            }
        }
        if frame.is_multiple_of(60) {
            let mut gone = 0;
            kept.retain(|_, (_, used, size)| {
                let keep = frame - *used < KEEP_FRAMES;
                if !keep {
                    gone += *size;
                }
                keep
            });
            self.bytes.set(self.bytes.get() - gone);
        }
    }

    /// Lets every picture go (the launcher hidden).
    pub fn clear(&self) {
        self.kept.borrow_mut().clear();
        self.bytes.set(0);
    }
}

/// Rune's pixels from a picture (bgra, straight alpha).
fn to_pixels(picture: &Picture) -> Pixels {
    let mut rgba = picture.bgra.clone();
    for px in rgba.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    Pixels::from_rgba(picture.width.max(1), picture.height.max(1), rgba)
}

pub fn rgba(c: Color) -> Rgba {
    Rgba { r: c.r, g: c.g, b: c.b, a: c.a }
}

fn numbers_key(kind: &str, numbers: &[f32]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    kind.hash(&mut hasher);
    for n in numbers {
        n.to_bits().hash(&mut hasher);
    }
    hasher.finish()
}

fn colour_numbers(c: Rgba) -> [f32; 4] {
    [c.r, c.g, c.b, c.a]
}

/// A line one point wide in whole pixels.
pub fn hairline(scale: f32) -> f32 {
    crate::frame::hairline(scale)
}

/// A box in the window's points, snapped out to whole device pixels: its pixel left and top, and
/// its width and height in pixels.
#[derive(Clone, Copy, Debug)]
pub struct Snapped {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub scale: f32,
    /// Where the parent the images go in is, in the window's points.
    pub origin: (f32, f32),
}

impl Snapped {
    pub fn new((left, top, width, height): (f32, f32, f32, f32), scale: f32) -> Option<Snapped> {
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let x = (left * scale).round() as i32;
        let y = (top * scale).round() as i32;
        let r = ((left + width) * scale).round() as i32;
        let b = ((top + height) * scale).round() as i32;
        (r > x && b > y).then_some(Snapped { x, y, w: (r - x) as u32, h: (b - y) as u32, scale, origin: (0.0, 0.0) })
    }

    /// Points in the window to the box's pixels.
    pub fn place(&self, polygon: &[Point]) -> Vec<Point> {
        polygon.iter().map(|&(x, y)| (x * self.scale - self.x as f32, y * self.scale - self.y as f32)).collect()
    }

    /// An image element over the pixels `x`, `y`, `w`, `h` of this box.
    fn image(&self, pixels: &Pixels, (x, y, w, h): (u32, u32, u32, u32)) -> El {
        let s = self.scale;
        el().absolute((self.x as f32 + x as f32) / s - self.origin.0, (self.y as f32 + y as f32) / s - self.origin.1)
            .size(w as f32 / s, h as f32 / s)
            .pixels(pixels)
    }
}

/// A picture of `polygon` (pixels in `snapped`) drawn in tiles, each kept by `base` (what it's
/// drawn from but the shape) and the shape near it, within `margin` pixels.
fn tiled(
    pics: &Pictures,
    base: u64,
    snapped: &Snapped,
    polygon: &[Point],
    (tile, margin): ((u32, u32), f32),
    draw: impl Fn(&[Point], u32, u32) -> Picture,
) -> Vec<El> {
    let mut out = Vec::new();
    for part in tiles::grid(snapped.w, snapped.h, tile) {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (base, part.w, part.h).hash(&mut hasher);
        tiles::hash_shape(&mut hasher, polygon, part, margin);
        let pixels =
            pics.get(hasher.finish(), || draw(&tiles::local(polygon, (part.x as f32, part.y as f32)), part.w, part.h));
        out.push(snapped.image(&pixels, (part.x, part.y, part.w, part.h)));
    }
    out
}

/// `polygon` (points in the window) filled, with a border one point wide just inside its edge,
/// drawn over the box `bounds` (points in the window): only what of it lies in the box shows.
pub fn panel(
    pics: &Pictures,
    bounds: (f32, f32, f32, f32),
    polygon: &[Point],
    fill: Color,
    border: Option<Color>,
    scale: f32,
) -> Vec<El> {
    panel_in(pics, bounds, polygon, (fill, border), scale, (0.0, 0.0))
}

/// `panel`, its images placed in a parent at `origin` (points in the window).
pub fn panel_in(
    pics: &Pictures,
    bounds: (f32, f32, f32, f32),
    polygon: &[Point],
    (fill, border): (Color, Option<Color>),
    scale: f32,
    origin: (f32, f32),
) -> Vec<El> {
    let border = border.filter(|b| b.a > 0.0);
    if polygon.len() < 3 || (fill.a <= 0.0 && border.is_none()) {
        return Vec::new();
    }
    let Some(mut snapped) = Snapped::new(bounds, scale) else { return Vec::new() };
    snapped.origin = origin;
    let placed = snapped.place(polygon);
    let (fill, border) = (rgba(fill), border.map_or(Rgba::default(), rgba));
    let hair = hairline(scale);
    let numbers: Vec<f32> = colour_numbers(fill).into_iter().chain(colour_numbers(border)).chain([hair]).collect();
    let margin = hair + 3.0;
    tiled(
        pics,
        numbers_key("panel", &numbers),
        &snapped,
        &placed,
        ((tiles::TILE, tiles::TILE), margin),
        |polygon, w, h| raster::panel(polygon, w, h, hair, fill, border),
    )
}

/// The shade inside `polygon`'s edge over the box `bounds`, darkest at the edge and fading out
/// over `depth` points as light falling off does.
pub fn shade(
    pics: &Pictures,
    bounds: (f32, f32, f32, f32),
    polygon: &[Point],
    (strength, depth): (f32, f32),
    color: Color,
    scale: f32,
) -> Vec<El> {
    if strength <= 0.0 || depth <= 0.0 || color.a <= 0.0 || polygon.len() < 3 {
        return Vec::new();
    }
    let Some(snapped) = Snapped::new(bounds, scale) else { return Vec::new() };
    let placed = snapped.place(polygon);
    let (color, depth) = (rgba(color), depth * scale);
    let hair = hairline(scale);
    let numbers: Vec<f32> = colour_numbers(color).into_iter().chain([strength, depth, hair]).collect();
    let margin = hair + depth + 3.0;
    tiled(
        pics,
        numbers_key("shade", &numbers),
        &snapped,
        &placed,
        ((tiles::TILE, tiles::TILE), margin),
        |polygon, w, h| raster::shade(polygon, w, h, hair, depth, strength, color),
    )
}

/// Open lines, each `(points, colour)` in the window, `width` points wide with round ends.
pub fn lines(pics: &Pictures, lines: &[(Vec<Point>, Color)], width: f32, scale: f32) -> Vec<El> {
    let mut out = Vec::new();
    for (line, color) in lines {
        if line.is_empty() || color.a <= 0.0 {
            continue;
        }
        let pad = width / 2.0 + 1.0;
        let (l, t, r, b) = extent(line);
        let Some(snapped) = Snapped::new((l - pad, t - pad, r - l + pad * 2.0, b - t + pad * 2.0), scale) else {
            continue;
        };
        let placed = snapped.place(line);
        let (color, line_width) = (rgba(*color), width * scale);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        ("line", snapped.w, snapped.h).hash(&mut hasher);
        for n in colour_numbers(color).into_iter().chain([line_width]) {
            n.to_bits().hash(&mut hasher);
        }
        for &(x, y) in &placed {
            (x.to_bits(), y.to_bits()).hash(&mut hasher);
        }
        let pixels = pics.get(hasher.finish(), || raster::line(&placed, snapped.w, snapped.h, line_width, color));
        out.push(snapped.image(&pixels, (0, 0, snapped.w, snapped.h)));
    }
    out
}

/// A rounded box `bounds` (points in the window), corners `radii` (top left, top right, bottom
/// right, bottom left) blended by `smoothing`, filled, with its border if given.
pub fn surface(
    pics: &Pictures,
    bounds: (f32, f32, f32, f32),
    (radii, smoothing): ([f32; 4], f32),
    (fill, border): (Color, Option<Color>),
    scale: f32,
    origin: (f32, f32),
) -> Vec<El> {
    let (left, top, w, h) = bounds;
    if w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }
    let radii = radii.map(|r| r.min(w.min(h) / 2.0));
    let (start, segments) = oryx_win::shape::outline_corners(w, h, radii, smoothing);
    let polygon: Vec<Point> =
        oryx_win::shape::points(start, &segments, 16).into_iter().map(|(x, y)| (x + left, y + top)).collect();
    panel_in(pics, bounds, &polygon, (fill, border), scale, origin)
}

/// A strip `bounds` (points in the window) in `color`, fading out from one end: from the left
/// when `from_left`, else from the right.
pub fn fade(pics: &Pictures, bounds: (f32, f32, f32, f32), color: Color, from_left: bool, scale: f32) -> Option<El> {
    let snapped = Snapped::new(bounds, scale)?;
    let c = rgba(color);
    let key = numbers_key("fade", &[snapped.w as f32, c.r, c.g, c.b, c.a, from_left as u8 as f32]);
    let pixels = pics.get(key, || {
        let w = snapped.w;
        let mut bgra = Vec::with_capacity(w as usize * 4);
        for x in 0..w {
            let along = (x as f32 + 0.5) / w as f32;
            let a = c.a * if from_left { 1.0 - along } else { along };
            bgra.extend_from_slice(&[
                (c.b * 255.0).round() as u8,
                (c.g * 255.0).round() as u8,
                (c.r * 255.0).round() as u8,
                (a.clamp(0.0, 1.0) * 255.0).round() as u8,
            ]);
        }
        Picture { width: w, height: 1, bgra }
    });
    let s = snapped.scale;
    Some(
        el().absolute(snapped.x as f32 / s, snapped.y as f32 / s)
            .size(snapped.w as f32 / s, snapped.h as f32 / s)
            .pixels(&pixels),
    )
}

/// The left, top, right and bottom of `points`.
pub fn extent(points: &[Point]) -> (f32, f32, f32, f32) {
    points.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |(l, t, r, b), &(x, y)| {
        (l.min(x), t.min(y), r.max(x), b.max(y))
    })
}
