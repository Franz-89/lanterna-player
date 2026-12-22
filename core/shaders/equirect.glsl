// Lanterna: 360 degree video (equirectangular or dual fisheye) -> rectilinear (perspective) view, on the GPU.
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
//   eq_off_h / eq_off_v  where the middle of the source picture lies on the sphere, to the right (+)
//                        and up (+), degrees (a crop of a panorama is not centred; 0 otherwise);
//                        the coverage is measured around it
//   eq_mode   0 equirectangular source, 1 dual fisheye (two circles side by side, Insta360),
//             2 equi-angular cubemap (GoPro MAX: two strips of three faces side by side)
//
// Equi-angular cubemap (eq_mode 2): the frame is two strips side by side, each as high as the frame
// (H) and (3 H + 64) wide: the left strip holds the left, front and right faces, the right strip the
// down, back and up faces turned a quarter. The face core is H - 32 pixels for 90 degrees with the angle
// linear in pixels. The centre face is core + 32 wide (a margin of 16 each side), the outer faces are
// core + 64 wide and each is two halves, one per lens, that repeat 64 pixels around the stitch line
// through the face centre; the halves are blended inside that repetition. No parameters besides the
// frame size. See core/src/video360/gopro.rs.
//
// Dual fisheye (eq_mode 1), per lens N = 1 (left half of the frame) and 2 (right half):
//   eq_lN_u / eq_lN_v  centre of the circle, normalised over the whole frame
//   eq_lN_r            image radius at eq_lN_hfov from the axis, as a fraction of the frame height
//   eq_lN_yaw / eq_lN_pitch / eq_lN_roll  where the lens looks and its turn about its axis
//   eq_lN_hfov         angle from the axis to the edge of the circle (half the field of view)
//   eq_lN_k1 .. k5     lens distortion polynomial (see below); all 0 = equidistant
//   eq_lv_IJ           levelling: row I, column J of the rotation from the levelled world to the
//                      camera (from its accelerometer), applied before looking up the lenses; the
//                      identity when off. In eq_mode 0 it is the pose of the picture (the turn from
//                      the levelled world to the camera), applied before the picture is looked up.
// Lens model: the image radius of a ray at angle theta from the axis is
//   r * HOOKED_size.y / hfov * theta_d,  theta_d = theta * (1 + k1 theta^2 + k2 theta^4 + ... + k5 theta^10)
// (theta in radians; the polynomial of the DJI Osmo 360 calibration). With all k zero this is the plain
// equidistant model, and eq_lN_r is the radius at hfov; with a polynomial it only scales the radius
// (a focal length in disguise), because the edge of the circle is no longer at theta = hfov in
// theta_d terms. The blend weight below follows theta, not theta_d. Where both lenses see a ray (the band around the seam) their pictures are
// blended with weights that fall smoothly to 0 at each lens's edge; where neither does, black.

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

//!PARAM eq_off_h
//!DESC 360: longitude of the middle of the source
//!TYPE DYNAMIC float
//!MINIMUM -180
//!MAXIMUM 180
0.0

//!PARAM eq_off_v
//!DESC 360: latitude of the middle of the source
//!TYPE DYNAMIC float
//!MINIMUM -90
//!MAXIMUM 90
0.0

//!PARAM eq_mode
//!DESC 360: source projection (0 equirectangular, 1 dual fisheye, 2 equi-angular cubemap)
//!TYPE DYNAMIC int
//!MINIMUM 0
//!MAXIMUM 2
0

//!PARAM eq_l1_u
//!DESC 360: lens 1 centre u
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 1
0.25

//!PARAM eq_l1_v
//!DESC 360: lens 1 centre v
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 1
0.5

//!PARAM eq_l1_r
//!DESC 360: lens 1 radius
//!TYPE DYNAMIC float
//!MINIMUM 0.05
//!MAXIMUM 2
0.5

//!PARAM eq_l1_yaw
//!DESC 360: lens 1 yaw
//!TYPE DYNAMIC float
//!MINIMUM -360
//!MAXIMUM 360
0.0

//!PARAM eq_l1_pitch
//!DESC 360: lens 1 pitch
//!TYPE DYNAMIC float
//!MINIMUM -90
//!MAXIMUM 90
0.0

//!PARAM eq_l1_roll
//!DESC 360: lens 1 roll
//!TYPE DYNAMIC float
//!MINIMUM -360
//!MAXIMUM 360
0.0

//!PARAM eq_l1_hfov
//!DESC 360: lens 1 half field of view
//!TYPE DYNAMIC float
//!MINIMUM 30
//!MAXIMUM 150
100.0

//!PARAM eq_l1_k1
//!DESC 360: lens 1 distortion coefficient k1
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_l1_k2
//!DESC 360: lens 1 distortion coefficient k2
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_l1_k3
//!DESC 360: lens 1 distortion coefficient k3
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_l1_k4
//!DESC 360: lens 1 distortion coefficient k4
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_l1_k5
//!DESC 360: lens 1 distortion coefficient k5
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_l2_u
//!DESC 360: lens 2 centre u
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 1
0.75

//!PARAM eq_l2_v
//!DESC 360: lens 2 centre v
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 1
0.5

//!PARAM eq_l2_r
//!DESC 360: lens 2 radius
//!TYPE DYNAMIC float
//!MINIMUM 0.05
//!MAXIMUM 2
0.5

//!PARAM eq_l2_yaw
//!DESC 360: lens 2 yaw
//!TYPE DYNAMIC float
//!MINIMUM -360
//!MAXIMUM 360
180.0

//!PARAM eq_l2_pitch
//!DESC 360: lens 2 pitch
//!TYPE DYNAMIC float
//!MINIMUM -90
//!MAXIMUM 90
0.0

//!PARAM eq_l2_roll
//!DESC 360: lens 2 roll
//!TYPE DYNAMIC float
//!MINIMUM -360
//!MAXIMUM 360
0.0

//!PARAM eq_l2_hfov
//!DESC 360: lens 2 half field of view
//!TYPE DYNAMIC float
//!MINIMUM 30
//!MAXIMUM 150
100.0

//!PARAM eq_l2_k1
//!DESC 360: lens 2 distortion coefficient k1
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_l2_k2
//!DESC 360: lens 2 distortion coefficient k2
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_l2_k3
//!DESC 360: lens 2 distortion coefficient k3
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_l2_k4
//!DESC 360: lens 2 distortion coefficient k4
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_l2_k5
//!DESC 360: lens 2 distortion coefficient k5
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_lv_00
//!DESC 360: levelling rotation, row 0 column 0
//!TYPE DYNAMIC float
//!MINIMUM -1
//!MAXIMUM 1
1.0

//!PARAM eq_lv_01
//!DESC 360: levelling rotation, row 0 column 1
//!TYPE DYNAMIC float
//!MINIMUM -1
//!MAXIMUM 1
0.0

//!PARAM eq_lv_02
//!DESC 360: levelling rotation, row 0 column 2
//!TYPE DYNAMIC float
//!MINIMUM -1
//!MAXIMUM 1
0.0

//!PARAM eq_lv_10
//!DESC 360: levelling rotation, row 1 column 0
//!TYPE DYNAMIC float
//!MINIMUM -1
//!MAXIMUM 1
0.0

//!PARAM eq_lv_11
//!DESC 360: levelling rotation, row 1 column 1
//!TYPE DYNAMIC float
//!MINIMUM -1
//!MAXIMUM 1
1.0

//!PARAM eq_lv_12
//!DESC 360: levelling rotation, row 1 column 2
//!TYPE DYNAMIC float
//!MINIMUM -1
//!MAXIMUM 1
0.0

//!PARAM eq_lv_20
//!DESC 360: levelling rotation, row 2 column 0
//!TYPE DYNAMIC float
//!MINIMUM -1
//!MAXIMUM 1
0.0

//!PARAM eq_lv_21
//!DESC 360: levelling rotation, row 2 column 1
//!TYPE DYNAMIC float
//!MINIMUM -1
//!MAXIMUM 1
0.0

//!PARAM eq_lv_22
//!DESC 360: levelling rotation, row 2 column 2
//!TYPE DYNAMIC float
//!MINIMUM -1
//!MAXIMUM 1
1.0

//!HOOK MAIN
//!BIND HOOKED
//!WIDTH OUTPUT.w
//!HEIGHT OUTPUT.h
//!DESC 360: equirectangular, dual fisheye or cubemap to perspective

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

// Texture coordinate (inside the first eye) of a direction in the picture's frame; z < 0 marks
// "outside coverage". The middle of the picture lies at (eq_off_h, eq_off_v): the longitude is
// measured from it and wrapped to (-pi, pi], so a crop reaches round the back of the sphere.
vec3 to_uv(vec3 d) {
    float lon = atan(d.x, d.z) - radians(eq_off_h);
    lon -= 2.0 * PI * ceil((lon - PI) / (2.0 * PI));
    float lat = asin(clamp(d.y, -1.0, 1.0)) - radians(eq_off_v);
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

// ---- dual fisheye (eq_mode 1) ----

// World direction d in the camera frame: the levelling rotation (eq_lv_IJ, row by row).
vec3 level(vec3 d) {
    return vec3(dot(vec3(eq_lv_00, eq_lv_01, eq_lv_02), d),
                dot(vec3(eq_lv_10, eq_lv_11, eq_lv_12), d),
                dot(vec3(eq_lv_20, eq_lv_21, eq_lv_22), d));
}

// World direction d in the frame of a lens looking at (yaw, pitch) and turned by roll about its axis:
// the inverse of the rotations ray() applies, so a lens with the view's angles sees d at its centre.
vec3 to_lens(vec3 d, float yaw, float pitch, float roll) {
    float y = radians(yaw), cy = cos(y), sy = sin(y);
    d.xz = vec2(cy * d.x - sy * d.z, sy * d.x + cy * d.z);
    float p = radians(pitch), cp = cos(p), sp = sin(p);
    d.yz = vec2(cp * d.y - sp * d.z, sp * d.y + cp * d.z);
    float r = radians(roll), cr = cos(r), sr = sin(r);
    d.xy = vec2(cr * d.x - sr * d.y, sr * d.x + cr * d.y);
    return d;
}

// Bilinear fetch kept half a texel inside the rectangle lo..hi (one lens's half of the frame).
vec4 fetch_rect(vec2 uv, vec2 lo, vec2 hi) {
    vec2 m = 0.5 * HOOKED_pt;
    return HOOKED_tex(clamp(uv, lo + m, hi - m));
}

// Catmull-Rom with five bilinear taps inside lo..hi (as fetch_cubic).
vec4 fetch_cubic_rect(vec2 uv, vec2 lo, vec2 hi) {
    vec2 size = HOOKED_size;
    vec2 sp = uv * size;
    vec2 t1 = floor(sp - 0.5) + 0.5;
    vec2 f = sp - t1;
    vec2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    vec2 w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    vec2 w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    vec2 w3 = f * f * (-0.5 + 0.5 * f);
    vec2 w12 = w1 + w2;
    vec2 t12 = (t1 + w2 / w12) / size;
    vec2 t0 = (t1 - 1.0) / size, t3 = (t1 + 2.0) / size;
    vec4 c = fetch_rect(vec2(t12.x, t0.y), lo, hi) * (w12.x * w0.y)
           + fetch_rect(vec2(t0.x, t12.y), lo, hi) * (w0.x * w12.y)
           + fetch_rect(vec2(t12.x, t12.y), lo, hi) * (w12.x * w12.y)
           + fetch_rect(vec2(t3.x, t12.y), lo, hi) * (w3.x * w12.y)
           + fetch_rect(vec2(t12.x, t3.y), lo, hi) * (w12.x * w3.y);
    float wsum = w12.x * w0.y + w0.x * w12.y + w12.x * w12.y + w3.x * w12.y + w12.x * w3.y;
    return max(c / wsum, 0.0);
}

// What one lens sees in world direction d: xy = texture position, z = blend weight (0 = not seen),
// w = source texels per radian along the ray's worst direction (for the filter choice).
vec4 lens_uv(vec3 d, vec2 c, float r, float yaw, float pitch, float roll, float hfov, vec4 ka, float k5) {
    vec3 q = to_lens(d, yaw, pitch, roll);
    float l = length(q.xy);
    float th = atan(l, q.z);                              // angle off the axis, exact near both poles
    float hf = radians(hfov);
    if (th >= hf) return vec4(0.0);
    float t2 = th * th;
    float td = th * (1.0 + t2 * (ka.x + t2 * (ka.y + t2 * (ka.z + t2 * (ka.w + t2 * k5)))));
    float rho = r * td / hf * HOOKED_size.y;              // pixels from the centre
    vec2 dir = l > 1e-7 ? vec2(q.x, -q.y) / l : vec2(0.0);
    vec2 uv = c + dir * rho / HOOKED_size;
    // Weight: 1 inside, falling to 0 at the edge over twice the overlap with the other lens.
    float ramp = max(2.0 * (hfov - 90.0), 1.0);
    float w = smoothstep(0.0, ramp, hfov - degrees(th));
    // Radial texels per radian, stretched around the axis by theta / sin(theta).
    float tpr = r * HOOKED_size.y / hf * max(1.0, th / max(sin(th), 1e-3));
    return vec4(uv, w, tpr);
}

vec4 lens1_uv(vec3 d) {
    return lens_uv(d, vec2(eq_l1_u, eq_l1_v), eq_l1_r, eq_l1_yaw, eq_l1_pitch, eq_l1_roll, eq_l1_hfov,
                   vec4(eq_l1_k1, eq_l1_k2, eq_l1_k3, eq_l1_k4), eq_l1_k5);
}

vec4 lens2_uv(vec3 d) {
    return lens_uv(d, vec2(eq_l2_u, eq_l2_v), eq_l2_r, eq_l2_yaw, eq_l2_pitch, eq_l2_roll, eq_l2_hfov,
                   vec4(eq_l2_k1, eq_l2_k2, eq_l2_k3, eq_l2_k4), eq_l2_k5);
}

// Blended colour of what the two lenses see (a, b: their lens_uv results); cubic for magnified
// sources, bilinear otherwise.
vec4 dual_blend(vec4 a, vec4 b, bool cubic) {
    float wsum = a.z + b.z;
    if (wsum <= 0.0) return vec4(0.0, 0.0, 0.0, 1.0);
    vec4 c = vec4(0.0);
    if (a.z > 0.0) {
        vec2 lo = vec2(0.0), hi = vec2(0.5, 1.0);
        c += (cubic ? fetch_cubic_rect(a.xy, lo, hi) : fetch_rect(a.xy, lo, hi)) * a.z;
    }
    if (b.z > 0.0) {
        vec2 lo = vec2(0.5, 0.0), hi = vec2(1.0);
        c += (cubic ? fetch_cubic_rect(b.xy, lo, hi) : fetch_rect(b.xy, lo, hi)) * b.z;
    }
    return vec4(c.rgb / wsum, 1.0);
}

// Blended colour of world direction d.
vec4 dual_sample(vec3 d, bool cubic) {
    return dual_blend(lens1_uv(d), lens2_uv(d), cubic);
}

vec4 hook_dual(vec2 pos, vec2 px, float aspect) {
    vec3 r0 = ray(pos, aspect);
    float ang = max(acos(clamp(dot(r0, ray(pos + vec2(px.x, 0.0), aspect)), -1.0, 1.0)),
                    acos(clamp(dot(r0, ray(pos + vec2(0.0, px.y), aspect)), -1.0, 1.0)));
    vec3 d0 = level(r0);
    vec4 a = lens1_uv(d0), b = lens2_uv(d0);
    float s = ang * max(a.z > 0.0 ? a.w : 0.0, b.z > 0.0 ? b.w : 0.0);
    if (s <= 1.0) return dual_blend(a, b, true);
    int n = int(clamp(ceil(s), 2.0, 4.0));
    vec4 sum = vec4(0.0);
    for (int j = 0; j < n; j++) {
        for (int i = 0; i < n; i++) {
            vec2 o = (vec2(float(i), float(j)) + 0.5) / float(n) - 0.5;
            sum += dual_sample(level(ray(pos + o * px, aspect)), false);
        }
    }
    return vec4(sum.rgb / float(n * n), 1.0);
}

// ---- equi-angular cubemap (eq_mode 2) ----

// A cube face of a strip: its frame (axis a out of the face, r to the right of the strip, u up in
// the strip) and where it sits in the frame.
struct EacFace {
    vec3 a;
    vec3 r;
    vec3 u;
    float strip;   // 0: first video track, 1: second
    float x0;      // first column in the strip
    float w;       // width in the strip
    bool seam;     // two halves around a stitch line in the middle
};

EacFace eac_face(vec3 d, float core) {
    float outer = core + 64.0, centre = core + 32.0;
    vec3 ad = abs(d);
    if (ad.z >= ad.x && ad.z >= ad.y) {
        if (d.z > 0.0) return EacFace(vec3(0, 0, 1), vec3(1, 0, 0), vec3(0, 1, 0), 0.0, outer, centre, false);
        return EacFace(vec3(0, 0, -1), vec3(0, 1, 0), vec3(1, 0, 0), 1.0, outer, centre, false);
    }
    if (ad.x >= ad.y) {
        if (d.x > 0.0) return EacFace(vec3(1, 0, 0), vec3(0, 0, -1), vec3(0, 1, 0), 0.0, outer + centre, outer, true);
        return EacFace(vec3(-1, 0, 0), vec3(0, 0, 1), vec3(0, 1, 0), 0.0, 0.0, outer, true);
    }
    if (d.y > 0.0) return EacFace(vec3(0, 1, 0), vec3(0, 0, 1), vec3(1, 0, 0), 1.0, outer + centre, outer, true);
    return EacFace(vec3(0, -1, 0), vec3(0, 0, -1), vec3(1, 0, 0), 1.0, 0.0, outer, true);
}

// One lookup in a strip: column `col`, row `row` (pixels), kept inside the columns lo..hi of the strip.
vec4 eac_tap(float strip, float col, float row, float lo, float hi, bool cubic) {
    float sw = HOOKED_size.x * 0.5;
    vec2 uv = vec2(strip * sw + col, row) / HOOKED_size;
    vec2 l = vec2(strip * sw + lo, 0.0) / HOOKED_size;
    vec2 h = vec2(strip * sw + hi, HOOKED_size.y) / HOOKED_size;
    return cubic ? fetch_cubic_rect(uv, l, h) : fetch_rect(uv, l, h);
}

// Colour of world direction d (+z = the front face).
vec4 eac_sample(vec3 d, bool cubic) {
    float core = HOOKED_size.y - 32.0;
    EacFace f = eac_face(d, core);
    float c = dot(d, f.a);
    float p = atan(dot(d, f.r) / c) * 4.0 / PI;
    float q = atan(dot(d, f.u) / c) * 4.0 / PI;
    float row = HOOKED_size.y * 0.5 - q * core * 0.5;
    if (!f.seam) {
        float col = f.x0 + f.w * 0.5 + p * core * 0.5;
        return eac_tap(f.strip, col, row, f.x0, f.x0 + f.w, cubic);
    }
    // Position along the face without the repeated 64 pixels; the left half holds it as it is, the
    // right half 64 pixels further on. The halves are blended where both hold the picture.
    float u = (p + 1.0) * core * 0.5;
    float mid = f.x0 + f.w * 0.5;
    float wr = smoothstep(core * 0.5 - 32.0, core * 0.5 + 32.0, u);
    vec4 col = vec4(0.0);
    if (wr < 1.0) col += eac_tap(f.strip, f.x0 + u, row, f.x0, mid, cubic) * (1.0 - wr);
    if (wr > 0.0) col += eac_tap(f.strip, f.x0 + u + 64.0, row, mid, f.x0 + f.w, cubic) * wr;
    return col;
}

vec4 hook_eac(vec2 pos, vec2 px, float aspect) {
    vec3 r0 = ray(pos, aspect);
    float ang = max(acos(clamp(dot(r0, ray(pos + vec2(px.x, 0.0), aspect)), -1.0, 1.0)),
                    acos(clamp(dot(r0, ray(pos + vec2(0.0, px.y), aspect)), -1.0, 1.0)));
    // Source texels per radian: the face core spans a quarter turn; the corners of a face are
    // up to 1.5 times denser along some directions.
    float s = ang * (HOOKED_size.y - 32.0) * 2.0 / PI * 1.5;
    if (s <= 1.0) return vec4(max(eac_sample(r0, true).rgb, 0.0), 1.0);
    int n = int(clamp(ceil(s), 2.0, 4.0));
    vec4 sum = vec4(0.0);
    for (int j = 0; j < n; j++) {
        for (int i = 0; i < n; i++) {
            vec2 o = (vec2(float(i), float(j)) + 0.5) / float(n) - 0.5;
            sum += eac_sample(ray(pos + o * px, aspect), false);
        }
    }
    return vec4(sum.rgb / float(n * n), 1.0);
}

vec4 hook() {
    vec2 ts = target_size;
    float aspect = ts.x / ts.y;
    vec2 pos = HOOKED_pos;
    vec2 px = 1.0 / ts;
    if (eq_mode == 1) return hook_dual(pos, px, aspect);
    if (eq_mode == 2) return hook_eac(pos, px, aspect);

    // Size of one output pixel on the source, in source texels: from the angle between neighbouring
    // rays, across (longitude, latitude) of the source picture. The pose of the picture (identity
    // without one) turns the rays into its frame first; it keeps the angles between them.
    vec3 r0 = ray(pos, aspect);
    vec3 d0 = level(r0);
    float ang = max(acos(clamp(dot(r0, ray(pos + vec2(px.x, 0.0), aspect)), -1.0, 1.0)),
                    acos(clamp(dot(r0, ray(pos + vec2(0.0, px.y), aspect)), -1.0, 1.0)));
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
            vec3 uv = to_uv(level(ray(pos + o * px, aspect)));
            if (uv.z > 0.0) sum += fetch(uv.xy);
            cnt += 1.0;
        }
    }
    return vec4(sum.rgb / cnt, 1.0);
}
