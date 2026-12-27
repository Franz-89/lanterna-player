# File Conversion 5: Size of Pictures and Videos

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** the Convert panel offers a size for pictures and for videos: the original one, 4K, 1080p, 720p or one from a list.

**Architecture:** `core/src/convert/size.rs` holds the rule of the size, used by planning, pictures, videos, settings and panel. The three apps get no rule of their own: they forward what the panel says to one method of the session in core.

**Tech stack:** Rust core, FFmpeg `scale`, Swift and UniFFI on macOS, GTK4 on Linux, Win32 on Windows.

**Spec:** `docs/superpowers/specs/2026-12-27-convert-size-design.md`

**Order:** step 1 first. Then steps 2, 4 and 5 at the same time, each in its own worktree. Step 3 after step 2. Step 6 last.

**Branches:** each step has the branch `initial-development-convert-size-step<N>-<slug>` and a PR into `initial-development-convert-size`, reviewed by a fresh agent, then merged with a merge commit. CI does not run on these PRs, so the checks run on the Mac; it runs on the last PR, into `initial-development`.

**Global constraints**

- All logic is in core. An app only draws and forwards; a rule found in an app during this work moves to core.
- The size is the longest side as the picture is seen. Never larger than the source, proportions kept.
- With `Size::Original` every plan, `ffmpeg` argument and output byte is what it was: the existing tests pass with no change to what they expect, apart from the new field.
- The sizes of Custom: 320, 480, 640, 800, 1024, 1200, 1280, 1600, 1920, 2048, 2560, 3000, 3840, 5120, 7680.
- No new dependency unless the measures of step 2 ask for one; then its licence is compatible with GPL-3.0-or-later, and the notices, the lockfiles and `linux/flatpak/cargo-sources.json` follow.
- Code, comments, commits and cards are in English and never name a plan, a step or a PR.
- Every step updates the cards of the files it changes (`AGENTS.md`, "Keep cards current").
- Checks of every step: `cargo fmt --check`, `cargo clippy -p lanterna-core --all-targets -- -D warnings`, the core tests of what changed.

**Review focus**

- **A folder with small and large JPGs, 1080p, High:** the large ones are made smaller, the small ones are "already in this format" (step 2).
- **A phone video filmed upright, 1080p:** 1080 x 1920 stays as it is, 2160 x 3840 becomes 1080 x 1920, upright (step 4).
- **A PNG logo with transparency made smaller:** no dark or light halo at the edges (step 2).
- **A panorama of 20000 x 1000 pixels to 720p, and a picture 1 pixel high:** no side becomes 0 (steps 1 and 2).
- **Settings written by a newer or older version, or by hand (`custom:0`, `custom:abc`):** Original, with format and quality untouched (step 1).

## Step 1: The size in core

**Files:** create `core/src/convert/size.rs` and `size/tests.rs`; modify `core/src/convert.rs`, `convert/format.rs`, `convert/session/planning.rs`, `convert/plan.rs` (`Loss`), `core/src/settings.rs`, `core/src/panels/text.rs`, `core/src/panels/convert/sections.rs` (`loss_id`), `shared/i18n/*.toml`, `macos/ffi/src/settings.rs` and what mirrors `Loss` in the apps, if anything does.

**Produces**

```rust
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Size { #[default] Original, Uhd, FullHd, Hd, Custom(u32) }
impl Size {
    pub const STEPS: [u32; 15];
    pub const fn longest(self) -> Option<u32>;            // None for Original
    pub fn fit(self, size: (u32, u32)) -> Option<(u32, u32)>; // None when nothing changes
    pub fn smaller(self) -> Option<Size>;                 // the step before, as Custom
    pub fn larger(self) -> Option<Size>;
    pub fn custom(self) -> Size;                          // Custom at the longest side of now, 1600 from Original
    pub fn id(self) -> String;                            // "original", "4k", "1080p", "720p", "custom:1600"
    pub fn from_id(id: &str) -> Option<Size>;             // custom only with a value of STEPS
}
pub struct Choice { pub format: Format, pub quality: Quality, pub size: Size }
impl Format { pub fn has_size(self, kind: Kind) -> bool }  // pictures: all; videos: video formats and GIF; audio: none
impl Choice { pub fn size_for(self, kind: Kind) -> Size }  // Original where has_size is false
Session::set_size(&mut self, kind: Kind, size: Size)       // recounts, like set_quality
Loss::Size                                                 // the file keeps its own size
```

- [x] Tests of `fit`: (4032, 3024) FullHd gives (1920, 1440); (2160, 3840) FullHd gives (1080, 1920); (1920, 1080) FullHd gives `None`; (800, 600) Uhd gives `None`; (20000, 1000) Hd gives (1280, 64); (5000, 1) Hd gives (1280, 1); sides are rounded to the nearest and at least 1
- [x] Tests of the steps: 1600 larger is 1920, FullHd smaller is Custom(1600), 320 has no smaller, 7680 no larger
- [x] Tests of `id` and `from_id` for each value; `custom:0`, `custom:abc`, `custom:1733` and an empty text give `None`
- [x] Implement `size.rs`, the field of `Choice`, `has_size`, `size_for`, `set_size`
- [x] Settings: keys `convert_picture_size` and `convert_video_size`, default `original`; a text that cannot be read is Original and is kept as it is until the choice changes, as `keep_convert` does. Tests for both, and for a file with no such keys
- [x] The two keys in the settings of the macOS bridge
- [x] `Loss::Size` with the text `convert_lost_size`, and all the texts below in the ten languages (names follow the ids already there)
- [x] Checks, cards, PR, review, merge

| id | en | it | es | fr | de |
|---|---|---|---|---|---|
| convert_size | Size | Dimensioni | Tamaño | Dimensions | Größe |
| convert_size_original | Original | Originali | Original | D’origine | Original |
| convert_size_custom | Custom | Personalizzate | Personalizado | Personnalisées | Eigene |
| convert_size_longest | Longest side: {count} px | Lato lungo: {count} px | Lado más largo: {count} px | Grand côté : {count} px | Längste Seite: {count} px |
| convert_size_smaller | Smaller | Più piccole | Más pequeño | Plus petites | Kleiner |
| convert_size_larger | Larger | Più grandi | Más grande | Plus grandes | Größer |
| convert_lost_size | Kept at their own size: {count} | Restano alle loro dimensioni: {count} | Conservan su tamaño: {count} | Gardent leurs dimensions : {count} | Behalten ihre Größe: {count} |

| id | pt-BR | ru | zh-Hans | ja | ko |
|---|---|---|---|---|---|
| convert_size | Tamanho | Размер | 尺寸 | サイズ | 크기 |
| convert_size_original | Original | Исходный | 原始 | 元のまま | 원본 |
| convert_size_custom | Personalizado | Другой | 自定义 | カスタム | 사용자 지정 |
| convert_size_longest | Lado maior: {count} px | Длинная сторона: {count} пикс. | 最长边：{count} 像素 | 長辺：{count} px | 긴 변: {count}px |
| convert_size_smaller | Menor | Меньше | 更小 | 小さく | 더 작게 |
| convert_size_larger | Maior | Больше | 更大 | 大きく | 더 크게 |
| convert_lost_size | Mantêm o tamanho original: {count} | Останутся в исходном размере: {count} | 保持原始尺寸：{count} | 元のサイズのまま：{count} | 원래 크기로 유지: {count} |

## Step 2: Still pictures

**Files:** create `core/src/image/export/resize.rs` and its tests; modify `convert/picture.rs`, `image/export/read.rs`, `image/export.rs`, and `image/save/exif.rs`, `xmp.rs` only where the dimensions ask for it.

**Consumes:** `Size::fit`, `Choice::size_for`.
**Produces:** `resize::shrink(pixels: PixelBuf, to: (u32, u32), transfer, cancel: &AtomicBool) -> Result<PixelBuf, Failure>` with `transfer` the curve of the picture's colour space; rows split so that step 3 can use it on a canvas.

- [x] Tests of `shrink`: lines one pixel wide, black and white, halved, give the average in linear light (188 in sRGB, within 1), not 128; opaque red beside transparent green gives red at the edge; an even colour stays exactly the same at 8 and 16 bits; a set cancel ends it with `Failure` as elsewhere
- [x] Measure the candidates (own separable filter, `image::imageops`) on 12 and 48 megapixels to 1920, in release, one thread; kept an own Lanczos3 filter: no rings on a zone plate and even near a ratio of 1 (times in the PR)
- [x] Implement `shrink`; it runs after decoding and after the checks on the source, before `carry`, so EXIF, XMP and the other dimensions say the new size. DPI stays. Pixel values of a panorama (GPano) are scaled with it
- [x] Planning: skip only when `fit` gives `None`; `fits`, the bytes of BMP and TGA and the writing memory use the new size, the reading memory the size of the source plus what `shrink` holds. An unknown size is never skipped and is settled after decoding
- [x] Tests of the plan: a 4032 x 3024 JPG at High to JPG FullHd is `Work`; an 800 x 600 one is `Skip(SameFormat)`; a PNG to PNG is `Work` when larger; a picture 20000 wide to WebP FullHd is not refused
- [x] Round trips: each format, 8 and 16 bits, transparent, Display P3, turned by EXIF: size, orientation 1 and dimensions in the metadata read back
- The memory test of `convert_limits` runs on Windows only: peaks measured on macOS instead, with `one_picture_to_measure` and `PEAK_SIZE` (figures in the PR)
- [x] Checks, cards, PR, review, merge

## Step 3: Animated pictures

**Files:** modify `core/src/image/export/animation.rs`, `convert/picture.rs` (`animation_memory`), their tests.

**Consumes:** `resize::shrink`.

- [x] Tests: GIF to GIF, WebP to WebP and APNG to WebP at `Custom(320)`: size, number of frames, total duration and loops kept; transparent parts stay transparent; an animation within the size is skipped as before
- [x] Scale the whole canvas of each frame before the transparency of the GIF is decided; both writers then work as they do
- Memory: source canvas and new canvas are counted; the test of two thousand frames runs on Windows only, so a peak was measured on macOS instead (figures in the PR)
- [x] Checks, cards, PR, review, merge

## Step 4: Videos

**Files:** modify `core/src/convert/video.rs`, `video/args.rs`, `video/quality.rs`, `video/gif.rs`, `convert/read.rs` (shape of the pixels, if missing), their tests, `core/tests/convert.rs`.

**Consumes:** `Size::fit`, `Choice::size_for`, `Loss::Size`.
**Produces:** the encoded size in `VideoEncode`, even sides, used by all that follows.

- [x] Tests of the plan: 3840 x 2160 HEVC MP4 at High to MP4 FullHd is encoded at 1920 x 1080 with its AAC sound copied; a 1920 x 1080 one is skipped as before; 2160 x 3840 and 3840 x 2160 turned by 90 give 1080 x 1920 as seen; sound formats ignore the size; a video whose pixels are not square is measured as it is seen
- [x] Tests of the arguments: `scale` stands after the turns and after the colours are set, and before the pixel format; with Original the arguments are the same as today, byte for byte
- [x] Encoder limits, threads, memory, pixels a second and the matrix for RGB use the new size; the choice of decoder and of the lane keep the size of the source
- [x] The bitrate cap and the guess of the bytes shrink with the area; tests with exact values
- [x] A source that cannot go through the scaler (`colour.unscaled`) keeps its size and says `Loss::Size`
- [x] GIF from a video: at most 480 wide and within the size
- [x] Real conversions with `samples/`: 1080p to 720p, HDR10 2160p to 1080p (still HDR), turned, 360 degrees (still a sphere, `sphere` read back), an MKV with image subtitles (PGS and VobSub made with `ffmpeg`, looked at in a frame of mpv). What a sample is missing for is said in the PR
- [x] Checks, cards, PR, review, merge

## Step 5: The panel and the three apps

**Files:** modify `core/src/panels/convert.rs`, `panels/convert/sections.rs`, their tests, `convert/session.rs`; `windows/src/panels/convert/ui.rs`, `linux/src/panels/convert/ui.rs`, `macos/ffi/src/convert.rs` and Swift only if a part is not drawn as it should.

**Consumes:** `Size`, `Format::has_size`, `Session::set_size`, the texts of step 1.
**Produces**

```rust
Part::Size(Kind, usize)          // Original, 4K, 1080p, 720p, Custom
Part::SizeStep(Kind, bool)       // true: larger
Outcome::Size(Kind, Size)        // for both parts
BlockId::Size(Kind), BlockId::SizeLongest(Kind)
Session::take(&mut self, outcome: &Outcome) -> bool // Choose, Quality and Size; false for the others
```

- [x] Tests: the row is there for PNG and MP4, for GIF from a video, not for audio nor for a sound format of a video; under it the line of the longest side with any size but Original; the two step buttons only with Custom, each off at its end of the list
- [x] Tests of the keys: Left and Right move over the sizes as over the formats; Tab reaches the steps; the focus stays on a step button after a press, also when it becomes unavailable
- [x] Tests of the spoken names: heading, "Size" and the button; the step buttons say what they do and the size they leave
- [x] Layout as the format grid, so that long words in the ten languages wrap in rows and never clip; test with the widest language at the narrowest panel
- [x] `Session::take` replaces the arms of format and quality in the three apps
- [x] The Mac app and the Linux app build and their tests pass; the Windows crate passes clippy for its target from the Mac
- [x] Checks, cards, `docs/agent/domain/parity-matrix.md` if a difference stays, PR, review, merge

## Step 6: Everything together

- [x] All core tests, the panel tests of the Mac app and of the Linux app (what fails on this Mac fails without this work too; the whole Swift suite is left to CI)
- [x] The Mac app tried live, in an isolated copy: a mixed list, each size, Custom with pointer and keyboard, a batch, reopening the app
- [x] The Linux app tried in a container or in the VM, same list
- [x] `docs/user-checks.md` and the three app specs say what the size does; what needs a real Windows PC is listed there
- [x] The cards checked with `python3 tools/agent_docs.py check --uncovered core windows macos linux shared libmpv site video tools .github`
- The pull request of this step and the one into `initial-development` are followed on GitHub.
