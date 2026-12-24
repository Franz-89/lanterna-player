---
type: Agent Card
title: Image mode in the apps
description: What the window does while a photo or an animation is open - image bar, zoom and pan with wheel, drag and keys, rotation, slideshow control, window size, keep-awake rule.
tags: [windows, macos, linux, image, ui, input]
status: active
source_kind: agent-written
timestamp: 2026-12-23T14:07:31+01:00
covers: [macos/ffi/src/image_rules.rs, macos/ffi/src/image_rules/**, windows/src/image_mode.rs, windows/src/image_mode/**, macos/Sources/Lanterna/image_mode/**, macos/Tests/LanternaTests/image_mode/**, linux/src/image_mode.rs, linux/src/image_mode/**]
src_hash: d2bea057dca5
---
PURPOSE: give photos their own controls in the same window, with the code beside the video code and every zoom, timing and stepping rule left in core (features/image-formats).
ENTRY: Windows `App::sync_bar_set` (windows/src/image_mode/mode.rs), called on load and close; gestures and commands in image_mode/view.rs; the bar switch is `Ui::set_layout` (audio_mode/ui_audio.rs), which takes `BarMode::of(profile.bar, framed)`.
- macOS `ControlsController+Image.swift` (commands, `keyScope`; the picture bar comes from `profile.bar` through `ControlsView.setLayout`), `ImageRules.swift` (pixel conversion and the points of a notch; factors, message and actual-size step come from `macos/ffi/src/image_rules.rs`, the window rule from `window_fit.rs`), `PlayerController+Image.swift` (core calls); gestures in input/InputController.swift.
- Linux `Inner::sync_bar_set` / `bar_set` (the bar set of the open file's profile; a file without Picture-in-Picture ends it) and commands in linux/src/image_mode/ui.rs, the zoom, message, rotation and actual-size rules are core's (`core/src/image/steps.rs`); window rule `Sizing::begin_file(profile)`/`load` (linux/src/window/sizing.rs; a picture after a picture is `image_pipeline` twice). Zoom and pan read `zoom_pan`; the info panel, the motion command and the rotation memory read `image_pipeline`; the 360 keys of a picture read `keys == Image`.
FLOW:
1. `on_loaded` → `set_layout(profile.layout)` → `sync_bar_set`: a profile without PiP leaves PiP, the bar becomes `BarMode::Picture` for the Picture set (`Timeline` or `Compact` otherwise). Windows asks `image_pipeline` for the motion command, the information panel and the rotation refit, `keys == Image` for the 360 view keys, `zoom_pan` only for zoom and pan.
2. Wheel, drag, key, bar button or menu → `App::zoom_image*`, `image_pan_move`, `toggle_image_actual_size`, `rotate_image_step`, `toggle_slideshow` → `Player` → OSD from `image_view()` → `sync_bar`.
3. `PlaybackState::slideshow` changes → OSD started/stopped, button state, sleep guard.
CONTRACT: bar (`BarMode::Picture` of core `controls::bar_layout`): Previous, Next, PlayPause (animations), Elapsed + Seek + Total (timeline only), Zoom, Rotate, Edit (still pictures of a file, features/photo-edit-panel), Motion (only with a clip, features/motion-photos), Slideshow, Info, Settings, Fullscreen. Without timeline bar is as wide as its content. Hiding order when narrow: Total, Elapsed, Info, Motion, Rotate, Zoom, Previous with Next.
- Keys (`KeyScope::Image`; Ctrl is Command on macOS): Left/Right previous/next, Space slideshow, Z fit/actual size, +/- (also with Ctrl) zoom 1.25, Ctrl+0 fit, R / Shift+R rotate, E editor (features/photo-edit-panel), I information panel (features/image-info), L motion clip. K, comma, period and Shift+arrows act on animations.
- Wheel 1.2 per notch at pointer (`core/src/image/steps.rs`, covered by features/image-formats: `key_zoom_factor`, `wheel_zoom_factor`, `zoom_percent`, `rotation_after`, `actual_size_step` with the 0.005 tolerance; Swift gets them as `imageKeyZoomFactor` etc.). The menu's Actual size goes to 1:1 and stays there (`ActualSizeStep`) on all three apps. Drag moves an enlarged picture, else the window. Double click = fullscreen.
RULES:
- `KeyScope` (core/src/media/profile.rs): `Any`, `Timed` (video, audio, nothing open), `Image` (`profile.keys` of a picture, flat or 360; `KeyScope::for_state` returns it while a file is open). One key may appear once per scope.
- Gates read `MediaProfile` fields. No code outside formats.rs, profile.rs and the detector names `MediaKind::Image`: the engine asks `image_pipeline`, the apps `layout`, `bar` and `keys` (features/media-formats).
- Window size follows the picture when it is opened from empty window, video or audio; from image to image, and on rotation, it stays. The one rule is `core::common::window_fit::should_fit_window` (Windows, `Sizing` on Linux, `AppDelegate` on macOS): after audio the window is always sized, even Custom shaped by the user; a Custom window the user shaped otherwise keeps its size.
- `keep_awake` (core profile.rs, `display_awake` tells display or system hold): still photo lets display and PC sleep; slideshow, playing animation or motion clip holds the display as a video does.
- A photo shown as 360 keeps its keys; wheel, drag and zoom act on the view (features/video-360). The bar's Zoom and Rotate are off there.
- Photo with a gain map: the app tells core its screen (`sync_hdr_screen`, windows/src/image_mode/hdr.rs; `syncHdrScreen` on macOS), features/hdr-photos.
GOTCHAS:
- Cursor and pan units are physical pixels of the video container from its top left, not DIP or points. macOS window coordinates have y upwards: flip points and moves.
- Core keeps no preferences for a picture, so `file_preferences().rotation` is always empty there: apps compare a new rotation with the one they hold, else turning back to 0 is refused.
- High-resolution wheels and touchpads send parts of a notch: factor is `1.2^notches` (Windows `delta/120`, macOS 24 points), not a step count. Pinch zooms at the pointer on macOS and Linux.
CHANGE: new image command → core `Command` and a row of `ROWS` with scope `Image` (features/input-shortcuts), `execute`, menu; keep rule in core. Do it in all three apps. Verify `cargo test -p lanterna`; CI builds and tests macOS and Linux.
SEE: features/image-formats, features/controls-bottom-bar, features/input-shortcuts, features/window-management, features/audio-mode, features/hdr-photos, features/photo-rotation
