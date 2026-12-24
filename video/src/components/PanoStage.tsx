import React, { useLayoutEffect, useRef, useState } from 'react';
import { cancelRender, continueRender, delayRender, staticFile } from 'remotion';

/** Where the picture sits and how it is read, per frame. Lengths are video pixels, angles degrees. */
export interface PanoStageProps {
  /** Centre of the picture on the frame (y down). */
  cx: number;
  cy: number;
  /** Width and height of one half; the two halves lie side by side. */
  w: number;
  h: number;
  /** Space between the two halves. */
  gap: number;
  /** Outer corner radius; w = h = 2 * radius makes a circle. */
  radius: number;
  /** 0 keeps the rounded inner corners of the halves, 1 joins them into one rectangle. */
  join: number;
  /** 0 = two fisheye lenses (front and back), 1 = the flat picture, each half 180 x 180 degrees. */
  unwrap: number;
  /** 0 = flat picture, 1 = perspective view from inside the sphere. */
  enter: number;
  /** Heading of the perspective view. */
  yaw: number;
  /** Horizontal field of view of the perspective view. */
  fov: number;
  /** Lens look: dark rim and amber edge, 1 on the lenses. */
  vignette: number;
  opacity: number;
  /** Angle the view turns during the exposure of one frame, for motion blur. */
  blur: number;
  frame: number;
}

const VERT = `#version 300 es
in vec2 a;
void main() { gl_Position = vec4(a, 0.0, 1.0); }`;

const FRAG = `#version 300 es
precision highp float;
uniform sampler2D uTex;
uniform vec2 uRes;
uniform vec2 uC;
uniform vec2 uBox;
uniform float uGap, uR, uJoin, uUnwrap, uEnter, uYaw, uTanH, uVig, uAlpha, uBlur, uFrame;
out vec4 o;
const float PI = 3.14159265358979;
const float TAU = 6.28318530717959;

float sdRound(vec2 p, vec2 b, vec4 r) {
  r.xy = (p.x > 0.0) ? r.xy : r.zw;
  r.x = (p.y > 0.0) ? r.x : r.y;
  vec2 q = abs(p) - b + r.x;
  return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r.x;
}

// Signed distance to the half that holds q (y up, from the centre), and its local coordinates.
float sdHalf(vec2 q, out vec2 loc, out float side) {
  side = q.x < 0.0 ? -1.0 : 1.0;
  vec2 p = vec2(q.x - side * (uGap * 0.5 + uBox.x * 0.5), q.y);
  vec2 b = uBox * 0.5;
  float r = min(uR, min(b.x, b.y));
  float ri = min(r * (1.0 - uJoin), min(b.x, b.y));
  vec4 rad = side < 0.0 ? vec4(ri, ri, r, r) : vec4(r, r, ri, ri);
  loc = p / b;
  return sdRound(p, b, rad);
}

float wrapPi(float x) { return x - TAU * floor(x / TAU + 0.5); }

// Longitude and latitude (radians) that the screen point q shows.
vec2 look(vec2 q, float yawOff) {
  vec2 loc; float side;
  sdHalf(q, loc, side);
  float lon0 = side < 0.0 ? 0.0 : PI;
  // 1. fisheye lens, equidistant, 180 degrees across the circle
  float r = length(loc);
  float th = r * PI * 0.5;
  vec3 d = r < 1e-5 ? vec3(0.0, 0.0, 1.0) : vec3(sin(th) * loc / r, cos(th));
  vec2 lens = vec2(lon0 + atan(d.x, d.z), asin(clamp(d.y, -1.0, 1.0)));
  // 2. the flat picture: each half is 180 x 180 degrees
  vec2 flt = vec2(lon0 + loc.x * PI * 0.5, loc.y * PI * 0.5);
  // 3. perspective from the centre of the sphere
  float halfW = uBox.x + uGap * 0.5;
  vec3 ray = vec3(q.x / halfW * uTanH, q.y / halfW * uTanH, 1.0);
  vec2 per = vec2(radians(uYaw) + yawOff + atan(ray.x), atan(ray.y / length(ray.xz)));
  vec2 ll = mix(lens, flt, uUnwrap);
  return mix(ll, per, uEnter);
}

float hash(vec2 p) {
  p = fract(p * vec2(443.897, 441.423));
  p += dot(p, p.yx + 19.19);
  return fract((p.x + p.y) * p.x);
}

void main() {
  vec2 pd = vec2(gl_FragCoord.x, uRes.y - gl_FragCoord.y);
  vec2 q = vec2(pd.x - uC.x, uC.y - pd.y);
  vec2 loc; float side;
  float sd = sdHalf(q, loc, side);
  vec2 loc2; float side2;
  float sdS = sdHalf(q + vec2(0.0, 24.0), loc2, side2);
  float shadow = 0.6 * (1.0 - smoothstep(-28.0, 64.0, sdS));
  float cover = clamp(0.5 - sd, 0.0, 1.0);
  vec3 col = vec3(0.0);
  if (cover > 0.0) {
    vec2 a = look(q, 0.0);
    vec2 b = look(q + vec2(1.0, 0.0), 0.0);
    vec2 c = look(q + vec2(0.0, -1.0), 0.0);
    vec2 gx = vec2(wrapPi(b.x - a.x) / TAU, -(b.y - a.y) / PI);
    vec2 gy = vec2(wrapPi(c.x - a.x) / TAU, -(c.y - a.y) / PI);
    int n = uBlur > 1e-5 ? 9 : 1;
    for (int i = 0; i < 9; i++) {
      if (i >= n) break;
      float off = n > 1 ? (float(i) / float(n - 1) - 0.5) * uBlur : 0.0;
      vec2 s = look(q, off);
      col += textureGrad(uTex, vec2(s.x / TAU + 0.5, 0.5 - s.y / PI), gx, gy).rgb;
    }
    col /= float(n);
    float rr = length(loc);
    col *= 1.0 - 0.18 * uVig;
    float lum = dot(col, vec3(0.299, 0.587, 0.114));
    col = mix(vec3(lum), col, 1.0 + 0.1 * uVig);
    col = mix(col, vec3(0.016, 0.02, 0.031), 0.88 * uVig * smoothstep(0.46, 1.0, rr));
    float edge = smoothstep(-2.6, -1.4, sd) * 0.5 * uVig;
    col = mix(col, vec3(1.0, 0.83, 0.52), edge);
  }
  float a = (cover + shadow * (1.0 - cover)) * uAlpha;
  o = vec4(col * cover * uAlpha, a);
}`;

interface Gl {
  gl: WebGL2RenderingContext;
  prog: WebGLProgram;
}

/**
 * The 360 picture drawn per frame with a WebGL2 shader: the front and back fisheye lenses, the flat
 * picture and the perspective view from inside the sphere are one mapping blended by `unwrap` and
 * `enter`. The same frame number draws the same pixels.
 */
export const PanoStage: React.FC<PanoStageProps> = (p) => {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const rig = useRef<Gl | null>(null);
  const [handle] = useState(() => delayRender('360 picture'));
  const released = useRef(false);
  const [ready, setReady] = useState(false);

  useLayoutEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const gl = canvas.getContext('webgl2', { alpha: true, premultipliedAlpha: true, antialias: false, preserveDrawingBuffer: true });
    if (!gl) {
      cancelRender(new Error('WebGL2 is not available'));
      return;
    }
    const compile = (type: number, src: string) => {
      const s = gl.createShader(type)!;
      gl.shaderSource(s, src);
      gl.compileShader(s);
      if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s) ?? 'shader');
      return s;
    };
    const prog = gl.createProgram()!;
    try {
      gl.attachShader(prog, compile(gl.VERTEX_SHADER, VERT));
      gl.attachShader(prog, compile(gl.FRAGMENT_SHADER, FRAG));
    } catch (e) {
      cancelRender(e);
      return;
    }
    gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
      cancelRender(new Error(gl.getProgramInfoLog(prog) ?? 'link'));
      return;
    }
    gl.useProgram(prog);
    const buf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
    const loc = gl.getAttribLocation(prog, 'a');
    gl.enableVertexAttribArray(loc);
    gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);

    const tex = gl.createTexture();
    const img = new Image();
    img.onload = () => {
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE, img);
      gl.generateMipmap(gl.TEXTURE_2D);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.REPEAT);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
      const aniso = gl.getExtension('EXT_texture_filter_anisotropic');
      if (aniso) {
        const max = gl.getParameter(aniso.MAX_TEXTURE_MAX_ANISOTROPY_EXT) as number;
        gl.texParameterf(gl.TEXTURE_2D, aniso.TEXTURE_MAX_ANISOTROPY_EXT, Math.min(8, max));
      }
      rig.current = { gl, prog };
      setReady(true);
    };
    img.onerror = () => cancelRender(new Error('360 picture failed to load'));
    img.src = staticFile('stills/06-desert-360.jpg');
    return () => {
      rig.current = null;
    };
  }, []);

  useLayoutEffect(() => {
    const r = rig.current;
    if (!ready || !r) return;
    const { gl, prog } = r;
    const u = (name: string) => gl.getUniformLocation(prog, name);
    gl.viewport(0, 0, 1920, 1080);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.uniform1i(u('uTex'), 0);
    gl.uniform2f(u('uRes'), 1920, 1080);
    gl.uniform2f(u('uC'), p.cx, p.cy);
    gl.uniform2f(u('uBox'), p.w, p.h);
    gl.uniform1f(u('uGap'), p.gap);
    gl.uniform1f(u('uR'), p.radius);
    gl.uniform1f(u('uJoin'), p.join);
    gl.uniform1f(u('uUnwrap'), p.unwrap);
    gl.uniform1f(u('uEnter'), p.enter);
    gl.uniform1f(u('uYaw'), p.yaw);
    gl.uniform1f(u('uTanH'), Math.tan((p.fov * Math.PI) / 360));
    gl.uniform1f(u('uVig'), p.vignette);
    gl.uniform1f(u('uAlpha'), p.opacity);
    gl.uniform1f(u('uBlur'), (p.blur * Math.PI) / 180);
    gl.uniform1f(u('uFrame'), p.frame);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    if (!released.current) {
      released.current = true;
      continueRender(handle);
    }
  });

  return <canvas ref={canvasRef} width={1920} height={1080} style={{ position: 'absolute', inset: 0, width: 1920, height: 1080 }} />;
};
