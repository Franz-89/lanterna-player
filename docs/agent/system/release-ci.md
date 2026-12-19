---
type: Agent Card
title: Release and CI
description: GitHub workflows (CI, DCO, Linux, release, pages, whisper-runtime), the libmpv service asset and rebuild kit, and the contribution rules that CI enforces.
tags: [ci, release, github-actions, libmpv, whisper]
status: active
source_kind: agent-written
timestamp: 2026-12-19T20:52:26+01:00
covers: [.github/workflows/ci.yml, .github/workflows/dco.yml, .github/workflows/linux.yml, .github/workflows/release.yml, .github/workflows/whisper-runtime.yml, .github/ISSUE_TEMPLATE/**, .github/PULL_REQUEST_TEMPLATE.md, libmpv/**, tools/whisper-runtime/**, tools/gen-rust-notices.py, tools/test_gen_rust_notices.py, CONTRIBUTING.md]
src_hash: de314c72eb96
---
PURPOSE: Every PR is built and tested on the three platforms; a merge to `main` with a new version publishes the GitHub release (Windows installer, macOS DMG, two Flatpak bundles); service builds publish the libmpv bundle and the speech engines the apps download. This card is the map of those pipelines.
ENTRY: `.github/workflows/ci.yml`, `dco.yml`, `linux.yml`, `release.yml`, `pages.yml`, `whisper-runtime.yml`; `libmpv/build-libmpv.sh`; `CONTRIBUTING.md`
FLOW:
1. PR or push to `initial-development`/`main` → `ci.yml` (concurrency cancels older runs): job `windows` (`windows-2025`: fetch libmpv asset, fmt, clippy `-D warnings`, tests), job `macos` (`xcode-27`: restore or build libmpv with `macos/tools/build-deps.sh`, fmt, clippy, `cargo test` in `macos/ffi`, `brew install glslang`, generators, `swift test --skip FileAssociationTests`), job `linux` (`ubuntu-latest` with a Fedora container for GTK: build, clippy, test, core tests, fmt). Nothing is signed or packaged here.
2. PR by anyone but the repository owner → `dco.yml`: every non-merge commit needs `Signed-off-by: Name <email>`.
3. `linux.yml` (push/PR on `main` and `linux-development` touching `linux/`, `core/`, `shared/i18n|theme|build`): native job + Flatpak x86_64 build.
4. `pages.yml`: `site/**` deploys to GitHub Pages (push to `main`/`initial-development`).
5. Release (`release.yml`, push to `main` or manual dispatch; `publish` input off = dry run, artifacts kept 7 days; only a run on `main` can publish):
- `prepare`: version = `windows/Cargo.toml`; must equal core, kit, setup, macos/ffi, linux `Cargo.toml`, `macos/Info.plist` `CFBundleShortVersionString`, and the newest `<release>` in the Linux metainfo; `docs/release-notes/v<version>.md` must exist and be non-empty; if tag `v<version>` exists the run ends successfully with nothing to release.
- `build` (Windows): clippy, tests, `windows/installer/build.ps1` → `Lanterna-Setup-<version>-x64.exe` (+ SHA-256).
- `linux` matrix x86_64 (`ubuntu-latest`) and aarch64 (`ubuntu-24.04-arm`): Flatpak bundle `Lanterna-<version>-<arch>.flatpak` + `.sha256`. When secret `FLATPAK_GPG_PRIVATE_KEY` (armored, no passphrase) is set, the key is imported into a temporary `GNUPGHOME`, flatpak-builder signs the repo commit (`gpg-sign`), `Sign the bundle` rebuilds the bundle with `flatpak build-bundle --gpg-sign --gpg-keys=<public key>`, and `Check the bundle signature` fails unless the public key is embedded and `ostree gpg-verify` reports a good signature. Without the secret the bundle is unsigned.
- `build-macos`: clippy, Rust and Swift tests, `macos/build.sh release`, verifies universal binary and codesign, packs `Lanterna-<version>-macOS-universal.dmg`.
- `publish`: re-checks every artifact checksum, appends macOS and Linux install notes to the release notes, skips with a notice if a release (draft or published) `v<version>` already exists, else `gh release create v<version> ... --draft` (no tag until published), then verifies each asset's GitHub digest equals the build checksum. The owner replaces the Windows exe with the one signed on their PC and publishes the draft; the Windows updater and `site/downloads.js` ignore drafts.
6. Service builds (not Lanterna releases): `libmpv-bin-<n>` pre-release (zip with `libmpv-2.dll`, FFmpeg DLLs, `ffmpeg.exe`, `licenses/README.txt`) is downloaded by CI and release with its tag, asset name and SHA-256 pinned in the `env` block of `ci.yml` and `release.yml` (keep both equal; republish as `libmpv-bin-<n+1>` and update all three values to change libmpv). `whisper-runtime.yml`: pushing tag `whisper-runtime-<n>` builds whisper.cpp (Vulkan) for Windows x64, whisper-server and llama-server for Linux x86_64/aarch64, whisper.cpp with Metal for macOS arm64, and publishes one prerelease with `SHA256SUMS`; a PR touching the workflow or `linux/tools/build-speech-runtime.sh` builds the Linux engines only.
DATA:
- Pinned build inputs: `LIBMPV_TAG`, `LIBMPV_ASSET`, `LIBMPV_SHA256` (ci.yml, release.yml); `WHISPER_TAG`, `WHISPER_SHA`, `VULKAN_SDK_VERSION`, `VULKAN_SDK_SHA256` (whisper-runtime.yml).
- `libmpv/build-libmpv.sh` builds the LGPL libmpv for Windows from pinned source releases (MSYS2 UCRT64, `--jobs N`, `--clean`, cache `%LOCALAPPDATA%\lanterna-deps`); `libmpv/COMPONENTS.txt` lists each component with version, licence, source URL; `libmpv/README.md` is the rebuild and replace-your-own guide. They are the LGPL source offer: component list and script must match the shipped binaries.
- Issue forms and `PULL_REQUEST_TEMPLATE.md` under `.github/`.
CONTRACT:
- Release asset names (`Lanterna-Setup-<v>-x64.exe`, `...-macOS-universal.dmg`, `Lanterna-<v>-<arch>.flatpak`) are read by the Windows updater (`windows/src/updates/update.rs`, which needs the asset's `digest`) and by docs; do not rename them.
- Speech engine archives are pinned by URL, size and SHA-256 in `core/src/speech/catalog.rs`: a new `whisper-runtime-<n>` tag needs the catalog updated (see integrations/external-services).
- Core tests (`cargo test -p lanterna-core -- --test-threads=1`), DCO sign-off, one change per PR, English code and commit messages (`CONTRIBUTING.md`).
RULES:
- A merge to `main` without a version bump releases nothing, and a merge whose version already has a release (draft or published) creates no second one.
- Releases are created as drafts; nothing is public until the owner publishes the draft.
- Bump all version carriers together and add release notes in the same PR.
- Release notes are not edited by the workflow; the macOS and Linux sections are appended in `publish`.
- The macOS app is ad-hoc signed, not notarized; Windows signing is done by the owner locally (`build.ps1` signs when `LANTERNA_SIGN_PFX`/`LANTERNA_SIGN_THUMBPRINT` are set; CI builds unsigned) and Flatpak signing is optional (`FLATPAK_GPG_PRIVATE_KEY`): with a secret missing the build still succeeds, unsigned.
- Licence and notice files shipped in installers and bundles are produced by the platform builds (system/build-*); their content is out of scope here. `tools/gen-rust-notices.py` (`cargo metadata` + the licence files of the crates linked into a binary, normal dependencies only, per target) writes `THIRD-PARTY-RUST.txt` for all three packages: `windows/installer/build.ps1`, `macos/build.sh`, the Flatpak manifest (offline, vendored crates). It exits non-zero on an empty result. Release dry-run checks: `windows-notices` artifact (LICENSE, notices, licenses), `build-macos` checks `Contents/Resources/Licenses`, the Flatpak job imports the bundle and lists `LICENSE`, `THIRD-PARTY-NOTICES.txt`, `THIRD-PARTY-RUST.txt`.
- `build-macos` also builds `Lanterna-<version>-macOS-libmpv-sources.zip` with `build-deps.sh --package-sources` (pinned archives, mpv patch, script, SHA256SUMS) and publishes it next to the DMG: the source offer for the macOS LGPL libraries.
GOTCHAS:
- The Windows jobs of CI and release cannot run `core/tests/rendering.rs`, `cast_controller`, `core/tests/integration`, or `windows/setup/tests/lifecycle.rs`: run them locally before a release.
- `macos` CI skips `FileAssociationTests`.
- libmpv build on macOS is cached with `actions/cache` and saved right after the build so later failures keep it.
- The release `linux` job runs when a release is due or on manual dispatch.
CHANGE: new platform check → job in `ci.yml` (and `release.yml` if release must gate on it). New version carrier → `prepare` job check. New service asset → pinned tag/SHA in the workflows, catalog entry in core, CHANGE of the card that owns the consumer. Verify YAML with a dry-run dispatch of Release from the branch.
SEE: features/website-video, system/build-windows, system/build-macos, system/build-linux, integrations/external-services, features/windows-updates, features/windows-installer
