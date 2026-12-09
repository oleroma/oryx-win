// Oryx (Rune)'s own part of the goo's shader: the input's frame (the well and the chosen pill's tab)
// as the GPUI Oryx draws it, pixel for pixel. How the goo is lit and coloured (the look) is the
// engine's (engine/shader/goo.look, made into WGSL as the engine's look/goo.wgsl), put in at the
// "// @look" line. What's the frame's own is the GPUI Oryx's `win/goo.hlsl`, and its pictures round
// the goo (`raster::panel`, `raster::top_shade`, `raster::outer_shadow`, `raster::glow`):
//  - the frame's distance is read from its own distance field (fieldTex.r, pixels inside its edge),
//    worked out on the processor from its outline as the GPUI Oryx does, with Shallows' cover in g;
//  - the liquid's maps are the engine's, as the GPUI Oryx's runner hands them;
//  - it draws straight into Rune's pass at two effect slots, over the frame's box: the plate
//    (`fs_plate`: the frame's fill and border with the deck's shade over its top) under the deck's
//    pills, and the goo (`fs_goo`: the goo with its rim light and the tab's shadow on the pills
//    beside it) over everything in the panel, as the GPUI Oryx draws them.

// The frame's own numbers (the GPUI Oryx's `gel_shader::uniforms`, the frame's part).
struct Frame {
    spine: vec4f,     // the rectangle its round ends are drawn round (left, top, right, bottom, px)
    dome: vec4f,      // how soft its edge is (px), how far shapes melt (px), sa (Skin glow), ia (its shell, px)
    skin: vec4f,      // its half width (px), pa, unused, unused
    accent: vec4f,    // the water's colour (rgb) and how solid it is (a)
    glowCol: vec4f,   // ga: the skin glow's colour
    reach: vec4f,     // the liquid's reach each way (radii), its cells across and down
    glint: vec4f,     // the sparkles' cells across and down, a cell's size (radii)
    light: array<vec4f, 12>, // the rim's light, per layer: colour (straight alpha), then full for, fading over (px)
    lightN: vec4f,    // how many layers, how far in it reaches at most (px), and with the flicker (px), flicker on (1)
    line: vec4f,      // the plate's border (straight alpha); its width (px) in the shade's w
    fill: vec4f,      // the plate's fill (straight alpha)
    shade: vec4f,     // the deck's shade into it: from y (px), how deep (px), how strong, the border's width (px)
    outer: vec4f,     // the tab's shadow on the pills beside it: above y (px), how strong, how deep (px), on (1)
    clip: vec4f,      // the panel's box (left, top, right, bottom, px), which that shadow stays in
    clipR: vec4f,     // the panel's corners' radius (px)
};
@group(0) @binding(8) var<uniform> F: Frame;
@group(0) @binding(1) var fieldTex: texture_2d<f32>;   // r: pixels inside the edge, g: Shallows' cover
@group(0) @binding(2) var liqMap: texture_2d<f32>;
@group(0) @binding(3) var inkMap: texture_2d<f32>;
@group(0) @binding(4) var hgtMap: texture_2d<f32>;
@group(0) @binding(5) var glintMap: texture_2d<f32>;
@group(0) @binding(6) var linearClamp: sampler;
@group(0) @binding(7) var depthTex: texture_2d<f32>;   // r: how deep inside, creases rounded (`smooth_depths`)
@group(0) @binding(9) var reliefTex: texture_2d<f32>;  // the light's flicker every 4 px: r bright, g deep
@group(0) @binding(10) var topTex: texture_2d<f32>;    // per column: where the deck's shade falls from, and the shape's first row

fn evalMap(m: texture_2d<f32>, g: vec2f) -> vec4f {
    let s = vec2f(textureDimensions(m));
    return textureSampleLevel(m, linearClamp, g / s, 0.0);
}

fn flowN2() -> vec2f { return F.reach.zw; }
fn reach2() -> vec2f { return F.reach.xy; }
fn gridAt(q: vec2f) -> vec2f {
    let g = (q + reach2()) * (0.5 * flowN2() / reach2()) + 1.0;
    return clamp(g, vec2f(0.5), flowN2() + 1.5);
}
fn cellR() -> f32 { return 2.0 * reach2().x / max(flowN2().x, 1.0); }
fn glintN2() -> vec2f { return F.glint.xy; }
fn glintCell() -> f32 { return F.glint.z; }
fn liqAt(g: vec2f) -> vec4f { return evalMap(liqMap, g); }
fn hgtAt(g: vec2f) -> vec4f { return evalMap(hgtMap, g); }
fn inkAt(g: vec2f) -> vec4f { return evalMap(inkMap, g); }
fn glintAt(c: vec2f) -> vec4f {
    let n = vec2i(textureDimensions(glintMap));
    return textureLoad(glintMap, clamp(vec2i(c), vec2i(0), n - 1), 0);
}

fn mapsOn() -> bool { return U.flowK.w > 0.5; }

// The field between its pixels, as `goo.hlsl`'s fieldAt: x the distance inside, y the cover.
fn fieldLerp(p: vec2f) -> vec2f {
    let sz = vec2f(textureDimensions(fieldTex));
    let c = clamp(p - 0.5, vec2f(0.0), sz - 1.0);
    let f = floor(c);
    let t = c - f;
    let n = vec2i(sz) - 1;
    let i0 = vec2i(f);
    let i1 = min(i0 + 1, n);
    let a = mix(textureLoad(fieldTex, i0, 0).rg, textureLoad(fieldTex, vec2i(i1.x, i0.y), 0).rg, t.x);
    let b = mix(textureLoad(fieldTex, vec2i(i0.x, i1.y), 0).rg, textureLoad(fieldTex, i1, 0).rg, t.x);
    return mix(a, b, t.y);
}
fn fieldAt(p: vec2f) -> f32 { return -fieldLerp(p).x; }
fn shoalAt(p: vec2f) -> f32 { return fieldLerp(p).y; }
fn accentTaps(p: vec2f, e: f32, r: f32) -> vec4f {
    return vec4f(fieldAt(p + vec2f(e, 0.0)), fieldAt(p - vec2f(e, 0.0)), fieldAt(p + vec2f(0.0, e)), fieldAt(p - vec2f(0.0, e)));
}

// How much of a pixel lies inside an edge whose centre is `d` pixels inside it.
fn coverage(d: f32) -> f32 { return clamp(d + 0.5, 0.0, 1.0); }

// `a` over `b`, both premultiplied.
fn onto(a: vec4f, b: vec4f) -> vec4f { return a + b * (1.0 - a.a); }

fn roundBox(p: vec2f, c: vec2f, h: vec2f, r: f32) -> f32 {
    let q = abs(p - c) - (h - r);
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

// The plate (`raster::panel`): the frame's fill with its border just inside its edge, and the
// deck's shade falling into it over its top (`raster::top_shade`). Premultiplied.
fn plate(px: vec2i, d: f32) -> vec4f {
    let all = coverage(d);
    if (all <= 0.0) { return vec4f(0.0); }
    let bw = F.shade.w;
    let band = all - coverage(d - bw);
    let under = F.fill.a * all;
    let over_ = F.line.a * band;
    let a = over_ + under * (1.0 - over_);
    var c = vec4f(F.line.rgb * over_ + F.fill.rgb * under * (1.0 - over_), a);
    let top = textureLoad(topTex, vec2i(px.x, 0), 0);
    let depth = F.shade.y;
    let y = f32(px.y);
    if (F.shade.z > 0.0 && depth > 0.0 && top.g >= 0.0 && y >= top.g) {
        let into = (y + 0.5 - top.r) / depth;
        if (into < 1.0) {
            let below = clamp(y + 1.0 - F.shade.x, 0.0, 1.0);
            let s = F.shade.z * pow(1.0 - max(into, 0.0), 2.0) * all * below;
            c = onto(vec4f(0.0, 0.0, 0.0, s), c);
        }
    }
    return c;
}

// The tab's shadow on the pills beside it (`raster::outer_shadow`, kept inside the panel).
fn outerShadow(p: vec2f, px: vec2i, d: f32) -> vec4f {
    if (F.outer.w < 0.5) { return vec4f(0.0); }
    let depth = F.outer.z;
    let shown = (1.0 - coverage(d)) * clamp(F.outer.x - f32(px.y), 0.0, 1.0);
    let out = max(-d, 0.0);
    if (shown <= 0.0 || out >= depth) { return vec4f(0.0); }
    var a = F.outer.y * pow(1.0 - out / depth, 2.0) * shown;
    let pc = 0.5 * (F.clip.xy + F.clip.zw);
    let ph = 0.5 * (F.clip.zw - F.clip.xy);
    let inside = -roundBox(p, pc, ph, F.clipR.x);
    if (inside < 0.5) { a = a * coverage(inside); }
    return vec4f(0.0, 0.0, 0.0, a);
}

// The rim's light (`raster::glow`): each layer full over its spread, then fading out over its
// blur as the square of the way, by the depth with its creases rounded; brighter and deeper
// where the liquid churns, every 4 px between (`ReliefGrid`). Premultiplied, the last on top.
fn reliefAt(px: vec2i) -> vec2f {
    if (F.lightN.w < 0.5) { return vec2f(1.0); }
    let g = px / 4;
    let t = vec2f(px % vec2i(4)) / 4.0;
    let a = mix(textureLoad(reliefTex, g, 0).rg, textureLoad(reliefTex, g + vec2i(1, 0), 0).rg, t.x);
    let b = mix(textureLoad(reliefTex, g + vec2i(0, 1), 0).rg, textureLoad(reliefTex, g + vec2i(1, 1), 0).rg, t.x);
    return mix(a, b, t.y);
}
fn rimLight(px: vec2i, d: f32) -> vec4f {
    let n = i32(F.lightN.x);
    if (n <= 0) { return vec4f(0.0); }
    var shown = coverage(d);
    var inside = textureLoad(depthTex, px, 0).r;
    if (shown <= 0.0 || inside >= F.lightN.z + 0.5) { return vec4f(0.0); }
    let rel = reliefAt(px);
    shown = shown * rel.x;
    inside = inside / rel.y;
    if (inside >= F.lightN.y + 0.5) { return vec4f(0.0); }
    var o = vec4f(0.0);
    for (var i = 0; i < n; i = i + 1) {
        let col = F.light[2 * i];
        let k = F.light[2 * i + 1];
        let spread = max(k.x, 0.0);
        var fade = 1.0;
        if (inside > spread) {
            let t = max(1.0 - (inside - spread) / max(k.y, 1.0), 0.0);
            fade = t * t;
        }
        let a = min(col.a * fade * shown, 1.0);
        if (a > 0.0) {
            o = vec4f(col.rgb * a + o.rgb * (1.0 - a), a + o.a * (1.0 - a));
        }
    }
    return o;
}

// @look

// Where the frame's box lies in the pass being drawn: its left, top, width and height (device
// px), the pass's size, and whether the target takes sRGB-encoded colour (1) or linear (0).
struct Place { rect: vec4f, viewport: vec2f, encoded: f32, pad: f32 };
var<immediate> place: Place;

// The box's quad, its corners in the pass's pixels.
@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let corner = vec2f(f32(i & 1u), f32(i >> 1u));
    let at = (place.rect.xy + corner * place.rect.zw) / place.viewport * 2.0 - 1.0;
    return vec4f(at.x, -at.y, 0.0, 1.0);
}

// Whether a pixel (from the box's top left) lies outside the box.
fn outside(p: vec2f) -> bool { return any(p < vec2f(0.0)) || any(p >= place.rect.zw); }

// A premultiplied, sRGB-encoded colour as the target takes it: a linear target encodes on
// write, so the colour is decoded first, kept premultiplied.
fn toTarget(c: vec4f) -> vec4f {
    if (place.encoded > 0.5 || c.a <= 0.0) { return c; }
    return vec4f(pow(c.rgb / c.a, vec3f(2.2)) * c.a, c.a);
}

@fragment
fn fs_plate(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let p = pos.xy - place.rect.xy;
    if (outside(p)) { return vec4f(0.0); }
    let px = vec2i(floor(p));
    return toTarget(plate(px, textureLoad(fieldTex, px, 0).r));
}

@fragment
fn fs_goo(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let p = pos.xy - place.rect.xy;
    if (outside(p)) { return vec4f(0.0); }
    let px = vec2i(floor(p));
    // The pixel's own distance, as the GPUI Oryx's pictures read it.
    let d = textureLoad(fieldTex, px, 0).r;
    // The goo, as `goo.hlsl`'s main: one pixel of the look, straight colour clamped.
    var goo = vec4f(0.0);
    let da = fieldAt(p);
    {
        let ce = clamp(p, F.spine.xy, F.spine.zw);
        let ac = cover(da, F.dome.x);
        let o = look(p, vec4f(0.0), da, F.accent, F.skin.y, 1.0, F.dome.w, F.dome.z, F.glowCol, ce, F.skin.x, F.skin.x, 1.0, ac, max(F.dome.y, 0.001), U.flowK.xy, false);
        if (o.a > 0.0) {
            let a = clamp(o.a, 0.0, 1.0);
            goo = vec4f(clamp(o.rgb / o.a, vec3f(0.0), vec3f(1.0)) * a, a);
        }
    }
    return toTarget(onto(rimLight(px, d), onto(goo, outerShadow(p, px, d))));
}
