---
type: Agent Card
title: Tracks and subtitles
description: How audio and subtitle tracks are chosen automatically and by the user, remembered per file, cycled, labelled, loaded from files and kept above the control bar.
tags: [tracks, subtitles, audio, core]
status: active
source_kind: agent-written
timestamp: 2026-12-21T15:04:47+01:00
covers: [core/src/media/tracks.rs, core/src/media/tracks/**, core/src/engine/player/subtitles.rs, windows/src/tracks.rs, windows/src/tracks/**, macos/Sources/Lanterna/tracks/**, macos/Tests/LanternaTests/tracks/**, linux/src/tracks.rs, linux/src/tracks/**, core/tests/integration/tracks_and_settings.rs]
src_hash: 2db65244ce40
---
PURPOSE: pick the right audio and subtitle track the moment a file opens (no decoder restart), let the user change them (menu, S and A keys, load a subtitle file), remember each file's choice, and show tracks with readable labels in the interface language.
ENTRY: core/src/media/tracks.rs `choose_tracks_with_file_prefs`, `next_track_id`, `track_label_parts`, `canonical_language`, `lang_matches`, `preferred_language_options`, `apply_preferred_language`; player side `Shared::apply_choice` (engine/player/load.rs), `Player::select_audio`, `select_subtitle`, `add_subtitle_file`, `replace_external_subtitle`, `set_subtitle_bottom_inset` (engine/player/options.rs). Apps: windows/src/tracks/cycle.rs `cycle_subtitles`, `cycle_audio`, `load_subtitles`; linux/src/tracks/subtitles.rs `toggle_subtitles`, `track_osd` (cycling in linux/src/input/commands.rs); macOS ControlsController+Subtitles.swift `showSubtitleMenu`, TrackCycle.swift.
FLOW:
1. Load: in the `on_preloaded` hook the core parses `track-list` (`parse_tracks`), hides the twin's external audio on merged Insta360 files (`visible_tracks`), reads the file's remembered prefs (`FilePrefs` in the resume store, keyed by the local file identity or exact network address) and calls `choose_tracks_with_file_prefs`; the ids are set as `aid`/`sid`.
2. Choice rules: audio = the file's remembered track if still there, else first match of `audio_languages`, else the `default` track, else the first. Subtitle = remembered choice (Off beats even forced tracks; a remembered Track(id) if present), else by `SubtitleMode`: Off → none; Always → best by `subtitle_languages`; Auto → forced track in the audio language, else none when the audio already is in the preferred subtitle language, else the preferred-language track (non-forced first).
3. User picks: `select_audio(id)` / `select_subtitle(Option<id>)` set `aid`/`sid` and save the choice in the file's prefs (`change_file_preferences`, only for the loaded file). `select_audio` is a no-op for merged Insta360 files (their graph takes the first file's audio).
4. Cycling: `next_track_id(ids, current, allow_off)`: not selected or unknown → first; after the last → None (subtitles) or first (audio). Subtitles cycle off → 1 → … → last → off; audio never goes off. Result shown as an OSD with `track_label_parts`.
5. External files: `add_subtitle_file` runs `sub-add <path> select`; mpv itself finds neighbours (`sub-auto=fuzzy`, `sub-file-paths=subs:Subs:sub:Subtitles`). Generated and translated subtitles use `replace_external_subtitle` (remove old tracks, add new, keep what was selected; features/speech-generation); a complete one is also saved next to the video, so mpv's `sub-auto` loads that copy on the next open, and `replace_external_subtitle` removes any external track whose file has the same bytes as the one it adds (`duplicate_subtitle_files`), keeping a single entry in the list.
6. Settings change: `update_settings` re-runs only the subtitle choice (`rechoose_subtitle`, current audio kept) when subtitle mode or languages change. Audio passthrough updates `audio-spdif` live and keeps the dialogue filter out of the bitstream path.
7. Bar clearance: `set_subtitle_bottom_inset(inset_px, window_height_px)` → `sub-pos` so text and ASS lines rise above the control bar; ASS lines with `\pos` stay.
8. Secondary track: `select_secondary_subtitle` sets `secondary-sid`. `restore_subtitles` re-adds external files by path and picks the second track after FILE_LOADED. Independent delay, position and smaller scale use mpv's secondary options. The position follows the primary's overlay inset.
9. Audio sync: `prepare_subtitle_sync` snapshots loaded file and selected streams → `SyncRequest::run` loads text, pipes ffmpeg 16 kHz mono s16le to WebRTC VAD over the subtitle span with a shift and rate margin, then aligns speech with ALASS (the pipe is `media::tracks::pcm::read_pcm`: ffmpeg to 16 kHz mono s16le, a WAVE fallback when the bundled ffmpeg lacks the raw muxer; the intro search of features/series-playback uses it too) → `apply_subtitle_sync` checks load generation and selected tracks before replacing the primary selection. `undo_subtitle_sync` restores the source and its delay.
DATA:
- `Track{id, kind, title, lang, codec, default, forced, external, albumart}`; `TrackChoice{audio, subtitle}`; `SubtitleTrackChoice::{Off, Track(id)}` in `FilePrefs` (also `audio_track`, `sub_delay`, `audio_delay`, `rotation`, `speed`).
- `TrackPrefs{audio_languages, subtitle_languages, subtitle_mode}` come from `Settings`; a preference keeps ≤ 3 languages (`PREFERRED_LANGUAGES_KEPT`); `PREFERRED_LANGUAGES` = it en fr de es pt ja ko zh ru.
- Subtitle styling in settings: `subtitle_scale` → `sub-scale`; `subtitle_background` → dark `background-box` style (`SubStyle`), mpv's own style restored when off.
- `SubtitlePrefs` in the resume entry stores secondary identity, delay and position, and the synchronized copy's path and source for undo. `subtitles/sync` contains SRT and correction metadata keyed by media identity, audio stream, subtitle source identity and algorithm version.
CONTRACT:
- Language matching accepts ISO 639-1, 639-2 (B and T) and English names, strips region (`pt-BR`); the table `LANGUAGES` holds 25 languages, `TrackLanguage` 20 with interface names (`track_language_key` takes exact codes only).
- Label: language name + title when the title adds something, language alone, title alone, or "Track N" (`TrackLabelParts`); each app words it through its i18n (windows/kit/src/i18n/strings.rs, linux/src/i18n.rs, macOS `Strings.trackLabel`).
- Subtitle extensions for pickers: `SUBTITLE_EXTENSIONS` (features/media-formats).
- macOS exposes the helpers by UniFFI (`nextTrackId`, `preferredLanguageOptions`, `subtitleExtensions`).
RULES:
- Windows queues primary, menu audio and secondary track choices with the active load timestamp and source path.
- Initial track choice happens inside the hook before decoders exist. Restoring added tracks and changing any track preference use the file lock so a load cannot slip between mpv and the store.
- Manual choice always beats automatic; Off is remembered and beats forced.
- Synchronization maps the selected audio by FFmpeg stream index when available, guesses standard frame-rate ratios using overlap scoring, then aligns with split penalty 7. It compares speech overlap at the fit with nearby displaced timings, clips isolated boundary cues and tries a single shift if the split fit fails validation. The SRT copy loses ASS and VTT styling and positioning. Cache hits survive undo.
- Selecting a different primary while a synchronized copy exists updates the per-file selection, including generated and translated paths. Promoting a secondary track to primary clears its remembered secondary slot.
- Any user subtitle choice calls `auto_user_chose_subtitle` (Windows, Linux) so automatic translation does not override it (features/speech-translation).
- Cover art is a video track with `albumart`; it never counts as video (features/audio-mode).
- Per platform:
  - Windows: windows/src/tracks/cycle.rs holds `toggle_subtitles` (C key / CC button: off clears both primary and secondary subtitle tracks and remembers them; on restores the last valid primary and, if it was active, distinct secondary track, keeping a valid remembered secondary and picking the primary fallback among the other tracks when the old primary vanished, or falls back to the first track), load, cycle subtitles (S) and cycle audio (A); picking from the menu is in features/menus; the subtitle lift is computed in windows/src/window/geometry.rs.
  - Windows: tracks/sync.rs runs alignment off the UI and player threads and posts progress, cancellation and completion through `CoreEvent`. The current translation's original can be selected as the second track.
  - macOS: subtitle button opens an `NSMenu` (None + tracks, check mark on the selected one); `SubtitleLift` animates the inset with a display link only during the bar's fade (inset = bar height + margin + 8 pt gap, in backing pixels; PiP uses its own bar sizes); `SubtitleFiles.extensions` feeds the open panel.
  - Linux: `toggle_subtitles` remembers `last_subtitle` and re-selects it (or the first); cycling in input/commands.rs; inset sent from app/controller/recent_files.rs.
GOTCHAS:
- mpv emits no `sid`/`aid` change when the value equals the previous file's: state is set from the choice at FILE_LOADED (features/playback-engine).
- `replace_external_subtitle` blocks on the player: call from a worker thread.
- A language the apps have no interface name for shows its code in capitals.
- `sub-visibility` is set to yes at every load (translation can hide it temporarily).
CHANGE: new language → `LANGUAGES` (matching) and, if offered by name, `TrackLanguage` + each app's strings; new choice rule → `choose_tracks_with_file_prefs` + tests in core/src/media/tracks/tests.rs; new cycle behaviour → `next_track_id` (all three apps call it). Verify: `cargo test -p lanterna-core tracks`; `swift test --filter SubtitleLiftTests`.
SEE: features/playback-engine, features/media-formats, features/settings-core, features/resume-recent, features/speech-generation, features/speech-translation, features/menus, features/controls-bottom-bar, features/i18n, features/audio-mode
