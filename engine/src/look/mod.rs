//! The goo's look, one source for both apps (engine/shader/goo.look): the shader code that lights
//! and colours the goo, made from that source for each place it runs. Not the shapes: each app
//! works out its own and hands them to `look`.
//!  - [`AGSL`]: for swipely's Android shader (it splices it in at its "// @look" line).
//!  - [`HLSL`]: for oryx-win's Direct3D shader (the same way).
//!  - [`goo::Goo`]: the same functions in Rust, for drawing on the processor and for the tests.
//!
//! goo.agsl, goo.hlsl and goo.rs are made by engine/shader/gen: never edit them.

// Made by the generator, laid out as it writes it.
#[rustfmt::skip]
pub mod goo;
pub mod golden;
pub mod rt;

/// The look as AGSL, for Android.
pub const AGSL: &str = include_str!("goo.agsl");
/// The look as HLSL, for Direct3D.
pub const HLSL: &str = include_str!("goo.hlsl");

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
