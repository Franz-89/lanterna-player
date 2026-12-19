---
type: Agent Card
title: Website and tour video
description: The static lanternaplayer.com site in site/ (published with GitHub Pages) and the Remotion project in video/ that renders its tour video.
tags: [website, video, pages, release]
status: active
source_kind: agent-written
timestamp: 2026-12-19T16:04:22+01:00
covers: [site/**, video/**, .github/workflows/pages.yml]
src_hash: 6bb605401bbf
---
PURPOSE: public face of Lanterna: one landing page with the tour video, feature sections and download buttons (Windows installer, macOS dmg). The video project renders the hero tour that the page plays. Not part of the player.
ENTRY:
- site/index.html (page), site/lanterna.css, site/lanterna.js (interactions), site/assets/ (design-system files the page links; no third-party photographs or brand logos are published), site/media/ (rendered tour files), site/fonts/, site/share.jpg (social image), site/lanterna.ico.
- .github/workflows/pages.yml: on push to `main` or `initial-development` touching `site/**` (or the workflow itself), or manual run → uploads `site/` as is → deploys to GitHub Pages (`github-pages` environment). No build step.
- video/: Remotion 4 + React 19 project `lanterna-tour-video`. `npm run studio` previews, `npm run render` (video/scripts/render.mjs) renders.
FLOW:
1. Release: `docs/release-notes/v<version>.md` and the static download fallback in site/index.html (file name and size) are updated by hand at each release (see system/release-ci); the page itself reads the latest release at load time.
2. Page load: site/lanterna.js `initDownload` fetches `https://api.github.com/repos/Franz-89/lanterna-player/releases/latest`, picks the asset matching `Lanterna-Setup-*-x64.exe` (Windows) and `Lanterna-*-macOS*.dmg` (Mac), writes href, file name and size/date into the `[data-download-*]` elements, relabels the generic button "Download for Mac" on a Mac. On any failure the buttons fall back to `…/releases/latest`.
3. Hero video: `media/tour-1080.mp4` (window ≥ 900 px wide) or `media/tour-720.mp4`, poster `tour-poster.jpg`, subtitles `tour.en.vtt` (WebVTT track), seek hover preview from the sprite `tour-thumbs.jpg` (7 columns of 160x90 frames), chapters and keyboard shortcuts in lanterna.js. `DEFAULT_DUR` is 42 s.
4. Speed comparison "race": lanterna.js replays the numbers of a launch-to-first-frame benchmark (Lanterna 30 % faster at 1080p, 32 % at 4K HDR10, median of 9 runs on one PC; the footnote is in video/src/data.ts). The ratios are constants in the script.
5. Video render: video/src/Root.tsx registers composition `Tour` (1920x1080, 30 fps, `TOUR_DURATION_FRAMES` 1260 = 42 s) → video/src/Tour.tsx sequences eight scenes (video/src/scenes/Scene01Intro … Scene08EndCard) over a music bed (video/public/music.mp3, no narration) with mock Lanterna UI drawn by video/src/components/LanternaUI.tsx and stills in video/public/stills. video/scripts/render.mjs renders a 1080p intermediate with Remotion, then ffmpeg makes `site/media/tour-1080.mp4` (H.264 yuv420p BT.709, faststart), the 720p mobile version and the poster in `site/media/`.
DATA: rendered files are committed in site/media (tour-1080.mp4, tour-720.mp4, tour-poster.jpg, tour-thumbs.jpg, tour.en.vtt, subtitles-still.jpg); video/out/ and node_modules are not. site/.taste-skill/*.json are design-tool state files that travel with the folder.
CONTRACT:
- Release asset names are read by the page: Windows `Lanterna-Setup-<version>-x64.exe` (the same name features/windows-updates requires), macOS `Lanterna-<version>-macOS-universal.dmg`. Renaming either breaks the buttons and, for Windows, the updater.
- Canonical URL and social tags in index.html use `https://lanternaplayer.com/`; the domain points at GitHub Pages of the public repository Franz-89/lanterna-player.
RULES:
- The whole `site/` folder is published: nothing private or large goes there.
- Copy on the page states only facts true of the shipped player; benchmark claims keep their footnote (single PC, VLC version, median of 9 runs).
- Fonts are self-hosted (site/fonts, Instrument Sans and DM Mono, OFL); the only network call is the GitHub API request.
- Motion respects `prefers-reduced-motion` (`motionPreference` in lanterna.js).
GOTCHAS:
- video/voiceover-script.md is a script draft for a longer narrated cut (12 chapters, about 80 s); the rendered tour has 8 scenes, 42 s, music only. Change script and scenes together or not at all.
- render.mjs needs `ffmpeg` on PATH; on Windows it passes `--gl=angle --concurrency=8`, elsewhere Remotion defaults. The `render:1080` and `render:poster` npm scripts are single-output shortcuts with other quality settings than render.mjs.
- tour-thumbs.jpg and tour.en.vtt are not produced by any script in the repository; after a re-render their frame grid and cue times must be checked against the new video.
- Per platform: not applicable. The page offers Windows and macOS downloads; the Linux build is a Flatpak outside the page.
CHANGE: page text → site/index.html; look → site/lanterna.css; behaviour → site/lanterna.js. New tour scene → video/src/scenes + sequence in video/src/Tour.tsx + `TOUR_DURATION_FRAMES`, then `npm run render` in video/ and commit the files in site/media. Check with a local static server on site/ in a real browser.
SEE: features/windows-updates, features/windows-installer, system/release-ci, domain/glossary
