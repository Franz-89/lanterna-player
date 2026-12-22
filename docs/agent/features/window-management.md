---
type: Agent Card
title: Window management
description: How the main window is sized for a video, placed, put in fullscreen, remembered between runs and restored, per platform, on top of the shared rules in core.
tags: [window, geometry, fullscreen, settings]
status: active
source_kind: agent-written
timestamp: 2026-12-22T18:40:44+01:00
covers: [core/src/common/window_fit.rs, core/src/common/window_fit/**, macos/ffi/src/window_fit.rs, core/src/common/window_geometry.rs, core/src/common/window_geometry/**, macos/ffi/src/window_rules.rs, windows/src/window/**, windows/src/window.rs, macos/Sources/Lanterna/window/**, macos/Tests/LanternaTests/window/**, linux/src/window/**, linux/src/window.rs]
src_hash: 327d463d6fa9
---
PURPOSE: one window per app that opens at a sensible size for each video ("Window size" setting), comes back where it was last run, and switches to fullscreen / compact / audio forms without losing the normal geometry. Pure arithmetic is shared in core so the three apps decide alike; each app keeps its own units and native calls.
ENTRY: core/src/common/window_geometry.rs (rules); Windows windows/src/window.rs (initial_placement, fit_to_video, capture_geometry, toggle_fullscreen), windows/src/window/geometry.rs (App::on_size, on_dpi_changed, set_window_title), windows/src/window/wndproc.rs (wndproc); macOS macos/Sources/Lanterna/window/PlayerWindow.swift (fit, rememberedGeometry); Linux linux/src/window.rs (build), linux/src/window/sizing.rs (Sizing), linux/src/window/geometry.rs (initial_size, capture_geometry).
FLOW:
1. Start: app reads Settings.window (core WindowGeometry: x, y, width, height, maximized) → `restore_geometry` with the app's RestorePolicy → usable ⇒ open there, else default size (Windows/Linux theme DEFAULT_CLIENT_*, macOS Theme.emptyContentSize).
2. Video loads (whether the load sizes the window at all is `core::common::window_fit::should_fit_window`; the picture size is core's merged `MediaInfo.video_width/height` (Windows, macOS) or, on Linux, `window_video_size` over mpv's displayed size: a 360 view keeps the shape of its merged panorama, 2:1 for a GoPro MAX .360, never the strip mpv plays): Windows `App::apply_video_fit` → `window::fit_to_video`; macOS `PlayerWindow.fit(toVideo:)`; Linux `Sizing::load`/`apply`. The size comes from `MediaInfo.video_width/height` (display size: width scaled by the pixel aspect `demux-par`, before rotation; apps swap at 90/270). Half/Original/Double use `physical_scale` (0.5/1/2); Custom returns `None` and uses `fit_fraction_size` (share of the screen) only until the user shaped the window.
3. Fit is skipped, and kept pending, while fullscreen, maximized, minimized, compact or audio: Windows `video_fit_pending`, macOS `deferredFit`, Linux `Sizing.deferred`; it runs when the normal window returns.
4. Fullscreen: Windows borderless WS_POPUP over the monitor with saved style + WINDOWPLACEMENT; macOS native fullscreen (own Space), `frameBeforeFullScreen`; Linux GTK `fullscreen()`, header hidden.
5. Close / session end: app asks `remember_geometry(active modes, current)` → saved into settings (Windows `save_settings`, macOS `WindowMemory.save` via `PlayerWindow.rememberedGeometry`, Linux `capture_geometry` → `Controller::save_on_close`).
DATA: Settings.window (core settings file, `window: Option<WindowGeometry>`), Settings.window_size (Half, Original, Double, Custom). Position is meaningless on Linux (always 0,0).
CONTRACT: core window_geometry public API (Rect, physical_scale, fit_fraction_size, scaled_size, DeviceSnap, WholePixels, centered_origin, place_around_center, Precision, RestorePolicy/Visibility, WindowMode, ModeMemory, restore_geometry, remember_geometry; pip_* are in features/pip). macOS reaches the shared rules only through UniFFI in macos/ffi/src/window_rules.rs: `saved_window_is_usable`, `window_to_remember`, `pip_aspect`; the other core helpers are not exported, macOS re-implements sizing in Swift (WindowSizing.swift, Geometry in app/CommandArguments.swift).
RULES:
- `restore_geometry` returns None when smaller than `min_size`, larger than `max_size`, or less than half on one screen (`Visibility::HalfOnOneScreen`); position is returned unchanged; `fit_into` shrinks width/height (≥1) to a screen.
- `remember_geometry`: the normal window before the first active mode that knows it, checked in order Audio, Pip, Fullscreen; Audio active with no known video window ⇒ None (saved geometry stays); else `current`. Compact/audio/fullscreen frames are never persisted.
- Policies: Windows min 200x150, no max, half-visible, shrink to the monitor work area; macOS min = window minimum, half-visible on `visibleFrame`s; Linux min MIN_CLIENT_*, max 16384, visibility Ignored.
- Windows handles the audio client width minimum in `WM_GETMINMAXINFO` with `AUDIO_WINDOW_MIN_W` (432 DIP), including the compact cover and expanded volume slider.
- Sizing never exceeds the work area and never goes below the minimum, aspect kept; the area wins when the minimum cannot fit.
- A 3D model never sizes the window (features/model3d-app): macOS skips `fit` and `keepSize` and sets `PlayerWindow.modelOpen`, which drops the aspect lock of a video seen before.
- A user move/resize/maximize marks the window user-shaped (Windows `WindowState.user_shaped`, macOS `userResized`, Linux `Sizing.user_shaped`): Custom then leaves it alone. A restored geometry counts as user-shaped.
- Windows `WM_GETMINMAXINFO` min track size depends on mode: compact (PIP_MIN_W), audio framed (fixed height), else `min_outer_size`.
GOTCHAS:
- Windows `WM_TIMER` routes `TIMER_VOLUME_COLLAPSE` and `TIMER_BAR_TOOLTIP` to collapse the inline volume slider and show delayed bar button tooltips, `TIMER_STATISTICS` to the overlay poll only during a statistics session, and `TIMER_REMOTE` to phone remote publishing only while active. `after_geometry_change` reconciles keyboard focus with visible controls (`reconcile_focus`) and syncs UIA bar events.
- Units: Windows device pixels (DPI-aware, `WM_DPICHANGED` applies the suggested rect then `on_size`), Linux logical pixels (fractional scale ⇒ `DeviceSnap::Device` keeps device sizes whole), macOS points with bottom-left origin (AppKit y up; core treats smaller y as top, orientation is the caller's).
- Windows saves the restored rectangle (`rcNormalPosition` shifted from work-area to screen coordinates), so quitting maximized remembers the normal size plus `maximized`.
- Linux: Wayland gives no window position, so only size is saved and restored; `place_around_center` is not used there, the compositor places the window. New windows covering most of a small screen get maximized by GNOME, so the default is shrunk to 70% (FIT_FRACTION) of the first monitor.
- Linux hides the video for up to 100 ms (`HOLD_LIMIT`) while the window takes a new size to avoid a stretched frame.
- macOS: Custom fits only the first video and keeps the restored frame centre, a video of another shape is fitted inside the restored size; fixed modes keep the window centre.
- Windows: `on_enter_size_move` sets user_shaped except in the compact layout (`WindowState::is_compact`; there the width is tracked in dip as `audio_width`).
- `Precision` and `DeviceSnap` exist so each app keeps its historical rounding; do not unify without checking all three.
CHANGE: shared rule ⇒ core/src/common/window_geometry.rs + tests.rs, then check all three call sites (windows/src/window.rs, macos/ffi/src/window_rules.rs + WindowMemory.swift, linux/src/window/geometry.rs) and rebuild UniFFI bindings for macOS if the ffi signature changes. Sizing ⇒ one app's sizing file; mirror behaviour in the other two. Verify: `cargo test -p lanterna-core window_geometry`, windows/src/window/tests.rs, linux/src/window/tests.rs, macos WindowSizingTests.
SEE: features/pip, features/audio-mode, features/settings-core, features/app-lifecycle, system/build-windows (windows/kit/src/window.rs: frame, DPI, outer_size_for_client, monitor_info helpers)
