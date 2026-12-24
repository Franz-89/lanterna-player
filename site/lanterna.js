/* Lanterna site interactions: real hero tour video player, chapters, seek thumbnail sprite, WebVTT subtitles, keyboard shortcuts, VLC percentage comparison race, and mobile nav/actionbar helpers (downloads: downloads.js) */
const motionPreference = window.matchMedia('(prefers-reduced-motion: reduce)');

/* ------------------------------------------------ 2. Hero real video player */
const DEFAULT_DUR = 42.0;
const THUMB_COLS = 7;
const THUMB_W = 160;
const THUMB_H = 90;
const THUMB_COUNT = 42;
const CHAPTERS = [
  { time: 0.0, code: 'CH 01', name: 'Intro' },
  { time: 3.5, code: 'CH 02', name: 'Fast Start' },
  { time: 8.8, code: 'CH 03', name: 'Audio & Subtitles' },
  { time: 12.4, code: 'CH 04', name: '360° Video' },
  { time: 19.0, code: 'CH 05', name: 'Series' },
  { time: 22.8, code: 'CH 06', name: 'Photos' },
  { time: 27.6, code: 'CH 07', name: '3D Models' },
  { time: 33.2, code: 'CH 08', name: 'TV & Phone' },
  { time: 37.0, code: 'CH 09', name: 'Download' },
];

function fmtTime(sec) {
  const s = Math.max(0, Math.floor(Number.isFinite(sec) ? sec : 0));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = s % 60;
  if (h > 0) return `${h}:${String(m).padStart(2, '0')}:${String(r).padStart(2, '0')}`;
  return `${m}:${String(r).padStart(2, '0')}`;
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
const gearBtn = document.getElementById('lp-gear');
const gearPanelEl = document.getElementById('lp-gear-panel');
const pipBtn = document.getElementById('lp-pip-btn');
const volGroupEl = document.getElementById('lp-vol-group');
const muteBtn = document.getElementById('lp-mute');
const volEl = document.getElementById('lp-vol');
const volFillEl = document.getElementById('lp-vol-fill');
const volBoostEl = document.getElementById('lp-vol-boost');
const volKnobEl = document.getElementById('lp-vol-knob');
const subBtn = document.getElementById('lp-sub');
const fsBtn = document.getElementById('lp-fs');
const deckOsdText = document.getElementById('deck-osd-text');

const ICON_PLAY = '<svg width="24" height="24" viewBox="0 -960 960 960" fill="currentColor" aria-hidden="true"><path d="M320-273v-414q0-17 12-28.5t28-11.5q5 0 10.5 1.5T381-721l326 207q9 6 13.5 15t4.5 19q0 10-4.5 19T707-446L381-239q-5 3-10.5 4.5T360-233q-16 0-28-11.5T320-273Z"/></svg>';
const ICON_PAUSE = '<svg width="24" height="24" viewBox="0 -960 960 960" fill="currentColor" aria-hidden="true"><path d="M640-200q-33 0-56.5-23.5T560-280v-400q0-33 23.5-56.5T640-760q33 0 56.5 23.5T720-680v400q0 33-23.5 56.5T640-200Zm-320 0q-33 0-56.5-23.5T240-280v-400q0-33 23.5-56.5T320-760q33 0 56.5 23.5T400-680v400q0 33-23.5 56.5T320-200Z"/></svg>';
const ICON_VOL_HIGH = '<svg width="20" height="20" viewBox="0 -960 960 960" fill="currentColor" aria-hidden="true"><path d="M760-481q0-83-44-151.5T598-735q-15-7-22-21.5t-2-29.5q6-16 21.5-23t31.5 0q97 43 155 131.5T840-481q0 108-58 196.5T627-153q-16 7-31.5 0T574-176q-5-15 2-29.5t22-21.5q74-34 118-102.5T760-481ZM280-360H160q-17 0-28.5-11.5T120-400v-160q0-17 11.5-28.5T160-600h120l132-132q19-19 43.5-8.5T480-703v446q0 27-24.5 37.5T412-228L280-360Zm380-120q0 42-19 79.5T591-339q-10 6-20.5.5T560-356v-250q0-12 10.5-17.5t20.5.5q31 25 50 63t19 80Z"/></svg>';
const ICON_VOL_LOW = '<svg width="20" height="20" viewBox="0 -960 960 960" fill="currentColor" aria-hidden="true"><path d="M360-360H240q-17 0-28.5-11.5T200-400v-160q0-17 11.5-28.5T240-600h120l132-132q19-19 43.5-8.5T560-703v446q0 27-24.5 37.5T492-228L360-360Zm380-120q0 42-19 79.5T671-339q-10 6-20.5.5T640-356v-250q0-12 10.5-17.5t20.5.5q31 25 50 63t19 80Z"/></svg>';
const ICON_VOL_MUTE = '<svg width="20" height="20" viewBox="0 -960 960 960" fill="currentColor" aria-hidden="true"><path d="M671-177q-11 7-22 13t-23 11q-15 7-30.5 0T574-176q-6-15 1.5-29.5T598-227q7-3 13-6.5t12-7.5L480-368v111q0 27-24.5 37.5T412-228L280-360H160q-17 0-28.5-11.5T120-400v-160q0-17 11.5-28.5T160-600h88L84-764q-11-11-11-28t11-28q11-11 28-11t28 11l680 680q11 11 11 28t-11 28q-11 11-28 11t-28-11l-93-93Zm89-304q0-83-44-151.5T598-735q-15-7-22-21.5t-2-29.5q6-16 21.5-23t31.5 0q97 43 155 131t58 197q0 33-6 65.5T817-353q-8 22-24.5 27.5t-30.5.5q-14-5-22.5-18t-.5-30q11-26 16-52.5t5-55.5ZM591-623q33 21 51 63t18 80v10q0 5-1 10-2 13-14 17t-22-6l-51-51q-6-6-9-13.5t-3-15.5v-77q0-12 10.5-17.5t20.5.5Zm-201-59q-6-6-6-14t6-14l22-22q19-19 43.5-8.5T480-703v63q0 14-12 19t-22-5l-56-56Z"/></svg>';
const ICON_FS_ENTER = '<svg width="20" height="20" viewBox="0 -960 960 960" fill="currentColor" aria-hidden="true"><path d="M200-200h80q17 0 28.5 11.5T320-160q0 17-11.5 28.5T280-120H160q-17 0-28.5-11.5T120-160v-120q0-17 11.5-28.5T160-320q17 0 28.5 11.5T200-280v80Zm560 0v-80q0-17 11.5-28.5T800-320q17 0 28.5 11.5T840-280v120q0 17-11.5 28.5T800-120H680q-17 0-28.5-11.5T640-160q0-17 11.5-28.5T680-200h80ZM200-760v80q0 17-11.5 28.5T160-640q-17 0-28.5-11.5T120-680v-120q0-17 11.5-28.5T160-840h120q17 0 28.5 11.5T320-800q0 17-11.5 28.5T280-760h-80Zm560 0h-80q-17 0-28.5-11.5T640-800q0-17 11.5-28.5T680-840h120q17 0 28.5 11.5T840-800v120q0 17-11.5 28.5T800-640q-17 0-28.5-11.5T760-680v-80Z"/></svg>';
const ICON_FS_EXIT = '<svg width="20" height="20" viewBox="0 -960 960 960" fill="currentColor" aria-hidden="true"><path d="M240-240h-80q-17 0-28.5-11.5T120-280q0-17 11.5-28.5T160-320h120q17 0 28.5 11.5T320-280v120q0 17-11.5 28.5T280-120q-17 0-28.5-11.5T240-160v-80Zm480 0v80q0 17-11.5 28.5T680-120q-17 0-28.5-11.5T640-160v-120q0-17 11.5-28.5T680-320h120q17 0 28.5 11.5T840-280q0 17-11.5 28.5T800-240h-80ZM240-720v-80q0-17 11.5-28.5T280-840q17 0 28.5 11.5T320-800v120q0 17-11.5 28.5T280-640H160q-17 0-28.5-11.5T120-680q0-17 11.5-28.5T160-720h80Zm480 0h80q17 0 28.5 11.5T840-680q0 17-11.5 28.5T800-640H680q-17 0-28.5-11.5T640-680v-120q0-17 11.5-28.5T680-840q17 0 28.5 11.5T720-800v80Z"/></svg>';
const ICON_CHEVRON_LEFT = '<svg width="18" height="18" viewBox="0 -960 960 960" fill="currentColor" aria-hidden="true"><path d="m432-480 156 156q11 11 11 28t-11 28q-11 11-28 11t-28-11L348-452q-6-6-8.5-13t-2.5-15q0-8 2.5-15t8.5-13l184-184q11-11 28-11t28 11q11 11 11 28t-11 28L432-480Z"/></svg>';
const ICON_CHEVRON_RIGHT = '<svg width="18" height="18" viewBox="0 -960 960 960" fill="currentColor" aria-hidden="true"><path d="M504-480 348-636q-11-11-11-28t11-28q11-11 28-11t28 11l184 184q6 6 8.5 13t2.5 15q0 8-2.5 15t-8.5 13L404-268q-11 11-28 11t-28-11q-11-11-11-28t11-28l156-156Z"/></svg>';
const ICON_CHECK = '<svg width="18" height="18" viewBox="0 -960 960 960" fill="currentColor" aria-hidden="true"><path d="m382-354 339-339q12-12 28-12t28 12q12 12 12 28.5T777-636L410-268q-12 12-28 12t-28-12L182-440q-12-12-11.5-28.5T183-497q12-12 28.5-12t28.5 12l142 143Z"/></svg>';
const ICON_SPEED = '<svg width="18" height="18" viewBox="0 -960 960 960" fill="currentColor" aria-hidden="true"><path d="M418-340q24 24 62 23.5t56-27.5l169-253q9-14-2.5-25.5T677-625L424-456q-27 18-28.5 55t22.5 61Zm62-460q36 0 71 6t68 19q16 6 34 22.5t10 31.5q-8 15-36 20t-45-1q-25-9-50.5-13.5T480-720q-133 0-226.5 93.5T160-400q0 42 11.5 83t32.5 77h552q23-38 33.5-79t10.5-85q0-26-4.5-51T782-504q-6-17-2-33t18-27q13-10 28.5-6t21.5 18q15 35 23 71.5t9 74.5q1 57-13 109t-41 99q-11 18-30 28t-40 10H204q-21 0-40-10t-30-28q-26-45-40-95.5T80-400q0-83 31.5-155.5t86-127Q252-737 325-768.5T480-800Zm7 313Z"/></svg>';
const ICON_SUBS = '<svg width="18" height="18" viewBox="0 -960 960 960" fill="currentColor" aria-hidden="true"><path d="M200-160q-33 0-56.5-23.5T120-240v-480q0-33 23.5-56.5T200-800h560q33 0 56.5 23.5T840-720v480q0 33-23.5 56.5T760-160H200Zm80-200h120q17 0 28.5-11.5T440-400v-20q0-9-6-15t-15-6h-18q-9 0-15 6t-6 15h-80v-120h80q0 9 6 15t15 6h18q9 0 15-6t6-15v-20q0-17-11.5-28.5T400-600H280q-17 0-28.5 11.5T240-560v160q0 17 11.5 28.5T280-360Zm400-240H560q-17 0-28.5 11.5T520-560v160q0 17 11.5 28.5T560-360h120q17 0 28.5-11.5T720-400v-20q0-9-6-15t-15-6h-18q-9 0-15 6t-6 15h-80v-120h80q0 9 6 15t15 6h18q9 0 15-6t6-15v-20q0-17-11.5-28.5T680-600Z"/></svg>';
const ICON_LIST = '<svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M10 19q-.425 0-.712-.288T9 18t.288-.712T10 17h10q.425 0 .713.288T21 18t-.288.713T20 19zm0-6q-.425 0-.712-.288T9 12t.288-.712T10 11h10q.425 0 .713.288T21 12t-.288.713T20 13zm0-6q-.425 0-.712-.288T9 6t.288-.712T10 5h10q.425 0 .713.288T21 6t-.288.713T20 7zM5 20q-.825 0-1.412-.587T3 18t.588-1.412T5 16t1.413.588T7 18t-.587 1.413T5 20zm0-6q-.825 0-1.412-.587T3 12t.588-1.412T5 10t1.413.588T7 12t-.587 1.413T5 14zM3.588 7.413Q3 6.825 3 6t.588-1.412T5 4t1.413.588T7 6t-.587 1.413T5 8t-1.412-.587z"/></svg>';

const GEAR_SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 2];

const state = {
  showRemaining: true,
  volume: 76,
  muted: true,
  subsOn: false,
  speed: 1,
  pip: false,
  gearOpen: false,
  gearPage: 'root',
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
  if (elapsedEl) {
    elapsedEl.textContent = fmtTime(cur);
    elapsedEl.title = state.showRemaining ? 'Show total time' : 'Show remaining time';
  }
  if (totalBtn) {
    totalBtn.textContent = state.showRemaining
      ? `−${fmtTime(Math.max(0, dur - cur))}`
      : fmtTime(dur);
    totalBtn.title = state.showRemaining ? 'Show total time' : 'Show remaining time';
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
    playBtn.title = isPlaying ? 'Pause (Space)' : 'Play (Space)';
  }
  if (posterPlayBtn) {
    posterPlayBtn.hidden = isPlaying || cur > 0;
    if (deckOsdText && !deckOsdText.dataset.action) deckOsdText.textContent = isPlaying ? 'Playing · 1.0× · Space to pause' : 'Paused · Space to play';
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
    muteBtn.title = isSilent ? 'Unmute (M)' : 'Mute (M)';
  }
  const shownVol = state.muted ? 0 : state.volume;
  if (volFillEl) volFillEl.style.width = `${Math.min(100, shownVol)}%`;
  if (volBoostEl) volBoostEl.style.width = `${Math.max(0, ((shownVol - 100) / 30) * 100)}%`;
  if (volKnobEl) volKnobEl.style.left = `${(shownVol / 130) * 100}%`;
  if (volEl) {
    volEl.setAttribute('aria-valuenow', String(shownVol));
    volEl.setAttribute('aria-valuetext', `${shownVol} %`);
    volEl.title = `Volume ${shownVol} %`;
  }
  if (subBtn) subBtn.setAttribute('aria-pressed', String(state.subsOn));
  if (gearBtn) gearBtn.setAttribute('aria-expanded', String(state.gearOpen));
  if (pipBtn) pipBtn.setAttribute('aria-pressed', String(state.pip));
  const fs = isFullscreenActive();
  if (fsBtn) {
    if (fsBtn.getAttribute('aria-pressed') !== String(fs)) fsBtn.innerHTML = fs ? ICON_FS_EXIT : ICON_FS_ENTER;
    fsBtn.setAttribute('aria-label', fs ? 'Exit fullscreen' : 'Enter fullscreen');
    fsBtn.setAttribute('aria-pressed', String(fs));
    fsBtn.title = fs ? 'Exit full screen (F)' : 'Full screen (F)';
  }
  if (pipEl) pipEl.hidden = !state.pip;
  if (state.gearOpen) renderGearPanel();
}

// The tour MP4 is attached once: when the player is first on screen, or at once when any input
// asks to play it (Save-Data connections wait for that).
let tourLoaded = false;
function loadTour() {
  if (tourLoaded || !videoEl) return;
  tourLoaded = true;
  videoEl.src = window.innerWidth < 900 ? 'media/tour-720.mp4' : 'media/tour-1080.mp4';
}

function togglePlay(fromUser = true) {
  if (!videoEl) return;
  if (videoEl.paused || videoEl.ended) {
    loadTour();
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
  state.volume = Math.round(Math.min(130, Math.max(0, vol)));
  state.muted = state.volume === 0;
  if (videoEl) {
    videoEl.volume = Math.min(1, state.volume / 100);
    videoEl.muted = state.muted;
  }
  renderPlayer();
  if (announce) showOSD(state.muted ? 'Muted' : `Volume ${state.volume} %`);
}

function toggleMute() {
  if (state.muted || state.volume === 0) {
    if (state.volume === 0) state.volume = 76;
    state.muted = false;
  } else {
    state.muted = true;
  }
  if (videoEl) {
    videoEl.volume = Math.min(1, state.volume / 100);
    videoEl.muted = state.muted;
  }
  renderPlayer();
  showOSD(state.muted ? 'Muted' : `Volume ${state.volume} %`);
}

function setSpeed(next) {
  state.speed = next;
  if (videoEl) videoEl.playbackRate = state.speed;
  document.querySelectorAll('.kbd-speed-btn[data-speed]').forEach(b => {
    b.setAttribute('aria-pressed', String(parseFloat(b.dataset.speed) === state.speed));
  });
  renderPlayer();
  showOSD(`Speed ${state.speed}×`);
}

function stepSpeed(dir) {
  const idx = GEAR_SPEEDS.indexOf(state.speed);
  const curIdx = idx >= 0 ? idx : GEAR_SPEEDS.indexOf(1);
  const nextIdx = Math.min(GEAR_SPEEDS.length - 1, Math.max(0, curIdx + dir));
  setSpeed(GEAR_SPEEDS[nextIdx]);
}

function toggleGear(force) {
  state.gearOpen = typeof force === 'boolean' ? force : !state.gearOpen;
  if (state.gearOpen) state.gearPage = 'root';
  const hadFocus = gearPanelEl?.contains(document.activeElement);
  if (gearPanelEl) gearPanelEl.hidden = !state.gearOpen;
  if (state.gearOpen) { gearHtml = ''; renderGearPanel(); }
  else if (hadFocus) gearBtn?.focus();
  renderPlayer();
}

let gearHtml = '';

// Rebuilds the panel only when its content changed, so a focused row keeps focus while the video plays.
function renderGearPanel(focusFirst = false) {
  if (!gearPanelEl || !state.gearOpen) return;
  let html = '';
  const curChIdx = chapterIndexAt(getCurrentTime());
  const curCh = CHAPTERS[curChIdx];
  if (state.gearPage === 'root') {
    html =
      `<button class="lp-gear__row" type="button" data-gear-nav="speed">${ICON_SPEED}<span class="lp-gear__label">Speed</span><span class="lp-gear__val">${state.speed}×</span>${ICON_CHEVRON_RIGHT}</button>` +
      `<button class="lp-gear__row" type="button" data-gear-nav="subtitles">${ICON_SUBS}<span class="lp-gear__label">Subtitles</span><span class="lp-gear__val">${state.subsOn ? 'English' : 'Off'}</span>${ICON_CHEVRON_RIGHT}</button>` +
      `<button class="lp-gear__row" type="button" data-gear-nav="chapters">${ICON_LIST}<span class="lp-gear__label">Chapters</span><span class="lp-gear__val">${curCh.name}</span>${ICON_CHEVRON_RIGHT}</button>`;
  } else if (state.gearPage === 'speed') {
    html =
      `<div class="lp-gear__head"><button class="lp-gear__back" type="button" data-gear-nav="root">${ICON_CHEVRON_LEFT}<span>Speed</span></button></div>` +
      GEAR_SPEEDS.map(v => `<button class="lp-gear__row${v === state.speed ? ' is-checked' : ''}" type="button" data-gear-speed="${v}">${v === state.speed ? ICON_CHECK : '<span style="width:18px;flex:none"></span>'}<span class="lp-gear__label">${v === 1 ? 'Normal' : `${v}×`}</span></button>`).join('');
  } else if (state.gearPage === 'subtitles') {
    html =
      `<div class="lp-gear__head"><button class="lp-gear__back" type="button" data-gear-nav="root">${ICON_CHEVRON_LEFT}<span>Subtitles</span></button></div>` +
      `<button class="lp-gear__row${!state.subsOn ? ' is-checked' : ''}" type="button" data-gear-sub="off">${!state.subsOn ? ICON_CHECK : '<span style="width:18px;flex:none"></span>'}<span class="lp-gear__label">Off</span></button>` +
      `<button class="lp-gear__row${state.subsOn ? ' is-checked' : ''}" type="button" data-gear-sub="en">${state.subsOn ? ICON_CHECK : '<span style="width:18px;flex:none"></span>'}<span class="lp-gear__label">English</span></button>`;
  } else if (state.gearPage === 'chapters') {
    html =
      `<div class="lp-gear__head"><button class="lp-gear__back" type="button" data-gear-nav="root">${ICON_CHEVRON_LEFT}<span>Chapters</span></button></div>` +
      CHAPTERS.map((ch, idx) => `<button class="lp-gear__row${idx === curChIdx ? ' is-checked' : ''}" type="button" data-gear-ch="${idx}">${idx === curChIdx ? ICON_CHECK : '<span style="width:18px;flex:none"></span>'}<span class="lp-gear__label">${ch.name}</span><span class="lp-gear__val">${fmtTime(ch.time)}</span></button>`).join('');
  }
  const rows = () => [...gearPanelEl.querySelectorAll('button')];
  const focused = rows().indexOf(document.activeElement);
  if (html !== gearHtml) { gearHtml = html; gearPanelEl.innerHTML = html; if (focused >= 0) rows()[focused]?.focus(); }
  if (focusFirst) rows()[0]?.focus();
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
  videoEl.volume = Math.min(1, state.volume / 100);
  // Paint the poster first. The MP4 is fetched only once the player is on screen, never on
  // Save-Data connections until something asks to play it, and it pauses while off screen.
  const saveData = Boolean(navigator.connection && navigator.connection.saveData);
  let autoPaused = false;
  function autoplayTour() {
    loadTour();
    if (!motionPreference.matches) videoEl.play().catch(renderPlayer);
  }
  if ('IntersectionObserver' in window) {
    new IntersectionObserver(entries => {
      const visible = entries[entries.length - 1].isIntersecting;
      if (visible && !tourLoaded) { if (!saveData) autoplayTour(); }
      else if (visible && autoPaused && !motionPreference.matches) videoEl.play().catch(renderPlayer);
      else if (!visible && tourLoaded && !videoEl.paused) { autoPaused = true; videoEl.pause(); }
    }).observe(winEl);
  } else if (!saveData) {
    requestAnimationFrame(() => requestAnimationFrame(autoplayTour));
  }
  videoEl.addEventListener('play', () => { autoPaused = false; });
  motionPreference.addEventListener('change', () => {
    if (motionPreference.matches) {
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
if (elapsedEl) {
  elapsedEl.addEventListener('click', () => {
    state.showRemaining = !state.showRemaining;
    renderPlayer();
  });
}
if (totalBtn) {
  totalBtn.addEventListener('click', () => {
    state.showRemaining = !state.showRemaining;
    renderPlayer();
  });
}
if (muteBtn) muteBtn.addEventListener('click', toggleMute);
if (subBtn) subBtn.addEventListener('click', toggleSubtitles);
if (gearBtn) gearBtn.addEventListener('click', e => { e.stopPropagation(); toggleGear(); if (state.gearOpen && e.detail === 0) gearPanelEl?.querySelector('button')?.focus(); });
if (pipBtn) pipBtn.addEventListener('click', togglePip);
if (fsBtn) fsBtn.addEventListener('click', toggleFullscreen);

if (gearPanelEl) {
  gearPanelEl.addEventListener('click', e => {
    e.stopPropagation();
    const navBtn = e.target.closest('[data-gear-nav]');
    if (navBtn) { state.gearPage = navBtn.dataset.gearNav; renderGearPanel(true); return; }
    const spBtn = e.target.closest('[data-gear-speed]');
    if (spBtn) { setSpeed(parseFloat(spBtn.dataset.gearSpeed) || 1); toggleGear(false); return; }
    const sbBtn = e.target.closest('[data-gear-sub]');
    if (sbBtn) {
      const wantOn = sbBtn.dataset.gearSub === 'en';
      if (wantOn !== state.subsOn) toggleSubtitles();
      toggleGear(false);
      return;
    }
    const chBtn = e.target.closest('[data-gear-ch]');
    if (chBtn) {
      const ch = CHAPTERS[Number(chBtn.dataset.gearCh)];
      if (ch) seekTo(ch.time, `${ch.code} · ${ch.name}`);
      toggleGear(false);
    }
  });
}

document.addEventListener('focusin', e => {
  if (state.gearOpen && !e.target.closest('#lp-gear-panel, #lp-gear')) toggleGear(false);
});

document.addEventListener('click', e => {
  if (state.gearOpen && !e.target.closest('#lp-gear-panel, #lp-gear')) toggleGear(false);
});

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
  let volCloseTimer = 0;
  let volDragging = false;
  const openVol = () => {
    clearTimeout(volCloseTimer);
    volGroupEl?.classList.add('is-open');
  };
  const scheduleCloseVol = () => {
    if (volDragging) return;
    clearTimeout(volCloseTimer);
    volCloseTimer = setTimeout(() => {
      if (!volDragging && !volGroupEl?.matches(':hover') && !volGroupEl?.contains(document.activeElement)) {
        volGroupEl?.classList.remove('is-open');
      }
    }, 400);
  };
  volGroupEl?.addEventListener('pointerenter', openVol);
  volGroupEl?.addEventListener('pointerleave', scheduleCloseVol);
  volGroupEl?.addEventListener('focusin', openVol);
  volGroupEl?.addEventListener('focusout', scheduleCloseVol);

  const applyVolFromX = clientX => {
    const r = volEl.getBoundingClientRect();
    let pct = ((clientX - r.left) / Math.max(1, r.width)) * 130;
    if (Math.abs(pct - 100) <= 3) pct = 100;
    setVolume(pct, true);
  };
  volEl.addEventListener('pointerdown', e => {
    volDragging = true;
    openVol();
    volEl.setPointerCapture(e.pointerId);
    applyVolFromX(e.clientX);
  });
  volEl.addEventListener('pointermove', e => { if (volDragging) applyVolFromX(e.clientX); });
  const endVolDrag = () => { volDragging = false; scheduleCloseVol(); };
  volEl.addEventListener('pointerup', endVolDrag);
  volEl.addEventListener('pointercancel', endVolDrag);
  volEl.addEventListener('keydown', e => {
    if (e.key === 'ArrowRight' || e.key === 'ArrowUp') { e.preventDefault(); setVolume((state.muted ? 0 : state.volume) + 5, true); }
    else if (e.key === 'ArrowLeft' || e.key === 'ArrowDown') { e.preventDefault(); setVolume((state.muted ? 0 : state.volume) - 5, true); }
    else if (e.key === 'Home') { e.preventDefault(); setVolume(0, true); }
    else if (e.key === 'End') { e.preventDefault(); setVolume(state.volume === 100 ? 130 : 100, true); }
    else if (e.key === 'PageUp') { e.preventDefault(); setVolume((state.muted ? 0 : state.volume) + 10, true); }
    else if (e.key === 'PageDown') { e.preventDefault(); setVolume((state.muted ? 0 : state.volume) - 10, true); }
  });
}

renderPlayer();

/* ------------------------------------------------ 3. Keyboard deck & global page shortcuts (QA #2) */
const controlsSection = document.getElementById('controls');
const keyButtons = [...document.querySelectorAll('.kbd-key[data-key]')];

// The shortcuts belong to the player window and the keyboard section. They act while focus is
// inside one of them, after a pointer press inside one of them, or in fullscreen; anywhere else
// the page scrolls and the browser keeps its own shortcuts.
let pointerInPlayer = false;
function inPlayerArea(node) {
  return Boolean(node && node.nodeType === 1 && ((winEl && winEl.contains(node)) || (controlsSection && controlsSection.contains(node))));
}
// A press inside the player arms the shortcuts; moving focus out, scrolling the page with the
// wheel or touch, or the player leaving the screen disarms them, so PageDown and the arrows
// scroll again.
document.addEventListener('pointerdown', e => { pointerInPlayer = inPlayerArea(e.target); }, true);
document.addEventListener('focusin', e => { if (!inPlayerArea(e.target)) pointerInPlayer = false; });
document.addEventListener('wheel', () => { pointerInPlayer = false; }, { passive: true });
document.addEventListener('touchmove', () => { pointerInPlayer = false; }, { passive: true });
if ('IntersectionObserver' in window) {
  const onScreen = new Set();
  const areaObserver = new IntersectionObserver(entries => {
    entries.forEach(en => (en.isIntersecting ? onScreen.add(en.target) : onScreen.delete(en.target)));
    if (!onScreen.size) pointerInPlayer = false;
  });
  [winEl, controlsSection].forEach(el => el && areaObserver.observe(el));
}

function isPlayerContextActive() {
  return isFullscreenActive() || inPlayerArea(document.activeElement) || pointerInPlayer;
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
    setSpeed(parseFloat(btn.dataset.speed) || 1);
  });
});

document.addEventListener('keydown', e => {
  if (e.key === 'Escape' && state.gearOpen) { e.preventDefault(); toggleGear(false); gearBtn?.focus(); return; }
  if (e.defaultPrevented || e.metaKey || e.altKey || !isPlayerContextActive() || document.querySelector('.nav.is-open')) return;
  // Shift+Left/Right steps one frame, as in the app; every other Shift combination is left to the browser
  if (e.shiftKey) {
    if (e.ctrlKey || e.target.closest('[role="slider"]')) return;
    if (e.code === 'ArrowRight') { e.preventDefault(); triggerAction('Frame', 1); }
    else if (e.code === 'ArrowLeft') { e.preventDefault(); triggerAction('Frame', -1); }
    else if (e.key === '>') { e.preventDefault(); stepSpeed(1); }
    else if (e.key === '<') { e.preventDefault(); stepSpeed(-1); }
    return;
  }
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
  else if (e.code === 'KeyC') toggleSubtitles();
  else if (e.code === 'KeyF') triggerAction('KeyF');
  else if (e.code === 'KeyI') triggerAction('KeyI');
  else if (e.key === '<') stepSpeed(-1);
  else if (e.key === '>') stepSpeed(1);
  else if (e.key === ',' && !onInteractive) triggerAction('Frame', -1);
  else if (e.key === '.' && !onInteractive) triggerAction('Frame', 1);
  else if (/^[0-9]$/.test(e.key) && !onInteractive) {
    const pct = Number(e.key) * 10;
    const target = (pct / 100) * getDuration();
    seekTo(target, `${pct}% · ${fmtTime(target)}`);
  }
  else if (e.code === 'PageDown') { e.preventDefault(); triggerAction('KeyN'); }
  else if (e.code === 'PageUp') { e.preventDefault(); triggerAction('KeyP'); }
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
      r.querySelector('[data-st]').textContent = '';
      r.querySelector('[data-st]').classList.remove('is-you');
    });
    row.setAttribute('aria-pressed', 'true');
    row.querySelector('[data-st]').textContent = 'Playing';
    row.querySelector('[data-st]').classList.add('is-you');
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
    if (count) count.textContent = `${list.querySelectorAll('.ui-switch.is-on').length} of ${list.querySelectorAll('.ui-switch').length} on`;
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
  /* When each first frame comes, as a share of the slowest one (measured medians in bench-results.md).
     The bar widths in index.html are per row: VLC fills its bar, Lanterna's is its share of VLC's time. */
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
