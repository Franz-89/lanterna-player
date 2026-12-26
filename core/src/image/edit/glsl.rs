//! The GLSL of the colour function, for the previews. Every stage has the name and the order of its
//! Rust twin in chain.rs (`edit_white` is `Chain::white`, and so on).
//!
//! The host provides, before this code: `uniform float` (or a shader parameter) for each name of
//! `Chain::uniforms`, and `vec3 edit_curve_fetch(vec3 coord)`, which reads the curve table
//! (`Chain::curve_table`, linear filter, clamped edges) at `coord` (0..1) in the red, green and
//! blue channels respectively. The entry point is `edit_colour(e, position)`: `e` is encoded in the
//! colour space of the file, `position` runs 0..1 across the edited picture. `edit_decode` and
//! `edit_encode` are the transfer curve for the wrapper that goes from the screen's sRGB to the
//! file's primaries and back.

use super::chain::{CURVE_TABLE_SIZE, LUMA, VIGNETTE_START};

/// The code, from desktop GL 3.3 core up and as an mpv hook.
pub fn glsl() -> String {
    format!(
        r"const vec3 EDIT_LUMA = vec3({l0:?}, {l1:?}, {l2:?});
const float EDIT_CURVE_SIZE = {size:?};
const float EDIT_VIGNETTE_START = {start:?};

float edit_decode_one(float v) {{
    // The power of 0.0 by 0.0 is not defined, and some drivers work out both sides of a branch.
    float power = edit_transfer_gamma > 0.0 ? edit_transfer_gamma : 2.4;
    if (edit_transfer_gamma > 0.0) return pow(max(v, 0.0), power);
    return v <= 0.04045 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4);
}}

float edit_encode_one(float v) {{
    v = max(v, 0.0);
    // Some drivers work out both sides of a branch and blend them: with 1.0 / 0.0 as the power of the
    // side not taken, whatever is brighter than white came out black.
    float power = edit_transfer_gamma > 0.0 ? edit_transfer_gamma : 2.4;
    float curve = pow(v, 1.0 / power);
    if (edit_transfer_gamma > 0.0) return curve;
    return v <= 0.0031308 ? v * 12.92 : 1.055 * curve - 0.055;
}}

vec3 edit_decode(vec3 e) {{
    return vec3(edit_decode_one(e.r), edit_decode_one(e.g), edit_decode_one(e.b));
}}

vec3 edit_encode(vec3 l) {{
    return vec3(edit_encode_one(l.r), edit_encode_one(l.g), edit_encode_one(l.b));
}}

vec3 edit_white(vec3 e) {{
    return edit_encode(edit_decode(e) * vec3(edit_gain_r, edit_gain_g, edit_gain_b));
}}

vec3 edit_tone(vec3 e) {{
    e = (e - 0.5) * edit_contrast + 0.5;
    float y = clamp(dot(e, EDIT_LUMA), 0.0, 1.0);
    float d = (edit_shadows * (1.0 - y) * (1.0 - y) + edit_highlights * y * y) * 0.5;
    return e + d;
}}

vec3 edit_saturate(vec3 e) {{
    float y = dot(e, EDIT_LUMA);
    return vec3(y) + (e - vec3(y)) * edit_saturation;
}}

vec3 edit_range(vec3 e) {{
    return clamp(e, 0.0, 1.0);
}}

vec3 edit_levels(vec3 e) {{
    return pow(clamp((e - edit_black_point) / (edit_white_point - edit_black_point), 0.0, 1.0), vec3(edit_inv_gamma));
}}

vec3 edit_curves(vec3 e) {{
    vec3 coord = (clamp(e, 0.0, 1.0) * (EDIT_CURVE_SIZE - 1.0) + 0.5) / EDIT_CURVE_SIZE;
    return edit_curve_fetch(coord);
}}

vec3 edit_effect(vec3 e) {{
    float y = dot(e, EDIT_LUMA);
    vec3 goal = vec3(edit_effect_lift) + (vec3(y) + (e - vec3(y)) * edit_effect_saturation)
        * vec3(edit_effect_mul_r, edit_effect_mul_g, edit_effect_mul_b);
    return e + (goal - e) * edit_effect_amount;
}}

vec3 edit_vignette(vec3 e, vec2 position) {{
    vec2 p = (position - 0.5) * vec2(edit_aspect, 1.0);
    float corner = 0.5 * length(vec2(edit_aspect, 1.0));
    float v = 1.0 - edit_vignette_amount * smoothstep(EDIT_VIGNETTE_START, 1.0, length(p) / corner);
    return e * v;
}}

vec3 edit_colour(vec3 e, vec2 position) {{
    e = edit_white(e);
    e = edit_tone(e);
    e = edit_saturate(e);
    e = edit_range(e);
    e = edit_levels(e);
    e = edit_curves(e);
    e = edit_effect(e);
    e = edit_vignette(e, position);
    return clamp(e, 0.0, 1.0);
}}
",
        l0 = LUMA[0],
        l1 = LUMA[1],
        l2 = LUMA[2],
        size = CURVE_TABLE_SIZE as f32,
        start = VIGNETTE_START,
    )
}
