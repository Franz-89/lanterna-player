---
type: Agent Card
title: Accessibility
description: Exposes the custom-drawn player controls to screen readers (UI Automation, VoiceOver, AT-SPI) with shared names, roles, values and announcements.
tags: [accessibility, uia, voiceover, at-spi, screen-reader]
status: active
source_kind: agent-written
timestamp: 2026-12-25T01:22:39+01:00
covers: [windows/src/a11y.rs, windows/src/a11y/**, windows/kit/src/a11y.rs, windows/kit/src/a11y/**, macos/Sources/Lanterna/a11y/**, macos/Tests/LanternaTests/a11y/**, linux/src/a11y.rs, linux/src/a11y/**]
src_hash: 660806be26d2
---
PURPOSE: controls are painted by the app (Windows GDI/D2D layer, Linux GTK layer, macOS custom views), so the OS knows nothing about them. This feature builds the accessibility tree by hand so NVDA/Narrator, VoiceOver and Orca read bar buttons, sliders, panels and on-screen messages. Names, roles and values are the same on the three apps (Italian labels come from shared i18n).
ENTRY:
- Windows: `uia::answer_root` on `WM_GETOBJECT` (window/wndproc.rs, installer window/accessibility.rs) → `RootProvider` / `ElementProvider` (windows/src/a11y/uia.rs) → `App::uia_*` (a11y/bridge.rs).
- Linux: `Layer::start_a11y` (controls/layer.rs) builds `Tree` (linux/src/a11y/tree.rs) lazily; `describe` (spec.rs) makes the `Spec` list from the layer `Model`.
- macOS: no central tree; views are real `NSView`s with accessibility properties. `NSView.panelElement` (a11y/ActionAccessibilityElement.swift) makes stand-ins for drawn parts; `Announcer.say` speaks messages.
FLOW:
1. Model change → snapshot of exposed elements (name, role, rect, enabled, focus, range, toggle, selected, value).
2. Windows: UIA asks provider → `App::uia_info/children/parent/hit/focus`; actions → `uia_invoke/toggle/select/set_range/expand/collapse/focus_bar`. Events: `events::changes(before, after)` + `bar_structure_changed` → `uia::raise_name_changed/value_changed/toggle_changed/enabled_changed/offscreen_changed/root_structure_changed`; overlay/playlist/gear structure and focus raised by panels/overlay.rs, playlist_ui.rs and gear_ui.rs. Gear also raises text Value, SelectionItem and ExpandCollapse property changes.
3. Linux: `describe` → `Tree` pushes only changed specs to GTK accessible objects (nodes.rs); screen reader value set → `a11y_value` (value.rs) → same path as pointer drag.
4. On-screen message (OSD) → announcement on all three (below).
DATA:
- Linux transcript panel (`transcript_specs`): group `Transcript` after the bar, `TranscriptList` with the described lines as list items (playing one selected), `TranscriptMessage`, `TranscriptButton(Part)` (ShowTranslations a switch); absent under a side panel; hidden lines that scrolled away are dropped. Announcements from `transcript_changed`.
- Layer rows of a model's gear are toggles (Windows UIA toggle pattern in `a11y/bridge/gear.rs`, Linux `a11y/spec.rs` check rows, macOS `checkBox` role with a 0 or 1 value); they stay in place when toggled.
- Gear providers use a stable item identity within the view and panel instance. An expanded row remains the UIA parent of its in-place submenu, while inactive rows reject actions. Category names include their current values and accepted UIA navigation flushes immediately.
- Windows `ElemId` (uia.rs): Root, Bar(WidgetId), Orient, AudioTitle/Details, Settings*/About*/Shortcuts*/Playlist*/Gear* panes, rows, segments, list/menu items, and the transcript panel (`bridge/transcript.rs`: `TranscriptPane` after the bar, `TranscriptList` with the described lines as list items (playing one selected, invoke seeks, `SetFocus` moves the panel focus), `TranscriptMessage`, `TranscriptButton(Part)`; structure events and announcements from `transcript_changed`). Bar elements cover `Previous`, `PlayPause` (relabelled `acc_replay` at EOF), `Next`, `Mute`, collapsible `Volume` (exposed in the tree with `offscreen = true` while collapsed), `Elapsed` (`acc_elapsed`), `Seek`, `Total` (`acc_total`), `Transcript` (compact bar, toggle pattern, opens and closes the panel), `Subtitles` (`Toggle` pattern, disabled at 40% alpha when unavailable), `Settings` (gear menu), `Pip`, `Cast`, and `Fullscreen`. `GearPane` exposes `Role::Menu`, `GearItem` exposes `Role::MenuItem` with `Value`, `SelectionItem` and `ExpandCollapse` patterns, and `GearBack` is a `Role::Button`. `Role`: Button, Slider, Text, CheckBox, RadioButton, Group, Pane, List, ListItem, Menu, MenuItem. Linux `Key` mirrors `ElemId`; `Role` adds Switch (Orca).
- Seek slider: 0..duration seconds, text "01:23 di 10:00"; volume 0..130 % locally on Windows/Linux and 0..100 % on macOS and while casting (muted = 0). Windows exposes both numeric RangeValue and percentage text. Orient sphere = button "Ripristina vista", value heading, help heading + field of view.
- Windows photo editor (a11y/bridge/photo_edit.rs): one element per part of the core panel, its id from `PartId::code()`; the crop frame is one element with name and size, without one per handle.
- Photo editor texts read aloud when they come or change: `PartId::is_spoken()` in core, for the three apps.
CONTRACT:
- Announcement priority is one shared rule: every message is queued after current speech, never interrupts, errors included. Windows `Processing::Queued` (`osd_notification`, events.rs) via `UiaRaiseNotificationEvent`; macOS `NSAccessibilityPriorityLevel.medium`; Linux `Priority::Medium` (`announcement`, announce.rs).
- Windows kit `uia` (windows/kit/src/a11y/uia.rs: `options`, `answer_root`, `clients_are_listening`, `null`, `unavailable`) is shared with the installer's own provider (windows/setup/src/ui/window/accessibility.rs).
- Windows UIA events: name change; range value only when the rounded number changes (a ticking seek bar must not flood); toggle, enabled (`UIA_IsEnabledPropertyId`), offscreen (`UIA_IsOffscreenPropertyId`), and root structure (`ChildrenInvalidated`) changes when bar children appear/disappear or `Volume`/controls change visibility.
- Windows `ElementProvider::SetFocus` routes bar elements (`ElemId::Bar`) through `App::uia_focus_bar` (same focus path as Tab, waking auto-hidden controls).
RULES:
- Windows Statistics and Phone remote share the settings pane tree with their own localized titles, row IDs and action button names. The address dialog uses a native edit control.
- Linux volume and mute are disabled with the receiver-volume description while passthrough is negotiated, except that a mute that is on can still be turned off; the volume setter refuses the change. The statistics panel is named by its title and rows read as label and value.
- Windows volume and mute expose the receiver-volume help text while audio passthrough is active.
- Nothing raised without a listener: Windows keeps a lightweight child/property baseline (`bar_snapshots`, skipping `ClientToScreen` and full `Info` construction) independent of `clients_are_listening()` and raises events only while a client is subscribed; `uia_focus_bar` revalidates widget availability after `activity()` wakes and relayouts the bar. Linux builds nothing until AT asks for children or the focus ring first moves.
- Language switch renames elements: `uia_names` before, `uia_announce_renames` after (i18n/language.rs).
- Linux gear panel (`gear_specs`): group `Gear` named like the settings, `GearBack` button (description = page title) on sub-pages, `GearItem(i)` per row: a button with the current choice as description, or a radio with checked state for choices. Windows names rows "label, value" with menu roles; Linux follows its other panels.
- The names of the bar controls are core's `BarFacts::name` on the three apps: `Subtitles` is "unavailable" without tracks, play becomes `Replay` at the end, the total time is "Time remaining" while it counts down, the slideshow is a switch named "Slideshow" on Windows and Linux and a button named start/stop on macOS, which exposes no on/off state for it. Linux bar elements follow `Bar::a11y_widgets`: the bar left to right, then the buttons above it; the collapsed `Volume` slider is still exposed right after `Mute`; `Elapsed`/`Total` are buttons; `Settings` and `Pip` are buttons.
- No announcement for an empty message; Linux also none while a slider is dragged with the pointer (screen reader reads the value itself); macOS announces only the final volume value of a drag.
- Controls stay in the tree while hidden (fade/auto-hide only change opacity). Auto-hide keeps them shown while the system reports a screen reader, on the three apps (`ControlsState.screen_reader`, features/controls-bottom-bar); on macOS assistive focus shows them.
- Linux: setting a slider value above 0 unmutes, as keys do. While Orca sits on the seek bar of a playing video the value is held and re-sent on a jump, otherwise Orca reads the time every second.
  Per platform (why):
- Windows: providers are thin (id + ask `App`), not agile (`Agile = false`) and created with COM threading so UIA calls run on the UI thread between messages; `query` fails the call when the app is busy/gone. Offscreen flag marks hidden bar controls.
- Linux: GTK only gives AT-SPI actions to widgets, so drawn controls have none; Space/Enter on the focused control presses it (`Layer::connect_a11y_activate`). GTK >= 4.10 non-widget accessibles. Hidden controls are removed children and return as the same object (GTK reports everything as showing; no offscreen).
- macOS: `NSAccessibilityElement` stand-ins need `screenFrame(of:)` because flipped views mirror frames. Announcements are the only way a message reaches a blind user there. The video area is an element "Video: <title>" (`VideoAreaView`).
- macOS accessibility lives in many UI files not owned here (grep `setAccessibility|accessibilityLabel`): controls/ (BottomBarView, SliderView `onAccessibilityStep/Set`, TimeLabel, IconButton), video/VideoAreaView, audio_mode/AudioView, empty_state, panels/* (settings `+Accessibility`, about, shortcuts, playlist), view360/OrientSphereView.
- Linux: the Skip and NextPlay bar specs are named by the prompt label ("Skip intro", "Next episode") with the prompt help as description; the sleep and skip messages are announced through `layer.announce`.
GOTCHAS:
- Windows: a provider held by a screen reader outlives the screen it described: what an overlay covers is checked again when it is invoked (`transcript_on_screen`).
- Series buttons are `ElemId::Bar(WidgetId::Skip | NextPlay)` below the root while visible. Names match the action; HelpText gives the skip message or following episode. Tab and Invoke use the same visible buttons. When a focused prompt disappears, focus moves to a surviving prompt or bar control, or UIA is notified that focus returned to `ElemId::Root`.
- The volume range of the bar's accessible slider is core `volume_limit(casting)` on every app: `VOLUME_MAX` for local playback, `VOLUME_NORMAL` (100) while casting.
- Windows `Bar` elements come from `WidgetId`; adding a bar widget needs bridge/bar.rs naming or it is silent.
- Linux Orca stays on a control after the bar hides; `Tree` keeps the last focused control until another takes focus or the window deactivates.
- Tests: windows a11y/*/tests.rs (pure), linux a11y/tests.rs (`describe`, `announcement`), macOS AccessibilityTests.swift (sink `Announcer.sink`). Real screen reader sessions are not covered.
- Phone remote panel (`PanelKind::Remote`): rows named as Windows; an action row with no value describes itself with its detail (the link, the connected phones). The QR row is a non-focusable label described by the pairing link.
CHANGE: new control → Windows `ElemId` + `uia_info/children/parent` + bridge file of its panel; Linux `Key` + `describe`; macOS set label/role on its view. New message path → call `uia_announce` / `announcement` / `Announcer.say`.
SEE: features/series-playback, features/controls-bottom-bar, features/i18n, features/settings-core
- macOS gear panel: the glass view is a `menu`; Back is a `button` valued with the page title; each row is a `menuItem` named "label: value", `selected` for the checked choice and `expanded` false for rows that open a page (`GearContentView.accessibilityChildren`, rebuilt on page changes). The keyboard focus ring over the bar is not an accessibility element and never becomes first responder, so VoiceOver's cursor and Full Keyboard Access are unaffected.
