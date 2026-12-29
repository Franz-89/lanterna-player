---
type: Agent Card
title: Cast UI on Windows
description: The Windows side of casting to a TV - adapter filter, firewall rule flow, worker jobs, the cast mode of the window and its event handling.
tags: [cast, windows, firewall]
status: active
source_kind: agent-written
timestamp: 2026-12-28T11:41:44+01:00
covers: [windows/src/cast/**, windows/src/cast.rs]
src_hash: f9046a831d88
---
PURPOSE: connect the shared cast core to the Win32 app: which adapters to search from, getting the TV through Windows Defender Firewall, running start/stop on workers, and turning the window into a remote while a TV plays.
ENTRY: windows/src/cast.rs (module root); `windows/src/cast/cast_ui.rs` (`impl App`: the UI side) around core's `cast::session::Cast` (`CastState::mode`)
- search: `App::schedule_cast_search` / `on_cast_search_timer` → `Cast::search`
- start/stop: `App::start_cast(device_id)` → `cast_request` → `Cast::start`; `stop_cast`, `cast_left`, `cast_shutdown`; `carry_out(Outcome)` does what the core asks of the player and the screen ; it also gives the transcript the TV's position
- next file of a selection: `cast_goes_on` (from `cast_left` on `Message::Ended`, when `series_tv_ended` says so) opens it, `cast_next_loaded` (end of the file load) casts it to the same TV; the player forgets it by itself when it does not open (features/cast-session)
- events: `CoreEvent::Cast(CastEvent)` through the app event queue → `App::on_cast_event`; timers `TIMER_CAST_SEARCH`, `TIMER_CAST_TICK` (1 s), `TIMER_CAST_RECAST` (400 ms debounce) in `windows/src/app.rs`
- transport while casting: `cast_command`, `cast_media_key`, `cast_seek_to`, `cast_set_volume`, `cast_tracks_changed`
FLOW:
1. Search (setting `cast_auto_search`, on by default; off, only the cast button and the Cast submenu's entry search, and turning it on searches at once): first 3 s after launch, then every 5 min while not casting; opening the bar's list refreshes when the last search is older than 10 s, the context menu 60 s. One at a time, from `usable_addresses(&local_adapters())` → `CastEvent::Devices(devices, known)`; the app stores `known` in settings.
2. `start_cast`: refuses while casting, with no media or shutting down; builds the `Request` (`ffmpeg.exe` next to the executable, prefs from `cast_quality`, tracks, `keep_sub_style`, the firewall step as `preflight`); without ffmpeg only files the TV plays as they are can be cast; cancels any speech generation and translation (they compete for disk, ffmpeg and GPU, and do not come back) and closes the intro session through `series_cast_started` (the intro is looked up again by `series_intro_changed` once the local file plays); pauses mpv (the picture stays); starts a `SleepGuard` (system sleep only).
3. The preflight on the worker: `firewall_access` (`cast/firewall_access.rs`) checks the interface profile and rule. `Proceed` covers allowed or unknown; `AskThenAllow` explains, asks for UAC and rechecks the rule; `WarnPublic` offers Windows network settings and stops the start. Phone remote uses this flow with its own consent question, even when the rule is already present. Its `Failure` ends the start (features/cast-session).
4. `on_cast_event` hands reports to `Cast::report` with `loading` (a cast that ends while another file opens does not move that file), the 1 s timer calls `Cast::tick`; `message_osd` and `phase_key` (`cast/machine.rs`) give the texts.
5. Exit: `cast_shutdown` = `Cast::quit` + `Stops::wait(STOP_WAIT)`; at the end of the Windows session the stop goes out first and is waited for within the time left.
DATA: `CastState` (`mode`, `keep_sub_style` for the session, the `SleepGuard` of the running cast).
CONTRACT: core `lanterna_core::cast::{session, machine}` (features/cast-session, cast-discovery); settings `cast_quality`, `cast_auto_search`, `cast_known_tvs`; i18n keys `cast_*` (features/i18n). The firewall rule name is `FIREWALL_RULE_NAME` = "Lanterna (trasmissione alla TV)" in `windows/kit/src/platform/system.rs`.
RULES:
- `commands_work()` is false while the TV connects or stops: volume, mute and jumps then do nothing and show no OSD.
- A new cast cancels subtitle synchronization along with generation and translation.
- Adapters (`cast/adapters.rs`): up, Ethernet or Wi-Fi interface type, private IPv4, physical or a Hyper-V external switch. Virtual adapter names are filtered by `is_virtual`. Unicast prefix lengths define the phone remote peer scope.
- Firewall rule (netsh, one elevated `cmd`, started by full System32 path from the System32 folder, so a `cmd.exe` in the current folder is never picked; the wait for the elevated command checks the cancel flag every 200 ms, but the prompt itself stays open until the user answers it): first deletes every inbound rule of this program path (our rule and the block rules Windows creates when a prompt is cancelled), then adds an inbound allow for this exe, profiles private+domain, any protocol, `remoteip=localsubnet`. Matching is by program, so another copy of Lanterna keeps its own rule. A path with `"`, `%` or NUL is refused. `rules_allow`: blocks win over allows.
- App startup calls core `speech::host::tie_children()`. The core's shared ffmpeg launcher puts each child in a kill-on-close job (`common/process/children.rs`, re-exported as `cast::children`) for every ffmpeg the runner starts: casting, subtitle extraction, sync, intro probe and speech chunks.
- A run that was cancelled while a dialog was open must not show the next prompt: `run_start` checks `job.cancelled()` at the top and after every dialog.
- Opening another file leaves the cast (`cast_leave_for_new_file`, `cast_file_loaded`).
- The controller gets the job's cancel flag, so stopping a cast ends its wait for the shared route at once.
- Cast startup waits within the stop deadline for a prior cast worker to release the shared media route.
GOTCHAS:
- Setup's uninstall removes the rule by name (windows/setup/src/firewall.rs, which uses the same kit constant; features/windows-installer).
- Windows only inhibits system sleep while casting (not the display); Linux holds a suspend inhibitor, macOS an activity assertion.
- Status `Unknown` does not block the cast: a blocked firewall shows up as `no_connection` after 8 s.
CHANGE: firewall logic → `cast/firewall.rs` (+ `firewall/tests.rs`), decisions in `firewall_step.rs`; adapter rules → `adapters.rs`; UI behaviour → `cast_ui.rs`; new failure → `job.rs` `Failure` + `cast_ui.rs` mapping + i18n keys in all languages. Verify: `cargo test -p lanterna cast` (Windows target, `windows/src/cast/tests.rs`).
SEE: features/phone-remote, features/cast-session, features/cast-discovery, features/cast-http-transcode, features/cast-ui-macos, features/cast-ui-linux, features/menus (Cast submenu), features/controls-bottom-bar (cast button), features/platform-services (`sleep_guard`), features/speech-ui-windows
