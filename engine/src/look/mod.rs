//! The goo's look, one source for both apps (engine/shader/goo.look): the shader code that lights
//! and colours the goo, made from that source for each place it runs. Not the shapes: each app
//! works out its own and hands them to `look`.
//!  - [`AGSL`]: for swipely's Android shader (it splices it in at its "// @look" line).
//!  - [`HLSL`]: for oryx-win's Direct3D shader (the same way).
//!  - [`WGSL`]: for WebGPU (the playground in the browser; the host splices it in the same way).
//!    Its uniforms sit in one block, each a `vec4f`, in [`wgsl_uniforms`]' order.
//!  - [`goo::Goo`]: the same functions in Rust, for drawing on the processor and for the tests.
//!
//! goo.agsl, goo.hlsl, goo.wgsl and goo.rs are made by engine/shader/gen: never edit them.

// Made by the generator, laid out as it writes it.
#[rustfmt::skip]
pub mod goo;
pub mod golden;
pub mod rt;

/// The look as AGSL, for Android.
pub const AGSL: &str = include_str!("goo.agsl");
/// The look as HLSL, for Direct3D.
pub const HLSL: &str = include_str!("goo.hlsl");
/// The look as WGSL, for WebGPU.
pub const WGSL: &str = include_str!("goo.wgsl");

/// The uniforms of [`WGSL`]'s block, in its order: each one's name. The app fills four floats a
/// uniform, its values first (a float in x, a float2 in xy, …).
pub fn wgsl_uniforms() -> Vec<&'static str> {
    let start = WGSL.find("struct Goo {").expect("the WGSL's uniform block");
    WGSL[start..]
        .lines()
        .skip(1)
        .take_while(|l| !l.starts_with('}'))
        .filter_map(|l| l.trim().split(':').next())
        .map(|n| n.trim_end_matches('_'))
        .collect()
}

/// Puts the look into an app's shader where it says "// @look" (alone on its line).
pub fn splice(app: &str, look: &str) -> String {
    let mut out = String::with_capacity(app.len() + look.len());
    let mut done = false;
    for line in app.split_inclusive('\n') {
        if !done && line.trim() == "// @look" {
            out.push_str(look);
            if !look.ends_with('\n') {
                out.push('\n');
            }
            done = true;
        } else {
            out.push_str(line);
        }
    }
    assert!(done, "the app's shader has no \"// @look\" line");
    out
}
