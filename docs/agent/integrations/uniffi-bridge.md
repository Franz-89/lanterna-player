---
type: Agent Card
title: UniFFI bridge (macOS)
description: The Rust crate lanterna-ffi that exposes core to the Swift app through UniFFI: exported objects, mirror types, foreign callback traits, free functions, errors, the cast coordinator and how the bindings are generated and tested.
tags: [uniffi, ffi, swift, macos]
status: active
source_kind: agent-written
timestamp: 2026-12-22T17:01:35+01:00
covers: [macos/ffi/src/subtitles.rs, macos/ffi/tests/series_intro.rs, macos/ffi/src/lib.rs, macos/ffi/src/error.rs, macos/ffi/src/listener.rs, macos/ffi/src/mirror.rs, macos/ffi/src/sync.rs, macos/ffi/src/player.rs, macos/ffi/src/playback.rs, macos/ffi/src/media.rs, macos/ffi/src/functions.rs, macos/ffi/src/functions/**, macos/ffi/src/strings.rs, macos/ffi/src/strings/**, macos/ffi/src/cast.rs, macos/ffi/src/cast/**, macos/ffi/tests/**, macos/ffi/tools/**, macos/ffi/src/chapters.rs]
src_hash: b3bbc9d72616
---
PURPOSE: Only macOS reaches core through a language bridge (Windows and Linux are Rust and call core directly). `lanterna-ffi` wraps core with UniFFI proc macros (no UDL) so Swift sees plain records, enums, objects and callback protocols, while core stays free of UniFFI. Everything Swift can call is listed here.
ENTRY: `macos/ffi/src/lib.rs` (module list, `uniffi::setup_scaffolding!()`, re-exports); Swift side: generated `lanterna_ffi.swift` imported as module `LanternaCore` (never committed, see system/build-macos)
FLOW:
1. Build: `macos/ffi/generate-swift.sh` builds the crate (`staticlib` for the app, `cdylib` for bindgen, `lib` for tests), runs `uniffi-bindgen generate --library ... --language swift`, writes header, modulemap and Swift bindings into `macos/Sources/LanternaFFI` and `LanternaCore`.
2. Swift constructs `Player(libmpvPath:dataDir:renderApi:mpvOptions:settings:listener:)` → `lc::Player::new` with `ListenerAdapter` (Swift `PlayerListener` → `lc::PlayerListener`); `attachGlRenderer(host:)` wraps the Swift `RenderHost` in `HostAdapter`.
3. Each exported method converts arguments (paths as `String`), calls the core method, maps `CoreError` → `LanternaError` (`Res<T>`), converts results through `From`.
4. Core callbacks arrive on core threads and call straight into Swift: Swift hops to the main thread (system/threading).
5. Other objects: `ThumbnailGenerator(libmpvPath:cacheDir:)` (own `MpvLib::load`; `dlopen` is ref-counted so the second load is cheap), `RecentHistory` (`recent.rs`, recent files; blocking, call off the main thread), `RecentTracking` (`recent_tracking.rs`, the core recent tracker: what to save and when; the app passes `now` in seconds), `SpeechController` (`speech_ctl.rs`), `CastCoordinator` (`cast.rs`), `SubtitleSync` (`subtitles.rs`: one run at a time of the alignment of the shown subtitle with the audio, on its own thread; `start(path:title:)`, `cancel()`, observer `SubtitleSyncObserver.progress/finished` with `SubtitleSyncOutcome` and `SubtitleSyncRefusal`; nothing is reported after `cancel`; core `subtitle-sync` is enabled in macos/ffi/Cargo.toml and needs the `ffmpeg` of `FfmpegLocator`). The same file adds to `Player` `subtitle_preferences`, `select_secondary_subtitle`, `set_secondary_subtitle_delay/position`, `undo_subtitle_sync`, and the free functions `subtitle_sync_available` and `secondary_subtitle_default/max_position`.
DATA:
- Mirror types: plain copies of core data with `From` in both directions; fieldless enums use `mirror_enum!(core_path, FfiName; Variants...)` (`mirror.rs`) so both matches stay exhaustive: `SeekPrecision`, `SubtitleMode`, `WindowSize`, `SubtitleSize`, `SpeechModel`, `TranslationChoice`, `ProjectionKind`, `StereoLayout`, `ProjectionSource`, ... Records: `PlaybackState`, `MediaInfo`, `Track`, `Chapter`, `Settings`, `WindowGeometry`, `Dirs`, `MpvOption`, `PlaylistInfo`, `AudioDevice`, `Projection`, `ViewState`, `DualFisheye`, `EacLayout`, cast records (`CastSnapshot`, `CastDeviceItem`, `KnownTv`, `CastRequest`, ...).
- Foreign traits (`#[uniffi::export(with_foreign)]`, implemented in Swift): `PlayerListener`, `RenderHost` (`listener.rs`), `CastObserver` (`cast/types.rs`: `on_snapshot`, `on_notice`, `on_left`, `on_known_tvs`), plus the speech observer in `speech_ctl/types.rs`.
- Errors: `LanternaError` mirrors `CoreError` variant for variant, with `message` fields.
- Free functions (`functions.rs`): `media_profile`, `default_media_profile`, `command_capabilities` (what a kind of file offers and which menu entries are on; features/media-formats), `full_resolution_for_lrv` (the complete original of an Insta360 preview, for the open question), `chapter_index_at`, `chapter_playing_at`, `chapter_step_target`, `chapter_shown_title` (chapters.rs: the chapter a time is in, where a chapter jump goes, the title worth showing), settings load/save (`load_settings(dir, language)`, `save_settings`), `clean_saved_keys` (one-time Keychain cleanup, blocks, call off the main thread), `default_dirs`, `os_language`, `initial_view`, `insta360_twin_of`, extension lists (`video_extensions`, `subtitle_extensions`, `audio_extensions`), `media_kind_of_path`, `is_media_file`, `next_track_id`, preferred-language helpers, screenshot names/paths, resume/recent helpers (`resume_end_margin`, `recent_continue_*`), `repeat_next`, `can_step_in_folder`, `prepare_open_files`.
- Cast (`cast/`): `CastCoordinator` owns the TV list, start-up of encoders and `CastController` on worker threads, remote-control commands and shutdown; the cast-mode state machine is core's (`lc::cast::machine`), `machine.rs` only maps phases and notices; `devices.rs` picks search addresses from `getifaddrs` (up, non-loopback, non-point-to-point, `enN` names, private IPv4); every event is applied under one lock and delivered as a `CastSnapshot` to the observer.
- `strings.rs`: Rust-side worker texts (download confirmation, translation unavailable reasons) come from Swift via `set_texts` (keys listed in `Key`/`KEY_NAMES`); a missing text shows its key. A text equal to the one already held is reused, so repeated calls do not leak.
CONTRACT:
- `uniffi = "=0.33.0"` exact; bindgen and library must match; the Swift package links the one static library copy the bindings were generated from (checksums are verified at launch).
- Names: Rust snake_case becomes Swift camelCase; `u64` indices, `Option<T>` as optionals, `Vec` as arrays, `HashMap<String,String>` as dictionaries.
- Swift consumers: `macos/Sources/Lanterna/**` (see features/* macOS parts); `macos/Tests/LanternaTests`.
RULES:
- `PhoneRemote` (covered by features/phone-remote) is the object for the phone remote; `phone_remote::lan()` is the one shared LAN listener the cast workers also use. `PhoneRemoteObserver` is a foreign trait called from server threads.
- Core types never derive UniFFI traits: every new type crossing the boundary gets a mirror here and conversions both ways (a record with a field core has but the mirror lacks must be saved back without losing it: `save_settings` keeps core-only fields).
- Methods are thin: logic belongs in core, then exposed; helpers that Swift needs for pure decisions (track cycling, extension lists, recent filtering) are exported functions so the three apps share one implementation.
- Paths cross as `String`, never `PathBuf`; errors always `Res<T>`.
- Locking uses `lock_unpoisoned` (`sync.rs`).
- Listener methods must stay quick: they run on core threads.
- `LanternaError::UnsupportedRaw{maker}` mirrors the core error (Swift catches it apart from `OpenRefused`); `is_avchd_folder(path)` lets `MediaFiles.refusal` accept an AVCHD folder (background queue only).
GOTCHAS:
- Adding a core enum variant breaks the build here (exhaustive matches): that is the intended drift guard.
- Bindings and static library must come from the same build: a debug library with release bindings (or the reverse) fails the checksum check at launch.
- A Swift object holding `Player` must call `shutdown()` before the last reference drops (render context, threads).
- `ffi/tools/swift-smoke.sh` compiles a tiny Swift program against the generated header and library and runs it (needs `samples/h264-1080p.mp4` and libmpv).
- Tests (`macos/ffi/tests/ffi.rs`, `cast.rs`, `functions/tests.rs`, `cast/tests.rs`) need libmpv at `LANTERNA_MPV_DLL` or `/opt/homebrew/lib/libmpv.2.dylib` and skip otherwise; cast tests use core's fake DLNA renderer.
- `macos/ffi/src/intro.rs` is `SeriesIntro` (mark, lookup, forget, cancel; observer `IntroObserver` called from worker threads with run numbers) plus `intro_audio_track`; tests in `macos/ffi/tests/series_intro.rs` on generated clips.
- `macos/ffi/src/series.rs` wraps the core's `SkipTracker`, `NextEpisode`, `SleepTimer` as objects around a `Mutex`, and exposes the series rules (end-of-file decision, prompt eligibility, key rule, sleep ladder, power answers, fade permission) as thin functions; Swift keeps no copy of their logic. Labels in Swift follow the generated bindings (`setCandidate(candidate:)`, `update(position:nowMs:)`).
- Log colours: `Player.log_colors()` returns the text id, `Player.file_generation()` names the load and `Player.set_log_colors(generation, id)` returns the failure reason or nothing (a choice for a replaced load is dropped), `log_color_formats()` lists id and menu name, and the Swift listener implements `on_log_colors_unavailable` (features/log-video).
CHANGE: new core API for macOS → mirror type + exported method here, then `bash macos/ffi/generate-swift.sh --debug`, then the Swift caller. New foreign callback → trait with `with_foreign` + adapter to the core trait. Verify: `cd macos/ffi && cargo test`; `swift build` after regenerating.
SEE: system/build-macos, system/threading, integrations/libmpv-render, features/cast-session, features/cast-ui-macos, features/settings-core, features/speech-ui-macos
