// The liquid's own part of the fluid's shader (engine/rust/src/gpu/liquid.rs). The liquid fills
// its shape to the brim: every open cell holds one unit of it, so the gas grid reads the
// liquid's depth (1 at rest, more where squeezing piles it). What the app fed each cell (`sim_feed`):
// x how solid (a wall), y and z what pushes the flow this step (design units a second).

struct LiquidIn {
    // x: how fast the gas is topped up to one unit (a share a second; Step::fade alike)
    k: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u_liquid: LiquidIn;

// (No pull of its own: every liquid poured in moves as the base liquid does. Until 2026-12-14
// liquids could be heavier or thicker than the base, and pulled by surface tension: Olex, "it
// should be just very nice effect of dyed liquid mixing". A lighter liquid's weight shook the
// flow a cell at a time, and the pull churned it into noise.)
fn gas_source(p: vec2<f32>) -> vec4<f32> {
    let f = sim_feed(p);
    let dt = max(u_sim.grid.z, 1e-6);
    // Topped up to one unit at `u_liquid.k.x` a second, as it fades (Step::fade): at once, so
    // the gas, packed by the squeeze, is the depth.
    let level = u_liquid.k.x;
    return vec4<f32>((1.0 - exp(-level * dt)) / dt, f.yz / dt, f.x);
}
