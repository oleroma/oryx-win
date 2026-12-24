//! App profiles: each app's defaults for the goo's settings, set in Goo lab and shipped in the
//! engine. An app shows its own settings, in its own names and units; a setting the user never
//! changed takes its default from here, so a new engine (or a live engine push) brings new
//! defaults, while a setting the user changed stays as set until "Reset to defaults".
//!
//! A profile is a JSON file in `profiles/` (`{"settings": {"nu": 0.012, ...}}`, the names of
//! [`SETTINGS`]); a setting it leaves out takes the list's own default, and a name that is no
//! setting (an older engine's) is passed over. [`AppKey`] tables say
//! how each app's own settings read from it.

use super::settings::{feature_cells_of, lab_only, S, SETTINGS};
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
    // Feature size saved in px, by an engine before 0.52.
    let has = |n: &str| {
        given
            .iter()
            .find(|(k, _)| k == n)
            .and_then(|(_, v)| v.num())
    };
    if let (Some(px), None) = (has("feature"), has("feature_cells")) {
        vals[S::FEATURE_CELLS as usize] = feature_cells_of(px as f32, vals[S::DETAIL as usize]);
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

/// The default ripple (Feature size, 14 px), mm.
const RIPPLE_MM: f32 = 14.0 * crate::material::MM_PER_DIP;
/// Oryx's made ink spread ("100 %"): Pouring › Spread's default, mm² a second.
const INK_SPREAD_MADE: f32 = 0.44;

/// How a setting made of several reads: from a profile value by name.
pub type Made = fn(&dyn Fn(&str) -> f32) -> f32;

/// One of an app's own settings and how it reads from a profile: the profile's value of
/// `setting` times `scale`, or `from` when it's made another way (of several, by a curve, or
/// fixed), and then `back` is the way back: the profile's `setting` from the app's value.
pub struct AppKey {
    pub key: &'static str,
    pub setting: &'static str,
    pub scale: f32,
    pub from: Option<Made>,
    pub back: Option<fn(f32) -> f32>,
}

const fn k(key: &'static str, setting: &'static str, scale: f32) -> AppKey {
    AppKey {
        key,
        setting,
        scale,
        from: None,
        back: None,
    }
}

/// An app's setting that no setting here makes any more: always `from`'s value (what the app
/// has today), so the app's liquid stays as it is.
const fn fixed(key: &'static str, from: Made) -> AppKey {
    AppKey {
        key,
        setting: "",
        scale: 1.0,
        from: Some(from),
        back: None,
    }
}

/// An app's setting read from `setting` by the curve `from`, and `back` again.
const fn curved(
    key: &'static str,
    setting: &'static str,
    from: Made,
    back: fn(f32) -> f32,
) -> AppKey {
    AppKey {
        key,
        setting,
        scale: 1.0,
        from: Some(from),
        back: Some(back),
    }
}

/// The apps' Viscosity step (`LiquidPhysics::viscosity`) and Viscosity (mm² a second). The
/// apps' liquid calms at a rate its step gives (and its Density); the liquid here calms at its
/// look rule's rate (Oryx's: step -35, Density 1.37) plus what the glass under it takes, 3 ×
/// viscosity / depth². So a step is the viscosity that calms a liquid at rest as fast as the
/// app's does, in a layer of the default depth, and Oryx's own step is the default viscosity.
pub(super) mod thick {
    use crate::host::settings::{S, SETTINGS};
    use crate::material::LiquidPhysics;

    /// How fast an app's liquid at rest calms at Viscosity step `step`, a second.
    fn calms(step: i32, density: i32) -> f32 {
        let p = LiquidPhysics {
            viscosity: step,
            density,
            ..LiquidPhysics::default()
        };
        1000.0 / p.settle_ms()
    }

    /// The drag of the default layer for each mm² a second: 3 / depth².
    fn drag() -> f32 {
        let d = SETTINGS[S::DEPTH as usize].default;
        3.0 / (d * d)
    }

    /// The viscosity an app's `step` is, mm² a second, at the app's `density` (%).
    pub fn nu(step: f32, density: i32) -> f32 {
        let d = &SETTINGS[S::NU as usize];
        let more = calms(step.round() as i32, density) - calms(-35, 137);
        (d.default + more / drag()).clamp(d.min, d.max)
    }

    /// The app's step for a viscosity of `nu` mm² a second: the whole step that calms nearest
    /// as fast.
    pub fn step(nu: f32, density: i32) -> f32 {
        let rate = calms(-35, 137) + (nu - SETTINGS[S::NU as usize].default) * drag();
        let off = |s: &i32| (calms(*s, density) - rate).abs();
        (LiquidPhysics::MIN_VISCOSITY..=LiquidPhysics::MAX_VISCOSITY)
            .min_by(|a, b| off(a).total_cmp(&off(b)))
            .unwrap_or(LiquidPhysics::VISCOSITY) as f32
    }
}

/// The apps' Compressibility (0 sealed to 1 the softest) and Wave speed. The apps' liquid heaps
/// under waves of √(10 × (1.5 − Compressibility)) ripples a second; the default Wave speed is
/// where the liquid here heaps as Compressibility 1 does, and √3 times it is Compressibility 0's
/// waves. (Compressibility 0 is also sealed in the apps, which no Wave speed short of the
/// slider's end is.)
pub(super) mod heaps {
    use crate::host::settings::{S, SETTINGS};

    /// Compressibility (0 to 1) for a Wave speed.
    pub fn compress(wave: f32) -> f32 {
        let w = wave / SETTINGS[S::WAVE as usize].default;
        (1.5 - 0.5 * w * w).clamp(0.0, 1.0)
    }

    /// Wave speed for a Compressibility (0 to 1).
    pub fn wave(compress: f32) -> f32 {
        let d = &SETTINGS[S::WAVE as usize];
        (d.default * (2.0 * (1.5 - compress.clamp(0.0, 1.0))).sqrt()).clamp(d.min, d.max)
    }
}

/// Oryx's settings (its config.json keys, Settings → Animation), each a whole number in its
/// units. Those not here are Oryx's own: the gel body, frame rates, saver mode, and its grid
/// (Liquid detail is the governor's most, Ripple in px), until Oryx takes the engine's grid.
/// Its Viscosity step and Compressibility read from Viscosity and Wave speed; its Density,
/// Temperature, Slip, Eddies and Steps a second are no setting here any more and stay as Oryx
/// has them.
pub const ORYX: &[AppKey] = &[
    fixed("gooDensity", |_| 137.0),
    curved(
        "gooViscosity",
        "nu",
        |v| thick::step(v("nu"), 137),
        |step| thick::nu(step, 137),
    ),
    k("gooFlowIndex", "flow", 100.0),
    curved(
        "gooCompress",
        "wave",
        |v| 100.0 * heaps::compress(v("wave")),
        |pct| heaps::wave(pct / 100.0),
    ),
    fixed("gooTemperature", |_| 100.0),
    fixed("gooSlip", |_| 100.0),
    fixed("gooLiquidEddies", |_| 200.0),
    k("gooShake", "shake", 100.0),
    k("gooCarry", "carry", 100.0),
    k("gooMoveSwirls", "move_swirls", 100.0),
    k("gooTyping", "typing", 100.0),
    k("gooShallow", "shallow", 100.0),
    k("gooShallowSoftness", "shallow_soft", 100.0),
    k("gooSparkles", "sparkles", 100.0),
    k("gooSparkleNumber", "sparkle_count", 1.0),
    k("gooSparkleSize", "sparkle_size", 100.0),
    k("gooTwinkle", "twinkle", 100.0),
    k("gooInkPour", "ink_pour", 100.0),
    // Oryx's ink diffusion was a share of the made speed (100 %): Spread 0.44 mm² a second,
    // reach growing as its root.
    curved(
        "gooInkSpread",
        "ink_spread",
        |v| 100.0 * (v("ink_spread").max(0.0) / INK_SPREAD_MADE).sqrt(),
        |pct| INK_SPREAD_MADE * (pct / 100.0).powi(2),
    ),
    fixed("gooRate", |_| 120.0),
];

/// Swipely's global settings (its SharedPreferences keys, Settings → Goo and Lamp), each a whole
/// number in its units; "lamp" is on (1) or off (0). Those not here are swipely's own: the gel
/// body, the dot's size and colour, the sparkles' count (a share of 260 a dot), the surface
/// pattern's name, the sparkles' own glow and metalness (they follow the skin's unless set), and each
/// item's own look. Its Viscosity step and Compressibility read from Viscosity and Wave speed; its
/// Density, Temperature, Eddies and Slosh are no setting here any more and stay as swipely has
/// them.
pub const SWIPELY: &[AppKey] = &[
    fixed("goo_density_pct", |_| 100.0),
    curved(
        "goo_viscosity_step",
        "nu",
        |v| thick::step(v("nu"), 100),
        |step| thick::nu(step, 100),
    ),
    k("goo_flow_index", "flow", 100.0),
    fixed("goo_temperature_c", |_| 20.0),
    fixed("goo_eddies_pct", |_| 100.0),
    fixed("goo_slosh_pct", |_| 0.0),
    curved(
        "goo_compress_pct",
        "wave",
        |v| 100.0 * heaps::compress(v("wave")),
        |pct| heaps::wave(pct / 100.0),
    ),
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
    k("goo_liquid_glow_pct", "glow_liquid", 100.0),
    k("goo_sparkle_pct", "sparkles", 100.0),
    k("goo_sparkle_size_pct", "sparkle_size", 100.0),
    k("goo_sparkle_twinkle_pct", "twinkle", 100.0),
    k("goo_ink_pour_pct", "ink_pour", 100.0),
    k("goo_slosh_direction_pct", "finger_grip", 100.0),
    // Swipely's ink diffusion is the engine's: 30 % a ripple at Spread (0.3 × the default
    // ripple)² mm² a second.
    curved(
        "goo_ink_diffusion_pct",
        "ink_spread",
        |v| 100.0 * v("ink_spread").max(0.0).sqrt() / RIPPLE_MM,
        |pct| (pct / 100.0 * RIPPLE_MM).powi(2),
    ),
    fixed("lamp", |v| if v("lamp") > 0.0 { 1.0 } else { 0.0 }),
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
/// [`app_value`]: what Goo lab shows for an app's current setup. `None` for keys no one setting
/// makes.
pub fn from_app(app: &str, key: &str, v: f32) -> Option<(usize, f32)> {
    let a = keys(app).iter().find(|a| a.key == key)?;
    let i = SETTINGS.iter().position(|s| s.name == a.setting)?;
    match (a.from, a.back) {
        (None, _) => Some((i, v / a.scale)),
        (Some(_), Some(back)) => Some((i, back(v))),
        (Some(_), None) => None,
    }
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
