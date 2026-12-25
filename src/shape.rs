//! The outline of Oryx's buttons and panels: a rectangle with rounded corners. With equal
//! sides and a corner radius of half a side it's a circle; any other sides and radius morph it
//! into any rounded rectangle.
//!
//! A plain round corner is a quarter circle: where it meets the straight side, the curvature
//! jumps from none to the circle's, which the eye catches as a slight kink. `smoothing` blends
//! each corner into its sides instead, so the curvature grows smoothly from the straight side
//! into the corner and back (curvature continuous, the corners Apple's and Figma's designs use):
//! 0 is the plain quarter circle, 1 the smoothest blend. The blend takes room along the sides,
//! so where a side is too short for it, it's blended less; a circle has none to spare and stays
//! a circle.

/// A point, in whatever units the rectangle is given in, x to the right and y down.
pub type Point = (f32, f32);

/// The buttons at the input row's ends: Esc's at the left, Open's at the right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideButton {
    Esc,
    Open,
}

/// One piece of the outline, from where the last one ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    Line(Point),
    /// A cubic Bézier curve through its two control points to its end.
    Cubic(Point, Point, Point),
}

/// The outline of a `width` by `height` rectangle with corners of `radius`, blended by
/// `smoothing` (0 to 1), clockwise from the top side. Starts at the first point, ends back
/// there.
pub fn outline(width: f32, height: f32, radius: f32, smoothing: f32) -> (Point, Vec<Segment>) {
    outline_corners(width, height, [radius; 4], smoothing)
}

/// The same with a radius of its own for each corner, in CSS's order: top left, top right,
/// bottom right, bottom left. Rounding only one side's corners to half the height makes a
/// half pill.
pub fn outline_corners(width: f32, height: f32, radii: [f32; 4], smoothing: f32) -> (Point, Vec<Segment>) {
    let (width, height) = (width.max(0.0), height.max(0.0));
    let budget = width.min(height) / 2.0;
    let smoothing = smoothing.clamp(0.0, 1.0);
    let corner = |radius: f32| Corner::new(radius.clamp(0.0, budget), smoothing, budget);
    let [top_left, top_right, bottom_right, bottom_left] = radii;
    // Each corner, clockwise from the top right: its shape, where it is, the way along the
    // side into it, and the way out along the next.
    let corners = [
        (corner(top_right), (width, 0.0), (1.0, 0.0), (0.0, 1.0)),
        (corner(bottom_right), (width, height), (0.0, 1.0), (-1.0, 0.0)),
        (corner(bottom_left), (0.0, height), (-1.0, 0.0), (0.0, -1.0)),
        (corner(top_left), (0.0, 0.0), (0.0, -1.0), (1.0, 0.0)),
    ];
    let start_of = |(corner, at, into, _): (Corner, Point, Point, Point)| {
        (at.0 - into.0 * corner.reach, at.1 - into.1 * corner.reach)
    };
    let start = start_of(corners[0]);
    let mut segments = Vec::with_capacity(16);
    for (i, &(corner, _, into, out)) in corners.iter().enumerate() {
        let from = start_of(corners[i]);
        if i > 0 {
            segments.push(Segment::Line(from));
        }
        // From the corner's own frame (along the side, then across it) to the rectangle's.
        let place = |(x, y): Point| (from.0 + into.0 * x + out.0 * y, from.1 + into.1 * x + out.1 * y);
        for piece in corner.pieces() {
            segments.push(match piece {
                Segment::Line(p) => Segment::Line(place(p)),
                Segment::Cubic(a, b, c) => Segment::Cubic(place(a), place(b), place(c)),
            });
        }
    }
    segments.push(Segment::Line(start));
    (start, segments)
}

/// How far in from both sides a corner `radius` round reaches where it crosses the corner's
/// diagonal, on a `width` by `height` rectangle blended by `smoothing`: where a grip sits on
/// the curve itself. A quarter circle's is about 0.29 of its radius.
pub fn diagonal_inset(width: f32, height: f32, radius: f32, smoothing: f32) -> f32 {
    let (start, segments) = outline(width, height, radius, smoothing);
    points(start, &segments, 64)
        .into_iter()
        .filter(|&(x, y)| x <= width / 2.0 && y <= height / 2.0)
        .min_by(|a, b| (a.0 - a.1).abs().total_cmp(&(b.0 - b.1).abs()))
        .map_or(0.0, |(x, y)| (x + y) / 2.0)
}

/// Points along an outline, `per_curve` along each curve: a polygon close to it, for where only
/// straight edges will do, like a window's region.
pub fn points(start: Point, segments: &[Segment], per_curve: usize) -> Vec<Point> {
    let mut points = vec![start];
    let mut at = start;
    for segment in segments {
        match *segment {
            Segment::Line(to) => {
                points.push(to);
                at = to;
            }
            Segment::Cubic(p, q, to) => {
                let steps = per_curve.max(1);
                for i in 1..=steps {
                    let t = i as f32 / steps as f32;
                    let u = 1.0 - t;
                    let mix = |a: f32, b: f32, c: f32, d: f32| {
                        u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
                    };
                    points.push((mix(at.0, p.0, q.0, to.0), mix(at.1, p.1, q.1, to.1)));
                }
                at = to;
            }
        }
    }
    points
}

/// Where a horizontal line `y` down crosses a polygon: its leftmost and rightmost points
/// there, or None above or below it.
pub fn span_at(polygon: &[Point], y: f32) -> Option<(f32, f32)> {
    let mut span: Option<(f32, f32)> = None;
    for (i, &(x0, y0)) in polygon.iter().enumerate() {
        let (x1, y1) = polygon[(i + 1) % polygon.len()];
        if (y0 - y1).abs() < f32::EPSILON {
            if (y0 - y).abs() < 1e-3 {
                for x in [x0, x1] {
                    span = Some(span.map_or((x, x), |(a, b)| (a.min(x), b.max(x))));
                }
            }
            continue;
        }
        if (y - y0) * (y - y1) <= 0.0 {
            let x = x0 + (x1 - x0) * (y - y0) / (y1 - y0);
            span = Some(span.map_or((x, x), |(a, b)| (a.min(x), b.max(x))));
        }
    }
    span
}

/// The part of a convex polygon between the heights `top` and `bottom`: a band cut across
/// it, straight where it was cut.
pub fn band(polygon: &[Point], top: f32, bottom: f32) -> Vec<Point> {
    fn clip(polygon: &[Point], keep: impl Fn(Point) -> bool, cross: impl Fn(Point, Point) -> Point) -> Vec<Point> {
        let mut out = Vec::with_capacity(polygon.len() + 2);
        for (i, &a) in polygon.iter().enumerate() {
            let b = polygon[(i + 1) % polygon.len()];
            match (keep(a), keep(b)) {
                (true, true) => out.push(b),
                (true, false) => out.push(cross(a, b)),
                (false, true) => {
                    out.push(cross(a, b));
                    out.push(b);
                }
                (false, false) => {}
            }
        }
        out
    }
    let at = |line: f32| {
        move |a: Point, b: Point| {
            let t = if (b.1 - a.1).abs() < f32::EPSILON { 0.0 } else { (line - a.1) / (b.1 - a.1) };
            (a.0 + (b.0 - a.0) * t, line)
        }
    };
    let below = clip(polygon, |p| p.1 >= top, at(top));
    if below.is_empty() {
        return below;
    }
    clip(&below, |p| p.1 <= bottom, at(bottom))
}

/// How far inside a `width` by `height` rectangle with corners `radius` round a point is,
/// negative outside: about, for a blended corner.
pub fn depth_inside(width: f32, height: f32, radius: f32, (x, y): Point) -> f32 {
    let radius = radius.clamp(0.0, width.min(height) / 2.0);
    let (hw, hh) = (width / 2.0, height / 2.0);
    let qx = (x - hw).abs() - (hw - radius);
    let qy = (y - hh).abs() - (hh - radius);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    -(outside + qx.max(qy).min(0.0) - radius)
}

/// Points along each corner's curve on a polygon of the outline of a `width` by `height`
/// rectangle, about `spacing` apart, with the corner each is on: 0 top left, 1 top right,
/// 2 bottom right, 3 bottom left. Points on the straight sides are left out.
pub fn along_corners(polygon: &[Point], width: f32, height: f32, spacing: f32) -> Vec<(Point, usize)> {
    let mut out: Vec<(Point, usize)> = Vec::new();
    for &(x, y) in polygon {
        let straight = x.abs() < 0.5 || y.abs() < 0.5 || (x - width).abs() < 0.5 || (y - height).abs() < 0.5;
        if straight {
            continue;
        }
        let corner = match (x < width / 2.0, y < height / 2.0) {
            (true, true) => 0,
            (false, true) => 1,
            (false, false) => 2,
            (true, false) => 3,
        };
        let far = out
            .iter()
            .rev()
            .find(|(_, c)| *c == corner)
            .is_none_or(|&((px, py), _)| ((px - x).powi(2) + (py - y).powi(2)).sqrt() >= spacing);
        if far {
            out.push(((x, y), corner));
        }
    }
    out
}

/// One corner's shape, after Figma's corner smoothing: a straight-to-curved blend, the middle
/// of the circle, and the blend back out, symmetric about the corner's diagonal.
#[derive(Clone, Copy, Debug)]
struct Corner {
    radius: f32,
    /// How far from the corner along each side the corner begins.
    reach: f32,
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    /// How much of the quarter circle is left in the middle, in radians.
    arc: f32,
}

impl Corner {
    fn new(radius: f32, smoothing: f32, budget: f32) -> Self {
        // The blend reaches further along the sides; where they're too short, it blends less.
        let smoothing = if radius > 0.0 { smoothing.min((budget / radius - 1.0).max(0.0)) } else { 0.0 };
        let reach = ((1.0 + smoothing) * radius).min(budget.max(radius));
        let arc = std::f32::consts::FRAC_PI_2 * (1.0 - smoothing);
        let chord = (arc / 2.0).sin() * radius * std::f32::consts::SQRT_2;
        let alpha = (std::f32::consts::FRAC_PI_2 - arc) / 2.0;
        let to_arc = radius * (alpha / 2.0).tan();
        let beta = std::f32::consts::FRAC_PI_4 * smoothing;
        let c = to_arc * beta.cos();
        let d = c * beta.tan();
        let b = ((reach - chord - c - d) / 3.0).max(0.0);
        Self { radius, reach, a: 2.0 * b, b, c, d, arc }
    }

    /// The corner in its own frame: x along the side into it, from where it begins, and y across,
    /// into the shape.
    fn pieces(&self) -> Vec<Segment> {
        let Corner { radius, reach, a, b, c, d, arc } = *self;
        if radius <= 0.0 {
            return vec![Segment::Line((reach, 0.0))];
        }
        let mut pieces = Vec::with_capacity(4);
        // Into the curve.
        let arc_from = (a + b + c, d);
        if a + b + c > 0.0 {
            pieces.push(Segment::Cubic((a, 0.0), (a + b, 0.0), arc_from));
        }
        // The circle's middle part, around its centre, as one cubic (a quarter circle at most).
        let centre = (reach - radius, radius);
        let from = -std::f32::consts::FRAC_PI_2 + (std::f32::consts::FRAC_PI_2 - arc) / 2.0;
        let to = from + arc;
        if arc > 0.0 {
            let k = 4.0 / 3.0 * (arc / 4.0).tan() * radius;
            let at = |t: f32| (centre.0 + radius * t.cos(), centre.1 + radius * t.sin());
            let (p, q) = (at(from), at(to));
            pieces.push(Segment::Cubic(
                (p.0 - k * from.sin(), p.1 + k * from.cos()),
                (q.0 + k * to.sin(), q.1 - k * to.cos()),
                q,
            ));
        }
        // And out of it: the way in, mirrored across the corner's diagonal and run backwards.
        if a + b + c > 0.0 {
            pieces.push(Segment::Cubic((reach, reach - a - b), (reach, reach - a), (reach, reach)));
        }
        pieces
    }
}

/// The middle stretch of each corner's curve on `polygon` (the outline of a `width` by
/// `height` rectangle), moved `inset` inward: at most `length` long, for a corner's handle to
/// be drawn along. Indexed by corner as `along_corners`; a square corner has none.
pub fn corner_marks(polygon: &[Point], width: f32, height: f32, inset: f32, length: f32) -> [Vec<Point>; 4] {
    let inner = grow(polygon, -inset);
    let mut curves: [Vec<Point>; 4] = Default::default();
    for (&(x, y), &moved) in polygon.iter().zip(&inner) {
        let straight = x.abs() < 0.5 || y.abs() < 0.5 || (x - width).abs() < 0.5 || (y - height).abs() < 0.5;
        if straight {
            continue;
        }
        let corner = match (x < width / 2.0, y < height / 2.0) {
            (true, true) => 0,
            (false, true) => 1,
            (false, false) => 2,
            (true, false) => 3,
        };
        curves[corner].push(moved);
    }
    curves.map(|curve| {
        let mut along = vec![0.0f32];
        for pair in curve.windows(2) {
            let step = ((pair[1].0 - pair[0].0).powi(2) + (pair[1].1 - pair[0].1).powi(2)).sqrt();
            along.push(along.last().copied().unwrap_or(0.0) + step);
        }
        let total = along.last().copied().unwrap_or(0.0);
        if curve.len() < 2 || total <= 0.0 {
            return Vec::new();
        }
        let (from, to) = (((total - length) / 2.0).max(0.0), ((total + length) / 2.0).min(total));
        // Points spread evenly along the stretch, between the polygon's own: on a big corner
        // they're further apart than the stretch is long.
        const STEPS: usize = 8;
        (0..=STEPS)
            .map(|i| {
                let at = from + (to - from) * i as f32 / STEPS as f32;
                let k = along.partition_point(|&a| a < at).clamp(1, curve.len() - 1);
                let (a, b) = (curve[k - 1], curve[k]);
                let span = along[k] - along[k - 1];
                let t = if span > 0.0 { ((at - along[k - 1]) / span).clamp(0.0, 1.0) } else { 0.0 };
                (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
            })
            .collect()
    })
}

/// A frame set `inset` in from a `width` wide shape's sides, from `top` to `bottom` (the
/// frame's own edges), its corners `radius` round: a rectangle with, given `tab` (`left`,
/// `right`, `tab_top`), a tab rising from its top edge there, its top corners `tab_round`
/// round, meeting the edge in curves `fillet` round that bend the other way. A tab with no
/// room for the curves at a side runs straight down that side. Clockwise.
pub fn inset_tab_frame(
    width: f32,
    (top, bottom): (f32, f32),
    tab: Option<(f32, f32, f32)>,
    (radius, fillet): (f32, f32),
    tab_round: f32,
    inset: f32,
) -> Vec<Point> {
    const STEPS: usize = 12;
    let (left, right) = (inset, width - inset);
    if right - left < 1.0 || bottom - top < 1.0 {
        return Vec::new();
    }
    let mut out: Vec<Point> = Vec::new();
    // A quarter turn round `centre` from `from` to `to` degrees, y down.
    let arc = |out: &mut Vec<Point>, (cx, cy): Point, r: f32, from: f32, to: f32| {
        for i in 0..=STEPS {
            let a = (from + (to - from) * i as f32 / STEPS as f32).to_radians();
            out.push((cx + r * a.cos(), cy + r * a.sin()));
        }
    };
    let tab = tab.filter(|(l, r, t)| r - l > 1.0 && top - t > 1.0);
    let Some((tab_left, tab_right, tab_top)) = tab else {
        let r = radius.min((right - left) / 2.0).min((bottom - top) / 2.0).max(0.0);
        arc(&mut out, (left + r, top + r), r, 180.0, 270.0);
        arc(&mut out, (right - r, top + r), r, 270.0, 360.0);
        arc(&mut out, (right - r, bottom - r), r, 0.0, 90.0);
        arc(&mut out, (left + r, bottom - r), r, 90.0, 180.0);
        return out;
    };
    let (tab_left, tab_right) = (tab_left.max(left), tab_right.min(right));
    let round = tab_round.min((tab_right - tab_left) / 2.0).min(top - tab_top).max(0.0);
    let r = radius.min((bottom - top) / 2.0).max(0.0);
    let f = fillet.min((top - tab_top - round).max(0.0)).max(0.0);
    // Room at each side for the frame's corner and the curve into the tab, else flush.
    let flush_left = tab_left - left < r + f;
    let flush_right = right - tab_right < r + f;
    let (tab_left, tab_right) = (if flush_left { left } else { tab_left }, if flush_right { right } else { tab_right });
    if flush_left {
        arc(&mut out, (left + round, tab_top + round), round, 180.0, 270.0);
    } else {
        arc(&mut out, (left + r, top + r), r, 180.0, 270.0);
        arc(&mut out, (tab_left - f, top - f), f, 90.0, 0.0);
        arc(&mut out, (tab_left + round, tab_top + round), round, 180.0, 270.0);
    }
    if flush_right {
        arc(&mut out, (right - round, tab_top + round), round, 270.0, 360.0);
    } else {
        arc(&mut out, (tab_right - round, tab_top + round), round, 270.0, 360.0);
        arc(&mut out, (tab_right + f, top - f), f, 180.0, 90.0);
        arc(&mut out, (right - r, top + r), r, 270.0, 360.0);
    }
    arc(&mut out, (right - r, bottom - r), r, 0.0, 90.0);
    arc(&mut out, (left + r, bottom - r), r, 90.0, 180.0);
    out
}

/// A tab rising out of the straight top edge of `body` (a clockwise polygon whose top edge
/// lies at `top`), as a browser's tab rises out of its toolbar: from `left` to `right`, up to
/// `tab_top`, its top corners `round` round, meeting the edge in curves `fillet` round that
/// bend the other way. One outline for both, clockwise. Where the tab doesn't fit across the
/// edge, it's narrowed to fit; with no top edge, `body` comes back as it is.
pub fn with_tab(
    body: &[Point],
    top: f32,
    (left, right, tab_top): (f32, f32, f32),
    round: f32,
    fillet: f32,
) -> Vec<Point> {
    let n = body.len();
    let Some(at) = (0..n).find(|&i| {
        let (a, b) = (body[i], body[(i + 1) % n]);
        (a.1 - top).abs() < 0.01 && (b.1 - top).abs() < 0.01 && b.0 > a.0 + 0.5
    }) else {
        return body.to_vec();
    };
    let (edge_left, edge_right) = (body[at].0, body[(at + 1) % n].0);
    let (left, right) = (left.max(edge_left), right.min(edge_right));
    let high = top - tab_top;
    if right - left < 1.0 || high < 0.5 {
        return body.to_vec();
    }
    let round = round.min((right - left) / 2.0).min(high).max(0.0);
    // The bends into the edge, narrower where the tab nears the edge's ends.
    let fillet_left = fillet.min(left - edge_left).min(high - round).max(0.0);
    let fillet_right = fillet.min(edge_right - right).min(high - round).max(0.0);
    let arc = |centre: Point, radius: f32, from: f32, to: f32, out: &mut Vec<Point>| {
        const STEPS: usize = 12;
        for i in 0..=STEPS {
            let turn = from + (to - from) * i as f32 / STEPS as f32;
            out.push((centre.0 + radius * turn.cos(), centre.1 + radius * turn.sin()));
        }
    };
    use std::f32::consts::{FRAC_PI_2, PI};
    let mut tab = Vec::new();
    // Up out of the edge on the left, bending the other way.
    arc((left - fillet_left, top - fillet_left), fillet_left, FRAC_PI_2, 0.0, &mut tab);
    // The top corners.
    arc((left + round, tab_top + round), round, PI, PI + FRAC_PI_2, &mut tab);
    arc((right - round, tab_top + round), round, -FRAC_PI_2, 0.0, &mut tab);
    // Down into the edge on the right.
    arc((right + fillet_right, top - fillet_right), fillet_right, PI, FRAC_PI_2, &mut tab);
    let mut out = Vec::with_capacity(n + tab.len());
    out.extend_from_slice(&body[..=at]);
    out.extend(tab);
    out.extend_from_slice(&body[at + 1..]);
    out
}

/// The outline of a line through `line` drawn `half` wide each side with round ends, as a
/// polygon: the shape a stroke with round caps covers, for a window's region.
pub fn capsule(line: &[Point], half: f32) -> Vec<Point> {
    let line: Vec<Point> = line.iter().copied().fold(Vec::new(), |mut kept, p| {
        if kept.last().is_none_or(|&(x, y): &Point| (x - p.0).hypot(y - p.1) > 1e-3) {
            kept.push(p);
        }
        kept
    });
    let Some(&first) = line.first() else { return Vec::new() };
    if line.len() < 2 || half <= 0.0 {
        // A dot.
        return (0..16)
            .map(|i| {
                let turn = std::f32::consts::TAU * i as f32 / 16.0;
                (first.0 + half * turn.cos(), first.1 + half * turn.sin())
            })
            .collect();
    }
    let way = |a: Point, b: Point| {
        let length = (b.0 - a.0).hypot(b.1 - a.1);
        ((b.0 - a.0) / length, (b.1 - a.1) / length)
    };
    let n = line.len();
    // Each point's offset to the left of the way the line goes, mitred where it bends.
    let offsets: Vec<Point> = (0..n)
        .map(|i| {
            let before = way(line[i.saturating_sub(1).min(n - 2)], line[i.saturating_sub(1).min(n - 2) + 1]);
            let after = way(line[i.min(n - 2)], line[i.min(n - 2) + 1]);
            let (mx, my) = (before.0 + after.0, before.1 + after.1);
            let length = mx.hypot(my).max(1e-4);
            let (dx, dy) = (mx / length, my / length);
            let cos = (dx * after.0 + dy * after.1).max(0.3);
            (dy * half / cos, -dx * half / cos)
        })
        .collect();
    const CAP: usize = 8;
    let mut out = Vec::with_capacity(n * 2 + CAP * 2);
    out.extend(line.iter().zip(&offsets).map(|(p, o)| (p.0 + o.0, p.1 + o.1)));
    // Round the far end, from the left side to the right.
    let cap = |centre: Point, from: Point, out: &mut Vec<Point>| {
        let start = from.1.atan2(from.0);
        for i in 1..CAP {
            let turn = start + std::f32::consts::PI * i as f32 / CAP as f32;
            out.push((centre.0 + half * turn.cos(), centre.1 + half * turn.sin()));
        }
    };
    let last = n - 1;
    let end_left = (offsets[last].0, offsets[last].1);
    cap(line[last], end_left, &mut out);
    out.extend(line.iter().zip(&offsets).rev().map(|(p, o)| (p.0 - o.0, p.1 - o.1)));
    cap(line[0], (-offsets[0].0, -offsets[0].1), &mut out);
    out
}

/// `polygon` pushed outward by `by` everywhere, each point along the bisector of its two
/// edges' outward normals, so every edge moves out by `by`; works whichever way it winds.
pub fn grow(polygon: &[Point], by: f32) -> Vec<Point> {
    let n = polygon.len();
    if n < 3 || by == 0.0 {
        return polygon.to_vec();
    }
    let area: f32 = (0..n)
        .map(|i| {
            let (a, b) = (polygon[i], polygon[(i + 1) % n]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum();
    // Outward is to the right of each edge when the points go round clockwise in y-down terms
    // (positive area), to the left otherwise.
    let side = if area > 0.0 { 1.0 } else { -1.0 };
    let normal = |a: Point, b: Point| -> Option<Point> {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = (dx * dx + dy * dy).sqrt();
        (length > 1e-4).then_some((side * dy / length, -side * dx / length))
    };
    (0..n)
        .map(|i| {
            let here = polygon[i];
            let before = (1..n).map(|k| polygon[(i + n - k) % n]).find(|p| normal(*p, here).is_some());
            let after = (1..n).map(|k| polygon[(i + k) % n]).find(|p| normal(here, *p).is_some());
            let (Some(before), Some(after)) = (before, after) else { return here };
            let (Some(a), Some(b)) = (normal(before, here), normal(here, after)) else { return here };
            let (mx, my) = (a.0 + b.0, a.1 + b.1);
            let cos = (mx * a.0 + my * a.1) / (mx * mx + my * my).sqrt().max(1e-4);
            let length = (mx * mx + my * my).sqrt();
            if length < 1e-4 || cos < 0.2 {
                return (here.0 + a.0 * by, here.1 + a.1 * by);
            }
            let reach = by / cos;
            (here.0 + mx / length * reach, here.1 + my / length * reach)
        })
        .collect()
}

/// A panel's outline: its size, and its corners' radius and how they blend.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelOutline {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub smoothing: f32,
}

/// How the side buttons look: the gap that keeps them off the panel, how far they reach past
/// its sides, their height, and their round outer ends' radius and smoothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SideLook {
    pub gap: f32,
    pub stick: f32,
    pub height: f32,
    pub round: f32,
    pub smoothing: f32,
}

/// A side button's place: its left and top from the panel's top left, its size, and its outline
/// from its own top left.
#[derive(Clone, Debug, PartialEq)]
pub struct SidePiece {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub outline: Vec<Point>,
}

/// Where a side button goes, `top` down the panel, and its shape: esc and open are the two ends
/// of one pill wider than the panel, with the panel's shape, grown by the gap, cut out of it.
/// Each end keeps the pill's round outer end, and its inner side follows the panel's curve at
/// the gap. None where the panel leaves nothing of it.
pub fn side_piece(panel: PanelOutline, top: f32, button: SideButton, look: SideLook) -> Option<SidePiece> {
    let PanelOutline { width: w, height: h, radius: r, smoothing: panel_smoothing } = panel;
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let (gap, tall) = (look.gap, look.height);
    let (start, segments) = outline(w + gap * 2.0, h + gap * 2.0, r + gap.max(0.0), panel_smoothing);
    let grown: Vec<Point> = points(start, &segments, 32).into_iter().map(|(x, y)| (x - gap, y - gap)).collect();
    // The pill reaches past the panel's sides as far as they reach anywhere along the row, so
    // the curve never cuts into a button: as it comes in, the two come closer with it.
    let (from, to) = (0..=8)
        .filter_map(|i| span_at(&grown, top + tall * i as f32 / 8.0))
        .fold(None, |all: Option<(f32, f32)>, (a, b)| Some(all.map_or((a, b), |(x, y)| (x.min(a), y.max(b)))))
        .unwrap_or((-gap, w + gap));
    let (start, segments) = outline(to - from + look.stick * 2.0, tall, look.round, look.smoothing);
    let pill: Vec<Point> =
        points(start, &segments, 16).into_iter().map(|(x, y)| (x + from - look.stick, y + top)).collect();
    let (mut outer, mut inner) = (Vec::new(), Vec::new());
    // Four rows a DIP, so the round outer end stays round where it turns flat.
    let steps = (tall * 4.0).ceil() as usize;
    for step in 0..=steps {
        let y = top + tall * step as f32 / steps as f32;
        let Some((pill_left, pill_right)) = span_at(&pill, y) else { continue };
        // Past the panel's top or bottom the button has nothing to sit beside: without this a
        // row there ran the pill's whole width, a line under the panel.
        let Some((cut_left, cut_right)) = span_at(&grown, y) else { continue };
        let (a, b) = match button {
            SideButton::Esc => (pill_left, cut_left),
            SideButton::Open => (cut_right, pill_right),
        };
        if b - a > 0.5 {
            let (out_x, in_x) = match button {
                SideButton::Esc => (a, b),
                SideButton::Open => (b, a),
            };
            outer.push((out_x, y));
            inner.push((in_x, y));
        }
    }
    if outer.len() < 2 {
        return None;
    }
    let mut polygon = outer;
    polygon.extend(inner.into_iter().rev());
    let left = polygon.iter().map(|p| p.0).fold(f32::MAX, f32::min);
    let right = polygon.iter().map(|p| p.0).fold(f32::MIN, f32::max);
    let outline = polygon.into_iter().map(|(x, y)| (x - left, y - top)).collect();
    Some(SidePiece { left, top, width: right - left, height: tall, outline })
}

#[cfg(test)]
mod tests {
    #[test]
    fn inset_tab_frame_keeps_its_inset_and_goes_flush_at_the_row_start() {
        let frame = inset_tab_frame(200.0, (40.0, 100.0), Some((54.0, 116.0, 4.0)), (10.0, 10.0), 10.0, 4.0);
        let (xs, ys): (Vec<f32>, Vec<f32>) = frame.iter().copied().unzip();
        assert!(xs.iter().all(|x| (4.0 - 0.01..=196.01).contains(x)));
        assert!(ys.iter().all(|y| (4.0 - 0.01..=100.01).contains(y)));
        // The tab's sides, set in.
        assert!(frame.iter().any(|&(x, y)| (x - 54.0).abs() < 0.01 && y < 40.0 && y > 14.0));
        assert!(frame.iter().any(|&(x, y)| (x - 116.0).abs() < 0.01 && y < 40.0 && y > 14.0));
        // A tab at the start runs straight down the frame's left side.
        let flush = inset_tab_frame(200.0, (40.0, 100.0), Some((4.0, 66.0, 4.0)), (10.0, 10.0), 10.0, 4.0);
        assert!(flush.iter().filter(|p| (p.0 - 4.0).abs() < 0.01).all(|p| p.1 >= 14.0 - 0.01 && p.1 <= 90.01));
        assert!(flush.iter().any(|&(x, y)| (x - 4.0).abs() < 0.01 && (y - 14.0).abs() < 0.01));
    }

    use super::*;

    fn end(segment: &Segment) -> Point {
        match *segment {
            Segment::Line(to) | Segment::Cubic(_, _, to) => to,
        }
    }

    #[test]
    fn equal_sides_and_half_a_side_make_a_circle() {
        for smoothing in [0.0, 0.6, 1.0] {
            let (start, segments) = outline(40.0, 40.0, 20.0, smoothing);
            for (x, y) in points(start, &segments, 16) {
                let off = ((x - 20.0).powi(2) + (y - 20.0).powi(2)).sqrt() - 20.0;
                assert!(off.abs() < 0.02, "{smoothing}: {off} off the circle at {x},{y}");
            }
        }
    }

    #[test]
    fn stays_closed_inside_its_rectangle_and_joins_smoothly() {
        for (w, h, r, s) in
            [(120.0, 36.0, 10.0, 0.6), (120.0, 36.0, 18.0, 1.0), (80.0, 80.0, 0.0, 1.0), (50.0, 30.0, 8.0, 0.0)]
        {
            let (start, segments) = outline(w, h, r, s);
            assert_eq!(end(segments.last().unwrap()), start);
            for (x, y) in points(start, &segments, 16) {
                assert!((-0.01..=w + 0.01).contains(&x) && (-0.01..=h + 0.01).contains(&y), "{x},{y} outside");
            }
            // Where one piece meets the next, both go the same way: no kinks.
            let mut from = start;
            let mut ways = Vec::new();
            for segment in &segments {
                let (first, last, to) = match *segment {
                    Segment::Line(to) => (to, from, to),
                    Segment::Cubic(p, q, to) => (p, q, to),
                };
                let way = |a: Point, b: Point| {
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    let len = (dx * dx + dy * dy).sqrt();
                    if len < 1e-4 { None } else { Some((dx / len, dy / len)) }
                };
                ways.push((way(from, first), way(last, to)));
                from = to;
            }
            for pair in ways.windows(2) {
                if let (Some(out), Some(into)) = (pair[0].1, pair[1].0) {
                    assert!(out.0 * into.0 + out.1 * into.1 > 0.999, "kink: {out:?} then {into:?}");
                }
            }
        }
    }

    #[test]
    fn rounds_only_the_corners_asked_for() {
        // A half pill: left corners half the height, right ones square.
        let (start, segments) = outline_corners(70.0, 56.0, [28.0, 0.0, 0.0, 28.0], 0.6);
        let points = points(start, &segments, 16);
        assert!(points.contains(&(70.0, 0.0)) && points.contains(&(70.0, 56.0)), "square right corners");
        for (x, y) in points.iter().copied().filter(|&(x, _)| x < 28.0) {
            let off = ((x - 28.0).powi(2) + (y - 28.0).powi(2)).sqrt();
            assert!((off - 28.0).abs() < 0.05, "{x},{y} off the round left end");
        }
        assert_eq!(end(segments.last().unwrap()), start);
    }

    #[test]
    fn smoothing_reaches_further_along_the_sides() {
        let plain = Corner::new(10.0, 0.0, 50.0);
        let smooth = Corner::new(10.0, 0.6, 50.0);
        assert!((plain.reach - 10.0).abs() < 1e-4);
        assert!((smooth.reach - 16.0).abs() < 1e-4);
        // The circle's part ends where the way out begins.
        for corner in [plain, smooth, Corner::new(10.0, 1.0, 50.0)] {
            let pieces = corner.pieces();
            let Segment::Cubic(_, _, arc_end) = pieces[pieces.len().saturating_sub(2).min(1)] else { panic!() };
            let Corner { reach, a, b, c, d, .. } = corner;
            let want = if a + b + c > 0.0 { (reach - d, reach - a - b - c) } else { (reach, reach) };
            assert!((arc_end.0 - want.0).abs() < 1e-3 && (arc_end.1 - want.1).abs() < 1e-3, "{arc_end:?} {want:?}");
        }
        // With too little side for the blend, it blends less.
        assert!((Corner::new(10.0, 1.0, 12.0).reach - 12.0).abs() < 1e-4);
    }

    #[test]
    fn finds_where_the_corner_crosses_its_diagonal() {
        let circle = diagonal_inset(400.0, 300.0, 100.0, 0.0);
        assert!((circle - 29.3).abs() < 0.5, "{circle}");
        assert_eq!(diagonal_inset(400.0, 300.0, 0.0, 0.6), 0.0);
        // A blended corner sits further in.
        assert!(diagonal_inset(400.0, 300.0, 100.0, 0.6) > circle);
    }

    #[test]
    fn cuts_a_band_across_and_finds_spans() {
        let square = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        let cut = band(&square, 2.0, 5.0);
        assert_eq!(span_at(&cut, 3.0), Some((0.0, 10.0)));
        assert!(cut.iter().all(|p| p.1 >= 2.0 - 1e-4 && p.1 <= 5.0 + 1e-4));
        assert!(band(&square, 20.0, 30.0).is_empty());
        // A circle's span narrows toward its top.
        let (start, segments) = outline(100.0, 100.0, 50.0, 0.0);
        let circle = points(start, &segments, 32);
        let (a, b) = span_at(&circle, 50.0).unwrap();
        assert!((b - a - 100.0).abs() < 0.5);
        let (a, b) = span_at(&circle, 10.0).unwrap();
        assert!((b - a - 60.0).abs() < 1.0, "{a} {b}");
    }

    #[test]
    fn tells_how_deep_inside_a_point_is() {
        assert!((depth_inside(100.0, 60.0, 0.0, (50.0, 30.0)) - 30.0).abs() < 1e-4);
        assert!((depth_inside(100.0, 60.0, 10.0, (50.0, 5.0)) - 5.0).abs() < 1e-4);
        // Beyond a round corner, outside.
        assert!(depth_inside(100.0, 60.0, 30.0, (2.0, 2.0)) < 0.0);
        assert!(depth_inside(100.0, 60.0, 30.0, (30.0, 30.0)) > 0.0);
    }

    #[test]
    fn spreads_points_along_the_corners() {
        let (start, segments) = outline(200.0, 100.0, 40.0, 0.6);
        let polygon = points(start, &segments, 24);
        let along = along_corners(&polygon, 200.0, 100.0, 10.0);
        for corner in 0..4 {
            assert!(along.iter().filter(|(_, c)| *c == corner).count() >= 4);
        }
    }

    #[test]
    fn grow_moves_every_side_out() {
        for square in [
            vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
            vec![(0.0, 0.0), (0.0, 10.0), (10.0, 10.0), (10.0, 0.0)],
        ] {
            let grown = super::grow(&square, 1.0);
            let xs: Vec<f32> = grown.iter().map(|p| p.0).collect();
            let ys: Vec<f32> = grown.iter().map(|p| p.1).collect();
            let close = |a: f32, b: f32| (a - b).abs() < 1e-3;
            assert!(close(xs.iter().cloned().fold(f32::MAX, f32::min), -1.0));
            assert!(close(xs.iter().cloned().fold(f32::MIN, f32::max), 11.0));
            assert!(close(ys.iter().cloned().fold(f32::MAX, f32::min), -1.0));
            assert!(close(ys.iter().cloned().fold(f32::MIN, f32::max), 11.0));
        }
    }

    #[test]
    fn corner_marks_stay_on_big_corners() {
        let (w, h) = (680.0, 400.0);
        let (start, segments) = super::outline_corners(w, h, [200.0; 4], 0.6);
        let polygon = super::points(start, &segments, 24);
        for mark in super::corner_marks(&polygon, w, h, 5.0, 18.0) {
            assert!(mark.len() >= 2);
            let length: f32 = mark.windows(2).map(|p| (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1)).sum();
            assert!((length - 18.0).abs() < 1.0, "{length}");
        }
    }

    #[test]
    fn corner_marks_sit_inside_each_curve() {
        let (start, segments) = super::outline_corners(200.0, 100.0, [30.0; 4], 0.6);
        let polygon = super::points(start, &segments, 32);
        let marks = super::corner_marks(&polygon, 200.0, 100.0, 5.0, 20.0);
        for (corner, mark) in marks.iter().enumerate() {
            assert!(mark.len() >= 3, "corner {corner} has a mark");
            for &(x, y) in mark {
                assert!(x > 0.0 && x < 200.0 && y > 0.0 && y < 100.0);
            }
        }
    }

    #[test]
    fn a_capsule_covers_its_line_and_round_ends() {
        let shape = super::capsule(&[(10.0, 10.0), (20.0, 10.0), (30.0, 10.0)], 2.0);
        let (l, t, r, b) = shape.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |(l, t, r, b), &(x, y)| {
            (l.min(x), t.min(y), r.max(x), b.max(y))
        });
        let close = |a: f32, b: f32| (a - b).abs() < 0.05;
        assert!(close(l, 8.0) && close(r, 32.0) && close(t, 8.0) && close(b, 12.0), "{l} {t} {r} {b}");
        assert_eq!(super::span_at(&shape, 10.0).map(|(a, b)| (a.round(), b.round())), Some((8.0, 32.0)));
    }

    #[test]
    fn a_tab_rises_out_of_the_top_edge() {
        let body = vec![(0.0, 50.0), (200.0, 50.0), (200.0, 100.0), (0.0, 100.0)];
        let tabbed = super::with_tab(&body, 50.0, (60.0, 120.0, 10.0), 20.0, 8.0);
        assert!(tabbed.len() > body.len());
        let highest = tabbed.iter().map(|p| p.1).fold(f32::MAX, f32::min);
        assert!((highest - 10.0).abs() < 0.01);
        // Nothing of the tab reaches outside its own span and fillets.
        for &(x, y) in &tabbed {
            if y < 50.0 - 0.01 {
                assert!((52.0 - 0.01..=128.0 + 0.01).contains(&x), "{x},{y}");
            }
        }
        // No tab without a top edge to rise from.
        assert_eq!(super::with_tab(&body, 40.0, (60.0, 120.0, 10.0), 20.0, 8.0), body);
    }

    #[test]
    fn side_pieces_sit_outside_the_panel_at_each_end() {
        let panel = super::PanelOutline { width: 400.0, height: 120.0, radius: 20.0, smoothing: 0.6 };
        let look = super::SideLook { gap: 6.0, stick: 10.0, height: 56.0, round: 28.0, smoothing: 0.6 };
        let esc = super::side_piece(panel, 40.0, super::SideButton::Esc, look).unwrap();
        let open = super::side_piece(panel, 40.0, super::SideButton::Open, look).unwrap();
        assert!(esc.left + esc.width <= -look.gap + 0.5, "{esc:?}");
        assert!(open.left >= panel.width + look.gap - 0.5, "{open:?}");
        assert_eq!((esc.top, esc.height), (40.0, 56.0));
        assert!((esc.width - open.width).abs() < 0.5);
    }
}
