---
type: Agent Card
title: Transcript of an audio file
description: The text of an audio file with its translation - the state machine every app drives (lookup, recognition, translation, what is drawn), pairing recognized and translated lines, the phrase at a position, the text to copy or save as plain text or SRT, the saved file, and the model of the panel that shows it under the audio player.
tags: [speech, transcript, audio, srt, state-machine, panel]
status: active
source_kind: agent-written
timestamp: 2026-12-24T21:55:29+01:00
covers: [core/src/transcript/**, core/src/panels/transcript.rs, core/src/panels/transcript/**]
src_hash: d919b067c9b7
---
PURPOSE: the text of an audio file (interview, podcast, voice memo) with its translation, to read while listening, copy and save; over the recognition and translation of `core/src/speech`, the same for the three apps.
ENTRY: core/src/transcript/controller.rs (`Controller::on`, the entry, the recognition, `status`, `lines`, `current`, `can_save`, `busy`, `asks`), controller/types.rs (`Input`, `Action`, `Media`, `Status`, `Unavailable`, `Translation`, `FIRST_SESSION`, `Owner`, `owner`)
- translation: controller/translation.rs (`translation`, `translate`, `look_up_translation`, `text_grew` over `speech::follow::Follow`, `translate_event`)
- what the runs are asked with: transcript/mod.rs `caller` (the words of the download questions, "lines of a transcript" for the prompt, nothing saved on completion)
- phrases: core/src/transcript/lines.rs (`Line`, `join`, `line_at`, `to_txt`, `to_srt`)
- saving: core/src/transcript/save.rs (`Format`, `format_of`, `suggested_name`, `save`)
- panel: core/src/panels/transcript.rs (`TranscriptPanel`, `View`, `Part`, `Outcome`, `PanelKey`, `Message`, `Label`, `Notice`, `View::of`)
FLOW:
1. The app reports `Input::Surroundings` (settings, interface language, casting, `models_deleting`) when they change, the file (`Opening`, `Loaded`, `OpenRefused`, `Closed` with the number of `events::file_changed`), the audio stream, the position, the buttons and the events that `owner` gives to the transcript. There is no driver: the app carries `Recognise`, `Translate`, the stops, the lookups and `ReadCues` out with `speech::runner::Runner`, keeps `KeepTurboSpeed` and `KeepCpuCheck` in the settings, says `ModelsBusy` with the words of the subtitles' `Notice::ModelsBusy`, and draws the read-only answers again on `Changed`.
2. A readable file (audio, local, with a stream and a known length) is looked up (`LookUp`); a saved text is read (`ReadCues` → `SpeechEvent::Cues`) → `join` → `Line`s; with a text, a saved translation is looked up (`LookUpTranslation`).
3. `Start` asks for a recognition (lines of at most 400 characters); each `Track` of the run is read again. `Translate` translates the entry of the text into the language of the film subtitles, also while the recognition runs; `can_translate` says whether the button would do anything.
4. Save: the app offers `suggested_name(media, format)` → `save(path, lines, translations)` writes what `format_of(path)` says.
5. `View::of(&Controller)` → `TranscriptPanel::update` → the app paints `buttons`, `message`, `visible_lines`, `thumb`; pointer and keys → `hit` / `click` / `key` / `scroll_by` → `Outcome`; `tick` while `needs_tick`; Copy / Save result → `show_notice`; another file → `new_file`
CONTRACT: the app measures wrapped text (`measure(text, width)`) and words the ids of `label` and `Message`; `Failed` and `TranslationFailed` are worded as for film subtitles. `{language}` of Translate and `{percent}` (of `Label` and `Message`) are filled by the app; `StopTranslation` reads `menu_translate_stop` while the transcription has its own Stop; the Language button shows the chosen language, its id being the accessible name. Panel coordinates, list on top, footer at the bottom.
RULES:
- Nothing starts by itself: no recognition, translation or download without `Start` or `Translate`; the settings that automate subtitles count for nothing. The one restart is of a translation the user asked for (`Follow`): one that ended `UpTo` goes on when its text grows, and once more when the recognition ends with the whole text done; one dropped because the language heard turned out to be its target comes back when the language changes. `StopTranslation`, a cast, another file, stream, spoken language or target end the wait; `Stop` ends only the wait for another language. While it cannot start (a deletion) it waits for the next text. A restart leaves hidden translations hidden.
- Entry = the text of one audio stream in one spoken language. Another file, stream or language stops the runs, drops the lines and looks up again. `AudioStream(None)` (no stream of the file) leaves the last one. `Loaded` again with the same number and path only updates what is known (a length that came later; a known one stays). `Opening` alone changes nothing on screen; `OpenRefused` asks the lost lookup again, and with `loading` (yet another file on its way) still nothing starts.
- Once a run has said what is saved, a lookup answer that comes later counts for nothing.
- Another target language stops the translation and drops it; the text stays.
- `status`: unreadable (`NotLocal`, `NoAudio` also for a file without transcript, `UnknownLength`) → `Working` → `Reading` (a saved text whose lines are not here yet) → `Ready` or `NoSpeech` when the whole file is done → `Unavailable(Casting | NoEngine)` → `Failed` → `Stopped { percent }` → `Empty`. The percent of a download never counts as text done.
- A saved text whose reads are all answered with no line counts as nothing saved, once no recognition runs: `Empty` (`Failed` after a failed run), and `Start` does the work. The run opens the cache itself: it reads the entry if it can, else starts it over. The same for a saved translation once no translation runs: it is dropped (not looked for again) and `Translate` is offered.
- A cast stops both runs when it begins; the lines stay and nothing comes back by itself.
- `translation`: `Working` (a run) → `SameLanguage` (fixed or heard) → `Working` in `TPhase::Waiting` with the percent reached (a `Follow` while a recognition runs; `StopTranslation` ends it and `can_translate` is false) → `Ready` (the run or the saved entry is complete) → `Failed` → `Partial` (there is translated text) → `None`. `Translate` goes on from a partial entry. A language heard during a run that turns out to be its target stops it and drops the translation (see the `Follow` above).
- `busy`: a translation run in any phase (also waiting for text: it goes on by itself; a `Follow` without a run does not count), or a recognition that uses the models (`speech::run::models_busy`); `asks` is any open question of a run.
- While the models are deleted (`models_deleting`, the subtitles' `deleting`) nothing starts.
- Sessions and request numbers count from `FIRST_SESSION`, so they never meet those of the subtitles; `owner` gives `Both` for an event without a session. A read older than the lines held, one for a dropped entry and one that found nothing change nothing.
- `current` is a binary search, asked at each frame; `Input::Playback` says `Changed` only when it moves.
- `join` takes both lists ordered by start, in linear time: a translation belongs to the line with the same start and end within 1 ms, and is used once. Empty or equal to the original once trimmed ⇒ none (what could not be translated is saved as heard).
- `line_at`: the last line that has started, also in the silence after it; `None` before the first.
- Text is written as heard, leading dashes included; a line break inside a phrase becomes a space, so a phrase stays one line per language.
- `to_txt`: no times, `\n` line ends, final newline when not empty; with translations, each under its phrase and an empty line between phrases.
- `to_srt`: `speech::srt::write`; the translation is a second line of the same cue. An empty phrase or translation is left out, so a cue is not ended early.
- `format_of`: `.srt` in any case is SRT, everything else plain text.
- `suggested_name`: the media name without its last extension, made valid on every platform (`media::formats::file_name_base`), a `_` before a Windows device name, at most 200 bytes before the extension; `Lanterna` when the path gives no name.
- `save`: UTF-8 without BOM through `write_atomic`: a failed write leaves the old file and no temporary one. A read-only file is refused on Windows; elsewhere the folder's permissions decide.
- `speech` never imports `transcript` (`speech/tests.rs`).
- Panel parts by state (`panels/transcript/footer.rs`, table test `tests/states.rs`): a button that cannot be used is absent; only Translate (audio already in the language, or `!can_translate`: casting, a file being opened) and Save (`!can_save`) stay, disabled. Status row: message, second translation button, Language + Start / Stop, a failure beside two buttons on a row above them; the message is the transcription's, but a translation at work or failed is said over `NoEngine`, and `Ready` with no lines yet says `transcript_preparing`, so the panel is never blank; tool row: Translate | StopTranslation | ShowTranslations, Copy, Save.
- Notice: takes the message's place for `Severity::Info` / `Error` hold, a newer one replaces it; it does not outlive the panel or `new_file`, and a new `Failed` / `TranslationFailed` of the state clears it, so it is announced.
- Following: the playing line is brought into view when it or its place changes. A scroll by hand, or the keys moving to another line, stops it until a click on a line or `RESUME_AFTER` (5 s).
- Changed lines keep the first visible one in place, matched by the closest start; only changed and added lines are copied and measured (`rows.rs`, counted by `touched` in tests). Heights kept by text while the width stays; `forget_heights` after a change of font or scale.
- Nothing per frame walks all lines (`visible_lines`, `hit`: binary search); `update` compares the lines once to find the first change.
GOTCHAS:
- The runner is shared with the subtitles and keeps one run of a kind: a processor check from the settings ends a transcript translation (and the other way round), which reports `Finished` as cancelled. When a file replaces one of the other feature, the app tells the feature that stops its runs before the one that may start some.
- Wiring of the two machines: after carrying out the transcript's actions, and before the next event, the app reports the new `busy()` to the subtitles as `Surroundings::models_in_use`, so that no run of theirs started by itself takes the place of one of the transcript; after carrying out the subtitles' actions it reports their `deleting()` here.
- `controller/tests/random.rs` plays random orders from fixed seeds and checks what must always hold (never two runs of a kind, no run that was not asked for, `busy` as asked for, a whole text stays whole, no lines of another file, language or stream). A new input or action belongs in it.
CHANGE: a new rule → `controller.rs` or `controller/translation.rs` with a test that replays the order of events (`controller/tests*`); a new effect → `Action` and all three apps; a new panel state → `panels/transcript/footer.rs` and `tests/states.rs`. Verify: `cargo test -p lanterna-core --lib transcript`
SEE: features/speech-generation, features/speech-translation, features/speech-controller, features/panel-models
