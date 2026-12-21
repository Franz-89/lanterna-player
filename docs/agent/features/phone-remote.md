---
type: Agent Card
title: Phone remote control
description: Pairing a phone to Lanterna's shared LAN listener, browser playback controls and the Windows and Linux session panels.
tags: [remote, playback, windows, linux, http, sse]
status: active
source_kind: agent-written
timestamp: 2026-12-21T12:06:11+01:00
covers: [core/src/cast/http/remote.rs, core/src/cast/http/remote/**, windows/src/phone_remote.rs, windows/src/phone_remote/**, linux/src/remote.rs, linux/src/remote/**, core/tests/integration/phone_remote.rs]
src_hash: 93223564c3d1
---
PURPOSE: control playback on the PC from a phone browser on the local network.
ENTRY: Windows Playback ▸ Phone remote control… → `App::open_phone_remote` → `RemoteControl::start` on `LanHttp`. Linux: the same menu entry (a check item) → `Inner::open_phone_remote` in `linux/src/remote.rs`.
FLOW:
1. Windows picks an up private IPv4 Ethernet or Wi-Fi subnet, with a loopback fallback. Shared cast preflight asks for consent and handles public-network and firewall decisions before binding.
2. Core generates 128 bits of OS randomness and exposes the paired `/r/<code>/` page. Windows draws the in-tree QR matrix with a four-module quiet zone and shows it first, then the link, code and live peer addresses with the turn-off button last, in the shared settings row overlay. The panel opens focused on the copy-link row, never on turn off.
3. Browser loads authenticated assets and config, then subscribes to `events`. Windows snapshots the bar, tracks and the current chapter skip or undo offer every 100 ms while enabled. The HTML range starts at 100 before state arrives and `remote.js` applies positive server-provided `volume_max` (`VOLUME_MAX` locally, 0..100 for TV). Core sends changed snapshots to all open event streams and heartbeats while idle. The existing thumbnail worker publishes a frame or cover for the current load through `RemoteThumbnail`.
4. `POST command` validates JSON and queues an action. A wake event dispatches the batch through existing Windows playback actions. Fullscreen changes the PC window. Cast transport follows the TV when active.
5. Closing the overlay keeps the session open. Turn off or app shutdown drops the lease, invalidates the code, drops queued actions and closes the streams. An active TV lease keeps only the TV routes available.
DATA: `RemoteState`, `RemoteCommand`, `RemoteNetwork`, `RemotePage`. Volatile pairing and command queues. No persistent preference. Localization uses the PC's generated shared catalog at pairing, plus shared theme colors mapped to CSS variables.
CONTRACT: Authenticated routes are page, CSS, JS, config JSON, state SSE, versioned thumbnail and POST commands. Response 204 acknowledges a queued command. Page contains no external dependencies. QR Model 2 version 4-L, lowest-penalty mask of the eight, supports the full IPv4 pairing link.
RULES:
- Remote route accepts peers on the selected private subnet at its local address, or loopback at 127.0.0.1. Host must match the numeric socket destination and port. Origin, if present, must match. Wrong codes get a generic 404. After six misses in a 30-second window, the peer gets 429 before any further code comparison. A full miss table (128 peers) evicts its oldest entry for a new failing peer and never blocks a correct code. Code comparison uses `subtle`.
- Four SSE connections within a six-connection remote budget that is counted apart from the TV's eight, so the phone never takes cast slots. Connections that are not from the TV are tagged with the remote's cancel flag on accept, so turning the remote off closes sockets still sending headers. The command queue holds 32 entries. Request head and body have deadlines and size caps. Remote responses use no-store, no-referrer and a same-origin content policy.
- Core serializes no file paths. Thumbnail revisions track the loaded file and bounded image reads occur off the UI thread.
- Per platform: Windows owns consent, session panel and player integration. macOS has the core protocol and no app adapter.
- Linux: no consent step (nothing prompts, as for casting; a blocking firewall zone is the user's). `pick_subnet` takes the first private usable interface with its netmask prefix, else 127.0.0.1/8. Start is synchronous (a bind). The session is a `RefCell<Remote>` in `Inner`; the core's `wake` and `on_clients_changed` hop to the main thread with `idle_add_once`; a 100 ms timer runs only while a phone is connected, so with none connected nothing polls. Commands run through `execute`, `set_volume_by_key`, `set_speed`, `pick_audio`/`pick_subtitle`, and are dropped while loading, when none is open and when a load begins. The skip offer is hidden while a TV plays. The panel is `SettingsPanel::remote` (`PanelKind::Remote`, rows in `linux/src/remote/panel.rs`, QR drawn by `draw_qr`). The TV and the remote share one `LanHttp` (`CastJob::lan`). The thumbnail goes through `ThumbWorker::request_remote`. The window closing (`stop_remote` in the shutdown handler) and Turn off drop the `RemoteControl`.
CHANGE: protocol, client limits or page → `core/src/cast/http/remote/`; localized labels → `windows/src/phone_remote/page.rs` and all ten shared catalogs; Windows controls or panel → `windows/src/phone_remote/`. Verify with `cargo test -p lanterna-core --test integration phone_remote -- --test-threads=1`, core unit tests and the phone checks in `docs/user-checks.md`.
SEE: features/cast-http-transcode, features/cast-ui-windows, features/panels-scaffold, features/menus, features/thumbnails, features/i18n, domain/parity-matrix
