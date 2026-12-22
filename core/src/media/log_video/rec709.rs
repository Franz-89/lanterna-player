//! The look of the built-in conversions: scene light in the Rec.709 gamut to a Rec.709 signal, with a
//! long shoulder so that bright values approach white and never clip hard.

/// Luma weights of Rec.709.
pub const LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];

/// The tone curve `S(x) = x (A + B x) / (1 + D x + B x^2)`: scene light (1.0 is a perfect diffuser,
/// 0.18 a grey card) to display light. Slope `A` at black, a long shoulder that approaches 1.0 only at
/// the clip point of the cameras' curves (scene light 38 and more), so highlights of footage exposed a
/// stop or two high keep their detail. `D >= A` keeps it below 1.0 and monotonic. With the Rec.709
/// OETF a grey card lands at signal 0.43 and a 90 % diffuser at 0.80.
pub const CURVE_A: f64 = 1.0;
pub const CURVE_B: f64 = 4.38;
pub const CURVE_D: f64 = 2.62;

/// Softness of the toe: below about this display light blacks are pulled down a little for contrast.
pub const TOE: f64 = 0.004;

/// How much of the brightness change follows the brightest channel (keeps the hue of a bright colour)
/// against each channel on its own (which desaturates towards white).
pub const NORM_BLEND: f64 = 0.65;

/// Scene light range over which colours lose saturation, and the most they lose: only near the clip.
pub const DESAT_FROM: f64 = 4.0;
pub const DESAT_TO: f64 = 30.0;
pub const DESAT_MAX: f64 = 0.5;

/// Smooth, monotonic scene light to display light (shoulder and toe); negative input gives 0.
pub fn tone_scalar(x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    let s = x * (CURVE_A + CURVE_B * x) / (1.0 + CURVE_D * x + CURVE_B * x * x);
    s * s / (s + TOE)
}

fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The tone curve on a colour in Rec.709 primaries (linear, no negatives): partly by the brightest
/// channel so that hue survives in the shoulder, and a gentle loss of saturation near the clip point.
pub fn tone(rgb: [f64; 3]) -> [f64; 3] {
    let m = rgb[0].max(rgb[1]).max(rgb[2]);
    if m <= 1e-9 {
        return [0.0; 3];
    }
    let tm = tone_scalar(m);
    let d = DESAT_MAX * smoothstep(DESAT_FROM, DESAT_TO, m);
    let mut out = [0.0; 3];
    for i in 0..3 {
        let per = tone_scalar(rgb[i]);
        let norm = rgb[i] * tm / m;
        let mixed = per + (norm - per) * NORM_BLEND;
        out[i] = mixed + (tm - mixed) * d;
    }
    out
}

/// The Rec.709 opto-electronic transfer function: scene light 0..1 to signal 0..1.
pub fn oetf(l: f64) -> f64 {
    let l = l.max(0.0);
    if l < 0.018 {
        4.5 * l
    } else {
        1.099 * l.powf(0.45) - 0.099
    }
}

/// Inverse of [`oetf`].
pub fn inverse_oetf(v: f64) -> f64 {
    let v = v.max(0.0);
    if v < 4.5 * 0.018 {
        v / 4.5
    } else {
        ((v + 0.099) / 1.099).powf(1.0 / 0.45)
    }
}

/// Brings a colour that fell outside the Rec.709 gamut (a negative channel) back by lowering its
/// saturation until the lowest channel reaches zero, which keeps hue and brightness. A neutral colour
/// is left alone.
pub fn compress_gamut(rgb: [f64; 3]) -> [f64; 3] {
    let min = rgb[0].min(rgb[1]).min(rgb[2]);
    if min >= 0.0 {
        return rgb;
    }
    let y = rgb[0] * LUMA[0] + rgb[1] * LUMA[1] + rgb[2] * LUMA[2];
    if y <= 0.0 {
        return [0.0; 3];
    }
    let s = y / (y - min);
    [
        y + (rgb[0] - y) * s,
        y + (rgb[1] - y) * s,
        y + (rgb[2] - y) * s,
    ]
}

/// Linear light in the Rec.709 gamut (after the gamut matrix) to a Rec.709 signal in 0..1.
pub fn display_signal(linear: [f64; 3]) -> [f64; 3] {
    let t = tone(compress_gamut(linear));
    [
        oetf(t[0]).clamp(0.0, 1.0),
        oetf(t[1]).clamp(0.0, 1.0),
        oetf(t[2]).clamp(0.0, 1.0),
    ]
}
