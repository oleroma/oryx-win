//! How the chosen tab moves from one pill to the next, as swipely's goo dot moves between
//! items: its leading edge runs to the new pill and its trailing edge follows more slowly, so
//! it stretches across and snaps together there; each switch kicks its gel body, which
//! carries it past the pill and back and flattens it as it lands. Plain numbers, no drawing.

/// How fast the tab's leading and trailing edges close on the pill, seconds to 1/e (swipely's
/// head and tail).
const HEAD: f32 = 0.016;
const TAIL: f32 = 0.042;
/// How far one swing throws the tab, in pills, and flattens it, in pill heights, at full
/// settings; and the longest a pill counts for, in its heights.
const OVERSHOOT: f32 = 0.35;
const FLATTEN: f32 = 0.35;
const ITEM: f32 = 3.0;
/// Past these the throw and the flattening bend over to their most (in pill heights and
/// swings), so the tab never reads as the next pill.
const OFFSET_KNEE: f32 = 0.4;
const OFFSET_TOP: f32 = 0.6;
const FLAT_KNEE: f32 = 1.0;
const FLAT_TOP: f32 = 1.5;
/// The hardest the body swings, however many kicks build up.
const MOST_SWING: f32 = 4.0;
/// The longest step taken at once, and the longest pause counted as motion, in seconds.
const STEP: f32 = 0.002;
const LONGEST: f32 = 0.05;
/// Below these the tab is at rest: DIPs from its pill, and swings.
const NEAR: f32 = 0.05;
const STILL: f32 = 0.002;
/// How fast the liquid's flow along the row tugs the body, and its motion at the walls drives
/// its flattening, as swipely's (a second); the most a push drives a swing to, in swings; the
/// most it changes its speed by at once, in swings a second; and the least push that wakes a
/// body at rest, in swings.
const TUG_RATE: f32 = 6.0;
const RIM_RATE: f32 = 10.0;
const PUSH_TOP: f32 = 1.0;
const MOST_PUSH: f32 = 60.0;
const REST: f32 = 0.004;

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
}

/// At full surface tension (water) the squash rings this many times as fast as the gel alone,
/// and at full skin tightness this many times; the least of the liquid's push the tightest
/// skin lets through (swipely's).
const TENSION_TOP: f32 = 1.6;
const SKIN_TOP: f32 = 2.0;
const SKIN_YIELD_LEAST: f32 = 0.2;

impl Body {
    /// How fast the gel rings, radians a second.
    fn ring(&self) -> f32 {
        std::f32::consts::TAU * 5.0 * (self.stiffness.max(0.01) / self.density.max(0.01)).sqrt()
    }

    /// Surface tension's and the skin's part of the squash's frequency, radians a second
    /// squared, for n = 1 (swipely's `tensionOf`, `skinTensionOf`).
    fn pulls(&self) -> (f32, f32) {
        let w = std::f32::consts::TAU * 5.0;
        let of = |top: f32, t: f32| (top * top - 1.0) / 6.0 * w * w * t.clamp(0.0, 1.0) / self.density.max(0.3);
        (of(TENSION_TOP, self.tension), of(SKIN_TOP, self.skin))
    }

    /// How fast the squash rings: the gel's, with surface tension and the skin (n = 2).
    fn squash_ring(&self) -> f32 {
        let (tension, skin) = self.pulls();
        (self.ring().powi(2) + 6.0 * (tension + skin)).sqrt()
    }

    /// How much of the liquid's push a skin this tight lets through (swipely's `skinYield`).
    fn skin_yield(&self) -> f32 {
        let (tension, skin) = self.pulls();
        if skin <= 0.0 {
            return 1.0;
        }
        let free = self.ring().powi(2) + 6.0 * tension;
        (free / (free + 6.0 * skin)).sqrt().clamp(SKIN_YIELD_LEAST, 1.0)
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
        }
    }
}

/// `x` bent over softly past `knee`, never beyond `top`.
fn limit(x: f32, knee: f32, top: f32) -> f32 {
    let size = x.abs();
    if size <= knee {
        return x;
    }
    let room = (top - knee).max(1e-6);
    (knee + room * (1.0 - (-(size - knee) / room).exp())).copysign(x)
}

/// The tab's spring: see the module.
#[derive(Clone, Debug, Default)]
pub struct TabSpring {
    /// Where the tab's two edges are on their way, and the pill they go to (left, right).
    edges: (f32, f32),
    target: Option<(f32, f32)>,
    /// Which way the last switch went, -1 or 1.
    way: f32,
    /// The body's swing along the row and its speed, and its flattening and its speed.
    swing: (f32, f32),
    flat: (f32, f32),
}

impl TabSpring {
    /// The tab goes to the pill from `left` to `right`. A `switch` to another pill on the same
    /// row slides there and kicks the body; anything else (the first pill, another row, the
    /// row sliding, the panel resized) puts it straight there.
    pub fn aim(&mut self, pill: Option<(f32, f32)>, switch: bool, slide: bool) {
        let (Some(to), Some(from)) = (pill, self.target) else {
            self.target = pill;
            self.edges = pill.unwrap_or_default();
            return;
        };
        let moved = (to.0 + to.1 - from.0 - from.1) / 2.0;
        self.target = pill;
        if !switch {
            // Carried with its pill: wherever it is on its way, it's moved as the pill was.
            self.edges = (self.edges.0 + to.0 - from.0, self.edges.1 + to.1 - from.1);
            return;
        }
        if !slide || moved.abs() < 0.5 {
            self.edges = to;
        }
        if moved.abs() >= 0.5 {
            self.way = moved.signum();
        }
        // A kick of one swing each: the body keeps what it still had from the last one.
        self.swing.1 += self.way;
        self.flat.1 += 1.0;
    }

    /// Moves on by `dt` seconds.
    pub fn step(&mut self, dt: f32, body: &Body) {
        let Some(to) = self.target else { return };
        let mut left = dt.clamp(0.0, LONGEST);
        // One swing is `sin(wd·t)·exp(−σ·t)`: speeds are kept in swings per `1/wd`, each its
        // own: the squash rings faster with surface tension and a tight skin.
        let sigma = body.damping.max(0.01) / 0.16;
        let rings = [body.ring(), body.squash_ring()];
        while left > 0.0 {
            let h = left.min(STEP);
            left -= h;
            for ((x, v), wd) in [&mut self.swing, &mut self.flat].map(|s| (&mut s.0, &mut s.1)).into_iter().zip(rings) {
                // `v` is the speed over `wd`, so a kick of 1 is one swing.
                let natural = wd * wd + sigma * sigma;
                *v += (-natural * *x / wd - 2.0 * sigma * *v) * h;
                *x = (*x + *v * wd * h).clamp(-MOST_SWING, MOST_SWING);
            }
            // The edge in front runs ahead, the one behind follows.
            let (front, back) = (1.0 - (-h / HEAD).exp(), 1.0 - (-h / TAIL).exp());
            let (l, r) = if self.way >= 0.0 { (back, front) } else { (front, back) };
            self.edges.0 += (to.0 - self.edges.0) * l;
            self.edges.1 += (to.1 - self.edges.1) * r;
        }
        if !self.moving() {
            self.edges = to;
            (self.swing, self.flat) = ((0.0, 0.0), (0.0, 0.0));
        }
    }

    /// The liquid inside pushes the body back over `dt` seconds, as swipely's: `along` is how
    /// fast it flows along the row and `flat` how it moves at the walls (see
    /// `goo::Field::push`), both in the frame's half thickness a second, for pills `pill`
    /// high, whose half height is that thickness. A push only ever drives the body up to a
    /// swing: past that it can still slow it, never drive it, so the two can't feed each other.
    pub fn liquid(&mut self, along: f32, flat: f32, dt: f32, body: &Body, pill: f32) {
        let Some(to) = self.target else { return };
        let l = body.liquid;
        if l <= 0.0 || dt.is_nan() || dt <= 0.0 || pill <= 0.0 {
            return;
        }
        let dt = dt.min(LONGEST);
        let awake = self.moving();
        let nudge = |s: &mut (f32, f32), dv: f32, wd: f32| {
            // Kept as speeds over `wd`, as `step` keeps them.
            let dv = dv / wd;
            if !dv.is_finite() || (!awake && dv.abs() < REST) {
                return;
            }
            let next = s.1 + dv.clamp(-MOST_PUSH / wd, MOST_PUSH / wd);
            if s.0 * s.0 + next * next > PUSH_TOP * PUSH_TOP && next.abs() > s.1.abs() {
                return;
            }
            s.1 = next;
        };
        // A pill, in the half heights the liquid's flow is measured in.
        let item = (to.1 - to.0).min(pill * ITEM) / (pill / 2.0);
        if body.overshoot > 0.0 && item > 0.05 {
            nudge(&mut self.swing, l * TUG_RATE * dt * along / (OVERSHOOT * body.overshoot * item), body.ring());
        }
        if body.squash > 0.02 {
            // Drawn out along the row is flat the other way.
            // A taut skin lets less of it through.
            let k = l * body.skin_yield() * (RIM_RATE * dt).min(1.0);
            nudge(&mut self.flat, -k * flat / (FLATTEN * body.squash), body.squash_ring());
        }
    }

    /// Whether it still moves or rings.
    pub fn moving(&self) -> bool {
        let Some(to) = self.target else { return false };
        (self.edges.0 - to.0).abs() > NEAR
            || (self.edges.1 - to.1).abs() > NEAR
            || [self.swing, self.flat].iter().any(|s| s.0.abs() > STILL || s.1.abs() > STILL)
    }

    /// Where the tab is drawn now (left, right): `pill` high pills, never narrower than
    /// `least`, never outside `bounds`.
    pub fn drawn(&self, body: &Body, pill: f32, least: f32, bounds: (f32, f32)) -> Option<(f32, f32)> {
        let to = self.target?;
        // Thrown in pills, as swipely's dot is in items: a long pill counts as a few heights.
        let item = (to.1 - to.0).min(pill * ITEM);
        let offset = limit(body.overshoot * OVERSHOOT * self.swing.0, OFFSET_KNEE, OFFSET_TOP) * item;
        // Flattened along its path as it lands: narrower by this much at each side.
        let pinch = body.squash * FLATTEN * limit(self.flat.0, FLAT_KNEE, FLAT_TOP) * pill / 2.0;
        let (mut left, mut right) = (self.edges.0 + offset + pinch, self.edges.1 + offset - pinch);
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

    fn run(spring: &mut TabSpring, secs: f32, body: &Body) -> Vec<(f32, f32)> {
        let frames = (secs * 120.0) as usize;
        (0..frames)
            .map(|_| {
                spring.step(1.0 / 120.0, body);
                spring.drawn(body, 36.0, 20.0, (0.0, 1000.0)).unwrap()
            })
            .collect()
    }

    #[test]
    fn a_switch_slides_stretches_overshoots_and_lands_exactly() {
        let body = Body::default();
        let mut spring = TabSpring::default();
        spring.aim(Some((100.0, 200.0)), true, true);
        assert_eq!(spring.drawn(&body, 36.0, 20.0, (0.0, 1000.0)), Some((100.0, 200.0)));
        assert!(!spring.moving());
        spring.aim(Some((300.0, 420.0)), true, true);
        let frames = run(&mut spring, 1.5, &body);
        // Stretched on the way: wider than either pill.
        assert!(frames.iter().any(|(l, r)| r - l > 150.0));
        // Once there it swings back and on round the pill, never as far as the next one.
        let there = frames.iter().position(|f| f.1 > 415.0).unwrap();
        let (least, most) = frames[there..].iter().fold((f32::MAX, f32::MIN), |(a, b), f| (a.min(f.1), b.max(f.1)));
        assert!(least < 418.0 && most > 420.5 && most < 420.0 + 0.6 * 108.0, "{least} {most}");
        assert_eq!(frames.last(), Some(&(300.0, 420.0)));
        assert!(!spring.moving());
        // Every frame finite, in order, and close to the one before.
        for pair in frames.windows(2) {
            assert!(pair[1].0.is_finite() && pair[1].1 > pair[1].0);
            assert!((pair[1].1 - pair[0].1).abs() < 60.0);
        }
    }

    #[test]
    fn a_pill_that_only_moves_carries_the_tab_without_a_kick() {
        let body = Body::default();
        let mut spring = TabSpring::default();
        spring.aim(Some((100.0, 200.0)), true, true);
        spring.aim(Some((130.0, 230.0)), false, true);
        assert!(!spring.moving());
        assert_eq!(spring.drawn(&body, 36.0, 20.0, (0.0, 1000.0)), Some((130.0, 230.0)));
        // Another row: straight there, but it still rings.
        spring.aim(Some((400.0, 500.0)), true, false);
        assert!(spring.moving());
        let frames = run(&mut spring, 1.5, &body);
        assert!(frames.iter().all(|(l, r)| (l - 400.0).abs() < 25.0 && (r - 500.0).abs() < 25.0));
        assert_eq!(frames.last(), Some(&(400.0, 500.0)));
    }

    #[test]
    fn no_overshoot_or_squash_only_slides_and_stays_in_bounds() {
        let body = Body { overshoot: 0.0, squash: 0.0, ..Body::default() };
        let mut spring = TabSpring::default();
        spring.aim(Some((100.0, 200.0)), true, true);
        spring.aim(Some((880.0, 990.0)), true, true);
        let frames = run(&mut spring, 1.0, &body);
        assert!(frames.iter().all(|(l, r)| *l >= 99.9 && *r <= 990.01));
        let lively = Body { overshoot: 1.0, squash: 1.0, ..Body::default() };
        spring.aim(Some((100.0, 200.0)), true, true);
        spring.aim(Some((880.0, 995.0)), true, true);
        assert!(run(&mut spring, 1.0, &lively).iter().all(|(l, r)| *l >= 0.0 && *r <= 1000.01));
    }

    #[test]
    fn the_liquid_swings_a_moving_tab_but_never_wakes_one_at_rest_with_its_drift() {
        let body = Body::default();
        let mut spring = TabSpring::default();
        spring.aim(Some((100.0, 200.0)), false, true);
        // At rest, the liquid's restless drift leaves it be.
        for _ in 0..120 {
            spring.liquid(0.3, 0.2, 1.0 / 60.0, &body, 30.0);
            spring.step(1.0 / 60.0, &body);
        }
        assert!(!spring.moving());
        // Sloshing hard along the row, it throws the tab that way, never past a swing.
        spring.aim(Some((300.0, 400.0)), true, true);
        let mut most: f32 = 0.0;
        for _ in 0..30 {
            spring.liquid(40.0, 0.0, 1.0 / 60.0, &body, 30.0);
            spring.step(1.0 / 60.0, &body);
            most = most.max(spring.swing.0.abs());
        }
        assert!(spring.swing.0 > 0.0 || spring.swing.1 > 0.0);
        assert!(most <= 1.0 + PUSH_TOP);
        // None pushes nothing.
        let mut still = TabSpring::default();
        still.aim(Some((100.0, 200.0)), false, true);
        still.liquid(40.0, 40.0, 1.0 / 60.0, &Body { liquid: 0.0, ..body }, 30.0);
        assert!(!still.moving());
    }
}
