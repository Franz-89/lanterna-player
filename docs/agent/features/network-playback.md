---
type: Agent Card
title: Direct network sources
description: HTTP and HTTPS playback, address identity in recents and resume, and stream preview eligibility.
tags: [network, playback, address]
status: active
source_kind: agent-written
timestamp: 2026-12-21T17:03:30+01:00
covers: [core/src/media/address.rs]
src_hash: 34191510d08d
---
PURPOSE: open a direct HTTP(S) media source, including HLS or DASH, with the same playback and library controls as a local source.
ENTRY: `media::address::parse`, `Player::open_address` → `Shared::load_address`. Windows `App::prompt_address` / `paste_address` → `Engine::open`.
FLOW:
1. Trim and validate typed or pasted input up to 8 KiB. Preserve the address as supplied for library identity. Normalize the scheme for the mpv request.
2. Open in mpv with `address::load_options`, without local scanning or a folder playlist. Keep the requested identity across network redirects.
3. Resume needs a positive duration and seeking beyond the stream cache.
4. Playback errors reach the Windows OSD through `PlayerListener::on_address_error`. The default forwards to `on_error`. The Windows app returns to the empty state when playback fails.
DATA: `FileCtx::address`; `PlaybackState::{address_seekable,address_preview}`. Recents and `resume.json` key on the full address, including any credentials, query and fragment.
RULES:
- Direct input accepts HTTP and HTTPS only. TLS peer verification is enabled. yt-dlp is disabled.
- Address loads in both mpv instances allow FFmpeg protocols `http,https,tcp,tls,crypto` through the stream and demuxer options. The stream option covers the request and its redirects. FFmpeg uses the demuxer whitelist for HLS segment and key opens and DASH fragment opens. mpv disables unsafe playlists and inherits these options when expanding playlist entries. Local loads keep their normal options.
- Main playback and thumbnails share a 15 s network I/O timeout.
- A finite, fully seekable, non-adaptive source is eligible for seek and taskbar previews. Thumbnail address jobs disable nested references. Adaptive manifests can expose a finite live window, so they use the iconic taskbar representation and omit seek frames. Recent address rows omit thumbnail I/O.
- The opening log line and Statistics panel and clipboard report use `address::log_label` to omit address user info, query and fragment. Playback logs show the loaded speed and negotiated audio mode.
- Display names (window title, file-name OSD, recents, playlist) come from `address::display_name`: last path segment, else host, never user info, query or fragment, no percent-decoding. `address::stream_title` drops an mpv `media-title` that is derived from the address and keeps real stream metadata titles.
- Windows supplies the input, recents and OSD flows. macOS and Linux have the core API with open UI gaps.
CHANGE: address validation, per-load options or preview eligibility → `media::address`; open/failure flow → core player and Windows engine; bundle support → libmpv build (Windows `libmpv/build-libmpv.sh`, macOS `macos/tools/build-deps.sh`, Linux Flatpak manifest: all three enable the same protocols, HLS/DASH demuxing and the `spdif` muxer; the TLS library differs, SChannel, Secure Transport, GnuTLS, and every build gets certificate checking from core's `tls-verify=yes`). Verify HTTP resume and HLS segment rejection with a network-enabled libmpv.
SEE: features/playback-engine, features/resume-recent, features/dialogs, features/thumbnails, features/platform-services, system/release-ci, domain/parity-matrix
