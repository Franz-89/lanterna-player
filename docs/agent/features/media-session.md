---
type: Agent Card
title: Media session
description: Publishes playback to the OS media controls (SMTC, MPRIS, Now Playing) and turns media keys and flyout buttons into player commands.
tags: [media-keys, smtc, mpris, now-playing]
status: active
source_kind: agent-written
timestamp: 2026-12-22T19:50:29+01:00
covers: [windows/src/media_session.rs, windows/src/media_session/**, linux/src/media_session.rs, linux/src/media_session/**, macos/Sources/Lanterna/media_session/NowPlaying.swift, macos/Sources/Lanterna/media_session/NowPlayingModel.swift, macos/Tests/LanternaTests/media_session/NowPlayingTests.swift]
src_hash: 97d982cb9ddf
---
PURPOSE: keyboard media keys, lock screen, Control Center / GNOME / Windows flyout show title, cover, position and drive the player (play, pause, next, previous, seek). Same behaviour on three OS APIs; no core code, each app feeds its own state.
ENTRY:
- Windows: `Smtc::new` (windows/src/media_session/smtc.rs) created in app/integrations.rs; posts `WM_SMTC` / `WM_SMTC_THUMBNAIL` handled in window/wndproc.rs → `App::on_media_key`.
- Linux: `Mpris::start` (linux/src/media_session/dbus.rs) called from linux/src/main.rs after the first frame.
- macOS: `NowPlaying` (media_session/NowPlaying.swift), fed by `PlayerController` (`fileLoaded`, `stateChanged`, `coverReady`, `mediaCleared`); `start()` after first frame.
FLOW:
1. Output: app state each tick → status (playing/paused/stopped), previous/next enabled, metadata (once per title), cover, timeline.
2. Input: OS command → app command (`Command::NextFile`, pause, seek) on the UI thread.
3. Casting: while a TV is the player, play/pause/stop/seek go to the cast session first (`cast_media_key` Windows, `cast::route_media_key` Linux, `PlayerController` macOS); only if not consumed does the local player act.
DATA:
- Linux MPRIS: an address is shown as `address::log_label` (no credentials or query) with no art requests; a `Volume` write is ignored while passthrough is negotiated.
- Status: stopped without file; paused when paused or at end of file; playing otherwise (`Status::of` in linux model.rs).
- Metadata: audio → music type with title, artist, album, cover; video → title only; image → image type with title on Windows (Windows `profile.session` through `Smtc::set_metadata`; macOS `profile.session` through `NowPlayingModel.mediaType(of:)`; MPRIS always sends `xesam:artist` list, empty when none, else GNOME shows "Unknown artist").
- Neighbours (previous/next) come from the folder playlist (`can_step` / `canStepInFolder` in core library::playlist), repeat off at file load; `NowPlaying.stepsChanged` then follows what the bar offers (repeat mode, shuffle) on every state report, so Control Center and the Dock menu agree with the bar.
- Timeline: position + duration; OS extrapolates between sends.
CONTRACT:
- Windows: `MediaKey` {Play, Pause, Stop, Next, Previous, Seek(secs)}; `key_of(wParam)` decodes; seek position travels in static `SEEK_MS`.
- Linux: bus name `org.mpris.MediaPlayer2.lanterna` + `/org/mpris/MediaPlayer2`, interfaces Root and Player (XML const in media_session.rs); methods Play, Pause, PlayPause, Stop, Next, Previous, Seek, SetPosition, OpenUri; properties Volume (0-1.3), Rate (0.5-2.0), Position, Can*; signal `Seeked`. Flatpak needs `--own-name=org.mpris.MediaPlayer2.lanterna` in linux/flatpak/io.github.franz_89.lanterna-player.yml. Track ids `/io/github/franz_89/lanterna_player/track/{n}`.
- macOS: `MPRemoteCommandCenter` (play, pause, toggle, next, previous, changePlaybackPosition, skip ±10 s) + `MPNowPlayingInfoCenter`.
- Cover files (Linux): `$XDG_CACHE/Lanterna/mpris/`.
RULES:
- Stop = pause, file stays open (Windows and Linux; macOS registers no stop command). Windows disables the Stop button.
- Windows: system callbacks arrive on a thread-pool thread: they only `PostMessageW`, never touch app state. `Smtc::new` must run on the UI thread.
- Cover picture is taken at 10 % of duration (`ART_FRACTION`, `artworkFraction`) by a short-lived core thumbnail generator off the main thread; music uses the embedded/folder cover instead.
- A late cover must not win over a newer file: Windows per-request result slot, Linux `art_gen` generation (the `ArtGate` also stops a superseded request before it starts a generator), macOS `artworkGeneration`.
- Linux pictures: a request waits `DEBOUNCE` (0.8 s), then one job at a time runs on the glib pool, only for the latest file; `claim` renames the generator's file to `art-<key>.jpg` (key from path, size, time of change and kind) and the gate remembers the last `KEPT` (16) pictures, so a file seen again does not start mpv; the oldest go out of the cache folder.
- Timeline re-sent only when due: first time, play/pause or speed change, seek (Windows `SEEK_TOLERANCE`, macOS 1.5 s, Linux `SEEK_JUMP_SECS` 1 s), and a heartbeat while playing (macOS 5 s, Windows `TIMELINE_HEARTBEAT`). Not on every position tick.
- Linux property changes are coalesced (`FLUSH_AFTER` 80 ms) into one `PropertiesChanged`; only changed names are sent (`changed`); `Seeked` emitted when position leaves expected line (`is_seek`).
- Linux `SetPosition` ignored for a stale track id or a position outside 0..length (length 0 = unknown, no upper bound). `OpenUri` accepts `file` URIs only.
- Linux art cleanup (and the pruning of the oldest pictures) only removes plain files inside the cache (symlinks and `..` resolved); a cover image next to the music is never deleted.
- macOS: system side starts lazily 1.5 s after load at latest (audio files draw no frame to wait for); commands enabled only while a file is open.
  Per platform (why):
- Windows: SMTC via window interop (`ISystemMediaTransportControlsInterop`), WinRT thumbnail needs async file open → second message.
- Linux: raw GIO D-Bus (no zbus crate, no extra dependency, main-thread only); MPRIS needs the desktop-file MIME list (`mime_types`, from the .desktop file) for `SupportedMimeTypes`.
- macOS: also hosts the Dock menu (`dockMenu`, `DockMenuModel`: title disabled, play/pause, next, previous; empty while no file). Windows equivalent is the taskbar thumbnail toolbar (see features/platform-services); Linux has none.
GOTCHAS:
- Tests: windows smtc/tests.rs, linux media_session/tests.rs (pure model functions), macOS NowPlayingTests.swift. SleepInhibitorTests.swift sits in the same test folder but belongs to features/platform-services.
- Linux session never starts under `--measure`.
- A 3D model publishes as `SessionKind::Picture` with `Artwork::Frame`: its art is the still picture the generator draws (time 0, no mpv). MPRIS asks for it with `Renderer::Model` (duration and video size are 0; every other file keeps the duration and video-size test), Now Playing the same; Windows SMTC shows covers only, so a model has none there.
CHANGE: new command → add to Windows `MediaKey`+`on_media_key`, Linux `call` match + XML, macOS `start()` + `publish` enabled list; new metadata field → Windows `set_metadata`, Linux `TrackMeta`/`metadata`, macOS `NowPlayingModel.info`.
SEE: features/platform-services, features/cast-session, features/audio-mode
