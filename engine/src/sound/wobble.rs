//! The goo dot's wobble as the sound follows it: its bend, vibrato and tremolo.

use super::*;

/// The goo dot's wobble as the sound has it (swipely's `WobbleFollower`).
#[derive(Clone, Debug)]
pub struct WobbleFollower {
    block_s: f32,
    pub s: f32,
    pub c: f32,
    pub core: f32,
    pub core_c: f32,
    pub ring_w: f32,
    pub core_w: f32,
    pub settle_s: f32,
    pub bend: f32,
    pub vib: f32,
    pub trem: f32,
    step_core: f32,
    step_rim: f32,
    step_settle: f32,
    e: f32,
    co: f32,
    si: f32,
    rco: f32,
    rsi: f32,
}

impl WobbleFollower {
    const DRIFT: f32 = 0.04;

    pub fn new(block_s: f32) -> Self {
        Self {
            block_s,
            s: 0.0,
            c: 0.0,
            core: 0.0,
            core_c: 0.0,
            ring_w: 2.0 * PI * 5.0,
            core_w: 2.0 * PI * 5.0,
            settle_s: 0.16,
            bend: 0.0,
            vib: 0.0,
            trem: 0.0,
            step_core: 0.0,
            step_rim: 0.0,
            step_settle: 0.0,
            e: 1.0,
            co: 1.0,
            si: 0.0,
            rco: 1.0,
            rsi: 0.0,
        }
    }

    fn ring(&mut self, core_hz: f32, rim_hz: f32, settle_ms: f32) {
        self.core_w = 2.0 * PI * jm::coerce(core_hz, 0.2, 60.0);
        self.ring_w = 2.0 * PI * jm::coerce(rim_hz, 0.2, 200.0);
        self.settle_s = jm::coerce(settle_ms, 5.0, 10_000.0) / 1000.0;
    }

    /// One plain snap of a body ringing at `hz`, settling over `settle_ms`, with no dot on screen.
    pub fn alone(&mut self, hz: f32, settle_ms: f32) {
        self.ring(hz, hz, settle_ms);
        let v = GelBody::after_kick(
            self.core,
            self.core_c * self.core_w - self.core / self.settle_s,
            self.core_w,
            1.0,
            GelBody::MAX_SWING,
        );
        let rim_v = self.c * self.ring_w - self.s / self.settle_s + self.ring_w;
        self.adopt(self.core, v, hz, self.s, rim_v, hz, settle_ms, 0.0, true);
    }

    /// The dot's body as of `age_s` seconds ago.
    pub fn adopt(
        &mut self,
        core_x: f32,
        core_v: f32,
        core_hz: f32,
        rim_x: f32,
        rim_v: f32,
        rim_hz: f32,
        settle_ms: f32,
        age_s: f32,
        kicked: bool,
    ) {
        self.ring(core_hz, rim_hz, settle_ms);
        let t = jm::coerce(age_s, 0.0, 0.1);
        let d = jm::exp(-t / self.settle_s);
        let q = (core_v + core_x / self.settle_s) / self.core_w;
        let mut cw = jm::cos(self.core_w * t);
        let mut sw = jm::sin(self.core_w * t);
        let nx = d * (core_x * cw + q * sw);
        let nq = d * (q * cw - core_x * sw);
        let rq = (rim_v + rim_x / self.settle_s) / self.ring_w;
        cw = jm::cos(self.ring_w * t);
        sw = jm::sin(self.ring_w * t);
        let ns = d * (rim_x * cw + rq * sw);
        let nc = d * (rq * cw - rim_x * sw);
        if !kicked
            && (nx - self.core).abs()
                + (nq - self.core_c).abs()
                + (ns - self.s).abs()
                + (nc - self.c).abs()
                < Self::DRIFT
        {
            return;
        }
        self.core = nx;
        self.core_c = nq;
        self.s = ns;
        self.c = nc;
    }

    pub fn shape(&mut self) {
        self.bend = self.core;
        self.trem = self.s;
        self.vib = self.c;
    }

    pub fn advance(&mut self) {
        if self.s == 0.0 && self.c == 0.0 && self.core == 0.0 && self.core_c == 0.0 {
            return;
        }
        if self.step_core != self.core_w
            || self.step_rim != self.ring_w
            || self.step_settle != self.settle_s
        {
            self.step_core = self.core_w;
            self.step_rim = self.ring_w;
            self.step_settle = self.settle_s;
            self.e = jm::exp(-self.block_s / self.settle_s);
            self.co = jm::cos(self.core_w * self.block_s);
            self.si = jm::sin(self.core_w * self.block_s);
            self.rco = jm::cos(self.ring_w * self.block_s);
            self.rsi = jm::sin(self.ring_w * self.block_s);
        }
        let nx = self.e * (self.core * self.co + self.core_c * self.si);
        self.core_c = self.e * (self.core_c * self.co - self.core * self.si);
        self.core = nx;
        let ns = self.e * (self.s * self.rco + self.c * self.rsi);
        self.c = self.e * (self.c * self.rco - self.s * self.rsi);
        self.s = ns;
        if self.s.abs() + self.c.abs() + self.core.abs() + self.core_c.abs() < 1e-5 {
            self.s = 0.0;
            self.c = 0.0;
            self.core = 0.0;
            self.core_c = 0.0;
        }
    }

    pub fn reset(&mut self) {
        self.s = 0.0;
        self.c = 0.0;
        self.core = 0.0;
        self.core_c = 0.0;
        self.bend = 0.0;
        self.vib = 0.0;
        self.trem = 0.0;
    }
}
