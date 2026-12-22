# Code audit plan: fixes, speed, one home for the shared rules

- Goal: fix what the audit of 2026-12-22 found, remove measured or evident waste, and move the rules written two or three times in the apps into `core/`, so that the apps keep only drawing and OS integration.
- Integration branch: `initial-development`. One branch and one PR per step, named `initial-development-audit-step<N>-<slug>`, merged after a fresh review and green CI. `main` and releases are not part of this plan.
- Finding ids (C1-1, M2-1, X1-5…) refer to the audit reports, kept outside the repository. Before fixing a finding, check it in the code again: the reports were written by reading only.
- Findings already refuted, not to be "fixed": C2-2, X1-3, X1-6, and the slider unmute part of M1-4. C2-4 is low: `loadfile` only queues.
- Left as they are, on purpose: the updater does not check the installer's code signature (recorded decision in the windows-updates card), the HLS module without a user (recorded groundwork), the Windows accessibility baseline kept without a listener (recorded decision).
- Moving a rule to core keeps today's behaviour of the apps. Where the copies differ and the parity matrix records no reason, the correct one wins and a core test pins it.
- Rule for every step: core tests for moved logic, cards and parity matrix updated in the same PR, no plan or finding id in code, comments or cards.

## Phase A — Bugs and waste

### Step 1. macOS speech bridge

- [x] Fix the self-deadlock when a translation leaves the download phase, with a regression test (M2-1), and the smaller faults next to it (M2-3 to M2-7, M2-9, M9-2, M9-7, M9-9, M9-10, M9-11)

### Step 2. Build, CI and website delivery

- [x] Release profile for the macOS crate, `--locked` everywhere, one Linux job instead of two copies, version check before the merge, only used files deployed, keyboard and autoplay behaviour of the site (R1-1 to R1-7 and the low R1 findings that are safe)

### Step 3. Core engine and media

- [x] Position updates throttled in core, passthrough check that settles, unknown settings keys kept, cached log tables, installed engines replaced when the pinned version changes, folder listing only after the cache check, picture memory limits, PNG metadata budget, the other low findings of core (C1-2, C1-6 to C1-10, C2-1, C2-3, C2-5 and low C2, C3-3 to C3-7, C3-10, C3-11, C4-4, C4-7 to C4-13, C9-1 to C9-3)

### Step 4. Linux app

- [x] Subtitles next to the video in the Flatpak, Video menu for audio files, one picture job for the media panel, no menu rebuild while closed, no blocking calls on the main loop, retry after a not-ready translation (L1, L2, L9 findings that are not duplicates, X1-4, X1-5 for Linux)

### Step 5. macOS app

- [x] Speed label in the interface language, menu rules while loading, held End key, volume step, gear and bar work per tick, thumbnail generators, stale media-panel buttons (M1-5 to M1-11, X2-3, X2-4 for macOS, X2-9, M9-3 to M9-6, M9-8, M9-12)

### Step 6. Windows app

- [ ] Subtitles of the right audio track, provider threading, phone command guard, cast cancel, per-tick clones, episode identity off the UI thread, setup faults (X1-1, X1-2, X1-5, X1-7, W1-4 to W1-13, W2-6 to W2-8, W2-10, W9-1 to W9-7)

## Phase B — Shared rules into core

### Step 7. Series rules

- [x] End of file ladder, skip and next prompts, sleep ladder, power answers, fade of the volume (X1-8, X1-9, W2-4, M1-3, L2-1)

### Step 8. Phone remote

- [x] Remote state, command gate, subnet choice (X1-7, C1-3, L1-6)

### Step 9. Texts, setting values, theme leftovers

- [x] Shared formatters, value tables, volume limit, subtitle inset, leftover constants (X2-4, X2-5, X2-8, X2-11, X2-12, L2-5, L9-6)

### Step 10. Geometry on macOS

- [x] Window sizing, PiP and 360 look from core instead of the Swift copies (M1-1, M1-2, X2-7)

### Step 11. Downloads and HTTP

- [x] One pinned download with a transport per platform, one HTTP client and address parser in core (C1-1, C4-1, W2-1)

### Step 12. Small shared jobs

- [x] Subtitle sync job, recent files worker, audio window width, thumbnail worker, open rules (W1-3, L1-5, L1-7 to L1-10); interface enumeration is in step 14 (M2-8)

### Step 13. Intro of a series

- [x] One intro session in core (X1 intro candidate)

### Step 14. Cast session

- [x] Session reducer, TV control rules, job start in core (X1 cast candidate, L2-10)

### Step 15. Speech types and workers

- [x] Shared outcome types, worker and translation runs over a small platform trait (M2-2, C4-2, W2-5, L2-6)

### Step 16. Speech controller

- [ ] Automatic flow, audio switch and cached subtitles as one controller in core, without locks of its own (M2-2, X1 auto flow and session candidates)

### Step 17. Commands, keys and menus

- [x] Command list with its gates and the key table in core, live position for the actions that record a time (X2-2, W1-1, L1-3, volume keys of M1-4)
- [x] Menu state, entries, enabled rules and gear summaries in core (X2-3, W2-3), auto-hide with a screen reader (X2-10), small Windows findings (W1-12, W1-13)

### Step 18. Bottom bar

- [ ] Bar layout and volume track in core (X2-1, W1-2)

## Phase C — Order inside core

### Step 19. One set of binary readers and process helpers

- [ ] Box walker, endian and TIFF readers, JPEG segments, MP4 tracks, process runner, temporary names (C1-4, C1-11, C3-1, C3-2, C3-8, C3-9, C4-5, C4-6)

### Step 20. One projection shader

- [x] One source for the 360 shader (C4-3)

### Step 21. Wrap-up

- [ ] Clone detection and unused code pass, full tests, cards and parity matrix checked, this plan deleted
