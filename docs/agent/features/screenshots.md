---
type: Agent Card
title: Screenshots
description: Saving the current picture as a PNG in Pictures/Lanterna: who draws it (mpv or the macOS/Linux host), shared naming rule in core, per-platform command, folder and notice.
tags: [screenshot, core, platform]
status: active
source_kind: agent-written
timestamp: 2026-12-24T17:13:24+01:00
covers: [windows/src/video/screenshot.rs, core/src/engine/player/still.rs, core/tests/integration/still.rs, macos/ffi/src/still.rs]
src_hash: 97e93ae2f0b9
---
PURPOSE: let the user keep a still of the video (key, menu). One naming rule and one save command for all apps; each app only chooses the folder, the title and how it tells the result.
ENTRY: core `Player::screenshot(path)` (engine/player/still.rs) → mpv `screenshot-to-file`, or `RenderHost::save_still` where the host draws; `Player::render_still` for that host; core `media::formats::screenshot_path`, `screenshot_name`, `screenshot_base` (features/media-formats). Windows: windows/src/video/screenshot.rs `App::screenshot`. macOS: macos/Sources/Lanterna/menus/MainMenu+Actions.swift `takeScreenshot`, `ScreenshotName` (platform/MediaFiles.swift), `PlayerController.screenshot(to:done:)` (app/PlayerController+Commands.swift). Linux: linux/src/input/commands/screenshot.rs `screenshot`, `screenshots_dir`; `Controller::screenshot` (app/controller/commands.rs). Stills drawn by the host: macos/Sources/Lanterna/video/GLRenderer+Still.swift, StillPicture.swift; linux/src/video/still.rs.
FLOW:
1. Command: Ctrl+S or PrintScreen (Windows, Linux), ⇧⌘S (macOS menu item). Ignored while an audio file plays (no picture); the menu item is disabled without video.
2. The app builds the folder `Pictures/Lanterna` (Windows: known folder `FOLDERID_Pictures`; Linux: XDG pictures dir, else `~/Pictures`; macOS: `~/Pictures/Lanterna`) and a timestamp `yyyy-MM-dd HH-mm-ss` in local time.
3. `screenshot_path(dir, title, app_name, timestamp)` → `<title> <timestamp>.png`, or `<title> <timestamp> (2).png`, `(3)`... when the file exists or the name was handed out in the last 32 requests (the file appears only after the player writes it).
4. The save runs off the UI thread: Windows `Engine::run_notify`, Linux `Controller::screenshot` (creates the folder, then `Player::screenshot`), macOS `perform` on the player queue.  The folder is created before the core call (Windows and Linux inside the job, macOS before it).
5. The core picks who draws (`Shared::capture`):
   - 360 view active (`V360.active`): Windows mpv's `window` capture; macOS and Linux (`render_api`) the host, `Still::View`, at the size of its surface.
   - macOS and Linux, a video with log colours on, a video or picture turned by 90/180/270 degrees (its own orientation and the user's, once): the host, `Still::Frame`, at `video-out-params/dw` x `dh` with the rotation applied.
   - Everything else: mpv's `video` capture at source size.
6. Host still: `save_still(still, path)` runs on the caller's thread and posts to the GL (main) thread, which draws into a framebuffer of its own with `render_still` (plus the sphere pass for a view), reads the pixels back and redraws its surface; the PNG is encoded on the caller's thread.
7. Result → OSD: saved or failed (`ScreenshotSaved`/`ScreenshotFailed` keys; Linux `Update::Screenshot(bool)`).
DATA: title part cleaned by `screenshot_base`: characters `<>:"/\|?*` and control characters → `_`; leading/trailing dots and spaces removed; cut to 60 characters and 100 UTF-8 bytes; empty → app name.
CONTRACT: UniFFI `screenshot_file_name`, `screenshot_file_path` (macos/ffi/src/functions.rs) wrap the core helpers for Swift. PNG by extension; mpv's `video` flag saves the frame without subtitles or on-screen display. UniFFI `Still`, `Player::render_still`, `RenderHost::save_still`, `texture_size` (macos/ffi/src/still.rs, listener.rs) mirror the core.
RULES:
- While the photo editor is open the picture is drawn by core at full size with the adjustments shown, not captured from mpv (`Shared::edited_still`, features/photo-edit-session).
- Same name rule on every platform (Windows' forbidden set covers the other two); file names stay far below the 255-byte limit of APFS/ext4.
- mpv overwrites silently, so the core makes names unique; never build the name in the app.
- A 360 view is saved as seen, at the window size: `video` would render it at the merged source size (GoPro MAX 8192x1344: seconds to encode, a strip of the sphere). Flat videos and 360 set to Off are saved at source size.
- `render_still` changes mpv options only for its own draw and puts them back when it returns, also on an error (`Held`): subtitles (first and second) off, `target-*` and `dither-depth` auto (an HDR output never reaches the file), and for a frame `FORCED_OPTIONS` (no zoom, pan, crop). It ends before the GL thread draws the window again. The Windows `window` capture hides subtitles for as long as it takes and does not put back one that was set meanwhile.
- `render_still` has a second thread change and restore the options while the GL thread takes mpv's frames (`GlRenderContext::take_frame`, no draw): mpv answers such a change only after its video thread, which may wait up to 200 ms per option for the GL thread. The test of a playing video counts in mpv's log how often that wait was given up (none allowed), not the time: a still waits for some frames of the video and takes 80 to 350 ms by the state of the machine. A frame gets a small draw first, because mpv reads the place options again only when the target size changes.
- Whoever sets one of these options (`still::is_still_option`) holds `Shared::still_options`, or the value would be lost or the temporary one kept: subtitle visibility, fill screen, the zoom of a picture, entering and leaving 360, `set_mpv_property`. It is a leaf lock, and never held while a PNG is written (mpv's command returns only then, up to some seconds for a very large picture).
- A capture first waits (2 s at most, `wait_for_log_colors`) until mpv puts out the picture with the log colours that are set (transfer curve and primaries both). A view or frame without `video-out-params/dw` (no picture yet) is an error.
- A host stops waiting when its renderer is detached (quit), and after 10 s; a file opened meanwhile makes the capture fail.
- `Player::screenshot` returns `Ok` only when the file holds bytes; otherwise it removes the file and returns an error (the apps show the failure notice), so an empty PNG is never left.
- No file is written for audio files or when no video is loaded.
- Per platform (what differs):
  - Title: Windows uses the window title (`self.title`), macOS `WindowTitle.make(mediaTitle:path:)`, Linux `window::media_title` of the loaded `MediaInfo`, kept in `media_title` (an LRV original that takes over keeps the preview request's title). All three use the metadata title, else the file's display name.
  - Notice: Windows and Linux OSD with `Key`/i18n, macOS `Strings.screenshotSaved`/`screenshotFailed`.
  - macOS has no bare PrintScreen binding (⇧⌘S by design; Ctrl+S would read as Save).
- A photo shown in HDR is captured as its SDR picture: `save_picture` holds `show_original_for_capture` for the time of the capture.
GOTCHAS:
- mpv's `video` capture under the render API is made from the decoded frame in software: no hook shader, no sphere, no rotation. mpv on Windows (`gpu-next`) saves the turned picture.
- A still of a picture file: its zoom and pan are held as numbers (as text mpv rounds them, and the picture on screen moved by a pixel); mpv reports a still's size as `osd-dimensions`, so the picture's viewport comes from the last ordinary `render_frame` (`Shared::surface`, set before the draw because the report can come during it); a slideshow can change files in the middle, so `on_preloaded` clears the place after a still (`clear_place_after_still`).
- Host stills are 8-bit PNGs; mpv writes 16 bits for a source of more than 8 (or of a format `is_eight_bits` does not know), 8 otherwise. `gpu-next` alone would give 16 bits and alpha to everything ∴ `set_png_depth` before each capture. With `PNG_COMPRESSION` 1 (mpv's own is 7) a 12 MP photo takes about 0.6 s instead of 6 to 14, for a file a tenth to a third larger than at 7 (still half of the one with 16 bits).
- Linux: GTK sets the GL viewport only when the area is resized and the redraw reads its size from it, so `offscreen` puts the viewport back. macOS: the sphere pass's texture is marked empty after a still, or the layer would show it without subtitles.
- A host still larger than `GL_MAX_TEXTURE_SIZE` is shrunk in proportion.
- The Windows folder lookup can fail (known folder missing): the app shows the failed notice without calling the core.
- `Player::screenshot` and `render_still` return `Unsupported` while a 3D model is open.
CHANGE: new naming or limits → `screenshot_base`/`screenshot_path` in core/src/media/formats.rs + tests/formats; new platform glue copies the Windows/Linux pattern (folder, timestamp, core path, run off UI thread, OSD). New kind of picture only the renderer draws → `Shared::capture`. Verify: `cargo test -p lanterna-core formats`, `cargo test -p lanterna-core --test integration still:: -- --test-threads=1` (macOS, offscreen OpenGL), `swift test --filter StillTests`.
SEE: features/media-formats, features/playback-engine, features/menus, features/input-shortcuts, features/osd, features/audio-mode, features/video-360, features/log-video, integrations/libmpv-render, features/hdr-photos
