---
type: Agent Card
title: Camera formats (Insta360, DJI, horizon levelling)
description: What Insta360 .insv/.lrv and DJI .osv files contain, what Lanterna needs from each to show them as 360 video, and how it levels the horizon from the camera's motion data.
tags: [insta360, dji, 360, horizon, formats]
status: active
source_kind: agent-written
timestamp: 2026-12-21T19:26:51+01:00
covers: [core/src/video360/insta360.rs, core/src/video360/insta360/**, core/src/video360/dji.rs, core/src/video360/dji/**, core/src/video360/horizon.rs, core/src/video360/horizon/**, core/src/video360/projection/fisheye.rs, core/src/video360/projection/motion.rs, core/src/video360/test_support.rs, core/tests/integration/insta360.rs, tools/inject-insta360.py, tools/inject-spherical.py]
src_hash: 45f3753167a0
---
PURPOSE: 360 cameras do not write a standard 360 video. Insta360 files are two fisheye pictures that need stitching, DJI files likewise, and neither says "equirectangular". This card says what each format holds, what Lanterna reads, and how it turns it into the 360 view (rendering: features/video-360). Feeds the website's camera and levelling copy.
ENTRY: core/src/video360/projection/detection.rs `detect` → `detect_insta360`; core/src/video360/insta360/open.rs `plan` (called by `Shared::insta_plan` in engine/player/load.rs); `insta360::inspect`, `read_trailer`, `read_up`, `read_motion`; `projection::level_track`; `dji::read_calibration`, `dji::read_motion`; `horizon::fuse`.
FLOW:
1. Open: `insta_plan` → `insta360_open::plan`: for a pair the `_00_` file is loaded (it holds trailer and audio) even if the user opened `_10_`; the other file joins via `external-files-append` and `lavfi-complex=[vid1][vid2]hstack[vo]`; missing twin → `pad=iw*2:ih` (black half, `missing_twin`); two tracks → hstack of both (`missing_lens` when the second is unreadable); LRV → no options. Options go in `loadfile ... replace -1 <opts>` so they die with the file.
2. Hardware decoding on a graph needs copy-back: `hwdec=d3d12va-copy,auto-copy-safe` (Windows measured: d3d11va-copy slows to ~0.4x on X5 files); `no` when the user turned hardware decoding off. `OpenPlan.merged` marks these files.
3. Geometry: `DualFisheye::from_calibration(model, cal)` for Insta360 (radius, centre, roll `a3 - 90`, half FOV 95° default, 91° for ONE X2) or `from_dji`; per-camera corrections in `CAMERA_QUIRKS` (ONE X2 6080x3040, ONE RS 6528x3264 with +90° roll). Damaged values fall back to nominal 200° lenses.
4. Levelling, fixed: `DualFisheye::can_level(model, eq_size)` is true only for cameras in `IMU_AXES` (projection/motion.rs): ONE X2, X3, X4, X5, ONE RS 1-inch. `insta360::read_up` reads the start of the motion record (~1 MiB) to find which way is up; `with_level` stores the rotation. Runs in `read_up_within` with a 1 s limit: late = no level, never a lost 360 view.
5. Levelling, continuous: after load, for dual-fisheye files `level_track` (thread `lanterna-level-track`) reads the whole motion record, converts to the view frame (`motion_in_view`) and `horizon::fuse` builds an `UpTrack` (up vector every 0.01 s: complementary filter, gyro integration + accelerometer pull with time constant 2 s weighted by closeness to 1 g, run forward and backward and averaged). Only cameras with `gyro: true` get it: ONE X2, X3, X4, ONE RS. X5 keeps the fixed level (its accelerometer follows the lean). The player follows the track by playback time (`follow_level`), also while paused after a seek.
6. Slow PCs: for merged files `speed_watch` (features/playback-engine) uses `insta360::speed` (window 3 s, settle 0.5 s): too slow if median clock step < 0.85 of wall time, |avsync| > 0.5 s, or more than half the intervals dropped frames. Then the LRV next to the file takes over at the same position (`preview`), else a warning.
7. Windows explicit LRV open → `full_resolution_for_lrv` in `insta360/naming.rs` → offer the `_00_` path when both pair files exist or the `_00_` file has two readable, same-size lens tracks. The files are found ignoring letter case (`file_ignoring_case`, also used by the folder playlist) and the offered path is the real on-disk one. Acceptance uses the normal original open path. macOS reaches the same function through the bridge (`full_resolution_for_lrv`) and asks in a sheet (features/dialogs).
DATA:
- Format 1. Generic 360 file (mp4/mov/mkv/webm): needs spherical metadata (Google V1 or V2, Matroska projection). Without it the video plays flat; the user picks a projection in the 360 menu. Detection: features/video-360.
- Format 2. Insta360 `.insv` (ONE X2, ONE RS, X3, X4, X5 ...): an MP4 followed by a proprietary trailer (records walked backwards from a 72-byte footer: padding, trailer length, version, 32-byte magic). The metadata record (id 1, protobuf) holds serial, camera model (e.g. "Insta360 X3"), firmware and the lens calibration string; record id 3 holds the motion sensor. Three layouts (`Layout`): `PairOfFiles` (`..._00_NNN.insv` lens 1 + `..._10_NNN.insv` lens 2 in one folder), `TwoTracks` (one file, two video tracks), `SideBySide` (one track with both circles). A `_00_` name with two video tracks is `TwoTracks` (X4/X5 reuse the name).
- Format 3. Insta360 `.lrv`: low-resolution preview, name `LRV_<date>_<time>_11_NNN.insv|.lrv`, always `SideBySide`; maps to `VID_<date>_<time>_00_NNN.insv` (`lrv_original_of`, `lrv_of`).
- Format 4. Insta360 `.insp` (photos): not supported; no image kind exists (features/media-formats).
- Format 5. DJI `.osv` (Osmo 360, Osmo 360 II, Air, Avata360): an MP4 with one HEVC fisheye track per lens, audio and a `djmd` metadata track per lens (protobuf, one sample per frame). No trailer; treated as `TwoTracks` only when both video tracks have the same size. Calibration from the first `djmd` sample (`PanoDewarpParams`: 24 slots, native pair used); two schemas picked by product name (`dvtm_oq101` for Osmo 360, `wa530` for the II/Air/Avata360), which also decide which track is the front lens. Another product is not read: nominal 200° lenses.
- `InsvInfo{layout, trailer, video_tracks, has_audio}`; `TrailerInfo{model, calibration, ...}`; `OpenPlan{main, options, missing_twin, missing_lens, merged_size, merged, preview}`.
- `UpTrack{start, step, ups}` sampled by `at(t)`; `DualFisheye.level` = fixed rotation.
- `level_horizon` setting (default on) switches levelling on and off at view time, not at detection.
CONTRACT: consumed by engine/player (load, level, speed_watch), `projection::detect`, folder playlists (`core/src/library/playlist.rs` hides `_10_` files and LRVs whose original exists: one entry per recording; `primary_of` is the name used in resume and recent), thumbnails (`thumbnail_version_tag` "-osvv3" and the Insta360 filter), cast (`CastMedia` reads the original while a preview plays).
RULES:
- Parsers never panic and never read unbounded data: truncated or oversized input returns `None`; a trailer read is ≤ 8 MiB.
- Trailer format and DJI schema were reimplemented independently from the public `telemetry-parser` project's documentation (MIT/Apache-2.0).
- No DJI camera is levelled: the sensor-to-view axes are unverified, so `can_level` is false; DJI motion is read but not used.
- A camera enters `IMU_AXES` only with proven footage: a wrong sign would double the tilt. The ONE RS 360 lens module is left out on purpose.
- Pairs are matched by name (`_00_` ↔ `_10_`, same folder); case-insensitive extensions.
- `.osv` is recognised by `is_insta360_name` (insv, lrv, osv) so it follows the same open path as two-track `.insv`.
GOTCHAS:
- Linux desktop file has no MimeType for insv/osv; macOS declares both in Info.plist; Windows associates all extensions.
- mpv's decoder stats do not exist while a `lavfi-complex` graph runs: the watch uses playback time, `avsync` and `frame-drop-count`. The DJI Osmo 360 case plays choppy with a good clock (≈45% dropped frames), which is why drops count.
- 10-bit files (DJI) decode faster than they copy, so merged copy-back can be slower than software.
- Test samples are synthetic: tools/inject-insta360.py appends a fake trailer to an MP4 (`--model`, `--calibration`), tools/inject-spherical.py adds V1/V2 spherical boxes; real-camera tests skip when the sample folder is absent (`test_support`).
CHANGE: new camera → calibration quirk in projection/fisheye.rs, axes in projection/motion.rs `IMU_AXES` (only with real footage), tests in core/tests/integration/insta360.rs; new container layout → insta360/tracks.rs + open.rs table. Verify: `cargo test -p lanterna-core insta360 dji horizon`.
SEE: features/video-360, features/playback-engine, features/media-formats, features/playlist, features/thumbnails, features/cast-session, features/settings-core, features/website-video
