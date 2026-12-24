// The liquid's maps as the look reads them, for an app that takes them from the engine
// (`engine::link`): the app only binds them, as its second group, so a map more or a grid laid
// out anew needs nothing of it.
struct Maps {
    reach: vec4f,     // the liquid's reach each way (radii), its cells across and down
    glint: vec4f,     // the sparkles' cells across and down, a cell's size (radii)
};
@group(1) @binding(0) var<uniform> MAPS: Maps;
@group(1) @binding(1) var mapSampler: sampler;
@group(1) @binding(2) var liqMap: texture_2d<f32>;
@group(1) @binding(3) var inkMap: texture_2d<f32>;
@group(1) @binding(4) var hgtMap: texture_2d<f32>;
@group(1) @binding(5) var glintMap: texture_2d<f32>;

fn evalMap(m: texture_2d<f32>, g: vec2f) -> vec4f {
    let s = vec2f(textureDimensions(m));
    return textureSampleLevel(m, mapSampler, g / s, 0.0);
}

fn flowN2() -> vec2f { return MAPS.reach.zw; }
fn reach2() -> vec2f { return MAPS.reach.xy; }
fn gridAt(q: vec2f) -> vec2f {
    let g = (q + reach2()) * (0.5 * flowN2() / reach2()) + 1.0;
    return clamp(g, vec2f(0.5), flowN2() + 1.5);
}
fn cellR() -> f32 { return 2.0 * reach2().x / max(flowN2().x, 1.0); }
fn glintN2() -> vec2f { return MAPS.glint.xy; }
fn glintCell() -> f32 { return MAPS.glint.z; }
fn liqAt(g: vec2f) -> vec4f { return evalMap(liqMap, g); }
fn hgtAt(g: vec2f) -> vec4f { return evalMap(hgtMap, g); }
fn inkAt(g: vec2f) -> vec4f { return evalMap(inkMap, g); }
fn glintAt(c: vec2f) -> vec4f {
    let n = vec2i(textureDimensions(glintMap));
    return textureLoad(glintMap, clamp(vec2i(c), vec2i(0), n - 1), 0);
}
