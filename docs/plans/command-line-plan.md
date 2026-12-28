# Command Line Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `lanterna convert`, `info`, `subtitles` and `transcribe` run from a terminal with no window, on Windows, macOS and Linux.

**Architecture:** a new library crate `cli/` holds every command over `lanterna-core`. The Linux and macOS programs call it before they build a window; on Windows a small console program does. What the speech runs need from each system moves from the apps into core, so that apps and commands share it.

**Tech stack:** Rust 2024, `clap` 4 (derive), `ctrlc` 3, `serde_json`, `toml`; UniFFI for macOS.

**Spec:** `docs/superpowers/specs/2026-12-28-command-line-design.md`

## Global Constraints

- One branch and one pull request to `initial-development` per phase (see Who does what); never `main`.
- All work happens in a separate worktree (the main checkout holds the owner's uncommitted files). No change to the user's local data: tests use `--profile-dir` and temporary folders.
- `cli/` belongs to the root workspace, package `lanterna-cli`, same version as the other crates.
- Results go to standard output, everything else to standard error. English only.
- Transcripts and translations are only ever saved as files, never printed; standard output lists the files made.
- Exit codes: 0 done, 1 something failed, 2 wrong usage, 130 stopped.
- Originals are only read; no existing file is replaced.
- `settings.toml` is read, never written.
- Every task updates its agent cards and runs `python3 tools/agent_docs.py check --uncovered core windows macos linux shared libmpv site video tools .github cli`.
- No real model download without the owner's yes: speech is tested with the stand-in servers of the present tests.

## Who does what

- **The Mac session** writes all the code, Windows included, and tests on macOS and in the Linux VM. What it cannot build, the Windows job of CI builds.
- **The Windows session** writes no code: it tests each phase on a real PC and answers in the pull request.
- Branches: `initial-development-command-line` holds the design and this plan. From it `initial-development-command-line-step1-core`, then `-step2-convert-info`, `-step3-installers`, `-step4-speech`, `-step5-docs`, each from the one before, so that nobody waits for a merge.
- The pull request of a phase is opened as a draft at its first commit, for CI. When CI is green it stops being a draft and gets a comment that starts with **Ready for Windows**: the commit, what to run, what is expected, what is known to be missing.
- The Windows session answers with **Windows: passed** or **Windows: failed** and, for each failure, the command, the output and what was expected. The Mac session fixes on the branch of that phase and brings the fix into the later ones with a merge.
- The Windows session merges into `initial-development`, in order, each phase after its tests on the PC have passed; never into `main`. The Mac session does not merge.
- A box is checked by the Mac session, the ones done by hand on Windows only after the answer in the pull request.

## Review Focus

- **`lanterna convert *.heic` in PowerShell or `cmd`**, which pass the star as it is: the files are found (test in Task 4).
- **Ctrl+C in the middle of a batch or of a recognition:** nothing half written, no `ffmpeg` or `whisper-server` left, exit 130 (tests in Tasks 5 and 11).
- **A file with no readable duration given to `subtitles`:** a clear error at once, never an endless wait (test in Task 11).
- **`subtitles` and then `transcribe` on the same video:** each has lines of its own shape (test in Task 3).
- **Accents and Japanese in names and text:** intact in the saved files, and in the list of files sent to a pipe (tests in Tasks 4 and 12).

## Phase 1: Core ready for a caller without a window

### Task 1: What speech needs from the system, in core

**Files:** create `core/src/speech/host.rs` with `host/windows.rs`, `host/linux.rs`, `host/macos.rs` and their tests; modify `windows/src/speech/{procs,gpu,platform}.rs`, `windows/src/cast/children.rs`, `linux/src/speech/{gpu,platform}.rs`, `macos/ffi/src/speech/{procs,gpu,models,platform}.rs`

**Produces** (`lanterna_core::speech::host`, one implementation per system):

```rust
pub type Tie;                                   // Job on Windows, () elsewhere
pub fn start_server(launch: &ServerLaunch) -> io::Result<TiedChild<Tie>>;
pub fn start_tool(command: &mut Command) -> io::Result<Child>;
pub fn hardware() -> Reading;
pub fn available_ram() -> u64;
pub const TRANSLATION_POLICY: TranslationPolicy;
pub fn unpack(archive: &Path, staging: &Path) -> Result<(), String>;
pub fn unpacked(component: &Component, target: &Path);   // the llama.cpp licence on Windows
#[cfg(windows)] pub fn tie_children();                  // sets the ffmpeg job as the child hook
```

- Code moves as it is, with its tests. The apps keep their `Platform` and call these. Core already has the `windows` features needed.
- macOS keeps in the app the reasons shown to the user (`Why`, `availability`).

- [x] Move the Windows part; `cargo test -p lanterna -p lanterna-core --lib` passes with the moved tests in core
- [x] Move the Linux part; the Linux job of CI passes
- [x] Move the macOS part; the macOS job of CI passes
- [x] No app file still creates a job object for speech or `ffmpeg`, or a watchdog: `git grep CreateJobObjectW windows/src` finds nothing
- [x] Commit `Speech: one copy of what each system gives the runs`

### Task 2: WinHTTP download usable outside the player

**Files:** move `windows/src/updates/download.rs` and its tests to `windows/kit/src/platform/download.rs`; modify `windows/kit/Cargo.toml` (`pinned-download`, `Win32_Networking_WinHttp`)

**Produces:** `lanterna_kit::platform::download::fetch_verified` with its present signature. Same proxy and certificates for app and command.

- [x] Move, keep the name re-exported where the app uses it, tests pass
- [x] Commit `Windows: the verified download lives in the kit`

### Task 3: Separate entries for film and transcript lines, one install at a time

**Files:** modify `core/src/speech/{request,runner,worker,generation,install}.rs`, `core/src/speech/generation/tests.rs`, `core/src/speech/install` tests

**Produces:**

```rust
// RecognitionRequest gains:
pub variant: Option<&'static str>,   // None in the apps: their saved entries stay valid
// generation.rs
pub fn entry_tag(language: Option<&str>, variant: Option<&str>) -> String;
```

- `entry_tag(l, None) == spoken_tag(l)`; `entry_tag(l, Some("phrases")) == format!("{}+phrases", spoken_tag(l))`. A translation follows by itself, as the source's key is in its tag.
- `install_components` holds an exclusive `std::fs::File::lock` on `<root>/install.lock`. While it waits it looks at `stop` every 200 ms (`try_lock`). Once it has the lock it checks again which components are already there.

- [x] Failing tests: `a_variant_has_an_entry_of_its_own` (same file, `None` and `Some("phrases")`: two keys, two `.srt`), `no_variant_keeps_the_key` (equal to `cache_key_for_file(media, 0, &spoken_tag(None))`)
- [x] Failing tests: `a_second_install_waits_and_downloads_nothing` (two threads, one stand-in backend that counts downloads: 1), `stopping_ends_the_wait` (under 1 s)
- [x] Implement; the tests pass; the apps pass `variant: None`
- [x] Commit `Speech: lines of another shape have their own entry, installs take turns`

## Phase 2: convert and info

### Task 4: The crate, its arguments and its files

**Files:** create `cli/Cargo.toml`, `cli/src/{lib,args,files,output,stop}.rs`, `cli/src/main.rs`, `cli/tests/usage.rs`, `docs/agent/features/command-line.md`; modify `Cargo.toml` (member), `tools/check-versions.sh`, `.github/workflows/ci.yml` (`--uncovered … cli` and tests), `AGENTS.md`

**Produces:**

```rust
pub struct Host { pub libmpv: PathBuf, pub ffmpeg: Option<PathBuf>, pub open: fn(&[PathBuf]) -> io::Result<()> }
/// convert, info, subtitles, transcribe, help, -h, --help, -V, --version
pub fn is_command(first: &OsStr) -> bool;
pub fn run(args: Vec<OsString>, host: Host) -> i32;      // args without the program name
// files.rs
pub fn expand(given: &[PathBuf]) -> Vec<PathBuf>;        // Windows only: * and ? in the last part
pub struct Listed { pub path: PathBuf, pub named: bool } // named: written by the user, not found in a folder
pub fn list(given: &[PathBuf]) -> Result<Vec<Listed>, Missing>;
// output.rs
pub struct Output { pub json: bool, pub quiet: bool }    // progress only when standard error is a terminal
// stop.rs
pub fn on_ctrl_c() -> Arc<AtomicBool>;                   // the second one exits 130 at once
```

- A program of its own is built as `lanterna-cli` (the name `lanterna` is the player's in `target/`); it is renamed when packed.
- Arguments that are no command go to `host.open`; none at all opens the player.
- `--profile-dir <dir>` is hidden from the help and moves settings, caches and models, as in the player.
- A folder lists its own files sorted by name, without hidden ones and Live Photo clips: make public the filter of `core/src/convert/session/reading.rs` instead of a copy.

- [x] Failing tests of `expand`: `*.heic` finds `A.HEIC` and `b.heic`, in name order; a file really called `a[1].jpg` is found; a pattern with no match gives `Missing` and exit 2; `*` never matches a hidden file
- [x] Failing tests in `usage.rs`: `--version` prints `lanterna <version>` and exits 0; `convert` without `--to` exits 2; `--to xyz` exits 2 and lists the formats; with `--json`, standard output is one valid JSON document in UTF-8 with `città 日本.jpg` intact
- [x] Implement; tests pass on the three systems in CI
- [x] Commit `Command line: arguments, files and output`

### Task 5: convert

**Files:** create `cli/src/convert.rs`, `cli/src/words.rs`, `cli/tests/convert.rs`; modify `core/src/panels/text.rs` (`failure_id` and `loss_id` public)

**Consumes:** `Batch::start(files, choices, destination, tools, events)`, `Capabilities::probe`, `MpvLib::load`; `core/examples/convert_bench.rs` shows the whole sequence.
**Produces:** `words::text(id: &str) -> String` from `shared/i18n/en.toml` (`include_str!`), used by Tasks 6, 11 and 12.

- `--size` takes `original`, `4k`, `1080p`, `720p` or a number of `Size::STEPS`; another number exits 2 and gives the nearest two.
- Same `cache_dir` as the app, so what a killed command leaves is removed by the next batch of either.
- On Windows `speech::host::tie_children()` runs first.
- JSON, from `Summary` as it is: `{"made":["<new file>"],"skipped":<count>,"failed":[{"source","reason","message"}],"lost":[{"source","what","message"}],"left":<count>,"cancelled":false}`; `reason` and `what` are the text ids.

- [x] Failing tests with real `ffmpeg` and libmpv: PNG to JPG beside the original; a second run gives `name (2).jpg`; `--out` is created; a named `.mp3` to `jpg` exits 1; the same file found in a folder is left out, counted, exit 0
- [x] Failing test: Ctrl+C (`stop` set from the test) during a batch leaves no `.converting.tmp`, no output and no `ffmpeg` child; exit 130
- [x] Implement; tests pass
- [x] Commit `Command line: convert`

### Task 6: info

**Files:** create `cli/src/info.rs`, `cli/tests/info.rs`; modify core only for a public size of a picture, if none is there

**Consumes:** `Reader::new(&lib)`, `Reader::media(path, cancel) -> MediaFacts`, `image::sniff`, `image::meta::read`.

- Audio tracks are numbered from 1 in the order of the file: the `N` of `--track`.
- JSON has the same facts with raw values: seconds, bytes, `hdr` as `null`, `"hdr10"`, `"hlg"` or `"dolby_vision"`; `"gps": true|false` for a picture.

- [x] Failing tests on the sample media: an MKV with two audio tracks and subtitles, an HDR10 file, a song with a cover, a JPEG with EXIF and GPS (no coordinate in the output), a HEIC (its size is there), a text file (exit 1)
- [x] Implement; tests pass
- [x] Commit `Command line: info`

### Task 7: Awake while it works

**Files:** create `cli/src/awake.rs`

- `pub fn hold() -> Awake`, released on drop. Windows: `SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED)` on a thread that lives as long as the guard. macOS: a `/usr/bin/caffeinate -i -w <pid>` child. Linux: a `systemd-inhibit --what=sleep` child tied to the program; when it is missing, as in the Flatpak, nothing happens and nothing is said.

- [x] Implement; `convert`, `subtitles` and `transcribe` hold it, `info` does not
- [x] Windows session: the request to stay awake is there during a batch and not after (`CallNtPowerInformation`, which needs no administrator)
- [x] Commit `Command line: the computer stays awake`

## Phase 3: In the three installations

### Task 8: Windows

**Files:** modify `windows/installer/{build,test-install,sign-release}.ps1`, `windows/setup/src/{registry,restart}.rs`, `windows/setup/src/engine/{install,uninstall}.rs`, `windows/setup/src/tests.rs`, `windows/src/updates/update.rs`, `cli/src/main.rs`

**Produces:**

```rust
// windows/setup/src/registry.rs
pub fn path_with(current: &str, dir: &Path) -> Option<String>;     // None: already there
pub fn path_without(current: &str, dir: &Path) -> Option<String>;  // None: not there
```

- The program is packed as `bin\lanterna.exe` and finds libmpv, `ffmpeg.exe` and the player one folder up.
- `HKCU\Environment\Path` keeps its type (`REG_EXPAND_SZ` or `REG_SZ`) and every other entry byte for byte; then `WM_SETTINGCHANGE` with `Environment`. A value that cannot be read, or of another type, is left alone and logged.
- With `--test-root` the value lives under the test key, never in the real one.
- The command holds the named mutex `Local\Lanterna.Cli`. `install_on_exit` leaves the update for the next time while it exists. The wizard counts `bin\lanterna.exe` among the programs to close, after its usual question.

- [x] Failing tests: `path_with` on an empty value, on one ending in `;`, on one that has the folder in other letters or with a final `\` (`None`), on one with `%USERPROFILE%` (kept unexpanded); `path_without` removes only our entry
- [x] Failing tests: install adds, install again does not add twice, uninstall removes; type and other entries unchanged
- [x] Failing test: `is_player_image` accepts `<dir>\bin\lanterna.exe`; the update is put off while the mutex exists
- [x] Implement; `test-install.ps1` runs `bin\lanterna.exe --version` and a small `convert` from the installed folder
- [x] `sign-release.ps1` checks the signature of `bin\lanterna.exe` too
- [x] Windows session, with the owner's yes to install: a new PowerShell and a new `cmd` find `lanterna`; `lanterna film.mkv` opens the player and gives the prompt back
- [x] Commit `Windows: the command line comes with Setup`

### Task 9: Linux

**Files:** modify `linux/Cargo.toml`, `linux/Cargo.lock`, `linux/src/main.rs`, `linux/flatpak/cargo-sources.json`, `docs/linux-app-spec.md`

- First lines of `main`: when `lanterna_cli::is_command(first argument)`, return the code of `lanterna_cli::run`, before `timing::init` and GTK. `Host::ffmpeg` is `cast::find_ffmpeg()`.
- In the sandbox, a destination that cannot be written says which folders can be (`Pictures/Lanterna`) and the `flatpak override --user --filesystem=<folder>` command.

- [x] Failing test: the built program with `--version` and no `DISPLAY` or `WAYLAND_DISPLAY` prints the version and exits 0
- [x] Implement; regenerate the crate list; the Flatpak builds in the Linux VM (aarch64); CI checks that cargo can read the source it takes, and builds it whole at a release
- [x] In the Flatpak: `convert` into `Pictures/Lanterna`, and the message for another folder
- [x] Commit `Linux: commands without a window`

### Task 10: macOS

**Files:** create `macos/ffi/src/cli.rs`, `macos/Sources/Lanterna/platform/CommandLineTool.swift` and its tests; modify `macos/ffi/Cargo.toml`, `macos/Sources/Lanterna/main.swift`, `macos/Sources/Lanterna/menus/MainMenu*.swift`, `shared/i18n/*.toml`, `docs/macos-app-spec.md`, `docs/agent/domain/parity-matrix.md`

- The FFI exports `run_command(args: Vec<String>, libmpv: String, ffmpeg: Option<String>, bundle: String) -> i32`.
- `/usr/local/bin/lanterna` is a script: it sets `LANTERNA_CLI=1` and runs `<bundle>/Contents/MacOS/Lanterna "$@"`; when the app is no longer there it says to install the tool again from the menu.
- First lines of `main.swift`: with `LANTERNA_CLI` set, remove it, call `runCommand` and exit, before `Prewarm`. Files open with `/usr/bin/open -a <bundle>`, so a running Lanterna gets them.
- The menu writes the script itself when the folder can be written, else through `do shell script … with administrator privileges`. Another `lanterna` found there that is not our script is not replaced: a message says so.
- New texts in ten languages: translated by Codex, as the owner's rules say.

- [x] Failing tests: the script for a path with spaces and quotes; ours is recognised, a stranger's is not
- [x] Failing test in CI: `LANTERNA_CLI=1 …/Lanterna --version` prints the version and exits 0; a `convert` of a sample works
- [x] Implement; the macOS job passes
- [ ] By hand on a real Mac (added to `docs/user-checks.md`): the menu, the password, no icon in the Dock during a command, a file opened in a running Lanterna
- [x] Commit `macOS: a command line tool from the menu`

## Phase 4: subtitles and transcribe

### Task 11: subtitles

**Files:** create `cli/src/speech.rs` (platform, events, consent), `cli/src/speech/measures.rs`, `cli/src/subtitles.rs`, `cli/tests/speech.rs`

**Consumes:** Tasks 1, 2 and 3; `Runner::{recognise, translate}`, `subtitles::caller(false)`, `sidecar::write_next_to`, `lang::english_name`.
**Produces:**

```rust
pub struct Job { pub media: PathBuf, pub track: Option<u32>, pub language: Option<String>, pub translate: Option<String>, pub lines: Lines }
pub enum Lines { Subtitles, Phrases }
pub struct Heard { pub srt: PathBuf, pub language: Option<String>, pub translated: Option<PathBuf> }
pub fn hear(job: &Job, cx: &Context) -> Result<Option<Heard>, SpeechFailure>;   // None: nobody speaks
```

- Order: `Reader::media` for duration and tracks → refuse with no duration or no sound → recognise → wait for `Finished` → translate when asked and the language is another.
- `variant` is `Some("phrases")` for a transcript of a video, `Some("subtitles")` for subtitles of a song, `None` for the two cases the app has: those share their entries with it.
- Questions: `Download` and `Ok` are asked on the terminal, or accepted with `--yes`; `DeleteKeep` always answers keep. No terminal and no `--yes`: the text of the question on standard error, exit 1.
- Speed and processor check measured here are kept in `<data>/command-line.json` (`turbo_rtf`, `cpu_check`); the values of the app's settings come first.
- A translation that ends `UpTo` is a failure that says up to where; no file is written.
- With `--out`, the names of `sidecar::candidate` are used in that folder.

- [x] Failing tests with the stand-in servers: `film.en.srt` beside the video; a second run starts no server and writes nothing new; `--translate it` writes only `film.it.srt`; an existing different `film.it.srt` gives `film.it.ai.srt`
- [x] Failing tests: no duration → exit 1 in under 20 s; no speech → a message, no file, exit 0; no terminal and no `--yes` → nothing downloaded, exit 1
- [x] Failing test: Ctrl+C ends the stand-in server too, exit 130
- [x] Implement; tests pass on the three systems in CI
- [x] With the owner's yes to the downloads, on the Mac (M-series, accurate speech model, light translation): one minute of synthetic English speech in a video, Italian subtitles in 58 s with 1.9 GB of downloads, 0.1 s the second time; transcript with translation 14 s; six Ctrl+C at different moments, always 130 and no server left
- [x] The same in the Windows session (Ryzen 5 3600, Radeon RX 6700 XT, accurate models): 14:41 of speech recognised in 67 s, its text translated into French in 122 s; 5146 MB downloaded in about 3 minutes; Ctrl+C in the translation gives 130 in 0.26 s
- [x] Commit `Command line: subtitles`

### Task 12: transcribe

**Files:** create `cli/src/transcribe.rs`; modify `core/src/subtitles/sidecar.rs`, `cli/tests/speech.rs`

**Consumes:** `hear` of Task 11, `transcript::caller()` with `max_line: Some(400)` (make `MAX_LINE` public), `lines::join`, `save::save`.
**Produces:** `sidecar::candidate_as(media: &Path, language: &str, extension: &str, n: u32) -> Option<PathBuf>`; `candidate` calls it with `"srt"`.

- The file goes beside the original or in the `--out` folder: `<name>.<language>.txt`, `.srt` with `--format srt`. A name that is taken by other content goes on to `.ai`, `.ai2`; the same content is reused.
- With `--translate` only the translated file is saved. A line without a translation keeps its original text.
- `subtitles` and `transcribe` print the path of each file made. JSON of both: `{"files":[{"source","output","language","translated_from":"en"|null}],"failed":[{"source","reason","message"}]}`; no text in it.

- [x] Failing tests: `memo.en.txt` beside the original; `--format srt`; `--translate it` saves only `memo.it.txt`; two files give two files; an existing different `memo.en.txt` is unchanged and `memo.en.ai.txt` is made; accents and Japanese intact in the file
- [x] Failing test: standard output holds the paths and not one line of the text
- [x] Failing test: `subtitles` then `transcribe` of one video give lines of different shape
- [x] Implement; tests pass
- [x] Commit `Command line: transcribe`

## Phase 5: Told to people

### Task 13: Documentation and site

**Files:** modify `README.md`, `docs/core-spec.md`, `docs/windows-app-spec.md`, `docs/user-checks.md`, `docs/agent/domain/parity-matrix.md`, `site/` (one page), the notes of the next release

- Says plainly: the Flatpak command, its alias and its folders; on macOS the tool is installed from the menu.

- [x] Write; every example is run as it is printed
- [x] The site's own checks pass
- [x] Commit `Docs: Lanterna from the command line`
