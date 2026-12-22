---
type: Agent Card
title: Generated and translated subtitles on macOS
description: The macOS side of generated and translated subtitles - the Rust SpeechController behind UniFFI, the child-process watchdog, Metal hardware reading, and the thin Swift SpeechUI host.
tags: [speech, macos, swift, uniffi, metal]
status: active
source_kind: agent-written
timestamp: 2026-12-22T17:06:35+01:00
covers: [macos/Sources/Lanterna/speech/**, macos/Tests/LanternaTests/speech/**, macos/ffi/src/speech/**, macos/ffi/src/speech_ctl/**, macos/ffi/src/speech_ctl.rs]
src_hash: cf153a33acf0
---
PURPOSE: run the shared speech engine on a Mac. The window logic that Windows and Linux keep in UI code lives here in Rust (`SpeechController`, an exported UniFFI object); Swift only reports playback, draws questions with the native dialog and shows messages.
ENTRY: `macos/ffi/src/speech_ctl.rs` (`SpeechController`, `SpeechHost` trait implemented by Swift), `macos/Sources/Lanterna/speech/SpeechUI.swift` (the host), `SettingsController+Speech.swift`
- Swift → Rust: `opening`, `loaded(SpeechMedia)`, `tracks_changed`, `state_changed`, `user_chose_subtitle`, `subtitle_mode_changed`, `translate_auto_changed`, `translation_choice_changed`, `settings_open_changed`, `toggle_generation`, `set_spoken_language`, `toggle_translation`, `answer`, `answer_auto`, `answer_delete`, `delete_models`, `menu_state`, `translation_original` (the track the shown translation was made from, for the second subtitle's "show the original"), `space_used`, `shutdown`
- Rust → Swift (`SpeechHost`): `message`, `ask`, `confirm_delete`, `menu_changed`, `settings_changed`, `auto_ask`, `auto_withdraw`, `working_changed`, `settings`, `update_settings`, `interface_language`, `cast_active`
- engine modules (twins of the Linux ones, GTK-free): `macos/ffi/src/speech/{worker,translate,gpu,install,procs,models,logic,auto,keychain}.rs`; controller pieces `speech_ctl/{generation,translation,auto_flow,events,playback,hardware,types}.rs`
FLOW:
1. `SpeechUI.connect(player:settings:)` creates the controller with the player, the host, a map of ~18 i18n texts (`SpeechUI.coreTexts`, names shared with the Windows files) and `FfmpegLocator.find()`. Events of worker threads go into an ordered queue handled on the `lanterna-speech-events` thread; the host is called from any thread and hops to the main thread itself; no lock is held while the host is called. The state lock is also released before any call that locks it again (`auto_downloaded` after a translation leaves its download); a regression test drives that event through a real controller. A panic in one event is caught and logged, and translation events after `shutdown` are ignored. Runs are registered before their thread starts, and a translation start replaces and cancels a run still registered, so the latest start wins and none is lost. A playback tick reads the track list or the app's settings only when a decision needs them.
2. Generation and translation runs are the same loops as elsewhere (`worker.rs`, `translate.rs`), started by `toggle_generation` / `toggle_translation` / the automatic flow; the controller adds the SRT as an mpv track through the player, and the `Feed` tells translations when generated text grows.
3. Downloads after the user confirms (HTTPS transport + `tar`; an archive that keeps everything in one folder, llama.cpp's, has that folder taken as the engine), SHA-256 checked, into Application Support (`LANTERNA_MODELS_DIR` overrides); the engine only exists for Apple Silicon.
4. `SpeechUI.settings()` answers from a copy kept under a lock; `applying(speech:onto:)` merges the speech fields of `Settings` back into the app's current settings so a stale copy cannot overwrite other fields (`SpeechSettingsMergeTests`).
DATA: models under Application Support `Lanterna/models`, subtitles `Lanterna/subtitles` (`Dirs::resolve`); settings as on Windows (`speech_model`, `speech_language`, `speech_turbo_rtf`, `translation_choice`, `translate_auto`, `translate_never_ask`, `credentials_cleaned`).
CONTRACT: UniFFI records and enums in `speech_ctl/types.rs` (`SpeechMessage`, `SpeechFail`, `SpeechAnswers`, `SpeechMenuState`, `SpeechSeverity`); the bridge rules are in integrations/uniffi-bridge. Texts reach Rust as the key map above; adding a question text means adding its key to `coreTexts` and the i18n files.
RULES:
- Engines run only on Apple Silicon (Metal). `speech/gpu.rs`: two `sysctl` reads (chip name, RAM); "graphics memory" = two thirds of the RAM (`gpu_budget`, the lower bound of what Metal's recommended working set gives); Intel Macs answer none and cannot download an engine (`mac_translation_needs_apple_chip` message). `LANTERNA_DEBUG_NO_GPU`, `LANTERNA_DEBUG_VRAM_GIB` apply in debug builds only.
- Translation policy is `TranslationPolicy::GpuOnly`: Light needs ≥ 2 GiB of that budget, Accurate ≥ 7.5 GiB, Auto Accurate from 10 GiB; no calibration, no processor path (`speech/models.rs`). The speech "Accurate" gate is the shared `speech_accurate_fits`.
- Children: macOS has no parent-death signal. `procs.rs` starts a small detached watchdog shell that waits until Lanterna or the child is gone and then `kill -9`s the child, only while the pid still has the recorded `ps lstart` (a reused pid is left alone).
- Local servers: loopback `--host 127.0.0.1`, random `--api-key` for llama, `confirm_port_is_ours` (300 ms settle), 3 port attempts (shared; features/speech-generation, features/speech-translation). 401/403/404 are final.
- `speech/keychain.rs` deletes leftover Keychain items (generic passwords, account `Lanterna`, service `Lanterna/translation*`) once; the run is called from `macos/ffi/src/functions.rs` and flagged by `credentials_cleaned`; a failed run is retried at the next start; `LANTERNA_DEBUG_KEYCHAIN_PREFIX` must live under `Lanterna/test`.
- Engines: `whisper-server` (+ `whisper-cli`) is built with Metal by `macos/tools/build-speech-runtime.sh` (whisper.cpp ships no macOS binaries); `llama-server` is the upstream llama.cpp macOS arm64 archive; both are pinned in the catalog (integrations/external-services), and a component that is not pinned is refused before any download.
GOTCHAS:
- `SpeechHost` methods can arrive on any thread: UI code must hop to main; `castActive` is mirrored from the cast controller.
- ffmpeg for audio chunks comes from `FfmpegLocator` (the bundled `Contents/Frameworks/ffmpeg` in release builds).
- Anything cached for the translation (key, stamp) is the shared core cache; macOS adds nothing of its own.
- Unchanged behaviour; the card is stamped because the Mac strings file it covers gained the sleep strings.
CHANGE: new menu state or message → `speech_ctl/types.rs` + `SpeechUI.swift` + i18n keys; flow change → the matching file in `speech_ctl/`; engine change → `speech/`. Mirror behaviour changes in the Windows and Linux twins. Verify: `cargo test -p lanterna-ffi speech`, `swift test` (`SpeechSettingsMergeTests`).
SEE: features/speech-generation, features/speech-translation, features/speech-ui-windows, features/speech-ui-linux, integrations/uniffi-bridge, integrations/external-services, features/settings-panel-macos, features/cast-ui-macos, system/build-macos
