---
type: Agent Card
title: Cast HLS index and playlists
description: Container keyframe index reader (MP4/MOV and Matroska/WebM) without decoding and VOD HLS media and multivariant playlist builders.
tags: [cast, hls, keyframes, mp4, matroska]
status: active
source_kind: agent-written
timestamp: 2026-12-25T13:46:14+01:00
covers: [core/src/cast/hls.rs, core/src/cast/hls/**, core/tests/cast_hls.rs]
src_hash: 8715e644886e
---
PURPOSE: build complete VOD HLS playlists immediately from the container's own index without decoding frames, so future HLS casting knows exact segment boundaries, durations and seek targets before producing any segment.
ENTRY: `core/src/cast/hls.rs` (`read_keyframes`, `read_keyframes_reader`, `MediaPlaylist`, `MultivariantPlaylist`, `StreamVariant`, `SubtitleRendition`, `rfc6381_codecs`, `rfc6381_codecs_with_index`)
FLOW:
1. `read_keyframes` / `read_keyframes_reader` sniffs magic bytes (Matroska `0x1A45DFA3` or MP4 top-level box types) and dispatches to the container reader; other formats return `IndexError::UnsupportedContainer`.
2. MP4/MOV (`hls/mp4.rs`): reuses the box walker of `common::binary` (`bmff::{box_header, children}`, `read_at`, `bytes::be32`, and `bmff::tables` for the sample tables and the edit list; features/binary-readers) to find `moov` and pick the main non-cover `vide` track (`tkhd` enabled + multi-sample priority), plus `avcC`/`hvcC` and `soun` track `esds`/unparameterized tags. Non-fragmented: walks `stss` (or all samples when `stss` is absent) through `stts` and signed `i32` `ctts` (v0 and v1), sorts `raw_pts`, and applies `elst` (binary-searching sorted `raw_pts` and aligning each active edit to the earliest kept sample PTS in presentation order) to yield exact `Duration` presentation times. Fragmented (`moof`/`mvex`): uses `mfra`/`mfro`/`tfra` when present, else a single flat `sidx` covering the declared duration (`starts_with_SAP == 1`, `SAP_type` 1..=3), rescaling `sidx` timestamps into `media_timescale` when `elst` is non-empty; hierarchical or partial indexes return `IndexError::NoIndex`.
3. Matroska/WebM (`hls/matroska.rs`): reuses `video360::projection::matroska` (`find_segment`, `ebml_at`, `ebml_iter`, `seek_head_entries`, `uint`, `float`, `ID_CODEC_ID`, `ID_CODEC_PRIVATE`), stops before the first `Cluster`, resolves `Info`, `Tracks` and `Cues` directly or via `SeekHead` (following up to 4 secondary `SeekHead` entries), filters `CuePoint` entries by the main video `TrackNumber`, and scales `CueTime` by `TimestampScale`. Unknown-size `Segment`, missing `Cues`, or `Cues` exceeding `MAX_KEYFRAMES` returns `IndexError::NoIndex`.
4. `MediaPlaylist::copied`: requires `keyframes[0] <= FIRST_KEYFRAME_TOLERANCE` (10 ms) so segment 0 starts at zero with a keyframe at or before its first picture (later first keyframes return `None` so the caller re-encodes), and groups keyframes up to `COPY_MAX_SEGMENT` (4.05 s, allowing 4.004 s NTSC GOPs) while keeping longer gaps intact; `MediaPlaylist::transcoded`: validates segment count (`<= MAX_SEGMENTS` 1_000_000) before allocating fixed 2 s segments with a shorter last one.
5. `MediaPlaylist::render`: emits `#EXTM3U`, `#EXT-X-VERSION` (6 with `#EXT-X-MAP`, 3 without), ceiling `EXT-X-TARGETDURATION`, `EXT-X-PLAYLIST-TYPE:VOD`, `#EXTINF` durations summing to `duration`, and `#EXT-X-ENDLIST`. `segment_at` / `segment_index_at` reject `time >= duration` (`None`); `segment` / `segment_time` map indices.
6. `MultivariantPlaylist::render` + `StreamVariant::from_plan_with_index`: emits `#EXT-X-INDEPENDENT-SEGMENTS` only when `independent_segments` is true, `#EXT-X-MEDIA:TYPE=SUBTITLES` for WebVTT renditions, and `#EXT-X-STREAM-INF` with `BANDWIDTH` (conservative 2.0x peak factor over average for copied video without segment sizes), `CODECS` derived strictly from real container config (`avcC`/`hvcC`/`esds`/`CodecPrivate`, omitting when unknown — never guessed), `RESOLUTION` and `FRAME-RATE`.
DATA: `KeyframeIndex { keyframes: Vec<Duration>, duration: Option<Duration>, video_codec: Option<String>, audio_codecs: Vec<Option<String>> }`; `Segment { index, start: Duration, duration: Duration }`; `IndexError::{Io, UnsupportedContainer, NoIndex}`.
CONTRACT: pure core module under `cast::hls`; no HTTP server routes or segment generation yet.
RULES:
- Every read and allocation is bounded (`MAX_INDEX_BOX_BYTES` 32 MiB, `MAX_SMALL_BOX_BYTES` 1 MiB, `MAX_KEYFRAMES` 1_000_000, `MAX_SEGMENTS` 1_000_000, `MAX_MP4_SAMPLES` 10_000_000, `MAX_TABLE_ENTRIES` 2_000_000, edit-list work budget) with checked arithmetic; media payloads (`mdat`, `Cluster`) are never scanned, so >4 GB files (`co64`, 64-bit box/EBML sizes) index in sub-millisecond reads.
- `MediaPlaylist::copied` keeps segment 0 starting at `Duration::ZERO` (refusing `keyframes[0] > 10 ms`) and `cuts` from `keyframes[1..] > 0` so segment 0 is never empty.
- Attribute strings in playlists strip `"`, `\r` and `\n`.
GOTCHAS:
- FFmpeg `mov_fix_index` aligns each active `elst` edit to the earliest kept sample PTS in presentation order (`min { pts | media_start <= pts < media_end }`), differing from the plain `pts - media_time` edit-list rule whenever `media_time` falls mid-frame or before the first sample's PTS (e.g. B-frame initial delay). Our edit-list mapper follows FFmpeg because FFmpeg cuts the segments, and computes that origin in presentation order (not decode order) so reordered B-frames match `ffprobe`.
- Many writers store negative composition offsets in version 0 `ctts` boxes and FFmpeg reads both v0 and v1 as signed `i32`, so `parse_ctts` keeps signed `i32` for both versions.
CHANGE: keyframe parsing → `core/src/cast/hls/mp4.rs` or `matroska.rs`; codec config → `core/src/cast/hls/codecs.rs`; playlist rules → `core/src/cast/hls/playlist.rs`. Verify: `cargo test -p lanterna-core --lib cast::hls` and `cargo test -p lanterna-core --test cast_hls`.
SEE: features/cast-http-transcode, features/cast-session, features/video-360
