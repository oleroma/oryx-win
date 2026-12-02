//! Java and Kotlin's maths on `f32`, so ports give swipely's numbers bit for bit: `Math.min` and
//! `max` (NaN wins, -0 below +0), `coerceIn`, `Math.round`, `java.util.Random`, and the functions
//! Kotlin works out through `double` on a `Float`.

/// `Math.min(float, float)`.
#[inline]
pub fn min(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() {
        f32::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_negative() {
            a
        } else {
            b
        }
    } else if a <= b {
        a
    } else {
        b
    }
}

/// `Math.max(float, float)`.
#[inline]
pub fn max(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() {
        f32::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_negative() {
            b
        } else {
            a
        }
    } else if a >= b {
        a
    } else {
        b
    }
}

/// Kotlin's `Float.coerceIn(lo, hi)` (NaN stays NaN).
#[inline]
pub fn coerce(x: f32, lo: f32, hi: f32) -> f32 {
    if x < lo {
        lo
    } else if x > hi {
        hi
    } else {
        x
    }
}

/// `x` held within `-lim..lim`, easing into the limit instead of stopping at it: as it is up to a knee
/// at `lim (1 - soft / 2)`, then bending smoothly (with no corner) toward `lim`, never past it.
/// `soft` 0 is a plain clamp, so a value pressed against the limit makes a flat patch with a hard
/// edge; 1 starts the bend at half the limit. Anything within the knee is untouched.
#[inline]
pub fn soft_limit(x: f32, lim: f32, soft: f32) -> f32 {
    if soft <= 0.0 {
        return coerce(x, -lim, lim);
    }
    let knee = lim * (1.0 - 0.5 * min(soft, 1.0));
    let a = x.abs();
    if a <= knee {
        return x;
    }
    let room = lim - knee;
    let y = 2.0 * (a - knee) / room;
    let bent = knee + room * (1.0 - 2.0 / (exp(y) + 1.0));
    if x < 0.0 {
        -bent
    } else {
        bent
    }
}

/// Kotlin's `Int.coerceIn(lo, hi)`.
#[inline]
pub fn coerce_i(x: i32, lo: i32, hi: i32) -> i32 {
    x.clamp(lo, hi)
}

/// `Math.round(float)`.
#[inline]
pub fn round(x: f32) -> i32 {
    if x.is_nan() {
        return 0;
    }
    let f = x.floor();
    (if x - f >= 0.5 { f + 1.0 } else { f }) as i32
}

/// Kotlin's `sign(Float)`.
#[inline]
pub fn sign(x: f32) -> f32 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        x
    }
}

#[inline]
pub fn exp(x: f32) -> f32 {
    (x as f64).exp() as f32
}
#[inline]
pub fn ln(x: f32) -> f32 {
    (x as f64).ln() as f32
}
#[inline]
pub fn sin(x: f32) -> f32 {
    (x as f64).sin() as f32
}
#[inline]
pub fn cos(x: f32) -> f32 {
    (x as f64).cos() as f32
}
#[inline]
pub fn acos(x: f32) -> f32 {
    (x as f64).acos() as f32
}
#[inline]
pub fn atan2(y: f32, x: f32) -> f32 {
    (y as f64).atan2(x as f64) as f32
}
#[inline]
pub fn hypot(x: f32, y: f32) -> f32 {
    (x as f64).hypot(y as f64) as f32
}
#[inline]
pub fn sqrt(x: f32) -> f32 {
    x.sqrt()
}
#[inline]
pub fn floor(x: f32) -> f32 {
    x.floor()
}
#[inline]
pub fn ceil(x: f32) -> f32 {
    x.ceil()
}

/// `java.util.Random`: the same numbers from the same seed.
#[derive(Clone, Debug)]
pub struct JRandom {
    seed: i64,
    next_gaussian: Option<f64>,
}

impl JRandom {
    const MUL: i64 = 0x5DEECE66D;
    const MASK: i64 = (1 << 48) - 1;

    pub fn new(seed: i64) -> Self {
        Self {
            seed: (seed ^ Self::MUL) & Self::MASK,
            next_gaussian: None,
        }
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.seed = (self.seed.wrapping_mul(Self::MUL).wrapping_add(0xB)) & Self::MASK;
        (self.seed >> (48 - bits)) as i32
    }

    pub fn next_float(&mut self) -> f32 {
        self.next(24) as f32 / (1 << 24) as f32
    }

    pub fn next_boolean(&mut self) -> bool {
        self.next(1) != 0
    }

    pub fn next_int(&mut self) -> i32 {
        self.next(32)
    }

    /// `nextGaussian()` (the polar method, two at a time, as Java's).
    pub fn next_gaussian(&mut self) -> f64 {
        if let Some(g) = self.next_gaussian.take() {
            return g;
        }
        loop {
            let v1 = 2.0 * self.next_double() - 1.0;
            let v2 = 2.0 * self.next_double() - 1.0;
            let s = v1 * v1 + v2 * v2;
            if s < 1.0 && s != 0.0 {
                let m = (-2.0 * strict_log(s) / s).sqrt();
                self.next_gaussian = Some(v2 * m);
                return v1 * m;
            }
        }
    }

    /// `nextDouble()`.
    pub fn next_double(&mut self) -> f64 {
        let hi = (self.next(26) as i64) << 27;
        let lo = self.next(27) as i64;
        (hi + lo) as f64 * (1.0f64 / (1i64 << 53) as f64)
    }
}

/// `StrictMath.log`: fdlibm's `__ieee754_log`, so a log gives Java's bits on every platform.
pub fn strict_log(mut x: f64) -> f64 {
    const LN2_HI: f64 = f64::from_bits(0x3fe6_2e42_fee0_0000);
    const LN2_LO: f64 = f64::from_bits(0x3dea_39ef_3579_3c76);
    const TWO54: f64 = f64::from_bits(0x4350_0000_0000_0000);
    const LG1: f64 = f64::from_bits(0x3fe5_5555_5555_5593);
    const LG2: f64 = f64::from_bits(0x3fd9_9999_9997_fa04);
    const LG3: f64 = f64::from_bits(0x3fd2_4924_9422_9359);
    const LG4: f64 = f64::from_bits(0x3fcc_71c5_1d8e_78af);
    const LG5: f64 = f64::from_bits(0x3fc7_4664_96cb_03de);
    const LG6: f64 = f64::from_bits(0x3fc3_9a09_d078_c69f);
    const LG7: f64 = f64::from_bits(0x3fc2_f112_df3e_5244);
    let hi = |v: f64| (v.to_bits() >> 32) as u32 as i32;
    let lo = |v: f64| v.to_bits() as u32;
    let mut hx = hi(x);
    let lx = lo(x);
    let mut k: i32 = 0;
    if hx < 0x0010_0000 {
        if ((hx & 0x7fff_ffff) as u32 | lx) == 0 {
            return f64::NEG_INFINITY;
        }
        if hx < 0 {
            return f64::NAN;
        }
        k -= 54;
        x *= TWO54;
        hx = hi(x);
    }
    if hx >= 0x7ff0_0000 {
        return x + x;
    }
    k += (hx >> 20) - 1023;
    hx &= 0x000f_ffff;
    let i = (hx + 0x95f64) & 0x0010_0000;
    x = f64::from_bits((((hx | (i ^ 0x3ff0_0000)) as u32 as u64) << 32) | lo(x) as u64);
    k += i >> 20;
    let f = x - 1.0;
    if (0x000f_ffff & (2 + hx)) < 3 {
        if f == 0.0 {
            if k == 0 {
                return 0.0;
            }
            let dk = k as f64;
            return dk * LN2_HI + dk * LN2_LO;
        }
        let r = f * f * (0.5 - f64::from_bits(0x3fd5_5555_5555_5555) * f);
        if k == 0 {
            return f - r;
        }
        let dk = k as f64;
        return dk * LN2_HI - ((r - dk * LN2_LO) - f);
    }
    let s = f / (2.0 + f);
    let dk = k as f64;
    let z = s * s;
    let mut i = hx - 0x6147a;
    let w = z * z;
    let j = 0x6b851 - hx;
    let t1 = w * (LG2 + w * (LG4 + w * LG6));
    let t2 = z * (LG1 + w * (LG3 + w * (LG5 + w * LG7)));
    i |= j;
    let r = t2 + t1;
    if i > 0 {
        let hfsq = 0.5 * f * f;
        if k == 0 {
            f - (hfsq - s * (hfsq + r))
        } else {
            dk * LN2_HI - ((hfsq - (s * (hfsq + r) + dk * LN2_LO)) - f)
        }
    } else if k == 0 {
        f - s * (f - r)
    } else {
        dk * LN2_HI - ((s * (f - r) - dk * LN2_LO) - f)
    }
}
