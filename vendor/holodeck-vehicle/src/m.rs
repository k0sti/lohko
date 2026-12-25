//! Transcendental functions through `libm`, so results do not depend on the platform's libm
//! (wasm and native give the same bits). Basic arithmetic and sqrt are IEEE-exact already.

#[inline]
pub fn sin(x: f32) -> f32 {
    libm::sinf(x)
}
#[inline]
pub fn cos(x: f32) -> f32 {
    libm::cosf(x)
}
#[inline]
pub fn tan(x: f32) -> f32 {
    libm::tanf(x)
}
#[inline]
pub fn atan(x: f32) -> f32 {
    libm::atanf(x)
}
#[inline]
pub fn atan2(y: f32, x: f32) -> f32 {
    libm::atan2f(y, x)
}
#[inline]
pub fn sqrt(x: f32) -> f32 {
    libm::sqrtf(x)
}
#[inline]
pub fn abs(x: f32) -> f32 {
    libm::fabsf(x)
}
#[inline]
pub fn exp(x: f32) -> f32 {
    libm::expf(x)
}

/// Wrap an angle to (−π, π].
pub fn wrap(mut a: f32) -> f32 {
    use core::f32::consts::PI;
    while a > PI {
        a -= 2.0 * PI
    }
    while a <= -PI {
        a += 2.0 * PI
    }
    a
}
