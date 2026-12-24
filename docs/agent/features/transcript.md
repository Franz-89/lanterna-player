---
type: Agent Card
title: Transcript of an audio file
description: The phrases of an audio file with their translation - pairing recognized and translated lines, the text to copy or save, and the model of the panel that shows them under the audio player.
tags: [speech, transcript, audio, srt]
status: active
source_kind: agent-written
timestamp: 2026-12-24T20:16:09+01:00
covers: [core/src/transcript/**, core/src/panels/transcript.rs, core/src/panels/transcript/**]
src_hash: 91346c8dc41c
---
PURPOSE: the text of an audio file (interview, podcast, voice memo) with its translation, to read while listening, copy and save; over the recognition and translation of `core/src/speech`, the same for the three apps.
ENTRY: core/src/transcript/lines.rs (`Line`, `join`, `line_at`, `to_txt`, `to_srt`), core/src/panels/transcript.rs (`TranscriptPanel`, `View`, `Part`, `Outcome`, `PanelKey`, `Message`, `Label`, `Notice`)
FLOW:
1. recognized and translated `Cue`s (e.g. from `SpeechEvent::Cues`, features/speech-generation) → `join` → `Line`s → `line_at` for the current phrase, `to_txt` / `to_srt` for copy and save
2. `View` (controller state + lines) → `TranscriptPanel::update` → the app paints `buttons`, `message`, `visible_lines`, `thumb`; pointer and keys → `hit` / `click` / `key` / `scroll_by` → `Outcome`; `tick` while `needs_tick`; Copy / Save result → `show_notice`; another file → `new_file`
CONTRACT: the app measures wrapped text (`measure(text, width)`) and words the ids of `label` and `Message`; `Failed` and `TranslationFailed` are worded as for film subtitles. `{language}` of Translate and `{percent}` (of `Label` and `Message`) are filled by the app; `StopTranslation` reads `menu_translate_stop` while the transcription has its own Stop; the Language button shows the chosen language, its id being the accessible name. Panel coordinates, list on top, footer at the bottom.
RULES:
- `join` takes both lists ordered by start, in linear time: a translation belongs to the line with the same start and end within 1 ms, and is used once. Empty or equal to the original once trimmed ⇒ none (what could not be translated is saved as heard).
- `line_at`: the last line that has started, also in the silence after it; `None` before the first.
- Text is written as heard, leading dashes included; a line break inside a phrase becomes a space, so a phrase stays one line per language.
- `to_txt`: no times, `\n` line ends, final newline when not empty; with translations, each under its phrase and an empty line between phrases.
- `to_srt`: `speech::srt::write`; the translation is a second line of the same cue. An empty phrase or translation is left out, so a cue is not ended early.
- `speech` never imports `transcript` (`speech/tests.rs`).
- Panel parts by state (`panels/transcript/footer.rs`, table test `tests/states.rs`): a button that cannot be used is absent; only Translate (audio already in the language) and Save (`!can_save`) stay, disabled. Status row: message, second translation button, Language + Start / Stop, a failure beside two buttons on a row above them; tool row: Translate | StopTranslation | ShowTranslations, Copy, Save.
- Notice: takes the message's place for `Severity::Info` / `Error` hold, a newer one replaces it; it does not outlive the panel or `new_file`.
- Following: the playing line is brought into view when it or its place changes. A scroll by hand, or the keys moving to another line, stops it until a click on a line or `RESUME_AFTER` (5 s).
- Changed lines keep the first visible one in place, matched by the closest start; only changed and added lines are copied and measured (`rows.rs`, counted by `touched` in tests). Heights kept by text while the width stays; `forget_heights` after a change of font or scale.
- Nothing per frame walks all lines (`visible_lines`, `hit`: binary search); `update` compares the lines once to find the first change.
CHANGE: verify with `cargo test -p lanterna-core --lib transcript`; new panel state → `footer.rs` and `tests/states.rs`
SEE: features/speech-generation, features/speech-translation, features/panel-models
