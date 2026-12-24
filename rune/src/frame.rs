//! The glow inside the input's frame, as the GPUI Oryx has it: `oryx_win::glow`'s layers of light
//! shining in from the rim (drawn in `host.wgsl` as the GPUI Oryx's `raster::glow` draws them),
//! and what the frame takes from the panel round it.

use oryx_win::glow::{Layer, Light, Style, fading, layers};
use std::time::{Duration, Instant};

/// The glow's layers the shader takes at most.
/// Easing from one light to another shows both at once.
pub const LAYERS: usize = 2 * LIGHT_LAYERS;
/// The most layers one light has.
const LIGHT_LAYERS: usize = 6;

/// The glow inside the frame, as the GPUI Oryx has it: off; rainbow while something is worked
/// on or written; a short fade when done; neon for a pinned item; white for a chosen one; and a
/// quick pulse as an item is chosen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Glow {
    Off,
    Waiting,
    Writing,
    Ending(Instant),
    Chosen,
    /// A pinned item, chosen: its neon burns on, softer than while an answer is written.
    Pinned,
    Pulse(Instant),
}

/// How long the fade after an answer lasts, the pulse on choosing an item, and the ease from one
/// glow into the next.
pub const GLOW_END: Duration = Duration::from_millis(1600);
const PULSE: Duration = Duration::from_millis(650);
const SHIFT: Duration = Duration::from_millis(450);
const WORKING_GLOW: f32 = 0.8;
const CHOSEN_GLOW: f32 = 0.6;
/// How bright a pinned item's own glow in the frame is, while it's chosen.
const PIN_GLOW: f32 = 0.7;

/// What the glow shows now and what it showed before, and since when, with its look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlowState {
    pub now: Glow,
    pub was: Glow,
    pub changed: Instant,
    pub since: Instant,
    pub style: Style,
    pub tint: Option<[f32; 3]>,
    pub on_light: bool,
}

impl GlowState {
    pub fn new() -> GlowState {
        let at = Instant::now();
        GlowState {
            now: Glow::Off,
            was: Glow::Off,
            changed: at,
            since: at,
            style: Style::default(),
            tint: None,
            on_light: false,
        }
    }

    /// Changes what it shows, easing over from what it showed.
    pub fn set(&mut self, glow: Glow) {
        let same = std::mem::discriminant(&glow) == std::mem::discriminant(&self.now);
        if !same {
            self.was = self.now;
            self.changed = Instant::now();
        }
        self.now = glow;
    }

    /// Whether it's lit at all, so frames must be drawn.
    #[cfg(test)]
    pub fn lit(&self) -> bool {
        self.now != Glow::Off || self.changed.elapsed() < SHIFT
    }

    /// Its layers at `at`.
    pub fn layers(&self, at: Instant) -> Vec<Layer> {
        let secs = |from: Instant| at.saturating_duration_since(from).as_secs_f32();
        let s = secs(self.since);
        let mix = secs(self.changed) / SHIFT.as_secs_f32();
        let of = |glow| glow_layers(glow, s, secs, self.style, self.tint);
        let layers = if mix >= 1.0 || matches!(self.now, Glow::Pulse(_)) {
            of(self.now)
        } else {
            oryx_win::glow::blend(of(self.was), of(self.now), mix)
        };
        if self.on_light { oryx_win::glow::on_light(&layers) } else { layers }
    }
}

impl Default for GlowState {
    fn default() -> Self {
        GlowState::new()
    }
}

fn glow_layers(
    glow: Glow,
    secs: f32,
    since: impl Fn(Instant) -> f32,
    style: Style,
    tint: Option<[f32; 3]>,
) -> Vec<Layer> {
    let light = |light, strength| layers(light, secs, strength, style);
    match glow {
        Glow::Off => Vec::new(),
        Glow::Waiting => light(Light::Writing, WORKING_GLOW),
        Glow::Writing => light(Light::Writing, 1.0),
        Glow::Chosen => light(Light::Waiting(None), CHOSEN_GLOW),
        Glow::Pinned => light(Light::Writing, PIN_GLOW),
        Glow::Ending(at) => light(Light::Writing, fading(since(at) / GLOW_END.as_secs_f32())),
        Glow::Pulse(at) => {
            let t = (since(at) / PULSE.as_secs_f32()).clamp(0.0, 1.0);
            let strength = if t < 0.15 { t / 0.15 } else { 1.0 - (t - 0.15) / 0.85 };
            light(Light::Waiting(tint), strength * strength.max(0.0))
        }
    }
}

/// What the frame takes from the panel round it, in points from the picture's top left: its
/// border's colour (straight alpha), the deck's shade into it (from where, how deep, how strong),
/// the tab's shadow on the pills beside it (above where, how strong, how deep), and the panel's
/// box and corners, which that shadow stays inside.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rim {
    pub line: [f32; 4],
    pub shade: (f32, f32, f32),
    pub outer: (f32, f32, f32),
    pub panel: [f32; 4],
    pub panel_radius: f32,
}

/// A line one point wide in whole device pixels, at least one: 1.5 rounds down, as GPUI rounds
/// borders.
pub fn hairline(scale: f32) -> f32 {
    let pixels = if (scale.fract() - 0.5).abs() < 1e-4 { scale.floor() } else { scale.round() };
    pixels.max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The layers past the last that fits were left out, so the glow jumped as it eased.
    #[test]
    fn both_lights_fit_while_one_eases_into_the_other() {
        let mut g = GlowState::new();
        g.style = Style { brightness: 1.0, shimmer: 1.0, burn: 1.0, ..Style::default() };
        g.set(Glow::Writing);
        g.set(Glow::Chosen);
        let layers = g.layers(g.changed + SHIFT / 2).len();
        assert!(layers <= LAYERS, "{layers} layers");
        assert!(layers > LIGHT_LAYERS, "it shows both");
    }

    #[test]
    fn the_glow_is_off_until_lit() {
        let mut g = GlowState::new();
        assert!(g.layers(Instant::now()).is_empty());
        g.set(Glow::Writing);
        assert!(g.lit());
        let later = Instant::now() + Duration::from_secs(1);
        assert!(!g.layers(later).is_empty());
    }
}
