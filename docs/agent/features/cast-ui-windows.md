---
type: Agent Card
title: Cast UI on Windows
description: The Windows side of casting to a TV - adapter filter, firewall rule flow, worker jobs, the cast mode of the window and its event handling.
tags: [cast, windows, firewall]
status: active
source_kind: agent-written
timestamp: 2026-12-20T16:48:40+01:00
covers: [windows/src/cast/**, windows/src/cast.rs]
src_hash: 8dfd82546245
---
PURPOSE: connect the shared cast core to the Win32 app: which adapters to search from, getting the TV through Windows Defender Firewall, running start/stop on workers, and turning the window into a remote while a TV plays.
ENTRY: windows/src/cast.rs (module root, re-exports `discovery`, `job`, `machine`, `state`); `windows/src/cast/cast_ui.rs` (`impl App`: the UI side)
- search: `App::schedule_cast_search` / `on_cast_search_timer` → `cast::spawn_search` (`cast/discovery.rs`)
- start/stop: `App::start_cast(device_id)` → `cast::spawn_start(CastJob, Recasts)`; `stop_cast`, `end_cast`, `cast_shutdown`
- events: `CoreEvent::Cast(CastEvent)` through the app event queue → `App::on_cast_event`; timers `TIMER_CAST_SEARCH`, `TIMER_CAST_TICK` (1 s), `TIMER_CAST_RECAST` (400 ms debounce) in `windows/src/app.rs`
- transport while casting: `cast_command`, `cast_media_key`, `cast_seek_to`, `cast_set_volume`, `cast_tracks_changed`
FLOW:
1. Search: first 3 s after launch, then every 5 min while not casting; opening the bar's list refreshes when the last search is older than 10 s, the context menu 60 s. `spawn_search` (one at a time, `SearchGuard` clears the flag even on panic) → `usable_addresses(&local_adapters())` → core `discover(.., false)` → `CastEvent::Devices(devices, known)`; the app stores `known` in settings.
2. `start_cast`: refuses while casting, with no media or shutting down; builds `CastJob` (`ffmpeg.exe` next to the executable, prefs from `cast_quality`, tracks, `keep_sub_style`); missing ffmpeg → OSD error; cancels any speech generation and translation (they compete for disk, ffmpeg and GPU, and do not come back); pauses mpv (the picture stays); starts a `SleepGuard` (system sleep only).
3. `run_start` (worker): `firewall::status(exe, local_ip_towards(tv))` → `firewall_step`: `Proceed` (allowed, or unknown: the core connect watchdog catches a block) / `AskThenAllow` (explain dialog, then one UAC prompt through `firewall::request_allow`, then re-read the status because a block rule left by a cancelled prompt would still win) / `WarnPublic` (public network: warn, offer Windows network settings, do not start). Then `EncoderCaps::probe` (once, `OnceLock`), `CastController::connect`, `Recasts::run_connected` → `jobs::load_current`.
4. `on_cast_event`: `Tv` events go to `Machine::on_tv`; the 1 s tick calls `Machine::tick`; `Effect`s become OSD hints (`notice_key`, `phase_key` map to i18n keys) or end the mode with `Leave` and a `Resume` (`Play(pos)` after a user stop, `Pause(pos)` when the cast ended by itself).
5. Exit: `cast_shutdown` stops the TV; `wait_for_stops` / `disconnect_within` wait at most ~3.2 s.
DATA: `CastState` (devices, ids, `searching`, `encoders: OnceLock`, `keep_sub_style` for the session), `Active` (id, device, path, slot, machine, volume, `muted_from`, `leaving`, `started_once`, `was_paused`, `recasts`); `Failure` (`FirewallDeclined`, `FirewallError`, `NotStarted`, `NoEncoder`, `Other`).
CONTRACT: core `lanterna_core::cast::{jobs, machine, discovery}` (features/cast-session, cast-discovery); settings `cast_quality`, `cast_known_tvs`; i18n keys `cast_*` (features/i18n). The firewall rule is `RULE_NAME` = "Lanterna (trasmissione alla TV)".
RULES:
- A new cast cancels subtitle synchronization along with generation and translation.
- Adapters (`cast/adapters.rs`): up, Ethernet or Wi-Fi interface type, not virtual (name or description contains vethernet, hyper-v, virtualbox, vmware, wsl, virtual) and a private IPv4. A Hyper-V `vEthernet` adapter counts only when it is an external switch (not "default switch", wsl, nat, internal). VPNs are other interface types.
- Firewall rule (netsh, one elevated `cmd`): first deletes every inbound rule of this program path (our rule and the block rules Windows creates when a prompt is cancelled), then adds an inbound allow for this exe, profiles private+domain, any protocol, `remoteip=localsubnet`. Matching is by program, so another copy of Lanterna keeps its own rule. A path with `"`, `%` or NUL is refused. `rules_allow`: blocks win over allows.
- App startup registers `cast::install_ffmpeg_job`. The core's shared ffmpeg launcher puts each child in a kill-on-close job (`cast/children.rs`) for casting and subtitle extraction.
- A run that was cancelled while a dialog was open must not show the next prompt: `run_start` checks `job.cancelled()` at the top and after every dialog.
- Opening another file leaves the cast (`cast_leave_for_new_file`, `cast_file_loaded`).
GOTCHAS:
- Setup's uninstall removes the rule by name (windows/setup/src/firewall.rs, which repeats `RULE_NAME`: change both together; features/windows-installer).
- Windows only inhibits system sleep while casting (not the display); Linux holds a suspend inhibitor, macOS an activity assertion.
- Status `Unknown` does not block the cast: a blocked firewall shows up as `no_connection` after 8 s.
CHANGE: firewall logic → `cast/firewall.rs` (+ `firewall/tests.rs`), decisions in `firewall_step.rs`; adapter rules → `adapters.rs`; UI behaviour → `cast_ui.rs`; new failure → `job.rs` `Failure` + `cast_ui.rs` mapping + i18n keys in all languages. Verify: `cargo test -p lanterna cast` (Windows target, `windows/src/cast/tests.rs`).
SEE: features/cast-session, features/cast-discovery, features/cast-http-transcode, features/cast-ui-macos, features/cast-ui-linux, features/menus (Cast submenu), features/controls-bottom-bar (cast button), features/platform-services (`sleep_guard`), features/speech-ui-windows
