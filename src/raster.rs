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

    /// Whether nothing at all is drawn.
    pub fn is_clear(&self) -> bool {
        self.bgra.iter().skip(3).step_by(4).all(|&a| a == 0)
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

/// The shade a thing above casts into `polygon` over its top: darkest along the top edge and
/// following its curve, falling off as the square of the way down over `depth` pixels, with
/// none along the sides or the bottom. Where `from` is given, the shade falls from that line
/// instead wherever the shape starts above it, so a part rising above it stays clear.
pub fn top_shade(
    polygon: &[Point],
    width: u32,
    height: u32,
    (depth, from): (f32, Option<f32>),
    strength: f32,
    color: Rgba,
) -> Picture {
    let mut picture = Picture::new(width, height);
    if depth <= 0.0 || strength <= 0.0 || width == 0 || height == 0 {
        return picture;
    }
    let field = signed_field(polygon, width, height, 2.0);
    let (w, h) = (width as usize, height as usize);
    for x in 0..w {
        // Where the shape starts down this column, to a fraction of a pixel.
        let Some(first) = (0..h).find(|&y| field[y * w + x] > -0.5) else { continue };
        let top = first as f32 + 0.5 - field[first * w + x].clamp(-0.5, 1.0);
        let top = from.map_or(top, |from| top.max(from));
        for y in first..h {
            let into = (y as f32 + 0.5 - top) / depth;
            if into >= 1.0 {
                break;
            }
            // Only the part of the pixel below the line it falls from.
            let below = from.map_or(1.0, |from| (y as f32 + 1.0 - from).clamp(0.0, 1.0));
            let shown = coverage(field[y * w + x]) * below;
            let a = color.a * strength * (1.0 - into.max(0.0)).powi(2) * shown;
            if a > 0.0 {
                picture.put(y * w + x, (color.r * a, color.g * a, color.b * a), a);
            }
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

    fn alpha(&self, inside: f32) -> f32 {
        let (spread, blur) = (self.spread.max(0.0), self.blur.max(0.0));
        let fade = if inside <= spread { 1.0 } else { (1.0 - (inside - spread) / blur.max(1.0)).max(0.0).powi(2) };
        self.color.a * fade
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

/// The liquid in a glowing frame (see `oryx_win::goo`), lighting it: brighter or dimmer, and
/// reaching deeper or shallower, where its dye and flow are. `amount` 0 is even light.
#[derive(Clone, Debug, Default)]
pub struct Relief {
    pub amount: f32,
    pub field: std::sync::Arc<crate::goo::Field>,
    /// Where the liquid's top left corner is in the picture, and how many pixels a cell is
    /// across and down.
    pub origin: Point,
    pub cell: Point,
}

impl Relief {
    /// How bright, around 1, and how many times as deep as it would be, the light is at `x`,
    /// `y`.
    pub fn at(&self, x: f32, y: f32) -> (f32, f32) {
        if self.amount <= 0.0 || self.field.cells.is_empty() || self.cell.0 <= 0.0 || self.cell.1 <= 0.0 {
            return (1.0, 1.0);
        }
        // Where the liquid churns, the light burns brighter and reaches further in.
        let stir = self.field.at((x - self.origin.0) / self.cell.0, (y - self.origin.1) / self.cell.1).stir;
        let moving = stir / (stir + 1.0);
        let bright = 1.0 + self.amount * 2.0 * moving;
        let deep = 1.0 + self.amount * 2.4 * moving;
        (bright, deep.clamp(0.25, DEEPEST))
    }
}

/// The most times deeper than its own reach a flickering light shines in: a glow's distance
/// field has to reach that far.
pub const DEEPEST: f32 = 3.0;

/// The relief worked out every few pixels and blended between them: its bumps are dozens of
/// pixels across, so that looks the same and spares the noise's work on every pixel.
struct ReliefGrid {
    /// How bright and how deep the light burns at every few pixels, side by side; empty when
    /// the light is even.
    values: Vec<(f32, f32)>,
    across: usize,
}

impl ReliefGrid {
    const STEP: usize = 4;

    fn new(relief: &Relief, width: u32, height: u32) -> Self {
        if relief.amount <= 0.0 || relief.field.cells.is_empty() {
            return Self { values: Vec::new(), across: 0 };
        }
        let across = width as usize / Self::STEP + 2;
        let down = height as usize / Self::STEP + 2;
        let values = (0..across * down)
            .map(|i| relief.at(((i % across) * Self::STEP) as f32, ((i / across) * Self::STEP) as f32))
            .collect();
        Self { values, across }
    }

    /// How bright, around 1, and how many times as deep as it would be, the light is here.
    fn at(&self, x: usize, y: usize) -> (f32, f32) {
        if self.values.is_empty() {
            return (1.0, 1.0);
        }
        let (gx, gy) = (x / Self::STEP, y / Self::STEP);
        let (tx, ty) = ((x % Self::STEP) as f32 / Self::STEP as f32, (y % Self::STEP) as f32 / Self::STEP as f32);
        let value = |x: usize, y: usize| self.values[y * self.across + x];
        let blend = |pick: fn((f32, f32)) -> f32| {
            let top = pick(value(gx, gy)) + (pick(value(gx + 1, gy)) - pick(value(gx, gy))) * tx;
            let bottom = pick(value(gx, gy + 1)) + (pick(value(gx + 1, gy + 1)) - pick(value(gx, gy + 1))) * tx;
            top + (bottom - top) * ty
        };
        (blend(|v| v.0), blend(|v| v.1))
    }

    /// The deepest any patch reaches, as a share of the light's own reach.
    fn deepest(&self) -> f32 {
        self.values.iter().map(|v| v.1).fold(1.0, f32::max)
    }
}

/// Light shining inward from the edge of the shape `field` was made from (see `signed_field`),
/// each of `lights` over the ones before it, reaching in at most `reach` pixels: by `depths`
/// (see `smooth_depths`), cut off at the shape's own edge, burning unevenly by `relief`.
pub fn glow(
    field: &[f32],
    depths: &[f32],
    width: u32,
    height: u32,
    lights: &[Light],
    reach: f32,
    relief: Relief,
) -> Picture {
    let mut picture = Picture::new(width, height);
    let w = width as usize;
    if w == 0 || field.len() < w * height as usize || depths.len() < w * height as usize {
        return picture;
    }
    let patches = ReliefGrid::new(&relief, width, height);
    let furthest = reach * patches.deepest();
    // A row at a time, shared out over the machine's threads: it's drawn anew as the liquid moves.
    use rayon::prelude::*;
    picture.bgra.par_chunks_mut(w * 4).enumerate().with_min_len(8).for_each(|(y, bgra)| {
        for (x, pixel) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let i = y * w + x;
            let (shown, inside) = (coverage(field[i]), depths[i]);
            if shown <= 0.0 || inside >= furthest + 0.5 {
                continue;
            }
            let (bright, deep) = patches.at(x, y);
            // A deeper patch is lit as a shallower point would be: its light stretched inward.
            let (shown, inside) = (shown * bright, inside / deep);
            if inside >= reach + 0.5 {
                continue;
            }
            let (mut r, mut g, mut b, mut a) = (0.0, 0.0, 0.0, 0.0);
            for light in lights {
                let over = (light.alpha(inside) * shown).min(1.0);
                if over <= 0.0 {
                    continue;
                }
                r = light.color.r * over + r * (1.0 - over);
                g = light.color.g * over + g * (1.0 - over);
                b = light.color.b * over + b * (1.0 - over);
                a = over + a * (1.0 - over);
            }
            put(pixel, (r, g, b), a);
        }
    });
    picture
}

/// How swipely's goo dot looks, with Olex's settings of 2026-11-30: the lamp off and no room
/// light, so the body's dye only darkens what's behind it, and all that shows is the light the
/// goo gives off: its skin, its flakes, and its dye's own glow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GooLook {
    /// The skin's and the flakes' light (swipely's Emission colour, sRGB).
    pub emission: [f32; 3],
    /// Skin glow, its thickness (a share of the half width) and its edge focus.
    pub skin: f32,
    pub skin_thickness: f32,
    pub edge_focus: f32,
    /// Liquid glow, and flow glow: how much more the dye glows where the liquid is stirred.
    pub liquid_glow: f32,
    pub flow_glow: f32,
    /// Flow clearness (-1: calm water is clear, stirred clouds up) and clear where thin (0 to 3).
    pub flow_clear: f32,
    pub clear_thin: f32,
    /// How much the skin mirrors at a grazing angle (swipely's reflection).
    pub reflect: f32,
    /// The flakes' brightness and size, in half widths (swipely's sparkle size 121 %).
    pub flakes: f32,
    pub flake_size: f32,
    /// How bright a flake's glint is as it tumbles through the angle that mirrors the light
    /// to the eye, 0 none.
    pub glint: f32,
    /// The goo's half width, in pixels: its dome rises round over that from its edge.
    pub half: f32,
}

impl Default for GooLook {
    fn default() -> Self {
        let grey = 0x9d as f32 / 255.0;
        GooLook {
            emission: [grey; 3],
            skin: 0.88,
            skin_thickness: 0.005,
            edge_focus: 3.37,
            liquid_glow: 1.29,
            flow_glow: 3.0,
            flow_clear: -1.0,
            clear_thin: 3.0,
            reflect: 1.0,
            flakes: 1.4,
            flake_size: 1.21,
            glint: 1.0,
            half: 24.0,
        }
    }
}

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Swipely's light conversions: a 2.2 power each way.
fn lin(c: [f32; 3]) -> [f32; 3] {
    c.map(|v| v.max(0.0).powf(2.2))
}

/// Swipely's burn: light past full spills into the other channels, toward white.
fn burn(v: [f32; 3]) -> [f32; 3] {
    let spill: f32 = v.iter().map(|c| (c - 1.0).max(0.0)).sum();
    if spill <= 0.0 {
        return v;
    }
    let white = 1.0 - (-1.5 * spill).exp();
    v.map(|c| {
        let c = c.min(1.0);
        c + (1.0 - c) * white
    })
}

/// Swipely's `shellGlow` for a clear skin: how brightly a shell `h` thick glows where its dome is
/// `cz` high (0 at the rim, 1 face on), held toward the rim by edge focus `n`.
fn shell(cz: f32, h: f32, n: f32) -> f32 {
    let c = cz.max(0.0001);
    let x = (0.5 * h).sqrt() / if (n - 1.0).abs() < 0.0001 { c } else { c.powf(n.max(0.0)) };
    let s = x.min(1.0);
    if n > 1.0 {
        let xs = x.min(16.0);
        s + (xs / (1.0 + xs.powi(4)).powf(0.25) - s) * (n - 1.0).clamp(0.0, 1.0)
    } else {
        s
    }
}

/// The skin's thickness at the goo's very edge, against through its middle (swipely's `EDGE`).
const GOO_EDGE: f32 = 0.08;
/// Where clear where thin starts, up the dome (swipely's `HGT_CLEAR`).
const HGT_CLEAR: f32 = 0.35;

/// `(rgb, a)` premultiplied, with light `e` added over it and `t` of it covered (swipely's
/// `glowOn`).
fn glow_on((rgb, a): ([f32; 3], f32), e: [f32; 3], t: f32) -> ([f32; 3], f32) {
    let rgb: [f32; 3] = std::array::from_fn(|i| (rgb[i] * (1.0 - t) + e[i]).min(1.0));
    let a = (a * (1.0 - t) + t).max(rgb[0]).max(rgb[1]).max(rgb[2]).min(1.0);
    (rgb, a)
}

/// A function of one number, worked out once at even steps and read between them: the powers,
/// logs and exponentials the goo takes at every pixel, many times over.
struct Table {
    values: Vec<f32>,
    /// Steps per unit, and the last step's number.
    per: f32,
    last: f32,
}

impl Table {
    fn new(steps: usize, to: f32, of: impl Fn(f32) -> f32) -> Self {
        let per = steps as f32 / to;
        Table { values: (0..=steps + 1).map(|i| of(i as f32 / per)).collect(), per, last: steps as f32 }
    }

    /// The function at `x`, from 0 to the table's end (held there past it), between its steps.
    #[inline(always)]
    fn at(&self, x: f32) -> f32 {
        let at = (x * self.per).clamp(0.0, self.last);
        let i = at as usize;
        let v = self.values[i];
        v + (self.values[i + 1] - v) * (at - i as f32)
    }

    /// The function at the step nearest `x`: for a table fine enough that it's the same.
    #[inline(always)]
    fn near(&self, x: f32) -> f32 {
        self.values[(x * self.per + 0.5).clamp(0.0, self.last) as usize]
    }
}

/// The tables every picture of the goo reads, whatever its look.
struct GooTables {
    /// Swipely's light conversions (a 2.2 power each way): to linear light from 0 to 1, and
    /// back, over the square root (so it's as fine near black, where the curve is steepest) up
    /// to 4.
    to_lin: Table,
    to_srgb: Table,
    /// The log of what dye that solid lets through water one thick, and e to minus a number.
    pass_log: Table,
    fade: Table,
}

/// Dye this solid or more lets nothing through (swipely's `passAt`).
const SOLID: f32 = 0.999;
/// What gets through is nothing once it's e to minus this: far too little to show.
const DARK: f32 = 18.0;

static GOO_TABLES: std::sync::LazyLock<GooTables> = std::sync::LazyLock::new(|| GooTables {
    to_lin: Table::new(4096, 1.0, |x| x.powf(2.2)),
    to_srgb: Table::new(8192, 2.0, |root| (root * root).powf(1.0 / 2.2)),
    pass_log: Table::new(4096, SOLID, |a| (1.0 - a).ln()),
    fade: Table::new(8192, DARK, |x| (-x).exp()),
});

/// What's the same all over one picture of the goo: its look, its liquid, and the tables of
/// what only the dome's height or the liquid's stir decide.
struct GooShader<'a> {
    look: GooLook,
    tables: &'a GooTables,
    /// The liquid, cell by cell, as the picture blends it: its dye's colour in linear light
    /// times how solid it is, how solid, how deep, how its skin tilts (two ways), how stirred.
    cells: Vec<[f32; 8]>,
    size: (usize, usize),
    origin: Point,
    cell: Point,
    half: f32,
    /// See-through where thin, 0 to 1.
    see: f32,
    /// The body's own dye: its colour in linear light, and the log of what it lets through.
    body: [f32; 3],
    emission: [f32; 3],
    /// Fresnel at the skin's grazing edge (Schlick), as swipely's skin covers what's behind it.
    f0: f32,
    /// Where up the dome the eye's way first crosses the water inside the skin.
    inner: f32,
    /// By the dome's height: the skin's own glow (swipely's `shellGlow`), and how much clear
    /// where thin past 1 thins the water there.
    shell: Table,
    thin: Table,
    /// By how stirred the liquid is (eased to 0..1): flow clearness's share of the dye's
    /// thickness (swipely's `flowClearAt`).
    flow_clear: Table,
}

/// How solid the goo's own dye is (swipely's dot colour's alpha).
const BODY_SOLID: f32 = 0.46;

impl<'a> GooShader<'a> {
    fn new(liquid: &crate::goo::Field, origin: Point, cell: Point, look: GooLook) -> Self {
        let look = GooLook {
            flakes: liquid.physics.sparkles,
            flake_size: liquid.physics.sparkle_size,
            glint: liquid.physics.glint,
            ..look
        };
        let sh = look.skin_thickness.clamp(0.001, 1.0);
        let clr = look.clear_thin;
        let flow = look.flow_clear;
        let cells = liquid
            .cells
            .iter()
            .map(|c| {
                let l = lin(c.colour);
                [l[0] * c.amount, l[1] * c.amount, l[2] * c.amount, c.amount, c.depth, c.tilt.0, c.tilt.1, c.stir]
            })
            .collect();
        GooShader {
            look,
            tables: &GOO_TABLES,
            cells,
            size: (liquid.width, liquid.height),
            origin,
            cell,
            half: look.half.max(1.0),
            see: liquid.physics.see_through.clamp(0.0, 1.0),
            body: lin(crate::goo::BODY_DYE),
            emission: lin(look.emission),
            f0: 0.02 + 0.9 * look.reflect * look.reflect,
            inner: (sh * (2.0 - sh)).sqrt(),
            shell: Table::new(2048, 1.0, |cz| shell(cz, sh, look.edge_focus) * look.skin),
            thin: Table::new(1024, 1.0, |cz| {
                if clr > 1.0 { 0.03f32.powf(0.5 * (clr - 1.0).min(2.0) * smoothstep(HGT_CLEAR, 1.0, cz)) } else { 1.0 }
            }),
            flow_clear: Table::new(512, 1.0, |stir| {
                let u = smoothstep(0.0, 0.8, stir);
                0.04f32.powf(flow.abs() * if flow > 0.0 { u } else { 1.0 - u })
            }),
        }
    }

    /// The liquid at a pixel, blended between its cells (see `cells`): over the three nearest
    /// each way, by a smooth bump (a quadratic spline), so its slope never steps at a cell's
    /// edge and a peak a cell wide shows round, not as a four-pointed star.
    #[inline(always)]
    fn liquid(&self, x: f32, y: f32) -> [f32; 8] {
        let (w, h) = self.size;
        let x = ((x - self.origin.0) / self.cell.0 - 0.5).clamp(0.0, (w - 1) as f32);
        let y = ((y - self.origin.1) / self.cell.1 - 0.5).clamp(0.0, (h - 1) as f32);
        let (gx, gy) = (x.round(), y.round());
        let shares = |f: f32| [0.5 * (0.5 - f) * (0.5 - f), 0.75 - f * f, 0.5 * (0.5 + f) * (0.5 + f)];
        let (sx, sy) = (shares(x - gx), shares(y - gy));
        let (gx, gy) = (gx as usize, gy as usize);
        let cols = [gx.saturating_sub(1), gx, (gx + 1).min(w - 1)];
        let rows = [gy.saturating_sub(1), gy, (gy + 1).min(h - 1)];
        let mut sum = [0.0f32; 8];
        for (row, wy) in rows.iter().zip(sy) {
            for (col, wx) in cols.iter().zip(sx) {
                let cell = &self.cells[row * w + col];
                let share = wx * wy;
                for (s, c) in sum.iter_mut().zip(cell) {
                    *s += c * share;
                }
            }
        }
        sum
    }

    /// To display colour from linear light.
    #[inline(always)]
    fn srgb(&self, c: [f32; 3]) -> [f32; 3] {
        c.map(|v| if v < 4.0 { self.tables.to_srgb.near(v.max(0.0).sqrt()) } else { v.powf(1.0 / 2.2) })
    }

    /// The log of what dye `a` solid lets through water one thick: nothing past almost solid,
    /// as swipely's `passAt`.
    #[inline(always)]
    fn pass_log(&self, a: f32) -> f32 {
        if a < SOLID { self.tables.pass_log.at(a) } else { -DARK * 64.0 }
    }

    /// What water `th` thick lets through, from its `log` (see `pass_log`); nothing where
    /// that's too little to show.
    #[inline(always)]
    fn pass_of(&self, log: f32, th: f32) -> f32 {
        let power = -th * log;
        if power < DARK { self.tables.fade.at(power) } else { 0.0 }
    }

    /// The goo's colour (premultiplied) and alpha at a pixel `d` inside its edge and `deep`
    /// in it (the same but with the creases rounded), at `x`, `y`, with the flakes' light
    /// `speck` there; None outside it. As swipely's shader with the lamp
    /// off: the body's dye only darkens what's behind it, and all that shows is the light the
    /// goo gives off.
    #[inline(always)]
    fn pixel(&self, (d, deep): (f32, f32), x: f32, y: f32, (speck, glint): (f32, f32)) -> Option<([f32; 3], f32)> {
        let ac = coverage(d);
        if ac <= 0.0 {
            return None;
        }
        let look = &self.look;
        // The dome: 0 at the rim, round to 1 face on (swipely's `domeAt`).
        let t = (1.0 - deep.max(0.0) / self.half).clamp(0.0, 1.0);
        let cz = (1.0 - t * t).max(0.0).sqrt();
        let here = self.liquid(x, y);
        let amount = here[3];
        let colour: [f32; 3] =
            if amount > 1e-5 { std::array::from_fn(|i| (here[i] / amount).clamp(0.0, 1.0)) } else { self.body };
        // See-through where thin: the liquid's depth is the water's, and its dye thins with it
        // to four fifths (swipely's see-through and compressibility at 1).
        let depth = 1.0 + ((2.0 * (0.5 + (here[4] - 1.0) * 0.8).clamp(0.0, 1.0)).max(0.04) - 1.0) * self.see;
        let solid = amount * (1.0 - 0.2 * self.see);
        let stir = here[7] / (1.0 + here[7] * here[7]).sqrt();
        let face = smoothstep(HGT_CLEAR, 1.0, cz);
        // Flow clearness's share of the dye's thickness, faded out as the dome turns from the eye.
        let clear = if look.flow_clear != 0.0 { 1.0 + (self.flow_clear.at(stir) - 1.0) * face } else { 1.0 };
        // How thick the water is (swipely's `thickAt`, a full dome).
        let dd = if clear != 1.0 { (depth * clear).clamp(0.04, 2.0) } else { depth };
        let th = (GOO_EDGE + (1.0 - GOO_EDGE) * cz) * dd;
        // What gets through it (swipely's `waterPass`, with clear where thin): the water as
        // thick as it counts, for all of it and for the half in front of the flakes, and the
        // most solid a dye counts as.
        let clr = look.clear_thin;
        let w = if clr > 0.0 { clr.min(1.0) * face } else { 0.0 };
        let thin = self.thin.at(cz);
        let counted = |th: f32| {
            if clr <= 0.0 {
                return th;
            }
            let s = (0.5 * th).min(1.0);
            th * (1.0 + (s * s / cz.max(HGT_CLEAR) - 1.0) * w) * thin
        };
        let tc = counted(th);
        let most = (if clear < 1.0 { 0.9 + 0.1 * clear } else { 1.0 }).min(1.0 - 0.1 * w);
        let log = |a: f32| self.pass_log(a.min(most));
        let (dye_log, body_log) = (log(solid), log(BODY_SOLID));
        // A colour at a time: what the water lets through of light from behind it (swipely's
        // `waterFilter`), which is also what its dye's own light comes through.
        let logs: [f32; 3] = std::array::from_fn(|i| log(solid * (1.0 - colour[i])));
        let through: [f32; 3] = std::array::from_fn(|i| self.pass_of(logs[i], tc));
        // What the dye lets through of light given off inside the water, past what the body's
        // own dye would (swipely's `dyeFilter`), from what each lets through.
        let dye_filter = |dye: f32, body: f32| -> [f32; 3] {
            std::array::from_fn(|i| {
                let fc = (1.0 + (colour[i] - 1.0) * (1.0 - dye)).max(0.0001);
                let fb = (1.0 + (self.body[i] - 1.0) * (1.0 - body)).max(0.0001);
                (fc / fb).clamp(0.0, 1.0)
            })
        };
        // The body: with no light on it, it's dark, as solid as its water covers.
        let passed = self.pass_of(dye_log, tc);
        let mut o = ([0.0; 3], (1.0 - passed) * ac);
        // The skin's own light, half of it from the far side through the water; dimmer where
        // the liquid's surface tilts the skin over it (swipely's `surfaceLight`, the lamp off).
        let tilt = 1.4 * 1.4 * (here[5] * here[5] + here[6] * here[6]);
        let relief = (1.0 + 1.6 * (1.0 / (1.0 + tilt).sqrt() - 1.0)).max(0.0);
        let eg = self.shell.at(cz) * relief;
        let df = dye_filter(passed, self.pass_of(body_log, tc));
        let k = smoothstep(self.inner, (self.inner + 0.3).min(1.0), cz);
        let fg: [f32; 3] = std::array::from_fn(|i| 0.5 + 0.5 * (df[i] + (through[i] - df[i]) * k));
        let gl = self.srgb(std::array::from_fn(|i| self.emission[i] * fg[i])).map(|v| v * eg);
        let gs = burn(gl).map(|v| v * ac);
        let om = 1.0 - cz.max(0.001);
        let gt = ac * (1.0 - self.f0) * om.powi(5);
        o = glow_on(o, gs, gt);
        // The flakes, in the water's middle: half its dye in front of them.
        let fe = 0.6 * (look.flakes * speck).powi(2).min(1.0);
        if fe > 0.0 {
            let half = counted(th * 0.5);
            let ff = dye_filter(self.pass_of(dye_log, half), self.pass_of(body_log, half));
            let gf = self.srgb(std::array::from_fn(|i| self.emission[i] * ff[i])).map(|v| v * fe * ac);
            o = glow_on(o, gf, 0.0);
            // Its glint: the light mirrored off it, white through the dye in front, added.
            let gg = (look.glint * glint).min(1.0) * ac;
            if gg > 0.0 {
                o = glow_on(o, self.srgb(ff).map(|v| v * gg), 0.0);
            }
        }
        // The dye's own light all through the water, as the eye sees it (swipely's
        // `liquidLight`, with a clear skin), brighter where it's stirred, added in linear light
        // and burnt.
        let glow = look.liquid_glow * (1.0 + look.flow_glow * stir) * ac * solid * th;
        let lit: [f32; 3] = std::array::from_fn(|i| {
            // The log of what came through is known from how it was worked out.
            let q = (-tc * logs[i]).min(13.8);
            let share = if q < 1e-4 { 1.0 } else { (1.0 - through[i]) / q };
            self.tables.to_lin.near(o.0[i]) + glow * colour[i] * share
        });
        let lv = burn(self.srgb(lit));
        Some((lv, o.1.max(lv[0]).max(lv[1]).max(lv[2]).min(1.0)))
    }
}

/// The goo filling the shape `field` was made from (see `signed_field`), as swipely draws its
/// goo dot: `liquid` (see `oryx_win::goo`) placed with its top left corner at `origin`, `cell`
/// pixels a cell, in `look`. Its dome rises by `depths` (see `smooth_depths`), so no crease
/// runs in from a corner. Its rows are drawn on as many threads as the machine has to spare.
pub fn goo(
    (field, depths): (&[f32], &[f32]),
    width: u32,
    height: u32,
    liquid: &crate::goo::Field,
    origin: Point,
    cell: Point,
    look: GooLook,
) -> Picture {
    let mut picture = Picture::new(width, height);
    let (w, h) = (width as usize, height as usize);
    if liquid.cells.is_empty() || cell.0 <= 0.0 || cell.1 <= 0.0 || w * h == 0 || field.len().min(depths.len()) < w * h
    {
        return picture;
    }
    let shader = GooShader::new(liquid, origin, cell, look);
    // The flakes: each pixel shows the brightest one there, a speck (swipely's
    // `particleGlints`), as bright as it is (they give off their own light).
    let mut specks = vec![(0.0f32, 0.0f32); w * h];
    let r0 = 0.035 * shader.look.flake_size * shader.half;
    let r = r0.max(1.5);
    let dim = r0 * r0 / (r * r);
    let rho = 1.7 * r;
    let reach = rho.ceil() as isize;
    if shader.look.flakes > 0.0 {
        for &(fx, fy, catch) in &liquid.flakes {
            let (px, py) = (origin.0 + fx * cell.0, origin.1 + fy * cell.1);
            for y in (py as isize - reach).max(0)..(py as isize + reach + 1).min(h as isize) {
                for x in (px as isize - reach).max(0)..(px as isize + reach + 1).min(w as isize) {
                    let (dx, dy) = (x as f32 + 0.5 - px, y as f32 + 0.5 - py);
                    let d2 = dx * dx + dy * dy;
                    let fall = (1.0 - d2 / (rho * rho)).max(0.0);
                    if fall <= 0.0 {
                        continue;
                    }
                    let spot = (-2.0 * d2 / (r * r)).exp() * fall * fall * dim;
                    let i = y as usize * w + x as usize;
                    specks[i] = (specks[i].0.max(spot), specks[i].1.max(spot * catch));
                }
            }
        }
    }
    // A row at a time, shared out over the machine's threads.
    use rayon::prelude::*;
    let row = |(y, bgra): (usize, &mut [u8])| {
        let from = y * w;
        for (x, pixel) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let i = from + x;
            if let Some((rgb, a)) = shader.pixel((field[i], depths[i]), x as f32 + 0.5, y as f32 + 0.5, specks[i]) {
                put(pixel, (rgb[0], rgb[1], rgb[2]), a);
            }
        }
    };
    picture.bgra.par_chunks_mut(w * 4).enumerate().with_min_len(4).for_each(row);
    picture
}

/// Light glowing out from behind the shape `field` was made from, around its edge: each of
/// `lights` over the ones before, by how far out a pixel is, reaching out at most `reach`
/// pixels; none inside, where the shape covers it.
pub fn halo(field: &[f32], width: u32, height: u32, lights: &[Light], reach: f32) -> Picture {
    let mut picture = Picture::new(width, height);
    for (i, &d) in field.iter().enumerate().take(width as usize * height as usize) {
        let out = -d;
        if out >= reach || out < -0.5 {
            continue;
        }
        let out = out.max(0.0);
        let (mut r, mut g, mut b, mut a) = (0.0, 0.0, 0.0, 0.0);
        for light in lights {
            let over = light.alpha(out);
            if over <= 0.0 {
                continue;
            }
            r = light.color.r * over + r * (1.0 - over);
            g = light.color.g * over + g * (1.0 - over);
            b = light.color.b * over + b * (1.0 - over);
            a = over + a * (1.0 - over);
        }
        picture.put(i, (r, g, b), a);
    }
    picture
}

/// The shadow the shape `field` was made from casts outward, only on rows above `above`:
/// `strength` black at its edge, falling off as the square of the way out over `depth` pixels.
pub fn outer_shadow(field: &[f32], width: u32, height: u32, above: f32, strength: f32, depth: f32) -> Picture {
    let mut picture = Picture::new(width, height);
    if depth <= 0.0 || strength <= 0.0 {
        return picture;
    }
    for (i, &d) in field.iter().enumerate().take(width as usize * height as usize) {
        let y = (i / width as usize) as f32;
        // Only outside the shape, and above the line: the part of the pixel above it.
        let shown = (1.0 - coverage(d)) * (above - y).clamp(0.0, 1.0);
        let out = (-d).max(0.0);
        if shown <= 0.0 || out >= depth {
            continue;
        }
        let a = strength * (1.0 - out / depth).powi(2) * shown;
        picture.put(i, (0.0, 0.0, 0.0), a);
    }
    picture
}

/// Leaves of `picture` only what's inside `polygon`, smooth along its edge: light and shadow
/// drawn around a thing in a panel end at the panel's own shape.
pub fn keep_inside(picture: &mut Picture, polygon: &[Point]) {
    let field = signed_field(polygon, picture.width, picture.height, 2.0);
    for (pixel, &d) in picture.bgra.as_chunks_mut::<4>().0.iter_mut().zip(&field) {
        if d < 0.5 {
            pixel[3] = (pixel[3] as f32 * coverage(d)).round() as u8;
        }
    }
}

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

    fn relief(amount: f32, seconds: usize) -> Relief {
        let mut goo = crate::goo::Goo::new(5);
        goo.fit(&[(0.0, 0.0), (194.0, 0.0), (194.0, 106.0), (0.0, 106.0)], (0.0, 0.0), 53.0);
        goo.switch(true, (90.0, 40.0), None);
        for _ in 0..seconds * 30 {
            goo.advance(1.0 / 30.0);
        }
        Relief { amount, field: goo.field(), origin: (0.0, 0.0), cell: (2.5, 2.5) }
    }

    #[test]
    fn a_relief_blended_between_every_few_pixels_matches_the_relief() {
        let relief = relief(0.6, 1);
        let grid = ReliefGrid::new(&relief, 97, 53);
        for (x, y) in [(0, 0), (1, 2), (50, 31), (96, 52), (95, 3)] {
            assert!((grid.at(x, y).0 - relief.at(x as f32, y as f32).0).abs() < 0.2, "at {x}, {y}");
        }
        // How deep it shines varies too, and not just with the brightness.
        let depths: Vec<f32> = (0..90).step_by(9).map(|x| grid.at(x, 20).1).collect();
        assert!(depths.iter().fold(0.0f32, |m, d| m.max(*d)) - depths.iter().fold(9.0f32, |m, d| m.min(*d)) > 0.1);
        assert_eq!(ReliefGrid::new(&Relief::default(), 97, 53).at(5, 5), (1.0, 1.0));
    }

    #[test]
    fn the_goo_glows_at_its_rim_and_is_clear_face_on() {
        let mut liquid = crate::goo::Goo::new(3);
        liquid.fit(&[(0.0, 0.0), (80.0, 0.0), (80.0, 40.0), (0.0, 40.0)], (0.0, 0.0), 20.0);
        liquid.advance(0.1);
        let field = signed_field(&rect(0.0, 0.0, 80.0, 40.0), 80, 40, 30.0);
        let depths = smooth_depths(&field, 80, 40, 3);
        let look = GooLook { half: 20.0, ..Default::default() };
        let picture = goo((&field, &depths), 80, 40, &liquid.field(), (0.0, 0.0), (4.0, 4.0), look);
        let (rim, face) = (picture.alpha(40, 0), picture.alpha(40, 20));
        assert!(rim > 100 && face < 90, "{rim} {face}");
    }

    #[test]
    fn keeping_inside_clears_what_is_outside_the_shape() {
        let mut picture = Picture { width: 8, height: 4, bgra: vec![255; 8 * 4 * 4] };
        keep_inside(&mut picture, &[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)]);
        assert_eq!((picture.alpha(1, 1), picture.alpha(3, 2)), (255, 255));
        assert_eq!((picture.alpha(4, 1), picture.alpha(7, 3)), (0, 0));
    }

    const WHITE: Rgba = Rgba { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    const GREY: Rgba = Rgba { r: 0.5, g: 0.5, b: 0.5, a: 1.0 };

    fn rect(l: f32, t: f32, r: f32, b: f32) -> Vec<Point> {
        vec![(l, t), (r, t), (r, b), (l, b)]
    }

    #[test]
    fn top_shade_falls_off_downward_with_none_on_the_sides() {
        let black = Rgba { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
        let picture = top_shade(&rect(0.0, 2.0, 20.0, 20.0), 20, 20, (8.0, None), 1.0, black);
        assert_eq!(picture.alpha(10, 0), 0);
        assert!(picture.alpha(10, 2) > 200);
        assert!(picture.alpha(10, 2) > picture.alpha(10, 5));
        assert!(picture.alpha(10, 5) > picture.alpha(10, 8));
        assert_eq!(picture.alpha(10, 12), 0);
        // Same down every column: nothing from the sides.
        assert_eq!(picture.alpha(0, 5), picture.alpha(10, 5));
        // From a line below the top, none above it.
        let from = top_shade(&rect(0.0, 2.0, 20.0, 20.0), 20, 20, (8.0, Some(6.0)), 1.0, black);
        assert_eq!(from.alpha(10, 3), 0);
        assert!(from.alpha(10, 6) > 200);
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
    fn glow_shines_in_from_the_edge_only() {
        let square = rect(0.0, 0.0, 40.0, 40.0);
        let field = signed_field(&square, 40, 40, 20.0);
        let light = Light { spread: 2.0, blur: 10.0, color: WHITE };
        let depths = smooth_depths(&field, 40, 40, 3);
        let picture = glow(&field, &depths, 40, 40, &[light], 20.0, Relief::default());
        assert_eq!(picture.alpha(0, 20), 255);
        assert!(picture.alpha(6, 20) > 0 && picture.alpha(6, 20) < 255);
        assert_eq!(picture.alpha(20, 20), 0);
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
    fn halo_glows_outside_only() {
        let square = rect(10.0, 10.0, 30.0, 30.0);
        let field = signed_field(&square, 40, 40, 12.0);
        let light = Light { spread: 1.0, blur: 8.0, color: WHITE };
        let picture = halo(&field, 40, 40, &[light], 10.0);
        assert!(picture.alpha(8, 20) > 0);
        assert_eq!(picture.alpha(20, 20), 0);
        assert_eq!(picture.alpha(0, 0), 0);
    }

    #[test]
    fn relief_follows_the_liquid_as_it_moves() {
        let (now, later) = (relief(0.4, 1), relief(0.4, 2));
        let samples: Vec<f32> = (0..200).map(|i| now.at(i as f32 * 3.0, i as f32 * 1.7).0).collect();
        assert!(samples.iter().all(|&f| (1.0..=2.0).contains(&f)));
        assert!(samples.iter().any(|&f| (f - 1.0).abs() > 0.03));
        assert!((0..50).any(|i| (now.at(i as f32 * 5.0, 20.0).0 - later.at(i as f32 * 5.0, 20.0).0).abs() > 0.05));
        assert_eq!(Relief::default().at(5.0, 5.0), (1.0, 1.0));
    }

    #[test]
    fn outer_shadow_falls_outside_and_above_only() {
        let square = rect(10.0, 10.0, 30.0, 30.0);
        let field = signed_field(&square, 40, 40, 12.0);
        let picture = outer_shadow(&field, 40, 40, 20.0, 1.0, 10.0);
        assert!(picture.alpha(5, 15) > 0, "beside it, above the line");
        assert_eq!(picture.alpha(5, 25), 0, "below the line");
        assert_eq!(picture.alpha(20, 15), 0, "inside");
        assert_eq!(picture.alpha(0, 0), 0, "too far out");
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
            assert!(!picture.is_clear());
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

#[cfg(test)]
mod look {
    use super::*;

    /// How long a step of the liquid and a frame of its picture take, at the launcher's size
    /// on a 150 % display.
    #[test]
    #[ignore]
    fn time_goo_frames() {
        let (dw, dh) = (700.0f32, 84.0f32);
        let polygon: Vec<Point> = vec![
            (0.0, 36.0),
            (200.0, 36.0),
            (200.0, 0.0),
            (330.0, 0.0),
            (330.0, 36.0),
            (dw, 36.0),
            (dw, dh),
            (0.0, dh),
        ];
        let mut liquid = crate::goo::Goo::new(11);
        liquid.fit(&polygon, (0.0, 0.0), 24.0);
        let mut physics = crate::goo::Physics::default();
        if let Some(count) = std::env::var("SPARKLES").ok().and_then(|n| n.parse::<f32>().ok()) {
            physics.sparkle_count = count;
        }
        if let Some(detail) = std::env::var("CELL").ok().and_then(|n| n.parse::<f32>().ok()) {
            physics.detail = detail;
        }
        liquid.set_physics(physics);
        liquid.fit(&polygon, (0.0, 0.0), 24.0);
        liquid.switch(true, (265.0, 18.0), Some([0.2, 0.7, 1.0]));
        let started = std::time::Instant::now();
        for _ in 0..120 {
            liquid.advance(1.0 / 60.0);
        }
        let field = liquid.field();
        println!(
            "step + field ({}x{} cells, {} Hz): {:.2} ms a step",
            field.width,
            field.height,
            liquid.physics().rate,
            started.elapsed().as_secs_f32() * 1000.0 / 120.0 / (liquid.physics().rate / 60.0)
        );
        let scale = 1.5;
        let (w, h) = ((dw * scale) as u32, (dh * scale) as u32);
        let placed: Vec<Point> = polygon.iter().map(|&(x, y)| (x * scale, y * scale)).collect();
        let started = std::time::Instant::now();
        for _ in 0..10 {
            let field = signed_field(&placed, w, h, 24.0 * scale + 2.0);
            std::hint::black_box(smooth_depths(&field, w, h, 9));
        }
        println!("signed field: {:.2} ms", started.elapsed().as_secs_f32() * 100.0);
        let field = signed_field(&placed, w, h, 24.0 * scale + 2.0);
        let deep = smooth_depths(&field, w, h, 9);
        let here = liquid.field();
        let cell = (here.cell * scale, here.cell * scale);
        let started = std::time::Instant::now();
        for _ in 0..20 {
            let look = GooLook { half: 24.0 * scale, ..Default::default() };
            std::hint::black_box(goo((&field, &deep), w, h, &here, (0.0, 0.0), cell, look));
        }
        println!("picture {w}x{h}: {:.2} ms", started.elapsed().as_secs_f32() * 1000.0 / 20.0);
        let wide = signed_field(&placed, w, h, 60.0 * scale * DEEPEST + 19.0);
        let depths = smooth_depths(&wide, w, h, 9);
        let white = Rgba { r: 1.0, g: 1.0, b: 1.0, a: 0.6 };
        let lights = [Light { spread: 0.0, blur: 30.0, color: white }, Light { spread: 1.0, blur: 6.0, color: white }];
        let started = std::time::Instant::now();
        for _ in 0..20 {
            let relief = Relief { amount: 0.5, field: here.clone(), origin: (0.0, 0.0), cell };
            std::hint::black_box(glow(&wide, &depths, w, h, &lights, 30.0, relief));
        }
        println!("glow over it: {:.2} ms", started.elapsed().as_secs_f32() * 1000.0 / 20.0);
        let started = std::time::Instant::now();
        let wide = signed_field(&placed, w, h, 60.0 * scale * DEEPEST + 19.0);
        std::hint::black_box(smooth_depths(&wide, w, h, 9));
        println!("glow's field: {:.2} ms", started.elapsed().as_secs_f32() * 1000.0);
        // A line more: the frame grows, a few DIPs a frame.
        let started = std::time::Instant::now();
        for k in 1..=10 {
            let grown: Vec<Point> =
                polygon.iter().map(|&(x, y)| (x, if y > 40.0 { y + 2.0 * k as f32 } else { y })).collect();
            liquid.fit(&grown, (0.0, 0.0), 24.0);
        }
        println!("fit a growing frame: {:.2} ms", started.elapsed().as_secs_f32() * 1000.0 / 10.0);
        let started = std::time::Instant::now();
        for k in 1..=10 {
            let moved: Vec<Point> =
                polygon.iter().map(|&(x, y)| (if y < 36.0 { x + k as f32 } else { x }, y + 20.0)).collect();
            liquid.fit(&moved, (0.0, 0.0), 24.0);
        }
        println!("fit a moving tab: {:.2} ms", started.elapsed().as_secs_f32() * 1000.0 / 10.0);
    }

    /// Draws the goo over a dark panel into `build/goo-*.ppm`, to look at by eye.
    #[test]
    #[ignore]
    fn draw_goo_frames() {
        let (w, h) = (600u32, 100u32);
        let h2 = h + 60;
        let mut liquid = crate::goo::Goo::new(11);
        // The chosen tab over the input: a bump on top, as the launcher's frame.
        let mut polygon: Vec<Point> = vec![
            (0.0, 40.0),
            (200.0, 40.0),
            (200.0, 0.0),
            (330.0, 0.0),
            (330.0, 40.0),
            (600.0, 40.0),
            (600.0, 100.0),
            (0.0, 100.0),
        ];
        if let Some(detail) = std::env::var("CELL").ok().and_then(|n| n.parse::<f32>().ok()) {
            let slip = std::env::var("SLIP").ok().and_then(|n| n.parse::<f32>().ok()).unwrap_or(1.0);
            liquid.set_physics(crate::goo::Physics { detail, slip, ..Default::default() });
        }
        liquid.fit(&polygon, (0.0, 0.0), 50.0);
        let mut field = signed_field(&polygon, w, h, 40.0);
        std::fs::create_dir_all("build").unwrap();
        let mut t = 0.0;
        for (name, until, switch) in [
            ("rest", 2.0, None),
            ("kick", 2.1, Some((265.0, 20.0))),
            ("shake", 2.4, None),
            ("after", 3.5, None),
            ("late", 8.0, None),
            ("grown", 8.6, None),
        ] {
            if let Some(at) = switch {
                liquid.switch(true, at, Some([0.2, 0.7, 1.0]));
            }
            if name == "grown" {
                // The prompt grew two lines: the frame is taller, its top higher on screen.
                polygon = polygon.iter().map(|&(x, y)| (x, if y > 50.0 { y + 60.0 } else { y })).collect();
                liquid.fit(&polygon, (0.0, -60.0), 50.0);
                field = signed_field(&polygon, w, h2, 40.0);
            }
            while t < until {
                liquid.advance(1.0 / 30.0);
                t += 1.0 / 30.0;
            }
            let here = liquid.field();
            let (lo, hi) = here.cells.iter().fold((9.0f32, 0.0f32), |(l, h), c| (l.min(c.depth), h.max(c.depth)));
            let stir = here.cells.iter().map(|c| c.stir).fold(0.0f32, f32::max);
            println!("{name}: depth {lo:.2}..{hi:.2}, most stir {stir:.2}, energy {:.2}", liquid.energy());
            let cell = (liquid.field().cell, liquid.field().cell);
            let h = if name == "grown" { h2 } else { h };
            let deep = smooth_depths(&field, w, h, 6);
            let pic = goo((&field, &deep), w, h, &here, (0.0, 0.0), cell, GooLook { half: 50.0, ..Default::default() });
            let mut out = format!("P6 {w} {h} 255\n").into_bytes();
            for i in 0..(w * h) as usize {
                let a = pic.bgra[i * 4 + 3] as f32 / 255.0;
                let bg = 0.12;
                for c in [2, 1, 0] {
                    let v = pic.bgra[i * 4 + c] as f32 / 255.0;
                    out.push(((v * a + bg * (1.0 - a)) * 255.0) as u8);
                }
            }
            std::fs::write(format!("build/goo-{name}.ppm"), out).unwrap();
        }
    }
}
