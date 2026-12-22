---
type: Agent Card
title: Generated and translated subtitles on Windows
description: The Win32 side of generated and translated subtitles - the platform the shared runs work over (job-object child processes, processor facts, WinHTTP installs, dialogs), the window state machines and automatic translation.
tags: [speech, windows, whisper, llama, translation]
status: active
source_kind: agent-written
timestamp: 2026-12-22T20:01:51+01:00
covers: [windows/src/speech/**]
src_hash: 370091cdc70e
---
PURPOSE: give the shared speech runs (features/speech-generation, features/speech-translation) what they need from Windows and show them: the track in mpv and the menu, settings and OSD states. On Windows (and Linux) translation may run on the processor after a calibration; macOS has no processor path.
ENTRY: `windows/src/speech/mod.rs` (module root, `resolve_dirs`); `platform.rs` (`WindowsPlatform`: the core trait `Platform`); `speech_ui.rs`, `translate_ui.rs`, `auto_translate_ui/*` (`impl App`, quick UI-thread code)
- generate: `App::speech_toggle` / `speech_set_language` → core `worker::spawn` → `SpeechEvent`s → `on_speech_event`
- translate: `App::translate_toggle` / `translate_begin` → core `translate_worker::spawn` → `SpeechEvent::Translate` → `on_translate_event`
- texts: `platform.rs` and `translate/text.rs` call core `speech::texts` with `strings::word`
- automatic: `auto_loaded`, `auto_check`, `auto_start`, `auto_ask`/`auto_answer`, `auto_finished`; pure decisions in `auto.rs` (`engine_ready`, `calibrates_first`, wrappers of `lanterna_core::speech::auto_translate`)
- hardware: `gpu::read()`; processes: `procs::start_in_job`; both event kinds arrive as `CoreEvent::Speech`
FLOW:
1. Menu "Generate subtitles" (becomes "Stop (NN%)" / "Cancel download") → `Config` built on the UI thread (only when the selected audio track is one of the file's own; the lookup of saved subtitles for a file that just loaded only needs an audio stream of its own, the selected track follows with the first state; model choice, `turbo_rtf`, audio track, language) → one thread per run. The platform asks with a native dialog on the thread of the run (`dialogs::ask_unless_stopped`, owned by the main window), downloads through WinHTTP (`updates::download::fetch_verified`, SHA-256), unpacks the engine with `tar.exe` (writes the llama.cpp licence file itself, the archive lacks it) and starts the servers in a job object.
2. The worker never touches mpv: it sends events with the session number; the UI thread checks the session (`file_session`/`file_changed` counters) so a late event of an earlier file is ignored, then adds the SRT as an mpv track (title from `track_title`).
3. Translate menu entry "Translate into <language>" (`translate_menu_state`; reports `NoSubtitle` while casting or without media). A start waits for the hardware reading (`queue_for_hardware`); the order of the run is the shared one, its words are in `translate/text.rs`.
4. Automatic translation state lives in `auto_translate_ui/state.rs`; cache lookups, readiness and hardware replies are numbered requests so a late answer cannot act on another file or source; `auto_show_subtitles` restores mpv `sub-visibility` when the wait ends or the user takes over; the "Translating subtitles..." pill shows while the position is outside the covered ranges (`auto_covered`).
5. Starting a cast cancels generation and translation (`speech_cancel`, `translate_cancel`).
DATA: `Dirs` = `%LOCALAPPDATA%\Lanterna\models` and `\subtitles`; a debug build with `--profile-dir` keeps both inside it (and `--models-dir` moves the models) so tests never touch real ones. Log of the servers: `<data>/llama-server.log` and the recognizer's. Settings: `speech_model`, `speech_language`, `speech_turbo_rtf`, `translation_choice`, `translate_auto`, `translate_never_ask`, `translation_cpu_check`, `credentials_cleaned`.
CONTRACT: core trait `Platform`; i18n keys `speech_*`, `translation_*`, `auto_translate_*` for all ten languages (features/i18n); settings rows in features/settings-panel-windows (speech model, graphics card info row, translation model, auto-translate toggle, models space and delete).
RULES:
- `procs::bundled_ffmpeg` supplies the path for generation, translation and subtitle sync. `TrackState::original` identifies the displayed translation's source, with generated tracks resolved by cache key.
- Hardware: the card through core `hardware.rs`; processor facts in `gpu.rs` (name from the registry, logical count, AVX2, RAM through `GlobalMemoryStatusEx`). One reading per session on a background thread, retried until definitive (`read_until_definitive`, 6 times 1.5 s apart).
- Children (`procs.rs` `start_in_job`): started suspended and assigned to a job object with kill-on-close so a crash of Lanterna cannot leave `whisper-server` or `llama-server` running; `CREATE_NO_WINDOW`; ffmpeg for audio chunks is cancellable.
- Local server security, the final statuses and the endings of a run are the shared ones.
- Translation stays quiet when automatic: a run that must calibrate is never silent (`calibrates_first`).
GOTCHAS:
- `credential.rs` only deletes legacy Credential Manager entries under `Lanterna/translation*` once (called from `windows/src/main.rs` and `video/core_events.rs`); a debug build cleans nothing unless `LANTERNA_DEBUG_CREDENTIAL_PREFIX` names a prefix under `Lanterna/test`.
- Dialogs in workers are owned by the main window: a worker that was cancelled while a dialog was open must return without acting on the answer.
- `llama-cpp-LICENSE.txt` is embedded and written next to the engine; keep it in step with `windows/installer/THIRD-PARTY-NOTICES.txt`.
CHANGE: processor facts → `gpu.rs`; processes, downloads, dialogs → `platform.rs`, `procs.rs`; the runs → core; UI states → `speech_ui.rs`, `translate_ui.rs`, `auto_translate_ui/*`; policy rules belong to core. Check the window code of Linux and macOS (it mirrors these files) for every behaviour change. Verify: `cargo test -p lanterna speech` on Windows.
SEE: features/speech-generation, features/speech-translation, features/speech-ui-macos, features/speech-ui-linux, integrations/external-services (credential store cleanup, pins), features/settings-panel-windows, features/menus, features/cast-ui-windows, features/windows-installer
