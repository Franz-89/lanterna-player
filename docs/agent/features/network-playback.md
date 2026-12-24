---
type: Agent Card
title: Direct network sources
description: HTTP and HTTPS playback, address identity in recents and resume, and stream preview eligibility.
tags: [network, playback, address]
status: active
source_kind: agent-written
timestamp: 2026-12-23T16:45:01+01:00
covers: [core/src/media/address.rs, macos/ffi/src/address.rs, macos/Tests/LanternaTests/network/**]
src_hash: aa08fe2ccd7b
---
PURPOSE: open a direct HTTP(S) media source, including HLS or DASH, with the same playback and library controls as a local source.
ENTRY: `media::address::parse`, `Player::open_address` → `Shared::load_address`. Windows `App::prompt_address` / `paste_address` → `Engine::open`. macOS File ▸ Address… (⌘L) → `AppDelegate.openAddressSheet` (`AddressDialog` sheet), ⌘V → `AppDelegate.pasteAddress`, both → `openAddress`. Linux `Inner::{address_dialog, paste_address, open_address_input}` (`linux/src/dialogs/address.rs`) → `Controller::open` (`open_now` sends a single address path to `Player::open`).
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
- Windows and macOS supply the input, recents and OSD flows. macOS parses through `parseAddress` (FFI over `media::address::parse`), shows names with `SourceName.display` and refuses the input with the same invalid-address notice; core `on_address_error` reaches `AppDelegate` as the network notice. The system recent-documents list (shared with Finder) never gets an address because it would keep the credentials; the app's own recents do, as in core. Address rows have no covers or thumbnails, and Now Playing asks for its picture only once `address_preview` is true for the load (no second connection otherwise); the cast menu and button are off for an address; seek previews only follow `address_preview`.
- Linux: Open ▸ Address… (Ctrl+L, `adw::AlertDialog` with an entry), Ctrl+V reads the clipboard with `read_text_async` unless a text field has the keyboard, only http/https pass (`address_to_open`), everything else shows `AddressInvalid`; a failed open (`cannot open address`, `cannot play network address`) shows `AddressFailed` and returns to the empty state. Names come from `address::display_name` (title, playlist, recents, screenshot, MPRIS); MPRIS shows `log_label`; recents rows make no thumbnails or art for addresses; seek thumbnails need `address_preview` for the current load (`media_preview_allowed`). The command line and forwarded launches accept addresses and report unsupported URIs by scheme only. Linux has no link drag (Windows has none).
- Linux: an address among files is not part of their playlist: the files open and core's `OpenNotice` text shows as a warning (`Raw::OpenNotice`; loading and playback untouched), as it does for several addresses, which open the first. While a dialog is open (`dialog_blocks_keys`) shortcuts do nothing; a clipboard answer is dropped when `Controller::open_serial` moved since the paste began (any open, the dialog or another paste). The TV button is hidden for an address and `start_cast` ignores it. An audio address asks for no cover; the cover job of core also loads a remote source with the restricted options. mpv log lines are redacted by `address::redact_text`, playlist names of an address use `display_name` only.
- App Transport Security does not apply to addresses on macOS: libmpv opens its own sockets.
CHANGE: address validation, per-load options or preview eligibility → `media::address`; open/failure flow → core player and Windows engine; bundle support → libmpv build (Windows `libmpv/build-libmpv.sh`, macOS `macos/tools/build-deps.sh`, Linux Flatpak manifest: all three enable the same protocols, HLS/DASH demuxing and the `spdif` muxer; the TLS library differs, SChannel, Secure Transport, GnuTLS, and every build gets certificate checking from core's `tls-verify=yes`). Verify HTTP resume and HLS segment rejection with a network-enabled libmpv.
SEE: features/playback-engine, features/resume-recent, features/dialogs, features/thumbnails, features/platform-services, system/release-ci, domain/parity-matrix
