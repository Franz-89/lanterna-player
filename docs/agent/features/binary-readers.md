---
type: Agent Card
title: Binary readers and the ffmpeg runner
description: The one set of byte, box, EBML and JPEG readers that read untrusted media files, the one runner for ffmpeg children and the lower priority of background work.
tags: [mp4, bmff, ebml, jpeg, ffmpeg, process, priority]
status: active
source_kind: agent-written
timestamp: 2026-12-25T10:39:38+01:00
covers: [core/src/common/binary.rs, core/src/common/binary/**, core/src/common/process.rs, core/src/common/process/**, core/src/common/priority.rs, core/src/common/priority/**, core/src/common/srt_file.rs, core/src/common/srt_file/**]
src_hash: 82807f3d4d7d
---
PURPOSE: every file reader of core (image metadata, motion photos, 360 detection, camera files, split recordings, cast HLS, RAW previews) walks untrusted bytes; one set of readers with explicit limits means a fix or a cap is made once. One runner starts every ffmpeg so each child is tied to the app the same way.
ENTRY: core/src/common/binary/bmff.rs `box_header`, `children`, `all_children`, `find_moov`, `mem_boxes`, `track_entry`, `movie_duration`; bytes.rs `Endian`, `be16/be32/be64/be_i32/le32`; ebml.rs `ebml_at`, `find_segment`, `ebml_iter`; jpeg.rs `marker`; binary.rs `read_at`. core/src/common/process.rs `run_capture`, `run_pipe_cancellable`, `run_pipe_spawned`, `run_stderr_cancellable`, `CANCELLED`; process/pcm.rs `pcm_args`; process/children.rs `set_child_hook`; process/progress.rs `run_progress`, `run_progress_fed`, `file_arg`, with `STALLED`, `DISK_FULL` and `UNREADABLE` beside `CANCELLED` (crate only, used by `convert`); priority.rs `lower_child`, `lower_thread` (used by `run_progress`, the conversion workers and the bench of the conversion); srt_file.rs `decode_srt`, `read_srt_file`, `extract_srt_args`.
FLOW:
1. A reader opens the file, takes `len`, and walks boxes by header with seeks: `box_header(r, pos, end, len)` ⇒ `children(..)` per list, `find_moov` for the movie box after the media data.
2. `track_entry(r, trak, len, steps, Walk)` is the one walk `trak > mdia > hdlr, minf > stbl > stsd > first sample entry`; the entry is only returned when it lies inside its `stsd`, and `stsd` must hold at least one entry. `Walk::Complete` makes any cut list fail the whole track (GoPro detection); `Walk::Lenient` keeps what came before the damage.
3. JPEG walkers (meta/blocks/jpeg.rs, image/orientation.rs, image/convert/raw/embedded.rs) classify each marker with `jpeg::marker` and keep their own policy for what a segment means.
4. Callers start ffmpeg through `common::process`: `run_pipes` spawns, drains stdout and stderr on threads, polls for the cancel flag and the timeout, kills and waits. Speech chunks use `run_pipe_spawned` with the app's own spawn closure; everything else uses `children::adopt`.
5. A run that may last hours uses `run_progress`: no total limit; it adds `-nostdin -hide_banner -v error -progress pipe:1 -nostats -y` before the caller's inputs, streams and outputs, starts the child below normal priority, and is ended when `out_time_us`, `frame` and `total_size` all stand still for `stall` (`STALLED`) or on cancel (`CANCELLED`). A run whose stderr has a line ending in the system's words for a full volume or quota gives `DISK_FULL`, whatever the exit code: that line is rarely the last. ffmpeg takes a read error of an input for its end and may exit 0: an `[in#…] Error during demuxing: <reason>` line, or before FFmpeg 6.1 a line `<input>: <reason>` that begins with the whole argument after `-i` (so no word of a file name counts), with a reason that is not of damaged content (`Invalid data found when processing input`, `Cannot allocate memory`, `Not yet implemented in FFmpeg, patches welcome`) gives `UNREADABLE` + reason, whatever the exit code. The stall is judged only when no report waits to be read, and still holds after stdout closes (the exit has that long), and a guard kills and reaps the child on every way out, a panic included. `on_time` gets the seconds written, on the calling thread. The end of stdout wakes the wait at once. `run_progress_fed` also writes the parts given, one after the other, to stdin, on a thread of its own, for an input `pipe:0`.
DATA: no state; `steps` (a `usize` shared by one walk) and `max` (per list) are the counters. The child hook is one global set by the Windows app (job object).
CONTRACT: `cast::children::set_child_hook` stays the registration point (re-export). Limits: `MAX_STEPS` = 4096 header reads a walk; lists take `max` from the caller (64 `moov`, 32 `trak` and `stbl`, 16 `mdia` and `minf`; 64 boxes of an in-memory `sv3d`; 4096 for image metadata); `read_at` never reads past `len`; stderr capture 64 KiB, 1 MiB for the probe. `run_progress` keeps the last 64 KiB and its error is `DISK_FULL`, `UNREADABLE` + reason or the last non-empty line, unchanged (it may name a path).
RULES:
- Bounds, sizes and counts of a reader are never looser than the strictest copy they replaced; a damaged or cut file gives `None` or what came before the damage, never a panic.
- A box size of 0 means to the end of the parent; a 64-bit size that overflows a position is refused.
- Image metadata charges every box to its `Budget` (4096 items a call).
- `common::process` spawns every ffmpeg that runs to its end; the live cast stream (core/src/cast/transcode/source.rs) spawns its own, because its child passes from one thread to another and must not get `PR_SET_PDEATHSIG`. The child hook runs on every platform, and on Linux the runner also sets `PR_SET_PDEATHSIG` so the kernel ends the child when Lanterna dies (macOS has no such setting).
- `PR_SET_PDEATHSIG` fires when the thread that spawned the child exits: the runner waits for the child on the thread that spawned it.
GOTCHAS:
- `run_progress` paths go in as `file_arg(path)` (`file:<absolute path>`), so no name is read as an option or a protocol; an absolute path is kept as is (`std::path::absolute` drops a trailing dot on Windows). It does not stop patterns: the image2 muxer and demuxer read `%d` in a name (the WAV muxer does not).
- `out_time_ms` of `-progress` holds microseconds; only `out_time_us` is read.
- The bundled `ffmpeg` has no `lavfi` and no `null` muxer: tests of `run_progress` write their own WAV.
- `Command::creation_flags` replaces earlier values: `lower_child` sets `DETACHED_PROCESS` in the same call: with `CREATE_NO_WINDOW` each child gets a hidden console of its own, half again the time of a short run.
- On Linux a nice value belongs to a thread, on macOS to the process: `lower_thread` sets the quality of service there. The Blender runner and the Linux intro detection set their own priority.
- `pcm_args` has two uses with different cut points (`PcmUse::Chunk` for recognition, `PcmUse::Track` for subtitle timing); the argument order is part of the contract.
- The image extension list and `format_of_path` come from one table in core/src/image/format.rs; `jxr`, `hdp` and `wdp` name JPEG XR everywhere but are listed for the pickers on Windows only.
- Linux speech ties its recognition server and tools to the app with the core `common::process::pdeathsig::die_with_parent`, the same hook the runner uses for ffmpeg children.
CHANGE: new box reader → use `common::binary::bmff` and pass a `max`; new track field → read it from the `TrackEntry`. New ffmpeg call → `common::process` (long ones → `run_progress`). Verify: `cargo test -p lanterna-core --lib common::`, `video360`, `image`, `cast::hls`, `media::split`.
SEE: features/video-360, features/cast-hls, features/image-info, features/motion-photos, features/camera-formats, features/cast-session
