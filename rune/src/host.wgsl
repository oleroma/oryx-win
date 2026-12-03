// Oryx (Rune)'s own part of the goo's shader: the input's frame (the well and the chosen tab), drawn into a see-through
// picture (copied from the modules playground's host.wgsl; only the ending differs). How the goo is lit and coloured (the look) is the engine's, made from the one source
// both apps draw with (engine/shader/goo.look, made into WGSL as engine/rust/src/look/goo.wgsl);
// the page puts it in at the "// @look" line. This file holds only what is the dot's own:
//  - its distance: the frame's (`Frame`, below);
//  - the liquid's grid (reach and cells from the engine) and its maps, read as swipely's `.eval`
//    reads them (in their own texels, texel centres at .5);
//  - the text's cover (Shallows to the pixel: the look's `shoalAt`);
//  - main: one pixel, the look's colour over the page's background.

struct Dot {
    dot: vec4f,       // the shape's middle (px), its corners' radius (px), how soft its edge is (px)
    grid: vec4f,      // the liquid's reach each way (radii), its cells across and down
    glint: vec4f,     // the sparkles' cells across and down, a cell's size (radii), maps on (1)
    accent: vec4f,    // the dot's colour (rgb) and how solid its water is (a)
    skin: vec4f,      // sa (Skin glow), ia (its shell, px), pa, k (how far shapes melt, px)
    glowCol: vec4f,   // ga: the skin glow's colour
    back: vec4f,      // the page's background (rgb)
    box: vec4f,       // half its width and height (px), half its smaller side (px), text on (1)
};
@group(0) @binding(1) var<uniform> D: Dot;
@group(0) @binding(2) var liqMap: texture_2d<f32>;
@group(0) @binding(3) var inkMap: texture_2d<f32>;
@group(0) @binding(4) var hgtMap: texture_2d<f32>;
@group(0) @binding(5) var glintMap: texture_2d<f32>;
@group(0) @binding(6) var linearClamp: sampler;
@group(0) @binding(7) var textMap: texture_2d<f32>;

fn evalMap(m: texture_2d<f32>, g: vec2f) -> vec4f {
    let s = vec2f(textureDimensions(m));
    return textureSampleLevel(m, linearClamp, g / s, 0.0);
}

fn flowN2() -> vec2f { return D.grid.zw; }
fn reach2() -> vec2f { return D.grid.xy; }
fn gridAt(q: vec2f) -> vec2f {
    let g = (q + reach2()) * (0.5 * flowN2() / reach2()) + 1.0;
    return clamp(g, vec2f(0.5), flowN2() + 1.5);
}
fn cellR() -> f32 { return 2.0 * reach2().x / max(flowN2().x, 1.0); }
fn glintN2() -> vec2f { return D.glint.xy; }
fn glintCell() -> f32 { return D.glint.z; }
fn liqAt(g: vec2f) -> vec4f { return evalMap(liqMap, g); }
fn hgtAt(g: vec2f) -> vec4f { return evalMap(hgtMap, g); }
fn inkAt(g: vec2f) -> vec4f { return evalMap(inkMap, g); }
fn glintAt(c: vec2f) -> vec4f {
    let n = vec2i(textureDimensions(glintMap));
    return textureLoad(glintMap, clamp(vec2i(c), vec2i(0), n - 1), 0);
}
fn mapsOn() -> bool { return D.glint.w > 0.5; }
// Shallows to the pixel: the text's cover at p, from its picture centred on the shape.
fn shoalAt(p: vec2f) -> f32 {
    if (D.box.w < 0.5) { return 0.0; }
    let n = vec2f(textureDimensions(textMap));
    return textureSampleLevel(textMap, linearClamp, (p - (D.dot.xy - 0.5 * n)) / n, 0.0).a;
}

// The input's frame (Oryx's own part): the well, a rounded box, with the chosen pill's tab
// rising out of its top, joined by curves bending the other way (see `frame.rs`). Device px.
struct Frame {
    well: vec4f,      // left, top, right, bottom
    wellR: vec4f,     // its corners' radius
    tab: vec4f,       // left, right, top, on (1)
    tabR: vec4f,      // its top corners' radius, the curves' radius, flush left (1), flush right (1)
    glow: array<vec4f, 12>, // per layer: colour (straight alpha), then spread, blur, offset x, y
    glowN: vec4f,     // how many layers, the flicker (0..1), the depth's rounding (px)
    line: vec4f,      // the frame's border colour (straight alpha)
    shade: vec4f,     // the deck's shade into it: from y, how deep (px), how strong; the border's width (px)
    outer: vec4f,     // the tab's shadow on the pills beside it: above y, how strong, how deep (px)
    clip: vec4f,      // the panel's box (left, top, right, bottom, px), which the tab's shadow stays in
    clipR: vec4f,     // the panel's corners' radius (px)
};
@group(0) @binding(8) var<uniform> F: Frame;

fn roundBox(p: vec2f, c: vec2f, h: vec2f, r: f32) -> f32 {
    let q = abs(p - c) - (h - r);
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - r;
}
fn field(p: vec2f) -> f32 {
    let c = 0.5 * (F.well.xy + F.well.zw);
    let h = 0.5 * (F.well.zw - F.well.xy);
    let r = F.wellR.x;
    var d = roundBox(p, c, h, r);
    if (F.tab.w > 0.5) {
        let top = F.well.y;
        let bottom = top + r + 0.5;
        let tc = vec2f(0.5 * (F.tab.x + F.tab.y), 0.5 * (F.tab.z + bottom));
        let th = vec2f(0.5 * (F.tab.y - F.tab.x), 0.5 * (bottom - F.tab.z));
        let tr = select(0.0, F.tabR.x, p.y < tc.y);
        d = min(d, roundBox(p, tc, th, tr));
        let f = F.tabR.y;
        if (f > 0.0 && F.tabR.z < 0.5) {
            let sq = roundBox(p, vec2f(F.tab.x - 0.5 * f, top - 0.5 * f), vec2f(0.5 * f), 0.0);
            d = min(d, max(sq, f - length(p - vec2f(F.tab.x - f, top - f))));
        }
        if (f > 0.0 && F.tabR.w < 0.5) {
            let sq = roundBox(p, vec2f(F.tab.y + 0.5 * f, top - 0.5 * f), vec2f(0.5 * f), 0.0);
            d = min(d, max(sq, f - length(p - vec2f(F.tab.y + f, top - f))));
        }
    }
    return d;
}
// The glow shining in from the rim, as the GPUI Oryx's frame light (`raster::glow`): each layer
// full over its `spread` in, then fading out over its `blur` as the square of the way; the depth
// it goes by rounded where edges meet (a crease shows as a line in the light), and burning
// brighter and deeper where the liquid churns (Flicker). Premultiplied, the last layer on top.
fn depthAt(p: vec2f) -> f32 { return max(-field(p), 0.0); }
fn glowDepth(p: vec2f) -> f32 {
    let d = depthAt(p);
    let r = F.glowN.z;
    if (r < 0.5) { return d; }
    // A box blur twice over, as the GPUI Oryx rounds it: about a tent 2r each way.
    var sum = 0.0;
    var weights = 0.0;
    for (var j = -2; j <= 2; j = j + 1) {
        for (var i = -2; i <= 2; i = i + 1) {
            let w = f32(3 - abs(i)) * f32(3 - abs(j));
            sum = sum + w * depthAt(p + vec2f(f32(i), f32(j)) * r);
            weights = weights + w;
        }
    }
    // The blur only ever rounds a crease down.
    return min(d, sum / weights);
}
fn rimGlow(depth: f32, shown: f32) -> vec4f {
    var o = vec4f(0.0);
    let n = i32(F.glowN.x);
    for (var i = 0; i < n; i = i + 1) {
        let col = F.glow[2 * i];
        let k = F.glow[2 * i + 1];
        let spread = max(k.x, 0.0);
        let blur = max(k.y, 1.0);
        var fade = 1.0;
        if (depth > spread) {
            let t = max(1.0 - (depth - spread) / blur, 0.0);
            fade = t * t;
        }
        let over = min(col.a * fade * shown, 1.0);
        if (over > 0.0) {
            o = vec4f(col.rgb * over + o.rgb * (1.0 - over), over + o.a * (1.0 - over));
        }
    }
    return o;
}
fn accentTaps(p: vec2f, e: f32, r: f32) -> vec4f {
    return vec4f(field(p + vec2f(e, 0.0)), field(p - vec2f(e, 0.0)), field(p + vec2f(0.0, e)), field(p - vec2f(0.0, e)));
}

// How bright (around 1) and how many times as deep the rim's light is at p: where the liquid
// flows fast, it burns brighter and reaches further in (the GPUI Oryx's `raster::Relief`), by
// Flicker (Settings → Look).
fn relief(p: vec2f) -> vec2f {
    let amount = F.glowN.y;
    if (amount <= 0.0 || !mapsOn()) { return vec2f(1.0); }
    let q = (p - U.flowK.xy) / max(U.flowK.z, 1.0);
    let v = (liqAt(gridAt(q)).rg * 255.0 - 128.0) / 127.0;
    let stir = 1.5 * length(v);
    let moving = stir / (stir + 1.0);
    return vec2f(1.0 + amount * 2.0 * moving, clamp(1.0 + amount * 2.4 * moving, 0.25, 3.0));
}

// @look

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let xy = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(xy * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let p = pos.xy;
    let da = field(p);
    let ac = cover(da, D.dot.w);
    var o = vec4f(0.0);
    // The look only where the shape or its edge's glow can reach (a quarter of its half past its
    // edge); measured from the nearest point of its spine (its middle line), as Oryx's frame is.
    let half = D.box.z;
    if (da < 0.25 * half) {
        let s = D.box.xy - half;
        let ce = clamp(p, D.dot.xy - s, D.dot.xy + s);
        o = look(p, vec4f(0.0), da, D.accent, D.skin.z, 1.0, D.skin.y, D.skin.x, D.glowCol, ce, half, half, 1.0, ac, max(D.skin.w, 0.001), D.dot.xy, false);
    }
    // The look's colour is premultiplied. Inside the shape it lies over the box's own plate
    // (`back`) with its border just inside its edge and the deck's shade falling into it from
    // its top, as the GPUI Oryx's well; outside it, only the edge's glow and the tab's shadow on
    // the pills beside it show, over nothing: the window is see-through.
    let cov = clamp(ac, 0.0, 1.0);
    let inner = clamp(0.5 - (da + F.shade.w), 0.0, 1.0);
    let ring = select(0.0, clamp(1.0 - inner / max(cov, 1e-4), 0.0, 1.0), cov > 0.0) * F.line.a;
    let into = (p.y - F.shade.x) / max(F.shade.y, 1e-4);
    let below = clamp(p.y + 0.5 - F.shade.x, 0.0, 1.0);
    let dark = F.shade.z * pow(1.0 - clamp(into, 0.0, 1.0), 2.0) * below * step(into, 1.0);
    let plateCol = mix(D.back.rgb, F.line.rgb, ring) * (1.0 - clamp(dark, 0.0, 1.0));
    let plate = cov * (1.0 - clamp(o.a, 0.0, 1.0));
    var c = vec4f(o.rgb + plateCol * plate, clamp(o.a, 0.0, 1.0) + plate);
    // The rim's light, inside the frame only, burning unevenly with the liquid under it.
    if (F.glowN.x > 0.5 && ac > 0.0) {
        let rel = relief(p);
        let lit = rimGlow(glowDepth(p) / rel.y, cov * rel.x);
        c = vec4f(c.rgb * (1.0 - lit.a) + lit.rgb, c.a);
    }
    // The tab's shadow, outside the frame above the well's top, darkest at its edge and falling
    // off as the square of the way out; only inside the panel's own shape.
    if (F.outer.y > 0.0 && F.outer.z > 0.0 && da > 0.0 && da < F.outer.z) {
        let pc = 0.5 * (F.clip.xy + F.clip.zw);
        let ph = 0.5 * (F.clip.zw - F.clip.xy);
        let inside = clamp(0.5 - roundBox(p, pc, ph, F.clipR.x), 0.0, 1.0);
        let above = clamp(F.outer.x - (p.y - 0.5), 0.0, 1.0);
        let a = F.outer.y * pow(1.0 - da / F.outer.z, 2.0) * (1.0 - cov) * above * inside;
        c = vec4f(c.rgb, c.a + a * (1.0 - c.a));
    }
    return c;
}
