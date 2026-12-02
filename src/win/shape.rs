//! Oryx's buttons and panels: rounded rectangles and their cut parts, drawn so their corners
//! blend into their sides (see `oryx_win::shape`). Equal sides and a radius of half a side make
//! a circle; other sides and radii morph it into any rounded rectangle.
//!
//! The shapes are drawn into pictures at the screen's own pixels (see `oryx_win::raster`), not
//! as GPU paths: GPUI smooths a path's edge with four samples a pixel, which leaves a curved
//! border stepped, more so on some GPUs. A picture's edge is smooth with every shade, the same
//! on every GPU, and its straight sides fall on whole pixels. Pictures are kept while their
//! shape stays the same, so an unchanged frame draws nothing new. A big one is cut into tiles
//! (see `oryx_win::tiles`), so a shape that changes in one place (the frame as its tab sways)
//! draws only the tiles round that place again.

use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    AnyWindowHandle, App, Bounds, Corners, Div, ElementId, Hsla, Pixels, RenderImage, SharedString, Stateful, Window,
    canvas, div, point, px,
};
use oryx_win::raster::{self, Picture, Rgba};
use oryx_win::shape::{Point, outline_corners, points};
use oryx_win::tiles;

/// How many points each curve of a shape is drawn with: on the largest corners, under a
/// hundredth of a pixel off the true curve.
const PER_CURVE: usize = 16;

/// A box's place in whole screen pixels: what GPUI draws a picture into, so the picture's
/// pixels land one to one on the screen's.
#[derive(Clone, Copy, Debug)]
struct Snapped {
    /// The box in DIPs, moved and sized to whole pixels.
    bounds: Bounds<Pixels>,
    width: u32,
    height: u32,
    /// Pixels per DIP across and down: the screen's scale, stretched a hair so the shape's
    /// sides land on the box's pixel edges.
    x_scale: f32,
    y_scale: f32,
    /// One DIP's line, in whole pixels: GPUI's own rounding for borders.
    hairline: f32,
}

impl Snapped {
    fn new(window: &Window, bounds: Bounds<Pixels>) -> Option<Self> {
        let scale = window.scale_factor();
        let (left, top) = ((f32::from(bounds.origin.x) * scale).round(), (f32::from(bounds.origin.y) * scale).round());
        let (width_dips, height_dips) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let right = ((f32::from(bounds.origin.x) + width_dips) * scale).round();
        let bottom = ((f32::from(bounds.origin.y) + height_dips) * scale).round();
        let (width, height) = (right - left, bottom - top);
        if width < 1.0 || height < 1.0 || width_dips <= 0.0 || height_dips <= 0.0 {
            return None;
        }
        Some(Self {
            bounds: Bounds::from_corners(
                point(px(left / scale), px(top / scale)),
                point(px(right / scale), px(bottom / scale)),
            ),
            width: width as u32,
            height: height as u32,
            x_scale: width / width_dips,
            y_scale: height / height_dips,
            hairline: hairline(scale),
        })
    }

    /// The box from `left`, `top` to `right`, `bottom` (DIPs from the top left of `parent`),
    /// at the screen's own scale, and where the parent's top left falls in its pixels.
    fn around(
        window: &Window,
        parent: Bounds<Pixels>,
        (left, top, right, bottom): (f32, f32, f32, f32),
    ) -> Option<(Self, Point)> {
        let room = Bounds::from_corners(
            point(parent.origin.x + px(left), parent.origin.y + px(top)),
            point(parent.origin.x + px(right), parent.origin.y + px(bottom)),
        );
        let snapped = Self::new(window, room)?;
        let scale = window.scale_factor();
        let origin = (
            f32::from(parent.origin.x - snapped.bounds.origin.x) * scale,
            f32::from(parent.origin.y - snapped.bounds.origin.y) * scale,
        );
        Some((Self { x_scale: scale, y_scale: scale, ..snapped }, origin))
    }

    /// `polygon`, in DIPs from a point `origin` pixels from the box's top left, in the
    /// picture's pixels.
    fn place_from(&self, origin: Point, polygon: &[Point]) -> Vec<Point> {
        polygon.iter().map(|&(x, y)| (origin.0 + x * self.x_scale, origin.1 + y * self.y_scale)).collect()
    }

    /// `polygon`, in DIPs from the box's top left, in the picture's pixels.
    fn place(&self, polygon: &[Point]) -> Vec<Point> {
        polygon.iter().map(|&(x, y)| (x * self.x_scale, y * self.y_scale)).collect()
    }
}

/// A line one DIP wide in whole pixels, at least one: 1.5 rounds down, as GPUI rounds borders.
fn hairline(scale: f32) -> f32 {
    let pixels = if (scale.fract() - 0.5).abs() < 1e-4 { scale.floor() } else { scale.round() };
    pixels.max(1.0)
}

fn rgba(color: Hsla) -> Rgba {
    let c = gpui::Rgba::from(color);
    Rgba { r: c.r, g: c.g, b: c.b, a: c.a }
}

/// A picture drawn lately in one window.
struct Kept {
    window: AnyWindowHandle,
    key: u64,
    /// What it shows, for a picture drawn anew as it moves.
    slot: Option<u64>,
    image: Arc<RenderImage>,
    bytes: usize,
    used: Instant,
}

thread_local! {
    static KEPT: RefCell<Vec<Kept>> = const { RefCell::new(Vec::new()) };
}

/// How many bytes of pictures a window keeps at most, beyond those in use.
const KEEP_BYTES: usize = 48 << 20;
/// A picture used this recently may still be on screen, so it's never let go.
const IN_USE: Duration = Duration::from_millis(250);

/// The picture for `key` in this window, drawn by `draw` unless it's kept from before.
fn picture(
    window: &mut Window,
    cx: &App,
    kind: &str,
    key: u64,
    draw: impl FnOnce() -> Picture,
) -> Option<Arc<RenderImage>> {
    picture_in(window, cx, kind, None, key, draw)
}

/// As `picture`, for one that's drawn anew as it moves (a glow): `slot` names what it shows,
/// and the pictures drawn for it before are let go once they're off the screen, instead of
/// filling the window's store with every frame of it.
/// A picture slower than this to draw is logged, to tell from the log what drops frames.
const SLOW_PICTURE: Duration = Duration::from_millis(4);

fn picture_in(
    window: &mut Window,
    cx: &App,
    kind: &str,
    slot: Option<u64>,
    key: u64,
    draw: impl FnOnce() -> Picture,
) -> Option<Arc<RenderImage>> {
    let handle = window.window_handle();
    let now = Instant::now();
    if let Some(image) = KEPT.with(|kept| {
        kept.borrow_mut().iter_mut().find(|k| k.window == handle && k.key == key).map(|k| {
            k.used = now;
            k.image.clone()
        })
    }) {
        return Some(image);
    }
    let started = Instant::now();
    let picture = draw();
    let took = started.elapsed();
    if took > SLOW_PICTURE {
        log::info!(
            target: "oryx::frame",
            "picture {kind} {}x{} took {:.1} ms",
            picture.width,
            picture.height,
            took.as_secs_f32() * 1000.0
        );
    }
    if picture.width == 0 || picture.height == 0 || picture.is_clear() {
        return None;
    }
    let bytes = picture.bgra.len();
    let buffer = image::RgbaImage::from_raw(picture.width, picture.height, picture.bgra)?;
    let image = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
    let open = cx.windows();
    let mut gone = Vec::new();
    KEPT.with(|kept| {
        let mut kept = kept.borrow_mut();
        // A closed window's pictures went with it.
        kept.retain(|k| open.contains(&k.window));
        if slot.is_some() {
            let stale = |k: &Kept| k.window == handle && k.slot == slot && now.duration_since(k.used) > IN_USE;
            gone.extend(kept.iter().filter(|k| stale(k)).map(|k| k.image.clone()));
            kept.retain(|k| !stale(k));
        }
        kept.push(Kept { window: handle, key, slot, image: image.clone(), bytes, used: now });
        // Over the budget, the ones left unused longest go first, from this window's atlas.
        let mut total: usize = kept.iter().filter(|k| k.window == handle).map(|k| k.bytes).sum();
        while total > KEEP_BYTES {
            let Some(oldest) = kept
                .iter()
                .enumerate()
                .filter(|(_, k)| k.window == handle && now.duration_since(k.used) > IN_USE)
                .min_by_key(|(_, k)| k.used)
                .map(|(i, _)| i)
            else {
                break;
            };
            let k = kept.swap_remove(oldest);
            total -= k.bytes;
            gone.push(k.image);
        }
    });
    for image in gone {
        if let Err(err) = window.drop_image(image) {
            log::warn!("shape: couldn't let go of a picture: {err}");
        }
    }
    Some(image)
}

/// A key for a picture from everything it's drawn from.
fn key(kind: &str, snapped: &Snapped, polygon: &[Point], numbers: &[f32]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    kind.hash(&mut hasher);
    (snapped.width, snapped.height).hash(&mut hasher);
    for &(x, y) in polygon {
        (x.to_bits(), y.to_bits()).hash(&mut hasher);
    }
    for n in numbers {
        n.to_bits().hash(&mut hasher);
    }
    hasher.finish()
}

fn colour_numbers(color: Rgba) -> [f32; 4] {
    [color.r, color.g, color.b, color.a]
}

/// Draws `polygon` (in DIPs from the top left of `bounds`) filled, with a `border` one DIP
/// wide just inside its edge.
fn paint_panel(
    window: &mut Window,
    cx: &App,
    bounds: Bounds<Pixels>,
    polygon: &[Point],
    fill: Hsla,
    border: Option<Hsla>,
) {
    let border = border.filter(|b| b.a > 0.0);
    if polygon.len() < 3 || (fill.a <= 0.0 && border.is_none()) {
        return;
    }
    let Some(snapped) = Snapped::new(window, bounds) else { return };
    let polygon = snapped.place(polygon);
    let (fill, border) = (rgba(fill), border.map_or(Rgba::default(), rgba));
    let numbers: Vec<f32> =
        colour_numbers(fill).into_iter().chain(colour_numbers(border)).chain([snapped.hairline]).collect();
    // It reads the edge as far in as its border and the edge's smoothing (see `raster::panel`).
    let margin = snapped.hairline + 3.0;
    paint_tiled(
        window,
        cx,
        ("panel", base_key("panel", &numbers)),
        &snapped,
        &polygon,
        ((tiles::TILE, tiles::TILE), margin),
        |polygon, w, h| raster::panel(polygon, w, h, snapped.hairline, fill, border),
    );
}

fn paint_image(window: &mut Window, bounds: Bounds<Pixels>, image: Option<Arc<RenderImage>>) {
    if let Some(image) = image
        && let Err(err) = window.paint_image(bounds, bounds, Corners::default(), image, 0, false)
    {
        log::warn!("shape: couldn't draw: {err}");
    }
}

/// A picture of `polygon` (in the `snapped` box's pixels) drawn in tiles `tile` pixels big, each
/// by `draw` (the polygon from the tile's top left, the tile's width and height) and kept by its
/// own key: `base` (all the picture is drawn from but its shape) and the shape near the tile,
/// within `margin` pixels, as far as `draw` reads it. A change to the shape redraws only the
/// tiles it reaches.
fn paint_tiled(
    window: &mut Window,
    cx: &App,
    (kind, base): (&str, u64),
    snapped: &Snapped,
    polygon: &[Point],
    (tile, margin): ((u32, u32), f32),
    draw: impl Fn(&[Point], u32, u32) -> Picture,
) {
    let scale = window.scale_factor();
    let origin = snapped.bounds.origin;
    for part in tiles::grid(snapped.width, snapped.height, tile) {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (base, part.w, part.h).hash(&mut hasher);
        tiles::hash_shape(&mut hasher, polygon, part, margin);
        let image = picture(window, cx, kind, hasher.finish(), || {
            draw(&tiles::local(polygon, (part.x as f32, part.y as f32)), part.w, part.h)
        });
        // On the box's own pixels: it starts on a whole pixel.
        let bounds = Bounds::new(
            point(origin.x + px(part.x as f32 / scale), origin.y + px(part.y as f32 / scale)),
            gpui::size(px(part.w as f32 / scale), px(part.h as f32 / scale)),
        );
        paint_image(window, bounds, image);
    }
}

/// A key for what a tiled picture is drawn from beside its shape.
fn base_key(kind: &str, numbers: &[f32]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    kind.hash(&mut hasher);
    for n in numbers {
        n.to_bits().hash(&mut hasher);
    }
    hasher.finish()
}

/// The polygon of a rounded rectangle over `bounds`, with corners of `radii` (top left, top
/// right, bottom right, bottom left), in DIPs from its top left.
fn rounded(bounds: Bounds<Pixels>, radii: [f32; 4], smoothing: f32) -> Vec<Point> {
    let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    if width <= 0.0 || height <= 0.0 {
        return Vec::new();
    }
    let (start, segments) = outline_corners(width, height, radii, smoothing);
    points(start, &segments, PER_CURVE)
}

/// A panel's background, filling its parent: the shape filled, with a border line round it.
/// With a clear fill, only the border shows, so what's under it (a page) shows through.
pub fn surface(radii: [f32; 4], smoothing: f32, fill: Hsla, border: Hsla) -> gpui::AnyElement {
    over_parent(move |bounds, window, cx| {
        paint_panel(window, cx, bounds, &rounded(bounds, radii, smoothing), fill, Some(border))
    })
}

/// The shape filled with `color`, filling its parent, behind what's in it.
pub fn fill(radii: [f32; 4], smoothing: f32, color: Hsla) -> gpui::AnyElement {
    over_parent(move |bounds, window, cx| {
        paint_panel(window, cx, bounds, &rounded(bounds, radii, smoothing), color, None)
    })
}

/// `child`, drawn and clicked only between `left` and `right`, DIPs across the window. What's
/// in a panel is kept inside its shape this way where the shape's side curves in: GPUI cuts
/// what's in a box only to the box, and the window is cut a little outside the shape's
/// smooth edge, so whatever went past the curve showed there as a dark fringe.
pub fn between(left: f32, right: f32, child: impl IntoElement) -> Between {
    Between { left, right, slice: None, child: child.into_any_element() }
}

/// One of `of` slices of `child`, each a screen pixel or so tall, counted down from its top:
/// drawn only where it's inside `shape`, an outline in DIPs in the window, `inset` DIPs in
/// from its edge. GPUI cuts what it draws only to boxes: `of` copies of the same thing in
/// the same place, each cut to its slice's stretch of the shape, are together that thing cut
/// along the shape's curve, without moving any of it.
pub fn slice(shape: std::rc::Rc<Vec<Point>>, inset: f32, index: usize, of: usize, child: impl IntoElement) -> Between {
    Between { left: 0.0, right: 0.0, slice: Some((shape, inset, index, of.max(1))), child: child.into_any_element() }
}

pub struct Between {
    left: f32,
    right: f32,
    slice: Option<(std::rc::Rc<Vec<Point>>, f32, usize, usize)>,
    child: gpui::AnyElement,
}

impl Between {
    fn mask(&self, bounds: Bounds<Pixels>, window: &Window) -> gpui::ContentMask<Pixels> {
        let Some((shape, inset, index, of)) = &self.slice else {
            // As tall as anything: only the sides are cut.
            let (top, bottom) = (px(-1.0e6), px(1.0e6));
            return gpui::ContentMask {
                bounds: Bounds::from_corners(point(px(self.left), top), point(px(self.right.max(self.left)), bottom)),
            };
        };
        // The slices meet on whole screen pixels, so none shows twice or leaves a seam.
        let scale = window.scale_factor();
        let (top, height) = (f32::from(bounds.top()), f32::from(bounds.size.height));
        let edge = |k: usize| ((top + height * k as f32 / *of as f32) * scale).round() / scale;
        let (from, to) = (edge(*index), edge(*index + 1));
        // The narrowest the shape is anywhere in the slice.
        let span = [from, (from + to) / 2.0, to].into_iter().try_fold((f32::MIN, f32::MAX), |(left, right), y| {
            oryx_win::shape::span_at(shape, y).map(|(a, b)| (left.max(a + inset), right.min(b - inset)))
        });
        let (left, right) = span.unwrap_or((0.0, 0.0));
        gpui::ContentMask {
            bounds: Bounds::from_corners(point(px(left), px(from)), point(px(right.max(left)), px(to.max(from)))),
        }
    }
}

impl IntoElement for Between {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl gpui::Element for Between {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let mask = self.mask(bounds, window);
        window.with_content_mask(Some(mask), |window| self.child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let mask = self.mask(bounds, window);
        window.with_content_mask(Some(mask), |window| self.child.paint(window, cx));
    }
}

/// A canvas filling its parent, painting with `paint`.
fn over_parent(paint: impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static) -> gpui::AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(canvas(|_, _, _| {}, move |bounds, _, window, cx| paint(bounds, window, cx)).size_full())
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

/// The whole `width` by `cut.height` shape with corners `radii`, from the part's top left: it
/// runs on past the part's top and bottom where the part was cut from more of it, so the part
/// shows just its own stretch, with no edge along the cut. The parts of one shape draw as one.
fn cut_polygon(width: f32, cut: Cut, radii: [f32; 4], smoothing: f32) -> Vec<Point> {
    if width <= 0.0 || cut.height <= 0.0 {
        return Vec::new();
    }
    let (start, segments) = outline_corners(width, cut.height, radii, smoothing);
    points(start, &segments, PER_CURVE).into_iter().map(|(x, y)| (x, y - cut.top)).collect()
}

/// A part of a panel cut from a taller shape (see `Cut`), filling its parent: filled, with the
/// shape's border round it, and none along the cut, so the parts read as one.
pub fn part(radii: [f32; 4], smoothing: f32, fill: Hsla, border: Hsla, cut: Cut) -> gpui::AnyElement {
    over_parent(move |bounds, window, cx| {
        let shape = cut_polygon(f32::from(bounds.size.width), cut, radii, smoothing);
        paint_panel(window, cx, bounds, &shape, fill, Some(border));
    })
}

/// The shade inside a part's edge, over what's in it: darkest at the edge, fading out over
/// `depth` DIPs as light falling off does; none along the cut. `strength` 0 draws none.
pub fn shade(radii: [f32; 4], smoothing: f32, cut: Cut, strength: f32, depth: f32, color: Hsla) -> gpui::AnyElement {
    over_parent(move |bounds, window, cx| {
        if strength <= 0.0 || depth <= 0.0 || color.a <= 0.0 {
            return;
        }
        let shape = cut_polygon(f32::from(bounds.size.width), cut, radii, smoothing);
        if shape.len() < 3 {
            return;
        }
        let Some(snapped) = Snapped::new(window, bounds) else { return };
        let polygon = snapped.place(&shape);
        let (color, depth) = (rgba(color), depth * snapped.x_scale);
        let numbers: Vec<f32> = colour_numbers(color).into_iter().chain([strength, depth, snapped.hairline]).collect();
        // It reads the edge as far in as it shades (see `raster::shade`).
        let margin = snapped.hairline + depth + 3.0;
        paint_tiled(
            window,
            cx,
            ("shade", base_key("shade", &numbers)),
            &snapped,
            &polygon,
            ((tiles::TILE, tiles::TILE), margin),
            |polygon, w, h| raster::shade(polygon, w, h, snapped.hairline, depth, strength, color),
        );
    })
}

/// A well shaped `polygon` (in its parent's DIPs, over the whole parent): filled, and with
/// the shade `shadow` (strength, depth in DIPs) cast into it over its top when given.
pub fn polygon_well(polygon: Vec<Point>, fill: Hsla, shadow: Option<(f32, f32, f32)>) -> gpui::AnyElement {
    over_parent(move |bounds, window, cx| {
        if polygon.len() < 3 {
            return;
        }
        paint_panel(window, cx, bounds, &polygon, fill, None);
        let Some((strength, depth, from)) = shadow.filter(|(s, d, _)| *s > 0.0 && *d > 0.0) else { return };
        let Some(snapped) = Snapped::new(window, bounds) else { return };
        let placed = snapped.place(&polygon);
        let depth = depth * snapped.x_scale;
        let from = snapped.place(&[(0.0, from)])[0].1;
        let color = rgba(gpui::black());
        // Each column is shaded from where the shape starts down it, so it's drawn in strips the
        // picture's height: a change at the tab redraws only the strip under it.
        paint_tiled(
            window,
            cx,
            ("top shade", base_key("top shade", &[strength, depth, from])),
            &snapped,
            &placed,
            ((tiles::TILE, snapped.height), 3.0),
            |polygon, w, h| raster::top_shade(polygon, w, h, (depth, Some(from)), strength, color),
        );
    })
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
            move |bounds: Bounds<Pixels>, _, window: &mut Window, cx: &mut App| {
                paint_panel(window, cx, bounds, &polygon, fill, look.border)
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
/// `width` wide with round ends; it takes no clicks.
pub fn lines(lines: Vec<(Vec<Point>, Hsla)>, width: f32) -> gpui::AnyElement {
    over_parent(move |bounds, window, cx| {
        for (line, color) in &lines {
            if line.is_empty() || color.a <= 0.0 {
                continue;
            }
            // Each line gets a picture just big enough for it.
            let pad = width / 2.0 + 1.0;
            let (left, top, right, bottom) = extent(line);
            let Some((snapped, origin)) =
                Snapped::around(window, bounds, (left - pad, top - pad, right + pad, bottom + pad))
            else {
                continue;
            };
            let placed = snapped.place_from(origin, line);
            let (color, line_width) = (rgba(*color), width * snapped.x_scale);
            let numbers: Vec<f32> = colour_numbers(color).into_iter().chain([line_width]).collect();
            let key = key("line", &snapped, &placed, &numbers);
            let image = picture(window, cx, "line", key, || {
                raster::line(&placed, snapped.width, snapped.height, line_width, color)
            });
            paint_image(window, snapped.bounds, image);
        }
    })
}

/// The left, top, right and bottom of `points`.
fn extent(points: &[Point]) -> (f32, f32, f32, f32) {
    points.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |(l, t, r, b), &(x, y)| {
        (l.min(x), t.min(y), r.max(x), b.max(y))
    })
}

/// A shape of its own over the whole of its parent, `polygon` in the parent's DIPs: filled,
/// with a border just inside its edge.
pub fn polygon_part(polygon: Vec<Point>, fill: Hsla, border: Hsla) -> gpui::AnyElement {
    over_parent(move |bounds, window, cx| paint_panel(window, cx, bounds, &polygon, fill, Some(border)))
}

/// The deepest the glow reaches in from the edge, in DIPs.
const GLOW_REACH: f32 = 60.0;

/// How far the glow's depth is smoothed where edges meet (see `raster::smooth_depths`), in DIPs.
const GLOW_ROUNDING: f32 = 6.0;

/// A shape's distance field and its smoothed depths.
type Fields = Arc<(Vec<f32>, Vec<f32>)>;

thread_local! {
    /// The distance fields made lately, so a glow that changes every frame (it shimmers and
    /// eases) only works out its shape's again when the shape changes.
    static FIELDS: RefCell<Vec<(u64, Fields)>> = const { RefCell::new(Vec::new()) };
    /// Their tiles (see `oryx_win::tiles`), so a shape that changes in one place (the frame as
    /// its tab sways) works out only the tiles round that place again. Each with when it was
    /// last used.
    static FIELD_TILES: RefCell<std::collections::HashMap<u64, (Arc<tiles::Fields>, u64)>> =
        RefCell::new(std::collections::HashMap::new());
    static FIELD_USES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many bytes of field tiles are kept at most: a maximized frame's whole field twice over.
const FIELD_TILE_BYTES: usize = 64 << 20;

/// The signed distance field of `polygon` in a `snapped` picture and its smoothed depths, made
/// tile by tile, each tile once per shape near it.
fn fields(snapped: &Snapped, polygon: &[Point], reach: f32, rounding: u32) -> Fields {
    let size = (snapped.width, snapped.height);
    let parts: Vec<(tiles::Rect, u64)> = tiles::grid(size.0, size.1, (tiles::TILE, tiles::TILE))
        .into_iter()
        .map(|tile| (tile, tiles::field_key(polygon, size, tile, reach, rounding)))
        .collect();
    let key = {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        size.hash(&mut hasher);
        for (_, k) in &parts {
            k.hash(&mut hasher);
        }
        hasher.finish()
    };
    if let Some(found) = FIELDS.with(|fields| {
        let mut fields = fields.borrow_mut();
        let at = fields.iter().position(|(k, _)| *k == key)?;
        let found = fields.remove(at);
        fields.push(found.clone());
        Some(found.1)
    }) {
        return found;
    }
    let started = Instant::now();
    let uses = FIELD_USES.with(|u| {
        u.set(u.get() + 1);
        u.get()
    });
    // The tiles kept from before, and the rest worked out, all at once.
    let kept: Vec<Option<Arc<tiles::Fields>>> = FIELD_TILES.with(|kept| {
        let mut kept = kept.borrow_mut();
        parts
            .iter()
            .map(|(_, k)| {
                kept.get_mut(k).map(|(made, used)| {
                    *used = uses;
                    made.clone()
                })
            })
            .collect()
    });
    let missing: Vec<usize> = (0..parts.len()).filter(|&i| kept[i].is_none()).collect();
    use rayon::prelude::*;
    let made: Vec<(usize, Arc<tiles::Fields>)> = missing
        .par_iter()
        .map(|&i| (i, Arc::new(tiles::field_tile(polygon, size, parts[i].0, reach, rounding))))
        .collect();
    let (mut field, mut depths) = (vec![0.0; (size.0 * size.1) as usize], vec![0.0; (size.0 * size.1) as usize]);
    for (i, (tile, _)) in parts.iter().enumerate() {
        let part = kept[i].as_ref().or_else(|| made.iter().find(|(m, _)| *m == i).map(|(_, f)| f));
        if let Some(part) = part {
            tiles::place(&mut field, size.0, *tile, &part.field);
            tiles::place(&mut depths, size.0, *tile, &part.depths);
        }
    }
    FIELD_TILES.with(|kept| {
        let mut kept = kept.borrow_mut();
        for (i, part) in &made {
            kept.insert(parts[*i].1, (part.clone(), uses));
        }
        // Over the budget, the ones used longest ago go first.
        let bytes = |f: &tiles::Fields| (f.field.len() + f.depths.len()) * 4;
        let mut total: usize = kept.values().map(|(f, _)| bytes(f)).sum();
        if total > FIELD_TILE_BYTES {
            let mut by_age: Vec<(u64, u64, usize)> = kept.iter().map(|(k, (f, used))| (*used, *k, bytes(f))).collect();
            by_age.sort_unstable();
            for (used, k, size) in by_age {
                if total <= FIELD_TILE_BYTES || used == uses {
                    break;
                }
                kept.remove(&k);
                total -= size;
            }
        }
    });
    let took = started.elapsed();
    if took > SLOW_PICTURE {
        log::info!(
            target: "oryx::frame",
            "picture field {}x{}: {} of {} tiles took {:.1} ms",
            size.0,
            size.1,
            made.len(),
            parts.len(),
            took.as_secs_f32() * 1000.0
        );
    }
    let made = Arc::new((field, depths));
    FIELDS.with(|fields| {
        let mut fields = fields.borrow_mut();
        fields.push((key, made.clone()));
        if fields.len() > 4 {
            fields.remove(0);
        }
    });
    made
}

/// Light shining inward from the edge of `polygon` (in the parent's DIPs), over the whole of
/// its parent: each layer as an inset shadow would be, full over its spread and fading out
/// over its blur, so it follows any shape.
///
/// Only the stretch of it from `band`'s top to its bottom is lit when given: the rest of the
/// shape is left dark, with no edge along the band's ends. `flicker` is how unevenly it burns
/// along the rim, and `field` the liquid that lights it (see `oryx_win::goo`).
pub fn polygon_glow(
    polygon: Vec<Point>,
    band: Option<(f32, f32)>,
    layers: Vec<oryx_win::glow::Layer>,
    (flicker, field): (f32, std::sync::Arc<oryx_win::goo::Field>),
) -> gpui::AnyElement {
    over_parent(move |bounds, window, cx| {
        if polygon.len() < 3 || layers.iter().all(|l| l.color[3] <= 0.0) {
            return;
        }
        let (left, top, right, bottom) = extent(&polygon);
        let (top, bottom) = band.map_or((top, bottom), |(from, to)| (top.max(from), bottom.min(to)));
        if bottom <= top {
            return;
        }
        let Some((snapped, origin)) = Snapped::around(window, bounds, (left, top, right, bottom)) else { return };
        let placed = snapped.place_from(origin, &polygon);
        let scale = snapped.x_scale;
        let lights: Vec<raster::Light> = layers
            .iter()
            .filter(|l| l.color[3] > 0.0)
            .map(|l| raster::Light {
                spread: l.spread * scale,
                blur: l.blur * scale,
                color: Rgba { r: l.color[0], g: l.color[1], b: l.color[2], a: l.color[3] },
            })
            .collect();
        let reach = lights.iter().map(raster::Light::reach).fold(0.0, f32::max).min(GLOW_REACH * scale);
        // The liquid fills the frame's box.
        let (l, t, _, _) = extent(&placed);
        let cells = (field.width.max(1) as f32, field.height.max(1) as f32);
        let step = field.step as f32;
        // Its cells are square, as the goo under this light draws them.
        let cell = (field.cell * scale, field.cell * snapped.y_scale);
        let relief = raster::Relief { amount: flicker, field, origin: (l, t), cell };
        let numbers: Vec<f32> = lights
            .iter()
            .flat_map(|l| [l.spread, l.blur, l.color.r, l.color.g, l.color.b, l.color.a])
            .chain([reach, relief.amount, step, cells.0, cells.1])
            .collect();
        let slot = key("glow", &snapped, &placed, &[]);
        let key = key("glow", &snapped, &placed, &numbers);
        let image = picture_in(window, cx, "glow", Some(slot), key, || {
            let rounding = (GLOW_ROUNDING * scale).round() as u32;
            // As deep as the flicker stretches the light at most.
            let deepest = if relief.amount > 0.0 { raster::DEEPEST } else { 1.0 };
            let made = fields(&snapped, &placed, GLOW_REACH * scale * deepest + rounding as f32 * 2.0 + 1.0, rounding);
            raster::glow(&made.0, &made.1, snapped.width, snapped.height, &lights, reach, relief)
        });
        paint_image(window, snapped.bounds, image);
    })
}

/// The time drawing the goo's pictures took since [`take_goo_ms`] was last asked, ns.
static GOO_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How long drawing the goo's pictures took since this was last asked, ms (for the frame-time
/// governor).
pub fn take_goo_ms() -> f32 {
    GOO_NS.swap(0, std::sync::atomic::Ordering::Relaxed) as f32 / 1e6
}

/// The goo filling `polygon` (in the parent's DIPs), over the whole of its parent, as
/// swipely draws its goo dot: `liquid` fills the polygon's box (see `oryx_win::goo`).
pub fn polygon_goo(polygon: Vec<Point>, liquid: std::sync::Arc<oryx_win::goo::Field>) -> gpui::AnyElement {
    over_parent(move |bounds, window, cx| {
        if polygon.len() < 3 || liquid.cells.is_empty() {
            return;
        }
        let (left, top, right, bottom) = extent(&polygon);
        let Some((snapped, origin)) = Snapped::around(window, bounds, (left, top, right, bottom)) else { return };
        let placed = snapped.place_from(origin, &polygon);
        let scale = snapped.x_scale;
        let (l, t, r, b) = extent(&placed);
        // Its dome rises over the goo's thickness, as a dot's over its radius, however tall the
        // frame has grown; its cells are square.
        let cell = (liquid.cell * scale, liquid.cell * snapped.y_scale);
        let look = raster::GooLook { half: liquid.half * cell.1, ..Default::default() };
        let numbers = [liquid.step as f32, liquid.width as f32, liquid.height as f32, scale];
        let slot = key("goo", &snapped, &placed, &[]);
        let key = key("goo", &snapped, &placed, &numbers);
        let image = picture_in(window, cx, "goo", Some(slot), key, || {
            let started = std::time::Instant::now();
            // Its dome's creases rounded, as the glow's light over it is.
            // The same field the frame's light over it reads (`polygon_glow`, reaching as deep
            // as the flicker lets it): worked out once a frame for both, not twice. The goo only
            // needs it to its own thickness; past that it reads the same.
            let rounding = (GLOW_ROUNDING * scale).round() as u32;
            let made =
                fields(&snapped, &placed, GLOW_REACH * scale * raster::DEEPEST + rounding as f32 * 2.0 + 1.0, rounding);
            // On the graphics card where there is one, else on the processor: the same picture.
            let place = oryx_win::gel_shader::Place { bounds: (l, t, r, b), scale, half: look.half };
            let on_card = super::gpu_goo::draw(&made, snapped.width, snapped.height, &liquid, place);
            let picture = match (on_card, &liquid.maps) {
                (Some(card), Some(maps)) if mean_alpha(&card) < EMPTY_ALPHA || check_due() => {
                    // Diagnostic: now and then, and whenever the card drew the liquid (nearly)
                    // empty, the processor works out the same pixels and the two are logged (the
                    // card's is shown either way). Only a spread of pixels, as many at any size:
                    // the whole picture on the processor took over a second at a maximized
                    // window, every two seconds.
                    let every = check_every(&card);
                    let cpu =
                        oryx_win::gel_shader::sampled_means(&made.0, snapped.width, snapped.height, maps, place, every);
                    check_goo(&card, sampled_means(&card, every), cpu, &made.0, maps, place, liquid.step);
                    card
                }
                (Some(card), _) => card,
                (None, Some(maps)) => oryx_win::gel_shader::draw(&made.0, snapped.width, snapped.height, maps, place),
                (None, None) => {
                    raster::goo((&made.0, &made.1), snapped.width, snapped.height, &liquid, (l, t), cell, look)
                }
            };
            GOO_NS.fetch_add(started.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
            picture
        });
        paint_image(window, snapped.bounds, image);
    })
}

/// A goo picture whose mean alpha (0 to 255) is under this is drawn empty: the liquid with
/// lighting is never that clear.
const EMPTY_ALPHA: f32 = 6.0;

/// How often the card's goo picture is checked against the processor's.
const CHECK_EVERY: Duration = Duration::from_secs(2);

/// How far apart (0 to 255, mean alpha or mean colour) the card's and the processor's pictures
/// of the same maps may be: past it the card drew it wrong.
const CHECK_APART: f32 = 12.0;

/// How many goo checks are logged in a run (all wrong ones up to this, and an all-well one
/// every [`CHECK_EVERY`] times ten), so a stuck one doesn't flood the log.
static CHECKS_LOGGED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

thread_local! {
    static LAST_CHECK: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    static CHECKS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Whether the next goo picture is due a check.
fn check_due() -> bool {
    LAST_CHECK.with(|last| {
        let now = Instant::now();
        let due = last.get().is_none_or(|t| now.duration_since(t) >= CHECK_EVERY);
        if due {
            last.set(Some(now));
        }
        due
    })
}

/// How many pixels a goo check looks at, about, whatever the picture's size.
const CHECK_PIXELS: f32 = 5_000.0;

/// Every how many pixels, across and down, a goo check looks.
fn check_every(p: &Picture) -> u32 {
    ((p.width as f32 * p.height as f32 / CHECK_PIXELS).sqrt().floor() as u32).max(1)
}

fn mean_alpha(p: &Picture) -> f32 {
    sampled_means(p, check_every(p))[3]
}

/// A picture's mean blue, green, red and alpha, 0 to 255, over every `every`th pixel across and
/// down from the first.
fn sampled_means(p: &Picture, every: u32) -> [f32; 4] {
    let every = every.max(1) as usize;
    let (w, h) = (p.width as usize, p.height as usize);
    let mut sum = [0.0f32; 4];
    let mut n = 0usize;
    for y in (0..h).step_by(every) {
        for x in (0..w).step_by(every) {
            let i = (y * w + x) * 4;
            for (sum, &v) in sum.iter_mut().zip(&p.bgra[i..i + 4]) {
                *sum += v as f32;
            }
            n += 1;
        }
    }
    sum.map(|v| v / n.max(1) as f32)
}

/// Checks the card's goo picture against the processor's of the same maps, by their mean blue,
/// green, red and alpha over the same pixels (`a` the card's, `b` the processor's), and logs it:
/// true when the card's is wrong (empty, or its colour or alpha far from the processor's) and the
/// processor's isn't empty. The first wrong one in a run also writes the maps and constants to
/// `logs\goo-empty.txt`.
fn check_goo(
    card: &Picture,
    a: [f32; 4],
    b: [f32; 4],
    field: &[f32],
    maps: &oryx_win::liquid::Maps,
    place: oryx_win::gel_shader::Place,
    step: u64,
) -> bool {
    let apart = (0..4).map(|c| (a[c] - b[c]).abs()).fold(0.0f32, f32::max);
    let wrong = (a[3] < EMPTY_ALPHA || apart > CHECK_APART) && b[3] >= EMPTY_ALPHA;
    let checks = CHECKS.with(|c| {
        c.set(c.get() + 1);
        c.get()
    });
    if !wrong && checks % 10 != 1 {
        return false;
    }
    let n = CHECKS_LOGGED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if n >= 60 {
        return wrong;
    }
    let (lo, hi) = field.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
    let avg = |v: &[u32], sh: u32| v.iter().map(|x| ((x >> sh) & 255) as f32).sum::<f32>() / v.len().max(1) as f32;
    let numbers = oryx_win::gel_shader::uniforms(maps, &maps.gel, place, (card.width, card.height));
    let finite = numbers.iter().flatten().all(|v| v.is_finite());
    let text = format!(
        "goo check {}: {}x{}, step {step}; card bgra {:.0} {:.0} {:.0} {:.0}, processor {:.0} {:.0} {:.0} {:.0}; \
         maps {}x{} ({} {} {} {} long) flow {:.0}/{:.0} height {:.0} ink alpha {:.0} glints {}x{}; \
         field {lo:.1}..{hi:.1}; constants finite {finite}",
        if wrong { "WRONG on the card" } else { "ok" },
        card.width,
        card.height,
        a[0],
        a[1],
        a[2],
        a[3],
        b[0],
        b[1],
        b[2],
        b[3],
        maps.cols,
        maps.rows,
        maps.liquid.len(),
        maps.ink.len(),
        maps.height.len(),
        maps.glints.len(),
        avg(&maps.liquid, 16),
        avg(&maps.liquid, 8),
        avg(&maps.height, 0),
        avg(&maps.ink, 24),
        maps.glint_cols,
        maps.glint_rows,
    );
    if wrong {
        log::warn!("{text}");
        static DUMPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !DUMPED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            let dump = format!("place {place:?}\nconstants {numbers:?}\n{maps:#?}\n");
            let path = super::paths::log_dir().join("goo-empty.txt");
            if let Err(err) = std::fs::write(&path, dump) {
                log::warn!("goo: couldn't write {}: {err}", path.display());
            }
        }
    } else {
        log::info!("{text}");
    }
    wrong
}

/// The shadow a shape casts outward onto what's around it, over the whole of its parent:
/// `polygon` in the parent's DIPs, only above `above`, darkest at its edge and falling off as
/// the square of the way out over `depth` DIPs. Only inside `within`, the parent's own shape
/// in its DIPs, so no shadow shows past a round corner.
pub fn outer_shadow(
    polygon: Vec<Point>,
    above: f32,
    strength: f32,
    depth: f32,
    within: Vec<Point>,
) -> gpui::AnyElement {
    over_parent(move |bounds, window, cx| {
        if polygon.len() < 3 || strength <= 0.0 || depth <= 0.0 {
            return;
        }
        let (left, top, right, bottom) = extent(&polygon);
        let room = (left - depth, top - depth, right + depth, (bottom + depth).min(above));
        let Some((snapped, origin)) = Snapped::around(window, bounds, room) else { return };
        let placed = snapped.place_from(origin, &polygon);
        let scale = snapped.x_scale;
        let (above, depth) = (origin.1 + above * scale, depth * scale);
        let within = snapped.place_from(origin, &within);
        let numbers: Vec<f32> =
            [above, strength, depth].into_iter().chain(within.iter().flat_map(|&(x, y)| [x, y])).collect();
        let key = key("outer shadow", &snapped, &placed, &numbers);
        let image = picture(window, cx, "outer shadow", key, || {
            let field = raster::signed_field(&placed, snapped.width, snapped.height, depth + 1.0);
            let mut shadow = raster::outer_shadow(&field, snapped.width, snapped.height, above, strength, depth);
            raster::keep_inside(&mut shadow, &within);
            shadow
        });
        paint_image(window, snapped.bounds, image);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dip_line_rounds_as_gpui_does() {
        assert_eq!(hairline(1.0), 1.0);
        assert_eq!(hairline(1.25), 1.0);
        assert_eq!(hairline(1.5), 1.0);
        assert_eq!(hairline(1.75), 2.0);
        assert_eq!(hairline(2.0), 2.0);
        assert_eq!(hairline(2.5), 2.0);
        assert_eq!(hairline(0.5), 1.0);
    }

    #[test]
    fn cut_parts_run_on_past_the_cut() {
        let cut = Cut { top: 40.0, height: 100.0 };
        let part = cut_polygon(200.0, cut, [20.0; 4], 0.6);
        let (top, bottom) = part.iter().fold((f32::MAX, f32::MIN), |(t, b), p| (t.min(p.1), b.max(p.1)));
        assert!((top + 40.0).abs() < 1e-3 && (bottom - 60.0).abs() < 1e-3, "{top} {bottom}");
    }
}
