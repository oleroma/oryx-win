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
    fn put(&mut self, i: usize, (r, g, b): (f32, f32, f32), a: f32) {
        if a <= 0.0 {
            return;
        }
        let byte = |v: f32| (v / a * 255.0).round().clamp(0.0, 255.0) as u8;
        self.bgra[i * 4..i * 4 + 4].copy_from_slice(&[
            byte(b),
            byte(g),
            byte(r),
            (a * 255.0).round().clamp(0.0, 255.0) as u8,
        ]);
    }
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
    let (w, h) = (width as usize, height as usize);
    // A box blur twice over, across then down, from running sums: close to a soft blur.
    let blur = |from: &[f32], to: &mut [f32], count: usize, step: usize, lines: usize, line_step: usize| {
        let r = radius as usize;
        let span = (2 * r + 1) as f32;
        for line in 0..lines {
            let at = |i: usize| line * line_step + i * step;
            let edge = |i: isize| from[at(i.clamp(0, count as isize - 1) as usize)];
            let mut sum: f32 = (-(r as isize)..=r as isize).map(edge).sum();
            for i in 0..count {
                to[at(i)] = sum / span;
                sum += edge(i as isize + r as isize + 1) - edge(i as isize - r as isize);
            }
        }
    };
    let (mut a, mut b) = (depths.clone(), vec![0.0; depths.len()]);
    for _ in 0..2 {
        blur(&a, &mut b, w, 1, h, w);
        blur(&b, &mut a, h, w, w, 1);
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
    pub field: std::rc::Rc<crate::goo::Field>,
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
    let patches = ReliefGrid::new(&relief, width, height);
    let furthest = reach * patches.deepest();
    for (i, (&d, &inside)) in field.iter().zip(depths).enumerate().take(width as usize * height as usize) {
        let shown = coverage(d);
        if shown <= 0.0 || inside >= furthest + 0.5 {
            continue;
        }
        let (bright, deep) = patches.at(i % width as usize, i / width as usize);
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
        picture.put(i, (r, g, b), a);
    }
    picture
}

/// How swipely's goo dot looks, with Olex's settings of 2026-11-30 (lamp off: only the light
/// the goo gives off shows, and its dye darkens what's behind it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GooLook {
    /// The light of its skin, its flakes, and of its dye, as swipely's emission colour (sRGB).
    pub emission: [f32; 3],
    /// How bright its skin glows, how thin it is (a share of the dome), and how tight to the
    /// rim it's held (edge focus, swipely's n).
    pub skin: f32,
    pub skin_thickness: f32,
    pub edge_focus: f32,
    /// How brightly its dye glows, and how much more where it churns.
    pub liquid_glow: f32,
    pub flow_glow: f32,
    /// How clear calm liquid is (swipely's flow clearness, -1: calm is clear, churning solid),
    /// and how clear the face-on middle is (clear where thin, 0 to 3).
    pub flow_clear: f32,
    pub clear_thin: f32,
    /// How bright its flakes are, and how big, in pixels across.
    pub flakes: f32,
    pub flake_size: f32,
    /// How far in from its rim the goo's dome rises to its full height, in pixels.
    pub dome: f32,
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
            flakes: 1.0,
            flake_size: 2.0,
            dome: 16.0,
        }
    }
}

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn to_srgb(c: f32) -> f32 {
    let c = c.max(0.0);
    if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// Swipely's shell profile: how bright a skin of thickness `h` glows where its dome is at
/// height `cz` (0 at the rim, 1 face on), held to the rim by edge focus `n`. A clear skin.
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

/// Swipely's burn: light past full spills into white.
fn burn(v: [f32; 3]) -> [f32; 3] {
    let spill: f32 = v.iter().map(|c| (c - 1.0).max(0.0)).sum();
    let white = 1.0 - (-1.5 * spill).exp();
    v.map(|c| {
        let c = c.min(1.0);
        c + (1.0 - c) * white
    })
}

/// The goo filling the shape `field` was made from (see `signed_field`), as swipely draws its
/// dot: `liquid` (see `oryx_win::goo`) placed with its top left corner at `origin`, `cell`
/// pixels a cell, in `look`.
pub fn goo(
    field: &[f32],
    width: u32,
    height: u32,
    liquid: &crate::goo::Field,
    origin: Point,
    cell: Point,
    look: GooLook,
) -> Picture {
    let mut picture = Picture::new(width, height);
    if liquid.cells.is_empty() || cell.0 <= 0.0 || cell.1 <= 0.0 {
        return picture;
    }
    let (w, h) = (width as usize, height as usize);
    // The flakes first: each a soft speck, as bright as it catches the light.
    let mut specks = vec![0.0f32; w * h];
    let radius = (look.flake_size / 2.0).max(0.75);
    let reach = (radius * 2.0).ceil() as isize;
    for &(fx, fy, facing) in &liquid.flakes {
        let (px, py) = (origin.0 + fx * cell.0, origin.1 + fy * cell.1);
        let strength = look.flakes * 0.6 * facing * facing;
        if strength <= 0.01 {
            continue;
        }
        for y in (py as isize - reach).max(0)..(py as isize + reach + 1).min(h as isize) {
            for x in (px as isize - reach).max(0)..(px as isize + reach + 1).min(w as isize) {
                let (dx, dy) = (x as f32 + 0.5 - px, y as f32 + 0.5 - py);
                let spot = (-2.0 * (dx * dx + dy * dy) / (radius * radius)).exp();
                specks[y as usize * w + x as usize] += strength * spot;
            }
        }
    }
    let emission = look.emission.map(to_linear);
    for (i, &d) in field.iter().enumerate().take(w * h) {
        let shown = coverage(d);
        if shown <= 0.0 {
            continue;
        }
        let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
        // The dome: 0 at the rim, rising round to 1 face on.
        let t = (1.0 - d.max(0.0) / look.dome.max(1.0)).max(0.0);
        let cz = (1.0 - t * t).max(0.0).sqrt();
        let liquid = liquid.at((x - origin.0) / cell.0, (y - origin.1) / cell.1);
        let stir = liquid.stir / (1.0 + liquid.stir * liquid.stir).sqrt();
        let face = smoothstep(0.35, 1.0, cz);
        // How much dye the eye looks through: more toward the rim, cut face on (clear where
        // thin), clear where calm (flow clearness), thickening as it churns.
        let mut column = liquid.amount * 2.0 * (0.35 + cz) / 1.35;
        if look.clear_thin > 1.0 {
            column *= 0.03f32.powf(0.5 * (look.clear_thin - 1.0).min(2.0) * face);
        }
        if look.flow_clear != 0.0 {
            let u = smoothstep(0.0, 0.8, stir);
            let clear = 0.04f32.powf(look.flow_clear.abs() * if look.flow_clear > 0.0 { u } else { 1.0 - u });
            column *= 1.0 + (clear - 1.0) * face;
        }
        let colour = liquid.colour.map(to_linear);
        // Each colour passes as the dye lets it: a coloured dye holds back the others.
        let pass = colour.map(|c| (-column * (0.15 + 2.5 * (1.0 - c))).exp());
        let passed = (pass[0] + pass[1] + pass[2]) / 3.0;
        let held = 1.0 - passed;
        // The dye's own light, brighter where it churns; the skin, at the rim; the flakes.
        let lit = look.liquid_glow * (1.0 + look.flow_glow * stir) * held * 0.35;
        let skin = look.skin * shell(cz, look.skin_thickness, look.edge_focus) * (0.5 + 0.5 * passed);
        let speck = specks[i] * (0.5 + 0.5 * passed);
        let light: [f32; 3] = std::array::from_fn(|c| colour[c] * lit + emission[c] * (skin + speck));
        let light = burn(std::array::from_fn(|c: usize| to_srgb(light[c])));
        // Over what's behind: darkened by the dye, the light added.
        let cover = (held * 0.85).clamp(0.0, 1.0);
        let a = cover.max(light[0]).max(light[1]).max(light[2]).min(1.0) * shown;
        picture.put(i, (light[0] * shown, light[1] * shown, light[2] * shown), a);
    }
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
    for (pixel, &d) in picture.bgra.chunks_exact_mut(4).zip(&field) {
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
    let mut field = distances(&segments, width, height, reach);
    // Inside or out, row by row: where the row's centre line crosses the edges.
    let mut crossings = Vec::new();
    for y in 0..height {
        let centre = y as f32 + 0.5;
        crossings.clear();
        for &(a, b) in &segments {
            if (a.1 <= centre) != (b.1 <= centre) {
                crossings.push(a.0 + (b.0 - a.0) * (centre - a.1) / (b.1 - a.1));
            }
        }
        crossings.sort_by(f32::total_cmp);
        let row = &mut field[(y * width) as usize..((y + 1) * width) as usize];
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
    }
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
    for row in 0..rows {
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
                    out[(y * width + x) as usize] = d.sqrt().min(reach);
                }
            }
        }
    }
    out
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
        goo.fit(97.0 * 2.0, 53.0 * 2.0);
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
        liquid.fit(80.0, 40.0);
        liquid.advance(0.1);
        let field = signed_field(&rect(0.0, 0.0, 80.0, 40.0), 80, 40, 30.0);
        let picture = goo(&field, 80, 40, &liquid.field(), (0.0, 0.0), (4.0, 4.0), GooLook::default());
        let (rim, face) = (picture.alpha(40, 0), picture.alpha(40, 20));
        assert!(rim > 100 && face < 40, "{rim} {face}");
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
}

#[cfg(test)]
mod look {
    use super::*;

    /// Draws the goo over a dark panel into `build/goo-*.ppm`, to look at by eye.
    #[test]
    #[ignore]
    fn draw_goo_frames() {
        let (w, h) = (900u32, 120u32);
        let mut liquid = crate::goo::Goo::new(11);
        liquid.fit(600.0, 80.0);
        let polygon: Vec<Point> = {
            let r = 18.0f32;
            let mut p = Vec::new();
            for (cx, cy, from) in
                [(r, r, 180.0f32), (w as f32 - r, r, 270.0), (w as f32 - r, h as f32 - r, 0.0), (r, h as f32 - r, 90.0)]
            {
                for k in 0..=12 {
                    let a = (from + k as f32 * 7.5).to_radians();
                    p.push((cx + r * a.cos(), cy + r * a.sin()));
                }
            }
            p
        };
        let field = signed_field(&polygon, w, h, 40.0);
        std::fs::create_dir_all("build").unwrap();
        let mut t = 0.0;
        for (name, until, switch) in
            [("rest", 2.0, None), ("kick", 2.3, Some((300.0, 20.0))), ("after", 4.0, None), ("late", 9.0, None)]
        {
            if let Some(at) = switch {
                liquid.switch(true, at, Some([0.2, 0.7, 1.0]));
            }
            while t < until {
                liquid.advance(1.0 / 30.0);
                t += 1.0 / 30.0;
            }
            let cell = (w as f32 / 150.0, h as f32 / 20.0);
            let pic = goo(
                &field,
                w,
                h,
                &liquid.field(),
                (0.0, 0.0),
                cell,
                GooLook { dome: 24.0, flake_size: 3.0, ..Default::default() },
            );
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
