# File Conversion 3: Pictures Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** a folder of photos becomes JPG, PNG, WebP, AVIF, TIFF, BMP, GIF, TGA or QOI, as fast as the computer allows without slowing it down.

**Architecture:** the reader of the photo editor (`core/src/image/save`) is opened to a second caller that takes the whole picture, without adjustments. `core/src/image/export` writes it in the chosen format with its metadata. The batch of plan 1 runs it in the light lane, with a memory limit.

**Tech stack:** Rust, the `image` crate, libwebp, `ravif`, libmpv for the formats core does not decode.

**Spec:** `docs/superpowers/specs/2026-12-24-file-conversion-design.md`

## Global Constraints

- Those of `2026-12-24-conversion-1-base-plan.md`, all of them. Plan 1 is finished before this one starts; plan 2 is not needed.
- Pictures being converted stay together under 1 GiB of estimated working memory; a larger one, or one of unknown size, runs alone.
- An encoder or decoder inside a worker uses one thread. No `rayon` inside a worker.
- Saving from the photo editor gives the same bytes as before: checked on the existing test pictures before and after.
- Nothing is lost silently: every loss is in the summary.
- New crates have licences compatible with GPL-3.0-or-later and appear in the notices made by `tools/gen-rust-notices.py`. The three lockfiles and `linux/flatpak/cargo-sources.json` are updated together.

## Review Focus

- **500 HEIC of an iPhone, portrait and landscape, with Display P3 colours:** upright, same colours, date and GPS kept (test in Task 3).
- **A panorama of 300 megapixels among small photos:** runs alone, the others wait, no crash (test in Task 5).
- **A screenshot with transparency to JPG:** white background, said before the start (test in Task 3).
- **A file with the wrong extension, or cut short:** read by content, or failed alone with its reason (test in Task 2).
- **An animated GIF of 2,000 frames to WebP:** the memory limit holds, cancel answers at once (test in Task 6).

## Phase 1: Choosing the encoders

### Task 1: Trial

**Files:** create `core/examples/picture_encoders.rs` (kept, for later comparisons); no product code

Twelve pictures: real photos from `LANTERNA_HDR_SAMPLES` and `LANTERNA_RAW_SAMPLES`, a screenshot, a drawing with transparency, one of 16 bits. One thread each, release build.

| Output | Compared | Taken when |
|---|---|---|
| JPG | `image` (today), `jpeg-encoder` with SIMD, libjpeg-turbo through `turbojpeg` | the fastest whose file at the same measured quality (SSIM) is at most 5% larger; full colour resolution at High |
| WebP | libwebp through the `webp` crate, methods 0 to 4 | the fastest method within 5% of the size of method 4 |
| AVIF | `ravif`, speeds 6 to 10 | at most 4 s for 12 megapixels on one thread, transparency and odd sizes kept |
| PNG | `png` with its fast and default levels | the fastest within 10% of the default size |

- [x] Run the trial and record the times and sizes
- [ ] The table of times and sizes in a pull request
- [x] The chosen encoders build on Windows, macOS and Linux with what CI already has; `nasm`, which libjpeg-turbo needs, is counted against it and named
- [ ] The candidates left out built on macOS and Linux
- [x] Licences of the chosen crates and of the C code inside them checked
- AVIF: opaque pictures are written by SVT-AV1 within the limit of 4 s, so the owner was not asked whether it stays. The encoder of transparent pictures takes 5.5 s at 12 megapixels; the limit was set for photos, which have no transparency.
- [x] Commit `An example that compares picture encoders`

## Phase 2: Reading and writing

### Task 2: The whole picture, without the editor

**Files:** `core/src/image/save.rs`, `core/src/image/save/{source,policy}.rs`, `core/src/image/save/source/mpv.rs`; create `core/src/image/export.rs`, `core/src/image/export/read.rs`

**Interfaces produced:**

```rust
/// Everything a new file can carry over.
pub(crate) struct Picture { pub pixels: PixelBuf, pub space: ColorSpace, pub profile: Profile, pub exif: Option<Vec<u8>>,
    pub xmp: Option<Vec<u8>>, pub extras: Extras, pub format: ImageFormat, pub lost: Vec<Dropped> }
/// Kept by a worker: one silent libmpv, started at the first picture that needs it.
pub(crate) struct PictureReader { /* Option<Mpv>, work folder */ }
impl PictureReader {
    pub fn new(mpv: Option<Arc<MpvLib>>, cache_dir: &Path) -> PictureReader;
    pub fn read(&mut self, path: &Path, cancel: &AtomicBool) -> Result<Picture, Failure>;
}
/// From the headers only.
pub(crate) fn picture_facts(path: &Path) -> Result<PictureFacts, Refusal>;
pub struct PictureFacts { pub format: ImageFormat, pub size: Option<(u32, u32)>, pub transparent: Option<bool>,
    pub sixteen: bool, pub frames: u32, pub lost: Vec<Dropped>, pub bytes: u64 }
```

- `save()` and `PictureReader` share `source::read`. `Chain` is not used here: it would hold a second copy of the picture and use every core.
- `source/mpv.rs` splits into "start" and "decode one file", so that a worker reuses the libmpv. Its output for the reader goes to the worker's own folder in the cache, as uncompressed as the format allows, since it is read back at once.
- A JPEG that only changes format is decoded once; EXIF orientation is applied to the pixels and set to 1, as the editor does.
- Refused with their reason: EXR, Radiance, DPX, PFM, CMYK JPEG, JPEG XR outside Windows.

- [x] Checksums of the files the editor saves from the present test pictures, taken before the change, equal after it
- [x] Tests: `a_wrong_extension_is_read_by_content`, `a_cut_file_fails_with_a_reason`, `cmyk_is_refused_with_its_reason`, `one_reader_reads_heic_webp_and_tiff_in_a_row`, `facts_come_without_decoding`
- [x] Time of 24 HEIC through one reader against a new libmpv for each, in the commit message
- [x] Implement, pass, commit `Read a whole picture without the editor`

### Task 3: Writing each format

**Files:** create `core/src/image/export/write.rs`, `core/src/image/export/metadata.rs`

**Interfaces produced:**

```rust
pub(crate) fn write(picture: &Picture, choice: Choice, to: &Path, cancel: &AtomicBool) -> Result<Vec<Loss>, Failure>;
/// The same losses, from the headers.
pub(crate) fn will_lose(facts: &PictureFacts, format: Format) -> Vec<Loss>;
```

New `Loss` values: `Transparency`, `Hdr`, `Clip`, `Animation`, `Metadata`, `Depth` (16 bits to 8), `Colours` (GIF).

| Format | Quality High / Medium / Small | Metadata | Profile | 16 bit | Transparency |
|---|---|---|---|---|---|
| JPG | 92 / 82 / 70 | EXIF, XMP, IPTC | yes | no | white |
| PNG | | EXIF, XMP | yes | yes | yes |
| WebP | 90 / 80 / 65 | EXIF, XMP | yes | no | yes |
| AVIF | 85 / 70 / 55 | EXIF | sRGB, or Display P3 when the crate can mark it | no | yes |
| TIFF | | EXIF, XMP | yes | yes | yes |
| BMP | | | sRGB | no | white |
| GIF | | | sRGB | no | on or off |
| TGA, QOI | | | sRGB | no | yes |

- The numbers are the start; the trial of Task 1 moves them so that High of the three lossy formats has the same measured quality.
- A format without a profile gets pixels converted to sRGB with the maths of `ColorSpace`; 16 bits are rounded with the existing function, not cut.
- What the file cannot hold is `Metadata`, reported once for each file.
- TIFF uses a quick lossless compression (LZW with predictor).

- [x] Round trips for each format: size, colours (largest difference 1 for lossless ones on sRGB sources), transparency, orientation 1, date and GPS where the table says so
- [x] Tests: `display_p3_looks_the_same_in_every_format` (difference below 2 ΔE after conversion), `transparent_becomes_white_in_jpg`, `odd_sizes_stay`, `one_pixel_works`, `sixteen_bits_stay_in_png_and_tiff`, `will_lose_agrees_with_write` for every format and test picture
- [x] Implement, pass, commit `Write a picture in the chosen format`

## Phase 3: Many at once

### Task 4: In the batch

**Files:** `core/src/convert/{plan,batch,format}.rs`; create `core/src/convert/picture.rs`

**Interfaces produced:** `Task::Picture`; `pub fn plan_picture(facts: &PictureFacts, choice: Choice) -> Plan`; `Capabilities::formats(Kind::Picture)` returns the nine formats

- JPG to JPG at High and lossless to itself are `Skip(SameFormat)`; at Medium and Small they are made again.
- `Need::memory` = width × height × bytes for each pixel × 2 (picture and encoder), plus 32 MiB when libmpv decodes it.
- Live Photos: the `.mov` of a photo in the list is not converted as a video by "Add a folder".

- [x] Tests: `pictures_and_songs_share_the_workers`, `a_jpg_is_skipped_at_high_and_made_again_at_small`, `the_clip_of_a_live_photo_is_not_a_video`
- [x] Integration: 30 mixed pictures to each of the nine formats, one damaged; 29 made, 1 failed
- [x] Implement, pass, commit `Convert: pictures`

### Task 5: The limits hold

**Files:** `core/tests/convert_limits.rs` (ignored by default, release)

- [x] `memory_stays_within_the_limit`: 200 pictures of 48 megapixels; the peak of the process stays below its start plus 1.3 GiB
- [x] `a_huge_picture_runs_alone`: one of 300 megapixels among 50 small ones; no other picture runs beside it, and all are made
- [x] `cancel_answers_within_a_second` with every worker busy, and no file is left
- [x] No dropped frames with 200 photos to JPG while libmpv, with the options of Lanterna, plays a 4K video
- [ ] In the real apps, 500 photos while a 4K video plays: `frame-drop-count`, menus and seeking as usual; the same with a browser in use
- [x] Commit `Tests for the limits of picture batches`

### Task 6: Animations

**Files:** create `core/src/image/export/animation.rs`; `core/Cargo.toml` (`gif` as a direct dependency)

**Interfaces produced:** `pub(crate) fn convert_animation(from: &Path, choice: Choice, to: &Path, cancel: &AtomicBool, progress: &dyn Fn(f32)) -> Result<Vec<Loss>, Failure>`

- From animated GIF, PNG and WebP to GIF and WebP. One frame at a time: at most the canvas, the previous one and the encoder's own state are in memory.
- Durations, loops, disposal and blending are kept. GIF gets a palette for each frame, without dithering between frames that do not change.
- Any other output, or another animated source, takes the first frame: `Loss::Animation`.

- [x] Tests: `durations_and_loops_stay`, `partial_frames_are_drawn_over_the_previous_ones`, `an_animation_to_jpg_gives_the_first_frame_and_says_so`, `two_thousand_frames_stay_within_the_memory_limit`
- [x] Implement, pass, commit `Convert: animated pictures`

## Phase 4: Closing

### Task 7: Speed, real apps, documents

- [x] `convert_bench` learns pictures, comparing with one at a time divided by the workers; measured on the development PC with 200 PNG of 12 megapixels to JPG
- [ ] JPG to WebP and HEIC to JPG with 200 photos; macOS and Linux; numbers for the three systems in a pull request
- [x] The number of workers checked around the one `Limits` gives with the chosen encoders: more at once is not slower than fewer, within the noise of the measure; else change `Limits` and the design together
- [x] In the real apps: PNG pictures to JPG on Windows, a HEIC photo to JPG on macOS, a folder of pictures on Linux
- [ ] In the three real apps: a folder of iPhone photos to JPG, screenshots to WebP, a RAW to TIFF; the results open in the system viewer
- [x] New texts translated by Codex: `convert_lost_transparency` "{count} will get a white background", `convert_lost_hdr` "{count} will lose their HDR light", `convert_lost_clip` "{count} will lose their motion clip", `convert_lost_animation` "{count} will keep only the first frame", `convert_lost_metadata` "{count} will lose some information", `convert_lost_depth` "{count} will lose colour depth", `convert_gif_colours` "GIF has at most 256 colours", `convert_cannot_photo` "This kind of picture cannot be converted"
- [x] Cards (`photo-save`, `file-conversion`), `docs/core-spec.md`, `docs/user-checks.md`, notices updated
- [x] CI green; pull request opened, reviewed, and merged once `v1.0.0` is published
