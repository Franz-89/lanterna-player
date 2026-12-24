
// The whole surface: the edited picture where the view puts it, black around it.
void main() {
    float down = gl_FragCoord.y / uTarget.y;
    vec2 p = vec2(gl_FragCoord.x / uTarget.x, uFlip > 0.5 ? down : 1.0 - down);
    vec4 c = edit_drawn(p, 1.0 / uTarget);
    fragColor = vec4(edit_on_screen(c.rgb, edit_shown(p)), 1.0);
}
