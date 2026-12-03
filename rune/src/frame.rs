//! The input's frame as the goo fills it: a rounded box set in from the panel's sides (the well
//! the text sits in) with the chosen deck pill's tab rising out of its top, joined to it by curves
//! that bend the other way, as the GPUI Oryx's `shape::inset_tab_frame` outlines it. Here it's
//! analytic: the shader works out how far each pixel is from it (`host.wgsl`'s `field`), so its
//! edge is exact at any size and the tab can move every frame for nothing.
//!
//! And the glow inside it: `oryx_win::glow`'s layers of light shining in from the rim, as the GPUI
//! Oryx draws them as inset shadows, worked out per pixel from the same distance.

use oryx_win::glow::{Layer, Light, Style, fading, layers};
use std::time::{Duration, Instant};

/// The frame, in points from the picture's top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// The well: left, top, right, bottom.
    pub well: [f32; 4],
    /// Its corners' radius.
    pub radius: f32,
    /// The tab: its left, right and top, and its top corners' radius; the curves into the well
    /// are `fillet` round. None without one.
    pub tab: Option<(f32, f32, f32)>,
    pub round: f32,
    pub fillet: f32,
}

/// What the shader takes for the frame: four vec4s, in device pixels.
pub const FLOATS: usize = 4 * 4;

/// The glow's layers the shader takes at most.
pub const LAYERS: usize = 6;

impl Frame {
    /// The well's middle and half its width and height.
    pub fn middle(&self) -> (f32, f32, f32, f32) {
        let [l, t, r, b] = self.well;
        ((l + r) / 2.0, (t + b) / 2.0, (r - l) / 2.0, (b - t) / 2.0)
    }

    /// The corners as drawn: no rounder than half the well's shorter side.
    pub fn corner(&self) -> f32 {
        let (_, _, hx, hy) = self.middle();
        self.radius.min(hx).min(hy).max(0.0)
    }

    /// The tab as drawn, as `inset_tab_frame` fits it: inside the well's width, its top corners
    /// no rounder than it is, and flush with a side where there's no room for the well's corner
    /// and the curve into the tab. (left, right, top, round, fillet, flush left, flush right).
    pub fn tab(&self) -> Option<(f32, f32, f32, f32, f32, bool, bool)> {
        let [left, top, right, _] = self.well;
        let (tl, tr, tt) = self.tab?;
        if tr - tl <= 1.0 || top - tt <= 1.0 {
            return None;
        }
        let (tl, tr) = (tl.max(left), tr.min(right));
        if tr - tl <= 1.0 {
            return None;
        }
        let round = self.round.min((tr - tl) / 2.0).min(top - tt).max(0.0);
        let r = self.corner();
        let f = self.fillet.min((top - tt - round).max(0.0)).max(0.0);
        let flush_left = tl - left < r + f;
        let flush_right = right - tr < r + f;
        let (tl, tr) = (if flush_left { left } else { tl }, if flush_right { right } else { tr });
        Some((tl, tr, tt, round, f, flush_left, flush_right))
    }

    /// The shader's numbers, `scale` device pixels a point, the picture's top left at `origin`.
    pub fn uniforms(&self, origin: (f32, f32), scale: f32) -> [f32; FLOATS] {
        let p = |x: f32, o: f32| (x - o) * scale;
        let [l, t, r, b] = self.well;
        let mut out = [0.0; FLOATS];
        out[..4].copy_from_slice(&[p(l, origin.0), p(t, origin.1), p(r, origin.0), p(b, origin.1)]);
        out[4] = self.corner() * scale;
        if let Some((tl, tr, tt, round, f, fl, fr)) = self.tab() {
            out[8..12].copy_from_slice(&[p(tl, origin.0), p(tr, origin.0), p(tt, origin.1), 1.0]);
            out[12..16].copy_from_slice(&[
                round * scale,
                f * scale,
                if fl { 1.0 } else { 0.0 },
                if fr { 1.0 } else { 0.0 },
            ]);
        }
        out
    }

    /// How far `p` is from the frame's edge (negative inside), the shader's `field` on the
    /// processor, for the tests.
    #[cfg(test)]
    pub fn distance(&self, p: (f32, f32)) -> f32 {
        let (cx, cy, hx, hy) = self.middle();
        let r = self.corner();
        let rounded = |p: (f32, f32), c: (f32, f32), h: (f32, f32), r: f32| {
            let q = ((p.0 - c.0).abs() - (h.0 - r), (p.1 - c.1).abs() - (h.1 - r));
            (q.0.max(0.0).hypot(q.1.max(0.0))) + q.0.max(q.1).min(0.0) - r
        };
        let mut d = rounded(p, (cx, cy), (hx, hy), r);
        if let Some((tl, tr, tt, round, f, fl, fr)) = self.tab() {
            let [_, top, _, _] = self.well;
            let bottom = top + r + 0.5;
            // The tab's box, its top corners round; its bottom inside the well.
            let tab = {
                let c = ((tl + tr) / 2.0, (tt + bottom) / 2.0);
                let h = ((tr - tl) / 2.0, (bottom - tt) / 2.0);
                let r = if p.1 < c.1 { round } else { 0.0 };
                rounded(p, c, h, r)
            };
            d = d.min(tab);
            let fill = |x0: f32, x1: f32, centre: (f32, f32)| {
                let c = ((x0 + x1) / 2.0, top - f / 2.0);
                let square = rounded(p, c, ((x1 - x0) / 2.0, f / 2.0), 0.0);
                square.max(f - (p.0 - centre.0).hypot(p.1 - centre.1))
            };
            if !fl && f > 0.0 {
                d = d.min(fill(tl - f, tl, (tl - f, top - f)));
            }
            if !fr && f > 0.0 {
                d = d.min(fill(tr, tr + f, (tr + f, top - f)));
            }
        }
        d
    }
}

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
    Pulse(Instant),
}

/// How long the fade after an answer lasts, the pulse on choosing an item, and the ease from one
/// glow into the next.
pub const GLOW_END: Duration = Duration::from_millis(1600);
const PULSE: Duration = Duration::from_millis(650);
const SHIFT: Duration = Duration::from_millis(450);
const WORKING_GLOW: f32 = 0.8;
const CHOSEN_GLOW: f32 = 0.6;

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
        Glow::Ending(at) => light(Light::Writing, fading(since(at) / GLOW_END.as_secs_f32())),
        Glow::Pulse(at) => {
            let t = (since(at) / PULSE.as_secs_f32()).clamp(0.0, 1.0);
            let strength = if t < 0.15 { t / 0.15 } else { 1.0 - (t - 0.15) / 0.85 };
            light(Light::Waiting(tint), strength * strength.max(0.0))
        }
    }
}

/// The layers as the shader takes them: per layer its colour (straight alpha), then how far in it
/// is full and how far past that it fades out, in device pixels; at most `LAYERS`, the rest clear.
/// The last four floats: how many, how much the light flickers with the liquid (0 to 1), and how
/// far its depth is rounded where edges meet (px), as the GPUI Oryx's frame light. Its layers'
/// offsets are left out there too.
pub fn glow_uniforms(layers: &[Layer], scale: f32, flicker: f32) -> [f32; LAYERS * 8 + 4] {
    let mut out = [0.0; LAYERS * 8 + 4];
    let n = layers.len().min(LAYERS);
    for (i, l) in layers.iter().take(n).enumerate() {
        out[i * 8..i * 8 + 4].copy_from_slice(&l.color);
        out[i * 8 + 4..i * 8 + 6].copy_from_slice(&[l.spread * scale, l.blur * scale]);
    }
    out[LAYERS * 8] = n as f32;
    out[LAYERS * 8 + 1] = flicker.clamp(0.0, 1.0);
    out[LAYERS * 8 + 2] = (GLOW_ROUNDING * scale).round();
    out
}

/// How far the glow's depth is rounded where edges meet, in points (the GPUI Oryx's).
const GLOW_ROUNDING: f32 = 6.0;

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

/// The floats `Rim::uniforms` makes.
pub const RIM_FLOATS: usize = 5 * 4;

impl Rim {
    /// The shader's numbers, `scale` device pixels a point, the picture's top left at `origin`.
    pub fn uniforms(&self, origin: (f32, f32), scale: f32) -> [f32; RIM_FLOATS] {
        let y = |v: f32| (v - origin.1) * scale;
        let x = |v: f32| (v - origin.0) * scale;
        let hair = hairline(scale);
        let [l, t, r, b] = self.panel;
        let mut out = [0.0; RIM_FLOATS];
        out[..4].copy_from_slice(&self.line);
        out[4..8].copy_from_slice(&[y(self.shade.0), self.shade.1 * scale, self.shade.2, hair]);
        out[8..12].copy_from_slice(&[y(self.outer.0), self.outer.1, self.outer.2 * scale, 1.0]);
        out[12..16].copy_from_slice(&[x(l), y(t), x(r), y(b)]);
        out[16] = self.panel_radius * scale;
        out
    }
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

    fn frame(tab: Option<(f32, f32, f32)>) -> Frame {
        Frame { well: [10.0, 60.0, 690.0, 110.0], radius: 12.0, tab, round: 18.0, fillet: 22.0 }
    }

    #[test]
    fn the_well_alone_is_a_rounded_box() {
        let f = frame(None);
        assert!(f.distance((350.0, 85.0)) < -20.0, "deep inside");
        assert!((f.distance((10.0, 85.0))).abs() < 1e-3, "on its left side");
        assert!((f.distance((350.0, 60.0))).abs() < 1e-3, "on its top");
        assert!(f.distance((350.0, 40.0)) > 19.0, "above it");
    }

    #[test]
    fn the_tab_rises_to_its_pill_and_curves_into_the_well() {
        let f = frame(Some((200.0, 300.0, 20.0)));
        assert!(f.distance((250.0, 30.0)) < 0.0, "inside the tab");
        assert!((f.distance((250.0, 20.0))).abs() < 1e-3, "its top edge");
        assert!(f.distance((150.0, 30.0)) > 0.0, "beside it, above the well");
        // In the curve's corner, just beside the tab where it meets the well, it's filled.
        assert!(f.distance((198.0, 58.0)) < 0.0, "the curve into the well is filled");
        // But further out along the curve's middle, it isn't.
        assert!(f.distance((185.0, 45.0)) > 0.0, "outside the curve");
    }

    #[test]
    fn a_tab_near_the_side_runs_flush_with_it() {
        let f = frame(Some((15.0, 120.0, 20.0)));
        let (tl, _, _, _, _, fl, fr) = f.tab().unwrap();
        assert!(fl && !fr);
        assert_eq!(tl, 10.0);
        assert!(f.distance((10.5, 50.0)) < 0.0, "the side goes straight up into the tab");
    }

    #[test]
    fn the_uniforms_are_in_device_pixels_from_the_origin() {
        let u = frame(Some((200.0, 300.0, 20.0))).uniforms((10.0, 0.0), 2.0);
        assert_eq!(&u[..4], &[0.0, 120.0, 1360.0, 220.0]);
        assert_eq!(u[11], 1.0, "the tab is on");
    }

    #[test]
    fn the_glow_is_off_until_lit() {
        let mut g = GlowState::new();
        assert!(g.layers(Instant::now()).is_empty());
        g.set(Glow::Writing);
        assert!(g.lit());
        let later = Instant::now() + Duration::from_secs(1);
        assert!(!g.layers(later).is_empty());
        let u = glow_uniforms(&g.layers(later), 2.0, 0.4);
        assert!(u[LAYERS * 8] >= 1.0);
    }
}
