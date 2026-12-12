// The passes. Grids, in full floats: velocity (x, y in design units a second, the world's; solid;
// the energy the last carry smoothed away), aux (divergence, spin, solid, gas), pressure, gas
// (density); and the one shaders read, in half floats (density, flow in design units a second,
// spin).
fn sim_n() -> vec2<i32> {
    return vec2<i32>(u_sim.grid.xy);
}
fn sim_is_ring() -> bool {
    return u_sim.ring.x > 0.5;
}
// Round a ring, the cells join up; past any other edge, the edge cell.
fn sim_wrap(c: vec2<i32>) -> vec2<i32> {
    let n = sim_n();
    var x = clamp(c.x, 0, n.x - 1);
    if (sim_is_ring()) {
        x = ((c.x % n.x) + n.x) % n.x;
    }
    return vec2<i32>(x, clamp(c.y, 0, n.y - 1));
}
fn sim_inside(c: vec2<i32>) -> bool {
    let n = sim_n();
    return (sim_is_ring() || (c.x >= 0 && c.x < n.x)) && c.y >= 0 && c.y < n.y;
}
fn sim_ld(t: texture_2d<f32>, c: vec2<i32>) -> vec4<f32> {
    return textureLoad(t, sim_wrap(c), 0);
}
// What a ring's flow keeps of itself each cell further out, past its open outer edge. The gas
// goes on out there, and what a body stirs falls away with the distance: its flow as 1 / r²
// (`power` 2: gas pushed aside by a body moving through it), its pressure as 1 / r (`power` 1).
// A ring's rows are even steps of log r, so that is the same share every row. Elsewhere the
// gas past an open edge is still: 0.
fn sim_fall(power: f32) -> f32 {
    if (!sim_is_ring()) {
        return 0.0;
    }
    return exp(-power * u_sim.ring.w / u_sim.grid.y);
}
// A cell the carry reads. Past an open edge it is the world's gas: past a ring's outer edge the
// edge cell's, times `keep` for each cell further out (`sim_fall`; 0: nothing, as the gas itself);
// past a box's edges, still and empty. A ring's inner edge is inside what it is round: there, the edge cell.
fn sim_far(t: texture_2d<f32>, c: vec2<i32>, keep: f32) -> vec4<f32> {
    let n = sim_n();
    if (!sim_is_ring() && (c.y < 0 || c.y >= n.y || c.x < 0 || c.x >= n.x)) {
        return vec4<f32>(0.0);
    }
    if (c.y >= n.y) {
        return sim_ld(t, c) * pow(keep, f32(c.y - n.y + 1));
    }
    return sim_ld(t, c);
}
// A point in grid cells: its place in design units, and the directions the grid's x and y run
// there with a cell's size in design units (a ring's cells grow with the radius).
struct SimPlace {
    p: vec2<f32>,
    ex: vec2<f32>,
    ey: vec2<f32>,
    size: f32,
};
fn sim_place(g: vec2<f32>) -> SimPlace {
    var out: SimPlace;
    if (sim_is_ring()) {
        let n = u_sim.grid.xy;
        let a = g.x / n.x * 6.2831853 - 3.1415927;
        let r = u_sim.ring.y * exp(g.y / n.y * u_sim.ring.w);
        let er = vec2<f32>(cos(a), sin(a));
        out.p = u_sim.rect.xy + er * r;
        out.ex = vec2<f32>(-er.y, er.x);
        out.ey = er;
        out.size = r * 6.2831853 / n.x;
    } else {
        out.p = u_sim.rect.xy + g * u_sim.grid.w;
        out.ex = vec2<f32>(1.0, 0.0);
        out.ey = vec2<f32>(0.0, 1.0);
        out.size = u_sim.grid.w;
    }
    return out;
}
// A velocity in design units a second at place `at`, in cells a second along the grid.
fn sim_cells(at: SimPlace, w: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(dot(w, at.ex), dot(w, at.ey)) / at.size;
}
// How fast gas flowing at `v` (design units a second) at `g` crosses the grid, in cells a second.
// The grid stays put, like the air.
fn sim_glide(g: vec2<f32>, v: vec2<f32>) -> vec2<f32> {
    return sim_cells(sim_place(g), v);
}
// The solid's velocity at `g` (design units a second): the body slides, grows and spins round its
// centre, so its edge pushes and drags the gas.
fn sim_solid_v(g: vec2<f32>) -> vec2<f32> {
    let at = sim_place(g);
    let d = at.p - u_sim.k5.xy;
    return u_sim.k3.zw + u_sim.k2.y * d + u_sim.k4.x * vec2<f32>(-d.y, d.x);
}
// A flow `v` (design units a second) at cell `c`, along the grid's x and y there, each times the
// cell's size: what crosses the cell's sides. A ring's cells grow outward, so the same speed
// carries more across an outer cell; differences of these are the flow's true divergence and
// spin at any radius.
fn sim_flux(c: vec2<i32>, v: vec2<f32>) -> vec2<f32> {
    let at = sim_place(vec2<f32>(c) + 0.5);
    return vec2<f32>(dot(v, at.ex), dot(v, at.ey)) * at.size;
}
// A grid between its cells, straight-line (full-float grids can't be filtered everywhere, so read
// by hand). `p` in pixels: cell (i, j)'s centre is (i + 0.5, j + 0.5).
fn sim_at(t: texture_2d<f32>, p: vec2<f32>, keep: f32) -> vec4<f32> {
    let q = p - 0.5;
    let i = vec2<i32>(floor(q));
    let f = q - floor(q);
    let a = mix(sim_far(t, i, keep), sim_far(t, i + vec2<i32>(1, 0), keep), f.x);
    let b = mix(sim_far(t, i + vec2<i32>(0, 1), keep), sim_far(t, i + vec2<i32>(1, 1), keep), f.x);
    return mix(a, b, f.y);
}
// Catmull-Rom weights at fraction `f`.
fn sim_cr(f: f32) -> vec4<f32> {
    let f2 = f * f;
    let f3 = f2 * f;
    return vec4<f32>(
        -0.5 * f3 + f2 - 0.5 * f,
        1.5 * f3 - 2.5 * f2 + 1.0,
        -1.5 * f3 + 2.0 * f2 + 0.5 * f,
        0.5 * f3 - 0.5 * f2,
    );
}
// A grid between its cells, sharp: a cubic through the 4 × 4 cells round `p`, kept within the
// four nearest so it never overshoots (no new highs or lows, so nothing can grow without bound).
// Beside a wall (`solid`'s z, at the same cells) it reads only the gas: the four nearest cells,
// each by how open it is. A wall's cells hold the wall's own motion and no gas, and gas never
// comes out of a wall: next to a wall that draws back (a record shrinking) the gas there
// stretches to fill the room, keeping its own flow and thickness.
fn sim_sharp(t: texture_2d<f32>, solid: texture_2d<f32>, p: vec2<f32>, keep: f32) -> vec4<f32> {
    let q = p - 0.5;
    let i = vec2<i32>(floor(q));
    let f = q - floor(q);
    let a = sim_far(t, i, keep);
    let b = sim_far(t, i + vec2<i32>(1, 0), keep);
    let c = sim_far(t, i + vec2<i32>(0, 1), keep);
    let d = sim_far(t, i + vec2<i32>(1, 1), keep);
    let open = sim_open(solid, i, f);
    if (min(min(open.x, open.y), min(open.z, open.w)) < 1.0) {
        let w = sim_near(open, f);
        return a * w.x + b * w.y + c * w.z + d * w.w;
    }
    let wx = sim_cr(f.x);
    let wy = sim_cr(f.y);
    var sum = vec4<f32>(0.0);
    for (var y = 0; y < 4; y++) {
        var row = vec4<f32>(0.0);
        for (var x = 0; x < 4; x++) {
            row += wx[x] * sim_far(t, i + vec2<i32>(x - 1, y - 1), keep);
        }
        sum += wy[y] * row;
    }
    return clamp(sum, min(min(a, b), min(c, d)), max(max(a, b), max(c, d)));
}
// How open (not solid) the four cells round a point are: the cell at `i`, the next along x, the
// next along y, and the one across.
fn sim_open(solid: texture_2d<f32>, i: vec2<i32>, f: vec2<f32>) -> vec4<f32> {
    return 1.0 - vec4<f32>(
        sim_far(solid, i, 0.0).z,
        sim_far(solid, i + vec2<i32>(1, 0), 0.0).z,
        sim_far(solid, i + vec2<i32>(0, 1), 0.0).z,
        sim_far(solid, i + vec2<i32>(1, 1), 0.0).z,
    );
}
// The four cells' shares of a straight-line read at fraction `f` (the cell, the next along x,
// the next along y, the one across).
fn sim_shares(f: vec2<f32>) -> vec4<f32> {
    let g = 1.0 - f;
    return vec4<f32>(g.x * g.y, f.x * g.y, g.x * f.y, f.x * f.y);
}
// The four cells' shares of a straight-line read at fraction `f`, each by how open it is: only
// the gas is read. All wall: the plain shares (the wall's own).
fn sim_near(open: vec4<f32>, f: vec2<f32>) -> vec4<f32> {
    let plain = sim_shares(f);
    let w = plain * open;
    let all = w.x + w.y + w.z + w.w;
    if (all < 1e-4) {
        return plain;
    }
    return w / all;
}
// Where the flow at `p` came from `dt` ago, traced back in hops of at most a cell (fast gas takes
// more hops, up to 8), so it never jumps over a wall or a swirl. `t`: the velocity, `v` the
// flow at `p` (design units a second).
fn sim_back(t: texture_2d<f32>, p: vec2<f32>, v: vec2<f32>, dt: f32) -> vec2<f32> {
    var w = sim_glide(p, v);
    let hops = clamp(ceil(length(w) * dt), 1.0, 8.0);
    let h = dt / hops;
    var at = p;
    for (var i = 0; i < 8; i++) {
        if (f32(i) >= hops) {
            break;
        }
        at -= h * w;
        w = sim_glide(at, sim_at(t, at, sim_fall(2.0)).xy);
    }
    return at;
}
const SIM_X = vec2<i32>(1, 0);
const SIM_Y = vec2<i32>(0, 1);

// How near a wall a cell is: its neighbours' most solid.
fn sim_wall(solid: texture_2d<f32>, c: vec2<i32>, ch: i32) -> f32 {
    return max(
        max(sim_ld(solid, c + SIM_X)[ch], sim_ld(solid, c - SIM_X)[ch]),
        max(sim_ld(solid, c + SIM_Y)[ch], sim_ld(solid, c - SIM_Y)[ch]),
    );
}

// The spin at point `p`, averaged over a whirl `2 h` cells wide (`sim_whirl_x` and `sim_whirl_y`
// averaged it once a step; 0: the cell's own). c: that average.
fn sim_whirl(p: vec2<f32>, h: f32) -> f32 {
    if (h <= 0.0) {
        return sim_ld(t_c, vec2<i32>(floor(p))).x;
    }
    return sim_at(t_c, p, 0.0).x;
}

// Channel `ch` of grid a, averaged over `2 r` cells along `along` (r half the swirl size), in at
// most SIM_BLUR_TAPS reads each between two cells: the spin averaged across x (from aux) and then
// down y. Averaged once a step here, wide whirls cost what narrow ones do. (Read again round every
// point the force pass looked at, it took a hundred reads a cell, and 16 cells was the most.)
const SIM_BLUR_TAPS = 17;
fn sim_blur(pos: vec4<f32>, along: vec2<i32>, ch: i32) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let r = 0.5 * max(u_sim.k5.w - 1.0, 0.0);
    if (r <= 0.0) {
        return vec4<f32>(sim_ld(t_a, c)[ch], 0.0, 0.0, 0.0);
    }
    let taps = min(2 * i32(ceil(r)) + 1, SIM_BLUR_TAPS);
    var sum = 0.0;
    for (var k = 0; k < taps; k++) {
        let s = -r + 2.0 * r * f32(k) / f32(taps - 1);
        let lo = floor(s);
        let a = sim_ld(t_a, c + along * i32(lo))[ch];
        let b = sim_ld(t_a, c + along * (i32(lo) + 1))[ch];
        sum += mix(a, b, s - lo);
    }
    return vec4<f32>(sum / f32(taps), 0.0, 0.0, 0.0);
}
// a: aux (its spin, y).
fn sim_whirl_x(pos: vec4<f32>) -> vec4<f32> {
    return sim_blur(pos, SIM_X, 1);
}
// a: the spin averaged across x.
fn sim_whirl_y(pos: vec4<f32>) -> vec4<f32> {
    return sim_blur(pos, SIM_Y, 0);
}

// Drag, eddies kept spinning, the app's sources and forces, the gas rising, and grip along walls.
// a: velocity, b: aux, c: the spin averaged over the whirls' width.
//
// Eddies are kept spinning (vorticity confinement) with at most `share` of the energy the carry's
// smoothing took from this cell: they last, and the gas never gains energy it wasn't given.
// (Drag's is the gas's own friction, gone for good: a hard push dies away.)
fn sim_force(pos: vec4<f32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let dt = u_sim.grid.z;
    let at = sim_place(pos.xy);
    let here = sim_ld(t_a, c);
    let aux = sim_ld(t_b, c);
    var v = here.xy * exp(-u_sim.k.z * dt);
    let lost = here.w;

    // Which way the spin grows over whirls `k5.w` cells wide: the spin averaged over that width
    // (each cell's own at 1, the finest).
    let h = 0.5 * max(u_sim.k5.w - 1.0, 0.0);
    let p = pos.xy;
    let dx = vec2<f32>(max(h, 1.0), 0.0);
    let dy = vec2<f32>(0.0, max(h, 1.0));
    let grad = vec2<f32>(
        abs(sim_whirl(p + dx, h)) - abs(sim_whirl(p - dx, h)),
        abs(sim_whirl(p + dy, h)) - abs(sim_whirl(p - dy, h)),
    ) * 0.5;
    // The whirl's way round, from the spin averaged over its width; its strength, the cell's own.
    // (The average itself was weak wherever swirls of both ways shared the width: a wide Swirl
    // size only weakened the push and hardly made bigger rolls.)
    let spin = sign(sim_whirl(p, h)) * abs(aux.y);
    let n = grad / (length(grad) + 1e-5);
    let turn = dt * u_sim.k.x * vec2<f32>(n.y, -n.x) * spin * at.size;
    let dv = turn.x * at.ex + turn.y * at.ey;
    // The most of `dv` that keeps the energy gained within the allowance:
    // 2 v·dv s + |dv|² s² <= allowed.
    let allowed = u_sim.k.w * lost;
    let cross = dot(v, dv);
    let own = dot(dv, dv);
    var much = 1.0;
    if (2.0 * cross + own > allowed) {
        much = clamp((sqrt(max(cross * cross + own * allowed, 0.0)) - cross) / max(own, 1e-12), 0.0, 1.0);
    }
    v += dv * much;

    let src = gas_source(at.p);
    // Gas rises along the grid's y, or the way the app says (gravity's).
    let way = select(at.ey, u_sim.k6.xy, u_sim.k6.z > 0.5);
    let lift = u_sim.k2.w * aux.w * way;
    v += dt * (src.yz + lift);
    // Flow along a wall is held to the wall's own motion (a still wall slows it, a spinning one
    // drags it round).
    let wall_v = sim_solid_v(pos.xy);
    v = mix(wall_v, v, exp(-u_sim.k2.z * dt * sim_wall(t_b, c, 2)));
    let solid = clamp(src.w, 0.0, 1.0);
    return vec4<f32>(mix(v, wall_v, solid), solid, 0.0);
}

// The flow carried along itself, sharp. What the carry smoothed away (the energy at the point
// it came from, less the energy that arrived) is kept for the next step's swirl. a: velocity.
fn sim_advect(pos: vec4<f32>) -> vec4<f32> {
    let here = sim_ld(t_a, vec2<i32>(floor(pos.xy)));
    let came = sim_back(t_a, pos.xy, here.xy, u_sim.grid.z);
    let v = sim_sharp(t_a, t_a, came, sim_fall(2.0)).xy;
    // The energy where it came from, read the same way as the flow (each cell's own, the gas's
    // only).
    let q = came - 0.5;
    let i = vec2<i32>(floor(q));
    let f = q - floor(q);
    let w = sim_near(sim_open(t_a, i, f), f);
    let e = w.x * sim_e(i) + w.y * sim_e(i + SIM_X) + w.z * sim_e(i + SIM_Y)
        + w.w * sim_e(i + vec2<i32>(1, 1));
    let lost = max(e - dot(v, v), 0.0);
    // Viscosity: the flow carried in drags on its neighbours' alike, an explicit step kept
    // within its stable reach (a quarter a step), where it came from as the gas's spread is. Its
    // loss is friction, gone for good: swirl never puts it back.
    let x = vec2<f32>(1.0, 0.0);
    let y = vec2<f32>(0.0, 1.0);
    let keep = sim_fall(2.0);
    let around = sim_at(t_a, came + x, keep).xy + sim_at(t_a, came - x, keep).xy
        + sim_at(t_a, came + y, keep).xy + sim_at(t_a, came - y, keep).xy
        - 4.0 * sim_at(t_a, came, keep).xy;
    let size = sim_place(came).size;
    var moved = v + min(u_sim.k4.w * u_sim.grid.z / (size * size), 0.24) * around;
    if (here.z > 0.0) {
        moved = mix(moved, sim_solid_v(pos.xy), here.z);
    }
    return vec4<f32>(moved, here.z, lost);
}
// A cell's energy: the world's past an open edge.
fn sim_e(c: vec2<i32>) -> f32 {
    let v = sim_far(t_a, c, sim_fall(2.0));
    return dot(v.xy, v.xy);
}

// A neighbour's velocity: the wall's own in a wall, the cell's own past the edge (gas leaves
// freely).
fn sim_vel(t: texture_2d<f32>, c: vec2<i32>, own: vec2<f32>) -> vec2<f32> {
    if (!sim_inside(c)) {
        return own;
    }
    let v = sim_ld(t, c);
    if (v.z > 0.0) {
        return mix(v.xy, sim_solid_v(vec2<f32>(c) + 0.5), v.z);
    }
    return v.xy;
}

// Divergence, spin, solid and gas. a: velocity, b: gas.
fn sim_div(pos: vec4<f32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let here = sim_ld(t_a, c);
    let r = sim_vel(t_a, c + SIM_X, here.xy);
    let l = sim_vel(t_a, c - SIM_X, here.xy);
    let u = sim_vel(t_a, c + SIM_Y, here.xy);
    let d = sim_vel(t_a, c - SIM_Y, here.xy);
    let fr = sim_flux(c + SIM_X, r);
    let fl = sim_flux(c - SIM_X, l);
    let fu = sim_flux(c + SIM_Y, u);
    let fd = sim_flux(c - SIM_Y, d);
    let div = 0.5 * ((fr.x - fl.x) + (fu.y - fd.y));
    let size = sim_place(pos.xy).size;
    let spin = 0.5 * ((fr.y - fl.y) - (fu.x - fd.x)) / (size * size);
    return vec4<f32>(div, spin, here.z, sim_ld(t_b, c).x);
}

// The pressure is solved on the grid and on coarser copies of it (each half the cells across, to
// settle what spans the whole grid as fast as what spans a cell), so its passes take the grid's
// size from the grid they read.
fn sim_size(t: texture_2d<f32>) -> vec2<i32> {
    return vec2<i32>(textureDimensions(t));
}
fn sim_in(c: vec2<i32>, n: vec2<i32>) -> bool {
    return (sim_is_ring() || (c.x >= 0 && c.x < n.x)) && c.y >= 0 && c.y < n.y;
}
// A cell of a grid of any size that holds it (round a ring, the cells join up).
fn sim_cell(t: texture_2d<f32>, c: vec2<i32>) -> vec4<f32> {
    let n = sim_size(t);
    return textureLoad(t, vec2<i32>(((c.x % n.x) + n.x) % n.x, c.y), 0);
}
// How soft the flow is to squeeze on grid `t`: a coarser grid's cells are 2, 4… of the grid's
// across, and the softness goes by the cell's area.
fn sim_soft(t: texture_2d<f32>) -> f32 {
    let k = f32(sim_n().x) / f32(sim_size(t).x);
    return u_sim.k2.x * k * k;
}
// What a cell's pressure keeps of itself in the cell past an open edge: past a ring's outer
// edge the gas goes on, and its pressure falls away as 1 / r (as round any body moving through
// open gas: with none there, the edge was a free surface, and the ring of gas kept the push of a
// record that had stopped, streaming round it for seconds). Past a box's edge, and a ring's
// inner one, none.
fn sim_past(c: vec2<i32>) -> f32 {
    if (sim_is_ring() && c.y > 0) {
        return sim_fall(1.0);
    }
    return 0.0;
}
// A neighbour's pressure: the cell's own in a wall; past the edge (open), what is left of the
// cell's own.
fn sim_p(t: texture_2d<f32>, solid: texture_2d<f32>, c: vec2<i32>, own: f32, solid_ch: i32) -> f32 {
    if (!sim_in(c, sim_size(t))) {
        return own * sim_past(c);
    }
    let s = sim_cell(solid, c)[solid_ch];
    return mix(sim_cell(t, c).x, own, s);
}
// The four neighbours' pressures, summed. a: pressure, b: aux.
fn sim_round(c: vec2<i32>, p: f32) -> f32 {
    return sim_p(t_a, t_b, c + SIM_X, p, 2) + sim_p(t_a, t_b, c - SIM_X, p, 2)
        + sim_p(t_a, t_b, c + SIM_Y, p, 2) + sim_p(t_a, t_b, c - SIM_Y, p, 2);
}

// The pressure the step starts from, kept beside the one being solved: a squeezable gas's
// pressure is how packed it is, so it rides the flow as the gas does: by the flow that carried
// the gas last step, and read only from cells that held gas then (as `sim_sharp` beside a wall).
// A wall's cells hold no gas and so no pressure: what the sweeps leave in them is never read,
// and a cell a wall has just left starts as the open air, at no pressure. a: pressure, b: the
// velocity the last step ended with (and its walls).
fn sim_hold(pos: vec4<f32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let v = sim_ld(t_b, c);
    let came = sim_back(t_b, pos.xy, v.xy, u_sim.grid.z);
    let q = came - 0.5;
    let i = vec2<i32>(floor(q));
    let f = q - floor(q);
    let w = sim_shares(f) * sim_open(t_b, i, f);
    let all = w.x + w.y + w.z + w.w;
    let keep = sim_fall(1.0);
    var held = 0.0;
    if (all >= 1e-4) {
        held = (w.x * sim_far(t_a, i, keep).x + w.y * sim_far(t_a, i + SIM_X, keep).x
            + w.z * sim_far(t_a, i + SIM_Y, keep).x
            + w.w * sim_far(t_a, i + vec2<i32>(1, 1), keep).x) / all;
    }
    // The pressure is a push over a step: a step of another length (frames come unevenly) reads
    // it scaled to its own. (Read as it was, a step a tenth as long took a push ten times too
    // big, and the gas packed without bound and vanished.) The sweeps start from the cell's last
    // pressure; where it was wall, from what was carried in.
    let r = u_sim.k5.z;
    return vec4<f32>(mix(sim_ld(t_a, c).x, held, v.z) * r, held * r, 0.0, 0.0);
}

// Half a sweep of the pressure: the cells of one colour of a chessboard take what their
// neighbours ask (times the over-relaxation), the others are kept. Red then black is one
// Gauss-Seidel sweep. a: pressure (and the step's starting pressure), b: aux.
//
// The pressure q makes the flow v − ∇q. Unsqueezable, it takes all the divergence away:
// ∇²q = div. Squeezable (`soft` = 1 / (c dt)² above 0), the flow is a gas whose pressure rises
// as it is crushed, solved for the end of the step (implicitly, so stable at any softness):
// ∇²q − soft q = div − soft q₀, q₀ the pressure the step started with (`sim_hold`). The
// pressure is then how packed the gas is, and nothing else is (`sim_pack`).
//
// Sweeps settle only what spans a few cells; what spans the grid (a record's whole push) they
// leave, and a pressure left unsettled from step to step is a gas that rings like a bell. So
// each step runs one multigrid cycle: a sweep, then what it left (`sim_rest`) is solved on a grid
// of half the cells the same way (`sim_sweep2`, `sim_rest2`), down to a few cells, and each
// coarser answer is added back (`sim_lift`) and swept again.
fn sim_sweep(pos: vec4<f32>, colour: i32) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let here = textureLoad(t_a, c, 0);
    let p = here.x;
    if (((c.x + c.y) & 1) != colour) {
        return here;
    }
    let soft = u_sim.k2.x;
    let settled = (sim_round(c, p) - textureLoad(t_b, c, 0).x + soft * here.y) / (4.0 + soft);
    return vec4<f32>(mix(p, settled, u_sim.k3.y), here.y, 0.0, 0.0);
}
fn sim_red(pos: vec4<f32>) -> vec4<f32> {
    return sim_sweep(pos, 0);
}
fn sim_black(pos: vec4<f32>) -> vec4<f32> {
    return sim_sweep(pos, 1);
}

// The coarser grids of the pressure solve. Each holds, beside its pressure (x; y: 1 where any of
// the cell's sides is open, so the cell has a pressure at all), an aux: what the finer grid left
// unsettled (x), and how open the cell's sides are, 0 a wall to 1 (y: the side to the next cell
// along x; z: along y; w: a side on the grid's low edges, to the outside). A side is as open as
// the finer sides it is made of, so a wall stays a wall on every grid.

// How open the side between two cells of the grid is: as open as both. Past the edge: by how
// much of the cell's pressure is lost there. b: aux.
fn sim_side(c: vec2<i32>, to: vec2<i32>) -> f32 {
    let open = 1.0 - sim_cell(t_b, c).z;
    if (!sim_in(to, sim_size(t_b))) {
        return open * (1.0 - sim_past(to));
    }
    return open * (1.0 - sim_cell(t_b, to).z);
}
// How open a coarser cell's side to the outside is, made of a finer side `k` that leads out: to
// the outside itself, or (`next` 0 or more) to an odd grid's last cell, which no coarser cell
// holds, and on through that cell's side `next`. Past an open edge the pressure is none a cell
// from the edge cell's middle, on every grid: a coarser cell's middle is half a finer cell
// further in, so its side out is more open than 1 (the pin is nearer than its own cell's width).
fn sim_pinned(k: f32, next: f32) -> f32 {
    if (k < 1e-4 || (next >= 0.0 && next < 1e-4)) {
        return 0.0;
    }
    var far = 1.0 / k;
    if (next >= 0.0) {
        far += 1.0 / next;
    }
    return 2.0 / (far + 0.5);
}
// The grid's side out of cell `c` along `dir`, for the coarser cell that holds `c`. b: aux.
fn sim_out_side(c: vec2<i32>, dir: vec2<i32>) -> f32 {
    var next = -1.0;
    if (sim_in(c + dir, sim_size(t_b))) {
        next = sim_side(c + dir, c + 2 * dir);
    }
    return sim_pinned(sim_side(c, c + dir), next);
}
// What the pressure leaves unsettled in the grid's cell `c` (none in a wall, whose pressure no
// gas feels). a: pressure, b: aux.
fn sim_left(c: vec2<i32>) -> f32 {
    let here = sim_cell(t_a, c);
    let aux = sim_cell(t_b, c);
    let soft = u_sim.k2.x;
    let left = aux.x - soft * here.y - sim_round(c, here.x) + (4.0 + soft) * here.x;
    return left * (1.0 - aux.z);
}
// The first coarser grid's aux, from the grid's own. a: pressure, b: aux.
fn sim_rest(pos: vec4<f32>) -> vec4<f32> {
    let big = vec2<i32>(floor(pos.xy));
    let c = 2 * big;
    let d = c + vec2<i32>(1, 1);
    let left = sim_left(c) + sim_left(c + SIM_X) + sim_left(c + SIM_Y) + sim_left(d);
    let last = sim_size(t_a) / 2 - 1;
    var x = 0.5 * (sim_side(c + SIM_X, c + 2 * SIM_X) + sim_side(d, d + SIM_X));
    if (big.x == last.x && !sim_is_ring()) {
        x = 0.5 * (sim_out_side(c + SIM_X, SIM_X) + sim_out_side(d, SIM_X));
    }
    var y = 0.5 * (sim_side(c + SIM_Y, c + 2 * SIM_Y) + sim_side(d, d + SIM_Y));
    if (big.y == last.y) {
        y = 0.5 * (sim_out_side(c + SIM_Y, SIM_Y) + sim_out_side(d, SIM_Y));
    }
    var low = vec2<f32>(0.0);
    if (big.y == 0) {
        low += vec2<f32>(0.5 * (sim_out_side(c, -SIM_Y) + sim_out_side(c + SIM_X, -SIM_Y)), 1.0);
    }
    if (big.x == 0 && !sim_is_ring()) {
        low += vec2<f32>(0.5 * (sim_out_side(c, -SIM_X) + sim_out_side(c + SIM_Y, -SIM_X)), 1.0);
    }
    return vec4<f32>(left, x, y, low.x / max(low.y, 1.0));
}
// How open a coarser grid's cell's four sides are: to the next cell along x, the one before, the
// next along y, the one before. b: its aux.
fn sim_sides(c: vec2<i32>) -> vec4<f32> {
    let here = sim_cell(t_b, c);
    var before = vec2<f32>(here.w);
    if (c.x > 0 || sim_is_ring()) {
        before.x = sim_cell(t_b, c - SIM_X).y;
    }
    if (c.y > 0) {
        before.y = sim_cell(t_b, c - SIM_Y).z;
    }
    return vec4<f32>(here.y, before.x, here.z, before.y);
}
// A coarser grid's pressure in cell `c`: none past the edge.
fn sim_coarse(t: texture_2d<f32>, c: vec2<i32>) -> vec2<f32> {
    if (!sim_in(c, sim_size(t))) {
        return vec2<f32>(0.0);
    }
    return sim_cell(t, c).xy;
}
// What a coarser grid's four neighbours ask of cell `c`, each by how open the side to it is.
// a: its pressure, b: its aux.
fn sim_asked(c: vec2<i32>, k: vec4<f32>) -> f32 {
    return k.x * sim_coarse(t_a, c + SIM_X).x + k.y * sim_coarse(t_a, c - SIM_X).x
        + k.z * sim_coarse(t_a, c + SIM_Y).x + k.w * sim_coarse(t_a, c - SIM_Y).x;
}
// Half a sweep of a coarser grid's pressure (as `sim_sweep`). a: its pressure, b: its aux.
fn sim_sweep2(pos: vec4<f32>, colour: i32) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let k = sim_sides(c);
    let all = k.x + k.y + k.z + k.w;
    let live = step(1e-4, all);
    let p = textureLoad(t_a, c, 0).x;
    if (((c.x + c.y) & 1) != colour) {
        return vec4<f32>(p, live, 0.0, 0.0);
    }
    let soft = sim_soft(t_a);
    let settled = (sim_asked(c, k) - textureLoad(t_b, c, 0).x) / max(all + soft, 1e-4);
    // The coarsest grid has no coarser one to settle what spans it: it over-relaxes instead.
    let over = select(u_sim.k3.y, u_sim.k4.y, sim_size(t_a).x == i32(u_sim.k4.z));
    return vec4<f32>(mix(p, settled, over) * live, live, 0.0, 0.0);
}
fn sim_red2(pos: vec4<f32>) -> vec4<f32> {
    return sim_sweep2(pos, 0);
}
fn sim_black2(pos: vec4<f32>) -> vec4<f32> {
    return sim_sweep2(pos, 1);
}
// What a coarser grid's pressure leaves unsettled in its cell `c`. a: its pressure, b: its aux.
fn sim_left2(c: vec2<i32>) -> f32 {
    let k = sim_sides(c);
    let soft = sim_soft(t_a);
    return textureLoad(t_b, c, 0).x - sim_asked(c, k)
        + (k.x + k.y + k.z + k.w + soft) * textureLoad(t_a, c, 0).x;
}
// The next coarser grid's aux, from a coarser grid's. a: pressure, b: aux.
fn sim_rest2(pos: vec4<f32>) -> vec4<f32> {
    let big = vec2<i32>(floor(pos.xy));
    let c = 2 * big;
    let d = c + vec2<i32>(1, 1);
    let left = sim_left2(c) + sim_left2(c + SIM_X) + sim_left2(c + SIM_Y) + sim_left2(d);
    let last = sim_size(t_a) / 2 - 1;
    var x = 0.5 * (textureLoad(t_b, c + SIM_X, 0).y + textureLoad(t_b, d, 0).y);
    if (big.x == last.x && !sim_is_ring()) {
        x = 0.5 * (sim_out_side2(c + SIM_X, SIM_X, 1) + sim_out_side2(d, SIM_X, 1));
    }
    var y = 0.5 * (textureLoad(t_b, c + SIM_Y, 0).z + textureLoad(t_b, d, 0).z);
    if (big.y == last.y) {
        y = 0.5 * (sim_out_side2(c + SIM_Y, SIM_Y, 2) + sim_out_side2(d, SIM_Y, 2));
    }
    var low = vec2<f32>(0.0);
    if (big.y == 0) {
        let out = sim_pinned(sim_sides(c).w, -1.0) + sim_pinned(sim_sides(c + SIM_X).w, -1.0);
        low += vec2<f32>(0.5 * out, 1.0);
    }
    if (big.x == 0 && !sim_is_ring()) {
        let out = sim_pinned(sim_sides(c).y, -1.0) + sim_pinned(sim_sides(c + SIM_Y).y, -1.0);
        low += vec2<f32>(0.5 * out, 1.0);
    }
    return vec4<f32>(left, x, y, low.x / max(low.y, 1.0));
}
// A coarser grid's side out of its cell `c` along `dir` (kept in the aux's channel `ch`), for the
// next coarser cell that holds `c`. b: aux.
fn sim_out_side2(c: vec2<i32>, dir: vec2<i32>, ch: i32) -> f32 {
    var next = -1.0;
    if (sim_in(c + dir, sim_size(t_b))) {
        next = textureLoad(t_b, c + dir, 0)[ch];
    }
    return sim_pinned(textureLoad(t_b, c, 0)[ch], next);
}
// The coarser grid's answer added to the pressure, read straight-line between those of its cells
// that have a pressure (never through a wall). a: pressure, b: the coarser pressure.
fn sim_lift(pos: vec4<f32>) -> vec4<f32> {
    let here = textureLoad(t_a, vec2<i32>(floor(pos.xy)), 0);
    let q = pos.xy * 0.5 - 0.5;
    let i = vec2<i32>(floor(q));
    let f = q - floor(q);
    let a = sim_coarse(t_b, i);
    let b = sim_coarse(t_b, i + SIM_X);
    let c = sim_coarse(t_b, i + SIM_Y);
    let d = sim_coarse(t_b, i + vec2<i32>(1, 1));
    // Past an open edge where the pressure is none, that is read too; past a ring's outer
    // edge it falls away slowly, and the cells inside stand for it.
    let n = sim_size(t_b);
    let past = vec2<f32>(1.0 - step(0.5, sim_past(i)), 1.0 - step(0.5, sim_past(i + SIM_Y)));
    let live = vec4<f32>(
        select(past.x, a.y, sim_in(i, n)),
        select(past.x, b.y, sim_in(i + SIM_X, n)),
        select(past.y, c.y, sim_in(i + SIM_Y, n)),
        select(past.y, d.y, sim_in(i + vec2<i32>(1, 1), n)),
    );
    let w = sim_shares(f) * live;
    let e = (w.x * a.x + w.y * b.x + w.z * c.x + w.w * d.x) / max(w.x + w.y + w.z + w.w, 1e-4);
    return vec4<f32>(here.x + e, here.y, 0.0, 0.0);
}

// The flow made incompressible (or, squeezable, pushed by the gas's pressure). a: velocity,
// b: pressure.
fn sim_project(pos: vec4<f32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let here = sim_ld(t_a, c);
    let p = sim_ld(t_b, c).x;
    let grad = vec2<f32>(
        sim_p(t_b, t_a, c + SIM_X, p, 2) - sim_p(t_b, t_a, c - SIM_X, p, 2),
        sim_p(t_b, t_a, c + SIM_Y, p, 2) - sim_p(t_b, t_a, c - SIM_Y, p, 2),
    ) * 0.5;
    let at = sim_place(pos.xy);
    var v = here.xy - (grad.x * at.ex + grad.y * at.ey) / at.size;
    if (here.z > 0.0) {
        v = mix(v, sim_solid_v(pos.xy), here.z);
    }
    return vec4<f32>(v, here.z, here.w);
}

// How fast the gas settles toward the body through the air at `p` (design units, a second): gas,
// heavier than the clear air, sinks toward the body as fog settles, `k7.x` fast at its edge and
// slower as 1 / r² further out. (A pull on the flow itself barely moved it: an incompressible
// flow takes a pull round a disc into its pressure.) Nothing settles without a body.
fn sim_settle_at(p: vec2<f32>) -> vec2<f32> {
    let body_r = u_sim.k7.y;
    let to = u_sim.k5.xy - p;
    let d = max(length(to), 1e-4);
    return u_sim.k7.x * body_r * body_r / max(d * d, body_r * body_r) * to / d;
}
// What settling moves into cell `c` this step, of grid `t` (`solid`'s z: the walls): the gas
// that drifts across each of its four sides, taken from the side it leaves (upwind), so gas is
// only moved, never made or lost. Nothing crosses into or out of a wall, so gas settling onto the
// body comes to rest against its edge and gathers there in a layer that clings to it. A side is
// crossed at most 0.2 of a cell a step, so the step stays stable at any speed.
fn sim_settle(t: texture_2d<f32>, solid: texture_2d<f32>, c: vec2<i32>) -> vec4<f32> {
    if (u_sim.k7.x <= 0.0 || u_sim.k7.y <= 0.0) {
        return vec4<f32>(0.0);
    }
    let dt = u_sim.grid.z;
    let here = sim_ld(t, c);
    let wall_here = sim_ld(solid, c).z > 0.5;
    let at = sim_place(vec2<f32>(c) + 0.5);
    let most = 0.2 * at.size / max(dt, 1e-6);
    var moved = vec4<f32>(0.0);
    let sides = array<vec2<i32>, 4>(SIM_X, -SIM_X, SIM_Y, -SIM_Y);
    for (var k = 0; k < 4; k++) {
        let o = sides[k];
        let next = c + o;
        if (wall_here || (sim_inside(next) && sim_ld(solid, next).z > 0.5)) {
            continue;
        }
        let side = sim_place(vec2<f32>(c) + 0.5 + 0.5 * vec2<f32>(o));
        let out_dir = select(side.ey, side.ex, o.y == 0) * f32(o.x + o.y);
        let u = clamp(dot(sim_settle_at(side.p), out_dir), -most, most);
        let there = sim_far(t, next, 0.0);
        // Out (u > 0) takes this cell's gas; in, the neighbour's.
        moved -= select(there, here, u > 0.0) * u;
    }
    return moved * dt / at.size;
}

// The gas carried along the flow (sharp), blurring by `spread`, fading, and what the sources add.
// a: gas, b: velocity.
fn sim_dye(pos: vec4<f32>) -> vec4<f32> {
    let dt = u_sim.grid.z;
    let c = vec2<i32>(floor(pos.xy));
    let at = sim_place(pos.xy);
    let v = sim_ld(t_b, c);
    let came = sim_back(t_b, pos.xy, v.xy, dt);
    var g = sim_sharp(t_a, t_b, came, 0.0).x;
    // Spread: the gas blurs, an explicit step kept within its stable reach (a quarter a step),
    // where the gas came from, so it blurs the gas being carried. (Blurred where the cell is, the
    // step added the blur of gas that had already moved on: where a puff had been it took away
    // gas the cell no longer held, and the cut-off below the 0 made it up, so the more blur, the
    // more gas, into checkered white blobs.)
    let x = vec2<f32>(1.0, 0.0);
    let y = vec2<f32>(0.0, 1.0);
    let around = sim_at(t_a, came + x, 0.0).x + sim_at(t_a, came - x, 0.0).x
        + sim_at(t_a, came + y, 0.0).x + sim_at(t_a, came - y, 0.0).x
        - 4.0 * sim_at(t_a, came, 0.0).x;
    g += min(u_sim.k3.x * dt / (at.size * at.size), 0.24) * around;
    g = g * exp(-u_sim.k.y * dt) + dt * max(gas_source(at.p).x, 0.0);
    return vec4<f32>(max(g, 0.0) * (1.0 - v.z), 0.0, 0.0, 1.0);
}
// A squeezable gas, as thick as its pressure packs it. The gas grid holds how much gas the air
// carries (what the sources add, carried along and fading); squeezed, the air is denser by
// exp(q / (c dt)²), q the pressure in cells² (a gas's pressure and density go together, and the
// flow's divergence is that density's rate along the flow: −soft (q − q₀) a step), and the gas
// in it with it. The packing is read from the pressure every step, never added up step by
// step: the pressure pushes back on itself, so it stays bounded and falls away when the push
// ends, and the gas's thickness with it. (Added up, exp(soft (q − q₀)) a step, every error in
// carrying q₀ was kept for good: where jets met, the gas grew by a third a step into white
// blobs while its pressure stood still.) a: gas, b: pressure.
fn sim_pack(pos: vec4<f32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let size = sim_place(pos.xy).size;
    let packed = exp(u_sim.grid.z * u_sim.k2.x * sim_ld(t_b, c).x / (size * size));
    return vec4<f32>(sim_ld(t_a, c).x * packed, 0.0, 0.0, 1.0);
}
// How fast the flow at cell `c` spins (radians a second, either way round). b: velocity.
fn sim_spin(c: vec2<i32>) -> f32 {
    let size = sim_place(vec2<f32>(c) + 0.5).size;
    let fr = sim_flux(c + SIM_X, sim_ld(t_b, c + SIM_X).xy);
    let fl = sim_flux(c - SIM_X, sim_ld(t_b, c - SIM_X).xy);
    let fu = sim_flux(c + SIM_Y, sim_ld(t_b, c + SIM_Y).xy);
    let fd = sim_flux(c - SIM_Y, sim_ld(t_b, c - SIM_Y).xy);
    return 0.5 * ((fr.y - fl.y) - (fu.x - fd.x)) / (size * size);
}
// What shaders read: the gas, its flow, and how fast it swirls, either way round, over the cell
// and the four beside it (a cell's own spin falls to nothing in a thin line wherever the swirl
// turns the other way, and a glow lit by it was scored with dark lines). a: gas, b: velocity.
fn sim_out(pos: vec4<f32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let s0 = sim_spin(c);
    let s1 = sim_spin(c + SIM_X);
    let s2 = sim_spin(c - SIM_X);
    let s3 = sim_spin(c + SIM_Y);
    let s4 = sim_spin(c - SIM_Y);
    let swirl = sqrt((s0 * s0 + s1 * s1 + s2 * s2 + s3 * s3 + s4 * s4) / 5.0);
    return vec4<f32>(sim_ld(t_a, c).x, sim_ld(t_b, c).xy, swirl);
}
// A grid emptied (a coarser grid's pressure, before its sweeps).
fn sim_clear(pos: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}

// The gas's colour carried as the gas is (`sim_dye`: sharp, spread, fading) and what the sources
// pour, each at its colour (`gas_colour`): red, green and blue times the coloured gas, and that
// gas. Gases of two colours that meet mix, as their amounts say; colours also mix by `k6.w`
// besides the gas's spread. a: colour, b: velocity.
fn sim_tint(pos: vec4<f32>) -> vec4<f32> {
    let dt = u_sim.grid.z;
    let c = vec2<i32>(floor(pos.xy));
    let at = sim_place(pos.xy);
    let v = sim_ld(t_b, c);
    let came = sim_back(t_b, pos.xy, v.xy, dt);
    var k = sim_sharp(t_a, t_b, came, 0.0);
    let x = vec2<f32>(1.0, 0.0);
    let y = vec2<f32>(0.0, 1.0);
    let around = sim_at(t_a, came + x, 0.0) + sim_at(t_a, came - x, 0.0)
        + sim_at(t_a, came + y, 0.0) + sim_at(t_a, came - y, 0.0)
        - 4.0 * sim_at(t_a, came, 0.0);
    k += min((u_sim.k3.x + u_sim.k6.w) * dt / (at.size * at.size), 0.24) * around;
    let poured = dt * max(gas_source(at.p).x, 0.0);
    let col = gas_colour(at.p);
    let share = clamp(col.a, 0.0, 1.0);
    k = k * exp(-u_sim.k.y * dt)
        + poured * share * vec4<f32>(clamp(col.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    return max(k, vec4<f32>(0.0)) * (1.0 - v.z);
}
// What shaders read of the colour: red, green, blue (linear) and how much of the gas is coloured.
// a: colour, b: gas.
fn sim_hue(pos: vec4<f32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let k = sim_ld(t_a, c);
    let g = sim_ld(t_b, c).x;
    if (k.w <= 1e-6) {
        return vec4<f32>(0.0);
    }
    let rgb = clamp(k.rgb / k.w, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(rgb, clamp(k.w / max(g, 1e-6), 0.0, 1.0));
}

// The gas as settling leaves it, after it was carried (`sim_settle`). a: gas, b: velocity.
fn sim_sink(pos: vec4<f32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let g = sim_ld(t_a, c).x + sim_settle(t_a, t_b, c).x;
    return vec4<f32>(max(g, 0.0), 0.0, 0.0, 1.0);
}
// The colour as settling leaves it, as the gas. a: colour, b: velocity.
fn sim_sink_tint(pos: vec4<f32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    return max(sim_ld(t_a, c) + sim_settle(t_a, t_b, c), vec4<f32>(0.0));
}
