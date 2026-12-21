/* Lanterna site: interactive 360° view of an equirectangular picture.
   Turns slowly on its own; drag (or arrow keys) to look around, + and − to zoom,
   R or the orientation dial to reset. WebGL draws the view; without it the
   picture pans flat. Nothing runs while the view is off screen. */
const reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)');

const VERT = 'attribute vec2 p;void main(){gl_Position=vec4(p,0.,1.);}';
const FRAG = `precision highp float;
uniform sampler2D tex;uniform vec2 res;uniform float yaw,pitch,fov;
const float PI=3.14159265;
void main(){
  vec2 uv=(gl_FragCoord.xy/res)*2.-1.;uv.x*=res.x/res.y;
  vec3 d=normalize(vec3(uv,1./tan(fov*.5)));
  float cp=cos(pitch),sp=sin(pitch);
  d=vec3(d.x,d.y*cp+d.z*sp,-d.y*sp+d.z*cp);
  float cy=cos(yaw),sy=sin(yaw);
  d=vec3(d.x*cy+d.z*sy,d.y,-d.x*sy+d.z*cy);
  vec2 t=vec2(atan(d.x,d.z)/(2.*PI)+.5,.5-asin(clamp(d.y,-1.,1.))/PI);
  gl_FragColor=texture2D(tex,t);
}`;

const FOV_MIN = 0.44;   // about 25°, as in the app
const FOV_MAX = 2.09;   // 120°
const AUTO_SPEED = 0.1; // radians per second
const IDLE_RESUME = 4000;

function initView(root) {
  const canvas = root.querySelector('.v360__canvas');
  const dial = root.querySelector('.v360__dial');
  const dialCone = root.querySelector('.v360__cone');
  const hint = root.querySelector('.v360__hint');
  const start = { yaw: parseFloat(root.dataset.yaw || '0'), pitch: parseFloat(root.dataset.pitch || '0'), fov: parseFloat(root.dataset.fov || '1.45') };
  const view = { ...start };
  const vel = { yaw: 0, pitch: 0 };
  let gl = null, prog = null, uni = {}, ready = false, visible = false, raf = 0, last = 0, lastUser = -Infinity, interacted = false;

  try {
    gl = canvas.getContext('webgl', { antialias: false, alpha: false, preserveDrawingBuffer: false });
  } catch (_) { gl = null; }

  const flat = () => {
    root.classList.add('v360--flat');
    root.style.setProperty('--v360-src', `url("${root.dataset.src}")`);
  };
  if (!gl) { flat(); return; }

  const sh = (type, src) => { const s = gl.createShader(type); gl.shaderSource(s, src); gl.compileShader(s); return s; };
  prog = gl.createProgram();
  gl.attachShader(prog, sh(gl.VERTEX_SHADER, VERT));
  gl.attachShader(prog, sh(gl.FRAGMENT_SHADER, FRAG));
  gl.linkProgram(prog);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) { flat(); return; }
  gl.useProgram(prog);
  const buf = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, buf);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
  const loc = gl.getAttribLocation(prog, 'p');
  gl.enableVertexAttribArray(loc);
  gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);
  for (const n of ['tex', 'res', 'yaw', 'pitch', 'fov']) uni[n] = gl.getUniformLocation(prog, n);

  const img = new Image();
  img.decoding = 'async';
  img.onload = () => {
    let source = img;
    const max = gl.getParameter(gl.MAX_TEXTURE_SIZE);
    if (img.naturalWidth > max) {
      const c = document.createElement('canvas');
      c.width = max; c.height = max / 2;
      c.getContext('2d').drawImage(img, 0, 0, c.width, c.height);
      source = c;
    }
    const tex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGB, gl.RGB, gl.UNSIGNED_BYTE, source);
    gl.uniform1i(uni.tex, 0);
    ready = true;
    root.classList.add('is-ready');
    draw();
    schedule();
  };
  img.onerror = flat;

  const size = () => {
    const r = canvas.getBoundingClientRect();
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = Math.max(1, Math.round(r.width * dpr)), h = Math.max(1, Math.round(r.height * dpr));
    if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; }
  };

  const clampView = () => {
    view.fov = Math.min(FOV_MAX, Math.max(FOV_MIN, view.fov));
    const lim = Math.PI / 2 - view.fov / 2 - 0.02;
    view.pitch = Math.min(lim, Math.max(-lim, view.pitch));
    view.yaw = ((view.yaw + Math.PI) % (2 * Math.PI) + 2 * Math.PI) % (2 * Math.PI) - Math.PI;
  };

  function draw() {
    if (!ready) return;
    size();
    clampView();
    gl.viewport(0, 0, canvas.width, canvas.height);
    gl.uniform2f(uni.res, canvas.width, canvas.height);
    gl.uniform1f(uni.yaw, view.yaw);
    gl.uniform1f(uni.pitch, view.pitch);
    gl.uniform1f(uni.fov, view.fov);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    if (dialCone) dialCone.style.transform = `rotate(${(view.yaw * 180 / Math.PI).toFixed(2)}deg)`;
  }

  const dragging = new Map();
  const autoOn = () => !reduceMotion.matches && dragging.size === 0 && performance.now() - lastUser > IDLE_RESUME;

  function frame(now) {
    raf = 0;
    const dt = last ? Math.min(0.05, (now - last) / 1000) : 0;
    last = now;
    let moving = false;
    if (dragging.size === 0 && (Math.abs(vel.yaw) > 0.003 || Math.abs(vel.pitch) > 0.003)) {
      view.yaw += vel.yaw * dt; view.pitch += vel.pitch * dt;
      const k = Math.exp(-dt * 3.2);
      vel.yaw *= k; vel.pitch *= k;
      moving = true;
    }
    if (autoOn()) { view.yaw += AUTO_SPEED * dt; moving = true; }
    draw();
    if (moving) schedule();
    else last = 0;
    if (!moving && !reduceMotion.matches && dragging.size === 0) {
      clearTimeout(idleTimer);
      idleTimer = setTimeout(schedule, Math.max(0, IDLE_RESUME - (performance.now() - lastUser)) + 20);
    }
  }
  let idleTimer = 0;
  function schedule() {
    if (!raf && visible && ready) { raf = requestAnimationFrame(frame); }
  }
  const touched = () => {
    lastUser = performance.now();
    if (!interacted) { interacted = true; root.classList.add('is-touched'); }
    schedule();
  };

  // Pointer: one pointer looks around, two pointers pinch to zoom.
  let pinch = 0;
  canvas.addEventListener('pointerdown', e => {
    canvas.setPointerCapture(e.pointerId);
    dragging.set(e.pointerId, { x: e.clientX, y: e.clientY, t: performance.now() });
    vel.yaw = vel.pitch = 0;
    root.classList.add('is-dragging');
    if (dragging.size === 2) {
      const [a, b] = [...dragging.values()];
      pinch = Math.hypot(a.x - b.x, a.y - b.y);
    }
    touched();
  });
  canvas.addEventListener('pointermove', e => {
    const p = dragging.get(e.pointerId);
    if (!p) return;
    const now = performance.now();
    if (dragging.size === 2) {
      p.x = e.clientX; p.y = e.clientY;
      const [a, b] = [...dragging.values()];
      const d = Math.hypot(a.x - b.x, a.y - b.y);
      if (pinch > 0 && d > 0) view.fov *= pinch / d;
      pinch = d;
    } else {
      const per = view.fov / canvas.getBoundingClientRect().height;
      const dy = (e.clientX - p.x) * per, dp = (e.clientY - p.y) * per;
      view.yaw -= dy; view.pitch += dp;
      const dt = Math.max(1, now - p.t) / 1000;
      vel.yaw = -dy / dt; vel.pitch = dp / dt;
      p.x = e.clientX; p.y = e.clientY; p.t = now;
    }
    touched();
    draw();
  });
  const up = e => {
    if (!dragging.delete(e.pointerId)) return;
    if (dragging.size < 2) pinch = 0;
    if (dragging.size === 0) {
      root.classList.remove('is-dragging');
      if (reduceMotion.matches) vel.yaw = vel.pitch = 0;
      const lim = 2.5;
      vel.yaw = Math.max(-lim, Math.min(lim, vel.yaw));
      vel.pitch = Math.max(-lim, Math.min(lim, vel.pitch));
    }
    touched();
  };
  canvas.addEventListener('pointerup', up);
  canvas.addEventListener('pointercancel', up);

  // The wheel zooms only once the view has been clicked, so the page still scrolls past it.
  let armed = false;
  root.addEventListener('pointerdown', () => { armed = true; });
  root.addEventListener('pointerleave', () => { armed = false; });
  root.addEventListener('focusout', e => { if (!root.contains(e.relatedTarget)) armed = false; });
  canvas.addEventListener('wheel', e => {
    if (!armed && !e.ctrlKey && !e.metaKey) return;
    e.preventDefault();
    view.fov *= Math.exp(e.deltaY * 0.0015);
    touched();
    draw();
  }, { passive: false });

  const zoom = f => { view.fov *= f; touched(); draw(); };
  const reset = () => { Object.assign(view, start); vel.yaw = vel.pitch = 0; touched(); draw(); };
  root.querySelector('[data-v360-in]')?.addEventListener('click', () => zoom(0.8));
  root.querySelector('[data-v360-out]')?.addEventListener('click', () => zoom(1.25));
  dial?.addEventListener('click', reset);

  root.addEventListener('keydown', e => {
    if (e.target.closest('button') && (e.key === 'Enter' || e.key === ' ')) return;
    const step = view.fov * 0.12;
    const keys = {
      ArrowLeft: () => { view.yaw -= step; }, ArrowRight: () => { view.yaw += step; },
      ArrowUp: () => { view.pitch += step; }, ArrowDown: () => { view.pitch -= step; },
      '+': () => { view.fov *= 0.85; }, '=': () => { view.fov *= 0.85; },
      '-': () => { view.fov *= 1.18; }, _: () => { view.fov *= 1.18; },
      r: () => Object.assign(view, start), R: () => Object.assign(view, start),
    };
    const fn = keys[e.key];
    if (!fn || e.altKey || e.ctrlKey || e.metaKey) return;
    e.preventDefault();
    vel.yaw = vel.pitch = 0;
    fn();
    touched();
    draw();
  });

  if (hint) hint.addEventListener('animationend', () => hint.remove(), { once: true });

  new ResizeObserver(() => draw()).observe(canvas);
  new IntersectionObserver(entries => {
    visible = entries.some(en => en.isIntersecting);
    if (visible) {
      if (!img.src) img.src = root.dataset.src;
      last = 0;
      schedule();
    } else if (raf) { cancelAnimationFrame(raf); raf = 0; }
  }, { rootMargin: '200px 0px' }).observe(root);
  reduceMotion.addEventListener?.('change', schedule);
}

document.querySelectorAll('[data-v360]').forEach(initView);
