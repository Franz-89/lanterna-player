---
type: Agent Card
title: Transcript panel on Linux
description: The GTK side of the transcript of an audio file - the window that drives the shared controller, the panel drawn under the compact player, its pointer, keys, timers, clipboard and save dialog.
tags: [speech, transcript, linux, gtk, panel, audio]
status: active
source_kind: agent-written
timestamp: 2026-12-26T11:03:01+01:00
covers: [linux/src/transcript.rs, linux/src/transcript/**]
src_hash: 64d26e03c00d
---
PURPOSE: show and drive the transcript (features/transcript) on Linux, under the compact audio player (features/audio-mode).
ENTRY: `linux/src/transcript.rs` (`TranscriptUi` in `Inner::transcript`: the core `Controller`; `impl Inner`: `transcript_loaded/closed/state/event/surroundings`, `transcript_do`, `transcript_refresh`, `transcript_changed`, `toggle_transcript_panel`, `transcript_outcome`)
- panel: `transcript/ui.rs` (`TranscriptView`: core `TranscriptPanel`, held by the layer's `Model::transcript`; filled words, tooltip, hover, press, wheel, keys, Tab in and out, the menus of its buttons, the two timers), `transcript/draw.rs` (`draw`, called by `controls/layer/draw.rs`)
- out: `transcript/save.rs` (clipboard, `gtk::FileDialog::save`)
- area: `Model::transcript_area` (`controls/layer/model.rs`); specs: `a11y/spec.rs` `transcript_specs`
FLOW:
1. `speech/speech_ui.rs` routes what both features hear: events by `transcript::controller::owner`, loads (the feature whose runs stop is told first, one file number for both), surroundings, playback reports, shutdown.
2. Runs go to the one `Runner` of `SpeechUi` with `transcript::caller()`; questions are the dialog of `speech_ask`.
3. `set_transcript_panel` flips `audio_mode::set_audio_panel`; `sync_audio_view` makes or drops the view and gives it the size the window has (features/audio-mode).
4. `Changed` → `transcript_refresh` → `update` → `transcript_changed`: announce, timer, tooltip, draw. The position comes with the player's reports and, while casting, from `cast/ui/session.rs` `carry_out`.
CONTRACT: the runner keeps one run of a kind: `busy` of the transcript is `models_in_use` of the subtitles, their `deleting` is `models_deleting` here, each told after the other's actions. Load counting, late length, stream change, the chosen language and announcements are core `transcript::shell`.
RULES:
- Line heights are measured with the font the text is drawn with (`Font::BODY`, `Inner::transcript_view`).
- The panel has the keys only while it shows its focus ring (`transcript_has_keys`): after a click, space and the arrows are the player's. `focus_clear` takes the ring off the bar and off the panel; a press anywhere does it, on the panel too. Tab goes from the bar into the panel and out of it at its ends, Shift+Tab with no ring goes into it; Left and Right always seek. Ctrl, Alt and Super combinations are never its own.
- The countdown of the next episode has Esc and Enter before the panel (`on_key`), as on Windows and macOS.
- A press on the panel is claimed: it neither moves the window, pauses nor fills the screen. The wheel over it scrolls it and leaves the volume alone.
- Under Settings, the gear panel, the playlist or the file conversion the panel is dimmed and takes no pointer, key or screen reader action; a tooltip of it goes when one opens.
- The menu entry is accepted in full screen too: the window takes the height when it is compact again.
- Nothing runs while the panel is still: `TranscriptUi::timer` only while the model `needs_tick`.
- Every button has its whole words as tooltip and accessible name; the message has a tooltip only when it is cut.
- Language and "Translate…" open core's menus in a popover of their own at the button (`popup_panel_menu`); another file or none closes it.
- A path lent by the document portal (`portal::is_document`) is written in place (`save_in_place`); any other one atomically.
- The extension of the name decides the format (TXT or SRT): GTK does not tell which filter was chosen.
- The save dialog opens in the folder of the audio file; what is written is what the panel had when Save was pressed. With the panel closed meanwhile, the result shows as a message over the player, a failure as an error (`Notice::severity`).
GOTCHAS:
- A screen reader cannot press a line or a button through AT-SPI (the objects offer no action): the keys and the layer's `activate` action reach them.
CHANGE: what happens when → core `transcript/controller`; what the panel shows → core `panels/transcript`; drawing → `transcript/draw.rs`. Verify: `cargo test -p lanterna-core --lib transcript`; `cargo test -p lanterna-linux audio_mode` on Linux.
SEE: features/transcript, features/speech-ui-linux, features/audio-mode, features/accessibility, features/menus, features/transcript-windows
