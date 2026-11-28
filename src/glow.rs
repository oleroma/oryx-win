//! The neon glow inside a panel, worked out as light rather than as shadows.
//!
//! The panel's rim acts as a lit tube, and its light shines inward onto what the panel shows,
//! evenly all around, clipped by the panel's own shape. Inside, light scatters as it goes, so
//! it fades the way light does in a lightly frosted medium: a diffusion profile, made of a few
//! soft layers of light reaching from the rim to `depth`, each a little wider and fainter than
//! the one before, summing to a smooth falloff with no visible rings.
//!
//! Right at the rim the tube burns hot: a crisp line where the light is strongest, so bright
//! that its colour saturates to white, as bright coloured light does. Edge burn sets how hot
//! that line is. Shimmer lets the light live a little: the tube flickers faintly, like gas in a
//! neon tube, and the scattered light drifts slowly around the rim.
//!
//! Colours turn around the OKLCH hue wheel at one lightness and chroma, so the glow keeps the
//! same brightness as it shifts. Every motion is a whole number of waves per loop, so loops
//! meet with no jump, and changes in strength are eased, never stepped.

use std::f32::consts::TAU;

/// One soft layer of light inside the panel, as an inset shadow: how far its light is pushed
/// off centre (`offset`, x and y), how far inward from the rim it starts to fade (`spread`),
/// how soft it is (`blur`, the Gaussian's standard deviation, as GPUI takes it), all in DIPs,
/// and its colour (sRGB, straight alpha).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layer {
    pub offset: [f32; 2],
    pub spread: f32,
    pub blur: f32,
    pub color: [f32; 4],
}

/// How the glow looks, as set in Settings → Look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// How bright the light is, 0 (off) to 1.
    pub brightness: f32,
    /// How far into the panel the light reaches, in DIPs.
    pub depth: f32,
    /// How much the light flickers and drifts, 0 (steady) to 1.
    pub shimmer: f32,
    /// How hot and white the line right at the rim burns, 0 (none) to 1.
    pub burn: f32,
}

impl Default for Style {
    /// A slight neon light all around the rim, crisp and smooth.
    fn default() -> Self {
        Style { brightness: 0.6, depth: 14.0, shimmer: 0.25, burn: 0.5 }
    }
}

impl Style {
    pub const DEPTH_MIN: f32 = 4.0;
    pub const DEPTH_MAX: f32 = 60.0;

    /// The same style with every value in its range.
    pub fn clamped(self) -> Style {
        Style {
            brightness: self.brightness.clamp(0.0, 1.0),
            depth: self.depth.clamp(Self::DEPTH_MIN, Self::DEPTH_MAX),
            shimmer: self.shimmer.clamp(0.0, 1.0),
            burn: self.burn.clamp(0.0, 1.0),
        }
    }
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
/// How long the neon takes to go once around the colours, in seconds. The shimmer loops in the
/// same time.
pub const HUE_TURN: f32 = 12.0;

/// The scattered light's layers, widest first: `(width, weight, white)`, with the width as a
/// part of the depth. Together they make the diffusion profile: most light near the rim, with a
/// long soft tail reaching to the depth.
const SCATTER: [(f32, f32, f32); 4] = [(0.5, 0.22, 0.0), (0.27, 0.34, 0.0), (0.12, 0.5, 0.1), (0.05, 0.6, 0.25)];
/// The tube itself, a crisp line of its own colour along the rim: its softness and how far in
/// it starts to fade, in DIPs.
const TUBE_BLUR: f32 = 1.0;
const TUBE_SPREAD: f32 = 1.0;
/// The burning core of the tube, right at the rim.
const BURN_BLUR: f32 = 0.5;
const BURN_SPREAD: f32 = 0.5;

/// The glow at `secs` seconds since it began, at `strength` from 0 (off) to 1, in `style`.
/// Layers come widest first, so the brighter, tighter ones are drawn over them.
pub fn layers(light: Light, secs: f32, strength: f32, style: Style) -> Vec<Layer> {
    let style = style.clamped();
    let strength = strength.clamp(0.0, 1.0) * style.brightness;
    if strength <= 0.0 {
        return Vec::new();
    }
    let (tube_color, tube_alpha) = match light {
        Light::Waiting => {
            // Breathes between a third and full brightness.
            let breath = 0.5 - 0.5 * (secs / BREATH * TAU).cos();
            (oklch_to_linear(0.92, 0.02, 0.65), 0.75 * (0.3 + 0.7 * breath))
        }
        Light::Writing => (in_gamut(0.72, 0.17, secs / HUE_TURN), 1.0),
    };
    let loop_at = secs / HUE_TURN;
    // The tube's faint flicker: a few whole waves per loop, never quite repeating within it.
    let flicker =
        1.0 + style.shimmer * 0.22 * (0.55 * (loop_at * 7.0 * TAU).sin() + 0.45 * (loop_at * 17.0 * TAU + 1.3).sin());
    // The scattered light drifts around the rim, twice per loop, brightening one side a little.
    let drift = style.shimmer * 0.12 * style.depth;
    let turn = loop_at * 2.0 * TAU;
    let white = |rgb: [f32; 3], w: f32| [0, 1, 2].map(|i| rgb[i] * (1.0 - w) + w);
    let mut out: Vec<Layer> = SCATTER
        .iter()
        .map(|&(width, weight, w)| {
            // Wider light drifts further.
            let push = drift * width * 2.0;
            Layer {
                offset: [push * turn.cos(), push * turn.sin()],
                spread: 0.0,
                blur: width * style.depth,
                color: srgba(
                    white(tube_color, w * style.burn),
                    weight * tube_alpha * strength * (1.0 + (flicker - 1.0) * 0.5),
                ),
            }
        })
        .collect();
    out.push(Layer {
        offset: [0.0, 0.0],
        spread: TUBE_SPREAD,
        blur: TUBE_BLUR,
        color: srgba(white(tube_color, 0.1 * style.burn), 0.75 * tube_alpha * strength * flicker),
    });
    if style.burn > 0.0 {
        out.push(Layer {
            offset: [0.0, 0.0],
            spread: BURN_SPREAD,
            blur: BURN_BLUR,
            color: srgba(
                white(tube_color, 0.45 + 0.55 * style.burn),
                style.burn * 0.9 * tube_alpha * strength * flicker,
            ),
        });
    }
    // Widest first, so the brighter, tighter ones are drawn over them.
    out.sort_by(|a, b| b.blur.total_cmp(&a.blur));
    out
}

/// A layer as a CSS `box-shadow` value, for the glow drawn over a web page. CSS takes a blur
/// as twice the Gaussian's standard deviation.
pub fn css(layers: &[Layer]) -> String {
    // CSS draws the first shadow on top, so the tightest, brightest layers go first.
    let mut out: Vec<String> = layers
        .iter()
        .rev()
        .map(|l| {
            let [r, g, b, a] = l.color;
            format!(
                "inset {:.2}px {:.2}px {:.2}px {:.2}px rgba({:.0},{:.0},{:.0},{:.3})",
                l.offset[0],
                l.offset[1],
                l.blur * 2.0,
                l.spread,
                r * 255.0,
                g * 255.0,
                b * 255.0,
                a
            )
        })
        .collect();
    if out.is_empty() {
        out.push("none".into());
    }
    out.join(", ")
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
        layers(light, secs, 1.0, Style::default())
    }

    #[test]
    fn colours_stay_in_srgb() {
        let hot = Style { brightness: 1.0, shimmer: 1.0, burn: 1.0, ..Style::default() };
        for i in 0..100 {
            let secs = i as f32 * 0.37;
            let all = glow(Light::Writing, secs).into_iter().chain(glow(Light::Waiting, secs)).chain(layers(
                Light::Writing,
                secs,
                1.0,
                hot,
            ));
            for layer in all {
                assert!(layer.color.iter().all(|v| (0.0..=1.0).contains(v)), "{layer:?}");
            }
        }
    }

    #[test]
    fn light_reaches_as_deep_as_set() {
        let deep = Style { depth: 40.0, ..Style::default() };
        let widest = |style| layers(Light::Writing, 0.0, 1.0, style)[0].blur;
        assert!(widest(deep) > widest(Style::default()) * 2.0);
        assert!(widest(Style::default()) <= Style::default().depth);
    }

    #[test]
    fn tightest_layers_come_last_and_burn_white() {
        let all = glow(Light::Writing, 3.0);
        assert!(all.windows(2).all(|w| w[0].blur >= w[1].blur));
        let rim = all.last().unwrap().color;
        let min = rim[..3].iter().cloned().fold(1.0, f32::min);
        assert!(min > 0.5, "{rim:?}");
        let cold = layers(Light::Writing, 3.0, 1.0, Style { burn: 0.0, ..Style::default() });
        assert_eq!(cold.len(), all.len() - 1);
    }

    #[test]
    fn steady_without_shimmer() {
        let steady = Style { shimmer: 0.0, ..Style::default() };
        for layer in layers(Light::Waiting, 0.0, 1.0, steady) {
            assert_eq!(layer.offset, [0.0, 0.0]);
        }
        let a = layers(Light::Writing, 1.0, 1.0, steady);
        let b = layers(Light::Writing, 1.3, 1.0, steady);
        assert_eq!(a.last().unwrap().color[3], b.last().unwrap().color[3]);
    }

    #[test]
    fn off_when_dark() {
        assert!(layers(Light::Writing, 1.0, 1.0, Style { brightness: 0.0, ..Style::default() }).is_empty());
        assert_eq!(css(&[]), "none");
    }

    #[test]
    fn css_lists_every_layer_inset_brightest_first() {
        let all = glow(Light::Writing, 2.0);
        let css = css(&all);
        assert_eq!(css.matches("inset ").count(), all.len());
        // The burn line's blur, doubled for CSS, comes first.
        assert!(css.starts_with(&format!("inset 0.00px 0.00px {:.2}px", BURN_BLUR * 2.0)), "{css}");
    }

    #[test]
    fn neon_keeps_its_brightness_as_it_turns() {
        // Relative luminance of the widest layer's colour stays within a narrow band.
        let lum = |secs: f32| {
            let c = glow(Light::Writing, secs)[0].color;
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
            for i in 0..2 {
                assert!((a.offset[i] - b.offset[i]).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn fades_ease_and_end_at_nothing() {
        assert_eq!(fading(0.0), 1.0);
        assert_eq!(fading(1.0), 0.0);
        assert!(fading(0.6) > fading(0.8));
        assert!(layers(Light::Writing, 1.0, 0.0, Style::default()).is_empty());
        let (a, b) = (glow(Light::Waiting, 0.0), glow(Light::Writing, 0.0));
        let n = a.len() + b.len();
        assert_eq!(blend(a, b, 0.5).len(), n);
    }
}
