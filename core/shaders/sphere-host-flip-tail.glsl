
void main() {
    float py = uFlip == 1 ? gl_FragCoord.y / uTarget.y : 1.0 - gl_FragCoord.y / uTarget.y;
    fragColor = sphere_pixel(vec2(gl_FragCoord.x / uTarget.x, py), uTarget);
}
