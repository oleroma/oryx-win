//! Oryx's buttons: a rounded rectangle drawn as a path, so its corners can blend into its
//! sides (see `oryx_win::shape`). Equal sides and a radius of half a side make a circle; other
//! sides and radii morph it into any rounded rectangle.

use gpui::prelude::*;
use gpui::{
    App, Bounds, Div, ElementId, Hsla, PathBuilder, Pixels, SharedString, Stateful, Window, canvas, div, point, px,
    size,
};
use oryx_win::shape::{Segment, outline_corners};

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
    /// The corners' radii in DIPs, top left, top right, bottom right, bottom left; more than half
    /// the shorter side is as round as it gets.
    pub radii: [f32; 4],
    /// How the corners blend into the sides, 0 to 1 (Settings → Look).
    pub smoothing: f32,
    pub fill: Hsla,
    pub hover: Hsla,
    pub border: Option<Hsla>,
}

/// The shape painted to fill its parent, with its border.
fn backdrop(look: Look, fill: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window: &mut Window, _: &mut App| {
            let Some(border) = look.border else {
                paint(window, bounds, look.radii, look.smoothing, fill);
                return;
            };
            paint(window, bounds, look.radii, look.smoothing, border);
            // The fill one pixel in, its corners as much smaller, so the border is even all round.
            let inset = px(1.0);
            let inner = Bounds::new(
                point(bounds.origin.x + inset, bounds.origin.y + inset),
                size(bounds.size.width - inset * 2.0, bounds.size.height - inset * 2.0),
            );
            let radii = look.radii.map(|radius| (radius - 1.0).max(0.0));
            paint(window, inner, radii, look.smoothing, fill);
        },
    )
    .size_full()
}

/// A button `width` by `height` DIPs, its content in the middle. The caller adds the content
/// and what a click does.
pub fn button(id: &'static str, width: f32, height: f32, look: Look) -> Stateful<Div> {
    let group = SharedString::from(format!("shape-{id}"));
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
        .child(div().absolute().top_0().left_0().size_full().child(backdrop(look, look.fill)))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .opacity(0.0)
                .group_hover(group, |style| style.opacity(1.0))
                .child(backdrop(look, look.hover)),
        )
}
