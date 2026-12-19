# General review of Lanterna

Review in four passes, each divided by section: **core** (shared Rust), **shared** (resources shared across all platforms), **Windows**, **macOS**, **Linux**.

- Phase 1 reorganizes files without changing logic; phase 2 removes duplicates; phase 3 looks for bugs and real problems; phase 4 writes the `docs/agent/` cards.
- Decisions made (2026-12-19):
  - root folders: `core/`, `shared/`, `windows/`, `macos/`, `linux/`; `windows-kit/`, `setup/` and `installer/` go inside `windows/`;
  - each platform uses the same subfolders and module names for the same functionality (Swift on Mac, Rust on Windows and Linux, but the map is the same);
  - reorganization starts only after the branches are aligned in `initial-development` and feature development is frozen;
  - after removing duplicates within each section, a cross-platform pass moves repeated non-UI logic into core;
  - additional checks included: security and licenses, cross-platform parity, CI/test/lint, repo hygiene.
- Working rules:
  - one PR per step (skill `plan-step-prs`) targeting `initial-development`: Claude opens, reviews and merges the PR (merge commit), then moves to the next step without waiting; it asks the user only for what it cannot do on its own;
  - phases 1 and 2: no behavior changes; use `git mv` for moves to preserve history; close each step with green builds and tests and a smoke test of the affected platform;
  - verify Windows in CI (Windows runner) or on the Windows PC; Linux in the UTM VM or in CI; macOS locally;
  - file size: consider splitting files over ~600 lines, deciding based on cohesion rather than a fixed threshold;
  - assign broad reading, searches and reports to subagents (Codex/Sonnet/Haiku according to global rules); Sonnet or the main model makes file changes.

## Phase 0 — Preparation

- [x] Bring `linux-development` and `macos-development` into `initial-development` and verify that the three branches are aligned
- [x] Feature freeze: not needed, the review ran alone on `initial-development`
- [x] CI on PRs for all three platforms: build + test for core, Windows, macOS (Swift + `macos/ffi`) and Linux
- [x] Baseline snapshot: green builds and tests on all platforms, test count per section, smoke test checklist per platform (open video, play/pause, seek, tracks, settings, 360°, PiP, cast, close and reopen)

## Phase 1 — File organization

### 1.1 Map and target tree

- [x] Inventory: for each feature, the files that implement it in core, Windows, macOS and Linux (e.g. settings, bottom bar, menus, input/shortcuts, 360°, PiP, cast, SMTC/MPRIS/Now Playing media session, updates, UIA/AT-SPI/AX accessibility, strings, theme)
- [x] Canonical folder and module names shared across the three platforms, and list of files to split
- [x] Complete target tree (core, shared, each platform) written in `docs/plans/review/structure.md`

### 1.2 Repo root, workspace and hygiene

- [x] Move `windows-kit/`, `setup/` and `installer/` inside `windows/`; create `shared/`
- [x] Cargo workspace: decide whether `linux/` and `macos/ffi` join the workspace, update paths in CI, `release.yml`, build scripts and Flatpak
- [x] Hygiene: decide what to do with `prototypes/`, `samples/`, `video/`, `site/` (~1600 assets), `tools/`, `libmpv/`; large binaries in git history; `.gitignore`
- Cargo workspace decision: `linux/` and `macos/ffi` remain outside the root workspace because they have their own `Cargo.lock` and adding them would change dependency resolution; paths (CI, `release.yml`, build scripts, Flatpak) were updated in #148.
- Hygiene: `prototypes/` was removed in #148; `samples/` (test media, ignored by git), `video/` (promotional video project), `site/`, `tools/` and `libmpv/` remain where they are; large binaries remain in git history because rewriting it would require a force push.

### 1.3 Core

- [x] Reorganize `core/` by feature and split large files (`player.rs`, `cast/transcode.rs`, `projection.rs`, `mpv.rs`, `cast/http.rs`, `cast/controller.rs`)
- [x] Reorganize `core/tests` and `core/examples` consistently (done in phase 2.1)

### 1.4 Shared

- [x] Move `windows-kit/i18n` to `shared/i18n` (all three apps read it) and update the readers without changing formats

### 1.5 Windows

- [x] Apply the tree to `windows/` and split large files (`app.rs`, `cast.rs`, `update.rs`, `ui/settings_panel.rs`, `window.rs`, `ui/mod.rs`, `ui/bottom_bar.rs`, `uia.rs`, `setup/src/ui/window.rs`, `setup/src/lib.rs`)

### 1.6 macOS

- [x] Apply the tree to `macos/Sources`, `macos/Tests` and `macos/ffi` (currently almost everything is flat in `Sources/Lanterna/`)

### 1.7 Linux

- [x] Apply the tree to `linux/src` and split large files (`ui/mod.rs`, `ui/a11y.rs`, `window.rs`, `mpris.rs`, `video/dmabuf.rs`, `ui/settings.rs`, `controller.rs`)

### 1.8 Close phase 1

- [x] Final comparison: same structure across the three platforms, with justified exceptions (platform-specific features)
- [x] Update paths in README, CONTRIBUTING and `docs/*-spec.md`

## Phase 2 — Duplicate code

- Each step: report duplicates (functions, types, constants, scripts), then consolidate them in the same PR; no behavior changes.

### 2.1 Core

- [x] Duplicates within `core/`

### 2.2 Windows

- [x] Duplicates within `windows/` (app, kit, setup, installer, PowerShell scripts)

### 2.3 macOS

- [x] Duplicates within `macos/` (Swift and `macos/ffi`)

### 2.4 Linux

- [x] Duplicates within `linux/` (Rust, scripts, Flatpak)

### 2.5 Cross-platform

- [x] List non-UI logic repeated in two or three platforms (time formatting, menu rules, PiP geometry, window state, system language…) and move it into core where appropriate, also exposing it to Mac via FFI
- [x] Single source for translations (currently `windows-kit/i18n`, `linux/i18n`, `Strings.swift`) and theme colors/dimensions in `shared/`, read or generated for each platform

## Phase 3 — Code review

- Each step produces a report of issues (severity, file:line, scenario); fixes go into separate PRs with a test that reproduces the issue.

### 3.1 Preparation

- [x] Parity matrix: each feature × Windows/macOS/Linux, showing what is missing or behaves differently; identical translation keys everywhere
- [x] Lint in CI: clippy and rustfmt are checked in CI and Rust warnings are errors; swift-format not adopted (17,445 findings with the default style, it would bury the review fixes); Swift warnings stay warnings (the remaining ones are OpenGL deprecations inherent to the GL renderer)
- [x] List of features to review one by one, by section, from the phase 1 map

### 3.2 Core

- [x] Review by feature: player and mpv, projection/360°, cast (plan, transcoding, HTTP, controller), settings, the rest from the list
- [x] `unsafe` blocks and core ↔ Swift FFI boundary (memory, threads, errors)

### 3.3 Windows

- [x] Review by feature from the list (window and wndproc, UI, input, menus, cast and firewall, SMTC, taskbar, UIA, updates, setup and installer)

### 3.4 macOS

- [x] Review by feature from the list (window, video and HDR, controls, menus, input, 360°, PiP, Now Playing, startup)

### 3.5 Linux

- [x] Review by feature from the list (window, video and dmabuf/GL, UI, input, menus, 360°, MPRIS, portals, inhibition, a11y, Flatpak)

### 3.6 Security and licenses

- [x] Cast HTTP server on the LAN: listen address, file access (path traversal), who can connect
- [x] Windows updates: HTTPS and hash verification checked, downgrade, unregistered copies and failed installs fixed; signing waits for the owner's key or certificate
- [x] Dependencies: `cargo audit` / `cargo deny`, unused or outdated dependencies
- [x] Licenses: libmpv/FFmpeg (LGPL) and third parties in installer, DMG and Flatpak (notices, sources, linking)

### 3.7 Tests

- [x] Missing tests for bugs found: a regression test with each fix (no coverage measurement tool added)

### 3.8 Fixes

- [x] Triage reports (what to fix, in what order); the user is asked only for product decisions
- [x] Fixes, one per PR or per coherent group

## Phase 4 — `docs/agent/` documentation

- Same format as the Sapiens cards (purpose, entry points, flow, data, contracts, rules, pitfalls, change recipe), adapted to Lanterna.

- [x] Index and architecture cards (sections, how Mac uses core via FFI, build and release per platform)
- [x] One card per feature, with core/Windows/macOS/Linux parts in the same card
- [x] Cards for platform-specific features (Windows installer and updates, DMG, Flatpak)
- [x] Parity matrix card, also useful for the site
- [x] Decide the relationship between cards and `docs/*-spec.md` (what stays in the specs, what moves to the cards)
- [x] Lanterna `AGENTS.md` / `CLAUDE.md` files that point to the cards, with a rule to update them with every code change

## Phase 5 — Site update

- The site (`site/`) describes all features and offers the latest Windows, macOS and Linux releases. It must be comprehensive and provide detailed explanations, especially of what VLC does not do or where Lanterna stands out (Insta360 and DJI 360° formats, horizon leveling, casting with transcoding, locally transcribed and translated subtitles, resume and window state…).
- Most information stays on the home page without cluttering it; add new pages only where needed (e.g. 360° details, supported formats, cast, comparison).
- Interface work: use the `design-taste-frontend` skill; start from the `docs/agent/` cards and the phase 4 parity matrix; take `docs/plans/site-plan.md` into account.

- [x] Complete list of features and strengths compared with VLC, from the cards and parity matrix (verify what VLC actually cannot do)
- [x] Site structure: what goes on the home page (compact sections, links) and which new pages are needed
- [x] Downloads: latest Windows, macOS and Linux releases, linked to GitHub releases and updated automatically where possible
- [x] Content and pages: text, images and videos of features, supported formats (Insta360, DJI…), platform requirements
- [x] Browser verification (desktop and mobile) and publication; the site stays in English (no translations planned)