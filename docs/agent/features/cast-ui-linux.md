---
type: Agent Card
title: Cast UI on Linux
description: The GTK4 side of casting to a TV - interface filter, ffmpeg lookup, libass probe, worker jobs, the cast mode of the window and the suspend inhibitor.
tags: [cast, linux, gtk, flatpak]
status: active
source_kind: agent-written
timestamp: 2026-12-22T21:12:09+01:00
covers: [linux/src/cast/**, linux/src/cast.rs]
src_hash: aa35ae7e32da
---
PURPOSE: connect the shared cast core to the GTK app, without the firewall step Windows has: search from the right interfaces, find an ffmpeg, run start/stop on workers and make the window a remote while a TV plays.
ENTRY: `linux/src/cast.rs` (module root: `discovery`, `events`, `machine`, `media_keys`, `network`, `sleep_guard`, `state`); `linux/src/cast/ui.rs` and `cast/ui/{search,start,stop,events,commands,bar}.rs` (`impl Inner`, the UI side)
- search: `schedule_cast_search`, `search_before_menu`, `search_again` → `cast::spawn_search` (`cast/discovery.rs`)
- start/stop: `start_cast(device_id)` → `cast::spawn_start(CastJob, Recasts)` (`cast/events.rs`); `stop_cast`, shutdown in `cast/ui/stop.rs`
- events: `CastEvent` through `Events` → main loop (`cast/ui/events.rs`); transport commands in `cast/ui/commands.rs`; media keys (MPRIS) routed by `cast/media_keys.rs` (`MediaKey`)
FLOW:
1. Search: first 3 s after launch, then every 5 min while not casting, refreshed before the list opens (button 10 s, menus 60 s). `search_addresses()` → core `discover(.., false)` → `CastEvent::Devices`; the main loop stores the remembered TVs in settings.
2. `start_cast`: not while casting, with no media, or after close; it first stops the subtitle alignment and the intro workers (`intro_closed`); `cast_job` takes `find_ffmpeg()`, prefs (`cast_quality`, tracks, `keep_sub_style`), the shared `encoders` and `burn_filter` cells; cancels speech generation and translation (they do not come back by themselves); pauses the player; 1 s tick timer; `spawn_start`.
3. `run_start` (worker): `EncoderCaps::probe` once per session (≈ 0.3 s on a PC, up to ≈ 5 s in a VM), `has_subtitles_filter(ffmpeg)` (libass for burnt-in subtitles) cached in `burn_filter`, `CastController::connect_on` with the job's `cancel` flag in the config (a connect waiting for the shared TV listener gives up when the cast is dropped), `Recasts::run_connected`. `failure_of`: `NoEncoder` with no ffmpeg → `Failure::NoFfmpeg` ("Install FFmpeg to cast this file", key `cast_no_ffmpeg`), `NoEncoder` → `Failure::NoEncoder`, else `Other`.
4. Events reach `Machine::on_tv` and the tick; effects become OSD hints (`cast/machine.rs` maps `Phase` and `Notice` to i18n keys) or `Leave` + resume locally (stop by the user plays on from the TV position, end by itself pauses there).
5. While casting a `SleepGuard` holds a GTK `SUSPEND` inhibitor for the whole cast (portal inside the Flatpak); the screen may blank because the local video is paused. Exit waits ≤ `EXIT_WAIT` 3.2 s for the TV to stop.
DATA: `CastState` (devices, ids, `encoders`, `burn_filter`, `keep_sub_style`, search timer, `active`, `closed`); `Failure { NoEncoder, NoFfmpeg, Other }`; settings `cast_quality`, `cast_known_tvs`.
CONTRACT: core `cast::{jobs, machine, discovery}` (features/cast-session, cast-discovery); i18n keys `cast_*` (the Windows-only `cast_firewall_*` and `cast_public_network` keys exist in the files but this app does not use them).
RULES:
- The cast button and menu entry are offered for local files only: `cast_available` is false while an HTTP(S) address plays and `start_cast` returns for one (the sender serves files of this PC).
- Interfaces (`cast/network.rs`): from `getifaddrs`, up, not loopback, not point-to-point, name not starting with a virtual prefix (`docker`, `br-`, `virbr`, `veth`, `vnet`, `tun`, `tap`, `wg`, `tailscale`, `zt`, `vmnet`, `vboxnet`, `lxc`, `lxdbr`, `podman`, `cni`, `flannel`), private IPv4. When nothing is left, the address of the default route (`local_ip_towards` 239.255.255.250) if private.
- ffmpeg lookup `pick_ffmpeg`: executable `ffmpeg` beside the program (a bundled build), else the first on `PATH` (Flatpak: `/app/bin/ffmpeg`). None: a file the TV plays as it is (direct) still casts; any conversion is refused with `NoFfmpeg`.
- "Keep subtitle style" (burn ASS into the video) is shown for ASS/SSA tracks only and greyed when there is no H.264 encoder or no `subtitles` filter; cast then converts without burning.
- Encoder expectations (core): VA-API first (Intel gets `tonemap_vaapi`), NVENC, then `libx264`/`libopenh264`. The Flatpak ffmpeg has no software H.264 encoder (licence), so there a GPU encoder is required for conversion.
- `start_cast` gives back a running sleep-timer fade (`restore_volume`) and sends the user's own volume to the TV.
GOTCHAS:
- Firewall: nothing prompts. The TV must reach a TCP port above 1024 and SSDP answers return on a UDP port above 1024; firewalld's `public` zone blocks them (Fedora Workstation's default zone allows 1025-65535). A blocked cast shows the `no_connection` notice after 8 s.
- A VPN or container bridge with an unusual name can be picked as an interface and hide the real LAN: extend `VIRTUAL_PREFIXES`.
- Casting is tested with rygel's Playbin renderer on the same machine: it ignores `CaptionInfo.sec`, so subtitles on screen are not checked there.
- The TV and the phone remote share one `LanHttp` (`CastJob::lan`, `connect_on`): the first to need the listener opens it and the last to leave closes it. While a TV is cast to, the listener is open on every interface and refuses anyone but the TV (and, if on, the phone's subnet), as on Windows. Still no firewall step: nothing tells the user about firewalls or public networks, the remote included (features/phone-remote).
CHANGE: interface/ffmpeg rules → `cast/network.rs` (+ `cast/tests.rs`); UI behaviour → `cast/ui/*.rs`; worker flow → `cast/events.rs`; new failure → `Failure` + `cast/ui/events.rs` + i18n keys in all languages. Verify: `cargo test -p lanterna-linux cast`.
SEE: features/cast-session, features/cast-discovery, features/cast-http-transcode, features/cast-ui-windows, features/cast-ui-macos, features/menus (Cast submenu), features/controls-bottom-bar, features/media-session (MPRIS), features/platform-services, system/build-linux (Flatpak ffmpeg), features/speech-ui-linux
