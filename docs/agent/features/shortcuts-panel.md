---
type: Agent Card
title: Shortcuts panel
description: The keyboard shortcuts help panel (F1) generated from the shortcut table, drawn as an overlay on each platform.
tags: [panel, shortcuts, help]
status: active
source_kind: agent-written
timestamp: 2026-12-24T17:36:26+01:00
covers: [windows/src/panels/shortcuts.rs, windows/src/panels/shortcuts/**, macos/Sources/Lanterna/panels/shortcuts/**, macos/Tests/LanternaTests/panels/shortcuts/**, linux/src/panels/shortcuts.rs, linux/src/panels/shortcuts/**]
src_hash: 23a14efee473
---
PURPOSE: show the user every keyboard shortcut, grouped by topic, in a wide overlay panel (F1 toggles it). The list is core's `input::shortcut_groups` over the keyboard table, so the panel never lists a key that does not work.
ENTRY:
- Windows: `App::toggle_shortcuts` (windows/src/panels/shortcuts/shortcuts_ui.rs); drawing in shortcuts_panel.rs; compositor side `open_shortcuts` (ui_shortcuts.rs).
- macOS: `SettingsController.openShortcuts` (SettingsController+Shortcuts.swift) → `ShortcutGroups.current()` → `ShortcutsPanelModel` + `ShortcutsPanelView`.
- Linux: `shortcuts_panel` and the drawing in linux/src/panels/shortcuts.rs; opened by `Command::ShowShortcuts` → `toggle_shortcuts`.
FLOW:
1. Core groups the listed rows of the platform by `Topic` in display order; rows of one topic with the same description text share one line ("Space / K"); identical chords are listed once.
2. Each chord becomes key caps (core `Chord::caps`): modifiers first, then the key; a "spoken" form (words for arrows) feeds accessibility.
3. A pure model (core `panels::shortcuts::ShortcutsPanel` for Windows and Linux, `ShortcutsPanelModel` on macOS) lays out the topics into as many columns as fit (column min 290 px, panel max width 1000, 12 px inset from the window edges), balanced by height; the rest scrolls (wheel, arrows, Page Up/Down, Home/End).
4. Each line: description left, rounded 22 px key caps right with `/` between alternatives; when both do not fit the caps go below, right-aligned. Widths are measured with the platform's text measurer passed in as `Measure`.
5. The panel takes the same overlay slot as settings and About: opening one closes the others. It is built on first request, never at startup.
RULES:
- Content comes only from the table; no hand-written list.
- Close: close button, Esc, F1 again (Linux also Ctrl+?, and Enter/Space on the focused close button; without the visible ring they do nothing, in the core `ShortcutsPanel::key`).
- The model knows nothing about windows: the app feeds size and performs the `Outcome` it returns, so layout is unit tested without a window.
- Language change rebuilds the open panel (`rebuildShortcuts` on macOS) because lines depend on the language.
- Per platform (differences and why):
  - Windows: draws through the shared overlay machinery (windows/src/panels/overlay_input.rs handles pointer and nav keys); UIA tree in windows/src/a11y/bridge/shortcuts.rs. Includes the Focus topic and the address, paste and statistics chords.
  - macOS: native AppKit view (`ShortcutsPanelView` over `PaintedPanelContentView`), glass layer with a second tint coat; also opened from Help > "Scorciatoie da tastiera". Accessibility children are built per entry from `ShortcutEntry.spoken`.
  - Linux: the model Windows uses, drawn with GTK snapshot widgets in the side slot; also opened by Ctrl+? (the GNOME key).
- The panel lists what acts on what is open (`shortcut_groups(platform, text, model_open)`): with a 3D model open only the rows of every scope and of `KeyScope::Model` whose command does something to a model (`Command::resolve`), the look rows under the Models topic; otherwise every row but the model's. A topic without lines is left out. The panel is built for the kind open when it opens (Windows `shortcuts_for_model`, Linux `ShortcutsPanel::model_open`, macOS `SettingsController.modelOpen`) and closes when the open file changes between a model and another kind, or fails and leaves the window empty.
GOTCHAS:
- Panel tests assert one group per `Topic` (without Models, which needs a model) and that chord count equals table length minus merged rows; adding a duplicate-looking row changes the counts.
- The Mac model repeats the layout numbers of core (cap height 22, entry height 30, gaps); change them in both.
CHANGE: new shortcut → add the table row (see input card), a description text key in shared i18n, nothing in the panel; new layout rule → core model and the Swift one, with their tests (`core/src/panels/shortcuts/tests.rs`, ShortcutsPanelTests.swift).
SEE: features/panel-models, features/input-shortcuts, features/panels-scaffold, features/accessibility, features/i18n
- macOS: the panel has the Focus group ("Keyboard focus": Tab, Shift+Tab, Space, Return) shown last, as on Windows `Topic::Focus`.
