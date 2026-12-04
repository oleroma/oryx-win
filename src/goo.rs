//! The liquid that fills the chosen tab's frame, as swipely's goo dot: a small fluid simulation,
//! and everything the frame shows of it comes from it. No textures and no clock: the colour is
//! dye the liquid carries, the light is where it flows and shears, and the sparkles are flakes
//! it carries round.
//!
//! It's swipely's goo, with Olex's own swipely liquid (his settings of 2026-11-30):
//! - **Stir energy** goes up when something happens (Tab, a click on an item, typing, an answer
//!   being written) and calms down by itself, faster the harder it was stirred, as a
//!   thickening liquid does. It's solved exactly, so it's the same at any frame rate.
//! - **A switch** snaps the liquid: it sloshes back against the way the tab went, and a few
//!   strong eddies spin up round the new tab, mostly one way going forward and the other going
//!   back. The new item's icon colour pours in there as ink and gets marbled into the old.
//! - **Drift**: a few spots wander through the liquid (Ornstein-Uhlenbeck), each nudging it its
//!   own way, wilder while it's stirred, so it's never quite still.
//! - **The liquid** is an incompressible flow on a grid (Stam's stable fluids): pushed, carried
//!   along by itself, kept from piling up, held by the frame's walls, its eddies kept tight
//!   (vorticity confinement), and slowed by its own thickness, slower the calmer it is.
//! - **Flakes** ride the flow and tumble faster where it's quick, so they twinkle.
//!
//! The frame reads it as a [`Field`] (see `raster::goo`).

use std::sync::Arc;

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
const REF_CP: f32 = 30.0;
const SETTLE_KNEE: f32 = 15.0;
const SETTLE_PAST: f32 = 0.1;
const TURBULENCE_KNEE: f32 = 1.5;
const TURBULENCE_PAST: f32 = 0.18;
const MOST_TURBULENCE: f32 = 3.0;

/// `v` no longer than `most`, its way kept.
fn limit(v: (f32, f32), most: f32) -> (f32, f32) {
    let size = v.0.hypot(v.1);
    if size <= most { v } else { (v.0 * most / size, v.1 * most / size) }
}

/// `v` eased toward `most` long as it grows, its way kept.
fn soft_limit(v: (f32, f32), most: f32) -> (f32, f32) {
    let size = v.0.hypot(v.1);
    if size < 1e-9 {
        return v;
    }
    let to = most * (size / most).tanh();
    (v.0 * to / size, v.1 * to / size)
}

/// `v` as it is up to `at`, and `past` of what it has over that.
fn knee(v: f32, at: f32, past: f32) -> f32 {
    if v <= at { v } else { at + (v - at) * past }
}

impl Physics {
    /// Its viscosity, centipoise.
    pub fn centipoise(&self) -> f32 {
        10f32.powf(self.viscosity.clamp(-50.0, 100.0) / 25.0)
    }

    /// How thin it is next to swipely's default liquid: 1 that, more thinner.
    fn thin(&self) -> f32 {
        REF_CP / self.centipoise()
    }

    fn rho(&self) -> f32 {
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
fn cp_text(step: f32) -> String {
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

fn density_text(pct: f32) -> String {
    format!("{:.2}× water", pct / 100.0)
}

/// A per-mode setting: 0 is Oryx's own default; anything else is at least `least`.
fn snap_default(v: f32, least: f32) -> f32 {
    let v = v.round();
    if v < least / 2.0 { 0.0 } else { v.max(least) }
}

fn fps_or_default(v: f32) -> String {
    if v < 0.5 { "Default".into() } else { format!("{v:.0} fps") }
}

fn cells_or_default(v: f32) -> String {
    if v < 0.5 { "Default".into() } else { format!("{v:.0} cells") }
}

fn hz_or_default(v: f32) -> String {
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

fn flow_text(n: f32) -> String {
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
        let mut p = Physics::default();
        if let Some(vals) = engine::link::profile("oryx-win") {
            for knob in &KNOBS {
                if let Some(v) = engine::host::profile::app_value("oryx-win", knob.key, &vals) {
                    (knob.set)(&mut p, v.clamp(knob.min, knob.max));
                }
            }
        }
        p
    }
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
pub const KNOBS: [Knob; 42] = [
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
/// How quickly a push's slip passes, in seconds.
const SLIP: f32 = 0.15;
/// The most one frame moves it: after a stall it goes on, it doesn't catch up.
const MOST: f32 = 0.1;

/// The cell its forces are tuned on, in DIPs (11 across a line's thickness), and the most cells
/// it has.
pub const CELL: f32 = 4.0;
/// Liquid detail as it starts: swipely's finest (Olex's own). The tests' forces are tuned on
/// coarse cells, so they run on its coarsest.
#[cfg(not(test))]
const DETAIL: f32 = 80.0;
#[cfg(test)]
const DETAIL: f32 = 24.0;
/// How far swipely's grid reaches from its dot's middle, in the dot's radii (its `MIN_R`).
const GRID_REACH: f32 = 2.6;
/// A switch's slosh, and its eddies' spin at their middle, in cells a second.
const SNAP_PUSH: f32 = 26.0;
const SNAP_SPIN: f32 = 40.0;
/// How hard the drift nudges, in cells a second squared, per its wander speed.
const DRIFT_PUSH: f32 = 2.5;
/// How wide a drift nudge is, in cells.
const DRIFT_SIZE: f32 = 2.5;
/// How hard eddies are kept tight (vorticity confinement), per cell.
const CONFINE: f32 = 0.3;
/// How much faster the liquid stops right at the walls, a second (swipely's wall grip).
const GRIP: f32 = 1.8;
/// The fastest the liquid goes, in cells a second.
const FASTEST: f32 = 60.0;
/// How many spots drift through it.
const DRIFTERS: usize = 3;
/// The pour (swipely's `POUR_FAST`, `POUR_R`): how quickly ink exchanges the water at its
/// middle, a second, and how far round it reaches, in the goo's half widths.
const POUR: f32 = 24.0;
const POUR_REACH: f32 = 0.6;
/// How quickly dye spreads, in the goo's half widths squared a second (swipely's `DIFFUSION`).
const DIFFUSION: f32 = 1.0;
/// The body's own dye, before any ink: Olex's goo dot colour (#FF6AF7 at 46 %), sRGB.
pub const BODY_DYE: [f32; 3] = [1.0, 0.416, 0.969];
const BODY_ALPHA: f32 = 0.46;
/// The amount of dye in solid water (swipely's `SOLID`), and the darkest a dye's channel counts.
const SOLID: f32 = 6.0;
const DARKEST: f32 = 0.0005;
/// What a flow is called fast and sheared at, for the light (swipely's `FLOW_FAST`,
/// `FLOW_SHEAR`): half widths a second, and a second.
const FAST: f32 = 3.0;
const SHEAR: f32 = 20.0;
/// How many flakes a square half width holds, and the most there are.
/// Liquid thinning, as swipely's compressible depth with its compress at 1: how much of the
/// squeeze a step leaves in the flow (its squeeze time, seconds), how quickly the depth pushes
/// back (waves cross half the goo in about this share of a second) and how thin or deep it may
/// get.
const SQUEEZE: f32 = 0.1;
/// How much of the sharpest squeeze bulk viscosity takes a step, at full compressibility.
const SQUEEZE_DAMP: f32 = 0.25;
/// (Its weight as swipely's: waves run at √(10·(1.5 − compressibility)) half widths a second.)
const WAVE: f32 = 0.447;
const SHALLOWEST: f32 = 0.15;
const DEEPEST: f32 = 3.0;
/// The liquid's surface as the skin's light reads it (swipely's height map): how steep a slope
/// of one height a half width reads as, the steepest it holds, and the skin membrane's screening
/// length at swipely's skin tightness of 50 %, in half widths.
const SLOPE: f32 = 0.35;
const MOST_SLOPE: f32 = 2.0;
const SKIN_REACH: f32 = 0.25;
/// A switch's shake: how long it lasts (seconds), how often it shakes (a second), and how hard
/// (half widths a second).
const SHAKE_TIME: f32 = 0.45;
const SHAKE_RATE: f32 = 11.0;
const SHAKE_PUSH: f32 = 9.0;
/// Moving the frame: the liquid feels the frame's acceleration, as in a glass that's carried
/// (in the frame, a push the other way): how much of it reaches the liquid at full settings,
/// how fast the frame's felt motion follows where it is shown (radians a second: smooths the
/// steps the window moves in), and the most a single step adds to the flow (cells a second).
/// A move farther than `JUMP` DIPs at once (another screen) isn't felt.
const CARRY: f32 = 0.2;
const FEEL: f32 = 30.0;
const MOST_CARRY: f32 = 20.0;
const JUMP: f32 = 1500.0;
/// Eddies shed off the walls as the frame is moved: how hard each turns for the flow past the
/// wall (at the default liquid's eddies), and how many a step.
const SHED: f32 = 6.0;
const SHED_EDDIES: usize = 3;
/// How hard a frame's wall moving in (or out) pushes the liquid by it, cells a second for each
/// cell it moved.
const WALL_PUSH: f32 = 12.0;
/// The finest cell (DIPs), however high Liquid detail goes.
const FINEST_CELL: f32 = 0.5;
/// The least Full detail up to counts as (DIPs), so a tiny setting can't make huge cells.
const LEAST_FULL_DETAIL: f32 = 10.0;
/// The fewest cells across or down.
const FEWEST_CELLS: usize = 3;
/// How deep the liquid starts in room a growing frame adds: thin, so the liquid runs out into it.
const NEW_ROOM_DEPTH: f32 = SHALLOWEST * 2.0;
/// How hard a resize stirs the liquid for each factor of e its area changed by, and the
/// least and most stir a resize gives.
const RESIZE_STIR: f32 = 3.0;
const RESIZE_STIR_RANGE: (f32, f32) = (0.2, 1.0);
/// How hard a typed character pushes the liquid out from the caret (half widths a second),
/// and how hard the eddies beside it spin.
const TYPE_PUSH: f32 = 2.2;
const TYPE_SPIN: f32 = 3.0;
const MOST_FLAKES: usize = 100_000;
/// The flakes' glint: the face that mirrors the light to the eye (the half way between them),
/// for a light from the top of the screen 13° over it (swipely's lamp, as Olex has it set), and
/// how sharp the flash is: GGX's α² for a flake as glossy as swipely's (sparkle roughness 28 %).
const GLINT_HALF: (f32, f32, f32) = (0.0, -0.6223, 0.7828);
const GLINT_A2: f32 = 0.01654;

/// One cell of the liquid, for drawing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cell {
    /// The dye's colour (sRGB, 0 to 1) and how solid it makes the water (0 clear to 1 solid).
    pub colour: [f32; 3],
    pub amount: f32,
    /// How deep the liquid is here, 1 even: it thins where the flow spreads and piles where it
    /// meets (swipely's compressible depth).
    pub depth: f32,
    /// How the liquid's own surface slopes here, as the skin over it takes it up (swipely's
    /// surface from liquid, under a membrane): raised where the liquid is deep, hollowed in its
    /// eddies and fast streams. The skin's light dims where it tilts.
    pub tilt: (f32, f32),
    /// How stirred the liquid is here: its shear and speed, 0 calm, around 1 churning.
    pub stir: f32,
}

/// The liquid as it's drawn: its cells, row by row from the top, and its flakes.
#[derive(Debug, Default, PartialEq)]
pub struct Field {
    pub width: usize,
    pub height: usize,
    pub cells: Vec<Cell>,
    /// Each flake: where it is, in cells (0, 0 the top left cell's corner), and how brightly it
    /// catches the light now, 0 to 1.
    pub flakes: Vec<(f32, f32, f32)>,
    /// Counts up with every step, so a frame drawn from it is drawn anew only when it changed.
    pub step: u64,
    /// How the liquid looks, as set.
    pub physics: Physics,
    /// How big a cell is (DIPs, square), and the goo's thickness: half of it, in cells.
    pub cell: f32,
    pub half: f32,
    /// The fastest the liquid moves anywhere, in DIPs a second: how often it's worth drawing.
    pub quick: f32,
    /// How the liquid pushes its body back, as swipely's (`measurePush`), in its thickness
    /// (half of it) a second: how fast it flows along the row on the whole, and how it moves
    /// out and in at the walls, drawn out along the row against flattened.
    pub push: (f32, f32),
    /// The shared engine's own maps, as swipely's goo shader reads them (the liquid on the engine
    /// gives them; the old liquid none).
    pub maps: Option<std::sync::Arc<crate::liquid::Maps>>,
    /// How the liquid moves, for its sound: its surface's energy, its flow (radii a second,
    /// across and down), and its mean |curl| and strain rate (the liquid on the engine; the old one none).
    pub churn: [f32; 5],
}

impl Field {
    /// The cell at `x`, `y`, in cells, blended between cells.
    pub fn at(&self, x: f32, y: f32) -> Cell {
        if self.cells.is_empty() {
            return Cell::default();
        }
        let x = (x - 0.5).clamp(0.0, (self.width - 1) as f32);
        let y = (y - 0.5).clamp(0.0, (self.height - 1) as f32);
        let (gx, gy) = (x as usize, y as usize);
        let (nx, ny) = ((gx + 1).min(self.width - 1), (gy + 1).min(self.height - 1));
        let (tx, ty) = (x - gx as f32, y - gy as f32);
        let cell = |x: usize, y: usize| self.cells[y * self.width + x];
        let mix = |a: Cell, b: Cell, t: f32| {
            let (wa, wb) = (a.amount * (1.0 - t), b.amount * t);
            let sum = (wa + wb).max(1e-6);
            Cell {
                colour: std::array::from_fn(|i| (a.colour[i] * wa + b.colour[i] * wb) / sum),
                amount: a.amount + (b.amount - a.amount) * t,
                depth: a.depth + (b.depth - a.depth) * t,
                tilt: (a.tilt.0 + (b.tilt.0 - a.tilt.0) * t, a.tilt.1 + (b.tilt.1 - a.tilt.1) * t),
                stir: a.stir + (b.stir - a.stir) * t,
            }
        };
        mix(mix(cell(gx, gy), cell(nx, gy), tx), mix(cell(gx, ny), cell(nx, ny), tx), ty)
    }
}

/// A spot drifting through the liquid.
#[derive(Clone, Copy, Debug, Default)]
struct Drifter {
    /// Where it is, as a share of the frame's width and height.
    at: (f32, f32),
    /// Its wander, and its nudge as shown (eased), in frames a second.
    wander: (f32, f32),
    nudge: (f32, f32),
}

/// A flake the liquid carries.
#[derive(Clone, Copy, Debug, Default)]
struct Flake {
    at: (f32, f32),
    /// How far it has tumbled, how quickly it tumbles, and which way it faces.
    phase: f32,
    rate: f32,
    facing: (f32, f32),
}

/// The liquid's state.
#[derive(Clone, Debug)]
pub struct Goo {
    /// How stirred it is, 0 (calm) to 1.
    energy: f32,
    /// What a push slips it by, passing quickly.
    slip: f32,
    drifters: [Drifter; DRIFTERS],
    /// The grid: its size in cells, the flow (cells a second), the pressure, and the dye: its
    /// amount and its colour times its amount.
    width: usize,
    height: usize,
    flow: (Vec<f32>, Vec<f32>),
    /// Which cells are inside the goo's own shape: the rest are its walls.
    open: Vec<bool>,
    /// Each cell's neighbours (left, right, up, down), itself where that is a wall or past the
    /// grid; worked out when the walls move.
    near: Vec<[usize; 4]>,
    /// The shape that was, to tell when it changes.
    shape: Vec<(f32, f32)>,
    pressure: Vec<f32>,
    /// How deep it is, cell by cell, 1 even (see `Cell::depth`), and the flow made wholly free
    /// of squeeze, which carries the flakes.
    depth: Vec<f32>,
    still: (Vec<f32>, Vec<f32>),
    /// The liquid's own surface: how high it stands, cell by cell, 0 even (see `Cell::tilt`).
    surface: Vec<f32>,
    dye: Vec<[f32; 4]>,
    flakes: Vec<Flake>,
    /// A switch's shake: how long it has left (seconds), how hard it is, and how far along.
    shake: (f32, f32, f32),
    /// Where the frame was on screen (DIPs), and the slosh its moves since the last step give.
    place: Option<(f32, f32)>,
    carried: (f32, f32),
    /// Where the frame is felt to be on screen and how fast it moves, in DIPs and DIPs a
    /// second, following where it's shown (`place`).
    felt: Option<((f32, f32), (f32, f32))>,
    /// The cells by its walls and which way is in from each.
    rim: Vec<(usize, (f32, f32))>,
    /// How big a cell is (DIPs), and the goo's thickness (half of it, in cells).
    cell: f32,
    half_cells: f32,
    physics: Physics,
    /// Where the last switch's tab was, in cells: the next one kicks as hard as its tab moved.
    tab: Option<(f32, f32)>,
    /// Ink pouring in: where (in cells), and the dye it is (see `dye_of`).
    pour: Option<((f32, f32), [f32; 4])>,
    /// Scratch room for each step.
    spare: (Vec<f32>, Vec<f32>, Vec<f32>),
    spare_dye: Vec<[f32; 4]>,
    field: Arc<Field>,
    steps: u64,
    /// What's left of a step from the last frame.
    left: f32,
    random: u64,
}

impl Default for Goo {
    fn default() -> Self {
        Goo::new(0x9e37_79b9_7f4a_7c15)
    }
}

/// `x` eased toward `to` with time constant `t` over `dt`.
fn ease(x: f32, to: f32, t: f32, dt: f32) -> f32 {
    x + (to - x) * (1.0 - (-dt / t).exp())
}

impl Goo {
    pub fn new(seed: u64) -> Self {
        let mut goo = Goo {
            energy: 0.0,
            slip: 0.0,
            drifters: [Drifter::default(); DRIFTERS],
            width: 0,
            height: 0,
            flow: (Vec::new(), Vec::new()),
            open: Vec::new(),
            near: Vec::new(),
            shape: Vec::new(),
            pressure: Vec::new(),
            depth: Vec::new(),
            still: (Vec::new(), Vec::new()),
            surface: Vec::new(),
            dye: Vec::new(),
            flakes: Vec::new(),
            shake: (0.0, 0.0, 0.0),
            place: None,
            carried: (0.0, 0.0),
            felt: None,
            rim: Vec::new(),
            cell: CELL,
            half_cells: 1.0,
            physics: Physics::default(),
            pour: None,
            tab: None,
            spare: (Vec::new(), Vec::new(), Vec::new()),
            spare_dye: Vec::new(),
            field: Arc::default(),
            steps: 0,
            left: 0.0,
            random: seed | 1,
        };
        for (i, drifter) in goo.drifters.iter_mut().enumerate() {
            drifter.at = ((i as f32 + 0.5) / DRIFTERS as f32, 0.3 + 0.4 * (i % 2) as f32);
        }
        goo
    }

    /// Fits the liquid to the goo's `shape` (its outline, in DIPs from its box's top left),
    /// that box's top left `at` on screen (DIPs), and its thickness `half` (DIPs, half of what
    /// it is across at one line, as a dot's radius): the liquid fills that box, and the shape's
    /// edge is its wall, so it swirls inside it. Cells stay square, so a taller or wider frame
    /// never stretches the liquid: it holds more of it, the liquid already there staying where
    /// it is on screen and running out into the new room, thin at first, flakes and all. A move
    /// sloshes it against the move; a resize stirs it.
    pub fn fit(&mut self, shape: &[(f32, f32)], at: (f32, f32), half: f32) {
        let (cell, w, h) = self.grid_for(shape);
        self.half_cells = (half / cell).max(1.0);
        let fresh = (w, h) != (self.width, self.height) || cell != self.cell;
        if fresh {
            self.regrid(at, cell, w, h);
        }
        self.feel_move(at, fresh);
        self.place = Some(at);
        if fresh || shape != self.shape.as_slice() {
            self.set_walls(shape);
        }
        if fresh {
            self.make_field();
        }
    }

    /// The cell size (DIPs) and the cells across and down for a frame of `shape`: square cells
    /// as fine as Liquid detail says while the frame fits in Full detail up to; a bigger frame
    /// gets coarser ones, so the grid never holds more.
    fn grid_for(&self, shape: &[(f32, f32)]) -> (f32, usize, usize) {
        let (width, height) = shape.iter().fold((0.0f32, 0.0f32), |(w, h), &(x, y)| (w.max(x), h.max(y)));
        let fine = (self.physics.ripple * 2.0 * GRID_REACH / self.physics.detail.max(1.0)).max(FINEST_CELL);
        let area = (width * height).max(1.0);
        let cell = fine * (area.sqrt() / self.physics.full_detail.max(LEAST_FULL_DETAIL)).max(1.0);
        let cells = |across: f32| ((across / cell).round() as usize).max(FEWEST_CELLS);
        (cell, cells(width), cells(height))
    }

    /// Moves the liquid onto a grid of `w` by `h` cells of `cell` DIPs whose top left is at `at`:
    /// carried over from the grid it was on, or filled afresh the first time.
    fn regrid(&mut self, at: (f32, f32), cell: f32, w: usize, h: usize) {
        let n = w * h;
        let (ow, oh) = (self.width, self.height);
        match self.place {
            Some(was) if ow > 0 && oh > 0 => self.carry_over(Regrid { was, old: self.cell, ow, oh, at, cell, w, h }),
            _ => {
                self.flow = (vec![0.0; n], vec![0.0; n]);
                self.pressure = vec![0.0; n];
                self.depth = vec![1.0; n];
                self.dye = vec![dye_of(BODY_DYE, BODY_ALPHA); n];
                self.flakes.clear();
            }
        }
        (self.width, self.height, self.cell) = (w, h, cell);
        self.still = (vec![0.0; n], vec![0.0; n]);
        self.surface = vec![0.0; n];
        self.spare = (vec![0.0; n], vec![0.0; n], vec![0.0; n]);
        self.spare_dye = vec![[0.0; 4]; n];
        self.open = vec![true; n];
    }

    /// Carries the liquid from the grid it was on to the new one in `g`, each spot staying
    /// where it was on screen. The walls that moved push it, and the resize stirs it.
    fn carry_over(&mut self, g: Regrid) {
        let Fields { flow, pressure, mut depth, dye } = self.remapped(&g);
        self.squeeze_in(&mut depth, &g);
        spill_over(&mut depth, g.w, g.h);
        (self.flow, self.pressure, self.depth, self.dye) = (flow, pressure, depth, dye);
        self.push_with_walls(&g);
        // Every flake stays where it was on screen: one the frame shrank past is pushed in with
        // the wall (`place_flakes`), none is added or taken away.
        for f in &mut self.flakes {
            f.at = g.to_new(f.at);
        }
        self.tab = self.tab.map(|p| g.to_new(p));
        if let Some((p, _)) = &mut self.pour {
            *p = g.to_new(*p);
        }
        let scale = g.old / g.cell;
        let change = ((g.w * g.h) as f32 / (g.ow * g.oh) as f32 * scale * scale).ln().abs() * RESIZE_STIR;
        self.stir(change.clamp(RESIZE_STIR_RANGE.0, RESIZE_STIR_RANGE.1));
    }

    /// The liquid's fields on the new grid in `g`, each cell read from the same spot on screen
    /// on the old grid. New room starts thin, so the liquid runs out into it.
    fn remapped(&self, g: &Regrid) -> Fields {
        let (ow, oh, n) = (g.ow, g.oh, g.w * g.h);
        let scale = g.old / g.cell;
        let mut f = Fields {
            flow: (vec![0.0; n], vec![0.0; n]),
            pressure: vec![0.0; n],
            depth: vec![1.0; n],
            dye: vec![dye_of(BODY_DYE, BODY_ALPHA); n],
        };
        for i in 0..n {
            let p = g.to_old((i % g.w) as f32 + 0.5, (i / g.w) as f32 + 0.5);
            if !g.on_old(p) {
                f.depth[i] = NEW_ROOM_DEPTH;
                continue;
            }
            let (sx, sy) = (p.0 - 0.5, p.1 - 0.5);
            f.flow.0[i] = sample(&self.flow.0, ow, oh, sx, sy) / scale;
            f.flow.1[i] = sample(&self.flow.1, ow, oh, sx, sy) / scale;
            f.pressure[i] = sample(&self.pressure, ow, oh, sx, sy);
            f.depth[i] = sample(&self.depth, ow, oh, sx, sy);
            f.dye[i] = std::array::from_fn(|c| sample_dye(&self.dye, c, ow, oh, sx, sy));
        }
        f
    }

    /// The liquid a shrinking frame's walls passed isn't lost: it's squeezed in with them, piling
    /// up at the wall that moved in.
    fn squeeze_in(&self, depth: &mut [f32], g: &Regrid) {
        let (w, h) = (g.w, g.h);
        let area = (g.old / g.cell) * (g.old / g.cell);
        for oy in 0..g.oh {
            for ox in 0..g.ow {
                let (x, y) = g.to_new((ox as f32 + 0.5, oy as f32 + 0.5));
                if x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32 {
                    continue;
                }
                let j = (y.clamp(0.0, h as f32 - 1.0) as usize) * w + x.clamp(0.0, w as f32 - 1.0) as usize;
                depth[j] += self.depth[oy * g.ow + ox] * area;
            }
        }
    }

    /// Each wall that moved pushes the liquid by it as it goes, or draws it after it going out:
    /// the cells within a half width of it, fading inward.
    fn push_with_walls(&mut self, g: &Regrid) {
        let (w, h) = (g.w, g.h);
        let moved_in = [
            (g.at.0 - g.was.0) / g.cell,
            ((g.was.0 + g.ow as f32 * g.old) - (g.at.0 + w as f32 * g.cell)) / g.cell,
            (g.at.1 - g.was.1) / g.cell,
            ((g.was.1 + g.oh as f32 * g.old) - (g.at.1 + h as f32 * g.cell)) / g.cell,
        ];
        let reach = self.half_cells.max(1.0);
        let gain = WALL_PUSH * self.physics.carry;
        let fade = |d: f32| (-d / reach).exp();
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let i = y * w + x;
                self.flow.0[i] += gain * (moved_in[0] * fade(fx) - moved_in[1] * fade(w as f32 - fx));
                self.flow.1[i] += gain * (moved_in[2] * fade(fy) - moved_in[3] * fade(h as f32 - fy));
            }
        }
    }

    /// The frame is felt where it's shown: a resize that moves its corner moves the liquid with
    /// it (`carry_over`), so it isn't felt as a move; a jump to another screen isn't either.
    /// Otherwise `carry_step` follows it and the liquid feels its acceleration.
    fn feel_move(&mut self, at: (f32, f32), fresh: bool) {
        match (self.place, &mut self.felt) {
            (Some(was), Some((felt, _))) if fresh => *felt = (felt.0 + at.0 - was.0, felt.1 + at.1 - was.1),
            (_, Some((felt, _))) if (at.0 - felt.0).hypot(at.1 - felt.1) < JUMP => {}
            _ => self.felt = Some((at, (0.0, 0.0))),
        }
    }

    /// Makes the shape's edge the liquid's wall: the cells outside it hold still, and the cells
    /// along it know which way is in, where moving the frame sheds eddies.
    fn set_walls(&mut self, shape: &[(f32, f32)]) {
        const SIDES: [(isize, isize); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];
        let (w, h, cell) = (self.width, self.height, self.cell);
        let n = w * h;
        self.shape = shape.to_vec();
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let open = inside(shape, ((x as f32 + 0.5) * cell, (y as f32 + 0.5) * cell));
                if !open {
                    self.flow.0[i] = 0.0;
                    self.flow.1[i] = 0.0;
                    self.depth[i] = 1.0;
                }
                self.open[i] = open;
            }
        }
        if self.open.iter().all(|&o| !o) {
            self.open.fill(true);
        }
        self.near = (0..n).map(|i| SIDES.map(|d| self.beside(i % w, i / w, d).unwrap_or(i))).collect();
        self.rim = (0..n)
            .filter(|&i| self.open[i])
            .filter_map(|i| {
                let walled = self.near[i].map(|j| j == i);
                let normal = SIDES
                    .iter()
                    .zip(walled)
                    .filter(|(_, w)| *w)
                    .fold((0.0f32, 0.0f32), |n, (d, _)| (n.0 - d.0 as f32, n.1 - d.1 as f32));
                let size = normal.0.hypot(normal.1);
                (size > 0.0).then(|| (i, (normal.0 / size, normal.1 / size)))
            })
            .collect();
        self.place_flakes(false);
    }

    /// Puts the flakes in the liquid. They are the liquid's own: a frame that grows or shrinks,
    /// or a tab that moves, keeps every one, and one its walls passed is pushed in with them
    /// to the nearest spot still in the liquid. Only a first fill, or the Sparkle count
    /// setting (`count`), adds or takes any away.
    fn place_flakes(&mut self, count: bool) {
        let (w, h) = (self.width, self.height);
        for k in 0..self.flakes.len() {
            if !self.is_open(self.flakes[k].at) {
                self.flakes[k].at = self.nearest_open(self.flakes[k].at);
            }
        }
        if !count && !self.flakes.is_empty() {
            return;
        }
        let count = (self.physics.sparkle_count.max(0.0) as usize).min(MOST_FLAKES);
        let spot = |goo: &mut Self| loop {
            let at = (goo.uniform() * w as f32, goo.uniform() * h as f32);
            if goo.is_open(at) {
                return at;
            }
        };
        while self.flakes.len() < count {
            let at = spot(self);
            let turn = self.uniform() * std::f32::consts::TAU;
            let tilt = self.uniform() * 0.9;
            let phase = self.uniform() * std::f32::consts::TAU;
            let rate = 1.2 + self.uniform() * 3.0;
            self.flakes.push(Flake { at, phase, rate, facing: (turn, tilt) });
        }
        self.flakes.truncate(count);
    }

    /// The spot in the liquid nearest `at` (in cells): `at` itself when it's in, else just
    /// inside the nearest open cell.
    fn nearest_open(&self, at: (f32, f32)) -> (f32, f32) {
        const IN: f32 = 0.02;
        let (w, h) = (self.width as f32, self.height as f32);
        let at = (at.0.clamp(IN, w - IN), at.1.clamp(IN, h - IN));
        if self.is_open(at) {
            return at;
        }
        // Ring by ring out from its cell, so a flake by the wall looks at only the few cells
        // round it; a ring that found one ends the search once no nearer ring can beat it.
        let (cx, cy) = (at.0 as isize, at.1 as isize);
        let mut best = (f32::MAX, at);
        for ring in 0..=self.width.max(self.height) as isize {
            if best.0 < ((ring - 1).max(0) as f32).powi(2) {
                break;
            }
            for y in cy - ring..=cy + ring {
                for x in cx - ring..=cx + ring {
                    if (x - cx).abs() != ring && (y - cy).abs() != ring {
                        continue;
                    }
                    if x < 0 || y < 0 || x >= self.width as isize || y >= self.height as isize {
                        continue;
                    }
                    if !self.open[y as usize * self.width + x as usize] {
                        continue;
                    }
                    let (x, y) = (x as f32, y as f32);
                    let p = (at.0.clamp(x + IN, x + 1.0 - IN), at.1.clamp(y + IN, y + 1.0 - IN));
                    let d = (p.0 - at.0).powi(2) + (p.1 - at.1).powi(2);
                    if d < best.0 {
                        best = (d, p);
                    }
                }
            }
        }
        best.1
    }

    /// Whether `at` (in cells) is in the liquid, not in its walls.
    fn is_open(&self, at: (f32, f32)) -> bool {
        let (x, y) = (at.0.floor(), at.1.floor());
        x >= 0.0
            && y >= 0.0
            && (x as usize) < self.width
            && (y as usize) < self.height
            && self.open[y as usize * self.width + x as usize]
    }

    /// A character typed (`added`) or taken away at the caret, `at` in DIPs from the frame's
    /// top left: it pushes the liquid out from there, along the way the text goes, and spins
    /// a pair of eddies up beside it, one each way, as a jet does.
    pub fn typed(&mut self, at: (f32, f32), added: bool) {
        if self.width == 0 {
            self.stir(0.15);
            return;
        }
        let (w, h) = (self.width as f32, self.height as f32);
        let at = ((at.0 / self.cell).clamp(0.0, w), (at.1 / self.cell).clamp(0.0, h));
        let half = self.half();
        let force = self.physics.typing.max(0.0);
        if force == 0.0 {
            return;
        }
        let push = TYPE_PUSH * force * half * self.physics.slip.max(0.2);
        let size = half * 0.35;
        // Out from the caret, all round: it thins there and the liquid piles round it.
        self.each_near(at, size, |goo, i, (dx, dy), near| {
            let r = (dx * dx + dy * dy).sqrt().max(0.5);
            goo.flow.0[i] += dx / r * push * near;
            goo.flow.1[i] += dy / r * push * near;
        });
        // A jet along the text, forward as it grows and back as it shrinks.
        let way = if added { 1.0 } else { -1.0 };
        let wobble = (self.uniform() - 0.5) * push;
        self.splat(at, size * 1.3, (way * push * 1.5, wobble));
        let spin = TYPE_SPIN * force * half * (0.7 + 0.6 * self.uniform()) * self.physics.turbulence() / 3.0;
        let off = size * (1.2 + 0.6 * self.uniform());
        self.vortex((at.0, at.1 - off), size, way * spin);
        self.vortex((at.0, at.1 + off), size, -way * spin);
        self.stir(0.2 * force.min(2.0));
    }

    /// Sets how it behaves and looks.
    /// How it behaves and looks now.
    pub fn physics(&self) -> &Physics {
        &self.physics
    }

    pub fn set_physics(&mut self, physics: Physics) {
        if physics == self.physics {
            return;
        }
        let recount = physics.sparkle_count != self.physics.sparkle_count;
        self.physics = physics;
        if recount && self.width > 0 {
            self.place_flakes(true);
        }
        self.make_field();
    }

    /// Stirs it by `amount` (0 to 1), as a push slipping the liquid against its frame.
    pub fn stir(&mut self, amount: f32) {
        self.slip = self.slip.max(self.physics.slip * amount.max(0.0) * 6.0);
    }

    /// A switch to the item whose tab is at `at` (in DIPs from the frame's top left), with its
    /// icon's `colour`: forward (Tab) or back. The liquid sloshes back against the move, eddies
    /// spin up round the tab, and its colour pours in there. The further the tab went, the
    /// harder it all kicks, as swipely's snap follows the dot's acceleration.
    pub fn switch(&mut self, forward: bool, at: (f32, f32), colour: Option<[f32; 3]>) {
        if self.width == 0 {
            self.stir(1.0);
            return;
        }
        let (w, h) = (self.width as f32, self.height as f32);
        let at = ((at.0 / self.cell).clamp(0.0, w), (at.1 / self.cell).clamp(0.0, h));
        let across = self.half() * 2.0;
        let moved = self.tab.map_or(across * 2.0, |was: (f32, f32)| (at.0 - was.0).hypot(at.1 - was.1));
        self.tab = Some(at);
        // A pill's width or so is an ordinary kick; a long jump kicks harder, a tab staying in
        // place (the row scrolled instead) softer.
        let kick = (moved / (across * 2.0)).clamp(0.35, 1.6);
        self.stir(kick.min(1.0));
        let way = if forward { 1.0 } else { -1.0 };
        let size = across * 0.45;
        // The slosh: the liquid lags behind the tab's move.
        self.splat(at, size * 1.6, (-way * SNAP_PUSH * self.fine() * self.physics.slip * kick, 0.0));
        // Two to six eddies round the tab, mostly turning as the slosh does: the liquid drags
        // behind the tab, so it rolls back on itself against the move.
        let count = 2 + (self.uniform() * 4.99) as usize;
        for _ in 0..count {
            let spot = (at.0 + (self.uniform() - 0.5) * size * 5.0, at.1 + (self.uniform() - 0.5) * size * 1.5);
            let turn = if self.uniform() < 0.75 { -way } else { way };
            let strength = SNAP_SPIN * self.fine() * kick * (0.5 + self.uniform()) * self.physics.turbulence() / 3.0;
            let wide = size * (0.5 + 0.5 * self.uniform());
            self.vortex(spot, wide, turn * strength);
        }
        // The item's ink, a touch less saturated (swipely's ink saturation, 93 %), as solid as
        // it is; none: the body's own colour comes back.
        let saturation = self.physics.ink_saturation;
        let dye = match colour {
            Some(c) => {
                let grey = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
                dye_of(c.map(|v| (grey + (v - grey) * saturation).clamp(0.0, 1.0)), 1.0)
            }
            None => dye_of(BODY_DYE, BODY_ALPHA),
        };
        self.pour = Some((at, dye));
        // And the whole goo shakes, swirling all through for a moment, then settles.
        self.shake = (SHAKE_TIME, kick.min(1.2), 0.0);
    }

    /// Keeps it stirred at least at `level` while something goes on, such as an answer being
    /// written.
    pub fn keep_stirred(&mut self, level: f32) {
        self.energy = self.energy.max(level.clamp(0.0, 1.0));
    }

    /// Moves it on by `dt` seconds, in fixed steps.
    pub fn advance(&mut self, dt: f32) {
        // A frame's time is a step's give or take the clock's rounding: that still counts as
        // one step, never none now and two the next frame.
        const SLACK: f32 = 1e-4;
        let mut left = self.left + dt.clamp(0.0, MOST);
        let step = 1.0 / self.physics.rate.clamp(15.0, 480.0);
        let moved = left >= step - SLACK;
        while left >= step - SLACK {
            self.step(step);
            left = (left - step).max(0.0);
        }
        self.left = left;
        if moved {
            self.make_field();
        }
    }

    fn step(&mut self, dt: f32) {
        // Energy: the slip feeds it, and it calms by de/dt = -(a + b e) e, exact over the step.
        let sl = self.slip;
        self.slip *= (-dt / SLIP).exp();
        let q = sl * sl / (sl * sl + 9.0);
        let p = self.physics;
        let (settle, curve) = (p.settle(), p.curve());
        let a = 1.0 / settle;
        let b = (8.0 * curve / settle).max(-0.85 * a);
        let fade = (-a * dt).exp();
        let e = self.energy;
        let decayed = a * e * fade / (a + b * e * (1.0 - fade));
        self.energy = if q > decayed { ease(decayed, q, 0.05, dt) } else { decayed };
        // The drifters wander, wilder while stirred, and bounce off the frame's walls.
        let spread = 0.12 * p.drift() * (1.0 + 6.0 * p.turbulence() * self.energy);
        let keep = (-dt / 1.2).exp();
        let kick = spread * (1.0 - keep * keep).sqrt();
        for i in 0..DRIFTERS {
            let (gx, gy) = (self.gauss(), self.gauss());
            let d = &mut self.drifters[i];
            d.wander = (d.wander.0 * keep + kick * gx, d.wander.1 * keep + kick * gy);
            d.nudge = (ease(d.nudge.0, d.wander.0, 0.15, dt), ease(d.nudge.1, d.wander.1, 0.15, dt));
            // Across the frame in its own sizes, so a wide frame's drift roams its length.
            let mut at = (d.at.0 + d.nudge.0 * 0.08 * dt, d.at.1 + d.nudge.1 * 0.25 * dt);
            for (p, w) in [(&mut at.0, &mut d.wander.0), (&mut at.1, &mut d.wander.1)] {
                if !(0.05..=0.95).contains(p) {
                    *p = p.clamp(0.05, 0.95);
                    *w = -*w;
                }
            }
            d.at = at;
        }
        if self.width == 0 {
            return;
        }
        let (w, h) = (self.width as f32, self.height as f32);
        let fine = self.fine();
        for d in self.drifters {
            let push = (d.nudge.0 * DRIFT_PUSH * fine * dt, d.nudge.1 * DRIFT_PUSH * fine * dt);
            self.splat((d.at.0 * w, d.at.1 * h), DRIFT_SIZE * fine, push);
        }
        self.shake_step(dt);
        self.carry_step(dt);
        if self.carried != (0.0, 0.0) {
            let (cu, cv) = std::mem::take(&mut self.carried);
            for i in 0..self.open.len() {
                if self.open[i] {
                    self.flow.0[i] += cu;
                    self.flow.1[i] += cv;
                }
            }
        }
        self.confine(dt);
        self.flow_step(dt);
        self.surface_step(dt);
        self.dye_step(dt);
        self.flake_step(dt);
        self.steps += 1;
    }

    /// The frame's own motion: its felt place follows where it's shown, critically damped, and
    /// the liquid feels that place's acceleration the other way (a carried glass's liquid
    /// lags as it starts, runs on as it stops, and lies still while it moves steadily), as a
    /// push all through it that the walls and its weight then turn into a slosh.
    fn carry_step(&mut self, dt: f32) {
        let (Some(at), Some((felt, speed))) = (self.place, self.felt) else { return };
        let pull = (at.0 - felt.0, at.1 - felt.1);
        let accel = (FEEL * FEEL * pull.0 - 2.0 * FEEL * speed.0, FEEL * FEEL * pull.1 - 2.0 * FEEL * speed.1);
        let speed = (speed.0 + accel.0 * dt, speed.1 + accel.1 * dt);
        self.felt = Some(((felt.0 + speed.0 * dt, felt.1 + speed.1 * dt), speed));
        let gain = CARRY * self.physics.carry * self.physics.slip.max(0.25) * dt / self.cell;
        let most = MOST_CARRY * self.fine();
        // Limited by its size, softly, never per axis: a diagonal drag pushes diagonally.
        let push = soft_limit((-accel.0 * gain, -accel.1 * gain), most);
        if push.0.hypot(push.1) < 1e-3 {
            return;
        }
        self.carried = (self.carried.0 + push.0, self.carried.1 + push.1);
        self.shed(push);
        // A hard start or stop stirs it up, in half widths a second gained this step.
        let jolt = push.0.hypot(push.1) / dt / self.half();
        self.stir((jolt / 400.0).min(1.0));
    }

    /// Eddies peeling off the walls as the frame drags the liquid along them by `push` (cells
    /// a second, the liquid against the frame): it clings to the wall, so a sheared layer
    /// forms there and rolls up into an eddy turning against the flow past it, as in a shaken
    /// snow globe. Shaken to and fro, eddies of both turns build up all through it.
    fn shed(&mut self, push: (f32, f32)) {
        if self.rim.is_empty() {
            return;
        }
        let half = self.half();
        let gain = SHED * self.physics.turbulence().max(0.2) / 3.0;
        for _ in 0..SHED_EDDIES {
            let pick = (self.uniform() * self.rim.len() as f32) as usize % self.rim.len();
            let (i, n) = self.rim[pick];
            // The flow past the wall, along it.
            let across = push.0 * n.0 + push.1 * n.1;
            let along = (push.0 - across * n.0, push.1 - across * n.1);
            let spin = (along.1 * n.0 - along.0 * n.1) * gain * (0.6 + 0.8 * self.uniform());
            if spin.abs() < 1e-3 {
                continue;
            }
            let size = half * (0.35 + 0.35 * self.uniform());
            let (x, y) = ((i % self.width) as f32 + 0.5, (i / self.width) as f32 + 0.5);
            self.vortex((x + n.0 * size, y + n.1 * size), size, spin);
        }
    }

    /// A switch's shake: the frame jolts to and fro, fading, so the whole liquid sloshes, and
    /// eddies spin up all through it, each its own way.
    fn shake_step(&mut self, dt: f32) {
        let (left, hard, along) = self.shake;
        if left <= 0.0 {
            return;
        }
        let fade = (left / SHAKE_TIME).powi(2);
        let half = self.half();
        let (w, h) = (self.width as f32, self.height as f32);
        let strength = SHAKE_PUSH * self.physics.shake * half * hard * fade;
        // The jolt: side to side, a little up and down, as a shaken glass.
        let jolt = (std::f32::consts::TAU * SHAKE_RATE * along).sin();
        let bob = (std::f32::consts::TAU * SHAKE_RATE * 1.7 * along).cos();
        let (pu, pv) = (strength * jolt * dt * 12.0, 0.4 * strength * bob * dt * 12.0);
        for i in 0..self.open.len() {
            if self.open[i] {
                self.flow.0[i] += pu;
                self.flow.1[i] += pv;
            }
        }
        // Eddies all along it, a couple each step, anywhere in the goo.
        for _ in 0..2 {
            let spot = (self.uniform() * w, self.uniform() * h);
            let turn = if self.uniform() < 0.5 { -1.0 } else { 1.0 };
            let size = half * (0.5 + 0.6 * self.uniform());
            let spin = turn * strength * (0.6 + 0.8 * self.uniform()) * dt * 14.0;
            self.vortex(spot, size, spin);
        }
        self.slip = self.slip.max(self.physics.slip * 6.0 * hard * fade);
        self.shake = (left - dt, hard, along + dt);
    }

    /// Pushes the liquid by `push` (cells a second) round `at`, `size` cells wide.
    fn splat(&mut self, at: (f32, f32), size: f32, push: (f32, f32)) {
        self.each_near(at, size, |goo, i, _, near| {
            goo.flow.0[i] += push.0 * near;
            goo.flow.1[i] += push.1 * near;
        });
    }

    /// Spins the liquid round `at`, `size` cells wide, at `spin` cells a second at its middle;
    /// plus is clockwise on screen.
    fn vortex(&mut self, at: (f32, f32), size: f32, spin: f32) {
        self.each_near(at, size, |goo, i, (dx, dy), near| {
            let r = (dx * dx + dy * dy).sqrt().max(0.5);
            let speed = spin * near * (r / size).min(1.0);
            goo.flow.0[i] += -dy / r * speed;
            goo.flow.1[i] += dx / r * speed;
        });
    }

    /// Runs `with` on every cell round `at`, with how far off it is and how near (1 at the
    /// middle, a Gaussian `size` cells wide).
    fn each_near(&mut self, at: (f32, f32), size: f32, mut with: impl FnMut(&mut Self, usize, (f32, f32), f32)) {
        let (w, h) = (self.width as isize, self.height as isize);
        let reach = (size * 2.5) as isize + 1;
        for y in (at.1 as isize - reach).max(0)..(at.1 as isize + reach + 1).min(h) {
            for x in (at.0 as isize - reach).max(0)..(at.0 as isize + reach + 1).min(w) {
                let (dx, dy) = (x as f32 + 0.5 - at.0, y as f32 + 0.5 - at.1);
                let near = (-(dx * dx + dy * dy) / (2.0 * size * size)).exp();
                let i = (y * w + x) as usize;
                if self.open[i] {
                    with(self, i, (dx, dy), near);
                }
            }
        }
    }

    /// Keeps eddies tight: pushes the liquid round where it already turns (vorticity
    /// confinement), harder the wilder it is.
    fn confine(&mut self, dt: f32) {
        let (w, h) = (self.width, self.height);
        if w < 3 || h < 3 {
            return;
        }
        let (u, v) = (&self.flow.0, &self.flow.1);
        let at = |x: usize, y: usize| y * w + x;
        let fine = self.fine();
        let curl = &mut self.spare.2;
        for y in 0..h {
            for x in 0..w {
                let dv = v[at((x + 1).min(w - 1), y)] - v[at(x.saturating_sub(1), y)];
                let du = u[at(x, (y + 1).min(h - 1))] - u[at(x, y.saturating_sub(1))];
                curl[at(x, y)] = 0.5 * (dv - du);
            }
        }
        let eps = CONFINE * fine * (1.0 + 2.5 * self.physics.turbulence()) / 3.0;
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let gx = curl[at(x + 1, y)].abs() - curl[at(x - 1, y)].abs();
                let gy = curl[at(x, y + 1)].abs() - curl[at(x, y - 1)].abs();
                let length = (gx * gx + gy * gy).sqrt() + 1e-5;
                let (nx, ny) = (gx / length, gy / length);
                let c = curl[at(x, y)];
                self.flow.0[at(x, y)] += eps * ny * c * dt * 10.0;
                self.flow.1[at(x, y)] -= eps * nx * c * dt * 10.0;
            }
        }
    }

    /// The neighbour of cell `i` (at `x`, `y`) one step `(dx, dy)` away, or `i` itself where that
    /// is a wall or past the grid.
    fn beside(&self, x: usize, y: usize, (dx, dy): (isize, isize)) -> Option<usize> {
        let (nx, ny) = (x as isize + dx, y as isize + dy);
        if nx < 0 || ny < 0 || nx >= self.width as isize || ny >= self.height as isize {
            return None;
        }
        let j = ny as usize * self.width + nx as usize;
        self.open[j].then_some(j)
    }

    /// The flow carries itself along, slows by its thickness, and is kept from piling up, all
    /// inside the goo's walls.
    fn flow_step(&mut self, dt: f32) {
        self.carry_flow(dt);
        std::mem::swap(&mut self.flow.0, &mut self.spare.0);
        std::mem::swap(&mut self.flow.1, &mut self.spare.1);
        self.walls();
        if self.physics.compress > 0.0 {
            self.damp(SQUEEZE_DAMP * self.physics.compress.clamp(0.0, 1.0));
            self.walls();
        }
        self.weigh(dt);
        self.walls();
        self.find_pressure();
        self.take_pressure(dt);
        self.walls();
        self.pile(dt);
    }

    /// The flow carried along itself into `spare`, slowed by the liquid's thickness, kept under
    /// the fastest it goes, and held along the walls.
    fn carry_flow(&mut self, dt: f32) {
        let (w, h) = (self.width, self.height);
        // Calmer liquid is thinner and keeps going; stirred, it thickens and stops sooner.
        let slow = (-dt * (1.0 + 8.0 * self.physics.curve() * self.energy).max(0.15) / self.physics.settle()).exp();
        let grip = (-dt * GRIP).exp();
        let fastest = FASTEST * self.fine();
        // Carried along itself, as swipely's `advect` (MacCormack): each cell takes what
        // flowed to it from where it came, which alone blurs every eddy a little each step;
        // so that is carried back again and half of what the round trip lost is put back,
        // kept between the least and most of the four cells it came from, and never with
        // more energy than it had.
        let (u, v) = (&self.flow.0, &self.flow.1);
        let open = &self.open;
        let back = |of: &[f32], i: usize, sign: f32| {
            let (x, y) = ((i % w) as f32 - sign * u[i] * dt, (i / w) as f32 - sign * v[i] * dt);
            sample(of, w, h, x, y)
        };
        use rayon::prelude::*;
        let there = |of: &[f32]| -> Vec<f32> {
            (0..w * h).into_par_iter().with_min_len(512).map(|i| if open[i] { back(of, i, 1.0) } else { 0.0 }).collect()
        };
        let (u1, v1) = (there(u), there(v));
        let again = |of: &[f32]| -> Vec<f32> {
            (0..w * h)
                .into_par_iter()
                .with_min_len(512)
                .map(|i| if open[i] { back(of, i, -1.0) } else { 0.0 })
                .collect()
        };
        let (u2, v2) = (again(&u1), again(&v1));
        let bounds = |of: &[f32], i: usize| {
            let (x, y) = ((i % w) as f32 - u[i] * dt, (i / w) as f32 - v[i] * dt);
            let (x, y) = (x.clamp(0.0, (w - 1) as f32), y.clamp(0.0, (h - 1) as f32));
            let (gx, gy) = (x as usize, y as usize);
            let (nx, ny) = ((gx + 1).min(w - 1), (gy + 1).min(h - 1));
            let four = [of[gy * w + gx], of[gy * w + nx], of[ny * w + gx], of[ny * w + nx]];
            four.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &c| (lo.min(c), hi.max(c)))
        };
        let (nu, nv) = (&mut self.spare.0, &mut self.spare.1);
        let (before, after) = nu
            .par_iter_mut()
            .zip(nv.par_iter_mut())
            .enumerate()
            .with_min_len(512)
            .map(|(i, (nu, nv))| {
                if !open[i] {
                    (*nu, *nv) = (0.0, 0.0);
                    return (0.0, 0.0);
                }
                let (lu, hu) = bounds(u, i);
                let (lv, hv) = bounds(v, i);
                let cu = (u1[i] + 0.5 * (u[i] - u2[i])).clamp(lu, hu);
                let cv = (v1[i] + 0.5 * (v[i] - v2[i])).clamp(lv, hv);
                (*nu, *nv) = (cu, cv);
                (u1[i] * u1[i] + v1[i] * v1[i], cu * cu + cv * cv)
            })
            .reduce(|| (0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
        let scale = if after > before && after > 0.0 { (before / after).sqrt() } else { 1.0 };
        for i in 0..w * h {
            if !open[i] {
                continue;
            }
            let flow = (nu[i] * scale * slow, nv[i] * scale * slow);
            (nu[i], nv[i]) = limit(flow, fastest);
        }
        // The wall's hold (swipely's `grip`): next to it the flow along it dies off; the
        // flow toward and from it is left to the pressure.
        for &(i, n) in &self.rim {
            let across = nu[i] * n.0 + nv[i] * n.1;
            let along = (nu[i] - across * n.0, nv[i] - across * n.1);
            (nu[i], nv[i]) = (across * n.0 + along.0 * grip, across * n.1 + along.1 * grip);
        }
    }

    /// The liquid's weight in the flow.
    fn weigh(&mut self, dt: f32) {
        let (w, h) = (self.width, self.height);
        let near = &self.near;
        // Its weight: deeper liquid pushes out toward shallower (swipely's `weigh`), stiffer
        // the further from even it is, so it never thins through or piles past its walls.
        // A stiff liquid (compressibility 0) pushes back three times as hard, as swipely's.
        let speed = self.half() / WAVE * (3.0 - 2.0 * self.physics.compress).sqrt();
        for i in 0..w * h {
            if !self.open[i] {
                continue;
            }
            let n = near[i];
            let d = &self.depth;
            let off = d[i] - 1.0;
            let stiff = (speed * speed * (1.0 + 3.0 * off * off) * dt).min(0.25 / dt);
            self.flow.0[i] -= 0.5 * (d[n[1]] - d[n[0]]) * stiff;
            self.flow.1[i] -= 0.5 * (d[n[3]] - d[n[2]]) * stiff;
        }
    }

    /// Solves for the pressure that makes the flow free of divergence.
    fn find_pressure(&mut self) {
        let (w, h) = (self.width, self.height);
        let near = &self.near;
        // Pressure: the flow made free of divergence, from where it was last step. A wall has no
        // flow, and the pressure against it is the liquid's own beside it.
        let (u, v) = (&self.flow.0, &self.flow.1);
        let across = (2.0 * self.half()).max(4.0);
        let div = &mut self.spare.2;
        for i in 0..w * h {
            if !self.open[i] {
                div[i] = 0.0;
                continue;
            }
            let n = near[i];
            let flow = |j: usize, of: &Vec<f32>| if j == i { 0.0 } else { of[j] };
            div[i] = -0.5 * (flow(n[1], u) - flow(n[0], u) + flow(n[3], v) - flow(n[2], v));
        }
        // As many rounds as the pressure needs to cross the liquid, and the over-relaxation that
        // settles it fastest at that size, as swipely's (its grid is three of its dots across).
        // Red then black, as a chessboard: each cell's neighbours are all the other colour, so a
        // colour's rows all go at once, on every core.
        let rounds = ((14.0 * 3.0 * across / 40.0).round() as usize).clamp(8, 80);
        let omega = 2.0 / (1.0 + (std::f32::consts::PI / (0.6 * across)).sin());
        let p = SharedSlice(self.pressure.as_mut_ptr(), self.pressure.len());
        let (open, div) = (&self.open, &*div);
        use rayon::prelude::*;
        for _ in 0..rounds {
            for colour in 0..2 {
                (0..h).into_par_iter().with_min_len(4).for_each(|y| {
                    let p = &p;
                    for x in ((y + colour) % 2..w).step_by(2) {
                        let i = y * w + x;
                        if !open[i] {
                            continue;
                        }
                        let n = near[i];
                        // SAFETY: this colour's cells are written only here, each by one row's
                        // task, and read only their neighbours, all the other colour, which no
                        // task writes now (a wall's neighbour is the cell itself).
                        unsafe {
                            let around = p.get(n[0]) + p.get(n[1]) + p.get(n[2]) + p.get(n[3]);
                            let next = (div[i] + around) / 4.0;
                            let here = p.get(i);
                            p.set(i, here + omega * (next - here));
                        }
                    }
                });
            }
        }
    }

    /// Takes the pressure's push out of the flow: all of it for the flakes' still flow, part of
    /// it for the liquid, which gives a little.
    fn take_pressure(&mut self, dt: f32) {
        let near = &self.near;
        let p = &mut self.pressure;
        // The liquid gives a little (swipely's compress at 1): a step takes only part of the
        // squeeze out of the flow, and what's left thins it where it spreads and piles it where
        // it meets. The flakes ride the flow with all of it taken out.
        let soft = self.physics.compress;
        let take = if soft <= 0.0 { 1.0 } else { 1.0 - (-0.5 * dt / (SQUEEZE * soft)).exp() };
        for (i, n) in near.iter().enumerate() {
            if !self.open[i] {
                (self.still.0[i], self.still.1[i]) = (0.0, 0.0);
                continue;
            }
            let (gx, gy) = (0.5 * (p[n[1]] - p[n[0]]), 0.5 * (p[n[3]] - p[n[2]]));
            self.still.0[i] = self.flow.0[i] - gx;
            self.still.1[i] = self.flow.1[i] - gy;
            self.flow.0[i] -= take * gx;
            self.flow.1[i] -= take * gy;
        }
    }

    /// The depth rides the flow, thinning where it spreads and piling where it meets
    /// (swipely's `pile`), kept between its shallowest and deepest and as much liquid as ever.
    fn pile(&mut self, dt: f32) {
        let (w, h) = (self.width, self.height);
        let (u, v) = (&self.flow.0, &self.flow.1);
        let out = &mut self.spare.0;
        let mut sum = 0.0;
        let mut count = 0;
        for i in 0..w * h {
            if !self.open[i] {
                out[i] = 1.0;
                continue;
            }
            let n = self.near[i];
            let flow = |j: usize, of: &Vec<f32>| if j == i { 0.0 } else { of[j] };
            let div = 0.5 * (flow(n[1], u) - flow(n[0], u) + flow(n[3], v) - flow(n[2], v));
            let (x, y) = ((i % w) as f32 - u[i] * dt, (i / w) as f32 - v[i] * dt);
            let there = sample(&self.depth, w, h, x, y);
            let d = (there * (1.0 - div * dt)).clamp(SHALLOWEST, DEEPEST);
            out[i] = d;
            sum += d;
            count += 1;
        }
        let even = if count > 0 && sum > 0.0 { count as f32 / sum } else { 1.0 };
        for ((d, &o), &open) in self.depth.iter_mut().zip(out.iter()).zip(&self.open) {
            *d = if open { (o * even).clamp(SHALLOWEST, DEEPEST) } else { 1.0 };
        }
    }

    /// The liquid's own surface (swipely's `height`): raised where the water is deeper, dipped
    /// in its eddies (a whirlpool's hollow) and where it streams fast (its pressure drops),
    /// smoothed over its neighbours and eased over a few frames.
    fn surface_step(&mut self, dt: f32) {
        let (w, h) = (self.width, self.height);
        let half = self.half();
        let (u, v) = (&self.flow.0, &self.flow.1);
        let target = &mut self.spare.0;
        for i in 0..w * h {
            if !self.open[i] {
                target[i] = 0.0;
                continue;
            }
            let (x, y) = (i % w, i / w);
            let at = |x: usize, y: usize| y * w + x;
            let (l, r) = (at(x.saturating_sub(1), y), at((x + 1).min(w - 1), y));
            let (t, b) = (at(x, y.saturating_sub(1)), at(x, (y + 1).min(h - 1)));
            let curl = 0.5 * ((v[r] - v[l]) - (u[b] - u[t]));
            let swirl = -(curl.abs() / 12.0).min(1.0) * 0.5;
            let fast = -((u[i] * u[i] + v[i] * v[i]) / (half * half) / 4.0).min(1.0) * 0.2;
            target[i] = (self.depth[i] - 1.0) * 0.6 + swirl + fast;
        }
        let ease = (dt * 10.0).min(1.0);
        for i in 0..w * h {
            if !self.open[i] {
                self.surface[i] -= self.surface[i] * ease;
                continue;
            }
            let (mut sum, mut weight) = (self.spare.0[i] * 2.0, 2.0);
            for j in self.near[i] {
                if j != i {
                    sum += self.spare.0[j];
                    weight += 1.0;
                }
            }
            self.surface[i] += (sum / weight - self.surface[i]) * ease;
        }
    }

    /// No flow into the goo's walls.
    fn walls(&mut self) {
        let (u, v) = (&mut self.flow.0, &mut self.flow.1);
        for (i, n) in self.near.iter().enumerate() {
            if !self.open[i] {
                continue;
            }
            if n[0] == i {
                u[i] = u[i].max(0.0);
            }
            if n[1] == i {
                u[i] = u[i].min(0.0);
            }
            if n[2] == i {
                v[i] = v[i].max(0.0);
            }
            if n[3] == i {
                v[i] = v[i].min(0.0);
            }
        }
    }

    /// The goo's half width, in cells: what swipely measures in (its radius).
    fn half(&self) -> f32 {
        (self.physics.ripple / self.cell).min(self.half_cells).max(1.0)
    }

    /// How many of its cells one of the cells its forces were tuned on (`CELL` DIPs) makes:
    /// a push or a speed in cells is that many times as many of a finer grid's, so the liquid
    /// moves the same at any detail.
    fn fine(&self) -> f32 {
        CELL / self.cell.max(0.1)
    }

    /// The dye, as swipely's: ink pouring in at the tab, exchanging the water there until it's
    /// all that dye; carried by the flow, sharply, so it marbles in streaks; spreading by its
    /// diffusivity; and nothing else takes it away. Each part is an amount, so dyes mix as dyes
    /// do: their absorbances add.
    fn dye_step(&mut self, dt: f32) {
        let (w, h) = (self.width, self.height);
        let half = self.half();
        if let Some((at, dye)) = self.pour {
            let rate = dt * POUR * self.physics.ink_pour;
            let reach = POUR_REACH * half;
            self.each_near(at, reach, |goo, i, (dx, dy), _| {
                let s = 1.0 - (dx * dx + dy * dy) / (reach * reach);
                if s > 0.0 {
                    let k = 1.0 - (-rate * s * s).exp();
                    for (c, t) in goo.dye[i].iter_mut().zip(dye) {
                        *c += (t - *c) * k;
                    }
                }
            });
        }
        // Carried there and back, the error taken off, kept between its neighbours
        // (MacCormack), so it stays sharp.
        let (u, v) = (&self.flow.0, &self.flow.1);
        let back = |x: usize, y: usize, by: f32| {
            let i = y * w + x;
            (x as f32 - u[i] * dt * by, y as f32 - v[i] * dt * by)
        };
        let near = &self.near;
        let out = &mut self.spare_dye;
        let dye = &self.dye;
        use rayon::prelude::*;
        out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, cell) in row.iter_mut().enumerate() {
                let i = y * w + x;
                let (bx, by) = back(x, y, 1.0);
                let there: [f32; 4] = std::array::from_fn(|c| sample_dye(dye, c, w, h, bx, by));
                // And forward again from there: what it comes back as is the error.
                let (fx, fy) = (bx + sample(u, w, h, bx, by) * dt, by + sample(v, w, h, bx, by) * dt);
                let (gx, gy) =
                    (fx.round().clamp(0.0, (w - 1) as f32) as usize, fy.round().clamp(0.0, (h - 1) as f32) as usize);
                let (lx, ly) =
                    (bx.floor().clamp(0.0, (w - 1) as f32) as usize, by.floor().clamp(0.0, (h - 1) as f32) as usize);
                let corners = [
                    (lx, ly),
                    ((lx + 1).min(w - 1), ly),
                    (lx, (ly + 1).min(h - 1)),
                    ((lx + 1).min(w - 1), (ly + 1).min(h - 1)),
                ];
                let _ = (gx, gy);
                *cell = std::array::from_fn(|c| {
                    let again = sample_dye(dye, c, w, h, fx, fy);
                    let fixed = there[c] + 0.5 * (dye[i][c] - again);
                    let (lo, hi) = corners
                        .iter()
                        .map(|&(x, y)| dye[y * w + x][c])
                        .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
                    fixed.clamp(lo, hi)
                });
            }
        });
        // Spreads, solved implicitly (steady at any step), keeping how much there is.
        let blur = DIFFUSION * self.physics.ink_spread * half * half * dt;
        // Red then black, as the pressure is, on every core; from the dye as carried (swipely's
        // sweeps start there too): started from where it was before, the few sweeps would
        // leave the two colours apart, a chequered edge on everything that moves.
        self.dye.copy_from_slice(out);
        let dye = SharedSlice(self.dye.as_mut_ptr(), self.dye.len());
        let out = &*out;
        for _ in 0..3 {
            for colour in 0..2 {
                (0..h).into_par_iter().with_min_len(4).for_each(|y| {
                    let dye = &dye;
                    for x in ((y + colour) % 2..w).step_by(2) {
                        let i = y * w + x;
                        let around = near[i];
                        // SAFETY: as the pressure's rounds: this colour's cells are written
                        // only here, one row's task each, and read only the other colour's.
                        unsafe {
                            let sum = around.iter().fold([0.0f32; 4], |mut sum, &j| {
                                let d = dye.get(j);
                                for c in 0..4 {
                                    sum[c] += d[c];
                                }
                                sum
                            });
                            dye.set(
                                i,
                                std::array::from_fn(|c| ((out[i][c] + blur * sum[c]) / (1.0 + 4.0 * blur)).max(0.0)),
                            );
                        }
                    }
                });
            }
        }
    }

    /// The flakes ride the flow, midpoint by midpoint, and tumble faster where it's quick.
    fn flake_step(&mut self, dt: f32) {
        let (w, h) = (self.width, self.height);
        let half = self.half();
        let (u, v) = (&self.still.0, &self.still.1);
        let open = &self.open;
        let at = |p: (f32, f32)| (sample(u, w, h, p.0 - 0.5, p.1 - 0.5), sample(v, w, h, p.0 - 0.5, p.1 - 0.5));
        let edge = 0.3;
        for flake in &mut self.flakes {
            let (u0, v0) = at(flake.at);
            let (u1, v1) = at((flake.at.0 + u0 * dt * 0.5, flake.at.1 + v0 * dt * 0.5));
            let to = (
                (flake.at.0 + u1 * dt).clamp(edge, w as f32 - edge),
                (flake.at.1 + v1 * dt).clamp(edge, h as f32 - edge),
            );
            // Held in by the goo's walls: it slides along one rather than into it.
            let open = |p: (f32, f32)| open[p.1 as usize * w + p.0 as usize];
            flake.at = if open(to) {
                to
            } else if open((to.0, flake.at.1)) {
                (to.0, flake.at.1)
            } else if open((flake.at.0, to.1)) {
                (flake.at.0, to.1)
            } else {
                flake.at
            };
            let speed = (u1 * u1 + v1 * v1).sqrt() / (FAST * half);
            flake.phase = (flake.phase
                + flake.rate * dt * 1.5 * (speed / (speed + 0.003) * 0.3 + (speed / 2.0).min(1.0)))
            .rem_euclid(std::f32::consts::TAU);
        }
    }

    /// How the liquid pushes its body back: see `Field::push`.
    fn push(&self) -> (f32, f32) {
        let (u, v) = (&self.flow.0, &self.flow.1);
        let half = self.half().max(1.0);
        let (mut sum, mut count) = (0.0, 0);
        for (i, &open) in self.open.iter().enumerate() {
            if open {
                sum += u[i];
                count += 1;
            }
        }
        let along = if count > 0 { sum / count as f32 / half } else { 0.0 };
        // Out through the wall, by which way the wall faces: its ends count one way, its top
        // and bottom the other (swipely's two lobes along the path).
        let mut flat = 0.0;
        for &(i, n) in &self.rim {
            let out = -(u[i] * n.0 + v[i] * n.1);
            flat += out * (n.0 * n.0 - n.1 * n.1);
        }
        let flat = if self.rim.is_empty() { 0.0 } else { 2.0 * flat / self.rim.len() as f32 / half };
        (along, flat)
    }

    /// A liquid soft to squeezing rubs its squeeze away where it's sharpest (swipely's `damp`,
    /// its bulk viscosity): how the flow gathers and parts between one cell and the next, which
    /// carrying it steepens into fronts a cell wide that the pressure can't see, is smoothed
    /// out, `k` of it a step. It only ever takes speed away, and none of its swirl.
    fn damp(&mut self, k: f32) {
        let (w, h) = (self.width, self.height);
        if w < 2 || h < 2 {
            return;
        }
        let open = &self.open;
        let (u, v) = (&mut self.flow.0, &mut self.flow.1);
        // How the flow gathers at each corner between four cells of liquid.
        let div = &mut self.spare.2;
        div.iter_mut().for_each(|d| *d = 0.0);
        for y in 0..h - 1 {
            for x in 0..w - 1 {
                let c = y * w + x;
                if open[c] && open[c + 1] && open[c + w] && open[c + w + 1] {
                    div[c] =
                        (u[c + 1] + u[c + w + 1]) - (u[c] + u[c + w]) + (v[c + w] + v[c + w + 1]) - (v[c] + v[c + 1]);
                }
            }
        }
        let q = 0.25 * k;
        for y in 1..h {
            for x in 1..w {
                let c = y * w + x;
                if !open[c] {
                    continue;
                }
                u[c] += q * ((div[c - w] + div[c]) - (div[c - w - 1] + div[c - 1]));
                v[c] += q * ((div[c - 1] + div[c]) - (div[c - w - 1] + div[c - w]));
            }
        }
    }

    /// Makes the field the goo is drawn from: each cell's colour, depth, slope and stir, and
    /// each flake's glint.
    fn make_field(&mut self) {
        let (w, h) = (self.width, self.height);
        let cells = self.field_cells();
        let tilts = self.skin_tilts(&cells);
        let cells = self.soften_stir(&cells, &tilts);
        let flakes = self.glints();
        let (u, v) = (&self.flow.0, &self.flow.1);
        self.field = Arc::new(Field {
            width: w,
            height: h,
            cells,
            flakes,
            step: self.steps,
            physics: self.physics,
            cell: self.cell,
            half: self.half_cells.max(1.0),
            quick: u.iter().zip(v).map(|(u, v)| u * u + v * v).fold(0.0, f32::max).sqrt() * self.cell,
            push: self.push(),
            maps: None,
            churn: [0.0; 5],
        });
    }

    /// Each cell's colour, how solid, its depth, the surface's slope and how stirred, as
    /// swipely's.
    fn field_cells(&self) -> Vec<Cell> {
        let (w, h) = (self.width, self.height);
        let half = self.half();
        let at = |x: usize, y: usize| y * w + x;
        let (u, v) = (&self.flow.0, &self.flow.1);
        use rayon::prelude::*;
        (0..w * h)
            .into_par_iter()
            .with_min_len(256)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let d = self.dye[i];
                // As swipely's `dyeAt`: the colour the absorbances leave, and how solid.
                let (colour, amount) = if d[3] > 0.0005 {
                    let lin = [(-d[0] / d[3]).exp(), (-d[1] / d[3]).exp(), (-d[2] / d[3]).exp()];
                    (lin.map(|c| c.powf(1.0 / 2.2)), ((1.0 - (-d[3]).exp()) / solid_share()).clamp(0.0, 1.0))
                } else {
                    (BODY_DYE, 0.0)
                };
                // Shear (how the flow changes across, a second) and speed (half widths a second),
                // as swipely's `flowStirAt`.
                let (l, r) = (at(x.saturating_sub(1), y), at((x + 1).min(w - 1), y));
                let (t, b) = (at(x, y.saturating_sub(1)), at(x, (y + 1).min(h - 1)));
                let (ux, vx) = ((u[r] - u[l]) * 0.5, (v[r] - v[l]) * 0.5);
                let (uy, vy) = ((u[b] - u[t]) * 0.5, (v[b] - v[t]) * 0.5);
                let shear = (ux * ux + vx * vx + uy * uy + vy * vy).sqrt();
                let speed = (u[i] * u[i] + v[i] * v[i]).sqrt() / half;
                // The surface's slope, a half width across (a wall's side as flat as the liquid by
                // it), at swipely's strength and kept within its range.
                let high = |d: (isize, isize)| self.beside(x, y, d).map_or(self.surface[i], |j| self.surface[j]);
                let slope = |a: f32, b: f32| (b - a) * 0.5 * half * SLOPE;
                let tilt = if self.open[i] {
                    let tilt = (slope(high((-1, 0)), high((1, 0))), slope(high((0, -1)), high((0, 1))));
                    limit(tilt, MOST_SLOPE)
                } else {
                    (0.0, 0.0)
                };
                Cell { colour, amount, depth: self.depth[i], tilt, stir: 0.75 * shear / SHEAR + 0.25 * speed / FAST }
            })
            .collect()
    }

    /// The skin's slope over each cell.
    fn skin_tilts(&self, cells: &[Cell]) -> Vec<(f32, f32)> {
        let (w, h) = (self.width, self.height);
        let half = self.half();
        use rayon::prelude::*;
        // The skin is a membrane over that surface (swipely's skin tightness, 50 %): it takes up
        // the slope averaged over its screening length, a quarter of a half width each way, and
        // of that the share its widest swell keeps.
        let reach = SKIN_REACH * half;
        let keep = 0.2 / (1.0 + (SKIN_REACH * std::f32::consts::PI).powi(2));
        (0..w * h)
            .into_par_iter()
            .with_min_len(256)
            .map(|i| {
                let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
                let grid = |x: f32, y: f32| {
                    let (gx, gy) = (x.clamp(0.0, w as f32 - 0.01) as usize, y.clamp(0.0, h as f32 - 0.01) as usize);
                    cells[gy * w + gx].tilt
                };
                let taps = [(0.0, 0.0), (reach, 0.0), (-reach, 0.0), (0.0, reach), (0.0, -reach)];
                let sum = taps.iter().fold((0.0, 0.0), |sum: (f32, f32), &(dx, dy)| {
                    let t = grid(x + dx, y + dy);
                    (sum.0 + t.0, sum.1 + t.1)
                });
                (sum.0 * keep, sum.1 * keep)
            })
            .collect()
    }

    /// Each cell with its stir softened over the cells round it and its skin's slope.
    fn soften_stir(&self, cells: &[Cell], tilts: &[(f32, f32)]) -> Vec<Cell> {
        let (w, h) = (self.width, self.height);
        use rayon::prelude::*;
        // The stir softened over the cells round each (swipely samples it in six taps a cell
        // out), so no single cell stands out as a block.
        (0..w * h)
            .into_par_iter()
            .with_min_len(256)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let mut sum = 0.0;
                let mut weight = 0.0;
                for dy in -1isize..=1 {
                    for dx in -1isize..=1 {
                        let (nx, ny) = (x as isize + dx, y as isize + dy);
                        if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                            continue;
                        }
                        // The cell itself counts most, the four beside it half as much and the
                        // corners a quarter.
                        let k = match (dx, dy) {
                            (0, 0) => 4.0,
                            (0, _) | (_, 0) => 2.0,
                            _ => 1.0,
                        };
                        sum += cells[ny as usize * w + nx as usize].stir * k;
                        weight += k;
                    }
                }
                Cell { stir: sum / weight, tilt: tilts[i], ..cells[i] }
            })
            .collect()
    }

    /// Each flake's place and how bright its glint is now.
    fn glints(&self) -> Vec<(f32, f32, f32)> {
        self.flakes
            .iter()
            .map(|f| {
                // A tiny flat mirror, rocked by the liquid about its own axis as far from flat as
                // Twinkle says (swipely's `bin`): how near its face is to the one that mirrors
                // the light to the eye, as a lobe as sharp as the flake is glossy, 1 at the full
                // flash.
                let tilt = self.physics.twinkle * std::f32::consts::FRAC_PI_2 * f.phase.sin();
                let (st, ct) = tilt.sin_cos();
                let (sa, ca) = f.facing.0.sin_cos();
                let nh = (st * ca * GLINT_HALF.0 + st * sa * GLINT_HALF.1 + ct * GLINT_HALF.2).max(0.0);
                let q = nh * nh * (GLINT_A2 - 1.0) + 1.0;
                let lobe = GLINT_A2 * GLINT_A2 / q.max(1e-4);
                (f.at.0, f.at.1, (lobe * lobe).min(1.0))
            })
            .collect()
    }

    /// A random number from 0 to 1, from a xorshift.
    fn uniform(&mut self) -> f32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        ((self.random >> 40) as f32 + 0.5) / (1u64 << 24) as f32
    }

    /// A normal random number, by Box-Muller.
    fn gauss(&mut self) -> f32 {
        let (u, v) = (self.uniform(), self.uniform());
        (-2.0 * u.ln()).sqrt() * (std::f32::consts::TAU * v).cos()
    }

    /// How stirred it is, 0 to 1.
    pub fn energy(&self) -> f32 {
        self.energy
    }

    /// The liquid as the frame draws it.
    pub fn field(&self) -> Arc<Field> {
        self.field.clone()
    }
}

/// Whether `p` is inside `polygon` (even-odd).
/// A slice chessboard rounds write from many threads at once, each cell by one.
struct SharedSlice<T>(*mut T, usize);

// SAFETY: only used where each element is written by one thread and read by none meanwhile
// (see the pressure rounds).
unsafe impl<T> Sync for SharedSlice<T> {}

impl<T: Copy> SharedSlice<T> {
    /// # Safety
    /// `i` is in the slice, and no thread writes it now.
    unsafe fn get(&self, i: usize) -> T {
        debug_assert!(i < self.1);
        unsafe { *self.0.add(i) }
    }

    /// # Safety
    /// `i` is in the slice, and only this thread reads or writes it now.
    unsafe fn set(&self, i: usize, v: T) {
        debug_assert!(i < self.1);
        unsafe { *self.0.add(i) = v }
    }
}

fn inside(polygon: &[(f32, f32)], p: (f32, f32)) -> bool {
    let mut inside = false;
    let mut j = polygon.len().wrapping_sub(1);
    for i in 0..polygon.len() {
        let (a, b) = (polygon[i], polygon[j]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// What share of the light solid water stops (swipely's `SOLID_SHARE`).
fn solid_share() -> f32 {
    1.0 - (-SOLID).exp()
}

/// A colour (sRGB) as dye `alpha` solid: its amount, then that times its absorbance in red,
/// green and blue, last the amount (swipely's `dyeOf`).
/// A move of the liquid from the grid it was on to a new one: the old box's top left `was`
/// (DIPs), cell size `old` (DIPs) and `ow` by `oh` cells; the new box's `at`, `cell` and `w` by `h`.
#[derive(Clone, Copy, Debug)]
struct Regrid {
    was: (f32, f32),
    old: f32,
    ow: usize,
    oh: usize,
    at: (f32, f32),
    cell: f32,
    w: usize,
    h: usize,
}

impl Regrid {
    /// Where the new grid's spot `(x, y)` (cells) was on the old grid: the same spot on screen.
    fn to_old(self, x: f32, y: f32) -> (f32, f32) {
        ((x * self.cell + self.at.0 - self.was.0) / self.old, (y * self.cell + self.at.1 - self.was.1) / self.old)
    }

    /// Where the old grid's spot `p` (cells) is on the new grid.
    fn to_new(self, p: (f32, f32)) -> (f32, f32) {
        ((p.0 * self.old + self.was.0 - self.at.0) / self.cell, (p.1 * self.old + self.was.1 - self.at.1) / self.cell)
    }

    /// Whether the old grid's spot `p` (cells) is on it.
    fn on_old(&self, p: (f32, f32)) -> bool {
        p.0 >= 0.0 && p.1 >= 0.0 && p.0 < self.ow as f32 && p.1 < self.oh as f32
    }
}

/// The liquid's fields on a grid it moves to.
struct Fields {
    flow: (Vec<f32>, Vec<f32>),
    pressure: Vec<f32>,
    depth: Vec<f32>,
    dye: Vec<[f32; 4]>,
}

/// What piles past the deepest the liquid gets runs on in, toward the middle of the `w` by `h`
/// grid, until none is over; then every cell is kept to the deepest.
fn spill_over(depth: &mut [f32], w: usize, h: usize) {
    for _ in 0..w.max(h) {
        let mut over = false;
        for i in 0..w * h {
            let extra = depth[i] - DEEPEST;
            if extra <= 0.0 {
                continue;
            }
            over = true;
            let j = toward_middle(i, w, h);
            if j == i {
                continue;
            }
            depth[i] = DEEPEST;
            depth[j] += extra;
        }
        if !over {
            break;
        }
    }
    for d in depth {
        *d = d.min(DEEPEST);
    }
}

/// The cell beside cell `i` of a `w` by `h` grid that is one step nearer its middle, across or
/// down, whichever way is further off; `i` itself where the grid ends.
fn toward_middle(i: usize, w: usize, h: usize) -> usize {
    let (x, y) = (i % w, i / w);
    let (dx, dy) = ((w as f32 / 2.0 - x as f32), (h as f32 / 2.0 - y as f32));
    let step = |d: f32, at: usize, last: usize| if d > 0.0 { (at + 1).min(last) } else { at.saturating_sub(1) };
    if dx.abs() * h as f32 >= dy.abs() * w as f32 { y * w + step(dx, x, w - 1) } else { step(dy, y, h - 1) * w + x }
}

fn dye_of(colour: [f32; 3], alpha: f32) -> [f32; 4] {
    let q = -(1.0 - alpha.clamp(0.0, 1.0) * solid_share()).ln();
    let absorb = |c: f32| -c.clamp(0.0, 1.0).powf(2.2).max(DARKEST).ln();
    [q * absorb(colour[0]), q * absorb(colour[1]), q * absorb(colour[2]), q]
}

/// `values` at `x`, `y` (cell centres at whole numbers), blended, held inside the grid.
fn sample(values: &[f32], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (gx, gy) = (x as usize, y as usize);
    let (nx, ny) = ((gx + 1).min(w - 1), (gy + 1).min(h - 1));
    let (tx, ty) = (x - gx as f32, y - gy as f32);
    let at = |x: usize, y: usize| values[y * w + x];
    let top = at(gx, gy) + (at(nx, gy) - at(gx, gy)) * tx;
    let bottom = at(gx, ny) + (at(nx, ny) - at(gx, ny)) * tx;
    top + (bottom - top) * ty
}

/// The same for one part `c` of the dye.
fn sample_dye(values: &[[f32; 4]], c: usize, w: usize, h: usize, x: f32, y: f32) -> f32 {
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (gx, gy) = (x as usize, y as usize);
    let (nx, ny) = ((gx + 1).min(w - 1), (gy + 1).min(h - 1));
    let (tx, ty) = (x - gx as f32, y - gy as f32);
    let at = |x: usize, y: usize| values[y * w + x][c];
    let top = at(gx, gy) + (at(nx, gy) - at(gx, gy)) * tx;
    let bottom = at(gx, ny) + (at(nx, ny) - at(gx, ny)) * tx;
    top + (bottom - top) * ty
}

/// A frame's shape, where it is on screen and its half thickness (see [`Goo::fit`]).
type Fitted = (Vec<(f32, f32)>, (f32, f32), f32);

/// What the launcher asks of the liquid, for its own thread.
enum Ask {
    Fit(Fitted),
    Typed((f32, f32), bool),
    Switch(bool, (f32, f32), Option<[f32; 3]>),
    Physics(Physics),
    KeepStirred(f32),
    Burst,
    Marks(Vec<crate::shallows::Mark>),
}

struct Inbox {
    asks: Vec<Ask>,
    /// Until when it's shown and so moves on; then its thread sleeps until asked again.
    until: std::time::Instant,
    stop: bool,
}

/// What a step takes at each grid level (ms), the area that was measured on, and the area now.
type Costs = (Vec<(i32, f32)>, f32, f32);

struct Shared {
    inbox: std::sync::Mutex<Inbox>,
    wake: std::sync::Condvar,
    field: std::sync::Mutex<Arc<Field>>,
    /// The time its steps took since the launcher last asked, ns (for the frame-time governor).
    work_ns: std::sync::atomic::AtomicU64,
    /// What a step takes at each grid level (ms, measured once on the first shape), the area it
    /// was measured on and the shape's area now (DIPs²).
    costs: std::sync::Mutex<Costs>,
}

/// A [`Goo`] stepped on its own thread, at its own rate, so a step never holds up a frame:
/// the launcher hands it what happens (a fit, a key, a switch) and draws the newest liquid
/// there is.
pub struct Runner {
    shared: Arc<Shared>,
    physics: Physics,
    sent: Option<Fitted>,
    marks: Vec<crate::shallows::Mark>,
}

impl Default for Runner {
    fn default() -> Self {
        // The shared engine's liquid ([`crate::liquid`]); [`Goo`] was oryx-win's own.
        let goo = crate::liquid::EngineGoo::default();
        let shared = Arc::new(Shared {
            inbox: std::sync::Mutex::new(Inbox { asks: Vec::new(), until: std::time::Instant::now(), stop: false }),
            wake: std::sync::Condvar::new(),
            field: std::sync::Mutex::new(goo.field()),
            work_ns: std::sync::atomic::AtomicU64::new(0),
            costs: std::sync::Mutex::new((Vec::new(), 0.0, 0.0)),
        });
        let physics = goo.physics;
        let work = shared.clone();
        _ = std::thread::Builder::new().name("goo".into()).spawn(move || run(goo, work));
        Runner { shared, physics, sent: None, marks: Vec::new() }
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        if let Ok(mut inbox) = self.shared.inbox.lock() {
            inbox.stop = true;
        }
        self.shared.wake.notify_one();
    }
}

impl Runner {
    fn ask(&self, ask: Ask) {
        if let Ok(mut inbox) = self.shared.inbox.lock() {
            inbox.asks.push(ask);
        }
    }

    /// Keeps it moving for a while yet: the launcher calls this every frame it shows.
    pub fn keep_alive(&self) {
        if let Ok(mut inbox) = self.shared.inbox.lock() {
            let was = inbox.until;
            inbox.until = std::time::Instant::now() + std::time::Duration::from_millis(300);
            if was <= std::time::Instant::now() {
                self.shared.wake.notify_one();
            }
        }
    }

    /// See [`Goo::fit`]; sent on only when something changed.
    pub fn fit(&mut self, shape: &[(f32, f32)], at: (f32, f32), half: f32) {
        if self.sent.as_ref().is_some_and(|(s, a, h)| s == shape && *a == at && *h == half) {
            return;
        }
        self.sent = Some((shape.to_vec(), at, half));
        self.ask(Ask::Fit((shape.to_vec(), at, half)));
    }

    pub fn typed(&self, at: (f32, f32), added: bool) {
        self.ask(Ask::Typed(at, added));
    }

    /// What lies on the liquid now (see [`crate::shallows`]); sent on only when it changed.
    pub fn marks(&mut self, marks: Vec<crate::shallows::Mark>) {
        if marks != self.marks {
            self.marks = marks.clone();
            self.ask(Ask::Marks(marks));
        }
    }

    pub fn switch(&self, forward: bool, at: (f32, f32), colour: Option<[f32; 3]>) {
        self.ask(Ask::Switch(forward, at, colour));
    }

    pub fn keep_stirred(&self, level: f32) {
        self.ask(Ask::KeepStirred(level));
    }

    /// The launcher opened: one burst of random swirls (see `EngineGoo::burst`).
    pub fn burst(&self) {
        self.ask(Ask::Burst);
    }

    pub fn set_physics(&mut self, physics: Physics) {
        if physics != self.physics {
            self.physics = physics;
            self.ask(Ask::Physics(physics));
        }
    }

    pub fn physics(&self) -> &Physics {
        &self.physics
    }

    /// How long its steps took since this was last asked, ms.
    pub fn take_work_ms(&self) -> f32 {
        self.shared.work_ns.swap(0, std::sync::atomic::Ordering::Relaxed) as f32 / 1e6
    }

    /// What a step takes at `cells` (a grid level), ms, on the shape as it is now: measured once at
    /// launch, scaled by area since. None until it has been measured.
    pub fn step_ms(&self, cells: i32) -> Option<f32> {
        let c = self.shared.costs.lock().ok()?;
        let (costs, measured, now) = &*c;
        let ms = costs.iter().find(|&&(level, _)| level == cells)?.1;
        Some(if *measured > 0.0 { ms * now / measured } else { ms })
    }

    /// The newest liquid it has stepped to.
    pub fn field(&self) -> Arc<Field> {
        self.shared.field.lock().map(|f| f.clone()).unwrap_or_default()
    }
}

/// The liquid's thread: takes what was asked, steps it on in real time, hands the launcher
/// each new state, and sleeps while it isn't shown.
fn run(mut goo: crate::liquid::EngineGoo, shared: Arc<Shared>) {
    let mut last = std::time::Instant::now();
    let mut measuring = false;
    loop {
        let asks = {
            let Ok(mut inbox) = shared.inbox.lock() else { return };
            let mut slept = false;
            while !inbox.stop && std::time::Instant::now() >= inbox.until {
                let Ok(woken) = shared.wake.wait(inbox) else { return };
                inbox = woken;
                slept = true;
            }
            if inbox.stop {
                return;
            }
            if slept {
                last = std::time::Instant::now();
            }
            std::mem::take(&mut inbox.asks)
        };
        let asked = !asks.is_empty();
        let mut fitted = false;
        for ask in asks {
            fitted |= matches!(ask, Ask::Fit(_));
            match ask {
                Ask::Fit((shape, at, half)) => goo.fit(&shape, at, half),
                Ask::Typed(at, added) => goo.typed(at, added),
                Ask::Switch(forward, at, colour) => goo.switch(forward, at, colour),
                Ask::Physics(physics) => goo.set_physics(physics),
                Ask::KeepStirred(level) => goo.keep_stirred(level),
                Ask::Burst => goo.burst(),
                Ask::Marks(marks) => goo.set_marks(marks),
            }
        }
        if fitted && let Ok(mut c) = shared.costs.lock() {
            c.2 = goo.area();
            if !measuring && let Some(costing) = goo.costing() {
                // The first shape: time a few steps at each grid level, once, on a thread of its
                // own (the liquid starts meanwhile), so the launcher picks the grid this PC runs
                // at (`engine::governor::pick_cells`).
                measuring = true;
                let area = c.2;
                let to = shared.clone();
                _ = std::thread::Builder::new().name("goo-costs".into()).spawn(move || {
                    let costs = costing.measure();
                    if let Ok(mut c) = to.costs.lock() {
                        (c.0, c.1) = (costs, area);
                    }
                });
            }
        }
        let now = std::time::Instant::now();
        let before = goo.steps;
        goo.advance((now - last).as_secs_f32());
        last = now;
        if asked || goo.steps != before {
            if asked && goo.steps == before {
                goo.make_field();
            }
            let made = goo.field();
            if let Ok(mut field) = shared.field.lock() {
                *field = made;
            }
        }
        shared.work_ns.fetch_add(now.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
        // Until the next step is due.
        let step = 1.0 / goo.physics.rate.clamp(15.0, 480.0);
        let wait = (step - goo.left).max(0.001);
        std::thread::sleep(std::time::Duration::from_secs_f32(wait));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn liquid() -> Goo {
        let mut goo = Goo::new(7);
        goo.fit(&[(0.0, 0.0), (400.0, 0.0), (400.0, 60.0), (0.0, 60.0)], (0.0, 0.0), 30.0);
        goo
    }

    #[test]
    fn a_stir_calms_down_by_itself_and_the_same_at_any_frame_rate() {
        let mut fast = liquid();
        let mut slow = liquid();
        fast.stir(1.0);
        slow.stir(1.0);
        for _ in 0..30 {
            fast.advance(1.0 / 240.0);
        }
        for _ in 0..4 {
            slow.advance(1.0 / 32.0);
        }
        assert!(fast.energy() > 0.5, "{}", fast.energy());
        for _ in 0..450 {
            fast.advance(1.0 / 120.0);
        }
        for _ in 0..120 {
            slow.advance(1.0 / 30.0);
        }
        assert!((fast.energy() - slow.energy()).abs() < 0.03);
        assert!(fast.energy() < 0.35, "{}", fast.energy());
    }

    /// How the liquid turns overall: plus clockwise on screen.
    fn turning(goo: &Goo) -> f32 {
        let (w, h) = (goo.width, goo.height);
        let mut sum = 0.0;
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let dv = goo.flow.1[y * w + x + 1] - goo.flow.1[y * w + x - 1];
                let du = goo.flow.0[(y + 1) * w + x] - goo.flow.0[(y - 1) * w + x];
                sum += dv - du;
            }
        }
        sum
    }

    #[test]
    fn a_switch_swirls_the_liquid_back_against_the_move() {
        let (mut forward, mut back) = (liquid(), liquid());
        forward.switch(true, (200.0, 20.0), None);
        back.switch(false, (200.0, 20.0), None);
        for _ in 0..6 {
            forward.advance(1.0 / 60.0);
            back.advance(1.0 / 60.0);
        }
        // Rolling back against the move: forward (to the right) turns it anticlockwise.
        assert!(turning(&forward) * turning(&back) < 0.0, "{} {}", turning(&forward), turning(&back));
    }

    #[test]
    fn a_switch_pours_its_colour_in_at_the_tab() {
        let mut goo = liquid();
        goo.switch(true, (100.0, 20.0), Some([0.0, 0.8, 1.0]));
        for _ in 0..20 {
            goo.advance(1.0 / 60.0);
        }
        let field = goo.field();
        let near = field.at(25.0, 5.0);
        let far = field.at(95.0, 10.0);
        assert!(near.colour[1] > near.colour[0] && near.amount > far.amount, "{near:?} {far:?}");
        assert!((far.colour[0] - BODY_DYE[0]).abs() < 0.05);
    }

    #[test]
    fn a_switch_stirs_up_light_and_it_stays_sane() {
        let mut goo = liquid();
        let calm: f32 = goo.field().cells.iter().map(|c| c.stir).sum();
        goo.switch(true, (200.0, 20.0), None);
        for _ in 0..30 {
            goo.advance(1.0 / 60.0);
        }
        let field = goo.field();
        let stirred: f32 = field.cells.iter().map(|c| c.stir).sum();
        assert!(stirred > calm + 1.0);
        assert!(field.cells.iter().all(|c| c.stir.is_finite() && c.amount.is_finite()));
        assert!(!field.flakes.is_empty());
        assert!(field.flakes.iter().all(|f| f.0.is_finite() && (0.0..=1.0).contains(&f.2)));
        // Left for a while, it doesn't run away.
        for _ in 0..600 {
            goo.advance(1.0 / 30.0);
        }
        assert!(goo.flow.0.iter().chain(&goo.flow.1).all(|v| v.abs() <= FASTEST));
    }

    #[test]
    fn a_resize_stretches_the_liquid_and_stirs_it() {
        let mut goo = liquid();
        goo.switch(true, (40.0, 20.0), Some([0.0, 0.5, 1.0]));
        goo.advance(2.0);
        let calm = goo.energy();
        let flakes = goo.field().flakes.len();
        let (w, h) = (goo.width as f32 * goo.cell, goo.height as f32 * goo.cell);
        goo.fit(&[(0.0, 0.0), (w * 1.5, 0.0), (w * 1.5, h), (0.0, h)], (0.0, 0.0), 30.0);
        goo.advance(0.1);
        let field = goo.field();
        assert!(goo.energy() > calm);
        assert!(field.flakes.len() >= flakes);
        assert!(field.flakes.iter().all(|f| f.0 >= 0.0 && f.0 <= field.width as f32));
        // The poured ink is still there, stretched, not washed out.
        assert!(field.cells.iter().any(|c| c.colour[2] > c.colour[0] + 0.2));
    }

    #[test]
    fn resizing_and_moving_the_tab_keep_every_sparkle_in_place() {
        let mut goo = liquid();
        goo.advance(0.5);
        let (w, h) = (goo.width as f32 * goo.cell, goo.height as f32 * goo.cell);
        let cell = goo.cell;
        let before: Vec<_> = goo.flakes.iter().map(|f| (f.at.0 * cell, f.at.1 * cell)).collect();
        // Grown down and right: nothing added, nothing moved on screen (its cells grow).
        goo.fit(&[(0.0, 0.0), (w * 1.5, 0.0), (w * 1.5, h * 2.0), (0.0, h * 2.0)], (0.0, 0.0), 30.0);
        assert_eq!(goo.flakes.len(), before.len());
        let c = goo.cell;
        assert!(
            goo.flakes
                .iter()
                .zip(&before)
                .all(|(f, b)| (f.at.0 * c - b.0).abs() < 1e-2 && (f.at.1 * c - b.1).abs() < 1e-2)
        );
        // Shrunk to half: every one kept, pushed in with the wall, none flung elsewhere.
        goo.fit(&[(0.0, 0.0), (w / 2.0, 0.0), (w / 2.0, h), (0.0, h)], (0.0, 0.0), 30.0);
        assert_eq!(goo.flakes.len(), before.len());
        let cols = goo.width as f32;
        for (f, b) in goo.flakes.iter().zip(&before) {
            assert!(goo.is_open(f.at));
            // Where it was, or at the wall that passed it (the last open column).
            let to = (b.0 / goo.cell).min(cols);
            assert!(f.at.0 <= to + 0.05 && f.at.0 >= to - 1.1, "{:?} from {:?}", f.at, b);
        }
        // Only the Sparkle count setting changes how many there are.
        goo.set_physics(Physics { sparkle_count: 300.0, ..goo.physics });
        assert_eq!(goo.flakes.len(), 300);
    }

    #[test]
    fn the_liquid_follows_from_its_physics_as_swipelys() {
        // Olex's swipely liquid gives what the frame was tuned on.
        let p = Physics::default();
        assert!((p.settle() - 24.78).abs() < 0.05, "{}", p.settle());
        assert!((p.curve() - 1.5).abs() < 1e-4);
        assert!((p.drift() - 4.0).abs() < 1e-4);
        assert!((p.turbulence() - 3.0).abs() < 1e-4);
        assert_eq!(p.body.density, p.density);
        // Honey calms at once and barely swirls; cold, it doesn't wander.
        let honey = Physics { viscosity: 100.0, temperature: 0.0, ..p };
        assert!(honey.settle() < 1.0 && honey.turbulence() < 0.2 && honey.drift() == 0.0);
        assert_eq!(cp_text(0.0), "1.0 cP · water");
        assert_eq!(flow_text(200.0), "n 2.00 · thickens");
    }

    #[test]
    fn a_carried_frame_sloshes_back_as_it_starts_and_on_as_it_stops() {
        let shape = [(0.0, 0.0), (400.0, 0.0), (400.0, 60.0), (0.0, 60.0)];
        let mut goo = liquid();
        goo.advance(0.5);
        // Mean depth at the right end less at the left: above 0, piled to the right.
        let lean = |goo: &Goo| {
            let (w, h) = (goo.width, goo.height);
            let side = |xs: std::ops::Range<usize>| {
                let n = (xs.len() * h) as f32;
                xs.flat_map(|x| (0..h).map(move |y| y * w + x)).map(|i| goo.depth[i]).sum::<f32>() / n
            };
            side(w - w / 4..w) - side(0..w / 4)
        };
        let calm = lean(&goo);
        let mut x = 0.0;
        let mut most_back = 0.0f32;
        // Dragged right, steadily, a second.
        for _ in 0..60 {
            x += 12.0;
            goo.fit(&shape, (x, 0.0), 30.0);
            goo.advance(1.0 / 60.0);
            most_back = most_back.min(lean(&goo) - calm);
        }
        // Then stopped.
        let mut most_on = 0.0f32;
        for _ in 0..30 {
            goo.fit(&shape, (x, 0.0), 30.0);
            goo.advance(1.0 / 60.0);
            most_on = most_on.max(lean(&goo) - calm);
        }
        assert!(most_back < -0.05, "starting piles it at the back: {most_back}");
        assert!(most_on > 0.05, "stopping throws it on: {most_on}");
        // A jump to another screen is not felt.
        let mut still = liquid();
        still.advance(3.0);
        let before = still.energy();
        still.fit(&shape, (5000.0, 0.0), 30.0);
        still.advance(1.0 / 60.0);
        assert!(still.energy() <= before + 1e-3);
    }

    #[test]
    fn a_frame_stopping_sends_the_liquid_on_and_its_push_says_so() {
        let shape = [(0.0, 0.0), (400.0, 0.0), (400.0, 60.0), (0.0, 60.0)];
        let mut goo = liquid();
        goo.advance(1.0);
        let calm = goo.field().push;
        assert!(calm.0.abs() < 0.5 && calm.1.abs() < 1.0, "{calm:?}");
        let mut x = 0.0;
        let mut back = 0.0f32;
        for _ in 0..30 {
            x -= 12.0;
            goo.fit(&shape, (x, 0.0), 30.0);
            goo.advance(1.0 / 60.0);
            back = back.max(goo.field().push.0);
        }
        // Dragged left, it lags behind: it flows right through the frame; stopped, on left.
        let mut on = 0.0f32;
        for _ in 0..20 {
            goo.fit(&shape, (x, 0.0), 30.0);
            goo.advance(1.0 / 60.0);
            on = on.min(goo.field().push.0);
            assert!(goo.field().push.0.is_finite() && goo.field().push.1.is_finite());
        }
        assert!(back > calm.0.abs() * 2.0, "{back} {calm:?}");
        assert!(on < -calm.0.abs() * 2.0, "{on} {calm:?}");
    }

    #[test]
    fn bulk_viscosity_smooths_squeezes_and_leaves_swirl() {
        let mut goo = liquid();
        let (w, h) = (goo.width, goo.height);
        // A front a cell wide: every other column flowing in and out.
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if goo.open[i] {
                    goo.flow.0[i] = if x % 2 == 0 { 10.0 } else { -10.0 };
                    goo.flow.1[i] = 0.0;
                }
            }
        }
        let energy = |goo: &Goo| goo.flow.0.iter().zip(&goo.flow.1).map(|(u, v)| u * u + v * v).sum::<f32>();
        let before = energy(&goo);
        goo.damp(0.25);
        assert!(energy(&goo) < before * 0.9, "{} of {before}", energy(&goo));
        // A plain turn has no squeeze: left as it was.
        let mut turn = liquid();
        let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if turn.open[i] {
                    (turn.flow.0[i], turn.flow.1[i]) = (-(y as f32 - cy), x as f32 - cx);
                }
            }
        }
        let before = energy(&turn);
        turn.damp(0.25);
        assert!((energy(&turn) - before).abs() < before * 0.02);
    }

    #[test]
    fn limits_keep_the_way_of_a_diagonal() {
        let (x, y) = limit((300.0, 300.0), 60.0);
        assert!((x - y).abs() < 1e-4 && (x.hypot(y) - 60.0).abs() < 1e-3);
        let (x, y) = soft_limit((90.0, 30.0), 20.0);
        assert!((x / y - 3.0).abs() < 1e-4 && x.hypot(y) < 20.0);
        assert_eq!(limit((3.0, -4.0), 10.0), (3.0, -4.0));
    }

    #[test]
    fn a_diagonal_drag_sloshes_diagonally() {
        // A square frame, so neither way is favoured: dragged down and right, the liquid piles
        // as much at the top as at the left.
        let shape = [(0.0, 0.0), (200.0, 0.0), (200.0, 200.0), (0.0, 200.0)];
        let mut goo = Goo::new(7);
        goo.fit(&shape, (0.0, 0.0), 30.0);
        goo.advance(0.5);
        for k in 1..=8 {
            goo.fit(&shape, (k as f32 * 40.0, k as f32 * 40.0), 30.0);
            goo.advance(1.0 / 60.0);
        }
        let (w, h) = (goo.width, goo.height);
        let mean = |cells: Vec<usize>| cells.iter().map(|&i| goo.depth[i]).sum::<f32>() / cells.len() as f32;
        let left = mean((0..h).flat_map(|y| (0..w / 4).map(move |x| y * w + x)).collect());
        let right = mean((0..h).flat_map(|y| (w - w / 4..w).map(move |x| y * w + x)).collect());
        let top = mean((0..h / 4).flat_map(|y| (0..w).map(move |x| y * w + x)).collect());
        let bottom = mean((h - h / 4..h).flat_map(|y| (0..w).map(move |x| y * w + x)).collect());
        let (across, down) = (left - right, top - bottom);
        assert!(across > 0.05 && down > 0.05, "{across} {down}");
        assert!((across - down).abs() < 0.25 * across.max(down), "{across} {down}");
    }

    #[test]
    fn shaking_the_frame_to_and_fro_sets_the_liquid_swirling() {
        let shape = [(0.0, 0.0), (400.0, 0.0), (400.0, 60.0), (0.0, 60.0)];
        let mut goo = liquid();
        goo.advance(2.0);
        let curl = |goo: &Goo| {
            let (w, h) = (goo.width, goo.height);
            let mut sum = 0.0;
            for y in 1..h - 1 {
                for x in 1..w - 1 {
                    let i = y * w + x;
                    sum += ((goo.flow.1[i + 1] - goo.flow.1[i - 1]) - (goo.flow.0[i + w] - goo.flow.0[i - w])).abs();
                }
            }
            sum / (w * h) as f32
        };
        let calm = curl(&goo);
        // Shaken sideways, a few times a second.
        for k in 0..60 {
            let x = 40.0 * (k as f32 * 0.6).sin();
            goo.fit(&shape, (x, 0.0), 30.0);
            goo.advance(1.0 / 60.0);
        }
        let shaken = curl(&goo);
        assert!(shaken > 3.0 * calm.max(0.01), "{calm} {shaken}");
        assert!(goo.flow.0.iter().chain(&goo.flow.1).all(|v| v.is_finite()));
    }

    #[test]
    fn shrinking_squeezes_the_liquid_in_and_keeps_it() {
        let mut goo = liquid();
        goo.advance(1.0);
        let (w, h) = (goo.width as f32 * goo.cell, goo.height as f32 * goo.cell);
        let volume = |goo: &Goo| goo.depth.iter().sum::<f32>() * goo.cell * goo.cell;
        let before = volume(&goo);
        // The right wall moves in by a quarter, to a whole cell.
        let to = (w * 0.75 / goo.cell).round() * goo.cell;
        goo.fit(&[(0.0, 0.0), (to, 0.0), (to, h), (0.0, h)], (0.0, 0.0), 30.0);
        let after = volume(&goo);
        assert!(after > 0.9 * before, "{before} {after}");
        // Piled at the wall that moved, and pushed in.
        let (cols, rows) = (goo.width, goo.height);
        let edge: f32 = (0..rows).map(|y| goo.depth[y * cols + cols - 1]).sum::<f32>() / rows as f32;
        assert!(edge > 1.5, "{edge}");
        let pushed: f32 = (0..rows).map(|y| goo.flow.0[y * cols + cols - 2]).sum::<f32>() / rows as f32;
        assert!(pushed < -1.0, "{pushed}");
    }

    #[test]
    fn growing_keeps_the_liquid_where_it_was_on_screen_and_the_new_room_starts_thin() {
        let mut goo = liquid();
        goo.stir(1.0);
        goo.advance(0.5);
        let (cols, rows, cell) = (goo.width, goo.height, goo.cell);
        let volume = |goo: &Goo| goo.depth.iter().sum::<f32>() * goo.cell * goo.cell;
        let before = volume(&goo);
        let old_depth = goo.depth.clone();
        // A third taller, from the same corner: small enough to keep the same cells.
        let (w, h) = (cols as f32 * cell, rows as f32 * cell);
        goo.fit(&[(0.0, 0.0), (w, 0.0), (w, h * 4.0 / 3.0), (0.0, h * 4.0 / 3.0)], (0.0, 0.0), 30.0);
        assert_eq!((goo.width, goo.cell), (cols, cell));
        assert!(goo.height > rows);
        // Every old cell's liquid is where it was (away from the old bottom wall, which the
        // remap reads across).
        for y in 0..rows - 1 {
            for x in 0..cols {
                let (was, now) = (old_depth[y * cols + x], goo.depth[y * cols + x]);
                assert!((was - now).abs() < 1e-4, "({x}, {y}): {was} -> {now}");
            }
        }
        // The new rows start thin, and no liquid was lost.
        let last = goo.height - 1;
        assert!((0..cols).all(|x| goo.depth[last * cols + x] < 0.5));
        assert!(volume(&goo) >= before * 0.99, "{before} {}", volume(&goo));
    }

    #[test]
    fn outside_the_shape_is_wall_with_no_flow() {
        let mut goo = Goo::new(7);
        // A pill: its four corners are outside the outline.
        let pill = [(30.0, 0.0), (370.0, 0.0), (400.0, 30.0), (370.0, 60.0), (30.0, 60.0), (0.0, 30.0)];
        goo.fit(&pill, (0.0, 0.0), 30.0);
        goo.stir(1.0);
        goo.advance(0.2);
        let (w, h) = (goo.width, goo.height);
        for i in [0, w - 1, (h - 1) * w, h * w - 1] {
            assert!(!goo.open[i]);
            assert_eq!((goo.flow.0[i], goo.flow.1[i]), (0.0, 0.0));
        }
        assert!(goo.open[(h / 2) * w + w / 2]);
        // The rim is the open cells along the walls, each with one way in.
        assert!(!goo.rim.is_empty());
        for &(i, n) in &goo.rim {
            assert!(goo.open[i]);
            assert!((n.0.hypot(n.1) - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn the_liquid_steps_on_its_own_thread_while_shown() {
        let mut runner = Runner::default();
        runner.fit(&[(0.0, 0.0), (400.0, 0.0), (400.0, 60.0), (0.0, 60.0)], (0.0, 0.0), 30.0);
        runner.keep_alive();
        let first = runner.field().step;
        std::thread::sleep(std::time::Duration::from_millis(150));
        let later = runner.field();
        assert!(later.width > 0 && later.step > first, "{first} {}", later.step);
        // Not shown: it sleeps.
        std::thread::sleep(std::time::Duration::from_millis(400));
        let resting = runner.field().step;
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(runner.field().step, resting);
    }

    #[test]
    fn typing_pushes_the_liquid_out_and_swirls_it() {
        let mut goo = liquid();
        goo.advance(1.0);
        let calm = goo.energy();
        for k in 0..8 {
            goo.typed((40.0 + k as f32 * 8.0, 40.0), true);
            goo.advance(0.1);
        }
        assert!(goo.energy() > calm);
        let field = goo.field();
        let (lo, hi) = field.cells.iter().fold((9.0f32, 0.0f32), |(l, h), c| (l.min(c.depth), h.max(c.depth)));
        assert!(lo < 0.95 && hi > 1.05, "depth {lo}..{hi}");
        assert!(field.cells.iter().all(|c| c.stir.is_finite() && c.depth.is_finite()));
    }

    #[test]
    fn a_stirred_liquid_tilts_the_skin_over_it_and_a_calm_one_leaves_it_flat() {
        let mut goo = liquid();
        goo.advance(0.5);
        let steepest = |goo: &Goo| goo.field().cells.iter().map(|c| c.tilt.0.hypot(c.tilt.1)).fold(0.0f32, f32::max);
        assert!(steepest(&goo) < 0.05, "calm: {}", steepest(&goo));
        goo.switch(true, (200.0, 20.0), None);
        goo.advance(0.4);
        let stirred = steepest(&goo);
        // Within what swipely's height map holds, under its membrane.
        assert!(stirred > 0.1 && stirred <= MOST_SLOPE * 2.0, "stirred: {stirred}");
        assert!(goo.field().quick > 24.0);
    }

    #[test]
    fn every_setting_starts_in_its_range_and_reads_back() {
        let made = Physics::default();
        for knob in &KNOBS {
            let v = (knob.get)(&made);
            assert!(v >= knob.min && v <= knob.max, "{} = {v}", knob.key);
            let mut p = made;
            (knob.set)(&mut p, v);
            assert!(((knob.get)(&p) - v).abs() < 1e-3, "{}", knob.key);
        }
    }

    #[test]
    fn a_stall_moves_it_on_by_one_frame_at_most() {
        let mut goo = liquid();
        goo.keep_stirred(1.0);
        goo.advance(30.0);
        assert!(goo.energy() > 0.5);
    }
}
