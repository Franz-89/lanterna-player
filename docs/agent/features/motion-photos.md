---
type: Agent Card
title: Motion photos and Live Photos
description: The short clip of a photo (Google, Samsung, HEIF, iPhone) - how it is found, how it plays once in place of the picture, how folder stepping skips the .mov of a Live Photo, button, key L and menu entry.
tags: [core, windows, macos, linux, image, playback, playlist]
status: active
source_kind: agent-written
timestamp: 2026-12-25T19:35:37+01:00
covers: [core/src/image/motion.rs, core/src/image/motion/**, core/src/common/xmp.rs, core/src/engine/player/motion.rs, core/src/engine/player/clip_steps.rs, core/tests/integration/motion.rs]
src_hash: 6c0b1a5f9f52
---
PURPOSE: play the clip that a phone stores with a photo, once and with sound, then show the photo again as it was.
ENTRY: `find_motion(path, &ImageMeta)` (core/src/image/motion.rs; `find_motion_in` takes the format found by content, for what a copy loses); `Player::toggle_motion`, `play_motion`, `stop_motion`, `motion_available` (engine/player/motion.rs); `Shared::step_playlist` (engine/player/clip_steps.rs).
- Apps: command `ToggleMotion`; Windows `App::toggle_motion` and `motion_offered` (windows/src/image_mode/view.rs); macOS and Linux beside their other picture commands (features/image-mode).
FLOW:
1. Load of a JPEG, HEIF or AVIF: the detection worker (`detect_file`, engine/player.rs) reads the metadata once for the panorama (features/video-360) and for the clip. `on_loaded` stores `FileCtx.motion` and says `ImageDetails.motion`.
2. Toggle → `start_motion`: file-local `keep-open=yes`, `video-add <url> select` adds all the tracks of the clip to the loaded file, `aid` = its audio. Url: `slice://start-end@path`, or the `.mov`. A second play selects the same tracks from 0.
3. `eof-reached` (`motion_event`), toggle, another file or a 360 view → `stop_motion_locked`: picture track, `aid`, pause, clock at 0, then `keep-open` as it was, once the clock is back at the start. Events of the clip that reach the event thread after it stopped (stopped soon after the start, or started again at once) are dropped when their value is not mpv's current one.
DATA: `MotionSource::Embedded { offset, len } | Sidecar(PathBuf)`; `PlaybackState.motion` (playing now); `FileCtx.motion_play`, `motion_tracks`, `rendering_waiting`.
- Google: XMP `Container:Directory` lengths, or `MicroVideoOffset`, both counted from the end of the file. HEIF/AVIF: top-level `mpvd` box. Samsung JPEG: `MotionPhoto_Data` in the `SEFH` trailer. iPhone: MakerNote tag 0x0011 (image/meta/apple.rs) equal to `com.apple.quicktime.content.identifier` of the `.mov` with the same name.
RULES:
- A clip is believed only when it lies inside the file and starts with an `ftyp` box; a `.mov` only when the identifiers match, never by name alone.
- The mirror of a mirrored photo and the turn of one in tiles are taken off while its clip plays (`flip_rows`, `swap_turn`, features/image-formats).
- While the clip plays apps hear only `PlaybackState.motion`: no end, pause, track, size or restart (`motion_event`, `ImageViewCtrl::motion_active`, `visible_tracks`).
- Zoom, pan and the user's rotation stay: mpv applies them to the clip relative to its own size and rotation.
- A better rendering that is ready while the clip plays waits for the picture (`swap_in`, features/image-formats).
- While a TV holds the player back (`Player::set_waiting`, features/cast-session) the clip starts paused and the picture comes back paused: it never sounds over a TV that is not silent yet.
- Next, previous, slideshow and automatic advance skip the `.mov` of a photo in the playlist. The playlist panel lists it, and opening it plays it as a video. Verdicts live in `FolderPlaylist` (`remembered_clip`).
- Offered for still pictures from local files, not in a 360 view. Bar button (before Slideshow) and context menu entry exist only then, the item of the macOS menu bar is disabled; key L does nothing otherwise. The entry's label says what it does now, so it carries no check.
- Sleep guard: apps pass `PlaybackState::picture_in_motion()` as `slideshow` to `keep_awake`.
GOTCHAS:
- With `keep-open=no` the end of the clip ends the file and the playlist goes on: it goes back to `no` only after `eof-reached` is false again.
- The picture's track is not always 1: a rendering may have replaced it.
- Lengths in XMP are wrong in files edited by programs that do not know them: then there is no clip.
CHANGE: another maker → a finder in core/src/image/motion/ that returns `(offset, len)`, called in `find`, with a builder in motion/tests.rs. Verify `cargo test -p lanterna-core --test integration motion`.
SEE: features/image-mode, features/image-formats, features/image-info, features/playlist, features/video-360, features/input-shortcuts, features/photo-rotation
