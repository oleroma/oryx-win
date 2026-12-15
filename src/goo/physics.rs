//! The liquid's settings: how it behaves and looks, and the knobs Settings → Animation shows.

use super::*;
use engine::host::settings::S;

/// How the liquid behaves and looks, as Settings → Animation sets it; the defaults are Olex's
/// swipely settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Physics {
    /// The liquid itself, as swipely's (`LiquidPhysics`): its density, times water's (the gel
    /// body's too); its viscosity as a log step (`10^(step/25)` cP: 0 water, 100 honey, below 0
    /// thinner than water); its flow index n (1 plain, more thickens when stirred hard); its
    /// temperature, °C; and how much of the eddies its density and viscosity give it it has.
    /// How long it calms, how it wanders and how it swirls all follow from these.
    pub density: f32,
    pub viscosity: f32,
    pub flow: f32,
    pub temperature: f32,
    pub eddies: f32,
    /// How much a switch slips the liquid against its frame: what kicks energy in.
    pub slip: f32,
    /// How soft the liquid is to squeeze, 0 to 1 (swipely's compressibility), and how much of
    /// the water's thickness is its own depth, 0 to 1 (see-through where thin).
    pub compress: f32,
    pub see_through: f32,
    /// How hard a switch shakes the whole goo, and moving the frame sloshes it, 1 as made.
    pub shake: f32,
    pub carry: f32,
    /// How much moving the frame also sets random swirls going all through the liquid, which all
    /// rush the same way (oryx-win's first liquid's way; 0 none, real sloshing only), 1 as made.
    pub move_swirls: f32,
    /// How softly fast swirls ease into what the picture can show, 0 to 1 (0: flat patches with
    /// hard edges where the liquid is fastest, deepest or thinnest).
    pub edge_soft: f32,
    /// How hard each typed character pushes the liquid out and swirls it, 1 as made.
    pub typing: f32,
    /// Shallows: how deep the water is held under the letters typed and the chosen tab's icon
    /// and label, 1 off (as deep as anywhere) to 0 (as thin as it gets); how hard thin water rubs
    /// on the floor, 0 to 1; how blurred the shallows' edges are, 0 to 1; and how long a letter
    /// takes to push the water out, seconds; how far apart shapes still melt into one shallow,
    /// DIPs (a smooth min; 0 each its own).
    pub shallow: f32,
    pub shallow_drag: f32,
    pub shallow_soft: f32,
    pub shallow_rise: f32,
    pub shallow_blend: f32,
    /// How far each letter's shallow reaches past its body, DIPs (below 0 inside it).
    pub shallow_size: f32,
    /// How far the chosen tab's icon and label keep the water shallow round them, DIPs: the
    /// tab's own margin (the text's Margin, wide for the input's text, would fill the small
    /// tab; Olex 2026-12-15 chose "Tab gets its own margin").
    pub tab_margin: f32,
    /// The sparkles: how bright, exactly how many, and how big.
    pub sparkles: f32,
    pub sparkle_count: f32,
    pub sparkle_size: f32,
    /// How fine the liquid is, as swipely's Liquid detail: the cells across swipely's grid, which
    /// spans `GRID_REACH` of its dot's radii each way (so across 5.2 Ripple sizes here); and how
    /// many times a second it steps (swipely's Liquid rate).
    pub detail: f32,
    pub rate: f32,
    /// How many times a second it's drawn while it moves fast (what the frame governor picks).
    pub fps: f32,
    /// Quality per Windows power mode, 0 each for Oryx's own default. Normal (Balanced): the frame
    /// rate it aims at (default: the screen's), with Liquid detail and Liquid rate as they are.
    /// Battery saver (Energy saver or Best power efficiency): its frame rate (default 30), Liquid
    /// detail and Liquid rate (default: as in normal).
    pub normal_fps: f32,
    pub saver_fps: f32,
    pub saver_detail: f32,
    pub saver_rate: f32,
    /// How big a frame keeps full Liquid detail: the area of a square this many DIPs across.
    /// A bigger frame gets coarser cells, so it costs no more.
    pub full_detail: f32,
    /// How far the liquid tumbles each flake from lying flat, 0 to 1, and how bright it glints
    /// as it turns through the angle that mirrors the light to the eye (1 as made, 0 none).
    pub twinkle: f32,
    pub glint: f32,
    /// The ink: how fast it pours in and spreads (1 as made), and how saturated it is.
    pub ink_pour: f32,
    pub ink_spread: f32,
    pub ink_saturation: f32,
    /// How big the liquid's ripples and eddies are: the radius of the swipely dot they'd be
    /// the size of, in DIPs (so the same on any screen, as swipely's dp), at most the frame's
    /// own half thickness.
    pub ripple: f32,
    /// The gel body the tab moves with from pill to pill.
    pub body: crate::spring::Body,
}

impl Default for Physics {
    fn default() -> Self {
        Physics {
            density: 1.37,
            viscosity: -35.0,
            flow: 2.0,
            temperature: 100.0,
            eddies: 2.0,
            slip: 1.0,
            compress: 1.0,
            see_through: 1.0,
            shake: 1.0,
            carry: 1.5,
            move_swirls: 0.0,
            edge_soft: 1.0,
            typing: 1.0,
            shallow: 0.4,
            shallow_drag: 0.5,
            shallow_soft: 0.3,
            shallow_rise: 0.15,
            shallow_blend: 4.0,
            shallow_size: 0.0,
            tab_margin: 3.0,
            sparkles: 1.4,
            sparkle_count: 2500.0,
            sparkle_size: 1.21,
            detail: DETAIL,
            rate: 120.0,
            fps: 60.0,
            normal_fps: 0.0,
            saver_fps: 0.0,
            saver_detail: 0.0,
            saver_rate: 0.0,
            full_detail: 200.0,
            twinkle: 1.0,
            glint: 0.0,
            ink_pour: 1.0,
            ink_spread: 1.0,
            ink_saturation: 0.93,
            ripple: 14.0,
            body: crate::spring::Body::default(),
        }
    }
}

/// The viscosity swipely counts from (30 cP), and its knees: past them the calm time and the
/// eddies grow only by these shares, so the thinnest liquid still calms and stays sane.
pub(super) const REF_CP: f32 = 30.0;

pub(super) const SETTLE_KNEE: f32 = 15.0;

pub(super) const SETTLE_PAST: f32 = 0.1;

pub(super) const TURBULENCE_KNEE: f32 = 1.5;

pub(super) const TURBULENCE_PAST: f32 = 0.18;

pub(super) const MOST_TURBULENCE: f32 = 3.0;

/// `v` no longer than `most`, its way kept.
pub(super) fn limit(v: (f32, f32), most: f32) -> (f32, f32) {
    let size = v.0.hypot(v.1);
    if size <= most { v } else { (v.0 * most / size, v.1 * most / size) }
}

/// `v` eased toward `most` long as it grows, its way kept.
pub(super) fn soft_limit(v: (f32, f32), most: f32) -> (f32, f32) {
    let size = v.0.hypot(v.1);
    if size < 1e-9 {
        return v;
    }
    let to = most * (size / most).tanh();
    (v.0 * to / size, v.1 * to / size)
}

/// `v` as it is up to `at`, and `past` of what it has over that.
pub(super) fn knee(v: f32, at: f32, past: f32) -> f32 {
    if v <= at { v } else { at + (v - at) * past }
}

impl Physics {
    /// Its viscosity, centipoise.
    pub fn centipoise(&self) -> f32 {
        10f32.powf(self.viscosity.clamp(-50.0, 100.0) / 25.0)
    }

    /// How thin it is next to swipely's default liquid: 1 that, more thinner.
    pub(super) fn thin(&self) -> f32 {
        REF_CP / self.centipoise()
    }

    pub(super) fn rho(&self) -> f32 {
        self.density.clamp(0.3, 3.0)
    }

    /// How long its motion takes to die off, seconds: longer heavy and thin (as ρL²/μ).
    pub fn settle(&self) -> f32 {
        knee(3.0 * self.rho() * self.thin().sqrt(), SETTLE_KNEE, SETTLE_PAST).clamp(0.08, 45.0)
    }

    /// How much faster hard stirring calms it, from its flow index: below 0 slower.
    pub fn curve(&self) -> f32 {
        (self.flow.clamp(0.5, 2.0) - 1.0) * 1.5
    }

    /// Its Brownian wander: with the temperature, damped by its thickness.
    pub fn drift(&self) -> f32 {
        (self.temperature.clamp(0.0, 100.0) / 20.0 * self.thin().powf(0.25)).clamp(0.0, 4.0)
    }

    /// Its eddies, from its Reynolds number (density over viscosity), times `eddies`.
    pub fn turbulence(&self) -> f32 {
        let own = knee(0.6 * (self.rho() * self.thin()).powf(0.35), TURBULENCE_KNEE, TURBULENCE_PAST);
        (own * self.eddies.clamp(0.0, 2.0)).clamp(0.0, MOST_TURBULENCE)
    }
}

/// How a setting's value reads: its number and unit, or in words.
pub(super) fn cp_text(step: f32) -> String {
    let c = 10f32.powf(step / 25.0);
    let n = if c < 0.095 {
        format!("{c:.2}")
    } else if c < 10.0 {
        format!("{c:.1}")
    } else {
        format!("{}", c as i32)
    };
    let like = match c {
        c if c < 0.095 => "superfluid-like",
        c if c < 0.25 => "ether",
        c if c < 0.6 => "acetone",
        c if c < 2.0 => "water",
        c if c < 20.0 => "milk",
        c if c < 150.0 => "cream",
        c if c < 600.0 => "oil",
        c if c < 3000.0 => "syrup",
        _ => "honey",
    };
    format!("{n} cP · {like}")
}

pub(super) fn density_text(pct: f32) -> String {
    format!("{:.2}× water", pct / 100.0)
}

/// A per-mode setting: 0 is Oryx's own default; anything else is at least `least`.
pub(super) fn snap_default(v: f32, least: f32) -> f32 {
    let v = v.round();
    if v < least / 2.0 { 0.0 } else { v.max(least) }
}

pub(super) fn fps_or_default(v: f32) -> String {
    if v < 0.5 { "Default".into() } else { format!("{v:.0} fps") }
}

pub(super) fn cells_or_default(v: f32) -> String {
    if v < 0.5 { "Default".into() } else { format!("{v:.0} cells") }
}

pub(super) fn hz_or_default(v: f32) -> String {
    if v < 0.5 { "Default".into() } else { format!("{v:.0} Hz") }
}

/// Quality for a Windows power `mode`: the frame rate aimed at (None: the mode's own), Liquid
/// detail and Liquid rate, as `p` sets them (see [`Physics::normal_fps`]).
pub fn quality_for(p: &Physics, mode: engine::governor::Mode) -> (Option<i32>, f32, f32) {
    let set = |v: f32| (v >= 0.5).then_some(v.round() as i32);
    let or = |v: f32, d: f32| if v >= 0.5 { v } else { d };
    match mode {
        engine::governor::Mode::Battery => (set(p.saver_fps), or(p.saver_detail, p.detail), or(p.saver_rate, p.rate)),
        engine::governor::Mode::Normal => (set(p.normal_fps), p.detail, p.rate),
        _ => (None, p.detail, p.rate),
    }
}

pub(super) fn flow_text(n: f32) -> String {
    let how = if n < 95.0 {
        "thins"
    } else if n > 105.0 {
        "thickens"
    } else {
        "plain"
    };
    format!("n {:.2} · {how}", n / 100.0)
}

impl Physics {
    /// The liquid's defaults as the engine's Oryx profile has them (set in Goo lab and shipped
    /// in the engine, or in a newer engine file): each of [`KNOBS`] the profile holds, the rest
    /// as [`Physics::default`] (Oryx's own: the gel body, frame rates, saver mode).
    pub fn profiled() -> Physics {
        Physics::from_engine(&crate::liquid::engine_settings())
    }

    /// The liquid as the engine's settings `vals` make it (Settings → Animation, Goo lab's
    /// groups): each of [`KNOBS`] the engine has a setting for, its ripples as Feature size and
    /// its grid as Feature size over Detail; the rest (Oryx's own: the gel body, frame rates)
    /// as [`Physics::default`].
    pub fn from_engine(vals: &[f32]) -> Physics {
        let mut p = Physics::default();
        for knob in &KNOBS {
            if let Some(v) = engine::host::profile::app_value("oryx-win", knob.key, vals) {
                (knob.set)(&mut p, v.clamp(knob.min, knob.max));
            }
        }
        p.ripple = crate::liquid::setting(vals, S::FEATURE);
        p.detail = crate::liquid::grid_cells(vals) as f32;
        p
    }
}

/// Whether `knob` is one of Oryx's own settings, none of the engine's: the gel body the tab is
/// made of. Settings → Animation shows these after the engine's groups.
pub fn oryx_own(knob: &Knob) -> bool {
    knob.group == "Body"
}

/// One setting of the liquid's: its key in the settings file, its name and what it does, its
/// range in the units shown, and how it sets the liquid's [`Physics`] (the setting is stored
/// as a whole number in those units).
pub struct Knob {
    pub key: &'static str,
    pub group: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub min: f32,
    pub max: f32,
    pub unit: &'static str,
    /// How its value reads, when not as its number and unit.
    pub show: Option<fn(f32) -> String>,
    /// Typed in as an exact number, not slid to.
    pub exact: bool,
    pub get: fn(&Physics) -> f32,
    pub set: fn(&mut Physics, f32),
}

/// The liquid's settings, in the groups Settings → Animation shows them in.
pub const KNOBS: [Knob; 43] = [
    Knob {
        key: "gooOvershoot",
        group: "Body",
        title: "Overshoot",
        description: "How far a switch throws the tab past its pill before it comes back (0 none).",
        min: 0.0,
        max: 100.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.body.overshoot * 100.0,
        set: |p, v| p.body.overshoot = v / 100.0,
    },
    Knob {
        key: "gooTabShallowMargin",
        group: "Body",
        title: "Shallow margin",
        description: "How far round the chosen tab's icon (a circle round its backplate) and its label the water is kept \
                      shallow, as Text › Margin does round the input's text.",
        min: 0.0,
        max: 20.0,
        unit: " px",
        show: None,
        exact: false,
        get: |p| p.tab_margin,
        set: |p, v| p.tab_margin = v,
    },
    Knob {
        key: "gooSquash",
        group: "Body",
        title: "Softness",
        description: "How much the tab stretches on its way and flattens as it lands (0 rigid).",
        min: 0.0,
        max: 100.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.body.squash * 100.0,
        set: |p, v| p.body.squash = v / 100.0,
    },
    Knob {
        key: "gooStiffness",
        group: "Body",
        title: "Stiffness",
        description: "How stiff the gel is: stiffer rings faster.",
        min: 25.0,
        max: 800.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.body.stiffness * 100.0,
        set: |p, v| p.body.stiffness = v / 100.0,
    },
    Knob {
        key: "gooDamping",
        group: "Body",
        title: "Wobble damping",
        description: "How soon the wobble settles after a switch.",
        min: 25.0,
        max: 400.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.body.damping * 100.0,
        set: |p, v| p.body.damping = v / 100.0,
    },
    Knob {
        key: "gooTension",
        group: "Body",
        title: "Surface tension",
        description: "How hard the tab's surface pulls it round again: its squash rings faster (water is 100).",
        min: 0.0,
        max: 100.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.body.tension * 100.0,
        set: |p, v| p.body.tension = v / 100.0,
    },
    Knob {
        key: "gooSkinTight",
        group: "Body",
        title: "Skin tightness",
        description: "How taut the skin round the tab is: tighter, its squash rings faster and the liquid bulges it less.",
        min: 0.0,
        max: 100.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.body.skin * 100.0,
        set: |p, v| p.body.skin = v / 100.0,
    },
    Knob {
        key: "gooLiquidPush",
        group: "Body",
        title: "Liquid pushes the tab",
        description: "How much the liquid sloshing inside swings and squeezes the tab back (0 none).",
        min: 0.0,
        max: 100.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.body.liquid * 100.0,
        set: |p, v| p.body.liquid = v / 100.0,
    },
    Knob {
        key: "gooDensity",
        group: "Liquid",
        title: "Density",
        description: "How heavy the liquid, and the gel the tab is made of, is: heavier, it coasts on longer, swirls \
                      more and the tab rings slower.",
        min: 30.0,
        max: 300.0,
        unit: "%",
        show: Some(density_text),
        exact: false,
        get: |p| p.density * 100.0,
        set: |p, v| {
            p.density = v / 100.0;
            p.body.density = p.density;
        },
    },
    Knob {
        key: "gooViscosity",
        group: "Liquid",
        title: "Viscosity",
        description: "How thick it is: water churns for long and swirls into eddies, honey calms at once. How long \
                      it takes to settle follows from density and viscosity together, as in a real liquid, and so do \
                      its eddies.",
        min: -50.0,
        max: 100.0,
        unit: "",
        show: Some(cp_text),
        exact: false,
        get: |p| p.viscosity,
        set: |p, v| p.viscosity = v,
    },
    Knob {
        key: "gooFlowIndex",
        group: "Liquid",
        title: "Flow behaviour",
        description: "n 1 a plain liquid; above, it thickens while stirred hard (cornstarch), so a kick dies fast \
                      and then lingers; below, it thins (ketchup) and keeps churning.",
        min: 50.0,
        max: 200.0,
        unit: "",
        show: Some(flow_text),
        exact: false,
        get: |p| p.flow * 100.0,
        set: |p, v| p.flow = v / 100.0,
    },
    Knob {
        key: "gooCompress",
        group: "Liquid",
        title: "Compressibility",
        description: "How soft the liquid is to squeeze: above 0 a kick bunches it up for a moment and it runs thin \
                      elsewhere, then springs back; 0 keeps its depth even everywhere.",
        min: 0.0,
        max: 100.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.compress * 100.0,
        set: |p, v| p.compress = v / 100.0,
    },
    Knob {
        key: "gooTemperature",
        group: "Liquid",
        title: "Temperature",
        description: "Its never-ending Brownian jiggle (0 still), weaker the thicker it is.",
        min: 0.0,
        max: 100.0,
        unit: " °C",
        show: None,
        exact: false,
        get: |p| p.temperature,
        set: |p, v| p.temperature = v,
    },
    Knob {
        key: "gooSeeThrough",
        group: "Liquid",
        title: "See-through where thin",
        description: "How much the liquid's own depth decides how thick the water looks: it clears where it runs \
                      thin and turns solid where it piles up (needs Compressibility).",
        min: 0.0,
        max: 100.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.see_through * 100.0,
        set: |p, v| p.see_through = v / 100.0,
    },
    Knob {
        key: "gooEdgeSoftness",
        group: "Liquid",
        title: "Edge softness",
        description: "How smoothly the fastest swirls and the deepest and thinnest liquid show: 100 % keeps fast swirls \
                      smooth, 0 % shows them as flat patches with hard edges.",
        min: 0.0,
        max: 100.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.edge_soft * 100.0,
        set: |p, v| p.edge_soft = v / 100.0,
    },
    Knob {
        key: "gooRipple",
        group: "Liquid",
        title: "Ripple size",
        description: "How big the liquid's ripples and eddies are: the radius of the swipely dot they'd fit, the \
                      same on any screen.",
        min: 4.0,
        max: 40.0,
        unit: " DIP",
        show: None,
        exact: false,
        get: |p| p.ripple,
        set: |p, v| p.ripple = v,
    },
    Knob {
        key: "gooSlip",
        group: "Motion",
        title: "Wall slip",
        description: "How freely the liquid slips inside its frame, so each switch sloshes it (0 moves with the \
                      frame as one).",
        min: 0.0,
        max: 100.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.slip * 100.0,
        set: |p, v| p.slip = v / 100.0,
    },
    Knob {
        key: "gooLiquidEddies",
        group: "Liquid",
        title: "Eddies",
        description: "Scales the eddies its density and viscosity give it: 100% as they are.",
        min: 0.0,
        max: 200.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.eddies * 100.0,
        set: |p, v| p.eddies = v / 100.0,
    },
    Knob {
        key: "gooShake",
        group: "Motion",
        title: "Switch shake",
        description: "How hard a switch shakes the whole goo into swirling before it settles.",
        min: 0.0,
        max: 200.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.shake * 100.0,
        set: |p, v| p.shake = v / 100.0,
    },
    Knob {
        key: "gooCarry",
        group: "Motion",
        title: "Slosh when moved",
        description: "How much the liquid feels the launcher being moved: it lags as a drag starts, piles up against \
                      the back wall and rolls back as a wave as it stops, as in a carried tray. A side moved in a \
                      resize pushes it ahead of it.",
        min: 0.0,
        max: 300.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.carry * 100.0,
        set: |p, v| p.carry = v / 100.0,
    },
    Knob {
        key: "gooMoveSwirls",
        group: "Motion",
        title: "Swirls when moved",
        description: "Random swirls all through the liquid as the launcher is moved, rushing the same way, on top of \
                      its sloshing (0 sloshing only). Opening the launcher always sets off one burst of them.",
        min: 0.0,
        max: 200.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.move_swirls * 100.0,
        set: |p, v| p.move_swirls = v / 100.0,
    },
    Knob {
        key: "gooTyping",
        group: "Motion",
        title: "Typing force",
        description: "How hard each character you type or delete pushes the liquid out at the caret and swirls it \
                      (0 typing leaves it alone).",
        min: 0.0,
        max: 300.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.typing * 100.0,
        set: |p, v| p.typing = v / 100.0,
    },
    Knob {
        key: "gooShallow",
        group: "Shallows",
        title: "Shallows",
        description: "How deep the liquid stays under the letters you type and the chosen tab's icon and label: \
                      each pushes the liquid out from under it, so typing swirls it. 100 % is off (as deep as \
                      anywhere), 0 % as thin as it gets (needs Compressibility).",
        min: 0.0,
        max: 100.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.shallow * 100.0,
        set: |p, v| p.shallow = v / 100.0,
    },
    Knob {
        key: "gooShallowDrag",
        group: "Shallows",
        title: "Shallow drag",
        description: "How hard thin liquid rubs on the floor under the letters: the flow slows over them and curls \
                      round them, leaving little eddies behind (0 none).",
        min: 0.0,
        max: 100.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.shallow_drag * 100.0,
        set: |p, v| p.shallow_drag = v / 100.0,
    },
    Knob {
        key: "gooShallowSoftness",
        group: "Shallows",
        title: "Shallow softness",
        description: "How blurred the edges of the shallows are: 0 % follows the letters as sharply as the liquid's \
                      cells can, 100 % blends them into soft patches.",
        min: 0.0,
        max: 100.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.shallow_soft * 100.0,
        set: |p, v| p.shallow_soft = v / 100.0,
    },
    Knob {
        key: "gooShallowRise",
        group: "Shallows",
        title: "Shallow rise time",
        description: "How fast a new letter pushes the liquid out from under it: short is splashy, long is gentle. \
                      A deleted letter lets it back in as fast.",
        min: 0.0,
        max: 1000.0,
        unit: " ms",
        show: None,
        exact: false,
        get: |p| p.shallow_rise * 1000.0,
        set: |p, v| p.shallow_rise = v / 1000.0,
    },
    Knob {
        key: "gooShallowBlend",
        group: "Shallows",
        title: "Shallow blend",
        description: "How close letters must be to melt into one shallow, as drops merge: 0 keeps every letter its \
                      own island, more joins whole words into soft shapes.",
        min: 0.0,
        max: 20.0,
        unit: " DIP",
        show: None,
        exact: false,
        get: |p| p.shallow_blend,
        set: |p, v| p.shallow_blend = v,
    },
    Knob {
        key: "gooShallowSize",
        group: "Shallows",
        title: "Shallow size",
        description: "How big each letter's shallow is round it: 0 its own shape, more grows it out from the \
                      letter (and close ones merge, as Shallow blend says), less shrinks it to the letter's middle.",
        min: -6.0,
        max: 20.0,
        unit: " DIP",
        show: None,
        exact: false,
        get: |p| p.shallow_size,
        set: |p, v| p.shallow_size = v,
    },
    Knob {
        key: "gooSparkles",
        group: "Sparkles and ink",
        title: "Sparkles",
        description: "How brightly the flakes the liquid carries shine (0 off).",
        min: 0.0,
        max: 300.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.sparkles * 100.0,
        set: |p, v| p.sparkles = v / 100.0,
    },
    Knob {
        key: "gooSparkleNumber",
        group: "Sparkles and ink",
        title: "Sparkle count",
        description: "Exactly how many flakes the liquid carries, whatever the frame's size.",
        min: 0.0,
        max: 100000.0,
        unit: "",
        show: None,
        exact: true,
        get: |p| p.sparkle_count,
        set: |p, v| p.sparkle_count = v.round(),
    },
    Knob {
        key: "gooSparkleSize",
        group: "Sparkles and ink",
        title: "Sparkle size",
        description: "How big each flake is.",
        min: 25.0,
        max: 300.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.sparkle_size * 100.0,
        set: |p, v| p.sparkle_size = v / 100.0,
    },
    Knob {
        key: "gooTwinkle",
        group: "Sparkles and ink",
        title: "Twinkle",
        description: "How far the liquid tumbles each flake from lying flat, so it flickers as it turns (its drift at \
                      rest, faster where it flows).",
        min: 0.0,
        max: 100.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.twinkle * 100.0,
        set: |p, v| p.twinkle = v / 100.0,
    },
    Knob {
        key: "gooGlint",
        group: "Sparkles and ink",
        title: "Glint",
        description: "How brightly a flake flashes white as it turns through the angle that mirrors the light to \
                      your eye (0 none: they only glow).",
        min: 0.0,
        max: 300.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.glint * 100.0,
        set: |p, v| p.glint = v / 100.0,
    },
    Knob {
        key: "gooInkPour",
        group: "Sparkles and ink",
        title: "Ink pour",
        description: "How fast the chosen item's ink, its icon's colour, pours in at its tab (0 none does).",
        min: 0.0,
        max: 200.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.ink_pour * 100.0,
        set: |p, v| p.ink_pour = v / 100.0,
    },
    Knob {
        key: "gooInkSpread",
        group: "Sparkles and ink",
        title: "Ink diffusion",
        description: "How fast ink spreads through still water; at 0 only the flow carries it, and still liquid \
                      keeps its marbling.",
        min: 0.0,
        max: 300.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.ink_spread * 100.0,
        set: |p, v| p.ink_spread = v / 100.0,
    },
    Knob {
        key: "gooInkSaturation",
        group: "Sparkles and ink",
        title: "Ink saturation",
        description: "How vivid the ink taken from each icon is: 100% as it is, 0 grey, 200% extra vivid.",
        min: 0.0,
        max: 200.0,
        unit: "%",
        show: None,
        exact: false,
        get: |p| p.ink_saturation * 100.0,
        set: |p, v| p.ink_saturation = v / 100.0,
    },
    Knob {
        key: "gooLiquidCells",
        group: "Performance",
        title: "Liquid detail",
        description: "Swipely's Liquid detail: the cells across its grid, 5.2 Ripple sizes wide. More makes the \
                      liquid smoother; a step costs about as its square. A long or grown frame gets coarser cells, \
                      so the grid stays one the processor can step.",
        min: 24.0,
        max: 80.0,
        unit: " cells",
        show: None,
        exact: false,
        get: |p| p.detail,
        set: |p, v| p.detail = v.round(),
    },
    Knob {
        key: "gooRate",
        group: "Performance",
        title: "Liquid rate",
        description: "How many times a second the liquid steps.",
        min: 30.0,
        max: 240.0,
        unit: " Hz",
        show: None,
        exact: false,
        get: |p| p.rate,
        set: |p, v| p.rate = v.round(),
    },
    Knob {
        key: "gooFps",
        group: "Performance",
        title: "Frame rate",
        description: "How many times a second the goo is drawn while its liquid runs fast, in Windows' Balanced \
                      mode. Default follows the screen (never below 60 before it lowers the liquid's detail); a \
                      calm liquid is drawn 30 times a second.",
        min: 0.0,
        max: 240.0,
        unit: " fps",
        show: Some(fps_or_default),
        exact: false,
        get: |p| p.normal_fps,
        set: |p, v| p.normal_fps = snap_default(v, 24.0),
    },
    Knob {
        key: "gooSaverFps",
        group: "Battery saver",
        title: "Frame rate",
        description: "The goo's frame rate while Windows' Energy saver or Best power efficiency is on. Default is 30.",
        min: 0.0,
        max: 240.0,
        unit: " fps",
        show: Some(fps_or_default),
        exact: false,
        get: |p| p.saver_fps,
        set: |p, v| p.saver_fps = snap_default(v, 24.0),
    },
    Knob {
        key: "gooSaverCells",
        group: "Battery saver",
        title: "Liquid detail",
        description: "Liquid detail while saving battery. Default is the same as in normal mode; the processor may \
                      still need a coarser grid at this frame rate.",
        min: 0.0,
        max: 80.0,
        unit: " cells",
        show: Some(cells_or_default),
        exact: false,
        get: |p| p.saver_detail,
        set: |p, v| p.saver_detail = snap_default(v, 24.0),
    },
    Knob {
        key: "gooSaverRate",
        group: "Battery saver",
        title: "Liquid rate",
        description: "How many times a second the liquid steps while saving battery. Default is the same as in \
                      normal mode.",
        min: 0.0,
        max: 240.0,
        unit: " Hz",
        show: Some(hz_or_default),
        exact: false,
        get: |p| p.saver_rate,
        set: |p, v| p.saver_rate = snap_default(v, 30.0),
    },
    Knob {
        key: "gooFullDetailUpTo",
        group: "Performance",
        title: "Full detail up to",
        description: "How big the liquid gets at full Liquid detail: a frame up to the area of a square this many \
                      DIPs across keeps its cells; past it, the cells grow with the frame, so a bigger window costs \
                      no more. More is finer on big windows and costs the processor about as much more as the area.",
        min: 100.0,
        max: 3000.0,
        unit: " DIPs",
        show: None,
        exact: false,
        get: |p| p.full_detail,
        set: |p, v| p.full_detail = (v / 10.0).round() * 10.0,
    },
];
