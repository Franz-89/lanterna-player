---
type: Agent Card
title: Settings panel (Windows)
description: Windows settings overlay panel, its rows and changes, and the playback menu preferences kept beside it.
tags: [settings, windows, panel]
status: active
source_kind: agent-written
timestamp: 2026-12-25T21:31:46+01:00
covers: [windows/src/panels/settings/**, windows/src/panels/settings.rs]
src_hash: 140270ec59b3
---
PURPOSE: the in-window settings panel (overlay on the right edge, Ctrl+,) where Windows users edit `Settings`; every change applies at once and is saved. Windows-specific rows include updates and audio passthrough under Audio.
ENTRY: `Ui::toggle_settings` / `open_settings` in `windows/src/panels/settings/settings_ui.rs`; model, rows and `apply_change` are core's (`panels::settings`, features/panel-models); `settings_panel.rs` measures the texts and draws.
FLOW:
1. `open_settings` → `settings_rows()` builds `Vec<Row>` from `App.settings` (speech-model disk size from a cached folder walk, hardware and calibration view models) → `SettingsPanel::set_rows`.
2. Pointer/keys: `settings_hover`, `settings_button_down/up`, `settings_wheel`, `settings_key` (shared overlay input in `windows/src/panels/overlay_input.rs`) → panel `click` / `key` / `choose` / `step` → `Outcome::{Close, Changed(Change)}`.
3. `settings_outcome`: special rows first (`SpeechSpace` delete models, `UpdateCheck` check now, `ProcessorCheck` rerun calibration); otherwise `apply_change(&mut settings, change)` → side effects per row (window size refit, translate-auto opt-in/out, clearer-dialogue notice, remember-recent off clears the list) → `commit_settings(live)`, which also tells the speech controller.
4. `commit_settings`: `engine.run("update settings", p.update_settings(new))` then `Settings::save(config_dir)`; `live = false` for the interface-language row, which instead calls `change_ui_language` (rebuilds text, menus, panels).
5. `preferences.rs` holds playback menu actions that sit in the same module: A-B loop, fill screen, rotation, shuffle, repeat, delays, clearer dialogue, audio-device list and the remembered-device check; file prefs go through the core resume store.
DATA: `Settings` (see settings-core). Row ids in `RowId` have fixed numeric values (UI Automation ids stay stable when the display order changes; gaps 17-18 are unused). Headings: Playback (`RememberPosition`), Audio, Subtitles, Window (`UiLanguage`).
CONTRACT: the model knows nothing of windows or the player; the app feeds values (`SettingsFacts`) and applies `Change`s. UI Automation tree from the parts of the panel (`windows/src/a11y/bridge/settings.rs`).
RULES:
- `close_settings` releases gear capture before clearing overlay flags and restores the gear button as the logical focus target when available, with a separate keyboard ring state. Closing the compositor overlay restores the series button layout.
- `RowId::AudioPassthrough` applies `Settings::audio_passthrough` live and persists it. The row explains the receiver and dialogue-filter behavior.
- Statistics, the picture information (features/image-info) and Phone remote use the row model with their own titles and actions. Phone remote has a QR drawing row, link and code, and connected peer addresses. Settings rebuilds only update the Settings view.
- Interface-language row: option 0 = automatic (`ui_language = None`), then one option per bundled language shown by its own name.
- `CastAutoSearch` (id 112) is a switch above `CastQuality` for `cast_auto_search`; a change calls `on_cast_search_timer`, which searches at once when it is on (features/cast-ui-windows).
- `SaveSubtitles` (id 110) is a switch under `TranslateAuto` for `save_subtitles_next_to_video`; it needs no side effect beyond `commit_settings`.
- `AutoUpdate` stores `Some(bool)`; `UpdateCheck` ignores the 24 h wait and the automatic setting. Updates exist on Windows only.
- Heights of wrapped notes are measured with DirectWrite (`note_height`) when the rows are set, not when they are drawn; core keeps the ones it has (features/panel-models).
- No save when `opts.measure` (benchmark runs must not touch the user's settings).
GOTCHAS:
- Playback rows `RowId::SkipIntro` (segmented Ask/Automatic/Never, `SKIP_MODES`) and `RowId::AutoNextEpisode` (switch) follow the settings keys of features/series-playback; ids 100 and 101.
- Changing a row's order is safe; changing a `RowId` number is not (automation ids).
- Rebuilding rows on every speech-model progress event must not walk the models folder: `SPACE` cache re-measures when the panel opens, after 3 s, and for 120 s after a delete.
- `refresh_settings_rows` checks the active overlay kind before changing rows.
- `ui_settings.rs` is the compositor side (rect, hit test, px conversion), not logic.
- `App::set_log_colors` and `read_file_preferences` (`panels/settings/preferences.rs`) set and read back the log colour choice of the open file on the engine worker.
CHANGE: new row → core (features/panel-models); a side effect of its change → `settings_outcome`. Verify `cargo test -p lanterna-core panels::settings` and `cargo test -p lanterna` in `windows/`.
SEE: features/panel-models, features/series-playback, features/playback-statistics, features/settings-core, features/i18n, features/theme, features/panels-scaffold, features/windows-updates, features/speech-ui-windows
