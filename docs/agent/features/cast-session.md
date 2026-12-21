---
type: Agent Card
title: Cast session
description: One CastController drives one TV (connect, cast a file, transport commands, stop) and the pure cast-mode state machine plus the worker-thread jobs every app shares.
tags: [cast, controller, state-machine]
status: active
source_kind: agent-written
timestamp: 2026-12-21T20:43:44+01:00
covers: [core/src/cast/controller.rs, core/src/cast/controller/**, core/src/cast/machine.rs, core/src/cast/machine/**, core/src/cast/jobs.rs, core/src/cast/jobs/**, core/src/cast/children.rs, core/src/cast/children/**, core/tests/cast_controller.rs, core/tests/dlna.rs, core/examples/dlna_cast.rs, core/src/cast/mod.rs]
src_hash: e862d1adc3a8
---
PURPOSE: cast the open file to one DLNA TV and turn the window into its remote control. Core holds everything that is the same on Windows, macOS and Linux; the apps keep their UI, their preflight and their event queue.
ENTRY: core/src/cast/mod.rs (re-exports `CastController`, `CastListener`, `CastSource`, `ControllerConfig`, `FfmpegObserver`)
- `CastController::connect(renderer, config, listener)` → `cast(media, source, prefs)` → `play/pause/seek/set_volume` → `stop()` / `disconnect()`
- shared worker pieces: `cast::jobs` (`load_current`, `Recasts`, `stop_in_background`, `disconnect_within`, `start_position`, `Relay`)
- window logic: `cast::machine::Machine` (`on_tv`, `tick`, `reload`, `started`) and `plan_notice`
FLOW:
1. App worker (after its own preflight) builds `ControllerConfig` (ffmpeg path, `EncoderCaps` probed once per session, optional `FfmpegObserver`) and calls `connect`: reads `GetProtocolInfo` (no ConnectionManager → cautious profile), builds the `DeviceProfile`, starts the HTTP routes and opens `CastSession` (command queue + poll threads, integrations/dlna-upnp). Windows `connect_on` leases the shared IPv4 listener with a TV-specific destination and peer.
2. `cast`: `decide` → `CastPlan` (features/cast-http-transcode); Direct → `server.set_file`, Remux/Convert → `FfmpegSource` served live with `estimate_len`; sidecar subtitle prepared (`controller/subtitles.rs`: external SRT as is, ASS/VTT converted, embedded text extracted with ffmpeg, SRT kept in `sub_cache`); cover served; DIDL built; `session.load(url, didl, start_at)`.
3. `spawn_watchdog`: if the TV makes no request to the server within `connect_timeout` (8 s) → `CastListener::no_connection` (firewall or network).
4. TV reports reach the app through `Relay` (events `Tv::{State, Position, Loaded, Error, SubtitleUnavailable, NoConnection}`), tagged with the session id and queued for the UI thread, where `Machine::on_tv` and `tick` (about 1/s) produce `Effect`s: `Hint(Notice)`, `CommandFailed`, `Leave(Ended | StoppedOnTv | Lost | LoadFailed)`.
5. Re-cast (another audio or subtitle track): apps call `Recasts::request(job)`; one cast runs at a time and the newest request replaces a waiting one, so the TV is never loaded out of order and the latest track choice wins.
6. Stop: `stop()` returns the TV's last position (the player resumes locally from it); `stop_in_background` runs it on a worker; `disconnect()` right after a `stop()` sends the stop itself, past the queue, when the session still held it behind a command the TV was slow to answer (`CastSession::shutdown` returns true); on exit `disconnect_within(controller, limit)` waits at most `limit` (apps use ~3.2 s).
DATA: `Phase` (Connecting, Waiting, Playing, Paused, Error) shown after "Casting to <TV>"; `Machine` holds position, duration, `saw_playing`, `reloading`, `stopped_since`, `poll_errors`.
- Machine constants: `ACCEPT_HINT_AFTER` 4 s (TV still shows nothing: tell the user to accept on the TV), `STOP_DEBOUNCE` 2 s, `END_MARGIN_SECS` 5 s (a stop this close to the end is the end), `POLL_ERRORS_TO_LOSE` 2.
CONTRACT: `CastListener` (state, position, loaded, error, subtitle_unavailable, no_connection) implemented by `jobs::Relay`; `CastTarget` trait lets tests use a fake controller. `children::set_child_hook(fn(&Child))` lets an app adopt every ffmpeg child (Windows job object that kills them with Lanterna; the other apps do not set one). Settings read by apps: `cast_quality`, `cast_known_tvs`; session prefs `CastPrefs { quality, audio_track, sub_track, keep_sub_style }`.
RULES:
- `run_pipe_cancellable` shares the launch and child-adoption path with subtitle sync and drains its audio through a streaming reader. `run_stderr_cancellable` shares that process path for the intro stream probe and reads diagnostics even when ffmpeg exits unsuccessfully. Capture caps are 64 KiB for command diagnostics and 1 MiB for the probe. Excess stderr is drained.
- Cast mode is one TV, one file; a new file ends the cast (apps call their leave-for-new-file).
- A stop that is not the end counts only after `STOP_DEBOUNCE` (seeks pass through Stopped); while `reloading` a Stopped is the load's own.
- Stop/cast race: `epoch` + `gate` mutex. A cast prepares subtitles outside the gate and checks the epoch before installing HTTP resources and loading the TV under the gate. Disconnect releases the TV lease, so a superseded cast cannot clear another controller's resources.
- `cast` can block (long subtitle extraction): call it from a worker. Everything else returns at once.
- A subtitle that cannot be prepared never fails the cast: the file plays without it and `subtitle_unavailable` fires.
- `start_position`: a file near its end by the resume rules restarts from 0 on the TV; `MIN_START_AT` 1 s or less starts from the beginning.
- Seek order: `server.seek_hint(secs)` first so the live stream restarts at that time, then `session.seek`.
GOTCHAS:
- The dedicated cast listener binds the interface towards the TV (`local_ip_towards`). The shared Windows listener advertises that address and filters the cast route by destination and peer.
- `CastTarget::volume` (the TV's volume after a load) is a blocking SOAP call through `session().renderer()`: call it off the UI thread.
- Windows and macOS map `Phase` and `Notice` to their own texts; Linux the same through `cast/machine.rs`. Keep new variants covered in all three.
CHANGE: new TV event or machine rule → `core/src/cast/machine.rs` (+ `machine/tests.rs`) and the three app mappings; new shared worker step → `core/src/cast/jobs.rs`; controller behaviour → `controller.rs`/`controller/*` (+ `controller/tests.rs`, `core/tests/cast_controller.rs`).
- verify: `cargo test -p lanterna-core cast` ; `core/tests/dlna.rs` and `core/examples/dlna_cast.rs` run against a real/rygel renderer (example is manual).
SEE: features/cast-discovery, features/cast-http-transcode, integrations/dlna-upnp (core/src/cast/dlna, SOAP, DIDL, `CastSession`), features/cast-ui-windows, features/cast-ui-macos, features/cast-ui-linux, features/playback-engine (`CastMedia` is read from mpv in `core/src/engine/player/load.rs`)
