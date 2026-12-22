---
type: Agent Card
title: Generated and translated subtitles on Linux
description: The GTK4 side of generated and translated subtitles - worker threads, parent-death child processes, libvulkan and /proc hardware reading, engine resolution including the Flatpak, and automatic translation.
tags: [speech, linux, gtk, flatpak, whisper, llama]
status: active
source_kind: agent-written
timestamp: 2026-12-22T17:17:44+01:00
covers: [linux/src/speech/**]
src_hash: 0588ee0387a7
---
PURPOSE: run the shared speech engine (features/speech-generation, features/speech-translation) in the GTK app, native or Flatpak: threads, processes, downloads, questions, the track in mpv and the menu/settings states. Same flow as the Windows app; the differences are the engine search, the hardware reading and the Flatpak rules.
ENTRY: `linux/src/speech/mod.rs` (events, `Dirs`, phases, failures); `speech_ui.rs` + `speech_ui/{run,state,models}.rs`, `translate_ui.rs` + `translate_ui/{start,state}.rs`, `auto_translate_ui.rs` + `auto_translate_ui/{check,lookup,indicator,options}.rs` (all `impl Inner`, quick main-loop code)
- generate: `speech_start` / `speech_cancel` → `worker::spawn` → `SpeechEvent`s → main loop (`speech_state`, `speech_show_track`)
- translate: `translate_toggle` → `translate_start` → `translate_launch` → `translate_spawn` → `translate::run` (`translate/{session,cues,backend,cleanup,texts}.rs`) → `TranslateEvent`s
- automatic: `auto_check`, `auto_lookup`, `auto_ask`, `auto_cached`, `auto_ready`; pure decisions in `auto.rs` (`Local`, `engine_ready`, `calibrates_first`)
- hardware `gpu::hardware()`; install `install.rs`; processes `procs.rs`; keys cleanup `keyring.rs`
FLOW:
1. Generation: the menu entry builds a `Config` (model choice, `turbo_rtf`, audio, language) and spawns one thread; `worker.rs` resolves the engine with `runtime::resolve_runtime_here(models, RuntimeKind::Whisper)`: `Found` → use it; `Download(component)` → confirm and install; `Unavailable` → failure text. Then the shared loop runs; events carry the session number and counters `file_session`/`file_changed` drop late events of an earlier file.
2. Translation: `translate/session.rs` resolves `RuntimeKind::Llama` the same way (`backend::local_plan`: `Ready { exe, download }` or `Unavailable`), plans the model from hardware (`models::choose`, `TranslationPolicy::CpuFallback`), asks before downloading, starts `llama-server` with key and port check, calibrates on the processor path when needed, then runs the core loop; `translate/cleanup.rs` removes model files of an earlier layout and of a model the user dropped, once the server is stopped.
3. Automatic translation mirrors `windows/src/speech/auto_translate_ui/`: numbered lookups and checks, the question dialog (with "don't ask again"), subtitle hiding while waiting (`indicator.rs` draws the "Translating subtitles..." pill, which shows "Syncing subtitles (N%)" instead while an audio alignment of the subtitles runs, features/tracks-subtitles); a translation remembers what it was made from (`TranslateUi::original`, `translation_original`) so the menus can offer the original as the second subtitle, `options.rs` for the option and the subtitle the user chose.
4. Starting a cast cancels generation and translation.
DATA: `Dirs::resolve()` = `$XDG_DATA_HOME/Lanterna/models` and `subtitles` (inside the app's data folder in the Flatpak); `LANTERNA_MODELS_DIR` moves the models. Same settings as Windows (`speech_model`, `speech_language`, `speech_turbo_rtf`, `translation_choice`, `translate_auto`, `translate_never_ask`, `translation_cpu_check`, `credentials_cleaned`).
CONTRACT: core `GenerationRuntime`, `TranslationRuntime`, `InstallBackend`, `ManagedChild`; i18n keys `speech_*`, `translation_*`, plus the Linux-only `translation_local_unavailable`; settings rows in features/settings-panel-linux.
RULES:
- Engine resolution (core `runtime::resolve`): `LANTERNA_WHISPER_SERVER` / `LANTERNA_LLAMA_SERVER`, then beside the executable, then the downloaded component in the models folder (never in the Flatpak), then `PATH`, then download. The Flatpak ships `whisper-server` built with Vulkan (it may use the graphics card, as the engine beside the executable is marked `gpu`) and no `llama-server`, and must not download programs: there translation answers `translation_local_unavailable` and generation uses the processor.
- Hardware (`gpu.rs`): `libvulkan.so.1` lists devices (the loader the engines use, provided by the GL runtime in the Flatpak); processor and memory facts from `/proc`, readable in the sandbox, so a missing loader still leaves the processor path possible.
- Downloads over HTTPS, archives `.tar.gz` unpacked with `tar`; Linux x86_64 and aarch64 engines are pinned in the catalog.
- Children die with the app through `PR_SET_PDEATHSIG` (`procs.rs`): fires when the spawning thread exits, so the worker thread that spawned a server must outlive it or kill it first (workers kill their server when they finish).
- Local server security is the shared one: loopback host, random `--api-key` for llama, `confirm_port_is_ours` (300 ms settle), 3 port attempts; 401/403/404 are final.
- `keyring.rs` deletes leftover items of schema `io.github.franz_89.Lanterna.TranslationKey` once (the app ID those versions had, kept on purpose: the old keys live there) (`clear_all`); in debug builds only a schema named by `LANTERNA_DEBUG_LEGACY_KEY_SCHEMA` (starting with the real name plus `.Test`) is cleaned.
GOTCHAS:
- `e2e.rs` and `translate_e2e.rs` are ignored tests against a real or mock server: run with `cargo test e2e -- --ignored`; they need `LANTERNA_WHISPER_SERVER`/`LANTERNA_LLAMA_SERVER`, `LANTERNA_MODELS_DIR` and a sample file.
- Dialogs asked from workers wait on a reply channel (`await_reply`) that a stop or a file change cancels; never block the main loop on it.
- The GPU is used only when the engine in use can (the Flatpak's own and a PATH `whisper-server` may).
- Saving the finished subtitles next to the video: `Inner::save_next_to_video` turns the setting off for a run whose existing video folder cannot be written (`platform::sandbox::folder_is_writable`; addresses and paths without a folder are not judged) and tells the user once per session (`OsdSubtitlesNotSaved`); the Flatpak has `host:ro`, so it does so unless the user grants write access (the settings row counts any writable grant of the host, home, a path or an `xdg-*` user folder, `platform::sandbox::reaches_files`). Runs of the generation and translation threads end with a failure event if the thread panics.
- A start that found the computer "not ready" (`TOutcome::NotReady`) refreshes the engine check and probes again; the second one in the same opt-in gives the opt-in up (`AutoUi::not_ready_again`).
CHANGE: engine or Flatpak rules → core `runtime.rs` + `worker.rs`/`translate/session.rs`; hardware → `gpu.rs`; UI states → `speech_ui/*`, `translate_ui/*`, `auto_translate_ui/*`; mirror behaviour changes in the Windows and macOS twins. Verify: `cargo test -p lanterna-linux speech`.
SEE: features/speech-generation, features/speech-translation, features/speech-ui-windows, features/speech-ui-macos, integrations/external-services, features/settings-panel-linux, features/cast-ui-linux, system/build-linux (Flatpak modules)
