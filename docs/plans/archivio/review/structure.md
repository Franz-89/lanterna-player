# Target structure — general review

Phase 1 working document (reorganization without logic changes). Decisions made by Claude on 2026-12-19 based on the core, Windows, macOS, Linux, and root inventories.

## Root

```
core/        crate Rust condiviso (lanterna-core); shaders/ resta qui
shared/
  i18n/      traduzioni comuni (da windows-kit/i18n: 445 chiavi × 10 lingue, lette da tutte e tre le app)
windows/     app Windows (crate lanterna) + kit/ (ex windows-kit) + setup/ + installer/ + tools/ + assets/
macos/       app macOS: Package.swift, Sources/, Tests/, ffi/, tools/, i18n/ (solo chiavi proprie del Mac), Info.plist, Assets
linux/       app Linux: Cargo.toml, src/, i18n/ (solo chiavi proprie di Linux), data/, flatpak/, tools/
docs/  site/  video/  libmpv/  samples/  tools/   (invariati, salvo la pulizia della fase 1.2)
```

- `prototypes/` is removed (no build uses it; it remains in git history).
- `libmpv/build-libmpv.sh` and `windows/tools/build-libmpv.sh` are identical: only one will remain in phase 2.

## Feature folders, consistent across all three platforms

The same names (snake_case in Swift too) in `windows/src/`, `linux/src/`, and `macos/Sources/Lanterna/`. A folder exists only if the platform has that feature.

| Folder | Contents |
|---|---|
| `app/` | startup, lifecycle, single instance, command line, session end, central state (`App` on Windows, `Inner` + controller on Linux, `AppDelegate` + `PlayerController` on Mac) |
| `window/` | frame, geometry, dimensions, full screen, window state persistence, file drag and drop |
| `video/` | rendering pipeline, HDR, GPU interop (D3D, GL/dmabuf, Metal/GL) |
| `controls/` | bottom bar, top bar, progress bar with previews, OSD and notices, automatic show/hide |
| `panels/` | `settings/`, `about/`, `shortcuts/`, `playlist/` and shared panel code |
| `empty_state/` | empty screen and recent files |
| `dialogs/` | confirmations, file opening, filters |
| `menus/` | menu model and construction |
| `input/` | keyboard, mouse, scroll wheel, shortcut map |
| `tracks/` | audio and subtitle tracks, external subtitles |
| `speech/` | subtitle transcription and translation (logic + UI) |
| `view360/` | 360° view, gaze, orientation compass/sphere, sphere pass |
| `pip/` | picture-in-picture |
| `audio_mode/` | audio-only mode |
| `cast/` | casting to TV (platform logic + UI) |
| `media_session/` | SMTC / MPRIS / Now Playing |
| `a11y/` | accessibility (UIA / AT-SPI / AX) |
| `i18n/` | string loading, system language, formats |
| `theme/` | colors, dimensions, motion |
| `draw/` | drawing primitives, rasterization, animations |
| `platform/` | logging, timing, sleep inhibition, file associations, taskbar/dock, portals, firewall, utilities |
| `updates/` | updates (Windows only) |

Rules:
- Each feature lives entirely in its folder, with logic and UI together (`cast/` also contains the cast bar).
- Code that extends the central state (`impl App`, `impl Inner`, Swift extension) goes in the feature folder; to allow this, fields and methods used become `pub(crate)` in Rust and lose `private`/`fileprivate` in Swift. This changes visibility, not logic.
- Inline unit tests (`#[cfg(test)] mod tests`) move to a `tests.rs` file next to the module; Swift tests in `macos/Tests/` mirror the same folders.
- Files over ~600 lines (Swift ~400) are split by responsibility, following the inventory proposals.
- Allowed exceptions, to be documented here: `windows/kit/` remains a separate crate (also used by `setup/`), so on Windows `draw/`, `theme/`, and part of `i18n/` live in the kit; `main.rs` / `main.swift` remain at the source root.

## Core

```
core/src/
  lib.rs  error.rs
  common/        utilità (fs, hash)
  engine/        mpv/ e player/ (player.rs diviso)
  video360/      projection/, container/ (mp4, matroska), insta360/, dji/, horizon.rs, view360.rs
  cast/          plan/, transcode/, http/, controller/, dlna/, media, device, encoders, error
  settings/
  library/       playlist, resume, recent
  media/         formats, tracks, thumbnails
  speech/
core/tests/      common/ (repo_root, dll, wait_for, server finto), test divisi per funzionalità
```

- The old public paths remain valid through `pub use` in `lib.rs`: the apps import internal modules (`speech::catalog`, `formats`, `settings::WindowSize`, `mpv::MpvLib`, `dji::Calibration`, `projection::level_rotation`, `playlist::natural_cmp`…). The re-exports will be removed in phase 2, with the apps updated accordingly.
- `release.yml` names `integration.rs`, `rendering.rs`, `cast_controller.rs`: it must be updated if those names change.

## Phase 1 step order

1. Root: `windows-kit/` → `windows/kit/`, `setup/` → `windows/setup/`, `installer/` → `windows/installer/`, `windows-kit/i18n/` → `shared/i18n/` (readers: `linux/build.rs:41`, `macos/tools/gen-strings.py:194`, `macos/ffi/src/strings.rs:98`, `linux.yml`, `release.yml`), removal of `prototypes/`.
2. For each section (core, Windows, macOS, Linux), from least to most risky: inline tests into `tests.rs`; pure modules into folders; split large files; move code that extends the central state.

## State after phase 1

Actual paths, read with `find -maxdepth 2 -type d` on the source trees. Windows: `windows/src/` (app) and `windows/kit/src/` (kit shared with `setup/`). macOS: `macos/Sources/Lanterna/`. Linux: `linux/src/`. All folder names are already consistent across the three platforms: no folders were renamed across platforms in this step.

| Feature | Windows | macOS | Linux |
|---|---|---|---|
| `app/` | `windows/src/app/` | `macos/Sources/Lanterna/app/` | `linux/src/app/` |
| `window/` | `windows/src/window/` (+ `kit/src/window.rs`) | `macos/Sources/Lanterna/window/` | `linux/src/window/` |
| `video/` | `windows/src/video/` | `macos/Sources/Lanterna/video/` | `linux/src/video/` |
| `controls/` | `windows/src/controls/` | `macos/Sources/Lanterna/controls/` | `linux/src/controls/` |
| `panels/` | `windows/src/panels/` | `macos/Sources/Lanterna/panels/` | `linux/src/panels/` |
| `empty_state/` | `windows/src/empty_state/` | `macos/Sources/Lanterna/empty_state/` | `linux/src/empty_state/` |
| `dialogs/` | `windows/src/dialogs/` | `macos/Sources/Lanterna/dialogs/` | `linux/src/dialogs/` |
| `menus/` | `windows/src/menus/` | `macos/Sources/Lanterna/menus/` | `linux/src/menus/` |
| `input/` | `windows/src/input/` | `macos/Sources/Lanterna/input/` | `linux/src/input/` |
| `tracks/` | `windows/src/tracks/` | `macos/Sources/Lanterna/tracks/` | `linux/src/tracks/` |
| `speech/` | `windows/src/speech/` | `macos/Sources/Lanterna/speech/` (+ `macos/ffi/src/speech/`, `speech_ctl/`) | `linux/src/speech/` |
| `view360/` | `windows/src/view360/` | `macos/Sources/Lanterna/view360/` | `linux/src/view360/` |
| `pip/` | `windows/src/pip/` | `macos/Sources/Lanterna/pip/` | `linux/src/pip/` |
| `audio_mode/` | `windows/src/audio_mode/` | `macos/Sources/Lanterna/audio_mode/` | `linux/src/audio_mode/` |
| `cast/` | `windows/src/cast/` | `macos/Sources/Lanterna/cast/` (+ `macos/ffi/src/cast/`) | `linux/src/cast/` |
| `media_session/` | `windows/src/media_session/` | `macos/Sources/Lanterna/media_session/` | `linux/src/media_session/` |
| `a11y/` | `windows/src/a11y/` (+ `windows/kit/src/a11y/`) | `macos/Sources/Lanterna/a11y/` | `linux/src/a11y/` |
| `i18n/` | `windows/src/i18n/` (+ `windows/kit/src/i18n/`) | `macos/Sources/Lanterna/i18n/` | `linux/src/i18n/` |
| `theme/` | `windows/kit/src/theme/` | `macos/Sources/Lanterna/theme/` | `linux/src/theme.rs` (single file, 265 lines) |
| `draw/` | `windows/src/draw/` (+ `windows/kit/src/draw/`) | `macos/Sources/Lanterna/draw/` | `linux/src/draw/` |
| `platform/` | `windows/src/platform/` (+ `windows/kit/src/platform/`) | `macos/Sources/Lanterna/platform/` | `linux/src/platform/` |
| `updates/` | `windows/src/updates/` | — (no built-in updates) | — (no built-in updates) |

Remaining differences and reasons:

- `windows/kit/` is a separate crate, also used by `windows/setup/`: therefore on Windows `theme/` lives only in the kit, and `a11y/`, `draw/`, `i18n/`, `platform/` are split between `src/` and `kit/src/`.
- `Sources/Lanterna/Generated/StringTables.swift` on Mac is generated by `macos/tools/gen-strings.py` on every build and is ignored by git: it is not source code to reorganize. Its tables come from the languages in `shared/i18n/`.
- `main.rs` (Windows, Linux) and `main.swift` (Mac) remain at the source root; the same applies to `tests.rs` at the root of `windows/src` and `linux/src`.
- Mac has three Swift packages (`Lanterna`, `LanternaCore`, `LanternaFFI`) and the Rust crate `macos/ffi`: feature folders live in `Lanterna`, while `LanternaCore` and `LanternaFFI` contain only generated bindings (ignored by git). The `ffi` crate has its own structure (`cast/`, `speech_ctl/`, `functions/`, `strings/`…), not organized by platform.
- `linux/src/theme.rs` is a file, not a folder: there is not enough code to split (265 lines), and Windows has the same module (`theme.rs` + `theme/notice/`) in the kit.
- `speech/mod.rs` keeps the `mod.rs` form in `windows/src`, `linux/src`, and `macos/ffi/src` (and `cast/mod.rs`, `cast/dlna/mod.rs`, `speech/mod.rs` in core): these modules have many submodules already in a folder; the `foo.rs` + `foo/` form applies to new or modified modules. `windows/src/draw/mod.rs` was renamed to `windows/src/draw.rs` in this step.
- `updates/` exists only on Windows: Mac and Linux have no built-in updates.
- Added in this step: `macos/ffi/src/cast.rs` is split into `cast/{types,devices,machine,workers,state,commands}.rs` and `speech_ctl.rs` into `speech_ctl/{types,playback,generation,translation,events}.rs`, without changing the C API exposed to Swift.