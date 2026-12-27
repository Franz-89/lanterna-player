# Hand-off: write the texts and the version of 1.2.0

For an agent on a Mac. It writes; everything about Windows is built, tested and measured elsewhere.

## Goal

Branch `release-1.2.0` pushed, with the version at 1.2.0 everywhere, the release notes, the site and the docs in line with the new size choice of the Convert panel, and the docs cards stamped. Nothing is released by this work.

## Limits

- Start from `origin/initial-development` (merge `7d8d0848` of PR 391, or later). Push only to `release-1.2.0`, and to this branch to tick the steps below. This branch is never merged.
- Never commit, merge or push on `main`, `master`, `develop` or `initial-development`. No force push, no branch deleted, no worktrees.
- **Do not open the pull request to `main`, do not start the Release workflow, do not make a tag or a release.** Merging to `main` starts the release. The site is published at every push to `initial-development`: that is why its texts change only on `release-1.2.0`.
- Do not test for Windows and do not write that something was tried when it was not.
- Leave alone: `docs/user-checks.md` (the Windows session is filling it in), all code in `core/src`, `windows/src`, `linux/src`, `macos/Sources`, `macos/ffi/src`, and the workflows. A bug found in the code is reported, not fixed here.
- Commits in English, signed off (`git commit -s`). No secrets, no personal details: the repository is public.

## Decisions already made

- Read first: `AGENTS.md`, `CLAUDE.md`, `docs/agent/system/release-ci.md`, `docs/agent/features/file-conversion.md`, `docs/superpowers/specs/2026-12-27-convert-size-design.md`.
- What is new since `v1.1.0` for who uses the app: the row Size in Convert (Original, 4K, 1080p, 720p, Custom from 320 to 7680), PR 389; and the size of a turned HEIC while its HDR picture comes in, PR 390. PR 391 only moves code: it is not news.
- The number is the longest side of the picture as it is seen. Nothing is made larger. Photos and videos have a choice each, and both are remembered.
- Graphics cards: only an AMD Radeon RX 6700 XT on Windows was tried by hand. NVIDIA, Intel and Apple encoders and every card on Linux are "supported but untested". Do not say more than that.
- Codec, bitrate and frame rate still cannot be chosen, and there is no cutting or joining.
- A draft of the notes is on this branch, `docs/release-notes/v1.2.0.md`. Take it with `git checkout origin/handoff-release-1.2.0 -- docs/release-notes/v1.2.0.md`, check it against `git log v1.1.0..HEAD` and the code, and improve it. The `news` line on top stays within 90 characters.

## Steps

### Version

- [x] Check that there is no tag `v1.2.0` and no branch `release-1.2.0` yet, and that `origin/main` is contained in `origin/initial-development`; then create `release-1.2.0` from `origin/initial-development`.
- [x] Set 1.2.0 as commit `bcad6f63` ("Version 1.1.0") did: `Cargo.toml` of `core`, `windows`, `windows/setup`, `windows/kit`, `linux` and `macos/ffi`, `macos/Info.plist`, and a new `<release version="1.2.0">` on top in `linux/data/io.github.franz_89.lanterna-player.metainfo.xml` with a short text for Linux users.
- [x] Update the three lock files (`Cargo.lock`, `linux/Cargo.lock`, `macos/ffi/Cargo.lock`): only the versions of the Lanterna crates change, no dependency moves. `bash tools/check-versions.sh` prints 1.2.0.

### Texts

- [x] `docs/release-notes/v1.2.0.md`, on the model of `v1.1.0.md`.
- [x] `site/formats.html`: "Full size and upright…" under Photos (about line 442), "No codec, bitrate, resolution or frame rate settings…" (about line 453), and a line that says what sizes there are.
- [x] `site/compare.html` (about line 174): "Lanterna converts files with a format and a quality only" is no longer true.
- [x] Look for other texts left behind in `site/`, `README.md`, the metainfo, `docs/*-spec.md` and `docs/vlc-comparison.md`. `docs/release-notes/v1.1.0.md` stays as it is.
- [x] `docs/agent/features/file-conversion.md`: "No panel shows it yet", said of `Summary::without_card`, looks outdated, as the panel has `BlockId::WithoutCard`. Check in the code and correct it.

### Checks and push

- [x] Stamp the cards whose files changed and run `python3 tools/agent_docs.py index` and `python3 tools/agent_docs.py check --uncovered core windows macos linux shared libmpv site video tools .github`: no errors.
- [x] Run `tools/site_news.py` as `.github/workflows/pages.yml` does, without committing what it generates unless the repository already keeps it.
- [x] Push `release-1.2.0`, tick these steps on this branch, and report: commits, what was changed, what was checked, what is in doubt.

### On the Mac only, if there is time

- [ ] In `macos/ffi`, run `cargo test --locked convert` with `LANTERNA_MPV_DLL` and `LANTERNA_TEST_FFMPEG` set to a real libmpv and `ffmpeg`. The test `a_folder_that_is_gone_is_said_once_each_time_the_panel_shows_it` most likely skips itself on CI for want of them. Report the result, and any line that begins with "skipping".

## After the hand-off, on Windows

- Read the diff, run the checks again and correct what the last tests on Windows change in the notes.
- Dry run of the Release workflow on `release-1.2.0` with "publish" off, the test of the installer and of the update from 1.1.0, then the pull request to `main`.
