//! What every voice goes through at the end: the speaker-safe low cut and a small room.

use super::*;

/// The speaker-safe low cut (swipely's `LowCut`): a fourth-order Butterworth high-pass.
#[derive(Clone, Debug)]
pub struct LowCut {
    c: [f32; 10],
    z: [f32; 4],
}

impl Default for LowCut {
    fn default() -> Self {
        Self::new(crate::tune::get(crate::tune::K::LOW_CUT_HZ), SR as f32)
    }
}

impl LowCut {
    pub const HZ: f32 = 140.0;

    pub fn new(hz: f32, sr: f32) -> Self {
        let qs = [0.5412f32, 1.3066];
        let w = 2.0 * std::f64::consts::PI * hz as f64 / sr as f64;
        let cw = w.cos() as f32;
        let sw = w.sin() as f32;
        let mut c = [0.0f32; 10];
        for s in 0..2 {
            let alpha = sw / (2.0 * qs[s]);
            let a0 = 1.0 + alpha;
            let b0 = (1.0 + cw) / 2.0 / a0;
            c[5 * s] = b0;
            c[5 * s + 1] = -2.0 * b0;
            c[5 * s + 2] = b0;
            c[5 * s + 3] = -2.0 * cw / a0;
            c[5 * s + 4] = (1.0 - alpha) / a0;
        }
        Self { c, z: [0.0; 4] }
    }

    pub fn process(&mut self, x: &mut [f32], frames: usize) {
        for s in 0..2 {
            let (b0, b1, b2, a1, a2) = (
                self.c[5 * s],
                self.c[5 * s + 1],
                self.c[5 * s + 2],
                self.c[5 * s + 3],
                self.c[5 * s + 4],
            );
            let mut z1 = self.z[2 * s];
            let mut z2 = self.z[2 * s + 1];
            for v in x.iter_mut().take(frames) {
                let i = *v;
                let y = b0 * i + z1;
                z1 = b1 * i - a1 * y + z2;
                z2 = b2 * i - a2 * y;
                *v = y;
            }
            self.z[2 * s] = if z1.abs() < 1e-20 { 0.0 } else { z1 };
            self.z[2 * s + 1] = if z2.abs() < 1e-20 { 0.0 } else { z2 };
        }
    }

    pub fn clear(&mut self) {
        self.z = [0.0; 4];
    }
}

/// A small room (swipely's `Reverb`).
#[derive(Clone, Debug)]
pub struct Reverb {
    buf_l: Vec<Vec<f32>>,
    buf_r: Vec<Vec<f32>>,
    idx_l: [usize; 4],
    idx_r: [usize; 4],
    st_l: [f32; 4],
    st_r: [f32; 4],
    ap_l: Vec<Vec<f32>>,
    ap_r: Vec<Vec<f32>>,
    ai_l: [usize; 2],
    ai_r: [usize; 2],
    pub room: f32,
    pub tail: f32,
}

impl Default for Reverb {
    fn default() -> Self {
        Self::new(SR)
    }
}

impl Reverb {
    pub fn new(sr: i32) -> Self {
        let combs: Vec<usize> = [1116, 1188, 1277, 1356]
            .iter()
            .map(|c| (c * sr / 44_100) as usize)
            .collect();
        let aps: Vec<usize> = [556, 441]
            .iter()
            .map(|a| (a * sr / 44_100) as usize)
            .collect();
        Self {
            buf_l: combs.iter().map(|&n| vec![0.0; n]).collect(),
            buf_r: combs.iter().map(|&n| vec![0.0; n + 23]).collect(),
            idx_l: [0; 4],
            idx_r: [0; 4],
            st_l: [0.0; 4],
            st_r: [0.0; 4],
            ap_l: aps.iter().map(|&n| vec![0.0; n]).collect(),
            ap_r: aps.iter().map(|&n| vec![0.0; n + 23]).collect(),
            ai_l: [0; 2],
            ai_r: [0; 2],
            room: 0.5,
            tail: 0.0,
        }
    }

    pub fn clear(&mut self) {
        for b in self
            .buf_l
            .iter_mut()
            .chain(self.buf_r.iter_mut())
            .chain(self.ap_l.iter_mut())
            .chain(self.ap_r.iter_mut())
        {
            b.fill(0.0);
        }
        self.st_l = [0.0; 4];
        self.st_r = [0.0; 4];
        self.tail = 0.0;
    }

    pub fn process(&mut self, input: &[f32], l: &mut [f32], r: &mut [f32], frames: usize) {
        let fb = 0.7 + 0.28 * jm::coerce(self.room, 0.0, 1.0);
        let damp = 0.3f32;
        let mut peak = 0.0f32;
        for i in 0..frames {
            let x = input[i] * 0.25;
            let mut ol = 0.0f32;
            let mut orr = 0.0f32;
            for c in 0..4 {
                let bl = &mut self.buf_l[c];
                let yl = bl[self.idx_l[c]];
                self.st_l[c] = yl * (1.0 - damp) + self.st_l[c] * damp;
                bl[self.idx_l[c]] = x + self.st_l[c] * fb;
                self.idx_l[c] = (self.idx_l[c] + 1) % bl.len();
                ol += yl;
                let br = &mut self.buf_r[c];
                let yr = br[self.idx_r[c]];
                self.st_r[c] = yr * (1.0 - damp) + self.st_r[c] * damp;
                br[self.idx_r[c]] = x + self.st_r[c] * fb;
                self.idx_r[c] = (self.idx_r[c] + 1) % br.len();
                orr += yr;
            }
            for a in 0..2 {
                let bl = &mut self.ap_l[a];
                let bv = bl[self.ai_l[a]];
                bl[self.ai_l[a]] = ol + bv * 0.5;
                ol = bv - ol;
                self.ai_l[a] = (self.ai_l[a] + 1) % bl.len();
                let br = &mut self.ap_r[a];
                let bw = br[self.ai_r[a]];
                br[self.ai_r[a]] = orr + bw * 0.5;
                orr = bw - orr;
                self.ai_r[a] = (self.ai_r[a] + 1) % br.len();
            }
            l[i] += ol;
            r[i] += orr;
            peak = jm::max(peak, ol.abs() + x.abs());
        }
        self.tail = peak;
    }
}
