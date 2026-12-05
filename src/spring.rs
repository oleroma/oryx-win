//! How the chosen tab moves from one pill to the next, as swipely's goo dot moves between
//! items. The motion is the shared engine's (`engine::trail::GooTrail`, a line-by-line port of
//! swipely's `GooTrail` with its gel body, proven against swipely's own traces): its head runs to
//! the new pill and its tail follows more slowly, so it stretches across and snaps together there;
//! each switch kicks its gel body, which carries it past the pill and back and flattens it as it
//! lands. This module only maps pills to the engine's items and back. Plain numbers, no drawing.

use engine::body::GelBody;
use engine::physics::{GooPhysics, Settings};
use engine::trail::GooTrail;

/// The longest a pill counts for when the tab is thrown past it, in its heights: a long pill
/// throws it no further than a few heights.
const ITEM: f32 = 3.0;
/// How many lobes the rim may ring in at most: swipely's animation quality, Custom as Olex has
/// it. The frame-time governor may lower it ([`TabSpring::set_rim_lobes`]).
pub const RIM_LOBES: i32 = 4;
/// Switches further apart than this, ms, are thrown as plain snaps (no finger speed).
const THROW_GAP_MS: f32 = 1000.0;

/// The gel body's settings (Settings → Animation), as swipely's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    /// How far a switch throws the tab past its pill, and how much it stretches and flattens.
    pub overshoot: f32,
    pub squash: f32,
    /// How stiff and heavy the gel is: its ring is `5·√(stiffness/density)` a second.
    pub stiffness: f32,
    pub density: f32,
    /// How soon its wobble settles: `0.16 / damping` seconds to 1/e.
    pub damping: f32,
    /// How much the liquid inside pushes it back (swipely's Liquid pushes rim), 0 to 1.
    pub liquid: f32,
    /// Surface tension and skin tightness, 0 to 1: both pull its flattening back faster (the
    /// squash rings faster), and a tight skin lets less of the liquid's push through.
    pub tension: f32,
    pub skin: f32,
    /// Not on the Animation page yet (swipely's settings come in a later task): Throw from finger
    /// speed, Momentum, Max build-up (in swings) and Rim wobble, as Olex has them in swipely.
    pub throw: f32,
    pub carry: f32,
    pub build: f32,
    pub rim: f32,
}

impl Body {
    /// The engine's physics for these settings, as swipely's `GooPhysics.of` makes them from its
    /// percentages, with the liquid's `viscosity` (a log step) and `compress` (0 to 1). `None` when
    /// it neither swings nor squashes.
    pub fn physics(&self, viscosity: f32, compress: f32) -> Option<GooPhysics> {
        let pct = |x: f32| Some((x * 100.0).round() as i32);
        GooPhysics::of(&Settings {
            elasticity: pct(self.overshoot),
            softness: pct(self.squash),
            stiffness: pct(self.stiffness),
            damping: pct(self.damping),
            density: pct(self.density),
            throw_pct: pct(self.throw),
            carry_pct: pct(self.carry),
            build_pct: pct(self.build),
            tension_pct: pct(self.tension),
            viscosity_step: Some(viscosity.round() as i32),
            rim_pct: pct(self.rim),
            compress_pct: pct(compress),
            liquid_rim_pct: pct(self.liquid),
            skin_pct: pct(self.skin),
        })
    }
}

impl Default for Body {
    fn default() -> Self {
        Body {
            overshoot: 0.38,
            squash: 0.32,
            stiffness: 4.0,
            density: 1.37,
            damping: 1.51,
            liquid: 0.4,
            tension: 0.72,
            skin: 0.5,
            throw: 1.0,
            carry: 1.0,
            build: 4.0,
            rim: 1.0,
        }
    }
}

/// How the tab came to its pill this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabMove {
    /// No switch: carried with its pill, as the row slides or the panel is resized.
    Carried,
    /// Switched to another pill on the same row: it slides there.
    Along,
    /// Switched to a pill on another row: straight there, though it still rings.
    Across,
}

impl TabMove {
    pub fn new(switched: bool, same_row: bool) -> TabMove {
        match (switched, same_row) {
            (false, _) => TabMove::Carried,
            (true, true) => TabMove::Along,
            (true, false) => TabMove::Across,
        }
    }
}

/// The tab's spring: see the module. Pills become the engine's items in the order the tab
/// visits them: each switch is a snap of one item the way it went, and the pills of the last few
/// items are kept, so a head between two items is drawn between their pills.
#[derive(Clone, Debug)]
pub struct TabSpring {
    trail: GooTrail,
    /// The item it goes to, and the pills of the items it last visited (item, left, right).
    item: i32,
    pills: Vec<(i32, f32, f32)>,
    /// The engine's clock, ms, moved on by each step's time; the last switch's time on it.
    clock: f64,
    switched: Option<i64>,
    /// How fast the last switch came after the one before, items a second (NaN: plain), and
    /// whether it still moves.
    speed: f32,
    moving: bool,
    rim_lobes: i32,
}

impl Default for TabSpring {
    fn default() -> Self {
        TabSpring {
            trail: GooTrail::new(),
            item: Self::HOME,
            pills: Vec::new(),
            clock: 1.0,
            switched: None,
            speed: f32::NAN,
            moving: false,
            rim_lobes: RIM_LOBES,
        }
    }
}

impl TabSpring {
    /// How many items' pills it keeps.
    const KEPT: usize = 6;
    /// The item it starts at. The engine's items are never below 0 (it ignores a negative
    /// target), so the count starts well up and steps back home whenever it rests far from it.
    const HOME: i32 = 1000;
    const AWAY: i32 = 800;

    /// The most lobes its rim rings in (the governor's plan).
    pub fn set_rim_lobes(&mut self, lobes: i32) {
        self.rim_lobes = lobes.clamp(0, RIM_LOBES);
    }

    /// The pill it goes to.
    fn pill(&self) -> Option<(f32, f32)> {
        self.pills.iter().find(|p| p.0 == self.item).map(|&(_, l, r)| (l, r))
    }

    /// The engine's clock, ms. Never 0: the trail reads 0 as never stepped.
    fn now(&self) -> i64 {
        self.clock as i64
    }

    /// The tab goes to the pill from `left` to `right`, as `how` says: a switch along the row
    /// slides there and kicks the body; anything else puts it straight there.
    /// `slid`: how far the row slid this frame (DIPs, right positive). On a switch along the row
    /// the tab first moves with it, as everything it went by did, so it travels from where its
    /// old pill is now and stays over real pills all the way.
    pub fn aim(&mut self, pill: Option<(f32, f32)>, how: TabMove, slid: f32) {
        if how == TabMove::Along && slid != 0.0 && slid.is_finite() {
            for p in &mut self.pills {
                (p.1, p.2) = (p.1 + slid, p.2 + slid);
            }
        }
        let (Some(to), Some(from)) = (pill, self.pill()) else {
            self.pills.clear();
            if let Some((l, r)) = pill {
                self.pills.push((self.item, l, r));
            }
            self.trail.reset();
            if !self.pills.is_empty() {
                // Placed there now, so the next switch snaps from it.
                let now = self.now();
                self.trail.step(self.item, now, None, f32::NAN, self.rim_lobes);
            }
            return;
        };
        if to == from {
            return;
        }
        let moved = (to.0 + to.1 - from.0 - from.1) / 2.0;
        if how == TabMove::Carried || moved.abs() < 0.5 {
            // Carried with its pill: wherever it is on its way, it's moved as the pill was.
            let (dl, dr) = (to.0 - from.0, to.1 - from.1);
            for p in &mut self.pills {
                (p.1, p.2) = (p.1 + dl, p.2 + dr);
            }
            return;
        }
        if (self.item - Self::HOME).abs() > Self::AWAY && !self.moving {
            // At rest on its pill: numbered again from home, placed there as it is.
            let back = Self::HOME - self.item;
            self.item = Self::HOME;
            self.pills.retain(|p| p.0 == self.item - back);
            for p in &mut self.pills {
                p.0 += back;
            }
            self.trail.reset();
            let now = self.now();
            self.trail.step(self.item, now, None, f32::NAN, self.rim_lobes);
        }
        let now = self.now();
        // Switches in quick succession throw it as a fast swipe does: one item per gap.
        self.speed = match self.switched {
            Some(at) if ((now - at) as f32) < THROW_GAP_MS => 1000.0 / (now - at).max(1) as f32,
            _ => f32::NAN,
        };
        self.switched = Some(now);
        self.moving = true;
        let way = if moved > 0.0 { 1 } else { -1 };
        self.item += way;
        if how == TabMove::Across {
            // Another row: straight there (the item it comes from is the same pill), but it
            // still rings.
            self.pills.clear();
            self.pills.push((self.item - way, to.0, to.1));
        }
        self.pills.retain(|p| p.0 != self.item);
        self.pills.push((self.item, to.0, to.1));
        if self.pills.len() > Self::KEPT {
            self.pills.remove(0);
        }
    }

    /// Moves on by `dt` seconds, ringing as `body` with the liquid's `viscosity` (a log step)
    /// and `compress` (0 to 1) has it.
    pub fn step(&mut self, dt: f32, body: &Body, viscosity: f32, compress: f32) {
        if dt.is_finite() && dt > 0.0 {
            self.clock += dt as f64 * 1000.0;
        }
        if self.pills.is_empty() {
            self.moving = false;
            return;
        }
        let physics = body.physics(viscosity, compress);
        let now = self.now();
        self.moving = self.trail.step(self.item, now, physics.as_ref(), self.speed, self.rim_lobes);
    }

    /// The liquid inside pushes the body back over `dt` seconds, as swipely's: `along` is how
    /// fast it flows along the row and `flat` how it moves at the walls (see `goo::Field::push`),
    /// both in the frame's half thickness a second, for pills `pill` high, whose half height is
    /// that thickness (one of the engine's radii).
    #[allow(clippy::too_many_arguments)]
    pub fn liquid(&mut self, along: f32, flat: f32, dt: f32, body: &Body, pill: f32, viscosity: f32, compress: f32) {
        let (Some(to), Some(physics)) = (self.pill(), body.physics(viscosity, compress)) else {
            return;
        };
        if pill <= 0.0 {
            return;
        }
        // An item, in radii: the pill it goes to, never more than a few heights.
        let per_item = (to.1 - to.0).min(pill * ITEM) / (pill / 2.0);
        // Only its flattening is drawn on a pill: the rim's lobes get no push.
        let push = [0.0, 0.0, 0.0, 0.0, 0.0, flat];
        self.trail.liquid_push(&physics, along, per_item, Some(&push), 0.0, dt, self.rim_lobes);
    }

    /// Whether it still moves or rings.
    pub fn moving(&self) -> bool {
        self.moving
    }

    /// Where an edge of the pills (`left` or not) is at fractional item `f`: straight between the
    /// pills of the items either side, carried on past the ends, where a fraction of an item is
    /// a fraction of the last step, never more than `cap` an item.
    fn edge_at(&self, f: f32, left: bool, cap: f32) -> f32 {
        let edge = |p: &(i32, f32, f32)| if left { p.1 } else { p.2 };
        let mut known: Vec<(i32, f32, f32)> = self.pills.clone();
        known.sort_by_key(|p| p.0);
        let (first, last) = (known[0], known[known.len() - 1]);
        if known.len() == 1 {
            return edge(&first);
        }
        if f > last.0 as f32 || f < first.0 as f32 {
            let (a, b, end) =
                if f > last.0 as f32 { (known[known.len() - 2], last, last) } else { (first, known[1], first) };
            let step = (edge(&b) - edge(&a)) / (b.0 - a.0) as f32;
            return edge(&end) + (f - end.0 as f32) * step.abs().min(cap) * step.signum();
        }
        let k = known.windows(2).position(|w| f <= w[1].0 as f32).unwrap_or(known.len() - 2);
        let (a, b) = (known[k], known[k + 1]);
        let t = (f - a.0 as f32) / (b.0 - a.0) as f32;
        edge(&a) + (edge(&b) - edge(&a)) * t
    }

    /// Where the tab is drawn now (left, right): `pill` high pills, never narrower than
    /// `least`, never outside `bounds`.
    pub fn drawn(&self, body: &Body, pill: f32, least: f32, bounds: (f32, f32)) -> Option<(f32, f32)> {
        let to = self.pill()?;
        let cap = pill * ITEM;
        let (head, tail) = (self.trail.head(), self.trail.tail());
        // The edge in front is the head's, the one behind the tail's.
        let (mut left, mut right) = if self.trail.direction() >= 0.0 {
            (self.edge_at(tail, true, cap), self.edge_at(head, false, cap))
        } else {
            (self.edge_at(head, true, cap), self.edge_at(tail, false, cap))
        };
        // Flattened along its path as it lands: narrower by this much at each side (one of the
        // engine's radii is half a pill's height).
        let flat = GelBody::limit(self.trail.body.flat(), GooTrail::FLAT_KNEE, GooTrail::FLAT_TOP);
        let pinch = body.squash * GooTrail::FLATTEN * flat * pill / 2.0;
        // Never pinched in past its pill's own edges: once it's there, the whole pill is lit.
        (left, right) = ((left + pinch).min(left.max(to.0)), (right - pinch).max(right.min(to.1)));
        // And once it has arrived (both ends within half a pill of the pill's), its ringing only
        // bulges past the pill's ends, never uncovers them.
        let near = (to.1 - to.0) / 2.0;
        if (left - to.0).abs() < near && (right - to.1).abs() < near {
            (left, right) = (left.min(to.0), right.max(to.1));
        }
        let least = least.min(to.1 - to.0);
        if right - left < least {
            let middle = (left + right) / 2.0;
            (left, right) = (middle - least / 2.0, middle + least / 2.0);
        }
        // Kept in the frame whole: pushed back in, not cut.
        let over = (bounds.0 - left).max(0.0) - (right - bounds.1).max(0.0);
        Some((left + over, right + over))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The liquid as Olex has it: viscosity step and compressibility.
    const VISC: f32 = -35.0;
    const COMPRESS: f32 = 1.0;

    fn run(spring: &mut TabSpring, secs: f32, body: &Body) -> Vec<(f32, f32)> {
        let frames = (secs * 120.0) as usize;
        (0..frames)
            .map(|_| {
                spring.step(1.0 / 120.0, body, VISC, COMPRESS);
                spring.drawn(body, 36.0, 20.0, (0.0, 1000.0)).unwrap()
            })
            .collect()
    }

    #[test]
    fn switches_back_past_the_first_item_still_land() {
        let body = Body::default();
        let mut spring = TabSpring::default();
        spring.aim(Some((500.0, 600.0)), TabMove::Carried, 0.0);
        spring.item += 3 - TabSpring::HOME;
        spring.pills = vec![(spring.item, 500.0, 600.0)];
        // Back one pill at a time, resting on each: the count passes 0 and is numbered home again.
        for k in 1..=5 {
            let pill = (500.0 - 100.0 * k as f32, 600.0 - 100.0 * k as f32);
            spring.aim(Some(pill), TabMove::Along, 0.0);
            let frames = run(&mut spring, 1.5, &body);
            assert_eq!(frames.last(), Some(&pill), "switch {k}");
        }
        // And forward again.
        spring.aim(Some((100.0, 200.0)), TabMove::Along, 0.0);
        assert_eq!(run(&mut spring, 1.5, &body).last(), Some(&(100.0, 200.0)));
    }

    #[test]
    fn a_switch_as_the_row_slides_starts_from_where_the_old_pill_went() {
        let body = Body::default();
        let mut spring = TabSpring::default();
        spring.aim(Some((300.0, 400.0)), TabMove::Along, 0.0);
        // The row slid 100 left as the tab went on to the next pill.
        spring.aim(Some((300.0, 420.0)), TabMove::Along, -100.0);
        let first = run(&mut spring, 1.0 / 120.0, &body)[0];
        assert!(first.0 < 250.0, "{first:?}");
        let frames = run(&mut spring, 1.5, &body);
        assert_eq!(frames.last(), Some(&(300.0, 420.0)));
    }

    #[test]
    fn once_there_the_whole_pill_is_lit() {
        let body = Body::default();
        let mut spring = TabSpring::default();
        spring.aim(Some((100.0, 200.0)), TabMove::Along, 0.0);
        spring.aim(Some((300.0, 420.0)), TabMove::Along, 0.0);
        let frames = run(&mut spring, 1.5, &body);
        // Landing flattens it and it rings, but never in past the pill's ends.
        let there = frames.iter().position(|f| f.0 > 290.0).unwrap();
        for f in &frames[there..] {
            assert!(f.0 <= 300.0 && f.1 >= 420.0, "{f:?}");
        }
        assert_eq!(frames.last(), Some(&(300.0, 420.0)));
    }

    #[test]
    fn a_switch_slides_stretches_overshoots_and_lands_exactly() {
        let body = Body::default();
        let mut spring = TabSpring::default();
        spring.aim(Some((100.0, 200.0)), TabMove::Along, 0.0);
        assert_eq!(spring.drawn(&body, 36.0, 20.0, (0.0, 1000.0)), Some((100.0, 200.0)));
        assert!(!spring.moving());
        spring.aim(Some((300.0, 420.0)), TabMove::Along, 0.0);
        let frames = run(&mut spring, 1.5, &body);
        // Stretched on the way: wider than either pill.
        assert!(frames.iter().any(|(l, r)| r - l > 150.0));
        // Once there it swings on past the pill and back, never uncovering it nor reaching the next one.
        let there = frames.iter().position(|f| f.1 > 415.0).unwrap();
        let (least, most) = frames[there..].iter().fold((f32::MAX, f32::MIN), |(a, b), f| (a.min(f.1), b.max(f.1)));
        assert!(least >= 420.0 && most > 420.5 && most < 420.0 + 0.6 * 108.0, "{least} {most}");
        assert_eq!(frames.last(), Some(&(300.0, 420.0)));
        assert!(!spring.moving());
        // Every frame finite, in order, and no further from the one before than the head runs in
        // a frame (swipely's head is nearly there in three).
        for pair in frames.windows(2) {
            assert!(pair[1].0.is_finite() && pair[1].1 > pair[1].0);
            assert!((pair[1].1 - pair[0].1).abs() < 0.45 * 220.0, "{pair:?}");
        }
    }

    #[test]
    fn a_pill_that_only_moves_carries_the_tab_without_a_kick() {
        let body = Body::default();
        let mut spring = TabSpring::default();
        spring.aim(Some((100.0, 200.0)), TabMove::Along, 0.0);
        spring.aim(Some((130.0, 230.0)), TabMove::Carried, 0.0);
        assert!(!spring.moving());
        assert_eq!(spring.drawn(&body, 36.0, 20.0, (0.0, 1000.0)), Some((130.0, 230.0)));
        // Another row: straight there, but it still rings.
        spring.aim(Some((400.0, 500.0)), TabMove::Across, 0.0);
        assert!(spring.moving());
        let frames = run(&mut spring, 1.5, &body);
        assert!(frames.iter().all(|(l, r)| (l - 400.0).abs() < 25.0 && (r - 500.0).abs() < 25.0));
        assert_eq!(frames.last(), Some(&(400.0, 500.0)));
    }

    #[test]
    fn no_overshoot_or_squash_only_slides_and_stays_in_bounds() {
        let body = Body { overshoot: 0.0, squash: 0.0, ..Body::default() };
        let mut spring = TabSpring::default();
        spring.aim(Some((100.0, 200.0)), TabMove::Along, 0.0);
        spring.aim(Some((880.0, 990.0)), TabMove::Along, 0.0);
        let frames = run(&mut spring, 1.0, &body);
        assert!(frames.iter().all(|(l, r)| *l >= 99.9 && *r <= 990.01));
        let lively = Body { overshoot: 1.0, squash: 1.0, ..Body::default() };
        spring.aim(Some((100.0, 200.0)), TabMove::Along, 0.0);
        spring.aim(Some((880.0, 995.0)), TabMove::Along, 0.0);
        assert!(run(&mut spring, 1.0, &lively).iter().all(|(l, r)| *l >= 0.0 && *r <= 1000.01));
    }

    #[test]
    fn the_liquid_swings_a_moving_tab_but_never_wakes_one_at_rest_with_its_drift() {
        let body = Body::default();
        let mut spring = TabSpring::default();
        spring.aim(Some((100.0, 200.0)), TabMove::Carried, 0.0);
        // At rest, the liquid's restless drift leaves it be.
        for _ in 0..120 {
            spring.liquid(0.3, 0.2, 1.0 / 60.0, &body, 30.0, VISC, COMPRESS);
            spring.step(1.0 / 60.0, &body, VISC, COMPRESS);
        }
        assert!(!spring.moving());
        // Sloshing hard along the row, it throws the tab that way, never past a swing.
        spring.aim(Some((300.0, 400.0)), TabMove::Along, 0.0);
        let mut most: f32 = 0.0;
        for _ in 0..30 {
            spring.liquid(40.0, 0.0, 1.0 / 60.0, &body, 30.0, VISC, COMPRESS);
            spring.step(1.0 / 60.0, &body, VISC, COMPRESS);
            most = most.max(spring.trail.body.swing().abs());
        }
        assert!(spring.trail.body.swing() > 0.0 || spring.trail.body.swing_vel() > 0.0);
        assert!(most <= 1.0 + GelBody::PUSH_TOP);
        // None pushes nothing.
        let mut still = TabSpring::default();
        still.aim(Some((100.0, 200.0)), TabMove::Carried, 0.0);
        still.liquid(40.0, 40.0, 1.0 / 60.0, &Body { liquid: 0.0, ..body }, 30.0, VISC, COMPRESS);
        assert!(!still.moving());
    }
}
