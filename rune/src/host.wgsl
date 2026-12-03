// Oryx (Rune)'s own part of the goo's shader: the input box's liquid shape, drawn into a see-through
// picture (copied from the modules playground's host.wgsl; only the ending differs). How the goo is lit and coloured (the look) is the engine's, made from the one source
// both apps draw with (engine/shader/goo.look, made into WGSL as engine/rust/src/look/goo.wgsl);
// the page puts it in at the "// @look" line. This file holds only what is the dot's own:
//  - its distance: a rounded rectangle round its middle `dot.xy`, `box.xy` px each way, its
//    corners `dot.z` px round (a circle when they're as round as it is big);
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

fn field(p: vec2f) -> f32 {
    let q = abs(p - D.dot.xy) - (D.box.xy - D.dot.z);
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - D.dot.z;
}
fn accentTaps(p: vec2f, e: f32, r: f32) -> vec4f {
    return vec4f(field(p + vec2f(e, 0.0)), field(p - vec2f(e, 0.0)), field(p + vec2f(0.0, e)), field(p - vec2f(0.0, e)));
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
    // (`back`); outside it, only the edge's glow shows, over nothing: the window is see-through.
    let plate = clamp(ac, 0.0, 1.0) * (1.0 - clamp(o.a, 0.0, 1.0));
    return vec4f(o.rgb + D.back.rgb * plate, clamp(o.a, 0.0, 1.0) + plate);
}
