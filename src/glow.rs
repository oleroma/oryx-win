//! The neon glow under the answer panel, worked out as light rather than as shadows.
//!
//! The panel's edge acts as a lit tube. Light from it reaches out in three layers, like light
//! scattering in air: a thin hot rim right at the edge, a halo, and a wide soft bloom. The rim
//! is nearly white, because bright coloured light saturates to white where it's strongest; the
//! halo and the bloom keep the full colour. The light sits a little low, so it spills mostly
//! below and to the sides of the panel and only faintly above it.
//!
//! Colours turn around the OKLCH hue wheel at one lightness and chroma, so the glow keeps the
//! same brightness as it shifts, with no hue flaring brighter than another. Two lights, one
//! leaning left and one right, are a little apart in hue, so the colour flows along the panel;
//! neighbouring hues mix cleanly where they meet. Changes in strength are eased, never stepped.

/// One soft shape of light around the panel: a colour (sRGB, straight alpha) and how far it's
/// moved, blurred and grown, in DIPs, the way a box shadow takes them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layer {
    pub color: [f32; 4],
    pub dx: f32,
    pub dy: f32,
    pub blur: f32,
    pub spread: f32,
}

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
/// How far apart the two lights' hues are, as a share of the wheel.
const HUE_APART: f32 = 0.12;
/// How far each light leans to its side, in DIPs.
const LEAN: f32 = 5.0;

/// The layers of one light, from the outside in: bloom, halo, rim. `(dy, blur, spread, alpha)`.
const BLOOM: (f32, f32, f32, f32) = (5.0, 9.0, -3.0, 0.55);
const HALO: (f32, f32, f32, f32) = (3.0, 4.0, -1.5, 0.6);
const RIM: (f32, f32, f32, f32) = (1.5, 1.5, -0.5, 0.7);
/// How much of the rim's colour is white.
const RIM_WHITE: f32 = 0.6;

/// How far the light reaches from the panel's edge at most, in DIPs, to the sides, below and
/// above. A blur spreads three times its size, so the window's see-through margin must be at
/// least this big or the glow is cut off.
pub const REACH_SIDE: f32 = LEAN + 3.0 * BLOOM.1 + BLOOM.2;
pub const REACH_BELOW: f32 = BLOOM.0 + 3.0 * BLOOM.1 + BLOOM.2;
pub const REACH_ABOVE: f32 = 3.0 * BLOOM.1 + BLOOM.2 - BLOOM.0;

/// The glow at `secs` seconds since it began, at `strength` from 0 (off) to 1. Layers come
/// widest first, so the brighter, tighter ones are drawn over them.
pub fn layers(light: Light, secs: f32, strength: f32) -> Vec<Layer> {
    let strength = strength.clamp(0.0, 1.0);
    if strength <= 0.0 {
        return Vec::new();
    }
    let mut out = match light {
        Light::Waiting => {
            // Breathes between a third and full brightness, easing in and out.
            let breath = 0.5 - 0.5 * (secs / BREATH * std::f32::consts::TAU).cos();
            let white = oklch_to_linear(0.92, 0.02, 0.65);
            tube(white, 0.0, 0.75 * (0.3 + 0.7 * breath) * strength)
        }
        Light::Writing => {
            let hue = secs / HUE_TURN;
            let mut both = tube(in_gamut(0.72, 0.17, hue), -1.0, 0.6 * strength);
            both.extend(tube(in_gamut(0.72, 0.17, hue + HUE_APART), 1.0, 0.6 * strength));
            both
        }
    };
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

fn dim(mut layer: Layer, by: f32) -> Layer {
    layer.color[3] *= by.clamp(0.0, 1.0);
    layer
}

/// The three layers of one light of linear colour `rgb`, leaning `side` (-1 left, 1 right).
fn tube(rgb: [f32; 3], side: f32, alpha: f32) -> Vec<Layer> {
    let rim = [0, 1, 2].map(|i| rgb[i] * (1.0 - RIM_WHITE) + RIM_WHITE);
    [(BLOOM, rgb, 1.0), (HALO, rgb, 0.6), (RIM, rim, 0.3)]
        .into_iter()
        .map(|((dy, blur, spread, a), rgb, lean)| {
            let [r, g, b] = rgb.map(to_srgb);
            Layer { color: [r, g, b, a * alpha], dx: LEAN * side * lean, dy, blur, spread }
        })
        .collect()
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

    #[test]
    fn colours_stay_in_srgb() {
        for i in 0..100 {
            let secs = i as f32 * 0.37;
            for layer in layers(Light::Writing, secs, 1.0).into_iter().chain(layers(Light::Waiting, secs, 1.0)) {
                assert!(layer.color.iter().all(|v| (0.0..=1.0).contains(v)), "{layer:?}");
            }
        }
    }

    #[test]
    fn neon_keeps_its_brightness_as_it_turns() {
        // Relative luminance of the bloom's colour around the wheel stays within a narrow band.
        let lum = |secs: f32| {
            let c = layers(Light::Writing, secs, 1.0)[0].color;
            let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
        };
        let all: Vec<f32> = (0..48).map(|i| lum(i as f32 * HUE_TURN / 48.0)).collect();
        let (lo, hi) = all.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
        assert!(hi - lo < 0.12, "{lo}..{hi}");
    }

    #[test]
    fn neon_loops_without_a_jump() {
        assert_eq!(layers(Light::Writing, 0.0, 1.0).len(), layers(Light::Writing, HUE_TURN, 1.0).len());
        let (a, b) = (layers(Light::Writing, 0.0, 1.0), layers(Light::Writing, HUE_TURN, 1.0));
        for (a, b) in a.iter().zip(&b) {
            for i in 0..4 {
                assert!((a.color[i] - b.color[i]).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn rim_is_whiter_than_the_bloom() {
        let l = layers(Light::Writing, 3.0, 1.0);
        let spread = |c: [f32; 4]| {
            c[..3].iter().cloned().fold(f32::MIN, f32::max) - c[..3].iter().cloned().fold(f32::MAX, f32::min)
        };
        assert!(spread(l.last().unwrap().color) < spread(l[0].color));
    }

    #[test]
    fn fades_ease_and_end_at_nothing() {
        assert_eq!(fading(0.0), 1.0);
        assert_eq!(fading(1.0), 0.0);
        assert!(fading(0.6) > fading(0.8));
        assert!(layers(Light::Writing, 1.0, 0.0).is_empty());
        let half = blend(layers(Light::Waiting, 0.0, 1.0), layers(Light::Writing, 0.0, 1.0), 0.5);
        assert_eq!(half.len(), 9);
    }
}
