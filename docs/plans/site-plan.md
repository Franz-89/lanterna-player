# Plan: Lanterna download site

- Public repo `Franz-89/lanterna-player`: static site in `site/` published with GitHub Pages, installer release in the same repo's GitHub Releases.
- Domain: `lanterna.com`, `lanterna.app`, `.video`, `.tv`, `.dev` are taken; available (RDAP check 2026-12-16): `lanternaplayer.com`, `lanterna-player.com`, `uselanterna.com`, `lanternaapp.com`, `lanternaplayer.app`. The user is responsible for purchasing the domain.
- Gemini writes the code following the taste-skill; Codex `gpt-6.3-astra` handles visual polish.

## Phase 1: preparation
- [x] Gather facts about Lanterna (features, numbers, interface appearance)
- [x] Check alternative domains
- [x] Create the public repo and brief

## Phase 2: construction
- [x] Gemini builds `site/index.html` with the taste-skill up to the gate
- [x] GitHub Pages workflow that publishes `site/`
- [x] Draft release 0.1.0 with the installer attached

## Phase 3: video, comparison with VLC, and fixes
- [x] Full test of the published site (desktop, 768, 390, 320)
- [x] Benchmark startup to first frame, Lanterna versus VLC 3.0.24 (30% and 32% faster, one PC)
- [x] Remotion video tour with ElevenLabs music, played in the hero player
- [x] Speed section with percentages and a note about the single PC
- [x] Fix issues found during testing

## Phase 4: polish and verification
- [x] Visual polish with Codex `gpt-6.3-astra` (interrupted by quota; final touches made by Claude on request)
- [x] taste-skill gate: PASS
- [x] Verify the published site in Chrome (desktop and mobile)

## Phase 5: launch
- [x] Buy a domain (`lanternaplayer.com`, internet.bs) and connect it to GitHub Pages (DNS, verified domain, HTTPS)
- [x] Add the macOS download to the site (universal .dmg, macOS 14+)
- [x] Rebuild the Windows installer with LGPL libmpv and replace it in the draft (commit 6a4154b of the lanterna repo, 17.8 MB)
- The libmpv build script is published in `libmpv/` in this repo: keep it in sync with `windows/tools/build-libmpv.sh`
- [ ] Create `Lanterna-0.1.0-macOS-universal.dmg` on the Mac and upload it to the draft
- [ ] Publish release 0.1.0
- [ ] Merge PR #1 into `main` (complete README on the repo page)