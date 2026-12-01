//! What the generated shader code (goo.rs) runs on: the shader languages' vectors and built-ins, in
//! Rust, so the code reads as the shader does. Each built-in takes what AGSL's and HLSL's take: a
//! number or a vector, and where they allow it a number for a vector (max(v, 0.0)).

use std::ops::{
    Add, AddAssign, Div, DivAssign, Index, IndexMut, Mul, MulAssign, Neg, Sub, SubAssign,
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V2 {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V4 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl V2 {
    pub const fn new(x: f32, y: f32) -> V2 {
        V2 { x, y }
    }
}
impl V3 {
    pub const fn new(x: f32, y: f32, z: f32) -> V3 {
        V3 { x, y, z }
    }
}
impl V4 {
    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> V4 {
        V4 { x, y, z, w }
    }
}

/// A number or a vector of them: what the built-ins work on, a component at a time.
pub trait Fl: Copy {
    fn map(self, f: impl Fn(f32) -> f32) -> Self;
    fn zip(self, o: Self, f: impl Fn(f32, f32) -> f32) -> Self;
    fn zip3(self, a: Self, b: Self, f: impl Fn(f32, f32, f32) -> f32) -> Self;
    fn sum(self) -> f32;
}

/// What may stand for a T: a T, or one number for every component.
pub trait Splat<T> {
    fn splat(self) -> T;
}
impl<T: Fl> Splat<T> for T {
    #[inline]
    fn splat(self) -> T {
        self
    }
}

impl Fl for f32 {
    #[inline]
    fn map(self, f: impl Fn(f32) -> f32) -> f32 {
        f(self)
    }
    #[inline]
    fn zip(self, o: f32, f: impl Fn(f32, f32) -> f32) -> f32 {
        f(self, o)
    }
    #[inline]
    fn zip3(self, a: f32, b: f32, f: impl Fn(f32, f32, f32) -> f32) -> f32 {
        f(self, a, b)
    }
    #[inline]
    fn sum(self) -> f32 {
        self
    }
}

macro_rules! vector {
    ($t:ident, $($f:ident),+) => {
        impl Fl for $t {
            #[inline]
            fn map(self, f: impl Fn(f32) -> f32) -> $t { $t { $($f: f(self.$f)),+ } }
            #[inline]
            fn zip(self, o: $t, f: impl Fn(f32, f32) -> f32) -> $t { $t { $($f: f(self.$f, o.$f)),+ } }
            #[inline]
            fn zip3(self, a: $t, b: $t, f: impl Fn(f32, f32, f32) -> f32) -> $t { $t { $($f: f(self.$f, a.$f, b.$f)),+ } }
            #[inline]
            fn sum(self) -> f32 { 0.0 $(+ self.$f)+ }
        }
        impl Splat<$t> for f32 {
            #[inline]
            fn splat(self) -> $t { $t { $($f: self),+ } }
        }
        impl Make<f32> for $t {
            #[inline]
            fn make(a: f32) -> $t { a.splat() }
        }
        impl Make<$t> for $t {
            #[inline]
            fn make(a: $t) -> $t { a }
        }
        impl Neg for $t {
            type Output = $t;
            #[inline]
            fn neg(self) -> $t { self.map(|v| -v) }
        }
        vector!(@op $t, Add, add, AddAssign, add_assign, +);
        vector!(@op $t, Sub, sub, SubAssign, sub_assign, -);
        vector!(@op $t, Mul, mul, MulAssign, mul_assign, *);
        vector!(@op $t, Div, div, DivAssign, div_assign, /);
    };
    (@op $t:ident, $tr:ident, $m:ident, $tra:ident, $ma:ident, $o:tt) => {
        impl $tr for $t {
            type Output = $t;
            #[inline]
            fn $m(self, o: $t) -> $t { self.zip(o, |a, b| a $o b) }
        }
        impl $tr<f32> for $t {
            type Output = $t;
            #[inline]
            fn $m(self, o: f32) -> $t { self.map(|a| a $o o) }
        }
        impl $tr<$t> for f32 {
            type Output = $t;
            #[inline]
            fn $m(self, o: $t) -> $t { o.map(|b| self $o b) }
        }
        impl $tra for $t {
            #[inline]
            fn $ma(&mut self, o: $t) { *self = *self $o o; }
        }
        impl $tra<f32> for $t {
            #[inline]
            fn $ma(&mut self, o: f32) { *self = *self $o o; }
        }
    };
}
vector!(V2, x, y);
vector!(V3, x, y, z);
vector!(V4, x, y, z, w);

macro_rules! index {
    ($t:ident, $($i:literal => $f:ident),+) => {
        impl Index<usize> for $t {
            type Output = f32;
            #[inline]
            fn index(&self, i: usize) -> &f32 {
                match i { $($i => &self.$f,)+ _ => panic!("component {i} of a {}", stringify!($t)) }
            }
        }
        impl IndexMut<usize> for $t {
            #[inline]
            fn index_mut(&mut self, i: usize) -> &mut f32 {
                match i { $($i => &mut self.$f,)+ _ => panic!("component {i} of a {}", stringify!($t)) }
            }
        }
    };
}
index!(V2, 0 => x, 1 => y);
index!(V3, 0 => x, 1 => y, 2 => z);
index!(V4, 0 => x, 1 => y, 2 => z, 3 => w);

/// A vector made from numbers and shorter vectors, as float3(v.xy, 1.0) makes one.
pub trait Make<A> {
    fn make(a: A) -> Self;
}
impl Make<(f32, f32)> for V2 {
    #[inline]
    fn make((x, y): (f32, f32)) -> V2 {
        V2::new(x, y)
    }
}
impl Make<(f32, f32, f32)> for V3 {
    #[inline]
    fn make((x, y, z): (f32, f32, f32)) -> V3 {
        V3::new(x, y, z)
    }
}
impl Make<(V2, f32)> for V3 {
    #[inline]
    fn make((a, z): (V2, f32)) -> V3 {
        V3::new(a.x, a.y, z)
    }
}
impl Make<(f32, V2)> for V3 {
    #[inline]
    fn make((x, a): (f32, V2)) -> V3 {
        V3::new(x, a.x, a.y)
    }
}
impl Make<V4> for V3 {
    #[inline]
    fn make(a: V4) -> V3 {
        V3::new(a.x, a.y, a.z)
    }
}
impl Make<(f32, f32, f32, f32)> for V4 {
    #[inline]
    fn make((x, y, z, w): (f32, f32, f32, f32)) -> V4 {
        V4::new(x, y, z, w)
    }
}
impl Make<(V3, f32)> for V4 {
    #[inline]
    fn make((a, w): (V3, f32)) -> V4 {
        V4::new(a.x, a.y, a.z, w)
    }
}
impl Make<(V2, V2)> for V4 {
    #[inline]
    fn make((a, b): (V2, V2)) -> V4 {
        V4::new(a.x, a.y, b.x, b.y)
    }
}
impl Make<(V2, f32, f32)> for V4 {
    #[inline]
    fn make((a, z, w): (V2, f32, f32)) -> V4 {
        V4::new(a.x, a.y, z, w)
    }
}
impl Make<(f32, f32, V2)> for V4 {
    #[inline]
    fn make((x, y, a): (f32, f32, V2)) -> V4 {
        V4::new(x, y, a.x, a.y)
    }
}

/// float(x): a number from an int (or a number).
pub trait ToF32 {
    fn to_f32(self) -> f32;
}
impl ToF32 for i32 {
    #[inline]
    fn to_f32(self) -> f32 {
        self as f32
    }
}
impl ToF32 for f32 {
    #[inline]
    fn to_f32(self) -> f32 {
        self
    }
}
#[inline]
pub fn to_f32(x: impl ToF32) -> f32 {
    x.to_f32()
}

// The built-ins, as GLSL defines them (HLSL's are the same where both have them).
#[inline]
pub fn abs<T: Fl>(x: T) -> T {
    x.map(f32::abs)
}
#[inline]
pub fn floor<T: Fl>(x: T) -> T {
    x.map(f32::floor)
}
#[inline]
pub fn ceil<T: Fl>(x: T) -> T {
    x.map(f32::ceil)
}
/// x - floor(x), as GLSL's fract and HLSL's frac (not Rust's fract, which keeps the sign).
#[inline]
pub fn fract<T: Fl>(x: T) -> T {
    x.map(|v| v - v.floor())
}
#[inline]
pub fn sqrt<T: Fl>(x: T) -> T {
    x.map(f32::sqrt)
}
#[inline]
pub fn exp<T: Fl>(x: T) -> T {
    x.map(f32::exp)
}
#[inline]
pub fn log<T: Fl>(x: T) -> T {
    x.map(f32::ln)
}
#[inline]
pub fn sin<T: Fl>(x: T) -> T {
    x.map(f32::sin)
}
#[inline]
pub fn cos<T: Fl>(x: T) -> T {
    x.map(f32::cos)
}
#[inline]
pub fn sign<T: Fl>(x: T) -> T {
    x.map(|v| {
        if v > 0.0 {
            1.0
        } else if v < 0.0 {
            -1.0
        } else {
            0.0
        }
    })
}
#[inline]
pub fn atan(x: f32) -> f32 {
    x.atan()
}
/// atan(y, x), the angle of (x, y).
#[inline]
pub fn atan2(y: f32, x: f32) -> f32 {
    y.atan2(x)
}
#[inline]
pub fn pow<T: Fl>(a: T, b: T) -> T {
    a.zip(b, f32::powf)
}
/// GLSL's min and max: the other when either is NaN is left to the hardware; here, the comparison's.
#[inline]
pub fn min<T: Fl>(a: T, b: impl Splat<T>) -> T {
    a.zip(b.splat(), |a, b| if b < a { b } else { a })
}
#[inline]
pub fn max<T: Fl>(a: T, b: impl Splat<T>) -> T {
    a.zip(b.splat(), |a, b| if a < b { b } else { a })
}
#[inline]
pub fn clamp<T: Fl>(x: T, lo: impl Splat<T>, hi: impl Splat<T>) -> T {
    min(max(x, lo), hi)
}
#[inline]
pub fn mix<T: Fl>(a: T, b: T, t: impl Splat<T>) -> T {
    a.zip3(b, t.splat(), |a, b, t| a * (1.0 - t) + b * t)
}
#[inline]
pub fn step<T: Fl>(edge: impl Splat<T>, x: T) -> T {
    x.zip(edge.splat(), |x, e| if x < e { 0.0 } else { 1.0 })
}
#[inline]
pub fn smoothstep<T: Fl>(e0: impl Splat<T>, e1: impl Splat<T>, x: T) -> T {
    x.zip3(e0.splat(), e1.splat(), |x, a, b| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    })
}
#[inline]
pub fn dot<T: Fl + Mul<Output = T>>(a: T, b: T) -> f32 {
    (a * b).sum()
}
#[inline]
pub fn length<T: Fl + Mul<Output = T>>(a: T) -> f32 {
    dot(a, a).sqrt()
}
#[inline]
pub fn normalize<T: Fl + Mul<Output = T> + Div<f32, Output = T>>(a: T) -> T {
    a / length(a)
}
