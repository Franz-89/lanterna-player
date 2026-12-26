---
type: Agent Card
title: Cast UI on Linux
description: The GTK4 side of casting to a TV - interface filter, ffmpeg lookup, libass probe, worker jobs, the cast mode of the window and the suspend inhibitor.
tags: [cast, linux, gtk, flatpak]
status: active
source_kind: agent-written
timestamp: 2026-12-26T07:41:17+01:00
covers: [linux/src/cast/**, linux/src/cast.rs]
src_hash: a873de3a57a7
---
PURPOSE: connect the shared cast core to the GTK app, without the firewall step Windows has: search from the right interfaces, find an ffmpeg, run start/stop on workers and make the window a remote while a TV plays.
ENTRY: `linux/src/cast.rs` (module root: `events`, `machine`, `media_keys`, `network`, `sleep_guard`, `state`); `linux/src/cast/ui.rs` and `cast/ui/{search,session,commands,bar}.rs` (`impl Inner`, the UI side) around core's `cast::session::Cast` (`CastState::mode`)
- search: `schedule_cast_search`, `search_before_menu`, `search_again` → `Cast::search`
- start/stop: `start_cast(device_id)` → `cast_request` → `Cast::start`; `stop_cast`, `cast_left`, `cast_shutdown`; `carry_out(Outcome)` does what the core asks and gives the transcript the TV and its position (`cast/ui/session.rs`)
- next file of a selection: `cast_goes_on` (from `cast_left` on `Message::Ended`, when `series_tv_ended` says so) opens it, `cast_next_loaded` (end of the file load) casts it to the same TV; the player forgets it by itself when it does not open (features/cast-session)
- events: `main_loop_sink` queues `CastEvent`s for the main loop (`cast/events.rs`) → `on_cast_event`; transport commands in `cast/ui/commands.rs`; media keys (MPRIS) routed by `cast/media_keys.rs` (`MediaKey`)
FLOW:
1. Search (setting `cast_auto_search`, on by default; off, only the cast button and the Cast submenu's entry search, and turning it on searches at once through `cast_auto_search_changed`): first 3 s after launch, then every 5 min while not casting, refreshed before the list opens (button 10 s, menus 60 s). `search_addresses()` → `CastEvent::Devices`; the main loop stores the remembered TVs in settings.
2. `start_cast`: not while casting, with no media, for an address, or after close; the `Request` takes `find_ffmpeg()`, prefs (`cast_quality`, tracks, `keep_sub_style`) and the shared `LanHttp`. Once started it stops the subtitle alignment, the intro workers (`series_cast_started`), speech generation and translation (they do not come back by themselves); 1 s tick timer.
3. The worker is core's (features/cast-session): encoders (≈ 0.3 s on a PC, up to ≈ 5 s in a VM) and the `subtitles` filter (libass, for burnt-in subtitles) are found out once per ffmpeg. `Failure::NoFfmpeg` → "Install FFmpeg to cast this file" (key `cast_no_ffmpeg`).
4. Reports go to `Cast::report` with `loading > 0` (a cast that ends while another file opens does not move that file); `message_text` and `phase_key` (`cast/machine.rs`) give the i18n keys and how serious a message is.
5. While casting a `SleepGuard` (the reason it shows is its argument; the conversion of files holds one too) holds a GTK `SUSPEND` inhibitor for the whole cast (portal inside the Flatpak); the screen may blank because the local video is paused. Exit waits ≤ `STOP_WAIT` 3.2 s for the TV to stop, 1 s when the session ends.
DATA: `CastState` (`mode`, `keep_sub_style`, `sleep`, the search and re-cast timers); settings `cast_quality`, `cast_auto_search`, `cast_known_tvs`.
CONTRACT: core `cast::{session, machine, interfaces}` (features/cast-session, cast-discovery); i18n keys `cast_*` (the Windows-only `cast_firewall_*` and `cast_public_network` keys exist in the files but this app does not use them).
RULES:
- `commands_work()` is false while the TV connects or stops: volume, mute and jumps then do nothing and show no OSD.
- The cast button and menu entry are offered for local files only: `cast_available` is false while an HTTP(S) address plays and `start_cast` returns for one (the sender serves files of this PC).
- Interfaces (`cast/network.rs`): core's `interfaces::home_networks` with `is_virtual` as the rule for names: up, not loopback, not point-to-point, name not starting with a virtual prefix (`docker`, `br-`, `virbr`, `veth`, `vnet`, `tun`, `tap`, `wg`, `tailscale`, `zt`, `vmnet`, `vboxnet`, `lxc`, `lxdbr`, `podman`, `cni`, `flannel`), private IPv4. When nothing is left, the address of the default route (`local_ip_towards` 239.255.255.250) if private.
- ffmpeg lookup `pick_ffmpeg`: executable `ffmpeg` beside the program (a bundled build), else the first on `PATH` (Flatpak: `/app/bin/ffmpeg`). None: a file the TV plays as it is (direct) still casts; any conversion is refused with `NoFfmpeg`.
- "Keep subtitle style" (burn ASS into the video) is shown for ASS/SSA tracks only and greyed when there is no H.264 encoder or no `subtitles` filter; cast then converts without burning.
- Encoder expectations (core): VA-API first (Intel gets `tonemap_vaapi`), NVENC, then `libx264`/`libopenh264`. The Flatpak ffmpeg has no software H.264 encoder (licence), so there a GPU encoder is required for conversion.
- `start_cast` calls `series_cast_started` (the session gives back a running sleep-timer fade, stops the intro search, cancels a power countdown) and sends the user's own volume to the TV.
GOTCHAS:
- Firewall: nothing prompts. The TV must reach a TCP port above 1024 and SSDP answers return on a UDP port above 1024; firewalld's `public` zone blocks them (Fedora Workstation's default zone allows 1025-65535). A blocked cast shows the `no_connection` notice after 8 s.
- A VPN or container bridge with an unusual name can be picked as an interface and hide the real LAN: extend `VIRTUAL_PREFIXES`.
- Casting is tested with rygel's Playbin renderer on the same machine: it ignores `CaptionInfo.sec`, so subtitles on screen are not checked there.
- The TV and the phone remote share one `LanHttp` (`Request::lan`): the first to need the listener opens it and the last to leave closes it. While a TV is cast to, the listener is open on every interface and refuses anyone but the TV (and, if on, the phone's subnet), as on Windows. Still no firewall step: nothing tells the user about firewalls or public networks, the remote included (features/phone-remote).
CHANGE: interface/ffmpeg rules → `cast/network.rs` (+ `cast/tests.rs`); UI behaviour → `cast/ui/*.rs`; worker flow and decisions → core `cast/session`; new message → `cast/machine.rs` + i18n keys in all languages. Verify: `cargo test -p lanterna-linux cast`.
SEE: features/cast-session, features/cast-discovery, features/cast-http-transcode, features/cast-ui-windows, features/cast-ui-macos, features/menus (Cast submenu), features/controls-bottom-bar, features/media-session (MPRIS), features/platform-services, system/build-linux (Flatpak ffmpeg), features/speech-ui-linux
