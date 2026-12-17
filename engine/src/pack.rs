//! Values by name, packed into bytes: how an app talks to an engine it loaded as a separate file
//! ([`crate::link`]).
//!
//! Every value crosses with its name, so the two sides never have to agree on how a struct is laid
//! out in memory. An engine with a new input gives it its default when the app doesn't send it; an
//! app sending a name the engine no longer has is ignored. So the app and the engine file can be
//! built from different engine versions, as long as both speak this format ([`API`]).
//!
//! The format: entries one after another, each its name (a length byte, then UTF-8), a kind byte,
//! then the value, little-endian: `F` an f32, `I` an i64, `B` a byte, `FS`/`IS` a u32 count and
//! that many f32s / i32s.

use crate::fluid::{FluidInput, FluidLook, FluidOutput, SurfaceMotion};
use crate::material::LiquidPhysics;
use crate::slosh::{Grid, Slosh};

/// The version of this format and of [`crate::link::Api`]. Bump it only when either changes in
/// a way an older app or engine can't read: new names never need it.
pub const API: u32 = 1;

const F: u8 = 0;
const I: u8 = 1;
const B: u8 = 2;
const FS: u8 = 3;
const IS: u8 = 4;

/// Values being packed.
#[derive(Clone, Debug, Default)]
pub struct Pack {
    buf: Vec<u8>,
}

impl Pack {
    pub fn new() -> Pack {
        Pack::default()
    }
    pub fn clear(&mut self) {
        self.buf.clear();
    }
    pub fn bytes(&self) -> &[u8] {
        &self.buf
    }
    fn name(&mut self, pre: &str, name: &str, kind: u8) {
        // Names are short field paths; a longer one would be cut and not found.
        let n = (pre.len() + name.len()).min(255);
        self.buf.push(n as u8);
        let at = self.buf.len();
        self.buf.extend_from_slice(pre.as_bytes());
        self.buf.extend_from_slice(name.as_bytes());
        self.buf.truncate(at + n);
        self.buf.push(kind);
    }
    pub fn f(&mut self, pre: &str, name: &str, v: f32) {
        self.name(pre, name, F);
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    pub fn i(&mut self, pre: &str, name: &str, v: i64) {
        self.name(pre, name, I);
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    pub fn b(&mut self, pre: &str, name: &str, v: bool) {
        self.name(pre, name, B);
        self.buf.push(v as u8);
    }
    pub fn fs(&mut self, pre: &str, name: &str, v: &[f32]) {
        self.name(pre, name, FS);
        self.buf.extend_from_slice(&(v.len() as u32).to_le_bytes());
        for x in v {
            self.buf.extend_from_slice(&x.to_le_bytes());
        }
    }
    pub fn is(&mut self, pre: &str, name: &str, v: &[i32]) {
        self.name(pre, name, IS);
        self.buf.extend_from_slice(&(v.len() as u32).to_le_bytes());
        for x in v {
            self.buf.extend_from_slice(&x.to_le_bytes());
        }
    }
    /// Text (UTF-8), packed as an `IS` list of one byte each.
    pub fn text(&mut self, pre: &str, name: &str, v: &str) {
        let bytes: Vec<i32> = v.bytes().map(i32::from).collect();
        self.is(pre, name, &bytes);
    }
}

/// One packed value, as read.
#[derive(Clone, Copy, Debug)]
pub enum Val<'a> {
    F(f32),
    I(i64),
    B(bool),
    /// Little-endian f32s / i32s, still as bytes.
    Fs(&'a [u8]),
    Is(&'a [u8]),
}

impl<'a> Val<'a> {
    pub fn f32(&self) -> Option<f32> {
        match *self {
            Val::F(v) => Some(v),
            Val::I(v) => Some(v as f32),
            Val::B(v) => Some(v as u8 as f32),
            _ => None,
        }
    }
    pub fn i64(&self) -> Option<i64> {
        match *self {
            Val::I(v) => Some(v),
            Val::F(v) => Some(v as i64),
            Val::B(v) => Some(v as i64),
            _ => None,
        }
    }
    pub fn bool(&self) -> Option<bool> {
        match *self {
            Val::B(v) => Some(v),
            Val::I(v) => Some(v != 0),
            Val::F(v) => Some(v != 0.0),
            _ => None,
        }
    }
    /// The f32 list (an i32 list reads as f32s).
    pub fn f32s(&self) -> impl Iterator<Item = f32> + 'a {
        let (bytes, int) = match *self {
            Val::Fs(b) => (b, false),
            Val::Is(b) => (b, true),
            _ => (&[][..], false),
        };
        bytes.as_chunks::<4>().0.iter().map(move |&b| {
            if int {
                i32::from_le_bytes(b) as f32
            } else {
                f32::from_le_bytes(b)
            }
        })
    }
    /// The i32 list (an f32 list reads as i32s).
    pub fn i32s(&self) -> impl Iterator<Item = i32> + 'a {
        let (bytes, float) = match *self {
            Val::Is(b) => (b, false),
            Val::Fs(b) => (b, true),
            _ => (&[][..], false),
        };
        bytes.as_chunks::<4>().0.iter().map(move |&b| {
            if float {
                f32::from_le_bytes(b) as i32
            } else {
                i32::from_le_bytes(b)
            }
        })
    }
    /// How many values a list holds (1 for a single value).
    pub fn len(&self) -> usize {
        match *self {
            Val::Fs(b) | Val::Is(b) => b.len() / 4,
            _ => 1,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// The list as text (see [`Pack::text`]).
    pub fn text(&self) -> String {
        let bytes: Vec<u8> = self.i32s().map(|c| c.clamp(0, 255) as u8).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

/// Reads packed `bytes`, giving each name and value to `each`. Err when the bytes end early or
/// hold a kind this format doesn't have (what came before was still given).
pub fn read<'a>(bytes: &'a [u8], mut each: impl FnMut(&'a str, Val<'a>)) -> Result<(), String> {
    let mut at = 0usize;
    let take = |at: &mut usize, n: usize| -> Result<&'a [u8], String> {
        let s = bytes
            .get(*at..*at + n)
            .ok_or_else(|| "packed values end early".to_string())?;
        *at += n;
        Ok(s)
    };
    while at < bytes.len() {
        let n = take(&mut at, 1)?[0] as usize;
        let name =
            std::str::from_utf8(take(&mut at, n)?).map_err(|_| "a name isn't UTF-8".to_string())?;
        let kind = take(&mut at, 1)?[0];
        let four = |s: &[u8]| [s[0], s[1], s[2], s[3]];
        let v = match kind {
            F => Val::F(f32::from_le_bytes(four(take(&mut at, 4)?))),
            I => {
                let s = take(&mut at, 8)?;
                Val::I(i64::from_le_bytes([
                    s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
                ]))
            }
            B => Val::B(take(&mut at, 1)?[0] != 0),
            FS | IS => {
                let count = u32::from_le_bytes(four(take(&mut at, 4)?)) as usize;
                let s = take(&mut at, count.checked_mul(4).ok_or("a list is too long")?)?;
                if kind == FS {
                    Val::Fs(s)
                } else {
                    Val::Is(s)
                }
            }
            k => return Err(format!("unknown kind {k} for {name}")),
        };
        each(name, v);
    }
    Ok(())
}

/// A struct whose fields cross by name.
pub trait Fields {
    /// Packs every field, each name after `pre` (e.g. `"look."`).
    fn put(&self, p: &mut Pack, pre: &str);
    /// Sets the field `name` (without the prefix) from `v`. False when it has no such field.
    fn take(&mut self, name: &str, v: &Val) -> bool;
}

#[doc(hidden)]
pub fn copy_f32s(dst: &mut [f32], v: &Val) {
    for (d, s) in dst.iter_mut().zip(v.f32s()) {
        *d = s;
    }
}

/// `fields!(Type { kind name, ... } nested { name: prefix, ... })`: implements [`Fields`].
/// Kinds: `f` f32, `i` i32, `l` i64, `u` usize, `b` bool, `fa` a fixed f32 array, `iv` a `Vec<i32>`.
macro_rules! fields {
    ($t:ty { $($kind:ident $name:ident),* $(,)? } $(nested { $($sub:ident),* $(,)? })?) => {
        impl $crate::pack::Fields for $t {
            fn put(&self, p: &mut $crate::pack::Pack, pre: &str) {
                $( fields!(@put $kind, self, p, pre, $name); )*
                $($(
                    let sub = [pre, stringify!($sub), "."].concat();
                    $crate::pack::Fields::put(&self.$sub, p, &sub);
                )*)?
            }
            fn take(&mut self, name: &str, v: &$crate::pack::Val) -> bool {
                $($(
                    if let Some(rest) = name.strip_prefix(concat!(stringify!($sub), ".")) {
                        return $crate::pack::Fields::take(&mut self.$sub, rest, v);
                    }
                )*)?
                match name {
                    $( stringify!($name) => fields!(@take $kind, self, v, $name), )*
                    _ => false,
                }
            }
        }
    };
    (@put f, $s:ident, $p:ident, $pre:ident, $n:ident) => { $p.f($pre, stringify!($n), $s.$n) };
    (@put i, $s:ident, $p:ident, $pre:ident, $n:ident) => { $p.i($pre, stringify!($n), $s.$n as i64) };
    (@put l, $s:ident, $p:ident, $pre:ident, $n:ident) => { $p.i($pre, stringify!($n), $s.$n) };
    (@put u, $s:ident, $p:ident, $pre:ident, $n:ident) => { $p.i($pre, stringify!($n), $s.$n as i64) };
    (@put b, $s:ident, $p:ident, $pre:ident, $n:ident) => { $p.b($pre, stringify!($n), $s.$n) };
    (@put fa, $s:ident, $p:ident, $pre:ident, $n:ident) => { $p.fs($pre, stringify!($n), &$s.$n) };
    (@put iv, $s:ident, $p:ident, $pre:ident, $n:ident) => { $p.is($pre, stringify!($n), &$s.$n) };
    (@take f, $s:ident, $v:ident, $n:ident) => { $v.f32().map(|x| $s.$n = x).is_some() };
    (@take i, $s:ident, $v:ident, $n:ident) => { $v.i64().map(|x| $s.$n = x as i32).is_some() };
    (@take l, $s:ident, $v:ident, $n:ident) => { $v.i64().map(|x| $s.$n = x).is_some() };
    (@take u, $s:ident, $v:ident, $n:ident) => { $v.i64().map(|x| $s.$n = x.max(0) as usize).is_some() };
    (@take b, $s:ident, $v:ident, $n:ident) => { $v.bool().map(|x| $s.$n = x).is_some() };
    (@take fa, $s:ident, $v:ident, $n:ident) => {{ $crate::pack::copy_f32s(&mut $s.$n, $v); true }};
    (@take iv, $s:ident, $v:ident, $n:ident) => {{ $s.$n.clear(); $s.$n.extend($v.i32s()); true }};
}

pub(crate) use fields;

fields!(SurfaceMotion {
    f slosh, f settle_ms, f curve, f inertia_ms, f drift, f turbulence, f finer, f drive, f squash,
});

fields!(FluidLook {
    f density, f brightness, f size, f twinkle, f ink, f ink_pour, f ink_diffusion, f flake_gloss,
    f flake_reflect, f flake_glow, f half_x, f half_y, f half_z, f pearl, f surface_from_liquid,
    f compress, f see_through, b depth_glow, b flow_glow, b flow_clear, f cloud, f soft_edges,
    f wave, f drag, f viscosity, f flow_index, f shear, f shear_time,
} nested { motion });

// The input's shared shapes (domain, floor, marks, region) are sent apart, only when they change:
// see `link::RemoteFluid`.
fields!(FluidInput {
    f cx, f cy, f r, i shape, f squash, f angle, fa parts, u part_n, i base_color, i ink_color,
    f sparkles, f finger_x, f finger_y, f finger_vx, f finger_vy, f body_vx, f body_vy,
    fa tick_ax, fa tick_ay, u tick_n, f drift_x, f drift_y, f drift_way, f dt, f slow, i cells,
    b fresh, b forget, fa rim, b want_push, f pour_x, f pour_y, f shift_x, f shift_y, i most_cells,
    f move_swirls, f move_slosh, f swirl_burst, f shallow, f shallow_drag, f shallow_soft,
    f shallow_rise,
} nested { look });

fields!(FluidOutput {
    iv glints, iv height, iv liquid, iv ink, f ink_unrest, b glints_drawn, b height_drawn,
    b liquid_drawn, b ink_drawn, f reach, i cells, f top, f swirl, f flow_x, f flow_y, f core_x,
    f core_y, f kinetic, f curl, f shear, fa glint_ev, u glint_n, fa wall_ev, u wall_n, fa push,
    i cells_x, i cells_y, i glint_cols, i glint_rows, f glint_cell, f reach_x, f reach_y,
});

fields!(LiquidPhysics {
    i density, i viscosity, i flow, i temperature, i slip, i grip, i eddies,
});

fields!(Grid { b on, f flow_x, f flow_y, f spin, f kinetic });

fields!(crate::pushes::Feel { f r, f carry, f move_swirls, f typing, f stirred });

fields!(crate::pushes::Finger { f x, f y, f vx, f vy });

// What the app reads of the surface liquid after a step (its own state stays in the engine).
fields!(Slosh {
    f energy, f drift_x, f drift_y, f drift_way, f clock, f slip_x, f slip_y, f vel_x, f vel_y,
    f flow_x, f flow_y, f offset_x, f offset_y, f time, f warp, f zoom, f m00, f m01, f m10, f m11,
    f w1x, f w1y, f w2x, f w2y,
});

/// Packs all of `x`'s fields with no prefix.
pub fn pack<T: Fields>(x: &T) -> Pack {
    let mut p = Pack::new();
    x.put(&mut p, "");
    p
}

/// Sets `x`'s fields from packed `bytes`; the names it doesn't have are counted.
pub fn unpack<T: Fields>(x: &mut T, bytes: &[u8]) -> Result<usize, String> {
    let mut unknown = 0;
    read(bytes, |n, v| {
        if !x.take(n, &v) {
            unknown += 1;
        }
    })?;
    Ok(unknown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_cross_by_name() {
        let mut i = FluidInput {
            cx: 3.5,
            cells: 42,
            fresh: true,
            part_n: 2,
            ..FluidInput::default()
        };
        i.look.density = 7.0;
        i.look.motion.drift = 0.25;
        i.tick_ax[3] = -1.5;
        let p = pack(&i);
        let mut back = FluidInput::default();
        assert_eq!(unpack(&mut back, p.bytes()), Ok(0));
        assert_eq!(back.cx, 3.5);
        assert_eq!(back.cells, 42);
        assert!(back.fresh);
        assert_eq!(back.part_n, 2);
        assert_eq!(back.look.density, 7.0);
        assert_eq!(back.look.motion.drift, 0.25);
        assert_eq!(back.tick_ax[3], -1.5);
    }

    #[test]
    fn unknown_names_are_counted_and_missing_ones_kept() {
        let mut p = Pack::new();
        p.f("", "cx", 2.0);
        p.f("", "no_such_thing", 1.0);
        p.f("look.", "nope", 1.0);
        let mut i = FluidInput {
            cy: 9.0,
            ..FluidInput::default()
        };
        assert_eq!(unpack(&mut i, p.bytes()), Ok(2));
        assert_eq!(i.cx, 2.0);
        assert_eq!(i.cy, 9.0);
    }

    #[test]
    fn lists_and_text_round_trip() {
        let o = FluidOutput {
            liquid: vec![1, -2, 0x7fff_ffff],
            push: [1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            ..FluidOutput::default()
        };
        let mut back = FluidOutput::default();
        unpack(&mut back, pack(&o).bytes()).unwrap();
        assert_eq!(back.liquid, o.liquid);
        assert_eq!(back.push, o.push);
        let mut p = Pack::new();
        p.text("", "t", "engine 1.2");
        read(p.bytes(), |_, v| assert_eq!(v.text(), "engine 1.2")).unwrap();
    }

    #[test]
    fn a_cut_short_pack_is_an_error() {
        let p = pack(&FluidInput::default());
        let cut = &p.bytes()[..p.bytes().len() - 2];
        assert!(unpack(&mut FluidInput::default(), cut).is_err());
    }
}
