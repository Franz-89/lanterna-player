# Lanterna repo root inventory (read-only)

Snapshot: `/private/tmp/claude-501/s/453998342241/scratchpad/snap` (HEAD `40ddbf7`, clean tree, 2211 tracked files).
Sizes are exact byte sums of tracked files (`git ls-files` + `stat`), in MB (1 MB = 1048576 B).
Scratch data: `/private/tmp/claude-501/s/453998342241/scratchpad/inv/sha256.txt`, `objs.txt`, `top_blobs.txt`.

---

## 1. Top-level entries

Reference column: where a build, CI or manifest file names the entry (`file:line`). "Doc only" means only prose docs mention it.

| Entry | Files | MB | What it is | Referenced by build/CI/manifests |
|---|---|---|---|---|
| `.github/` | 9 | 0.04 | GitHub config: 5 workflows, issue and PR templates | (CI itself) |
| `core/` | 63 | 1.24 | `lanterna-core` Rust library: libmpv player, cast/DLNA, speech, Insta360 | `Cargo.toml:2` (workspace member); `linux/Cargo.toml:16`, `macos/ffi/Cargo.toml:25` (path deps); `.github/workflows/linux.yml:6,9,45`; `release.yml:195` (`cargo test -p lanterna-core`) |
| `docs/` | 16 | 0.48 | Specs (core, per-platform), release notes `release-notes/v*.md`, plans, design specs | `release.yml:112,511` (release notes file); `linux/flatpak/...yml:91` (comment) |
| `installer/` | 5 | 0.04 | Windows installer: `build.ps1`, `test-install.ps1`, README, third-party notices | `release.yml:203-204` (`powershell -File installer\build.ps1`), `release.yml:219` (artifact path) |
| `libmpv/` | 3 | 0.05 | LGPL libmpv rebuild kit for users (Windows): `build-libmpv.sh`, `COMPONENTS.txt`, README | No path reference from any workflow or script. `libmpv/build-libmpv.sh` is byte-identical to `windows/tools/build-libmpv.sh`. The live reference is `installer/build.ps1:30` (points at `windows\tools\build-libmpv.sh`). `release.yml:35-36` is a comment only. |
| `linux/` | 107 | 2.05 | Linux app: GTK 4 / libadwaita Rust crate (own workspace, not a root member), Flatpak manifest, data, i18n, VM tools | `.github/workflows/linux.yml:6,9,44-47,93`; `release.yml:223-289` (Flatpak job); `release.yml:59,61` (version check) |
| `macos/` | 162 | 2.59 | macOS app: Swift package (`Sources/`, `Tests/`), Rust FFI crate `ffi/`, `build.sh`, `i18n/`, `tools/` | `.github/workflows/release.yml:290-432` (build-macos job), `release.yml:94-108` (version check); `whisper-runtime.yml:192` (`macos/tools/build-speech-runtime.sh`) |
| `prototypes/` | 39 | 0.13 | Throwaway experiments: `macos-video/` (Swift), `win32-rs/` (Rust), `winui3-cs/` (C#) | `Cargo.toml:3` (`exclude`); `windows/tools/bench.ps1:5` (benchmark target); `linux/flatpak/io.github.franz_89.Lanterna.yml:339` (skip list). Not in CI. Prose: `README.md:37`, `docs/windows-app-spec.md:3,135`. |
| `setup/` | 24 | 0.30 | `lanterna-setup` Rust crate: installer, uninstaller, pack tool, Windows UI | `Cargo.toml:2` (workspace member); `release.yml:86` (version check), `release.yml:193` (`cargo test -p lanterna-setup`); `installer/build.ps1:1` (comment) |
| `site/` | 1624 | 48.51 | Static website (GitHub Pages): `index.html`, `lanterna.css/js`, `assets/` (1601 files), `media/` (6 files, two MP4s), `.taste-skill/` (8 JSON tool-state files) | `.github/workflows/pages.yml:6` (trigger), `pages.yml:26` (`path: site`); `video/package.json:9-10` (renders into `../site/media`); `TRADEMARK.md:18` (icon path); `installer/README.md:71` (download fallback in `site/index.html`) |
| `tools/` | 4 | 0.02 | `make-samples.sh` (writes git-ignored `samples/`), `inject-insta360.py`, `inject-spherical.py` (called by make-samples), `whisper-runtime/README.md` (lone README) | `README.md:51` (`bash tools/make-samples.sh`); `make-samples.sh` calls the two `inject-*.py`. Not run by CI. `tools/whisper-runtime/` is not referenced by path anywhere. The `python3 tools/gen-strings.py` lines in release.yml/build.sh refer to `macos/tools/`, not this folder. |
| `video/` | 28 | 3.49 | Remotion (React/TypeScript) project that renders the site tour video; `public/` holds `music.mp3` and 5 stills | `video/package.json:9-10` (output to `../site/media/tour-*.mp4`); `README.md:39`. Not in CI. |
| `windows/` | 96 | 1.51 | Windows app: Rust crate `lanterna` (`src/` 62 files), 28 PowerShell scripts in `tools/`, `assets/`, manifest, `.rc` | `Cargo.toml:2` (workspace member); `release.yml:57,80-96` (version check), `release.yml:168-204` (Windows job); `windows/tools/build-libmpv.sh` referenced by `installer/build.ps1:30` |
| `windows-kit/` | 23 | 0.30 | `lanterna-kit` Rust crate: shared Windows drawing, animation, controls, and 10 interface-language files `i18n/*.toml` | `Cargo.toml:2`; `windows/Cargo.toml:15,74`; `setup/Cargo.toml:22`; `linux/build.rs:41` (reads `../windows-kit/i18n`); `macos/build.sh:36`; `macos/ffi/src/strings.rs:98`; `linux.yml:6,9` (path filter); `release.yml:86` |
| `(root files)` | 8 | 0.07 | see below | see below |

Root files:

| File | Bytes | Role | Referenced |
|---|---|---|---|
| `Cargo.toml` | 184 | Workspace: members `core`, `windows`, `windows-kit`, `setup`; excludes `prototypes` | Used by `cargo` in Windows CI (`release.yml:176,191-195`) |
| `Cargo.lock` | 18231 | Workspace lockfile | `release.yml:168` (`hashFiles('Cargo.lock')`) |
| `README.md` | 12724 | Project overview; table of folders at lines 33-40 | Doc only |
| `CONTRIBUTING.md` | 1328 | Contribution rules (DCO) | Doc only; `dco.yml` enforces the sign-off |
| `LICENSE` | 35475 | GPL text | Doc only |
| `TRADEMARK.md` | 1122 | Trademark rules | Doc only; names `site/lanterna.ico` and `windows/assets/lanterna.ico` (line 18) |
| `.gitignore` | 270 | Ignores `/samples/`, `target/`, `site/shots/`, `docs/brief/` etc. | Git only |
| `.gitattributes` | 17 | Line-ending rule | Git only |

Observations:
- `samples/` is not a tracked folder. It is generated by `tools/make-samples.sh` and git-ignored (`.gitignore:2`).
- `linux/` and `macos/` are not root workspace members; they build with their own `Cargo.lock` (`linux.yml:45`, `release.yml:328`).

---

## 2. Workflows (`.github/workflows/`)

| Workflow | Triggers | Jobs and runner | What it does / paths it touches |
|---|---|---|---|
| `dco.yml` (34 lines) | `pull_request` (all branches) | `signoff` on `ubuntu-latest`, skipped when the PR author is the repo owner | Checks `Signed-off-by` trailers. No build. |
| `linux.yml` (98 lines) | `push` and `pull_request` on branches `main`, `linux-development`, with paths `linux/**`, `core/**`, `windows-kit/i18n/**`; plus `workflow_dispatch` | `native` (Fedora container on `ubuntu-latest`): build, clippy `-D warnings`, `cargo test` for linux, `cargo test -p lanterna-core` (playback tests skip without libmpv), `cargo fmt --check`. `flatpak` (`ubuntu-latest`, Flathub GNOME 51 image): builds the Flatpak bundle. | `linux/Cargo.lock`, `core/Cargo.toml`, `linux/flatpak/io.github.franz_89.Lanterna.yml` (line 93) |
| `pages.yml` (36 lines) | `push` on `main`, `initial-development` with paths `site/**`; `workflow_dispatch` | `build` uploads `site/` (line 26); `deploy` publishes to GitHub Pages. No PR trigger. | `site/**` only |
| `whisper-runtime.yml` (203 lines) | `push` tags `whisper-runtime-*`; `pull_request` with paths `.github/workflows/whisper-runtime.yml` and `linux/tools/build-speech-runtime.sh` | `windows` (`windows-2025`, `if: push` only): builds whisper and llama servers with Vulkan. `linux` (matrix x86_64 and aarch64 on Ubuntu 24.04, runs on PR when paths match). `release` (`if: push`, publishes prerelease). `build-macos` (`macos-15`, runs on PR when paths match, `macos/tools/build-speech-runtime.sh`). | `linux/tools/build-speech-runtime.sh` (lines 16, 140, 143), `macos/tools/build-speech-runtime.sh` (line 192) |
| `release.yml` (554 lines) | `push` on `main`; `workflow_dispatch` (dry run from any branch, `publish` off by default) | `prepare` (`ubuntu-latest`): checks that the four Cargo.toml versions, `macos/Info.plist` and the release notes agree; decides `release`. `build` (`windows-2025`, only when a release is due or on dispatch): downloads libmpv/FFmpeg, clippy `--workspace`, tests (`release.yml:191-196`), builds the installer (line 203). `linux` (matrix x86_64 and aarch64, Flatpak, only when a release is due). `build-macos` (`xcode-27` runner, only when a release is due): builds libmpv and FFmpeg from source, clippy and `cargo test` in `macos/ffi`, `swift test` (skips `FileAssociationTests`), builds the universal app, makes the DMG. `publish` (`ubuntu-latest`, push or dispatch with `publish`): creates GitHub release `v<version>`. | `windows/**`, `macos/**`, `linux/**`, `core/`, `setup/`, `windows-kit/`, `installer/`, `docs/release-notes/` |

### Is there a job that builds and tests Windows, macOS and Linux on every pull request?

**No.** Summary of what runs on a pull request:

- `dco.yml`: all PRs, no build.
- `linux.yml`: PRs targeting `main` or `linux-development`, only when `linux/`, `core/` or `windows-kit/i18n/` change. Builds and tests Linux (native and Flatpak).
- `whisper-runtime.yml`: only when its own workflow file or `linux/tools/build-speech-runtime.sh` changes. Builds the speech runtime on Linux and macOS, with no tests.

**Missing:**

1. **Windows**: no test or build on any PR. `release.yml` `build` job only runs on push to `main` with a version bump, or on manual dispatch. The `windows` job in `whisper-runtime.yml` is `if: push`.
2. **macOS**: no build, clippy, `cargo test` or `swift test` on any PR. `release.yml` `build-macos` only runs on a release or dispatch.
3. **Merges to `main` without a version bump**: the Windows and macOS jobs are skipped (`release.yml:130,226,292`), so nothing tests those platforms.
4. **Other branches**: `linux.yml` targets only `main` and `linux-development`. `pages.yml` targets `initial-development`. The Windows and macOS code has no CI on any non-`main` branch.
5. **Windows tests are partial even on release**: `release.yml:181-186` excludes `rendering.rs`, `cast_controller.rs` and `integration.rs`. The macOS `swift test` skips `FileAssociationTests`.

---

## 3. Duplicated assets (identical SHA-256, across top-level folders)

44 groups of identical files in total. 41 of them are inside `site/` only (mostly `site/assets/icons/demo/*.svg` vs `site/assets/ui/icons/*.svg`, and a few `site/assets/icons/*.svg` vs `site/assets/icons/demo/*.svg`, plus `site/assets/scenes/_demo/` vs `site/assets/objects/photo-kit/photos/` and similar). Those are not cross-platform.

**Cross-top-level-folder groups (the only ones that span platforms):**

| SHA-256 (prefix) | Files |
|---|---|
| `4728b31372` | `linux/src/speech/coord.rs` = `macos/ffi/src/speech/coord.rs` |
| `ec8afdec53` | `libmpv/build-libmpv.sh` = `windows/tools/build-libmpv.sh` |
| `fa66592a3c` | `site/lanterna.ico` = `windows/assets/lanterna.ico` |

Not byte-identical, so not in the groups above: the Linux icons in `linux/data/icons/` (8 files), `macos/Assets/Lanterna.icns` and `windows/assets/` are separate assets. Images, i18n files and data are not identical across platforms. Only the three groups above are byte-identical.

---

## 4. Translation sources per platform

| Platform | Path | Format | Keys per language file | Languages | Notes |
|---|---|---|---|---|---|
| Shared (Windows and Linux, and read by macOS) | `windows-kit/i18n/*.toml` | TOML, flat `key = "value"` | **445** (identical key set in all 10 files) | de, en, es, fr, it, ja, ko, pt-BR, ru, zh-Hans | Read by `linux/build.rs:41`, `macos/build.sh:36`, `macos/ffi/src/strings.rs:98`, `windows-kit/src/strings.rs` |
| macOS-only | `macos/i18n/*.toml` | TOML, flat | **49** (identical key set in all 10 files) | same 10 | Line 2 of each file: "same key as in windows-kit/i18n, no prefix". Includes **8 keys that also exist in `windows-kit/i18n`** (Mac versions of shared texts, intentional overrides). `it.toml` has 69 lines vs 67 for the others, same key count. Generated into Swift by `macos/tools/gen-strings.py` (`Strings.swift`). |
| Linux-only | `linux/i18n/*.toml` | TOML, flat | **7** (identical key set in all 10 files) | same 10 | Header: "Texts that exist only in the Linux app". Zero key overlap with `windows-kit/i18n` or `macos/i18n`. Merged with the shared set by `linux/build.rs`. |
| Windows | none in its own folder | uses `windows-kit/i18n` | - | - | Windows has no language files of its own. |

**Same keys in several platforms:** the 445 shared keys are used by Windows and Linux (and by macOS through the FFI). macOS redefines 8 of them in `macos/i18n`, so those 8 texts exist in two places. Key definitions across the three folders: 445 + 49 + 7 = 501, with 8 defined twice.

---

## 5. Largest 15 blobs in git history

Method: `git rev-list --objects --all | git cat-file --batch-check`, sorted by size. 5238 blob objects in total. Every one of the 15 blobs below still exists in HEAD (checked by blob hash against `git ls-tree -r HEAD`).

| # | Blob (short) | Size MB | Path (as last seen) | In HEAD |
|---|---|---|---|---|
| 1 | `2b906695f1` | 10.45 | `site/media/tour-1080.mp4` | yes |
| 2 | `0de7b2036d` | 4.37 | `site/media/tour-720.mp4` | yes |
| 3 | `ee6713bb15` | 1.13 | `macos/Assets/Lanterna.icns` | yes |
| 4 | `6eba3bbbce` | 0.96 | `video/public/music.mp3` | yes |
| 5 | `c6474bfe60` | 0.83 | `site/assets/scenes/_demo/photo-c391.jpg` | yes |
| 6 | `e3f59f01be` | 0.74 | `site/assets/photos/img/m37164269-2400.webp` | yes |
| 7 | `d3bb6bc0db` | 0.65 | `site/assets/scenes/_demo/photo-c393.jpg` | yes |
| 8 | `dfab1ca61a` | 0.64 | `site/assets/photos/img/m44931831-2400.webp` | yes |
| 9 | `5a67cf0c32` | 0.61 | `video/public/stills/05-ocean.jpg` | yes |
| 10 | `012b4185f5` | 0.60 | `video/public/stills/03-lighthouse.jpg` | yes |
| 11 | `1ae354d918` | 0.52 | `site/assets/photos/img/m155271467-2400.webp` | yes |
| 12 | `f10428af82` | 0.50 | `site/assets/layout/img/photo-d540.jpg` | yes |
| 13 | `f0f4f93ca5` | 0.49 | `site/assets/layout/img/photo-d534.jpg` | yes |
| 14 | `75ad3e1d67` | 0.48 | `site/assets/photos/img/m33603558-2400.webp` | yes |
| 15 | `885f76fcab` | 0.47 | `site/assets/moments/_demo/photo-640.jpg` | yes |

Note: the two MP4s (14.8 MB together) are the tour videos rendered by `video/` into `site/media/`. They are the main source of history weight. They are tracked in git, not in LFS (`.gitattributes` has only 17 bytes).

---

## 6. `prototypes/`, `samples/`, `video/`, `site/`, `tools/`, `libmpv/`

| Entry | Status | Evidence |
|---|---|---|
| `prototypes/` | **Still referenced, but marked as throwaway.** Not built by CI. | `README.md:37` ("Throwaway experiments"). `Cargo.toml:3` excludes it. `windows/tools/bench.ps1:5` benchmarks `prototypes/win32-rs` as a comparison target. `linux/flatpak/...yml:339` skips it from the source tree. `docs/windows-app-spec.md:3,135` and `docs/plans/lanterna-plan.md` cite it as the validated reference for the Windows design. `prototypes/macos-video/tools/measure.sh` and `win32-rs/tools/*.ps1` are not run by any workflow. Candidate for removal once the Windows design is final, but it is cited by the Windows spec and by `bench.ps1`. |
| `samples/` | **Not in the repo.** Generated locally by `tools/make-samples.sh`, git-ignored. | `.gitignore:2`; `README.md:51`; `linux/tools/vm/vm.sh:35`; many test and doc comments (`core/tests/*.rs`, `docs/*-spec.md`). |
| `video/` | **Still in use as the source of the site tour video**, but not in CI. | Rendered output is tracked in `site/media/` (`tour-1080.mp4`, `tour-720.mp4`, `tour-poster.jpg`, `tour.en.vtt`). `video/package.json:9-10` writes there. `README.md:39`. `video/public/music.mp3` and stills are in git history top 15. Nothing in `.github/` references it. |
| `site/` | **Active.** Deployed by `pages.yml`. | `pages.yml:6,26`. `TRADEMARK.md:18`. `installer/README.md:71`. `video/package.json` renders into it. Note: `site/.taste-skill/` (8 JSON files: `gate.json`, `history.json`, `build.done.json`, ...) is tool state committed to git, although `.gitignore` already ignores `site/.taste-skill/chrome-*/`. Probably should not be tracked. |
| `tools/` | **Partly obsolete.** `make-samples.sh` and its two `inject-*.py` helpers are in use (documented in `README.md:51`). `tools/whisper-runtime/README.md` is referenced by no path. | Nothing in `.github/` calls `tools/`. The Windows-side generator is `macos/tools/gen-strings.py` (a different folder). |
| `libmpv/` | **Duplicated.** The build script is byte-identical to `windows/tools/build-libmpv.sh`. The live reference is `installer/build.ps1:30`, which names the `windows\tools` copy. | `libmpv/README.md` says it is the rebuild kit for users. No workflow or script names `libmpv/`. Either the kit or the Windows copy is redundant, not both. |

---

## Key findings (short)

1. **No PR-level Windows or macOS CI.** Only Linux (and DCO) run on PRs. Windows and macOS build and test only on release, so a merge to `main` without a version bump is untested on those platforms.
2. **Three byte-identical cross-folder pairs**: `linux/src/speech/coord.rs` = `macos/ffi/src/speech/coord.rs`; `libmpv/build-libmpv.sh` = `windows/tools/build-libmpv.sh`; `site/lanterna.ico` = `windows/assets/lanterna.ico`. Everything else that repeats is inside `site/`.
3. **Translations**: 445 shared keys (`windows-kit/i18n`), 49 macOS-only (8 override shared keys), 7 Linux-only, all 10 languages with identical key sets per folder.
4. **Git history weight**: the two site tour MP4s (10.45 MB and 4.37 MB) are the top two blobs and are still in HEAD. No LFS.
5. **Likely obsolete or cleanup candidates**: `prototypes/` (cited by `bench.ps1` and the Windows spec), `libmpv/` (duplicate of `windows/tools/build-libmpv.sh`), `site/.taste-skill/` (tool state tracked in git), `tools/whisper-runtime/` (no path references).
