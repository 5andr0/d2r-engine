//! Float math with the reference semantics.
//! - `std::sin(float)` & co. in the MSVC reference resolve to the UCRT single-precision entry points;
//!   the same entry points are called here (identical results on the same CRT/CPU dispatch).
//!   On non-MSVC targets the platform libm is used: a labelled potential float deviation.
//! - `enginemath::*` (cbem_engine_math.hpp) is ported bit-exactly.
#[cfg(target_env = "msvc")]
mod crt {
    unsafe extern "C" {
        pub fn sinf(x: f32) -> f32;
        pub fn cosf(x: f32) -> f32;
        pub fn tanf(x: f32) -> f32;
        pub fn asinf(x: f32) -> f32;
        pub fn acosf(x: f32) -> f32;
        pub fn atanf(x: f32) -> f32;
        pub fn atan2f(y: f32, x: f32) -> f32;
        pub fn logf(x: f32) -> f32;
        pub fn log2f(x: f32) -> f32;
        pub fn cbrtf(x: f32) -> f32;
        pub fn fmodf(x: f32, y: f32) -> f32;
        pub fn powf(x: f32, y: f32) -> f32;
    }
}
macro_rules! crt1 {
    ($($n:ident => $m:ident),*) => {$(
        #[inline]
        pub fn $n(x: f32) -> f32 {
            #[cfg(target_env = "msvc")]
            { unsafe { crt::$n(x) } }
            #[cfg(not(target_env = "msvc"))]
            { x.$m() }
        }
    )*};
}
crt1!(sinf => sin, cosf => cos, tanf => tan, asinf => asin, acosf => acos, atanf => atan, logf => ln, log2f => log2, cbrtf => cbrt);
#[inline]
pub fn atan2f(y: f32, x: f32) -> f32 {
    #[cfg(target_env = "msvc")]
    unsafe {
        crt::atan2f(y, x)
    }
    #[cfg(not(target_env = "msvc"))]
    y.atan2(x)
}
#[inline]
pub fn fmodf(x: f32, y: f32) -> f32 {
    #[cfg(target_env = "msvc")]
    unsafe {
        crt::fmodf(x, y)
    }
    #[cfg(not(target_env = "msvc"))]
    (x % y)
}
#[inline]
pub fn powf(x: f32, y: f32) -> f32 {
    #[cfg(target_env = "msvc")]
    unsafe {
        crt::powf(x, y)
    }
    #[cfg(not(target_env = "msvc"))]
    x.powf(y)
}
#[inline]
pub fn floorf(x: f32) -> f32 {
    x.floor()
}
#[inline]
pub fn ceilf(x: f32) -> f32 {
    x.ceil()
}
#[inline]
pub fn truncf(x: f32) -> f32 {
    x.trunc()
}
/// C++ `static_cast<i32>(float)` (truncation; x64 cvttss2si gives 0x80000000 out of range).
#[inline]
pub fn f2i(x: f32) -> i32 {
    if x >= -2147483648.0 && x < 2147483648.0 { x as i32 } else { i32::MIN }
}
/// `std::lrint` (round half to even, default rounding mode; out of range -> 0x80000000 on x64 MSVC).
#[inline]
pub fn lrint(x: f32) -> i32 {
    let r = x.round_ties_even();
    if r >= -2147483648.0 && r < 2147483648.0 { r as i32 } else { i32::MIN }
}

const fn b(w: u32) -> f32 {
    f32::from_bits(w)
}
fn truncate_to_int(v: f32) -> i32 {
    if !(v >= -2147483648.0) || !(v < 2147483648.0) { i32::MIN } else { v as i32 }
}
pub fn engine_exp2(x: f32) -> f32 {
    let lo = if x < b(0x4300FFFF) { x } else { b(0x4300FFFF) };
    let safe = if lo > b(0xC2FDFFFF) { lo } else { b(0xC2FDFFFF) };
    let fl = safe.floor();
    let r = truncate_to_int(fl);
    let t = safe - fl;
    let e = f32::from_bits(((r.wrapping_add(127)) as u32) << 23);
    let t2 = t * t;
    let p0 = t * b(0x3AF61905) + b(0x3C134806);
    let p1 = t * b(0x3D64AA23) + b(0x3E75EAD4);
    let p2 = t * b(0x3F31727B) + b(0x3F800000);
    let p3 = t2 * p0 + p1;
    let p4 = t2 * p3 + p2;
    p4 * e
}
pub fn engine_exp(x: f32) -> f32 {
    engine_exp2(x * b(0x3FB8AA3B))
}
pub fn engine_sincos(xo: f32) -> (f32, f32) {
    let mut x = b(xo.to_bits() & 0x7FFF_FFFF);
    let overflow = if x < b(0x4B000000) { 0xFFFF_FFFFu32 } else { 0 };
    let mut y = x * b(0x3FA2F983);
    let mut emm2 = truncate_to_int(y);
    emm2 = emm2.wrapping_add(1) & !1;
    y = emm2 as f32;
    x = y * b(0xBF490000) + x;
    x = y * b(0xB97DA000) + x;
    x = y * b(0xB3222169) + x;
    x = b(x.to_bits() & overflow);
    let enn2 = emm2.wrapping_sub(2);
    let poly = (emm2 & 2) != 0;
    let bt4 = (emm2 as u32) << 29;
    let bt5 = (enn2 as u32) << 29;
    let sin_sign = 0x8000_0000 & (xo.to_bits() ^ bt4);
    let cos_sign = 0x8000_0000 & !bt5;
    let x2 = x * x;
    let x3 = x2 * x;
    let x4 = x2 * x2;
    let c_r = x2 * b(0xBF000000) + 1.0;
    let mut y1 = b(0x37CCF5CE);
    let mut y2 = b(0xB94CA1F9);
    y1 = y1 * x2 + b(0xBAB6061A);
    y2 = y2 * x2 + b(0x3C08839E);
    y1 = y1 * x2 + b(0x3D2AAAA5);
    y2 = y2 * x2 + b(0xBE2AAAA3);
    y1 = y1 * x4 + c_r;
    y2 = y2 * x3 + x;
    let (ys, yc) = if poly { (y1, y2) } else { (y2, y1) };
    (b(ys.to_bits() ^ sin_sign), b(yc.to_bits() ^ cos_sign))
}
pub fn engine_rcp(x: f32) -> f32 {
    let r = 1.0 / x;
    let z = if x != 0.0 { 0xFFFF_FFFFu32 } else { 0 };
    let rm = if r != 0.0 { 0xFFFF_FFFFu32 } else { 0 };
    let term = ((x * r) * r).to_bits() & z & rm;
    (r + r) - b(term)
}
pub fn engine_sqrt(x: f32) -> f32 {
    b(x.to_bits() & 0x7FFF_FFFF).sqrt()
}
pub fn engine_rsqrt(x: f32) -> f32 {
    1.0 / b(x.to_bits() & 0x7FFF_FFFF).sqrt()
}
