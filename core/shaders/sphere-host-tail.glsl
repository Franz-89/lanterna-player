
void main() {
    fragColor = sphere_pixel(vec2(gl_FragCoord.x / uTarget.x, 1.0 - gl_FragCoord.y / uTarget.y), uTarget);
}
