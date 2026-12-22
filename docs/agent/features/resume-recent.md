---
type: Agent Card
title: Resume positions and recent files
description: Remembered playback positions and per-file preferences (resume.json) and the recent files list with continue-watching rules (recent.json).
tags: [resume, recent, library]
status: active
source_kind: agent-written
timestamp: 2026-12-22T19:38:58+01:00
covers: [core/src/library.rs, core/src/library/resume.rs, core/src/library/resume/**, core/src/library/recent.rs, core/src/library/recent/**, core/src/library/recent_tracker.rs, core/src/library/recent_tracker/**, core/src/library/recent_worker.rs, core/src/library/recent_worker/**, macos/ffi/src/recent.rs, macos/ffi/src/recent_tracking.rs, core/tests/integration/resume.rs, macos/Tests/LanternaTests/recent/**]
src_hash: defb4d6409f8
---
PURPOSE: playback continues where the user left off, per-file choices (delays, tracks, subtitle position and synchronization, rotation, speed) come back, and the start screen and File menu list recent files with "Continue watching" rows. Two JSON files in the data folder, shared by the three apps.
ENTRY: core `ResumeStore` (`core/src/library/resume.rs`, owned by the `Player`), `RecentList` / `RecentTracker` (`recent.rs`, `recent_tracker.rs`) and the worker thread that owns the list (`recent_worker.rs`: `Worker`, `Request`, `now`, `absolute_media_path`); macOS FFI objects `RecentHistory` (`macos/ffi/src/recent.rs`, the stored list) and `RecentTracking` (`macos/ffi/src/recent_tracking.rs`, the core tracker); app side in `windows/src/empty_state/recent_ui.rs`, `linux/src/empty_state/recent.rs`, `macos/Sources/Lanterna/empty_state/RecentTracker.swift`.
FLOW:
1. Load: `Player::new` → `ResumeStore::load(data_dir)`. Open: `resume_start` and `set_start` (`core/src/engine/player/load.rs`) apply the saved position when `remember_position` is on and the rules pass. Split recordings use the first file of their contiguous run as the resume and recent identity. An explicitly opened later part starts at its offset in the recording.
2. While playing: `record_resume` (`engine/player/events.rs`) → `ResumeStore::set` (in memory, key = exact HTTP(S) address or `file_key`: FNV-1a of absolute path|size|mtime); `flush_resume` writes when dirty. At end of file `clear_position` drops the position but keeps the file's preferences.
3. `ResumeStore::save`: re-read the file, keep entries another running instance added since load (key not in `known_keys`: the keys loaded, plus those this session removed or, for the recent list, opened), newest `updated_at` wins for a key both have, `prune_oldest` to `MAX_ENTRIES` = 1000, `write_atomic`.
4. Recent: Windows and Linux run the core's `recent_worker::Worker` (a thread holding the `RecentList`, because path normalisation may block on network drives; requests `Refresh`, `Touch`, `Clear`, `Stop`, each answer tagged with its generation; `absolute_media_path` makes a file's path absolute and leaves a network address as it is; `now()` is the tracker's clock); macOS keeps its list in `RecentHistory`. `RecentTracker::loaded` (file opened) → `Loaded { seek_to, previous, current }`; `track` returns progress to save every `SAVE_EVERY` = 30 s; `finish` on close/quit; `user_seeked` ends the "resume seek pending" phase. `RecentList::touch` moves the file to the front; list capped at `MAX_RECENT_ENTRIES` = 20.
5. Start screen: `existing_entries` (addresses and files that exist now) → `continue_entries(entries, policy)`: first `CONTINUE_LIMIT` = 5 unfinished entries, newest first; `continue_position` is where a row resumes.
DATA: `<data dir>/resume.json` `{ entries: { key: ResumeEntry } }` (`position`, `duration`, `updated_at`, optional `sub_delay`, `audio_delay`, `audio_track`, `subtitle_track`, `rotation`, `speed`, `subtitles`, `log_colors`). `SubtitlePrefs` stores secondary identity, delay, position, synchronized copy and undo source. `duration` 0 = only preferences stored. `<data dir>/recent.json` entries `{ path, position, duration, opened_at }`.
CONTRACT: `ResumeRules` defaults: resume only when position > 15 s (`min_position`), ≥ 30 s remain (`end_margin`), below 95 % (`max_fraction`); audio files only when ≥ `AUDIO_MIN_RESUME_DURATION` = 1200 s. `ContinuePolicy { end_margin, wide_progress }`: Rust apps use `f32` progress, macOS `wide_progress = true` (`CGFloat` is `f64`) because the Swift side evaluates it; FFI `recent_is_finished`, `recent_continue_position`, `recent_continue_entries` (`macos/ffi/src/functions.rs`) take the end margin. `FilePrefs` normalised on load and set: non-finite or zero delays and rotations other than 90/180/270 count as unset. Speeds outside 0.25–4× and the default 1× also count as unset.
RULES:
- `log_colors` (text id of the log colour conversion, see features/log-video) is a preference of its own: it keeps an entry alive at `duration` 0, unknown ids load as text, forgetting it drops the entry when nothing else is stored (`ResumeStore::log_colors`, `set_log_colors`).
- Images are never resumed nor listed (`ResumePolicy::Never`, `history` false): `RecentTracker::loaded` closes the previous file and tracks nothing.
- Damaged file: an unreadable entry is skipped and the whole file is copied to `<name>.bad` first (`set_aside_bad`); other entries survive.
- File exists but cannot be read (locked, drive away): the store is `unreadable`, nothing is saved over it, `save` returns an error.
- Unreachable drive: `RecentList::entries` keeps every entry; `existing_entries` filters only for display, so a file on a disconnected drive keeps its place and progress.
- A file watched to the end (`is_finished`: within `end_margin` or ≥ 95 %) is not in "Continue watching" but stays in the recent list.
- `remember_recent` off: nothing is touched and the list is cleared; `remember_position` off: no resume, no saving of positions.
- Speed preferences work with position memory off. Playlist steps carry the active speed. Reopening a file on its own restores its remembered speed. A new file opened from outside the playlist starts at 1×.
- Paths that are not valid text are left out of `recent.json` instead of failing the save.
- Comparison of recent files is canonical and case-insensitive on Windows (`same_recent_file`). Address identity is literal and case-sensitive, without filesystem lookups.
GOTCHAS:
- macOS uses the core tracker through `RecentTracking`; `RecentTracker.swift` only owns the background queue, the 1 s wait before the first save, the quit wait and `onChange`. `RecentTracking::loaded_file` is `loaded` from the few facts the FFI passes (path, kind, duration, resume position). The system's recent documents (`noteRecent`) skip pictures by media kind and addresses.
- A "Continue watching" open that the core did not resume must seek itself (`Loaded::seek_to`); `cancel_continue` when something else is opened.
- Resume positions and recent progress are separate stores: resume key changes if the file's size or mtime changes.
CHANGE: rule change → `ResumeRules` / `ContinuePolicy` in core, FFI wrapper in `macos/ffi/src/functions.rs`, then check the three app callers; new per-file preference → `FilePrefs` + `ResumeEntry` + `normalized` and FFI record if surfaced by the Mac app. Verify `cargo test -p lanterna-core library::` and `core/tests/integration/resume.rs` (needs libmpv).
SEE: features/log-video, features/network-playback, features/empty-state, features/settings-core, features/playback-engine, features/tracks-subtitles, features/thumbnails
