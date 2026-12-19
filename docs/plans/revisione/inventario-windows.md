# Lanterna Windows inventory (windows/, windows-kit/, setup/, installer/)

Snapshot: /private/tmp/claude-501/s/453998342241/scratchpad/snap. Line counts are `wc -l`. All paths are repo-relative.
Crates: `lanterna` (windows/, bin `lanterna`), `lanterna-kit` (windows-kit/, lib), `lanterna-setup` (setup/, lib + bins `lanterna-setup`, `lanterna-uninstall`, `lanterna-pack`). Root `Cargo.toml:2` lists `members = ["core", "windows", "windows-kit", "setup"]`. Versions are equal (0.7.1) in all four and the release workflow checks them (see section 5).

## 1. Feature map

Notation: `path (lines)`. `app.rs:a-b` = a range inside the file.

| Feature | Files | Notes |
|---|---|---|
| app-lifecycle/startup | windows/src/main.rs (289); app.rs:353-688 (App::new, init_ui, rebuild_ui, close_requested, end_session, destroy_window, save_settings); app.rs:73-352 (WM_APP/TIMER consts, `App`/`AppInit`/`Options` structs, thread-local `APP`, `with_app`, `end_session_action`); wndproc.rs (385) | main.rs parses argv (`--measure`, `--profile-dir`, `--verbose`, `--mpv-opt`, `--dpi`, debug-only flags), COM init, message loop. wndproc.rs translates Win32 messages into `App` calls. |
| single-instance / file open | single.rs (235); app.rs:1542-1598 (open_path(s), external, file picked); app/integrations.rs (196) (handles requests from other instances); dialogs.rs:182-249 (file picker thread) | Named mutex + WM_COPYDATA. |
| window (frame, fullscreen, size memory) | window.rs (719); app.rs:689-837 (on_size, fit video, dpi change, enter/exit size-move, fullscreen); windows-kit/src/window.rs (61: icon, `style_frame`, `client_size`, `dpi_of`); app.rs:1529-1541 (window title) | window.rs also holds PiP window code and the audio-mode frame (see misplaced). Audio width memory: window.rs:136-160 (`audio-width` file). |
| video-render | engine.rs (521) (bridge UI thread to `lanterna-core`/libmpv, `Engine`, `CoreEvent`, `BootParams`); app.rs:1202-1541 (core events, loaded/ended/error); window.rs `VIDEO_CLASS` container | Rendering itself is in core/libmpv; the app only owns the child window. |
| bottom-bar/controls | ui/bottom_bar.rs (642); windows-kit/src/widgets.rs (230); windows-kit/src/controls.rs (116); app.rs:838-966 (bar_view, sync_bar, redraw, flush); app.rs:1896-1950 (sliders, volume); ui/mod.rs:360-375 | `widgets.rs` (hit testing, slider geometry) is used only by windows. |
| scrub/seek + thumbnails | ui/thumb.rs (258); app.rs:1896-2038 (scrub_to, update_tooltip, thumb timers/worker); ui/mod.rs:548-583 (thumb, tooltip) | Thumbnail worker owns the core `ThumbnailGenerator`. |
| settings-panel | ui/settings_panel.rs (1932); app/settings_ui.rs (344); app/preferences.rs (293); ui/mod.rs:76-86,584-656,804-830 | Settings rows also contain speech/translate/cast/update rows (see splits). |
| about-panel | ui/about_panel.rs (482); app/about_ui.rs (214); ui/mod.rs:657-684,782-803 | |
| shortcuts-panel (F1) | ui/shortcuts_panel.rs (715); app/shortcuts_ui.rs (188); ui/mod.rs:685-745 | Reads `input::BINDINGS`. |
| empty-state | ui/empty.rs (222); windows-kit/src/controls.rs `draw_lantern*` (8-52); app/recent_ui.rs (282) (Continue-watching rows, worker); ui/mod.rs:384-449 | |
| menus (context menu) | menu.rs (1283); app/menu_ui.rs (218); menu.rs:536-678 native popup (dark menus, `show`) | |
| input/shortcuts | input.rs (817); app.rs:2039-2126 (key down, char, focus), app.rs:2127-2367 (`execute(Command)`); app.rs:1623-1895 (pointer) | `input.rs:226-546` is the 320-line `BINDINGS` table. |
| tracks (audio/subtitles) | app.rs:2305-2347 (cycle_subtitles/audio), app.rs:1590 (load_subtitles); menu.rs (track items); windows-kit/src/strings.rs:384-440 (track labels, language names) | No dedicated module. |
| subtitle generation (whisper) | speech/{mod 218, worker 423, install 294, procs 380, logic 669, gpu 1061, models 954, coord 183}; app/speech_ui.rs (588); firewall n/a | Extra feature name: **speech-generate**. gpu.rs is hardware probing (Vulkan) shared with translate. |
| subtitle translation | speech/translate.rs (1447); speech/auto.rs (677); app/translate_ui.rs (790); app/auto_translate_ui.rs (910); credential.rs (275) (legacy key cleanup) | Extra feature name: **speech-translate**. `speech/llama-cpp-LICENSE.txt` is `include_str!`-ed at speech/install.rs:114. |
| playlist | ui/playlist_panel.rs (294); app/playlist_ui.rs (238); app.rs:2281-2304 (step_file) | |
| resume | app/recent_ui.rs (282); core `Settings`/resume in core; windows-kit strings `resume()` | Resume data itself is in core. |
| view-360/look/compass | look360.rs (238); ui/orient_sphere.rs (255); app/look_ui.rs (254); app.rs:131-138 (`LookDrag`) | |
| pip | app/pip.rs (63); window.rs:73-92, 457-620 (PiP state, enter/leave, aspect, hit test, rounded corners) | |
| cast | cast.rs (1443); app/cast_ui.rs (565); firewall.rs (367); ui/bottom_bar.rs (`cast` layout flag) | cast.rs:760-786 holds `SleepGuard` (power, see below). |
| media-session (SMTC) | smtc.rs (266); app/integrations.rs (196) | |
| taskbar/dock | taskbar.rs (382) (thumb toolbar, progress); app/integrations.rs | |
| accessibility (UIA) | uia.rs (657) (providers); app/uia_bridge.rs (835) (App side); windows-kit/src/uia.rs (20); setup/src/ui/window/accessibility.rs (307) | `uia.rs` calls `with_app` (query into `App`), so it depends on `app`. |
| strings/i18n | windows-kit/i18n/*.toml (10 x 476); windows-kit/build.rs (132); windows-kit/src/strings.rs (652); windows-kit/src/util.rs (language fns 15-65); app/language.rs (184) | i18n/*.toml are shared with linux and macos builds (section 5). |
| theme/design-tokens | windows-kit/src/theme.rs (225); windows-kit/src/notice.rs (93) | macOS/Linux sources cite these files in comments. |
| animation | windows-kit/src/anim.rs (171); app.rs:967-1048 (timer, `animate`, `current_value`); ui/scene.rs (545) (compositor layers) | |
| graphics foundation | windows-kit/src/gfx.rs (717); ui/mod.rs (978); ui/scene.rs (545); ui/audio.rs (82) | Extra: **gfx/compositor**. |
| osd/notices | app/osd.rs (136); app.rs:1049-1095; windows-kit/src/notice.rs; ui/mod.rs:450-547 | Extra: **osd**. |
| dialogs | confirm.rs (1045) (dark modal); dialogs.rs (284) (ask wrappers, file picker thread, screenshots dir) | See misplaced. |
| updates | update.rs (744); download.rs (627) (WinHTTP + SHA-256, also used by speech/install); app.rs:620-669 (update timer/tasks) | |
| installer/setup | setup/ (7320 total: lib.rs 1096, ui/*, payload, registry, restart, ownership, self_delete, cli, win, bins, tests 404 + tests/lifecycle 685); installer/ (build.ps1 107, test-install.ps1 300, README.md 81, THIRD-PARTY-NOTICES.txt 117) | |
| logging | logging.rs (59) | |
| power/inhibit | cast.rs:760-786 (`SleepGuard`: keep-awake during cast). Playback inhibit is in core | Candidate for its own module. |
| file-associations | app/language.rs:100-175 (`update_associations`, registry association values per language); setup/src/registry.rs (347) | Associations written by the installer; the app only rewrites display strings. |
| timing | timing.rs (100) | |
| audio mode / cover art | app/audio.rs (107); ui/audio.rs (82); window.rs:136-222 (audio frame) | Extra: **audio-mode**. |
| screenshot | app.rs:2348-2367; dialogs.rs:251 (`screenshots_dir`); app.rs:341-352 helpers | |
| build/tools | windows/build.rs (133), lanterna.rc (3), lanterna.manifest (25), assets/lanterna.ico, windows/tools/* (ps1 checks, harness/*.cs, build-libmpv.sh 619, make-icon.ps1) | tools/ is manual verification scripts, not referenced by CI. |

## 2. Current folder layout

```
windows/ (crate `lanterna`; 35,974 lines total incl. tools)
  Cargo.toml  build.rs  lanterna.rc  lanterna.manifest  .gitignore  assets/lanterna.ico
  src/
    main.rs wndproc.rs window.rs engine.rs app.rs   (+ app/ 17 files: about_ui audio auto_translate_ui cast_ui integrations language look_ui menu_ui osd pip playlist_ui preferences recent_ui settings_ui shortcuts_ui speech_ui translate_ui uia_bridge)
    cast.rs confirm.rs credential.rs dialogs.rs download.rs firewall.rs input.rs logging.rs look360.rs menu.rs single.rs smtc.rs taskbar.rs timing.rs uia.rs update.rs util.rs
    speech/  auto coord gpu install logic mod models procs translate worker (+ llama-cpp-LICENSE.txt)
    ui/      mod about_panel audio bottom_bar empty orient_sphere playlist_panel scene settings_panel shortcuts_panel thumb
  tools/     *.ps1 (check-*, verify-*, Input, Smtc, bench, smoke, make-icon), harness/*.cs, build-libmpv.sh

windows-kit/ (crate `lanterna-kit`)
  Cargo.toml build.rs i18n/{de,en,es,fr,it,ja,ko,pt-BR,ru,zh-Hans}.toml
  src/ lib.rs anim controls gfx notice strings theme uia util widgets window

setup/ (crate `lanterna-setup`)
  Cargo.toml build.rs setup.manifest testdata/inno-registry.txt
  src/ lib.rs cli fs_ops ownership payload registry restart self_delete tests win ui.rs
       bin/{setup,uninstall,pack}.rs   ui/{model,shell,view,window}.rs   ui/window/accessibility.rs
  tests/lifecycle.rs

installer/  .gitignore (dist/, .cargo-home/, .codex-target/)  README.md  THIRD-PARTY-NOTICES.txt  build.ps1  test-install.ps1
```
Root has no `.cargo/`. `.github/workflows`: dco, linux, pages, release (Windows+macOS+Linux), whisper-runtime. Root `tools/` (inject-*.py, make-samples.sh, whisper-runtime/README.md) is not Windows-specific.

## 3. Files over ~600 lines: responsibilities and pure-move splits

General rule that makes most of this a pure move: a `#[cfg(test)] mod tests { ... }` block can become `#[cfg(test)] mod tests;` with the body in `<file>/tests.rs` (Rust 2024 allows `foo.rs` + `foo/tests.rs`). It is a child module, so `use super::*` and private items stay visible: no API change. Test sizes (lines): settings_panel 706, translate 713, menu 605, models 505, gpu 469, auto 352, cast 339, logic 324, bottom_bar 204, shortcuts_panel 205, strings 202, input 178, update 176, auto_translate_ui 174, download 170, confirm 131, translate_ui 114, ui/mod 110, view 104, window 95, uia_bridge 93, uia 66, app 44. After extracting tests the only files still >600 are app.rs (2380), settings_panel (1226), cast.rs (1104), menu.rs (678), speech/translate (734), gpu (592, ok), confirm (914), ui/mod (868), auto_translate_ui (736), uia_bridge (742), input (639), update (568 ok), window (624), gfx (717), setup lib.rs (1096), setup ui/window.rs (1090), setup lifecycle (685).

Visibility rule used below: all child modules of `app` (and `ui`) see private fields of `App`/`Ui` (descendants of the defining module). A method moved into a sibling file that was private (`fn x`) and is called from elsewhere needs `pub(super)` (existing code already uses that pattern). Marked **VIS** where this is needed. Items marked **PURE** need no change beyond `mod` lines and `use`.

### windows/src/app.rs (2424)
Single `impl App` (353-2367). Proposed child modules under `app/` (each `impl App` block, moved as is):
- 1-72 imports, `video_dimensions`; 73-352 consts/structs/thread-local/`with_app`/`end_session_action` + local helpers 336-352: stay in app.rs (state core, ~350) or move structs to `app/state.rs` (**PURE**, re-export with `pub use`/`use` needed for `crate::app::{App, AppInit, Options, TIMER_*, WM_*}` paths: main.rs:50 and wndproc/uia/etc. use these; keep `pub use state::*` in app.rs).
- `app/lifecycle.rs`: 353-688 (new, init_ui, rebuild_ui, close_requested, end_session, destroy_window, save_settings). `new` builds all fields so needs private field access (OK, descendant). **VIS** for `client`, `rebuild_ui`, `with_ui`, `gfx_failed`, `save_settings`, `destroy_window` used by siblings.
- `app/updates.rs`: 620-669 (exit_update_info, registry_auto_update, auto_update_enabled, on_update_timer, trigger_update_tasks) **VIS** (`auto_update_enabled` already `pub(super)`).
- `app/geometry.rs`: 689-837 (on_size ... toggle_fullscreen). **VIS** (`can_fit_video`, `apply_video_fit`, `refit_current_video`, `after_geometry_change`, `sync_sub_inset`, `audio_width_dip` called from others).
- `app/draw.rs` (+ animation): 838-966 bar_view/sync_bar/working/redraw/flush; 967-1048 animation; 1049-1095 OSD (merge into existing app/osd.rs). **VIS**.
- `app/controls_visibility.rs`: 1096-1201 (cursor, show/hide controls, idle timer).
- `app/core_events.rs`: 1202-1541 (on_core_events, on_state, on_loaded, on_ended, on_error, after_media_change, set_window_title). This is the largest chunk (340).
- `app/open_files.rs`: 1542-1598.
- `app/pointer.rs`: 1599-1895 (timers 1599-1622, pointer 1623-1895 incl. `activate`).
- `app/scrub.rs`: 1896-2038 (sliders, tooltip, thumb timer/worker).
- `app/keyboard.rs`: 2039-2126.
- `app/commands.rs`: 2127-2367 (`execute`, seek, speed, chapter, file step, cycle subtitles/audio, screenshot) + `insta360_notice` 2368-2380.
- `app/tests.rs`: 2381-2424.
Statics like `thread_local APP` stay in app.rs. All moves are PURE except the VIS items.

### windows/src/ui/settings_panel.rs (1932)
- 1-236 row model (`RowId`, `Control`, `Row`, `Part`, `Stop`, `Change`, `Outcome`, `PanelKey`) -> `ui/settings_panel/model.rs`.
- 237-327 value tables (`LANGUAGES`, `SEEK_STEPS`, ..., `language_options`/`language_choice`) -> `values.rs`.
- 328-478 `UpdateCheckStatus`, `ModelsView` + formatters (speech/hardware-aware view model) -> `models_view.rs`.
- 479-752 `rows_for`/`rows_with` (builds all rows), `processor_check_control`, `apply_change` -> `rows.rs`.
- 753-1226 `SettingsPanel` (layout, hit testing, focus, click/key, draw) -> stays in `settings_panel.rs` (or `panel.rs`).
- 1227-1932 tests -> `tests.rs`.
Needs `settings_panel.rs` to become `settings_panel/mod.rs`-style (or keep file + folder) and `pub use` re-exports; private fns used across the new files (`fn heading`, `heading_height`, `info_value_height`, `measure_note_height`) need `pub(super)` **VIS**. Callers use `ui::settings_panel::{Row, RowId, Part, ...}`: keep via re-exports.

### windows/src/speech/translate.rs (1447)
- 1-124 Source/Config/cache helpers, `spawn`, `send/phase/stopped/nap`.
- 125-196 text helpers (`format_gib`, `unavailable_reason_text`, `confirm_text`).
- 197-261 model file lock/cleanup (`MODEL_FILES`, `cleanup_legacy_if_verified`, `delete_model_after_stopping_server`, `Backend`, `ensure_server`).
- 262-443 `run`, calibration (`finish_with_calibration`, `calibrate_cpu`, `finish_setup_with`).
- 444-734 `read_source`, `start_llama`, `translate_with` (the loop, 507-734).
- 735-1447 tests.
Split: `translate/{config,text,backend,run,calibrate,loop}.rs` + `tests.rs`. Test-only fns at 444-449, 502-506 (`finish_setup`, `translate`) go with tests or stay. **VIS** for `Backend`, `Text`, helpers shared between run and loop.

### windows/src/cast.rs (1443)
Already sectioned by banners: 39-131 adapters (`AdapterInfo`, `local_adapters`) -> `cast/adapters.rs`; 132-297 device discovery (`CastDevice`, `discover`, `merge_*`, `spawn_search`) -> `discovery.rs`; 298-338 firewall step -> `firewall_step.rs`; 339-759 start/stop jobs (`CastEvent`, `Relay`, `CastJob`, `spawn_start`, `Recasts`, `run_start`, `stop_in_background`, ...) -> `job.rs`; 760-786 `SleepGuard` -> separate `power.rs` (power/inhibit); 787-1023 `Machine`/`Phase`/`Effect` (pure state machine) -> `machine.rs`; 1024-1104 `Active`/`CastState` -> `state.rs`; 1105-1443 tests. All PURE if re-exported from `cast/mod.rs`; **VIS** for `SearchGuard`, `Relay`, statics `STOPS_IN_FLIGHT`.

### windows/src/menu.rs (1283)
- 1-277 model types (`Aspect`, `Action`, `MenuState` and sub-states, constants) -> `menu/model.rs`.
- 278-535 `Entry`, item builders, `build`, `build_cast` -> `menu/build.rs`.
- 536-678 native popup (HMENU, dark menus, `show`, `Anchor`) -> `menu/popup.rs`.
- 679-1283 tests (605 lines, >47% of the file) -> `menu/tests.rs`.
**VIS**: builders `radio`, `plain`, `delay_items` etc. used within build only (PURE).

### windows/src/speech/gpu.rs (1061)
1-22 doc, 23-168 Vulkan FFI structs/consts (`InstanceCreateInfo`, `MemoryProperties`, fn types); 169-324 `HardwareCache`, `hardware()`, `hardware_status`, `detect`, `available_ram`; 335-501 Vulkan probe; 502-592 CPU/RAM probe and device pick; 593-1061 tests. Split `gpu/{vulkan_ffi,probe,cpu,cache}.rs` + tests. **VIS** for FFI struct fields used by tests.

### windows/src/confirm.rs (1045)
23-... constants/layout (39-102), key logic (103-153), drawing (160-240), `Dialog` struct + Win32 (241-515), link helper (501-515), window creation/class (516-640), run loop and show variants (637-914) incl. `debug_show` (857-914), tests 915-1045. Split `confirm/{layout,draw,dialog,window,show}.rs` + tests. **VIS** (most items private, shared across the new files; thread-local state `with_dialog`).

### windows/src/ui/mod.rs (978)
`Ui` struct (110-146) + `impl Ui` (147-868) = geometry/commit (148-267), audio view (268-323), orient (324-359), bar/empty/OSD/working (360-547), thumb/tooltip (548-583), settings (584-656, 804-830), about (657-684, 782-803), shortcuts (685-745), playlist (752-781), widget helpers (830-868). Split into `ui/ui_geometry.rs`, `ui/ui_panels.rs` (settings/about/shortcuts/playlist accessors), `ui/ui_osd.rs`, etc. (`impl Ui` blocks in child modules see private fields) **VIS** for private fns `layout`, `audio_layout`, `working_area`, `shortcuts_width`. Tests 869-978 -> `ui/tests.rs` (already a child; fine).

### windows/src/app/auto_translate_ui.rs (910), app/uia_bridge.rs (835), app/translate_ui.rs (790)
- auto_translate_ui: 28-220 readiness/AutoUi state structs; 221-736 `impl App` auto_* methods (221-353 readiness/hardware, 354-535 check/lookup/cached, 536-735 ask/answer/start/finish); tests 737-910. Split `auto_translate/{state,readiness,check,run}.rs` + tests. **VIS** (many private `fn`).
- uia_bridge: one `impl App` 20-642 (snapshots + operations for bar, settings, playlist, about, shortcuts), helpers 643-742, tests 743-835. Split per panel: `uia_bridge/{bar,settings,about,playlist,shortcuts}.rs` + `tests.rs`. Needs a read of 20-642 to cut at method boundaries (not itemised here).
- translate_ui: types 27-213, `impl App` 214-676, tests 677-790. Split `translate_ui/{types,run,track}.rs` + tests.

### windows/src/input.rs (817)
16-170 types (`Command`, `Mods`, `Topic`, `Modifier`, `When`, `KeyCode`, `Binding`); 172-225 const row builders; 226-546 `BINDINGS` table; 547-639 mapping and key names; 640-817 tests. Split `input/{types,table,map}.rs` + tests. **VIS**: `row`, `row_when`, `row_char`, `letter` private const fns used by the table only (PURE if table holds them).

### windows/src/window.rs (719)
1-92 state/statics; 93-222 class registration, audio frame (`load_audio_width`, `set_audio_mode`, `fit_to_audio`); 223-456 placement/create/fit/capture/fullscreen; 457-620 topmost + PiP (`enter_pip`, `leave_pip`, `pip_size`, `constrain_aspect`, `pip_hit`); 625-719 tests. Split `window/{class,audio,placement,fullscreen,pip}.rs`. **VIS** for `PIP_ACTIVE`, `PIP_ASPECT`, `AUDIO_FRAMED` statics (accessed by several split parts), `WindowState`.

### windows/src/speech/models.rs (954), logic.rs (669), auto.rs (677)
Production code is only 449/345/325 lines; tests are 505/324/352. Extracting tests is enough (**PURE**).

### windows/src/update.rs (744), download.rs (627)
Non-test 568/457. Only tests extraction needed. update.rs mixes version parsing (64-135), state persistence (207-310), feed/check (311-445), install on exit (446-568); optional `update/{version,state,feed,install}.rs`.

### windows/src/uia.rs (657), ui/bottom_bar.rs (642), ui/shortcuts_panel.rs (715)
Non-test 591/438/510: tests extraction only.

### windows-kit/src/gfx.rs (717), strings.rs (652)
- gfx.rs: 1-54 colour/rect conversions; 55-238 `Fonts`; 239-307 `Gfx` device; 308-593 `Canvas` (drawing helpers, 285 lines); 594-717 `Panel` visual. Split `gfx/{fonts,device,canvas,panel}.rs` (**PURE**, re-export from `gfx/mod.rs`; `lanterna_kit::gfx::{Fonts,Gfx,Panel,Canvas,Align,Result,d2d_color,d2d_rect}` paths used by windows and setup must be preserved).
- strings.rs: 1-122 generated table glue (`include!(OUT_DIR/i18n.rs)`), language selection (11-94), `text`, `text_with`, `format_text`; 244-450 formatters (window title, audio details, compass, volume, speed, resume, chapter, about, updated_to, language_name, track_label); 451-652 tests. Split `strings/{lang,format,labels}.rs` + tests. **VIS**: `ACTIVE` static is cfg-gated; `include!` stays in the file defining `Key`/`Lang`.

### setup/src/lib.rs (1096)
1-37 imports/mod decls (mod tests declared at 13-14); 38-248 `Paths`, `Environment`, `InstallOptions`, rollback helpers; 249-335 cancel/progress; 336-935 `Engine` (install, uninstall, upgrade; ~600 lines); 936-1042 path helpers + swap enums; 1043-1096 `Shortcut` (COM). Split `engine/{paths,env,options,cancel}.rs`, `engine/install.rs`, `engine/uninstall.rs`, `shortcut.rs`, `pathutil.rs`. `normalize`, `path_key`, `is_inside` are `pub(crate)`. **VIS** for Engine's private methods when cut into two impl blocks across files.

### setup/src/ui/window.rs (1107) and view.rs (768)
- window.rs: 1-140 constants/events/`Job`; 140-516 `Ui` impl (Win32 host, 350 lines); 517-618 `Child`; 619-858 helpers + wndproc glue (with_ui, dispatch, 725-858); 859-1060 class/create/run_window; 1061-1090 `run`; accessibility already split into window/accessibility.rs. Split `window/{job,ui,child,wndproc,create}.rs`. **VIS** (module-private statics, `with_ui`).
- view.rs: constants/types (18-107), `Scene` impl (108-664) = page layouts, tests 665-768.

### setup/tests/lifecycle.rs (685)
Integration tests; no split needed (can move with setup/).

## 4. Misplaced code

1. window.rs holds PiP (457-620, statics 73-92) next to `app/pip.rs`; audio-mode frame (136-222) belongs with `app/audio.rs`. Feature `pip` is spread across window.rs + app/pip.rs; audio-mode across window.rs, app/audio.rs, ui/audio.rs.
2. cast.rs:760-786 `SleepGuard` (power keep-awake) is not casting logic.
3. cast.rs holds networking helpers (adapters 39-131) and the state machine (787-1104); firewall.rs is cast-only but sits at src root; `cast.rs`, `firewall.rs`, `app/cast_ui.rs`, menu `CastMenu` are one feature spread over 3 locations.
4. `confirm.rs` (1045, the dark modal) and `dialogs.rs` (284, thin wrappers + file picker + screenshots dir) are one feature in two files; `dialogs::screenshots_dir` (251) belongs with screenshot, `pick_file`/`take_picked` is file-open.
5. `credential.rs` (275) is a one-time cleanup of legacy translation keys: belongs under `speech/` (translate).
6. `download.rs` (WinHTTP + SHA-256) is shared by `update.rs` and `speech/install.rs`: neutral infrastructure at src root is fine, but its doc says shared; consider `net/` or `support/`.
7. Naming mismatches: `ui/mod.rs` is the big `Ui` compositor (978) not a module index; `ui/scene.rs` is compositor layers; `uia.rs` (root, providers) vs `app/uia_bridge.rs` vs `windows-kit/src/uia.rs` (20 lines of shared HRESULT helpers) vs `setup/.../accessibility.rs`: the provider tree is three-way split. `app/audio.rs` (App audio mode) vs `ui/audio.rs` (cover geometry) share a name with different roles. `app/language.rs` contains file-association registry rewriting (100-175) and Windows registry writes. `app/integrations.rs` bundles SMTC + taskbar + single instance dispatch. `app/preferences.rs` mixes menu preferences and audio-device discovery.
8. `util.rs` (windows 53 lines) re-exports kit utils and adds `os_language`, `loword/hiword/point_of/wheel_delta`, and `APP_USER_MODEL_ID` (used by installer comment, shared constant lives in the app not the kit/setup). `windows-kit/src/util.rs` mixes UTF-16 helpers (4-13), language (15-65), time formatting (67), and `Rect` (85-108): geometry belongs in widgets/gfx.
9. windows-kit boundary: `widgets.rs` (used by 1 windows file, 0 setup), `notice.rs` (6 windows files, 0 setup), most of `strings.rs` formatters (about, compass, speech, update) are player-only; kit's contract is "shared by app and setup", but only `strings` (Key/Lang/text_in/choose_language), `gfx`, `anim`, `theme`, `controls`, `util`, `window`, `uia` are used by setup. Conversely the kit's `i18n/*.toml` and docs are the cross-platform source of truth for Linux and macOS, so the folder name `windows-kit/i18n` is already misleading (macos/build.sh:36, macos/tools/gen-strings.py:194, macos/ffi/src/strings.rs:98, linux/build.rs:41). `controls.rs` mixes empty-state lantern drawing (8-52) with settings controls (53-116).
10. `app.rs` mixes: state, startup, updates, geometry, drawing, animation, OSD, cursor, core events, pointer, keyboard, commands, screenshot (section 3).
11. `settings_panel.rs` contains view models for speech/translation models, update status and cast quality (328-478, 700-719): feature knowledge inside the panel file.
12. `installer/THIRD-PARTY-NOTICES.txt` is a runtime resource consumed by `windows/build.rs:62` (copied next to the exe) as well as by `installer/build.ps1:57`; `windows/assets/lanterna.ico` is consumed by `setup/build.rs:12,32`. These two cross-references are the only file couplings between the folders besides Cargo deps.
13. `windows/tools/build-libmpv.sh` (619) is a deps-build script referenced by README.md:58, installer/build.ps1:30, installer/README.md:41,44; it is not a verification script like the rest of windows/tools.

## 5. Proposed target tree and path changes

### Target tree (Option A, minimal Cargo churn: `windows/` stays the app crate, the other crates nest inside it)
```
windows/
  Cargo.toml build.rs lanterna.rc lanterna.manifest assets/lanterna.ico
  kit/                 (was windows-kit/; package name lanterna-kit unchanged)
    Cargo.toml build.rs
    i18n/*.toml        (or move to repo-level `i18n/` as cross-platform strings, see note)
    src/ lib.rs  gfx/{mod,fonts,device,canvas,panel}  anim controls notice  strings/{mod,lang,format,labels}  theme uia util widgets window
  setup/               (was setup/; package lanterna-setup)
    Cargo.toml build.rs setup.manifest testdata/ tests/lifecycle.rs
    src/ lib.rs engine/ ... ui/ bin/
  installer/           (was installer/)
    README.md THIRD-PARTY-NOTICES.txt build.ps1 test-install.ps1 .gitignore
  tools/               (unchanged)
  src/
    main.rs
    app/                      state, lifecycle, updates(*), geometry, draw, animation, controls_visibility, core_events, open_files, pointer, scrub, keyboard, commands, tests; tests/
      (existing app/*_ui.rs grouped by feature: below)
    features/ (optional grouping, each a folder with its engine + `*_ui` side)
      cast/        cast (split), firewall, cast_ui, power (SleepGuard)
      speech/      existing speech/*, speech_ui, translate_ui, auto_translate_ui, credential
      updates/     update, download
      playlist/    playlist_panel, playlist_ui
      view360/     look360, orient_sphere, look_ui
      pip/         pip (window.rs PiP part), app/pip.rs
      audio_mode/  audio (app + ui), window audio frame
      recent/      recent_ui, empty (ui/empty.rs)
      settings/    settings_panel (split), settings_ui, preferences
      about/       about_panel, about_ui
      shortcuts/   input, shortcuts_panel, shortcuts_ui
      menu/        menu (split), menu_ui
      dialogs/     confirm (split), dialogs
      integrations/ single, smtc, taskbar, integrations, language(file associations part)
      accessibility/ uia, uia_bridge
    engine.rs window/ wndproc.rs ui/{mod,scene,bottom_bar,thumb,...} logging.rs timing.rs util.rs
```
Feature folders are optional; a smaller first step is only the tests extraction and the app.rs / settings_panel.rs / cast.rs / menu.rs / translate.rs splits. If feature folders are chosen, module paths in `main.rs:12-35` (`mod ...;`) and all `crate::x` / `super::` use paths change, but that is Rust path rewrites only (no logic change).

Option B (cleaner but touches more): `windows/app/` (crate `lanterna`), `windows/kit/`, `windows/setup/`, `windows/installer/`, `windows/tools/`. Then every `../vendor`, `../core` path gets one more `..` and CI paths `windows/Cargo.toml` change; avoid unless wanted.

Cargo workspace note: nested crate dirs inside another package dir are legal; the Windows `lanterna` package does not glob subfolders, so `windows/kit`, `windows/setup` do not collide with `src/`.

### Path changes needed for Option A (file:line)
Cargo and builds:
- Cargo.toml:2 `members = ["core", "windows", "windows-kit", "setup"]` -> `["core", "windows", "windows/kit", "windows/setup"]`.
- windows/Cargo.toml:15 `lanterna-kit = { path = "../windows-kit" }` -> `"kit"`; windows/Cargo.toml:74 dev-dep `path = "../windows-kit"` -> `"kit"`. windows/Cargo.toml:14 `../core` unchanged.
- setup/Cargo.toml:21 `../core` -> `../../core`; :22 `../windows-kit` -> `../kit` (in new location windows/setup/Cargo.toml).
- windows-kit/Cargo.toml: no relative paths. windows-kit/build.rs:14 uses `CARGO_MANIFEST_DIR/i18n`: unchanged if i18n moves with it.
- setup/build.rs:12 (`rerun-if-changed=../windows/assets/lanterna.ico`) and :32 (`root.join("../windows/assets/lanterna.ico")`) -> `../assets/lanterna.ico`.
- windows/build.rs:62 `manifest.join("../installer/THIRD-PARTY-NOTICES.txt")` -> `manifest.join("installer/THIRD-PARTY-NOTICES.txt")`; comment :57. `../vendor/libmpv` at :21, :61 stay valid (windows/ depth unchanged) but about_panel.rs:417 (test, `/../vendor/libmpv/licenses/README.txt`) also unchanged. Option A moves `setup` and `kit` one level deeper so any `../vendor` in them would change (none exist).
- Cargo.lock: package names unchanged, no edit.
- .gitignore:22-23 (`# The installer binaries live in setup/src/bin`, `!/setup/src/bin/`) -> `/windows/setup/src/bin/` (the global `bin/` ignore at line 6 is why the negation exists).
- installer/.gitignore (`dist/` etc.) moves with the folder.

Scripts:
- installer/build.ps1:20 and installer/test-install.ps1:9 `$root = Split-Path -Parent $PSScriptRoot` points to repo root today; one level deeper it would be `windows/`. Needs `Split-Path -Parent (Split-Path -Parent $PSScriptRoot)` (script change, no logic otherwise). Then build.ps1:28 `'installer\dist'` -> `'windows\installer\dist'`; :57 `'installer\THIRD-PARTY-NOTICES.txt'` -> `'windows\installer\...'`; :24 `'windows\Cargo.toml'` and :30 `vendor\libmpv\licenses\README.txt`, :34 `cargo build -p`, :36 `target\release`, :48 `target\installer` stay if `$root` stays the repo root. test-install.ps1:10 `'installer\dist'`, :110 `windows\Cargo.toml`, :113 `build.ps1` via `$PSScriptRoot` OK. Doc strings: build.ps1:1-5,90 (`setup\build.rs`), test-install.ps1:7.
- windows/tools/*.ps1: use `$PSScriptRoot\..\..\target\release\lanterna.exe` and `..\..\samples` (20 occurrences); unchanged because windows/tools does not move. windows/tools/build-libmpv.sh header comments at :7, :517, :525 mention `windows/tools/`: unchanged.
- installer/build.ps1:3,5 and installer/README.md:3,41,44,70,77 mention `setup/`, `windows-kit`, `windows/tools/build-libmpv.sh`: text updates.

CI (.github/workflows):
- release.yml:86 `for f in core/Cargo.toml setup/Cargo.toml windows-kit/Cargo.toml; do` -> `core/Cargo.toml windows/setup/Cargo.toml windows/kit/Cargo.toml`. Also error text at :89 (the `$f` is dynamic). :57, :80, :82, :89 reference `windows/Cargo.toml` (unchanged).
- release.yml:186 (comment `setup/tests/lifecycle.rs`), :191-193 `cargo test -p lanterna -p lanterna-kit` / `-p lanterna-setup --lib --bins` (package names, unchanged), :192 message text mentions "windows-kit crates".
- release.yml:203 `powershell -File installer\build.ps1`, :205 `installer\dist\Lanterna-Setup-...`, :207 `Get-ChildItem installer\dist`, :219 `installer/dist/Lanterna-Setup-...-x64.exe` -> `windows\installer\...` / `windows/installer/...`.
- release.yml:452 (macOS job uploads artifact name `installer`, name only; check it downloads by name, no path).
- linux.yml:6 and :9 `paths: ["linux/**", "core/**", "windows-kit/i18n/**", ...]` -> `windows/kit/i18n/**` (or the new i18n location).
- whisper-runtime.yml, pages.yml, dco.yml: no references to these folders.

Cross-platform i18n consumers (must change if windows-kit/i18n moves; recommended to hoist to a shared top-level `i18n/` or keep in `windows/kit/i18n`):
- linux/build.rs:2 (doc), :41 `root.join("../windows-kit/i18n")`; linux/src/strings.rs:2 (doc); linux/src/ui/notice.rs:2 (doc ref `windows-kit/src/notice.rs`).
- macos/build.sh:36 (comment); macos/tools/gen-strings.py:5 (doc), :158 (generated header text), :194 `root.parent / "windows-kit" / "i18n"`; macos/ffi/src/strings.rs:98 `include_str!("../../../windows-kit/i18n/en.toml")`; macos/i18n/*.toml:2 (comments in 10 files); macos Swift doc comments: Strings.swift:3, InterfaceLanguage.swift:5, Theme.swift:143, Controls/NoticeSeverity.swift:4, Controls/OSDView.swift:94.
- Generated Swift file header at macos gen output (line 158 of gen-strings.py) would change text of a generated file.

Docs mentioning these paths (text only): README.md:34,58 (mentions `windows/`, `windows/tools/build-libmpv.sh`), docs/windows-app-spec.md, docs/macos-app-spec.md, docs/linux-app-spec.md, docs/verifiche-utente.md, docs/plans/lanterna-plan.md, docs/plans/sito-plan.md, docs/superpowers/specs/2026-12-18-*.md.

### Risks / flags summary
- Moving crates is path-only, but the three build scripts (windows/build.rs:62, setup/build.rs:12,32, installer scripts `$root`) and the shared i18n readers (linux/build.rs:41, macos gen-strings.py:194, macos/ffi/src/strings.rs:98, linux.yml:6,9) are the load-bearing edits.
- Tests extraction and splitting private items need `pub(super)`/`pub(crate)` bumps only where a moved private fn is called from another new module (marked VIS). Rename of `windows-kit` directory does not change package name `lanterna-kit`, so `use lanterna_kit::...` stays.
- `include!(concat!(env!("OUT_DIR"), "/i18n.rs"))` in strings.rs:6 must stay in the module that defines `Key`/`Lang`; if strings.rs is split, keep the `include!` in the parent (`strings/mod.rs`).
