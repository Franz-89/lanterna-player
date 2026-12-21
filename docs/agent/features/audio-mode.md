---
type: Agent Card
title: Audio mode
description: The compact player window an audio file gets: cover art, title and artist lines, remembered width, and which video features switch off.
tags: [audio, window, cover-art]
status: active
source_kind: agent-written
timestamp: 2026-12-21T23:20:55+01:00
covers: [windows/src/audio_mode.rs, windows/src/audio_mode/**, macos/Sources/Lanterna/audio_mode/**, macos/Tests/LanternaTests/audio_mode/**, linux/src/audio_mode.rs, linux/src/audio_mode/**]
src_hash: 50749edd508d
---
PURPOSE: playing music should not leave a big black video window. When the loaded file has no picture, the window shrinks to a small player: cover on the left, title and "artist · album" on the right, the control bar beside or below. In fullscreen it shows a large centred cover with the text below. There is no visualiser: the picture is only the cover, or the app's lantern when the file has none.
ENTRY: Windows windows/src/audio_mode/mode.rs `App::set_audio_mode`, `request_cover`, `on_cover_ready`, `clear_cover`; frame.rs `set_audio_mode`, `fit_to_audio`, `load_audio_width`, `save_audio_width`; layout.rs `Layout::new`; ui_audio.rs. macOS macos/Sources/Lanterna/audio_mode/PlayerWindow+Audio.swift `setAudio`, AudioView.swift, AudioGeometry.swift `AudioWidthStore`. Linux linux/src/audio_mode/ui.rs `sync_media_kind`, `enter_audio`, `leave_audio`, `request_cover`, `on_cover`; linux/src/audio_mode.rs (window sizing, width file).
FLOW:
1. Kind: the core decides when a file loads: `MediaInfo.kind` = Video if any video track is not cover art, else Audio (`media_kind_from_tracks`); extension is only a first guess so the window can open compact early (a `.ogg`/`.mka` may hold video; Linux `leave_audio` handles the correction).
2. Enter audio: leave Picture-in-Picture, cancel hover/tooltip/click/glyph state, hide the video surface (Windows hides the container window), give the window the compact size and the remembered width; video-only features go off through the `MediaProfile` of the file (features/media-formats), not through the audio flag, which only means "this window has the compact audio layout".
3. Cover: ask for the cover off the UI thread (Windows `ThumbRequest::Cover`, macOS `CoverArtLoader`, Linux `ThumbWorker` with `cover: true`) → core thumbnail generator `cover_art` (Swift `coverArt`): embedded picture, else `cover|folder|front|albumart` image in the folder (features/thumbnails). The result is dropped when another file is open by then or the window is out of audio mode.
4. Leave audio (next file is video, or nothing): restore the video window geometry saved on entry and the video surface; Windows `sync_audio_layout`.
5. Resize: width is user-changeable, height fixed (`AUDIO_CLIENT_H` 160). All three platforms default to 660 with a 432 minimum (Windows DIP; `AUDIO_WINDOW_DEFAULT_W`, `AUDIO_WINDOW_MIN_W` in linux/src/theme.rs; macOS `Theme.audioWindowDefaultW`/`audioWindowMinW`). The chosen width is saved to a file named `audio-width` (plain number) next to the settings: Windows writes through the core's `write_atomic`, Linux and macOS through a temporary file renamed over it; read once when the first audio file opens.
DATA: constants shared from shared/theme (pinned by shared/build/theme_pins.rs): `AUDIO_CLIENT_W` 440, `AUDIO_CLIENT_H` 160, `AUDIO_MIN_W` 360, `AUDIO_PAD` 16, `AUDIO_BAR_H` 66, `AUDIO_COVER_RADIUS` 10, `AUDIO_COVER_FRACTION` 0.40 (fullscreen cover = 40% of the shorter side). Compact cover side = client height − 2×pad. Windows `AUDIO_WINDOW_DEFAULT_W` / `AUDIO_WINDOW_MIN_W` are sized for the single-row controls beside the cover. `BarMode::Audio` uses the layout (`Previous · PlayPause · Next · Mute`/collapsible `Volume` · `Elapsed` · `Seek` · `Total`, optional `Cast`, same hiding rules, no video-only buttons).
CONTRACT: core `MediaInfo{kind, artist, album, title}` and the cover generator; strings `audio_details(artist, album)` per app (features/i18n); media session cover for OS integrations (Windows `sync_smtc_cover`, macOS Now Playing: features/media-session).
RULES:
- Mode is chosen once per loaded file, never from the extension alone.
- Compact frame is not applied while the window is fullscreen or zoomed (macOS waits until it ends; Windows `audio_size_pending`, Linux `audio_compact`); the video window's own frame is kept and given back.
- The width file stores a normal compact window's whole-number width. The reader accepts values ≥ `AUDIO_MIN_W` (360). Windows clamps remembered widths to its own minimum when fitting the frame.
- Window keeps its top-left position when it shrinks and is pushed back inside the visible screen area.
- The audio view takes no pointer events; clicks and drags go to the window as in video mode.
- Per platform:
  - Windows: custom compositor draws cover/text (`ui_audio.rs`); the same geometry feeds UI Automation (`layout.rs`); `AUDIO_FRAMED` flag keeps audio resize rules while the placement is restored; outer size computed from client size and DPI (`audio_outer_size`).
  - macOS: window content area 660×160 pt under a title bar (`AudioGeometry`); `AudioView` is a layer view; `CoverArtLoader` decodes ≤ 1600 px.
  - Linux: libadwaita header bar counts in the height (`header_height`, `HEADER_MIN_H` 47); `pip_into_audio` and `hold_audio_size` cover PiP transitions and size locks.
GOTCHAS:
- Audio files with a cover embedded as a video track have `albumart` set; if that flag were missed the file would open as video.
- Size changes can wait for fullscreen or zoom to end (pending flags): check them before adding size logic.
- The lantern fallback is the app's own artwork, not a generated picture.
CHANGE: layout numbers → shared/theme (and its pins test) then each app's geometry; new cover source → core thumbnails `coverArt`, not the apps. Verify: `swift test --filter AudioWindowTests`; `cargo test -p lanterna-linux audio_mode`; Windows `cargo test -p lanterna audio_mode`.
SEE: features/media-formats, features/playback-engine, features/thumbnails, features/window-management, features/pip, features/controls-bottom-bar, features/media-session, features/video-render-macos, features/screenshots
