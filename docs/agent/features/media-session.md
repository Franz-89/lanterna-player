---
type: Agent Card
title: Media session
description: Publishes playback to the OS media controls (SMTC, MPRIS, Now Playing) and turns media keys and flyout buttons into player commands.
tags: [media-keys, smtc, mpris, now-playing]
status: active
source_kind: agent-written
timestamp: 2026-12-25T16:33:53+01:00
covers: [core/src/media/now_playing.rs, core/src/media/now_playing/**, windows/src/media_session.rs, windows/src/media_session/**, linux/src/media_session.rs, linux/src/media_session/**, macos/Sources/Lanterna/media_session/NowPlaying.swift, macos/Sources/Lanterna/media_session/NowPlayingModel.swift, macos/Tests/LanternaTests/media_session/NowPlayingTests.swift]
src_hash: ac02db2193f3
---
PURPOSE: keyboard media keys, lock screen, Control Center / GNOME / Windows flyout show title, cover, position and drive the player (play, pause, next, previous, seek). Same behaviour on three OS APIs: core's `media::now_playing` holds the rules (status, enabled buttons, when the timeline is re-sent, cleaned tags, title, which picture), each app feeds it facts and talks to its OS.
ENTRY:
- Core: `Facts` → `Controls` (`Facts::controls`), `Timeline::due`, `clean_tag`, `title`, `art_request` (core/src/media/now_playing.rs). macOS reaches it through macos/ffi/src/now_playing.rs (`NowPlayingTimeline` reads the clock).
- Windows: `Smtc::new` (windows/src/media_session/smtc.rs) created in app/integrations.rs (features/app-lifecycle), which also builds the `Facts`; posts `WM_SMTC` / `WM_SMTC_THUMBNAIL` handled in window/wndproc.rs → `App::on_media_key`.
- Linux: `Mpris::start` (linux/src/media_session/dbus.rs) called from linux/src/main.rs after the first frame.
- macOS: `NowPlaying` (media_session/NowPlaying.swift), fed by `PlayerController` (`fileLoaded`, `stateChanged`, `coverReady`, `mediaCleared`); `start()` after first frame.
FLOW:
1. Output: app state each tick → `Facts` → status (playing/paused/stopped), play/pause, seek and previous/next enabled, metadata (once per file), picture, timeline.
2. Input: OS command → app command (`Command::NextFile`, pause, seek) on the UI thread.
3. Casting: while a TV is the player, play/pause/stop/seek go to the cast session first (`cast_media_key` Windows, `cast::route_media_key` Linux, `PlayerController` macOS); only if not consumed does the local player act.
DATA:
- Linux MPRIS: an address is shown as `address::log_label` (no credentials or query) with no art requests; a `Volume` write is ignored while passthrough is negotiated.
- Status (`Facts::controls`): stopped without file; paused when paused, at end of file or when the profile has no play/pause (a picture); playing otherwise. Play/Pause are enabled only for a file that can play (`can_play`), seek only with a timeline; neighbours are false without a file. Windows sends the speed (`SetPlaybackRate`).
- Metadata: audio → music type with title, artist, album, cover; video → title only; image → image type with title on Windows (Windows `profile.session` through `Smtc::set_metadata`; macOS `profile.session` through `NowPlayingModel.mediaType(of:)`; MPRIS always sends `xesam:artist` list, empty when none, else GNOME shows "Unknown artist").
- Linux: `Update::OpenFailed` with a kept file brings the playing file's track back (as for a refused RAW or model); any other failure leaves the session without a track.
- Neighbours (previous/next) come from the folder playlist (`can_step` in core library::playlist) with the repeat mode, as the bar has them: Windows `can_step_file`, Linux `can_go(folder, controller.repeat())` (read in every property and snapshot; `Update::Repeat` and `Update::Playlist` send a `PropertiesChanged`), macOS repeat off at file load, then `NowPlaying.stepsChanged` on every state report, so Control Center and the Dock menu agree with the bar.
- Timeline: position + duration; OS extrapolates between sends. Artist and album are trimmed, empty means none (`clean_tag`); the title is the media title else the file name (`title`).
CONTRACT:
- Windows: `MediaKey` {Play, Pause, Stop, Next, Previous, Seek(secs)}; `key_of(wParam)` decodes; seek position travels in static `SEEK_MS`.
- Linux: bus name `org.mpris.MediaPlayer2.lanterna` + `/org/mpris/MediaPlayer2`, interfaces Root and Player (XML const in media_session.rs); methods Play, Pause, PlayPause, Stop, Next, Previous, Seek, SetPosition, OpenUri; properties Volume (0-1.3), Rate (0.5-2.0), Position, Can*; signal `Seeked`. Flatpak needs `--own-name=org.mpris.MediaPlayer2.lanterna` in linux/flatpak/io.github.franz_89.lanterna-player.yml. Track ids `/io/github/franz_89/lanterna_player/track/{n}`.
- macOS: `MPRemoteCommandCenter` (play, pause, toggle, next, previous, changePlaybackPosition, skip ±10 s) + `MPNowPlayingInfoCenter`.
- Cover files (Linux): `$XDG_CACHE/Lanterna/mpris/`.
RULES:
- Stop = pause, file stays open (Windows and Linux; macOS registers no stop command). Windows disables the Stop button.
- Windows: system callbacks arrive on a thread-pool thread: they only `PostMessageW`, never touch app state. `Smtc::new` must run on the UI thread.
- The picture is `art_request`: music uses its cover (made elsewhere); a video or an animation (a picture size and a known duration) gets a frame at 10 % (`ART_FRACTION`); a 3D model gets its still at 0; a still picture gets none; an address gets a frame only when `media_preview_allowed` / `addressPreview` says the player can read ahead. macOS makes it with a short-lived core generator off the main thread, Linux likewise (never for an address), Windows with the thumbnail worker (`ThumbWorker::request_art`, generation-checked; the file stays in the thumbnail cache folder, which tidies itself) and only after the integrations started.
- A late cover must not win over a newer file: Windows per-request result slot and `art_generation`, Linux `art_gen` generation (the `ArtGate` also stops a superseded request before it starts a generator), macOS `artworkGeneration`.
- Linux pictures: a request waits `DEBOUNCE` (0.8 s), then one job at a time runs on the glib pool, only for the latest file; `claim` renames the generator's file to `art-<key>.jpg` (key from path, size, time of change and kind) and the gate remembers the last `KEPT` (16) pictures, so a file seen again does not start mpv; the oldest go out of the cache folder.
- Timeline re-sent only when `Timeline::due`: first time, play/pause or speed change, position off the expected line by more than 1.5 s (`SEEK_TOLERANCE_SECS`), the length becoming known, and a heartbeat of 5 s while playing (`HEARTBEAT`); a file without a timeline once; nothing without a file. Linux does not send a timeline: it tells a seek by its own `SEEK_JUMP_SECS` (1 s, `is_seek`) and uses `Timeline::due` to look at the length of the stream again (`watch_length`; a changed length goes out as `Metadata`). Not on every position tick.
- Linux property changes are coalesced (`FLUSH_AFTER` 80 ms) into one `PropertiesChanged`; only changed names are sent (`changed`); `Seeked` emitted when position leaves expected line (`is_seek`).
- Linux `SetPosition` ignored for a stale track id or a position outside 0..length (length 0 = unknown, no upper bound). `OpenUri` accepts `file` URIs only.
- Linux art cleanup (and the pruning of the oldest pictures) only removes plain files inside the cache (symlinks and `..` resolved); a cover image next to the music is never deleted.
- macOS: system side starts lazily 1.5 s after load at latest (audio files draw no frame to wait for); commands enabled only while a file is open.
  Per platform (why):
- Windows: SMTC via window interop (`ISystemMediaTransportControlsInterop`), WinRT thumbnail needs async file open → second message.
- Linux: raw GIO D-Bus (no zbus crate, no extra dependency, main-thread only); MPRIS needs the desktop-file MIME list (`mime_types`, from the .desktop file) for `SupportedMimeTypes`.
- macOS: also hosts the Dock menu (`dockMenu`, `DockMenuModel`: title disabled, play/pause, next, previous; empty while no file). Windows equivalent is the taskbar thumbnail toolbar (see features/platform-services); Linux has none.
GOTCHAS:
- Tests: core now_playing/tests.rs (the rules), windows smtc/tests.rs, linux media_session/tests.rs (pure model functions), macOS NowPlayingTests.swift. SleepInhibitorTests.swift sits in the same test folder but belongs to features/platform-services.
- Linux session never starts under `--measure`.
- A 3D model publishes as `SessionKind::Picture` with `Artwork::Frame`: its art is the still picture the generator draws (time 0, no mpv); `art_request` asks for it with `Renderer::Model` on all three apps.
CHANGE: new command → add to Windows `MediaKey`+`on_media_key`, Linux `call` match + XML, macOS `start()` + `publish` enabled list; new metadata field → Windows `set_metadata`, Linux `TrackMeta`/`metadata`, macOS `NowPlayingModel.info`.
SEE: features/platform-services, features/cast-session, features/audio-mode
