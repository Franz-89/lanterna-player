---
type: Agent Card
title: Playback statistics
description: Read-only playback diagnostics and a plain-text copy action in the Windows glass overlay.
tags: [statistics, playback, panel]
status: active
source_kind: agent-written
timestamp: 2026-12-20T14:30:27+01:00
covers: [core/src/engine/player/statistics.rs, windows/src/panels/statistics.rs]
src_hash: 924e412b4b64
---
PURPOSE: inspect the loaded source and output properties and copy them into a playback report.
ENTRY: `Player::statistics` reads libmpv properties. Windows Video ▸ Statistics or Ctrl+I → `App::toggle_statistics`.
FLOW:
1. Windows installs the read-only row model in the shared glass overlay and starts `TIMER_STATISTICS`.
2. Each tick coalesces a request on the engine worker. The first request runs on open. Core captures source identity and generation under the file lock, reads mpv unlocked and drops a snapshot for a superseded load. The active token and full source identity gate UI updates.
3. The source row uses `PlaybackStatistics::source_label`, which redacts address user info, query and fragment through `address::log_label`. Copy serializes the displayed rows as Unicode plain text. Close or replacement kills the timer and cancels pending requests.
DATA: `PlaybackStatistics` carries source, container, codecs, resolution, fps, HDR transfer and Dolby Vision profile, video/audio bitrate, active decoder, separate decoder/output drop counts, last A/V difference and audio output.
RULES:
- Read only on demand. Missing properties render as an em dash. Report formatting and translations live in the app.
- Windows uses the settings row model for keyboard focus, scroll, hit testing and accessibility. The panel uses no mpv overlay or Lua script.
- macOS and Linux have the core snapshot API. Their panel integration is open.
CHANGE: new statistic → core snapshot plus label and read-only Windows row. Verify `core/tests/integration/playback.rs` and Windows menus and shortcuts.
SEE: features/playback-engine, features/panels-scaffold, features/settings-panel-windows, features/input-shortcuts, features/platform-services, domain/parity-matrix
