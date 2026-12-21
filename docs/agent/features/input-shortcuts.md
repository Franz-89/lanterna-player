---
type: Agent Card
title: Input and shortcuts
description: Turns keyboard, mouse, wheel, touchpad gestures and file drops into player commands through one shortcut table per platform.
tags: [input, keyboard, shortcuts, mouse]
status: active
source_kind: agent-written
timestamp: 2026-12-21T15:19:08+01:00
covers: [windows/src/input.rs, windows/src/input/**, macos/Sources/Lanterna/input/**, macos/Tests/LanternaTests/input/**, linux/src/input.rs, linux/src/input/**]
src_hash: 7bfe84bbea85
---
PURPOSE: one player, one set of keys. Every platform maps the same physical keys to the same player actions (Space/K pause, arrows seek and volume, J/L ±10 s, M, [ ], N/P, S/A, F, I, R...), with the platform's primary modifier for app-level chords (Ctrl on Windows and Linux, ⌘ on macOS). The table is the single source for the keys, the menu key hints and the shortcuts panel, so they cannot drift.
ENTRY:
- Windows: `App::on_key_down` / `App::on_char` (windows/src/input/keyboard.rs) → `input::map_key` / `map_char` → `App::execute` (input/commands.rs). Mouse: `App::on_mouse_move`, `on_button_down/up`, `on_wheel` (input/pointer.rs). Drop: `WM_DROPFILES` in windows/src/window/wndproc.rs → `App::open_paths`.
- macOS: `InputController::keyDown` → `KeyMap::action` → `InputController::perform`; `scrollWheel`, `magnify`; clicks via the window. Drop: macos/Sources/Lanterna/window/DropView.swift.
- Linux: `Inner::on_key` → `input::map_key` → `Inner::execute` (linux/src/input/commands.rs); `on_wheel`. Gesture/scroll/drop controllers are attached in linux/src/controls/connect.rs (`GestureClick`, `GestureDrag`, `EventControllerScroll`, `GestureZoom`, `DropTarget`).
FLOW:
1. Raw key → toolkit-independent key (Windows `VIRTUAL_KEY`/char, macOS `keyCode`+`charactersIgnoringModifiers`, Linux `to_key` maps `gdk::Key` to `input::Key`; non-Latin layouts fall back to the Latin key on the same hardware key via `latin_for`).
2. Table lookup. Windows: `BINDINGS` rows (windows/src/input/table.rs: key, `Modifier`, `When`, `Command`, `Topic`, text). Linux: `BINDINGS` in linux/src/input/bindings.rs, same row shape. macOS: `KeyBindings.all` (KeyBindings.swift), each row has a `Handler`: `.keyMap(KeyAction)`, `.menu(MenuCommand)` (the menu bar owns the key) or `.system` (Quit, Hide).
3. Command run: `execute` / `perform` shows the same OSD text on every platform; commands that need media are ignored while nothing is open except a short list (`works_without_media` on Linux, the `matches!` in Windows `execute`).
4. Held keys: only continuous commands repeat (seek, volume, frame/minute, 360 look/zoom, delays); speed, pause, etc. fire once per press (`repeats`, `KeyAction.repeats`).
5. Pointer: single click on video toggles pause after the double-click interval passes without a second click; double click toggles fullscreen; drag on the bare video moves the window (not on 360 video, where it looks around). Wheel = volume step (`settings.volume_step`) on flat video; on a 360 video the wheel (macOS two-finger scroll) zooms instead, except over the speaker button and volume slider (pure `wheel_target` / `WheelTarget.of`: Zoom or Volume), where it stays the volume unless Ctrl (⌘) is held. Open panels scroll first. One accumulator serves both uses.
6. Drop: dropped files go to the open-paths path of the app (playlist/open flow); unopenable drops (remote file, only folders) show an OSD error on Linux.
DATA: `settings.seek_step_secs`, `settings.volume_step` (core settings) set step sizes. Speed steps 0.25 in 0.25..4; volume clamped (Linux 0..130).
CONTRACT: the OSD strings and `Text`/`Key` ids for shortcut descriptions live in shared i18n; the shortcuts panel and menus read the table. `Topic` order: Playback, Seeking, Volume, Subtitles, Window, Video, View360, General (+ Focus on Windows and Linux).
RULES:
- Same keys everywhere unless the platform forbids them; differences are listed below with the reason.
- `Modifier::None` ignores Shift (Shift+K is K); `Shift` rows are tried first while Shift is held so Shift+← (frame step while paused, else ±60 s) beats ← (seek).
- Linux also maps the YouTube keys Windows has: `C` toggles subtitles, `0`–`9` seek to a percentage, `,` / `.` step a frame while paused (video only), `<` / `>` change speed by the character typed (numpad keys give the same characters). On a focused speaker or volume slider the arrows step 5, and Home/End/PageUp/PageDown move the slider (`input/volume_keys.rs`).
- A binding can be conditioned (`When::Focused/Unfocused/Always`): Space and Enter activate the focused bar control after reconciling focus with visible controls (`reconcile_focus` / `is_widget_activatable`), otherwise pause/fullscreen. Arrow keys on focused `Mute`/`Volume` step from `playback_view().volume` (including TV volume while casting); focused `Volume` also accepts `Home` (0 %), `End` (100 %, then 130 %) and `PageUp`/`PageDown` (±10 %).
- Gear restores logical bar focus to Settings on dismissal. Keyboard input controls the ring separately. Within gear, Right activates a focused category or choice.
- Table rows are the only place keys are declared; menus and the panel read them. Add a command → add a row + panel text + menu hint.
- 360 keys (`LookStep`, `ZoomView`, `ResetView`) apply only to 360 video; on flat video they are not consumed.
- Pinch: touchpad pinch zooms a 360 video; on macOS it otherwise enters/leaves fullscreen.
- Per platform (differences and why):
  - Windows: `C` toggles subtitles (`ToggleSubtitles`), `0`–`9` on top row or numpad jump to `0%`–`90%` (`SeekPercent`), `,` and `.` step frames while paused (`FrameStep`), and `<` / `>` adjust speed (`SpeedStep`) alongside `[`/`]` via character mapping (`map_char`) so non-US keyboard layouts work consistently (F1 displays `<` and `>`). Ctrl+arrows turn the 360 view, Ctrl+Plus/Minus zoom; Q and Ctrl+W quit; Ctrl+S or PrtSc screenshot; Tab/Shift+Tab move the focus ring in left-to-right visual bar order; Menu key and Shift+F10 open the context menu. Ctrl+L opens the address dialog, Ctrl+V plays a copied HTTP(S) address, Ctrl+I toggles statistics. The table also holds `Focus` topic rows.
  - macOS: ⌥+arrows turn the view because ⌃+arrows are Mission Control's; ⌘+ / ⌘− zoom. `KeyMap` ignores ⌘/⌃/⌥ chords (they belong to the menu bar or the system) except those 360 keys. Bare Q does not quit (Mac convention); ⌘Q/⌘W do. Trackpad horizontal scroll seeks proportionally to distance (`ScrollTracker`), vertical scroll is volume (zoom on 360 video); `PinchTracker` drives fullscreen by pinch. No Focus topic: bar controls use VoiceOver/Full Keyboard Access.
  - Linux: Ctrl replaces ⌘ where macOS has it; Ctrl+Q, Ctrl+W and plain Q quit (GNOME); F11, Enter and Alt+Enter fullscreen; Print screenshot; F1 or Ctrl+? (also Ctrl+/) show the panel. Keys are ignored when Super/Meta is held (compositor), and while a popover or text field has focus (`key_target_is_own`). Wheel steps accumulate smooth touchpad scrolling (`WheelSteps`, 40 px per step). `Inner::on_key` tracks held keys by hardware keycode to tell repeats from presses. Pure table, no GTK types, so it is unit tested (linux/src/input/tests.rs).
GOTCHAS:
- Windows X (`Command::SkipIntro`) skips the current episode chapter (yielding to eligible next-episode end prompts) or undoes an automatic skip. Tab reaches the visible series buttons after the bar. Fresh, unmodified Enter invokes the focused button or plays the next episode when the countdown shows with no focus. Fresh, unmodified Esc cancels the visible countdown first when no panel/menu is open, including in fullscreen (`App::next_prompt_key`). Shift+X marks the intro range; T cycles the sleep timer. Disappearing focused prompts move focus to a surviving prompt or bar control, or raise UIA focus to `ElemId::Root`.
- Windows: `Ctrl` rows ignore Shift; `[`/`]` are `KeyCode::Char` because they sit on different keys per layout, and are fired once (no repeat).
- macOS: bare-key menu items only work while the player window is key (`MenuCommand.usesBareKey`), else they would swallow typing in other windows. A test checks `KeyMap` keys against `KeyBindings` so the panel stays honest.
- Linux: Up/Down belong to the empty state rows when it has focus (`empty_state_owns_arrows`).
- Linux `input::tooltip_key(cmd)` gives the key shown in bar button tooltips (a plain letter in lowercase when one exists, else the first binding), like Windows `tooltip_key`.
CHANGE: add/rename a key → edit the table row (windows/src/input/table.rs, linux/src/input/bindings.rs, macos KeyBindings.swift + `KeyMap`), add the `Command`/`KeyAction` handler in `execute`/`perform`, mirror it on the other two platforms, run input tests (windows/src/input/tests.rs, linux/src/input/tests.rs, macos InputTests.swift).
SEE: features/series-playback, features/shortcuts-panel, features/menus, features/controls-bottom-bar, features/video-360, features/osd, features/window-management, features/playlist
