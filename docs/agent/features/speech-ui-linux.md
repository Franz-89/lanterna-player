---
type: Agent Card
title: Generated and translated subtitles on Linux
description: The GTK4 side of generated and translated subtitles - the platform the shared runs work over (parent-death child processes, /proc facts), engine resolution including the Flatpak, the window code and automatic translation.
tags: [speech, linux, gtk, flatpak, whisper, llama]
status: active
source_kind: agent-written
timestamp: 2026-12-22T19:37:00+01:00
covers: [linux/src/speech/**]
src_hash: 6525a75d61c5
---
PURPOSE: give the shared speech runs (features/speech-generation, features/speech-translation) what they need from Linux, native or Flatpak, and show them in the GTK app: questions, the track in mpv and the menu/settings states. The differences from Windows are the engine search, the processor facts and the Flatpak rules.
ENTRY: `linux/src/speech/mod.rs` (module root); `platform.rs` (`LinuxPlatform`: the core trait `Platform`); `speech_ui.rs` + `speech_ui/{run,state,models}.rs`, `translate_ui.rs` + `translate_ui/{start,state}.rs`, `auto_translate_ui.rs` + `auto_translate_ui/{check,lookup,indicator,options}.rs` (all `impl Inner`, quick main-loop code)
- generate: `speech_start` / `speech_cancel` → core `worker::spawn` → `SpeechEvent`s → main loop (`speech_state`, `speech_show_track`)
- translate: `translate_toggle` → `translate_start` → `translate_launch` → `translate_spawn` → core `translate_worker::spawn` → `TranslateEvent`s (words: `translate/texts.rs`)
- automatic: `auto_check`, `auto_lookup`, `auto_ask`, `auto_cached`, `auto_ready`; pure decisions in `auto.rs` (`local_state` → core `Local`, `engine_ready`, `calibrates_first`)
- hardware `gpu::{hardware, known}`; keys cleanup `keyring.rs`
FLOW:
1. Generation: the menu entry builds a `Config` (model choice, `turbo_rtf`, audio, language) and spawns one thread, which runs the shared order (engine search below; none → failure text). Events carry the session number and counters `file_session`/`file_changed` drop late events of an earlier file.
2. Translation: a start waits until the hardware has been read (`after_hardware`); the order of the run is the shared one, with `TranslationPolicy::CpuFallback`.
3. Automatic translation mirrors `windows/src/speech/auto_translate_ui/`: numbered lookups and checks, the question dialog (with "don't ask again"), subtitle hiding while waiting (`indicator.rs` draws the "Translating subtitles..." pill, which shows "Syncing subtitles (N%)" instead while an audio alignment of the subtitles runs, features/tracks-subtitles); a translation remembers what it was made from (`TranslateUi::original`, `translation_original`) so the menus can offer the original as the second subtitle, `options.rs` for the option and the subtitle the user chose.
4. Starting a cast cancels generation and translation.
DATA: core `Dirs::resolve()` = `$XDG_DATA_HOME/Lanterna/models` and `subtitles` (inside the app's data folder in the Flatpak); `LANTERNA_MODELS_DIR` moves the models. Same settings as Windows (`speech_model`, `speech_language`, `speech_turbo_rtf`, `translation_choice`, `translate_auto`, `translate_never_ask`, `translation_cpu_check`, `credentials_cleaned`).
CONTRACT: core trait `Platform`; i18n keys `speech_*`, `translation_*`, plus the Linux-only `translation_local_unavailable`; settings rows in features/settings-panel-linux.
RULES:
- Engine resolution (core `runtime::resolve`): `LANTERNA_WHISPER_SERVER` / `LANTERNA_LLAMA_SERVER`, then beside the executable, then the downloaded component in the models folder (never in the Flatpak), then `PATH`, then download. The Flatpak ships `whisper-server` built with Vulkan (it may use the graphics card, as the engine beside the executable is marked `gpu`) and no `llama-server`, and must not download programs: there translation answers `translation_local_unavailable` and generation uses the processor.
- Hardware: the card through core `hardware.rs` (`libvulkan.so.1` is provided by the GL runtime in the Flatpak); processor and memory facts from `/proc` (`gpu.rs`), readable in the sandbox. A card that cannot be listed counts as none for the session (`read_settled`): the window has no "not known yet".
- Downloads over HTTPS, archives `.tar.gz` unpacked with `tar`; Linux x86_64 and aarch64 engines are pinned in the catalog.
- Children die with the app through `PR_SET_PDEATHSIG` (`platform.rs`): fires when the spawning thread exits, so the worker thread that spawned a server must outlive it or kill it first (workers kill their server when they finish).
- Local server security, the final statuses and the endings of a run are the shared ones.
- `keyring.rs` deletes leftover items of schema `io.github.franz_89.Lanterna.TranslationKey` once (the app ID those versions had, kept on purpose: the old keys live there) (`clear_all`); in debug builds only a schema named by `LANTERNA_DEBUG_LEGACY_KEY_SCHEMA` (starting with the real name plus `.Test`) is cleaned.
GOTCHAS:
- `e2e.rs` and `translate_e2e.rs` are ignored tests against real engines: run with `cargo test e2e -- --ignored`; they need `LANTERNA_WHISPER_SERVER`/`LANTERNA_LLAMA_SERVER`, `LANTERNA_MODELS_DIR` and a sample file.
- Dialogs asked from workers wait on a reply channel (`await_reply`) that a stop or a file change cancels; never block the main loop on it.
- The GPU is used only when the engine in use can (the Flatpak's own and a PATH `whisper-server` may).
- Saving the finished subtitles next to the video: `Inner::save_next_to_video` turns the setting off for a run whose existing video folder cannot be written (`platform::sandbox::folder_is_writable`; addresses and paths without a folder are not judged) and tells the user once per session (`OsdSubtitlesNotSaved`); the Flatpak has `host:ro`, so it does so unless the user grants write access (the settings row counts any writable grant of the host, home, a path or an `xdg-*` user folder, `platform::sandbox::reaches_files`).
- A start that found the computer "not ready" (`TOutcome::NotReady`) refreshes the engine check and probes again; the second one in the same opt-in gives the opt-in up (`AutoUi::not_ready_again`).
CHANGE: engine or Flatpak rules → core `runtime/search.rs`; processor facts → `gpu.rs`; processes, downloads → `platform.rs`; the runs → core; UI states → `speech_ui/*`, `translate_ui/*`, `auto_translate_ui/*`; mirror behaviour changes in the Windows and macOS twins. Verify: `cargo test -p lanterna-linux speech`.
SEE: features/speech-generation, features/speech-translation, features/speech-ui-windows, features/speech-ui-macos, integrations/external-services, features/settings-panel-linux, features/cast-ui-linux, system/build-linux (Flatpak modules)
