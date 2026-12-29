---
type: Agent Card
title: Command line
description: The library of the commands that run with no window, its arguments, files, output and folders, and the program of its own around it.
tags: [command-line, cli, convert, transcribe]
status: active
source_kind: agent-written
timestamp: 2026-12-29T13:30:42+01:00
covers: [cli/**, macos/ffi/src/cli.rs, macos/ffi/src/cli/**, macos/Sources/Lanterna/platform/CommandLineTool.swift, macos/Tests/LanternaTests/platform/CommandLineToolTests.swift, linux/tests/command_line.rs]
src_hash: 170c60f77dea
---
PURPOSE: `lanterna convert|info|subtitles|transcribe` from a terminal, with no window, over the engines of core; other arguments open the player
ENTRY: `lanterna_cli::run(args, Host)` in `cli/src/lib.rs`; `cli/src/main.rs` is the program, `lanterna-cli` (packed as `lanterna`; on Windows `bin\lanterna.exe`, with `cli/build.rs` giving it manifest, icon and version); macOS `CommandLineTool.runIfAsked` (first line of `main.swift`) → FFI `run_command` (`macos/ffi/src/cli.rs`); the Linux app calls `run` from `main` in `linux/src/main.rs` when `is_command`, before anything of GTK
FLOW:
1. `run` → no command first (`is_command`) → `open::open_files` → `Host::open`
2. A command → `args::Cli` (clap; values checked through core) → `dispatch` → one module per command
3. `convert::run`: `files::given` → files sorted by kind against `--to` (the two files of a 360° recording are one, the `_00_` one) → `convert::Batch` of core, polled for progress and Ctrl+C → report
4. `info` (`info.rs`): for each file, a picture (`image::sniff` for names that may be one; `image::picture_shape`, `image::meta::read`, the rows of `image::info_rows`) or a video or song (`convert::Reader`, libmpv loaded on the first one); one block of text per file, or `{"files":[...],"failed":[{source,reason,message}]}` with `--json`
5. `subtitles` and `transcribe` → `speech::run` over a `speech::Product` (`subtitles.rs`, `transcribe.rs`): per file, a file written twice taken once (`files::once`; a folder is a failure), a name tried in the target folder first (refused when too long for it or not writable), `convert::Reader::media` (refused with no duration or no sound) → audio track (`--track`, else `choose_tracks` with the preferred languages) → complete cache entry, else `Runner::recognise` → `Runner::translate` when the target is another language → `sidecar::write_as` beside the file or in `--out`
- `speech/platform.rs` is the `Platform` (core's `speech::host`; downloads over WinHTTP from `lanterna-kit` on Windows, `ureq` elsewhere); events come back on a channel, questions too and are answered on the terminal
6. macOS: `/usr/local/bin/lanterna` (script written by Lanterna ▸ Install the Command Line Tool…, `CommandLineTool.installFromMenu`) sets `LANTERNA_CLI=1` and runs the app's program, which removes the variable, runs the command and exits before `NSApplication`; files are opened with `open -a <bundle>`
DATA:
- `dirs::Dirs::of(profile)`: the app's settings, data, models, subtitle cache and conversion cache folders; `--profile-dir` holds all of them
- `settings.toml` is only read (`Settings::load_without_writing`)
- `<data>/command-line.json` (`speech/measures.rs`): `turbo_rtf` and `cpu_check` measured here; those of the settings come first
- `words.rs`: the English texts of `shared/i18n/en.toml`
CONTRACT:
- `Host { libmpv, ffmpeg, open }` (`open` is a boxed closure); the exit codes `DONE`, `FAILED`, `USAGE`, `STOPPED`
- `files::given`: what every command takes its files with, `expand` (patterns, Windows) then `list` (folders through `convert::folder_files`; a file is listed once, by `canonicalize`)
- `awake::hold()`: a guard a long command keeps (`caffeinate`, `systemd-inhibit`, `SetThreadExecutionState`)
- `words::text/count/of_one_file`: the English texts of `shared/i18n/en.toml`, by the ids of `panels::failure_id` and `loss_id`
- `convert` output: the new files, one per line, in their folder as written; failures, losses and a last line on standard error
- `convert --json`: `made`, `skipped` (already in the format, or of another kind in a folder), `failed` (`source`, `reason`, `message`), `lost` (`source`, `what`, `message`), `left`, `cancelled`; paths absolute
- macOS script: its second line is `CommandLineTool.marker`, by which ours is recognised; `install` leaves any other file or link, refuses a translocated, disk-image or non-`.app` bundle, and asks the administrator (`do shell script`) only when the folder cannot be written; the privileged command checks for a stranger's file again (exit 3)
- `sandbox::refusal(folders)`: `None` outside a Flatpak or when every folder can be written, else the folders refused and the one message to print (with `Pictures/Lanterna` and the `flatpak override` line); a command asks it before long work with the folders its new files would go to
- `--json`: with exit code 0, 1 or 130 standard output always carries one document, whatever failed; a failure of the command as a whole (`--out` that cannot be made: `out_folder`, or one the sandbox refuses: `sandbox`) is in `failed` with `source` null. Usage errors (2) are text only
- `output::Output`: `line`/`path` (text results), `document` (`--json`), `progress`, `message`
- `stop::on_ctrl_c()` the flag a long command looks at
- `running::Running` holds the mutex `core::CLI_WORKING_MUTEX` while a command works (Windows): the player puts its update off
- Windows: libmpv, `ffmpeg.exe` and the player are one folder above the program; it refuses to open files when the player there is itself; the standard handles are made not inheritable before the player is started, or it would hold the shell's pipe
- The Linux app's `Host::open` is never asked: it calls `run` for commands only, and opens files as it always did
- The program takes `LANTERNA_MPV_DLL` and `LANTERNA_FFMPEG`
- Speech `--json`: `{"files":[{"source","output","language","translated_from"}],"failed":[{"source","reason","message"}]}`; with `source` null for `libmpv`, `out_folder` and `sandbox`, which end the command before any file
- A translated transcript holds the translated text only; a line without a translation keeps the original
- Speech cache entries are the app's: subtitles of a video and the transcript of a song share them; the transcript of a video is `phrases`, the subtitles of a song `subtitles`
RULES:
- `info`: audio tracks are numbered from 1 in the order of the file (the N of `--track`), video and subtitle tracks have numbers of their own; unknown facts are `null` in JSON; a picture says only whether it has a place, never where; a folder or a 3D model is a failure of that file; depth and HDR are of the main video only
- Never a line of a transcript or of a translation on standard output or standard error
- Downloads: asked on a terminal, accepted with `--yes`, else refused with names and sizes (exit 1); no model is ever deleted
- With `--translate`, one question before the recognition lists what it and the translation lack, with the total (`Engines::agree_on_all`, over `Runner::recognition_downloads` and `translation_downloads`); the questions of the runs are then answered from what was accepted. With nobody to ask and the recognition ready, it goes on: the speech may be in the target already
- Results go to standard output, everything else to standard error; a closed pipe is no error
- A missing file given to a command is wrong usage (exit 2); given to the player it is a failure (exit 1)
- Originals are only read, no file is replaced, `settings.toml` is never written
- What the sandbox refuses is told once, not with each file: a refused `--out` ends `convert` before any work; beside the originals the other folders are still converted and the refused files count as failed (their `--json` entries stay)
- Ctrl+C ends `info` between files (exit 130), its document holding what was read until then
- A named file that cannot become the format is a failure; one found in a folder is left out
- `convert` uses the app's conversion cache folder, so either removes what the other left half written
- Few dependencies: the Linux and macOS apps link the library with their own lock files
GOTCHAS:
- A pipe gets UTF-8 on every system. Windows PowerShell reads it with the code page of the console, so names outside it arrive wrong until the script sets `[Console]::OutputEncoding` to UTF-8 (told on the site page); writing in that code page would lose the characters
- On macOS the command runs inside the Swift program: `run_command` ignores SIGPIPE and flushes Rust's standard output itself; `LANTERNA_CLI` must be removed before any child starts
- Closing the console of Windows ends the process as soon as the handler returns: nothing is cleaned then
- The handler of `stop` also takes SIGHUP; ignored at start (`nohup`), it is ignored again after
- Ctrl+C in a terminal reaches the `ffmpeg` children too: a tool failure after a stop counts as not done, not failed
- Pictures need libmpv too, to be decoded
- The tests of `info` run the built program; on Windows it takes libmpv from beside itself, so the test copies both into a folder
- `systemd-inhibit` is refused to a session with no seat (ssh): then nothing holds the computer awake
- The `/tmp` and `/var/tmp` of a Flatpak are its own: writing there succeeds and nothing reaches the user, so they count as refused unless given to the app
- `files::expand` is called on Windows only; its tests run everywhere
- A file with no duration is refused: a run over it never ends
- libmpv is never unloaded: its threads can outlive the last instance, and `dlclose` then crashes the command as it ends (seen on Linux)
- The app may work on the same cache entry at the same time: each file is written whole, but the SRT and its JSON are two writes and the last writer wins
- A too slow processor check is kept in `command-line.json`: deleting the file has it run again
- `tests/speech.rs` uses `examples/fake_engine.rs` as `whisper-server` and `llama-server` (`LANTERNA_*_SERVER`, on Windows only in debug builds) and sparse model files of the right size; it needs libmpv and `ffmpeg`
CHANGE: a new option → `args.rs` and `tests/usage.rs`; a command → its module and its arm in `dispatch`; verify with `cargo test -p lanterna-cli`
SEE: features/file-conversion, features/speech-generation, system/release-ci
