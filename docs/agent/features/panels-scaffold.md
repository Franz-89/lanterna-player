---
type: Agent Card
title: Side panel scaffold
description: Shared glass overlay for in-window panels, including opening, replacement, focus, scrolling and closes.
tags: [panels, overlay, scroll, windows, macos, linux]
status: active
source_kind: agent-written
timestamp: 2026-12-25T21:31:46+01:00
covers: [windows/src/panels.rs, windows/src/panels/overlay.rs, windows/src/panels/overlay_draw.rs, windows/src/panels/overlay_input.rs, macos/Sources/Lanterna/panels/GlassPanelView.swift, macos/Sources/Lanterna/panels/PaintedPanelContentView.swift, macos/Sources/Lanterna/panels/BridgedPanelContentView.swift, macos/Sources/Lanterna/panels/PanelTextMeasure.swift, macos/Sources/Lanterna/panels/PanelScroll.swift, macos/Tests/LanternaTests/panels/PanelTestSupport.swift, linux/src/panels.rs, linux/src/panels/panel.rs, linux/src/panels/ui.rs, linux/src/panels/ui/**]
src_hash: 58c9f556a49a
---
PURPOSE: one glass panel slot for settings, About, shortcuts, playlist, Windows statistics and phone remote. Shared fade, video inset, header, scrolling, pointer capture and keyboard routing. Each panel owns content and actions.
ENTRY: Windows `App::show_overlay(OverlayKind, open)`, `Ui::replace_overlay` (windows/src/panels/overlay.rs). macOS `ControlsController.overlay()` builds the `SettingsController` (macos/Sources/Lanterna/panels/settings/SettingsController.swift) that hosts all four panels. Linux `Inner::show_panel` / `close_panel` / `toggle_panel` (linux/src/panels/ui.rs) with the `Panel` enum (panel.rs).
FLOW:
1. Open: set open flags, release a held press of the panel being replaced, clear keyboard focus, install the panel (`open`), reset hover and tooltip, start the fade (`settings_fade` 260 ms, `Target::Settings` / `Target::Panel`), show the controls, tell assistive technology. From one panel to another the slot is replaced without a new animation (the fade keeps its progress).
2. Layout: side panels sit `settings_inset` (12) from the right, top and bottom edges; width `settings_w` 360, shortcuts up to 1000 (window − 24), playlist its own `width_for`. The floating `Gear` panel (Windows `OverlayKind::Gear`, Linux `Panel::Gear` with `Model::panel_rect`) anchors bottom-right `gear_gap` (12) above the bar top (`gear_w` 320, or the window less both insets when that is narrower: core `gear_width`; max 70% video height, radius `gear_radius` 18) without dimming the bar. The video area (bar, tooltip, centred feedback) shrinks by panel width + inset × fade progress, except for the wide shortcuts panel, the floating gear panel, and the compact audio window (Windows also PiP), where the panel covers the video instead (`content_width_px`, `reserve_t`, `reservesSpace`).
- Every modal overlay holds active series countdowns and hides the on-video series buttons while open.
3. Pointer (`overlay_input.rs`, linux `ui/pointer.rs`, mac `PaintedPanelContentView`): hover follows the pointer unless a press is held; press on a part captures the mouse, release over the same part activates it (`OverlayModel`/`PanelPointerModel` give hot/pressed/scroll); press on empty panel is swallowed; press outside closes the panel and does nothing else.
4. Wheel: one notch scrolls `WHEEL_STEP` (48 dip; macOS ×12 for non-precise wheels), smaller reports scroll their share; clamp to 0..max; then the hover is read again, because another part may lie under the pointer that did not move. Keys: line, page = viewport − one line (at least one line), Home, End (core `panels::scroll_key_offset`, `PanelScroll.position` on macOS).
5. Draw: header with title, round close button and divider; thin proportional scroll bar (core `scroll_thumb`, absent when everything fits, minimum length honoured); content clipped to the viewport (`draw_clipped` always balances the clip).
6. Close: reverse fade, `notify_overlay_closed` moves screen-reader focus to the bar control or the window; controls idle countdown restarts.
DATA: no persistence here; panel state (scroll offset, hot, pressed, focus) lives in each panel model.
CONTRACT: Windows overlay kinds `OverlayKind::{Settings, About, Shortcuts, Playlist, Gear, Statistics, ImageInfo, PhoneRemote, PhotoEdit, Convert}` in one `SettingsUi` slot. Linux `Panel::{Settings, About, Shortcuts, Playlist, Gear, Edit, Convert}`, `PanelPart` for hit results. macOS panels subclass `GlassPanelView` around a `PaintedPanelContentView<Model>`. Panel size constants: shared/theme/theme.toml.
RULES:
- Windows releases gear capture before dismissal or replacement. Gear navigation or a row change that invalidates a press releases capture too.
- One panel open at a time; opening settings over About swaps them.
- macOS ignores the panel commands in PiP; the playlist panel is not offered in PiP on Linux either.
- A click outside the panel only closes it; the click does nothing else (`ignore_next_up`).
- Opening a panel shows the controls and keeps them (auto-hide is off while a panel is open).
- Panels never write settings themselves: outcomes go back through the controller (Linux `ui/outcomes.rs`, macOS `onSettingChanged`).
GOTCHAS:
- Linux `refresh_settings_rows_for` returns at once when the settings panel is not the open one, so toggles from keys or the menu do not read the disk or `/proc`.
- Linux `ui.rs` also owns the subtitle lift sender (`sync_subtitle_inset`) and the keyboard/pointer/outcome routing for every panel; bar rule in features/controls-bottom-bar. `show_panel` builds the panel before it borrows the layer: the layer model sits in a `RefCell`, so a closure given to `layer.with` must never call `layer.read` or `layer.with` again (opening the gear panel reads the layer to size itself).
- The picture information panel (features/image-info) uses the same row model and slot as Statistics on all three apps, without a timer; closing or replacing the slot ends its token.
- Linux Statistics is a `Panel::Settings` of kind `Statistics`; `show_panel` and `close_panel` stop its timer.
- Windows Statistics reuses the scrollable settings row model and stops its timer when the slot closes or is replaced.
- Windows phone remote uses the settings row model in the same slot. Closing or replacing the panel leaves the separately owned remote session active.
- Windows keeps overlay flags on `App` (`settings_open`, `about_open`, `shortcuts_open`, `playlist_open`, `convert_open`) and the playlist capture is released separately (`release_panel_capture` / `release_playlist_capture`).
- macOS paints panel content with `PanelPaint` (macos/Sources/Lanterna/draw/PanelPaint.swift, features/drawing-primitives); the glass is the shared `GlassLayer`, painted once per size.
- Files in the panels folders that belong to single panels (settings, about, shortcuts, playlist) are covered by those panels' cards, not here.
- `PanelKind::Remote` is the settings panel with the phone remote rows and the QR (`SettingsPanel::remote_qr`); `show_panel` is `pub(crate)` for it.
CHANGE: new panel → add a kind to the three slots (OverlayKind / Panel / content kind in SettingsController), width rule, a close path, accessibility group, and decide whether it reserves video space. Scroll or header change → core `panels/scroll.rs` + overlay_draw.rs + PanelPaint/PanelScroll + linux panel draw, keep numbers equal. Verify: core `panels::scroll` and windows overlay_input tests, mac PanelTestSupport-based panel tests.
SEE: features/panel-models, features/playback-statistics, features/settings-panel-windows, features/settings-panel-macos, features/settings-panel-linux, features/about-panel, features/shortcuts-panel, features/playlist, features/controls-bottom-bar, features/drawing-primitives, features/accessibility
- macOS gear panel is not part of the `SettingsController` slot: `GearController` owns its own view above the bar (`GlassPanelView` takes the corner radius), and every side panel entry point (`toggleSettings`, `toggleShortcuts`, `showAbout`, `togglePlaylist`) closes it first.
