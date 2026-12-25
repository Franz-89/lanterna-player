---
type: Agent Card
title: Cast discovery
description: Finds DLNA TVs on the LAN, keeps the list of known ones and the remembered TVs, and holds the per-TV capability profile.
tags: [cast, dlna, discovery]
status: active
source_kind: agent-written
timestamp: 2026-12-22T20:55:41+01:00
covers: [core/src/cast/discovery.rs, core/src/cast/discovery/**, core/src/cast/device.rs, core/src/cast/device/**]
src_hash: abfac12dd680
---
PURPOSE: let the user pick a TV to cast to. Core owns the search, the merge of results and the TV capability table; each app only supplies its own network interfaces and draws the list.
ENTRY: core/src/cast/mod.rs (re-exports `DeviceProfile`, `VideoCap`; the `discovery` module is used as `lanterna_core::cast::discovery`)
- search: `discovery::discover(addrs, known, probe_without_adapters)` → `(Vec<CastDevice>, Vec<KnownTv>)`, run by each app on a worker thread
- list: `discovery::merge_devices(&mut Vec<KnownDevice>, found, now, &mut next_id)`
- profile: `DeviceProfile::for_model(info, sink)` / `DeviceProfile::from_protocol_info(sink)` (called by `CastController::connect`, see features/cast-session)
FLOW:
1. App lists its interfaces, filters them (rules per platform, below), keeps private IPv4 only through `discovery::unique_private_ipv4`.
2. `discover` runs in one thread scope: SSDP search from every address (`dlna::ssdp::discover`, 3 s) and, in parallel, a direct probe of every remembered TV (`probe`: fetch its description from the stored `location`, 2 s, accepted only when the UDN is the same).
3. Every SSDP hit gets its description fetched (`dlna::description::fetch`, 4 s) → `describe_device` builds a `CastDevice` (`key` = UDN, else description URL; `name` = friendlyName, else model, else IP; `model` blank when equal to name).
4. `merge_found`: searched devices first, then probed ones the search did not find (some TVs stop answering SSDP while their renderer still works). The remembered list is rebuilt: found TVs first (only those with a UDN), then the remembered ones not found, cut to `MAX_KNOWN_TVS` (8, `core/src/settings.rs`).
5. App stores the new list in `Settings::cast_known_tvs`; `merge_devices` folds the result into the window's `KnownDevice` list (stable `id` per run, refreshed `seen`).
DATA: `CastDevice { key, name, model, ip, info: RendererInfo }`; `KnownDevice { id, device, seen }`; `DEVICE_TTL` = 11 min (a TV missed by one search stays listed); persisted `KnownTv { location, udn, name }` (max 8) in settings.
- `DeviceProfile`: containers, per-codec `VideoCap` (max size, bit depth, HDR kinds), audio codecs, `max_channels`, `external_srt`, `embedded_text_subs`, `hls`, `remux_container` (MPEG-TS for DLNA).
CONTRACT: `Settings::cast_known_tvs` (TOML, read by all three apps; core/src/settings.rs). `RendererInfo` comes from the DLNA description (integrations/dlna-upnp). No network traffic other than SSDP multicast, the description GET and, later, SOAP.
RULES:
- The core never lists interfaces: what counts as a usable adapter is platform specific and the app passes `&[Ipv4Addr]`. Only private ranges (10/8, 172.16/12, 192.168/16) are searched.
- `probe_without_adapters` = false (Windows, Linux) makes a search with no usable adapter return `known` unchanged; true (macOS, `macos/ffi/src/cast/state.rs`) still probes the remembered TVs.
- `DeviceProfile::for_model` uses a built-in per-brand table when the model is recognised (LG webOS: `lg_webos`, model year from `lg_model_year`; LG 2020/2021 lose DTS), else the cautious `from_protocol_info` profile: H.264 up to 1080p 8-bit SDR, audio limited to the MIME types of the `Sink` list (AC-3 assumed when MPEG-TS is listed).
- Per-brand entries other than the verified LG cases come from vendor spec sheets, not from tests on the TV.
GOTCHAS:
- `host_ip` only accepts an IPv4 literal host in the stored location; a name makes the probe skip that TV.
- A TV without a UDN is never remembered (identity would be the URL, which changes).
- Search timing (first search after launch, every 5 min, refresh before a list opens) is per app, not in core. `Settings::cast_auto_search` off stops every search the user did not ask for; the remembered TVs are not contacted either, because only a search probes them.
CHANGE: new TV quirk → `core/src/cast/device.rs` (table) + `core/src/cast/device/tests.rs`; new search rule → `discovery.rs` + `discovery/tests.rs`; adapter filter → the app's own card.
- verify: `cargo test -p lanterna-core cast::discovery cast::device`
SEE: features/cast-session, features/cast-http-transcode (uses `DeviceProfile` in `decide`), integrations/dlna-upnp (SSDP, description, SOAP), features/cast-ui-windows, features/cast-ui-macos, features/cast-ui-linux, features/settings-core
