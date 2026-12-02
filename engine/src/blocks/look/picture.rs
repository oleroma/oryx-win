//! 🟩 Pictures: the stuff on a shape packed into images for the shader.

use crate::blocks::field::Liquid;
use crate::blocks::grid::Grid;
use crate::jm::{self, coerce_i};

fn argb(a: i32, r: i32, g: i32, b: i32) -> i32 {
    (((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32) as i32
}

/// The flow as a picture: red across and green down (128 still, `127 / vel` a unit of speed), blue the
/// glow `glow` when given. A wall cell shows its nearest open cell (`near`, -1 for itself). A flow faster
/// than the picture holds is held to its top speed: with `soft` 0 each way is cut off on its own (a
/// patch of fast flow reads as one flat speed, with a hard edge); above 0 the speed eases into the top
/// along its own way (`jm::soft_limit`), so fast swirls keep their shape.
pub fn flow_picture(
    gr: &Grid,
    l: &Liquid,
    near: &[i32],
    glow: Option<&[f32]>,
    vel: f32,
    soft: f32,
    out: &mut [i32],
) {
    let ev = 127.0 / vel;
    for k in 0..gr.w * gr.wy {
        let s = if near[k] < 0 { k } else { near[k] as usize };
        let (mut u, mut v) = (l.u[s] * ev, l.v[s] * ev);
        if soft > 0.0 {
            let m = jm::hypot(u, v);
            if m > 0.0 {
                let keep = jm::soft_limit(m, 127.0, soft) / m;
                u *= keep;
                v *= keep;
            }
        }
        let r = coerce_i((128.0 + u) as i32, 1, 255);
        let g = coerce_i((128.0 + v) as i32, 1, 255);
        let b = match glow {
            Some(shed) => coerce_i((shed[s] * 255.0 + 0.5) as i32, 0, 255),
            None => 0,
        };
        out[k] = argb(0xFF, r, g, b);
    }
}
