---
type: Agent Card
title: Transcript panel on Windows
description: The Win32 side of the transcript of an audio file - the window that drives the shared controller, the panel drawn under the compact player, its pointer, keys, timers, clipboard and save dialog.
tags: [speech, transcript, windows, panel, audio]
status: active
source_kind: agent-written
timestamp: 2026-12-25T08:09:53+01:00
covers: [windows/src/transcript.rs, windows/src/transcript/**]
src_hash: 2a6bdbc34d5b
---
PURPOSE: show and drive the transcript (features/transcript) on Windows, under the compact audio player (features/audio-mode).
ENTRY: `windows/src/transcript.rs` (`TranscriptUi`: the core `Controller`; `impl App`: `transcript_loaded/closed/state/event/surroundings`, `transcript_do`, `transcript_refresh`, `transcript_changed`, `transcript_outcome`)
- panel: `transcript/ui.rs` (`TranscriptView`: core `TranscriptPanel` with the fonts that measure it, held by `Ui::transcript`; area, client ↔ panel coordinates, filled words), `transcript/draw.rs` (`draw`), `draw/scene.rs` `Scene::transcript`
- input: `transcript/input.rs` (hover and tooltips, press, wheel, keys, Tab in and out, the two timers); called from `input/pointer.rs`, `input/keyboard.rs`, `window/wndproc.rs`
- out: `transcript/save.rs` (clipboard, thread `lanterna-transcript-save` with `dialogs::picker::save_file`, `CoreEvent::TranscriptSaved`)
FLOW:
1. `speech/speech_ui.rs` routes what both features hear: events by `transcript::controller::owner`, loads (the feature whose runs stop is told first, one file number for both), surroundings, playback reports, shutdown.
2. Runs go to the one `Runner` of `SpeechUi` with `transcript::caller()`; questions are shown by the thread of the run (features/speech-ui-windows).
3. `Ui::set_audio_panel` creates and drops the view; `Ui::layout` gives it the size (every height measured again for a new width), a language or scale change new fonts. A view made by `App::sync_layout` (the UI layer was rebuilt) is refreshed there.
4. `Changed` → `transcript_refresh` → `update` → `transcript_changed`: announce, tree events, timer, tooltip, draw. The position comes with the player's reports and, while casting, from `cast_ui::carry_out`.
CONTRACT: the runner keeps one run of a kind: `busy` of the transcript is `models_in_use` of the subtitles, their `deleting` is `models_deleting` here, each told after the other's actions.
RULES:
- The heights the model has are measured with the format the text is drawn with (`TranscriptView::text`).
- The panel has the keys only while it shows its focus ring (`transcript_has_keys`): after a click, space and the arrows are the player's. Tab goes from the bar into the panel and out of it at its ends (`tab_leaves`); Left and Right always seek.
- The wheel over the panel scrolls it and leaves the volume alone; a press on it neither moves the window nor fills the screen.
- Nothing runs while the panel is still: `TIMER_TRANSCRIPT` only while the model `needs_tick`; the layer is painted only when the view is dirty.
- Every button has its whole words as tooltip and accessible name; the message too when it is cut.
- The Language button says "Spoken language: value" where it fits, else the value (`drawn_text`). Off while a TV plays, it says `transcript_casting`, like Translate.
- Language and "Translate…" open core's menus at their button (`request_panel_menu`, `MenuKind::SpokenLanguage` / `TranscriptLanguage`); another file or none closes them (`close_panel_menu`). No menu button of the app tells UI Automation that it opens a menu.
- `KeepTranscriptLanguage` is written into the settings before the other actions of its list are carried out.
- Every call that can move the list goes through `TranscriptView::measured`.
- `Action::Announce` is only said to a screen reader.
- A line's focus ring lies inside its row (`line_ring`): the list is cut at the rows.
- The message has a tooltip only when it is cut (`message_tooltip`).
- The save dialog opens in the folder of the audio file.
- UI Automation finds and invokes nothing of the panel under a side panel (Settings, the playlist, the file conversion).
- A file is told again for a late length only with the load number the controller counts by (`shell::Loads`): while another opens, not at all. Load counting, news, the kept language and announcements are core `transcript::shell`.
- A failure is said as `transcript_failed` and the reason in the words of the subtitles, none for an unknown one.
GOTCHAS:
- The save dialog blocks its thread, so the text to write is taken before it opens. With the panel closed meanwhile, the result shows as a pill over the player, with the severity of `Notice::severity` (a failure is an error).
CHANGE: what happens when → core `transcript/controller`; what the panel shows → core `panels/transcript`; drawing → `transcript/draw.rs`. Verify: `cargo test -p lanterna transcript`; pictures with `LANTERNA_TRANSCRIPT_SHOTS=<folder> cargo test -p lanterna the_transcript_looks_right -- --ignored`; the time of a resize with `cargo test --release -p lanterna resizing_the_transcript -- --ignored --nocapture`.
SEE: features/transcript, features/speech-ui-windows, features/audio-mode, features/accessibility, features/dialogs, features/menus
