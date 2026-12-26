# Audio Transcript Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** a panel under the audio player with the text of the file and its translation, built on one common recognition and translation module.

**Architecture:** `core/src/speech` keeps recognition and translation only. Film subtitles move to `core/src/subtitles`; the new `core/src/transcript` holds the state of the audio transcript, and `core/src/panels/transcript.rs` its panel model. The three apps draw the model and carry out its actions.

**Tech stack:** Rust (core, Windows, Linux with GTK4, `macos/ffi` with UniFFI), Swift/AppKit, whisper-server and llama-server as pinned today.

**Spec:** `docs/superpowers/specs/2026-12-24-audio-transcript-design.md` (approved on 2026-12-24)

## Global Constraints

- Work happens in the separate clone `C:\WebDev\lanterna-transcript`, on branches cut from `initial-development`. It started before 1.0.0 at the owner's request; nothing is merged until `v1.0.0` is published. Never commit on `main`, `master` or `develop`. No worktrees.
- One pull request per phase, into the development branch. On 2026-12-24 the owner authorised opening, checking and merging them without asking. A merge needs CI green on the three systems and the diff reviewed. The step to `main` and the release stay with the owner.
- One branch per phase, each on top of the one before; the pull requests are stacked.
- No new model, engine or crate.
- Film subtitles behave as today, except for the split-word fix and `*music*` being dropped (Task 2). The subtitle translation prompt stays identical, byte for byte.
- Cache keys, folder and `SIDECAR_VERSION` do not change.
- `speech` imports nothing from `subtitles`, `transcript`, `engine`, `menu`, `panels`, `settings`, nor `crate::Player` or `crate::Track`.
- Recognition and translation start only when the user asks. Nothing downloads without a yes.
- Local files only.
- Read the agent cards of the files you touch before each task. Every task ends with its cards updated, then `python tools/agent_docs.py stamp <ids>`, `index` and `check --uncovered core windows macos linux shared libmpv site video tools .github`.
- Code, comments and commits in English, with no mention of plans, issues or dates.
- Before each commit: `cargo fmt --all --check` and `cargo clippy --locked --workspace --all-targets -- -D warnings`.

## Review Focus

- **A recording of several hours:** thousands of rows must scroll smoothly. Row heights are measured once per width (test in Task 7).
- **A song or an instrumental:** if no speech is found the panel says so, not an empty list (test in Task 5).
- **The file changes while the download question is open:** a late yes starts nothing for the new file (test in Task 5).
- **Lines redone after the language settles, while the user reads further down:** the list must not jump (test in Task 7).
- **Saving to a folder that cannot be written:** an error is shown and an existing file is left as it was (test in Task 6).

## Phase 1: One common module

No change in behaviour. This phase lands alone.

### Task 1: Move film subtitles out of `speech`

**Files:**
- Create: `core/src/subtitles/mod.rs`
- Move from `core/src/speech/` to `core/src/subtitles/`, tests included: `controller.rs` and `controller/`, `auto_translate.rs`, `sidecar.rs`, `driver.rs`
- Split: `core/src/speech/source.rs` into itself and `core/src/subtitles/source.rs`
- Create: `core/src/speech/runner.rs`, `core/src/speech/request.rs`, `core/src/speech/follow.rs`, `core/src/speech/tests.rs`
- Modify: `core/src/lib.rs`, `core/src/speech/{mod,worker,translate_worker,generation,translation,run,platform,texts,translate}.rs`
- Modify imports: `core/src/engine/player/{options,subtitles}.rs`, `core/src/media/tracks/sync.rs`, `core/src/menu/{model,speech,tests}.rs`; `windows/src/{series,speech,tracks}`, `linux/src/{series,speech,tracks}`, `macos/ffi/src/{intro,menu,subtitles,speech_ctl}.rs`, `macos/ffi/src/speech*/`

**Interfaces produced:**

```rust
// speech/request.rs: plain data, moved from controller/types.rs without `save_next_to_video`
pub struct RecognitionRequest { pub session: u64, pub media: PathBuf, pub duration: f64, pub audio_index: u32,
    pub choice: ModelChoice, pub turbo_rtf: Option<f64>, pub language: Option<String>, pub max_line: Option<u32> }
pub struct TranslationRequest { /* the fields of today, without save_next_to_video */ }
pub struct TranslationLookup { /* unchanged */ }
pub struct Verdicts { /* unchanged */ }

pub struct Completed<'a> { pub srt: &'a Path, pub media: &'a Path, pub language: Option<&'a str> }
pub type OnComplete = Arc<dyn Fn(Completed<'_>) + Send + Sync>;

/// What differs between the features that ask for a run.
#[derive(Clone)]
pub struct Caller { pub confirm_recognition: Word, pub confirm_translation: Word,
    pub prompt_lines: &'static str, pub on_complete: Option<OnComplete> }

// speech/runner.rs, feature `pinned-download`
impl<P: Platform> Runner<P> {
    pub fn new(platform: Arc<P>, dirs: Dirs) -> Self;
    pub fn dirs(&self) -> &Dirs;
    pub fn moved_to(&self, position: f64);
    pub fn recognise(&mut self, request: RecognitionRequest, caller: Caller);
    pub fn translate(&mut self, request: TranslationRequest, caller: Caller);
    pub fn stop_recognition(&mut self);
    pub fn stop_translation(&mut self);
    pub fn look_up(&self, lookup: Lookup);
    pub fn look_up_translation(&self, lookup: TranslationLookup);
    pub fn read_hardware(&self);
    pub fn probe_engine(&self, request: u64, choice: TranslationChoice, verdicts: Verdicts);
    pub fn delete_models(&mut self);
}

// speech/follow.rs: moved from the controller, fields public
pub struct Follow { pub path: String, pub key: String, pub target: String, pub automatic: bool }
impl Follow { pub fn goes_on_with(&self, path: Option<&str>) -> bool; }

// subtitles/driver.rs
impl<P: Platform> Driver<P> { pub fn runner(&mut self) -> &mut Runner<P>; /* new, work, job, moved_to, dirs as today */ }
```

- `Local` (from `auto_translate.rs`) moves to `speech/runner.rs`.
- `speech/source.rs` keeps `TrackSource`, `load_cues`, `load_cues_cancellable`, `CANCELLED`, `spoken_tag`, `is_image_codec`, `is_local_file`, `external_file_tag`, `translation_target`. Everything that takes `Player`, `Track` or `SubtitleStream`, plus `follows_audio`, `generated_source`, `shows_cached`, `TranslateAvail` and `translate_avail`, goes to `subtitles/source.rs`.
- `Work::Generate` and `Work::Translate` become `{ request, save_next_to_video: bool }`. `Driver` turns the flag into `on_complete`, which calls `sidecar::save_complete`.
- `Sentence::ConfirmRecognition` and `ConfirmTranslation` gain `question: Word`; `texts::confirm_recognition` and `confirm_download` take it as a parameter.
- `build_prompt(context, lines, target_name, prompt_lines)`. Subtitles pass `"subtitle lines"`.
- `max_line` is carried but not sent yet: subtitles pass `None`.

- [x] Run the baseline and keep the output: `cargo test --locked -p lanterna-core --lib -- --test-threads=1` and `cargo test --locked -p lanterna -p lanterna-kit`
- [x] Add to `translate/tests.rs` a test `the_subtitle_prompt_is_unchanged` that compares `build_prompt` with the full text it gives today for one context line, two lines and "Italian"; it passes before the move
- [x] Add `speech/tests.rs::speech_knows_no_feature`: reads every non-test `.rs` under `core/src/speech` and fails on `crate::` followed by `subtitles`, `transcript`, `engine`, `menu`, `panels`, `settings`, `Player` or `Track`, also inside `use crate::{…}`; run it and see it fail
- [x] Create `request.rs`, `follow.rs` and `runner.rs`, and make `Driver` use `Runner`; core tests pass
- [x] Replace the three `sidecar::save_complete` calls with `on_complete`; add `worker/tests.rs::a_complete_run_tells_its_caller_once` and `a_stopped_run_does_not_tell_its_caller`
- [x] Pass wording and prompt words through `Caller`
- [x] Move the subtitle files and split `source.rs`; `speech_knows_no_feature` passes
- [x] Update the imports of the three apps
- [x] Run both baseline commands again: same tests, all passing, only paths changed
- [x] Run the random-order test on more seeds: `LANTERNA_SPEECH_SEEDS=2000 cargo test -p lanterna-core --lib subtitles::controller -- --test-threads=1`
- [x] Cards: new `covers` for `speech-generation`, `speech-translation`, `speech-controller`; `system/architecture` and the core line in `AGENTS.md` name the two modules
- [x] Commit `Core: recognition and translation in a module of their own`
- [x] Push and check that the macOS and Linux jobs of CI pass

## Phase 2: Split-word fix

### Task 2: Whole words and the caller's line length

**Files:** `core/src/speech/{whisper,generation,worker}.rs` and their tests

**Interfaces produced:** `transcribe(port: u16, wav: &[u8], language: Option<&str>, max_line: Option<u32>, timeout: Duration) -> Result<Transcript, SpeechError>`

- [x] Tests in `whisper/tests.rs`, on the body the fake server receives: `words_are_never_split` (field `split_on_word` is `true`), `subtitles_send_no_line_limit` (no `max_len` for `None`), `a_caller_can_ask_for_longer_lines` (`max_len` is `400` for `Some(400)`); see them fail
- [x] Send the fields and carry `max_line` from the request to `transcribe`; tests pass
- [x] Try it with the real engine on a file with speech: no line starts in the middle of a word
- [x] Add `*music*` to `HALLUCINATIONS` in `whisper.rs`, with a test: the engine gives it on music and the filter lets it through today. It applies to films too
- [x] Update the `speech-generation` card and commit `Generated subtitles: never cut a line inside a word`

## Phase 3: The transcript in core

### Task 3: What the panel needs from `speech`

**Files:** `core/src/speech/{run,worker,runner,cache}.rs`; every place that builds `SpeechEvent::Cached`

**Interfaces produced:**

```rust
SpeechEvent::Cached { /* today's fields */ percent: u8, complete: bool }
SpeechEvent::Cues { request: u64, srt: PathBuf, cues: Vec<Cue> }   // empty when the file cannot be read
impl SpeechEvent { pub fn session(&self) -> Option<u64>; }          // translation runs included
impl<P: Platform> Runner<P> { pub fn read_cues(&self, request: u64, srt: PathBuf); }
impl SubtitleCache { pub fn percent(&self, duration: f64) -> u8; }
```

- [x] Tests: `a_partial_entry_is_found_with_its_percent` (100 s covered of 400 gives 25 and `complete: false`), `overlapping_ranges_count_once`, `cues_are_read_off_the_calling_thread`, `an_unreadable_file_gives_no_cues`
- [x] Implement; the subtitle controller ignores `Cues` and the two new fields
- [x] Update the card and commit `Speech: tell how much of a file is recognised and read its lines`

### Task 4: Lines, copy and save text

**Files:** create `core/src/transcript/mod.rs`, `core/src/transcript/lines.rs` and `core/src/transcript/lines/tests.rs`

**Interfaces produced:**

```rust
pub struct Line { pub start: f64, pub end: f64, pub text: String, pub translation: Option<String> }
pub fn join(original: &[Cue], translated: &[Cue]) -> Vec<Line>;
pub fn line_at(lines: &[Line], position: f64) -> Option<usize>;
pub fn to_txt(lines: &[Line], translations: bool) -> String;
pub fn to_srt(lines: &[Line], translations: bool) -> String;
```

- Lines match when start and end are within 1 ms. A translation equal to its original counts as missing.
- `line_at` gives the last line that has started, also in the silence after it; `None` before the first.

- [x] Tests: `a_translation_goes_under_its_line`, `a_line_without_translation_stays_alone`, `an_untranslated_copy_is_not_shown_twice`, `the_line_stays_current_in_a_silence`, `nothing_is_current_before_the_first_line`, `text_has_no_times`, `srt_carries_the_translation_as_a_second_line`, `a_dash_is_kept`
- [x] Implement and pass: `cargo test -p lanterna-core --lib transcript`
- [x] Create the card `features/transcript`, covering `core/src/transcript/**`, and commit `Transcript: lines with their translation, as text and as SRT`

### Task 5: State machine

**Files:** create `core/src/transcript/controller.rs` and `core/src/transcript/controller/tests.rs`; modify `core/src/media/profile.rs`, `core/src/subtitles/controller.rs` and `core/src/subtitles/controller/types.rs`

**Interfaces produced:**

```rust
/// Runs of the transcript count from here, so that an event names its feature.
pub const FIRST_SESSION: u64 = 1 << 32;
pub enum Owner { Subtitles, Transcript, Both }
pub fn owner(event: &SpeechEvent) -> Owner;            // Both when the event carries no session

pub struct Media { pub path: String, pub duration: f64, pub local: bool, pub transcript: bool, pub audio_index: Option<u32> }
pub enum Unavailable { NotLocal, NoAudio, UnknownLength, Casting, NoEngine }
pub enum Status { Unavailable(Unavailable), Empty, Working { phase: Phase, percent: u8 }, Stopped { percent: u8 },
    Ready, NoSpeech, Failed(Fail) }
pub enum Translation { None, SameLanguage, Working { phase: TPhase, percent: u8 }, Partial, Ready, Failed(TFail) }

pub enum Input<'a> {
    Surroundings { settings: &'a Settings, interface: &'a str, casting: bool },
    Opening { file: u64 }, OpenRefused, Loaded { file: u64, media: Media }, Closed { file: u64 },
    AudioStream(Option<u32>), Playback { position: f64 },
    Start, Stop, Translate, StopTranslation, ShowTranslations(bool),
    Event(SpeechEvent), Shutdown,
}
pub enum Action {
    Recognise(RecognitionRequest), Translate(TranslationRequest), StopRecognition, StopTranslation,
    LookUp(Lookup), LookUpTranslation(TranslationLookup), ReadCues { request: u64, srt: PathBuf },
    Ask(Question), KeepTurboSpeed(f64), KeepCpuCheck(CpuCheck),
    /// Status, lines or current line changed: draw again.
    Changed,
}
impl Controller {
    pub fn new(recognition: bool) -> Self;
    pub fn on(&mut self, input: Input<'_>) -> Vec<Action>;
    pub fn status(&self) -> Status;
    pub fn translation(&self) -> Translation;
    pub fn lines(&self) -> &[Line];
    pub fn current(&self) -> Option<usize>;
    pub fn shows_translations(&self) -> bool;
    pub fn target(&self) -> String;
    pub fn can_save(&self) -> bool;     // some text, and nothing running
    pub fn busy(&self) -> bool;         // uses the models: `models_busy`
    pub fn asks(&self) -> bool;
}
pub fn caller() -> Caller;              // the transcript's words, no completion step
```

- `MediaProfile` gains `transcript: bool`, true for audio only. `speech` and `subtitles` stay false for audio.
- The subtitle `Surroundings` gains `models_in_use: bool` (the transcript's `busy()`): deleting the models then gives `Notice::ModelsBusy`.
- Requests use `max_line: Some(400)` and `Source::Generated { key }`. The key is `cache_key_for_file` with `spoken_tag`, as for subtitles.
- `Translation::Partial` is a translation stopped before the end: Translate goes on from there.
- A translation that ends with `UpTo` waits in `Follow` and starts again when the text grows.
- `caller()` uses `"lines of a transcript"` for the prompt and the words of Task 8.

- [x] Add the two `Word`s `TranscriptConfirmDownload` and `TranscriptConfirmTranslation`, with their English and Italian text from Task 8
- [x] Tests for starting and stopping: `nothing_starts_by_itself`, `saved_text_is_shown_on_load`, `a_partial_text_is_stopped_with_its_percent`, `start_after_stop_asks_for_the_same_entry`, `refusing_the_download_goes_back_to_empty`, `no_speech_is_said`, `a_new_spoken_language_looks_up_its_own_entry`
- [x] Tests for the file and the TV: `another_file_stops_the_run_and_drops_its_lines`, `a_late_yes_starts_nothing_for_the_new_file`, `a_cast_stops_the_run_and_keeps_the_text`, `a_video_makes_it_unavailable`, `late_events_of_an_old_run_are_ignored`
- [x] Tests for translation: `translation_follows_a_growing_text`, `translation_starts_again_after_it_caught_up`, `the_same_language_cannot_be_translated`, `the_automatic_option_of_subtitles_does_nothing_here`, `a_processor_check_is_kept`
- [x] Test the shared parts: `events_reach_their_owner` for each `SpeechEvent` variant, and in the subtitle tests `models_used_by_a_transcript_are_not_deleted`
- [x] Implement and pass: `cargo test -p lanterna-core --lib transcript`, then the whole core suite
- [x] Update the cards `features/transcript`, `speech-controller` and `media-formats`, and commit `Transcript: the state of the text of an audio file`

### Task 14: The audio window in one place

The same positions and limits are written three times today, and the panel makes the height variable. This step comes first and changes nothing that can be seen.

**Files:** `core/src/common/audio_window.rs` (or a folder of that name) and its tests; `windows/src/audio_mode/{layout,frame}.rs`, `linux/src/controls/layout/audio.rs`, `linux/src/audio_mode.rs`, `macos/ffi/src/audio_width.rs`, `macos/Sources/Lanterna/audio_mode/{AudioGeometry,PlayerWindow+Audio}.swift`

**Interfaces produced:**

```rust
pub struct AudioLayout { pub bounds: Rect, pub cover: Rect, pub title: Rect, pub details: Option<Rect>, pub centered: bool }
pub fn layout(w: f32, h: f32, compact: bool, details: bool) -> AudioLayout;
/// Content height of the compact window, with the panel when it is open.
pub fn content_height(panel: Option<u32>) -> u32;
/// Where the window goes: the top left corner stays, and it is pushed back inside `area`.
/// `y` grows downward; macOS converts.
pub fn place(current: Rect, size: (f32, f32), area: Rect) -> Rect;
```

- The calls that resize the window, the drawing and the measuring of text stay in the apps.

- [x] Core tests with the numbers of today, taken from the tests of the three apps: compact and full screen, with and without details, at 432, 660 and 1920
- [x] Implement, switch the three apps, remove their copies and the tests that only repeated them
- [ ] Windows looks the same at 100% and 200% (done: tried at 150%, sizes at 100% and 200% compared by a test, CI on the three systems; open: a look on a real screen at 100% and 200%)
- [x] Update the card `audio-mode` and commit `Audio window: positions and limits live once in core`

### Task 6: Window height and saving

**Files:** `core/src/common/audio_window.rs` and its tests; create `core/src/transcript/save.rs` with tests; `shared/theme/theme.toml` and `core/src/theme/tests.rs`

**Interfaces produced:**

```rust
// common/audio_window.rs; file `audio-panel-height` beside `audio-width`
pub fn load_panel_height(dir: &Path, min: u32) -> Option<u32>;
pub fn save_panel_height(dir: &Path, height: u32) -> Result<()>;
pub fn fit_panel_height(remembered: Option<u32>, default: u32, min: u32, max: Option<u32>) -> u32;

// transcript/save.rs
pub enum Format { Txt, Srt }
pub fn format_of(path: &Path) -> Format;                       // `.srt` in any case, else Txt
pub fn suggested_name(media: &Path, format: Format) -> String; // "Interview.txt"
pub fn save(path: &Path, lines: &[Line], translations: bool) -> std::io::Result<()>;
```

- Theme: `audio_panel_default_h = 320`, `audio_panel_min_h = 160`.

- [x] Tests: `the_panel_height_is_remembered`, `the_panel_never_exceeds_the_screen`, `the_extension_picks_the_format`, `a_failed_save_leaves_the_old_file`
- [x] Implement with `write_atomic`, pass, update the cards `audio-mode`, `theme` and `transcript`, and commit `Transcript: height of the panel and saved files`

### Task 7: Panel model

**Files:** create `core/src/panels/transcript.rs` and `core/src/panels/transcript/tests.rs`; modify `core/src/panels.rs`

**Interfaces produced:**

```rust
pub enum Part { Language, Start, Stop, Translate, StopTranslation, ShowTranslations, Copy, Save, Line(usize) }
pub enum Outcome { None, Do(Part), Seek(f64), Close }
pub struct View<'a> { pub status: Status, pub translation: Translation, pub lines: &'a [Line], pub current: Option<usize>,
    pub translations: bool, pub can_save: bool }
impl TranscriptPanel {
    pub fn new(width: f32, height: f32) -> Self;
    /// `measure(text, width)` gives the height of wrapped text; asked once per text and width.
    pub fn update(&mut self, view: View<'_>, now: Instant, measure: &mut dyn FnMut(&str, f32) -> f32);
    pub fn set_size(&mut self, width: f32, height: f32, measure: &mut dyn FnMut(&str, f32) -> f32);
    pub fn visible_lines(&self) -> Range<usize>;
    pub fn line_rect(&self, index: usize) -> Rect;
    pub fn part_rect(&self, part: Part) -> Option<Rect>;
    pub fn hit(&self, x: f32, y: f32) -> Option<Part>;
    pub fn click(&mut self, part: Part) -> Outcome;
    pub fn key(&mut self, key: PanelKey) -> Outcome;
    pub fn scroll_by(&mut self, delta: f32, now: Instant);
    pub fn tick(&mut self, now: Instant) -> bool;       // following resumed: draw again
}
```

- Follows `panels/playlist.rs` for focus and keys, `panels/scroll.rs` for the thumb and limits, `NoteHeights` in `panels/settings.rs` for the height cache.
- Following stops when the user scrolls, and resumes on a click on a line or 5 seconds after the last scroll.
- While following is off, a change in the lines keeps the first visible line where it is, matched by its start time.
- Escape gives `Close`; Enter on a line gives `Seek` to its start.

- [x] Layout tests: `rows_have_the_height_of_their_text`, `a_translation_makes_its_row_taller`, `the_footer_fits_at_the_minimum_width` (432), `a_very_long_word_stays_inside`
- [x] Behaviour tests: `a_click_seeks_to_the_start_of_the_line`, `the_current_line_is_kept_in_view`, `scrolling_pauses_following_for_five_seconds`, `redone_lines_do_not_move_what_is_read`, `keys_reach_every_button_and_line`
- [x] Test `ten_thousand_lines_are_measured_once`: 10,000 lines, 100 updates of the current line, `measure` called at most once per text
- [x] Implement, pass, add the file to the card `features/transcript`, and commit `Transcript: the model of the panel`

### Task 8: Button, menu and words

**Files:** `core/src/controls/layout.rs` and the bar facts beside it; `core/src/menu/{model,build,rules,speech}.rs`; `core/src/common/messages.rs`; `shared/i18n/*.toml` (10 languages); an icon next to those of the bar

**Interfaces produced:** `WidgetId::Transcript`; `menu::Action::ToggleTranscript`; the menu facts gain `transcript_open: bool`

- `BarMode::Compact` shows `Transcript` after `Total`, before `Cast`. In the compact bar it is the first to leave, so `leaving_order` needs its own arm for `Compact`.
- The context menu shows a checked entry "Transcript" when `profile.transcript` is true, and no entry otherwise.
- "Spoken language" is chosen from the panel with the list the subtitle menu uses, and sets the same `speech_language`.

English text:

| Id | Text |
|---|---|
| `transcript` | Transcript |
| `transcript_start` | Transcribe |
| `transcript_continue` | Continue |
| `transcript_retry` | Try again |
| `transcript_stop` | Stop |
| `transcript_empty` | Get the text of this audio. Everything stays on this PC. |
| `transcript_preparing` | Preparing… |
| `transcript_downloading` | Downloading {percent}% |
| `transcript_working` | Transcribing {percent}% |
| `transcript_stopped` | Stopped at {percent}% |
| `transcript_no_speech` | No speech found |
| `transcript_not_local` | Only files on this PC can be transcribed |
| `transcript_unavailable` | This file cannot be transcribed |
| `transcript_casting` | Not available while playing on the TV |
| `transcript_translate` | Translate into {language} |
| `transcript_translating` | Translating {percent}% |
| `transcript_translation_show` | Show translation |
| `transcript_same_language` | Already in {language} |
| `transcript_copied` | Text copied |
| `transcript_save` | Save… |
| `transcript_saved` | Text saved |
| `transcript_save_failed` | Could not save the text |
| `transcript_failed` | Could not transcribe the audio |
| `transcript_confirm_download` | To transcribe audio, Lanterna downloads on this PC:\n{items}\nTotal {total} MB, saved in\n{folder}\nThe audio never leaves this PC. |
| `transcript_confirm_translation` | To translate the text on this PC, Lanterna downloads:\n{items}\nTotal {total} MB, saved in\n{folder}\nThe text never leaves this PC. |
| `setting_speech_model` (changed) | Speech recognition model |

- Copy uses `statistics_copy` and `statistics_copy_failed`. Failures with a known reason use the `speech_error_*` and `translation_error_*` texts that do not mention subtitles.
- Italian for the two that matter most: `transcript_confirm_download` starts "Per trascrivere l'audio, Lanterna scarica su questo PC:", and `setting_speech_model` is "Modello di riconoscimento vocale".

- [x] Tests: `the_transcript_button_is_first_to_leave_the_compact_bar`, `a_video_bar_has_no_transcript_button`, `the_menu_offers_the_transcript_for_audio_only`
- [x] Implement the button, the menu entry and the English and Italian texts
- [x] Write the other 8 languages, with `{…}` and `\n` left as they are: by the main model, as the owner allowed on 2026-12-24 while Codex had no quota
- [x] Run the i18n checks: `cargo build -p lanterna` and `python macos/tools/test_gen_strings.py`
- [x] Update the cards `controls-bottom-bar`, `menus`, `i18n`, and commit `Transcript: button, menu entry and words`

## Phase 4: Windows

### Task 9: A window that grows downward

**Files:** `windows/src/audio_mode/{frame,layout,mode,ui_audio}.rs`, `windows/src/window/wndproc.rs`, the save of the width in `geometry.rs` and `lifecycle.rs`

**Interfaces produced:** `WindowState.panel_height: Option<u32>` (open when `Some`); `audio_outer_size(dpi: u32, width: u32, panel: Option<u32>) -> (i32, i32)`

- Uses `content_height` and `place` of Task 14 (done before Task 6), as Tasks 11 and 12 do.
- With the panel open: the bottom edge and corners resize, the height goes from 160 + 160 up to the work area. Closed: exactly as today.
- The cover, title and bar keep their place in the top 160.
- The panel is closed when the app starts, stays open from one audio file to the next, and closes when a video opens. The same holds in Tasks 11 and 12.
- Full screen hides the panel; leaving it brings the panel back.

- [x] Tests in `audio_mode`: `the_closed_window_is_as_tall_as_before`, `an_open_panel_adds_its_height` at 96, 144 and 192 dpi, `the_window_moves_up_near_the_lower_edge`
- [x] Implement, pass `cargo test -p lanterna audio_mode`
- [x] Try it: open and close near the lower edge, drag the edge, restart, full screen and back, then a video: the panel is closed afterwards
- [x] Update the card `audio-mode` and commit `Windows: the audio window can grow for a panel`

### Task 10: Panel, dialog and accessibility

**Files:** create `windows/src/transcript.rs`, `windows/src/transcript/{ui,draw,save}.rs`, `windows/src/a11y/bridge/transcript.rs`; modify `windows/src/speech/speech_ui.rs`, `windows/src/platform/picker.rs`, `windows/src/controls/bottom_bar.rs`, `windows/src/input/pointer.rs`, `windows/src/menus/menu_ui.rs`, `windows/src/a11y/uia.rs`, `windows/src/dialogs/confirm/show.rs`

**Interfaces produced:** `picker::save_file(owner: HWND, suggested: &str, filters: &[(&str, &str)]) -> Option<PathBuf>` (`IFileSaveDialog`, asks before overwriting)

- The panel is part of the audio window, not an `OverlayKind`: the playlist and the settings still open over it.
- One `Runner`, that of the subtitle `Driver`. On a load the subtitle controller is told first, then the transcript. Events go by `transcript::owner`.
- The next file waits while either feature `asks()`.
- Seek goes through `App::seek_to`, so it also works while casting. Copy uses `clipboard::write`.
- Reads that Task 5 asks for run on the runner's threads, and saving on a thread of its own.

- [x] Drawing tests in the style of `windows/src/draw/tests.rs`: `the_transcript_fits_and_hits_lines_at_two_hundred_percent_scale`, `the_playlist_opens_over_the_transcript`
- [x] Implement the glue, the drawing, the input and the dialog
- [x] Accessibility: every line and button has a name and a role, the current line is marked as selected, the status is announced when it changes
- [x] Try it with the files in `samples/audio/transcript` (not versioned; `SOURCES.md` says what each is for), then go through the whole folder with the panel open. `instrumental.ogg` must end with "No speech found"
- [x] Transcribe the files in `samples/audio/transcript/formats`: the text of every format is close to that of the others (WMA is the worst), and a click on a line lands on its words, in the variable bitrate MP3 too
- [ ] Try the first use with an empty models folder: the notice shows names, sizes and folder; No downloads nothing; Yes downloads, and a film then asks for nothing (done: the notice and No; open: Yes, the real downloads)
- [ ] Try a film: generate, translate, automatic translation and the copy next to the video work as before (done: generate, translate, copy next to the video; open: automatic translation on the next film)
- [x] Create or extend the cards (`features/transcript`, `speech-ui-windows`, `dialogs`, `accessibility`) and commit `Windows: the transcript of an audio file`

## Phase 5: Linux and macOS

Neither can be built on the owner's Windows PC: CI compiles and tests them, and a person checks them on a real machine.

### Task 11: Linux

**Files:** create `linux/src/transcript.rs`, `linux/src/transcript/{ui,draw,save}.rs`; modify `linux/src/audio_mode.rs`, `linux/src/audio_mode/ui.rs`, `linux/src/speech/speech_ui.rs`, `linux/src/dialogs/open.rs`, `linux/src/controls/{model,activate}.rs`, `linux/src/a11y/spec.rs`, the action route of the menus

- `settle_audio` asks for the open height; `hold_audio_size` holds the height only while the panel is closed. When the compositor gives less, the panel uses what it gets.
- `gtk::FileDialog::save`, with the filters of `dialogs/open.rs`.
- Same rules of ownership and order as Task 10.

- [x] Tests in `audio_mode/tests.rs`: `the_closed_window_keeps_its_height`, `an_open_panel_asks_for_its_height`, `a_smaller_window_shrinks_the_panel`
- [x] Implement, update the cards (`audio-mode`, `speech-ui-linux`, `features/transcript`), and commit `Linux: the transcript of an audio file`
- [ ] CI passes; run the checks of Task 10 on a Linux machine, on Wayland too (done: CI, most checks on Wayland; open: the lines left in `docs/user-checks.md`)

### Task 12: macOS

**Files:** create `macos/ffi/src/transcript.rs`, `macos/ffi/src/transcript/tests.rs`, `macos/Sources/Lanterna/transcript/{TranscriptView,TranscriptController}.swift`, `macos/Tests/LanternaTests/transcript/TranscriptTests.swift`; modify `macos/ffi/src/{speech_ctl,bar,menu,audio_width}.rs`, `macos/Sources/Lanterna/audio_mode/{AudioGeometry,PlayerWindow+Audio}.swift`, `BottomBarView.swift`, `MainMenu+Actions.swift`

- The bridge exposes the core panel model. No Swift copy of its rules.
- `contentMaxSize.height` follows the open panel; `AudioGeometry.frame` keeps the window on the screen.
- `NSSavePanel` with the two types.
- Same rules of ownership and order as Task 10.

- [x] Bridge tests: `the_transcript_reaches_swift`, `events_reach_their_owner`; Swift tests: `testClosedWindowKeepsItsHeight`, `testOpenPanelStaysOnScreen`
- [x] Implement, update the cards (`audio-mode`, `speech-ui-macos`, `features/transcript`), and commit `macOS: the transcript of an audio file`
- [ ] CI passes; run the checks of Task 10 on a Mac (done: CI, most checks; open: the lines left in `docs/user-checks.md`)

## Phase 6: Closing

### Task 13: Documents and last checks

- [x] `docs/agent/domain/parity-matrix.md`: the transcript, with the one difference (on Wayland the compositor decides position and height)
- [x] `docs/core-spec.md`, the three app specs and `docs/user-checks.md`: rules and human checks of the transcript
- [x] `README.md` and the release notes of the version that ships it
- [x] `python tools/agent_docs.py check --uncovered core windows macos linux shared libmpv site video tools .github` passes
- [x] The whole test set of CI passes on the three systems
- [x] The pull requests of the phases are merged into the development branch; tell the owner what still needs a check on a Mac and on a Linux machine
