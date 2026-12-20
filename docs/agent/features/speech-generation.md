---
type: Agent Card
title: Generated subtitles (speech recognition)
description: The shared engine of the Generate subtitles feature - whisper-server client, chunk planner, SRT cache, run loop, language detection, model pick and the local server safety checks.
tags: [speech, whisper, subtitles, cache]
status: active
source_kind: agent-written
timestamp: 2026-12-20T21:50:00+01:00
covers: [core/src/speech/whisper.rs, core/src/speech/whisper/**, core/src/speech/process.rs, core/src/speech/process/**, core/src/speech/runtime.rs, core/src/speech/runtime/**, core/src/speech/generation.rs, core/src/speech/generation/**, core/src/speech/planner.rs, core/src/speech/planner/**, core/src/speech/srt.rs, core/src/speech/srt/**, core/src/speech/cache.rs, core/src/speech/cache/**, core/src/speech/coord.rs, core/src/speech/coord/**, core/src/speech/events.rs, core/src/speech/events/**, core/src/speech/source.rs, core/src/speech/source/**, core/src/speech/lang.rs, core/src/speech/lang/**, core/src/speech/mod.rs]
src_hash: 95afd80c226c
---
PURPOSE: turn the audio of a local video into subtitles on the user's PC (whisper.cpp), ahead of the playback position, so a film with no subtitles can be watched. Core holds the pure and std-only parts; each app starts the process, downloads, asks questions and adds the track to mpv.
ENTRY: core/src/speech/mod.rs (module list, `SpeechError`, re-exports `SubtitleCache`, `cache_key`, `Cue`, `Transcript`); per-app worker: `windows/src/speech/worker.rs`, `linux/src/speech/worker.rs`, `macos/ffi/src/speech/worker.rs`
- loop: `generation::run_generation(config, runtime, emit)`; the app implements `GenerationRuntime` (`start_server`, `stop_server`, `fallback_to_cpu`, `extract`, `transcribe`)
- cache lookup on file open: `generation::lookup_generation_cache`
FLOW:
1. App worker (`Preparing`): reads hardware, `effective_speech_choice` + `pick_model(choice, gpu, turbo_rtf)` → `WhisperModel::{Turbo, Small}`; missing components → confirm dialog with sizes → download (features/speech-translation `install`); resolves the engine (below).
2. `run_generation`: opens the cache entry (`SubtitleCache::open`, key from file path, size, mtime, audio track and language tag) and claims it (`coord::Claim`), so only the newest run writes.
3. Loop: `planner::next_chunk` picks 30 s (`CHUNK_SECS`) ahead of the position (start `BACKTRACK_SECS` 2 s before it, first `LOOKAHEAD_SECS` 300 s, then the rest so the cache ends complete) → `extract` (ffmpeg → 16 kHz mono WAV, 120 s limit, retried once) → `transcribe` (`whisper::transcribe` POST `/inference`, 300 s limit) → `add_chunk` (SRT + JSON sidecar saved atomically) → `GenerationEvent::{Phase, Progress, Track, Measured}`.
4. Language: detected per chunk until the user fixes one (setting `speech_language`) or `LANGUAGE_VOTES` (3) confident chunks agree; a detection counts only when probability ≥ `MIN_LANGUAGE_PROBABILITY` 0.7 and the chunk has ≥ 24 characters (`Transcript::confident_language`). The settled language is locked in the entry.
5. When the part ahead is done the run waits (`Waiting`, polls `WAIT_STEP` 250 ms) and stops the server after `IDLE_STOP_SECS` 60 s; the server restarts on demand when the planner finds new work. First request failing → `fallback_to_cpu` and a second try on the processor.
6. Outcome: `Complete`, `Cancelled`, `Failed(Engine | Disk | Unknown)`; 3 chunks in a row whose audio cannot be extracted end the run.
DATA: on disk `<subtitles_dir>/<key>.srt` (what mpv loads) and `<key>.json` (version 1: covered ranges, language, model); `default_subtitles_dir()` = `<local data>/Lanterna/subtitles`. A translation is a second entry with another key (`cache_tag`, `translation_cache_tag`). Settings: `speech_model` (`ModelChoice` Auto/Accurate/Fast), `speech_language`, `speech_turbo_rtf` (measured speed of the turbo). Models in `default_models_dir()` (`Lanterna/models`).
CONTRACT: whisper.cpp `whisper-server` endpoints `/inference` (multipart: file, `response_format=verbose_json`, optional language) and `/health` (else `/`); catalog pins and URLs: integrations/external-services. Env: `LANTERNA_WHISPER_SERVER` (engine program override), `LANTERNA_MODELS_DIR` on Linux and macOS (models folder), `LANTERNA_DEBUG_NO_GPU`, `LANTERNA_DEBUG_VRAM_GIB` (debug builds only).
RULES:
- Shared subtitle extraction can report cue timestamps from ffmpeg's stdout during conversion. Audio sync maps these timestamps to its extraction stage.
- Engine resolution on Linux and macOS (`runtime::resolve`, first match wins): `LANTERNA_WHISPER_SERVER`; `whisper-server` beside the executable (the Flatpak ships one, CPU only); the engine downloaded into the models folder (never inside the Flatpak); `whisper-server` on `PATH` (absolute entries only, so the current folder never supplies the engine); else download the pinned component, except in the Flatpak (`in_flatpak`). Windows has one pinned engine in the models folder.
- Local servers are loopback only: `server_args` passes `--host 127.0.0.1 --port <p>`; the client (`core/src/speech/http.rs`) connects to `127.0.0.1:<port>` only. whisper-server has no API key option, so the protection is the loopback bind plus the port check.
- Port check: the port is chosen before the child binds it (`free_port`), so `start_with_fresh_port` retries up to `PORT_ATTEMPTS` 3 times; after the health check `confirm_port_is_ours` accepts the port only if the child is still alive after a settle time (300 ms) and something holds the port (a child that lost the bind race quits, and an impostor answering the health check would otherwise be trusted).
- Children die with Lanterna (`ManagedChild`, per platform): Windows job object, Linux `PR_SET_PDEATHSIG`, macOS a watchdog shell. Thread count `thread_count(logical)` = logical / 2 clamped 2..8; processor path adds `-ng`.
- Hallucinations whisper invents on silence or music (`HALLUCINATIONS`, such as "Thank you.") are dropped from every transcript.
- Only one run writes an entry (`Claim::write`); a stopped or replaced run can never overwrite newer text. `Feed` tells following translations that text grew or was redone (`redone` ranges).
- Casting cancels generation (disk, ffmpeg and GPU are shared) and it does not restart by itself.
GOTCHAS:
- `PR_SET_PDEATHSIG` fires when the spawning thread ends, so the worker thread that starts a Linux child must outlive it or kill it first.
- The cache key includes mtime and size: editing or re-saving the video starts a new entry.
- `selected_audio_stream` resolves the selected internal audio track and its audio-stream index for intro marking. `audio_stream_index` exposes the index alone for speech.
- Picture subtitles (PGS, VobSub, DVB, xsub) have no text (`is_image_codec`); they cannot feed a translation.
CHANGE: loop behaviour → `generation.rs` (+ `generation/tests.rs`); chunk policy → `planner.rs`; cache format → `cache.rs` (bump `SIDECAR_VERSION`); engine search → `runtime.rs`; process/port rules → `process.rs`. Every app implements `GenerationRuntime`: re-check the three workers when the trait changes. Verify: `cargo test -p lanterna-core speech`.
SEE: features/speech-translation, features/speech-ui-windows, features/speech-ui-macos, features/speech-ui-linux, integrations/external-services (catalog, pins, downloads), features/tracks-subtitles, features/cast-ui-windows (cancels speech)
