---
type: Agent Card
title: External services
description: Every outside source Lanterna downloads from or talks to: the GitHub releases feed, pinned speech engines and models, the bundled ffmpeg, local engine servers, and the legacy credential stores it cleans.
tags: [network, downloads, catalog, github, huggingface]
status: active
source_kind: agent-written
timestamp: 2026-12-22T16:11:23+01:00
covers: [core/src/speech/catalog.rs, core/src/speech/catalog/tests.rs]
src_hash: 6aa05fc57684
---
PURPOSE: One list of what leaves the machine or is fetched from outside, and how each piece is pinned, verified and stored. Subtitle generation and translation run locally: the only network use is downloading components (after the user confirms), the Windows update check, and casting to a TV on the LAN.
ENTRY: `core/src/speech/catalog.rs` (pinned components, model policy enums, models folder); install flow `core/src/speech/install.rs` (`install`, `InstallBackend`); downloads `core/src/common/download.rs` (`fetch_verified`, Linux/macOS) and `windows/src/updates/download.rs` (Windows); updates `windows/src/updates/update.rs`
FLOW:
1. Components (catalog `Component`: id, kind Engine/Model/TranslationEngine/TranslationModel, file name, URL, size, SHA-256, `zip` = archive to extract, subfolder, marker file): the app asks `missing_components(...)`, shows the size, the user confirms, then the install runs.
2. Install (`speech::install`): remove stale `.part` files, download each missing component to a partial file with progress and cancellation, check size and the full SHA-256, rename into place; archives are extracted to a staging folder and published by rename only when the marker file (`whisper-server[.exe]`, `llama-server[.exe]`) exists; the old folder is set aside first and put back if the rename fails, so an engine is never left half replaced. After an archive is unpacked its folder gets `.component` holding the pinned SHA-256: `Component::installed` is false when that record names another archive (the engine is downloaded again through the usual confirmation), and true when there is no record (an engine installed before the record keeps working, also offline). Errors: Unavailable (not pinned), Cancelled, Network, Disk, Corrupt, Extract.
3. Transport per platform: Windows WinHTTP (`windows/src/updates/download.rs`, also used for the update feed); Linux and macOS `ureq` + rustls (`ring`, bundled web roots) behind core feature `https-download`; redirects are followed only to `https` addresses (GitHub and Hugging Face redirect to CDNs). Extraction: zip on Windows, `.tar.gz` on Linux and macOS (backends in `windows/src/speech/install.rs`, `linux/src/speech/install.rs`, `macos/ffi/src/speech/install.rs`).
4. Run: the app starts `whisper-server` / `llama-server` as child processes bound to 127.0.0.1 on a free port; the translation server gets a random `--api-key` (`speech::process::generate_api_key`) and the client sends `Authorization: Bearer`; only loopback hosts are ever contacted (`is_loopback_host`).
5. Updates (Windows only): `GET https://api.github.com/repos/Franz-89/lanterna-player/releases/latest` (feed, max 1 MiB, at most once per 24 h, a lock prevents parallel checks); skips drafts and prereleases; takes the asset named exactly `Lanterna-Setup-<x.y.z>-x64.exe` (max 200 MiB) and its GitHub `digest` (`sha256:<hex>`); downloads, verifies the SHA-256 with BCrypt, and installs silently on exit. Env `LANTERNA_UPDATE_FEED` (URL) and `LANTERNA_UPDATE_VERSION` override for tests. macOS and Linux have no update check (Flatpak and DMG updates are manual).
DATA:
- Pinned in the catalog: Windows speech engine `whisper-runtime-x64.zip` from this repository's `whisper-runtime-<n>` service release; whisper models `ggml-large-v3-turbo-q5_0.bin` (accurate) and `ggml-small-q5_1.bin` (fast) from Hugging Face `ggerganov/whisper.cpp` at a fixed revision; `llama-server` from the upstream `ggml-org/llama.cpp` release (Windows Vulkan zip, macOS arm64 `.tar.gz`); translation models `Hy-MT3-1.8B-Q4_K_M.gguf` (Light) and `Hy-MT3-7B-Q4_K_M.gguf` (Accurate) from Hugging Face `tencent/Hy-MT3-*-GGUF` at fixed revisions (Apache-2.0); Linux x86_64/aarch64 and macOS arm64 engines from `whisper-runtime-<n>` releases built by CI (system/release-ci). Linux engines come from this repository's service release (`linux_release_url!`); the Flatpak never downloads the engine, it builds `whisper-server` into the app (system/build-linux).
- Lists: `COMPONENTS` (Windows), `LINUX_COMPONENTS`, `MACOS_COMPONENTS`; `whisper_runtime()` / `llama_runtime()` pick the entry for the host OS and CPU (Windows x64, Linux x86_64/aarch64, macOS arm64; anything else: none); `find(id)`.
- Models folder `default_models_dir()`: `<local data dir>/Lanterna/models` (`%LOCALAPPDATA%` on Windows so large files do not roam) with subfolders `whisper-runtime`, `whisper`, `llama-server`, `translation`.
- Model choice: `ModelChoice` Auto/Accurate/Fast (`auto_model`: turbo when measured speed >= `TURBO_MIN_RTF` 2.0x real time, else small); `TranslationChoice` Auto/Light/Accurate decided from GPU memory and a CPU check (`CpuCheck`).
- ffmpeg (casting, audio extraction for subtitle generation, embedded subtitle extraction): Windows `ffmpeg.exe` next to the exe (libmpv asset), macOS `Contents/Frameworks/ffmpeg` (built by `macos/tools/build-deps.sh`), Linux `/app/bin/ffmpeg` in the Flatpak or `ffmpeg` beside the exe or on `PATH` (`linux/src/cast/network.rs` `find_ffmpeg`); without it files the TV plays natively still cast and embedded-text subtitles cannot be read.
- Legacy credential stores (the online translation services were removed; keys they stored are deleted once; the setting `credentials_cleaned` records that it ran): Windows Credential Manager (`windows/src/speech/credential.rs`, targets under `Lanterna/translation`), macOS Keychain (`macos/ffi/src/speech/keychain.rs`, `clean_saved_keys`), Linux Secret Service via libsecret (`linux/src/speech/keyring.rs`). No API key is stored any more. Legacy Gemma translation model files are deleted only after a replacement model is verified (`cleanup_legacy`).
CONTRACT:
- `Component::is_pinned` requires a size and a 64-hex SHA-256; the app refuses to download anything else. A new engine release therefore needs URL, size and hash in the catalog in the same change as the CI tag.
- Release asset name and digest are the update contract with `.github/workflows/release.yml` (system/release-ci).
- Speech features need the pinned engines only; nothing else is installed at run time.
RULES:
- Verify full SHA-256 before use; a size-only check is accepted for "already installed" model files (hash was verified when downloaded).
- Never contact a non-loopback host for translation or recognition; all text and audio stay on the machine.
- Downloads start only after explicit user confirmation, with the total size shown.
- Models folder is user data: "remove all" deletes everything under it (`remove_all`), a missing folder is not an error.
GOTCHAS:
- Hugging Face and GitHub URLs contain a commit hash or tag: a model update is a catalog edit with new size and hash, not a URL-only change.
- The macOS llama archive keeps everything in one top folder, which the app strips when unpacking.
- Linux and macOS ship no certificate store of their own: TLS trusts the bundled web roots (`rustls-webpki-roots`), not the system store.
CHANGE: new model/engine → `Component` const + list entry in `core/src/speech/catalog.rs`, platform install backend only if the archive type differs, strings for its name; tests in `core/src/speech/catalog/tests.rs` pin component counts and revisions. New engine build → tag `whisper-runtime-<n>`, then copy size and SHA-256 from `SHA256SUMS`. Verify with `cargo test -p lanterna-core --lib speech::catalog`.
SEE: system/release-ci, features/speech-translation, features/speech-generation, features/windows-updates, features/speech-ui-windows, features/speech-ui-macos, features/speech-ui-linux, integrations/dlna-upnp
