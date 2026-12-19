# macOS app inventory (snapshot: /private/tmp/claude-501/s/453998342241/scratchpad/snap/macos)

Paths are relative to `macos/Sources/Lanterna/` (abbrev. `S/`) unless stated. `C/` = `S/Controls/`. `T/` = `macos/Tests/LanternaTests/`. Line counts from `wc -l`. Code logic is not analysed beyond what the layout needs.

## 1. Feature map

| Feature | Files (lines) | Notes |
|---|---|---|
| app-lifecycle/startup | `S/main.swift` (30), `S/AppDelegate.swift` (503), `S/Startup.swift` (51), `S/Prewarm.swift` (87), `S/Geometry.swift` (25, only `parseArguments`), `S/AppLanguagePreference.swift` (27) | `main.swift:3-9` marks timing, prewarms, starts `Startup` before AppKit. Single instance and file open: `AppDelegate.application(_:open:)` at 117, `pendingFile`, `openDropped` 342. `Geometry.swift` is CLI argument parsing despite its name. No explicit single-instance code (AppKit/LaunchServices does it). |
| window (frame, fullscreen, size memory) | `S/PlayerWindow.swift` (427), `S/WindowMemory.swift` (47), `S/WindowSizing.swift` (37), `S/AudioGeometry.swift` (128), NSWindowDelegate part of `AppDelegate.swift:373-398` | `PlayerWindow` also holds audio-window mode (171-271) and PiP (272-356). `WindowSizing` = size for "Dimensione finestra" setting. |
| video-render (incl. HDR) | `S/VideoView.swift` (526), `S/HDR.swift` (45), `C/VideoAreaView.swift` (22, is an a11y element), `S/LibMpv.swift` (19) | `VideoView.swift`: `VideoRenderer` protocol 9-29, `GLRenderer` 30-282, `GLVideoLayer` 283-409, `VideoLayer`/`makeVideoRenderer` 410-426, `VideoView` 427-526. |
| bottom-bar/controls | `C/BottomBarView.swift` (228), `C/BarLayout.swift` (204), `C/BarModel.swift` (26), `C/ControlsView.swift` (249), `C/ControlsController.swift` (887), `C/IconButton.swift` (93), `C/HoverControl.swift` (145), `C/TimeLabel.swift` (41), `C/GlyphView.swift` (76), `C/TopBarView.swift` (72), `C/AutoHide.swift` (42), `C/SliderView.swift` (283), `C/GlassLayer.swift` (103), `C/OSDView.swift` (134), `C/NoticeSeverity.swift` (28), `C/Insta360Notice.swift` (16), `S/TimeFormat.swift` (18) | `ControlsController` is the glue for almost everything (see section 3). OSD = the on-screen message capsule. `TimeFormat` is used by bar and seek tooltip. |
| scrub/seek + thumbnails | `C/SeekPreview.swift` (122), `C/SeekTooltip.swift` (158), `C/ThumbnailLoader.swift` (85), `C/SliderView.swift` (283, seek and volume slider, shared) | Tests: `SeekPreviewTests`, `SliderViewTests`. |
| settings-panel | `C/SettingsModel.swift` (590), `C/SettingsController.swift` (490), `C/SettingsPanelView.swift` (463), `C/PanelPaint.swift` (59, shared with About/Shortcuts/Playlist), `S/PlaybackPrefs.swift` (122), `C/SpeechUI.swift` (299) | `SettingsController` is also the host of the About, Shortcuts and Playlist panels (`enum Content` at `C/SettingsController.swift:23`). `SpeechUI` = subtitle generation/translation UI (the speech runtime). |
| about-panel | `C/AboutModel.swift` (268), `C/AboutPanelView.swift` (293) | Opened from `SettingsController.openAbout` (113) and `ControlsController.showAbout` (688). |
| shortcuts panel (extra) | `C/ShortcutsModel.swift` (281), `C/ShortcutsPanelView.swift` (294), `S/KeyBindings.swift` (241) | `KeyBindings.swift` also feeds the menus (AppKit key equivalents). |
| empty-state | `C/EmptyStateView.swift` (330), `C/RecentRowsView.swift` (181), `C/RecentThumbnails.swift` (61), `S/RecentTracker.swift` (187) | "Continue watching" rows; `RecentFiles`/`RecentStore` for File > Open Recent are in `S/MenuModel.swift:385-431`. |
| menus | `S/MainMenu.swift` (534), `S/MenuModel.swift` (431), `S/MenuRules.swift` (88) | Tests: `MenuModelTests`, `EmptyOpenMenuTests`. `MainMenu.install` 61, `validateMenuItem` 208, `makeContextMenu` 322. |
| input/shortcuts | `S/InputController.swift` (292), `S/InputMapping.swift` (232), `S/KeyBindings.swift` (241) | Tests: `InputTests`. |
| tracks (audio/subtitles) | `S/InputMapping.swift:130` (`TrackCycle`), `C/ControlsController.swift:626-666` (subtitles menu), `S/MenuModel.swift:81` (`TrackItem`), `C/ControlsController.swift:204` (`tracksChanged`), `S/MainMenu.swift:532` (`SubtitleFiles`), `S/PlaybackPrefs.swift:36` (`SubtitleSizes`), `C/SubtitleLift.swift` (121) | Spread across files, no dedicated file. |
| playlist | `C/PlaylistModel.swift` (153), `C/PlaylistPanelView.swift` (275), `S/AbLoop.swift` (65, A-B repeat), `ControlsController.swift:457-545` | `SettingsController.openPlaylist` 187. Folder playlist logic lives in the Rust core. |
| resume | `S/PlayerController.swift` (215), `S/SessionEnd.swift` (42), `S/WindowMemory.swift` (47), `ControlsController.fileLoaded` (145) | No dedicated resume file; resume position is in the core. `SessionEnd` saves state at logout/shutdown. |
| view-360/look/compass | `S/View360.swift` (178), `S/LookController.swift` (260), `S/SpherePass.swift` (428), `S/PlayerController+View360.swift` (35), `C/OrientSphereView.swift` (280) | Tests: `View360Tests`. `Look360Defaults` is at `LookController.swift:257`. Insta360 notice: `C/Insta360Notice.swift`. |
| pip | `S/PipGeometry.swift` (50), `PlayerWindow.swift:272-356`, `ControlsController.swift:804-843` | Tests: `PipGeometryTests`. |
| cast | `C/CastController.swift` (296), `C/CastModel.swift` (121), `C/CastStatusView.swift` (72), `ControlsController.swift:588-625` | Tests: `CastTests`. Rust side `ffi/src/cast.rs` (1927). |
| media-session (Now Playing) | `S/NowPlaying.swift` (241), `S/NowPlayingModel.swift` (111), `S/CoverArt.swift` (59) | Also serves the Dock menu (`AppDelegate.swift:113`). Tests: `NowPlayingTests`. |
| taskbar/dock | `S/NowPlaying.swift` (`dockMenu`), `AppDelegate.swift:113` | No separate files. |
| accessibility | `C/Announcer.swift` (20), `C/VideoAreaView.swift` (22), a11y code embedded in `C/SettingsPanelView.swift:175-262`, `C/AboutPanelView.swift` (stand-in element at line 1), `C/PlaylistPanelView.swift`, `C/ShortcutsPanelView.swift`, `C/BottomBarView.swift`, `C/SliderView.swift` | Panel a11y stand-in elements are duplicated per panel. Tests: `AccessibilityTests`. |
| strings/i18n | `S/Strings.swift` (261), `S/InterfaceLanguage.swift` (65), `S/SystemLanguage.swift` (29), `S/AppLanguagePreference.swift` (27), generated `S/Generated/StringTables.swift` (git-ignored), `macos/i18n/*.toml` (10 x ~67), `macos/tools/gen-strings.py` (211), `tools/test_gen_strings.py` (73), `ffi/src/strings.rs` (117) | Tests: `StringsTests`, `InterfaceLanguageTests`, `SystemLanguageTests`, `AppLanguagePreferenceTests`. |
| theme/design-tokens | `S/Theme.swift` (303) | One file. |
| animation | `C/Motion.swift` (30), `C/GlassLayer.swift` (103, painting), `C/PanelPaint.swift` (59) | `Motion` = easing curves. |
| dialogs | `S/ConfirmDialog.swift` (90, incl. `DebugAsk` at 74), `S/AppDelegate.swift:421` (`FilterPopUp`, open-panel accessory) and `:449` (`DropView`) | Open panel: `AppDelegate.chooseFile` 402. |
| updates | none | No updater code on macOS. |
| packaging (DMG) | `macos/build.sh` (94), `macos/Info.plist` (986), `macos/Assets/Lanterna.icns`, `tools/build-deps.sh` (441), `tools/bundle-libmpv.py` (221), `tools/make-icon.swift` (158), `tools/patches/mpv-0.42.0-view-without-vulkan.patch`, `.github/workflows/release.yml` job `build-macos` (290-430) | DMG itself is built only in `release.yml:403-429` (`hdiutil create`), not in `build.sh`. |
| logging | `S/Log.swift` (9), `S/Timing.swift` (90) | `Timing` is startup `--measure` instrumentation. |
| power/inhibit | none in Swift | Inhibit is done in the core. |
| file-associations | `macos/Info.plist` (`CFBundleDocumentTypes` 36, `UTImportedTypeDeclarations` 152), `S/MediaFiles.swift` (96), `T/EmptyOpenMenuTests.swift` (162) | `MediaFiles.swift` also holds `WindowTitle` (73) and `ScreenshotName` (85). |
| timing | `S/Timing.swift` (90), `S/Prewarm.swift` (87) | `Timing` = measurement; `Prewarm` = background warm-up of decoding services. |
| ffi-bridge | `macos/ffi/` (Rust crate `lanterna-ffi`: `src/lib.rs` 1516, `src/cast.rs` 1927, `src/speech_ctl.rs` 1545 + `speech_ctl/`, `src/speech/*` 13 files, `src/strings.rs` 117; `tests/ffi.rs` 415, `tests/cast.rs` 220; `bindgen/main.rs`; `generate-swift.sh` 54; `tools/swift-smoke.sh` + `swift-smoke/main.swift`), generated `Sources/LanternaFFI/` and `Sources/LanternaCore/` (git-ignored), `S/PlayerController.swift` (215), `S/PlayerController+Commands.swift` (154) | Swift side imports `LanternaCore` (e.g. `AppDelegate.swift:2`). `PlayerController` is the main Swift-side bridge object. |
| tests | `Tests/LanternaTests/` 26 files, flat (see below) | Test files by feature: About=AboutPanelTests; a11y=AccessibilityTests; i18n=AppLanguagePreference/InterfaceLanguage/Strings/SystemLanguageTests; window=AudioWindow/WindowSizingTests; bar=BarLayoutTests; cast=CastTests; menus=EmptyOpenMenu/MenuModelTests; video=HDRTests/VideoAndPlaylistTests; input=InputTests; 360=Insta360/View360Tests; media-session=NowPlayingTests; pip=PipGeometryTests; settings=PlaybackPrefs/SettingsModelTests; seek=SeekPreviewTests; lifecycle=SessionEndTests; shortcuts=ShortcutsPanelTests; subtitles=SubtitleLiftTests; time=TimeFormatTests; working/speech UI=WorkingTests; slider=SliderViewTests. |

Not in the Swift app (no files): single-instance code, updates, power inhibit, resume UI.

## 2. Current folder layout

```
macos/
  .gitignore            (ignores Sources/LanternaFFI/, Sources/LanternaCore/, .build/, build/, ffi/target/, Sources/Lanterna/Generated/)
  Package.swift (39)  build.sh (94)  Info.plist (986)
  Assets/Lanterna.icns
  i18n/{de,en,es,fr,it,ja,ko,pt-BR,ru,zh-Hans}.toml
  ffi/        Cargo.toml, Cargo.lock, bindgen/main.rs, generate-swift.sh, src/{lib,cast,strings,speech_ctl}.rs, src/speech/ (13), src/speech_ctl/ (2), tests/, tools/swift-smoke*
  tools/      build-deps.sh, build-speech-runtime.sh, bundle-libmpv.py, gen-strings.py, test_gen_strings.py, make-icon.swift, patches/
  Sources/
    LanternaFFI/    (generated, ignored)   LanternaCore/ (generated, ignored)
    Lanterna/       (flat: 54 files; plus Generated/ (ignored) and Controls/ (36 files))
      AbLoop AppDelegate AppLanguagePreference AudioGeometry ConfirmDialog CoverArt Geometry HDR InputController InputMapping
      InterfaceLanguage KeyBindings LibMpv Log LookController MainMenu MediaFiles MenuModel MenuRules NowPlaying NowPlayingModel
      PipGeometry PlaybackPrefs PlayerController(+Commands,+View360) PlayerWindow Prewarm RecentTracker SessionEnd SpherePass
      Startup Strings SystemLanguage Theme TimeFormat Timing VideoView View360 WindowMemory WindowSizing main  (.swift)
      Controls/  (About*, Announcer, AudioView, AutoHide, Bar*, BottomBarView, Cast*, ControlsController/View, EmptyStateView, GlassLayer,
                  GlyphView, HoverControl, IconButton, Insta360Notice, Motion, NoticeSeverity, OSDView, OrientSphereView, PanelPaint,
                  Playlist*, Recent*, Seek*, Settings*, Shortcuts*, SliderView, SpeechUI, SubtitleLift, ThumbnailLoader, TimeLabel,
                  TopBarView, VideoAreaView, WorkingView)
  Tests/LanternaTests/   (26 flat files)
```
Only one subfolder exists in Lanterna (`Controls/`), and it mixes models, views, controllers for ten unrelated features.

## 3. Files over ~400 lines: responsibilities and pure-move split

Access notes: Swift `private` members are visible to extensions in the SAME file only; to move code to another file, `private`/`fileprivate` members it touches become internal (drop the keyword). Module is one target, so internal is enough. Counts of `private|fileprivate` per file: AppDelegate 38, MainMenu 69, VideoView 38, ControlsController 60, SettingsController 30, SettingsPanelView 26, PlayerWindow 25, SpherePass 15, SettingsModel 6, MenuModel 2.

1. `C/ControlsController.swift` (887) - one `final class ControlsController` (10). Ranges: player events 135-282 (fileLoaded 145, tracksChanged 204, mediaFailed 217, osd 252, showError 258); bar 283-419 (stepFile 412); playback options 420-456; video/playlist/A-B 457-545; output device 546-587; TV casting 588-625; subtitles menu 626-666; settings/about panel toggles 667-728; showing/hiding 729-803; PiP 804-840; window/audio layout 841-862+. Split: extensions `ControlsController+Playback.swift` (420-545), `+Cast.swift` (588-625), `+Subtitles.swift` (626-666), `+Panels.swift` (667-728), `+Pip.swift` (804-840), `+Visibility.swift` (729-803). NEEDS access change: the class has 60 private members and stored properties cannot live in extensions (they stay in the main file, made internal if used by extensions). `@objc private` methods (`pipChanged` ~814, `windowGeometryChanged` ~846) must stay together with their selector registration or become internal.
2. `C/SettingsModel.swift` (590) - types 10-136 (row ids, `SettingsRow`, parts/outcomes/keys), `SettingsRows` value tables and mapping 139-351, `SettingsPanelModel` state/layout/hit-testing 354-551, `SettingsLayout` (layout with the video) 552-590. Split into `SettingsRowTypes.swift`, `SettingsRows.swift`, `SettingsPanelModel.swift`, `SettingsLayout.swift`. 6 private members: check `SettingsPanelModel` privates used by hit-testing; likely stay together.
3. `S/MainMenu.swift` (534) - `MainMenu` class 7-531 (building 57-191, state/validation 192-321, context menu 322-367, actions 368-531) + `SubtitleFiles` enum 532 (misplaced). Split: `MainMenu+Validation.swift`, `MainMenu+ContextMenu.swift`, `MainMenu+Actions.swift`, `SubtitleFiles` to its own file. NEEDS access change: 69 private/fileprivate members, `@objc private` actions called from items built in `install`.
4. `S/VideoView.swift` (526) - `VideoRenderer` protocol 9-29; `GLRenderer` 30-282; `GLVideoLayer` 283-409; `VideoLayer` protocol + `makeVideoRenderer` 410-426; `VideoView` 427-526. Split into `VideoRenderer.swift`, `GLRenderer.swift`, `GLVideoLayer.swift`, `VideoView.swift`. NEEDS access change: `GLVideoLayer` and `GLRenderer` share `fileprivate` members (`takeFrameReady` 96, `waitForColour` 120, `currentOutput` 106, `colourPending` 112, `awaitsOutput` 116, `renderAfterCheck` 37, `sphere` 39, `videoSize` 41, `levelHorizon` 43, `floatPixelFormat` 67, `fileprivate(set)` 31-33, `fileprivate weak var layer` 35): 14 declarations must become internal if the two classes go to separate files. `private enum ColourCheck` (69) stays with `GLRenderer`.
5. `AppDelegate.swift` (503) - lifecycle 31-125; window/player building 126-372 (`buildWindow` 128, `settingChanged` 171, `playerReady` 211-291 is ~80 lines, open/recent/cover/shutdown 292-372); NSWindowDelegate 373-398; actions/open panel 399-419; `FilterPopUp` 421-447; `DropView` 449-503. Split: `FilterPopUp.swift` and `DropView.swift` (no access changes, they are top-level classes; their privates are their own), `AppDelegate+WindowDelegate.swift` (373-398, needs `window`/`remember` etc. internal), `AppDelegate+Open.swift` (292-349 + chooseFile). NEEDS access change: 38 private members, 20+ `private var` stored properties used by the extensions.
6. `C/SettingsController.swift` (490) - open/close of four panels: settings 55-112, about 113-146, shortcuts 147-181, playlist 182-226, close/lang/resize 227-273, key and outside-click events 274-380, speech rows 381-436, motion 437-490. Split `+About.swift`, `+Shortcuts.swift`, `+Playlist.swift`, `+Speech.swift` (381-436), `+Events.swift`. Needs access change for stored privates (30 total).
7. `C/SettingsPanelView.swift` (463) - `SettingsPanelView` 6-88 + `SettingsContentView` 89-463 (pointer 111-174, accessibility 175-262, drawing 263-399, helpers 400-463). Split `SettingsContentView+Accessibility.swift` (175-262), `+Drawing.swift` (263-463). NEEDS access change: private `hit` (115), `gradientFill` (421), `wash` (431), private properties.
8. `S/MenuModel.swift` (431) - `AspectChoice` 5, `MenuAction` 31, `TrackItem` 81, `MenuState` 87, `MenuKey` 140, `MenuModel` 169-384, recent store types 385-431. Split `MenuAction.swift` (5-168), `MenuModel.swift` (169-384), `RecentFiles.swift` (385-431). Only 2 private members; no access change expected.
9. `S/SpherePass.swift` (428) - `Parameters` 13-60, draw/prepare/free 62-126, GL objects 127-205, shader sources 206-428. Split shader strings to `SpherePass+Shaders.swift` (206-428) and GL object code `+GL.swift` (127-205). NEEDS access change: 15 private members (program/texture handles, `isEmpty` etc.).
10. `S/PlayerWindow.swift` (427) - core window 5-170, audio mode 171-271, PiP 272-356 (+`noteDidExitFullScreen` 357-388), input-routing note 389. Split `PlayerWindow+Audio.swift`, `PlayerWindow+Pip.swift`. NEEDS access change: 25 private members, stored properties (`isAudio`, `userResized`, saved frames) stay in the main class.

Near-limit: `C/SpeechUI.swift` 299, `C/ShortcutsPanelView.swift` 294, `C/AboutPanelView.swift` 293, `Theme.swift` 303 (one cohesive file; may stay). Tests over 400: `T/SettingsModelTests.swift` 471 (one subject, mirrors the 590-line model; splits with it).

## 4. Misplaced code

- `S/Geometry.swift` (25): enum `Geometry` holds only `parseArguments` (CLI args) -> startup (`Startup`/`Arguments`). Name is misleading; `S/WindowSizing.swift` and `S/AudioGeometry.swift` are the real geometry.
- `S/AppDelegate.swift:421` `FilterPopUp` and `:449` `DropView`: UI classes inside the delegate file -> dialogs / window.
- `S/MainMenu.swift:532` `SubtitleFiles`: file filtering helper -> with tracks/subtitles (near `MediaFiles`).
- `S/MenuModel.swift:385-431` `RecentFile`, `RecentStore`, `HistoryRecentStore`, `SystemRecentStore`, `RecentFiles`: recent-files model inside the menu model -> `empty-state/recent` with `RecentTracker`.
- `S/ConfirmDialog.swift:74` `DebugAsk` (debug-only helper called from `main.swift:22`): -> dialogs/debug.
- `S/PlaybackPrefs.swift` (122) mixes `DelayFormat` 9, `SubtitleSizes` 36, `RepeatModes` 45, `RecentRules` 62, `VideoRotations` 120: playback options, subtitles, recents.
- `S/MediaFiles.swift`: `WindowTitle` 73 and `ScreenshotName` 85 are unrelated to media-file filtering.
- `S/KeyBindings.swift`: two concerns: key names/chords/bindings 4-199 (input) and `ShortcutEntry`/`ShortcutGroup`/`ShortcutGroups` 200-241 (shortcuts panel model, belongs with `C/ShortcutsModel.swift`).
- `S/InputMapping.swift`: `TrackCycle` 130 (tracks) and `MonitorRouting` 227 inside the input table.
- `S/LookController.swift:257` `Look360Defaults`; `S/PlayerController+View360.swift`, `C/OrientSphereView.swift`, `S/SpherePass.swift` all 360 but in three folders.
- `C/Insta360Notice.swift`, `C/Announcer.swift`, `C/VideoAreaView.swift`, `C/SubtitleLift.swift`, `C/AudioView.swift`: sit in `Controls/` but belong to 360, accessibility, video, tracks and audio-window features.
- `C/AboutPanelView.swift:1` and `C/PlaylistPanelView.swift:1`, `C/ShortcutsPanelView.swift:1`: each defines the same "accessibility stand-in element" class (first line comment identical); candidate for a shared a11y file (this would be a code change, so only note it; a pure move keeps three copies).
- `C/SettingsController.swift` hosts About, Shortcuts, Playlist panels (`Content` enum at 23); it is the generic side-panel host, so its name is misleading.
- `C/PanelPaint.swift`, `C/GlassLayer.swift`, `C/Motion.swift`: design primitives, not controls -> theme/ui-kit.
- `S/AppLanguagePreference.swift`: macOS-system-menu-items language, not really strings.
- `T/` is flat; features are mixed.
- Stale references: `release.yml:364` comment and `--skip FileAssociationTests` (line ~371) name a test suite that does not exist; the plist test lives in `T/EmptyOpenMenuTests.swift`. Not a layout problem, but check before relying on it.

## 5. How the build discovers sources, and what must change on a move

- `macos/Package.swift:16-37`: `Lanterna` executable target (28) and `LanternaTests` test target (33) have no `path:`, `sources:` or `exclude:`. SwiftPM defaults to `Sources/Lanterna` and `Tests/LanternaTests` and scans them recursively. So moving files into subfolders needs NO change in Package.swift. Only `.systemLibrary(name: "LanternaFFI", path: "Sources/LanternaFFI")` (16) names a path; `LanternaCore` (17) uses the default `Sources/LanternaCore`. These two stay where they are.
- SwiftPM constraints to respect: file base names must be unique within a target (two `Foo.swift` in different folders collide at link time); top-level code only in `main.swift` of the executable target. No duplicate base names exist now. New split files must have unique names. Xcode project: none (no `.xcodeproj`/`.xcworkspace`).
- Generated strings: `tools/gen-strings.py:196` default `--out` is `Sources/Lanterna/Generated/StringTables.swift`, gitignored at `.gitignore:6`. Keep it, or change both together if a feature folder is wanted (e.g. `i18n/Generated`); `build.sh:38` runs `python3 tools/gen-strings.py`. The script header comment is at `gen-strings.py:158`.
- FFI generation: `ffi/generate-swift.sh:21-22` (`ffi_out`, `core_out`), `ffi/tools/swift-smoke.sh:7-8`, `Package.swift:5-9` comment and `ffiLib` path (9), `.gitignore:1-2`. These refer to `Sources/LanternaFFI` and `Sources/LanternaCore`, not to the app target's layout; unaffected unless those two targets move.
- `build.sh`: no reference to Swift source paths. It uses `Info.plist` (56), `Assets/Lanterna.icns` (58), `tools/*`, `ffi/*` (36-89). Unaffected by moves inside `Sources/Lanterna`.
- Hard-coded relative paths in tests that break if test files move deeper (`#filePath` + N x `deletingLastPathComponent()`):
  - `T/EmptyOpenMenuTests.swift:107-109` (3 levels up to `macos/Info.plist`)
  - `T/EmptyOpenMenuTests.swift:134-136` (4 levels up to `core/src/formats.rs`)
  - `T/EmptyOpenMenuTests.swift:151-153` (3 levels up to `Info.plist`)
  If tests go into subfolders such as `Tests/LanternaTests/menus/`, add one `.deletingLastPathComponent()` per extra level (or keep this file at the top).
- `@testable import Lanterna` in tests; unaffected by folders.
- CI `.github/workflows/release.yml` (macOS parts): version check reads `macos/ffi/Cargo.toml` (94-96) and `macos/Info.plist` (99-108); cache key hashes `macos/tools/build-deps.sh`, `macos/tools/patches/**` (319) and `macos/ffi/Cargo.lock` (328); steps run `bash macos/tools/build-deps.sh` (333), clippy/tests in `macos/ffi` (345-356), `swift test --skip FileAssociationTests` after `ffi/generate-swift.sh --debug` in `macos` (360-372), `build.sh release` (377-380), lipo check on `build/Lanterna.app` (385-388), DMG from `macos/build/Lanterna.app` (403-429). None name `Sources/Lanterna` or `Tests`. They depend on `macos/tools/`, `macos/ffi/`, `macos/Info.plist`, `macos/build.sh`: do not move those, or update these lines.
- `.github/workflows/whisper-runtime.yml:192` runs `macos/tools/build-speech-runtime.sh`. `dco.yml`, `linux.yml`, `pages.yml` have no macos references.
- Docs that cite paths and need an update after a move (outside macos/): `docs/macos-app-spec.md:50-60` (architecture list of files, `Controls/`), `:105` (`Tests/LanternaTests/AccessibilityTests.swift`), plus Swift comments that cite `docs/macos-app-spec.md` or Windows paths (no change needed).
- Comments inside Swift referring to file names (e.g. `InputController` in `PlayerWindow.swift:389`) are by type name, not by path.

## 6. Proposed target tree (macos/Sources/Lanterna)

Mirrors a feature layout a Rust app could use (app/, window/, video/, ui/{...}, input/, menus/, view360/, pip/, cast/, media_session/, a11y/, i18n/, theme/, platform/). Files marked (split) need the section 3 splits; all others are pure moves.

```
Sources/Lanterna/
  main.swift                         (must stay: executable entry)
  app/            AppDelegate (split: +WindowDelegate, +Open), Startup, Prewarm, SessionEnd, CommandLine (from Geometry.swift), PlayerController, PlayerController+Commands, AbLoop?, Generated/ is NOT here (see i18n)
  window/         PlayerWindow (split +Audio), WindowMemory, WindowSizing, AudioGeometry, DropView, AudioView
  video/          VideoRenderer, GLRenderer, GLVideoLayer, VideoView, HDR, VideoAreaView, SubtitleLift, LibMpv, CoverArt
  ui/
    bottom_bar/   BottomBarView, BarLayout, BarModel, IconButton, HoverControl, TimeLabel, TimeFormat, AutoHide, ControlsView, ControlsController (+Playback, +Visibility), SliderView
    seek/         SeekPreview, SeekTooltip, ThumbnailLoader
    top_bar/      TopBarView
    osd/          OSDView, GlyphView, NoticeSeverity, Insta360Notice
    settings_panel/ SettingsModel (split), SettingsController (split), SettingsPanelView (split), SpeechUI, PlaybackPrefs
    about_panel/  AboutModel, AboutPanelView
    shortcuts_panel/ ShortcutsModel, ShortcutsPanelView, ShortcutEntry types (from KeyBindings.swift 200-241)
    playlist/     PlaylistModel, PlaylistPanelView, (ControlsController+Playlist)
    empty_state/  EmptyStateView, RecentRowsView, RecentThumbnails, RecentTracker, RecentFiles (from MenuModel 385-431)
    working/      WorkingView
    dialogs/      ConfirmDialog, DebugAsk, FilterPopUp
    tracks/       TrackCycle?, SubtitleFiles, ControlsController+Subtitles
  input/          InputController, InputMapping, KeyBindings (1-199)
  menus/          MainMenu (split), MenuModel (split), MenuRules
  view360/        View360, LookController, SpherePass (split), PlayerController+View360, OrientSphereView
  pip/            PipGeometry, PlayerWindow+Pip, ControlsController+Pip
  cast/           CastController, CastModel, CastStatusView, ControlsController+Cast
  media_session/  NowPlaying, NowPlayingModel
  a11y/           Announcer, shared panel a11y element (currently duplicated in About/Playlist/Shortcuts views)
  i18n/           Strings, InterfaceLanguage, SystemLanguage, AppLanguagePreference, Generated/StringTables.swift (needs gen-strings.py:196 + .gitignore:6 edit)
  theme/          Theme, Motion, GlassLayer, PanelPaint
  platform/       Log, Timing, MediaFiles (WindowTitle/ScreenshotName optionally separate), ConfirmDialog helpers if OS-specific
Tests/LanternaTests/  mirror the same folders (e.g. menus/MenuModelTests, ui/settings_panel/SettingsModelTests); EmptyOpenMenuTests needs +N deletingLastPathComponent (section 5)
```
Unchanged macOS-wide layout: `macos/{Package.swift, build.sh, Info.plist, Assets, i18n, ffi, tools}` stay (CI paths in release.yml depend on them); `macos/i18n` data TOMLs may stay while Swift-side i18n code moves.

Pure-move vs needs-access-change summary: moves of whole files need no access changes; the splits of AppDelegate, MainMenu, ControlsController, VideoView (GLRenderer/GLVideoLayer), SettingsController, SettingsPanelView, SpherePass, PlayerWindow require removing `private`/`fileprivate` on members shared across the new files (stored properties cannot move into extensions). Safe splits with no access changes: `FilterPopUp`, `DropView`, `SubtitleFiles`, `DebugAsk`, `RecentFiles`/store types, `ShortcutGroups`, `SettingsModel` type groups, `MenuModel` groups.
