---
type: Agent Card
title: Architecture
description: Shared Rust core plus three native apps (Windows, macOS, Linux): layering, crates, what each app takes from core and what stays platform code.
tags: [architecture, core, windows, macos, linux]
status: active
source_kind: agent-written
timestamp: 2026-12-25T19:40:23+01:00
covers: [core/src/lib.rs, core/src/error.rs, core/Cargo.toml, Cargo.toml, Cargo.lock]
src_hash: 546eda9012a5
---
PURPOSE: Lanterna is a libmpv video player for Windows, macOS and Linux. Everything that is not drawing (libmpv control, playback state, track choice, resume, playlists, settings, thumbnails, casting, subtitle generation, 360 maths) lives once in `core/`; each app draws the interface and talks to the OS. Read this first to know where a change belongs.
ENTRY: core/src/lib.rs (module list and public re-exports); windows/src/main.rs, linux/src/main.rs, macos/Sources/Lanterna/main.swift (app start-up, `--measure` prints a `LANTERNA_TIMING` line)
FLOW:
1. App start: begin loading libmpv on a background thread at the first line of main, create the window, then build `Player` (`lanterna_core::Player::new`) with a `PlayerListener`; never block the UI thread on mpv.
2. UI → core: commands on `Player` (open, seek, pause, settings...), `ThumbnailGenerator`, `CastController`, `subtitles::*` over `speech::*`.
3. core → UI: listener callbacks on the core's own threads; each app hops to its UI thread (see system/threading).
4. Video: Windows hands mpv a child window (`wid`); macOS and Linux draw through the render API into a GL surface the app owns (see integrations/libmpv-render).
DATA:
- Core modules (`core/src/`): `engine` (mpv wrapper, player), `media` (formats, tracks, thumbnails), `library` (playlist, recent, resume), `settings`, `input` (commands, the keyboard table and the rules of when a command runs; features/input-shortcuts), `menu` (what the menus and the gear panel list and what is on; features/menus), `controls` (the auto-hide rule; features/controls-bottom-bar), `cast` (DLNA, HTTP server, transcode plan), `convert` (file conversion; features/file-conversion), `speech` (recognition and translation for any feature: whisper, llama, model catalog; it knows none of its callers), `subtitles` (the generated and translated subtitles of a film, built on `speech`), `transcript` (the phrases of an audio file and their translation, built on `speech`; features/transcript), `model3d` (3D model loading: STL, PLY, OBJ, glTF, FBX, 3MF → one GPU-ready scene), `video360` (projection, view, Insta360/DJI metadata), `common` (atomic file writes, downloads, text, time).
- Crates: root workspace = `core`, `windows` (`lanterna`), `windows/kit` (`lanterna-kit`), `windows/setup` (`lanterna-setup`); `macos/ffi` (`lanterna-ffi`) and `linux` (`lanterna-linux`) are separate workspaces with their own `Cargo.lock` and target dir, depending on core by path.
- Persisted state (JSON/TOML under `default_dirs()`: config dir + data dir `Lanterna`): settings, `resume.json`, `recent.json`, shader cache, speech models under `models/`.
CONTRACT:
- One error type `CoreError` (`core/src/error.rs`): plain data, `Clone + PartialEq`, mirrored 1:1 by `LanternaError` in macos/ffi.
- Public core types are FFI-friendly: no lifetimes or generics, objects behind `Arc`, callbacks as `Send + Sync` traits (`PlayerListener`, `RenderHost`, `SessionListener`, `CastListener`).
- Feature `pinned-download` (sha2): the verified download of one pinned file over a `Transport` (partial file, resume, size, SHA-256, cancel); every platform enables it. Feature `https-download` (adds ureq, rustls with `ring`): the `ureq` transport; Linux and macOS enable it, Windows brings its own transport over WinHTTP and never builds it.
- Interface texts and theme values are shared: shared/i18n, shared/theme (see system/shared-generators).
- Core `LanHttp` hosts TV and authenticated phone routes. The phone session uses `getrandom` for OS entropy and `subtle` for code comparison. The Windows app supplies consent, strings, palette and playback dispatch.
- Same version number in core, windows, kit, setup, macos/ffi, linux Cargo.toml and macos/Info.plist (checked by the release workflow, see system/release-ci).
RULES:
- The Windows adapter and the macOS FFI crate enable core feature `subtitle-sync` for ALASS and WebRTC VAD (the universal macOS build compiles the VAD C code for both architectures). Core owns the second subtitle and its per-file preferences.
- `#![deny(unsafe_code)]` in core; `unsafe` is allowed only in the files that say so with `#![allow(unsafe_code)]`: `core/src/engine/mpv.rs` and its submodules (libmpv FFI), `core/src/cast/interfaces.rs` (`getifaddrs`, Linux and macOS), `core/src/speech/hardware/vulkan.rs` (the Vulkan loader), `core/src/image/convert/wic.rs` (Windows imaging).
- No panic on bad input files or missing tracks; core wraps mpv callbacks and worker bodies in `catch_unwind`, so release builds keep `panic = unwind` (never `abort`).
- Core never draws and never touches an OS UI API; platform code never re-implements core logic (track choice, resume rules, cast decisions, settings defaults, extension lists): add it to core and expose it.
- A new feature gets the same folder name in core, `windows/src`, `linux/src` and `macos/Sources/Lanterna` where the platform needs one (see system/repo-conventions).
- Code that must differ per platform sits behind `cfg` inside core only for file paths, libmpv loading and process handling.
GOTCHAS:
- The Windows crates are Windows-only: `cargo build --workspace` fails on macOS and Linux; build `-p lanterna-core` there.
- macOS and Linux crates are outside the root workspace: running cargo at the root never builds them.
- macOS draws through the render API on OpenGL (a legacy API on macOS since 10.14) because mpv ignores `wid` on macOS.
- Core types reach Swift through mirror types, so a new field in a core type needs a mirror edit in macos/ffi (integrations/uniffi-bridge) and often a Windows/Linux UI change too.
- `CoreError::open_failure()` gives an `OpenFailure` (exhaustive over `CoreError`): the four open refusals keep the playing file, everything else is `Failed`. `CoreError` has `UnsupportedModel{feature}` and `InvalidModel`, both open refusals; the player's model view is `Player::model*` (features/playback-engine).
CHANGE: new playback/library/cast/speech behaviour → core module + its tests, then the three apps' feature folders; new core type used by macOS → also macos/ffi/src mirror + `generate-swift.sh`. Verify with `cargo test -p lanterna-core -- --test-threads=1`, then each app's own build (system/build-*).
SEE: system/threading, system/repo-conventions, system/shared-generators, integrations/libmpv-api, integrations/libmpv-render, integrations/uniffi-bridge, features/playback-engine
