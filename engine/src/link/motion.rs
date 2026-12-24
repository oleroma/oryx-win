//! What else of the engine moves an app's frame: the tab's trail with its gel body
//! ([`crate::trail::GooTrail`]) and the frame-rate governor ([`crate::governor::Governor`]), as
//! the engine in use has them.

use super::tools::{level_name, put_mode, read_mode, read_vals, Values};
use super::{no_call, Part, Serve};
use crate::body::GelBody;
use crate::governor::{Base, Governor, Mode, Step};
use crate::host::settings::S;
use crate::host::{gel, perf, Host};
use crate::pack::{self, fields, Fields, Pack};
use crate::physics::{GooPhysics, Settings};
use crate::trail::GooTrail;

/// The most lobes a body's rim rings in (swipely's animation quality, Custom as Olex has it).
pub const RIM_LOBES: i32 = 4;

/// Where the trail is, in items, and how it's squashed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub head: f32,
    pub tail: f32,
    /// Which way it last went: below 0 back.
    pub way: f32,
    /// How much narrower it's drawn at each side as it lands, in radii.
    pub pinch: f32,
    /// Whether it still moves or rings.
    pub moving: bool,
}

fields!(Pose { f head, f tail, f way, f pinch, b moving });

/// One step of the trail towards item `to`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stride {
    pub to: i64,
    /// The clock, ms (never 0).
    pub now: i64,
    /// How fast the finger moves along the row, items a second (NaN: a plain snap).
    pub speed: f32,
    pub lobes: i32,
    /// The liquid's push on the body since the last step: how fast it flows along the row and
    /// how it moves at the walls (radii a second), over `dt` s, an item `per_item` radii long.
    pub pushed: bool,
    pub along: f32,
    pub flat: f32,
    pub per_item: f32,
    pub dt: f32,
}

fields!(Stride {
    l to, l now, f speed, i lobes, b pushed, f along, f flat, f per_item, f dt,
});

/// What the governor lets a frame spend, from the level the settings and the power mode give.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plan {
    /// Frames a second to draw at, and the work a frame may take, ms.
    pub fps: i32,
    pub budget_ms: f32,
    /// The grid's cells across a dot (5.2 ripples), the liquid's steps a second, the share of
    /// sparkles and the lobes a body's rim rings in.
    pub cells: i32,
    pub steps: i32,
    pub sparkles: f32,
    pub lobes: i32,
    /// Which rung of its ladder that is, from the top, and how the last frames' work averages, ms.
    pub rung: i32,
    pub work_ms: f32,
    /// The level's own frame rate and Cell size, px.
    pub level_fps: i32,
    pub detail: f32,
}

fields!(Plan {
    i fps, f budget_ms, i cells, i steps, f sparkles, i lobes, i rung, f work_ms, i level_fps,
    f detail,
});

// ---------------------------------------------------------------------------------------------
// The engine's side.

#[derive(Default)]
pub(super) struct ServedTrail {
    trail: GooTrail,
    /// The gel body the settings make, and how much it stretches and flattens (Softness).
    body: Option<GooPhysics>,
    squash: f32,
}

impl Serve for ServedTrail {
    fn call(&mut self, verb: &str, input: &[u8], out: &mut Pack) -> Result<(), String> {
        let mut s = Stride::default();
        let (mut vals, mut reset) = (None, false);
        pack::read(input, |n, v| match n {
            "settings" => vals = Some(v.bytes()),
            "reset" => reset = true,
            _ => {
                s.take(n, &v);
            }
        })?;
        if let Some(vals) = vals {
            let vals = read_vals(vals)?;
            self.body = gel::physics(&vals, &Settings::default());
            self.squash = vals[S::GEL_SOFTNESS as usize] / 100.0;
        }
        if reset {
            self.trail.reset();
        }
        match verb {
            "set" => Ok(()),
            "step" => {
                self.step(&s).put(out, "");
                Ok(())
            }
            _ => no_call(verb),
        }
    }
}

impl ServedTrail {
    fn step(&mut self, s: &Stride) -> Pose {
        if let Some(body) = self.body.as_ref().filter(|_| s.pushed) {
            // Only its flattening is drawn: the rim's lobes get no push.
            let push = [0.0, 0.0, 0.0, 0.0, 0.0, s.flat];
            self.trail
                .liquid_push(body, s.along, s.per_item, Some(&push), 0.0, s.dt, s.lobes);
        }
        let moving = self
            .trail
            .step(s.to as i32, s.now, self.body.as_ref(), s.speed, s.lobes);
        let flat = GelBody::limit(
            self.trail.body.flat(),
            GooTrail::FLAT_KNEE,
            GooTrail::FLAT_TOP,
        );
        Pose {
            head: self.trail.head(),
            tail: self.trail.tail(),
            way: self.trail.direction(),
            pinch: self.squash * GooTrail::FLATTEN * flat,
            moving,
        }
    }
}

#[derive(Default)]
pub(super) struct ServedGovernor {
    vals: Vec<f32>,
    mode: Option<Mode>,
    hz: i32,
    gov: Option<Governor>,
    /// What it was last set to.
    set: Option<(perf::Budget, i32, Base)>,
}

impl Serve for ServedGovernor {
    fn call(&mut self, verb: &str, input: &[u8], out: &mut Pack) -> Result<(), String> {
        let (mut vals, mut frame) = (None, None);
        pack::read(input, |n, v| match n {
            "settings" => vals = Some(v.bytes()),
            "mode" => self.mode = Some(read_mode(&v)),
            "hz" => self.hz = v.i64().unwrap_or(60) as i32,
            "frame" => frame = v.f32s().collect::<Vec<f32>>().try_into().ok(),
            _ => {}
        })?;
        if let Some(vals) = vals {
            self.vals = read_vals(vals)?;
        }
        match verb {
            "set" => Ok(()),
            "plan" => {
                self.plan(frame, out);
                Ok(())
            }
            _ => no_call(verb),
        }
    }
}

impl ServedGovernor {
    /// Judges the last frame, if one is told (its work and the time since the one before, ms), and
    /// says what the next may spend.
    fn plan(&mut self, frame: Option<[f32; 2]>, out: &mut Pack) {
        if self.vals.is_empty() {
            return;
        }
        let level = perf::Level::of(&self.vals, self.mode.unwrap_or(Mode::Normal));
        let budget = perf::budget(&self.vals, level);
        let base = Base {
            liquid_cells: Host::dot_cells_of(self.vals[S::FEATURE_CELLS as usize]),
            liquid_hz: budget.steps,
            sparkles: budget.sparkles,
            rim_lobes: RIM_LOBES,
        };
        let (mode, set) = (Mode::Custom(budget.fps), (budget, self.hz, base));
        let gov = self
            .gov
            .get_or_insert_with(|| Governor::new(mode, self.hz, base));
        gov.may_brake(self.vals[S::BRAKE as usize] > 0.5);
        if self.set != Some(set) {
            gov.set(mode, self.hz, base);
            self.set = Some(set);
        }
        let step = frame.map_or(Step::Stay, |[work, gap]| gov.frame(work, gap));
        let p = gov.plan();
        Plan {
            fps: p.fps,
            budget_ms: p.budget_ms(),
            cells: p.liquid_cells,
            steps: p.liquid_hz,
            sparkles: p.sparkles,
            lobes: p.rim_lobes,
            rung: gov.rung() as i32,
            work_ms: gov.averages().0,
            level_fps: budget.fps,
            detail: budget.detail,
        }
        .put(out, "");
        let stepped = match step {
            Step::Stay => 0,
            Step::Down => -1,
            Step::Up => 1,
        };
        out.i("", "stepped", stepped);
        out.text("", "level", &level_name(level));
    }
}

// ---------------------------------------------------------------------------------------------
// The app's side.

/// The trail of a tab going from item to item.
pub struct Trail {
    part: Part,
    settings: Option<Values>,
    pub pose: Pose,
}

impl Default for Trail {
    fn default() -> Self {
        Trail {
            part: Part::new("trail"),
            settings: None,
            pose: Pose::default(),
        }
    }
}

impl Trail {
    /// The settings its gel body is made of (the Gel body group, and the liquid's Viscosity,
    /// Gravity and Skin › Tightness).
    pub fn set(&mut self, vals: &Values) {
        if self.settings.as_ref() != Some(vals) {
            self.part.keep("settings", |p| p.settings(vals));
            self.settings = Some(vals.clone());
        }
    }

    /// Forgets the motion: the next step puts it straight where it belongs.
    pub fn reset(&mut self) {
        self.part.tell(|p| p.b("", "reset", true));
    }

    /// Moves on as `s` says.
    pub fn step(&mut self, s: &Stride) {
        self.part.tell(|p| s.put(p, ""));
        let pose = &mut self.pose;
        self.part.ask("step", |n, v| {
            pose.take(n, &v);
        });
    }
}

/// The frame-rate governor.
pub struct Pace {
    part: Part,
    settings: Option<(Values, Mode, i32)>,
    plan: Plan,
    /// The Performance level the settings and the power mode give.
    pub level: String,
}

impl Default for Pace {
    fn default() -> Self {
        Pace {
            part: Part::new("governor"),
            settings: None,
            plan: Plan {
                fps: 60,
                budget_ms: 14.0,
                steps: 60,
                lobes: RIM_LOBES,
                ..Plan::default()
            },
            level: String::new(),
        }
    }
}

impl Pace {
    /// The settings, the system's power mode and the screen's rate, Hz, as they are now.
    pub fn set(&mut self, vals: &Values, mode: Mode, hz: i32) {
        let now = (vals.clone(), mode, hz);
        if self.settings.as_ref() == Some(&now) && !self.part.stale() {
            return;
        }
        self.part.keep("settings", |p| p.settings(vals));
        self.part.keep("mode", |p| put_mode(mode, p));
        self.part.keep("hz", |p| p.i("", "hz", i64::from(hz)));
        self.settings = Some(now);
        self.ask();
    }

    /// A frame ended: its work took `work_ms` and it came `gap_ms` after the one before.
    /// Whether the plan stepped down, up or stayed.
    pub fn frame(&mut self, work_ms: f32, gap_ms: f32) -> Step {
        self.part.tell(|p| p.fs("", "frame", &[work_ms, gap_ms]));
        self.ask()
    }

    pub fn plan(&self) -> Plan {
        self.plan
    }

    fn ask(&mut self) -> Step {
        let (plan, level) = (&mut self.plan, &mut self.level);
        let mut step = Step::Stay;
        self.part.ask("plan", |n, v| match n {
            "level" => *level = v.text(),
            "stepped" => {
                step = match v.i64().unwrap_or(0) {
                    0 => Step::Stay,
                    1 => Step::Up,
                    _ => Step::Down,
                }
            }
            _ => {
                plan.take(n, &v);
            }
        });
        step
    }
}
