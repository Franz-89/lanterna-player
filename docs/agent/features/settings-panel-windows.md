---
type: Agent Card
title: Settings panel (Windows)
description: Windows settings overlay panel, its rows and changes, and the playback menu preferences kept beside it.
tags: [settings, windows, panel]
status: active
source_kind: agent-written
timestamp: 2026-12-22T19:58:15+01:00
covers: [windows/src/panels/settings/**, windows/src/panels/settings.rs]
src_hash: 9dbcc6a92e3e
---
PURPOSE: the in-window settings panel (overlay on the right edge, Ctrl+,) where Windows users edit `Settings`; every change applies at once and is saved. Windows-specific rows include updates and audio passthrough under Audio.
ENTRY: `Ui::toggle_settings` / `open_settings` in `windows/src/panels/settings/settings_ui.rs`; panel model `settings_panel::SettingsPanel` in `settings_panel.rs`; rows built by `rows::*`, applied by `settings_panel::apply_change`.
FLOW:
1. `open_settings` → `settings_rows()` builds `Vec<Row>` from `App.settings` (speech-model disk size from a cached folder walk, hardware and calibration view models) → `SettingsPanel::set_rows`.
2. Pointer/keys: `settings_hover`, `settings_button_down/up`, `settings_wheel`, `settings_key` (shared overlay input in `windows/src/panels/overlay_input.rs`) → panel `click` / `key` / `choose` / `step` → `Outcome::{Close, Changed(Change)}`.
3. `settings_outcome`: special rows first (`SpeechSpace` delete models, `UpdateCheck` check now, `ProcessorCheck` rerun calibration); otherwise `apply_change(&mut settings, change)` → side effects per row (subtitle mode recheck, translation engine refresh, window size refit, translate-auto enable/off, clearer-dialogue notice, remember-recent off clears the list) → `commit_settings(live)`.
4. `commit_settings`: `engine.run("update settings", p.update_settings(new))` then `Settings::save(config_dir)`; `live = false` for the interface-language row, which instead calls `change_ui_language` (rebuilds text, menus, panels).
5. `preferences.rs` holds playback menu actions that sit in the same module: A-B loop, fill screen, rotation, shuffle, repeat, delays, clearer dialogue, audio-device list and the remembered-device check; file prefs go through the core resume store.
DATA: `Settings` (see settings-core). Row ids in `RowId` have fixed numeric values (UI Automation ids stay stable when the display order changes; gaps 17-18 are unused). Headings: Playback (`RememberPosition`), Audio, Subtitles, Window (`UiLanguage`).
CONTRACT: panel is pure: knows nothing of windows or the player; the app feeds values and applies `Change`s. Text from `strings::Key` (see i18n). UI automation tree from `settings_panel` parts. Value tables in `values.rs`: the numeric ones (`SEEK_STEPS`, `VOLUME_STEPS`, the slideshow intervals with `slideshow_interval_values`) are core `settings::choices` re-exported (features/settings-core), with `MODES`, `WINDOW_SIZES`, `CAST_QUALITIES` and the model lists as `(value, text key)` pairs in the display order of the core lists, `LANGUAGES` from core `PREFERRED_LANGUAGES`, `UI_LANGUAGES` from `lanterna_kit::strings`.
RULES:
- `close_settings` releases gear capture before clearing overlay flags and restores the gear button as the logical focus target when available, with a separate keyboard ring state. Closing the compositor overlay restores the series button layout.
- `RowId::AudioPassthrough` applies `Settings::audio_passthrough` live and persists it. The row explains the receiver and dialogue-filter behavior.
- Statistics, the picture information (features/image-info) and Phone remote use the row model with their own titles and actions. Phone remote has a QR drawing row, link and code, and connected peer addresses. Settings rebuilds only update the Settings view.
- Interface-language row: option 0 = automatic (`ui_language = None`), then one option per bundled language shown by its own name.
- `SaveSubtitles` (id 110) is a switch under `TranslateAuto` for `save_subtitles_next_to_video`; it needs no side effect beyond `commit_settings`.
- `AutoUpdate` stores `Some(bool)`; `UpdateCheck` ignores the 24 h wait and the automatic setting. Updates exist on Windows only.
- Row heights of wrapped notes are measured with DirectWrite and cached per (text, width, language); the cache is bounded (512 entries).
- No save when `opts.measure` (benchmark runs must not touch the user's settings).
GOTCHAS:
- Playback rows `RowId::SkipIntro` (segmented Ask/Automatic/Never, `values::SKIP_MODES`) and `RowId::AutoNextEpisode` (switch) follow the settings keys of features/series-playback; ids 100 and 101.
- Changing a row's order is safe; changing a `RowId` number is not (automation ids).
- Rebuilding rows on every speech-model progress event must not walk the models folder: `SPACE` cache re-measures when the panel opens, after 3 s, and for 120 s after a delete.
- `refresh_settings_rows` checks the active overlay kind before changing rows.
- `ui_settings.rs` is the compositor side (rect, hit test, px conversion), not logic.
- `App::set_log_colors` and `read_file_preferences` (`panels/settings/preferences.rs`) set and read back the log colour choice of the open file on the engine worker.
CHANGE: new row → `RowId` + `rows.rs` (build + `apply_change`) + `values.rs` if it has choices + strings in `shared/i18n` (all 10 languages) + a case in `settings_panel/tests.rs`; add the setting in core first (see settings-core). Verify `cargo test -p lanterna settings_panel` in `windows/`.
SEE: features/series-playback, features/playback-statistics, features/settings-core, features/i18n, features/theme, features/panels-scaffold, features/windows-updates, features/speech-ui-windows
