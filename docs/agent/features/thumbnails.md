---
type: Agent Card
title: Seek thumbnails
description: Seek-bar preview thumbnails and audio cover art made by a second headless mpv, plus the CPU still of a 3D model, cached as JPEG per file, with cache pruning.
tags: [thumbnails, cache, controls]
status: active
source_kind: agent-written
timestamp: 2026-12-22T19:50:29+01:00
covers: [core/src/common/file_cache.rs, core/src/common/file_cache/**, core/src/media/thumbnails.rs, core/src/media/thumbnails/**, macos/ffi/src/thumbnail.rs, windows/src/controls/thumb.rs, linux/src/controls/thumb/**, linux/src/controls/thumb.rs]
src_hash: cdc7d2c9a4ee
---
PURPOSE: hovering the seek bar shows the frame at that time; the start screen's "Continue watching" rows, the audio window and OS now-playing artwork show a picture of the file (for a 3D model, the default view drawn by core's CPU renderer). One generator in core serves every app, so frames are cached on disk and reused across sessions.
ENTRY: `ThumbnailGenerator::{new, thumbnail_at, cover_art, shutdown}` (`core/src/media/thumbnails.rs`); macOS FFI object of the same name (`macos/ffi/src/thumbnail.rs`); app workers `ThumbWorker` in `windows/src/controls/thumb.rs` and `linux/src/controls/thumb.rs`; Mac callers `macos/Sources/Lanterna/controls/SeekPreview.swift` (+ `ThumbnailLoader.swift`), `empty_state/RecentThumbnails.swift`, `video/ArtworkGenerator.swift`.
FLOW:
1. `new(lib, cache_dir)`: starts the worker thread `lanterna-thumbs` only. The headless mpv (`vo=image`, JPEG quality 80, `vf=scale=320:-2`, `frames=1`, `hr-seek=no`, `ao=null`, `hwdec=no`) and its scratch folder `<cache>/.work-<pid>-<n>` are made by the worker at the first job that needs mpv (`Engine::mpv`); a failure is remembered and every mpv job returns it (missing image VO → `CoreError::Unsupported`), `new` never fails for it. A generator that only serves models never starts mpv.
2. The worker first runs `cache::tidy(cache_dir)` (before any job), then loops over jobs.
3. `thumbnail_at(path, secs)`: invalid or negative time → error; a 3D model file (`formats::is_model_file`, local) takes the model path (step 8) and ignores the time; time floored to a bucket of `BUCKET_SECS` = 5 s on the playback timeline. `Recording::part_at` converts a joined recording's bucket to its on-disk primary part and local seek time. Output `<cache>/<source file_key or address hash>/<local time><version tag>.jpg`; an existing file is returned without a job.
4. A job plays one frame (`loadfile … start=<local time>`), applying the camera filter to the selected part. The VO writes a JPEG into the work dir (highest-numbered file wins), which is moved to the cache name. Wait limits: job 15 s, caller 30 s.
5. A new request for the same file cancels older queued ones (`CoreError::Cancelled`). Windows keeps the latest local request and one latest phone request in the same worker.
6. `cover_art(path)`: embedded cover, else sibling `cover|folder|front|albumart` + `.jpg/.jpeg/.png`; cached as `cover.jpg`; `None` for video and for audio without cover; a file whose profile `artwork` is not `Cover` goes to the video path.
7. Insta360/DJI files get a front-lens 16:9 crop filter (`thumbnail_version_tag`: `-i360v1`, `-osvv3` for `.osv`) so pictures made by older filters are not served; bump the tag whenever the filter changes.
8. A model picture (`produce_model`, same worker, one file at a time, no mpv job): refused above `MAX_MODEL_BYTES` (300 MB, `Unsupported`), `model3d::load`, `model3d::render_still` at 320 x 180 (the default view; features/model3d-view), JPEG quality 80, written beside its name and renamed. Cache name `<file_key>/model-m3dv1.jpg` (`MODEL_FILE`; bump the tag when the renderer's look changes); `file_key` holds size and mtime, so a changed file gets a new folder. Cancellation: queued older requests of a path are `Cancelled` as for video, and `stop` is checked between size check, load and encode (the load itself is not interrupted). A panic in a loader or the renderer is caught and returned as `InvalidModel`. `cover_art` of a model is `None`.
DATA: cache folder per platform: Windows `%LOCALAPPDATA%\Lanterna\thumbnails` (data dir fallback), macOS `~/Library/Caches/Lanterna/thumbnails`, Linux `<data dir>/thumbnails`. One folder per media file named by `file_key` (16 hex digits), plus `.work-*` scratch folders.
CONTRACT: apps decode the JPEG themselves: Windows WIC → premultiplied BGRA for Direct2D; Linux GDK pixbuf → BGRA (covers shrunk while decoding, cut to central square); macOS ImageIO `CGImage`. `ThumbResult` frames carry the requested `secs`.
RULES:
- GoPro MAX `.360` thumbnails show a 960x540 crop of the front face centre of track 1 scaled to 320 wide (`gopro_filter`, `vid=1`); the per-file filter memo is keyed by path and `file_key`, so a file replaced in place is re-read; the cache version tag is `-maxv1`.
- `thumbnail_at` resolves the split recording (GoPro, DJI, Insta360 chapters) of a file once and reuses it for 10 s (also when it belongs to none; a time past the last known part looks again), so hovering the seek bar lists the folder once, not per request.
- Cache pruning (`file_cache::prune` in core/src/common, shared with converted pictures; run by `tidy` at generator start): per-file folders older than `MAX_FOLDER_AGE` (90 days since the newest file change) go, then oldest first until the total is ≤ `MAX_CACHE_BYTES` (500 MB, about 25 000 thumbnails). Only folders whose name is a 16-hex `file_key` are touched; nothing else in the folder is ever deleted.
- Scratch folders of dead processes are removed (`sweep_stale_work`): on unix by asking whether the pid runs, elsewhere when untouched for 7 days. The folder of a running process (this one included) stays.
- A generator is created lazily on the first request (Linux: a session that never hovers the bar pays nothing; Mac recent rows drop theirs when a file starts playing).
- Network seek thumbnails require a finite, fully seekable and non-adaptive source. The thumbnail mpv uses the same address load options and 15 s network I/O timeout as the main player. Address jobs disable nested references so no playlist expansion can leave events queued for the next job. Windows skips recent-row thumbnails and audio cover requests for addresses.
- Windows seek, cover and recent-row requests share the latest local work slot.
- macOS `ThumbnailService` (macos/Sources/Lanterna/video/ThumbnailService.swift) owns the app's generators: `.seekPreview` (seek-bar hover, kept for the run so a hover never waits for a libmpv start or behind another job) and `.background` (Now Playing artwork and covers, phone-remote picture, "Continue watching" rows; created on first use, shut down after 30 s without a request). Both use one cache folder and are shut down in `AppDelegate.shutdownPlayer`, which does not wait for a thumbnail being made; a closed or unavailable service is never remembered as "no thumbnail" for a file.
- Windows phone remote uses the same generator and cache at 10% of duration or asks for the audio cover. The worker sends bounded image bytes to the session matching the load revision, with local preview requests taking priority.
- Seek previews are keyframe-accurate (`hr-seek=no`), 0.15-0.5 s each.
GOTCHAS:
- Seek previews come from a headless mpv without the log colour hook: a log recording converted in the player still shows unconverted previews (features/log-video).
- The second mpv shares the loaded libmpv (dlopen is reference counted); `shutdown` is idempotent.
- Each caller using its own generator on the same cache dir is safe: file names are per bucket and moves are atomic renames; scratch dirs are per instance.
- A late end-of-file or frame of an abandoned file must not leak into the next job: the worker stops the file and waits up to 2 s for its `EndFile`.
- `linux/src/controls/thumb.rs`: after the generator failed to start the worker answers nothing and does not load libmpv again (`unavailable()`).
- `linux/src/controls/thumb.rs` also holds the `Latest<T>` slot and a 48-texture LRU (`ThumbCache`) keyed by bucket.
- `ThumbWorker::request_remote` makes the frame or cover the phone remote shows; the newest request wins and the core drops it if the file or the session changed (`RemoteThumbnail::is_current`).
- A 3D model's profile has `Artwork::Frame`: recent rows (all apps), MPRIS art, Now Playing and the phone remote ask `thumbnail_at(path, 0)` like for a video and get the CPU still; its seek preview stays off (`seek_preview` false).
CHANGE: new mpv option or filter → `ThumbnailGenerator::new` / worker; cache limits → `cache.rs` constants and `cache/tests.rs`; new consumer → own generator + decode on a background thread. Verify `cargo test -p lanterna-core media::thumbnails` (integration needs libmpv).
SEE: features/network-playback, features/controls-bottom-bar, features/empty-state, features/audio-mode, features/media-session, features/camera-formats, integrations/libmpv-api
