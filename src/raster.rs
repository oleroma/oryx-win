//! Oryx's shapes drawn into pixels on the CPU, with exact smoothing at their edges.
//!
//! The GPU draws curved shapes with four samples a pixel, so an edge's soft pixels only come in
//! five shades, and a thin border steps along its curve, worse on some GPUs than others. Here
//! each pixel's shade comes from how far its centre is from the edge (a distance field), the
//! way GPUI draws its own rounded boxes: a smooth edge with every shade, the same on every GPU.
//! Shapes are drawn at the screen's own pixels, so straight sides fall on pixel edges and stay
//! sharp.

/// A point in pixels, x to the right and y down.
pub type Point = (f32, f32);

/// A colour, each part 0 to 1, not premultiplied.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

/// A drawn picture: `width` by `height` pixels, in rows from the top, each pixel blue, green,
/// red and alpha bytes, not premultiplied (as GPUI takes images).
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl Picture {
    fn new(width: u32, height: u32) -> Self {
        Self { width, height, bgra: vec![0; width as usize * height as usize * 4] }
    }

    /// Alpha of the pixel at `x`, `y`, 0 to 255.
    pub fn alpha(&self, x: u32, y: u32) -> u8 {
        self.bgra[(y as usize * self.width as usize + x as usize) * 4 + 3]
    }

    /// Sets a pixel from premultiplied colour and its alpha.
    fn put(&mut self, i: usize, colour: (f32, f32, f32), a: f32) {
        put(&mut self.bgra[i * 4..i * 4 + 4], colour, a);
    }
}

/// Sets the pixel `bgra` from premultiplied colour and its alpha.
fn put(bgra: &mut [u8], (r, g, b): (f32, f32, f32), a: f32) {
    if a <= 0.0 {
        return;
    }
    // Rounded by adding a half: a cast holds the number within a byte, and nothing here is
    // below nought.
    let scale = 255.0 / a;
    let byte = |v: f32| (v * scale + 0.5) as u8;
    bgra.copy_from_slice(&[byte(b), byte(g), byte(r), (a * 255.0 + 0.5) as u8]);
}

/// How much of a pixel lies inside an edge whose centre is `distance` pixels inside it.
fn coverage(distance: f32) -> f32 {
    (distance + 0.5).clamp(0.0, 1.0)
}

/// A filled polygon `width` by `height` pixels: `fill` inside, with a `border` line `border_width`
/// pixels wide just inside its edge, over the fill.
pub fn panel(polygon: &[Point], width: u32, height: u32, border_width: f32, fill: Rgba, border: Rgba) -> Picture {
    let mut picture = Picture::new(width, height);
    let border_width = if border.a > 0.0 { border_width.max(0.0) } else { 0.0 };
    let reach = border_width + 2.0;
    let field = signed_field(polygon, width, height, reach);
    // Deep inside, every pixel is the fill: worked out once.
    let solid = {
        let mut one = Picture::new(1, 1);
        one.put(0, (fill.r * fill.a, fill.g * fill.a, fill.b * fill.a), fill.a);
        [one.bgra[0], one.bgra[1], one.bgra[2], one.bgra[3]]
    };
    for (i, &d) in field.iter().enumerate() {
        if d >= reach {
            picture.bgra[i * 4..i * 4 + 4].copy_from_slice(&solid);
            continue;
        }
        let all = coverage(d);
        if all <= 0.0 {
            continue;
        }
        let band = all - coverage(d - border_width);
        let (under, over) = (fill.a * all, border.a * band);
        let a = over + under * (1.0 - over);
        let mix = |f: f32, b: f32| b * over + f * under * (1.0 - over);
        picture.put(i, (mix(fill.r, border.r), mix(fill.g, border.g), mix(fill.b, border.b)), a);
    }
    picture
}

/// The shade inside a polygon's edge, past a border `border_width` pixels wide: darkest
/// there, `strength` × 0.6 of `color`, fading out over `depth` pixels as the square of the way
/// in, the way light falls off.
pub fn shade(
    polygon: &[Point],
    width: u32,
    height: u32,
    border_width: f32,
    depth: f32,
    strength: f32,
    color: Rgba,
) -> Picture {
    let mut picture = Picture::new(width, height);
    if depth <= 0.0 || strength <= 0.0 {
        return picture;
    }
    let field = signed_field(polygon, width, height, border_width + depth + 2.0);
    for (i, &d) in field.iter().enumerate() {
        let inside = d - border_width;
        let shown = coverage(inside);
        if shown <= 0.0 || inside >= depth + 0.5 {
            continue;
        }
        let into = (inside.max(0.0) / depth).min(1.0);
        let a = color.a * strength * 0.6 * (1.0 - into).powi(2) * shown;
        if a > 0.0 {
            picture.put(i, (color.r * a, color.g * a, color.b * a), a);
        }
    }
    picture
}

/// One layer of light shining in from an edge: full over `spread` pixels in, then fading out
/// over `blur` more as the square of the way, in `color`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub spread: f32,
    pub blur: f32,
    pub color: Rgba,
}

impl Light {
    /// How far in this light reaches, in pixels.
    pub fn reach(&self) -> f32 {
        self.spread.max(0.0) + self.blur.max(0.0)
    }
}

/// How deep each pixel is inside a shape, from its signed distance `field`, with the creases
/// smoothed: where two edges meet at a point, how deep a pixel is turns sharply along the line
/// between them, and light shining in by depth shows that line as a crease. A blur `radius`
/// pixels wide rounds the depth there, as a blurred shadow rounds its corners, and leaves it
/// as it is along a straight edge and at the edge itself.
pub fn smooth_depths(field: &[f32], width: u32, height: u32, radius: u32) -> Vec<f32> {
    let depths: Vec<f32> = field.iter().map(|d| d.max(0.0)).collect();
    if radius == 0 || width == 0 || height == 0 {
        return depths;
    }
    use rayon::prelude::*;
    let (w, h) = (width as usize, height as usize);
    let r = radius as isize;
    let span = (2 * r + 1) as f32;
    // A box blur twice over, across then down, from running sums: close to a soft blur. Rows
    // all at once; down, each row sums the rows round it.
    let across = |from: &[f32], to: &mut [f32]| {
        to.par_chunks_mut(w).zip(from.par_chunks(w)).for_each(|(to, from)| {
            let edge = |i: isize| from[i.clamp(0, w as isize - 1) as usize];
            let mut sum: f32 = (-r..=r).map(edge).sum();
            for (i, out) in to.iter_mut().enumerate() {
                *out = sum / span;
                sum += edge(i as isize + r + 1) - edge(i as isize - r);
            }
        });
    };
    let down = |from: &[f32], to: &mut [f32]| {
        to.par_chunks_mut(w).enumerate().for_each(|(y, out)| {
            out.fill(0.0);
            for k in -r..=r {
                let line = (y as isize + k).clamp(0, h as isize - 1) as usize;
                for (o, v) in out.iter_mut().zip(&from[line * w..(line + 1) * w]) {
                    *o += v;
                }
            }
            for o in out.iter_mut() {
                *o /= span;
            }
        });
    };
    let (mut a, mut b) = (depths.clone(), vec![0.0; depths.len()]);
    for _ in 0..2 {
        across(&a, &mut b);
        down(&b, &mut a);
    }
    // The blur only ever rounds a crease down; near the edge, where it would lift, the true
    // depth stays.
    depths.iter().zip(a).map(|(&d, smooth)| d.min(smooth)).collect()
}

/// The liquid lighting a glowing frame: the more it churns (`stir`, 0 calm, around 1 churning),
/// the brighter the light burns and the deeper it reaches. `amount` 0 is even light.
#[derive(Clone, Copy, Debug, Default)]
pub struct Relief {
    pub amount: f32,
    pub stir: f32,
}

impl Relief {
    /// How bright, around 1, and how many times as deep as it would be, the light is.
    pub fn light(self) -> (f32, f32) {
        if self.amount <= 0.0 {
            return (1.0, 1.0);
        }
        let moving = self.stir / (self.stir + 1.0);
        let bright = 1.0 + self.amount * 2.0 * moving;
        let deep = 1.0 + self.amount * 2.4 * moving;
        (bright, deep.clamp(0.25, DEEPEST))
    }
}

/// The most times deeper than its own reach a flickering light shines in: a glow's distance
/// field has to reach that far.
pub const DEEPEST: f32 = 3.0;

/// An open line through `points`, `line_width` pixels wide with round ends.
pub fn line(points: &[Point], width: u32, height: u32, line_width: f32, color: Rgba) -> Picture {
    let mut picture = Picture::new(width, height);
    let half = line_width / 2.0;
    let segments: Vec<(Point, Point)> = match points {
        [] => Vec::new(),
        [only] => vec![(*only, *only)],
        _ => points.windows(2).map(|pair| (pair[0], pair[1])).collect(),
    };
    let reach = half + 2.0;
    for (i, d) in distances(&segments, width, height, reach).into_iter().enumerate() {
        let a = color.a * coverage(half - d);
        if a > 0.0 {
            picture.put(i, (color.r * a, color.g * a, color.b * a), a);
        }
    }
    picture
}

/// How far each pixel's centre is inside `polygon`, negative outside, at most `reach` either
/// way.
pub fn signed_field(polygon: &[Point], width: u32, height: u32, reach: f32) -> Vec<f32> {
    let n = polygon.len();
    if n < 3 {
        return vec![-reach; width as usize * height as usize];
    }
    let segments: Vec<(Point, Point)> = (0..n).map(|i| (polygon[i], polygon[(i + 1) % n])).collect();
    use rayon::prelude::*;
    let mut field = distances(&segments, width, height, reach);
    // Inside or out, row by row (all rows at once): where the row's centre line crosses the
    // edges.
    field.par_chunks_mut(width as usize).enumerate().for_each(|(y, row)| {
        let centre = y as f32 + 0.5;
        let mut crossings: Vec<f32> = segments
            .iter()
            .filter(|(a, b)| (a.1 <= centre) != (b.1 <= centre))
            .map(|&(a, b)| a.0 + (b.0 - a.0) * (centre - a.1) / (b.1 - a.1))
            .collect();
        crossings.sort_by(f32::total_cmp);
        let mut next = 0;
        for (x, d) in row.iter_mut().enumerate() {
            let centre = x as f32 + 0.5;
            while next < crossings.len() && crossings[next] <= centre {
                next += 1;
            }
            if next % 2 == 0 {
                *d = -*d;
            }
        }
    });
    field
}

/// How far each pixel's centre is from the nearest of `segments`, at most `reach`.
fn distances(segments: &[(Point, Point)], width: u32, height: u32, reach: f32) -> Vec<f32> {
    // The picture is split into cells, each listing the segments that come within reach of it,
    // so a pixel only looks at the few edges near it.
    const CELL: u32 = 16;
    let mut out = vec![reach; width as usize * height as usize];
    if segments.is_empty() || width == 0 || height == 0 {
        return out;
    }
    let (columns, rows) = (width.div_ceil(CELL) as usize, height.div_ceil(CELL) as usize);
    let mut cells: Vec<Vec<u32>> = vec![Vec::new(); columns * rows];
    let cell_of = |v: f32, count: usize| ((v / CELL as f32).floor().max(0.0) as usize).min(count - 1);
    for (i, &(a, b)) in segments.iter().enumerate() {
        let (left, right) = (a.0.min(b.0) - reach, a.0.max(b.0) + reach);
        let (top, bottom) = (a.1.min(b.1) - reach, a.1.max(b.1) + reach);
        if right < 0.0 || bottom < 0.0 || left > width as f32 || top > height as f32 {
            continue;
        }
        for row in cell_of(top, rows)..=cell_of(bottom, rows) {
            for column in cell_of(left, columns)..=cell_of(right, columns) {
                cells[row * columns + column].push(i as u32);
            }
        }
    }
    // Each band of cells' rows at once.
    use rayon::prelude::*;
    out.par_chunks_mut((width * CELL) as usize).enumerate().for_each(|(row, band)| {
        for column in 0..columns {
            let near = &cells[row * columns + column];
            if near.is_empty() {
                continue;
            }
            let (left, top) = (column as u32 * CELL, row as u32 * CELL);
            for y in top..(top + CELL).min(height) {
                for x in left..(left + CELL).min(width) {
                    let p = (x as f32 + 0.5, y as f32 + 0.5);
                    let d = near.iter().fold(f32::MAX, |d, &i| {
                        let (a, b) = segments[i as usize];
                        d.min(to_segment_squared(p, a, b))
                    });
                    band[((y - top) * width + x) as usize] = d.sqrt().min(reach);
                }
            }
        }
    });
    out
}

/// What cuts a window, such as a web page's, to `polygon` with a smooth edge, when the window
/// can only be cut along whole pixels: `rects` (left, top, right, bottom) are the pixels it
/// keeps, every one the shape touches, and `corners` are pictures to lay over it, each at its
/// left and top, of `edge` (what's around the shape) as thick as the pixel lies outside the
/// shape. Straight sides on pixel edges need none, so they're only where the edge curves.
pub struct Edge {
    pub rects: Vec<[u32; 4]>,
    pub corners: Vec<(u32, u32, Picture)>,
}

pub fn edge(polygon: &[Point], width: u32, height: u32, edge: Rgba) -> Edge {
    let field = signed_field(polygon, width, height, 1.0);
    let (w, h) = (width as usize, height as usize);
    let kept = |d: f32| coverage(d) > 0.0;
    // Rows the same as the one above join it in one rect.
    let mut rects: Vec<[u32; 4]> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    let mut last: Vec<(u32, u32)> = Vec::new();
    for y in 0..h {
        let row = &field[y * w..(y + 1) * w];
        let mut runs = Vec::new();
        let mut x = 0;
        while x < w {
            if kept(row[x]) {
                let start = x;
                while x < w && kept(row[x]) {
                    x += 1;
                }
                runs.push((start as u32, x as u32));
            } else {
                x += 1;
            }
        }
        if runs == last {
            for &i in &open {
                rects[i][3] = y as u32 + 1;
            }
        } else {
            open.clear();
            for &(left, right) in &runs {
                open.push(rects.len());
                rects.push([left, y as u32, right, y as u32 + 1]);
            }
            last = runs;
        }
    }
    // The soft pixels, a box round them in each quarter.
    let mut boxes = [[u32::MAX, u32::MAX, 0, 0]; 4];
    for y in 0..h {
        for x in 0..w {
            let c = coverage(field[y * w + x]);
            if c > 0.0 && c < 1.0 {
                let quarter = usize::from(x * 2 >= w) + 2 * usize::from(y * 2 >= h);
                let b = &mut boxes[quarter];
                b[0] = b[0].min(x as u32);
                b[1] = b[1].min(y as u32);
                b[2] = b[2].max(x as u32 + 1);
                b[3] = b[3].max(y as u32 + 1);
            }
        }
    }
    let corners = boxes
        .into_iter()
        .filter(|b| b[0] < b[2])
        .map(|[left, top, right, bottom]| {
            let mut picture = Picture::new(right - left, bottom - top);
            for y in top..bottom {
                for x in left..right {
                    let c = coverage(field[y as usize * w + x as usize]);
                    if c > 0.0 && c < 1.0 {
                        let a = edge.a * (1.0 - c);
                        let i = ((y - top) * (right - left) + (x - left)) as usize;
                        picture.put(i, (edge.r * a, edge.g * a, edge.b * a), a);
                    }
                }
            }
            (left, top, picture)
        })
        .collect();
    Edge { rects, corners }
}

/// The square of the distance from `p` to the segment from `a` to `b`.
fn to_segment_squared(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (px, py) = (p.0 - a.0, p.1 - a.1);
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 { ((px * dx + py * dy) / length).clamp(0.0, 1.0) } else { 0.0 };
    let (ex, ey) = (px - t * dx, py - t * dy);
    ex * ex + ey * ey
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stirred_liquid_burns_brighter_and_deeper_up_to_the_deepest() {
        let light = |amount, stir| Relief { amount, stir }.light();
        assert_eq!(light(0.0, 5.0), (1.0, 1.0), "no flicker, even light");
        assert_eq!(light(0.4, 0.0), (1.0, 1.0), "calm");
        let (little, much) = (light(0.4, 0.5), light(0.4, 2.0));
        assert!(1.0 < little.0 && little.0 < much.0 && 1.0 < little.1 && little.1 < much.1);
        assert_eq!(light(1.0, 1e6).1, DEEPEST);
    }

    const WHITE: Rgba = Rgba { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    const GREY: Rgba = Rgba { r: 0.5, g: 0.5, b: 0.5, a: 1.0 };

    fn rect(l: f32, t: f32, r: f32, b: f32) -> Vec<Point> {
        vec![(l, t), (r, t), (r, b), (l, b)]
    }

    #[test]
    fn straight_sides_on_pixel_edges_are_sharp() {
        let picture = panel(&rect(0.0, 0.0, 10.0, 8.0), 10, 8, 1.0, GREY, WHITE);
        for x in 0..10 {
            for y in 0..8 {
                assert_eq!(picture.alpha(x, y), 255, "{x},{y}");
            }
        }
        // The border is exactly the outer pixel ring, the fill everything inside it.
        let px = |x: u32, y: u32| picture.bgra[((y * 10 + x) * 4) as usize];
        assert_eq!(px(0, 4), 255);
        assert_eq!(px(9, 4), 255);
        assert_eq!(px(4, 0), 255);
        assert_eq!(px(4, 7), 255);
        assert_eq!(px(1, 4), 128);
        assert_eq!(px(4, 1), 128);
    }

    #[test]
    fn an_edge_through_a_pixel_half_covers_it() {
        let picture = panel(&rect(0.0, 0.0, 4.5, 4.0), 6, 4, 0.0, WHITE, Rgba::default());
        assert_eq!(picture.alpha(3, 2), 255);
        assert_eq!(picture.alpha(4, 2), 128);
        assert_eq!(picture.alpha(5, 2), 0);
    }

    #[test]
    fn a_circle_fades_smoothly_at_its_edge() {
        let polygon: Vec<Point> = (0..256)
            .map(|i| {
                let t = std::f32::consts::TAU * i as f32 / 256.0;
                (20.3 + 15.0 * t.cos(), 19.6 + 15.0 * t.sin())
            })
            .collect();
        let picture = panel(&polygon, 40, 40, 0.0, WHITE, Rgba::default());
        // Many shades at the edge, not four samples' five.
        let mut shades: Vec<u8> = (0..40 * 40).map(|i| picture.alpha(i % 40, i / 40)).collect();
        shades.sort_unstable();
        shades.dedup();
        assert!(shades.len() > 20, "{} shades", shades.len());
        assert_eq!(picture.alpha(20, 20), 255);
        assert_eq!(picture.alpha(0, 0), 0);
    }

    #[test]
    fn shade_is_darkest_at_the_edge_and_fades_in() {
        let picture = shade(&rect(0.0, 0.0, 40.0, 40.0), 40, 40, 1.0, 10.0, 1.0, Rgba { a: 1.0, ..Default::default() });
        assert_eq!(picture.alpha(0, 20), 0, "none over the border");
        let (a, b, c) = (picture.alpha(1, 20), picture.alpha(5, 20), picture.alpha(15, 20));
        assert!(a > b && b > 0 && c == 0, "{a} {b} {c}");
    }

    #[test]
    fn lines_have_round_ends() {
        let picture = line(&[(5.0, 10.0), (25.0, 10.0)], 30, 20, 4.0, WHITE);
        assert_eq!(picture.alpha(15, 10), 255);
        assert_eq!(picture.alpha(15, 13), 0);
        // Round past each end: the cap reaches out along the line but not across its corners.
        assert!(picture.alpha(3, 10) > 200);
        assert_eq!(picture.alpha(3, 12), 0);
    }

    #[test]
    fn smoothing_rounds_a_corner_crease_but_keeps_straight_depths() {
        let square = rect(0.0, 0.0, 60.0, 60.0);
        let field = signed_field(&square, 60, 60, 40.0);
        let depths = smooth_depths(&field, 60, 60, 4);
        // Along the middle of a side, as it was.
        assert!((depths[30 * 60 + 10] - field[30 * 60 + 10]).abs() < 0.01);
        // On the corner's diagonal, the crease, it's rounded down.
        assert!(depths[10 * 60 + 10] < field[10 * 60 + 10] - 0.2);
    }

    #[test]
    fn concave_shapes_fill_only_inside() {
        // An L.
        let polygon = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 4.0), (4.0, 4.0), (4.0, 10.0), (0.0, 10.0)];
        let picture = panel(&polygon, 10, 10, 0.0, WHITE, Rgba::default());
        assert_eq!(picture.alpha(2, 8), 255);
        assert_eq!(picture.alpha(8, 2), 255);
        assert_eq!(picture.alpha(8, 8), 0);
    }
    #[test]
    fn an_edge_keeps_every_pixel_the_shape_touches_and_softens_only_its_curves() {
        let (start, segments) = crate::shape::outline_corners(100.0, 80.0, [20.0; 4], 0.6);
        let polygon = crate::shape::points(start, &segments, 16);
        let edge = edge(&polygon, 100, 80, Rgba { r: 1.0, g: 0.0, b: 0.0, a: 1.0 });
        let field = signed_field(&polygon, 100, 80, 1.0);
        let kept = |x: u32, y: u32| edge.rects.iter().any(|r| x >= r[0] && x < r[2] && y >= r[1] && y < r[3]);
        for y in 0..80 {
            for x in 0..100 {
                assert_eq!(kept(x, y), coverage(field[(y * 100 + x) as usize]) > 0.0, "at {x}, {y}");
            }
        }
        // The straight middle is one rect, so the window's cut stays small.
        assert!(edge.rects.len() < 80, "{} rects", edge.rects.len());
        // One picture a corner, small, soft only where the curve is.
        assert_eq!(edge.corners.len(), 4);
        for (left, top, picture) in &edge.corners {
            assert!(picture.width <= 34 && picture.height <= 34, "{}x{}", picture.width, picture.height);
            assert!(picture.bgra.iter().any(|&b| b > 0));
            for y in 0..picture.height {
                for x in 0..picture.width {
                    let a = picture.alpha(x, y);
                    if a > 0 {
                        assert!(a < 255 && kept(left + x, top + y));
                    }
                }
            }
        }
    }
}
