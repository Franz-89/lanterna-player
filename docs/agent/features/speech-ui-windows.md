---
type: Agent Card
title: Generated and translated subtitles on Windows
description: The Win32 side of generated and translated subtitles - worker threads, job-object child processes, Vulkan hardware reading, WinHTTP installs, the window state machines and automatic translation.
tags: [speech, windows, whisper, llama, translation]
status: active
source_kind: agent-written
timestamp: 2026-12-22T19:01:43+01:00
covers: [windows/src/speech/**]
src_hash: 3f41f34bf773
---
PURPOSE: run the shared speech engine (features/speech-generation, features/speech-translation) in the Windows app: threads, processes, downloads, dialogs, the track in mpv and the menu, settings and OSD states. On Windows (and Linux) translation may run on the processor after a calibration; macOS has no processor path.
ENTRY: `windows/src/speech/mod.rs` (events, `Dirs`, phases and failure enums; module root); `speech_ui.rs`, `translate_ui.rs`, `auto_translate_ui/*` (`impl App`, quick UI-thread code)
- generate: `App::speech_toggle` / `speech_set_language` → `worker::spawn(Config)` → `SpeechEvent`s → `on_speech_event`
- translate: `App::translate_toggle` / `translate_begin` → `translate::config::spawn` → `translate::run::run` → `TranslateEvent`s → `on_translate_event`
- translation texts: `translate/text.rs` calls core `speech::texts` (unavailable reason, slow-calibration warning, download confirmation) with `strings::word`; sizes in GB and seconds use the language's decimal separator, and a component is named by its `ComponentKind`.
- automatic: `auto_loaded`, `auto_check`, `auto_start`, `auto_ask`/`auto_answer`, `auto_finished`; pure decisions in `auto.rs` (`engine_ready`, `calibrates_first`, wrappers of `lanterna_core::speech::auto_translate`)
- hardware: `gpu::hardware()` / `hardware_status()`; install: `install::download_all`; processes: `procs::{Server, ServerSlot, extract_chunk}`
FLOW:
1. Menu "Generate subtitles" (becomes "Stop (NN%)" / "Cancel download") → `Config` built on the UI thread (only when the selected audio track is one of the file's own; the lookup of saved subtitles for a file that just loaded only needs an audio stream of its own, the selected track follows with the first state; model choice, `turbo_rtf`, audio track, language, `owner` HWND for dialogs) → one thread per run. The run asks for downloads with a native dialog (`dialogs::ask_unless_stopped`), downloads through WinHTTP (`updates::download::fetch_verified`, SHA-256), unpacks the engine with `tar.exe` (writes the llama.cpp licence file itself, the archive lacks it), starts `whisper-server` in a job object, then runs `core generation` with a `GenerationRuntime` implemented in `worker.rs`.
2. The worker never touches mpv: it sends events with the session number; the UI thread checks the session (`file_session`/`file_changed` counters) so a late event of an earlier file is ignored, then adds the SRT as an mpv track (title from `track_title`).
3. Translate menu entry "Translate into <language>" (`translate_menu_state`; reports `NoSubtitle` while casting or without media). `translate/run.rs`: serve a complete cache first; hardware plan (`models::choose`); model install with a confirm dialog (`translate/text.rs` words, sizes); `translate/session.rs::start_llama` (key + port check, 240 s ready limit); processor path calibration (`run_cpu_calibration`); a too-slow processor asks to delete the model (`delete_model_after_stopping_server`); then `translate_with` runs the core loop with `Backend`.
4. Automatic translation state lives in `auto_translate_ui/state.rs`; cache lookups, readiness and hardware replies are numbered requests so a late answer cannot act on another file or source; `auto_show_subtitles` restores mpv `sub-visibility` when the wait ends or the user takes over; the "Translating subtitles..." pill shows while the position is outside the covered ranges (`auto_covered`).
5. Starting a cast cancels generation and translation (`speech_cancel`, `translate_cancel`).
DATA: `Dirs` = `%LOCALAPPDATA%\Lanterna\models` and `\subtitles`; a debug build with `--profile-dir` keeps both inside it (and `--models-dir` moves the models) so tests never touch real ones. Log of the servers: `<data>/llama-server.log` and the recognizer's. Settings: `speech_model`, `speech_language`, `speech_turbo_rtf`, `translation_choice`, `translate_auto`, `translate_never_ask`, `translation_cpu_check`, `credentials_cleaned`.
CONTRACT: core traits `GenerationRuntime`, `TranslationRuntime`, `InstallBackend`, `ManagedChild`; i18n keys `speech_*`, `translation_*`, `auto_translate_*` for all ten languages (features/i18n); settings rows in features/settings-panel-windows (speech model, graphics card info row, translation model, auto-translate toggle, models space and delete).
RULES:
- `procs::bundled_ffmpeg` supplies the path for generation, translation and subtitle sync. `TrackState::original` identifies the displayed translation's source, with generated tracks resolved by cache key.
- Hardware (`gpu.rs`): `vulkan-1.dll` loaded dynamically (no Vulkan SDK), picks the discrete device with the most device-local memory, name, kind and Vulkan index (`GGML_VK_VISIBLE_DEVICES` is pinned to it for the child via `server_env`); processor facts (name from the registry, logical count, AVX2, RAM through `GlobalMemoryStatusEx`) are read apart so a missing Vulkan loader still leaves CPU translation possible. One reading per session on a background thread, retried until definitive (`probe_until_definitive`).
- Children (`procs.rs`): started suspended and assigned to a job object with kill-on-close so a crash of Lanterna cannot leave `whisper-server` or `llama-server` running; `CREATE_NO_WINDOW`; ffmpeg for audio chunks is cancellable.
- Local server security is the shared one: loopback `--host`, random `--api-key` for llama, `confirm_port_is_ours` with a 300 ms settle (`PORT_SETTLE`), `PORT_ATTEMPTS` 3.
- Final HTTP statuses: 401, 403, 404 (`logic::is_final`).
- Translation stays quiet when automatic: a run that must calibrate is never silent (`calibrates_first`).
GOTCHAS:
- `credential.rs` only deletes legacy Credential Manager entries under `Lanterna/translation*` once (called from `windows/src/main.rs` and `video/core_events.rs`); a debug build cleans nothing unless `LANTERNA_DEBUG_CREDENTIAL_PREFIX` names a prefix under `Lanterna/test`.
- Dialogs in workers are owned by the main window: a worker that was cancelled while a dialog was open must return without acting on the answer.
- `llama-cpp-LICENSE.txt` is embedded and written next to the engine; keep it in step with `windows/installer/THIRD-PARTY-NOTICES.txt`.
CHANGE: hardware reading → `gpu.rs` (+ `gpu/tests.rs`); install → `install.rs`; generation run → `worker.rs`; translation → `translate/*`; UI states → `speech_ui.rs`, `translate_ui.rs`, `auto_translate_ui/*`; policy rules belong to core. Check the Linux and macOS twins (they mirror these files) for every behaviour change. Verify: `cargo test -p lanterna speech` on Windows.
SEE: features/speech-generation, features/speech-translation, features/speech-ui-macos, features/speech-ui-linux, integrations/external-services (credential store cleanup, pins), features/settings-panel-windows, features/menus, features/cast-ui-windows, features/windows-installer
