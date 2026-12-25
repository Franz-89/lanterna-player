---
type: Agent Card
title: Playback statistics
description: Read-only playback diagnostics and a plain-text copy action in the Windows glass overlay.
tags: [statistics, playback, panel]
status: active
source_kind: agent-written
timestamp: 2026-12-25T17:04:43+01:00
covers: [core/src/engine/player/statistics.rs, windows/src/panels/statistics.rs, linux/src/panels/statistics.rs, linux/src/panels/statistics/**, macos/Sources/Lanterna/panels/statistics/**, macos/Tests/LanternaTests/panels/statistics/**]
src_hash: a9dcfa6b0872
---
PURPOSE: inspect the loaded source and output properties and copy them into a playback report.
ENTRY: `Player::statistics` reads libmpv properties. Windows Video ▸ Statistics or Ctrl+I → `App::toggle_statistics`. macOS Video ▸ Statistics or ⌘I → `ControlsController.toggleStatistics` → `StatisticsPanel` (`panels/statistics/`). Linux → `Inner::toggle_statistics` (`linux/src/panels/statistics.rs`).
FLOW:
1. Windows installs the read-only row model in the shared glass overlay and starts `TIMER_STATISTICS`.
2. Each tick coalesces a request on the engine worker. The first request runs on open. Core captures source identity and generation under the file lock, reads mpv unlocked and drops a snapshot for a superseded load. The active token and full source identity gate UI updates.
3. The source row uses `PlaybackStatistics::source_label`, which redacts address user info, query and fragment through `address::log_label`. Copy serializes the displayed rows as Unicode plain text. Close or replacement kills the timer and cancels pending requests.
DATA: `PlaybackStatistics` carries source, container, codecs, resolution, fps, HDR transfer and Dolby Vision profile, video/audio bitrate, active decoder, separate decoder/output drop counts, last A/V difference and audio output.
RULES:
- Read only on demand. Rows, number formats and the report are core's (`panels::statistics`, features/panel-models); a missing property is an em dash.
- Windows uses the settings row model for keyboard focus, scroll, hit testing and accessibility. The panel uses no mpv overlay or Lua script.
- macOS reuses its settings overlay (`SettingsController.Content.statistics`, one panel slot) with the same rows and order, the rows of `StatisticsReading` (built by core with the reading), a `Timer` of 1 s that exists only while the panel is open, readings through `PlayerController.readStatistics` (keyed command queue, never the main thread) gated by `ControlsController.loadID`. A new file keeps the panel open with dashes, then its own readings; a failed open closes it. Copy goes to `NSPasteboard` with an OSD notice. Hardware decoding reads the mpv name (`videotoolbox`, `videotoolbox-copy`) or the software text.
- Linux shows the rows in a panel of kind `Statistics`. A 1 s `glib` timer exists only while the panel is open (`Poll`, dropped by `stop_statistics_poll` from `show_panel`/`close_panel`); each tick and the opening call `Controller::request_statistics`, a keyed worker job that records `loaded_at` before reading, and `snapshot_is_current` drops a read for a replaced load. A file change keeps the panel open, shows dashes and asks again. Copy writes the report through `window.clipboard()` and shows the `StatisticsCopied` OSD; it is disabled without a snapshot.
- Anything that redraws the settings rows (speech refresh, language) first checks which content the shared slot shows, so it never writes settings rows into the Statistics panel.
CHANGE: new statistic → core snapshot plus a row in `core/src/panels/statistics.rs`. Verify `core/tests/integration/playback.rs` and Windows menus and shortcuts.
SEE: features/panel-models, features/playback-engine, features/panels-scaffold, features/settings-panel-windows, features/input-shortcuts, features/platform-services, domain/parity-matrix
