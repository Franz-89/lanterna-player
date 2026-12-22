---
type: Agent Card
title: Cast session
description: The cast mode of an app window in core (Cast and its pure reducer, TV rules, workers, list of TVs) over one CastController per TV and the state machine that reads the TV's reports.
tags: [cast, controller, state-machine]
status: active
source_kind: agent-written
timestamp: 2026-12-22T19:03:16+01:00
covers: [core/src/cast/session.rs, core/src/cast/session/**, core/src/cast/interfaces.rs, core/src/cast/interfaces/**, core/tests/cast_session.rs, core/src/cast/controller.rs, core/src/cast/controller/**, core/src/cast/machine.rs, core/src/cast/machine/**, core/src/cast/jobs.rs, core/src/cast/jobs/**, core/src/cast/children.rs, core/src/cast/children/**, core/tests/cast_controller.rs, core/tests/dlna.rs, core/examples/dlna_cast.rs, core/src/cast/mod.rs]
src_hash: f390ad32c67a
---
PURPOSE: cast the open file to one DLNA TV and turn the window into its remote control. Core holds everything that is the same on Windows, macOS and Linux; the apps keep texts, menus, timers, the event queue and the step before a start (Windows firewall).
ENTRY: core/src/cast/mod.rs (re-exports `CastController`, `CastListener`, `CastSource`, `ControllerConfig`, `FfmpegObserver`)
- `CastController::connect(renderer, config, listener)` → `cast(media, source, prefs)` → `play/pause/seek/set_volume` → `stop()` / `disconnect()`
- the app's object: `cast::session::Cast` (`start(Request)`, `report`, `tick`, `input(Input)`, `file_loaded`, `tracks_changed`, `quit`, `view`, `tvs`, `search`, `stops`); every call returns an `Outcome { here: Vec<Here>, changed }` that the app carries out (`Pause`, `Show(Message)`, `Left(Left { resume, message })`, `PlayNewFile`)
- decisions: `session::State::apply(Input, &Moment) -> Vec<Action>` (`session/state.rs`), pure: no locks, threads or callbacks; TV rules in `session/control.rs` (`seek_target`, `TvVolume`)
- worker pieces: `session/start.rs` (`CastJob`, `Preflight`, `LocalPlayer`), `cast::jobs` (`load_current`, `Recasts`, `stop_in_background`, `start_position`, `Relay`), `session/stops.rs` (`Stops`), `session/tools.rs` (what ffmpeg can do), `session/tvs.rs` (list and search)
- `cast::interfaces` (Linux, macOS): `interfaces()` from `getifaddrs`, `home_networks(list, accepts_name)`
- what the TV's reports mean: `cast::machine::Machine` (`on_tv`, `tick`, `reload`, `started`) and `plan_notice`
FLOW:
1. `Cast::start` → `State` says `Here::Pause` and `TvAction::Cast`; the worker runs the `Preflight`, finds out what ffmpeg can do, waits for the stops under way, builds `ControllerConfig` (ffmpeg path, `EncoderCaps` probed once per session, optional `FfmpegObserver`) and calls `connect`: reads `GetProtocolInfo` (no ConnectionManager → cautious profile), builds the `DeviceProfile`, starts the HTTP routes and opens `CastSession` (command queue + poll threads, integrations/dlna-upnp). Windows `connect_on` leases the shared IPv4 listener with a TV-specific destination and peer.
2. `cast`: `decide` → `CastPlan` (features/cast-http-transcode); Direct → `server.set_file`, Remux/Convert → `FfmpegSource` served live with `estimate_len`; sidecar subtitle prepared (`controller/subtitles.rs`: external SRT as is, ASS/VTT converted, embedded text extracted with ffmpeg, SRT kept in `sub_cache`); cover served; DIDL built; `session.load(url, didl, start_at)`.
3. `spawn_watchdog`: if the TV makes no request to the server within `connect_timeout` (8 s) → `CastListener::no_connection` (firewall or network).
4. TV reports reach the app through `Relay` (events `Tv::{State, Position, Loaded, Error, SubtitleUnavailable, NoConnection}`), as `CastEvent::Session { id, report }` through the app's `Sink`, which brings them to the thread (or lock) that owns the `Cast`; `Cast::report` drops those of an earlier session, and `Machine::on_tv` and `tick` (about 1/s) produce `Effect`s: `Hint(Notice)`, `CommandFailed`, `Leave(Ended | StoppedOnTv | Lost | LoadFailed)`.
5. Re-cast (another audio or subtitle track): `Cast::tracks_changed(prefs)` (after the app's 0.4 s debounce) → `Recasts::request(job)`; one cast runs at a time and the newest request replaces a waiting one, so the TV is never loaded out of order and the latest track choice wins.
6. End: a stop by the user marks the session as leaving, `stop_in_background` → `CastController::disconnect` on a worker, and `Report::Stopped` comes once the TV has answered (or not within 3 s): only then does the player here resume. When the TV ends it (end, stop with its remote, lost, refused) the player waits, paused, at the position. `disconnect` closes the session first, so a load under way does not go on to play, then sends the stop past the queue, and again when a load was under way or a stop was still queued.
7. Another file: `Left(NewFile)` at once, `PlayNewFile` when the TV is silent. Closing: `Cast::quit`, then `Stops::wait(STOP_WAIT)` (3.2 s) without holding the `Cast`.
DATA: `Resume`: `Play(pos)` (stop by the user; `Pause(pos)` when both were paused), `Pause(pos)`, `AsBefore { paused }` (the TV never played it), `NewFile { paused }`. `Failure` (`NotStarted`, `FirewallDeclined`, `FirewallError`, `NoEncoder`, `NoFfmpeg`, `Other`).
- `Phase` (Connecting, Waiting, Playing, Paused, Error) shown after "Casting to <TV>"; `Machine` holds position, duration, `saw_playing`, `reloading`, `stopped_since`, `poll_errors`.
- Machine constants: `ACCEPT_HINT_AFTER` 4 s (TV still shows nothing: tell the user to accept on the TV), `STOP_DEBOUNCE` 2 s, `END_MARGIN_SECS` 5 s (a stop this close to the end is the end), `POLL_ERRORS_TO_LOSE` 2.
CONTRACT: `CastListener` (state, position, loaded, error, subtitle_unavailable, no_connection) implemented by `jobs::Relay`; `CastTarget` trait lets tests use a fake controller. `children::set_child_hook(fn(&Child))` lets an app adopt every ffmpeg child (Windows job object that kills them with Lanterna; the other apps do not set one). Settings read by apps: `cast_quality`, `cast_known_tvs`; session prefs `CastPrefs { quality, audio_track, sub_track, keep_sub_style }`.
RULES:
- Never play here over a TV that still plays, never leave a TV playing after the app closes, never lose the position. The position of the TV is handed to the player while casting (`Player::set_position_elsewhere`), so it is the one saved for the file whatever ends the app.
- A TV reports 0 while it loads, until it has jumped to the start, and once stopped: `Machine` ignores those (`accepts_position`: within 5 s of the start asked for, or after 8 s of playing for a TV that cannot jump).
- Before the TV has played or the user has jumped, the position that counts is the one here (a finished file starts at 0 on the TV but keeps its place here).
- Commands before the connection or while leaving change nothing. Seek stays in `[0, duration - 1]`; volume is a whole number 0 to 100; mute is volume 0, gives back at least 10, and any volume above 0 ends it.
- `Sink` is never called from inside a method of `Cast` (macOS holds a lock there): a worker that cannot start is fed back as a report.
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
- `Moment::opening`: an app whose cast ends only when the new file has loaded (Windows, Linux) passes `loading`, so a cast that ends meanwhile does not move the new file.
- `CastTarget::volume` (the TV's volume after a load) is a blocking SOAP call through `session().renderer()`: call it off the UI thread.
- Each app maps `Phase` and `Message` to its own texts (`cast/machine.rs` in each). Keep new variants covered in all three.
CHANGE: new TV event or machine rule → `core/src/cast/machine.rs` (+ `machine/tests.rs`) and the three app mappings; what a cast does to the player here → `session/state.rs` (+ `state/tests.rs`, one test per transition); new worker step → `session/start.rs`; controller behaviour → `controller.rs`/`controller/*` (+ `controller/tests.rs`, `core/tests/cast_controller.rs`).
- verify: `cargo test -p lanterna-core cast` ; `core/tests/cast_session.rs` runs the whole mode against the fake TV; `core/tests/dlna.rs` and `core/examples/dlna_cast.rs` run against a real/rygel renderer (example is manual).
SEE: features/cast-discovery, features/cast-http-transcode, integrations/dlna-upnp (core/src/cast/dlna, SOAP, DIDL, `CastSession`), features/cast-ui-windows, features/cast-ui-macos, features/cast-ui-linux, features/playback-engine (`CastMedia` is read from mpv in `core/src/engine/player/load.rs`)
