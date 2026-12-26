---
type: Agent Card
title: Cast UI on macOS
description: The macOS side of casting to a TV - Swift CastController and status pill over the Rust CastCoordinator, the interface filter, the bundled ffmpeg lookup and the Local Network prompt.
tags: [cast, macos, swift, uniffi]
status: active
source_kind: agent-written
timestamp: 2026-12-26T11:31:42+01:00
covers: [macos/Sources/Lanterna/cast/**, macos/Tests/LanternaTests/cast/**]
src_hash: 235e5b2bf7d1
---
PURPOSE: connect the shared cast core to the AppKit window. The cast mode is core's `cast::session::Cast` behind one lock (`CastCoordinator`, UniFFI object); Swift only draws, drives timers and resumes local playback.
ENTRY: `macos/Sources/Lanterna/cast/CastController.swift` (`CastController: CastObserver`, main thread); Rust twin `macos/ffi/src/cast.rs` (`CastCoordinator`, files `macos/ffi/src/cast/{devices,machine,outbox,state,types}.rs`, owned by integrations/uniffi-bridge)
- Swift → Rust: `search(known)`, `start(player, CastRequest)`, `recast(audio_track, sub_track, keep_sub_style)`, `stop`, `file_loaded`, `set_opening`, `play/pause/toggle_pause/seek/seek_by/set_volume`, `shutdown`, `snapshot`
- Rust → Swift (`CastObserver`, called from workers; Swift hops to main): `onSnapshot(CastSnapshot)`, `onNotice`, `onLeft(CastLeft)`, `onPlayNewFile`, `onKnownTvs`
- next file of a selection: `CastController.goesOn` (from `finish` on `Message::Ended`, when `SeriesController.tvEnded` says so) opens it, `nextLoaded` (end of the file load) casts it to the same TV; the player forgets it by itself when it does not open (features/cast-session); core state through `CastCoordinator.{next_file_follows, tv_for_next, next_file_done}`
- UI glue: `ControlsController+Cast.swift` (`castChanged`, `showCastMenu`, `rememberTvs`), `CastStatusView.swift` (the "Casting to X · state" capsule), `CastModel.swift` (texts, overlay of the TV's position on the playback state, `FfmpegLocator`)
FLOW:
1. `connect(rememberedTvs:)`: creates `CastCoordinator(observer: self, ffmpegPath: FfmpegLocator.find())`. First search 3 s after launch, then every 5 min while not casting; button list refreshes if the last search is older than 10 s, menus 60 s. Without a remembered TV nothing searches until the user does something for casting (the Cast button or submenu), which is when the Local Network permission prompt appears; that first search starts the 5 min timer. A right click searches at once only when a TV is remembered or a search already ran (`maySearchUnasked`, which also needs the setting `cast_auto_search`: off, only the Cast button and submenu search, no timer does), else when its Cast submenu opens (`MainMenu.menuWillOpen`).
2. `start(deviceId:)` (also stops the intro search through `series.castStarted()`): builds a `CastRequest` from the local state (path, title, position, volume, pause, quality, tracks, keep style); the coordinator runs the shared start flow; Swift pauses mpv (picture stays), takes `ProcessInfo.beginActivity(.idleSystemSleepDisabled)` for the whole cast and shows the controls.
3. Snapshots replace Swift state; each carries `seq` and a snapshot or leave numbered below the newest seen is dropped (observer calls come from several threads). `finish(CastLeft)` ends the activity and resumes locally: `CastLeft.paused` is the pause state from then on; the core has moved the file already. A file opened instead waits, paused, until `onPlayNewFile` says the TV is silent. The bridge calls the observer in the order things happened, one thread at a time (`macos/ffi/src/cast/outbox.rs`).
4. Track change while casting: `tracksChanged` debounces 0.4 s then `recast`. Another file: `fileLoaded` ends the cast when it has loaded; `PlayerController` tells `openingChanged` while one is requested. Quit: `shutdown` (core waits ≤ ~3.2 s for the TV to stop).
DATA: `CastSnapshot { devices, searching, session: CastSessionInfo?, seq }` is the only cast state Swift keeps; `keepSubStyle` is per session; remembered TVs are persisted by the app through `onKnownTvs` into settings `cast_known_tvs`.
CONTRACT: UniFFI types `CastQuality`, `CastPhase`, `CastNotice`, `CastLeft`, `KnownTv`; settings `cast_quality`, `cast_auto_search` (settings rows in features/settings-panel-macos). `NSLocalNetworkUsageDescription` in `macos/Info.plist` is what the system prompt shows.
RULES:
- A relative jump on the TV (`CastController.seekRelative`, `CastCoordinator.seek_by` = core `Input::SeekBy`) is added to the TV's position inside the core, not to the last snapshot.
- Interfaces (`devices.rs`): up, not loopback, not point-to-point, name `en<N>` only (Ethernet, Wi-Fi, Thunderbolt, USB adapters; `utun`, `awdl`, VM bridges excluded), private IPv4 only. Core's `interfaces::home_networks` with `is_ethernet_name`; the phone remote uses the same list. No firewall step on macOS. The cast controller connects with `CastController::connect_on` on the process's shared `LanHttp` (`phone_remote::lan()`), so a cast and the phone remote start and stop independently on one listener; the Local Network text in `Info.plist` covers both.
- `FfmpegLocator.find()` order: `LANTERNA_FFMPEG`, `Contents/Frameworks/ffmpeg`, `Contents/MacOS/ffmpeg`, then Homebrew paths in a debug build only. None found: files the TV plays as they are still cast; others report that they cannot be converted (`encoders_known_missing` greys the entry once the first cast probed the encoders). Encoder: VideoToolbox (`h264_videotoolbox`, `hevc_videotoolbox`).
- While casting, the bar, keys and media keys drive the TV; the window shows the TV's position, volume and state (`CastModel.overlay`). `CastController.commandsWork` is false while connecting or stopping: volume, mute and jumps then do nothing and show nothing. The cast button appears only when a TV is known and a file is loaded (`CastController.isAvailable`).
GOTCHAS:
- Sleep: only the cast holds an activity (the render API means mpv does not block the screensaver during normal playback).
- Swift never keeps cast state beyond the last snapshot: a new UI element reads `snapshot`, it does not track events.
- The Rust files of the coordinator are not in this card's `covers`; a change there still needs this card re-read (the stale check will not flag it).
- Starting a cast calls `series.castStarted()` (and `overlayChanged`): the intro search stops, a sleep power countdown is cancelled, prompts clear and a faded volume is given back.
- The search of the Cast submenus belongs in `menuWillOpen`, never in `menuNeedsUpdate`: AppKit calls that one with every menu closed too (a ⌘ key, VoiceOver), and the first search makes macOS ask about the local network.
CHANGE: UI/texts → `CastController.swift`, `CastModel.swift`, `CastStatusView.swift`; new observer method → `macos/ffi/src/cast/types.rs` + regenerate bindings (system/build-macos) + Swift conformance. Verify: `swift test` in `macos/` (`CastTests.swift`), `cargo test -p lanterna-ffi cast`.
SEE: features/cast-session, features/cast-discovery, features/cast-http-transcode, integrations/uniffi-bridge, features/cast-ui-windows, features/cast-ui-linux, features/menus (Cast submenu), features/controls-bottom-bar, features/speech-ui-macos (`castActive`)
