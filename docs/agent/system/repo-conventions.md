---
type: Agent Card
title: Repository conventions
description: Feature-folder layout shared by core and the three apps, where tests live, the shared test helpers, and the sample-media generators.
tags: [conventions, tests, samples, layout]
status: active
source_kind: agent-written
timestamp: 2026-12-28T12:41:41+01:00
covers: [core/src/common/test_folder.rs, core/tests/common/http.rs, core/tests/common/mod.rs, core/tests/common/paths.rs, core/tests/common/poll.rs, core/tests/integration/main.rs, core/tests/integration/support.rs, core/examples/support/**, tools/make-samples.sh, tools/make-subtitle-sync-sample.py, core/.gitignore, tools/agent_docs.py]
src_hash: fe844dd39fcd
---
PURPOSE: One layout everywhere so a feature is found by the same name in core and in each app, tests sit next to the code they check, and every developer can regenerate the same synthetic media.
ENTRY: `tools/make-samples.sh` (writes `samples/`); `core/tests/common/mod.rs` (helpers included by every test target); `core/tests/integration/main.rs` (single `integration` test target)
FLOW:
1. Add a feature: create the folder with the feature's name in `core/src/<group>/` (groups: engine, media, library, settings, cast, speech, video360, common) and, where the platform has UI for it, `windows/src/<feature>/`, `linux/src/<feature>/`, `macos/Sources/Lanterna/<feature>/` (shared feature names: a11y, app, audio_mode, cast, controls, dialogs, draw, empty_state, i18n, input, media_session, menus, panels, pip, platform, speech, theme, tracks, video, view360, window).
2. Rust modules: `x.rs` is the module root and `x/` holds its children (`mod.rs` only in the `cast`, `cast/dlna` and `speech` folders of core, in the `speech` folders of the apps, and in test helpers); the unit tests of `x` are `x/tests.rs` declared with `#[cfg(test)] mod tests;`; a deeper module gets its own `tests.rs` beside it.
3. Swift: one folder per feature under `Sources/Lanterna/`, tests mirrored in `macos/Tests/LanternaTests/<feature>/`.
4. Tests that need libmpv are integration tests in `core/tests/`, and the unit tests of the conversion of pictures and of the photo editor, which use the same helpers (`convert.rs` loads `core/tests/common`); they skip with a `SKIPPED:` message when libmpv or a sample is missing. `LANTERNA_REQUIRE_TOOLS` turns a missing libmpv, or in the conversion tests a missing FFmpeg or one that cannot write a sound format or say when a stream starts, into a failure.
5. Generate the media: `bash tools/make-samples.sh` → `samples/` (git-ignored); needs ffmpeg with libx264, libx265, libmp3lame, libopus.
DATA:
- Samples (`samples/`): `h264-1080p.mp4` (30 s), `mpeg2-interlaced.ts`, `hevc10-hdr10-2160p.mp4` (15 s, HDR10), `wide-gamut-bt709.mp4` (6 s, 10-bit BT.2020 primaries with the BT.709 curve), `multi-audio-subs.mkv` (20 s, audio `ita`/`eng`, ASS `ita`), `rotated-90.mp4`, `truncated.mp4` (damaged), `audio/` (cover art, FLAC folder, Opus, audiobook), `360-*.mp4/.mkv` (mono, V1 XMP with yaw 90, stereo top-bottom, with audio), `insta360/` (synthetic `.insv`, LRV and OSV files with known lens geometry), `gopro-max/` (two synthetic MAX `.360` chapters built by `tools/make-max-sample.py`), `split/` (GoPro, DJI and paired Insta360 two-part recordings), `series/` (three 24 s episodes `Some Show - S01E01/E02/E10`; E01 and E10 carry recap, opening, part, ending chapters via an FFMETADATA file), `series-intro/` (three 50 s episodes `Intro Show - S01E01..03` whose audio shares a 20 s synthetic opening heard at 4, 12 and 22 s, no chapters; used by `core/tests/intro.rs`).
- `tools/inject-spherical.py IN OUT [--v1] [--stereo ...] [--yaw/--pitch/--roll]` adds spherical metadata (ffmpeg cannot); `tools/inject-insta360.py [--model] [--calibration] [--offset-v3] [--file-group-type/--file-group-index/--file-group-identify] [--fov-type/--focus-sensor/--expect-output-type] IN OUT.insv` appends an Insta360-style trailer. Both use only the Python standard library.
- `core/tests/common/`: `paths.rs` (`repo_root`, `sample`, `sample_or_skip`, `ffmpeg` of the conversion tests, on Linux the one on `PATH`, and `bundled_ffmpeg` for what only the bundled one is known to do; `LANTERNA_SAMPLES` overrides the folder for player suites, cast suites always use `samples/`), `poll.rs` (`poll_until`), `http.rs` (host and port parsing, loopback file server, libmpv HTTP capability check), `mod.rs` (`Fake`: a fake DLNA MediaRenderer on 127.0.0.1 that records SOAP actions and can return faults), `mpv.rs` (libmpv lookup and `run_mpv`, see integrations/libmpv-api).
- `core/tests/integration/`: player and phone remote feature suites built as one target. `support.rs` has the `Recorder` listener, fixtures and polling; phone remote uses `common/http.rs` for loopback URL parsing; its `serve_folder` serves a folder on 127.0.0.1 with or without byte ranges.
- `core/examples/support/mod.rs`: stderr logger, ffmpeg live MPEG-TS source, ffprobe duration for the casting examples.
CONTRACT: env `LANTERNA_MPV_DLL` (libmpv path), `LANTERNA_SAMPLES` (sample folder). Without it tests look in `vendor/libmpv` (per platform name) and skip with a message when libmpv is missing. Core tests run with `cargo test -p lanterna-core -- --test-threads=1`: they share libmpv and are timing-sensitive.
RULES:
- `python tools/make-subtitle-sync-sample.py` combines speech clips from the libfvad test WAV in the locked webrtc-vad crate into a local video and two timed SRT files. The sync integration test and `core/tests/convert.rs` accept `LANTERNA_TEST_FFMPEG` for another executable.
- Tests live next to the code (`tests.rs`) unless they need a real libmpv, a socket, or samples: those go in `core/tests/`.
- `unsafe` in core stays in `core/src/engine/mpv.rs` and `core/src/cast/interfaces.rs`; no panics on bad input.
- Code, comments and commit messages are English; interface text goes through shared/i18n (see system/shared-generators).
- Every PR keeps `cargo fmt`, `cargo clippy --all-targets -- -D warnings` and the platform tests green (see system/release-ci).
- Samples are never committed; synthetic ones must stay reproducible from the script. `split/gopro-tagged/` exercises a container title on the first part, and `split/gopro/` has distinct pictures with a 5 s thumbnail bucket in part two.
- Test leaves nothing in the temporary folder: no `TempDir::keep`; unit test whose code goes on in threads it cannot join → `core/src/common/test_folder.rs`: `Last` waits until threads let go of shared `Arc`, `TestFolder` fails test when its folder stays. Program built once for tests → build folder (`OUT_DIR`), not temporary one (`core/tests/common/fake_blender.rs`).
GOTCHAS:
- `TempDir` ignores failed removal: file open on Windows, or thread that makes its folder again, leaves folder behind with test green. Struct fields drop in declaration order ⇒ what ends threads first, then `Last`, then folders.
- Each test target compiles its own copy of `common/`: helpers may be unused in one target (`#![allow(dead_code)]`).
- `agent_docs.py` normalizes CRLF to LF when hashing UTF-8 text. Binary assets are hashed byte for byte.
- Cast tests use real loopback sockets; run them single-threaded.
- `core/tests/rendering.rs` opens a visible window on Windows and is not run in CI.
- `core/tests/integration/spatial.rs` and the spatial test of `core/tests/rendering.rs` need `LANTERNA_SAMPLES` to hold two-view HEVC samples (`multiview.mov`, `pico-mv-hevc.mp4`) and skip without them; `core/tests/rendering.rs` log tests accept `LANTERNA_LOG_SAMPLE` (a real log recording) for the dropped-frame measurement.
CHANGE: new core feature → folder + `tests.rs`; new media case → `tools/make-samples.sh` plus a test that uses `sample_or_skip`; new helper used by several targets → `core/tests/common/`. Verify with `bash tools/make-samples.sh && cargo test -p lanterna-core -- --test-threads=1`.
SEE: features/camera-formats, system/architecture, system/release-ci, integrations/libmpv-api, integrations/libmpv-render, integrations/dlna-upnp, features/cast-session, features/video360
