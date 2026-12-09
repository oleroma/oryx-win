// The fluid on the graphics card: the grid's own uniforms, the two grids a pass reads and their
// sampler, and the full-grid triangle. The app's WGSL adds binding 0 (its own uniforms) and
// `fn gas_source(p: vec2<f32>) -> vec4<f32>`. Made with engine/rust/src/gpu/mod.rs.
struct FluidSim {
    // cells across and down, the step in seconds, a cell's size in design units
    grid: vec4<f32>,
    // the grid's rectangle in design units (a ring: its centre)
    rect: vec4<f32>,
    // swirl, fade, drag
    k: vec4<f32>,
    // a ring: 1, inner and outer radius, log of their ratio
    ring: vec4<f32>,
};
@group(0) @binding(1) var<uniform> u_sim: FluidSim;
@group(0) @binding(2) var t_a: texture_2d<f32>;
@group(0) @binding(3) var s_lin: sampler;
@group(0) @binding(4) var t_b: texture_2d<f32>;

@vertex
fn sim_vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
