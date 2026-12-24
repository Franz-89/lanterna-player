---
type: Agent Card
title: Brand icons
description: SVG icon sources in shared/brand and the generator that rasterises them into every platform icon file.
tags: [icons, brand, build, tools]
status: active
source_kind: agent-written
timestamp: 2026-12-24T12:19:29+01:00
covers: [shared/brand/**, tools/make-icons.py]
src_hash: 0ce2fd53f92d
---
PURPOSE: One set of SVG artwork is the single source of every app and file-type icon; platforms never get hand-drawn copies.
ENTRY: tools/make-icons.py (`main`, `outputs`)
FLOW:
1. `rasterize` renders each `shared/brand/<name>.svg` once at 1024 px with headless Chrome (transparent background, corner alpha checked).
2. `Masters.size` downscales with Pillow LANCZOS on premultiplied alpha; sizes ≤ 24 px use `<name>-small.svg` when it exists (badge without digits).
3. `build_ico` / `build_icns` / PNG writers emit each file; a file is rewritten only when its bytes change; each output is reopened with Pillow to verify.
DATA:
- Sources (256 viewBox, transparent): `app` (Windows, Linux, site), `app-macos` (macOS app tile), `video`, `audio`, `video-360` (+ `-small`), `image`, `image-360` (+ `-small`), `model-3d`.
- Windows: `windows/assets/lanterna.ico`, `file-video.ico`, `file-audio.ico`, `file-video-360.ico`, `file-image.ico`, `file-model.ico`, `file-image-360.ico`, sizes 16 20 24 32 40 48 64 96 128 256, PNG-encoded entries.
- Site: `site/lanterna.ico` from `app`.
- macOS: `macos/Assets/Lanterna.icns`, `FileVideo.icns`, `FileAudio.icns`, `FileVideo360.icns`, `FileImage.icns`, `FileModel.icns`, `FileImage360.icns`, 16 to 1024 with @2x entries.
- Linux: `linux/data/icons/hicolor/<N>x<N>/apps/io.github.franz_89.lanterna-player.png` and `.../mimetypes/io.github.franz_89.lanterna-player.video-360.png` for every `<N>x<N>` folder present.
- `image` and `model-3d` feed the picture and 3D model icons of Windows and macOS. `image-360` (+ `-small`) has no output row: no file extension is 360 picture by itself, so no platform can show it per type.
CONTRACT: `python tools/make-icons.py [--chrome PATH] [--only NAME...]`; NAME = output file name or group (`windows`, `site`, `macos`, `linux-app`, `linux-mime`). Needs Python 3, Pillow, Chrome or Chromium.
RULES:
- Never edit generated icon files by hand: change the SVG, rerun, commit both.
- Adding an output = one row in `outputs()`.
GOTCHAS:
- Windows Chrome launcher exits before the screenshot is written; `rasterize` polls until the file size is stable.
- ICNS container magic is lowercase `icns`; Pillow refuses uppercase.
- Old app icon copies elsewhere (installer, site images) do not update by themselves.
CHANGE: new icon → add SVG (+ `-small` if it carries digits) and a row in `outputs()`, run the script, update this card.
SEE: system/build-windows, system/build-macos, system/build-linux
