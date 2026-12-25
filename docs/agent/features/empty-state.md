---
type: Agent Card
title: Start screen (empty state)
description: The screen shown while no file is open: lantern, open prompt and the Continue watching rows, with the recent-list worker that feeds it.
tags: [empty-state, recent, ui]
status: active
source_kind: agent-written
timestamp: 2026-12-25T04:14:08+01:00
covers: [windows/src/empty_state/**, windows/src/empty_state.rs, macos/Sources/Lanterna/empty_state/**, linux/src/empty_state/**, linux/src/empty_state.rs, core/src/common/start_screen.rs, core/src/common/start_screen/**, macos/ffi/src/start_screen.rs]
src_hash: d37ed0be5fc2
---
PURPOSE: what the window shows before a file plays: the lantern, the app name, a hint, an "open file" button and, on Windows while `convert::available()`, a "Convert…" button beside it (features/file-conversion); once files were watched, the lantern stays (small, above the title) and up to five "Continue watching" rows (thumbnail, name, progress) that reopen a file where it was left. Also holds, per app, the progress tracking of the open file; the thread that keeps `recent.json` current is the core's (resume-recent).
ENTRY: Windows `empty::layout_recent`, `recent_ui::History` + `App::{refresh_recent, open_recent, clear_recent, track_recent_progress}` (`windows/src/empty_state/`); Linux `widget.rs` widget + `recent.rs` (re-exports the core worker) + `ui.rs` (`set_empty`, `sync_recent_view`); macOS `EmptyStateView`, `RecentTracker`, `RecentRowsView`, `RecentThumbnails`, `RecentFiles` (`macos/Sources/Lanterna/empty_state/`).
FLOW:
1. App start/refresh → the core's recent worker thread loads `RecentList` (path normalising may block on network drives, so never on the UI thread) → answers with `existing_entries` tagged with a request generation → UI keeps only the newest generation (a list cleared meanwhile is not shown again).
2. `continue_entries` (core rule, see resume-recent) → rows; core `common/start_screen.rs` `visible_rows(client_height, n)` = rows that fit (`(height - 16 - lantern_slot() - ROWS_Y - BOTTOM_PAD) / ROW_PITCH`, `lantern_slot()` = height of the small lantern plus its gap from `LANTERN_BASE`, `LANTERN_TOP`, `LANTERN_COMPACT`, `LANTERN_COMPACT_GAP` of theme.toml, 0 → plain start screen) and `block_height(rows)`; the layout constants are the core's too (offsets start under the lantern slot: title 38, button y 46 / h 36, heading y 106, rows y 134, pitch 46, bottom pad 6), read by Windows and Linux directly and by macOS through `start_screen_metrics()` (ffi `start_screen.rs`).
3. Row thumbnails: Windows and Linux skip address rows so startup performs no network reads. For local media, one request per (path, position) through the app's thumbnail worker/generator (see thumbnails); `thumb_key` includes the position so a moved entry gets a new image; images arrive later and fill the rows. Every app crops a thumbnail to fill its 16:9 frame, centred, without distortion, corners rounded (Windows `Canvas::draw_bitmap_cover`, Linux `fill` + `Painter::image_in`).
4. Click or Enter on a row → `open_recent(index)` opens the path and `tracker.continue_from(path, resume_position)`; the next load of that path continues there (the core did not resume it, the shell seeks: `Loaded::seek_to`). Opening anything else → `cancel_continue`.
5. While playing: `track` per playback state, save when due (30 s), `user_seeked` ends the pending-resume phase, `finish` on close/quit. `remember_recent` off → list cleared and not tracked.
6. Window shows the start screen again when playback is closed; `reset_to_empty` (Linux, which also closes a playlist or gear panel) / `set_empty_visible` (Windows).
DATA: no own storage; reads `recent.json` (see resume-recent). Texts: `empty_hint` (`shared/i18n`; macOS overrides it for ⌘O in `macos/i18n`), `open_file`, continue-watching heading keys.
CONTRACT: All three use core `RecentTracker`/`Progress` (macOS through the FFI object `RecentTracking`); the macOS Swift `RecentTracker` (`@unchecked Sendable`, one background queue, `RecentHistory` FFI) is a thin wrapper with `quitWait` 1 s (the longest a closing app waits for the last save). macOS also feeds the system recent-documents store (`RecentStore`, Dock and Finder menus) and clears it with the list.
- Linux shows "Convert…" beside the button when `convert::available()` (`layout::split_buttons`, `set_on_convert`, `focus_convert`); the parts in Tab order are button, Convert, rows (`layout::{Part, part_of, parts}`).
RULES:
- Only the buttons and the rows take pointer/keyboard focus; Tab order = Open, Convert (Windows), then rows; the buttons share a line placed by `start_screen::buttons`; on Windows the conversion panel opened from here gives the focus back to "Convert…" when it closes; Linux keeps the focused part inside the rows still shown after a resize (`clamp_focus` in `widget/layout.rs`).
- The start screen draws the app name, so the bar above it shows no title meanwhile (Linux: `HeaderBar::set_show_title`, in `window::build` and `set_empty`); a short window would draw one over the other.
- The lantern shrinks to 0.55 in short windows so the error pill fits above the lens (Windows scene, macOS view, Linux widget). With rows the pill sits above the block (small lantern).
- The block is `EMPTY_W` wide, narrower than the client minus 20 when rows show; height `lantern_slot() + ROWS_Y + rows × pitch + pad`.
- Files not found are not shown but stay in the list (unreachable drive rule, see resume-recent).
- Screen readers read a row as "name, 42 %" (`linux/src/empty_state/widget/helpers.rs`).
GOTCHAS:
- Three implementations of the same rules: change layout constants and recent rules in all of them (Windows is the model; Linux and Mac say "port of").
- macOS `RecentRules` (in `panels/settings/PlaybackPrefs.swift`) holds the limits and constants used by the view; it calls FFI for finished/continue logic.
- Row thumbnails use the shared background generator of `ThumbnailService` on Mac (see thumbnails): created on first use, shut down 30 s after the last request, so playback carries no extra mpv for long.
- A recent row of a 3D model asks for a thumbnail like any other file (`Artwork::Frame`); the generator draws it on the CPU (features/thumbnails), so no app special-cases the kind.
CHANGE: row look/layout → `windows/src/empty_state/empty.rs` first, then `linux/src/empty_state/widget/layout.rs` and Mac `EmptyStateView`/`RecentRowsView`; list rules → core `recent.rs`. Verify `cargo test` in `windows/` and `linux/` (`empty_state` tests), Swift tests for `RecentRules`.
SEE: features/network-playback, features/resume-recent, features/thumbnails, features/settings-panel-macos, features/drawing-primitives, features/menus, features/i18n
