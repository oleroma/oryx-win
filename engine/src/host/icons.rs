//! Icons lying on the liquid (Swipely's, over its goo dot): each its own zone, worked out once
//! from its picture's outline and kept (a fixed shape, where Oryx's text is worked out anew as it
//! is typed: [`Host::set_text`]), the zones melted into one dip that the look draws at every pixel
//! ([`Host::dip`]) and that is the floor under the liquid ([`Host::lay_icons`]). The same
//! Shallows settings (Depth, Margin, Depth slope, Merge) and the same distance maths
//! ([`crate::sdf`]) as the text's.

use super::{Host, S};
use crate::fluid::FluidInput;
use std::collections::HashMap;
use std::sync::Arc;

/// What a floor under the liquid was laid for: the dip's version, and the dot's middle and
/// radius (hundredths of a px).
type FloorKey = (i32, [i32; 3]);

/// The dip the icons lying on the liquid make in it, as the app draws it (Olex 2026-12-16: "icon
/// is basically a dip in liquid, and dip could be created using sdf mask"): the water over an icon
/// stands Shallows › Depth of its usual depth out to Margin round the icon's own zone (its
/// picture merged: Merge, dp), easing back to full depth over Depth slope. The look draws it at
/// every pixel from [`Dip`] (its `shoal`), and the same picture is the floor under the liquid
/// (each cell the share of it it covers): the water over an icon is as thin as the dip says, so
/// it passes there only as much as that depth lets it, none at Depth 0 (as Oryx's text).
#[derive(Default)]
pub(super) struct Icons {
    /// The icons lying on the liquid ([`Host::set_icons`]), and those of the last step.
    list: Vec<Icon>,
    seen: Vec<Icon>,
    /// Their outlines by id ([`Host::set_icon_mask`]).
    masks: HashMap<i32, Mask>,
    /// Shallows › Depth, Margin, Depth slope and Merge, as last laid.
    depth: f32,
    margin: f32,
    soft: f32,
    merge: f32,
    /// How far the shallows have grown in (0..1, Rise time: [`Host::shallow_now`]): from the
    /// icon shrunk to nothing out to its whole zone and Margin.
    grown: f32,
    /// Each icon's zone as last worked out ([`Zone::of`]), by what makes it: worked out once,
    /// not each step (Olex 2026-12-16: "must be done once right, so that its not heavy").
    zones: HashMap<ZoneKey, Arc<Zone>>,
    /// The dip as last drawn.
    dip: Dip,
    /// The floor under the liquid made of it, with the dip's version and the dot (middle, radius)
    /// it was laid for.
    floor: Option<(FloorKey, Arc<crate::fluid::Floor>)>,
}

/// What an icon's zone is made of: its outline's id (0: round), its radius, grown, shrunk and
/// the soft edge's width (px, to a hundredth).
type ZoneKey = (i32, [i32; 4]);

/// The icons' dip as a picture the app draws with: how deep each spot of it is taken down, 0 to
/// 1 (`cover`), spots `step` px apart from (`x0`, `y0`) px (the dot's screen), `cols` × `rows`
/// of them; none when 0 × 0. `version` goes up each time it changes, so the app takes a new one
/// only then.
#[derive(Default)]
pub struct Dip {
    made: Vec<i32>,
    pub version: i32,
    pub x0: f32,
    pub y0: f32,
    pub step: f32,
    pub cols: usize,
    pub rows: usize,
    pub cover: Vec<f32>,
    /// How much shallower the water is where it is fully taken down, of the look's depth (1 its
    /// usual: `shoal`).
    pub shoal: f32,
}

/// The most spots a side of the dip's picture: past it, its spots are spaced wider.
pub const DIP_MOST: usize = 256;

impl Icons {
    /// The dip of the `icons` lying on the liquid ([`Dip`]): each in its own zone ([`Zone`]: its
    /// picture's transparency where the app gave it, `masks` ([`fluid_icon_mask`]), else round,
    /// grown and shrunk back by Merge), the zones melted into one where they meet (a smooth
    /// minimum), easing back to full depth over Depth slope ([`crate::sdf::SOFT_R`] of the icon's
    /// radius at 1). Worked out again only when the icons or the settings change. Merge and Margin
    /// are dp: `px_per_dp` device px each. The dip is the liquid's floor too
    /// ([`Icons::floor`]).
    fn lay(&mut self, p: &mut FluidInput, px_per_dp: f32) {
        self.draw(px_per_dp);
        self.floor(p);
    }

    /// The floor under the liquid: the dip as it is, in radii from the dot's middle, as deep as
    /// Depth (none at 1, or with no icon), there at once and with no drag of its own: thin water
    /// holds itself back.
    fn floor(&mut self, p: &mut FluidInput) {
        p.marks = None;
        p.shallow_drag = 0.0;
        p.shallow_rise = 0.0;
        let d = &self.dip;
        if d.cover.is_empty() || self.depth >= 1.0 {
            p.floor = None;
            p.shallow = 1.0;
            return;
        }
        p.shallow = self.depth.clamp(0.0, 1.0);
        let r = p.r.max(1e-3);
        let q = |v: f32| (v * 100.0).round() as i32;
        let key = (d.version, [q(p.cx), q(p.cy), q(r)]);
        if self.floor.as_ref().map(|f| f.0) != Some(key) {
            let f = crate::fluid::Floor {
                x0: (d.x0 - p.cx) / r,
                y0: (d.y0 - p.cy) / r,
                step: d.step / r,
                cols: d.cols,
                rows: d.rows,
                cover: d.cover.clone(),
            };
            self.floor = Some((key, Arc::new(f)));
        }
        p.floor = self.floor.as_ref().map(|f| f.1.clone());
    }

    /// The icons' dip ([`Dip`]), worked out again only when the icons or the settings change.
    fn draw(&mut self, px_per_dp: f32) {
        let (icons, masks) = (&self.list, &self.masks);
        let depth = self.depth.clamp(0.0, 1.0);
        let dp = px_per_dp.max(1e-3);
        // Merge: grown and shrunk back by as much.
        let grow = self.merge.max(0.0) * dp;
        let shrink = grow;
        let margin = self.margin.max(0.0) * dp;
        let soft = self.soft.clamp(0.0, 1.0);
        let q = |v: f32| (v * 100.0).round() as i32;
        let none = icons.is_empty() || depth >= 1.0;
        let made: Vec<i32> = if none {
            Vec::new()
        } else {
            let grown = (self.grown.clamp(0.0, 1.0) * 1000.0).round() as i32;
            [q(depth), q(grow), q(shrink), q(soft), q(margin), grown]
                .into_iter()
                .chain(icons.iter().flat_map(|c| [q(c.x), q(c.y), q(c.r), c.mask]))
                .collect()
        };
        if made == self.dip.made && self.dip.version != 0 {
            return;
        }
        let version = self.dip.version.wrapping_add(1).max(1);
        if none {
            self.dip = Dip {
                version,
                ..Dip::default()
            };
            return;
        }
        if self.zones.len() > 64 {
            self.zones.clear();
        }
        // Each icon's zone (px round its middle), worked out once for what makes it.
        let placed: Vec<(f32, f32, Arc<Zone>)> = icons
            .iter()
            .map(|c| {
                let mask = masks.get(&c.mask).filter(|m| m.size > 1);
                let id = if mask.is_some() { c.mask } else { 0 };
                // How far past its zone the icon's dip reaches: its margin and soft edge.
                let ease = margin + soft * crate::sdf::SOFT_R * c.r;
                let key = (id, [q(c.r), q(grow), q(shrink), q(ease)]);
                let z = self
                    .zones
                    .entry(key)
                    .or_insert_with(|| Arc::new(Zone::of(mask, c.r, grow, shrink, ease)))
                    .clone();
                (c.x, c.y, z)
            })
            .collect();
        let x0 = placed
            .iter()
            .map(|z| z.0 - z.2.half)
            .fold(f32::MAX, f32::min);
        let y0 = placed
            .iter()
            .map(|z| z.1 - z.2.half)
            .fold(f32::MAX, f32::min);
        let x1 = placed
            .iter()
            .map(|z| z.0 + z.2.half)
            .fold(f32::MIN, f32::max);
        let y1 = placed
            .iter()
            .map(|z| z.1 + z.2.half)
            .fold(f32::MIN, f32::max);
        // As fine as the finest zone, and no more than DIP_MOST spots a side.
        let finest = placed
            .iter()
            .map(|z| z.2.step)
            .fold(f32::MAX, f32::min)
            .max(1e-3);
        let step = finest.max((x1 - x0).max(y1 - y0) / DIP_MOST as f32);
        let cols = (((x1 - x0) / step).ceil() as usize).clamp(1, DIP_MOST);
        let rows = (((y1 - y0) / step).ceil() as usize).clamp(1, DIP_MOST);
        // The widest icon's soft edge (the zones' distances are melted into one).
        let ease = icons
            .iter()
            .map(|c| soft * crate::sdf::SOFT_R * c.r)
            .fold(0.0, f32::max);
        let dist = melted(&placed, (x0, y0, step), (cols, rows), grow);
        // Grown in over Rise time (Olex 2026-12-18: "shallow area actually grows and not spawns
        // all together ... It starts from shrinked icon and then grown to its full size with
        // margin"): its edge moves out along the same distance, from inside its deepest spot
        // (nothing yet) to Margin past the zone.
        let reach = grown_reach(&dist, margin, ease, self.grown);
        let cover = dist
            .iter()
            .map(|&d| crate::sdf::eased(d - reach, ease, step))
            .collect();
        self.dip = Dip {
            made,
            version,
            x0,
            y0,
            step,
            cols,
            rows,
            cover,
            shoal: crate::sdf::shoal(depth),
        };
    }
}

/// The `placed` zones (each at its middle, px) melted where they meet, a smooth minimum of their
/// distances as round as `grow` (Merge): each spot's distance from their edge, `cols` × `rows`
/// spots `step` px apart from (`x0`, `y0`).
fn melted(
    placed: &[(f32, f32, Arc<Zone>)],
    (x0, y0, step): (f32, f32, f32),
    (cols, rows): (usize, usize),
    grow: f32,
) -> Vec<f32> {
    let mut dist = vec![0f32; cols * rows];
    for (j, row) in dist.chunks_mut(cols).enumerate() {
        let y = y0 + (j as f32 + 0.5) * step;
        for (i, spot) in row.iter_mut().enumerate() {
            let x = x0 + (i as f32 + 0.5) * step;
            *spot = placed
                .iter()
                .map(|(zx, zy, z)| z.distance(x - zx, y - zy))
                .fold(f32::MAX, |a, b| smooth_min(a, b, grow));
        }
    }
    dist
}

/// How far past a zone's edge (px, below 0 inside) its shallows reach once `grown` (0..1) of
/// the way in: from just inside its deepest spot, soft edge and all (nothing shows), out to
/// `margin` (all of it). `dist`: each spot's distance from the zone's edge.
pub(crate) fn grown_reach(dist: &[f32], margin: f32, ease: f32, grown: f32) -> f32 {
    let g = grown.clamp(0.0, 1.0);
    if g >= 1.0 {
        return margin;
    }
    let inner = dist.iter().fold(0f32, |a, &d| a.max(-d));
    let start = -inner - ease.max(0.0) - 1.0;
    start + (margin - start) * g
}

/// How many spots across an icon its zone is worked out at.
const MASK_SPOTS: f32 = 32.0;

/// A smooth minimum of distances `a` and `b`, rounding where they meet over `k` (0: the plain
/// minimum).
fn smooth_min(a: f32, b: f32, k: f32) -> f32 {
    if k <= 0.0 || a >= f32::MAX || b >= f32::MAX {
        return a.min(b);
    }
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    b + (a - b) * h - k * h * (1.0 - h)
}

/// An icon's zone: how far each spot round its middle lies from the edge of its shape (px,
/// below 0 inside), the shape being its picture's transparency (where it is at least half
/// covered) grown, so its strokes merge and its holes close, then shrunk (both Merge)
/// (Olex 2026-12-16: "use sdf math and grow, holes will naturally close ... then we want to
/// shrink it, and it will shrink without holes because its already closed them").
struct Zone {
    /// Spots across and the size of one (px); the zone reaches `half` px each way of the
    /// icon's middle.
    n: usize,
    step: f32,
    half: f32,
    d: Vec<f32>,
}

impl Zone {
    /// The zone of an icon `r` px round with `mask` (none: round), grown `grow` px and shrunk
    /// `shrink` px, reaching `ease` px past that.
    fn of(mask: Option<&Mask>, r: f32, grow: f32, shrink: f32, ease: f32) -> Zone {
        let r = r.max(0.5);
        let step = 2.0 * r / MASK_SPOTS;
        let reach = r + grow.max(0.0) + ease.max(0.0) + 2.0 * step;
        let n = ((2.0 * reach / step).ceil() as usize).max(2);
        let half = 0.5 * n as f32 * step;
        let at = |k: usize| -half + (k as f32 + 0.5) * step;
        // The picture's cover, a spot a pixel: its edge where it is half covered.
        let mut cover = vec![0u8; n * n];
        for j in 0..n {
            for i in 0..n {
                let (x, y) = (at(i), at(j));
                let a = match mask {
                    Some(m) => m.at((x + r) / (2.0 * r), (y + r) / (2.0 * r)),
                    None => (r - x.hypot(y) + 0.5 * step).clamp(0.0, step) / step,
                };
                cover[j * n + i] = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
        // Grown, then shrunk, by the engine's own measure (`sdf::closed`), as Oryx's text: once
        // for a fixed icon, kept (Olex 2026-12-17: "our engine should allow both").
        let d: Vec<f32> =
            crate::sdf::closed(&cover, n, n, grow / step, shrink / step, reach / step)
                .into_iter()
                .map(|v| v * step)
                .collect();
        Zone { n, step, half, d }
    }

    /// How far (`x`, `y`) px from the icon's middle lies from the zone's edge, px (straight-line
    /// between spots; far off past the zone).
    fn distance(&self, x: f32, y: f32) -> f32 {
        let n = self.n;
        let fx = (x + self.half) / self.step - 0.5;
        let fy = (y + self.half) / self.step - 0.5;
        if fx < 0.0 || fy < 0.0 || fx > (n - 1) as f32 || fy > (n - 1) as f32 {
            return f32::MAX;
        }
        let (ix, iy) = ((fx as usize).min(n - 2), (fy as usize).min(n - 2));
        let (tx, ty) = (fx - ix as f32, fy - iy as f32);
        let a = |i: usize, j: usize| self.d[j * n + i];
        let top = a(ix, iy) + (a(ix + 1, iy) - a(ix, iy)) * tx;
        let bottom = a(ix, iy + 1) + (a(ix + 1, iy + 1) - a(ix, iy + 1)) * tx;
        top + (bottom - top) * ty
    }
}

/// An icon lying on the liquid: its middle and radius (px), and its outline's id (0: round).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Icon {
    pub x: f32,
    pub y: f32,
    pub r: f32,
    pub mask: i32,
}

/// An icon's outline: `size` × `size` spots of its picture's alpha (0 to 1), row by row.
pub struct Mask {
    pub size: usize,
    pub alpha: Vec<f32>,
}

impl Mask {
    /// Its alpha at (`u`, `v`), 0 to 1 across and down its square, straight-line between spots
    /// (0 outside).
    fn at(&self, u: f32, v: f32) -> f32 {
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            return 0.0;
        }
        let n = self.size;
        let fx = (u * n as f32 - 0.5).clamp(0.0, (n - 1) as f32);
        let fy = (v * n as f32 - 0.5).clamp(0.0, (n - 1) as f32);
        let (ix, iy) = (fx as usize, fy as usize);
        let (jx, jy) = ((ix + 1).min(n - 1), (iy + 1).min(n - 1));
        let (tx, ty) = (fx - ix as f32, fy - iy as f32);
        let a = |x: usize, y: usize| self.alpha[y * n + x];
        let top = a(ix, iy) + (a(jx, iy) - a(ix, iy)) * tx;
        let bottom = a(ix, jy) + (a(jx, jy) - a(ix, jy)) * tx;
        top + (bottom - top) * ty
    }
}

impl Host {
    /// Icon `id`'s outline: `size` × `size` spots of its picture's alpha (0 to 1), row by row.
    /// Kept until the host goes; an icon with an outline id that has none is round.
    pub fn set_icon_mask(&mut self, id: i32, size: usize, alpha: Vec<f32>) {
        if id != 0 && size > 1 && alpha.len() == size * size {
            self.icons.masks.insert(id, Mask { size, alpha });
        }
    }

    /// The icons lying on the liquid now (device px of the app's input), at most
    /// [`ICONS_MOST`].
    pub fn set_icons(&mut self, icons: &[Icon]) {
        self.icons.list.clear();
        self.icons.list.extend(
            icons
                .iter()
                .filter(|c| c.x.is_finite() && c.y.is_finite() && c.r > 0.0)
                .take(ICONS_MOST)
                .copied(),
        );
    }

    /// Lays the icons' dip under the liquid's input `i` (its floor and Depth), the dip worked
    /// out again only when the icons or the Shallows settings changed. `px_per_dp`: device px a
    /// dp (Merge and Margin are dp).
    pub fn lay_icons(&mut self, i: &mut FluidInput, px_per_dp: f32) {
        let v = |s: S| self.vals[s as usize];
        let ic = &mut self.icons;
        ic.depth = v(S::SHALLOW);
        ic.margin = v(S::SHALLOW_MARGIN);
        ic.soft = v(S::SHALLOW_SOFT);
        ic.merge = v(S::SHALLOW_MERGE);
        let on = !ic.list.is_empty();
        // An icon that wasn't on the liquid last step (Swipely: the item just activated) starts
        // at full depth and sinks to Depth over Rise time (Olex 2026-12-18: "it should raise on
        // each item activation in swipely. So each next icon starts from full depth and then
        // reaches its shallow depth with rise time"). The same icon moving a little is no new
        // one.
        let new = ic.list.iter().any(|c| {
            !ic.seen
                .iter()
                .any(|s| s.mask == c.mask && (c.x - s.x).hypot(c.y - s.y) < s.r.max(c.r))
        });
        ic.seen.clone_from(&ic.list);
        // The shallows come in over Rise time once the liquid starts ([`Host::shallow_now`]),
        // and again under each new icon: growing out and deepening together.
        self.rise_shallows(on, i.fresh || new, i.dt);
        let grown = self.grown();
        let ic = &mut self.icons;
        ic.grown = grown;
        ic.lay(i, px_per_dp);
        if i.floor.is_some() {
            i.shallow = self.shallow_now();
        }
    }

    /// How much shallower the icons' dip takes the water now, of the look's depth: the dip's
    /// own (`Dip::shoal`, at Depth) as far as the shallows have come in (Rise time).
    pub fn dip_shoal(&self) -> f32 {
        self.icons.dip.shoal * self.grown()
    }

    /// The icons' dip as last laid ([`Host::lay_icons`]), for the look to draw at every pixel.
    pub fn dip(&self) -> &Dip {
        &self.icons.dip
    }
}

/// The most icons on the liquid.
pub const ICONS_MOST: usize = 12;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_round_icons_dip_is_as_round_as_it_with_no_grid_in_it() {
        // Olex 2026-12-16 on build 616: "This SDF is drawn like grid?" Its distances were measured
        // to the outline's crossings alone, rippling once a spot. Round an icon's middle, every
        // way, the dip's distance is the same, at its edge and well out in its soft edge alike.
        // A round picture as an app draws one, its edge smoothed (32 spots, as Swipely's).
        let mask = Mask {
            size: 32,
            alpha: (0..32 * 32)
                .map(|k| {
                    let (x, y) = ((k % 32) as f32 - 15.5, (k / 32) as f32 - 15.5);
                    (14.0 - x.hypot(y) + 0.5).clamp(0.0, 1.0)
                })
                .collect(),
        };
        let r = 65.0;
        let made = std::time::Instant::now();
        let z = Zone::of(Some(&mask), r, 18.0, 12.0, r);
        eprintln!("worked out in {:?}", made.elapsed());
        for at in [60.0f32, 75.0, 95.0, 115.0] {
            let d: Vec<f32> = (0..720)
                .map(|k| {
                    let a = k as f32 * std::f32::consts::PI / 360.0;
                    z.distance(at * a.cos(), at * a.sin())
                })
                .collect();
            let (lo, hi) = d
                .iter()
                .fold((f32::MAX, f32::MIN), |(l, h), &v| (l.min(v), h.max(v)));
            eprintln!("{at} px out: {lo:.2} to {hi:.2}");
            assert!(
                hi - lo < 1.5,
                "{at} px from the middle the distance runs {lo} to {hi}"
            );
            // Ripple: how far it wanders from its neighbours' mean, a spot or so around.
            let most = (0..720)
                .map(|k| (d[k] - 0.5 * (d[(k + 719) % 720] + d[(k + 1) % 720])).abs())
                .fold(0.0, f32::max);
            assert!(most < 0.05, "{at} px out it ripples {most} px");
        }
    }

    #[test]
    fn an_icons_zone_grown_then_shrunk_closes_its_holes_and_keeps_its_shape() {
        // Olex 2026-12-16: "each icon, use sdf math and grow, holes will naturally close and
        // we will get clean depth mask with shape of an icon ... instead of margin we want to
        // grow it, it will merge, and then we want to shrink it, and it will shrink without
        // holes because its already closed them". A ring 32 spots across (its hole 10 spots
        // round, the icon 32 px round: a spot 2 px): its own zone has the hole; grown 12 px
        // and shrunk 12 px the hole is closed and the ring's outer edge stays where it was;
        // shrunk less, a margin is left round it.
        let n = 32;
        let ring: Vec<f32> = (0..n * n)
            .map(|k| {
                let (x, y) = ((k % n) as f32 - 15.5, (k / n) as f32 - 15.5);
                let d = x.hypot(y);
                if (5.0..14.0).contains(&d) {
                    1.0
                } else {
                    0.0
                }
            })
            .collect();
        let m = Mask {
            size: n,
            alpha: ring,
        };
        let own = Zone::of(Some(&m), 32.0, 0.0, 0.0, 0.0);
        assert!(
            own.distance(0.0, 0.0) > 5.0,
            "the ring's own hole: {}",
            own.distance(0.0, 0.0)
        );
        let closed = Zone::of(Some(&m), 32.0, 12.0, 12.0, 0.0);
        assert!(
            closed.distance(0.0, 0.0) < -10.0,
            "grown and shrunk, the hole is closed: {}",
            closed.distance(0.0, 0.0)
        );
        // The outer edge: 14 spots of 2 px from the middle.
        for a in [0.0f32, 0.7, 2.1, 3.9] {
            let (x, y) = (28.0 * a.cos(), 28.0 * a.sin());
            assert!(
                (closed.distance(x, y) - own.distance(x, y)).abs() < 1.5,
                "the outer edge stays: {} against {} at {a}",
                closed.distance(x, y),
                own.distance(x, y)
            );
        }
        let margin = Zone::of(Some(&m), 32.0, 12.0, 4.0, 0.0);
        assert!(
            (margin.distance(28.0, 0.0) + 8.0).abs() < 1.5,
            "grown 8 px more than shrunk: the edge 8 px further out: {}",
            margin.distance(28.0, 0.0)
        );
        // Two zones melt where they meet, round: a smooth minimum is never more than the
        // plain one, and rounds the join by up to a quarter of its reach.
        assert_eq!(smooth_min(3.0, 30.0, 4.0), 3.0);
        assert!((smooth_min(2.0, 2.0, 4.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn an_icon_lays_its_dip_as_the_floor_and_only_when_it_changes() {
        // The dip is worked out once for a fixed icon (Olex 2026-12-16: "must be done once
        // right, so that its not heavy") and is the floor under the liquid, as deep as Depth.
        let mut h = Host::default();
        h.vals[S::SHALLOW as usize] = 0.5;
        let mut i = FluidInput {
            cx: 100.0,
            cy: 100.0,
            r: 70.0,
            ..FluidInput::default()
        };
        h.set_icons(&[Icon {
            x: 100.0,
            y: 100.0,
            r: 24.0,
            mask: 0,
        }]);
        h.lay_icons(&mut i, 3.0);
        let first = h.dip().version;
        assert!(first > 0 && h.dip().cols > 0, "a dip");
        assert_eq!(i.shallow, 0.5);
        assert_eq!(i.floor.as_ref().unwrap().cover, h.dip().cover);
        h.lay_icons(&mut i, 3.0);
        assert_eq!(
            h.dip().version,
            first,
            "the same icon: not worked out again"
        );
        h.vals[S::SHALLOW as usize] = 1.0;
        h.lay_icons(&mut i, 3.0);
        assert!(i.floor.is_none() && h.dip().cols == 0, "Depth 1: none");
    }
}
