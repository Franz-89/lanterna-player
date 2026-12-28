---
type: Agent Card
title: Generated and translated subtitles on Windows
description: The Win32 side of generated and translated subtitles - the platform the shared runs work over (job-object child processes, processor facts, WinHTTP installs, dialogs) and the window that drives the shared controller.
tags: [speech, windows, whisper, llama, translation]
status: active
source_kind: agent-written
timestamp: 2026-12-28T11:41:44+01:00
covers: [windows/src/speech/**]
src_hash: 2f923567b987
---
PURPOSE: give the shared speech runs (features/speech-generation, features/speech-translation) what they need from Windows and show them: the track in mpv and the menu, settings and OSD states. On Windows (and Linux) translation may run on the processor after a calibration; macOS has no processor path.
ENTRY: `windows/src/speech/mod.rs` (module root, `resolve_dirs`); `platform.rs` (`WindowsPlatform`: the core trait `Platform`); `speech_ui.rs` (`SpeechUi`: `Controller` + `Driver` of core `subtitles`; `impl App`, quick UI-thread code), `speech_ui/words.rs` (notices as `Osd`, track titles)
- in: `App::speech_tell(Input)`; helpers `speech_opening` (`open_paths_from`), `speech_open_refused` (`refuse_open`, a merged playlist, a failed engine), `speech_loaded`, `speech_closed` (`on_error`), `speech_tracks_changed`, `speech_state`, `speech_automatic_option` (before the setting is committed), `speech_surroundings_changed` (`commit_settings`, a closed panel, the end of a cast), `on_speech_event`, `speech_shutdown`
- out: `speech_do(Vec<Action>)`; read: `speech_menu_state`, `translate_menu_state`, `translation_original`, `models_view`, `speech_space`, `SpeechUi::working`
- shared with the transcript (features/transcript-windows): `SpeechUi::runner`, `deleting`; `on_speech_event` gives each event to its owner; `speech_surroundings_changed` tells the subtitles (`subtitle_surroundings`, `models_in_use`) and then the transcript; `speech_asks` covers both
- texts: `platform.rs` and `translate/text.rs` call core `speech::texts` with `strings::word` (the download question is the `Word` that the `Sentence` carries)
- hardware, processes, unpacking: core `speech::host` (features/speech-generation); the events of the threads arrive as `CoreEvent::Speech`
FLOW:
1. What to do is decided by features/speech-controller; the window reports and carries out. `speech_state` runs for every playback report, and before "Generate" and "Translate" (`speech_toggle`), so that they work on a track picked a moment ago, and looks at the settings only when more than the position changed.
2. A run asks with a native dialog on its own thread (`dialogs::ask_unless_stopped`, owned by the main window), downloads through WinHTTP (`updates::download::fetch_verified`, SHA-256), unpacks the engine with the system's `tar.exe` (core `host` writes the llama.cpp licence file, the archive lacks it) and starts the servers in a job object. The offer to translate and the deletion are asked on a thread of their own (`speech_dialog`); a flag closes the offer (`SpeechUi::offer`).
3. Commands for the player go through `Engine::run` (`speech_on_player`); the title of a track is worded before.
4. The "Translating subtitles..." pill is computed when the window draws (`sync_working` in controls/bar.rs) from `SpeechUi::working`.
DATA: `Dirs` = `%LOCALAPPDATA%\Lanterna\models` and `\subtitles`; a debug build with `--profile-dir` keeps both inside it (and `--models-dir` moves the models) so tests never touch real ones. Log of the servers: `<data>/llama-server.log` and the recognizer's. Settings: `speech_model`, `speech_language`, `speech_turbo_rtf`, `translation_choice`, `translate_auto`, `translate_never_ask`, `translation_cpu_check`, `credentials_cleaned`.
CONTRACT: core trait `Platform`; i18n keys `speech_*`, `translation_*`, `auto_translate_*` for all ten languages (features/i18n); settings rows in features/settings-panel-windows (speech model, graphics card info row, translation model, auto-translate toggle, models space and delete).
RULES:
- `procs::bundled_ffmpeg` supplies the path for generation, translation and subtitle sync.
- Hardware: the card through core `hardware.rs`; processor facts in core `speech/host/windows.rs` (name from the registry, logical count, AVX2, RAM through `GlobalMemoryStatusEx`). Read on a background thread, retried until definitive (core `driver.rs`).
- Children (core `speech::host::start_server`): started suspended and assigned to a job object with kill-on-close so a crash of Lanterna cannot leave `whisper-server` or `llama-server` running; `CREATE_NO_WINDOW`; ffmpeg for audio chunks is cancellable.
- Local server security, the final statuses and the endings of a run are the shared ones.
GOTCHAS:
- `credential.rs` only deletes legacy Credential Manager entries under `Lanterna/translation*` once (called from `windows/src/main.rs` and `video/core_events.rs`); a debug build cleans nothing unless `LANTERNA_DEBUG_CREDENTIAL_PREFIX` names a prefix under `Lanterna/test`.
- Dialogs in workers are owned by the main window: a worker that was cancelled while a dialog was open must return without acting on the answer.
- `core/src/speech/host/llama-cpp-LICENSE.txt` is embedded and written next to the engine; keep it in step with `windows/installer/THIRD-PARTY-NOTICES.txt`.
CHANGE: processor facts, processes, unpacking → core `speech/host/windows.rs`; downloads, dialogs → `platform.rs`; the runs → core; what happens when → core `subtitles/controller/`; words, dialogs → `speech_ui*`; policy rules belong to core. Verify: `cargo test -p lanterna speech` on Windows.
SEE: features/speech-controller, features/speech-generation, features/speech-translation, features/speech-ui-macos, features/speech-ui-linux, integrations/external-services (credential store cleanup, pins), features/settings-panel-windows, features/menus, features/cast-ui-windows, features/windows-installer
