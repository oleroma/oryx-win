//! 🟥 Friction: the liquid as a real layer. The glass under it holds it back (3 × viscosity /
//! depth², [`Friction::drag`]), and its own viscosity evens the flow out between neighbours
//! ([`Friction::viscosity`]). A liquid that thickens or thins when stirred does both by how hard
//! it is sheared (Carreau: times (1 + (τ × shear rate)²)^((n − 1) / 2)), the shear through its
//! depth being 3 |v| / depth at the glass. The graphics chip's liquid has the same law
//! (`gpu/solver.wgsl`'s `sim_held_by` and `sim_thick_by`).

use crate::blocks::field::Liquid;
use crate::blocks::grid::Grid;

/// The layer's friction, in the grid's units (radii, seconds).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Friction {
    /// How fast the glass slows a plain layer, a second.
    pub drag: f32,
    /// Viscosity, radii² a second.
    pub viscosity: f32,
    /// Flow index n: 1 plain, more thickens when sheared, less thins.
    pub flow_index: f32,
    /// 3 / the layer's depth, a radius⁻¹: times the speed, the shear rate at the glass.
    pub shear: f32,
    /// The time of a liquid that thickens or thins: it does so from a shear rate of 1 / this.
    pub shear_time: f32,
}

impl Friction {
    /// How many times thicker the liquid is where it runs at `speed2` (its speed squared).
    #[inline]
    fn thick(&self, speed2: f32) -> f32 {
        if self.flow_index == 1.0 {
            return 1.0;
        }
        let s = self.shear_time * self.shear;
        (1.0 + s * s * speed2).powf(0.5 * (self.flow_index - 1.0))
    }
}

/// Sweeps of the viscosity's solve: enough for a thin liquid, where it hardly couples the cells.
const SWEEPS: usize = 3;
/// And for a thick one (ν dt / h² of 1 and more), which evens out over many cells a step.
const SWEEPS_THICK: usize = 12;

/// One step of friction, taken for the end of the step so no liquid is too thick for it: the
/// glass's drag, v / (1 + drag dt), then the viscosity, (1 + Σa) v − Σ a v_neighbour = v as it
/// was (a = ν dt / h², the mean of the two cells' across each side; a wall takes no part, the
/// wall's own grip is `grip`'s).
pub fn friction(g: &Grid, l: &mut Liquid, f: &Friction, dt: f32) {
    let (nx, ny, w) = (g.nx, g.ny, g.w);
    if f.drag > 0.0 {
        for j in 1..=ny {
            for i in 1..=nx {
                let k = j * w + i;
                if g.solid[k] {
                    continue;
                }
                let (u, v) = (l.u[k], l.v[k]);
                let keep = 1.0 / (1.0 + f.drag * f.thick(u * u + v * v) * dt);
                l.u[k] = u * keep;
                l.v[k] = v * keep;
            }
        }
    }
    if f.viscosity <= 0.0 {
        return;
    }
    // How thick each cell is, as ν dt / h² (kept in `curl`), and the flow as it was.
    let a0 = f.viscosity * dt / (g.h * g.h);
    let mut most = 0f32;
    for j in 0..g.wy {
        for i in 0..w {
            let k = j * w + i;
            l.u_back[k] = l.u[k];
            l.v_back[k] = l.v[k];
            let open = i >= 1 && j >= 1 && i <= nx && j <= ny && !g.solid[k];
            l.curl[k] = if open {
                let a = a0 * f.thick(l.u[k] * l.u[k] + l.v[k] * l.v[k]);
                most = most.max(a);
                a
            } else {
                0.0
            };
        }
    }
    let sweeps = if most < 0.25 { SWEEPS } else { SWEEPS_THICK };
    for _ in 0..sweeps {
        for colour in 0..2 {
            for j in 1..=ny {
                for i in 1..=nx {
                    let k = j * w + i;
                    if (i + j) % 2 != colour || g.solid[k] {
                        continue;
                    }
                    let a = l.curl[k];
                    let (mut all, mut su, mut sv) = (0f32, 0f32, 0f32);
                    for n in [k - 1, k + 1, k - w, k + w] {
                        let b = l.curl[n];
                        if b > 0.0 {
                            let side = 0.5 * (a + b);
                            all += side;
                            su += side * l.u[n];
                            sv += side * l.v[n];
                        }
                    }
                    l.u[k] = (l.u_back[k] + su) / (1.0 + all);
                    l.v[k] = (l.v_back[k] + sv) / (1.0 + all);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn energy(l: &Liquid) -> f32 {
        l.u.iter().zip(&l.v).map(|(u, v)| u * u + v * v).sum()
    }

    fn stirred(n: usize) -> (Grid, Liquid) {
        let g = Grid::square(2.6, n, (n + 2) * (n + 2));
        let mut l = Liquid::new((n + 2) * (n + 2));
        for j in 1..=n {
            for i in 1..=n {
                // A checkerboard on top of an even flow: the finest eddies there are.
                let k = g.ix(i, j);
                l.u[k] = 1.0 + if (i + j) % 2 == 0 { 0.5 } else { -0.5 };
            }
        }
        (g, l)
    }

    const PLAIN: Friction = Friction {
        drag: 0.0,
        viscosity: 0.0,
        flow_index: 1.0,
        shear: 0.0,
        shear_time: 0.25,
    };

    #[test]
    fn drag_slows_the_flow_as_fast_as_it_says_and_harder_a_liquid_that_thickens() {
        let (g, mut l) = stirred(16);
        let was = l.u[g.ix(4, 4)];
        let f = Friction { drag: 2.0, ..PLAIN };
        friction(&g, &mut l, &f, 0.1);
        assert!((l.u[g.ix(4, 4)] - was / 1.2).abs() < 1e-6);
        let (_, mut thick) = stirred(16);
        let f = Friction {
            flow_index: 2.0,
            shear: 4.0,
            ..f
        };
        friction(&g, &mut thick, &f, 0.1);
        assert!(thick.u[g.ix(4, 4)] < l.u[g.ix(4, 4)]);
    }

    #[test]
    fn viscosity_evens_out_the_eddies_and_keeps_the_even_flow() {
        let (g, mut l) = stirred(16);
        let f = Friction {
            viscosity: 0.5,
            ..PLAIN
        };
        let before = energy(&l);
        for _ in 0..30 {
            friction(&g, &mut l, &f, 1.0 / 60.0);
        }
        let (a, b) = (l.u[g.ix(8, 8)], l.u[g.ix(9, 8)]);
        assert!((a - b).abs() < 0.05, "still uneven: {a} {b}");
        assert!((0.5 * (a + b) - 1.0).abs() < 0.02, "the even flow: {a} {b}");
        assert!(energy(&l) < before);
        // However thick, it never gains energy or blows up.
        let (g, mut l) = stirred(16);
        let f = Friction {
            viscosity: 500.0,
            ..PLAIN
        };
        let before = energy(&l);
        friction(&g, &mut l, &f, 1.0 / 60.0);
        assert!(energy(&l) <= before && l.u.iter().all(|u| u.is_finite()));
    }
}
