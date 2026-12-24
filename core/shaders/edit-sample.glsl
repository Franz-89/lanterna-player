// Lanterna: the picture of the photo editor as the view shows it: mirrored, straightened, cropped,
// zoomed. At its own size and larger it is sampled as the saved file is (`core/src/image/edit/sample.rs`):
// Catmull-Rom over 4 x 4 pixels, the edge pixels repeat. Smaller, it is scaled down as mpv does it: a
// Hermite window, on light and not on encoded values. A target defines before this text:
//
//   edit_texture(uv)   one sample of the picture, uv with its origin at the top left
//   edit_size          its size in texels (vec2)
//   edit_exact         1 when every pixel is one pixel of the picture, unchanged
//   edit_empty         1 when what lies outside the picture stays empty
//   edit_shrink        texels of the picture for one pixel of the screen
//   edit_map_*         from a position on the surface to the one in the picture, 0 to 1
//   edit_view_*        from a position on the surface to the one in the shown picture, 0 to 1

vec4 edit_texel(vec2 index) {
    return edit_texture((clamp(index, vec2(0.0), edit_size - 1.0) + 0.5) / edit_size);
}

vec4 edit_weights(float t) {
    float t2 = t * t, t3 = t2 * t;
    return 0.5 * vec4(-t3 + 2.0 * t2 - t, 3.0 * t3 - 5.0 * t2 + 2.0, -3.0 * t3 + 4.0 * t2 + t, t3 - t2);
}

vec4 edit_cubic(vec2 p) {
    vec2 first = floor(p - 0.5);
    vec2 t = p - 0.5 - first;
    vec4 wx = edit_weights(t.x), wy = edit_weights(t.y);
    vec4 sum = vec4(0.0);
    for (int j = 0; j < 4; j++) {
        for (int i = 0; i < 4; i++) {
            sum += wx[i] * wy[j] * edit_texel(first + vec2(float(i) - 1.0, float(j) - 1.0));
        }
    }
    return clamp(sum, 0.0, 1.0);
}

bool edit_outside(vec2 at) {
    return any(lessThan(at, vec2(-1e-6))) || any(greaterThan(at, vec2(1.0 + 1e-6)));
}

// The pixel at `at`, 0 to 1 across and down the picture.
vec4 edit_pixel(vec2 at) {
    if (edit_empty > 0.5 && edit_outside(at)) return vec4(0.0);
    vec2 p = at * edit_size;
    return edit_exact > 0.5 ? edit_texel(floor(p)) : edit_cubic(p);
}

float edit_window(float t) {
    t = abs(t);
    return 1.0 - t * t * (3.0 - 2.0 * t);
}

// The mean around `at` over one pixel of the screen, whose sides are `dx` and `dy` in the picture.
vec4 edit_smaller(vec2 at, vec2 dx, vec2 dy) {
    int n = int(clamp(ceil(edit_shrink) + 1.0, 2.0, 12.0));
    vec4 sum = vec4(0.0);
    float total = 0.0;
    for (int j = 0; j < n; j++) {
        for (int i = 0; i < n; i++) {
            vec2 t = (vec2(float(i), float(j)) + 0.5) / float(n) * 2.0 - 1.0;
            float weight = edit_window(t.x) * edit_window(t.y);
            total += weight;
            vec2 from = at + t.x * dx + t.y * dy;
            if (edit_empty > 0.5 && edit_outside(from)) continue;
            vec4 c = edit_texture(from);
            sum += weight * vec4(c.rgb * c.rgb, c.a);
        }
    }
    sum /= total;
    return vec4(sqrt(sum.rgb), sum.a);
}

vec2 edit_shown(vec2 p) {
    return vec2(edit_view_a * p.x + edit_view_b * p.y + edit_view_c,
                edit_view_d * p.x + edit_view_e * p.y + edit_view_f);
}

// The pixel of the surface at `p` (0 to 1), which is `pixel` wide and high; black beside the picture.
vec4 edit_drawn(vec2 p, vec2 pixel) {
    if (edit_outside(edit_shown(p))) return vec4(0.0, 0.0, 0.0, 1.0);
    vec2 at = vec2(edit_map_a * p.x + edit_map_b * p.y + edit_map_c,
                   edit_map_d * p.x + edit_map_e * p.y + edit_map_f);
    if (edit_shrink < 1.001) return edit_pixel(at);
    return edit_smaller(at, vec2(edit_map_a, edit_map_d) * pixel.x, vec2(edit_map_b, edit_map_e) * pixel.y);
}
