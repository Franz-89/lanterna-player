---
type: Agent Card
title: Transcript of an audio file
description: The phrases of an audio file with their translation - pairing recognized and translated lines, the phrase at a position, the text to copy or save as plain text or SRT, and the saved file.
tags: [speech, transcript, audio, srt]
status: active
source_kind: agent-written
timestamp: 2026-12-24T19:57:46+01:00
covers: [core/src/transcript/**]
src_hash: b86a6cebe650
---
PURPOSE: the text of an audio file (interview, podcast, voice memo) with its translation, to read while listening, copy and save; over the recognition and translation of `core/src/speech`, the same for the three apps.
ENTRY: core/src/transcript/lines.rs (`Line`, `join`, `line_at`, `to_txt`, `to_srt`); core/src/transcript/save.rs (`Format`, `format_of`, `suggested_name`, `save`)
FLOW:
1. recognized and translated `Cue`s (e.g. from `SpeechEvent::Cues`, features/speech-generation) → `join` → `Line`s → `line_at` for the current phrase, `to_txt` / `to_srt` for copy and save
2. save: the app offers `suggested_name(media, format)` → `save(path, lines, translations)` writes what `format_of(path)` says
RULES:
- `join` takes both lists ordered by start, in linear time: a translation belongs to the line with the same start and end within 1 ms, and is used once. Empty or equal to the original once trimmed ⇒ none (what could not be translated is saved as heard).
- `line_at`: the last line that has started, also in the silence after it; `None` before the first.
- Text is written as heard, leading dashes included; a line break inside a phrase becomes a space, so a phrase stays one line per language.
- `to_txt`: no times, `\n` line ends, final newline when not empty; with translations, each under its phrase and an empty line between phrases.
- `to_srt`: `speech::srt::write`; the translation is a second line of the same cue. An empty phrase or translation is left out, so a cue is not ended early.
- `format_of`: `.srt` in any case is SRT, everything else plain text.
- `suggested_name`: the media name without its last extension, made valid on every platform (`media::formats::file_name_base`), a `_` before a Windows device name, at most 200 bytes before the extension; `Lanterna` when the path gives no name.
- `save`: UTF-8 without BOM through `write_atomic`: a failed write leaves the old file and no temporary one. A read-only file is refused on Windows; elsewhere the folder's permissions decide.
- `speech` never imports `transcript` (`speech/tests.rs`).
CHANGE: verify with `cargo test -p lanterna-core --lib transcript`
SEE: features/speech-generation, features/speech-translation
