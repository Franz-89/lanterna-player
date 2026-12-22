---
type: Agent Card
title: Settings panel (Linux)
description: Linux GTK settings side panel (pure model drawn on a layer), its rows, delayed save, and the playback option helpers in the same folder.
tags: [settings, linux, panel]
status: active
source_kind: agent-written
timestamp: 2026-12-23T00:52:51+01:00
covers: [linux/src/panels/settings/**, linux/src/panels/settings.rs]
src_hash: b770174da72f
---
PURPOSE: the settings side panel of the GTK app (Ctrl+,): same rows and keyboard model as the Windows panel, drawn by the shared panel layer, with no updater rows. Changes apply to the player at once and are written to `settings.toml` after a short delay.
ENTRY: `Inner::toggle_settings` / `open_settings` in `linux/src/panels/ui.rs`; model `settings::SettingsPanel` (`linux/src/panels/settings.rs`, `settings/panel.rs`); rows `settings/rows.rs`; change `settings::apply_change`; outcome `Inner::settings_outcome` in `linux/src/panels/ui/outcomes.rs`.
FLOW:
1. `open_settings` builds `SettingsPanel` from the controller's settings, speech-model bytes and the hardware `ModelsView` (`models_view.rs`: graphics card, processor check, per-model detail lines) → shown through the shared `Panel` (`linux/src/panels/panel.rs`).
2. Pointer/keys (`panels/ui/pointer.rs`, `keyboard.rs`) → `choose` / `step` / click → `Outcome::{None, Close, Changed(Change)}`.
3. `settings_outcome`: buttons first (`SpeechSpace` deletes models, `ProcessorCheck` re-measures, `TranslateAuto` opt-in/out); otherwise `apply_change(&mut current, change)` → if the language changed `apply_language` (relabels menus, empty window, OSD, tooltip, footnote) → `refresh_settings_rows_for` → `Controller::update_settings` (`linux/src/app/controller/settings.rs`) → the speech controller hears of the change (`speech_surroundings_changed`) → clearer-dialogue notice.
4. `update_settings` runs `p.update_settings` on the engine thread, then `schedule_save`: one timer of `SAVE_DELAY` (1 s) → `write_settings` → `Settings::save`.
5. `settings/options.rs` and `settings/video_ui.rs` are the playback options reached from keys and the menu (delays, repeat, clearer dialogue, subtitle look, audio device, clear recent; fill screen, rotation, A-B loop, shuffle), each ending in `change_settings` or a core call; they mirror `windows/src/panels/settings/preferences.rs`.
DATA: `Settings` (see settings-core). `RowId` order is display order. Footnote text is measured per language and its height feeds the scroll extent (`set_footnote_height`).
CONTRACT: the panel model is GTK-free (testable); `settings/draw.rs` and `panel.rs` paint. Value tables in `labels.rs` (the numeric ones, `SEEK_STEPS`, `VOLUME_STEPS` and the slideshow intervals, are core `settings::choices` re-exported; cast qualities, window sizes, language lists from core `PREFERRED_LANGUAGES`). Text from `i18n::Key` (see i18n).
RULES:
- Interface-language row: automatic (None) then each bundled language by its own name; a change calls `i18n::apply_setting` before the rows are rebuilt so they appear in the new language.
- `AudioPassthrough` is a switch right after `ClearerDialogue` (`SettingPassthrough`, hint `SettingPassthroughHint`) on the generic change path.
- `SettingsPanel.kind` is `Settings`, `Statistics`, `ImageInfo` or `Remote`; the statistics and picture information panels reuse the rows, scrolling and drawing with their own title and no footnote, and `toggle_settings` / `refresh_settings_rows_for` only touch `Settings`.
- `SaveSubtitles` is a switch right after `TranslateAuto` for `save_subtitles_next_to_video`; it takes the generic change path (`update_settings`, delayed save). In a Flatpak whose `/.flatpak-info` grants no write access to the user's files (`platform::sandbox::can_write_beside_videos`) it is an info row saying it is unavailable there (`SettingSaveSubtitlesSandboxed`). `refresh_settings_rows_for` reads the disk and `/proc` only while the settings panel is showing.
- Not persisted when `persist` is false (`--measure`, forwarding launch); a settings file that failed to parse is renamed `settings.toml.bad` by the first save (`invalid_file` flag).
- No update rows (Flatpak/package manager updates); `Settings.auto_update` is unused here.
- Rows `SkipIntro` (segmented Ask/Auto/Never over `SKIP_MODES`) and `AutoNextEpisode` (switch) follow Seek step; a change reaches the running series state through `Update::Settings`.
GOTCHAS:
- `begin_loading` (panels/settings/video_ui.rs) also closes an open gear panel, which belongs to the file being replaced, and tells the speech controller; `end_loading_request` tells it that the request came to nothing.
- Panel code is shared with About/Shortcuts/Playlist through `Panel` (see panels-scaffold); `panel_open` and `sync_subtitle_inset` keep subtitles above the bar while a panel is open.
- `video_ui.rs` and `options.rs` carry Windows-menu behaviour: change both platforms' messages together when wording changes.
- Final save on exit goes through `save_on_close(window)` in `recent_files.rs` (which also stores the window geometry).
- Phone remote panel: `PanelKind::Remote` rows `RemoteQr`, `RemoteAddress` (Copy link), `RemoteCode`, `RemoteStop` (Turn off); built by `remote::panel::remote_rows`, opens on the link row, no footnote.
- `Inner::set_log_colors` (`panels/settings/video_ui.rs`) forwards the Video menu's log colour choice to the controller when the profile allows it.
CHANGE: new row → `RowId` + `rows.rs` + `apply_change` + labels + strings in `shared/i18n` + `settings/tests.rs`; core field first (see settings-core). Verify `cargo test -p lanterna-linux settings` from `linux/`.
SEE: features/settings-core, features/settings-panel-windows, features/i18n, features/panels-scaffold, features/speech-ui-linux, features/app-lifecycle
