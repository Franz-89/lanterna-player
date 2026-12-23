---
type: Agent Card
title: Playlist
description: Folder or explicit-selection playlist model (order, repeat, shuffle, A-B loop, open selection rules) and the playlist panel on each platform.
tags: [playlist, library, panel]
status: active
source_kind: agent-written
timestamp: 2026-12-23T13:11:12+01:00
covers: [core/src/library/playlist.rs, core/src/library/playlist/**, core/tests/integration/playlist.rs, windows/src/panels/playlist/**, windows/src/panels/playlist.rs, macos/Sources/Lanterna/panels/playlist/**, linux/src/panels/playlist/**, linux/src/panels/playlist.rs]
src_hash: c5c21e5f6349
---
PURPOSE: opening one file plays its folder as a playlist (previous/next, repeat, shuffle); several files opened together play in the order received. A side panel (Ctrl+P, ⌘P) lists the files in playing order with the current one marked and lets the user jump.
ENTRY: core `FolderPlaylist::{for_file, from_files, from_selection}` (`core/src/library/playlist.rs`), owned by `Player` (`core/src/engine/player/transport.rs`: `open`, `open_files`, `next_in_folder`, `previous_in_folder`, `play_playlist_item`, `folder_position`); panels `windows/src/panels/playlist/playlist_ui.rs`, `linux/src/panels/playlist/ui.rs`, `macos/Sources/Lanterna/panels/playlist/SettingsController+Playlist.swift`.
FLOW:
1. `FolderPlaylist::for_file(path)`: siblings of the same kind (video or audio) as the opened file, `natural_cmp` order (case-insensitive, digit runs by value: `ep2` < `ep10`), or by (season, episode) when every file parses as an episode (`sort_folder`, `library::series::episode_cmp`: `S01E02` = `1x02` = `Episode 2`, so mixed notations still order); unknown extension selects videos; unreadable folder → one-item playlist.
2. Split GoPro, DJI and Insta360 recordings appear once per contiguous playable run in folder and explicit playlists. The first file names the row. Opening a later part selects that row and starts at the part's offset. Insta360 pair: the `_10_` file stands for its `_00_` file. `set_current_path` follows the played part or lens within the current recording. The folder playlist hides LRV previews whose recording is in the folder and keeps an explicitly opened LRV.
3. Several files: `OpenSelection::from_paths` → `Single` (one path: its folder is the playlist) or `Playlist` (given order, supported extensions only). `prepare_open(paths, OpenSelectionPolicy)` drops directories, non-media files (`media_first`) and missing files (`prune_missing`, unless that leaves nothing). Addresses and files are told apart first by `split_addresses(paths) -> (OpenTarget, Option<OpenNotice>)`, the one rule of all three apps: files win over addresses (notice "cannot open an address together with files"), several addresses open the first (notice "cannot open more than one address at a time"); an address never joins a playlist and is not pruned as a missing file. the notice is shown on screen as a warning and playback goes on (Windows `CoreEvent::OpenNotice`, Linux the error notice, macOS an OSD warning once the window is up, for command-line paths via `split_open_request`); Finder and drops hand over file URLs only. `for_selected_open` keeps the first selected part for playback, and `from_selection` keeps the current recording when updating the list.
  Windows offers full resolution when the first played file of a new selection is an eligible LRV; acceptance replaces that entry with the primary file. Burst merges, row activation, stepping and auto-advance go directly through playlist playback without a prompt.
4. Step: `next()` / `previous()` return the new path; wrap only in `Repeat::Folder`. `can_step(position, forward, repeat)` is the one rule for enabling next/previous (media-session controls pass `Repeat::Off`). Repeat `File` is handled by mpv `loop-file`; `Repeat::next` cycles off → file → folder.
5. `set_shuffle(true)`: random order seeded from the clock, current file first, no repeats; `false` restores natural order at the current file.
6. Panel: app opens it from `Player::playlist()` (items in playing order + index); `sync_playlist` replaces rows when the playlist or current file changes; a row click or Enter → `play_playlist_item(index, path)`, ignored when the row path differs from the one given. Windows rows show `series::playlist_label` ("S01E04 · Title") when the file is an episode, else the file name.
7. `AbLoop::advance(position)`: press 1 sets A, 2 sets B (either order), 3 clears; an empty range (< 1 ms) or non-time position is ignored.
- A model groups only with models; a folder of models steps like a folder of pictures. A model that fails to load (`UnsupportedModel`, `InvalidModel`, missing) is reported as an error and the index stays on the failing entry like an unplayable picture (the next step goes past it); the open model keeps showing. A selection whose first entry is an unreadable model opens the next entry that works (`Player::open_files`).
DATA: in memory only. `PlaylistInfo` (FFI) = items + index.
CONTRACT: macOS FFI exposes `can_step`, `prepare_open` → `OpenSelection` (`macos/ffi/src/functions.rs`), `Player::playlist`, `play_playlist_item`, `set_shuffle`, `set_repeat`. Windows `step_file` (`windows/src/panels/playlist/step.rs`) and the Mac/Linux controllers use `can_step` and show "first/last file" when it is false.
RULES:
- A file that ends stays on its last frame (replay button), however the playlist was made (command line, file manager, Open dialog, folder). The next file starts by itself only with Repeat folder, the next-episode rule of a series, the sleep timer's "end of the playlist" or a slideshow (features/series-playback, `decide_file_end`).
- `MediaKind::queues_with(candidate)` (formats.rs): photo opened → photos and videos of the folder; video → videos only; audio → audio only. A selection or drop with audio files leaves its images out (album cover, `album_cover_filter`). A path with an unknown extension opens as `playback_kind_of_path` (video).
- Pure panel models: row geometry, keyboard selection (Up/Down, Page, Home/End, Tab between the close button and the list), hit testing; drawing separated. Windows `PlaylistPanel` is the model; macOS `PlaylistPanelModel` and Linux `playlist.rs` are ports with the same behaviour.
- Moving the selection with keys plays nothing; Enter or Space on a row does.
- Linux builds accessibility rows only around the visible window (a folder of thousands of files must not make thousands of objects); panel width falls back for narrow (audio) windows.
- The panel does not open in Picture-in-Picture, with no media, or while loading (Windows `open_playlist`).
- Panels share one overlay slot with settings/About/Shortcuts; opening one swaps the content.
- The panel rows of Windows and Linux read "S01E04 · Title" through `library::series::playlist_label`, falling back to the file name.
GOTCHAS:
- Stepping clears the A-B loop, and the cover of a file whose artwork is a cover (Windows `step_file`); mpv pauses at EOF in keep-open mode, so core `load_file` unpauses when the file it replaces had ended (a pause of the user stays); `play` after `next_in_folder` also unpauses a file that had not ended.
- Shuffle keeps `natural_indices` to restore order; changing items under it must go through the playlist methods.
- Folders dropped on a window are skipped; there is no open-folder or open-URL (gap on all three platforms).
- macOS playlist names use `episodeLabel(path:)` from the FFI ("S01E04 · Title") and fall back to the file name.
- AVCHD folders: `prepare_open` only stats paths (extension and directory test, safe on a UI thread) and keeps folders; `Player::open(folder)` and `FolderPlaylist::for_selected_open` expand it to its clips in recording order (features/camera-formats); `for_open` on one `.MTS` of such a structure uses the same list and the recording's first clip. `.mod` tracker files are left out of every list by content.
CHANGE: ordering/selection rule → `core/src/library/playlist.rs` + `playlist/tests.rs`; new panel behaviour → core `panels::playlist` (Windows, Linux) and the Mac `PlaylistModel`, with their tests. Verify `cargo test -p lanterna-core library::playlist`.
SEE: features/panel-models, features/series-playback, features/playback-engine, features/network-playback, features/media-formats, features/panels-scaffold, features/settings-panel-macos, features/camera-formats, features/media-session
