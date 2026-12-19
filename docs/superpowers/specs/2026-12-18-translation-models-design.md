# Translation models, hardware checks and local-only translation — design

Date: 2026-12-18. Status: approved behaviour, awaiting the plan. Builds on
`2026-12-18-auto-translate-subtitles-design.md` (automatic translation), on the same branch.

## Intent

Translation becomes entirely local and fits the PC it runs on. Lanterna knows what the PC can do
(graphics card, its memory, the processor), picks the best model for it, lets the user choose from a
closed list, and never sends subtitle text anywhere. The website will lead with "everything happens on
your PC, no data leaves it" (a separate task, after this one).

## Evidence behind the choices (comparison run on 2026-12-18)

120 English cues (60 from *21*, 60 from *300* with a human Italian reference), Lanterna's own prompt,
batches of 10 with 2 context lines, RX 6700 XT, pinned Vulkan `llama-server`. Results in
`C:\WebDev\lanterna-models\candidates\` (side-by-side.md, results\).

| Model | Download | VRAM | s / 10 lines (GPU) | correct / minor / error |
|---|---|---|---|---|
| Gemma 3 4B QAT Q4_0 (current) | 2.5 GB | 3.0 GB | 2.2 | 82 / 30 / 8 |
| TranslateGemma 4B Q4_K_M | 2.5 GB | 3.0 GB | 2.4 | 83 / 28 / 9 |
| Hy-MT3 1.8B Q4_K_M | 1.35 GB | 1.6 GB | 1.75 | 91 / 25 / 4 |
| Hy-MT3 7B Q4_K_M | 5.15 GB | 5.4 GB | 3.5 | 110 / 7 / 3 |
| Gemma 4 12B QAT Q4_0 (thinking off) | 7.0 GB | 8.1 GB | 5.0 | 111 / 8 / 1 |

Hy-MT3 1.8B on the CPU only (Ryzen 5 3600, 6 threads): ~11.3 s per 10 lines. Hy-MT3 is Apache 2.0
(no terms to show). Gemma 4 12B returns empty answers unless thinking is disabled, is 40% slower than
Hy-MT3 7B for one more correct line in 120: not included. Only EN→IT was measured.

## Goals

- Local translation only: the online services (OpenAI, Gemini, Claude, Ollama, LM Studio, other) are
  removed from the app.
- Two translation models, Hy-MT3 1.8B and Hy-MT3 7B, replacing Gemma 3 4B.
- Lanterna reads the graphics card (name, kind, memory) and checks the processor, and only offers what
  the PC can run.
- A closed list "Translation model": Automatic / Light / Accurate, with unavailable entries explained.
- The speech model "Accurate" is gated by graphics memory too.

## Non-goals

- Other model families (Gemma 4, TranslateGemma, EuroLLM, Index-Translate…): not now.
- Checking in the installer: the checks run in the app, at first use and in the settings.
- Translation quality work on prompts (the comparison found Lanterna's prompt fine for Hy-MT3).
- The website page (next task).

## Anti-goals

- Downloading a model the PC cannot run.
- A translation that falls behind the film so much it is useless, with no explanation.
- Any subtitle text leaving the PC.
- Leaving users' saved API keys behind in Windows Credential Manager after the online services are gone.

## Hardware reading

- Once per session, on a background thread (extend `windows/src/speech/gpu.rs`): through Vulkan, the
  device name, its kind (discrete / integrated / none) and the size of its largest `DEVICE_LOCAL`
  memory heap (`vkGetPhysicalDeviceMemoryProperties`). With several devices, the discrete one with
  the most memory. Through Win32: logical processor count, total and available RAM
  (`GlobalMemoryStatusEx`), AVX2 support (`IsProcessorFeaturePresent(PF_AVX2_INSTRUCTIONS_AVAILABLE)`).
- Integrated GPUs are treated as "no graphics card" for translation (their memory is shared and
  llama.cpp on them is often slower than the CPU); the speech recognition keeps today's rule.
- The settings show one informative line, e.g. "Graphics card: AMD Radeon RX 6700 XT · 12 GB" or
  "No graphics card for AI: translation runs on the processor".

## Translation models

- Catalog entries (pinned like the others: URL at a fixed revision, size, SHA-256 from the Hugging Face
  API `lfs.oid`):
  - `hy-mt3-1.8b-q4_k_m`: `tencent/Hy-MT3-1.8B-GGUF` at `02969629feae5b30a9c084179517a5de188f8862`,
    `Hy-MT3-1.8B-Q4_K_M.gguf`, 1,348,432,160 bytes.
  - `hy-mt3-7b-q4_k_m`: `tencent/Hy-MT3-7B-GGUF` at `4447cb3fa166b0a9b7219fe942a7fa979ac46423`,
    `Hy-MT3-7B-Q4_K_M.gguf`, 5,145,531,232 bytes.
  - The Gemma 3 4B entry and its terms link are removed. `llama-server` stays as pinned today.
- Requirements (device-local heap as Vulkan reports it; an "8 GB" card reports slightly under 8 GiB):
  Accurate (7B) can be chosen on a discrete GPU with ≥ 7.5 GiB. Light (1.8B) runs on a discrete GPU
  with ≥ 2 GiB, otherwise on the CPU if the processor check passes.
- **Automatic** (default): 7B on the GPU when the heap is ≥ 10 GiB (room for 7B 5.4 GB + speech
  recognition ~1.5 GB + mpv and the desktop, since automatic translation of generated subtitles runs
  both at once), else 1.8B on the GPU when it fits, else 1.8B on the CPU when the processor check
  passes, else local translation is unavailable. On 8 GB cards Accurate is a manual choice, with the
  hint "may slow down while subtitles are being generated".
- Manual choices that do not fit stay visible but cannot be selected, with the reason in the row's hint
  ("Needs a graphics card with 7 GB"); a saved choice that no longer fits (card changed) falls back to
  Automatic.
- `llama-server` arguments: GPU as today (`-ngl 99`); CPU path `-ngl 0 -t <physical-ish threads>`
  (same thread rule as whisper's `thread_count`).
- Migration: a Gemma model file found in the models folder is removed when the new model has been
  downloaded and verified (the download confirmation says so: "the old translation model, 2.5 GB, will
  be deleted"). The settings "space used" keeps working.

## Processor check

- **Before downloading** (CPU path only): AVX2 present, ≥ 4 logical processors, ≥ 4 GiB total RAM and
  ≥ 2 GiB available. If any fails: no download; local translation is unavailable on this PC, with a
  message that says which requirement is missing.
- **After downloading, before the first real use** (CPU path only): a calibration run — a fixed built-in
  batch of 10 English lines translated into the target language with the real prompt. Pass if it takes
  ≤ 20 s (the user's Ryzen 5 3600 needs ~11 s; 10 subtitle lines usually cover close to a minute of
  film, and the speech recognition may share the processor). The result is remembered in the settings
  with the CPU name and the model id, so it runs once per PC/model; it can be re-run from the settings.
- A failed calibration: local translation is unavailable on this PC; the message says it was too slow
  and offers to delete the downloaded model (default: delete). The automatic-translation option turns
  off if it was being enabled.
- The GPU paths have no calibration (measured: 1.75–3.5 s per 10 lines).

## Removing the online services

- Remove the translation engine choice (`TranslationEngine` and the Local/Online row), the service row
  and dialog (`windows/src/translation_dialog.rs`), service presets, the "only the text is sent" notice
  and its setting, the online branches of the translation worker and of the automatic flow, and the
  strings that only they use (all ten languages).
- Old `settings.toml` files with the removed fields must still load (serde ignores or defaults them).
- **Saved keys:** at first start after the update, delete every key Lanterna stored in Windows Credential
  Manager (`windows/src/credential.rs`), then remove that module. Log how many were deleted; no dialog.
- The local `llama-server` client (OpenAI-compatible HTTP to 127.0.0.1) stays: it is how the local model
  is used. Only 127.0.0.1 addresses are ever contacted for translation.
- Full removal list (from the builder check), besides the above:
  - `core/src/speech/service.rs` and its `pub mod`; `ChatClient.api_key`, `tuned`, `chat_body_with`,
    the `/openai` branch of `chat_url`; the online-only `TranslateFail` variants (`KeyRefused`,
    `Forbidden`, `NoModel`, `Limit`, `Address`) and their texts in `describe_failure`.
  - `TFail::Setup`, `Backend::Online`, `NoticeAccepted`, `setting_up`, `auto_setup_done`,
    `EnableAction::Setup`, `Config.online`, `AutoUi.online`, the `Form` threaded through
    `TranslateEvent::Readiness` / `SetupDone`; the online-only `post_json` of `WinHttpTransport`
    (`windows/src/download.rs`) if nothing local uses it.
  - `failure_text` moves out of `translation_dialog.rs` (the local path uses it) before that file goes.
  - Settings fields `translation_service`, `translation_address`, `translation_notice`,
    `translation_engine`, and the old `translation_model: Option<String>` (online model ids): left
    unread so old files still parse (a parse failure resets the whole file, `settings.rs`). The new
    choice uses a new field name.
  - Strings in all ten `shared/i18n/*.toml` that only the online path uses; rewrite
    `translation_no_gpu` (it points to the online service), `translation_confirm_download` (Google and
    the Gemma terms) and rename the `translation_component_model` text (Gemma 3 4B).
  - `windows/installer/THIRD-PARTY-NOTICES.txt`: remove the Gemma terms, add the Hy-MT3 Apache 2.0 entries.
    `docs/verifiche-utente.md`: drop the online-key checks. Past release notes are not edited.
  - Tests that pin the removed behaviour are removed or rewritten with it (settings panel row order,
    `llama_args`, catalog pinned revisions and component count, settings defaults, chat-body tests,
    `service.rs` and `translation_dialog.rs` tests).
- No migration for users who had the online engine and `translate_auto = true`: automatic translation (3.U) is unreleased (the released 0.7.1 has neither `translate_auto` nor `translate_never_ask`), so no such cohort exists.
- The Credential Manager cleanup: a small function kept for it (enumerate with `CredEnumerateW` under
  `Lanterna/translation/` and delete each, plus the exact legacy target `Lanterna/translation`), run once; a settings flag records that it ran. The rest of
  `credential.rs` goes.
- Settings rows' `RowId` discriminants are stable UI Automation ids: removed ids are not reused.

## Settings (Subtitles section)

- "Graphics card" (informative, no control).
- "Translation model": segmented Automatic / Light / Accurate, with hint (sizes, where it runs, or why a
  choice is unavailable).
- "Processor check" action (only when the CPU path applies): shows the last result ("11 s per 10 lines:
  OK") and a button to run it again.
- "Generated subtitles model" stays (Automatic / Accurate / Fast). Automatic keeps today's rule
  (`pick_model`, including the integrated-GPU speed test). The only new gate: Accurate cannot be chosen
  when there is no GPU or the GPU's heap is under 2 GiB (today it would run turbo on the CPU, far below
  real time), with the reason as hint. A saved Accurate that no longer fits behaves as Automatic; an
  already downloaded turbo model stays on disk (deletable from the settings as today).
- "Translate subtitles automatically" stays; its hint about online credit is replaced (e.g. "Everything
  stays on this PC").

## Automatic translation flow changes

- `engine_ready` becomes: the chosen/automatic model is installed and runnable here (GPU fits, or CPU
  check passed). The "Yes" flow: if local translation is unavailable on this PC, explain why and turn
  the option off; otherwise download (with confirmation), calibrate on the CPU path, then translate.
- The question is not asked at all on a PC where local translation is known to be unavailable.

## Docs

- `docs/windows-app-spec.md`, `docs/core-spec.md` where they describe translation; the plan (3.U notes
  and the new subphase); release notes come with the next release, not here.

## Calls made after the builder check

- **Which GPU the servers use:** the device chosen by the hardware reading is the one `llama-server` and
  `whisper-server` use (`GGML_VK_VISIBLE_DEVICES=<index>` in their environment, or the server's own
  device flag if the pinned build has one). The CPU path keeps every GPU out (`-ngl 0` plus
  `--device none`, or an empty device list), so a hybrid laptop's integrated GPU is never used by
  surprise.
- **Translation cache:** stays keyed by target and source, not by model. A saved translation is reused
  whatever model made it (no repeat work); the model id is written into the cache's `.json` for later use.
- **Unavailable choices:** shown greyed and not selectable (the segmented control gains disabled
  entries, reported as not enabled to UI Automation), reason in the hint. Not hidden: the user sees what
  a better card would give.
- **Calibration result:** remembered (CPU name, model id, seconds) until the user runs it again or the
  CPU name changes. A failure needs a new outcome in the enable flow (it turns the option off, like a
  declined download) and a two-button dialog "Delete the model" (default) / "Keep it".
- **Hy-MT3 license:** checked at the source, `Tencent-Hunyuan/Hy-MT3/LICENSE.txt`: Apache-2.0 with "no
  additional restrictions"; the GGUF repos declare apache-2.0.

## Left to the builder

- Exact thresholds' constants placement, Vulkan structs, thread rule details, wording of the messages
  (English source; other languages by Codex), how the calibration batch is stored (a const in the code).
- Whether the "Processor check" row is an `Action` row or part of the model row's hint.
