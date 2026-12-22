---
type: Agent Card
title: DLNA/UPnP protocol
description: What Lanterna speaks to TVs: SSDP search, device description, SOAP actions on AVTransport/RenderingControl/ConnectionManager, DIDL-Lite metadata and the HTTP headers a TV expects, with the renderer quirks the code works around.
tags: [dlna, upnp, ssdp, soap, cast]
status: active
source_kind: agent-written
timestamp: 2026-12-22T19:46:44+01:00
covers: [core/tests/fixtures/dlna/**, core/src/cast/dlna/**, core/src/common/http.rs, core/src/common/http/**]
src_hash: 18d04b58e48a
---
PURPOSE: Lanterna is a DLNA/UPnP AV control point: it finds MediaRenderers (smart TVs) on the LAN, tells one to play a URL served by Lanterna's own HTTP server, and polls its state. This card is the protocol contract; the feature flow is in the cast cards. Std-only code, no UPnP library.
ENTRY: `core/src/cast/dlna/mod.rs` (module layers, error type `DlnaError`, UPnP error codes); `ssdp::discover`, `description::fetch`, `Renderer`, `CastSession`; host orchestration: `CastController` (core/src/cast/controller.rs)
FLOW:
1. Search (`ssdp::discover(local_ips, timeout)`): for each LAN IPv4 a UDP socket sends two `M-SEARCH` datagrams to 239.255.255.250:1900 (`ST: urn:schemas-upnp-org:device:MediaRenderer:1`, MX 2) and collects `200 OK` answers until the timeout; dedupes by device USN and LOCATION. Answers whose `ST`/`USN` do not mention MediaRenderer are dropped (a Philips Hue bridge answers every search).
2. Describe (`description::fetch/parse`): HTTP GET of LOCATION → `RendererInfo` (friendly name, manufacturer, model name/number/description, UDN, `URLBase`, and for `AVTransport`, `RenderingControl`, `ConnectionManager` the service type and absolute control URL). `RendererInfo::profile(sink)` feeds `DeviceProfile::for_model` (core/src/cast/device.rs) with the brand table and the `GetProtocolInfo` sink list.
3. Control (`Renderer`, blocking, one connection per call, InstanceID 0): `SetAVTransportURI(CurrentURI, CurrentURIMetaData=DIDL)`, `Play(Speed=1)`, `Pause`, `Stop`, `Seek(Unit=REL_TIME, Target=H:MM:SS)`, `GetPositionInfo` (RelTime, TrackDuration), `GetTransportInfo` (CurrentTransportState), `GetProtocolInfo` (Sink), `GetVolume`/`SetVolume`, `GetMute`/`SetMute` (Channel Master, volume 0-100).
4. Session (`CastSession`): worker thread `dlna-worker` runs queued `Command`s, poller `dlna-poller` reads state every 500 ms while loaded, 2 s when idle, and reports an error after 3 consecutive failed polls (again at 6, 9...). `Load` = `Stop` (701 ignored) → `SetAVTransportURI` → `Play` → `loaded()` → optional `Seek(start_at)`; `shutdown` ends a `Load` under way before its next step and returns true when the caller has to stop the TV (a queued `Stop` was dropped, or a `Load` or `Play` was unanswered); `wait_for_start` then waits until that request has ended, its own late `Stop` included; a newer `Load` supersedes queued commands and a failure of a superseded load is silent; consecutive `Seek`s are coalesced.
5. Media side (core/src/cast/http): the TV pulls the file; responses carry `Accept-Ranges: bytes`, `transferMode.dlna.org: Streaming`, `contentFeatures.dlna.org` (`DLNA.ORG_OP=01;DLNA.ORG_CI=0|1;DLNA.ORG_FLAGS=0170...`, with `DLNA.ORG_PN=MPEG_TS_HD_NA` for live MPEG-TS) and, with a subtitle, `CaptionInfo.sec`.
DATA:
- `TransportState`: Playing, Paused (`PAUSED_PLAYBACK`/`PAUSED`), Stopped, Transitioning (any text containing `TRANSITION`, e.g. `LG_TRANSITIONING`), NoMedia (`NO_MEDIA_PRESENT`), Other(text).
- DIDL-Lite (`didl::build`): one `item id=1 parentID=0 restricted=1` with `dc:title`, `upnp:class` (`object.item.videoItem` or `object.item.audioItem.musicTrack`), optional `upnp:albumArtURI`, `res protocolInfo="http-get:*:<mime>:<features>"` with `duration` (`H:MM:SS.mmm`) and `size`; a subtitle is added twice: an extra `res protocolInfo="http-get:*:text/srt:*"` and `sec:CaptionInfoEx sec:type="srt"`. The metadata is passed unescaped to the SOAP layer, which escapes it, so it is escaped twice on the wire as UPnP wants.
- Times: `format_rel_time` whole seconds `H:MM:SS`; `parse_time` accepts `H:MM:SS[.fff]` and `.F0/F1`, rejects empty, negative, `NOT_IMPLEMENTED`.
- SOAP: envelope `s:Envelope/s:Body/u:<Action xmlns:u=service_type>`; response arguments returned as a map; a `Fault` becomes `DlnaError::Upnp{code,description}` (701 transition not available, 710 seek mode not supported, 716 resource not found); HTTP errors without a fault are `Http{status}`.
- HTTP client (`http_client.rs`): GET and POST over core's shared client (`core/src/common/http.rs`, also used by the speech engines): blocking HTTP/1.1, `Connection: close`, no TLS, no redirects, body <= 16 MiB, head <= 64 KiB, connect cap 5 s, one deadline for the whole exchange with the name lookup in it. It reads header names in any case, bare line feeds, chunked bodies (decoded once while read) and bodies without a length; joined folded header lines; this caller is lenient (`Limits::lenient`): a body shorter than its `Content-Length` is returned as it came and a `Content-Length` that is not a number means read to the end (the speech client stays exact). A line break or control character in a header or the request target is refused. Device addresses with a user name or port 0 are refused.
- Fixtures (`core/tests/fixtures/dlna/`): `description.xml` (an LG webOS renderer), `transport_info.xml`, `position_info.xml`, `protocol_info.xml`; included by the unit tests of `description` and `soap`.
CONTRACT: consumers are `CastController`/`CastSession` in core, the Windows/Linux cast UI (direct) and macOS (through macos/ffi `CastCoordinator`); the HTTP server only serves peers in `allowed_peers` (the TV's IP).
RULES:
- Timeouts: 8 s per call, 15 s for `Play` (some TVs answer only when playback has started, up to ~8 s on LG).
- `Stop` before `SetAVTransportURI` always; 701 on `Stop` means "already stopped".
- `Seek` uses `REL_TIME` only; the unit is whole seconds.
- Search runs from every LAN adapter address (one socket per address) so the OS uses that interface; callers pass private IPv4 of Ethernet/Wi-Fi only.
- No vendor-specific code in `dlna/` except tolerant parsing (`TRANSITION` substring, ICMP-reset ignored on Windows, `.F0/F1` fractions); per-brand behaviour lives in `DeviceProfile` (core/src/cast/device.rs): e.g. LG webOS shows no container subtitle track, so the subtitle goes as external SRT.
GOTCHAS:
- Windows reports an ICMP "port unreachable" of an earlier datagram as a connection reset on the SSDP socket: ignored.
- The LG probes the end of a live stream (`bytes=90%-`) right after starting; the server waits `PROBE_GRACE` before starting the producer (core/src/cast/http).
- Firewall or a different subnet shows up as "TV never requested the media": `CastListener` reports it after a connect timeout.
- Firewall rule and adapter list are platform code (features/cast-ui-*).
CHANGE: new action → `Renderer` method using `av`/`rc`, a fake-renderer case in `core/tests/common/mod.rs` and a test in `core/tests/dlna.rs`. New TV family → `DeviceProfile` entry plus a description fixture here. Verify with `cargo test -p lanterna-core --lib --test dlna -- --test-threads=1`.
SEE: features/cast-discovery, features/cast-session, features/cast-http-transcode, features/cast-ui-windows, features/cast-ui-macos, features/cast-ui-linux, integrations/uniffi-bridge
