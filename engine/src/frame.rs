//! The frame's CPU parts, ported from swipely: the Lamp ([`lamp`], `data/Lamp.kt`), the skin glow's
//! shell and flare ([`glow`], `menu/InnerFx.kt` and its `GlowMotion`), the engine's sleep
//! ([`sleep`], `menu/EngineSleep.kt`) and the animation quality ([`quality`], `menu/AnimQuality.kt`).
//! The shader that draws the goo (`res/raw/goo.agsl`) stays on the GPU: these work out what it is fed
//! and when a frame is drawn at all. Bit for bit with swipely's Kotlin (engine/spec/frame).
//!
//! swipely keeps GlowMotion, EngineSleep and AnimQuality as objects; here each is a plain struct the
//! app holds one of. What InnerFx reads from elsewhere (the gel body's snap level, the liquid's stir)
//! is passed in.

fn powf(a: f32, b: f32) -> f32 {
    (a as f64).powf(b as f64) as f32
}

/// The one light outside the goo (swipely's `Lamp`).
pub mod lamp {
    use crate::jm;

    pub const BRIGHTNESS: i32 = 100;
    pub const COLOR: i32 = -1;
    pub const DIRECTION: i32 = 323;
    pub const HEIGHT: i32 = 41;
    pub const MIN_HEIGHT: i32 = 5;
    pub const MAX_HEIGHT: i32 = 90;
    pub const AMBIENT: i32 = 100;
    pub const MAX_AMBIENT: i32 = 200;
    pub const X0: f32 = -0.45043;
    pub const Y0: f32 = -0.60057;
    pub const Z0: f32 = 0.66063;
    const FLAT: f32 = 0.75071;

    /// Its brightness 0..1 (0 off), its colour (ARGB, solid), the unit way to it from the goo
    /// (x right, y down, z toward the eye), and the room's light.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Lamp {
        pub strength: f32,
        pub color: i32,
        pub x: f32,
        pub y: f32,
        pub z: f32,
        pub ambient: f32,
    }

    pub const DEFAULT: Lamp = Lamp {
        strength: 1.0,
        color: COLOR,
        x: X0,
        y: Y0,
        z: Z0,
        ambient: 1.0,
    };

    impl Lamp {
        pub fn on(&self) -> bool {
            self.strength > 0.0
        }

        /// The way a shadow falls under it.
        pub fn shade_x(&self) -> f32 {
            if self.on() {
                -self.x * self.shade_scale()
            } else {
                0.0
            }
        }
        pub fn shade_y(&self) -> f32 {
            if self.on() {
                -self.y * self.shade_scale()
            } else {
                0.0
            }
        }

        /// Halfway between the lamp and the eye, a unit vector.
        pub fn half_x(&self) -> f32 {
            self.x / self.half_length()
        }
        pub fn half_y(&self) -> f32 {
            self.y / self.half_length()
        }
        pub fn half_z(&self) -> f32 {
            (self.z + 1.0) / self.half_length()
        }

        fn half_length(&self) -> f32 {
            jm::sqrt(self.x * self.x + self.y * self.y + (self.z + 1.0) * (self.z + 1.0))
        }

        fn shade_scale(&self) -> f32 {
            let l = jm::hypot(self.x, self.y);
            if l < 1e-4 {
                0.0
            } else {
                jm::min(l / FLAT, 1.0) / l
            }
        }

        /// The lamp from its settings, each `None` when unset (swipely's `Lamp.of`).
        pub fn of(
            on: Option<bool>,
            color: Option<i32>,
            pct: Option<i32>,
            direction: Option<i32>,
            height: Option<i32>,
            ambient_pct: Option<i32>,
        ) -> Lamp {
            let dir = (direction.unwrap_or(DIRECTION) % 360).wrapping_add(360) % 360;
            let h = height.unwrap_or(HEIGHT).clamp(MIN_HEIGHT, MAX_HEIGHT);
            let (x, y, z) = if dir == DIRECTION && h == HEIGHT {
                (X0, Y0, Z0)
            } else {
                // Math.toRadians: the angle times π / 180 as one double.
                let a = dir as f64 * (std::f64::consts::PI / 180.0);
                let e = h as f64 * (std::f64::consts::PI / 180.0);
                (
                    (a.sin() * e.cos()) as f32,
                    (-a.cos() * e.cos()) as f32,
                    e.sin() as f32,
                )
            };
            let s = if on == Some(false) {
                0.0
            } else {
                pct.unwrap_or(BRIGHTNESS).clamp(0, 100) as f32 / 100.0
            };
            Lamp {
                strength: s,
                color: color.unwrap_or(COLOR) | (0xFF000000u32 as i32),
                x,
                y,
                z,
                ambient: ambient_pct.unwrap_or(AMBIENT).clamp(0, MAX_AMBIENT) as f32 / 100.0,
            }
        }
    }

    /// Brightness, %, of the old light colour's alpha (0..255).
    pub fn pct_of(alpha: i32) -> i32 {
        (alpha.clamp(0, 255) * 100 + 127) / 255
    }
}

/// The skin glow: its shell (swipely's `InnerFx`) and what animates it (`GlowMotion`).
pub mod glow {
    use super::powf;
    use crate::jm;

    pub const THICKNESS: f32 = 0.08;
    pub const CLARITY: f32 = 0.7;
    pub const TAU_TOP: f32 = 3.0;
    pub const MIN_SHELL: f32 = 0.001;
    pub const MIN_THICKNESS_PCT: i32 = 1;
    pub const MAX_THICKNESS_PCT: i32 = 40;
    pub const MIN_THICKNESS_PM: i32 = 2;
    pub const MAX_THICKNESS_PM: i32 = 400;
    pub const EDGE_FOCUS_PCT: i32 = 100;
    pub const MAX_EDGE_FOCUS_PCT: i32 = 400;
    pub const FALLOFF_GAIN: f32 = 1.77;
    pub const PULSE_TOP: f32 = 1.6;

    /// An accent's skin glow. The flare reads the gel body's snap level
    /// (`FeedbackEngine.snapLevel`) and the stir's share ([`GlowMotion::flare`]), passed in.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct InnerFx {
        pub thickness: f32,
        pub strength: f32,
        pub clarity: f32,
        pub bloom: f32,
        pub motion: f32,
        pub finger: f32,
        pub edge_focus: f32,
    }

    impl Default for InnerFx {
        fn default() -> Self {
            InnerFx {
                thickness: THICKNESS,
                strength: 1.0,
                clarity: CLARITY,
                bloom: 0.0,
                motion: 0.0,
                finger: 0.0,
                edge_focus: 1.0,
            }
        }
    }

    impl InnerFx {
        /// Its optical depth along the limb, 0 clear.
        pub fn tau(&self) -> f32 {
            (1.0 - jm::coerce(self.clarity, 0.0, 1.0)) * TAU_TOP
        }

        pub fn clear(&self) -> bool {
            self.clarity >= 1.0
        }

        /// A flare still running, with the body's snap level `snap` and the stir's share `flare`.
        pub fn animated(&self, snap: f32, flare: f32) -> bool {
            self.motion > 0.0 && flare_at(snap, flare) > 0.0
        }

        /// Its strength this frame.
        pub fn gain(&self, snap: f32, flare: f32) -> f32 {
            if self.motion > 0.0 {
                self.strength * (1.0 + self.motion * 3.0 * flare_at(snap, flare))
            } else {
                self.strength
            }
        }

        /// The shell's thickness per radius this frame.
        pub fn thickness_now(&self, flare: f32) -> f32 {
            if self.motion <= 0.0 {
                return self.thickness;
            }
            jm::min(self.thickness * (1.0 + self.motion * 1.5 * flare), 1.0)
        }
    }

    fn pulse_at(snap: f32) -> f32 {
        if snap < 0.01 {
            0.0
        } else {
            jm::min(snap, PULSE_TOP)
        }
    }

    fn flare_at(snap: f32, flare: f32) -> f32 {
        jm::max(pulse_at(snap), flare)
    }

    /// The share of the limb's way through the shell the eye looks through.
    pub fn way(cz: f32, h: f32, n: f32) -> f32 {
        let c = jm::max(cz, 1e-4);
        let d = if (n - 1.0).abs() < 1e-4 {
            c
        } else {
            powf(c, jm::max(n, 0.0))
        };
        let x = jm::sqrt(0.5 * jm::coerce(h, MIN_SHELL, 1.0)) / d;
        let s = jm::min(x, 1.0);
        if n <= 1.0 {
            return s;
        }
        let xs = jm::min(x, 16.0);
        let soft = xs / powf(1.0 + xs * xs * xs * xs, 0.25);
        s + (soft - s) * jm::min(n - 1.0, 1.0)
    }

    /// The light the shell shows there (the shader's shellGlow).
    pub fn shell_light(cz: f32, h: f32, k: f32, n: f32) -> f32 {
        let s = way(cz, h, n);
        if k < 0.001 {
            s
        } else {
            (1.0 - jm::exp(-k * s)) / (1.0 - jm::exp(-k))
        }
    }

    /// What the shell covers there of what is behind it.
    pub fn shell_cover(cz: f32, h: f32, k: f32, n: f32) -> f32 {
        if k < 0.001 {
            0.0
        } else {
            1.0 - jm::exp(-k * way(cz, h, n))
        }
    }

    /// The dome's normal to the eye `x` radii in from the edge.
    pub fn dome_cos(x: f32) -> f32 {
        let t = 1.0 - jm::coerce(x, 0.0, 1.0);
        jm::sqrt(jm::max(1.0 - t * t, 0.0))
    }

    pub fn thickness_of(depth_pct: i32, falloff_pct: i32) -> i32 {
        jm::round(
            depth_pct.clamp(0, 100) as f32
                * 0.13
                * (1.0 - 0.5 * falloff_pct.clamp(0, 100) as f32 / 100.0),
        )
        .clamp(MIN_THICKNESS_PCT, MAX_THICKNESS_PCT)
    }

    pub fn clarity_of(additive: bool, falloff_pct: i32) -> i32 {
        if additive {
            100
        } else {
            jm::round(CLARITY * 100.0 - 0.4 * falloff_pct.clamp(0, 100) as f32)
        }
    }

    pub fn glow_of(strength_pct: i32, falloff_pct: i32, light_alpha: i32, top: i32) -> i32 {
        jm::round(
            strength_pct.max(0) as f32
                * (light_alpha.clamp(0, 255) as f32 / 255.0)
                * (1.0 + (FALLOFF_GAIN - 1.0) * falloff_pct.clamp(0, 100) as f32 / 100.0),
        )
        .clamp(0, top)
    }

    pub fn falloff_of(falloff_pct: i32, hot_pct: i32) -> i32 {
        falloff_pct
            .clamp(0, 100)
            .max(jm::round(
                hot_pct.clamp(0, 100) as f32 * 0.6 / (FALLOFF_GAIN - 1.0),
            ))
            .clamp(0, 100)
    }

    /// Skin glow thickness's slider steps, ‰: by 1 up to 10, then by 10.
    pub const THICKNESS_STEPS: [i32; 48] = {
        let mut s = [0; 48];
        let mut i = 0;
        while i < 48 {
            s[i] = if i < 9 {
                2 + i as i32
            } else {
                20 + 10 * (i as i32 - 9)
            };
            i += 1;
        }
        s
    };

    /// The slider step nearest `pm`.
    pub fn thickness_step(pm: i32) -> usize {
        let mut best = 0;
        for (i, &st) in THICKNESS_STEPS.iter().enumerate() {
            if (st - pm).abs() < (THICKNESS_STEPS[best] - pm).abs() {
                best = i;
            }
        }
        best
    }

    /// What every skin glow animates by, once a frame.
    #[derive(Clone, Debug)]
    pub struct GlowMotion {
        last_now: i64,
        pub x: f32,
        pub y: f32,
        pub dt: f32,
        pub frame_id: i64,
        last_key: i64,
        pub wants_frames: bool,
        pub idle_frames: bool,
        pub switches: i64,
    }

    impl Default for GlowMotion {
        fn default() -> Self {
            GlowMotion {
                last_now: 0,
                x: f32::NAN,
                y: f32::NAN,
                dt: 16.0,
                frame_id: 0,
                last_key: 0,
                wants_frames: false,
                idle_frames: false,
                switches: 0,
            }
        }
    }

    impl GlowMotion {
        /// A new frame at `now` ms, the finger at (`fx`, `fy`) (NaN none), `hovered` its item (-1 none).
        pub fn frame(&mut self, now: i64, fx: f32, fy: f32, hovered: i64) {
            self.wants_frames = false;
            self.idle_frames = false;
            self.frame_id = self.frame_id.wrapping_add(1);
            self.dt = now.wrapping_sub(self.last_now).clamp(1, 100) as f32;
            if hovered != self.last_key {
                if hovered != -1 && self.last_key != -1 {
                    self.switches = self.switches.wrapping_add(1);
                }
                self.last_key = hovered;
            }
            self.last_now = now;
            self.x = fx;
            self.y = fy;
        }

        /// The stir's share of the flare: the liquid's stir `energy` while it is stepped (`live`).
        pub fn flare(live: bool, energy: f32) -> f32 {
            let e = if live { energy } else { 0.0 };
            if e < 0.01 {
                0.0
            } else {
                e
            }
        }

        /// Takes over from another GlowMotion (the app switching engines): its last frame's time,
        /// frame count, hovered item and switches, so frames count on without a jump.
        pub fn seed(&mut self, now: i64, frame_id: i64, hovered: i64, switches: i64) {
            self.last_now = now;
            self.frame_id = frame_id;
            self.last_key = hovered;
            self.switches = switches;
        }

        /// The last frame's time, ms.
        pub fn now(&self) -> i64 {
            self.last_now
        }

        /// A glow that is `animated` was drawn this frame.
        pub fn drew(&mut self, animated: bool) {
            if animated {
                self.wants_frames = true;
            }
        }
    }
}

/// When the feedback engine rests (swipely's `EngineSleep`).
pub mod sleep {
    use crate::jm;

    pub const ASLEEP: i32 = 0;
    pub const IDLE: i32 = 1;
    pub const AWAKE: i32 = 2;
    pub const QUIET_MS: i64 = 300;
    pub const STIR_REST: f32 = 0.001;
    pub const FLOW_REST: f32 = 0.002;
    pub const DRIFT_STIR: f32 = 0.01;
    pub const DRIFT_FLOW: f32 = 0.06;
    pub const FLUID_REST: f32 = 0.02;
    pub const DRIFT_REST: f32 = 0.12;
    pub const INK_REST: f32 = 0.004;
    pub const MOVED: f32 = 0.05;

    /// Everything's energy as one number, 1 where it stops showing.
    pub fn energy(body: f32, stir: f32, flow: f32, fluid_top: f32, drifts: bool) -> f32 {
        let rest = crate::body::GelBody::REST;
        let f = fluid_top / if drifts { DRIFT_REST } else { FLUID_REST };
        let e = jm::max(body, 0.0) / (rest * rest)
            + jm::max(stir, 0.0) / (if drifts { DRIFT_STIR } else { STIR_REST })
            + flow.abs() / (if drifts { DRIFT_FLOW } else { FLOW_REST })
            + f * f;
        if e.is_nan() {
            f32::MAX
        } else {
            e
        }
    }

    #[derive(Clone, Debug)]
    pub struct EngineSleep {
        /// How the liquid runs this frame.
        pub state: i32,
        /// This frame's energy, for the debug readout.
        pub level: f32,
        frame_id: i64,
        input_at: i64,
        seen_x: f32,
        seen_y: f32,
        skipped_in: i64,
    }

    impl Default for EngineSleep {
        fn default() -> Self {
            EngineSleep {
                state: AWAKE,
                level: 0.0,
                frame_id: i64::MIN,
                input_at: i64::MIN / 2,
                seen_x: f32::NAN,
                seen_y: f32::NAN,
                skipped_in: i64::MIN,
            }
        }
    }

    impl EngineSleep {
        /// A new swipe, or the menu is gone.
        pub fn reset(&mut self) {
            *self = Self::default();
        }

        /// Something pushed the liquid at `now`, ms.
        pub fn input(&mut self, now: i64) {
            self.input_at = now;
        }

        /// Whether a dot now at (`x`, `y`) px, `r` across, moved since it last did.
        pub fn moved(&mut self, x: f32, y: f32, r: f32) -> bool {
            if !self.seen_x.is_nan()
                && (x - self.seen_x).abs() + (y - self.seen_y).abs() <= MOVED * jm::max(r, 1.0)
            {
                return false;
            }
            let first = self.seen_x.is_nan();
            self.seen_x = x;
            self.seen_y = y;
            !first
        }

        /// The state for frame `id` at `now`, ms.
        pub fn frame(&mut self, id: i64, now: i64, pushed: bool, energy: f32, drifts: bool) -> i32 {
            if pushed || (id != self.frame_id && id != self.frame_id.wrapping_add(1)) {
                self.input_at = now;
            }
            let since = now.wrapping_sub(self.input_at);
            let quiet = energy < 1.0 && !(0..QUIET_MS).contains(&since);
            let s = if !quiet {
                AWAKE
            } else if drifts {
                IDLE
            } else {
                ASLEEP
            };
            if id == self.frame_id {
                if s > self.state {
                    self.state = s;
                }
                if energy > self.level {
                    self.level = energy;
                }
            } else {
                self.frame_id = id;
                self.state = s;
                self.level = energy;
            }
            self.state
        }

        /// The sparkles' fluid is left unstepped in frame `id`.
        pub fn skip(&mut self, id: i64) {
            self.skipped_in = id;
        }

        /// Whether the fluid, stepped again in frame `id`, slept until now.
        pub fn resumes(&self, id: i64) -> bool {
            self.skipped_in != i64::MIN && (0..=1).contains(&id.wrapping_sub(self.skipped_in))
        }
    }
}

/// How much the menus' animation may spend (swipely's `AnimQuality`).
pub mod quality {
    /// Modes, as numbers (anything else is a mode swipely doesn't know).
    pub const BATTERY: i32 = 0;
    pub const BALANCED: i32 = 1;
    pub const SMOOTH: i32 = 2;
    pub const CUSTOM: i32 = 3;
    pub const SCREEN: i32 = 120;
    pub const CELLS: [i32; 6] = [24, 32, 40, 56, 64, 80];
    pub const CELLS_DEFAULT: i32 = 40;

    /// The offered detail nearest `cells`.
    pub fn cells_of(cells: i32) -> i32 {
        let mut best = CELLS[0];
        for &c in &CELLS[1..] {
            if (c - cells).abs() < (best - cells).abs() {
                best = c;
            }
        }
        best
    }

    /// A preset's frame cap, liquid rate, sparkle share and liquid detail.
    pub fn preset(mode: i32) -> [i32; 4] {
        match mode {
            BATTERY => [60, 30, 50, 32],
            SMOOTH => [SCREEN, SCREEN, 100, 56],
            _ => [SCREEN, 60, 100, CELLS_DEFAULT],
        }
    }

    pub fn rim_lobes_of(mode: i32) -> i32 {
        match mode {
            BATTERY => 2,
            BALANCED => 3,
            _ => 4,
        }
    }

    pub fn idle_fps_of(mode: i32) -> i32 {
        match mode {
            BATTERY => 30,
            BALANCED => 45,
            _ => SCREEN,
        }
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct AnimQuality {
        pub fps_cap: i32,
        pub liquid_hz: i32,
        pub sparkles: f32,
        pub liquid_cells: i32,
        pub rim_lobes: i32,
        pub liquid_rim: bool,
        pub idle_fps: i32,
    }

    impl Default for AnimQuality {
        fn default() -> Self {
            AnimQuality {
                fps_cap: SCREEN,
                liquid_hz: 60,
                sparkles: 1.0,
                liquid_cells: CELLS_DEFAULT,
                rim_lobes: 3,
                liquid_rim: true,
                idle_fps: 45,
            }
        }
    }

    impl AnimQuality {
        /// Reads `mode`, and with Custom its sliders: frame cap, liquid rate, sparkles %, cells.
        pub fn read(
            &mut self,
            mode: i32,
            fps_cap: i32,
            liquid_hz: i32,
            sparkle_pct: i32,
            cells: i32,
        ) {
            let v = if mode == CUSTOM {
                [fps_cap, liquid_hz, sparkle_pct, cells_of(cells)]
            } else {
                preset(mode)
            };
            self.fps_cap = v[0].clamp(10, SCREEN);
            self.liquid_hz = v[1].clamp(10, SCREEN);
            self.sparkles = v[2].clamp(10, 100) as f32 / 100.0;
            self.liquid_cells = cells_of(v[3]);
            self.rim_lobes = rim_lobes_of(mode);
            self.liquid_rim = mode != BATTERY;
            self.idle_fps = idle_fps_of(mode);
        }

        /// The shortest time between frames while only the drift moves, ms.
        pub fn idle_period_ms(&self) -> f32 {
            crate::jm::max(
                self.frame_period_ms(),
                if self.idle_fps >= SCREEN {
                    0.0
                } else {
                    1000.0 / self.idle_fps.max(10) as f32
                },
            )
        }

        /// The shortest time between the liquid's steps, ms: 0 steps every frame.
        pub fn liquid_step_ms(&self) -> i64 {
            if self.liquid_hz >= SCREEN {
                0
            } else {
                (1000.0 / self.liquid_hz.max(10) as f32 - 1.5) as i64
            }
        }

        /// The shortest time between frames that animate by themselves, ms: 0 every frame.
        pub fn frame_period_ms(&self) -> f32 {
            if self.fps_cap >= SCREEN {
                0.0
            } else {
                1000.0 / self.fps_cap.max(10) as f32
            }
        }
    }
}
