---
type: Agent Card
title: Shortcuts panel
description: The keyboard shortcuts help panel (F1) generated from the shortcut table, drawn as an overlay on each platform.
tags: [panel, shortcuts, help]
status: active
source_kind: agent-written
timestamp: 2026-12-22T20:12:53+01:00
covers: [windows/src/panels/shortcuts.rs, windows/src/panels/shortcuts/**, macos/Sources/Lanterna/panels/shortcuts/**, macos/Tests/LanternaTests/panels/shortcuts/**, linux/src/panels/shortcuts.rs, linux/src/panels/shortcuts/**]
src_hash: a970b6b14704
---
PURPOSE: show the user every keyboard shortcut, grouped by topic, in a wide overlay panel (F1 toggles it). The list is generated from the input table, so the panel never lists a key that does not work.
ENTRY:
- Windows: `App::toggle_shortcuts` (windows/src/panels/shortcuts/shortcuts_ui.rs); panel model `ShortcutsPanel` + `groups_from(input::BINDINGS, model_open)` in shortcuts_panel.rs; compositor side `open_shortcuts` (ui_shortcuts.rs).
- macOS: `SettingsController.openShortcuts` (SettingsController+Shortcuts.swift) → `ShortcutGroups.from(KeyBindings.all, modelOpen:)` → `ShortcutsPanelModel` + `ShortcutsPanelView`.
- Linux: `ShortcutsPanel::new` / `groups_from(input::BINDINGS, model_open)` in linux/src/panels/shortcuts.rs; geometry in shortcuts/layout.rs; opened by `Command::ShowShortcuts` → `toggle_shortcuts`.
FLOW:
1. Table rows (`Binding` / `KeyBinding`) are grouped by `Topic` in display order; rows of one topic with the same description text share one line ("Space / K"); identical chords are listed once.
2. Each chord becomes key caps (`input::caps` / `KeyChord.caps`): modifiers first, then the key; a "spoken" form (words for arrows) feeds accessibility.
3. Listing: the panel lists the shortcuts that can act on what is open (`KeyScope::listed(model_open)` in core: while a model is open the `Any` and `Model` rows, otherwise every row but the `Model` ones, i.e. what it listed before models). With a model open it also drops the rows whose command a model ignores (Windows `model_view::input::is_inert`, Linux `Command::is_inert_for_model`, macOS `ShortcutGroups.modelIgnores`) and files the look rows (Ctrl/Option+arrows) under the Models topic. The panel is built for the kind open when it opens (`shortcuts_for_model`, `ShortcutsPanel::model_open`, `SettingsController.modelOpen`) and closes when the open file changes between model and not model, or (Windows `on_error`, macOS `mediaFailed`) when the file fails and the window goes empty. Statistics, Screenshot and Repeat are ignored by a model on all three apps, so they are not listed.
4. A pure model lays out the topics into as many columns as fit (column min 290 px, panel max width 1000, 12 px inset from the window edges), balanced by height; the rest scrolls (wheel, arrows, Page Up/Down, Home/End).
5. Each line: description left, rounded 22 px key caps right with `/` between alternatives; when both do not fit the caps go below, right-aligned. Widths are measured with the platform's text measurer passed in as `Measure`.
6. The panel takes the same overlay slot as settings and About: opening one closes the others. It is built on first request, never at startup.
RULES:
- Content comes only from the table; no hand-written list.
- Close: close button, Esc, F1 again (Linux also Ctrl+?, and Enter/Space on the focused close button).
- The model knows nothing about windows: the app feeds size and performs the `Outcome` it returns, so layout is unit tested without a window.
- Language change rebuilds the open panel (`rebuildShortcuts` on macOS) because lines depend on the language.
- Per platform (differences and why):
  - Windows: draws through the shared overlay machinery (windows/src/panels/overlay_input.rs handles pointer and nav keys); UIA tree in windows/src/a11y/bridge/shortcuts.rs. Includes the Focus topic and the address, paste and statistics chords from `BINDINGS`.
  - macOS: native AppKit view (`ShortcutsPanelView` over `PaintedPanelContentView`), glass layer with a second tint coat; also opened from Help > "Scorciatoie da tastiera". Accessibility children are built per entry from `ShortcutEntry.spoken`. No Focus topic (see input card).
  - Linux: port of the Windows model with the same layout numbers, drawn with GTK snapshot widgets in the side slot; also opened by Ctrl+? (the GNOME key).
GOTCHAS:
- Panel tests assert one group per `Topic` and that chord count equals table length minus merged rows; adding a duplicate-looking row changes the counts.
- Layout numbers are duplicated across the three ports (cap height 22, entry height 30, gaps); change them in all three.
CHANGE: new shortcut → add the table row (see input card), a description text key in shared i18n, nothing in the panel; new layout rule → edit all three models and their tests (windows `shortcuts_panel/tests.rs`, linux `shortcuts/tests.rs`, macos ShortcutsPanelTests.swift).
SEE: features/input-shortcuts, features/panels-scaffold, features/accessibility, features/i18n
- macOS: the table has a `KeyTopic.focus` group ("Keyboard focus": Tab, Shift+Tab, Space, Return) shown last, as on Windows `Topic::Focus`.
