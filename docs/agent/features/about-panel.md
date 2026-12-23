---
type: Agent Card
title: About panel
description: About overlay panel per platform: version, the list of bundled libraries read from the licence README, and the buttons that open the licences folder and the third-party notices.
tags: [about, licences, panel]
status: active
source_kind: agent-written
timestamp: 2026-12-23T00:22:03+01:00
covers: [windows/src/panels/about/**, windows/src/panels/about.rs, macos/Sources/Lanterna/panels/about/**, macos/Tests/LanternaTests/panels/about/**, macos/ffi/src/about.rs, linux/src/panels/about/**, linux/src/panels/about.rs, core/src/common/components.rs]
src_hash: c3363b688dc3
---
PURPOSE: shows the lantern, app name, version and tagline, and lists every bundled third-party library with version and licence (an obligation of the open-source licences Lanterna ships with). Two buttons open the licence texts and the third-party notices file.
ENTRY: core model `panels::about::AboutPanel` (features/panel-models), drawn by Windows `about_panel.rs` + `about_ui.rs` (opening, shell open); macOS `AboutPanelModel` / `AboutPanelView` + `SettingsController.openAbout` (`macos/Sources/Lanterna/panels/about/SettingsController+About.swift`); Linux `linux/src/panels/about/draw.rs` + `Inner::open_about` (`linux/src/panels/ui.rs`) + `about_outcome` (`panels/ui/outcomes.rs`).
FLOW:
1. Open: the app reads `<licences folder>/README.txt` and checks `THIRD-PARTY-NOTICES.txt`; version from `CARGO_PKG_VERSION` (Windows, Linux) or `CFBundleShortVersionString` (macOS).
2. Parsing: core `common::components::parse_components` (`core/src/common/components.rs`): lines `name version (licence)  source-url`; lines without a URL ignored; a commit id used as version shortens to 7 chars; only the first licence of a list is kept. macOS reaches it through FFI `parse_licence_components` (`macos/ffi/src/about.rs`, used via `AboutComponents.parse`).
3. Model feeds rows, scroll and buttons; keys/pointer → `Outcome::{None, Close, OpenLicences, OpenNotices}` → the app opens the folder or file with the system handler (Windows `ShellExecuteW`, Linux `open_path`, macOS `NSWorkspace`).
4. Buttons appear only when the folder / file exists (`has_licences`, `has_notices`); without the licences folder the panel shows "Licenses unavailable" and no buttons.
DATA: Licence locations: Windows `<exe dir>\licenses\README.txt`; macOS `Contents/Resources/Licenses`; Linux `linux/src/panels/about/licences.rs` searches next to the executable (portable build) then the installed data folders (`/usr/share/lanterna` for a distribution package); the first base that has anything wins.
CONTRACT: strings `about_*` in `shared/i18n` (`about_version` / `about_version_label`, `about_component_detail`, `about_component_spoken` for screen readers, `about_no_licenses`, `about_open_licenses`, `about_open_notices`); the build of each platform must ship the licence folder (see build-* / release cards).
RULES:
- Same size, glass look and 260 ms animation as the settings panel; shares its overlay slot, so opening About while settings is open swaps the content.
- The model is pure and shared by Windows and Linux; the app feeds data and performs actions. The Mac has a Swift port with the same parts (`Close`, `Licences`, `Notices`) and keyboard model.
- Keyboard focus starts on the close button; Tab moves between close and the two buttons.
GOTCHAS:
- Three copies of the component list parser exist only as thin wrappers; the rule lives in core, so change it there.
- Windows draws the panel through the compositor (`ui_about.rs`); both scale the lantern by core's `LANTERN_SCALE`.
- A development build without bundled licences shows the empty state: that is expected.
CHANGE: new button or line → core model (`Part`, `Outcome`), the two drawings, the Swift model + strings + tests (`core/src/panels/about/tests.rs`, `AboutPanelTests.swift`); parser change → `components.rs` and `macos/ffi/src/about.rs` test. Verify per-platform unit tests.
SEE: features/panel-models, features/settings-panel-windows, features/panels-scaffold, features/i18n, features/windows-installer, system/release-ci
