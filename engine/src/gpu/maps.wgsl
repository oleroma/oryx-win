// The liquid's ink and surface, stepped after its flow, and the maps the look reads, in the
// layout the liquid on the processor draws them (engine/rust/src/host: liquid, ink, height).
// Made with engine/rust/src/gpu/liquid.rs.
struct Maps {
    // cells across and down (the walls' ring too), a cell's size (radii), the step (seconds)
    grid: vec4<f32>,
    // where ink pours (radii from the middle), how fast (a share a second at its middle), its
    // reach squared (radii²)
    pour: vec4<f32>,
    // the ink poured and the liquid's own, as dye (absorbance of red, green, blue; amount)
    pour_dye: vec4<f32>,
    base_dye: vec4<f32>,
    // start afresh (1), how far the ink spreads a step (cells²), how softly limits ease in, ink
    // on (1)
    k: vec4<f32>,
    // the grid's reach (radii, open cells), how far the surface reads its tilt (cells), the
    // surface from the liquid (1) or flat
    k2: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: Maps;
// The flow (depth, flow in radii a second, spin), what was fed (x: wall), the ink and surface
// as the last step left them (or, for the maps, as this one did).
@group(0) @binding(1) var t_read: texture_2d<f32>;
@group(0) @binding(2) var t_fed: texture_2d<f32>;
@group(0) @binding(3) var t_dye: texture_2d<f32>;
@group(0) @binding(4) var t_hgt: texture_2d<f32>;
@group(0) @binding(5) var o_dye: texture_storage_2d<rgba16float, write>;
@group(0) @binding(6) var o_hgt: texture_storage_2d<r32float, write>;
@group(0) @binding(7) var o_flow: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(8) var o_ink: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(9) var o_height: texture_storage_2d<rgba8unorm, write>;

const VEL: f32 = 6.0;
const SLOPE: f32 = 2.0;
const H_REF: f32 = 0.13;
const SOLID: f32 = 6.0;
const DARKEST: f32 = 0.0005;

fn n() -> vec2<i32> {
    return vec2<i32>(u.grid.xy);
}
fn inside(c: vec2<i32>) -> bool {
    return all(c >= vec2<i32>(0)) && all(c < n());
}
fn open(c: vec2<i32>) -> bool {
    return inside(c) && textureLoad(t_fed, c, 0).x < 0.5;
}
// Where cell `c`'s middle is, radii from the shape's middle.
fn place(c: vec2<i32>) -> vec2<f32> {
    return (vec2<f32>(c) + 0.5) * u.grid.z - u.k2.xy - u.grid.z;
}
// Eases `x` into ±`lim` (engine::jm::soft_limit): cut off at 0, bent in from half the limit at 1.
fn soft_limit(x: f32, lim: f32, soft: f32) -> f32 {
    if (soft <= 0.0) {
        return clamp(x, -lim, lim);
    }
    let knee = lim * (1.0 - 0.5 * min(soft, 1.0));
    let a = abs(x);
    if (a <= knee) {
        return x;
    }
    let room = lim - knee;
    let bent = knee + room * (1.0 - 2.0 / (exp(2.0 * (a - knee) / room) + 1.0));
    return sign(x) * bent;
}
// A grid between its cells, straight-line, reading only the liquid's (open) cells; none open:
// the cell `own`'s.
fn between(t: texture_2d<f32>, p: vec2<f32>, own: vec2<i32>) -> vec4<f32> {
    let q = p - 0.5;
    let i = vec2<i32>(floor(q));
    let f = q - floor(q);
    var sum = vec4<f32>(0.0);
    var wt = 0.0;
    for (var k = 0; k < 4; k++) {
        let d = vec2<i32>(k & 1, k >> 1u);
        let c = i + d;
        let w = select(1.0 - f.x, f.x, d.x == 1) * select(1.0 - f.y, f.y, d.y == 1);
        if (w > 0.0 && open(c)) {
            sum += w * textureLoad(t, c, 0);
            wt += w;
        }
    }
    if (wt <= 1e-6) {
        return textureLoad(t, own, 0);
    }
    return sum / wt;
}

// Where the surface heads in open cell `c`: up where the liquid is deep, down in swirls and
// where it runs fast.
fn heading(c: vec2<i32>) -> f32 {
    let r = textureLoad(t_read, c, 0);
    let soft = u.k.z;
    let swirl = -soft_limit(r.w / 12.0, 1.0, soft) * 0.5;
    let fast = -soft_limit(dot(r.yz, r.yz) / 4.0, 1.0, soft) * 0.2;
    return (r.x - 1.0) * 0.6 + swirl + fast;
}

// The ink carried by the flow, spread and poured in; the surface eased toward its target over
// the cell and its open neighbours.
@compute @workgroup_size(8, 8)
fn cs_step(@builtin(global_invocation_id) id: vec3<u32>) {
    let c = vec2<i32>(id.xy);
    if (!inside(c)) {
        return;
    }
    let dt = u.grid.w;
    let ease = min(1.0, dt * 10.0);
    let was = textureLoad(t_hgt, c, 0).x;
    if (!open(c)) {
        textureStore(o_dye, c, select(textureLoad(t_dye, c, 0), u.base_dye, u.k.x > 0.5));
        textureStore(o_hgt, c, vec4<f32>(was * (1.0 - ease), 0.0, 0.0, 1.0));
        return;
    }
    // The surface.
    var sum = 2.0 * heading(c);
    var wt = 2.0;
    let sides = array<vec2<i32>, 4>(vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1));
    for (var k = 0; k < 4; k++) {
        if (open(c + sides[k])) {
            sum += heading(c + sides[k]);
            wt += 1.0;
        }
    }
    let h = select(was + (sum / wt - was) * ease, 0.0, u.k.x > 0.5);
    textureStore(o_hgt, c, vec4<f32>(h, 0.0, 0.0, 1.0));
    // The ink.
    if (u.k.x > 0.5) {
        textureStore(o_dye, c, u.base_dye);
        return;
    }
    let v = textureLoad(t_read, c, 0).yz;
    let came = vec2<f32>(c) + 0.5 - v * dt / u.grid.z;
    var dye = between(t_dye, came, c);
    // Spread: an explicit step kept within its stable reach.
    let own = textureLoad(t_dye, c, 0);
    var around = vec4<f32>(0.0);
    for (var k = 0; k < 4; k++) {
        if (open(c + sides[k])) {
            around += textureLoad(t_dye, c + sides[k], 0) - own;
        }
    }
    dye += min(u.k.y, 0.24) * around;
    // Poured in round the pour's middle.
    let d = place(c) - u.pour.xy;
    let s = 1.0 - dot(d, d) / u.pour.w;
    if (s > 0.0) {
        dye += (u.pour_dye - dye) * (1.0 - exp(-u.pour.z * dt * s * s));
    }
    textureStore(o_dye, c, max(dye, vec4<f32>(0.0)));
}

// The open cell nearest `c` (itself if open), within three cells; (-1, -1) none.
fn nearest(c: vec2<i32>) -> vec2<i32> {
    if (open(c)) {
        return c;
    }
    var best = vec2<i32>(-1);
    var far = 1e9;
    for (var y = -3; y <= 3; y++) {
        for (var x = -3; x <= 3; x++) {
            let q = c + vec2<i32>(x, y);
            let d = f32(x * x + y * y);
            if (d < far && open(q)) {
                far = d;
                best = q;
            }
        }
    }
    return best;
}

// A colour channel shown by a dye's absorbance (sRGB, 0..1).
fn shade(absorb: f32) -> f32 {
    let top = -log(DARKEST);
    return pow(exp(-clamp(absorb, 0.0, top)), 1.0 / 2.2);
}

// The maps, each cell's texel: a wall shows its nearest open cell.
@compute @workgroup_size(8, 8)
fn cs_maps(@builtin(global_invocation_id) id: vec3<u32>) {
    let c = vec2<i32>(id.xy);
    if (!inside(c)) {
        return;
    }
    let s = nearest(c);
    if (s.x < 0) {
        textureStore(o_flow, c, vec4<f32>(128.0 / 255.0, 128.0 / 255.0, 0.0, 1.0));
        textureStore(o_ink, c, vec4<f32>(0.0));
        textureStore(o_height, c, vec4<f32>(128.0 / 255.0, 128.0 / 255.0, 0.0, 1.0));
        return;
    }
    let soft = u.k.z;
    let r = textureLoad(t_read, s, 0);
    // The flow: red across and green down, 128 still.
    var fl = r.yz * (127.0 / VEL);
    let m = length(fl);
    if (soft > 0.0 && m > 0.0) {
        fl *= soft_limit(m, 127.0, soft) / m;
    }
    let rg = clamp(floor(128.0 + fl), vec2<f32>(1.0), vec2<f32>(255.0)) / 255.0;
    textureStore(o_flow, c, vec4<f32>(rg, 0.0, 1.0));
    // The ink: its colour and how solid it is, premultiplied.
    let dye = textureLoad(t_dye, s, 0);
    var ink = vec4<f32>(0.0);
    if (u.k.w > 0.5 && dye.w > 1e-5) {
        let a = clamp((1.0 - exp(-dye.w)) / (1.0 - exp(-SOLID)), 0.0, 1.0);
        let col = vec3<f32>(shade(dye.x / dye.w), shade(dye.y / dye.w), shade(dye.z / dye.w));
        ink = vec4<f32>(col * a, a);
    }
    textureStore(o_ink, c, ink);
    // The surface: its tilt (red, green), thickness (blue).
    let at = vec2<f32>(s) + 0.5;
    let span = u.k2.z;
    let k = 0.35 / (2.0 * H_REF);
    var hx = (between(t_hgt, at + vec2<f32>(span, 0.0), s).x - between(t_hgt, at - vec2<f32>(span, 0.0), s).x) * k;
    var hy = (between(t_hgt, at + vec2<f32>(0.0, span), s).x - between(t_hgt, at - vec2<f32>(0.0, span), s).x) * k;
    let e = 127.0 / SLOPE;
    let tm = length(vec2<f32>(hx, hy)) * e;
    if (soft > 0.0 && tm > 0.0) {
        let keep = soft_limit(tm, 127.0, soft) / tm;
        hx *= keep;
        hy *= keep;
    }
    var tilt = clamp(floor(128.0 + vec2<f32>(hx, hy) * e), vec2<f32>(1.0), vec2<f32>(255.0)) / 255.0;
    if (u.k2.w < 0.5) {
        tilt = vec2<f32>(128.0 / 255.0);
    }
    let thick = 0.5 + soft_limit((r.x - 1.0) * 0.8, 0.5, soft);
    let b = clamp(floor(64.0 + 191.0 * thick), 64.0, 255.0) / 255.0;
    textureStore(o_height, c, vec4<f32>(tilt, b, 1.0));
}
