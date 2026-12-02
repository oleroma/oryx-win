//! 🟥 Drift: a slow wander that never stops, so still liquid never looks frozen. Each step it pokes
//! somewhere new (golden-angle apart, out to 0.8 `size` from the middle), across the flow's way; in a
//! shape wider than the dot it pokes from one wandering seed for each dot-sized tile of it.

use crate::blocks::field::Liquid;
use crate::blocks::grid::{Domain, Grid};
use crate::blocks::push::splat;
use crate::jm;

/// The drift's settings and its count of pokes so far.
#[derive(Clone, Debug)]
pub struct Drift {
    /// The dot's radius in the grid's units: how far a poke wanders and how wide it is.
    pub size: f32,
    /// How hard each poke pushes, at one step of `ref_step` seconds.
    pub strength: f32,
    /// The step the strength is set for, seconds; longer steps poke softer.
    pub ref_step: f32,
    /// Pokes so far (where the next one lands).
    pub jiggles: i32,
    /// In a shape wider than the dot: where each wandering poke is (x, y), which way it is heading
    /// and which way it swirls (±1).
    pub seeds: Vec<[f32; 4]>,
}

/// How fast a shape's wandering pokes move, in the dot's radii a second (times 0.5..1.5 each step),
/// how much they turn at random (radians over a second, as a random walk), and how often each
/// starts swirling the other way (a second).
const WANDER: f32 = 1.5;
const WANDER_TURN: f32 = 3.0;
const FLIP: f32 = 0.25;
const PI: f32 = std::f32::consts::PI;

/// Moves each seed on by `step` seconds (step count `tick`): wandering, bouncing off a box
/// `half_x` by `half_y` radii each way, now and then turning its swirl the other way.
pub fn wander(seeds: &mut [[f32; 4]], half_x: f32, half_y: f32, size: f32, step: f32, tick: u32) {
    for (n, seed) in seeds.iter_mut().enumerate() {
        let k = (n as u32).wrapping_mul(7919) ^ tick.wrapping_mul(104_729);
        seed[2] += (hash(k, 4) - 0.5) * WANDER_TURN * jm::sqrt(step);
        let speed = WANDER * size * (0.5 + hash(k, 5));
        seed[0] += jm::cos(seed[2]) * speed * step;
        seed[1] += jm::sin(seed[2]) * speed * step;
        if seed[0].abs() > half_x {
            seed[0] = seed[0].signum() * half_x;
            seed[2] = PI - seed[2];
        }
        if seed[1].abs() > half_y {
            seed[1] = seed[1].signum() * half_y;
            seed[2] = -seed[2];
        }
        if hash(k, 6) < FLIP * step {
            seed[3] = -seed[3];
        }
    }
}

/// A number 0..1 from `k` and `salt`, the same every time (a small integer hash).
fn hash(k: u32, salt: u32) -> f32 {
    let mut x = k ^ salt.wrapping_mul(0x9E37_79B9);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

impl Drift {
    /// One step's poke, pushing across (`dx`, `dy`), `way` turning where it lands, added to the flow
    /// over `dt` seconds. `domain` is the shape when it isn't the dot.
    pub fn run(
        &mut self,
        g: &Grid,
        l: &mut Liquid,
        domain: Option<&Domain>,
        dx: f32,
        dy: f32,
        way: f32,
        dt: f32,
    ) {
        self.jiggles += 1;
        let a = way + self.jiggles as f32 * 2.3999631;
        let d = jm::sqrt(self.jiggles as f32 * 0.618034 % 1.0) * 0.8 * self.size;
        let jig = self.strength / jm::sqrt(jm::max(dt / self.ref_step, 1.0));
        l.u0.fill(0.0);
        l.v0.fill(0.0);
        match domain {
            // A shape wider than the dot: the dot's drift in each dot-sized tile of it, so
            // the whole of it wanders as the dot's liquid does, never still.
            // A shape wider than the dot: as many pokes as it has dot-sized tiles, each from a seed
            // that wanders all over the shape on its own (turning a little at random, bouncing off
            // the box's sides, now and then swirling the other way), so the swirls start somewhere
            // new all the time instead of round the same spots.
            Some(dm) => {
                let tile = 2.0 * self.size;
                let nx = (jm::ceil(2.0 * dm.half_x / tile) as i32).clamp(1, 64);
                let ny = (jm::ceil(2.0 * dm.half_y / tile) as i32).clamp(1, 64);
                let count = (nx * ny) as usize;
                if self.seeds.len() != count {
                    self.seeds = (0..count)
                        .map(|n| {
                            let k = n as u32;
                            [
                                (hash(k, 1) * 2.0 - 1.0) * dm.half_x,
                                (hash(k, 2) * 2.0 - 1.0) * dm.half_y,
                                hash(k, 3) * 2.0 * PI,
                                if n % 2 == 0 { 1.0 } else { -1.0 },
                            ]
                        })
                        .collect();
                }
                let step = jm::min(dt, 0.1);
                let tick = self.jiggles as u32;
                wander(&mut self.seeds, dm.half_x, dm.half_y, self.size, step, tick);
                for (n, seed) in self.seeds.iter().enumerate() {
                    let k = (n as u32).wrapping_mul(7919) ^ tick.wrapping_mul(104_729);
                    if dm.at(seed[0], seed[1]) > 0.0 {
                        continue;
                    }
                    let push = jig * seed[3] * (0.6 + 0.8 * hash(k, 7));
                    splat::poke(
                        g,
                        &mut l.u0,
                        &mut l.v0,
                        seed[0],
                        seed[1],
                        0.4 * self.size,
                        -dy * push,
                        dx * push,
                    );
                }
            }
            None => splat::poke(
                g,
                &mut l.u0,
                &mut l.v0,
                jm::cos(a) * d,
                jm::sin(a) * d,
                0.4 * self.size,
                -dy * jig,
                dx * jig,
            ),
        }
        for k in 0..g.w * g.wy {
            l.u[k] += l.u0[k] * dt;
            l.v[k] += l.v0[k] * dt;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_wander_all_over_the_box_and_stay_in_it() {
        let (hx, hy) = (8.0, 1.0);
        let mut seeds: Vec<[f32; 4]> = (0..16)
            .map(|n| [-7.5 + n as f32, 0.0, n as f32, 1.0])
            .collect();
        let start = seeds.clone();
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        let mut flips = 0;
        for t in 0..60 * 20 {
            let was: Vec<f32> = seeds.iter().map(|s| s[3]).collect();
            wander(&mut seeds, hx, hy, 1.0, 1.0 / 60.0, t);
            for (s, w) in seeds.iter().zip(was) {
                assert!(s[0].abs() <= hx && s[1].abs() <= hy);
                if s[3] != w {
                    flips += 1;
                }
            }
            lo = lo.min(seeds[0][0]);
            hi = hi.max(seeds[0][0]);
        }
        // In 20 s each seed has gone a long way from where it began, and they turn now and then.
        let moved = seeds
            .iter()
            .zip(&start)
            .filter(|(a, b)| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() > 0.5)
            .count();
        assert!(moved >= 12, "{moved}");
        assert!(hi - lo > 3.0, "{lo} {hi}");
        assert!(flips > 16 * 20 / 8 && flips < 16 * 20, "{flips}");
    }
}
