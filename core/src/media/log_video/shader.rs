//! The GLSL hooks that mpv runs on the picture: one for each built-in conversion and one that carries a
//! user's colour table as a texture.
//!
//! mpv's hook shaders run in both video outputs, `gpu-next` (Windows) and the OpenGL renderer behind the
//! render API (macOS, Linux), so one text works everywhere. The hook runs at `MAIN`: on the picture as RGB
//! in the file's own encoding, after the YCbCr conversion and before any colour management. It turns the
//! recorded signal into a Rec.709 signal; the player tags the picture as Rec.709 (see
//! `engine/player/log_colors.rs`) so mpv shows it like any other Rec.709 video.
//!
//! mpv hands the hook values with the range the file declares already expanded. Cameras store a log signal
//! as `code / maximum code` whatever the file declares, so for a file declared limited range the built-in
//! hooks undo the expansion first ([`SourceRange`]). A user's colour table takes the picture as mpv
//! delivers it, the usual convention for a `.cube` file: an identity table changes nothing.

use std::fmt::Write;

use super::cube::{Cube, Dimension};
use super::curves::{LogProfile, apple, dlog, slog3, vlog};
use super::rec709::{
    CURVE_A, CURVE_B, CURVE_D, DESAT_FROM, DESAT_MAX, DESAT_TO, LUMA, NORM_BLEND, TOE,
};

/// A float as GLSL source.
fn f(x: f64) -> String {
    format!("{x:.15e}")
}

/// How the file stores its samples, which decides how the hook gets back to the camera's signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceRange {
    /// The file is declared limited (video) range.
    pub limited: bool,
    /// Bits per sample of the decoded picture (8, 10, 12, ...).
    pub bits: u32,
}

impl Default for SourceRange {
    /// What mpv assumes for a file that says nothing, with the depth of a camera log recording.
    fn default() -> Self {
        SourceRange {
            limited: true,
            bits: 10,
        }
    }
}

/// Bits per sample from an mpv pixel format name (`yuv422p10`, `p010`, `nv12`, `yuv420p`, `gbrp12le`).
pub fn bits_of_pixel_format(name: &str) -> Option<u32> {
    let name = name.trim().to_ascii_lowercase();
    if name.is_empty() {
        return None;
    }
    let name = name.trim_end_matches("le").trim_end_matches("be");
    // Semi-planar formats: nv12 is 8 bits, p010 is 10, p016 is 16.
    if name.starts_with("nv") {
        return Some(8);
    }
    match name {
        "p010" | "p210" | "p410" => return Some(10),
        "p012" | "p212" | "p412" => return Some(12),
        "p016" | "p216" | "p416" => return Some(16),
        _ => {}
    }
    for bits in [16, 14, 12, 10, 9] {
        if name.ends_with(&format!("p{bits}")) {
            return Some(bits);
        }
    }
    Some(8)
}

/// The signal a camera stored, from the value mpv delivers.
fn signal_line(range: SourceRange) -> String {
    if !range.limited {
        return String::new();
    }
    let shift = f64::from(2u32.pow(range.bits.clamp(8, 16) - 8));
    let max = f64::from(2u32.pow(range.bits.clamp(8, 16)) - 1);
    format!(
        "    p = ({} + {} * p) / {};\n",
        f(16.0 * shift),
        f(219.0 * shift),
        f(max)
    )
}

fn profile_title(profile: LogProfile) -> &'static str {
    match profile {
        LogProfile::SLog3 => "S-Log3 S-Gamut3",
        LogProfile::SLog3Cine => "S-Log3 S-Gamut3.Cine",
        LogProfile::VLog => "V-Log",
        LogProfile::DLog => "D-Log",
        LogProfile::AppleLog => "Apple Log",
    }
}

/// The GLSL function `float decode(float p)` of a curve: signal to scene light.
fn decode_function(profile: LogProfile) -> String {
    match profile {
        LogProfile::SLog3 | LogProfile::SLog3Cine => format!(
            "float decode(float p) {{\n\
             \x20   float code = p * 1023.0;\n\
             \x20   if (code >= {toe}) return pow(10.0, (code - {grey}) / {step}) * ({g} + {o}) - {o};\n\
             \x20   return (code - {black}) * {tl} / ({toe} - {black});\n}}\n",
            toe = f(slog3::TOE_CODE),
            grey = f(slog3::GREY_CODE),
            step = f(slog3::STEP),
            g = f(slog3::GREY),
            o = f(slog3::OFFSET),
            black = f(slog3::BLACK_CODE),
            tl = f(slog3::TOE_LIGHT),
        ),
        LogProfile::VLog => format!(
            "float decode(float y) {{\n\
             \x20   if (y < {cut2}) return (y - 0.125) / 5.6;\n\
             \x20   return pow(10.0, (y - {d}) / {c}) - {b};\n}}\n",
            cut2 = f(vlog::CUT2),
            d = f(vlog::D),
            c = f(vlog::C),
            b = f(vlog::B),
        ),
        LogProfile::DLog => format!(
            "float decode(float y) {{\n\
             \x20   if (y <= {cut}) return (y - {toe}) / {slope};\n\
             \x20   return (pow(10.0, (y - {lo}) / {ls}) - {bias}) / {scale};\n}}\n",
            cut = f(dlog::CUT_SIGNAL),
            toe = f(dlog::TOE),
            slope = f(dlog::SLOPE),
            lo = f(dlog::LOG_OFFSET),
            ls = f(dlog::LOG_SCALE),
            bias = f(dlog::BIAS),
            scale = f(dlog::SCALE),
        ),
        LogProfile::AppleLog => format!(
            "float decode(float p) {{\n\
             \x20   if (p >= {pt}) return exp2((p - {delta}) / {gamma}) - {beta};\n\
             \x20   if (p >= 0.0) return sqrt(p / {c}) + {r0};\n\
             \x20   return {r0};\n}}\n",
            pt = f(apple::pt()),
            delta = f(apple::DELTA),
            gamma = f(apple::GAMMA),
            beta = f(apple::BETA),
            c = f(apple::C),
            r0 = f(apple::R0),
        ),
    }
}

/// The hook of a built-in conversion for a file stored as `range`.
pub fn builtin(profile: LogProfile, range: SourceRange) -> String {
    let m = profile.gamut().to_rec709();
    let mut s = String::new();
    let _ = writeln!(
        s,
        "//!HOOK MAIN\n//!BIND HOOKED\n//!DESC Lanterna: {} to Rec.709\n",
        profile_title(profile)
    );
    s.push_str(&decode_function(profile));
    let _ = write!(
        s,
        "\nconst mat3 GAMUT = mat3(\n    {}, {}, {},\n    {}, {}, {},\n    {}, {}, {});\n",
        f(m[0][0]),
        f(m[1][0]),
        f(m[2][0]),
        f(m[0][1]),
        f(m[1][1]),
        f(m[2][1]),
        f(m[0][2]),
        f(m[1][2]),
        f(m[2][2]),
    );
    let _ = write!(
        s,
        "\nfloat tone1(float x) {{\n\
         \x20   if (x <= 0.0) return 0.0;\n\
         \x20   float s = x * ({a} + {b} * x) / (1.0 + {d} * x + {b} * x * x);\n\
         \x20   return s * s / (s + {toe});\n}}\n\
         \nvec3 tone(vec3 c) {{\n\
         \x20   float m = max(c.r, max(c.g, c.b));\n\
         \x20   if (m <= 1e-9) return vec3(0.0);\n\
         \x20   float tm = tone1(m);\n\
         \x20   float d = {dmax} * smoothstep({d0}, {d1}, m);\n\
         \x20   vec3 per = vec3(tone1(c.r), tone1(c.g), tone1(c.b));\n\
         \x20   vec3 mixed = mix(per, c * (tm / m), {blend});\n\
         \x20   return mix(mixed, vec3(tm), d);\n}}\n\
         \nfloat oetf(float l) {{\n\
         \x20   l = max(l, 0.0);\n\
         \x20   if (l < 0.018) return 4.5 * l;\n\
         \x20   return 1.099 * pow(l, 0.45) - 0.099;\n}}\n",
        a = f(CURVE_A),
        b = f(CURVE_B),
        d = f(CURVE_D),
        toe = f(TOE),
        dmax = f(DESAT_MAX),
        d0 = f(DESAT_FROM),
        d1 = f(DESAT_TO),
        blend = f(NORM_BLEND),
    );
    let _ = write!(
        s,
        "\nvec4 hook() {{\n\
         \x20   vec4 c = HOOKED_texOff(0);\n\
         \x20   vec3 p = c.rgb;\n{signal}\
         \x20   vec3 lin = GAMUT * vec3(decode(p.r), decode(p.g), decode(p.b));\n\
         \x20   float lo = min(lin.r, min(lin.g, lin.b));\n\
         \x20   if (lo < 0.0) {{\n\
         \x20       float y = dot(lin, vec3({wr}, {wg}, {wb}));\n\
         \x20       lin = y > 0.0 ? vec3(y) + (lin - vec3(y)) * (y / (y - lo)) : vec3(0.0);\n\
         \x20   }}\n\
         \x20   vec3 t = tone(lin);\n\
         \x20   vec3 o = vec3(oetf(t.r), oetf(t.g), oetf(t.b));\n\
         \x20   return vec4(clamp(o, 0.0, 1.0), c.a);\n}}\n",
        signal = signal_line(range),
        wr = f(LUMA[0]),
        wg = f(LUMA[1]),
        wb = f(LUMA[2]),
    );
    s
}

/// The hook that applies a user's colour table. The entries go in as 16-bit texels (`rgba16`) after an
/// affine map of the table's own value range onto 0..1, undone in the shader, so values below 0 or above
/// 1 survive the interpolation; the result is clamped after the lookup.
pub fn lut(cube: &Cube) -> String {
    let mut s = String::new();
    let n = cube.size;
    let (size_line, name) = match cube.dimension {
        Dimension::One => (format!("{n} 1"), "1D"),
        Dimension::Three => (format!("{n} {n} {n}"), "3D"),
    };
    let (lo, span) = value_range(&cube.data);
    let _ = writeln!(
        s,
        "//!TEXTURE LUT\n//!SIZE {size_line}\n//!FORMAT rgba16\n//!FILTER LINEAR\n//!BORDER CLAMP"
    );
    s.push_str(&texture_hex(&cube.data, lo, span));
    let _ = writeln!(
        s,
        "\n//!HOOK MAIN\n//!BIND HOOKED\n//!BIND LUT\n//!DESC Lanterna: {name} colour table\n"
    );
    let fv = |v: [f32; 3]| {
        format!(
            "vec3({}, {}, {})",
            f(v[0].into()),
            f(v[1].into()),
            f(v[2].into())
        )
    };
    // The scale is worked out here, in double precision, from a domain the parser has checked.
    let scale =
        [0, 1, 2].map(|c| 1.0 / (f64::from(cube.domain_max[c]) - f64::from(cube.domain_min[c])));
    let _ = write!(
        s,
        "const vec3 DOMAIN_MIN = {};\nconst vec3 DOMAIN_SCALE = vec3({}, {}, {});\nconst float N = {}.0;\nconst float LO = {};\nconst float SPAN = {};\n\n",
        fv(cube.domain_min),
        f(scale[0]),
        f(scale[1]),
        f(scale[2]),
        n,
        f(lo),
        f(span),
    );
    let lookup = match cube.dimension {
        Dimension::Three => {
            "    vec3 at = t * ((N - 1.0) / N) + vec3(0.5 / N);\n    vec3 o = texture(LUT, at).rgb * SPAN + LO;\n"
        }
        Dimension::One => {
            "    vec3 at = t * ((N - 1.0) / N) + vec3(0.5 / N);\n    vec3 o = vec3(texture(LUT, vec2(at.r, 0.5)).r, texture(LUT, vec2(at.g, 0.5)).g, texture(LUT, vec2(at.b, 0.5)).b) * SPAN + LO;\n"
        }
    };
    let _ = write!(
        s,
        "vec4 hook() {{\n\
         \x20   vec4 c = HOOKED_texOff(0);\n\
         \x20   vec3 t = clamp((c.rgb - DOMAIN_MIN) * DOMAIN_SCALE, 0.0, 1.0);\n\
         {lookup}\
         \x20   return vec4(clamp(o, 0.0, 1.0), c.a);\n}}\n",
    );
    s
}

/// The lowest entry and the distance to the highest, over all channels (a span of 1 for a flat table).
fn value_range(data: &[[f32; 3]]) -> (f64, f64) {
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for v in data.iter().flatten() {
        lo = lo.min(f64::from(*v));
        hi = hi.max(f64::from(*v));
    }
    if hi - lo < 1e-9 {
        (lo, 1.0)
    } else {
        (lo, hi - lo)
    }
}

/// Table entries as the hex line of a mpv `TEXTURE` section: four 16-bit little-endian channels each,
/// each value mapped by `(v - lo) / span`.
fn texture_hex(data: &[[f32; 3]], lo: f64, span: f64) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(data.len() * 16 + 1);
    for rgb in data {
        for v in [
            (f64::from(rgb[0]) - lo) / span,
            (f64::from(rgb[1]) - lo) / span,
            (f64::from(rgb[2]) - lo) / span,
            1.0,
        ] {
            let u = (v.clamp(0.0, 1.0) * 65535.0).round() as u16;
            for byte in u.to_le_bytes() {
                out.push(DIGITS[usize::from(byte >> 4)] as char);
                out.push(DIGITS[usize::from(byte & 15)] as char);
            }
        }
    }
    out.push('\n');
    out
}
