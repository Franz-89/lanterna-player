---
type: Agent Card
title: Lifecycles and state machines
description: How a file moves through the player, how the cast mode state machine reacts to the TV, and how a subtitle generation run starts, waits and ends.
tags: [lifecycle, state-machine, player, cast, speech]
status: active
source_kind: agent-written
timestamp: 2026-12-23T10:08:48+01:00
covers: []
src_hash: e3b0c44298fc
---
PURPOSE: the three flows whose order and states every app depends on. The code lives in core and is shared; the apps only map events to their own UI.
ENTRY:
- player: core/src/engine/player.rs (`Player`) with load.rs, events.rs, state.rs, types.rs in core/src/engine/player/.
- cast: core/src/cast/machine.rs (`Machine`), driven by core/src/cast/session.rs (`Cast`, `State`), which each app feeds and whose `Here` actions it carries out.
- speech: core/src/speech/runner.rs (start and stop), core/src/speech/worker.rs (the whole run), generation.rs (`run_generation`), helpers coord.rs (`Claim`, `Feed`), planner.rs, process.rs.
FLOW:
- Player (one file at a time, two threads: API caller and the event thread):
1. `Player::load` → `Shared::load_file`: Insta360 plan if any, mpv `loadfile … replace`, `FileCtx.generation += 1` (work of a superseded load is discarded), projection detection thread started.
2. mpv `StartFile` → `eof_reached = false`. Hook `on_preloaded` (blocks mpv ≤ 3 s for detection): reads media info, chooses audio/subtitle tracks (`choose_tracks_with_file_prefs`), applies the resume position, stores `pending` MediaInfo; dropped if the generation changed.
3. mpv `FileLoaded` → `on_file_loaded` publishes `pending`: `FileCtx.loaded = true`, listener `on_file_loaded(info)`; `PlaybackRestart` → `on_playback_restarted` (first call after load = first frame on screen).
4. Playing: property changes fold into `PlaybackState` → `on_state_changed` (snapshots; buffered time only above 0.5 s change). Position is saved to the resume store every 15 s and on stop; a just-applied resume seek protects the stored value for 3 s (`guard`).
5. End: `EndFile` reason Eof → `on_eof`: parks on last frame (`keep-open`), `at_end` stops position saving, resume position cleared, listener hears `EndReason::Eof` once (`eof_notified`); a seek back clears `at_end`. Reason Error → try to fall back from a failed LRV preview, else in a selection the next file is opened in its place (`on_file_skipped`, features/playlist), else `on_error` + `EndReason::Error`. Reason Quit → `EndReason::Quit`. Stop (our own replace) reports nothing.
6. `shutdown` (also on drop): `stop_and_save` once, render context freed before the mpv handle.
- Picture (the same `Player::load`, with these differences):
1. `load_plan`: an extension that is not video or audio is sniffed by content before the playback lock; a picture that mpv cannot read is converted into the cache and mpv gets the cached file.
2. `on_preloaded` sets the still or animation options, makes `MediaKind::Image` from the tracks and the sniffed result, and skips resume, recent and track choice. `on_file_loaded` publishes the picture's details (animation, HDR, motion, converted).
3. After load a worker looks for a motion clip, a gain map and panorama data; a better rendering (sharper SVG, developed RAW, HDR) replaces the shown track without a new load or event.
4. A finite animation rests on its last frame and sends no end of file; a slideshow steps by itself in core, a video in it plays to its end first. Closing, a 360 view or another file ends a motion clip and drops a pending rendering.
- Cast (pure machine `Machine`, fed by `on_tv(Tv, now)` and `tick(now)` about once a second):
1. Phases `Connecting → Waiting → Playing ⇄ Paused`, `Error`. `new(position, duration)` starts in Connecting with `reloading = true`; `started(now)` after the first load → Waiting.
2. TV transport `Playing`/`Paused` → that phase, `saw_playing = true`; `Transitioning` → Waiting (unless Error); `Tv::Loaded` → Playing.
3. Still not playing after `ACCEPT_HINT_AFTER` (4 s) → once `Notice::AcceptHint` (the TV may ask to allow the connection).
4. `Stopped`/`NoMedia`: ignored while `reloading` or before the first play; within `END_MARGIN_SECS` (5 s) of the end → `Leave::Ended`; otherwise a timer starts and after `STOP_DEBOUNCE` (2 s) of stopped state → `Leave::StoppedOnTv` (seeks may pass through a stop).
5. Poll errors: `POLL_ERRORS_TO_LOSE` (2) in a row → `Leave::Lost`; a load error → `Leave::LoadFailed`; play/pause/seek errors → `Effect::CommandFailed`; `NoConnection` → notice (and Phase::Error if it never played); subtitle unavailable → notice.
6. `reload(now)` (another audio/subtitle track) resets to Waiting with `reloading = true`. After any `Leave` the machine is done and ignores events. `plan_notice(reasons)` adds `Notice::ColorsDiffer` for lossy HDR-to-SDR plans.
- Speech generation run (one per file and spoken language, thread `lanterna-speech` of core `worker.rs`):
1. The controller (features/speech-controller) decides when and for which audio a run starts, that it ends with its file load, and what follows from its events; the driver hands it to `speech::runner::Runner`, which takes the run number from `Feed::started` and calls `worker::spawn`; the run picks the model, checks components and asks for the download (features/speech-generation). However it ends, a panic included: server killed, `Feed::ended`, `Finished` as the last event.
2. `run_generation`: cache key from file + audio index + spoken tag → `Claim::new(key)` (the run becomes the only writer of that entry) → `Feed::entry` → open `SubtitleCache`; emits `Phase(Generating)`, `Progress(%)`, and `Track` if cached lines exist.
3. Loop: `planner::next_chunk` (ahead of the position first, then the rest) → `extract` WAV (120 s timeout, one retry) → `start_server` on demand (180 s to load the model) → `transcribe` (300 s) → write chunk through `Claim::write` (skipped when stopped or replaced) → `Feed::grew` → `Progress`, `Track`.
4. Nothing left ahead: `Phase(Waiting)`; the server stops after `IDLE_STOP_SECS` (60 s) idle; position moving makes a new chunk appear (poll every 250 ms). All covered: `mark_complete`, progress 100, `Complete`.
5. Language: with no fixed language the first chunks detect it; after enough confident agreement the cache locks it and disagreeing chunks are redone (`Feed::redone`, translations drop and redo those ranges).
6. Failures: extract fails twice for a chunk → skipped, written as done only after a later chunk succeeds; three in a row → `Failed(Unknown)`. Recognition fails once → server restarted on the processor (`fallback_to_cpu`); twice in a row → `Failed(Engine)`. Disk error → `Failed(Disk)`. `stop` set (user, file changed) → `Cancelled`; `Feed::ended(run)` always closes the run.
- A 3D model skips mpv: `Player::open` parses it, `Shared::load_model` replaces the file, and the events thread sends one `on_file_loaded` after the events of the replaced file; the end of a model never comes from mpv (features/playback-engine).
DATA: PlaybackState (position, duration, paused, volume, speed, tracks, eof, buffering, buffered) in core/src/engine/player/types.rs; resume.json via `ResumeStore`; subtitle cache entries in the data dir; the cast machine keeps only phase, position, duration and timers.
RULES:
- Listener methods run on the event thread: keep them short and marshal to the UI thread; a panic inside one is caught and logged.
- A load supersedes the previous one: always compare the generation before publishing hook or loader results.
- The machine is pure: no I/O, time comes in as `Instant` parameters, so it is tested without a TV.
- Only the newest run (`Claim`) writes a cache entry; an older run that ends later must not end the newer one (`Feed` run number).
- A generation run reports through an `emit` closure; each app maps `GenerationEvent`s to its own UI.
GOTCHAS:
- mpv emits no track-change event when the chosen track equals the previous file's: the state is set from the hook's choice at `FileLoaded`.
- The first end of file is the only one the listener hears; later ends after a seek back are silent.
- Cast stop right after a load is the load's own stop (`reloading`), not the user's stop on the TV.
- `Waiting` appears in two flows: generation waiting for the playhead to move, and the cast waiting for the TV to play.
CHANGE: new player event → `PlayerListener` (core/src/engine/player/types.rs) and every app's listener (windows/src/video/core_events.rs, macos/ffi/src/listener.rs, linux player glue). New TV event or state → `Tv`/`Leave`/`Notice` in machine.rs, its tests (core/src/cast/machine/tests.rs) and each app's cast UI mapping. New generation phase or outcome → `GenerationEvent`/`GenerationOutcome` and the app mappings.
SEE: features/playback-engine, features/resume-recent, features/cast-session, features/speech-generation, features/speech-translation, domain/glossary
