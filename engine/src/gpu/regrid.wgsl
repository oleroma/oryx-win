// The liquid carried by place from the grid it lay on onto the grid it lies on now
// (engine/rust/src/gpu/regrid.rs). A cell takes what lay where it lies: every cell of the grid
// before that it overlaps, by how much, each read along its limited slopes (piecewise linear:
// nothing overshoots, and what a cell held is shared out between the cells that lie over it).
struct Placed {
    // where the grid's first cell's low corner lies on the one before (its cells), how many of
    // that one's cells a cell is across, nothing taken over: at rest (1)
    at: vec4<f32>,
    // the grid before's cells across and down, a design unit's size before over now, how many
    // fields hold a poured liquid
    was: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: Placed;
@group(0) @binding(1) var t_was: texture_2d<f32>;
// What the grid before was fed (x: wall).
@group(0) @binding(2) var t_fed: texture_2d<f32>;
@group(0) @binding(3) var o_grid: texture_storage_2d<rgba32float, write>;
@group(0) @binding(4) var o_mass: texture_storage_2d<r32float, write>;
@group(0) @binding(5) var o_pair: texture_storage_2d<rg32float, write>;
@group(0) @binding(6) var t_fields: texture_2d_array<f32>;
@group(0) @binding(7) var o_fields: texture_storage_2d_array<rgba32float, write>;

fn inside(q: vec2<i32>) -> bool {
    return all(q >= vec2<i32>(0)) && all(q < vec2<i32>(u.was.xy));
}
fn open(q: vec2<i32>) -> bool {
    return inside(q) && textureLoad(t_fed, q, 0).x < 0.5;
}
// The monotonized central slope of `here` between `down` and `up` (maps.wgsl's `limited`).
fn limited(down: vec4<f32>, here: vec4<f32>, up: vec4<f32>) -> vec4<f32> {
    let a = up - here;
    let b = here - down;
    let m = min(min(2.0 * abs(a), 2.0 * abs(b)), 0.5 * abs(a + b));
    return select(vec4<f32>(0.0), sign(a) * m, a * b > vec4<f32>(0.0));
}

// Cell `c`'s ends on the grid before, and the cells of it they reach over.
struct Span {
    lo: vec2<f32>,
    hi: vec2<f32>,
    first: vec2<i32>,
    last: vec2<i32>,
};
fn span(c: vec2<i32>) -> Span {
    var s: Span;
    s.lo = u.at.xy + vec2<f32>(c) * u.at.z;
    s.hi = s.lo + u.at.z;
    s.first = max(vec2<i32>(floor(s.lo)), vec2<i32>(0));
    s.last = min(vec2<i32>(ceil(s.hi)), vec2<i32>(u.was.xy)) - 1;
    if (u.at.w > 0.5) {
        s.last = s.first - 1;
    }
    return s;
}
// How much of cell `q` of the grid before the span lies over (z), and that part's middle from
// the cell's own (x, y).
fn part(s: Span, q: vec2<i32>) -> vec3<f32> {
    let a = max(s.lo, vec2<f32>(q));
    let b = min(s.hi, vec2<f32>(q) + 1.0);
    let d = max(b - a, vec2<f32>(0.0));
    return vec3<f32>(0.5 * (a + b) - vec2<f32>(q) - 0.5, d.x * d.y);
}

fn read(q: vec2<i32>) -> vec4<f32> {
    return textureLoad(t_was, q, 0);
}
// Open cell `q` read `off` its middle, along its slopes between its open neighbours (a wall
// reads as the cell itself).
fn along(q: vec2<i32>, off: vec2<f32>) -> vec4<f32> {
    let here = read(q);
    let ex = vec2<i32>(1, 0);
    let ey = vec2<i32>(0, 1);
    var up = here;
    var down = here;
    if (open(q + ex)) { up = read(q + ex); }
    if (open(q - ex)) { down = read(q - ex); }
    let sx = limited(down, here, up);
    up = here;
    down = here;
    if (open(q + ey)) { up = read(q + ey); }
    if (open(q - ey)) { down = read(q - ey); }
    return here + off.x * sx + off.y * limited(down, here, up);
}

// What the open cells under cell `c` held, their mean by how much of each it lies over (xyzw),
// and whether there was any.
struct Mean {
    v: vec4<f32>,
    any: bool,
};
fn mean(c: vec2<i32>) -> Mean {
    let s = span(c);
    var sum = vec4<f32>(0.0);
    var all_of = 0.0;
    for (var y = s.first.y; y <= s.last.y; y++) {
        for (var x = s.first.x; x <= s.last.x; x++) {
            let q = vec2<i32>(x, y);
            let p = part(s, q);
            if (p.z > 0.0 && open(q)) {
                sum += p.z * along(q, p.xy);
                all_of += p.z;
            }
        }
    }
    var m: Mean;
    m.any = all_of > 1e-5;
    if (m.any) {
        m.v = sum / all_of;
    }
    return m;
}

// The flow (x, y), solid (z: where nothing lay, a wall till the step says otherwise) and the
// energy its carry smoothed away (w).
@compute @workgroup_size(8, 8)
fn cs_flow(@builtin(global_invocation_id) id: vec3<u32>) {
    let m = mean(vec2<i32>(id.xy));
    let k = u.was.z;
    let v = select(vec4<f32>(0.0, 0.0, 1.0, 0.0), m.v * vec4<f32>(k, k, 1.0, k * k), m.any);
    textureStore(o_grid, vec2<i32>(id.xy), v);
}
// The step's aux (its spin and walls: what the next step's forces read of the last).
@compute @workgroup_size(8, 8)
fn cs_aux(@builtin(global_invocation_id) id: vec3<u32>) {
    let m = mean(vec2<i32>(id.xy));
    textureStore(o_grid, vec2<i32>(id.xy), select(vec4<f32>(0.0, 0.0, 1.0, 0.0), m.v, m.any));
}
// The pressure: a push over a step, speed times length.
@compute @workgroup_size(8, 8)
fn cs_push(@builtin(global_invocation_id) id: vec3<u32>) {
    let m = mean(vec2<i32>(id.xy));
    textureStore(o_pair, vec2<i32>(id.xy), m.v * u.was.z * u.was.z);
}
// The surface: its height (a length) and the shear the water remembers.
@compute @workgroup_size(8, 8)
fn cs_height(@builtin(global_invocation_id) id: vec3<u32>) {
    let m = mean(vec2<i32>(id.xy));
    textureStore(o_pair, vec2<i32>(id.xy), m.v * vec4<f32>(u.was.z, 1.0, 1.0, 1.0));
}
// The mass past its rest: all of it that lay under the cell, walls' too (what they still have to
// give back), so none is lost or made; where nothing lay the layer is at rest.
@compute @workgroup_size(8, 8)
fn cs_mass(@builtin(global_invocation_id) id: vec3<u32>) {
    let s = span(vec2<i32>(id.xy));
    var sum = 0.0;
    for (var y = s.first.y; y <= s.last.y; y++) {
        for (var x = s.first.x; x <= s.last.x; x++) {
            let q = vec2<i32>(x, y);
            let p = part(s, q);
            if (p.z <= 0.0) {
                continue;
            }
            if (open(q)) {
                sum += p.z * along(q, p.xy).x;
            } else {
                sum += p.z * read(q).x;
            }
        }
    }
    textureStore(o_mass, vec2<i32>(id.xy), vec4<f32>(max(sum / (u.at.z * u.at.z), -1.0), 0.0, 0.0, 1.0));
}

// Field `k` of open cell `q` read `off` its middle, as its share of the water (`t_was`, its
// amount) along its slopes, so its share is always one between those round it.
fn share_at(q: vec2<i32>, k: i32) -> vec4<f32> {
    return textureLoad(t_fields, q, k, 0) / max(read(q).x, 1e-6);
}
fn field_along(q: vec2<i32>, off: vec2<f32>, k: i32) -> vec4<f32> {
    let here = share_at(q, k);
    let ex = vec2<i32>(1, 0);
    let ey = vec2<i32>(0, 1);
    var up = here;
    var down = here;
    if (open(q + ex)) { up = share_at(q + ex, k); }
    if (open(q - ex)) { down = share_at(q - ex, k); }
    let sx = limited(down, here, up);
    up = here;
    down = here;
    if (open(q + ey)) { up = share_at(q + ey, k); }
    if (open(q - ey)) { down = share_at(q - ey, k); }
    return here + off.x * sx + off.y * limited(down, here, up);
}
// Every field in use, as maps.wgsl keeps them: each poured liquid's share times the water; and the
// water. Where nothing lay: plain water.
@compute @workgroup_size(8, 8)
fn cs_fields(@builtin(global_invocation_id) id: vec3<u32>) {
    let c = vec2<i32>(id.xy);
    let s = span(c);
    let poured = i32(u.was.w + 0.5);
    var sum: array<vec4<f32>, 9>;
    var water = 0.0;
    var all_of = 0.0;
    for (var y = s.first.y; y <= s.last.y; y++) {
        for (var x = s.first.x; x <= s.last.x; x++) {
            let q = vec2<i32>(x, y);
            let p = part(s, q);
            if (p.z <= 0.0 || !open(q)) {
                continue;
            }
            let wet = p.z * max(along(q, p.xy).x, 0.0);
            for (var k = 0; k < poured; k++) {
                sum[k] += wet * field_along(q, p.xy, k);
            }
            water += wet;
            all_of += p.z;
        }
    }
    if (all_of <= 1e-5) {
        all_of = 1.0;
        sum = array<vec4<f32>, 9>();
        water = 1.0;
    }
    textureStore(o_mass, c, vec4<f32>(water / all_of, 0.0, 0.0, 1.0));
    for (var k = 0; k < 9; k++) {
        textureStore(o_fields, c, k, sum[k] / all_of);
    }
}
