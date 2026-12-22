---
type: Agent Card
title: On-screen messages (OSD)
description: The pill that names what just changed or went wrong, with its severity icon, hold times and the centre play/pause glyph, on Windows, macOS and Linux.
tags: [osd, notice, ui, windows, macos, linux]
status: active
source_kind: agent-written
timestamp: 2026-12-22T19:06:36+01:00
covers: [windows/src/controls/osd.rs, windows/src/controls/osd/**, windows/src/controls/osd_ui.rs, macos/Sources/Lanterna/controls/OSDView.swift, macos/Sources/Lanterna/controls/NoticeSeverity.swift, macos/Sources/Lanterna/controls/GlyphView.swift, linux/src/controls/osd.rs, linux/src/controls/notice.rs, linux/src/controls/notice/**]
src_hash: 6bdbee6791c6
---
PURPOSE: feedback without dialogs. A glass pill centred at the top shows one short message ("Volume 80 %", "+5 s", speed, track and delay changes, resume position, failures); the large centre glyph pops on play/pause. Errors and degraded states carry an icon and stay longer so they are read, never as modal dialogs.
ENTRY: Windows `App::osd(impl Into<Osd>)` / `osd_for` (windows/src/controls/osd_ui.rs); macOS `ControlsController.osd(_:severity:hold:announce:)` → `ControlsView.showOSD` → `OSDView.show`; Linux `Inner::osd` / `osd_warning` / `osd_error` / `osd_as` (linux/src/controls/osd.rs).
FLOW:
1. Caller gives the message + severity. Windows: `Osd` enum (windows/src/controls/osd.rs) keeps the data, `Osd::text()` renders it in the active UI language, so a language switch re-renders the visible pill (`refresh_osd`). Linux keeps a `render` closure for the same reason (`Inner::refresh_osd`). macOS passes the finished string.
2. Announce to the screen reader (the pill is not in the accessibility tree): Windows `uia_announce`, Linux `a11y::announcement` (suppressed priority while dragging), macOS `Announcer.say` (skipped for volume while dragging).
3. Fade in (`osd_fade_in` 150 ms, Linux/Windows animate `Target::Osd`), hold, fade out (`osd_fade_out` 250 ms). A new message replaces the current one and restarts the hold (one timer: Windows `TIMER_OSD`, Linux glib timeout, macOS one-shot work item).
4. Placement: top centre, `osd_top` 20 dip below the top (`OSD_BELOW_TITLE_TOP` 54 when the title would run under it, Windows/macOS); width = text + padding + icon, capped by `OSD_W` 760 and the window − 16; pill height `osd_pill_h` 44 for one line; a text wider than that wraps onto at most 3 lines, each adding 24, and ends in an ellipsis only beyond them (Windows `notice::pill_height`, Linux the same, macOS `NoticeLayout`: `lineCount` by `NSLayoutManager`, the text in a wrapping `NSTextField` with `maximumNumberOfLines` and `truncatesLastVisibleLine`; the corner radius stays that of one line). The cast status line below moves down by the extra height (`OSDView.extraHeight`, back after the fade-out), and over the start screen a tall notice rises to stay clear of the lantern. VoiceOver is told the whole text: the pill is not in the accessibility tree and `Announcer.say` posts an announcement with the full string, never the cut one. The wrap width is the room minus the text cell's 4 pt (`NoticeLayout.cellInset`). It is placed within the video area left of an open side panel.
5. Glyph: `pop_glyph(playing)` on every toggle: glass circle (`glyph_diameter` 80 in a `glyph_surface` 128 area, `glyph_icon_size` 30) scales up and fades over `glyph_anim` 260 ms. Skipped in the audio window (no picture to flash over).
DATA: no persistence; the last message is kept only to re-render on a language switch.
CONTRACT: `Severity` (Windows `lanterna_kit::notice::Severity`, windows/kit/src/theme/notice.rs), `NoticeSeverity` (macOS), `Severity` (linux notice.rs) mirror each other: `Info` plain text; `Warning` amber triangle; `Error` red disc with a mark; the shapes differ so severity does not rest on colour alone. Strings come from the i18n catalogs (features/i18n).
RULES:
- Hold times: Info `osd_hold` 1000 ms; plain notices that must still be read (casting ended, accept on the TV, PiP hint, update done) use `osd_hold_long` 4000 ms; Warning and Error `osd_hold_notice` 8000 ms (`Severity::hold`).
- Warning = something works only in part (Insta360 notices, unsupported 360 projection, missing audio device, busy model deletion, TV that answers oddly). Error = an action failed (open, screenshot, subtitle load, cast, generation, translation).
- Errors shown with the pill also bring the controls back on macOS (`showError`); an unplayable file shows the pill plus the empty state, no alert.
- Pill width = text + 2 × `osd_pad_x` (20) + a slack of `osd_pill_slack` 4 (all three apps, `shared/theme/theme.toml`; on macOS the text width is measured with the label's own cell, which needs 4 more than the bare text, so no notice is cut in any language: `testNoNoticeIsCutInAnyLanguage`) + icon room `osd_icon` 14 + `osd_icon_gap` 10 (Info has no icon room).
- Unsupported camera RAW: Windows `Osd::UnsupportedRaw(maker)` (error severity), Linux `Update::UnsupportedRaw` -> `handle_open_refusal`, macOS `Strings.unsupportedRaw` in the error pill; text key `error_unsupported_raw`.
GOTCHAS:
- macOS OSD capsule slides `osdSlide` (5 pt) down while fading in. On macOS the glyph runs its own Core Animation with an overshoot (0.78 → 1.10, opacity 1 − p²).
- The pill is drawn by the platform drawing layer, not here: Windows `Scene::feedback` (windows/src/draw/scene.rs), Linux `controls/layer/draw.rs`, macOS `GlassLayer`. Windows `Ui::set_osd` lives in windows/src/controls/ui_bar.rs.
- Windows `Osd` also carries download-progress variants (speech component, translation model); keep each variant's text in the catalog, not inline.
CHANGE: new message → Windows: add an `Osd` variant (or `Osd::Message`) + string key; Linux: call `osd`/`osd_warning` with a render closure; macOS: call `osd`. Severity is chosen by the caller, never inferred from text. New severity → `Severity::hold`/`icon_extent`, the icon drawing on all three platforms, theme.toml `osd_*`. Verify: windows osd/tests.rs and theme/notice/tests.rs, linux notice/tests.rs.
SEE: features/controls-bottom-bar, features/drawing-primitives, features/theme, features/i18n, features/accessibility
