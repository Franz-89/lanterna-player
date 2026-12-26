# File Conversion 2: Audio Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** songs and the sound of videos become MP3, M4A, FLAC, ALAC, Opus, OGG, WAV or AIFF, with tags and cover.

**Architecture:** the FFmpeg builds of the three systems gain every encoder and muxer that audio and video conversion need, in one rebuild. `core/src/convert/audio.rs` turns the facts of a file and a choice into `ffmpeg` arguments.

**Tech stack:** FFmpeg 9.1 (LGPL), LAME, Opus, Ogg, Vorbis, SVT-AV1, Rust.

**Spec:** `docs/superpowers/specs/2026-12-24-file-conversion-design.md`

## Global Constraints

- Those of `2026-12-24-conversion-1-base-plan.md`, all of them. That plan is finished before this one starts.
- LGPL-2.1-or-later as a whole: no `--enable-gpl`, `--enable-version3`, `--enable-nonfree`. The existing checks of the scripts stay.
- Every new library is pinned with version, URL and SHA-256, and its sources and licence are published as for the present ones.
- If an installer grows by more than 10 MB, stop and ask the owner. SVT-AV1 is the first candidate to leave.
- The new Windows binaries are published as pre-releases `libmpv-bin-<n>` and `libmpv-sources-<n>`, always both. The owner authorised it on 2026-12-24.

## Review Focus

- **Tags with accents, Japanese, line breaks, `=` or `;`:** the same text in the new file, also through the metadata file of Opus and OGG (test in Task 4).
- **An album of FLAC with a 5 MB cover in each file:** Opus and OGG keep it and the batch stays fast (test in Task 4, time in Task 6).
- **A 5.1 file, a mono memo, 8 kHz or 192 kHz sound:** every format gives a file that plays (test in Task 3).
- **An audiobook of 20 hours in M4B with chapters:** chapters stay in M4A, the progress moves, the estimate is right (test in Task 3).
- **A video with no sound, or whose default track is not the first:** refused with the reason, or the right track taken (test in Task 5).

## Phase 1: FFmpeg on the three systems

What all three gain:

- encoders: `libmp3lame,flac,alac,libopus,libvorbis,pcm_s24le,pcm_s16be,pcm_s24be,movtext,gif,libsvtav1`
- muxers: `mp3,flac,ipod,opus,ogg,aiff,matroska,mov,webm,gif,image2pipe`
- Linux Flatpak also `webvtt` (encoder and muxer) and `mp4`
- libraries: `--enable-libmp3lame --enable-libopus --enable-libvorbis --enable-libsvtav1`

### Task 1: Windows build

**Files:** `libmpv/build-libmpv.sh` (pins near :94, options near :238 and :263, `steps`, `key_of`, licence copies, README table, source archives, required lists near :605), `libmpv/COMPONENTS.txt`, `windows/installer/THIRD-PARTY-NOTICES.txt`

- Static libraries inside `avcodec`, so no new DLL and the import check stays as it is. SVT-AV1 with its assembly (needs `nasm`), encoder only, no apps.

- [x] Note the present size of the installer and of the installed files
- [x] Add the libraries; add the new encoders and muxers to the lists the script requires
- [x] Build; `ffmpeg -encoders` and `-muxers` list every new name; the LGPL check passes
- [x] Start time of the app and of `ffmpeg -version`, five runs each, before and after: no measurable change
- [x] Growth of the installer written in the pull request (measured: +2,975,232 bytes); under the 10 MB at which to ask
- [x] Publish the binaries and sources, and update the pins in `ci.yml` and `release.yml`
- [x] Commit `libmpv for Windows: encoders for conversion`

### Task 2: macOS and Linux builds

**Files:** `macos/tools/build-deps.sh` (pins, options near :289, steps, `--package-sources`, licences, README), `macos/THIRD-PARTY-NOTICES.template.txt`, `.github/workflows/release.yml` (count of source archives), `linux/flatpak/io.github.franz_89.lanterna-player.yml` and its notices

- macOS: universal, both architectures with assembly. Flatpak: LAME and SVT-AV1 as modules with `archive`, `sha256` and licence, as libass; Opus, Ogg and Vorbis from the GNOME runtime when it has their headers.

- [x] Build macOS; list encoders and muxers on both architectures
- [x] Package the sources of the macOS build in a dry run of the Release workflow, once 1.0.0 is out
- [x] Build the Flatpak; same check inside the sandbox
- [x] Growth of the DMG (measured: +6,850,865 bytes) and of the Flatpak (+146,350 bytes) written in the pull request; under 10 MB
- [x] Commit `macOS and Flatpak: encoders for conversion`

## Phase 2: Audio in core

### Task 3: Every format

**Files:** `core/src/convert/audio.rs`, `core/src/convert/plan.rs`, `core/src/convert/format.rs`

**Interfaces:**
- Consumes: `plan_media`, `MediaFacts`, `Choice`, `Capabilities`, `Lane::Light` from plan 1
- Produces: `pub(crate) fn sound_args(track: &AudioFacts, codec: &AudioCodec, channels: u8, choice: Choice, container: Format) -> Sound`, with `pub(crate) struct Sound { pub args: Vec<OsString>, pub copied: bool, pub lost: Vec<Loss>, pub bits_per_second: u64 }`, used again by the video plan; new `Loss::Channels`

| Format | Encoder and muxer | High | Medium | Small | Copied at High |
|---|---|---|---|---|---|
| MP3 | `libmp3lame`, `mp3`, `-id3v2_version 3` | `-q:a 0` | `-q:a 2` | `-q:a 5` | MP3 |
| M4A | `aac`, `ipod`, `+faststart` | 256k | 192k | 128k | AAC |
| Opus | `libopus`, `opus` | 192k | 128k | 80k | Opus |
| OGG | `libvorbis`, `ogg` | `-q:a 8` | `-q:a 6` | `-q:a 3` | Vorbis |
| FLAC | `flac`, level 5 | | | | FLAC |
| ALAC | `alac`, `ipod`, `+faststart` | | | | ALAC |
| WAV | `pcm_s16le` or `pcm_s24le`, `wav`, `-rf64 auto` | | | | PCM of the same kind |
| AIFF | `pcm_s16be` or `pcm_s24be`, `aiff`, `-write_id3v2 1` | | | | PCM of the same kind |

- Bitrates are for stereo; other layouts scale by channels ÷ 2. MP3 takes at most two channels (`-ac 2`, `Loss::Channels`) and 48 kHz. AAC takes at most 96 kHz. FLAC and ALAC keep `depth`.
- A file in the chosen format: skipped at High and in lossless formats, made again at Medium and Small.
- Always `-threads 1`: the workers give the parallelism.

- [x] Table tests on arguments: `each_format_has_its_encoder_and_muxer`, `a_format_that_fits_is_copied_at_high_only`, `five_channels_become_two_in_mp3_and_it_is_said`, `high_sample_rates_are_lowered_only_where_needed`, `twenty_four_bits_stay_in_lossless_formats`
- [x] Round trips in `core/tests/convert.rs`: a generated song (44.1 kHz stereo), mono 8 kHz, 5.1 at 48 kHz and 24-bit 192 kHz into the eight formats; duration within 0.1 s, channels and rate as the table says. Lossless ones give identical samples (`-f md5` of the decoded sound)
- [x] `an_m4b_keeps_its_chapters` in M4A; reported as lost where the format has none
- [x] Implement, pass, commit `Convert: every audio format`

### Task 4: Tags and covers

**Files:** create `core/src/convert/cover.rs`; modify `core/src/convert/audio.rs`

**Interfaces produced:** `pub(crate) fn vorbis_picture(image: &[u8], mime: &str, width: u32, height: u32) -> String` (base64 of a FLAC picture block, type 3); `pub(crate) fn metadata_file(picture: &str) -> String` (`;FFMETADATA1`, with `=`, `;`, `#`, `\` and line breaks escaped)

- MP3, M4A, ALAC, FLAC, AIFF: `-map 0:<cover> -c:v copy -disposition:v attached_pic`. M4A and ALAC take only JPEG and PNG.
- Opus and OGG: one short `ffmpeg` run takes out the cover (`-map 0:<cover> -c copy -f image2pipe -`), at most 10 MB; then `-i <metadata file> -map_metadata 0 -map_metadata:s:a 1:g`. This is the only case with a second program for a file, and only when there is a cover. The covers of the last 8 files are remembered by content, so an album encodes its picture block once.
- Ogg keeps tags on the stream and other formats on the file: `-map_metadata:s:a 0:g` or `-map_metadata 0:s:a:<n>` as the source needs.
- WAV: `Loss::Cover`.

- [x] Unit tests: `the_picture_block_is_the_one_of_the_flac_format` (bytes of a 1×1 PNG), `special_characters_are_escaped`
- [x] Round trip for every pair of FLAC, MP3, M4A and Opus into the eight formats: title, artist, album, track number and date equal, with the text `Città = "già"; 日本語 #1`; the cover has the same bytes wherever it is kept
- [x] Implement, pass, commit `Convert: tags and covers`

### Task 5: The sound of a video

**Files:** `core/src/convert/{plan,session,format}.rs`

**Interfaces produced:** `Session::set_open_file(&mut self, path: &Path, audio_ff_index: Option<i64>)`; a video group offers the audio formats

- Track: the one being heard for the open file, otherwise the default one, otherwise the first.
- `Lane::Light`, also when copied: reading is short compared with the wait for the copy lane.

- [x] Tests: `the_track_being_heard_is_taken`, `the_default_track_is_taken_for_other_files`, `a_silent_video_is_refused`, `video_and_song_with_one_name_get_two_names`
- [x] Pass the open file from the three apps, commit `Convert: the sound of a video`

## Phase 3: Closing

### Task 6: Speed, real apps, documents

- [x] `convert_bench` in release on 60 FLAC of 4 minutes to MP3, M4A and Opus on the development PC: ratio 0.97 to 1.02
- [ ] The same to OGG, and with covers to Opus (ratio at most 1.15); macOS and Linux; numbers for the three systems in a pull request
- [x] The number of workers checked with LAME on the development PC: the number `Limits` gives is within 5% of the best
- [ ] The same with AAC and Opus, and on a Mac with efficiency cores
- [x] In the real Windows app: an album to MP3, an audiobook to M4A, the sound of a film; in the macOS app the sound of a film to M4A
- [ ] An album and an audiobook on macOS, the three on Linux; the files open in another player (Windows Media Player, Music, a phone)
- [x] Texts `convert_lost_channels` ("{count} will become stereo") translated by Codex; cards, `docs/core-spec.md`, `docs/user-checks.md` updated
- [x] CI green; pull request opened, reviewed, and merged once `v1.0.0` is published
