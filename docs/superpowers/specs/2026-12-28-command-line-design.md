# Lanterna from the command line

Status: scope approved by the owner on 2026-12-28 (convert, info, subtitles, transcribe; no window). The parts marked *(call)* are decisions of the author, open to correction.

## Why

What Lanterna does to files (convert, recognise speech, translate) needs its window today. The owner wants to start the same functions from a terminal and get the answer there, without opening Lanterna.

## Goals

- `convert`, `info`, `subtitles` and `transcribe` run with no window, whether or not the player is open.
- The same engines, formats, qualities, models and caches as the app: no second implementation.
- Usable in scripts: exit codes, `--json`, results on standard output, everything else on standard error. The result of a command that makes files is the list of those files.
- Same commands on Windows, macOS and Linux.

## Not included

- Controlling a player that is already open (pause, next, volume). `lanterna film.mkv` does open its window, or brings the open one to the front with the new file, as today.
- A background service. A command stays until its work is done; the shell can put it in the background.
- Subfolders: a folder means the files directly in it, as in the Convert panel.
- Editing photos, casting, 3D models.

## Commands

```
lanterna [file...]                      opens the player, as today
lanterna convert <file|folder>... --to <format> [--quality high|medium|small]
                 [--size original|4k|1080p|720p|<pixels>] [--out <folder>]
lanterna info <file>...
lanterna subtitles <file>... [--language xx] [--translate xx] [--track N] [--out <folder>]
lanterna transcribe <file>... [--language xx] [--translate xx] [--track N]
                    [--format txt|srt] [--out <folder>]
lanterna --help | --version | <command> --help
```

Common options: `--json` (one JSON document on standard output at the end), `--quiet` (no progress), `--yes` (accept downloads).

- **convert**: writes beside the originals, or in `--out`, which is created when missing. Default quality and size are `high` and `original` *(call: the defaults of the app, not the last choice made in the panel, so a script always does the same)*. A file named on the command line that cannot become the format is a failure; one found in a folder is left out and counted.
- **info**: container, duration, size; each video, audio and subtitle track with codec, language and default flag; resolution, frames per second, bit depth, HDR and Dolby Vision; chapters. For a picture: format, dimensions, camera, lens, exposure and date. GPS is only said to be present, never its coordinates.
- **subtitles**: writes `<name>.<language>.srt` beside the video, or in `--out`. With `--translate`, only the translated file is written *(call)*; the original comes at once from the cache if asked for later.
- **transcribe**: writes `<name>.<language>.txt` (or `.srt`) beside the original, or in `--out`. With `--translate`, only the translated file is written. The text is never printed: the owner wants saved files only, for transcripts and translations alike.
- `--track N` is the audio track, counted from 1 as `info` lists it; the default is the track the player would choose.

## Rules

- Originals are only read. An existing file is never replaced: the names of the app are used (`photo (2).jpg`, `film.it.ai.srt`).
- Ctrl+C stops the work, removes what is half written and exits with 130; a second one exits at once.
- Exit codes: 0 everything done (files already in that format count as done), 1 something failed, 2 wrong usage, 130 stopped.
- Downloads: the question with names and sizes is asked on the terminal. Without a terminal and without `--yes` nothing is downloaded, the sizes are printed and the exit code is 1. An old model is never deleted from the command line.
- Settings of the app are read (speech model, translation model) and never written: two programs rewriting `settings.json` would lose each other's changes. What the command line measures goes in a file of its own.
- All output is in English.
- Wildcards (`*.heic`) work in every shell: PowerShell and `cmd` pass them as they are, so the program expands them on Windows.
- The PC does not go to sleep while a command works, where the system allows it.

## Constraints found in the code

- `convert::Batch` already runs without a window; `convert::Session` is the state of the panel and is not used.
- Speech runs through `speech::runner::Runner` over a `Platform`. A run **never ends when the duration is unknown**: the duration is read first with `convert::Reader`, and a file without one is refused.
- Subtitles and transcript of one file share a cache entry although their lines are cut differently. In the app a file is only ever one of the two; from the command line it can be both.
- Installing a speech engine uses fixed temporary folder names, so the app and a command installing together could break each other's files.
- The Windows player cannot print in a terminal, and Setup does not touch the `PATH`.
- The Flatpak may read every file but write only in `Pictures/Lanterna`.

## Approaches

1. **One library crate `cli/`, called by what is already installed (chosen).** Linux: `lanterna` calls it before GTK starts. macOS: the app's program calls it through the FFI crate, reached by a small script in `/usr/local/bin`. Windows: a console program `bin\lanterna.exe` of a few lines. One set of commands, one more program to ship on one system only.
2. *A separate console program on every system.* The same behaviour, but a second program to sign on the Mac, a second lock file and list of sources in the Flatpak, and two programs called `lanterna` on Linux.
3. *Lanterna kept in the background, with commands sent to it.* It does not shorten the installation: the terminal still has to find the word `lanterna`, and on Windows a program with a window still cannot answer in a terminal. It adds a channel for requests, progress and results on three systems, and a program that must be started, updated and closed. Its one gain is a speech model that stays loaded between two commands.

## How it is shipped

- **Windows:** Setup installs `bin\lanterna.exe` and adds that `bin` folder to the user's `PATH`; uninstalling removes both. A terminal already open must be reopened. An automatic update waits while a command is running.
- **macOS:** menu Lanterna ▸ "Install the command line tool…" writes `/usr/local/bin/lanterna`, asking for the administrator password when the system wants it.
- **Linux:** works after the installation. In the Flatpak the command is `flatpak run io.github.franz_89.lanterna-player convert …`; the site suggests an alias, and says that results outside `Pictures/Lanterna` need a permission given by the user.
- On Linux a first word equal to a command is that command; a file with such a name is opened as `./convert`.

## Left to the builder

Wording of help and progress, layout of the tables of `info`, names of private modules.
