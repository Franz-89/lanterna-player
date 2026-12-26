# File Conversion 1: Base Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** "Convert…" works from end to end on the three apps, for many files at once, with one real output: 16-bit WAV from audio files.

**Architecture:** `core/src/convert` holds the formats, the plan of each file, the batch with its lanes, and the session behind the panel. `core/src/panels/convert.rs` is the panel model. The apps draw it and lend pickers, keep-awake and notices.

**Tech stack:** Rust (core, Windows, Linux with GTK4, `macos/ffi` with UniFFI 0.33), Swift/AppKit, the bundled `ffmpeg` and libmpv.

**Spec:** `docs/superpowers/specs/2026-12-24-file-conversion-design.md` (approved on 2026-12-24)

Plans of this feature, in order: **1 base**, 2 audio, 3 pictures, 4 video. The constraints below hold for all four.

## Global Constraints

- Work happens in separate clones (`C:\WebDev\lanterna-convert`, and `C:\WebDev\lanterna-convert-ffmpeg` for the FFmpeg builds), on branches from `initial-development`. Never commit on `main`, `master` or `develop`. No worktrees. The other clones and `C:\WebDev\lanterna` belong to other sessions: do not touch them.
- It starts before 1.0.0, but nothing is merged until `v1.0.0` is published, or it would enter that release untested.
- One pull request per plan, into `initial-development`. On 2026-12-24 the owner authorised opening, reviewing and merging them, and publishing the FFmpeg binaries they need, without asking. A merge needs CI green on the three systems and the diff reviewed. The step to `main` and the release stay with the owner.
- When a plan starts, its file moves to `docs/plans/`; when it is done, to `docs/plans/archivio/`.
- Speed is a requirement: a batch of sound takes at most 10% longer than the same `ffmpeg` commands run by hand with the same number at once; for pictures, more at once is not slower than fewer, within the noise of the measure, up to the limit.
- Originals are only read. No existing file is ever replaced. Cancel and failure leave no file.
- Workers for pictures and songs: the logical processors less a sixth of them, at least one left free, from 1 to 32. Videos read at once: the memory of the pictures over 200 MiB, from 1 to that number. Graphics card video: 2. Processor video: 2 up to 1080p, 1 above. Copies: 1.
- Order of the lanes: pictures and songs, copies, graphics card, processor. They do not overlap.
- Priority a little below normal; never Windows efficiency mode or macOS background QoS.
- FFmpeg stays LGPL: no x264, no x265.
- `core/src/convert` imports nothing from `engine::player`, `menu`, `panels` or `settings`. `engine::mpv` is allowed.
- Local files only. Nothing is downloaded.
- Read the agent cards of the files you touch first. Every task ends with its cards updated, then `python tools/agent_docs.py stamp <ids>`, `index` and `check --uncovered core windows macos linux shared libmpv site video tools .github`.
- Code, comments and commits in English, with no mention of plans, issues or dates. Commits are signed off (`git commit -s`).
- Before each commit: `cargo fmt --all --check` and `cargo clippy --locked --workspace --all-targets -- -D warnings`.
- Translations are made by Codex, from the English texts in the plans.

## Review Focus

- **The same file added twice, or once by path and once through its folder:** listed and converted once (test in Task 7).
- **A file deleted, or a USB disk removed, between adding and converting:** that file fails with its reason, the rest goes on (test in Task 6).
- **A name with emoji, a leading dash, 250 characters or a trailing dot:** the output is written and `ffmpeg` does not read the name as an option (test in Task 3 and Task 2).
- **Convert pressed twice, or Cancel in the instant the last file ends:** one batch, one final summary (test in Task 6).
- **Lanterna killed during a batch:** the next batch removes only its own unfinished files (test in Task 2).

## Phase 1: The engine in core

### Task 1: Formats and choices

**Files:** create `core/src/convert.rs`, `core/src/convert/format.rs`, `core/src/convert/tests.rs`; modify `core/src/lib.rs` (`pub mod convert;`)

**Interfaces produced:**

```rust
pub enum Kind { Audio, Picture, Video }
pub enum Format { Mp3, M4a, Flac, Alac, Opus, Ogg, Wav, Aiff,
    Jpg, Png, WebP, Avif, Tiff, Bmp, Gif, Tga, Qoi, Mp4, Mkv, Mov, WebM }
impl Format {
    pub const fn id(self) -> &'static str;         // "mp3", saved in the settings
    pub fn from_id(id: &str) -> Option<Format>;
    pub const fn extension(self) -> &'static str;  // Alac and M4a: "m4a"
    pub const fn label(self) -> &'static str;      // "M4A (AAC)", "ALAC": not translated
    pub const fn lossless(self) -> bool;           // hides the quality
    pub const fn all_for(kind: Kind) -> &'static [Format]; // order of the design's table
}
pub enum Quality { High, Medium, Small }
pub struct Choice { pub format: Format, pub quality: Quality }
pub struct Choices { pub audio: Choice, pub picture: Choice, pub video: Choice }
pub enum Destination { Beside, Folder(PathBuf) }
/// What this build can write, asked once and remembered.
pub struct Capabilities { /* encoders and muxers by name */ }
impl Capabilities {
    pub fn probe(ffmpeg: &Path) -> Capabilities;   // `-encoders` and `-muxers`, together
    pub fn formats(&self, kind: Kind) -> Vec<Format>; // only what works today
}
/// Hidden in release builds until the owner opens it; `LANTERNA_CONVERT=1` shows it.
pub fn available() -> bool;
```

- `all_for(Video)` is MP4, MKV, MOV, WebM, GIF, then every audio format. Defaults: MP3, JPG, MP4, all High.
- Until the later plans, `Capabilities::formats` returns WAV for audio and nothing for the other kinds. Each later plan adds its formats there.
- `probe` reuses `parse_encoder_list` of `cast/transcode/probe.rs`.

- [x] Tests: `every_id_comes_back`, `video_offers_the_audio_formats_last`, `alac_and_m4a_share_the_extension`, `lossless_formats_hide_the_quality` (FLAC, ALAC, WAV, AIFF, PNG, TIFF, BMP, TGA, QOI), `a_missing_encoder_hides_its_format`
- [x] Run `cargo test -p lanterna-core --lib convert::`: they fail to compile, then implement until they pass
- [x] Commit `Convert: formats and choices`

### Task 2: Names, publication, leftovers, free space

**Files:** create `core/src/convert/output.rs`; modify `core/src/common/util.rs` (`free_space` on Windows), `windows/src/speech/platform.rs:62` (use the one of core)

**Interfaces produced:**

```rust
/// Hands out names in list order, so that a batch always gives the same ones.
pub(crate) struct Names { /* names taken by this batch */ }
impl Names { pub fn reserve(&mut self, source: &Path, dest: &Destination, format: Format) -> PathBuf; }
/// A file being written; removed on drop unless published.
pub(crate) struct Unfinished { /* path, line in the journal */ }
impl Unfinished {
    pub fn create(target: &Path, journal: &Journal) -> Result<Unfinished, Failure>;
    pub fn path(&self) -> &Path;
    pub fn publish(self) -> Result<PathBuf, Failure>; // the final name, maybe the next free one
}
/// One locked file for each running batch in `<cache>/convert/`, listing its unfinished files.
pub(crate) struct Journal;
impl Journal { pub fn open(cache_dir: &Path) -> io::Result<Journal>; } // also clears what dead batches left
```

- Names: `<name>.<ext>`, then `<name> (2).<ext>`. A stem is cut at a character boundary so that the temporary name stays within 255 bytes.
- The temporary name is `.<name>.<pid>-<n>.converting.tmp`, in the destination folder.
- Publishing: `create_new` makes an empty file under the final name, then `rename` puts the finished file over it. It never copies the data, on any disk. If the name was taken meanwhile, the next free one is used.
- Clearing: a journal whose lock can be taken belongs to a dead batch. Only paths in it that match the temporary name pattern are removed. User folders are never searched.
- `free_space` on Windows: `GetDiskFreeSpaceExW`, moved from the app.

- [x] Tests: `the_second_file_with_a_name_gets_a_2`, `two_sources_with_one_stem_get_two_names_in_list_order`, `a_name_taken_during_the_work_is_not_replaced`, `dropping_removes_the_file`, `a_dead_batch_is_cleared_and_a_live_one_is_not`, `a_journal_never_removes_a_file_with_another_name`, `long_and_odd_names_are_written` (250 characters, emoji, `-i.wav`, trailing dot)
- [x] Implement, pass, commit `Convert: names, unfinished files and free space`

### Task 3: Running ffmpeg with progress

**Files:** modify `core/src/common/process.rs`; create `core/src/common/process/progress.rs`, `core/src/common/priority.rs`

**Interfaces produced:**

```rust
/// Runs ffmpeg to the end. No total limit: it is stopped when `out_time_us`, `frame` and `total_size`
/// all stand still for `stall`. `on_time` gets the seconds written so far.
pub(crate) fn run_progress(program: &Path, args: &[OsString], stall: Duration, cancel: &AtomicBool,
    on_time: &(dyn Fn(f64) + Sync)) -> Result<(), String>;
pub(crate) mod priority {
    pub fn lower_child(cmd: &mut Command); // Windows BELOW_NORMAL_PRIORITY_CLASS with CREATE_NO_WINDOW; Unix nice 5
    pub fn lower_thread();                 // Windows THREAD_PRIORITY_BELOW_NORMAL; Linux nice 5; macOS QOS_CLASS_DEFAULT
}
```

- The arguments start with `-nostdin -hide_banner -v error -progress pipe:1 -nostats -y`; stderr keeps its 64 KiB limit. `out_time_ms` is not used: it holds microseconds too.
- Paths go in as `file:<absolute path>`, so no name is read as an option or a protocol.
- The wait must not add time: the end of stdout wakes the loop, instead of a fixed poll.

- [x] Unit tests on the parser: `progress_lines_give_seconds`, `n_a_and_cut_lines_are_ignored`
- [x] Tests with a real `ffmpeg` (found as in `core/tests/cast_transcode.rs`, skipped without): `a_run_reports_growing_times`, `cancel_ends_it_within_200_ms`, `a_stalled_run_is_stopped` (a source that never delivers, `stall` of 1 s), `an_error_gives_its_last_line`
- [x] Implement, pass, commit `Run ffmpeg with progress and lower priority`

### Task 4: Reading what is in a file

**Files:** create `core/src/convert/read.rs`; modify `core/src/cast/media.rs` only if a mapping needs to be `pub(crate)`

**Interfaces produced:**

```rust
/// A silent libmpv, kept by a worker and used for file after file.
pub(crate) struct Reader { /* Mpv */ }
impl Reader {
    pub fn new(lib: &Arc<MpvLib>) -> Result<Reader, Failure>;
    pub fn media(&mut self, path: &Path, cancel: &AtomicBool) -> Result<MediaFacts, Failure>;
}
pub struct MediaFacts { pub media: CastMedia, pub audio: Vec<AudioFacts>, pub cover: Option<Cover>,
    pub chapters: usize, pub bytes: u64 }
pub struct AudioFacts { pub ff_index: i64, pub sample_rate: u32, pub depth: u8, pub language: Option<String>,
    pub title: Option<String> } // same order as `media.audio`
pub struct Cover { pub ff_index: i64, pub codec: String }
```

- Options: `vo=null`, `ao=null`, `pause=yes`, `idle=yes`, `config=no`, `terminal=no`, `ytdl=no`, `load-scripts=no`, `audio-file-auto=no`, `sub-auto=no`, `cover-art-auto=no`. Loading waits for `FileLoaded`, 15 s at most, with cancel.
- `depth` is 24 when the codec is lossless and `audio-params/format` is wider than 16 bits, otherwise 16.
- Network addresses are refused before loading.

- [x] Tests with a real libmpv (`core/tests/common/mpv.rs`): `a_song_gives_codec_rate_channels_and_cover`, `one_reader_reads_three_files_in_a_row`, `a_text_file_is_refused`, `a_cut_file_does_not_hang`
- [x] Measure 100 songs with one `Reader` in a release build and write the time in the commit message. Above 20 ms each on the development PC, find what takes the time before going on
- [x] Implement, pass, commit `Convert: read the streams of a file`

### Task 5: The plan of a file

**Files:** create `core/src/convert/plan.rs`, `core/src/convert/audio.rs`

**Interfaces produced:**

```rust
pub enum Lane { Light, Copy, Hardware, Processor }
pub enum Plan { Work(Work), Skip(Skip), Refuse(Refusal) }
pub struct Work { pub lane: Lane, pub lost: Vec<Loss>, pub seconds: Option<f64>, pub bytes: Option<u64> /* best guess; None when the duration may be a guess */, pub task: Task }
pub enum Task { Ffmpeg(Vec<OsString>) /* between input and output */ }
pub enum Skip { SameFormat }
pub enum Refusal { NotMedia, NoSound, Protected, Network, Unreadable(String), NotOffered(Format) }
pub enum Loss { Cover, Chapters, Tags }   // the later plans add theirs
pub fn plan_media(facts: &MediaFacts, choice: Choice, caps: &Capabilities) -> Plan;
```

- In this plan: WAV only, `-map 0:<index> -map_metadata 0 -vn -sn -dn -c:a pcm_s16le -threads 1 -rf64 auto -f wav`. A WAV source is `Skip(SameFormat)`. A cover gives `Loss::Cover`.
- Estimate of WAV bytes: seconds × rate × channels × 2, plus 64 KiB.

- [x] Tests: `a_song_becomes_wav`, `a_wav_is_skipped`, `a_cover_is_reported_lost`, `a_file_without_sound_is_refused`, the estimate, `None` when the duration may be a guess
- [x] Implement, pass, commit `Convert: the plan of a file`

### Task 6: The batch and its lanes

**Files:** create `core/src/convert/lanes.rs`, `core/src/convert/batch.rs`

**Interfaces produced:**

```rust
pub struct Limits { pub light: usize, pub hardware: usize, pub processor: usize, pub memory: u64 }
impl Limits { pub fn of_this_computer() -> Limits; pub fn for_processors(n: usize) -> Limits; }
/// Which waiting item may start now. Pure.
pub(crate) fn next(waiting: &[Need], running: &[Need], limits: &Limits) -> Option<usize>;
pub(crate) struct Need { pub lane: Lane, pub memory: Option<u64>, pub above_1080p: bool }

pub struct Tools { pub ffmpeg: Option<PathBuf>, pub mpv: Option<Arc<MpvLib>>, pub cache_dir: PathBuf }
pub struct Batch { /* threads, cancel */ }
impl Batch {
    pub fn start(files: Vec<(PathBuf, Kind)>, choices: Choices, dest: Destination, tools: Arc<Tools>,
        events: Arc<EventQueue<Event>>) -> Batch;
    pub fn cancel(&self);
    pub fn progress(&self) -> Progress; // cheap: read by the interface at each frame
}
pub struct Progress { pub done: usize, pub total: usize, pub share: f32, pub current: Option<PathBuf> }
pub enum Event { Changed, Finished(Summary) }
pub struct Summary { pub made: Vec<PathBuf>, pub skipped: usize, pub failed: Vec<(PathBuf, Failure)>,
    pub lost: Vec<(PathBuf, Loss)>, pub cancelled: bool, pub not_smaller: usize }
pub enum Failure { Refused(Refusal), Missing, DiskFull, CannotWrite, Stalled, Tool(String), Cancelled }
```

- `EventQueue` stays in `core/src/speech/events.rs` and is imported from there: the audio transcript is changing that module at the same time.
- Files are read and planned by the light workers, just ahead of the work, so the first conversion starts at once. A light item is converted by the worker that read it. The other lanes wait until all files are planned.
- `Changed` is sent at most 10 times a second. `Finished` is sent exactly once.
- `DiskFull` stops the batch; every other failure goes on to the next file. Free space is checked against the estimate plus 64 MiB before each file.
- A panic in a worker counts as a failure of its file.

- [x] Tests of `next` and `Limits`: `a_share_of_the_processors_is_left_free`, `as_many_light_files_run_as_the_limit_says`, `the_videos_read_at_once_follow_the_memory`, `lanes_do_not_overlap`, `two_videos_at_once_and_one_above_1080p`, `a_picture_over_the_memory_limit_runs_alone`, `unknown_memory_runs_alone`
- [x] Tests of the batch with a fake writer: `a_failure_does_not_stop_the_others`, `a_missing_file_fails_alone`, `a_full_disk_stops_the_batch`, `cancel_leaves_no_file`, `cancel_at_the_last_file_gives_one_summary`, `a_panic_is_a_failure`
- [x] Integration test `core/tests/convert.rs` with real tools: three songs to WAV, read back with `Reader`, tags present, originals with the same checksum
- [x] Implement, pass, commit `Convert: batches in lanes`

### Task 7: The session behind the panel

**Files:** create `core/src/convert/session.rs`

**Interfaces produced:**

```rust
pub struct Session { /* files, choices, destination, state */ }
impl Session {
    pub fn new(tools: Tools, saved: Saved) -> Session;
    pub fn set_waker(&self, waker: impl Fn() + Send + Sync + 'static);
    pub fn add(&mut self, paths: &[PathBuf]) -> Added;      // Added { new: usize, refused: usize }
    pub fn add_folder(&mut self, folder: &Path);            // kinds already in the list, or all; no subfolders
    pub fn clear(&mut self);
    pub fn choose(&mut self, kind: Kind, format: Format);
    pub fn set_quality(&mut self, kind: Kind, quality: Quality);
    pub fn set_destination(&mut self, dest: Destination);
    pub fn start(&mut self) -> Start;                       // Started, AlreadyRunning, NeedsFolder, Empty
    pub fn cancel(&mut self);
    pub fn poll(&mut self) -> Vec<Notice>;                  // Finished { made, failed }
    pub fn view(&self) -> View;
    pub fn saved(&self) -> Saved;                           // what the settings keep
    pub fn running(&self) -> bool;
}
pub enum Phase { Choosing, Running(Progress), Done(Summary) }
pub struct View { pub phase: Phase, pub groups: Vec<Group>, pub destination: Destination, pub warnings: Vec<Warning>,
    pub can_start: bool }
pub struct Group { pub kind: Kind, pub count: usize, pub formats: Vec<Format>, pub choice: Choice }
pub struct Warning { pub loss: Loss, pub files: usize }
pub struct Saved { pub choices: Choices, pub folder: Option<PathBuf> }
```

- Files are the same when their canonical paths are equal. Kinds come from `media::formats::kind_of_path`; subtitles and 3D models are refused.
- `NeedsFolder` when `Beside` is chosen and a source folder cannot be written. Because `is_writable` always says yes on Windows, a `CannotWrite` at the first file of a folder also asks.
- Warnings are looked for on one background thread, headers only, and stop as soon as Convert is pressed.
- A saved format that this build cannot write falls back to the first one offered.

- [x] Tests: `the_same_file_is_listed_once`, `a_folder_adds_only_the_kinds_in_the_list`, `start_twice_gives_one_batch`, `files_cannot_be_added_while_running`, `a_read_only_folder_asks_for_another`, `ten_thousand_files_are_added_in_under_200_ms`, `a_format_gone_from_the_build_falls_back`
- [x] Implement, pass, commit `Convert: the session behind the panel`

## Phase 2: Panel, menu and words

### Task 8: Panel model

**Files:** create `core/src/panels/convert.rs`, `core/src/panels/convert/tests.rs`; modify `core/src/panels.rs`, `core/src/panels/text.rs`

**Interfaces produced:**

```rust
pub enum Part { Close, AddFiles, AddFolder, Format(Kind, usize), Quality(Kind, usize), Beside, ChooseFolder,
    Convert, Cancel, ShowFolder, Again, Failure(usize) }
pub enum Outcome { None, Close, AddFiles, AddFolder, Choose(Kind, Format), Quality(Kind, Quality), Beside, ChooseFolder,
    Convert, Cancel, ShowFolder(PathBuf), Again }
impl ConvertPanel {
    pub fn new(view: View, width: f32, height: f32, texts: PanelTexts) -> Self;
    pub fn update(&mut self, view: View);
    pub fn set_size(&mut self, width: f32, height: f32);
    pub fn parts(&self) -> Vec<PartView>;           // Tab order, with rectangle, text, state
    pub fn hit(&self, x: f32, y: f32) -> Option<Part>;
    pub fn click(&mut self, part: Part) -> Outcome;
    pub fn key(&mut self, key: PanelKey) -> Outcome;
    pub fn scroll_by(&mut self, delta: f32);
}
```

- Formats are small buttons that wrap on more lines, all visible: one click instead of opening a list, and there is no drop-down in the panels today. In a video group the audio formats stand on their own line, headed "Sound only". Quality is a segmented control like `Control::Segmented`.
- Focus, keys, `NoteHeights` and scrolling follow `panels/settings.rs`; `PanelKey` is the one of `panels.rs`.
- In `Done`, at most 100 failed files are listed, then "and {count} more".

- [x] Tests: `formats_wrap_and_stay_inside_at_the_minimum_width`, `tab_reaches_every_part`, `arrows_move_between_formats`, `lossless_hides_the_quality`, `running_shows_only_progress_and_cancel`, `done_lists_the_failures`, `updating_keeps_focus_and_scroll`
- [x] Implement, pass, commit `Convert: the model of the panel`

### Task 9: Menu, settings and words

**Files:** `core/src/menu/{model,rules,build,text}.rs`; `core/src/settings.rs`; `shared/i18n/*.toml` (ten languages); `macos/ffi/src/{menu,settings,strings}.rs`

**Interfaces produced:** `menu::Action::Convert`; `MenuFacts::convert: bool`; `Settings::{convert_audio, convert_picture, convert_video}: String` (`"mp3:high"`), `Settings::convert_folder: Option<PathBuf>`

- "Convert…" stands after "Open" in `app_entries`, so every context menu has it, with or without a file, except for a 3D model. It is absent when `convert::available()` is false.
- An unreadable saved value gives the default, as `parse_lenient` does elsewhere.

| Id | English text |
|---|---|
| `convert` | Convert… |
| `convert_title` | Convert files |
| `convert_add_files` | Add files |
| `convert_add_folder` | Add a folder |
| `convert_empty` | Add files or drop them here |
| `convert_audio` / `convert_pictures` / `convert_videos` | Audio ({count}) / Pictures ({count}) / Video ({count}) |
| `convert_sound_only` | Sound only |
| `convert_quality` | Quality |
| `convert_high` / `convert_medium` / `convert_small` | High / Medium / Small file |
| `convert_save_in` | Save in |
| `convert_beside` | Beside the originals |
| `convert_choose_folder` | Choose a folder |
| `convert_start` | Convert |
| `convert_progress` | {done} of {total} |
| `convert_done` | {count} files converted |
| `convert_skipped` | {count} already in this format |
| `convert_failed` | {count} not converted |
| `convert_more` | and {count} more |
| `convert_not_smaller` | {count} are not smaller than the originals |
| `convert_show_folder` | Show in folder |
| `convert_again` | Convert more |
| `convert_close_question` | A conversion is running. Stop it and close Lanterna? |
| `convert_cannot_write` | Lanterna cannot write in this folder. Choose another one. |
| `convert_disk_full` | The disk is full |
| `convert_file_missing` | The file is no longer there |
| `convert_unreadable` | The file cannot be read |
| `convert_no_sound` | The file has no sound |
| `convert_protected` | The file is protected |
| `convert_local_only` | Only files on this computer can be converted |
| `convert_error` | The conversion did not succeed |
| `convert_lost_cover` / `convert_lost_chapters` / `convert_lost_tags` | {count} will lose the cover / the chapters / some information |

- [x] Gemini translates the texts into the other nine languages, keeping `{count}`, `{done}` and `{total}`
- [x] Tests: `convert_stands_after_open`, `a_model_has_no_convert`, `convert_is_absent_when_not_available`, `saved_choices_come_back`, and the existing completeness tests of `panels`, `menu` and `macos/ffi`
- [x] Implement, pass, commit `Convert: menu, settings and words`

## Phase 3: The three apps

Each app: opens the panel with the open file already in the list; sends drops on the open panel to `Session::add` instead of the player; adds a second button "Convert…" on the start screen; keeps the computer awake while `running()`; shows the notice `convert_done` when the panel is closed; asks `convert_close_question` (Yes/No) before closing. Closing the panel keeps the `Session`.

### Task 10: Windows

**Files:** create `windows/src/panels/convert.rs`, `windows/src/panels/convert/{ui,draw}.rs`, `windows/src/a11y/bridge/convert.rs`, `windows/src/platform/show_in_folder.rs`; modify `panels/overlay.rs` (`OverlayKind`), `dialogs/picker.rs` (folder picker with `FOS_PICKFOLDERS`), `menus/menu_ui.rs`, `window/wndproc.rs` (drop, close), `app/lifecycle.rs`, `empty_state/empty.rs`

- `ffmpeg` from `bundled_ffmpeg()`, checked to exist; libmpv loaded as in `controls/thumb.rs:171`.
- The waker posts a new `WM_APP` message; the panel redraws from `Session::view()`.
- Awake: `SleepGuard::new(Hold::…)` for the system, not the screen. Show in folder: `SHOpenFolderAndSelectItems`.

- [x] Panel, picker, drop, start screen, notice, awake, close question; UI Automation names, roles and states for every part
- [x] `cargo test --locked -p lanterna -p lanterna-kit` and the core tests pass
- [x] In the real app: 20 songs to WAV by keyboard and by window messages; cancel; close during a batch; a dropped folder; a read-only destination
- [ ] By hand on Windows: the real mouse, a drag from Explorer, the system pickers, a screen reader
- [x] Commit `Windows: convert files`

### Task 11: Linux

**Files:** create `linux/src/panels/convert.rs`, `linux/src/panels/convert/ui.rs`; modify `panels/panel.rs` (`Panel`), `panels/ui.rs`, `dialogs/ui.rs` (`select_folder`), `controls/connect.rs`, `menus/ui/{route,actions}.rs`, `app/state.rs`, `empty_state/widget.rs`, `a11y/spec.rs`

- `ffmpeg` from `find_ffmpeg()`; waker with `glib::idle_add_once` as in `speech/speech_ui.rs`; awake with `cast::sleep_guard::SleepGuard`; show in folder through `gtk::FileLauncher::open_containing_folder`.
- In the Flatpak, a folder picked through the portal is the way to write where the sandbox does not reach.

- [x] Same list as Windows, with GTK accessibility
- [x] In `linux/`: `cargo test --locked -- --test-threads=1` and clippy pass
- [x] Checks in the real app, native and Flatpak, in a virtual machine
- [ ] What `docs/user-checks.md` leaves open under File conversion (Linux)
- [x] Commit `Linux: convert files`

### Task 12: macOS

**Files:** create `macos/ffi/src/convert.rs`, `macos/Sources/Lanterna/panels/convert/{ConvertPanelView,ConvertModel,SettingsController+Convert}.swift` and tests; modify `macos/ffi/src/lib.rs`, `menus/MainMenu*.swift`, `app/AppDelegate+Open.swift`, `app/AppDelegate+WindowDelegate.swift`, `window/DropView.swift`, `empty_state/EmptyStateView.swift`, `panels/settings/SettingsController.swift`

- The FFI object `ConvertSession` wraps `convert::Session` behind a mutex, with a foreign trait `ConvertObserver { fn changed(&self); }` called from the waker, as `phone_remote.rs` does. Swift reads `view()`.
- Awake: its own `ProcessInfo` activity `.idleSystemSleepDisabled`, apart from the playback one. Show in Finder: `NSWorkspace.activateFileViewerSelecting`. "Convert…" also stands in the File menu of the menu bar.

- [x] Same list as Windows, with VoiceOver
- [x] `cargo test --locked` in `macos/ffi`, `bash ffi/generate-swift.sh --debug`, `swift test --skip FileAssociationTests` pass
- [x] Checks in the real app, in the background on an isolated copy
- [ ] What `docs/user-checks.md` leaves open under File conversion (macOS)
- [x] Commit `macOS: convert files`

## Phase 4: Speed and closing

### Task 13: Speed check, cards and checks for the owner

**Files:** create `core/examples/convert_bench.rs`, `docs/agent/features/file-conversion.md`; modify `docs/agent/features/panel-models.md`, `docs/agent/domain/parity-matrix.md`, `docs/user-checks.md`, `docs/core-spec.md`

- `convert_bench <folder> <format>` runs the folder first with bare `ffmpeg` commands, as many at once as the lane allows, then through `Batch`, three times each in alternating order, and prints the medians and the ratio. The later plans use it too.

- [x] 60 songs of 4 minutes to WAV in a release build on the development PC: ratio 0.98 (at most 1.10); numbers in the pull request
- [ ] The same measure at least once on macOS and on Linux
- [x] No dropped frames (`frame-drop-count`) with 60 songs to MP3 while libmpv, with the options of Lanterna, plays a 4K video
- [ ] The same with the batch to WAV and the video playing in the app
- [x] Cards, parity matrix, user checks and `docs/core-spec.md` updated
- [x] CI green on the three systems; pull request opened, reviewed, and merged once `v1.0.0` is published
