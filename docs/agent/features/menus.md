---
type: Agent Card
title: Menus
description: Context menu and application menus built from one plain-data model per platform, with native popups and key hints from the shortcut table.
tags: [menus, context-menu, menu-bar]
status: active
source_kind: agent-written
timestamp: 2026-12-23T11:47:07+01:00
covers: [core/src/menu.rs, core/src/menu/**, macos/ffi/src/menu.rs, macos/ffi/src/menu/**, windows/src/menus.rs, windows/src/menus/**, macos/Sources/Lanterna/menus/**, macos/Tests/LanternaTests/menus/**, linux/src/menus.rs, linux/src/menus/**]
src_hash: 08bfe51c7d04
---
PURPOSE: every player action reachable from a menu: tracks, subtitles, speed and repeat, picture, 360, cast, speech, recent files, settings. Core decides what the menus list, in which order, what is on, checked or greyed and which keys stand beside an entry, and it builds the pages of the gear panel from the same lists; the apps draw them with native menus and run the action that is picked.
ENTRY:
- Core `lanterna_core::menu`: `context_menu(&MenuState, Platform, Texts)`, `menu_part(MenuPart, ...)` (one list for a menu bar), `cast_menu` (the list of the cast button), `gear_page(GearPage, ...)` / `gear_page_applies` (gear.rs), `MenuFacts::availability` (rules.rs), `text_ids`. Entries are `Entry` (item, submenu, separator) with an `Action`, an `ItemKind` (plain, check, radio), a `detail` and `keys` (`Chord`s of the keyboard table).
- Windows: `App::request_menu_at` / `request_menu_at_keyboard_spot` / `request_menu_from_button` → `menu_state` → `menu::build` (`MenuKind`: `Context`, `Cast`) → `popup::show` (native HMENU, anchored above the whole bar via `TPM_BOTTOMALIGN` and `TPMPARAMS.rcExclude`, right-aligned above `Cast`) → `App::menu_closed(Action)` → `on_menu_action` (windows/src/menus/menu_ui.rs, menu.rs, menu/popup.rs).
- macOS: `MainMenu.install` (menu bar), `MainMenu.makeContextMenu` (right click); `MenuModel` (menus/MenuAction.swift) asks the bridge (macos/ffi/src/menu.rs: `contextMenuEntries`, `menuPartEntries`, `castMenuEntries`, `menuAvailability`, `gearContent`), `MainMenu.fill` makes the `NSMenuItem`s, `runMenuAction` → `perform(_: MenuAction)`. The open panels of Load subtitles and Load LUT carry a file type menu (`dialogs/FileTypePopUp.swift`: the kind, then All files).
- Linux: `menus::build` (linux/src/menus.rs) → `fill` turns the entries into a `GMenu` (menus/ui.rs), the GTK action and target of each `Action` are in ui/route.rs, the names of the choices in menus/model.rs; `popup_context_menu` / `popup_context_menu_from_keyboard` / title-bar menu button (F10) in ui/popover.rs.
FLOW:
1. The app fills a `MenuState`: `facts` (`MenuFacts`, what decides the rules) and what is shown (tracks, chapters, choices). Windows and Linux have `gear_menu_state` for the part the gear panel shows and `menu_state` for the rest; the Mac record is flat and the bridge splits it.
2. Core turns it into entries. Texts are asked for by their name in the translation files through the app's `text_of` (macOS: the table handed over by `Strings.handOverTexts`, which must hold every `text_ids(Platform::MacOs)`).
3. The app draws them and gets an `Action` back.
4. A menu is built when it opens, so labels, checks and enabled state are current. Linux keeps what an open menu shows; its list of output devices comes from the controller's cache, so the first open after a change may show the list of the one before. The gear panel rebuilds its page only when one of the values it shows changed (`GearStatus`, `Status` on macOS).
DATA: fixed choices live in core: `SPEEDS`, `ROTATIONS` (core/src/media/commands.rs), `Aspect::ALL`, `SUBTITLE_SIZES`, `REPEAT_MODES`, `PROJECTIONS` (menu/model.rs), `LADDER` (sleep), `RECENT_MENU_LIMIT`, `slideshow_choices`. The aspect goes back to Automatic per file on Linux and is kept across files on macOS.
CONTRACT:
- `Action` says what, never how: an id is valid only for the file the menu was built for. Windows runs a modal loop in which the file can change, so it keeps the load the menu or the gear was built for (`subtitle_sync.menu_file`) and drops chapters and subtitle choices of another one; macOS and Linux check the gear's load the same way.
- An entry names a key only when the key does that for the open kind of file (I is Picture-in-Picture for a video and the information for a picture). On macOS it names one key at most, only those of the menu bar and ⇧X, so a letter never works in one menu and not in the other.
RULES:
- `Availability` is the one table of what can be used: the context menu, the menu bar (`MenuRules.isEnabled`, which adds only the bare-key rule) and the gear panel read it. Everything that needs a settled file (Fill screen, Rotate, Shuffle, Log colors, Playlist) is off while one loads.
- A file offers what its `MediaProfile` allows. A picture has its own start of the Playback menu and no Audio or Subtitles menu, sleep timer or intro; music keeps Video for the statistics. Without a file the Audio, Subtitles and Playback menus stay on: they hold preferences, the sleep timer and the phone remote.
- A 3D model has a short menu of its own (`model_menu`, features/model3d-app) and no gear: it plays nothing, so repeat and the statistics are off too.
- While a TV plays, speed, chapters and the A-B repeat are off, as entries and as keys: they act on the player here, which waits. Volume and mute also work with nothing open. Pictures cannot be cast. An address cannot be cast on macOS and Linux (domain/parity-matrix).
- The compact window turns off the settings, About (not the keyboard shortcuts of the Mac menu bar), the playlist, the statistics, the picture information and the phone remote: they have no room or do nothing there.
- A label that says what the entry does now (stop generating at 40 %, pause the motion) carries no check. `Action::DelayValue` and `VolumePassthrough` are lines that only show something.
- Playback order: (picture: previous, next, slideshow, motion), Speed, Repeat, A-B, Shuffle, Playlist, Series intro, Sleep timer, Phone remote, Chapters. Video order: Statistics, (picture: Zoom, Information, Edit), Aspect, Fill screen, Rotate, 360, Log colors, Screenshot. Subtitles order: tracks, Load, Delay (±100 ms), Appearance, Second subtitle (Delay ±50 ms, Position), Sync, Generate, Spoken language, Translate.
- Chapters show when they start as `detail` in the menus, not in the gear panel, where there is no room.
- Suspend and Shut down are left out when `SleepMenu.can_*` is false (Linux asks logind).
- Track titles are shown literally (Windows doubles `&` in `menu_text` because it is a mnemonic marker). An open menu owns the keys: Esc closes the menu, not full screen. Windows dismisses an open gear before posting the context menu.
- Per platform:
  - Windows: context menu only; the popup writes the detail or the keys at the right edge (`entry_text`); dark theme via `uxtheme` ordinals (`enable_dark_menus`, build-dependent).
  - macOS: menu bar (App, File, Playback, Audio, Video, Window, Help) with its own layout, whose submenus fill when they open (`menuNeedsUpdate`, `MenuPart`); titles and checks of its fixed items are set in `validateMenuItem`. Items with a bare key are active only while the player window is key. `NSMenuItem`s with a submenu show no key; the menu bar copy of "Mark intro start here" drops its key, which there could only mark the start. Clock times have no leading zero, as elsewhere on the Mac.
  - Linux: a fresh `GMenu` per opening, shared by the context menu and the title-bar button. No "Always on top" (nothing on Wayland lets an app ask for it). One key goes beside the label as `accel` (only a hint: the key handler of the window runs it); two keys, the keys of a submenu and details follow the label in brackets. Underscores are doubled (`literal`), or GTK would take one for a mnemonic. Check entries are stateful `GAction`s, set from the entries at each build (`checks`), radio ones by their target (`checked_targets`).
GOTCHAS:
- `text_ids` must list every text the builders use: `the_list_of_texts_is_complete` checks it, and the apps' tests check that each is in the catalog.
- `text_by_id` (Windows) and `text_named` (Linux) search by bisection: the generated names are in alphabetical order.
- `Action` is repeated in macos/ffi/src/menu.rs as `MenuAction`: a new variant does not compile until it has its line there and in the match of each app.
- macos/Tests/LanternaTests/menus/EmptyOpenMenuTests.swift also holds `FileAssociationTests`: `Info.plist` document types must reach every video, audio and picture extension, be viewers with rank `Alternate`, name no system RAW type (it would take the default from Preview), and the Mac lists must equal the core's (system/build-macos).
CHANGE: new entry → a variant of `Action`, the entry in core/src/menu (its text in `shared/i18n` and in `text_ids`), its rule in `Availability` if it has one, its line in macos/ffi/src/menu.rs, and the action in the three apps (Windows `on_menu_action`, Linux `route` plus the GTK action, macOS `MainMenu.perform`). For the macOS menu bar also `MainMenu.install` and `MenuCommand`. Tests: core `menu::tests`; the apps test only their drawing.
SEE: features/model3d-app, features/log-video, features/series-playback, features/network-playback, features/playback-statistics, features/input-shortcuts, features/shortcuts-panel, features/media-formats, features/tracks-subtitles, features/cast-ui-windows, features/speech-ui-windows, features/controls-bottom-bar, features/pip, features/phone-remote
