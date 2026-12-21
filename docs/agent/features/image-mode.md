---
type: Agent Card
title: Image mode in the apps
description: What the window does while a photo or an animation is open - image bar, zoom and pan with wheel, drag and keys, rotation, slideshow control, window size, keep-awake rule.
tags: [windows, macos, linux, image, ui, input]
status: active
source_kind: agent-written
timestamp: 2026-12-22T00:45:09+01:00
covers: [windows/src/image_mode.rs, windows/src/image_mode/**, macos/Sources/Lanterna/image_mode/**, macos/Tests/LanternaTests/image_mode/**, linux/src/image_mode.rs, linux/src/image_mode/**]
src_hash: 2c6dd8d5e439
---
PURPOSE: give photos their own controls in the same window, with the code beside the video code and every zoom, timing and stepping rule left in core (features/image-formats).
ENTRY: Windows `App::set_image_mode` (windows/src/image_mode/mode.rs), called on load and close; gestures and commands in image_mode/view.rs; bar switch `Ui::set_image_mode` in image_mode/ui_image.rs.
- macOS `ControlsController+Image.swift` (commands, `keyScope`), `ImageRules.swift` (factors, pixel conversion, window rule), `PlayerController+Image.swift` (core calls); gestures in input/InputController.swift.
- Linux `Inner::set_image_mode` and commands in linux/src/image_mode/ui.rs, pure rules in linux/src/image_mode.rs; window rule `Sizing::begin_file` (linux/src/window/sizing.rs).
FLOW:
1. `on_loaded` → `set_audio_mode` → `set_image_mode(kind == Image)`: leaves PiP, `WindowState::image`, bar to `BarMode::Image` or `Full`.
2. Wheel, drag, key, bar button or menu → `App::zoom_image*`, `image_pan_move`, `toggle_image_actual_size`, `rotate_image_step`, `toggle_slideshow` → `Player` → OSD from `image_view()` → `sync_bar`.
3. `PlaybackState::slideshow` changes → OSD started/stopped, button state, sleep guard.
CONTRACT: bar (`compute_image_layout` in windows/src/controls/bottom_bar.rs, `BarLayout.imageLayout` on macOS, linux/src/controls/layout.rs): Previous, Next, PlayPause (animations), Elapsed + Seek + Total (timeline only), Zoom, Rotate, Slideshow, Settings, Fullscreen. Without timeline bar is as wide as its content. Hiding order when narrow: Total, Elapsed, Rotate, Zoom, Previous with Next.
- Keys (`KeyScope::Image`; Ctrl is Command on macOS): Left/Right previous/next, Space slideshow, Z fit/actual size, +/- (also with Ctrl) zoom 1.25, Ctrl+0 fit, R / Shift+R rotate. K, comma, period and Shift+arrows act on animations.
- Wheel 1.2 per notch at pointer. Drag moves an enlarged picture, else the window. Double click = fullscreen.
RULES:
- `KeyScope` (core/src/media/profile.rs): `Any`, `Timed` (video, audio, 360 view, nothing open), `Image` (`zoom_pan` and no 360 view). One key may appear once per scope.
- Gates read `MediaProfile` fields. `MediaKind::Image` is read only where image mode starts and ends.
- Window size follows the picture when it is opened from empty window, video or audio (`should_fit_window`); from image to image, and on rotation, it stays.
- `keep_awake` (core profile.rs): still photo lets display and PC sleep; slideshow or playing animation holds the display as a video does.
- A photo shown as 360 behaves as a 360 video.
GOTCHAS:
- Cursor and pan units are physical pixels of the video container from its top left, not DIP or points. macOS window coordinates have y upwards: flip points and moves.
- Core keeps no preferences for a picture, so `file_preferences().rotation` is always empty there: apps compare a new rotation with the one they hold, else turning back to 0 is refused.
- High-resolution wheels and touchpads send parts of a notch: factor is `1.2^notches` (Windows `delta/120`, macOS 24 points), not a step count. Pinch zooms at the pointer on macOS and Linux.
CHANGE: new image command → `Command`, row in `BINDINGS` with scope, `execute`, menu, shortcuts panel; keep rule in core. Do it in all three apps. Verify `cargo test -p lanterna`; CI builds and tests macOS and Linux.
SEE: features/image-formats, features/controls-bottom-bar, features/input-shortcuts, features/window-management, features/audio-mode
