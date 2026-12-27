---
type: Agent Card
title: HDR photos (gain maps)
description: JPEG and iPhone HEIC photos with a gain map (Ultra HDR, ISO 21496-1, Apple) - how the map is found and applied in core, how the HDR rendering takes the place of the SDR picture on an HDR screen, what each app reports about its screen.
tags: [core, windows, macos, image, hdr, rendering]
status: active
source_kind: agent-written
timestamp: 2026-12-27T16:52:53+01:00
covers: [core/src/image/hdr.rs, core/src/image/hdr/**, core/src/image/pq.rs, core/src/engine/player/hdr.rs, core/tests/integration/hdr.rs, core/tests/common/ultra_hdr.rs, windows/src/platform/hdr_screen.rs, windows/src/platform/hdr_screen/**]
src_hash: c1bda003c96e
---
PURPOSE: show on an HDR screen the light a phone recorded beside its SDR photo; neither mpv nor our FFmpeg applies a gain map. On an SDR screen nothing happens.
ENTRY: `find_gain_map(path, &ImageMeta)` (core/src/image/hdr/find.rs; `find_gain_map_in` takes the format found by content, for what a copy loses), `render` (hdr/apply.rs), `Player::set_hdr_screen` (engine/player/hdr.rs); Windows `App::sync_hdr_screen` (windows/src/image_mode/hdr.rs); macOS `AppDelegate.syncHdrScreen`, `HDRPolicy.hdrScreen`, `GLRenderer.hdrPictureChanged`.
FLOW:
1. Load of a JPEG or HEIC: the detection worker (features/motion-photos) also looks for the map → `FileCtx.gain_map`, `ImageDetails.hdr`. mpv shows the SDR picture.
   A HEIC: the auxiliary item `heif::apple_gain_map` finds (image/heif.rs).
2. The host reports its screen: `HdrScreen { white_nits, peak_nits }`, or `None`.
3. Event thread `check_hdr`: map, screen and picture on screen → worker `prepare_hdr` (HEIC: both pictures through image/decoder.rs, as stored) writes a PNG into the cache → `swap_in` puts it in place of the picture (features/image-formats) → `on_hdr_picture_changed(true)`.
4. Screen gone → the picture's own track is back (`swap_out_hdr`), `on_hdr_picture_changed(false)`; another screen → a new rendering.
DATA: `MapPlace` = `Jpeg { offset, len }` or `Heif { item, size, coded }`. JPEG, where the map is: MPF index (APP2) or XMP `Container:Directory`. Its numbers (`GainMapParams`), first found wins: ISO 21496-1 block (APP2 of the map), `hdrgm:` XMP, Apple headroom (XMP of the map, else MakerNote tags 0x21 and 0x30).
- HEIC: an item whose `auxC` is `urn:com:apple:photo:2020:aux:hdrgainmap` with an `auxl` reference to the primary item. Numbers: Apple headroom of the XMP, else MakerNote; without one there is no HDR. Colours: ICC of the primary item, else of its first tile; else `nclx` primaries (Display P3, BT.2020, sRGB). A map of another shape (over 2%) or turn than the picture is left alone.
- Output: 16-bit PNG, BT.2020 PQ (cICP), SDR white at `white_nits`, clipped at `peak_nits`, light levels in cLLI. Base colours from its ICC primaries, sRGB without one. Cache name holds white and peak.
RULES:
- The photo editor shows the SDR picture: opening it puts the rendering away (`drop_hdr_rendering`), none is made meanwhile, and it is made again after it (features/photo-edit-session).
- The gain is scaled to the headroom of the screen, and cLLI says the real peak: mpv has nothing left to tone map. Never render for the full range and let mpv map it.
- White is the SDR white of the system, so the parts without gain look as in the SDR picture. Windows: SDR white level setting and DXGI `MaxLuminance`; macOS: 100 nits and 100 times the headroom, the scale of its EDR output (features/video-render-macos).
- Apps ask the system only while a photo with `hdr` is open: at load, display change, end of a window move.
- Pending while a motion clip plays or the 360 view is on.
- Screenshots and copies are the SDR picture: `show_original_for_capture` puts its track back for the capture.
- A HEIC in tiles is turned and tagged by the `@lanterna-turn` filter; the rendering must not pass it ∴ every change of the track on screen ends in `sync_swapped_turn` (engine/player/mirror.rs): `vid` first, then the filter. With the rendering shown the picture counts as not in tiles: mpv turns the PNG by its EXIF, the user's turn is `video-rotate`. For the first frames after the swap `video-params` says the turn without the user's ∴ the size of the view comes from the file's turn, kept in `Turn::file`, and what was added (`shown_turn`).
- The worker stops when another file loads or the player ends (`cancel_hdr_rendering`, `close_hdr`); `CoreError::Cancelled` does not mark the file as failed.
- Files whose base is the HDR picture are left alone.
- Linux has no HDR output and never reports a screen.
GOTCHAS:
- macOS: a capture makes the picture SDR for a moment; the EDR output waits `HDRPolicy.captureGrace` before it follows, or the layer would be rebuilt and flash.
- AVIF gain maps and the `tmap` item of ISO 21496-1 in HEIF are not read.
- A grid map's track has no `src-id` and, like the picture's, is `default`: found by its size alone, so one of the picture's size is refused.
- `video-rotate=no` leaves mpv's vertical flip of a mirrored single picture; the decoder flips it back.
- `video-out-params/rotate` is 0 with `vo=null` (mpv turns in the filter chain): tests read `video-params/rotate`.
- A screen with less than 10% above white counts as none. White is rounded to 10 nits, peak to 100.
- PQ PNGs of 48 megapixels take about 3 s and 160 MB of cache.
CHANGE: another way to write the numbers → a parser in hdr/params.rs, tried in find.rs, with a builder in core/tests/common/ultra_hdr.rs (HEIC: `gain_map_heif` in core/tests/common/heif.rs). Verify `cargo test -p lanterna-core --test integration hdr`; a real file with `LANTERNA_HDR_SAMPLES` and `--ignored`.
SEE: features/image-formats, features/motion-photos, features/image-mode, features/video-render-windows, features/video-render-macos, features/screenshots, features/photo-rotation
