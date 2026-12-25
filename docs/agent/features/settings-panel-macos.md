---
type: Agent Card
title: Settings panel (macOS)
description: macOS settings overlay panel in Swift, its rows and changes, the shared overlay slot, and the helpers for delays, repeat modes and recent rows.
tags: [settings, macos, panel]
status: active
source_kind: agent-written
timestamp: 2026-12-25T17:42:37+01:00
covers: [macos/Sources/Lanterna/panels/settings/**, macos/Tests/LanternaTests/panels/settings/**]
src_hash: 1bafe124936a
---
PURPOSE: the settings overlay of the Mac app (⌘,), the rows of core (features/panel-models) in a Swift panel, minus the update and processor-check rows. Changes apply at once and the file is written. It is an overlay on the video window, not a separate window.
ENTRY: `SettingsController.toggle` / `open` / `close` in `macos/Sources/Lanterna/panels/settings/SettingsController.swift`; panel `PanelBridge.settings(...)` built by `SettingsController.settingsBridge(for:height:)`; change `settingsAfterChoice(settings:row:index:)` (thin calls to core through the bridge); save `PlayerController.updateSettings` (`macos/Sources/Lanterna/app/PlayerController.swift`) → `AppSettingsFile.save`.
FLOW:
1. `open` builds `SettingsPanelView` on first use (never at launch) around a `PanelBridge`, which holds layout, hit testing, scroll and focus; `SettingsPanelView`/`SettingsContentView` (a `BridgedPanelContentView`) read `bridge.scene()` after each input and only paint its items; VoiceOver elements are built from the same items (glass layer shared via `panels/GlassPanelView.swift`).
2. Pointer/keys → bridge → `PanelOutcome` → `BridgedPanelContentView.apply` → controller → `settingsAfterChoice`; when it returns true, `PlayerController.updateSettings(new)`. Every change of the settings, from the panel, a key or a menu, ends in `onSettingsChanged`, and the open settings rows are drawn again in place (`SettingsController.settingsChanged`).
3. `updateSettings`: stores settings, tells speech (`settingsChanged`), posts `.lanternaSphereChanged` when `levelHorizon` changed, `player.updateSettings` on the player queue, then `AppSettingsFile.save(new)`, which hands the settings to a `LatestWriter` (background queue, newest value only; log on failure, app keeps running). `AppSettingsFile.flush()` runs at quit, on log out and on a signal, so the last change is on disk.
4. 260 ms fade and slide (`animate(to:)`, display link; a request while it runs only changes the target, so the panel reverses from where it is); `SettingsLayout` reserves `settingsW + settingsInset` of width from the video area, dims bar and empty state while open.
5. Interface language: `languageChanged()` rebuilds rows and the About, Playlist and Shortcuts panels in the new language.
DATA: `Settings` is the UniFFI mirror (see settings-core). File: `settings.toml` via `AppSettingsFile.load` (first-run defaults from `SystemLanguage.current`). The rows are `RowId` of the bridge; headings: Playback (`rememberPosition`), Audio, Subtitles, Window (`uiLanguage`).
CONTRACT: `SettingsController` shares one overlay slot with About, Shortcuts and Playlist (`content: Content`, including `.statistics`, `.imageInfo` (features/image-info), `.convert` (features/file-conversion, which takes its own keys) and `.remote`, the phone remote panel: `openRemote(session:clients:)`, the QR drawn from the scene item `Qr` snapped to pixels): opening one while another shows swaps content in place, no new animation; Esc, keys and outside click work for all. `PlaybackPrefs.swift` holds `DelayFormat` (ms steps from core `settings::choices`, signed text from core `delay_ms`), `SubtitleSizes`, `RepeatModes` (next via FFI `repeatNext`), `RecentRules` (limits and start-screen layout, read from the core through FFI `start_screen_metrics`, `start_screen_visible_rows`, `start_screen_block_height`; finished/continue logic delegates to FFI `recent_is_finished`, `recent_continue_position`, `recent_continue_entries`). The outside click that closes a panel is spent only when it is a plain left click (`isSpentByClosing`, also the gear's): a right or Control click goes on to the context menu, except a Control click over a control of the bar or a prompt, which is spent so that it does not press it.
RULES:
- A hint or `detail` under a label is always shown whole: the core measures it through `PanelHost.noteHeight` (`PanelTextMeasure`, the app's text measure) and the row height, hit test, scroll height and accessibility frames all follow it. The statistics, picture information and graphics card rows are dim wrapped text without a box.
- Interface language options come from core `ui_language::UI_LANGUAGES`; index 0 = automatic (`uiLanguage = nil`).
- No automatic-update rows (no updater on Mac), no processor-check row: translation needs an Apple chip (`mac_translation_needs_apple_chip`).
- Speech/translation rows show the effective choice for this Mac's hardware (`HardwareState`), with a reason when a model is unavailable; choosing the shown Automatic replaces a saved model that cannot run (core `Control::Segmented.stored`).
- `castAutoSearch` is a switch above `castQuality` for `castAutoSearch` (mirrored field); a change calls `CastController.autoSearchChanged` through `settingChanged` (features/cast-ui-macos).
- `saveSubtitles` is a switch right after `translateAuto` for `saveSubtitlesNextToVideo` (mirrored field); it needs no `settingChanged` side effect.
- Options that cannot be chosen are dimmed, skipped when stepping and take no pointer; PageUp, PageDown, Home and End scroll the panels.
GOTCHAS:
- Never save with a `Settings` built from defaults: the mirror lacks fields; go through `AppSettingsFile.save` (FFI overlays on the file); the write is asynchronous, so a reader that needs the file right after waits with `AppSettingsFile.flush()`.
- `SettingsController` is also the owner of the other three panels (`aboutPanel`, `shortcutsPanel`, `playlistPanel`); their `SettingsController+*.swift` extensions live in their own folders.
- `Theme.settingsW`/`settingsInset` change width of everything laid out beside the panel.
- The rows `skipIntro` (segmented) and `autoNextEpisode` (toggle) follow `seekStep`; changing them calls `SeriesController.settingsChanged`. The gear panel has a Sleep timer row and page.
CHANGE: new row → core (features/panel-models) and its name in `macos/ffi/src/panel_rows.rs`; Mac wording in `macos/i18n`; `SettingsModelTests` (layout and view). Verify `swift test` in `macos/`.
SEE: features/panel-models, features/settings-core, features/settings-panel-windows, features/i18n, features/theme, features/panels-scaffold, features/about-panel, features/playlist, features/empty-state
