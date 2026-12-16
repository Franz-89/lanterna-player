// Lanterna: equirectangular (360 degree) video -> rectilinear (perspective) view, on the GPU.
//
// One mpv/libplacebo user shader hooked at MAIN (the decoded frame converted to RGB, before scaling
// and colour management, so HDR and hardware decoding keep working untouched). The hook resizes the
// image to the output size (window, with `keepaspect=no`), so the perspective image is rendered at
// the final resolution and mpv's own scaler then runs 1:1. The pixel aspect is read from
// `target_size`: the picture is always rectilinear with square pixels, whatever the 2:1 source or
// the window shape. The horizontal field of view is the knob; the vertical one follows the aspect.
//
// All parameters are DYNAMIC: mpv updates them through `glsl-shader-opts` without recompiling.
// Angles are degrees.
//   eq_yaw    turn to the right (+)               eq_pitch  look up (+)
//   eq_roll   tilt the horizon clockwise (+)     eq_fov    horizontal field of view
//   eq_stereo 0 mono, 1 top-bottom, 2 left-right (only the first eye, top or left, is sampled)
//   eq_cov_h / eq_cov_v  angular coverage of the source picture (360 x 180 for a full sphere,
//                        180 x 180 for VR180); outside it the view is black

//!PARAM eq_yaw
//!DESC 360: yaw
//!TYPE DYNAMIC float
//!MINIMUM -720
//!MAXIMUM 720
0.0

//!PARAM eq_pitch
//!DESC 360: pitch
//!TYPE DYNAMIC float
//!MINIMUM -90
//!MAXIMUM 90
0.0

//!PARAM eq_roll
//!DESC 360: roll
//!TYPE DYNAMIC float
//!MINIMUM -180
//!MAXIMUM 180
0.0

//!PARAM eq_fov
//!DESC 360: horizontal field of view
//!TYPE DYNAMIC float
//!MINIMUM 5
//!MAXIMUM 170
90.0

//!PARAM eq_stereo
//!DESC 360: stereo layout (0 mono, 1 top-bottom, 2 left-right)
//!TYPE DYNAMIC int
//!MINIMUM 0
//!MAXIMUM 2
0

//!PARAM eq_cov_h
//!DESC 360: horizontal coverage of the source
//!TYPE DYNAMIC float
//!MINIMUM 10
//!MAXIMUM 360
360.0

//!PARAM eq_cov_v
//!DESC 360: vertical coverage of the source
//!TYPE DYNAMIC float
//!MINIMUM 10
//!MAXIMUM 180
180.0

//!HOOK MAIN
//!BIND HOOKED
//!WIDTH OUTPUT.w
//!HEIGHT OUTPUT.h
//!DESC 360: equirectangular to perspective

const float PI = 3.14159265358979;

// The source rectangle of the eye in use, in normalised texture coordinates.
vec2 eye_scale() {
    return vec2(eq_stereo == 2 ? 0.5 : 1.0, eq_stereo == 1 ? 0.5 : 1.0);
}

// Direction of the ray through output position `pos` (0..1) in the world frame, +z = picture centre.
vec3 ray(vec2 pos, float aspect) {
    float th = tan(radians(eq_fov) * 0.5);
    vec2 c = (pos - 0.5) * 2.0;
    vec3 d = vec3(c.x * th, -c.y * th / aspect, 1.0);
    float r = radians(eq_roll), cr = cos(r), sr = sin(r);
    d.xy = vec2(cr * d.x + sr * d.y, -sr * d.x + cr * d.y);
    float p = radians(eq_pitch), cp = cos(p), sp = sin(p);
    d.yz = vec2(cp * d.y + sp * d.z, -sp * d.y + cp * d.z);
    float y = radians(eq_yaw), cy = cos(y), sy = sin(y);
    d.xz = vec2(cy * d.x + sy * d.z, -sy * d.x + cy * d.z);
    return normalize(d);
}

// Texture coordinate (inside the first eye) of a world direction; z < 0 marks "outside coverage".
vec3 to_uv(vec3 d) {
    float lon = atan(d.x, d.z);
    float lat = asin(clamp(d.y, -1.0, 1.0));
    vec2 uv = vec2(0.5 + lon / radians(eq_cov_h), 0.5 - lat / radians(eq_cov_v));
    float inside = (uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0) ? 1.0 : -1.0;
    return vec3(uv, inside);
}

// Bilinear fetch inside the eye: u wraps around the seam, v stays half a texel inside the eye.
vec4 fetch(vec2 uv) {
    vec2 es = eye_scale();
    uv.x = (eq_cov_h >= 359.9) ? fract(uv.x) : clamp(uv.x, 0.0, 1.0);
    vec2 lo = 0.5 * HOOKED_pt / es, hi = vec2(1.0) - lo;
    uv = clamp(uv, lo, hi) * es;
    return HOOKED_tex(uv);
}

// Catmull-Rom with five bilinear taps: sharp when the source is magnified (narrow field of view).
vec4 fetch_cubic(vec2 uv) {
    vec2 es = eye_scale();
    vec2 size = HOOKED_size * es;
    vec2 sp = uv * size;
    vec2 t1 = floor(sp - 0.5) + 0.5;
    vec2 f = sp - t1;
    vec2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    vec2 w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    vec2 w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    vec2 w3 = f * f * (-0.5 + 0.5 * f);
    vec2 w12 = w1 + w2;
    vec2 t12 = t1 + w2 / w12;
    vec2 t0 = (t1 - 1.0) / size, t3 = (t1 + 2.0) / size;
    t12 /= size;
    vec4 c = fetch(vec2(t12.x, t0.y)) * (w12.x * w0.y)
           + fetch(vec2(t0.x, t12.y)) * (w0.x * w12.y)
           + fetch(vec2(t12.x, t12.y)) * (w12.x * w12.y)
           + fetch(vec2(t3.x, t12.y)) * (w3.x * w12.y)
           + fetch(vec2(t12.x, t3.y)) * (w12.x * w3.y);
    float wsum = w12.x * w0.y + w0.x * w12.y + w12.x * w12.y + w3.x * w12.y + w12.x * w3.y;
    return max(c / wsum, 0.0);
}

vec4 hook() {
    vec2 ts = target_size;
    float aspect = ts.x / ts.y;
    vec2 pos = HOOKED_pos;
    vec2 px = 1.0 / ts;

    // Size of one output pixel on the source, in source texels: from the angle between neighbouring
    // rays, across (longitude, latitude) of the source picture.
    vec3 d0 = ray(pos, aspect);
    float ang = max(acos(clamp(dot(d0, ray(pos + vec2(px.x, 0.0), aspect)), -1.0, 1.0)),
                    acos(clamp(dot(d0, ray(pos + vec2(0.0, px.y), aspect)), -1.0, 1.0)));
    vec2 es = eye_scale();
    vec2 texels = HOOKED_size * es;
    float su = ang * (texels.x / radians(eq_cov_h)) / max(sqrt(1.0 - d0.y * d0.y), 0.05);
    float sv = ang * (texels.y / radians(eq_cov_v));
    float s = max(su, sv);

    vec3 uvi = to_uv(d0);
    if (s <= 1.0) {
        // Magnified: one sharp Catmull-Rom lookup.
        if (uvi.z < 0.0) return vec4(0.0, 0.0, 0.0, 1.0);
        return fetch_cubic(uvi.xy);
    }

    // Minified: average an n x n grid of rays inside the output pixel (bilinear taps).
    int n = int(clamp(ceil(s), 2.0, 4.0));
    vec4 sum = vec4(0.0);
    float cnt = 0.0;
    for (int j = 0; j < n; j++) {
        for (int i = 0; i < n; i++) {
            vec2 o = (vec2(float(i), float(j)) + 0.5) / float(n) - 0.5;
            vec3 uv = to_uv(ray(pos + o * px, aspect));
            if (uv.z > 0.0) sum += fetch(uv.xy);
            cnt += 1.0;
        }
    }
    return vec4(sum.rgb / cnt, 1.0);
}
