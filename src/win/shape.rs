//! Oryx's buttons: a rounded rectangle drawn as a path, so its corners can blend into its
//! sides (see `oryx_win::shape`). Equal sides and a radius of half a side make a circle; other
//! sides and radii morph it into any rounded rectangle.

use gpui::prelude::*;
use gpui::{
    App, Bounds, Div, ElementId, Hsla, PathBuilder, Pixels, SharedString, Stateful, Window, canvas, div, point, px,
};
use oryx_win::shape::{Point, Segment, band, outline_corners, points};

/// Fills the shape over `bounds`, with corners of `radii` (top left, top right, bottom right,
/// bottom left).
pub fn paint(window: &mut Window, bounds: Bounds<Pixels>, radii: [f32; 4], smoothing: f32, color: Hsla) {
    let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    if width <= 0.0 || height <= 0.0 || color.a <= 0.0 {
        return;
    }
    let (start, segments) = outline_corners(width, height, radii, smoothing);
    let at = |(x, y): (f32, f32)| point(bounds.origin.x + px(x), bounds.origin.y + px(y));
    let mut path = PathBuilder::fill();
    path.move_to(at(start));
    for segment in segments {
        match segment {
            Segment::Line(to) => path.line_to(at(to)),
            Segment::Cubic(a, b, to) => path.cubic_bezier_to(at(to), at(a), at(b)),
        }
    }
    path.close();
    match path.build() {
        Ok(path) => window.paint_path(path, color),
        Err(err) => log::warn!("shape: couldn't draw: {err}"),
    }
}

/// Draws the shape's outline over `bounds` as a line one DIP wide, just inside its edge.
pub fn outline(window: &mut Window, bounds: Bounds<Pixels>, radii: [f32; 4], smoothing: f32, color: Hsla) {
    let (width, height) = (f32::from(bounds.size.width) - 1.0, f32::from(bounds.size.height) - 1.0);
    if width <= 0.0 || height <= 0.0 || color.a <= 0.0 {
        return;
    }
    let radii = radii.map(|radius| (radius - 0.5).max(0.0));
    let (start, segments) = outline_corners(width, height, radii, smoothing);
    let at = |(x, y): (f32, f32)| point(bounds.origin.x + px(x + 0.5), bounds.origin.y + px(y + 0.5));
    let mut path = PathBuilder::stroke(px(1.0));
    path.move_to(at(start));
    for segment in segments {
        match segment {
            Segment::Line(to) => path.line_to(at(to)),
            Segment::Cubic(a, b, to) => path.cubic_bezier_to(at(to), at(a), at(b)),
        }
    }
    path.close();
    match path.build() {
        Ok(path) => window.paint_path(path, color),
        Err(err) => log::warn!("shape: couldn't draw an outline: {err}"),
    }
}

/// A panel's background, filling its parent: the shape filled, with a border line round it.
/// With a clear fill, only the border shows, so what's under it (a page) shows through.
pub fn surface(radii: [f32; 4], smoothing: f32, fill: Hsla, border: Hsla) -> gpui::AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window: &mut Window, _: &mut App| {
                    paint(window, bounds, radii, smoothing, fill);
                    outline(window, bounds, radii, smoothing, border);
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// Where a part sits in the shape it's cut from: `top` DIPs down from the shape's top, in a
/// shape `height` DIPs tall and as wide as the part. A part that's the whole shape has a top of
/// 0 and its own height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    pub top: f32,
    pub height: f32,
}

/// How many points each curve of a cut shape is drawn with.
const PER_CURVE: usize = 32;

/// The polygon of a `width` by `cut.height` shape with corners `radii`, `inset` in from its
/// edge, cut to the band the part `part_height` tall takes, with the part's top at 0: inset
/// from the cut edges too, where the part was cut from more of the shape.
fn cut_polygon(width: f32, part_height: f32, cut: Cut, radii: [f32; 4], smoothing: f32, inset: f32) -> Vec<Point> {
    let (w, h) = (width - inset * 2.0, cut.height - inset * 2.0);
    if w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }
    let (start, segments) = outline_corners(w, h, radii.map(|r| (r - inset).max(0.0)), smoothing);
    let polygon: Vec<Point> =
        points(start, &segments, PER_CURVE).into_iter().map(|(x, y)| (x + inset, y + inset - cut.top)).collect();
    let cut_above = cut.top > 0.5;
    let cut_below = cut.top + part_height < cut.height - 0.5;
    band(&polygon, if cut_above { inset } else { f32::MIN }, if cut_below { part_height - inset } else { f32::MAX })
}

fn polygon_path(bounds: Bounds<Pixels>, polygon: &[Point], stroke: Option<f32>) -> Option<gpui::Path<Pixels>> {
    let (first, rest) = polygon.split_first()?;
    let at = |&(x, y): &Point| point(bounds.origin.x + px(x), bounds.origin.y + px(y));
    let mut path = match stroke {
        Some(width) => PathBuilder::stroke(px(width)),
        None => PathBuilder::fill(),
    };
    path.move_to(at(first));
    for p in rest {
        path.line_to(at(p));
    }
    path.close();
    path.build().map_err(|err| log::warn!("shape: couldn't draw a cut part: {err}")).ok()
}

/// A part of a panel cut from a taller shape (see `Cut`), filling its parent: filled, with its
/// border round it and along the cut.
pub fn part(radii: [f32; 4], smoothing: f32, fill: Hsla, border: Hsla, cut: Cut) -> gpui::AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window: &mut Window, _: &mut App| {
                    let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                    let shape = cut_polygon(width, height, cut, radii, smoothing, 0.0);
                    if let Some(path) = polygon_path(bounds, &shape, None) {
                        window.paint_path(path, fill);
                    }
                    let edge = cut_polygon(width, height, cut, radii, smoothing, 0.5);
                    if let Some(path) = polygon_path(bounds, &edge, Some(1.0)) {
                        window.paint_path(path, border);
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// The shade inside a part's edge, over what's in it: darkest at the edge, fading out over
/// `depth` DIPs as light falling off does, along the cut too. `strength` 0 draws none.
pub fn shade(radii: [f32; 4], smoothing: f32, cut: Cut, strength: f32, depth: f32, color: Hsla) -> gpui::AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window: &mut Window, _: &mut App| {
                    if strength <= 0.0 || depth <= 0.0 {
                        return;
                    }
                    let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                    // About 24 rings at most, each as wide as its step.
                    let step = (depth / 24.0).max(1.0);
                    let mut inset = 1.0 + step / 2.0;
                    while inset < depth + 1.0 {
                        let into = (inset - 1.0) / depth;
                        // Light falls off as the square of the way in, from the edge's shade.
                        let alpha = strength * (1.0 - into).powi(2) * 0.6;
                        let ring = cut_polygon(width, height, cut, radii, smoothing, inset);
                        if alpha > 0.002
                            && let Some(path) = polygon_path(bounds, &ring, Some(step))
                        {
                            window.paint_path(path, color.opacity(alpha));
                        }
                        inset += step;
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// The shape filled with `color`, filling its parent, behind what's in it.
pub fn fill(radii: [f32; 4], smoothing: f32, color: Hsla) -> gpui::AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window: &mut Window, _: &mut App| {
                    paint(window, bounds, radii, smoothing, color)
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// How a button looks: its corners, its fill and the fill under the mouse, and its border.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// How the corners blend into the sides, 0 to 1 (Settings → Look).
    pub smoothing: f32,
    pub fill: Hsla,
    pub hover: Hsla,
    pub border: Option<Hsla>,
}

/// A button `width` by `height` DIPs shaped as `polygon` (in its own DIPs from its top left),
/// its content in the middle: filled, with its border, `hover` under the mouse.
pub fn polygon_button(id: &'static str, width: f32, height: f32, polygon: Vec<Point>, look: Look) -> Stateful<Div> {
    let group = SharedString::from(format!("shape-{id}"));
    let backdrop = move |polygon: Vec<Point>, fill: Hsla| {
        canvas(
            |_, _, _| {},
            move |bounds: Bounds<Pixels>, _, window: &mut Window, _: &mut App| {
                if let Some(path) = polygon_path(bounds, &polygon, None) {
                    window.paint_path(path, fill);
                }
                if let Some(border) = look.border
                    && let Some(path) = polygon_path(bounds, &polygon, Some(1.0))
                {
                    window.paint_path(path, border);
                }
            },
        )
        .size_full()
    };
    div()
        .id(ElementId::Name(id.into()))
        .group(group.clone())
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(height))
        .flex()
        .items_center()
        .justify_center()
        .child(div().absolute().top_0().left_0().size_full().child(backdrop(polygon.clone(), look.fill)))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .opacity(0.0)
                .group_hover(group, |style| style.opacity(1.0))
                .child(backdrop(polygon, look.hover)),
        )
}

/// Open lines over the whole of its parent, each `(points, colour)` in the parent's DIPs,
/// stroked `width` wide with round ends; it takes no clicks.
pub fn lines(lines: Vec<(Vec<Point>, Hsla)>, width: f32) -> gpui::AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window: &mut Window, _: &mut App| {
                    for (line, color) in &lines {
                        let Some((first, rest)) = line.split_first() else { continue };
                        if rest.is_empty() {
                            continue;
                        }
                        let at = |&(x, y): &Point| point(bounds.origin.x + px(x), bounds.origin.y + px(y));
                        let mut path = PathBuilder::stroke(px(width));
                        path.move_to(at(first));
                        for p in rest {
                            path.line_to(at(p));
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, *color);
                        }
                        // Round ends: a disc as wide as the line on each.
                        for &(x, y) in [first, line.last().unwrap_or(first)] {
                            let mut cap = PathBuilder::fill();
                            for i in 0..=16 {
                                let turn = std::f32::consts::TAU * i as f32 / 16.0;
                                let at = at(&(x + turn.cos() * width / 2.0, y + turn.sin() * width / 2.0));
                                if i == 0 { cap.move_to(at) } else { cap.line_to(at) }
                            }
                            cap.close();
                            if let Ok(cap) = cap.build() {
                                window.paint_path(cap, *color);
                            }
                        }
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// A shape of its own over the whole of its parent, `polygon` in the parent's DIPs: filled,
/// with a border just inside its edge.
pub fn polygon_part(polygon: Vec<Point>, fill: Hsla, border: Hsla) -> gpui::AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window: &mut Window, _: &mut App| {
                    if let Some(path) = polygon_path(bounds, &polygon, None) {
                        window.paint_path(path, fill);
                    }
                    let edge = oryx_win::shape::grow(&polygon, -0.5);
                    if let Some(path) = polygon_path(bounds, &edge, Some(1.0)) {
                        window.paint_path(path, border);
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// Light shining inward from the edge of `polygon` (in the parent's DIPs), over the whole of
/// its parent: each layer as an inset shadow would be, full over its spread and fading out
/// over its blur, drawn as rings following the edge, so it follows any shape.
pub fn polygon_glow(polygon: Vec<Point>, layers: Vec<oryx_win::glow::Layer>) -> gpui::AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window: &mut Window, _: &mut App| {
                    if polygon.len() < 3 {
                        return;
                    }
                    for layer in &layers {
                        let [r, g, b, a] = layer.color;
                        if a <= 0.0 {
                            continue;
                        }
                        let (spread, blur) = (layer.spread.max(0.0), layer.blur.max(0.0));
                        let reach = (spread + blur).min(GLOW_REACH);
                        // About 16 rings at most, each as wide as its step.
                        let step = (reach / 16.0).max(1.0);
                        let mut into = step / 2.0;
                        while into < reach {
                            let fade = if into <= spread {
                                1.0
                            } else {
                                (1.0 - (into - spread) / blur.max(1.0)).max(0.0).powi(2)
                            };
                            let alpha = a * fade;
                            if alpha > 0.003 {
                                let ring = oryx_win::shape::grow(&polygon, -into);
                                if let Some(path) = polygon_path(bounds, &ring, Some(step)) {
                                    window.paint_path(path, gpui::Rgba { r, g, b, a: alpha });
                                }
                            }
                            into += step;
                        }
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// The deepest the glow reaches in from the edge, in DIPs.
const GLOW_REACH: f32 = 60.0;

/// The shadow a shape casts outward onto what's around it, over the whole of its parent:
/// `polygon` in the parent's DIPs, only above `above`, darkest at its edge and falling off as
/// the square of the way out over `depth` DIPs.
pub fn outer_shadow(polygon: Vec<Point>, above: f32, strength: f32, depth: f32) -> gpui::AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window: &mut Window, _: &mut App| {
                    if polygon.len() < 3 || strength <= 0.0 || depth <= 0.0 {
                        return;
                    }
                    let step = (depth / 12.0).max(1.0);
                    let at = |&(x, y): &Point| point(bounds.origin.x + px(x), bounds.origin.y + px(y));
                    let mut out = step / 2.0;
                    while out < depth {
                        let alpha = strength * (1.0 - out / depth).powi(2);
                        let ring = oryx_win::shape::grow(&polygon, out);
                        // Only the stretches above the line, each its own open line.
                        let mut runs: Vec<Vec<Point>> = vec![Vec::new()];
                        for p in ring.iter().chain(ring.first()) {
                            if p.1 < above {
                                if let Some(run) = runs.last_mut() {
                                    run.push(*p);
                                }
                            } else if runs.last().is_some_and(|run| !run.is_empty()) {
                                runs.push(Vec::new());
                            }
                        }
                        for run in runs.iter().filter(|run| run.len() >= 2) {
                            let mut path = PathBuilder::stroke(px(step));
                            path.move_to(at(&run[0]));
                            for p in &run[1..] {
                                path.line_to(at(p));
                            }
                            if let Ok(path) = path.build() {
                                window.paint_path(path, gpui::black().opacity(alpha));
                            }
                        }
                        out += step;
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}
