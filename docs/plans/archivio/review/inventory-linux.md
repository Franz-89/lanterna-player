# Linux app inventory (linux/ + Linux CI), snapshot `.../scratchpad/snap`

All paths are relative to the snapshot root. Line counts are `wc -l`. Line ranges are from the outline greps (top-level items and `// ----` section markers), so they are exact for item starts and approximate (+/- a doc comment) for the end.

Key structural facts that drive everything below:
- One crate, `linux/Cargo.toml` (bin `lanterna`, `path = "src/main.rs"`, own `[workspace]`, depends on `../core`). `main.rs:3-25` declares 21 top-level modules (flat) plus `ui/`, `speech/`, `video/` directories.
- `ui/` is the real app: `ui/mod.rs` defines the private `struct Inner` (`ui/mod.rs:214`) and `struct State` (`:99`). 14 files add `impl Inner` blocks (`audio, auto_translate_ui, cast_ui, commands, look, menus, mod, options, panel_ui, pip, playlist_ui, speech_ui, translate_ui, video_ui`). They work only because they are descendants of `ui`, so they see Inner's private fields and private methods. This is the main constraint on any move (see section 3 and 6).
- Inline `#[cfg(test)] mod tests` is a large share of the big files (menu.rs 996 of 1917, settings.rs 763 of 2014, translate.rs 746 of 1786, models.rs 783 of 1302, cast.rs 560 of 1911, a11y.rs 575 of 1554, input.rs 397 of 1173, sphere.rs 410 of 1143 ...).
- No auto-update feature exists on Linux (grep for updater/update-check finds nothing; distribution is Flatpak).
- No `#[path]` attributes anywhere. Only three `include_str!/include!` of other files (listed in section 5).

## 1. Feature map

| Feature | Files (path, lines) | Notes |
|---|---|---|
| app-lifecycle/startup | `src/main.rs` 512; `src/startup.rs` 225; `src/session_end.rs` 204; `src/controller.rs` 1498 (life cycle 541-731) | main.rs: arg parsing, `--measure`, single instance via adw::Application, unix signals (`on_unix_signal` :196), `set_locale` :218, `show()` :237-415 (builds window + wires everything), `open_forwarded` :416, displayed-size watcher :431-480; tests :483. startup.rs: player creation on a background thread. session_end.rs: save settings/resume at session end (`deadline_armed`). |
| window | `src/window.rs` 1358; `src/ui/pip.rs` 96; `src/ui/audio.rs` 163 | window.rs: style/CSS `setup_style` :17, titles :33-48, initial size/geometry memory :50-140, PiP state machine :141-303, audio-window state :304-557, scaling/sizing (`Sizing`, `fit_client_size`, `scaled_client_size`) :558-875, `build()` :893-1031, fullscreen :1032-1070, tests :1071-1358. ui/pip.rs and ui/audio.rs are the controls-side `impl Inner` halves. |
| video-render (GL, dmabuf) | `src/video.rs` 322; `src/video/glarea.rs` 273; `src/video/offload.rs` 521; `src/video/dmabuf.rs` 955; `src/video/sphere.rs` 1143; `src/gl.rs` 104 | video.rs = `VideoView` + `VideoFrame` widget (imp :230) and backend choice (glarea default, offload via `LANTERNA_VIDEO=offload`). dmabuf.rs: GBM :149, EGL/GL :311, render targets :547. sphere.rs: 360 second pass shader (see view-360). gl.rs: GL proc-address lookup, used only by video/*. |
| bottom-bar/controls | `src/ui/layer.rs` 1170; `src/ui/layout.rs` 792; `src/ui/model.rs` 640; `src/ui/paint.rs` 471; `src/ui/raster.rs` 503; `src/ui/notice.rs` 160; `src/ui/mod.rs` 2289 | layer.rs = the single overlay widget that draws bar, OSD, glyph, shade (draw fns :490-947). layout.rs = pure geometry (bar, audio bar, tooltip, hit). model.rs = `Bar/Widget/Slider/BarView`. paint.rs = Snapshot painter helpers; raster.rs = Cairo icons/glass. notice.rs = OSD severity. mod.rs: coordinator (`Controls`, `Inner`: connect :410, osd :1220, visibility/idle :1289, pointer :1430). |
| scrub/seek+thumbnails | `src/ui/thumb.rs` 627; `src/ui/scrub.rs` 64; `src/ui/mod.rs` (scrub_seek :1741, seek tooltip :1773-1980) | thumb.rs = worker thread owning the core ThumbnailGenerator + cache + latest-request slot. mod.rs holds the tooltip/thumb request glue. |
| settings-panel | `src/ui/settings.rs` 2014; `src/ui/panel.rs` 496 (draw_settings :133, draw_row :180); `src/ui/panel_ui.rs` 724; `src/ui/video_ui.rs` 191; `src/ui/options.rs` 118 | settings.rs: row model :23-213, value tables/labels :214-524, `rows_with` :530-876 (also builds the speech/translation model rows), `apply_change` :877, `SettingsPanel` :932-1250, tests :1251-2014. panel_ui.rs: open/close, pointer, keyboard, outcomes for settings+about panels. video_ui.rs: fill/rotation/A-B/shuffle prefs. options.rs: delay/repeat/subtitle-style notices. |
| about-panel | `src/ui/about.rs` 455; `src/ui/panel.rs` (draw_about :376); `src/ui/panel_ui.rs` (Licences :41-90) | Reads `../share/lanterna/licenses/README.txt` + `THIRD-PARTY-NOTICES.txt` (runtime paths, see section 5). |
| empty-state | `src/ui/empty.rs` 949; `src/recent.rs` 461 | empty.rs: pure layout :38-142, widget imp :143-676, tests :755. Recent list rules + disk worker are in recent.rs. |
| menus | `src/menu.rs` 1917; `src/ui/menus.rs` 834 | menu.rs = plain-data model (Action, Entry, MenuState, `build` :655-920) + 996 lines of tests. ui/menus.rs = GTK popover/GMenu binding + `impl Inner` action handlers. |
| input/shortcuts | `src/input.rs` 1173; `src/ui/commands.rs` 529; `src/ui/shortcuts.rs` 1007 | input.rs: Key/Command/Binding types :11-187, BINDINGS table :188-619, mapping fns :620-775, tests :776-1173. commands.rs: command dispatch (`impl Inner`). shortcuts.rs: F1 panel (data :22-100, layout :101-257, panel :258-649, tests :650-1007). |
| tracks (audio/subtitles) | `src/controller.rs` (delays/output device :1108-1236); `src/ui/options.rs`; `src/ui/speech_ui.rs`, `translate_ui.rs`, `auto_translate_ui.rs` (subtitle tracks); `src/strings.rs` (`track_label` :515) | No dedicated module for track selection; it is in `ui/mod.rs` (`toggle_subtitles` :2063, `track_osd` :2183), `menu.rs` (TrackItem :197) and `ui/menus.rs`. |
| speech (generated + translated subtitles) | `src/speech/` 11 files (mod 542, logic 958, auto 901, models 1302, translate 1786, worker 817, download 581, gpu 591, install 248, engine 316, procs 321, coord 213, keyring 127, e2e 293, translate_e2e 410); UI side `src/ui/speech_ui.rs` 1089, `translate_ui.rs` 956, `auto_translate_ui.rs` 1204 | Extra feature, not in canonical list. `speech/` already a feature directory (no GTK). UI side lives in ui/ as `impl Inner` modules. |
| playlist | `src/ui/playlist.rs` 445 (panel model + draw); `src/ui/playlist_ui.rs` 147 (`impl Inner`) | |
| resume | `src/recent.rs` 461 (Tracker :102, Worker :230); `src/controller.rs` (recent files :1237-1436); `src/session_end.rs` | Position tracking + recent.json worker; MRU list shown by empty-state and menu. |
| view-360/look/compass | `src/look360.rs` 310; `src/ui/look.rs` 454; `src/ui/orient_sphere.rs` 336 (compass widget); `src/video/sphere.rs` 1143 | look360.rs = pure maths (used by ui/look, ui/mod, ui/a11y). sphere.rs: GL second pass (`gl_functions!` :41, `SpherePass` :113-732 incl. dual fisheye :581). |
| pip | `src/window.rs` :141-303; `src/ui/pip.rs` 96 | |
| cast | `src/cast.rs` 1911; `src/ui/cast_ui.rs` 898 | cast.rs sections: interfaces :29-141, ffmpeg lookup :142-173, discovery :174-394, events/start/stop :395-922, SleepGuard :923-958, state `Machine` :959-1211, `Active/CastState` :1212-1311, media-key routing :1312-1350, tests :1351-1911. cast_ui.rs: `impl Inner` search/status/start/stop/events/commands (:128-891) + `CastBar` :892. |
| media-session (MPRIS) | `src/mpris.rs` 1120 | pure helpers/types :85-335, `Mpris` D-Bus object :336-908 (state :491, signals :617, properties :685, methods :739, artwork :823), tests :909-1120. |
| taskbar/dock | none | No Linux taskbar progress/badge code found. Desktop entry only (`data/*.desktop`). |
| accessibility (AT-SPI) | `src/ui/a11y.rs` 1554 | specs (pure, no GTK) :38-516; GTK accessible node objects :517-682; Tree :683-978; tests :979-1554. Calls into `Inner` via closures (`ValueFn`), not `impl Inner`. |
| strings/i18n | `src/strings.rs` 820; `i18n/*.toml` 10 files x 12 lines; `build.rs` 232 | strings.rs: language choice :21-151, key->text API + `text_functions!` macro :152-315, formatted messages :316-531, tests :532-820. `include!(OUT_DIR/i18n.rs)` at strings.rs:8. build.rs reads `../windows-kit/i18n` (shared) + `i18n` (Linux-only). |
| theme/design-tokens | `src/theme.rs` 265 | |
| animation | `src/ui/anim.rs` 151; `ui/mod.rs` animate/tick :825-912 | |
| dialogs/portals | `src/portal.rs` 212; `src/ui/open.rs` 154; `src/ui/confirm.rs` 198; `ui/menus.rs` (subtitles_dialog :191) | portal.rs: document-portal path resolution (used by controller). |
| updates | none | Not present on Linux. |
| packaging (Flatpak) | `flatpak/io.github.franz_89.Lanterna.yml` 342; `flatpak/cargo-sources.json` 1697; `flatpak/licenses-README.txt` 34; `flatpak/THIRD-PARTY-NOTICES.txt` 35; `tools/*` | `tools/install-local.sh` 89, `tools/build-speech-runtime.sh` 142, `tools/vm/*` (VM dev env). |
| logging | `src/logging.rs` 83 | |
| power/inhibit | `src/inhibit.rs` 160; `src/cast.rs` SleepGuard :923-958 | |
| file-associations/mime | `data/io.github.franz_89.Lanterna.desktop` 39; `data/*.metainfo.xml` 235; `data/icons/hicolor/*`; `src/mime.rs` 206 (`#[cfg(test)]` only, main.rs:11-12); `src/mpris.rs` (`mime_types()` :234) | mime.rs is compiled only in tests: it keeps desktop/metainfo/core extensions in step. |
| timing | `src/timing.rs` 101 | `--measure` instrumentation; used by controller and logging. |
| util | `src/util.rs` 78 | Used by strings, ui/pip, a11y, model, video_ui. |

## 2. Current layout

```
linux/
  Cargo.toml (33)  Cargo.lock  build.rs (232)
  data/  io.github.franz_89.Lanterna.{desktop,metainfo.xml}  icons/hicolor/{16..512}x{..}/apps/*.png
  flatpak/  io.github.franz_89.Lanterna.yml  cargo-sources.json  licenses-README.txt  THIRD-PARTY-NOTICES.txt
  i18n/  {de,en,es,fr,it,ja,ko,pt-BR,ru,zh-Hans}.toml   (Linux-only strings; shared ones in ../windows-kit/i18n)
  tools/  install-local.sh  build-speech-runtime.sh  vm/{create-vm.sh,vm.sh,provision.sh,meta-data,user-data.in}
  src/
    main.rs cast.rs controller.rs gl.rs inhibit.rs input.rs logging.rs look360.rs menu.rs mime.rs
    mpris.rs portal.rs recent.rs session_end.rs startup.rs strings.rs theme.rs timing.rs util.rs window.rs
    video.rs  video/{dmabuf,glarea,offload,sphere}.rs
    speech/{auto,coord,download,e2e,engine,gpu,install,keyring,logic,mod,models,procs,translate,translate_e2e,worker}.rs
    ui/{a11y,about,anim,audio,auto_translate_ui,cast_ui,commands,confirm,empty,layer,layout,look,menus,mod,model,
        notice,open,options,orient_sphere,paint,panel,panel_ui,pip,playlist,playlist_ui,raster,scrub,settings,
        shortcuts,speech_ui,thumb,translate_ui,video_ui}.rs
```
(Also `linux/data/screenshots/` is referenced by metainfo but does not exist in the snapshot.)

## 3. Files over ~600 lines: responsibilities and proposed pure-move splits

Notation: "T" = inline tests. A test-module-to-file move (`#[cfg(test)] mod tests;` in the parent, body in `<name>/tests.rs`, keeping `use super::*;`) needs NO visibility change (child sees parent's private items) and is the cheapest large cut. Where a split moves non-test code, visibility notes are given.

### src/ui/mod.rs (2289)
- 1-272 module decls, `Parts`, `Drag`, `State`, `Inner`, `Controls` structs, `first_frame_shown/stop_*` free fns (:74, :249-272).
- 273-408 `Controls::attach`; 395-408 `wheel_notches`, `alive`.
- 409-650 `Inner::connect` (event controller wiring).
- 651-731 opening + empty state. 732-824 model->layer sync. 825-912 animation. 913-1219 controller updates (`on_update`, `on_loaded`, preview). 1220-1288 OSD/glyph. 1289-1429 visibility/idle/cursor. 1430-1772 pointer + scrub (`on_press/on_drag/on_release/scrub_seek`). 1773-1980 seek tooltip + thumbs. 1981-2090 activate/a11y_value/toggle_subtitles. 2091-2182 video-area clicks/header drag. 2183-2206 `track_osd`, `insta360_notice`. 2207-2289 T (insta360 tests, render_png tests).
- Proposed (all stay descendants of `ui`): `ui/controls/mod.rs` (structs + attach + connect), `ui/controls/{animation,updates,osd,visibility,pointer,tooltip,video_area}.rs` each an `impl Inner`, `ui/controls/tests.rs`.
- Visibility changes REQUIRED: every private `fn` in `impl Inner` that is called across the new files (e.g. `osd*`, `show_controls`, `redraw`, `sync_bar`, `animate`, `activity`, `hit`, `on_*`) becomes `pub(super)` (or `pub(in crate::ui)`); `State`/`Inner`/`Drag` fields are private to `ui` today, so if the structs move to `ui/controls/mod.rs` the sibling-module children still see them (children of controls), but the existing 13 other `impl Inner` files (menus, cast_ui, ...) are then NOT descendants of `controls` and need the struct/field visibility raised to `pub(in crate::ui)`, and `use super::Inner` rewritten. Lowest-risk alternative: keep `Inner`/`State` in `ui/mod.rs` and only extract `impl Inner` sections into child modules of `ui` (sections above), plus tests file.

### src/menu.rs (1917)
- 1-135 `Aspect`, repeat/subtitle-size key helpers. 137-332 `Action` enum, menu item structs (AudioDevice, TrackItem, Cast/SubStyle/Speech/Translate menus, `MenuState`). 333-469 projection choices, speech/translate items, `Entry`. 470-654 entry helpers, delay, output devices, recent, build_cast. 655-920 `build`. 921-1917 T (996 lines).
- Proposed: `menus/model.rs` (types :1-332), `menus/build.rs` (:333-920), `menus/tests.rs` (:921-1917). Visibility: private helpers (`radio`, `toggle`, `plain`, `speech_items`, ...) used by `build` and tests in the same file would need `pub(super)` if types/builders go to different files; keep helpers with `build`. Tests use `super::*`: put `tests.rs` as child of the module that has both (or re-export with `pub use`).

### src/cast.rs (1911)
- Sections listed in section 1 (cast row). Proposed `cast/{interfaces,ffmpeg,discovery,events,start_stop,sleep_guard,machine,state,media_keys}.rs` + `cast/tests.rs` (T = 560 lines, :1351-1911; a nested `// ---- the cast mode` block at :1663).
- Visibility: `lock()` (:454) and `Sink`/`Remote` types are file-private and shared by several sections: make `pub(super)`. Statics/thread_locals (`set_sink`, `set_remote`) fine. `SleepGuard` could go to `power/` (cast-only user; see target tree).

### src/controller.rs (1498)
- 44-287 `Raw` events, `Bridge`, `BridgeListener`, job `Worker`/`JobQueue`. 288-491 `Update`, `Controller` struct, `RecentState`, `load_settings`. 492-540 reading. 541-731 life cycle. 732-1065 commands. 1066-1236 settings, delays, repeat, output device. 1237-1436 recent files. 1437-1456 helpers. 1457-1498 T (small).
- Proposed `controller/{mod,bridge,worker,commands,settings,recent}.rs`. Visibility: `Controller` fields are private and used by all `impl Controller` blocks: they stay in `controller/` descendants, so ok if struct lives in `controller/mod.rs`; helpers `lock()`, `switched`, `is_preview_switch` -> `pub(super)`.

### src/input.rs (1173)
- 11-187 `Key`, `Command`, `Mods`, `Topic`, `Modifier`, `When`, `Binding` types. 188-619 `BINDINGS` table (430 lines). 620-775 `map_key`, `caps`, `repeats`, `stepped_*`, `WheelSteps`. 776-1173 T.
- Proposed `input/{mod(types+fns),bindings,wheel,tests}.rs`. `BINDINGS` is `pub` already. No visibility change expected.

### src/mpris.rs (1120)
- Pure helpers/types 85-233; artwork file helpers 234-335; `Mpris`/`Inner` D-Bus object 336-908; T 909-1120.
- Proposed `media_session/{mod,model,artwork,dbus}.rs` + tests. Note `include_str!("../data/...desktop")` at :235 (path changes if moved: section 5). Visibility: `Inner` private to file; fine inside `dbus.rs`; artwork fns -> `pub(super)`.

### src/strings.rs (820)
- 21-151 language choice (cfg(test) duplicates at :15/25/35 = test-only `set_language/language` stubs), 152-315 text API + macro, 316-531 formatted messages and track labels, 532-820 T.
- Proposed `i18n/{mod,language,format,tests}.rs`. The `include!(OUT_DIR/i18n.rs)` at :8 must stay in the module that uses its `Key`/`Lang`/tables; `text_functions!` macro (:185) expands `Key::*` names, so keep with the include or `pub(super)` the generated items.

### src/window.rs (1358)
- 17-48 style/titles; 50-140 initial size + geometry; 141-303 PiP state; 304-557 audio-window state; 558-875 scale/sizing (`Sizing`); 876-892 monitor/log helpers; 893-1031 `build`; 1032-1070 fullscreen; 1071-1358 T.
- Proposed `window/{mod(build,fullscreen,style),geometry,pip,audio,sizing,tests}.rs`. Visibility: PiP/Audio use `thread_local!` state (`PipState`, `AudioState`) private to window.rs and read by `Sizing`/`build`: expose with `pub(super)`; `Size` type alias :640 and `log_size` :876 shared -> `pub(super)`.

### src/ui/settings.rs (2014)
- 23-213 row/control types; 214-524 labels, language options, `ModelsView`, model-detail text; 525-876 `rows_with` (352 lines: general, speech, translation, hardware rows); 877-931 `apply_change`; 932-1250 `SettingsPanel`; 1251-2014 T (763 lines).
- Proposed `ui/settings_panel/{mod(types),rows,labels,models_view,panel,tests}.rs`. Visibility: `SettingsPanel` fields are read by `ui/panel.rs` (draw), `ui/a11y.rs` and `ui/panel_ui.rs` already as pub? (they are `pub` in practice: used from siblings) so unchanged; private helper fns (`format_gib_localized`, `why_reason_text`, ...) -> `pub(super)` when `rows.rs` and `models_view.rs` split.

### src/ui/a11y.rs (1554)
- 38-516 pure specs (bar/settings/about/shortcuts/playlist); 517-682 GTK accessible node types (`node_type!` macro :590); 683-978 `Tree` sync; 979-1554 T.
- Proposed `a11y/{spec,nodes,tree,tests}.rs`. The `Core`/macro nodes are private, used by Tree: `pub(super)`.

### src/ui/layer.rs (1170)
- 34-316 data model (`Tooltip`, `AudioView`, `Model`, `Working`); 317-489 widget imp + `Layer`; 490-946 draw fns; 947-1170 T.
- Proposed `ui/layer/{mod(widget),model,draw,tests}.rs`. `draw*` fns are private and called by imp: `pub(super)`.

### src/ui/speech_ui.rs (1089), auto_translate_ui.rs (1204), translate_ui.rs (956), cast_ui.rs (898)
- Each = a small state struct (`SpeechUi`, `AutoUi`, `TranslateUi`, `CastBar`) + one huge `impl Inner` (speech_ui :262-1004, auto :183-1049, translate :224-897, cast :58-891) + T. Pieces are `pub(super)` already (37, 35, 26 uses), so they are already consumable from `ui`.
- Proposed: group the three subtitle-tools UIs under `ui/subtitles/{generate,translate,auto_translate}.rs` and `ui/cast/mod.rs`. Moving to a deeper child of `ui` keeps access to `Inner` privates; but every `pub(super)` becomes `pub(in crate::ui)` (or `pub(crate)`) to stay reachable from `ui/mod.rs` and other siblings (visibility change, mechanical). `translate_ui.rs:16` and `auto_translate_ui.rs:23-24` use `super::speech_ui` / `super::translate_ui` paths; they must be rewritten.

### src/ui/empty.rs (949), shortcuts.rs (1007)
- empty: pure layout :38-142, widget `imp` :143-676, helpers :677-754, T :755-949 (uses `crate::ui::paint/settings/panel/layout` for PNG rendering).
- shortcuts: data :22-100, layout :101-257, panel+draw :258-649, T :650-1007.
- Split each into `{layout,widget/panel,tests}.rs`; private structs (`EntryLayout`, `Placed`, `Layout`) -> `pub(super)`.

### src/video/dmabuf.rs (955), src/video/sphere.rs (1143)
- dmabuf: pure helpers 73-148, GBM 149-310, EGL/GL 311-546, `Targets` 547-909 (362-line impl :605), T 910-955. Proposed `video/dmabuf/{mod,gbm,egl,targets}.rs`; private `Gbm/Device/Egl/Gl` structs -> `pub(super)`, `unsafe` fn type aliases :313-324 shared -> `pub(super)`.
- sphere: GL fn table macro :41-104, `active` :105, `SpherePass` :113-580, dual fisheye :581-732, T 733-1143 (410). Proposed `video/sphere/{mod,gl_table,pass,fisheye,tests}.rs`; `tests` is `pub(crate)` (:733, used by ui render_png tests) - keep `pub(crate)` on the moved tests module.

### Smaller-than-600 but note: `ui/panel_ui.rs` 724, `ui/layout.rs` 792, `ui/menus.rs` 834, `ui/model.rs` 640, `ui/thumb.rs` 627
- layout.rs: types/ids :8-67; compute :68-228; audio layout :229-353; tooltip/hit :354-485; T :486-792 (306). Split into `layout/{mod,bar,audio,tooltip}.rs` + tests (pure, only pub fns, no visibility change).
- thumb.rs: types/latest/cache :28-205 (note `cfg(test)` at :149); worker :206-540; decode :474-540; T :543-627. Optional split.
- model.rs: T is 399-640 (241 lines).

### speech/ (already a directory, optional)
- translate.rs 1786 (T 1040-1786 = 746; `run` :399-543 and `translate` :721-1039); models.rs 1302 (T 519-1302 = 783; plan/capacity :64-380, debug overrides :382-512); logic.rs 958 (T 448-958); auto.rs 901 (T 404-901); worker.rs 817 (T 565-817, `generate` :290-523); plus gpu.rs 591, download.rs 581, mod.rs 542. Tests to `tests.rs` files; `translate.rs` split into `translate/{config,run,calibrate,cache}.rs`; `models.rs` into `models/{plan,cpu,debug}.rs`. Several `confirm_text` fns duplicate in worker.rs:104 and translate.rs:228 (do not merge in a pure move).

## 4. Misplaced / blurry-boundary code

- Panel split: `ui/settings.rs` = model + keyboard (no drawing); `ui/panel.rs` = drawing of settings AND about (`draw_settings` :133, `draw_about` :376) plus the generic panel frame (`frame` :86) and `enum Panel` :18, which also serves shortcuts and playlist panels; `ui/panel_ui.rs` = `impl Inner` for opening/closing/pointer/keyboard of settings+about only (playlist has its own `playlist_ui.rs`, shortcuts has no `*_ui` file; its handling is in panel_ui `PanelPart`/commands). `ui/about.rs` has both model and (in a11y) specs. Drawing of shortcuts and playlist panels is inside `shortcuts.rs`/`playlist.rs`, not `panel.rs`. So "panel" code is spread over panel.rs, panel_ui.rs, settings.rs, about.rs, shortcuts.rs, playlist.rs, playlist_ui.rs, video_ui.rs, options.rs.
- `ui/panel_ui.rs:41-90` `Licences`/`discover_licences`/`licence_bases` belong to about-panel; `:650` "subtitles above the bar" section is a layout concern unrelated to panels.
- `ui/settings.rs:445-524,530-876` builds speech/translation/hardware rows and contains `ModelsView`, i.e. speech-feature logic inside the settings model.
- `ui/video_ui.rs` and `ui/options.rs` are settings-style `impl Inner` handlers (fill, rotation, A-B, repeat, delay, subtitle style) and `ui/options.rs:115 clear_recent` is resume/recent. Neither is a panel.
- `ui/mod.rs` also holds: scrub/seek tooltip + thumbnail glue (:1741-1980), a11y value callback (`a11y_value` :2028), `toggle_subtitles` :2063 (tracks), `track_osd` :2183, `insta360_notice` :2193 (360), video-area click handling :2091-2182, animation driver :825-912, `first_frame_shown/stop_previews/stop_cast/stop_speech` :74, :249-272 (lifecycle API used by main.rs:161-168, 259).
- `window.rs` mixes four concerns (window geometry memory, PiP state, audio-window state, sizing/scale) and `build()`. Controls-side halves of PiP and audio are in `ui/pip.rs` and `ui/audio.rs`; window-side halves in window.rs:141-557.
- `video.rs` (322) vs `video/`: `video.rs` is the module root (`mod dmabuf; glarea; offload; sphere;` :12-15) and also defines the widget `VideoFrame` (imp :230) and `VideoView`. Clean convention move: `video.rs` -> `video/mod.rs` (no code change). `video/sphere.rs` is the 360 projection pass (belongs conceptually to view-360 but is a GL render pass; ui/mod and startup refer to it through `video`). `src/gl.rs` is used only by `video/*` and belongs under `video/`.
- `src/mime.rs` is compiled only for tests (`main.rs:11-12`) and is really a packaging check (desktop/metainfo/core consistency), plus `mpris.rs:234 mime_types()` parses the same desktop file.
- `src/startup.rs` is also referenced by `controller.rs` and `video/sphere.rs`.
- `cast.rs` contains `SleepGuard` (:923-958; power/inhibit duty) and media-key routing (`MediaKey`, `route_media_key` :1312-1350; media-session duty used by mpris.rs).
- `menu.rs` (top level, pure model) depends on `crate::ui::AbLoop` and `crate::ui::LANGUAGES` (menu.rs:14, :387) - reverse dependency (pure model -> ui re-exports of `ui::model::AbLoop` and `ui::settings::LANGUAGES`).
- `ui/thumb.rs` is a worker thread, not a widget; `ui/scrub.rs`, `ui/anim.rs`, `ui/notice.rs`, `ui/raster.rs`, `ui/paint.rs` are pure helpers that sit beside widgets.
- `strings.rs:316-531` holds feature-specific message formatters (cast_status, seek_offset, field_of_view, heading, compass_help, audio_* ...), and `language_name`/`track_label` (:487-531), which are tracks/language helpers.
- `recent.rs` (rules + tracker + worker) is used by controller, menu, empty, ui/mod; `controller.rs:1237-1436` duplicates the "recent files" concern.
- `util.rs` (78 lines): small helpers shared by four ui modules and strings.

## 5. Paths that would change if files move (file:line)

Build / cargo
- `linux/Cargo.toml:10-11` `[[bin]] path = "src/main.rs"` - changes only if main.rs moves. `Cargo.toml:15` `lanterna-core = { path = "../core" }` - changes only if `linux/` itself moves.
- `linux/build.rs:41` `root.join("../windows-kit/i18n")` and `:42` `root.join("i18n")`; `:2-3` doc comment; `:22` `rerun-if-changed` per toml file (but no `rerun-if-changed` for the dir itself, so a new language file is not noticed until build.rs changes). Change if `linux/i18n/` moves (e.g. to `src/i18n/` or `assets/i18n/`).
- `linux/src/strings.rs:8` `include!(concat!(env!("OUT_DIR"), "/i18n.rs"))` - OUT_DIR, unaffected by moving strings.rs, but the module that holds the include is the one that gets `Key/Lang/tables`.
- `linux/src/strings.rs:2` doc comment names `linux/i18n`.

include_str! (relative to the FILE that contains them; they break on moving files to a different depth)
- `linux/src/mpris.rs:235` `include_str!("../data/io.github.franz_89.Lanterna.desktop")`.
- `linux/src/mime.rs:112` `include_str!("../data/io.github.franz_89.Lanterna.desktop")`, `:113` `include_str!("../data/io.github.franz_89.Lanterna.metainfo.xml")`.
  -> moving to `src/<dir>/x.rs` needs `../../data/...`; moving `data/` needs all three.

Flatpak manifest `linux/flatpak/io.github.franz_89.Lanterna.yml`
- `:313` `cargo --offline build ... --manifest-path linux/Cargo.toml`; `:314` `linux/target/release/lanterna`.
- `:315` `linux/data/io.github.franz_89.Lanterna.desktop`; `:316` `linux/data/io.github.franz_89.Lanterna.metainfo.xml`; `:318-319` `linux/data/icons/hicolor/*/apps` and the `${d#linux/data/icons/hicolor/}` prefix strip.
- `:322` `linux/flatpak/licenses-README.txt`; `:323` `linux/flatpak/THIRD-PARTY-NOTICES.txt`.
- `:328` `path: ../..` (repo root, relative to manifest dir - changes if the manifest moves); `:329-340` `skip:` list names `linux/target`, `core/target`, `macos`, `windows`, ...; `:341` `- cargo-sources.json` (relative to manifest dir).
- `linux/flatpak/cargo-sources.json`: no source paths (crate list only); must be regenerated after `Cargo.lock` changes (README.md:94).
- `linux/flatpak/licenses-README.txt:2` and `THIRD-PARTY-NOTICES.txt:10` mention `linux/flatpak/io.github.franz_89.Lanterna.yml` in text.
- Runtime (compiled) paths: About panel looks for `../share/lanterna/licenses/README.txt` and `THIRD-PARTY-NOTICES.txt` next to the executable: `src/ui/panel_ui.rs:28` (`NOTICES_FILE`), `:48-90` (`discover_licences`, `licence_bases`), `src/ui/about.rs:11,41,115` (docs). Manifest lines 322-323 install them to `/app/share/lanterna/...`. Unchanged by source moves.

Data files
- `linux/data/io.github.franz_89.Lanterna.metainfo.xml:98` comment, `:111` and `:124` raw GitHub URLs `.../linux-development/linux/data/screenshots/{playing,empty}.png` (folder absent today).
- `linux/data/*.desktop:24` `Exec=lanterna %U`, `:25` `Icon=io.github.franz_89.Lanterna` (name-based, no path).

CI
- `.github/workflows/linux.yml:6` and `:9` `paths: ["linux/**", "core/**", "windows-kit/i18n/**", ".github/workflows/linux.yml"]`; `:44` `linux/target`; `:45,:47` `hashFiles('linux/Cargo.lock', 'core/Cargo.toml')`; `:51,:55,:59,:67` `working-directory: linux` (cargo build / clippy / test / fmt); `:93` and `:96` manifest path + `hashFiles('linux/flatpak/...yml')`.
- `.github/workflows/release.yml:59` `sed ... linux/Cargo.toml` (version), `:61` error message with `file=linux/Cargo.toml,line=3`, `:64` `meta=linux/data/io.github.franz_89.Lanterna.metainfo.xml`, `:258` and `:261` manifest path + hashFiles, `:497`/`:535` `dist-linux/...` (artifact dir, not repo path).
- `.github/workflows/whisper-runtime.yml:6` (comment), `:16` `'linux/tools/build-speech-runtime.sh'` (trigger path), `:140` and `:143` `linux/tools/build-speech-runtime.sh ...`.
- `dco.yml`, `pages.yml`: no linux paths.

Scripts
- `linux/tools/install-local.sh:9-10` `HERE`/`LINUX` computed as parent of `tools/`; `:55` `$LINUX/target/release/lanterna`; `:67` `$LINUX/data/$APP_ID.desktop`; `:73` `$LINUX/data/icons/hicolor/${size}x${size}/apps/$APP_ID.png`.
- `linux/tools/vm/vm.sh:12-13` `REPO="$(cd "$HERE/../../.." && pwd)"` (three levels up from `tools/vm`).
- `linux/tools/build-speech-runtime.sh`: no repo-relative paths (works in `<out-dir>`).

Docs that name paths (outside linux/, will go stale)
- `README.md:73,76,77,82,84,87,94` (`linux/tools/vm/`, `linux/tools/install-local.sh`, `linux/flatpak/`, `flatpak-builder ... linux/flatpak/io.github...yml`, `linux/Cargo.lock`).
- `docs/linux-app-spec.md:88,102,106,107` (data, flatpak, metainfo, licences paths) and `:149-156` "Modules (`linux/src`)" section (lists module files by name).
- `docs/plans/lanterna-plan.md` (many historical `linux/src/...` mentions; plan, do not edit in code).
- Source doc comments citing file paths: `src/cast.rs:6` (`ui/cast_ui.rs`), `src/speech/mod.rs:2,335` (`ui/speech_ui.rs`), `src/video.rs:17` (`ui::render_png_tests`), `src/ui/empty.rs:832,834-835,932,943`, `ui/layer.rs:953-957,980,1050,1119-1120`, `ui/a11y.rs:982-985` (these use `crate::ui::...` paths in test code), `ui/shortcuts.rs:975`. Also 27 doc comments referencing `windows/src/...` or `macos/...` (no change).
- Rust `use` paths that name modules: `src/window.rs:12` `use crate::ui::{Empty, Layer, Parts}`; `src/main.rs:161,166,168,259,332` (`ui::stop_cast`, `ui::stop_speech`, `ui::stop_previews`, `ui::first_frame_shown`, `ui::Controls::attach`); `src/menu.rs:14,387`.
- Heaviest `crate::` fan-in (every use site changes if the top-level module moves): `strings` (~25 files), `theme` (~20), `menu` (8), `input` (7), `speech` (8), `cast` (6), `controller` (5), `window` (9 ui files), `util` (5), `recent` (4), `startup` (3: controller, main, video/sphere), `look360` (3), `video` (2), `gl` (4 files in video/), `timing` (2).

## 6. Proposed target tree for linux/ (pure moves; `mod` lines and `use` paths change, logic does not)

Rule of thumb: anything that contains `impl Inner` (private struct of `ui`) must remain a descendant of `ui`, otherwise `Inner` and `State` fields need `pub(crate)`. Everything else (pure models, widgets, workers, platform glue) can move freely; only `mod` declarations (and re-exports such as `ui::AbLoop`, `ui::LANGUAGES` used by menu.rs) change visibility to `pub(crate)`.

```
linux/
  Cargo.toml  Cargo.lock  build.rs
  assets/ (or keep data/)       desktop, metainfo, icons          (paths in flatpak yml, release.yml:64, install-local.sh, mpris.rs:235, mime.rs:112-113)
  i18n/                          10 toml (keep; build.rs:42)
  flatpak/  tools/               (keep)
  src/
    main.rs                      (entry only: modules, main(), start_desktop; show() split into app/ below)
    app/            startup.rs (225) · session_end.rs (204) · single-instance/show/open_forwarded/displayed-size from main.rs · timing.rs (101)
    window/         mod.rs(build,fullscreen,style,titles) · geometry.rs(:50-140) · pip.rs(:141-303) · audio.rs(:304-557) · sizing.rs(:558-875) · tests.rs
    video/          mod.rs (video.rs) · glarea.rs · offload.rs · dmabuf/{...} · gl.rs · sphere/ (360 pass) 
    controller/     mod.rs · bridge.rs · worker.rs · commands.rs · settings.rs · recent.rs(:1237-1436)
    ui/
      mod.rs (module decls + re-exports)
      controls/     Inner, State, Controls + connect + pointer/visibility/osd/animation/tooltip/video_area (all impl Inner)
      bottom_bar/   layer.rs · layout.rs · model.rs · scrub.rs · thumb.rs · notice.rs
      paint/        paint.rs · raster.rs · anim.rs
      settings_panel/  settings.rs split · panel.rs(draw_settings) · panel_ui.rs(settings half) · video_ui.rs · options.rs
      about_panel/  about.rs · panel.rs(draw_about) · Licences from panel_ui.rs
      shortcuts_panel/ shortcuts.rs · playlist/ playlist.rs, playlist_ui.rs
      empty_state/  empty.rs · recent.rs rules
      subtitles/    speech_ui.rs · translate_ui.rs · auto_translate_ui.rs
      cast/         cast_ui.rs (+ cast_bar)
      dialogs/      open.rs · confirm.rs
      view360/      look.rs · orient_sphere.rs (compass)
      a11y/         spec.rs · nodes.rs · tree.rs        (needs `pub(crate)` on ui mods it imports, or stays under ui/)
      menus/        ui/menus.rs (GTK side)
      commands.rs · pip.rs · audio.rs   (impl Inner; stay under ui)
    input/          mod.rs · bindings.rs · wheel.rs        (from input.rs)
    menus/          model.rs · build.rs (from menu.rs)     (pure)
    view360/        look360.rs (pure maths)
    cast/           interfaces · ffmpeg · discovery · events · start_stop · machine · state · media_keys      (cast.rs)
    media_session/  mpris.rs split (D-Bus, artwork, model)
    speech/         unchanged directory (optional internal splits + tests.rs files)
    i18n/           strings.rs split (language, format, generated include)
    theme/          theme.rs
    platform/       portal.rs · inhibit.rs (+ cast SleepGuard) · logging.rs · mime.rs (test-only) · util.rs
```

Notes on risk, in order of safety:
1. Safest, large win: move every inline `mod tests` to a `tests.rs` child file (about 10,000 lines out of the 53,600). No visibility change.
2. Safe: top-level pure modules (`input`, `menu`, `look360`, `theme`, `strings`, `portal`, `inhibit`, `logging`, `timing`, `util`, `recent`, `mime`, `gl`) into directories; only `mod`/`use crate::...` lines and the three `include_str!` relative paths change.
3. Needs `pub(super)`/`pub(in crate::ui)` on methods or fields: splitting `ui/mod.rs`, and all `impl Inner` modules renamed/nested (existing `pub(super)` items would then point at the wrong parent; 37+35+26+25+23+21+... occurrences).
4. Needs `pub(crate)` on `mod` declarations: moving `a11y`, `layout`, `model`, `settings`, `panel`, etc. out of `ui` (a11y.rs uses `super::` 14 times, paint/theme used everywhere). Keep them under `ui/` to avoid it.
5. External-reference updates (section 5) only matter if `data/`, `flatpak/`, `tools/`, `i18n/`, `Cargo.toml` or `build.rs` move. Keeping those and only reorganising `src/` leaves CI, the Flatpak manifest, install-local.sh, README.md and release.yml untouched, except `mpris.rs:235` and `mime.rs:112-113` (depth of `../data/`), and `docs/linux-app-spec.md:149-156` (module list).
