---
type: Agent Card
title: Transcript panel on macOS
description: The Mac side of the transcript of an audio file - the bridge that holds the panel model and feeds the shared controller, and the AppKit view under the compact player with its pointer, keys, menus, clipboard and save panel.
tags: [speech, transcript, macos, panel, audio, uniffi]
status: active
source_kind: agent-written
timestamp: 2026-12-26T11:20:35+01:00
covers: [macos/ffi/src/transcript.rs, macos/ffi/src/transcript/**, macos/Sources/Lanterna/transcript/**, macos/Tests/LanternaTests/transcript/**]
src_hash: 70a0b2d62572
---
PURPOSE: show and drive the transcript (features/transcript) on macOS, under the compact audio player (features/audio-mode).
ENTRY: `macos/ffi/src/transcript.rs` (`Transcription`: the core `Controller` with the rules of core `transcript::shell`; `Panel`: core `TranscriptPanel`; `SpeechController::transcript_*`; records `TranscriptSnapshot`, `TranscriptCommand`; callback `TextMeasurer`)
- `transcript/TranscriptController.swift` (`TranscriptController`, held by `ControlsController.transcript`: refresh, timer, tooltips, menus, clipboard, save panel), `TranscriptView.swift` (paints the snapshot, pointer, wheel, accessibility), `TranscriptWords.swift` (words, fonts, `TranscriptMeasurer`)
- glue: `controls/ControlsController+Transcript.swift` (open, close, keys before the player's, cast position), `ControlsView.setAudioPanel`, `audio_mode/PlayerWindow+Audio.swift` `setAudioPanel(open:)`
FLOW:
1. The one `SpeechController` feeds both features (features/speech-ui-macos): loads, events by `transcript::controller::owner`, surroundings, playback reports, shutdown. The feature whose runs stop is told of a new file first.
2. `SpeechHost.transcriptChanged(anotherFile:)` → `TranscriptController.changed` → `transcriptRefresh(measurer)` → snapshot → `TranscriptView.show`. The panel model never leaves Rust: Swift takes a copy of what is on screen.
3. Bar button or menu → `PlayerWindow.setAudioPanel` → `ControlsController.audioPanelChanged` → `ControlsView.setAudioPanel` (player on top, panel below) and `transcriptOpen` / `transcriptClose`.
4. Pointer and keys → `transcriptPress` / `Release` / `Click` / `Key` → `TranscriptCommand` (seek, close, a language menu at its button, the text to copy, save), carried out in Swift.
DATA: `transcript_language` in the settings, written as soon as the controller says `KeepTranscriptLanguage`; the panel height is the window's (features/audio-mode).
CONTRACT: every call that can move the list takes a `TextMeasurer`; it is called while the panel is locked, so it measures and calls nothing back. Lock order: panel, then state.
RULES:
- The heights the model has are measured with the font the text is drawn with (`TranscriptWords.height`).
- The panel has the keys only while it shows its focus ring; a press anywhere, on the panel or off it, takes them away. Tab goes from the bar into the panel after its last stop (before its first going backwards) and out of it at its ends; Left and Right seek.
- The countdown of the next episode has Esc and Return before the panel (`ControlsController.handle`), as on Windows and Linux.
- A press on the panel neither drags the window nor fills the screen, and the wheel over it leaves the volume alone.
- Under Settings or the gear the wheel over the panel does nothing, as on Windows and Linux.
- The panel takes the pointer while the bar is hidden, and dims with the player under a side panel (Settings, the file conversion); Settings and the gear keep the keys and the screen reader's press, and nothing lights up under them (`coverChanged`).
- Accessibility elements are kept by part (`TranscriptElement`) so VoiceOver keeps its place; its focus request goes to `transcriptFocus`, which scrolls the list and so brings further lines into the tree.
- An `NSAccessibilityElement` made in code is disabled until `setAccessibilityEnabled(true)`: without it VoiceOver calls every line dimmed. The title and artist of `AudioView` do the same.
- The tick timer runs only while the snapshot says `tickAfter`.
- Every button has its whole words as tooltip and accessible name; the message has a tooltip only when it is cut; the words under a resting pointer follow the button or message.
- Another file closes the panel's menu. A save keeps what the panel had when Save was pressed; with the panel closed meanwhile the outcome shows over the player, a failure as an error.
- The save panel opens in the folder of the audio file, with a pop-up for plain text or SRT, and is not modal.
GOTCHAS:
- `TranscriptKey` and `TranscriptCommand` mirror the core: Swift has no rules of its own for them.
- Lines of the snapshot are only those near the view; accessibility lists these (the core's described lines).
CHANGE: what happens when → core `transcript/controller`; what the panel shows → core `panels/transcript` (a new word also in `text_ids`); bridge → `macos/ffi/src/transcript.rs`, then regenerate the bindings. Verify: `cd macos/ffi && cargo test transcript`; `swift test --filter TranscriptTests`.
SEE: features/transcript, features/transcript-windows, features/speech-ui-macos, features/audio-mode, features/menus, integrations/uniffi-bridge
