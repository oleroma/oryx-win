// The fluid on the graphics card: the grid's own uniforms, the two grids a pass reads, and the
// full-grid triangle. The app's WGSL adds binding 0 (its own uniforms) and
// `fn gas_source(p: vec2<f32>) -> vec4<f32>`. Made with engine/rust/src/gpu/mod.rs.
struct FluidSim {
    // cells across and down, the step in seconds, a cell's size in design units
    grid: vec4<f32>,
    // the grid's rectangle in design units (a ring: its centre)
    rect: vec4<f32>,
    // swirl, fade, drag, the share of the energy smoothing and drag took that swirl puts back
    k: vec4<f32>,
    // a ring: 1, inner and outer radius, log of their ratio
    ring: vec4<f32>,
    // how soft the flow is to squeeze (1 / (c dt)², c the speed of its pressure waves in cells a
    // step; 0 it can't be crushed), how fast the body grows (its radius's log a second), grip,
    // lift
    k2: vec4<f32>,
    // spread, the pressure solve's over-relaxation, how fast the body moves (design units a
    // second)
    k3: vec4<f32>,
    // how fast the body spins round its centre (radians a second; y runs down, so above 0 is
    // clockwise on the screen), the over-relaxation on the pressure solve's coarsest grid, that
    // grid's cells across (0: the grid has no coarser one), viscosity (design units² a second)
    k4: vec4<f32>,
    // the body's centre (design units), this step's length over the last's, how wide the eddies
    // kept spinning are (cells)
    k5: vec4<f32>,
};
@group(0) @binding(1) var<uniform> u_sim: FluidSim;
@group(0) @binding(2) var t_a: texture_2d<f32>;
@group(0) @binding(4) var t_b: texture_2d<f32>;

@vertex
fn sim_vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
