// The passes, moved as is from Wall (core/wall/src/gas.rs). Grids: velocity (x, y in cells a
// second; solid; the gas added a second), aux (divergence, spin, solid), pressure, gas (density),
// and the one shaders read (density, flow in design units a second, spin).
fn sim_n() -> vec2<i32> {
    return vec2<i32>(u_sim.grid.xy);
}
fn sim_is_ring() -> bool {
    return u_sim.ring.x > 0.5;
}
// Round a ring, the cells join up.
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
fn sim_at(t: texture_2d<f32>, p: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t, s_lin, p / u_sim.grid.xy, 0.0);
}
// Kept finite and in reach: a value that ever overflowed half floats (or came out not a number)
// would spread over the whole grid and stop the gas for good, so it heals to 0 instead.
fn sim_sane(x: f32, limit: f32) -> f32 {
    if (!(abs(x) <= limit)) {
        return 0.0;
    }
    return x;
}
// A velocity no faster than a few cells a step (the solver's stable range).
fn sim_speed(v: vec2<f32>) -> vec2<f32> {
    let w = vec2<f32>(sim_sane(v.x, 1e4), sim_sane(v.y, 1e4));
    let most = 3.0 / max(u_sim.grid.z, 1e-4);
    let l = length(w);
    return select(w, w * (most / l), l > most);
}
const SIM_X = vec2<i32>(1, 0);
const SIM_Y = vec2<i32>(0, 1);

// Sources, forces and eddies kept spinning. a: velocity, b: aux.
@fragment
fn sim_force(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let dt = u_sim.grid.z;
    let at = sim_place(pos.xy);
    let src = gas_source(at.p);
    let force = vec2<f32>(dot(src.yz, at.ex), dot(src.yz, at.ey)) / at.size;
    var v = sim_ld(t_a, c).xy;
    let w = sim_ld(t_b, c).y;
    let grad = vec2<f32>(
        abs(sim_ld(t_b, c + SIM_X).y) - abs(sim_ld(t_b, c - SIM_X).y),
        abs(sim_ld(t_b, c + SIM_Y).y) - abs(sim_ld(t_b, c - SIM_Y).y),
    ) * 0.5;
    let n = grad / (length(grad) + 1e-5);
    let vort = u_sim.k.x * vec2<f32>(n.y, -n.x) * w;
    v += dt * (force + vort);
    v *= exp(-u_sim.k.z * dt);
    let solid = clamp(src.w, 0.0, 1.0);
    return vec4<f32>(sim_speed(v) * (1.0 - solid), solid, clamp(sim_sane(src.x, 1e4), 0.0, 1e3));
}

// The flow carried along itself. a: velocity.
@fragment
fn sim_advect(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let here = sim_ld(t_a, vec2<i32>(floor(pos.xy)));
    let v = sim_at(t_a, pos.xy - u_sim.grid.z * here.xy).xy;
    return vec4<f32>(sim_speed(v) * (1.0 - here.z), here.z, here.w);
}

// A neighbour's velocity: none in a wall, the cell's own past the edge (gas leaves freely).
fn sim_vel(c: vec2<i32>, own: vec2<f32>) -> vec2<f32> {
    if (!sim_inside(c)) {
        return own;
    }
    let v = sim_ld(t_a, c);
    return v.xy * (1.0 - v.z);
}

// Divergence and spin. a: velocity.
@fragment
fn sim_div(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let here = sim_ld(t_a, c);
    let r = sim_vel(c + SIM_X, here.xy);
    let l = sim_vel(c - SIM_X, here.xy);
    let u = sim_vel(c + SIM_Y, here.xy);
    let d = sim_vel(c - SIM_Y, here.xy);
    let div = 0.5 * ((r.x - l.x) + (u.y - d.y));
    let spin = 0.5 * ((r.y - l.y) - (u.x - d.x));
    return vec4<f32>(div, spin, here.z, 0.0);
}

// A neighbour's pressure: none past the edge (open), the cell's own in a wall.
fn sim_p(t: texture_2d<f32>, solid: texture_2d<f32>, c: vec2<i32>, own: f32, solid_ch: i32) -> f32 {
    if (!sim_inside(c)) {
        return 0.0;
    }
    let s = sim_ld(solid, c)[solid_ch];
    return mix(sim_ld(t, c).x, own, s);
}

// One Jacobi iteration of the pressure. a: pressure, b: aux.
@fragment
fn sim_jacobi(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let p = sim_ld(t_a, c).x;
    let sum = sim_p(t_a, t_b, c + SIM_X, p, 2) + sim_p(t_a, t_b, c - SIM_X, p, 2)
        + sim_p(t_a, t_b, c + SIM_Y, p, 2) + sim_p(t_a, t_b, c - SIM_Y, p, 2);
    return vec4<f32>(sim_sane((sum - sim_ld(t_b, c).x) * 0.25, 3e4), 0.0, 0.0, 0.0);
}

// The flow made incompressible. a: velocity, b: pressure.
@fragment
fn sim_project(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let here = sim_ld(t_a, c);
    let p = sim_ld(t_b, c).x;
    let grad = vec2<f32>(
        sim_p(t_b, t_a, c + SIM_X, p, 2) - sim_p(t_b, t_a, c - SIM_X, p, 2),
        sim_p(t_b, t_a, c + SIM_Y, p, 2) - sim_p(t_b, t_a, c - SIM_Y, p, 2),
    ) * 0.5;
    return vec4<f32>(sim_speed(here.xy - grad) * (1.0 - here.z), here.z, here.w);
}

// The gas carried along the flow, thinning, and what the sources add. a: gas, b: velocity.
@fragment
fn sim_dye(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let dt = u_sim.grid.z;
    let v = sim_ld(t_b, vec2<i32>(floor(pos.xy)));
    let g = sim_at(t_a, pos.xy - dt * v.xy).x * exp(-u_sim.k.y * dt) + dt * v.w;
    return vec4<f32>(clamp(sim_sane(g, 1e4), 0.0, 100.0) * (1.0 - v.z), 0.0, 0.0, 1.0);
}

// What shaders read. a: gas, b: velocity.
@fragment
fn sim_out(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = vec2<i32>(floor(pos.xy));
    let at = sim_place(pos.xy);
    let v = sim_ld(t_b, c).xy;
    let spin = 0.5 * ((sim_ld(t_b, c + SIM_X).y - sim_ld(t_b, c - SIM_X).y)
        - (sim_ld(t_b, c + SIM_Y).x - sim_ld(t_b, c - SIM_Y).x));
    return vec4<f32>(sim_ld(t_a, c).x, (v.x * at.ex + v.y * at.ey) * at.size, spin);
}
