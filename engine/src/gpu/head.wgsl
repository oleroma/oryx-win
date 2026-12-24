// The fluid on the graphics card: the grid's own uniforms and the grids a pass reads (the
// grid a pass writes, and each pass's entry point, follow the solver). The app's WGSL adds
// binding 0 (its own uniforms) and
// `fn gas_source(p: vec2<f32>) -> vec4<f32>`, and may add `fn gas_colour(p: vec2<f32>) -> vec4<f32>`
// (the colour of the gas poured at `p`, linear, and how much of it is coloured) and
// `fn gas_thickness(c: vec2<i32>) -> f32` (how many times thicker than its viscosity cell `c` is,
// from what it is made of, `sim_mixture`). Made with
// engine/rust/src/gpu/mod.rs.
struct FluidSim {
    // cells across and down, the step in seconds, a cell's size in design units
    grid: vec4<f32>,
    // the grid's rectangle in design units (a ring: its centre)
    rect: vec4<f32>,
    // swirl, fade, drag, the share of the energy smoothing and drag took that swirl puts back
    k: vec4<f32>,
    // a ring: 1, inner and outer radius, log of their ratio
    ring: vec4<f32>,
    // how soft the flow is to squeeze ((h / c dt)², c the speed of its pressure waves; 0
    // sealed), how fast the body grows (its radius's log a second), grip,
    // lift
    k2: vec4<f32>,
    // spread, the pressure solve's over-relaxation, how fast the body moves (design units a
    // second)
    k3: vec4<f32>,
    // how fast the body spins round its centre (radians a second; y runs down, so above 0 is
    // clockwise on the screen), the over-relaxation on the pressure solve's coarsest grid, that
    // grid's cells across (0: the grid has no coarser one), viscosity (design units² a second)
    k4: vec4<f32>,
    // the body's centre (design units), this step's length over the last's (for the pressure the
    // sweeps start from), how wide the eddies kept spinning are (cells)
    k5: vec4<f32>,
    // the way the gas rises on the screen (its length the share of the lift that way), and
    // whether it does (1; 0: along the grid's y), how fast the gas's colours mix besides its
    // spread (design units² a second)
    k6: vec4<f32>,
    // how fast the gas settles toward the body (design units a second at its edge, as 1 / r²
    // further out), the body's radius (design units; 0: no body), the flow index (1 plain; the
    // viscosity times (shear rate / 1 s⁻¹)^(n − 1)), whether drag is solved with the viscosity
    // at the end of the step (1; 0: the forces take it)
    k7: vec4<f32>,
    // how hard the flow is sheared through its depth: 3 / the layer's depth (a design unit⁻¹;
    // times the speed, the shear rate at the floor; 0: no floor under it), and the time of a
    // fluid that thickens or thins when sheared (seconds: it does so from a shear rate of 1 /
    // this), the eddy viscosity's length (design units: ν grows by this × the speed; 0: none),
    // the share of what it takes that comes back as small swirls
    k8: vec4<f32>,
    // how wide the backscatter's swirls are (cells), its noise's dice, how far the step is from
    // that noise to the next (0..1), and the step's length in the noise's time (dt / SCATTER_TIME)
    k9: vec4<f32>,
    // how far the floor the app feeds (`sim_feed`'s w, 0 to 1) rises, as a share of the rest
    // depth (0: none fed), whether what the small eddies took is kept in a grid of its own (1),
    // whether the walls give back the mass they hold the way the app fed (1), and whether the
    // lift is a tilt of one liquid's level (1; 0: it pulls each cell by the gas it holds)
    k10: vec4<f32>,
    // a stage of the gas's blur (`sim_spread_stage`): how much of the stage before it and of the
    // one before that it keeps, and the share of the step it blurs by; and whether nothing reads how
    // fast the gas swirls (1: `sim_out` leaves it at 0)
    k11: vec4<f32>,
};
@group(0) @binding(1) var<uniform> u_sim: FluidSim;
@group(0) @binding(2) var t_a: texture_2d<f32>;
@group(0) @binding(3) var t_c: texture_2d<f32>;
@group(0) @binding(4) var t_b: texture_2d<f32>;

// What the app feeds the fluid, four floats a cell (`engine::gpu::Fluid::feed`; nothing fed: 0).
@group(0) @binding(9) var t_feed: texture_2d<f32>;
// What the app fed for the cell at `p` (design units) of a box grid.
fn sim_feed(p: vec2<f32>) -> vec4<f32> {
    let n = vec2<i32>(textureDimensions(t_feed));
    let c = vec2<i32>(floor((p - u_sim.rect.xy) / u_sim.grid.w));
    if (n.x < 2 || any(c < vec2<i32>(0)) || any(c >= n)) {
        return vec4<f32>(0.0);
    }
    return textureLoad(t_feed, c, 0);
}

// The picture the app handed over (`engine::gpu::Fluid::picture`; none: 0), for the source.
@group(0) @binding(10) var t_picture: texture_2d<f32>;
@group(0) @binding(11) var s_picture: sampler;
// The picture at `uv` (0 to 1 across and down; past its edges, the edge's): linear colour,
// straight alpha.
fn sim_picture(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t_picture, s_picture, uv, 0.0);
}

// What the fluid is made of, a texel a cell of its box grid (`engine::gpu::Fluid::mixture`; none:
// 0), for the source and the thickness.
@group(0) @binding(12) var t_mixture: texture_2d<f32>;
// What cell `c` is made of (0 past the grid's edge, or with none handed over).
fn sim_mixture(c: vec2<i32>) -> vec4<f32> {
    let n = vec2<i32>(textureDimensions(t_mixture));
    if (n.x < 2 || any(c < vec2<i32>(0)) || any(c >= n)) {
        return vec4<f32>(0.0);
    }
    return textureLoad(t_mixture, c, 0);
}
