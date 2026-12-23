uniform sampler2D uTex;
uniform vec2 uSize;
uniform vec2 uTarget;
uniform float uYaw, uPitch, uRoll, uFov, uCovH, uCovV;
uniform float uOffH, uOffV;
uniform int uStereo;
uniform int uMode;
uniform vec4 uL1Geo, uL2Geo;
uniform vec3 uL1Rot, uL2Rot;
uniform vec4 uL1Ka, uL2Ka;
uniform float uL1K5, uL2K5;
uniform vec3 uLv0, uLv1, uLv2;
uniform vec4 uEac;
out vec4 fragColor;

// uv has its origin at the top left of the picture, which is also v = 0 of the offscreen texture
// (mpv renders into it without flipping).
vec4 sphere_tex(vec2 uv) { return texture(uTex, uv); }

float eac_scale() { return uSize.y / max(uEac.w, 1.0); }

