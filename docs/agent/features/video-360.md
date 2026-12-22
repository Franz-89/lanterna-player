---
type: Agent Card
title: 360 video
description: How Lanterna shows 360 and dual-fisheye video: projection detection, view state and look maths in core, the equirect shader (Windows) or host sphere pass (macOS, Linux), per-platform look and orient widgets.
tags: [360, projection, view, shader]
status: active
source_kind: agent-written
timestamp: 2026-12-22T08:21:40+01:00
covers: [core/src/video360.rs, core/src/video360/projection.rs, core/src/video360/projection/detection.rs, core/src/video360/projection/matroska.rs, core/src/video360/projection/mp4.rs, core/src/video360/projection/types.rs, core/src/video360/projection/tests.rs, core/src/video360/view360.rs, core/src/video360/view360/**, core/src/video360/look.rs, core/src/video360/look/**, core/src/video360/offscreen.rs, core/shaders/**, core/tests/integration/projection.rs, windows/src/view360.rs, windows/src/view360/**, macos/Sources/Lanterna/view360/**, macos/Tests/LanternaTests/view360/**, macos/ffi/src/view360.rs, linux/src/view360.rs, linux/src/view360/**]
src_hash: 99d05fbe372f
---
PURPOSE: play 360 videos (equirectangular, VR180, stereo, Insta360/DJI dual fisheye, GoPro MAX cubemap) as a perspective view the user drags, zooms and resets, on all three apps. Flat video is untouched.
ENTRY: core `video360::projection::detect(path)` (per file, from the load hook) → `Projection`; `Player::projection`, `shown_projection`, `set_projection`, `view`, `sphere_view`, `set_view`, `rotate_view`, `zoom_view`, `reset_view` (engine/player/view.rs); `video360::view360::shader_opts`; `video360::look` maths. App side: windows/src/view360/look_ui.rs, linux/src/view360/look.rs, macos/Sources/Lanterna/view360/LookController.swift.
FLOW:
1. Load: `spawn_detection` (engine/player.rs) runs `projection::detect` on a thread; `on_preloaded` waits ≤3 s and stores it with `V360::set_detected`; no answer = flat. Camera files go to `detect_insta360` (features/camera-formats).
2. `Shared::apply_projection` picks override > metadata > flat, resets the view to `ViewState::initial` (metadata yaw/pitch/roll, fov 90) unless `keep_view`, and reports it in `MediaInfo.projection`; changes by the user fire `on_projection_changed`.
3. Windows (mpv draws, `render_api` false): `activate_360` adds the user shader `<data_dir>/shaders/equirect.glsl` (installed from `core/shaders/equirect.glsl` by `install_shader`) to `glsl-shaders`, forces `keepaspect=no`, `panscan=0`, zoom/pan 0 (`FORCED_OPTIONS`, restored afterwards) and pushes the view as `glsl-shader-opts` (`shader_opts`: eq_yaw/pitch/roll/fov, eq_stereo, eq_cov_h/v, eq_mode, lens params eq_l1_*, eq_l2_*, level matrix eq_lv_ij). View setters only store; thread `lanterna-view` (`run_view`) pushes the latest value, so 60-120 Hz drags coalesce.
4. macOS and Linux (`render_api` true): libmpv's old renderer rejects the shader's `//!TYPE DYNAMIC` parameters, so the core only keeps state and forced options; the host renders the flat picture into an offscreen texture sized from the source (for GoPro MAX EAC, `eac.frame_size()` = 8192x1344 rather than the 2:1 `MediaInfo` window shape, shrunk proportionally to fit `GL_MAX_TEXTURE_SIZE` by core `offscreen::texture_size`), then draws a second pass that is a GLSL port of equirect.glsl: macOS `SpherePass` (+GL, +Shaders), Linux `view360/sphere.rs` + `sphere/shaders.rs`. Input each frame: `Player::view()`, `shown_projection()` (or `sphere_view()` → view, projection, level rotation), passing `lenses` for `uMode` 1 and `eac` (`uEac`) for `uMode` 2.
5. Interaction (same on all three, maths in core `video360::look`): drag → `drag_to_angles`, release → `Inertia::from_release` (tau 0.35 s, stop 3°/s, max 600°/s), keys turn 15° (`KEY_STEP_DEG`), wheel/keys zoom ×1.1 (`ZOOM_STEP`; on a 360 video the plain wheel zooms, the same accumulator as the volume steps), reset = animated `lerp_view` back to initial. Orient sphere widget (X red, Y up green, Z blue) shows the view and resets on click.
DATA:
- `Projection{kind: Flat|Equirectangular|Cubemap|Mesh|DualFisheye|Eac, stereo, yaw, pitch, roll, coverage_h, coverage_v, source: None|Metadata|Override, lenses, eac}`; `ProjectionOverride`: Flat, Equirectangular{stereo}, Equirectangular180{stereo} (half sphere, 180x180).
- `ViewState{yaw (-180,180], pitch ±90, roll ±180, fov 25..=120}` (`FOV_MIN/MAX/DEFAULT`, `PITCH_LIMIT`).
- Metadata read: MP4/MOV Spherical V2 (`st3d`, `sv3d`/`svhd`/`proj`/`prhd`/`equi`/`cbmp`/`mshp`) and Google V1 (`uuid` XMP `GSpherical`); Matroska/WebM `StereoMode` + `Projection`; Insta360/DJI by name; GoPro MAX `.360` by content (`gopro::inspect`, kind `Eac` with `EacLayout` from `gopro/geometry.rs`, never by extension alone). Cubemap and mesh are detected but not rendered (`is_unsupported`: plays flat, logs).
CONTRACT:
- UniFFI: macos/ffi/src/view360.rs mirrors Projection, FisheyeLens, DualFisheye, EacLayout, ProjectionOverride and ViewState as records/enums (features/playback-engine, integrations/uniffi-bridge). The look maths is not exported: macOS re-implements it in `Look360` (View360.swift) with the same constants.
- Listener: `PlayerListener::on_projection_changed`; settings `level_horizon` feeds `V360::level` (features/settings-core).
- Menus (projection choice, level horizon, reset) live in features/menus; keys and gestures in features/input-shortcuts.
RULES:
- The MP4 box walker also exposes `movie_duration` for split-camera timelines and `has_multilayer_hevc` (an `lhvC` box in the video sample entry, for the player's software-decoding choice, features/playback-engine). `matroska.rs` also exposes `pub(crate)` EBML and `SeekHead` helpers (`find_segment`, `ebml_at`, `ebml_iter`, `seek_head_entries`, `uint`, `float`) for the cast HLS keyframe index (features/cast-hls). Detection reads bounded bytes: every length is checked, `MAX_STEPS` = 4096 header reads, small boxes ≤ 64 KiB; garbage returns `None`, never panics. Only extensions in `container_for_extension` (mp4 m4v mov qt 3gp 3g2 mkv webm mk3d) and Insta360/DJI names are opened.
- A joined recording detects projection and fixed levelling from its first physical part.
- A manual projection choice lasts one recording (`override_` cleared on the next file, kept for the LRV preview of the same recording) and restarts the view.
- Stereo files show only one eye (top or left).
- Coverage below 10° counts as the full sphere (`MIN_COVERAGE`).
- Pitch is clamped, yaw wraps, fov clamped: setters never fail for out-of-range values, only for non-finite ones.
- The 360 view does nothing (returns Ok) when the video is not 360.
- Keyboard modifiers differ by platform: look = Ctrl+arrows (Windows, Linux) or ⌥+arrows (macOS); zoom = the wheel (two-finger scroll on macOS), Ctrl +/- or ⌘ on macOS; over the speaker button and volume slider the wheel stays the volume unless Ctrl/⌘ is held; zoom-in stops at 25° (about 3.6× the default; further the source is upscaled too far), zoom-out at 120°, and notches at a limit do nothing; Mac trackpad pinch zooms in 360 (full screen in flat video); Linux touchpad pinch zooms. Reset = R.
- `eq_mode` is 0 equirectangular, 1 dual fisheye, 2 GoPro MAX equi-angular cubemap (`eq_mode` 2 reads the hstacked frame of the two tracks: strip 0 = left, front, right; strip 1 = down, back, up; geometry in features/camera-formats). The initial view faces the front lens (yaw 0).
- A manual "On" / "On (180)" choice on a camera file with its own projection (dual fisheye, MAX cubemap) keeps the detected projection (`V360::effective`); only "Off" changes it.
- Notices for Insta360 files that load (preview in use, missing half of recording, unusable lens) are warnings: Windows `insta360_notice` (video/core_events.rs), macOS `Insta360Notice`, Linux view360/insta360.rs.
GOTCHAS:
- The projection shader exists in three GLSL implementations: core/shaders/equirect.glsl (mpv user shader, Windows) and the macOS and Linux ports; all three support `eq_mode` / `uMode` 0, 1 and 2 (cubemap). A change in ray construction, coverage, stereo, cubemap face layout or filtering (Catmull-Rom when magnified, n×n grid when minified) must be made in all three, and unit tests check the shader literals against `gopro/geometry.rs`.
- The shader is written to the data dir at player start; if the folder is read-only the player still runs and mpv reports the missing shader only when 360 is turned on.
- Thumbnails come from a separate headless mpv and show the flat frame.
- No "gaze" (look by pointer position) on any platform: drag only.
CHANGE: new projection kind → types.rs, detection, `shader_opts` + all three shader copies, UniFFI mirror, override menu. New interaction constant → core look.rs and macOS `Look360`. Verify: `cargo test -p lanterna-core video360`, core/tests/integration/projection.rs, Linux sphere render tests (`linux/src/view360/sphere/tests.rs`), `swift test` (macos/Tests/LanternaTests/view360).
SEE: features/camera-formats, features/playback-engine, features/video-render-windows, features/video-render-macos, features/video-render-linux, features/menus, features/input-shortcuts, features/settings-core, integrations/libmpv-render
