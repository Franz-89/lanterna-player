---
type: Agent Card
title: Settings panel (macOS)
description: macOS settings overlay panel in Swift, its rows and changes, the shared overlay slot, and the helpers for delays, repeat modes and recent rows.
tags: [settings, macos, panel]
status: active
source_kind: agent-written
timestamp: 2026-12-25T05:09:06+01:00
covers: [macos/Sources/Lanterna/panels/settings/**, macos/Tests/LanternaTests/panels/settings/**]
src_hash: 5641756462bb
---
PURPOSE: the settings overlay of the Mac app (⌘,), the rows of core (features/panel-models) in a Swift panel, minus the update and processor-check rows. Changes apply at once and the file is written. It is an overlay on the video window, not a separate window.
ENTRY: `SettingsController.toggle` / `open` / `close` in `macos/Sources/Lanterna/panels/settings/SettingsController.swift`; rows `SettingsRows.rows(for:hardware:speechBytes:)`; change `SettingsRows.apply(_:to:)` (both thin calls to core through the bridge); save `PlayerController.updateSettings` (`macos/Sources/Lanterna/app/PlayerController.swift`) → `AppSettingsFile.save`.
FLOW:
1. `open` builds `SettingsPanelView` on first use (never at launch) from `SettingsRows.rows(for: settings)`; `SettingsPanelModel` (`SettingsModel.swift`) holds layout, hit testing and focus; `SettingsPanelView`/`SettingsContentView` only paint (glass layer shared via `panels/GlassPanelView.swift`).
2. Pointer/keys → model → `SettingsOutcome` → `SettingsContentView.apply` → controller → `SettingsRows.apply(change, to: &settings)`; when it returns true, `PlayerController.updateSettings(new)`. Every change of the settings, from the panel, a key or a menu, ends in `onSettingsChanged`, and the open settings rows are drawn again in place (`SettingsController.settingsChanged`).
3. `updateSettings`: stores settings, tells speech (`settingsChanged`), posts `.lanternaSphereChanged` when `levelHorizon` changed, `player.updateSettings` on the player queue, then `AppSettingsFile.save(new)`, which hands the settings to a `LatestWriter` (background queue, newest value only; log on failure, app keeps running). `AppSettingsFile.flush()` runs at quit, on log out and on a signal, so the last change is on disk.
4. 260 ms fade and slide (`animate(to:)`, display link; a request while it runs only changes the target, so the panel reverses from where it is); `SettingsLayout` reserves `settingsW + settingsInset` of width from the video area, dims bar and empty state while open.
5. Interface language: `languageChanged()` rebuilds rows and the About, Playlist and Shortcuts panels in the new language.
DATA: `Settings` is the UniFFI mirror (see settings-core). File: `settings.toml` via `AppSettingsFile.load` (first-run defaults from `SystemLanguage.current`). `SettingsRowID` is the bridge's `RowId`; headings: Playback (`rememberPosition`), Audio, Subtitles, Window (`uiLanguage`).
CONTRACT: `SettingsController` shares one overlay slot with About, Shortcuts and Playlist (`content: Content`, including `.statistics`, `.imageInfo` (features/image-info), `.convert` (features/file-conversion, which takes its own keys) and `.remote`, the phone remote panel: `openRemote(rows:)`, rows from `PhoneRemoteRows`, plain-text note rows and the QR row via `SettingsRow.isNote` / `qr` / `detail`): opening one while another shows swaps content in place, no new animation; Esc, keys and outside click work for all. `PlaybackPrefs.swift` holds `DelayFormat` (ms steps from core `settings::choices`, signed text from core `delay_ms`), `SubtitleSizes`, `RepeatModes` (next via FFI `repeatNext`), `RecentRules` (limits and start-screen layout, read from the core through FFI `start_screen_metrics`, `start_screen_visible_rows`, `start_screen_block_height`; finished/continue logic delegates to FFI `recent_is_finished`, `recent_continue_position`, `recent_continue_entries`). The outside click that closes a panel is spent only when it is a plain left click (`isSpentByClosing`, also the gear's): a right or Control click goes on to the context menu, except a Control click over a control of the bar or a prompt, which is spent so that it does not press it.
RULES:
- A hint or `detail` under a label is always shown whole: `SettingsRow.hintText` wraps to `hintWidth` (a switch leaves room for its pill), `hintHeight` is the measured height (at least 18) and `height`, `controlRect`, hit test, scroll height and accessibility frames all follow it.
- Interface language options come from core `ui_language::UI_LANGUAGES`; index 0 = automatic (`uiLanguage = nil`).
- No automatic-update rows (no updater on Mac), no processor-check row: translation needs an Apple chip (`mac_translation_needs_apple_chip`).
- Speech/translation rows show the effective choice for this Mac's hardware (`HardwareState`), with a reason when a model is unavailable; choosing the shown Automatic replaces a saved model that cannot run (`SettingsRow.stored`).
- `saveSubtitles` is a switch right after `translateAuto` for `saveSubtitlesNextToVideo` (mirrored field); it needs no `settingChanged` side effect.
- Rows with `disabled` options skip them when stepping (`enabledOption`).
GOTCHAS:
- Never save with a `Settings` built from defaults: the mirror lacks fields; go through `AppSettingsFile.save` (FFI overlays on the file); the write is asynchronous, so a reader that needs the file right after waits with `AppSettingsFile.flush()`.
- `SettingsController` is also the owner of the other three panels (`aboutPanel`, `shortcutsPanel`, `playlistPanel`); their `SettingsController+*.swift` extensions live in their own folders.
- `Theme.settingsW`/`settingsInset` change width of everything laid out beside the panel.
- The rows `skipIntro` (segmented) and `autoNextEpisode` (toggle) follow `seekStep`; changing them calls `SeriesController.settingsChanged`. The gear panel has a Sleep timer row and page.
CHANGE: new row → core (features/panel-models) and its name in `macos/ffi/src/panel_rows.rs`; Mac wording in `macos/i18n`; `SettingsModelTests`. Verify `swift test` in `macos/`.
SEE: features/panel-models, features/settings-core, features/settings-panel-windows, features/i18n, features/theme, features/panels-scaffold, features/about-panel, features/playlist, features/empty-state
