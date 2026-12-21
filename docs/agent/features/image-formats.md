---
type: Agent Card
title: Image formats and loading
description: How core recognises still and animated images from their content, which mpv options each one loads with, and how an image behaves in the player.
tags: [core, image, formats, playback]
status: active
source_kind: agent-written
timestamp: 2026-12-21T23:45:28+01:00
covers: [core/src/image.rs, core/src/image/**, core/tests/integration/image.rs]
src_hash: 824e0b370998
---
PURPOSE: open photos and animations in the same window and mpv instance as videos, with rules of their own kept out of the video code.
ENTRY: core/src/image/sniff.rs `sniff(path) → Option<Sniffed>`; format.rs `ImageFormat`, `format_of_path`; orientation.rs `rotation`; playback.rs `load_options`, `has_timeline`. Called by `Shared::load_plan` / `load_file` / `on_preloaded` (core/src/engine/player/load.rs).
FLOW:
1. `load_plan`: path not an address and extension not a known video or audio one → `sniff` before the playback lock. `Some` → image plan (no Insta360, no split, no 360 detection); `None` → loads like any other file (MP4 named .gif plays as video, text named .jpg fails with an error).
2. `load_file` sends `loadfile` with `load_options`; `FileCtx::image` keeps `Sniffed`.
3. `on_preloaded`: `media_kind_from_tracks(tracks, sniffed)` → `MediaKind::Image`; ICO → `vid` = largest `demux-w`; no file preferences, resume, track choice.
4. `MediaInfo.image` = `ImageDetails`; `duration` = one pass when `has_timeline`, else 0; `video_rotation` from EXIF orientation.
DATA: `Sniffed { format, animated, frame_count, loop_count (0 = forever, n = passes), duration of one pass, orientation 1..=8 }`. Nothing is stored: `FileCtx::key` is None for images, so no resume, recent entry, rotation or speed is remembered.
CONTRACT: `ImageFormat`, `ImageDetails`, `MediaKind::Image`, `image_extensions` mirrored in macos/ffi. `MediaProfile::for_info` (features/media-formats) says what an image offers.
RULES:
- Content decides format; extension only for formats without signature (`ImageFormat::allows_extension_fallback`).
- Still: `image-display-duration=inf`, `keep-open=no`. With `keep-open=yes` a broken image fails without any event. A file that mpv takes for a picture from its name alone (empty, foreign content) gets the same options in `on_preloaded` (`STILL_OPTIONS`).
- Animation shorter than `TIMELINE_MIN_SECS` (10 s) or of unknown length, GIF/APNG/WebP: demuxer loops (`ignore_loop=0`), never `loop-file=inf`, which restarts thousands of times per second on short APNG and WebP. AVIF: `loop-file`, its demuxer has no loop.
- Longer animation: `loop-file` plus seekable cache, so time and duration stay those of one pass.
- Without timeline `PlaybackState` position and duration stay 0: mpv's grow over the loops.
- Finite animation rests on last frame; `on_end_of_file(Eof)` is not sent, or apps would open the next file.
- `speed=1` and `hwdec=no` are per-file options: the user's values return with the next video.
- mpv applies EXIF orientation itself: `video_rotation` serves window geometry only, never `video-rotate`.
- Casting an image is `CoreError::Unsupported`.
GOTCHAS:
- mpv's `image` track flag is no for animations and for one of the two tracks of animated AVIF ∴ sniffed result comes first.
- GIF data has no lengths to jump by: whole file is read, up to `MAX_GIF_BYTES`; past it duration and frame count are None.
- `BufReader::seek` drops its buffer: short skips go through `seek_rel`, which stays in the buffer.
- TGA has no size before decoding: `on_file_loaded` asks mpv.
- FFmpeg plays the GIF loop count as passes, browsers as repeats after the first; `loop_count` follows browsers.
CHANGE: new format mpv reads → `IMAGE_EXTENSIONS`, `ImageFormat`, `sniff`, macos/ffi mirror, decoder list test in core/tests/integration/playback.rs. Verify `cargo test -p lanterna-core image`.
SEE: features/media-formats, features/playback-engine, features/playlist, features/resume-recent, features/video-360
