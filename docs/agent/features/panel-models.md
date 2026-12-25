---
type: Agent Card
title: Panel models
description: Core's models of the panels over the video (settings, statistics, picture information, phone remote, about, shortcuts, playlist, gear), with rows, geometry, hit test, scrolling and keyboard.
tags: [panels, settings, core]
status: active
source_kind: agent-written
timestamp: 2026-12-25T12:55:50+01:00
covers: [core/src/panels.rs, core/src/panels/about.rs, core/src/panels/gear.rs, core/src/panels/image_info.rs, core/src/panels/playlist.rs, core/src/panels/remote.rs, core/src/panels/scroll.rs, core/src/panels/settings.rs, core/src/panels/shortcuts.rs, core/src/panels/statistics.rs, core/src/panels/tests.rs, core/src/panels/text.rs, core/src/panels/about/**, core/src/panels/gear/**, core/src/panels/image_info/**, core/src/panels/playlist/**, core/src/panels/remote/**, core/src/panels/settings/**, core/src/panels/shortcuts/**, core/src/panels/statistics/**, macos/ffi/src/panel_rows.rs, macos/ffi/src/panel_rows/**]
src_hash: 58f5213b9207
---
PURPOSE: what a panel lists, where every part sits, what is under the pointer, how the keyboard walks through it and how it scrolls are one model in core. Windows and Linux only measure texts, paint and act on the outcomes; the Mac takes the rows from here and keeps its own Swift panels, except for file conversion, where it takes the whole layout.
ENTRY: `core/src/panels.rs` (`Scroll`, `PanelKey`, `close_rect`, `viewport_height`, `scroll_thumb`, `text_ids`) and one module for each panel: `about::AboutPanel`, `shortcuts::ShortcutsPanel`, `playlist::PlaylistPanel`, `gear::GearPanel`, `settings::SettingsPanel`; the panel of file conversion is `convert::ConvertPanel` (features/file-conversion). Rows: `settings::settings_rows`, `statistics::statistics_rows`, `image_info::image_info_rows`, `remote::remote_rows`. Bridge: `macos/ffi/src/panel_rows.rs`.
FLOW:
1. The app builds the rows in the interface language: `settings_rows(&Settings, &SettingsFacts, text)`; `SettingsFacts` carries the disk space of the speech models, the `ModelFacts` (on Windows and Linux from `ModelsView::from_hardware(..).facts(text)`, on the Mac from its `HardwareState`), the update rows (`None` when the system updates the app) and whether files can be written beside the videos.
2. `SettingsPanel::new(PanelKind, rows, height, PanelTexts)` measures the wrapped hints, values and the footnote with `PanelTexts::note_height`; `set_rows` measures only the texts it has not seen (`NoteHeights` keeps up to 512 heights by text, width, language and scale while the panel is open), keeps the scroll, and keeps the focus, the hover and a held press on the same `RowId`.
3. Pointer and keys → `hit` / `click` / `key` / `scroll_key` → an `Outcome`; `Outcome::Changed(Change)` → `apply_change(&mut Settings, change)` → true when something changed. In the gear, a check row of a model layer gives `Outcome::Switch(Action)`: the app runs the action and the panel stays open (choices still close it). Buttons (`SpeechSpace`, `ProcessorCheck`, `StatisticsCopy`, `RemoteStop`...) change no setting: the app handles them first.
4. The gear panel takes the platform and a text function and builds its pages with `menu::gear_page` (features/menus); `gear_rect` and `gear_max_height` place it above the bar.
DATA: no persistence. `RowId` has fixed numbers: UI Automation ids stay the same when the order changes; 17 and 18 belonged to rows that are gone.
CONTRACT: texts come through `Texts` by catalog id; `text_ids()` lists them so the Mac can hand them over; `SANDBOXED_ID` is the one text only Linux has. The information panel also labels the rows of a 3D model (`InfoField::Triangles`… `MissingFiles`), and `ShortcutsPanel::with_model_open` marks the panel listing the keys of a model, so an app rebuilds it when the open file changes that. UniFFI: `settings_rows`, `settings_after_choice`, `empty_statistics_rows`, `image_info_rows`, `phone_remote_rows`, records `PanelRow`, `PanelControl`, `StatisticsReading`, enum `RowId`.
RULES:
- Nothing here draws or knows a toolkit. Coordinates are panel-local, sizes from `crate::theme`.
- A hint or a `detail` (text that depends on the moment, it takes the place of the hint) is always shown whole, wrapped above its control; a value of an `Info` row wraps too.
- A choice the hardware cannot run is disabled and skipped by the arrows; a saved one shows as Automatic with `stored` set, so choosing Automatic replaces it.
- The remote panel opens on the link row, never on the button that turns the remote off.
- The statistics report and rows never carry credentials or a query (`source_label`); a location is only said to be there.
GOTCHAS:
- The rows of a `SettingsPanel` are private: only `set_rows` replaces them, because their heights are measured there.
- Windows wraps the gear model to give its rows UI Automation ids (`windows/src/panels/gear/gear_panel.rs`): what changes the page must go through the wrapper.
- The Mac panels (`SettingsPanelModel`, `AboutPanelModel`, `ShortcutsPanelModel`, `GearPanelModel`, `PlaylistModel`) keep their own geometry with the same numbers.
CHANGE: new settings row → `RowId` (new number) + `settings/rows.rs` (row and `apply_change`) + its texts in `text.rs` and `shared/i18n` + `settings/tests.rs`, and the name in `macos/ffi/src/panel_rows.rs`; the setting first (features/settings-core). Verify `cargo test -p lanterna-core panels::`.
SEE: features/file-conversion, features/photo-edit-panel, features/panels-scaffold, features/settings-panel-windows, features/settings-panel-linux, features/settings-panel-macos, features/playback-statistics, features/image-info, features/phone-remote, features/about-panel, features/shortcuts-panel, features/playlist, features/menus, features/transcript (`panels/transcript.rs`, its own card)
