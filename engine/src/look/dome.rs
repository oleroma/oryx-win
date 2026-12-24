//! The goo's dome over any outline: how high its skin stands, as a real membrane does, held at the
//! outline and pushed up evenly from below (Poisson's equation, `lap h = -1`). Over a circle that is
//! `1 - q^2`, whose root is the round drop the look always drew. Over any other shape it is smooth
//! everywhere, where the distance to the nearest edge folds along the shape's middle lines (a
//! square's diagonals), and every light read that fold as a crease: a faint cross.
//!
//! An app makes the map once for a shape ([`map`], a few milliseconds) and its shader reads it with
//! the look's `domeHeight` and `domeDepth` (goo.look). The outline itself stays the shape's distance.

/// The lowest height a map holds: it goes on falling past the outline, so a pixel between two
/// cells finds the outline between them. The look's `DOME_LOW`.
pub const LOW: f32 = 0.25;
/// The cells across half the smaller side of the domes made here ([`of_box`]). The look's `DOME_CELLS`.
pub const CELLS: f32 = 40.0;
/// The cells round a box, past its outline.
const MARGIN: usize = 3;
/// The nearest a cell counts to the outline, of a cell: nearer, its pull on the cell has no bound.
const NEAREST: f32 = 0.02;
/// The solving stops when no cell moves by more than this share of the dome's height
/// (at most its widest reach squared) in a sweep.
const SETTLED: f32 = 1e-5;
const MOST_SWEEPS: usize = 4000;

/// A cell inside the outline: its place, and what each neighbour (left, right, up, down) counts
/// for, 0 where the outline lies between them (the membrane is held at 0 there).
struct Cell {
    at: usize,
    pull: [f32; 4],
    push: f32,
}

/// How high the membrane stands at each of `w` by `h` cells, 1 at its highest, 0 on the outline and
/// falling to [`-LOW`](LOW) past it. `sd` is the shape's signed distance at each cell's middle
/// (negative inside), in cells. The shape must lie inside the grid.
pub fn heights(sd: &[f32], w: usize, h: usize) -> Vec<f32> {
    assert_eq!(sd.len(), w * h, "a distance for every cell");
    let inside = |i: usize| sd[i] < 0.0;
    // Red and black cells by turns, each moved past its neighbours' mean (over-relaxation).
    let mut cells: [Vec<Cell>; 2] = [Vec::new(), Vec::new()];
    let mut widest = 1.0f32;
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let at = y * w + x;
            if !inside(at) {
                continue;
            }
            widest = widest.max(-sd[at]);
            // How far the neighbour or the outline before it is, in cells.
            let arm = |n: usize| match inside(n) {
                true => 1.0,
                false => (sd[at] / (sd[at] - sd[n])).max(NEAREST),
            };
            let near = [at - 1, at + 1, at - w, at + w];
            let arms = near.map(arm);
            let share = |k: usize| 2.0 / (arms[k] * (arms[k] + arms[k ^ 1]));
            let all: f32 = (0..4).map(share).sum();
            let pull = std::array::from_fn(|k| if inside(near[k]) { share(k) / all } else { 0.0 });
            cells[(x + y) % 2].push(Cell {
                at,
                pull,
                push: 1.0 / all,
            });
        }
    }
    let mut u = vec![0.0f32; w * h];
    // Starts as a round drop's, near the answer.
    for c in cells.iter().flatten() {
        let d = -sd[c.at];
        u[c.at] = 0.5 * d * (2.0 * widest - d).max(0.0) * 0.5;
    }
    let over = 2.0 / (1.0 + std::f32::consts::PI / (2.0 * widest + 1.0));
    for _ in 0..MOST_SWEEPS {
        let mut most = 0.0f32;
        for colour in &cells {
            for c in colour {
                let i = c.at;
                let near = c.pull[0] * u[i - 1]
                    + c.pull[1] * u[i + 1]
                    + c.pull[2] * u[i - w]
                    + c.pull[3] * u[i + w];
                let by = over * (near + c.push - u[i]);
                u[i] += by;
                most = most.max(by.abs());
            }
        }
        if most <= SETTLED * widest * widest {
            break;
        }
    }
    let top = u.iter().fold(0.0, |a: f32, &b| a.max(b));
    if top > 0.0 {
        u.iter_mut().for_each(|v| *v /= top);
    }
    fall_past(&mut u, sd, w, h);
    u
}

/// Goes on past the outline as steeply as the membrane meets it, two cells out; [`LOW`] below beyond.
fn fall_past(u: &mut [f32], sd: &[f32], w: usize, h: usize) {
    // How steep it is at each cell known so far, 0 not known.
    let mut steep: Vec<f32> = (0..w * h)
        .map(|i| if sd[i] < 0.0 { u[i] / -sd[i] } else { 0.0 })
        .collect();
    for _ in 0..2 {
        let was = steep.clone();
        for i in (0..w * h).filter(|&i| was[i] == 0.0) {
            let (x, y) = (i % w, i / w);
            let (mut sum, mut n) = (0.0, 0);
            for b in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for a in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    if was[b * w + a] > 0.0 {
                        sum += was[b * w + a];
                        n += 1;
                    }
                }
            }
            if n > 0 {
                steep[i] = sum / n as f32;
            }
        }
    }
    for i in (0..w * h).filter(|&i| sd[i] >= 0.0) {
        u[i] = match steep[i] {
            0.0 => -LOW,
            s => (-sd[i] * s).max(-LOW),
        };
    }
}

/// [`heights`] as RGBA bytes for a texture read smoothly between its cells: 16 bits, high in red
/// and low in green.
pub fn map(sd: &[f32], w: usize, h: usize) -> Vec<u8> {
    heights(sd, w, h)
        .iter()
        .flat_map(|v| {
            let n = ((v + LOW) / (1.0 + LOW) * 65535.0)
                .round()
                .clamp(0.0, 65535.0) as u16;
            [(n >> 8) as u8, (n & 255) as u8, 0, 255]
        })
        .collect()
}

/// The dome of a box `hx` by `hy` each way from its middle, its corners `round` (any unit), its
/// middle in the middle of the map: the width, the height and the bytes ([`map`]), [`CELLS`] cells
/// to half its smaller side.
pub fn of_box(hx: f32, hy: f32, round: f32) -> (usize, usize, Vec<u8>) {
    let k = CELLS / hx.min(hy).max(1e-3);
    let shape = crate::blocks::shape::Shape::Box {
        hx: hx * k,
        hy: hy * k,
        round: round * k,
    };
    let cells = |half: f32| 2 * ((half * k).ceil() as usize + MARGIN);
    let (w, h) = (cells(hx), cells(hy));
    let mid = |n: usize, of: usize| n as f32 + 0.5 - 0.5 * of as f32;
    let sd: Vec<f32> = (0..w * h)
        .map(|i| shape.sd(mid(i % w, w), mid(i / w, h)))
        .collect();
    (w, h, map(&sd, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn over(sd: impl Fn(f32, f32) -> f32, n: usize) -> Vec<f32> {
        let mid = |i: usize| i as f32 + 0.5 - 0.5 * n as f32;
        let sd: Vec<f32> = (0..n * n).map(|i| sd(mid(i % n), mid(i / n))).collect();
        heights(&sd, n, n)
    }

    #[test]
    fn a_circles_dome_is_the_round_drop() {
        let u = over(|x, y| x.hypot(y) - 40.0, 90);
        for (i, v) in u.iter().enumerate() {
            let (x, y) = ((i % 90) as f32 - 44.5, (i / 90) as f32 - 44.5);
            let q2 = (x * x + y * y) / 1600.0;
            if q2 < 1.05 {
                assert!(
                    (v - (1.0 - q2)).abs() < 2e-3,
                    "({x}, {y}): {v} for {}",
                    1.0 - q2
                );
            }
        }
    }

    #[test]
    fn a_long_box_is_an_even_arch_along_its_middle() {
        let (w, h, px) = of_box(340.0, 28.0, 14.0);
        let at = |x: usize, y: usize| {
            let p = &px[(y * w + x) * 4..];
            (p[0] as f32 * 256.0 + p[1] as f32) / 65535.0 * (1.0 + LOW) - LOW
        };
        for y in MARGIN..h - MARGIN {
            let q = (y as f32 + 0.5 - 0.5 * h as f32) / CELLS;
            assert!((at(w / 2, y) - (1.0 - q * q)).abs() < 3e-3);
            assert!((at(w / 2, y) - at(w / 3, y)).abs() < 3e-3);
        }
    }
}
