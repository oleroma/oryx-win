//! The neon glow around the answer panel, worked out as light rather than as shadows.
//!
//! The panel's edge acts as a lit tube. Its light reaches out in five layers from a few pixels
//! to a wide bloom, summing to a smooth falloff with no visible rings, like light scattering in
//! air. The tightest layers are nearly white, because bright coloured light saturates to white
//! where it's strongest; the wider ones keep the full colour, so the colour deepens smoothly
//! outwards. Every layer has the panel's own shape and corners. The wider layers sit a little
//! low, so the light spills mostly below the panel and only faintly above it.
//!
//! Over the tube, a few hot spots drift along the bottom edge, each brightening and dimming on
//! its own beat and a little off in hue, so the light shimmers and its colour flows along the
//! panel instead of lighting it evenly.
//!
//! Colours turn around the OKLCH hue wheel at one lightness and chroma, so the glow keeps the
//! same brightness as it shifts. Every motion is a whole number of waves per loop, so loops
//! meet with no jump, and changes in strength are eased, never stepped.

use std::f32::consts::TAU;

/// One soft shape of light behind the panel: where it is, relative to the panel's top-left
/// corner, how round its corners are and how much it's blurred, in DIPs, and its colour (sRGB,
/// straight alpha).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layer {
    pub place: Place,
    pub radius: f32,
    pub blur: f32,
    pub color: [f32; 4],
}

/// Where a layer of light is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// The panel's own shape, moved down by `drop`.
    Around { drop: f32 },
    /// A strip along the panel's bottom edge, `left` from its left side.
    Bottom { left: f32, width: f32, height: f32, lift: f32 },
}

/// A hot spot: where along the bottom edge (0 → 1), its linear colour and its strength.
type Spot = (f32, [f32; 3], f32);

/// What the glow shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Light {
    /// A soft white light breathing while the answer is on its way.
    Waiting,
    /// Neon colours flowing while the model writes.
    Writing,
}

/// How long one breath of the waiting light takes, in seconds.
pub const BREATH: f32 = 2.4;
/// How long the neon takes to go once around the colours, in seconds.
pub const HUE_TURN: f32 = 12.0;

/// The tube's layers, widest first: `(blur, drop, alpha, white)`.
const TUBE: [(f32, f32, f32, f32); 5] =
    [(8.0, 4.0, 0.22, 0.0), (5.0, 3.0, 0.26, 0.0), (3.0, 1.5, 0.3, 0.1), (1.6, 0.5, 0.4, 0.3), (0.7, 0.0, 0.5, 0.6)];
/// The hot spots: how many, their size and blur, and how strong at most.
const SPOTS: usize = 3;
const SPOT_WIDTH: f32 = 0.3;
const SPOT_HEIGHT: f32 = 12.0;
const SPOT_LIFT: f32 = 2.0;
const SPOT_BLUR: f32 = 8.0;
const SPOT_ALPHA: f32 = 0.75;
/// How far apart in hue the spots at either end of the panel are, as a share of the wheel.
const SPOT_HUES: f32 = 0.2;

/// How far the light reaches from the panel's edge at most, in DIPs, to the sides, below and
/// above. A blur spreads three times its size, so the window's see-through margin must be at
/// least this big or the glow is cut off.
pub const REACH_SIDE: f32 = 3.0 * TUBE[0].0;
pub const REACH_BELOW: f32 = TUBE[0].1 + 3.0 * TUBE[0].0;
pub const REACH_ABOVE: f32 = 3.0 * TUBE[0].0 - TUBE[0].1;
const _: () = assert!(3.0 * SPOT_BLUR - SPOT_LIFT <= REACH_BELOW);

/// The glow at `secs` seconds since it began, at `strength` from 0 (off) to 1, around a panel
/// `width` wide with corners of `radius`. Layers come widest first, so the brighter, tighter
/// ones are drawn over them.
pub fn layers(light: Light, secs: f32, strength: f32, width: f32, radius: f32) -> Vec<Layer> {
    let strength = strength.clamp(0.0, 1.0);
    if strength <= 0.0 {
        return Vec::new();
    }
    let (tube_color, tube_alpha, spots): ([f32; 3], f32, Vec<Spot>) = match light {
        Light::Waiting => {
            // Breathes between a third and full brightness, while one soft spot sweeps along.
            let breath = 0.5 - 0.5 * (secs / BREATH * TAU).cos();
            let white = oklch_to_linear(0.92, 0.02, 0.65);
            let sweep = 0.5 - 0.5 * (secs / (2.0 * BREATH) * TAU).cos();
            (white, 0.7 * (0.3 + 0.7 * breath), vec![(sweep, white, 0.5 * (0.4 + 0.6 * breath))])
        }
        Light::Writing => {
            let hue = secs / HUE_TURN;
            let spots = (0..SPOTS)
                .map(|i| {
                    let i = i as f32;
                    let phase = secs / HUE_TURN;
                    let at = 0.5 + 0.5 * ((phase * (i + 1.0) + i / 3.0) * TAU).sin();
                    let beat = 0.5 + 0.5 * ((phase * (2.0 * i + 3.0) + i * 0.37) * TAU).sin();
                    let color = in_gamut(0.72, 0.17, hue + SPOT_HUES * (at - 0.5));
                    (at, color, 0.35 + 0.65 * beat)
                })
                .collect();
            (in_gamut(0.72, 0.17, hue), 1.0, spots)
        }
    };
    let white = |rgb: [f32; 3], w: f32| [0, 1, 2].map(|i| rgb[i] * (1.0 - w) + w);
    let mut out: Vec<Layer> = TUBE
        .iter()
        .map(|&(blur, drop, alpha, w)| Layer {
            place: Place::Around { drop },
            radius,
            blur,
            color: srgba(white(tube_color, w), alpha * tube_alpha * strength),
        })
        .collect();
    let spot_width = width * SPOT_WIDTH;
    out.extend(spots.into_iter().map(|(at, color, alpha)| Layer {
        place: Place::Bottom {
            left: at * (width - spot_width),
            width: spot_width,
            height: SPOT_HEIGHT,
            lift: SPOT_LIFT,
        },
        radius: SPOT_HEIGHT / 2.0,
        blur: SPOT_BLUR,
        color: srgba(color, SPOT_ALPHA * alpha * strength),
    }));
    out.sort_by(|a, b| b.blur.total_cmp(&a.blur));
    out
}

/// Two glows drawn together while one gives way to the other over `mix` 0 → 1.
pub fn blend(from: Vec<Layer>, to: Vec<Layer>, mix: f32) -> Vec<Layer> {
    let mix = ease(mix);
    let mut out: Vec<Layer> = from.into_iter().map(|l| dim(l, 1.0 - mix)).collect();
    out.extend(to.into_iter().map(|l| dim(l, mix)));
    out.retain(|l| l.color[3] > 0.0);
    out.sort_by(|a, b| b.blur.total_cmp(&a.blur));
    out
}

/// How strong a finished answer's glow still is, `gone` 0 → 1 through its fade: it holds a
/// moment, then eases out.
pub fn fading(gone: f32) -> f32 {
    const HOLD: f32 = 0.25;
    let gone = gone.clamp(0.0, 1.0);
    if gone < HOLD { 1.0 } else { 1.0 - ease((gone - HOLD) / (1.0 - HOLD)) }
}

/// Smooth start and stop: 0 → 1 with no jump in speed at either end.
pub fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Faint black-and-white noise, `size` pixels square, as BGRA: laid over the glow, it breaks the
/// steps of its 8-bit gradients into grain too fine to see, so they show no bands.
pub fn dither(size: u32) -> Vec<u8> {
    // A fixed xorshift, so the grain is the same every time.
    let mut state: u32 = 0x9e37_79b9;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for _ in 0..size * size {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let v = if state & 1 == 0 { 0 } else { 255 };
        out.extend_from_slice(&[v, v, v, 3]);
    }
    out
}

fn dim(mut layer: Layer, by: f32) -> Layer {
    layer.color[3] *= by.clamp(0.0, 1.0);
    layer
}

fn srgba(rgb: [f32; 3], alpha: f32) -> [f32; 4] {
    let [r, g, b] = rgb.map(to_srgb);
    [r, g, b, alpha.clamp(0.0, 1.0)]
}

/// The colour at OKLCH lightness `l`, hue `h` (turns), with as much of chroma `c` as sRGB can
/// show, so no channel clips and shifts the hue.
fn in_gamut(l: f32, c: f32, h: f32) -> [f32; 3] {
    let mut c = c;
    loop {
        let rgb = oklch_to_linear(l, c, h);
        if c <= 0.0 || rgb.iter().all(|v| (0.0..=1.0).contains(v)) {
            return rgb.map(|v| v.clamp(0.0, 1.0));
        }
        c -= 0.005;
    }
}

/// OKLCH (hue in turns) to linear sRGB, per Björn Ottosson's OKLab.
fn oklch_to_linear(l: f32, c: f32, h: f32) -> [f32; 3] {
    let (sin, cos) = (h.rem_euclid(1.0) * std::f32::consts::TAU).sin_cos();
    let (a, b) = (c * cos, c * sin);
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_,
        -1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_38 * s_,
        -0.004_196_086 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_,
    ]
}

fn to_srgb(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glow(light: Light, secs: f32) -> Vec<Layer> {
        layers(light, secs, 1.0, 680.0, 12.0)
    }

    #[test]
    fn colours_stay_in_srgb_and_spots_on_the_panel() {
        for i in 0..100 {
            let secs = i as f32 * 0.37;
            for layer in glow(Light::Writing, secs).into_iter().chain(glow(Light::Waiting, secs)) {
                assert!(layer.color.iter().all(|v| (0.0..=1.0).contains(v)), "{layer:?}");
                if let Place::Bottom { left, width, .. } = layer.place {
                    assert!(left >= 0.0 && left + width <= 680.0 + 1e-3, "{layer:?}");
                }
            }
        }
    }

    #[test]
    fn tube_keeps_the_panels_corners() {
        for layer in glow(Light::Writing, 1.0) {
            if let Place::Around { .. } = layer.place {
                assert_eq!(layer.radius, 12.0);
            }
        }
    }

    #[test]
    fn neon_keeps_its_brightness_as_it_turns() {
        // Relative luminance of the widest tube layer's colour stays within a narrow band.
        let lum = |secs: f32| {
            let c =
                glow(Light::Writing, secs).into_iter().find(|l| matches!(l.place, Place::Around { .. })).unwrap().color;
            let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
        };
        let all: Vec<f32> = (0..48).map(|i| lum(i as f32 * HUE_TURN / 48.0)).collect();
        let (lo, hi) = all.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
        assert!(hi - lo < 0.12, "{lo}..{hi}");
    }

    #[test]
    fn neon_loops_without_a_jump() {
        let (a, b) = (glow(Light::Writing, 0.0), glow(Light::Writing, HUE_TURN));
        assert_eq!(a.len(), b.len());
        for (a, b) in a.iter().zip(&b) {
            for i in 0..4 {
                assert!((a.color[i] - b.color[i]).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn spots_shimmer() {
        let spots = |secs| {
            glow(Light::Writing, secs)
                .into_iter()
                .filter(|l| matches!(l.place, Place::Bottom { .. }))
                .collect::<Vec<_>>()
        };
        assert_eq!(spots(0.0).len(), SPOTS);
        assert_ne!(spots(0.0), spots(1.5));
    }

    #[test]
    fn fades_ease_and_end_at_nothing() {
        assert_eq!(fading(0.0), 1.0);
        assert_eq!(fading(1.0), 0.0);
        assert!(fading(0.6) > fading(0.8));
        assert!(layers(Light::Writing, 1.0, 0.0, 680.0, 12.0).is_empty());
        let (a, b) = (glow(Light::Waiting, 0.0), glow(Light::Writing, 0.0));
        let n = a.len() + b.len();
        assert_eq!(blend(a, b, 0.5).len(), n);
        assert_eq!(dither(4).len(), 64);
    }
}
