---
type: Agent Card
title: Screenshots
description: Saving the current video frame as a PNG in Pictures/Lanterna: shared naming rule in core, per-platform command, folder and notice.
tags: [screenshot, core, platform]
status: active
source_kind: agent-written
timestamp: 2026-12-22T08:52:18+01:00
covers: [windows/src/video/screenshot.rs]
src_hash: 385a18a246dc
---
PURPOSE: let the user keep a still of the video (key, menu). One naming rule and one save command for all apps; each app only chooses the folder, the title and how it tells the result.
ENTRY: core `Player::screenshot(path)` (engine/player/transport.rs) → mpv `screenshot-to-file <path> video`; core `media::formats::screenshot_path`, `screenshot_name`, `screenshot_base` (features/media-formats). Windows: windows/src/video/screenshot.rs `App::screenshot`. macOS: macos/Sources/Lanterna/menus/MainMenu+Actions.swift `takeScreenshot`, `ScreenshotName` (platform/MediaFiles.swift), `PlayerController.screenshot(to:done:)` (app/PlayerController+Commands.swift). Linux: linux/src/input/commands/screenshot.rs `screenshot`, `screenshots_dir`; `Controller::screenshot` (app/controller/commands.rs).
FLOW:
1. Command: Ctrl+S or PrintScreen (Windows, Linux), ⇧⌘S (macOS menu item). Ignored while an audio file plays (no picture); the menu item is disabled without video.
2. The app builds the folder `Pictures/Lanterna` (Windows: known folder `FOLDERID_Pictures`; Linux: XDG pictures dir, else `~/Pictures`; macOS: `~/Pictures/Lanterna`) and a timestamp `yyyy-MM-dd HH-mm-ss` in local time.
3. `screenshot_path(dir, title, app_name, timestamp)` → `<title> <timestamp>.png`, or `<title> <timestamp> (2).png`, `(3)`... when the file exists or the name was handed out in the last 32 requests (the file appears only after the player writes it).
4. The save runs off the UI thread: Windows `Engine::run_notify`, Linux `Controller::screenshot` (creates the folder, then `Player::screenshot`), macOS `perform` on the player queue.  The folder is created before the core call (Windows and Linux inside the job, macOS before it).
5. Result → OSD: saved or failed (`ScreenshotSaved`/`ScreenshotFailed` keys; Linux `Update::Screenshot(bool)`).
DATA: title part cleaned by `screenshot_base`: characters `<>:"/\|?*` and control characters → `_`; leading/trailing dots and spaces removed; cut to 60 characters and 100 UTF-8 bytes; empty → app name.
CONTRACT: UniFFI `screenshot_file_name`, `screenshot_file_path` (macos/ffi/src/functions.rs) wrap the core helpers for Swift. PNG by extension; mpv's `video` flag saves the frame without subtitles or on-screen display.
RULES:
- Same name rule on every platform (Windows' forbidden set covers the other two); file names stay far below the 255-byte limit of APFS/ext4.
- mpv overwrites silently, so the core makes names unique; never build the name in the app.
- While the Windows 360 shader draws the view (`V360.active`, not `render_api`) the capture is mpv's `window` mode, the picture on screen at the window size (subtitles hidden for the capture, as in `video`); `video` would render the view at the merged source size (GoPro MAX 8192x1344: seconds to encode, a strip of the sphere). Flat videos and 360 set to Off use `video` at source size.
- `Player::screenshot` returns `Ok` only when the file holds bytes; otherwise it removes the file and returns an error (the apps show the failure notice), so an empty PNG is never left.
- No file is written for audio files or when no video is loaded.
- Per platform (what differs):
  - Title: Windows uses the window title (`self.title`), macOS `WindowTitle.make(mediaTitle:path:)`, Linux the file stem of the media path. The three can name the same shot differently.
  - Notice: Windows and Linux OSD with `Key`/i18n, macOS `Strings.screenshotSaved`/`screenshotFailed`.
  - macOS has no bare PrintScreen binding (⇧⌘S by design; Ctrl+S would read as Save).
GOTCHAS:
- 360 videos: on macOS and Linux the host draws the sphere in a second pass; the saved file comes from mpv's `video` capture, which does not include the host second pass: it is the flat picture, not the view on screen.
- The Windows folder lookup can fail (known folder missing): the app shows the failed notice without calling the core.
CHANGE: new naming or limits → `screenshot_base`/`screenshot_path` in core/src/media/formats.rs + tests/formats; new platform glue copies the Windows/Linux pattern (folder, timestamp, core path, run off UI thread, OSD). Verify: `cargo test -p lanterna-core formats`.
SEE: features/media-formats, features/playback-engine, features/menus, features/input-shortcuts, features/osd, features/audio-mode, features/video-360
