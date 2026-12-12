// The liquid's own part of the fluid's shader (engine/rust/src/gpu/liquid.rs). The liquid fills
// its shape to the brim: every open cell holds one unit of it, so the gas grid reads the
// liquid's depth (1 at rest, more where squeezing piles it). What the app fed each cell (`sim_feed`):
// x how solid (a wall), y and z what pushes the flow this step (design units a second).
struct LiquidIn {
    k: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u_liquid: LiquidIn;

fn gas_source(p: vec2<f32>) -> vec4<f32> {
    let f = sim_feed(p);
    let dt = max(u_sim.grid.z, 1e-6);
    // Topped up to one unit a step (the gas fades at once: Step::fade), so it is the depth.
    return vec4<f32>(1.0 / dt, f.yz / dt, f.x);
}
