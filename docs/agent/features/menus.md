---
type: Agent Card
title: Menus
description: Context menu and application menus built from one plain-data model per platform, with native popups and key hints from the shortcut table.
tags: [menus, context-menu, menu-bar]
status: active
source_kind: agent-written
timestamp: 2026-12-21T19:37:34+01:00
covers: [windows/src/menus.rs, windows/src/menus/**, macos/Sources/Lanterna/menus/**, macos/Tests/LanternaTests/menus/**, linux/src/menus.rs, linux/src/menus/**]
src_hash: f3ff20a209bd
---
PURPOSE: every player action reachable by mouse or keyboard menu: tracks, subtitles, playback speed/repeat, video (aspect, rotate, 360), cast, speech, open/recent, settings, About, Picture-in-Picture. One model describes the entries as plain data, so structure, order, checks and enabled state are unit tested without a toolkit; each platform only renders it natively.
ENTRY:
- Windows: `App::request_menu_at` / `request_menu_at_keyboard_spot` / `request_menu_from_button` → `menu_state` → `menu::build` (`MenuKind`: `Context`, `Cast`) → `popup::show` (native HMENU, anchored above the whole bar via `TPM_BOTTOMALIGN` and whole-bar `TPMPARAMS.rcExclude`, right-aligned above `Cast`) → `App::menu_closed(Action)` (windows/src/menus/menu_ui.rs, menu/popup.rs). The gear button opens the in-window glass panel (`windows/src/panels/gear/`) using shared builders (`speed_entries`, `subtitle_track_entries`, `secondary_subtitle_track_entries`, `audio_track_entries`, `chapter_entries`, `sleep_entries`) and `App::on_menu_action`.
- macOS: `MainMenu.install` (menu bar), `MainMenu.makeContextMenu` (right click) both from `MenuModel` through `MainMenu.fill`; actions via `runMenuAction`.
- Linux: `Menus` in linux/src/menus/ui.rs builds a `GMenu` from `menus::build(&MenuState)`; the gear panel (linux/src/panels/gear.rs) reuses `speed_entries`, `audio_track_entries`, `subtitle_track_entries` and `secondary_subtitle_track_entries` from menus/build.rs; `popup_context_menu` / `popup_context_menu_from_keyboard` / title-bar menu button (F10) in ui/popover.rs.
FLOW:
1. App collects core gear inputs through `gear_menu_state`. `menu_state` adds context-menu data including delays, cast devices, audio devices and recents.
2. Model code returns entries (`Entry` / `MenuEntry`: item with action, label, checked, enabled, key hint; submenu; separator). Windows Playback ▸ Chapters submenu and the gear panel's Chapters sub-panel list checked chapters bound to `loaded_at` for guarded seeking (`seek_loaded_file`), using one builder for checked state and chapter labels. Native entries append timestamps. `take_menu` sets `menu_open` only once a non-empty entry list is built.
3. Platform renderer shows them; choosing returns an `Action` / `MenuAction` that the app executes (track pick, `SetAspect`, repeat mode...).
4. Menus rebuild just before opening, so labels, checks and enabled state are current; after a language change they are rebuilt.
DATA: fixed choices shared by all apps live in core (`SPEEDS` etc. in core/src/media/commands.rs); aspect list (Automatic, 16:9, 4:3, 21:9, 1:1; back to Automatic per file on Linux, kept across files on macOS), speeds 0.5..2.
CONTRACT: key hints come from the shortcut table (`menu_keys` on Windows and Linux, `MenuKey.of(command)` → `KeyBindings.chord` on macOS). Order, labels and submenus share the same model conventions across platforms.
RULES:
- Windows dismisses open gear before posting the native context menu.
- Windows and Linux Open group the file and address pickers (Linux: `Open` submenu with Ctrl+O and Ctrl+L; Statistics, Ctrl+I, is the first Video item, off without media or in PiP; the Audio menu adds a disabled receiver-volume line while `MenuState.audio_passthrough`). Video exposes Statistics for audio and video playback. Audio shows the receiver-volume notice when negotiated passthrough is active (Windows and Linux).
- Windows Subtitles groups appearance and delay controls, offers a separate Second subtitle submenu, and shows the audio sync action as Start, Cancel with progress or Undo.
- Windows Playback offers Phone remote control even on the empty screen, and checks it while a session is active. The entry is disabled in PiP.
- Same entries and order as Windows; a platform omits only what it cannot do.
- Video and Picture-in-Picture entries are disabled for audio files; 360/aspect/rotate need a video; Cast needs media.
- Track titles are shown literally (Windows doubles `&` in `menu_text` because it is a mnemonic marker).
- Open menu owns the keys: Esc closes the menu, not fullscreen.
- Menus are text from shared i18n in the interface language.
- Per platform (differences and why):
  - Windows: context menu only (no menu bar); native popup gives keyboard navigation, mnemonics and accessibility; dark theme via `uxtheme` ordinals (`enable_dark_menus`, build-dependent). Includes "Always on top".
  - macOS: real menu bar (App, File, Playback, Audio, Video, Window, Help) plus the context menu; submenus fill lazily when opened (`menuNeedsUpdate`); enabling by `MenuRules.isEnabled(MenuCommand, MenuContext)`; items with a bare-key equivalent are active only while the player window is key. About replaces the system panel and sits in the app menu.
  - Linux: `GtkPopoverMenu` from a fresh `GMenu` per opening, shared by the context menu and the title-bar menu button. No "Always on top" (Wayland has no such request; the app tells the user when PiP starts). Accelerator strings are hints only; keys are handled by the window controller, which is suspended while a popover is open.
- Linux: Playback ends with a Sleep timer submenu (`menus::sleep_entries`; radios for the setting and the action, `player.sleep-setting` / `player.sleep-action`, label shows minutes left and the T key); Suspend and Shut down are left out when `MenuState.sleep.can_*` is false. A Series intro submenu (`intro_submenu`, `MenuState.intro: IntroMenu`; actions `player.mark-intro-start` / `mark-intro-end` / `clear-intro`) sits before it: start is enabled for a fingerprintable file, end only after a start in the same file (its label carries the start time), Forget while a mark, a scan or a pending start exists.
GOTCHAS:
- Windows Playback groups "Series intro" (`intro_submenu`: mark start, mark end with the start time, forget) and "Sleep timer" (`sleep_submenu`: duration and action radios, remaining time while running) ahead of the phone remote entry.
- `Action::DelayValue` / `.delayValue` is a display-only disabled line.
- Linux `popover.rs` rebuilds the model on `watch_popover` open and `relabel_menus` on language change; stateful radio/check items are `GAction`s whose state is refreshed (`checked_targets`).
- The Subtitles submenu on Linux is built as on Windows: tracks, Load, a primary Delay submenu (earlier, later, reset; title shows value and keys), Appearance (size, background, keep style), Second subtitle (tracks other than the primary, "Also show the original" for a translation, its own Delay and Position submenus, greyed without another track), Sync with audio (cancel with percent while running, Undo synchronization afterwards), then generation and translation. The original-show toggle is a stateful `show-original` action; delay and position entries are plain actions with an integer target (`sub-delay`, `secondary-delay`, `secondary-position`).
- macOS: `MenuModel` is shared by bar and context menu, so a change there shows in both; `MenuModelTests` check structure.
- macOS Playback ▸ Series intro is `MenuModel.intro` (same entries, order and enabled states as Windows; state from `SeriesController.introMenuState`; the start entry shows ⇧X in the context menu, the menu bar copy drops the key because a key equivalent there could only mark the start). Playback ▸ Sleep timer is `MenuModel.sleep` (always enabled, also in the context menu through `playbackExtras`); its state comes from `SeriesController.sleepMenuState`. Submenu parents cannot carry a key equivalent, so T is listed only in the shortcuts panel.
- macOS Playback ends with the checked "Phone remote control…" entry (`MenuAction.phoneRemote`, `MenuCommand.phoneRemote`, `MenuState.remoteOn`), off in Picture-in-Picture; the context menu holds it in its Playback submenu, which is off without a file.
- Linux Playback ends with a check item "Phone remote control…" (`Action::PhoneRemote`, action `player.phone-remote`): checked while the session runs, off in the compact window; it opens the session panel (features/phone-remote).
CHANGE: add an item → add the `Action`/`MenuAction` variant, the entry in the model (windows/src/menus/menu/model.rs + build.rs, linux/src/menus/model.rs + build.rs, macos MenuModel.swift/MenuAction.swift), the handler in the app, the render route (linux `route`, macOS `runMenuAction`, Windows action match), and tests (menus tests in each platform).
SEE: features/series-playback, features/network-playback, features/playback-statistics, features/input-shortcuts, features/shortcuts-panel, features/media-formats, features/tracks-subtitles, features/cast-ui-windows, features/speech-ui-windows, features/pip
- macOS: the Subtitles menu is built by `MenuModel.subtitles` in the Windows order (tracks, load, `delayMenu` submenu, Appearance, Second subtitle, sync, speech); `delayMenu` is the primary (±100 ms) and second (±50 ms) delay, `secondaryTracks` and `hasSecondarySubtitles` are shared with the gear panel; actions `subtitleDelay`, `secondarySubtitle`, `showOriginalSubtitle`, `secondaryDelay`, `secondaryPosition`, `subtitleSync`, `undoSubtitleSync` run in `MainMenu.perform`; `MenuState.secondary` and `subtitleSync` come from `ControlsController.secondaryMenuState` / `syncMenuState`. The delay submenus show no G and H hints (those keys are key-map rows, not menu commands). `MenuModel.subtitleTracks` and `MenuModel.chapters` are shared by the gear panel, which runs a row through `MainMenu.perform(_:)` (`MenuAction.chapter`); `MenuState` carries `chapters`, `chapterCurrent` and `loadID`.
