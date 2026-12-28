---
type: Agent Card
title: Windows build
description: How the Windows app builds and is checked: workspace crates, build.rs resources and libmpv staging, the kit crate root, and the PowerShell verification scripts.
tags: [windows, build, cargo, tools]
status: active
source_kind: agent-written
timestamp: 2026-12-28T11:42:05+01:00
covers: [windows/Cargo.toml, windows/build.rs, windows/lanterna.manifest, windows/lanterna.rc, windows/assets/**, windows/tools/**, windows/kit/Cargo.toml, windows/kit/build.rs, windows/kit/src/lib.rs, windows/kit/src/window.rs, windows/src/tests.rs, windows/.gitignore]
src_hash: 733e3fa8e30c
---
PURPOSE: Build the Windows player (`lanterna.exe`; the command line is `cargo build -p lanterna-cli`, features/command-line) from the root cargo workspace and run it against a local libmpv; check the UI with real-input scripts that a headless CI runner cannot run.
ENTRY: `cargo build --release -p lanterna` → `target/release/lanterna.exe`; `windows/build.rs` (resources + staging); `windows/kit/build.rs` (generated tables); `windows/tools/*.ps1` (checks)
FLOW:
1. Prerequisites: Rust stable, Visual Studio Build Tools (C++), Windows SDK; libmpv in `vendor/libmpv/` (local staging): `libmpv-2.dll`, FFmpeg DLLs (`avcodec-N.dll`, ...), `ffmpeg.exe`, `licenses/`. Build it with `libmpv/build-libmpv.sh` (see system/release-ci) or download the pinned CI asset.
2. `windows/build.rs`: writes a generated `.rc` = `lanterna.rc` (manifest + app icon `assets/lanterna.ico` as id 1 + file-type icons `assets/file-{video,audio,video-360,image,model,image-360}.ico` as ids 2-7, used by the installer as `"<exe>",-N`; build.rs makes every `assets/*.ico` path of the script absolute, no list) + a VERSIONINFO from `CARGO_PKG_VERSION`, compiles it with `embed-resource`; copies `vendor/libmpv/*` (libmpv, FFmpeg DLLs, `ffmpeg.exe`), `vendor/libmpv/licenses/`, `shared/icons/material/LICENSE` (as `licenses/Material-Symbols-Apache-2.0.txt`) and `windows/installer/THIRD-PARTY-NOTICES.txt` next to the exe in `target/<profile>/`. A missing `libmpv-2.dll` is only a cargo warning; the player then fails at start.
- `windows/build.rs` also compiles the model shader: `shared/build/model_shader.rs` `generate` (naga, build dependency) turns `core/shaders/model.wgsl` into HLSL SM 5.0, `D3DCompile` (d3dcompiler_47 through raw-dylib, warnings as errors, a failure prints the compiler's text and stops the build) writes `model_vs.dxbc` and `model_ps.dxbc` into `OUT_DIR`, which `windows/src/model_view/d3d/pipeline.rs` includes; nothing compiles at run time.
3. `windows/kit/build.rs`: includes `shared/build/{i18n_catalog,icons}.rs` with `#[path]`, validates `shared/i18n/*.toml`, validates the Material SVGs in `shared/icons/material/` inside `0..=24`, and writes `i18n.rs` and `icons.rs` into `OUT_DIR` (see system/shared-generators, no Python needed).
4. Run: `target/release/lanterna.exe [file ...]`; developer switches `--measure`, `--profile-dir <dir>`, `--verbose`, `--mpv-opt k=v`, `--dpi <n>` (parsed in `windows/src/main.rs`, unit-tested in `windows/src/tests.rs`).
5. Checks: PowerShell scripts in `windows/tools/` start the release exe and drive it with SendInput, UI Automation and `PrintWindow` captures; they expect samples from `tools/make-samples.sh` (see system/repo-conventions).
DATA:
- Manifest: PerMonitorV2 DPI awareness, long paths, UTF-8 active code page, Common Controls v6, supportedOS Windows 10/11.
- Crate graph: `lanterna` → `lanterna-kit` + `lanterna-core`; `lanterna-setup` (installer) also uses the kit; kit feature `test-support` isolates the language in unit tests.
- `windows/kit/src/lib.rs` re-exports the kit modules at the crate root (`lanterna_kit::gfx`, `::strings`, `::util`, `::notice`, `::uia`, `::anim`, `::controls`, `::widgets`); `windows/kit/src/window.rs` holds the Win32 frame, icon, DPI, child-window and message-loop helpers shared by the app and setup.
- Scripts: `Harness.ps1` (compiles C# harnesses in `tools/harness/` with the .NET Framework `csc`), `Input.ps1` (SendInput, window lookup, live UIA bar bounds for `Bar-Geom`, DPI-aware capture), `Uia.ps1`, `Smtc.ps1` (system media sessions); `bench.ps1` (startup median of `first_frame_ms` over `--measure` runs); `check-*.ps1` (DPI, drop, HDR, resize, subtitles, taskbar lookup by live window title / `Appid: Lanterna.Player`, about); `verify-*.ps1` (UI, UIA, 360, live settings, states); `smoke.ps1`.
CONTRACT:
- Version: `windows/Cargo.toml` `version` is the app version; core, kit, setup, macos/ffi, linux and `macos/Info.plist` must equal it (release workflow check).
- Core dependency: path `../core` with `pinned-download` and without `https-download` (Windows plugs WinHTTP into core's download, `windows/kit/src/platform/download.rs`).
- `windows/tools/build-libmpv.sh` is a one-line forwarder to `libmpv/build-libmpv.sh`.
RULES:
- The Windows core dependency enables `subtitle-sync`; `webrtc-vad` builds its bundled C code through cc.
- Address playback and passthrough require a media stack with HTTP(S), HLS, DASH and the S/PDIF muxer. Check the FFmpeg capabilities before staging a new service asset.
- The Windows crates build only on Windows; CI runs fmt, clippy `-D warnings` and tests on `windows-2025`.
- CI test set (`.github/workflows/ci.yml`): `cargo test -p lanterna -p lanterna-kit`, `-p lanterna-setup --lib --bins`, and core `--lib --test cast_http --test cast_transcode --test dlna -- --test-threads=1`. Not run on CI: `core/tests/rendering.rs` (opens a visible window), `cast_controller`, `core/tests/integration` (need `samples/`), `windows/setup/tests/lifecycle.rs` (real install flows): run them locally before a release.
- `check-dpi.ps1` uses a chaptered sample for preview and gear captures. `Bar-Geom` requires live UIA seek bounds.
- Check scripts use real input on the real desktop: do not run them while using the machine; they capture only the player's own window.
GOTCHAS:
- `build.rs` skips a copy when the target has the same size and a newer or equal mtime; a same-size libmpv with an older mtime is not copied: delete the file in `target/<profile>/`.
- Several scripts hard-code `C:\WebDev\lanterna\samples` as the default sample folder; pass `-Sample` (where the script has it) to change it.
- Windows 10 1809+ is the floor; Windows 11 features (Mica, rounded corners, Segoe Fluent Icons) must fall back.
CHANGE: new Win32 API → add the feature to `windows/Cargo.toml` (and the kit's if the kit uses it). New embedded resource → `lanterna.rc` + `build.rs` rerun-if-changed. New check → script in `windows/tools/` that dot-sources `Input.ps1`/`Uia.ps1`. Verify with `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test -p lanterna -p lanterna-kit`.
SEE: system/brand-icons, system/architecture, system/release-ci, system/shared-generators, features/windows-installer, features/windows-updates, features/theme, features/i18n
