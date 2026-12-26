---
type: Agent Card
title: Glossary
description: Lanterna terms (OSD, pill, offload, speech, horizon levelling, insv, resume and more) with the symbol that carries each.
tags: [glossary, domain]
status: active
source_kind: agent-written
timestamp: 2026-12-22T19:03:16+01:00
covers: []
src_hash: e3b0c44298fc
---
PURPOSE: one-line meaning of every word the code and the other cards use, with the symbol to open first.
RULES:
- core → the shared Rust crate `lanterna-core` (core/); everything platform-independent: player, library, speech, cast, 360 → core/src/lib.rs
- app → one platform program: Windows `lanterna` (windows/), macOS Swift app + `macos/ffi`, Linux GTK4 app (linux/) → windows/src/main.rs, macos/Sources/Lanterna/main.swift, linux/src/main.rs
- kit → `lanterna-kit`, the Windows crate with drawing, widgets and strings shared by the player and the installer → windows/kit/src/lib.rs
- libmpv → the media engine library the player loads at run time; LGPL build made by libmpv/ → core/src/engine/mpv.rs `MpvLib`
- engine → in core, the mpv wrapper and the high-level player (`engine/mpv.rs`, `engine/player.rs`); not the speech engine → `Player`
- listener → the app's callback object the player calls on its event thread (state, file loaded, end of file, error) → `PlayerListener`
- playback state → snapshot (position, duration, paused, volume, tracks, buffering) sent to the listener on each change → `PlaybackState`
- render API → libmpv mode where the app owns the GL context and mpv draws into it (macOS, Linux); Windows instead gives mpv a native window (`wid`) → `GlRenderContext`, `RenderHost`, windows/src/video/engine.rs
- OSD → on-screen display: the short message drawn over the video (volume, seek offset, track name, "Updated to X") → windows `Osd` in windows/src/controls/osd.rs, macos OSDView.swift, linux controls/osd.rs
- pill → the rounded capsule shape of OSD, notices and cast status; widest `osd_w` = 760 on every platform (`shared/theme/theme.toml`) → `theme::OSD_W` (Windows, Linux), macos `Theme.osdW`
- notice → a pill with a severity (info, warning, error) for something that worked partly or failed → linux `Severity`, macos NoticeSeverity.swift
- bottom bar → the control strip over the video (seek bar, buttons) that shows on pointer movement → windows/src/controls/bottom_bar.rs, macos BottomBarView.swift
- offload (Linux video) → `LANTERNA_VIDEO=offload`: mpv draws into dmabuf textures GTK hands to the compositor as a separate layer; default is `glarea` → linux/src/video.rs
- offload (speech) → how many model layers run on the graphics card (all on GPU, none on CPU) → core/src/speech/process.rs
- speech → whisper recognition of audio, translation of text, model download, for any feature → core/src/speech/; the generated and translated subtitles of a film → core/src/subtitles/
- generation → one run that transcribes the file chunk by chunk ahead of the playback position into the subtitle cache → `run_generation`
- chunk → a stretch of audio the planner picks next (ahead of the playhead first) → `planner::next_chunk`
- whisper-server → the local recognition process started per run, stopped after 60 s idle → `IDLE_STOP_SECS`
- Turbo / Small → the two recognition models: large-v3-turbo for a graphics card, small for a processor → `WhisperModel`
- claim → a run's exclusive right to write one subtitle cache entry; a newer run replaces it → `coord::Claim`
- feed (speech) → counter that tells a translation the generated text grew or ended → `coord::Feed`
- feed (updates) → the GitHub "latest release" JSON the Windows updater reads → `update::parse_release`
- spoken tag → language part of a cache key: the fixed language or "detect" → `source::spoken_tag`
- subtitle cache → per-file `.srt` plus covered ranges, language and model, in the data dir → `SubtitleCache`
- resume → remembered position and per-file track/subtitle choices, in `resume.json`, keyed by path, size and mtime → `ResumeStore`, `FilePrefs`
- recent → list of recently opened files with thumbnails → core/src/library/recent.rs `RecentList`
- folder playlist → the files of the opened file's folder in natural order (ep2 before ep10); repeat and shuffle live on it → `FolderPlaylist`, `Repeat`
- track choice → automatic audio/subtitle selection from language, forced and default flags → `choose_tracks_with_file_prefs`
- projection → how a 360 file is mapped (equirectangular, fisheye lenses …) → core/src/video360/projection/types.rs `Projection`
- look / view → yaw, pitch and zoom of the 360 camera, driven by drag, keys, wheel or pinch → `ViewState`
- insv → Insta360 `.insv` video: an MP4 plus a proprietary trailer with lens calibration and motion data; `.lrv` is its low-resolution preview → core/src/video360/insta360.rs
- merged Insta360 file → a recording stored as `_00_` and `_10_` files (or two tracks) that plays as one → core/src/video360/insta360/naming.rs, core/src/video360/insta360/open.rs
- LRV preview → the low-resolution file used instead of the original when the PC cannot play it in real time → core/src/engine/player/speed_watch.rs
- osv → DJI Osmo 360 video; treated as video, thumbnails get their own version tag → core/src/video360/dji.rs
- image mode → the window's state while a picture is open: photo bar, photo keys, zoom and pan → features/image-mode
- motion photo → a photo with a short clip inside (or a `.mov` beside it) that plays once with sound → core/src/image/motion.rs
- gain map → the second picture of an HDR photo that says how much brighter each part is than the SDR one → core/src/image/hdr/find.rs
- insp → Insta360 photo, a JPEG; opens as a picture, as a 360 view when it carries panorama data → core/src/media/formats.rs `IMAGE_EXTENSIONS`
- ImageFile (ProgID) → `Lanterna.ImageFile`, the Windows file class of the picture extensions; offered, never default → windows/setup/src/registry.rs
- ModelFile (ProgID) → `Lanterna.ModelFile`, the Windows file class of the 3D model extensions; offered, never default → windows/setup/src/registry.rs
- horizon levelling → turning the 360 picture so the horizon stays level, from the camera's motion samples fused into an up direction per moment → core/src/video360/horizon.rs `UpTrack`, `level_rotation`
- PiP → picture-in-picture: small always-visible player window (key I) → features/pip
- audio mode → compact window for music with cover art instead of video → features/audio-mode
- cast → sending the file to a TV (DLNA/UPnP renderer); Google Cast is not built → core/src/cast/
- renderer → the TV as a DLNA device → core/src/cast/dlna/renderer.rs `TransportState`
- plan (cast) → decision to send the file as is, remux or transcode, with the reasons → core/src/cast/plan.rs `Reason`
- cast session → one cast from the start to the local playback going on: decisions in `State`, workers and TV commands in `Cast` → core/src/cast/session.rs
- cast machine → pure state machine for what TV reports mean for the window → core/src/cast/machine.rs `Machine`
- data dir → per-user folder with settings.toml, resume.json, recent list, subtitle cache, updates → `PlayerConfig::new(libmpv_path, data_dir)`
- profile dir → `--profile-dir`: Windows developer switch that moves the data dir; marks a sandbox run that must not update → windows/src/main.rs
- measure → `--measure`: Windows developer switch that prints startup timings; no updates, no cast search → windows/src/main.rs
- registered install → the exe inside the folder Setup registered; the only copy that may self-update → `updates_allowed`
- payload → the compressed program files embedded in Setup with a SHA-256 manifest → windows/setup/src/payload.rs
- sandbox / test root → installer run confined to a temp folder and a test registry key → windows/setup/src/paths.rs
- UniFFI bridge → generated Swift bindings over the Rust crate macos/ffi → integrations/uniffi-bridge
- i18n catalogs → TOML translation files of 10 languages in shared/i18n, plus macos/i18n and linux/i18n → shared/i18n/en.toml
- theme → colours and measures; always dark on all platforms, no setting → features/theme
