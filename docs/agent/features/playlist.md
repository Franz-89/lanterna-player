---
type: Agent Card
title: Playlist
description: Folder or explicit-selection playlist model (order, repeat, shuffle, A-B loop, open selection rules) and the playlist panel on each platform.
tags: [playlist, library, panel]
status: active
source_kind: agent-written
timestamp: 2026-12-21T16:48:45+01:00
covers: [core/src/library/playlist.rs, core/src/library/playlist/**, core/tests/integration/playlist.rs, windows/src/panels/playlist/**, windows/src/panels/playlist.rs, macos/Sources/Lanterna/panels/playlist/**, linux/src/panels/playlist/**, linux/src/panels/playlist.rs]
src_hash: 2443e257cba2
---
PURPOSE: opening one file plays its folder as a playlist (previous/next, repeat, shuffle); several files opened together play in the order received. A side panel (Ctrl+P, ⌘P) lists the files in playing order with the current one marked and lets the user jump.
ENTRY: core `FolderPlaylist::{for_file, from_files, from_selection}` (`core/src/library/playlist.rs`), owned by `Player` (`core/src/engine/player/transport.rs`: `open`, `open_files`, `next_in_folder`, `previous_in_folder`, `play_playlist_item`, `folder_position`); panels `windows/src/panels/playlist/playlist_ui.rs`, `linux/src/panels/playlist/ui.rs`, `macos/Sources/Lanterna/panels/playlist/SettingsController+Playlist.swift`.
FLOW:
1. `FolderPlaylist::for_file(path)`: siblings of the same kind (video or audio) as the opened file, `natural_cmp` order (case-insensitive, digit runs by value: `ep2` < `ep10`), or by (season, episode) when every file parses as an episode (`sort_folder`, `library::series::episode_cmp`: `S01E02` = `1x02` = `Episode 2`, so mixed notations still order); unknown extension selects videos; unreadable folder → one-item playlist.
2. Insta360 pair: the `_10_` file stands for its `_00_` file (one entry; opening either makes `_00_` current, `set_current_path` follows what really plays); LRV previews whose recording is in the folder are hidden, an opened LRV stays listed.
3. Several files: `OpenSelection::from_paths` → `Single` (one path: its folder is the playlist) or `Playlist` (given order, supported extensions only). `prepare_open(paths, OpenSelectionPolicy)` drops directories, non-media files (`media_first`) and missing files (`prune_missing`, unless that leaves nothing).
  Windows offers full resolution when the first played file of a new selection is an eligible LRV; acceptance replaces that entry with the primary file. Burst merges, row activation, stepping and auto-advance go directly through playlist playback without a prompt.
4. Step: `next()` / `previous()` return the new path; wrap only in `Repeat::Folder`. `can_step(position, forward, repeat)` is the one rule for enabling next/previous (media-session controls pass `Repeat::Off`). Repeat `File` is handled by mpv `loop-file`; `Repeat::next` cycles off → file → folder.
5. `set_shuffle(true)`: random order seeded from the clock, current file first, no repeats; `false` restores natural order at the current file.
6. Panel: app opens it from `Player::playlist()` (items in playing order + index); `sync_playlist` replaces rows when the playlist or current file changes; a row click or Enter → `play_playlist_item(index, path)`, ignored when the row path differs from the one given. Windows rows show `series::playlist_label` ("S01E04 · Title") when the file is an episode, else the file name.
7. `AbLoop::advance(position)`: press 1 sets A, 2 sets B (either order), 3 clears; an empty range (< 1 ms) or non-time position is ignored.
DATA: in memory only. `PlaylistInfo` (FFI) = items + index.
CONTRACT: macOS FFI exposes `can_step`, `prepare_open` → `OpenSelection` (`macos/ffi/src/functions.rs`), `Player::playlist`, `play_playlist_item`, `set_shuffle`, `set_repeat`. Windows `step_file` (`windows/src/panels/playlist/step.rs`) and the Mac/Linux controllers use `can_step` and show "first/last file" when it is false.
RULES:
- Pure panel models: row geometry, keyboard selection (Up/Down, Page, Home/End, Tab between the close button and the list), hit testing; drawing separated. Windows `PlaylistPanel` is the model; macOS `PlaylistPanelModel` and Linux `playlist.rs` are ports with the same behaviour.
- Moving the selection with keys plays nothing; Enter or Space on a row does.
- Linux builds accessibility rows only around the visible window (a folder of thousands of files must not make thousands of objects); panel width falls back for narrow (audio) windows.
- The panel does not open in Picture-in-Picture, with no media, or while loading (Windows `open_playlist`).
- Panels share one overlay slot with settings/About/Shortcuts; opening one swaps the content.
- Linux panel rows read "S01E04 · Title" through `library::series::playlist_label`, falling back to the file name.
GOTCHAS:
- Stepping clears the A-B loop, and in audio mode the cover (Windows `step_file`); `play` after `next_in_folder` unpauses because mpv pauses at EOF in keep-open mode.
- Shuffle keeps `natural_indices` to restore order; changing items under it must go through the playlist methods.
- Folders dropped on a window are skipped; there is no open-folder or open-URL (gap on all three platforms).
- macOS playlist names use `episodeLabel(path:)` from the FFI ("S01E04 · Title") and fall back to the file name.
CHANGE: ordering/selection rule → `core/src/library/playlist.rs` + `playlist/tests.rs`; new panel behaviour → change all three panel models and their tests (`playlist_panel/tests.rs`, `panels/playlist/tests.rs`, Mac `PlaylistModel`). Verify `cargo test -p lanterna-core library::playlist`.
SEE: features/series-playback, features/playback-engine, features/network-playback, features/media-formats, features/panels-scaffold, features/settings-panel-macos, features/camera-formats, features/media-session
