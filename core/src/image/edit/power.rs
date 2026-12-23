//! `x ^ p` for `x > 0` from plain arithmetic, so that a loop over a row becomes SIMD code.

/// `x ^ p` within about 1e-5 (relative) of the exact value; `x` is held to 1e-30..=1e30 and `p`
/// to 0.05..=20, the result to what a float holds.
pub(super) fn power(x: f32, p: f32) -> f32 {
    let x = x.clamp(1e-30, 1e30);
    let p = p.clamp(0.05, 20.0);
    // log2(x) = exponent + 2 atanh(t) / ln 2 with t = (m - 1) / (m + 1), m in 1..2 the mantissa.
    let bits = x.to_bits();
    let exponent = ((bits >> 23) & 0xff) as i32 - 127;
    let m = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000);
    let t = (m - 1.0) / (m + 1.0);
    let t2 = t * t;
    let series = t * (1.0 + t2 * (1.0 / 3.0 + t2 * (0.2 + t2 * (1.0 / 7.0 + t2 / 9.0))));
    let log2 = exponent as f32 + series * (2.0 * std::f32::consts::LOG2_E);
    // 2 ^ y = 2 ^ floor(y) * e ^ (f ln 2) with f in 0..1. `floor` is a library call without SSE4,
    // which would stop the loop from becoming SIMD code: truncate and correct instead.
    let y = (p * log2).clamp(-126.0, 126.0);
    let truncated = y as i32;
    let whole = truncated - i32::from(y < truncated as f32);
    let u = (y - whole as f32) * std::f32::consts::LN_2;
    let exp = 1.0
        + u * (1.0
            + u * (0.5
                + u * (1.0 / 6.0
                    + u * (1.0 / 24.0 + u * (1.0 / 120.0 + u * (1.0 / 720.0 + u / 5040.0))))));
    f32::from_bits(((whole + 127) as u32) << 23) * exp
}
