---
type: Agent Card
title: Picture-in-picture
description: The compact, small video window (Picture-in-Picture) on each platform, with the shared size, aspect and corner rules from core.
tags: [pip, window, compact]
status: active
source_kind: agent-written
timestamp: 2026-12-24T17:16:37+01:00
covers: [windows/src/pip/**, windows/src/pip.rs, macos/Sources/Lanterna/pip/**, macos/Tests/LanternaTests/pip/**, linux/src/pip/**, linux/src/pip.rs]
src_hash: afcac3e6f3ce
---
PURPOSE: lets the user keep a small video on screen while working. It is the same main window restyled as a compact player (never a second window or the OS-native PiP), so video layer, renderer and controls are untouched and nothing draws twice. Toggle: key I / menu entry; Restore, Esc, F, double click leave.
ENTRY: Windows windows/src/pip/app_pip.rs (App::toggle_pip, enter_pip, leave_pip, display_aspect), windows/src/pip/window.rs (enter_pip, leave_pip, refit_pip, constrain_aspect, pip_hit), windows/src/pip/ui_pip.rs (Ui::set_pip → BarMode::Pip); macOS macos/Sources/Lanterna/pip/PlayerWindow+Pip.swift (enterPip, leavePip, refitPip), PipGeometry.swift, ControlsController+Pip.swift; Linux linux/src/pip.rs (enter_pip, leave_pip, refit_pip, PipState), linux/src/pip/ui.rs (Controller toggle/enter/leave, leave_pip_for_audio).
FLOW:
1. Enter refused when there is no media, or the open file has no `pip` in its profile (the music window; macOS `canEnterPip`: needs `videoSize` and `PlayerWindow.pipAllowed`, set from the profile when a file loads, and a file without `pip` leaves PiP; the bar's PiP button follows `BarModel.canPip`).
2. Leave fullscreen first (Windows toggles it off; macOS waits for `windowDidExitFullScreen`, then enters and remembers `pipReturnsToFullScreen`; Linux `unfullscreen` + `unmaximize`). Settings panel / panels close.
3. Save the normal window (Windows `PipSaved`: style, WINDOWPLACEMENT, topmost; macOS `PipSaved`: frame, styleMask, level, collectionBehavior, minSize; Linux `PipSaved`: size, maximized).
4. Size: the aspect is the one forced from the aspect menu, else the video's (16:9 for a 360 video; macOS `PipGeometry.aspect`, Windows/Linux `display_aspect`); core `pip_aspect(aspect)` shapes the window, `pip_size` (Windows, Linux) gives width x height from `PipLimits`; width starts at theme PIP_W (400), min PIP_MIN_W (240); a tall video is capped at 80% of the monitor height by narrowing the width.
5. Controls switch to the compact bar (`BarMode.pip`: Restore, play/pause, Close; 48 high, max 240 wide).
6. New file or another forced aspect while compact: the window keeps its width and follows the new shape (`refit_pip`/`refitPip`), anchored at the bottom right on Windows/macOS; Linux only when the aspect changed by more than 0.001. The forced aspect (macOS `PlayerWindow.forcedAspect`) stays across files.
7. Leave: previous style/placement/level restored; Linux keeps the sizing deferred until the normal window is back (`Sizing::pip_left`), Windows keeps `video_fit_pending` until `on_size` sees a normal window, macOS keeps `deferredFit` and runs it in `leavePip`.
CONTRACT: core `window_geometry::{pip_aspect, pip_size, pip_size_exact, PipLimits, bottom_right_origin, pip_max_height, PIP_MAX_SCREEN_FRACTION, pip_corner_frame, pip_refit_frame, Placed}` (see features/window-management for the file); theme tokens pip_w, pip_min_w, pip_margin, pip_bar_h, pip_edge, pip_corner in shared/theme/theme.toml.
RULES:
- Aspect: non-finite or ≤ 0 (no picture yet, 360 video) ⇒ 16:9; otherwise clamped to 1:4..4:1 so the window is never a sliver. Same on every platform.
- First position: bottom-right corner of the work area, `margin` (PIP_MARGIN 16) inside; `bottom_right_origin` with margin 0 on the window's own frame keeps the corner while the size changes.
- Height: never above 80 % of the screen's height (`pip_max_height`), on all three apps; the width shrinks instead, down to the minimum width, which wins over the cap (a 1:4 video on a short screen is the minimum width tall; its top edge stays on the screen).
- Normal geometry is never overwritten by the compact one: `remember_geometry` takes the saved pre-PiP window (mode Pip), see features/window-management.
- Always-on-top: Windows HWND_TOPMOST and restores the previous topmost; macOS `.floating` level, all Spaces, over fullscreen apps.
- Fullscreen toggle while compact brings the normal window back (macOS `toggleFullScreen` override, Linux double click runs `player.pip`).
GOTCHAS:
- Windows: borderless via `WS_POPUP|WS_THICKFRAME`; `WM_NCCALCSIZE` makes the client area the whole window, `WM_NCHITTEST` (`pip_hit`) gives 8 px edge / 16 px corner resize zones, `WM_SIZING` calls `constrain_aspect`. The window procedure reads `pip_active()` / `pip_aspect()` atomics (mirrors of state) because it must answer without touching `App`. Rounded corners via DWM corner preference.
- macOS: title bar buttons hidden, `styleMask` [.titled,.resizable,.fullSizeContentView]; reopening in the same session uses `lastPipFrame` if still on a screen (`reopenFrame`). The bridge (`macos/ffi/src/window_frames.rs`) exports `pip_window_size`, `pip_corner_frame` and `pip_refit_frame` on AppKit frames (y up; the bridge flips to core's y down once); `PipGeometry.swift` only calls them with the screen's `visibleFrame`. A frame is placed with whole-point rounding (`WholePixels::Round`).
- Linux: Wayland cannot place a window or keep it on top, so PiP is only a size and no header bar; the first time per session an OSD tells the user to use the window menu "always on top" (`pip_hint_shown`). Compositor may answer an earlier fullscreen/maximize request late, so `enter_pip` re-asks the compact size on a 40 ms timer until stable for 8 ticks (max 75 tries), stopping if the user resized.
- Linux `leave_pip_for_audio`: an audio file ends PiP without restoring the window; the audio window restores later from the same saved geometry.
- Windows and Linux use f32 geometry (`Precision::F32`), macOS f64; rounding differences are intentional.
- macOS `pipChanged` calls `series.overlayChanged()`, so the series prompts follow the picture-in-picture state.
CHANGE: shape/size/corner rule ⇒ core window_geometry.rs (+tests), then windows/src/pip/window.rs, linux/src/pip.rs, macos/ffi/src/window_frames.rs (+ `PipGeometry.swift` as the caller). Compact bar layout ⇒ features/controls-bottom-bar. Verify: windows/src/pip/window/tests.rs, linux/src/pip/tests.rs, macos PipGeometryTests, core window_geometry tests.
SEE: features/window-management, features/audio-mode, features/controls-bottom-bar, features/input-shortcuts
