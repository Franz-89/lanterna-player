---
type: Agent Card
title: Settings core
description: Persisted settings file with lenient load, round-trip of unknown keys, UI-language matching, window geometry rules and the macOS mirrors.
tags: [settings, window, i18n]
status: active
source_kind: agent-written
timestamp: 2026-12-22T18:34:53+01:00
covers: [core/src/settings.rs, core/src/settings/**, macos/ffi/src/settings.rs, macos/ffi/src/ui_language.rs, macos/Sources/Lanterna/platform/AppSettingsFile.swift]
src_hash: 9362a5c3b9f4
---
PURPOSE: one settings model and one file (`settings.toml`) for all three apps, plus the pure rules for interface-language choice and window size/placement so every app decides the same. A file written by a newer or older version must never lose data when another version saves it.
ENTRY: `lanterna_core::Settings::{load, load_with_language, parse_lenient, save, for_language}`; `settings::ui_language::{match_ui_language, choose_ui_language}`; `common::window_geometry::*`; macOS FFI `load_settings` / `save_settings` in `macos/ffi/src/functions.rs`.
FLOW:
1. Start: Windows `windows/src/main.rs` → `Settings::load_with_language(config_dir, os_language)`; macOS `AppSettingsFile::load` → FFI `load_settings`; Linux `controller::load_settings` (`linux/src/app/controller.rs`) → `parse_lenient` directly, no disk write.
2. `load_with_language`: sweep stale `*.tmp` (`sweep_stale_tmp`, older than 1 h) → read → `parse_lenient`. Missing file → `for_language` defaults, written. Not TOML at all → file renamed `settings.toml.bad`, defaults written.
3. `parse_lenient`: try strict `toml::from_str`. Fallback applies each key over the defaults one by one; a key whose value does not fit (wrong type, enum choice from a newer version) keeps its default and is returned as dropped.
4. `Preserved` (field `Settings::preserved`) keeps `unknown` keys (not serialised back by this version) and `dropped` triples (key, raw value, substituted default). a key the file holds that this version does not know is kept even when every other key parses; `to_toml` writes unknown keys back as found; a dropped key is written back raw only if the table still holds the substituted default, i.e. the user did not change that setting since.
5. `save` → `write_atomic` (temp file + rename). Refuses to save when the file exists but cannot be opened (unreadable ≠ missing): this session's defaults must not replace settings that failed to load.
6. Language: `choose_ui_language(setting, installer, system, bundled, fallback)` order setting → installer value (Windows installer) → system list → fallback; `match_ui_language` is case-insensitive, `_` = `-`, every `pt-*` → `pt-BR`, simplified `zh-*` → `zh-Hans`, `zh-TW/HK/MO/Hant*` match nothing.
7. Window: apps measure screens/videos, call the pure functions with a policy struct; Windows device px, Linux logical px, macOS points; `DeviceSnap`, `WholePixels`, `Precision`, `PipLimits`, `RestorePolicy` carry the per-app rounding differences.
DATA: `settings.toml` in `default_dirs().config_dir` (`%APPDATA%\Lanterna`, `~/Library/Application Support/Lanterna`, XDG). Keys with a default, including `audio_passthrough = false`, `skip_intro = ask`, `auto_next_episode = true`, `sleep_action = pause` (features/series-playback); `save_subtitles_next_to_video = true` (complete AI subtitles are copied next to the video; each app copies it into the speech run configs when a run starts, features/speech-generation); `ui_language: None` until the user picks one; `auto_update: None` follows the installer; `window: Option<WindowGeometry>` last field (TOML tables must follow plain values); `cast_known_tvs` capped at `MAX_KNOWN_TVS` = 8. `Preserved` has an always-equal `PartialEq`, so two settings compare equal whatever they carry.
CONTRACT: macOS `Settings` (UniFFI record) mirrors only the fields the Mac UI shows; `overlay(base)` lays them over the full core settings, so unmirrored fields (cast, `audio_passthrough`, `skip_intro`, `auto_next_episode`, `sleep_action`, `credentials_cleaned`, `translation_cpu_check`, `preserved`) keep their stored value. `save_settings_in` re-reads the file under `SETTINGS_FILE` lock as base. FFI `window_rules.rs` exports `saved_window_is_usable`, `window_to_remember`, `pip_aspect`; `ui_language.rs` exports the two language functions with the bundled codes passed from Swift. Values and lists: `settings::choices` is the one definition of the values and lists the settings and menus offer, in display order: `SEEK_STEPS`, `VOLUME_STEPS`, `SLIDESHOW_INTERVALS` with `slideshow_choices(current)` (an unlisted value goes in sorted), `RECENT_MENU_LIMIT`, `DELAY_STEP_SUB_MS`, `DELAY_STEP_AUDIO_MS`, and the enum lists (the order; the apps build their rows from them and give each value its text with an exhaustive `match`, macOS through the `offered_*` exports) `SUBTITLE_MODES`, `SKIP_MODES`, `WINDOW_SIZES`, `CAST_QUALITIES`, `SPEECH_MODELS`, `TRANSLATION_MODELS`. Windows and Linux use the numbers directly and keep `(value, text key)` pairs in the same order; macOS reads the numbers through `offered_*` exports in `macos/ffi/src/functions.rs`.
RULES:
- Missing key → default; unknown key ignored but preserved; bad value → default for that key only, never the whole file.
- Defaults for track languages are `[<OS language>, "en"]`, taken from the shell-supplied language (`it`, `it-IT`, `ita`), else `LC_ALL`/`LANG`, else `en`; used only when creating defaults, never for an existing file.
- `physical_scale`: Half 0.5, Original 1, Double 2, Custom none (window left as is).
- `pip_aspect`: non-finite or ≤ 0 → 16:9, otherwise clamped to 1:4..4:1, same on every platform.
- `restore_geometry` ignores saved windows that are too small/large or not at least half on a screen (Linux skips the screen check: compositor places windows).
- `remember_geometry`: saves the normal video window as it was before audio window, PiP or full screen (that priority); audio window with no earlier video window saves nothing.
GOTCHAS:
- Settings are saved from several places (panel change, volume, window on close); never write the file with a struct built from defaults on the Mac, go through `save_settings`.
- `Settings` is `#[serde(default)]` at struct level, so a new field only needs a value in `Default`; enum variants added later make older versions drop the key (and preserve it), so keep variant names stable.
- Linux `load_settings` writes nothing, so `--measure` runs and forwarding launches never create or rewrite the file; the first real save sets an invalid file aside.
- Settings equality ignores `preserved`: a changed-settings check cannot detect it.
- The macOS FFI `Settings` mirror carries `skip_intro`, `auto_next_episode` and `sleep_action`; a new field must be added to the struct, `From<lc::Settings>` and `overlay` in macos/ffi/src/settings.rs.
CHANGE: new setting → `Settings` field + `Default` in `core/src/settings.rs`, mirror field and both `From`/`overlay` in `macos/ffi/src/settings.rs` (only if the Mac shows it), row in each panel (see settings-panel-*), tests in `core/src/settings/tests.rs`. New window rule → `window_geometry.rs` + `tests.rs`, then each app's caller; Mac through `window_rules.rs`. Verify `cargo test -p lanterna-core settings` and `window_geometry`.
SEE: features/series-playback, features/settings-panel-windows, features/settings-panel-macos, features/settings-panel-linux, features/i18n, features/resume-recent, integrations/uniffi-bridge
