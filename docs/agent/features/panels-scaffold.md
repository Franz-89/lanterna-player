---
type: Agent Card
title: Side panel scaffold
description: The shared in-window panel overlay (open, replace, fade, scroll, pointer and key routing, glass container) that settings, about, shortcuts, playlist and statistics panels plug into, per platform.
tags: [panels, overlay, scroll, windows, macos, linux]
status: active
source_kind: agent-written
timestamp: 2026-12-20T13:43:43+01:00
covers: [windows/src/panels.rs, windows/src/panels/overlay.rs, windows/src/panels/overlay_draw.rs, windows/src/panels/overlay_input.rs, windows/src/panels/scroll.rs, macos/Sources/Lanterna/panels/GlassPanelView.swift, macos/Sources/Lanterna/panels/PaintedPanelContentView.swift, macos/Sources/Lanterna/panels/PanelScroll.swift, macos/Tests/LanternaTests/panels/PanelTestSupport.swift, linux/src/panels.rs, linux/src/panels/panel.rs, linux/src/panels/ui.rs, linux/src/panels/ui/**]
src_hash: d29016c52cfc
---
PURPOSE: settings, About, shortcuts, playlist and Windows statistics share one glass panel laid over the video inside the window, opened from menus or keys, closed with Esc, a close button or a click outside. This scaffold is the part they share: one slot for one panel at a time, the fade/slide, the video area that narrows to make room, scroll arithmetic, header and scroll bar, pointer capture and key decoding. Each panel keeps only its content and what a click does.
ENTRY: Windows `App::show_overlay(OverlayKind, open)`, `Ui::replace_overlay` (windows/src/panels/overlay.rs). macOS `ControlsController.overlay()` builds the `SettingsController` (macos/Sources/Lanterna/panels/settings/SettingsController.swift) that hosts all four panels. Linux `Inner::show_panel` / `close_panel` / `toggle_panel` (linux/src/panels/ui.rs) with the `Panel` enum (panel.rs).
FLOW:
1. Open: set open flags, release a held press of the panel being replaced, clear keyboard focus, install the panel (`open`), reset hover and tooltip, start the fade (`settings_fade` 260 ms, `Target::Settings` / `Target::Panel`), show the controls, tell assistive technology. From one panel to another the slot is replaced without a new animation (the fade keeps its progress).
2. Layout: panel sits `settings_inset` (12) from the right, top and bottom edges; width `settings_w` 360, shortcuts up to 1000 (window − 24), playlist its own `width_for`. The video area (bar, tooltip, centred feedback) shrinks by panel width + inset × fade progress, except for the wide shortcuts panel and the compact audio window (Windows also PiP), where the panel covers the video instead (`content_width_px`, `reserve_t`, `reservesSpace`).
3. Pointer (`overlay_input.rs`, linux `ui/pointer.rs`, mac `PaintedPanelContentView`): hover follows the pointer unless a press is held; press on a part captures the mouse, release over the same part activates it (`OverlayModel`/`PanelPointerModel` give hot/pressed/scroll); press on empty panel is swallowed; press outside closes the panel and does nothing else.
4. Wheel: one notch scrolls `WHEEL_STEP` (48 dip; macOS ×12 for non-precise wheels), smaller reports scroll their share; clamp to 0..max. Keys: line, page = viewport − one line (at least one line), Home, End (`scroll_key_offset`, `PanelScroll.position`).
5. Draw: header with title, round close button and divider; thin proportional scroll bar (`thumb` is absent when everything fits, minimum length honoured); content clipped to the viewport (`draw_clipped` always balances the clip).
6. Close: reverse fade, `notify_overlay_closed` moves screen-reader focus to the bar control or the window; controls idle countdown restarts.
DATA: no persistence here; panel state (scroll offset, hot, pressed, focus) lives in each panel model.
CONTRACT: Windows overlay kinds `OverlayKind::{Settings, About, Shortcuts, Playlist, Statistics}` in one `SettingsUi` slot (`about`, `shortcuts`, `playlist` fields). Linux `Panel::{Settings, About, Shortcuts, Playlist}`, `PanelPart` for hit results. macOS panels subclass `GlassPanelView` (glass layer + accessibility group) around a `PaintedPanelContentView<Model>`. Panel size constants: shared/theme/theme.toml.
RULES:
- One panel open at a time; opening settings over About swaps them.
- macOS ignores the panel commands in PiP; the playlist panel is not offered in PiP on Linux either.
- A click outside the panel only closes it; the click does nothing else (`ignore_next_up`).
- Opening a panel shows the controls and keeps them (auto-hide is off while a panel is open).
- Panels never write settings themselves: outcomes go back through the controller (Linux `ui/outcomes.rs`, macOS `onSettingChanged`).
GOTCHAS:
- Linux `ui.rs` also owns the subtitle lift sender (`sync_subtitle_inset`) and the keyboard/pointer/outcome routing for every panel; bar rule in features/controls-bottom-bar.
- Windows Statistics reuses the scrollable settings row model and stops its timer when the slot closes or is replaced.
- Windows keeps overlay flags on `App` (`settings_open`, `about_open`, `shortcuts_open`, `playlist_open`) and the playlist capture is released separately (`release_panel_capture` / `release_playlist_capture`).
- macOS paints panel content with `PanelPaint` (macos/Sources/Lanterna/draw/PanelPaint.swift, features/drawing-primitives); the glass is the shared `GlassLayer`, painted once per size.
- Files in the panels folders that belong to single panels (settings, about, shortcuts, playlist) are covered by those panels' cards, not here.
CHANGE: new panel → add a kind to the three slots (OverlayKind / Panel / content kind in SettingsController), width rule, a close path, accessibility group, and decide whether it reserves video space. Scroll or header change → overlay_draw.rs + scroll.rs + PanelPaint/PanelScroll + linux panel draw, keep numbers equal. Verify: windows overlay_draw/overlay_input/scroll tests, mac PanelTestSupport-based panel tests.
SEE: features/playback-statistics, features/settings-panel-windows, features/settings-panel-macos, features/settings-panel-linux, features/about-panel, features/shortcuts-panel, features/playlist, features/controls-bottom-bar, features/drawing-primitives, features/accessibility
