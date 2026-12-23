// Lanterna: the colour chain of the photo editor on a pixel of the screen. `edit_colour` works in the
// colours of the file; when the screen's sRGB is another space the pixel goes there and back
// (`edit_wide`). `edit_on` 0 leaves the pixel as it is, and so does a place beside the picture.

float edit_from_srgb(float v) {
    return v <= 0.04045 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4);
}

float edit_as_srgb(float v) {
    v = max(v, 0.0);
    return v <= 0.0031308 ? v * 12.92 : 1.055 * pow(v, 1.0 / 2.4) - 0.055;
}

// `shown` is the place in the shown picture, 0 to 1.
vec3 edit_on_screen(vec3 c, vec2 shown) {
    if (edit_on < 0.5 || any(lessThan(shown, vec2(0.0))) || any(greaterThan(shown, vec2(1.0)))) return c;
    vec2 position = vec2(edit_at_x, edit_at_y) + vec2(edit_at_w, edit_at_h) * shown;
    if (edit_wide < 0.5) return edit_colour(c, position);
    vec3 l = vec3(edit_from_srgb(c.r), edit_from_srgb(c.g), edit_from_srgb(c.b));
    l = vec3(dot(vec3(edit_in_00, edit_in_01, edit_in_02), l),
             dot(vec3(edit_in_10, edit_in_11, edit_in_12), l),
             dot(vec3(edit_in_20, edit_in_21, edit_in_22), l));
    l = edit_decode(edit_colour(edit_encode(l), position));
    l = vec3(dot(vec3(edit_out_00, edit_out_01, edit_out_02), l),
             dot(vec3(edit_out_10, edit_out_11, edit_out_12), l),
             dot(vec3(edit_out_20, edit_out_21, edit_out_22), l));
    return clamp(vec3(edit_as_srgb(l.r), edit_as_srgb(l.g), edit_as_srgb(l.b)), 0.0, 1.0);
}
