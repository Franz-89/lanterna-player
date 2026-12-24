// The photo editor demo of the home page: three sliders, Enhance and "Compare with the original" change a
// real picture through one SVG colour matrix and a CSS turn. The picture starts as a tilted, dark, cold
// original. Nothing is saved or sent. Without this script the sliders stay disabled and the picture is a still.
const root = document.querySelector('[data-photo-demo]');
if (root) {
  const pic = root.querySelector('[data-pd-pic]');
  const matrix = root.querySelector('[data-pd-matrix]');
  const chip = root.querySelector('[data-pd-chip]');
  const grid = root.querySelector('[data-pd-grid]');
  const compare = root.querySelector('[data-pd-compare]');
  const reset = root.querySelector('[data-pd-reset]');
  const enhance = root.querySelector('[data-pd-enhance]');
  const sliders = [...root.querySelectorAll('input[type="range"][data-pd]')];
  const byName = Object.fromEntries(sliders.map((i) => [i.dataset.pd, i]));
  const RATIO = 16 / 9;
  // Enhance in the app sets levels, exposure and saturation, never the turn or the temperature: of these
  // three sliders it moves only the exposure.
  const ENHANCED = { exposure: 0.4 };
  const reduced = matchMedia('(prefers-reduced-motion: reduce)').matches;
  let comparing = false;
  let glide = 0;
  let gridTimer = 0;

  const sign = (v) => (v > 0 ? '+' : v < 0 ? '−' : '');
  const fmt = {
    exposure: (v) => sign(v) + Math.abs(v).toFixed(2),
    temperature: (v) => sign(v) + Math.abs(Math.round(v)),
    straighten: (v) => (v < 0 ? '−' : '') + Math.abs(v).toFixed(1) + '°',
  };
  const value = (name) => Number(byName[name].value);
  const edited = () => sliders.some((i) => Number(i.value) !== Number(i.defaultValue));

  function paint() {
    const live = !comparing;
    const e = live ? value('exposure') : 0;
    const t = live ? value('temperature') / 100 : 0;
    const a = live ? value('straighten') : 0;
    const g = 2 ** e;
    // warm: more red, less blue; cool: the other way
    matrix.setAttribute('values', `${g * (1 + 0.28 * t)} 0 0 0 0  0 ${g * (1 + 0.04 * t)} 0 0 0  0 0 ${g * (1 - 0.28 * t)} 0 0  0 0 0 1 0`);
    // zoom just enough that the turned picture still covers the frame: no empty corners
    const rad = Math.abs(a) * Math.PI / 180;
    pic.style.transform = `rotate(${a}deg) scale(${Math.cos(rad) + Math.sin(rad) * RATIO})`;
    const state = comparing ? 'compare' : edited() ? 'edited' : 'original';
    chip.textContent = state === 'edited' ? 'Edited' : 'Original';
    chip.dataset.state = state;
    compare.setAttribute('aria-pressed', String(comparing));
  }

  function show(input) {
    const min = Number(input.min), max = Number(input.max);
    const pct = ((input.value - min) / (max - min)) * 100;
    // sliders around a centre fill from the centre
    input.style.setProperty('--pd-lo', `${Math.min(pct, 50)}%`);
    input.style.setProperty('--pd-hi', `${Math.max(pct, 50)}%`);
    const out = root.querySelector(`[data-pd-out="${input.dataset.pd}"]`);
    out.textContent = fmt[input.dataset.pd](Number(input.value));
    input.setAttribute('aria-valuetext', out.textContent);
  }

  function showGrid() {
    grid.dataset.on = '';
    clearTimeout(gridTimer);
  }
  function hideGrid(delay = 500) {
    clearTimeout(gridTimer);
    gridTimer = setTimeout(() => { delete grid.dataset.on; }, delay);
  }

  function setAll(values) {
    for (const [name, v] of Object.entries(values)) { byName[name].value = v; show(byName[name]); }
    paint();
  }

  function glideTo(target) {
    cancelAnimationFrame(glide);
    if (reduced) { setAll(target); return; }
    const from = Object.fromEntries(sliders.map((i) => [i.dataset.pd, Number(i.value)]));
    const t0 = performance.now();
    const step = (now) => {
      const k = Math.min(1, (now - t0) / 600);
      const ease = 1 - (1 - k) ** 3;
      setAll(Object.fromEntries(Object.keys(target).map((n) => [n, from[n] + (target[n] - from[n]) * ease])));
      if (k < 1) glide = requestAnimationFrame(step);
    };
    glide = requestAnimationFrame(step);
  }

  for (const input of sliders) {
    input.disabled = false;
    show(input);
    input.addEventListener('input', () => {
      cancelAnimationFrame(glide);
      comparing = false;
      show(input);
      if (input.dataset.pd === 'straighten') showGrid();
      paint();
    });
    if (input.dataset.pd === 'straighten') {
      for (const ev of ['pointerup', 'pointercancel', 'blur', 'keyup']) input.addEventListener(ev, () => hideGrid(ev === 'keyup' ? 700 : 250));
    }
    input.addEventListener('dblclick', () => { input.value = input.defaultValue; show(input); paint(); });
  }

  // Compare: the original shows while the button is held (pointer or Space and Enter)
  const hold = (on) => { if (comparing !== on) { comparing = on; paint(); } };
  // A click with no press before it (assistive technology) toggles instead.
  let pressed = false;
  compare.addEventListener('pointerdown', (e) => { if (e.button === 0) { pressed = true; hold(true); } });
  compare.addEventListener('click', (e) => { if (e.detail === 0 && !pressed) hold(!comparing); pressed = false; });
  for (const ev of ['pointerup', 'pointercancel', 'pointerleave', 'blur']) compare.addEventListener(ev, () => hold(false));
  compare.addEventListener('keydown', (e) => { if (e.key === ' ' || e.key === 'Enter') { e.preventDefault(); pressed = true; hold(true); } });
  compare.addEventListener('keyup', (e) => { if (e.key === ' ' || e.key === 'Enter') hold(false); });
  compare.addEventListener('contextmenu', (e) => e.preventDefault());

  enhance.addEventListener('click', () => { comparing = false; glideTo(ENHANCED); });
  reset.addEventListener('click', () => {
    cancelAnimationFrame(glide);
    comparing = false;
    setAll(Object.fromEntries(sliders.map((i) => [i.dataset.pd, Number(i.defaultValue)])));
    hideGrid(0);
  });
  for (const b of [compare, reset, enhance]) b.disabled = false;
  root.dataset.ready = '';
  paint();
}
