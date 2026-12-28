# Lanterna: rules for agents

Lanterna is a video and audio player built on libmpv, with one native app per platform: Windows (Rust, `windows/`), macOS (Swift + a UniFFI Rust crate, `macos/`) and Linux (Rust + GTK4, `linux/`).
The shared Rust core (`core/`) owns the rules of playback, tracks, resume, playlists, settings, input and shortcuts, menus, the control bar, series and the sleep timer, thumbnails, cast, the phone remote, speech recognition and translation (`core/src/speech`) and the film subtitles built on them (`core/src/subtitles`); the apps own drawing and OS integration.
`cli/` holds the commands that run with no window, over the core.
`shared/` holds translations, theme tokens and build helpers; `libmpv/` the libmpv build; `site/` the website.

## Read the card first

- Before changing code, read `docs/agent/index.md` (one line per card with the files it covers) and every card that covers the files you will touch. The code wins if a card is wrong: then fix the card.
- Card format and rules: `docs/agent/card-format.md`.

## Keep cards current

- Every code change updates the affected cards in the same change: rewrite the lines to the present state, no history.
- Then, from the repo root: `python3 tools/agent_docs.py stamp <ids>`, `python3 tools/agent_docs.py index`, `python3 tools/agent_docs.py check --uncovered core windows macos linux shared libmpv site video tools .github cli`.
- A new source file must be covered by exactly one card (`covers` in its frontmatter); shared entry files go in ENTRY/SEE lines.
- Cards, code comments and commits never cite plans, PRs, issues or dates. Plans live in `docs/plans/` and are working files.
- CI runs the same check: format, coverage and index errors fail; a stale card (covered files changed after the stamp) only warns.

## Conventions

- All `.md` docs, code, comments and commit messages are in English.
- Platform parity: the three apps behave the same. A difference needs a reason, recorded in `docs/agent/domain/parity-matrix.md`.
- Product rules and checks for humans: `docs/windows-app-spec.md`, `docs/macos-app-spec.md`, `docs/linux-app-spec.md`, `docs/user-checks.md`.

## Build and test

- Windows: `docs/agent/system/build-windows.md`. macOS: `docs/agent/system/build-macos.md`. Linux: `docs/agent/system/build-linux.md`.
- Core tests, fixtures and sample media: `docs/agent/system/repo-conventions.md`. CI and releases: `docs/agent/system/release-ci.md`.
