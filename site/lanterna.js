/* Lanterna site interactions: real hero tour video player, chapters, seek thumbnail sprite, WebVTT subtitles, keyboard shortcuts, VLC percentage comparison race, mobile nav/actionbar helpers, and GitHub latest release fetch */
const motionPreference = window.matchMedia('(prefers-reduced-motion: reduce)');

/* ------------------------------------------------ 1. GitHub latest release download */
(function initDownload() {
  const FALLBACK_URL = 'https://github.com/Franz-89/lanterna-player/releases/latest';
  const API_URL = 'https://api.github.com/repos/Franz-89/lanterna-player/releases/latest';
  const WIN_RE = /^Lanterna-Setup-.*-x64\.exe$/;
  const MAC_RE = /^Lanterna-.*-macOS.*\.dmg$/i;
  const ua = navigator.userAgent || '';
  const isMac = !/iPhone|iPad|iPod/.test(ua) && (navigator.userAgentData?.platform === 'macOS' || /Mac/.test(navigator.platform || ua));
  const generic = [...document.querySelectorAll('[data-download-btn]')];
  const labelOnly = [...document.querySelectorAll('[data-download-label]')];
  const sectionBtns = [...document.querySelectorAll('[data-download-os]')];

  // Relabel the generic buttons on a Mac; only the text node changes, the arrow SVG stays.
  if (isMac) {
    [...generic, ...labelOnly].forEach(b => {
      const t = [...b.childNodes].find(n => n.nodeType === 3 && n.textContent.trim());
      if (t) t.textContent = 'Download for Mac';
    });
  }

  const fmtMeta = (rel, asset, tail) => {
    const tag = rel.tag_name || 'v0.1.0';
    const mb = asset.size ? `${(asset.size / 1_000_000).toFixed(1)} MB` : '';
    const dt = rel.published_at
      ? new Intl.DateTimeFormat('en-US', { year: 'numeric', month: 'short', day: 'numeric' }).format(new Date(rel.published_at))
      : '';
    return [tag, mb, dt ? `Released ${dt}` : tail].filter(Boolean).join(' · ');
  };

  fetch(API_URL, { headers: { Accept: 'application/vnd.github+json' } })
    .then(r => (r.ok ? r.json() : null))
    .then(rel => {
      if (!rel || !Array.isArray(rel.assets)) return;
      const found = {
        windows: rel.assets.find(a => WIN_RE.test(a.name || '')),
        mac: rel.assets.find(a => MAC_RE.test(a.name || '')),
      };
      for (const os of ['windows', 'mac']) {
        const asset = found[os];
        if (!asset || !asset.browser_download_url) continue;
        sectionBtns.filter(b => b.dataset.downloadOs === os).forEach(b => { b.href = asset.browser_download_url; });
        const fileEl = document.querySelector(`[data-dl-file="${os}"]`);
        if (fileEl && asset.name) fileEl.textContent = asset.name;
        const metaEl = document.querySelector(`[data-dl-meta="${os}"]`);
        if (metaEl) metaEl.textContent = fmtMeta(rel, asset, os === 'mac' ? 'Universal disk image' : 'Windows x64 installer');
      }
      const own = isMac ? found.mac : found.windows;
      if (own && own.browser_download_url) generic.forEach(b => { b.href = own.browser_download_url; });
    })
    .catch(() => {
      [...generic, ...sectionBtns].forEach(b => { if (!b.getAttribute('href')) b.href = FALLBACK_URL; });
    });
})();

/* ------------------------------------------------ 2. Hero real video player */
const DEFAULT_DUR = 42.0;
const THUMB_COLS = 7;
const THUMB_W = 160;
const THUMB_H = 90;
const THUMB_COUNT = 42;
const CHAPTERS = [
  { time: 0.0, code: 'CH 01', name: 'Intro' },
  { time: 4.0, code: 'CH 02', name: 'Fast Start' },
  { time: 10.4, code: 'CH 03', name: 'Audio & Subtitles' },
  { time: 16.0, code: 'CH 04', name: 'Resume' },
  { time: 20.4, code: 'CH 05', name: 'Folder Playlist' },
  { time: 764 / 30, code: 'CH 06', name: 'Seek Previews' },
  { time: 914 / 30, code: 'CH 07', name: 'Keys & PiP' },
  { time: 36.0, code: 'CH 08', name: 'Free for Windows' },
];

function fmtTime(sec) {
  const s = Math.max(0, Math.floor(Number.isFinite(sec) ? sec : 0));
  const m = Math.floor(s / 60);
  const r = s % 60;
  return `${String(m).padStart(2, '0')}:${String(r).padStart(2, '0')}`;
}

function chapterIndexAt(sec) {
  let idx = 0;
  for (let i = 0; i < CHAPTERS.length; i++) {
    if (sec + 0.05 >= CHAPTERS[i].time) idx = i;
  }
  return idx;
}

const winEl = document.getElementById('hero-player');
const videoEl = document.getElementById('lp-video');
const chChipEl = document.getElementById('lp-ch-chip');
const osdEl = document.getElementById('lp-osd');
const glyphEl = document.getElementById('lp-centre-glyph');
const posterPlayBtn = document.getElementById('lp-poster-play');
const subOverlayEl = document.getElementById('lp-sub-overlay');
const pipEl = document.getElementById('lp-pip');
const playBtn = document.getElementById('lp-play');
const prevBtn = document.getElementById('lp-prev');
const nextBtn = document.getElementById('lp-next');
const elapsedEl = document.getElementById('lp-elapsed');
const totalBtn = document.getElementById('lp-total');
const seekEl = document.getElementById('lp-seek');
const bufEl = document.getElementById('lp-buf');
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
const ICON_VOL_HIGH = '<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.5 6h2.6l3.4-2.8v9.6L5.1 10H2.5z" fill="currentColor" stroke="none"/><path d="M10.8 5.6a3.4 3.4 0 0 1 0 4.8M12.8 3.8a6 6 0 0 1 0 8.4"/></svg>';
const ICON_VOL_LOW = '<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.5 6h2.6l3.4-2.8v9.6L5.1 10H2.5z" fill="currentColor" stroke="none"/><path d="M10.8 5.6a3.4 3.4 0 0 1 0 4.8"/></svg>';
const ICON_VOL_MUTE = '<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.5 6h2.6l3.4-2.8v9.6L5.1 10H2.5z" fill="currentColor" stroke="none"/><path d="m10.8 5.8 3.4 4.4M14.2 5.8l-3.4 4.4"/></svg>';
const ICON_FS_ENTER = '<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.5 6V2.5H6M10 2.5h3.5V6M13.5 10v3.5H10M6 13.5H2.5V10"/></svg>';
const ICON_FS_EXIT = '<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6 2.5V6H2.5M13.5 6H10V2.5M10 13.5V10h3.5M2.5 10H6v3.5"/></svg>';

const state = {
  showRemaining: true,
  volume: 76,
  muted: true,
  subsOn: false,
  speed: 1,
  pip: false,
  thumbsLoaded: false,
};

let osdTimer = 0;
let glyphTimer = 0;

function showOSD(msg) {
  if (osdEl) {
    osdEl.textContent = msg;
    osdEl.classList.add('is-show');
    clearTimeout(osdTimer);
    osdTimer = setTimeout(() => osdEl.classList.remove('is-show'), 1150);
  }
  if (deckOsdText) { deckOsdText.dataset.action = "true"; deckOsdText.textContent = msg; }
}

function flashGlyph(playing) {
  if (!glyphEl || motionPreference.matches) return;
  glyphEl.innerHTML = playing ? ICON_PLAY : ICON_PAUSE;
  glyphEl.classList.add('is-flash');
  clearTimeout(glyphTimer);
  glyphTimer = setTimeout(() => glyphEl.classList.remove('is-flash'), 260);
}

function getDuration() {
  return videoEl && Number.isFinite(videoEl.duration) && videoEl.duration > 0
    ? videoEl.duration
    : DEFAULT_DUR;
}

function getCurrentTime() {
  return videoEl && Number.isFinite(videoEl.currentTime) ? videoEl.currentTime : 0;
}

function isFullscreenActive() {
  const fsEl = document.fullscreenElement || document.webkitFullscreenElement;
  return Boolean(fsEl && (fsEl === winEl || fsEl === videoEl));
}

function updateSubtitleOverlay() {
  if (!subOverlayEl || !videoEl) return;
  if (!state.subsOn) {
    subOverlayEl.hidden = true;
    subOverlayEl.textContent = '';
    return;
  }
  const track = videoEl.textTracks && videoEl.textTracks[0];
  if (!track || !track.activeCues || track.activeCues.length === 0) {
    subOverlayEl.hidden = true;
    subOverlayEl.textContent = '';
    return;
  }
  const lines = [];
  for (let i = 0; i < track.activeCues.length; i++) {
    const t = track.activeCues[i].text;
    if (t) lines.push(t);
  }
  if (lines.length) {
    subOverlayEl.textContent = lines.join('\n');
    subOverlayEl.hidden = false;
  } else {
    subOverlayEl.hidden = true;
  }
}

function renderPlayer() {
  const dur = getDuration();
  const cur = Math.min(dur, Math.max(0, getCurrentTime()));
  const frac = dur > 0 ? cur / dur : 0;
  const pct = `${(frac * 100).toFixed(2)}%`;
  const ch = CHAPTERS[chapterIndexAt(cur)];
  const isPlaying = Boolean(videoEl && !videoEl.paused && !videoEl.ended);

  if (chChipEl) chChipEl.textContent = `${ch.code} · ${ch.name}`;
  if (elapsedEl) elapsedEl.textContent = fmtTime(cur);
  if (totalBtn) {
    totalBtn.textContent = state.showRemaining
      ? `−${fmtTime(Math.max(0, dur - cur))}`
      : fmtTime(dur);
  }
  if (playedEl) playedEl.style.width = pct;
  if (knobEl) knobEl.style.left = pct;
  if (bufEl && videoEl && videoEl.buffered && videoEl.buffered.length > 0 && dur > 0) {
    const end = videoEl.buffered.end(videoEl.buffered.length - 1);
    bufEl.style.width = `${Math.min(100, (end / dur) * 100).toFixed(1)}%`;
  }
  if (seekEl) {
    seekEl.setAttribute('aria-valuemax', String(Math.round(dur)));
    seekEl.setAttribute('aria-valuenow', String(Math.floor(cur)));
    seekEl.setAttribute('aria-valuetext', `${fmtTime(cur)} of ${fmtTime(dur)}, ${ch.name}`);
  }
  if (playBtn) {
    if (playBtn.getAttribute('aria-pressed') !== String(isPlaying)) {
      playBtn.innerHTML = isPlaying ? ICON_PAUSE : ICON_PLAY;
    }
    playBtn.setAttribute('aria-label', isPlaying ? 'Pause video' : 'Play video');
    playBtn.setAttribute('aria-pressed', String(isPlaying));
  }
  if (posterPlayBtn) {
    posterPlayBtn.hidden = isPlaying || cur > 0;
    if (deckOsdText && !deckOsdText.dataset.action) deckOsdText.textContent = isPlaying ? 'Playing · Space to pause' : 'Paused · Space to play';
  }
  if (muteBtn) {
    const isSilent = state.muted || state.volume === 0;
    const level = isSilent ? 'mute' : state.volume < 45 ? 'low' : 'high';
    if (muteBtn.dataset.level !== level) {
      muteBtn.dataset.level = level;
      muteBtn.innerHTML = isSilent ? ICON_VOL_MUTE : state.volume < 45 ? ICON_VOL_LOW : ICON_VOL_HIGH;
    }
    muteBtn.setAttribute('aria-label', isSilent ? 'Unmute audio' : 'Mute audio');
    muteBtn.setAttribute('aria-pressed', String(isSilent));
  }
  const shownVol = state.muted ? 0 : state.volume;
  if (volFillEl) volFillEl.style.width = `${shownVol}%`;
  if (volEl) volEl.setAttribute('aria-valuenow', String(shownVol));
  if (subBtn) subBtn.setAttribute('aria-pressed', String(state.subsOn));
  const fs = isFullscreenActive();
  if (fsBtn) {
    if (fsBtn.getAttribute('aria-pressed') !== String(fs)) fsBtn.innerHTML = fs ? ICON_FS_EXIT : ICON_FS_ENTER;
    fsBtn.setAttribute('aria-label', fs ? 'Exit fullscreen' : 'Enter fullscreen');
    fsBtn.setAttribute('aria-pressed', String(fs));
  }
  if (pipEl) pipEl.hidden = !state.pip;
}

function togglePlay(fromUser = true) {
  if (!videoEl) return;
  if (videoEl.paused || videoEl.ended) {
    const p = videoEl.play();
    if (p && typeof p.catch === 'function') p.catch(() => renderPlayer());
    if (fromUser) {
      flashGlyph(true);
      showOSD(`Playing · ${state.speed}x`);
    }
  } else {
    videoEl.pause();
    if (fromUser) {
      flashGlyph(false);
      showOSD('Paused');
    }
  }
  renderPlayer();
}

function seekTo(sec, announce) {
  if (!videoEl) return;
  const dur = getDuration();
  const next = Math.min(dur, Math.max(0, sec));
  videoEl.currentTime = next;
  renderPlayer();
  updateSubtitleOverlay();
  if (announce) showOSD(announce);
}

function seekBy(delta) {
  const dur = getDuration();
  const next = Math.min(dur, Math.max(0, getCurrentTime() + delta));
  seekTo(next, `${delta >= 0 ? '+' : ''}${delta} s · ${fmtTime(next)}`);
}

function jumpChapter(step) {
  const curIdx = chapterIndexAt(getCurrentTime());
  const nextIdx = (curIdx + step + CHAPTERS.length) % CHAPTERS.length;
  const ch = CHAPTERS[nextIdx];
  seekTo(ch.time, `${ch.code} · ${ch.name}`);
}

function setVolume(vol, announce = true) {
  state.volume = Math.round(Math.min(100, Math.max(0, vol)));
  state.muted = state.volume === 0;
  if (videoEl) {
    videoEl.volume = state.volume / 100;
    videoEl.muted = state.muted;
  }
  renderPlayer();
  if (announce) showOSD(state.muted ? 'Audio muted' : `Volume ${state.volume}%`);
}

function toggleMute() {
  if (state.muted || state.volume === 0) {
    if (state.volume === 0) state.volume = 76;
    state.muted = false;
  } else {
    state.muted = true;
  }
  if (videoEl) {
    videoEl.volume = state.volume / 100;
    videoEl.muted = state.muted;
  }
  renderPlayer();
  showOSD(state.muted ? 'Audio muted' : `Volume ${state.volume}%`);
}

function toggleSubtitles() {
  state.subsOn = !state.subsOn;
  if (videoEl && videoEl.textTracks && videoEl.textTracks[0]) {
    const track = videoEl.textTracks[0];
    track.mode = state.subsOn ? 'hidden' : 'disabled';
  }
  renderPlayer();
  updateSubtitleOverlay();
  showOSD(state.subsOn ? 'Subtitles: English' : 'Subtitles: Off');
}

function toggleFullscreen() {
  if (!winEl) return;
  if (isFullscreenActive()) {
    const exit = document.exitFullscreen || document.webkitExitFullscreen;
    if (exit) exit.call(document)?.catch?.(() => {});
  } else {
    const req = winEl.requestFullscreen || winEl.webkitRequestFullscreen;
    if (!req && videoEl.webkitEnterFullscreen) { videoEl.webkitEnterFullscreen(); return; }
    if (req) {
      const res = req.call(winEl);
      if (res && typeof res.catch === 'function') res.catch(() => {});
    }
  }
}

function togglePip() {
  state.pip = !state.pip;
  renderPlayer();
  showOSD(state.pip ? 'Picture-in-Picture preview' : 'Picture-in-Picture off');
}

function frameStep(dir) {
  if (!videoEl) return;
  if (!videoEl.paused) videoEl.pause();
  const next = Math.min(getDuration(), Math.max(0, getCurrentTime() + (dir / 30)));
  seekTo(next, `Frame step ${dir > 0 ? '+1' : '−1'} · ${fmtTime(next)}`);
}

/* Initialize real video source (responsive 720p vs 1080p + reduced motion) */
if (videoEl) {
  videoEl.muted = true;
  videoEl.volume = state.volume / 100;
  // Paint the poster before starting the MP4. A play gesture can start it sooner.
  let loaded = false;
  function loadTour() {
    if (loaded) return;
    loaded = true;
    videoEl.autoplay = !motionPreference.matches;
    videoEl.src = window.innerWidth < 900 ? 'media/tour-720.mp4' : 'media/tour-1080.mp4';
    if (videoEl.autoplay) videoEl.play().catch(renderPlayer);
  }
  requestAnimationFrame(() => requestAnimationFrame(loadTour));
  winEl.addEventListener('pointerdown', loadTour, { once: true });
  motionPreference.addEventListener('change', () => {
    if (motionPreference.matches) {
      videoEl.autoplay = false;
      videoEl.pause();
    }
  });

  const track = videoEl.textTracks && videoEl.textTracks[0];
  if (track) {
    track.mode = 'disabled';
    track.addEventListener('cuechange', updateSubtitleOverlay);
  }

  // Media events keep the slider and accessibility values current, even after tab changes.
  videoEl.addEventListener('play', renderPlayer);
  videoEl.addEventListener('pause', renderPlayer);
  videoEl.addEventListener('seeked', updateSubtitleOverlay);
  videoEl.addEventListener('error', () => showOSD('The tour could not load.'));
  videoEl.addEventListener('loadedmetadata', renderPlayer);
  videoEl.addEventListener('progress', renderPlayer);
  videoEl.addEventListener('timeupdate', () => {
    renderPlayer();
    if (state.subsOn) updateSubtitleOverlay();
  });
  videoEl.addEventListener('volumechange', () => {
    state.muted = videoEl.muted;
    if (!videoEl.muted) state.volume = Math.round(videoEl.volume * 100);
    renderPlayer();
  });
}

document.addEventListener('fullscreenchange', () => {
  renderPlayer();
  showOSD(isFullscreenActive() ? 'Fullscreen (F)' : 'Windowed');
});
document.addEventListener('webkitfullscreenchange', renderPlayer);

if (videoEl) {
  videoEl.addEventListener('click', () => togglePlay(true));
}
if (posterPlayBtn) {
  posterPlayBtn.addEventListener('click', () => togglePlay(true));
}
if (playBtn) playBtn.addEventListener('click', () => togglePlay(true));
if (prevBtn) prevBtn.addEventListener('click', () => jumpChapter(-1));
if (nextBtn) nextBtn.addEventListener('click', () => jumpChapter(1));
if (totalBtn) {
  totalBtn.addEventListener('click', () => {
    state.showRemaining = !state.showRemaining;
    renderPlayer();
  });
}
if (muteBtn) muteBtn.addEventListener('click', toggleMute);
if (subBtn) subBtn.addEventListener('click', toggleSubtitles);
if (fsBtn) fsBtn.addEventListener('click', toggleFullscreen);

/* Seek hover preview with REAL 160x90 thumbnail sprite (media/tour-thumbs.jpg, 7x6 grid) */
if (seekEl) {
  const ensureThumbs = () => {
    if (state.thumbsLoaded || !tipThumbEl) return;
    state.thumbsLoaded = true;
    tipThumbEl.style.backgroundImage = 'url("media/tour-thumbs.jpg")';
  };
  const updateFromClientX = (clientX, commit) => {
    ensureThumbs();
    const r = seekEl.getBoundingClientRect();
    const frac = Math.min(1, Math.max(0, (clientX - r.left) / Math.max(1, r.width)));
    const dur = getDuration();
    const sec = frac * dur;
    const ch = CHAPTERS[chapterIndexAt(sec)];
    const tileIdx = Math.min(THUMB_COUNT - 1, Math.max(0, Math.floor(sec)));
    const col = tileIdx % THUMB_COLS;
    const row = Math.floor(tileIdx / THUMB_COLS);

    if (tipEl) {
      const bounds = winEl.getBoundingClientRect();
      const edge = tipEl.offsetWidth / 2 + 8;
      tipEl.style.left = `${Math.min(bounds.right - edge, Math.max(bounds.left + edge, clientX)) - r.left}px`;
      if (tipThumbEl) tipThumbEl.style.backgroundPosition = `${-col * THUMB_W}px ${-row * THUMB_H}px`;
      if (tipChEl) tipChEl.textContent = ch.name;
      if (tipTimeEl) tipTimeEl.textContent = fmtTime(sec);
      tipEl.classList.add('is-show');
    }
    if (commit) {
      seekTo(sec, `Seek · ${fmtTime(sec)} (${ch.name})`);
    }
  };
  let dragging = false;
  seekEl.addEventListener('pointermove', e => updateFromClientX(e.clientX, dragging));
  seekEl.addEventListener('pointerdown', e => {
    dragging = true;
    seekEl.setPointerCapture(e.pointerId);
    updateFromClientX(e.clientX, true);
  });
  const endDrag = e => {
    dragging = false;
    if (e.pointerType !== 'mouse' || e.type === 'pointercancel') tipEl.classList.remove('is-show');
  };
  seekEl.addEventListener('pointerup', endDrag);
  seekEl.addEventListener('pointercancel', endDrag);
  seekEl.addEventListener('pointerleave', () => { if (!dragging && tipEl) tipEl.classList.remove('is-show'); });
  seekEl.addEventListener('keydown', e => {
    if (e.key === 'ArrowRight') { e.preventDefault(); seekBy(5); }
    else if (e.key === 'ArrowLeft') { e.preventDefault(); seekBy(-5); }
    else if (e.key === 'Home') { e.preventDefault(); seekTo(0, 'Start · 00:00'); }
    else if (e.key === 'End') { e.preventDefault(); seekTo(getDuration(), `End · ${fmtTime(getDuration())}`); }
  });
}

if (volEl) {
  const applyVolFromX = clientX => {
    const r = volEl.getBoundingClientRect();
    const pct = ((clientX - r.left) / Math.max(1, r.width)) * 100;
    setVolume(pct, true);
  };
  let volDragging = false;
  volEl.addEventListener('pointerdown', e => {
    volDragging = true;
    volEl.setPointerCapture(e.pointerId);
    applyVolFromX(e.clientX);
  });
  volEl.addEventListener('pointermove', e => { if (volDragging) applyVolFromX(e.clientX); });
  volEl.addEventListener('pointerup', () => { volDragging = false; });
  volEl.addEventListener('pointercancel', () => { volDragging = false; });
  volEl.addEventListener('keydown', e => {
    if (e.key === 'ArrowRight' || e.key === 'ArrowUp') { e.preventDefault(); setVolume((state.muted ? 0 : state.volume) + 5, true); }
    if (e.key === 'ArrowLeft' || e.key === 'ArrowDown') { e.preventDefault(); setVolume((state.muted ? 0 : state.volume) - 5, true); }
  });
}

renderPlayer();

/* ------------------------------------------------ 3. Keyboard deck & global page shortcuts (QA #2) */
const controlsSection = document.getElementById('controls');
const heroSection = document.getElementById('top');
const keyButtons = [...document.querySelectorAll('.kbd-key[data-key]')];

function isSectionVisibleOrFocused(el) {
  if (!el) return false;
  if (document.activeElement && el.contains(document.activeElement)) return true;
  const r = el.getBoundingClientRect();
  return r.bottom > 80 && r.top < window.innerHeight - 80;
}

function isPlayerContextActive() {
  return isFullscreenActive() || isSectionVisibleOrFocused(heroSection) || isSectionVisibleOrFocused(controlsSection);
}

function hitKeycap(code) {
  const btn = keyButtons.find(b => b.dataset.key === code);
  if (!btn) return;
  btn.classList.add('is-hit');
  setTimeout(() => btn.classList.remove('is-hit'), 260);
}

function triggerAction(code, detail) {
  hitKeycap(code);
  switch (code) {
    case 'Space': togglePlay(true); break;
    case 'ArrowLeft': seekBy(-5); break;
    case 'ArrowRight': hitKeycap('ArrowLeft'); seekBy(5); break;
    case 'VolumeUp': hitKeycap('KeyM'); setVolume((state.muted ? 0 : state.volume) + 5, true); break;
    case 'VolumeDown': hitKeycap('KeyM'); setVolume((state.muted ? 0 : state.volume) - 5, true); break;
    case 'KeyM': toggleMute(); break;
    case 'KeyF': toggleFullscreen(); break;
    case 'KeyI': togglePip(); break;
    case 'KeyN': jumpChapter(1); break;
    case 'KeyP': hitKeycap('KeyN'); jumpChapter(-1); break;
    case 'Frame': frameStep(detail === -1 ? -1 : 1); break;
    case 'CtrlO': showOSD('Open file preview (Ctrl+O)'); break;
    case 'CtrlS': showOSD(`Screenshot preview · ${fmtTime(getCurrentTime())}`); break;
    case 'CtrlComma': showOSD('Settings preview (Ctrl+,)'); break;
  }
}

keyButtons.forEach(btn => {
  btn.addEventListener('click', () => triggerAction(btn.dataset.key));
});

const speedBtns = [...document.querySelectorAll('.kbd-speed-btn[data-speed]')];
speedBtns.forEach(btn => {
  btn.addEventListener('click', () => {
    state.speed = parseFloat(btn.dataset.speed) || 1;
    if (videoEl) videoEl.playbackRate = state.speed;
    speedBtns.forEach(b => b.setAttribute('aria-pressed', String(b === btn)));
    showOSD(`Playback speed ${state.speed}x`);
  });
});

document.addEventListener('keydown', e => {
  if (e.defaultPrevented || e.metaKey || e.altKey || e.shiftKey || !isPlayerContextActive() || document.querySelector('.nav.is-open')) return;
  const tag = (e.target && e.target.tagName) || '';
  if (/INPUT|TEXTAREA|SELECT/.test(tag) || (e.target && e.target.isContentEditable)) return;

  if (e.ctrlKey) {
    const k = e.key.toLowerCase();
    if (k === ',') { e.preventDefault(); triggerAction('CtrlComma'); }
    else if (k === 'o') { e.preventDefault(); triggerAction('CtrlO'); }
    else if (k === 's') { e.preventDefault(); triggerAction('CtrlS'); }
    return;
  }

  const onInteractive = e.target && e.target.closest('a, button, [role="slider"], [role="switch"]');
  if (e.code === 'Space' && !onInteractive) { e.preventDefault(); triggerAction('Space'); }
  else if (e.code === 'KeyM') triggerAction('KeyM');
  else if (e.code === 'KeyF') triggerAction('KeyF');
  else if (e.code === 'KeyI') triggerAction('KeyI');
  else if (e.code === 'KeyN') triggerAction('KeyN');
  else if (e.code === 'KeyP') triggerAction('KeyP');
  else if (e.key === '.') { e.preventDefault(); triggerAction('Frame', 1); }
  else if (e.key === ',') { e.preventDefault(); triggerAction('Frame', -1); }
  else if (e.code === 'ArrowRight' && !e.target.closest('[role="slider"]')) { e.preventDefault(); triggerAction('ArrowRight'); }
  else if (e.code === 'ArrowLeft' && !e.target.closest('[role="slider"]')) { e.preventDefault(); triggerAction('ArrowLeft'); }
  else if (e.code === 'ArrowUp' && !e.target.closest('[role="slider"]')) { e.preventDefault(); triggerAction('VolumeUp'); }
  else if (e.code === 'ArrowDown' && !e.target.closest('[role="slider"]')) { e.preventDefault(); triggerAction('VolumeDown'); }
});

/* ------------------------------------------------ 4. App-frame playlist & settings switches */
const playlistRows = [...document.querySelectorAll('#playlist-rows .ui-win__row')];
playlistRows.forEach((row, idx) => {
  row.setAttribute('role', 'button');
  row.tabIndex = 0;
  row.setAttribute('aria-pressed', String(row.classList.contains('is-active')));
  row.addEventListener('keydown', e => {
    if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); row.click(); }
  });
  row.addEventListener('click', () => {
    playlistRows.forEach(r => {
      r.classList.remove('is-active');
      r.setAttribute('aria-pressed', 'false');
      r.querySelector('[data-st]').textContent = 'Queued';
    });
    row.setAttribute('aria-pressed', 'true');
    row.querySelector('[data-st]').textContent = 'Selected';
    row.classList.add('is-active');
    const ch = CHAPTERS[idx % CHAPTERS.length];
    if (ch) seekTo(ch.time, `${ch.code} · ${ch.name}`);
  });
});

document.querySelectorAll('.ui-switch').forEach(sw => {
  sw.addEventListener('click', () => {
    const checked = sw.classList.toggle('is-on');
    sw.setAttribute('aria-checked', String(checked));
    const list = sw.closest('.ui-toggles');
    const count = list.querySelector('[data-tg-count]');
    count.textContent = `${list.querySelectorAll('.ui-switch.is-on').length} of ${list.querySelectorAll('.ui-switch').length} on`;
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

/* ------------------------------------------------ 5. VLC percentage speed comparison replay */
const raceBtn = document.getElementById('race-btn');
const raceStatus = document.getElementById('race-status');
const bar1080Lt = document.getElementById('race-1080-lt');
const bar1080Vlc = document.getElementById('race-1080-vlc');
const bar4kLt = document.getElementById('race-4k-lt');
const bar4kVlc = document.getElementById('race-4k-vlc');

if (raceBtn && bar1080Lt && bar1080Vlc && bar4kLt && bar4kVlc) {
  /* Relative bar lengths from the measured medians in bench-results.md */
  const R_1080_LT = 0.544;
  const R_1080_VLC = 0.707;
  const R_4K_LT = 0.758;
  const R_4K_VLC = 1.0;
  let rafId = 0;

  raceBtn.addEventListener('click', () => {
    cancelAnimationFrame(rafId);
    if (motionPreference.matches) {
      if (raceStatus) raceStatus.textContent = '1080p: 30% faster · 4K HDR10: 32% faster';
      return;
    }
    const start = performance.now();
    const animDuration = 1350;
    const step = now => {
      const t = Math.min(1, (now - start) / animDuration);
      bar1080Lt.style.setProperty('--p', String(Math.min(1, t / R_1080_LT)));
      bar1080Vlc.style.setProperty('--p', String(Math.min(1, t / R_1080_VLC)));
      bar4kLt.style.setProperty('--p', String(Math.min(1, t / R_4K_LT)));
      bar4kVlc.style.setProperty('--p', String(Math.min(1, t / R_4K_VLC)));
      if (raceStatus) {
        if (t < R_1080_LT) raceStatus.textContent = 'Launching 1080p and 4K HDR10…';
        else if (t < R_4K_LT) raceStatus.textContent = 'Lanterna 1080p first frame up · 30% faster';
        else if (t < 1) raceStatus.textContent = 'Lanterna 4K HDR10 first frame up · 32% faster';
        else raceStatus.textContent = '1080p: 30% faster · 4K HDR10: 32% faster';
      }
      if (t < 1) rafId = requestAnimationFrame(step);
    };
    rafId = requestAnimationFrame(step);
  });
}

/* ------------------------------------------------ 6. Mobile nav sub-links & Escape focus + sticky actionbar hide on Download (QA #3, #6, #9) */
(function initMobileHelpers() {
  // The kit handles closing the menu and restoring focus on Escape.
  const nav = document.querySelector('.nav');
  nav?.querySelector('.nav__toggle')?.addEventListener('click', () => {
    requestAnimationFrame(() => {
      if (!nav.classList.contains('is-open')) return;
      nav.querySelectorAll('.nav__item:has(.nav__menu)').forEach(item => {
        item.classList.add('is-expanded');
        item.querySelector('.nav__expand')?.setAttribute('aria-expanded', 'true');
      });
    });
  });

  const bar = document.querySelector('body > nav.actionbar');
  const dlSection = document.getElementById('download');
  const footerSection = document.getElementById('contact');
  if (bar && 'IntersectionObserver' in window) {
    const visible = new Set();
    const syncBar = () => {
      const hide = visible.size > 0;
      bar.classList.toggle('is-dl-hidden', hide);
      if (hide) bar.inert = true;
      else if (bar.dataset.bar === 'shown') bar.inert = false;
    };
    const io = new IntersectionObserver(entries => {
      for (const entry of entries) {
        if (entry.isIntersecting) visible.add(entry.target);
        else visible.delete(entry.target);
      }
      syncBar();
    }, { threshold: 0 });
    if (dlSection) io.observe(dlSection);
    if (footerSection) io.observe(footerSection);
  }
})();
