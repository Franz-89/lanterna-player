---
type: Agent Card
title: Generated and translated subtitles on macOS
description: The macOS side of generated and translated subtitles - the Rust SpeechController behind UniFFI, the child-process watchdog, Metal hardware reading, and the thin Swift SpeechUI host.
tags: [speech, macos, swift, uniffi, metal]
status: active
source_kind: agent-written
timestamp: 2026-12-25T01:56:50+01:00
covers: [macos/Sources/Lanterna/speech/**, macos/Tests/LanternaTests/speech/**, macos/ffi/src/speech/**, macos/ffi/src/speech_ctl/**, macos/ffi/src/speech_ctl.rs]
src_hash: 7217b38a56a0
---
PURPOSE: run the shared speech engine on a Mac. `SpeechController` (an exported UniFFI object) drives the shared controllers of core `subtitles` and `transcript` (features/transcript-macos); Swift only reports playback, draws questions with the native dialog and shows messages.
ENTRY: `macos/ffi/src/speech_ctl.rs` (`SpeechController`, `SpeechHost` trait implemented by Swift), `macos/Sources/Lanterna/speech/SpeechUI.swift` (the host), `SettingsController+Speech.swift`
- Swift → Rust: `opening`, `open_refused`, `loaded(SpeechMedia)`, `closed`, `tracks_changed`, `state_changed`, `surroundings_changed` (settings, language, cast), `user_chose_subtitle`, `translate_auto_changed` (before the setting is saved), `settings_open_changed`, `toggle_generation`, `set_spoken_language`, `toggle_translation`, `answer`, `answer_auto`, `answer_delete`, `delete_models`, `menu_state`, `translation_original` (the track the shown translation was made from, for the second subtitle's "show the original"), `space_used`, `shutdown`
- Rust → Swift (`SpeechHost`): `message`, `ask`, `confirm_delete`, `settings_changed`, `auto_ask`, `auto_withdraw`, `working_changed`, `transcript_changed`, `transcript_announce`, `settings`, `update_settings`, `interface_language`, `cast_active`
- what the shared runs get from the Mac: `macos/ffi/src/speech/platform.rs` (`MacPlatform`: the core trait `Platform`), with `gpu.rs`, `procs.rs`, `models.rs`, `translate.rs` (words); `keychain.rs`; bridge files `speech_ctl/{messages,hardware,types}.rs`
FLOW:
1. `SpeechUI.connect(player:settings:)` creates the controller with the player, the host, a map of ~18 i18n texts (`SpeechUI.coreTexts`, names shared with the Windows files) and `FfmpegLocator.find()`. What to do is decided by features/speech-controller. Any thread may call: `Shared::tell` updates the controller under its lock and queues the actions in the order they were decided; one thread at a time carries them out (`Shared::done_with`) with nothing locked, so the host may call back. Both features share the one `Runner`: an event goes to its owner by session (`transcript::owner`), each side reports to the other that the models are busy or being deleted (`done_with`), and a new file is told first to the feature whose runs stop. Only the plain copies of the host (`settings`, `interface_language`, `cast_active`) are read under the lock. Events of the worker threads come in on `lanterna-speech-events`, commands for the player run in order on `lanterna-speech-player`; a panic in one step is caught and logged. A playback tick asks for the settings only when more than the position changed.
2. Swift says when an open came to nothing (`PlayerController.endOpening`, a step that fails or has no next file, the preview that takes over in a session → `openRefused`) and when nothing is loaded any more (`mediaFailed` → `closed`).
3. Downloads after the user confirms (HTTPS transport + `tar`), SHA-256 checked, into Application Support (`LANTERNA_MODELS_DIR` overrides); the engine only exists for Apple Silicon.
4. `SpeechUI.settings()` answers from a copy kept under a lock; `applying(speech:onto:)` merges the speech fields of `Settings` back into the app's current settings so a stale copy cannot overwrite other fields (`SpeechSettingsMergeTests`).
DATA: models under Application Support `Lanterna/models`, subtitles `Lanterna/subtitles` (core `Dirs::resolve`); settings as on Windows (`speech_model`, `speech_language`, `speech_turbo_rtf`, `translation_choice`, `translate_auto`, `translate_never_ask`, `credentials_cleaned`).
CONTRACT: UniFFI records and enums in `speech_ctl/types.rs` (`SpeechMessage`, `SpeechFail`, `SpeechAnswers`, `SpeechMenuState`, `SpeechSeverity`); the bridge rules are in integrations/uniffi-bridge. Texts reach Rust as the key map above; adding a question text means adding its key to `coreTexts` and the i18n files.
RULES:
- Engines run only on Apple Silicon (Metal). `speech/gpu.rs`: two `sysctl` reads (chip name, RAM); "graphics memory" = two thirds of the RAM (`gpu_budget`, the lower bound of what Metal's recommended working set gives); Intel Macs answer none and cannot download an engine (`mac_translation_needs_apple_chip` message, also when a run finds no engine). The core debug overrides apply to the reading in debug builds.
- Translation policy is `TranslationPolicy::GpuOnly`: Light needs ≥ 2 GiB of that budget, Accurate ≥ 7.5 GiB, Auto Accurate from 10 GiB; no calibration, no processor path (`speech/models.rs`). The speech "Accurate" gate is the shared `speech_accurate_fits`.
- Children: macOS has no parent-death signal. `procs.rs` starts a small detached watchdog shell that waits until Lanterna or the child is gone and then `kill -9`s the child, only while the pid still has the recorded `ps lstart` (a reused pid is left alone).
- Local server security, the final statuses and the endings of a run are the shared ones.
- `speech/keychain.rs` deletes leftover Keychain items (generic passwords, account `Lanterna`, service `Lanterna/translation*`) once; the run is called from `macos/ffi/src/functions.rs` and flagged by `credentials_cleaned`; a failed run is retried at the next start; `LANTERNA_DEBUG_KEYCHAIN_PREFIX` must live under `Lanterna/test`.
- Engines: `whisper-server` (+ `whisper-cli`) is built with Metal by `macos/tools/build-speech-runtime.sh` (whisper.cpp ships no macOS binaries); `llama-server` is the upstream llama.cpp macOS arm64 archive; both are pinned in the catalog (integrations/external-services), and a component that is not pinned is refused before any download.
GOTCHAS:
- `SpeechHost` methods can arrive on any thread: UI code must hop to main; `castActive` is mirrored from the cast controller.
- ffmpeg for audio chunks comes from `FfmpegLocator` (the bundled `Contents/Frameworks/ffmpeg` in release builds).
- Anything cached for the translation (key, stamp) is the shared core cache; macOS adds nothing of its own.
CHANGE: new menu state or message → `speech_ctl/types.rs` + `SpeechUI.swift` + i18n keys; what happens when → core `subtitles/controller/`; processes, chip, words → `speech/`; the runs → core. Verify: `cargo test -p lanterna-ffi speech` (`speech_ctl/tests.rs` drives a real player), `swift test` (`SpeechSettingsMergeTests`).
SEE: features/speech-controller, features/speech-generation, features/speech-translation, features/speech-ui-windows, features/speech-ui-linux, integrations/uniffi-bridge, integrations/external-services, features/settings-panel-macos, features/cast-ui-macos, system/build-macos
