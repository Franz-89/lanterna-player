# File Conversion 4: Video Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** videos become MP4, MKV, MOV, WebM or GIF: copied in moments when their streams fit, otherwise encoded with the graphics card, or with SVT-AV1 where there is none.

**Architecture:** the choice of hardware encoders leaves `cast` for a module used by both. `core/src/convert/video.rs` decides stream by stream between copy and encode, and builds one `ffmpeg` command for each file.

**Tech stack:** FFmpeg 9.1 as built by plan 2, AMF, NVENC, Media Foundation, VideoToolbox, VA-API, SVT-AV1, Rust.

**Spec:** `docs/superpowers/specs/2026-12-24-file-conversion-design.md`

## Global Constraints

- Those of `2026-12-24-conversion-1-base-plan.md`, all of them. Plans 1 and 2 are finished before this one starts.
- The `ffmpeg` arguments of casting stay identical, byte for byte: its tests pass without a change to what they expect.
- HDR is never turned into normal colours. A format that cannot keep it is not offered for that file, with the reason.
- SVT-AV1 at preset 8. Faster presets warn about visible defects.
- Every encoder gets an explicit quality for High, Medium and Small.
- One pass, one read of the source.
- Owner: NVIDIA must be possible, never necessary. NVENC is used when the card and its driver answer the probe; every format works without it. There is no NVIDIA card to try it on: its arguments are pinned by tests, and a failure falls back like any other encoder.

## Review Focus

- **An MKV with six audio tracks, ten subtitles (some as pictures) and fonts to MP4:** every audio track and text subtitle is there, the rest is named as lost (test in Task 4).
- **A phone video filmed upright, with a variable frame rate:** upright, sound in time to the end (test in Task 4).
- **A computer with no usable encoder, or an NVIDIA card that refuses the second session:** the batch ends all the same (test in Task 5).
- **A 4-hour film of 60 GB:** progress moves, cancel answers, no limit of time or of 4 GB in the file (test in Task 5).
- **HDR10, HLG and Dolby Vision films:** still HDR on an HDR screen, or refused with the reason (test in Task 3).

## Phase 1: Shared encoders

### Task 1: Encoders out of cast

**Files:** create `core/src/media/encoders.rs`, `core/src/media/encoders/{probe,tests}.rs`; modify `core/src/cast/plan.rs`, `core/src/cast/transcode/{args,probe}.rs`, `core/src/cast/mod.rs`, `core/src/lib.rs`

**Interfaces produced:** in `media::encoders`: `HwEncoder`, `HwSupport`, `EncoderCaps`, `OutVideo`, `Host`, `pixel_format`, `VAAPI_DEVICE`, `decode_args`, moved with their names; `pub fn shared_caps(ffmpeg: &Path) -> &'static EncoderCaps`, probed once for each run of Lanterna and used by casting too. `cast` re-exports what it exported.

- [ ] Move without changing any behaviour; `cast/transcode/tests.rs` and `cast/plan/tests.rs` pass with only their imports changed
- [ ] `shared_caps` starts when the panel opens, in the background, so that Convert does not wait for it
- [ ] Commit `Encoders in a module of their own`

### Task 2: Quality of each encoder

**Files:** create `core/src/convert/video/quality.rs`, `core/examples/video_quality.rs`

**Interfaces produced:** `pub(crate) fn quality_args(encoder: Encoder, out: OutVideo, ten_bit: bool, quality: Quality) -> Vec<OsString>`; `pub(crate) enum Encoder { Hardware(HwEncoder), SvtAv1 }`

Start values, constant quality rather than bitrate, with the fastest preset that keeps the target:

| Encoder | High | Medium | Small |
|---|---|---|---|
| AMF | `-rc cqp`, QP 20/22 | 25/27 | 30/32 |
| NVENC | `-preset p4 -rc vbr -cq 21` | 26 | 31 |
| VideoToolbox | `-q:v 65` | 50 | 38 |
| VA-API | `-rc_mode CQP -qp 21` | 26 | 31 |
| Media Foundation | `-rate_control quality -quality 80` | 65 | 50 |
| SVT-AV1 | `-preset 8 -crf 26` | 32 | 40 |

- Targets, on four clips of 10 s (film, grain, screen recording, sport) by SSIM: High at least 0.98, Medium 0.96, Small 0.93.
- High must not make files much larger than the source: `-maxrate` is 1.5 times the bitrate of the source, where the encoder accepts it with constant quality. Tried: AMF at QP 20/22 made 42 MB from a source of 24 MB.
- Tried on 2026-12-24: the options of AMF, Media Foundation and SVT-AV1 in the table are accepted, but AMF at 20/22 and Media Foundation at 80 made 7.0 and 8.5 MB from about 4 MB of source: expect to move High down. Compare AMF `-rc qvbr` too

- [ ] Measure on what is here: AMF, Media Foundation and SVT-AV1 on Windows, VideoToolbox on the Mac, VA-API if the Linux machine has it. NVENC keeps the start values and is written down as not tried
- [ ] Preset of each encoder: the fastest that reaches the target; times in the pull request
- [ ] Tests that pin the arguments for each encoder and level; commit `Constant quality for each video encoder`

## Phase 2: Stream by stream

### Task 3: Copy or encode

**Files:** create `core/src/convert/video.rs`; modify `core/src/convert/{read,plan,format}.rs`, `core/src/cast/media.rs` (only added fields)

**Interfaces:**
- Consumes: `MediaFacts`, `sound_args`, `EncoderCaps::best`, `quality_args`
- Produces:

```rust
pub struct VideoFacts { pub dolby_vision: Option<DolbyVision>, pub interlaced: bool, pub rotation: u16,
    pub attachments: usize, pub spherical: bool, pub bitrate: Option<u64> } // MediaFacts::video_facts
pub struct DolbyVision { pub profile: u8, pub has_base: bool }              // profile 5: no base
pub(crate) fn plan_video(facts: &MediaFacts, choice: Choice, caps: &Capabilities, encoders: &EncoderCaps) -> Plan;
```

- What is copied at High is the table of the design. ProRes is told apart from `Other` by adding it to the codec names read here, not to what casting decides.
- Encoder: for MP4, MKV and MOV H.264 by hardware; HDR takes HEVC 10-bit by hardware; otherwise SVT-AV1 10-bit for MP4 and MKV. WebM always SVT-AV1.
- `Refusal::NeedsHardware` (MOV without an encoder), `Refusal::Hdr` (MOV or GIF), `Refusal::DolbyVisionOnly` (profile 5 that would need encoding), `Refusal::Camera360` (`.insv`, `.osv`).
- Lane: `Copy` when no video is encoded, even if sound is; `Hardware`; `Processor`.
- Estimate of bytes: sum of the streams copied, plus target bitrate × seconds; for constant quality, the size of the source.

- [ ] Table tests: every video codec × MP4, MKV, MOV, WebM × High, Medium, with the expected `Copy` or encoder; HDR10, HLG, Dolby Vision 5 and 8.1; with and without hardware
- [ ] `medium_and_small_always_encode`, `the_reason_is_given_for_each_refusal`, `only_the_sound_is_encoded_when_only_the_sound_does_not_fit`
- [ ] Implement, pass, commit `Convert: copy or encode each stream`

### Task 4: The command

**Files:** `core/src/convert/video.rs`; create `core/src/convert/video/{args,subtitles}.rs`

- Everything is mapped by index: video, all audio, the subtitles that fit, attachments (MKV), chapters, metadata, languages, default and forced flags.
- Subtitles: MKV copies all, `mov_text` becomes SRT; MP4 and MOV take text as `mov_text` (`Loss::SubtitleStyle` from ASS); WebM takes WebVTT. Picture subtitles outside MKV: `Loss::PictureSubtitles`.
- MP4 and MOV: `-movflags +faststart`, HEVC tagged `hvc1`. Video encoded: `-fps_mode vfr`, `bwdif` when interlaced, the side made even with `crop`, rotation applied to the pixels. Copied: the rotation and 360° marks stay as they are.
- HDR10 colours, mastering display and content light go into the new file; Dolby Vision data that is dropped is `Loss::DolbyVision`.
- Decoding on the graphics card: `decode_args` of casting when it is quicker. On a 1080p H.264 clip it was not (4.6 s with the processor, 5.1 s with the card), so it is measured here on 4K HEVC and chosen by size and codec.
- A copy that `ffmpeg` refuses (broken timestamps, a stream the muxer rejects) is tried once more by encoding that file.

- [ ] Measure decoding on the card and on the processor for 1080p and 4K, H.264 and HEVC; write the rule and its numbers
- [ ] Round trips read back with `Reader`: `multi-audio-subs.mkv` to all formats (tracks, languages, chapters), `rotated-90.mp4` upright, `hevc10-hdr10-2160p.mp4` still HDR10, `mpeg2-interlaced.ts`, a clip with variable frame rate (sound and picture end within 50 ms of each other), an odd-sized clip
- [ ] `360-equirect-mono.mp4` copied to MKV and MP4 is still opened as 360°
- [ ] Implement, pass, commit `Convert: the command for a video`

### Task 5: Two on the graphics card, and what can go wrong

**Files:** `core/src/convert/{lanes,batch}.rs`

- If the encoder cannot be opened while another conversion uses it, the file waits and runs alone; the lane stays at one for the rest of the batch.
- If it fails alone, SVT-AV1 takes over for MP4 and MKV; for MOV the file fails with its reason. The summary says how many were encoded without the graphics card.
- While a video plays in Lanterna or is cast to a TV, the hardware lane runs one at a time.

- [ ] Tests with a fake runner: `a_refused_session_is_tried_again_alone`, `a_broken_encoder_falls_back`, `mov_without_an_encoder_fails_with_its_reason`, `playback_leaves_room_on_the_card`
- [ ] With real files: two 4K videos at once while a third plays, `frame-drop-count` no higher than without; the memory of the card does not run out
- [ ] A file over 4 GB made from a long generated source, by copy; cancel in the middle of it answers within a second
- [ ] Implement, pass, commit `Convert: two videos at once on the graphics card`

### Task 6: GIF from a video

**Files:** create `core/src/convert/video/gif.rs`

- One command: `fps=12,scale='min(480,iw)':-2:flags=lanczos,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=5:diff_mode=rectangle`, `-loop 0`, no sound.
- Offered up to 60 seconds; longer gives `Refusal::TooLongForGif`. `palettegen` holds the frames in memory: 60 s × 12 frames × 480 × 270 × 4 bytes is about 370 MB, which counts as `Need::memory`.
- `Lane::Processor`.

- [ ] Tests: `a_minute_is_accepted_and_61_seconds_are_not`, `a_small_video_is_not_enlarged`, `an_upright_video_stays_upright`, and a round trip (duration within 0.1 s, loops for ever)
- [ ] Implement, pass, commit `Convert: a GIF from a video`

## Phase 3: Closing

### Task 7: Panel and words

**Files:** `core/src/panels/convert.rs`, `core/src/convert/session.rs`, `shared/i18n/*.toml`, the three apps where they show it

- [ ] The video group says how many files are copied ("{count} without loss, in moments") once they are read
- [ ] Texts translated by Codex: `convert_copied` "{count} without loss", `convert_lost_subtitle_style` "{count} will lose the style of the subtitles", `convert_lost_picture_subtitles` "{count} will lose subtitles made of pictures", `convert_lost_dolby_vision` "{count} will lose Dolby Vision and stay HDR", `convert_no_hardware` "This computer cannot encode this format", `convert_hdr_refused` "This format cannot keep HDR", `convert_dolby_refused` "This Dolby Vision video can only be copied", `convert_gif_too_long` "GIF is for videos up to 60 seconds", `convert_camera_360` "Original 360° camera files cannot be converted", `convert_without_card` "{count} encoded without the graphics card"
- [ ] Commit `Convert: what the panel says about videos`

### Task 8: Speed, real apps, documents, opening the feature

- [ ] `convert_bench` on the three systems: 20 copies MKV to MP4, 6 encodes of 1080p, 2 of 4K; ratio at most 1.10; numbers in the pull request
- [ ] The number of videos at once checked at 1, 2 and 3 on the card, and at 1 and 2 with SVT-AV1 for 1080p and 4K; `Limits` and the design changed together if the numbers say so
- [ ] In the three real apps: a film MKV to MP4 by copy, an old AVI to MP4, an HDR video at Small, a WebM; the results play in the system player, on a phone and on the TV
- [ ] Linux without VA-API: MP4 through SVT-AV1 works, MOV says why not
- [ ] `README.md:7`, `docs/vlc-comparison.md` (lines 11, 80 and 168), `site/formats.html`, `site/compare.html` and their translations (Codex), `docs/core-spec.md`, the three app specs, `docs/user-checks.md`, the cards
- [ ] Ask the owner in which version "Convert…" becomes visible; then `convert::available()` returns true and the switch and its test are removed
- [ ] CI green; pull request opened, reviewed, and merged once `v1.0.0` is published
