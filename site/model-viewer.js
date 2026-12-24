// The 3D model viewer of the home page: one glTF binary, WebGL2, no dependency, no request but the file.
//
// It draws the way Lanterna does (core/shaders/model.wgsl): metallic-roughness shading with the key light
// over the viewer's shoulder, a hemispheric ambient, relief from a normal map worked out with screen-space
// derivatives (the file has no tangents) and the same layer switches. The camera is the app's orbit camera
// (core/src/model3d/camera.rs): a drag across the width turns 180 degrees, inertia after a release, zoom
// towards the pointer, an eased reset.
//
// The page keeps its scroll: the wheel zooms only with Ctrl/Cmd or after a click in the viewer, and a finger
// moving up or down scrolls the page. Nothing loads before the section is near the screen, and nothing is
// drawn while the viewer is off screen, the tab is hidden or the picture is at rest.

const FOV = Math.PI / 4, HOME_YAW = 30, HOME_PITCH = 20, PITCH_LIMIT = 85;
const FIT_MARGIN = 1.08, DRAG_DEG_PER_WIDTH = 180, ZOOM_STEP = 1.1, KEY_STEP_DEG = 15;
const RESET_SECONDS = 0.25, INERTIA_TAU = 0.35, INERTIA_STOP = 3, INERTIA_MAX = 600, VELOCITY_WINDOW = 0.1;
const SPIN_DEG_PER_SECOND = 9, LOST_GRACE_MS = 4000, HINT_MS = 2200;

class ModelError extends Error {}

// ---- vectors and 4x4 column-major matrices

const sub = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
const add = (a, b) => [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
const scale = (a, s) => [a[0] * s, a[1] * s, a[2] * s];
const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const length = (a) => Math.hypot(a[0], a[1], a[2]);
const norm = (a) => scale(a, 1 / (length(a) || 1));
const rad = (degrees) => (degrees * Math.PI) / 180;
const mix = (a, b, t) => a + (b - a) * t;

const multiply = (a, b) => Array.from({ length: 16 }, (_, i) => {
  const c = i >> 2, r = i & 3;
  return a[r] * b[c * 4] + a[4 + r] * b[c * 4 + 1] + a[8 + r] * b[c * 4 + 2] + a[12 + r] * b[c * 4 + 3];
});

function fromTrs(t = [0, 0, 0], [x, y, z, w] = [0, 0, 0, 1], s = [1, 1, 1]) {
  return [
    (1 - 2 * (y * y + z * z)) * s[0], 2 * (x * y + z * w) * s[0], 2 * (x * z - y * w) * s[0], 0,
    2 * (x * y - z * w) * s[1], (1 - 2 * (x * x + z * z)) * s[1], 2 * (y * z + x * w) * s[1], 0,
    2 * (x * z + y * w) * s[2], 2 * (y * z - x * w) * s[2], (1 - 2 * (x * x + y * y)) * s[2], 0,
    t[0], t[1], t[2], 1,
  ];
}

const apply = (m, [x, y, z], w = 1) => [0, 1, 2].map((k) => m[k] * x + m[4 + k] * y + m[8 + k] * z + m[12 + k] * w);

function perspective(aspect, near, far) {
  const f = 1 / Math.tan(FOV / 2);
  return [f / aspect, 0, 0, 0, 0, f, 0, 0, 0, 0, (far + near) / (near - far), -1, 0, 0, (2 * far * near) / (near - far), 0];
}

function lookAt(eye, target) {
  const back = norm(sub(eye, target)), right = norm(cross([0, 1, 0], back)), up = cross(back, right);
  return [right[0], up[0], back[0], 0, right[1], up[1], back[1], 0, right[2], up[2], back[2], 0,
    -dot(right, eye), -dot(up, eye), -dot(back, eye), 1];
}

// ---- the glTF binary: what the file needs, and a clear error for the rest

function parseGlb(buffer) {
  const head = new DataView(buffer);
  if (buffer.byteLength < 20 || head.getUint32(0, true) !== 0x46546c67 || head.getUint32(4, true) !== 2) throw new ModelError('not a glTF 2.0 binary');
  let json = null, bin = null;
  for (let at = 12; at + 8 <= buffer.byteLength; at += 8 + head.getUint32(at, true)) {
    const kind = head.getUint32(at + 4, true);
    if (kind === 0x4e4f534a) json = JSON.parse(new TextDecoder().decode(new Uint8Array(buffer, at + 8, head.getUint32(at, true))));
    else if (kind === 0x004e4942 && bin === null) bin = at + 8;
  }
  if (!json || bin === null) throw new ModelError('no JSON or binary chunk');
  for (const name of json.extensionsRequired || []) if (name !== 'EXT_texture_webp') throw new ModelError(`unsupported extension ${name}`);

  // The values of a tightly packed accessor as a typed array.
  const read = (index, types, kind) => {
    const a = json.accessors[index], type = types[a.componentType], view = json.bufferViews[a.bufferView];
    const parts = { SCALAR: 1, VEC2: 2, VEC3: 3 }[a.type], size = type?.BYTES_PER_ELEMENT * parts;
    if (!type || a.sparse || a.type !== kind || (view.byteStride && view.byteStride !== size)) throw new ModelError(`accessor ${index} is not supported`);
    const start = bin + (view.byteOffset || 0) + (a.byteOffset || 0);
    return start % type.BYTES_PER_ELEMENT ? new type(buffer.slice(start, start + size * a.count)) : new type(buffer, start, a.count * parts);
  };
  const FLOAT = { 5126: Float32Array }, INDEX = { 5121: Uint8Array, 5123: Uint16Array, 5125: Uint32Array };
  const material = (json.materials || [])[0], pbr = material?.pbrMetallicRoughness || {};
  if (!material || json.materials.length > 1) throw new ModelError('exactly one material is supported');
  if (material.alphaMode && material.alphaMode !== 'OPAQUE') throw new ModelError('transparent materials are not supported');

  // The scene's meshes with every vertex moved by its node's world matrix; the box of each named node.
  const out = { positions: [], normals: [], uvs: [], indices: [], boxes: {} };
  const bounds = { min: [Infinity, Infinity, Infinity], max: [-Infinity, -Infinity, -Infinity] };
  const grow = (box, p) => p.forEach((v, k) => { box.min[k] = Math.min(box.min[k], v); box.max[k] = Math.max(box.max[k], v); });
  const visit = (index, parent) => {
    const node = json.nodes[index], world = multiply(parent, node.matrix || fromTrs(node.translation, node.rotation, node.scale));
    if (node.skin || node.weights) throw new ModelError('skins and morph targets are not supported');
    const box = { min: [Infinity, Infinity, Infinity], max: [-Infinity, -Infinity, -Infinity] };
    for (const primitive of node.mesh === undefined ? [] : json.meshes[node.mesh].primitives) {
      if ((primitive.mode ?? 4) !== 4 || primitive.indices === undefined || (primitive.material ?? 0) !== 0) throw new ModelError('only indexed triangles with one material are supported');
      const [position, normal, uv] = [['POSITION', 'VEC3'], ['NORMAL', 'VEC3'], ['TEXCOORD_0', 'VEC2']].map(([name, kind]) => read(primitive.attributes[name], FLOAT, kind));
      const base = out.positions.length / 3;
      for (let i = 0; i < position.length; i += 3) {
        const p = apply(world, [position[i], position[i + 1], position[i + 2]]);
        out.positions.push(...p);
        out.normals.push(...norm(apply(world, [normal[i], normal[i + 1], normal[i + 2]], 0)));
        grow(bounds, p); grow(box, p);
      }
      out.uvs.push(...uv);
      for (const i of read(primitive.indices, INDEX, 'SCALAR')) out.indices.push(i + base);
    }
    if (node.name) out.boxes[node.name] = box;
    for (const child of node.children || []) visit(child, world);
  };
  for (const index of json.scenes[json.scene || 0].nodes) visit(index, fromTrs());

  // The four textures: colour, metal-roughness (roughness in G, metal in B), relief, glow.
  const image = (info) => {
    const texture = json.textures[info.index], picture = json.images[texture.extensions?.EXT_texture_webp?.source ?? texture.source];
    const view = json.bufferViews[picture.bufferView];
    return new Blob([new Uint8Array(buffer, bin + (view.byteOffset || 0), view.byteLength)], { type: picture.mimeType });
  };
  return {
    ...out, bounds, positions: new Float32Array(out.positions), normals: new Float32Array(out.normals),
    uvs: new Float32Array(out.uvs), indices: new Uint32Array(out.indices),
    base: pbr.baseColorFactor || [1, 1, 1, 1], metallic: pbr.metallicFactor ?? 1, roughness: pbr.roughnessFactor ?? 1,
    emissive: material.emissiveFactor || [0, 0, 0], reliefScale: material.normalTexture?.scale ?? 1,
    images: [pbr.baseColorTexture, pbr.metallicRoughnessTexture, material.normalTexture, material.emissiveTexture].map(image),
  };
}

// ---- the shader: model.wgsl in GLSL ES 3.00

const VERTEX = `#version 300 es
uniform mat4 uViewProj;
in vec3 aPosition; in vec3 aNormal; in vec2 aUv;
out vec3 vWorld; out vec3 vNormal; out vec2 vUv;
void main() { vWorld = aPosition; vNormal = aNormal; vUv = aUv; gl_Position = uViewProj * vec4(aPosition, 1.0); }`;

const FRAGMENT = `#version 300 es
precision highp float;
uniform sampler2D uColor, uMetal, uRelief, uGlow;
uniform vec3 uEye, uLight, uRight, uUp, uEmissive;
uniform vec4 uBase;    // linear base colour factor
uniform vec4 uLayers;  // colour, relief, metal, glow: 1 when on
uniform vec4 uParams;  // metallic, roughness, relief strength, 1 while the edges are drawn
uniform vec4 uLamp;    // where the lamp is and how big (radius 0: none): its warm light falls on what faces it
in vec3 vWorld; in vec3 vNormal; in vec2 vUv;
out vec4 outColor;

vec3 toSrgb(vec3 c) {
  vec3 x = clamp(c, 0.0, 1.0);
  return mix(1.055 * pow(x, vec3(1.0 / 2.4)) - 0.055, x * 12.92, vec3(lessThanEqual(x, vec3(0.0031308))));
}
float sky(vec3 d) { return mix(0.07, 0.30, 0.5 + 0.5 * dot(d, uUp)); }

vec3 lighting(vec3 albedo, vec3 n, vec3 v, float metallic, float roughness, vec3 emissive) {
  vec3 key = normalize(uLight), fill = normalize(-0.8 * uRight - 0.35 * uUp + 0.5 * v);
  float diffuseLight = sky(n) + 0.66 * clamp((dot(n, key) + 0.2) / 1.2, 0.0, 1.0) + 0.1 * clamp(dot(n, fill), 0.0, 1.0);
  float lift = 1.0 + 0.9 * (1.0 - sqrt(clamp(dot(albedo, vec3(0.2126, 0.7152, 0.0722)), 0.0, 1.0)));
  float shininess = clamp(2.0 / pow(roughness, 4.0) - 2.0, 4.0, 400.0);
  float highlight = pow(max(dot(n, normalize(key + v)), 0.0), shininess) * min((shininess + 8.0) / 25.0, 6.0) * clamp(dot(n, key) * 4.0, 0.0, 1.0);
  float surroundings = 1.6 * sky(reflect(-v, n)) * (1.0 - 0.5 * roughness);
  return albedo * diffuseLight * (1.0 - 0.3 * metallic) * lift * 0.92
    + mix(vec3(0.04), albedo, metallic) * (0.32 * highlight + metallic * surroundings) + emissive;
}

void main() {
  vec4 texel = texture(uColor, vUv), reliefTexel = texture(uRelief, vUv), metalTexel = texture(uMetal, vUv), glowTexel = texture(uGlow, vUv);
  vec3 dx = dFdx(vWorld), dy = dFdy(vWorld), face = cross(dx, dy);
  vec2 reliefUv = vec2(vUv.x, -vUv.y), reliefDx = dFdx(reliefUv), reliefDy = dFdy(reliefUv);
  if (uParams.w > 0.5) { outColor = vec4(toSrgb(vec3(0.56, 0.68, 0.84)), 1.0); return; }

  vec3 albedo = uLayers.x > 0.5 ? uBase.rgb * texel.rgb : vec3(0.6);
  float metallic = uLayers.z > 0.5 ? uParams.x * metalTexel.b : 0.0, roughness = uLayers.z > 0.5 ? uParams.y * metalTexel.g : 0.7;
  vec3 emissive = uLayers.w > 0.5 ? uEmissive * glowTexel.rgb : vec3(0.0);

  // The side that faces the eye: the geometric normal and the vertex normal are turned to it.
  vec3 v = normalize(uEye - vWorld), geometric = length(face) > 1e-30 ? normalize(face) : v, n = vNormal;
  if (dot(geometric, v) < 0.0) geometric = -geometric;
  float side = 1.0;
  if (length(n) > 1e-6) { n = normalize(n); if (dot(n, geometric) < 0.0) { n = -n; side = -1.0; } } else n = geometric;

  // Relief: the frame of the surface comes from how position and texture coordinates change across the screen.
  if (uLayers.y > 0.5) {
    vec3 acrossY = cross(dy, n), acrossX = cross(n, dx);
    float handed = dot(face, n) >= 0.0 ? 1.0 : -1.0;
    vec3 tangent = (acrossY * reliefDx.x + acrossX * reliefDy.x) * handed, bitangent = (acrossY * reliefDx.y + acrossX * reliefDy.y) * handed;
    float largest = max(dot(tangent, tangent), dot(bitangent, bitangent));
    if (largest > 1e-30) {
      float k = inversesqrt(largest) * uParams.z;
      vec3 bend = reliefTexel.xyz * 2.0 - 1.0;
      n = normalize(tangent * (k * bend.x * side) + bitangent * (k * bend.y * side) + n * bend.z);
    }
  }
  vec3 color = lighting(albedo, n, v, clamp(metallic, 0.0, 1.0), clamp(roughness, 0.06, 1.0), emissive);
  vec3 toLamp = uLamp.xyz - vWorld;
  float reach = length(toLamp) / (1.5 * max(uLamp.w, 1e-4));
  if (uLayers.w > 0.5 && uLamp.w > 0.0) color += albedo * vec3(1.0, 0.56, 0.24) * max(dot(n, normalize(toLamp)), 0.0) * 1.8 / (1.0 + reach * reach);
  outColor = vec4(toSrgb(color), 1.0);
}`;

// ---- the viewer

function start(root) {
  const $ = (selector) => root.querySelector(selector), all = (selector) => [...root.querySelectorAll(selector)];
  const stage = $('[data-mv-stage]'), canvas = $('[data-mv-canvas]'), note = $('[data-mv-note]');
  const loadButton = $('[data-mv-load]'), hint = $('[data-mv-hint]'), layerButtons = all('[data-mv-layer]');
  const reduceMotion = matchMedia('(prefers-reduced-motion: reduce)');
  const layers = { color: true, relief: true, metal: true, glow: true, wire: false };

  let gl, program, uniforms, buffers, textures = [], model, bitmaps, lamp, loading = false;
  let visible = false, raf = 0, last = 0, lostTimer = 0, hintTimer = 0;
  let cssWidth = 1, cssHeight = 1, home, radius = 1, center = [0, 0, 0];
  let cam = { target: [0, 0, 0], yaw: HOME_YAW, pitch: HOME_PITCH, dist: 1 };
  let velocity = null, reset = null, spinning = false, samples = [], pinch = 0, armed = false, inside = false;
  const pointers = new Map();

  const setState = (state) => { root.dataset.state = state; };
  const fail = (message) => {
    setState('failed');
    note.textContent = message;
    note.hidden = false;
    for (const control of all('[data-mv-ui]')) control.hidden = true;
    if (loadButton) loadButton.hidden = true;
    cancelAnimationFrame(raf); raf = 0;
  };

  // ---- loading

  async function load() {
    if (loading) return;
    loading = true;
    setState('loading');
    if (loadButton) loadButton.hidden = true;
    try {
      gl = canvas.getContext('webgl2', { antialias: true, alpha: true, premultipliedAlpha: true, powerPreference: 'high-performance' });
      if (!gl) return fail('This browser has no WebGL 2, so the 3D model stays a picture.');
      const response = await fetch(root.dataset.src);
      if (!response.ok) throw new ModelError(`download failed (${response.status})`);
      model = parseGlb(await response.arrayBuffer());
      const decode = (blob) => createImageBitmap(blob, { premultiplyAlpha: 'none', colorSpaceConversion: 'none' }).catch(() => createImageBitmap(blob));
      bitmaps = await Promise.all(model.images.map(decode));
      const box = model.boxes[root.dataset.lamp];
      lamp = box && { centre: scale(add(box.min, box.max), 0.5), radius: length(sub(box.max, box.min)) / 2 };
      center = scale(add(model.bounds.min, model.bounds.max), 0.5);
      radius = length(sub(model.bounds.max, model.bounds.min)) / 2 || 1;
      createResources();
      setState('ready');
      resize();
      draw();
      for (const control of all('[data-mv-ui]')) control.hidden = false;
      spinning = !reduceMotion.matches;
      wake();
    } catch (error) {
      console.warn('3D model viewer:', error);
      fail(`The 3D model could not be ${error instanceof ModelError ? 'shown' : 'loaded'}, so it stays a picture.`);
    }
  }

  function createResources() {
    const compile = (type, source) => {
      const shader = gl.createShader(type);
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(shader));
      return shader;
    };
    program = gl.createProgram();
    gl.attachShader(program, compile(gl.VERTEX_SHADER, VERTEX));
    gl.attachShader(program, compile(gl.FRAGMENT_SHADER, FRAGMENT));
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program));
    uniforms = new Proxy({}, { get: (cache, name) => (cache[name] ??= gl.getUniformLocation(program, name)) });

    // One interleaved vertex buffer (position, normal, uv), the triangles and the edges of the wireframe.
    const count = model.positions.length / 3, data = new Float32Array(count * 8);
    for (let i = 0; i < count; i++) {
      data.set(model.positions.subarray(i * 3, i * 3 + 3), i * 8);
      data.set(model.normals.subarray(i * 3, i * 3 + 3), i * 8 + 3);
      data.set(model.uvs.subarray(i * 2, i * 2 + 2), i * 8 + 6);
    }
    const seen = new Set(), lines = [], triangles = model.indices;
    for (let i = 0; i < triangles.length; i++) {
      const a = triangles[i], b = triangles[i - (i % 3) + ((i + 1) % 3)], key = Math.min(a, b) * count + Math.max(a, b);
      if (!seen.has(key)) { seen.add(key); lines.push(a, b); }
    }
    const buffer = (target, array) => {
      const id = gl.createBuffer();
      gl.bindBuffer(target, id);
      gl.bufferData(target, array, gl.STATIC_DRAW);
      return id;
    };
    const vao = gl.createVertexArray();
    gl.bindVertexArray(vao);
    buffer(gl.ARRAY_BUFFER, data);
    [['aPosition', 3, 0], ['aNormal', 3, 12], ['aUv', 2, 24]].forEach(([name, size, offset]) => {
      const at = gl.getAttribLocation(program, name);
      gl.enableVertexAttribArray(at);
      gl.vertexAttribPointer(at, size, gl.FLOAT, false, 32, offset);
    });
    buffers = { vao, faces: buffer(gl.ELEMENT_ARRAY_BUFFER, triangles), edges: buffer(gl.ELEMENT_ARRAY_BUFFER, new Uint32Array(lines)), faceCount: triangles.length, edgeCount: lines.length };

    // Colour and glow are sRGB textures; metal-roughness and relief are data.
    const anisotropy = gl.getExtension('EXT_texture_filter_anisotropic');
    textures = bitmaps.map((bitmap, slot) => {
      const texture = gl.createTexture();
      gl.bindTexture(gl.TEXTURE_2D, texture);
      gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
      gl.pixelStorei(gl.UNPACK_COLORSPACE_CONVERSION_WEBGL, gl.NONE);
      gl.texImage2D(gl.TEXTURE_2D, 0, slot % 3 === 0 ? gl.SRGB8_ALPHA8 : gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE, bitmap);
      gl.generateMipmap(gl.TEXTURE_2D);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
      if (anisotropy) gl.texParameterf(gl.TEXTURE_2D, anisotropy.TEXTURE_MAX_ANISOTROPY_EXT, Math.min(8, gl.getParameter(anisotropy.MAX_TEXTURE_MAX_ANISOTROPY_EXT)));
      return texture;
    });
  }

  // ---- camera

  function basis(yaw = cam.yaw, pitch = cam.pitch) {
    const back = [Math.sin(rad(yaw)) * Math.cos(rad(pitch)), Math.sin(rad(pitch)), Math.cos(rad(yaw)) * Math.cos(rad(pitch))];
    const right = norm(cross([0, 1, 0], back));
    return { back, right, up: cross(back, right) };
  }
  const eyeOf = () => add(cam.target, scale(basis().back, cam.dist));

  // The distance at which every vertex is inside the picture with the margin of the app's fit.
  function fit(aspect) {
    const { back, right, up } = basis(HOME_YAW, HOME_PITCH), tangent = Math.tan(FOV / 2);
    let near = 0, far = radius * 100;
    for (let step = 0; step < 40; step++) {
      const d = (near + far) / 2;
      let fits = true;
      for (let i = 0; i < model.positions.length && fits; i += 3) {
        const p = sub(model.positions.subarray(i, i + 3), center), depth = d - dot(p, back);
        fits = depth > 0 && Math.abs(dot(p, right)) / depth * FIT_MARGIN <= tangent * aspect && Math.abs(dot(p, up)) / depth * FIT_MARGIN <= tangent;
      }
      if (fits) far = d; else near = d;
    }
    return far;
  }

  const limits = () => [0.12 * radius, Math.max(home.dist * 3, 4 * radius)];
  function turn(dyaw, dpitch) {
    cam.yaw = ((cam.yaw + dyaw + 540) % 360) - 180;
    cam.pitch = Math.max(-PITCH_LIMIT, Math.min(PITCH_LIMIT, cam.pitch + dpitch));
  }

  // Zoom by `steps` towards the point under the pointer (pixels in the viewer), as the app's zoom_at.
  function zoomAt(steps, px = cssWidth / 2, py = cssHeight / 2) {
    velocity = reset = null;
    const [min, max] = limits(), d = cam.dist, d2 = Math.max(min, Math.min(max, d / ZOOM_STEP ** steps));
    const halfH = d * Math.tan(FOV / 2), { back, right, up } = basis(), forward = scale(back, -1);
    const toPoint = add(add(scale(forward, d), scale(right, ((2 * px) / cssWidth - 1) * halfH * cssWidth / cssHeight)), scale(up, (1 - (2 * py) / cssHeight) * halfH));
    const target = add(add(eyeOf(), scale(toPoint, 1 - d2 / d)), scale(forward, d2)), offset = sub(target, center);
    cam.dist = d2;
    cam.target = length(offset) > 5 * radius ? add(center, scale(norm(offset), 5 * radius)) : target;
    wake();
  }

  function startReset() {
    velocity = null;
    if (reduceMotion.matches) { cam = { ...home }; wake(); return; }
    reset = { from: { ...cam }, dyaw: ((((home.yaw - cam.yaw) % 360) + 540) % 360) - 180, t: 0 };
    wake();
  }

  // Moves the camera by `dt` seconds of reset, coasting or turntable; true while it still moves.
  function advance(dt) {
    if (reset) {
      reset.t = Math.min(1, reset.t + dt / RESET_SECONDS);
      const e = 1 - (1 - reset.t) ** 3, from = reset.from;
      cam = {
        yaw: from.yaw + reset.dyaw * e, pitch: mix(from.pitch, home.pitch, e), dist: mix(from.dist, home.dist, e),
        target: from.target.map((v, k) => mix(v, home.target[k], e)),
      };
      if (reset.t >= 1) { cam = { ...home }; reset = null; }
      return true;
    }
    if (velocity) {
      turn(velocity[0] * dt, velocity[1] * dt);
      velocity = velocity.map((v) => v * Math.exp(-dt / INERTIA_TAU));
      if (Math.hypot(...velocity) < INERTIA_STOP) velocity = null;
      return !!velocity;
    }
    if (spinning && !pointers.size) { turn(SPIN_DEG_PER_SECOND * dt, 0); return true; }
    return false;
  }

  // ---- drawing

  function resize() {
    const box = stage.getBoundingClientRect(), ratio = Math.min(devicePixelRatio || 1, 2);
    cssWidth = Math.max(1, box.width); cssHeight = Math.max(1, box.height);
    canvas.width = Math.round(cssWidth * ratio); canvas.height = Math.round(cssHeight * ratio);
    if (!model) return;
    const atHome = !home || (cam.dist === home.dist && cam.yaw === home.yaw && cam.pitch === home.pitch);
    // The first view: the app's fit, moved by data-frame ("x y z" in radii from the centre, then a distance factor).
    const [x, y, z, zoom] = (root.dataset.frame || '0 0 0 1').split(' ').map(Number);
    home = { target: add(center, scale([x, y, z], radius)), yaw: HOME_YAW, pitch: HOME_PITCH, dist: fit(cssWidth / cssHeight) * zoom };
    if (atHome) cam = { ...home };
    if (visible && root.dataset.state === 'ready' && !gl.isContextLost()) draw();  // setting the canvas size cleared it: draw before the browser paints
  }

  function draw() {
    const eye = eyeOf(), { back, right, up } = basis(), toCentre = length(sub(eye, center));
    const viewProj = multiply(perspective(cssWidth / cssHeight, Math.max(0.01 * radius, toCentre - 1.5 * radius), toCentre + 1.5 * radius), lookAt(eye, cam.target));
    const light = norm(add(add(back, scale(up, 0.5)), scale(right, -0.4)));  // over the viewer's shoulder
    const srgb = (c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
    const params = (edges) => gl.uniform4f(uniforms.uParams, model.metallic, model.roughness, model.reliefScale, edges);
    const drawElements = (buffer, mode, count) => { gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, buffer); gl.drawElements(mode, count, gl.UNSIGNED_INT, 0); };

    gl.viewport(0, 0, canvas.width, canvas.height);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.enable(gl.DEPTH_TEST);
    gl.useProgram(program);
    gl.bindVertexArray(buffers.vao);
    textures.forEach((texture, slot) => { gl.activeTexture(gl.TEXTURE0 + slot); gl.bindTexture(gl.TEXTURE_2D, texture); });
    ['uColor', 'uMetal', 'uRelief', 'uGlow'].forEach((name, slot) => gl.uniform1i(uniforms[name], slot));
    gl.uniformMatrix4fv(uniforms.uViewProj, false, viewProj);
    gl.uniform3fv(uniforms.uEye, eye); gl.uniform3fv(uniforms.uLight, light);
    gl.uniform3fv(uniforms.uRight, right); gl.uniform3fv(uniforms.uUp, up);
    gl.uniform3fv(uniforms.uEmissive, model.emissive.map(srgb));
    gl.uniform4fv(uniforms.uBase, model.base);
    gl.uniform4f(uniforms.uLamp, ...(lamp ? lamp.centre : [0, 0, 0]), lamp ? lamp.radius : 0);
    gl.uniform4f(uniforms.uLayers, +layers.color, +layers.relief, +layers.metal, +layers.glow);
    params(0);
    if (layers.wire) {
      // Hidden lines: the faces go into the depth buffer only, pushed back a little, then the edges in front.
      gl.colorMask(false, false, false, false);
      gl.enable(gl.POLYGON_OFFSET_FILL); gl.polygonOffset(1, 1);
      drawElements(buffers.faces, gl.TRIANGLES, buffers.faceCount);
      gl.disable(gl.POLYGON_OFFSET_FILL);
      gl.colorMask(true, true, true, true);
      params(1);
      drawElements(buffers.edges, gl.LINES, buffers.edgeCount);
    } else {
      drawElements(buffers.faces, gl.TRIANGLES, buffers.faceCount);
    }
    if (lamp) placeGlow(viewProj, eye);
  }

  // The halo is CSS: the script puts it on the lamp (pixels in --mv-x, --mv-y, --mv-r); the Glow layer switches it.
  function placeGlow(viewProj, eye) {
    const [x, y, , w] = [0, 1, 2, 3].map((k) => viewProj[k] * lamp.centre[0] + viewProj[4 + k] * lamp.centre[1] + viewProj[8 + k] * lamp.centre[2] + viewProj[12 + k]);
    const set = (name, value) => stage.style.setProperty(name, `${value}px`);
    set('--mv-x', (x / w * 0.5 + 0.5) * cssWidth);
    set('--mv-y', (0.5 - y / w * 0.5) * cssHeight);
    set('--mv-r', (lamp.radius / (length(sub(eye, lamp.centre)) * Math.tan(FOV / 2))) * (cssHeight / 2));
  }

  // One frame is drawn when something asks (`wake`) and again while the camera moves; at rest nothing runs.
  function wake() {
    if (!raf && visible && !document.hidden && model && gl && !gl.isContextLost() && root.dataset.state === 'ready') raf = requestAnimationFrame(tick);
  }
  function tick(now) {
    raf = 0;
    const moving = advance(last ? Math.min((now - last) / 1000, 0.1) : 0);
    last = moving ? now : 0;
    draw();
    if (moving) wake();
  }

  function setLayer(name, on) {
    layers[name] = on;
    for (const button of layerButtons) if (button.dataset.mvLayer === name) button.setAttribute('aria-pressed', String(on));
    root.dataset.halo = layers.glow && !layers.wire ? 'on' : 'off';
    wake();
  }

  // ---- input

  const showHint = () => {
    hint.hidden = false;
    clearTimeout(hintTimer);
    hintTimer = setTimeout(() => { hint.hidden = true; }, HINT_MS);
  };
  const pinchDistance = () => { const [a, b] = [...pointers.values()]; return Math.hypot(a.x - b.x, a.y - b.y) || 1; };

  stage.addEventListener('pointerdown', (event) => {
    // The buttons over the picture keep their own clicks: a captured pointer would take them away.
    if (event.target.closest('button')) return;
    if (root.dataset.state !== 'ready' || (event.pointerType === 'mouse' && event.button !== 0)) return;
    spinning = false; velocity = reset = null;
    pointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
    stage.setPointerCapture(event.pointerId);
    if (event.pointerType === 'mouse') { armed = true; hint.hidden = true; }
    samples = [];
    pinch = pointers.size === 2 ? pinchDistance() : 0;
    stage.classList.add('is-dragging');
  });

  stage.addEventListener('pointermove', (event) => {
    const p = pointers.get(event.pointerId);
    if (!p) return;
    const dx = event.clientX - p.x, dy = event.clientY - p.y;
    p.x = event.clientX; p.y = event.clientY;
    if (pointers.size === 2) {
      const d = pinchDistance(), box = stage.getBoundingClientRect(), [a, b] = [...pointers.values()];
      if (pinch) zoomAt(Math.log(d / pinch) / Math.log(ZOOM_STEP), (a.x + b.x) / 2 - box.left, (a.y + b.y) / 2 - box.top);
      pinch = d;
      return;
    }
    // A finger turns the model sideways only: up and down belongs to the page.
    const degrees = DRAG_DEG_PER_WIDTH / cssWidth, step = { t: performance.now() / 1000, dyaw: -dx * degrees, dpitch: event.pointerType === 'touch' ? 0 : dy * degrees };
    turn(step.dyaw, step.dpitch);
    samples = [...samples.filter((s) => step.t - s.t < 0.25), step];
    wake();
  });

  const release = (event) => {
    if (!pointers.delete(event.pointerId)) return;
    pinch = 0;
    if (pointers.size) return;
    stage.classList.remove('is-dragging');
    // The model keeps turning at the speed of the last tenth of a second of the drag.
    const now = performance.now() / 1000, recent = samples.filter((s) => now - s.t <= VELOCITY_WINDOW);
    samples = [];
    if (!recent.length) return;
    let v = [recent.reduce((a, s) => a + s.dyaw, 0), recent.reduce((a, s) => a + s.dpitch, 0)].map((c) => c / VELOCITY_WINDOW);
    const speed = Math.hypot(...v);
    if (speed >= INERTIA_STOP && !reduceMotion.matches) { velocity = speed > INERTIA_MAX ? v.map((c) => (c * INERTIA_MAX) / speed) : v; wake(); }
  };
  stage.addEventListener('pointerup', release);
  stage.addEventListener('pointercancel', release);
  stage.addEventListener('pointerenter', () => { inside = true; });
  stage.addEventListener('pointerleave', () => { inside = false; armed = false; });
  stage.addEventListener('blur', () => { armed = false; });

  // The wheel zooms with Ctrl or Cmd (a trackpad pinch arrives that way) or after a click in the viewer.
  stage.addEventListener('wheel', (event) => {
    if (root.dataset.state !== 'ready') return;
    if (!(event.ctrlKey || event.metaKey || (armed && inside))) return showHint();
    event.preventDefault();
    spinning = false;
    const box = stage.getBoundingClientRect(), delta = event.deltaY * (event.deltaMode === 1 ? 33 : 1);
    zoomAt(Math.max(-4, Math.min(4, -delta / (Math.abs(delta) < 40 ? 12 : 66))), event.clientX - box.left, event.clientY - box.top);
  }, { passive: false });

  const KEYS = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, 1], ArrowDown: [0, -1] };
  stage.addEventListener('keydown', (event) => {
    if (root.dataset.state !== 'ready' || event.ctrlKey || event.metaKey || event.altKey) return;
    const key = event.key.toLowerCase();
    if (KEYS[event.key]) { velocity = reset = null; turn(KEYS[event.key][0] * KEY_STEP_DEG, KEYS[event.key][1] * KEY_STEP_DEG); }
    else if (key === '+' || key === '=') zoomAt(1);
    else if (key === '-' || key === '_') zoomAt(-1);
    else if (key === 'r' || key === '0') startReset();
    else if (key === 'w') setLayer('wire', !layers.wire);
    else if (key === ' ' && event.target === stage) { spinning = !spinning; }
    else return;
    if (key !== ' ') spinning = false;
    event.preventDefault();
    wake();
  });

  for (const button of all('[data-mv-zoom]')) {
    button.addEventListener('click', () => {
      spinning = false;
      if (button.dataset.mvZoom === 'reset') startReset(); else zoomAt(button.dataset.mvZoom === 'in' ? 2 : -2);
    });
  }
  for (const button of layerButtons) {
    button.addEventListener('click', () => { spinning = false; setLayer(button.dataset.mvLayer, button.getAttribute('aria-pressed') !== 'true'); });
  }
  loadButton?.addEventListener('click', load);

  // ---- lifecycle: load near the screen, draw only on screen, survive a lost context

  new ResizeObserver(resize).observe(stage);
  // A new pixel ratio (browser zoom, another screen) keeps the CSS size, so only this tells.
  const watchRatio = () => {
    const query = matchMedia(`(resolution: ${devicePixelRatio}dppx)`);
    query.addEventListener('change', () => { resize(); watchRatio(); }, { once: true });
  };
  watchRatio();
  new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting;
    last = 0;
    if (visible) wake(); else { cancelAnimationFrame(raf); raf = 0; }
  }).observe(stage);
  document.addEventListener('visibilitychange', () => { last = 0; if (document.hidden) { cancelAnimationFrame(raf); raf = 0; } else wake(); });

  canvas.addEventListener('webglcontextlost', (event) => {
    event.preventDefault();
    cancelAnimationFrame(raf); raf = 0;
    setState('lost');
    lostTimer = setTimeout(() => fail('The 3D model stopped drawing, so it is a picture again.'), LOST_GRACE_MS);
  });
  canvas.addEventListener('webglcontextrestored', () => {
    if (root.dataset.state !== 'lost') return;
    clearTimeout(lostTimer);
    try { createResources(); setState('ready'); wake(); } catch { fail('The 3D model stopped drawing, so it is a picture again.'); }
  });

  if (navigator.connection?.saveData && loadButton) {
    loadButton.hidden = false;
  } else {
    new IntersectionObserver((entries, observer) => {
      if (entries.some((entry) => entry.isIntersecting)) { observer.disconnect(); load(); }
    }, { rootMargin: '600px 0px' }).observe(root);
  }
}

for (const root of document.querySelectorAll('[data-model-viewer]')) start(root);
