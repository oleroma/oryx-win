// The liquid's ink and surface, stepped after its flow, and the maps the look reads, in the
// layout the liquid on the processor draws them (engine/rust/src/host: liquid, ink, height).
// Made with engine/rust/src/gpu/liquid.rs.
struct Maps {
    // cells across and down (the walls' ring too), a cell's size (radii), the step (seconds)
    grid: vec4<f32>,
    // where ink pours (radii from the middle), how fast (a share a second at its middle), its
    // reach squared (radii²)
    pour: vec4<f32>,
    // what the field this pass carries pours toward (below)
    pour_dye: vec4<f32>,
    // start afresh (1), how far the ink spreads a step (cells²), how softly limits ease in, ink
    // on (1)
    k: vec4<f32>,
    // the grid's reach (radii, open cells), how far the surface reads its tilt (cells), the
    // surface from the liquid (1) or flat
    k2: vec4<f32>,
    // the layer's depth at rest (radii), how long the water remembers the shear it went through
    // (seconds), how far the floor rises under the text where it covers a cell (of the rest
    // depth; 0 no text), how fast the inks fade (a share a second; 0 never)
    k3: vec4<f32>,
    // unused, unused, the first field that starts afresh (a new bucket's), the field the pour
    // pours into
    k4: vec4<f32>,
    // how many liquids pour (the base liquid and the buckets: the fields' 0 to that less 1), how
    // many substeps the ink is carried in this frame, which way it goes first (0 across, 1 down)
    k5: vec4<f32>,
    // The base liquid: its colour times its dye (sRGB).
    base_col: vec4<f32>,
    // Each liquid, the base's first and then each poured one's (the fields' 0 on): its dye, dye
    // times glow.
    liq: array<vec4<f32>, 10>,
};
// The water's liquids, each cell: how much of the water each poured liquid is (its share), and
// nothing else of what it is: its dye and glow are
// worked out from the shares where they are used, from what each liquid is now (u.liq:
// read live, so changing a liquid changes all of it in the water). The rest of the water, 1 less
// what's poured, is the base liquid. So liquids that are the same are the same in the water
// whatever their shares, to the bit, and nothing carried apart from its share can drift from it.
// (Olex 2026-12-14: with every bucket set as the base, where they met the water "boiled": each
// liquid's surface tension was carried beside its share, each corrected on its own, and the two
// drifting apart pulled the surface a cell at a time.)
//   0: the base liquid poured in a colour of its own: its share times that colour (sRGB), its
//      share
//   1 to 8: each bucket there is (k5.x less 1 of them), alike
//   9 (WATER): how much water the cell holds, as the carry moves it (1 at rest): each layer
//      above holds its liquid's share times it, so it moves as its share of the water
// Each field's a layer of one texture array, so a bucket more costs a layer, and any number of
// them mixes alike. (Until 2026-12-14 oily liquids were kept apart and two reagents reacted
// too: Olex, "lets take them out and focus on mixing just liquids".)
const POURED: i32 = 9;
const WATER: i32 = 9;
@group(0) @binding(0) var<uniform> u: Maps;
// The flow (depth, flow in radii a second, spin), what was fed (x: wall), the ink and surface
// (x: its height, y: the shear the water remembers, a second) as the last step left them (or, for the maps, as this one did).
@group(0) @binding(1) var t_read: texture_2d<f32>;
@group(0) @binding(2) var t_fed: texture_2d<f32>;
@group(0) @binding(3) var t_dye: texture_2d<f32>;
@group(0) @binding(4) var t_hgt: texture_2d<f32>;
@group(0) @binding(5) var o_dye: texture_storage_2d_array<rgba32float, write>;
@group(0) @binding(6) var o_hgt: texture_storage_2d<rg32float, write>;
@group(0) @binding(7) var o_flow: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(8) var o_ink: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(9) var o_height: texture_storage_2d<rgba8unorm, write>;
// Every field a carry reads (cs_step: the last substep's; cs_ink: carried along the first way),
// a layer each.
@group(0) @binding(21) var t_src: texture_2d_array<f32>;
// The fastest the liquid flows, cells a second, as its bits (cs_fastest).
@group(0) @binding(11) var<storage, read_write> fastest: atomic<u32>;
// Every field, for cs_maps, as this step left them (a layer each).
@group(0) @binding(20) var t_f: texture_2d_array<f32>;

const VEL: f32 = 6.0;
const SLOPE: f32 = 2.0;
const H_REF: f32 = 0.13;
const SOLID: f32 = 6.0;
// The shear the flow map's alpha holds at its most (254), a second, read as its square root
// (the look's STIR_MOST).
const STIR_MOST: f32 = 80.0;
// How many times what flows through a pour is taken over by it as it crosses it.
const PASSED: f32 = 8.0;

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
// How much of cell `c` the text's shallows cover (what was fed, w).
fn cover_at(c: vec2<i32>) -> f32 {
    return clamp(textureLoad(t_fed, c, 0).w, 0.0, 1.0);
}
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

// How fast the flow at cell `c` slides past and stretches itself (a second, radii a second per
// radius), read H_REF across whatever the grid, as the look reads it: its change less its plain
// turning, so a swirl that only turns stirs nothing.
fn shear_at(c: vec2<i32>) -> f32 {
    let at = vec2<f32>(c) + 0.5;
    let span = u.k2.z;
    let dx = (between(t_read, at + vec2<f32>(span, 0.0), c).yz - between(t_read, at - vec2<f32>(span, 0.0), c).yz) / (2.0 * span * u.grid.z);
    let dy = (between(t_read, at + vec2<f32>(0.0, span), c).yz - between(t_read, at - vec2<f32>(0.0, span), c).yz) / (2.0 * span * u.grid.z);
    let slide = dx.y + dy.x;
    return sqrt(2.0 * (dx.x * dx.x + dy.y * dy.y) + slide * slide);
}

// The surface where the liquid stands: its depth over the layer's rest depth (radii), flat over
// the walls. Nothing else moves it: a swirl on a level layer leaves the surface level. And the
// shear the water remembers: carried with it, easing toward the shear where it is now over k3.y
// seconds, as ink stretched on its way still shows it. A swirl's water flows on through the spots
// where its own shear and a neighbour's cancel, so those spots remember the shear it came
// through. Once a frame, before the ink's substeps (it reads only the flow and the last frame's
// surface: worked out in every substep, it came out the same each time).
@compute @workgroup_size(8, 8)
fn cs_surface(@builtin(global_invocation_id) id: vec3<u32>) {
    let c = vec2<i32>(id.xy);
    if (!inside(c)) {
        return;
    }
    if (!open(c)) {
        textureStore(o_hgt, c, vec4<f32>(0.0, 0.0, 0.0, 1.0));
        return;
    }
    // The water's own, which a floor under the text doesn't push off (`sim_div`); the look draws
    // the text's dip at each pixel (`shoal`).
    let dt = u.grid.w;
    let h = (textureLoad(t_read, c, 0).x - 1.0) * u.k3.x;
    let flow = textureLoad(t_read, c, 0).yz;
    let trail = vec2<f32>(c) + 0.5 - flow * dt / u.grid.z;
    let was = between(t_hgt, trail, c).y;
    let kept = was + (shear_at(c) - was) * (1.0 - exp(-dt / max(u.k3.y, 1e-3)));
    textureStore(o_hgt, c, vec4<f32>(h, kept, 0.0, 1.0));
}

// The ink carried by the flow along one way, spread and poured in (cs_ink carries it along the
// other). Every field carried along the first way (across, or down every other frame); cs_ink
// carries them along the other. All of them in one pass, each cell's: a pass a field cost a
// dispatch each, and the carry's many substeps made Goo lab lag.
@compute @workgroup_size(8, 8)
fn cs_step(
    @builtin(global_invocation_id) id: vec3<u32>,
    @builtin(local_invocation_index) lid: u32,
    @builtin(workgroup_id) group: vec3<u32>,
) {
    let c = vec2<i32>(id.xy);
    let row = tile_row(c, first_way(), lid, group);
    let live = inside(c);
    for (var i = 0; i <= pouring(); i++) {
        let k = nth(i);
        if (fresh(k)) {
            if (live) {
                textureStore(o_dye, c, k, afresh(k));
            }
        } else {
            tile_field(row, k);
            if (live && !row.open) {
                textureStore(o_dye, c, k, textureLoad(t_src, c, k, 0));
            } else if (live) {
                textureStore(o_dye, c, k, carried(row, k));
            }
        }
    }
}

// The fields carried: the poured liquids' (0 to pouring() less 1), then the water's, last.
fn nth(i: i32) -> i32 {
    return select(i, WATER, i >= pouring());
}

// Whether field `k` starts afresh: every one on a new grid, a new bucket's when it's added.
fn fresh(k: i32) -> bool {
    return u.k.x > 0.5 || (k != WATER && f32(k) >= u.k4.z);
}

// What field `k` starts as: all water, and none of any poured liquid.
fn afresh(k: i32) -> vec4<f32> {
    return select(vec4<f32>(0.0), vec4<f32>(1.0), k == WATER);
}

// The ink's carry, cell by cell: as much as flows through each side of a cell goes out of it
// and into the cell on the other side, so none is made or lost on the way (a flux form, in full
// floats): the strip the flow sweeps through the side in a substep, the cells it sweeps whole and
// a part of the last, read along a slope limited so it never overshoots (monotonized central:
// Lin and Rood's flux-form semi-Lagrangian, one way at a time, the two ways taking turns going
// first). The water itself is carried so (the WATER field), and each liquid as its share of the
// water that flows: so a liquid's share in a cell is always a blend of the shares it came from,
// between none and all, where the flow gathers or spreads the water alike. Liquids spread into
// each other across each side (Spread), and the water levels out across it (LEVEL), each liquid
// going with it as its share. (Until 2026-12-14 each liquid was carried on its own: where the
// cell-centred flow gathered or spread the water a cell at a time, the shares came to more than
// the water in some cells and less in the next, a grain of the base liquid showing through the
// poured one; and shares carried below none and set back to none made liquid out of nothing, so
// a little pour took over the whole shape. Before that, until 2026-12-14 too, the ink was traced
// back in half floats and every pour drained.)

// The way this frame's carry goes first, and the other (1 across, 0 down).
fn first_way() -> vec2<i32> {
    return select(vec2<i32>(1, 0), vec2<i32>(0, 1), u.k5.z > 0.5);
}

// A substep's length, seconds: the frame's in k5.y parts, so the flow sweeps a few cells at most.
fn substep() -> f32 {
    return u.grid.w / max(u.k5.y, 1.0);
}

// The water cell `c` holds (none past the liquid).
fn water(c: vec2<i32>) -> f32 {
    if (!open(c)) {
        return 0.0;
    }
    return textureLoad(t_src, c, WATER, 0).w;
}

// Field `k`'s share of the water in cell `c` (all of it for the water's own field; none past the
// liquid).
fn share(c: vec2<i32>, k: i32) -> vec4<f32> {
    if (k == WATER) {
        return vec4<f32>(1.0);
    }
    let w = water(c);
    if (w < 1e-6) {
        return vec4<f32>(0.0);
    }
    return textureLoad(t_src, c, k, 0) / w;
}

// The monotonized central slope of `here` between `down` and `up`: none where it turns, never
// steeper than twice either side's.
fn limited(down: vec4<f32>, here: vec4<f32>, up: vec4<f32>) -> vec4<f32> {
    let a = up - here;
    let b = here - down;
    let m = min(min(2.0 * abs(a), 2.0 * abs(b)), 0.5 * abs(a + b));
    return select(vec4<f32>(0.0), sign(a) * m, a * b > vec4<f32>(0.0));
}

// How the water and field `k`'s share slope along `w` through cell `c` (a cell's worth; a wall
// reads as the cell itself): the water's in x, the share's after.
fn water_slope(c: vec2<i32>, w: vec2<i32>) -> f32 {
    let here = water(c);
    let up = select(here, water(c + w), open(c + w));
    let down = select(here, water(c - w), open(c - w));
    return limited(vec4<f32>(down), vec4<f32>(here), vec4<f32>(up)).x;
}
fn share_slope(c: vec2<i32>, w: vec2<i32>, k: i32) -> vec4<f32> {
    let here = share(c, k);
    let up = select(here, share(c + w, k), open(c + w));
    let down = select(here, share(c - w, k), open(c - w));
    return limited(down, here, up);
}

// How far the flow sweeps through the side between cell `c` and the next along `w`, cells (along
// `w`; none where either is a wall).
fn swept(c: vec2<i32>, w: vec2<i32>) -> f32 {
    let n = c + w;
    if (!open(c) || !open(n)) {
        return 0.0;
    }
    let v = 0.5 * (textureLoad(t_read, c, 0).yz + textureLoad(t_read, n, 0).yz);
    return clamp(dot(v, vec2<f32>(w)) * substep() / u.grid.z, -SWEPT_MOST, SWEPT_MOST);
}

// The most a substep's flow sweeps through a side, cells (frames are cut into substeps so it
// needn't: past it the carry would lag the flow).
const SWEPT_MOST: f32 = 6.0;
// How fast the water levels out across a side, of the difference a substep: where the
// cell-centred flow has gathered more water in one cell than the next, it flows back, as the
// water's weight would push it (the flow itself never sees a cell's worth of it).
const LEVEL: f32 = 0.1;

// What of field `k` flows through the side between cell `c` and the next along `w`, along `w`,
// a cell's worth: the water of the strip the flow sweeps through it, each liquid as its share of
// that water; the water levelling out across it; and what spreads across it.
fn through(c: vec2<i32>, w: vec2<i32>, k: i32) -> vec4<f32> {
    let n = c + w;
    if (!open(c) || !open(n)) {
        return vec4<f32>(0.0);
    }
    let d = swept(c, w);
    var f = vec4<f32>(0.0);
    let a = abs(d);
    let whole = i32(floor(a));
    let part = a - f32(whole);
    // From the side it flows from: the cells it sweeps whole, then a part of the next.
    let back = select(-w, w, d < 0.0);
    let first = select(c, n, d < 0.0);
    let toward = select(1.0, -1.0, d < 0.0);
    for (var j = 0; j < whole; j++) {
        let at = first + j * back;
        f += water(at) * share(at, k);
    }
    if (part > 0.0) {
        let last = first + whole * back;
        // The part of it next to the side: the middle of that part, read along its slopes.
        let half = 0.5 * (1.0 - part) * toward;
        let wet = max(water(last) + half * water_slope(last, w), 0.0);
        f += part * wet * (share(last, k) + half * share_slope(last, w, k));
    }
    f *= sign(d);
    // The water levelling out, from the deeper side, each liquid as its share there.
    let level = LEVEL * (water(c) - water(n));
    f += level * select(share(n, k), share(c, k), level > 0.0);
    // The spread across the side, each liquid's share from the fuller to the emptier.
    if (u.k.y > 0.0 && k != WATER) {
        let wet = 0.5 * (water(c) + water(n));
        f -= min(u.k.y, 0.24) / max(u.k5.y, 1.0) * wet * (share(n, k) - share(c, k));
    }
    // A floor under the side (the text's or an icon's, `k3.z` of the rest depth where whole)
    // passes only as much as the water's depth across it, as the flow's own sides do
    // (`sim_face`): none at Depth 0, so no ink crosses into the zone.
    return f * (1.0 - 0.5 * (cover_at(c) + cover_at(n)) * u.k3.z);
}

// Field `k` of cell `c` carried a substep along way `w`: what flowed in and out through its two
// sides along it (`r`: what every field's carry reads there, `tile_row`; the field's shares in
// the tile, `tile_field`).
fn carried(r: Row, k: i32) -> vec4<f32> {
    let own = textureLoad(t_src, r.c, k, 0);
    let q0 = tile_share_at(r, -2, k);
    let q1 = tile_share_at(r, -1, k);
    let q2 = tile_share_at(r, 0, k);
    let q3 = tile_share_at(r, 1, k);
    let q4 = tile_share_at(r, 2, k);
    let into = side_flux(r.back, r.c - r.w, r.w, k, q0, q1, q2, q3);
    let out = side_flux(r.on, r.c, r.w, k, q1, q2, q3, q4);
    return own + into - out;
}

// What a workgroup's carry along a way reads, each cell's once (each cell's carry of each field
// read its neighbours' all again, a few dozen texels a field a side, and the carry's substeps
// were most of the liquid's time): its 8 × 8 cells and REACH more each way along the way, a
// row of TILE_ALONG along it for each of its 8 across. The arithmetic is `through`'s, to the bit.
const TILE: i32 = 8;
const REACH: i32 = 2;
const TILE_ALONG: i32 = TILE + 2 * REACH;
const TILE_CELLS: i32 = TILE_ALONG * TILE;
var<workgroup> tile_open: array<u32, TILE_CELLS>;
var<workgroup> tile_water: array<f32, TILE_CELLS>;
var<workgroup> tile_cover: array<f32, TILE_CELLS>;
var<workgroup> tile_flow: array<vec2<f32>, TILE_CELLS>;
// One field's share of the water in each cell of the tile (`tile_field`).
var<workgroup> tile_share: array<vec4<f32>, TILE_CELLS>;

// What every field's carry along way `w` reads round cell `c`: its place in the tile (`at` along
// the way, `b` across), whether it is open, and its two sides along `w`, the one it shares with
// the cell before and the one with the cell after.
struct Row {
    c: vec2<i32>,
    w: vec2<i32>,
    group: vec3<u32>,
    lid: i32,
    at: i32,
    b: i32,
    open: bool,
    back: Side,
    on: Side,
};

// A side between two cells along a row: whether the water passes it (both open); how far the
// flow sweeps through it (cells, `swept`), and the part of a cell it sweeps (`part`), which is
// the cell after the side when it flows back (`from_after`), that part's middle from the
// cell's middle (`half`), the water in it (`wet`); whether the cells before and after the two
// are open (`lo`, `hi`: what the slopes read); the water levelling out across it (`level`), how
// much spreads across it a share (`spread`), and what of it a floor under the text lets through
// (`floor`), all as `through` works them out. `far`: it sweeps a whole cell or more, so
// `through` itself carries it (it reads past the row).
struct Side {
    on: bool,
    far: bool,
    from_after: bool,
    lo: bool,
    hi: bool,
    d: f32,
    part: f32,
    half: f32,
    wet: f32,
    level: f32,
    spread: f32,
    floor: f32,
};

// A cell of the tile as a row reads it: open, its water (none past the liquid), how much of it
// the text's floor covers, and its flow.
struct Cell {
    open: bool,
    water: f32,
    cover: f32,
    flow: vec2<f32>,
};

// The cell of the tile `at` along way `w` and `b` across, of the workgroup `group`.
fn tile_cell(group: vec3<u32>, w: vec2<i32>, at: i32, b: i32) -> vec2<i32> {
    let across = vec2<i32>(1, 1) - w;
    return vec2<i32>(group.xy) * TILE + (at - REACH) * w + b * across;
}

fn tile_index(at: i32, b: i32) -> i32 {
    return at * TILE + b;
}

fn tile_at(at: i32, b: i32) -> Cell {
    let j = tile_index(at, b);
    return Cell(tile_open[j] != 0u, tile_water[j], tile_cover[j], tile_flow[j]);
}

// The tile read for the carry along way `w` (its cells shared by the workgroup, `lid` the cell's
// own place in it), and cell `c`'s row. Every cell of the workgroup calls it.
fn tile_row(c: vec2<i32>, w: vec2<i32>, lid: u32, group: vec3<u32>) -> Row {
    for (var j = i32(lid); j < TILE_CELLS; j += TILE * TILE) {
        let at = tile_cell(group, w, j / TILE, j % TILE);
        var open = false;
        var water = 0.0;
        var cover = 0.0;
        var flow = vec2<f32>(0.0);
        if (inside(at)) {
            let fed = textureLoad(t_fed, at, 0);
            open = fed.x < 0.5;
            cover = clamp(fed.w, 0.0, 1.0);
            water = select(0.0, textureLoad(t_src, at, WATER, 0).w, open);
            flow = textureLoad(t_read, at, 0).yz;
        }
        tile_open[j] = select(0u, 1u, open);
        tile_water[j] = water;
        tile_cover[j] = cover;
        tile_flow[j] = flow;
    }
    workgroupBarrier();
    let local = c - vec2<i32>(group.xy) * TILE;
    let across = vec2<i32>(1, 1) - w;
    var r: Row;
    r.c = c;
    r.w = w;
    r.group = group;
    r.lid = i32(lid);
    r.at = dot(local, w) + REACH;
    r.b = dot(local, across);
    let c0 = tile_at(r.at - 2, r.b);
    let c1 = tile_at(r.at - 1, r.b);
    let c2 = tile_at(r.at, r.b);
    let c3 = tile_at(r.at + 1, r.b);
    let c4 = tile_at(r.at + 2, r.b);
    r.open = c2.open;
    r.back = side_of(w, c0, c1, c2, c3);
    r.on = side_of(w, c1, c2, c3, c4);
    return r;
}

// Field `k`'s share of the water in each cell of the tile (as `share`), for every cell of the
// workgroup to read (`tile_share_at`). Every cell of the workgroup calls it, for each field but
// the water (whose share is all of it everywhere).
fn tile_field(r: Row, k: i32) {
    if (k == WATER) {
        return;
    }
    // Every cell has read the last field's.
    workgroupBarrier();
    for (var j = r.lid; j < TILE_CELLS; j += TILE * TILE) {
        let water = tile_water[j];
        var share = vec4<f32>(0.0);
        if (water >= 1e-6) {
            share = textureLoad(t_src, tile_cell(r.group, r.w, j / TILE, j % TILE), k, 0) / water;
        }
        tile_share[j] = share;
    }
    workgroupBarrier();
}

// Field `k`'s share of the water in the cell `i` along the row from cell `r`'s own (as `share`).
fn tile_share_at(r: Row, i: i32, k: i32) -> vec4<f32> {
    if (k == WATER) {
        return vec4<f32>(1.0);
    }
    return tile_share[tile_index(r.at + i, r.b)];
}

// The side between cells `a` and `b` (the next along `w`), `lo` the cell before `a` and `hi`
// the one after `b`.
fn side_of(w: vec2<i32>, lo: Cell, a: Cell, b: Cell, hi: Cell) -> Side {
    var s: Side;
    s.on = a.open && b.open;
    if (!s.on) {
        return s;
    }
    let v = 0.5 * (a.flow + b.flow);
    s.d = clamp(dot(v, vec2<f32>(w)) * substep() / u.grid.z, -SWEPT_MOST, SWEPT_MOST);
    let whole = i32(floor(abs(s.d)));
    s.part = abs(s.d) - f32(whole);
    s.far = whole > 0;
    s.from_after = s.d < 0.0;
    s.lo = lo.open;
    s.hi = hi.open;
    let toward = select(1.0, -1.0, s.from_after);
    s.half = 0.5 * (1.0 - s.part) * toward;
    var down = select(a.water, lo.water, lo.open);
    var here = a.water;
    var up = b.water;
    if (s.from_after) {
        down = a.water;
        here = b.water;
        up = select(b.water, hi.water, hi.open);
    }
    let slope = limited(vec4<f32>(down), vec4<f32>(here), vec4<f32>(up)).x;
    s.wet = max(here + s.half * slope, 0.0);
    s.level = LEVEL * (a.water - b.water);
    s.spread = min(u.k.y, 0.24) / max(u.k5.y, 1.0) * (0.5 * (a.water + b.water));
    s.floor = 1.0 - 0.5 * (a.cover + b.cover) * u.k3.z;
    return s;
}

// `through` of side `s` (at cell `c`, along `w`) for field `k`, its shares in the cell before
// the side's two (`q0`), in its two (`q1`, `q2`) and in the one after (`q3`).
fn side_flux(
    s: Side,
    c: vec2<i32>,
    w: vec2<i32>,
    k: i32,
    q0: vec4<f32>,
    q1: vec4<f32>,
    q2: vec4<f32>,
    q3: vec4<f32>,
) -> vec4<f32> {
    if (s.far) {
        return through(c, w, k);
    }
    if (!s.on) {
        return vec4<f32>(0.0);
    }
    var f = vec4<f32>(0.0);
    if (s.part > 0.0) {
        var down = select(q1, q0, s.lo);
        var here = q1;
        var up = q2;
        if (s.from_after) {
            down = q1;
            here = q2;
            up = select(q2, q3, s.hi);
        }
        f += s.part * s.wet * (here + s.half * limited(down, here, up));
    }
    f *= sign(s.d);
    f += s.level * select(q2, q1, s.level > 0.0);
    if (u.k.y > 0.0 && k != WATER) {
        f -= s.spread * (q2 - q1);
    }
    return f * s.floor;
}

// Every field carried along the other way, faded and poured in.
@compute @workgroup_size(8, 8)
fn cs_ink(
    @builtin(global_invocation_id) id: vec3<u32>,
    @builtin(local_invocation_index) lid: u32,
    @builtin(workgroup_id) group: vec3<u32>,
) {
    let c = vec2<i32>(id.xy);
    // Carried along the other way (cs_step carried them along the first).
    let way = vec2<i32>(1, 1) - first_way();
    let row = tile_row(c, way, lid, group);
    let live = inside(c);
    let wet = carried(row, WATER).w;
    for (var i = 0; i <= pouring(); i++) {
        let k = nth(i);
        if (!fresh(k)) {
            tile_field(row, k);
        }
        if (live) {
            textureStore(o_dye, c, k, ink_of(row, k, wet));
        }
    }
}

// Field `k` of the cell of row `r` carried along the other way, faded and poured in (`wet`: the
// water it holds now).
fn ink_of(r: Row, k: i32, wet: f32) -> vec4<f32> {
    let c = r.c;
    let dt = substep();
    if (!r.open || fresh(k)) {
        return textureLoad(t_src, c, k, 0);
    }
    if (k == WATER) {
        return max(vec4<f32>(wet), vec4<f32>(0.0));
    }
    var dye = carried(r, k);
    // Faded: the poured fluid turns back into base liquid (its share shrinks; the base's is
    // the rest).
    dye *= exp(-u.k3.w * dt);
    // Poured in round the pour's middle, at Pour's rate and at the rate water flows through
    // the pour (PASSED times its width a crossing), the poured liquid toward all the water
    // there and every other toward none, so what leaves the pour is the poured liquid even
    // where a stream rushes the water through it. (Until 2026-12-14 only at Pour's rate: a
    // stream sucked the water round the pour through it faster than the pour could take its
    // place, and a quarter of what it carried off was the liquid that was there before, so a
    // bucket poured over another never washed it out.)
    let d = place(c) - u.pour.xy;
    let s = 1.0 - dot(d, d) / u.pour.w;
    if (s > 0.0 && u.pour.z > 0.0) {
        let through = PASSED * length(textureLoad(t_read, c, 0).yz) / sqrt(u.pour.w);
        let into = select(vec4<f32>(0.0), u.pour_dye * wet, f32(k) == u.k4.w);
        dye += (into - dye) * (1.0 - exp(-(u.pour.z + through) * dt * s * s));
    }
    // Shares and colours are never below none (the carry keeps them there but for
    // rounding).
    return max(dye, vec4<f32>(0.0));
}

// How many liquids pour: the fields 0 to that less 1 hold them.
fn pouring() -> i32 {
    return clamp(i32(u.k5.x + 0.5), 1, POURED);
}

// The fields of cell `c` as this step left them (cs_maps); none past the liquids there are.
fn fields_at(c: vec2<i32>) -> array<vec4<f32>, 10> {
    var f: array<vec4<f32>, 10>;
    let w = max(textureLoad(t_f, c, WATER, 0).w, 1e-6);
    for (var k = 0; k < pouring(); k++) {
        f[k] = textureLoad(t_f, c, k, 0) / w;
    }
    return f;
}

// What of the water each poured liquid of fields `f` is (none below none; together never more
// than all of it), and all of them together, last.
fn shares_of(f: array<vec4<f32>, 10>) -> array<f32, 10> {
    var s: array<f32, 10>;
    var all = 0.0;
    for (var k = 0; k < pouring(); k++) {
        s[k] = max(f[k].w, 0.0);
        all += s[k];
    }
    let over = select(1.0, 1.0 / all, all > 1.0);
    for (var k = 0; k < pouring(); k++) {
        s[k] *= over;
    }
    s[POURED] = min(all, 1.0);
    return s;
}

// The fastest the liquid flows anywhere, cells a second: each open cell's speed, the most kept
// (a positive float's bits order as the float does).
@compute @workgroup_size(8, 8)
fn cs_fastest(@builtin(global_invocation_id) id: vec3<u32>) {
    let c = vec2<i32>(id.xy);
    if (!open(c)) {
        return;
    }
    let speed = length(textureLoad(t_read, c, 0).yz) / u.grid.z;
    atomicMax(&fastest, bitcast<u32>(speed));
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

// The maps, each cell's texel: a wall shows its nearest open cell.
@compute @workgroup_size(8, 8)
fn cs_maps(@builtin(global_invocation_id) id: vec3<u32>) {
    let c = vec2<i32>(id.xy);
    if (!inside(c)) {
        return;
    }
    // A wall far from any water (past the shape) shows none: no flow, no ink, no surface (blue
    // 0, which the look and the tests read as no liquid). The text's zone makes no walls: its
    // floor only narrows the water (`sim_face`).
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
    // Its alpha: the shear the water remembers, square-rooted against STIR_MOST, 0 to 254 (255 is
    // the processor's liquid's: none remembered).
    let kept = floor(254.0 * sqrt(clamp(textureLoad(t_hgt, s, 0).y / STIR_MOST, 0.0, 1.0)) + 0.5) / 255.0;
    // The water's liquids, mixed: the base's by its share and each poured one's. Its dye (alpha)
    // and colour times it (sRGB, a straight blend of the colours by how much dye each brings),
    // and how much it glows for its dye (the flow map's blue, a quarter: Bucket::glow).
    var f = fields_at(s);
    if (u.k.w < 0.5) {
        f = array<vec4<f32>, 10>();
    }
    let sh = shares_of(f);
    let rest = 1.0 - sh[POURED];
    var colour = u.base_col.xyz * rest;
    var dye = u.liq[0].x * rest;
    var light = u.liq[0].y * rest;
    for (var k = 0; k < pouring(); k++) {
        // The same scale for every share when they came to more than all the water.
        let scale = select(1.0, sh[k] / f[k].w, f[k].w > 1e-6);
        colour += u.liq[k + 1].x * max(f[k].xyz, vec3<f32>(0.0)) * scale;
        dye += u.liq[k + 1].x * sh[k];
        light += u.liq[k + 1].y * sh[k];
    }
    let glows = select(0.0, light / dye, dye > 1e-4);
    textureStore(o_flow, c, vec4<f32>(rg, clamp(glows / 4.0, 0.0, 1.0), kept));
    textureStore(o_ink, c, clamp(vec4<f32>(colour, dye), vec4<f32>(0.0), vec4<f32>(1.0)));
    // The surface: its tilt (red, green), thickness (blue).
    let at = vec2<f32>(s) + 0.5;
    let span = u.k2.z;
    // The surface's slope, read over the dot's own spacing (H_REF) whatever the grid's cells.
    let k = 1.0 / (2.0 * H_REF);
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
    // The surface's height (blue): the water's. A floor under the text pushes none off
    // (`sim_div`), so it is smooth across the text's edge whatever the cells; the look draws the
    // text's dip at each pixel from its own zone (`shoal`), its one depth there, so the water's
    // edge over the text is as sharp as the letters and never steps with the grid (Olex
    // 2026-12-17: Oryx's rough edges "of depth map", then a double ring). Over a floor the
    // cell's mass is of the thinner water there, so what it holds past its rest raises the
    // surface only that share as high.
    let room = 1.0 - cover_at(s) * u.k3.z;
    let thick = 0.5 + soft_limit((r.x - 1.0) * room * 0.8, 0.5, soft);
    let b = clamp(floor(64.0 + 191.0 * thick), 64.0, 255.0) / 255.0;
    // Alpha: always whole. The look draws the shallows' dip from the app's own zone (`shoal`),
    // and an app's bitmap scales every colour by its alpha (Android's `setPixels` premultiplies):
    // the floor's cover here made Swipely read the depth and slope as next to none under its
    // icons, a ring of depth round each (Olex 2026-12-17, build 619: "banding like before").
    textureStore(o_height, c, vec4<f32>(tilt, b, 1.0));
}
