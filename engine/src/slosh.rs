//! The goo dot's surface liquid: one liquid's state, stepped a frame at a time.
//!
//! Port of swipely `menu/SurfaceMotion.kt` (`Slosh`). Same `f32` maths, order of operations and
//! random numbers (`java.util.Random(11)`'s gaussians), so it gives swipely's numbers
//! (`engine/spec/slosh`). See swipely's comments for what each part does.

use crate::fluid::SurfaceMotion;
use crate::jm::{self, coerce, JRandom};

const PI_F: f32 = std::f64::consts::PI as f32;

/// What the grid liquid ([crate::fluid::FluidCore]) measures of itself (swipely `Slosh.Grid`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Grid {
    pub on: bool,
    pub flow_x: f32,
    pub flow_y: f32,
    pub spin: f32,
    pub kinetic: f32,
}

/// One frame's inputs to [`Slosh::step`]: what moves the liquid, and for how long.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SloshStep {
    pub motion: SurfaceMotion,
    /// The body's and the finger's speed.
    pub body_vx: f32,
    pub body_vy: f32,
    pub finger_vx: f32,
    pub finger_vy: f32,
    /// How many times the menu has switched items so far.
    pub switches: i64,
    pub dt_ms: f32,
    pub with_noise: bool,
    /// What the grid liquid measured, if there is one.
    pub grid: Option<Grid>,
    pub flat: f32,
    pub angle: f32,
}

#[derive(Clone, Debug)]
pub struct Slosh {
    random: JRandom,
    noise: bool,
    last_switches: i64,
    wx: f32,
    wy: f32,
    bx: f32,
    by: f32,
    fvx: f32,
    fvy: f32,
    pfx: f32,
    pfy: f32,
    ntx: f32,
    nty: f32,
    nx: f32,
    ny: f32,
    om: f32,
    theta: f32,
    s1: f32,
    s2: f32,
    r: f32,
    live: f32,

    pub energy: f32,
    pub drift_x: f32,
    pub drift_y: f32,
    pub drift_way: f32,
    pub clock: f32,
    pub slip_x: f32,
    pub slip_y: f32,
    pub vel_x: f32,
    pub vel_y: f32,
    pub flow_x: f32,
    pub flow_y: f32,
    pub offset_x: f32,
    pub offset_y: f32,
    pub time: f32,
    pub warp: f32,
    pub zoom: f32,
    pub m00: f32,
    pub m01: f32,
    pub m10: f32,
    pub m11: f32,
    pub w1x: f32,
    pub w1y: f32,
    pub w2x: f32,
    pub w2y: f32,
}

impl Default for Slosh {
    fn default() -> Self {
        Self::new(11)
    }
}

impl Slosh {
    pub const MAX_STEP: f32 = 0.0095;
    pub const GRID_FLOW: f32 = 1.0;
    pub const GRID_SPIN: f32 = 1.0;
    pub const GRID_ENERGY: f32 = 0.5;
    pub const RIM_STRAIN: f32 = 0.8;
    pub const DRIFT: f32 = 0.12;
    pub const DRIFT_PACE: f32 = 0.142;

    pub fn new(seed: i64) -> Self {
        Self {
            random: JRandom::new(seed),
            noise: true,
            last_switches: i64::MIN,
            wx: 0.0,
            wy: 0.0,
            bx: 0.0,
            by: 0.0,
            fvx: 0.0,
            fvy: 0.0,
            pfx: 0.0,
            pfy: 0.0,
            ntx: 0.0,
            nty: 0.0,
            nx: 0.0,
            ny: 0.0,
            om: 0.0,
            theta: 0.0,
            s1: 0.0,
            s2: 0.0,
            r: 0.0,
            live: 0.0,
            energy: 0.0,
            drift_x: 0.0,
            drift_y: 0.0,
            drift_way: 0.0,
            clock: 0.0,
            slip_x: 0.0,
            slip_y: 0.0,
            vel_x: 0.0,
            vel_y: 0.0,
            flow_x: 0.0,
            flow_y: 0.0,
            offset_x: 0.0,
            offset_y: 0.0,
            time: 0.0,
            warp: 0.0,
            zoom: 1.0,
            m00: 1.0,
            m01: 0.0,
            m10: 0.0,
            m11: 1.0,
            w1x: 0.0,
            w1y: 0.0,
            w2x: 0.0,
            w2y: 0.0,
        }
    }

    /// Its spin now, radians a second.
    pub fn spin(&self) -> f32 {
        self.om
    }

    fn gauss(&mut self) -> f32 {
        if self.noise {
            self.random.next_gaussian() as f32
        } else {
            0.0
        }
    }

    fn ou(&mut self, x: f32, t: f32, s: f32, dt: f32) -> f32 {
        let e = jm::exp(-dt / t);
        x * e + s * jm::sqrt(jm::max(1.0 - e * e, 0.0)) * self.gauss()
    }

    fn lp(x: f32, target: f32, t: f32, dt: f32) -> f32 {
        x + (target - x) * (1.0 - jm::exp(-dt / jm::max(t, 1e-4)))
    }

    fn soft(len: f32, c: f32) -> f32 {
        c / jm::sqrt(c * c + len * len)
    }

    /// One frame of `a.dt_ms` ms (swipely `Slosh.step`).
    pub fn step(&mut self, a: &SloshStep) {
        self.noise = a.with_noise;
        let total = coerce(a.dt_ms, 1.0, 100.0) / 1000.0;
        let switched = self.last_switches != i64::MIN && a.switches != self.last_switches;
        self.last_switches = a.switches;
        let n = std::cmp::max(jm::ceil(total / Self::MAX_STEP) as i32, 1);
        let h = total / n as f32;
        for i in 0..n {
            self.sub(a, switched && i == 0, h);
        }
    }

    /// A sub-step of `dt` s of the frame `a`; `switched` on the first after an item switch.
    fn sub(&mut self, a: &SloshStep, switched: bool, dt: f32) {
        let m = &a.motion;
        let (vx, vy) = (a.body_vx, a.body_vy);
        // The grid's measures count only while it's on.
        let on = a.grid.as_ref().filter(|g| g.on);
        self.carry(m, (vx, vy), (a.finger_vx, a.finger_vy), dt, on);
        self.stir(m, vx, vy, dt, on);
        self.turn(m, vx, vy, switched, dt, on);
        self.warp_surface(m, a.flat, a.angle, dt);
    }

    /// The liquid lagging the body (`v`) and pushed by the finger (`f`), and its flow.
    fn carry(
        &mut self,
        m: &SurfaceMotion,
        v: (f32, f32),
        f: (f32, f32),
        dt: f32,
        on: Option<&Grid>,
    ) {
        let lp = Self::lp;
        let g = m.slosh;
        let tau = jm::max(m.settle_ms, 50.0) / 1000.0;
        let (vx, vy) = v;
        let (fx, fy) = f;
        let d_x = vx - self.wx;
        let d_y = vy - self.wy;
        let rate = 1.0 / tau + jm::hypot(d_x, d_y) / 2.0;
        let k_s = 1.0 - jm::exp(-rate * dt);
        self.wx += d_x * k_s;
        self.wy += d_y * k_s;
        let vsx = self.wx - 0.5 * vx;
        let vsy = self.wy - 0.5 * vy;

        self.fvx = lp(self.fvx, fx, 0.08, dt);
        self.fvy = lp(self.fvy, fy, 0.08, dt);
        let fk = m.drive * 0.7 * Self::soft(jm::hypot(self.fvx, self.fvy) * 0.7, 2.0);
        let tau_b = jm::max(m.inertia_ms, 10.0) / 1000.0;
        self.bx = lp(self.bx, vsx, tau_b, dt);
        self.by = lp(self.by, vsy, tau_b, dt);
        self.pfx = lp(self.pfx, self.fvx * fk, tau_b, dt);
        self.pfy = lp(self.pfy, self.fvy * fk, tau_b, dt);
        self.live = lp(self.live, if on.is_some() { 1.0 } else { 0.0 }, 0.12, dt);
        let mut cx = self.bx;
        let mut cy = self.by;
        let mut px = self.pfx;
        let mut py = self.pfy;
        if let Some(gr) = on {
            cx += (vsx + gr.flow_x * Self::GRID_FLOW - self.bx) * self.live;
            cy += (vsy + gr.flow_y * Self::GRID_FLOW - self.by) * self.live;
            px *= 1.0 - self.live;
            py *= 1.0 - self.live;
        }
        let rx = g * (0.5 * vsx + 0.5 * cx) + px;
        let ry = g * (0.5 * vsy + 0.5 * cy) + py;
        let kf = Self::soft(jm::hypot(rx, ry), 6.0);
        self.flow_x = rx * kf;
        self.flow_y = ry * kf;
    }

    /// How stirred the liquid is (its energy, from slipping against the body and the grid's
    /// flow), and its random drift, faster the more stirred.
    fn stir(&mut self, m: &SurfaceMotion, vx: f32, vy: f32, dt: f32, on: Option<&Grid>) {
        let lp = Self::lp;
        let g = m.slosh;
        let tau = jm::max(m.settle_ms, 50.0) / 1000.0;
        let br = m.drift;
        let tb = m.turbulence;
        self.slip_x = g * (self.wx - vx);
        self.slip_y = g * (self.wy - vy);
        let sl = g * jm::hypot(self.wx - vx, self.wy - vy);
        let q = sl * sl / (sl * sl + 9.0);
        let a = 1.0 / tau;
        let b = jm::max(SurfaceMotion::CALM_CURVE * m.curve / tau, -0.85 * a);
        let e = jm::exp(-a * dt);
        let decayed = a * self.energy * e / (a + b * self.energy * (1.0 - e));
        self.energy = if q > decayed {
            lp(decayed, q, 0.05, dt)
        } else {
            decayed
        };
        if let Some(gr) = on {
            let k = gr.kinetic * Self::GRID_ENERGY;
            self.energy += (k / (k + 1.0) - self.energy) * self.live;
        }

        let ns = 0.12 * br * (1.0 + 6.0 * tb * self.energy);
        self.ntx = self.ou(self.ntx, 1.2, ns, dt);
        self.nty = self.ou(self.nty, 1.2, ns, dt);
        self.nx = lp(self.nx, self.ntx, 0.15, dt);
        self.ny = lp(self.ny, self.nty, 0.15, dt);
        self.vel_x = self.flow_x + self.nx;
        self.vel_y = self.flow_y + self.ny;

        self.drift_x = self.nx;
        self.drift_y = self.ny;
        self.drift_way = jm::atan2(self.nty, self.ntx);
    }

    /// The liquid's turning: the grid's spin, and a kick round on a switch.
    fn turn(
        &mut self,
        m: &SurfaceMotion,
        vx: f32,
        vy: f32,
        switched: bool,
        dt: f32,
        on: Option<&Grid>,
    ) {
        let lp = Self::lp;
        let g = m.slosh;
        let tau = jm::max(m.settle_ms, 50.0) / 1000.0;
        let tb = m.turbulence;
        let mut om_t = 0.0;
        if let Some(gr) = on {
            om_t = gr.spin * Self::GRID_SPIN * tb * self.live;
        }
        if switched {
            let cross = self.vel_x * vy - self.vel_y * vx;
            let turn = match on {
                Some(gr) if gr.spin.abs() > 1e-4 => {
                    if gr.spin > 0.0 {
                        1.0
                    } else {
                        -1.0
                    }
                }
                _ if cross.abs() > 1e-9 => {
                    if cross > 0.0 {
                        1.0
                    } else {
                        -1.0
                    }
                }
                _ if self.om < 0.0 => -1.0,
                _ => 1.0,
            };
            self.om += turn * 2.5 * tb * g;
        }
        self.om = coerce(lp(self.om, om_t, 0.25 + 0.3 * tau, dt), -3.0, 3.0);
    }

    /// The surface's pattern moved by the flow and drift: its strain, turn and zoom, and the
    /// warp layers' offsets.
    fn warp_surface(&mut self, m: &SurfaceMotion, flat: f32, angle: f32, dt: f32) {
        let lp = Self::lp;
        let br = m.drift;
        let tb = m.turbulence;
        let kfx = self.flow_x;
        let kfy = self.flow_y;
        let knx = self.nx;
        let kny = self.ny;
        let ke = self.energy;
        let ko = self.om;
        let kvx = kfx + knx;
        let kvy = kfy + kny;
        self.theta = (self.theta + ko * dt) % (2.0 * PI_F);

        let vl = jm::hypot(kvx, kvy);
        let phi = jm::atan2(kvy, kvx);
        let amp = 0.35 * tb * (1.0 + 1.5 * m.squash) * vl / (vl + 2.0);
        let rim_k = crate::tune::get(crate::tune::K::SLOSH_RIM_STRAIN) * flat * jm::min(tb, 1.0);
        let t1 = -amp * jm::cos(2.0 * phi) - rim_k * jm::cos(2.0 * angle);
        let t2 = -amp * jm::sin(2.0 * phi) - rim_k * jm::sin(2.0 * angle);
        self.s1 = lp(self.s1, t1, 0.04, dt);
        self.s2 = lp(self.s2, t2, 0.04, dt);
        let sq = jm::hypot(self.s1, self.s2);
        if sq > 0.45 {
            self.s1 *= 0.45 / sq;
            self.s2 *= 0.45 / sq;
        }

        self.zoom = 1.0 + 3.0 * m.finer * ke;
        let inv = 1.0 / jm::sqrt(jm::max(1.0 - self.s1 * self.s1 - self.s2 * self.s2, 0.05));
        let c = jm::cos(self.theta);
        let s = jm::sin(self.theta);
        let a00 = (1.0 + self.s1) * inv;
        let a01 = self.s2 * inv;
        let a11 = (1.0 - self.s1) * inv;
        self.m00 = a00 * c + a01 * s;
        self.m01 = -a00 * s + a01 * c;
        self.m10 = a01 * c + a11 * s;
        self.m11 = -a01 * s + a11 * c;
        self.offset_x =
            (self.offset_x + self.zoom * (self.m00 * kvx + self.m01 * kvy) * dt) % 256.0;
        self.offset_y =
            (self.offset_y + self.zoom * (self.m10 * kvx + self.m11 * kvy) * dt) % 256.0;

        self.r = lp(
            self.r,
            knx * 6.7 * (1.0 + 4.0 * ke) / (1.0 + 6.0 * tb * ke),
            0.3,
            dt,
        );
        self.time = coerce(self.time + (self.r - self.time / 20.0) * dt, -40.0, 40.0);
        self.clock = (self.clock
            + (jm::min(jm::hypot(self.nx, self.ny) / Self::DRIFT_PACE, 2.0) + 1.5 * self.energy)
                * dt)
            % 600.0;

        let fl = 0.8 * ke / (jm::hypot(kfx, kfy) + 0.5);
        let n1x = -kny * 1.25 - kfy * fl;
        let n1y = knx * 1.25 + kfx * fl;
        let n2x = -knx * 1.25 - kfx * fl;
        let n2y = -kny * 1.25 - kfy * fl;
        self.w1x = (self.w1x + (0.6 * kvx - kvy * 0.3 + n1x) * 1.7 * dt) % 256.0;
        self.w1y = (self.w1y + (0.6 * kvy + kvx * 0.3 + n1y) * 1.7 * dt) % 256.0;
        self.w2x = (self.w2x + (-0.4 * kvx + n2x) * 3.9 * dt) % 256.0;
        self.w2y = (self.w2y + (-0.4 * kvy + n2y) * 3.9 * dt) % 256.0;
        self.warp = tb * (0.06 * br + ke);
    }

    /// Whether it moves this frame: drifting or flowing.
    pub fn moves(&self, m: &SurfaceMotion) -> bool {
        m.drift > 0.0 || self.energy > 0.001 || self.flow_x.abs() + self.flow_y.abs() > 0.002
    }
}
