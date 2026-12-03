//! App profiles: each app's defaults for the goo's settings, set in Goo lab and shipped in the
//! engine. An app shows its own settings, in its own names and units; a setting the user never
//! changed takes its default from here, so a new engine (or a live engine push) brings new
//! defaults, while a setting the user changed stays as set until "Reset to defaults".
//!
//! A profile is a JSON file in `profiles/` (`{"settings": {"density": 1.37, ...}}`, the names of
//! [`SETTINGS`]); a setting it leaves out takes the list's own default. [`AppKey`] tables say
//! how each app's own settings read from it.

use super::settings::{lab_only, SETTINGS};
use crate::bank::json::Json;

/// The apps with a profile, by the name their repository has.
pub const APPS: [&str; 2] = ["oryx-win", "swipely"];

/// The profiles as shipped.
fn shipped(app: &str) -> Option<&'static str> {
    match app {
        "oryx-win" => Some(include_str!("profiles/oryx-win.json")),
        "swipely" => Some(include_str!("profiles/swipely.json")),
        _ => None,
    }
}

/// A profile's text read: every setting's value in [`SETTINGS`]' order, the list's default
/// where it names none (held in range). `Err` says what's wrong.
pub fn read(text: &str) -> Result<Vec<f32>, String> {
    let json = Json::parse(text).ok_or("isn't valid JSON")?;
    let Json::Obj(top) = json else {
        return Err("should be one { } object".into());
    };
    let mut vals: Vec<f32> = SETTINGS.iter().map(|s| s.default).collect();
    let Some((_, Json::Obj(given))) = top.iter().find(|(k, _)| k == "settings") else {
        return Err("has no \"settings\" object".into());
    };
    for (name, v) in given {
        if lab_only(name) {
            continue;
        }
        if let (Some(k), Some(x)) = (SETTINGS.iter().position(|s| s.name == name), v.num()) {
            let s = &SETTINGS[k];
            let x = x as f32;
            if x.is_finite() {
                vals[k] = x.clamp(s.min, s.max);
            }
        }
    }
    Ok(vals)
}

/// An app's profile as shipped in this engine; `None` for an app with none.
pub fn values(app: &str) -> Option<Vec<f32>> {
    shipped(app).and_then(|t| read(t).ok())
}

/// A profile's text for `vals` (in [`SETTINGS`]' order): every setting but Goo lab's own, a line
/// each, as Goo lab saves it.
pub fn write(app: &str, vals: &[f32]) -> String {
    let s = format!("{{\n  \"app\": \"{app}\",\n  \"settings\": {{\n");
    let lines: Vec<String> = SETTINGS
        .iter()
        .zip(vals)
        .filter(|(d, _)| !lab_only(d.name))
        .map(|(d, v)| format!("    \"{}\": {}", d.name, fmt(*v)))
        .collect();
    s + &lines.join(",\n") + "\n  }\n}\n"
}

/// A number as short as it reads back the same.
fn fmt(v: f32) -> String {
    for p in 0..9 {
        let t = format!("{v:.p$}");
        if t.parse::<f32>().ok() == Some(v) {
            return t;
        }
    }
    format!("{v}")
}

/// How a setting made of several reads: from a profile value by name.
pub type Made = fn(&dyn Fn(&str) -> f32) -> f32;

/// One of an app's own settings and how it reads from a profile: the profile's value of
/// `setting` times `scale`, or `from` when it's made of several.
pub struct AppKey {
    pub key: &'static str,
    pub setting: &'static str,
    pub scale: f32,
    pub from: Option<Made>,
}

const fn k(key: &'static str, setting: &'static str, scale: f32) -> AppKey {
    AppKey {
        key,
        setting,
        scale,
        from: None,
    }
}

/// Oryx's settings (its config.json keys, Settings → Animation), each a whole number in its
/// units. Those not here are Oryx's own: the gel body, frame rates, saver mode, and its grid
/// (Liquid detail is the governor's most, Ripple in px), until Oryx takes the engine's grid.
pub const ORYX: &[AppKey] = &[
    k("gooDensity", "density", 100.0),
    k("gooViscosity", "viscosity", 1.0),
    k("gooFlowIndex", "flow", 100.0),
    k("gooCompress", "compress", 100.0),
    k("gooTemperature", "temperature", 1.0),
    k("gooSlip", "slip", 100.0),
    k("gooLiquidEddies", "eddies", 100.0),
    k("gooShake", "shake", 100.0),
    k("gooCarry", "carry", 100.0),
    k("gooMoveSwirls", "move_swirls", 100.0),
    k("gooTyping", "typing", 100.0),
    k("gooShallow", "shallow", 100.0),
    k("gooShallowDrag", "shallow_drag", 100.0),
    k("gooShallowSoftness", "shallow_soft", 100.0),
    k("gooShallowRise", "shallow_rise", 1000.0),
    k("gooSparkles", "sparkles", 100.0),
    k("gooSparkleNumber", "sparkle_count", 1.0),
    k("gooSparkleSize", "sparkle_size", 100.0),
    k("gooTwinkle", "twinkle", 100.0),
    k("gooInkPour", "ink_pour", 100.0),
    k("gooInkSpread", "ink_spread", 100.0),
    k("gooInkSaturation", "ink_saturation", 100.0),
    k("gooRate", "rate", 1.0),
];

/// Swipely's global settings (its SharedPreferences keys, Settings → Goo and Lamp), each a whole
/// number in its units; "lamp" is on (1) or off (0). Those not here are swipely's own: the gel
/// body, the dot's size and colour, the sparkles' count (a share of 260 a dot), the surface
/// pattern's name, the sparkles' own glow and metalness (they follow the skin's unless set), and each
/// item's own look.
pub const SWIPELY: &[AppKey] = &[
    k("goo_density_pct", "density", 100.0),
    k("goo_viscosity_step", "viscosity", 1.0),
    k("goo_flow_index", "flow", 100.0),
    k("goo_temperature_c", "temperature", 1.0),
    k("goo_eddies_pct", "eddies", 100.0),
    k("goo_slosh_pct", "slip", 100.0),
    k("goo_compress_pct", "compress", 100.0),
    k("goo_gel_pct", "fullness", 100.0),
    k("goo_cloudiness_pct", "cloud", 100.0),
    k("goo_clear_where_thin_pct", "clear_thin", 100.0),
    k("goo_flow_clear_pct", "flow_clear", 100.0),
    k("goo_reflect_pct", "reflect", 100.0),
    k("goo_surface_pct", "surface_strength", 100.0),
    k("goo_surface_size_pct", "surface_size", 100.0),
    k("goo_skin_tight_pct", "skin_tight", 100.0),
    k("goo_skin_glow_pct", "glow", 100.0),
    k("skin_glow_thickness_pm", "glow_thickness", 1000.0),
    k("skin_clarity_pct", "glow_clarity", 100.0),
    k("selector_inner_bloom_pct", "bloom", 100.0),
    k("goo_liquid_glow_pct", "liquid_glow", 100.0),
    k("goo_sparkle_pct", "sparkles", 100.0),
    k("goo_sparkle_size_pct", "sparkle_size", 100.0),
    k("goo_sparkle_twinkle_pct", "twinkle", 100.0),
    k("goo_ink_pour_pct", "ink_pour", 100.0),
    // Swipely's ink diffusion is the engine's: 30 % at Spread 1.
    k("goo_ink_diffusion_pct", "ink_spread", 30.0),
    k("goo_ink_saturation_pct", "ink_saturation", 100.0),
    AppKey {
        key: "lamp",
        setting: "",
        scale: 1.0,
        from: Some(|v| if v("lamp") > 0.0 { 1.0 } else { 0.0 }),
    },
    k("lamp_brightness_pct", "lamp", 1.0),
    k("lamp_direction_deg", "lamp_direction", 1.0),
    k("lamp_height_deg", "lamp_height", 1.0),
    k("lamp_ambient_pct", "ambient", 1.0),
];

/// The table of `app`'s own settings.
pub fn keys(app: &str) -> &'static [AppKey] {
    match app {
        "oryx-win" => ORYX,
        "swipely" => SWIPELY,
        _ => &[],
    }
}

/// What `key`, one of `app`'s own settings, is in the profile `vals`, in the app's units
/// (rounded: the apps keep whole numbers).
pub fn app_value(app: &str, key: &str, vals: &[f32]) -> Option<f32> {
    let a = keys(app).iter().find(|a| a.key == key)?;
    let get = |name: &str| {
        SETTINGS
            .iter()
            .position(|s| s.name == name)
            .map_or(0.0, |i| vals[i])
    };
    let v = match a.from {
        Some(f) => f(&get),
        None => get(a.setting) * a.scale,
    };
    Some(v.round())
}

/// A profile value from one of the app's own settings (`v` in its units), the inverse of
/// [`app_value`]: what Goo lab shows for an app's current setup. `None` for keys made of several.
pub fn from_app(app: &str, key: &str, v: f32) -> Option<(usize, f32)> {
    let a = keys(app)
        .iter()
        .find(|a| a.key == key && a.from.is_none())?;
    let i = SETTINGS.iter().position(|s| s.name == a.setting)?;
    Some((i, v / a.scale))
}

/// Each of `app`'s own settings in the profile `vals`, as one JSON object (`{"key": value}`,
/// whole numbers): what an app reads its defaults from.
pub fn app_json(app: &str, vals: &[f32]) -> String {
    let rows: Vec<String> = keys(app)
        .iter()
        .filter_map(|a| Some(format!("\"{}\":{}", a.key, app_value(app, a.key, vals)?)))
        .collect();
    format!("{{{}}}", rows.join(","))
}
