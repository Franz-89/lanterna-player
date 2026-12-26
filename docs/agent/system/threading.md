---
type: Agent Card
title: Threading
description: Which threads exist in core and in each app, which callbacks arrive on which thread, and the lock and shutdown rules that keep libmpv from deadlocking.
tags: [threading, libmpv, callbacks]
status: active
source_kind: agent-written
timestamp: 2026-12-26T06:00:18+01:00
covers: [core/src/engine/player/events.rs, core/src/engine/player/state.rs, core/src/common/util.rs, core/src/common/util/**, core/src/common/event_queue.rs]
src_hash: a1b5d6a46701
---
PURPOSE: Map of threads and callback directions so a change does not block the UI thread, call libmpv from a wakeup callback, or free the render context from the wrong place.
ENTRY: core/src/engine/player.rs (`Player::new` spawns the workers, `Player::shutdown` stops them); core/src/engine/player/events.rs (`Shared::run`, event loop); core/src/engine/player/level.rs (`Shared::run_view`)
FLOW:
1. libmpv wakes up (any thread) → wakeup callback only sets the `wake` flag and notifies `wake_cv`.
2. Event thread `lanterna-events` (`Shared::run`): waits on `wake_cv` (500 ms timeout, shorter while a held-back position waits for its 100 ms interval), runs each turn (`Shared::turn`) under a panic guard, drains `Mpv::wait_event(Duration::ZERO)`, updates `PlaybackState`/`FileCtx` under their mutexes, then calls the `PlayerListener` once per batch (`notify_state` coalesces to one `on_state_changed`). Also runs periodic resume saves (15 s), the resume guard expiry and the slow-playback watch.
3. `on_preloaded` hook (`MpvEvent::Hook`) runs on the event thread while mpv waits: picks tracks, applies the part offset or resume start, reads the projection result from the `lanterna-detect` thread (3 s cap), then always `hook_continue`.
4. View thread `lanterna-view` (`Shared::run_view`): pushes the 360 view to mpv as `glsl-shader-opts`, coalescing updates (skipped when `render_api` is on: the host projects), image zoom and pan on every host, and the changes of the photo editor (features/photo-edit-session).
5. Other core threads: `lanterna-level-track` (builds the Insta360 level track, one at a time, cancelled by flag), `lanterna-thumbs` (one worker with its own headless `Mpv`, queue + condvar), `lanterna-image-rendering` (sharper, developed or HDR picture, one at a time; the HDR one of a HEIC decodes with two headless `Mpv` at once, on it and on a scoped thread, given up by flag), `lanterna-download` (verified downloads), cast threads (`lanterna-cast`, `lanterna-cast-stop`, `cast-watchdog`, `cast-http-accept`/`-conn`, `cast-ffmpeg-stderr`, `dlna-worker` + `dlna-poller` of `CastSession`), speech runs `lanterna-speech` and `lanterna-translate` (one each at most is current; a panic ends the run as a failure), short ones of the speech runner (`lanterna-speech-cache`, `-saved`, `-hardware`, `-engine`, `-delete`), `lanterna-speech-reaper` (waits for a killed server) and the child-process readers.
6. Host side, per platform, every core callback hops to the UI thread:
- Windows: `windows/src/video/engine.rs` `Events` queue (coalesces state and cast position) + one `PostMessageW(WM_CORE)`; a `lanterna-engine` worker owns the `Player` and runs UI commands in order so the UI never waits on mpv.
- Linux: `linux/src/app/controller/bridge.rs` `Bridge` queue + `glib::MainContext::invoke`; startup thread `lanterna-startup` (`linux/src/app/startup.rs`) creates the player then posts `Event::Ready`.
- macOS: `PlayerController` (`macos/Sources/Lanterna/app/PlayerController.swift`) keeps the newest state under a lock and dispatches one `DispatchQueue.main.async`; `Startup` builds the player on a detached thread while AppKit starts.
- While a model is open the events thread drops mpv's file events (`ignored_while_model_open`) and fires the model's `on_file_loaded` itself (`check_model_loaded`); `Shared::model` is a leaf lock of its own (never held while taking another) that `Player::model()` reads, so a GL or UI thread never waits for a load that holds `file`; an mpv event handled while the model opens is repaired by `reassert_model_state` (`model_epoch`). Model view calls from any thread take only the view's own short lock and call `RenderHost::on_frame_ready` through `Shared::repaint`.
DATA: `Shared` fields (core/src/engine/player/state.rs): `state`, `file`, `settings`, `resume`, `v360`, `look` (the 360 drag, coast and reset: a leaf lock, dropped before the view is changed), `projection_notice` each a `Mutex`; `FileCtx` carries a split load's first-part identity and requested start; `stop` an `AtomicBool`; `wake`/`wake_cv`, `view_dirty`/`view_cv` for waking workers; `render` and `render_host` mutexes for the GL context.
RULES:
- Workers that answer a window of their own (speech, conversion) push to an `EventQueue` (`core/src/common/event_queue.rs`): events keep their order, and the waker the application sets is called once for a burst, until `take`.
- The subtitle overlay inset caches the applied primary position atomically. Unchanged animation steps skip the file lock and mpv calls. Changes use the file lock to update the secondary position with the primary.
- File-specific skip seeks validate `FileCtx::loaded_at` and submit `command_async` under the load lock. Reply handling runs on the event thread.
- The alignment worker reads audio and reports progress without holding the player lock. The engine worker applies the result after checking generation and track IDs under the load lock.
- Lock through `common::util::lock` (poison recovery): a panicking thread must not wedge the others.
- `common::util::folder` resolves bare filenames against the working directory for split lookups, playlists, camera pairing and sibling cover art.
- The wakeup callback holds only `wake`/`wake_cv`, never the `Shared` Arc: libmpv may run it while the last reference drops, and dropping the mpv handle inside it deadlocks on libmpv's wakeup lock.
- `Mpv::wait_event` is called from the event thread only.
- Listener methods run on the event thread: they must return quickly and only queue work for the UI thread; `guarded()` catches listener panics.
- `Shared` declares `render` before `mpv` so the render context drops before the mpv handle.
- `Player::shutdown` stops and saves, wakes both workers, joins them unless called from the event thread itself, then `detach_renderer`.
- `RenderHost::on_frame_ready` and `get_proc_address` arrive on arbitrary threads: only schedule a redraw (see integrations/libmpv-render).
- Windows statistics snapshots read mpv on the engine worker after releasing the file lock. The UI cancels queued reads on overlay close and ignores results with an inactive token.
- Core workers hold no UI object; hosts own marshalling.
- An mpv option that mpv applies on its video thread (`target-*`, `panscan`, `keepaspect`) must not be set on the GL thread of a render API host: the video thread may wait for that thread. `Player::render_still` shows the way (features/screenshots); `Shared::still_options` is a leaf lock over the options a screenshot changes.
GOTCHAS:
- A listener that calls `Player::shutdown` from the event thread skips the join (thread id check).
- Linux GL drawing and macOS `CAOpenGLLayer` drawing run on the main thread; only the update callback comes from mpv's threads.
- `ThumbnailGenerator` has its own libmpv instance; a second `MpvLib::load` of the same path returns the already mapped library.
- Cast events (`CastListener`, `SessionListener`) come from worker threads and need the same hop as player events.
- `Shared.log` (`LogApplied`) is a mutex of its own, and `Shared.shader_list` is held while `glsl-shaders` and `glsl-shader-opts` are read and written back (log hook, 360 shader and photo editor, engine/player/shader_lists.rs); log colour changes run on the engine worker, `restore_log_colors` on the load path and `sync_log_range` on the event thread (features/log-video).
CHANGE: new core callback → add a default-empty method to the trait, forward it in every host adapter (windows `UiListener`, linux `BridgeListener`, macos `ListenerAdapter` in macos/ffi/src/listener.rs and Swift `PlayerController`). New worker thread → give it a `lanterna-` name, a stop flag, and join or detach on shutdown. Verify with `cargo test -p lanterna-core -- --test-threads=1`.
SEE: system/architecture, integrations/libmpv-api, integrations/libmpv-render, integrations/uniffi-bridge, features/playback-engine, features/cast-session
