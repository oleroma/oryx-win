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
// a: the spin averaged across x, c: what the small eddies took (`sim_taken`), handed on beside it
// (y) for the forces.
fn sim_whirl_y(pos: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(sim_blur(pos, SIM_Y, 0).x, sim_ld(t_c, vec2<i32>(floor(pos.xy))).x, 0.0, 0.0);
}

// A number in −1..1 from three (a hash: Jarzynski and Olano's PCG).
fn sim_hash(p: vec3<u32>) -> f32 {
    var v = p * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v = v ^ (v >> vec3<u32>(16u));
    v.x += v.y * v.z;
    return f32(v.x >> 8u) / 8388607.5 - 1.0;
}
// Value noise at `q` (lattice units): the hashes at the lattice's corners, blended by a quintic
// so its slope runs on smoothly across the lattice's lines (straight-line blending kinks there,
// and its curl jumped along straight lines through the liquid).
fn sim_noise(q: vec2<f32>, seed: u32) -> f32 {
    let i = floor(q);
    let t = q - i;
    let f = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let b = vec2<u32>(vec2<i32>(i) + vec2<i32>(1 << 20));
    let a = mix(sim_hash(vec3<u32>(b, seed)), sim_hash(vec3<u32>(b + vec2<u32>(1u, 0u), seed)), f.x);
    let d = mix(sim_hash(vec3<u32>(b + vec2<u32>(0u, 1u), seed)), sim_hash(vec3<u32>(b + vec2<u32>(1u, 1u), seed)), f.x);
    return mix(a, d, f.y);
}
// The noise's curl at `q` (lattice units), over a cell `h` lattice units wide, one dice's.
fn sim_noise_curl(q: vec2<f32>, h: f32, seed: u32) -> vec2<f32> {
    let dx = sim_noise(q + vec2<f32>(h, 0.0), seed) - sim_noise(q - vec2<f32>(h, 0.0), seed);
    let dy = sim_noise(q + vec2<f32>(0.0, h), seed) - sim_noise(q - vec2<f32>(0.0, h), seed);
    return vec2<f32>(dy, -dx);
}
// Stochastic backscatter: what the eddies too small for the grid give back to it. They took
// energy from the flow last step (½ |v|² a cell, `sim_thick_add`); a share `k8.w` of that comes
// back as a push free of divergence: the curl of a noise `k9.x` cells across that drifts on
// smoothly in time (from one dice to the next over SCATTER_TIME, `k9.z` of the way), so the
// small swirls keep their way a while as real eddies do. A push that keeps its way gives energy
// at its strength squared times how long it keeps it, so it is that much weaker per step
// (√(dt / SCATTER_TIME), `k9.w`): it gives back the share of what was taken, no more. How much
// was taken is read over the cell and its eight neighbours: one cell's own take jumps from cell
// to cell, and so did the push. Along the grid's own axes.
fn sim_backscatter(pos: vec4<f32>) -> vec2<f32> {
    if (u_sim.k8.w <= 0.0 || u_sim.k8.z <= 0.0) {
        return vec2<f32>(0.0);
    }
    let c = vec2<i32>(floor(pos.xy));
    var taken = 0.0;
    for (var j = -1; j <= 1; j += 1) {
        for (var i = -1; i <= 1; i += 1) {
            let n = sim_ld(t_a, c + vec2<i32>(i, j));
            var took = n.w;
            if (u_sim.k10.y > 0.5) {
                took = sim_ld(t_c, c + vec2<i32>(i, j)).y;
            }
            taken += max(took, 0.0) * (1.0 - step(0.5, n.z));
        }
    }
    let kick = sqrt(u_sim.k8.w * taken / 9.0 * u_sim.k9.w);
    let l = u_sim.k9.x;
    let q = pos.xy / l;
    let h = 0.5 / l;
    let seed = u32(u_sim.k9.y);
    let f = u_sim.k9.z;
    let w = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    // Two noises blended, each even and on its own: so the blend's strength stays even.
    let curl = sim_noise_curl(q, h, seed) * (1.0 - w) + sim_noise_curl(q, h, seed + 1u) * w;
    let even = sqrt((1.0 - w) * (1.0 - w) + w * w);
    // Quintic value noise of hashes even in −1..1 has a mean squared slope of 1.51 a lattice
    // unit: so its curl, over cells, is of unit strength on average.
    return curl * l / (sqrt(1.51) * even) * kick;
}

// Drag, eddies kept spinning, the app's sources and forces, the gas rising, and grip along walls.
// a: velocity, b: aux, c: the spin averaged over the whirls' width (and the eddies' take).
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
    // Drag (`sim_dragged`), and the small swirls the eddies give back (`sim_backscatter`).
    var v = sim_dragged(here.xy, c);
    if (here.z <= 0.0) {
        let back = sim_backscatter(pos);
        v += back.x * at.ex + back.y * at.ey;
    }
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
    // A liquid's pull tilts its level (`sim_tilted`) instead: it goes in with the pressure's push.
    let lift = select(u_sim.k2.w * aux.w * way, vec2<f32>(0.0), sim_lift_tilts());
    v += dt * (src.yz + lift);
    // Flow along a wall is held to the wall's own motion (a still wall slows it, a spinning one
    // drags it round).
    let wall_v = sim_solid_v(pos.xy);
    v = mix(wall_v, v, exp(-u_sim.k2.z * dt * sim_wall(t_b, c, 2)));
    let solid = clamp(src.w, 0.0, 1.0);
    return vec4<f32>(mix(v, wall_v, solid), solid, 0.0);
}

// How many times harder the floor holds a flow `v` than it holds a plain fluid: the layer is
// sheared through its depth, 3 |v| / depth at the floor, and a fluid that thickens or thins when
// sheared does so by that (as its viscosity does, `sim_thick_by`). 1 for a plain fluid.
fn sim_held_by(v: vec2<f32>) -> f32 {
    let shear = u_sim.k8.y * u_sim.k8.x * length(v);
    return pow(1.0 + shear * shear, 0.5 * (u_sim.k7.z - 1.0));
}

// The flow `v` after the step's drag, where the forces take it: a layer on a floor, the floor's
// hold as the layer's shear has it (`sim_held_by`), taken for the end of the step; with no floor
// the plain drag, unless the flow has viscosity (then both are friction solved together at the
// end of the step, `sim_thick_set`).
//
// Over a raised floor (`sim_floor`) the water is thinner, and a layer's floor holds it as one
// over its depth squared: thin water squeezes in only where the pressure pushes it hard. A
// thicker fluid (`gas_thickness`) is held harder, as its viscosity is (a layer's floor drag is
// 3 ν / d²).
fn sim_dragged(v: vec2<f32>, c: vec2<i32>) -> vec2<f32> {
    let dt = u_sim.grid.z;
    if (u_sim.k8.x > 0.0) {
        let thin = max(1.0 - sim_floor(c), 0.01);
        let drag = u_sim.k.z * gas_thickness(c);
        return v / (1.0 + drag * sim_held_by(v) / (thin * thin) * dt);
    }
    if (u_sim.k7.w < 0.5) {
        return v * exp(-u_sim.k.z * gas_thickness(c) * dt);
    }
    return v;
}

// The flow carried along itself, sharp: read where it came from through a cubic over the 4 × 4
// cells there (`sim_sharp`), which keeps eddies a few cells across. (Measured on eddies 6 cells
// across, engine 0.27: a corrected carry, MacCormack's, and a midpoint trace each kept within a
// hundredth of the same energy, and the correction with a wider limit grew it; so the carry is
// left as it is. What does wear a fast small eddy down is carrying and pressing in turn, once
// each a step: an eddy turning a quarter of a radian a step loses about 2 % of its energy a
// step.) What the carry smoothed away (the energy at the point it came from, less the energy
// that arrived) is kept for the next step's swirl. a: velocity.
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
    var moved = v;
    if (here.z > 0.0) {
        moved = mix(moved, sim_solid_v(pos.xy), here.z);
    }
    return vec4<f32>(moved, here.z, lost);
}
// Friction: the flow's viscosity (its neighbours drag it alike) and the drag of what it lies on,
// solved together for the end of the step (implicitly, so a thick liquid is as thick as it is
// whatever the step and the cells: an explicit step holds only ν dt / h² under a quarter):
// (1 + drag dt) v − dt ∇·(ν ∇v) = v*, v* the flow as carried. It is solved for the change
// δ = v − v*, which is nothing in a wall (a wall moves as it moves), on the grid and on the
// pressure solve's coarser grids (a multigrid cycle, as the pressure's: what a thick liquid drags
// along spans many cells).

// The drag the friction solve takes: all of it, but for a layer on a floor, whose drag the forces
// take (`sim_force`).
fn sim_solved_drag() -> f32 {
    return select(u_sim.k.z, 0.0, u_sim.k8.x > 0.0);
}

// How thick the flow is in each cell, as ν dt / h²: a power-law fluid (Carreau), the viscosity
// times (1 + (τ × shear rate)²)^((n − 1) / 2), τ its time (`k8.y`), so it thins (n below 1) or
// thickens (above) where stirred hard and is plain where still; and the eddies too small for the
// grid (a layer's 3D eddies, as big as it is deep), which mix it as an eddy viscosity of `k8.z`
// × its speed (Elder's). The shear is the flow's own
// across the grid and, for a layer on a floor, the shear through its depth too (3 |v| / depth at
// the floor). a: velocity (as carried).
fn sim_thick_by(pos: vec4<f32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let size = sim_place(pos.xy).size;
    let nu = sim_nu(c, size);
    return vec4<f32>((nu.x + nu.y) * u_sim.grid.z / (size * size), 0.0, 0.0, 0.0);
}
// Cell `c`'s viscosity, the fluid's own (x) and its small eddies' (y), design units² a second,
// from the flow in `t_a`.
fn sim_nu(c: vec2<i32>, size: f32) -> vec2<f32> {
    let here = sim_ld(t_a, c).xy;
    let gx = (sim_vel(t_a, c + SIM_X, here) - sim_vel(t_a, c - SIM_X, here)) / (2.0 * size);
    let gy = (sim_vel(t_a, c + SIM_Y, here) - sim_vel(t_a, c - SIM_Y, here)) / (2.0 * size);
    let shear2 = 2.0 * (gx.x * gx.x + gy.y * gy.y) + (gx.y + gy.x) * (gx.y + gy.x);
    let deep = u_sim.k8.x * u_sim.k8.x * dot(here, here);
    let own = u_sim.k4.w * gas_thickness(c)
        * pow(1.0 + u_sim.k8.y * u_sim.k8.y * (shear2 + deep), 0.5 * (u_sim.k7.z - 1.0));
    return vec2<f32>(own, u_sim.k8.z * length(here));
}
// What the solve starts from: what friction would change in a step taken explicitly (x, y), how
// thick the cell is (z, `sim_thick_by`) and how open (w: 0 a wall). a: velocity (as carried),
// b: how thick.
fn sim_thick_set(pos: vec4<f32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let here = sim_ld(t_a, c);
    let k = sim_ld(t_b, c).x;
    var change = -sim_solved_drag() * u_sim.grid.z * here.xy;
    let sides = array<vec2<i32>, 4>(SIM_X, -SIM_X, SIM_Y, -SIM_Y);
    for (var s = 0; s < 4; s++) {
        let next = c + sides[s];
        change += 0.5 * (k + sim_ld(t_b, next).x) * (sim_vel(t_a, next, here.xy) - here.xy);
    }
    let open = 1.0 - step(0.5, here.z);
    return vec4<f32>(change * open, k, open);
}
// What cell `c`'s four neighbours ask of its change, each by how thick the side between them is,
// and the sides' sum: a wall's change is none; past an open edge nothing drags. a: the change,
// b: its aux (`sim_thick_set`'s, or a coarser grid's).
fn sim_thick_round(c: vec2<i32>, k: f32) -> vec3<f32> {
    let n = sim_size(t_a);
    var sum = vec3<f32>(0.0);
    let sides = array<vec2<i32>, 4>(SIM_X, -SIM_X, SIM_Y, -SIM_Y);
    for (var s = 0; s < 4; s++) {
        let next = c + sides[s];
        if (!sim_in(next, n)) {
            continue;
        }
        let aux = sim_cell(t_b, next);
        let side = 0.5 * (k + aux.z);
        sum += vec3<f32>(side * aux.w * sim_cell(t_a, next).xy, side);
    }
    return sum;
}
// Half a sweep of the change (as `sim_sweep`), on the grid or a coarser one. a: the change,
// b: its aux.
fn sim_thick_sweep(pos: vec4<f32>, colour: i32) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let here = textureLoad(t_a, c, 0).xy;
    let aux = textureLoad(t_b, c, 0);
    if (aux.w < 0.5) {
        return vec4<f32>(0.0);
    }
    if (((c.x + c.y) & 1) != colour) {
        return vec4<f32>(here, 0.0, 0.0);
    }
    let round = sim_thick_round(c, aux.z);
    let settled = (aux.xy + round.xy) / (1.0 + sim_solved_drag() * u_sim.grid.z + round.z);
    return vec4<f32>(settled, 0.0, 0.0);
}
fn sim_thick_red(pos: vec4<f32>) -> vec4<f32> {
    return sim_thick_sweep(pos, 0);
}
fn sim_thick_black(pos: vec4<f32>) -> vec4<f32> {
    return sim_thick_sweep(pos, 1);
}
// What the change leaves unsettled in cell `c` (none in a wall, none past the grid). a: the
// change, b: its aux.
fn sim_thick_left(c: vec2<i32>) -> vec2<f32> {
    let aux = sim_cell(t_b, c);
    if (aux.w < 0.5) {
        return vec2<f32>(0.0);
    }
    let round = sim_thick_round(c, aux.z);
    return aux.xy + round.xy - (1.0 + sim_solved_drag() * u_sim.grid.z + round.z) * sim_cell(t_a, c).xy;
}
// The next coarser grid's aux: what its finer cells (the four from `2 c` on, as many as the
// finer grid has) left unsettled, their mean; how thick, their mean over 4 (the coarser cell is
// twice as big); and open only if all of it is: a coarser cell half wall, counted as liquid, asks
// for a change beside the wall the finer grid can't make, and a thick liquid's coarser answer
// there overshot, more each cycle, until the flow beside the walls ran away. a: the finer
// change, b: its aux.
fn sim_thick_rest(pos: vec4<f32>) -> vec4<f32> {
    let big = vec2<i32>(floor(pos.xy));
    let n = sim_size(t_a);
    var left = vec2<f32>(0.0);
    var thick = 0.0;
    var open = 0.0;
    var cells = 0.0;
    for (var k = 0; k < 4; k++) {
        let c = 2 * big + vec2<i32>(k & 1, k >> 1u);
        if (!sim_in(c, n)) {
            continue;
        }
        let aux = sim_cell(t_b, c);
        left += sim_thick_left(c);
        thick += aux.z;
        open += aux.w;
        cells += 1.0;
    }
    let all = max(cells, 1.0);
    return vec4<f32>(left / all, 0.25 * thick / all, step(0.999, open / all));
}
// The coarser grid's answer added to the change, read straight-line between its cells (a wall's
// is none; past the grid, the nearest cells stand for it). a: the change, b: the coarser
// change, c: the change's aux.
fn sim_thick_lift(pos: vec4<f32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let here = textureLoad(t_a, c, 0).xy;
    if (textureLoad(t_c, c, 0).w < 0.5) {
        return vec4<f32>(0.0);
    }
    let q = pos.xy * 0.5 - 0.5;
    let i = vec2<i32>(floor(q));
    let w = sim_shares(q - floor(q));
    let n = sim_size(t_b);
    var sum = vec2<f32>(0.0);
    var all = 0.0;
    for (var k = 0; k < 4; k++) {
        let at = i + vec2<i32>(k & 1, k >> 1u);
        if (sim_in(at, n)) {
            sum += w[k] * sim_cell(t_b, at).xy;
            all += w[k];
        }
    }
    return vec4<f32>(here + sum / max(all, 1e-4), 0.0, 0.0);
}
// The flow with friction's change. a: velocity (as carried), b: the change.
// With backscatter (`k8.w`), what the small eddies took from the cell this step (w: their share
// of the energy friction took, ½ |v|² before less after) is kept for the next step's forces
// (`sim_backscatter`); else, and where Swirl is on too (`k10.y`: the eddies' take is then kept in
// a grid of its own, `sim_taken`), w stays what the carry smoothed away, which is Swirl's to
// put back.
fn sim_thick_add(pos: vec4<f32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let here = sim_ld(t_a, c);
    var v = here.xy + sim_ld(t_b, c).xy;
    var w = here.w;
    if (u_sim.k8.w > 0.0 && u_sim.k8.z > 0.0 && u_sim.k10.y < 0.5) {
        w = sim_eddies_took(c, sim_place(pos.xy).size, here, v);
    }
    if (here.z > 0.0) {
        v = mix(v, sim_solid_v(pos.xy), here.z);
    }
    return vec4<f32>(v, here.z, w);
}

// What the small eddies took from cell `c` in friction, which left its flow `here` (z: solid) at
// `v`: their share of the energy it lost. a: velocity (as carried).
fn sim_eddies_took(c: vec2<i32>, size: f32, here: vec4<f32>, v: vec2<f32>) -> f32 {
    let nu = sim_nu(c, size);
    let share = nu.y / max(nu.x + nu.y, 1e-12);
    return max(0.5 * (dot(here.xy, here.xy) - dot(v, v)), 0.0) * share * (1.0 - step(0.5, here.z));
}
// That, in a grid of its own (Swirl and Backscatter both on). a: velocity (as carried), b: the
// change.
fn sim_taken(pos: vec4<f32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let here = sim_ld(t_a, c);
    let v = here.xy + sim_ld(t_b, c).xy;
    return vec4<f32>(sim_eddies_took(c, sim_place(pos.xy).size, here, v), 0.0, 0.0, 0.0);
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

// How high the floor the app fed (`sim_feed`'s w) stands under cell `c`, of the rest depth: the
// water at rest is that much thinner there, its top level with the rest (0: none fed).
fn sim_floor(c: vec2<i32>) -> f32 {
    if (u_sim.k10.x <= 0.0 || sim_is_ring()) {
        return 0.0;
    }
    let n = vec2<i32>(textureDimensions(t_feed));
    if (n.x < 2 || any(c < vec2<i32>(0)) || any(c >= n)) {
        return 0.0;
    }
    return clamp(textureLoad(t_feed, c, 0).w, 0.0, 1.0) * u_sim.k10.x;
}

// How much of the side between cells `c` and `n` a floor under it leaves open (`sim_floor`: 1 none).
fn sim_side_open(c: vec2<i32>, n: vec2<i32>) -> f32 {
    return 1.0 - 0.5 * (sim_floor(c) + sim_floor(n));
}

// Divergence, spin, solid and gas. What the pressure solve takes is the divergence less the mass
// a cell holds past its rest (ρ − 1, as h² / dt of flow): the pressure then pushes the flow so the
// cell ends the step with what the material lets it hold (∇²q − (h / c dt)² q = div −
// (ρ − 1) h² / dt). a: velocity, b: gas, c: mass (ρ − 1).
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
    // What leaves across the four sides (`sim_side_flow`), the mass's own sides: what the pressure
    // takes away is exactly what moves the mass; each as much of it as a floor under the side lets
    // through (`sim_side_open`), as the sweeps weigh them (`sim_face`).
    let div = sim_side_open(c, c + SIM_X) * sim_side_flow(t_a, c, SIM_X)
        + sim_side_open(c, c - SIM_X) * sim_side_flow(t_a, c, -SIM_X)
        + sim_side_open(c, c + SIM_Y) * sim_side_flow(t_a, c, SIM_Y)
        + sim_side_open(c, c - SIM_Y) * sim_side_flow(t_a, c, -SIM_Y);
    let size = sim_place(pos.xy).size;
    let spin = 0.5 * ((fr.y - fl.y) - (fu.x - fd.x)) / (size * size);
    // What the pressure has to undo: squeezable, the mass the flow packed in (carried,
    // `sim_carry_second`); sealed, the fluid can't be packed at all, and the pressure takes away
    // what the flow would pack.
    var packed = div;
    if (sim_squeezable()) {
        // The mass a cell holds past its rest, which the pressure pushes off (the mass, kept,
        // moves only by the pressure's push). A raised floor only holds the water back
        // (`sim_dragged`): it pushes none away, so no water piles round the text in a ring a
        // cell coarse beside the letters' own edge, which the look draws at each pixel (Olex
        // 2026-12-17: "same double depth problem swipely had", "banding").
        let over = sim_ld(t_c, c).x;
        packed = mix(-over * size * size / max(u_sim.grid.z, 1e-6), div, here.z);
    }
    return vec4<f32>(packed, spin, here.z, sim_ld(t_b, c).x);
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
// How many of the grid's cells one of grid `t`'s cells is across: 2, 4, 8… on the coarser grids
// (each has half the cells of the one before, an odd count's last cell kept as a cell of its
// own, so the counts' ratio is a little under it).
fn sim_span(t: texture_2d<f32>) -> f32 {
    return exp2(round(log2(f32(sim_n().x) / f32(sim_size(t).x))));
}
// How much of cell `c`, of a grid whose cells are `span` of the grid's across, lies inside the
// grid, across and down: all of it (1), but for the last cell of a count that was odd on a finer
// grid, which holds one finer cell where the others hold two (a half, or less on coarser grids).
fn sim_held(c: vec2<i32>, span: f32) -> vec2<f32> {
    var held = clamp(vec2<f32>(sim_n()) / span - vec2<f32>(c), vec2<f32>(0.0), vec2<f32>(1.0));
    if (sim_is_ring()) {
        held.x = 1.0;
    }
    return held;
}
// How soft the flow is to squeeze in cell `c` of grid `t`: a coarser grid's cells are 2, 4… of
// the grid's across, and the softness goes by the cell's area (what of it lies inside the grid).
fn sim_soft(t: texture_2d<f32>, c: vec2<i32>) -> f32 {
    let k = sim_span(t);
    let held = sim_held(c, k);
    return u_sim.k2.x * k * k * held.x * held.y;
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
// How much fluid a side between cell `c` and `n` carries per push, over rest (its two cells'
// mean mass, read from `m`; past an open edge, the cell's own). The pressure pushes fluid across
// a side by its difference there, and the push moves as much mass as the side holds: the
// textbook shallow-water solve (Casulli), so where the fluid is packed the pressure moves more of
// it, and a side running dry moves none. Sealed, the mass is at rest: every side 1.
//
// A floor under the side (`sim_floor`, the text's or an icon's, as deep as Depth leaves the water
// there) narrows it: the water over it is that much thinner, and a side passes as much as the
// water's depth across it (flux = speed × depth). At Depth 0 the floor stands at the surface and
// the side passes nothing: the liquid goes round, as round a wall, but the floor slopes up to it
// over the zone's soft edge (Depth slope), so the flow thins and slows smoothly on the way (Olex
// 2026-12-17: "where depth is 0, water cant pass there, so it naturally avoids that zone"; "wall
// but its still has smooth transition"). It pushes no water off: the drawn dip is the look's.
fn sim_face(m: texture_2d<f32>, c: vec2<i32>, n: vec2<i32>) -> f32 {
    let open = sim_side_open(c, n);
    if (!sim_squeezable()) {
        return open;
    }
    let here = max(1.0 + sim_ld(m, c).x, 0.0);
    if (!sim_inside(n)) {
        return here * open;
    }
    return 0.5 * (here + max(1.0 + sim_ld(m, n).x, 0.0)) * open;
}
fn sim_faces(m: texture_2d<f32>, c: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(sim_face(m, c, c + SIM_X), sim_face(m, c, c - SIM_X),
        sim_face(m, c, c + SIM_Y), sim_face(m, c, c - SIM_Y));
}
// The four neighbours' pressures, each by how much its side carries (`sim_faces`), and the sides'
// sum. a: pressure, b: aux, c: mass.
fn sim_round(c: vec2<i32>, p: f32) -> vec2<f32> {
    let w = sim_faces(t_c, c);
    let q = vec4<f32>(sim_p(t_a, t_b, c + SIM_X, p, 2), sim_p(t_a, t_b, c - SIM_X, p, 2),
        sim_p(t_a, t_b, c + SIM_Y, p, 2), sim_p(t_a, t_b, c - SIM_Y, p, 2));
    return vec2<f32>(dot(w, q), w.x + w.y + w.z + w.w);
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
    let round = sim_round(c, p);
    // No side open (sealed, under a floor at the surface): nothing pushes in or out of it.
    if (round.y + soft < 1e-4) {
        return vec4<f32>(0.0);
    }
    let settled = (round.x - textureLoad(t_b, c, 0).x) / (round.y + soft);
    return vec4<f32>(mix(p, settled, u_sim.k3.y), 0.0, 0.0, 0.0);
}
// The last step's pressure, a push over that step, scaled to this step's length (`k5.z`): where
// the sweeps start. a: pressure.
fn sim_rescale(pos: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(textureLoad(t_a, vec2<i32>(floor(pos.xy)), 0).x * u_sim.k5.z, 0.0, 0.0, 0.0);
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
    let open = (1.0 - sim_cell(t_b, c).z) * sim_face(t_c, c, to);
    if (!sim_in(to, sim_size(t_b))) {
        return open * (1.0 - sim_past(to));
    }
    return open * (1.0 - sim_cell(t_b, to).z);
}
// How open a coarser cell's side to the outside is, made of a finer side `k` that leads out.
// Past an open edge the pressure is none a cell from the edge cell's middle, on every grid: a
// coarser cell's middle is `shift` finer cells further in than its finer cell's (half a cell
// for a whole coarser cell, so its side out is more open than 1: the pin is nearer than its own
// cell's width; none for a last cell that holds just the one finer cell).
fn sim_pinned(k: f32, shift: f32) -> f32 {
    if (k < 1e-4) {
        return 0.0;
    }
    return 2.0 / (1.0 / k + shift);
}
// The side of finer cell `c` toward `dir` (+x or +y): the grid's own (`fine`: from its walls and
// mass, b: aux, c: mass), or a coarser grid's, kept in its aux's channel `ch` (b).
fn sim_finer_side(c: vec2<i32>, dir: vec2<i32>, ch: i32, fine: bool) -> f32 {
    if (fine) {
        return sim_side(c, c + dir);
    }
    return sim_cell(t_b, c)[ch];
}
// How open the side toward `dir` (+x or +y; `ch` 1 or 2, the aux's channel that keeps it) is of
// the coarser cell made of the finer cells from `c` on: `c`, the next along x, the next along y
// and the one across, as many of them as the finer grid has. (Every finer cell is in a coarser
// one. An odd count's last cells had none: what the sweeps left unsettled there was handed to no
// coarser grid, and where they held fluid shut in by walls the coarser answer no longer fitted
// it; started from the last step's pressure, the error grew step by step and a sealed liquid
// stirred near its wall ran away.)
//
// Between two coarser cells it is as open as the finer sides it is made of, over how far apart
// the cells' middles are (a last cell that holds less is nearer). The grid's last cell's side
// leads out (`sim_pinned`). b: the finer grid's aux.
fn sim_join(c: vec2<i32>, dir: vec2<i32>, ch: i32, fine: bool) -> f32 {
    let n = sim_size(t_b);
    let span = sim_span(t_b);
    let big = c / 2;
    let ring_x = sim_is_ring() && dir.x == 1;
    let last = !ring_x && dot(c + 2 * dir, dir) >= dot(n, dir);
    let across = SIM_X + SIM_Y - dir;
    let held = dot(sim_held(big, 2.0 * span), vec2<f32>(dir));
    var sum = 0.0;
    for (var r = 0; r < 2; r++) {
        var e = c + r * across;
        if (!sim_in(e, n)) {
            continue;
        }
        if (!last) {
            sum += sim_finer_side(e + dir, dir, ch, fine);
            continue;
        }
        if (sim_in(e + dir, n)) {
            e += dir;
        }
        let shift = held - 0.5 * dot(sim_held(e, span), vec2<f32>(dir));
        sum += sim_pinned(sim_finer_side(e, dir, ch, fine), shift);
    }
    if (last) {
        return 0.5 * sum;
    }
    let apart = (1.0 + dot(sim_held(c + 2 * dir, span), vec2<f32>(dir)))
        / (1.0 + dot(sim_held(big + dir, 2.0 * span), vec2<f32>(dir)));
    return 0.5 * sum * apart;
}
// How open the side out across the grid's low edge (back along `dir`, +x or +y) is of the
// coarser cell made of the finer cells from `c` on: of `c` and the next along the edge, as many
// as the finer grid has. `fine`: the grid's own sides; else a coarser grid's, kept in its aux's
// w. b: the finer grid's aux.
fn sim_low(c: vec2<i32>, dir: vec2<i32>, fine: bool) -> f32 {
    let across = SIM_X + SIM_Y - dir;
    var sum = 0.0;
    for (var r = 0; r < 2; r++) {
        let e = c + r * across;
        if (!sim_in(e, sim_size(t_b))) {
            continue;
        }
        var k = sim_cell(t_b, e).w;
        if (fine) {
            k = sim_side(e, e - dir);
        }
        sum += sim_pinned(k, 0.5);
    }
    return 0.5 * sum;
}
// What the pressure leaves unsettled in the grid's cell `c` (none in a wall, whose pressure no
// gas feels, and none past the grid). a: pressure, b: aux.
fn sim_left(c: vec2<i32>) -> f32 {
    if (!sim_in(c, sim_size(t_a))) {
        return 0.0;
    }
    let here = sim_cell(t_a, c);
    let aux = sim_cell(t_b, c);
    let soft = u_sim.k2.x;
    let round = sim_round(c, here.x);
    let left = aux.x - round.x + (round.y + soft) * here.x;
    return left * (1.0 - aux.z);
}
// The first coarser grid's aux, from the grid's own. a: pressure, b: aux.
fn sim_rest(pos: vec4<f32>) -> vec4<f32> {
    let big = vec2<i32>(floor(pos.xy));
    let c = 2 * big;
    let d = c + vec2<i32>(1, 1);
    let left = sim_left(c) + sim_left(c + SIM_X) + sim_left(c + SIM_Y) + sim_left(d);
    var low = vec2<f32>(0.0);
    if (big.y == 0) {
        low += vec2<f32>(sim_low(c, SIM_Y, true), 1.0);
    }
    if (big.x == 0 && !sim_is_ring()) {
        low += vec2<f32>(sim_low(c, SIM_X, true), 1.0);
    }
    return vec4<f32>(left, sim_join(c, SIM_X, 1, true), sim_join(c, SIM_Y, 2, true),
        low.x / max(low.y, 1.0));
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
    let soft = sim_soft(t_a, c);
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
// The coarsest grid's pressure swept in one pass, by one workgroup (`cs_sim_bottom`): its
// SIM_BOTTOM_SWEEPS sweeps (`sim_sweep2`, the red half then the black) on the grid held in the
// workgroup's memory, twice (each half reads one and writes the other, as a pass reads a grid
// and writes another). Each pass cost the graphics chip as much as a big grid's, and the
// coarsest is a few dozen cells. The same arithmetic as the passes', to the bit.
// a: its pressure (none), b: its aux.
const SIM_BOTTOM_GROUP: i32 = 256;
var<workgroup> sim_bottom: array<f32, 2 * SIM_BOTTOM_MOST>;
// The pressure in cell `c` of the coarsest grid's copy at `src` (as `sim_coarse`: none past
// the edge).
fn sim_bottom_at(src: i32, c: vec2<i32>, n: vec2<i32>) -> f32 {
    if (!sim_in(c, n)) {
        return 0.0;
    }
    return sim_bottom[src + c.y * n.x + ((c.x % n.x) + n.x) % n.x];
}
@compute @workgroup_size(16, 16)
fn cs_sim_bottom(@builtin(local_invocation_index) lid: u32) {
    let n = sim_size(t_a);
    let count = n.x * n.y;
    for (var j = i32(lid); j < count; j += SIM_BOTTOM_GROUP) {
        sim_bottom[j] = textureLoad(t_a, vec2<i32>(j % n.x, j / n.x), 0).x;
    }
    workgroupBarrier();
    let over = select(u_sim.k3.y, u_sim.k4.y, n.x == i32(u_sim.k4.z));
    for (var half = 0; half < 2 * SIM_BOTTOM_SWEEPS; half++) {
        let src = (half & 1) * SIM_BOTTOM_MOST;
        let dst = SIM_BOTTOM_MOST - src;
        for (var j = i32(lid); j < count; j += SIM_BOTTOM_GROUP) {
            let c = vec2<i32>(j % n.x, j / n.x);
            let p = sim_bottom[src + j];
            var now = p;
            if (((c.x + c.y) & 1) == (half & 1)) {
                let k = sim_sides(c);
                let all = k.x + k.y + k.z + k.w;
                let live = step(1e-4, all);
                let asked = k.x * sim_bottom_at(src, c + SIM_X, n)
                    + k.y * sim_bottom_at(src, c - SIM_X, n)
                    + k.z * sim_bottom_at(src, c + SIM_Y, n)
                    + k.w * sim_bottom_at(src, c - SIM_Y, n);
                let soft = sim_soft(t_a, c);
                let settled = (asked - textureLoad(t_b, c, 0).x) / max(all + soft, 1e-4);
                now = mix(p, settled, over) * live;
            }
            sim_bottom[dst + j] = now;
        }
        workgroupBarrier();
    }
    for (var j = i32(lid); j < count; j += SIM_BOTTOM_GROUP) {
        let c = vec2<i32>(j % n.x, j / n.x);
        let k = sim_sides(c);
        let live = step(1e-4, k.x + k.y + k.z + k.w);
        textureStore(o_1, c, vec4<f32>(sim_bottom[j], live, 0.0, 0.0));
    }
}
// What a coarser grid's pressure leaves unsettled in its cell `c` (none past the grid).
// a: its pressure, b: its aux.
fn sim_left2(c: vec2<i32>) -> f32 {
    if (!sim_in(c, sim_size(t_a))) {
        return 0.0;
    }
    let k = sim_sides(c);
    let soft = sim_soft(t_a, c);
    return sim_cell(t_b, c).x - sim_asked(c, k)
        + (k.x + k.y + k.z + k.w + soft) * sim_cell(t_a, c).x;
}
// The next coarser grid's aux, from a coarser grid's. a: pressure, b: aux.
fn sim_rest2(pos: vec4<f32>) -> vec4<f32> {
    let big = vec2<i32>(floor(pos.xy));
    let c = 2 * big;
    let d = c + vec2<i32>(1, 1);
    let left = sim_left2(c) + sim_left2(c + SIM_X) + sim_left2(c + SIM_Y) + sim_left2(d);
    var low = vec2<f32>(0.0);
    if (big.y == 0) {
        low += vec2<f32>(sim_low(c, SIM_Y, false), 1.0);
    }
    if (big.x == 0 && !sim_is_ring()) {
        low += vec2<f32>(sim_low(c, SIM_X, false), 1.0);
    }
    return vec4<f32>(left, sim_join(c, SIM_X, 1, false), sim_join(c, SIM_Y, 2, false),
        low.x / max(low.y, 1.0));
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

// How fast the gas blurs in cell `c`, design units² a second: its spread, `more` (its colours'
// mixing) and its small eddies' mixing (the eddy viscosity, `k8.z` × the speed, over the
// turbulent Schmidt number, 0.7: eddies mix what they carry a little faster than they mix the
// flow), the eddies' at most SIM_EDDIES_MOST of a cell a step. b: velocity.
const SIM_EDDIES_MOST: f32 = 0.24;
fn sim_spread_in(c: vec2<i32>, more: f32) -> f32 {
    let size = sim_place(vec2<f32>(c) + 0.5).size;
    let eddies = u_sim.k8.z * length(sim_ld(t_b, c).xy) / 0.7;
    return u_sim.k3.x + more + min(eddies, SIM_EDDIES_MOST * size * size / u_sim.grid.z);
}
// One stage of the blur (`k11`: what it keeps of the stage before it and of the one before that,
// and the share of the step it blurs by): what crosses each of the cell's sides, from the fuller
// cell to the emptier, so gas is only moved, never made. Nothing crosses a wall; past an open edge
// there is none. The stages together take the whole step's blur (Runge, Kutta and Legendre's:
// `s` of them stay smooth over (s² + s) / 2 times what one could, Meyer and others 2012), so it
// is as wide as asked on any grid. The gas has already been carried: blurred where it is, and
// not where it came from, a puff that had moved on lost gas its cells no longer held, and
// the cut-off at 0 made it up, into checkered white blobs. a: the stage before, b: velocity,
// c: the one before that.
fn sim_spread_stage(pos: vec4<f32>, more: f32) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let here = sim_ld(t_a, c);
    let open = 1.0 - sim_ld(t_b, c).z;
    let size = sim_place(pos.xy).size;
    let own = sim_spread_in(c, more);
    let sides = array<vec2<i32>, 4>(SIM_X, -SIM_X, SIM_Y, -SIM_Y);
    var sum = vec4<f32>(0.0);
    for (var k = 0; k < 4; k++) {
        let n = c + sides[k];
        if (!sim_inside(n)) {
            // (A ring's inner edge is the body it is round.)
            if (!(sim_is_ring() && n.y < 0)) {
                sum -= own * here;
            }
            continue;
        }
        sum += 0.5 * (own + sim_spread_in(n, more)) * (1.0 - sim_ld(t_b, n).z)
            * (sim_ld(t_a, n) - here);
    }
    let by = u_sim.k11.z * u_sim.grid.z / (size * size) * open;
    return max(u_sim.k11.x * here + u_sim.k11.y * sim_ld(t_c, c) + by * sum, vec4<f32>(0.0));
}
fn sim_spread(pos: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(sim_spread_stage(pos, 0.0).x, 0.0, 0.0, 1.0);
}
// The colour's: mixing by `k6.w` besides the gas's spread.
fn sim_spread_tint(pos: vec4<f32>) -> vec4<f32> {
    return sim_spread_stage(pos, u_sim.k6.w);
}

// How many times over a gas fades in a step to be made anew each step (MADE_ANEW in
// engine/rust/src/gpu/mod.rs).
const SIM_MADE_ANEW: f32 = 16.0;

// The gas carried along the flow (sharp), fading, and what the sources add.
// a: gas, b: velocity.
fn sim_dye(pos: vec4<f32>) -> vec4<f32> {
    let dt = u_sim.grid.z;
    let c = vec2<i32>(floor(pos.xy));
    let at = sim_place(pos.xy);
    let v = sim_ld(t_b, c);
    // (A gas made anew each step, a liquid's, keeps nothing to carry.)
    var g = 0.0;
    if (u_sim.k.y * dt <= SIM_MADE_ANEW) {
        let came = sim_back(t_b, pos.xy, v.xy, dt);
        g = sim_sharp(t_a, t_b, came, 0.0).x * exp(-u_sim.k.y * dt);
    }
    g += dt * max(gas_source(at.p).x, 0.0);
    return vec4<f32>(max(g, 0.0) * (1.0 - v.z), 0.0, 0.0, 1.0);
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
// What shaders read: the gas (its amount where the air is as packed as it is: the gas carried times
// the mass, ρ), its flow, and how fast it swirls, either way round, over the cell and the four
// beside it (a cell's own spin falls to nothing in a thin line wherever the swirl turns the other
// way, and a glow lit by it was scored with dark lines). a: gas, b: velocity, c: mass (ρ − 1).
fn sim_out(pos: vec4<f32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    var swirl = 0.0;
    if (u_sim.k11.w < 0.5) {
        let s0 = sim_spin(c);
        let s1 = sim_spin(c + SIM_X);
        let s2 = sim_spin(c - SIM_X);
        let s3 = sim_spin(c + SIM_Y);
        let s4 = sim_spin(c - SIM_Y);
        swirl = sqrt((s0 * s0 + s1 * s1 + s2 * s2 + s3 * s3 + s4 * s4) / 5.0);
    }
    return vec4<f32>(sim_ld(t_a, c).x * max(1.0 + sim_ld(t_c, c).x, 0.0), sim_ld(t_b, c).xy, swirl);
}
// A grid emptied (a coarser grid's pressure, before its sweeps).
fn sim_clear(pos: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}

// The gas's colour carried as the gas is (`sim_dye`: sharp, fading) and what the sources
// pour, each at its colour (`gas_colour`): red, green and blue times the coloured gas, and that
// gas. Gases of two colours that meet mix, as their amounts say (`sim_spread_tint`).
// a: colour, b: velocity.
fn sim_tint(pos: vec4<f32>) -> vec4<f32> {
    let dt = u_sim.grid.z;
    let c = vec2<i32>(floor(pos.xy));
    let at = sim_place(pos.xy);
    let v = sim_ld(t_b, c);
    let came = sim_back(t_b, pos.xy, v.xy, dt);
    var k = sim_sharp(t_a, t_b, came, 0.0);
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

// The flow across a cell's side. Each side's flow (outward from cell `c` toward `o`, flux units:
// design units² a second) is the mean of the two cells' (a wall's side: the wall's own motion, so
// nothing crosses a still wall and a moving one pushes the fluid); the divergence is their sum,
// and the mass moves by the same sides less the pressure's push across each (its compact
// difference, as the sweeps solve it: Rhie and Chow). So the mass moves by exactly the flow the
// pressure made, and no chequered pattern can hide between the cells. t: velocity.
fn sim_side_flow(t: texture_2d<f32>, c: vec2<i32>, o: vec2<i32>) -> f32 {
    let here = sim_ld(t, c);
    let next = c + o;
    let mid = vec2<f32>(c) + 0.5 + 0.5 * vec2<f32>(o);
    let side = sim_place(mid);
    let out_dir = select(side.ey, side.ex, o.y == 0) * f32(o.x + o.y);
    // A ring's inner edge is the body it is round: still for the gas there, as a wall's side.
    if (!sim_inside(next) && sim_is_ring() && next.y < 0) {
        return 0.0;
    }
    if (!sim_inside(next)) {
        return dot(here.xy, out_dir) * side.size;
    }
    let w = sim_ld(t, next);
    if (w.z > 0.5) {
        return dot(sim_solid_v(vec2<f32>(next) + 0.5), out_dir) * side.size;
    }
    return dot(0.5 * (here.xy + w.xy), out_dir) * side.size;
}

// The mass. Each cell holds ρ (1 at rest; kept as ρ − 1, so a new grid is at rest): a liquid
// layer's depth over its rest depth, or the air's density. It moves in two parts. First the flow
// before the pressure's push carries it (`sim_carry_x`, `sim_carry_y`): each side between two
// cells passes the mass that flow sweeps across in the step, `u dt` of the upwind cells along the
// line (whole cells, then a share of the next: a flux of the swept mass, Lin and Rood), at any
// speed. Both cells beside a side work it out alike, so what leaves one arrives in the next and
// the total changes only through an open edge. Nothing crosses into or out of a wall, and a line
// of upwind cells ends at a wall. Then the pressure, solved to undo what that carry packed
// (`sim_div`), pushes the fluid across each side by the pressure difference there (`sim_mass`),
// and its push is what moves the mass: unsqueezable, the mass is back at rest after every step
// whatever the speed.
//
// The carry never takes from a cell more than it holds, so the mass is kept to the last drop
// however the flow tears at it. Along a line of cells, each side sweeps the fluid from where it
// was a step ago up to the side; a cell ends up with what lay between the places its two sides
// swept from. Where the flow pulls apart by more than a cell a step, those places would cross
// (the side ahead sweeping from behind where the side behind sweeps from), each side would take
// the fluid between them, and a cell would give more than it has. So the sides' reaches are
// first uncrossed (`sim_uncrossed`): no side sweeps from behind where the side behind it does,
// the cells between them end the step empty, and every drop is swept exactly once.
//
// The mass is swept along one way and then along the other (across then down, and the next step
// down then across), so a flow running aslant carries it aslant at any speed. The first sweep
// leaves each cell the fluid of a stretch of its line, 1 + in − out cells long: its volume
// (`sim_carry_first`). The second sweeps that fluid by its volume: a cell the first squeezed to
// half is emptied by half a cell's reach (`sim_swept`, `sim_carry_second`), and its sides are
// uncrossed by those volumes. So a flow that squeezes one way as much as it stretches the other
// (any flow that packs nothing) leaves an even layer even, and both sweeps together never ask a
// cell for more than it holds.
//
// (Before, each side swept as its own flow said, across and down at once, and a cell asked for
// more than it held and was swept in gave only a share; its neighbours, counting on all of it,
// then went below empty and were put back at empty: mass from nowhere. A layer torn open, by a
// hard shake or by its own weight under Gravity 1 falling on a dry patch, made mass every step,
// a thousand times the layer within a second.)

// Whether the fluid can be packed at all (its pressure waves have a speed): sealed, it is at rest
// mass everywhere, always.
fn sim_squeezable() -> bool {
    return u_sim.k2.x > 0.0;
}

// The most cells a side's flow sweeps across in a step.
const SIM_SWEPT_MOST: i32 = 32;

// A cell's mass for the sweep (mass units, ρ h²), and whether fluid can come from it: a wall's
// can't; past an open edge, the still air at rest mass. a: mass (ρ − 1), b: velocity (walls).
fn sim_mass_of(c: vec2<i32>) -> vec2<f32> {
    let size = sim_place(vec2<f32>(c) + 0.5).size;
    if (!sim_inside(c)) {
        if (sim_is_ring() && c.y < 0) {
            return vec2<f32>(0.0, 0.0);
        }
        return vec2<f32>(size * size, 1.0);
    }
    if (sim_ld(t_b, c).z > 0.5) {
        return vec2<f32>(0.0, 0.0);
    }
    return vec2<f32>(max(1.0 + sim_ld(t_a, c).x, 0.0) * size * size, 1.0);
}
// Whether cell `c` holds fluid: inside the grid and no wall. t: velocity.
fn sim_fluid(t: texture_2d<f32>, c: vec2<i32>) -> bool {
    return sim_inside(c) && sim_ld(t, c).z < 0.5;
}
// Whether the side between cell `c` and `c + o` is a wall's: one of the two is a wall (or both
// are, or the body a ring is round). Its reach is the wall's own and no other side's changes
// it. t: velocity.
fn sim_wall_side(t: texture_2d<f32>, c: vec2<i32>, o: vec2<i32>) -> bool {
    let next = c + o;
    if (sim_is_ring() && (c.y < 0 || next.y < 0)) {
        return true;
    }
    return (sim_inside(c) && !sim_fluid(t, c)) || (sim_inside(next) && !sim_fluid(t, next));
}
// How far the flow before the pressure's push carries the fluid across the side between cell `c`
// and `c + o` (`o` +x or +y) this step, in cells toward `c + o` (below 0: back toward `c`); and
// whether the side is a wall's (1). A wall's side moves as the wall does, at most a cell: a wall
// coming on packs the fluid before it (as if that much came out of the wall), one going away
// leaves it thinner. A still wall passes nothing, so a closed box keeps its mass. t: velocity
// before the pressure's push.
fn sim_reach(t: texture_2d<f32>, c: vec2<i32>, o: vec2<i32>) -> vec2<f32> {
    let next = c + o;
    let open_here = sim_fluid(t, c);
    let open_next = sim_fluid(t, next);
    let wall = sim_wall_side(t, c, o);
    if ((!open_here && !open_next) || (sim_is_ring() && (c.y < 0 || next.y < 0))) {
        return vec2<f32>(0.0, f32(wall));
    }
    let flow = select(-sim_side_flow(t, next, -o), sim_side_flow(t, c, o), open_here);
    let side = sim_place(vec2<f32>(c) + 0.5 + 0.5 * vec2<f32>(o)).size;
    let far = flow * u_sim.grid.z / (side * side);
    let most = select(f32(SIM_SWEPT_MOST), 1.0, wall);
    return vec2<f32>(clamp(far, -most, most), f32(wall));
}
// Each cell's sides toward +x and +y: how far the flow reaches across them (x, y) and whether
// they are a wall's (z, w). a: velocity before the pressure's push.
fn sim_reaches(pos: vec4<f32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let x = sim_reach(t_a, c, SIM_X);
    let y = sim_reach(t_a, c, SIM_Y);
    return vec4<f32>(x.x, y.x, x.y, y.y);
}
// The reach of the side between cell `c` and `c + o` as `sim_reaches` kept it (and whether it is
// a wall's). The side on the grid's low edge is worked out here; past the grid's edges, the
// edge's own goes on (the air out there moves as the edge's does). a: the reaches, b: velocity.
fn sim_reach_at(c: vec2<i32>, o: vec2<i32>) -> vec2<f32> {
    let n = sim_n();
    var at = c;
    if (!(sim_is_ring() && o.x == 1)) {
        let along = clamp(dot(c, o), -1, dot(n, o) - 1);
        at = c + (along - dot(c, o)) * o;
    }
    if (dot(at, o) < 0) {
        return sim_reach(t_b, at, o);
    }
    let r = sim_ld(t_a, at);
    return select(r.yw, r.xz, o.x == 1);
}
// How much fluid cell `c` holds for the second sweep, in cells: the stretch of its line the
// first sweep left it (`sim_carry_first`); past the grid, a cell. t: the first sweep's mass and
// volume.
fn sim_volume(t: texture_2d<f32>, c: vec2<i32>) -> f32 {
    if (!sim_inside(c)) {
        return 1.0;
    }
    return sim_ld(t, c).y;
}
// The reach of the side between cell `c` and `c + o`, uncrossed. A side at place x that reaches
// d cells sweeps the fluid from x − d on. Sides further along must sweep from further along:
// where one would sweep from behind where a side behind it does, the two are brought to sweep
// from one place between them (half way between the furthest any side behind sweeps from and
// the nearest any side ahead does, which is each side's own where none cross). A wall's side
// keeps its own reach, and no side sweeps from past a wall's. `by_volume`: for the second
// sweep, the places counted in the fluid the first sweep left each cell (`sim_volume`, in c)
// and not in cells. a: the reaches, b: velocity.
fn sim_uncrossed(c: vec2<i32>, o: vec2<i32>, by_volume: bool) -> f32 {
    let own = sim_reach_at(c, o);
    if (own.y > 0.5) {
        return own.x;
    }
    let most = f32(SIM_SWEPT_MOST);
    // Behind: the least of each side's reach and the fluid between it and this side (what
    // sweeps from the same place as that side does), and the wall's side behind, if one is near.
    var behind = own.x;
    var hi = most;
    var room = 0.0;
    for (var k = 1; k <= 2 * SIM_SWEPT_MOST; k++) {
        if (by_volume) {
            room += sim_volume(t_c, c - (k - 1) * o);
        } else {
            room += 1.0;
        }
        let r = sim_reach_at(c - k * o, o);
        behind = min(behind, room + r.x);
        if (r.y > 0.5) {
            hi = room + r.x;
            break;
        }
        // No side further behind reaches this far.
        if (room - most >= behind) {
            break;
        }
    }
    // Ahead: the most of each side's reach less the fluid between.
    var ahead = own.x;
    var lo = -most;
    room = 0.0;
    for (var k = 1; k <= 2 * SIM_SWEPT_MOST; k++) {
        if (by_volume) {
            room += sim_volume(t_c, c + k * o);
        } else {
            room += 1.0;
        }
        let r = sim_reach_at(c + k * o, o);
        ahead = max(ahead, r.x - room);
        if (r.y > 0.5) {
            lo = r.x - room;
            break;
        }
        if (most - room <= ahead) {
            break;
        }
    }
    // Between the walls' sides: never from behind the one behind, nor from past the one ahead.
    return clamp(0.5 * (behind + ahead), min(lo, hi), hi);
}
// Each cell's side toward `o` (+x or +y), its reach uncrossed (x), and on the grid's low edge
// the side behind the cell too (y; a ring has none toward −x). a: the reaches, b: velocity,
// c: for the second sweep, the first's mass and volume.
fn sim_uncross(pos: vec4<f32>, o: vec2<i32>, by_volume: bool) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    var low = 0.0;
    if (dot(c, o) == 0 && !(sim_is_ring() && o.x == 1)) {
        low = sim_uncrossed(c - o, o, by_volume);
    }
    return vec4<f32>(sim_uncrossed(c, o, by_volume), low, 0.0, 0.0);
}
fn sim_uncross_x(pos: vec4<f32>) -> vec4<f32> {
    return sim_uncross(pos, SIM_X, false);
}
fn sim_uncross_y(pos: vec4<f32>) -> vec4<f32> {
    return sim_uncross(pos, SIM_Y, false);
}
fn sim_uncross2_x(pos: vec4<f32>) -> vec4<f32> {
    return sim_uncross(pos, SIM_X, true);
}
fn sim_uncross2_y(pos: vec4<f32>) -> vec4<f32> {
    return sim_uncross(pos, SIM_Y, true);
}
// The mass that crosses the side between cell `c` and `c + o` toward `c + o` this step (below 0:
// back toward `c`), the flow reaching `far` cells across it: that many upwind cells' mass (whole
// cells, then a share of the next), up to a wall. `by_volume`, the second sweep: that much of
// the upwind cells' fluid, each holding its volume of it (`sim_volume`). A wall's side: that
// share of the fluid cell beside it. a: mass (ρ − 1; the second sweep: and volume),
// b: velocity (walls).
fn sim_swept(c: vec2<i32>, o: vec2<i32>, far: f32, by_volume: bool) -> f32 {
    let next = c + o;
    let open_here = sim_fluid(t_b, c);
    let open_next = sim_fluid(t_b, next);
    if (far == 0.0 || (!open_here && !open_next)) {
        return 0.0;
    }
    if (sim_wall_side(t_b, c, o)) {
        let cell = select(c, next, open_next);
        var holds = 1.0;
        if (by_volume) {
            holds = sim_volume(t_a, cell);
        }
        if (holds <= 0.0) {
            return 0.0;
        }
        // A wall going away takes no more than the cell holds.
        let leaves = (far > 0.0) == open_here;
        let share = select(abs(far), min(abs(far), holds), leaves) / holds;
        return sign(far) * share * sim_mass_of(cell).x;
    }
    var left = abs(far);
    let back = select(o, -o, far > 0.0);
    var at = select(next, c, far > 0.0);
    var swept = 0.0;
    for (var k = 0; k < SIM_SWEPT_MOST; k++) {
        if (left <= 0.0) {
            break;
        }
        let m = sim_mass_of(at);
        if (m.y < 0.5) {
            break;
        }
        var holds = 1.0;
        if (by_volume) {
            holds = sim_volume(t_a, at);
        }
        if (holds > 0.0) {
            swept += m.x * min(left, holds) / holds;
        }
        left -= holds;
        at += back;
    }
    // A floor under the side passes only as much as the water's depth across it (`sim_face`).
    let open = sim_side_open(c, next);
    return select(-swept, swept, far > 0.0) * open;
}
// How far the flow reaches across cell `c`'s two sides along `o`: the side behind it (x) and
// the side ahead (y), uncrossed. c: the sides' reaches, uncrossed (`sim_uncross`).
fn sim_sides_reach(c: vec2<i32>, o: vec2<i32>) -> vec2<f32> {
    let here = sim_ld(t_c, c);
    let before = c - o;
    if (sim_inside(before)) {
        return vec2<f32>(sim_ld(t_c, before).x, here.x);
    }
    return vec2<f32>(here.y, here.x);
}
// The first sweep, along `o` (+x or +y): the mass after the flow before the pressure's push has
// swept it across the cell's two sides that way (x), and the cell's volume, the stretch of its
// line whose fluid it now holds, in cells (y). a: mass (ρ − 1), b: velocity (walls), c: the
// sides' reaches, uncrossed.
fn sim_carry_first(pos: vec4<f32>, o: vec2<i32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let here = sim_ld(t_a, c).x;
    if (sim_ld(t_b, c).z > 0.5) {
        return vec4<f32>(here, 1.0, 0.0, 0.0);
    }
    let far = sim_sides_reach(c, o);
    let size = sim_place(pos.xy).size;
    let change = sim_swept(c - o, o, far.x, false) - sim_swept(c, o, far.y, false);
    // (No less than empty: the sums' rounding only.)
    return vec4<f32>(max(here + change / (size * size), -1.0), max(1.0 + far.x - far.y, 0.0),
        0.0, 0.0);
}
fn sim_carry_x(pos: vec4<f32>) -> vec4<f32> {
    return sim_carry_first(pos, SIM_X);
}
fn sim_carry_y(pos: vec4<f32>) -> vec4<f32> {
    return sim_carry_first(pos, SIM_Y);
}
// Whether the walls give back the mass they hold (`Effects::walls_give_back`: a liquid's vessel).
fn sim_walls_give_back() -> bool {
    return u_sim.k10.z > 0.5;
}
// The way wall cell `c` gives back the mass it holds, a cell across or down toward the open
// fluid, as the app fed it (none: it keeps it).
fn sim_way_back(c: vec2<i32>) -> vec2<i32> {
    if (!sim_inside(c) || !sim_walls_give_back()) {
        return vec2<i32>(0);
    }
    return vec2<i32>(round(textureLoad(t_feed, c, 0).yz));
}
// The mass the walls beside cell `c` give it this step: all each holds whose way back leads to
// `c`. a: the first sweep's mass, b: velocity (walls).
fn sim_given_back(c: vec2<i32>) -> f32 {
    let sides = array<vec2<i32>, 4>(SIM_X, -SIM_X, SIM_Y, -SIM_Y);
    var given = 0.0;
    for (var k = 0; k < 4; k++) {
        let q = c + sides[k];
        if (sim_inside(q) && sim_ld(t_b, q).z > 0.5 && all(q + sim_way_back(q) == c)) {
            given += sim_ld(t_a, q).x;
        }
    }
    return given;
}
// The second sweep, along `o`: the mass after the flow has swept the fluid the first sweep left
// across the cell's two sides that way. A wall that gives back (`sim_walls_give_back`) passes
// all it holds a cell along its way back and holds what the walls behind it pass on, so the
// fluid of a part of the shape that closes goes back to the fluid that stays, and a cell that
// opens starts at rest. (Until 2026-12-15 a wall held the mean of its open neighbours, so a
// cell a wall leaves started as the fluid round it: the fluid in Swipely's tail was lost as the
// tail closed, the fluid it opened with made up from the dot's, and each swipe the finger had
// packed the tail fuller than it opened, until the dot ran clear.) a: the first sweep's mass
// and volume, b: velocity (walls), c: the sides' reaches, uncrossed by volume.
fn sim_carry_second(pos: vec4<f32>, o: vec2<i32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let sides = array<vec2<i32>, 4>(SIM_X, -SIM_X, SIM_Y, -SIM_Y);
    if (sim_ld(t_b, c).z > 0.5) {
        if (sim_walls_give_back()) {
            let kept = select(sim_ld(t_a, c).x, 0.0, any(sim_way_back(c) != vec2<i32>(0)));
            return vec4<f32>(kept + sim_given_back(c), 0.0, 0.0, 1.0);
        }
        var sum = 0.0;
        var n = 0.0;
        for (var k = 0; k < 4; k++) {
            let q = c + sides[k];
            if (sim_inside(q) && sim_ld(t_b, q).z < 0.5) {
                sum += sim_ld(t_a, q).x;
                n += 1.0;
            }
        }
        return vec4<f32>(select(sim_ld(t_a, c).x, sum / max(n, 1.0), n > 0.0), 0.0, 0.0, 1.0);
    }
    let far = sim_sides_reach(c, o);
    let size = sim_place(pos.xy).size;
    let change = sim_swept(c - o, o, far.x, true) - sim_swept(c, o, far.y, true);
    var mass = sim_ld(t_a, c).x + change / (size * size);
    if (sim_walls_give_back()) {
        mass += sim_given_back(c);
    }
    // (No less than empty: the sums' rounding only.)
    return vec4<f32>(max(mass, -1.0), 0.0, 0.0, 1.0);
}
fn sim_carry2_x(pos: vec4<f32>) -> vec4<f32> {
    return sim_carry_second(pos, SIM_X);
}
fn sim_carry2_y(pos: vec4<f32>) -> vec4<f32> {
    return sim_carry_second(pos, SIM_Y);
}
// How much of cell `c` the pressure pushes out across each side this step, in cells' worth of
// rest mass (x +X, y −X, z +Y, w −Y; below 0: in from the next cell), as much as the side
// carries (`sim_faces`). A wall's side passes nothing; past an
// open edge, what is left of the pressure there. a: mass, b: velocity (walls), c: pressure.
fn sim_pushed(c: vec2<i32>) -> vec4<f32> {
    let q = sim_ld(t_c, c).x;
    let k = u_sim.grid.z / (sim_place(vec2<f32>(c) + 0.5).size * sim_place(vec2<f32>(c) + 0.5).size);
    return k * sim_faces(t_a, c) * (q - vec4<f32>(sim_p(t_c, t_b, c + SIM_X, q, 2),
        sim_p(t_c, t_b, c - SIM_X, q, 2), sim_p(t_c, t_b, c + SIM_Y, q, 2),
        sim_p(t_c, t_b, c - SIM_Y, q, 2)) + sim_tilted(c));
}
// Whether the fluid's lift is a tilt (one liquid, as heavy everywhere: a glass tilting) rather
// than a pull on each cell by what it holds (gas rising where there is more of it).
fn sim_lift_tilts() -> bool {
    return u_sim.k10.w > 0.5;
}
// A liquid's pull (Rise), in the pressure's push across each of cell `c`'s sides (x +X, y −X,
// z +Y, w −Y, as `sim_pushed`): a pull along the screen is the level tilting, the pressure's
// own slope `dt` × the pull, so the two meet across the same sides and a layer the pull has
// piled up to its slope stands still. Sealed, a pull as even as this one moves nothing at all.
// (Added to the flow cell by cell, the pull and the pressure's slope never quite cancelled
// along a curved wall, and a thin liquid, pulled, kept streaming round it, faster the thinner:
// Olex 2026-12-18, "get rid of breaking parameters or uncontrollable behaviors".) A wall's
// side passes nothing.
fn sim_tilted(c: vec2<i32>) -> vec4<f32> {
    if (!sim_lift_tilts() || !sim_squeezable()) {
        return vec4<f32>(0.0);
    }
    let at = sim_place(vec2<f32>(c) + 0.5);
    let way = select(at.ey, u_sim.k6.xy, u_sim.k6.z > 0.5);
    let pull = u_sim.grid.z * u_sim.k2.w * way * at.size;
    let sides = array<vec2<i32>, 4>(SIM_X, -SIM_X, SIM_Y, -SIM_Y);
    let along = array<vec2<f32>, 4>(at.ex, -at.ex, at.ey, -at.ey);
    var out = vec4<f32>(0.0);
    for (var k = 0; k < 4; k++) {
        if (sim_fluid(t_b, c + sides[k])) {
            out[k] = dot(pull, along[k]);
        }
    }
    return out;
}
// The share of what cell `c`'s pressure pushes out that it can give: all of it, or all the cell
// holds when the push asks for more (a cell empties, it never goes below empty). Sealed, the
// fluid is at rest mass everywhere and gives whatever the pressure asks.
fn sim_giving(c: vec2<i32>) -> f32 {
    if (!sim_squeezable() || !sim_inside(c) || sim_ld(t_b, c).z > 0.5) {
        return 1.0;
    }
    let out = max(sim_pushed(c), vec4<f32>(0.0));
    let holds = max(1.0 + sim_ld(t_a, c).x, 0.0);
    return min(1.0, holds / max(out.x + out.y + out.z + out.w, 1e-6));
}
// What the pressure's push moves out of cell `c` across each side this step, in cells' worth of
// rest mass (as `sim_pushed`; below 0: in from the next cell): what the pressure asks, but never
// more than the cell it leaves holds (sealed: all the pressure asks, from any side). (Moved at the upwind cell's own mass, a packed cell gave
// several times what the pressure asked, the next step's pressure pulled it back as hard, and it
// rang, cell against cell, without bound.) a: mass carried (ρ − 1), b: velocity (walls),
// c: pressure.
fn sim_moved(c: vec2<i32>) -> vec4<f32> {
    let pushed = sim_pushed(c);
    let sides = array<vec2<i32>, 4>(SIM_X, -SIM_X, SIM_Y, -SIM_Y);
    let own = sim_giving(c);
    var moved = vec4<f32>(0.0);
    for (var k = 0; k < 4; k++) {
        let a = pushed[k];
        if (a > 0.0) {
            moved[k] = a * own;
        } else if (a < 0.0 && (!sim_squeezable() || sim_mass_of(c + sides[k]).y > 0.5)) {
            moved[k] = a * sim_giving(c + sides[k]);
        }
    }
    return moved;
}
// The mass after the pressure's push: across each side, the pressure difference there moves
// fluid at rest mass, as the sweeps solved it (the sweeps' own sides: a wall's passes nothing, an
// open edge's what is left past it; `sim_moved`). a: mass carried (ρ − 1), b: velocity (walls),
// c: pressure.
fn sim_mass(pos: vec4<f32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    if (!sim_squeezable()) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let here = sim_ld(t_a, c).x;
    if (sim_ld(t_b, c).z > 0.5) {
        return vec4<f32>(here, 0.0, 0.0, 1.0);
    }
    let moved = sim_moved(c);
    return vec4<f32>(here - (moved.x + moved.y + moved.z + moved.w), 0.0, 0.0, 1.0);
}

// The flow made incompressible (or, squeezable, pushed by the gas's pressure): the flow the
// pressure's push is. The push moves fluid across each of the cell's sides (`sim_moved`: the very
// mass `sim_mass` moves), and the cell's flow changes by what crossed its two sides along each
// way, over the fluid those sides carry (`sim_faces`). Sealed, or evenly packed, that is the
// pressure's plain slope across the cell.
//
// (Taken as the plain slope everywhere, the flow and the mass came apart where the layer runs
// thin. Under a stiff layer, Gravity 1, a thin or dry cell's pressure is a bare floor's, and
// beside a full cell the slope between them is the whole layer's weight over one cell, for the
// whole step: a push of a hundred cells a step and more, where the mass the pressure moved
// there was a film, or nothing. That flow then swept the deep liquid behind it along, emptied
// more cells, and the layer ran away, its mass growing without bound.) a: mass carried (ρ − 1),
// b: velocity, c: pressure.
fn sim_project(pos: vec4<f32>) -> vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let here = sim_ld(t_b, c);
    let at = sim_place(pos.xy);
    let moved = sim_moved(c);
    let w = sim_faces(t_a, c);
    let carried = vec2<f32>(w.x + w.y, w.z + w.w);
    // Cells' worth across the sides along x and y, as a speed: cells a step, design units a second.
    let crossed = vec2<f32>(moved.x - moved.y, moved.z - moved.w) * at.size / u_sim.grid.z;
    let pushed = select(vec2<f32>(0.0), crossed / carried, carried > vec2<f32>(0.0));
    var v = here.xy + pushed.x * at.ex + pushed.y * at.ey;
    // A cell run dry holds no water, so no flow: its flow fades out as its water does, below
    // SIM_DRY of the rest depth. (Without it a pull the layer can't hold, Rise at a soft Wave
    // speed, drained the top of the shape, and the cells left there, holding nothing to slow,
    // fell at full speed forever: the flow map, and the look drawn from it, streamed on and
    // never settled. Olex 2026-12-18: "get rid of breaking parameters or uncontrollable
    // behaviors".)
    if (sim_squeezable()) {
        v *= clamp((1.0 + sim_ld(t_a, c).x) / SIM_DRY, 0.0, 1.0);
    }
    if (here.z > 0.0) {
        v = mix(v, sim_solid_v(pos.xy), here.z);
    }
    return vec4<f32>(v, here.z, here.w);
}
// Below this share of its rest depth a cell counts as running dry (`sim_project`).
const SIM_DRY: f32 = 0.05;
