---
type: Agent Card
title: Command line
description: The library of the commands that run with no window, its arguments, files, output and folders, and the program of its own around it.
tags: [command-line, cli, convert, transcribe]
status: active
source_kind: agent-written
timestamp: 2026-12-28T11:47:13+01:00
covers: [cli/**]
src_hash: 90e529e9b34e
---
PURPOSE: `lanterna convert|info|subtitles|transcribe` from a terminal, with no window, over the engines of core; other arguments open the player
ENTRY: `lanterna_cli::run(args, Host)` in `cli/src/lib.rs`; `cli/src/main.rs` is the program (packed as `lanterna`)
FLOW:
1. `run` → no command first (`is_command`) → `open::open_files` → `Host::open`
2. A command → `args::Cli` (clap; values checked through core) → `dispatch` → one module per command
3. The four commands answer "this command is not ready yet" (exit 1)
DATA:
- `dirs::Dirs::of(profile)`: the app's settings, data, models, subtitle cache and conversion cache folders; `--profile-dir` holds all of them
- `settings.toml` is only read (`Settings::load_without_writing`)
CONTRACT:
- `Host { libmpv, ffmpeg, open }`; the exit codes `DONE`, `FAILED`, `USAGE`, `STOPPED`
- `files::expand` (patterns, Windows), `files::list` (folders through `convert::folder_files`)
- `output::Output`: `line`/`path` (text results), `document` (`--json`), `progress`, `message`
- `stop::on_ctrl_c()` the flag a long command looks at
- The program on macOS and Linux takes `LANTERNA_MPV_DLL` and `LANTERNA_FFMPEG`
RULES:
- Results go to standard output, everything else to standard error; a closed pipe is no error
- A missing file given to a command is wrong usage (exit 2); given to the player it is a failure (exit 1)
- Originals are only read, no file is replaced, `settings.toml` is never written
- Few dependencies: the Linux and macOS apps link the library with their own lock files
GOTCHAS:
- Closing the console of Windows ends the process as soon as the handler returns: nothing is cleaned then
- The handler of `stop` also takes SIGHUP, so `nohup` does not keep a command running
- `files::expand` is called on Windows only; its tests run everywhere
CHANGE: a new option → `args.rs` and `tests/usage.rs`; a command → its module and its arm in `dispatch`; verify with `cargo test -p lanterna-cli`
SEE: features/file-conversion, features/speech-generation, system/release-ci
