---
type: Agent Card
title: Translated subtitles
description: Local-only subtitle translation - Hy-MT3 model policy, the translation run loop, the chat client for llama-server on loopback, automatic translation decisions and the component installer.
tags: [speech, translation, llama, hardware, security]
status: active
source_kind: agent-written
timestamp: 2026-12-22T18:21:57+01:00
covers: [core/src/speech/translate.rs, core/src/speech/translate/**, core/src/speech/translation.rs, core/src/speech/translation/**, core/src/speech/auto_translate.rs, core/src/speech/auto_translate/**, core/src/speech/http.rs, core/src/speech/http/**, core/src/speech/install.rs, core/src/speech/install/**, core/src/speech/model_policy.rs, core/src/speech/model_policy/**]
src_hash: f40d3009f631
---
PURPOSE: show subtitles in the user's language by translating them on the PC with a local model, while watching: generated subtitles are followed as they grow, embedded and external text tracks are read once. Subtitle text never leaves the machine: the only server contacted is a `llama-server` child on loopback. The user can also let Lanterna start it automatically.
ENTRY: core/src/speech/mod.rs (re-exports `ChatClient`, `LocalHttp`, `Translated`); catalog data is core/src/speech/catalog.rs (integrations/external-services)
- run loop: `translation::run_translation(config, runtime, emit)`; the app implements `TranslationRuntime` (`client`, `server_running`, `stop_server`, `request_failed`, `is_final`, `describe_failure`)
- model policy: `model_policy::choose_translation(choice, &Capacity, TranslationPolicy)`, `availability`, `effective_choice`, `cpu_requirements`, `cpu_state`, `classify`, `to_save`
- auto decisions: `auto_translate::{needs_translation, decide, takes_over, select_cached, ...}`
- install: `install::install_components(request, backend, report, published)`
- per app: features/speech-ui-windows, speech-ui-macos, speech-ui-linux
FLOW:
1. Source: `TranslationSource::Generated { key }` (cache entry of a generation run, re-read when `Feed` says it grew) or `Track(&TrackSource)` (`source::load_cues`; ffmpeg converts non-SRT; picture tracks are refused).
2. Target: `source::translation_target(preferred languages, interface language)`; skipped when `lang::is_same_language(spoken, target)`.
3. Cache first: a complete translation (`lookup_translation`, entry `tr-<target>-<source_tag>`) is served before any hardware, model or calibration check, and does not depend on the model that made it.
4. Readiness (app): hardware reading → `choose_translation` → missing components → confirm dialog (sizes, folder; also states that an old Gemma model file will be removed) → `install_components` (verified SHA-256, staged unpack, progress) → start `llama-server` (below) → for the processor path a calibration run (`run_cpu_calibration`).
5. Loop: plans the next stretch around the playback position, `ChatClient::translate_cues_detailed` in batches of `BATCH_LINES` 10 with `CONTEXT_LINES` 2 earlier lines; a batch that does not map back (`SpeechError::BadBatch`) is redone line by line, an unmappable line keeps its original text and `done = false` so a later run retries it (`MAX_LINE_TRIES` 2); lines are committed to the cache entry and the app adds or refreshes the track (`TranslationEvent::{Phase, Progress, Covered, Track}`).
6. When the translation completes and has lines, `sidecar::save_complete` copies its SRT next to the video under the target language (naming and rules: features/speech-generation); `UpTo` and partial entries never write one.
7. End: `Complete`, `UpTo` (everything translatable is done), `Cancelled`, `Failed(MissingFfmpeg | Source | Unknown | Engine | Service(TranslateFail))`. 3 failures (`MAX_FAILURES`) or a final one stop the run; `is_final` treats HTTP 401, 403 and 404 as final on all three apps.
DATA: settings `translation_choice` (Auto/Light/Accurate), `translate_auto`, `translate_never_ask`, `translation_cpu_check` (`CpuCheck { cpu, model, secs, limit }`: saved calibration verdict per processor and model), `credentials_cleaned`. Models: Hy-MT3 1.8B Q4_K_M ("Light", 1.35 GB) and 7B Q4_K_M ("Accurate", 5.15 GB), Apache 2.0, plus `llama-server`, in the models folder.
CONTRACT: `llama-server` OpenAI-style `POST <base>/v1/chat/completions` (`chat_url`, JSON body from `chat_body`, answer read by `parse_chat_reply`: content and `finish_reason`), `GET /health`; prompt from `build_prompt` (numbered lines, ` / ` for line breaks inside a cue). Env `LANTERNA_LLAMA_SERVER` overrides the program (Linux, macOS).
RULES:
- Model policy (`model_policy.rs`):
  - Thresholds: Accurate needs a discrete GPU with ≥ 7.5 GiB (`ACCURATE_MIN_VRAM`; an "8 GB" card reports under 8 GiB); Light runs on a discrete GPU with ≥ 2 GiB; `Auto` picks Accurate on ≥ 10 GiB (`AUTO_ACCURATE_VRAM`, room for simultaneous recognition and playback), else Light on the GPU, else Light on the processor, else unavailable. Integrated GPUs count as no graphics card for translation (shared memory, often slower than the CPU).
  - A saved explicit choice that stops fitting acts as `Auto` without rewriting the setting (`effective_choice`).
  - `TranslationPolicy::CpuFallback` (Windows, Linux): the processor path needs AVX2, ≥ 4 logical processors, ≥ 4 GiB RAM and ≥ 2 GiB available (checked before any download, `cpu_requirements`), then a calibration after download: 10 fixed English lines (`CALIBRATION_LINES`) in ≤ `CALIBRATION_MAX_SECS` 20 s, remembered per CPU and model. `GpuOnly` (macOS): the engine is a Metal build, so no processor path.
  - Speech "Accurate" (whisper turbo) needs any usable GPU with ≥ 2 GiB (`speech_accurate_fits`); a saved choice that stops fitting acts as Auto.
  - Debug-only env overrides (`DebugOverrides`: `LANTERNA_DEBUG_NO_GPU`, `LANTERNA_DEBUG_VRAM_GIB`, `LANTERNA_DEBUG_CALIBRATION_SECS`) are always empty in release builds.
- Automatic translation (`auto_translate::decide`): needed = a text subtitle is shown with a known language (`und`, `mis`, `mul`, `zxx` or missing are unknown) different from the target and no track of the file is already in the target, local file, not casting. Option off → ask once per file (`asked`, `declined`; "don't ask again" = `translate_never_ask`); option on and engine ready → start by itself; engine not ready → nothing starts and no dialog appears. The original is hidden (mpv `sub-visibility` off) until the first translated lines arrive; the user's own track choice or stop sets `took_over` and nothing is reselected for that file. The automatic selection never writes the per-file remembered track. Cached translations are added at load, selected only with the option on.
- Security model of the local servers:
  - Loopback only: `llama_args_with_key` and `server_args` pass `--host 127.0.0.1`; `LocalHttp` refuses anything but plain HTTP to `127.0.0.1`, `localhost` or `[::1]` (`is_loopback_host`), so no subtitle text can go to another host.
  - API key: every translation server start generates a random 32-hex key (`generate_api_key`: `/dev/urandom`, else clock + pid + randomly seeded hasher) and passes `--api-key`; `ChatClient::with_api_key` sends `Authorization: Bearer <key>` (`/health` is exempt). Only this Lanterna's client can use the server whatever else listens on the machine; a restarted server gets a new key.
  - Port check: `start_with_fresh_port` + `confirm_port_is_ours` as for whisper (features/speech-generation): another process that took the chosen port is detected and another port is tried (3 attempts).
  - GPU pinning (`process::server_env`, `llama_args`): on the graphics card path `GGML_VK_VISIBLE_DEVICES` = the Vulkan index the hardware reading chose, for `llama-server` and `whisper-server`; the processor path passes `-ngl 0 --device none` and clears the variable, so a hybrid laptop's integrated GPU is never used by surprise.
  - Errors never put the body of an answer in logs (`describe_failure`: status + fixed reason), because a body can echo what was sent.
  - Downloads: only pinned components (size and SHA-256 in the catalog); an unpinned component is refused before the first byte; partial downloads older than 24 h are swept; free space is checked first.
GOTCHAS:
- Translation has no online service and keeps no keys: apps run a one-time cleanup of keys that older versions stored (Windows Credential Manager, macOS Keychain, Linux keyring), flagged by `credentials_cleaned`; old settings fields stay readable.
- Legacy Gemma model files are removed only after the new model is verified by SHA-256 and the run was not cancelled meanwhile (`LEGACY_TRANSLATION_FILES`).
- The translation cache is keyed by target and source tag, not by model: a saved translation is reused whatever model made it; the model id is only recorded in the entry's `.json`.
- A translated cue keeps its original timing; only the text goes to the model.
CHANGE: thresholds or new model → `model_policy.rs` (+ `model_policy/tests.rs`) and the pins in `catalog.rs`; loop → `translation.rs`; request/parse → `translate.rs`; auto rules → `auto_translate.rs` and each app's `auto*` module; new app text → i18n keys for all languages. Verify: `cargo test -p lanterna-core speech`.
SEE: features/speech-generation, features/speech-ui-windows, features/speech-ui-macos, features/speech-ui-linux, integrations/external-services (catalog, URLs, checksums), features/settings-core, features/tracks-subtitles, features/i18n
