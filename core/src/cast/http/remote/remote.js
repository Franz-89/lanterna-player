"use strict";

const byId = id => document.getElementById(id);
let words, online = false, state, source, errorTimer;
const editing = new Set();
const connection = byId("connection");

function connected(value) {
  online = value;
  clearTimeout(errorTimer);
  connection.textContent = words[value ? "connected" : "disconnected"];
  byId("transport").disabled = byId("options").disabled = !value || !state?.media;
  if (!value) {
    editing.clear();
    state = null;
  }
}

async function send(command, value) {
  if (!online) return;
  try {
    const response = await fetch("command", {
      method: "POST",
      headers: {"Content-Type": "application/json"},
      body: JSON.stringify({command, value, file: state?.file})
    });
    if (!response.ok) throw new Error();
  } catch {
    if (online) {
      connection.textContent = words.failed;
      clearTimeout(errorTimer);
      errorTimer = setTimeout(() => { connection.textContent = words.connected; }, 2500);
    }
  }
}

function time(seconds) {
  const total = Math.max(0, Math.floor(seconds || 0));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor(total / 60) % 60;
  const remainder = String(total % 60).padStart(2, "0");
  return hours ? `${hours}:${String(minutes).padStart(2, "0")}:${remainder}` : `${minutes}:${remainder}`;
}

function name(id, text) {
  byId(id).setAttribute("aria-label", text);
  byId(id).title = text;
}

function tracks(id, list, selected, off) {
  const select = byId(id);
  const key = JSON.stringify(list);
  if (select.dataset.tracks !== key) {
    select.dataset.tracks = key;
    select.replaceChildren();
    if (off !== undefined) select.add(new Option(off, ""));
    for (const track of list) select.add(new Option(track.label, track.id));
  }
  select.value = selected ?? "";
  select.disabled = list.length === 0;
}

function render(next) {
  state = next;
  byId("transport").disabled = byId("options").disabled = !online || !state.media;
  byId("title").textContent = state.title || words.idle;
  const thumbnail = byId("thumbnail");
  const image = state.thumbnail == null ? "" : `thumbnail/${state.thumbnail}`;
  if (thumbnail.dataset.image !== image) {
    thumbnail.dataset.image = image;
    thumbnail.hidden = true;
    if (image) thumbnail.src = image;
    else thumbnail.removeAttribute("src");
  }
  const seek = byId("position");
  seek.max = state.duration || 0;
  seek.disabled = byId("back").disabled = byId("forward").disabled = !state.can_seek;
  if (!editing.has("position")) {
    seek.value = state.position || 0;
    byId("elapsed").textContent = time(state.position);
  }
  byId("duration").textContent = time(state.duration);
  byId("previous").disabled = !state.previous;
  byId("next").disabled = !state.next;
  byId("play").textContent = state.paused ? "▶" : "⏸";
  name("play", state.paused ? words.play : words.pause);
  const volume = byId("volume");
  if (state.volume_max > 0) volume.max = state.volume_max;
  volume.disabled = byId("mute").disabled = !state.volume_enabled;
  if (!editing.has("volume")) volume.value = state.volume;
  byId("mute").textContent = state.muted ? "♪̸" : "♪";
  name("mute", state.muted ? words.unmute : words.mute);
  byId("mute").setAttribute("aria-pressed", String(state.muted));
  tracks("audio", state.audio, state.audio_id);
  tracks("subtitles", state.subtitles, state.subtitle_id, words.off);
  byId("speed").value = state.speed;
  byId("speed").disabled = !state.speed_enabled;
  byId("fullscreen").textContent = state.fullscreen ? words.windowed : words.fullscreen;
  byId("fullscreen").disabled = !state.can_fullscreen;
  byId("skip").hidden = !state.skip;
  byId("skip").textContent = state.skip ? words[state.skip] : "";
}

function slider(id, command) {
  const input = byId(id);
  input.addEventListener("input", () => {
    editing.add(id);
    if (id === "position") byId("elapsed").textContent = time(input.valueAsNumber);
  });
  input.addEventListener("change", () => {
    editing.delete(id);
    send(command, input.valueAsNumber);
  });
  for (const event of ["pointercancel", "blur"]) {
    input.addEventListener(event, () => editing.delete(id));
  }
}

async function setup() {
  const response = await fetch("config");
  if (!response.ok) return;
  const config = await response.json();
  words = config.strings;
  document.documentElement.lang = config.language;
  document.title = words.title;
  byId("title").textContent = words.idle;
  for (const id of ["volume", "audio", "subtitles", "speed"]) byId(`${id}-label`).textContent = words[id];
  for (const id of ["previous", "next", "back", "forward", "position", "play", "mute"]) {
    name(id, words[id]);
  }
  const image = byId("thumbnail");
  image.addEventListener("load", () => { image.hidden = !image.dataset.image; });
  image.addEventListener("error", () => { image.hidden = true; });
  for (const button of document.querySelectorAll("[data-command]")) {
    button.addEventListener("click", () => {
      const {command, value} = button.dataset;
      send(command, value === undefined ? undefined : Number(value));
    });
  }
  slider("position", "seek_to");
  slider("volume", "volume");
  for (const id of ["audio", "subtitles", "speed"]) {
    byId(id).addEventListener("change", event => {
      const value = event.target.value;
      send(id === "subtitles" ? "subtitle" : id, value === "" ? null : Number(value));
    });
  }
  const number = new Intl.NumberFormat(config.language);
  for (const rate of config.speeds) byId("speed").add(new Option(`${number.format(rate)}×`, rate));
  function subscribe() {
    source = new EventSource("events");
    source.onopen = () => connected(true);
    source.onerror = () => connected(false);
    source.onmessage = event => render(JSON.parse(event.data));
  }
  connected(false);
  subscribe();
  window.addEventListener("pagehide", () => source.close());
  window.addEventListener("pageshow", event => { if (event.persisted) subscribe(); });
}

setup().catch(() => {});
