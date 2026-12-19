---
type: Agent Card
title: Linux build
description: How the Linux app builds, installs and ships: Cargo and GTK4 dependencies, per-user install script, Flatpak manifest with LGPL libmpv, and the Fedora VM used for development from a Mac.
tags: [linux, build, flatpak, gtk4]
status: active
source_kind: agent-written
timestamp: 2026-12-19T20:49:46+01:00
covers: [linux/Cargo.toml, linux/Cargo.lock, linux/build.rs, linux/flatpak/**, linux/data/**, linux/tools/**, linux/src/tests.rs]
src_hash: a26b4fa48892
---
PURPOSE: Build `lanterna` (GTK 4 + libadwaita, Rust) on Linux, install it for one user or as a Flatpak, and develop it from a Mac in a Fedora VM. Targets Fedora GNOME on Wayland first.
ENTRY: `cd linux && cargo build --release` → `linux/target/release/lanterna`; `linux/tools/install-local.sh`; `flatpak-builder ... linux/flatpak/io.github.franz_89.Lanterna.yml`; `linux/tools/vm/vm.sh`
FLOW:
1. Build dependencies (Fedora): `gcc git rsync ffmpeg rustup gtk4-devel libadwaita-devel libepoxy-devel libsecret-devel 'pkgconfig(mpv)' mpv-libs` (ffmpeg from RPM Fusion). GTK >= 4.20 and libadwaita >= 1.8 (crate features `v4_20`, `v1_8`).
2. `linux/build.rs`: loads `shared/i18n` and `linux/i18n`, requires the same language set, validates each against its own Italian file, merges (a Linux key may not repeat a shared key), writes `i18n.rs`; generates `theme.rs` from `shared/theme/theme.toml` (see system/shared-generators). Helpers come from `shared/build/*.rs` through `#[path]`.
3. `tools/install-local.sh [--binary path | --uninstall]`: builds release, installs binary to `~/.local/bin`, the desktop file, metainfo and icons (16 to 512 px) under `$XDG_DATA_HOME`, refreshes caches; `--uninstall` removes exactly those files.
4. Flatpak (`linux/flatpak/io.github.franz_89.Lanterna.yml`): runtime `org.gnome.Platform` 51, rust-stable SDK extension. Modules in order: libass, uchardet, FFmpeg (LGPL, small encoder/muxer set: png, mjpeg, aac, ac3, srt, VA-API h264/hevc, pcm for subtitle audio), libplacebo, libdisplay-info (+ hwdata), libmpv (`-Dgpl=false`, no cplayer, GL/EGL, Wayland, VA-API), shaderc, spirv-headers, whisper-cpp (`whisper-server` only, Vulkan), then `lanterna` built offline with `cargo --offline build --release --locked` using `cargo-sources.json`.
5. `tools/build-speech-runtime.sh <whisper|llama> <out-dir>`: builds `whisper-server` or `llama-server` with Vulkan from pinned sources into `<name>-runtime-linux-<arch>.tar.gz` (+ `.sha256`); run by the whisper-runtime workflow for x86_64 and aarch64 (see system/release-ci). Env `SPEECH_VULKAN` (1/auto/0), `SPEECH_JOBS`.
6. VM (Mac with Apple Silicon): `tools/vm/create-vm.sh` (UTM + QEMU, Fedora Cloud aarch64, cloud-init seed from `meta-data` and `user-data.in`), `vm.sh provision` (runs `provision.sh`: GNOME Wayland, RPM Fusion ffmpeg, build deps, Rust), then `vm.sh run <cmd>` (rsync repo to `~/lanterna`, run there) and `vm.sh gui <cmd>` (inside the GNOME session).
DATA:
- App id and file names: `io.github.franz_89.Lanterna` (desktop file, metainfo with `<release>` entries, icons under `data/icons/hicolor/<size>/apps/`).
- Flatpak sandbox: Wayland + fallback X11, DRI, PulseAudio, `--filesystem=host:ro` (folder playlist and sibling subtitles), `xdg-pictures/Lanterna:create` (screenshots), own name `org.mpris.MediaPlayer2.lanterna`, `--share=network` (DLNA search and HTTP server).
- Licence texts of the built libraries are installed to `/app/share/lanterna/licenses/` plus `THIRD-PARTY-NOTICES.txt`, `THIRD-PARTY-RUST.txt` (generated during the build by `tools/gen-rust-notices.py` from the vendored crates) and `licenses-README.txt` (what the About panel lists); Lanterna's own `LICENSE` goes to `/app/share/licenses/<app-id>/`; keep module licence `install` lines in sync with new modules.
CONTRACT:
- Release bundles are signed in `release.yml` when the `FLATPAK_GPG_PRIVATE_KEY` secret exists (see system/release-ci); local and `linux.yml` builds are unsigned.
- Version: `linux/Cargo.toml` equals `windows/Cargo.toml`; the newest `<release version>` in the metainfo must equal it too (release workflow `prepare` job fails otherwise).
- Core dependency: path `../core` with feature `https-download`; `libsecret` only clears legacy API keys from the keyring.
- Env: `LANTERNA_MPV_DLL` (libmpv path, default `libmpv.so.2`), `LANTERNA_VIDEO=offload` (dmabuf video path, opt-in), `--measure` flag.
- After a `linux/Cargo.lock` change regenerate `cargo-sources.json` with `flatpak-cargo-generator.py` (flatpak-builder-tools).
RULES:
- Release profile matches the root workspace (`opt-level 3`, `lto`, `codegen-units 1`, panics unwind).
- Linux is its own cargo workspace (own `Cargo.lock` and `linux/target`); CI builds it with `--locked`, clippy `-D warnings`, `cargo test -- --test-threads=1`, `cargo fmt --check`, and also runs core tests.
- libmpv in the Flatpak is built here, not taken from the runtime: the runtime's FFmpeg is the patent-free subset, so decoders would be missing.
- The Flatpak source is the whole repository (core is a path dependency), minus build dirs and other platforms.
GOTCHAS:
- GTK and libadwaita are newer than Ubuntu runners ship: the native CI job runs in a Fedora container; the Flatpak jobs use a fresh `FLATPAK_SYSTEM_DIR` to avoid an "Invalid cross-device link" when Flathub has a newer GNOME SDK.
- Playback tests skip themselves without libmpv; pure-logic tests still run.
- `linux/src/tests.rs` tests `parse_displayed` (video size from mpv's width/height/rotation properties).
- VM timings only compare versions with each other: the GPU is virtual and decoding is software.
- The manifest uses a local `dir` source; a Flathub submission would replace it with a git source (url, tag, commit) of a release.
CHANGE: new GTK/crate dependency → `linux/Cargo.toml`, regenerate `cargo-sources.json`, add the system package to CI and README. New runtime library → new Flatpak module with checksum and a licence `install` line. New MIME type → desktop file `MimeType`. Verify with `cd linux && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked -- --test-threads=1`, and a Flatpak build when the manifest changes.
SEE: system/architecture, system/release-ci, system/shared-generators, integrations/libmpv-api, integrations/libmpv-render, integrations/external-services
