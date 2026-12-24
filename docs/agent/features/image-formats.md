---
type: Agent Card
title: Images in core (formats, loading, zoom, slideshow)
description: How core recognises still and animated images from their content, which mpv options each one loads with, how an image behaves in the player, its zoom and pan, and the slideshow.
tags: [core, image, formats, playback]
status: active
source_kind: agent-written
timestamp: 2026-12-24T22:12:11+01:00
covers: [core/src/image.rs, core/src/image/convert/**, core/src/image/convert.rs, core/src/image/decoder.rs, core/src/image/format.rs, core/src/image/heif/**, core/src/image/heif.rs, core/src/image/orientation.rs, core/src/image/playback.rs, core/src/image/prepare.rs, core/src/image/sharper.rs, core/src/image/slideshow.rs, core/src/image/sniff/**, core/src/image/sniff.rs, core/src/image/steps/**, core/src/image/steps.rs, core/src/image/view.rs, core/src/engine/player/image_view.rs, core/src/engine/player/mirror.rs, core/src/engine/player/refine.rs, core/tests/common/heif.rs, core/tests/integration/heif.rs, core/tests/integration/image.rs, core/tests/integration/orientation.rs, core/tests/fixtures/image/**]
src_hash: 3600303a185d
---
PURPOSE: open photos and animations in the same window and mpv instance as videos, with rules of their own kept out of the video code.
ENTRY: core/src/image/sniff.rs `sniff(path) → Option<Sniffed>`; format.rs `ImageFormat`, `format_of_path`; orientation.rs `rotation`; playback.rs `load_options`, `has_timeline`. Called by `Shared::load_plan` / `load_file` / `on_preloaded` (core/src/engine/player/load.rs).
FLOW:
1. `load_plan`: path not an address and extension not a known video or audio one → `sniff` before the playback lock. `Some` → image plan (no Insta360, no split, no 360 detection); `None` → loads like any other file (MP4 named .gif plays as video, text named .jpg fails with an error).
   `ImageFormat::needs_conversion` (JPEG XL, SVG, ICO, CUR, camera RAW, JPEG XR) → `image::prepare::prepare` converts here too: PNG, APNG or JPEG in `<cache_dir>/images/<file_key>/picture-<version>.<ext>`, found again on the next open; `Sniffed` then describes the converted file with the original `format`.
2. `load_file` sends `loadfile` with `load_options`; `FileCtx::image` keeps `Sniffed`.
3. `on_preloaded`: `media_kind_from_tracks(tracks, sniffed)` → `MediaKind::Image`; no file preferences, resume, track choice.
4. `MediaInfo.image` = `ImageDetails`; `duration` = one pass when `has_timeline`, else 0; `video_rotation` from EXIF orientation.
DATA: `Sniffed { format, animated, frame_count, loop_count (0 = forever, n = passes), duration of one pass, orientation 1..=8, tiles (`TileColours`, for HEIC or AVIF joined from tiles) }`. Nothing is stored: `FileCtx::key` is None for images, so no resume, recent entry, rotation or speed is remembered (a turned JPEG, HEIC or TIFF is saved in the file itself: features/photo-rotation).
CONTRACT:
- `ImageFormat`, `ImageDetails`, `MediaKind::Image`, `IMAGE_EXTENSIONS`. `MediaProfile::for_info` (features/media-formats) says what an image offers.
- Zoom and pan: apps send `Player::zoom_image(factor, cursor)`, `pan_image`, `toggle_image_actual_size`, `reset_image_view` and read `image_view() → ImageViewState { scale, fit, pannable }` (None for other files and in a 360 view). Units are physical pixels, cursor from viewport top left. Maths in core/src/image/view.rs (no mpv); core/src/engine/player/image_view.rs turns it into file-local `video-zoom`, `video-pan-x/y`. Viewport comes from mpv `osd-dimensions`, image size from `video-params`: apps report nothing.
- App steps on top of the view (`core/src/image/steps.rs`): key zoom 1.25, wheel zoom 1.2 per notch, zoom message percentage, quarter-turn rotation, and `actual_size_step` (Toggle from Fit, Zoom by 1/scale, Keep within 0.005 of 1:1). The apps call these; none keeps its own copy.
- Slideshow: `Player::set_slideshow(on) → running`, `PlaybackState::slideshow`, setting `slideshow_interval_secs` (1..=3600, default 5). Clock in core/src/image/slideshow.rs, checked by the event thread, which steps by itself: apps only show the state.
RULES:
- Converted picture: mpv gets the cached file, everything apps see (path, title, playlist, statistics) is the original (`FileCtx::converted_from`); `ImageDetails.converted` tells. A failed conversion is logged and the original goes to mpv, which fails with the events of any damaged picture.
- Converters (core/src/image/convert/): sizes checked before pixels are allocated, each runs on its own thread with 8 MiB of stack while the caller waits (`guarded`: rawler overflows the 512 KiB of a macOS dispatch queue, and an overflow ends the app), a decoder panic is an error, `CONVERTER_VERSION` goes up when their output changes. JPEG XL: colour written as `cICP` when PNG can name it, else `iCCP`; more than 8 bits → 16. SVG: long side 4096 (own size when larger, up to 8192), transparent background, references outside the file never followed (a UNC path would make Windows contact a server), system fonts loaded once and only for drawings with text.
- Better rendering in place of the shown one (`swap_in`, core/src/engine/player/refine.rs): `video-add <file> select`, then `video-remove` of the one added before ∴ no new load, no event for apps. Zoom and pan do not move because `ImageViewCtrl::image_size` is a logical size: a picture of the same shape with other pixels only changes `rendering_ratio`. `visible_tracks` hides the added track. Dropped when `generation` changed or in a 360 view.
- SVG: view still for 200 ms with more screen pixels than picture pixels → a worker draws it with the long side doubled as needed (core/src/image/sharper.rs: up to 16384 per side, 120 million pixels), never smaller again.
- Camera RAW (core/src/image/convert/raw.rs, `raw/`): known by extension and first bytes together ∴ a `.tif` stays a TIFF. First picture = the largest JPEG in the file (`embedded.rs`), copied as it is. Its long side ≥ 60% of the sensor's: that is the picture. Smaller: `picture-<v>-preview-<w>x<h>.jpg`, the sensor's size is the logical size from the first frame (`Prepared::sensor`, `ImageViewCtrl::pinned`), black bars around it are cut (`inside_bars`), and `check_development` puts the developed `picture-<v>-full.png` in its place; that file is found first on the next open. No JPEG of 512 pixels: developed before it is shown.
- Development (`develop.rs`, `color.rs`): rawler up to the sensor's colours, then our own white balance and matrix (rawler's takes bright saturated colours towards grey), then one curve per channel that matches the tones of the embedded JPEG ∴ the swap shows no jump.
- ICO and CUR (`convert/ico.rs`, `cur.rs`): the largest entry, then the one with most bits, becomes a PNG with its transparency. A PNG entry may be larger than the 256 pixels its directory can say (up to 4096).
- JPEG XR (`convert/wic.rs`): decoded by Windows (WIC), so its extensions exist only there; elsewhere a clear error. Float pictures (HDR screenshots, scRGB) become BT.2020 PQ with `cICP`.
- Slideshow: a worker converts the next entry while a picture is shown; a step that comes before it ends holds the slideshow until then (`Slideshow::release`) ∴ no conversion on the event thread, except after a shuffled list starts again.
- Cache: 1 GiB, 30 days without use, least used first; pruning shared with thumbnails (core/src/common/file_cache.rs).
- Fit shrinks big pictures and never enlarges small ones (mpv's own fit does ∴ negative `video-zoom`). Scale 1 = one image pixel per screen pixel. Zooming out ends in Fit; max = max(8, 32 × fit). Every load, rotation and return from 360 starts at Fit.
- Zoom commands only store the view; the `lanterna-view` thread pushes it, so fast wheel and drag coalesce. First values are set in the preload hook ∴ a small picture never flashes enlarged.
- `panscan` and aspect chosen for videos are off for images (per-file options) and return with the next video.
- Slideshow: a picture stays for the interval, at least one pass of its animation; zoom, pan, rotation restart the wait; a broken file counts as shown; a video plays to its end, then core steps and does NOT send `on_end_of_file(Eof)`, or apps would step twice. List end: wraps with `Repeat::Folder`, else stops. Opening something else stops it; next/previous keep it.
- Content decides format; extension only for formats without signature (`ImageFormat::allows_extension_fallback`).
- Still: `image-display-duration=inf`, `keep-open=no`. With `keep-open=yes` a broken image fails without any event. A file that mpv takes for a picture from its name alone (empty, foreign content) gets the same options in `on_preloaded` (`STILL_OPTIONS`).
- Animation shorter than `TIMELINE_MIN_SECS` (10 s) or of unknown length, GIF/APNG/WebP: demuxer loops (`ignore_loop=0`), never `loop-file=inf`, which restarts thousands of times per second on short APNG and WebP. AVIF: `loop-file`, its demuxer has no loop.
- Longer animation: `loop-file` plus seekable cache, so time and duration stay those of one pass.
- Without timeline `PlaybackState` position and duration stay 0: mpv's grow over the loops.
- Finite animation rests on last frame; `on_end_of_file(Eof)` is not sent, or apps would open the next file.
- `speed=1` and `hwdec=no` are per-file options: the user's values return with the next video.
- core/src/image/decoder.rs decodes with a headless libmpv what only libmpv reads: the main picture upright or as stored, or another picture of a HEIF file (by item, or by size for one in tiles). Used by the photo editor and the HDR rendering.
- mpv makes the turn of the orientation itself: `video_rotation` serves window geometry only, never `video-rotate`.
- Exception, `Sniffed.tiles` (HEIC of phones): mpv turns the tiles before it joins them ∴ the file's turn and `video-rotate` are both lost. The filter `@lanterna-turn:format:rotate=` in the global `vf` says the whole turn, 0 included: the join also drops the profile and the colour tags, which the filter names (`TileColours::filter`), or fills in with the defaults a whole picture gets. Whatever turns the picture or asks how it is turned goes through engine/player/mirror.rs (`set_turn`, `added_turn`, `file_turn`, `shown_turn`), never through mpv's properties. The clip of a motion photo and the HDR rendering get `video-rotate` instead (`swap_turn`, `sync_swapped_turn`).
- Colours of a picture in tiles (image/heif.rs) = `colr` of the main item, else of its first tile (older iPhones write it there only): an ICC profile that is sRGB or Display P3, else the code points (`nclx`). mpv's filter takes names only ∴ a profile of any other space is shown as sRGB.
- Orientation of HEIF and AVIF (image/heif.rs) = `irot`, then `imir`, of the main item; EXIF in these files only informs.
- The mirror of orientations 2, 4, 5 and 7 is not left to mpv: `flip_rows` (engine/player/mirror.rs) puts `vflip` in mpv's global `vf` in the preload hook and takes it out for the next file and for the clip of a motion photo. `gpu-next` would make the mirror last, on the visible part of the picture ∴ a wrong part when zoomed, captures without it, the photo editor's hooks one too many. Never in `load_options`: at the end of the file a list of its own would bring the old log filter back.
- Casting an image is `CoreError::Unsupported`.
- The HDR rendering of a photo with a gain map takes the picture's place the same way, but only while the host reports an HDR screen, and can be taken away again (`Sharper.original`, features/hdr-photos).
GOTCHAS:
- Whole HEIC with a profile whose stream says BT.709's curve: mpv draws it a little too light in the shadows (about 2 of 255). Tiles do not ∴ compare them with colours worked out (`a_wide_picture_in_tiles_has_its_colours_on_screen`), not with the whole picture.
- `sniff` reads the orientation of JPEG, PNG, WebP, TIFF, HEIF and still AVIF.
- A picture of exactly two tiles sometimes never shows (about 1 load in 10): mpv takes the second tile for the enhancement layer of a video and two decoders read one stream. Any other number of tiles is safe ∴ the test files have four.
- mpv shows no property that says a picture is mirrored, and its `window` capture on `gpu-next` leaves the mirror out: check with pixels of the screen (`edit_preview.rs`, `every_orientation_looks_the_same_on_screen`, `heif_pictures_look_on_screen_as_their_file_turns_them`).
- A turn (`video-rotate`) makes mpv seek in the still: a demuxer that cannot seek ends playback and leaves a black window. ∴ JPEG loads with `demuxer-lavf-format=jpeg_pipe` (`seek_options`; FFmpeg would pick `jpeg_mpf` for a photo with an index of pictures) and icons are converted. File-local options also reach what `video-add` opens: `free_demuxer_choice` clears the name first. A new format goes in core/tests/integration/rotation_seek.rs.
- `video-params/rotate` holds the file's turn plus the user's (0 for tiles), `dw`/`dh` are before rotation: swap once.
- Picture in tiles: `video-params` (before the filters) says `auto` for its colours, `video-out-params` the filter's ∴ nothing waits for the two to agree (`is_in_tiles` in `wait_for_log_colors`).
- `vo=null` reports `osd-dimensions` 0x0: headless tests set the viewport with `Player::simulate_viewport`.
- Lock order: `file` → `v360_apply` → `image_view`; nothing locks `file` while holding `v360_apply`. `sharper` and `prefetch` are leaf locks.
- Picture workers hold the player weakly and are never joined: shutdown does not wait for them.
- mpv's `image` track flag is no for animations and for one of the two tracks of animated AVIF ∴ sniffed result comes first.
- GIF data has no lengths to jump by: whole file is read, up to `MAX_GIF_BYTES`; past it duration and frame count are None.
- `BufReader::seek` drops its buffer: short skips go through `seek_rel`, which stays in the buffer.
- TGA has no size before decoding: `on_file_loaded` asks mpv.
- FFmpeg plays the GIF loop count as passes, browsers as repeats after the first; `loop_count` follows browsers.
CHANGE: new format mpv does not read → the same list plus `needs_conversion` and a converter. New format mpv reads → the extension table in format.rs (`IMAGE_EXTENSIONS` and `format_of_path` come from it), `ImageFormat`, `sniff`, macos/ffi mirror, decoder list test in core/tests/integration/playback.rs. Verify `cargo test -p lanterna-core image`.
SEE: features/media-formats, features/playback-engine, features/playlist, features/resume-recent, features/video-360, features/hdr-photos, features/photo-rotation
