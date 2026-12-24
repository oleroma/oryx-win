//! Signed distance fields of pictures: how far each pixel lies from the edge of what a picture
//! covers, below 0 inside. The text's shallows are its letters grown, merged and shrunk back with
//! them (Olex 2026-12-16: "grow it and then shrink merged, so our mask can follow our letters
//! precisely"), worked out afresh for the whole text on every keystroke, fast enough not to slow
//! the typing.
//!
//! The edge runs straight across each square of four pixels between where the picture crosses
//! half cover (marching squares), so the distance grows smoothly along it with no stair of
//! pixels; each pixel finds its nearest piece of edge from its neighbours' in two sweeps
//! (Danielsson's 8SSEDT, here carrying the piece of edge rather than a point of it).

/// A piece of the edge: from (`x0`, `y0`) to (`x1`, `y1`), px.
#[derive(Clone, Copy)]
struct Piece {
    x0: f32,
    y0: f32,
    dx: f32,
    dy: f32,
    /// 1 / its length squared (0 for a point).
    inv: f32,
}

impl Piece {
    fn new((x0, y0): (f32, f32), (x1, y1): (f32, f32)) -> Piece {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let len = dx * dx + dy * dy;
        Piece {
            x0,
            y0,
            dx,
            dy,
            inv: if len > 0.0 { 1.0 / len } else { 0.0 },
        }
    }

    /// Its distance from (`x`, `y`), squared.
    fn d2(&self, x: f32, y: f32) -> f32 {
        #[cfg(test)]
        tests::MEASURED.with(|m| m.set(m.get() + 1));
        let (px, py) = (x - self.x0, y - self.y0);
        let t = ((px * self.dx + py * self.dy) * self.inv).clamp(0.0, 1.0);
        let (ex, ey) = (px - t * self.dx, py - t * self.dy);
        ex * ex + ey * ey
    }
}

/// No piece of edge near.
const NONE: u32 = u32::MAX;

/// How far each pixel of the `w` × `h` field `f` (rows downward, a pixel's middle at whole px)
/// lies from where `f` crosses 0, px: below 0 where `f` is; past `far` px, `far` (or `-far`).
/// Worked out in strips side by side, each on its own core, each reaching `far` px into its
/// neighbours' so that its own pixels' nearest edge is never past its reach.
pub fn signed(f: &[f32], w: usize, h: usize, far: f32) -> Vec<f32> {
    let n = w * h;
    let cores = std::thread::available_parallelism()
        .map_or(1, |c| c.get())
        .min(STRIPS);
    let halo = far.ceil() as usize + 2;
    let strip = w.div_ceil(cores).max(MIN_STRIP);
    if strip >= w || n < PARALLEL || f.len() < n {
        return signed_here(f, w, h, far);
    }
    let mut out = vec![0f32; n];
    let spans: Vec<(usize, usize)> = (0..w)
        .step_by(strip)
        .map(|x0| (x0, (x0 + strip).min(w)))
        .collect();
    let made: Vec<Vec<f32>> = std::thread::scope(|s| {
        let jobs: Vec<_> = spans
            .iter()
            .map(|&(x0, x1)| {
                s.spawn(move || {
                    let (a, b) = (x0.saturating_sub(halo), (x1 + halo).min(w));
                    let bw = b - a;
                    let mut part = Vec::with_capacity(bw * h);
                    for y in 0..h {
                        part.extend_from_slice(&f[y * w + a..y * w + b]);
                    }
                    signed_here(&part, bw, h, far)
                })
            })
            .collect();
        jobs.into_iter()
            .map(|j| j.join().unwrap_or_default())
            .collect()
    });
    for (&(x0, x1), part) in spans.iter().zip(&made) {
        let a = x0.saturating_sub(halo);
        let bw = (x1 + halo).min(w) - a;
        if part.len() < bw * h {
            return signed_here(f, w, h, far);
        }
        for y in 0..h {
            out[y * w + x0..y * w + x1].copy_from_slice(&part[y * bw + x0 - a..y * bw + x1 - a]);
        }
    }
    out
}

/// The most strips worked out at once, and the fewest px across one.
const STRIPS: usize = 4;
const MIN_STRIP: usize = 160;
/// Fields with fewer pixels than this are quicker on one core than started on several.
const PARALLEL: usize = 16_000;

/// [`signed`] on one core.
fn signed_here(f: &[f32], w: usize, h: usize, far: f32) -> Vec<f32> {
    let n = w * h;
    let mut out = vec![0f32; n];
    if w < 2 || h < 2 || f.len() < n {
        for (o, v) in out.iter_mut().zip(f) {
            *o = if *v < 0.0 { -far } else { far };
        }
        return out;
    }
    let mut pieces: Vec<Piece> = Vec::new();
    let mut near = vec![NONE; n];
    let mut d2 = vec![f32::MAX; n];
    // The edge, square by square, and each square's corners' nearest piece of it.
    for j in 0..h - 1 {
        for i in 0..w - 1 {
            let q = j * w + i;
            let v = [f[q], f[q + 1], f[q + w + 1], f[q + w]];
            let inside = v.map(|a| a < 0.0);
            if inside[0] == inside[1] && inside[1] == inside[2] && inside[2] == inside[3] {
                continue;
            }
            let c = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
            let mut cross = [(0f32, 0f32); 4];
            let mut k = 0;
            for e in 0..4 {
                let (a, b) = (v[e], v[(e + 1) % 4]);
                if inside[e] != inside[(e + 1) % 4] {
                    let t = a / (a - b);
                    let (p, q) = (c[e], c[(e + 1) % 4]);
                    cross[k] = (
                        p.0 as f32 + t * (q.0 as f32 - p.0 as f32),
                        p.1 as f32 + t * (q.1 as f32 - p.1 as f32),
                    );
                    k += 1;
                }
            }
            let first = pieces.len();
            match k {
                2 => pieces.push(Piece::new(cross[0], cross[1])),
                4 => {
                    // A saddle: the middle's side keeps its two corners joined.
                    let mid = v.iter().sum::<f32>() * 0.25;
                    if (mid < 0.0) == inside[0] {
                        pieces.push(Piece::new(cross[0], cross[3]));
                        pieces.push(Piece::new(cross[1], cross[2]));
                    } else {
                        pieces.push(Piece::new(cross[0], cross[1]));
                        pieces.push(Piece::new(cross[2], cross[3]));
                    }
                }
                _ => continue,
            }
            for &(x, y) in &c {
                let q = y * w + x;
                for (p, piece) in pieces.iter().enumerate().skip(first) {
                    let d = piece.d2(x as f32, y as f32);
                    if d < d2[q] {
                        d2[q] = d;
                        near[q] = p as u32;
                    }
                }
            }
        }
    }
    if pieces.is_empty() {
        for (o, v) in out.iter_mut().zip(f) {
            *o = if *v < 0.0 { -far } else { far };
        }
        return out;
    }
    sweep(&pieces, &mut near, &mut d2, w, h);
    for q in 0..n {
        let d = if near[q] == NONE {
            far
        } else {
            d2[q].sqrt().min(far)
        };
        out[q] = if f[q] < 0.0 { -d } else { d };
    }
    out
}

/// Each pixel takes its neighbours' nearest piece when that one is nearer to it: down and across
/// the rows, then back up.
fn sweep(pieces: &[Piece], near: &mut [u32], d2: &mut [f32], w: usize, h: usize) {
    #[inline(always)]
    fn take(
        pieces: &[Piece],
        near: &mut [u32],
        d2: &mut [f32],
        q: usize,
        from: usize,
        x: f32,
        y: f32,
    ) {
        let p = near[from];
        if p != NONE && p != near[q] {
            let d = pieces[p as usize].d2(x, y);
            if d < d2[q] {
                d2[q] = d;
                near[q] = p;
            }
        }
    }
    for y in 0..h {
        let fy = y as f32;
        let row = y * w;
        for x in 0..w {
            let (q, fx) = (row + x, x as f32);
            if x > 0 {
                take(pieces, near, d2, q, q - 1, fx, fy);
            }
            if y > 0 {
                take(pieces, near, d2, q, q - w, fx, fy);
                if x > 0 {
                    take(pieces, near, d2, q, q - w - 1, fx, fy);
                }
                if x + 1 < w {
                    take(pieces, near, d2, q, q - w + 1, fx, fy);
                }
            }
        }
        for x in (0..w - 1).rev() {
            take(pieces, near, d2, row + x, row + x + 1, x as f32, fy);
        }
    }
    for y in (0..h).rev() {
        let fy = y as f32;
        let row = y * w;
        for x in (0..w).rev() {
            let (q, fx) = (row + x, x as f32);
            if x + 1 < w {
                take(pieces, near, d2, q, q + 1, fx, fy);
            }
            if y + 1 < h {
                take(pieces, near, d2, q, q + w, fx, fy);
                if x + 1 < w {
                    take(pieces, near, d2, q, q + w + 1, fx, fy);
                }
                if x > 0 {
                    take(pieces, near, d2, q, q + w - 1, fx, fy);
                }
            }
        }
        for x in 1..w {
            take(pieces, near, d2, row + x, row + x - 1, x as f32, fy);
        }
    }
}

/// How far each pixel of the `w` × `h` cover picture (0..255, rows downward) lies from the edge
/// of the shape it covers (where it's at least half covered), that shape grown `grow` px, so its
/// strokes thicken and merge and the gaps and holes between them close, then shrunk `shrink` px:
/// as much as Grow gives the shape back with its holes closed, less leaves a margin round it.
/// Below 0 inside; only worked out to `reach` px out (past it, `reach`).
pub fn closed(cover: &[u8], w: usize, h: usize, grow: f32, shrink: f32, reach: f32) -> Vec<f32> {
    let n = w * h;
    let (grow, shrink) = (grow.max(0.0), shrink.max(0.0));
    let reach = reach.max(1.0);
    let mut out = vec![reach; n];
    if cover.len() < n {
        return out;
    }
    // Only round what's covered: the box holding it, as far out as anything can reach.
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for y in 0..h {
        let row = &cover[y * w..(y + 1) * w];
        if let (Some(a), Some(b)) = (
            row.iter().position(|&c| c > 0),
            row.iter().rposition(|&c| c > 0),
        ) {
            x0 = x0.min(a);
            x1 = x1.max(b);
            y0 = y0.min(y);
            y1 = y1.max(y);
        }
    }
    if x0 > x1 {
        return out;
    }
    let pad = (grow + reach).ceil() as usize + 2;
    let (bx0, by0) = (x0.saturating_sub(pad), y0.saturating_sub(pad));
    let (bx1, by1) = ((x1 + pad + 1).min(w), (y1 + pad + 1).min(h));
    let (bw, bh) = (bx1 - bx0, by1 - by0);
    let far = reach + grow + shrink + 2.0;
    let mut f = Vec::with_capacity(bw * bh);
    for y in by0..by1 {
        f.extend(
            cover[y * w + bx0..y * w + bx1]
                .iter()
                .map(|&c| 0.5 - c as f32 / 255.0),
        );
    }
    let mut d = signed(&f, bw, bh, far);
    if grow > 0.0 || shrink > 0.0 {
        // Grown: each a distance from the last shape's edge, moved out; then shrunk, moved in.
        // A distance is smooth, so these two are measured on a grid half as fine (a quarter
        // of the pixels) and read back between its spots: the letters' own edges came from
        // the full picture already.
        let (hw, hh) = (bw.div_ceil(2), bh.div_ceil(2));
        let at = |x: usize, y: usize| d[y.min(bh - 1) * bw + x.min(bw - 1)];
        let mut half: Vec<f32> = (0..hw * hh)
            .map(|k| {
                let (x, y) = (2 * (k % hw), 2 * (k / hw));
                0.125 * (at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1)) - 0.5 * grow
            })
            .collect();
        half = signed(&half, hw, hh, 0.5 * far);
        half.iter_mut().for_each(|v| *v += 0.5 * shrink);
        half = signed(&half, hw, hh, 0.5 * far);
        // Read back between the coarse grid's spots: where each column falls on it, once.
        let place = |k: usize, n: usize| {
            let f = ((k as f32 - 0.5) * 0.5).clamp(0.0, (n - 1) as f32);
            let i = (f as usize).min(n.saturating_sub(2));
            (i, (i + 1).min(n - 1), f - i as f32)
        };
        let cols: Vec<(usize, usize, f32)> = (0..bw).map(|x| place(x, hw)).collect();
        for y in 0..bh {
            let (j0, j1, ty) = place(y, hh);
            let (r0, r1) = (&half[j0 * hw..(j0 + 1) * hw], &half[j1 * hw..(j1 + 1) * hw]);
            for (o, &(i0, i1, tx)) in d[y * bw..(y + 1) * bw].iter_mut().zip(&cols) {
                let top = r0[i0] + (r0[i1] - r0[i0]) * tx;
                let low = r1[i0] + (r1[i1] - r1[i0]) * tx;
                *o = 2.0 * (top + (low - top) * ty);
            }
        }
    }
    for y in 0..bh {
        let row = &mut out[(by0 + y) * w + bx0..(by0 + y) * w + bx1];
        for (o, v) in row.iter_mut().zip(&d[y * bw..(y + 1) * bw]) {
            *o = v.min(reach);
        }
    }
    out
}

/// How much of a dip stands a spot `d` px from its zone's edge (below 0 inside), 0..1: all of it
/// inside, easing back to none over `ease` px outside (a smoothstep); with no ease, a clean edge
/// a spot (`spot` px) wide. Every app's dip the same way: Swipely's icons and Oryx's text (Olex
/// 2026-12-17: "it must work like swipely", one engine).
pub fn eased(d: f32, ease: f32, spot: f32) -> f32 {
    if ease > 0.0 {
        let t = (1.0 - d / ease).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    } else {
        (0.5 - d / spot.max(1e-3)).clamp(0.0, 1.0)
    }
}

/// How deep the look draws a dip (its `shoal`) whose water stands `depth` (0..1) of its usual
/// depth: the rest of it taken away (Swipely's Icon depth, Oryx's Text depth: one rule).
pub fn shoal(depth: f32) -> f32 {
    1.0 - depth.clamp(0.0, 1.0)
}

/// How far a dip eases back to full depth at Depth slope 1, of its shape's radius (an icon's,
/// or half a line of letters' height): as far out again as the shape reaches, so the water
/// deepens gradually all round it.
pub const SOFT_R: f32 = 1.0;

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// How many distances to a piece of edge this thread has worked out: what measuring costs.
        pub(super) static MEASURED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// A disc `r` px round at (`cx`, `cy`) in a `w` × `h` cover, antialiased.
    fn disc(w: usize, h: usize, (cx, cy): (f32, f32), r: f32) -> Vec<u8> {
        let mut c = vec![0u8; w * h];
        for y in 0..h {
            for x in 0..w {
                let d = (x as f32 - cx).hypot(y as f32 - cy) - r;
                c[y * w + x] = ((0.5 - d).clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
        c
    }

    #[test]
    fn a_discs_distance_is_its_distance_from_its_rim_everywhere() {
        let (w, h, r) = (64, 48, 11.3);
        let middle = (30.4, 22.7);
        let d = closed(&disc(w, h, middle, r), w, h, 0.0, 0.0, 40.0);
        let mut worst = 0f32;
        for y in 0..h {
            for x in 0..w {
                let want = ((x as f32 - middle.0).hypot(y as f32 - middle.1) - r).min(40.0);
                worst = worst.max((d[y * w + x] - want).abs());
            }
        }
        assert!(worst < 0.15, "a px off at most a sixth: {worst}");
    }

    #[test]
    fn two_letters_grown_merge_and_shrunk_keep_the_gap_closed() {
        // Two discs 8 px apart (rims): grown 6 they meet; shrunk 6 the waist between them stays
        // filled, while each disc's far side is back on its rim.
        let (w, h) = (80, 40);
        let mut c = disc(w, h, (20.0, 20.0), 8.0);
        for (a, b) in c.iter_mut().zip(disc(w, h, (44.0, 20.0), 8.0)) {
            *a = (*a).max(b);
        }
        let open = closed(&c, w, h, 0.0, 0.0, 30.0);
        let shut = closed(&c, w, h, 6.0, 6.0, 30.0);
        let at = |d: &[f32], x: usize, y: usize| d[y * w + x];
        assert!(at(&open, 32, 20) > 3.0, "apart: {}", at(&open, 32, 20));
        assert!(
            at(&shut, 32, 20) < 0.0,
            "the gap closed: {}",
            at(&shut, 32, 20)
        );
        assert!(
            (at(&shut, 12, 20) - at(&open, 12, 20)).abs() < 0.3,
            "far side back on its rim"
        );
    }

    #[test]
    fn a_ring_closed_keeps_no_hole() {
        let (w, h) = (60, 60);
        let mut c = disc(w, h, (30.0, 30.0), 14.0);
        for (a, b) in c.iter_mut().zip(disc(w, h, (30.0, 30.0), 6.0)) {
            *a = a.saturating_sub(b);
        }
        let d = closed(&c, w, h, 8.0, 8.0, 30.0);
        assert!(d[30 * w + 30] < -5.0, "the hole closed: {}", d[30 * w + 30]);
        assert!(
            (d[30 * w + 30 + 20] - 6.0).abs() < 0.4,
            "the rim where it was: {}",
            d[30 * w + 50]
        );
    }

    #[test]
    fn a_dip_is_whole_inside_and_eases_off_over_its_soft_edge() {
        assert_eq!(eased(-3.0, 6.0, 1.0), 1.0);
        assert!((eased(3.0, 6.0, 1.0) - 0.5).abs() < 1e-6);
        assert_eq!(eased(6.0, 6.0, 1.0), 0.0);
        assert_eq!(eased(-0.5, 0.0, 1.0), 1.0);
        assert_eq!(eased(0.5, 0.0, 1.0), 0.0);
    }

    #[test]
    fn a_line_of_text_costs_the_same_few_distances_a_pixel_however_long() {
        // Olex 2026-12-16: "really fast and smooth, so that it doesn't interrupt our typing".
        // Letters every 11 px on a line 60 px high, grown and shrunk. What it costs is counted,
        // not timed: a time says as much about the machine (a line of 1200 px took 4.23 ms on a
        // slower CI machine, held to 4). Each pixel weighs only its neighbours' nearest pieces of
        // edge, never every piece, so the cost a pixel stays put as the line grows. (Lines this
        // short are measured on one core, so on the thread that counts.)
        let a_pixel = |letters: usize| {
            let (w, h) = (20 + letters * 11, 60);
            assert!(w * h < PARALLEL, "measured on this thread");
            let mut c = vec![0u8; w * h];
            for k in 0..letters {
                let x0 = 10 + k * 11;
                for y in 20..42 {
                    c[y * w + x0..y * w + x0 + 2].fill(255);
                    c[y * w + x0 + 2] = 128;
                }
                c[30 * w + x0..30 * w + x0 + 8].fill(255);
            }
            MEASURED.set(0);
            closed(&c, w, h, 4.0, 3.0, 16.0);
            MEASURED.get() as f32 / (w * h) as f32
        };
        let (short, long) = (a_pixel(5), a_pixel(20));
        eprintln!("distances a pixel: {short} for 5 letters, {long} for 20");
        assert!(long < 8.0, "{long} distances a pixel");
        assert!(
            long < 1.3 * short,
            "{short} a pixel, {long} on a longer line"
        );
    }
}
