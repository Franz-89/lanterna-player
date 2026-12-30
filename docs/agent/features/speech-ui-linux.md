---
type: Agent Card
title: Generated and translated subtitles on Linux
description: The GTK4 side of generated and translated subtitles - the platform the shared runs work over (parent-death child processes, /proc facts), engine resolution including the Flatpak, and the window that drives the shared controller.
tags: [speech, linux, gtk, flatpak, whisper, llama]
status: active
source_kind: agent-written
timestamp: 2026-12-29T11:33:27+01:00
covers: [linux/src/speech/**]
src_hash: 04cbd3de391e
---
PURPOSE: give the shared speech runs (features/speech-generation, features/speech-translation) what they need from Linux, native or Flatpak, and show them in the GTK app: questions, the track in mpv and the menu/settings states. The differences from Windows are the engine search, the processor facts and the Flatpak rules.
ENTRY: `linux/src/speech/mod.rs` (module root); `platform.rs` (`LinuxPlatform`: the core trait `Platform`); `speech_ui.rs` (`SpeechUi`: `Controller` + `Driver` of core `subtitles`; `impl Inner`, quick main-loop code), `speech_ui/words.rs` (notices, track titles, buttons), `speech_ui/indicator.rs`
- in: `speech_tell(Input)`; helpers `speech_opening` (`begin_loading`), `speech_open_refused` (`end_loading_request`), `speech_loaded`, `speech_closed` (`reset_to_empty`), `speech_tracks_changed`, `speech_state`, `speech_surroundings_changed` (settings, panels, end of a cast), `speech_shutdown`
- shared with the transcript (features/transcript-linux): `SpeechUi::runner`, `deleting`; `on_speech_event` gives each event to its owner; the `speech_*` load helpers tell both; `speech_surroundings_changed` tells the subtitles (`subtitle_surroundings`, `models_in_use`) and then the transcript; `speech_asks` covers both
- out: `speech_do(Vec<Action>)`; read: `speech_menu_state`, `translate_menu_state`, `translation_original`, `models_view_for`, `speech_space`
- hardware and processes: core `speech::host`; keys cleanup `keyring.rs`; words of a run `translate/texts.rs`
FLOW:
1. What to do is decided by features/speech-controller; the window reports and carries out. `speech_state` copies the settings only when `Controller::notices` says that more than the position changed.
2. Events of the threads wake the main loop (`install_speech`) and come in as `Input::Event`; the order of the runs is the shared one, with `TranslationPolicy::CpuFallback`.
3. The offer to translate is a dialog with "don't ask again" that a flag closes (`SpeechUi::offer`). `indicator.rs` draws the "Translating subtitles..." pill (not in PiP), which shows "Syncing subtitles (N%)" instead while an audio alignment of the subtitles runs (features/tracks-subtitles).
DATA: core `Dirs::resolve()` = `$XDG_DATA_HOME/Lanterna/models` and `subtitles` (inside the app's data folder in the Flatpak); `LANTERNA_MODELS_DIR` moves the models. Same settings as Windows (`speech_model`, `speech_language`, `speech_turbo_rtf`, `translation_choice`, `translate_auto`, `translate_never_ask`, `translation_cpu_check`, `credentials_cleaned`).
CONTRACT: core trait `Platform`; i18n keys `speech_*`, `translation_*`, plus the Linux-only `translation_local_unavailable`; settings rows in features/settings-panel-linux.
RULES:
- Engine resolution (core `runtime::resolve`): `LANTERNA_WHISPER_SERVER` / `LANTERNA_LLAMA_SERVER`, then beside the executable, then the downloaded component in the models folder (never in the Flatpak), then `PATH`, then download. The Flatpak ships `whisper-server` built with Vulkan (it may use the graphics card, as the engine beside the executable is marked `gpu`) and no `llama-server`, and must not download programs: there translation answers `translation_local_unavailable` and generation uses the processor.
- Hardware: the card through core `hardware.rs` (`libvulkan.so.1` is provided by the GL runtime in the Flatpak); processor and memory facts from `/proc` (core `speech/host/linux.rs`), readable in the sandbox. A card that cannot be listed for now is provisional: the settings show what is known and read again when the panel opens.
- Downloads over HTTPS, archives `.tar.gz` unpacked with `tar`; Linux x86_64 and aarch64 engines are pinned in the catalog.
- Children die with the app through `PR_SET_PDEATHSIG` (core `speech/host/linux.rs`): fires when the spawning thread exits, so the worker thread that spawned a server must outlive it or kill it first (workers kill their server when they finish).
- Local server security, the final statuses and the endings of a run are the shared ones.
- `keyring.rs` deletes leftover items of schema `io.github.franz_89.Lanterna.TranslationKey` once (the app ID those versions had, kept on purpose: the old keys live there) (`clear_all`); in debug builds only a schema named by `LANTERNA_DEBUG_LEGACY_KEY_SCHEMA` (starting with the real name plus `.Test`) is cleaned.
GOTCHAS:
- `e2e.rs` and `translate_e2e.rs` are ignored tests against real engines: run with `cargo test e2e -- --ignored`; they need `LANTERNA_WHISPER_SERVER`/`LANTERNA_LLAMA_SERVER`, `LANTERNA_MODELS_DIR` and a sample file.
- Dialogs asked from workers wait on a reply channel (`await_reply`) that a stop or a file change cancels, and close by themselves then (`confirm::ask_unless_withdrawn` with `Question::withdrawn`); never block the main loop on it.
- The GPU is used only when the engine in use can (the Flatpak's own and a PATH `whisper-server` may).
- Saving the finished subtitles next to the video: `speech_with_folder` turns the setting off for a run whose existing video folder cannot be written (`platform::sandbox::folder_is_writable`; addresses and paths without a folder are not judged) and tells the user once per session (`OsdSubtitlesNotSaved`); the Flatpak has `host:ro`, so it does so unless the user grants write access (the settings row counts any writable grant of the host, home, a path or an `xdg-*` user folder, `platform::sandbox::reaches_files`).
CHANGE: engine or Flatpak rules → core `runtime/search.rs`; processor facts, processes → core `speech/host/linux.rs`; downloads → `platform.rs`; the runs → core; what happens when → core `subtitles/controller/`; words, dialogs, indicator → `speech_ui*`. Verify: `cargo test -p lanterna-linux speech`.
SEE: features/speech-controller, features/speech-generation, features/speech-translation, features/speech-ui-windows, features/speech-ui-macos, integrations/external-services, features/settings-panel-linux, features/cast-ui-linux, system/build-linux (Flatpak modules)
