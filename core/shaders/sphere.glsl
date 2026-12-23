// Lanterna: the projection of a 360 degree picture (equirectangular, dual fisheye, equi-angular
// cubemap) to a rectilinear (perspective) view, as GLSL functions. This is the one text of that
// maths; core assembles it with a small header per target (`core/src/video360/shader.rs`): the mpv
// user shader of the Windows app and the player's fallback (`sphere-mpv-*.glsl`), and the sphere
// pass of the Linux and macOS apps (`sphere-host-*.glsl`, desktop GL and GLES). A target defines
// these names before this text, in its own way, and calls `sphere_pixel` from its entry point.
//
//   sphere_tex(uv)   one bilinear sample of the picture, uv with its origin at the top left
//   uSize            size of the picture in texels (vec2)
//   uTarget          size of the view in pixels (vec2)
//   uYaw uPitch uRoll uFov     the view, degrees: turn right (+), look up (+), tilt the horizon
//                    clockwise (+), horizontal field of view
//   uCovH uCovV      angular coverage of the picture (360 x 180 for a full sphere, 180 x 180 for VR180)
//   uOffH uOffV      where the middle of an equirectangular picture lies on the sphere, to the right
//                    and up, degrees (a crop of a panorama is not centred; 0 otherwise); the
//                    coverage is measured around it
//   uStereo          0 mono, 1 top-bottom, 2 left-right (only the first eye, top or left, is sampled)
//   uMode            0 equirectangular, 1 dual fisheye, 2 equi-angular cubemap
//   uL1Geo uL2Geo    dual fisheye, per lens (vec4): centre u, v over the whole frame, radius at the
//                    half field of view as a fraction of the frame height, that half field of view (degrees)
//   uL1Rot uL2Rot    (vec3) where the lens looks: yaw, pitch, and its roll about its axis, degrees
//   uL1Ka uL2Ka      (vec4) its distortion polynomial k1..k4; uL1K5 uL2K5 (float) k5
//   uLv0 uLv1 uLv2   levelling: the rows of the rotation from the levelled world to the camera (from
//                    its accelerometer), applied before looking up the lenses; the identity when off.
//                    For an equirectangular picture it is the pose of the picture, applied before the
//                    picture is looked up.
//   uEac             equi-angular cubemap (GoPro MAX): core, margin, overlap, strip height in source pixels
//   eac_scale()      source pixels to the picture's texels (the picture may be scaled from the strip height)
//
// Lens model: the image radius in pixels of a ray at angle theta from the axis is
//   r * uSize.y / radians(hfov) * theta_d,
//   theta_d = theta * (1 + k1 theta^2 + k2 theta^4 + ... + k5 theta^10)
// (theta in radians; the polynomial of the DJI Osmo 360 calibration). r is a scale: with all k
// zero the model is the plain equidistant one and r is the radius of the circle's edge (at hfov);
// with a polynomial the edge is no longer there. The blend weight follows theta, not theta_d.
//
// Equi-angular cubemap (uMode 2): the frame is two strips side by side, each as high as the frame
// (H) and (3 H + 64) wide: the left strip holds the left, front and right faces, the right strip
// the down, back and up faces turned a quarter. The face core is H - 32 pixels for 90 degrees with
// the angle linear in pixels. The centre face is core + 32 wide (a margin of 16 each side), the
// outer faces are core + 64 wide and each is two halves, one per lens, that repeat 64 pixels
// around the stitch line through the face centre; the halves are blended inside that repetition.
// See core/src/video360/gopro.rs.

const float PI = 3.14159265358979;

vec2 eye_scale() { return vec2(uStereo == 2 ? 0.5 : 1.0, uStereo == 1 ? 0.5 : 1.0); }

vec3 ray(vec2 pos, float aspect) {
    float th = tan(radians(uFov) * 0.5);
    vec2 c = (pos - 0.5) * 2.0;
    vec3 d = vec3(c.x * th, -c.y * th / aspect, 1.0);
    float r = radians(uRoll), cr = cos(r), sr = sin(r);
    d.xy = vec2(cr * d.x + sr * d.y, -sr * d.x + cr * d.y);
    float p = radians(uPitch), cp = cos(p), sp = sin(p);
    d.yz = vec2(cp * d.y + sp * d.z, -sp * d.y + cp * d.z);
    float y = radians(uYaw), cy = cos(y), sy = sin(y);
    d.xz = vec2(cy * d.x + sy * d.z, -sy * d.x + cy * d.z);
    return normalize(d);
}

// The longitude is measured from the middle of the picture and wrapped to (-pi, pi], so a crop
// reaches round the back of the sphere.
vec3 to_uv(vec3 d) {
    float lon = atan(d.x, d.z) - radians(uOffH);
    lon -= 2.0 * PI * ceil((lon - PI) / (2.0 * PI));
    float lat = asin(clamp(d.y, -1.0, 1.0)) - radians(uOffV);
    vec2 uv = vec2(0.5 + lon / radians(uCovH), 0.5 - lat / radians(uCovV));
    float inside = (uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0) ? 1.0 : -1.0;
    return vec3(uv, inside);
}

vec4 fetch(vec2 uv) {
    vec2 es = eye_scale();
    uv.x = (uCovH >= 359.9) ? fract(uv.x) : clamp(uv.x, 0.0, 1.0);
    vec2 lo = 0.5 / uSize / es, hi = vec2(1.0) - lo;
    uv = clamp(uv, lo, hi) * es;
    return sphere_tex(uv);
}

vec4 fetch_cubic(vec2 uv) {
    vec2 es = eye_scale();
    vec2 size = uSize * es;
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

// ---- dual fisheye (uMode 1) ----

// World direction d in the camera frame: the levelling rotation, row by row.
vec3 level(vec3 d) {
    return vec3(dot(uLv0, d), dot(uLv1, d), dot(uLv2, d));
}

// World direction d in the frame of a lens looking at (yaw, pitch) and turned by roll about its axis.
vec3 to_lens(vec3 d, vec3 rot) {
    float y = radians(rot.x), cy = cos(y), sy = sin(y);
    d.xz = vec2(cy * d.x - sy * d.z, sy * d.x + cy * d.z);
    float p = radians(rot.y), cp = cos(p), sp = sin(p);
    d.yz = vec2(cp * d.y - sp * d.z, sp * d.y + cp * d.z);
    float r = radians(rot.z), cr = cos(r), sr = sin(r);
    d.xy = vec2(cr * d.x - sr * d.y, sr * d.x + cr * d.y);
    return d;
}

// Bilinear fetch kept half a texel inside the rectangle lo..hi (one lens's half of the frame).
vec4 fetch_rect(vec2 uv, vec2 lo, vec2 hi) {
    vec2 m = 0.5 / uSize;
    return sphere_tex(clamp(uv, lo + m, hi - m));
}

// Catmull-Rom with five bilinear taps inside lo..hi (as fetch_cubic).
vec4 fetch_cubic_rect(vec2 uv, vec2 lo, vec2 hi) {
    vec2 size = uSize;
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
vec4 lens_uv(vec3 d, vec4 geo, vec3 rot, vec4 ka, float k5) {
    vec3 q = to_lens(d, rot);
    float l = length(q.xy);
    float th = atan(l, q.z);                              // angle off the axis, exact near both poles
    float hfov = geo.w;
    float hf = radians(hfov);
    if (th >= hf) return vec4(0.0);
    float t2 = th * th;
    float td = th * (1.0 + t2 * (ka.x + t2 * (ka.y + t2 * (ka.z + t2 * (ka.w + t2 * k5)))));
    float rho = geo.z * td / hf * uSize.y;                // pixels from the centre
    vec2 dir = l > 1e-7 ? vec2(q.x, -q.y) / l : vec2(0.0);
    vec2 uv = geo.xy + dir * rho / uSize;
    // Weight: 1 inside, falling to 0 at the edge over twice the overlap with the other lens.
    float ramp = max(2.0 * (hfov - 90.0), 1.0);
    float w = smoothstep(0.0, ramp, hfov - degrees(th));
    // Radial texels per radian, stretched around the axis by theta / sin(theta).
    float tpr = geo.z * uSize.y / hf * max(1.0, th / max(sin(th), 1e-3));
    return vec4(uv, w, tpr);
}

vec4 lens1_uv(vec3 d) { return lens_uv(d, uL1Geo, uL1Rot, uL1Ka, uL1K5); }

vec4 lens2_uv(vec3 d) { return lens_uv(d, uL2Geo, uL2Rot, uL2Ka, uL2K5); }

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

vec4 sphere_dual(vec2 pos, vec2 px, float aspect) {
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

// ---- equi-angular cubemap (uMode 2) ----

struct EacFace {
    vec3 a;
    vec3 r;
    vec3 u;
    float strip;
    float x0;
    float w;
    bool seam;
};

EacFace eac_face(vec3 d, float core, float margin, float overlap) {
    float outer = core + overlap, centre = core + 2.0 * margin;
    vec3 ad = abs(d);
    if (ad.z >= ad.x && ad.z >= ad.y) {
        if (d.z > 0.0) return EacFace(vec3(0.0, 0.0, 1.0), vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), 0.0, outer, centre, false);
        return EacFace(vec3(0.0, 0.0, -1.0), vec3(0.0, 1.0, 0.0), vec3(1.0, 0.0, 0.0), 1.0, outer, centre, false);
    }
    if (ad.x >= ad.y) {
        if (d.x > 0.0) return EacFace(vec3(1.0, 0.0, 0.0), vec3(0.0, 0.0, -1.0), vec3(0.0, 1.0, 0.0), 0.0, outer + centre, outer, true);
        return EacFace(vec3(-1.0, 0.0, 0.0), vec3(0.0, 0.0, 1.0), vec3(0.0, 1.0, 0.0), 0.0, 0.0, outer, true);
    }
    if (d.y > 0.0) return EacFace(vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0), vec3(1.0, 0.0, 0.0), 1.0, outer + centre, outer, true);
    return EacFace(vec3(0.0, -1.0, 0.0), vec3(0.0, 0.0, -1.0), vec3(1.0, 0.0, 0.0), 1.0, 0.0, outer, true);
}

vec4 eac_tap(float strip, float col, float row, float lo, float hi, bool cubic) {
    float sw = uSize.x * 0.5;
    vec2 uv = vec2(strip * sw + col, row) / uSize;
    vec2 l = vec2(strip * sw + lo, 0.0) / uSize;
    vec2 h = vec2(strip * sw + hi, uSize.y) / uSize;
    return cubic ? fetch_cubic_rect(uv, l, h) : fetch_rect(uv, l, h);
}

vec4 eac_sample(vec3 d, bool cubic) {
    float sc = eac_scale();
    float core = uEac.x * sc;
    float margin = uEac.y * sc;
    float overlap = uEac.z * sc;
    EacFace f = eac_face(d, core, margin, overlap);
    float c = dot(d, f.a);
    float p = atan(dot(d, f.r) / c) * 4.0 / PI;
    float q = atan(dot(d, f.u) / c) * 4.0 / PI;
    float row = uSize.y * 0.5 - q * core * 0.5;
    if (!f.seam) {
        float col = f.x0 + f.w * 0.5 + p * core * 0.5;
        return eac_tap(f.strip, col, row, f.x0, f.x0 + f.w, cubic);
    }
    float u = (p + 1.0) * core * 0.5;
    float mid = f.x0 + f.w * 0.5;
    float half_ov = overlap * 0.5;
    float wr = smoothstep(core * 0.5 - half_ov, core * 0.5 + half_ov, u);
    vec4 col = vec4(0.0);
    if (wr < 1.0) col += eac_tap(f.strip, f.x0 + u, row, f.x0, mid, cubic) * (1.0 - wr);
    if (wr > 0.0) col += eac_tap(f.strip, f.x0 + u + overlap, row, mid, f.x0 + f.w, cubic) * wr;
    return col;
}

vec4 sphere_eac(vec2 pos, vec2 px, float aspect) {
    vec3 r0 = ray(pos, aspect);
    float ang = max(acos(clamp(dot(r0, ray(pos + vec2(px.x, 0.0), aspect)), -1.0, 1.0)),
                    acos(clamp(dot(r0, ray(pos + vec2(0.0, px.y), aspect)), -1.0, 1.0)));
    float core = uEac.x * eac_scale();
    float s = ang * core * 2.0 / PI * 1.5;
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

// The colour of the view at `pos` (origin at the top left of the view, 0..1) for a view `ts` pixels
// large. `pos` is for the pixel centre.
vec4 sphere_pixel(vec2 pos, vec2 ts) {
    float aspect = ts.x / ts.y;
    vec2 px = 1.0 / ts;
    if (uMode == 1) return sphere_dual(pos, px, aspect);
    if (uMode == 2) return sphere_eac(pos, px, aspect);

    // The footprint angle comes from the unrotated rays: the pose keeps the angles between them.
    vec3 r0 = ray(pos, aspect);
    vec3 d0 = level(r0);
    float ang = max(acos(clamp(dot(r0, ray(pos + vec2(px.x, 0.0), aspect)), -1.0, 1.0)),
                    acos(clamp(dot(r0, ray(pos + vec2(0.0, px.y), aspect)), -1.0, 1.0)));
    vec2 es = eye_scale();
    vec2 texels = uSize * es;
    float su = ang * (texels.x / radians(uCovH)) / max(sqrt(1.0 - d0.y * d0.y), 0.05);
    float sv = ang * (texels.y / radians(uCovV));
    float s = max(su, sv);

    vec3 uvi = to_uv(d0);
    if (s <= 1.0) {
        if (uvi.z < 0.0) return vec4(0.0, 0.0, 0.0, 1.0);
        return vec4(fetch_cubic(uvi.xy).rgb, 1.0);
    }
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
