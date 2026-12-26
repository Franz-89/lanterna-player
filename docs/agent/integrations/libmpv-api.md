---
type: Agent Card
title: libmpv client API
description: How core loads and drives libmpv through its C client API: dynamic loading, startup options, properties, events, hooks, nodes, and where libmpv is found on each platform.
tags: [libmpv, ffi, unsafe, mpv]
status: active
source_kind: agent-written
timestamp: 2026-12-25T21:22:47+01:00
covers: [core/src/engine/mpv.rs, core/src/engine/mpv/node.rs, core/src/engine/mpv/tests.rs, core/tests/common/mpv.rs]
src_hash: 04da326da38b
---
PURPOSE: The only place where Lanterna touches libmpv's C API. A safe Rust wrapper (`MpvLib`, `Mpv`, `MpvNode`, `MpvEvent`) so the rest of core and all apps never use `unsafe` or raw pointers. libmpv is loaded at run time from a path the host gives, so the app ships (or finds) its own LGPL build.
ENTRY: `MpvLib::load(path)` → `Mpv::new(lib, options)` (core/src/engine/mpv.rs); the single consumer of the player is `Player::new` (core/src/engine/player.rs); the thumbnail generator creates a second, headless `Mpv`
FLOW:
1. `MpvLib::load`: `libloading` opens the library (Windows absolute paths use `LOAD_WITH_ALTERED_SEARCH_PATH` so FFmpeg DLLs beside libmpv are found), resolves every `mpv_*` symbol the wrapper needs by name (missing symbol → `CoreError::LibraryLoad`), and optionally the render symbols (see integrations/libmpv-render). The `Library` lives as long as any `Mpv` (`Arc<MpvLib>`).
2. `Mpv::new`: `mpv_create`, sets each option with `mpv_set_option_string` before `mpv_initialize`; a failing option reports `option k=v: <mpv error text>`; `load-scripts`, `osc` and `ytdl` (options of Lua-backed features) may be missing silently (`OPTIONAL_OPTIONS`).
3. `Player::new` options (defaults first, `PlayerConfig::mpv_options` last, so callers override): `vo=gpu-next`, `hwdec` (`auto-safe`/`no` from settings), `osc=no`, `osd-level=0`, `input-default-bindings=no`, `input-vo-keyboard=no`, `keep-open=yes`, `idle=yes`, `sub-auto=fuzzy`, `sub-file-paths`, `audio-display=no`, `deinterlace=auto`, `sub-scale`, `audio-device`, `audio-spdif`, `tls-verify`, `ytdl`, `gpu-shader-cache-dir`, `volume`, `terminal=no`; then by mode: `wid=<native window>` (Windows), `vo=libmpv` + `vd-lavc-dr=no` (`render_api`), or `vo=null`/`ao=null` (headless, thumbnails, tests).
4. Observed properties (ids 1..): `time-pos`, `duration`, `pause`, `volume`, `mute`, `speed`, `aid`, `sid`, `eof-reached`, `paused-for-cache`, `path`, `demuxer-cache-time`, `track-list` (node), `audio-out-params/format` (string), `video-params/colorlevels`, `video-params/pixelformat`, `video-params/hw-pixelformat` (strings, for the log colour range). Log messages are requested at `warn` and mapped to `log` levels.
5. Events are read with `wait_event` on the event thread and converted to owned data at once (`MpvEvent`: Shutdown, StartFile, FileLoaded, EndFile{reason,error}, PlaybackRestart, Seek, PropertyChange{name,value,reply_id}, LogMessage, CommandReply, Hook, Other).
6. Commands: `command` (sync, NULL-terminated argv), `command_async(reply_id, ...)`; properties: `set_property_{string,bool,i64,f64}`, `get_property_{string,f64,i64,bool,node}`, `get_property_string_list` / `set_property_string_list` (a list option such as `glsl-shaders` read and written as a node array, so entries keep any `:` or `;`); hooks: `hook_add` + `hook_continue` (the `on_preloaded` hook runs track and resume logic before playback starts).
DATA:
- `MpvNode`: `None`, `String`, `Flag`, `Int`, `Double`, `Array`, `Map` (ordered pairs), `Bytes`, with `get`, `as_str`, `as_bool`, `as_i64`, `as_f64`, `as_array`; built by `convert_node` from libmpv's `mpv_node` and freed with `mpv_free_node_contents`. `track-list`, `chapter-list`, `audio-device-list` come back as nodes.
- `MpvFormat` for `observe`: None, String, Flag, Int64, Double, Node.
- Errors: negative return codes become `CoreError::Mpv { code, message }` (text from `mpv_error_string`).
CONTRACT:
- Library file per platform: Windows `libmpv-2.dll` beside the exe (plus FFmpeg DLLs, `ffmpeg.exe`); macOS `Contents/Frameworks/libmpv.2.dylib` (release) or Homebrew's in debug (`macos/Sources/Lanterna/video/LibMpv.swift`); Linux `libmpv.so.2` from the system or the Flatpak (`linux/src/app/startup.rs` `libmpv_path`).
- Env `LANTERNA_MPV_DLL` overrides the path in macOS, Linux and core tests. Windows loads the DLL alongside the executable. Tests look in `vendor/libmpv`, then Homebrew/system paths (`core/tests/common/mpv.rs` `dll`, also for the unit tests), and skip with `SKIPPED:` when absent (`missing_tool`; with `LANTERNA_REQUIRE_TOOLS` set the test fails instead); `run_mpv(secs, f)` serialises tests and fails one that hangs.
- Needs libmpv client API major version >= 2 (checked in `core/tests/integration/playback.rs`). Release builds are LGPL (`-Dgpl=false`): see system/release-ci, system/build-macos, system/build-linux.
RULES:
- A synchronous command or property call waits for mpv's playback thread, which is busy for about 100 ms after FILE_LOADED (decoders, audio output): read in the `on_preloaded` hook or observe instead. `blocking_calls_since_event` counts such calls of the current thread since `wait_event` last returned, for tests.
- `secondary-sid` is observed as a string like `sid`. Secondary delay, scale, visibility and position use mpv's file-local options.
- The libmpv `unsafe` is all in `core/src/engine/mpv.rs` (`#![allow(unsafe_code)]`; `core` denies it by default, system/architecture lists the exceptions); every `unsafe` block carries a `// SAFETY:` comment.
- Every function pointer is used only while its `MpvLib` is alive: each `Mpv` holds an `Arc<MpvLib>`.
- `mpv_wait_event` is never called concurrently on one handle; the client API is otherwise thread-safe. Strings given to libmpv are NUL-terminated `CString`s (an interior NUL → `InvalidArgument`); strings from libmpv are copied immediately.
- The wakeup callback and every callback into Rust run under `catch_unwind`: a panic must not unwind into C.
- `Drop for Mpv` first clears the wakeup callback, then `mpv_terminate_destroy` (may block until playback threads exit); the render context must already be freed.
- Input stays with the app: `input-default-bindings=no` and `input-vo-keyboard=no`, so mpv never handles keys or mouse.
GOTCHAS:
- Setting a property that depends on the file during load must use `file-local-options/<name>` so mpv resets it for the next file.
- A property change in a format the wrapper does not convert (anything but string, flag, int64, double, node) arrives as `MpvNode::None`.
- Missing Lua-only options `load-scripts`, `osc` and `ytdl` are skipped. Other missing options fail creation.
- `track-list` changes are delivered as events; `aid`/`sid` do not change when the next file picks the same id, so the player sets track state itself at FILE_LOADED.
CHANGE: new mpv function → add the symbol to `Fns` and the `sym!` list in `MpvLib::load`, a safe method on `Mpv`, a test in `core/src/engine/mpv/tests.rs` or `core/tests/integration`. New default option → `Player::new` option list (core/src/engine/player.rs) so it also applies to the macOS/Linux/Windows apps. New observed property → `observed` list and `on_property` in core/src/engine/player/events.rs. Verify with `cargo test -p lanterna-core -- --test-threads=1` against a real libmpv.
SEE: integrations/libmpv-render, system/threading, system/architecture, features/playback-engine, features/thumbnails
