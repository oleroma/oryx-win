//! 🟥 Drift: a slow wander that never stops, so still liquid never looks frozen. Each step it pokes
//! somewhere new (golden-angle apart, out to 0.8 `size` from the middle), across the flow's way, and in a
//! shape wider than the dot it pokes every dot-sized tile of it, each its own way.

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
            Some(dm) => {
                let tile = 2.0 * self.size;
                let nx = (jm::ceil(2.0 * dm.half_x / tile) as i32).clamp(1, 64);
                let ny = (jm::ceil(2.0 * dm.half_y / tile) as i32).clamp(1, 64);
                let (tx, ty) = (2.0 * dm.half_x / nx as f32, 2.0 * dm.half_y / ny as f32);
                for n in 0..nx * ny {
                    let cx = -dm.half_x + ((n % nx) as f32 + 0.5) * tx;
                    let cy = -dm.half_y + ((n / nx) as f32 + 0.5) * ty;
                    // Each tile wanders its own way (golden-angle apart).
                    let b = a + n as f32 * 2.3999631;
                    let (x, y) = (
                        cx + jm::cos(b) * d * 0.5 * tx,
                        cy + jm::sin(b) * d * 0.5 * ty,
                    );
                    if dm.at(x, y) > 0.0 {
                        continue;
                    }
                    let turn = if n % 2 == 0 { 1.0 } else { -1.0 };
                    splat::poke(
                        g,
                        &mut l.u0,
                        &mut l.v0,
                        x,
                        y,
                        0.4 * self.size,
                        -dy * jig * turn,
                        dx * jig * turn,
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
