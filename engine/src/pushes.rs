//! 🟦 Pushes: what an app does to its liquid, turned into what the engine reads, in one unit.
//!
//! An app gives everything in its own px (DIPs, CSS px) and seconds: the shape moving, a finger
//! (or the mouse) on the liquid, a tab switch, a typed character, a burst, being kept stirred.
//! [`Pushes::step`] turns them into the liquid's input ([`FluidInput`]: px, as swipely's) and the
//! surface liquid's ([`Slosh`]: surface sizes a second), and [`Pushes::measured`] turns what the
//! liquid measured ([`FluidOutput`]: ripples a second) back into the surface liquid's [`Grid`].
//! One surface size is `r` px, [`UNIT`]: a size of its own, so Feature size changes no push (Olex
//! 2026-12-24: the "engine should not change one parameter silently depending on other"). The
//! surface pattern is drawn at its own size and changes none of this.
//!
//! Oryx's window and Goo lab's shape feel their own moving through a critically damped follower
//! ([`FEEL`]): the liquid feels where the shape was a moment ago catching up, so a drag sloshes
//! it and a stop rolls it back. Swipely's dot gives its own body's speed and speeding up instead
//! ([`Pushes::step`]'s `body`).

use std::collections::VecDeque;

use crate::fluid::{FluidInput, FluidOutput, SurfaceMotion};
use crate::slosh::{Grid, Slosh, SloshStep};

/// How fast the felt place follows where the shape is shown, radians a second (critically damped).
pub const FEEL: f32 = 30.0;
/// What the pushes are measured in, px: a push so many of these a second is as hard whatever the
/// grid and Feature size are.
pub const UNIT: f32 = 14.0;
/// A tab switch's kick, [`UNIT`]s a second over a 60th, and the share of it the landing throws back.
pub const KICK: f32 = 600.0;
pub const LAND: f32 = 0.6;
/// A typed character pushes the liquid at the caret this fast, [`UNIT`]s a second, for this long
/// (seconds, whatever the rate): a short jet that rolls up into a pair of swirls. At most two
/// characters' pushes wait, so it never runs on after the typing stops.
pub const TYPE_PUSH: f32 = 60.0;
pub const TYPE_TIME: f32 = 1.0 / 30.0;
/// How hard a burst (the launcher opening) stirs the liquid: random swirls all through it (a hard
/// jolt is 1).
pub const OPEN_BURST: f32 = 0.6;
/// How much drift being kept stirred adds at 1 (an answer being written).
pub const STIR_DRIFT: f32 = 2.0;

/// A finger (or the mouse) on the liquid: where, px from the shape's middle, and how fast, px a
/// second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Finger {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
}

/// The app's settings for one step.
#[derive(Clone, Copy, Debug)]
pub struct Feel {
    /// One [`UNIT`] on the screen, px.
    pub r: f32,
    /// Slosh when moved: how much of the shape's moving the liquid feels (0..3).
    pub carry: f32,
    /// Swirls when moved: random swirls all through the liquid while it moves (0..3).
    pub move_swirls: f32,
    /// How hard each typed character pushes (1 as made).
    pub typing: f32,
    /// How much something keeps it stirred now (0..1).
    pub stirred: f32,
}

impl Default for Feel {
    fn default() -> Self {
        Feel {
            r: UNIT,
            carry: 1.5,
            move_swirls: 0.0,
            typing: 1.0,
            stirred: 0.0,
        }
    }
}

/// A body that moves by itself (swipely's dot): its speed, px a second, and its speeding up in
/// ticks (px a second over a 60th each, as [`FluidInput::tick_ax`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct Body<'a> {
    pub vx: f32,
    pub vy: f32,
    pub ticks: &'a [(f32, f32)],
}

/// What's waiting to push the liquid, and the shape's felt motion.
#[derive(Clone, Debug, Default)]
pub struct Pushes {
    /// How far the felt place still has to go, px, and its speed, px a second.
    lag: (f32, f32),
    vel: (f32, f32),
    kicks: VecDeque<(f32, f32)>,
    typed: VecDeque<((f32, f32), bool)>,
    burst: bool,
    /// Tab switches so far (the surface liquid swirls on each).
    pub switches: i64,
}

impl Pushes {
    /// The shape shown moved by (`dx`, `dy`) px: the liquid feels it as its felt place catches up.
    pub fn moved(&mut self, dx: f32, dy: f32) {
        self.lag = (self.lag.0 + dx, self.lag.1 + dy);
    }

    /// How far the felt place still has to go, px (the shape's moving not yet felt).
    pub fn lag(&self) -> (f32, f32) {
        self.lag
    }

    /// A tab switch: the liquid thrown along x (`forward` to the right) `strength` hard (1 as
    /// made), and landing three steps later.
    pub fn switched(&mut self, forward: bool, strength: f32) {
        self.kick((if forward { 1.0 } else { -1.0 }, 0.0), strength);
    }

    /// A switch's kick along `way` (a unit vector, screen axes), `strength` hard (1 as made), and
    /// its landing three steps later (a shape let go and springing back throws it so).
    pub fn kick(&mut self, way: (f32, f32), strength: f32) {
        self.switches += 1;
        let k = KICK * strength;
        let (x, y) = (way.0 * k, way.1 * k);
        self.kicks
            .extend([(x, y), (0.0, 0.0), (0.0, 0.0), (-x * LAND, -y * LAND)]);
    }

    /// A character typed (`added`) or taken away at `at` (the caret, px from the shape's middle):
    /// it pushes the liquid there for [`TYPE_TIME`], out and up as the text goes, back in as it's
    /// taken away. `rate`: the liquid's steps a second.
    pub fn typed(&mut self, at: (f32, f32), added: bool, rate: f32) {
        let steps = ((TYPE_TIME * rate.clamp(15.0, 480.0)).round() as usize).max(1);
        let most = 2 * steps;
        while self.typed.len() + steps > most && !self.typed.is_empty() {
            self.typed.pop_front();
        }
        self.typed.extend(std::iter::repeat_n((at, added), steps));
    }

    /// One burst of random swirls all through the liquid (the launcher opening).
    pub fn burst(&mut self) {
        self.burst = true;
    }

    /// One step of `dt` seconds: the pushes waiting and the shape's moving (or `body`'s, for a
    /// body that moves by itself) handed to the surface liquid `slosh` and to the liquid's input
    /// `i`, with `finger` on it (px from the shape's middle; `None`: none). `motion` is the
    /// liquid's surface motion this step; being kept stirred adds to its drift. Sets `i`'s ticks,
    /// body speed, finger, drift, moving and burst; the app sets `i.cx`, `i.cy` (px) first, and the rest.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        dt: f32,
        feel: &Feel,
        body: Option<Body>,
        finger: Option<Finger>,
        motion: &mut SurfaceMotion,
        slosh: &mut Slosh,
        grid: &Grid,
        i: &mut FluidInput,
    ) {
        let r = feel.r.max(1.0);
        motion.drift += STIR_DRIFT * feel.stirred.clamp(0.0, 1.0);
        i.tick_n = 0;
        let vel = match body {
            Some(b) => {
                for &(ax, ay) in b.ticks {
                    add_tick(i, ax, ay);
                }
                (b.vx, b.vy)
            }
            None => self.felt(dt, feel, i),
        };
        // A switch's kick is a tick of its own, and always swirls the liquid.
        let mut kicked = false;
        if let Some((kx, ky)) = self.kicks.pop_front() {
            kicked = kx != 0.0 || ky != 0.0;
            add_tick(i, kx * r, ky * r);
        }
        // A typed character: a push at the caret, as a finger's (unless a finger is on it).
        let typed = self.typed.pop_front();
        let finger = finger.or_else(|| {
            typed.map(|((x, y), added)| {
                let way = if added { 1.0 } else { -1.0 };
                let k = TYPE_PUSH * feel.typing.max(0.0) * r;
                Finger {
                    x,
                    y,
                    vx: way * k * 0.6 + vel.0,
                    vy: -way * k * 0.8 + vel.1,
                }
            })
        });
        // The surface liquid: the shape's and the finger's speed in surface sizes a
        // second, and what the grid measured.
        let (fx, fy) = finger.map_or((0.0, 0.0), |f| (f.vx / r, f.vy / r));
        slosh.step(&SloshStep {
            motion: *motion,
            body_vx: vel.0 / r,
            body_vy: vel.1 / r,
            finger_vx: fx,
            finger_vy: fy,
            switches: self.switches,
            dt_ms: dt * 1000.0,
            with_noise: true,
            grid: Some(*grid),
            flat: 0.0,
            angle: 0.0,
        });
        i.drift_x = slosh.drift_x;
        i.drift_y = slosh.drift_y;
        i.drift_way = slosh.drift_way;
        i.body_vx = vel.0;
        i.body_vy = vel.1;
        i.dt = dt;
        match finger {
            Some(f) => {
                i.finger_x = i.cx + f.x;
                i.finger_y = i.cy + f.y;
                i.finger_vx = f.vx;
                i.finger_vy = f.vy;
            }
            None => {
                i.finger_x = f32::NAN;
                i.finger_y = f32::NAN;
                i.finger_vx = 0.0;
                i.finger_vy = 0.0;
            }
        }
        // Moving the shape: real sloshing as strong as Slosh when moved asks, the random swirls as
        // much as Swirls when moved asks (at least some on a kick), and a burst waiting.
        i.move_slosh = feel.carry.clamp(0.0, 3.0);
        let swirls = feel.move_swirls.max(0.0);
        i.move_swirls = if kicked { swirls.max(1.0) } else { swirls };
        i.swirl_burst = if std::mem::take(&mut self.burst) {
            OPEN_BURST
        } else {
            0.0
        };
        i.want_push = true;
    }

    /// The felt place following where the shape is shown, and the tick of its speeding up; the
    /// speed it hands the liquid.
    fn felt(&mut self, dt: f32, feel: &Feel, i: &mut FluidInput) -> (f32, f32) {
        // The felt place follows where the shape is shown, critically damped, in sub-steps
        // short enough to stay stable; the liquid feels their mean speeding up, as the
        // engine's ticks (a 60th of a second each: this step's is that much of it).
        let n = (dt * FEEL / 0.25).ceil().max(1.0) as usize;
        let h = dt / n as f32;
        let v0 = self.vel;
        for _ in 0..n {
            let pull = self.lag;
            let acc = (
                FEEL * FEEL * pull.0 - 2.0 * FEEL * self.vel.0,
                FEEL * FEEL * pull.1 - 2.0 * FEEL * self.vel.1,
            );
            self.vel = (self.vel.0 + acc.0 * h, self.vel.1 + acc.1 * h);
            self.lag = (pull.0 - self.vel.0 * h, pull.1 - self.vel.1 * h);
        }
        let dt = dt.max(1e-6);
        let share = dt * 60.0;
        add_tick(
            i,
            (self.vel.0 - v0.0) / dt * share,
            (self.vel.1 - v0.1) / dt * share,
        );
        (self.vel.0 * feel.carry, self.vel.1 * feel.carry)
    }

    /// What the liquid measured this step, as the surface liquid reads it: its flow in surface
    /// sizes a second (ripples a second already) and its mean speed squared.
    pub fn measured(out: &FluidOutput) -> Grid {
        Grid {
            on: true,
            flow_x: out.core_x,
            flow_y: out.core_y,
            spin: out.swirl,
            kinetic: out.kinetic,
        }
    }
}

/// A tick of the box speeding up (`ax`, `ay`) for the liquid, while there's room for one.
fn add_tick(i: &mut FluidInput, ax: f32, ay: f32) {
    if i.tick_n < FluidInput::TICKS && (ax != 0.0 || ay != 0.0) {
        i.tick_ax[i.tick_n] = ax;
        i.tick_ay[i.tick_n] = ay;
        i.tick_n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::LiquidPhysics;

    fn run(p: &mut Pushes, steps: usize, finger: Option<Finger>) -> (Slosh, FluidInput) {
        let mut slosh = Slosh::new(11);
        let mut i = FluidInput {
            r: 14.0,
            cx: 100.0,
            cy: 50.0,
            ..FluidInput::default()
        };
        let feel = Feel::default();
        for _ in 0..steps {
            let lp = LiquidPhysics {
                slip: 100,
                ..LiquidPhysics::default()
            };
            let mut m = lp.motion(0.4, 0.32);
            p.step(
                1.0 / 120.0,
                &feel,
                None,
                finger,
                &mut m,
                &mut slosh,
                &Grid::default(),
                &mut i,
            );
        }
        (slosh, i)
    }

    #[test]
    fn a_moved_shape_is_felt_and_caught_up() {
        let mut p = Pushes::default();
        p.moved(40.0, 0.0);
        let (s, i) = run(&mut p, 6, None);
        assert!(s.energy > 0.05, "the slosh woke: {}", s.energy);
        assert!(i.body_vx > 0.0);
        let _ = run(&mut p, 240, None);
        assert!(p.lag().0.abs() < 0.5, "caught up: {:?}", p.lag());
    }

    #[test]
    fn typing_pushes_at_the_caret_for_its_time_then_stops() {
        let mut p = Pushes::default();
        p.typed((30.0, 0.0), true, 120.0);
        let (_, i) = run(&mut p, 1, None);
        assert_eq!((i.finger_x, i.finger_y), (130.0, 50.0));
        assert!(i.finger_vx > 0.0 && i.finger_vy < 0.0);
        let (_, i) = run(&mut p, 4, None);
        assert!(i.finger_x.is_nan(), "a push lasts TYPE_TIME");
    }

    #[test]
    fn a_switch_kicks_then_lands_and_a_burst_is_given_once() {
        let mut p = Pushes::default();
        p.switched(true, 1.0);
        p.burst();
        let (_, i) = run(&mut p, 1, None);
        assert_eq!(i.tick_n, 1);
        assert!(i.tick_ax[0] > 0.0);
        assert_eq!(i.swirl_burst, OPEN_BURST);
        assert!(i.move_swirls >= 1.0, "a kick swirls");
        let (_, i) = run(&mut p, 3, None);
        assert!(i.tick_ax[0] < 0.0, "the landing throws it back");
        assert_eq!(i.swirl_burst, 0.0);
    }

    #[test]
    fn the_finger_is_handed_over_from_the_middle() {
        let mut p = Pushes::default();
        let f = Finger {
            x: -20.0,
            y: 5.0,
            vx: 300.0,
            vy: 0.0,
        };
        let (_, i) = run(&mut p, 10, Some(f));
        assert_eq!((i.finger_x, i.finger_y, i.finger_vx), (80.0, 55.0, 300.0));
    }
}
