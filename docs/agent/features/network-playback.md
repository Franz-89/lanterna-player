---
type: Agent Card
title: Direct network sources
description: HTTP and HTTPS playback, address identity in recents and resume, and stream preview eligibility.
tags: [network, playback, address]
status: active
source_kind: agent-written
timestamp: 2026-12-20T13:43:43+01:00
covers: [core/src/media/address.rs]
src_hash: 6190d7c9d841
---
PURPOSE: open a direct HTTP(S) media source, including HLS or DASH, with the same playback and library controls as a local source.
ENTRY: `media::address::parse`, `Player::open_address` → `Shared::load_address`. Windows `App::prompt_address` / `paste_address` → `Engine::open`.
FLOW:
1. Validate and trim the input. Preserve the address as supplied for library identity. Normalize the scheme for the mpv request.
2. Open in mpv without local scanning or a folder playlist. Keep the requested identity across network redirects.
3. `ResumeStore` and `RecentList` use the exact address. Resume needs a positive duration and seeking beyond the stream cache.
4. Playback errors reach the Windows OSD through `PlayerListener::on_address_error`. The app returns to the empty state when playback fails.
DATA: `FileCtx::address`; `PlaybackState::{address_seekable,address_preview}`; URL keys in `resume.json` and recent entries in `recent.json`.
RULES:
- Direct input accepts HTTP and HTTPS only. TLS peer verification is enabled. yt-dlp is disabled.
- A finite, fully seekable, non-adaptive source is eligible for seek and taskbar previews. Adaptive manifests can expose a finite live window, so they use the iconic taskbar representation and omit seek frames. Recent address rows omit thumbnail I/O.
- Logs show the addressed host and path without user info, query or fragment in the opening line. Playback logs show the loaded speed and negotiated audio mode.
- Windows supplies the input, recents and OSD flows. macOS and Linux have the core API with open UI gaps.
CHANGE: address validation or preview eligibility → `media::address`; open/failure flow → core player and Windows engine; bundle support → libmpv build. Verify the HTTP resume test with a network-enabled libmpv.
SEE: features/playback-engine, features/resume-recent, features/dialogs, features/thumbnails, features/platform-services, system/release-ci, domain/parity-matrix
