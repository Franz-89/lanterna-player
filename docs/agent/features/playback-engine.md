---
type: Agent Card
title: Playback engine
description: Player facade over libmpv in core: load, transport, options, state snapshot, listener callbacks and the Insta360 slow-playback watch.
tags: [core, playback, mpv]
status: active
source_kind: agent-written
timestamp: 2026-12-22T00:07:14+01:00
covers: [core/src/engine.rs, core/src/engine/player.rs, core/src/engine/player/bitstream.rs, core/src/engine/player/load.rs, core/src/engine/player/transport.rs, core/src/engine/player/options.rs, core/src/engine/player/types.rs, core/src/engine/player/media_info.rs, core/src/engine/player/speed_watch.rs, core/src/engine/player/level.rs, core/src/engine/player/dialogue.rs, core/src/engine/player/view.rs, core/src/engine/player/subtitle_style.rs, core/src/engine/player/tests.rs, core/src/common/time_format.rs, core/src/common/time_format/**, core/tests/integration/playback.rs, core/tests/integration/passthrough.rs]
src_hash: 635f0ab41125
---
PURPOSE: one UI-agnostic `Player` that all three apps drive. It owns one libmpv handle, one event thread, playback state, per-file track/option choice, resume, network source identity, the folder playlist and the 360 view. Apps only draw and marshal callbacks; they never talk to libmpv directly.
ENTRY: `core/src/engine/player.rs` Player::new(PlayerConfig, Arc<dyn PlayerListener>) → Arc<Player>; Player::shutdown (also on Drop)
- `replace_external_subtitle` also drops external subtitle tracks whose file has the same bytes as the one it adds (`sidecar::identical_copies`, features/speech-generation).
- Public API by file: transport.rs (open, open_address, open_files, set_selection, pause, seek, frame step, volume, speed, chapters, folder navigation, screenshot, save_resume_now), statistics.rs (on-demand diagnostics), options.rs (audio/subtitle selection and delay, rotation, fill screen, A-B loop, aspect, subtitle files, update_settings, raw mpv_property/mpv_command, audio_devices, cast_media), view.rs (projection and 360 view), render.rs (GL render API, see integrations/libmpv-render), types.rs (config, state, MediaInfo, listener traits).
- Event thread body (`Shared::run`) lives in events.rs, shared state in state.rs: both owned by system/threading.
FLOW:
1. Player::new loads libmpv from `PlayerConfig::libmpv_path` (MpvLib::load), creates `data_dir` and `data_dir/shader-cache`, builds the option list, creates `Mpv`, adds the dialogue filter if enabled, observes properties (time-pos, duration, pause, volume, mute, speed, aid, sid, eof-reached, paused-for-cache, path, demuxer-cache-time, track-list, audio channel counts), registers the `on_preloaded` hook, then spawns threads `lanterna-events` and `lanterna-view`.
2. Local Player::open → require_file → FolderPlaylist::for_open → Shared::load_plan → load_file: `loadfile ... replace` (with camera options and a split EDL when applicable), bumps `FileCtx::generation`, resets per-file state, starts projection detection on its own thread (`lanterna-detect`), stores the playlist. A failed `loadfile` is `CoreError::OpenRefused` and the playing file keeps its state.
  HTTP(S) Player::open_address → validate → Shared::load_address → load_file with per-file protocol restrictions, clear local playlist and skip disk projection detection.
3. mpv fires `on_preloaded` before any decoder exists → Shared::on_preloaded: waits ≤3 s for detection (DETECT_TIMEOUT, else plays flat), reads `track-list`, applies stored per-file prefs (sub/audio delay, rotation and speed for direct opens), runs `choose_tracks_with_file_prefs` and sets `aid`/`sid`, prepares the dialogue filter, sets the projection, builds `MediaInfo`, sets `file-local-options/start` from the explicitly opened part or the resume store, stores everything in `FileCtx::pending`. Choosing here costs no decoder restart.
4. FILE_LOADED (events.rs) consumes `pending` → listener `on_file_loaded(MediaInfo)`; later property changes → `on_state_changed(PlaybackState)`; end of file → `on_end_of_file(EndReason)`.
5. Insta360 merged files: `speed_watch.rs` samples the clock every 250 ms (WATCH_INTERVAL) and, when the PC cannot keep real time, `on_too_slow` switches to the LRV preview next to the file (`switch_to_preview`) or calls `on_slow_playback`; a failed preview reloads the original (`recover_from_failed_preview`). One action per opened file.
  Windows and Linux ask about full resolution before `Player::open` or `open_files` for eligible explicit LRV opens. The core fallback and playlist transport bypass that Windows confirmation.
DATA:
- `PlaybackState` snapshot (Player::state): path, position, duration, paused, volume, muted, speed, active audio passthrough, address seek/preview eligibility, audio/subtitle track ids, eof_reached, buffering, buffered.
- `MediaInfo`: duration, kind (`MediaKind`), tags, video display size (`video_width` scaled by `demux-par`), `video_rotation` (file metadata + user override via `combined_rotation`), tracks, chapters, resume_position, projection, insta360_* flags (missing twin/lens, preview), `image` (features/image-formats).
- `FileCtx` (state.rs) per loaded file; `V360` for projection/view/level; `ResumeStore` in `data_dir` for positions and per-file prefs (sub_delay, audio_delay, rotation, track choice, speed).
CONTRACT:
- `PlayerListener` callbacks run on the event thread. on_state_changed, on_file_loaded, on_end_of_file and on_error are required. on_address_error defaults to on_error. on_playback_restarted, on_tracks_changed, on_projection_changed and on_slow_playback default to no-ops. Every call goes through `guarded`/`call_listener` to log listener panics and keep the player running.
- `PlayerConfig`: `wid: Some` = mpv draws into a native window (Windows); `render_api: true` = libmpv render API, UI owns the GL context (macOS, Linux); neither = `vo=null`, `ao=null` (tests).
- Consumers: windows/src/video/engine.rs, macos/ffi/src/player.rs (UniFFI wrapper, see integrations/uniffi-bridge), linux/src/app/startup.rs create_player.
- Fixed mpv options: `vo=gpu-next` (replaced by `libmpv` with render API), `osc=no`, `osd-level=0`, `input-default-bindings=no`, `input-vo-keyboard=no`, `keep-open=yes`, `idle=yes`, `audio-display=no`, `sub-auto=fuzzy`, `sub-file-paths=subs:Subs:sub:Subtitles`, `deinterlace=auto`, `terminal=no`. Settings-driven: `hwdec` (`auto-safe`/`no`), `sub-scale`, `audio-device`, `audio-spdif`, `volume`. TLS verification is on. yt-dlp is disabled. `network-timeout` uses the 15 s value shared with thumbnails. Render API adds `vd-lavc-dr=no`.
RULES:
- The subtitle inset setter uses a cached whole-percent value so unchanged calls avoid the file lock and mpv. Primary selections clear a matching secondary preference even when the track was re-added.
- FILE_LOADED restores remembered external tracks and applies the second subtitle under the file lock. The snapshot reports both subtitle IDs.
- Core UI-agnostic; no `unsafe` outside engine/mpv.rs. Bad input returns `CoreError`, never panics (`check_finite`, `path_str` require UTF-8).
- Public methods start with `alive()?`: after shutdown they return `CoreError::Shutdown`.
- Clamps: volume 0..=130, speed 0.25..=4.0, seek position ≥ 0. Seek precision: Default=`absolute`, Keyframes (scrubbing), Exact (on release).
- Resuming on a file parked at its last frame (`keep-open`) restarts it from 0 (`restart_if_finished` asks mpv, not the cached state).
- Playlist steps and same-recording preview swaps carry the active speed. Reopening a file on its own restores its remembered speed. A new file opened from outside the playlist starts at 1×. Only explicit speed changes write preferences.
- Split EDL loads report the first part as the source path and keep one combined duration. `read_media_info` uses the embedded title tag for joined loads and leaves the title unset when the tag is absent, so the apps can display the first part's filename. The explicitly opened later part starts at its offset. The cast query refuses split EDLs because a single on-disk clip cannot serve the recording.
- Resume applies only when `remember_position` is on and duration ≥ the rule minimum (audio uses AUDIO_MIN_RESUME_DURATION); seeks guard the stored position for RESUME_GUARD (3 s); periodic save every SAVE_INTERVAL (15 s).
- Work done for a superseded load is dropped by comparing `generation`. `seek_loaded_file` validates `MediaInfo::loaded_at` and submits an asynchronous seek under the file lock. The event loop logs failed command replies and discards successful replies.
- A manual projection override applies to one recording; the LRV preview and the reload of the original count as the same recording.
- Dialogue filter label `@lanterna-dialogue`: compressor, or centre-weighted stereo downmix when source has >2 channels and output is stereo; re-evaluated when channel counts change.
- Subtitle bottom inset uses `sub-pos` (moves text and ASS alike); `subtitle_pos_for_inset` converts pixels against a 720-high reference margin of 22.
- `hardware_decoding` toggled during a merged Insta360 file is applied on the next ordinary file (`hwdec_resync`).
- `format_clock` (core/src/common/time_format.rs): `mm:ss`, `h:mm:ss` from 1 h, floors, non-finite or negative → `00:00`; `format_clock_compact` shares the formatter without leading zero on minutes (`m:ss` / `h:mm:ss`).
- `Player::is_loaded_at(loaded_at)` tells whether the open file is the load that reported that instant, for requests that must not act on another file (skip seek, next episode).
- Before mpv is touched, `check_playable_file` refuses an unsupported RAW file (`UnsupportedRaw`) and a tracker `.mod`; an AVCHD folder passed to `Player::open` loads its first entry with that recording's EDL.
GOTCHAS:
- The wakeup callback holds only the wake flag and condvar, never `Shared`: dropping the last `Arc<Shared>` inside libmpv's callback would deadlock on its wakeup lock.
- mpv emits no `aid`/`sid` change when the new file's value equals the previous one: state is set from `FileCtx::chosen` at FILE_LOADED.
- Per-file mpv values go through `file-local-options/...` so they reset with the next file.
- `replace_external_subtitle` and `set_ab_loop`-style calls block on the player: call from a worker thread.
- Tests need a libmpv; `core/tests/integration/playback.rs` uses `vo=null`.
- Audio passthrough (`player/bitstream.rs`): each turn of the event loop, while the option is on and a file with a bitstream decoder plays, `check_bitstream` reads `current-ao`. A real device keeps the bitstream; the null output (a lost device) or no output after 3 s (a device that refuses, where mpv stalls) makes `decide` return `Decode`: `audio-spdif` is cleared and the audio track reselected for that load only, so the sound comes back decoded from the same position, `audio_passthrough` is false and the volume works. The saved setting is untouched, it reloads the output (`ao-reload`, the track selection is not touched) and the clearer-dialogue filter, held off for a bitstream, comes back. Choosing another output device or switching the option off and on (`retry_bitstream`) is one new attempt that the watch judges once; the next file (`StartFile`) tries again too. A device change by the system causes no attempt. `audio_passthrough` is true only for an `spdif-*` output on a non-null device. mpv log lines pass through `address::redact_text`.
CHANGE: new transport/option call → the matching file in `engine/player/` (+ `macos/ffi/src/player.rs` wrapper, Windows `video/engine.rs` job, Linux call site); new mpv option at start → Player::new list; new listener hook → types.rs trait with a default body, then each app listener. Verify: `cargo test -p lanterna-core` (integration needs libmpv).
SEE: features/network-playback, features/playback-statistics, features/tracks-subtitles, features/video-360, features/camera-formats, features/screenshots, features/resume-recent, features/playlist, system/threading, integrations/libmpv-api, integrations/libmpv-render, integrations/uniffi-bridge
