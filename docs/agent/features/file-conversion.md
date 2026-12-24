---
type: Agent Card
title: File conversion
description: Converting video, audio and picture files to other formats - the output formats, the choices for each kind of file and what the build can write.
tags: [convert, formats, ffmpeg]
status: active
source_kind: agent-written
timestamp: 2026-12-24T18:44:49+01:00
covers: [core/src/convert.rs, core/src/convert/**]
src_hash: 3a9f2eaec65a
---
PURPOSE: the user turns files into other formats by choosing a format and a quality for each kind of file (audio, pictures, video), with no other settings; the originals are only read.
ENTRY: core/src/convert.rs (`lanterna_core::convert`)
- `available()` → whether the apps offer conversion
- `Capabilities::probe(ffmpeg)` → `Capabilities::formats(kind)`: what can be offered
- `convert/format.rs`: `Kind`, `Format`, `Quality`, `Choice`, `Choices`
- `convert/failure.rs`: `Failure`, `Refusal` (why a file was not converted)
- `convert/output.rs` (crate only, no caller outside its tests): `Names`, `Reservation`, `Unfinished`, `Journal`
FLOW:
1. `Capabilities::probe` runs `ffmpeg -encoders` and `-muxers` together; a list that cannot be read is empty. It blocks: call it off the interface thread, once, and keep the result.
2. `Capabilities::formats(kind)` keeps the formats of `Format::all_for(kind)` that the converter writes and whose encoder and muxer the build has. Today: WAV (`pcm_s16le`, `wav`) for audio, nothing for pictures and video.
3. Output of one batch: `Journal::open(cache_dir)` (clears dead batches, starts its own list) → `Names::reserve` per file in list order (→ `Reservation`) → `Unfinished::create` → write to `Unfinished::path` → `Unfinished::publish` → the final name; drop without publish removes the file.
DATA: `Format::id` is the name saved in the settings; `Format::extension` is the output's (ALAC and M4A share `m4a`); `Format::label` is not translated; `Destination::{Beside, Folder}`.
- Output names `<name>.<ext>`, then `<name> (2).<ext>`; a name is taken when a file or folder has it or the batch handed it out (case ignored on Windows and macOS). A reserved name found taken at `publish` → next number of the same stem, skipping those of the batch; a number that is part of the source name is kept.
- Temporary file `.<name>.<pid>-<n>.converting.tmp` in the destination folder; stem cut to 207 bytes, so every name fits 255.
- Journal: `<cache>/convert/<pid>-<random>.journal`, locked while the batch or one of its `Unfinished` lives; JSON lines, each starting with its line break (never joined to a cut one): `Unfinished` (temporary file), `Claimed` (final name, before it is taken), `Released` (claim over); absolute paths as `OsStr` (need not be text).
CONTRACT: `Format::all_for(Kind::Video)` ends with every audio format (they give only the sound); `Format::Gif` is one format for pictures and videos; `Format::lossless` hides the quality; `Choices::default` is MP3, JPG, MP4, all `Quality::High`.
- `Failure::from(io::Error)` is the one mapping of system errors: not found → `Missing`, no permission or read-only → `CannotWrite`, full disk or quota → `DiskFull`, else `Tool`.
- `Format::id` values never change: the settings keep them.
RULES:
- No existing file is replaced or removed, except a temporary file of a dead batch. `publish` claims the final name with `create_new`, then renames over that empty file; the data is never copied. A rename that fails is retried only while the claimed file is still empty.
- A temporary file and a claim are listed in the journal before they are made, and only for a name no file has. Clearing removes only listed absolute paths: `Unfinished` ones with the temporary name pattern, `Claimed` ones (not released) that are regular files of 0 bytes, not links; only from a journal whose lock it gets; user folders are never searched.
- `core/src/convert` imports nothing from `engine::player`, `menu`, `panels` or `settings`; `engine::mpv` is allowed.
- `available()` is true in debug builds; a release build needs `LANTERNA_CONVERT=1`.
- A new output format is offered only through `Capabilities::writes`: give it its encoder and muxer there, and let `formats` list its kind.
GOTCHAS: `ffmpeg -muxers` prints `d` in a column of its own after `E` for devices, and one line may name several muxers separated by commas.
- A journal stays when a listed file cannot be removed (still open in a program that outlived Lanterna); the next batch tries again.
- A new journal is locked as `<pid>-<random>.new` and then renamed, never over another: under its final name an unlocked journal means a dead batch. An unlocked `.new` is removed too, so `Journal::open` retries with another name when a clearing batch got there first.
CHANGE: new format → `convert/format.rs` + `Capabilities::writes`/`formats`; verify with `cargo test -p lanterna-core convert::`.
SEE: features/cast-http-transcode (`parse_encoder_list`)
