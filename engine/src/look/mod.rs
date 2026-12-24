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
pub mod dome;
pub mod golden;
pub mod rt;

/// The look as AGSL, for Android.
pub const AGSL: &str = include_str!("goo.agsl");
/// The look as HLSL, for Direct3D.
pub const HLSL: &str = include_str!("goo.hlsl");
/// The look as WGSL, for WebGPU.
pub const WGSL: &str = include_str!("goo.wgsl");
/// The liquid's maps and how the look reads them, as WGSL: the shader's second group, for an app
/// that takes the maps through [`crate::link`]. It goes in just before [`WGSL`].
pub const MAPS_WGSL: &str = include_str!("maps.wgsl");
/// What each of [`MAPS_WGSL`]'s maps holds where nothing was drawn yet (RGBA): no flow, no dye, a
/// flat surface, no glint.
pub const MAPS_EMPTY: [[u8; 4]; 4] = [
    [0x80, 0x80, 0x00, 0xFF],
    [0; 4],
    [0x80, 0x80, 0x00, 0xFF],
    [0; 4],
];

/// [`MAPS_WGSL`]'s `MAPS` block then: one cell each way, over the liquid's least reach.
pub const MAPS_EMPTY_UNIFORM: [f32; 8] = [2.6, 2.6, 1.0, 1.0, 1.0, 1.0, 5.2, 0.0];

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

/// Puts the look into an app's shader where it says "// @look" (alone on its line). What the look
/// lets an app leave out (an optional uniform, or a function standing in with nothing: "@host
/// optional" in goo.look) is left out of it where the app gives its own (Swipely's icons' dip:
/// its own `shoal` and `shoalAt`).
pub fn splice(app: &str, look: &str) -> String {
    let mut out = String::with_capacity(app.len() + look.len());
    let mut done = false;
    for line in app.split_inclusive('\n') {
        if !done && line.trim() == "// @look" {
            for l in look.split_inclusive('\n') {
                if !stub_of(l).is_some_and(|name| declares(app, name)) {
                    out.push_str(l);
                }
            }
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

/// The name a line of the look declares when it is one an app may give instead: "uniform <type>
/// <name>;" or a function on one line that only returns ("<type> <name>(…) { return …; }").
fn stub_of(line: &str) -> Option<&str> {
    let l = line.trim_end();
    if l.starts_with(char::is_whitespace) {
        return None;
    }
    if let Some(rest) = l.strip_prefix("uniform ") {
        return rest.strip_suffix(';')?.split_whitespace().nth(1);
    }
    let (head, body) = l.split_once(") { return ")?;
    body.ends_with("; }").then_some(())?;
    let name = head.split('(').next()?.split_whitespace().nth(1)?;
    Some(name)
}

/// Whether the app's shader declares `name` itself (as a uniform, or a function).
fn declares(app: &str, name: &str) -> bool {
    app.lines().any(|l| {
        let l = l.trim();
        if l.starts_with("//") {
            return false;
        }
        let mut w = l
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .filter(|w| !w.is_empty());
        match (w.next(), w.next(), w.next()) {
            (Some("uniform"), Some(_), Some(n)) => n == name,
            (Some(_), Some(n), _) => n == name && l.contains(&format!("{name}(")),
            _ => false,
        }
    })
}
