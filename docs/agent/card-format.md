# Card format

Read before writing or rewriting a card in `docs/agent/`. `python3 tools/agent_docs.py check` enforces the mechanical rules; the style rules are yours. This file and `index.md` are not cards.

## Template

```
---
type: Agent Card
title: Resume and recent files
description: Remembered playback positions and the recent files list.
tags: [resume, recent]
status: active
source_kind: agent-written
timestamp: 2026-01-01T12:00:00+01:00
covers: [core/src/library/resume.rs, core/src/library/resume/**, windows/src/recent/**]
src_hash: 000000000000
---
PURPOSE: why it exists, for whom, what the user gets
ENTRY: where it starts: Rust fn, Swift type, GTK signal → file (Type::method)
FLOW:
1. Type::method → effect
2. …
DATA: files, settings keys, states and transitions; who writes
CONTRACT: public core API, UniFFI surface, events, env keys, what the other platforms call
RULES: invariants that must hold
GOTCHAS: non-obvious traps, present tense
CHANGE: to add/modify X touch A, B, C; verify with `cargo test -p lanterna-core <filter>`
SEE: related card ids
```

`src_hash` and `timestamp` are written by `python3 tools/agent_docs.py stamp <id>`; put any placeholder when creating the card.

## Mechanical rules (checked)

- Every frontmatter field above is present; `type` is exactly `Agent Card`; `source_kind` is `agent-written`.
- `description` is one sentence; it becomes the card's line in `docs/agent/index.md`.
- Labels exactly `PURPOSE ENTRY FLOW DATA CONTRACT RULES GOTCHAS CHANGE SEE`, in that order, at line start, followed by `:`. Omit empty blocks. `PURPOSE` is mandatory.
- Every non-blank body line is a label line or a continuation starting with `- `, a number + `.`, or two spaces.
- Body ≤ 150 lines; bigger → split, link the parts in `SEE`.
- Every `covers` entry matches at least one file; `dir/**` = every file below `dir`. No file is covered by two cards (`ERROR DOUBLE`).
- `check --uncovered <dirs>` lists source files no card covers.
- History wording (`previously`, `formerly`, `no longer`, `was fixed/changed/removed/renamed`, `bugfix`, `hotfix`, `deprecated`, `TODO`, `FIXME`) is reported as a warning: rewrite the line.
- `STALE` = a covered file changed since the card was stamped. Read the card, fix what the change made wrong, then `stamp`.

## Style rules

- English, telegraphic: no articles, no filler. Symbols `→ ⇒ ≠ ∴` allowed. Identifiers exact.
- Reference `path/file.rs` or `Type::method` (Rust), `Type.method` (Swift); never line numbers.
- No pasted code. A signature or a constant value only when it is the point.
- `FLOW` = the meaningful path a change has to respect, not the full call graph.
- Say *why* when the code does not: platform constraint, product reason, consumer.
- Present state only. Behaviour changed → rewrite the lines. Something removed → delete its lines. No dates, no changelog, no plan, PR or issue references.
- A feature card covers the core part and the Windows, macOS and Linux parts in one card, with a short "Per platform" block saying where each part lives and what differs, and why.
- `covers` = files this card owns. Shared files (`main.rs`, `app.rs`, `lib.rs`, big helpers) go in `ENTRY` or `SEE`, not in `covers`, or every edit to them marks many cards stale. Domain cards may have an empty `covers`.
- `domain/glossary.md`: only `PURPOSE` and `RULES`, one `- term → meaning → Symbol` line per term.

## Good / bad

| Bad | Good |
|---|---|
| `FLOW: The player first loads the file and then it applies the saved position, which is done by the resume module.` | `FLOW:` / `1. Player::on_file_loaded → tracks::choose_tracks → resume::apply` |
| `ENTRY: see core/src/player.rs line 120` | `ENTRY: Player::open → core/src/player.rs` |
| `GOTCHAS: Previously the position was saved twice; fixed.` | `GOTCHAS: position saved on pause, seek, every 15 s, file change, shutdown` |
| a 12-line pasted function | `RULES: resume only when 15 s < position < duration − 30 s` |
