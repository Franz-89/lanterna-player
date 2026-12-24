---
type: Agent Card
title: File conversion
description: Converting video, audio and picture files to other formats - the output formats, the choices for each kind of file and what the build can write.
tags: [convert, formats, ffmpeg]
status: active
source_kind: agent-written
timestamp: 2026-12-24T22:59:37+01:00
covers: [core/src/convert.rs, core/src/convert/**, core/tests/convert.rs, core/tests/fixtures/convert/**]
src_hash: cf00f0b1ca4e
---
PURPOSE: the user turns files into other formats by choosing a format and a quality for each kind of file (audio, pictures, video), with no other settings; the originals are only read.
ENTRY: core/src/convert.rs (`lanterna_core::convert`)
- `available()` → whether the apps offer conversion
- `Capabilities::probe(ffmpeg)` → `Capabilities::formats(kind)`: what can be offered
- `convert/format.rs`: `Kind`, `Format`, `Quality`, `Choice`, `Choices`
- `convert/failure.rs`: `Failure`, `Refusal` (why a file was not converted)
- `convert/batch.rs`: `Batch::start(files, choices, destination, tools, events)`, `cancel()`, `progress()` → `Progress`; `Tools`, `Event::{Changed, Finished}`, `Summary`; `Writer` (crate only, what tests replace)
- `convert/lanes.rs`: `Limits::{of_this_computer, for_processors}`; `next(waiting, running, limits)` (crate only, pure)
- `convert/session.rs`: `Session::new(tools, saved)`, `set_waker`, `add` → `Added`, `add_folder`, `clear`, `choose`, `set_quality`, `set_destination`, `start` → `Start`, `cancel`, `poll` → `Notice`, `view` → `View` (`Phase`, `Group`, `Warning`), `saved` → `Saved`, `running`
- `convert/read.rs`: `Reader::new(lib)`, `Reader::media(path, cancel)` → `MediaFacts` (`CastMedia`, `AudioFacts` per audio track, `Cover`, chapters, bytes)
- `convert/plan.rs` (crate only, `Loss` is public): `plan_media` → `Plan::{Work, Skip, Refuse}`; `Work` has `Lane`, `lost: Vec<Loss>`, `seconds`, `bytes` (estimate, optional), `Task::Ffmpeg` (the arguments between input and output)
- `convert/audio.rs`: the plans of sound outputs (`wav`)
- `convert/output.rs` (crate only): `Names`, `Reservation`, `Unfinished`, `Journal`
FLOW:
1. `Capabilities::probe` runs `ffmpeg -encoders` and `-muxers` together; a list that cannot be read is empty. It blocks: call it off the interface thread, once, and keep the result.
2. `Capabilities::formats(kind)` keeps the formats of `Format::all_for(kind)` that the converter writes and whose encoder and muxer the build has. Today: WAV (`pcm_s16le`, `wav`) for audio, nothing for pictures and video.
3. Output of one batch: `Journal::open(cache_dir)` (clears dead batches, starts its own list) → `Names::reserve` per file in list order (→ `Reservation`) → `Unfinished::create` → write to `Unfinished::path` → `Unfinished::publish` → the final name; drop without publish removes the file.
4. A worker keeps one `Reader` (a silent libmpv) for file after file. `media` refuses an address, loads the file paused with `keep-open=yes` (a short sound reaches its end even paused, and would be gone before it is read; 15 s at most, `Stalled` after that), maps `track-list` through `CastMedia::from_mpv`, then sends an asynchronous `stop` and returns only after the file's end event (which is after mpv closed it) and the reply to `stop`, with every event drained. A decoder is waited for (2 s at most) only for a real video (gamma, pixel format) and for a lossless track whose demuxer does not give the sample format (ALAC), which is selected in turn. A wait also ends when the video or audio track is deselected (it cannot be decoded). An instance that does not stop in 2 s is closed on its own thread and the next file gets a new one; until then nothing that waits for an answer is asked of it, so a file that blocks while loading holds a worker 17 s at most; one that blocks after it has loaded has no such bound, as the reads that follow wait for mpv.
5. `plan_media(facts, choice, caps)` (pure) → `Plan`: a format `Capabilities::writes` refuses, or the converter cannot plan, is `Refuse(NotOffered)`; else `convert/audio.rs` gives `Refuse(NoSound)` with no audio track, `Skip(SameFormat)` for a source already in that format, else `Work`.
6. `Batch::start` returns at once. Its thread opens one `Journal` (when that fails every file is `CannotWrite`), reserves every name in list order, starts `max(light, hardware, processor)` workers at below-normal priority, asks the writer once for its `Capabilities` and then only sends `Event::Changed`, at most 10 a second.
7. A worker takes the next planned file that `lanes::next` lets start, else reads and plans the next file of the list (never more than `light` reading or converting sound and pictures). So a light file starts as soon as it is planned, on the first free worker to take it, as a rule the one that read it but not always (2 or 3 processors give 2 workers for 1 light file at a time); the other lanes start when every file is planned. Lanes never overlap, in the order light, copy (one at a time), graphics card (2), processor (2, one above 1080p). Light work stays within `Limits::memory` (1 GiB); a file of unknown need runs alone. Workers wait on a condition variable.
8. One file: free space of the destination ≥ `Work::bytes` (0 when `None`) + 64 MiB → `Unfinished::create` → `Writer::write` (ffmpeg: `-i file:<source> <Task> file:<temporary>` through `run_progress`, stall limit 60 s + source size at 10 MB/s) → `publish`, unless cancelled meanwhile or the source is gone (`Missing`, whatever the writer said).
9. `Event::Finished(Summary)` is sent once, last, however the batch ends. `Batch::cancel` returns at once; dropping a `Batch` cancels it and waits at most 1 s for the files being written to be removed, never for a worker that is only reading.
10. `Session` holds the list, the choices and the destination while the panel is open or closed, for the interface thread: no method reads a file or lists a folder (`add` resolves each parent folder once, `start` asks once whether each source folder can be written). `Capabilities` are asked on a thread when it is made (`View::ready`), folders are listed on a thread each, headers read on one thread; each result goes to an inbox, then `Event::Changed` wakes the application, which calls `poll`. `Batch` shares the same `EventQueue` and gets a writer that already knows the capabilities.
11. `Session` states: choosing → running (`start`) → done (the `Event::Finished` taken by `poll`, which returns `Notice::Finished`). `add`, `add_folder` or `clear` after the end begin a new list; while running, nothing changes the list, the choices or the destination.
DATA: `Format::id` is the name saved in the settings; `Format::extension` is the output's (ALAC and M4A share `m4a`); `Format::label` is not translated; `Destination::{Beside, Folder}`.
- WAV: 16-bit PCM of the default audio track, else the first (`-map 0:<ff_index>`), RF64 past 4 GiB; a video gives its sound and its picture is no loss; a cover and chapters are `Loss`. A source whose container is WAV is skipped, whatever its samples. Lane `Light`.
- `Work::bytes` is a best guess, only to refuse early when there is surely no room; a full disk is still handled during the run. WAV: seconds × rate × channels × 2 + 64 KiB, `None` with no duration or rate and for MP3 and ADTS AAC, whose duration may be made up from the bit rate (`seconds` too: progress must not rely on it). A WebM with a wrong short duration keeps its low figure.
- A W64 source has `Container::Other("w64")` (the reader overrides what casting calls WAV), so it is converted.
- Output names `<name>.<ext>`, then `<name> (2).<ext>`; a name is taken when a file or folder has it or the batch handed it out (case ignored on Windows and macOS). A reserved name found taken at `publish` → next number of the same stem, skipping those of the batch; a number that is part of the source name is kept.
- Temporary file `.<name>.<pid>-<n>.converting.tmp` in the destination folder; stem cut to 207 bytes, so every name fits 255.
- Journal: `<cache>/convert/<pid>-<random>.journal`, locked while the batch or one of its `Unfinished` lives; JSON lines, each starting with its line break (never joined to a cut one): `Unfinished` (temporary file), `Claimed` (final name, before it is taken), `Released` (claim over); absolute paths as `OsStr` (need not be text).
- `Summary`: `made` + `failed` + `skipped` + `left` is the whole list; `left` counts the files a cancel or a full disk left untouched (under way at the cancel included). A file with no outcome without either is a `Tool` failure (the batch thread did not run).
- `Summary` lists in the order of the list; `lost` and `not_smaller` count only files made (`not_smaller`: Medium or Small, a format with loss, and not smaller than the original); `cancelled` is true only when a cancel left files without an outcome.
- `Progress::share` counts files equally plus the part done of those under way (at most 0.99 each; 0 with no duration); it never goes back, stays below 1 until the batch has ended and is 1 after. `current` is one of the originals under way.
CONTRACT: `Format::all_for(Kind::Video)` ends with every audio format (they give only the sound); `Format::Gif` is one format for pictures and videos; `Format::lossless` hides the quality; `Choices::default` is MP3, JPG, MP4, all `Quality::High`.
- `Failure::from(io::Error)` is the one mapping of system errors: not found → `Missing`, no permission or read-only → `CannotWrite`, full disk or quota → `DiskFull`, else `Tool`.
- `AudioFacts::depth` is 24 for a lossless codec with samples wider than 16 bits, else 16; `audio` follows the order of `media.audio`; `cover` is the attached picture, never `media.video`.
- `Reader::media` errors: missing → `Missing`; no audio or video (text, subtitles, playlist, folder, empty or unreadable header) → `NotMedia`; `scheme://` → `Network`.
- `Format::id` values never change: the settings keep them.
- Session list: a file is the same when its canonical folder and its name are (case ignored on Windows and macOS); a link and its target are two files. Addresses, 3D models, subtitles and unknown extensions are `refused`. `add_folder` takes one level, the kinds in the list or all when it is empty, no name starting with a dot, nothing hidden or system (Windows attributes, macOS `UF_HIDDEN`).
- `can_start`: choosing, no folder still being listed, and a kind in the list has a format offered; else `start` gives `Empty`. A file of a kind with no format stays in the list and the batch refuses it (`NotOffered`).
- `View::groups[].choice` is what is saved, with the first format offered when the build cannot write that one; `saved` keeps the stored format until `choose`.
- `Beside`: `start` gives `NeedsFolder` when `is_writable` says no to a source folder (never on Windows), or an earlier batch could write nothing into it: a folder whose files ended `CannotWrite` and where none was made. Such an end stays in done with `View::needs_folder`; `set_destination(Folder)` then goes back to choosing with those files only.
- Warnings are the losses of the chosen formats, for the files whose headers have been read; reading stops at `start`.
RULES:
- A source that cannot be read to its end makes no file (`Refused(Unreadable(reason))`, `Missing` when it is gone), though ffmpeg ends well; a damaged one that can be read is converted as far as it goes.
- A full disk (`DiskFull` from the space check, a system error or ffmpeg) stops the batch: nothing more starts, what runs ends by itself. Every other failure, a panic included, is of its file alone.
- A cancelled batch keeps the files already made; those under way leave nothing.
- No lock of a batch is held during work: `progress()` is read at each frame.
- No existing file is replaced or removed, except a temporary file of a dead batch. `publish` claims the final name with `create_new`, then renames over that empty file; the data is never copied. A rename that fails is retried only while the claimed file is still empty. A claim is `Released` only when its file is gone or holds something else: one that cannot be removed stays listed, and clearing tries again.
- A temporary file and a claim are listed in the journal before they are made, and only for a name no file has. Clearing removes only listed absolute paths: `Unfinished` ones with the temporary name pattern, `Claimed` ones (not released) that are regular files of 0 bytes, not links; only from a journal whose lock it gets; user folders are never searched.
- The reader opens only the file it is given: `access-references=no` (playlists, EDL, cue sheets, segments, linked files) and `demuxer-lavf-o=protocol_whitelist=none` (what FFmpeg opens on its own, as for a concat script; `access-references` does not stop that). HLS and DASH lists still load, so their `file-format` is refused.
- `core/src/convert` imports nothing from `engine::player`, `menu`, `panels` or `settings`; `engine::mpv` is allowed.
- `available()` is true in debug builds; a release build needs `LANTERNA_CONVERT=1`.
- A new output format is offered only through `Capabilities::writes`: give it its encoder and muxer there, and let `formats` list its kind.
GOTCHAS: `core/tests/fixtures/convert/{loudfirst.mp3,loudfirst.aac,nototal.flac,nototal.webm,chapters.m4a}` were made with a desktop `ffmpeg` (the bundled one has no encoder for most): the first four have a duration that is unknown or far too short (20, 20, 10 and 10 s long). The bundled `ffmpeg` has no `ipod` muxer: tests write AAC in `.mp4` and `.mov`.
- `track-list` `format-name` has no value for ALAC, and for video it may lack the depth: `video-params/pixelformat` is read after decoding.
- A name that is not valid UTF-8 is `Unreadable`: mpv commands take text.
- `ffmpeg -muxers` prints `d` in a column of its own after `E` for devices, and one line may name several muxers separated by commas.
- A journal stays when a listed file cannot be removed (still open in a program that outlived Lanterna); the next batch tries again.
- A new journal is locked as `<pid>-<random>.new` and then renamed, never over another: under its final name an unlocked journal means a dead batch. An unlocked `.new` is removed too, so `Journal::open` retries with another name when a clearing batch got there first.
- `core/tests/fixtures/convert/two-alac.m4a` (ALAC 16-bit `eng`, 24-bit `ita`) is committed because the bundled `ffmpeg` cannot encode ALAC.
CHANGE: new format → `convert/format.rs` + `Capabilities::writes`/`formats` + its plan (`plan_media`, `convert/audio.rs` for sound); verify with `cargo test -p lanterna-core convert::` and `--test convert`. session → `convert/session.rs` (its tests replace the writer through `Session::new_with`). Batch speed against the same commands by hand: `cargo test --release -p lanterna-core --test convert speed -- --ignored --nocapture`. Reader speed: `cargo test --release -p lanterna-core --lib convert::read -- --ignored --nocapture`.
SEE: features/cast-http-transcode (`parse_encoder_list`, `CastMedia`), integrations/libmpv-api
