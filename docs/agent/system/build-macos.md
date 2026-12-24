---
type: Agent Card
title: macOS build
description: How Lanterna.app is built on macOS: Rust FFI crate, generated Swift bindings, SwiftPM package, universal libmpv built from source and bundled, ad-hoc signing.
tags: [macos, build, swiftpm, uniffi, libmpv]
status: active
source_kind: agent-written
timestamp: 2026-12-24T14:43:49+01:00
covers: [macos/Package.swift, macos/Info.plist, macos/build.sh, macos/THIRD-PARTY-NOTICES.template.txt, macos/Assets/**, macos/tools/build-deps.sh, macos/tools/build-speech-runtime.sh, macos/tools/bundle-libmpv.py, macos/tools/patches/**, macos/ffi/Cargo.toml, macos/ffi/Cargo.lock, macos/ffi/generate-swift.sh, macos/ffi/bindgen/**, macos/.gitignore]
src_hash: 997796f78a42
---
PURPOSE: Produce `macos/build/Lanterna.app` (universal in release) from the Swift sources and the Rust FFI crate, with an LGPL libmpv bundled so the app runs without Homebrew.
ENTRY: `bash macos/build.sh [debug|release] [--bundle|--no-bundle]` (default release); `bash macos/build.sh --check` (tests of the generators, then stops); `macos/ffi/generate-swift.sh [--debug|--release] [--universal]`
FLOW:
1. `build.sh` runs `tools/gen-strings.py` (string tables from `shared/i18n` + `macos/i18n`) `tools/gen-theme.py` (constants from `shared/theme/theme.toml`) and `tools/gen-icons.py` (`CGPath` glyphs from `shared/icons/material`) → generated Swift (git-ignored); fails on any key or placeholder mismatch (see system/shared-generators).
2. `ffi/generate-swift.sh`: `cargo build` of `lanterna-ffi` for `aarch64-apple-darwin`, builds `uniffi-bindgen` (feature `bindgen`), generates `lanterna_ffiFFI.h` + `module.modulemap` into `Sources/LanternaFFI/` and `lanterna_ffi.swift` into `Sources/LanternaCore/`, copies the static library to `ffi/target/lanterna/liblanterna_ffi.a`. `--universal` also builds `x86_64-apple-darwin` and merges both with `lipo`.
3. Release only: `tools/build-deps.sh` builds libmpv and its libraries from pinned sources (SHA-256 checked) for arm64 and x86_64, merges with `lipo` into `$LANTERNA_DEPS_DIR/universal` (default `~/Library/Caches/lanterna-deps`, about 4 min once, then idempotent).
4. `swift build -c <profile>` (release: `--arch arm64 --arch x86_64`) → binary `Lanterna`.
5. App bundle: `Contents/MacOS/Lanterna`, `Info.plist`, `Resources/Lanterna.icns`, `FileVideo.icns`, `FileAudio.icns`, `FileVideo360.icns`, `FileImage.icns`, `FileModel.icns`, `FileImage360.icns` (document icons named by `CFBundleTypeIconFile` of the Video, 360 video, Audio, Image, 360 picture and 3D model document types and `UTTypeIconFile` of the insv/osv/insp imported types); with bundling: libmpv + ffmpeg + licences copied, `tools/bundle-libmpv.py` copies every non-system dylib to `Contents/Frameworks`, rewrites install names to `@rpath`, adds rpath `@executable_path/../Frameworks`, re-signs every dylib and the app ad hoc. Without bundling: `codesign --force --sign -` only.
DATA:
- `Package.swift`: tools 6.4, `.macOS(.v14)`; targets `LanternaFFI` (system library = generated header + modulemap), `LanternaCore` (generated bindings, links the one static library copy, CoreFoundation, Security, SystemConfiguration and `libc++` for the C++ of `meshopt`), executable `Lanterna`, test target `LanternaTests`; Swift language mode 5.
- `Info.plist`: bundle id `io.github.franz-89.lanterna`, `LSMinimumSystemVersion` 14.0 (same value as `MIN_MACOS` in `build-deps.sh`), document types for every supported media extension (Video, Audio, and Image with `public.image`, `public.camera-raw-image`, the system UTIs of the common pictures and imported types for the other picture extensions; 3D model with `public.3d-content`, the two glTF types, `com.autodesk.fbx` and `org.3mf.model`), all with role Viewer and rank `Alternate`, so Lanterna is offered and never takes a default from another app. The rank is not enough: Launch Services prefers an exact type over a general one, so a system RAW type (`com.adobe.raw-image`…) must not be listed, or Lanterna replaces Preview; the same holds for the exact OBJ, STL and PLY types, which Preview names only from macOS 26 on. The price is that Open With also lists Lanterna for 3D files it cannot read (Alembic); plus an imported movie type for GoPro MAX `.360`.
- `build-deps.sh` set: mpv 0.42.0 (`-Dgpl=false`, patch `tools/patches/mpv-0.42.0-view-without-vulkan.patch`), FFmpeg (no gpl/nonfree; network input is only the http, https, httpproxy, tcp, tls and crypto protocols, TLS through macOS Secure Transport so no TLS library is bundled, DASH through the SDK's system libxml2 `/usr/lib/libxml2.2.dylib` with a `.pc` written by the script, and the `spdif` muxer for audio passthrough), libplacebo (OpenGL only), libass, FreeType, HarfBuzz, FriBidi, dav1d and the build tools (pkgconf, nasm, ninja, meson) built from source: nothing comes from Homebrew.
- `tools/build-speech-runtime.sh <out-dir>`: whisper.cpp with Metal for Apple Silicon → `whisper-runtime-macos-arm64.tar.gz` (+ `.sha256`), run by the whisper-runtime workflow; llama.cpp is taken from its upstream release (see integrations/external-services).
- `Assets/*.icns` are generated by `tools/make-icons.py` from `shared/brand/` (see system/brand-icons).
CONTRACT:
- `lanterna-ffi` is pinned `uniffi = "=0.33.0"`; bindgen and library must be the same version.
- Env: `LANTERNA_DEPS_DIR` (dependency cache), `LANTERNA_MPV_DLL` (libmpv override at run time, also for `ffi/tests`).
- Release workflow runs `build.sh release`, checks `lipo -archs` has arm64 and x86_64, `codesign --verify --deep --strict`, bundle version equals the workspace version, then packs a DMG.
RULES:
- Debug build = this Mac's architecture only, no bundling: the app loads Homebrew's `/opt/homebrew/lib/libmpv.2.dylib` (GPL, arm64); only release builds ship the LGPL universal libmpv.
- The static library the package links is always the one the bindings were generated from; a debug library with release bindings (or the reverse) fails UniFFI's checksum check at launch.
- Generated files (`Sources/LanternaFFI`, `Sources/LanternaCore`, string and theme Swift) are never committed.
- `macos/ffi` has its own `[workspace]`, `Cargo.lock` and target dir; root cargo commands do not build it. For the same reason it carries its own `[profile.release]` (`opt-level 3`, `lto`, `codegen-units 1`, panics unwind), matching the root workspace and `linux/`; `generate-swift.sh` builds with `--locked`.
- The FFI lockfile includes core's `getrandom` and `subtle` edges. The phone protocol has no Swift adapter.
- The app is ad-hoc signed and not notarized; the release notes explain the first-open step.
GOTCHAS:
- libmpv is built without Vulkan (render API cannot use Metal), hence the mpv patch that lets the Cocoa `View` compile without Vulkan.
- `swift test` in CI skips `FileAssociationTests` (it compares `Info.plist` with the machine's type database; the runner lacks some extensions): run it locally before a release. CI also installs `glslang` for the 360 shader tests.
- Swift tests need the generated bindings first: `python3 tools/gen-strings.py; python3 tools/gen-theme.py; python3 tools/gen-icons.py; bash ffi/generate-swift.sh --debug`, then `swift test`.
- `Contents/Resources/Licenses` holds: the libmpv licence texts and README from `build-deps.sh`, `LICENSE` (Lanterna GPL-3.0-or-later), `THIRD-PARTY-NOTICES.txt` (= `THIRD-PARTY-NOTICES.template.txt` with the README component lines and the version filled in; names the mpv patch, the written offer, the downloaded engines and models) and `THIRD-PARTY-RUST.txt` (`tools/gen-rust-notices.py`) and `Material-Symbols-Apache-2.0.txt` (copied from `shared/icons/material/LICENSE`; the notices template lists Material Symbols Rounded). `build.sh` fails when a file is missing or the notice does not mention the patch (while `tools/patches/*.patch` exist).
- A release build with no universal libmpv fails; only debug builds fall back to Homebrew. `build-deps.sh --package-sources DIR` writes the corresponding source of the bundled libraries (release workflow publishes it).
- `NSLocalNetworkUsageDescription` names both TV casting and the phone remote (one listener serves both).
- `Info.plist` carries `NSAppleEventsUsageDescription` for the sleep and shut-down request sent to the login window.
CHANGE: new Rust export → `macos/ffi/src`, rerun `generate-swift.sh`. New dependency library → `build-deps.sh` (pin URL + SHA-256, options) and check `bundle-libmpv.py` finds it. New supported file type → `Info.plist` document types (a picture extension the system has no UTI for needs an imported type listed in the Image document type; `FileAssociationTests` checks it against `IMAGE_EXTENSIONS`). Bump version → `macos/Info.plist` and `macos/ffi/Cargo.toml` with the others. Verify: `bash macos/build.sh debug`, `cd macos/ffi && cargo test`, `cd macos && swift test --skip FileAssociationTests`.
SEE: system/brand-icons, system/architecture, system/release-ci, system/shared-generators, integrations/uniffi-bridge, integrations/libmpv-render, integrations/external-services
