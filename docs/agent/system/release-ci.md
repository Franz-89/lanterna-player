---
type: Agent Card
title: Release and CI
description: GitHub workflows (CI, DCO, Linux, release, pages, whisper-runtime), the libmpv service asset and rebuild kit, and the contribution rules that CI enforces.
tags: [ci, release, github-actions, libmpv, whisper]
status: active
source_kind: agent-written
timestamp: 2026-12-22T16:07:04+01:00
covers: [.github/workflows/ci.yml, .github/workflows/dco.yml, .github/workflows/linux.yml, .github/workflows/release.yml, .github/workflows/whisper-runtime.yml, .github/ISSUE_TEMPLATE/**, .github/PULL_REQUEST_TEMPLATE.md, libmpv/**, tools/whisper-runtime/**, tools/check-versions.sh, tools/gen-rust-notices.py, tools/test_gen_rust_notices.py, CONTRIBUTING.md]
src_hash: fcefd325c7ea
---
PURPOSE: Every PR is built and tested on the three platforms; a merge to `main` with a new version creates the GitHub release as a draft (Windows installer, macOS DMG and library sources, two signed Flatpak bundles), which the owner signs and publishes with `windows/installer/sign-release.ps1`; service builds publish the libmpv bundle and the speech engines the apps download. This card is the map of those pipelines.
ENTRY: `.github/workflows/ci.yml`, `dco.yml`, `linux.yml`, `release.yml`, `pages.yml`, `whisper-runtime.yml`; `windows/installer/sign-release.ps1`; `libmpv/build-libmpv.sh`; `CONTRIBUTING.md`
FLOW:
1. PR or push to `initial-development`/`main`/`linux-development` → `ci.yml` (concurrency cancels older runs): jobs `agent-cards`, `versions` (same version in every manifest) and `site` (the bundle the site deploy would publish has every file the pages load); job `windows` (`windows-2025`: fetch libmpv asset, fmt, clippy `-D warnings`, tests), job `macos` (`xcode-27`: restore or build libmpv with `macos/tools/build-deps.sh`, fmt, clippy, `cargo test` in `macos/ffi`, `brew install glslang`, generators, `swift test --skip FileAssociationTests`), job `linux` (`ubuntu-latest` with a Fedora container for GTK: build, clippy, test, core tests, fmt). Nothing is signed or packaged here.
2. PR by anyone but the repository owner → `dco.yml`: every non-merge commit needs `Signed-off-by: Name <email>`.
3. `linux.yml` (push/PR on `main` and `linux-development` touching `linux/`, `core/`, `shared/i18n|theme|build`): the Flatpak x86_64 build only; the native build, clippy and tests are the `linux` job of `ci.yml`.
4. `pages.yml`: deploys `site/` to GitHub Pages (push to `main`/`initial-development`) with, under `/flatpak`, the signed Flatpak repository rebuilt from the latest published release; a published release triggers it too (features/website-video).
5. Release (`release.yml`, push to `main` or manual dispatch; `publish` input off = dry run, artifacts kept 7 days; only a run on `main` can publish):
- `prepare`: version = `windows/Cargo.toml`; `tools/check-versions.sh` (also the `versions` job of `ci.yml`, so a forgotten bump fails the pull request) requires core, kit, setup, macos/ffi, linux `Cargo.toml`, `macos/Info.plist` `CFBundleShortVersionString` and the newest `<release>` in the Linux metainfo to equal it; `docs/release-notes/v<version>.md` must exist and be non-empty; if tag `v<version>` exists the run ends successfully with nothing to release.
- `build` (Windows): clippy, tests, `windows/installer/build.ps1` → `Lanterna-Setup-<version>-x64.exe` (+ SHA-256).
- `linux` matrix x86_64 (`ubuntu-latest`) and aarch64 (`ubuntu-24.04-arm`): imports `FLATPAK_GPG_PRIVATE_KEY` and checks its fingerprint is `FLATPAK_GPG_FPR`, builds on Flatpak branch `stable` with GPG-signed commits, makes the signed bundle `Lanterna-<version>-<arch>.flatpak` with `build-bundle --repo-url $FLATPAK_REPO_URL --gpg-keys linux/flatpak/lanterna-repo.gpg` (so installs update from the repository), checks the licence files in it, writes `.sha256`.
- `build-macos`: clippy, Rust and Swift tests, `macos/build.sh release`, verifies universal binary and codesign, packs `Lanterna-<version>-macOS-universal.dmg`.
- `publish`: re-checks every artifact checksum, appends macOS and Linux install notes to the release notes, creates tag `v<version>` on the merge commit through the API, `gh release create v<version> --verify-tag --draft` (installer, DMG, sources zip, bundles), verifies each asset's GitHub digest equals the build checksum, and writes the sign-and-publish command in the run summary.
- Then, on the owner's PC with SimplySign Desktop connected: `sign-release.ps1 <version>` rebuilds the installer from the tag, signs it, replaces the draft's asset and publishes the release as latest (features/windows-installer); the `release: published` event runs `pages.yml`.
6. Service builds (not Lanterna releases): `libmpv-bin-<n>` pre-release (zip with `libmpv-2.dll`, FFmpeg DLLs, `ffmpeg.exe`, `licenses/README.txt`) is downloaded by CI and release with its tag, asset name and SHA-256 pinned in the `env` block of `ci.yml` and `release.yml` (keep both equal; republish as `libmpv-bin-<n+1>` and update all three values to change libmpv). Each one has a matching `libmpv-sources-<n>` pre-release: one zip with the unmodified source archives of the pins, the `build-libmpv.sh` that produced the binaries, `COMPONENTS.txt`, `README-SOURCES.txt` and `SOURCES.txt` (name and SHA-256), plus `SHA256SUMS.txt`. `whisper-runtime.yml`: pushing tag `whisper-runtime-<n>` builds whisper.cpp (Vulkan) for Windows x64, whisper-server and llama-server for Linux x86_64/aarch64, whisper.cpp with Metal for macOS arm64, and publishes one prerelease with `SHA256SUMS`; a PR touching the workflow or `linux/tools/build-speech-runtime.sh` builds the Linux engines only.
DATA:
- Pinned build inputs: `LIBMPV_TAG`, `LIBMPV_ASSET`, `LIBMPV_SHA256` (ci.yml, release.yml); `WHISPER_TAG`, `WHISPER_SHA`, `VULKAN_SDK_VERSION`, `VULKAN_SDK_SHA256` (whisper-runtime.yml).
- `libmpv/build-libmpv.sh` builds the LGPL libmpv for Windows from pinned source releases (MSYS2 UCRT64, `--jobs N`, `--clean`, cache `%LOCALAPPDATA%\lanterna-deps`); FFmpeg uses SChannel for HTTPS, static libxml2 for DASH and the S/PDIF muxer for bitstream framing. `libmpv/COMPONENTS.txt` lists each component with version, licence, source URL; `libmpv/README.md` is the rebuild and replace-your-own guide. They are the LGPL source offer: component list and script must match the shipped binaries.
- `ffmpeg.exe` uses `pipe:1` for casting media and extracting subtitles for casting and speech. The build omits `subfile` because local playback uses no byte-range input protocol.
- Issue forms and `PULL_REQUEST_TEMPLATE.md` under `.github/`.
CONTRACT:
- Release asset names (`Lanterna-Setup-<v>-x64.exe`, `...-macOS-universal.dmg`, `Lanterna-<v>-<arch>.flatpak`) are read by the Windows updater (`windows/src/updates/update.rs`, which needs the asset's `digest`), `sign-release.ps1`, `pages.yml` (`*.flatpak`), the site's `downloads.js` regexes and docs; do not rename them.
- Secret `FLATPAK_GPG_PRIVATE_KEY` (Flatpak signing key, fingerprint pinned in `FLATPAK_GPG_FPR` of `release.yml` and `pages.yml`); the job fails when it is missing or is another key.
- The `github-pages` environment allows deployments from the `main` and `initial-development` branches and from tags `v*` (the `release: published` run is on the tag); without the tag rule the deploy job is rejected.
- Speech engine archives are pinned by URL, size and SHA-256 in `core/src/speech/catalog.rs`: a new `whisper-runtime-<n>` tag needs the catalog updated (see integrations/external-services).
- Core tests (`cargo test -p lanterna-core -- --test-threads=1`), DCO sign-off, one change per PR, English code and commit messages (`CONTRIBUTING.md`).
RULES:
- Every cargo call in CI, release and build scripts passes `--locked`: the root, `linux/` and `macos/ffi` have three separate lockfiles, and a build must use exactly the committed versions. A manifest change needs its lockfile committed.
- Generated Rust notices include the `alass-core` copyright and GPL grant from its source header and the nested libfvad licence, patent grant and authors from `webrtc-vad`.
- The Windows ffmpeg service build enables the raw signed 16-bit PCM muxer for subtitle sync. Existing bundles can pipe the same PCM with WAVE framing.
- A merge to `main` without a version bump releases nothing.
- Bump all version carriers together and write versioned release notes in `docs/release-notes/vX.Y.Z.md` when preparing a release.
- Release notes are not edited by the workflow; the macOS and Linux sections are appended in `publish`.
- The macOS app is ad-hoc signed, not notarized. The runner never signs Windows files: the Certum cloud certificate needs the owner's one-time code, so only `sign-release.ps1` signs and publishes.
- A draft is invisible to users, the Windows updater and the site; only publishing makes a release live.
- Licence and notice files shipped in installers and bundles are produced by the platform builds (system/build-*); their content is out of scope here. `tools/gen-rust-notices.py` (`cargo metadata` + the licence files of the crates linked into a binary, normal dependencies only, per target) writes `THIRD-PARTY-RUST.txt` for all three packages: `windows/installer/build.ps1`, `macos/build.sh`, the Flatpak manifest (offline, vendored crates). It exits non-zero on an empty result. Release dry-run checks: `windows-notices` artifact (LICENSE, notices, licenses), `build-macos` checks `Contents/Resources/Licenses`, the Flatpak job imports the bundle and lists `LICENSE`, `THIRD-PARTY-NOTICES.txt`, `THIRD-PARTY-RUST.txt`.
- `build-macos` also builds `Lanterna-<version>-macOS-libmpv-sources.zip` with `build-deps.sh --package-sources` (pinned archives, mpv patch, script, SHA256SUMS) and publishes it next to the DMG: the source offer for the macOS LGPL libraries.
GOTCHAS:
- Run `build-libmpv.sh` in a real UCRT64 console window: from a redirected non-interactive shell `windres` cannot start the preprocessor ("can't popen ... Bad file descriptor") on the libxml2, FFmpeg and mpv resource files.
- After a run that failed while collecting the output, delete `out/libmpv-2.dll` in the cache before running again: the collect step only runs when a package was rebuilt or the DLL is missing.
- The Windows jobs of CI and release cannot run `core/tests/rendering.rs`, `cast_controller`, `core/tests/integration`, or `windows/setup/tests/lifecycle.rs`: run them locally before a release.
- `macos` CI skips `FileAssociationTests`.
- libmpv build on macOS is cached with `actions/cache` and saved right after the build so later failures keep it.
- The release `linux` job runs when a release is due or on manual dispatch; a dispatch with `publish` off (or from a branch other than `main`) never tags or creates a release.
- A draft does not create its tag, so `publish` makes the tag first; if `gh release create` then fails the tag stays: delete it and re-run the job.
- The Flatpak branch `stable` is an OSTree branch inside the bundles and the repository, not a git branch.
CHANGE: new platform check → job in `ci.yml` (and `release.yml` if release must gate on it). New version carrier → `prepare` job check. New service asset → pinned tag/SHA in the workflows, catalog entry in core, CHANGE of the card that owns the consumer. Verify YAML with a dry-run dispatch of Release from the branch.
SEE: features/website-video, system/build-windows, system/build-macos, system/build-linux, integrations/external-services, features/windows-updates, features/windows-installer
