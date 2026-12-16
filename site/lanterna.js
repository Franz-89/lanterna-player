/* Lanterna site interactions: live hero player demo, keyboard control sync, 226 ms startup race, and GitHub latest release fetch */
const REDUCED = window.matchMedia('(prefers-reduced-motion: reduce)').matches;

/* ------------------------------------------------ 1. GitHub latest release download */
(function initDownload() {
  const FALLBACK_URL = 'https://github.com/Franz-89/lanterna-player/releases/latest';
  const API_URL = 'https://api.github.com/repos/Franz-89/lanterna-player/releases/latest';
  const ASSET_RE = /^Lanterna-Setup-.*-x64\.exe$/;
  const btns = [...document.querySelectorAll('[data-download-btn]')];
  const meta = document.getElementById('dl-meta');

  fetch(API_URL, { headers: { Accept: 'application/vnd.github+json' } })
    .then(r => (r.ok ? r.json() : null))
    .then(rel => {
      if (!rel || !Array.isArray(rel.assets)) return;
      const asset = rel.assets.find(a => ASSET_RE.test(a.name || ''));
      if (!asset || !asset.browser_download_url) return;
      btns.forEach(b => { b.href = asset.browser_download_url; });
      const fileEl = document.querySelector('.dl-file-name');
      if (fileEl && asset.name) fileEl.textContent = asset.name;
      if (meta) {
        const tag = rel.tag_name || 'v0.1.0';
        const mb = asset.size ? `${(asset.size / 1_000_000).toFixed(1)} MB` : '36.4 MB';
        const dt = rel.published_at
          ? new Intl.DateTimeFormat('en-US', { year: 'numeric', month: 'short', day: 'numeric' }).format(new Date(rel.published_at))
          : '';
        meta.textContent = dt ? `${tag} · ${mb} · Released ${dt}` : `${tag} · ${mb} · Windows x64 installer`;
      }
    })
    .catch(() => {
      btns.forEach(b => { if (!b.getAttribute('href')) b.href = FALLBACK_URL; });
    });
})();

/* ------------------------------------------------ 2. Hero live Lanterna player demo */
const FILES = [
  { name: 'Projector_Study_1080p.mkv', dur: 6130, start: 1694 },
  { name: 'Night_Train_4K_HDR.mp4', dur: 5420, start: 2478 },
  { name: 'Workshop_Reel.mov', dur: 760, start: 215 },
  { name: 'Lens_Assembly.webm', dur: 1840, start: 545 },
];
const CHAPTERS = [
  { at: 0.0, code: 'CH 01', name: 'Opening Frame' },
  { at: 0.24, code: 'CH 02', name: 'Lantern Optics' },
  { at: 0.51, code: 'CH 03', name: 'Hardware Decode' },
  { at: 0.77, code: 'CH 04', name: 'Night Reel' },
];
const SUB_MODES = ['English (Forced)', 'English', 'Off'];

function fmtTime(sec) {
  const s = Math.max(0, Math.floor(sec));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = s % 60;
  const pad = n => String(n).padStart(2, '0');
  return `${pad(h)}:${pad(m)}:${pad(r)}`;
}

function chapterFor(frac) {
  let cur = CHAPTERS[0];
  for (const ch of CHAPTERS) if (frac >= ch.at) cur = ch;
  return cur;
}

const state = {
  fileIdx: 0,
  time: FILES[0].start,
  playing: !REDUCED,
  showRemaining: true,
  volume: 76,
  muted: false,
  subIdx: 0,
  speed: 1,
  expanded: false,
  pip: false,
};

const winEl = document.getElementById('hero-player');
const titleEl = document.getElementById('lp-title');
const chChipEl = document.getElementById('lp-ch-chip');
const osdEl = document.getElementById('lp-osd');
const glyphEl = document.getElementById('lp-centre-glyph');
const pipEl = document.getElementById('lp-pip');
const playBtn = document.getElementById('lp-play');
const prevBtn = document.getElementById('lp-prev');
const nextBtn = document.getElementById('lp-next');
const elapsedEl = document.getElementById('lp-elapsed');
const totalBtn = document.getElementById('lp-total');
const seekEl = document.getElementById('lp-seek');
const playedEl = document.getElementById('lp-played');
const knobEl = document.getElementById('lp-knob');
const tipEl = document.getElementById('lp-tip');
const tipThumbEl = document.getElementById('lp-tip-thumb');
const tipChEl = document.getElementById('lp-tip-ch');
const tipTimeEl = document.getElementById('lp-tip-time');
const muteBtn = document.getElementById('lp-mute');
const volEl = document.getElementById('lp-vol');
const volFillEl = document.getElementById('lp-vol-fill');
const subBtn = document.getElementById('lp-sub');
const fsBtn = document.getElementById('lp-fs');
const deckOsdText = document.getElementById('deck-osd-text');

const ICON_PLAY = '<svg width="20" height="20" viewBox="0 0 20 20" fill="currentColor" aria-hidden="true"><path d="M6.2 4.2v11.6L15.8 10z"/></svg>';
const ICON_PAUSE = '<svg width="20" height="20" viewBox="0 0 20 20" fill="currentColor" aria-hidden="true"><path d="M5.5 4h3v12h-3zm6 0h3v12h-3z"/></svg>';
const ICON_VOL_ON = '<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.5 6h2.6l3.4-2.8v9.6L5.1 10H2.5z" fill="currentColor" stroke="none"/><path d="M10.8 5.6a3.4 3.4 0 0 1 0 4.8M12.8 3.8a6 6 0 0 1 0 8.4"/></svg>';
const ICON_VOL_MUTE = '<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.5 6h2.6l3.4-2.8v9.6L5.1 10H2.5z" fill="currentColor" stroke="none"/><path d="m10.8 5.8 3.4 4.4M14.2 5.8l-3.4 4.4"/></svg>';

let osdTimer = 0;
let glyphTimer = 0;

function showOSD(msg) {
  if (osdEl) {
    osdEl.textContent = msg;
    osdEl.classList.add('is-show');
    clearTimeout(osdTimer);
    osdTimer = setTimeout(() => osdEl.classList.remove('is-show'), 1150);
  }
  if (deckOsdText) deckOsdText.textContent = msg;
}

function flashGlyph(playing) {
  if (!glyphEl || REDUCED) return;
  glyphEl.innerHTML = playing ? ICON_PLAY : ICON_PAUSE;
  glyphEl.classList.add('is-flash');
  clearTimeout(glyphTimer);
  glyphTimer = setTimeout(() => glyphEl.classList.remove('is-flash'), 260);
}

function renderPlayer() {
  const file = FILES[state.fileIdx];
  const frac = Math.min(1, Math.max(0, state.time / file.dur));
  const pct = (frac * 100).toFixed(2) + '%';
  const ch = chapterFor(frac);

  if (titleEl) titleEl.textContent = `${file.name} — Lanterna`;
  if (chChipEl) chChipEl.textContent = `${ch.code} · ${ch.name}`;
  if (elapsedEl) elapsedEl.textContent = fmtTime(state.time);
  if (totalBtn) {
    totalBtn.textContent = state.showRemaining
      ? `−${fmtTime(Math.max(0, file.dur - state.time))}`
      : fmtTime(file.dur);
  }
  if (playedEl) playedEl.style.width = pct;
  if (knobEl) knobEl.style.left = pct;
  if (seekEl) {
    seekEl.setAttribute('aria-valuemax', String(file.dur));
    seekEl.setAttribute('aria-valuenow', String(Math.floor(state.time)));
    seekEl.setAttribute('aria-valuetext', `${fmtTime(state.time)} of ${fmtTime(file.dur)}`);
  }
  if (playBtn) {
    playBtn.innerHTML = state.playing ? ICON_PAUSE : ICON_PLAY;
    playBtn.setAttribute('aria-label', state.playing ? 'Pause demo player' : 'Play demo player');
    playBtn.setAttribute('aria-pressed', String(state.playing));
  }
  if (muteBtn) {
    const isSilent = state.muted || state.volume === 0;
    muteBtn.innerHTML = isSilent ? ICON_VOL_MUTE : ICON_VOL_ON;
    muteBtn.setAttribute('aria-label', isSilent ? 'Unmute audio' : 'Mute audio');
    muteBtn.setAttribute('aria-pressed', String(isSilent));
  }
  if (volFillEl) volFillEl.style.width = `${state.muted ? 0 : state.volume}%`;
  if (volEl) volEl.setAttribute('aria-valuenow', String(state.muted ? 0 : state.volume));
  if (subBtn) subBtn.setAttribute('aria-pressed', String(state.subIdx !== 2));
  if (fsBtn) fsBtn.setAttribute('aria-pressed', String(state.expanded));
  if (winEl) winEl.classList.toggle('is-expanded', state.expanded);
  if (pipEl) pipEl.hidden = !state.pip;
}

function togglePlay(fromUser = true) {
  state.playing = !state.playing;
  renderPlayer();
  if (fromUser) {
    flashGlyph(state.playing);
    showOSD(state.playing ? `Playing · ${state.speed}x` : 'Paused');
  }
}

function seekBy(delta) {
  const file = FILES[state.fileIdx];
  state.time = Math.min(file.dur, Math.max(0, state.time + delta));
  renderPlayer();
  showOSD(`${delta >= 0 ? '+' : ''}${delta} s · ${fmtTime(state.time)}`);
}

function switchFile(step) {
  state.fileIdx = (state.fileIdx + step + FILES.length) % FILES.length;
  state.time = FILES[state.fileIdx].start;
  renderPlayer();
  showOSD(`${step > 0 ? 'Next' : 'Previous'} · ${FILES[state.fileIdx].name}`);
}

function toggleMute() {
  state.muted = !state.muted;
  renderPlayer();
  showOSD(state.muted ? 'Audio muted' : `Volume ${state.volume}%`);
}

function toggleFullscreen() {
  state.expanded = !state.expanded;
  renderPlayer();
  showOSD(state.expanded ? 'Fullscreen frame active (F)' : 'Windowed frame');
}

function togglePip() {
  state.pip = !state.pip;
  renderPlayer();
  showOSD(state.pip ? 'Picture-in-Picture on (400px)' : 'Picture-in-Picture off');
}

if (playBtn) playBtn.addEventListener('click', () => togglePlay(true));
if (prevBtn) prevBtn.addEventListener('click', () => switchFile(-1));
if (nextBtn) nextBtn.addEventListener('click', () => switchFile(1));
if (totalBtn) {
  totalBtn.addEventListener('click', () => {
    state.showRemaining = !state.showRemaining;
    renderPlayer();
  });
}
if (muteBtn) muteBtn.addEventListener('click', toggleMute);
if (subBtn) {
  subBtn.addEventListener('click', () => {
    state.subIdx = (state.subIdx + 1) % SUB_MODES.length;
    renderPlayer();
    showOSD(`Subtitles: ${SUB_MODES[state.subIdx]}`);
  });
}
if (fsBtn) fsBtn.addEventListener('click', toggleFullscreen);

/* seek hover preview tooltip + scrub */
if (seekEl) {
  const updateFromClientX = (clientX, commit) => {
    const r = seekEl.getBoundingClientRect();
    const frac = Math.min(1, Math.max(0, (clientX - r.left) / Math.max(1, r.width)));
    const file = FILES[state.fileIdx];
    const sec = frac * file.dur;
    const ch = chapterFor(frac);
    if (tipEl) {
      tipEl.style.left = `${Math.min(88, Math.max(12, frac * 100))}%`;
      if (tipThumbEl) tipThumbEl.style.setProperty('--tx', `${(frac * 100).toFixed(0)}%`);
      if (tipChEl) tipChEl.textContent = ch.name;
      if (tipTimeEl) tipTimeEl.textContent = fmtTime(sec);
      tipEl.classList.add('is-show');
    }
    if (commit) {
      state.time = sec;
      renderPlayer();
      showOSD(`Seek · ${fmtTime(sec)} (${ch.name})`);
    }
  };
  let dragging = false;
  seekEl.addEventListener('pointermove', e => updateFromClientX(e.clientX, dragging));
  seekEl.addEventListener('pointerdown', e => {
    dragging = true;
    seekEl.setPointerCapture(e.pointerId);
    updateFromClientX(e.clientX, true);
  });
  seekEl.addEventListener('pointerup', () => { dragging = false; });
  seekEl.addEventListener('pointerleave', () => { if (!dragging && tipEl) tipEl.classList.remove('is-show'); });
  seekEl.addEventListener('keydown', e => {
    if (e.key === 'ArrowRight') { e.preventDefault(); seekBy(5); }
    if (e.key === 'ArrowLeft') { e.preventDefault(); seekBy(-5); }
  });
}

if (volEl) {
  const setVol = clientX => {
    const r = volEl.getBoundingClientRect();
    state.volume = Math.round(Math.min(100, Math.max(0, ((clientX - r.left) / Math.max(1, r.width)) * 100)));
    state.muted = state.volume === 0;
    renderPlayer();
    showOSD(`Volume ${state.volume}%`);
  };
  volEl.addEventListener('pointerdown', e => setVol(e.clientX));
  volEl.addEventListener('keydown', e => {
    if (e.key === 'ArrowRight' || e.key === 'ArrowUp') { e.preventDefault(); state.muted = false; state.volume = Math.min(100, state.volume + 5); renderPlayer(); showOSD(`Volume ${state.volume}%`); }
    if (e.key === 'ArrowLeft' || e.key === 'ArrowDown') { e.preventDefault(); state.volume = Math.max(0, state.volume - 5); renderPlayer(); showOSD(`Volume ${state.volume}%`); }
  });
}

/* timecode clock (1 Hz tick while playing, paused under reduced motion / headless) */
renderPlayer();
setInterval(() => {
  if (!state.playing || document.hidden) return;
  const file = FILES[state.fileIdx];
  state.time += state.speed;
  if (state.time >= file.dur) state.time = 0;
  renderPlayer();
}, 1000);

/* ------------------------------------------------ 3. Keyboard deck & global page shortcuts */
const keyButtons = [...document.querySelectorAll('.kbd-key[data-key]')];
function hitKeycap(code) {
  const btn = keyButtons.find(b => b.dataset.key === code);
  if (!btn) return;
  btn.classList.add('is-hit');
  setTimeout(() => btn.classList.remove('is-hit'), 260);
}

function triggerAction(code) {
  hitKeycap(code);
  switch (code) {
    case 'Space': togglePlay(true); break;
    case 'ArrowLeft': seekBy(-5); break;
    case 'ArrowRight': seekBy(5); break;
    case 'KeyM': toggleMute(); break;
    case 'KeyF': toggleFullscreen(); break;
    case 'KeyI': togglePip(); break;
    case 'KeyN': switchFile(1); break;
    case 'KeyP': switchFile(-1); break;
    case 'Frame': seekBy(1); showOSD(`Frame step · ${fmtTime(state.time)}`); break;
    case 'CtrlO': showOSD('Open file dialog (Ctrl+O)'); break;
    case 'CtrlS': showOSD(`Screenshot saved · ${fmtTime(state.time)}`); break;
    case 'CtrlComma': showOSD('Settings panel (Ctrl+,)'); break;
  }
}

keyButtons.forEach(btn => {
  btn.addEventListener('click', () => triggerAction(btn.dataset.key));
});

const speedBtns = [...document.querySelectorAll('.kbd-speed-btn[data-speed]')];
speedBtns.forEach(btn => {
  btn.addEventListener('click', () => {
    state.speed = parseFloat(btn.dataset.speed) || 1;
    speedBtns.forEach(b => b.setAttribute('aria-pressed', String(b === btn)));
    showOSD(`Playback speed ${state.speed}x`);
  });
});

document.addEventListener('keydown', e => {
  if (e.metaKey || e.altKey) return;
  const tag = (e.target && e.target.tagName) || '';
  if (/INPUT|TEXTAREA|SELECT/.test(tag) || (e.target && e.target.isContentEditable)) return;

  if (e.ctrlKey) {
    if (e.key === ',') { e.preventDefault(); triggerAction('CtrlComma'); }
    return;
  }
  const onInteractive = e.target && e.target.closest('a, button, [role="slider"], [role="switch"]');
  if (e.code === 'Space' && !onInteractive) { e.preventDefault(); triggerAction('Space'); }
  else if (e.code === 'KeyM') triggerAction('KeyM');
  else if (e.code === 'KeyF') triggerAction('KeyF');
  else if (e.code === 'KeyI') triggerAction('KeyI');
  else if (e.code === 'KeyN') triggerAction('KeyN');
  else if (e.code === 'KeyP') triggerAction('KeyP');
  else if (e.code === 'ArrowRight' && !onInteractive) triggerAction('ArrowRight');
  else if (e.code === 'ArrowLeft' && !onInteractive) triggerAction('ArrowLeft');
});

/* ------------------------------------------------ 4. App-frame playlist & settings switches */
const playlistRows = [...document.querySelectorAll('#playlist-rows .ui-win__row')];
playlistRows.forEach((row, idx) => {
  row.addEventListener('click', () => {
    playlistRows.forEach(r => r.classList.remove('is-active'));
    row.classList.add('is-active');
    if (idx < FILES.length) {
      state.fileIdx = idx;
      state.time = FILES[idx].start;
      renderPlayer();
    }
  });
});

document.querySelectorAll('[data-lt-switch]').forEach(sw => {
  sw.addEventListener('click', () => {
    const next = sw.getAttribute('aria-checked') !== 'true';
    sw.setAttribute('aria-checked', String(next));
  });
});

document.querySelectorAll('.lt-seg').forEach(group => {
  const segs = [...group.querySelectorAll('[data-seg]')];
  segs.forEach(btn => {
    btn.addEventListener('click', () => {
      segs.forEach(b => b.setAttribute('aria-pressed', String(b === btn)));
    });
  });
});

/* ------------------------------------------------ 5. 226 ms startup race replay */
const raceBtn = document.getElementById('race-btn');
const raceClock = document.getElementById('race-clock');
const bar1080 = document.getElementById('race-1080');
const bar4k = document.getElementById('race-4k');
const barCold = document.getElementById('race-cold');

if (raceBtn && raceClock && bar1080 && bar4k && barCold) {
  let rafId = 0;
  raceBtn.addEventListener('click', () => {
    cancelAnimationFrame(rafId);
    if (REDUCED) {
      raceClock.textContent = '226 ms (1080p) · 290 ms (4K HDR)';
      return;
    }
    const start = performance.now();
    const total = 490;
    const step = now => {
      const ms = Math.min(total, now - start);
      bar1080.style.setProperty('--p', String(Math.min(1, ms / 226)));
      bar4k.style.setProperty('--p', String(Math.min(1, ms / 290)));
      barCold.style.setProperty('--p', String(Math.min(1, ms / 490)));
      raceClock.textContent = ms < 226 ? `${Math.round(ms)} ms` : ms < 290 ? `226 ms · 1080p frame up` : `${Math.round(ms)} ms · 4K HDR up`;
      if (ms < total) rafId = requestAnimationFrame(step);
      else raceClock.textContent = '226 ms';
    };
    rafId = requestAnimationFrame(step);
  });
}
