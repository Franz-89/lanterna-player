---
type: Agent Card
title: Website and tour video
description: The static lanternaplayer.com site in site/ (published with GitHub Pages) and the Remotion project in video/ that renders its tour video.
tags: [website, video, pages, release]
status: active
source_kind: agent-written
timestamp: 2026-12-19T18:10:31+01:00
covers: [site/**, video/**, .github/workflows/pages.yml]
src_hash: 847f78d69a83
---
PURPOSE: public face of Lanterna: a landing page with the tour video, a section per strength (360° camera files, subtitles from speech, casting, startup speed, playback features, Lanterna and VLC) and download cards for Windows, macOS and Linux, plus two detail pages (formats and cameras; Lanterna and VLC). The video project renders the hero tour that the page plays. Not part of the player.
ENTRY:
- site/index.html (home), site/formats.html (camera table, every extension, other 360° video, what is not opened), site/compare.html (Lanterna and VLC: strengths, feature table, sources), site/lanterna.css (all three pages), site/lanterna.js (home interactions), site/downloads.js (download buttons and cards, loaded by every page), site/assets/ (design-system files the page links; no third-party photographs or brand logos are published), site/media/ (rendered tour files and three stills cropped from it: frame-playlist, frame-tracks, frame-seek), site/fonts/, site/share.jpg (social image), site/lanterna.ico.
- .github/workflows/pages.yml: on push to `main` or `initial-development` touching `site/**` (or the workflow itself), or manual run → uploads `site/` as is → deploys to GitHub Pages (`github-pages` environment). No build step.
- video/: Remotion 4 + React 19 project `lanterna-tour-video`. `npm run studio` previews, `npm run render` (video/scripts/render.mjs) renders.
FLOW:
1. Release: nothing on the site changes by hand. The static download cards name no version or size and link the releases page (the no-script state).
2. Page load: site/downloads.js fetches `https://api.github.com/repos/Franz-89/lanterna-player/releases?per_page=50`, keeps releases whose tag is `vX.Y.Z` and that are neither drafts nor pre-releases (so `libmpv-bin-*`, `libmpv-sources-*` and `whisper-runtime-*` service builds are skipped), sorts them by version and, per platform, takes the newest release that has its file: Windows `Lanterna-Setup-<v>-x64.exe`, macOS `Lanterna-<v>-macOS-universal.dmg`, Linux `Lanterna-<v>-x86_64.flatpak` and `Lanterna-<v>-aarch64.flatpak`. It writes file name, version, size and date into `[data-dl-file]`/`[data-dl-meta]`, links `[data-download-os]` buttons and fills the Flatpak install command `[data-dl-cmd]`. A platform with no published file says so ("ships with the next release"), its button reads "See all releases" and stays on the releases page; a missing Linux architecture loses its button. The `[data-download-btn]` buttons ("Download Lanterna": nav, hero, close, phone bar) go to `index.html#download`, or straight to the file on Windows and Mac when it exists. On a failed request every card says to see the releases page.
3. Hero video: `media/tour-1080.mp4` (window ≥ 900 px wide) or `media/tour-720.mp4`, poster `tour-poster.jpg`, subtitles `tour.en.vtt` (WebVTT track), seek hover preview from the sprite `tour-thumbs.jpg` (7 columns of 160x90 frames), chapters and keyboard shortcuts in lanterna.js. `DEFAULT_DUR` is 42 s.
4. Speed comparison "race": lanterna.js replays the numbers of a launch-to-first-frame benchmark (Lanterna 30 % faster at 1080p, 32 % at 4K HDR10, median of 9 runs on one PC; the footnote is in video/src/data.ts). The ratios are constants in the script.
5. Video render: video/src/Root.tsx registers composition `Tour` (1920x1080, 30 fps, `TOUR_DURATION_FRAMES` 1260 = 42 s) → video/src/Tour.tsx sequences eight scenes (video/src/scenes/Scene01Intro … Scene08EndCard) over a music bed (video/public/music.mp3, no narration) with mock Lanterna UI drawn by video/src/components/LanternaUI.tsx and stills in video/public/stills. video/scripts/render.mjs renders a 1080p intermediate with Remotion, then ffmpeg makes `site/media/tour-1080.mp4` (H.264 yuv420p BT.709, faststart), the 720p mobile version and the poster in `site/media/`.
DATA: rendered files are committed in site/media (tour-1080.mp4, tour-720.mp4, tour-poster.jpg, tour-thumbs.jpg, tour.en.vtt, subtitles-still.jpg); video/out/ and node_modules are not. site/.taste-skill/*.json are design-tool state files that travel with the folder.
CONTRACT:
- Release asset names and tags are read by the page: tag `v<version>`, Windows `Lanterna-Setup-<version>-x64.exe` (the same name features/windows-updates requires), macOS `Lanterna-<version>-macOS-universal.dmg`, Linux `Lanterna-<version>-<x86_64|aarch64>.flatpak` (as .github/workflows/release.yml names them). Renaming any breaks its card and, for Windows, the updater.
- Canonical URL and social tags use `https://lanternaplayer.com/` (`formats.html`, `compare.html` for the detail pages, all with share.jpg); the domain points at GitHub Pages of the public repository Franz-89/lanterna-player.
RULES:
- The whole `site/` folder is published: nothing private or large goes there.
- Copy states only facts true of the player code; benchmark claims keep their footnote (single PC, VLC version, median of 9 runs). Platform limits stay visible where they apply: HDR output only on macOS, subtitle generation on a Mac needs Apple Silicon, the Linux Flatpak has no translation, levelling only on Insta360 ONE X2, X3, X4, X5 and ONE RS 1-Inch (X5 fixed), DJI stitched only, no `.insp` photos. VLC claims come from docs/vlc-comparison.md and keep the "where VLC is ahead" side and the VLC version and check date.
- Fonts are self-hosted (site/fonts, Instrument Sans and DM Mono, OFL); the only network call is the GitHub API request.
- Motion respects `prefers-reduced-motion` (`motionPreference` in lanterna.js).
GOTCHAS:
- video/voiceover-script.md is a script draft for a longer narrated cut (12 chapters, about 80 s); the rendered tour has 8 scenes, 42 s, music only. Change script and scenes together or not at all.
- render.mjs needs `ffmpeg` on PATH; on Windows it passes `--gl=angle --concurrency=8`, elsewhere Remotion defaults. The `render:1080` and `render:poster` npm scripts are single-output shortcuts with other quality settings than render.mjs.
- tour-thumbs.jpg and tour.en.vtt are not produced by any script in the repository; after a re-render their frame grid and cue times must be checked against the new video.
- Per platform: one download card each. Until a release carries a DMG or Flatpak, the macOS and Linux cards show the "next release" state; that is expected, not a bug.
- formats.html counts (54 video, 48 audio, 8 subtitle types) and its extension lists copy core/src/media/formats.rs; the camera table copies features/camera-formats. Change them with those lists.
- The header, footer and phone bar of formats.html and compare.html are copies of index.html's with links to `index.html#...`: change all three pages together.
CHANGE: page text → site/index.html, site/formats.html, site/compare.html; look → site/lanterna.css; home behaviour → site/lanterna.js; downloads → site/downloads.js. New tour scene → video/src/scenes + sequence in video/src/Tour.tsx + `TOUR_DURATION_FRAMES`, then `npm run render` in video/ and commit the files in site/media. Check with a local static server on site/ in a real browser.
SEE: features/windows-updates, features/windows-installer, features/camera-formats, features/media-formats, system/release-ci, domain/parity-matrix, domain/glossary
