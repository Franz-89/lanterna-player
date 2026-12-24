---
type: Agent Card
title: Binary readers and the ffmpeg runner
description: The one set of byte, box, EBML and JPEG readers that read untrusted media files, and the one runner for ffmpeg children.
tags: [mp4, bmff, ebml, jpeg, ffmpeg, process]
status: active
source_kind: agent-written
timestamp: 2026-12-24T17:36:26+01:00
covers: [core/src/common/binary.rs, core/src/common/binary/**, core/src/common/process.rs, core/src/common/process/**, core/src/common/srt_file.rs, core/src/common/srt_file/**]
src_hash: b1eca80158be
---
PURPOSE: every file reader of core (image metadata, motion photos, 360 detection, camera files, split recordings, cast HLS, RAW previews) walks untrusted bytes; one set of readers with explicit limits means a fix or a cap is made once. One runner starts every ffmpeg so each child is tied to the app the same way.
ENTRY: core/src/common/binary/bmff.rs `box_header`, `children`, `all_children`, `find_moov`, `mem_boxes`, `track_entry`, `movie_duration`; bytes.rs `Endian`, `be16/be32/be64/be_i32/le32`; ebml.rs `ebml_at`, `find_segment`, `ebml_iter`; jpeg.rs `marker`; binary.rs `read_at`. core/src/common/process.rs `run_capture`, `run_pipe_cancellable`, `run_pipe_spawned`, `run_stderr_cancellable`, `CANCELLED`; process/pcm.rs `pcm_args`; process/children.rs `set_child_hook`; srt_file.rs `decode_srt`, `read_srt_file`, `extract_srt_args`.
FLOW:
1. A reader opens the file, takes `len`, and walks boxes by header with seeks: `box_header(r, pos, end, len)` ⇒ `children(..)` per list, `find_moov` for the movie box after the media data.
2. `track_entry(r, trak, len, steps, Walk)` is the one walk `trak > mdia > hdlr, minf > stbl > stsd > first sample entry`; the entry is only returned when it lies inside its `stsd`, and `stsd` must hold at least one entry. `Walk::Complete` makes any cut list fail the whole track (GoPro detection); `Walk::Lenient` keeps what came before the damage.
3. JPEG walkers (meta/blocks/jpeg.rs, image/orientation.rs, image/convert/raw/embedded.rs) classify each marker with `jpeg::marker` and keep their own policy for what a segment means.
4. Callers start ffmpeg through `common::process`: `run_pipes` spawns, drains stdout and stderr on threads, polls for the cancel flag and the timeout, kills and waits. Speech chunks use `run_pipe_spawned` with the app's own spawn closure; everything else uses `children::adopt`.
DATA: no state; `steps` (a `usize` shared by one walk) and `max` (per list) are the counters. The child hook is one global set by the Windows app (job object).
CONTRACT: `cast::children::set_child_hook` stays the registration point (re-export). Limits: `MAX_STEPS` = 4096 header reads a walk; lists take `max` from the caller (64 `moov`, 32 `trak` and `stbl`, 16 `mdia` and `minf`; 64 boxes of an in-memory `sv3d`; 4096 for image metadata); `read_at` never reads past `len`; stderr capture 64 KiB, 1 MiB for the probe.
RULES:
- Bounds, sizes and counts of a reader are never looser than the strictest copy they replaced; a damaged or cut file gives `None` or what came before the damage, never a panic.
- A box size of 0 means to the end of the parent; a 64-bit size that overflows a position is refused.
- Image metadata charges every box to its `Budget` (4096 items a call).
- `common::process` spawns every ffmpeg that runs to its end; the live cast stream (core/src/cast/transcode/source.rs) spawns its own, because its child passes from one thread to another and must not get `PR_SET_PDEATHSIG`. The child hook runs on every platform, and on Linux the runner also sets `PR_SET_PDEATHSIG` so the kernel ends the child when Lanterna dies (macOS has no such setting).
- `PR_SET_PDEATHSIG` fires when the thread that spawned the child exits: the runner waits for the child on the thread that spawned it.
GOTCHAS:
- `pcm_args` has two uses with different cut points (`PcmUse::Chunk` for recognition, `PcmUse::Track` for subtitle timing); the argument order is part of the contract.
- The image extension list and `format_of_path` come from one table in core/src/image/format.rs; `jxr`, `hdp` and `wdp` name JPEG XR everywhere but are listed for the pickers on Windows only.
- Linux speech ties its recognition server and tools to the app with the core `common::process::pdeathsig::die_with_parent`, the same hook the runner uses for ffmpeg children.
CHANGE: new box reader → use `common::binary::bmff` and pass a `max`; new track field → read it from the `TrackEntry`. New ffmpeg call → `common::process`. Verify: `cargo test -p lanterna-core --lib common::`, `video360`, `image`, `cast::hls`, `media::split`.
SEE: features/video-360, features/cast-hls, features/image-info, features/motion-photos, features/camera-formats, features/cast-session
