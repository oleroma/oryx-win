// The liquid's sparkles and readings on the graphics card, after its maps (liquid.rs, after
// maps.wgsl): the flakes ride the flow without its squeeze, tumble, flash and tap the walls, are
// binned into the glints map the look reads, and the flow's readings (how fast, how it turns,
// where it pushes the rim, how fast the dye still changes) are summed into a few numbers an app
// reads back (its sound, its push), so nothing else of the liquid ever leaves the card.
// As the processor's liquid does it (engine/rust/src/fluid/sparkles.rs, feed.rs, step.rs, flow.rs).
// Made with engine/rust/src/gpu/sparkles.rs.
struct Spark {
    // cells across and down (the walls' ring too), a cell's size (radii), the step (seconds)
    grid: vec4<f32>,
    // the grid's reach each way (radii), the liquid's clock (seconds, wrapped at 600), this step's count
    reach: vec4<f32>,
    // the glints map's cells across and down, a cell's size (radii), how many sparkles there are
    glint: vec4<f32>,
    // twinkle, a sparkle's room from the wall (radii), the brightness a flash starts at, how fast a
    // fast flow tumbles them (radii a second)
    look: vec4<f32>,
    // the half vector (lamp and eye), how many there were last step
    half: vec4<f32>,
    // where ink pours (radii), whether the rim's push is measured (1), the shape's turn
    pour: vec4<f32>,
    // the sound's pan's half width (radii), a shape's (1) or the dot's (0), the shallows' cover a
    // flake can't pass (above 1: none), the grid was made anew (1)
    pan: vec4<f32>,
    // how the grid moved over the liquid since the last step: its middle (radii), a radius's size
    // before over now
    moved: vec4<f32>,
};
struct Flake {
    at: vec2<f32>,
    ph: f32,
    rate: f32,
    az: f32,
    b: f32,
    was: f32,
    wall: f32,
};
// What comes back: the flashes and wall taps (count, then pan and strength each), the readings.
struct Out {
    n: array<atomic<u32>, 2>,
    glint: array<vec2<f32>, 6>,
    wall: array<vec2<f32>, 6>,
    read: array<f32, 20>,
};

@group(0) @binding(0) var<uniform> u: Spark;
// The flow (depth, flow in radii a second), what was fed (x: wall, w: the text's cover), the ink map.
@group(0) @binding(1) var t_read: texture_2d<f32>;
@group(0) @binding(2) var t_fed: texture_2d<f32>;
@group(0) @binding(3) var t_ink: texture_2d<f32>;
@group(0) @binding(4) var<storage, read_write> div: array<f32>;
// The pressure that takes the flow's squeeze out, kept from step to step: the next starts from it.
@group(0) @binding(5) var<storage, read_write> press: array<f32>;
// What each cell lies next to: OPEN and WAYS' bits, none for a cell the pressure isn't solved in.
@group(0) @binding(6) var<storage, read_write> open_to: array<u32>;
// The flow without its squeeze, each cell.
@group(0) @binding(7) var<storage, read_write> s: array<vec2<f32>>;
@group(0) @binding(8) var<storage, read_write> flakes: array<Flake>;
// The glints map as it's binned: 0 empty, else the texel (0xAARRGGBB).
@group(0) @binding(9) var<storage, read_write> bins: array<atomic<u32>>;
@group(0) @binding(10) var<storage, read_write> out: Out;
// Each cell's dye as the last step's ink map had it.
@group(0) @binding(11) var<storage, read_write> dye_was: array<f32>;
@group(0) @binding(12) var o_glints: texture_storage_2d<rgba8unorm, write>;

const TWO_PI: f32 = 6.2831855;
const PI: f32 = 3.1415927;
const HALF_PI: f32 = 1.5707964;
const TUMBLE_REST: f32 = 0.003;
const GLINT_EV: u32 = 6u;
const WALL_FAST: f32 = 1.5;
const WALL_MIN: f32 = 0.08;
const WALL_AGAIN_S: f32 = 0.2;

fn cols() -> i32 {
    return i32(u.grid.x);
}
fn rows() -> i32 {
    return i32(u.grid.y);
}
fn idx(c: vec2<i32>) -> i32 {
    return c.y * cols() + c.x;
}
fn inside(c: vec2<i32>) -> bool {
    return all(c >= vec2<i32>(0)) && c.x < cols() && c.y < rows();
}
fn open(c: vec2<i32>) -> bool {
    return inside(c) && textureLoad(t_fed, c, 0).x < 0.5;
}
fn flow(c: vec2<i32>) -> vec2<f32> {
    return textureLoad(t_read, c, 0).yz;
}

// ---- The flow without its squeeze: its divergence taken out (FluidCore::without_squeeze) ----

// The bits of `open_to`: the cell itself, and its neighbours across and down that are open.
const OPEN: u32 = 1u;
const EAST: u32 = 2u;
const WEST: u32 = 4u;
const SOUTH: u32 = 8u;
const NORTH: u32 = 16u;

fn div_cell(c: vec2<i32>) {
    let k = idx(c);
    // On a grid made anew, or where a flow that ran away left none to start from: from nothing.
    if (u.pan.w > 0.5 || !(abs(press[k]) < 1e6)) {
        press[k] = 0.0;
    }
    if (c.x < 1 || c.y < 1 || c.x >= cols() - 1 || c.y >= rows() - 1 || !open(c)) {
        div[k] = 0.0;
        open_to[k] = 0u;
        return;
    }
    // A wall's side carries nothing through it.
    let f = flow(c);
    var to = OPEN;
    var e = -f.x;
    var w = -f.x;
    var so = -f.y;
    var n = -f.y;
    if (open(c + vec2<i32>(1, 0))) { to |= EAST; e = flow(c + vec2<i32>(1, 0)).x; }
    if (open(c - vec2<i32>(1, 0))) { to |= WEST; w = flow(c - vec2<i32>(1, 0)).x; }
    if (open(c + vec2<i32>(0, 1))) { to |= SOUTH; so = flow(c + vec2<i32>(0, 1)).y; }
    if (open(c - vec2<i32>(0, 1))) { to |= NORTH; n = flow(c - vec2<i32>(0, 1)).y; }
    div[k] = (e - w + so - n) / (2.0 * u.grid.z);
    open_to[k] = to;
}

// The pressure in the cells next to cell `k` (east, west, south, north), whose neighbours `to`
// says are open: a wall's is the cell's own (nothing pushes through it).
fn press_round(k: i32, to: u32) -> vec4<f32> {
    var p = vec4<f32>(press[k]);
    if ((to & EAST) != 0u) { p.x = press[k + 1]; }
    if ((to & WEST) != 0u) { p.y = press[k - 1]; }
    if ((to & SOUTH) != 0u) { p.z = press[k + cols()]; }
    if ((to & NORTH) != 0u) { p.w = press[k - cols()]; }
    return p;
}

// One cell of a sweep of ∇²p = div, over-relaxed.
fn sweep(k: i32) {
    let to = open_to[k];
    if (to == 0u) {
        return;
    }
    let h = u.grid.z;
    let v = 0.25 * (dot(press_round(k, to), vec4<f32>(1.0)) - h * h * div[k]);
    press[k] = mix(press[k], v, RELAX);
}

// The flow less its pressure's push.
fn unsqueeze_cell(c: vec2<i32>) {
    let k = idx(c);
    var f = flow(c);
    let to = open_to[k];
    if (to != 0u) {
        let p = press_round(k, to);
        f -= vec2<f32>(p.x - p.y, p.z - p.w) / (2.0 * u.grid.z);
    }
    s[k] = f;
}

// The pressure's sweeps, each over the cells of a chequerboard's one colour and then the other's,
// over-relaxed by RELAX and started from the last step's pressure. (Until 2026-12-23: 60 plain
// sweeps from nothing, ten times the work, which left half as much of the squeeze again.)
const SWEEPS: i32 = 6;
const RELAX: f32 = 1.8;
const PROJECT: i32 = 256;

// All of it in one workgroup, the whole grid between barriers: one dispatch for every sweep
// (a dispatch each cost the processor more than the graphics chip's work in them).
@compute @workgroup_size(256)
fn cs_project(@builtin(local_invocation_index) li: u32) {
    let n = cols() * rows();
    for (var k = i32(li); k < n; k += PROJECT) {
        div_cell(vec2<i32>(k % cols(), k / cols()));
    }
    storageBarrier();
    workgroupBarrier();
    let half = (cols() + 1) / 2;
    for (var t = 0; t < 2 * SWEEPS; t++) {
        for (var j = i32(li); j < half * rows(); j += PROJECT) {
            let y = j / half;
            let x = 2 * (j % half) + ((y + t) & 1);
            if (x < cols()) {
                sweep(y * cols() + x);
            }
        }
        storageBarrier();
        workgroupBarrier();
    }
    for (var k = i32(li); k < n; k += PROJECT) {
        unsqueeze_cell(vec2<i32>(k % cols(), k / cols()));
    }
}

// ---- The sparkles (FluidCore::particles) ----

fn hash(x: u32) -> u32 {
    var v = x * 747796405u + 2891336453u;
    let w = ((v >> ((v >> 28u) + 4u)) ^ v) * 277803737u;
    return (w >> 22u) ^ w;
}
// A random number 0..1 for flake `k`, draw `n` of this step.
fn rnd(k: u32, n: u32) -> f32 {
    return f32(hash(hash(k * 7919u + n) ^ bitcast<u32>(u.reach.w) * 2654435761u) >> 8u) / 16777216.0;
}

// A grid each cell holds a value of, between cells as the processor's `sample` reads it, at
// (`x`, `y`) radii.
fn spot(x: f32, y: f32) -> vec4<f32> {
    let sx = (x + u.reach.x) / u.grid.z + 0.5;
    let sy = (y + u.reach.y) / u.grid.z + 0.5;
    let i0 = clamp(i32(sx), 0, cols() - 2);
    let j0 = clamp(i32(sy), 0, rows() - 2);
    return vec4<f32>(clamp(sx - f32(i0), 0.0, 1.0), clamp(sy - f32(j0), 0.0, 1.0), f32(i0), f32(j0));
}
fn ride_at(x: f32, y: f32) -> vec2<f32> {
    let q = spot(x, y);
    let c = vec2<i32>(i32(q.z), i32(q.w));
    let a = s[idx(c)];
    let b = s[idx(c + vec2<i32>(1, 0))];
    let d = s[idx(c + vec2<i32>(0, 1))];
    let e = s[idx(c + vec2<i32>(1, 1))];
    return mix(mix(a, d, q.y), mix(b, e, q.y), q.x);
}
// The flow a flake at (`x`, `y`) rides over a step: the flow it meets half a step along.
fn ride(x: f32, y: f32) -> vec2<f32> {
    let l0 = ride_at(x, y);
    let hx = 0.5 * u.grid.w;
    return ride_at(x + l0.x * hx, y + l0.y * hx);
}
// How much of a wall the grid has at (`x`, `y`) (0 in the liquid, 1 in the walls), and the
// text's cover (w).
fn wall_at(x: f32, y: f32) -> vec2<f32> {
    let q = spot(x, y);
    let c = vec2<i32>(i32(q.z), i32(q.w));
    let a = textureLoad(t_fed, c, 0);
    let b = textureLoad(t_fed, c + vec2<i32>(1, 0), 0);
    let d = textureLoad(t_fed, c + vec2<i32>(0, 1), 0);
    let e = textureLoad(t_fed, c + vec2<i32>(1, 1), 0);
    let m = mix(mix(a, d, q.y), mix(b, e, q.y), q.x);
    return vec2<f32>(clamp(m.x, 0.0, 1.0), clamp(m.w, 0.0, 1.0));
}
// In the liquid at (`x`, `y`), `m` radii from its walls at least: the walls' edge lies where the
// grid is half wall, and it rises over a cell.
fn in_liquid(x: f32, y: f32, m: f32) -> bool {
    let w = wall_at(x, y).x;
    return w < 0.5 - min(m / u.grid.z, 0.45);
}
fn wall_way(x: f32, y: f32) -> vec2<f32> {
    let e = 0.5 * u.grid.z;
    return vec2<f32>(wall_at(x + e, y).x - wall_at(x - e, y).x, wall_at(x, y + e).x - wall_at(x, y - e).x);
}

// A new spot in the liquid for flake `k`: false when 24 tries found none.
fn spawn(k: u32) -> bool {
    for (var t = 0u; t < 24u; t++) {
        let x = (rnd(k, 2u * t + 10u) * 2.0 - 1.0) * u.reach.x;
        let y = (rnd(k, 2u * t + 11u) * 2.0 - 1.0) * u.reach.y;
        if (in_liquid(x, y, 0.03)) {
            flakes[k].at = vec2<f32>(x, y);
            return true;
        }
    }
    return false;
}

// Where across the sound sits for something at `x` radii, -1 (left) to 1.
fn pan(x: f32) -> f32 {
    return clamp(x / max(u.pan.x, 1.0), -1.0, 1.0);
}

// Kept in the liquid, its move from `o` to `n` (FlakeKeep): where it ends, how far it bounced off
// a wall (z), and whether it's kept at all (w).
fn keep(o: vec2<f32>, n: vec2<f32>, m: f32) -> vec4<f32> {
    if (in_liquid(n.x, n.y, m)) {
        return vec4<f32>(n, 0.0, 1.0);
    }
    if (in_liquid(o.x, o.y, m)) {
        if (in_liquid(n.x, o.y, m)) {
            return vec4<f32>(n.x, o.y, abs(n.y - o.y), 1.0);
        }
        if (in_liquid(o.x, n.y, m)) {
            return vec4<f32>(o.x, n.y, abs(n.x - o.x), 1.0);
        }
        return vec4<f32>(o, length(n - o), 1.0);
    }
    // Out already (the walls moved over it): back in, down the walls' slope.
    var p = n;
    for (var t = 0; t < 8; t++) {
        let g = wall_way(p.x, p.y);
        let gl = length(g);
        if (gl < 1e-6) {
            break;
        }
        p -= g / gl * (0.5 * u.grid.z + m);
        if (in_liquid(p.x, p.y, m)) {
            return vec4<f32>(p, 0.0, 1.0);
        }
    }
    return vec4<f32>(n, 0.0, 0.0);
}

// The shallows' thin water turns a flake as a wall does (Shallows::keep_out): where the text's
// cover reaches u.pan.z, it can't pass.
fn keep_out(o: vec2<f32>, n: vec2<f32>) -> vec2<f32> {
    let edge = u.pan.z;
    if (edge > 1.0) {
        return n;
    }
    let e = 0.5 * u.grid.z;
    let up = vec2<f32>(wall_at(o.x + e, o.y).y - wall_at(o.x - e, o.y).y, wall_at(o.x, o.y + e).y - wall_at(o.x, o.y - e).y);
    let ul = length(up);
    if (wall_at(o.x, o.y).y >= edge) {
        // Caught on the shallow: down its slope, a third of a cell a step.
        if (ul > 1e-4) {
            return o - up / ul * u.grid.z / 3.0;
        }
        return n;
    }
    if (wall_at(n.x, n.y).y < edge) {
        return n;
    }
    // Its move along the shallow's edge only.
    if (ul > 1e-4) {
        let w = up / ul;
        let d = n - o;
        return o + d - w * max(dot(d, w), 0.0);
    }
    return o;
}

fn flash(k: u32, b: f32, twk: f32) {
    let was = flakes[k].b;
    flakes[k].b = b;
    if (was > 1.0 || was >= u.look.z || b < u.look.z || twk <= 0.0) {
        return;
    }
    let at = flakes[k].at;
    if (u.pan.y < 0.5 && (abs(at.x) > 1.2 || abs(at.y) > 1.2)) {
        return;
    }
    var turned = abs(flakes[k].ph - flakes[k].was);
    if (turned > PI) {
        turned = TWO_PI - turned;
    }
    let e = atomicAdd(&out.n[0], 1u);
    if (e < GLINT_EV) {
        out.glint[e] = vec2<f32>(pan(at.x), min(turned * twk / 0.3, 1.0));
    }
}

fn wall_hit(k: u32, speed: f32) {
    if (speed < WALL_MIN) {
        return;
    }
    var since = u.reach.z - flakes[k].wall;
    if (since < 0.0) {
        since += 600.0;
    }
    if (since < WALL_AGAIN_S) {
        return;
    }
    flakes[k].wall = u.reach.z;
    let e = atomicAdd(&out.n[1], 1u);
    if (e < GLINT_EV) {
        out.wall[e] = vec2<f32>(pan(flakes[k].at.x), min(speed / WALL_FAST, 1.0));
    }
}

// Into the glints map: the first free of its cell and the three nearest it (FluidCore::bin).
fn bin(k: u32, twk: f32) {
    let f = flakes[k];
    let tilt = twk * HALF_PI * sin(f.ph);
    let st = sin(tilt);
    let nh = clamp(st * cos(f.az) * u.half.x + st * sin(f.az) * u.half.y + cos(tilt) * u.half.z, -1.0, 1.0);
    let b = 1.0 - acos(nh) / PI;
    flash(k, b, twk);
    let cell = u.glint.z;
    let cx = (f.at.x + u.reach.x) / cell;
    let cy = (f.at.y + u.reach.y) / cell;
    let ci = i32(cx);
    let cj = i32(cy);
    let g = i32(u.glint.x);
    let gr = i32(u.glint.y);
    if (ci < 0 || cj < 0 || ci >= g || cj >= gr) {
        return;
    }
    let bb = clamp(i32(1.0 + b * 254.0 + 0.5), 1, 255);
    let fx = cx - f32(ci);
    let fy = cy - f32(cj);
    let di = select(1, -1, fx < 0.5);
    let dj = select(1, -1, fy < 0.5);
    let side_first = abs(fx - 0.5) >= abs(fy - 0.5);
    for (var t = 0; t < 4; t++) {
        let si = ci + select(0, di, t == 3 || ((t == 1) == side_first && t != 0));
        let sj = cj + select(0, dj, t == 3 || ((t == 2) == side_first && t != 0));
        if (si < 0 || sj < 0 || si >= g || sj >= gr) {
            continue;
        }
        let oi = sj * g + si;
        let px = u32(clamp(i32((cx - f32(si) + 0.5) * 127.5 + 0.5), 0, 255));
        let py = u32(clamp(i32((cy - f32(sj) + 0.5) * 127.5 + 0.5), 0, 255));
        let v = 0xFF000000u | (px << 16u) | (py << 8u) | u32(bb);
        loop {
            let r = atomicCompareExchangeWeak(&bins[oi], 0u, v);
            if (r.exchanged) {
                return;
            }
            if (r.old_value != 0u) {
                break;
            }
        }
    }
}

@compute @workgroup_size(64)
fn cs_sparkle(@builtin(global_invocation_id) id: vec3<u32>) {
    let k = id.x;
    if (f32(k) >= u.glint.w) {
        return;
    }
    // A new one: its own tumble.
    if (f32(k) >= u.half.w) {
        flakes[k].ph = rnd(k, 1u) * 6.283;
        flakes[k].rate = 1.2 + rnd(k, 2u) * 3.0;
        flakes[k].az = rnd(k, 3u) * TWO_PI;
        flakes[k].b = 2.0;
        flakes[k].wall = -1e3;
        flakes[k].at = vec2<f32>(1e3);
    }
    if (flakes[k].at.x <= 100.0) {
        flakes[k].at = flakes[k].at * u.moved.z - u.moved.xy;
    }
    if (flakes[k].at.x > 100.0 && !spawn(k)) {
        return;
    }
    let dt = u.grid.w;
    let o = flakes[k].at;
    let l = ride(o.x, o.y);
    var n = o + l * dt;
    let gs = length(l);
    flakes[k].was = flakes[k].ph;
    flakes[k].ph = (flakes[k].ph + flakes[k].rate * dt * 1.5 * (gs / (gs + TUMBLE_REST) + min(gs / u.look.w, 1.0))) % TWO_PI;
    n = keep_out(o, n);
    let kept = keep(o, n, u.look.y);
    if (kept.w < 0.5) {
        // Lost in the walls: it comes back somewhere in the liquid next step.
        flakes[k].at = vec2<f32>(1e3);
        return;
    }
    flakes[k].at = kept.xy;
    if (kept.z > 0.0) {
        wall_hit(k, kept.z / dt);
    }
    bin(k, u.look.x);
}

// The glints map from the bins (empty: 0, 0, 0, 1), the bins emptied for the next step.
@compute @workgroup_size(8, 8)
fn cs_glints(@builtin(global_invocation_id) id: vec3<u32>) {
    let c = vec2<i32>(id.xy);
    let g = i32(u.glint.x);
    if (c.x >= g || c.y >= i32(u.glint.y)) {
        return;
    }
    let v = atomicExchange(&bins[c.y * g + c.x], 0u);
    let t = vec4<f32>(f32((v >> 16u) & 255u), f32((v >> 8u) & 255u), f32(v & 255u), 255.0) / 255.0;
    textureStore(o_glints, c, t);
}

// ---- The readings (FluidCore::read_flow, measure_push, top_speed, the dye's unrest) ----

const READS: u32 = 64u;
// turn, curl, shear, u, v, kinetic, open, core u, core v, core n, push 0..5, push n, top, moved, cells
const SUMS: i32 = 20;
var<workgroup> sums: array<array<f32, 20>, 64>;

@compute @workgroup_size(64)
fn cs_read(@builtin(local_invocation_index) li: u32) {
    var a: array<f32, 20>;
    let w = cols();
    let wy = rows();
    let n = w * wy;
    let pc = cos(u.pour.w);
    let ps = sin(u.pour.w);
    for (var k = i32(li); k < n; k += i32(READS)) {
        let c = vec2<i32>(k % w, k / w);
        let f = flow(c);
        a[17] = max(a[17], abs(f.x) + abs(f.y));
        // The dye's unrest: its change since last step, over the open cells.
        let p = textureLoad(t_ink, c, 0);
        let now = p.a + (p.r + p.g + p.b) / 3.0;
        let ow = textureLoad(t_fed, c, 0).x < 0.5;
        if (ow) {
            a[18] += abs(now - dye_was[k]);
            a[19] += 1.0;
        }
        dye_was[k] = now;
        if (c.x < 1 || c.y < 1 || c.x > w - 2 || c.y > wy - 2 || !ow) {
            continue;
        }
        let r = flow(c + vec2<i32>(1, 0));
        let l = flow(c - vec2<i32>(1, 0));
        let dn = flow(c + vec2<i32>(0, 1));
        let up = flow(c - vec2<i32>(0, 1));
        let dvx = r.y - l.y;
        let duy = dn.x - up.x;
        let dux = r.x - l.x;
        let dvy = dn.y - up.y;
        a[0] += dvx - duy;
        a[1] += abs(dvx - duy);
        a[2] += length(vec2<f32>(dux - dvy, duy + dvx));
        a[3] += f.x;
        a[4] += f.y;
        a[5] += dot(f, f);
        a[6] += 1.0;
        let x = (f32(c.x) - 0.5) * u.grid.z - u.reach.x - u.pour.x;
        let y = (f32(c.y) - 0.5) * u.grid.z - u.reach.y - u.pour.y;
        let l2 = x * x + y * y;
        if (l2 < 0.25) {
            a[7] += f.x;
            a[8] += f.y;
            a[9] += 1.0;
        }
        if (u.pour.z > 0.5 && l2 >= 0.36 && l2 <= 1.44) {
            let il = 1.0 / sqrt(l2);
            let ex = x * il;
            let ey = y * il;
            let go = f.x * ex + f.y * ey;
            let c2 = ex * ex - ey * ey;
            let s2 = 2.0 * ex * ey;
            a[10] += go * (c2 * ex - s2 * ey);
            a[11] += go * (s2 * ex + c2 * ey);
            a[12] += go * (c2 * c2 - s2 * s2);
            a[13] += go * (2.0 * s2 * c2);
            a[14] += go;
            let ax = pc * ex + ps * ey;
            let ay = -ps * ex + pc * ey;
            a[15] += go * (ax * ax - ay * ay);
            a[16] += 1.0;
        }
    }
    sums[li] = a;
    workgroupBarrier();
    for (var half = READS / 2u; half > 0u; half /= 2u) {
        if (li < half) {
            for (var q = 0; q < SUMS; q++) {
                if (q == 17) {
                    sums[li][q] = max(sums[li][q], sums[li + half][q]);
                } else {
                    sums[li][q] += sums[li + half][q];
                }
            }
        }
        workgroupBarrier();
    }
    if (li != 0u) {
        return;
    }
    let t = sums[0];
    let h2 = 2.0 * u.grid.z;
    let open_n = t[6];
    let per = 1.0 / max(open_n, 1.0);
    let has = select(0.0, 1.0, open_n > 0.0);
    let core = select(0.0, 1.0 / t[9], t[9] > 0.0);
    // core x, y; kinetic; curl; shear; swirl; flow x, y; top; unrest; push 0..5
    out.read[0] = t[7] * core;
    out.read[1] = t[8] * core;
    out.read[2] = t[5] * per * has;
    out.read[3] = t[1] / h2 * per * has;
    out.read[4] = t[2] / h2 * per * has;
    out.read[5] = -0.5 * t[0] / h2 * per * has;
    out.read[6] = t[3] * per * has;
    out.read[7] = t[4] * per * has;
    out.read[8] = t[17];
    out.read[9] = select(t[18] / max(t[19], 1.0) / u.grid.w, 0.0, u.pan.w > 0.5 || t[19] < 1.0);
    let pk = select(0.0, 2.0 / t[16], t[16] > 0.0);
    for (var q = 0; q < 6; q++) {
        out.read[10 + q] = t[10 + q] * select(pk, 0.5 * pk, q == 4);
    }
}
