---
type: Agent Card
title: Video render (Windows)
description: How the Windows app shows video: mpv draws into a child window, and a worker thread plus an event queue bridge the UI thread to the core player.
tags: [windows, video, mpv]
status: active
source_kind: agent-written
timestamp: 2026-12-25T17:54:57+01:00
covers: [windows/src/video.rs, windows/src/video/engine.rs, windows/src/video/core_events.rs, windows/src/video/engine/**, windows/src/video/core_events/**]
src_hash: 278da600202a
---
PURPOSE: Windows shows video through mpv's own window (`wid`), and keeps the UI thread free of libmpv: all player calls run on one worker thread, all core callbacks come back as queued events handled on the UI thread.
ENTRY: windows/src/video/engine.rs `start` (worker spawn), `Engine::run`, `Engine::run_keyed`, `Engine::run_notify`, `Engine::open`; `Events::push`/`drain`; windows/src/video/core_events.rs `App::on_core_events`; window setup in windows/src/window.rs `create_windows`; boot in windows/src/main.rs `run`.
FLOW:
1. Process start: `engine::start(libmpv, events)` spawns the worker, which maps libmpv into the process (`LIBMPV` static, ~30 ms) while the UI creates its windows.
2. main.rs `window::create_windows` makes the main window and a child "container" (class `LanternaVideo`, black, `WS_DISABLED`). The container handle is sent as `BootParams.wid`.
3. Worker builds `PlayerConfig` with `wid`, `gpu-api=d3d11`, `audio-fallback-to-null=yes` plus CLI `--mpv` options, creates `Player` with `UiListener`, opens the files from the command line, publishes the player and pushes `CoreEvent::Ready`. Then it pops jobs from the queue until `shutdown`, stops the player and posts `ShutdownDone`.
4. UI thread → `Engine::run*(closure)`: job queue under a mutex + condvar. A keyed job (`run_keyed`, e.g. seek while scrubbing) replaces a not-yet-started job with the same key. A job that panics is logged and the worker goes on, so shutdown (which saves the resume position) still runs.
5. Core thread → `UiListener` → `Events::push(CoreEvent)`; first push posts `WM_CORE` to the main window; wndproc calls `App::on_core_events`, which drains and dispatches (`on_state`, `on_loaded`, `on_ended`, `on_error`, ...).
6. Explicit open that starts with an eligible Insta360 LRV → `CoreEvent::Insta360FullResolution` → UI starts the confirmation worker. The engine waits (polling the queue's `closed` flag every 50 ms) for the choice or shutdown, then opens the chosen path through the same playlist selection (the entry and its original come from core's `full_resolution_offer`); on shutdown it sets the dialog's stop flag, which withdraws the dialog.
DATA:
- `CoreEvent` variants carry state, loaded `MediaInfo`, track changes, projection, notices (`Notice(Key, Severity)`), per-file preference echoes (`DelayChanged`, `Rotated`, `FilePreferences`), audio devices, recents, update, cast, speech and translate events.
- `Events` queue: `pending` flag so one `WM_CORE` is outstanding at a time; `drain` clears the flag first so nothing pushed meanwhile is lost.
CONTRACT:
- Core: `lanterna_core::Player` + `PlayerListener` (features/playback-engine). Windows uses `wid`, not the render API.
- `OPEN_BURST_WINDOW` (1.5 s): Explorer starts one process per selected file (up to 15) and each forwards its file; requests inside the window grow one selection (`plan_open`, `merge_selection` in natural order) instead of replacing it.
RULES:
- Skip jobs carry the load timestamp from `CoreEvent::Loaded`; the core validates it before seeking.
- `CoreEvent::SubtitleSync` carries per-file subtitle preferences, progress and task results. The engine queue prepares, applies and undoes synchronized subtitles.
- UI thread never calls a blocking player method. Cheap setters that must not queue (360 view drag) use `Engine::player()` directly.
- `CoreEvent::RemoteReady` completes firewall preflight on the window thread. `RemoteCommands` wakes the window to drain the current remote session's bounded queue through the usual playback actions.
- `Events::push` coalesces: consecutive `State` events keep only the newest; consecutive cast position events too.
- Mouse never reaches mpv's child window (`WS_DISABLED` container): hit-testing falls to the main window, which owns all input.
- The Windows event bridge records the latest `Loaded` timestamp before dispatch so track actions can reject an outdated load.
- `Loaded` carries `audio_width` read from config only for audio files (audio-mode frame width).
- A failed open reaches the app as `CoreEvent::OpenRefused(OpenFailure, text)` when core says `OpenFailure::keeps_file()` (the playing file and its controls stay; the notice follows the kind) and as `CoreEvent::Error` otherwise (nothing plays). `CoreEvent::NotOpened` (a step or playlist jump that loaded nothing) clears `stepping`.
- Insta360 preview: loading the same recording as its preview only shows the OSD warning (`on_loaded` early return); a missing twin or lens shows `insta360_notice`.
- First frame time comes from `on_playback_restarted` once (`timing::mark_first_frame`).
- `OpenFailure::UnsupportedRaw` shows the maker-specific notice (`Osd::UnsupportedRaw`); `UnsupportedModel` and `InvalidModel` show the model notices; all go through `refuse_open`.
GOTCHAS:
- `on_loaded` calls `series_loaded` right after `self.info` is set and resets the per-file `last_subtitle_track` and `last_secondary_subtitle_track` remembered for the CC toggle; `on_state` calls `series_state_changed` on pause/unpause so its countdown fill freezes or resumes at once; `TracksChanged` refreshes `info.tracks`, `sync_bar`, tooltips and UIA state; `on_ended` (EOF) asks `series_file_ended` first: `Advanced` returns, `Stop` shows the controls without the folder-repeat step, `Continue` keeps the usual rules. `CoreEvent::PowerAnswer(id, PowerAnswer)` carries the sleep countdown dialog's answer from its worker thread (features/series-playback). `CoreEvent::Intro` carries intro marking and search results to `on_intro_event`. State and track events retry intro eligibility after load. The loaded source, playback errors and explicit close govern intro cancellation.
- HDR: no code. mpv `gpu-next` on d3d11 with defaults decides tone mapping; Windows HDR is not handled explicitly (macOS is: features/video-render-macos).
- `Engine::has_player` is true from the moment the worker receives `BootParams` until it ends (cleared only when `Player::new` fails). It covers the window in which the first open waits for the dialog before `Ready`.
- Dropping `Player` must happen on the worker (`shutdown` sets the queue closed; the UI waits for `ShutdownDone`).
- Core callbacks run on the core event thread: never touch UI from `UiListener`, only push events.
- `CoreEvent::LogColors`, `LogColorsFailed` and `LogColorsGone` (`video/engine.rs`, handled in `video/core_events.rs`) carry the log colour state and its notices from the worker (features/log-video).
- A 3D model opens without mpv drawing anything: the host hides the video container and draws `Player::model_frame` with its own Direct3D 11 renderer into a swap chain at the bottom of the DirectComposition tree (`windows/src/model_view/`, features/model3d-app).
- `CoreEvent::TranscriptSaved(Option<bool>)` is the answer of the transcript's save thread (features/transcript-windows).
CHANGE: new player action → closure through `Engine::run*` from the App method; new core callback → `CoreEvent` variant in engine.rs, `UiListener` method, arm in `on_core_events`. Verify: `cargo test -p lanterna` (windows/src/video/engine/tests.rs covers burst/selection planning).
SEE: features/playback-engine, features/network-playback, features/playback-statistics, features/video-render-macos, features/video-render-linux, features/video-360, features/screenshots, features/audio-mode, system/threading
